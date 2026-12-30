//! Tests on the mock bus. Packets and answers are trcc-linux's test vectors
//! (`tests/test_protocol.py`, `tests/test_layout.py`, one answer captured from a
//! real AX120 Digital); the 84-LED positions are worked out by hand from
//! pa120-lite's `REMAP`. The displays in [`maps`] are checked against
//! `docs/protocols/thermalright.md`, sections 2.2 and 13.

use super::protocol::{CHANNEL_MAX, CMD_HANDSHAKE, MAGIC};
use super::*;
use crate::transport::mock::{Event, MockBus, Reply};
use serde_json::json;
use std::collections::BTreeSet;

/// A display of its own for every test: model answers are remembered by id
/// process-wide ([`MODELS`]).
fn test_info() -> LcdInfo {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    LcdInfo {
        id: format!("{DRIVER}:test{n}"),
        name: SUPPORTED[0].name.into(),
        vendor: "Thermalright".into(),
        driver: DRIVER.into(),
        location: "mock".into(),
        serial: None,
        firmware: None,
        width: 0,
        height: 0,
        shape: LcdShape::Rectangle,
    }
}

/// The display's answer for `model`, as hidraw gives it (no report id).
fn answer(model: u8) -> Vec<u8> {
    let mut r = vec![0u8; 64];
    r[..4].copy_from_slice(&MAGIC);
    r[4] = 0x60;
    r[5] = model;
    r[12] = CMD_HANDSHAKE;
    r
}

/// A display that answers every handshake with `model`.
fn answering(bus: &MockBus, model: u8) {
    bus.respond(move |e| match e {
        Event::HidWrite(r) if r[1..5] == MAGIC && r[13] == CMD_HANDSHAKE => {
            vec![Reply::Hid(answer(model))]
        }
        _ => vec![],
    });
}

fn display(bus: &MockBus, info: LcdInfo) -> ThermalrightDigital {
    ThermalrightDigital::new(info, Box::new(bus.hid()), bus.clock())
}

fn started(bus: &MockBus, model: u8) -> ThermalrightDigital {
    answering(bus, model);
    let mut d = display(bus, test_info());
    d.start().unwrap();
    bus.clear_events();
    d
}

fn monitor(layout: &str) -> LcdMode {
    LcdMode::HardwareMonitor {
        layout: layout.into(),
        theme: 1,
    }
}

fn slots(list: &[(&str, &str)]) -> Vec<HwSlot> {
    list.iter().map(|(l, v)| HwSlot::new(*l, *v)).collect()
}

fn wait(bus: &MockBus, secs: f64) {
    bus.clock().sleep(Duration::from_secs_f64(secs));
}

/// Every message written, put together again from its reports, which must each
/// be 65 bytes with report id 0 and end in zero padding.
fn messages(bus: &MockBus) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut current: Option<(usize, Vec<u8>)> = None;
    for r in bus.hid_writes() {
        assert_eq!(
            (r.len(), r[0]),
            (65, 0),
            "every report is 65 bytes with report id 0"
        );
        let (total, mut data) = current.take().unwrap_or_else(|| {
            assert_eq!(r[1..5], MAGIC, "a message starts with its header");
            (
                HEADER_LEN + u16::from_le_bytes([r[17], r[18]]) as usize,
                Vec::new(),
            )
        });
        data.extend_from_slice(&r[1..]);
        if data.len() >= total {
            assert!(data[total..].iter().all(|&b| b == 0), "padding is zeros");
            data.truncate(total);
            out.push(data);
        } else {
            current = Some((total, data));
        }
    }
    assert!(current.is_none(), "no message is cut off");
    out
}

/// The LED messages, as colour bytes.
fn frames(bus: &MockBus) -> Vec<Vec<u8>> {
    messages(bus)
        .into_iter()
        .filter(|m| m[12] == protocol::CMD_LEDS)
        .map(|m| m[HEADER_LEN..].to_vec())
        .collect()
}

/// The LEDs a frame lights.
fn lit(frame: &[u8]) -> BTreeSet<usize> {
    frame
        .chunks(3)
        .enumerate()
        .filter(|(_, c)| c.iter().any(|&b| b != 0))
        .map(|(i, _)| i)
        .collect()
}

fn lit_colours(colours: &[Rgb]) -> BTreeSet<usize> {
    colours
        .iter()
        .enumerate()
        .filter(|(_, c)| **c != Rgb::BLACK)
        .map(|(i, _)| i)
        .collect()
}

const ONE: Paint = Paint {
    by_value: false,
    colour: Rgb::WHITE,
};

#[test]
fn packets_match_trcc_linux() {
    assert_eq!(
        protocol::handshake(),
        [
            0xDA, 0xDB, 0xDC, 0xDD, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0
        ]
    );
    let m = protocol::leds(&[Rgb::new(255, 0, 0); 30], 100);
    assert_eq!(
        (m.len(), &m[..4], m[12], m[16], m[17]),
        (110, &MAGIC[..], 2, 90, 0)
    );
    // 255 at 100 % is 102 (TRCC's 0.4); at TRCC's default 65 %, (255 * 0.65) * 0.4 = 66.
    assert_eq!(m[HEADER_LEN..HEADER_LEN + 3], [102, 0, 0]);
    assert_eq!(protocol::channel(255, 65), 66);
    assert_eq!(protocol::channel(255, 150), 102);
    // 110 bytes are two reports: 64 bytes, then 46 and 18 bytes of padding.
    let data: Vec<u8> = (0..110).collect();
    let reports = protocol::reports(&data);
    assert_eq!(reports.len(), 2);
    assert!(reports.iter().all(|r| r.len() == 65 && r[0] == 0));
    assert_eq!(reports[0][1..], data[..64]);
    assert_eq!(reports[1][1..47], data[64..]);
    assert_eq!(reports[1][47..], [0; 18]);
}

#[test]
fn the_answer_names_the_model() {
    // Captured from an AX120 Digital through hidraw.
    let mut real = vec![
        0xda, 0xdb, 0xdc, 0xdd, 0x60, 0x03, 0, 0, 0, 0, 0, 0, 0x01, 0, 0, 0, 0, 0, 0, 0, 0,
    ];
    real.resize(64, 0);
    let id = protocol::parse_answer(&real).unwrap();
    assert_eq!((id.model, id.sub, id.serial.as_deref()), (3, 0x60, None));
    // The same behind report id 0, as Windows reads it.
    let mut with_id = vec![0];
    with_id.extend(&real);
    assert_eq!(protocol::parse_answer(&with_id), Some(id));
    let mut serial = answer(3);
    serial[16] = 16;
    serial[20..36].copy_from_slice(&(0..16).collect::<Vec<u8>>());
    let id = protocol::parse_answer(&serial).unwrap();
    assert_eq!(
        id.serial.as_deref(),
        Some("000102030405060708090A0B0C0D0E0F")
    );
    // Not an answer: no magic, another command, too short.
    assert_eq!(protocol::parse_answer(&[0; 64]), None);
    let mut other = answer(3);
    other[12] = 2;
    assert_eq!(protocol::parse_answer(&other), None);
    assert_eq!(protocol::parse_answer(&answer(3)[..12]), None);
    // Names and maps.
    assert_eq!(protocol::model_name(3), Some("Assassin X 120 R Digital"));
    assert_eq!(
        protocol::model_name(16),
        Some("Peerless Assassin 120 Digital")
    );
    assert_eq!(protocol::model_name(23), Some("RK120 Digital"));
    assert_eq!(protocol::model_name(32), Some("AK120 Digital"));
    assert_eq!(protocol::model_name(4), None);
    assert_eq!(Panel::of_model(1), Some(Panel::Leds30));
    assert_eq!(Panel::of_model(3), Some(Panel::Leds30));
    assert_eq!(Panel::of_model(16), Some(Panel::Leds84));
    assert_eq!(Panel::of_model(31), Some(Panel::Leds84));
    assert_eq!(Panel::of_model(23), Some(Panel::Leds84));
}

/// Every model of the description's table, with the payload length it gives.
const MODEL_TABLE: [(u8, u16); 16] = [
    (1, 0x5A),
    (3, 0x5A),
    (16, 0xFC),
    (23, 0xFC),
    (32, 0xC0),
    (48, 0x117),
    (49, 0x117),
    (80, 0x1A7),
    (96, 0x1B6),
    (112, 0xBD),
    (128, 0x5D),
    (129, 0x72),
    (144, 0x1B6),
    (160, 0xBA),
    (176, 0x1FE),
    (208, 0xC6),
];

#[test]
fn every_model_of_the_table_gets_its_length_and_the_rest_nothing() {
    for (model, length) in MODEL_TABLE {
        assert!(protocol::model_name(model).is_some(), "{model}");
        let bus = MockBus::new();
        let mut d = started(&bus, model);
        let hw = d.capabilities().hw_monitor.unwrap();
        for layout in &hw.layouts {
            assert!(layout.default_slots.len() <= usize::from(layout.slots));
            d.set_mode(&monitor(&layout.id)).unwrap();
            // The service has filled the templates in.
            let filled: Vec<HwSlot> = layout
                .default_slots
                .iter()
                .map(|s| {
                    let mut value = s.value.clone();
                    if let Some(end) = value.find('}') {
                        let filled = match value.as_str() {
                            "{time}" => "21:05",
                            "{date}" => "Wed 16 Dec",
                            _ => "42",
                        };
                        value.replace_range(..=end, filled);
                    }
                    HwSlot::new(s.label.clone(), value)
                })
                .collect();
            d.set_hw_monitor_slots(&filled).unwrap();
            let sent = messages(&bus).pop().unwrap();
            assert_eq!(sent[16..20], [length as u8, (length >> 8) as u8, 0, 0]);
            assert_eq!(sent.len(), HEADER_LEN + usize::from(length));
            assert!(!lit(&sent[HEADER_LEN..]).is_empty(), "{model} {}", layout.id);
        }
    }
    let known = |m: u8| MODEL_TABLE.iter().any(|(n, _)| *n == m) || m == 2 || (16..=31).contains(&m);
    for model in 0..=255u8 {
        assert_eq!(Panel::of_model(model).is_some(), known(model), "{model}");
    }
}

/// Golden packets 1 to 5 of the description.
#[test]
fn golden_packets_of_the_description() {
    let mut hello = [0u8; 65];
    hello[1..5].copy_from_slice(&[0xDA, 0xDB, 0xDC, 0xDD]);
    hello[13] = 1;
    assert_eq!(protocol::reports(&protocol::handshake()), [hello]);

    let mut reply = vec![
        0xDA, 0xDB, 0xDC, 0xDD, 1, 0xD0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0x10, 0, 0, 0,
    ];
    reply.extend(1..=16u8);
    reply.resize(64, 0);
    let id = protocol::parse_answer(&reply).unwrap();
    assert_eq!((id.model, id.sub), (208, 1));

    // One logical LED in one colour, in wire order.
    let only = |map: Map, logical: u8, colour: Rgb| {
        let leds: Vec<Rgb> = map
            .wire()
            .into_iter()
            .map(|l| if l == logical { colour } else { Rgb::BLACK })
            .collect();
        protocol::leds(&leds, 100)
    };
    let expected = |length: u8, lit: &[usize]| {
        let mut m = vec![0u8; HEADER_LEN + usize::from(length)];
        m[..4].copy_from_slice(&[0xDA, 0xDB, 0xDC, 0xDD]);
        m[12] = 2;
        m[16] = length;
        for &i in lit {
            m[i] = 0x66;
        }
        m
    };
    let lc1 = only(Map::Lc1, 2, Rgb::WHITE);
    assert_eq!(lc1, expected(0x5D, &[20, 21, 22]));
    let reports = protocol::reports(&lc1);
    assert_eq!(reports.len(), 2);
    assert_eq!(reports[1][1..50], lc1[64..]);
    assert_eq!(reports[1][50..], [0; 15]);

    let ak120 = only(Map::Ak120, 5, Rgb::new(255, 0, 0));
    assert_eq!(ak120, expected(0xC0, &[185]));
    let reports = protocol::reports(&ak120);
    assert_eq!((reports.len(), reports[2][1 + 57]), (4, 0x66));

    let cz1 = only(Map::Cz1, 2, Rgb::new(0, 255, 0));
    assert_eq!(cz1, expected(0xC6, &[165, 168]));
}

/// The "Magic Qube" says model 208 behind other first bytes; its layout isn't known.
#[test]
fn the_magic_qube_is_not_taken_for_a_cz1() {
    let mut reply = answer(208);
    reply[..4].copy_from_slice(&[0xDC, 0xDD, 0xAA, 0x01]);
    assert_eq!(protocol::parse_answer(&reply), None);
}

#[test]
fn processors_take_turns_and_empty_ones_are_skipped() {
    let bus = MockBus::new();
    let mut d = started(&bus, 32);
    assert_eq!(d.info().name, "AK120 Digital");
    let caps = d.capabilities().hw_monitor.unwrap();
    let shape: Vec<(&str, u8)> = caps.layouts.iter().map(|l| (&*l.id, l.slots)).collect();
    assert_eq!(shape, [("processors", 6), ("processor", 3)]);
    d.set_mode(&monitor("processors")).unwrap();
    // The CPU mark is wire LED 9, the GPU mark 55 (logical 0 and 5).
    let mut marks = |list: &[(&str, &str)]| -> Vec<bool> {
        (0..4)
            .map(|_| {
                bus.clear_events();
                d.set_hw_monitor_slots(&slots(list)).unwrap();
                let leds = lit(&frames(&bus).pop().unwrap());
                assert_ne!(leds.contains(&9), leds.contains(&55));
                wait(&bus, 2.0);
                leds.contains(&9)
            })
            .collect()
    };
    let both = [
        ("CPU", "45 °C"),
        ("CPU", "65 W"),
        ("CPU", "7 %"),
        ("GPU", "50 °C"),
        ("GPU", "200 W"),
        ("GPU", "90 %"),
    ];
    let turns = marks(&both);
    assert!(turns.windows(2).all(|w| w[0] != w[1]), "{turns:?}");
    let gpu = [("", ""), ("", ""), ("", ""), ("GPU", "50 °C")];
    assert_eq!(marks(&gpu), [false; 4]);
}

#[test]
fn thirty_leds_light_like_trcc_linux() {
    let segs = |leds: &BTreeSet<usize>, digit: usize| -> String {
        let first = [9, 16, 23][digit];
        "ABCDEFG"
            .chars()
            .enumerate()
            .filter(|(i, _)| leds.contains(&(first + i)))
            .map(|(_, c)| c)
            .collect()
    };
    let show = |label: &str, value: &str| {
        lit_colours(&layouts::draw_30(Some(&Reading::parse(label, value)), &ONE))
    };
    let cases = [
        (0, ["", "", "ABCDEF"]),
        (7, ["", "", "ABC"]),
        (42, ["", "BCFG", "ABDEG"]),
        (100, ["BC", "ABCDEF", "ABCDEF"]),
        (999, ["ABCDFG", "ABCDFG", "ABCDFG"]),
        (68, ["", "ACDEFG", "ABCDEFG"]),
    ];
    for (value, expected) in cases {
        let leds = show("CPU", &format!("{value} °C"));
        assert_eq!(
            [segs(&leds, 0), segs(&leds, 1), segs(&leds, 2)],
            expected,
            "{value}"
        );
    }
    assert_eq!(show("CPU", "1234 °C"), show("CPU", "999 °C"));
    assert_eq!(show("CPU", "-5 °C"), show("CPU", "0 °C"));
    // Marks: logo 0-1, CPU 2-3, GPU 4-5, °C 6, °F 7, % 8.
    let marks = |label: &str, value: &str| -> Vec<usize> {
        show(label, value).into_iter().filter(|&i| i < 9).collect()
    };
    assert_eq!(marks("CPU", "50 °C"), [0, 1, 2, 3, 6]);
    assert_eq!(marks("GPU", "120 °F"), [0, 1, 4, 5, 7]);
    assert_eq!(marks("cpu load", "33 %"), [0, 1, 2, 3, 8]);
    assert_eq!(marks("GPU", "33%"), [0, 1, 4, 5, 8]);
    assert_eq!(marks("FAN", "1200 rpm"), [0, 1]);
    // No reading: the marks without digits; nothing to show: the logo.
    assert_eq!(show("CPU", "-- °C"), BTreeSet::from([0, 1, 2, 3, 6]));
    assert_eq!(
        lit_colours(&layouts::draw_30(None, &ONE)),
        BTreeSet::from([0, 1])
    );
}

#[test]
fn eighty_four_leds_follow_pa120_lite() {
    let mut seen = layouts::REMAP_84.to_vec();
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(
        seen,
        (0..84).collect::<Vec<u8>>(),
        "the map uses every LED once"
    );
    let draw = |fields: [Option<(&str, &str)>; 4]| {
        let fields = fields.map(|f| f.map(|(l, v)| Reading::parse(l, v)));
        lit_colours(&layouts::draw_84(&fields, &ONE))
    };
    // CPU 8 °C alone: CPU label (logical 0, 1), °C mark (4), the last temperature
    // digit (24-30, all segments), at their wire places.
    assert_eq!(
        draw([Some(("CPU", "8 °C")), None, None, None]),
        BTreeSet::from([0, 1, 16, 17, 18, 19, 20, 21, 22, 23])
    );
    // GPU usage 100 %: GPU label (2, 3), % mark (9), the "1" (82, 83) and two zeros
    // (66-71, 73-78).
    assert_eq!(
        draw([None, None, None, Some(("GPU", "100 %"))]),
        BTreeSet::from([
            42, 43, 44, 45, 47, 48, 49, 50, 51, 52, 54, 55, 56, 57, 58, 82, 83
        ])
    );
    // CPU usage 7 %: one digit (38-40 for a 7), the % mark (6) and the CPU label.
    assert_eq!(
        draw([None, Some(("CPU", "7 %")), None, None]),
        BTreeSet::from([0, 1, 35, 36, 40, 41])
    );
    // A field without a number is dark, and so is the label of a row without one.
    assert!(draw([Some(("CPU", "-- °C")), None, None, None]).is_empty());
    // A temperature in °F lights the other mark (wire 24; 60 in the GPU's row).
    let marks = |leds: BTreeSet<usize>| [23, 24, 60].map(|i| leds.contains(&i));
    let cpu = draw([Some(("CPU", "8 °F")), None, None, None]);
    assert_eq!(marks(cpu), [false, true, false]);
    let gpu = draw([None, None, Some(("GPU", "8 °F")), None]);
    assert_eq!(marks(gpu), [false, false, true]);
    // Everything at its fullest lights every LED but the °F marks.
    let all = draw([
        Some(("CPU", "888 °C")),
        Some(("CPU", "188 %")),
        Some(("GPU", "888 °C")),
        Some(("GPU", "188 %")),
    ]);
    let expected: BTreeSet<usize> = (0..84).filter(|i| ![24, 60].contains(i)).collect();
    assert_eq!(all, expected);
    // Usage stops at 199.
    assert_eq!(
        draw([None, Some(("CPU", "250 %")), None, None]),
        draw([None, Some(("CPU", "199 %")), None, None])
    );
}

#[test]
fn colours_follow_the_value_or_the_chosen_colour() {
    let by_value = Paint {
        by_value: true,
        colour: Rgb::new(10, 20, 30),
    };
    let colour_of = |label: &str, value: &str, p: &Paint| {
        layouts::draw_30(Some(&Reading::parse(label, value)), p)[0]
    };
    assert_eq!(colour_of("CPU", "45 °C", &by_value), Rgb::new(0, 255, 0));
    assert_eq!(colour_of("CPU", "95 %", &by_value), Rgb::new(255, 0, 0));
    assert_eq!(colour_of("CPU", "212 °F", &by_value), Rgb::new(255, 0, 0));
    assert_eq!(colour_of("CPU", "20 °C", &by_value), Rgb::new(0, 255, 255));
    assert_eq!(colour_of("CPU", "250 W", &by_value), Rgb::new(10, 20, 30));
    assert_eq!(colour_of("CPU", "95 %", &ONE), Rgb::WHITE);
    // On the 84 LEDs each field has its own colour; the label takes the temperature's.
    let fields = [
        Some(Reading::parse("CPU", "45 °C")),
        Some(Reading::parse("CPU", "95 %")),
        None,
        None,
    ];
    let leds = layouts::draw_84(&fields, &by_value);
    assert_eq!(leds[1], Rgb::new(0, 255, 0), "CPU label (logical 0)");
    assert_eq!(leds[23], Rgb::new(0, 255, 0), "°C mark (logical 4)");
    assert_eq!(leds[41], Rgb::new(255, 0, 0), "% mark (logical 6)");
}

#[test]
fn start_reads_the_model_and_values_go_out_once_there_are_slots() {
    let bus = MockBus::new();
    answering(&bus, 3);
    // A stale report waits in front of the answer.
    bus.push_hid(vec![0x11; 64]);
    let mut d = display(&bus, test_info());
    d.start().unwrap();
    assert_eq!(d.info().name, "Assassin X 120 R Digital");
    assert_eq!(messages(&bus), [protocol::handshake()]);
    let caps = d.capabilities();
    let hw = caps.hw_monitor.as_ref().unwrap();
    let ids: Vec<&str> = hw.layouts.iter().map(|l| l.id.as_str()).collect();
    assert_eq!(ids, ["cycle", "single"]);
    assert_eq!(
        hw.layouts[0].default_slots,
        slots(&[("CPU", "{cpu.temp:0} °C"), ("CPU", "{cpu.load:0} %")])
    );
    assert!(caps.live.is_none() && caps.can_turn_off && caps.brightness && !caps.has_device_mode);
    assert!(d.set_mode(&LcdMode::Live).is_err());
    assert!(
        d.set_mode(&monitor("cpu_gpu")).is_err(),
        "not a layout of this display"
    );
    assert!(
        d.set_mode(&LcdMode::HardwareMonitor {
            layout: "single".into(),
            theme: 2
        })
        .is_err()
    );
    bus.clear_events();
    d.set_mode(&monitor("single")).unwrap();
    assert!(
        bus.hid_writes().is_empty(),
        "nothing to show before the first values"
    );
    d.set_hw_monitor_slots(&slots(&[("CPU", "45 °C")])).unwrap();
    let f = frames(&bus);
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].len(), 90);
    // Green (45 °C) at the default 65 %: (255 * 0.65) * 0.4 = 66.
    assert_eq!(f[0][..3], [0, 66, 0]);
    assert_eq!(
        lit(&f[0]),
        lit_colours(&layouts::draw_30(
            Some(&Reading::parse("CPU", "45 °C")),
            &ONE
        ))
    );
}

#[test]
fn an_answer_is_remembered_while_the_service_runs() {
    let info = test_info();
    let bus = MockBus::new();
    answering(&bus, 16);
    display(&bus, info.clone()).start().unwrap();
    // Opened again (a rescan, a restart of the screen): the display stays silent.
    let quiet = MockBus::new();
    let mut d = display(&quiet, info);
    assert_eq!(d.info().name, "Peerless Assassin 120 Digital");
    d.start().unwrap();
    let ids: Vec<String> = d
        .capabilities()
        .hw_monitor
        .unwrap()
        .layouts
        .into_iter()
        .map(|l| l.id)
        .collect();
    assert_eq!(ids, ["cpu_gpu"]);
    d.set_mode(&monitor("cpu_gpu")).unwrap();
    d.set_hw_monitor_slots(&slots(&[
        ("CPU", "45 °C"),
        ("CPU", "12 %"),
        ("GPU", "50 °C"),
        ("GPU", "30 %"),
    ]))
    .unwrap();
    assert_eq!(frames(&quiet).last().unwrap().len(), 252);
}

#[test]
fn a_silent_display_gets_nothing_but_the_handshake_until_its_layout_is_chosen() {
    let bus = MockBus::new();
    let mut d = display(&bus, test_info());
    d.start().unwrap();
    assert!(
        bus.elapsed() <= protocol::ANSWER_WAIT,
        "waited {:?}",
        bus.elapsed()
    );
    assert!(
        d.capabilities()
            .notes
            .iter()
            .any(|n| n.contains("hasn't said"))
    );
    d.set_mode(&monitor("cycle")).unwrap();
    d.set_hw_monitor_slots(&slots(&[("CPU", "45 °C")])).unwrap();
    d.set_brightness(100).unwrap();
    wait(&bus, 2.0);
    d.keepalive().unwrap();
    d.set_mode(&LcdMode::Off).unwrap();
    d.stop().unwrap();
    assert_eq!(messages(&bus), [protocol::handshake()]);

    let mut d = display(&bus, test_info());
    d.start().unwrap();
    bus.clear_events();
    d.set_option("model", &json!(LEDS_84)).unwrap();
    let ids: Vec<String> = d
        .capabilities()
        .hw_monitor
        .unwrap()
        .layouts
        .into_iter()
        .map(|l| l.id)
        .collect();
    assert_eq!(ids, ["cpu_gpu"]);
    d.set_mode(&monitor("cpu_gpu")).unwrap();
    d.set_hw_monitor_slots(&slots(&[("CPU", "45 °C")])).unwrap();
    assert_eq!(frames(&bus).last().unwrap().len(), 252);
    assert_eq!(d.options()[0].value, json!(LEDS_84));
    // A choice saved under the 30-LED layout's old name still counts.
    d.set_option("model", &json!(LEDS_30_BEFORE)).unwrap();
    assert_eq!(d.options()[0].value, json!(LEDS_30));
}

#[test]
fn a_model_without_a_known_layout_is_named_and_left_dark() {
    let bus = MockBus::new();
    let mut d = started(&bus, 200);
    assert!(
        d.capabilities()
            .notes
            .iter()
            .any(|n| n.contains("model 200"))
    );
    d.set_mode(&monitor("cycle")).unwrap();
    d.set_hw_monitor_slots(&slots(&[("CPU", "45 °C")])).unwrap();
    d.set_mode(&LcdMode::Off).unwrap();
    assert!(bus.hid_writes().is_empty());
    // Choosing a layout overrides what the display said.
    d.set_option("model", &json!(LEDS_30)).unwrap();
    assert_eq!(frames(&bus), [vec![0; 90]]);
}

#[test]
fn the_allow_list_refuses_everything_else() {
    let ok = protocol::leds(&[Rgb::WHITE; 30], 100);
    assert_eq!(protocol::check(&protocol::handshake(), None), Ok(()));
    assert_eq!(protocol::check(&ok, Some(30)), Ok(()));
    assert!(
        protocol::check(&ok, Some(84)).is_err(),
        "colours for another LED count"
    );
    assert!(
        protocol::check(&ok, None).is_err(),
        "colours before the LEDs are known"
    );
    let mut bright = ok.clone();
    bright[HEADER_LEN + 4] = CHANNEL_MAX + 1;
    assert!(
        protocol::check(&bright, Some(30)).is_err(),
        "a channel above TRCC's limit"
    );
    for cmd in (0..=255u8).filter(|c| ![1, 2].contains(c)) {
        let mut m = protocol::handshake();
        m[12] = cmd;
        assert!(protocol::check(&m, Some(30)).is_err(), "command {cmd}");
    }
    for at in (4..20).filter(|i| ![12, 16, 17].contains(i)) {
        let mut m = protocol::handshake();
        m[at] = 1;
        assert!(protocol::check(&m, Some(30)).is_err(), "reserved byte {at}");
    }
    let mut long = protocol::handshake();
    long.push(0);
    assert!(
        protocol::check(&long, None).is_err(),
        "more bytes than the header says"
    );
    let mut with_payload = protocol::handshake();
    with_payload[16] = 1;
    with_payload.push(0);
    assert!(
        protocol::check(&with_payload, None).is_err(),
        "a handshake with a payload"
    );
    assert!(
        protocol::check(&ok[..ok.len() - 3], Some(30)).is_err(),
        "cut off"
    );
    assert!(protocol::check(&[0; 20], None).is_err(), "no magic");
    assert!(protocol::check(&[], None).is_err());

    // The driver's one write path refuses before anything goes out.
    let bus = MockBus::new();
    let mut d = started(&bus, 3);
    assert!(matches!(d.send(&bright), Err(DeviceError::Protocol(_))));
    assert!(d.send(&protocol::leds(&[Rgb::WHITE; 84], 100)).is_err());
    assert!(bus.hid_writes().is_empty());
}

#[test]
fn a_whole_session_sends_only_allowed_messages() {
    for model in [3, 20] {
        let bus = MockBus::new();
        answering(&bus, model);
        let mut d = display(&bus, test_info());
        d.set_option("color", &json!("#ff8000")).unwrap();
        d.start().unwrap();
        let panel = d.panel().unwrap();
        let layout = if panel == Panel::Leds84 {
            "cpu_gpu"
        } else {
            "cycle"
        };
        d.set_mode(&monitor(layout)).unwrap();
        for i in 0..8 {
            let v = format!("{} °C", 20 * i);
            d.set_hw_monitor_slots(&slots(&[
                ("CPU", v.as_str()),
                ("CPU", "100 %"),
                ("GPU", "-- °C"),
                ("GPU", "7 W"),
            ]))
            .unwrap();
            d.set_brightness(100 - 10 * i as u8).unwrap();
            d.set_option(
                "color_mode",
                &json!(if i % 2 == 0 { BY_VALUE } else { ONE_COLOUR }),
            )
            .unwrap();
            d.keepalive().unwrap();
            wait(&bus, 0.7);
        }
        d.set_mode(&LcdMode::Off).unwrap();
        wait(&bus, 1.5);
        d.keepalive().unwrap();
        d.set_mode(&monitor(layout)).unwrap();
        d.stop().unwrap();
        let all = messages(&bus);
        assert!(all.len() > 10);
        assert_eq!(all[0], protocol::handshake());
        for m in &all[1..] {
            assert_eq!(protocol::check(m, Some(panel.leds())), Ok(()));
            assert_eq!(m[12], protocol::CMD_LEDS);
        }
        assert_eq!(
            all.last().unwrap()[HEADER_LEN..],
            vec![0; panel.leds() * 3],
            "dark at stop"
        );
    }
}

#[test]
fn values_take_turns() {
    let bus = MockBus::new();
    let mut d = started(&bus, 3);
    d.set_mode(&monitor("cycle")).unwrap();
    let two = slots(&[("CPU", "45 °C"), ("", ""), ("CPU", "12 %")]);
    let mut units = Vec::new();
    for _ in 0..6 {
        bus.clear_events();
        d.set_hw_monitor_slots(&two).unwrap();
        let f = frames(&bus).pop().unwrap();
        units.push(if lit(&f).contains(&6) { "°C" } else { "%" });
        wait(&bus, 1.0);
    }
    assert_eq!(units, ["°C", "°C", "%", "%", "°C", "°C"]);
    // A second each: they alternate with every update.
    d.set_option("seconds_each", &json!(1)).unwrap();
    let mut units = Vec::new();
    for _ in 0..4 {
        wait(&bus, 1.0);
        bus.clear_events();
        d.set_hw_monitor_slots(&two).unwrap();
        units.push(if lit(&frames(&bus)[0]).contains(&6) {
            "°C"
        } else {
            "%"
        });
    }
    assert!(units.windows(2).all(|w| w[0] != w[1]), "{units:?}");
    // One value: always the first slot.
    d.set_mode(&monitor("single")).unwrap();
    for _ in 0..3 {
        wait(&bus, 1.0);
        bus.clear_events();
        d.set_hw_monitor_slots(&two).unwrap();
        assert!(lit(&frames(&bus)[0]).contains(&6));
    }
}

#[test]
fn updates_are_paced_and_repeated() {
    let bus = MockBus::new();
    let mut d = started(&bus, 3);
    d.set_mode(&monitor("single")).unwrap();
    wait(&bus, 1.0);
    bus.clear_events();
    d.set_hw_monitor_slots(&slots(&[("CPU", "45 °C")])).unwrap();
    d.set_brightness(100).unwrap();
    // The second update waited for TRCC's 156 ms tick.
    assert_eq!(frames(&bus).len(), 2);
    assert_eq!(bus.sleeps(), [MIN_GAP]);
    // The same brightness again sends nothing.
    d.set_brightness(100).unwrap();
    assert_eq!(frames(&bus).len(), 2);
    // Nothing new for a second: the colours go out again.
    bus.clear_events();
    d.keepalive().unwrap();
    assert!(bus.hid_writes().is_empty());
    wait(&bus, 1.0);
    d.keepalive().unwrap();
    assert_eq!(frames(&bus).len(), 1);
}

#[test]
fn off_and_stop_darken_every_led() {
    let bus = MockBus::new();
    let mut d = started(&bus, 3);
    d.set_mode(&monitor("single")).unwrap();
    d.set_hw_monitor_slots(&slots(&[("CPU", "45 °C")])).unwrap();
    bus.clear_events();
    d.set_mode(&LcdMode::Off).unwrap();
    wait(&bus, 1.0);
    d.keepalive().unwrap();
    assert_eq!(frames(&bus), [vec![0; 90], vec![0; 90]]);
    // Brightness changes while off send nothing.
    bus.clear_events();
    d.set_brightness(20).unwrap();
    assert!(bus.hid_writes().is_empty());
    // Off when Candela stops: nothing more to send.
    d.stop().unwrap();
    assert!(bus.hid_writes().is_empty());
    // Showing values when it stops: dark, as trcc-linux leaves it.
    d.start().unwrap();
    d.set_mode(&monitor("single")).unwrap();
    bus.clear_events();
    d.stop().unwrap();
    assert_eq!(frames(&bus), [vec![0; 90]]);
    bus.clear_events();
    d.stop().unwrap();
    assert!(bus.hid_writes().is_empty(), "stopped already");
}

#[test]
fn options_are_checked_and_need_no_io_before_start() {
    let bus = MockBus::new();
    let mut d = display(&bus, test_info());
    d.set_option("model", &json!(LEDS_30)).unwrap();
    d.set_option("color_mode", &json!(ONE_COLOUR)).unwrap();
    d.set_option("color", &json!("#00FF00")).unwrap();
    d.set_option("seconds_each", &json!(90)).unwrap();
    assert!(bus.events().is_empty());
    let value = |key: &str| {
        d.options()
            .into_iter()
            .find(|o| o.key == key)
            .unwrap()
            .value
    };
    assert_eq!(value("model"), json!(LEDS_30));
    assert_eq!(value("color_mode"), json!(ONE_COLOUR));
    assert_eq!(value("color"), json!("#00ff00"));
    assert_eq!(value("seconds_each"), json!(60.0));
    assert!(d.set_option("model", &json!("12 LEDs")).is_err());
    assert!(d.set_option("seconds_each", &json!("x")).is_err());
    assert!(d.set_option("save_to_flash", &json!(true)).is_err());
    // A display that never answers shows in the chosen colour.
    d.start().unwrap();
    d.set_mode(&monitor("single")).unwrap();
    d.set_hw_monitor_slots(&slots(&[("CPU", "45 °C")])).unwrap();
    assert_eq!(frames(&bus).last().unwrap()[..3], [0, 66, 0]);
}
