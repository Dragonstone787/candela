//! The allow-list. Every message this driver sends passes [`Gate::check`] right
//! before it goes out (`Port::send`, the only place that writes), and nothing else
//! reaches the controller. What it lets through, by controller (section 6):
//!
//! - **8291:** the per-key mode message with save 00 and a brightness of at most 50;
//!   "choose a row" for rows 0–5, each followed by exactly one row report and
//!   nothing else; the row report (64 data bytes) only right after it; the firmware
//!   read;
//! - **829x:** a key's colour for an LED id of rows 0–5 and columns 0–19; the
//!   brightness 0–10, with byte 3 = 02;
//! - **light bar:** the colour of slot 1; the show message with a brightness of at
//!   most 100;
//!
//! the reads at any time, everything else only between `start` and `stop`.
//!
//! Refused because none of it is in the list (section 11): the 8291's mode message
//! with save 01, its built-in effects (`08 02 <effect ≠ 33>`), speed 0B, its
//! palette (`14 00 <slot>`), "brightness only" (`09`), "announce chunks" (`12`),
//! "off" (`08 01`) and the effect read (`88`), which Candela doesn't use; the
//! 829x's save to BIOS and its clearing (`CC 20 01`, `CC 20 00`), its animations
//! and effect colours (`CC 00`, `CC 0A`, `CC 0B`, `CC 15` to `CC 18`, among them
//! the "stop animation" `CC 00 03` of question 2); the light bar's off and on
//! sequences (`12`, `1A`, `08 05`, `08 01`); brightness above each one's range;
//! any other report, length or controller's message.

use super::Variant;
use super::messages::{
    BAR, BAR_COLOUR, CHOOSE_ROW, COLUMNS_829X, CONTROL_LEN, FIRMWARE, FULL_8291, FULL_829X,
    FULL_BAR, KEY_BRIGHTNESS, KEY_BRIGHTNESS_X, KEY_COLOUR, KEY_LEN, KEY_REPORT, MODE, ON,
    PER_KEY, ROW_LEN, ROWS,
};
use crate::laptop_usb::refused;

/// A message on its way out, as it goes on the wire.
#[derive(Clone, Copy, Debug)]
pub(super) enum Out<'a> {
    /// A SET_REPORT of a feature report: every control message.
    Feature(&'a [u8]),
    /// An output report: only the 8291's rows.
    Output(&'a [u8]),
}

/// The allow-list of one controller.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Gate {
    variant: Variant,
    /// Candela drives the controller: between `start` and `stop`.
    open: bool,
    /// The 8291's last message chose a row: only that row's report may follow.
    row_chosen: bool,
}

impl Gate {
    /// A closed gate: only reads pass until [`Gate::open`].
    pub(super) fn new(variant: Variant) -> Self {
        Self {
            variant,
            open: false,
            row_chosen: false,
        }
    }

    /// `start`: changes may pass.
    pub(super) fn open(&mut self) {
        self.open = true;
        self.row_chosen = false;
    }

    /// `stop`: only reads pass.
    pub(super) fn close(&mut self) {
        self.open = false;
        self.row_chosen = false;
    }

    /// What went out (`sent`: it reached the system without an error). A row
    /// chosen and not followed by its report, or a message that failed, leaves the
    /// row pointer unknown: the next row report needs a row chosen again.
    pub(super) fn after(&mut self, out: &Out<'_>, sent: bool) {
        self.row_chosen = sent
            && self.variant == Variant::Ite8291
            && matches!(*out, Out::Feature(r) if r.get(1) == Some(&CHOOSE_ROW));
    }

    /// Lets `out` through, or says why not. Doesn't change the gate: `Port::send`
    /// tells it afterwards what went out ([`Gate::after`]).
    pub(super) fn check(&self, out: &Out<'_>) -> Result<(), String> {
        let read = matches!(*out, Out::Feature(r) if self.variant == Variant::Ite8291 && is_firmware_read(r));
        let (Out::Feature(report) | Out::Output(report)) = *out;
        if !self.open && !read {
            return Err(refused(
                report,
                "Candela doesn't drive the controller now (before start or after stop)",
            ));
        }
        match self.variant {
            Variant::Ite8291 => self.check_8291(out),
            Variant::Ite829x => match *out {
                Out::Feature(r) => check_829x(r),
                Out::Output(r) => Err(refused(r, "the 829x takes no output reports")),
            },
            Variant::LightBar => match *out {
                Out::Feature(r) => check_bar(r),
                Out::Output(r) => Err(refused(r, "the light bar takes no output reports")),
            },
        }
    }

    fn check_8291(&self, out: &Out<'_>) -> Result<(), String> {
        match *out {
            Out::Output(r) => {
                if !self.row_chosen {
                    return Err(refused(r, "a row report only right after a row was chosen"));
                }
                // The row's first data byte is 00; the colours are free.
                if r.len() == ROW_LEN && r[..2] == [0, 0] {
                    Ok(())
                } else {
                    Err(refused(r, "a row report is 00 00 and 63 colour bytes"))
                }
            }
            Out::Feature(r) => {
                if self.row_chosen {
                    return Err(refused(r, "a chosen row must get its row report first"));
                }
                if r.len() != CONTROL_LEN || r[0] != 0 {
                    return Err(refused(r, "a control message is 00 and 8 bytes"));
                }
                let ok = match r[1..] {
                    // Per-key mode, speed, colour and direction 0, save 00 (4.1).
                    [MODE, ON, PER_KEY, 0, bright, 0, 0, 0] => bright <= FULL_8291,
                    [CHOOSE_ROW, 0, row, 0, 0, 0, 0, 0] => row < ROWS,
                    _ => is_firmware_read(r),
                };
                if ok {
                    Ok(())
                } else {
                    Err(refused(
                        r,
                        "not the per-key mode (brightness 0–50, save 00), a row 0–5 or the firmware read",
                    ))
                }
            }
        }
    }
}

fn is_firmware_read(r: &[u8]) -> bool {
    r.len() == CONTROL_LEN && r[0] == 0 && r[1] == FIRMWARE && r[2..].iter().all(|&b| b == 0)
}

fn check_829x(r: &[u8]) -> Result<(), String> {
    if r.len() != KEY_LEN || r[0] != KEY_REPORT {
        return Err(refused(r, "an 829x message is report CC and 5 bytes"));
    }
    let ok = match r[1..] {
        [KEY_COLOUR, id, _, _, _] => id >> 5 < ROWS && id & 0x1F < COLUMNS_829X,
        [KEY_BRIGHTNESS, bright, KEY_BRIGHTNESS_X, 0, 0] => bright <= FULL_829X,
        _ => false,
    };
    if ok {
        Ok(())
    } else {
        Err(refused(
            r,
            "not a key's colour (rows 0–5, columns 0–19) or the brightness 0–10",
        ))
    }
}

fn check_bar(r: &[u8]) -> Result<(), String> {
    if r.len() != CONTROL_LEN || r[0] != 0 {
        return Err(refused(r, "a control message is 00 and 8 bytes"));
    }
    let ok = match r[1..] {
        [BAR_COLOUR, 0, 1, _, _, _, 0, 0] => true,
        [MODE, BAR, 0x01, 0x01, bright, 0x01, 0, 0] => bright <= FULL_BAR,
        _ => false,
    };
    if ok {
        Ok(())
    } else {
        Err(refused(
            r,
            "not the light bar's colour or its show message (brightness 0–100)",
        ))
    }
}
