//! The LP240 and LP360's 14 × 14 dots (4.9): how a picture becomes the 28 dot
//! bytes, and two numbers drawn in Candela's own digits. Nothing about the glyphs
//! comes from the device or from other software: each digit is a seven-segment
//! pattern ([`segment::DIGITS`]) drawn 4 dots wide and 5 high
//! ([`segment::segment_dots`]).

use super::messages::DotBytes;
use crate::segment::{self, DASH, DIGITS};

/// Dots per row and per column.
pub const SIZE: usize = 14;

/// A picture: rows from the top, columns from the left, `true` for a lit dot.
pub type Dots = [[bool; SIZE]; SIZE];

/// The bit of each pair of rows, from the top: rows 1 and 2, 3 and 4, … (4.9).
/// Bit 08 is never used.
const PAIR_BITS: [u8; 7] = [0x10, 0x20, 0x40, 0x80, 0x01, 0x02, 0x04];

/// The dot bytes of a picture (offsets 6 to 33 of the message). Counting from 0
/// at the top left: a dot in row `y` and column `x` is the bit of its pair of rows
/// (`y / 2`), in byte `x` on rows 0, 2, 4, … (the description's odd rows, offsets
/// 6 to 19, columns from the left) and in byte `27 - x` on rows 1, 3, 5, … (its
/// even rows, offsets 20 to 33, columns from the right).
pub fn pack(dots: &Dots) -> DotBytes {
    let mut out = [0u8; 28];
    for (y, row) in dots.iter().enumerate() {
        let bit = PAIR_BITS[y / 2];
        for (x, _) in row.iter().enumerate().filter(|(_, on)| **on) {
            let at = if y.is_multiple_of(2) { x } else { 27 - x };
            out[at] |= bit;
        }
    }
    out
}

/// What one line of the picture shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    /// Nothing: a slot without a value.
    Dark,
    /// A number, 0 to 999, with dark leading zeros.
    Number(u32),
    /// Three dashes: a sensor without a reading.
    Dashes,
}

/// Each digit's box, and the room between digits.
const DIGIT_W: usize = 4;
const DIGIT_H: usize = 5;
const GAP: usize = 1;
/// The top rows of the two lines: one dark row at the top, two between, one at
/// the bottom (1 + 5 + 2 + 5 + 1 = 14).
const LINE_TOPS: [usize; 2] = [1, 8];

/// The segment patterns of a line's three digits, `0` for a dark one.
fn patterns(line: Line) -> [u8; 3] {
    match line {
        Line::Dark => [0; 3],
        Line::Dashes => [DASH; 3],
        Line::Number(v) => {
            let mut out = [0u8; 3];
            for (o, d) in out.iter_mut().zip(segment::digits(v.min(999), 3)) {
                *o = d.map_or(0, |d| DIGITS[usize::from(d)]);
            }
            out
        }
    }
}

/// Two lines of three digits, right-aligned (3 × 4 dots and two gaps: 14).
pub fn two_lines(top: Line, bottom: Line) -> Dots {
    let mut dots = [[false; SIZE]; SIZE];
    for (line, y0) in [top, bottom].into_iter().zip(LINE_TOPS) {
        for (i, pattern) in patterns(line).into_iter().enumerate() {
            let x0 = i * (DIGIT_W + GAP);
            let glyph = segment::segment_dots(pattern, DIGIT_W, DIGIT_H);
            for (dy, row) in glyph.iter().enumerate() {
                for (dx, &on) in row.iter().enumerate() {
                    dots[y0 + dy][x0 + dx] |= on;
                }
            }
        }
    }
    dots
}
