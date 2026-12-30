//! Against the golden packets of section 13 of the description, and what the driver
//! never sends.

use super::messages::{BMP_LEN, ORIGINAL_BMP_LEN, ORIGINAL_PICTURE, PICTURE};
use super::*;
use crate::transport::mock::MockBus;
use candela_drivers::hid_util::MockIo;
use std::sync::atomic::{AtomicUsize, Ordering};

const ORIGINAL: u16 = 0x0060;
const MK2: u16 = 0x0080;
const XL: u16 = 0x006C;
const MINI: u16 = 0x0063;
const NEO: u16 = 0x009A;
const PLUS: u16 = 0x0084;
const PLUS_XL: u16 = 0x00C6;
const FAMILIES: [u16; 7] = [ORIGINAL, MK2, XL, MINI, NEO, PLUS, PLUS_XL];

fn model(pid: u16) -> &'static Model {
    models::model(pid).unwrap()
}

/// `head`, then zeros up to `len`.
fn padded(head: &[u8], len: usize) -> Vec<u8> {
    let mut r = head.to_vec();
    r.resize(len, 0);
    r
}

/// A report of `head`, then the file's bytes in `part`, then zeros.
fn picture(head: &[u8], file: &[u8], part: std::ops::Range<usize>) -> Vec<u8> {
    let mut r = head.to_vec();
    r.extend_from_slice(&file[part]);
    r.resize(PICTURE, 0);
    r
}

/// Bytes that never are 00, so a wrong length or offset shows.
fn file(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i % 251) as u8 + 1).collect()
}

/// Lets a whole picture through a fresh gate.
fn pass(pid: u16, reports: &[Vec<u8>]) {
    let mut gate = Gate::new(model(pid));
    for r in reports {
        gate.picture(r).unwrap();
    }
    // It is complete: the next one may start.
    gate.picture(&reports[0]).unwrap();
}

/// A deck whose handle fails on demand: `left` writes go well, then each fails.
#[derive(Clone)]
struct Flaky {
    io: MockIo,
    left: Arc<AtomicUsize>,
}

impl HidIo for Flaky {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        if self.left.load(Ordering::SeqCst) == 0 {
            return Err(DeviceError::Timeout);
        }
        self.left.fetch_sub(1, Ordering::SeqCst);
        self.io.write(data)
    }
    fn read_timeout(&mut self, buf: &mut [u8], ms: i32) -> DeviceResult<usize> {
        self.io.read_timeout(buf, ms)
    }
    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        self.io.send_feature_report(data)
    }
    fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        self.io.get_feature_report(buf)
    }
}

struct Rig {
    deck: StreamDeck,
    io: MockIo,
    left: Arc<AtomicUsize>,
    opened: Arc<AtomicUsize>,
    clock: Arc<dyn Clock>,
}

impl Rig {
    fn new(pid: u16) -> Self {
        let model = model(pid);
        let io = MockIo::new();
        let left = Arc::new(AtomicUsize::new(usize::MAX));
        let opened = Arc::new(AtomicUsize::new(0));
        let clock = MockBus::new().clock();
        let (handle, count) = (
            Flaky {
                io: io.clone(),
                left: Arc::clone(&left),
            },
            Arc::clone(&opened),
        );
        let info = LcdInfo {
            id: "elgato_stream_deck:test".into(),
            name: "Stream Deck".into(),
            vendor: "Elgato".into(),
            driver: DRIVER.into(),
            location: "test".into(),
            serial: None,
            firmware: None,
            width: model.panel.0,
            height: model.panel.1,
            shape: LcdShape::Rectangle,
        };
        let opener = move || {
            count.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(handle.clone()) as Box<dyn HidIo>)
        };
        Self {
            deck: StreamDeck::new(info, model, Box::new(opener), Arc::clone(&clock)),
            io,
            left,
            opened,
            clock,
        }
    }

    fn started(pid: u16) -> Self {
        let mut rig = Self::new(pid);
        rig.deck.start().unwrap();
        rig
    }

    fn frame(&self, rgba: [u8; 4]) -> Frame {
        let (w, h) = self.deck.model.panel;
        solid(w, h, rgba)
    }

    /// The keys (or targets) drawn since the last look, one entry per whole picture.
    fn drawn(&self) -> Vec<(u8, u8)> {
        let one = self.deck.model.generation != Generation::Two;
        let out = self
            .io
            .writes()
            .iter()
            .filter(|r| match (one, r[1]) {
                (true, _) => r[4] == 1,
                (false, messages::TO_STRIP) => r[10] == 1,
                (false, _) => r[3] == 1,
            })
            .map(|r| if one { (r[1], r[5]) } else { (r[1], r[2]) })
            .collect();
        self.io.clear();
        out
    }
}

fn solid(w: u32, h: u32, rgba: [u8; 4]) -> Frame {
    Frame::from_rgba(w, h, rgba.repeat((w * h) as usize)).unwrap()
}

/// `frame` with `area` in one colour.
fn painted(frame: &Frame, area: Area, rgba: [u8; 4]) -> Frame {
    let w = frame.width();
    let mut px = frame.rgba().to_vec();
    for y in area.y..area.y + area.h {
        for x in area.x..area.x + area.w {
            let at = ((y * w + x) * 4) as usize;
            px[at..at + 4].copy_from_slice(&rgba);
        }
    }
    Frame::from_rgba(w, frame.height(), px).unwrap()
}

const RED: [u8; 4] = [220, 20, 20, 255];
const BLUE: [u8; 4] = [20, 20, 220, 255];

/* ───────────────────────── The golden packets ───────────────────────── */

#[test]
fn g1_g2_g5_settings_of_generation_two() {
    let g1 = padded(&[0x03, 0x08, 0x32], 32);
    let g2 = padded(&[0x03, 0x02], 32);
    let g5 = padded(&[0x03, 0x06, 0x08, 0x20, 0x60, 0xFF], 32);
    assert_eq!(messages::brightness(Generation::Two, 50), g1);
    assert_eq!(messages::own_picture(Generation::Two), g2);
    assert_eq!(messages::point_colour(0, [0x20, 0x60, 0xFF]), g5);
    let neo = Gate::new(model(NEO));
    for r in [&g1, &g2, &g5] {
        neo.setting(r).unwrap();
    }
    assert!(Gate::new(model(MK2)).setting(&g5).is_err(), "Neo only");
}

#[test]
fn g3_g4_fills_are_not_used_and_refused() {
    let g3 = padded(&[0x03, 0x05], 32);
    let g4 = padded(&[0x03, 0x06, 0x09, 0x00, 0xA0, 0xA0], 32);
    assert!(Gate::new(model(MK2)).setting(&g3).is_err());
    assert!(Gate::new(model(MK2)).setting(&g4).is_err());
}

#[test]
fn g6_g7_key_pictures() {
    let f = file(2500);
    let g6 = vec![
        picture(&[0x02, 0x07, 0, 0, 0xF8, 0x03, 0, 0], &f, 0..1016),
        picture(&[0x02, 0x07, 0, 0, 0xF8, 0x03, 1, 0], &f, 1016..2032),
        picture(&[0x02, 0x07, 0, 1, 0xD4, 0x01, 2, 0], &f, 2032..2500),
    ];
    assert_eq!(messages::key_picture(0, &f), g6);
    pass(MK2, &g6);
    let f = file(900);
    let g7 = vec![picture(
        &[0x02, 0x07, 0x1F, 1, 0x84, 0x03, 0, 0],
        &f,
        0..900,
    )];
    assert_eq!(messages::key_picture(31, &f), g7);
    pass(XL, &g7);
}

#[test]
fn g8_g9_touch_strips() {
    let f = file(2100);
    let head = |last, piece, l0, l1| {
        [
            0x02, 0x0C, 0, 0, 0, 0, 0x20, 0x03, 0x64, 0, last, piece, 0, l0, l1, 0,
        ]
    };
    let g8 = vec![
        picture(&head(0, 0, 0xF0, 0x03), &f, 0..1008),
        picture(&head(0, 1, 0xF0, 0x03), &f, 1008..2016),
        picture(&head(1, 2, 0x54, 0x00), &f, 2016..2100),
    ];
    assert_eq!(messages::strip_picture((800, 100), &f), g8);
    pass(PLUS, &g8);

    let Extra::Strip { named, .. } = model(PLUS_XL).extra else {
        panic!("a + XL has a strip");
    };
    let sent = messages::strip_picture(named, &f);
    let g9 = [
        0x02, 0x0C, 0, 0, 0, 0, 0xB0, 0x04, 0x64, 0, 0, 0, 0, 0xF0, 0x03, 0,
    ];
    assert_eq!(sent[0][..16], g9);
    pass(PLUS_XL, &sent);
    // The other form of G9 isn't used, so it can't go out.
    assert!(
        Gate::new(model(PLUS_XL))
            .picture(&messages::strip_picture((100, 1200), &f)[0])
            .is_err()
    );
}

#[test]
fn g10_info_bar() {
    let f = file(1500);
    let g10 = vec![
        picture(&[0x02, 0x0B, 0, 0, 0xF8, 0x03, 0, 0], &f, 0..1016),
        picture(&[0x02, 0x0B, 0, 1, 0xE4, 0x01, 1, 0], &f, 1016..1500),
    ];
    assert_eq!(messages::info_bar_picture(&f), g10);
    pass(NEO, &g10);
    assert!(Gate::new(model(PLUS)).picture(&g10[0]).is_err(), "Neo only");
}

#[test]
fn g11_g12_settings_of_generation_one() {
    let g11 = padded(&[0x05, 0x55, 0xAA, 0xD1, 0x01, 0x1E], 17);
    let g12 = padded(&[0x0B, 0x63, 0x00], 17);
    assert_eq!(messages::brightness(Generation::One, 30), g11);
    assert_eq!(messages::own_picture(Generation::One), g12);
    let gate = Gate::new(model(MINI));
    gate.setting(&g11).unwrap();
    gate.setting(&g12).unwrap();
}

#[test]
fn g13_mini_key_picture() {
    let bmp = messages::bmp(&solid(80, 80, RED));
    assert_eq!(bmp.len(), 19254);
    let sent = messages::bmp_picture(0, &bmp);
    assert_eq!(sent.len(), 20);
    #[rustfmt::skip]
    let first: [u8; 70] = [
        0x02, 0x01, 0, 0, 0, 0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0x42, 0x4D, 0x36, 0x4B, 0, 0, 0, 0, 0, 0, 0x36, 0, 0, 0, 0x28, 0,
        0, 0, 0x50, 0, 0, 0, 0x50, 0, 0, 0, 0x01, 0, 0x18, 0, 0, 0,
        0, 0, 0, 0x4B, 0, 0, 0x13, 0x0B, 0, 0, 0x13, 0x0B, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0,
    ];
    assert_eq!(sent[0], picture(&first, &bmp, 54..1008));
    for (i, r) in sent.iter().enumerate().take(19).skip(1) {
        let head = padded(&[0x02, 0x01, i as u8, 0, 0, 0x01], 16);
        assert_eq!(*r, picture(&head, &bmp, i * 1008..(i + 1) * 1008));
    }
    let head = padded(&[0x02, 0x01, 0x13, 0, 0x01, 0x01], 16);
    assert_eq!(sent[19], picture(&head, &bmp, 19152..19254));
    pass(MINI, &sent);
}

#[test]
fn g17_g18_serial_and_firmware_of_generation_two() {
    let mut rig = Rig::new(MK2);
    rig.io
        .push_feature_reply(padded(b"\x06\x0CA12B34C56D78", 32));
    rig.io
        .push_feature_reply(padded(b"\x05\x0C\x11\x22\x33\x441.00.012", 32));
    rig.deck.start().unwrap();
    assert_eq!(rig.deck.info().serial.as_deref(), Some("A12B34C56D78"));
    assert_eq!(rig.deck.info().firmware.as_deref(), Some("1.00.012"));
    assert!(rig.io.writes().is_empty() && rig.io.features().is_empty());
}

#[test]
fn g19_serial_of_a_mini_also_at_the_shorter_length() {
    let g19 = padded(b"\x03\0\0\0\0BL19K2A01234", 32);
    let mut rig = Rig::new(MINI);
    rig.io.push_feature_reply(g19.clone());
    rig.deck.start().unwrap();
    assert_eq!(rig.deck.info().serial.as_deref(), Some("BL19K2A01234"));
    assert_eq!(rig.deck.info().firmware, None, "no answer: still driven");

    // The 32-byte read fails (here: an answer to something else), the 17-byte one
    // gives the same text.
    let mut rig = Rig::new(MINI);
    rig.io.push_feature_reply(vec![0x09; 32]);
    rig.io.push_feature_reply(g19[..17].to_vec());
    rig.deck.start().unwrap();
    assert_eq!(rig.deck.info().serial.as_deref(), Some("BL19K2A01234"));
}

/// G20: the first model's top-left key all blue, through the messages and through the
/// driver.
#[test]
fn g20_the_first_models_key_picture() {
    #[rustfmt::skip]
    let head: [u8; 70] = [
        0x02, 0x01, 0x01, 0x00, 0x00, 0x05, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0x42, 0x4D, 0xF6, 0x3C, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x36, 0x00, 0x00, 0x00, 0x28, 0x00,
        0x00, 0x00, 0x48, 0x00, 0x00, 0x00, 0x48, 0x00, 0x00, 0x00, 0x01, 0x00, 0x18, 0x00, 0x00, 0x00,
        0x00, 0x00, 0xC0, 0x3C, 0x00, 0x00, 0xC4, 0x0E, 0x00, 0x00, 0xC4, 0x0E, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    let blue_pixels = |n: usize| [0xFFu8, 0x00, 0x00].repeat(n);
    let mut piece_1 = head.to_vec();
    piece_1.extend(blue_pixels(7749 / 3));
    assert_eq!(piece_1.len(), 7819);
    piece_1.resize(8191, 0);
    let mut piece_2 = padded(&[0x02, 0x01, 0x02, 0x00, 0x01, 0x05], 16);
    piece_2.extend(blue_pixels(7803 / 3));
    assert_eq!(piece_2.len(), 7819);
    piece_2.resize(8191, 0);
    let g20 = vec![piece_1, piece_2];

    // Row 0, column 0 is wire key 4.
    assert_eq!(model(ORIGINAL).wire_key(0), 4);
    let bmp = messages::original_bmp(&solid(72, 72, [0, 0, 255, 255]));
    assert_eq!(bmp.len(), ORIGINAL_BMP_LEN);
    assert_eq!(messages::original_picture(4, &bmp), g20);
    pass(ORIGINAL, &g20);

    let mut rig = Rig::started(ORIGINAL);
    let frame = painted(&rig.frame(RED), rig.deck.model.key_area(0), [0, 0, 255, 255]);
    rig.deck.show_frame(&frame).unwrap();
    let sent: Vec<Vec<u8>> = rig.io.writes().into_iter().filter(|r| r[5] == 5).collect();
    assert_eq!(sent, g20);
    assert_eq!(rig.drawn().len(), 15);
}

/// Part 4.7: file row r, column c is the upright pixel at x = 71 − c, y = r; the keys
/// are counted from the right of each row.
#[test]
fn the_first_models_pixels_and_keys() {
    let at = |x, y| {
        let px = Area { x, y, w: 1, h: 1 };
        let bmp = messages::original_bmp(&painted(&solid(72, 72, RED), px, BLUE));
        bmp.chunks(3).skip(18).position(|p| p == [220, 20, 20]).unwrap()
    };
    // As (file row, file column).
    let place = |x, y| (at(x, y) / 72, at(x, y) % 72);
    assert_eq!(place(71, 0), (0, 0));
    assert_eq!(place(0, 0), (0, 71));
    assert_eq!(place(0, 71), (71, 71));
    assert_eq!(place(10, 35), (35, 61));
    let m = model(ORIGINAL);
    let wire: Vec<usize> = (0..15).map(|k| m.wire_key(k)).collect();
    assert_eq!(wire, [4, 3, 2, 1, 0, 9, 8, 7, 6, 5, 14, 13, 12, 11, 10]);
    // The others keep the key's own number.
    assert!((0..15).all(|k| model(MK2).wire_key(k) == k && model(MINI).wire_key(k % 6) == k % 6));
}

#[test]
fn the_first_model_takes_only_whole_pictures_in_order() {
    let file = messages::original_bmp(&solid(72, 72, RED));
    let sent = messages::original_picture(14, &file);
    assert_eq!(sent.len(), 2);
    assert!(sent.iter().all(|r| r.len() == ORIGINAL_PICTURE));
    let mut gate = Gate::new(model(ORIGINAL));
    assert!(gate.picture(&sent[1]).is_err(), "no start");
    gate.picture(&sent[0]).unwrap();
    assert!(gate.setting(&messages::own_picture(Generation::Original)).is_err(), "mid-picture");
    assert!(gate.read(messages::SERIAL_ONE, 17).is_err(), "mid-picture");
    assert!(gate.picture(&messages::original_picture(13, &file)[1]).is_err(), "another key's");
    gate.picture(&sent[1]).unwrap();
    gate.setting(&messages::own_picture(Generation::Original)).unwrap();

    let change = |piece: usize, at: usize, to: u8| {
        let mut gate = Gate::new(model(ORIGINAL));
        if piece == 1 {
            gate.picture(&sent[0]).unwrap();
        }
        let mut r = sent[piece].clone();
        r[at] = to;
        gate.picture(&r)
    };
    assert!(change(0, 0, 0x02).is_ok() && change(1, 0, 0x02).is_ok());
    for (piece, at, to, why) in [
        (0, 2, 0, "pieces count from 1"),
        (0, 2, 3, "only two pieces"),
        (0, 4, 1, "shown with the first piece"),
        (1, 4, 0, "uploaded without being shown"),
        (0, 5, 0, "no key 0"),
        (0, 5, 16, "only 15 keys"),
        (0, 3, 1, "unused byte"),
        (0, 9, 1, "unused byte"),
        (0, 16 + 18, 0x50, "not 72 wide"),
        (0, 7819, 1, "something after the data"),
        (1, 8190, 1, "something after the data"),
        (0, 1, 0x07, "a generation 2 key picture"),
    ] {
        assert!(change(piece, at, to).is_err(), "{why}");
    }
    let short = &sent[0][..1024];
    assert!(Gate::new(model(ORIGINAL)).picture(short).is_err(), "a 1024-byte report");
    // A 6-key family's picture isn't one.
    let mini = messages::bmp_picture(0, &messages::bmp(&solid(80, 80, RED)));
    assert!(Gate::new(model(ORIGINAL)).picture(&mini[0]).is_err());
}

#[test]
fn the_first_model_reads_and_sets_17_bytes() {
    let mut rig = Rig::new(ORIGINAL);
    rig.io.push_feature_reply(padded(b"\x03\0\0\0\0AL12H1A01234", 17));
    rig.io.push_feature_reply(padded(b"\x04\x00\x00\x00\x001.0.170133", 17));
    rig.deck.start().unwrap();
    assert_eq!(rig.deck.info().serial.as_deref(), Some("AL12H1A01234"));
    assert_eq!(rig.deck.info().firmware.as_deref(), Some("1.0.170133"));
    rig.deck.set_brightness(30).unwrap();
    rig.deck.stop().unwrap();
    assert_eq!(
        rig.io.features(),
        [
            padded(&[0x05, 0x55, 0xAA, 0xD1, 0x01, 30], 17),
            padded(&[0x0B, 0x63, 0x00], 17),
        ]
    );
    assert!(rig.deck.capabilities().notes.iter().any(|n| n.contains("2017")));
    assert!(!Rig::new(MK2).deck.capabilities().notes.iter().any(|n| n.contains("2017")));
}

#[test]
fn the_notes_say_which_parts_can_be_hotkeys() {
    let says = |pid| Rig::new(pid).deck.capabilities().notes.into_iter().find(|n| n.contains("Keybinds")).unwrap_or_default();
    assert_eq!(says(MK2), "The keys can be hotkeys on the Keybinds page.");
    for plus in [PLUS, PLUS_XL] {
        assert!(says(plus).starts_with("The keys and dials") && says(plus).contains("touch strip can't"));
    }
    assert!(says(NEO).contains("two touch points"));
    assert!(SUPPORTED.iter().all(|e| !says(e.pid).is_empty()), "every model");
}

/// Part 4.7: its own picture 50 ms after the last key's, so no key lands on top.
#[test]
fn the_first_model_shows_its_own_picture_only_after_a_pause() {
    for (pid, pause) in [(ORIGINAL, ORIGINAL_HAND_BACK), (MK2, Duration::ZERO)] {
        let mut rig = Rig::started(pid);
        rig.deck.show_frame(&rig.frame(RED)).unwrap();
        let begun = rig.clock.now();
        rig.deck.stop().unwrap();
        // The pause, and the 1 ms after each setting.
        assert_eq!(rig.clock.now() - begun, pause + AFTER_SETTING, "{pid:04x}");
    }
}

/* ───────────────────────── What can't go out ───────────────────────── */

/// Every report id and command on every family, with every third byte for the report
/// ids the decks know: only the settings of section 6 pass.
#[test]
fn no_other_setting_passes() {
    let ids = [0x03, 0x05, 0x0B];
    for pid in FAMILIES {
        let gate = Gate::new(model(pid));
        let one = pid == MINI || pid == ORIGINAL;
        for len in [17, 32] {
            let mut r = vec![0u8; len];
            for a in 0..=255u8 {
                for b in 0..=255u8 {
                    for c in 0..=if ids.contains(&a) { 255u8 } else { 0 } {
                        r[..3].copy_from_slice(&[a, b, c]);
                        let known = if one {
                            len == 17 && (a, b, c) == (0x0B, 0x63, 0)
                        } else {
                            len == 32
                                && match (a, b) {
                                    (0x03, 0x02) => c == 0,
                                    (0x03, 0x08) => c <= 100,
                                    (0x03, 0x06) => pid == NEO && (c == 8 || c == 9),
                                    _ => false,
                                }
                        };
                        if gate.setting(&r).is_ok() != known {
                            panic!("{pid:04x}: {a:02X} {b:02X} {c:02X} ({len} bytes)");
                        }
                    }
                }
            }
        }
    }
}

/// Section 11, row by row, and the longer settings with one byte changed.
#[test]
fn forbidden_settings_are_refused() {
    for r in [
        &[0x0B, 0x63, 0x02, 0x00][..], // stores a slice of the boot logo
        &[0x0B, 0x63, 0x02, 0x05],
        &[0x0B, 0x63, 0x00, 0x01],
        &[0x0B, 0xA2, 0, 0, 0, 0],
        &[0x0B, 0xA2, 0x10, 0x0E, 0, 0],
        &[0x05, 0x55, 0xAA, 0xD1, 0x01, 101],
        &[0x05, 0x55, 0xAA, 0xD1, 0x02, 30],
        &[0x05, 0x55, 0xAA, 0xD1, 0x01, 30, 1],
        &[0x03, 0x02],
        &[0x03, 0x08, 50],
    ] {
        for pid in [MINI, ORIGINAL] {
            for len in [17, 32] {
                assert!(Gate::new(model(pid)).setting(&padded(r, len)).is_err(), "{r:02X?}");
            }
        }
    }
    for pid in [MK2, XL, NEO, PLUS, PLUS_XL] {
        let gate = Gate::new(model(pid));
        for r in [
            &[0x03, 0x0D, 0, 0, 0, 0][..], // the sleep timer
            &[0x03, 0x0D, 0x10, 0x0E, 0, 0],
            &[0x03, 0x13, 0],
            &[0x03, 0x13, 1],
            &[0x03, 0x24, 0],
            &[0x03, 0x27, 0],
            &[0x03, 0x05],
            &[0x03, 0x06, 0, 1, 2, 3],
            &[0x03, 0x06, 0x0A, 1, 2, 3],
            &[0x03, 0x08, 101],
            &[0x03, 0x08, 50, 1],
            &[0x03, 0x02, 0, 1],
            &[0x0B, 0x63, 0],
        ] {
            assert!(gate.setting(&padded(r, 32)).is_err(), "{r:02X?}");
        }
        assert!(gate.setting(&[]).is_err());
        assert!(gate.setting(&[0x03, 0x02]).is_err(), "too short");
    }
}

/// Every report id and target byte, on every family, with otherwise good reports.
#[test]
fn no_other_picture_passes() {
    for pid in FAMILIES {
        let m = model(pid);
        let bmp = messages::bmp(&solid(80, 80, RED));
        let original = messages::original_bmp(&solid(72, 72, RED));
        let f = file(3000);
        let reports = [
            messages::key_picture(0, &f).remove(0),
            messages::key_picture(0, &f[..500]).remove(0),
            messages::strip_picture((800, 100), &f).remove(0),
            messages::strip_picture((1200, 100), &f).remove(0),
            messages::bmp_picture(0, &bmp).remove(0),
            messages::original_picture(0, &original).remove(0),
            padded(&[0x02], PICTURE),
            padded(&[0x02], ORIGINAL_PICTURE),
        ];
        for good in &reports {
            for id in 0..=255u8 {
                for target in 0..=255u8 {
                    let mut r = good.clone();
                    (r[0], r[1]) = (id, target);
                    if Gate::new(m).picture(&r).is_err() {
                        continue;
                    }
                    assert_eq!(id, 0x02);
                    let listed = match (m.generation, target) {
                        (Generation::One | Generation::Original, 0x01) => r[5] == 1,
                        (Generation::Two, 0x07) => true,
                        (Generation::Two, 0x0B) => pid == NEO,
                        (Generation::Two, 0x0C) => pid == PLUS || pid == PLUS_XL,
                        _ => false,
                    };
                    assert!(listed, "{pid:04x}: 02 {target:02X}");
                }
            }
        }
        // Only the keys there are.
        for key in 0..=255u8 {
            let r = match m.generation {
                Generation::Two => messages::key_picture(key, &f).remove(0),
                Generation::One if key < 255 => messages::bmp_picture(key, &bmp).remove(0),
                Generation::Original if key < 255 => {
                    messages::original_picture(key, &original).remove(0)
                }
                Generation::One | Generation::Original => continue,
            };
            let there = usize::from(key) < m.keys();
            assert_eq!(
                Gate::new(m).picture(&r).is_ok(),
                there,
                "{pid:04x} key {key}"
            );
        }
    }
}

#[test]
fn pieces_go_in_order_and_whole() {
    let f = file(2500);
    let (a, b) = (messages::key_picture(3, &f), messages::key_picture(4, &f));
    let at_second = || {
        let mut gate = Gate::new(model(MK2));
        gate.picture(&a[0]).unwrap();
        gate
    };
    assert!(Gate::new(model(MK2)).picture(&a[1]).is_err(), "no start");
    assert!(at_second().picture(&a[0]).is_err(), "again from the start");
    assert!(at_second().picture(&a[2]).is_err(), "a gap");
    assert!(at_second().picture(&b[1]).is_err(), "another key's");
    // Nothing else goes out mid-picture, and a refusal changes nothing.
    let mut gate = at_second();
    assert!(
        gate.setting(&messages::own_picture(Generation::Two))
            .is_err()
    );
    assert!(
        gate.setting(&messages::brightness(Generation::Two, 5))
            .is_err()
    );
    assert!(gate.read(messages::SERIAL_TWO, 32).is_err());
    gate.picture(&a[1]).unwrap();
    gate.picture(&a[2]).unwrap();
    gate.setting(&messages::own_picture(Generation::Two))
        .unwrap();
    // After a failed write the next picture starts afresh.
    let mut gate = at_second();
    gate.broken_off();
    gate.picture(&b[0]).unwrap();

    let change = |report: &[u8], at: usize, to: u8| {
        let mut r = report.to_vec();
        r[at] = to;
        Gate::new(model(MK2)).picture(&r)
    };
    let short = &messages::key_picture(0, &f[..900])[0];
    assert!(change(short, 3, 1).is_ok());
    assert!(change(short, 3, 2).is_err(), "an unknown mark");
    assert!(
        change(short, 3, 0).is_err(),
        "a short piece that isn't the last"
    );
    assert!(change(short, 1023, 1).is_err(), "something after the data");
    assert!(change(short, 5, 0x04).is_err(), "longer than a report");
    let empty = padded(&[0x02, 0x07, 0, 1], PICTURE);
    assert!(Gate::new(model(MK2)).picture(&empty).is_err());
    assert!(Gate::new(model(MK2)).picture(&short[..1023]).is_err());
}

#[test]
fn a_mini_picture_is_always_shown_and_only_a_picture() {
    let sent = messages::bmp_picture(2, &messages::bmp(&solid(80, 80, RED)));
    let mut gate = Gate::new(model(MINI));
    for r in &sent[..19] {
        gate.picture(r).unwrap();
    }
    // Uploaded without being shown: what comes before storing a logo slice.
    let mut hidden = sent[19].clone();
    hidden[4] = 0;
    assert!(gate.picture(&hidden).is_err());
    assert!(
        gate.setting(&messages::own_picture(Generation::One))
            .is_err()
    );
    gate.picture(&sent[19]).unwrap();
    // Nor shown early, nor anything but an 80×80 BMP.
    for (at, to) in [(4, 1), (3, 1), (9, 1), (16, 0x43), (34, 0x48)] {
        let mut r = sent[0].clone();
        r[at] = to;
        assert!(Gate::new(model(MINI)).picture(&r).is_err(), "byte {at}");
    }
}

#[test]
fn only_the_serial_and_the_firmware_are_read() {
    for pid in FAMILIES {
        let gate = Gate::new(model(pid));
        for id in 0..=255u8 {
            for len in 0..=64 {
                let known = if pid == MINI {
                    [0x03, 0x04, 0xA1].contains(&id) && (len == 17 || len == 32)
                } else if pid == ORIGINAL {
                    [0x03, 0x04].contains(&id) && len == 17
                } else {
                    (id == 0x05 || id == 0x06) && len == 32
                };
                assert_eq!(gate.read(id, len).is_ok(), known, "{id:02X} {len}");
            }
        }
    }
}

/* ───────────────────────── The driver ───────────────────────── */

#[test]
fn a_listed_deck_is_not_even_opened() {
    let mut rig = Rig::new(MK2);
    // What the service calls on a screen it only lists, and more.
    rig.deck.info();
    rig.deck.capabilities();
    rig.deck.options();
    rig.deck.set_brightness(40).unwrap();
    rig.deck.keepalive().unwrap();
    rig.deck.stop().unwrap();
    assert!(rig.deck.show_frame(&rig.frame(RED)).is_err());
    assert!(rig.deck.set_mode(&LcdMode::Live).is_err());
    assert_eq!(rig.opened.load(Ordering::SeqCst), 0);
    assert!(rig.io.sequence().is_empty());
    drop(rig.deck);
    assert_eq!(rig.opened.load(Ordering::SeqCst), 0);
}

#[test]
fn starting_changes_nothing_on_the_deck() {
    for pid in FAMILIES {
        let mut rig = Rig::started(pid);
        rig.deck.set_mode(&LcdMode::Live).unwrap();
        assert_eq!(rig.opened.load(Ordering::SeqCst), 1);
        assert!(rig.io.sequence().is_empty());
    }
}

#[test]
fn a_deck_held_by_another_program_says_so() {
    let mut rig = Rig::new(MK2);
    rig.deck.opener = Box::new(|| Err(DeviceError::Io("access denied (Elgato's app)".into())));
    let e = rig.deck.start().unwrap_err().to_string();
    assert!(e.contains("Elgato's app"), "{e}");
    assert!(rig.deck.show_frame(&rig.frame(RED)).is_err());
    assert!(HOLDERS.contains("Elgato's Stream Deck app"));
}

#[test]
fn only_changed_keys_are_sent() {
    for pid in FAMILIES {
        let mut rig = Rig::started(pid);
        let m = rig.deck.model;
        let red = rig.frame(RED);
        rig.deck.show_frame(&red).unwrap();
        let extras = usize::from(m.extra != Extra::Nothing);
        assert_eq!(
            rig.drawn().len(),
            m.keys() + extras,
            "{pid:04x}: all at first"
        );

        // The same picture again: nothing at all.
        rig.deck.show_frame(&red).unwrap();
        rig.deck.keepalive().unwrap();
        assert!(rig.io.sequence().is_empty(), "{pid:04x}");

        // One key's square, then only what lies between the keys.
        let last = m.keys() - 1;
        rig.deck
            .show_frame(&painted(&red, m.key_area(last), BLUE))
            .unwrap();
        let expected = match m.generation {
            Generation::One | Generation::Original => (0x01, m.wire_key(last) as u8 + 1),
            Generation::Two => (0x07, last as u8),
        };
        assert_eq!(rig.drawn(), [expected]);
        rig.deck.show_frame(&red).unwrap();
        rig.drawn();
        let gap = Area {
            x: m.columns[0] + m.key,
            y: m.rows[0],
            w: 1,
            h: 10,
        };
        rig.deck.show_frame(&painted(&red, gap, BLUE)).unwrap();
        assert!(rig.io.sequence().is_empty(), "{pid:04x}: behind the case");
    }
}

#[test]
fn the_strip_and_the_neos_parts_are_drawn_from_the_same_picture() {
    let mut rig = Rig::started(PLUS);
    let red = rig.frame(RED);
    rig.deck.show_frame(&red).unwrap();
    rig.drawn();
    let Extra::Strip { area, .. } = rig.deck.model.extra else {
        panic!("a + has a strip");
    };
    rig.deck.show_frame(&painted(&red, area, BLUE)).unwrap();
    assert_eq!(rig.drawn(), [(0x0C, 0)]);

    let mut rig = Rig::started(NEO);
    let red = rig.frame(RED);
    rig.deck.show_frame(&red).unwrap();
    let points = [
        messages::point_colour(0, [220, 20, 20]),
        messages::point_colour(1, [220, 20, 20]),
    ];
    assert_eq!(rig.io.features(), points);
    rig.io.clear();
    let Extra::InfoBar { points, .. } = rig.deck.model.extra else {
        panic!("a Neo has an info bar");
    };
    rig.deck
        .show_frame(&painted(&red, points[1], BLUE))
        .unwrap();
    assert!(rig.io.writes().is_empty());
    assert_eq!(
        rig.io.features(),
        [messages::point_colour(1, [20, 20, 220])]
    );
}

/// Every key and strip lies on the screen, and no two overlap.
#[test]
fn the_areas_fit_the_screen() {
    for e in SUPPORTED {
        let m = model(e.pid);
        let mut areas: Vec<Area> = (0..m.keys()).map(|k| m.key_area(k)).collect();
        match m.extra {
            Extra::Nothing => {}
            Extra::Strip { area, .. } => areas.push(area),
            Extra::InfoBar { area, points } => areas.extend([area, points[0], points[1]]),
        }
        for (i, a) in areas.iter().enumerate() {
            assert!(
                a.x + a.w <= m.panel.0 && a.y + a.h <= m.panel.1,
                "{}",
                e.name
            );
            for b in &areas[..i] {
                let apart =
                    a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y;
                assert!(apart, "{}: {a:?} {b:?}", e.name);
            }
        }
    }
    // The Studio and the Pedal. (The first model of 2017, 0060, was in this list
    // until it got the framing of part 4.7: its tests are the ones of G20.)
    for pid in [0x00AA, 0x0086] {
        assert!(models::model(pid).is_none(), "{pid:04x} isn't opened");
    }
}

/// The JPEG a report list carries.
fn jpeg_of(reports: &[Vec<u8>], header: usize) -> Vec<u8> {
    let mut out: Vec<u8> = reports.iter().flat_map(|r| r[header..].to_vec()).collect();
    let end = out.windows(2).rposition(|w| w == [0xFF, 0xD9]).unwrap();
    out.truncate(end + 2);
    out
}

/// A frame whose square at `area` is red with a blue corner at its top left.
fn cornered(rig: &Rig, area: Area) -> Frame {
    let corner = Area {
        w: area.w / 4,
        h: area.h / 4,
        ..area
    };
    painted(&rig.frame(RED), corner, BLUE)
}

/// Section 9: where the upright picture's top-left corner is in what is sent.
#[test]
fn pictures_are_turned_as_the_model_needs() {
    let decode = |jpeg: &[u8]| {
        let mut d = jpeg_decoder::Decoder::new(jpeg);
        let px = d.decode().unwrap();
        let i = d.info().unwrap();
        (usize::from(i.width), usize::from(i.height), px)
    };
    // The corner that is blue, as (right, bottom).
    let corner = |(w, h, px): (usize, usize, Vec<u8>)| {
        let blue = |x: usize, y: usize| px[(y * w + x) * 3 + 2] > 150;
        let corners: Vec<(bool, bool)> =
            [(false, false), (true, false), (false, true), (true, true)]
                .into_iter()
                .filter(|&(r, b)| blue(if r { w - 5 } else { 4 }, if b { h - 5 } else { 4 }))
                .collect();
        assert_eq!(corners.len(), 1);
        corners[0]
    };
    for (pid, at) in [
        (MK2, (true, true)),
        (XL, (true, true)),
        (NEO, (true, true)),
        (PLUS, (false, false)),
        // A quarter turn counter-clockwise: top left goes to the bottom left.
        (PLUS_XL, (false, true)),
    ] {
        let mut rig = Rig::started(pid);
        let m = rig.deck.model;
        rig.deck.show_frame(&cornered(&rig, m.key_area(0))).unwrap();
        let key: Vec<Vec<u8>> = rig
            .io
            .writes()
            .into_iter()
            .filter(|r| r[1..3] == [0x07, 0])
            .collect();
        let picture = decode(&jpeg_of(&key, 8));
        assert_eq!((picture.0, picture.1), (m.key as usize, m.key as usize));
        assert_eq!(corner(picture), at, "{pid:04x}");
    }
    // The + XL's strip is sent 100 wide and 1200 high.
    let mut rig = Rig::started(PLUS_XL);
    rig.deck.show_frame(&rig.frame(RED)).unwrap();
    let strip: Vec<Vec<u8>> = rig
        .io
        .writes()
        .into_iter()
        .filter(|r| r[1] == 0x0C)
        .collect();
    let picture = decode(&jpeg_of(&strip, 16));
    assert_eq!((picture.0, picture.1), (100, 1200));

    // The Mini's BMP starts with the right-most column, from the top.
    let area = Area {
        x: 79,
        y: 0,
        w: 1,
        h: 1,
    };
    let bmp = messages::bmp(&painted(&solid(80, 80, RED), area, BLUE));
    assert_eq!(bmp.len(), BMP_LEN);
    assert_eq!(bmp[54..60], [220, 20, 20, 20, 20, 220]);
    let area = Area {
        x: 0,
        y: 79,
        w: 1,
        h: 1,
    };
    let bmp = messages::bmp(&painted(&solid(80, 80, RED), area, BLUE));
    assert_eq!(bmp[BMP_LEN - 6..], [20, 20, 220, 220, 20, 20]);
}

#[test]
fn the_busiest_picture_fits() {
    for pid in FAMILIES {
        let mut rig = Rig::started(pid);
        let (w, h) = rig.deck.model.panel;
        let mut seed = 1u32;
        let px = (0..w * h * 4)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 24) as u8
            })
            .collect();
        rig.deck
            .show_frame(&Frame::from_rgba(w, h, px).unwrap())
            .unwrap();
    }
}

#[test]
fn a_picture_that_broke_off_starts_again() {
    let mut rig = Rig::started(MINI);
    let red = rig.frame(RED);
    rig.left.store(25, Ordering::SeqCst);
    assert!(rig.deck.show_frame(&red).is_err());
    rig.left.store(usize::MAX, Ordering::SeqCst);
    rig.io.clear();
    rig.deck.show_frame(&red).unwrap();
    let sent = rig.io.writes();
    // Key 1 was whole; key 2 broke off after five pieces and comes from its first.
    assert_eq!((sent[0][5], sent[0][2]), (2, 0));
    assert_eq!(sent.len(), 5 * 20);
}

#[test]
fn everything_goes_out_again_after_sleep() {
    let mut rig = Rig::started(MK2);
    let red = rig.frame(RED);
    rig.deck.set_mode(&LcdMode::Live).unwrap();
    rig.deck.set_brightness(40).unwrap();
    rig.deck.show_frame(&red).unwrap();
    rig.io.clear();
    // As the service does it: start without a stop, then the mode and brightness.
    rig.deck.start().unwrap();
    rig.deck.set_mode(&LcdMode::Live).unwrap();
    rig.deck.set_brightness(40).unwrap();
    rig.deck.show_frame(&red).unwrap();
    assert_eq!(rig.opened.load(Ordering::SeqCst), 2);
    assert_eq!(
        rig.io.features(),
        [messages::brightness(Generation::Two, 40)]
    );
    assert_eq!(rig.drawn().len(), 15);
}

#[test]
fn brightness_goes_out_only_when_it_changes_and_not_too_often() {
    let mut rig = Rig::started(MK2);
    let light = |p| messages::brightness(Generation::Two, p);
    let begun = rig.clock.now();
    rig.deck.set_brightness(40).unwrap();
    rig.deck.set_brightness(40).unwrap();
    assert_eq!(rig.io.features(), [light(40)]);
    for p in [41, 42, 43] {
        rig.deck.set_brightness(p).unwrap();
    }
    assert_eq!(rig.io.features().len(), 4);
    assert!(rig.clock.now() - begun >= 3 * BRIGHTNESS_GAP);
    rig.deck.set_brightness(200).unwrap();
    assert_eq!(rig.io.features().last(), Some(&light(100)));
}

#[test]
fn off_and_on_again() {
    let light = |p| messages::brightness(Generation::Two, p);
    let own = messages::own_picture(Generation::Two);
    // The user never set a brightness.
    let mut rig = Rig::started(MK2);
    let red = rig.frame(RED);
    rig.deck.show_frame(&red).unwrap();
    assert!(rig.io.features().is_empty());
    rig.io.clear();
    rig.deck.set_mode(&LcdMode::Off).unwrap();
    assert_eq!(rig.deck.mode(), Some(LcdMode::Off));
    rig.deck.set_mode(&LcdMode::Live).unwrap();
    assert_eq!(rig.io.features(), [light(0), light(70)]);
    rig.deck.show_frame(&red).unwrap();
    assert_eq!(rig.drawn().len(), 15);
    // A brightness set while it is off waits until it lights up.
    rig.deck.set_mode(&LcdMode::Off).unwrap();
    rig.deck.set_brightness(30).unwrap();
    assert_eq!(rig.io.features(), [light(0)]);
    rig.deck.set_mode(&LcdMode::Device).unwrap();
    assert_eq!(rig.io.features(), [light(0), light(30), own.clone()]);
    rig.io.clear();
    // Stopped while off: lit for the next program.
    rig.deck.set_mode(&LcdMode::Off).unwrap();
    rig.deck.stop().unwrap();
    assert_eq!(rig.io.features(), [light(0), light(30), own]);
}

#[test]
fn stopping_shows_the_decks_own_picture_and_closes_it() {
    for pid in FAMILIES {
        let mut rig = Rig::started(pid);
        rig.deck.show_frame(&rig.frame(RED)).unwrap();
        rig.io.clear();
        rig.deck.stop().unwrap();
        let own = messages::own_picture(rig.deck.model.generation);
        assert_eq!(rig.io.sequence(), [(true, own)]);
        assert!(rig.deck.link.is_none());
        rig.deck.stop().unwrap();
        assert_eq!(rig.io.sequence().len(), 1, "once");
    }
}

#[test]
fn key_presses_are_only_taken_off_the_queue() {
    let mut rig = Rig::started(MK2);
    // G14: key 7 held, then released.
    let mut down = padded(&[0x01, 0x00, 0x0F, 0x00], 512);
    down[11] = 1;
    rig.io.push_reply(down);
    rig.io.push_reply(padded(&[0x01, 0x00, 0x0F, 0x00], 512));
    rig.deck.keepalive().unwrap();
    assert!(rig.io.replies.lock().unwrap().is_empty());
    assert!(rig.io.sequence().is_empty());
}
