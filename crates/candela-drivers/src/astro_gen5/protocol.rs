//! The base station's messages (sections 4 to 6 and 11 of
//! `docs/protocols/astro-a50-gen5.md`): how a request is laid out, what comes
//! back, the values in the replies, and the allow-list ([`Gate`]) every report
//! passes right before it is written.
//!
//! Every message is one 64-byte report 0x02: `02 0C ll 00 ii fs`, then its
//! parameters (section 4.1). `ll` counts the bytes from offset 3 on, `ii` is the
//! feature's index from the root's lookup, `fs` the function number in the high
//! nibble and the software id in the low one: Candela's is 0x9 (section 5), an
//! event has 0.

use crate::hid_lamparray::descriptor::{APPLICATION, Field, Kind};

/// The report id, both ways.
pub(super) const REPORT: u8 = 0x02;
/// The constant at offset 1 of every frame seen (section 4.1).
const MARK: u8 = 0x0C;
/// A report with its id.
pub(super) const LEN: usize = 64;
/// Candela's software id (section 5).
pub(super) const SW: u8 = 0x9;
/// The root feature's index, the only fixed one (section 4.2).
pub(super) const ROOT: u8 = 0x00;
/// Offset 4 of an error reply.
const ERROR_INDEX: u8 = 0xFF;
/// The most parameter bytes one request can carry: the length byte is at most
/// 0x3C, three of which are the route, index and function bytes.
const MAX_PARAMS: usize = 0x3C - 3;

/// The vendor collection (section 2).
pub(super) const USAGE_PAGE: u16 = 0xFF32;
pub(super) const USAGE: u16 = 0x0074;

/// Feature numbers (section 4.3).
pub(super) mod feature {
    /// Device information: model, firmware version (function 1 only).
    pub const INFO: u16 = 0x0100;
    /// Battery and dock flag.
    pub const BATTERY: u16 = 0x0104;
    /// Sleep timer (seen on the A50 X only).
    pub const SLEEP: u16 = 0x0108;
    /// Base light.
    pub const LIGHT: u16 = 0x0110;
    /// Headset volume: read only here.
    pub const VOLUME: u16 = 0x0200;
    /// Equalisers: read only here (question 3).
    pub const EQUALISER: u16 = 0x020D;
    /// Dock and headset-on events: events only.
    pub const DOCK: u16 = 0x020E;
    /// Sidetone.
    pub const SIDETONE: u16 = 0x0604;
    /// Game/voice mix: read only here.
    pub const MIX: u16 = 0x0609;
    /// Headset tones (seen on the A50 X only).
    pub const TONES: u16 = 0x060B;
    /// Stream-port mixer: its read 2 (the microphone state) only, on the A50 X.
    pub const MIXER: u16 = 0x0800;
    /// Microphone noise gate.
    pub const NOISE_GATE: u16 = 0x0801;
}

use feature::*;

/// The function and software id byte of Candela's request for `function`.
pub(super) const fn fs(function: u8) -> u8 {
    (function << 4) | SW
}

/// The steps of sidetone: 0 (off) to 6 (section 4.4.3).
pub(super) const SIDETONE_TOP: u8 = 6;
/// The base light: 0 to 100 % (section 4.4.6).
pub(super) const LIGHT_TOP: u8 = 100;
/// Headset tones: 0 none, 1 all, 2 minimal (section 4.4.7).
pub(super) const TONES_TOP: u8 = 2;
/// The first byte of every sleep timer value (section 4.4.5).
pub(super) const SLEEP_LEAD: u8 = 0x3C;
/// The sleep timer's minutes G HUB offers, 0 meaning never (section 4.4.5): the
/// only ones Candela writes.
pub(super) const SLEEP_MINUTES: [u8; 4] = [0, 15, 30, 60];
/// The mix's top: 0 to 12, 6 the middle (section 4.4.4).
pub(super) const MIX_TOP: u8 = 12;
/// The headset volume's top level (section 4.4.2).
pub(super) const VOLUME_TOP: u8 = 21;
/// The equaliser's writable slot, the one that plays (section 4.4.9).
pub(super) const EQ_SLOT: u8 = 3;
/// Ten bands of five bytes.
pub(super) const EQ_BANDS: usize = 10;

/// A request: 64 bytes, its parameters after the header and zeros after them.
pub(super) fn request(index: u8, function: u8, params: &[u8]) -> [u8; LEN] {
    let params = &params[..params.len().min(MAX_PARAMS)];
    let mut r = [0u8; LEN];
    r[0] = REPORT;
    r[1] = MARK;
    r[2] = 3 + params.len() as u8;
    r[3] = 0x00;
    r[4] = index;
    r[5] = fs(function);
    r[6..6 + params.len()].copy_from_slice(params);
    r
}

/// What one input report is (sections 4.1 and 5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Frame {
    /// An answer to one of Candela's requests: its index, function byte and data.
    Answer { index: u8, fs: u8, data: Vec<u8> },
    /// An error reply to one of Candela's requests.
    Error { index: u8, fs: u8, code: u8 },
    /// Something the base sent on its own: software id 0.
    Event { index: u8, event: u8, data: Vec<u8> },
    /// Another report, another program's traffic, or bytes outside the layout.
    Other,
}

/// Reads one input report. The data runs to the length byte's end; what comes
/// after it is ignored (section 13).
pub(super) fn frame(r: &[u8]) -> Frame {
    let [REPORT, MARK, len, 0x00, index, f, ..] = *r else {
        return Frame::Other;
    };
    let end = 3 + usize::from(len);
    if len < 3 || end > r.len().min(LEN) {
        return Frame::Other;
    }
    let data = &r[6..end];
    if index == ERROR_INDEX {
        return match *data {
            [g, code, ..] => Frame::Error {
                index: f,
                fs: g,
                code,
            },
            _ => Frame::Other,
        };
    }
    match f & 0x0F {
        0 => Frame::Event {
            index,
            event: f >> 4,
            data: data.to_vec(),
        },
        SW => Frame::Answer {
            index,
            fs: f,
            data: data.to_vec(),
        },
        // Another program's request and its answer: dropped (section 5).
        _ => Frame::Other,
    }
}

/// What the error codes of section 5 mean.
pub(super) fn error_text(code: u8) -> &'static str {
    match code {
        0x02 => "no such function",
        0x03 => "too few parameters",
        0x05 => "argument refused",
        0x0B => "value out of range",
        _ => "unknown error",
    }
}

/// The error a lookup of a feature the base lacks gets (section 4.2).
pub(super) const ABSENT: u8 = 0x05;

// ---------------------------------------------------------------------------
// Replies (section 4.4)

/// A root lookup's answer: index and version. Index 0 is the root's own, never
/// another feature's.
pub(super) fn lookup(data: &[u8]) -> Option<(u8, u8)> {
    match *data {
        [index, _, version, ..] if index != ROOT && index != ERROR_INDEX => Some((index, version)),
        _ => None,
    }
}

/// Battery read 0 and event 0: percent and the dock flags (section 4.4.1). The
/// second percentage is ignored.
pub(super) fn battery(data: &[u8]) -> Option<(u8, u8)> {
    match *data {
        [percent, _, flags, ..] if percent <= 100 => Some((percent, flags)),
        _ => None,
    }
}

/// Bit 0 of the dock flags: the headset rests in its cradle.
pub(super) fn docked(flags: u8) -> bool {
    flags & 0x01 != 0
}

/// Sidetone read 0 and event 0: `01 01 FF step` (section 4.4.3).
pub(super) fn sidetone(data: &[u8]) -> Option<u8> {
    data.get(3).copied().filter(|s| *s <= SIDETONE_TOP)
}

/// Sidetone read 2: `EE 00 count` (section 4.4.3).
pub(super) fn sidetone_steps(data: &[u8]) -> Option<u8> {
    data.get(2).copied()
}

/// The mix, read 0 and event 0 (section 4.4.4).
pub(super) fn mix(data: &[u8]) -> Option<u8> {
    data.first().copied().filter(|m| *m <= MIX_TOP)
}

/// Headset volume read 0 and event 0: scale, muted, level (section 4.4.2).
pub(super) fn volume(data: &[u8]) -> Option<u8> {
    data.get(2).copied().filter(|l| *l <= VOLUME_TOP)
}

/// One byte, at most `top`: the noise gate, the base light, the tones.
pub(super) fn byte(data: &[u8], top: u8) -> Option<u8> {
    data.first().copied().filter(|v| *v <= top)
}

/// Noise gate read 3: a count, then that many gate ids (section 4.4.8).
pub(super) fn gate_list(data: &[u8]) -> Option<Vec<u8>> {
    let (&n, ids) = data.split_first()?;
    let ids = ids.get(..usize::from(n))?;
    let mut v = ids.to_vec();
    v.sort_unstable();
    v.dedup();
    (!v.is_empty()).then_some(v)
}

/// The sleep timer, read 0 and event 0: `3C minutes` (section 4.4.5).
pub(super) fn sleep(data: &[u8]) -> Option<u8> {
    match *data {
        [SLEEP_LEAD, minutes, ..] => Some(minutes),
        _ => None,
    }
}

/// Device information read 1: major, minor, build (big-endian), as
/// major.minor.build in decimal (section 10).
pub(super) fn firmware(data: &[u8]) -> Option<String> {
    match *data {
        [major, minor, high, low, ..] => Some(format!(
            "{major}.{minor}.{}",
            u16::from_be_bytes([high, low])
        )),
        _ => None,
    }
}

/// The microphone state, stream-port mixer read 2 and event 0: bit 0 of the
/// fourth byte, set while it is open (section 4.4.12).
pub(super) fn mic_open(data: &[u8]) -> Option<bool> {
    data.get(3).map(|b| b & 0x01 != 0)
}

/// The dock feature's event 0: `00` on and away, `05` docked or off (section
/// 4.4.11). `Some(true)` for on.
pub(super) fn headset_on(data: &[u8]) -> Option<bool> {
    match data.first() {
        Some(0x00) => Some(true),
        Some(0x05) => Some(false),
        _ => None,
    }
}

/// An equaliser curve: each band's gain in steps (0.05 dB, 120 = 0 dB).
pub(super) type Gains = [u16; EQ_BANDS];

/// Ten bands of five bytes: frequency, Q, gain (big-endian). Only the gains
/// are kept: the active curve is found by its gains (section 4.4.9).
pub(super) fn gains(bands: &[u8]) -> Option<Gains> {
    let bands = bands.get(..EQ_BANDS * 5)?;
    let mut g = [0u16; EQ_BANDS];
    for (i, b) in bands.chunks_exact(5).enumerate() {
        g[i] = u16::from_be_bytes([b[3], b[4]]);
    }
    Some(g)
}

/// Equaliser read 0: two instances of ten bands each, the only layout this
/// driver reads (section 4.4.9).
pub(super) fn eq_description(data: &[u8]) -> bool {
    match data.split_first() {
        Some((&2, records)) if records.len() >= 24 => records
            .chunks_exact(12)
            .take(2)
            .all(|r| r[0] & 0x0F >= 1 && r[9] == EQ_BANDS as u8),
        _ => false,
    }
}

/// Equaliser read 1 of a slot: `00`, then the bands.
pub(super) fn eq_slot(data: &[u8]) -> Option<Gains> {
    match data.split_first() {
        Some((0x00, bands)) => gains(bands),
        _ => None,
    }
}

/// Equaliser event 0: instance, slot, `00`, then the bands.
pub(super) fn eq_event(data: &[u8]) -> Option<(u8, u8, Gains)> {
    match *data {
        [instance, slot, 0x00, ref bands @ ..] if instance <= 1 => {
            Some((instance, slot, gains(bands)?))
        }
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// The report descriptor (section 2)

/// Whether a report descriptor's fields show the vendor collection as rule 1
/// of section 2 wants it: report 0x02 as input and as output, 63 data bytes each,
/// and no feature report in that collection.
pub(super) fn collection_fits(fields: &[Field]) -> bool {
    let top = (u32::from(USAGE_PAGE) << 16) | u32::from(USAGE);
    let ours: Vec<&Field> = fields
        .iter()
        .filter(|f| {
            f.collections
                .first()
                .is_some_and(|c| c.kind == APPLICATION && c.usage == top)
        })
        .collect();
    let bytes = |kind: Kind| {
        ours.iter()
            .filter(|f| f.kind == kind && f.report == REPORT)
            .map(|f| f.end())
            .max()
            .map(|bits| bits.div_ceil(8))
    };
    bytes(Kind::Input) == Some(63)
        && bytes(Kind::Output) == Some(63)
        && !ours.iter().any(|f| f.kind == Kind::Feature)
}

// ---------------------------------------------------------------------------
// The allow-list (sections 6 and 11)

/// The features each base looks up, in the order of section 7 (step 3), and
/// nothing else. The stream-port mixer only on the A50 X, for its microphone
/// state; the settings checksum (0x0004) isn't looked up: events of an index no
/// lookup found are ignored anyway.
pub(super) const LOOKUPS: [u16; 11] = [
    INFO, BATTERY, VOLUME, SIDETONE, MIX, NOISE_GATE, EQUALISER, LIGHT, TONES, SLEEP, DOCK,
];

/// What may go out to one base station.
#[derive(Clone, Debug, Default)]
pub(super) struct Gate {
    /// Whether the stream-port mixer's lookup and its read 2 are allowed: the
    /// A50 X only (section 10).
    mixer: bool,
    /// Features found by the root's lookup: feature, index.
    found: Vec<(u16, u8)>,
    /// The noise gate ids read 3 listed: the only ones written.
    gates: Vec<u8>,
}

impl Gate {
    pub(super) fn new(mixer: bool) -> Self {
        Self {
            mixer,
            ..Self::default()
        }
    }

    /// The features this base may look up.
    pub(super) fn lookups(&self) -> impl Iterator<Item = u16> + '_ {
        LOOKUPS
            .into_iter()
            .chain(self.mixer.then_some(MIXER))
    }

    /// The feature the lookup put at `index`.
    fn feature_at(&self, index: u8) -> Option<u16> {
        self.found.iter().find(|f| f.1 == index).map(|f| f.0)
    }

    /// Learns from an answer to a request that went out: the index of a feature
    /// found by lookup, the noise gate ids listed.
    pub(super) fn observe(&mut self, request: &[u8], data: &[u8]) {
        let Some((index, function, params)) = parts(request) else {
            return;
        };
        if index == ROOT && function == 0 {
            if let ([high, low], Some((found, _))) = (params, lookup(data)) {
                let id = u16::from_be_bytes([*high, *low]);
                // One index per feature, one feature per index.
                if self.lookups().any(|f| f == id)
                    && self.feature_at(found).is_none_or(|f| f == id)
                {
                    self.found.retain(|f| f.0 != id);
                    self.found.push((id, found));
                }
            }
            return;
        }
        if self.feature_at(index) == Some(NOISE_GATE)
            && function == 3
            && let Some(ids) = gate_list(data)
        {
            self.gates = ids;
        }
    }

    /// Lets `report` out, or says why not: it must be one of the requests of
    /// section 6 this driver uses, with the parameters stated there, to the index
    /// the lookup returned for its feature. Everything else is refused
    /// (section 11).
    pub(super) fn check(&self, report: &[u8]) -> Result<(), String> {
        let refuse = |why: &str| Err(format!("refused {}: {why}", hex(report)));
        let Some((index, function, params)) = parts(report) else {
            return refuse("not a request of section 4.1");
        };
        if index == ROOT {
            return match (function, params) {
                (0, [high, low]) if self.lookups().any(|f| f.to_be_bytes() == [*high, *low]) => {
                    Ok(())
                }
                _ => refuse("not a lookup of a feature Candela uses"),
            };
        }
        let Some(id) = self.feature_at(index) else {
            return refuse("no lookup found a feature at that index");
        };
        if self.allows(id, function, params) {
            Ok(())
        } else {
            refuse("not on the allow-list")
        }
    }

    /// Section 6, as this driver uses it: the reads, and the writes of sidetone,
    /// the noise gate, the base light, the tones and the sleep timer, in range.
    /// The equaliser write, the volume and mix writes and every other function
    /// are left out (sections 1 and 11).
    fn allows(&self, id: u16, function: u8, params: &[u8]) -> bool {
        match (id, function, params) {
            (INFO, 1, [0x00]) => true,
            (BATTERY, 0, []) => true,
            (VOLUME, 0 | 3, []) => true,
            (SIDETONE, 0 | 2, []) => true,
            (SIDETONE, 1, [0x01, 0xFF, step]) => *step <= SIDETONE_TOP,
            (MIX, 0 | 2, []) => true,
            (NOISE_GATE, 1 | 3, []) => true,
            (NOISE_GATE, 2, [g]) => self.gates.contains(g),
            (LIGHT, 0, []) => true,
            (LIGHT, 1, [b]) => *b <= LIGHT_TOP,
            (TONES, 0, []) => true,
            (TONES, 1, [t]) => *t <= TONES_TOP,
            (SLEEP, 0, []) => true,
            (SLEEP, 1, [SLEEP_LEAD, m]) => SLEEP_MINUTES.contains(m),
            (EQUALISER, 0, []) => true,
            (EQUALISER, 3, [instance]) => *instance <= 1,
            (EQUALISER, 1, [instance, EQ_SLOT]) => *instance <= 1,
            (EQUALISER, 5, [instance, curve]) => *instance <= 1 && *curve <= 2,
            (MIXER, 2, []) => self.mixer,
            _ => false,
        }
    }
}

/// A request's index, function and parameters, if it is laid out as section
/// 4.1 says with Candela's software id: report 0x02, the constant, a length that
/// fits, route 0, and nothing but zeros after the parameters.
fn parts(r: &[u8]) -> Option<(u8, u8, &[u8])> {
    if r.len() != LEN {
        return None;
    }
    let [REPORT, MARK, len, 0x00, index, f, ..] = *r else {
        return None;
    };
    let end = 3 + usize::from(len);
    if !(6..=3 + 0x3C).contains(&end) || f & 0x0F != SW || index == ERROR_INDEX {
        return None;
    }
    if r[end..].iter().any(|b| *b != 0) {
        return None;
    }
    Some((index, f >> 4, &r[6..end]))
}

/// The meaningful bytes of a report in hex, for logs and messages.
pub(super) fn hex(r: &[u8]) -> String {
    let end = r.iter().rposition(|b| *b != 0).map_or(0, |i| i + 1);
    r[..end.max(r.len().min(6))]
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}
