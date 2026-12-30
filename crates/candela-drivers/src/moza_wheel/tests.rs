//! Against the golden packets of the description's section 13 (M1 to M30, named as
//! there), on a simulated bus with a clock of its own.

use super::frame::{allowed, build};
use super::models::{bar_leds, es_rim, hardware_code, rim};
use super::*;
use crate::serial_port::mock::MockSerial;
use std::sync::{Arc, Mutex};

fn hex(text: &str) -> Vec<u8> {
    text.split_whitespace()
        .map(|b| u8::from_str_radix(b, 16).unwrap())
        .collect()
}

const PRESENCE: &str = "7E 00 09 17 AB";
const RIM_NAME: &str = "7E 01 07 17 01 AB";
const ES_NAME: &str = "7E 01 07 18 01 AC";
const BASE_NAME: &str = "7E 01 07 12 01 A6";
const BASE_PART: &str = "7E 01 0F 13 01 AF";
const BASE_HARDWARE: &str = "7E 01 08 13 01 A8";
const TELEMETRY: &str = "7E 03 40 17 1C 00 00 01";
const BEAT: &str = "7E 00 00 17 A2";
const ES_BEAT: &str = "7E 00 00 18 A3";

/// A frame from the bus, as a device sends it (never through [`build`], which only
/// makes Candela's own).
fn from_bus(group: u8, device: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![0x7E, payload.len() as u8];
    for &b in [group, device].iter().chain(payload) {
        out.push(b);
        if b == 0x7E {
            out.push(b);
        }
    }
    let sum = out.iter().fold(0x0Du8, |s, &b| s.wrapping_add(b));
    out.push(sum);
    if sum == 0x7E {
        out.push(sum);
    }
    out
}

fn text_reply(group: u8, device: u8, text: &str) -> Vec<u8> {
    let mut p = vec![1];
    p.extend(text.bytes());
    p.resize(17, 0);
    from_bus(group, device, &p)
}

#[derive(Default)]
struct Bench {
    base: &'static str,
    part: &'static str,
    rim: &'static str,
    es: &'static str,
    /// The telemetry mode, if it is answered.
    mode: Option<u8>,
    /// The addresses that answer the heartbeat.
    beats: Vec<u8>,
}

struct Rig {
    bench: Arc<Mutex<Bench>>,
    io: MockSerial,
    asked: Vec<Vec<u8>>,
    d: Wheel,
}

fn try_rig(bench: Bench, path: &str) -> Result<Rig, String> {
    let bench = Arc::new(Mutex::new(bench));
    let b = bench.clone();
    let io = MockSerial::new(move |m, _| {
        let b = b.lock().unwrap();
        let named = |group, device, text: &str| {
            if text.is_empty() {
                vec![]
            } else {
                vec![text_reply(group, device, text)]
            }
        };
        match m {
            m if m == hex(PRESENCE) && !b.rim.is_empty() => {
                vec![hex("7E 02 89 71 00 01 88")]
            }
            m if m == hex(RIM_NAME) => named(0x87, 0x71, b.rim),
            m if m == hex(ES_NAME) => named(0x87, 0x81, b.es),
            m if m == hex(BASE_NAME) => {
                // Debug text first, and the reply in two pieces.
                let mut r = named(0x87, 0x21, b.base);
                if let Some(reply) = r.first_mut() {
                    let rest = reply.split_off(5);
                    r.push(rest);
                    r.insert(0, from_bus(0x0E, 0x21, b"~boot"));
                }
                r
            }
            m if m == hex(BASE_PART) => named(0x8F, 0x31, b.part),
            m if m == hex(TELEMETRY) => b
                .mode
                .map(|v| from_bus(0xC0, 0x71, &[0x1C, 0, v]))
                .into_iter()
                .collect(),
            [0x7E, 0, 0, device, _] if b.beats.contains(device) => {
                vec![from_bus(0x80, device.rotate_left(4), &[])]
            }
            // An echo, as most rims send.
            [0x7E, _, 0x3F, 0x17, ..] => vec![hex("7E 0A BF 71 1A 00 0F 00 00 00 FF 03 00 00 F0")],
            _ => vec![],
        }
    });
    let d = Wheel::new(
        Box::new(io.clone()),
        0x0004,
        "moza_wheel:test".into(),
        path.into(),
        None,
    )?;
    let asked = io.take();
    Ok(Rig {
        bench,
        io,
        asked,
        d,
    })
}

fn rig(bench: Bench) -> Rig {
    try_rig(bench, "test").unwrap()
}

fn on_r5(rim: &'static str) -> Rig {
    rig(Bench {
        base: "R5 Black # MOT-1",
        part: "RS21-D05-MC WB",
        rim,
        mode: Some(1),
        beats: vec![RIM],
        ..Default::default()
    })
}

impl Rig {
    /// The messages since the last call, without heartbeats.
    fn sent(&self) -> Vec<Vec<u8>> {
        self.io.take().into_iter().filter(|m| m[1] != 0).collect()
    }

    /// One call by the service `ms` later.
    fn after(&mut self, ms: u64) -> DeviceResult<Vec<Vec<u8>>> {
        self.io.advance(Duration::from_millis(ms));
        self.d.keepalive()?;
        Ok(self.io.take())
    }
}

const BLACK: Rgb = Rgb::BLACK;
const GREEN: Rgb = Rgb::new(0x00, 0x90, 0x00);
const AMBER: Rgb = Rgb::new(0x90, 0x60, 0x00);
const RED: Rgb = Rgb::new(0x90, 0x00, 0x00);
const BLUE: Rgb = Rgb::new(0x00, 0x30, 0x90);

/// M8 and M9's colours.
const BAR: [Rgb; 10] = [GREEN, GREEN, GREEN, AMBER, AMBER, RED, RED, RED, BLUE, BLUE];

/// An ESSENZA has ten rev lights and no buttons.
const ESSENZA: &str = "W06";

const M8: &str = "7E 16 3F 17 19 00 00 00 90 00 01 00 90 00 02 00 90 00 03 90 60 00 04 90 60 00 AA";
const M9: &str = "7E 16 3F 17 19 00 05 90 00 00 06 90 00 00 07 90 00 00 08 00 30 90 09 00 30 90 63";
const M10: &str = "7E 0A 3F 17 1A 00 0F 00 00 00 FF 03 00 00 16";
const M11: &str = "7E 0A 3F 17 1A 00 FF 03 00 00 FF 03 00 00 09";
const M11_BLACK: &str =
    "7E 16 3F 17 19 00 00 00 00 00 01 00 00 00 02 00 00 00 03 00 00 00 04 00 00 00 1A";
const M12: &str = "7E 0A 3F 17 1A 00 00 00 00 00 FF 03 00 00 07";

#[test]
fn a_rim_is_asked_once_what_it_is() {
    let r = on_r5("KS");
    // M4, M5, M1, M2, M7; nothing else, and the drain of a second came first.
    let want: Vec<_> = [BASE_NAME, BASE_PART, PRESENCE, RIM_NAME, TELEMETRY]
        .iter()
        .map(|m| hex(m))
        .collect();
    assert_eq!(r.asked, want);
    assert_eq!(r.d.info.name, "MOZA R5 (KS)");
    let zones: Vec<_> =
        r.d.zones
            .iter()
            .map(|z| (&z.name[..], z.led_count))
            .collect();
    assert_eq!(zones, [("Rev lights", 10), ("Buttons", 10)]);
    assert_eq!(r.d.warning(), None);

    // M2's example reply.
    let mut ks = hex("7E 11 87 71 01 4B 53");
    ks.resize(21, 0);
    ks.push(0x33);
    assert_eq!(text_reply(0x87, 0x71, "KS"), ks);
}

#[test]
fn a_rev_bar_is_colours_once_and_then_bitmasks() {
    let mut r = on_r5(ESSENZA);
    r.d.start().unwrap();
    r.d.write_frame(&BAR).unwrap();
    assert_eq!(r.sent()[..2], [hex(M8), hex(M9)]);
    // The bar falls to four and comes back: dark lights keep their colours.
    let mut four = BAR;
    four[4..].fill(BLACK);
    r.d.write_frame(&four).unwrap();
    assert_eq!(r.sent(), [hex(M10)]);
    r.d.write_frame(&BAR).unwrap();
    assert_eq!(r.sent(), [hex(M11)]);
    // Dark as a whole: black, with the bits kept, so the rim's idle look stays out.
    r.d.write_frame(&[BLACK; 10]).unwrap();
    let dark = r.sent();
    assert_eq!((&dark[0], &dark[2]), (&hex(M11_BLACK), &hex(M11)));
    // Unchanged: nothing.
    r.d.write_frame(&[BLACK; 10]).unwrap();
    assert!(r.sent().is_empty());
    r.d.stop().unwrap();
    assert_eq!(r.sent(), [hex(M12)]);
    r.d.keepalive().unwrap();
    assert!(r.io.take().is_empty());
}

#[test]
fn bitmasks_keep_coming_and_colours_again_after_a_pause() {
    let mut r = on_r5(ESSENZA);
    r.d.start().unwrap();
    r.d.write_frame(&BAR).unwrap();
    r.io.take();
    let mut quiet = 0;
    let mut masks = 0;
    for _ in 0..20 {
        // The service's slowest call.
        let sent = r.after(650).unwrap();
        let sent: Vec<_> = sent.into_iter().filter(|m| m[1] != 0).collect();
        quiet += usize::from(sent.is_empty());
        assert!(sent.iter().all(|m| *m == hex(M11)));
        masks += sent.len();
    }
    assert_eq!((quiet, masks), (0, 20));
    let sent = r.after(1100).unwrap();
    let live: Vec<_> = sent.iter().filter(|m| m[1] != 0).cloned().collect();
    assert_eq!(live, [hex(M8), hex(M9), hex(M11)]);
}

#[test]
fn start_bytes_in_frames() {
    // M13: a checksum of 7E goes out twice.
    let m13 = hex("7E 06 3F 17 19 00 00 20 10 4E 7E 7E");
    assert_eq!(build(0x3F, RIM, &m13[4..10]).unwrap(), m13);
    // M14: a 7E in the bitmask too, counted once.
    let m14 = hex("7E 0A 3F 17 1A 00 7E 7E 00 00 00 FF 03 00 00 03");
    let payload = hex("1A 00 7E 00 00 00 FF 03 00 00");
    assert_eq!(build(0x3F, RIM, &payload).unwrap(), m14);
    // Both come back out of the reader, also byte by byte.
    let mut reader = Reader::default();
    let mut stream = hex("00 11 7E FF");
    stream.extend(&m13);
    stream.extend(&m14);
    let mut got = Vec::new();
    for b in &stream {
        got.extend(reader.feed(&[*b]));
    }
    assert_eq!(got.len(), 2);
    assert_eq!(got[1].payload, payload);
    // A frame cut short by the next one, and one with a wrong checksum.
    let mut stream = m14[..9].to_vec();
    stream.extend(hex(
        "7E 02 89 71 00 01 88 7E 02 89 71 00 01 87 7E 00 80 71 7C",
    ));
    let got = Reader::default().feed(&stream);
    assert_eq!(got.len(), 2, "{got:?}");
    assert!(got[0].answers(0x09, RIM, None) && got[1].answers(0x00, RIM, None));
    // Colours never hold one.
    assert_eq!(safe(Rgb::new(0x7E, 0x7D, 0x7E)), Rgb::new(0x7F, 0x7D, 0x7F));
}

#[test]
fn other_rims_windows_and_buttons() {
    // M15: KS Pro, nine of 18 lit; M16: CS Pro, all lit.
    let mut r = on_r5("W18#1");
    r.d.start().unwrap();
    assert_eq!(r.d.zones[0].led_count, 18);
    let mut f = vec![RED; 9];
    f.extend([BLACK; 9]);
    f.extend([BLACK; 10]);
    r.d.write_frame(&f).unwrap();
    assert!(
        r.sent()
            .contains(&hex("7E 0A 3F 17 1A 00 FF 01 00 00 FF FF 03 00 06"))
    );
    let mut r = on_r5("w17");
    r.d.start().unwrap();
    r.d.write_frame(&[RED; 24]).unwrap();
    assert!(
        r.sent()
            .contains(&hex("7E 0A 3F 17 1A 00 FF FF 00 00 FF FF 00 00 01"))
    );
    // M17, M18, M19: the CS V2's six buttons, with their window.
    let mut r = on_r5("CS V2.1");
    r.d.start().unwrap();
    r.d.write_frame(&[Rgb::new(0x60, 0x60, 0x60); 16]).unwrap();
    let sent = r.sent();
    assert_eq!(
        sent[3..],
        [
            hex("7E 16 3F 17 19 01 00 60 60 60 01 60 60 60 03 60 60 60 06 60 60 60 08 60 60 60 C3"),
            hex("7E 06 3F 17 19 01 09 60 60 60 2A"),
            hex("7E 0A 3F 17 1A 01 4B 03 00 00 4B 03 00 00 A2"),
        ]
    );
    // Without gaps the buttons' window is 0; a dark button is black, not off.
    let mut r = on_r5("KS");
    r.d.start().unwrap();
    r.d.write_frame(&[BLACK; 20]).unwrap();
    let last = r.sent().pop().unwrap();
    assert_eq!(last[4..14], hex("1A 01 FF 03 00 00 00 00 00 00"));
}

#[test]
fn an_es_is_a_bitmask_to_the_base() {
    let mut r = rig(Bench {
        base: "R5 Black",
        es: "ES",
        beats: vec![ES_RIM],
        ..Default::default()
    });
    assert_eq!(r.d.info.name, "MOZA R5 (ES)");
    r.d.start().unwrap();
    let mut five = [BLACK; 10];
    five[..5].fill(RED);
    r.d.write_frame(&five).unwrap();
    let m22 = hex("7E 06 41 13 FD DE 00 00 03 FF C2");
    let m23 = hex("7E 06 41 13 FD DE 00 00 00 00 C0");
    let m21 = hex("7E 06 41 13 FD DE 00 00 00 1F DF");
    // The heartbeat goes to the ES's address (M30), the lights never.
    assert_eq!(
        r.io.take(),
        [hex(ES_BEAT), m22.clone(), m23.clone(), m21.clone()]
    );
    assert_eq!(r.after(650).unwrap(), std::slice::from_ref(&m21));
    let after_a_pause = r.after(1200).unwrap();
    assert_eq!(after_a_pause[1..], [m22, m23.clone(), m21]);
    r.d.stop().unwrap();
    assert_eq!(r.io.take(), [m23]);
}

#[test]
fn an_ultras_light_bars() {
    let mut r = rig(Bench {
        base: "R16 Black # MOT-1",
        part: "RS21-D12-MC WB",
        ..Default::default()
    });
    let zones: Vec<_> =
        r.d.zones
            .iter()
            .map(|z| (&z.name[..], z.led_count))
            .collect();
    assert_eq!(zones, [("Light bar 1", 6), ("Light bar 2", 6)]);
    r.d.start().unwrap();
    let blue = Rgb::new(0, 0x50, 0x90);
    let strip = [blue, blue, blue, blue, blue, RED];
    r.d.write_frame(&[strip, strip].concat()).unwrap();
    let sent = r.sent();
    // M24, M26, M25; both bitmasks at the end.
    assert_eq!(
        sent[0],
        hex("7E 16 20 12 1A 00 00 00 50 90 01 00 50 90 02 00 50 90 03 00 50 90 04 00 50 90 57")
    );
    assert_eq!(sent[1], hex("7E 06 20 12 1A 00 05 90 00 00 72"));
    assert_eq!(
        sent[2],
        hex("7E 16 20 12 1A 01 00 00 50 90 01 00 50 90 02 00 50 90 03 00 50 90 04 00 50 90 58")
    );
    assert_eq!(sent.len(), 6);
    // Three lit: M27 and M28 back to back after the colours.
    let three = [blue, blue, blue, BLACK, BLACK, BLACK];
    r.d.write_frame(&[three, three].concat()).unwrap();
    let masks = [
        hex("7E 06 20 12 1B 00 07 00 00 00 E5"),
        hex("7E 06 20 12 1B 01 07 00 00 00 E6"),
    ];
    let sent = r.sent();
    assert_eq!(sent[sent.len() - 2..], masks);
    r.io.advance(Duration::from_millis(650));
    r.d.keepalive().unwrap();
    assert_eq!(r.sent(), masks);
    // Silence hands the bars back.
    r.d.stop().unwrap();
    assert!(r.io.take().is_empty());
}

#[test]
fn who_is_who() {
    let of = |name: &str| match rim(name) {
        Rim::Colours {
            name, rpm, buttons, ..
        } => format!("{name} {rpm}+{}", buttons.leds.len()),
        Rim::LeftAlone { name, .. } => format!("not {name}"),
        other => format!("{other:?}"),
    };
    for (says, is) in [
        ("GS V2P", "GS V2 Pro 10+10"),
        ("gs", "GS V2 Pro 10+10"),
        ("CS V2.1", "CS V2 10+6"),
        ("CS", "not CS"),
        ("CS#RS21", "not CS"),
        ("W17", "CS Pro 16+8"),
        ("W18", "KS Pro 18+10"),
        ("W20", "Mustang GTD 16+12"),
        ("W13", "FSR V2 16+10"),
        ("W06", "ESSENZA SCV12 10+0"),
        ("VGS", "Vision GS 10+8"),
        ("TSW", "TSW 10+14"),
        ("RS V2", "RS 10+10"),
        ("W11", "not Revuelto"),
        ("W05", "not Mission R"),
        ("FSR", "not FSR"),
        ("RSX", "not ESX"),
        ("ES", "not ES"),
        ("NEW", "NEW 10+0"),
    ] {
        assert_eq!(of(says), is, "{says}");
    }
    assert_eq!(es_rim("RSX"), Rim::Es { name: "ESX".into() });
    assert!(matches!(es_rim("KS"), Rim::LeftAlone { .. }));

    assert_eq!(hardware_code("RS21-D13-MC WB").as_deref(), Some("D13"));
    assert_eq!(hardware_code("RS21-D11-HW BM").as_deref(), Some("D11"));
    assert_eq!(hardware_code("RS21-D05-HW SM-C"), None);
    assert_eq!(bar_leds("R25", None), 9);
    assert_eq!(bar_leds("R16", Some("D12")), 6);
    assert_eq!(bar_leds("R21", Some("D11")), 9);
    assert_eq!(bar_leds("R21", Some("D00")), 0);
    assert_eq!(bar_leds("R5", Some("D13")), 0);
}

#[test]
fn an_unknown_rim_gets_ten_rev_lights_and_no_other_question() {
    let r = on_r5("NEW");
    assert!(!r.asked.contains(&hex(TELEMETRY)));
    assert_eq!(r.d.total_leds(), 10);
    assert!(r.d.notes.iter().any(|n| n.contains("doesn't know")));
}

#[test]
fn a_rim_that_shows_its_stored_colours_is_said_and_not_changed() {
    let mut r = rig(Bench {
        base: "R5",
        rim: "KS",
        mode: Some(2),
        beats: vec![RIM],
        ..Default::default()
    });
    assert!(r.d.warning().unwrap().contains("telemetry"));
    r.d.start().unwrap();
    r.d.write_frame(&[RED; 20]).unwrap();
    assert!(r.sent().iter().all(|m| matches!(m[4], 0x19 | 0x1A)));
}

#[test]
fn rims_that_are_left_alone_get_nothing() {
    // The FSR V1's way: no identity, but the telemetry mode is answered.
    let mut r = rig(Bench {
        base: "R9",
        mode: Some(1),
        beats: vec![RIM],
        ..Default::default()
    });
    let count = |m: &str| r.asked.iter().filter(|x| **x == hex(m)).count();
    // Each question once, and once more without an answer.
    assert_eq!(
        (count(RIM_NAME), count(ES_NAME), count(TELEMETRY)),
        (2, 2, 1)
    );
    assert_eq!(count(BASE_HARDWARE), 2);
    assert_eq!(r.d.total_leds(), 0);
    r.d.start().unwrap();
    for _ in 0..10 {
        r.d.write_frame(&[]).unwrap();
        assert!(r.after(700).unwrap().is_empty());
    }
    // The original CS says its name: only whether it is still there is asked.
    let mut r = on_r5("CS");
    assert!(!r.asked.contains(&hex(TELEMETRY)));
    r.d.start().unwrap();
    let mut sent = Vec::new();
    for _ in 0..4 {
        sent.extend(r.after(700).unwrap());
    }
    assert!(!sent.is_empty() && sent.iter().all(|m| *m == hex(BEAT)));
}

#[test]
fn an_unknown_rim_at_the_es_address_is_asked_there() {
    let mut r = rig(Bench {
        base: "R5",
        es: "NEW",
        beats: vec![ES_RIM],
        ..Default::default()
    });
    assert_eq!(r.d.total_leds(), 0);
    r.d.start().unwrap();
    // It answers, so it is never taken for one that was taken off.
    let mut sent = Vec::new();
    for _ in 0..20 {
        sent.extend(r.after(650).unwrap());
    }
    assert!(sent.len() > 5 && sent.iter().all(|m| *m == hex(ES_BEAT)));
}

#[test]
fn a_rim_taken_off_or_put_on_opens_the_base_again() {
    let mut r = on_r5("KS");
    r.d.start().unwrap();
    r.d.write_frame(&[RED; 20]).unwrap();
    for _ in 0..10 {
        r.after(650).unwrap();
    }
    r.bench.lock().unwrap().beats.clear();
    let mut beats = 0;
    let lost = loop {
        match r.after(650) {
            Ok(sent) => beats += sent.iter().filter(|m| **m == hex(BEAT)).count(),
            Err(e) => break e,
        }
        assert!(beats < 6);
    };
    assert!(matches!(lost, DeviceError::Disconnected));
    assert_eq!(beats, 3);
    assert!(r.d.lost_because().unwrap().contains("taken off"));
    // Nothing goes to the rim that isn't there.
    r.io.take();
    r.d.stop().unwrap();
    assert!(r.io.take().is_empty());

    // Without a rim both addresses are asked, and an answer opens it again.
    let bare = || Bench {
        base: "R5",
        ..Default::default()
    };
    let mut r = try_rig(bare(), "no-rim").unwrap();
    r.d.start().unwrap();
    assert_eq!(r.after(700).unwrap(), [hex(BEAT), hex(ES_BEAT)]);
    r.bench.lock().unwrap().beats.push(RIM);
    r.after(1100).unwrap();
    assert!(matches!(r.after(700), Err(DeviceError::Disconnected)));
    // A rim that then says nothing about itself is left alone, not tried forever.
    let mut again = try_rig(bare(), "no-rim").unwrap();
    again.d.start().unwrap();
    assert!(again.after(1100).unwrap().is_empty());
    assert!(!take_rim_answered("no-rim"));
}

#[test]
fn after_a_stop_the_base_is_opened_again() {
    // The PC slept, or Candela paused: another rim may be on it.
    let mut r = on_r5("KS");
    r.d.start().unwrap();
    r.d.stop().unwrap();
    assert!(matches!(r.d.start(), Err(DeviceError::Disconnected)));
    assert!(r.d.lost_because().is_some());
}

#[test]
fn something_else_on_the_port_is_left_alone() {
    let r = try_rig(Bench::default(), "silent");
    assert!(r.is_err_and(|e| e.contains("left alone")));
}

#[test]
fn a_port_that_takes_nothing_ends_in_a_disconnect() {
    let mut r = on_r5("KS");
    r.d.start().unwrap();
    r.io.fail_writes(100);
    let mut tries = 0;
    while !matches!(r.after(1100), Err(DeviceError::Disconnected)) {
        tries += 1;
        assert!(tries < 6);
    }
}

#[test]
fn nothing_forbidden_can_be_built() {
    // Section 11, row by row.
    let rows: &[(u8, u8, &str)] = &[
        // Force feedback and the motor.
        (0x29, MOTOR, "01 00 64"),
        (0x29, MOTOR, "FE 00"),
        (0x2A, MOTOR, "01"),
        (0x2A, MOTOR, "43 01"),
        (0x2A, MOTOR, "44 01"),
        (0x2C, MOTOR, "01"),
        (0x2D, MOTOR, "F5 31 00 00"),
        (0x1F, BASE, "13 01"),
        (0x1F, BASE, "4F 08 01"),
        (0x41, RIM, "FD DE 00 00 00 1F"),
        (0x41, ES_RIM, "FD DE 00 00 00 1F"),
        (0x41, 0x14, "FD DE 00 00 00 1F"),
        // Memory, resets, firmware.
        (0x0A, RIM, "00 05"),
        (0x0A, MOTOR, "00 0C"),
        (0x0E, RIM, "00"),
        (0x01, BASE, "02"),
        (0x15, RIM, "00"),
        (0x16, RIM, "00"),
        (0x17, RIM, "00"),
        (0x18, RIM, "00"),
        (0x19, RIM, "00"),
        (0x43, RIM, "00"),
        (0x42, RIM, "00"),
        (0x00, BASE, ""),
        (0x00, MOTOR, ""),
        // Stored lighting and rim settings.
        (0x3F, RIM, "1F 00 FF 00 10 10 10"),
        (0x3F, RIM, "1B 00 FF 64"),
        (0x3F, RIM, "1C 00 01"),
        (0x3F, RIM, "1D 00 02"),
        (0x3F, RIM, "20 01"),
        (0x3F, RIM, "15 00 00 10 10 10"),
        (0x3F, RIM, "14 00 0A"),
        (0x3F, RIM, "0E 00 00 10 10 10"),
        (0x3F, RIM, "0F 00 10 10 10"),
        (0x3F, RIM, "08 01"),
        (0x3F, RIM, "13 01"),
        (0x3E, RIM, "0B"),
        (0x40, RIM, "1B 00 FF"),
        (0x40, RIM, "1C 00 01"),
        // The bars' settings, and everything else on the bus.
        (0x20, BASE, "1C 01"),
        (0x20, BASE, "27 00"),
        (0x22, BASE, "1C"),
        (0x23, 0x19, "01"),
        (0x24, 0x19, "01"),
        (0x51, 0x1A, "01"),
        (0x5B, 0x1B, "01"),
        (0x46, 0x1C, "01"),
        (0xC6, 0x1C, "01"),
        (0x32, 0x14, "13 00"),
        (0x64, BASE, "01"),
        (0x2B, MOTOR, "04 00 01"),
        // Wrong forms of the live messages.
        (0x3F, RIM, "19 03 00 10 10 10"),
        (0x3F, RIM, "19 00 FF 10 10 10"),
        (0x3F, RIM, "19 00"),
        (0x3F, RIM, "19 00 00 7E 10 10"),
        (0x3F, RIM, "1A 00 0F 00"),
        (0x3F, RIM, "1A 03 0F 00 00 00 FF 03 00 00"),
        (0x41, MOTOR, "FD DE 00 00 80 1F"),
        (0x20, BASE, "1A 02 00 10 10 10"),
    ];
    for &(group, device, payload) in rows {
        assert_eq!(
            build(group, device, &hex(payload)),
            None,
            "{group:02x} {device:02x} {payload}"
        );
    }
    // Every group, device and command that can be built at all is one of section 6.
    let lengths: [usize; 6] = [0, 1, 3, 6, 10, 22];
    let mut built = HashSet::new();
    for group in 0..=255u8 {
        for device in 0..=255u8 {
            for command in 0..=255u8 {
                for n in lengths {
                    let mut p = vec![0; n];
                    if n > 0 {
                        p[0] = command;
                    }
                    if n == 6 && command == 0xFD {
                        p[1] = 0xDE;
                    }
                    if allowed(group, device, &p) {
                        built.insert((group, device, (n > 0).then_some(command)));
                    }
                }
            }
        }
    }
    let want: HashSet<_> = [
        (0x09, RIM, None),
        (0x00, RIM, None),
        (0x00, ES_RIM, None),
        (0x07, RIM, Some(0x01)),
        (0x07, ES_RIM, Some(0x01)),
        (0x07, BASE, Some(0x01)),
        (0x0F, MOTOR, Some(0x01)),
        (0x08, MOTOR, Some(0x01)),
        (0x40, RIM, Some(0x1C)),
        (0x3F, RIM, Some(0x19)),
        (0x3F, RIM, Some(0x1A)),
        (0x41, MOTOR, Some(0xFD)),
        (0x20, BASE, Some(0x1A)),
        (0x20, BASE, Some(0x1B)),
    ]
    .into();
    assert_eq!(built, want);
}

#[test]
fn only_bases_and_the_hub_are_opened() {
    let pids: HashSet<u16> = SUPPORTED.iter().map(|e| e.pid.unwrap()).collect();
    let want = [
        0x00, 0x10, 0x02, 0x12, 0x04, 0x14, 0x05, 0x15, 0x06, 0x16, 0x20,
    ];
    assert_eq!(pids, want.into());
    for pid in [0x0001, 0x0025, 0x001E, 0x1000, 0x2000] {
        let port = UsbPort {
            path: "COM5".into(),
            vid: VID,
            pid,
            serial: None,
            interface: Some(0),
        };
        assert!(open(&port).is_err());
    }
}
