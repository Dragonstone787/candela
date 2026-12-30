//! The reports of section 4.3 of the description, byte for byte, the answers the
//! screens give, and the lengths their report descriptors declare (open question 3).

use candela_core::Rgb;
use candela_drivers::hid_lamparray::descriptor::{self, Kind};

/// Output report 02: picture pieces and the XC7's LED colours.
pub const OUTPUT: u8 = 0x02;
/// Byte 1 of a picture piece.
pub const PIECE: u8 = 0x05;
/// Byte 1 of the XC7's LED colours.
pub const LEDS: u8 = 0x07;
/// An output report as section 4.3 gives it, report id included.
pub const OUTPUT_LEN: usize = 1024;
/// The bytes before a piece's picture data.
pub const HEADER: usize = 8;
/// The picture data one piece carries (03F8h).
pub const PIECE_DATA: usize = OUTPUT_LEN - HEADER;
/// The piece number is one byte (section 8).
pub const MAX_PIECES: usize = 256;
/// The largest picture: 260 096 bytes.
pub const MAX_PICTURE: usize = MAX_PIECES * PIECE_DATA;
/// The XC7's LEDs (1Fh, byte 2 of its LED colours).
pub const LED_COUNT: usize = 31;
/// Where the LED colours end in their report.
pub const LEDS_END: usize = 3 + 3 * LED_COUNT;

/// Feature report 03, the screens' settings: Candela sends only the hand-back.
pub const SETTINGS: u8 = 0x03;
/// A settings report as Open Link Hub sends it (on Linux).
pub const SETTINGS_LEN: usize = 4;
/// Hands the screen back to its own display, in this order (section 6.3, golden
/// packet L3).
pub const HAND_BACK: [[u8; SETTINGS_LEN]; 2] = [[0x03, 0x1E, 0x01, 0x01], [0x03, 0x1D, 0x00, 0x01]];

/// Get-feature report 05: the firmware.
pub const FIRMWARE: u8 = 0x05;
/// Get-feature report 18h: the XC7's liquid temperature.
pub const LIQUID: u8 = 0x18;
/// A get-feature answer, report id included (32 bytes after it; section 3).
pub const ANSWER_LEN: usize = 33;
/// Where the firmware text starts in a report 05 answer.
const FIRMWARE_AT: usize = 6;
/// A report 18h answer up to the end of the temperature.
const LIQUID_LEN: usize = 4;

/// The pieces of one picture (section 4.3): `data` cut into 1016-byte pieces
/// numbered from 0, each in a 1024-byte report with zeros after its data, the last
/// one flagged whatever its length, so that a picture of an exact multiple of 1016
/// bytes is closed too (open question 4). Byte 5 stays 00. `None` for an empty
/// picture or one that needs more than 256 pieces: the piece number is one byte.
pub fn pieces(family: u8, data: &[u8]) -> Option<Vec<Vec<u8>>> {
    if data.is_empty() || data.len() > MAX_PICTURE {
        return None;
    }
    let count = data.len().div_ceil(PIECE_DATA);
    let piece = |(n, chunk): (usize, &[u8])| {
        let mut r = vec![0u8; OUTPUT_LEN];
        r[0] = OUTPUT;
        r[1] = PIECE;
        r[2] = family;
        r[3] = u8::from(n + 1 == count);
        // Below 256: checked above.
        r[4] = n as u8;
        r[6..HEADER].copy_from_slice(&(chunk.len() as u16).to_le_bytes());
        r[HEADER..HEADER + chunk.len()].copy_from_slice(chunk);
        r
    };
    Some(data.chunks(PIECE_DATA).enumerate().map(piece).collect())
}

/// The XC7's LED colours (section 4.3, golden packet L4): `02 07 1F`, then red,
/// green and blue for each of the 31 LEDs in report order, then zeros. LEDs past
/// the end of `colors` are black; colours past the 31st are left out.
pub fn leds(colors: &[Rgb]) -> Vec<u8> {
    let mut r = vec![0u8; OUTPUT_LEN];
    r[0] = OUTPUT;
    r[1] = LEDS;
    r[2] = LED_COUNT as u8;
    for (slot, c) in r[3..LEDS_END].chunks_exact_mut(3).zip(colors) {
        slot.copy_from_slice(&[c.r, c.g, c.b]);
    }
    r
}

/// The liquid temperature in °C from an answer to get-feature 18h: bytes 2 and 3,
/// signed, low byte first, in tenths of a degree (section 4.3). `None` unless the
/// answer is report 18h and long enough.
pub fn liquid(answer: &[u8]) -> Option<f32> {
    match answer {
        [LIQUID, _, lo, hi, ..] => Some(f32::from(i16::from_le_bytes([*lo, *hi])) / 10.0),
        _ => None,
    }
}

/// The firmware from an answer to get-feature 05: the text from byte 6 up to the
/// first 00 (open question 14), printable ASCII only. `None` unless the answer is
/// report 05 with some text.
pub fn firmware(answer: &[u8]) -> Option<String> {
    if answer.first() != Some(&FIRMWARE) {
        return None;
    }
    let text = answer.get(FIRMWARE_AT..)?;
    let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
    let printable: String = text[..end]
        .iter()
        .filter(|b| b.is_ascii_graphic() || **b == b' ')
        .map(|&b| char::from(b))
        .collect();
    let printable = printable.trim();
    (!printable.is_empty()).then(|| printable.to_string())
}

/// How long each report is, report id included, on the interface Candela opened:
/// as long as its report descriptor declares it (on Windows a report must have
/// exactly that length; open question 3). `None` when it doesn't declare the
/// report, or declares it too short for what Candela sends or reads: such a report
/// never goes out and is never asked for. Shorter reports are padded with zeros.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lengths {
    /// Output report 02 (picture pieces, LED colours): at least 1024 bytes.
    pub output: Option<usize>,
    /// Feature report 03 (the hand-back): at least 4 bytes.
    pub settings: Option<usize>,
    /// Get-feature report 05: long enough for some firmware text.
    pub firmware: Option<usize>,
    /// Get-feature report 18h: at least up to the temperature.
    pub liquid: Option<usize>,
}

impl Lengths {
    /// Without a report descriptor: the lengths of sections 3 and 4.3, those Open
    /// Link Hub sends on Linux.
    pub const DESCRIBED: Lengths = Lengths {
        output: Some(OUTPUT_LEN),
        settings: Some(SETTINGS_LEN),
        firmware: Some(ANSWER_LEN),
        liquid: Some(ANSWER_LEN),
    };

    /// The lengths report descriptor `desc` declares.
    pub fn from_descriptor(desc: &[u8]) -> Result<Lengths, String> {
        let fields = descriptor::parse(desc)?;
        let declared = |kind: Kind, id: u8, least: usize| {
            fields
                .iter()
                .filter(|f| f.kind == kind && f.report == id)
                .map(|f| 1 + (f.end() as usize).div_ceil(8))
                .max()
                .filter(|&len| len >= least)
        };
        Ok(Lengths {
            output: declared(Kind::Output, OUTPUT, OUTPUT_LEN),
            settings: declared(Kind::Feature, SETTINGS, SETTINGS_LEN),
            firmware: declared(Kind::Feature, FIRMWARE, FIRMWARE_AT + 1),
            liquid: declared(Kind::Feature, LIQUID, LIQUID_LEN),
        })
    }
}
