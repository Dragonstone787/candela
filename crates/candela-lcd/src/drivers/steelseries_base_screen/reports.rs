//! The messages of the Arctis Nova Pro bases' screens and the one-bit pictures they
//! carry (`docs/protocols/steelseries-base-screen.md`, sections 3, 4 and 9).

use crate::frame::Frame;
use candela_drivers::hid_lamparray::descriptor::{self, Kind};

/// The report id of every screen message.
pub const REPORT: u8 = 0x06;
/// Draws a strip (a feature report).
pub const DRAW: u8 = 0x93;
/// A draw's bytes before its pixels: report id, command, x, y, width, height.
pub const HEAD: usize = 6;
/// Columns in one report (section 4.1).
pub const STRIP: u32 = 64;

/// The base shows its own screen again (section 4.2, golden packet 2): an output
/// report of 64 bytes.
pub const HAND_BACK: [u8; OUTPUT_LEN] = {
    let mut m = [0u8; OUTPUT_LEN];
    m[0] = REPORT;
    m[1] = 0x95;
    m
};
pub const OUTPUT_LEN: usize = 64;

/// The area of one variant's panel Candela draws, and its draw report.
#[derive(Debug, PartialEq, Eq)]
pub struct Panel {
    pub width: u32,
    pub height: u32,
    /// The panel row the picture starts at.
    pub top: u8,
    /// The draw report's length the description expects (section 3).
    pub expected_len: usize,
}

impl Panel {
    /// Rows a strip carries: the picture's, rounded up to whole bytes.
    pub const fn rows(&self) -> u32 {
        self.height.div_ceil(8) * 8
    }

    /// Bytes of one strip's pixels.
    pub const fn data_len(&self) -> usize {
        (STRIP * self.rows() / 8) as usize
    }

    /// The first six bytes of the draw of one half.
    pub const fn head(&self, half: Half) -> [u8; HEAD] {
        let x = match half {
            Half::Left => 0,
            Half::Right => STRIP as u8,
        };
        [REPORT, DRAW, x, self.top, STRIP as u8, self.rows() as u8]
    }
}

/// B1, the wireless base station: the whole panel.
pub static WIRELESS: Panel = Panel {
    width: 128,
    height: 64,
    top: 0,
    expected_len: 1024,
};

/// B2, the wired GameDAC: rows 12 to 63, as SteelSeries' own software draws. Rows 0
/// to 11 are the DAC's status line (open question 3).
pub static WIRED: Panel = Panel {
    width: 128,
    height: 52,
    top: 12,
    expected_len: 521,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Half {
    Left,
    Right,
}

/// A picture of lit and dark pixels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bits {
    width: u32,
    height: u32,
    lit: Vec<bool>,
}

/// A pixel at least this bright (0 to 255) is lit: low enough that the grey labels
/// of the dashboards stay readable, high enough that their dark tiles and tracks go
/// dark.
pub const LIT_FROM: u32 = 72;

impl Bits {
    pub fn dark(panel: &Panel) -> Bits {
        Bits {
            width: panel.width,
            height: panel.height,
            lit: vec![false; (panel.width * panel.height) as usize],
        }
    }

    /// `frame` (of the panel's size) with every pixel lit or dark: the panel has no
    /// greys (section 9.1).
    pub fn of(frame: &Frame) -> Bits {
        let lit = frame
            .rgba()
            .chunks_exact(4)
            .map(|p| {
                let (r, g, b) = (u32::from(p[0]), u32::from(p[1]), u32::from(p[2]));
                (r * 299 + g * 587 + b * 114) / 1000 >= LIT_FROM
            })
            .collect();
        Bits {
            width: frame.width(),
            height: frame.height(),
            lit,
        }
    }

    pub fn get(&self, x: i64, y: i64) -> bool {
        let inside =
            (0..i64::from(self.width)).contains(&x) && (0..i64::from(self.height)).contains(&y);
        inside && self.lit[(y * i64::from(self.width) + x) as usize]
    }

    /// Moved by `(dx, dy)` pixels; what leaves the panel is cut off, the freed edge
    /// is dark.
    pub fn moved(&self, dx: i64, dy: i64) -> Bits {
        let mut out = self.clone();
        for y in 0..i64::from(self.height) {
            for x in 0..i64::from(self.width) {
                out.lit[(y * i64::from(self.width) + x) as usize] = self.get(x - dx, y - dy);
            }
        }
        out
    }

    pub fn is_dark(&self) -> bool {
        !self.lit.contains(&true)
    }

    #[cfg(test)]
    pub fn light(&mut self, x: u32, y: u32) {
        self.lit[(y * self.width + x) as usize] = true;
    }
}

/// The draw of one half of `bits`, `len` bytes long (section 9.2): column after
/// column from the left, each from the top, bit 0 the top pixel of its eight rows.
pub fn draw(panel: &Panel, bits: &Bits, half: Half, len: usize) -> Vec<u8> {
    let mut out = vec![0u8; len];
    out[..HEAD].copy_from_slice(&panel.head(half));
    let per_column = (panel.rows() / 8) as usize;
    let left = i64::from(out[2]);
    for column in 0..STRIP as usize {
        for row in 0..panel.height as usize {
            if bits.get(left + column as i64, row as i64) {
                out[HEAD + column * per_column + row / 8] |= 1 << (row % 8);
            }
        }
    }
    out
}

/// The length of the draw report the interface's report descriptor declares, report
/// id included. `Err` when it can't be this screen's: no feature report 06 that
/// holds a strip, or no output report 06 of 64 bytes (section 3).
pub fn draw_len(panel: &Panel, desc: &[u8]) -> Result<usize, String> {
    let fields = descriptor::parse(desc)?;
    let declared = |kind: Kind| {
        fields
            .iter()
            .filter(|f| f.kind == kind && f.report == REPORT)
            .map(|f| 1 + (f.end() as usize).div_ceil(8))
            .max()
    };
    if declared(Kind::Output) != Some(OUTPUT_LEN) {
        return Err(format!(
            "it declares no output report 06 of {OUTPUT_LEN} bytes (it says {:?})",
            declared(Kind::Output)
        ));
    }
    match declared(Kind::Feature) {
        Some(len) if len >= HEAD + panel.data_len() => Ok(len),
        other => Err(format!(
            "it declares no feature report 06 that holds half a picture (it says {other:?})"
        )),
    }
}
