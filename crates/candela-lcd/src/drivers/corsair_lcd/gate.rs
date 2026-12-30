//! The allow-list: everything this driver may send to a screen or ask it for.
//! [`Gate::check`] runs right before the driver's only write (`Port::send` in
//! `link.rs`), on the bytes exactly as they go out, and [`Gate::check_read`] right
//! before its only read. Anything not listed here is refused.
//!
//! Allowed, and nothing more:
//! - picture pieces (`02 05`, section 4.3): the model's family byte; numbered 0,
//!   1, 2… in order within one picture; 1 to 1016 bytes of data, exactly 1016 on
//!   every piece but the last; byte 5 00; zeros after the data; at most 256 pieces;
//! - the XC7's LED colours (`02 07 1F` + 31 × RGB + zeros), on the XC7 only;
//! - the hand-back pair (`03 1E 01 01`, then `03 1D 00 01`, section 6.3), padded
//!   with zeros;
//! - get-feature 05 (the XC7 and the NAUTILUS) and 18h (the XC7);
//! - every report at exactly the length the screen's report descriptor declares,
//!   and nothing but picture pieces while a picture is under way.
//!
//! So section 11's backlight (`03 0B`), rotation (`03 0C`) and power-off step
//! (`03 19`) are refused, as are the NEXUS's hand-back (`03 0D`, `03 01`), every
//! other setting and every other report.

use super::models::{Model, Variant};
use super::reports::{
    FIRMWARE, HAND_BACK, HEADER, LED_COUNT, LEDS, LEDS_END, LIQUID, Lengths, OUTPUT, OUTPUT_LEN,
    PIECE, PIECE_DATA, SETTINGS_LEN,
};

/// One transfer to a screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Report {
    /// An output report: a picture piece or the XC7's LED colours.
    Output(Vec<u8>),
    /// A feature report: half of the hand-back.
    Feature(Vec<u8>),
}

impl Report {
    pub fn bytes(&self) -> &[u8] {
        match self {
            Report::Output(b) | Report::Feature(b) => b,
        }
    }

    /// Padded with zeros to the length the screen declares for it (left as it is
    /// when it declares none, or a shorter one: the gate refuses it then).
    pub fn padded(self, lengths: Lengths) -> Report {
        let pad = |mut b: Vec<u8>, len: Option<usize>| {
            if let Some(len) = len.filter(|&len| len > b.len()) {
                b.resize(len, 0);
            }
            b
        };
        match self {
            Report::Output(b) => Report::Output(pad(b, lengths.output)),
            Report::Feature(b) => Report::Feature(pad(b, lengths.settings)),
        }
    }
}

/// What goes out to one screen, and in which order.
#[derive(Debug)]
pub struct Gate {
    variant: Variant,
    lengths: Lengths,
    /// The next piece of the picture under way; `None` between pictures.
    next_piece: Option<u8>,
    /// The hand-back's first half went out last: its second half may follow.
    handing_back: bool,
}

/// The message for a refused report: its first bytes and why.
fn refused(bytes: &[u8], why: &str) -> String {
    let head: Vec<String> = bytes.iter().take(8).map(|b| format!("{b:02X}")).collect();
    let more = if bytes.len() > 8 { "…" } else { "" };
    format!(
        "refused to send {}{more} ({} bytes): {why}",
        head.join(" "),
        bytes.len()
    )
}

impl Gate {
    pub fn new(model: &Model, lengths: Lengths) -> Gate {
        Gate {
            variant: model.variant,
            lengths,
            next_piece: None,
            handing_back: false,
        }
    }

    pub fn lengths(&self) -> Lengths {
        self.lengths
    }

    /// Whether `report` may go out now, exactly as it is; `Err` says why not.
    pub fn check(&self, report: &Report) -> Result<(), String> {
        match report {
            Report::Output(r) => self.check_output(r),
            Report::Feature(r) => self.check_feature(r),
        }
        .map_err(|why| refused(report.bytes(), why))
    }

    fn check_output(&self, r: &[u8]) -> Result<(), &'static str> {
        let len = self
            .lengths
            .output
            .ok_or("the screen declares no output report 02 of 1024 bytes")?;
        if r.len() != len || len < OUTPUT_LEN {
            return Err("not the length the screen declares for output report 02");
        }
        match (r[0], r[1]) {
            (OUTPUT, PIECE) => self.check_piece(r),
            (OUTPUT, LEDS) => self.check_leds(r),
            _ => Err("neither a picture piece nor LED colours"),
        }
    }

    fn check_piece(&self, r: &[u8]) -> Result<(), &'static str> {
        if r[2] != self.variant.family() {
            return Err("another screen family's picture");
        }
        let last = match r[3] {
            0 => false,
            1 => true,
            _ => return Err("a last-piece flag other than 00 or 01"),
        };
        if r[4] != self.next_piece.unwrap_or(0) {
            return Err("a piece out of order");
        }
        if r[5] != 0 {
            return Err("byte 5 isn't 00");
        }
        let n = usize::from(u16::from_le_bytes([r[6], r[7]]));
        if n == 0 || n > PIECE_DATA {
            return Err("picture data of other than 1 to 1016 bytes");
        }
        if !last && n != PIECE_DATA {
            return Err("a piece before the last that isn't full");
        }
        if !last && r[4] == u8::MAX {
            return Err("a picture of more than 256 pieces");
        }
        if r[HEADER + n..].iter().any(|&b| b != 0) {
            return Err("bytes after the picture data");
        }
        Ok(())
    }

    fn check_leds(&self, r: &[u8]) -> Result<(), &'static str> {
        if !self.variant.is_xc7() {
            return Err("LED colours for a screen without LEDs");
        }
        if self.next_piece.is_some() {
            return Err("LED colours in the middle of a picture");
        }
        if usize::from(r[2]) != LED_COUNT {
            return Err("an LED count other than 31");
        }
        if r[LEDS_END..].iter().any(|&b| b != 0) {
            return Err("bytes after the 31 LEDs");
        }
        Ok(())
    }

    fn check_feature(&self, r: &[u8]) -> Result<(), &'static str> {
        let len = self
            .lengths
            .settings
            .ok_or("the screen declares no feature report 03")?;
        if r.len() != len || len < SETTINGS_LEN {
            return Err("not the length the screen declares for feature report 03");
        }
        if self.next_piece.is_some() {
            return Err("a setting in the middle of a picture");
        }
        if r[SETTINGS_LEN..].iter().any(|&b| b != 0) {
            return Err("bytes after the setting");
        }
        let [first, second] = HAND_BACK;
        match &r[..SETTINGS_LEN] {
            s if s == first => Ok(()),
            s if s == second && self.handing_back => Ok(()),
            s if s == second => Err("the hand-back's second half without its first"),
            _ => Err("a setting other than the hand-back"),
        }
    }

    /// Notes a report that passed [`Gate::check`]: it went out (`sent`) or its write
    /// failed. A piece that failed ends its picture: the next one starts at piece 0
    /// (open question 19).
    pub fn record(&mut self, report: &Report, sent: bool) {
        match report {
            Report::Output(r) => {
                if let [_, PIECE, _, last, n, ..] = r[..] {
                    self.next_piece = if sent && last == 0 {
                        n.checked_add(1)
                    } else {
                        None
                    };
                }
                self.handing_back = false;
            }
            Report::Feature(r) => {
                self.handing_back = sent && r.get(..SETTINGS_LEN) == Some(&HAND_BACK[0][..]);
            }
        }
    }

    /// The length to ask get-feature report `id` with, if it may be asked for now.
    pub fn check_read(&self, id: u8) -> Result<usize, String> {
        let refused = |why: &str| format!("refused to ask for report {id:02X}: {why}");
        let len = match id {
            FIRMWARE if self.variant.reads_firmware() => self.lengths.firmware,
            LIQUID if self.variant.is_xc7() => self.lengths.liquid,
            _ => return Err(refused("not one this screen answers")),
        };
        if self.next_piece.is_some() {
            return Err(refused("in the middle of a picture"));
        }
        len.ok_or_else(|| refused("the screen's report descriptor doesn't declare it"))
    }

    /// Whether a picture is under way (some of its pieces went out, not the last).
    #[cfg(test)]
    pub fn mid_picture(&self) -> bool {
        self.next_piece.is_some()
    }
}
