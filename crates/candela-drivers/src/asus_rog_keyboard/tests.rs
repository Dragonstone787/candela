//! Against the golden packets of section 13 and the forbidden list of section 11.

use super::models::{MODELS, find, paired};
use super::*;
use crate::hid_util::MockIo;
use crate::read_only::testing::{Answering, packet, test_info, written};
use serde_json::json;
use std::sync::{Arc, Mutex};

const OMNI: Way = Way::Omni(asus_omni::KEYBOARD_REPORT);
const RED: Rgb = Rgb::new(255, 0, 0);
const GREEN: Rgb = Rgb::new(0, 255, 0);
const BLUE: Rgb = Rgb::new(0, 0, 255);
const OFF: Rgb = Rgb::new(0, 0, 0);

/// How the keyboard answers.
#[derive(Clone)]
struct Board {
    state: &'static str,
    layout: &'static str,
    battery: &'static str,
    block: &'static str,
    /// It sleeps or is off: `FF AA`.
    away: bool,
    silent: bool,
    no_echo: bool,
}

const US: Board = Board {
    state: "12 00 00 00 00 00 00 00 00 F1 01",
    layout: "12 12 00 00 01 11",
    battery: "12 01 00 00 00 5A 03 00 01",
    block: "40 60",
    away: false,
    silent: false,
    no_echo: false,
};

type Rule = Box<dyn FnMut(&[u8]) -> Vec<Vec<u8>> + Send>;

struct Bench {
    d: RogKeyboard<Answering<Rule>>,
    board: Arc<Mutex<Board>>,
}

impl Bench {
    fn sent(&self) -> Vec<Vec<u8>> {
        let out = self.d.port.io.mock.writes();
        self.d.port.io.mock.clear();
        out
    }

    /// What was sent except the state and battery questions.
    fn lights(&self) -> Vec<Vec<u8>> {
        let mut out = self.sent();
        out.retain(|w| w[1] != 0x12);
        out
    }

    fn set(&self, change: impl FnOnce(&mut Board)) {
        change(&mut self.board.lock().unwrap());
    }

    fn frame(&mut self, colours: &[(&str, Rgb)]) -> Vec<Rgb> {
        let names = &self.d.zones[0].led_names;
        let mut out = vec![OFF; self.d.numbers.len()];
        for (key, c) in colours {
            out[names.iter().position(|n| n == key).unwrap()] = *c;
        }
        out
    }
}

fn model(name: &str) -> &'static Model {
    MODELS.iter().find(|m| m.name == name).unwrap()
}

fn connect(name: &str, way: Way, release: u16, board: Board) -> DeviceResult<Bench> {
    let board = Arc::new(Mutex::new(board));
    let there = Arc::clone(&board);
    let rule: Rule = Box::new(move |w| {
        let b = there.lock().unwrap();
        if b.silent {
            return Vec::new();
        }
        let mut r = match (w[1], w[2]) {
            _ if b.away => packet("FF AA", 64),
            (0x12, 0x00) => packet(b.state, 64),
            (0x12, 0x12) => packet(b.layout, 64),
            (0x12, 0x01) => packet(b.battery, 64),
            (0x40, 0x60) => packet(b.block, 64),
            (0xC0, _) if b.no_echo => return Vec::new(),
            _ => w[1..].to_vec(),
        };
        if way == OMNI {
            r.insert(0, 2);
        }
        r.resize(64, 0);
        vec![r]
    });
    let io = Answering {
        mock: MockIo::new(),
        rule,
    };
    let mut port = port_for(io, model(name), way);
    let found = try_collection(&mut port)?;
    let d = RogKeyboard::open(port, found, release, test_info(DRIVER))?;
    Ok(Bench { d, board })
}

fn ready(name: &str, way: Way, board: Board) -> Bench {
    let mut b = connect(name, way, 0x0100, board).unwrap();
    b.d.start().unwrap();
    let dark = b.frame(&[]);
    b.d.write_frame(&dark).unwrap();
    b.sent();
    b
}

#[test]
fn opening_asks_for_the_state_and_the_layout_as_section_13_has_them() {
    let b = connect("ROG Strix Scope II", Way::Cable, 0, US).unwrap();
    assert_eq!(b.sent(), [written("12 00", 64), written("12 12", 64)]);
    assert_eq!((b.d.numbers.len(), b.d.is_iso()), (107, false));

    let german = Board {
        layout: "12 12 00 00 02 03",
        ..US
    };
    let b = connect("ROG Strix Scope II", Way::Cable, 0, german).unwrap();
    assert!(b.d.is_iso() && b.d.numbers.contains(&0x0C) && !b.d.numbers.contains(&0x7A));
}

#[test]
fn a_collection_that_only_pretends_isnt_the_keyboard() {
    let pretends = Board {
        state: "12 00 00 00 FA",
        ..US
    };
    for way in [Way::Cable, Way::Dongle] {
        assert!(connect("ROG Azoth", way, 0, pretends.clone()).is_err());
    }
    // By cable a keyboard must answer; over the air it may sleep.
    for (way, opens) in [(Way::Cable, false), (Way::Dongle, true), (OMNI, true)] {
        let away = Board { away: true, ..US };
        assert_eq!(connect("ROG Azoth", way, 0, away).is_ok(), opens);
        let silent = Board { silent: true, ..US };
        assert_eq!(connect("ROG Azoth", way, 0, silent).is_ok(), opens);
    }
}

#[test]
fn only_changed_keys_go_out_as_in_the_golden_packet() {
    let mut b = ready("ROG Strix Scope II", Way::Cable, US);
    let frame = b.frame(&[("Esc", RED), ("A", GREEN), ("Logo", BLUE)]);
    b.d.write_frame(&frame).unwrap();
    let sent = b.sent();
    let same = |w: &[u8]| {
        let mut leds: Vec<_> = w[5..17].chunks(4).map(<[u8]>::to_vec).collect();
        leds.sort();
        leds
    };
    let golden = written("C0 81 03 00 00 FF 00 00 13 00 FF 00 A0 00 00 FF", 64);
    // The LEDs may come in any order (section 4.1).
    assert_eq!((sent.len(), sent[0].len()), (1, 65));
    assert_eq!(same(&sent[0]), same(&golden));
    assert_eq!(
        (&sent[0][..5], &sent[0][17..]),
        (&golden[..5], &golden[17..])
    );
    b.d.write_frame(&frame).unwrap();
    assert!(b.sent().is_empty());
}

#[test]
fn a_full_message_has_fifteen_leds_and_fourteen_behind_the_omni_receiver() {
    let grey = Rgb::new(0x10, 0x20, 0x30);
    let mut b = ready("ROG Falchion", Way::Cable, US);
    // The golden packet's own fifteen keys.
    let keys = [
        "Esc",
        "Tab",
        "Caps Lock",
        "Left Shift",
        "Left Ctrl",
        "1",
        "Q",
        "A",
        "Left Win",
        "2",
        "W",
        "S",
        "Z",
        "Left Alt",
        "3",
    ];
    let frame = b.frame(&keys.map(|k| (k, grey)));
    b.d.write_frame(&frame).unwrap();
    let sent = b.sent();
    let golden = written(
        "C0 81 0F 00 00 10 20 30 01 10 20 30 02 10 20 30 03 10 20 30 04 10 20 30 08 10 20 30 \
         09 10 20 30 0A 10 20 30 0C 10 20 30 10 10 20 30 11 10 20 30 12 10 20 30 13 10 20 30 \
         14 10 20 30 18 10 20 30",
        64,
    );
    assert_eq!((sent.len(), &sent[0][..5]), (1, &golden[..5]));
    let mut leds: Vec<_> = sent[0][5..].chunks(4).collect();
    leds.sort();
    assert_eq!(leds, golden[5..].chunks(4).collect::<Vec<_>>());

    let mut b = ready("ROG Azoth", OMNI, US);
    let all = vec![grey; 81];
    b.d.write_frame(&all).unwrap();
    let counts: Vec<u8> = b.sent().iter().map(|w| w[3]).collect();
    assert_eq!(counts, [14, 14, 14, 14, 14, 11]);
    let mut frame = all;
    b.d.write_frame(&{
        frame[0] = RED;
        frame
    })
    .unwrap();
    assert_eq!(b.sent(), [packet("02 C0 81 01 00 00 FF 00 00", 64)]);
}

#[test]
fn the_five_zones_always_go_out_together() {
    let mut b = ready("TUF Gaming K5", Way::Cable, US);
    let white = Rgb::new(255, 255, 255);
    b.d.write_frame(&[RED, GREEN, BLUE, white, OFF]).unwrap();
    let golden = "C0 81 05 00 00 FF 00 00 00 00 FF 00 00 00 00 FF 00 FF FF FF 00 00 00 00";
    assert_eq!(b.sent(), [written(golden, 64)]);
    // It is never asked for its keys.
    let b = connect("TUF Gaming K1", Way::Cable, 0, US).unwrap();
    assert_eq!(b.sent(), [written("12 00", 64)]);
}

#[test]
fn the_claymore_is_taken_over_and_given_back() {
    let left = Board {
        block: "40 60 00 00 01 01",
        ..US
    };
    let mut b = connect("ROG Claymore", Way::Cable, 0x2100, left).unwrap();
    assert_eq!(b.sent(), [written("12 00", 64), written("40 60", 64)]);
    assert!(b.d.is_iso() && b.d.block == Block::Left && b.d.numbers.len() == 106);
    b.d.start().unwrap();
    assert_eq!(b.sent(), [written("41 01", 64), written("41 03", 64)]);
    let frame = b.frame(&[("KP 7", RED)]);
    b.d.write_frame(&frame).unwrap();
    assert!(b.lights().iter().all(|w| w[1] == 0xC0));
    assert!(b.d.options().iter().all(|o| o.key == OPTION_KEYS));
    b.d.show_sleep(&SleepShow::Effect("own")).unwrap();
    assert_eq!(b.sent(), [written("41 00", 64)]);
    // Colours after that take it over again.
    b.d.write_frame(&frame).unwrap();
    assert_eq!(b.lights()[0], written("41 01", 64));
    b.d.stop().unwrap();
    assert_eq!(b.sent(), [written("41 00", 64)]);
    b.d.stop().unwrap();
    assert!(b.sent().is_empty());
}

#[test]
fn a_stop_sends_nothing_or_the_one_chosen_colour() {
    for (name, golden) in [
        ("ROG Azoth", "51 2C 00 00 00 64 00 00 02 FF 80 00"),
        ("TUF Gaming K1", "51 2C 00 00 00 64 00 00 FF 80 00"),
    ] {
        let mut b = ready(name, Way::Cable, US);
        b.d.stop().unwrap();
        assert!(b.sent().is_empty());
        b.d.set_option(OPTION_EXIT_COLOUR, &json!("#ff8000"))
            .unwrap();
        b.d.set_option(OPTION_ON_EXIT, &json!(ONE_COLOUR)).unwrap();
        b.d.start().unwrap();
        // Nothing of Candela's is on it yet.
        b.d.stop().unwrap();
        assert!(b.sent().is_empty());
        let frame = b.frame(&[]);
        b.d.write_frame(&frame).unwrap();
        b.sent();
        b.d.stop().unwrap();
        assert_eq!(b.sent(), [written(golden, 64)]);
        // And at no other time.
        assert!(b.d.port.question(&packet(golden, 12)).is_err());
    }
}

#[test]
fn the_battery_is_read_where_the_keyboard_has_it() {
    let falchion = Board {
        battery: "12 01 00 00 00 00 00 00 00 00 2A",
        ..US
    };
    for (name, board, percent, charging) in [
        ("ROG Azoth", US, 90, true),
        ("ROG Falchion", falchion, 42, false),
    ] {
        let b = {
            let mut b = connect(name, Way::Dongle, 0, board).unwrap();
            b.sent();
            b.d.refresh().unwrap();
            b
        };
        assert_eq!(b.sent(), [written("12 01", 64)]);
        assert_eq!(b.d.battery(), Some(Battery { percent, charging }));
    }
    let mut b = connect("ROG Strix Scope", Way::Cable, 0, US).unwrap();
    b.sent();
    b.d.refresh().unwrap();
    assert!(b.sent().is_empty() && b.d.battery().is_none());
}

#[test]
fn a_keyboard_that_slept_gets_every_colour_again() {
    let mut b = ready("ROG Azoth", Way::Dongle, US);
    let frame = b.frame(&[("Esc", RED)]);
    b.set(|k| k.away = true);
    b.d.write_frame(&frame).unwrap();
    b.sent();
    // Left alone at first, then asked once.
    b.d.keepalive().unwrap();
    assert!(b.sent().is_empty());
    b.d.ahead += FIRST_BACKOFF;
    b.d.keepalive().unwrap();
    assert_eq!(b.sent(), [written("12 00", 64)]);
    b.set(|k| k.away = false);
    b.d.ahead += MAX_BACKOFF;
    b.d.keepalive().unwrap();
    assert_eq!(b.lights().iter().map(|w| w[3]).sum::<u8>(), 81);
}

#[test]
fn a_keyboard_opened_asleep_is_opened_again_when_its_keys_are_others() {
    let german = Board {
        layout: "12 12 00 00 02 03",
        away: true,
        ..US
    };
    let mut b = connect("ROG Azoth", Way::Dongle, 0, german).unwrap();
    b.d.start().unwrap();
    let frame = b.frame(&[]);
    b.d.write_frame(&frame).unwrap();
    b.set(|k| k.away = false);
    b.d.ahead += FIRST_BACKOFF;
    assert!(matches!(
        b.d.write_frame(&frame),
        Err(DeviceError::Disconnected)
    ));
}

#[test]
fn the_state_tells_when_the_keyboard_took_its_lighting_back() {
    let own = "12 00 00 00 00 00 00 00 00 04 02";
    let mut b = ready("ROG Strix Scope II", Way::Cable, US);
    let frame = b.frame(&[]);
    b.set(|k| k.state = own);
    b.d.ahead += LOOK_EVERY;
    b.d.write_frame(&frame).unwrap();
    assert_eq!(b.lights().iter().map(|w| w[3]).sum::<u8>(), 107);
    // One that never said it isn't believed.
    let mut b = ready("ROG Strix Scope", Way::Cable, Board { state: own, ..US });
    let frame = b.frame(&[]);
    b.d.ahead += LOOK_EVERY;
    b.d.write_frame(&frame).unwrap();
    assert_eq!(b.sent(), [written("12 00", 64)]);
}

#[test]
fn colours_without_an_echo_end_in_a_question() {
    // Silent by cable: the session ends.
    let mut b = ready("ROG Strix Scope", Way::Cable, US);
    b.set(|k| k.silent = true);
    let frame = b.frame(&[("Esc", RED)]);
    let ends = (0..MISSES).find_map(|_| b.d.write_frame(&frame).err());
    assert!(matches!(ends, Some(DeviceError::Disconnected)));
    // There, but without echoes: its colours count once it was asked.
    let mut b = ready("ROG Strix Scope", Way::Cable, US);
    b.set(|k| k.no_echo = true);
    for _ in 0..=MISSES {
        b.d.write_frame(&frame).unwrap();
    }
    b.sent();
    b.d.write_frame(&frame).unwrap();
    assert!(b.sent().is_empty());
}

#[test]
fn the_layout_can_be_chosen() {
    let mut b = connect("ROG Azoth", Way::Cable, 0, US).unwrap();
    let notes = |b: &Bench| b.d.capabilities().notes.len();
    let before = notes(&b);
    b.d.set_option(OPTION_KEYS, &json!(ISO)).unwrap();
    assert_eq!((b.d.zones[0].led_count, notes(&b)), (80, before + 1));
    assert!(b.d.set_option(OPTION_KEYS, &json!("JIS")).is_err());
    b.d.set_option(OPTION_KEYS, &json!(DETECTED)).unwrap();
    assert_eq!(b.d.zones[0].led_count, 81);
    assert!(b.d.write_frame(&[RED; 80]).is_err());
}

#[test]
fn nothing_else_can_be_sent() {
    for m in MODELS {
        let claymore = m.lights == Lights::Claymore;
        let mut b = connect(m.name, Way::Cable, 0, US).unwrap();
        b.sent();
        b.d.port.gate.last = Some(RED);
        // Every command with nothing behind it.
        for first in 0..=255u8 {
            for second in 0..=255u8 {
                let mut p = [0u8; 64];
                (p[0], p[1]) = (first, second);
                let fine = match [first, second] {
                    STATE => true,
                    LAYOUT => matches!(m.lights, Lights::Keys(..)),
                    BATTERY => m.battery.is_some(),
                    [0x40, 0x60] | [0x41, 0 | 1 | 3] => claymore,
                    _ => false,
                };
                assert_eq!(b.d.port.gate.allows(&p), fine, "{first:02x} {second:02x}");
            }
        }
        // The forbidden list, as it would be sent.
        for bad in [
            "50 55",
            "50 03",
            "51 00 00 00 02",
            "51 20 01",
            "51 18 01",
            "51 37 01",
            "51 38 01",
            "51 91",
            "51 2C 01 00 80 64 00 00 02 FF 00 00",
            "51 2C 00 00 00 64 00 00 02 00 FF 00",
            "53 01",
            "61 01",
            "63 01",
            "68 01",
            "69 01",
            "6A 01",
            "73 01",
            "C0 81 01 00 FE FF 00 00",
            "C0 81 01 01 00 FF 00 00",
            "C0 81 01 00 00 FF 00 00 01",
            "C0 81 10 00",
        ] {
            assert!(b.d.port.question(&packet(bad, 64)).is_err(), "{bad}");
        }
        assert!(b.sent().is_empty());
    }
}

#[test]
fn every_keyboard_has_its_ids_and_its_way() {
    let ids: BTreeSet<_> = SUPPORTED.iter().map(|e| e.pid.unwrap()).collect();
    assert_eq!((SUPPORTED.len(), ids.len()), (43, 43));
    assert!(SUPPORTED.iter().all(|e| e.experimental));
    for e in SUPPORTED {
        assert_eq!((e.vid, e.usage_page), (0x0B05, Some(0xFF00)));
        let pid = e.pid.unwrap();
        let interface = if [0x1945, 0x1899, asus_omni::PID].contains(&pid) {
            2
        } else {
            1
        };
        assert_eq!(e.interface, Some(interface));
        if pid != asus_omni::PID {
            assert_eq!(find(pid).unwrap().0.name, e.name);
        }
    }
    assert_eq!(find(0x193E).unwrap().1, Way::Dongle);
    assert_eq!(paired(&[0x1A68, 0x1A85]).unwrap().name, "ROG Azoth");
    assert!(paired(&[0x1A68]).is_none());
    // Section 2's LED counts, save the Flare II's (question 7).
    for (name, leds) in [
        ("ROG Strix Scope", 106),
        ("ROG Strix Scope TKL", 112),
        ("ROG Strix Scope II 96 RX Wireless", 103),
        ("ROG Strix Flare II", 104),
        ("ROG Strix Flare II Animate", 134),
        ("ROG Claymore", 88),
        ("TX98", 97),
    ] {
        let b = connect(name, Way::Cable, 0, US).unwrap();
        assert_eq!(b.d.numbers.len(), leds, "{name}");
    }
}
