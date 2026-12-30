//! Tests of the Wooting driver: the ids it never opens (section 2), the golden
//! packets of section 13 byte for byte, the allow-list against sections 6 and 11,
//! reply matching (sections 4.2 and 7), the layouts (section 9), the limits
//! (section 8) and the sequences (section 7).

use super::*;
use crate::Interface;
use crate::hid_util::MockIo;
use candela_core::ZoneLayout;
use layouts::{G1_LEDS, Key, cell};
use models::{GAMEPAD_IDS, MODELS, PAGES_DEPTH};
use protocol::{G1_PAIRS, Kind as Rk};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

// ---------------------------------------------------------------------------
// Never open: section 2, as its tables print it.

/// Section 2's current-firmware products with LEDs: base id and name.
const CURRENT_LIT: [(u16, &str); 12] = [
    (0x1100, "One"),
    (0x1200, "Two"),
    (0x1210, "Two Lekker Edition"),
    (0x1220, "Two HE"),
    (0x1230, "Two HE (ARM)"),
    (0x1300, "60HE"),
    (0x1310, "60HE (ARM)"),
    (0x1320, "60HE+"),
    (0x1340, "60HE v2"),
    (0x1400, "80HE"),
    (0x1410, "80HE+"),
    (0x1510, "UwU RGB"),
];

/// Every (vendor, product, usage page) section 2 lets Candela open for lighting.
fn openable() -> BTreeSet<(u16, u16, u16)> {
    let mut set = BTreeSet::new();
    for pid in [0xFF01, 0xFF02] {
        set.insert((0x03EB, pid, 0x1337));
    }
    for (base, _) in CURRENT_LIT {
        for k in 0..3 {
            set.insert((0x31E3, base + k, 0x1337));
            set.insert((0x31E3, base + k, 0xFF55));
        }
    }
    set
}

#[test]
fn entries_are_section_2s_ids_on_the_settings_pages_only() {
    let listed: BTreeSet<(u16, u16, u16)> = SUPPORTED
        .iter()
        .map(|e| (e.vid, e.pid.unwrap(), e.usage_page.unwrap()))
        .collect();
    assert_eq!(listed, openable());
    assert_eq!(SUPPORTED.len(), openable().len());
    for e in SUPPORTED {
        assert_eq!((e.driver, e.vendor), (DRIVER, "Wooting"));
        assert!(e.experimental, "{}", e.name);
        assert_eq!((e.interface, e.usage, e.collection), (None, None, None));
    }
    // Names from section 2's table.
    for (base, name) in CURRENT_LIT {
        assert!(
            SUPPORTED
                .iter()
                .any(|e| e.vid == 0x31E3 && e.pid == Some(base) && e.name == name)
        );
    }
}

#[test]
fn nothing_else_under_atmels_or_wootings_vendor_id_can_match() {
    let openable = openable();
    for vid in [0x03EB, 0x31E3] {
        for pid in 0..=u16::MAX {
            for page in [
                0x1337,
                0xFF55,
                PAGES_DEPTH[0],
                PAGES_DEPTH[1],
                0x0001,
                0x000C,
            ] {
                let iface = Interface::new(vid, pid, 2, page, 0x01, "");
                let matched = SUPPORTED.iter().any(|e| e.matches_interface(&iface));
                assert_eq!(
                    matched,
                    openable.contains(&(vid, pid, page)),
                    "{vid:04x}:{pid:04x} on page {page:04x}"
                );
            }
        }
    }
}

#[test]
fn update_mode_unknown_ids_and_the_uwu_are_refused_by_their_real_ids() {
    let refused = |vid, pid| models::never_open(vid, pid).is_some();
    // Update mode, and every other product under Atmel's vendor id.
    assert!(refused(0x03EB, 0x2402) && refused(0x03EB, 0x2403));
    for pid in (0..=u16::MAX).filter(|p| !matches!(p, 0xFF01 | 0xFF02)) {
        assert!(refused(0x03EB, pid), "03eb:{pid:04x}");
    }
    // Under Wooting's id: exactly the three gamepad ids of each lit product.
    for pid in 0..=u16::MAX {
        let lit = CURRENT_LIT
            .iter()
            .any(|&(base, _)| (base..base + GAMEPAD_IDS).contains(&pid));
        assert_eq!(refused(0x31E3, pid), !lit, "31e3:{pid:04x}");
    }
    // The plain UwU has no LEDs.
    for pid in 0x1500..=0x1502 {
        let why = models::never_open(0x31E3, pid).unwrap();
        assert!(why.contains("no LEDs"), "{why}");
    }
    assert!(
        models::never_open(0x03EB, 0x2402)
            .unwrap()
            .contains("update mode")
    );
    // A device rule opening another maker's id as a Wooting board.
    assert!(refused(0x046D, 0xC33E));
    assert!(!refused(0x03EB, 0xFF01) && !refused(0x31E3, 0x1342));
}

#[test]
fn the_press_depth_collections_are_never_opened() {
    for e in SUPPORTED {
        assert!(!PAGES_DEPTH.contains(&e.usage_page.unwrap()), "{}", e.name);
    }
    for page in PAGES_DEPTH {
        assert_eq!(generation(0x31E3, page), None);
        assert_eq!(generation(0x03EB, page), None);
    }
}

#[test]
fn the_generation_comes_from_the_usage_page_not_the_model() {
    assert_eq!(generation(0x31E3, 0xFF55), Some(Gen::G3));
    assert_eq!(generation(0x31E3, 0x1337), Some(Gen::G2));
    assert_eq!(generation(0x03EB, 0x1337), Some(Gen::G1));
    assert_eq!(generation(0x03EB, 0xFF55), None);
    // A board showing both settings collections is driven on G3's (question 17).
    assert_eq!(settings_page(0x31E3, 0x1337, [0xFF54, 0xFF55]), 0xFF55);
    assert_eq!(settings_page(0x31E3, 0x1337, [0x1337, 0xFF54]), 0x1337);
    assert_eq!(settings_page(0x31E3, 0xFF55, [0x1337]), 0xFF55);
    assert_eq!(settings_page(0x03EB, 0x1337, [0xFF55]), 0x1337);
}

#[test]
fn the_id_is_the_same_in_every_gamepad_mode() {
    assert_eq!(
        stable_id("wooting:31e3:1221:A1B2", 0x1221, 0x1220),
        "wooting:31e3:1220:A1B2"
    );
    assert_eq!(
        stable_id("wooting:31e3:1222:usb-0000:00:14.0-4:1.2", 0x1222, 0x1220),
        "wooting:31e3:1220:usb-0000:00:14.0-4:1.2"
    );
    assert_eq!(
        stable_id("wooting:03eb:ff02:X", 0xFF02, 0xFF02),
        "wooting:03eb:ff02:X"
    );
}

// ---------------------------------------------------------------------------
// Section 13, as the description prints it.

const G13_1: [u8; 8] = [0x00, 0xD0, 0xDA, 0x21, 0, 0, 0, 0];
const G13_2: [u8; 8] = [0x00, 0xD0, 0xDA, 0x13, 0, 0, 0, 0];
const G13_2_REPLY: &str = "
0: D0 DA 13 88 00 00 00 00 00 00 01 00 00 00 00 00
16 to 255: 00";
const G13_3: [u8; 8] = [0x00, 0xD0, 0xDA, 0x20, 0, 0, 0, 0];
const G13_4: [[u8; 8]; 3] = [
    [0x01, 0xD1, 0xDA, 0x21, 0, 0, 0, 0],
    [0x01, 0xD1, 0xDA, 0x13, 0, 0, 0, 0],
    [0x01, 0xD1, 0xDA, 0x20, 0, 0, 0, 0],
];
const G13_5: &str = "
0:   00 D0 DA 0B 00 F8 00 00 00 00 00 00 00 00 00 00
16 to 79: 00
80:  00 00 00 00 00 00 00 00 00 00 00 00 E0 07 00 00
96 to 207: 00
208: 00 00 00 00 FF FF 00 00 00 00 00 00 00 00 00 00
224: 00 00 1F 00 00 00 00 00 00 00 00 00 00 00 00 00
240 to 256: 00";
const G13_6: [&str; 4] = [
    "
0:  00 D0 DA 0B 00 F8 00 00 00 00 00 00 00 00 00 00
16 to 64: 00",
    "
0 to 15: 00
16: 00 00 00 00 00 00 00 00 00 00 00 00 E0 07 00 00
32 to 64: 00",
    "
0 to 64: 00",
    "
0 to 15: 00
16: 00 00 00 00 FF FF 00 00 00 00 00 00 00 00 00 00
32: 00 00 1F 00 00 00 00 00 00 00 00 00 00 00 00 00
48 to 64: 00",
];
const G13_7: &str = "
0:   05 D1 DA 0B 00 F8 00 00 00 00 00 00 00 00 00 00
16 to 79: 00
80:  00 00 00 00 00 00 00 00 00 00 00 00 E0 07 00 00
96 to 207: 00
208: 00 00 00 00 FF FF 00 00 00 00 00 00 00 00 00 00
224: 00 00 1F 00 00 00 00 00 00 00 00 00 00 00 00 00
240 to 2046: 00";
const G13_8: &str = "
0:   00 D0 DA 0B 00 00 FF 00 00 00 00 00 00 00 00 00
16 to 126: 00
127: 6D AC";
/// 13.9: parts 1 to 4 with every LED off: bytes 0–5 and the CRC.
const G13_9: [([u8; 6], u16); 4] = [
    ([0x00, 0xD0, 0xDA, 0x0B, 0x00, 0x60], 0xE87C),
    ([0x00, 0xD0, 0xDA, 0x0B, 0x01, 0x00], 0xE902),
    ([0x00, 0xD0, 0xDA, 0x0B, 0x01, 0x60], 0xC5DB),
    ([0x00, 0xD0, 0xDA, 0x0B, 0x02, 0x00], 0x9FEB),
];
const G13_10: &str = "
0:   00 D0 DA 0B 02 00 00 00 00 00 00 00 00 00 00 00
16 to 63: 00
64:  FF 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
80:  FF 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
96:  FF 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
112: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 55
128: 8B";
const G13_11: [u8; 8] = [0x00, 0xD0, 0xDA, 0x1E, 0x00, 0x80, 0xFF, 0x42];

/// A section 13 dump as bytes: "n: hex…" lines from offset n, "a to b: 00"
/// runs of zeros.
fn golden(dump: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for line in dump.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let (at, rest) = line.split_once(':').expect("an offset");
        if let Some((from, to)) = at.split_once(" to ") {
            assert_eq!(out.len(), from.trim().parse::<usize>().unwrap(), "{line}");
            assert_eq!(rest.trim(), "00", "{line}");
            out.resize(to.trim().parse::<usize>().unwrap() + 1, 0);
        } else {
            assert_eq!(out.len(), at.trim().parse::<usize>().unwrap(), "{line}");
            out.extend(
                rest.split_whitespace()
                    .map(|h| u8::from_str_radix(h, 16).unwrap()),
            );
        }
    }
    out
}

/// 13.9's part `n` (1 to 4) with every LED off.
fn g13_9(n: usize) -> Vec<u8> {
    let (head, crc) = G13_9[n - 1];
    let mut b = head.to_vec();
    b.resize(127, 0);
    b.extend(crc.to_le_bytes());
    b
}

/// A reply of `len` bytes starting with `head`.
fn reply(head: &[u8], len: usize) -> Vec<u8> {
    let mut v = head.to_vec();
    v.resize(len.max(head.len()), 0);
    v
}

const RED: Rgb = Rgb::new(0xFF, 0, 0);
const GREEN: Rgb = Rgb::new(0, 0xFF, 0);
const BLUE: Rgb = Rgb::new(0, 0, 0xFF);
const WHITE: Rgb = Rgb::WHITE;
const BLACK: Rgb = Rgb::BLACK;

/// 13.5's grid: Esc red, W green, keypad Enter white, Space blue.
fn golden_grid() -> [Rgb; CELLS] {
    let mut g = [BLACK; CELLS];
    g[cell(0, 0)] = RED;
    g[cell(2, 2)] = GREEN;
    g[cell(4, 20)] = WHITE;
    g[cell(5, 6)] = BLUE;
    g
}

fn model(vid: u16, pid: u16) -> &'static Model {
    models::find(vid, pid).unwrap()
}

fn two_he() -> &'static Model {
    model(0x31E3, 0x1220)
}

// ---------------------------------------------------------------------------
// The bench.

/// How a board answers: each command byte with the input reports that answer it.
type Answers = Vec<(u8, Vec<Vec<u8>>)>;

/// A scripted board: checks every report against the board's allow-list (a
/// second check behind the port's), queues the replies a command is answered
/// with when it goes out, as a board would, and can fail its I/O.
#[derive(Clone)]
struct Bench {
    io: MockIo,
    permits: Permits,
    answers: Arc<Mutex<Answers>>,
    fail: Arc<Mutex<bool>>,
    /// On a split board: the piece the next output report is.
    piece: Arc<Mutex<u8>>,
}

impl Bench {
    fn new(permits: Permits, answers: Answers) -> Self {
        Self {
            io: MockIo::new(),
            permits,
            answers: Arc::new(Mutex::new(answers)),
            fail: Arc::new(Mutex::new(false)),
            piece: Arc::new(Mutex::new(0)),
        }
    }

    fn fail(&self) {
        *self.fail.lock().unwrap() = true;
    }

    fn check(&self, r: &Report) -> DeviceResult<()> {
        if let Err(why) = protocol::allowed(r, self.permits) {
            panic!("the board got a report the allow-list refuses: {why}");
        }
        if *self.fail.lock().unwrap() {
            return Err(DeviceError::Io("Broken pipe (os error 32)".into()));
        }
        Ok(())
    }

    /// The feature reports sent so far.
    fn commands(&self) -> Vec<Vec<u8>> {
        self.io.features()
    }

    fn waiting(&self) -> usize {
        self.io.replies.lock().unwrap().len()
    }
}

impl HidIo for Bench {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        let kind = if self.permits.frame == Frame::Split {
            let mut n = self.piece.lock().unwrap();
            let kind = Rk::Piece(*n);
            *n = (*n + 1) % protocol::PIECES as u8;
            kind
        } else {
            Rk::Output
        };
        self.check(&Report {
            kind,
            bytes: data.to_vec(),
        })?;
        self.io.write(data)
    }

    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        if *self.fail.lock().unwrap() {
            return Err(DeviceError::Io("Broken pipe (os error 32)".into()));
        }
        self.io.read_timeout(buf, timeout_ms)
    }

    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        self.check(&Report {
            kind: Rk::Feature,
            bytes: data.to_vec(),
        })?;
        self.io.send_feature_report(data)?;
        let answers = self.answers.lock().unwrap();
        if let Some((_, replies)) = answers.iter().find(|(c, _)| *c == data[3]) {
            for r in replies {
                self.io.push_reply(r.clone());
            }
        }
        Ok(())
    }

    fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        self.io.get_feature_report(buf)
    }
}

/// How a board of this generation answers: an echo of each command (G1 and G2
/// in 128 and 256 bytes, G3 as report 01 of 32 data bytes), and the
/// configuration block with `code` where section 7 reads it (none: no answer).
fn answers(generation: Gen, code: Option<u8>) -> Answers {
    let echo = |c: Command| -> Vec<u8> {
        match generation {
            Gen::G1 => reply(&[0xD0, 0xDA, c.byte(), 0x88], 128),
            Gen::G2 => reply(&[0xD0, 0xDA, c.byte(), 0x88], 256),
            Gen::G3 => reply(&[0x01, 0xD1, 0xDA, c.byte()], 33),
        }
    };
    let config = code.map(|code| {
        let mut r = echo(Command::ReadConfig);
        r[protocol_layout_offset(generation)] = code;
        r
    });
    vec![
        (0x21, vec![echo(Command::TakeOver)]),
        (0x13, config.into_iter().collect()),
        (0x20, vec![echo(Command::HandBack)]),
    ]
}

fn protocol_layout_offset(generation: Gen) -> usize {
    if generation == Gen::G1 { 9 } else { 10 }
}

const QUICK: Timing = Timing {
    reply: Duration::ZERO,
    settle: Duration::ZERO,
    frame_gap: Duration::ZERO,
};

fn meta() -> Meta {
    Meta {
        id: "wooting:31e3:1220:TEST".into(),
        location: "test".into(),
        serial: None,
    }
}

/// A board on the bench, opened.
fn opened(
    model: &'static Model,
    generation: Gen,
    frame: Frame,
    answers: Answers,
    timing: Timing,
) -> (Wooting<Bench>, Vec<String>, Bench) {
    let bench = Bench::new(permits(model, generation, frame), answers);
    let (d, notes) =
        Wooting::connect(bench.clone(), model, generation, frame, meta(), timing).unwrap();
    (d, notes, bench)
}

/// A G2 board that reports `code`, opened and started, its log cleared.
fn started(model: &'static Model, frame: Frame, code: u8) -> (Wooting<Bench>, Bench) {
    let (mut d, _, bench) = opened(model, Gen::G2, frame, answers(Gen::G2, Some(code)), QUICK);
    d.start().unwrap();
    bench.io.clear();
    (d, bench)
}

/// The LEDs' colours that put `grid`'s colours in their cells.
fn colours_for(d: &Wooting<Bench>, grid: &[Rgb; CELLS]) -> Vec<Rgb> {
    d.cells.iter().map(|&c| grid[c]).collect()
}

/// A frame of 13.5's grid on a full-size board: the cells beside the space bar
/// carry its blue too (open question 10's guess).
fn with_space_sides(mut frame: Vec<u8>, first_cell: usize) -> Vec<u8> {
    for side in SPACE_SIDES {
        let at = first_cell + 2 * side;
        frame[at..at + 2].copy_from_slice(&[0x1F, 0x00]);
    }
    frame
}

/// A small random number source for frames.
struct Noise(u64);

impl Noise {
    fn next(&mut self) -> u8 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 24) as u8
    }

    fn colours(&mut self, n: usize) -> Vec<Rgb> {
        (0..n)
            .map(|_| Rgb::new(self.next(), self.next(), self.next()))
            .collect()
    }
}

// ---------------------------------------------------------------------------
// Golden packets.

#[test]
fn commands_are_13_1_to_13_4() {
    let bytes = |g, c| protocol::command(g, c).bytes;
    assert_eq!(bytes(Gen::G2, Command::TakeOver), G13_1);
    assert_eq!(bytes(Gen::G2, Command::ReadConfig), G13_2);
    assert_eq!(bytes(Gen::G2, Command::HandBack), G13_3);
    // G1 uses the same requests (13.2).
    assert_eq!(bytes(Gen::G1, Command::ReadConfig), G13_2);
    for (c, want) in Command::ALL.into_iter().zip(G13_4) {
        assert_eq!(bytes(Gen::G3, c), want);
    }
}

#[test]
fn the_13_2_reply_says_iso() {
    let r = golden(G13_2_REPLY);
    assert_eq!(r.len(), 256);
    assert!(protocol::starts_config_reply(Gen::G2, &r));
    assert_eq!(protocol::layout_code(Gen::G2, &r), Some(1));
    assert_eq!(Layout::from_code(1), Some(Layout::Iso));
}

#[test]
fn colours_are_4_3s_16_bits() {
    let table = [
        (Rgb::new(0xFF, 0, 0), 0xF800, [0x00, 0xF8]),
        (Rgb::new(0, 0xFF, 0), 0x07E0, [0xE0, 0x07]),
        (Rgb::new(0, 0, 0xFF), 0x001F, [0x1F, 0x00]),
        (Rgb::WHITE, 0xFFFF, [0xFF, 0xFF]),
        (Rgb::new(0x80, 0x80, 0x80), 0x8410, [0x10, 0x84]),
        (Rgb::new(0xFF, 0x80, 0x00), 0xFC00, [0x00, 0xFC]),
    ];
    for (c, value, bytes) in table {
        assert_eq!(protocol::rgb565(c), value, "{c:?}");
        assert_eq!(value.to_le_bytes(), bytes);
    }
    // The lower bits are dropped, not rounded.
    assert_eq!(protocol::rgb565(Rgb::new(0x07, 0x03, 0x07)), 0);
}

#[test]
fn frames_are_13_5_to_13_7() {
    let lit = layouts::lit_cells(Form::Full);
    let p = |generation, frame| Permits {
        generation,
        frame,
        lit,
    };
    let one = protocol::frame(p(Gen::G2, Frame::Whole), &golden_grid());
    assert_eq!(one.len(), 1);
    assert_eq!(one[0].bytes, golden(G13_5));
    assert_eq!(one[0].bytes.len(), 257);
    assert!(protocol::allowed(&one[0], p(Gen::G2, Frame::Whole)).is_ok());

    let pieces = protocol::frame(p(Gen::G2, Frame::Split), &golden_grid());
    assert_eq!(pieces.len(), 4);
    for (i, (piece, dump)) in pieces.iter().zip(G13_6).enumerate() {
        assert_eq!(piece.kind, Rk::Piece(i as u8));
        assert_eq!(piece.bytes, golden(dump), "piece {}", i + 1);
        assert!(protocol::allowed(piece, p(Gen::G2, Frame::Split)).is_ok());
    }

    let g3 = protocol::frame(p(Gen::G3, Frame::Numbered(0x05)), &golden_grid());
    assert_eq!(g3.len(), 1);
    assert_eq!(g3[0].bytes, golden(G13_7));
    assert_eq!(g3[0].bytes.len(), 2047);
    assert!(protocol::allowed(&g3[0], p(Gen::G3, Frame::Numbered(5))).is_ok());
    // OpenRGB's form differs in byte 0 and the length only.
    let or = protocol::frame(p(Gen::G3, Frame::Numbered(0x04)), &golden_grid());
    let mut want = golden(G13_7);
    want[0] = 0x04;
    want.truncate(2046);
    assert_eq!(or[0].bytes, want);
    assert!(protocol::allowed(&or[0], p(Gen::G3, Frame::Numbered(4))).is_ok());
}

#[test]
fn g1_parts_are_13_8_to_13_10() {
    assert_eq!(protocol::crc16(b"123456789"), 0x31C3);
    // A leading zero byte doesn't change the CRC (section 5).
    assert_eq!(protocol::crc16(&[0, 1, 2, 3]), protocol::crc16(&[1, 2, 3]));

    let two = Permits {
        generation: Gen::G1,
        frame: Frame::Parts(5),
        lit: layouts::lit_g1_leds(Form::Full),
    };
    let one = Permits {
        frame: Frame::Parts(4),
        lit: layouts::lit_g1_leds(Form::Tenkeyless),
        ..two
    };
    let mut esc = [BLACK; CELLS];
    esc[cell(0, 0)] = RED;
    let g13_8 = golden(G13_8);
    assert_eq!(g13_8.len(), 129);
    assert_eq!(protocol::crc16(&g13_8[..127]), 0xAC6D);
    // The One: 13.8 and parts 1 to 3; the Two: and part 4.
    let parts: Vec<Vec<u8>> = protocol::frame(one, &esc)
        .into_iter()
        .map(|r| r.bytes)
        .collect();
    assert_eq!(parts, vec![g13_8.clone(), g13_9(1), g13_9(2), g13_9(3)]);
    let parts: Vec<Vec<u8>> = protocol::frame(two, &esc)
        .into_iter()
        .map(|r| r.bytes)
        .collect();
    assert_eq!(parts, vec![g13_8, g13_9(1), g13_9(2), g13_9(3), g13_9(4)]);

    let mut mode = [BLACK; CELLS];
    mode[cell(0, 20)] = WHITE;
    assert_eq!(layouts::g1_led(cell(0, 20)), Some(116));
    let parts = protocol::frame(two, &mode);
    assert_eq!(parts[4].bytes, golden(G13_10));
    assert_eq!(protocol::crc16(&parts[4].bytes[..127]), 0x8B55);
    for (i, p) in parts.iter().enumerate().take(4) {
        if i > 0 {
            assert_eq!(p.bytes, g13_9(i));
        }
        assert!(protocol::allowed(p, two).is_ok());
    }
}

#[test]
fn g1_leds_without_a_cell_copy_enter_and_left_shift() {
    let two = Permits {
        generation: Gen::G1,
        frame: Frame::Parts(5),
        lit: layouts::lit_g1_leds(Form::Full),
    };
    let mut g = [BLACK; CELLS];
    g[cell(3, 13)] = Rgb::new(1, 2, 3);
    g[cell(4, 0)] = Rgb::new(4, 5, 6);
    let parts = protocol::frame(two, &g);
    // LED n: part n / 24, red at 6 + p(n mod 24), green 16 and blue 32 later.
    let value = |n: usize| {
        let at = 6 + usize::from(protocol::G1_OFFSETS[n % 24]);
        let b = &parts[n / 24].bytes;
        (b[at], b[at + 16], b[at + 32])
    };
    assert_eq!(value(65), (1, 2, 3));
    assert_eq!(value(62), (1, 2, 3));
    assert_eq!(value(9), (4, 5, 6));
    assert_eq!(value(7), (4, 5, 6));
}

#[test]
fn a_two_he_sends_13_5_with_the_space_bars_sides() {
    let (mut d, bench) = started(two_he(), Frame::Whole, 0);
    let colours = colours_for(&d, &golden_grid());
    d.write_frame(&colours).unwrap();
    assert_eq!(bench.io.writes(), vec![with_space_sides(golden(G13_5), 4)]);
    assert!(bench.commands().is_empty());
}

#[test]
fn a_split_board_sends_13_6s_four_pieces() {
    let arm = model(0x31E3, 0x1231);
    assert_eq!(protocol::frame_form(Gen::G2, arm, None), Ok(Frame::Split));
    let (mut d, bench) = started(arm, Frame::Split, 0);
    d.write_frame(&colours_for(&d, &golden_grid())).unwrap();
    let whole = with_space_sides(golden(G13_5), 4);
    let want: Vec<Vec<u8>> = whole[1..]
        .chunks(64)
        .map(|c| [&[0u8][..], c].concat())
        .collect();
    assert_eq!(bench.io.writes(), want);
    // The cells beside the space bar are all in the last piece: the first three
    // are 13.6's.
    for (piece, dump) in want.iter().zip(G13_6).take(3) {
        assert_eq!(piece, &golden(dump));
    }
}

#[test]
fn a_g3_board_sends_13_7() {
    let (mut d, _, bench) = opened(
        two_he(),
        Gen::G3,
        Frame::Numbered(0x05),
        answers(Gen::G3, Some(0)),
        QUICK,
    );
    assert_eq!(bench.commands(), G13_4.map(|c| c.to_vec()).to_vec());
    bench.io.clear();
    d.start().unwrap();
    d.write_frame(&colours_for(&d, &golden_grid())).unwrap();
    assert_eq!(bench.commands(), vec![G13_4[0].to_vec()]);
    assert_eq!(bench.io.writes(), vec![with_space_sides(golden(G13_7), 4)]);
    bench.io.clear();
    d.stop().unwrap();
    assert_eq!(bench.commands(), vec![G13_4[2].to_vec()]);
}

#[test]
fn old_firmware_sends_13_8_and_13_9() {
    for (pid, parts) in [(0xFF01, 4), (0xFF02, 5)] {
        let m = model(0x03EB, pid);
        let frame = protocol::frame_form(Gen::G1, m, None).unwrap();
        assert_eq!(frame, Frame::Parts(parts));
        let (mut d, _, bench) = opened(m, Gen::G1, frame, answers(Gen::G1, Some(0)), QUICK);
        assert_eq!(
            bench.commands(),
            vec![G13_1.to_vec(), G13_2.to_vec(), G13_3.to_vec()]
        );
        d.start().unwrap();
        bench.io.clear();
        let mut esc = [BLACK; CELLS];
        esc[cell(0, 0)] = RED;
        d.write_frame(&colours_for(&d, &esc)).unwrap();
        let want: Vec<Vec<u8>> = std::iter::once(golden(G13_8))
            .chain((1..usize::from(parts)).map(g13_9))
            .collect();
        assert_eq!(bench.io.writes(), want, "{}", m.listed);
    }
}

// ---------------------------------------------------------------------------
// The allow-list.

/// Every lit product with every generation and frame form it may have.
fn cases() -> Vec<(&'static Model, Gen, Frame)> {
    let mut v = Vec::new();
    for m in MODELS.iter().filter(|m| m.lit) {
        if m.vid == models::VID_ATMEL {
            v.push((m, Gen::G1, Frame::Parts(m.g1_parts())));
        } else {
            for frame in [Frame::Whole, Frame::Split] {
                v.push((m, Gen::G2, frame));
            }
            for id in [0x05, 0x04] {
                v.push((m, Gen::G3, Frame::Numbered(id)));
            }
        }
    }
    v
}

/// The permits of all of them.
fn all_permits() -> Vec<Permits> {
    cases()
        .into_iter()
        .map(|(m, generation, frame)| permits(m, generation, frame))
        .collect()
}

fn feature(bytes: &[u8]) -> Report {
    Report {
        kind: Rk::Feature,
        bytes: bytes.to_vec(),
    }
}

/// Section 11's commands and the reads it leaves out.
const FORBIDDEN_COMMANDS: &[u8] = &[
    0x02, 0x08, 0x19, 0x2A, 0x2B, 0x2F, 0x35, 0x2C, 0x15, 0x16, 0x07, 0x17, 0x1D, 0x26, 0x2D, 0x2E,
    // Reads Candela doesn't need.
    0x00, 0x01, 0x03, 0x04, 0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x0E, 0x0F, 0x10, 0x11, 0x12, 0x14, 0x18,
    0x23, 0x24, 0x27, 0x28, 0x29, 0x30, 0x31, 0x32, 0x33, 0x34, 0x36, 0x37, 0x38, 0x39, 0x3A, 0x3B,
    // Removed from the firmware.
    0x05, 0x06, 0x1A, 0x1B, 0x1C, 0x22, 0x25,
    // One key's colour and its reset: described, not used.
    0x1E, 0x1F,
];

/// Section 11's data kinds.
const FORBIDDEN_KINDS: &[u8] = &[
    0x07, 0x08, 0x09, 0x0C, 0x0E, 0x0F, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1A,
    0x1B, 0x1C, 0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x0A, 0x0D, 0x10,
];

#[test]
fn only_section_6s_three_commands_go_out() {
    for p in all_permits() {
        let head = p.generation.head();
        for c in 0..=u8::MAX {
            let r = feature(&[head[0], head[1], head[2], c, 0, 0, 0, 0]);
            let ok = protocol::allowed(&r, p).is_ok();
            assert_eq!(ok, matches!(c, 0x21 | 0x13 | 0x20), "{r} on {p:?}");
        }
        for &c in FORBIDDEN_COMMANDS {
            let r = feature(&[head[0], head[1], head[2], c, 0, 0, 0, 0]);
            assert!(protocol::allowed(&r, p).is_err(), "{r}");
        }
        // The allowed ones only with four zero arguments, in 8 bytes.
        for c in Command::ALL {
            let good = protocol::command(p.generation, c);
            assert_eq!(protocol::allowed(&good, p), Ok(c.name()));
            for at in 4..8 {
                for v in [0x01, 0x80, 0xFF] {
                    let mut bad = good.clone();
                    bad.bytes[at] = v;
                    assert!(protocol::allowed(&bad, p).is_err(), "{bad}");
                }
            }
            let mut long = good.clone();
            long.bytes.push(0);
            let mut short = good.clone();
            short.bytes.pop();
            assert!(protocol::allowed(&long, p).is_err());
            assert!(protocol::allowed(&short, p).is_err());
        }
        // The other generations' form is refused (open question 3).
        let other = if p.generation == Gen::G3 {
            Gen::G2
        } else {
            Gen::G3
        };
        for c in Command::ALL {
            assert!(protocol::allowed(&protocol::command(other, c), p).is_err());
        }
        // 13.11, one key's colour: described, never sent.
        assert!(protocol::allowed(&feature(&G13_11), p).is_err());
    }
}

/// An otherwise good frame for `p` with data kind `kind`, as the reports that
/// carry it.
fn frame_of_kind(p: Permits, kind: u8) -> Vec<Report> {
    let mut reports = protocol::frame(p, &[BLACK; CELLS]);
    for r in &mut reports {
        if r.kind != Rk::Piece(1) && r.kind != Rk::Piece(2) && r.kind != Rk::Piece(3) {
            r.bytes[3] = kind;
        }
    }
    reports
}

#[test]
fn only_the_live_data_kind_goes_out() {
    for p in all_permits() {
        for kind in 0..=u8::MAX {
            for r in frame_of_kind(p, kind) {
                // Pieces 2 to 4 carry no data kind.
                if matches!(r.kind, Rk::Piece(1..)) {
                    continue;
                }
                let refused = protocol::allowed(&r, p).is_err();
                if kind == protocol::LIVE {
                    assert!(!refused, "{r} on {p:?}");
                } else {
                    // A G1 part's CRC no longer fits either; it must be refused
                    // for its kind alone, so the CRC is put right.
                    let mut r = r;
                    if let Frame::Parts(_) = p.frame {
                        let crc = protocol::crc16(&r.bytes[..127]);
                        r.bytes[127..].copy_from_slice(&crc.to_le_bytes());
                    }
                    let why = protocol::allowed(&r, p).unwrap_err();
                    assert!(why.contains("data kind"), "{why}");
                }
            }
        }
        for &kind in FORBIDDEN_KINDS {
            for r in frame_of_kind(p, kind) {
                if !matches!(r.kind, Rk::Piece(1..)) {
                    assert!(protocol::allowed(&r, p).is_err());
                }
            }
        }
    }
}

#[test]
fn g1_parts_only_with_the_boards_chip_and_register_pairs() {
    for (form, parts) in [(Form::Tenkeyless, 4u8), (Form::Full, 5)] {
        let p = Permits {
            generation: Gen::G1,
            frame: Frame::Parts(parts),
            lit: layouts::lit_g1_leds(form),
        };
        let base = protocol::frame(
            Permits {
                frame: Frame::Parts(5),
                ..p
            },
            &[BLACK; CELLS],
        );
        let mut part = base[0].bytes.clone();
        for chip in 0..=u8::MAX {
            for register in 0..=u8::MAX {
                (part[4], part[5]) = (chip, register);
                let crc = protocol::crc16(&part[..127]);
                part[127..].copy_from_slice(&crc.to_le_bytes());
                let r = Report {
                    kind: Rk::Output,
                    bytes: part.clone(),
                };
                let ours = G1_PAIRS[..usize::from(parts)].contains(&(chip, register));
                assert_eq!(
                    protocol::allowed(&r, p).is_ok(),
                    ours,
                    "{chip:02X} {register:02X}"
                );
            }
        }
        // The One never gets part 4, whose LEDs it hasn't.
        let part4 = &base[4];
        assert_eq!(protocol::allowed(part4, p).is_ok(), parts == 5);
    }
}

#[test]
fn g1_parts_with_a_wrong_crc_or_stray_values_are_refused() {
    let p = permits(model(0x03EB, 0xFF02), Gen::G1, Frame::Parts(5));
    let good = protocol::frame(p, &[BLACK; CELLS]).remove(0);
    let mut bad_crc = good.clone();
    bad_crc.bytes[127] ^= 1;
    assert!(protocol::allowed(&bad_crc, p).unwrap_err().contains("CRC"));
    // Data offsets 6 and 7 of a part belong to no LED (9.6); nor do 102 to 126.
    for at in [6 + 6, 6 + 7, 6 + 94, 102, 126] {
        let mut stray = good.clone();
        stray.bytes[at] = 0x10;
        let crc = protocol::crc16(&stray.bytes[..127]);
        stray.bytes[127..].copy_from_slice(&crc.to_le_bytes());
        assert!(protocol::allowed(&stray, p).is_err(), "offset {at}");
    }
    let mut short = good;
    short.bytes.pop();
    assert!(protocol::allowed(&short, p).is_err());
}

#[test]
fn colours_go_only_to_cells_the_board_may_light() {
    // A 60 % board has nothing in row 0 (9.3).
    let sixty = permits(model(0x31E3, 0x1300), Gen::G2, Frame::Whole);
    let mut g = [BLACK; CELLS];
    g[cell(0, 0)] = RED;
    let r = protocol::frame(sixty, &g).remove(0);
    assert!(protocol::allowed(&r, sixty).unwrap_err().contains("no LED"));
    // The full-size boards may light the cells beside the space bar (question 10).
    let full = permits(two_he(), Gen::G2, Frame::Whole);
    let mut g = [BLACK; CELLS];
    for side in SPACE_SIDES {
        g[side] = BLUE;
    }
    assert!(protocol::allowed(&protocol::frame(full, &g)[0], full).is_ok());
    // Cell (5,20) has no LED anywhere.
    let mut g = [BLACK; CELLS];
    g[cell(5, 20)] = WHITE;
    assert!(protocol::allowed(&protocol::frame(full, &g)[0], full).is_err());
}

#[test]
fn bytes_after_the_cells_must_be_zero() {
    let whole = permits(two_he(), Gen::G2, Frame::Whole);
    let mut r = protocol::frame(whole, &[BLACK; CELLS]).remove(0);
    r.bytes[256] = 1;
    assert!(protocol::allowed(&r, whole).is_err());
    let g3 = permits(two_he(), Gen::G3, Frame::Numbered(5));
    for at in [256, 300, 2046] {
        let mut r = protocol::frame(g3, &[BLACK; CELLS]).remove(0);
        r.bytes[at] = 1;
        assert!(protocol::allowed(&r, g3).is_err(), "{at}");
    }
    let split = permits(two_he(), Gen::G2, Frame::Split);
    let mut last = protocol::frame(split, &[BLACK; CELLS]).remove(3);
    last.bytes[64] = 1;
    assert!(protocol::allowed(&last, split).is_err());
}

#[test]
fn frames_go_only_in_the_boards_form() {
    let whole = permits(two_he(), Gen::G2, Frame::Whole);
    let split = permits(two_he(), Gen::G2, Frame::Split);
    let g3 = permits(two_he(), Gen::G3, Frame::Numbered(5));
    let one = protocol::frame(whole, &golden_grid()).remove(0);
    let pieces = protocol::frame(split, &golden_grid());
    assert!(protocol::allowed(&one, split).is_err());
    for p in &pieces {
        assert!(protocol::allowed(p, whole).is_err());
        assert!(protocol::allowed(p, g3).is_err());
    }
    // A piece only as the piece it is.
    let as_first = Report {
        kind: Rk::Piece(0),
        ..pieces[1].clone()
    };
    assert!(protocol::allowed(&as_first, split).is_err());
    let fifth = Report {
        kind: Rk::Piece(4),
        ..pieces[2].clone()
    };
    assert!(protocol::allowed(&fifth, split).is_err());
    // The G2 frame to a G3 board, and report 04 where 05 is the form.
    assert!(protocol::allowed(&one, g3).is_err());
    let or = protocol::frame(
        permits(two_he(), Gen::G3, Frame::Numbered(4)),
        &golden_grid(),
    );
    assert!(protocol::allowed(&or[0], g3).is_err());
    // No other report number carries a frame.
    for id in [0x01, 0x02, 0x03, 0x06] {
        let p = Permits {
            frame: Frame::Numbered(id),
            ..g3
        };
        let mut r = protocol::frame(g3, &golden_grid()).remove(0);
        r.bytes[0] = id;
        assert!(protocol::allowed(&r, p).is_err(), "{id}");
    }
}

#[test]
fn a_refused_report_never_reaches_the_board() {
    let p = permits(two_he(), Gen::G2, Frame::Whole);
    let io = MockIo::new();
    let mut port = Port {
        io: io.clone(),
        permits: p,
    };
    let save = feature(&[0x00, 0xD0, 0xDA, 0x08, 0, 0, 0, 0]);
    match port.send(&save) {
        Err(DeviceError::Protocol(why)) => assert!(why.contains("refused"), "{why}"),
        other => panic!("{other:?}"),
    }
    let mut kind_07 = protocol::frame(p, &[BLACK; CELLS]).remove(0);
    kind_07.bytes[3] = 0x07;
    assert!(port.send(&kind_07).is_err());
    assert!(io.sequence().is_empty());
}

#[test]
fn nothing_but_section_6_leaves_the_driver() {
    // Every board, generation and frame form, every layout it may report, a
    // session of frames and layout changes: the bench panics on anything the
    // allow-list refuses.
    let mut noise = Noise(0x2545_F491_4F6C_DD1D);
    for (m, generation, frame) in cases() {
        for code in [None, Some(0), Some(1), Some(2), Some(3), Some(4), Some(9)] {
            let (mut d, _, bench) = opened(m, generation, frame, answers(generation, code), QUICK);
            d.start().unwrap();
            for _ in 0..8 {
                d.write_frame(&noise.colours(d.total_leds())).unwrap();
            }
            for o in d.options() {
                if let candela_core::OptionKind::Choice { options } = &o.kind {
                    for choice in options.clone() {
                        d.set_option(&o.key, &serde_json::json!(choice)).unwrap();
                        d.write_frame(&noise.colours(d.total_leds())).unwrap();
                        d.write_frame(&vec![WHITE; d.total_leds()]).unwrap();
                    }
                }
            }
            d.stop().unwrap();
            let commands = bench.commands();
            assert!(commands.iter().all(|c| matches!(c[3], 0x21 | 0x13 | 0x20)));
            assert!(
                bench
                    .io
                    .writes()
                    .iter()
                    .all(|w| w[3] == protocol::LIVE || frame == Frame::Split)
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Replies and the open sequence.

#[test]
fn opening_takes_over_reads_the_layout_and_hands_back() {
    for (generation, frame, m) in [
        (Gen::G2, Frame::Whole, two_he()),
        (Gen::G3, Frame::Numbered(5), two_he()),
        (Gen::G1, Frame::Parts(5), model(0x03EB, 0xFF02)),
    ] {
        let (d, notes, bench) = opened(m, generation, frame, answers(generation, Some(1)), QUICK);
        let want: Vec<Vec<u8>> = [Command::TakeOver, Command::ReadConfig, Command::HandBack]
            .map(|c| protocol::command(generation, c).bytes)
            .to_vec();
        assert_eq!(bench.commands(), want, "{generation:?}");
        assert!(bench.io.writes().is_empty());
        assert_eq!(d.found, Some(Layout::Iso), "{generation:?}");
        assert!(notes.is_empty());
        // Every reply was read.
        assert_eq!(bench.waiting(), 0);
    }
}

#[test]
fn the_keypad_is_asked_nothing_at_open() {
    let uwu = model(0x31E3, 0x1510);
    let (d, notes, bench) = opened(uwu, Gen::G2, Frame::Split, answers(Gen::G2, Some(1)), QUICK);
    assert!(bench.commands().is_empty() && notes.is_empty());
    assert_eq!(d.total_leds(), 17);
    assert!(d.options().is_empty());
}

#[test]
fn a_late_reply_is_read_past() {
    // The takeover's reply comes late, just before the configuration block's.
    let mut a = answers(Gen::G2, Some(2));
    let late = reply(&[0xD0, 0xDA, 0x21, 0x88], 256);
    a[0].1.clear();
    a[1].1.insert(0, late);
    let (d, notes, _) = opened(two_he(), Gen::G2, Frame::Whole, a, QUICK);
    assert_eq!(d.found, Some(Layout::Jis));
    assert!(notes.is_empty());
}

#[test]
fn a_reply_in_several_reports_is_put_together() {
    // A board with short input reports: the code at offset 10 is in the second.
    let mut a = answers(Gen::G2, None);
    let mut whole = reply(&[0xD0, 0xDA, 0x13, 0x88], 256);
    whole[10] = 1;
    a[1].1 = whole.chunks(8).map(<[u8]>::to_vec).collect();
    let (d, _, bench) = opened(model(0x31E3, 0x1310), Gen::G2, Frame::Split, a, QUICK);
    assert_eq!(d.found, Some(Layout::Iso));
    assert_eq!(bench.waiting(), 0);
}

#[test]
fn g1_takes_the_first_reply_and_its_offset_9() {
    let mut a = answers(Gen::G1, None);
    let mut r = vec![0x5A; 128];
    r[9] = 1;
    r[10] = 0;
    a[1].1 = vec![r];
    let (d, _, _) = opened(model(0x03EB, 0xFF01), Gen::G1, Frame::Parts(4), a, QUICK);
    assert_eq!(d.found, Some(Layout::Iso));
}

#[test]
fn g3_takes_offset_10_of_a_reply_that_echoes_the_read() {
    let (d, notes, _) = opened(
        two_he(),
        Gen::G3,
        Frame::Numbered(5),
        answers(Gen::G3, Some(1)),
        QUICK,
    );
    assert_eq!((d.found, notes.len()), (Some(Layout::Iso), 0));
    // A reply in another form isn't guessed at (open question 2).
    let mut a = answers(Gen::G3, None);
    a[1].1 = vec![reply(&[0x01, 0xD1, 0xDA, 0x88, 0, 0, 0, 0, 0, 0, 1], 33)];
    let (d, notes, _) = opened(two_he(), Gen::G3, Frame::Numbered(5), a, QUICK);
    assert_eq!(d.found, None);
    assert_eq!(notes.len(), 1);
    assert_eq!(d.zones[0].led_count, 108);
}

#[test]
fn no_layout_or_an_unknown_one_means_ansi_and_a_note() {
    for code in [None, Some(5), Some(0xFF)] {
        let (d, notes, bench) = opened(
            two_he(),
            Gen::G2,
            Frame::Whole,
            answers(Gen::G2, code),
            QUICK,
        );
        assert_eq!(d.found, None);
        assert_eq!(d.layout(), Layout::Ansi);
        assert_eq!(d.zones[0].led_count, 108, "{code:?}");
        assert_eq!(notes.len(), 1);
        assert!(notes[0].contains("ANSI") && notes[0].contains("LED layout"));
        // The board still got its hand-back.
        assert_eq!(bench.commands().last().unwrap(), &G13_3.to_vec());
    }
    // No reply to anything: still opened.
    let silent = vec![(0x21, vec![]), (0x13, vec![]), (0x20, vec![])];
    let (d, notes, _) = opened(two_he(), Gen::G2, Frame::Whole, silent, QUICK);
    assert_eq!((d.found, notes.len()), (None, 1));
}

#[test]
fn layout_codes_are_section_7s() {
    let want = [
        Layout::Ansi,
        Layout::Iso,
        Layout::Jis,
        Layout::AnsiSplit,
        Layout::IsoSplit,
    ];
    for (code, l) in want.into_iter().enumerate() {
        assert_eq!(Layout::from_code(code as u8), Some(l));
    }
    for code in 5..=u8::MAX {
        assert_eq!(Layout::from_code(code), None);
    }
}

// ---------------------------------------------------------------------------
// Report lengths (sections 3 and 7).

/// A report descriptor with one vendor collection on `page`, declaring for each
/// report number its input, output and feature data bytes (0: none). Candela's
/// own bytes, made from the HID specification.
fn descriptor(page: u16, reports: &[(u8, usize, usize, usize)]) -> Vec<u8> {
    let [lo, hi] = page.to_le_bytes();
    let mut d = vec![0x06, lo, hi, 0x09, 0x01, 0xA1, 0x01];
    for &(id, input, output, feature) in reports {
        if id != 0 {
            d.extend([0x85, id]);
        }
        for (len, main) in [(input, 0x81), (output, 0x91), (feature, 0xB1)] {
            if len == 0 {
                continue;
            }
            d.extend([0x09, 0x01, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08]);
            if len < 256 {
                d.extend([0x95, len as u8]);
            } else {
                d.extend([0x96, len as u8, (len >> 8) as u8]);
            }
            d.extend([main, 0x02]);
        }
    }
    d.push(0xC0);
    d
}

/// Section 3's table: the captured 60HE ARM on G3.
fn captured_g3() -> Vec<u8> {
    descriptor(
        0xFF55,
        &[
            (1, 32, 32, 7),
            (2, 62, 62, 0),
            (3, 254, 254, 0),
            (4, 510, 510, 0),
            (5, 1022, 1022, 0),
            (6, 2046, 2046, 0),
        ],
    )
}

#[test]
fn g3_frames_go_in_report_05() {
    let arm = model(0x31E3, 0x1310);
    let declared = protocol::declared_outputs(&captured_g3(), 0xFF55).unwrap();
    assert_eq!(
        declared,
        vec![(1, 32), (2, 62), (3, 254), (4, 510), (5, 1022), (6, 2046)]
    );
    assert_eq!(
        protocol::frame_form(Gen::G3, arm, Some(&declared)),
        Ok(Frame::Numbered(5))
    );
    // No descriptor, or nothing on the settings page: report 05 too.
    assert_eq!(
        protocol::frame_form(Gen::G3, arm, None),
        Ok(Frame::Numbered(5))
    );
    assert_eq!(protocol::declared_outputs(&captured_g3(), 0x1337), None);
    assert_eq!(
        protocol::declared_outputs(&[0x05, 0x01, 0xA1], 0xFF55),
        None
    );
    // Report 04 only where there is no 05 and 04 holds a frame.
    let up_to_4 = descriptor(0xFF55, &[(1, 32, 32, 7), (4, 510, 510, 0)]);
    let d = protocol::declared_outputs(&up_to_4, 0xFF55).unwrap();
    assert_eq!(
        protocol::frame_form(Gen::G3, arm, Some(&d)),
        Ok(Frame::Numbered(4))
    );
    // The SDK's reading, where report 04 is 254 bytes, without a 05: no frame.
    let short = descriptor(0xFF55, &[(1, 32, 32, 7), (4, 254, 254, 0)]);
    let d = protocol::declared_outputs(&short, 0xFF55).unwrap();
    assert!(protocol::frame_form(Gen::G3, arm, Some(&d)).is_err());
    let none = descriptor(0xFF55, &[(1, 32, 0, 7)]);
    let d = protocol::declared_outputs(&none, 0xFF55).unwrap();
    assert!(protocol::frame_form(Gen::G3, arm, Some(&d)).is_err());
}

#[test]
fn g2_frames_split_by_the_declared_output_length() {
    let plain = two_he();
    let arm = model(0x31E3, 0x1230);
    let form = |m, out: usize| {
        let d = descriptor(0x1337, &[(0, 256, out, 7)]);
        let declared = protocol::declared_outputs(&d, 0x1337).unwrap();
        protocol::frame_form(Gen::G2, m, Some(&declared))
    };
    // The descriptor overrides section 2's mark.
    assert_eq!(form(plain, 64), Ok(Frame::Split));
    assert_eq!(form(arm, 256), Ok(Frame::Whole));
    assert!(form(plain, 128).is_err());
    assert!(form(plain, 0).is_err());
    // Without a descriptor, section 2's mark.
    assert_eq!(protocol::frame_form(Gen::G2, plain, None), Ok(Frame::Whole));
    assert_eq!(protocol::frame_form(Gen::G2, arm, None), Ok(Frame::Split));
    for pid in [0x1230, 0x1310, 0x1320, 0x1510] {
        assert!(model(0x31E3, pid).split, "{pid:04x}");
    }
    // Only the settings collection counts, not a keyboard's LED report beside it.
    let mut both = vec![
        0x05, 0x01, 0x09, 0x06, 0xA1, 0x01, 0x85, 0x01, 0x05, 0x08, 0x19, 0x01, 0x29, 0x05, 0x15,
        0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x05, 0x91, 0x02, 0xC0,
    ];
    both.extend(descriptor(0xFF55, &[(5, 1022, 1022, 0)]));
    let declared = protocol::declared_outputs(&both, 0xFF55).unwrap();
    assert_eq!(declared, vec![(5, 1022)]);
    assert_eq!(
        protocol::declared_outputs(&both, 0x0001).unwrap(),
        vec![(1, 1)]
    );
    // G1 sends its parts whatever the descriptor says.
    assert_eq!(
        protocol::frame_form(Gen::G1, model(0x03EB, 0xFF01), Some(&declared)),
        Ok(Frame::Parts(4))
    );
}

// ---------------------------------------------------------------------------
// Layouts (section 9).

fn count(form: Form, layout: Layout) -> usize {
    layouts::keys(form, layout).len()
}

#[test]
fn boards_have_section_9s_cells() {
    // 9.1: 110 cells; 108 keys on ANSI, 109 on ISO (question 9).
    assert_eq!(layouts::board(Form::Full).len(), 110);
    assert_eq!(count(Form::Full, Layout::Ansi), 108);
    assert_eq!(count(Form::Full, Layout::Iso), 109);
    // 9.2: 89 cells; 87 and 88.
    assert_eq!(layouts::board(Form::Tenkeyless).len(), 89);
    assert_eq!(count(Form::Tenkeyless, Layout::Ansi), 87);
    assert_eq!(count(Form::Tenkeyless, Layout::Iso), 88);
    // 9.3: 67 cells: 61 keys on ANSI, 62 on ISO, and four LEDs under the space bar.
    assert_eq!(layouts::board(Form::Sixty).len(), 67);
    assert_eq!(count(Form::Sixty, Layout::Ansi), 61 + 4);
    assert_eq!(count(Form::Sixty, Layout::Iso), 62 + 4);
    // 9.4: 94 cells: 84 keys on ANSI, two ISO-only, four JIS-only, four LEDs.
    assert_eq!(layouts::board(Form::Eighty).len(), 94);
    assert_eq!(count(Form::Eighty, Layout::Ansi), 84 + 4);
    assert_eq!(count(Form::Eighty, Layout::Iso), 84 + 2 + 4);
    assert_eq!(count(Form::Eighty, Layout::Jis), 84 + 4 + 4);
    // 9.5: 17 LEDs.
    assert_eq!(layouts::board(Form::Keypad).len(), 17);
    assert_eq!(count(Form::Keypad, Layout::Iso), 17);
    // 13.5's cells.
    let full = layouts::board(Form::Full);
    let at = |name: &str| full.iter().find(|k| k.name == name).unwrap().cell();
    assert_eq!(
        [at("Esc"), at("W"), at("KP Enter"), at("Space")],
        [0, 44, 104, 111]
    );
    assert_eq!(layouts::SPACE, 111);
}

#[test]
fn cells_and_names_are_unique_and_inside_the_grid() {
    for form in [
        Form::Full,
        Form::Tenkeyless,
        Form::Sixty,
        Form::Eighty,
        Form::Keypad,
    ] {
        let b = layouts::board(form);
        let cells: BTreeSet<usize> = b.iter().map(Key::cell).collect();
        assert_eq!(cells.len(), b.len(), "{form:?}");
        assert!(
            b.iter()
                .all(|k| usize::from(k.row) < 6 && usize::from(k.col) < 21)
        );
        for l in Layout::choices(true) {
            let keys = layouts::keys(form, *l);
            let names: BTreeSet<&str> = keys.iter().map(|k| k.name).collect();
            assert_eq!(names.len(), keys.len(), "{form:?} {l:?}");
            // In frame order.
            assert!(keys.windows(2).all(|w| w[0].cell() < w[1].cell()));
            // The zone maps every LED to its cell.
            let z = layouts::zone(form, &keys);
            assert_eq!((z.led_count, z.led_names.len()), (keys.len(), keys.len()));
            let ZoneLayout::Matrix { width, height, map } = &z.layout else {
                panic!("{form:?}: no matrix");
            };
            assert_eq!(map.len(), usize::from(*width) * usize::from(*height));
            assert_eq!(map.iter().flatten().count(), keys.len());
            let top = usize::from(form == Form::Sixty);
            for (i, k) in keys.iter().enumerate() {
                let at = (usize::from(k.row) - top) * usize::from(*width) + usize::from(k.col);
                assert_eq!(map[at], Some(i as u16));
            }
        }
    }
    // The 60 % boards leave frame row 0 out (9.3).
    assert!(layouts::board(Form::Sixty).iter().all(|k| k.row >= 1));
    let keypad = layouts::keys(Form::Keypad, Layout::Ansi);
    let z = layouts::zone(Form::Keypad, &keypad);
    assert!(matches!(
        z.layout,
        ZoneLayout::Matrix {
            width: 7,
            height: 5,
            ..
        }
    ));
}

#[test]
fn open_cells_stay_dark() {
    let cells =
        |form, l| -> BTreeSet<usize> { layouts::keys(form, l).iter().map(Key::cell).collect() };
    // ISO: the backslash cell above Enter is presumably unused (question 9).
    assert!(!cells(Form::Full, Layout::Iso).contains(&cell(2, 13)));
    assert!(cells(Form::Full, Layout::Iso).contains(&cell(3, 12)));
    assert!(!cells(Form::Full, Layout::Ansi).contains(&cell(4, 1)));
    // JIS on the full-size, tenkeyless and 60 % boards: only the cells ANSI and
    // ISO share (question 11).
    for form in [Form::Full, Form::Tenkeyless, Form::Sixty] {
        let jis = cells(form, Layout::Jis);
        let shared: BTreeSet<usize> = cells(form, Layout::Ansi)
            .intersection(&cells(form, Layout::Iso))
            .copied()
            .collect();
        assert_eq!(jis, shared, "{form:?}");
    }
    // The 80HE's backslash isn't marked ANSI-only in 9.4: on every layout.
    for l in [Layout::Ansi, Layout::Iso, Layout::Jis] {
        assert!(cells(Form::Eighty, l).contains(&cell(2, 14)));
    }
    // A split space bar: the bottom row between the Alt keys (question 11).
    let split = cells(Form::Sixty, Layout::AnsiSplit);
    assert_eq!(split.len(), 65 - 5);
    for col in 3..=9 {
        assert!(!split.contains(&cell(5, col)));
    }
    assert!(split.contains(&cell(5, 2)) && split.contains(&cell(5, 10)));
}

/// Section 9.6's table and value offsets, as the description prints them.
const SECTION_9_6: &str = "
| 0 | 0, –, 11, 12, 23, 24, 36, 47, 85, 84, 49, 48, 59, 61, 73, 81, 80, 113, 114, 115, 116 |
| 1 | 2, 1, 14, 13, 26, 25, 35, 38, 37, 87, 86, 95, 51, 63, 75, 72, 74, 96, 97, 98, 99 |
| 2 | 3, 4, 15, 16, 27, 28, 39, 42, 40, 88, 89, 52, 53, 71, 76, 83, 77, 102, 103, 104, 100 |
| 3 | 5, 6, 17, 18, 29, 30, 41, 46, 44, 90, 93, 54, 57, 65, –, –, –, 105, 106, 107, – |
| 4 | 9, 8, 19, 20, 31, 34, 32, 45, 43, 91, 92, 55, –, 66, –, 78, –, 108, 109, 110, 101 |
| 5 | 10, 22, 21, –, –, –, 33, –, –, –, 94, 58, 67, 68, 70, 79, 82, –, 111, 112, – |";
const SECTION_9_6_OFFSETS: &str =
    "0, 1, 2, 3, 4, 5, 8, 9, 10, 11, 12, 13, 48, 49, 50, 51, 52, 53, 56, 57, 58, 59, 60, 61";

#[test]
fn the_g1_tables_are_9_6s_as_printed() {
    let rows: Vec<Vec<Option<u8>>> = SECTION_9_6
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let cols = l.trim().trim_matches('|').split('|').nth(1).unwrap();
            cols.split(',').map(|v| v.trim().parse().ok()).collect()
        })
        .collect();
    assert_eq!(rows.len(), 6);
    for (row, cols) in rows.iter().enumerate() {
        assert_eq!(cols.len(), 21);
        for (col, &n) in cols.iter().enumerate() {
            assert_eq!(
                layouts::g1_led(cell(row as u8, col as u8)),
                n,
                "({row},{col})"
            );
        }
    }
    let offsets: Vec<u8> = SECTION_9_6_OFFSETS
        .split(',')
        .map(|v| v.trim().parse().unwrap())
        .collect();
    assert_eq!(offsets, protocol::G1_OFFSETS);
}

#[test]
fn keys_sit_in_section_9s_cells() {
    let at = |form, name: &str| {
        layouts::board(form)
            .iter()
            .find(|k| k.name == name)
            .map(|k| (k.row, k.col))
    };
    let full = [
        ("Esc", (0, 0)),
        ("F1", (0, 2)),
        ("F12", (0, 13)),
        ("Print", (0, 14)),
        ("Pause", (0, 15)),
        ("Scroll Lock", (0, 16)),
        ("A1", (0, 17)),
        ("A3", (0, 19)),
        ("Mode", (0, 20)),
        ("`", (1, 0)),
        ("0", (1, 10)),
        ("Backspace", (1, 13)),
        ("PgUp", (1, 16)),
        ("NumLock", (1, 17)),
        ("KP -", (1, 20)),
        ("P", (2, 10)),
        ("\\", (2, 13)),
        ("PgDn", (2, 16)),
        ("KP +", (2, 20)),
        ("L", (3, 9)),
        ("#", (3, 12)),
        ("Enter", (3, 13)),
        ("KP 6", (3, 19)),
        ("\\ (ISO)", (4, 1)),
        ("M", (4, 8)),
        ("/", (4, 11)),
        ("Right Shift", (4, 13)),
        ("Up", (4, 15)),
        ("KP Enter", (4, 20)),
        ("Left Alt", (5, 2)),
        ("Space", (5, 6)),
        ("Right Alt", (5, 10)),
        ("Fn", (5, 12)),
        ("Right Ctrl", (5, 13)),
        ("Right", (5, 16)),
        ("KP 0", (5, 18)),
        ("KP .", (5, 19)),
    ];
    for (name, cell) in full {
        assert_eq!(at(Form::Full, name), Some(cell), "{name}");
    }
    // 9.2: the One's Mode key where the Two has Scroll Lock, nothing right of it.
    assert_eq!(at(Form::Tenkeyless, "Mode"), Some((0, 16)));
    assert_eq!(at(Form::Tenkeyless, "Scroll Lock"), None);
    assert!(layouts::board(Form::Tenkeyless).iter().all(|k| k.col <= 16));
    let sixty = [
        ("Esc", (1, 0)),
        ("Backspace", (1, 13)),
        ("\\", (2, 13)),
        ("Enter", (3, 13)),
        ("Right Shift", (4, 13)),
        ("Space 2", (5, 4)),
        ("Space 3", (5, 5)),
        ("Space", (5, 6)),
        ("Space 4", (5, 7)),
        ("Space 5", (5, 8)),
        ("Right Alt", (5, 10)),
        ("Menu", (5, 11)),
        ("Right Ctrl", (5, 12)),
        ("Fn", (5, 13)),
    ];
    for (name, cell) in sixty {
        assert_eq!(at(Form::Sixty, name), Some(cell), "{name}");
    }
    let eighty = [
        ("F8", (0, 8)),
        ("F9", (0, 10)),
        ("F12", (0, 13)),
        ("Mode", (0, 14)),
        ("Print", (0, 15)),
        ("Pause", (0, 16)),
        ("Yen", (1, 13)),
        ("Backspace", (1, 14)),
        ("Home", (1, 16)),
        ("\\", (2, 14)),
        ("End", (2, 16)),
        ("#", (3, 12)),
        ("Enter", (3, 14)),
        ("Ro", (4, 13)),
        ("Right Shift", (4, 14)),
        ("Up", (4, 15)),
        ("Muhenkan", (5, 3)),
        ("Henkan", (5, 9)),
        ("Fn", (5, 12)),
        ("Left", (5, 14)),
        ("Right", (5, 16)),
    ];
    for (name, cell) in eighty {
        assert_eq!(at(Form::Eighty, name), Some(cell), "{name}");
    }
    assert_eq!(at(Form::Eighty, "PgUp"), None);
    for (row, col) in [
        (0, 9),
        (2, 13),
        (3, 13),
        (3, 15),
        (3, 16),
        (4, 12),
        (4, 16),
        (5, 13),
    ] {
        assert!(
            layouts::board(Form::Eighty)
                .iter()
                .all(|k| (k.row, k.col) != (row, col)),
            "({row},{col})"
        );
    }
    let keypad = [
        ("Key 1", (2, 1)),
        ("Key 2", (2, 3)),
        ("Key 3", (2, 5)),
        ("Top 1", (0, 0)),
        ("Top 4", (0, 6)),
        ("Left 3", (3, 0)),
        ("Right 1", (1, 6)),
        ("Bottom 2", (4, 2)),
        ("Bottom 3", (4, 4)),
    ];
    for (name, cell) in keypad {
        assert_eq!(at(Form::Keypad, name), Some(cell), "{name}");
    }
    // The keypad's buttons without LEDs.
    for col in 2..=4 {
        assert!(
            layouts::board(Form::Keypad)
                .iter()
                .all(|k| (k.row, k.col) != (3, col))
        );
    }
}

#[test]
fn the_g1_led_numbers_are_9_6s() {
    let mut seen = BTreeSet::new();
    for (row, cols) in G1_LEDS.iter().enumerate() {
        for (col, &n) in cols.iter().enumerate() {
            if n == 0xFF {
                continue;
            }
            assert!(usize::from(n) < layouts::G1_LED_COUNT);
            assert!(seen.insert(n), "LED {n} twice");
            // The One's columns 0 to 16 hold its numbers 0 to 95.
            assert_eq!(col <= 16, n <= 95, "({row},{col})");
        }
    }
    assert_eq!(seen.len(), 110);
    assert!(!seen.contains(&7) && !seen.contains(&62));
    // The cells with an LED number are the Two's keys, and the One's columns.
    let numbered: BTreeSet<usize> = (0..CELLS)
        .filter(|&c| layouts::g1_led(c).is_some())
        .collect();
    let two: BTreeSet<usize> = layouts::board(Form::Full).iter().map(Key::cell).collect();
    assert_eq!(numbered, two);
    let one: BTreeSet<usize> = layouts::board(Form::Tenkeyless)
        .iter()
        .map(Key::cell)
        .collect();
    let numbered_one: BTreeSet<usize> = numbered.into_iter().filter(|c| c % 21 <= 16).collect();
    assert_eq!(numbered_one, one);
    // The One's LED numbers end at 95: nothing for part 4.
    assert_eq!(layouts::lit_g1_leds(Form::Tenkeyless) >> 96, 0);
    assert_ne!(layouts::lit_g1_leds(Form::Full) >> 96, 0);
}

#[test]
fn the_space_bars_sides_follow_question_10() {
    // Full size: the space bar's colour, in cells that are no LEDs of their own.
    let (mut d, bench) = started(two_he(), Frame::Whole, 0);
    assert!(SPACE_SIDES.iter().all(|c| !d.cells.contains(c)));
    let mut g = [BLACK; CELLS];
    g[SPACE] = Rgb::new(0x80, 0x80, 0x80);
    d.write_frame(&colours_for(&d, &g)).unwrap();
    let w = &bench.io.writes()[0];
    for c in SPACE_SIDES.into_iter().chain([SPACE]) {
        assert_eq!(&w[4 + 2 * c..6 + 2 * c], &[0x10, 0x84], "cell {c}");
    }
    // 60 % and 80 %: four LEDs of their own.
    for pid in [0x1300, 0x1400] {
        let (mut d, bench) = started(model(0x31E3, pid), Frame::Whole, 0);
        assert!(SPACE_SIDES.iter().all(|c| d.cells.contains(c)));
        let mut g = [BLACK; CELLS];
        g[SPACE] = WHITE;
        d.write_frame(&colours_for(&d, &g)).unwrap();
        let w = &bench.io.writes()[0];
        for c in SPACE_SIDES {
            assert_eq!(&w[4 + 2 * c..6 + 2 * c], &[0, 0]);
        }
        let names = &d.zones()[0].led_names;
        assert!(
            ["Space", "Space 2", "Space 5"]
                .iter()
                .all(|n| names.contains(&n.to_string()))
        );
    }
}

#[test]
fn the_layout_option_follows_the_board_and_the_user() {
    let (mut d, _, _) = opened(
        two_he(),
        Gen::G2,
        Frame::Whole,
        answers(Gen::G2, Some(1)),
        QUICK,
    );
    let o = d.options().remove(0);
    assert_eq!(
        (o.key.as_str(), o.value.as_str()),
        (OPT_LAYOUT, Some(LAYOUT_AUTO))
    );
    assert_eq!(o.group.as_deref(), Some(OPTION_GROUP_LAYOUT));
    assert!(
        o.help.contains("ISO, as the keyboard reported"),
        "{}",
        o.help
    );
    assert_eq!(d.zones()[0].led_count, 109);
    d.set_option(OPT_LAYOUT, &serde_json::json!("ANSI"))
        .unwrap();
    assert_eq!(d.zones()[0].led_count, 108);
    assert_eq!(d.options()[0].value, serde_json::json!("ANSI"));
    d.set_option(OPT_LAYOUT, &serde_json::json!(LAYOUT_AUTO))
        .unwrap();
    assert_eq!(d.zones()[0].led_count, 109);
    assert!(
        d.set_option(OPT_LAYOUT, &serde_json::json!("Dvorak"))
            .is_err()
    );
    assert!(d.set_option("brightness", &serde_json::json!(1)).is_err());
    // Only the 60HE v2 offers the split space bars.
    let choices = |d: &Wooting<Bench>| match &d.options()[0].kind {
        candela_core::OptionKind::Choice { options } => options.clone(),
        _ => panic!(),
    };
    assert_eq!(choices(&d), ["Automatic", "ANSI", "ISO", "JIS"]);
    let v2 = model(0x31E3, 0x1340);
    let (mut d, _, _) = opened(v2, Gen::G2, Frame::Whole, answers(Gen::G2, Some(3)), QUICK);
    assert_eq!(choices(&d).len(), 6);
    assert_eq!(d.found, Some(Layout::AnsiSplit));
    assert_eq!(d.zones()[0].led_count, 60);
    d.set_option(OPT_LAYOUT, &serde_json::json!("ISO")).unwrap();
    assert_eq!(d.zones()[0].led_count, 66);
}

// ---------------------------------------------------------------------------
// Limits (section 8) and the rest of section 7.

#[test]
fn no_keepalive_and_no_more_than_one_frame_every_16_ms() {
    let (d, _, _) = opened(
        two_he(),
        Gen::G2,
        Frame::Whole,
        answers(Gen::G2, Some(0)),
        QUICK,
    );
    let caps = d.capabilities();
    assert_eq!(caps.keepalive_ms, None);
    assert!(caps.output.max_fps().unwrap() <= 1000.0 / 16.0);
    assert_eq!(d.resend(), Resend::NEVER);
    assert_eq!(Timing::REAL.frame_gap, Duration::from_millis(16));
    assert_eq!(Timing::REAL.settle, Duration::from_millis(50));
    assert_eq!(Timing::REAL.reply, Duration::from_millis(1000));
}

#[test]
fn frames_wait_for_the_takeover_and_each_other() {
    let timing = Timing {
        reply: Duration::ZERO,
        settle: Duration::from_millis(50),
        frame_gap: Duration::from_millis(16),
    };
    let (mut d, _, bench) = opened(
        two_he(),
        Gen::G2,
        Frame::Whole,
        answers(Gen::G2, Some(0)),
        timing,
    );
    let t = Instant::now();
    d.start().unwrap();
    d.write_frame(&vec![RED; d.total_leds()]).unwrap();
    assert!(t.elapsed() >= Duration::from_millis(50));
    let t = Instant::now();
    d.write_frame(&vec![GREEN; d.total_leds()]).unwrap();
    d.write_frame(&vec![BLUE; d.total_leds()]).unwrap();
    assert!(t.elapsed() >= Duration::from_millis(32));
    assert_eq!(bench.io.writes().len(), 3);
}

#[test]
fn a_frame_goes_out_only_when_a_colour_changed() {
    let (mut d, bench) = started(two_he(), Frame::Whole, 0);
    let mut colours = vec![RED; d.total_leds()];
    d.write_frame(&colours).unwrap();
    d.write_frame(&colours).unwrap();
    assert_eq!(bench.io.writes().len(), 1);
    colours[5] = GREEN;
    d.write_frame(&colours).unwrap();
    assert_eq!(bench.io.writes().len(), 2);
    // Forgotten, or after a new start, it goes out whole.
    d.forget_shown();
    d.write_frame(&colours).unwrap();
    assert_eq!(bench.io.writes().len(), 3);
    d.stop().unwrap();
    d.start().unwrap();
    d.write_frame(&colours).unwrap();
    assert_eq!(bench.io.writes().len(), 4);
    // Nothing is read back after a frame (section 7).
    bench.io.push_reply(vec![0xD0, 0xDA, 0x99]);
    colours[5] = BLUE;
    d.write_frame(&colours).unwrap();
    assert_eq!(bench.waiting(), 1);
    assert!(d.write_frame(&colours[1..]).is_err());
}

#[test]
fn start_takes_over_and_stop_hands_back() {
    let (mut d, _, bench) = opened(
        two_he(),
        Gen::G2,
        Frame::Whole,
        answers(Gen::G2, Some(0)),
        QUICK,
    );
    bench.io.clear();
    d.start().unwrap();
    assert_eq!(bench.commands(), vec![G13_1.to_vec()]);
    assert_eq!(bench.waiting(), 0);
    bench.io.clear();
    d.stop().unwrap();
    assert_eq!(bench.commands(), vec![G13_3.to_vec()]);
    assert!(bench.io.writes().is_empty());
    assert!(
        d.capabilities()
            .notes
            .iter()
            .any(|n| n.contains("saves nothing"))
    );
}

#[test]
fn a_failed_write_or_read_means_open_it_again() {
    let (mut d, bench) = started(two_he(), Frame::Whole, 0);
    bench.fail();
    assert!(matches!(
        d.write_frame(&vec![RED; d.total_leds()]),
        Err(DeviceError::Disconnected)
    ));
    assert!(matches!(d.start(), Err(DeviceError::Disconnected)));
    assert!(matches!(d.stop(), Err(DeviceError::Disconnected)));
    // At open too.
    let bench = Bench::new(
        permits(two_he(), Gen::G2, Frame::Whole),
        answers(Gen::G2, Some(0)),
    );
    bench.fail();
    let opened = Wooting::connect(bench, two_he(), Gen::G2, Frame::Whole, meta(), QUICK);
    assert!(matches!(opened, Err(DeviceError::Disconnected)));
}

#[test]
fn the_device_says_what_it_is() {
    let (d, _, _) = opened(
        model(0x31E3, 0x1400),
        Gen::G3,
        Frame::Numbered(5),
        answers(Gen::G3, Some(0)),
        QUICK,
    );
    let info = d.info();
    assert_eq!(
        (
            info.name.as_str(),
            info.vendor.as_str(),
            info.driver.as_str()
        ),
        ("Wooting 80HE", "Wooting", DRIVER)
    );
    assert_eq!(info.kind, DeviceKind::Keyboard);
    assert_eq!(d.zones().len(), 1);
    assert_eq!(d.zones()[0].name, "Keys");
    assert_eq!(d.total_leds(), 88);
}
