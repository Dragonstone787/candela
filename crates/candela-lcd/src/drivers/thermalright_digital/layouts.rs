//! The first two LED maps of Thermalright's digital displays, and how values
//! light them; the other eleven are in [`super::maps`]. A model id from the handshake
//! picks the map ([`Panel::of_model`]).
//!
//! - 30 LEDs, model ids 1–3 (Frozen Horizon Digital, Frozen Magic Digital,
//!   Assassin X 120 R Digital): one three-digit number. In wire order: logo 0–1, CPU mark 2–3, GPU mark
//!   4–5, °C 6, °F 7, % 8, then three digits starting at 9, 16 and 23, each with
//!   its segments A–G in turn. The logo is always lit, the CPU or GPU mark names
//!   the value and one unit mark its unit; without a number the digits stay dark.
//!   From trcc-linux (<https://github.com/farhanlhsn/trcc-linux>, commit
//!   453d00e792, MIT, Copyright (c) 2026 Muhammad Farhan Al Hasan):
//!   `trcc_linux/layout.py` (LED indices and `lit_leds`).
//! - 84 LEDs, model ids 16–31 (Peerless Assassin 120 Digital, 23 RK120 Digital): four
//!   fields at once, CPU temperature (three digits and its mark), CPU usage (two
//!   digits, a "1" for 100–199 and its mark), GPU temperature and GPU usage, with
//!   a CPU and a GPU label. A field without a number is dark, and a label lights
//!   when either field of its row shows one. The LED numbers below are the
//!   display's logical ones; it takes them in the order of [`REMAP_84`].
//!   Logical LEDs 5 and 8, which pa120-lite leaves dark, are the °F marks, and model
//!   23 uses this map unchanged (`docs/protocols/thermalright.md`, section 9). From
//!   pa120-lite (<https://github.com/jinting1996/pa120-lite>, commit 73c0674a4b,
//!   MIT, Copyright (c) 2026 pa120-lite contributors): `src/main.rs` (`REMAP`,
//!   `CPU_TEMP`, `CPU_LOAD`, `GPU_TEMP`, `GPU_LOAD`, `render`, `paint3`,
//!   `paint_pct`).
//!
//! See the NOTICE file of this crate for the licences. Unlike the sources, a mark
//! for a unit lights only when the value has that unit (the user picks the
//! values), and with [`Paint::by_value`] each value takes the colour of its own
//! level rather than of the CPU's temperature (TRCC) or each row's usage
//! (pa120-lite).

use super::maps::Map;
use crate::segment::{self, Reading, Source, Unit};
use candela_core::Rgb;

/// An LED map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Leds30,
    Leds84,
    /// One of the displays in [`super::maps`].
    Other(Map),
}

impl Panel {
    /// The map of a model id (section 2.2 of the description); `None` for a number
    /// that isn't in its table.
    pub fn of_model(model: u8) -> Option<Self> {
        Some(match model {
            1..=3 => Panel::Leds30,
            16..=31 => Panel::Leds84,
            32 => Panel::Other(Map::Ak120),
            48 | 49 => Panel::Other(Map::Lf8),
            80 => Panel::Other(Map::Lf12),
            96 => Panel::Other(Map::Lf10),
            112 => Panel::Other(Map::Lc2),
            128 => Panel::Other(Map::Lc1),
            129 => Panel::Other(Map::Lf11),
            144 => Panel::Other(Map::Lf15),
            160 => Panel::Other(Map::Lf13),
            176 => Panel::Other(Map::Lf25),
            208 => Panel::Other(Map::Cz1),
            _ => return None,
        })
    }

    pub fn leds(self) -> usize {
        match self {
            Panel::Leds30 => 30,
            Panel::Leds84 => 84,
            Panel::Other(map) => map.leds(),
        }
    }
}

/// How lit LEDs are coloured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Paint {
    /// Each value in the colour of its level ([`segment::level_colour`]); values
    /// without a level (other units) take [`Paint::colour`].
    pub by_value: bool,
    pub colour: Rgb,
}

impl Paint {
    pub fn of(&self, r: &Reading) -> Rgb {
        match r.level() {
            Some(level) if self.by_value => segment::level_colour(level),
            _ => self.colour,
        }
    }
}

/// Lights the segments of `digit` on the seven LEDs from `first` (A to G).
fn light_digit(leds: &mut [Rgb], first: usize, digit: u8, colour: Rgb) {
    let bits = segment::DIGITS[usize::from(digit)];
    for seg in 0..7 {
        if bits & (1 << seg) != 0 {
            leds[first + seg] = colour;
        }
    }
}

pub(super) fn light_number(leds: &mut [Rgb], firsts: &[usize], digits: Vec<Option<u8>>, colour: Rgb) {
    for (&first, d) in firsts.iter().zip(digits) {
        if let Some(d) = d {
            light_digit(leds, first, d, colour);
        }
    }
}

mod leds30 {
    pub const LOGO: [usize; 2] = [0, 1];
    pub const CPU: [usize; 2] = [2, 3];
    pub const GPU: [usize; 2] = [4, 5];
    pub const CELSIUS: usize = 6;
    pub const FAHRENHEIT: usize = 7;
    pub const PERCENT: usize = 8;
    pub const DIGITS: [usize; 3] = [9, 16, 23];
}

/// The 30-LED display showing `reading` (`None`: the logo only), one colour per
/// LED in wire order, black for dark LEDs.
pub fn draw_30(reading: Option<&Reading>, paint: &Paint) -> Vec<Rgb> {
    use leds30::*;
    let mut leds = vec![Rgb::BLACK; Panel::Leds30.leds()];
    let colour = reading.map_or(paint.colour, |r| paint.of(r));
    let mut lit: Vec<usize> = LOGO.to_vec();
    if let Some(r) = reading {
        match r.source {
            Source::Cpu => lit.extend(CPU),
            Source::Gpu => lit.extend(GPU),
            Source::Other => {}
        }
        lit.extend(match r.unit {
            Some(Unit::Celsius) => Some(CELSIUS),
            Some(Unit::Fahrenheit) => Some(FAHRENHEIT),
            Some(Unit::Percent) => Some(PERCENT),
            None => None,
        });
        if let Some(v) = r.value {
            light_number(
                &mut leds,
                &DIGITS,
                segment::digits(segment::whole(v, 999), 3),
                colour,
            );
        }
    }
    for i in lit {
        leds[i] = colour;
    }
    leds
}

/// Wire LED `i` of the 84-LED display shows logical LED `REMAP_84[i]`.
pub const REMAP_84: [u8; 84] = [
    1, 0, 15, 10, 11, 16, 14, 13, 12, 22, 17, 18, 23, 21, 20, 19, 29, 24, 25, 30, 28, 27, 26, 4, 5,
    81, 80, 36, 31, 32, 37, 35, 34, 33, 43, 38, 39, 44, 42, 41, 40, 6, 9, 75, 76, 77, 79, 74, 73,
    78, 68, 69, 70, 72, 67, 66, 71, 82, 83, 7, 8, 61, 62, 63, 65, 60, 59, 64, 54, 55, 56, 58, 53,
    52, 57, 47, 48, 49, 51, 46, 45, 50, 2, 3,
];

/// One row of the 84-LED display, in logical LEDs.
struct Row {
    label: [usize; 2],
    temp_mark: usize,
    fahrenheit_mark: usize,
    usage_mark: usize,
    /// First LED (segment A) of each temperature digit.
    temp: [usize; 3],
    /// First LED of each usage digit.
    usage: [usize; 2],
    /// The "1" in front of the usage digits, for 100–199.
    hundred: [usize; 2],
}

const ROWS: [Row; 2] = [
    Row {
        label: [0, 1],
        temp_mark: 4,
        fahrenheit_mark: 5,
        usage_mark: 6,
        temp: [10, 17, 24],
        usage: [31, 38],
        hundred: [80, 81],
    },
    Row {
        label: [2, 3],
        temp_mark: 7,
        fahrenheit_mark: 8,
        usage_mark: 9,
        temp: [45, 52, 59],
        usage: [66, 73],
        hundred: [82, 83],
    },
];

/// The 84-LED display, one colour per LED in wire order: `fields` are the CPU
/// temperature, CPU usage, GPU temperature and GPU usage; `None` or a reading
/// without a number leaves a field dark.
pub fn draw_84(fields: &[Option<Reading>; 4], paint: &Paint) -> Vec<Rgb> {
    let mut logical = [Rgb::BLACK; 84];
    for (row, pair) in ROWS.iter().zip(fields.chunks(2)) {
        let shown = |f: Option<Reading>| f.and_then(|r| r.value.map(|v| (r, v)));
        let (temp, usage) = (shown(pair[0]), shown(pair[1]));
        if let Some((r, _)) = temp.or(usage) {
            for i in row.label {
                logical[i] = paint.of(&r);
            }
        }
        if let Some((r, v)) = temp {
            let c = paint.of(&r);
            if r.unit == Some(Unit::Celsius) {
                logical[row.temp_mark] = c;
            }
            if r.unit == Some(Unit::Fahrenheit) {
                logical[row.fahrenheit_mark] = c;
            }
            light_number(
                &mut logical,
                &row.temp,
                segment::digits(segment::whole(v, 999), 3),
                c,
            );
        }
        if let Some((r, v)) = usage {
            let c = paint.of(&r);
            if r.unit == Some(Unit::Percent) {
                logical[row.usage_mark] = c;
            }
            let v = segment::whole(v, 199);
            let digits = if v >= 100 {
                for i in row.hundred {
                    logical[i] = c;
                }
                vec![Some(((v - 100) / 10) as u8), Some(((v - 100) % 10) as u8)]
            } else {
                segment::digits(v, 2)
            };
            light_number(&mut logical, &row.usage, digits, c);
        }
    }
    REMAP_84.iter().map(|&l| logical[usize::from(l)]).collect()
}
