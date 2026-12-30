//! The reports of the 800-series boards (sections 4 and 13 of the description).
//! Byte 0 of every buffer is the report id.

use super::boards::{Board, Header};
use candela_core::Rgb;

/// Feature report: the settings (read, and written with store byte 00).
pub(crate) const SETTINGS: u8 = 0x50;
pub(crate) const SETTINGS_LEN: usize = 290;
/// Feature report: the colours of one addressable header.
pub(crate) const FRAME: u8 = 0x51;
pub(crate) const FRAME_LEN: usize = 727;
/// Feature reports 0x90 to 0x93: the Gen2 settings of a header. Only read: a write
/// can store (section 11).
pub(crate) const GEN2: u8 = 0x90;
pub(crate) const GEN2_LEN: usize = 302;
/// The longest feature report of the collection, which is the buffer length
/// Windows wants for every one of them (section 3).
pub(crate) const LONGEST: usize = 761;

/// The store byte of the settings report: anything but 00 writes the controller's
/// flash. Always 00 in what Candela sends.
pub(crate) const STORE: usize = 289;
pub(crate) const RECORDS: usize = 18;
const RECORD_LEN: usize = 16;

// Fields of a record (4.2).
const EFFECT: usize = 0;
const COLOUR: usize = 1;
const FLAGS: usize = 14;
const LENGTH: usize = 15;

// Effects (4.3): the only ones Candela writes.
const OFF: u8 = 0x00;
const STEADY: u8 = 0x02;
pub(crate) const PER_LED: u8 = 0x09;

/// Brightness 5 of 5.
const FULL: u8 = 0x14;
/// The same, showing the record's own colour.
const FULL_OWN_COLOUR: u8 = 0x34;
/// The length byte where it doesn't matter.
const ANY_LENGTH: u8 = 0x1E;

/// The most LEDs a header takes: with a higher count the controller drops the
/// whole report (4.4).
pub(crate) const HEADER_MAX: usize = 240;

/// A command on the output report, and its answer.
pub(crate) const COMMAND_LEN: usize = 64;

/// The one output report Candela sends: "is the board's lighting switched on?"
/// (13 G8). The same report id carries the bootloader and reset commands, so it is a
/// constant and nothing else is ever built for that id.
pub(crate) const SWITCH_QUERY: [u8; COMMAND_LEN] = {
    let mut c = [0u8; COMMAND_LEN];
    c[0] = 0x01;
    c[1] = 0xBA;
    c
};

/// Whether the board's lighting is switched on, from an input report; `None`: not
/// an answer to [`SWITCH_QUERY`].
pub(crate) fn switch_answer(report: &[u8]) -> Option<bool> {
    match report {
        [0x01, 0x5A, _, _, _, _, on @ (0 | 1), ..] => Some(*on == 1),
        _ => None,
    }
}

/// Where record `r` starts.
pub(crate) const fn at(r: usize) -> usize {
    1 + RECORD_LEN * r
}

/// The LED count of each header, by [`Header::record`]; 0: not driven.
pub(crate) type Counts = [usize; Header::ALL.len()];

/// The settings report of 7.2 (13 G2): the driven headers per LED, the board's
/// one-colour areas steady in `colours` (in the order of [`Board::spots`]),
/// everything else off and on its own, store byte 00.
pub(crate) fn settings(board: &Board, counts: &Counts, colours: &[Rgb]) -> [u8; SETTINGS_LEN] {
    let mut out = [0u8; SETTINGS_LEN];
    out[0] = SETTINGS;
    for r in 0..RECORDS {
        out[at(r) + EFFECT] = OFF;
        out[at(r) + FLAGS] = FULL;
        out[at(r) + LENGTH] = ANY_LENGTH;
    }
    for h in board.headers {
        let count = counts[h.record()].min(HEADER_MAX);
        if count > 0 {
            out[at(h.record()) + EFFECT] = PER_LED;
            out[at(h.record()) + LENGTH] = count as u8;
        }
    }
    for (s, c) in board.spots.iter().zip(colours) {
        let from = at(s.record);
        out[from + EFFECT] = STEADY;
        out[from + COLOUR..from + COLOUR + 3].copy_from_slice(&[c.r, c.g, c.b]);
        out[from + FLAGS] = FULL_OWN_COLOUR;
    }
    out[STORE] = 0x00;
    out
}

/// The LED counts of a report that is exactly what [`settings`] builds for `board`,
/// whatever its counts and colours; `None` for any other.
pub(crate) fn built_counts(board: &Board, report: &[u8]) -> Option<Counts> {
    if report.len() != SETTINGS_LEN {
        return None;
    }
    let mut counts = Counts::default();
    for h in board.headers {
        let from = at(h.record());
        if report[from + EFFECT] == PER_LED {
            counts[h.record()] = usize::from(report[from + LENGTH]);
        }
    }
    let colours: Vec<Rgb> = board
        .spots
        .iter()
        .map(|s| {
            let c = at(s.record) + COLOUR;
            Rgb::new(report[c], report[c + 1], report[c + 2])
        })
        .collect();
    (settings(board, &counts, &colours)[..] == *report).then_some(counts)
}

/// Whether the settings read from a board are Candela's own, left by a run that
/// ended without handing back. The controller reads the length byte of records 4 to
/// 17 back as 00 (4.2).
pub(crate) fn left_by_candela(board: &Board, read: &[u8; SETTINGS_LEN]) -> bool {
    let mut read = *read;
    for r in Header::ALL.len()..RECORDS {
        read[at(r) + LENGTH] = ANY_LENGTH;
    }
    built_counts(board, &read).is_some()
}

/// Whether a program streams, or streamed, to the board (7.1 step 7): then the
/// settings read aren't its own lighting. Any record in the per-LED effect counts.
pub(crate) fn streamed(read: &[u8; SETTINGS_LEN]) -> bool {
    (0..RECORDS).any(|r| read[at(r) + EFFECT] == PER_LED)
}

/// The settings in an answer to the read (7.1 step 5): it must be report 0x50 with
/// at least 290 bytes; Windows may count more. The store byte is forced to 00.
pub(crate) fn read_settings(answer: &[u8]) -> Option<[u8; SETTINGS_LEN]> {
    if answer.first() != Some(&SETTINGS) {
        return None;
    }
    let mut out: [u8; SETTINGS_LEN] = answer.get(..SETTINGS_LEN)?.try_into().ok()?;
    out[STORE] = 0x00;
    Some(out)
}

/// The colours of one header (4.4, 13 G3 and G4): 1 to 240 of them, LED 0 next to
/// the connector.
pub(crate) fn frame(header: Header, leds: &[Rgb]) -> [u8; FRAME_LEN] {
    let leds = &leds[..leds.len().min(HEADER_MAX)];
    let [group, index] = header.area();
    let mut out = [0u8; FRAME_LEN];
    out[..7].copy_from_slice(&[FRAME, PER_LED, group, index, 0, 0, leds.len() as u8]);
    for (slot, c) in out[7..].chunks_exact_mut(3).zip(leds) {
        slot.copy_from_slice(&[c.r, c.g, c.b]);
    }
    out
}

/// The headers of `reads` (each with its Gen2 settings) that hold a Gen2 device
/// (4.6): a slot with a strip id other than FF FF FF FF. Boards that give the same
/// bytes for every header say nothing (7.1 step 9).
pub(crate) fn gen2_headers(reads: &[(Header, Vec<u8>)]) -> Vec<Header> {
    let slots = |b: &[u8]| b.get(1..GEN2_LEN - 1).map(<[u8]>::to_vec);
    if reads.len() < 2 || reads.iter().all(|(_, b)| slots(b) == slots(&reads[0].1)) {
        return Vec::new();
    }
    reads
        .iter()
        .filter(|(h, b)| {
            b.first() == Some(&(GEN2 + h.record() as u8))
                && slots(b).is_some_and(|b| b.chunks_exact(20).any(|slot| slot[..4] != [0xFF; 4]))
        })
        .map(|(h, _)| *h)
        .collect()
}
