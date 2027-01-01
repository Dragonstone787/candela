//! LIFX lights: strips and beams (a colour per zone) and Ceiling lights (a matrix),
//! over LIFX's own LAN protocol. **Experimental**: written from
//! `docs/protocols/lifx.md` only (section numbers below are its own) and tried on
//! stand-ins only.
//!
//! - **What is opened** (section 2): a light whose vendor is LIFX and whose product
//!   number the description names with its abilities ([`product`]). Relay switches
//!   and numbers it doesn't name are left alone and named: an unknown one may be a
//!   relay switch. The description names no single-colour bulbs, so those are left
//!   alone too, though their messages are here (question 6 of section 14).
//! - **Colours** (section 7): newer strips take up to 82 zones in a message, older
//!   ones a message per run of equal zones, a matrix a message per tile, or, past 64
//!   pixels, a hidden frame that is then copied to the visible one. A thread per
//!   light sends the newest frame, waits for the light's acknowledgement (half a
//!   second at most) and sends no more than 20 messages a second (section 8). A
//!   frame the light acknowledged isn't sent again: nothing goes out for a still
//!   picture but a question every five seconds whether the light is still there.
//! - **Given back** at the end: the colours it had, then off if it was off.
//! - **Never** (section 11): only the messages of [`ALLOWED`], in the forms
//!   [`message`] takes, can be sent. No names, places, effects, relays or firmware.
//!   Whether the light writes its last colour to permanent memory is an open
//!   question; the description's answer is the capped rate and no repeats.

use crate::light::{Layout, NetKind, NetLight};
use crate::refind::Refind;
use crate::wled::{resolve, stretch};
use crate::{Found, Search};
use candela_core::device::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, Resend, ZoneInfo,
    ZoneLayout,
};
use candela_core::products::{Drawing, LedSpec, ModelBuilder, PathRole, ZoneSpec, svg};
use candela_core::{Rgb, SleepShow};
use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Where lights listen.
pub const PORT: u16 = 56700;
/// The most zones one message carries (section 6).
const ZONES_MAX: usize = 82;
/// The most pixels one message carries.
const PIXELS_MAX: usize = 64;
/// The most messages a second one light takes (section 8).
const MESSAGES_PER_SECOND: f32 = 20.0;
/// The most runs of equal zones a frame has on an older strip, a message each:
/// neighbours are joined down to it, so it still gets two frames a second.
const RUNS_MAX: usize = 10;
/// The white the colours are mixed with, as the golden packets have it.
const KELVIN: u16 = 3500;
/// The hidden frame a large matrix is drawn into.
const HIDDEN: u8 = 1;

const GET_SERVICE: u16 = 2;
const SERVICE: u16 = 3;
const GET_FIRMWARE: u16 = 14;
const FIRMWARE: u16 = 15;
const GET_PRODUCT: u16 = 32;
const PRODUCT: u16 = 33;
const ACKNOWLEDGED: u16 = 45;
const GET_COLOUR: u16 = 101;
const SET_COLOUR: u16 = 102;
const COLOUR: u16 = 107;
const SET_POWER: u16 = 117;
const NOT_KNOWN: u16 = 223;
const SET_RUN: u16 = 501;
const GET_RUN: u16 = 502;
const ONE_ZONE: u16 = 503;
const EIGHT_ZONES: u16 = 506;
const SET_ZONES: u16 = 510;
const GET_ZONES: u16 = 511;
const ZONES: u16 = 512;
const GET_TILES: u16 = 701;
const TILES: u16 = 702;
const GET_PIXELS: u16 = 707;
const PIXELS: u16 = 711;
const SET_PIXELS: u16 = 715;
const COPY_FRAME: u16 = 716;

/// Every message Candela sends, with the length of its payload (section 6).
const ALLOWED: &[(u16, usize)] = &[
    (GET_SERVICE, 0),
    (GET_FIRMWARE, 0),
    (GET_PRODUCT, 0),
    (GET_COLOUR, 0),
    (SET_COLOUR, 13),
    (SET_POWER, 6),
    (SET_RUN, 15),
    (GET_RUN, 2),
    (SET_ZONES, 664),
    (GET_ZONES, 0),
    (GET_TILES, 0),
    (GET_PIXELS, 6),
    (SET_PIXELS, 522),
    (COPY_FRAME, 15),
];

/// Ask for an acknowledgement.
const ACK: u8 = 2;
/// Ask for a reply (the search only: a question is answered anyway).
const REPLY: u8 = 1;

/// A colour as the light has it: hue, saturation, brightness, kelvin (section 4).
type Hsbk = [u8; 8];
type Serial = [u8; 6];

/// The one place a message is made; every byte that leaves passes it. `None`: not
/// a message of section 6 in the form Candela uses it, so it is never sent.
fn message(
    to: Option<Serial>,
    source: u32,
    flags: u8,
    seq: u8,
    kind: u16,
    payload: &[u8],
) -> Option<Vec<u8>> {
    if !ALLOWED.contains(&(kind, payload.len())) || source < 2 || flags & !(ACK | REPLY) != 0 {
        return None;
    }
    // Only the search goes to every light.
    let search = kind == GET_SERVICE;
    if search != to.is_none() {
        return None;
    }
    let fits = match kind {
        SET_POWER => matches!(payload[..2], [0, 0] | [0xFF, 0xFF]),
        SET_RUN => payload[0] <= payload[1] && payload[14] <= 1,
        SET_ZONES => payload[4] <= 1 && (1..=ZONES_MAX).contains(&usize::from(payload[7])),
        SET_PIXELS => payload[1] == 1 && payload[2] <= HIDDEN,
        COPY_FRAME => payload[1..4] == [1, HIDDEN, 0] && payload[14] == 0,
        _ => true,
    };
    if !fits {
        return None;
    }
    let mut m = Vec::with_capacity(36 + payload.len());
    m.extend_from_slice(&(36 + payload.len() as u16).to_le_bytes());
    m.extend_from_slice(&[0x00, if search { 0x34 } else { 0x14 }]);
    m.extend_from_slice(&source.to_le_bytes());
    m.extend_from_slice(&to.unwrap_or_default());
    m.extend_from_slice(&[0; 8]);
    m.extend_from_slice(&[flags, seq]);
    m.extend_from_slice(&[0; 8]);
    m.extend_from_slice(&kind.to_le_bytes());
    m.extend_from_slice(&[0; 2]);
    m.extend_from_slice(payload);
    Some(m)
}

/// A message a light sent.
#[derive(Clone, Debug, PartialEq)]
struct Heard {
    source: u32,
    serial: Serial,
    seq: u8,
    kind: u16,
    payload: Vec<u8>,
}

/// Reads a datagram; `None` when it isn't a whole message of this protocol.
fn parse(b: &[u8]) -> Option<Heard> {
    let u16_at = |i: usize| Some(u16::from_le_bytes([*b.get(i)?, *b.get(i + 1)?]));
    if b.len() < 36 || usize::from(u16_at(0)?) != b.len() || u16_at(2)? & 0x0FFF != 1024 {
        return None;
    }
    Some(Heard {
        source: u32::from_le_bytes(b[4..8].try_into().ok()?),
        serial: b[8..14].try_into().ok()?,
        seq: b[23],
        kind: u16_at(32)?,
        payload: b[36..].to_vec(),
    })
}

/// A colour as the light takes it.
fn hsbk(c: Rgb) -> Hsbk {
    let [r, g, b] = [c.r, c.g, c.b].map(f64::from);
    let max = r.max(g).max(b);
    let spread = max - r.min(g).min(b);
    let degrees = if spread == 0.0 {
        0.0
    } else if max == r {
        (60.0 * (g - b) / spread).rem_euclid(360.0)
    } else if max == g {
        60.0 * (b - r) / spread + 120.0
    } else {
        60.0 * (r - g) / spread + 240.0
    };
    let hue = ((degrees * 65536.0 / 360.0).round() as u32 % 65536) as u16;
    let saturation = if max == 0.0 {
        0
    } else {
        (spread / max * 65535.0).round() as u16
    };
    let brightness = (max * 257.0) as u16;
    let mut out = [0; 8];
    for (o, v) in out
        .chunks_exact_mut(2)
        .zip([hue, saturation, brightness, KELVIN])
    {
        o.copy_from_slice(&v.to_le_bytes());
    }
    out
}

/// How a light takes its colours (section 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    /// One colour.
    Single,
    /// This many zones, up to 82 in a message.
    Zones(usize),
    /// This many zones, a message per run of equal ones.
    Runs(usize),
    /// Tiles of `w` × `h` pixels.
    Matrix { tiles: usize, w: usize, h: usize },
}

impl Shape {
    fn colours(self) -> usize {
        match self {
            Shape::Single => 1,
            Shape::Zones(n) | Shape::Runs(n) => n,
            Shape::Matrix { tiles, w, h } => tiles * w * h,
        }
    }

    /// Whole rows of a matrix in one message.
    fn rows(w: usize) -> usize {
        (PIXELS_MAX / w).max(1)
    }

    /// Messages one frame takes (the most, on an older strip).
    fn messages(self) -> usize {
        match self {
            Shape::Single => 1,
            Shape::Zones(n) => n.div_ceil(ZONES_MAX).max(1),
            Shape::Runs(n) => n.clamp(1, RUNS_MAX),
            Shape::Matrix { tiles, w, h } if w * h <= PIXELS_MAX => tiles,
            Shape::Matrix { tiles, w, h } => tiles * (h.div_ceil(Self::rows(w)) + 1),
        }
    }
}

/// The messages that show `colours`, and which of them is acknowledged: the one
/// that makes the frame visible, or a chain of tiles' first (section 8).
fn frame(shape: Shape, colours: &[Hsbk]) -> (Vec<(u16, Vec<u8>)>, usize) {
    let mut out: Vec<(u16, Vec<u8>)> = Vec::new();
    match shape {
        Shape::Single => {
            let mut p = vec![0];
            p.extend_from_slice(&colours[0]);
            p.extend_from_slice(&[0; 4]);
            out.push((SET_COLOUR, p));
        }
        Shape::Zones(_) => {
            let count = colours.chunks(ZONES_MAX).count();
            for (i, part) in colours.chunks(ZONES_MAX).enumerate() {
                let mut p = vec![0; 4];
                p.push(u8::from(i + 1 == count));
                p.extend_from_slice(&((i * ZONES_MAX) as u16).to_le_bytes());
                p.push(part.len() as u8);
                p.extend(part.iter().flatten());
                p.resize(664, 0);
                out.push((SET_ZONES, p));
            }
        }
        Shape::Runs(_) => {
            let runs = runs(colours);
            for (i, &(first, last)) in runs.iter().enumerate() {
                let mut p = vec![first as u8, last as u8];
                p.extend_from_slice(&colours[first]);
                p.extend_from_slice(&[0; 4]);
                p.push(u8::from(i + 1 == runs.len()));
                out.push((SET_RUN, p));
            }
        }
        Shape::Matrix { w, h, .. } => {
            let hidden = w * h > PIXELS_MAX;
            for (tile, pixels) in colours.chunks(w * h).enumerate() {
                let rows = Shape::rows(w);
                for (i, part) in pixels.chunks(rows * w).enumerate() {
                    let frame = if hidden { HIDDEN } else { 0 };
                    let mut p = vec![tile as u8, 1, frame, 0, (i * rows) as u8, w as u8];
                    p.extend_from_slice(&[0; 4]);
                    p.extend(part.iter().flatten());
                    p.resize(522, 0);
                    out.push((SET_PIXELS, p));
                }
                if hidden {
                    let mut p = vec![tile as u8, 1, HIDDEN, 0, 0, 0, 0, 0, w as u8, h as u8];
                    p.extend_from_slice(&[0; 5]);
                    out.push((COPY_FRAME, p));
                }
            }
            if !hidden {
                return (out, 0);
            }
        }
    }
    let last = out.len() - 1;
    (out, last)
}

/// The runs of equal neighbours: first and last index of each.
fn runs<T: PartialEq>(all: &[T]) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    for i in 0..all.len() {
        match out.last_mut() {
            Some((first, last)) if all[*first] == all[i] => *last = i,
            _ => out.push((i, i)),
        }
    }
    out
}

/// Joins the most alike neighbours until at most `most` runs are left (the longer
/// run's colour stays).
fn join(mut colors: Vec<Rgb>, most: usize) -> Vec<Rgb> {
    loop {
        let runs = runs(&colors);
        if runs.len() <= most.max(1) {
            return colors;
        }
        let apart = |a: Rgb, b: Rgb| {
            [(a.r, b.r), (a.g, b.g), (a.b, b.b)]
                .iter()
                .map(|&(x, y)| u32::from(x.abs_diff(y)))
                .sum::<u32>()
        };
        let Some(i) =
            (1..runs.len()).min_by_key(|&i| apart(colors[runs[i - 1].0], colors[runs[i].0]))
        else {
            return colors;
        };
        let (a, b) = (runs[i - 1], runs[i]);
        let keep = if a.1 - a.0 >= b.1 - b.0 { a.0 } else { b.0 };
        let colour = colors[keep];
        colors[a.0..=b.1].fill(colour);
    }
}

/// What a product is, by its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sort {
    Single,
    /// Zones; `extended`: takes them all in one message.
    Zones {
        extended: bool,
    },
    /// A Ceiling light: a matrix whose last pixel is the uplight.
    Ceiling,
}

/// The products the description names, with what matters of them (section 2): the
/// strips and beams that take every zone in one message...
const STRIPS: &[u32] = &[
    56, 117, 118, 119, 120, 141, 142, 143, 144, 151, 152, 161, 162, 203, 204, 205, 206, 207, 208,
    211, 213, 214, 279, 300,
];
/// ...the Ceiling lights (section 9)...
const CEILINGS: &[u32] = &[176, 177, 201, 202, 265, 266];
/// ...single-colour lights (it gives no numbers yet: question 6 of section 14)...
const SINGLE: &[u32] = &[];
/// ...and the switches, which have relays instead of lamps.
const SWITCHES: &[u32] = &[70, 71, 84, 89, 115, 116, 226];

/// What product `number` is and how it takes colours with firmware `fw` (major,
/// minor), or why Candela leaves it alone.
fn product(vendor: u32, number: u32, fw: (u16, u16)) -> Result<(&'static str, Sort), String> {
    if vendor != 1 {
        return Err(format!("a light of another maker (number {vendor})"));
    }
    let extended = fw >= (2, 77);
    Ok(match number {
        31 => ("LIFX Z", Sort::Zones { extended: false }),
        32 => ("LIFX Z", Sort::Zones { extended }),
        38 => ("LIFX Beam", Sort::Zones { extended }),
        n if STRIPS.contains(&n) => ("LIFX strip", Sort::Zones { extended: true }),
        n if CEILINGS.contains(&n) => ("LIFX Ceiling", Sort::Ceiling),
        n if SINGLE.contains(&n) => ("LIFX light", Sort::Single),
        n if SWITCHES.contains(&n) => {
            return Err("a LIFX Switch: it has relays, no lamp".into());
        }
        n => {
            return Err(format!(
                "a LIFX product Candela doesn't know yet (number {n}), so it is left alone"
            ));
        }
    })
}

/// How long the light is given.
#[derive(Clone, Copy, Debug)]
struct Pace {
    /// For the answer to a question, asked up to three times.
    answer: Duration,
    /// For the acknowledgement of a frame.
    ack: Duration,
    /// Between messages.
    gap: Duration,
    /// Between looks at whether it is still there.
    check: Duration,
    /// Between looks while it doesn't answer.
    retry: Duration,
}

impl Pace {
    const DEFAULT: Pace = Pace {
        answer: Duration::from_secs(1),
        ack: Duration::from_millis(500),
        gap: Duration::from_millis(50),
        check: Duration::from_secs(5),
        retry: Duration::from_secs(1),
    };
}

/// Questions and frames in a row without an answer before a light counts as gone.
const GONE_AFTER: u32 = 6;

/// A number for Candela as the sender: not 0 or 1.
fn source() -> u32 {
    use std::hash::{BuildHasher, Hasher};
    let n = std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish() as u32;
    n.max(2)
}

/// The conversation with one light. Its socket hears only the light's address;
/// what isn't an answer to the last question is dropped.
struct Talk {
    socket: UdpSocket,
    source: u32,
    serial: Serial,
    seq: u8,
    pace: Pace,
}

impl Talk {
    fn open(to: SocketAddr, serial: Serial, pace: Pace) -> Result<Self, String> {
        let any: SocketAddr = if to.is_ipv4() {
            (Ipv4Addr::UNSPECIFIED, 0).into()
        } else {
            (std::net::Ipv6Addr::UNSPECIFIED, 0).into()
        };
        let socket = UdpSocket::bind(any)
            .and_then(|s| s.connect(to).map(|()| s))
            .map_err(|e| e.to_string())?;
        Ok(Self {
            socket,
            source: source(),
            serial,
            seq: 0,
            pace,
        })
    }

    /// Sends a message of [`ALLOWED`]; returns its sequence number.
    fn send(&mut self, kind: u16, payload: &[u8], flags: u8) -> Result<u8, String> {
        self.seq = self.seq.wrapping_add(1);
        let to = (kind != GET_SERVICE).then_some(self.serial);
        let m = message(to, self.source, flags, self.seq, kind, payload)
            .ok_or_else(|| format!("message {kind} isn't one Candela sends"))?;
        // A light that went away may answer the last datagram with "refused":
        // whether it is there is told by its answers.
        let _ = self.socket.send(&m);
        Ok(self.seq)
    }

    /// The next message with sequence `seq` until `until`, from the light itself.
    fn hear(&self, seq: u8, until: Instant) -> Option<Heard> {
        let mut buf = [0u8; 2048];
        loop {
            let left = until.checked_duration_since(Instant::now())?;
            let _ = self
                .socket
                .set_read_timeout(Some(left.max(Duration::from_millis(1))));
            match self.socket.recv(&mut buf) {
                Ok(n) => {
                    let Some(h) = parse(&buf[..n]) else { continue };
                    let ours = self.serial == h.serial || self.serial == Serial::default();
                    if h.source == self.source && h.seq == seq && ours {
                        return Some(h);
                    }
                }
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                // "Refused" comes back at once: don't spin until the time is over.
                Err(_) => std::thread::sleep(Duration::from_millis(5)),
            }
        }
    }

    /// Asks once and waits for one of `wanted`.
    fn ask_once(
        &mut self,
        kind: u16,
        payload: &[u8],
        wanted: &[u16],
    ) -> Result<Option<Heard>, String> {
        let seq = self.send(kind, payload, 0)?;
        let until = Instant::now() + self.pace.answer;
        while let Some(h) = self.hear(seq, until) {
            if h.kind == NOT_KNOWN {
                return Err(format!("it doesn't know message {kind}"));
            }
            if wanted.contains(&h.kind) {
                return Ok(Some(h));
            }
        }
        Ok(None)
    }

    /// Asks up to three times (section 8).
    fn ask(&mut self, kind: u16, payload: &[u8], wanted: &[u16]) -> Result<Heard, String> {
        for _ in 0..3 {
            if let Some(h) = self.ask_once(kind, payload, wanted)? {
                return Ok(h);
            }
        }
        Err("it doesn't answer".into())
    }

    /// Sends a message until the light acknowledges it, up to three times.
    fn set(&mut self, kind: u16, payload: &[u8]) -> Result<(), String> {
        for _ in 0..3 {
            let sent = Instant::now();
            let seq = self.send(kind, payload, ACK)?;
            if self.acknowledged(seq, sent + self.pace.ack)? {
                std::thread::sleep(
                    (sent + self.pace.gap).saturating_duration_since(Instant::now()),
                );
                return Ok(());
            }
        }
        Err("it doesn't answer".into())
    }

    fn acknowledged(&self, seq: u8, until: Instant) -> Result<bool, String> {
        while let Some(h) = self.hear(seq, until) {
            match h.kind {
                ACKNOWLEDGED => return Ok(true),
                NOT_KNOWN => return Err("it doesn't know a message Candela sent".into()),
                _ => {}
            }
        }
        Ok(false)
    }

    /// Shows a frame and waits for its acknowledgement; false when none came.
    fn show(&mut self, shape: Shape, colours: &[Hsbk]) -> Result<bool, String> {
        let (messages, acked) = frame(shape, colours);
        let mut seq = 0;
        for (i, (kind, payload)) in messages.iter().enumerate() {
            let s = self.send(*kind, payload, if i == acked { ACK } else { 0 })?;
            if i == acked {
                seq = s;
            }
        }
        self.acknowledged(seq, Instant::now() + self.pace.ack)
    }

    /// The light's colour, power and name.
    fn state(&mut self) -> Result<State, String> {
        let h = self.ask(GET_COLOUR, &[], &[COLOUR])?;
        State::parse(&h.payload).ok_or_else(|| "it answered something unexpected".into())
    }

    /// The colours it shows, for giving them back.
    fn colours(&mut self, shape: Shape) -> Result<Vec<Hsbk>, String> {
        let odd = || "it answered something unexpected".to_string();
        let mut out = vec![Hsbk::default(); shape.colours()];
        match shape {
            Shape::Single => out[0] = self.state()?.colour,
            Shape::Zones(n) => return self.zones().map(|z| stretch_raw(z, n)),
            Shape::Runs(n) => {
                let mut at = 0;
                while at < n {
                    let last = (at + 7).min(n - 1);
                    let (_, first, got) = self.eight(at as u8, last as u8)?;
                    if first != at || got.is_empty() {
                        return Err(odd());
                    }
                    for c in got {
                        if at < n {
                            out[at] = c;
                            at += 1;
                        }
                    }
                }
            }
            Shape::Matrix { tiles, w, h } => {
                let rows = Shape::rows(w);
                for tile in 0..tiles {
                    for y in (0..h).step_by(rows) {
                        let ask = [tile as u8, 1, 0, 0, y as u8, w as u8];
                        let h2 = self.ask(GET_PIXELS, &ask, &[PIXELS])?;
                        if h2.payload.len() != 517
                            || h2.payload[0] != tile as u8
                            || h2.payload[3] != y as u8
                        {
                            return Err(odd());
                        }
                        let at = (tile * h + y) * w;
                        let n = (rows.min(h - y)) * w;
                        for (o, c) in out[at..at + n]
                            .iter_mut()
                            .zip(h2.payload[5..].chunks_exact(8))
                        {
                            o.copy_from_slice(c);
                        }
                    }
                }
            }
        }
        Ok(out)
    }

    /// Every zone of a newer strip, however many replies they come in.
    fn zones(&mut self) -> Result<Vec<Hsbk>, String> {
        for _ in 0..3 {
            let seq = self.send(GET_ZONES, &[], 0)?;
            let until = Instant::now() + self.pace.answer;
            let mut have: BTreeMap<usize, Hsbk> = BTreeMap::new();
            while let Some(h) = self.hear(seq, until) {
                if h.kind == NOT_KNOWN {
                    return Err("it doesn't know its zones".into());
                }
                if h.kind != ZONES || h.payload.len() != 661 {
                    continue;
                }
                let count = usize::from(u16::from_le_bytes([h.payload[0], h.payload[1]]));
                let first = usize::from(u16::from_le_bytes([h.payload[2], h.payload[3]]));
                let n = usize::from(h.payload[4]).min(ZONES_MAX);
                for (i, c) in h.payload[5..].chunks_exact(8).take(n).enumerate() {
                    if first + i < count
                        && let Ok(c) = c.try_into()
                    {
                        have.insert(first + i, c);
                    }
                }
                if count > 0 && have.len() == count {
                    return Ok(have.into_values().collect());
                }
            }
        }
        Err("it doesn't answer".into())
    }

    /// Up to eight zones of an older strip: how many it has in all, the first of
    /// these, and their colours.
    fn eight(&mut self, first: u8, last: u8) -> Result<(usize, usize, Vec<Hsbk>), String> {
        let h = self.ask(GET_RUN, &[first, last], &[EIGHT_ZONES, ONE_ZONE])?;
        let whole = if h.kind == ONE_ZONE { 10 } else { 66 };
        if h.payload.len() != whole {
            return Err("it answered something unexpected".into());
        }
        let colours = h.payload[2..]
            .chunks_exact(8)
            .filter_map(|c| c.try_into().ok())
            .collect();
        Ok((
            usize::from(h.payload[0]),
            usize::from(h.payload[1]),
            colours,
        ))
    }

    /// What the light is and how it takes colours (section 7, "Open"). Only asks.
    fn look(&mut self) -> Result<Look, String> {
        let odd = || "it answered something unexpected".to_string();
        let h = self.ask(GET_PRODUCT, &[], &[PRODUCT])?;
        let u32_at = |p: &[u8], i: usize| {
            p.get(i..i + 4)
                .and_then(|b| b.try_into().ok())
                .map(u32::from_le_bytes)
        };
        let (vendor, number) = u32_at(&h.payload, 0)
            .zip(u32_at(&h.payload, 4))
            .ok_or_else(odd)?;
        let h = self.ask(GET_FIRMWARE, &[], &[FIRMWARE])?;
        let u16_at = |i: usize| {
            h.payload
                .get(i..i + 2)
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
        };
        let (minor, major) = u16_at(16).zip(u16_at(18)).ok_or_else(odd)?;
        let (model, sort) =
            product(vendor, number, (major, minor)).map_err(|why| format!("it is {why}"))?;
        let shape = match sort {
            Sort::Single => Shape::Single,
            Sort::Zones { extended: true } => Shape::Zones(self.zones()?.len()),
            Sort::Zones { extended: false } => Shape::Runs(self.eight(0, 7)?.0.max(1)),
            Sort::Ceiling => {
                let h = self.ask(GET_TILES, &[], &[TILES])?;
                if h.payload.len() != 882 {
                    return Err(odd());
                }
                let tiles = usize::from(h.payload[881]);
                let size = |i: usize| {
                    let at = 1 + i * 55 + 16;
                    (usize::from(h.payload[at]), usize::from(h.payload[at + 1]))
                };
                if !(1..=16).contains(&tiles) {
                    return Err(odd());
                }
                let (w, h) = size(0);
                if !(1..=PIXELS_MAX).contains(&w) || h == 0 || (1..tiles).any(|i| size(i) != (w, h))
                {
                    return Err("its pixels are laid out in a way Candela doesn't know".into());
                }
                Shape::Matrix { tiles, w, h }
            }
        };
        if shape.colours() > crate::wled::MAX_LEDS {
            return Err("it has more zones than Candela drives".into());
        }
        Ok(Look {
            model,
            firmware: format!("{major}.{minor}"),
            shape,
            uplight: sort == Sort::Ceiling,
        })
    }
}

/// `raw` cut or filled with black to `n` colours.
fn stretch_raw(mut raw: Vec<Hsbk>, n: usize) -> Vec<Hsbk> {
    raw.resize(n, hsbk(Rgb::BLACK));
    raw
}

/// What a light says it shows.
#[derive(Clone, Debug, PartialEq)]
struct State {
    colour: Hsbk,
    on: bool,
    name: String,
}

impl State {
    fn parse(p: &[u8]) -> Option<Self> {
        if p.len() != 52 {
            return None;
        }
        Some(Self {
            colour: p[..8].try_into().ok()?,
            on: p[10..12] != [0, 0],
            name: String::from_utf8_lossy(&p[12..44])
                .trim_matches(|c: char| c == '\0' || c.is_whitespace())
                .to_string(),
        })
    }
}

/// What a light is.
#[derive(Clone, Debug, PartialEq)]
struct Look {
    model: &'static str,
    firmware: String,
    shape: Shape,
    uplight: bool,
}

fn id_of(serial: Serial) -> String {
    let hex: String = serial.iter().map(|b| format!("{b:02x}")).collect();
    format!("lifx:{hex}")
}

fn serial_of(id: &str) -> Option<Serial> {
    let hex = id
        .strip_prefix("lifx:")
        .filter(|h| h.len() == 12 && h.is_ascii())?;
    let mut out = Serial::default();
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()?;
    }
    (out != Serial::default()).then_some(out)
}

/// Asks the light at `host` what it is.
pub fn read(host: &str, port: u16) -> Result<NetLight, String> {
    read_with(host, port, Pace::DEFAULT)
}

fn read_with(host: &str, port: u16, pace: Pace) -> Result<NetLight, String> {
    let at = |e: String| format!("the LIFX light at {host:?}: {e}");
    let mut talk = Talk::open(resolve(host, port)?, Serial::default(), pace).map_err(at)?;
    // The search, to this address alone: the answer says which light it is.
    let serial = (0..3)
        .find_map(|_| {
            let seq = talk.send(GET_SERVICE, &[], REPLY).ok()?;
            let until = Instant::now() + pace.answer;
            std::iter::from_fn(|| talk.hear(seq, until))
                .find(|h| h.kind == SERVICE && h.serial != Serial::default())
                .map(|h| h.serial)
        })
        .ok_or_else(|| format!("no LIFX light answers at {host:?}"))?;
    talk.serial = serial;
    let look = talk.look().map_err(at)?;
    let state = talk.state().map_err(at)?;
    Ok(NetLight {
        id: id_of(serial),
        kind: NetKind::Lifx,
        host: host.trim().to_string(),
        port: (port != PORT).then_some(port),
        name: if state.name.is_empty() {
            look.model.into()
        } else {
            state.name
        },
        model: look.model.into(),
        firmware: Some(look.firmware),
        token: None,
        layout: Layout {
            leds: look.shape.colours(),
            matrix: match look.shape {
                Shape::Matrix { w, h, .. } => Some([w as u16, h as u16]),
                _ => None,
            },
            uplight: look.uplight,
            ..Default::default()
        },
        hue: None,
    })
}

/// Searches the network for LIFX lights for `wait`.
pub(crate) fn discover(wait: Duration, from: &[Ipv4Addr]) -> Search {
    search(&[(Ipv4Addr::BROADCAST, PORT).into()], wait, from)
}

fn search(targets: &[SocketAddr], wait: Duration, from: &[Ipv4Addr]) -> Search {
    #[derive(Default)]
    struct Seen {
        at: Option<SocketAddr>,
        product: Option<(u32, u32)>,
        name: Option<String>,
    }
    let mut out = Search::default();
    let socket = match crate::senders::Senders::bind(from) {
        Ok(s) => s,
        Err(e) => {
            out.notes
                .push(format!("Candela can't search for LIFX lights: {e}"));
            return out;
        }
    };
    socket.set_broadcast(true);
    let source = source();
    let mut seen: BTreeMap<Serial, Seen> = BTreeMap::new();
    let started = Instant::now();
    // Three times over about two seconds: datagrams get lost.
    let every = (wait / 4).min(Duration::from_millis(700));
    let mut rounds = 0u32;
    let mut buf = [0u8; 2048];
    while started.elapsed() < wait {
        if rounds < 3 && started.elapsed() >= every * rounds {
            if let Some(m) = message(None, source, REPLY, rounds as u8, GET_SERVICE, &[]) {
                for t in targets {
                    socket.send_to(&m, *t);
                }
            }
            rounds += 1;
        }
        socket.set_read_timeout(Duration::from_millis(50));
        let Ok((n, from)) = socket.recv_from(&mut buf) else {
            continue;
        };
        let Some(h) =
            parse(&buf[..n]).filter(|h| h.source == source && h.serial != Serial::default())
        else {
            continue;
        };
        if h.kind == SERVICE && h.payload.first() == Some(&1) {
            if seen.len() >= crate::MAX_FOUND && !seen.contains_key(&h.serial) {
                continue;
            }
            let l = seen.entry(h.serial).or_default();
            l.at.get_or_insert(from);
            // What it is and what it is called, as long as it hasn't said.
            for (missing, kind) in [
                (l.product.is_none(), GET_PRODUCT),
                (l.name.is_none(), GET_COLOUR),
            ] {
                if missing && let Some(m) = message(Some(h.serial), source, 0, 0, kind, &[]) {
                    socket.reply(&m, from);
                }
            }
            continue;
        }
        let Some(l) = seen.get_mut(&h.serial).filter(|l| l.at == Some(from)) else {
            continue;
        };
        match h.kind {
            PRODUCT if h.payload.len() >= 8 => {
                let n = |i: usize| u32::from_le_bytes([0, 1, 2, 3].map(|k| h.payload[i + k]));
                l.product = Some((n(0), n(4)));
            }
            COLOUR => l.name = State::parse(&h.payload).map(|s| s.name),
            _ => {}
        }
    }
    for (serial, l) in seen {
        let Some(at) = l.at else { continue };
        // The firmware only decides how colours are sent, not what the light is.
        let model = match l.product.map(|(v, n)| product(v, n, (0, 0))) {
            Some(Ok((model, _))) => model,
            Some(Err(why)) => {
                let name = l
                    .name
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| at.ip().to_string());
                out.notes.push(format!("{name:?} is {why}."));
                continue;
            }
            None => "",
        };
        out.found.push(Found {
            kind: NetKind::Lifx,
            host: at.ip().to_string(),
            port: None,
            name: l
                .name
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| "LIFX light".into()),
            model: model.into(),
            id: Some(id_of(serial)),
        });
    }
    out
}

/// What the device wants of its light's thread, and what that learnt.
#[derive(Default)]
struct Queue {
    want: Option<Vec<Rgb>>,
    /// The frame the light acknowledged.
    shown: Option<Vec<Rgb>>,
    stop: bool,
    misses: u32,
}

struct Shared {
    queue: Mutex<Queue>,
    wake: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The thread that talks to a running light; it ends once the light is gone.
struct Link {
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<Talk>>,
}

impl Link {
    fn start(id: &str, talk: Talk, shape: Shape) -> std::io::Result<Self> {
        let shared = Arc::new(Shared {
            queue: Mutex::new(Queue::default()),
            wake: Condvar::new(),
        });
        let s = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name(format!("net-{id}"))
            .spawn(move || run(talk, &s, shape))?;
        Ok(Self {
            shared,
            thread: Some(thread),
        })
    }

    fn gone(&self) -> bool {
        self.shared.lock().misses >= GONE_AFTER
    }

    fn want(&self, colors: Vec<Rgb>) {
        let mut q = self.shared.lock();
        if q.want.as_ref() != Some(&colors) {
            q.want = Some(colors);
            drop(q);
            self.shared.wake.notify_all();
        }
    }

    /// Waits until the light shows the newest frame, or is gone.
    fn flush(&self, within: Duration) {
        let q = self.shared.lock();
        let _ = self
            .shared
            .wake
            .wait_timeout_while(q, within, |q| q.want != q.shown && q.misses < GONE_AFTER);
    }

    /// Ends the thread; the conversation, unless the light is gone.
    fn finish(mut self) -> Option<Talk> {
        self.shared.lock().stop = true;
        self.shared.wake.notify_all();
        let talk = self.thread.take()?.join().ok()?;
        (!self.gone()).then_some(talk)
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.shared.lock().stop = true;
        self.shared.wake.notify_all();
    }
}

fn run(mut talk: Talk, shared: &Shared, shape: Shape) -> Talk {
    let pace = talk.pace;
    let mut next_at = Instant::now();
    let mut check_at = next_at + pace.check;
    // What the light said it shows since the last frame: another answer later
    // means another app or a restart changed it, and the frame goes out again.
    let mut said: Option<State> = None;
    loop {
        let colors = {
            let mut q = shared.lock();
            loop {
                if q.stop || q.misses >= GONE_AFTER {
                    return talk;
                }
                let now = Instant::now();
                let due = q.want.is_some() && q.want != q.shown;
                if due && now >= next_at {
                    break q.want.clone();
                }
                if now >= check_at {
                    break None;
                }
                let until = if due { next_at.min(check_at) } else { check_at };
                q = shared
                    .wake
                    .wait_timeout(q, until.saturating_duration_since(now))
                    .map_or_else(|e| e.into_inner().0, |(q, _)| q);
            }
        };
        let answered = if let Some(colors) = colors {
            let started = Instant::now();
            let joined = match shape {
                Shape::Runs(_) => join(colors.clone(), RUNS_MAX),
                _ => colors.clone(),
            };
            let raw: Vec<Hsbk> = joined.iter().map(|c| hsbk(*c)).collect();
            let sent = frame(shape, &raw).0.len() as u32;
            let ok = talk.show(shape, &raw).unwrap_or(false);
            next_at = started + pace.gap * sent;
            said = None;
            if ok {
                shared.lock().shown = Some(colors);
            }
            ok
        } else {
            let state = talk
                .ask_once(GET_COLOUR, &[], &[COLOUR])
                .ok()
                .flatten()
                .and_then(|h| State::parse(&h.payload));
            if let Some(state) = &state
                && said.get_or_insert_with(|| state.clone()) != state
            {
                shared.lock().shown = None;
                said = None;
            }
            state.is_some()
        };
        let mut q = shared.lock();
        q.misses = if answered { 0 } else { q.misses + 1 };
        check_at = Instant::now() + if answered { pace.check } else { pace.retry };
        drop(q);
        shared.wake.notify_all();
    }
}

/// The light before Candela took it.
#[derive(Clone, Debug, PartialEq)]
struct Before {
    on: bool,
    shape: Shape,
    colours: Vec<Hsbk>,
}

/// A LIFX light.
pub struct Lifx {
    light: NetLight,
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    drawing: Option<Drawing>,
    shape: Shape,
    pace: Pace,
    before: Option<Before>,
    link: Option<Link>,
    refind: Refind,
}

impl Lifx {
    /// Opens the light as the settings have it: nothing is sent until it starts.
    pub fn open(light: &NetLight) -> Self {
        let (zones, drawing) = model(light);
        let leds = light.layout.leds.max(1);
        Self {
            info: DeviceInfo {
                id: light.id.clone(),
                name: if light.name.is_empty() {
                    "LIFX light".into()
                } else {
                    light.name.clone()
                },
                vendor: "LIFX".into(),
                kind: if light.layout.matrix.is_some() || leds == 1 {
                    DeviceKind::Other
                } else {
                    DeviceKind::LedStrip
                },
                driver: "lifx".into(),
                location: match light.port {
                    Some(p) => format!("{}:{p}", light.host),
                    None => light.host.clone(),
                },
                serial: light.id.strip_prefix("lifx:").map(str::to_string),
                firmware: light.firmware.clone(),
                product: None,
            },
            zones,
            drawing,
            shape: match light.layout.matrix {
                Some([w, h]) => {
                    let (w, h) = (usize::from(w), usize::from(h));
                    Shape::Matrix {
                        tiles: (leds / (w * h).max(1)).max(1),
                        w,
                        h,
                    }
                }
                None if leds == 1 => Shape::Single,
                None => Shape::Zones(leds),
            },
            pace: Pace::DEFAULT,
            before: None,
            link: None,
            refind: Refind::new(),
            light: light.clone(),
        }
    }
}

/// A light's zones, and a matrix's drawing: its tiles side by side, each row by
/// row from the top left; a Ceiling's last pixel is its uplight, a zone of its own.
fn model(light: &NetLight) -> (Vec<ZoneInfo>, Option<Drawing>) {
    const PITCH: f32 = 20.0;
    let leds = light.layout.leds.max(1);
    let Some([w, h]) = light.layout.matrix.filter(|[w, h]| {
        let tile = usize::from(*w) * usize::from(*h);
        tile > 0 && leds.is_multiple_of(tile)
    }) else {
        return if leds == 1 {
            (vec![ZoneInfo::new("Light", 1, ZoneLayout::Single)], None)
        } else {
            (vec![ZoneInfo::new("Strip", leds, ZoneLayout::Linear)], None)
        };
    };
    let tiles = leds / (usize::from(w) * usize::from(h));
    let uplight = light.layout.uplight && tiles == 1 && leds > 1;
    let (tw, th) = (f32::from(w) * PITCH, f32::from(h) * PITCH);
    let foot = if uplight { 16.0 } else { 0.0 };
    let mut b = ModelBuilder::generic(
        "generic.led_matrix",
        "LED matrix",
        [tw * tiles as f32, th + foot],
    );
    for t in 0..tiles {
        let x0 = t as f32 * tw;
        b.path(
            PathRole::Body,
            1,
            svg::Path::new().round_rect(x0, 0.0, tw, th, 4.0).build(),
        );
        let mut dots: Vec<LedSpec> = (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .map(|(x, y)| {
                LedSpec::rect(
                    x0 + (f32::from(x) + 0.5) * PITCH,
                    (f32::from(y) + 0.5) * PITCH,
                    12.0,
                    12.0,
                )
            })
            .collect();
        if uplight {
            dots.pop();
        }
        let name = if tiles == 1 {
            "Face".to_string()
        } else {
            format!("Tile {}", t + 1)
        };
        b.zone(ZoneSpec::new(name, [x0, 0.0, tw, th], dots));
    }
    if uplight {
        let y = th + 2.0;
        b.path(
            PathRole::Body,
            1,
            svg::Path::new().round_rect(0.0, y, tw, 12.0, 4.0).build(),
        );
        b.zone(ZoneSpec::new(
            "Uplight",
            [0.0, y, tw, 12.0],
            vec![LedSpec::rect(tw / 2.0, y + 6.0, tw * 0.8, 6.0)],
        ));
    }
    let m = b.build();
    (m.zones, Some(m.drawing))
}

impl Device for Lifx {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn drawing(&self) -> Option<Drawing> {
        self.drawing.clone()
    }

    fn capabilities(&self) -> Capabilities {
        let mut caps = Capabilities::live(MESSAGES_PER_SECOND / self.shape.messages() as f32)
            .with_note("Experimental: not yet tried on a real light.");
        if matches!(self.shape, Shape::Runs(_)) {
            caps = caps.with_note(format!(
                "This strip takes one message per stretch of equal colour, so Candela joins its zones to {RUNS_MAX} stretches at most."
            ));
        }
        if self.shape.colours() != self.light.layout.leds.max(1) {
            caps = caps.with_note(format!(
                "The light has {} zones now, {} when Candela last read it: press Read it again (About) to place them all.",
                self.shape.colours(),
                self.light.layout.leds
            ));
        }
        caps
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.link = None;
        self.refind.starting(&mut self.light);
        let name = self.info.name.clone();
        let failed = |e: String| DeviceError::Io(format!("{name:?}: {e}"));
        let serial = serial_of(&self.light.id)
            .ok_or_else(|| DeviceError::Protocol(format!("{name:?}: its id isn't a LIFX serial")))?;
        let to = resolve(&self.light.host, self.light.port()).map_err(DeviceError::Io)?;
        // Another light at this address doesn't answer to the serial.
        let mut talk = Talk::open(to, serial, self.pace).map_err(failed)?;
        let look = talk.look().map_err(failed)?;
        let saved_matrix = matches!(self.shape, Shape::Matrix { .. });
        let matrix = matches!(look.shape, Shape::Matrix { .. });
        if (matrix || saved_matrix) && look.shape != self.shape {
            return Err(DeviceError::Protocol(format!(
                "{name:?} has other pixels than when Candela read it: press Read it again (About)"
            )));
        }
        self.shape = look.shape;
        let on = talk.state().map_err(failed)?.on;
        if self.before.is_none() {
            self.before = Some(Before {
                on,
                shape: self.shape,
                colours: talk.colours(self.shape).map_err(failed)?,
            });
        }
        if !on {
            // Black first, so it doesn't flash its old colour.
            let black = vec![hsbk(Rgb::BLACK); self.shape.colours()];
            for (kind, payload) in frame(self.shape, &black).0 {
                talk.set(kind, &payload).map_err(failed)?;
            }
            talk.set(SET_POWER, &[0xFF, 0xFF, 0, 0, 0, 0])
                .map_err(failed)?;
        }
        let link = Link::start(&self.light.id, talk, self.shape)
            .map_err(|e| DeviceError::Io(e.to_string()))?;
        self.link = Some(link);
        self.refind.started();
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let Some(link) = &self.link else {
            return Ok(());
        };
        if link.gone() {
            tracing::info!("{:?} doesn't answer", self.info.name);
            return Err(DeviceError::Disconnected);
        }
        let n = self.shape.colours();
        link.want(if colors.len() == n {
            colors.to_vec()
        } else {
            stretch(colors, n)
        });
        Ok(())
    }

    fn resend(&self) -> Resend {
        // The light keeps its colours, and its thread knows whether a frame arrived.
        Resend::NEVER
    }

    fn show_sleep(&mut self, show: &SleepShow<'_>) -> DeviceResult<()> {
        // The light keeps what it shows. The service may end right after, so the
        // frame goes out now.
        candela_core::sleep::show_as_frames(self, show)?;
        if let Some(link) = &self.link {
            link.flush(self.pace.ack * 4);
        }
        Ok(())
    }

    fn stop(&mut self) -> DeviceResult<()> {
        let Some(talk) = self.link.take().map(Link::finish) else {
            return Ok(());
        };
        // Gone: it gets its own back once it answers again and Candela lets go then.
        let Some(mut talk) = talk else {
            return Ok(());
        };
        let Some(before) = self.before.take() else {
            return Ok(());
        };
        let given = frame(before.shape, &before.colours)
            .0
            .into_iter()
            .chain((!before.on).then(|| (SET_POWER, vec![0; 6])))
            .try_for_each(|(kind, payload)| talk.set(kind, &payload));
        if let Err(e) = given {
            tracing::debug!("{:?}: giving back what it showed: {e}", self.info.name);
            self.before = Some(before);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    const SERIAL: Serial = [0xD0, 0x73, 0xD5, 0x00, 0x13, 0x37];
    const RED: Rgb = Rgb::new(255, 0, 0);
    const GREEN: Rgb = Rgb::new(0, 255, 0);
    const BLUE: Rgb = Rgb::new(0, 0, 255);

    fn hex(s: &str) -> Vec<u8> {
        s.split_whitespace()
            .map(|b| u8::from_str_radix(b, 16).unwrap())
            .collect()
    }

    /// The golden packets' header after the length: source 2, the serial, flags,
    /// sequence.
    fn head(rest: &str, zeros: usize) -> Vec<u8> {
        let mut m = hex(rest);
        m.resize(m.len() + zeros, 0);
        m
    }

    #[test]
    fn messages_are_the_golden_packets_byte_for_byte() {
        let to = Some(SERIAL);
        assert_eq!(
            message(None, 2, REPLY, 0, GET_SERVICE, &[]).unwrap(),
            hex(
                "24 00 00 34 02 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 01 00 00 00 00 00 00 00 00 00 02 00 00 00"
            )
        );
        assert_eq!(
            message(to, 2, 0, 2, GET_PRODUCT, &[]).unwrap(),
            hex(
                "24 00 00 14 02 00 00 00 d0 73 d5 00 13 37 00 00 00 00 00 00 00 00 00 02 00 00 00 00 00 00 00 00 20 00 00 00"
            )
        );
        let first = |shape: Shape, colors: &[Rgb], at: usize, flags: u8, seq: u8| {
            let raw: Vec<Hsbk> = colors.iter().map(|c| hsbk(*c)).collect();
            let (kind, payload) = frame(shape, &raw).0.swap_remove(at);
            message(to, 2, flags, seq, kind, &payload).unwrap()
        };
        assert_eq!(
            first(Shape::Single, &[GREEN], 0, ACK, 1),
            hex(
                "31 00 00 14 02 00 00 00 d0 73 d5 00 13 37 00 00 00 00 00 00 00 00 02 01 00 00 00 00 00 00 00 00 66 00 00 00 00 55 55 ff ff ff ff ac 0d 00 00 00 00"
            )
        );
        assert_eq!(
            message(to, 2, ACK, 8, SET_POWER, &[0xFF, 0xFF, 0, 0, 0, 0]).unwrap(),
            hex(
                "2a 00 00 14 02 00 00 00 d0 73 d5 00 13 37 00 00 00 00 00 00 00 00 02 08 00 00 00 00 00 00 00 00 75 00 00 00 ff ff 00 00 00 00"
            )
        );
        let zones = first(Shape::Zones(3), &[RED, GREEN, BLUE], 0, ACK, 10);
        assert_eq!(zones.len(), 700);
        assert_eq!(
            zones,
            head(
                "bc 02 00 14 02 00 00 00 d0 73 d5 00 13 37 00 00 00 00 00 00 00 00 02 0a 00 00 00 00 00 00 00 00 fe 01 00 00 00 00 00 00 01 00 00 03 00 00 ff ff ff ff ac 0d 55 55 ff ff ff ff ac 0d ab aa ff ff ff ff ac 0d",
                632
            )
        );
        assert_eq!(
            first(Shape::Runs(2), &[RED, BLUE], 0, 0, 11),
            hex(
                "33 00 00 14 02 00 00 00 d0 73 d5 00 13 37 00 00 00 00 00 00 00 00 00 0b 00 00 00 00 00 00 00 00 f5 01 00 00 00 00 00 00 ff ff ff ff ac 0d 00 00 00 00 00"
            )
        );
        assert_eq!(
            first(Shape::Runs(2), &[RED, BLUE], 1, ACK, 12),
            hex(
                "33 00 00 14 02 00 00 00 d0 73 d5 00 13 37 00 00 00 00 00 00 00 00 02 0c 00 00 00 00 00 00 00 00 f5 01 00 00 01 01 ab aa ff ff ff ff ac 0d 00 00 00 00 01"
            )
        );
        // The packet's other 62 pixels are zeros throughout.
        let mut raw = vec![Hsbk::default(); 64];
        raw[0] = hsbk(RED);
        raw[1] = hsbk(BLUE);
        let tile = Shape::Matrix {
            tiles: 1,
            w: 8,
            h: 8,
        };
        let (kind, payload) = frame(tile, &raw).0.swap_remove(0);
        assert_eq!(
            message(to, 2, ACK, 13, kind, &payload).unwrap(),
            head(
                "2e 02 00 14 02 00 00 00 d0 73 d5 00 13 37 00 00 00 00 00 00 00 00 02 0d 00 00 00 00 00 00 00 00 cb 02 00 00 00 01 00 00 00 08 00 00 00 00 00 00 ff ff ff ff ac 0d ab aa ff ff ff ff ac 0d",
                496
            )
        );
        let wide = Shape::Matrix {
            tiles: 1,
            w: 16,
            h: 8,
        };
        assert_eq!(
            first(wide, &[RED; 128], 2, ACK, 16),
            hex(
                "33 00 00 14 02 00 00 00 d0 73 d5 00 13 37 00 00 00 00 00 00 00 00 02 10 00 00 00 00 00 00 00 00 cc 02 00 00 00 01 01 00 00 00 00 00 10 08 00 00 00 00 00"
            )
        );
        assert_eq!(hsbk(Rgb::BLACK), [0, 0, 0, 0, 0, 0, 0xAC, 0x0D]);
    }

    #[test]
    fn nothing_but_section_6_can_be_made() {
        // Every type, with every payload length Candela uses: only the pairs of
        // the list pass, whatever the payload.
        let lengths: Vec<usize> = ALLOWED.iter().map(|a| a.1).chain([1, 4, 36]).collect();
        for kind in 0..=u16::MAX {
            if ALLOWED.iter().any(|a| a.0 == kind) {
                continue;
            }
            for &len in &lengths {
                for to in [None, Some(SERIAL)] {
                    assert!(
                        message(to, 2, 0, 0, kind, &vec![0; len]).is_none(),
                        "{kind}"
                    );
                }
            }
        }
        // The forbidden ones of section 11 by number.
        for kind in [
            24, 38, 49, 52, 103, 119, 122, 143, 146, 508, 703, 719, 817, 906, 910,
        ] {
            assert!(!ALLOWED.iter().any(|a| a.0 == kind), "{kind}");
        }
        let to = Some(SERIAL);
        let refused = |kind, payload: &[u8]| message(to, 2, ACK, 0, kind, payload).is_none();
        assert!(
            refused(SET_POWER, &[1, 0, 0, 0, 0, 0]),
            "neither on nor off"
        );
        assert!(refused(SET_COLOUR, &[0; 12]));
        let mut run = [0u8; 15];
        run[14] = 2;
        assert!(refused(SET_RUN, &run));
        assert!(refused(SET_ZONES, &[0; 664]), "no zones");
        assert!(refused(COPY_FRAME, &[0; 15]), "from the visible frame");
        assert!(refused(GET_SERVICE, &[]), "a search to one light");
        assert!(
            message(None, 2, ACK, 0, SET_POWER, &[0; 6]).is_none(),
            "to every light"
        );
        assert!(message(to, 1, 0, 0, GET_COLOUR, &[]).is_none());
        // Every datagram is made by it: nothing else in this file sends.
        let source = include_str!("lifx.rs");
        let code = &source[..source.find("#[cfg(test)]").unwrap()];
        assert_eq!(code.matches(".send(&m)").count(), 1);
        assert_eq!(code.matches(".send_to(&m,").count(), 1);
        assert_eq!(code.matches(".send_to(").count(), 1);
        assert_eq!(code.matches(".reply(&m,").count(), 1);
        assert_eq!(code.matches(".reply(").count(), 1);
        assert_eq!(code.matches("socket.send").count(), 2);
    }

    #[test]
    fn products_are_told_by_the_descriptions_numbers() {
        let zones = |n, fw| match product(1, n, fw).unwrap().1 {
            Sort::Zones { extended } => extended,
            s => panic!("{n}: {s:?}"),
        };
        assert!(!zones(31, (4, 0)) && !zones(32, (2, 76)) && !zones(38, (1, 90)));
        assert!(
            zones(32, (2, 77)) && zones(38, (3, 0)) && zones(117, (1, 0)) && zones(300, (4, 0))
        );
        for n in CEILINGS {
            assert_eq!(product(1, *n, (4, 0)).unwrap().1, Sort::Ceiling);
        }
        for n in SWITCHES {
            assert!(product(1, *n, (4, 0)).unwrap_err().contains("Switch"));
        }
        for n in [0, 1, 27, 55, 57, 121, 9999] {
            assert!(
                product(1, n, (4, 0))
                    .unwrap_err()
                    .contains(&format!("number {n}"))
            );
        }
        assert!(product(2, 32, (4, 0)).is_err());
    }

    #[test]
    fn older_strips_get_ten_runs_at_most() {
        let many: Vec<Rgb> = (0..40).map(|i| Rgb::new(i * 6, 0, 0)).collect();
        let joined = join(many.clone(), RUNS_MAX);
        assert_eq!((joined.len(), runs(&joined).len()), (40, RUNS_MAX));
        assert_eq!(join(many[..10].to_vec(), RUNS_MAX), many[..10]);
        // The two alike are joined, the odd one out stays.
        let three = [
            Rgb::new(10, 0, 0),
            Rgb::new(12, 0, 0),
            Rgb::new(12, 0, 0),
            BLUE,
        ];
        assert_eq!(
            join(three.to_vec(), 2),
            [three[1], three[1], three[1], BLUE]
        );
    }

    #[test]
    fn long_strips_and_wide_matrices_come_in_parts() {
        let (m, acked) = frame(Shape::Zones(100), &[hsbk(RED); 100]);
        assert_eq!((m.len(), acked), (2, 1));
        assert_eq!(
            (&m[0].1[4..8], &m[1].1[4..8]),
            (&[0, 0, 0, 82][..], &[1, 82, 0, 18][..])
        );
        let wide = Shape::Matrix {
            tiles: 1,
            w: 16,
            h: 8,
        };
        let (m, acked) = frame(wide, &[hsbk(RED); 128]);
        let kinds: Vec<u16> = m.iter().map(|m| m.0).collect();
        assert_eq!(
            (kinds, acked),
            (vec![SET_PIXELS, SET_PIXELS, COPY_FRAME], 2)
        );
        assert_eq!(
            (&m[0].1[..6], &m[1].1[..6]),
            (&[0, 1, 1, 0, 0, 16][..], &[0, 1, 1, 0, 4, 16][..])
        );
        let chain = Shape::Matrix {
            tiles: 5,
            w: 8,
            h: 8,
        };
        assert_eq!(
            (frame(chain, &[hsbk(RED); 320]).0.len(), chain.messages()),
            (5, 5)
        );
        assert_eq!(wide.messages(), 3);
    }

    /// A light on 127.0.0.1 that keeps what it is told.
    struct FakeLight {
        port: u16,
        state: Arc<Mutex<FakeState>>,
        stop: Arc<AtomicBool>,
    }

    struct FakeState {
        product: u32,
        firmware: (u16, u16),
        on: bool,
        colours: Vec<Hsbk>,
        hidden: Vec<Hsbk>,
        size: (usize, usize),
        silent: bool,
        /// Drops this many acknowledgements.
        deaf: u32,
        log: Vec<(u16, Vec<u8>)>,
    }

    impl Drop for FakeLight {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
        }
    }

    /// What the light `serial` answers to `h`.
    fn reply(h: &Heard, serial: Serial, kind: u16, payload: &[u8]) -> Vec<u8> {
        let mut m = Vec::new();
        m.extend_from_slice(&(36 + payload.len() as u16).to_le_bytes());
        m.extend_from_slice(&[0x00, 0x14]);
        m.extend_from_slice(&h.source.to_le_bytes());
        m.extend_from_slice(&serial);
        m.extend_from_slice(&[0; 9]);
        m.push(h.seq);
        m.extend_from_slice(&[0; 8]);
        m.extend_from_slice(&kind.to_le_bytes());
        m.extend_from_slice(&[0; 2]);
        m.extend_from_slice(payload);
        m
    }

    fn fake(product: u32, firmware: (u16, u16), size: (usize, usize)) -> FakeLight {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket
            .set_read_timeout(Some(Duration::from_millis(50)))
            .unwrap();
        let port = socket.local_addr().unwrap().port();
        let n = size.0 * size.1;
        let state = Arc::new(Mutex::new(FakeState {
            product,
            firmware,
            on: true,
            colours: vec![hsbk(Rgb::new(9, 8, 7)); n],
            hidden: vec![Hsbk::default(); n],
            size,
            silent: false,
            deaf: 0,
            log: Vec::new(),
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let (st, sp) = (Arc::clone(&state), Arc::clone(&stop));
        std::thread::spawn(move || {
            let mut buf = [0u8; 2048];
            while !sp.load(Ordering::SeqCst) {
                let Ok((n, from)) = socket.recv_from(&mut buf) else {
                    continue;
                };
                let Some(h) = parse(&buf[..n]) else { continue };
                let mut s = st.lock().unwrap();
                if s.silent || (h.kind != GET_SERVICE && h.serial != SERIAL) {
                    continue;
                }
                s.log.push((h.kind, h.payload.clone()));
                let flags = buf[22];
                for (kind, payload) in answer(&mut s, &h, flags) {
                    let _ = socket.send_to(&reply(&h, SERIAL, kind, &payload), from);
                }
            }
        });
        FakeLight { port, state, stop }
    }

    fn answer(s: &mut FakeState, h: &Heard, flags: u8) -> Vec<(u16, Vec<u8>)> {
        let p = &h.payload;
        let colours =
            |b: &[u8]| -> Vec<Hsbk> { b.chunks_exact(8).map(|c| c.try_into().unwrap()).collect() };
        let n = s.colours.len();
        let mut out = Vec::new();
        match h.kind {
            GET_SERVICE => out.push((SERVICE, vec![1, 0x7C, 0xDD, 0, 0])),
            GET_PRODUCT => {
                let mut r = 1u32.to_le_bytes().to_vec();
                r.extend_from_slice(&s.product.to_le_bytes());
                r.extend_from_slice(&[0; 4]);
                out.push((PRODUCT, r));
            }
            GET_FIRMWARE => {
                let mut r = vec![0; 16];
                r.extend_from_slice(&s.firmware.1.to_le_bytes());
                r.extend_from_slice(&s.firmware.0.to_le_bytes());
                out.push((FIRMWARE, r));
            }
            GET_COLOUR => {
                let mut r = s.colours[0].to_vec();
                r.extend_from_slice(&[0, 0]);
                r.extend_from_slice(&if s.on { [0xFF, 0xFF] } else { [0, 0] });
                r.extend_from_slice(b"Desk");
                r.resize(52, 0);
                out.push((COLOUR, r));
            }
            GET_ZONES => {
                for (i, part) in s.colours.chunks(82).enumerate() {
                    let mut r = (n as u16).to_le_bytes().to_vec();
                    r.extend_from_slice(&((i * 82) as u16).to_le_bytes());
                    r.push(part.len() as u8);
                    r.extend(part.iter().flatten());
                    r.resize(661, 0);
                    out.push((ZONES, r));
                }
            }
            GET_RUN => {
                let first = usize::from(p[0]);
                let mut r = vec![n as u8, p[0]];
                r.extend(s.colours[first..].iter().take(8).flatten());
                r.resize(66, 0);
                out.push((EIGHT_ZONES, r));
            }
            GET_TILES => {
                let mut r = vec![0; 882];
                (r[17], r[18]) = (s.size.0 as u8, s.size.1 as u8);
                r[881] = 1;
                out.push((TILES, r));
            }
            GET_PIXELS => {
                let at = usize::from(p[4]) * s.size.0;
                let mut r = vec![p[0], p[2], p[3], p[4], p[5]];
                // Frame, x, y, width as asked.
                r[1] = 0;
                r.extend(s.colours[at..].iter().take(64).flatten());
                r.resize(517, 0);
                out.push((PIXELS, r));
            }
            SET_COLOUR => s.colours.fill(p[1..9].try_into().unwrap()),
            SET_POWER => s.on = p[0] != 0,
            SET_RUN => {
                let c: Hsbk = p[2..10].try_into().unwrap();
                s.colours[usize::from(p[0])..=usize::from(p[1])].fill(c);
            }
            SET_ZONES => {
                let first = usize::from(p[5]);
                let count = usize::from(p[7]);
                s.colours[first..first + count].copy_from_slice(&colours(&p[8..])[..count]);
            }
            SET_PIXELS => {
                let at = usize::from(p[4]) * s.size.0;
                let part = colours(&p[10..]);
                let count = part.len().min(n - at);
                let to = if p[2] == 1 {
                    &mut s.hidden
                } else {
                    &mut s.colours
                };
                to[at..at + count].copy_from_slice(&part[..count]);
            }
            COPY_FRAME => s.colours = s.hidden.clone(),
            other => panic!("message {other}"),
        }
        if flags & ACK != 0 {
            if s.deaf > 0 {
                s.deaf -= 1;
            } else {
                out.push((ACKNOWLEDGED, Vec::new()));
            }
        }
        out
    }

    const FAST: Pace = Pace {
        answer: Duration::from_millis(80),
        ack: Duration::from_millis(60),
        gap: Duration::from_millis(2),
        check: Duration::from_millis(60),
        retry: Duration::from_millis(20),
    };

    fn device(f: &FakeLight) -> Lifx {
        let light = read_with("127.0.0.1", f.port, FAST).unwrap();
        assert!(light.check().is_ok(), "{light:?}");
        let mut d = Lifx::open(&light);
        d.pace = FAST;
        d
    }

    fn eventually(what: &str, mut ok: impl FnMut() -> bool) {
        let until = Instant::now() + Duration::from_secs(30);
        while !ok() {
            assert!(Instant::now() < until, "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn count(f: &FakeLight, kind: u16) -> usize {
        let s = f.state.lock().unwrap();
        s.log.iter().filter(|l| l.0 == kind).count()
    }

    #[test]
    fn a_strip_shows_its_zones_and_gets_its_own_back() {
        let f = fake(117, (3, 90), (90, 1));
        f.state.lock().unwrap().on = false;
        let own = f.state.lock().unwrap().colours.clone();
        let mut d = device(&f);
        assert_eq!(d.info().id, "lifx:d073d5001337");
        assert_eq!((d.info().name.as_str(), d.total_leds()), ("Desk", 90));
        d.start().unwrap();
        // Black before the power, so nothing flashes.
        {
            let s = f.state.lock().unwrap();
            assert!(s.on && s.colours.iter().all(|c| *c == hsbk(Rgb::BLACK)));
            let at = |kind| s.log.iter().position(|l| l.0 == kind).unwrap();
            assert!(at(SET_ZONES) < at(SET_POWER));
        }
        let colors: Vec<Rgb> = (0..90).map(|i| Rgb::new(255 - i, i, 0)).collect();
        d.write_frame(&colors).unwrap();
        let want: Vec<Hsbk> = colors.iter().map(|c| hsbk(*c)).collect();
        eventually("the frame", || f.state.lock().unwrap().colours == want);
        d.stop().unwrap();
        let s = f.state.lock().unwrap();
        assert!(!s.on && s.colours == own);
    }

    #[test]
    fn a_still_picture_is_sent_once_and_again_only_when_another_app_changed_it() {
        let f = fake(117, (3, 90), (10, 1));
        let mut d = device(&f);
        d.start().unwrap();
        // The first two acknowledgements get lost: the newest frame goes again.
        f.state.lock().unwrap().deaf = 2;
        for _ in 0..5 {
            d.write_frame(&[RED; 10]).unwrap();
        }
        eventually("three tries", || count(&f, SET_ZONES) == 3);
        eventually("a look at it", || count(&f, GET_COLOUR) >= 5);
        d.write_frame(&[RED; 10]).unwrap();
        assert_eq!(count(&f, SET_ZONES), 3, "nothing for a still picture");
        f.state.lock().unwrap().colours.fill(hsbk(GREEN));
        eventually("shown again", || {
            f.state.lock().unwrap().colours[0] == hsbk(RED)
        });
        d.stop().unwrap();
    }

    #[test]
    fn an_older_strip_takes_runs() {
        let f = fake(31, (1, 5), (16, 1));
        let own: Vec<Hsbk> = (0..16).map(|i| hsbk(Rgb::new(i * 10, 1, 2))).collect();
        f.state.lock().unwrap().colours = own.clone();
        let mut d = device(&f);
        d.start().unwrap();
        assert!(
            d.capabilities()
                .notes
                .iter()
                .any(|n| n.contains("stretches"))
        );
        let mut colors = vec![RED; 16];
        colors[8..].fill(BLUE);
        d.write_frame(&colors).unwrap();
        eventually("both halves", || {
            let s = f.state.lock().unwrap();
            s.colours[7] == hsbk(RED) && s.colours[8] == hsbk(BLUE)
        });
        assert_eq!((count(&f, SET_RUN), count(&f, SET_ZONES)), (2, 0));
        d.stop().unwrap();
        assert_eq!(f.state.lock().unwrap().colours, own);
    }

    #[test]
    fn a_ceiling_is_drawn_hidden_and_has_an_uplight() {
        let f = fake(201, (4, 0), (16, 8));
        let own = f.state.lock().unwrap().colours.clone();
        let mut d = device(&f);
        let zones: Vec<(&str, usize)> = d
            .zones()
            .iter()
            .map(|z| (z.name.as_str(), z.led_count))
            .collect();
        assert_eq!(zones, [("Face", 127), ("Uplight", 1)]);
        assert_eq!(d.drawing().unwrap().leds.len(), 128);
        d.start().unwrap();
        let mut colors = vec![RED; 128];
        colors[127] = BLUE;
        d.write_frame(&colors).unwrap();
        eventually("the uplight, at x 15 and y 7", || {
            let s = f.state.lock().unwrap();
            s.colours[7 * 16 + 15] == hsbk(BLUE) && s.colours[0] == hsbk(RED)
        });
        assert_eq!((count(&f, SET_PIXELS), count(&f, COPY_FRAME)), (2, 1));
        d.stop().unwrap();
        assert_eq!(f.state.lock().unwrap().colours, own);
    }

    #[test]
    fn a_silent_light_counts_as_gone_and_gets_its_own_back_later() {
        let f = fake(117, (3, 90), (4, 1));
        let own = f.state.lock().unwrap().colours.clone();
        let mut d = device(&f);
        d.start().unwrap();
        d.write_frame(&[RED; 4]).unwrap();
        eventually("the frame", || {
            f.state.lock().unwrap().colours[0] == hsbk(RED)
        });
        f.state.lock().unwrap().silent = true;
        eventually("gone", || {
            matches!(d.write_frame(&[BLUE; 4]), Err(DeviceError::Disconnected))
        });
        d.stop().unwrap();
        assert!(d.start().is_err());
        f.state.lock().unwrap().silent = false;
        d.start().unwrap();
        d.write_frame(&[GREEN; 4]).unwrap();
        eventually("the full picture again", || {
            f.state.lock().unwrap().colours == vec![hsbk(GREEN); 4]
        });
        d.stop().unwrap();
        assert_eq!(f.state.lock().unwrap().colours, own);
    }

    #[test]
    fn off_and_dimmed_hold_for_sleep() {
        let f = fake(117, (3, 90), (2, 1));
        let mut d = device(&f);
        assert!(d.sleep_lighting().off_and_dim);
        d.start().unwrap();
        d.write_frame(&[RED; 2]).unwrap();
        d.show_sleep(&SleepShow::Off).unwrap();
        assert_eq!(f.state.lock().unwrap().colours, vec![hsbk(Rgb::BLACK); 2]);
        // After waking it is taken over again, and the end still gives its own back.
        d.start().unwrap();
        d.write_frame(&[RED; 2]).unwrap();
        eventually("red again", || {
            f.state.lock().unwrap().colours[0] == hsbk(RED)
        });
        d.stop().unwrap();
        assert_eq!(f.state.lock().unwrap().colours[0], hsbk(Rgb::new(9, 8, 7)));
    }

    #[test]
    fn switches_and_unknown_products_are_left_alone() {
        for number in [70, 27] {
            let f = fake(number, (3, 90), (1, 1));
            assert!(read_with("127.0.0.1", f.port, FAST).is_err());
            let to = SocketAddr::from(([127, 0, 0, 1], f.port));
            let s = search(&[to], Duration::from_millis(400), &[]);
            assert!(s.found.is_empty() && s.notes.len() == 1, "{s:?}");
            let log = &f.state.lock().unwrap().log;
            assert!(
                log.iter()
                    .all(|l| [GET_SERVICE, GET_PRODUCT, GET_FIRMWARE, GET_COLOUR].contains(&l.0)),
                "only questions"
            );
        }
        let f = fake(32, (3, 90), (8, 1));
        let to = SocketAddr::from(([127, 0, 0, 1], f.port));
        let s = search(&[to], Duration::from_millis(400), &[]);
        assert_eq!(s.found.len(), 1, "{s:?}");
        let l = &s.found[0];
        assert_eq!(
            (l.name.as_str(), l.model.as_str(), l.id.as_deref()),
            ("Desk", "LIFX Z", Some("lifx:d073d5001337"))
        );
    }

    #[test]
    fn a_search_keeps_only_so_many_answers() {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        let to = socket.local_addr().unwrap();
        std::thread::spawn(move || {
            let mut buf = [0u8; 2048];
            loop {
                // What asked may be gone: Windows says so in the next read.
                let Ok((n, from)) = socket.recv_from(&mut buf) else {
                    continue;
                };
                if let Some(h) = parse(&buf[..n]).filter(|h| h.kind == GET_SERVICE) {
                    for i in 0..crate::MAX_FOUND as u8 + 20 {
                        let serial = [0xD0, 0x73, 0xD5, 0, 1, i];
                        let m = reply(&h, serial, SERVICE, &[1, 0, 0, 0, 0]);
                        let _ = socket.send_to(&m, from);
                    }
                }
            }
        });
        let s = search(&[to], Duration::from_millis(400), &[]);
        assert_eq!(s.found.len(), crate::MAX_FOUND);
    }

    #[test]
    fn answers_to_others_and_broken_ones_are_dropped() {
        let ours = message(Some(SERIAL), 7, 0, 3, GET_COLOUR, &[]).unwrap();
        let h = parse(&ours).unwrap();
        assert_eq!(
            (h.source, h.serial, h.seq, h.kind),
            (7, SERIAL, 3, GET_COLOUR)
        );
        assert!(parse(&ours[..35]).is_none());
        let mut long = ours.clone();
        long.push(0);
        assert!(parse(&long).is_none(), "its length doesn't fit");
        assert!(parse(&[]).is_none());
        assert_eq!(serial_of("lifx:d073d5001337"), Some(SERIAL));
        for bad in [
            "lifx:",
            "lifx:d073d50013",
            "lifx:zz73d5001337",
            "wled:d073d5001337",
        ] {
            assert_eq!(serial_of(bad), None, "{bad}");
        }
    }
}
