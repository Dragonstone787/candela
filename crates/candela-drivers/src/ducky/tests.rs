//! Both variants against section 13's golden packets.

use super::*;
use crate::hid_lamparray::descriptor;
use crate::hid_util::MockIo;
use crate::read_only::testing::{Answering, test_info, written};
use candela_core::ZoneLayout;
use std::collections::BTreeSet;

const HALF_RED: Rgb = Rgb::new(0x80, 0, 0);
const HALF_GREEN: Rgb = Rgb::new(0, 0x80, 0);
const HALF_BLUE: Rgb = Rgb::new(0, 0, 0x80);

fn keyboard<I: HidIo>(io: I, model: Model) -> Ducky<I> {
    Ducky::new(io, model, test_info(DRIVER))
}

/// The colour of each LED: `on` for the keys named, black for the rest.
fn colours(d: &Ducky<impl HidIo>, on: &[(&str, Rgb)]) -> Vec<Rgb> {
    d.zones[0]
        .led_names
        .iter()
        .map(|n| on.iter().find(|k| k.0 == n).map_or(Rgb::BLACK, |k| k.1))
        .collect()
}

/// How the keyboards of these tests answer.
type Rule = fn(&[u8]) -> Vec<Vec<u8>>;

/// A One Series answer: the message's own bytes, and to the version question a
/// version.
fn echo(sent: &[u8]) -> Vec<Vec<u8>> {
    let mut a = sent[1..].to_vec();
    if sent[1..3] == [0x12, 0x20] {
        for (i, u) in "1.03".encode_utf16().enumerate() {
            a[8 + 2 * i..10 + 2 * i].copy_from_slice(&u.to_le_bytes());
        }
    }
    vec![a]
}

/// A One Series that answers every message.
fn series() -> (MockIo, Ducky<Answering<Rule>>) {
    let mock = MockIo::new();
    let io = Answering {
        mock: mock.clone(),
        rule: echo as Rule,
    };
    (mock, keyboard(io, Model::Series))
}

#[test]
fn one2_golden_packets() {
    let io = MockIo::new();
    let mut d = keyboard(io.clone(), Model::One2);
    d.start().unwrap();
    assert!(io.writes().is_empty(), "nothing at the start");
    d.write_frame(&colours(&d, &[("Esc", HALF_RED)])).unwrap();
    let all = io.writes();
    assert_eq!(all[0], written("41 01", 64), "before the first frame");
    let w = &all[1..];
    assert_eq!(w.len(), 10, "ten messages a frame");
    assert_eq!(w[0], written("56 81 00 00 01 00 00 00 08 00 00 00 AA AA AA AA", 64));
    assert_eq!(
        w[1],
        written(
            "56 83 00 00 01 00 00 00 80 01 00 C1 00 00 00 00 FF FF FF FF 00 00 00 00 80 00 00",
            64
        )
    );
    assert_eq!(w[2], written("56 83 01 00", 64));
    for (k, packet) in w[2..9].iter().enumerate() {
        assert_eq!(packet[1..5], [0x56, 0x83, k as u8 + 1, 0x00]);
    }
    assert_eq!(w[9], written("51 28 00 00 FF", 64));
    // Nothing gives the keyboard back.
    io.clear();
    d.stop().unwrap();
    assert!(io.writes().is_empty());
    assert!(d.options().is_empty());
}

#[test]
fn one2_colours_land_on_their_led_numbers() {
    let io = MockIo::new();
    let mut d = keyboard(io.clone(), Model::One2);
    // KP Enter is LED 131, the last of the table: stream bytes 393 to 395.
    d.write_frame(&colours(&d, &[("KP Enter", HALF_BLUE), ("Q", HALF_GREEN)]))
        .unwrap();
    let all = io.writes();
    let w = &all[1..];
    // Q is LED 8: stream byte 25, packet 0's colour byte 25.
    assert_eq!(w[1][1 + 24 + 25], 0x80);
    // Stream byte 395 is packet 6's colour byte 395 - 40 - 5 × 60 = 55.
    assert_eq!(w[7][1 + 4 + 55], 0x80);
    assert!(w[8][5..].iter().all(|&b| b == 0), "packet 7 carries no LED");
    assert!(d.write_frame(&[HALF_RED; 3]).is_err());
}

#[test]
fn one2_boards_have_section_9s_keys() {
    let full = keyboard(MockIo::new(), Model::One2);
    let tkl = keyboard(MockIo::new(), Model::One2Tkl);
    assert_eq!(full.zones[0].led_count, 110);
    assert_eq!(tkl.zones[0].led_count, 89);
    assert!(tkl.leds.iter().all(|&n| n < 108));
    let at = |d: &Ducky<MockIo>, name: &str| {
        d.leds[d.zones[0].led_names.iter().position(|n| n == name).unwrap()]
    };
    assert_eq!(
        [at(&full, "Esc"), at(&full, "Calculator"), at(&full, "KP Enter")],
        [0, 108, 131]
    );
    assert_eq!(full.capabilities().notes, [NOTE_ONE2]);
}

/// Question 1: whether the One 2 family keeps a frame isn't known, so it gets
/// still colours, seldom, and none it shows already.
#[test]
fn the_one_2_family_gets_still_colours_only() {
    for model in [Model::One2, Model::One2Tkl] {
        let io = MockIo::new();
        let mut d = keyboard(io.clone(), model);
        let caps = d.capabilities();
        assert_eq!(caps.output.still(), Some(Duration::from_secs(1)), "{model:?}");
        assert_eq!(caps.output.max_fps(), None, "{model:?}");
        assert_eq!(d.still_wear(), candela_core::StillWear::MAY_STORE);
        d.start().unwrap();
        let red = colours(&d, &[("Esc", HALF_RED)]);
        let blue = colours(&d, &[("Esc", HALF_BLUE)]);
        d.write_frame(&red).unwrap();
        assert_eq!(io.writes().len(), 11, "{model:?}: 41 01 and the frame");
        // What it shows already: nothing.
        io.clear();
        d.write_frame(&red).unwrap();
        assert!(io.writes().is_empty(), "{model:?}");
        // A change: the frame, without 41 01.
        d.write_frame(&blue).unwrap();
        let w = io.writes();
        assert_eq!(w.len(), 10, "{model:?}");
        assert_eq!(w[0][1..3], [0x56, 0x81]);
        // Forgotten: 41 01 once, and the same frame again; then the frames alone.
        io.clear();
        d.forget_shown();
        d.write_frame(&blue).unwrap();
        let w = io.writes();
        assert_eq!((w.len(), &w[0]), (11, &written("41 01", 64)), "{model:?}");
        io.clear();
        d.write_frame(&red).unwrap();
        assert_eq!(io.writes().len(), 10, "{model:?}: 41 01 not on every frame");
        // A failed message: the next frame goes out whole, without 41 01.
        io.clear();
        io.fail_writes(1);
        assert!(d.write_frame(&blue).is_err());
        io.clear();
        d.write_frame(&blue).unwrap();
        let w = io.writes();
        assert_eq!((w.len(), &w[0][1..3]), (10, &[0x56, 0x81][..]), "{model:?}");
        // A new start: 41 01 again before the first frame.
        io.clear();
        d.stop().unwrap();
        d.start().unwrap();
        assert!(io.writes().is_empty(), "{model:?}");
        d.write_frame(&blue).unwrap();
        let w = io.writes();
        assert_eq!((w.len(), &w[0]), (11, &written("41 01", 64)), "{model:?}");
    }
    // The One Series stays live.
    let (_, d) = series();
    assert_eq!(d.capabilities().output.max_fps(), Some(MAX_FPS));
}

/// Section 7, step 1.
const OPEN: [&str; 7] = [
    "42 00 00 00 01 00 00 01 01 00 00 00",
    "40 63",
    "41 01",
    "52 00",
    "52 01 01",
    "52 29 01",
    "52 28",
];
/// Section 7, step 3.
const START: [&str; 4] = ["41 01", "51 28 00 00 FE", "41 02", "C0 F0 00 00 01"];

fn hexes<'a>(steps: impl IntoIterator<Item = &'a &'a str>) -> Vec<Vec<u8>> {
    steps.into_iter().map(|h| written(h, 64)).collect()
}

#[test]
fn series_golden_packets() {
    let (mock, mut d) = series();
    // Opening: the open sequence, then the version question.
    assert_eq!(d.open_series().unwrap(), "1.03");
    assert_eq!(mock.writes(), hexes(OPEN.iter().chain(&["12 20"])));
    // The first start: not the open sequence again.
    mock.clear();
    d.start().unwrap();
    assert_eq!(mock.writes(), hexes(&START));
    mock.clear();
    // The whole board half-bright green: one fill message.
    let green = vec![HALF_GREEN; d.leds.len()];
    d.write_frame(&green).unwrap();
    assert_eq!(mock.writes(), [written("C0 00 00 00 00 80 00", 64)]);
    // Esc half-bright red and F1 half-bright blue: those two only.
    mock.clear();
    let mut two = green.clone();
    for (name, c) in [("Esc", HALF_RED), ("F1", HALF_BLUE)] {
        two[d.zones[0].led_names.iter().position(|n| n == name).unwrap()] = c;
    }
    d.write_frame(&two).unwrap();
    assert_eq!(
        mock.writes(),
        [written("C0 01 02 00 60 80 00 00 61 00 00 80", 64)]
    );
    // Unchanged: nothing; forgotten: everything again.
    mock.clear();
    d.write_frame(&two).unwrap();
    assert!(mock.writes().is_empty());
    d.forget_shown();
    d.write_frame(&two).unwrap();
    assert_eq!(mock.writes().len(), d.leds.len().div_ceil(15));
    mock.clear();
    d.stop().unwrap();
    assert_eq!(mock.writes(), [written("41", 64)]);
    assert_eq!(d.capabilities().notes, [NOTE_SERIES]);
    // A later start (after a wake): from step 1.
    mock.clear();
    d.start().unwrap();
    assert_eq!(mock.writes(), hexes(OPEN.iter().chain(&START)));
}

/// Question 6's answer: a One Series that gives no version after the open sequence
/// gets `41 00`, as at a stop, and isn't opened.
#[test]
fn a_one_series_without_a_version_is_given_back() {
    let mock = MockIo::new();
    let io = Answering {
        mock: mock.clone(),
        rule: (|sent: &[u8]| vec![sent[1..].to_vec()]) as Rule,
    };
    let mut d = keyboard(io, Model::Series);
    assert!(matches!(d.open_series(), Err(DeviceError::Protocol(_))));
    let w = mock.writes();
    assert_eq!(w[..8], hexes(OPEN.iter().chain(&["12 20"])));
    assert_eq!(w[8..], [written("41", 64)]);
    assert!(!d.sequenced);
    // Silence: given back all the same, and the reason is the first silence.
    let mock = MockIo::new();
    let mut d = keyboard(mock.clone(), Model::Series);
    assert!(matches!(d.open_series(), Err(DeviceError::Disconnected)));
    let first = written("42 00 00 00 01 00 00 01 01 00 00 00", 64);
    assert_eq!(mock.writes(), [first.clone(), first, written("41", 64), written("41", 64)]);
    assert!(d.lost_because().unwrap().contains("[42,"), "{:?}", d.lost_because());
}

#[test]
fn series_paints_at_most_15_leds_a_message() {
    let (mock, mut d) = series();
    let all: Vec<Rgb> = (0..d.leds.len()).map(|i| Rgb::new(i as u8, 1, 2)).collect();
    d.write_frame(&all).unwrap();
    let w = mock.writes();
    // 107 keys until the layout is set: 8 messages.
    assert_eq!(w.len(), 8);
    let mut painted = BTreeSet::new();
    for m in &w {
        let count = usize::from(m[3]);
        assert!((1..=15).contains(&count));
        for led in m[5..5 + 4 * count].chunks(4) {
            assert!(painted.insert(led[0]), "LED {} twice", led[0]);
        }
    }
    assert_eq!(painted, d.leds.iter().copied().collect());
}

#[test]
fn a_refused_or_missing_answer_is_asked_once_more_then_the_keyboard_is_given_up() {
    let mock = MockIo::new();
    let io = Answering {
        mock: mock.clone(),
        rule: |sent: &[u8]| {
            let mut a = sent[1..].to_vec();
            a[..2].copy_from_slice(&[0xFF, 0xAA]);
            vec![a]
        },
    };
    let mut d = keyboard(io, Model::Series);
    assert!(matches!(d.start(), Err(DeviceError::Disconnected)));
    assert_eq!(mock.writes().len(), 2);
    assert!(d.lost_because().unwrap().contains("refused"));
    // Silence: the same.
    let mock = MockIo::new();
    let mut d = keyboard(mock.clone(), Model::Series);
    assert!(matches!(d.firmware(), Err(DeviceError::Disconnected)));
    assert_eq!(mock.writes(), [written("12 20", 64), written("12 20", 64)]);
    assert!(d.lost_because().unwrap().contains("didn't answer"));
}

#[test]
fn a_version_answer_must_be_text() {
    assert_eq!(wire::firmware_text(&[0; 64]), None);
    let mut a = [0u8; 64];
    a[8..12].copy_from_slice(&[0x01, 0x00, 0x41, 0x00]);
    assert_eq!(wire::firmware_text(&a), None, "a control character");
    a[8] = b'V';
    assert_eq!(wire::firmware_text(&a).as_deref(), Some("VA"));
    a[9] = 0x30;
    assert_eq!(wire::firmware_text(&a), None, "not ASCII");
}

#[test]
fn the_key_layout_decides_the_keys_only_one_board_has() {
    let (mock, mut d) = series();
    let names = |d: &Ducky<_>| -> Vec<String> { d.zones[0].led_names.clone() };
    assert_eq!(d.zones[0].led_count, 107);
    let [o] = &d.options()[..] else { panic!("one option") };
    assert_eq!((o.key.as_str(), &o.value), (OPT_LAYOUT, &serde_json::json!(LAYOUT_UNSET)));
    d.set_option(OPT_LAYOUT, &serde_json::json!("ANSI")).unwrap();
    assert_eq!(d.zones[0].led_count, 108);
    assert!(names(&d).contains(&"\\".to_string()) && !names(&d).contains(&"#".to_string()));
    d.set_option(OPT_LAYOUT, &serde_json::json!("ISO")).unwrap();
    assert_eq!(d.zones[0].led_count, 109);
    assert!(!names(&d).contains(&"\\".to_string()) && names(&d).contains(&"#".to_string()));
    assert!(d.set_option(OPT_LAYOUT, &serde_json::json!("JIS")).is_err());
    assert!(d.set_option("other", &serde_json::json!("ISO")).is_err());
    assert!(mock.writes().is_empty(), "a layout sends nothing");
}

#[test]
fn every_key_has_a_place_and_a_number_of_its_own() {
    let boards = [
        (Model::One2, Layout::Unset, 110),
        (Model::One2Tkl, Layout::Unset, 89),
        (Model::Series, Layout::Unset, 107),
        (Model::Series, Layout::Ansi, 108),
        (Model::Series, Layout::Iso, 109),
    ];
    for (model, layout, count) in boards {
        let (zone, leds) = board(model, layout);
        assert_eq!((zone.led_count, leds.len()), (count, count), "{model:?} {layout:?}");
        let ZoneLayout::Matrix { map, width, height } = &zone.layout else {
            panic!("a keyboard is a matrix");
        };
        assert!(*width <= 22 && *height <= 6, "{model:?}");
        assert_eq!(map.iter().flatten().count(), count, "{model:?}: two keys in one place");
        assert_eq!(leds.iter().collect::<BTreeSet<_>>().len(), count);
        assert_eq!(zone.led_names.iter().collect::<BTreeSet<_>>().len(), count);
    }
    let (zone, leds) = board(Model::Series, Layout::Iso);
    let at = |name: &str| leds[zone.led_names.iter().position(|n| n == name).unwrap()];
    assert_eq!([at("`"), at("Esc"), at("P1"), at("P4"), at("#")], [0, 96, 110, 108, 119]);
    assert!(leds.iter().all(|&n| usize::from(n) < wire::SERIES_LEDS));
}

/// Section 11 and everything else: nothing but each variant's messages.
#[test]
fn nothing_else_can_go_out() {
    for model in [Model::One2, Model::Series] {
        let mock = MockIo::new();
        let mut d = keyboard(mock.clone(), model);
        for first in 0..=255u8 {
            for second in [0x00, 0x01, 0x02, 0x20, 0x28, 0x55, 0x81, 0x83] {
                // Byte 2 is no packet number, no LED count and no fill's 00.
                let m = message(&[first, second, 0x5A, 0x00, 0x07]);
                let _ = d.send(&m);
            }
        }
        // Not one of those is a message of either variant.
        assert!(mock.writes().is_empty(), "{model:?}");
        let forbidden = [
            "50 55",
            "51 30 01",
            "51 A8",
            "51 29",
            "51 2B",
            "51 28 00 00 E1",
            "51 28 00 00 01",
            "51 28 00 00 02 01",
            "41 03",
        ];
        for hex in forbidden {
            let m: Message = crate::read_only::testing::packet(hex, 64).try_into().unwrap();
            assert!(d.send(&m).is_err(), "{model:?} {hex}");
        }
        assert!(mock.writes().is_empty());
    }
    let refused = |model, hex: &str| {
        let mut d = keyboard(MockIo::new(), model);
        let m: Message = crate::read_only::testing::packet(hex, 64).try_into().unwrap();
        d.send(&m).is_err()
    };
    // Each variant's own messages only.
    for hex in ["41 00", "41 02", "51 28 00 00 FE", "12 20", "C0 00 00 00 01 02 03"] {
        assert!(refused(Model::One2, hex), "{hex}");
    }
    for hex in ["51 28 00 00 FF", "56 83 01 00 FF", "56 81 00 00 01"] {
        assert!(refused(Model::Series, hex), "{hex}");
    }
    // The One 2: no packet 8, no colour past LED 131.
    assert!(refused(Model::One2, "56 83 08 00"));
    let mut m = message(&[0x56, 0x83, 0x06, 0x00]);
    m[4 + 55] = 1;
    assert!(!refused_message(Model::One2, &m));
    m[4 + 56] = 1;
    assert!(refused_message(Model::One2, &m));
    // The One Series: 1 to 15 LEDs, numbers below 120, nothing after them, and a
    // fill with nothing after its colour.
    assert!(refused(Model::Series, "C0 01 00 00"));
    assert!(refused(Model::Series, "C0 01 01 00 78 01 02 03"));
    assert!(!refused(Model::Series, "C0 01 01 00 77 01 02 03"));
    assert!(refused(Model::Series, "C0 01 01 00 77 01 02 03 01"));
    assert!(refused(Model::Series, "C0 01 01 01 77 01 02 03"));
    assert!(refused(Model::Series, "C0 00 00 00 01 02 03 04"));
    let mut sixteen = message(&[0xC0, 0x01, 16, 0x00]);
    assert!(refused_message(Model::Series, &sixteen));
    sixteen[2] = 15;
    assert!(!refused_message(Model::Series, &sixteen));
}

fn refused_message(model: Model, m: &Message) -> bool {
    keyboard(MockIo::new(), model).send(m).is_err()
}

#[test]
fn only_the_exact_ids_on_interface_1_are_opened() {
    assert_eq!(admit(0x04D9, 0x0348, 1), Ok(Model::One2));
    assert_eq!(admit(0x04D9, 0x0356, 1), Ok(Model::One2Tkl));
    assert_eq!(admit(0x04D9, 0x0245, 1), Ok(Model::Series));
    assert!(admit(0x04D9, 0x0348, 0).is_err());
    assert!(admit(0x04D9, 0x0349, 1).is_err());
    assert!(admit(0x1234, 0x0348, 1).is_err());
    // The firmware-update ids: never, whatever matched them.
    for pid in [0x1348, 0x1356, 0x1245] {
        let why = admit(0x04D9, pid, 1).unwrap_err();
        assert!(why.contains("never opens it"), "{why}");
        assert!(SUPPORTED.iter().all(|e| e.pid != Some(pid)));
        let matcher = crate::Matcher::new(&[]);
        for (number, page) in [(0, 0xFF00), (1, 0xFF00), (1, 0x0001), (2, 0x000C)] {
            let i = crate::Interface::new(0x04D9, pid, number, page, 1, "/dev/hidraw1");
            assert!(matcher.find(&i).is_none(), "{pid:04x}");
        }
    }
    // Every entry is exact, on interface 1; the One Series on page FF00.
    for e in SUPPORTED {
        assert!(e.pid.is_some() && e.interface == Some(1) && e.experimental);
        assert_eq!(e.usage_page.is_some(), e.pid == Some(0x0245));
    }
}

/// A vendor collection on `page` with 64-byte reports of these kinds, no report id.
fn reports(page: u16, input: bool, output: bool) -> Vec<descriptor::Field> {
    let [lo, hi] = page.to_le_bytes();
    let mut d = vec![
        0x06, lo, hi, 0x09, 0x01, 0xA1, 0x01, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, 0x40,
    ];
    if input {
        d.extend([0x09, 0x01, 0x81, 0x02]);
    }
    if output {
        d.extend([0x09, 0x01, 0x91, 0x02]);
    }
    d.push(0xC0);
    descriptor::parse(&d).unwrap()
}

#[test]
fn collections_are_told_apart_by_their_reports() {
    use Variant::{One2, OneSeries};
    assert!(fits(One2, &reports(0xFF00, false, true)));
    assert!(fits(One2, &reports(0xFF31, true, true)));
    assert!(!fits(One2, &reports(0xFF00, true, false)));
    assert!(fits(OneSeries, &reports(0xFF00, true, true)));
    assert!(!fits(OneSeries, &reports(0xFF00, false, true)), "no answers");
    assert!(!fits(OneSeries, &reports(0xFF01, true, true)), "another page");
    // Reports with an id, or of another length.
    let with_id = crate::laptop_usb::tests::descriptor(Kind::Output, Some(1), 64);
    assert!(!fits(One2, &descriptor::parse(&with_id).unwrap()));
    let short = crate::laptop_usb::tests::descriptor(Kind::Output, None, 32);
    assert!(!fits(One2, &descriptor::parse(&short).unwrap()));
}
