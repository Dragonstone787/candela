//! Tests from the golden packets of `docs/protocols/alienfx.md` (section 13, named
//! G1 to G17 as there).

use super::elc::{self, Elc};
use super::maps::{self, Map};
use super::messages::{self, Form, Gate, MAX_PAIRS, MAX_ZONES, Speaks};
use super::older::{self, Older};
use super::*;
use crate::hid_util::MockIo;
use crate::laptop_usb::tests::{descriptor, packet};
use candela_core::{Resend, Rgb, ZoneLayout};
use serde_json::json;

const RED: Rgb = Rgb::new(0xFF, 0, 0);
const BLUE: Rgb = Rgb::new(0, 0, 0xFF);
const BLACK: Rgb = Rgb::new(0, 0, 0);

const BEGIN: &str = "00 03 21 00 01 FF FF";
const PLAY: &str = "00 03 21 00 03 FF FF";
const REFUSED: &str = "00 03 21 00 03 FF FF FF";
const DONE: &str = "00 03 23 00 00 00";

const NOW: elc::Timing = elc::Timing {
    poll: Duration::ZERO,
    reply: Duration::ZERO,
    settle: Duration::ZERO,
    settle_poll: Duration::ZERO,
};
const NOW_OLDER: older::Timing = older::Timing {
    poll: Duration::ZERO,
    restart: Duration::ZERO,
};

fn meta() -> Meta {
    Meta {
        id: format!("{DRIVER}:test"),
        location: "/dev/hidraw7".into(),
        serial: Some("00.01".into()),
    }
}

fn e(hex: &str) -> Vec<u8> {
    packet(hex, ELC_LEN)
}

fn reply(io: &MockIo, route: Route, hex: &str) {
    match route {
        Route::Feature => io.push_feature_reply(e(hex)),
        Route::Output => io.push_input_reply(e(hex)),
    }
}

fn sent(io: &MockIo, route: Route) -> Vec<Vec<u8>> {
    match route {
        Route::Feature => io.features(),
        Route::Output => io.control_outputs(),
    }
}

/// A started controller that reported this configuration, its reads forgotten and
/// `replies` answers to come.
fn running_on(route: Route, config: &str, replies: usize) -> (Elc<MockIo>, MockIo) {
    let io = MockIo::new();
    reply(&io, route, "00 03 20 00 01 01 0A");
    reply(&io, route, &format!("00 03 20 02 {config}"));
    let mut dev = Elc::connect(io.clone(), route, meta(), NOW).unwrap();
    dev.start().unwrap();
    io.clear();
    for _ in 0..replies {
        reply(&io, route, DONE);
    }
    (dev, io)
}

fn running(config: &str) -> (Elc<MockIo>, MockIo) {
    running_on(Route::Feature, config, 400)
}

fn leds(dev: &dyn Device) -> usize {
    dev.zones().iter().map(|z| z.led_count).sum()
}

// --- Which devices ---------------------------------------------------------------

#[test]
fn only_the_listed_controllers_are_opened_and_never_a_monitor() {
    let matcher = crate::Matcher::new(&[]);
    let on = |vid, pid, number| {
        let iface = crate::Interface::new(vid, pid, number, 0xFF00, 1, "/dev/hidraw3");
        matcher
            .find(&iface)
            .is_some_and(|m| m.entry.driver == DRIVER)
    };
    for pid in [0x0526, 0x0527, 0x0528, 0x0529, 0x0530, 0x0550, 0x0551] {
        assert!(on(0x187C, pid, 0), "{pid:04x}");
        assert!(!on(0x187C, pid, 1), "{pid:04x}");
    }
    let never = [
        (0x187C, 0x1009),
        (0x187C, 0x100B),
        (0x187C, 0x100E),
        (0x187C, 0x1013),
        (0x187C, 0x1020),
        (0x187C, 0x0525),
        (0x0424, 0x2514),
        (0x0D62, 0x0A1C),
        (0x04F2, 0x1830),
        (0x0461, 0x4EC0),
    ];
    for (vid, pid) in never {
        assert!(!on(vid, pid, 0), "{vid:04x}:{pid:04x}");
    }
    assert!(SUPPORTED.iter().all(|e| e.experimental && e.pid.is_some()));
}

#[test]
fn the_report_length_decides_what_is_opened() {
    let both = |payload| {
        let mut d = descriptor(Kind::Input, None, payload);
        d.extend(descriptor(Kind::Output, None, payload));
        d
    };
    assert_eq!(check_reports(0x0550, &both(33)), Ok(Found::Elc));
    // A monitor's reports, and an old controller's under the new id.
    assert!(check_reports(0x0550, &both(64)).is_err());
    assert!(check_reports(0x0551, &descriptor(Kind::Output, Some(2), 8)).is_err());
    assert!(check_reports(0x0550, &descriptor(Kind::Output, None, 33)).is_err());
    let old = |payload| check_reports(0x0528, &descriptor(Kind::Output, Some(2), payload));
    assert_eq!(old(8), Ok(Found::Older(Form::Nine)));
    assert_eq!(old(11), Ok(Found::Older(Form::Twelve)));
    assert!(old(64).is_err());
    assert!(check_reports(0x0528, &both(33)).is_err());
}

// --- AW-ELC ----------------------------------------------------------------------

#[test]
fn it_reads_the_firmware_and_the_platform_first() {
    for route in [Route::Feature, Route::Output] {
        let io = MockIo::new();
        // The first look comes too early: still a copy of the request.
        reply(&io, route, "00 03 20 00");
        reply(&io, route, "00 03 20 00 01 01 0A");
        // The late answer to the first request, then the real one.
        reply(&io, route, "00 03 20 00 01 01 0A");
        reply(&io, route, "00 03 20 02 08 11 46");
        let dev = Elc::connect(io.clone(), route, meta(), NOW).unwrap();
        let (g1, g2) = (e("00 03 20 00"), e("00 03 20 02"));
        assert_eq!(sent(&io, route), [g1.clone(), g1, g2.clone(), g2]);
        assert!(io.writes().is_empty(), "the interrupt pipe isn't used");
        let info = dev.info();
        assert_eq!(info.firmware.as_deref(), Some("1.1.10"));
        assert_eq!(
            (info.vendor.as_str(), info.name.as_str()),
            ("Alienware", "Aurora ACT1250")
        );
        assert_eq!(leds(&dev), 63);
        assert!(dev.options().is_empty());
    }
}

#[test]
fn newer_firmware_answers_with_another_marker() {
    let io = MockIo::new();
    io.push_feature_reply(e("00 83 20 00 02 01 13"));
    io.push_feature_reply(e("00 83 20 02 08 12 65"));
    let dev = Elc::connect(io, Route::Feature, meta(), NOW).unwrap();
    assert_eq!(dev.info().firmware.as_deref(), Some("2.1.19"));
    assert_eq!(leds(&dev), 101);
}

#[test]
fn a_controller_that_says_nothing_is_not_driven() {
    let silent = MockIo::new();
    assert!(Elc::connect(silent.clone(), Route::Feature, meta(), NOW).is_err());
    assert!(silent.features().iter().all(|r| r[2] == 0x20));
    // Only zeros, or only copies.
    for answer in ["00 00", "00 03 20 02"] {
        let io = MockIo::new();
        for _ in 0..10 {
            io.push_feature_reply(e(answer));
        }
        assert!(Elc::connect(io, Route::Feature, meta(), NOW).is_err());
    }
}

/// G8, with G3, G5 and G7.
#[test]
fn a_frame_is_one_unsaved_program() {
    for route in [Route::Feature, Route::Output] {
        // The count it reports is wrong; its own table counts.
        let (mut dev, io) = running_on(route, "0C 01 01", 100);
        dev.write_frame(&[RED, RED, RED, BLUE]).unwrap();
        let g8 = [
            e(BEGIN),
            e("00 03 23 01 00 03 00 01 02"),
            e("00 03 24 00 07 D0 00 FA FF 00 00"),
            e("00 03 23 01 00 01 03"),
            e("00 03 24 00 07 D0 00 FA 00 00 FF"),
            e(PLAY),
        ];
        assert_eq!(sent(&io, route), g8);
        // Unchanged: nothing goes out, and nobody asks for a repeat.
        io.clear();
        dev.write_frame(&[RED, RED, RED, BLUE]).unwrap();
        assert!(sent(&io, route).is_empty());
        assert_eq!((dev.resend().first, dev.resend().every), (None, None));
        // After sleep (stop, start) the whole frame goes out again.
        dev.stop().unwrap();
        assert!(sent(&io, route).is_empty(), "the last frame stays");
        dev.start().unwrap();
        dev.write_frame(&[RED, RED, RED, BLUE]).unwrap();
        assert_eq!(sent(&io, route), g8);
    }
}

/// G4, G6 and G10.
#[test]
fn selections_and_black_are_the_descriptions() {
    assert_eq!(messages::select(&[0]).to_vec(), e("00 03 23 01 00 01 00"));
    let zones: Vec<u8> = (0..25).collect();
    assert_eq!(
        messages::select(&zones).to_vec(),
        e("00 03 23 01 00 19 00 01 02 03 04 05 06 07 08 09 \
           0A 0B 0C 0D 0E 0F 10 11 12 13 14 15 16 17 18")
    );
    let (mut dev, io) = running("0C 01 04");
    dev.write_frame(&[BLACK; 4]).unwrap();
    assert_eq!(io.features()[2], e("00 03 24 00 07 D0 00 FA 01 01 01"));
}

/// Every frame fits the pickiest firmware, whatever its colours.
#[test]
fn a_colourful_frame_is_merged_into_thirteen_pairs() {
    let (mut dev, io) = running("08 12 65");
    let n = leds(&dev);
    let rainbow: Vec<Rgb> = (0..n)
        .map(|i| Rgb::new((i * 2) as u8, 255 - (i * 2) as u8, (i % 7) as u8))
        .collect();
    dev.write_frame(&rainbow).unwrap();
    let reports = io.features();
    let selects: Vec<_> = reports.iter().filter(|r| r[2] == 0x23).collect();
    assert_eq!(selects.len(), MAX_PAIRS);
    let mut zones: Vec<u8> = selects
        .iter()
        .flat_map(|r| r[6..6 + usize::from(r[5])].to_vec())
        .collect();
    zones.sort_unstable();
    let mut all = dev.zones().iter().map(|z| z.led_count).sum::<usize>();
    assert_eq!(zones.len(), all, "every light once");
    zones.dedup();
    assert_eq!(zones.len(), all);
    // One colour for all: as few selections as the lights need.
    io.clear();
    dev.write_frame(&vec![RED; n]).unwrap();
    all = all.div_ceil(MAX_ZONES);
    assert_eq!(io.features().len(), 2 + 2 * all);
    // The closest colours merge, not distant ones.
    let map: Vec<Vec<u8>> = (0..14).map(|i| vec![i]).collect();
    let mut colours: Vec<Rgb> = (0..14).map(|i| Rgb::new(i * 18, 0, 0)).collect();
    colours[13] = Rgb::new(2, 0, 0);
    let program = elc::program(&map, &colours);
    assert_eq!(program.len(), 13);
    assert_eq!(program[0], (vec![0, 13], Rgb::new(2, 1, 1)));
}

#[test]
fn a_refused_program_is_told_and_not_repeated() {
    let (mut dev, io) = running_on(Route::Feature, "0C 01 04", 3);
    io.push_feature_reply(e(REFUSED));
    dev.write_frame(&[RED; 4]).unwrap();
    assert!(dev.warning().unwrap().contains("refused"));
    io.clear();
    dev.write_frame(&[RED; 4]).unwrap();
    assert!(io.features().is_empty());
    // The next change goes out, and copies as replies are fine.
    for r in [BEGIN, "00 03 23 01", "00 03 24 00", PLAY] {
        io.push_feature_reply(e(r));
    }
    dev.write_frame(&[BLUE; 4]).unwrap();
    assert_eq!(io.features().len(), 4);
    assert_eq!(dev.warning(), None);
}

#[test]
fn a_silent_controller_is_given_up_with_its_program_finished() {
    let (mut dev, io) = running_on(Route::Feature, "0C 01 04", 2);
    let err = dev.write_frame(&[RED; 4]).unwrap_err();
    assert!(matches!(err, DeviceError::Disconnected), "{err}");
    assert!(dev.lost_because().is_some());
    assert_eq!(io.features().last().unwrap(), &e(PLAY));
}

#[test]
fn an_unknown_platform_gets_numbered_lights_until_a_model_is_picked() {
    let (mut dev, io) = running("13 01 46");
    assert_eq!(leds(&dev), 70);
    assert!(
        dev.capabilities()
            .notes
            .iter()
            .any(|n| n.contains("power button"))
    );
    dev.set_option("model", &json!("Alienware m17 R5")).unwrap();
    assert_eq!(leds(&dev), 3);
    dev.write_frame(&[RED; 3]).unwrap();
    // Without zone 2, the power button.
    assert_eq!(io.features()[1], e("00 03 23 01 00 03 00 01 03"));
    assert!(dev.set_option("model", &json!("Another")).is_err());
    assert!(dev.set_option("other", &json!(1)).is_err());
    dev.set_option("model", &json!("Not listed")).unwrap();
    assert_eq!(leds(&dev), 70);
    // A desktop's zones stay below the count; a laptop's needn't.
    dev.set_option("model", &json!("Alienware Aurora R16"))
        .unwrap();
    assert_eq!(leds(&dev), 63);
    let (mut small, _) = running("0E 20 04");
    small.set_option("model", &json!("Dell G5 5515")).unwrap();
    assert_eq!(leds(&small), 4);
}

#[test]
fn the_maps_name_each_light_once_and_leave_the_power_button_out() {
    let platforms = maps::PLATFORMS.iter().map(|p| &p.1);
    for model in platforms.chain(maps::MODELS) {
        let map = Map::of(model, None);
        let mut lights = map.lights();
        lights.sort_unstable();
        let n = lights.len();
        lights.dedup();
        assert_eq!(lights.len(), n, "{}", model.name);
        assert_eq!(
            map.leds.len(),
            map.zones.iter().map(|z| z.led_count).sum::<usize>()
        );
    }
    let has = |m, light| Map::of(m, None).lights().contains(&light);
    let model = |name| maps::MODELS.iter().find(|m| m.name == name).unwrap();
    assert!(!has(maps::platform(0x0104).unwrap(), 3));
    assert!(!has(model("Alienware 17 R5"), 3));
    assert!(!has(model("Alienware m15 R1"), 1));
    assert!(!has(model("Alienware x17 R1"), 0));
    for name in [
        "Alienware m15 R2",
        "Alienware m15 R3/R4",
        "Alienware m17 R5",
    ] {
        assert!(!has(model(name), 2), "{name}");
    }
    for name in [
        "Alienware m16 R1",
        "Alienware m16 R2",
        "Alienware m18",
        "Alienware m18 R2",
    ] {
        assert!(!has(model(name), 4), "{name}");
    }
}

#[test]
fn the_rings_go_round() {
    let aurora = Map::of(maps::platform(0x0811).unwrap(), None);
    let ZoneLayout::Points { points } = &aurora.zones[0].layout else {
        panic!("points")
    };
    let at = |zone: u8| points[aurora.leds.iter().position(|l| l[0] == zone).unwrap()];
    // Heights 1 and 30 of both sides.
    assert_eq!((at(42), at(59)), ([1.0, 0.0], [0.0, 0.0]));
    assert_eq!((at(5), at(12)), ([1.0, 1.0], [0.0, 1.0]));
    // The head is one light of three LEDs.
    assert!(aurora.leds.contains(&vec![63, 64, 65]));
    let area51 = Map::of(maps::platform(0x0812).unwrap(), None);
    assert_eq!(area51.zones[0].led_count, 88);
    assert_eq!(area51.zones[0].layout, ZoneLayout::Ring);
    assert_eq!(
        area51.leds[87],
        [0x00],
        "counter-clockwise from the top it is first"
    );
    let mut all = area51.lights();
    all.sort_unstable();
    assert_eq!(all, (0..101).collect::<Vec<u8>>());
}

// --- The older controllers -------------------------------------------------------

fn older(pid: u16, form: Form, statuses: &[u8]) -> (Older<MockIo>, MockIo) {
    let io = MockIo::new();
    io.push_input_reply([0x10]);
    let model = maps::older(pid).unwrap();
    let mut dev = Older::connect(io.clone(), form, model, meta(), NOW_OLDER).unwrap();
    assert_eq!(io.control_outputs(), [packet("02 06", form.len())]);
    io.clear();
    dev.start().unwrap();
    for &s in statuses {
        io.push_input_reply([s]);
    }
    (dev, io)
}

/// G11 to G15, on a 17 R3.
#[test]
fn nine_byte_frames_are_the_descriptions() {
    let (mut dev, io) = older(0x0528, Form::Nine, &[0x11, 0x10, 0x10]);
    let mut frame = vec![BLACK; leds(&dev)];
    let map = Map::of(maps::older(0x0528).unwrap(), None);
    let speaker = map.leds.iter().position(|l| l[0] == 11).unwrap();
    frame[speaker] = RED;
    dev.write_frame(&frame).unwrap();
    let p = |hex| packet(hex, 9);
    assert_eq!(
        io.control_outputs(),
        [
            p("02 07 04"),
            p("02 06"),
            p("02 06"),
            // Every other light: 000F keys, 2000, 20, 40 and 1000.
            p("02 03 01 00 30 6F"),
            p("02 04"),
            p("02 03 02 00 08 00 F0"),
            p("02 04"),
            p("02 05"),
            p("02 06"),
        ]
    );
    assert_eq!(
        Form::Nine.colour(1, 0x800, RED),
        packet("02 03 01 00 08 00 F0 00 00", 9)
    );
    // A change below its 16 levels isn't one.
    io.clear();
    frame[speaker] = Rgb::new(0xF5, 0x05, 0);
    dev.write_frame(&frame).unwrap();
    assert!(io.control_outputs().is_empty());
}

/// G16 and G17, on a 17 R4.
#[test]
fn twelve_byte_frames_are_the_descriptions() {
    let (mut dev, io) = older(0x0530, Form::Twelve, &[0x10, 0x10]);
    let orange = Rgb::new(0xFF, 0x80, 0);
    let mut frame = vec![BLACK; leds(&dev)];
    frame[..4].fill(orange);
    dev.write_frame(&frame).unwrap();
    let p = |hex| packet(hex, 12);
    let out = io.control_outputs();
    assert_eq!(out[0], p("02 07 04"));
    assert_eq!(
        out[2..5],
        [
            p("02 03 01 00 00 0F FF 80 00 00 00 00"),
            p("02 04"),
            p("02 03 02 00 7C E0")
        ]
    );
    assert_eq!(out[6..], [p("02 05"), p("02 06")]);
    assert!(io.writes().is_empty() && io.features().is_empty());
    let resend = dev.resend();
    assert_eq!((resend.first, resend.every), (Resend::DEFAULT.first, None));
}

#[test]
fn an_old_controller_that_reset_itself_gets_the_frame_again() {
    let (mut dev, io) = older(0x0529, Form::Twelve, &[0x10, 0x01, 0x10, 0x10]);
    dev.write_frame(&vec![RED; leds(&dev)]).unwrap();
    let resets = io.control_outputs().iter().filter(|r| r[1] == 7).count();
    assert_eq!(resets, 2);
}

#[test]
fn an_old_controller_that_fails_is_left_alone() {
    let (mut dev, io) = older(0x0529, Form::Twelve, &[0x12]);
    let frame = vec![RED; leds(&dev)];
    let err = dev.write_frame(&frame).unwrap_err();
    assert!(matches!(err, DeviceError::NotAnswering(_)), "{err}");
    assert_eq!(io.control_outputs().len(), 2, "nothing is repeated");
    let err = dev.write_frame(&frame).unwrap_err();
    assert!(matches!(err, DeviceError::Disconnected), "{err}");
    assert!(dev.lost_because().is_some());
}

#[test]
fn old_controllers_power_and_status_lights_are_left_out() {
    let mask = |pid| {
        let lights = Map::of(maps::older(pid).unwrap(), None).lights();
        lights.iter().fold(0u32, |m, l| m | 1 << l)
    };
    assert_eq!(mask(0x0530) & 0x000100, 0);
    assert_eq!(mask(0x0529) & 0x000100, 0);
    assert_eq!(mask(0x0528) & 0x000380, 0);
    assert_eq!(mask(0x0527) & 0x000780, 0);
    assert_eq!(mask(0x0526) & 0x000400, 0);
}

// --- The allow-list --------------------------------------------------------------

/// Everything section 11 forbids or leaves out, and near misses of what is allowed.
#[test]
fn nothing_else_passes_the_gate() {
    let mut gate = Gate::new(Speaks::Elc {
        zones: (0..=255).collect(),
    });
    gate.open();
    let refused = [
        "00 03 21 00 02 FF FF",
        "00 03 21 00 02 00 61",
        "00 03 21 00 04 FF FF",
        "00 03 21 00 04 00 61",
        "00 03 21 00 05 00 00",
        "00 03 21 00 06 00 61",
        "00 03 21 00 07 00 08",
        "00 03 21 00 01 00 08",
        "00 03 21 00 03 00 61",
        "00 03 21 00 01 FF FF 00 01",
        "00 03 22 00 01 00 5B",
        "00 03 22 00 02 00 5C",
        "00 03 FF",
        "00 03 25",
        "00 03 26 64 00 01 00",
        "00 03 27 FF 00 00 00 01 00",
        "00 03 28",
        "00 03 20 01",
        "00 03 20 04",
        "00 03 23 01 00 00",
        "00 03 23 01 00 02 05 05",
        "00 03 23 01 00 01 05 06",
        "00 03 23 00 00 01 05",
        "00 03 24 01 07 D0 00 FA FF 00 00",
        "00 03 24 00 07 D0 00 FA 00 00 00",
        "00 03 24 00 07 D0 00 FA FF 00 00 01",
        "00 83 21 00 01 FF FF",
        "01 03 21 00 01 FF FF",
    ];
    for hex in refused {
        assert!(gate.check(&e(hex)).is_err(), "{hex}");
    }
    assert!(gate.check(&packet(BEGIN, 33)).is_err());
    assert!(gate.check(&packet(BEGIN, 65)).is_err());
    assert!(gate.check(&[]).is_err());
    // Any single command byte: only the four of section 6.
    for command in 0..=255u8 {
        let mut r = e("00 03");
        r[2] = command;
        assert_eq!(gate.check(&r).is_ok(), command == 0x20, "{command:02X}");
    }
    // Only the model's zones.
    gate.set_zones(vec![0, 1]);
    assert!(gate.check(&messages::select(&[0, 1])).is_ok());
    assert!(gate.check(&messages::select(&[0, 2])).is_err());

    for form in [Form::Nine, Form::Twelve] {
        let mut gate = Gate::new(Speaks::Older { form, mask: 0x4C6F });
        gate.open();
        let refused = [
            "02 01 01 00 00 01",
            "02 02 01 00 00 01",
            "02 07 01",
            "02 07 02",
            "02 07 03",
            "02 08 01",
            "02 09",
            "02 0E 00 C8",
            "02 1C 64 01",
            "02 1D 03",
            "02 83",
            "02 03 01 00 01 00 F0",
            "02 03 01 00 00 00 F0",
            "02 03 00 00 00 01 F0",
            "02 04 01",
            "01 06",
        ];
        for hex in refused {
            assert!(gate.check(&packet(hex, form.len())).is_err(), "{hex}");
        }
        for command in 0..=255u8 {
            let r = packet(&format!("02 {command:02X}"), form.len());
            assert_eq!(
                gate.check(&r).is_ok(),
                matches!(command, 4..=6),
                "{command:02X}"
            );
        }
    }
}

#[test]
fn a_program_never_grows_past_its_limit() {
    let mut gate = Gate::new(Speaks::Elc { zones: vec![1] });
    gate.open();
    gate.check(&messages::begin()).unwrap();
    for _ in 0..MAX_PAIRS {
        gate.check(&messages::select(&[1])).unwrap();
    }
    assert!(gate.check(&messages::select(&[1])).is_err());
    gate.check(&messages::play()).unwrap();
    gate.check(&messages::begin()).unwrap();
    gate.check(&messages::select(&[1])).unwrap();
}

#[test]
fn only_reads_go_out_while_it_is_stopped() {
    let (mut dev, io) = running("0C 01 04");
    dev.stop().unwrap();
    assert!(matches!(
        dev.write_frame(&[RED; 4]),
        Err(DeviceError::Protocol(_))
    ));
    assert!(sent(&io, Route::Feature).is_empty());
    let mut gate = Gate::new(Speaks::Elc { zones: vec![0] });
    assert!(gate.check(&messages::read(messages::PLATFORM)).is_ok());
    assert!(gate.check(&messages::begin()).is_err());
}

/// Every write of the driver is in [`Port::send`], after the gate.
#[test]
fn only_the_port_writes() {
    let root = include_str!("mod.rs");
    let (before, after) = root.split_once("fn send(&mut self, report").unwrap();
    let body = &after[..after.find("\n    }\n").unwrap()];
    assert!(
        body.trim_start_matches(": &[u8]) -> DeviceResult<()> {")
            .trim_start()
            .starts_with("self.gate.check(report)")
    );
    let rest = format!("{before}{}", &after[body.len()..]);
    let others = [&rest, include_str!("elc.rs"), include_str!("older.rs")];
    for call in ["send_feature_report(", "send_output_report(", ".write("] {
        assert!(others.iter().all(|s| !s.contains(call)), "{call}");
    }
}

/// A controller is named after the collection `open` opens, its id in the settings
/// (by its port: every AW-ELC has the serial number "00.01"): on Windows, which lists
/// each collection of interface 0 on its own, the one whose reports are the AW-ELC's
/// (the second here), not the first that detection matched; on Linux the interface's
/// node. Detection gives the settings that collection's ids (`crate::NAMED_AFTER`).
#[test]
fn a_controller_is_named_after_the_collection_whose_reports_fit() {
    use crate::laptop_usb::tests::{Listed, matched_and_named};
    let pid = ELC_PIDS[0];
    let payload = messages::ELC_LEN as u16 - 1;
    let mut fits = descriptor(Kind::Input, None, payload);
    fits.extend(descriptor(Kind::Output, None, payload));
    let other = descriptor(Kind::Feature, Some(0x01), 64);
    let lit = |l: &Listed| lighting(l.iface);
    let check = |d: &[u8]| check_reports(pid, d);
    let windows = [
        Listed { iface: 0, page: 0xFF00, usage: 1, path: r"\\?\hid#vid_187c&pid_0550&mi_00&col01#8&2f3a1b&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}", desc: other.clone() },
        Listed { iface: 0, page: 0xFF00, usage: 2, path: r"\\?\hid#vid_187c&pid_0550&mi_00&col02#8&2f3a1b&0&0001#{4d1e55b2-f16f-11cf-88cb-001111000030}", desc: fits.clone() },
    ];
    assert_eq!(matched_and_named(DRIVER, (VID, pid), &windows, lit, check), (0, 1));
    // Report ids are global: the collection without them comes first.
    let whole = [fits, other].concat();
    let linux = [
        Listed { iface: 0, page: 0xFF00, usage: 1, path: "/dev/hidraw1", desc: whole.clone() },
        Listed { iface: 0, page: 0xFF00, usage: 2, path: "/dev/hidraw1", desc: whole },
    ];
    let (matched, named) = matched_and_named(DRIVER, (VID, pid), &linux, lit, check);
    assert_eq!(linux[matched].path, linux[named].path);
}
