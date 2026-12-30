//! The messages Candela sends (section 6), the allow-list every report passes
//! right before it goes out, the frame encodings (sections 4.3 to 4.5), the CRC
//! (section 5), the replies (section 4.2) and the report lengths a descriptor
//! declares (sections 3 and 7).
//!
//! Offsets are hidapi buffer offsets, report number first, as in the
//! description.

use super::layouts::{self, CELLS, G1_COPIES, G1_LED_COUNT};
use super::models::Model;
use crate::hid_lamparray::descriptor;
use candela_core::Rgb;

/// Firmware generation (section 3), from the settings collection's usage page,
/// never from the model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Gen {
    /// Old firmware, under Atmel's vendor id.
    G1,
    /// Firmware 2.0 to 2.11.
    G2,
    /// Firmware 2.12 and later.
    G3,
}

impl Gen {
    /// The report number and marker a command starts with (4.1).
    pub fn head(self) -> [u8; 3] {
        match self {
            Gen::G1 | Gen::G2 => [0x00, 0xD0, 0xDA],
            Gen::G3 => [0x01, 0xD1, 0xDA],
        }
    }

    /// The marker of a frame (4.3, 4.5).
    fn marker(self) -> [u8; 2] {
        let [_, a, b] = self.head();
        [a, b]
    }

    /// For the log: the firmware the generation stands for (section 10).
    pub fn firmware(self) -> &'static str {
        match self {
            Gen::G1 => "old firmware",
            Gen::G2 => "firmware 2.0 to 2.11",
            Gen::G3 => "firmware 2.12 or later",
        }
    }
}

/// The commands Candela sends (section 6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Command {
    /// The board shows the host's colours from now on.
    TakeOver,
    /// Read the configuration block, for the layout.
    ReadConfig,
    /// Back to the lighting of the active profile.
    HandBack,
}

impl Command {
    pub const ALL: [Command; 3] = [Command::TakeOver, Command::ReadConfig, Command::HandBack];

    pub fn byte(self) -> u8 {
        match self {
            Command::TakeOver => 0x21,
            Command::ReadConfig => 0x13,
            Command::HandBack => 0x20,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Command::TakeOver => "takeover",
            Command::ReadConfig => "configuration read",
            Command::HandBack => "hand-back",
        }
    }
}

/// A command's hidapi buffer (4.1).
pub(super) const COMMAND_LEN: usize = 8;
/// The data kind of live colours (4.3, 4.5). Every other kind writes settings
/// or profiles (section 11).
pub(super) const LIVE: u8 = 0x0B;
/// A G2 frame (4.3): 256 data bytes after the report number.
pub(super) const G2_FRAME_LEN: usize = 257;
/// A split G2 frame's pieces (4.4): four of 64 data bytes each.
pub(super) const PIECES: usize = 4;
pub(super) const PIECE_LEN: usize = 65;
const PIECE_DATA: usize = PIECE_LEN - 1;
/// G3 frames (4.3 and 13.7): report 05 in 2047 bytes, as the SDK sends it, or
/// report 04 in 2046 bytes, as OpenRGB does.
pub(super) const G3_FRAME_LEN_05: usize = 2047;
pub(super) const G3_FRAME_LEN_04: usize = 2046;
/// A frame's data bytes that carry something: the marker, the data kind and 126
/// cells of two bytes. A report must hold that many to take a frame (section 7).
pub(super) const FRAME_DATA: usize = 3 + 2 * CELLS;
/// A G1 colour part (4.5): 129 bytes, the values from offset 6, zeros from 102,
/// the CRC at 127 and 128.
pub(super) const PART_LEN: usize = 129;
const PART_VALUES: usize = 6;
const PART_CRC: usize = 127;
/// The LED driver chip and first register of each G1 part (4.5). No other pair
/// is ever sent (section 11).
pub(super) const G1_PAIRS: [(u8, u8); 5] = [
    (0x00, 0x00),
    (0x00, 0x60),
    (0x01, 0x00),
    (0x01, 0x60),
    (0x02, 0x00),
];
/// LEDs per G1 part.
const PER_PART: usize = 24;
/// Where an LED's red value goes in its part, by its place in the part (9.6):
/// green 16 and blue 32 bytes later, data offset 0 being buffer offset 6.
pub(super) const G1_OFFSETS: [u8; PER_PART] = [
    0, 1, 2, 3, 4, 5, 8, 9, 10, 11, 12, 13, 48, 49, 50, 51, 52, 53, 56, 57, 58, 59, 60, 61,
];
/// Bytes a reply has (sections 3 and 4.2): 128 on G1, 256 on G2, maybe in
/// several reads. A G3 reply is one report.
const G1_REPLY_LEN: usize = 128;
const G2_REPLY_LEN: usize = 256;

/// How a board takes a frame (sections 4.3 to 4.5 and 7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Frame {
    /// G1: this many colour parts (4.5).
    Parts(u8),
    /// G2: one output report (4.3).
    Whole,
    /// G2: four pieces (4.4).
    Split,
    /// G3: one output report with this number, 05 or 04 (4.3).
    Numbered(u8),
}

/// What may go out to one board: checked before every write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Permits {
    pub generation: Gen,
    pub frame: Frame,
    /// What may carry a colour, as bits: on G2 and G3 the frame cells of the
    /// board's LEDs, on G1 its LED numbers.
    pub lit: u128,
}

/// What a report is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// A command.
    Feature,
    /// A frame, or one G1 colour part.
    Output,
    /// Piece n (0 to 3) of a split frame.
    Piece(u8),
}

/// A report as it goes out: the whole hidapi buffer, report number first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Report {
    pub kind: Kind,
    pub bytes: Vec<u8>,
}

impl std::fmt::Display for Report {
    /// "feature report 00 D0 DA 21": its first bytes, enough to tell it apart.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let kind = match self.kind {
            Kind::Feature => "feature report".to_string(),
            Kind::Output => "output report".to_string(),
            Kind::Piece(n) => format!("frame piece {}", n + 1),
        };
        let end = self.bytes.len().min(8);
        let more = if self.bytes.len() > end { " …" } else { "" };
        write!(f, "{kind} {}{more}", hex(&self.bytes[..end]))
    }
}

/// Bytes as "D0 DA 13".
pub(super) fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

// ---------------------------------------------------------------------------
// Messages.

/// A command of section 6: report number and marker, the command, four zero
/// arguments.
pub(super) fn command(generation: Gen, c: Command) -> Report {
    let mut bytes = vec![0u8; COMMAND_LEN];
    bytes[..3].copy_from_slice(&generation.head());
    bytes[3] = c.byte();
    Report {
        kind: Kind::Feature,
        bytes,
    }
}

/// A colour in the 16 bits of 4.3: the top 5, 6 and 5 bits of red, green and
/// blue; the lower bits are dropped, not rounded.
pub(super) fn rgb565(c: Rgb) -> u16 {
    (u16::from(c.r >> 3) << 11) | (u16::from(c.g >> 2) << 5) | u16::from(c.b >> 3)
}

/// The 256 data bytes of a G2 or G3 frame (4.3): the marker, the live data
/// kind, every cell's colour low byte first, a zero.
fn frame_data(generation: Gen, grid: &[Rgb; CELLS]) -> Vec<u8> {
    let mut d = Vec::with_capacity(FRAME_DATA + 1);
    d.extend_from_slice(&generation.marker());
    d.push(LIVE);
    for &c in grid {
        d.extend_from_slice(&rgb565(c).to_le_bytes());
    }
    d.push(0);
    d
}

/// The buffer length of a G3 frame in report `id`.
fn numbered_len(id: u8) -> usize {
    if id == 0x04 {
        G3_FRAME_LEN_04
    } else {
        G3_FRAME_LEN_05
    }
}

/// The reports of one frame, in the order they go out: one report, four pieces
/// written back to back, or the G1 parts (sections 4.3 to 4.5 and 7).
pub(super) fn frame(p: Permits, grid: &[Rgb; CELLS]) -> Vec<Report> {
    let output = |bytes| Report {
        kind: Kind::Output,
        bytes,
    };
    match p.frame {
        Frame::Whole => {
            let mut b = vec![0x00];
            b.extend(frame_data(p.generation, grid));
            vec![output(b)]
        }
        Frame::Split => frame_data(p.generation, grid)
            .chunks(PIECE_DATA)
            .enumerate()
            .map(|(i, chunk)| {
                let mut bytes = vec![0x00];
                bytes.extend_from_slice(chunk);
                Report {
                    kind: Kind::Piece(i as u8),
                    bytes,
                }
            })
            .collect(),
        Frame::Numbered(id) => {
            let mut b = vec![id];
            b.extend(frame_data(p.generation, grid));
            b.resize(numbered_len(id), 0);
            vec![output(b)]
        }
        Frame::Parts(n) => {
            let values = g1_values(grid);
            (0..n.min(G1_PAIRS.len() as u8))
                .map(|i| g1_part(i, &values))
                .collect()
        }
    }
}

/// Each G1 LED number's colour (9.6): its cell's, and for the two LEDs without a
/// cell, the colour of the cell they copy. Values are sent unchanged, without the
/// SDK's brightness curve (OpenRGB's way; open question 7).
fn g1_values(grid: &[Rgb; CELLS]) -> [Rgb; G1_LED_COUNT] {
    let mut v = [Rgb::BLACK; G1_LED_COUNT];
    for (cell, &c) in grid.iter().enumerate() {
        if let Some(n) = layouts::g1_led(cell) {
            v[usize::from(n)] = c;
        }
    }
    for (n, from) in G1_COPIES {
        v[usize::from(n)] = grid[from];
    }
    v
}

/// G1 colour part `i` (4.5): its chip and register, the values of its 24 LED
/// numbers, its CRC.
fn g1_part(i: u8, values: &[Rgb; G1_LED_COUNT]) -> Report {
    let mut b = vec![0u8; PART_LEN];
    b[..3].copy_from_slice(&Gen::G1.head());
    b[3] = LIVE;
    (b[4], b[5]) = G1_PAIRS[usize::from(i)];
    for (k, &p) in G1_OFFSETS.iter().enumerate() {
        let Some(c) = values.get(usize::from(i) * PER_PART + k) else {
            break;
        };
        let at = PART_VALUES + usize::from(p);
        (b[at], b[at + 16], b[at + 32]) = (c.r, c.g, c.b);
    }
    let crc = crc16(&b[..PART_CRC]);
    b[PART_CRC..].copy_from_slice(&crc.to_le_bytes());
    Report {
        kind: Kind::Output,
        bytes: b,
    }
}

/// The CRC-16 of section 5: polynomial 0x1021, start value 0, most significant
/// bit first, no reflection, no final XOR.
pub(super) fn crc16(data: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &byte in data {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}

// ---------------------------------------------------------------------------
// The allow-list.

/// The allow-list, checked right before every write: `Ok` with the message's
/// name when `r` is one of section 6's messages in its shape, for this board;
/// why not otherwise. So nothing else reaches a board: no other command number,
/// no argument, no data kind but the live colours, no G1 chip and register pair
/// but the board's own, no colour where the board has no LED (section 11).
pub(super) fn allowed(r: &Report, p: Permits) -> Result<&'static str, String> {
    match (r.kind, p.frame) {
        (Kind::Feature, _) => Command::ALL
            .into_iter()
            .find(|&c| command(p.generation, c).bytes == r.bytes)
            .map(Command::name)
            .ok_or_else(|| format!("{r} is not a command Candela sends to this keyboard")),
        (Kind::Output, Frame::Whole) => {
            if r.bytes.len() != G2_FRAME_LEN || r.bytes[0] != 0x00 {
                return Err(format!("{r} is not a {G2_FRAME_LEN}-byte frame"));
            }
            frame_data_ok(&r.bytes[1..], 0, p).map(|()| "frame")
        }
        (Kind::Output, Frame::Numbered(id)) => {
            if !matches!(id, 0x04 | 0x05) || r.bytes.len() != numbered_len(id) || r.bytes[0] != id {
                return Err(format!(
                    "{r} is not a frame in report {id:02X} of {} bytes",
                    numbered_len(id)
                ));
            }
            frame_data_ok(&r.bytes[1..], 0, p).map(|()| "frame")
        }
        (Kind::Output, Frame::Parts(n)) => part_ok(&r.bytes, n, p.lit),
        (Kind::Output, Frame::Split) => Err(format!(
            "{r}: this keyboard takes a frame in four pieces only"
        )),
        (Kind::Piece(i), Frame::Split) => {
            if usize::from(i) >= PIECES || r.bytes.len() != PIECE_LEN || r.bytes[0] != 0x00 {
                return Err(format!("{r} is not one of a frame's four pieces"));
            }
            frame_data_ok(&r.bytes[1..], usize::from(i) * PIECE_DATA, p).map(|()| "frame piece")
        }
        (Kind::Piece(_), _) => Err(format!("{r}: this keyboard takes no split frames")),
    }
}

/// Checks data bytes `from..` of a G2 or G3 frame: the marker, the live data
/// kind and no other (section 11), colours only in the cells the board may
/// light, zeros after the cells.
fn frame_data_ok(data: &[u8], from: usize, p: Permits) -> Result<(), String> {
    let [m0, m1] = p.generation.marker();
    let head = [m0, m1, LIVE];
    for (j, &v) in data.iter().enumerate() {
        let d = from + j;
        if d < head.len() {
            if v != head[d] {
                return Err(if d == 2 {
                    format!("data kind {v:02X}: only the live colours (0B) go out")
                } else {
                    format!("{v:02X} where the marker goes")
                });
            }
        } else if d < FRAME_DATA {
            let cell = (d - head.len()) / 2;
            if v != 0 && p.lit & 1 << cell == 0 {
                return Err(format!("a colour in cell {cell}, which has no LED here"));
            }
        } else if v != 0 {
            return Err(format!("{v:02X} after the cells, at data offset {d}"));
        }
    }
    Ok(())
}

/// Checks a G1 colour part (4.5): the marker and the live data kind, one of the
/// board's first `parts` chip and register pairs, values only for the LED
/// numbers the board may light, zeros up to the CRC, and the CRC.
fn part_ok(b: &[u8], parts: u8, lit: u128) -> Result<&'static str, String> {
    if b.len() != PART_LEN {
        return Err(format!("a colour part of {} bytes", b.len()));
    }
    let [h0, h1, h2] = Gen::G1.head();
    if b[..3] != [h0, h1, h2] {
        return Err(format!("{} where a colour part starts", hex(&b[..3])));
    }
    if b[3] != LIVE {
        return Err(format!(
            "data kind {:02X}: only the live colours (0B) go out",
            b[3]
        ));
    }
    let ours = &G1_PAIRS[..usize::from(parts).min(G1_PAIRS.len())];
    let Some(i) = ours.iter().position(|&pair| pair == (b[4], b[5])) else {
        return Err(format!(
            "chip {:02X} and register {:02X}, which aren't one of this keyboard's colour parts",
            b[4], b[5]
        ));
    };
    let mut may = [false; PART_LEN];
    for (k, &p) in G1_OFFSETS.iter().enumerate() {
        let n = i * PER_PART + k;
        if n < G1_LED_COUNT && lit & 1 << n != 0 {
            for colour in 0..3 {
                may[PART_VALUES + usize::from(p) + 16 * colour] = true;
            }
        }
    }
    if let Some(at) = (PART_VALUES..PART_CRC).find(|&at| b[at] != 0 && !may[at]) {
        return Err(format!(
            "a value at offset {at}, which is no LED of this keyboard"
        ));
    }
    if b[PART_CRC..] != crc16(&b[..PART_CRC]).to_le_bytes() {
        return Err("a colour part whose CRC is wrong".into());
    }
    Ok("colour part")
}

// ---------------------------------------------------------------------------
// Replies.

/// How many bytes a reply has: a reply of fewer is read on (G1, G2; section 3).
/// A G3 reply is one report.
pub(super) fn reply_len(generation: Gen) -> usize {
    match generation {
        Gen::G1 => G1_REPLY_LEN,
        Gen::G2 => G2_REPLY_LEN,
        Gen::G3 => 1,
    }
}

/// Whether an input report starts the reply to the configuration read (section
/// 7, step 6): on G2 the marker and the echoed command, D0 DA 13; on G3 the same
/// after the report number, 01 D1 DA 13 (open question 2's guess); on G1, whose
/// replies no source captured, the first report after the drain.
pub(super) fn starts_config_reply(generation: Gen, report: &[u8]) -> bool {
    let read = Command::ReadConfig.byte();
    match generation {
        Gen::G1 => true,
        Gen::G2 => report.starts_with(&[0xD0, 0xDA, read]),
        Gen::G3 => report.starts_with(&[0x01, 0xD1, 0xDA, read]),
    }
}

/// The layout code in the configuration block's reply (section 7): at offset 9
/// on G1 and 10 on G2 (4.2), and on G3 at 10 too (open question 2's guess).
pub(super) fn layout_code(generation: Gen, reply: &[u8]) -> Option<u8> {
    let at = if generation == Gen::G1 { 9 } else { 10 };
    reply.get(at).copied()
}

// ---------------------------------------------------------------------------
// Report lengths.

/// The output reports the settings collection declares, as (report number, data
/// bytes after it). `None` when the descriptor can't be read or has nothing on
/// that usage page; then section 7's fallbacks apply.
pub(super) fn declared_outputs(desc: &[u8], page: u16) -> Option<Vec<(u8, usize)>> {
    let fields = descriptor::parse(desc).ok()?;
    let settings: Vec<&descriptor::Field> = fields
        .iter()
        .filter(|f| {
            f.collections
                .first()
                .is_some_and(|c| c.usage >> 16 == u32::from(page))
        })
        .collect();
    if settings.is_empty() {
        return None;
    }
    let mut out: Vec<(u8, usize)> = Vec::new();
    for f in settings
        .iter()
        .filter(|f| f.kind == descriptor::Kind::Output)
    {
        let len = f.end().div_ceil(8) as usize;
        match out.iter_mut().find(|(id, _)| *id == f.report) {
            Some(e) => e.1 = e.1.max(len),
            None => out.push((f.report, len)),
        }
    }
    Some(out)
}

/// How frames go out (section 7, steps 3 and 4), from the generation and the
/// output reports the descriptor declares (`None`: no descriptor). `Err` when
/// the descriptor declares lengths the description doesn't cover: then Candela
/// sends no frame rather than guess (open questions 1 and 18).
pub(super) fn frame_form(
    generation: Gen,
    model: &Model,
    declared: Option<&[(u8, usize)]>,
) -> Result<Frame, String> {
    let len = |id: u8| declared?.iter().find(|(r, _)| *r == id).map(|(_, n)| *n);
    match generation {
        // Four or five parts of 128 data bytes, whatever the descriptor says.
        Gen::G1 => Ok(Frame::Parts(model.g1_parts())),
        Gen::G2 => match (declared, len(0x00)) {
            (None, _) if model.split => Ok(Frame::Split),
            (None, _) => Ok(Frame::Whole),
            (Some(_), Some(64)) => Ok(Frame::Split),
            (Some(_), Some(256)) => Ok(Frame::Whole),
            (Some(_), Some(n)) => Err(format!(
                "its settings collection takes output reports of {n} bytes, and Candela knows \
                 how to send a frame in 64 or 256 only"
            )),
            (Some(_), None) => Err("its settings collection declares no output report".into()),
        },
        // Report 05, as recommended, also without a descriptor; report 04 only
        // where a descriptor declares no report 05 but a 04 that holds a frame.
        Gen::G3 => match (declared, len(0x05), len(0x04)) {
            (None, _, _) => Ok(Frame::Numbered(0x05)),
            (Some(_), Some(n), _) if n >= FRAME_DATA => Ok(Frame::Numbered(0x05)),
            (Some(_), None, Some(n)) if n >= FRAME_DATA => Ok(Frame::Numbered(0x04)),
            (Some(_), five, four) => Err(format!(
                "its settings collection declares no output report that holds a frame (report \
                 05: {}, report 04: {})",
                described(five),
                described(four)
            )),
        },
    }
}

fn described(len: Option<usize>) -> String {
    len.map_or("none".into(), |n| format!("{n} bytes"))
}
