//! Each variant as hardware-monitor layouts: one per variant, whose slots are the
//! values its message carries (section 4), and three for the cases of variant H
//! (CPU, GPU and power-supply pages: its fourteen values don't fit one layout's
//! slots). The user picks each slot's sensor in the service; the slots arrive
//! filled in, as text with units, and [`message`] turns them into the next message.
//!
//! What the computer decides (4.11):
//! - Digits: whole numbers, capped at 999 (99 on G), negative ones sent as 0. The
//!   unit picks the mode byte: a temperature in °C or °F as the user chose (always
//!   °C on G), a load in percent, or on the LS SE a power in watts. A bare number
//!   counts as a temperature in °C, the unit of Candela's sensors; a unit the
//!   display can't show isn't shown. A second slot shows in turn with the first,
//!   [`TURN`] each.
//! - The bar: the bar slot's level (a load in percent, or a temperature in °C)
//!   divided by 10, rounded half up, from 1 to 10.
//! - The alarm (A, A-SE, G): on when the user leaves it on and the alarm slot's
//!   temperature, as a whole number in the display's unit, reaches the alarm
//!   temperature (90 °C by default, which is 194 °F; on G always in °C).
//! - Framed values: each slot in its own measure (W, °C or °F, %, MHz, rpm) or as
//!   a bare number; anything else, and a sensor without a reading, sends 0.
//!   Temperatures go in the user's unit as whole degrees, 0 to 999; power, clock
//!   and fan speed 0 to 65535; loads 0 to 100 (section 8).

use super::dots::{self, Line};
use super::messages::{self, Digits, Page, TempUnit, Values, mode};
use super::models::{Form, Variant};
use crate::device::{HwMonitorLayout, HwSlot};
use crate::segment::{self, Cycle, Measure, Measured, whole};
use std::time::{Duration, Instant};

/// How long each of two values, or two pages of a case, shows before the other.
/// DeepCool's app shows about five messages of temperature, then six of load
/// (4.11); how long it shows a case's pages wasn't noted (4.8, question 19).
pub const TURN: Duration = Duration::from_secs(5);

/// The user's choices that shape every message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub unit: TempUnit,
    /// A, A-SE and G: whether the alarm may come on.
    pub alarm: bool,
    /// The alarm temperature, °C.
    pub alarm_at: u8,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            unit: TempUnit::Celsius,
            alarm: true,
            alarm_at: DEFAULT_ALARM_AT,
        }
    }
}

/// DeepCool's app sets the alarm from 90 °C (194 °F) by default (4.11).
pub const DEFAULT_ALARM_AT: u8 = 90;

/// One layout of a display.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// A, A-SE and G: the digits, a value in turn with them, the bar (not on G),
    /// the alarm's temperature.
    Digits,
    /// C: each display's digits, a value in turn, its bar.
    TwoDisplays,
    /// L, P and Q: temperature, power, load, and the clock on P and Q.
    Values,
    /// H: pages 02 and 03, the CPU's temperature, power, load, clock, fan speed.
    Cpu,
    /// H: page 04, the GPU's temperature, power, load, clock.
    Gpu,
    /// H: pages 05 and 06, the power supply's temperature, power, load, fan speed
    /// and second power value.
    PowerSupply,
    /// M: two numbers in dots.
    Dots,
    /// T: the load for the bar, the temperature for the digits.
    Text,
}

const TEMP: &str = "{cpu.temp:0} °C";
const LOAD: &str = "{cpu.load:0} %";
const POWER: &str = "{cpu.power:0} W";
const CLOCK: &str = "{cpu.clock:0} MHz";

impl Layout {
    /// The layouts of a variant.
    pub fn all(v: Variant) -> &'static [Layout] {
        match v {
            Variant::A | Variant::ASe | Variant::G => &[Layout::Digits],
            Variant::C => &[Layout::TwoDisplays],
            Variant::L | Variant::P | Variant::Q => &[Layout::Values],
            Variant::H => &[Layout::Cpu, Layout::Gpu, Layout::PowerSupply],
            Variant::M => &[Layout::Dots],
            Variant::T => &[Layout::Text],
        }
    }

    /// The stable key in [`crate::device::LcdMode::HardwareMonitor`].
    pub fn id(self) -> &'static str {
        match self {
            Layout::Digits => "digits",
            Layout::TwoDisplays => "two_displays",
            Layout::Values => "values",
            Layout::Cpu => "cpu",
            Layout::Gpu => "gpu",
            Layout::PowerSupply => "power_supply",
            Layout::Dots => "dots",
            Layout::Text => "text",
        }
    }

    /// The layout of a variant with this key.
    pub fn from_id(v: Variant, id: &str) -> Option<Self> {
        Self::all(v).iter().copied().find(|l| l.id() == id)
    }

    fn name(self, form: &Form) -> &'static str {
        match (self, form.variant) {
            (Layout::Digits, Variant::G) => "Two digits",
            (Layout::Digits, _) if form.watts => "Three digits (temperature or watts) and a bar",
            (Layout::Digits, _) => "Three digits and a bar",
            (Layout::TwoDisplays, _) => "CPU and GPU displays",
            (Layout::Values, Variant::L) => "Temperature, power and load",
            (Layout::Values, _) => "Temperature, power, load and clock",
            (Layout::Cpu, _) => "CPU pages",
            (Layout::Gpu, _) => "GPU page",
            (Layout::PowerSupply, _) => "Power-supply pages",
            (Layout::Dots, _) => "Two numbers in dots",
            (Layout::Text, _) => "Load bar and temperature",
        }
    }

    /// The slots the layout starts with, as (label, value template). The labels
    /// name each slot's role; the displays show no labels.
    pub fn defaults(self, form: &Form) -> Vec<(&'static str, &'static str)> {
        match (self, form.variant) {
            (Layout::Digits, Variant::G) => {
                vec![("Digits", TEMP), ("Digits in turn", ""), ("Alarm", TEMP)]
            }
            (Layout::Digits, _) => vec![
                ("Digits", TEMP),
                ("Digits in turn", ""),
                ("Bar", LOAD),
                ("Alarm", TEMP),
            ],
            (Layout::TwoDisplays, _) => vec![
                ("CPU display", TEMP),
                ("CPU display in turn", ""),
                ("CPU bar", LOAD),
                ("GPU display", "{gpu.temp:0} °C"),
                ("GPU display in turn", ""),
                ("GPU bar", "{gpu.load:0} %"),
            ],
            (Layout::Values, Variant::L) => {
                vec![("Temperature", TEMP), ("Power", POWER), ("Load", LOAD)]
            }
            (Layout::Values, _) => vec![
                ("Temperature", TEMP),
                ("Power", POWER),
                ("Load", LOAD),
                ("Clock", CLOCK),
            ],
            (Layout::Cpu, _) => vec![
                ("Temperature", TEMP),
                ("Power", POWER),
                ("Load", LOAD),
                ("Clock", CLOCK),
                ("Fan speed", ""),
            ],
            (Layout::Gpu, _) => vec![
                ("Temperature", "{gpu.temp:0} °C"),
                ("Power", "{gpu.power:0} W"),
                ("Load", "{gpu.load:0} %"),
                ("Clock", "{gpu.clock:0} MHz"),
            ],
            // Candela has no power-supply sensors of its own; the user picks.
            (Layout::PowerSupply, _) => vec![
                ("Temperature", ""),
                ("Power", ""),
                ("Load", ""),
                ("Fan speed", ""),
                ("Second power value", ""),
            ],
            (Layout::Dots, _) => vec![("Top line", TEMP), ("Bottom line", LOAD)],
            (Layout::Text, _) => vec![("Bar", LOAD), ("Digits", TEMP)],
        }
    }
}

/// The layouts of a display, for its capabilities.
pub fn layouts(form: &Form) -> Vec<HwMonitorLayout> {
    Layout::all(form.variant)
        .iter()
        .map(|&l| {
            let defaults = l.defaults(form);
            HwMonitorLayout {
                id: l.id().into(),
                name: l.name(form).into(),
                slots: defaults.len() as u8,
                themes: Vec::new(),
                default_slots: defaults
                    .into_iter()
                    .map(|(label, value)| HwSlot::new(label, value))
                    .collect(),
            }
        })
        .collect()
}

/// Slot `i` read back, or `None` when it is missing or has no value.
fn slot(slots: &[HwSlot], i: usize) -> Option<Measured> {
    slots
        .get(i)
        .filter(|s| !s.value.trim().is_empty())
        .map(|s| Measured::parse(&s.value))
}

/// Whether slot `i` has a value.
fn filled(slots: &[HwSlot], i: usize) -> bool {
    slot(slots, i).is_some()
}

/// A temperature slot in `unit`, whole, 0 to 999; 0 without one.
fn temp(slots: &[HwSlot], i: usize, unit: TempUnit) -> u16 {
    slot(slots, i)
        .and_then(|m| m.temperature(unit == TempUnit::Fahrenheit))
        .map_or(0, |t| whole(t, 999) as u16)
}

/// A slot in `measure` (or without a unit), whole, 0 to `max`; 0 without one.
fn number(slots: &[HwSlot], i: usize, measure: Measure, max: u32) -> u32 {
    slot(slots, i)
        .and_then(|m| m.of(measure))
        .map_or(0, |v| whole(v, max))
}

/// What a digit display shows of a value, if it can: its mode byte and number.
fn digit_value(m: &Measured, form: &Form, unit: TempUnit, max: u32) -> Option<(u8, u32)> {
    let temperature = |unit: TempUnit| {
        let t = m.temperature(unit == TempUnit::Fahrenheit);
        Some((unit.mode(), t.map_or(0, |t| whole(t, max))))
    };
    let plain = || Some((mode::LOAD, m.value.map_or(0, |v| whole(v, max))));
    match m.measure {
        None if m.bare && m.value.is_some() => temperature(unit),
        Some(Measure::Celsius | Measure::Fahrenheit) => temperature(unit),
        Some(Measure::Percent) if !form.watts => plain(),
        Some(Measure::Watts) if form.watts => plain(),
        _ => None,
    }
}

/// What a digit display shows from slot `first`, or from it and slot `second` in
/// turn. With nothing it can show: a temperature of 0.
fn shown(
    slots: &[HwSlot],
    [first, second]: [usize; 2],
    (form, unit, max): (&Form, TempUnit, u32),
    turn: &mut Cycle,
    now: Instant,
) -> (u8, u32) {
    let values: Vec<(u8, u32)> = [first, second]
        .into_iter()
        .filter_map(|i| slot(slots, i))
        .filter_map(|m| digit_value(&m, form, unit, max))
        .collect();
    if values.is_empty() {
        return (unit.mode(), 0);
    }
    values[turn.pick(values.len(), TURN, now)]
}

/// The bar of slot `i`: its level divided by 10, rounded half up, 1 to 10.
fn bar(slots: &[HwSlot], i: usize) -> u8 {
    let level = slot(slots, i).and_then(|m| match m.measure {
        Some(Measure::Percent) => m.value,
        Some(Measure::Celsius | Measure::Fahrenheit) => m.temperature(false),
        None if m.bare => m.value,
        _ => None,
    });
    level.map_or(1, |l| (l / 10.0).round().clamp(1.0, 10.0) as u8)
}

/// Whether the alarm is on for slot `i`'s temperature, compared in `unit`.
fn alarm(slots: &[HwSlot], i: usize, s: &Settings, unit: TempUnit) -> bool {
    let fahrenheit = unit == TempUnit::Fahrenheit;
    let Some(t) = slot(slots, i).and_then(|m| m.temperature(fahrenheit)) else {
        return false;
    };
    let at = f64::from(s.alarm_at);
    let at = if fahrenheit {
        segment::to_fahrenheit(at).round()
    } else {
        at
    };
    s.alarm && t.round() >= at
}

/// The page of a case: of `pages` (each with the slot only it shows), those whose
/// slot has a value, in turn; the first when none has.
fn page(slots: &[HwSlot], pages: [(usize, Page); 2], turn: &mut Cycle, now: Instant) -> Page {
    let shown: Vec<Page> = pages
        .iter()
        .filter(|(i, _)| filled(slots, *i))
        .map(|&(_, p)| p)
        .collect();
    if shown.is_empty() {
        return pages[0].1;
    }
    shown[turn.pick(shown.len(), TURN, now)]
}

/// One line of the dot display: a number (a temperature in the user's unit, any
/// other value as it is), dashes without a reading, dark without a value.
fn line(slots: &[HwSlot], i: usize, unit: TempUnit) -> Line {
    match slot(slots, i) {
        None => Line::Dark,
        Some(m) => {
            let v = if m.is_temperature() {
                m.temperature(unit == TempUnit::Fahrenheit)
            } else {
                m.value
            };
            v.map_or(Line::Dashes, |v| Line::Number(whole(v, 999)))
        }
    }
}

/// The next message for `layout` from the filled-in `slots`. `turns` keep the
/// values and pages that take turns (the second for C's GPU display).
///
/// `None` where the message would be one of section 11: on G, a temperature of 0
/// without the alarm is byte for byte the "ordinary temperature message with
/// zeros" DeepCool's app sends the AG as its start message, so it is left out and
/// the display keeps what it shows until the next value (question 20).
pub fn message(
    layout: Layout,
    form: &Form,
    slots: &[HwSlot],
    s: &Settings,
    turns: &mut [Cycle; 2],
    now: Instant,
) -> Option<Vec<u8>> {
    let unit = s.unit;
    let [first, second] = turns;
    let msg = match (layout, form.variant) {
        (Layout::Digits, Variant::G) => {
            // No °F sign: always °C, the alarm too (4.2, 4.11).
            let c = TempUnit::Celsius;
            let (m, v) = shown(slots, [0, 1], (form, c, 99), first, now);
            let on = alarm(slots, 2, s, c);
            if (m, v, on) == (mode::CELSIUS, 0, false) {
                return None;
            }
            messages::g(m, v, on)
        }
        (Layout::Digits, v) => {
            let (m, value) = shown(slots, [0, 1], (form, unit, 999), first, now);
            let d = Digits {
                mode: m,
                value,
                bar: bar(slots, 2),
            };
            let on = alarm(slots, 3, s, unit);
            if v == Variant::ASe {
                messages::a_se(d, on)
            } else {
                messages::a(d, on)
            }
        }
        (Layout::TwoDisplays, _) => {
            let display = |at: usize, turn: &mut Cycle| {
                let (m, value) = shown(slots, [at, at + 1], (form, unit, 999), turn, now);
                Digits {
                    mode: m,
                    value,
                    bar: bar(slots, at + 2),
                }
            };
            let cpu = display(0, first);
            let gpu = display(3, second);
            messages::c(cpu, gpu)
        }
        (Layout::Values, v) => {
            let values = Values {
                temp: temp(slots, 0, unit),
                power: number(slots, 1, Measure::Watts, 65535) as u16,
                load: number(slots, 2, Measure::Percent, 100) as u8,
                clock: number(slots, 3, Measure::Megahertz, 65535) as u16,
                ..Values::default()
            };
            match v {
                Variant::L => messages::l(form.kind, unit, values),
                Variant::P => messages::p(unit, values),
                _ => messages::q(unit, values),
            }
        }
        (Layout::Cpu, _) => {
            let cpu = Values {
                temp: temp(slots, 0, unit),
                power: number(slots, 1, Measure::Watts, 65535) as u16,
                load: number(slots, 2, Measure::Percent, 100) as u8,
                clock: number(slots, 3, Measure::Megahertz, 65535) as u16,
                fan: number(slots, 4, Measure::Rpm, 65535) as u16,
                power2: 0,
            };
            let p = page(slots, [(3, Page::CpuClock), (4, Page::CpuFan)], first, now);
            messages::h(p, unit, cpu, Values::default(), Values::default())
        }
        (Layout::Gpu, _) => {
            let gpu = Values {
                temp: temp(slots, 0, unit),
                power: number(slots, 1, Measure::Watts, 65535) as u16,
                load: number(slots, 2, Measure::Percent, 100) as u8,
                clock: number(slots, 3, Measure::Megahertz, 65535) as u16,
                ..Values::default()
            };
            messages::h(Page::Gpu, unit, Values::default(), gpu, Values::default())
        }
        (Layout::PowerSupply, _) => {
            let supply = Values {
                temp: temp(slots, 0, unit),
                power: number(slots, 1, Measure::Watts, 65535) as u16,
                load: number(slots, 2, Measure::Percent, 100) as u8,
                fan: number(slots, 3, Measure::Rpm, 65535) as u16,
                power2: number(slots, 4, Measure::Watts, 65535) as u16,
                clock: 0,
            };
            let pages = [(3, Page::SupplyFan), (4, Page::SupplyPower2)];
            let p = page(slots, pages, first, now);
            messages::h(p, unit, Values::default(), Values::default(), supply)
        }
        (Layout::Dots, _) => {
            let picture = dots::two_lines(line(slots, 0, unit), line(slots, 1, unit));
            messages::m(&dots::pack(&picture))
        }
        (Layout::Text, _) => messages::t(
            number(slots, 0, Measure::Percent, 100) as u8,
            temp(slots, 1, unit),
            unit,
            form.text_len,
        ),
    };
    Some(msg)
}
