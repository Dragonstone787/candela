//! The allow-list. Every report this driver sends passes [`Gate::check`] right
//! before it goes out (`Port::send`, the only place that writes), and nothing else
//! reaches the keyboard. Candela's own; what it lets through is msi-perkeyrgb's
//! steady colours and nothing else:
//!
//! - a colours report (feature report 0x0E, 524 bytes) of one of the model's
//!   regions, with exactly one entry for each of the model's keys in that region,
//!   in the order msi-perkeyrgb sends them, each holding a steady colour
//!   (mode 01) and nothing else; the other entries empty, the closing bytes as
//!   the source has them;
//! - the refresh (output report 0x09, 64 bytes, zeros after the id);
//!
//! and those only between `start` and `stop`. In a colours report only the
//! colours are free: every other byte is fixed by the model.
//!
//! Refused because none of it is in the list: msi-perkeyrgb's presets (replayed
//! SteelSeries Engine traffic: effect definitions 0x0B, report 0x0D, which the
//! source's effects write-up suspects is a save, and report 0x1C), entries with
//! an effect or reactive mode (0, 2, 8) or with an effect id, a reactive colour or
//! duration, the entry with key code 0 that the source's `--disable` sends, keys
//! the model doesn't have, a region in part, any other report id or length, and
//! every read (the driver reads nothing).

use super::messages::{
    CLOSING_AT, CODE_AT, COLOURS, COLOURS_LEN, ENTRIES, ENTRIES_AT, ENTRY_LEN, MODE_AT,
    REFRESH_LEN, STEADY, TAIL, refresh,
};
use std::fmt::Write as _;

/// A report on its way out, as it goes on the wire.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Out<'a> {
    /// A SET_REPORT of a feature report: only the colours report.
    Feature(&'a [u8]),
    /// An output report: only the refresh.
    Output(&'a [u8]),
}

/// Why a report was refused, with its first bytes.
fn refused(report: &[u8], why: &str) -> String {
    let mut hex = String::new();
    for b in report.iter().take(8) {
        let _ = write!(hex, "{b:02X} ");
    }
    format!(
        "not on the allow-list ({why}): {}… ({} bytes)",
        hex.trim_end(),
        report.len()
    )
}

/// The allow-list of one keyboard, for the model it is set to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Gate {
    /// Each region's id and its keys' codes in entry order, for the model
    /// (`Layout::shapes`).
    shapes: Vec<(u8, Vec<u8>)>,
    /// Candela drives the keyboard: between `start` and `stop`.
    open: bool,
}

impl Gate {
    /// A closed gate for a model with these regions: nothing passes until
    /// [`Gate::open`].
    pub(crate) fn new(shapes: Vec<(u8, Vec<u8>)>) -> Self {
        Self {
            shapes,
            open: false,
        }
    }

    /// Another model: from now on only its reports pass.
    pub(crate) fn set_shapes(&mut self, shapes: Vec<(u8, Vec<u8>)>) {
        self.shapes = shapes;
    }

    /// `start`: reports may pass.
    pub(crate) fn open(&mut self) {
        self.open = true;
    }

    /// `stop`: nothing passes any more.
    pub(crate) fn close(&mut self) {
        self.open = false;
    }

    /// Lets `out` through, or says why not.
    pub(crate) fn check(&self, out: &Out<'_>) -> Result<(), String> {
        let (Out::Feature(report) | Out::Output(report)) = *out;
        if !self.open {
            return Err(refused(
                report,
                "Candela doesn't drive the keyboard now (before start or after stop)",
            ));
        }
        match *out {
            Out::Output(report) => {
                if report.len() == REFRESH_LEN && *report == refresh()[..] {
                    Ok(())
                } else {
                    Err(refused(
                        report,
                        "the only output report is the refresh, 09 and 63 zeros",
                    ))
                }
            }
            Out::Feature(report) => self.colours(report),
        }
    }

    fn colours(&self, report: &[u8]) -> Result<(), String> {
        if report.len() != COLOURS_LEN {
            return Err(refused(
                report,
                "a feature report is a colours report of 524 bytes",
            ));
        }
        if report[0] != COLOURS || report[1] != 0x00 || report[3] != 0x00 {
            return Err(refused(report, "a colours report starts 0E 00 <region> 00"));
        }
        let Some((_, codes)) = self.shapes.iter().find(|(id, _)| *id == report[2]) else {
            return Err(refused(report, "not a region of this model's keyboard"));
        };
        for i in 0..ENTRIES {
            let at = ENTRIES_AT + i * ENTRY_LEN;
            let entry = &report[at..at + ENTRY_LEN];
            let ok = match codes.get(i) {
                // A steady colour for the key, nothing else.
                Some(&code) => {
                    entry[3..MODE_AT].iter().all(|&b| b == 0)
                        && entry[MODE_AT] == STEADY
                        && entry[MODE_AT + 1] == 0x00
                        && entry[CODE_AT] == code
                }
                None => entry.iter().all(|&b| b == 0),
            };
            if !ok {
                return Err(refused(
                    report,
                    &format!(
                        "entry {i} isn't the steady colour of this model's key there, or empty after its keys"
                    ),
                ));
            }
        }
        let closing = &report[CLOSING_AT..];
        let (zeros, tail) = closing.split_at(closing.len() - TAIL.len());
        if !zeros.iter().all(|&b| b == 0) || tail != TAIL {
            return Err(refused(
                report,
                "the closing bytes are 14 zeros, then 08 39",
            ));
        }
        Ok(())
    }
}
