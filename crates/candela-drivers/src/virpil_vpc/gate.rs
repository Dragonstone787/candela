//! The allow-list. Every report this driver sends passes [`Gate::check`] right
//! before it goes out (`Port::send`, the only place that writes), and nothing else
//! reaches a device.
//!
//! It lets out the two messages of section 6 and nothing else, with the checks of
//! section 11:
//!
//! - feature report 0x02, exactly 38 bytes, bytes 2 to 4 zero, byte 37 0xF0; or,
//!   only where the user picked the test of section 14's questions 5 and 6 c
//!   ([`Gate::without_end`]), exactly the first 37 of those bytes, without the F0,
//!   the length VIRPIL's own description gives (section 3);
//! - byte 1 the hand-back (0x64) with every slot zero, or a group the device's
//!   layout uses (0x65 to 0x68, [`Gate::new`]) with at least one slot set, and none
//!   past the group's last slot ([`super::layout::slots_of`]: 0x68 has 10 slots
//!   unless the firmware is newer, 20 then);
//! - every slot byte 0x00 (leave the LED) or a colour: bit 7 set, bit 6 clear;
//! - the grip group 0x65 only with slot 1, and only on a stick base with a one-LED
//!   grip: its enter-save-mode neighbour `02 65 00 00 00 01` has a slot byte
//!   without bit 7, and on newer firmware 0x65 paints every LED (section 4).
//!
//! Section 11 is refused because none of it is in this list: the settings channel's
//! reads, writes, commits and transfers (byte 1 0x01, 0x02, 0x03, 0x04, 0x0D,
//! 0x0E), every other byte-1 value (0x69 and 0x6A among them), and every other
//! report id (0x03, 0x04, 0xFF).

use super::layout::{Firmware, GROUP_GRIP, GROUP_HAND_BACK, slots_of};
use std::fmt::Write as _;

/// The LED report's length with its id (section 3).
pub(super) const LEN: usize = 38;
/// The same without its end marker: the test of questions 5 and 6 c.
pub(super) const SHORT_LEN: usize = LEN - 1;
pub(super) const REPORT_ID: u8 = 0x02;
/// Byte 37.
pub(super) const END: u8 = 0xF0;
/// Slot n (1-based) is at offset 4 + n.
pub(super) const FIRST_SLOT: usize = 5;
pub(super) const SLOTS: usize = 32;

/// Bits 7 and 6 of a colour byte: 1 and 0 (section 5).
const COLOUR_MARK: u8 = 0xC0;
const COLOUR: u8 = 0x80;

/// Why a report was refused, with its first bytes.
fn refused(report: &[u8], why: &str) -> String {
    let mut hex = String::new();
    for b in report.iter().take(8) {
        let _ = write!(hex, "{b:02X} ");
    }
    format!("not on the allow-list ({why}): {}…", hex.trim_end())
}

/// A device's allow-list: the groups its layout lights.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Gate {
    groups: Vec<u8>,
    firmware: Firmware,
    /// The one length that passes: [`LEN`], or [`SHORT_LEN`] for the test.
    len: usize,
}

impl Gate {
    /// A gate for the LED groups of a layout. The grip group passes only for a
    /// stick base's one-LED grip (`stick`), whatever the groups say; `firmware`
    /// sets how many slots 0x68 has.
    pub(super) fn new(groups: &[u8], stick: bool, firmware: Firmware) -> Self {
        let groups = groups
            .iter()
            .copied()
            .filter(|&g| slots_of(g, firmware) > 0 && (g != GROUP_GRIP || stick))
            .collect();
        Self {
            groups,
            firmware,
            len: LEN,
        }
    }

    /// The same gate for the 37-byte test form (questions 5 and 6 c): exactly the
    /// first 37 bytes of the LED report, no F0; 38 bytes no longer pass.
    pub(super) fn without_end(mut self) -> Self {
        self.len = SHORT_LEN;
        self
    }

    /// How many bytes a report has that passes.
    pub(super) fn length(&self) -> usize {
        self.len
    }

    /// Lets `report` out (report id first, as hidapi takes it), or says why not.
    pub(super) fn check(&self, report: &[u8]) -> Result<(), String> {
        if report.len() != self.len {
            return Err(refused(report, &format!("not {} bytes", self.len)));
        }
        if report[0] != REPORT_ID {
            return Err(refused(report, "not feature report 0x02"));
        }
        if report[2..FIRST_SLOT] != [0, 0, 0] {
            return Err(refused(report, "bytes 2 to 4 aren't zero"));
        }
        if self.len == LEN && report[LEN - 1] != END {
            return Err(refused(report, "byte 37 isn't F0"));
        }
        let slots = &report[FIRST_SLOT..FIRST_SLOT + SLOTS];
        if let Some(b) = slots
            .iter()
            .find(|&&b| b != 0 && b & COLOUR_MARK != COLOUR)
        {
            return Err(refused(
                report,
                &format!("slot byte {b:02X} is neither 00 nor a colour"),
            ));
        }
        let group = report[1];
        let set = slots.iter().rposition(|&b| b != 0).map(|i| i + 1);
        if group == GROUP_HAND_BACK {
            return match set {
                None => Ok(()),
                Some(_) => Err(refused(report, "the hand-back carries no colours")),
            };
        }
        if !self.groups.contains(&group) {
            return Err(refused(report, "not an LED group of this device"));
        }
        match set {
            None => Err(refused(report, "no slot set")),
            Some(last) if last > slots_of(group, self.firmware) => {
                Err(refused(report, "a slot past the group's last"))
            }
            Some(_) => Ok(()),
        }
    }
}
