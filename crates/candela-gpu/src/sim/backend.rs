//! The simulated cards as demo mode's second backend ("Simulated"): each one a
//! fake GPU with its model's settings and ranges, whose live values come from
//! the model at rest with the values set on it. The stability test's demo load
//! runs the same model under load (`candela-daemon`'s `gpu_test/demo.rs`).
//!
//! `CANDELA_DEMO_GPUS` picks the cards: unset or `all` every one, `none` none, or
//! a comma-separated list of keys (`rtx3090,rx9070xt`; see [`super::cards`]).

use super::cards::{AmdClock, PRESETS, Preset, preset};
use super::{Chip, Demand, Maker, Settings, SimCard};
use crate::backend::{GpuBackend, WriteError};
use crate::fake::{FakeBackend, FakeGpu, FakeValue};
use crate::memory::MemoryFacts;
use crate::model::{FanLive, GpuReading, Live, Setting, Unit};
use std::sync::Mutex;
use std::time::Instant;

/// The environment variable that picks the simulated cards of demo mode.
pub const SELECT_VAR: &str = "CANDELA_DEMO_GPUS";

/// The card id of `p`'s simulated card.
pub fn card_id(p: &Preset) -> String {
    format!("demo:sim-{}", p.key)
}

/// The name a simulated card shows: never only a real card's, so the list
/// can't mix it up with a real card of the same model.
pub fn card_name(p: &Preset) -> String {
    format!("Simulated {}", p.name)
}

/// The model of a simulated card's id.
pub fn preset_of(id: &str) -> Option<&'static Preset> {
    id.strip_prefix("demo:sim-").and_then(preset)
}

/// The seed of `p`'s simulated chip: the same chip in every run, so a search
/// finds the same edge again (FNV-1a of its key).
pub fn chip_seed(p: &Preset) -> u64 {
    p.key.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

/// The cards `choice` (the variable's value) picks; unknown keys are left out.
pub fn selected(choice: Option<&str>) -> Vec<&'static Preset> {
    match choice.map(str::trim) {
        None | Some("") | Some("all") => PRESETS.to_vec(),
        Some("none") => Vec::new(),
        Some(list) => PRESETS.iter().copied().filter(|p| list.split(',').any(|k| k.trim().eq_ignore_ascii_case(p.key))).collect(),
    }
}

/// The note every simulated card shows.
fn note(p: &Preset) -> String {
    let mut n = "A simulated card that behaves like a real one of its model (docs/protocols/gpu-vf-curves.md): changes stay in Candela's memory and touch no card.".to_string();
    if p.estimated {
        n.push_str(" Its voltage curve is estimated from published operating points: no real table of this model was available.");
    }
    n
}

/// The fake GPU of `p`, with the settings its driver offers.
pub fn fake_gpu(p: &'static Preset) -> FakeGpu {
    let id = card_id(p);
    let m = &p.memory;
    let mut g = match p.maker {
        Maker::Nvidia => FakeGpu::nvidia(&id, &card_name(p)),
        Maker::Amd => FakeGpu::amd(&id, &card_name(p)),
    };
    g.backend = "demo";
    g.writes_need_admin = false;
    g.notes = vec![note(p)];
    g.mem = FakeValue::new(0.0, m.offset_range.0, m.offset_range.1, 1.0);
    g.memory = MemoryFacts {
        bus_width_bits: (p.maker == Maker::Nvidia).then_some(m.bus_bits),
        vram_mb: Some(m.vram_mb),
        memory_type: (p.maker == Maker::Amd).then(|| m.kind.to_string()),
        pci_id: p.pci_id,
    };
    if let Some(nv) = &p.nvidia {
        g.power = FakeValue::new(p.power.default_w, p.power.min_w, p.power.max_w, 1.0);
        if let Some(v) = g.value_mut(Setting::CoreClockMax) {
            *v = FakeValue { unreported: true, current: FakeGpu::NO_LIMIT, ..FakeValue::new(nv.max_clock, nv.span_low, nv.max_clock, 1.0) };
        }
        if nv.temp_target.is_none()
            && let Some(v) = g.value_mut(Setting::TempTarget)
        {
            // Blackwell states no target temperature (5.1).
            *v = FakeValue::unsupported("This card doesn't offer it");
        }
    }
    if let Some(a) = &p.amd {
        g.experimental = false;
        g.factory_reset = false;
        g.power = FakeValue::new(0.0, a.power_pct.0, a.power_pct.1, 1.0);
        g.core = match a.clock {
            AmdClock::Offset { min, max } => FakeValue::new(0.0, min, max, 1.0),
            AmdClock::Max { .. } => FakeValue::unsupported("This card sets a highest core clock instead (core clock limit)"),
        };
        for (s, _, v) in &mut g.extra {
            if *s == Setting::Voltage {
                *v = FakeValue::new(0.0, a.volt_min, 0.0, 1.0);
            }
        }
        if let AmdClock::Max { stock, min, max } = a.clock {
            // In `Setting::ALL` order: after the minimum core clock.
            let at = g.extra.iter().position(|(s, _, _)| *s == Setting::CoreClockMin).map_or(g.extra.len(), |i| i + 1);
            g.extra.insert(at, (Setting::CoreClockMax, Unit::Mhz, FakeValue::new(stock, min, max, 1.0)));
        }
    }
    g.live = live(&SimCard::new(p, 1).read(&Settings::default(), Demand::IDLE), p, 0.0);
    g
}

/// A model's reading as the card's live values, `t` seconds into the demo (the
/// temperature and power move a little, as a real idle card's do).
pub fn live(r: &super::Reading, p: &Preset, t: f64) -> Live {
    let wave = |period: f64| (t * std::f64::consts::TAU / period).sin();
    let one = |v: f64| (v * 10.0).round() / 10.0;
    let rpm = (r.fan_pct * 30.0).round();
    Live {
        core_clock_mhz: Some(r.clock_mhz),
        mem_clock_mhz: Some(r.mem_clock_mhz),
        sm_clock_mhz: (p.maker == Maker::Nvidia).then_some(r.clock_mhz),
        power_w: Some(one(r.power_w + wave(17.0))),
        power_capped: (p.maker == Maker::Nvidia).then_some(r.reasons.power_cap),
        temp_c: Some(one(r.temp_c + 0.6 * wave(40.0))),
        hotspot_c: r.hotspot_c.map(|h| one(h + 0.8 * wave(40.0))),
        vram_temp_c: Some(one(r.mem_temp_c)),
        fan_percent: Some(r.fan_pct),
        fan_rpm: Some(rpm),
        fans: vec![FanLive { percent: Some(r.fan_pct), rpm: Some(rpm) }; 2],
        core_voltage_mv: Some(r.voltage_mv.round()),
        load_pct: Some(r.load_pct),
        vram_total_mb: Some(p.memory.vram_mb),
        vram_used_mb: Some(900.0),
        ..Live::default()
    }
}

/// The readings of simulated cards under a demo load, by card id, with when
/// they were taken: the load runs the card's model (in the service's test
/// worker), the backend shows what it reads.
static UNDER_LOAD: Mutex<Vec<(String, Instant, super::Reading)>> = Mutex::new(Vec::new());

/// How long a reading under load stands for the card's live values.
const LOAD_FRESH_S: f64 = 2.0;

/// Card `id`'s model under a demo load read `r` now.
pub fn under_load(id: &str, r: super::Reading) {
    let mut l = UNDER_LOAD.lock().unwrap_or_else(|e| e.into_inner());
    match l.iter_mut().find(|(i, _, _)| i == id) {
        Some(e) => *e = (id.to_string(), Instant::now(), r),
        None => l.push((id.to_string(), Instant::now(), r)),
    }
}

/// Card `id`'s reading under a demo load, if one is fresh.
fn loaded(id: &str) -> Option<super::Reading> {
    let l = UNDER_LOAD.lock().unwrap_or_else(|e| e.into_inner());
    l.iter().find(|(i, at, _)| i == id && at.elapsed().as_secs_f64() < LOAD_FRESH_S).map(|e| e.2)
}

/// Demo mode's simulated cards.
pub struct SimBackend {
    inner: FakeBackend,
    cards: Vec<SimCard>,
    since: Instant,
}

impl SimBackend {
    pub fn new(presets: &[&'static Preset]) -> Self {
        Self {
            inner: FakeBackend::new(presets.iter().map(|p| fake_gpu(p)).collect()),
            cards: presets.iter().map(|p| SimCard::with_chip(Chip::typical(p, chip_seed(p)), chip_seed(p))).collect(),
            since: Instant::now(),
        }
    }

    /// The cards `CANDELA_DEMO_GPUS` picks.
    pub fn demo() -> Self {
        Self::new(&selected(std::env::var(SELECT_VAR).ok().as_deref()))
    }
}

impl GpuBackend for SimBackend {
    fn name(&self) -> &'static str {
        "Simulated"
    }

    fn read(&mut self) -> Vec<GpuReading> {
        let t = self.since.elapsed().as_secs_f64();
        let mut out = self.inner.read();
        for r in &mut out {
            if let Some(c) = self.cards.iter().find(|c| card_id(c.preset()) == r.id) {
                let p = c.preset();
                // Under a demo load: what the load's model reads; else idle.
                let set = Settings::of(r, p);
                r.live = match loaded(&r.id) {
                    Some(at) => live(&at, p, 0.0),
                    None => live(&c.read(&set, Demand::IDLE), p, t),
                };
                r.live.power_limit_w = Some(c.power_limit(&set));
                r.driver_version = Some("simulated".into());
            }
        }
        out
    }

    fn write(&mut self, id: &str, setting: Setting, value: f64) -> Result<(), WriteError> {
        self.inner.write(id, setting, value)
    }
}
