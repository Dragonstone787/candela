//! Seven-segment value displays: the digit readouts on CPU coolers that show
//! numbers with a few fixed marks (CPU, GPU, °C, °F, %) rather than pictures, such
//! as Thermalright's digital coolers ([`crate::drivers::thermalright_digital`]).
//!
//! Such a display is driven as a built-in hardware monitor
//! ([`crate::device::HwMonitorCaps`]): the user picks each slot's label and value
//! template in the service, which fills them from live signals once a second and
//! hands them to [`crate::LcdDevice::set_hw_monitor_slots`]. So which sensor a
//! display shows, and in which unit, is the user's choice, the same way for every
//! digit display. This module turns the filled-in strings into what such a display
//! can show ([`Reading`]: the sensor family the label names, the number, its unit)
//! and holds the pieces every digit display needs: segment patterns ([`DIGITS`]),
//! whole numbers with dark leading zeros ([`digits`]), colours by level
//! ([`level_colour`]) and values shown in turn ([`Cycle`]).
//!
//! Partly adapted from two MIT-licensed projects (see the NOTICE file of this
//! crate for their licences):
//! - trcc-linux (<https://github.com/farhanlhsn/trcc-linux>, commit 453d00e792,
//!   Copyright (c) 2026 Muhammad Farhan Al Hasan): `trcc_linux/layout.py`
//!   (`DIGIT_SEGMENTS`, and `lit_leds`' 0–999 range with dark leading zeros) and
//!   `trcc_linux/effects.py` (`level_color`, the colour levels of the linked modes).
//! - pa120-lite (<https://github.com/jinting1996/pa120-lite>, commit 73c0674a4b,
//!   Copyright (c) 2026 pa120-lite contributors): `src/main.rs` (`GLYPH`, the
//!   segment bits, and `load_color`, the same levels).

use crate::device::HwSlot;
use candela_core::Rgb;
use std::time::{Duration, Instant};

/// Which family of sensors a slot's label names. Displays with CPU and GPU marks
/// light the one the label starts with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Cpu,
    Gpu,
    Other,
}

impl Source {
    /// From a label such as `"CPU"`, `"cpu temp"` or `"GPU LOAD"`: what it starts with.
    pub fn from_label(label: &str) -> Self {
        let head = label.trim_start().as_bytes();
        let starts = |word: &[u8]| {
            head.get(..word.len())
                .is_some_and(|h| h.eq_ignore_ascii_case(word))
        };
        if starts(b"cpu") {
            Source::Cpu
        } else if starts(b"gpu") {
            Source::Gpu
        } else {
            Source::Other
        }
    }
}

/// A unit a digit display has a mark for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Celsius,
    Fahrenheit,
    Percent,
}

impl Unit {
    /// From the text after a number: `°C`, `℃` or `C`; `°F`, `℉` or `F`; `%`.
    /// Anything else (no unit, `W`, `rpm`) is `None`.
    pub fn parse(text: &str) -> Option<Self> {
        let t = text.trim();
        let t = t.strip_prefix(['°', 'º']).unwrap_or(t).trim_start();
        match t {
            "C" | "c" | "℃" => Some(Unit::Celsius),
            "F" | "f" | "℉" => Some(Unit::Fahrenheit),
            "%" => Some(Unit::Percent),
            _ => None,
        }
    }
}

/// One slot as a digit display shows it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reading {
    pub source: Source,
    /// The number at the start of the value; `None` when there is none, as for a
    /// sensor without a reading (the service shows those as `--`).
    pub value: Option<f64>,
    pub unit: Option<Unit>,
}

impl Reading {
    /// Reads a filled-in slot: the label names the source, the value is a number
    /// followed by its unit, such as `"45.3 °C"`, `"12 %"` or `"-- °C"`.
    pub fn parse(label: &str, value: &str) -> Self {
        let (value, rest) = split_number(value);
        Self {
            source: Source::from_label(label),
            value,
            unit: Unit::parse(rest),
        }
    }

    pub fn from_slot(slot: &HwSlot) -> Self {
        Self::parse(&slot.label, &slot.value)
    }

    /// The value on the scale of [`level_colour`]: temperatures in °C, usage in
    /// percent. `None` for other units and missing values.
    pub fn level(&self) -> Option<f64> {
        let v = self.value?;
        match self.unit? {
            Unit::Celsius | Unit::Percent => Some(v),
            Unit::Fahrenheit => Some((v - 32.0) * 5.0 / 9.0),
        }
    }
}

/// Whether a slot is unused: nothing in its label or value.
pub fn is_blank(slot: &HwSlot) -> bool {
    slot.label.trim().is_empty() && slot.value.trim().is_empty()
}

/// Splits `"45.3 °C"` into the number and the text after it. Without a number
/// (`"-- °C"`) the dashes are skipped so the unit is still found.
fn split_number(s: &str) -> (Option<f64>, &str) {
    let t = s.trim_start();
    let b = t.as_bytes();
    let mut end = usize::from(matches!(b.first(), Some(b'-' | b'+')));
    let digits_from = end;
    while end < b.len() && (b[end].is_ascii_digit() || b[end] == b'.') {
        end += 1;
    }
    let has_digit = b[digits_from..end].iter().any(u8::is_ascii_digit);
    match t[..end].parse::<f64>() {
        Ok(v) if has_digit && v.is_finite() => (Some(v), &t[end..]),
        _ => (
            None,
            t.trim_start_matches(|c: char| c == '-' || c.is_whitespace()),
        ),
    }
}

/// `value` rounded to a whole number within `0..=max`.
pub fn whole(value: f64, max: u32) -> u32 {
    value.round().clamp(0.0, max as f64) as u32
}

/// Segment patterns of the digits 0–9: bit 0 is segment A (top), then B, C, D,
/// E, F clockwise, and bit 6 is G (middle).
pub const DIGITS: [u8; 10] = [
    0b011_1111, // 0: ABCDEF
    0b000_0110, // 1: BC
    0b101_1011, // 2: ABDEG
    0b100_1111, // 3: ABCDG
    0b110_0110, // 4: BCFG
    0b110_1101, // 5: ACDFG
    0b111_1101, // 6: ACDEFG
    0b000_0111, // 7: ABC
    0b111_1111, // 8: ABCDEFG
    0b110_1111, // 9: ABCDFG
];

/// The `count` digits of `value` (kept within what they hold), most significant
/// first. Leading zeros are `None`, dark; the last digit always shows.
pub fn digits(value: u32, count: usize) -> Vec<Option<u8>> {
    let max = 10u32.saturating_pow(count as u32).saturating_sub(1);
    let mut v = value.min(max);
    let mut out = vec![None; count];
    for i in (0..count).rev() {
        out[i] = Some((v % 10) as u8);
        v /= 10;
    }
    for d in out.iter_mut().take(count.saturating_sub(1)) {
        if *d != Some(0) {
            break;
        }
        *d = None;
    }
    out
}

/// The colour of a level (a temperature in °C or a usage in percent), as in
/// Thermalright's linked modes: cyan below 30, green below 50, yellow below 70,
/// orange below 90, red from 90.
pub fn level_colour(level: f64) -> Rgb {
    if level < 30.0 {
        Rgb::new(0, 255, 255)
    } else if level < 50.0 {
        Rgb::new(0, 255, 0)
    } else if level < 70.0 {
        Rgb::new(255, 255, 0)
    } else if level < 90.0 {
        Rgb::new(255, 110, 0)
    } else {
        Rgb::new(255, 0, 0)
    }
}

/// Shows several values in turn on a display that has room for one.
#[derive(Clone, Debug, Default)]
pub struct Cycle {
    index: usize,
    since: Option<Instant>,
}

impl Cycle {
    /// Which of `count` values to show at `now`: the next one once the current one
    /// has been shown for `each`.
    pub fn pick(&mut self, count: usize, each: Duration, now: Instant) -> usize {
        match self.since {
            Some(t) if now.saturating_duration_since(t) < each => {}
            Some(_) => {
                self.index += 1;
                self.since = Some(now);
            }
            None => self.since = Some(now),
        }
        if self.index >= count {
            self.index = 0;
        }
        self.index
    }

    /// Starts again from the first value.
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

// The items from here on are Candela's own, added for DeepCool's displays from
// docs/protocols/deepcool-digital.md; nothing in them is adapted from the projects
// named at the top.

/// What a value measures, for displays that show more than temperatures and usage,
/// such as DeepCool's status displays ([`crate::drivers::deepcool_digital`]): the
/// units of [`Unit`], and power, clock speed and fan speed as Candela's sensors
/// write them (`W`, `MHz`, `RPM`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Measure {
    Celsius,
    Fahrenheit,
    Percent,
    /// Power: `W`.
    Watts,
    /// A clock speed: `MHz`.
    Megahertz,
    /// A fan or pump speed: `RPM` (or `rpm`).
    Rpm,
    /// Memory in use: `GB`.
    Gigabytes,
    /// A drive's speed: `MB/s`.
    MegabytesPerSecond,
}

impl Measure {
    /// From the text after a number: what [`Unit::parse`] reads, then `W`, `MHz`,
    /// `RPM`, `GB` and `MB/s` in any case. Anything else (no unit, `kW`, `GHz`) is
    /// `None`.
    pub fn parse(text: &str) -> Option<Self> {
        if let Some(unit) = Unit::parse(text) {
            return Some(unit.into());
        }
        let t = text.trim();
        [
            ("W", Measure::Watts),
            ("MHz", Measure::Megahertz),
            ("RPM", Measure::Rpm),
            ("GB", Measure::Gigabytes),
            ("MB/s", Measure::MegabytesPerSecond),
        ]
        .into_iter()
        .find(|(name, _)| t.eq_ignore_ascii_case(name))
        .map(|(_, m)| m)
    }
}

impl From<Unit> for Measure {
    fn from(unit: Unit) -> Self {
        match unit {
            Unit::Celsius => Measure::Celsius,
            Unit::Fahrenheit => Measure::Fahrenheit,
            Unit::Percent => Measure::Percent,
        }
    }
}

/// A filled-in value as [`Reading`] reads it, with the units of [`Measure`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Measured {
    /// The number at the start of the value; `None` without one (`"-- °C"`).
    pub value: Option<f64>,
    /// Its unit, if [`Measure`] knows it.
    pub measure: Option<Measure>,
    /// Nothing follows the number: no unit at all, as opposed to one [`Measure`]
    /// doesn't know (`"1.2 GHz"`).
    pub bare: bool,
}

impl Measured {
    /// Reads a value such as `"45 °C"`, `"120 W"`, `"4725 MHz"` or `"-- RPM"`.
    pub fn parse(value: &str) -> Self {
        let (value, rest) = split_number(value);
        Self {
            value,
            measure: Measure::parse(rest),
            bare: rest.trim().is_empty(),
        }
    }

    /// Whether the value is a temperature (°C or °F).
    pub fn is_temperature(&self) -> bool {
        matches!(self.measure, Some(Measure::Celsius | Measure::Fahrenheit))
    }

    /// The number as a temperature in °F (`fahrenheit`) or °C, converted from the
    /// unit it is in; a bare number counts as °C, the unit of Candela's sensors.
    /// `None` without a number, and for anything that isn't a temperature.
    pub fn temperature(&self, fahrenheit: bool) -> Option<f64> {
        let v = self.value?;
        let celsius = match self.measure {
            Some(Measure::Celsius) => true,
            Some(Measure::Fahrenheit) => false,
            None if self.bare => true,
            _ => return None,
        };
        Some(match (celsius, fahrenheit) {
            (true, false) | (false, true) => v,
            (true, true) => to_fahrenheit(v),
            (false, false) => to_celsius(v),
        })
    }

    /// The number, when the value is in `measure` or is a bare number.
    pub fn of(&self, measure: Measure) -> Option<f64> {
        self.value
            .filter(|_| self.bare || self.measure == Some(measure))
    }
}

/// A temperature in °C as °F.
pub fn to_fahrenheit(celsius: f64) -> f64 {
    celsius * 9.0 / 5.0 + 32.0
}

/// A temperature in °F as °C.
pub fn to_celsius(fahrenheit: f64) -> f64 {
    (fahrenheit - 32.0) * 5.0 / 9.0
}

/// The middle bar alone, segment G: a dash, for a value without a reading.
pub const DASH: u8 = 0b100_0000;

/// A segment pattern ([`DIGITS`], [`DASH`]) drawn as dots in a box `width` dots
/// wide and `height` high, for dot-matrix displays that show numbers in Candela's
/// own digits: each segment is a line of dots along its side of the box, sharing
/// the corners, with the middle bar in row `(height - 1) / 2`. Rows from the top,
/// `true` for a lit dot. A box smaller than 3 × 3 stays dark.
pub fn segment_dots(pattern: u8, width: usize, height: usize) -> Vec<Vec<bool>> {
    let mut dots = vec![vec![false; width]; height];
    if width < 3 || height < 3 {
        return dots;
    }
    let (right, bottom, middle) = (width - 1, height - 1, (height - 1) / 2);
    let lit = |segment: u8| pattern & (1 << segment) != 0;
    for (y, row) in dots.iter_mut().enumerate() {
        let (upper, lower) = (y <= middle, y >= middle);
        for (x, dot) in row.iter_mut().enumerate() {
            *dot = (lit(0) && y == 0)
                || (lit(1) && x == right && upper)
                || (lit(2) && x == right && lower)
                || (lit(3) && y == bottom)
                || (lit(4) && x == 0 && lower)
                || (lit(5) && x == 0 && upper)
                || (lit(6) && y == middle);
        }
    }
    dots
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_name_the_source() {
        assert_eq!(Source::from_label("CPU"), Source::Cpu);
        assert_eq!(Source::from_label(" cpu temp"), Source::Cpu);
        assert_eq!(Source::from_label("GPU LOAD"), Source::Gpu);
        assert_eq!(Source::from_label("MEMORY"), Source::Other);
        assert_eq!(Source::from_label("CP"), Source::Other);
        assert_eq!(Source::from_label("Ü"), Source::Other);
        assert_eq!(Source::from_label(""), Source::Other);
    }

    #[test]
    fn values_split_into_number_and_unit() {
        let r = Reading::parse("CPU", "45.3 °C");
        assert_eq!(
            (r.source, r.value, r.unit),
            (Source::Cpu, Some(45.3), Some(Unit::Celsius))
        );
        assert_eq!(Reading::parse("", "12 %").unit, Some(Unit::Percent));
        assert_eq!(Reading::parse("", "12%").value, Some(12.0));
        assert_eq!(Reading::parse("", "113 °F").unit, Some(Unit::Fahrenheit));
        assert_eq!(Reading::parse("", "40℃").unit, Some(Unit::Celsius));
        assert_eq!(Reading::parse("", "-5 C").value, Some(-5.0));
        assert_eq!(Reading::parse("", "250 W").unit, None);
        assert_eq!(Reading::parse("", "1200").unit, None);
        // A sensor without a reading: no number, the unit still counts.
        let r = Reading::parse("GPU", "-- °C");
        assert_eq!((r.value, r.unit), (None, Some(Unit::Celsius)));
        assert_eq!(Reading::parse("", "").value, None);
        assert_eq!(Reading::parse("", "-").value, None);
        assert_eq!(Reading::parse("", "1.2.3 %").value, None);
        assert!(is_blank(&HwSlot::new(" ", "")));
        assert!(!is_blank(&HwSlot::new("", "--")));
    }

    #[test]
    fn levels_are_in_celsius_or_percent() {
        assert_eq!(Reading::parse("", "45 °C").level(), Some(45.0));
        assert_eq!(Reading::parse("", "212 °F").level(), Some(100.0));
        assert_eq!(Reading::parse("", "80 %").level(), Some(80.0));
        assert_eq!(Reading::parse("", "250 W").level(), None);
        assert_eq!(Reading::parse("", "-- %").level(), None);
        assert_eq!(level_colour(29.9), Rgb::new(0, 255, 255));
        assert_eq!(level_colour(30.0), Rgb::new(0, 255, 0));
        assert_eq!(level_colour(50.0), Rgb::new(255, 255, 0));
        assert_eq!(level_colour(70.0), Rgb::new(255, 110, 0));
        assert_eq!(level_colour(90.0), Rgb::new(255, 0, 0));
    }

    #[test]
    fn digits_blank_leading_zeros_like_the_source() {
        // trcc-linux's cases: 0, 7, 42, 100, 999 and out of range.
        assert_eq!(digits(0, 3), [None, None, Some(0)]);
        assert_eq!(digits(7, 3), [None, None, Some(7)]);
        assert_eq!(digits(42, 3), [None, Some(4), Some(2)]);
        assert_eq!(digits(100, 3), [Some(1), Some(0), Some(0)]);
        assert_eq!(digits(999, 3), [Some(9), Some(9), Some(9)]);
        assert_eq!(digits(1234, 3), [Some(9), Some(9), Some(9)]);
        assert_eq!(digits(5, 2), [None, Some(5)]);
        assert_eq!(whole(45.5, 999), 46);
        assert_eq!(whole(-3.0, 999), 0);
        assert_eq!(whole(1500.0, 999), 999);
        // The segment bits are trcc-linux's segment letters.
        let letters = [
            "ABCDEF", "BC", "ABDEG", "ABCDG", "BCFG", "ACDFG", "ACDEFG", "ABC", "ABCDEFG", "ABCDFG",
        ];
        for (bits, word) in DIGITS.iter().zip(letters) {
            let from_letters = word.bytes().fold(0u8, |acc, c| acc | 1 << (c - b'A'));
            assert_eq!(*bits, from_letters, "{word}");
        }
    }

    #[test]
    fn a_cycle_moves_on_after_its_time() {
        let t0 = Instant::now();
        let s = Duration::from_secs(1);
        let mut c = Cycle::default();
        let picks: Vec<usize> = (0..7).map(|i| c.pick(3, 2 * s, t0 + i * s)).collect();
        assert_eq!(picks, [0, 0, 1, 1, 2, 2, 0]);
        // Fewer values than before: back to the first.
        assert_eq!(c.pick(1, 2 * s, t0 + 8 * s), 0);
        assert_eq!(c.pick(0, 2 * s, t0 + 9 * s), 0);
        c.reset();
        assert_eq!(c.pick(2, 2 * s, t0 + 10 * s), 0);
    }

    #[test]
    fn power_clock_and_fan_speed_are_read_too() {
        let m = |v: &str| Measured::parse(v);
        assert_eq!(
            m("120 W"),
            Measured {
                value: Some(120.0),
                measure: Some(Measure::Watts),
                bare: false
            }
        );
        assert_eq!(m("4725 MHz").measure, Some(Measure::Megahertz));
        assert_eq!(m("4725mhz").value, Some(4725.0));
        assert_eq!(m("982 RPM").measure, Some(Measure::Rpm));
        assert_eq!(m("982 rpm").measure, Some(Measure::Rpm));
        // What Unit reads, Measure reads the same.
        assert_eq!(m("45.5 °C").measure, Some(Measure::Celsius));
        assert_eq!(m("113 °F").measure, Some(Measure::Fahrenheit));
        assert_eq!(m("12 %").measure, Some(Measure::Percent));
        for (text, unit) in [
            ("C", Unit::Celsius),
            ("℉", Unit::Fahrenheit),
            ("%", Unit::Percent),
        ] {
            assert_eq!(Measure::parse(text), Some(Measure::from(unit)));
        }
        // No unit, or one these displays don't know.
        assert_eq!((m("1.2 GHz").measure, m("1.2 GHz").bare), (None, false));
        assert_eq!((m("0.5 kW").measure, m("0.5 kW").bare), (None, false));
        assert_eq!((m("1200").measure, m("1200 ").bare), (None, true));
        let gone = m("-- RPM");
        assert_eq!((gone.value, gone.measure), (None, Some(Measure::Rpm)));
        // A value in its own measure or a bare number counts; another doesn't.
        assert_eq!(m("120 W").of(Measure::Watts), Some(120.0));
        assert_eq!(m("120").of(Measure::Watts), Some(120.0));
        assert_eq!(m("120 %").of(Measure::Watts), None);
        assert_eq!(m("1.2 GHz").of(Measure::Megahertz), None);
        assert_eq!(m("-- W").of(Measure::Watts), None);
    }

    #[test]
    fn temperatures_convert_between_celsius_and_fahrenheit() {
        let m = |v: &str| Measured::parse(v);
        assert_eq!(m("40 °C").temperature(true), Some(104.0));
        assert_eq!(m("40 °C").temperature(false), Some(40.0));
        assert_eq!(m("194 °F").temperature(false), Some(90.0));
        assert_eq!(m("194 °F").temperature(true), Some(194.0));
        // Candela's sensors are in °C: a bare number is one.
        assert_eq!(m("50").temperature(true), Some(122.0));
        assert!(m("50 °C").is_temperature() && m("50 °F").is_temperature());
        assert!(!m("50").is_temperature() && !m("50 %").is_temperature());
        assert_eq!(m("50 %").temperature(false), None);
        assert_eq!(m("50 kW").temperature(false), None);
        assert_eq!(m("-- °C").temperature(false), None);
        assert_eq!(to_fahrenheit(-40.0), -40.0);
        assert_eq!(to_celsius(212.0), 100.0);
    }

    #[test]
    fn segments_draw_as_dots() {
        let picture = |pattern: u8| -> Vec<String> {
            segment_dots(pattern, 4, 5)
                .iter()
                .map(|row| row.iter().map(|&on| if on { '#' } else { '.' }).collect())
                .collect()
        };
        assert_eq!(picture(DIGITS[0]), ["####", "#..#", "#..#", "#..#", "####"]);
        assert_eq!(picture(DIGITS[1]), ["...#", "...#", "...#", "...#", "...#"]);
        assert_eq!(picture(DIGITS[2]), ["####", "...#", "####", "#...", "####"]);
        assert_eq!(picture(DIGITS[4]), ["#..#", "#..#", "####", "...#", "...#"]);
        assert_eq!(picture(DIGITS[7]), ["####", "...#", "...#", "...#", "...#"]);
        assert_eq!(picture(DASH), ["....", "....", "####", "....", "...."]);
        // Too small to draw: dark.
        assert!(
            segment_dots(DIGITS[8], 2, 5)
                .iter()
                .flatten()
                .all(|&on| !on)
        );
        assert_eq!(segment_dots(DIGITS[8], 2, 5).len(), 5);
    }
}
