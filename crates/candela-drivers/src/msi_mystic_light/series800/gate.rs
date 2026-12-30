//! The allow-list of the 800-series boards: every report passes [`Gate::check`]
//! before it goes out (`Port::send` is the only place that writes). It lets
//! through section 6 of the description and nothing else:
//!
//! - settings reports (0x50) of 290 bytes with store byte 00 that are either the
//!   board's own lighting as read (the hand-back) or exactly what Candela builds for
//!   this board;
//! - per-LED reports (0x51) of 727 bytes for a header the last settings report
//!   drives, with that header's LED count;
//! - the lighting-switch query, byte for byte;
//! - reads of 0x50 and 0x90 to 0x93.
//!
//! Nothing goes out before the board answered the settings read as an 800-series
//! board does. On Windows a feature report longer than the collection's longest is
//! refused: Candela's HID layer would cut it.

use super::boards::{Board, Header};
use super::reports::{
    self, Counts, FRAME, FRAME_LEN, GEN2, HEADER_MAX, PER_LED, SETTINGS, SETTINGS_LEN, STORE,
};

/// A report on its way out.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Out<'a> {
    Feature(&'a [u8]),
    /// An output report (a command).
    Command(&'a [u8]),
}

fn refused(report: &[u8], why: &str) -> String {
    let head: Vec<String> = report.iter().take(8).map(|b| format!("{b:02X}")).collect();
    format!(
        "refused to send {} ({} bytes): {why}",
        head.join(" "),
        report.len()
    )
}

#[derive(Clone, Debug)]
pub(crate) struct Gate {
    board: Board,
    /// The board answered the settings read.
    answered: bool,
    own: Option<[u8; SETTINGS_LEN]>,
    /// What the last settings report drives; all 0: no per-LED report may go out.
    live: Counts,
    /// The length the HID layer fits every feature report to (Windows), if it does.
    longest: Option<usize>,
}

impl Gate {
    pub(crate) fn new(board: Board) -> Self {
        Gate {
            board,
            answered: false,
            own: None,
            live: Counts::default(),
            longest: None,
        }
    }

    /// The HID layer puts every feature report into a buffer of `longest` bytes
    /// (Windows); `None`: it sends each at its own length.
    pub(crate) fn collection(&mut self, longest: Option<usize>) {
        self.longest = longest;
    }

    pub(crate) fn board(&self) -> &Board {
        &self.board
    }

    /// The board answered the settings read as an 800-series board.
    pub(crate) fn answered(&mut self) {
        self.answered = true;
    }

    /// The board's own lighting, which the hand-back may send.
    pub(crate) fn own(&mut self, own: Option<[u8; SETTINGS_LEN]>) {
        self.own = own.filter(|o| o[0] == SETTINGS && o[STORE] == 0x00);
    }

    /// Whether feature report `id` may be read.
    pub(crate) fn check_read(&self, id: u8) -> Result<(), String> {
        if id == SETTINGS || (GEN2..GEN2 + Header::ALL.len() as u8).contains(&id) {
            Ok(())
        } else {
            Err(format!("refused to read report {id:02X}"))
        }
    }

    /// Lets `out` through, or says why not.
    pub(crate) fn check(&mut self, out: &Out<'_>) -> Result<(), String> {
        match *out {
            Out::Feature(b) | Out::Command(b) if !self.answered => {
                Err(refused(b, "the board hasn't answered the settings read"))
            }
            Out::Command(b) if *b == reports::SWITCH_QUERY => Ok(()),
            Out::Command(b) => Err(refused(b, "only the lighting-switch query goes out")),
            Out::Feature(b) if self.longest.is_some_and(|n| b.len() > n) => Err(refused(
                b,
                "longer than the collection's longest feature report: it would go out cut",
            )),
            Out::Feature(b) => match b.first() {
                Some(&SETTINGS) => self.settings(b),
                Some(&FRAME) => self.frame(b),
                _ => Err(refused(b, "only feature reports 50 and 51 go out")),
            },
        }
    }

    fn settings(&mut self, b: &[u8]) -> Result<(), String> {
        if b.len() != SETTINGS_LEN {
            return Err(refused(b, "a settings report has 290 bytes"));
        }
        if b[STORE] != 0x00 {
            return Err(refused(b, "the store byte (289) must be 00"));
        }
        if self.own.is_some_and(|own| own[..] == *b) {
            self.live = Counts::default();
            return Ok(());
        }
        match reports::built_counts(&self.board, b) {
            Some(counts) => {
                self.live = counts;
                Ok(())
            }
            None => Err(refused(
                b,
                "neither the board's own lighting nor Candela's for this board",
            )),
        }
    }

    fn frame(&self, b: &[u8]) -> Result<(), String> {
        if b.len() != FRAME_LEN {
            return Err(refused(b, "a per-LED report has 727 bytes"));
        }
        if b[1] != PER_LED || b[4] != 0 || b[5] != 0 {
            return Err(refused(
                b,
                "a per-LED report starts 51 09, bytes 4 and 5 00",
            ));
        }
        let headers = self.board.headers;
        let Some(header) = headers.iter().find(|h| h.area() == [b[2], b[3]]) else {
            return Err(refused(b, "not a header of this board"));
        };
        let count = usize::from(b[6]);
        if count == 0 || count > HEADER_MAX || count != self.live[header.record()] {
            return Err(refused(
                b,
                "not the LED count the last settings report gave the header",
            ));
        }
        if b[7 + 3 * count..].iter().any(|&x| x != 0) {
            return Err(refused(b, "bytes after the last LED"));
        }
        Ok(())
    }
}
