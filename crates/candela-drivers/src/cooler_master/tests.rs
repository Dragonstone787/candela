//! Against the golden packets of sections 13 and 16.8 and the forbidden lists of
//! sections 11 and 16.7.

use super::*;
use crate::hid_util::MockIo;
use crate::read_only::testing::{Answering, packet, test_info, written};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

type Rule = Box<dyn FnMut(&[u8]) -> Vec<Vec<u8>> + Send>;
type Io = Answering<Rule>;

const FAMILIES: [Family; 9] = [
    Family::Argb,
    Family::Small,
    Family::Gen2,
    Family::Mouse,
    Family::Keys,
    Family::LaterKeys(Board::Mk750),
    Family::LaterKeys(Board::Sk630),
    Family::LaterKeys(Board::Sk650),
    Family::Mat,
];
const HALF_RED: Rgb = Rgb {
    r: 0x80,
    g: 0,
    b: 0,
};
const RED: Rgb = Rgb { r: 255, g: 0, b: 0 };
const GREEN: Rgb = Rgb { r: 0, g: 255, b: 0 };

fn reply(hex: &str) -> Vec<Vec<u8>> {
    vec![packet(hex, 64)]
}

/// Port 1 with three first-generation fans of 8 LEDs, port 2 with two chained parts,
/// port 4 (the mask) empty; keyboards and mice repeat what they get.
fn device(m: &[u8]) -> Vec<Vec<u8>> {
    match m[1..5] {
        [0x80, 0xB4, 1, _] => reply("80 B4 03 34 12"),
        [0x80, 0x0B, 1, 1] => reply("80 0B 03 01 01"),
        [0x80, 0x0B, 1, 2] => reply("80 0B 03 02 00"),
        [0x80, 0x06, 1, 1] => reply("80 06 03 01 03 08"),
        [0x80, 0x07, 1, 2] => reply("80 07 03 02 02 11 0C 12 18"),
        [0x80, 0x01, 2, v] => reply(&format!("80 01 03 {v:02X}")),
        [0x01, 0x02, 0, 0] => reply("01 02 00 00 31 2E 32 2E 31"),
        [0x41 | 0x44 | 0xC0, ..] => vec![m[1..].to_vec()],
        _ => Vec::new(),
    }
}

/// A keyboard whose firmware says `layout` (1 ANSI, 2 ISO, 3 Japanese) and which
/// repeats what it gets.
fn keyboard(layout: u8) -> Rule {
    Box::new(move |m| match m[1..3] {
        [0x01, 0x02] => reply(&format!("01 02 00 00 3{layout} 2E 32 2E 31")),
        [0x41 | 0xC0, _] => vec![m[1..].to_vec()],
        _ => Vec::new(),
    })
}

fn opened_with(pid: u16, rule: Rule) -> Lights<Io> {
    let io = Answering {
        mock: MockIo::new(),
        rule,
    };
    Lights::open(io, pid, test_info(DRIVER)).unwrap()
}

fn opened(pid: u16) -> Lights<Io> {
    let d = opened_with(pid, Box::new(device));
    d.wire.io.mock.clear();
    d
}

fn sent(d: &Lights<Io>) -> Vec<Vec<u8>> {
    let out = d.wire.io.mock.writes();
    d.wire.io.mock.clear();
    out
}

#[test]
fn the_argb_controllers_frames_match_the_golden_packets() {
    let mut d = opened(0x1011);
    d.start().unwrap();
    assert_eq!(sent(&d), [written("80 01 01 02", 64)]);
    d.set_zone_size(0, 2).unwrap();
    d.write_frame(&[RED, GREEN]).unwrap();
    assert_eq!(sent(&d), [written("80 07 00 02 FF 00 00 00 FF", 64)]);
    d.set_zone_size(0, 0).unwrap();
    d.set_zone_size(1, 48).unwrap();
    d.write_frame(&[HALF_RED; 48]).unwrap();
    let reds = |n| " 80 00 00".repeat(n);
    assert_eq!(
        sent(&d),
        [
            written(&format!("00 07 01 30{}", reds(20)), 64),
            written(&format!("01{}", reds(21)), 64),
            written(&format!("82{}", reds(7)), 64),
        ]
    );
    // An unchanged port gets nothing, and nothing is repeated.
    d.write_frame(&[HALF_RED; 48]).unwrap();
    d.keepalive().unwrap();
    assert!(sent(&d).is_empty());
    assert!(d.set_zone_size(1, 49).is_err());
    // No way back is known: nothing goes out.
    d.stop().unwrap();
    assert!(sent(&d).is_empty());
}

#[test]
fn the_small_controllers_frames_match_the_golden_packets() {
    let mut d = opened(0x1000);
    d.start().unwrap();
    assert_eq!(sent(&d), [written("80 10 01 00 02", 64)]);
    d.set_zone_size(0, 2).unwrap();
    d.write_frame(&[RED, GREEN]).unwrap();
    assert_eq!(sent(&d), [written("80 10 02 FF 02 FF 00 00 00 FF", 64)]);
    // A colour split over two packets: 59 colour bytes in the first.
    d.set_zone_size(0, 20).unwrap();
    d.write_frame(&[Rgb { r: 1, g: 2, b: 3 }; 20]).unwrap();
    let w = sent(&d);
    assert_eq!(w.len(), 2);
    assert_eq!((w[0][1], w[0][5], &w[0][63..]), (0, 20, &[1, 2][..]));
    assert_eq!(w[1][1..5], [0x81, 3, 0, 0]);
}

#[test]
fn a_second_generation_controller_is_looked_through_and_lit() {
    let d = opened_with(0x0173, Box::new(device));
    let w = sent(&d);
    assert_eq!(w[0], written("80 B4 01", 64));
    assert_eq!(w[1], written("80 0B 01 01", 64));
    assert_eq!(d.info.firmware.as_deref(), Some("1234"));
    let zones: Vec<(&str, usize)> = d
        .zones
        .iter()
        .map(|z| (z.name.as_str(), z.led_count))
        .collect();
    assert_eq!(
        zones,
        [("Port 1", 24), ("Port 2 part 1", 12), ("Port 2 part 2", 24)]
    );
    assert_eq!(
        d.targets,
        [
            Target::Part(1, 0),
            Target::Part(2, 0x11),
            Target::Part(2, 0x12)
        ]
    );

    let mut d = d;
    let on = written("80 01 02 01", 64);
    let black = [
        written("00 09 FF FF 3C", 64),
        written("01 09", 64),
        written("82 09", 64),
    ];
    let begun = Instant::now();
    d.start().unwrap();
    assert!(begun.elapsed() >= GEN2_SETTLE);
    let mut want = vec![on.clone()];
    want.extend(black.iter().cycle().take(6).cloned());
    want.push(on);
    want.extend(black.iter().cycle().take(15).cloned());
    assert_eq!(sent(&d), want);

    // Every part in every round, changed or not.
    d.set_zone_size(0, 60).unwrap();
    let frame = vec![HALF_RED; 96];
    d.write_frame(&frame).unwrap();
    let w = sent(&d);
    assert_eq!(w.len(), 9);
    let first = format!("00 09 01 00 3C{} 80 00", " 80 00 00".repeat(19));
    let second = format!("01 09 00{} 80", " 80 00 00".repeat(20));
    let third = format!("82 09 00 00{}", " 80 00 00".repeat(19));
    assert_eq!(w[..3], [first, second, third].map(|hex| written(&hex, 64)));
    d.keepalive().unwrap();
    assert_eq!(sent(&d), w);

    d.stop().unwrap();
    assert_eq!(sent(&d), [written("80 01 02", 64)]);
    // Nothing more until it is started again.
    d.keepalive().unwrap();
    assert!(sent(&d).is_empty());
}

#[test]
fn an_unsteady_port_is_asked_again() {
    let mut asked = 0;
    let d = opened_with(
        0x01CB,
        Box::new(move |m| {
            if m[1..4] == [0x80, 0x06, 1] {
                asked += 1;
                let n = if asked == 1 { 2 } else { 3 };
                return reply(&format!("80 06 03 01 0{n} 08"));
            }
            device(m)
        }),
    );
    assert_eq!((d.zones.len(), d.zones[0].led_count), (1, 24));
    let parts = written("80 06 01 01", 64);
    assert_eq!(sent(&d).iter().filter(|w| **w == parts).count(), 3);
}

#[test]
fn the_mouse_matches_the_golden_packets() {
    let mut d = opened(0x0169);
    d.start().unwrap();
    d.write_frame(&[RED]).unwrap();
    d.stop().unwrap();
    assert_eq!(
        sent(&d),
        [
            "44 81 02",
            "5A 81 02",
            "5A 81 03 FF",
            "5A 81 01",
            "44 81 02"
        ]
        .map(|h| written(h, 64))
    );
}

#[test]
fn a_keyboard_matches_the_golden_packets() {
    let d = opened_with(0x003C, Box::new(device));
    assert_eq!(
        sent(&d),
        ["41 02", "01 02", "41"].map(|hex| written(hex, 64))
    );
    assert_eq!(d.info.firmware.as_deref(), Some("1.2.1"));
    assert!(!d.zones[0].led_names.iter().any(|n| n == "#"));
    let mut d = d;
    d.start().unwrap();
    sent(&d);
    let mut frame = vec![Rgb::BLACK; d.total_leds()];
    let at = d.leds.iter().position(|&l| l == 0).unwrap();
    frame[at] = RED;
    d.write_frame(&frame).unwrap();
    let w = sent(&d);
    assert_eq!(w.len(), 8);
    assert_eq!(w[0], written("C0 02 00 00 FF", 64));
    assert_eq!(w[7], written("C0 02 0E", 64));
    let all = wire::keys_frame(&[HALF_RED; 128]);
    let hex = format!("C0 02 0E 00{}", " 80 00 00".repeat(16));
    assert_eq!(all[7].to_vec(), packet(&hex, 64));

    // White LEDs: the brightest colour.
    let mut d = opened(PRO_L_WHITE);
    let mut frame = vec![Rgb::BLACK; d.total_leds()];
    let at = d.leds.iter().position(|&l| l == 0).unwrap();
    frame[at] = Rgb { r: 1, g: 9, b: 3 };
    d.write_frame(&frame).unwrap();
    assert_eq!(sent(&d)[0], written("C0 02 00 00 09 09 09", 64));
}

#[test]
fn a_silent_keyboard_is_opened_afresh() {
    let mut d = opened(0x003B);
    d.wire.io.rule = Box::new(|_| Vec::new());
    // Left over from before: it doesn't count.
    d.wire.io.mock.push_reply(packet("C0 02 00", 64));
    let frame = vec![RED; d.total_leds()];
    let e = d.write_frame(&frame).unwrap_err();
    assert!(matches!(e, DeviceError::Disconnected));
    assert_eq!(sent(&d).len(), 2);
}

/// Where the LED with number `led` is in a frame.
fn at(d: &Lights<Io>, led: u8) -> usize {
    d.leds.iter().position(|&l| l == led).unwrap()
}

/// The LED numbers that one-LED messages went to.
fn one_by_one(w: &[Vec<u8>]) -> Vec<u8> {
    w.iter()
        .filter(|p| p[1..5] == [0xC0, 0x01, 0x01, 0x00])
        .map(|p| p[5])
        .collect()
}

#[test]
fn a_later_keyboard_gets_its_leds_from_128_a_few_at_a_time() {
    let d = opened_with(SK630, keyboard(2));
    assert_eq!(
        sent(&d),
        ["41 02", "01 02", "41"].map(|hex| written(hex, 64))
    );
    assert_eq!(d.info.firmware.as_deref(), Some("2.2.1"));
    assert_eq!((d.zones.len(), d.above.len()), (1, 18));
    assert_eq!(d.capabilities().keepalive_ms, Some(100));
    let mut d = d;
    d.start().unwrap();
    sent(&d);
    let mut frame = vec![Rgb::BLACK; d.total_leds()];
    frame[at(&d, 130)] = HALF_RED;
    d.write_frame(&frame).unwrap();
    let w = sent(&d);
    // The eight packets and never a ninth, then the first four from 128.
    assert_eq!(w.len(), 8 + ABOVE_EACH);
    for (i, p) in w[..8].iter().enumerate() {
        assert_eq!(p[1..5], [0xC0, 0x02, 2 * i as u8, 0]);
    }
    assert_eq!(one_by_one(&w), [129, 130, 132, 133]);
    assert_eq!(w[8], written("C0 01 01 00 81", 64));
    // Backspace: the golden packet of 16.8.
    assert_eq!(w[9], written("C0 01 01 00 82 80 00 00", 64));
    // The rest with the keepalives, then nothing.
    let mut later = Vec::new();
    for _ in 0..8 {
        d.keepalive().unwrap();
        let w = sent(&d);
        assert!(w.len() <= ABOVE_EACH);
        assert_eq!(one_by_one(&w).len(), w.len());
        later.extend(one_by_one(&w));
    }
    assert_eq!(later.len(), 18 - ABOVE_EACH);
    assert_eq!((later[0], later[13]), (134, 158));
    d.write_frame(&frame).unwrap();
    assert!(sent(&d).is_empty());
    // A change from 128: that LED alone.
    frame[at(&d, 130)] = GREEN;
    d.write_frame(&frame).unwrap();
    assert_eq!(sent(&d), [written("C0 01 01 00 82 00 FF 00", 64)]);
    // A change below: the frame alone. Esc is LED 9.
    frame[at(&d, 9)] = RED;
    d.write_frame(&frame).unwrap();
    let w = sent(&d);
    assert_eq!(w.len(), 8);
    assert_eq!(w[0][1 + 4 + 3 * 9..1 + 4 + 3 * 10], [0xFF, 0, 0]);
    // Forgotten: all of it again.
    d.forget_shown();
    d.write_frame(&frame).unwrap();
    assert_eq!(sent(&d).len(), 8 + ABOVE_EACH);
    // Given back: nothing more, not even with a keepalive.
    d.stop().unwrap();
    assert_eq!(sent(&d), [written("41", 64)]);
    d.keepalive().unwrap();
    assert!(sent(&d).is_empty());
}

#[test]
fn every_led_from_128_gets_its_turn_while_all_of_them_change() {
    let mut d = opened_with(SK650, keyboard(2));
    sent(&d);
    assert_eq!(d.above.len(), 35);
    let mut seen = std::collections::BTreeSet::new();
    // 35 LEDs, four after each frame: nine frames.
    for step in 0..9 {
        let frame = vec![Rgb::new(step + 1, 0, 0); d.total_leds()];
        d.write_frame(&frame).unwrap();
        seen.extend(one_by_one(&sent(&d)));
    }
    assert_eq!(seen.len(), 35);
    assert_eq!(seen.last(), Some(&189));
}

#[test]
fn before_the_sleep_every_led_from_128_goes_out_at_once() {
    let mut d = opened_with(SK650, keyboard(2));
    sent(&d);
    d.show_sleep(&SleepShow::Off).unwrap();
    let w = sent(&d);
    assert_eq!((w.len(), one_by_one(&w).len()), (8 + 35, 35));
}

#[test]
fn the_mk750s_light_bar_is_a_zone_of_its_own() {
    let mut d = opened_with(MK750, keyboard(2));
    sent(&d);
    let zones: Vec<(&str, usize)> = d
        .zones
        .iter()
        .map(|z| (z.name.as_str(), z.led_count))
        .collect();
    assert_eq!(zones[1], ("Light bar", 18));
    assert_eq!(d.above.len(), 11);
    // Places 1 (LED 128) and 3 (LED 126, in the last packet) red.
    let mut frame = vec![Rgb::BLACK; d.total_leds()];
    let bar = d.zones[0].led_count;
    frame[bar] = RED;
    frame[bar + 2] = RED;
    d.write_frame(&frame).unwrap();
    let w = sent(&d);
    assert_eq!(w[7][1 + 4 + 3 * 14..1 + 4 + 3 * 15], [0xFF, 0, 0]);
    assert_eq!(w[8], written("C0 01 01 00 80 FF", 64));
}

#[test]
fn a_later_keyboard_but_a_european_one_gets_one_colour() {
    let green = Rgb::new(0, 0x80, 0);
    for (pid, layout) in [(MK750, 1), (SK630, 1), (SK650, 3)] {
        let mut d = opened_with(pid, keyboard(layout));
        sent(&d);
        assert_eq!(d.total_leds(), 1);
        assert!(matches!(d.zones[0].layout, ZoneLayout::Single));
        let caps = d.capabilities();
        assert_eq!(caps.keepalive_ms, None);
        assert!(caps.notes.iter().any(|n| n == NOTE_WHOLE));
        d.start().unwrap();
        assert_eq!(sent(&d), [written("41 02", 64)]);
        d.write_frame(&[green]).unwrap();
        // The golden packet of 16.8.
        assert_eq!(sent(&d), [written("C0 00 00 00 00 80 00", 64)]);
        d.write_frame(&[green]).unwrap();
        assert!(sent(&d).is_empty());
        d.stop().unwrap();
        assert_eq!(sent(&d), [written("41", 64)]);
    }
}

/// What opening the keyboard `pid` with `rule` gives, and what went out.
fn opening(pid: u16, rule: Rule) -> (DeviceResult<Lights<Io>>, Vec<Vec<u8>>) {
    let mock = MockIo::new();
    let d = Lights::open(Answering { mock: mock.clone(), rule }, pid, test_info(DRIVER));
    (d, mock.writes())
}

fn error(d: DeviceResult<Lights<Io>>) -> DeviceError {
    match d {
        Ok(_) => panic!("opened"),
        Err(e) => e,
    }
}

/// An MK750 on firmware V1.00.13 and an SK650 answered the firmware question with
/// the refusal (`docs/research/wave1-open-questions.md`, section 4): no version
/// text, so one colour.
#[test]
fn a_refused_firmware_question_is_no_version_and_gives_one_colour() {
    let refusal = packet("FF AA 00 00 01 02", 64);
    for pid in [MK750, SK650] {
        let answer = refusal.clone();
        let rule: Rule = Box::new(move |m| match m[1..3] {
            [0x01, 0x02] => vec![answer.clone()],
            [0x41 | 0xC0, _] => vec![m[1..].to_vec()],
            _ => Vec::new(),
        });
        let mut d = opened_with(pid, rule);
        assert_eq!(
            sent(&d),
            ["41 02", "01 02", "41"].map(|hex| written(hex, 64))
        );
        assert_eq!(d.info.firmware, None);
        assert_eq!(d.total_leds(), 1);
        assert!(d.capabilities().notes.iter().any(|n| n == NOTE_WHOLE));
        d.write_frame(&[HALF_RED]).unwrap();
        assert_eq!(sent(&d), [written("C0 00 00 00 80", 64)]);
        // Never data, even to a reading that would take anything.
        let firmware = message(wire::KEYS_FIRMWARE);
        let read = d.wire.once_or_refused(&firmware, |r| Some(r.to_vec()));
        assert_eq!(read.unwrap(), None);
    }
}

/// An MK750 on firmware V1.05.02 doesn't answer: it speaks another way. Nothing
/// more goes out, and nothing is asked a second time.
#[test]
fn a_later_keyboard_that_doesnt_answer_isnt_opened() {
    for pid in [MK750, SK630, SK650] {
        let (d, w) = opening(pid, Box::new(|_| Vec::new()));
        let DeviceError::NotAnswering(why) = error(d) else { panic!() };
        assert_eq!(why, NOT_THIS_PROTOCOL);
        assert_eq!(w, [written("41 02", 64)]);
        // It takes the take-over but not the firmware question: given back.
        let (d, w) = opening(
            pid,
            Box::new(|m| match m[1] {
                0x41 => vec![m[1..].to_vec()],
                _ => Vec::new(),
            }),
        );
        assert!(matches!(error(d), DeviceError::NotAnswering(why) if why == NOT_THIS_PROTOCOL));
        assert_eq!(w, ["41 02", "01 02", "41"].map(|hex| written(hex, 64)));
    }
    // The Pro S is asked a second time, as before.
    let (d, w) = opening(0x003C, Box::new(|_| Vec::new()));
    assert!(matches!(error(d), DeviceError::Disconnected));
    assert_eq!(w, [written("41 02", 64), written("41 02", 64)]);
}

#[test]
fn a_refused_take_over_sends_nothing_more() {
    for pid in [MK750, SK650, 0x003C] {
        let (d, w) = opening(pid, Box::new(|_| reply("FF AA")));
        assert!(matches!(error(d), DeviceError::NotAnswering(why) if why == REFUSES));
        assert_eq!(w, [written("41 02", 64)]);
    }
}

/// A keyboard that answers as [`keyboard`] does, but refuses every colour message
/// while `refusing` holds.
fn refusing(layout: u8, refusing: Arc<AtomicBool>) -> Rule {
    let mut inner = keyboard(layout);
    Box::new(move |m| {
        if m[1] == 0xC0 && refusing.load(Ordering::Relaxed) {
            reply("FF AA")
        } else {
            inner(m)
        }
    })
}

#[test]
fn three_refused_frames_in_a_row_give_the_keyboard_back_for_good() {
    // Per key (ISO), and in one colour (ANSI).
    for layout in [2, 1] {
        let now = Arc::new(AtomicBool::new(true));
        let mut d = opened_with(SK630, refusing(layout, now.clone()));
        d.start().unwrap();
        sent(&d);
        let n = d.total_leds();
        let first = if layout == 2 { [0xC0, 0x02] } else { [0xC0, 0x00] };
        // A refused message ends its frame with an error.
        for _ in 0..2 {
            let e = d.write_frame(&vec![RED; n]).unwrap_err();
            assert!(matches!(e, DeviceError::Protocol(_)), "{e:?}");
            let w = sent(&d);
            assert_eq!((w.len(), &w[0][1..3]), (1, &first[..]));
        }
        // A frame that is taken starts the count again.
        now.store(false, Ordering::Relaxed);
        d.write_frame(&vec![RED; n]).unwrap();
        now.store(true, Ordering::Relaxed);
        sent(&d);
        for _ in 0..2 {
            assert!(matches!(d.write_frame(&vec![GREEN; n]), Err(DeviceError::Protocol(_))));
        }
        assert!(!d.given_back);
        sent(&d);
        let e = d.write_frame(&vec![GREEN; n]).unwrap_err();
        assert!(matches!(e, DeviceError::NotAnswering(ref why) if why == REFUSED_FRAMES));
        let w = sent(&d);
        assert_eq!((w.len(), &w[0][1..3]), (2, &first[..]));
        assert_eq!(w[1], written("41", 64));
        // Nothing more goes out.
        assert!(matches!(d.write_frame(&vec![RED; n]), Err(DeviceError::NotAnswering(_))));
        if layout == 2 {
            assert!(matches!(d.keepalive(), Err(DeviceError::NotAnswering(_))));
        }
        assert!(matches!(d.start(), Err(DeviceError::NotAnswering(_))));
        d.stop().unwrap();
        assert!(sent(&d).is_empty());
    }
}

/// Each board takes the one-LED message for its own LEDs from 128 alone: up to its
/// highest number of 16.5, not the one after it nor one it has no LED for.
#[test]
fn a_later_keyboard_takes_one_led_only_for_its_own_leds() {
    for (board, top, without) in [
        (Board::Mk750, 151, [129, 144]),
        // 162 is the SK650's Num Lock.
        (Board::Sk630, 158, [131, 162]),
        (Board::Sk650, 189, [131, 188]),
    ] {
        let family = Family::LaterKeys(board);
        let one = |led| family.allows(&wire::keys_one(led, RED));
        assert!(one(top), "{board:?} {top}");
        assert!(!one(top + 1), "{board:?} {}", top + 1);
        for led in without.into_iter().chain([127, 0, 255]) {
            assert!(!one(led), "{board:?} {led}");
        }
        // Each LED from 128 of its zones, and nothing else from 128.
        let mut d = opened_with(
            match board {
                Board::Mk750 => MK750,
                Board::Sk630 => SK630,
                _ => SK650,
            },
            keyboard(2),
        );
        sent(&d);
        let own: Vec<u8> = d.above.iter().map(|a| a.led).collect();
        assert_eq!(own.last(), Some(&top));
        for led in 128..=255u8 {
            assert_eq!(one(led), own.contains(&led), "{board:?} {led}");
        }
        d.stop().unwrap();
    }
}

#[test]
fn nothing_forbidden_can_go_out() {
    for hex in [
        "50 55",
        "54 81 01",
        "44 81 01",
        "51 00 00 00",
        "80 0B 02",
        "80 04 03",
        "80 0D 02",
        "80 01 04",
        "80 B0 02",
        "80 B1 02",
        "80 03 02",
        "80 06 02 01",
        "80 08 02",
        "80 0B 02 01",
        "80 0D 02 01",
        "80 10 02",
        "80 11 02",
        "80 B5 02",
        "80 C0 02",
        // The mice whose colours may stay (questions 4 and 5).
        "41 80",
        "51 A8 00 00 FF 00 00 FF 00 00 FF",
        "51 28 00 00 B0",
        "51 30",
        "52 28",
        // Too many LEDs, a port that isn't there, bytes after the end.
        "80 07 00 31",
        "80 07 04 01",
        "80 07 00 01 01 02 03 04",
        "00 09 03 00 3C",
        "00 09 FF FF 3C 01",
        "44 81 02 01",
        "C0 02 10",
        "C0 02 01",
        // 16.7: the custom-profile mode, its preparation and the 193-LED frame, the
        // stored profiles' register writes, L's effect and profile modes, the MM
        // mice's mode message.
        "41 05",
        "56 81",
        "56 83",
        "12",
        "12 00 01",
        "42",
        "42 01",
        "43",
        "43 01",
        "0A",
        "0A 00 01",
        "0A 02",
        "41 01",
        "41 03",
        "51 2C 00 00 B0 26 20 FF FF FF",
        "51 2B 00 00 B0 26 20 FF FF FF",
        // The later keyboards: below 128, above 189, bytes after the end, and frame
        // packets beyond the eighth (question 12).
        "C0 01 01 00 7F FF",
        "C0 01 01 00 BE FF",
        "C0 01 01 00 82 80 00 00 01",
        "C0 01 02 00 82",
        "C0 00 00 00 00 80 00 01",
        "C0 00 00 01",
        "C0 02 12",
        "C0 02 1E",
        // The mat: a status with more in it.
        "07 01",
    ] {
        let m: wire::Message = packet(hex, 64).try_into().unwrap();
        for family in FAMILIES {
            assert!(!family.allows(&m), "{family:?} {hex}");
        }
    }
    // The mat's other modes and other forms of its set message. (The first
    // controllers' frames go on with packets of any bytes after 01 or 02.)
    for hex in [
        "02 04 FF 00 00 FF",
        "03 04 FF 00 00 FF",
        "04 04 FF 00 00 FF",
        "04 FF",
        "05 04 FF 00 00 FF",
        "01 04 FF 00 00 13",
        "01 05 FF 00 00 FF",
        "00 04 FF 00 00 FF",
        "00 04 00 00 00 13",
        "01 04 FF 00 00 FF 01",
    ] {
        let m: wire::Message = packet(hex, 64).try_into().unwrap();
        for family in FAMILIES {
            if !matches!(family, Family::Argb | Family::Small) {
                assert!(!family.allows(&m), "{family:?} {hex}");
            }
        }
    }
    // The live switch of the second generation is another thing on the first.
    let m = message(wire::GEN2_LIVE_ON);
    for family in FAMILIES {
        assert_eq!(family.allows(&m), family == Family::Gen2);
    }
    // The later keyboards' messages are theirs alone, the mat's its own.
    let off = wire::mat_set(Rgb::BLACK, 0x80);
    for family in FAMILIES {
        let later = matches!(family, Family::LaterKeys(_));
        assert_eq!(family.allows(&wire::keys_whole(GREEN)), later);
        // Backspace of the SK630 and SK650; the MK750 has no LED 130.
        let sk = matches!(family, Family::LaterKeys(Board::Sk630 | Board::Sk650));
        assert_eq!(family.allows(&wire::keys_one(130, RED)), sk);
        assert_eq!(family.allows(&off), family == Family::Mat);
        if !matches!(family, Family::Argb | Family::Small) {
            assert_eq!(
                family.allows(&wire::mat_set(RED, 0x80)),
                family == Family::Mat
            );
        }
    }
    // Commands (80 and 40 to 5A, and the first bytes of 16.7 and the mat's and
    // keyboards' messages) of all kinds: only the described ones pass.
    for family in FAMILIES {
        for first in (0x40..=0x5A).chain([0x07, 0x0A, 0x12, 0x80, 0xC0]) {
            for command in 0..=255u8 {
                for third in 0..=5u8 {
                    let m = message(&[first, command, third]);
                    let keys = first == 0x41 && [0, 2].contains(&command) && third == 0
                        || first == 0xC0 && command == 2 && [0, 2, 4].contains(&third);
                    let good = match family {
                        Family::Gen2 => {
                            m == message(wire::GEN2_LIVE_OFF) || m == message(&[0x80, 0xB4, 1])
                        }
                        Family::Mouse => {
                            [0x5A, 0x44].contains(&first)
                                && command == 0x81
                                && (third == 2 || first == 0x5A && (1..=3).contains(&third))
                        }
                        Family::Keys => keys,
                        // With one colour for all: black.
                        Family::LaterKeys(_) => keys || [first, command, third] == [0xC0, 0, 0],
                        Family::Mat => [first, command, third] == [0x07, 0, 0],
                        _ => false,
                    };
                    assert_eq!(family.allows(&m), good, "{family:?} {:02X?}", &m[..3]);
                }
            }
        }
    }
    let mut d = opened(0x1011);
    let save: wire::Message = packet("50 55", 64).try_into().unwrap();
    assert!(d.wire.send(&save).is_err());
    assert!(sent(&d).is_empty());
}

#[test]
fn firmware_without_live_colours_is_left_alone() {
    let ok = |f, s: &str| live_firmware(f, Some(s)).is_ok();
    assert!(!ok(Family::Argb, "A201804091608"));
    assert!(!ok(Family::Argb, "A202011171238"));
    assert!(ok(Family::Argb, "A202105291658"));
    assert!(ok(Family::Argb, "A202301010000"));
    assert!(ok(Family::Small, "A202104052336"));
    assert!(!ok(Family::Small, "A202104052335"));
    for odd in ["", "202105291658", "A2021052916", "A20210529165x"] {
        assert!(!ok(Family::Argb, odd), "{odd}");
    }
    assert!(live_firmware(Family::Argb, None).is_err());
    assert!(live_firmware(Family::Keys, None).is_ok());
    // Plain words, never the serial number as the program holds it.
    for serial in [None, Some("X1")] {
        let why = live_firmware(Family::Argb, serial).unwrap_err();
        assert!(!why.contains("None") && !why.contains("Some(") && !why.contains("X1"), "{why}");
    }
}

#[test]
fn only_the_described_devices_are_in_the_table() {
    for d in SUPPORTED {
        assert!(family(d.pid.unwrap()).is_some() && d.experimental);
    }
    // The MK750 joined the opened ones (16.4); the others of the old list stay alone
    // with their reasons. This driver never opens them (another one may: the
    // monitors have a description of their own).
    for &(pid, why) in LEFT_ALONE {
        assert!(family(pid).is_none(), "{pid:04x}: {why}");
        assert!(!SUPPORTED.iter().any(|d| d.pid == Some(pid)), "{pid:04x}");
    }
    // Every keyboard and mouse id the description names is in one of the two.
    for pid in [
        0x0101, 0x0141, 0x0165, 0x0065, 0x0097, 0x0069, 0x0067, 0x008F, 0x0159, 0x0157, 0x014B,
        0x0149, 0x0089, 0x008D, 0x015D, 0x01AB, 0x009F, 0x0147, 0x0145, 0x007F, 0x014F, 0x016D,
        0x0183, 0x01EE, 0x01F2, 0x016F, 0x01C3, 0x0105, 0x0107, 0x0109,
    ] {
        let listed = SUPPORTED.iter().any(|d| d.pid == Some(pid));
        let alone = LEFT_ALONE.iter().any(|&(p, _)| p == pid);
        assert!(listed != alone, "{pid:04x}");
    }
    let later: Vec<Option<Family>> = [MK750, SK630, SK650].map(family).to_vec();
    let boards = [Board::Mk750, Board::Sk630, Board::Sk650];
    assert_eq!(later, boards.map(|b| Some(Family::LaterKeys(b))));
    let mats = SUPPORTED.iter().filter(|d| family(d.pid.unwrap()) == Some(Family::Mat));
    assert!(mats.map(|d| (d.interface, d.usage_page)).eq([(None, Some(0xFF00)); 3]));
}

#[test]
fn a_device_with_other_reports_is_left_alone() {
    let desc = |n: u8| {
        vec![
            0x06, 0x00, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08,
            0x95, n, 0x09, 0x01, 0x81, 0x02, 0x09, 0x01, 0x91, 0x02, 0xC0,
        ]
    };
    assert!(check_descriptor(&desc(64)).is_ok());
    assert!(check_descriptor(&desc(8)).is_err());
}
