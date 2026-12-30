//! Against the golden packets of section 13 and the forbidden list of section 11.

use super::models::MODELS;
use super::*;
use crate::hid_util::MockIo;
use crate::read_only::testing::{Answering, packet, test_info, written};
use std::sync::{Arc, Mutex};

const OMNI: Way = Way::Omni(asus_omni::MOUSE_REPORT);

const RED: Rgb = Rgb { r: 255, g: 0, b: 0 };
const GREEN: Rgb = Rgb { r: 0, g: 255, b: 0 };
const BLUE: Rgb = Rgb { r: 0, g: 0, b: 255 };

/// Section 13's Gladius II: every zone breathing, brightness 4, in its own colour.
const OWN_OLD: &str = "12 03 00 00 01 04 FF 00 00 01 04 00 FF 00 01 04 00 00 FF 00 00 00 05";

/// A mouse that answers like a real one: it keeps what is written.
struct Mouse {
    old: bool,
    zones: [Lighting; 3],
    /// What it says to `12 07`.
    battery: &'static str,
    /// It sleeps, or is off: silent by cable, `FF AA` over the air.
    away: bool,
    silent: bool,
    /// It takes colours without an echo.
    no_echo: bool,
}

impl Mouse {
    fn answer(&mut self, p: &[u8]) -> Option<Vec<u8>> {
        if self.silent {
            return None;
        }
        if self.away {
            return Some(vec![0xFF, 0xAA, 0]);
        }
        let mut r = vec![p[0], p[1], p[2], 0];
        match (p[0], p[1]) {
            (0x12, 0x00) => r.extend(b"0123"),
            (0x12, 0x03) if self.old => {
                for l in self.zones {
                    r.extend(&l[..5]);
                }
                let l = self.zones[0];
                r.extend([0, l[5], l[6], l[7]]);
            }
            (0x12, 0x03) => {
                let l = self.zones[usize::from(p[2])];
                r.extend([l[0], l[1], l[2], l[3], l[4], 0, l[5], l[6], l[7]]);
            }
            (0x12, 0x07) => return Some(packet(self.battery, 64)),
            (0x51, 0x28) => {
                let l = [p[4], p[5], p[6], p[7], p[8], p[9], p[10], p[11]];
                match p[2] {
                    3 => self.zones = [l; 3],
                    z => self.zones[usize::from(z)] = l,
                }
                if self.no_echo {
                    return None;
                }
            }
            _ => {}
        }
        Some(r)
    }
}

type Rule = Box<dyn FnMut(&[u8]) -> Vec<Vec<u8>> + Send>;
type Tested = Older<Answering<Rule>>;

struct Bench {
    d: Tested,
    mouse: Arc<Mutex<Mouse>>,
    now: Arc<Mutex<Instant>>,
}

impl Bench {
    fn sent(&self) -> Vec<Vec<u8>> {
        let out = self.d.port.io.mock.writes();
        self.d.port.io.mock.clear();
        out
    }

    fn after(&self, d: Duration) {
        *self.now.lock().unwrap() += d;
    }
}

fn model(name: &str) -> &'static Model {
    MODELS.iter().find(|m| m.name == name).unwrap()
}

fn mouse(m: &Model) -> Arc<Mutex<Mouse>> {
    let old = m.brightest == 4;
    let zones = if old {
        [
            [1, 4, 255, 0, 0, 0, 0, 5],
            [1, 4, 0, 255, 0, 0, 0, 5],
            [1, 4, 0, 0, 255, 0, 0, 5],
        ]
    } else {
        [[0, 100, 0x10, 0x20, 0x30, 0, 0, 0]; 3]
    };
    Arc::new(Mutex::new(Mouse {
        old,
        zones,
        battery: "12 07 00 00 03",
        away: false,
        silent: false,
        no_echo: false,
    }))
}

fn connect(m: &'static Model, way: Way, mouse: &Arc<Mutex<Mouse>>) -> DeviceResult<Bench> {
    let there = Arc::clone(mouse);
    let rule: Rule = Box::new(move |w| {
        let answer = there.lock().unwrap().answer(&w[1..]);
        let framed = |mut r: Vec<u8>| {
            if way == OMNI {
                r.insert(0, 3);
            }
            r.resize(64, 0);
            r
        };
        answer.map(framed).into_iter().collect()
    });
    let io = Answering {
        mock: MockIo::new(),
        rule,
    };
    let mut d = Older::open(io, m, way, test_info(DRIVER))?;
    let now = Arc::new(Mutex::new(Instant::now()));
    d.port.gap = Duration::ZERO;
    d.clock = Clock(Some(Arc::clone(&now)));
    d.port.io.mock.clear();
    Ok(Bench {
        d,
        mouse: Arc::clone(mouse),
        now,
    })
}

fn bench(name: &str, way: Way) -> Bench {
    let m = model(name);
    connect(m, way, &mouse(m)).unwrap()
}

fn started(name: &str, way: Way) -> Bench {
    let mut b = bench(name, way);
    b.d.start().unwrap();
    b.sent();
    b
}

fn cable(hex: &str) -> Vec<u8> {
    written(hex, 64)
}

#[test]
fn a_gladius_ii_shows_each_zone_and_gets_its_own_lighting_back() {
    let mut b = bench("ROG Gladius II", Way::Cable);
    let names: Vec<&str> = b.d.zones().iter().map(|z| z.name.as_str()).collect();
    assert_eq!(names, ["Logo", "Scroll wheel", "Underglow"]);
    assert_eq!(b.d.info().firmware.as_deref(), Some("0123"));
    // The mouse on the bench says what the example reply of section 13 says.
    let told = b
        .mouse
        .lock()
        .unwrap()
        .answer(&packet("12 03 00", 64))
        .unwrap();
    assert_eq!(packet(OWN_OLD, 64)[..told.len()], told);

    b.d.start().unwrap();
    assert_eq!(b.sent(), [cable("12 03 00")], "one question for all zones");
    b.d.write_frame(&[RED, GREEN, BLUE]).unwrap();
    assert_eq!(
        b.sent(),
        [
            cable("51 28 00 00 00 04 FF 00 00 00 00 00"),
            cable("51 28 01 00 00 04 00 FF 00 00 00 00"),
            cable("51 28 02 00 00 04 00 00 FF 00 00 00"),
        ]
    );
    // Only what changed; nothing for the same frame; one message for one colour.
    b.d.write_frame(&[GREEN, GREEN, BLUE]).unwrap();
    assert_eq!(b.sent(), [cable("51 28 00 00 00 04 00 FF 00")]);
    b.d.write_frame(&[GREEN, GREEN, BLUE]).unwrap();
    assert!(b.sent().is_empty());
    b.d.write_frame(&[BLUE; 3]).unwrap();
    assert_eq!(b.sent(), [cable("51 28 03 00 00 04 00 00 FF 00 00 00")]);

    b.d.stop().unwrap();
    assert_eq!(
        b.sent(),
        [
            cable("51 28 00 00 01 04 FF 00 00 00 00 05"),
            cable("51 28 01 00 01 04 00 FF 00 00 00 05"),
            cable("51 28 02 00 01 04 00 00 FF 00 00 05"),
            cable("12 03 00"),
        ]
    );
    assert!(!b.d.coloured);
    b.d.stop().unwrap();
    assert!(b.sent().is_empty(), "nothing left to hand back");
}

#[test]
fn a_strix_impact_never_gets_the_zone_for_all() {
    let mut b = started("ROG Strix Impact", Way::Cable);
    b.d.write_frame(&[RED]).unwrap();
    assert_eq!(b.sent(), [cable("51 28 00 00 00 04 FF 00 00 00 00 00")]);
    // Nor a mouse whose zones the sources disagree about.
    let mut b = started("ROG Gladius III Wireless AimPoint", Way::Cable);
    b.d.write_frame(&[RED]).unwrap();
    assert_eq!(b.sent()[0], cable("51 28 00 00 00 64 FF 00 00"));
}

#[test]
fn a_gladius_iii_is_asked_zone_by_zone() {
    let mut b = bench("ROG Gladius III", Way::Cable);
    b.d.start().unwrap();
    assert_eq!(
        b.sent(),
        [cable("12 03 00"), cable("12 03 01"), cable("12 03 02")]
    );
    let orange = Rgb {
        r: 255,
        g: 128,
        b: 0,
    };
    b.d.write_frame(&[orange; 3]).unwrap();
    assert_eq!(b.sent(), [cable("51 28 03 00 00 64 FF 80 00 00 00 00")]);
    b.d.stop().unwrap();
    assert_eq!(b.sent()[1], cable("51 28 01 00 00 64 10 20 30 00 00 00"));
}

#[test]
fn a_chakram_x_gets_nine_leds_in_two_messages() {
    let mut b = started("ROG Chakram X", Way::Cable);
    let sizes: Vec<(&str, usize)> =
        b.d.zones()
            .iter()
            .map(|z| (z.name.as_str(), z.led_count))
            .collect();
    assert_eq!(sizes, [("Underglow", 7), ("Logo", 1), ("Scroll wheel", 1)]);
    let glow = Rgb {
        r: 0xF0,
        g: 0x10,
        b: 0x08,
    };
    let mut frame = [glow; 9];
    frame[7] = GREEN;
    frame[8] = BLUE;
    b.d.write_frame(&frame).unwrap();
    let sent = b.sent();
    assert_eq!(
        sent[..2],
        [
            cable("51 29 05 00 00 F0 10 08 F0 10 08 F0 10 08 F0 10 08 F0 10 08"),
            cable("51 29 04 00 05 F0 10 08 F0 10 08 00 FF 00 00 00 FF"),
        ]
    );
    // One changed LED: every LED again, as each frame has them all.
    frame[8] = RED;
    b.d.write_frame(&frame).unwrap();
    assert_eq!(b.sent().len(), 2);
    b.d.stop().unwrap();
    assert_eq!(b.sent()[0], cable("51 28 00 00 00 64 10 20 30"));
}

#[test]
fn behind_the_omni_receiver_the_report_id_is_3() {
    let mut b = started("ROG Keris Wireless AimPoint", OMNI);
    b.d.write_frame(&[RED]).unwrap();
    assert_eq!(
        b.sent()[0],
        packet("03 51 28 03 00 00 64 FF 00 00 00 00 00", 64)
    );
}

#[test]
fn the_battery_is_read_once_a_minute() {
    let mut b = started("ROG Chakram", Way::Dongle);
    assert!((b.d.capabilities().output.max_fps().unwrap() - 8.33).abs() < 0.01);
    b.d.write_frame(&[RED; 3]).unwrap();
    assert_eq!(b.sent()[1], cable("12 07"));
    let level = |percent, charging| Some(Battery { percent, charging });
    assert_eq!(b.d.battery(), level(75, false));
    b.d.keepalive().unwrap();
    assert_eq!(b.sent(), [cable("51 28 03 00 00 04 FF 00 00")]);
    b.after(BATTERY_EVERY);
    b.mouse.lock().unwrap().battery = "12 07 00 00 04 00 00 00 00 01";
    b.d.keepalive().unwrap();
    assert_eq!(b.sent().len(), 2);
    assert_eq!(b.d.battery(), level(100, true));
    let mut b = started("ROG Gladius III Wireless", Way::Dongle);
    b.d.refresh().unwrap();
    assert_eq!(b.d.battery(), level(3, false), "percent as it is");
    // A mouse without a battery isn't asked.
    let mut b = started("ROG Gladius II", Way::Cable);
    b.d.write_frame(&[RED; 3]).unwrap();
    assert_eq!(b.sent().len(), 1);
}

#[test]
fn a_sleeping_mouse_gets_no_colour_before_it_told_its_lighting() {
    let mut b = bench("ROG Pugio II", Way::Dongle);
    b.mouse.lock().unwrap().away = true;
    b.d.start().unwrap();
    b.d.write_frame(&[RED; 3]).unwrap();
    assert_eq!(
        b.sent(),
        [cable("12 03 00")],
        "left alone until the next look"
    );
    b.after(FIRST_BACKOFF);
    b.d.keepalive().unwrap();
    assert_eq!(b.sent(), [cable("12 03 00")]);
    b.mouse.lock().unwrap().away = false;
    b.after(FIRST_BACKOFF);
    b.d.keepalive().unwrap();
    assert!(b.sent().is_empty(), "the wait doubled");
    b.after(FIRST_BACKOFF);
    b.d.keepalive().unwrap();
    assert_eq!(
        b.sent()[..2],
        [cable("12 03 00"), cable("51 28 03 00 00 04 FF 00 00")]
    );
    // Asleep again: every colour goes out once it is back.
    b.d.write_frame(&[RED, GREEN, BLUE]).unwrap();
    b.mouse.lock().unwrap().away = true;
    b.d.write_frame(&[RED, GREEN, RED]).unwrap();
    b.sent();
    b.mouse.lock().unwrap().away = false;
    b.after(FIRST_BACKOFF);
    b.d.write_frame(&[RED, GREEN, RED]).unwrap();
    assert_eq!(b.sent().len(), 3);
}

#[test]
fn led_colours_go_out_again_only_once_the_mouse_answers() {
    let mut b = started("ROG Spatha X", Way::Dongle);
    b.d.write_frame(&[RED; 5]).unwrap();
    b.mouse.lock().unwrap().away = true;
    b.d.write_frame(&[BLUE; 5]).unwrap();
    b.sent();
    b.after(FIRST_BACKOFF);
    b.d.keepalive().unwrap();
    assert_eq!(b.sent(), [cable("12 00")]);
    b.mouse.lock().unwrap().away = false;
    b.after(MAX_BACKOFF);
    b.d.keepalive().unwrap();
    assert_eq!(b.sent()[1][..6], [0, 0x51, 0x29, 5, 0, 0]);
    assert!(b.d.asleep.is_none());
}

#[test]
fn a_silent_mouse_on_its_cable_ends_the_session() {
    let m = model("ROG Keris");
    let there = mouse(m);
    there.lock().unwrap().silent = true;
    assert!(connect(m, Way::Cable, &there).is_err());
    assert!(connect(m, Way::Dongle, &there).is_ok(), "it may sleep");

    let mut b = started("ROG Keris", Way::Cable);
    b.mouse.lock().unwrap().no_echo = true;
    // A colour without an echo doesn't count as shown.
    b.d.write_frame(&[RED; 2]).unwrap();
    b.d.write_frame(&[RED; 2]).unwrap();
    assert_eq!(b.sent().len(), 2);
    let end = (0..CABLE_MISSES).find_map(|_| b.d.write_frame(&[RED; 2]).err());
    assert!(matches!(end, Some(DeviceError::Disconnected)));

    let mut b = bench("ROG Keris", Way::Cable);
    b.mouse.lock().unwrap().away = true;
    assert!(matches!(b.d.start(), Err(DeviceError::Protocol(_))));
    b.mouse.lock().unwrap().silent = true;
    assert!(matches!(b.d.start(), Err(DeviceError::Disconnected)));
}

#[test]
fn a_reply_in_another_form_keeps_every_colour_away() {
    let mut b = bench("ROG Keris", Way::Cable);
    b.mouse.lock().unwrap().zones[1][1] = 100;
    assert!(matches!(b.d.start(), Err(DeviceError::Protocol(_))));
    assert_eq!(b.sent(), [cable("12 03 00")]);
    // Where the last three bytes aren't what section 4.3 guesses, zeros go back.
    let mut b = bench("ROG Keris", Way::Cable);
    b.mouse.lock().unwrap().zones[0][6] = 9;
    b.d.start().unwrap();
    assert_eq!(
        b.d.port.gate.own.as_ref().unwrap()[0],
        Some([1, 4, 255, 0, 0, 0, 0, 0])
    );
}

#[test]
fn after_a_crash_candelas_colour_isnt_taken_for_the_mouses() {
    let m = model("ROG Gladius III");
    let there = mouse(m);
    let mut b = connect(m, Way::Cable, &there).unwrap();
    b.d.start().unwrap();
    b.d.write_frame(&[RED; 3]).unwrap();
    // Killed here; the next session finds what was kept.
    let kept = b.d.kept.clone();
    let mut b = connect(m, Way::Cable, &there).unwrap();
    b.d.kept = kept.clone();
    b.d.start().unwrap();
    b.d.stop().unwrap();
    assert_eq!(
        there.lock().unwrap().zones,
        [[0, 100, 0x10, 0x20, 0x30, 0, 0, 0]; 3]
    );
    assert_eq!(kept.kept::<Kept>(&b.d.kept_key()), None);

    // A stop that couldn't hand it back: the next start doesn't read Candela's colour.
    b.d.start().unwrap();
    b.d.write_frame(&[RED; 3]).unwrap();
    there.lock().unwrap().away = true;
    b.d.stop().unwrap();
    there.lock().unwrap().away = false;
    b.sent();
    b.d.start().unwrap();
    assert!(b.sent().is_empty());
    b.d.stop().unwrap();
    assert_eq!(there.lock().unwrap().zones[2][2], 0x10);
}

#[test]
fn nothing_but_live_colours_and_questions_can_go_out() {
    for m in MODELS {
        let allowed = |p: &[u8], m: &Model, own: &[Option<Lighting>]| {
            allowed(packet(&hex(p), 64).as_slice().try_into().unwrap(), m, own)
        };
        let own: Vec<Option<Lighting>> = vec![Some([1, m.brightest, 9, 8, 7, 0, 0, 5]); 3];
        for a in 0..=255u8 {
            for b in 0..=255u8 {
                let ok = allowed(&[a, b], m, &own);
                let question = a == 0x12 && (b == 0 || b == 3 || b == 7 && m.battery.is_some());
                // `51 28` alone sets zone 0 to brightness 0, `51 29` no LED.
                assert_eq!(ok, question, "{}: {a:02X} {b:02X}", m.name);
            }
        }
        for forbidden in [
            &[0x50, 0x03][..],
            &[0x50, 0x02, 1],
            &[0x51, 0x31, 4, 0, 3],
            &[0x51, 0x35, 0xFF, 0, 0xFF, 1],
            &[0x51, 0x37, 0, 0, 1],
            &[0x51, 0x21, 1],
            &[0x51, 0x44, 1],
            &[0x73, 1],
            // Another effect than the mouse's own, a dock, too bright, bytes behind.
            &[0x51, 0x28, 0, 0, 2, 4, 9, 8, 7],
            &[0x51, 0x28, 4, 0, 0, m.brightest, 1, 2, 3],
            &[0x51, 0x28, 0, 0, 0, 101, 1, 2, 3],
            &[0x51, 0x28, 0, 0, 0, m.brightest, 1, 2, 3, 0, 0, 0, 1],
            &[0x51, 0x29, 6, 0, 0],
            &[0x51, 0x29, 5, 0, 5, 1],
        ] {
            assert!(
                !allowed(forbidden, m, &own),
                "{}: {}",
                m.name,
                hex(forbidden)
            );
        }
        let all = live(ZONE_ALL, m, RED);
        assert_eq!(allowed(&all, m, &own), m.together, "{}", m.name);
        assert!(allowed(&back(m.zones[0], own[0].unwrap()), m, &own));
        assert!(!allowed(&back(m.zones[0], own[0].unwrap()), m, &[]));
    }
    // Not even asked for directly.
    let mut b = bench("ROG Gladius II", Way::Cable);
    assert!(b.d.port.question(&[0x50, 0x03]).is_err());
    assert!(b.sent().is_empty());
}

#[test]
fn versions_are_text_or_decimal_bytes() {
    let at = |i: usize, v: &[u8]| {
        let mut p = [0u8; 64];
        p[i..i + v.len()].copy_from_slice(v);
        p
    };
    let text = |p, way| firmware(&p, way);
    assert_eq!(text(at(4, b"0205"), Way::Cable).as_deref(), Some("0205"));
    assert_eq!(text(at(14, b"0205"), Way::Dongle).as_deref(), Some("0205"));
    assert_eq!(
        text(at(4, &[0x03, 0x02, 0x01]), Way::Cable).as_deref(),
        Some("1.02.03")
    );
    assert_eq!(text(at(4, &[0xFA, 0x02, 0x01]), Way::Cable), None);
    assert_eq!(text([0; 64], OMNI), None);
}
