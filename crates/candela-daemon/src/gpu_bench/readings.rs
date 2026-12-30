//! What a benchmark notes of the card: the values on it, and the readings while
//! it runs. Only reads, and what Candela knows without asking the card.

use super::results::{On, OnCard};
use crate::sessions::{Tuning, TuningKind};
use crate::state::AppState;
use candela_gpu::{GpuReading, Setting, Unit, is_no_limit};
use candela_gputest::coverage::Sample;
use std::time::Duration;

/// How old the reading may be that has the card's values: it was made a moment ago.
const FRESH: Duration = Duration::from_secs(5);

/// Card `id` as last read.
fn last(s: &AppState, id: &str) -> Option<GpuReading> {
    s.gpu.last_read(FRESH)?.into_iter().find(|g| g.id == id)
}

/// Readings put together: averages, and the highest temperatures and pin current.
#[derive(Clone, Debug, Default)]
pub struct Gathered {
    power: Mean,
    clock: Mean,
    volt: Mean,
    pub temp_c: Option<f64>,
    pub hotspot_c: Option<f64>,
    pub vram_c: Option<f64>,
    pub pin_a: Option<f64>,
    /// Readings that say whether the card is at its power limit, and those at it.
    limits: (u32, u32),
}

#[derive(Clone, Copy, Debug, Default)]
struct Mean(f64, u32);

impl Mean {
    fn add(&mut self, v: Option<f64>) {
        if let Some(v) = v.filter(|v| v.is_finite()) {
            self.0 += v;
            self.1 += 1;
        }
    }
    fn get(self) -> Option<f64> {
        (self.1 > 0).then(|| self.0 / f64::from(self.1))
    }
}

fn highest(a: &mut Option<f64>, b: Option<f64>) {
    if let Some(b) = b.filter(|b| b.is_finite()) {
        *a = Some(a.map_or(b, |a| a.max(b)));
    }
}

/// `v` with `digits` decimals.
pub fn round(v: f64, digits: i32) -> f64 {
    let k = 10f64.powi(digits);
    (v * k).round() / k
}

impl Gathered {
    pub fn add(&mut self, r: &Sample) {
        self.power.add(r.power_w);
        self.clock.add(r.clock_mhz);
        self.volt.add(r.voltage_mv);
        self.hot(r);
        if let Some(limited) = r.limited() {
            self.limits.0 += 1;
            self.limits.1 += u32::from(limited);
        }
    }

    /// Only the temperatures and the pin: a reading beside the measured time.
    pub fn hot(&mut self, r: &Sample) {
        highest(&mut self.temp_c, r.temp_c);
        highest(&mut self.hotspot_c, r.hotspot_c);
        highest(&mut self.vram_c, r.mem_temp_c);
        highest(&mut self.pin_a, r.pin_a);
    }

    pub fn power_w(&self) -> Option<f64> {
        self.power.get().map(|v| round(v, 1))
    }
    pub fn clock_mhz(&self) -> Option<f64> {
        self.clock.get().map(f64::round)
    }
    pub fn volt_mv(&self) -> Option<f64> {
        self.volt.get().map(f64::round)
    }
    pub fn limited(&self) -> bool {
        self.limits.1 > 0 && self.limits.1 * 2 >= self.limits.0
    }
}

/// The driver a reading states and the values on the card.
pub fn on_card(s: &AppState, id: &str) -> (Option<String>, OnCard) {
    let Some(g) = last(s, id) else { return (None, OnCard::default()) };
    let ours = crate::gpu::stock_back::applied_now(s).remove(id);
    let tuning = crate::sessions::tuning_of(s, &g, ours.is_some());
    let driver = crate::sessions::stated_driver(&g).or_else(|| g.driver_version.clone());
    let Some(t) = tuning else { return (driver, OnCard { text: moved(&g), ..OnCard::default() }) };
    let found = || {
        let records = crate::gpu_tune::TuneStore::of(s).all(&s.gpu_tune);
        crate::gpu_tune::covering(&records, id, ours.as_ref()?).map(|r| r.goal.name().to_string())
    };
    let (kind, name) = match &t {
        Tuning { kind: TuningKind::Default, .. } => (On::Stock, None),
        Tuning { kind: TuningKind::Preset, preset, .. } => (On::Preset, preset.clone()),
        Tuning { kind: TuningKind::Own, .. } => found().map_or((On::Manual, None), |name| (On::Tuning, Some(name))),
    };
    let text = if kind == On::Stock { String::new() } else { moved(&g) };
    (driver, OnCard { kind, name, text })
}

/// The values that aren't the card's defaults, as the pages write them:
/// "+90 MHz · 1950 MHz".
pub fn moved(g: &GpuReading) -> String {
    let mut out = Vec::new();
    for setting in [Setting::CoreOffset, Setting::CoreClockMax, Setting::Voltage, Setting::MemOffset, Setting::PowerLimit] {
        let Some(c) = g.control(setting) else { continue };
        let Some(r) = c.range() else { continue };
        let step = if r.step > 0.0 { r.step } else { 1.0 };
        if is_no_limit(r.current) || r.default.is_none_or(|d| (d - r.current).abs() < step / 2.0) {
            continue;
        }
        let v = round(r.current, 1);
        let signed = |v: f64| if v > 0.0 { format!("+{v}") } else { format!("−{}", v.abs()) };
        out.push(match (setting, c.unit()) {
            (Setting::CoreOffset, _) => format!("{} MHz", signed(v)),
            (Setting::MemOffset, _) => format!("memory {} MHz", signed(v)),
            (Setting::PowerLimit, Unit::Percent) => format!("{} %", signed(v)),
            (Setting::PowerLimit, _) => format!("{v} W"),
            // AMD's voltage is a value on some cards, an offset (0 by default) on others.
            (Setting::Voltage, _) if r.default == Some(0.0) => format!("{} mV", signed(v)),
            (Setting::Voltage, _) => format!("{v} mV"),
            _ => format!("{v} MHz"),
        });
    }
    out.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use candela_gpu::fake::FakeGpu;

    #[test]
    fn the_values_are_written_as_the_pages_write_them() {
        let mut g = FakeGpu::nvidia("nvml:GPU-1", "NVIDIA GeForce RTX 5090");
        assert_eq!(moved(&g.reading()), "");
        g.core.current = 90.0;
        g.power.current = 450.0;
        assert_eq!(moved(&g.reading()), "+90 MHz · 450 W");
        let mut g = FakeGpu::amd("adlx:1", "AMD Radeon RX 7900 XTX");
        g.power.current = -10.0;
        assert_eq!(moved(&g.reading()), "−10 %");
    }

    #[test]
    fn a_card_is_limited_when_half_of_its_readings_are_at_the_limit() {
        let at = |w: f64| Sample { power_w: Some(w), temp_c: Some(w / 5.0), power_limit_w: Some(350.0), ..Sample::default() };
        let mut g = Gathered::default();
        assert!(!g.limited(), "nothing read");
        [340.0, 350.0, 200.0].iter().for_each(|w| g.add(&at(*w)));
        assert!(g.limited());
        assert_eq!((g.power_w(), g.temp_c), (Some(296.7), Some(70.0)), "the average, and the highest");
        [200.0, 210.0].iter().for_each(|w| g.add(&at(*w)));
        assert!(!g.limited());
    }
}
