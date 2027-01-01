//! The LED maps of the displays that came after the first two ([`super::layouts`]):
//! AK120, LC1, LC2, LF8, LF10, LF11, LF12, LF13, LF15, LF25 and CZ1, and how values
//! light them. Built from `docs/protocols/thermalright.md`, section 9, which gives
//! the segments of each digit, the marks and the wire order; nothing here is
//! adapted from another project. Untested on real hardware.
//!
//! Each display is drawn on its logical LEDs and then put in wire order
//! ([`Panel::wire`]), where one logical LED can stand for several real ones.
//! Segments A to G of a digit are seven logical LEDs in a row.
//!
//! Where the decoration LEDs of LF10, LF12, LF13, LF15 and LF25 sit isn't known,
//! only their order: they are one zone in one colour, that of the first value shown
//! (the last 38 of the LF15 at half brightness, as the maker's program has them).

use super::layouts::{Paint, light_number};
use crate::device::HwSlot;
use crate::segment::{self, Measure, Measured, Reading, Source};
use candela_core::Rgb;

/// The further displays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Map {
    Ak120,
    Lc1,
    Lc2,
    Lf8,
    Lf10,
    Lf11,
    Lf12,
    Lf13,
    Lf15,
    Lf25,
    Cz1,
}

/// One value to show.
#[derive(Clone, Copy, Debug)]
pub struct Shown {
    reading: Reading,
    measure: Option<Measure>,
}

impl Shown {
    pub fn from_slot(slot: &HwSlot) -> Self {
        Self {
            reading: Reading::from_slot(slot),
            measure: Measured::parse(&slot.value).measure,
        }
    }

    /// The number, whole and at most `max`.
    fn whole(&self, max: u32) -> Option<u32> {
        self.reading.value.map(|v| segment::whole(v, max))
    }

    fn is(&self, measure: Measure) -> bool {
        self.measure == Some(measure)
    }

    fn is_temperature(&self) -> bool {
        self.is(Measure::Celsius) || self.is(Measure::Fahrenheit)
    }
}

/// AK120.
const AK120: [u8; 64] = [
    1, 22, 23, 24, 26, 21, 20, 25, 14, 0, 13, 18, 19, 15, 16, 17, 7, 6, 11, 12, 8, 9, 10, 32, 27,
    28, 33, 31, 30, 29, 39, 34, 35, 40, 38, 37, 36, 46, 41, 42, 47, 45, 44, 43, 2, 3, 4, 57, 58,
    59, 61, 56, 55, 60, 50, 5, 51, 52, 54, 49, 48, 53, 62, 63,
];

const LC1: [u8; 31] = [
    2, 1, 26, 27, 28, 30, 25, 24, 0, 29, 19, 20, 21, 23, 18, 17, 22, 12, 13, 14, 16, 11, 10, 15, 5,
    6, 7, 9, 4, 3, 8,
];

const LC2: [u8; 63] = [
    60, 59, 58, 57, 56, 55, 54, 53, 52, 36, 31, 32, 37, 35, 34, 33, 2, 2, 2, 43, 38, 39, 44, 42,
    41, 40, 50, 45, 46, 51, 49, 48, 47, 26, 27, 28, 30, 25, 24, 29, 19, 20, 21, 23, 18, 17, 22, 0,
    1, 12, 13, 14, 16, 11, 10, 15, 5, 6, 7, 9, 4, 3, 8,
];

const LF8: [u8; 93] = [
    6, 86, 87, 88, 90, 85, 84, 89, 79, 80, 81, 83, 78, 77, 82, 91, 5, 72, 73, 74, 76, 71, 70, 75,
    65, 66, 67, 69, 64, 63, 68, 58, 59, 60, 62, 57, 56, 61, 51, 52, 53, 55, 50, 49, 54, 11, 10, 9,
    13, 12, 7, 0, 8, 18, 17, 16, 20, 19, 14, 1, 15, 25, 24, 23, 27, 26, 21, 22, 3, 2, 32, 31, 30,
    34, 33, 28, 29, 39, 38, 37, 41, 40, 35, 36, 46, 45, 44, 48, 47, 42, 43, 4, 92,
];

const LF10: [u8; 146] = [
    115, 114, 113, 112, 111, 110, 110, 111, 112, 113, 114, 115, 103, 102, 101, 100, 99, 98, 97, 96,
    95, 94, 93, 92, 91, 90, 89, 88, 87, 86, 85, 84, 104, 105, 106, 107, 108, 109, 0, 0, 17, 6, 7,
    7, 8, 9, 10, 18, 18, 16, 15, 14, 13, 13, 12, 11, 28, 27, 26, 26, 25, 24, 23, 31, 31, 29, 30,
    19, 20, 20, 21, 22, 43, 32, 33, 33, 34, 35, 36, 44, 44, 42, 41, 40, 39, 39, 38, 37, 2, 2, 1, 1,
    3, 3, 56, 45, 46, 46, 47, 48, 49, 57, 57, 55, 54, 53, 52, 52, 51, 50, 67, 66, 65, 65, 64, 63,
    62, 70, 70, 68, 69, 58, 59, 59, 60, 61, 82, 71, 72, 72, 73, 74, 75, 83, 83, 81, 80, 79, 78, 78,
    77, 76, 5, 5, 4, 4,
];

const LF11: [u8; 38] = [
    2, 1, 33, 34, 35, 37, 32, 31, 0, 36, 26, 27, 28, 30, 25, 24, 29, 19, 20, 21, 23, 18, 17, 22,
    12, 13, 14, 16, 11, 10, 15, 5, 6, 7, 9, 4, 3, 8,
];

/// Without the last 24: decoration 93 to 104, each twice.
const LF12: [u8; 117] = [
    119, 120, 121, 122, 123, 122, 121, 120, 119, 6, 6, 86, 87, 88, 90, 85, 84, 89, 79, 80, 81, 83,
    78, 77, 82, 92, 91, 5, 72, 73, 74, 76, 71, 70, 75, 65, 66, 67, 69, 64, 63, 68, 58, 59, 60, 62,
    57, 56, 61, 51, 52, 53, 55, 50, 49, 54, 105, 106, 107, 108, 109, 110, 111, 112, 113, 114, 115,
    116, 117, 118, 4, 44, 45, 46, 48, 43, 42, 47, 37, 38, 39, 41, 36, 35, 40, 30, 31, 32, 34, 29,
    28, 33, 2, 3, 23, 24, 25, 27, 22, 21, 1, 26, 16, 17, 18, 20, 15, 14, 19, 9, 10, 11, 13, 8, 7,
    12, 0,
];

/// LF15 up to its first twelve decoration LEDs (93 to 104), and between those and
/// the last 38 (105 to 142).
const LF15_FIRST: [u8; 47] = [
    6, 86, 87, 88, 90, 85, 84, 89, 79, 80, 81, 83, 78, 77, 82, 91, 92, 5, 5, 72, 73, 74, 76, 71,
    70, 75, 65, 66, 67, 69, 64, 63, 68, 58, 59, 60, 62, 57, 56, 61, 51, 52, 53, 55, 50, 49, 54,
];
const LF15_SECOND: [u8; 49] = [
    4, 44, 45, 46, 48, 43, 42, 47, 37, 38, 39, 41, 36, 35, 40, 30, 31, 32, 34, 29, 28, 33, 2, 3,
    23, 24, 25, 27, 22, 21, 26, 16, 17, 18, 20, 15, 14, 19, 9, 10, 11, 13, 8, 7, 12, 1, 0, 0, 1,
];

/// Without the 77 decoration LEDs at the end.
const LF25: [u8; 93] = [
    4, 43, 42, 47, 48, 44, 45, 46, 36, 35, 40, 41, 37, 38, 39, 29, 28, 33, 34, 30, 31, 32, 3, 2,
    22, 21, 26, 27, 23, 24, 25, 15, 1, 14, 19, 20, 16, 17, 18, 8, 0, 7, 12, 13, 9, 10, 11, 54, 49,
    50, 55, 53, 52, 51, 61, 56, 57, 62, 60, 59, 58, 68, 63, 64, 69, 67, 66, 65, 75, 70, 71, 76, 74,
    73, 72, 5, 92, 91, 82, 77, 78, 83, 81, 80, 79, 89, 84, 85, 90, 88, 87, 86, 6,
];

/// The first decoration LED of LF12, LF15 and LF25, behind LF8's 93.
const DECORATION: usize = 93;
/// LF15: from here on the decoration is half as bright.
const LF15_DIM: usize = 105;

/// The LEDs of a display that shows one processor at a time.
struct Processor {
    celsius: usize,
    fahrenheit: usize,
    watts: usize,
    percent: usize,
    temperature: [usize; 3],
    power: [usize; 3],
    /// The clock speed's mark and digits, on those that have one.
    clock: Option<(usize, [usize; 4])>,
    usage: [usize; 2],
    /// The "1" in front of the usage, for 100 to 199 %.
    hundred: [usize; 2],
    marks: [usize; 2],
}

const AK120_LEDS: Processor = Processor {
    marks: [0, 5],
    watts: 1,
    celsius: 2,
    fahrenheit: 3,
    percent: 4,
    power: [6, 13, 20],
    temperature: [27, 34, 41],
    clock: None,
    usage: [48, 55],
    hundred: [62, 63],
};

const LF8_LEDS: Processor = Processor {
    marks: [0, 1],
    celsius: 2,
    fahrenheit: 3,
    watts: 4,
    percent: 6,
    temperature: [7, 14, 21],
    power: [28, 35, 42],
    clock: Some((5, [49, 56, 63, 70])),
    usage: [77, 84],
    hundred: [91, 92],
};

/// LF10: the marks (processor, °C, °F) and digits of the CPU's and the GPU's row.
const LF10_ROWS: [([usize; 3], [usize; 3]); 2] =
    [([0, 1, 2], [6, 19, 32]), ([3, 4, 5], [45, 58, 71])];
const LF10_DECORATION: std::ops::Range<usize> = 84..116;

/// LF10: which of a digit's thirteen segments a figure leaves dark, or lights.
fn thirteen(figure: u8) -> [bool; 13] {
    let but = |dark: &[usize]| std::array::from_fn(|i| !dark.contains(&(i + 1)));
    let only = |lit: &[usize]| std::array::from_fn(|i| lit.contains(&(i + 1)));
    match figure {
        0 => but(&[7, 13]),
        1 => only(&[3, 4, 5, 6, 7]),
        2 => but(&[6, 12]),
        3 => but(&[10, 12]),
        4 => only(&[1, 3, 4, 5, 6, 7, 11, 12, 13]),
        5 => only(&[1, 2, 3, 5, 6, 7, 8, 9, 11, 12, 13]),
        6 => but(&[4]),
        7 => only(&[1, 2, 3, 4, 5, 6, 7]),
        8 => but(&[]),
        _ => but(&[10]),
    }
}

/// The letters LC1 shows in its last digit behind a temperature (segments A to G).
const LETTER_C: u8 = 0b011_1001;
const LETTER_F: u8 = 0b111_0001;

/// The clock on LC2.
mod lc2 {
    pub const COLON: [usize; 2] = [0, 1];
    pub const SEPARATOR: usize = 2;
    pub const TIME: [usize; 4] = [3, 10, 17, 24];
    pub const MONTH_TENS: [usize; 2] = [52, 53];
    pub const MONTH: usize = 31;
    pub const DAY: [usize; 2] = [38, 45];
    pub const WEEKDAYS: usize = 54;
}

impl Map {
    pub const ALL: [Map; 11] = [
        Map::Ak120,
        Map::Lc1,
        Map::Lc2,
        Map::Lf8,
        Map::Lf10,
        Map::Lf11,
        Map::Lf12,
        Map::Lf13,
        Map::Lf15,
        Map::Lf25,
        Map::Cz1,
    ];

    /// The logical LED each colour of a message shows, from the first.
    pub fn wire(self) -> Vec<u8> {
        let twice = |from: u8, to: u8| (from..=to).flat_map(|l| [l, l]);
        match self {
            Map::Ak120 => AK120.to_vec(),
            Map::Lc1 => LC1.to_vec(),
            Map::Lc2 => LC2.to_vec(),
            Map::Lf8 => LF8.to_vec(),
            Map::Lf10 => LF10.to_vec(),
            Map::Lf11 => LF11.to_vec(),
            Map::Lf12 => LF12.into_iter().chain(twice(93, 104)).collect(),
            Map::Lf13 => (0..62).collect(),
            Map::Lf15 => LF15_FIRST
                .into_iter()
                .chain(93..=104)
                .chain(LF15_SECOND)
                .chain(105..=142)
                .collect(),
            Map::Lf25 => LF25
                .into_iter()
                .chain((93..=96).rev())
                .chain((97..=169).rev())
                .collect(),
            Map::Cz1 => {
                // Three LEDs a segment, the second digit first, both in the order
                // C, D, E, G, B, A, F; then two for each mark, and the border.
                let digit = |first: u8| {
                    [2, 3, 4, 6, 1, 0, 5]
                        .into_iter()
                        .flat_map(move |s| [first + s; 3])
                };
                digit(11)
                    .chain(digit(4))
                    .chain([0, 0, 1, 1, 3, 3, 2, 2])
                    .chain([18; 16])
                    .collect()
            }
        }
    }

    /// Colours in a message.
    pub fn leds(self) -> usize {
        match self {
            Map::Ak120 => 64,
            Map::Lc1 => 31,
            Map::Lc2 => 63,
            Map::Lf8 => 93,
            Map::Lf10 | Map::Lf15 => 146,
            Map::Lf11 => 38,
            Map::Lf12 => 141,
            Map::Lf13 => 62,
            Map::Lf25 => 170,
            Map::Cz1 => 66,
        }
    }

    /// The display showing `slots` (blank ones left out by the caller as `None`),
    /// one colour per LED in wire order.
    pub fn draw(self, slots: &[Option<HwSlot>], paint: &Paint) -> Vec<Rgb> {
        let mut leds = [Rgb::BLACK; 256];
        let shown: Vec<Option<Shown>> = slots
            .iter()
            .map(|s| s.as_ref().map(Shown::from_slot))
            .collect();
        let at = |i: usize| shown.get(i).copied().flatten();
        // The colour of what belongs to no value: that of the first one shown.
        let zone = shown
            .iter()
            .flatten()
            .find(|s| s.reading.value.is_some())
            .map_or(paint.colour, |s| paint.of(&s.reading));
        match self {
            Map::Ak120 => draw_processor(&mut leds, &AK120_LEDS, at, paint),
            Map::Lf8 | Map::Lf12 | Map::Lf15 | Map::Lf25 => {
                draw_processor(&mut leds, &LF8_LEDS, at, paint);
                if self != Map::Lf8 {
                    leds[DECORATION..].fill(zone);
                }
                if self == Map::Lf15 {
                    leds[LF15_DIM..].fill(Rgb::new(zone.r / 2, zone.g / 2, zone.b / 2));
                }
            }
            Map::Lf10 => {
                leds[LF10_DECORATION].fill(zone);
                for (row, (marks, digits)) in LF10_ROWS.iter().enumerate() {
                    if let Some(s) = at(row) {
                        draw_lf10_row(&mut leds, *marks, *digits, &s, paint);
                    }
                }
            }
            Map::Lc1 => {
                if let Some(s) = at(0) {
                    draw_lc1(&mut leds, &s, paint);
                }
            }
            Map::Lf11 => {
                if let Some(s) = at(0) {
                    draw_lf11(&mut leds, &s, paint);
                }
            }
            Map::Cz1 => {
                leds[18] = zone;
                if let Some(s) = at(0) {
                    draw_cz1(&mut leds, &s, paint);
                }
            }
            Map::Lf13 => leds.fill(zone),
            Map::Lc2 => {
                let text = |i: usize| slots.get(i).and_then(|s| s.as_ref()).map(|s| &*s.value);
                draw_lc2(&mut leds, text(0), text(1), paint.colour);
            }
        }
        self.wire()
            .into_iter()
            .map(|l| leds[usize::from(l)])
            .collect()
    }
}

/// Temperature, power, clock speed (where there is one) and usage, in this order,
/// with the mark of the processor the first value's label names.
fn draw_processor(
    leds: &mut [Rgb],
    p: &Processor,
    at: impl Fn(usize) -> Option<Shown>,
    paint: &Paint,
) {
    let number = |leds: &mut [Rgb], s: &Shown, firsts: &[usize], max: u32| {
        if let Some(v) = s.whole(max) {
            let digits = segment::digits(v, firsts.len());
            light_number(leds, firsts, digits, paint.of(&s.reading));
        }
    };
    let clock_slot = p.clock.map(|_| 2);
    let usage_slot = if p.clock.is_some() { 3 } else { 2 };
    let order = [Some(0), Some(1), clock_slot, Some(usage_slot)];
    let with_number = |i: usize| at(i).filter(|s| s.reading.value.is_some());
    if let Some(first) = order.into_iter().flatten().find_map(with_number) {
        let mark = match first.reading.source {
            Source::Cpu => Some(p.marks[0]),
            Source::Gpu => Some(p.marks[1]),
            Source::Other => None,
        };
        if let Some(i) = mark {
            leds[i] = paint.of(&first.reading);
        }
    }
    if let Some(s) = with_number(0) {
        number(leds, &s, &p.temperature, 999);
        if s.is(Measure::Celsius) {
            leds[p.celsius] = paint.of(&s.reading);
        } else if s.is(Measure::Fahrenheit) {
            leds[p.fahrenheit] = paint.of(&s.reading);
        }
    }
    if let Some(s) = with_number(1) {
        number(leds, &s, &p.power, 999);
        if s.is(Measure::Watts) {
            leds[p.watts] = paint.of(&s.reading);
        }
    }
    if let Some((mark, digits)) = p.clock
        && let Some(s) = with_number(2)
    {
        number(leds, &s, &digits, 9999);
        if s.is(Measure::Megahertz) {
            leds[mark] = paint.of(&s.reading);
        }
    }
    if let Some(s) = with_number(usage_slot) {
        let colour = paint.of(&s.reading);
        if s.is(Measure::Percent) {
            leds[p.percent] = colour;
        }
        let v = s.whole(199).unwrap_or(0);
        let digits = if v >= 100 {
            for i in p.hundred {
                leds[i] = colour;
            }
            let rest = v - 100;
            vec![Some((rest / 10) as u8), Some((rest % 10) as u8)]
        } else {
            segment::digits(v, 2)
        };
        light_number(leds, &p.usage, digits, colour);
    }
}

fn draw_lf10_row(
    leds: &mut [Rgb],
    [mark, celsius, fahrenheit]: [usize; 3],
    digits: [usize; 3],
    s: &Shown,
    paint: &Paint,
) {
    let Some(v) = s.whole(999) else {
        return;
    };
    let colour = paint.of(&s.reading);
    leds[mark] = colour;
    if s.is(Measure::Celsius) {
        leds[celsius] = colour;
    } else if s.is(Measure::Fahrenheit) {
        leds[fahrenheit] = colour;
    }
    for (first, figure) in digits.into_iter().zip(segment::digits(v, 3)) {
        let Some(figure) = figure else {
            continue;
        };
        for (i, lit) in thirteen(figure).into_iter().enumerate() {
            if lit {
                leds[first + i] = colour;
            }
        }
    }
}

/// Four digits; behind a temperature the last one shows C or F.
fn draw_lc1(leds: &mut [Rgb], s: &Shown, paint: &Paint) {
    const DIGITS: [usize; 4] = [3, 10, 17, 24];
    let colour = paint.of(&s.reading);
    let mark = match s.measure {
        Some(Measure::Celsius | Measure::Fahrenheit) => Some(0),
        Some(Measure::Megahertz) => Some(1),
        Some(Measure::Gigabytes) => Some(2),
        _ => None,
    };
    if let Some(i) = mark {
        leds[i] = colour;
    }
    let mut places = &DIGITS[..];
    if s.is_temperature() {
        places = &DIGITS[..3];
        let letter = if s.is(Measure::Celsius) {
            LETTER_C
        } else {
            LETTER_F
        };
        for seg in 0..7 {
            if letter & (1 << seg) != 0 {
                leds[DIGITS[3] + seg] = colour;
            }
        }
    }
    if let Some(v) = s.whole(10u32.pow(places.len() as u32) - 1) {
        light_number(leds, places, segment::digits(v, places.len()), colour);
    }
}

/// Five digits, for a drive's temperature, activity and speeds.
fn draw_lf11(leds: &mut [Rgb], s: &Shown, paint: &Paint) {
    const DIGITS: [usize; 5] = [3, 10, 17, 24, 31];
    let colour = paint.of(&s.reading);
    let mark = match s.measure {
        Some(Measure::Celsius | Measure::Fahrenheit) => Some(0),
        Some(Measure::Percent) => Some(1),
        Some(Measure::MegabytesPerSecond) => Some(2),
        _ => None,
    };
    if let Some(i) = mark {
        leds[i] = colour;
    }
    if let Some(v) = s.whole(99_999) {
        light_number(leds, &DIGITS, segment::digits(v, 5), colour);
    }
}

/// Two digits, with a mark for each of the four values the display is made for.
fn draw_cz1(leds: &mut [Rgb], s: &Shown, paint: &Paint) {
    let colour = paint.of(&s.reading);
    let row = match s.measure {
        Some(Measure::Celsius | Measure::Fahrenheit) => Some(0),
        Some(Measure::Percent) => Some(2),
        _ => None,
    };
    let column = match s.reading.source {
        Source::Cpu => Some(0),
        Source::Gpu => Some(1),
        Source::Other => None,
    };
    if let (Some(r), Some(c)) = (row, column) {
        leds[r + c] = colour;
    }
    if let Some(v) = s.whole(99) {
        light_number(leds, &[4, 11], segment::digits(v, 2), colour);
    }
}

/// The hour and minute of a text such as `9:05` or `21:05`, digit by digit: a
/// single figure leaves the tens of the hour dark.
fn clock_digits(text: &str) -> Option<[Option<u8>; 4]> {
    let (hour, minute) = text.trim().split_once(':')?;
    let figure = |c: u8| c.is_ascii_digit().then(|| c - b'0');
    let (h, m) = (hour.as_bytes(), minute.as_bytes());
    let tens = match h.len() {
        1 => None,
        2 => Some(figure(h[0])?),
        _ => return None,
    };
    let m = m.get(..2)?;
    Some([
        tens,
        Some(figure(*h.last()?)?),
        Some(figure(m[0])?),
        Some(figure(m[1])?),
    ])
}

/// Weekday (0 for Monday), day and month of a date as Candela writes it, such as
/// `Wed 16 Dec` or `Wed, Dec 16`, each if it is there.
fn date_parts(text: &str) -> (Option<usize>, Option<u32>, Option<u32>) {
    const WEEKDAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
    const MONTHS: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let (mut weekday, mut day, mut month) = (None, None, None);
    for word in text.split(|c: char| !c.is_ascii_alphanumeric()) {
        let start: String = word.chars().take(3).collect::<String>().to_lowercase();
        if let Some(i) = WEEKDAYS.iter().position(|w| *w == start) {
            weekday = Some(i);
        } else if let Some(i) = MONTHS.iter().position(|m| *m == start) {
            month = Some(i as u32 + 1);
        } else if let Some(d) = word.parse().ok().filter(|d| (1..=31).contains(d)) {
            day = Some(d);
        }
    }
    (weekday, day, month)
}

/// The time and the date. The weekday bar counts from Monday, which is a guess
/// (section 14 of the description, question 12).
fn draw_lc2(leds: &mut [Rgb], time: Option<&str>, date: Option<&str>, colour: Rgb) {
    let mut lit: Vec<usize> = Vec::new();
    if let Some(figures) = time.and_then(clock_digits) {
        lit.extend(lc2::COLON);
        light_number(leds, &lc2::TIME, figures.to_vec(), colour);
    }
    let (weekday, day, month) = date.map_or((None, None, None), date_parts);
    if let (Some(d), Some(m)) = (day, month) {
        lit.push(lc2::SEPARATOR);
        if m >= 10 {
            lit.extend(lc2::MONTH_TENS);
        }
        light_number(leds, &[lc2::MONTH], vec![Some((m % 10) as u8)], colour);
        light_number(leds, &lc2::DAY, segment::digits(d, 2), colour);
    }
    if let Some(w) = weekday {
        lit.extend(lc2::WEEKDAYS..=lc2::WEEKDAYS + w);
    }
    for i in lit {
        leds[i] = colour;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn the_date_is_read_back_right_on_every_day_of_the_year() {
        // The display gets the text of `{date}` and reads weekday, day and month
        // back out of it. Dates that change their words (another language) have to
        // keep this right, or give this display numbers.
        use crate::render::LocalTime;
        use crate::render::time::field_text;
        for month_first in [false, true] {
            for month in 1..=12u8 {
                for weekday in 0..7u8 {
                    let day = 1 + (month * 7 + weekday) % 28;
                    let t = LocalTime { year: 2026, month, day, weekday, hour: 12, minute: 0, second: 0, twelve_hour: false, month_first };
                    let text = field_text("date", "", Some(&t)).unwrap();
                    assert_eq!(date_parts(&text), (Some(usize::from(weekday)), Some(u32::from(day)), Some(u32::from(month))), "{text}");
                }
            }
        }
    }

    const WHITE: Paint = Paint {
        by_value: false,
        colour: Rgb::WHITE,
    };

    fn slots(list: &[(&str, &str)]) -> Vec<Option<HwSlot>> {
        list.iter()
            .map(|(l, v)| (!v.is_empty()).then(|| HwSlot::new(*l, *v)))
            .collect()
    }

    /// The logical LEDs a drawing lights.
    fn lit(map: Map, list: &[(&str, &str)]) -> BTreeSet<u8> {
        let colours = map.draw(&slots(list), &WHITE);
        let wire = map.wire();
        // Every LED of one logical number has the same colour.
        for (i, l) in wire.iter().enumerate() {
            let first = wire.iter().position(|x| x == l).unwrap();
            assert_eq!(colours[i], colours[first], "{map:?} logical {l}");
        }
        wire.iter()
            .zip(&colours)
            .filter(|(_, c)| **c != Rgb::BLACK)
            .map(|(l, _)| *l)
            .collect()
    }

    /// The segments of `text` on digits at `firsts`, a space for a dark one.
    fn segs(firsts: &[u8], text: &str) -> BTreeSet<u8> {
        let mut out = BTreeSet::new();
        for (first, c) in firsts.iter().zip(text.chars()) {
            if let Some(d) = c.to_digit(10) {
                let bits = segment::DIGITS[d as usize];
                out.extend((0..7).filter(|s| bits & (1 << s) != 0).map(|s| first + s));
            }
        }
        out
    }

    fn with(mut set: BTreeSet<u8>, more: &[u8]) -> BTreeSet<u8> {
        set.extend(more);
        set
    }

    #[test]
    fn wire_orders_have_the_described_lengths_and_every_logical_led() {
        for (map, sent, logical) in [
            (Map::Ak120, 64, 64),
            (Map::Lc1, 31, 31),
            (Map::Lc2, 63, 61),
            (Map::Lf8, 93, 93),
            (Map::Lf10, 146, 116),
            (Map::Lf11, 38, 38),
            (Map::Lf12, 141, 124),
            (Map::Lf13, 62, 62),
            (Map::Lf15, 146, 143),
            (Map::Lf25, 170, 170),
            (Map::Cz1, 66, 19),
        ] {
            let wire = map.wire();
            assert_eq!((wire.len(), map.leds()), (sent, sent), "{map:?}");
            let all: BTreeSet<u8> = wire.into_iter().collect();
            assert_eq!(all, (0..logical).collect(), "{map:?}");
            assert_eq!(map.draw(&[], &WHITE).len(), sent);
        }
        // LF25's decoration: 3, 2, 1, 0, then 76 down to 4.
        let end: Vec<u8> = Map::Lf25.wire()[93..].iter().map(|l| l - 93).collect();
        assert_eq!(end[..6], [3, 2, 1, 0, 76, 75]);
        assert_eq!(end[76], 4);
    }

    #[test]
    fn ak120_shows_one_processor() {
        let cpu = [("CPU", "45 °C"), ("CPU", "120 W"), ("CPU", "7 %")];
        let temp = segs(&[27, 34, 41], " 45");
        let power = segs(&[6, 13, 20], "120");
        let usage = segs(&[48, 55], " 7");
        let all: BTreeSet<u8> = temp.union(&power).chain(&usage).copied().collect();
        assert_eq!(lit(Map::Ak120, &cpu), with(all, &[0, 1, 2, 4]));
        // The GPU at 113 °F and full load.
        let gpu = [("GPU", "113 °F"), ("", ""), ("GPU", "100 %")];
        let all = with(segs(&[27, 34, 41], "113"), &[5, 3, 4, 62, 63]);
        let all: BTreeSet<u8> = all.union(&segs(&[48, 55], "00")).copied().collect();
        assert_eq!(lit(Map::Ak120, &gpu), all);
        assert!(lit(Map::Ak120, &[("CPU", "-- °C")]).is_empty());
    }

    #[test]
    fn the_lf8_family_adds_the_clock_speed_and_decoration() {
        let cpu = [
            ("CPU", "8 °C"),
            ("CPU", "65 W"),
            ("CPU", "4725 MHz"),
            ("CPU", "12 %"),
        ];
        let mut all = segs(&[7, 14, 21], "  8");
        all.extend(segs(&[28, 35, 42], " 65"));
        all.extend(segs(&[49, 56, 63, 70], "4725"));
        all.extend(segs(&[77, 84], "12"));
        all.extend([0, 2, 4, 5, 6]);
        assert_eq!(lit(Map::Lf8, &cpu), all);
        for (map, end) in [(Map::Lf12, 124), (Map::Lf15, 143), (Map::Lf25, 170)] {
            let decorated: BTreeSet<u8> = all.iter().copied().chain(93..end).collect();
            assert_eq!(lit(map, &cpu), decorated, "{map:?}");
        }
        // The last 38 of the LF15 at half brightness.
        let leds = Map::Lf15.draw(&slots(&cpu), &WHITE);
        assert_eq!(leds[47..59], [Rgb::WHITE; 12]);
        assert_eq!(leds[108..], [Rgb::new(127, 127, 127); 38]);
    }

    #[test]
    fn lf10_draws_thirteen_segment_figures() {
        let base: BTreeSet<u8> = (84..116).collect();
        let row = lit(Map::Lf10, &[("CPU", "14 °C"), ("GPU", "8 °F")]);
        let mut all = base;
        all.extend([0, 1, 3, 5]);
        // A 1 on the second digit (19), a 4 on the third (32), an 8 on the GPU's third.
        all.extend([3, 4, 5, 6, 7].map(|s: u8| 18 + s));
        all.extend([1, 3, 4, 5, 6, 7, 11, 12, 13].map(|s: u8| 31 + s));
        all.extend(71..84);
        assert_eq!(row, all);
        let count = |f: u8| thirteen(f).into_iter().filter(|l| *l).count();
        let counts: Vec<usize> = (0..10).map(count).collect();
        assert_eq!(counts, [11, 5, 11, 11, 9, 11, 12, 7, 13, 12]);
    }

    #[test]
    fn lc1_lf11_and_cz1_show_one_value_with_its_mark() {
        let c = [24, 27, 28, 29];
        assert_eq!(
            lit(Map::Lc1, &[("RAM", "45 °C")]),
            with(segs(&[3, 10, 17], " 45"), &[&[0][..], &c].concat())
        );
        assert_eq!(
            lit(Map::Lc1, &[("RAM", "6000 MHz")]),
            with(segs(&[3, 10, 17, 24], "6000"), &[1])
        );
        assert_eq!(
            lit(Map::Lc1, &[("RAM", "31.6 GB")]),
            with(segs(&[17, 24], "32"), &[2])
        );
        let lf11 = |v: &str, digits: &str, mark: u8| {
            assert_eq!(
                lit(Map::Lf11, &[("SSD", v)]),
                with(segs(&[3, 10, 17, 24, 31], digits), &[mark])
            );
        };
        lf11("38 °C", "   38", 0);
        lf11("100 %", "  100", 1);
        lf11("12850.4 MB/s", "12850", 2);
        // CZ1: tens at 4, ones at 11, the border always, a mark for source and unit.
        let cz1 = |l: &str, v: &str, digits: &str, marks: &[u8]| {
            let expected = with(segs(&[4, 11], digits), &[&[18][..], marks].concat());
            assert_eq!(lit(Map::Cz1, &[(l, v)]), expected, "{l} {v}");
        };
        cz1("CPU", "45 °C", "45", &[0]);
        cz1("GPU", "5 °C", " 5", &[1]);
        cz1("CPU", "100 %", "99", &[2]);
        cz1("GPU", "33 %", "33", &[3]);
        cz1("FAN", "33 %", "33", &[]);
    }

    #[test]
    fn lc2_shows_time_date_and_weekday() {
        let time = segs(&[3, 10, 17, 24], "2105");
        let date: BTreeSet<u8> = segs(&[31], "2")
            .union(&segs(&[38, 45], "16"))
            .copied()
            .collect();
        let mut all: BTreeSet<u8> = time.union(&date).copied().collect();
        // Wednesday: three of the bar.
        all.extend([0, 1, 2, 52, 53, 54, 55, 56]);
        for text in ["Wed 16 Dec", "Wed, Dec 16", "wednesday 16 december 2026"] {
            let list = [("TIME", "21:05"), ("DATE", text)];
            assert_eq!(lit(Map::Lc2, &list), all, "{text}");
        }
        // A 12-hour clock without the tens, a month below ten, no date.
        assert_eq!(
            lit(Map::Lc2, &[("TIME", "9:05")]),
            with(segs(&[3, 10, 17, 24], " 905"), &[0, 1])
        );
        let sunday = lit(Map::Lc2, &[("", ""), ("DATE", "Sun 6 Sep")]);
        let mut all = segs(&[31], "9");
        all.extend(segs(&[38, 45], " 6"));
        all.extend([2]);
        all.extend(54..61);
        assert_eq!(sunday, all);
        for text in ["--:--", "", "noon", "123:4", "1:5"] {
            assert!(lit(Map::Lc2, &[("TIME", text), ("DATE", "--")]).is_empty());
        }
    }

    #[test]
    fn lf13_takes_the_colour_of_its_value() {
        let by_value = Paint {
            by_value: true,
            colour: Rgb::new(1, 2, 3),
        };
        let hot = Map::Lf13.draw(&slots(&[("CPU", "95 °C")]), &by_value);
        assert_eq!(hot, vec![Rgb::new(255, 0, 0); 62]);
        let none = Map::Lf13.draw(&slots(&[("CPU", "-- °C")]), &by_value);
        assert_eq!(none, vec![Rgb::new(1, 2, 3); 62]);
    }
}
