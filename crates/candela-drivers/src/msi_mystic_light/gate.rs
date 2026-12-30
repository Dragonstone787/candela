//! The allow-list. Every report the driver sends passes [`Gate::check`] first, in
//! [`super::Port::send`], the only place the driver writes; whatever the gate
//! doesn't know is refused before anything goes out. What it lets through is
//! section 6 of the description and nothing else:
//!
//! - the firmware-version command, byte for byte (13 G2);
//! - settings reports (0x52) of exactly 185 bytes with store byte 00, and only one
//!   of: the board's own lighting as read at start (the hand-back, 13 G9), the
//!   switch into the per-LED mode for this board (13 G3 to G5), or a zone report
//!   in exactly the form Candela builds for this board (13 G8);
//! - frames (0x53) of exactly 725 bytes, on per-LED boards, after a switch report
//!   and before the hand-back, to a target the mode uses, with colours only in the
//!   slots that target carries (13 G6, G7);
//! - reads of the settings report (0x52), nothing else.
//!
//! On Windows, a feature report longer than the collection's longest is refused:
//! Candela's HID layer there would cut it, and a cut settings report is one of
//! another length (open question 22).
//!
//! Nothing at all goes to a board the table doesn't drive, nor before the
//! controller answered the settings read as a 185-byte board. Section 11 lists what
//! never may go out; the tests try each row.

use super::boards::{Board, Drive};
use super::layout::Argb;
use super::reports::{
    self, FRAME, FRAME_LEN, Mode, PER_LED, SETTINGS, SETTINGS_LEN, STORE, Target,
};

/// A report on its way out.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Out<'a> {
    /// A SET_REPORT of a feature report (0x52 or 0x53).
    Feature(&'a [u8]),
    /// An output report on the interrupt pipe (a command).
    Command(&'a [u8]),
}

impl Out<'_> {
    fn bytes(&self) -> &[u8] {
        match self {
            Out::Feature(b) | Out::Command(b) => b,
        }
    }
}

/// Why a report was refused, with its first bytes.
fn refused(report: &[u8], why: &str) -> String {
    let head: Vec<String> = report.iter().take(6).map(|b| format!("{b:02X}")).collect();
    format!(
        "refused to send {} ({} bytes): {why}",
        head.join(" "),
        report.len()
    )
}

/// What may go out to one board, given what went out before.
#[derive(Clone, Debug)]
pub(crate) struct Gate {
    board: &'static Board,
    /// The controller answered the settings read as a 185-byte board.
    variant_b: bool,
    /// The board's own lighting: the one settings report sent back as it was read.
    own: Option<[u8; SETTINGS_LEN]>,
    /// The mode the last switch report set; `None`: frames may not go out.
    mode: Option<Mode>,
    /// The length the HID layer fits every feature report to (Windows), if it does.
    longest: Option<usize>,
}

impl Gate {
    pub(crate) fn new(board: &'static Board) -> Self {
        Gate {
            board,
            variant_b: false,
            own: None,
            mode: None,
            longest: None,
        }
    }

    /// The HID layer puts every feature report into a buffer of `longest` bytes
    /// (the collection's longest feature report, on Windows); `None`: it sends
    /// each at its own length.
    pub(crate) fn collection(&mut self, longest: Option<usize>) {
        self.longest = longest;
    }

    /// See [`Gate::collection`].
    pub(crate) fn longest(&self) -> Option<usize> {
        self.longest
    }

    /// The controller answered the settings read with 185 bytes (186 on Windows).
    pub(crate) fn variant_b(&mut self) {
        self.variant_b = true;
    }

    /// The bytes the hand-back may send: the board's own lighting with store byte
    /// 00. `None` while it isn't known.
    pub(crate) fn own(&mut self, own: Option<[u8; SETTINGS_LEN]>) {
        self.own = own.filter(|o| o[STORE] == 0x00 && o[0] == SETTINGS);
    }

    /// The mode the last switch report set, if frames may go out.
    pub(crate) fn mode(&self) -> Option<Mode> {
        self.mode
    }

    /// A GET_REPORT: only of the settings report.
    pub(crate) fn check_read(&self, id: u8) -> Result<(), String> {
        if id != SETTINGS {
            return Err(format!(
                "refused to read report {id:02X}: only the settings (52) are read"
            ));
        }
        if self.board.drive == Drive::NotDriven {
            return Err(format!(
                "refused to read: Candela doesn't drive {}",
                self.board.name
            ));
        }
        Ok(())
    }

    /// Lets `out` through, or says why not. A report that goes through may change
    /// what comes next: a switch report allows frames, the hand-back ends them.
    pub(crate) fn check(&mut self, out: &Out<'_>) -> Result<(), String> {
        let bytes = out.bytes();
        if self.board.drive == Drive::NotDriven {
            return Err(refused(
                bytes,
                &format!("Candela doesn't drive {}", self.board.name),
            ));
        }
        if !self.variant_b {
            return Err(refused(
                bytes,
                "the controller hasn't answered as a 185-byte board",
            ));
        }
        match *out {
            Out::Command(b) => {
                if b == reports::firmware_command() {
                    Ok(())
                } else {
                    Err(refused(
                        b,
                        "the only command is the firmware-version read 01 B0",
                    ))
                }
            }
            Out::Feature(b) if self.longest.is_some_and(|n| b.len() > n) => Err(refused(
                b,
                "longer than the collection's longest feature report: it would go out cut",
            )),
            Out::Feature(b) => match b.first() {
                Some(&SETTINGS) => self.settings(b),
                Some(&FRAME) => self.frame(b),
                _ => Err(refused(b, "only feature reports 52 and 53 go out")),
            },
        }
    }

    fn settings(&mut self, b: &[u8]) -> Result<(), String> {
        if b.len() != SETTINGS_LEN {
            return Err(refused(b, "a settings report has exactly 185 bytes here"));
        }
        if b[STORE] != 0x00 {
            return Err(refused(
                b,
                "the store byte (184) must be 00: nothing is written to flash",
            ));
        }
        if self.own.as_ref().is_some_and(|own| own[..] == *b) {
            self.mode = None;
            return Ok(());
        }
        match self.board.drive {
            Drive::PerLed => {
                let found = [Mode::Sync, Mode::Separate]
                    .into_iter()
                    .filter(|m| *m == Mode::Sync || Argb::ALL.iter().any(|h| h.on(self.board)))
                    .find(|m| reports::switch_report(*m, self.board)[..] == *b);
                match found {
                    Some(m) => {
                        self.mode = Some(m);
                        Ok(())
                    }
                    None => Err(refused(
                        b,
                        "neither this board's switch report nor its own lighting",
                    )),
                }
            }
            Drive::Zones => {
                if reports::is_zone_report(self.board, b) {
                    Ok(())
                } else {
                    Err(refused(
                        b,
                        "not a zone report as Candela builds it for this board",
                    ))
                }
            }
            Drive::NotDriven => Err(refused(b, "not driven")),
        }
    }

    fn frame(&self, b: &[u8]) -> Result<(), String> {
        if self.board.drive != Drive::PerLed {
            return Err(refused(b, "frames go only to per-LED boards"));
        }
        if b.len() != FRAME_LEN {
            return Err(refused(b, "a frame has exactly 725 bytes"));
        }
        if b[1] != PER_LED || b[4] != 0x00 {
            return Err(refused(b, "a frame starts 53 25, byte 4 is 00"));
        }
        let Some(mode) = self.mode else {
            return Err(refused(
                b,
                "frames go out only after the switch report, until the hand-back",
            ));
        };
        let Some(target) = Target::from_bytes([b[2], b[3]]) else {
            return Err(refused(
                b,
                "target and header must be 06 00, 04 00, 04 01 or 05 00",
            ));
        };
        let board = self.board;
        let base = board.slots.base();
        let ok = match (mode, target) {
            // The fixed slots, then each addressable header's share, the rest dark.
            (Mode::Sync, Target::Board) => {
                let carried: Vec<std::ops::Range<usize>> = std::iter::once(0..base)
                    .chain(
                        Argb::ALL
                            .into_iter()
                            .filter(|h| h.on(board))
                            .map(|h| h.sync_slots(board)),
                    )
                    .collect();
                lit_only_in(b, &carried)
            }
            (Mode::Separate, Target::Board) => reports::dark_from(b, base),
            (Mode::Separate, Target::A1) if Argb::A1.on(board) => {
                reports::dark_from(b, Argb::A1.max())
            }
            (Mode::Separate, Target::A2) if Argb::A2.on(board) => true,
            (Mode::Separate, Target::Third) if Argb::Third.on(board) => true,
            _ => {
                return Err(refused(
                    b,
                    "this target isn't used in the board's current mode",
                ));
            }
        };
        if ok {
            Ok(())
        } else {
            Err(refused(b, "colours in slots this target doesn't carry"))
        }
    }
}

/// Whether every lit slot of a frame lies in one of `ranges`.
fn lit_only_in(frame: &[u8], ranges: &[std::ops::Range<usize>]) -> bool {
    frame[5..]
        .chunks(3)
        .enumerate()
        .all(|(slot, rgb)| rgb.iter().all(|&c| c == 0) || ranges.iter().any(|r| r.contains(&slot)))
}
