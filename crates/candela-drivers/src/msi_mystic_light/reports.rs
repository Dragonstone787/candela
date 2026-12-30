//! The reports Candela sends and reads (sections 4, 6 and 13 of the description):
//! their layouts and the builders of every report that goes out.
//!
//! Every buffer is a hidapi buffer: byte 0 is the report id.

use super::boards::{Board, Header};
use candela_core::Rgb;

/// Feature report: the settings (read, and written with store byte 00).
pub(crate) const SETTINGS: u8 = 0x52;
/// Feature report: a per-LED frame (variant B, never read).
pub(crate) const FRAME: u8 = 0x53;
/// Output report: a command; its answer comes back as input report 0x01.
pub(crate) const COMMAND: u8 = 0x01;

/// A variant B settings report, the id included.
pub(crate) const SETTINGS_LEN: usize = 185;
/// A per-LED frame, the id included.
pub(crate) const FRAME_LEN: usize = 725;
/// A command, the id included.
pub(crate) const COMMAND_LEN: usize = 64;
/// The buffer the settings are read into. The description asks for 186 bytes or
/// more; a much larger one returns a longer report at its own length (the longest
/// the description names is 761 bytes), so that on Windows, where 186 also means a
/// 185-byte board, a longer report can't be cut to 186 and taken for one (open
/// question 16).
pub(crate) const READ_LEN: usize = 1024;

/// The store byte of a settings report: 00 shows the settings, anything else also
/// writes them into the controller's flash. Always 00 in what Candela sends.
pub(crate) const STORE: usize = 184;

// Records of the settings report (4.1): zone records of 10 bytes, ARGB records of 11.
pub(crate) const JRGB1: usize = 1;
pub(crate) const JPIPE1: usize = 11;
pub(crate) const JPIPE2: usize = 21;
pub(crate) const A1: usize = 31;
pub(crate) const A2: usize = 42;
pub(crate) const THIRD: usize = 53;
pub(crate) const RECORD7: usize = 64;
pub(crate) const MASTER: usize = 74;
/// Onboard record `n` (0 to 8) is at `ONBOARD + 10 * n`.
pub(crate) const ONBOARD: usize = 84;
pub(crate) const ONBOARD_RECORDS: usize = 9;
pub(crate) const JRGB2: usize = 174;
/// JRGB2's record on boards with mixed records (4.2).
pub(crate) const JRGB2_MIXED: usize = 134;

// Fields of a record (4.2).
const EFFECT: usize = 0;
const FLAGS: usize = 8;
/// The LED count of an ARGB record.
const COUNT: usize = 10;

/// Effect codes Candela writes: a static colour, and the per-LED mode.
pub(crate) const STATIC: u8 = 0x01;
pub(crate) const PER_LED: u8 = 0x25;

/// LED slots in a frame, after a 5-byte head.
pub(crate) const SLOTS: usize = 240;
const FRAME_HEAD: usize = 5;

/// The only command Candela sends: read the application firmware version.
const READ_FIRMWARE: u8 = 0xB0;
const FILLER: u8 = 0xCC;

/// The message variants, by the length of the settings report (section 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Variant {
    /// 185 bytes: driven, when the board table says so.
    B,
    /// 162 bytes: never written.
    C,
    /// 112 bytes: never written.
    D,
}

/// What a settings read's answer says (7.1 step 3, 13 G1). `windows`: the read
/// went through Windows, whose feature read may return one byte more than the
/// report has; elsewhere 186 bytes isn't a 185-byte board (7.1; open question 16).
/// `None`: not this protocol; nothing more may be sent.
pub(crate) fn variant(answer: &[u8], windows: bool) -> Option<Variant> {
    if answer.first() != Some(&SETTINGS) {
        return None;
    }
    match answer.len() {
        SETTINGS_LEN => Some(Variant::B),
        186 if windows => Some(Variant::B),
        162 | 163 => Some(Variant::C),
        112 | 113 => Some(Variant::D),
        _ => None,
    }
}

/// Whether the onboard master record of a settings report is in the per-LED mode:
/// then it isn't the board's own lighting (open question 4).
pub(crate) fn in_per_led_mode(settings: &[u8]) -> bool {
    settings.get(MASTER + EFFECT) == Some(&PER_LED)
}

/// The 185 bytes to send back at stop from a variant B answer (13 G9): the report
/// as read, its store byte forced to 00 whatever the board returned.
pub(crate) fn hand_back(answer: &[u8]) -> Option<[u8; SETTINGS_LEN]> {
    let mut own: [u8; SETTINGS_LEN] = answer.get(..SETTINGS_LEN)?.try_into().ok()?;
    own[STORE] = 0x00;
    Some(own)
}

/// How the ARGB headers take their frames (7.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    /// One frame report carries every LED (at most 40 / 40 / 120 on the headers).
    Sync,
    /// Each ARGB header the board has gets a frame report of its own.
    Separate,
}

fn put(report: &mut [u8], at: usize, bytes: &[u8]) {
    report[at..at + bytes.len()].copy_from_slice(bytes);
}

/// The switch into the per-LED mode (7.2): 13 G3 in sync mode, the same for every
/// board. In separate mode the records of the ARGB headers the board has take the
/// per-LED effect and the highest counts (13 G4, G5), and the onboard master lets
/// them run on their own. Nothing in it comes from the board or the user: the
/// user's LED counts are never written.
pub(crate) fn switch_report(mode: Mode, board: &Board) -> [u8; SETTINGS_LEN] {
    let mut r = [0u8; SETTINGS_LEN];
    r[0] = SETTINGS;
    put(&mut r, JRGB1, &[0x01, 0, 0, 0, 0x08, 0, 0, 0, 0x80, 0]);
    put(&mut r, JPIPE1, &[0x01, 0, 0, 0, 0x2A, 0, 0, 0, 0x80, 0]);
    put(&mut r, JPIPE2, &[0x01, 0, 0, 0, 0x2A, 0, 0, 0, 0x80, 0]);
    put(&mut r, A1, &[0x01, 0, 0, 0, 0x29, 0, 0, 0, 0x80, 0, 0x28]);
    put(&mut r, A2, &[0x01, 0, 0, 0, 0x29, 0, 0, 0, 0x80, 0, 0x28]);
    put(
        &mut r,
        THIRD,
        &[0x01, 0, 0, 0, 0x29, 0, 0, 0, 0x82, 0, 0x78],
    );
    put(&mut r, RECORD7, &[0x01, 0, 0, 0, 0x28, 0, 0, 0, 0x80, 0]);
    put(&mut r, MASTER, &[PER_LED, 0, 0, 0, 0xA9, 0, 0, 0, 0xBF, 0]);
    for n in 0..ONBOARD_RECORDS {
        put(
            &mut r,
            ONBOARD + 10 * n,
            &[0x01, 0, 0, 0, 0x28, 0, 0, 0, 0x80, 0],
        );
    }
    put(&mut r, JRGB2, &[0x01, 0, 0, 0, 0x2A, 0, 0, 0, 0x80, 0]);
    r[STORE] = 0x00;
    if mode == Mode::Separate {
        let mut separate = |at: usize, count: u8| {
            r[at + EFFECT] = PER_LED;
            r[at + COUNT] = count;
        };
        if board.has(Header::A1) {
            separate(A1, 200);
        }
        if board.has(Header::A2) {
            separate(A2, 240);
        }
        if board.third().is_some() {
            separate(THIRD, 240);
        }
        r[MASTER + FLAGS] = 0xB1;
    }
    r
}

/// A static zone record with one colour in both colour fields (13 G8).
fn lit(c: Rgb) -> [u8; 10] {
    [STATIC, c.r, c.g, c.b, 0x28, c.r, c.g, c.b, 0x80, 0x00]
}

/// Record 7 carrying the sixth onboard LED on a board with mixed records: only
/// the effect and the two colour fields, +4, +8 and +9 at 00, the one form an open
/// driver sends there (7.3, open question 19). Black, it is the dark record 7 of
/// every other board.
fn record7(c: Rgb) -> [u8; 10] {
    [STATIC, c.r, c.g, c.b, 0x00, c.r, c.g, c.b, 0x00, 0x00]
}

/// The records a zone report may give a colour, for `board`.
pub(crate) fn colour_records(board: &Board) -> impl Iterator<Item = usize> {
    let mixed = board.mixed_records().then_some(RECORD7);
    [JRGB1, JPIPE1, JPIPE2, A1, A2]
        .into_iter()
        .chain((0..ONBOARD_RECORDS).map(|n| ONBOARD + 10 * n))
        .chain([JRGB2])
        .chain(mixed)
}

/// A colour record of `board` in its form: record 7's own, or the others'.
fn coloured(board: &Board, at: usize, c: Rgb) -> [u8; 10] {
    if at == RECORD7 && board.mixed_records() {
        record7(c)
    } else {
        lit(c)
    }
}

/// A zone-mode settings report (7.3, 13 G8). `colours` gives a record (one of
/// [`colour_records`]) and its colour; every other colour record is black.
/// Byte +9 of every record is 00 as in G8 (4.2 says to keep the board's; open
/// question 12), the store byte is 00.
pub(crate) fn zone_report(board: &Board, colours: &[(usize, Rgb)]) -> [u8; SETTINGS_LEN] {
    let mut r = [0u8; SETTINGS_LEN];
    r[0] = SETTINGS;
    for at in colour_records(board) {
        put(&mut r, at, &coloured(board, at, Rgb::BLACK));
    }
    r[A1 + COUNT] = 0x64;
    r[A2 + COUNT] = 0x64;
    // The third header and record 7 stay dark. On boards with mixed records,
    // record 7 carries the sixth onboard LED instead, in its own form:
    // `colour_records` has it.
    put(
        &mut r,
        THIRD,
        &[STATIC, 0, 0, 0, 0x28, 0, 0, 0, 0x00, 0x00, 0x00],
    );
    if !board.mixed_records() {
        put(&mut r, RECORD7, &record7(Rgb::BLACK));
    }
    // The onboard master stays black and pulls nothing along.
    put(&mut r, MASTER, &lit(Rgb::BLACK));
    for &(at, c) in colours {
        debug_assert!(colour_records(board).any(|x| x == at), "record {at}");
        put(&mut r, at, &coloured(board, at, c));
    }
    r[STORE] = 0x00;
    r
}

/// Whether `report` is a zone report as [`zone_report`] builds it for `board`,
/// with any colours.
pub(crate) fn is_zone_report(board: &Board, report: &[u8]) -> bool {
    if report.len() != SETTINGS_LEN {
        return false;
    }
    let colours: Vec<(usize, Rgb)> = colour_records(board)
        .map(|at| (at, Rgb::new(report[at + 1], report[at + 2], report[at + 3])))
        .collect();
    zone_report(board, &colours)[..] == *report
}

/// Where a frame goes (4.4): bytes 2 and 3 of the report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    /// Onboard, JPIPE and JRGB slots, and in sync mode the ARGB headers.
    Board,
    A1,
    A2,
    Third,
}

impl Target {
    pub(crate) fn bytes(self) -> [u8; 2] {
        match self {
            Target::Board => [0x06, 0x00],
            Target::A1 => [0x04, 0x00],
            Target::A2 => [0x04, 0x01],
            Target::Third => [0x05, 0x00],
        }
    }

    pub(crate) fn from_bytes(bytes: [u8; 2]) -> Option<Self> {
        [Target::Board, Target::A1, Target::A2, Target::Third]
            .into_iter()
            .find(|t| t.bytes() == bytes)
    }
}

/// A per-LED frame (4.4, 13 G6 and G7): slot 0 first, three bytes each.
pub(crate) fn frame(target: Target, slots: &[Rgb; SLOTS]) -> [u8; FRAME_LEN] {
    let mut r = [0u8; FRAME_LEN];
    let [t, h] = target.bytes();
    put(&mut r, 0, &[FRAME, PER_LED, t, h, 0x00]);
    for (i, c) in slots.iter().enumerate() {
        put(&mut r, FRAME_HEAD + 3 * i, &[c.r, c.g, c.b]);
    }
    r
}

/// Whether every slot of a frame from `from` on is black.
pub(crate) fn dark_from(frame: &[u8], from: usize) -> bool {
    frame
        .get(FRAME_HEAD + 3 * from.min(SLOTS)..)
        .is_some_and(|rest| rest.iter().all(|&b| b == 0))
}

/// The firmware-version command (13 G2).
pub(crate) fn firmware_command() -> [u8; COMMAND_LEN] {
    let mut c = [FILLER; COMMAND_LEN];
    c[0] = COMMAND;
    c[1] = READ_FIRMWARE;
    c
}

/// The version byte of an answer to [`firmware_command`]: input report 0x01, byte
/// 2 (byte 1 is undocumented and not looked at).
pub(crate) fn firmware_version(answer: &[u8]) -> Option<u8> {
    (answer.len() >= 3 && answer[0] == COMMAND).then(|| answer[2])
}

/// A version byte as people read it: high nibble major, low nibble minor.
pub(crate) fn version_text(raw: u8) -> String {
    format!("{}.{}", raw >> 4, raw & 0x0F)
}
