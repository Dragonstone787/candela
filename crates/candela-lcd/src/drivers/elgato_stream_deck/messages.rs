//! The messages of section 6 of the description that this driver uses, as bytes.
//! Byte 0 is the report id.

use super::models::Generation;
use crate::frame::Frame;

/// Every picture report's length, but on the first model.
pub const PICTURE: usize = 1024;
/// The first model's picture reports, and the file bytes each of its two carries
/// after the 16-byte header (part 4.7).
pub const ORIGINAL_PICTURE: usize = 8191;
pub const ORIGINAL_DATA: usize = ORIGINAL_BMP_LEN / 2;
pub const BMP_AT: usize = 16;
/// A feature report's length, by generation.
pub const SETTING_ONE: usize = 17;
pub const SETTING_TWO: usize = 32;

/// Picture data per report: keys and the info bar, the touch strip, the 6-key family.
pub const KEY_DATA: usize = 1016;
pub const STRIP_DATA: usize = 1008;
pub const BMP_DATA: usize = 1008;

/// What a generation 2 picture is for (byte 1).
pub const TO_KEY: u8 = 0x07;
pub const TO_INFO_BAR: u8 = 0x0B;
pub const TO_STRIP: u8 = 0x0C;

/// The Neo's touch points, numbered on after its eight keys.
pub const FIRST_POINT: u8 = 8;

/// The report ids of the serial number and the firmware version, by generation.
pub const SERIAL_ONE: u8 = 0x03;
pub const FIRMWARE_ONE: u8 = 0xA1;
pub const FIRMWARE_ONE_OLD: u8 = 0x04;
pub const SERIAL_TWO: u8 = 0x06;
pub const FIRMWARE_TWO: u8 = 0x05;

/// A key picture of the 6-key family: 80×80, 24 bits.
pub const BMP_SIDE: usize = 80;
/// The file header, then the picture's (section 4.6).
#[rustfmt::skip]
pub const BMP_HEADER: [u8; 54] = [
    0x42, 0x4D, 0x36, 0x4B, 0, 0, 0, 0, 0, 0, 0x36, 0, 0, 0,
    0x28, 0, 0, 0, 0x50, 0, 0, 0, 0x50, 0, 0, 0, 0x01, 0, 0x18, 0, 0, 0, 0, 0,
    0, 0x4B, 0, 0, 0x13, 0x0B, 0, 0, 0x13, 0x0B, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];
pub const BMP_LEN: usize = BMP_HEADER.len() + BMP_SIDE * BMP_SIDE * 3;

/// A key picture of the first model: 72×72, 24 bits (part 4.7).
pub const ORIGINAL_SIDE: usize = 72;
#[rustfmt::skip]
pub const ORIGINAL_BMP_HEADER: [u8; 54] = [
    0x42, 0x4D, 0xF6, 0x3C, 0, 0, 0, 0, 0, 0, 0x36, 0, 0, 0,
    0x28, 0, 0, 0, 0x48, 0, 0, 0, 0x48, 0, 0, 0, 0x01, 0, 0x18, 0, 0, 0, 0, 0,
    0xC0, 0x3C, 0, 0, 0xC4, 0x0E, 0, 0, 0xC4, 0x0E, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];
pub const ORIGINAL_BMP_LEN: usize = ORIGINAL_BMP_HEADER.len() + ORIGINAL_SIDE * ORIGINAL_SIDE * 3;

fn setting(generation: Generation, bytes: &[u8]) -> Vec<u8> {
    let mut report = bytes.to_vec();
    report.resize(
        match generation {
            Generation::Original | Generation::One => SETTING_ONE,
            Generation::Two => SETTING_TWO,
        },
        0,
    );
    report
}

/// The backlight in percent; 0 is off.
pub fn brightness(generation: Generation, percent: u8) -> Vec<u8> {
    let p = percent.min(100);
    match generation {
        Generation::Original | Generation::One => {
            setting(generation, &[0x05, 0x55, 0xAA, 0xD1, 0x01, p])
        }
        Generation::Two => setting(generation, &[0x03, 0x08, p]),
    }
}

/// The hand-back: the deck shows its own start-up picture.
pub fn own_picture(generation: Generation) -> Vec<u8> {
    match generation {
        // Byte 2 must stay 00: with 02 the deck would store a slice of its boot logo.
        Generation::Original | Generation::One => setting(generation, &[0x0B, 0x63, 0x00]),
        Generation::Two => setting(generation, &[0x03, 0x02]),
    }
}

/// One colour for the Neo's touch point 0 (left) or 1 (right).
pub fn point_colour(point: u8, [r, g, b]: [u8; 3]) -> Vec<u8> {
    setting(Generation::Two, &[0x03, 0x06, FIRST_POINT + point, r, g, b])
}

/// `file` cut into picture reports of `data` bytes each, with
/// `header(piece, length, last)` in front.
fn pieces(file: &[u8], data: usize, header: impl Fn(u16, u16, u8) -> Vec<u8>) -> Vec<Vec<u8>> {
    let count = file.len().div_ceil(data);
    file.chunks(data)
        .enumerate()
        .map(|(i, part)| {
            let mut report = header(i as u16, part.len() as u16, u8::from(i + 1 == count));
            report.extend_from_slice(part);
            report.resize(PICTURE, 0);
            report
        })
        .collect()
}

fn jpeg_reports(target: u8, key: u8, jpeg: &[u8]) -> Vec<Vec<u8>> {
    pieces(jpeg, KEY_DATA, |piece, len, last| {
        let ([l0, l1], [p0, p1]) = (len.to_le_bytes(), piece.to_le_bytes());
        vec![0x02, target, key, last, l0, l1, p0, p1]
    })
}

/// A key's picture (generation 2).
pub fn key_picture(key: u8, jpeg: &[u8]) -> Vec<Vec<u8>> {
    jpeg_reports(TO_KEY, key, jpeg)
}

/// The Neo's info bar.
pub fn info_bar_picture(jpeg: &[u8]) -> Vec<Vec<u8>> {
    jpeg_reports(TO_INFO_BAR, 0, jpeg)
}

/// The whole touch strip, its size given as `named`.
pub fn strip_picture((width, height): (u16, u16), jpeg: &[u8]) -> Vec<Vec<u8>> {
    pieces(jpeg, STRIP_DATA, |piece, len, last| {
        let mut h = vec![0x02, TO_STRIP, 0, 0, 0, 0];
        h.extend_from_slice(&width.to_le_bytes());
        h.extend_from_slice(&height.to_le_bytes());
        h.push(last);
        h.extend_from_slice(&piece.to_le_bytes());
        h.extend_from_slice(&len.to_le_bytes());
        h.push(0);
        h
    })
}

/// An upright 80×80 key picture as the 6-key family's BMP file. Its first stored row
/// is the picture's right-most column from top to bottom (section 9).
pub fn bmp(key: &Frame) -> Vec<u8> {
    let mut file = Vec::with_capacity(BMP_LEN);
    file.extend_from_slice(&BMP_HEADER);
    for row in 0..BMP_SIDE {
        for column in 0..BMP_SIDE {
            let at = (column * BMP_SIDE + (BMP_SIDE - 1 - row)) * 4;
            let px = &key.rgba()[at..at + 3];
            file.extend_from_slice(&[px[2], px[1], px[0]]);
        }
    }
    file
}

/// A key's picture on the 6-key family.
pub fn bmp_picture(key: u8, file: &[u8]) -> Vec<Vec<u8>> {
    pieces(file, BMP_DATA, |piece, _, last| {
        let mut h = vec![0x02, 0x01, piece as u8, 0, last, key + 1];
        h.resize(PICTURE - BMP_DATA, 0);
        h
    })
}

/// An upright 72×72 key picture as the first model's BMP file. File row r, column c
/// holds the upright pixel at x = 71 − c, y = r: the top row first, mirrored (part 4.7).
pub fn original_bmp(key: &Frame) -> Vec<u8> {
    let mut file = Vec::with_capacity(ORIGINAL_BMP_LEN);
    file.extend_from_slice(&ORIGINAL_BMP_HEADER);
    for y in 0..ORIGINAL_SIDE {
        for x in (0..ORIGINAL_SIDE).rev() {
            let at = (y * ORIGINAL_SIDE + x) * 4;
            let px = &key.rgba()[at..at + 3];
            file.extend_from_slice(&[px[2], px[1], px[0]]);
        }
    }
    file
}

/// A key's picture on the first model, in two pieces counted from 1: the file cut in
/// two equal halves, the header in the first. `wire` is the key's number in pictures
/// ([`super::models::Model::wire_key`]).
pub fn original_picture(wire: u8, file: &[u8]) -> Vec<Vec<u8>> {
    let count = file.len().div_ceil(ORIGINAL_DATA);
    file.chunks(ORIGINAL_DATA)
        .enumerate()
        .map(|(i, part)| {
            let mut report = vec![0x02, 0x01, i as u8 + 1, 0, u8::from(i + 1 == count), wire + 1];
            report.resize(BMP_AT, 0);
            report.extend_from_slice(part);
            report.resize(ORIGINAL_PICTURE, 0);
            report
        })
        .collect()
}

/// The printable text in `bytes`, up to the first 00; `None` when there is none.
pub fn text(bytes: &[u8]) -> Option<String> {
    let s: String = bytes
        .iter()
        .take_while(|&&b| b != 0)
        .filter(|b| (0x20..=0x7E).contains(*b))
        .map(|&b| char::from(b))
        .collect();
    let s = s.trim();
    (!s.is_empty()).then(|| s.to_string())
}
