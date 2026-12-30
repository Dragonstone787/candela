//! The allow-list: everything this driver may send to a deck or ask it for, checked
//! on the bytes exactly as they go out, right before the driver's only write and its
//! only read ([`super::Link`]). Anything not listed here is refused.
//!
//! Allowed, and nothing more:
//! - pictures for the keys the deck has, for the Neo's info bar, and for the whole
//!   touch strip of a + or + XL: 1024-byte reports, the pieces in order and full but
//!   for the last, the last one marked, zeros after the data;
//! - on the 6-key family, whole 80×80 BMP files, shown with their last piece;
//! - on the first model of 2017, whole 72×72 BMP files in their two 8191-byte
//!   reports, shown with the second;
//! - the brightness, 0 to 100;
//! - the hand-back: show the deck's own start-up picture;
//! - a colour for the Neo's two touch points;
//! - the serial number and the firmware version, read.
//!
//! No setting goes out in the middle of a picture. So section 11 is refused: the
//! boot logo (`02 09`, and `0B 63` with 02), stored backgrounds (`02 0D`, `03 13`),
//! the sleep timer (`03 0D`, `0B A2`), a 6-key picture uploaded without being shown,
//! the receiver's reset (`02 00`), light rings, and everything unknown. The
//! whole-panel picture (`02 08`), the fill (`03 05`) and a key's colour (`03 06`) are
//! refused too: Candela doesn't use them.

use super::messages::{
    BMP_AT, BMP_DATA, BMP_HEADER, BMP_LEN, FIRMWARE_ONE, FIRMWARE_ONE_OLD, FIRMWARE_TWO,
    FIRST_POINT, KEY_DATA, ORIGINAL_BMP_HEADER, ORIGINAL_DATA, ORIGINAL_PICTURE, PICTURE,
    SERIAL_ONE, SERIAL_TWO, SETTING_ONE, SETTING_TWO, STRIP_DATA, TO_INFO_BAR, TO_KEY, TO_STRIP,
};
use super::models::{Extra, Generation, Model};

/// The picture under way: what it is for (its target and key) and its next piece.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Upload {
    target: (u8, u8),
    next: u16,
}

#[derive(Debug)]
pub struct Gate {
    model: &'static Model,
    upload: Option<Upload>,
}

/// One picture report, taken apart.
struct Piece<'a> {
    target: (u8, u8),
    number: u16,
    last: bool,
    len: usize,
    /// The most a report of this kind carries.
    full: usize,
    /// The data and the padding after it.
    body: &'a [u8],
}

fn flag(b: u8) -> Result<bool, &'static str> {
    match b {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err("a last-piece mark other than 00 or 01"),
    }
}

impl Gate {
    pub fn new(model: &'static Model) -> Self {
        Self {
            model,
            upload: None,
        }
    }

    /// Lets a picture report through, or says why not.
    pub fn picture(&mut self, r: &[u8]) -> Result<(), String> {
        self.upload = self.check_picture(r).map_err(|why| refused(r, why))?;
        Ok(())
    }

    /// Lets a setting (a feature report) through, or says why not.
    pub fn setting(&self, r: &[u8]) -> Result<(), String> {
        self.check_setting(r).map_err(|why| refused(r, why))
    }

    /// Lets a read of feature report `id` into `len` bytes through, or says why not.
    pub fn read(&self, id: u8, len: usize) -> Result<(), String> {
        let known = match self.model.generation {
            Generation::Two => matches!(id, SERIAL_TWO | FIRMWARE_TWO) && len == SETTING_TWO,
            Generation::One => {
                matches!(id, SERIAL_ONE | FIRMWARE_ONE | FIRMWARE_ONE_OLD)
                    && matches!(len, SETTING_TWO | SETTING_ONE)
            }
            // Part 4.7: 17 bytes only, the serial (03) and the firmware (04).
            Generation::Original => {
                matches!(id, SERIAL_ONE | FIRMWARE_ONE_OLD) && len == SETTING_ONE
            }
        };
        if known && self.upload.is_none() {
            Ok(())
        } else {
            Err(format!("refused to read report {id:02X} ({len} bytes)"))
        }
    }

    /// A write failed: the picture under way is over, the next one starts afresh.
    pub fn broken_off(&mut self) {
        self.upload = None;
    }

    /// The upload's state after `r`, when it may go out.
    fn check_picture(&self, r: &[u8]) -> Result<Option<Upload>, &'static str> {
        let (len, first) = match self.model.generation {
            Generation::Original => (ORIGINAL_PICTURE, 1),
            Generation::One | Generation::Two => (PICTURE, 0),
        };
        if r.len() != len {
            return Err("not the length of a picture report");
        }
        if r[0] != 0x02 {
            return Err("pictures go in report 02");
        }
        let piece = match self.model.generation {
            Generation::Two => self.jpeg_piece(r)?,
            Generation::One => self.bmp_piece(r)?,
            Generation::Original => self.original_piece(r)?,
        };
        if piece.len == 0 || piece.len > piece.full || (!piece.last && piece.len != piece.full) {
            return Err("a piece is full, but for the last");
        }
        if piece.body[piece.len..].iter().any(|&b| b != 0) {
            return Err("zeros follow the data");
        }
        match self.upload {
            None if piece.number == first => {}
            Some(u) if u.target == piece.target && u.next == piece.number => {}
            _ => return Err("a piece out of order, or of another picture"),
        }
        Ok((!piece.last).then(|| Upload {
            target: piece.target,
            next: piece.number.wrapping_add(1),
        }))
    }

    fn jpeg_piece<'a>(&self, r: &'a [u8]) -> Result<Piece<'a>, &'static str> {
        let word = |at: usize| u16::from_le_bytes([r[at], r[at + 1]]);
        match (r[1], self.model.extra) {
            (TO_KEY, _) if usize::from(r[2]) >= self.model.keys() => {
                Err("the deck has no such key")
            }
            (TO_INFO_BAR, Extra::InfoBar { .. }) if r[2] != 0 => {
                Err("the info bar has no key number")
            }
            (TO_KEY, _) | (TO_INFO_BAR, Extra::InfoBar { .. }) => Ok(Piece {
                target: (r[1], r[2]),
                last: flag(r[3])?,
                len: usize::from(word(4)),
                number: word(6),
                full: KEY_DATA,
                body: &r[8..],
            }),
            (TO_STRIP, Extra::Strip { named, .. }) => {
                if (word(2), word(4), (word(6), word(8))) != (0, 0, named) || r[15] != 0 {
                    return Err("the touch strip is only drawn whole");
                }
                Ok(Piece {
                    target: (TO_STRIP, 0),
                    last: flag(r[10])?,
                    number: word(11),
                    len: usize::from(word(13)),
                    full: STRIP_DATA,
                    body: &r[16..],
                })
            }
            _ => Err("not a picture for something this deck shows"),
        }
    }

    fn bmp_piece<'a>(&self, r: &'a [u8]) -> Result<Piece<'a>, &'static str> {
        const LAST: usize = BMP_LEN / BMP_DATA;
        if r[1] != 0x01 {
            return Err("only key pictures are uploaded");
        }
        if r[5] == 0 || usize::from(r[5]) > self.model.keys() {
            return Err("the deck has no such key");
        }
        if r[3] != 0 || r[6..16].iter().any(|&b| b != 0) {
            return Err("the unused bytes are 00");
        }
        let number = usize::from(r[2]);
        let last = flag(r[4])?;
        if number > LAST || last != (number == LAST) {
            return Err("a key picture has 20 pieces and is shown with its last");
        }
        if number == 0 && r[16..16 + BMP_HEADER.len()] != BMP_HEADER {
            return Err("not an 80×80 BMP file");
        }
        Ok(Piece {
            target: (0x01, r[5]),
            number: u16::from(r[2]),
            last,
            len: if last {
                BMP_LEN - LAST * BMP_DATA
            } else {
                BMP_DATA
            },
            full: BMP_DATA,
            body: &r[16..],
        })
    }

    /// Part 4.7: piece 1 starts with the BMP header, piece 2 shows the picture.
    fn original_piece<'a>(&self, r: &'a [u8]) -> Result<Piece<'a>, &'static str> {
        if r[1] != 0x01 {
            return Err("only key pictures are uploaded");
        }
        if r[5] == 0 || usize::from(r[5]) > self.model.keys() {
            return Err("the deck has no such key");
        }
        if r[3] != 0 || r[6..BMP_AT].iter().any(|&b| b != 0) {
            return Err("the unused bytes are 00");
        }
        let last = flag(r[4])?;
        if !matches!(r[2], 1 | 2) || last != (r[2] == 2) {
            return Err("a key picture has two pieces and is shown with the second");
        }
        if r[2] == 1 && r[BMP_AT..BMP_AT + ORIGINAL_BMP_HEADER.len()] != ORIGINAL_BMP_HEADER {
            return Err("not a 72×72 BMP file");
        }
        Ok(Piece {
            target: (0x01, r[5]),
            number: u16::from(r[2]),
            last,
            len: ORIGINAL_DATA,
            full: ORIGINAL_DATA,
            body: &r[BMP_AT..],
        })
    }

    fn check_setting(&self, r: &[u8]) -> Result<(), &'static str> {
        if self.upload.is_some() {
            return Err("a picture is under way");
        }
        let neo = matches!(self.model.extra, Extra::InfoBar { .. });
        let points = FIRST_POINT..FIRST_POINT + 2;
        // The length, and how many bytes from the start are looked at here: the
        // others must be 00.
        let (len, used) = match (self.model.generation, r) {
            (Generation::Two, [0x03, 0x02, ..]) => (SETTING_TWO, 2),
            (Generation::Two, [0x03, 0x08, 0..=100, ..]) => (SETTING_TWO, 3),
            (Generation::Two, [0x03, 0x06, point, ..]) if neo && points.contains(point) => {
                (SETTING_TWO, 6)
            }
            // Byte 2 must be 00 as well: 02 would store a slice of the boot logo.
            (Generation::One | Generation::Original, [0x0B, 0x63, ..]) => (SETTING_ONE, 2),
            (
                Generation::One | Generation::Original,
                [0x05, 0x55, 0xAA, 0xD1, 0x01, 0..=100, ..],
            ) => (SETTING_ONE, 6),
            _ => return Err("not one of the settings Candela uses"),
        };
        if r.len() != len {
            return Err("not the length of a setting");
        }
        if r[used..].iter().any(|&b| b != 0) {
            return Err("zeros follow a setting");
        }
        Ok(())
    }
}

fn refused(r: &[u8], why: &str) -> String {
    let head: Vec<String> = r.iter().take(8).map(|b| format!("{b:02X}")).collect();
    format!(
        "refused to send {} ({} bytes): {why}",
        head.join(" "),
        r.len()
    )
}
