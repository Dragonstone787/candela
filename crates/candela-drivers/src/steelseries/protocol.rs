//! The messages Candela sends (section 6 of `docs/protocols/steelseries.md`), the
//! allow-list every report passes right before it goes out, the report lengths and
//! the replies (sections 4, 5 and 10). The headsets' settings are in
//! [`super::headset`], whose gate this allow-list asks too.
//!
//! Offsets here are hidapi buffer offsets: byte 0 is the report id (00 for the
//! mice and keyboards, part of the request for the headsets), so section 4's
//! offset n is byte n + 1 for the mice and keyboards.

use super::models::{Audio, Gen, Line, Model};
use crate::hid_lamparray::descriptor;
use candela_core::Rgb;
use candela_core::device::Battery;

/// The longest buffer Candela sends or accepts from a descriptor: the per-key
/// frames are 643 bytes.
pub(super) const MAX_BUFFER: usize = 1025;
/// A per-key frame's buffer, and the Apex 9 TKL's and Apex 9 Mini's (section 4).
pub(super) const FRAME_LEN: usize = 643;
pub(super) const SHORT_FRAME_LEN: usize = 513;
/// Entries a frame holds: 160 in 642 data bytes, 127 in the short frame.
pub(super) const MAX_ENTRIES: usize = 160;
pub(super) const MAX_ENTRIES_SHORT: usize = 127;
/// Keyboard firmware 1.19.7 and later speaks K3 on five boards (sections 7
/// and 16).
pub(super) const K3_FROM: (u32, u32, u32) = (1, 19, 7);

/// Report type (section 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Output,
    Feature,
}

/// A message before padding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Message {
    pub kind: Kind,
    /// From the report id on.
    pub bytes: Vec<u8>,
    /// The buffer length where the descriptor declares none: section 13's
    /// lengths, or the bare message where the sources send it bare.
    pub len: usize,
}

impl Message {
    pub(super) fn output(bytes: &[u8], len: usize) -> Self {
        Self {
            kind: Kind::Output,
            bytes: bytes.to_vec(),
            len,
        }
    }

    fn feature(bytes: &[u8], len: usize) -> Self {
        Self {
            kind: Kind::Feature,
            bytes: bytes.to_vec(),
            len,
        }
    }

    /// The same bytes as a feature report: the Rival 310 family's colour when its
    /// output report fails (section 4, M3).
    pub fn as_feature(&self) -> Self {
        Self {
            kind: Kind::Feature,
            ..self.clone()
        }
    }

    /// Its command byte: the first after the report id.
    pub fn command(&self) -> u8 {
        self.bytes.get(1).copied().unwrap_or(0)
    }
}

/// A report as it goes out: the whole hidapi buffer, report id first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Report {
    pub kind: Kind,
    pub bytes: Vec<u8>,
}

impl std::fmt::Display for Report {
    /// "output report 00 09 00": its first bytes, enough to tell it apart.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let kind = match self.kind {
            Kind::Output => "output",
            Kind::Feature => "feature",
        };
        let end = self
            .bytes
            .iter()
            .rposition(|&b| b != 0)
            .map_or(2, |i| i + 1)
            .clamp(2, 8)
            .min(self.bytes.len());
        let hex: Vec<String> = self.bytes[..end]
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect();
        let more = if end < self.bytes.len() && self.bytes[end..].iter().any(|&b| b != 0) {
            " …"
        } else {
            ""
        };
        write!(f, "{kind} report {}{more}", hex.join(" "))
    }
}

/// The report lengths an interface's descriptor declares, as hidapi buffer
/// lengths (the report id byte included), by report type and id. Section 3: pad
/// every message with zeros to the declared length, on both systems.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Lengths(Vec<(Kind, u8, usize)>);

impl Lengths {
    /// From a HID report descriptor; empty when it can't be read.
    pub fn from_descriptor(desc: &[u8]) -> Self {
        let Ok(fields) = descriptor::parse(desc) else {
            return Self::default();
        };
        let mut out: Vec<(Kind, u8, usize)> = Vec::new();
        for f in &fields {
            let kind = match f.kind {
                descriptor::Kind::Output => Kind::Output,
                descriptor::Kind::Feature => Kind::Feature,
                descriptor::Kind::Input => continue,
            };
            let len = 1 + (f.end() as usize).div_ceil(8);
            match out
                .iter_mut()
                .find(|(k, id, _)| *k == kind && *id == f.report)
            {
                Some(e) => e.2 = e.2.max(len),
                None => out.push((kind, f.report, len)),
            }
        }
        Self(out)
    }

    /// The buffer length declared for reports of `kind` with id `id`.
    pub fn declared(&self, kind: Kind, id: u8) -> Option<usize> {
        self.0
            .iter()
            .find(|(k, i, _)| *k == kind && *i == id)
            .map(|&(_, _, n)| n)
            .filter(|&n| n > 1 && n <= MAX_BUFFER)
    }

    /// The ids of the output reports declared.
    pub fn output_ids(&self) -> Vec<u8> {
        self.0
            .iter()
            .filter(|&&(k, id, _)| k == Kind::Output && self.declared(k, id).is_some())
            .map(|&(_, id, _)| id)
            .collect()
    }

    /// The report `msg` becomes: padded with zeros to the declared length, else
    /// to its own; never shorter than the message.
    pub fn pad(&self, msg: &Message) -> Report {
        let id = msg.bytes.first().copied().unwrap_or(0);
        let len = self
            .declared(msg.kind, id)
            .unwrap_or(msg.len)
            .max(msg.bytes.len());
        let mut bytes = msg.bytes.clone();
        bytes.resize(len, 0);
        Report {
            kind: msg.kind,
            bytes,
        }
    }
}

// ---------------------------------------------------------------------------
// The allow-list.

/// What one opened product may be sent: the messages of its line (section 6),
/// with a per-key board's generation once its firmware has told it, and a
/// headset's settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Permits {
    pub line: Line,
    /// Per-key boards: the generation it speaks; `None` until its firmware
    /// decides (section 7), when only the firmware read may go out.
    pub generation: Option<Gen>,
    /// Headsets: the family whose settings and reads may go out too
    /// (`steelseries-headsets.md`).
    pub audio: Option<Audio>,
    /// Whether the family's settings may go out, not its reads alone: not to a
    /// device a rule opened, a variant nobody checked (its own ids aren't the
    /// entry's).
    pub settings: bool,
}

impl Permits {
    /// The product's line with its own generation (fixed for most boards).
    pub fn of(line: Line) -> Self {
        let generation = match line {
            Line::PerKey(b) if !b.k3_from_1_19_7 => Some(b.generation),
            _ => None,
        };
        Self {
            line,
            generation,
            audio: None,
            settings: true,
        }
    }

    /// A product's permits: its line's, and its settings family's.
    pub fn of_model(model: &Model) -> Self {
        Self {
            audio: model.audio,
            ..Self::of(model.line)
        }
    }
}

/// One byte of an allowed message.
#[derive(Clone, Copy, Debug)]
enum B {
    /// This value.
    Is(u8),
    /// One of these: an LED or zone id.
    Of(&'static [u8]),
    /// Any value: a colour.
    Any,
    /// The same value as the byte at this offset: a stop repeating the first
    /// colour of a steady gradient.
    Same(usize),
}

use B::{Any, Is, Of, Same};

/// One allowed message: its type and its bytes from the report id on; every
/// byte after them is 00.
struct Shape {
    kind: Kind,
    name: &'static str,
    bytes: &'static [B],
}

impl Shape {
    const fn output(name: &'static str, bytes: &'static [B]) -> Self {
        Self {
            kind: Kind::Output,
            name,
            bytes,
        }
    }

    const fn feature(name: &'static str, bytes: &'static [B]) -> Self {
        Self {
            kind: Kind::Feature,
            name,
            bytes,
        }
    }

    fn fits(&self, r: &Report) -> bool {
        r.kind == self.kind
            && r.bytes.len() >= self.bytes.len()
            && self.bytes.iter().enumerate().all(|(i, b)| match *b {
                Is(v) => r.bytes[i] == v,
                Of(vs) => vs.contains(&r.bytes[i]),
                Any => true,
                Same(j) => r.bytes[i] == r.bytes[j],
            })
            && r.bytes[self.bytes.len()..].iter().all(|&b| b == 0)
    }
}

/// The Rival 310 family's steady colour (section 4, M3): command 5B, the LED,
/// cycle 1000 ms (E8 03), hold 01, no triggers, one stop, the first colour, the
/// stop with the same colour and distance 00.
const fn m3_gradient() -> [B; 36] {
    let mut b = [Is(0); 36];
    b[1] = Is(0x5B);
    b[3] = Of(&[0x00, 0x01]);
    b[4] = Is(0xE8);
    b[5] = Is(0x03);
    b[20] = Is(0x01);
    b[28] = Is(0x01);
    b[29] = Any;
    b[30] = Any;
    b[31] = Any;
    b[32] = Same(29);
    b[33] = Same(30);
    b[34] = Same(31);
    b
}

/// The Rival 600's steady colour (section 4, M4): command 05, the LED at two
/// offsets, then the same gradient as the Rival 310 family's, five bytes on.
const fn m4_gradient() -> [B; 38] {
    let mut b = [Is(0); 38];
    b[1] = Is(0x05);
    b[3] = Of(&[0, 1, 2, 3, 4, 5, 6, 7]);
    b[8] = Same(3);
    b[9] = Is(0xE8);
    b[10] = Is(0x03);
    b[25] = Is(0x01);
    b[30] = Is(0x01);
    b[31] = Any;
    b[32] = Any;
    b[33] = Any;
    b[34] = Same(31);
    b[35] = Same(32);
    b[36] = Same(33);
    b
}

/// The Prime's colour (section 4, M9): 62 01, the wheel's colour, 15 × 00, FF.
const fn m9_colour() -> [B; 22] {
    let mut b = [Is(0); 22];
    b[1] = Is(0x62);
    b[2] = Is(0x01);
    b[3] = Any;
    b[4] = Any;
    b[5] = Any;
    b[21] = Is(0xFF);
    b
}

/// `head`, then `colours` × RGB (the zone keyboards' messages).
const fn colours<const N: usize>(head: [u8; 3]) -> [B; N] {
    let mut b = [Any; N];
    b[0] = Is(head[0]);
    b[1] = Is(head[1]);
    b[2] = Is(head[2]);
    b
}

/// The 2013 Apex's colours (section 4, K8): 07 00, then five × (RGB, mode 08).
const fn k8_shape() -> [B; 23] {
    let mut b = [Any; 23];
    b[0] = Is(0);
    b[1] = Is(0x07);
    b[2] = Is(0);
    let mut z = 0;
    while z < 5 {
        b[6 + 4 * z] = Is(0x08);
        z += 1;
    }
    b
}

const M3_GRADIENT: [B; 36] = m3_gradient();
const M4_GRADIENT: [B; 38] = m4_gradient();
const M9_COLOUR: [B; 22] = m9_colour();
const K5_COLOURS: [B; 33] = colours::<33>([0, 0x0B, 0]);
const K6_COLOURS: [B; 27] = colours::<27>([0, 0x21, 0xFF]);
const K8_COLOURS: [B; 23] = k8_shape();

const MOUSE_FIRMWARE: Shape = Shape::output("firmware read", &[Is(0), Is(0x10), Is(0)]);

const M1: &[Shape] = &[
    Shape::output("colour", &[Is(0), Is(0x05), Is(0), Any, Any, Any]),
    Shape::output("steady effect", &[Is(0), Is(0x07), Is(0), Is(0x01)]),
    MOUSE_FIRMWARE,
];
const M2: &[Shape] = &[
    Shape::output(
        "colour",
        &[Is(0), Is(0x08), Of(&[0x01, 0x02]), Any, Any, Any],
    ),
    Shape::output(
        "steady effect",
        &[Is(0), Is(0x07), Of(&[0x01, 0x02]), Is(0x01)],
    ),
    MOUSE_FIRMWARE,
];
const M3: &[Shape] = &[
    Shape::output("steady colour", &M3_GRADIENT),
    // The same bytes when the output report fails (open question 3).
    Shape::feature("steady colour", &M3_GRADIENT),
    Shape::output("settings read", &[Is(0), Is(0x92)]),
    Shape::output("firmware read", &[Is(0), Is(0x90), Is(0)]),
];
const M4: &[Shape] = &[
    Shape::feature("steady colour", &M4_GRADIENT),
    Shape::output("firmware read", &[Is(0), Is(0x10)]),
];
const M5: &[Shape] = &[
    Shape::output(
        "colour",
        &[
            Is(0),
            Is(0x05),
            Is(0),
            Of(&[0, 1, 2, 3, 4]),
            Any,
            Any,
            Any,
            Is(0x64),
        ],
    ),
    Shape::output("steady effect", &[Is(0), Is(0x06), Is(0), Is(0x04)]),
    MOUSE_FIRMWARE,
];
const M6: &[Shape] = &[
    Shape::output(
        "colour, zone 1",
        &[Is(0), Is(0x21), Is(0x01), Any, Any, Any],
    ),
    Shape::output(
        "colour, zone 2",
        &[
            Is(0),
            Is(0x21),
            Is(0x02),
            Is(0),
            Is(0),
            Is(0),
            Any,
            Any,
            Any,
        ],
    ),
    Shape::output(
        "colour, zone 3",
        &[
            Is(0),
            Is(0x21),
            Is(0x04),
            Is(0),
            Is(0),
            Is(0),
            Is(0),
            Is(0),
            Is(0),
            Any,
            Any,
            Any,
        ],
    ),
];
const M6_ONE: &[Shape] = &[Shape::output(
    "colour",
    &[Is(0), Is(0x21), Is(0), Any, Any, Any],
)];
const M7_CABLE: &[Shape] = &[
    Shape::output(
        "colour",
        &[Is(0), Is(0x21), Is(0x01), Of(&[0, 1, 2]), Any, Any, Any],
    ),
    Shape::output("battery read", &[Is(0), Is(0x92)]),
    Shape::feature("firmware read", &[Is(0), Is(0x90), Is(0)]),
];
const M7_RECEIVER: &[Shape] = &[
    Shape::output(
        "colour",
        &[Is(0), Is(0x61), Is(0x01), Of(&[0, 1, 2]), Any, Any, Any],
    ),
    Shape::output("battery read", &[Is(0), Is(0xD2)]),
    Shape::feature("firmware read", &[Is(0), Is(0x90), Is(0)]),
];
const M7_ONE_CABLE: &[Shape] = &[
    Shape::output("colour", &[Is(0), Is(0x21), Is(0x01), Is(0), Any, Any, Any]),
    Shape::output("battery read", &[Is(0), Is(0x92)]),
    Shape::feature("firmware read", &[Is(0), Is(0x90), Is(0)]),
];
const M7_ONE_RECEIVER: &[Shape] = &[
    Shape::output("colour", &[Is(0), Is(0x61), Is(0x01), Is(0), Any, Any, Any]),
    Shape::output("battery read", &[Is(0), Is(0xD2)]),
    Shape::feature("firmware read", &[Is(0), Is(0x90), Is(0)]),
];
const M9: &[Shape] = &[Shape::output("colour", &M9_COLOUR)];
const M10_BATTERY_READ: Shape = Shape::output("battery read", &[Is(0), Is(0xAA), Is(0x01)]);
const M10: &[Shape] = &[
    Shape::output("colour", &[Is(0), Is(0x13), Is(0x01), Any, Any, Any]),
    M10_BATTERY_READ,
    Shape::output("firmware read", &[Is(0), Is(0x90), Is(0)]),
];
const M10_BATTERY: &[Shape] = &[M10_BATTERY_READ];

const KEYBOARD_FIRMWARE: Shape = Shape::output("firmware read", &[Is(0), Is(0x90)]);
const START: Shape = Shape::feature("start", &[Is(0), Is(0x4B)]);
const RELEASE_OLD: Shape = Shape::output("release", &[Is(0), Is(0x3B)]);
const RELEASE_NEW: Shape = Shape::output("release", &[Is(0), Is(0x41)]);
const UNDECIDED: &[Shape] = &[KEYBOARD_FIRMWARE];
const K1: &[Shape] = &[
    RELEASE_OLD,
    KEYBOARD_FIRMWARE,
    Shape::output("lighting firmware read", &[Is(0), Is(0x90), Is(0x01)]),
    Shape::output("serial number read", &[Is(0), Is(0xFF)]),
];
const K2: &[Shape] = &[RELEASE_OLD, KEYBOARD_FIRMWARE];
const K3: &[Shape] = &[START, RELEASE_NEW, KEYBOARD_FIRMWARE];
const K3_REGION: &[Shape] = &[
    START,
    RELEASE_NEW,
    KEYBOARD_FIRMWARE,
    Shape::output("region read", &[Is(0), Is(0xF5)]),
];
const K4: &[Shape] = &[START, RELEASE_NEW, KEYBOARD_FIRMWARE];
const K5: &[Shape] = &[Shape::output("colours", &K5_COLOURS)];
const K6: &[Shape] = &[
    Shape::output("colours", &K6_COLOURS),
    Shape::output("own lighting", &[Is(0), Is(0x22), Is(0xFF)]),
];
const K8: &[Shape] = &[Shape::output("colours", &K8_COLOURS)];

const H1: &[Shape] = &[Shape::output("battery read", &[Is(0x06), Is(0x12)])];
const H2: &[Shape] = &[
    Shape::output("connection read", &[Is(0x06), Is(0x14)]),
    Shape::output("battery read", &[Is(0x06), Is(0x18)]),
];
const H3: &[Shape] = &[Shape::output("status read", &[Is(0x00), Is(0x20)])];
const H4: &[Shape] = &[
    Shape::output("power read", &[Is(0x41), Is(0xAA)]),
    Shape::output("battery read", &[Is(0x40), Is(0xAA)]),
];
/// H5, H7 and H10.
const B0: &[Shape] = &[Shape::output("battery read", &[Is(0x00), Is(0xB0)])];
const H8: &[Shape] = &[Shape::output("battery read", &[Is(0x06), Is(0xB0)])];
const H9: &[Shape] = &[Shape::output("battery read", &[Is(0x01), Is(0xB0)])];

/// The fixed-shape messages a product may be sent.
fn shapes(p: Permits) -> &'static [Shape] {
    match p.line {
        Line::M1 => M1,
        Line::M2 => M2,
        Line::M3 => M3,
        Line::M4 => M4,
        Line::M5 => M5,
        Line::M6 { one_zone: false } => M6,
        Line::M6 { one_zone: true } => M6_ONE,
        Line::M7 {
            one_zone: false,
            receiver: false,
        } => M7_CABLE,
        Line::M7 {
            one_zone: false,
            receiver: true,
        } => M7_RECEIVER,
        Line::M7 {
            one_zone: true,
            receiver: false,
        } => M7_ONE_CABLE,
        Line::M7 {
            one_zone: true,
            receiver: true,
        } => M7_ONE_RECEIVER,
        Line::M9 => M9,
        Line::M10 => M10,
        Line::M10Battery => M10_BATTERY,
        Line::PerKey(board) => match p.generation {
            None => UNDECIDED,
            Some(Gen::K1) => K1,
            Some(Gen::K2) => K2,
            Some(Gen::K3) if board.region => K3_REGION,
            Some(Gen::K3) => K3,
            Some(Gen::K4) => K4,
        },
        Line::K5 => K5,
        Line::K6 => K6,
        Line::K8 => K8,
        Line::H1 => H1,
        Line::H2 => H2,
        Line::H3 => H3,
        Line::H4 => H4,
        Line::H5 { .. } | Line::H6 | Line::H7 | Line::H10 => B0,
        Line::H8 => H8,
        Line::H9 => H9,
        // A wired headset's messages are all its settings family's.
        Line::Wired => &[],
    }
}

/// The frame command of a generation (section 4): 3A, 40, 40, 61.
pub(super) fn frame_command(generation: Gen) -> u8 {
    match generation {
        Gen::K1 => 0x3A,
        Gen::K2 | Gen::K3 => 0x40,
        Gen::K4 => 0x61,
    }
}

/// Whether `usage` is one of the 112 key codes a frame may carry (section 9.3):
/// 04–64, 87–8B, E0–E7, F0 and FB.
pub(super) fn is_key_code(usage: u8) -> bool {
    matches!(usage, 0x04..=0x64 | 0x87..=0x8B | 0xE0..=0xE7 | 0xF0 | 0xFB)
}

/// Whether `r` is a per-key frame this board may be sent: a feature report with
/// its generation's command, 1 to its limit of entries, each a key code and a
/// colour, and 00 after them.
fn fits_frame(r: &Report, p: Permits) -> bool {
    let (Line::PerKey(board), Some(generation)) = (p.line, p.generation) else {
        return false;
    };
    let max = if board.short_frame {
        MAX_ENTRIES_SHORT
    } else {
        MAX_ENTRIES
    };
    let b = &r.bytes;
    if r.kind != Kind::Feature || b.len() < 3 || b[0] != 0 || b[1] != frame_command(generation) {
        return false;
    }
    let n = usize::from(b[2]);
    let end = 3 + 4 * n;
    (1..=max).contains(&n)
        && b.len() >= end
        && (0..n).all(|i| is_key_code(b[3 + 4 * i]))
        && b[end..].iter().all(|&x| x == 0)
}

/// The allow-list, checked right before every write: `Ok` with the message's
/// name when `r` is one of the messages section 6 gives for this product, in
/// its shape, or one of its headset family's settings and reads with a value in
/// range (`steelseries-headsets.md` section 6); why not otherwise. Nothing else
/// ever reaches a device: no save, no command of another family that shares the
/// byte (section 2's safety notes), no command of section 11 of either
/// description.
pub(super) fn allowed(r: &Report, p: Permits) -> Result<&'static str, String> {
    if r.bytes.len() < 2 || r.bytes.len() > MAX_BUFFER {
        return Err(format!("a report of {} bytes", r.bytes.len()));
    }
    if fits_frame(r, p) {
        return Ok("frame");
    }
    if let Some(name) = shapes(p).iter().find(|s| s.fits(r)).map(|s| s.name) {
        return Ok(name);
    }
    p.audio
        .and_then(|audio| super::headset::gate::allowed(r, audio, p.settings))
        .ok_or_else(|| format!("{r} is not a message this product may be sent"))
}

// ---------------------------------------------------------------------------
// Requests.

fn rgb(c: Rgb) -> [u8; 3] {
    [c.r, c.g, c.b]
}

/// Bit 6 on every command through a mouse receiver (section 3).
fn via(command: u8, receiver: bool) -> u8 {
    if receiver { command | 0x40 } else { command }
}

/// A steady colour on the Rival 310 family (section 4, M3; G4).
fn m3_steady(led: u8, c: Rgb) -> Message {
    let mut b = [0u8; 36];
    b[1] = 0x5B;
    b[3] = led;
    b[4..6].copy_from_slice(&1000u16.to_le_bytes());
    b[20] = 0x01;
    b[28] = 0x01;
    b[29..32].copy_from_slice(&rgb(c));
    b[32..35].copy_from_slice(&rgb(c));
    Message::output(&b, 65)
}

/// A steady colour on the Rival 600 (section 4, M4; G6).
fn m4_steady(led: u8, c: Rgb) -> Message {
    let mut b = [0u8; 38];
    b[1] = 0x05;
    b[3] = led;
    b[8] = led;
    b[9..11].copy_from_slice(&1000u16.to_le_bytes());
    b[25] = 0x01;
    b[30] = 0x01;
    b[31..34].copy_from_slice(&rgb(c));
    b[34..37].copy_from_slice(&rgb(c));
    Message::feature(&b, 65)
}

/// The colour message for LED or zone `led` of a mouse, as section 9.4
/// addresses it; `None` for products without one.
pub(super) fn mouse_colour(line: Line, led: u8, c: Rgb) -> Option<Message> {
    let [r, g, b] = rgb(c);
    Some(match line {
        Line::M1 => Message::output(&[0, 0x05, 0, r, g, b], 33),
        Line::M2 => Message::output(&[0, 0x08, led, r, g, b], 10),
        Line::M3 => m3_steady(led, c),
        Line::M4 => m4_steady(led, c),
        Line::M5 => Message::output(&[0, 0x05, 0, led, r, g, b, 0x64], 8),
        Line::M6 { one_zone: true } => Message::output(&[0, 0x21, 0, r, g, b], 65),
        Line::M6 { one_zone: false } => {
            // Only zone k's bit, its colour at offset 2 + 3k, the zones before it
            // 00: one message per zone, as both sources send it (open question 12).
            let k = usize::from(led.min(2));
            let mut v = vec![0, 0x21, 1 << k];
            v.resize(3 + 3 * k, 0);
            v.extend_from_slice(&[r, g, b]);
            Message::output(&v, 65)
        }
        Line::M7 { receiver, .. } => {
            Message::output(&[0, via(0x21, receiver), 0x01, led, r, g, b], 64)
        }
        Line::M9 => {
            let mut v = vec![0, 0x62, 0x01, r, g, b];
            v.resize(21, 0);
            v.push(0xFF);
            Message::output(&v, 22)
        }
        Line::M10 => Message::output(&[0, 0x13, 0x01, r, g, b], 6),
        _ => return None,
    })
}

/// What `start` sends (section 7): the steady effect on the mice that have one,
/// the start command on K3 and K4.
pub(super) fn start(p: Permits) -> Vec<Message> {
    match p.line {
        Line::M1 => vec![Message::output(&[0, 0x07, 0, 0x01], 33)],
        Line::M2 => vec![
            Message::output(&[0, 0x07, 0x01, 0x01], 10),
            Message::output(&[0, 0x07, 0x02, 0x01], 10),
        ],
        Line::M5 => vec![Message::output(&[0, 0x06, 0, 0x04], 8)],
        // Padded, like the frame, to the one feature length the board declares
        // (section 16.2).
        Line::PerKey(_) if matches!(p.generation, Some(Gen::K3 | Gen::K4)) => {
            vec![Message::feature(&[0, 0x4B], 65)]
        }
        _ => Vec::new(),
    }
}

/// What `stop` sends to hand the lighting back (section 7): the release on the
/// per-key boards, the Apex 3 TKL's own rainbow wave.
pub(super) fn release(p: Permits) -> Vec<Message> {
    match (p.line, p.generation) {
        (Line::PerKey(_), Some(Gen::K1 | Gen::K2)) => vec![Message::output(&[0, 0x3B], 65)],
        (Line::PerKey(_), Some(Gen::K3 | Gen::K4)) => vec![Message::output(&[0, 0x41], 65)],
        (Line::K6, _) => vec![Message::output(&[0, 0x22, 0xFF], 65)],
        _ => Vec::new(),
    }
}

/// A mouse's firmware read (section 6), only logged.
pub(super) fn mouse_firmware(line: Line) -> Option<Message> {
    Some(match line {
        Line::M1 => Message::output(&[0, 0x10, 0], 33),
        Line::M2 => Message::output(&[0, 0x10, 0], 10),
        Line::M3 => Message::output(&[0, 0x90, 0], 65),
        // Section 6 gives no type; section 3 makes it an output report (open
        // question 26).
        Line::M4 => Message::output(&[0, 0x10], 65),
        Line::M5 => Message::output(&[0, 0x10, 0], 8),
        Line::M7 { .. } => Message::feature(&[0, 0x90, 0], 64),
        Line::M10 => Message::output(&[0, 0x90, 0], 3),
        _ => return None,
    })
}

/// The Rival 310 family's settings read (G5).
pub(super) fn settings_read() -> Message {
    Message::output(&[0, 0x92], 65)
}

/// A per-key board's firmware read (G20).
pub(super) fn keyboard_firmware() -> Message {
    Message::output(&[0, 0x90], 65)
}

/// A K1 board's lighting-controller firmware read, only logged.
pub(super) fn lighting_firmware() -> Message {
    Message::output(&[0, 0x90, 0x01], 65)
}

/// A K1 board's serial number read (G21).
pub(super) fn serial_read() -> Message {
    Message::output(&[0, 0xFF], 65)
}

/// The Apex Pro TKL Gen 3's region read (G22).
pub(super) fn region_read() -> Message {
    Message::output(&[0, 0xF5], 65)
}

/// A per-key frame (section 4; G15–G17): the generation's command, the number of
/// entries, then each key's usage and colour. At most the frame's limit of
/// entries is taken.
pub(super) fn frame(generation: Gen, short: bool, entries: &[(u8, Rgb)]) -> Message {
    let (max, len) = if short {
        (MAX_ENTRIES_SHORT, SHORT_FRAME_LEN)
    } else {
        (MAX_ENTRIES, FRAME_LEN)
    };
    let entries = &entries[..entries.len().min(max)];
    let mut v = Vec::with_capacity(3 + 4 * entries.len());
    v.extend_from_slice(&[0, frame_command(generation), entries.len() as u8]);
    for &(key, c) in entries {
        v.push(key);
        v.extend_from_slice(&rgb(c));
    }
    Message::feature(&v, len)
}

/// The Apex 3's ten zones (section 4, K5; G23).
pub(super) fn k5_colours(zones: &[Rgb]) -> Message {
    let mut v = vec![0, 0x0B, 0];
    for &c in zones.iter().take(10) {
        v.extend_from_slice(&rgb(c));
    }
    v.resize(33, 0);
    Message::output(&v, 33)
}

/// The Apex 3 TKL's eight zones (section 4, K6; G24).
pub(super) fn k6_colours(zones: &[Rgb]) -> Message {
    let mut v = vec![0, 0x21, 0xFF];
    for &c in zones.iter().take(8) {
        v.extend_from_slice(&rgb(c));
    }
    v.resize(27, 0);
    Message::output(&v, 65)
}

/// The 2013 Apex's five zones, each steady (section 4, K8; G28).
pub(super) fn k8_colours(zones: &[Rgb]) -> Message {
    let mut v = vec![0, 0x07, 0];
    for z in 0..5 {
        let c = zones.get(z).copied().unwrap_or(Rgb::BLACK);
        v.extend_from_slice(&rgb(c));
        v.push(0x08);
    }
    Message::output(&v, 33)
}

/// The Aerox family's battery read: 92 on the cable, D2 through the receiver
/// (G11).
pub(super) fn m7_battery(receiver: bool) -> Message {
    Message::output(&[0, via(0x92, receiver)], 64)
}

/// The Rival 3 Wireless's and Rival 650 Wireless's battery read, bare (G14).
pub(super) fn m10_battery() -> Message {
    Message::output(&[0, 0xAA, 0x01], 3)
}

/// A headset request, as a whole buffer of `len` bytes (section 4; HC sends the
/// bytes shown, and section 4 gives a length for some).
pub(super) fn headset(request: [u8; 2], len: usize) -> Message {
    Message::output(&request, len)
}

/// The battery read of a headset line that answers in one reply (section 4), as
/// section 13 sends it: H1 `06 12` and H3 `00 20` bare (G30, G32), H5 `00 B0` in
/// 64 bytes (G33), H7 and H10 `00 B0` bare, H8 `06 B0` in 31 bytes (G34), H9
/// `01 B0` in 64 (G35). H6, new with `steelseries-headsets.md`, in the 65 bytes
/// of its section 3 (question 25 there asks which lengths the devices answer).
/// `None`: the line reads its battery in two steps (H2, H4) or has none.
pub(super) fn status_read(line: Line) -> Option<Message> {
    Some(match line {
        Line::H1 => headset([0x06, 0x12], 2),
        Line::H3 => headset([0x00, 0x20], 2),
        Line::H5 { .. } => headset([0x00, 0xB0], 64),
        Line::H6 => headset([0x00, 0xB0], 65),
        Line::H7 | Line::H10 => headset([0x00, 0xB0], 2),
        Line::H8 => headset([0x06, 0xB0], 31),
        Line::H9 => headset([0x01, 0xB0], 64),
        _ => return None,
    })
}

// ---------------------------------------------------------------------------
// Replies.

/// What a battery reply says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Power {
    Level(Battery),
    /// Off, out of range or asleep: no level.
    Off,
}

fn level(percent: u32, charging: bool) -> Power {
    Power::Level(Battery {
        percent: percent.min(100) as u8,
        charging,
    })
}

/// An Aerox battery reply (section 4, M7): byte 0 repeats the command (Candela's
/// guess, section 5), byte 1 bit 7 charging, bits 0–6 the level code L, (L − 1)
/// × 5 %. A result outside 0–100 means the mouse is off or asleep. `None`: not
/// the reply.
pub(super) fn m7_power(reply: &[u8], command: u8) -> Option<Power> {
    if reply.first() != Some(&command) {
        return None;
    }
    let b = *reply.get(1)?;
    let code = i32::from(b & 0x7F);
    let percent = (code - 1) * 5;
    Some(if (0..=100).contains(&percent) {
        level(percent as u32, b & 0x80 != 0)
    } else {
        Power::Off
    })
}

/// A Rival 3 Wireless or Rival 650 Wireless battery reply (section 4, M10; G14):
/// byte 0 the level in percent, byte 2 charging. Section 5's "byte 0 repeats the
/// command" can't hold here, where byte 0 is the level; a byte 0 above 100 is
/// not the reply (open question 28). The Rival 3 Wireless runs on AAA cells, so
/// `cells` ignores the charging byte.
pub(super) fn m10_power(reply: &[u8], cells: bool) -> Option<Power> {
    let percent = *reply.first()?;
    if percent > 100 || reply.len() < 3 {
        return None;
    }
    Some(level(u32::from(percent), !cells && reply[2] != 0))
}

/// The two LED colours in a Rival 310 settings reply (section 4, M3): the logo
/// at bytes 6–8, the wheel at 9–11. Byte 0 must repeat the command (section 5's
/// guess). `None`: not the reply.
pub(super) fn m3_colours(reply: &[u8]) -> Option<[Rgb; 2]> {
    if reply.first() != Some(&0x92) || reply.len() < 12 {
        return None;
    }
    Some([
        Rgb::new(reply[6], reply[7], reply[8]),
        Rgb::new(reply[9], reply[10], reply[11]),
    ])
}

/// ASCII text from `bytes` up to the first 00, printable characters only.
fn text(bytes: &[u8]) -> String {
    bytes
        .iter()
        .take_while(|&&b| b != 0)
        .filter(|b| b.is_ascii_graphic() || **b == b' ')
        .map(|&b| char::from(b))
        .collect()
}

/// An Aerox firmware reply (section 4, M7): starts with 90, then up to 16 ASCII
/// characters. `None`: not the reply.
pub(super) fn m7_firmware(reply: &[u8]) -> Option<String> {
    if reply.first() != Some(&0x90) {
        return None;
    }
    let t = text(reply.get(1..17.min(reply.len()))?);
    (!t.is_empty()).then_some(t)
}

/// The version in a keyboard's firmware reply (section 4): ASCII text padded
/// with 00, after the byte 90 where the board repeats it; the first three
/// decimal numbers joined by dots. `None`: the reply holds no version, so it is
/// not the reply. Whether the first generation repeats the 90 is unclear (open
/// question 31), so both are taken.
pub(super) fn keyboard_version(reply: &[u8]) -> Option<(u32, u32, u32)> {
    let body = reply.strip_prefix(&[0x90]).unwrap_or(reply);
    let t: Vec<u8> = body.iter().copied().take_while(|&b| b != 0).collect();
    (0..t.len())
        .filter(|&i| t[i].is_ascii_digit() && (i == 0 || !t[i - 1].is_ascii_digit()))
        .find_map(|i| version_at(&t, i))
}

/// "a.b.c" at `i`.
fn version_at(t: &[u8], mut i: usize) -> Option<(u32, u32, u32)> {
    let mut parts = [0u32; 3];
    for (n, part) in parts.iter_mut().enumerate() {
        if n > 0 {
            if t.get(i) != Some(&b'.') {
                return None;
            }
            i += 1;
        }
        let start = i;
        while i < t.len() && t[i].is_ascii_digit() && i - start < 9 {
            *part = *part * 10 + u32::from(t[i] - b'0');
            i += 1;
        }
        if i == start {
            return None;
        }
    }
    Some((parts[0], parts[1], parts[2]))
}

/// The text of a keyboard's firmware reply, for the log and the device's
/// details.
pub(super) fn keyboard_firmware_text(reply: &[u8]) -> String {
    text(reply.strip_prefix(&[0x90]).unwrap_or(reply))
}

/// A K1 board's serial number reply (section 4): bytes 0–18 in ASCII, the first
/// five the product number. `None`: those five aren't digits, so it is not the
/// reply.
pub(super) fn serial(reply: &[u8]) -> Option<(u32, String)> {
    let head = reply.get(..5)?;
    if !head.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let number = head.iter().fold(0u32, |n, &d| n * 10 + u32::from(d - b'0'));
    Some((number, text(&reply[..reply.len().min(19)])))
}

/// A region reply (section 10): byte 0 F5, byte 2 the region code. `None`: not
/// the reply.
pub(super) fn region(reply: &[u8]) -> Option<u8> {
    (reply.first() == Some(&0xF5)).then(|| reply.get(2).copied().unwrap_or(0))
}

/// The Apex Pro TKL Gen 3's product number for a region code (section 10); any
/// other code means the US board.
pub(super) fn region_number(code: u8) -> u32 {
    match code {
        0x03 => 64741,
        0x04 => 64743,
        0x06 => 64744,
        0x0A => 64742,
        0x0D => 64745,
        _ => 64740,
    }
}

/// H1 (section 4): starts 06 12; byte 2 = 01 off, byte 3 the level. No charging
/// state.
pub(super) fn h1(reply: &[u8]) -> Option<Power> {
    if reply.len() < 4 || reply[..2] != [0x06, 0x12] {
        return None;
    }
    Some(if reply[2] == 0x01 {
        Power::Off
    } else {
        level(u32::from(reply[3]), false)
    })
}

/// H2's connection reply: starts 06 14; byte 2 = 03 connected.
pub(super) fn h2_connected(reply: &[u8]) -> Option<bool> {
    if reply.len() < 3 || reply[..2] != [0x06, 0x14] {
        return None;
    }
    Some(reply[2] == 0x03)
}

/// H2's battery reply: starts 06 18; byte 2 the level, above 100 counting as 100.
pub(super) fn h2_level(reply: &[u8]) -> Option<Power> {
    if reply.len() < 3 || reply[..2] != [0x06, 0x18] {
        return None;
    }
    Some(level(u32::from(reply[2]), false))
}

/// H3 (section 4; G32): byte 0 AA with byte 1 01 valid, byte 3 the raw level
/// 0x64–0x9A mapped linearly to 0–100 %, byte 4 = 01 charging; byte 0 55 or 03
/// off. `None`: not the reply.
pub(super) fn h3(reply: &[u8]) -> Option<Power> {
    match reply.first()? {
        0x55 | 0x03 => Some(Power::Off),
        0xAA if reply.len() >= 5 && reply[1] == 0x01 => {
            let raw = u32::from(reply[3]).clamp(0x64, 0x9A);
            Some(level((raw - 0x64) * 100 / (0x9A - 0x64), reply[4] == 0x01))
        }
        _ => None,
    }
}

/// H4's power reply: byte 0 = 02 off, 04 on. Other values: not the reply.
pub(super) fn h4_on(reply: &[u8]) -> Option<bool> {
    match reply.first()? {
        0x02 => Some(false),
        0x04 => Some(true),
        _ => None,
    }
}

/// H4's battery reply: byte 0 the level 0–4, × 25 %. Other values: not the
/// reply.
pub(super) fn h4_level(reply: &[u8]) -> Option<Power> {
    let l = *reply.first()?;
    (l <= 4).then(|| level(u32::from(l) * 25, false))
}

/// H5 (section 4; G33): byte 0 B0; byte 1 = 03 connected; byte 2 the level (0–4
/// × 25 % with `quarters`, else a percentage); byte 3 = 01 or 02 charging.
pub(super) fn h5(reply: &[u8], quarters: bool) -> Option<Power> {
    if reply.len() < 4 || reply[0] != 0xB0 {
        return None;
    }
    if reply[1] != 0x03 {
        return Some(Power::Off);
    }
    let l = u32::from(reply[2]);
    let percent = if quarters { l.min(4) * 25 } else { l };
    Some(level(percent, matches!(reply[3], 0x01 | 0x02)))
}

/// H6 (`steelseries-headsets.md` section 4.2, the Nova 3 Wireless and Nova 5):
/// byte 0 B0; byte 1 the link, 03 connected; byte 3 the level in percent; byte 4
/// = 01 charging.
pub(super) fn h6(reply: &[u8]) -> Option<Power> {
    if reply.len() < 5 || reply[0] != 0xB0 {
        return None;
    }
    if reply[1] != 0x03 {
        return Some(Power::Off);
    }
    Some(level(u32::from(reply[3]), reply[4] == 0x01))
}

/// H7 (section 4, with the fuller layout of section 4.2 of
/// `steelseries-headsets.md`): byte 0 B0 (a 7P+ capture there, which answers
/// open question 27); byte 1 the link, only 03 is connected (00 not paired, 01
/// searching, 02 paired but off); byte 2 the level 0–4 (× 25 %); byte 3 = 01
/// charging.
pub(super) fn h7(reply: &[u8]) -> Option<Power> {
    if reply.len() < 4 || reply[0] != 0xB0 {
        return None;
    }
    if reply[1] != 0x03 {
        return Some(Power::Off);
    }
    Some(level(u32::from(reply[2]).min(4) * 25, reply[3] == 0x01))
}

/// The base station's and GameHub's state byte (section 4, H8 and H9; byte 15 in
/// section 4.2 of `steelseries-headsets.md`): 01 off, 02 charging by cable, 04
/// charged (on the cable), 08 on battery. Other values: not understood.
pub(super) fn station(state: u8, percent: u32) -> Option<Power> {
    match state {
        0x01 => Some(Power::Off),
        // Full, but on the cable, as H5 counts its "full on the cable".
        0x02 | 0x04 => Some(level(percent, true)),
        0x08 => Some(level(percent, false)),
        _ => None,
    }
}

/// A base station's level 0–8 in percent: 0, 12, 25, 37, 50, 62, 75, 87, 100
/// (section 4.2 of `steelseries-headsets.md`, the vendor model's table).
pub(super) fn eighths(steps: u8) -> u32 {
    u32::from(steps.min(8)) * 125 / 10
}

/// H8 (section 4; G34): starts 06 B0 (G34's assumption, confirmed by section 4.2
/// of `steelseries-headsets.md`); byte 6 the level 0–8, byte 15 the state.
pub(super) fn h8(reply: &[u8]) -> Option<Power> {
    if reply.len() < 16 || reply[..2] != [0x06, 0xB0] {
        return None;
    }
    station(reply[15], eighths(reply[6]))
}

/// H9 (section 4; G35): starts 01 B0; byte 6 the level in percent, byte 15 the
/// state. Other reports (the GameHub sends 07 on its own) are not the reply.
pub(super) fn h9(reply: &[u8]) -> Option<Power> {
    if reply.len() < 16 || reply[..2] != [0x01, 0xB0] {
        return None;
    }
    station(reply[15], u32::from(reply[6]))
}

/// H10 (section 4): bytes 3 and 4 the left and right bud's state (03 out of the
/// case), bytes 5 and 6 their levels; the lower level of the buds that are out.
/// No charging state. The reply starts with B0 (open question 27, answered by
/// question 15 of `steelseries-headsets.md`: a GameBuds X dongle's capture).
pub(super) fn h10(reply: &[u8]) -> Option<Power> {
    if reply.len() < 7 || reply[0] != 0xB0 {
        return None;
    }
    let out = [(reply[3], reply[5]), (reply[4], reply[6])]
        .into_iter()
        .filter(|&(state, _)| state == 0x03)
        .map(|(_, l)| u32::from(l))
        .min();
    Some(out.map_or(Power::Off, |l| level(l, false)))
}
