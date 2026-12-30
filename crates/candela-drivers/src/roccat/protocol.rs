//! What goes over the wire (sections 3 to 6 and 16.7 of `docs/protocols/roccat.md`):
//! the feature reports Candela reads on the control collection, the switches it
//! writes there (and, on the Magma family with the owner's option on, the one
//! stored-lighting report of section 11.1), and the colour frames on interface 3.
//! Nothing here sends; the port in `mod.rs` does, after [`super::gate`] let it
//! through.

use super::models::{Family, LengthOrder, Lighting, Model};
use candela_core::Rgb;

/// The status report (section 4), read only: 4 bytes, 3 on generation 1.
pub(super) const STATUS: u8 = 0x04;
pub(super) const STATUS_LEN: usize = 4;
pub(super) const STATUS_LEN_FIRST: usize = 3;
/// The information report: 9 bytes, read only (a write of it resets the
/// profiles, section 11).
pub(super) const INFO: u8 = 0x09;
pub(super) const INFO_LEN: usize = 9;
/// The software-control switch: 5 bytes, read and written.
pub(super) const SWITCH: u8 = 0x0E;
pub(super) const SWITCH_LEN: usize = 5;
/// Generation 1's two switches (section 16.7): whether a program runs, and live
/// colours, 3 and 8 bytes. Forbidden on generation 2.
pub(super) const PROGRAM: u8 = 0x15;
pub(super) const PROGRAM_LEN: usize = 3;
pub(super) const LIVE: u8 = 0x13;
pub(super) const LIVE_LEN: usize = 8;
/// The active profile: 4 bytes, `05 04 <profile> <count>`, only ever read (a
/// write changes the profile, section 11). Read only before the one write of
/// section 11.1.
pub(super) const PROFILE: u8 = 0x05;
pub(super) const PROFILE_LEN: usize = 4;
/// The profiles a keyboard has: 0 to 4 (section 10).
pub(super) const PROFILES: u8 = 5;
/// The stored lighting of the Magma family (section 4): 26 bytes. Written only as
/// section 11.1 allows: [`dark_custom`], and nothing else with this id.
pub(super) const STORED: u8 = 0x11;
pub(super) const STORED_LEN: usize = 26;
/// The stored effect "custom": the colours come from the PC (section 4).
const CUSTOM: u8 = 0x0B;
/// The buffer a short read is tried again with on Windows when its own length is
/// refused (section 3).
pub(super) const WIDE_LEN: usize = 9;
/// The first byte of every generation-2 colour report, and of generation 1's frame.
pub(super) const MARK: u8 = 0xA1;
/// One colour report, without the leading zero hidapi takes (interface 3 has no
/// report ids, section 3).
pub(super) const REPORT_LEN: usize = 64;

/// One report for the keyboard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Out {
    /// A feature report for the control collection, report id first.
    Feature(Vec<u8>),
    /// An output report for the colour collection: 0x00, then the 64 bytes
    /// (65 bytes, the portable form of section 3).
    Output(Vec<u8>),
    /// A generation-1 frame, all its reports as above: only the first has a header,
    /// so one of the others alone doesn't say what its bytes are.
    Whole(Vec<Vec<u8>>),
}

/// The software-control switch: on, the keyboard shows the frames; off, the
/// lighting stored in its active profile (golden packets 1 and 2).
pub(super) fn switch(on: bool) -> Out {
    Out::Feature(vec![SWITCH, 0x05, u8::from(on), 0x00, 0x00])
}

/// Generation 1: a program runs, or is gone. Byte 1 is for the mute key's light;
/// Candela always sends 00.
pub(super) fn program(runs: bool) -> Out {
    Out::Feature(vec![PROGRAM, 0x00, u8::from(runs)])
}

/// Generation 1: the keyboard shows the frames, or its own lighting.
pub(super) fn live(on: bool) -> Out {
    Out::Feature(vec![LIVE, 0x08, u8::from(on), 0, 0, 0, 0, 0])
}

/// The state byte of a status reply (section 5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Status {
    /// 0x01: the last request is done.
    Ready,
    /// 0x03: busy; read again after a while.
    Busy,
    /// Anything else: 0x02 (meanings differ, acceptable after the switch) or 0x06
    /// (possibly a checksum error, after a write of stored data).
    Other(u8),
}

/// The status in a reply to a read of 0x04, `04 <state> 00 00` (golden packet 4);
/// `None` for a reply that isn't one.
pub(super) fn status(reply: &[u8]) -> Option<Status> {
    match reply {
        [STATUS, 0x01, ..] => Some(Status::Ready),
        [STATUS, 0x03, ..] => Some(Status::Busy),
        [STATUS, state, ..] => Some(Status::Other(*state)),
        _ => None,
    }
}

/// The switch in a reply to a read of 0x0E, `0E 05 <0 or 1> 00 00` (golden packet
/// 5): `Some(true)` when software control is on.
pub(super) fn switch_state(reply: &[u8]) -> Option<bool> {
    match reply {
        [SWITCH, 0x05, 0x00, ..] => Some(false),
        [SWITCH, 0x05, 0x01, ..] => Some(true),
        _ => None,
    }
}

/// The profile byte in a reply to a read of 0x05, `05 04 <profile> <count>`
/// (section 6), whatever its value: the caller checks it is 0 to 4. `None` for a
/// reply that isn't one.
pub(super) fn active_profile(reply: &[u8]) -> Option<u8> {
    match reply {
        [PROFILE, 0x04, profile, ..] => Some(*profile),
        _ => None,
    }
}

/// The checksum of the long feature reports (section 5): the sum of `bytes`,
/// report id included, modulo 65536; it goes after them low byte first.
pub(super) fn checksum(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0u16, |sum, &b| sum.wrapping_add(u16::from(b)))
}

/// The one stored-lighting report Candela may write (section 11.1), for the Magma
/// family only: `11 1A <profile> 0B 01 45 00 00 00`, fifteen colour bytes of 0x00
/// (five red, five green, five blue), then the checksum, low byte first. Effect
/// custom (0x0B), speed 1, brightness 0x45 (the highest: Candela scales its own
/// colours), bytes 6 to 8 zero as in the vendor app's reports with own colours.
/// `profile` must be 0 to 4; the gate refuses anything else.
pub(super) fn dark_custom(profile: u8) -> Out {
    let mut bytes = vec![0u8; STORED_LEN];
    bytes[..6].copy_from_slice(&[STORED, STORED_LEN as u8, profile, CUSTOM, 0x01, 0x45]);
    let sum = checksum(&bytes[..STORED_LEN - 2]);
    bytes[STORED_LEN - 2..].copy_from_slice(&sum.to_le_bytes());
    Out::Feature(bytes)
}

/// What the information report tells (section 4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Info {
    /// Byte 2: 106 means 1.06.
    pub firmware: u8,
    /// The whole reply, for the layout bytes.
    pub raw: Vec<u8>,
}

impl Info {
    /// The version as the vendor writes it: 106 is "1.06".
    pub fn version(&self) -> String {
        format!("{}.{:02}", self.firmware / 100, self.firmware % 100)
    }

    /// Byte `i` of the reply, if it is that long.
    pub fn byte(&self, i: usize) -> Option<u8> {
        self.raw.get(i).copied()
    }
}

/// The information in a reply to a read of 0x09, `09 09 <firmware> …` (golden
/// packet 3); `None` for a reply that isn't one.
pub(super) fn info(reply: &[u8]) -> Option<Info> {
    match reply {
        [INFO, 0x09, firmware, ..] => Some(Info {
            firmware: *firmware,
            raw: reply.to_vec(),
        }),
        _ => None,
    }
}

/// Firmware 1.16, from which some models want a two-byte length high byte first
/// (section 4).
pub(super) const HIGH_FIRST_FROM: u8 = 116;

/// Whether `model` wants its frame length high byte first with this firmware
/// (generation 1 always does); `None` when that depends on a firmware version that
/// wasn't read. Models with a one-byte length (the Magma family) don't care:
/// `Some(false)`.
///
/// Section 4 gives the rule as "low byte first up to 1.15, high byte first from
/// 1.16 on", which is a comparison of the whole version. OpenRGB compares the
/// minor number alone and would take a 2.05 for old; no such firmware is known
/// (section 14).
pub(super) fn high_first(model: &Model, firmware: Option<u8>) -> Option<bool> {
    if !model.needs_firmware() {
        return Some(model.order == LengthOrder::HighFirst);
    }
    firmware.map(|f| f >= HIGH_FIRST_FROM)
}

/// The key arrangement the information reply hints at for a per-key board, if
/// it hints at one the board has (section 4: "take the key table from the
/// product and treat the layout as a hint").
///
/// The byte is the model's [`Model::layout_byte`]: none on the Pyro, whose reply
/// puts the layout bytes in places one project couldn't explain (section 2), so
/// Candela doesn't guess; byte 6 on the other boards, which the two projects of
/// section 4 read as the physical layout (0 ANSI, 1 ISO) or as the language (0 US,
/// 1 German, 2 UK, 3 French, 6 Japanese). They agree on 0 and 1; 2 and 3 are ISO
/// languages and 6 is the Japanese board. The Magma family's zones don't depend on
/// a layout, so its byte 5 is only logged.
pub(super) fn layout_hint(model: &Model, info: &Info) -> Option<Family> {
    let Lighting::Keys(board) = model.lighting else {
        return None;
    };
    let family = match info.byte(model.layout_byte?)? {
        0 => Family::Ansi,
        1..=3 => Family::Iso,
        6 => Family::Jis,
        _ => return None,
    };
    board.families().contains(&family).then_some(family)
}

/// What the Magma family's information reply says about its keys, for the log
/// (section 4: byte 5 the physical layout, byte 6 the language).
pub(super) fn magma_layout(info: &Info) -> String {
    let physical = match info.byte(5) {
        Some(0) => "ANSI".to_string(),
        Some(1) => "ISO".to_string(),
        Some(b) => format!("layout code {b}"),
        None => "no layout byte".to_string(),
    };
    let language = match info.byte(6) {
        Some(0) => "US".to_string(),
        Some(1) => "German".to_string(),
        Some(2) => "UK".to_string(),
        Some(3) => "French".to_string(),
        Some(b) => format!("language code {b}"),
        None => "no language byte".to_string(),
    };
    format!("{physical}, {language}")
}

/// The output reports of one frame (section 4), each 65 bytes with the leading
/// zero: every report starts `A1 <number>`, the first carries the frame length
/// (one byte, or two in the order `high_first` says), later ones zeros, then the
/// colour data runs on from report to report ([`places`]). On generation 1 only the
/// first report has a header, and the seven are one [`Out::Whole`]. `colours` gives
/// each LED number its colour; LED numbers it doesn't name stay off.
pub(super) fn frame(model: &Model, high_first: bool, colours: &[(u16, Rgb)]) -> Vec<Out> {
    let mut reports = vec![vec![0u8; 1 + REPORT_LEN]; model.reports()];
    for (i, report) in reports.iter_mut().enumerate() {
        if i == 0 || !model.first_generation() {
            report[1] = MARK;
            report[2] = (i + 1) as u8;
        }
    }
    if model.long() {
        let [low, high] = model.frame_len.to_le_bytes();
        let (a, b) = if high_first { (high, low) } else { (low, high) };
        reports[0][3] = a;
        reports[0][4] = b;
    } else {
        reports[0][3] = model.frame_len as u8;
    }
    for &(led, colour) in colours {
        for ((report, at), value) in places(model, led).into_iter().zip([colour.r, colour.g, colour.b]) {
            if let Some(report) = reports.get_mut(report) {
                report[1 + at] = value;
            }
        }
    }
    if model.first_generation() {
        return vec![Out::Whole(reports)];
    }
    reports.into_iter().map(Out::Output).collect()
}

/// Where LED `led`'s red, green and blue go: (report index, offset in its 64
/// bytes). For LED n in groups of G, red sits at data byte 3·G·(n div G) + n mod
/// G, green G later, blue 2·G later; data byte d goes into report d div D at
/// offset H + d mod D, with header H and D = 64 − H data bytes per report (section
/// 4). On generation 1 the one header is only at the frame's start, so data byte d is
/// the frame's byte H + d. Colour planes are one group as large as the frame. The gate
/// takes what a frame may light from here too.
pub(super) fn places(model: &Model, led: u16) -> [(usize, usize); 3] {
    let header = model.header();
    let per_report = model.data_per_report();
    let g = model.packing.group();
    let n = usize::from(led);
    let (k, j) = (n / g, n % g);
    [0, 1, 2].map(|plane| {
        let d = 3 * g * k + plane * g + j;
        if model.first_generation() {
            return ((header + d) / REPORT_LEN, (header + d) % REPORT_LEN);
        }
        (d / per_report, header + d % per_report)
    })
}
