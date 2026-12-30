//! Tests from the golden packets of `docs/protocols/lenovo-legion.md` (section 13,
//! named G1 to G23 as there).

use super::four_zone::FourZoneKeyboard;
use super::keys::{self, Keys};
use super::messages::{self, Effect, Speaks};
use super::per_key::PerKeyKeyboard;
use super::spectrum::{self, SpectrumKeyboard};
use super::*;
use crate::hid_util::MockIo;
use crate::laptop_usb::tests::{descriptor, packet};
use candela_core::{Resend, Rgb, ZoneLayout};
use serde_json::json;

const RED: Rgb = Rgb::new(0xFF, 0, 0);
const GREEN: Rgb = Rgb::new(0, 0xFF, 0);
const BLUE: Rgb = Rgb::new(0, 0, 0xFF);
const WHITE: Rgb = Rgb::new(0xFF, 0xFF, 0xFF);
const BLACK: Rgb = Rgb::new(0, 0, 0);

const NOW: spectrum::Timing = spectrum::Timing {
    retry: Duration::ZERO,
    look: Duration::ZERO,
};
/// Looks at the profile only at the start.
const ONCE: spectrum::Timing = spectrum::Timing {
    retry: Duration::ZERO,
    look: Duration::MAX,
};

fn info() -> DeviceInfo {
    let meta = Meta {
        id: format!("{DRIVER}:test"),
        location: "/dev/hidraw7".into(),
        serial: None,
    };
    device_info(meta, "Test keyboard")
}

fn z(hex: &str) -> Vec<u8> {
    packet(hex, ZONES_LEN)
}
fn p(hex: &str) -> Vec<u8> {
    packet(hex, KEYS_LEN)
}
fn s(hex: &str) -> Vec<u8> {
    packet(hex, SPECTRUM_LEN)
}

fn leds(dev: &dyn Device) -> usize {
    dev.zones().iter().map(|z| z.led_count).sum()
}

// --- Which devices ---------------------------------------------------------------

#[test]
fn only_the_listed_keyboards_match_and_lamp_arrays_stay_free() {
    let matcher = crate::Matcher::new(&[]);
    let on = |vid, pid, page, usage| {
        let iface = crate::Interface::new(vid, pid, 0, page, usage, "/dev/hidraw3");
        matcher.find(&iface).map(|m| m.entry.driver)
    };
    for (pid, variant, _) in PRODUCTS {
        assert_eq!(
            on(VID, pid, PAGE, variant.usage()),
            Some(DRIVER),
            "{pid:04x}"
        );
        let other = if variant == FourZone { 0x07 } else { 0xCC };
        assert_ne!(on(VID, pid, PAGE, other), Some(DRIVER), "{pid:04x}");
    }
    let never = [
        0xC195, 0xC693, 0xC903, 0xC193, 0xC909, 0xC986, 0xC615, 0xC935, 0xC101, 0xC102, 0xC103,
        0xC106, 0x5003, 0x8297,
    ];
    for pid in never {
        for usage in [0x07, 0xCC] {
            assert_ne!(on(VID, pid, PAGE, usage), Some(DRIVER), "{pid:04x}");
        }
    }
    // The Legion T5 desktop has a 2020 laptop's product id under another vendor.
    assert_ne!(on(0x17EF, 0xC955, PAGE, 0xCC), Some(DRIVER));
    // The newer keyboards' LampArray goes to that driver.
    for pid in [0xC195, 0xC693, 0xC903, 0xC193] {
        assert_eq!(on(VID, pid, 0x59, 1), Some(crate::hid_lamparray::DRIVER));
    }
    assert!(SUPPORTED.iter().all(|e| e.experimental && e.pid.is_some()));
}

#[test]
fn the_report_length_must_be_the_variants() {
    let feature = |id, payload| descriptor(Kind::Feature, Some(id), payload);
    let right = [
        (FourZone, 0xCC, 32),
        (PerKey, 0x07, 191),
        (SPECTRUM, 0x07, 959),
    ];
    for (variant, id, payload) in right {
        assert!(check_reports(variant, &feature(id, payload)).is_ok());
        assert!(check_reports(variant, &feature(id, payload + 1)).is_err());
        assert!(check_reports(variant, &feature(0x5A, payload)).is_err());
        assert!(check_reports(variant, &descriptor(Kind::Output, Some(id), payload)).is_err());
    }
}

// --- 4 zones ---------------------------------------------------------------------

fn four_zone() -> (FourZoneKeyboard<MockIo>, MockIo) {
    let io = MockIo::new();
    let mut dev = FourZoneKeyboard::new(io.clone(), info());
    dev.start().unwrap();
    assert!(io.features().is_empty());
    (dev, io)
}

/// G1.
#[test]
fn four_zone_colours_are_the_descriptions() {
    let (mut dev, io) = four_zone();
    let frame = [RED, GREEN, BLUE, WHITE];
    dev.write_frame(&frame).unwrap();
    let g1 = z("CC 16 01 01 02 FF 00 00 00 FF 00 00 00 FF FF FF FF");
    assert_eq!(io.features(), std::slice::from_ref(&g1));
    // Fn+Space may have replaced them: a repeat goes out whole.
    assert_eq!(dev.resend(), Resend::DEFAULT);
    dev.forget_shown();
    dev.write_frame(&frame).unwrap();
    assert_eq!(io.features(), [g1.clone(), g1]);
    io.clear();
    dev.stop().unwrap();
    assert!(io.features().is_empty(), "nothing hands the keys back");
    assert!(dev.write_frame(&frame).is_err());
    assert!(io.features().is_empty());
    assert!(io.writes().is_empty());
}

/// G2 to G4.
#[test]
fn four_zone_effects_are_the_descriptions_and_sent_once() {
    let (mut dev, io) = four_zone();
    let set = |dev: &mut FourZoneKeyboard<MockIo>, key, value| dev.set_option(key, &value).unwrap();
    set(&mut dev, "effect", json!("Breathing"));
    set(&mut dev, "speed", json!(2));
    set(&mut dev, "brightness", json!("Low"));
    let colour = serde_json::to_value(Rgb::new(0, 0x80, 0xFF)).unwrap();
    set(&mut dev, "colour", colour);
    assert!(io.features().is_empty());
    for _ in 0..3 {
        dev.write_frame(&[RED; 4]).unwrap();
        dev.forget_shown();
    }
    let g2 = z("CC 16 03 02 01 00 80 FF 00 80 FF 00 80 FF 00 80 FF");
    assert_eq!(io.features(), std::slice::from_ref(&g2));
    // After sleep it is sent again.
    io.clear();
    dev.stop().unwrap();
    dev.start().unwrap();
    dev.write_frame(&[RED; 4]).unwrap();
    assert_eq!(io.features(), [g2]);

    set(&mut dev, "brightness", json!("High"));
    let tail = "00 00 00 00 00 00 00 00 00 00 00 00 00";
    for (name, speed, packet) in [
        (
            "Wave, left to right",
            4,
            format!("CC 16 04 04 02 {tail} 01"),
        ),
        (
            "Wave, right to left",
            4,
            format!("CC 16 04 04 02 {tail} 00 01"),
        ),
        ("Colour cycle", 1, "CC 16 06 01 02".to_string()),
    ] {
        io.clear();
        set(&mut dev, "effect", json!(name));
        set(&mut dev, "speed", json!(speed));
        dev.write_frame(&[RED; 4]).unwrap();
        assert_eq!(io.features(), [z(&packet)], "{name}");
    }
    // Back to Candela's colours.
    io.clear();
    set(&mut dev, "effect", json!("Candela"));
    dev.write_frame(&[BLACK; 4]).unwrap();
    assert_eq!(io.features(), [z("CC 16 01 01 02")]);
    assert!(dev.set_option("effect", &json!("Rain")).is_err());
    assert!(dev.set_option("profile", &json!(1)).is_err());
}

// --- Per key, 2020 and 2021 ------------------------------------------------------

/// A keyboard whose layout read answers `byte` in byte 4.
fn per_key(pid: u16, byte: u8) -> (PerKeyKeyboard<MockIo>, MockIo) {
    let io = MockIo::new();
    io.push_feature_reply(p(&format!("07 07 00 00 {byte:02X}")));
    let dev = PerKeyKeyboard::connect(io.clone(), pid, info(), Duration::ZERO).unwrap();
    (dev, io)
}

/// G6 to G10.
#[test]
fn per_key_frames_are_the_descriptions() {
    let (mut dev, io) = per_key(0xC968, 0x00);
    assert_eq!(io.features(), [p("07 07")]);
    io.clear();
    dev.start().unwrap();
    assert_eq!(io.features(), [p("07 B2")]);
    let n = leds(&dev);
    assert_eq!(n, 145 + 13 + 106 + 99);
    dev.write_frame(&vec![BLACK; n]).unwrap();
    // 145, 13, 106 and 99 LEDs, at most 47 in a report.
    let counts: Vec<(u8, u8)> = io.features()[1..].iter().map(|r| (r[1], r[2])).collect();
    assert_eq!(
        counts,
        [
            (0xA1, 47),
            (0xA1, 47),
            (0xA1, 47),
            (0xA1, 4),
            (0xA2, 13),
            (0xA3, 47),
            (0xA3, 47),
            (0xA3, 12),
            (0xA4, 47),
            (0xA4, 47),
            (0xA4, 5),
        ]
    );
    io.clear();
    // Only what changed goes out: G7, then G8.
    let board = keys::board(Keys::Ansi);
    let at = |number| board.iter().position(|l| l.number == number).unwrap();
    let mut frame = vec![BLACK; n];
    (frame[at(1)], frame[at(2)], frame[at(0x43)]) = (RED, GREEN, BLUE);
    dev.write_frame(&frame).unwrap();
    assert_eq!(
        io.features(),
        [p("07 A1 03 00 01 FF 00 00 02 00 FF 00 43 00 00 FF")]
    );
    io.clear();
    frame[145..158].fill(Rgb::new(0, 0x80, 0x40));
    dev.write_frame(&frame).unwrap();
    assert_eq!(
        io.features(),
        [p("07 A2 0D 00 01 00 80 40 02 00 80 40 03 00 80 40 \
            04 00 80 40 05 00 80 40 06 00 80 40 07 00 80 40 \
            08 00 80 40 09 00 80 40 0A 00 80 40 0B 00 80 40 \
            0C 00 80 40 0D 00 80 40")]
    );
    io.clear();
    dev.stop().unwrap();
    assert_eq!(io.features(), [p("07 B1")]);
    dev.stop().unwrap();
    assert_eq!(io.features().len(), 1);
    assert!(dev.write_frame(&frame).is_err());
    assert!(io.writes().is_empty());
}

/// Section 7.2's table, G10 among it.
#[test]
fn per_key_layouts_are_detected() {
    let sizes = [(Keys::Ansi, 145), (Keys::Iso, 142), (Keys::Jis, 148)];
    let cases = [
        (0xC956, 0x04, [0x00, 0x10, 0x29]),
        (0xC956, 0x04, [0x2A, 0x28, 0x29]),
        (0xC957, 0x01, [0x8F, 0x91, 0x97]),
        (0xC967, 0x01, [0x91, 0x8F, 0x97]),
        (0xC968, 0x07, [0x0F, 0x1C, 0x29]),
    ];
    for (pid, asked, answers) in cases {
        for (byte, (_, size)) in answers.into_iter().zip(sizes) {
            let (dev, io) = per_key(pid, byte);
            assert_eq!(io.features()[0][1], asked, "{pid:04x}");
            assert_eq!(dev.zones()[0].led_count, size, "{pid:04x} {byte:02x}");
        }
    }
    // The user's choice wins, and "Detected" takes it back.
    let (mut dev, _) = per_key(0xC957, 0x91);
    assert_eq!(dev.zones().len(), 1);
    dev.set_option("key_layout", &json!("ANSI")).unwrap();
    assert_eq!(leds(&dev), 145);
    dev.set_option("key_layout", &json!("Detected")).unwrap();
    assert_eq!(leds(&dev), 142);
    let silent = PerKeyKeyboard::connect(MockIo::new(), 0xC957, info(), Duration::ZERO);
    assert!(silent.is_err());
}

#[test]
fn boards_have_each_led_and_name_once_in_their_box() {
    for keys in [Keys::Ansi, Keys::Iso, Keys::Jis] {
        let board = keys::board(keys);
        for (i, l) in board.iter().enumerate() {
            assert!(
                board[..i]
                    .iter()
                    .all(|o| o.number != l.number && o.name != l.name),
                "{keys:?} {l:?}"
            );
        }
        let ZoneLayout::Points { points } = keys::zone(&board).layout else {
            panic!("points")
        };
        assert!(points.iter().flatten().all(|v| (0.0..=1.0).contains(v)));
    }
    // The 2020 Legion 7's extra lights share the keyboard's zone.
    let (dev, _) = per_key(0xC956, 0);
    let names: Vec<_> = dev.zones().iter().map(|z| z.name.as_str()).collect();
    assert_eq!(names, ["Keys", "Logo", "Vents", "Light bar"]);
    assert_eq!(leds(&dev), 148);
}

// --- Spectrum --------------------------------------------------------------------

const SYNCED: &str =
    "07 CC 1D 03 02 01 01 01 06 01 0D 02 00 03 00 04 00 05 00 06 00 00 03 01 00 02 00 F5 01";
/// The same profile with "always on" in place of the screen sync.
const PLAIN: &str =
    "07 CC 1D 03 02 01 01 01 06 01 0B 02 00 03 00 04 00 05 02 06 00 01 FF 00 00 01 65 00";

/// Answers of a keyboard with two rows of keys and two extra lights.
fn describe(io: &MockIo) {
    for reply in [
        "07 D1 C0 03 00",
        "07 C4 C0 03 07 02 14",
        // Esc, F1, a gap, F2.
        "07 C5 C0 03 07 00 00 01 00 01 02 00 02 00 00 03 03 00",
        "07 C5 C0 03 07 01 00 16 00",
        "07 C5 C0 03 08 00 00 DD 05 01 F5 01",
    ] {
        io.push_feature_reply(s(reply));
    }
}

/// One look at the profile: brightness, profile number, and its effects.
fn look(io: &MockIo, profile: u8, effects: Option<&str>) {
    io.push_feature_reply(s("07 CD C0 03 05"));
    io.push_feature_reply(s(&format!("07 CA C0 03 {profile:02X}")));
    if let Some(e) = effects {
        let mut reply = s(e);
        reply[4] = profile;
        io.push_feature_reply(reply);
    }
}

fn connected(gen10: bool, timing: spectrum::Timing) -> (SpectrumKeyboard<MockIo>, MockIo) {
    let io = MockIo::new();
    describe(&io);
    let dev = SpectrumKeyboard::connect(io.clone(), gen10, info(), timing).unwrap();
    (dev, io)
}

fn started(gen10: bool, effects: &str) -> (SpectrumKeyboard<MockIo>, MockIo) {
    let (mut dev, io) = connected(gen10, ONCE);
    io.clear();
    io.push_feature_reply(s("07 D1 C0 03 00"));
    look(&io, 2, Some(effects));
    dev.start().unwrap();
    (dev, io)
}

/// G11 to G14.
#[test]
fn spectrum_lights_are_read_from_the_keyboard() {
    for gen10 in [false, true] {
        let (dev, io) = connected(gen10, NOW);
        assert_eq!(
            io.features(),
            [
                s("07 D1 C0 03"),
                s("07 C4 C0 03 07"),
                s("07 C5 C0 03 07 00"),
                s("07 C5 C0 03 07 01"),
                s("07 C5 C0 03 08 00"),
            ]
        );
        let zones = dev.zones();
        let names: Vec<_> = zones
            .iter()
            .map(|z| (z.name.as_str(), z.led_count))
            .collect();
        assert_eq!(names, [("Keys", 4), ("Light bar", 1), ("Logo", 1)]);
        assert_eq!(zones[0].led_names, ["Esc", "F1", "F2", "`"]);
        let ZoneLayout::Matrix { width, height, map } = &zones[0].layout else {
            panic!("matrix")
        };
        assert_eq!((*width, *height), (4, 2));
        let cells = [Some(0), Some(1), None, Some(2), Some(3), None, None, None];
        assert_eq!(map[..], cells);
    }
}

/// G15 to G21.
#[test]
fn spectrum_frames_go_through_the_profiles_screen_sync() {
    let (mut dev, io) = started(false, SYNCED);
    assert_eq!(
        io.features(),
        [
            s("07 D1 C0 03"),
            s("07 CD C0 03"),
            s("07 CA C0 03"),
            s("07 CC C0 03 02"),
            s("07 D0 C0 03 01 02"),
        ]
    );
    assert_eq!(dev.warning(), None);
    io.clear();
    let frame = [RED, GREEN, BLACK, BLACK, BLUE, WHITE];
    dev.write_frame(&frame).unwrap();
    assert_eq!(
        io.features(),
        [s(
            "07 A1 C0 03 01 00 FF 00 00 02 00 00 FF 00 03 00 00 00 00 \
            16 00 00 00 00 F5 01 00 00 FF DD 05 FF FF FF"
        )]
    );
    io.clear();
    io.push_feature_reply(s("07 CA C0 03 02"));
    dev.stop().unwrap();
    assert_eq!(io.features(), [s("07 CA C0 03"), s("07 D0 C0 03 02 02")]);
    io.clear();
    dev.stop().unwrap();
    assert!(io.features().is_empty());
    // G20 as printed.
    let lights = [(0x0001, RED), (0x0002, GREEN), (0x01F5, BLUE)];
    assert_eq!(
        messages::frame(false, &lights).to_vec(),
        s("07 A1 C0 03 01 00 FF 00 00 02 00 00 FF 00 F5 01 00 00 FF")
    );
}

/// G22 and G23.
#[test]
fn the_2025_models_count_the_bytes() {
    let lights = [(0x0001, RED), (0x0002, GREEN), (0x01F5, BLUE)];
    assert_eq!(
        messages::sync(true, true, 1).to_vec(),
        s("07 D0 02 00 01 01")
    );
    assert_eq!(
        messages::frame(true, &lights).to_vec(),
        s("07 A1 0F 00 01 00 FF 00 00 02 00 00 FF 00 F5 01 00 00 FF")
    );
    let (mut dev, io) = started(true, SYNCED);
    dev.write_frame(&[RED; 6]).unwrap();
    let sent = io.features();
    assert_eq!(sent[4], s("07 D0 02 00 01 02"));
    assert_eq!(sent[5][..4], [0x07, 0xA1, 30, 0]);
    assert!(dev.capabilities().notes.len() > 1);
}

#[test]
fn without_a_screen_sync_effect_nothing_is_shown_and_the_user_told() {
    let (mut dev, io) = started(false, PLAIN);
    assert!(dev.warning().unwrap().contains("Aurora Sync"));
    dev.write_frame(&[RED; 6]).unwrap();
    dev.stop().unwrap();
    assert_eq!(dev.warning(), None);
    assert!(io.features().iter().all(|r| !matches!(r[1], 0xD0 | 0xA1)));
}

#[test]
fn a_profile_change_is_followed() {
    let (mut dev, io) = connected(false, NOW);
    io.push_feature_reply(s("07 D1 C0 03 00"));
    look(&io, 2, Some(SYNCED));
    dev.start().unwrap();
    let ops = |io: &MockIo| -> Vec<u8> { io.features().iter().map(|r| r[1]).collect() };
    let mut next = |profile, effects: Option<&str>| {
        io.clear();
        look(&io, profile, effects);
        dev.write_frame(&[RED; 6]).unwrap();
        (ops(&io), dev.warning().is_some())
    };
    // The same profile, one without the effect, still without it, and another with.
    assert_eq!(next(2, None), (vec![0xCD, 0xCA, 0xA1], false));
    assert_eq!(next(3, Some(PLAIN)), (vec![0xCD, 0xCA, 0xCC], true));
    assert_eq!(next(3, Some(PLAIN)), (vec![0xCD, 0xCA, 0xCC], true));
    assert_eq!(
        next(4, Some(SYNCED)),
        (vec![0xCD, 0xCA, 0xCC, 0xD0, 0xA1], false)
    );
    let last = io.features();
    assert_eq!(last[3], s("07 D0 C0 03 01 04"));
    // The keyboard's own brightness at 0 is told.
    io.push_feature_reply(s("07 CD C0 03 00"));
    io.push_feature_reply(s("07 CA C0 03 04"));
    dev.keepalive().unwrap();
    assert!(dev.warning().unwrap().contains("brightness"));
}

#[test]
fn a_late_reply_is_asked_again_and_silence_ends() {
    let (mut dev, io) = connected(false, NOW);
    io.push_feature_reply(s("07 C5 C0 03 08 00"));
    io.push_feature_reply(s("07 D1 C0 03 00"));
    look(&io, 2, Some(SYNCED));
    dev.start().unwrap();
    io.clear();
    let err = dev.write_frame(&[RED; 6]).unwrap_err();
    assert!(matches!(err, DeviceError::Disconnected), "{err}");
    assert_eq!(io.features(), vec![s("07 CD C0 03"); TRIES]);
    assert!(dev.lost_because().is_some());
}

#[test]
fn other_spectrum_controllers_are_left_alone() {
    let refused = |replies: &[&str]| {
        let io = MockIo::new();
        for r in replies {
            io.push_feature_reply(s(r));
        }
        assert!(SpectrumKeyboard::connect(io.clone(), false, info(), NOW).is_err());
        assert!(
            io.features()
                .iter()
                .all(|r| matches!(r[1], 0xD1 | 0xC4 | 0xC5))
        );
        io.features().len()
    };
    assert_eq!(refused(&[]), TRIES);
    assert_eq!(refused(&["07 D1 C0 03 01"]), 1);
    assert_eq!(refused(&["07 D1 C0 03 00", "07 C4 C0 03 07 0A 14"]), 2);
    assert_eq!(refused(&["07 D1 C0 03 00", "07 C4 C0 03 07 07 21"]), 2);
}

#[test]
fn spectrum_layouts_are_named_by_their_codes() {
    assert_eq!(keys::from_codes(&[1, 0x4E]), Keys::Ansi);
    assert_eq!(keys::from_codes(&[1, 0xA8]), Keys::Iso);
    assert_eq!(keys::from_codes(&[0xA8, 0xA9]), Keys::Jis);
    // Section 9.3's ANSI table, 101 keys, all with a name of their own.
    let ansi: Vec<u8> = (0x01..=0x14)
        .chain(0x16..=0x22)
        .chain(0x26..=0x29)
        .chain([0x38, 0x40])
        .chain(0x42..=0x51)
        .chain([0x55, 0x58, 0x59, 0x5A, 0x5B, 0x5C, 0x5D, 0x5F, 0x68, 0x6A])
        .chain([
            0x6D, 0x6E, 0x6F, 0x70, 0x71, 0x72, 0x73, 0x74, 0x75, 0x76, 0x77,
        ])
        .chain([
            0x79, 0x7B, 0x7C, 0x7F, 0x80, 0x82, 0x83, 0x87, 0x88, 0x8D, 0x8E,
        ])
        .chain([0x90, 0x92, 0x96, 0x97, 0x98, 0x9A, 0x9B, 0x9C, 0x9D, 0x9F])
        .chain([0xA1, 0xA3, 0xA5, 0xA7])
        .collect();
    assert_eq!(ansi.len(), 101);
    let mut names: Vec<String> = ansi.iter().map(|&c| keys::name(c, Keys::Ansi)).collect();
    assert!(names.iter().all(|n| !n.starts_with("Key ")), "{names:?}");
    names.sort();
    names.dedup();
    assert_eq!(names.len(), 101);
    for (code, name) in [
        (0x43, "W"),
        (0x73, "M"),
        (0x8D, "Right Shift"),
        (0x9D, "Up"),
    ] {
        assert_eq!(keys::name(code, Keys::Ansi), name);
    }
    assert_eq!(keys::name(0xA8, Keys::Iso), "# (ISO)");
    assert_eq!(keys::name(0xA8, Keys::Ansi), "Key A8");
    // Another choice renames the keys and changes nothing else.
    let (mut dev, io) = connected(false, NOW);
    io.clear();
    dev.set_option("key_layout", &json!("JIS")).unwrap();
    assert_eq!(leds(&dev), 6);
    assert!(io.features().is_empty());
}

// --- The allow-list --------------------------------------------------------------

/// Everything section 11 forbids or leaves out, and near misses of what is allowed.
#[test]
fn nothing_else_passes_the_gate() {
    let open = |speaks| {
        let mut gate = Gate::new(speaks);
        gate.open();
        gate
    };
    for gen10 in [false, true] {
        let codes = vec![0x0001, 0x01F5];
        let gate = open(Speaks::Spectrum { gen10, codes });
        let refused = [
            "07",
            "07 CB C0 03 01 01 01 01 06",
            "07 C9 C0 03 01",
            "07 C8 C0 03 02",
            "07 CE C0 03 09",
            "07 A6 C0 03 01",
            "07 A5 C0 03",
            "07 C6 C0 03",
            "07 C7 C0 03",
            "07 04 C0 03",
            "07 CC C0 03 00",
            "07 CC C0 03 07",
            "07 CC C0 03 01 01",
            "07 CA C0 03 01",
            "07 C5 C0 03 07 09",
            "07 C5 C0 03 08 01",
            "07 D0 C0 03 03 01",
            "07 D0 C0 03 01 07",
            "07 D0 01 00 01 01",
            "07 A1 C0 03",
            "07 A1 C0 03 02 00 FF 00 00",
            "07 A1 C0 03 01 00 FF 00 00 01 00 FF 00 00",
            "07 A1 C0 03 01 00 FF 00 00 00 00 00 00 01",
            "CC 16 01 01 02",
        ];
        for hex in refused {
            assert!(gate.check(&s(hex)).is_err(), "{hex}");
        }
        for operation in 0..=255u8 {
            let ok = gate.check(&messages::ask(operation, &[])).is_ok();
            assert_eq!(
                ok,
                matches!(operation, 0xD1 | 0xCA | 0xCD),
                "{operation:02X}"
            );
        }
        // Each form of the length field only on its own models.
        assert!(gate.check(&messages::sync(gen10, true, 1)).is_ok());
        assert!(gate.check(&messages::sync(!gen10, true, 1)).is_err());
        assert!(gate.check(&messages::frame(gen10, &[(1, RED)])).is_ok());
        assert!(gate.check(&messages::frame(!gen10, &[(1, RED)])).is_err());
        assert!(gate.check(&packet("07 D1 C0 03", KEYS_LEN)).is_err());
    }

    let gate = open(Speaks::Keys(vec![(1, 0x01), (2, 0x02)]));
    let refused = [
        "07 02",
        "07 B2 01",
        "07 A0 01 00 01",
        "07 A5 01 00 01",
        "07 A1 00",
        "07 A1 01 01 01",
        "07 A1 01 00 02",
        "07 A1 02 00 01 FF 00 00 01 FF 00 00",
        "07 A1 01 00 01 FF 00 00 01",
        "07 A1 30 00 01",
        "CC 00 01 00 02 01",
    ];
    for hex in refused {
        assert!(gate.check(&p(hex)).is_err(), "{hex}");
    }
    for instruction in 0..=255u8 {
        let ok = gate.check(&messages::keys(&[instruction])).is_ok();
        let known = matches!(instruction, 0x01 | 0x04 | 0x07 | 0xB1 | 0xB2);
        assert_eq!(ok, known, "{instruction:02X}");
    }

    let gate = open(Speaks::Zones);
    let refused = [
        "CC 16",
        "CC 16 02 01 01",
        "CC 16 05 01 01",
        "CC 16 01 02 01",
        "CC 16 03 05 01",
        "CC 16 03 01 03",
        "CC 16 04 01 01",
        "CC 16 06 01 01 FF",
        "CC 00 01 01 01",
        "07 A1 01 00 01",
    ];
    for hex in refused {
        assert!(gate.check(&z(hex)).is_err(), "{hex}");
    }
    assert!(gate.check(&packet("CC 16 01 01 02", KEYS_LEN)).is_err());
}

#[test]
fn only_reads_go_out_while_it_is_stopped() {
    let codes = vec![1];
    let spectrum = Gate::new(Speaks::Spectrum {
        gen10: false,
        codes,
    });
    assert!(spectrum.check(&messages::ask(0xD1, &[])).is_ok());
    assert!(spectrum.check(&messages::sync(false, true, 1)).is_err());
    assert!(
        spectrum
            .check(&messages::frame(false, &[(1, RED)]))
            .is_err()
    );
    let per_key = Gate::new(Speaks::Keys(vec![(1, 1)]));
    assert!(per_key.check(&messages::keys(&[7])).is_ok());
    assert!(per_key.check(&messages::take()).is_err());
    assert!(per_key.check(&messages::set(1, &[(1, RED)])).is_err());
    let zones = Gate::new(Speaks::Zones);
    let frame = messages::zones(Effect::Static, 1, true, [RED; 4]);
    assert!(zones.check(&frame).is_err());
}

/// Every write of the driver is in [`Port::send`], after the gate.
#[test]
fn only_the_port_writes() {
    let root = include_str!("mod.rs");
    let (before, after) = root.split_once("fn send(&mut self, report").unwrap();
    let body = &after[..after.find("\n    }\n").unwrap()];
    let (gate, write) = (
        body.find("self.gate.check("),
        body.find("send_feature_report("),
    );
    assert!(gate.is_some() && gate < write);
    let rest = format!("{before}{}", &after[body.len()..]);
    let others = [
        &rest,
        include_str!("four_zone.rs"),
        include_str!("per_key.rs"),
        include_str!("spectrum.rs"),
    ];
    for call in ["send_feature_report(", "send_output_report(", ".write("] {
        assert!(others.iter().all(|s| !s.contains(call)), "{call}");
    }
}

/// `docs/protocols/ite-laptop-keyboards.md`, section 2.1: the ITE laptop driver's
/// and the Gigabyte driver's devices under ITE's vendor id are none of this
/// driver's. `open` looks a device up in [`PRODUCTS`] by its real ids before
/// anything else, so one handed to it is refused there.
#[test]
fn the_other_ite_drivers_devices_are_refused() {
    let matcher = crate::Matcher::new(&[]);
    for pid in [0x8910, 0x600B, 0x7001, 0x8297, 0x5702, 0x5711, 0x8950] {
        assert!(!PRODUCTS.iter().any(|p| p.0 == pid), "{pid:04x}");
        for (page, usage) in [(PAGE, 0xCC), (PAGE, 0x07), (0xFF03, 0x01), (0xFF03, 0x02)] {
            let iface = crate::Interface::new(VID, pid, 1, page, usage, "/dev/hidraw3");
            assert_ne!(
                matcher.find(&iface).map(|m| m.entry.driver),
                Some(DRIVER),
                "{pid:04x}"
            );
        }
    }
}

/// A keyboard is named after the collection `open` opens, its id in the settings:
/// the first with its variant's usage whose report fits. Where an earlier one with
/// that usage doesn't fit, detection matched that one, on Windows (a collection of
/// its own) and on Linux (another interface) alike; detection gives the settings
/// the opened one's ids (`crate::NAMED_AFTER`). With one such collection, as on the
/// keyboards described, the two are the same.
#[test]
fn a_keyboard_is_named_after_the_collection_whose_report_fits() {
    use crate::laptop_usb::tests::{Listed, matched_and_named};
    let (pid, variant, _) = PRODUCTS[0];
    let (id, len) = variant.report();
    let fits = descriptor(Kind::Feature, Some(id), len as u16 - 1);
    let short = descriptor(Kind::Feature, Some(id), 8);
    let lit = |l: &Listed| lighting(variant, l.page, l.usage);
    let check = |d: &[u8]| check_reports(variant, d);
    let usage = variant.usage();
    let one = [
        Listed { iface: 0, page: 0x0001, usage: 0x0006, path: r"\\?\hid#vid_048d&pid_c955&mi_00&col01#8&2f3a1b&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}", desc: short.clone() },
        Listed { iface: 0, page: PAGE, usage, path: r"\\?\hid#vid_048d&pid_c955&mi_00&col02#8&2f3a1b&0&0001#{4d1e55b2-f16f-11cf-88cb-001111000030}", desc: fits.clone() },
    ];
    assert_eq!(matched_and_named(DRIVER, (VID, pid), &one, lit, check), (1, 1));
    let windows = [
        Listed { iface: 0, page: PAGE, usage, path: r"\\?\hid#vid_048d&pid_c955&mi_00&col01#8&2f3a1b&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}", desc: short.clone() },
        Listed { iface: 0, page: PAGE, usage, path: r"\\?\hid#vid_048d&pid_c955&mi_00&col02#8&2f3a1b&0&0001#{4d1e55b2-f16f-11cf-88cb-001111000030}", desc: fits.clone() },
    ];
    assert_eq!(matched_and_named(DRIVER, (VID, pid), &windows, lit, check), (0, 1));
    let linux = [
        Listed { iface: 0, page: PAGE, usage, path: "/dev/hidraw2", desc: short },
        Listed { iface: 1, page: PAGE, usage, path: "/dev/hidraw3", desc: fits },
    ];
    assert_eq!(matched_and_named(DRIVER, (VID, pid), &linux, lit, check), (0, 1));
}
