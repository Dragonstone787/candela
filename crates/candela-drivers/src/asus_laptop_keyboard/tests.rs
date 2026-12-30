//! Tests from the golden packets of `docs/protocols/asus-laptop.md` (section 13,
//! named G1 to G13 as there).

use super::boards::{Areas, abilities};
use super::messages::{BREATHE, KEY_SLOTS};
use super::*;
use crate::hid_util::MockIo;
use crate::laptop_usb::tests::{descriptor, packet};
use serde_json::json;

const RED: Rgb = Rgb::new(0xFF, 0, 0);
const GREEN: Rgb = Rgb::new(0, 0xFF, 0);
const BLUE: Rgb = Rgb::new(0, 0, 0xFF);

const NOW: Timing = Timing {
    start: Duration::ZERO,
    block: Duration::ZERO,
    retry: Duration::ZERO,
};
/// G2's reply: per key, 2023, ISO, logo and light bar, Strix.
const G2_REPLY: &str = "5D 05 20 31 00 00 00 00 00 03 23 00 02 03 00 00 00 01";

fn a(hex: &str) -> Vec<u8> {
    packet(hex, LEN)
}

fn laptop(board: &str, product: &str) -> Laptop {
    Laptop {
        board: board.into(),
        product: product.into(),
    }
}

fn info() -> DeviceInfo {
    DeviceInfo {
        id: format!("{DRIVER}:test"),
        name: "Test keyboard".into(),
        vendor: "ASUS".into(),
        kind: DeviceKind::Keyboard,
        driver: DRIVER.into(),
        location: "/dev/hidraw7".into(),
        serial: None,
        firmware: None,
        product: None,
    }
}

type Mocked = (LaptopKeyboard<MockIo>, MockIo);

fn connect(pid: u16, len: usize, laptop: &Laptop, reply: Option<&str>) -> Mocked {
    let io = MockIo::new();
    if let Some(r) = reply {
        io.push_feature_reply(a(r));
    }
    let dev = LaptopKeyboard::connect(io.clone(), len, pid, false, laptop, info(), NOW).unwrap();
    (dev, io)
}

/// A started keyboard with everything sent so far forgotten.
fn running(pid: u16, laptop: &Laptop, reply: Option<&str>) -> Mocked {
    let (mut dev, io) = connect(pid, LEN, laptop, reply);
    dev.start().unwrap();
    io.clear();
    (dev, io)
}

/// A reply that names a variant and lit areas, from an older keyboard.
fn says(kind: u8, areas: u8, features: u8) -> String {
    format!("5D 05 20 31 00 00 00 00 00 {kind:02X} 21 00 01 {areas:02X} {features:02X}")
}

fn zone_names(dev: &dyn Device) -> Vec<(String, usize)> {
    let zones = dev.zones().iter();
    zones.map(|z| (z.name.clone(), z.led_count)).collect()
}

fn parts(names: &[(&str, usize)]) -> Vec<(String, usize)> {
    names.iter().map(|(n, c)| (n.to_string(), *c)).collect()
}

/// The LED of a named key.
fn led(dev: &dyn Device, name: &str) -> usize {
    let names = &dev.zones()[0].led_names;
    names.iter().position(|n| n == name).unwrap()
}

// --- Which devices ---------------------------------------------------------------

#[test]
fn only_the_listed_keyboards_match_on_their_lighting_collection() {
    let matcher = crate::Matcher::new(&[]);
    let on = |pid, number, page| {
        let iface = crate::Interface::new(VID, pid, number, page, 0x79, "/dev/hidraw3");
        matcher
            .find(&iface)
            .is_some_and(|m| m.entry.driver == DRIVER)
    };
    for e in SUPPORTED {
        let pid = e.pid.unwrap();
        assert!(on(pid, 2, PAGE), "{pid:04x}");
        assert!(!on(pid, 2, 0x01), "{pid:04x}");
        assert_eq!(on(pid, 0, PAGE), pid != DUO, "{pid:04x}");
        assert!(e.experimental);
    }
    // The AniMe Matrix and Slash, the Ally, docks and other ids of section 1.
    for pid in [
        0x193B, 0x1ABE, 0x1B4C, 0x1970, 0x1A9A, 0x1932, 0x196B, 0x17E0,
    ] {
        assert!(!on(pid, 2, PAGE), "{pid:04x}");
    }
    let others = [crate::asus_aura_usb::DRIVER, crate::asus_rog_mouse::DRIVER];
    for e in crate::supported_devices() {
        if others.contains(&e.driver) {
            assert!(SUPPORTED.iter().all(|s| s.pid != e.pid), "{:?}", e.pid);
        }
    }
}

#[test]
fn a_slash_bars_report_is_left_alone() {
    let feature = |payload| check_reports(&descriptor(Kind::Feature, Some(ID), payload));
    assert_eq!(feature(63), Ok(64));
    assert_eq!(feature(16), Ok(17));
    for payload in [127, 639, 64, 15] {
        assert!(feature(payload).is_err(), "{payload}");
    }
    assert!(check_reports(&descriptor(Kind::Feature, Some(0x5A), 63)).is_err());
    assert!(check_reports(&descriptor(Kind::Input, Some(ID), 63)).is_err());
}

// --- What a keyboard can show ----------------------------------------------------

/// G2, and G1's greeting on this report.
#[test]
fn the_keyboard_is_asked_what_it_can_show() {
    let (dev, io) = connect(0x19B6, LEN, &laptop("G614JZ", ""), Some(G2_REPLY));
    assert_eq!(io.features(), [a("5D 05 20 31 00 20")]);
    assert_eq!(dev.can.variant, Variant::PerKey);
    assert!(dev.can.iso && !dev.can.early && !dev.can.red_only);
    assert_eq!(
        zone_names(&dev)[1..],
        parts(&[("Light bar", 4), ("Logo", 1)])
    );
    led(&dev, "# (ISO)");

    let io = MockIo::new();
    io.push_feature_reply(a(G2_REPLY));
    let at = laptop("", "");
    LaptopKeyboard::connect(io.clone(), LEN, 0x19B6, true, &at, info(), NOW).unwrap();
    let greeting = a("5D 41 53 55 53 20 54 65 63 68 2E 49 6E 63 2E");
    assert_eq!(io.features(), [greeting, a("5D 05 20 31 00 20")]);
    assert!(io.writes().is_empty());
}

#[test]
fn the_query_itself_or_another_reply_is_no_answer() {
    let io = MockIo::new();
    io.push_feature_reply(a("5D 05 20 31 00 20"));
    io.push_feature_reply(a("5D 41 53 55 53"));
    io.push_feature_reply(a(&says(2, 0, 0)));
    let at = laptop("G614JZ", "");
    let dev = LaptopKeyboard::connect(io.clone(), LEN, 0x19B6, false, &at, info(), NOW).unwrap();
    assert_eq!(dev.can.variant, Variant::FourZones);
    assert_eq!(io.features().len(), 3);
}

#[test]
fn the_reply_tells_variant_and_lit_areas() {
    let none = laptop("", "");
    let can = |hex: &str, at: &Laptop| abilities(0x19B6, Some(&a(hex)), at);
    assert_eq!(can(&says(0, 0, 0), &none).variant, Variant::OneZone);
    assert_eq!(can(&says(4, 0, 0), &none).variant, Variant::OneZone);
    let all = can(&says(3, 0x92, 0x10), &none);
    assert_eq!(
        all.areas,
        Areas {
            bar: Some(true),
            logo: false,
            lid: true,
            rear: true
        }
    );
    assert!(all.red_only);
    assert!(!can(&says(0, 0, 0x10), &none).red_only);
    // An early Strix lists nothing, and has a logo and a bar.
    let early = can(&says(3, 0, 0), &laptop("G533Q", "ROG Strix G533QS"));
    assert!(early.early && early.areas.logo && early.areas.bar == Some(true));
    let zephyrus = can(&says(3, 0, 0), &laptop("GX701", "ROG Zephyrus"));
    assert!(!zephyrus.early && zephyrus.areas.bar == Some(false));
    // From 2023 on the keyboard names its family itself.
    let strix = "5D 05 20 31 00 00 00 00 00 03 23 00 01 00 00 00 00 01";
    assert!(can(strix, &none).early);
    // Any other type is no answer.
    let at = laptop("G513IC", "");
    assert_eq!(can(&says(7, 0, 0), &at).variant, Variant::FourZones);
}

#[test]
fn boards_are_looked_up_from_the_end_of_the_alphabet() {
    let variant = |pid, board| abilities(pid, None, &laptop(board, "")).variant;
    assert_eq!(variant(0x1866, "G513QR"), Variant::PerKey);
    assert_eq!(variant(0x1866, "G513QE"), Variant::Effects("BCWP"));
    assert_eq!(variant(0x1866, "G513RC"), Variant::FourZones);
    assert_eq!(variant(0x19B6, "GU603ZW"), Variant::OneZone);
    assert_eq!(variant(0x19B6, "G614JZ"), Variant::Effects("BCWP"));
    assert_eq!(variant(0x19B6, "Unknown"), Variant::Effects(""));
    // An entry with a product id counts only on that one.
    assert_eq!(variant(0x1866, "G533QS"), Variant::PerKey);
    assert_eq!(variant(0x19B6, "G533Q"), Variant::Effects(""));
    // These two ids never get direct frames, and aren't asked.
    assert_eq!(variant(0x18C6, "G533QS"), Variant::Effects(""));
    assert_eq!(variant(DUO, "GX651A"), Variant::Effects("BCP"));
    for pid in [0x18C6, DUO] {
        let (_, io) = connect(pid, LEN, &laptop("G533QS", ""), Some(G2_REPLY));
        assert!(io.features().is_empty());
    }
    for (board, product) in [("GA401QM", ""), ("GV301QE", "ROG Flow X13")] {
        let red_only = abilities(0x19B6, None, &laptop(board, product)).red_only;
        assert!(red_only, "{board}");
    }
}

/// The counts section 2.1 gives; its 86 with effects only include the two Ally
/// handhelds, which this driver doesn't open.
#[test]
fn the_board_lists_are_whole() {
    let counts = boards::listed_counts();
    assert_eq!(counts, (49, 13, 3, 86 - 2));
}

// --- Frames ----------------------------------------------------------------------

/// G4, G6 and G8.
#[test]
fn per_key_frames_are_the_descriptions() {
    let at = laptop("G733QR", "");
    let (mut dev, io) = connect(0x19B6, LEN, &at, Some(&says(3, 0x13, 0)));
    io.clear();
    dev.start().unwrap();
    assert_eq!(io.features(), [a("5D BC 00")]);
    io.clear();
    let zones = zone_names(&dev);
    assert_eq!(
        zones[1..],
        parts(&[("Light bar", 6), ("Logo", 1), ("Lid edges", 2)])
    );
    let keys = zones[0].1;
    let mut frame = vec![BLACK; dev.led_count()];
    for (name, c) in [("Esc", RED), ("F1", GREEN), ("F2", BLUE)] {
        frame[led(&dev, name)] = c;
    }
    frame[keys..keys + 6].fill(RED);
    frame[keys + 6] = WHITE;
    frame[keys + 7..].fill(BLUE);
    dev.write_frame(&frame).unwrap();
    let sent = io.features();
    assert_eq!(sent.len(), 12);
    let g6 = "5D BC 00 01 01 01 10 10 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 \
              FF 00 00 00 00 00 00 FF 00 00 00 FF";
    assert_eq!(sent[1], a(g6));
    let g8 = "5D BC 00 01 04 00 00 00 00 FF FF FF 00 00 00 FF 00 00 FF 00 00 FF 00 00 \
              FF 00 00 FF 00 00 FF 00 00 00 00 00 00 00 FF 00 00 FF";
    assert_eq!(sent[11], a(g8));
    let firsts: Vec<u8> = sent[..11].iter().map(|r| r[6]).collect();
    assert_eq!(firsts, (0..11).map(|i| i * 16).collect::<Vec<u8>>());
    // Unchanged: nothing. Forgotten, or after sleep: all of it.
    io.clear();
    dev.write_frame(&frame).unwrap();
    assert!(io.features().is_empty());
    dev.forget_shown();
    dev.write_frame(&frame).unwrap();
    assert_eq!(io.features(), sent);
    io.clear();
    dev.stop().unwrap();
    assert!(io.features().is_empty(), "the last frame stays");
    assert!(dev.write_frame(&frame).is_err());
    assert!(io.features().is_empty() && io.writes().is_empty());
}

/// G7 and G11.
#[test]
fn the_last_block_and_the_rear_strip_are_the_descriptions() {
    let mut slots = [BLACK; SLOTS];
    (slots[160], slots[161]) = (WHITE, WHITE);
    let blocks = messages::per_key(&slots);
    let g7 = a("5D BC 00 01 01 01 A0 07 00 FF FF FF FF FF FF");
    assert_eq!(blocks[10].to_vec(), g7);

    let (mut dev, io) = running(0x19B6, &laptop("G834JY", ""), Some(&says(3, 0x80, 0)));
    let n = dev.led_count();
    let mut frame = vec![BLACK; n];
    frame[n - REAR..].fill(RED);
    dev.write_frame(&frame).unwrap();
    let sent = io.features();
    assert_eq!(sent.len(), 15);
    let g11 = format!("5D BC 00 01 05 00 01 10 00{}", " FF 00 00".repeat(16));
    assert_eq!(sent[12], a(&g11));
    let heads: Vec<_> = sent[12..].iter().map(|r| (r[6], r[7])).collect();
    assert_eq!(heads, [(1, 16), (17, 16), (33, 7)]);
}

/// G5 and G9.
#[test]
fn four_zone_frames_are_the_descriptions() {
    let (cyan, magenta) = (Rgb::new(0, 0xFF, 0xFF), Rgb::new(0xFF, 0, 0xFF));
    let mut frame = vec![RED, GREEN, BLUE, WHITE];
    frame.extend([magenta; 3]);
    frame.extend([cyan; 3]);
    let (mut dev, io) = connect(0x19B6, LEN, &laptop("G713RC", ""), None);
    assert_eq!(io.features().len(), TRIES);
    io.clear();
    dev.start().unwrap();
    dev.write_frame(&frame).unwrap();
    let head = "5D BC 00 01 04 00 00 00 00 FF 00 00 00 FF 00 00 00 FF FF FF FF \
                00 00 00 00 00 00";
    let (right, left) = (" 00 FF FF".repeat(3), " FF 00 FF".repeat(3));
    let g9 = a(&format!("{head}{right}{left}"));
    assert_eq!(io.features(), [a("5D BC 01"), g9]);
    // The G513's bar runs the other way.
    let (mut dev, io) = running(0x19B6, &laptop("G513RC", ""), None);
    dev.write_frame(&frame).unwrap();
    assert_eq!(io.features(), [a(&format!("{head}{left}{right}"))]);
    // An early Strix starts like a per-key keyboard; one without a bar has 4 LEDs.
    let strix = laptop("G513", "ROG Strix");
    let (mut dev, io) = connect(0x1866, LEN, &strix, Some(&says(2, 0, 0)));
    io.clear();
    dev.start().unwrap();
    assert_eq!(io.features(), [a("5D BC 00")]);
    let (dev, _) = connect(0x19B6, LEN, &laptop("", ""), Some(&says(2, 0, 0)));
    assert_eq!(zone_names(&dev), parts(&[("Keyboard", 4)]));
}

/// G5 and G10.
#[test]
fn one_zone_frames_are_the_descriptions() {
    let (mut dev, io) = connect(0x19B6, LEN, &laptop("GU605MI", ""), None);
    io.clear();
    dev.start().unwrap();
    dev.write_frame(&[Rgb::new(0xFF, 0x80, 0)]).unwrap();
    let g10 = a("5D BC 01 01 00 00 00 00 00 FF 80 00");
    assert_eq!(io.features(), [a("5D BC 01"), g10]);
    assert!(dev.options().is_empty());
    // One colour only: the brightest value as red.
    let (mut dev, io) = running(0x19B6, &laptop("", ""), Some(&says(4, 0, 0x10)));
    dev.write_frame(&[Rgb::new(0, 0x80, 0x20)]).unwrap();
    assert_eq!(io.features(), [a("5D BC 01 01 00 00 00 00 00 80")]);
}

/// G12 and G13.
#[test]
fn keyboards_without_a_direct_mode_get_effect_and_set() {
    let (mut dev, io) = running(0x1866, &laptop("G531GW", ""), None);
    let g13 = a("5D B5");
    dev.write_frame(&[RED]).unwrap();
    dev.write_frame(&[RED]).unwrap();
    let still = a("5D B3 00 00 FF 00 00 EB");
    assert_eq!(io.features(), [still, g13.clone()], "only on a change");
    assert_eq!(dev.resend(), Resend::NEVER);
    io.clear();
    for (key, value) in [
        ("effect", json!("Breathing")),
        ("colour", serde_json::to_value(RED).unwrap()),
        ("second_colour", serde_json::to_value(BLUE).unwrap()),
    ] {
        dev.set_option(key, &value).unwrap();
    }
    dev.write_frame(&[GREEN]).unwrap();
    dev.write_frame(&[WHITE]).unwrap();
    let g12 = a("5D B3 00 01 FF 00 00 EB 00 01 00 00 FF");
    assert_eq!(io.features(), [g12, g13]);
    io.clear();
    dev.set_option("effect", &json!("Strobe")).unwrap();
    dev.set_option("speed", &json!("Fast")).unwrap();
    dev.write_frame(&[GREEN]).unwrap();
    assert_eq!(io.features()[0], a("5D B3 00 0A FF 00 00 F5"));
    // Only the board's effects.
    let (mut dev, _) = running(0x1866, &laptop("FA506NC", ""), None);
    assert!(dev.set_option("effect", &json!("Colour cycle")).is_ok());
    assert!(dev.set_option("effect", &json!("Strobe")).is_err());
    let (mut dev, _) = running(0x1866, &laptop("Unknown", ""), None);
    assert!(dev.options().is_empty());
    assert!(dev.set_option("effect", &json!("Breathing")).is_err());
}

#[test]
fn a_shorter_report_holds_effects_only() {
    let (mut dev, io) = connect(0x1854, EFFECT_LEN, &laptop("GL531", ""), None);
    assert!(
        io.features().is_empty(),
        "no query, whose reply has 64 bytes"
    );
    assert_eq!(dev.can.variant, Variant::Effects(""));
    dev.start().unwrap();
    dev.write_frame(&[RED]).unwrap();
    let short = |hex| packet(hex, EFFECT_LEN);
    assert_eq!(
        io.features(),
        [short("5D B3 00 00 FF 00 00 EB"), short("5D B5")]
    );
}

// --- Key layouts -----------------------------------------------------------------

#[test]
fn families_have_section_9_2s_slots() {
    let none = Areas::default();
    let slot = |family, iso, name: &str| {
        let l = Layout::per_key(family, iso, none);
        let names = l.zones[0].led_names.iter();
        names.zip(&l.places).find_map(|(n, p)| match p {
            Place::Slot(s) if n == name => Some(*s),
            _ => None,
        })
    };
    for (family, name, at) in [
        (Family::Strix15, "Next", 121),
        (Family::Strix15, "Right Fn", 142),
        (Family::Strix2019, "End", 121),
        (Family::Scar15, "Print Screen", 142),
        (Family::Scar15, "Up", 139),
        (Family::Scar15Of2021, "\\", 78),
        (Family::Scar15Of2021, "Up", 120),
        (Family::Strix16, "\\", 76),
        (Family::Strix16, "Left", 140),
        (Family::Strix17, "Delete", 38),
        (Family::Strix17, "KP Enter", 125),
        (Family::Strix17, "Left", 159),
        (Family::Strix18, "Up", 121),
        (Family::Strix18, "Right", 143),
        (Family::Zephyrus, "Right Ctrl", 138),
        (Family::Zephyrus, "Up", 140),
    ] {
        assert_eq!(slot(family, false, name), Some(at), "{family:?} {name}");
    }
    // Every family: no slot or name twice, all of them keys' slots.
    for (name, family) in FAMILIES {
        for iso in [false, true] {
            let l = Layout::per_key(family, iso, none);
            let names = &l.zones[0].led_names;
            for (i, n) in names.iter().enumerate() {
                assert!(!names[..i].contains(n), "{name}: {n}");
            }
            for (i, p) in l.places.iter().enumerate() {
                assert!(!l.places[..i].contains(p), "{name}: {p:?}");
            }
            for p in &l.places[..names.len()] {
                let on_keys = matches!(p, Place::Slot(s) if usize::from(*s) < KEY_SLOTS);
                assert!(on_keys, "{name}: {p:?}");
            }
            let count: usize = l.zones.iter().map(|z| z.led_count).sum();
            assert_eq!(l.places.len(), count);
            let extra = (iso && family.knows_iso()).then_some(106);
            assert_eq!(slot(family, iso, "\\ (ISO)"), extra, "{name}");
        }
    }
    let lid = Areas { lid: true, ..none };
    let ends = Layout::per_key(Family::Strix18, false, lid).zones;
    assert_eq!(ends.len(), 2, "its bar's ends are the lid's slots");
    assert_eq!(ends[1].led_count, 8);
}

#[test]
fn the_keyboard_can_be_picked() {
    let (mut dev, _) = running(0x19B6, &laptop("G733QR", ""), Some(&says(3, 2, 0)));
    assert_eq!(dev.options().len(), 1);
    dev.set_option("keyboard", &json!("Strix 18")).unwrap();
    assert_eq!(zone_names(&dev)[1].1, 8);
    dev.set_option("key_layout", &json!("ISO")).unwrap();
    led(&dev, "\\ (ISO)");
    let n = dev.led_count();
    dev.write_frame(&vec![RED; n]).unwrap();
    dev.set_option("keyboard", &json!("Detected")).unwrap();
    assert_eq!(zone_names(&dev)[1].1, 6);
    assert!(dev.set_option("keyboard", &json!("G15")).is_err());
}

// --- The allow-list --------------------------------------------------------------

/// An open gate for each kind of keyboard.
fn gates() -> Vec<Gate> {
    [
        Speaks::Nothing,
        Speaks::PerKey { rear: true },
        Speaks::FourZones { start: 1 },
        Speaks::OneZone,
        Speaks::Effects((0..=0x0C).collect()),
    ]
    .into_iter()
    .map(|speaks| {
        let mut gate = Gate::new(LEN);
        gate.set(speaks);
        gate.open();
        gate
    })
    .collect()
}

/// Everything section 11 forbids or leaves out, on every kind of keyboard.
#[test]
fn nothing_forbidden_passes_the_gate() {
    let refused = [
        "5D B4",
        "5D BD 01 FF FF FF FF",
        "5D BD 01 00 00 00",
        "5D B9",
        "5D BA C5 C4 02",
        "5D BA C6 64",
        "5A BA C5 C4 02",
        "5A 05 20 31 00 08",
        "5A D0 4E 01",
        "5A D0 8F 01",
        "5D C0 03 01",
        "5D C0 04 01 01",
        "5D C2",
        "5D D1 09 01 02",
        "5D D1 01 00 01",
        "5D D2 02 01 08 AB",
        "5D D3 00 00 07 FF C0 80 40 20 10 08",
        "5D D4 00 00 01 AB",
        "5D D4 00 00 01 AC",
        "5D D5 00 00 03 01 32",
        "5D D7 00 00 01 AC",
        "5D D8 02 00 01 80",
        "5E C5 01",
        "5E C0 02 01 00 EA 01",
        "5D BC 02 01 00 00 00 00 00 FF",
        "5D BC D0 01 03 00 00 0A 00 FF",
        "5D B3 01 00 FF 00 00 E1",
        "5D B3 00 0D FF 00 00 E1",
        "5D B3 00 00 FF 00 00 E1 01",
        "5D B3 00 00 FF 00 00 E1 00 FF",
        "5D B3 00 00 FF 00 00 E2",
        "5D B3 00 00 FF 00 00 E1 00 00 01",
        "5D B5 01",
        "5D 05 20 31 00 10",
        "5D 05 20 31 00 20 01",
    ];
    for gate in gates() {
        for hex in refused {
            assert!(gate.check(&a(hex)).is_err(), "{hex}");
        }
        // Any command byte alone: only "set", and the start of a direct mode.
        for command in 0..=255u8 {
            if gate.check(&a(&format!("5D {command:02X}"))).is_ok() {
                assert!(matches!(command, 0xB5 | 0xBC), "{command:02X}");
            }
        }
        assert!(gate.check(&packet("5D B5", 128)).is_err());
        assert!(gate.check(&[]).is_err());
    }
}

#[test]
fn each_kind_of_keyboard_gets_only_its_own_messages() {
    let samples: [Vec<Report>; 4] = [
        messages::per_key(&[RED; SLOTS]),
        vec![messages::four_zones(&[RED; ZONE_SLOTS])],
        vec![messages::one_zone(RED)],
        vec![
            messages::effect(BREATHE, RED, Speed::Slow, BLUE),
            messages::set(),
        ],
    ];
    let gates = gates();
    for (i, own) in samples.iter().enumerate() {
        for (j, gate) in gates.iter().skip(1).enumerate() {
            let passes = own.iter().all(|r| gate.check(r).is_ok());
            assert_eq!(passes, i == j, "messages {i} at {j}");
        }
        assert!(own.iter().all(|r| gates[0].check(r).is_err()));
    }
    // The rear strip's blocks only where the keyboard reports one, and all of
    // these only between start and stop.
    let mut gate = Gate::new(LEN);
    gate.set(Speaks::PerKey { rear: false });
    assert!(gate.check(&messages::query()).is_ok());
    assert!(gate.check(&messages::greet()).is_ok());
    assert!(gate.check(&messages::start(0)).is_err());
    assert!(gate.check(&samples[0][0]).is_err());
    gate.open();
    assert!(gate.check(&samples[0][0]).is_ok());
    for block in messages::rear(&[RED; REAR]) {
        assert!(gate.check(&block).is_err());
        assert!(gates[1].check(&block).is_ok());
    }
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
    let others = [&rest, include_str!("boards.rs"), include_str!("layout.rs")];
    for call in ["send_feature_report(", "send_output_report(", ".write("] {
        assert!(others.iter().all(|s| !s.contains(call)), "{call}");
    }
}

/// A keyboard is named after the collection `open` opens, its id in the settings: the
/// first on page FF31 whose report is a keyboard's. Where the light bar's (128
/// bytes) comes first, detection matched that one, on Windows (a collection of its
/// own) and on Linux (another interface) alike; detection gives the settings the
/// keyboard's ids (`crate::NAMED_AFTER`).
#[test]
fn a_keyboard_is_named_after_the_collection_whose_report_fits() {
    use crate::laptop_usb::tests::{Listed, matched_and_named};
    let pid = 0x19B6;
    let keyboard = descriptor(Kind::Feature, Some(messages::ID), messages::LEN as u16 - 1);
    let bar = descriptor(Kind::Feature, Some(messages::ID), 127);
    let lit = |l: &Listed| lighting(pid, l.iface, l.page);
    let windows = [
        Listed { iface: 0, page: PAGE, usage: 0x76, path: r"\\?\hid#vid_0b05&pid_19b6&mi_00&col01#8&2f3a1b&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}", desc: bar.clone() },
        Listed { iface: 0, page: PAGE, usage: 0x79, path: r"\\?\hid#vid_0b05&pid_19b6&mi_00&col02#8&2f3a1b&0&0001#{4d1e55b2-f16f-11cf-88cb-001111000030}", desc: keyboard.clone() },
    ];
    assert_eq!(matched_and_named(DRIVER, (VID, pid), &windows, lit, check_reports), (0, 1));
    let linux = [
        Listed { iface: 0, page: PAGE, usage: 0x76, path: "/dev/hidraw0", desc: bar },
        Listed { iface: 2, page: PAGE, usage: 0x76, path: "/dev/hidraw2", desc: keyboard.clone() },
    ];
    assert_eq!(matched_and_named(DRIVER, (VID, pid), &linux, lit, check_reports), (0, 1));
    // The DUO: only its interface 2, where detection matches it too.
    let duo = [
        Listed { iface: 0, page: PAGE, usage: 0x76, path: "/dev/hidraw0", desc: keyboard.clone() },
        Listed { iface: 2, page: PAGE, usage: 0x76, path: "/dev/hidraw2", desc: keyboard },
    ];
    let lit = |l: &Listed| lighting(DUO, l.iface, l.page);
    assert_eq!(matched_and_named(DRIVER, (VID, DUO), &duo, lit, check_reports), (1, 1));
}
