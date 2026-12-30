//! The keyboard against section 13's golden packets.

use super::*;
use crate::hid_lamparray::descriptor;
use crate::hid_util::MockIo;
use crate::read_only::testing::{packet, test_info};
use candela_core::ZoneLayout;
use std::collections::BTreeSet;

const HALF_RED: Rgb = Rgb::new(0x80, 0, 0);
const HALF_BLUE: Rgb = Rgb::new(0, 0, 0x80);
/// A version text: European ("28"), firmware 21.27.
const EUROPEAN: &str = "AB028C21DEFGHIJ27";
/// The same on a US board ("16").
const US: &str = "AB016C21DEFGHIJ27";
/// The answer the reader built for [`EUROPEAN`] by section 3's rules (the answer to
/// question 5): built, not captured. Stream byte 0 is an arbitrary ED, content bytes
/// 0 and 1 are 00.
const BUILT: [[u8; 8]; 4] = [
    [0xED, 0x15, 0x00, 0x00, 0x41, 0x42, 0x30, 0x32],
    [0x38, 0x43, 0x32, 0x31, 0x44, 0x45, 0x46, 0x47],
    [0x48, 0x49, 0x4A, 0x32, 0x37, 0x00, 0xCF, 0x00],
    [0x00; 8],
];

/// A piece of an answer as a read gives it, carrying `data`.
fn piece(data: &[u8]) -> Vec<u8> {
    let mut p = vec![wire::REPORT; wire::ANSWER_DATA];
    p.extend(data);
    p.resize(wire::PIECE, 0);
    p
}

/// The piece that ends an answer.
fn ending() -> Vec<u8> {
    piece(&[])
}

/// The pieces of an answer built as [`BUILT`] is (not captured): ED, the length,
/// content bytes 00 00, `text`, 00, the checksum; then the piece that ends it.
fn answer(text: &str) -> Vec<Vec<u8>> {
    let mut stream = vec![0xED, text.len() as u8 + 4, 0x00, 0x00];
    stream.extend(text.bytes());
    stream.push(0x00);
    stream.push(wire::checksum(&stream));
    let mut pieces: Vec<Vec<u8>> = stream
        .chunks(wire::PIECE - wire::ANSWER_DATA)
        .map(piece)
        .collect();
    assert!(pieces.iter().all(|p| p[wire::ANSWER_DATA] != 0));
    pieces.push(ending());
    pieces
}

fn answers(io: &MockIo, pieces: &[Vec<u8>]) {
    for p in pieces {
        io.push_feature_reply(p.clone());
    }
}

/// A keyboard whose report 01 has room for every message the "whole" way.
fn keyboard() -> (MockIo, DasKeyboard<MockIo>) {
    let io = MockIo::new();
    (io.clone(), DasKeyboard::new(io, test_info(DRIVER), 64))
}

fn hex(h: &str) -> Vec<u8> {
    packet(h, h.split_whitespace().count())
}

/// The colour of each LED: `on` for the keys named, black for the rest.
fn colours(d: &DasKeyboard<MockIo>, on: &[(&str, Rgb)]) -> Vec<Rgb> {
    d.zones[0]
        .led_names
        .iter()
        .map(|n| on.iter().find(|k| k.0 == n).map_or(Rgb::BLACK, |k| k.1))
        .collect()
}

#[test]
fn golden_packets_whole() {
    let (io, mut d) = keyboard();
    answers(&io, &answer(EUROPEAN));
    assert_eq!(d.greet().unwrap(), EUROPEAN);
    assert_eq!(io.features(), [hex("01 EA 02 B0 58")]);
    d.use_version(EUROPEAN);
    d.write_frame(&colours(&d, &[])).unwrap();
    io.clear();
    d.write_frame(&colours(&d, &[("Esc", HALF_RED), ("Q button", HALF_BLUE)]))
        .unwrap();
    assert_eq!(
        io.features(),
        [
            hex("01 EA 08 78 08 05 01 80 00 00 16"),
            hex("01 EA 06 78 06 00 00 80 12"),
            hex("01 EA 03 78 0A 9B"),
        ]
    );
    // Nothing changed: nothing goes out; stopping says nothing.
    io.clear();
    d.write_frame(&colours(&d, &[("Esc", HALF_RED), ("Q button", HALF_BLUE)]))
        .unwrap();
    d.stop().unwrap();
    assert!(io.features().is_empty());
    assert_eq!(d.capabilities().notes, [NOTE]);
}

#[test]
fn golden_packets_in_pieces() {
    let (io, mut d) = keyboard();
    // No answer the whole way: an answer that ends at once.
    io.push_feature_reply(ending());
    answers(&io, &answer(US));
    assert_eq!(d.greet().unwrap(), US);
    assert_eq!(d.way, Way::Pieces);
    assert_eq!(
        io.features(),
        [hex("01 EA 02 B0 58"), hex("01 EA 02 B0 58 00 00 00")]
    );
    d.use_version(US);
    d.write_frame(&colours(&d, &[])).unwrap();
    io.clear();
    d.write_frame(&colours(&d, &[("Esc", HALF_RED)])).unwrap();
    assert_eq!(
        io.features(),
        [
            hex("01 EA 08 78 08 05 01 80"),
            hex("01 00 00 16 00 00 00 00"),
            hex("01 EA 03 78 0A 9B 00 00"),
        ]
    );
}

#[test]
fn the_reader_s_built_answer_reads_as_its_text() {
    let pieces: Vec<Vec<u8>> = BUILT.iter().map(|p| p.to_vec()).collect();
    assert_eq!(answer(EUROPEAN), pieces, "the helper builds answers the same way");
    let Heard::Content(c) = wire::heard(&pieces[..3]) else {
        panic!("it checks out");
    };
    assert_eq!(c.len(), 20);
    assert_eq!(wire::version_text(&c).as_deref(), Some(EUROPEAN));
    // Read from the keyboard: the ending piece is dropped.
    let (io, mut d) = keyboard();
    answers(&io, &pieces);
    assert_eq!(d.answer().unwrap(), Heard::Content(c.clone()));
    // A failed read ends it too, with what came before.
    let (io, mut d) = keyboard();
    answers(&io, &pieces[..3]);
    assert_eq!(d.answer().unwrap(), Heard::Content(c));
    // One byte short of L + 2: it doesn't check out; a length of 0 is no answer.
    let mut short = BUILT[0].to_vec();
    short[1] = 0x17;
    short[0] ^= 0x15 ^ 0x17;
    assert_eq!(wire::heard(&[short, pieces[1].clone(), pieces[2].clone()]), Heard::Garbled);
    assert_eq!(wire::heard(&[vec![0xED, 0x00, 0xED, 0, 0, 0, 0, 0]]), Heard::Nothing);
    assert_eq!(wire::heard(&[]), Heard::Nothing);
}

#[test]
fn without_a_version_text_of_17_characters_nothing_more_is_sent() {
    // An answer with a short text: not this keyboard, and no second way tried.
    let (io, mut d) = keyboard();
    answers(&io, &answer("AB028C21DEFGHIJ2"));
    assert!(d.greet().is_err());
    assert_eq!(io.features().len(), 1);
    // A broken checksum: not this keyboard either, and no switch to the other way
    // (the answer to question 5).
    let (io, mut d) = keyboard();
    let mut pieces = answer(EUROPEAN);
    pieces[0][4] ^= 1;
    answers(&io, &pieces);
    answers(&io, &answer(EUROPEAN));
    assert!(d.greet().unwrap_err().contains("doesn't check out"));
    assert_eq!(io.features().len(), 1);
    // Nothing at all: both ways.
    let (io, mut d) = keyboard();
    assert!(d.greet().unwrap_err().contains("either way"));
    assert_eq!(io.features().len(), 2);
}

#[test]
fn a_start_asks_again() {
    let (io, mut d) = keyboard();
    answers(&io, &answer(EUROPEAN));
    d.start().unwrap();
    assert_eq!(io.features(), [hex("01 EA 02 B0 58")]);
    assert!(matches!(d.start(), Err(DeviceError::Disconnected)));
    assert!(d.lost_because().is_some());
}

#[test]
fn the_version_text_gives_the_layout_and_the_firmware() {
    let (_, mut d) = keyboard();
    d.use_version(US);
    let names = |d: &DasKeyboard<MockIo>| d.zones[0].led_names.clone();
    assert_eq!(d.zones[0].led_count, 108);
    assert!(names(&d).contains(&"\\".into()));
    assert!(!names(&d).iter().any(|n| n == "#" || n == "Sleep" || n == "\\ (ISO)"));
    assert_eq!(d.info.firmware.as_deref(), Some("V21.27.0"));
    d.use_version(EUROPEAN);
    assert_eq!(d.zones[0].led_count, 110);
    for key in ["\\ (ISO)", "#", "Sleep"] {
        assert!(names(&d).contains(&key.into()), "{key}");
    }
    assert!(wire::us_board("xxx63xxxxxxxxxxxxx") && !wire::us_board("xxx61xxxxxxxxxxxxx"));
}

/// Windows fits every feature report to the interface's longest: with 8 bytes, a key's
/// message the "whole" way would lose its green, blue and checksum.
#[test]
fn a_short_report_01_takes_the_pieces_way_only() {
    let io = MockIo::new();
    io.set_feature_len(Some(8));
    let mut d = DasKeyboard::new(io.clone(), test_info(DRIVER), 64);
    assert_eq!(d.room, 7);
    answers(&io, &answer(EUROPEAN));
    assert_eq!(d.greet().unwrap(), EUROPEAN);
    assert_eq!(d.way, Way::Pieces);
    assert_eq!(io.features(), [hex("01 EA 02 B0 58 00 00 00")], "no try the whole way");
    io.clear();
    d.send(&wire::key(5, HALF_RED)).unwrap();
    assert_eq!(
        io.features(),
        [hex("01 EA 08 78 08 05 01 80"), hex("01 00 00 16 00 00 00 00")]
    );
    // A message the whole way that is longer than the report: refused, never cut.
    io.clear();
    d.way = Way::Whole;
    assert!(d.send(&wire::key(5, HALF_RED)).is_err());
    assert!(io.features().is_empty());
    d.send(wire::SHOW).unwrap();
    assert_eq!(io.features(), [hex("01 EA 03 78 0A 9B")], "5 bytes fit");
    // The descriptor alone says the same.
    assert_eq!(DasKeyboard::new(MockIo::new(), test_info(DRIVER), 9).room, 9);
    assert_eq!(wire::ways(9), &[Way::Pieces][..]);
    assert_eq!(wire::ways(7), &[Way::Pieces][..]);
    assert_eq!(wire::ways(10), &[Way::Whole, Way::Pieces][..]);
    // Too short for either way: nothing is sent.
    let io = MockIo::new();
    let mut d = DasKeyboard::new(io.clone(), test_info(DRIVER), 6);
    assert!(d.greet().is_err());
    assert!(io.features().is_empty());
}

/// A key the keyboard was sent counts as shown only once "show" went out after it.
#[test]
fn keys_count_as_shown_once_show_went_out() {
    let (io, mut d) = keyboard();
    d.use_version(EUROPEAN);
    d.write_frame(&colours(&d, &[])).unwrap();
    let two = colours(&d, &[("Esc", HALF_RED), ("Q button", HALF_BLUE)]);
    // The second key's report fails all four tries: no "show".
    io.clear();
    io.fail_features(&[false, true, true, true, true]);
    assert!(d.write_frame(&two).is_err());
    assert_eq!(io.features().len(), 5);
    assert!(!io.features().contains(&hex("01 EA 03 78 0A 9B")));
    // Both keys again, then "show".
    io.clear();
    d.write_frame(&two).unwrap();
    assert_eq!(
        io.features(),
        [
            hex("01 EA 08 78 08 05 01 80 00 00 16"),
            hex("01 EA 06 78 06 00 00 80 12"),
            hex("01 EA 03 78 0A 9B"),
        ]
    );
    // "show" itself fails: the keys go out again with the next frame.
    io.clear();
    let one = colours(&d, &[("Esc", HALF_BLUE), ("Q button", HALF_BLUE)]);
    io.fail_features(&[false, true, true, true, true]);
    assert!(d.write_frame(&one).is_err());
    io.clear();
    d.write_frame(&one).unwrap();
    assert_eq!(io.features().len(), 2, "Esc and show");
}

/// A message whose later piece still fails goes out once more, whole from its first
/// piece with its own checksum (the answer to question 7); cut off again, the
/// keyboard is given up.
#[test]
fn a_message_cut_off_after_its_first_piece_goes_once_more() {
    let pieces = [hex("01 EA 08 78 08 05 01 80"), hex("01 00 00 16 00 00 00 00")];
    let (io, mut d) = keyboard();
    d.way = Way::Pieces;
    io.fail_features(&[false, true, true, true, true]);
    d.send(&wire::key(5, HALF_RED)).unwrap();
    let sent = io.features();
    assert_eq!(sent.len(), 7, "one piece, four tries of the second, both again");
    assert_eq!(sent[5..], pieces);
    assert!(d.lost_because().is_none());
    // Cut off again, also at its first piece: given up.
    for again in [[false, true, true, true, true], [true; 5]] {
        let (io, mut d) = keyboard();
        d.way = Way::Pieces;
        let fails: Vec<bool> = [false, true, true, true, true].into_iter().chain(again).collect();
        io.fail_features(&fails);
        assert!(matches!(d.send(&wire::key(5, HALF_RED)), Err(DeviceError::Disconnected)));
        assert!(d.lost_because().unwrap().contains("cut off"));
        let sent = io.features();
        assert_eq!(sent[5], pieces[0], "once more from the first piece");
        assert_eq!(sent.len(), if again[0] { 9 } else { 10 });
    }
    // Its first piece fails: nothing of it went out, and the keyboard stays.
    let (io, mut d) = keyboard();
    d.way = Way::Pieces;
    io.fail_features(&[true; 4]);
    let e = d.send(&wire::key(5, HALF_RED)).unwrap_err();
    assert!(!matches!(e, DeviceError::Disconnected), "{e:?}");
    assert_eq!(io.features().len(), 4, "the second piece doesn't follow");
    assert!(d.lost_because().is_none());
}

#[test]
fn a_failed_report_is_repeated_up_to_three_times() {
    let (io, mut d) = keyboard();
    io.fail_features(&[true, true, true, false]);
    d.send(wire::SHOW).unwrap();
    assert_eq!(io.features().len(), 4);
    io.clear();
    io.fail_features(&[true; 4]);
    assert!(d.send(wire::SHOW).is_err());
    assert_eq!(io.features().len(), 4);
}

/// Section 11: the keyboard's own modes and every other message can't go out.
#[test]
fn nothing_else_can_go_out() {
    let (io, mut d) = keyboard();
    for first in 0..=255u8 {
        for len in [1, 2, 3, 4, 7, 9, 12] {
            let mut m = vec![0x5A; len];
            m[0] = first;
            assert!(d.send(&m).is_err(), "{first:02X} {len}");
        }
    }
    let key = |number: u8, mode: u8| vec![0xEA, 0x08, 0x78, 0x08, number, mode, 1, 2, 3];
    for mode in [0x1F, 0x08, 0x14, 0x00, 0x02] {
        assert!(d.send(&key(5, mode)).is_err(), "mode {mode:02X}");
    }
    // Numbers without a key, past the table, and the Q button's own number.
    for number in [11, 18, 119, 125, 130, 131, 255] {
        assert!(d.send(&key(number, 0x01)).is_err(), "{number}");
    }
    for m in [
        &[0xEA, 0x02, 0xB1][..],
        &[0xEA, 0x03, 0x78, 0x0B],
        &[0xEA, 0x02, 0xB0, 0x00],
        &[0xEA, 0x06, 0x78, 0x06, 1, 2],
        &[0xEA, 0x06, 0x78, 0x06, 1, 2, 3, 4],
        &[0xEA, 0x08, 0x78, 0x08, 5, 1, 2, 3],
    ] {
        assert!(d.send(m).is_err(), "{m:02X?}");
    }
    assert!(io.features().is_empty());
    // The allowed ones do go out.
    for number in [0, 7, 81, 126, 129] {
        d.send(&key(number, 0x01)).unwrap();
    }
    assert_eq!(io.features().len(), 5);
}

#[test]
fn every_key_has_a_place_and_a_number_of_its_own() {
    for (us, count) in [(true, 108), (false, 110)] {
        let (zone, leds) = board(us);
        assert_eq!((zone.led_count, leds.len()), (count, count));
        let ZoneLayout::Matrix { map, height, .. } = &zone.layout else {
            panic!("a keyboard is a matrix");
        };
        assert_eq!(*height, if us { 6 } else { 7 }, "the sleep key's row");
        assert_eq!(map.iter().flatten().count(), count, "two keys in one place");
        assert_eq!(leds.iter().collect::<BTreeSet<_>>().len(), count);
        assert_eq!(zone.led_names.iter().collect::<BTreeSet<_>>().len(), count);
        assert!(leds.iter().all(|&n| is_key(n) && usize::from(n) < NUMBERS));
        let at = |name: &str| leds[zone.led_names.iter().position(|n| n == name).unwrap()];
        assert_eq!([at("Esc"), at("Left Ctrl"), at("Q button"), at("KP -")], [5, 0, 130, 124]);
    }
    // Section 9's numbers without a key.
    for n in [11, 18, 24, 30, 42, 48, 54, 73, 74, 85, 86, 92, 97, 98, 107, 108, 113, 119, 120, 121, 125] {
        assert!(!is_key(n), "{n}");
    }
}

#[test]
fn only_the_three_keyboards_on_interface_1_are_opened() {
    assert_eq!(admit(0x24F0, 0x2037, 1).unwrap().name, "4Q");
    assert_eq!(admit(0x24F0, 0x2020, 1).unwrap().name, "5Q");
    assert_eq!(admit(0x24F0, 0x209A, 1).unwrap().name, "5QS");
    assert!(admit(0x24F0, 0x2037, 0).is_err());
    assert!(admit(0x24F0, 0x2021, 1).is_err());
    assert!(admit(0x04D9, 0x2020, 1).is_err());
    let q4 = &SUPPORTED[0];
    assert_eq!((q4.usage_page, q4.usage), (Some(0x0001), Some(0x0080)));
    assert!(SUPPORTED.iter().all(|e| e.experimental && e.interface == Some(1)));
}

/// A collection on `page` and `usage` with feature report `id`.
fn feature(page: u16, usage: u8, id: u8) -> Vec<descriptor::Field> {
    let [lo, hi] = page.to_le_bytes();
    let d = [
        0x06, lo, hi, 0x09, usage, 0xA1, 0x01, 0x85, id, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08,
        0x95, 0x07, 0x09, 0x01, 0xB1, 0x02, 0xC0,
    ];
    descriptor::parse(&d).unwrap()
}

#[test]
fn the_collection_is_the_one_with_feature_report_01() {
    assert!(fits(Q5, &feature(0xFF00, 0x01, 0x01)));
    assert!(!fits(Q5, &feature(0xFF00, 0x01, 0x02)));
    assert!(fits(Q4, &feature(0x0001, 0x80, 0x01)));
    assert!(!fits(Q4, &feature(0xFF00, 0x01, 0x01)), "the 4Q: system control only");
}
