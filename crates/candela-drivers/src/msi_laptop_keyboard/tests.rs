//! Tests of the MSI laptop keyboard driver. The golden traces in
//! `tests/traces/msi_laptop_keyboard-*.jsonl` are what msi-perkeyrgb (commit
//! e185a29e86) sends for the same steps: its own `config.py` and
//! `msiprotocol.py` made them, for `--model GE63 --steady 123456` followed by a
//! configuration file with `10-19,24-33,38-46,52-58,67-72 steady 00ff00` (the
//! letters, digits and F1 to F6, which are one region), and for `--model GS65`
//! with a configuration file setting every key black, then `10` (the 1 key) red,
//! `110` (Home) green, `115` (End) blue and `fn` white.

use super::gate::{Gate, Out};
use super::keymaps::{self, DEFAULT_MODEL, KEYMAPS};
use super::layout::{self, FN, Layout};
use super::messages::{self, COLOURS_LEN, ENTRIES, ENTRIES_AT, ENTRY_LEN, REGIONS};
use super::*;
use crate::hid_util::{MockIo, ReplayIo, parse_trace};
use candela_core::ZoneLayout;
use serde_json::json;

const RED: Rgb = Rgb::new(0xFF, 0x00, 0x00);
const GREEN: Rgb = Rgb::new(0x00, 0xFF, 0x00);
const BLUE: Rgb = Rgb::new(0x00, 0x00, 0xFF);
const TEAL: Rgb = Rgb::new(0x12, 0x34, 0x56);

const GE63_STEADY: &str = include_str!("../../tests/traces/msi_laptop_keyboard-ge63-steady.jsonl");
const GS65_KEYS: &str = include_str!("../../tests/traces/msi_laptop_keyboard-gs65-keys.jsonl");

const ALPHANUM: u8 = 0x2A;
const ENTER: u8 = 0x0B;
const MODIFIERS: u8 = 0x18;
const NUMPAD: u8 = 0x24;
const HOME: u8 = 0x4A;
const END: u8 = 0x4D;
const KP_STAR: u8 = 0x55;
const ONE: u8 = 0x1E;

fn meta() -> Meta {
    Meta {
        id: format!("{DRIVER}:1038:1122:test"),
        location: "/dev/hidraw7".into(),
        serial: None,
    }
}

/// A keyboard over `io`, set to `model`, without pauses between reports.
fn keyboard_on<I: HidIo>(io: I, model: &str) -> Keyboard<I> {
    let mut kb = Keyboard::new(io, meta(), Duration::ZERO);
    kb.set_option(OPTION_MODEL, &json!(model)).unwrap();
    kb
}

fn keyboard(model: &str) -> (Keyboard<MockIo>, MockIo) {
    let io = MockIo::new();
    (keyboard_on(io.clone(), model), io)
}

/// A vendor collection with one feature report of `len` payload bytes.
fn feature_descriptor(id: Option<u8>, len: u16) -> Vec<u8> {
    let mut d = vec![0x06, 0xC0, 0xFF, 0x09, 0x01, 0xA1, 0x01];
    if let Some(id) = id {
        d.extend([0x85, id]);
    }
    let [lo, hi] = len.to_le_bytes();
    d.extend([
        0x09, 0x02, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x96, lo, hi, 0xB1, 0x02, 0xC0,
    ]);
    d
}

#[test]
fn only_an_interface_with_the_colours_report_is_opened() {
    for (id, len) in [(Some(0x0E), 523), (None, 524), (None, 523)] {
        assert_eq!(check_reports(&feature_descriptor(id, len)), Ok(()), "{id:?} {len}");
    }
    for (id, len) in [(Some(0x0E), 64), (Some(0x0C), 523), (None, 642)] {
        assert!(check_reports(&feature_descriptor(id, len)).is_err(), "{id:?} {len}");
    }
    // An ordinary boot keyboard's collection: an input report only.
    let keyboard = [
        0x05, 0x01, 0x09, 0x06, 0xA1, 0x01, 0x05, 0x07, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0x00, 0x25,
        0x01, 0x75, 0x01, 0x95, 0x08, 0x81, 0x02, 0xC0,
    ];
    assert!(check_reports(&keyboard).is_err());
}

fn running(model: &str) -> (Keyboard<MockIo>, MockIo) {
    let (mut kb, io) = keyboard(model);
    kb.start().unwrap();
    (kb, io)
}

/// A frame with each LED's colour from its key code.
fn frame<I: HidIo>(kb: &Keyboard<I>, colour: impl Fn(u8) -> Rgb) -> Vec<Rgb> {
    kb.layout.codes.iter().map(|&c| colour(c)).collect()
}

fn region_of(code: u8) -> u8 {
    messages::region_of(code).unwrap().id
}

/// The regions (byte 2) of the feature reports sent, in order.
fn regions_sent(io: &MockIo) -> Vec<u8> {
    io.features().iter().map(|r| r[2]).collect()
}

fn layout(model: &str) -> Layout {
    Layout::of(keymaps::find(model).unwrap())
}

/// A colours report of `model` for `region` as the driver builds it.
fn report(model: &str, region: u8, colour: Rgb) -> [u8; COLOURS_LEN] {
    let shapes = layout(model).shapes();
    let (_, codes) = shapes.iter().find(|(id, _)| *id == region).unwrap();
    let keys: Vec<(u8, Rgb)> = codes.iter().map(|&c| (c, colour)).collect();
    messages::colours(region, &keys)
}

fn open_gate(model: &str) -> Gate {
    let mut gate = Gate::new(layout(model).shapes());
    gate.open();
    gate
}

// --- The device and its ids ------------------------------------------------------

#[test]
fn the_controller_is_the_one_msi_perkeyrgb_names() {
    let [e] = SUPPORTED else {
        panic!("one controller")
    };
    assert_eq!(
        (e.driver, e.vendor, e.vid, e.pid),
        (DRIVER, "MSI", 0x1038, Some(0x1122))
    );
    assert_eq!(
        (e.interface, e.usage_page, e.usage, e.collection),
        (None, None, None, None)
    );
    assert!(e.experimental, "experimental until tested on hardware");
    // Detection gives it to this driver, whatever the interface.
    let matcher = crate::Matcher::new(&[]);
    for (number, page, usage) in [(0, 0xFFC0, 1), (1, 0x0001, 6), (-1, 0xFF00, 1)] {
        let iface = crate::Interface::new(0x1038, 0x1122, number, page, usage, "/dev/hidraw7");
        assert_eq!(matcher.find(&iface).unwrap().entry.driver, DRIVER);
    }
    // Only by its own ids: never another device, as a device rule would hand it over.
    assert!(not_the_controller(0x1038, 0x1122).is_none());
    for (vid, pid) in [
        (0x1038, 0x1161),
        (0x1038, 0x1702),
        (0x1462, 0x1122),
        (0x1770, 0xFF00),
    ] {
        assert!(
            not_the_controller(vid, pid).is_some(),
            "{vid:04x}:{pid:04x}"
        );
    }
}

#[test]
fn it_is_a_keyboard_with_live_colours() {
    let (kb, _) = keyboard("GE63");
    let info = kb.info();
    assert_eq!(
        (info.kind, info.driver.as_str(), info.vendor.as_str()),
        (DeviceKind::Keyboard, DRIVER, "MSI")
    );
    let caps = kb.capabilities();
    assert_eq!(caps.output.max_fps(), Some(MAX_FPS));
    assert!(caps.keepalive_ms.is_none());
    assert!(caps.notes[0].contains("saves nothing"));
    let resend = kb.resend();
    assert_eq!((resend.first, resend.every), (Resend::DEFAULT.first, None));
}

// --- The port of msi-perkeyrgb's tables ------------------------------------------

#[test]
fn the_keymaps_are_msi_perkeyrgbs() {
    assert_eq!(
        KEYMAPS[0].models,
        [
            "GE63", "GE73", "GE75", "GS63", "GS73", "GS75", "GX63", "GT63", "GL63"
        ]
    );
    assert_eq!(KEYMAPS[1].models, ["GS65"]);
    assert_eq!(keymaps::find(DEFAULT_MODEL), Some(&KEYMAPS[0]));
    assert_eq!(keymaps::models().count(), 10);
    let (others, gs65) = (KEYMAPS[0].keys, KEYMAPS[1].keys);
    assert_eq!((others.len(), gs65.len()), (102, 104));
    // The GS65's keys are the others' with Home and End.
    let extra: Vec<(u8, u8)> = gs65
        .iter()
        .copied()
        .filter(|k| !others.contains(k))
        .collect();
    assert_eq!(extra, [(110, HOME), (115, END)]);
    assert!(others.iter().all(|k| gs65.contains(k)));
    for keymap in &KEYMAPS {
        let keys = keymap.keys;
        // In X11 order, as the source's `all` (9-133) sends them, Fn last.
        assert_eq!(keys.last(), Some(&(0, FN)));
        let x11: Vec<u8> = keys[..keys.len() - 1].iter().map(|k| k.0).collect();
        assert!(
            x11.windows(2).all(|w| w[0] < w[1]) && x11[0] == 9 && x11.iter().all(|&c| c <= 133)
        );
        // One key per code, each in exactly one region.
        for (i, &(_, code)) in keys.iter().enumerate() {
            assert!(keys[..i].iter().all(|k| k.1 != code), "{code} twice");
            assert_eq!(
                REGIONS.iter().filter(|r| r.codes.contains(&code)).count(),
                1,
                "{code}"
            );
        }
        // A few keys by name: Esc first, the space bar, left Windows, Fn.
        for (x11, code, name) in [
            (9, 0x29, "Esc"),
            (65, 0x2C, "Space"),
            (133, 0xE3, "Left Win"),
            (0, FN, "Fn"),
        ] {
            assert!(keys.contains(&(x11, code)), "{name}");
            assert_eq!(layout::label(code), name);
        }
    }
}

#[test]
fn the_regions_are_msi_perkeyrgbs() {
    let ids: Vec<u8> = REGIONS.iter().map(|r| r.id).collect();
    assert_eq!(ids, [ALPHANUM, ENTER, MODIFIERS, NUMPAD]);
    for (i, r) in REGIONS.iter().enumerate() {
        // Each region's id is the number of its keys.
        assert_eq!(usize::from(r.id), r.codes.len());
        assert!(r.codes.len() <= ENTRIES && !r.codes.contains(&0));
        for code in r.codes {
            assert!(
                REGIONS[..i].iter().all(|o| !o.codes.contains(code)),
                "{code}"
            );
        }
    }
    assert_eq!(region_of(FN), MODIFIERS);
    assert_eq!(region_of(KP_STAR), NUMPAD);
    assert!(messages::region_of(0).is_none() && messages::region_of(0xE7).is_none());
}

#[test]
fn keys_go_out_by_region_in_the_sources_order() {
    for (model, numpad) in [("GE63", 34), ("GS65", 36)] {
        let shapes = layout(model).shapes();
        let summary: Vec<(u8, usize, u8)> = shapes
            .iter()
            .map(|(id, codes)| (*id, codes.len(), codes[0]))
            .collect();
        // Esc's region first, then the 1 key's, Enter's and the keypad *'s.
        assert_eq!(
            summary,
            [
                (MODIFIERS, 23, 0x29),
                (ALPHANUM, 42, ONE),
                (ENTER, 3, 0x28),
                (NUMPAD, numpad, KP_STAR)
            ],
            "{model}"
        );
    }
    // Home and End go where their X11 codes put them.
    let gs65 = layout("GS65").shapes();
    let numpad = &gs65[3].1;
    let at = |code: u8| numpad.iter().position(|&c| c == code).unwrap();
    assert_eq!(numpad[at(HOME) - 1..=at(HOME) + 1], [0x46, HOME, 0x52]);
    assert_eq!(numpad[at(END) - 1..=at(END) + 1], [0x4F, END, 0x51]);
    // The source's grouping: regions in the order of their first key.
    assert_eq!(
        messages::by_region([0x55, 0x29, 0x1E, 0x00, 0x2C]),
        [
            (NUMPAD, vec![0x55]),
            (MODIFIERS, vec![0x29, 0x2C]),
            (ALPHANUM, vec![0x1E])
        ]
    );
}

#[test]
fn every_key_has_its_own_cell_and_name() {
    for (model, leds) in [("GE63", 102), ("GS65", 104)] {
        let l = layout(model);
        let zone = &l.zone;
        assert_eq!(
            (zone.name.as_str(), zone.led_count, l.codes.len()),
            ("Keys", leds, leds)
        );
        let ZoneLayout::Matrix { width, height, map } = &zone.layout else {
            panic!("a matrix")
        };
        assert_eq!((*width, *height), (22, 6));
        let mut seen: Vec<u16> = map.iter().flatten().copied().collect();
        seen.sort_unstable();
        assert_eq!(seen, (0..leds as u16).collect::<Vec<_>>(), "every LED once");
        // In row order, and every name once.
        let cells: Vec<(u8, u8)> = l.codes.iter().map(|&c| layout::cell(c).unwrap()).collect();
        assert!(cells.windows(2).all(|w| w[0] < w[1]), "{model}");
        for (i, name) in zone.led_names.iter().enumerate() {
            assert!(!zone.led_names[..i].contains(name), "{name} twice");
            assert!(!name.starts_with("Key "), "{name}");
        }
        for name in ["Esc", "Fn", "\\ (ISO)", "KP Enter", "Pause"] {
            assert!(zone.led_names.iter().any(|n| n == name), "{model}: {name}");
        }
        let has = |name: &str| zone.led_names.iter().any(|n| n == name);
        assert_eq!(
            (has("Home"), has("End")),
            (model == "GS65", model == "GS65")
        );
        // Each report carries LEDs of its own region, every LED in one report.
        let mut carried: Vec<usize> = l.reports.iter().flat_map(|r| r.leds.clone()).collect();
        for r in &l.reports {
            assert!(r.leds.iter().all(|&i| region_of(l.codes[i]) == r.region));
        }
        carried.sort_unstable();
        assert_eq!(carried, (0..leds).collect::<Vec<_>>());
    }
}

// --- The reports -----------------------------------------------------------------

#[test]
fn a_colours_report_is_laid_out_as_the_source_lays_it_out() {
    let r = messages::colours(
        ENTER,
        &[(0x28, Rgb::new(1, 2, 3)), (0x31, Rgb::new(4, 5, 6))],
    );
    assert_eq!(r.len(), 524);
    assert_eq!(r[..4], [0x0E, 0x00, 0x0B, 0x00]);
    assert_eq!(
        r[4..16],
        [0x01, 0x02, 0x03, 0, 0, 0, 0, 0, 0, 0x01, 0x00, 0x28]
    );
    assert_eq!(
        r[16..28],
        [0x04, 0x05, 0x06, 0, 0, 0, 0, 0, 0, 0x01, 0x00, 0x31]
    );
    assert!(r[28..522].iter().all(|&b| b == 0));
    assert_eq!(r[522..], [0x08, 0x39]);
    let refresh = messages::refresh();
    assert_eq!(refresh.len(), 64);
    assert_eq!(refresh[0], 0x09);
    assert!(refresh[1..].iter().all(|&b| b == 0));
}

#[test]
fn golden_ge63_a_steady_colour_then_the_letters() {
    let io = ReplayIo::new(parse_trace(GE63_STEADY).unwrap());
    let mut kb = keyboard_on(io.clone(), "GE63");
    kb.start().unwrap();
    let all = frame(&kb, |_| TEAL);
    kb.write_frame(&all).unwrap();
    let letters = frame(&kb, |c| {
        if region_of(c) == ALPHANUM {
            GREEN
        } else {
            TEAL
        }
    });
    kb.write_frame(&letters).unwrap();
    kb.stop().unwrap();
    io.finish().unwrap();
}

#[test]
fn golden_gs65_keys_of_their_own() {
    let io = ReplayIo::new(parse_trace(GS65_KEYS).unwrap());
    let mut kb = keyboard_on(io.clone(), "GS65");
    kb.start().unwrap();
    let keys = frame(&kb, |c| match c {
        ONE => RED,
        HOME => GREEN,
        END => BLUE,
        FN => Rgb::WHITE,
        _ => Rgb::BLACK,
    });
    kb.write_frame(&keys).unwrap();
    kb.stop().unwrap();
    io.finish().unwrap();
}

// --- The allow-list --------------------------------------------------------------

#[test]
fn nothing_passes_before_start_or_after_stop() {
    let mut gate = Gate::new(layout("GE63").shapes());
    let colours = report("GE63", ALPHANUM, TEAL);
    let refresh = messages::refresh();
    assert!(gate.check(&Out::Feature(&colours)).is_err());
    assert!(gate.check(&Out::Output(&refresh)).is_err());
    gate.open();
    assert!(gate.check(&Out::Feature(&colours)).is_ok());
    assert!(gate.check(&Out::Output(&refresh)).is_ok());
    gate.close();
    assert!(gate.check(&Out::Feature(&colours)).is_err());
    assert!(gate.check(&Out::Output(&refresh)).is_err());
}

#[test]
fn only_the_colours_may_change_in_a_colours_report() {
    for model in ["GE63", "GS65"] {
        let gate = open_gate(model);
        for (region, codes) in layout(model).shapes() {
            let good = report(model, region, TEAL);
            assert!(gate.check(&Out::Feature(&good)).is_ok());
            for i in 0..COLOURS_LEN {
                let colour_byte = i >= ENTRIES_AT
                    && i < ENTRIES_AT + codes.len() * ENTRY_LEN
                    && (i - ENTRIES_AT) % ENTRY_LEN < 3;
                for flip in [0x01, 0x80, 0xFF] {
                    let mut bad = good;
                    bad[i] ^= flip;
                    let passed = gate.check(&Out::Feature(&bad)).is_ok();
                    assert_eq!(
                        passed, colour_byte,
                        "{model}: region {region:02X}, byte {i}"
                    );
                }
            }
        }
        // The refresh has no free byte at all.
        let refresh = messages::refresh();
        for i in 0..refresh.len() {
            let mut bad = refresh;
            bad[i] ^= 0x01;
            assert!(gate.check(&Out::Output(&bad)).is_err(), "byte {i}");
        }
    }
}

#[test]
fn no_other_report_id_or_length_passes() {
    let gate = open_gate("GE63");
    let good = report("GE63", MODIFIERS, TEAL);
    for id in 0..=u8::MAX {
        let mut feature = good;
        feature[0] = id;
        assert_eq!(
            gate.check(&Out::Feature(&feature)).is_ok(),
            id == 0x0E,
            "{id:02X}"
        );
        let mut output = messages::refresh();
        output[0] = id;
        assert_eq!(
            gate.check(&Out::Output(&output)).is_ok(),
            id == 0x09,
            "{id:02X}"
        );
        // Each kind only the way it goes: no colours as an output report, no
        // refresh as a feature report.
        assert!(gate.check(&Out::Output(&feature)).is_err());
        assert!(gate.check(&Out::Feature(&output)).is_err());
    }
    for len in [0, 1, 4, 63, 64, 65, 92, 523, 525, 1024] {
        let mut resized = good.to_vec();
        resized.resize(len, 0);
        assert!(gate.check(&Out::Feature(&resized)).is_err(), "{len}");
        if len != messages::REFRESH_LEN {
            let mut refresh = messages::refresh().to_vec();
            refresh.resize(len, 0);
            assert!(gate.check(&Out::Output(&refresh)).is_err(), "{len}");
        }
    }
}

#[test]
fn presets_effects_and_the_sources_disable_never_pass() {
    let gate = open_gate("GE63");
    let padded = |head: &[u8], len: usize| {
        let mut r = vec![0u8; len];
        r[..head.len()].copy_from_slice(head);
        r
    };
    // The presets' other reports, as their first bytes and lengths are in the
    // source's preset files: an effect definition, report 0x0D (a save?), 0x1C.
    for preset in [
        padded(&[0x0B, 0x00, 0x04], 524),
        padded(&[0x0D, 0x00, 0x02], 64),
        padded(&[0x1C, 0x00, 0x10], 92),
    ] {
        assert!(gate.check(&Out::Feature(&preset)).is_err());
        assert!(gate.check(&Out::Output(&preset)).is_err());
    }
    // A key with an effect or reactive mode, an effect id, a reactive colour or a
    // reactive duration (the effects protocol): refused, on any key.
    let good = report("GE63", ALPHANUM, TEAL);
    for entry in [0, 5, 41] {
        let at = ENTRIES_AT + entry * ENTRY_LEN;
        for (offset, value) in [
            (9, 0x00),
            (9, 0x02),
            (9, 0x08),
            (8, 0x03),
            (3, 0x40),
            (5, 0x01),
            (6, 0xE8),
            (7, 0x03),
        ] {
            let mut bad = good;
            bad[at + offset] = value;
            assert!(
                gate.check(&Out::Feature(&bad)).is_err(),
                "entry {entry}, byte {offset}"
            );
        }
    }
    // The source's `--disable`: every code of the region, with an entry for code 0.
    let enter = REGIONS.iter().find(|r| r.id == ENTER).unwrap();
    let mut keys: Vec<(u8, Rgb)> = enter.codes.iter().map(|&c| (c, Rgb::BLACK)).collect();
    keys.push((0, Rgb::BLACK));
    assert!(
        gate.check(&Out::Feature(&messages::colours(ENTER, &keys)))
            .is_err()
    );
}

#[test]
fn a_region_in_part_with_other_keys_or_in_another_order_is_refused() {
    let gate = open_gate("GE63");
    let shapes = layout("GE63").shapes();
    let (_, numpad) = shapes.iter().find(|(id, _)| *id == NUMPAD).unwrap();
    let with = |codes: &[u8]| -> [u8; COLOURS_LEN] {
        let keys: Vec<(u8, Rgb)> = codes.iter().map(|&c| (c, TEAL)).collect();
        messages::colours(NUMPAD, &keys)
    };
    assert!(gate.check(&Out::Feature(&with(numpad))).is_ok());
    // One key short, one more (Home, which the GE63 hasn't), two swapped.
    assert!(
        gate.check(&Out::Feature(&with(&numpad[..numpad.len() - 1])))
            .is_err()
    );
    let mut more = numpad.clone();
    more.push(HOME);
    assert!(gate.check(&Out::Feature(&with(&more))).is_err());
    let mut swapped = numpad.clone();
    swapped.swap(0, 1);
    assert!(gate.check(&Out::Feature(&with(&swapped))).is_err());
    // Another region's id over these keys, or a region id the keyboard hasn't.
    for id in 0..=u8::MAX {
        let mut r = with(numpad);
        r[2] = id;
        assert_eq!(
            gate.check(&Out::Feature(&r)).is_ok(),
            id == NUMPAD,
            "{id:02X}"
        );
    }
}

#[test]
fn the_allow_list_follows_the_model() {
    let (ge63, gs65) = (open_gate("GE63"), open_gate("GS65"));
    let numpad_gs65 = report("GS65", NUMPAD, TEAL);
    let numpad_ge63 = report("GE63", NUMPAD, TEAL);
    assert!(gs65.check(&Out::Feature(&numpad_gs65)).is_ok());
    assert!(ge63.check(&Out::Feature(&numpad_gs65)).is_err());
    assert!(gs65.check(&Out::Feature(&numpad_ge63)).is_err());
    // The other regions are the same on both.
    for region in [MODIFIERS, ALPHANUM, ENTER] {
        let r = report("GE63", region, TEAL);
        assert!(ge63.check(&Out::Feature(&r)).is_ok() && gs65.check(&Out::Feature(&r)).is_ok());
    }
}

#[test]
fn only_the_port_writes_and_the_gate_comes_first() {
    let sources = [
        ("mod.rs", include_str!("mod.rs")),
        ("gate.rs", include_str!("gate.rs")),
        ("keymaps.rs", include_str!("keymaps.rs")),
        ("layout.rs", include_str!("layout.rs")),
        ("messages.rs", include_str!("messages.rs")),
    ];
    let count =
        |needle: &str| -> usize { sources.iter().map(|(_, s)| s.matches(needle).count()).sum() };
    // One feature report write and one output report write, and no reads.
    assert_eq!(count("send_feature_report("), 1);
    assert_eq!(count(".write("), 1);
    for read in ["read_timeout", "get_feature_report", "get_input_report"] {
        assert_eq!(count(read), 0, "{read}");
    }
    // Both in `Port::send`, after the gate's check.
    let src = sources[0].1;
    let send = src.find("    fn send(&mut self, out: Out<'_>)").unwrap();
    let body = &src[send..send + src[send..].find("\n    }\n").unwrap()];
    let check = body.find("self.gate.check(&out)").unwrap();
    let feature = body.find("self.io.send_feature_report(report)").unwrap();
    let output = body.find("self.io.write(report)").unwrap();
    assert!(check < feature && check < output);
    // The handle is touched nowhere else.
    assert_eq!(count(".io."), 2);
}

// --- Frames, start and stop ------------------------------------------------------

#[test]
fn start_and_stop_send_nothing() {
    let (mut kb, io) = keyboard("GE63");
    kb.start().unwrap();
    kb.stop().unwrap();
    kb.start().unwrap();
    kb.stop().unwrap();
    assert!(io.sequence().is_empty());
}

#[test]
fn frames_go_out_only_between_start_and_stop() {
    let (mut kb, io) = keyboard("GE63");
    let all = frame(&kb, |_| TEAL);
    assert!(kb.write_frame(&all).is_err());
    kb.start().unwrap();
    kb.write_frame(&all).unwrap();
    kb.stop().unwrap();
    io.clear();
    assert!(kb.write_frame(&all).is_err());
    assert!(io.sequence().is_empty());
}

#[test]
fn a_frame_sends_the_regions_that_changed_then_the_refresh() {
    let (mut kb, io) = running("GE63");
    let mut colours = frame(&kb, |_| TEAL);
    kb.write_frame(&colours).unwrap();
    // The first frame: every region, then the refresh as an output report.
    assert_eq!(regions_sent(&io), [MODIFIERS, ALPHANUM, ENTER, NUMPAD]);
    assert_eq!(io.writes(), [messages::refresh().to_vec()]);
    let order: Vec<bool> = io.sequence().iter().map(|(feature, _)| *feature).collect();
    assert_eq!(order, [true, true, true, true, false]);
    // The same frame again: nothing.
    io.clear();
    kb.write_frame(&colours).unwrap();
    assert!(io.sequence().is_empty());
    // One key: its region, with every key of the region, and the refresh.
    let at =
        |kb: &Keyboard<MockIo>, code: u8| kb.layout.codes.iter().position(|&c| c == code).unwrap();
    colours[at(&kb, ONE)] = RED;
    kb.write_frame(&colours).unwrap();
    assert_eq!(regions_sent(&io), [ALPHANUM]);
    let sent = &io.features()[0];
    let keys: Vec<(u8, Rgb)> = layout("GE63").shapes()[1]
        .1
        .iter()
        .map(|&c| (c, if c == ONE { RED } else { TEAL }))
        .collect();
    assert_eq!(sent[..], messages::colours(ALPHANUM, &keys)[..]);
    assert_eq!(io.writes().len(), 1);
    // Fn and the keypad *: their two regions, in the source's order.
    io.clear();
    colours[at(&kb, KP_STAR)] = BLUE;
    colours[at(&kb, FN)] = GREEN;
    kb.write_frame(&colours).unwrap();
    assert_eq!(regions_sent(&io), [MODIFIERS, NUMPAD]);
    // Forgotten: every region again.
    io.clear();
    kb.forget_shown();
    kb.write_frame(&colours).unwrap();
    assert_eq!(regions_sent(&io), [MODIFIERS, ALPHANUM, ENTER, NUMPAD]);
    assert_eq!(io.writes().len(), 1);
}

#[test]
fn a_frame_of_another_size_is_refused() {
    let (mut kb, io) = running("GE63");
    let mut colours = frame(&kb, |_| TEAL);
    colours.pop();
    assert!(kb.write_frame(&colours).is_err());
    colours.extend([TEAL, TEAL]);
    assert!(kb.write_frame(&colours).is_err());
    assert!(io.sequence().is_empty());
}

/// A handle whose `n`-th feature report (from 0) fails.
struct FailsAt {
    io: MockIo,
    n: usize,
    sent: usize,
}

impl HidIo for FailsAt {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        self.io.write(data)
    }
    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        self.io.read_timeout(buf, timeout_ms)
    }
    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        self.sent += 1;
        if self.sent - 1 == self.n {
            return Err(DeviceError::Io("unplugged for a moment".into()));
        }
        self.io.send_feature_report(data)
    }
    fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        self.io.get_feature_report(buf)
    }
}

#[test]
fn after_a_failed_report_the_next_frame_sends_everything() {
    let io = MockIo::new();
    let mut kb = keyboard_on(
        FailsAt {
            io: io.clone(),
            n: 1,
            sent: 0,
        },
        "GE63",
    );
    kb.start().unwrap();
    let colours = frame(&kb, |_| TEAL);
    assert!(kb.write_frame(&colours).is_err());
    assert_eq!(regions_sent(&io), [MODIFIERS]);
    assert!(io.writes().is_empty(), "no refresh after a failed report");
    io.clear();
    kb.write_frame(&colours).unwrap();
    assert_eq!(regions_sent(&io), [MODIFIERS, ALPHANUM, ENTER, NUMPAD]);
    assert_eq!(io.writes().len(), 1);
}

#[test]
fn reports_are_at_least_the_gap_apart() {
    let io = MockIo::new();
    let mut kb = Keyboard::new(io.clone(), meta(), Duration::from_millis(5));
    kb.start().unwrap();
    let colours = frame(&kb, |_| TEAL);
    let began = Instant::now();
    kb.write_frame(&colours).unwrap();
    // Five reports, four gaps.
    assert_eq!(io.sequence().len(), 5);
    assert!(began.elapsed() >= Duration::from_millis(20));
    assert_eq!(GAP, Duration::from_millis(10), "msi-perkeyrgb's pause");
}

#[test]
fn the_laptop_model_picks_the_keys() {
    let (mut kb, io) = running("GE63");
    let options = kb.options();
    let [option] = &options[..] else {
        panic!("one option")
    };
    assert_eq!(option.key, OPTION_MODEL);
    assert_eq!(option.group.as_deref(), Some(OPTION_GROUP_LAYOUT));
    assert_eq!(
        (option.value.clone(), option.default.clone()),
        (json!("GE63"), json!("GE63"))
    );
    let candela_core::OptionKind::Choice { options: models } = &option.kind else {
        panic!("a choice")
    };
    assert_eq!(
        models,
        &[
            "GE63", "GE73", "GE75", "GL63", "GS63", "GS65", "GS73", "GS75", "GT63", "GX63"
        ]
    );
    assert_eq!(kb.zones()[0].led_count, 102);
    kb.write_frame(&frame(&kb, |_| TEAL)).unwrap();
    // The GS65: two keys more, and every region goes out again.
    io.clear();
    kb.set_option(OPTION_MODEL, &json!("GS65")).unwrap();
    assert_eq!(kb.zones()[0].led_count, 104);
    assert_eq!(kb.options()[0].value, json!("GS65"));
    assert!(io.sequence().is_empty(), "choosing sends nothing");
    kb.write_frame(&frame(&kb, |_| TEAL)).unwrap();
    assert_eq!(regions_sent(&io), [MODIFIERS, ALPHANUM, ENTER, NUMPAD]);
    assert_eq!(io.features()[3][..], report("GS65", NUMPAD, TEAL)[..]);
    // Frames of the old size are refused now.
    assert!(kb.write_frame(&[TEAL; 102]).is_err());
    // A model of the same keys: the same layout.
    kb.set_option(OPTION_MODEL, &json!("GE75")).unwrap();
    assert_eq!(kb.zones()[0].led_count, 102);
    for bad in [json!("GT75"), json!("ge63"), json!(63), json!(null)] {
        assert!(kb.set_option(OPTION_MODEL, &bad).is_err(), "{bad}");
    }
    assert_eq!(kb.options()[0].value, json!("GE75"));
    assert!(kb.set_option("brightness", &json!(50)).is_err());
}
