//! Tests of the headsets' settings, from `docs/protocols/steelseries-headsets.md`
//! (the section and golden-packet numbers here are that file's): the golden
//! packets of section 13 byte for byte, the allow-list against sections 6 and 11
//! (a test for each row of section 11), reply matching (section 5), the limits of
//! section 8 and the sequences of section 7. The bench checks every report
//! against the allow-list once more before it records it.

use super::super::models::{self, Kind as LineKind, LEFT_OUT, MODELS, Model, NEVER_OPEN};
use super::super::protocol::{Kind as Rk, Lengths, Permits, Report};
use super::super::tests::{Bench, QUICK, Rig, golden, level, new_rig, out_bytes, possible, reply};
use super::super::{NOTE_HEADSET, NOTE_HEADSET_GG, NOTE_RULE, RULE_NO_SETTINGS, Timing, VID, never_open};
use super::*;
use crate::hid_util::MockIo;
use candela_core::{Device, OptionKind, OutputMode, Resend};
use serde_json::json;

// ---------------------------------------------------------------------------
// Section 13, as the description prints it.

const G1: &str = "
00: 00 39 02
03–64: all 00";
const G2_MIC: &str = "
00: 00 37 05
03–64: all 00";
const G2_LIMITER: &str = "
00: 00 3A 01
03–64: all 00";
const G3: &str = "
00: 00 A3 0F
03–64: all 00";
const G4: &str = "
00: 00 B3 01
03–64: all 00";
const G5: &str = "
00: 00 20
02–64: all 00";
/// G6's reply, written out from its list of bytes.
const G6_REPLY: &str = "
00: B0 03 64 03 63 64 00 00 01 00
10–63: all 00";
const G7: &str = "
00: 00 AE 04
03–64: all 00";
const G8: &str = "
00: 00 39 05
03–64: all 00";
const G9: &str = "
00: 00 33 18 18 18 18 18 18 18 18
10: 18 18 00
13–64: all 00";
const G10: &str = "
00: 06 39 01
03–63: all 00";
const G11_MODE: &str = "
00: 06 BD 01
03–63: all 00";
const G11_STRENGTH: &str = "
00: 06 B9 05
03–63: all 00";
const G12_PRESET: &str = "
00: 06 2E 04
03–63: all 00";
const G12_BANDS: &str = "
00: 06 33 18 14 14 14 14 14 14 14
10: 14 14
12–63: all 00";
const G14_ICON: &str = "
00: 06 8D 01
03–63: all 00";
const G14_CHATMIX: &str = "
00: 06 49 01
03–63: all 00";
const G15: &str = "
00: 01 38 01 04
04–63: all 00";
const G16_MODE: &str = "
00: 01 BD 02
03–63: all 00";
const G16_STRENGTH: &str = "
00: 01 B8 03
03–63: all 00";
/// G17's first reply, written out from its list of bytes.
const G17_REPLY: &str = "
00: 01 B0 00 00 01 00 4D 64 05 00 02 0A 00 00 08 08
16: 03
17–63: all 00";
/// G18's reply, written out from its list of bytes.
const G18_REPLY: &str = "
00: 01 B0 00 00 01 00 5F 5C 01 01 02 0A 05 00 08 08
16: 03
17–63: all 00";
const G19: &str = "
00: 00 04 00 02 58
05–64: all 00";
const G20: &str = "
00: 00 39 AA 05
04–30: all 00";
const G21: &str = "
00: 06 35 01 00 0A
05–30: all 00";
const G23: &str = "
00: 00 39 06
03–64: all 00";

/// Section 2's bootloader ids, family by family.
const BOOTLOADERS: &[u16] = &[
    0x12B4, 0x12B7, 0x12D1, 0x12D3, // Arctis 1 Wireless
    0x1261, 0x12AE, // Arctis 7
    0x12C3, 0x12C1, // Arctis 9: the dongle's, its headset's
    0x1291, // Arctis Pro Wireless
    0x1281, // GameDAC
    0x220F, 0x2213, 0x2217, 0x2237, // Arctis 7+ family
    0x12ED, // Nova 3
    0x226A, 0x226E, // Nova 3 Wireless
    0x12F3, 0x12F7, // Nova 4
    0x2233, 0x2254, 0x2265, // Nova 5
    0x2203, 0x2207, 0x223B, 0x227B, 0x2259, 0x220B, // Nova 7 first generation
    0x227F, 0x229F, 0x2299, // Nova 7 second generation
    0x12E1, 0x12E7, 0x225F, // Nova Pro Wireless
    0x12CC, 0x12FB, 0x12CF, // Nova Pro wired
    0x2245, 0x2271, // Nova Elite
    0x2291, // Nova Pro Omni
    0x230B, 0x2318, 0x230D, 0x231B, // GameBuds dongles and cases
];

/// Section 2's other ids that are never opened.
const OTHER_IDS: &[u16] = &[
    0x1294, 0x1282, 0x12C0, 0x12C1, 0x2247, 0x2292, 0x2293, 0x220C, 0x1410, 0x1122, 0x1161,
];

// ---------------------------------------------------------------------------
// Helpers.

fn out(dump: &str) -> (bool, Vec<u8>) {
    (false, golden(dump))
}

fn model(pid: u16) -> &'static Model {
    models::find(pid).expect("a product this driver opens")
}

/// The products with settings.
fn headsets() -> impl Iterator<Item = &'static Model> {
    MODELS.iter().filter(|m| m.audio.is_some())
}

/// A base station's or GameHub's status (section 4.2): connected (byte 14), on
/// battery (byte 15), the headset at `level` and the slot at 4; transparency 5,
/// not muted, transparency on, mute light 5, auto-off 5 minutes, ANC medium.
fn base_status(id: u8, level: u8) -> Vec<u8> {
    reply(
        &[id, 0xB0, 0, 0, 1, 0, level, 4, 5, 0, 1, 5, 2, 0, 8, 8, 2],
        64,
    )
}

/// Replies that say the headset is connected, in the order its open reads them.
fn connected(pid: u16) -> Vec<Vec<u8>> {
    match model(pid).line {
        Line::H1 => vec![reply(&[0x06, 0x12, 0x00, 0x40], 8)],
        Line::H2 => vec![reply(&[0x06, 0x14, 0x03], 8), reply(&[0x06, 0x18, 0x64], 8)],
        // Valid, linked, half full; not muted, gain 80, sidetone off, ChatMix 19
        // hex on both sides.
        Line::H3 => vec![vec![
            0xAA, 0x01, 0x00, 0x7F, 0x00, 0x00, 0x80, 0x00, 0x00, 0x19, 0x19, 0x00,
        ]],
        Line::H4 => vec![vec![0x04], vec![0x03]],
        Line::H5 { .. } | Line::H7 => vec![reply(&[0xB0, 0x03, 0x02, 0x03, 0x64, 0x64], 64)],
        Line::H6 => vec![reply(&[0xB0, 0x03, 0x00, 0x40, 0x00, 0x64, 0x64], 64)],
        Line::H8 => vec![base_status(0x06, 6)],
        Line::H9 => vec![golden(G17_REPLY)],
        // Both buds out and linked, 40 and 50 %; transparency medium, ANC medium,
        // transparency on, auto-off 30 minutes.
        Line::H10 => vec![reply(&[0xB0, 0, 0, 0x03, 0x03, 40, 50, 6, 2, 1, 0, 30], 64)],
        _ => Vec::new(),
    }
}

/// Opens `pid` with its headset connected, and forgets what the open sent.
fn here(rig: &Rig, pid: u16) -> SteelSeries<Bench> {
    for r in connected(pid) {
        rig.reply(&r);
    }
    let d = rig.open(pid).unwrap();
    assert_eq!(presence(&d), Presence::Here, "{pid:04x}");
    rig.clear();
    d
}

/// Opens `pid` with its headset connected and a push collection.
fn here_listening(rig: &Rig, pid: u16, listener: &MockIo) -> SteelSeries<Bench> {
    for r in connected(pid) {
        rig.reply(&r);
    }
    let d = rig.open_listening(pid, listener).unwrap();
    assert_eq!(presence(&d), Presence::Here, "{pid:04x}");
    rig.clear();
    d
}

fn presence(d: &SteelSeries<Bench>) -> Presence {
    d.headset.as_ref().expect("a headset").presence
}

/// An option's value.
fn value(d: &SteelSeries<Bench>, key: &str) -> Value {
    d.options()
        .into_iter()
        .find(|o| o.key == key)
        .unwrap_or_else(|| panic!("no option {key}"))
        .value
}

fn set(d: &mut SteelSeries<Bench>, key: &str, value: Value) {
    d.set_option(key, &value)
        .unwrap_or_else(|e| panic!("{key} = {value}: {e}"));
}

/// The readings, by the last part of their ids.
fn readings(d: &mut SteelSeries<Bench>) -> Vec<(String, f64)> {
    d.sensor_readings()
        .into_iter()
        .map(|r| {
            (
                r.id.rsplit('/').next().unwrap_or_default().to_string(),
                r.value,
            )
        })
        .collect()
}

fn named(v: &[(&str, f64)]) -> Vec<(String, f64)> {
    v.iter().map(|&(k, x)| (k.to_string(), x)).collect()
}

/// Refused for every headset (with settings or not), at its own length and at
/// the families' lengths, as an output and as a feature report.
fn refused_everywhere(messages: &[&[u8]]) {
    for m in MODELS.iter().filter(|m| m.line.kind() == LineKind::Headset) {
        for p in possible(m) {
            for bytes in messages {
                for len in [bytes.len(), 31, 64, 65] {
                    for kind in [Rk::Output, Rk::Feature] {
                        let r = Report {
                            kind,
                            bytes: reply(bytes, len),
                        };
                        assert!(
                            protocol::allowed(&r, p).is_err(),
                            "{r} passed for the {} ({:04x})",
                            m.name,
                            m.pid
                        );
                    }
                }
            }
        }
    }
}

/// Every value an option can take.
fn values_of(o: &DeviceOption) -> Vec<Value> {
    match &o.kind {
        OptionKind::Number { min, max, step, .. } => {
            let n = ((max - min) / step).round() as i64;
            (0..=n).map(|i| json!(min + i as f64 * step)).collect()
        }
        OptionKind::Bool => vec![json!(false), json!(true)],
        OptionKind::Choice { options } => options.iter().map(|s| json!(s)).collect(),
        OptionKind::Color => Vec::new(),
    }
}

// ---------------------------------------------------------------------------
// Golden packets (section 13).

#[test]
fn golden_dumps_have_their_stated_lengths() {
    for (dump, len) in [
        (G1, 65),
        (G2_MIC, 65),
        (G2_LIMITER, 65),
        (G3, 65),
        (G4, 65),
        (G5, 65),
        (G6_REPLY, 64),
        (G7, 65),
        (G8, 65),
        (G9, 65),
        (G10, 64),
        (G11_MODE, 64),
        (G11_STRENGTH, 64),
        (G12_PRESET, 64),
        (G12_BANDS, 64),
        (G14_ICON, 64),
        (G14_CHATMIX, 64),
        (G15, 64),
        (G16_MODE, 64),
        (G16_STRENGTH, 64),
        (G17_REPLY, 64),
        (G18_REPLY, 64),
        (G19, 65),
        (G20, 31),
        (G21, 31),
        (G23, 65),
    ] {
        assert_eq!(golden(dump).len(), len, "{dump}");
    }
}

#[test]
fn g1_nova_7_sidetone_medium() {
    for pid in [0x2202, 0x2258, 0x22A1, 0x227E] {
        let rig = new_rig();
        let mut d = here(&rig, pid);
        set(&mut d, SIDETONE, json!("Medium"));
        assert_eq!(rig.sent(), vec![out(G1)], "{pid:04x}");
    }
}

#[test]
fn g2_nova_7_microphone_level_then_volume_limiter() {
    for pid in [0x2202, 0x220A, 0x22A1, 0x2298] {
        let rig = new_rig();
        let mut d = here(&rig, pid);
        set(&mut d, MICROPHONE, json!(5));
        set(&mut d, LIMITER, json!(true));
        assert_eq!(rig.sent(), vec![out(G2_MIC), out(G2_LIMITER)], "{pid:04x}");
    }
}

#[test]
fn g3_nova_7_auto_off_15_minutes() {
    let rig = new_rig();
    let mut d = here(&rig, 0x22A1);
    set(&mut d, AUTO_OFF, json!(15));
    assert_eq!(rig.sent(), vec![out(G3)]);
}

#[test]
fn g4_bluetooth_options_are_neither_offered_nor_sent() {
    for m in headsets() {
        let rig = new_rig();
        let d = here(&rig, m.pid);
        for o in d.options() {
            assert!(
                !o.key.contains("bluetooth") && !o.label.contains("Bluetooth"),
                "{} on the {}",
                o.key,
                m.name
            );
        }
    }
    refused_everywhere(&[
        golden(G4).as_slice(),
        &[0x00, 0xB3, 0x02],
        &[0x00, 0xB2, 0x01],
    ]);
}

#[test]
fn g5_g6_nova_7_gen_2_reads_its_status_and_settings() {
    let rig = new_rig();
    rig.reply(&golden(G6_REPLY));
    // G5's example reply: microphone 7, sidetone medium, limiter on.
    rig.reply(&reply(&[0x20, 0x07, 0x02, 0x01], 64));
    // The user settings: auto-off 15 minutes, mute light 2.
    rig.reply(&reply(&[0xA0, 0x0F, 0x02], 64));
    let mut d = rig.open(0x22A1).unwrap();
    assert_eq!(
        rig.sent(),
        vec![
            out_bytes(&[0x00, 0xB0], 64),
            out(G5),
            out_bytes(&[0x00, 0xA0], 65)
        ]
    );
    // G6: connected, 100 % on battery, ChatMix game 99 and chat 100, not muted.
    assert_eq!(d.battery(), level(100, false));
    assert_eq!(
        readings(&mut d),
        named(&[
            ("chatmix_game", 99.0),
            ("chatmix_chat", 100.0),
            ("mic_muted", 0.0)
        ])
    );
    for (key, v) in [
        (MICROPHONE, json!(7.0)),
        (SIDETONE, json!("Medium")),
        (LIMITER, json!(true)),
        (AUTO_OFF, json!(15.0)),
        (MUTE_LIGHT, json!(2.0)),
    ] {
        assert_eq!(value(&d, key), v, "{key}");
    }
    // Read, not chosen: nothing goes out.
    rig.clear();
    rig.advance(Duration::from_secs(1));
    d.keepalive().unwrap();
    assert!(rig.sent().is_empty());
}

#[test]
fn g7_nova_5_mute_light_at_user_level_2() {
    for pid in [0x2232, 0x2253, 0x2264, 0x2255] {
        let rig = new_rig();
        let mut d = here(&rig, pid);
        set(&mut d, MUTE_LIGHT, json!(2));
        assert_eq!(rig.sent(), vec![out(G7)], "{pid:04x}");
    }
}

#[test]
fn g8_nova_3_wireless_sidetone_5() {
    for pid in [0x2269, 0x226D] {
        let rig = new_rig();
        let mut d = here(&rig, pid);
        set(&mut d, SIDETONE, json!(5));
        assert_eq!(rig.sent(), vec![out(G8)], "{pid:04x}");
    }
}

#[test]
fn g9_arctis_7_plus_flat_then_3_db_more_on_band_1() {
    for pid in [0x220E, 0x2212, 0x2216, 0x2236] {
        let rig = new_rig();
        let mut d = here(&rig, pid);
        set(&mut d, EQ_PRESET, json!("Flat"));
        assert_eq!(rig.sent(), vec![out(G9)], "{pid:04x}");
        rig.clear();
        // The equaliser again: after 100 ms (section 7). A band is kept while
        // Flat sounds: it doesn't choose Custom for the user.
        rig.advance(SLIDER_GAP);
        set(&mut d, BANDS[0], json!(3));
        assert!(rig.sent().is_empty(), "{pid:04x}");
        assert_eq!(value(&d, EQ_PRESET), json!("Flat"));
        // With Custom, the user's bands are the curve.
        set(&mut d, EQ_PRESET, json!("Custom"));
        let mut g9 = golden(G9);
        g9[2] = 0x1E;
        assert_eq!(rig.sent(), vec![(false, g9)], "{pid:04x}");
    }
    // Custom before any band: nothing to send yet.
    let rig = new_rig();
    let mut d = here(&rig, 0x220E);
    set(&mut d, EQ_PRESET, json!("Custom"));
    assert!(rig.sent().is_empty());
    rig.advance(SLIDER_GAP);
    set(&mut d, BANDS[9], json!(-12));
    let mut curve = golden(G9);
    curve[11] = 0x00;
    assert_eq!(rig.sent(), vec![(false, curve)]);
}

#[test]
fn a_curve_preset_goes_out_as_its_band_bytes() {
    // Section 4.4's curves, Arctis 7+ and Nova 3.
    for (pid, preset, bands) in [
        (
            0x220E,
            "Bass boost",
            &[0x1F, 0x20, 0x1A, 0x15, 0x15, 0x16, 0x16, 0x16, 0x16, 0x23][..],
        ),
        (
            0x220E,
            "Smiley",
            &[0x1E, 0x1B, 0x15, 0x10, 0x10, 0x13, 0x1B, 0x1E, 0x20, 0x1F],
        ),
        (
            0x220E,
            "Focus",
            &[0x0E, 0x16, 0x11, 0x13, 0x20, 0x24, 0x1F, 0x11, 0x18, 0x11],
        ),
        (0x12EC, "Flat", &[0x14; 6]),
        (0x12EC, "Bass boost", &[0x1C, 0x19, 0x11, 0x14, 0x14, 0x14]),
        (0x12EC, "Smiley", &[0x1A, 0x17, 0x0F, 0x12, 0x17, 0x1A]),
        (0x12EC, "Focus", &[0x0C, 0x0D, 0x11, 0x18, 0x1C, 0x14]),
    ] {
        let rig = new_rig();
        let mut d = here(&rig, pid);
        set(&mut d, EQ_PRESET, json!(preset));
        let (id, len) = if pid == 0x12EC {
            (0x06, 64)
        } else {
            (0x00, 65)
        };
        let mut head = vec![id, 0x33];
        head.extend_from_slice(bands);
        assert_eq!(
            rig.sent(),
            vec![out_bytes(&head, len)],
            "{pid:04x} {preset}"
        );
    }
}

#[test]
fn a_preset_and_its_bands_restore_alike_in_either_order() {
    // The service sets the stored options one by one at open: a band never
    // picks a preset, so the user's last preset is what sounds either way.
    let focus_7_plus = [
        0x00, 0x33, 0x0E, 0x16, 0x11, 0x13, 0x20, 0x24, 0x1F, 0x11, 0x18, 0x11,
    ];
    let focus_nova_3 = [0x06, 0x33, 0x0C, 0x0D, 0x11, 0x18, 0x1C, 0x14];
    let mut custom_slot = vec![0x06, 0x33, 0x1A];
    custom_slot.extend_from_slice(&[0x14; 9]);
    for (pid, expected) in [
        (0x220E, vec![out_bytes(&focus_7_plus, 65)]),
        (0x12EC, vec![out_bytes(&focus_nova_3, 64)]),
        (
            0x12E0,
            vec![
                out_bytes(&[0x06, 0x2E, 0x02], 64),
                out_bytes(&custom_slot, 64),
            ],
        ),
    ] {
        for preset_first in [true, false] {
            let rig = new_rig();
            let mut d = here(&rig, pid);
            let mut stored = vec![(EQ_PRESET, json!("Focus")), (BANDS[0], json!(3))];
            if !preset_first {
                stored.reverse();
            }
            for (key, v) in stored {
                set(&mut d, key, v);
            }
            assert_eq!(value(&d, EQ_PRESET), json!("Focus"), "{pid:04x}");
            // What goes out again once the headset is back.
            rig.clear();
            d.headset.as_mut().unwrap().arrived();
            rig.advance(RESEND_EVERY);
            d.keepalive().unwrap();
            assert_eq!(rig.sent(), expected, "{pid:04x} {preset_first}");
        }
    }
}

#[test]
fn g10_nova_pro_wireless_sidetone_low() {
    for pid in [0x12E0, 0x12E5, 0x225D] {
        let rig = new_rig();
        let mut d = here(&rig, pid);
        set(&mut d, SIDETONE, json!("Low"));
        assert_eq!(rig.sent(), vec![out(G10)], "{pid:04x}");
    }
}

#[test]
fn g11_nova_pro_wireless_transparency_at_strength_5() {
    let rig = new_rig();
    let mut d = here(&rig, 0x12E0);
    set(&mut d, NOISE, json!("Transparency"));
    set(&mut d, TRANSPARENCY, json!(5));
    assert_eq!(rig.sent(), vec![out(G11_MODE), out(G11_STRENGTH)]);
}

#[test]
fn g12_nova_pro_custom_equaliser_2_db_at_32_hz() {
    for pid in [0x12E0, 0x12CB] {
        let rig = new_rig();
        let mut d = here(&rig, pid);
        set(&mut d, EQ_PRESET, json!("Custom"));
        set(&mut d, BANDS[0], json!(2));
        assert_eq!(
            rig.sent(),
            vec![out(G12_PRESET), out(G12_BANDS)],
            "{pid:04x}"
        );
        // Both again after a reconnect, in that order (section 7).
        rig.clear();
        d.headset.as_mut().unwrap().arrived();
        rig.advance(RESEND_EVERY);
        d.keepalive().unwrap();
        assert_eq!(
            rig.sent(),
            vec![out(G12_PRESET), out(G12_BANDS)],
            "{pid:04x}"
        );
    }
}

#[test]
fn the_bands_left_alone_go_out_as_the_base_reported_them() {
    let rig = new_rig();
    rig.reply(&base_status(0x06, 6));
    // 06 20: preset 2 (focus), the ten bands, microphone 8, sidetone medium,
    // line output, ChatMix 100 and 80.
    rig.reply(&reply(
        &[
            0x06, 0x20, 0, 0, 0, 0, 2, 0x10, 0x12, 0x14, 0x16, 0x18, 0x1A, 0x1C, 0x1E, 0x20, 0x22,
            8, 2, 1, 100, 80,
        ],
        64,
    ));
    let mut d = rig.open(0x12E0).unwrap();
    for (key, v) in [
        (EQ_PRESET, json!("Focus")),
        (BANDS[0], json!(-2.0)),
        (BANDS[9], json!(7.0)),
        (MICROPHONE, json!(8.0)),
        (SIDETONE, json!("Medium")),
    ] {
        assert_eq!(value(&d, key), v, "{key}");
    }
    assert_eq!(
        readings(&mut d),
        named(&[
            ("chatmix_game", 100.0),
            ("chatmix_chat", 80.0),
            ("mic_muted", 0.0),
            ("spare_battery", 50.0)
        ])
    );
    rig.clear();
    // The band fills the custom slot; the base keeps playing Focus, which the
    // user didn't change (section 4.4).
    set(&mut d, BANDS[0], json!(2));
    assert_eq!(
        rig.sent(),
        vec![out_bytes(
            &[
                0x06, 0x33, 0x18, 0x12, 0x14, 0x16, 0x18, 0x1A, 0x1C, 0x1E, 0x20, 0x22
            ],
            64
        )]
    );
    assert_eq!(value(&d, EQ_PRESET), json!("Focus"));
}

#[test]
fn g13_nova_pro_wireless_pushed_battery_reports() {
    let rig = new_rig();
    let mut d = here(&rig, 0x12E0);
    assert_eq!(d.battery(), level(75, false));
    set(&mut d, SIDETONE, json!("Low"));
    rig.clear();
    // Headset off (level 0), slot battery 7 of 8. On Linux the base pushes on
    // the request handle.
    rig.reply(&[0x07, 0xB7, 0x00, 0x07, 0x01]);
    d.keepalive().unwrap();
    assert_eq!(d.battery(), None);
    assert_eq!(presence(&d), Presence::Away);
    assert_eq!(readings(&mut d), named(&[("spare_battery", 87.0)]));
    // A change waits for the headset; the base's own copy is still shown.
    let e = d.set_option(SIDETONE, &json!("High")).unwrap_err();
    assert!(e.to_string().contains(AWAY), "{e}");
    assert_eq!(value(&d, SIDETONE), json!("High"));
    assert_eq!(value(&d, MUTE_LIGHT), json!(5.0));
    // Back on, full.
    rig.reply(&[0x07, 0xB7, 0x08, 0x07, 0x08]);
    d.keepalive().unwrap();
    assert_eq!(d.battery(), level(100, false));
    assert!(matches!(presence(&d), Presence::Coming { .. }));
    // On the charging cable.
    rig.reply(&[0x07, 0xB7, 0x08, 0x07, 0x02]);
    d.keepalive().unwrap();
    assert_eq!(d.battery(), level(100, true));
    assert!(rig.sent().is_empty());
    // 1.5 s after the link came back: the status, the settings, the user's value.
    rig.advance(LINK_SETTLE);
    rig.answer(&base_status(0x06, 8));
    d.keepalive().unwrap();
    assert_eq!(
        rig.sent(),
        vec![
            out_bytes(&[0x06, 0xB0], 31),
            out_bytes(&[0x06, 0x20], 64),
            out_bytes(&[0x06, 0x39, 0x03], 64)
        ]
    );
    assert_eq!(presence(&d), Presence::Here);
}

#[test]
fn g14_software_chatmix_is_never_turned_on_but_its_dial_is_read() {
    let rig = new_rig();
    let mut d = here(&rig, 0x12E0);
    for o in d.options() {
        assert!(
            !o.key.contains("chatmix") && !o.label.contains("ChatMix"),
            "{}",
            o.key
        );
    }
    // A dial report, while something else has software ChatMix on.
    rig.reply(&[0x07, 0x45, 0x64, 0x32]);
    d.keepalive().unwrap();
    assert_eq!(
        readings(&mut d),
        named(&[
            ("chatmix_game", 100.0),
            ("chatmix_chat", 50.0),
            ("mic_muted", 0.0),
            ("spare_battery", 50.0)
        ])
    );
    d.start().unwrap();
    d.stop().unwrap();
    assert!(rig.sent().is_empty(), "nothing on, nothing off");
    refused_everywhere(&[
        golden(G14_ICON).as_slice(),
        golden(G14_CHATMIX).as_slice(),
        &[0x06, 0x49, 0x00],
        &[0x06, 0x8D, 0x00],
        &[0x01, 0x8D, 0x01],
        &[0x01, 0x49, 0x01],
        &[0x00, 0x49, 0x01],
        &[0x06, 0x80],
        &[0x01, 0x80],
    ]);
}

#[test]
fn g15_omni_boom_sidetone_on_at_level_4_then_off() {
    let rig = new_rig();
    let mut d = here(&rig, 0x2290);
    set(&mut d, SIDETONE, json!(4));
    assert_eq!(rig.sent(), vec![out(G15)]);
    rig.clear();
    rig.advance(SLIDER_GAP);
    // Off with the level at 1: the firmware misbehaves on level 0.
    set(&mut d, SIDETONE, json!(0));
    assert_eq!(rig.sent(), vec![out_bytes(&[0x01, 0x38, 0x00, 0x01], 64)]);
    // The on-ear microphone's sidetone: the Elite's only.
    assert!(d.set_option(SIDETONE_ON_EAR, &json!(4)).is_err());
    let rig = new_rig();
    let mut d = here(&rig, 0x2244);
    set(&mut d, SIDETONE_ON_EAR, json!(4));
    assert_eq!(rig.sent(), vec![out_bytes(&[0x01, 0x39, 0x01, 0x04], 64)]);
}

#[test]
fn g16_gamehubs_anc_at_high_strength() {
    for pid in [0x2290, 0x2244, 0x2270, 0x2272, 0x2246] {
        let rig = new_rig();
        let mut d = here(&rig, pid);
        set(&mut d, NOISE, json!("Noise cancelling"));
        set(&mut d, ANC, json!("High"));
        assert_eq!(
            rig.sent(),
            vec![out(G16_MODE), out(G16_STRENGTH)],
            "{pid:04x}"
        );
    }
}

#[test]
fn g17_omni_status_captured() {
    let rig = new_rig();
    rig.reply(&golden(G17_REPLY));
    let mut d = rig.open(0x2290).unwrap();
    // Requested as steelseries.md's G35.
    assert_eq!(rig.sent(), vec![out_bytes(&[0x01, 0xB0], 64)]);
    assert_eq!(presence(&d), Presence::Here);
    assert_eq!(d.battery(), level(77, false));
    assert_eq!(
        readings(&mut d),
        named(&[("mic_muted", 0.0), ("spare_battery", 100.0)])
    );
    for (key, v) in [
        (TRANSPARENCY, json!(5.0)),
        (NOISE, json!("Noise cancelling")),
        (MUTE_LIGHT, json!(10.0)),
        (AUTO_OFF, json!("Never")),
        (ANC, json!("High")),
    ] {
        assert_eq!(value(&d, key), v, "{key}");
    }
    // The second Omni's differing bytes.
    let mut r = golden(G17_REPLY);
    for (at, b) in [
        (4, 0x04),
        (5, 0x01),
        (6, 0x30),
        (7, 0x3C),
        (8, 0x08),
        (9, 0x01),
        (10, 0x00),
        (12, 0x05),
    ] {
        r[at] = b;
    }
    let rig = new_rig();
    rig.reply(&r);
    let mut d = rig.open(0x2290).unwrap();
    assert_eq!(d.battery(), level(48, false));
    assert_eq!(
        readings(&mut d),
        named(&[("mic_muted", 1.0), ("spare_battery", 60.0)])
    );
    for (key, v) in [
        (TRANSPARENCY, json!(8.0)),
        (NOISE, json!("Off")),
        (AUTO_OFF, json!("30 minutes")),
    ] {
        assert_eq!(value(&d, key), v, "{key}");
    }
}

#[test]
fn g18_elite_status_captured() {
    let rig = new_rig();
    rig.reply(&golden(G18_REPLY));
    let mut d = rig.open(0x2244).unwrap();
    assert_eq!(d.battery(), level(95, false));
    assert_eq!(
        readings(&mut d),
        named(&[("mic_muted", 1.0), ("spare_battery", 92.0)])
    );
    for (key, v) in [
        (TRANSPARENCY, json!(1.0)),
        (NOISE, json!("Noise cancelling")),
        (MUTE_LIGHT, json!(10.0)),
        (AUTO_OFF, json!("30 minutes")),
        (ANC, json!("High")),
    ] {
        assert_eq!(value(&d, key), v, "{key}");
    }
    // Neither sidetone nor the microphone level is read on the hubs (question 8).
    assert_eq!(value(&d, SIDETONE), json!(0.0));
    assert_eq!(value(&d, MICROPHONE), json!(10.0));
}

#[test]
fn g19_arctis_9_auto_off_10_minutes() {
    let rig = new_rig();
    let mut d = here(&rig, 0x12C2);
    set(&mut d, AUTO_OFF, json!(10));
    assert_eq!(rig.sent(), vec![out(G19)]);
}

#[test]
fn g20_arctis_pro_wireless_sidetone_5() {
    let rig = new_rig();
    let mut d = here(&rig, 0x1290);
    set(&mut d, SIDETONE, json!(5));
    assert_eq!(rig.sent(), vec![out(G20)]);
}

#[test]
fn g21_arctis_1_wireless_sidetone_on_at_0a() {
    for pid in [
        0x12B3, 0x12B6, 0x12D0, 0x12D2, 0x12D7, 0x12D5, 0x1260, 0x12AD,
    ] {
        let rig = new_rig();
        let mut d = here(&rig, pid);
        set(&mut d, SIDETONE, json!(10));
        assert_eq!(rig.sent(), vec![out(G21)], "{pid:04x}");
        rig.clear();
        rig.advance(SLIDER_GAP);
        set(&mut d, SIDETONE, json!(0));
        assert_eq!(rig.sent(), vec![out_bytes(&[0x06, 0x35, 0x00], 31)]);
    }
}

#[test]
fn g22_arctis_7_chatmix_read() {
    let rig = new_rig();
    rig.reply(&[0x06, 0x14, 0x03, 0, 0, 0, 0, 0]);
    rig.reply(&[0x06, 0x18, 0x64, 0, 0, 0, 0, 0]);
    rig.reply(&[0x06, 0x24, 0xFF, 0xE0, 0, 0, 0, 0]);
    rig.reply(&[0x06, 0x30, 0x00, 0x00, 0, 0, 0, 0]);
    let mut d = rig.open(0x1260).unwrap();
    assert_eq!(rig.sent()[2], out_bytes(&[0x06, 0x24], 31));
    // Game 100 %, chat (E0 − BF) × 100 / 40 hex: 51 %.
    assert_eq!(
        readings(&mut d),
        named(&[
            ("chatmix_game", 100.0),
            ("chatmix_chat", 51.0),
            ("mic_muted", 0.0)
        ])
    );
    // 00 counts as 100 %, BF as 0.
    assert_eq!(arctis_7_chatmix(&[0x06, 0x24, 0x00, 0xBF]), Some((100, 0)));
    assert_eq!(arctis_7_chatmix(&[0x06, 0x30, 0xFF, 0xFF]), None);
}

#[test]
fn g23_gamebuds_sidetone_at_user_level_2() {
    for pid in [0x230A, 0x2317] {
        let rig = new_rig();
        let mut d = here(&rig, pid);
        set(&mut d, SIDETONE, json!("Medium"));
        assert_eq!(rig.sent(), vec![out(G23)], "{pid:04x}");
    }
}

#[test]
fn g24_forbidden() {
    refused_everywhere(&[
        &[0x06, 0x09],
        &[0x00, 0x09],
        &[0x01, 0x09],
        &[0x00, 0x90, 0x00],
        &[0x00, 0x90, 0xAA],
        &[0x00, 0x09, 0xAA],
        &[0x00, 0x35, 0x01],
        &[0x00, 0xFD],
        &[0x01, 0xFD],
        &[0x06, 0x01],
        &[0x00, 0x03, 0x01],
        &[0x00, 0x2A],
        &[0x06, 0xC3, 0x01],
        &[0x01, 0x1B],
    ]);
}

// ---------------------------------------------------------------------------
// Section 11, row by row.

#[test]
fn section_11_saves() {
    refused_everywhere(&[&[0x06, 0x09], &[0x00, 0x09], &[0x01, 0x09]]);
}

#[test]
fn section_11_saves_in_other_forms() {
    // The Arctis 9's and the Arctis Pro Wireless's, and command 05 of the older
    // base model the latter's file builds on.
    refused_everywhere(&[
        &[0x00, 0x09, 0x00],
        &[0x00, 0x90, 0x00],
        &[0x00, 0x09, 0xAA],
        &[0x00, 0x90, 0xAA],
        &[0x00, 0x05, 0xAA],
        &[0x00, 0x05, 0xAA, 0x01],
    ]);
}

#[test]
fn section_11_the_nova_5_two_message_save() {
    refused_everywhere(&[&[0x00, 0x09], &[0x00, 0x35, 0x01]]);
}

#[test]
fn section_11_a_report_06_save_to_a_nova_7() {
    refused_everywhere(&[&[0x06, 0x09], &[0x06, 0x09, 0x00]]);
    // Nor what it followed: the Bluetooth power-on isn't offered.
    refused_everywhere(&[&[0x00, 0xB2, 0x00], &[0x00, 0xB2, 0x01]]);
}

#[test]
fn section_11_the_gamedac_save() {
    refused_everywhere(&[&[0x00, 0x09, 0x00, 0xAC], &[0x00, 0x09, 0xAC]]);
}

#[test]
fn section_11_factory_resets() {
    refused_everywhere(&[
        &[0x00, 0xFD],
        &[0x01, 0xFD],
        &[0x06, 0xFD],
        &[0x00, 0xFD, 0x01],
    ]);
}

#[test]
fn section_11_restarts() {
    refused_everywhere(&[&[0x06, 0x01], &[0x00, 0x01, 0x00, 0x00], &[0x00, 0x01]]);
}

#[test]
fn section_11_pairing() {
    refused_everywhere(&[
        &[0x00, 0x03, 0x00],
        &[0x00, 0x03, 0x01],
        &[0x00, 0x03, 0x02],
        &[0x00, 0x2A],
        &[0x00, 0x2A, 0x00, 0x01],
    ]);
    // The Arctis 9 headset side, which carries pairing, is never opened.
    assert!(never_open(VID, 0x12C0).is_some());
    assert!(models::find(0x12C0).is_none());
}

#[test]
fn section_11_radio_and_link_modes() {
    refused_everywhere(&[
        &[0x00, 0x35, 0x00],
        &[0x00, 0x35, 0x01],
        &[0x00, 0xAA, 0x00],
        &[0x00, 0xAA, 0x01],
        &[0x06, 0xC3, 0x00],
        &[0x06, 0xC3, 0x01],
    ]);
}

#[test]
fn section_11_gamedac_host_mode() {
    refused_everywhere(&[&[0x00, 0x23, 0x00], &[0x00, 0x23, 0x01]]);
    // The first GameDAC isn't opened at all: steelseries-headsets.md (section 2)
    // reads 1280 as the GameDAC, so it is among the ids left out.
    assert!(models::find(0x1280).is_none());
}

#[test]
fn section_11_firmware() {
    refused_everywhere(&[&[0x06, 0x10], &[0x00, 0x10], &[0x01, 0x10]]);
    // A device in its bootloader is never opened.
    for &pid in BOOTLOADERS {
        assert!(never_open(VID, pid).is_some(), "{pid:04x}");
    }
}

#[test]
fn section_11_named_equaliser_slots() {
    refused_everywhere(&[
        &[0x01, 0x1B],
        &[0x01, 0x1D],
        &[0x01, 0x1F],
        &[0x01, 0x1B, 0x00, b'F', b'P', b'S'],
    ]);
    // The slots' 1036-byte feature reports.
    for command in [0x1B, 0x1D, 0x1F] {
        refused_everywhere(&[&reply(&[0x01, command, 0x00, b'F'], 1036)]);
    }
}

#[test]
fn section_11_parametric_equaliser() {
    // Name messages.
    refused_everywhere(&[
        &[0x00, 0xA5, 0x00, 0x01, b'M', b'y'],
        &[0x00, 0xA7, 0x00, 0x01, b'M', b'y'],
        &[0x00, 0x19, 0x00, 0x01, b'M', b'y'],
    ]);
    // Band messages: ten bands of 6 bytes (HC's graphic curve on the Nova 5: 32 Hz
    // to 16 kHz low byte first, peaking, 0 dB, Q 1.414), without and with a link
    // byte, for 2.4 GHz and Bluetooth.
    let mut bands = Vec::new();
    for hz in [32u16, 64, 125, 250, 500, 1000, 2000, 4000, 8000, 16000] {
        let [lo, hi] = hz.to_le_bytes();
        bands.extend([lo, hi, 0x01, 0x14, 0x86, 0x05]);
    }
    for head in [
        &[0x00, 0x33][..],
        &[0x00, 0x33, 0x00],
        &[0x00, 0x33, 0x01],
        &[0x00, 0x34, 0x00],
        &[0x00, 0x36],
    ] {
        let mut m = head.to_vec();
        m.extend(&bands);
        refused_everywhere(&[&m]);
    }
    // The second-generation Nova 7's apply (LAM's `00 27`) is no setting there.
    for pid in [0x22A1, 0x2298, 0x2202, 0x220A] {
        for v in [0x00, 0x01] {
            let r = Report {
                kind: Rk::Output,
                bytes: reply(&[0x00, 0x27, v], 65),
            };
            assert!(protocol::allowed(&r, Permits::of_model(model(pid))).is_err());
        }
    }
}

#[test]
fn section_11_codec_set_up_and_coefficients() {
    // The codec's start-up message has no bytes in the description: the
    // allow-list refuses it like anything else section 6 doesn't list.
    refused_everywhere(&[&[0x06, 0x28], &[0x06, 0x28, 0x01, 0x02, 0x03]]);
}

#[test]
fn section_11_codec_register_writes_and_their_commit() {
    refused_everywhere(&[
        &[0x04, 0x40, 0x03, 0x12, 0x34, 0x56],
        &[0x04, 0x40, 0x01, 0x11, 0x54, 0x9B],
    ]);
}

#[test]
fn section_11_equaliser_slot_and_preset_reads() {
    refused_everywhere(&[
        &[0x00, 0xA6],
        &[0x00, 0x32, 0x00],
        &[0x00, 0x32, 0x01],
        &[0x00, 0x32, 0x02],
        &[0x01, 0x18],
        &[0x01, 0x1A],
        &[0x01, 0x1C],
        &[0x01, 0x1E],
    ]);
}

#[test]
fn section_11_screens() {
    refused_everywhere(&[
        &[0x00, 0x85, 0xAA],
        &[0x00, 0x89, 0xAA],
        &[0x00, 0x60, 0xAA],
        &[0x00, 0x89],
        &[0x00, 0x60],
        &[0x00, 0x83],
        &[0x00, 0x85],
        &[0x00, 0x87],
        &[0x06, 0x83],
        &[0x06, 0x85],
        &[0x06, 0x89],
        &[0x06, 0x93],
        &[0x06, 0x95],
        &[0x01, 0x83],
        &[0x01, 0x85],
        &[0x01, 0x88],
        &[0x01, 0x89],
        &[0x01, 0x8A],
        &[0x01, 0x93],
        &[0x01, 0x95],
    ]);
}

#[test]
fn section_11_anything_section_6_leaves_out() {
    refused_everywhere(&[
        // Arctis 7: the mute light's mode, the base's LED.
        &[0x06, 0x45, 0x01],
        &[0x06, 0x55, 0x01, 0x00],
        // Arctis 9 and Arctis Pro Wireless: Bluetooth; the latter's equaliser.
        &[0x00, 0x2C, 0x00, 0x01],
        &[0x00, 0x2B, 0x00, 0x01],
        &[0x00, 0x62, 0xAA, 0x01],
        &[0x00, 0x63, 0xAA, 0x01],
        &[0x00, 0x83, 0xAA, 0x06, 6, 6, 6, 6, 6],
        &[0x00, 0x2E, 0xAA, 0x01],
        // Nova 7: Bluetooth.
        &[0x00, 0xB3, 0x01],
        // Nova Pro: Bluetooth, output gain, line output, stream mix, volume.
        &[0x06, 0xB2, 0x01],
        &[0x06, 0xB3, 0x01],
        &[0x06, 0x27, 0x02],
        &[0x06, 0x43, 0x01],
        &[0x06, 0x47, 100, 100, 100, 100],
        &[0x06, 0x25, 0x10],
        // GameHubs: Bluetooth, noise reduction, line output, stream mix.
        &[0x01, 0xB2, 0x01],
        &[0x01, 0xB3, 0x01],
        &[0x01, 0x3C, 0x01, 0x02],
        &[0x01, 0x43, 0x01],
        &[0x01, 0x47, 100, 100, 100, 100],
        // GameBuds: wear sensor, per-link volume.
        &[0x00, 0xC5, 0x01],
        &[0x00, 0x25, 0x10],
        &[0x00, 0x23, 0x10],
    ]);
    // Family by family: the Nova 3 Wireless's auto-off is "unknown" and so is
    // its equaliser; the GameBuds' auto-off is C1; the Nova 7's equaliser waits
    // for its formula (question 6).
    for (pid, bytes) in [
        (0x2269, &[0x00, 0xA3, 0x0F][..]),
        (0x2269, &[0x00, 0x33, 0x18, 0x18]),
        (0x230A, &[0x00, 0xA3, 0x0F]),
        (0x2202, &[0x00, 0x33, 0x14, 0x14]),
        (0x22A1, &[0x00, 0x33, 0x14, 0x14]),
        (0x2232, &[0x00, 0x33, 0x14, 0x14]),
    ] {
        let r = Report {
            kind: Rk::Output,
            bytes: reply(bytes, 65),
        };
        assert!(
            protocol::allowed(&r, Permits::of_model(model(pid))).is_err(),
            "{r} passed for {pid:04x}"
        );
    }
}

#[test]
fn values_outside_section_6_are_refused() {
    // (product, the last value in range, the first outside it)
    let cases: &[(u16, &[u8], &[u8])] = &[
        // Arctis 1 and 7: a sidetone level 01–12 (0 goes out as off), auto-off
        // 0–90, microphone 0–100.
        (
            0x12B3,
            &[0x06, 0x35, 0x01, 0x00, 0x12],
            &[0x06, 0x35, 0x01, 0x00, 0x13],
        ),
        (
            0x12B3,
            &[0x06, 0x35, 0x01, 0x00, 0x01],
            &[0x06, 0x35, 0x01, 0x00, 0x00],
        ),
        (0x12B3, &[0x06, 0x53, 90], &[0x06, 0x53, 91]),
        (0x12B3, &[0x06, 0x33, 0x00, 100], &[0x06, 0x33, 0x00, 101]),
        (0x1260, &[0x06, 0x51, 90], &[0x06, 0x51, 91]),
        // Arctis 7+: sidetone 0–3, microphone 1–7, auto-off 0–90, mute light
        // 0–3, bands 0–48.
        (0x220E, &[0x00, 0x39, 3], &[0x00, 0x39, 4]),
        (0x220E, &[0x00, 0x37, 1], &[0x00, 0x37, 0]),
        (0x220E, &[0x00, 0x37, 7], &[0x00, 0x37, 8]),
        (0x220E, &[0x00, 0xA3, 90], &[0x00, 0xA3, 91]),
        (0x220E, &[0x00, 0xAE, 3], &[0x00, 0xAE, 4]),
        (
            0x220E,
            &[0x00, 0x33, 48, 0, 0, 0, 0, 0, 0, 0, 0, 48],
            &[0x00, 0x33, 48, 0, 0, 0, 0, 0, 0, 0, 0, 49],
        ),
        // Arctis 9: sidetone C0–FD, auto-off in whole minutes up to 255, preset
        // 0–4.
        (0x12C2, &[0x00, 0x06, 0x00, 0xC0], &[0x00, 0x06, 0x00, 0xBF]),
        (0x12C2, &[0x00, 0x06, 0x00, 0xFD], &[0x00, 0x06, 0x00, 0xFE]),
        (
            0x12C2,
            &[0x00, 0x04, 0x00, 0x3B, 0xC4],
            &[0x00, 0x04, 0x00, 0x3B, 0xC5],
        ),
        (
            0x12C2,
            &[0x00, 0x04, 0x00, 0x3B, 0xC4],
            &[0x00, 0x04, 0x00, 0x3C, 0x00],
        ),
        (0x12C2, &[0x00, 0x0B, 0x00, 4], &[0x00, 0x0B, 0x00, 5]),
        // Arctis Pro Wireless: sidetone 0–9, auto-off 0–12, mute light 0–10,
        // limiter 0/1.
        (0x1290, &[0x00, 0x39, 0xAA, 9], &[0x00, 0x39, 0xAA, 10]),
        (0x1290, &[0x00, 0x3C, 0xAA, 12], &[0x00, 0x3C, 0xAA, 13]),
        (0x1290, &[0x00, 0x3E, 0xAA, 10], &[0x00, 0x3E, 0xAA, 11]),
        (0x1290, &[0x00, 0x27, 0xAA, 1], &[0x00, 0x27, 0xAA, 2]),
        // Nova 3: sidetone 0–3, microphone 1–10, mute light 0–3, bands 8–32.
        (0x12EC, &[0x06, 0x39, 3], &[0x06, 0x39, 4]),
        (0x12EC, &[0x06, 0x37, 1], &[0x06, 0x37, 0]),
        (0x12EC, &[0x06, 0x37, 10], &[0x06, 0x37, 11]),
        (0x12EC, &[0x06, 0xAE, 3], &[0x06, 0xAE, 4]),
        (
            0x12EC,
            &[0x06, 0x33, 8, 20, 20, 20, 20, 32],
            &[0x06, 0x33, 7, 20, 20, 20, 20, 32],
        ),
        (
            0x12EC,
            &[0x06, 0x33, 8, 20, 20, 20, 20, 32],
            &[0x06, 0x33, 8, 20, 20, 20, 20, 33],
        ),
        // Nova 3 Wireless: sidetone 0–10, microphone 0–15, limiter 0/1.
        (0x2269, &[0x00, 0x39, 10], &[0x00, 0x39, 11]),
        (0x2269, &[0x00, 0x37, 15], &[0x00, 0x37, 16]),
        (0x2269, &[0x00, 0x27, 1], &[0x00, 0x27, 2]),
        // Nova 4: sidetone 0–3, microphone 0–7, limiter 0/1, mute light 0–3
        // with its two fixed bytes, bands 0–48.
        (0x12F2, &[0x00, 0x39, 3], &[0x00, 0x39, 4]),
        (0x12F2, &[0x00, 0x37, 7], &[0x00, 0x37, 8]),
        (0x12F2, &[0x00, 0x3A, 1], &[0x00, 0x3A, 2]),
        (
            0x12F2,
            &[0x00, 0xAE, 3, 0x01, 0x14],
            &[0x00, 0xAE, 4, 0x01, 0x14],
        ),
        (0x12F2, &[0x00, 0xAE, 3, 0x01, 0x14], &[0x00, 0xAE, 3]),
        (
            0x12F2,
            &[0x00, 0xAE, 3, 0x01, 0x14],
            &[0x00, 0xAE, 3, 0x01, 0x15],
        ),
        (
            0x12F2,
            &[0x00, 0x33, 0, 48, 24, 24, 24, 24, 24, 24, 24, 24],
            &[0x00, 0x33, 0, 49, 24, 24, 24, 24, 24, 24, 24, 24],
        ),
        // Nova 5: sidetone 0–10, microphone 0–15, the mute light only as 00,
        // 01, 04, 0A.
        (0x2232, &[0x00, 0x39, 10], &[0x00, 0x39, 11]),
        (0x2232, &[0x00, 0x37, 15], &[0x00, 0x37, 16]),
        (0x2232, &[0x00, 0xAE, 0x0A], &[0x00, 0xAE, 0x02]),
        (0x2232, &[0x00, 0xAE, 0x04], &[0x00, 0xAE, 0x0B]),
        // Nova 7: sidetone 0–3, microphone 0–7, limiter 0/1, mute light 0–3.
        (0x2202, &[0x00, 0x39, 3], &[0x00, 0x39, 4]),
        (0x2202, &[0x00, 0x37, 7], &[0x00, 0x37, 8]),
        (0x2202, &[0x00, 0x3A, 1], &[0x00, 0x3A, 2]),
        (0x2202, &[0x00, 0xAE, 3], &[0x00, 0xAE, 4]),
        (0x22A1, &[0x00, 0x39, 3], &[0x00, 0x39, 4]),
        (0x22A1, &[0x00, 0x37, 7], &[0x00, 0x37, 8]),
        // Nova Pro Wireless: sidetone 0–3, microphone 1–10, mute light 1–10,
        // auto-off 0–6, preset 0–18, bands 0–40, noise mode 0–2, transparency
        // 1–10.
        (0x12E0, &[0x06, 0x39, 3], &[0x06, 0x39, 4]),
        (0x12E0, &[0x06, 0x37, 1], &[0x06, 0x37, 0]),
        (0x12E0, &[0x06, 0x37, 10], &[0x06, 0x37, 11]),
        (0x12E0, &[0x06, 0xBF, 1], &[0x06, 0xBF, 0]),
        (0x12E0, &[0x06, 0xBF, 10], &[0x06, 0xBF, 11]),
        (0x12E0, &[0x06, 0xC1, 6], &[0x06, 0xC1, 7]),
        (0x12E0, &[0x06, 0x2E, 18], &[0x06, 0x2E, 19]),
        (
            0x12E0,
            &[0x06, 0x33, 40, 0, 20, 20, 20, 20, 20, 20, 20, 20],
            &[0x06, 0x33, 41, 0, 20, 20, 20, 20, 20, 20, 20, 20],
        ),
        (0x12E0, &[0x06, 0xBD, 2], &[0x06, 0xBD, 3]),
        (0x12E0, &[0x06, 0xB9, 1], &[0x06, 0xB9, 0]),
        (0x12E0, &[0x06, 0xB9, 10], &[0x06, 0xB9, 11]),
        // GameHubs: sidetone on 0/1 with a level 1–10 (never 0), microphone and
        // mute light 1–10, auto-off 0–6, noise mode 0–2, ANC 1–3 (never the 0
        // the Omni reports with the headset off, section 3), transparency 1–10,
        // limiter 0/1.
        (0x2290, &[0x01, 0x38, 0x01, 10], &[0x01, 0x38, 0x01, 11]),
        (0x2290, &[0x01, 0x38, 0x00, 0x01], &[0x01, 0x38, 0x00, 0x00]),
        (0x2290, &[0x01, 0x38, 0x01, 0x01], &[0x01, 0x38, 0x02, 0x01]),
        (0x2244, &[0x01, 0x39, 0x00, 0x01], &[0x01, 0x39, 0x00, 0x00]),
        (0x2290, &[0x01, 0x37, 1], &[0x01, 0x37, 0]),
        (0x2290, &[0x01, 0xBF, 1], &[0x01, 0xBF, 0]),
        (0x2290, &[0x01, 0xC1, 6], &[0x01, 0xC1, 7]),
        (0x2290, &[0x01, 0xBD, 2], &[0x01, 0xBD, 3]),
        (0x2290, &[0x01, 0xB8, 1], &[0x01, 0xB8, 0]),
        (0x2290, &[0x01, 0xB8, 3], &[0x01, 0xB8, 4]),
        (0x2290, &[0x01, 0xB9, 1], &[0x01, 0xB9, 0]),
        (0x2290, &[0x01, 0xB9, 10], &[0x01, 0xB9, 11]),
        (0x2290, &[0x01, 0x27, 1], &[0x01, 0x27, 2]),
        // GameBuds: sidetone only as 00, 03, 06, 0A, transparency as 03, 06, 0A,
        // ANC 1–3, noise mode 0–2, microphone 1–10, limiter 0/1.
        (0x230A, &[0x00, 0x39, 0x0A], &[0x00, 0x39, 0x02]),
        (0x230A, &[0x00, 0xB9, 0x03], &[0x00, 0xB9, 0x01]),
        (0x230A, &[0x00, 0xB9, 0x0A], &[0x00, 0xB9, 0x05]),
        (0x230A, &[0x00, 0xB8, 3], &[0x00, 0xB8, 0]),
        (0x230A, &[0x00, 0xBD, 2], &[0x00, 0xBD, 3]),
        (0x230A, &[0x00, 0x37, 1], &[0x00, 0x37, 0]),
        (0x230A, &[0x00, 0x27, 1], &[0x00, 0x27, 2]),
    ];
    for &(pid, ok, bad) in cases {
        let m = model(pid);
        let len = request_len(m.audio.unwrap());
        let p = Permits::of_model(m);
        let r = |kind: Rk, b: &[u8]| Report {
            kind,
            bytes: reply(b, len),
        };
        let fits = |r: Report| protocol::allowed(&r, p).is_ok();
        assert!(
            fits(r(Rk::Output, ok)),
            "{} refused for {pid:04x}",
            r(Rk::Output, ok)
        );
        assert!(
            !fits(r(Rk::Output, bad)),
            "{} passed for {pid:04x}",
            r(Rk::Output, bad)
        );
        // Never as a feature report, never with one byte more.
        assert!(
            !fits(r(Rk::Feature, ok)),
            "{} passed for {pid:04x}",
            r(Rk::Feature, ok)
        );
        let mut more = ok.to_vec();
        more.push(0x01);
        assert!(
            !fits(r(Rk::Output, &more)),
            "{} passed for {pid:04x}",
            r(Rk::Output, &more)
        );
    }
}

#[test]
fn the_gate_names_what_it_lets_through() {
    let name = |pid: u16, bytes: &[u8]| {
        let m = model(pid);
        let r = Report {
            kind: Rk::Output,
            bytes: reply(bytes, request_len(m.audio.unwrap())),
        };
        protocol::allowed(&r, Permits::of_model(m))
    };
    assert_eq!(name(0x2202, &golden(G1)), Ok("sidetone"));
    assert_eq!(name(0x12E0, &golden(G12_PRESET)), Ok("equaliser preset"));
    assert_eq!(name(0x12E0, &golden(G12_BANDS)), Ok("custom equaliser"));
    assert_eq!(name(0x22A1, &golden(G5)), Ok("audio settings read"));
    assert_eq!(name(0x12C2, &golden(G19)), Ok("auto-off"));
    assert_eq!(name(0x2290, &golden(G15)), Ok("sidetone"));
    assert_eq!(name(0x1260, &[0x06, 0x24]), Ok("ChatMix read"));
}

// ---------------------------------------------------------------------------
// What the driver builds.

#[test]
fn every_value_of_every_option_passes_the_allow_list() {
    // The bench refuses anything the allow-list refuses, and so does the port:
    // a message the driver builds that the gate doesn't know would fail here.
    for m in headsets() {
        let rig = new_rig();
        let mut d = here(&rig, m.pid);
        let mut sent = 0;
        for o in d.options() {
            assert_eq!(o.group.as_deref(), Some(OPTION_GROUP_AUDIO), "{}", o.key);
            assert!(!o.on_device, "{}", o.key);
            for v in values_of(&o) {
                rig.advance(SLIDER_GAP);
                d.set_option(&o.key, &v)
                    .unwrap_or_else(|e| panic!("{} = {v} on the {}: {e}", o.key, m.name));
                sent += rig.sent().len();
                rig.clear();
            }
        }
        assert!(sent > 0, "nothing sent to the {}", m.name);
    }
}

/// A headset a device rule opened (its own ids aren't the entry's) gets none of
/// its settings: none offered, every set refused with nothing written, and the
/// gate lets only its reads through. Its open reads what its own model's does.
#[test]
fn a_headset_a_rule_opened_gets_no_settings() {
    for m in headsets() {
        let own = new_rig();
        for r in connected(m.pid) {
            own.reply(&r);
        }
        let (mine, _) = own.connect(m.pid, Lengths::default(), None).unwrap();
        let rig = new_rig();
        for r in connected(m.pid) {
            rig.reply(&r);
        }
        let (mut d, notes) = rig.connect_by_rule(m.pid, Lengths::default(), None).unwrap();
        assert_eq!(rig.sent(), own.sent(), "the {}'s open", m.name);
        assert!(!d.permits.settings && mine.permits.settings, "{}", m.name);
        assert!(d.options().is_empty(), "{}: {:?}", m.name, d.options());
        assert_eq!(notes, vec![format!("SteelSeries {}: {NOTE_RULE}", m.name)]);
        rig.clear();
        let offered = mine.options();
        assert!(!offered.is_empty(), "{}", m.name);
        for o in offered {
            for v in values_of(&o) {
                rig.advance(SLIDER_GAP);
                let e = d.set_option(&o.key, &v).unwrap_err().to_string();
                assert!(e.contains(RULE_NO_SETTINGS), "{} = {v} on the {}: {e}", o.key, m.name);
            }
        }
        assert!(rig.sent().is_empty(), "{}: {:?}", m.name, rig.sent());
    }
    // The gate: G1, a setting, only with settings; G5, a read, either way.
    let nova_7 = Permits::of_model(model(0x22A1));
    let g1 = Report { kind: Rk::Output, bytes: golden(G1) };
    let g5 = Report { kind: Rk::Output, bytes: golden(G5) };
    assert!(protocol::allowed(&g1, nova_7).is_ok());
    assert!(protocol::allowed(&g1, Permits { settings: false, ..nova_7 }).is_err());
    assert!(protocol::allowed(&g5, Permits { settings: false, ..nova_7 }).is_ok());
}

#[test]
fn each_family_offers_section_6s_settings() {
    let with_bands = |keys: &[&'static str], n: usize| {
        let mut v = keys.to_vec();
        v.extend_from_slice(&BANDS[..n]);
        v
    };
    let cases = [
        (0x12B3, vec![SIDETONE, AUTO_OFF, MICROPHONE]),
        (0x1260, vec![SIDETONE, AUTO_OFF, MICROPHONE]),
        (
            0x220E,
            with_bands(&[SIDETONE, MICROPHONE, AUTO_OFF, MUTE_LIGHT, EQ_PRESET], 10),
        ),
        (
            0x2212,
            with_bands(&[MICROPHONE, AUTO_OFF, MUTE_LIGHT, EQ_PRESET], 10),
        ),
        (0x12C2, vec![SIDETONE, MICROPHONE, AUTO_OFF, EQ_PRESET]),
        (0x1290, vec![SIDETONE, AUTO_OFF, MUTE_LIGHT, LIMITER]),
        (
            0x12EC,
            with_bands(&[SIDETONE, MICROPHONE, MUTE_LIGHT, EQ_PRESET], 6),
        ),
        (0x2269, vec![SIDETONE, MICROPHONE, LIMITER]),
        (
            0x12F2,
            with_bands(&[SIDETONE, MICROPHONE, LIMITER, AUTO_OFF, MUTE_LIGHT], 10),
        ),
        (
            0x2232,
            vec![SIDETONE, MICROPHONE, LIMITER, AUTO_OFF, MUTE_LIGHT],
        ),
        (
            0x2202,
            vec![SIDETONE, MICROPHONE, LIMITER, AUTO_OFF, MUTE_LIGHT],
        ),
        (0x220A, vec![MICROPHONE, LIMITER, AUTO_OFF, MUTE_LIGHT]),
        (
            0x22A1,
            vec![SIDETONE, MICROPHONE, LIMITER, AUTO_OFF, MUTE_LIGHT],
        ),
        (0x2298, vec![MICROPHONE, LIMITER, AUTO_OFF, MUTE_LIGHT]),
        (
            0x12E0,
            with_bands(
                &[
                    SIDETONE,
                    MICROPHONE,
                    MUTE_LIGHT,
                    AUTO_OFF,
                    NOISE,
                    TRANSPARENCY,
                    EQ_PRESET,
                ],
                10,
            ),
        ),
        (0x12CB, with_bands(&[SIDETONE, MICROPHONE, EQ_PRESET], 10)),
        (
            0x2290,
            vec![
                SIDETONE,
                MICROPHONE,
                MUTE_LIGHT,
                AUTO_OFF,
                NOISE,
                ANC,
                TRANSPARENCY,
                LIMITER,
            ],
        ),
        (
            0x2244,
            vec![
                SIDETONE,
                SIDETONE_ON_EAR,
                MICROPHONE,
                MUTE_LIGHT,
                AUTO_OFF,
                NOISE,
                ANC,
                TRANSPARENCY,
                LIMITER,
            ],
        ),
        (
            0x230A,
            vec![
                SIDETONE,
                NOISE,
                ANC,
                TRANSPARENCY,
                MICROPHONE,
                LIMITER,
                AUTO_OFF,
            ],
        ),
    ];
    for (pid, keys) in cases {
        let d = new_rig().open(pid).unwrap();
        let got: Vec<String> = d.options().into_iter().map(|o| o.key).collect();
        assert_eq!(got, keys, "{pid:04x}");
    }
}

#[test]
fn settings_not_yet_heard_on_hardware_say_so() {
    // Section 6's "yes", family by family; the rest is "vendor".
    let heard = |audio: Audio| -> Vec<&'static str> {
        match audio {
            Audio::S8 => BANDS[..6].to_vec(),
            Audio::S9 => vec![SIDETONE, MICROPHONE, LIMITER],
            Audio::S11 | Audio::S12 { .. } | Audio::S13 { .. } => {
                vec![SIDETONE, MICROPHONE, LIMITER, AUTO_OFF, MUTE_LIGHT]
            }
            Audio::S14 => {
                let mut v = vec![
                    SIDETONE,
                    MICROPHONE,
                    MUTE_LIGHT,
                    AUTO_OFF,
                    EQ_PRESET,
                    NOISE,
                    TRANSPARENCY,
                ];
                v.extend_from_slice(&BANDS);
                v
            }
            Audio::S15 => {
                let mut v = vec![SIDETONE, MICROPHONE, EQ_PRESET];
                v.extend_from_slice(&BANDS);
                v
            }
            Audio::S16 { .. } => vec![SIDETONE, SIDETONE_ON_EAR],
            _ => Vec::new(),
        }
    };
    for m in headsets() {
        let yes = heard(m.audio.unwrap());
        let d = new_rig().open(m.pid).unwrap();
        for o in d.options() {
            let untested = o.help.ends_with("Not yet tested on hardware.");
            assert_eq!(
                untested,
                !yes.contains(&o.key.as_str()),
                "{} on the {} ({:04x})",
                o.key,
                m.name,
                m.pid
            );
        }
    }
}

#[test]
fn a_headset_with_settings_runs_on_its_keepalive() {
    let rig = new_rig();
    rig.standing(Some(&reply(&[0x06, 0x12, 0x00, 0x40], 8)));
    let mut d = rig.open(0x12B6).unwrap();
    let caps = d.capabilities();
    assert_eq!(caps.output, OutputMode::EffectsOnly);
    assert_eq!(caps.keepalive_ms, Some(500));
    assert!(caps.notes.iter().any(|n| n == NOTE_HEADSET));
    assert!(caps.notes.iter().any(|n| n == NOTE_HEADSET_GG));
    assert_eq!(d.resend(), Resend::NEVER);
    assert!(d.zones().is_empty());
    assert_eq!(d.battery(), level(64, false));
    rig.clear();
    d.start().unwrap();
    d.keepalive().unwrap();
    assert!(rig.sent().is_empty());
    // The status every minute, as the battery was read before (it pushes
    // nothing Candela reads).
    rig.advance(BATTERY_EVERY);
    d.keepalive().unwrap();
    assert_eq!(rig.sent(), vec![out_bytes(&[0x06, 0x12], 2)]);
    rig.clear();
    d.stop().unwrap();
    assert!(rig.sent().is_empty());
}

#[test]
fn nothing_goes_out_at_start_or_stop() {
    for m in headsets() {
        let rig = new_rig();
        let mut d = here(&rig, m.pid);
        d.start().unwrap();
        d.stop().unwrap();
        assert!(rig.sent().is_empty(), "{}", m.name);
    }
}

#[test]
fn the_disputed_1252_and_1280_are_left_out() {
    // steelseries-headsets.md (section 2) reads 1252 as the wired Arctis Pro and
    // 1280 as the GameDAC: neither is opened, not even for a battery read.
    for pid in [0x1252, 0x1280] {
        assert!(models::find(pid).is_none(), "{pid:04x}");
        assert!(LEFT_OUT.iter().any(|&(id, _)| id == pid), "{pid:04x}");
    }
}

#[test]
fn a_dongle_skips_pushed_reports_while_it_waits_for_a_reply() {
    let rig = new_rig();
    // Before the status: a ChatMix and a battery report.
    rig.reply(&[0x45, 0x10, 0x64]);
    rig.reply(&[0xB7, 0x40]);
    rig.reply(&golden(G6_REPLY));
    // Before the audio settings: the microphone, muted.
    rig.reply(&[0x52, 0x00, 0x01]);
    rig.reply(&reply(&[0x20, 0x05, 0x01, 0x00], 64));
    // Before the user settings: a setting changed on the headset.
    rig.reply(&[0x39, 0x03]);
    rig.reply(&reply(&[0xA0, 0x1E, 0x03], 64));
    let mut d = rig.open(0x22A1).unwrap();
    assert_eq!(rig.sent().len(), 3, "each read once");
    assert_eq!(d.battery(), level(100, false));
    for (key, v) in [
        (MICROPHONE, json!(5.0)),
        (LIMITER, json!(false)),
        (AUTO_OFF, json!(30.0)),
        (MUTE_LIGHT, json!(3.0)),
        // The push came after the audio settings' reply.
        (SIDETONE, json!("High")),
    ] {
        assert_eq!(value(&d, key), v, "{key}");
    }
    assert_eq!(
        readings(&mut d),
        named(&[
            ("chatmix_game", 99.0),
            ("chatmix_chat", 100.0),
            ("mic_muted", 1.0)
        ])
    );
}

#[test]
fn a_gamehub_skips_its_07_reports_before_the_reply() {
    // Section 3: the Omni sent 07 19, 07 27, 07 B7 and 07 45 before its 01 B0.
    let rig = new_rig();
    rig.reply(&reply(&[0x07, 0x19, 0x01], 64));
    rig.reply(&reply(&[0x07, 0x27, 0x01], 64));
    rig.reply(&reply(&[0x07, 0xB7, 0x4D, 0x64, 0x08], 64));
    rig.reply(&reply(&[0x07, 0x45, 0x64, 0x64], 64));
    rig.reply(&golden(G17_REPLY));
    let mut d = rig.open(0x2290).unwrap();
    assert_eq!(rig.sent(), vec![out_bytes(&[0x01, 0xB0], 64)]);
    assert_eq!(presence(&d), Presence::Here);
    assert_eq!(d.battery(), level(77, false));
    // The dial report came before the headset was known to be there.
    assert_eq!(
        readings(&mut d),
        named(&[("mic_muted", 0.0), ("spare_battery", 100.0)])
    );
}

#[test]
fn the_base_reports_its_settings_in_its_own_reply() {
    let rig = new_rig();
    rig.reply(&base_status(0x06, 6));
    rig.reply(&reply(&[0x07, 0x45, 0x32, 0x64], 64));
    rig.reply(&reply(&[0x06, 0xB7, 0x06, 0x04, 0x08], 64));
    rig.reply(&reply(
        &[
            0x06, 0x20, 0, 0, 0, 0, 0, 20, 20, 20, 20, 20, 20, 20, 20, 20, 20, 4, 1, 1, 100, 100,
        ],
        64,
    ));
    let mut d = rig.open(0x12E0).unwrap();
    assert_eq!(
        rig.sent(),
        vec![out_bytes(&[0x06, 0xB0], 31), out_bytes(&[0x06, 0x20], 64)]
    );
    assert_eq!(value(&d, MICROPHONE), json!(4.0));
    assert_eq!(value(&d, SIDETONE), json!("Low"));
    assert_eq!(value(&d, EQ_PRESET), json!("Flat"));
    // The reply's ChatMix came last.
    assert_eq!(
        readings(&mut d)[..2],
        named(&[("chatmix_game", 100.0), ("chatmix_chat", 100.0)])
    );
}

#[test]
fn the_arctis_pro_wireless_replies_without_its_command() {
    let rig = new_rig();
    rig.reply(&[0x07]);
    rig.reply(&[0x04]);
    rig.reply(&[0x05]);
    rig.reply(&[0x02]);
    let d = rig.open(0x1290).unwrap();
    assert_eq!(
        rig.sent(),
        vec![out_bytes(&[0x41, 0xAA], 31), out_bytes(&[0x40, 0xAA], 31)]
    );
    assert_eq!(d.battery(), level(50, false));
    assert_eq!(presence(&d), Presence::Here);
}

#[test]
fn the_arctis_7_skips_replies_to_its_other_reads() {
    let rig = new_rig();
    rig.reply(&reply(&[0x06, 0x14, 0x03], 8));
    rig.reply(&reply(&[0x06, 0x18, 0x64], 8));
    rig.reply(&reply(&[0x06, 0x30, 0x01], 8));
    rig.reply(&reply(&[0x06, 0x24, 0xFF, 0xFF], 8));
    rig.reply(&reply(&[0x06, 0x30, 0x01], 8));
    let mut d = rig.open(0x1260).unwrap();
    assert_eq!(rig.sent().len(), 4);
    assert_eq!(
        readings(&mut d),
        named(&[
            ("chatmix_game", 100.0),
            ("chatmix_chat", 100.0),
            ("mic_muted", 1.0)
        ])
    );
}

#[test]
fn no_answer_means_the_headset_is_off() {
    let rig = new_rig();
    let mut d = rig.open(0x22A1).unwrap();
    // One status read, no retry, no settings reads.
    assert_eq!(rig.sent(), vec![out_bytes(&[0x00, 0xB0], 64)]);
    assert_eq!(presence(&d), Presence::Away);
    assert_eq!(d.battery(), None);
    assert_eq!(value(&d, SIDETONE), Value::Null);
    let e = d.set_option(SIDETONE, &json!("Low")).unwrap_err();
    assert!(matches!(e, DeviceError::Protocol(_)), "{e}");
    assert!(e.to_string().contains(AWAY), "{e}");
    assert_eq!(rig.sent().len(), 1);
}

#[test]
fn a_read_that_never_matches_ends() {
    // Reports that aren't the reply, without end: the read gives up after a
    // bounded number of them (one deadline in real time, section 8).
    let rig = new_rig();
    rig.standing(Some(&[0x45, 0x00, 0x00]));
    let d = rig.open(0x22A1).unwrap();
    assert_eq!(rig.sent(), vec![out_bytes(&[0x00, 0xB0], 64)]);
    assert_eq!(presence(&d), Presence::Away);
}

#[test]
fn refresh_reads_the_status_and_the_settings_again() {
    let rig = new_rig();
    let mut d = here(&rig, 0x22A1);
    rig.reply(&golden(G6_REPLY));
    rig.reply(&reply(&[0x20, 0x03, 0x01, 0x00], 64));
    d.refresh().unwrap();
    assert_eq!(
        rig.sent(),
        vec![
            out_bytes(&[0x00, 0xB0], 64),
            out(G5),
            out_bytes(&[0x00, 0xA0], 65)
        ]
    );
    assert_eq!(value(&d, MICROPHONE), json!(3.0));
    assert_eq!(value(&d, SIDETONE), json!("Low"));
}

// ---------------------------------------------------------------------------
// Limits (section 8).

#[test]
fn the_open_waits_as_long_as_section_8_says() {
    // Section 8's wait after the device appears, in ms.
    let table: &[(u16, u64)] = &[
        (0x12B3, 100),
        (0x1260, 1000),
        (0x220E, 100),
        (0x12C2, 200),
        (0x1290, 1500),
        (0x12EC, 100),
        (0x2269, 100),
        (0x12F2, 100),
        (0x2232, 3000),
        (0x2202, 100),
        (0x22A1, 100),
        (0x12E0, 5000),
        (0x12CB, 5000),
        (0x2290, 5000),
        (0x2244, 5000),
        (0x230A, 100),
    ];
    let settle = Timing {
        settle: true,
        ..QUICK
    };
    for &(pid, ms) in table {
        let rig = new_rig();
        let (mut d, _) = rig
            .connect_timed(pid, Lengths::default(), None, settle)
            .unwrap();
        assert!(rig.sent().is_empty(), "{pid:04x}");
        let wait = d.headset.as_ref().unwrap().open_at - d.clock.now();
        assert_eq!(wait, Duration::from_millis(ms), "{pid:04x}");
        rig.advance(Duration::from_millis(ms - 1));
        d.keepalive().unwrap();
        assert!(rig.sent().is_empty(), "{pid:04x}");
        assert_eq!(presence(&d), Presence::Unknown, "{pid:04x}");
        rig.advance(Duration::from_millis(1));
        for r in connected(pid) {
            rig.reply(&r);
        }
        d.keepalive().unwrap();
        assert_eq!(presence(&d), Presence::Here, "{pid:04x}");
    }
}

#[test]
fn messages_to_a_headset_are_50_ms_apart() {
    // Candela's own timing: 50 ms for every family, and nothing at the open
    // before the firmware has started.
    for m in headsets() {
        let rig = new_rig();
        let (d, _) = rig
            .connect_timed(m.pid, Lengths::default(), None, Timing::REAL)
            .unwrap();
        assert_eq!(d.port.gap, Duration::from_millis(50), "{}", m.name);
        assert!(rig.sent().is_empty(), "{}", m.name);
    }
    let rig = new_rig();
    for r in connected(0x12E0) {
        rig.reply(&r);
    }
    let timing = Timing {
        headset_gap: Duration::from_millis(50),
        ..QUICK
    };
    let (mut d, _) = rig
        .connect_timed(0x12E0, Lengths::default(), None, timing)
        .unwrap();
    rig.clear();
    let start = Instant::now();
    set(&mut d, NOISE, json!("Transparency"));
    set(&mut d, TRANSPARENCY, json!(5));
    assert_eq!(rig.sent(), vec![out(G11_MODE), out(G11_STRENGTH)]);
    assert!(start.elapsed() >= Duration::from_millis(50));
}

#[test]
fn retry_gaps_after_a_reconnect() {
    // Section 8's last column, in ms; none for the others.
    let table: &[(u16, Option<u64>)] = &[
        (0x12B3, None),
        (0x1260, None),
        (0x220E, None),
        (0x12C2, Some(200)),
        (0x1290, None),
        (0x12EC, None),
        (0x2269, Some(100)),
        (0x12F2, Some(100)),
        (0x2232, Some(100)),
        (0x2202, Some(100)),
        (0x22A1, Some(200)),
        (0x12E0, Some(100)),
        (0x12CB, None),
        (0x2290, Some(500)),
        (0x2244, Some(500)),
        (0x230A, Some(500)),
    ];
    for &(pid, ms) in table {
        assert_eq!(
            retry_gap(model(pid).audio.unwrap()),
            ms.map(Duration::from_millis),
            "{pid:04x}"
        );
    }
}

#[test]
fn a_headset_coming_back_is_asked_ten_times_its_gap_apart() {
    let rig = new_rig();
    let listener = MockIo::new();
    let mut d = here_listening(&rig, 0x22A1, &listener);
    set(&mut d, SIDETONE, json!("Low"));
    listener.push_reply(vec![0xB9, 0x02]);
    listener.push_reply(vec![0xB9, 0x03]);
    d.keepalive().unwrap();
    rig.clear();
    // 1.5 s, then a status read every 200 ms while it says it isn't connected.
    rig.advance(LINK_SETTLE);
    let not_yet = reply(&[0xB0, 0x02, 0x00, 0x00], 64);
    let status_reads = |rig: &Rig| rig.sent().iter().filter(|(_, b)| b[1] == 0xB0).count();
    for i in 1..=PROBES as usize {
        rig.answer(&not_yet);
        d.keepalive().unwrap();
        assert_eq!(status_reads(&rig), i);
        rig.advance(Duration::from_millis(199));
        d.keepalive().unwrap();
        assert_eq!(status_reads(&rig), i, "not before the gap");
        rig.advance(Duration::from_millis(1));
    }
    assert_eq!(presence(&d), Presence::Away);
    d.keepalive().unwrap();
    assert_eq!(rig.sent().len(), 10, "only the ten status reads");
    // The next link report starts over, and this time it answers; its values
    // go out again, 5 s after the open sent them.
    listener.push_reply(vec![0xB9, 0x03]);
    d.keepalive().unwrap();
    rig.advance(LINK_SETTLE);
    rig.answer(&golden(G6_REPLY));
    rig.clear();
    d.keepalive().unwrap();
    assert_eq!(presence(&d), Presence::Here);
    assert_eq!(rig.sent().last(), Some(&out_bytes(&[0x00, 0x39, 0x01], 65)));
}

#[test]
fn without_a_retry_gap_the_status_is_read_once_after_a_reconnect() {
    let rig = new_rig();
    let mut d = here(&rig, 0x12B3);
    set(&mut d, SIDETONE, json!(5));
    rig.clear();
    // It pushes nothing Candela reads: the minute's status read finds it off...
    rig.advance(BATTERY_EVERY);
    rig.reply(&reply(&[0x06, 0x12, 0x01, 0x40], 8));
    d.keepalive().unwrap();
    assert_eq!(presence(&d), Presence::Away);
    assert!(d.set_option(SIDETONE, &json!(6)).is_err());
    // ...and on again a minute later; 1.5 s after that one more read, which
    // finds nothing: away until the next minute.
    rig.advance(BATTERY_EVERY);
    rig.reply(&reply(&[0x06, 0x12, 0x00, 0x40], 8));
    d.keepalive().unwrap();
    assert!(matches!(presence(&d), Presence::Coming { .. }));
    rig.advance(LINK_SETTLE);
    d.keepalive().unwrap();
    assert_eq!(presence(&d), Presence::Away);
    rig.advance(Duration::from_secs(1));
    d.keepalive().unwrap();
    assert_eq!(rig.sent(), vec![out_bytes(&[0x06, 0x12], 2); 3]);
    // The next minute it answers both times and gets its sidetone back.
    rig.clear();
    rig.advance(BATTERY_EVERY);
    rig.reply(&reply(&[0x06, 0x12, 0x00, 0x40], 8));
    d.keepalive().unwrap();
    rig.advance(LINK_SETTLE);
    rig.reply(&reply(&[0x06, 0x12, 0x00, 0x40], 8));
    d.keepalive().unwrap();
    assert_eq!(
        rig.sent(),
        vec![
            out_bytes(&[0x06, 0x12], 2),
            out_bytes(&[0x06, 0x12], 2),
            out_bytes(&[0x06, 0x35, 0x01, 0x00, 0x06], 31)
        ]
    );
}

#[test]
fn a_headset_that_pushes_nothing_is_missed_within_seconds_once_it_has_settings() {
    let on = reply(&[0x06, 0x12, 0x00, 0x40], 8);
    let off = reply(&[0x06, 0x12, 0x01, 0x40], 8);
    let rig = new_rig();
    let mut d = here(&rig, 0x12B3);
    set(&mut d, SIDETONE, json!(5));
    // The poll under way when it was set is still the slow one.
    rig.advance(BATTERY_EVERY);
    rig.reply(&on);
    d.keepalive().unwrap();
    rig.clear();
    // Off and on again within a minute: noticed, and its sidetone goes out again.
    rig.advance(POLL_EVERY);
    rig.reply(&off);
    d.keepalive().unwrap();
    assert_eq!(presence(&d), Presence::Away);
    rig.advance(POLL_EVERY);
    rig.reply(&on);
    d.keepalive().unwrap();
    rig.advance(LINK_SETTLE);
    rig.reply(&on);
    d.keepalive().unwrap();
    assert_eq!(
        rig.sent().last(),
        Some(&out_bytes(&[0x06, 0x35, 0x01, 0x00, 0x05], 31))
    );
}

#[test]
fn the_volume_limiter_is_unknown_until_read_or_set_and_a_reset_means_on() {
    for m in headsets() {
        let rig = new_rig();
        let mut d = here(&rig, m.pid);
        let limiter = |d: &SteelSeries<Bench>| d.options().into_iter().find(|o| o.key == LIMITER);
        let Some(o) = limiter(&d) else { continue };
        assert_eq!(o.value, Value::Null, "{}: nothing read yet", m.name);
        assert_eq!(o.default, json!(true), "{}", m.name);
        assert!(rig.sent().is_empty());
        d.set_option(LIMITER, &o.default).unwrap();
        assert_eq!(limiter(&d).unwrap().value, json!(true), "{}", m.name);
        assert_eq!(rig.sent().len(), 1, "{}", m.name);
    }
}

#[test]
fn values_go_out_again_at_most_every_5_seconds() {
    let rig = new_rig();
    let listener = MockIo::new();
    let mut d = here_listening(&rig, 0x22A1, &listener);
    set(&mut d, SIDETONE, json!("High"));
    let sidetone = out_bytes(&[0x00, 0x39, 0x03], 65);
    let gone_and_back = |d: &mut SteelSeries<Bench>| {
        listener.push_reply(vec![0xB9, 0x02]);
        listener.push_reply(vec![0xB9, 0x03]);
        d.keepalive().unwrap();
        rig.advance(LINK_SETTLE);
        rig.answer(&golden(G6_REPLY));
        rig.clear();
        d.keepalive().unwrap();
        assert_eq!(presence(d), Presence::Here);
    };
    // Back 1.5 s after the open, whose values went out with it: they wait until
    // 5 s after the open.
    gone_and_back(&mut d);
    assert!(!rig.sent().contains(&sidetone));
    rig.advance(Duration::from_millis(3400));
    d.keepalive().unwrap();
    assert!(!rig.sent().contains(&sidetone));
    rig.advance(Duration::from_millis(100));
    d.keepalive().unwrap();
    assert_eq!(rig.sent().last(), Some(&sidetone));
    // Away and back again at once: 5 s after the last time.
    rig.advance(Duration::from_millis(100));
    gone_and_back(&mut d);
    assert!(!rig.sent().contains(&sidetone));
    rig.advance(Duration::from_millis(3400));
    d.keepalive().unwrap();
    assert_eq!(rig.sent().last(), Some(&sidetone));
}

#[test]
fn a_slider_sends_its_last_value_at_most_every_100_ms() {
    let rig = new_rig();
    let mut d = here(&rig, 0x12E0);
    set(&mut d, SIDETONE, json!("Low"));
    set(&mut d, SIDETONE, json!("Medium"));
    rig.advance(Duration::from_millis(50));
    set(&mut d, SIDETONE, json!("High"));
    // Another setting isn't held up.
    set(&mut d, MICROPHONE, json!(3));
    assert_eq!(
        rig.sent(),
        vec![
            out_bytes(&[0x06, 0x39, 0x01], 64),
            out_bytes(&[0x06, 0x37, 0x03], 64)
        ]
    );
    rig.clear();
    rig.advance(Duration::from_millis(49));
    d.keepalive().unwrap();
    assert!(rig.sent().is_empty());
    rig.advance(Duration::from_millis(1));
    d.keepalive().unwrap();
    assert_eq!(rig.sent(), vec![out_bytes(&[0x06, 0x39, 0x03], 64)]);
    rig.clear();
    rig.advance(Duration::from_secs(1));
    d.keepalive().unwrap();
    assert!(rig.sent().is_empty(), "the last value only once");
}

// ---------------------------------------------------------------------------
// Sequences (section 7).

#[test]
fn the_open_reads_then_sends_only_what_the_user_set() {
    let rig = new_rig();
    let settle = Timing {
        settle: true,
        ..QUICK
    };
    let (mut d, _) = rig
        .connect_timed(0x12E0, Lengths::default(), None, settle)
        .unwrap();
    assert!(rig.sent().is_empty());
    // The service applies the stored value before the firmware has started.
    set(&mut d, SIDETONE, json!("Low"));
    assert_eq!(value(&d, SIDETONE), json!("Low"));
    assert_eq!(
        value(&d, MICROPHONE),
        json!(10.0),
        "Candela's default, shown"
    );
    rig.advance(Duration::from_millis(4999));
    d.keepalive().unwrap();
    assert!(rig.sent().is_empty());
    rig.advance(Duration::from_millis(1));
    rig.reply(&base_status(0x06, 6));
    d.keepalive().unwrap();
    assert_eq!(
        rig.sent(),
        vec![
            out_bytes(&[0x06, 0xB0], 31),
            out_bytes(&[0x06, 0x20], 64),
            out(G10)
        ]
    );
    // The base's values are shown; nothing else goes out.
    assert_eq!(value(&d, TRANSPARENCY), json!(5.0));
    rig.clear();
    rig.advance(Duration::from_secs(10));
    d.keepalive().unwrap();
    assert!(rig.sent().is_empty());
}

#[test]
fn a_change_while_the_headset_is_away_waits_for_it() {
    let rig = new_rig();
    let listener = MockIo::new();
    let mut d = here_listening(&rig, 0x22A1, &listener);
    set(&mut d, SIDETONE, json!("High"));
    assert_eq!(rig.sent(), vec![out_bytes(&[0x00, 0x39, 0x03], 65)]);
    rig.clear();
    rig.advance(Duration::from_secs(10));
    // Switched off: its dongle pushes the link (B9, 02 paired but off).
    listener.push_reply(vec![0xB9, 0x02]);
    d.keepalive().unwrap();
    assert_eq!(presence(&d), Presence::Away);
    assert_eq!(d.battery(), None);
    assert!(readings(&mut d).is_empty());
    // The user's value stays; what the headset has is unknown.
    assert_eq!(value(&d, SIDETONE), json!("High"));
    assert_eq!(value(&d, MICROPHONE), Value::Null);
    let e = d.set_option(MICROPHONE, &json!(4)).unwrap_err();
    assert!(e.to_string().contains(AWAY), "{e}");
    assert_eq!(value(&d, MICROPHONE), json!(4.0));
    // Back: 1.5 s, then the status, the settings reads and the user's values,
    // in section 6's order.
    listener.push_reply(vec![0xB9, 0x03]);
    d.keepalive().unwrap();
    rig.advance(LINK_SETTLE - Duration::from_millis(1));
    d.keepalive().unwrap();
    assert!(rig.sent().is_empty());
    rig.advance(Duration::from_millis(1));
    rig.answer(&golden(G6_REPLY));
    d.keepalive().unwrap();
    assert_eq!(
        rig.sent(),
        vec![
            out_bytes(&[0x00, 0xB0], 64),
            out_bytes(&[0x00, 0x20], 65),
            out_bytes(&[0x00, 0xA0], 65),
            out_bytes(&[0x00, 0x39, 0x03], 65),
            out_bytes(&[0x00, 0x37, 0x04], 65),
        ]
    );
    assert!(
        listener.sequence().is_empty(),
        "the push collection is only read"
    );
}

#[test]
fn a_noise_mode_goes_out_before_its_strength() {
    // Both set while the hub's headset was away: G16's order when it is back.
    let rig = new_rig();
    let mut d = here(&rig, 0x2290);
    rig.reply(&reply(&[0x07, 0xB7, 0x00, 0x64, 0x01], 64));
    d.keepalive().unwrap();
    assert_eq!(presence(&d), Presence::Away);
    assert!(d.set_option(ANC, &json!("High")).is_err());
    assert!(d.set_option(NOISE, &json!("Noise cancelling")).is_err());
    rig.reply(&reply(&[0x07, 0xB5, 0x00, 0x00, 0x08], 64));
    d.keepalive().unwrap();
    rig.advance(RESEND_EVERY);
    rig.answer(&golden(G18_REPLY));
    d.keepalive().unwrap();
    assert_eq!(
        rig.sent(),
        vec![
            out_bytes(&[0x01, 0xB0], 64),
            out(G16_MODE),
            out(G16_STRENGTH)
        ]
    );
}

#[test]
fn a_change_made_on_the_base_becomes_the_users_value() {
    let rig = new_rig();
    let mut d = here(&rig, 0x12E0);
    set(&mut d, SIDETONE, json!("Low"));
    rig.clear();
    // Its own write echoed, then an older step: within 1 s of the write.
    rig.advance(Duration::from_millis(200));
    rig.reply(&[0x07, 0x39, 0x01]);
    rig.reply(&[0x07, 0x39, 0x03]);
    d.keepalive().unwrap();
    assert_eq!(value(&d, SIDETONE), json!("Low"));
    // Turned on the base later: the user's new value, not sent back.
    rig.advance(ECHO);
    rig.reply(&[0x07, 0x39, 0x02]);
    d.keepalive().unwrap();
    assert_eq!(value(&d, SIDETONE), json!("Medium"));
    // Settings the user never set: shown, never sent.
    rig.reply(&[0x07, 0x37, 0x05]);
    rig.reply(&[0x07, 0x2E, 0x05]);
    rig.reply(&[0x07, 0x31, 0x00, 0x18]);
    rig.reply(&[0x07, 0xBF, 0x03]);
    rig.reply(&[0x07, 0xC1, 0x06]);
    d.keepalive().unwrap();
    for (key, v) in [
        (MICROPHONE, json!(5.0)),
        (EQ_PRESET, json!("Apex Legends")),
        (BANDS[0], json!(2.0)),
        (MUTE_LIGHT, json!(3.0)),
        (AUTO_OFF, json!("60 minutes")),
    ] {
        assert_eq!(value(&d, key), v, "{key}");
    }
    assert!(rig.sent().is_empty());
    // After a reconnect the headset gets the base's last sidetone.
    rig.reply(&[0x07, 0xB7, 0x00, 0x04, 0x01]);
    rig.reply(&[0x07, 0xB7, 0x06, 0x04, 0x08]);
    d.keepalive().unwrap();
    rig.advance(RESEND_EVERY);
    rig.answer(&base_status(0x06, 6));
    d.keepalive().unwrap();
    assert_eq!(
        rig.sent(),
        vec![
            out_bytes(&[0x06, 0xB0], 31),
            out_bytes(&[0x06, 0x20], 64),
            out_bytes(&[0x06, 0x39, 0x02], 64)
        ]
    );
}

#[test]
fn a_dongle_pushes_the_settings_changed_on_the_headset() {
    let rig = new_rig();
    let listener = MockIo::new();
    let mut d = here_listening(&rig, 0x2232, &listener);
    listener.push_reply(vec![0x39, 0x07]);
    listener.push_reply(vec![0xAE, 0x04]);
    listener.push_reply(vec![0x27, 0x01]);
    listener.push_reply(vec![0xA3, 0x2D]);
    listener.push_reply(vec![0x45, 0x40, 0x64]);
    d.keepalive().unwrap();
    for (key, v) in [
        (SIDETONE, json!(7.0)),
        (MUTE_LIGHT, json!(2.0)),
        (LIMITER, json!(true)),
        (AUTO_OFF, json!(45.0)),
    ] {
        assert_eq!(value(&d, key), v, "{key}");
    }
    assert_eq!(
        readings(&mut d),
        named(&[("chatmix_game", 64.0), ("chatmix_chat", 100.0)])
    );
    assert!(rig.sent().is_empty());
    // The Nova 4 pushes none of them (section 4.3): ignored.
    let rig = new_rig();
    let listener = MockIo::new();
    let mut d = here_listening(&rig, 0x12F2, &listener);
    listener.push_reply(vec![0x39, 0x02]);
    d.keepalive().unwrap();
    assert_eq!(value(&d, SIDETONE), json!("Off"));
}

#[test]
fn a_write_that_fails_is_reported_once() {
    let rig = new_rig();
    let mut d = here(&rig, 0x22A1);
    rig.fail_writes(true);
    assert!(d.set_option(SIDETONE, &json!("Low")).is_err());
    rig.fail_writes(false);
    rig.advance(Duration::from_secs(1));
    d.keepalive().unwrap();
    assert!(rig.sent().is_empty(), "not tried again at every tick");
    assert_eq!(value(&d, SIDETONE), json!("Low"));
}

#[test]
fn after_a_wake_the_status_is_read_again_and_the_values_go_out() {
    // The first start, right after the open, changes nothing.
    let rig = new_rig();
    let mut d = here(&rig, 0x22A1);
    set(&mut d, SIDETONE, json!("Low"));
    d.start().unwrap();
    assert_eq!(presence(&d), Presence::Here);
    rig.clear();
    // The service stops and starts a device when the PC wakes: as after a
    // reconnect, 1.5 s, the status, the settings reads, the user's values.
    rig.advance(Duration::from_secs(10));
    d.stop().unwrap();
    d.start().unwrap();
    assert!(rig.sent().is_empty(), "nothing at stop and start");
    assert!(matches!(presence(&d), Presence::Coming { .. }));
    rig.advance(LINK_SETTLE - Duration::from_millis(1));
    d.keepalive().unwrap();
    assert!(rig.sent().is_empty());
    rig.advance(Duration::from_millis(1));
    rig.answer(&golden(G6_REPLY));
    d.keepalive().unwrap();
    assert_eq!(
        rig.sent(),
        vec![
            out_bytes(&[0x00, 0xB0], 64),
            out(G5),
            out_bytes(&[0x00, 0xA0], 65),
            out_bytes(&[0x00, 0x39, 0x01], 65),
        ]
    );
    assert_eq!(presence(&d), Presence::Here);
}

// ---------------------------------------------------------------------------
// Readings (section 10).

#[test]
fn arctis_9_status_its_settings_and_unnamed_chatmix() {
    let rig = new_rig();
    // Muted, gain 40, sidetone on at D0, ChatMix 0A and 19 hex.
    rig.reply(&[
        0xAA, 0x01, 0x00, 0x9A, 0x01, 0x01, 0x40, 0x01, 0xD0, 0x0A, 0x19, 0x00,
    ]);
    let mut d = rig.open(0x12C2).unwrap();
    assert_eq!(rig.sent(), vec![out_bytes(&[0x00, 0x20], 2)]);
    assert_eq!(d.battery(), level(100, true));
    // The order of the two is disputed (question 9).
    assert_eq!(
        readings(&mut d),
        named(&[
            ("chatmix_1", 40.0),
            ("chatmix_2", 100.0),
            ("mic_muted", 1.0)
        ])
    );
    assert_eq!(value(&d, SIDETONE), json!(16.0));
    assert_eq!(value(&d, MICROPHONE), json!(64.0));
    // Sidetone off: byte 7 is 0, whatever byte 8 says.
    let rig = new_rig();
    rig.reply(&[
        0xAA, 0x01, 0x00, 0x9A, 0x00, 0x00, 0x40, 0x00, 0xD0, 0x0A, 0x19, 0x00,
    ]);
    let d = rig.open(0x12C2).unwrap();
    assert_eq!(value(&d, SIDETONE), json!(0.0));
    // No status (55) or a stale one (03): the headset is off.
    for first in [0x55, 0x03] {
        let rig = new_rig();
        rig.reply(&[first, 0x01, 0x00, 0x9A, 0x00]);
        let d = rig.open(0x12C2).unwrap();
        assert_eq!(presence(&d), Presence::Away);
    }
}

#[test]
fn nova_3_wireless_reads_its_settings_and_microphone() {
    let rig = new_rig();
    rig.reply(&reply(&[0xB0, 0x03, 0x00, 0x40, 0x01, 0x64, 0x32], 64));
    let mut audio = reply(&[0x20], 61);
    audio.extend([0x0C, 0x07, 0x01]);
    rig.reply(&audio);
    rig.reply(&reply(&[0x52, 0x00, 0x01], 64));
    let mut d = rig.open(0x2269).unwrap();
    assert_eq!(
        rig.sent(),
        vec![
            out_bytes(&[0x00, 0xB0], 65),
            out_bytes(&[0x00, 0x20], 65),
            out_bytes(&[0x00, 0x52], 65)
        ]
    );
    assert_eq!(d.battery(), level(64, true));
    for (key, v) in [
        (MICROPHONE, json!(12.0)),
        (SIDETONE, json!(7.0)),
        (LIMITER, json!(true)),
    ] {
        assert_eq!(value(&d, key), v, "{key}");
    }
    assert_eq!(
        readings(&mut d),
        named(&[
            ("chatmix_game", 100.0),
            ("chatmix_chat", 50.0),
            ("mic_muted", 1.0)
        ])
    );
}

#[test]
fn gamebuds_status_links_and_mute() {
    let rig = new_rig();
    let listener = MockIo::new();
    let mut d = here_listening(&rig, 0x230A, &listener);
    assert_eq!(d.battery(), level(40, false));
    for (key, v) in [
        (TRANSPARENCY, json!("Medium")),
        (ANC, json!("Medium")),
        (NOISE, json!("Transparency")),
        (AUTO_OFF, json!(30.0)),
    ] {
        assert_eq!(value(&d, key), v, "{key}");
    }
    // The microphone (BB, a guess: question 21).
    listener.push_reply(vec![0xBB, 0x01]);
    d.keepalive().unwrap();
    assert_eq!(readings(&mut d), named(&[("mic_muted", 1.0)]));
    // Both buds back in the case, then one out again.
    listener.push_reply(vec![0xB5, 0x00, 0x00, 0x02, 0x02]);
    d.keepalive().unwrap();
    assert_eq!(presence(&d), Presence::Away);
    assert!(readings(&mut d).is_empty());
    listener.push_reply(vec![0xB5, 0x00, 0x00, 0x02, 0x03]);
    d.keepalive().unwrap();
    assert!(matches!(presence(&d), Presence::Coming { .. }));
}

#[test]
fn sensors_only_while_the_headset_is_there_but_the_spare_battery_always() {
    let rig = new_rig();
    let mut d = here(&rig, 0x2290);
    rig.reply(&[0x07, 0xBB, 0x01]);
    rig.reply(&[0x07, 0x45, 0x50, 0x64]);
    d.keepalive().unwrap();
    assert_eq!(
        readings(&mut d),
        named(&[
            ("chatmix_game", 80.0),
            ("chatmix_chat", 100.0),
            ("mic_muted", 1.0),
            ("spare_battery", 100.0)
        ])
    );
    // A pushed sidetone from the hub: on, at 5.
    rig.reply(&[0x07, 0x38, 0x01, 0x05]);
    // Off: the link (07 B5, byte 4) says paired but off.
    rig.reply(&[0x07, 0xB5, 0x00, 0x00, 0x04]);
    d.keepalive().unwrap();
    assert_eq!(value(&d, SIDETONE), json!(5.0));
    assert_eq!(presence(&d), Presence::Away);
    assert_eq!(readings(&mut d), named(&[("spare_battery", 100.0)]));
    for r in d.sensor_readings() {
        assert_eq!(r.kind, SensorKind::Other);
        assert_eq!(r.unit, "%");
        assert!(r.id.starts_with(&d.info.id));
    }
}

// ---------------------------------------------------------------------------
// Devices (section 2).

#[test]
fn section_2s_never_open_tables() {
    for &pid in BOOTLOADERS.iter().chain(OTHER_IDS) {
        assert!(NEVER_OPEN.iter().any(|(p, _)| *p == pid), "{pid:04x}");
        let why = never_open(VID, pid).unwrap_or_else(|| panic!("{pid:04x}"));
        assert!(why.ends_with("; this driver never opens it"), "{why}");
        assert!(models::find(pid).is_none(), "{pid:04x}");
        assert!(!LEFT_OUT.iter().any(|(p, _)| *p == pid), "{pid:04x}");
    }
    for &pid in BOOTLOADERS {
        assert!(
            never_open(VID, pid).unwrap().contains("firmware"),
            "{pid:04x}"
        );
    }
}

#[test]
fn section_2s_products_get_their_families() {
    use Audio::*;
    let table: &[(&[u16], Option<Audio>, i32)] = &[
        (
            &[0x12B3, 0x12B6, 0x12D0, 0x12D2, 0x12D7, 0x12D5],
            Some(S1),
            3,
        ),
        // Interface 5 (question 10).
        (&[0x1260, 0x12AD], Some(S2), 5),
        // The 7+ ids paired with the products in the order section 2 lists both.
        (
            &[0x220E, 0x2236],
            Some(S3 {
                sidetone: true,
                chatmix: true,
            }),
            3,
        ),
        (
            &[0x2212],
            Some(S3 {
                sidetone: false,
                chatmix: false,
            }),
            3,
        ),
        (
            &[0x2216],
            Some(S3 {
                sidetone: true,
                chatmix: false,
            }),
            3,
        ),
        (&[0x12C2], Some(S4), 0),
        (&[0x1290], Some(S5), 0),
        (&[0x12EC], Some(S8), 4),
        (&[0x2269, 0x226D], Some(S9), 3),
        (&[0x12F2, 0x12F6], Some(S10), 3),
        (&[0x2232, 0x2253, 0x2264, 0x2255], Some(S11), 3),
        (
            &[0x2202, 0x2206, 0x223A, 0x227A, 0x2258],
            Some(S12 { p: false }),
            3,
        ),
        (&[0x220A], Some(S12 { p: true }), 3),
        (
            &[0x227E, 0x229E, 0x22A1, 0x22A5, 0x22AD, 0x22AB, 0x22A9],
            Some(S13 { p: false }),
            3,
        ),
        (&[0x2298, 0x22A7], Some(S13 { p: true }), 3),
        (&[0x12E0, 0x12E5, 0x225D], Some(S14), 4),
        (&[0x12CB, 0x12FA, 0x12CD], Some(S15), 4),
        (
            &[0x2244, 0x2270, 0x2272, 0x2246],
            Some(S16 { elite: true }),
            3,
        ),
        (&[0x2290], Some(S16 { elite: false }), 3),
        (&[0x230A, 0x2317], Some(S17), 3),
        // Battery only: 22A4.
        (&[0x22A4], None, 3),
    ];
    for &(pids, family, interface) in table {
        for &pid in pids {
            let m = model(pid);
            assert_eq!(m.audio, family, "{pid:04x}");
            assert_eq!(m.interface, interface, "{pid:04x}");
        }
    }
    let listed: usize = table.iter().map(|(pids, ..)| pids.len()).sum();
    assert_eq!(
        listed,
        headsets().count() + 1,
        "a headset this test doesn't list"
    );
    // Left out: the Arctis 5 and wired Arctis Pro (codec writes), the
    // unconfirmed Elite id, the GameBuds cases.
    for pid in [0x1250, 0x12AA, 0x1251, 0x12A8, 0x2249, 0x230C, 0x231A] {
        assert!(models::find(pid).is_none(), "{pid:04x}");
        assert!(LEFT_OUT.iter().any(|(p, _)| *p == pid), "{pid:04x}");
    }
}

#[test]
fn where_each_family_pushes() {
    use Audio::*;
    for audio in [
        S3 {
            sidetone: true,
            chatmix: true,
        },
        S9,
        S10,
        S11,
        S12 { p: false },
        S13 { p: true },
        S17,
    ] {
        assert_eq!(push_interface(audio, 3), Some(5), "{audio:?}");
        assert!(pushes(audio));
    }
    // The bases on their request interface: a collection of its own on
    // Windows, the request handle itself on Linux.
    for audio in [S14, S15, S16 { elite: false }] {
        assert_eq!(
            push_interface(audio, 4),
            cfg!(windows).then_some(4),
            "{audio:?}"
        );
        assert!(pushes(audio));
    }
    for audio in [S1, S2, S4, S5, S8] {
        assert_eq!(push_interface(audio, 3), None, "{audio:?}");
        assert!(!pushes(audio));
    }
    assert_eq!(PUSH_USAGE, (0xFF00, 0x0001));
}

/// The turns an Arctis Nova Pro base's screen shares (`turns.rs`): the driver has
/// its own from a request to its reply, waits for the screen's, and lets go after
/// every message, answered or not.
#[test]
fn a_base_with_a_screen_takes_turns_with_it() {
    use super::super::turns::{Side, Turns};
    for m in super::super::models::MODELS {
        let nova_pro = [0x12E0, 0x12E5, 0x225D, 0x12CB, 0x12FA, 0x12CD].contains(&m.pid);
        assert_eq!(m.audio.is_some_and(has_screen), nova_pro, "{:04x}", m.pid);
    }
    let rig = new_rig();
    let mut d = here(&rig, 0x12E0);
    let turns = Turns::new(Duration::ZERO);
    d.port.turns = Some(std::sync::Arc::clone(&turns));
    let request = protocol::headset([0x06, 0x20], 64);
    rig.reply(&[0x06, 0x20, 0x01]);
    let held = d
        .exchange(&request, |r| r.starts_with(&[0x06, 0x20]).then(|| turns.taken()))
        .unwrap();
    assert_eq!(held, Some(true), "held until the reply");
    assert!(!turns.taken());
    // No reply: the turn ends all the same.
    assert_eq!(d.exchange(&request, |_| Some(())).unwrap(), None);
    assert!(!turns.taken());
    // The screen's message is out before the next request goes.
    rig.clear();
    let screen = turns.take(Side::Screen);
    let worker = std::thread::spawn(move || {
        d.exchange(&request, |_| Some(())).unwrap();
        d
    });
    std::thread::sleep(Duration::from_millis(30));
    assert!(rig.sent().is_empty());
    drop(screen);
    drop(worker.join().unwrap());
    assert_eq!(rig.sent().len(), 1);
}
