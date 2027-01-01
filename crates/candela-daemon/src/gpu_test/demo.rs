//! The demo's tester (`--demo`): the run controller drives a simulated load
//! instead of the worker process. The load follows the real steps' patterns (the
//! same phases and frames), the card's clock, voltage, temperature and power
//! follow the load, and one wrong result comes in a bin the demo chooses (the
//! second step, at 60 %), so the page shows a failure end to end. The demo also
//! has a finished run and a crash record from the start, and its own watcher
//! sources. Nothing here touches a card or a file.
//!
//! The rendered and traced steps are simulated like the others (their pattern's
//! load), with the frames they would have drawn counted and a wrong result in
//! them reported as a wrong picture.
//!
//! For the automatic tuning's demo the load also follows the values the tuning
//! put on the demo card ([`DemoValues`], handed over by the tuning after each
//! read-back): a core clock offset raises the clock at the same voltage (or, under
//! a clock limit, lowers the voltage at the same clock), the power follows the
//! voltage and the clock, offsets above [`UNSTABLE_ABOVE`] give wrong results, and
//! memory offsets above [`MEMORY_BEST`] make the memory slower (its error
//! correction at work) until it fails at [`MEMORY_FAILS`].
//!
//! The simulated cards (`demo:sim-…`, [`candela_gpu::sim`]) run their model
//! instead: its clock, voltage, power and heat follow the load and the values
//! read from the card, and its own chip decides when results go wrong or the
//! card hangs ([`SimLoad`]).

use super::cards::{Card, now_ms, reading_ms};
use super::control::{Load, Next};
use super::pins::Plugs;
use crate::gpu_sensors::{self, PinAmps};
use crate::state::AppState;
use candela_gpu::sim::{self, Demand, LoadKind, SimCard, Trouble};
use candela_gputest::check::Errors;
use candela_gputest::coverage::Sample;
use candela_gputest::journal::{CrashRecord, Outcome, RunRecord, StepRecord, crash_summary};
use candela_gputest::logs::{LogEvent, PciAddr, Vendor};
use candela_gputest::matching::{DeviceType, Matched, VkDevice};
use candela_gputest::pattern::{self, FramePlan, Phase, Preset, StepKind, Work};
use candela_gputest::protocol::{Command, Event, FailKind, FrameSetup, PowerSetup, Setup};
use candela_gputest::rng::Rng;
use candela_gputest::watch::{Source, SourceState};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// The step (index) and the share of it where the demo's wrong result comes.
pub const ERROR_AT: (usize, f64) = (1, 0.6);
/// The demo card's core gives wrong results above this offset, MHz.
pub const UNSTABLE_ABOVE: f64 = 105.0;
/// The demo card's memory is fastest at this offset, MHz.
pub const MEMORY_BEST: f64 = 600.0;
/// And gives wrong results above this one.
pub const MEMORY_FAILS: f64 = 1100.0;

/// The demo's AMD card that can be tuned (an overdrive table like an RDNA 3
/// card's on Linux, its voltage read).
pub const AMD_CARD: &str = "demo:gpu2";
/// Its name.
pub const AMD_NAME: &str = "Demo AMD GPU (overdrive)";
/// Its stock top clock, MHz (the table's highest core clock).
pub const AMD_TOP: f64 = 2430.0;
/// Its voltage offset gives wrong results below this, mV.
pub const AMD_UNSTABLE_BELOW: f64 = -70.0;
/// Its power limit, W.
const AMD_LIMIT_W: f64 = 330.0;
/// The full-power load on a demo card, against full load: enough to reach the
/// demo cards' limits.
const FULL_POWER: f64 = 1.75;
/// A simulated rendered or traced frame's time, ms.
const DEMO_FRAME_MS: f64 = 3.0;

/// The demo's frame loads: both set up, as on a card that renders and traces.
pub fn frame_setups() -> (FrameSetup, FrameSetup) {
    (
        FrameSetup { width: 1920, height: 1080, detail: 48_000, frame_ms: DEMO_FRAME_MS, references: 2 },
        FrameSetup { width: 1280, height: 720, detail: 6, frame_ms: DEMO_FRAME_MS, references: 2 },
    )
}

/// The tuned values on the demo card, as the tuning last read them back.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DemoValues {
    pub core_offset: f64,
    /// The core clock limit; `None`: the card's own.
    pub clock_limit: Option<f64>,
    pub mem_offset: f64,
    /// AMD: the core voltage below (negative) its stock value, mV.
    pub volt_offset: f64,
    /// AMD: the card's top clock now. `Some` makes the load an AMD card's,
    /// whose firmware picks the voltage for a clock from its own curve.
    pub amd_top: Option<f64>,
    /// The card's power limit, W (the load fills it in).
    pub power_limit_w: Option<f64>,
}

impl DemoValues {
    /// The clock the card runs when it would like `want`: its power (W at a
    /// clock) kept within the limit; and whether the limit held it down.
    fn within(&self, want: f64, power: impl Fn(f64) -> f64) -> (f64, bool) {
        let limit = self.power_limit_w.unwrap_or(f64::MAX);
        let mut clock = want;
        while power(clock) > limit && clock > 900.0 {
            clock -= 15.0;
        }
        (clock, clock < want)
    }
}

/// Shared between the tuning (which writes) and the load (which reads).
pub type DemoCard = std::sync::Arc<std::sync::Mutex<DemoValues>>;

/// The stock voltage curve of the demo card: mV at a clock.
fn curve_mv(clock: f64) -> f64 {
    725.0 + (clock - 1400.0).max(0.0) * 0.36
}

/// The AMD demo card's firmware curve: the voltage it picks for a clock, mV.
/// A top clock raised above stock runs higher on it than stock ever did.
pub fn amd_curve_mv(clock: f64) -> f64 {
    750.0 + (clock - 1500.0).max(0.0) * 0.35
}

/// The clock the AMD demo card would run at a load (0–1) and power share
/// without a top clock: light loads boost highest.
fn amd_want(load: f64, intensity: f64, boost: f64, jitter: f64) -> f64 {
    2600.0 - 150.0 * load * intensity + boost + jitter
}

/// The memory check's speed at an offset, GB/s.
pub fn memory_gbps(offset: f64) -> f64 {
    let at = |o: f64| 936.0 * (1.0 + o / 9751.0);
    if offset <= MEMORY_BEST { at(offset) } else { at(MEMORY_BEST) * (1.0 - (offset - MEMORY_BEST) / 2000.0) }
}

/// The Vulkan device a demo card is to the demo, or why it can't be tested.
pub fn device(card: &Card) -> Result<(VkDevice, Matched), String> {
    match card.vendor {
        Some(Vendor::Nvidia) => Ok((
            VkDevice {
                index: 0,
                name: card.name.clone(),
                vendor_id: 0x10de,
                device_id: 0x2204,
                kind: DeviceType::Discrete,
                api_version: "1.4.312".into(),
                uuid: "a1b2c3d4585b4c8f2b97d0a1c3e5f701".into(),
                luid: None,
                pci: PciAddr::parse("0000:01:00.0"),
                driver_id: Some(4),
                driver_name: Some("NVIDIA".into()),
                driver_info: Some("demo".into()),
                fault_ext: true,
                budget_ext: true,
            },
            Matched::Uuid,
        )),
        Some(Vendor::Amd) if card.id == AMD_CARD || sim::backend::preset_of(&card.id).is_some() => Ok((
            VkDevice {
                index: 1,
                name: card.name.clone(),
                vendor_id: 0x1002,
                device_id: 0x744C,
                kind: DeviceType::Discrete,
                api_version: "1.4.311".into(),
                uuid: "00000000030000000000000000000000".into(),
                luid: None,
                pci: PciAddr::parse("0000:03:00.0"),
                driver_id: Some(3),
                driver_name: Some("radv".into()),
                driver_info: Some("demo".into()),
                fault_ext: true,
                budget_ext: true,
            },
            Matched::PciAddress,
        )),
        _ => Err("no Vulkan device matches this card for sure (its bus address isn't reported), so it isn't tested".into()),
    }
}

/// The demo's watcher: what a Linux PC with a restricted kernel log shows.
pub fn sources() -> Vec<SourceState> {
    let mut kernel = state(Source::KernelLog, false);
    kernel.problem = Some("the kernel log is restricted to administrators on this system (kernel.dmesg_restrict)".into());
    vec![kernel, state(Source::Journal, true), state(Source::NvmlXid, true), state(Source::Uevent, true)]
}

fn state(source: Source, reading: bool) -> SourceState {
    SourceState {
        source,
        name: source.name(),
        reading,
        problem: None,
        how_to_allow: None,
    }
}

/// The demo card's readings at a load (0–1) and temperature, with values `v`.
pub(crate) fn reading(at_ms: i64, load: f64, temp: f64, boost: f64, jitter: f64, intensity: f64, v: DemoValues) -> Sample {
    if let Some(top) = v.amd_top {
        return amd_reading(at_ms, load, temp, boost, jitter, intensity, top, v);
    }
    let busy = load > 0.05;
    // Hotter is slower: about 15 MHz per 5 °C over 50 °C, as GPU Boost does.
    let stock = (1950.0 - ((temp - 50.0).max(0.0) / 5.0).floor() * 15.0 + boost - 30.0 * (1.0 - load) + jitter).round();
    let volt_at = |clock: f64| if busy { curve_mv(clock - v.core_offset).round() } else { 681.0 };
    // Power grows with the voltage squared and the clock.
    let power_at = |clock: f64| {
        let scale = if busy { (volt_at(clock) / curve_mv(stock)).powi(2) * clock / stock } else { 1.0 };
        24.0 + 330.0 * load * intensity * scale
    };
    let want = if busy { (stock + v.core_offset).min(v.clock_limit.unwrap_or(f64::MAX)).round() } else { 210.0 };
    let (clock, capped) = v.within(want, power_at);
    Sample {
        at_ms,
        clock_mhz: Some(clock),
        mem_clock_mhz: Some(if busy { 9751.0 + v.mem_offset } else { 405.0 }),
        voltage_mv: Some(volt_at(clock)),
        power_w: Some(power_at(clock).round()),
        temp_c: Some((temp * 10.0).round() / 10.0),
        hotspot_c: None,
        mem_temp_c: Some((temp + 14.0).round()),
        load_pct: Some((load * 100.0).round()),
        power_limit_w: v.power_limit_w,
        power_capped: Some(capped),
        pin_a: None,
    }
}

/// The AMD demo card's readings: the clock as high as the load lets it boost,
/// up to its top clock, and the voltage its firmware picks for that clock (less
/// the voltage offset).
#[allow(clippy::too_many_arguments)]
fn amd_reading(at_ms: i64, load: f64, temp: f64, boost: f64, jitter: f64, intensity: f64, top: f64, v: DemoValues) -> Sample {
    let busy = load > 0.05;
    let want = amd_want(load, intensity, boost, jitter);
    let volt_at = |clock: f64| if busy { (amd_curve_mv(clock) + v.volt_offset).round() } else { 700.0 };
    let stock_clock = want.min(AMD_TOP);
    let power_at = |clock: f64| {
        let scale = if busy { (volt_at(clock) / amd_curve_mv(stock_clock)).powi(2) * clock / stock_clock } else { 1.0 };
        18.0 + 300.0 * load * intensity * scale
    };
    let (clock, _) = v.within(if busy { want.min(top).round() } else { 500.0 }, power_at);
    Sample {
        at_ms,
        clock_mhz: Some(clock),
        mem_clock_mhz: Some(if busy { 1249.0 + v.mem_offset } else { 96.0 }),
        voltage_mv: Some(volt_at(clock)),
        power_w: Some(power_at(clock).round()),
        temp_c: Some((temp * 10.0).round() / 10.0),
        hotspot_c: Some((temp + 12.0).round()),
        mem_temp_c: Some((temp + 10.0).round()),
        load_pct: Some((load * 100.0).round()),
        power_limit_w: v.power_limit_w,
        // The driver doesn't say what holds the clock down.
        power_capped: None,
        pin_a: None,
    }
}

/// Each 100 ms of a step: how busy (0–1) and how hard (power share).
pub(crate) fn buckets(kind: StepKind, seconds: u32, seed: u64) -> Vec<(f64, f64)> {
    let n = seconds as usize * 10;
    let mut out = vec![(0.0, 1.0); n];
    let mut at = 0.0f64;
    for ph in pattern::phases(kind, seconds, seed) {
        let len = f64::from(ph.ms());
        let (a, b) = ((at / 100.0) as usize, (((at + len) / 100.0) as usize).min(n));
        match &ph {
            Phase::Idle { .. } | Phase::Retention => {}
            Phase::Steady { duty, .. } => out[a..b].iter_mut().for_each(|x| x.0 = f64::from(*duty)),
            Phase::Fraction { fraction, .. } => out[a..b].iter_mut().for_each(|x| *x = (1.0, 0.45 + f64::from(*fraction))),
            Phase::Power { .. } => out[a..b].iter_mut().for_each(|x| x.0 = 1.0),
            Phase::Memory { .. } => out[a..b].iter_mut().for_each(|x| *x = (0.8, 0.8)),
            Phase::Frames { .. } => {
                for f in FramePlan::of(&ph).into_iter().flatten() {
                    if f.start_ms >= len {
                        break;
                    }
                    let mut t = at + f.start_ms;
                    let end = (at + f.start_ms + f.busy_ms).min(at + len);
                    while t < end {
                        let k = (t / 100.0) as usize;
                        let edge = ((k + 1) * 100) as f64;
                        if let Some(x) = out.get_mut(k) {
                            x.0 += (end.min(edge) - t) / 100.0;
                        }
                        t = end.min(edge);
                    }
                }
            }
        }
        at += len;
    }
    for x in &mut out {
        x.0 = x.0.clamp(0.0, 1.0);
    }
    out
}

/// A simulated card under the demo's load: its model runs at the load's busy
/// share and intensity with the values read from the card, and counts the work
/// and the first failure of the step running.
pub(crate) struct SimLoad {
    pub id: String,
    pub card: SimCard,
    pub settings: sim::Settings,
    /// The first failure in the step running.
    pub trouble: Option<Trouble>,
    /// Over the step: the busy share times the clock, summed over time, and
    /// the time, s.
    work: (f64, f64),
    /// The step running paces frames: each frame is the same work, so a
    /// faster clock finishes it sooner and the card idles longer.
    paced: bool,
    /// What the step running works with.
    kind: LoadKind,
    /// How hard its work is, against full compute.
    hard: f64,
    /// The clock the load's busy shares are meant at: the stock card's at
    /// half load, MHz.
    pace_mhz: f64,
}

impl SimLoad {
    /// The model of card `id`, if it is a simulated card. Its chip is the same
    /// in every run; when it fails is drawn from `seed`.
    pub fn of(id: &str, seed: u64) -> Option<Self> {
        let p = sim::backend::preset_of(id)?;
        let chip = sim::Chip::typical(p, sim::backend::chip_seed(p));
        let card = SimCard::with_chip(chip, seed);
        let half = Demand { busy: 0.5, activity: 1.0, kind: LoadKind::Compute };
        let pace_mhz = card.read(&sim::Settings::default(), half).clock_mhz;
        Some(Self { id: id.into(), card, settings: sim::Settings::default(), trouble: None, work: (0.0, 0.0), paced: false, kind: LoadKind::Compute, hard: 1.0, pace_mhz })
    }

    /// Takes the values on the card as the GPU service reads them.
    pub fn follow(&mut self, s: &AppState) {
        let listing = s.gpu.list(crate::gpu::context(s));
        if let Some(g) = listing.gpus.iter().find(|g| g.id == self.id) {
            self.settings = sim::Settings::of(g, self.card.preset());
        }
    }

    /// `dt` seconds at `busy` (0–1) and `intensity`; `running`: a step runs.
    pub fn advance(&mut self, dt: f64, busy: f64, intensity: f64, running: bool) {
        let now = self.card.last().clock_mhz;
        let busy = if self.paced && now > 0.0 { (busy * self.pace_mhz / now).clamp(0.0, 1.0) } else { busy };
        let d = Demand { busy, activity: intensity * self.hard, kind: self.kind };
        let (r, trouble) = self.card.advance(dt, &self.settings, d);
        if running {
            self.work.0 += busy * r.clock_mhz * dt;
            self.work.1 += dt;
            self.trouble = self.trouble.or(trouble);
        }
    }

    /// A step of `kind` starts.
    pub fn begin(&mut self, kind: StepKind) {
        self.trouble = None;
        self.work = (0.0, 0.0);
        self.kind = match kind {
            _ if kind.full_power() => LoadKind::FullPower,
            _ if kind.work() == Work::Rays => LoadKind::RayTracing,
            _ => LoadKind::Compute,
        };
        self.hard = if kind == StepKind::Heavy { self.card.preset().power.heavy } else { 1.0 };
        self.paced = matches!(kind, StepKind::Frames60 | StepKind::Frames144 | StepKind::Frames240 | StepKind::Game);
    }

    /// The step's work per second, in the demo's unit (100,000 fully busy at
    /// 1950 MHz).
    pub fn work_per_s(&self) -> f64 {
        if self.work.1 > 0.0 { (100_000.0 * self.work.0 / self.work.1 / 1950.0).round() } else { 0.0 }
    }

    pub fn mem_gbps(&self) -> f64 {
        (self.card.memory_gbps(&self.settings) * 10.0).round() / 10.0
    }

    /// The model's last reading as a sample.
    pub fn sample(&self, at_ms: i64) -> Sample {
        let r = self.card.last();
        let one = |v: f64| (v * 10.0).round() / 10.0;
        Sample {
            at_ms,
            clock_mhz: Some(r.clock_mhz),
            mem_clock_mhz: Some(r.mem_clock_mhz),
            voltage_mv: Some(r.voltage_mv.round()),
            power_w: Some(one(r.power_w)),
            temp_c: Some(one(r.temp_c)),
            hotspot_c: r.hotspot_c.map(one),
            mem_temp_c: Some(one(r.mem_temp_c)),
            load_pct: Some(r.load_pct),
            power_limit_w: Some(self.card.power_limit(&self.settings)),
            power_capped: (self.card.preset().maker == sim::Maker::Nvidia).then_some(r.reasons.power_cap),
            pin_a: None,
        }
    }

    /// The failure that ends the step as the worker reports it: a hang or a
    /// lost device (wrong results come with the step's counts instead).
    pub fn failed(&self) -> Option<Event> {
        let (kind, message) = match self.trouble? {
            Trouble::WrongResults => return None,
            Trouble::Hang => (FailKind::Hang, "the card stopped answering (simulated)"),
            Trouble::DeviceLost => (FailKind::DeviceLost, "the driver reset the card: device lost (simulated)"),
        };
        Some(Event::Failed { kind, message: message.into() })
    }
}

/// The wrong result a step reports.
fn wrong_result(errors: &mut Errors, work: Work) {
    errors.bits = 1 << 9;
    match work {
        Work::Compute => {
            errors.wrong_words = 1;
            errors.copies_differ = 1;
            errors.first = Some("job 18433 copy 1 word 0: 5a3c91e7, should be 5a3c93e7".into());
        }
        Work::Scene => {
            errors.frame_words = 1;
            errors.first = Some("rendered picture: 1 word wrong from word 2830417, bits 00000200".into());
        }
        Work::Rays => {
            errors.frame_words = 1;
            errors.first = Some("traced picture: 1 word wrong from word 461337, bits 00000200".into());
        }
    }
}

struct DemoStep {
    index: usize,
    kind: StepKind,
    seconds: u32,
    t0: Instant,
    busy: Vec<(f64, f64)>,
    sent: usize,
    last_tick: Instant,
    dispatches: u64,
    /// The clock under load over the step, MHz × s, and those seconds.
    clocks: (f64, f64),
    errors: Errors,
    stop: bool,
}

/// The simulated load.
pub struct DemoLoad {
    rng: Rng,
    /// The run's frames are seeded from it, the same for every step of a kind,
    /// as the worker's are.
    frames: u64,
    pending: VecDeque<Event>,
    step: Option<DemoStep>,
    load: f64,
    temp: f64,
    boost: f64,
    intensity: f64,
    last: Instant,
    gone: bool,
    /// The automatic tuning's values, when it drives the load.
    values: Option<DemoCard>,
    /// The AMD demo card's load (a test on it, not a search).
    amd: bool,
    /// The card's power limit as the GPU service reads it, and its power as
    /// last read, W.
    limit_w: Option<f64>,
    power_w: f64,
    /// A simulated card's model, when the load runs on one.
    sim: Option<SimLoad>,
}

impl DemoLoad {
    pub fn new(seed: u64) -> Self {
        Self {
            rng: Rng::new(seed),
            frames: seed,
            pending: VecDeque::new(),
            step: None,
            load: 0.0,
            temp: 41.0,
            boost: 0.0,
            intensity: 1.0,
            last: Instant::now(),
            gone: false,
            values: None,
            amd: false,
            limit_w: None,
            power_w: 0.0,
            sim: None,
        }
    }

    /// The load of the tuning's demo: it follows `values`, and its wrong results
    /// come from them instead of the test's demo step.
    pub fn tuned(seed: u64, values: DemoCard) -> Self {
        Self { values: Some(values), ..Self::new(seed) }
    }

    /// A test's load on demo card `card`: the AMD one reads like an AMD card,
    /// a simulated one runs its model.
    pub fn for_card(mut self, card: &str) -> Self {
        let seed = u64::from(self.rng.next_u32());
        Self { amd: card == AMD_CARD, sim: SimLoad::of(card, seed), ..self }
    }

    fn values(&self) -> DemoValues {
        let v = match &self.values {
            Some(v) => *crate::state::lock(v),
            None if self.amd => DemoValues { amd_top: Some(AMD_TOP), ..DemoValues::default() },
            None => DemoValues::default(),
        };
        DemoValues { power_limit_w: if v.amd_top.is_some() { Some(AMD_LIMIT_W) } else { self.limit_w }, ..v }
    }

    /// The card follows the load: temperature with a time constant of 20 s, the
    /// clock with a short boost after an idle stretch (description 8.3, B).
    fn advance(&mut self) {
        let dt = self.last.elapsed().as_secs_f64();
        self.last = Instant::now();
        let (now, power) = match &self.step {
            Some(s) => {
                let k = ((s.t0.elapsed().as_millis() / 100) as usize).min(s.busy.len().saturating_sub(1));
                // Utilisation is what the driver saw over about a second.
                let from = k.saturating_sub(9);
                let window = &s.busy[from..=k.min(s.busy.len().saturating_sub(1))];
                let n = window.len().max(1) as f64;
                (
                    window.iter().map(|x| x.0).sum::<f64>() / n,
                    window.iter().map(|x| x.1).sum::<f64>() / n,
                )
            }
            None => (0.0, 1.0),
        };
        if self.load < 0.05 && now > 0.5 {
            self.boost = 45.0;
        }
        self.boost = (self.boost - 25.0 * dt).max(0.0);
        self.load = now;
        let full_power = self.step.as_ref().is_some_and(|s| s.kind.full_power());
        self.intensity = power * if full_power { FULL_POWER } else { 1.0 };
        let target = 38.0 + 40.0 * now * power;
        self.temp += (target - self.temp) * (dt / 20.0).min(1.0);
        let clock = reading(0, now, self.temp, self.boost, 0.0, self.intensity, self.values()).clock_mhz;
        if let (Some(s), Some(clock)) = (self.step.as_mut(), clock.filter(|_| now > 0.05)) {
            s.clocks = (s.clocks.0 + clock * dt, s.clocks.1 + dt);
        }
        let running = self.step.is_some();
        if let Some(sim) = self.sim.as_mut() {
            sim.advance(dt, now, power, running);
            // The card's live values on the Performance page follow the load.
            sim::backend::under_load(&sim.id, sim.card.last());
        }
    }

    fn tick(&mut self) {
        // A simulated card that hung or lost its device ends the step.
        if self.step.is_some()
            && let Some(e) = self.sim.as_ref().and_then(SimLoad::failed)
        {
            self.pending.push_back(e);
            self.step = None;
            return;
        }
        let Some(s) = self.step.as_mut() else { return };
        let el = s.t0.elapsed().as_secs_f64();
        let upto = ((el * 10.0) as usize).min(s.busy.len());
        let trace: Vec<u8> = s.busy[s.sent.min(upto)..upto].iter().map(|x| (x.0 * 100.0).round() as u8).collect();
        s.dispatches += trace.iter().map(|b| u64::from(*b) / 4).sum::<u64>();
        s.sent = upto;
        let v = self.values.as_ref().map(|v| *crate::state::lock(v));
        let wrong = match (&self.sim, v) {
            // A simulated card: its chip decides.
            (Some(sim), _) => sim.trouble == Some(Trouble::WrongResults),
            // The tuning's demo: too high an offset fails halfway through a step.
            (None, Some(v)) => {
                (v.core_offset > UNSTABLE_ABOVE || v.mem_offset > MEMORY_FAILS || v.volt_offset < AMD_UNSTABLE_BELOW)
                    && el >= f64::from(s.seconds) * 0.5
            }
            (None, None) => s.index == ERROR_AT.0 && el >= f64::from(s.seconds) * ERROR_AT.1,
        };
        if wrong && !s.errors.any() {
            wrong_result(&mut s.errors, s.kind.work());
        }
        let phase = if s.busy[upto.saturating_sub(1)..upto].first().is_some_and(|x| x.0 < 0.02) { "idle" } else { "frames" };
        self.pending.push_back(Event::Tick {
            index: s.index,
            t_ms: (el * 1000.0) as u64,
            phase: phase.into(),
            dispatches: s.dispatches,
            errors: s.errors.clone(),
            trace,
        });
        if el >= f64::from(s.seconds) || s.stop {
            let busy_pct = s.busy[..upto].iter().map(|x| x.0).sum::<f64>() / upto.max(1) as f64 * 100.0;
            // The work follows the clock the card ran.
            let v = v.unwrap_or_default();
            let top = if v.amd_top.is_some() { AMD_TOP } else { 1950.0 };
            let speed = if s.clocks.1 > 0.0 { s.clocks.0 / s.clocks.1 / top } else { 1.0 };
            let memory = matches!(s.kind, StepKind::Memory | StepKind::Heavy | StepKind::Loading);
            let work = s.kind.work();
            let frames = if work == Work::Compute { 0 } else { (busy_pct / 100.0 * el * 1000.0 / DEMO_FRAME_MS).round() as u64 };
            let (work_per_s, mem_gbps) = match &self.sim {
                Some(sim) => (sim.work_per_s(), sim.mem_gbps()),
                None => ((100_000.0 * busy_pct / 100.0 * speed).round(), (memory_gbps(v.mem_offset) * 10.0).round() / 10.0),
            };
            self.pending.push_back(Event::StepDone {
                index: s.index,
                errors: s.errors.clone(),
                dispatches: s.dispatches,
                busy_pct: (busy_pct * 10.0).round() / 10.0,
                stopped: s.stop,
                work_per_s,
                mem_gbps: memory.then_some(mem_gbps),
                work,
                frames,
                note: None,
            });
            self.step = None;
        }
    }
}

impl Load for DemoLoad {
    fn send(&mut self, c: &Command) -> Result<(), String> {
        match c {
            Command::Start { card, .. } => {
                let amd = card.vendor == u32::from(Vendor::Amd.pci_id());
                let (id, name) = match &self.sim {
                    Some(sim) => (sim.id.clone(), sim::backend::card_name(sim.card.preset())),
                    None if amd => (AMD_CARD.into(), AMD_NAME.into()),
                    None => (String::new(), "Demo NVIDIA GPU".into()),
                };
                let (device, matched) = device(&Card {
                    id,
                    name,
                    vendor: Some(if amd { Vendor::Amd } else { Vendor::Nvidia }),
                    identity: Default::default(),
                    from: super::cards::From::Service,
                })?;
                self.pending.push_back(Event::Ready {
                    device,
                    matched,
                    setup: Setup {
                        capacity: 65_536,
                        iters: 2_048,
                        full_ms: 4.1,
                        gather_ms: 22.5,
                        memory_mib: 1024,
                        seeds: 4,
                        in_flight: 3,
                        scene: Some(frame_setups().0),
                        scene_note: None,
                        rays: Some(frame_setups().1),
                        rays_note: None,
                        // One mix, so none has to be tried.
                        power: vec![PowerSetup { iters: 2_048, ms: 8.0 }],
                        power_note: None,
                    },
                });
            }
            Command::Step { index, kind, seconds } => {
                // The tuning's real-game step: the demo plays at 60 fps.
                let shape = if *kind == StepKind::Game { StepKind::Frames60 } else { *kind };
                if let Some(sim) = self.sim.as_mut() {
                    sim.begin(*kind);
                }
                self.step = Some(DemoStep {
                    index: *index,
                    kind: *kind,
                    seconds: *seconds,
                    t0: Instant::now(),
                    busy: buckets(shape, *seconds, self.frames),
                    sent: 0,
                    last_tick: Instant::now(),
                    dispatches: 0,
                    clocks: (0.0, 0.0),
                    errors: Errors::default(),
                    stop: false,
                });
            }
            Command::Stop => {
                if let Some(s) = self.step.as_mut() {
                    s.stop = true;
                }
            }
            Command::Quit => self.gone = true,
            Command::List | Command::Mix { .. } => {}
        }
        Ok(())
    }

    fn next(&mut self, wait: Duration) -> Next {
        if let Some(e) = self.pending.pop_front() {
            return Next::Event(e);
        }
        if self.gone {
            return Next::Gone("ended".into());
        }
        std::thread::sleep(wait.min(Duration::from_millis(50)));
        self.advance();
        if self.step.as_ref().is_some_and(|s| s.last_tick.elapsed() >= Duration::from_millis(250) || s.stop) {
            if let Some(s) = self.step.as_mut() {
                s.last_tick = Instant::now();
            }
            self.tick();
        }
        match self.pending.pop_front() {
            Some(e) => Next::Event(e),
            None => Next::Quiet,
        }
    }

    fn end(&mut self, _why: &str) {
        self.gone = true;
    }

    fn kill(&mut self) {
        self.gone = true;
    }

    /// The demo's Astral has pins that share its power, as on the GPU page.
    fn pins(&mut self, _s: &AppState, plugs: &Plugs) -> Vec<Option<PinAmps>> {
        let astral = self.sim.is_none() && self.values().amd_top.is_none();
        plugs.plugs.iter().enumerate().map(|(i, p)| (i == 0 && astral && p.of_card).then(|| gpu_sensors::demo_pins(self.power_w))).collect()
    }

    fn reading(&mut self, s: &AppState, card: &Card) -> Option<Sample> {
        if let Some(sim) = self.sim.as_mut() {
            sim.follow(s);
        }
        self.advance();
        if let Some(sim) = &self.sim {
            return Some(sim.sample(reading_ms()));
        }
        let jitter = (self.rng.unit() - 0.5) * 20.0;
        self.limit_w = super::cards::read(s, card).and_then(|r| r.power_limit_w);
        let r = reading(reading_ms(), self.load, self.temp, self.boost, jitter, self.intensity, self.values());
        self.power_w = r.power_w.unwrap_or(0.0);
        Some(r)
    }
}

/// A finished Quick run on the demo card, passed, with a coverage that shows
/// what a real one looks like (a demo run started on the page shows errors).
pub fn finished_run(card_id: &str, card_name: &str) -> RunRecord {
    let start = now_ms() - 26 * 3600 * 1000;
    let steps: Vec<StepRecord> = Preset::Quick.steps().into_iter().map(|(k, s)| StepRecord::new(k, s)).collect();
    let mut run = RunRecord::new(
        super::control::run_id(start),
        card_id.into(),
        card_name.into(),
        Some("quick".into()),
        steps,
        7,
        start,
    );
    run.vendor = Some(Vendor::Nvidia);
    run.matched = Some(Matched::Uuid);
    let mut load = DemoLoad::new(11);
    let mut t = start;
    for i in 0..run.steps.len() {
        let (kind, seconds) = (run.steps[i].kind, run.steps[i].seconds);
        run.open_step(i, t, None);
        let b = buckets(kind, seconds, 100 + i as u64);
        let mut temp = load.temp;
        let hard = if kind.full_power() { FULL_POWER } else { 1.0 };
        let card = DemoValues { power_limit_w: Some(575.0), ..DemoValues::default() };
        let mut taken = Vec::new();
        for k in (0..b.len()).step_by(5) {
            let w = &b[k.saturating_sub(5)..=k];
            let l = w.iter().map(|x| x.0).sum::<f64>() / w.len() as f64;
            temp += (38.0 + 40.0 * l - temp) * 0.025;
            let jitter = (load.rng.unit() - 0.5) * 20.0;
            let s = reading(t + k as i64 * 100, l, temp, 0.0, jitter, hard, card);
            run.steps[i].coverage.add(&s);
            taken.push((k as f64 / 10.0, s));
        }
        run.steps[i].measured = Some(super::control::averages(&taken, 60_000.0, None));
        load.temp = temp;
        run.steps[i].dispatches = 4_000 + 120 * u64::from(seconds);
        run.steps[i].busy_pct = Some(60.0);
        t += i64::from(seconds) * 1000;
        run.close_step(i, &Outcome::Done, t);
    }
    run.finish(t);
    run
}

/// A crash record as the watcher makes them: a driver reset while a game ran.
pub fn crash(card_id: &str, card_name: &str) -> CrashRecord {
    let at = now_ms() - 3 * 3600 * 1000;
    let readings: Vec<Sample> = (0..12)
        .map(|k| {
            let mut s = reading(at - (11 - k) * 1000, 0.92, 72.0, 0.0, if k == 11 { -105.0 } else { 0.0 }, 1.0, DemoValues::default());
            s.voltage_mv = Some(if k == 11 { 875.0 } else { 893.0 });
            s
        })
        .collect();
    let event = LogEvent::NvidiaXid {
        pci: PciAddr::parse("0000:01:00"),
        xid: 79,
        pid: Some(4242),
        process: Some("aces".into()),
    };
    let last = readings.last().copied();
    CrashRecord {
        id: super::control::run_id(at),
        at_ms: at,
        source: "kernel log".into(),
        summary: crash_summary(&event, last.as_ref(), Some("War Thunder")),
        event,
        card_id: Some(card_id.into()),
        card_name: Some(card_name.into()),
        readings,
        last,
        game: Some("War Thunder".into()),
        test: None,
        text: "NVRM: Xid (PCI:0000:01:00): 79, pid=4242, name=aces, GPU has fallen off the bus.".into(),
        repeats: 0,
        last_ms: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_demo_load_follows_the_patterns() {
        // 60 fps frames: busy between frames, never all the time.
        let b = buckets(StepKind::Frames60, 10, 3);
        let mean = b.iter().map(|x| x.0).sum::<f64>() / b.len() as f64;
        assert!(mean > 0.2 && mean < 0.95, "{mean}");
        // Bursts after idle: idle first, then full.
        let b = buckets(StepKind::BurstAfterIdle, 36, 3);
        assert!(b[..100].iter().all(|x| x.0 == 0.0));
        assert!(b.iter().any(|x| x.0 == 1.0));
    }

    /// Two measurements in one run compare the card, not two loads.
    #[test]
    fn a_runs_steps_of_a_kind_have_the_same_frames() {
        let step = |l: &mut DemoLoad, index: usize| {
            l.send(&Command::Step { index, kind: StepKind::Frames60, seconds: 15 }).unwrap();
            l.step.take().unwrap().busy
        };
        let mut a = DemoLoad::new(1);
        let first = step(&mut a, 0);
        assert_eq!(first, step(&mut a, 7));
        assert_ne!(first, step(&mut DemoLoad::new(2), 0), "another run has others");
    }

    #[test]
    fn the_tuned_demo_card_follows_its_values() {
        let stock = reading(0, 1.0, 50.0, 0.0, 0.0, 1.0, DemoValues::default());
        // Efficient: a limit at the stock clock and an offset: same clock, less
        // voltage, less power.
        let eff = reading(0, 1.0, 50.0, 0.0, 0.0, 1.0, DemoValues { core_offset: 90.0, clock_limit: Some(1950.0), ..DemoValues::default() });
        assert_eq!(eff.clock_mhz, stock.clock_mhz);
        assert!(eff.voltage_mv < stock.voltage_mv && eff.power_w < stock.power_w);
        // Faster: higher clock at the same voltage, more power.
        let fast = reading(0, 1.0, 50.0, 0.0, 0.0, 1.0, DemoValues { core_offset: 90.0, clock_limit: None, ..DemoValues::default() });
        assert_eq!(fast.clock_mhz, Some(2040.0));
        assert_eq!(fast.voltage_mv, stock.voltage_mv);
        assert!(fast.power_w > stock.power_w);
        // The memory: faster up to its best offset, then slower.
        assert!(memory_gbps(300.0) > memory_gbps(0.0));
        assert!(memory_gbps(MEMORY_BEST + 50.0) < memory_gbps(MEMORY_BEST) * 0.995);
    }

    /// The AMD demo card shows the voltage stop: at stock it never reads above
    /// its curve at the stock top clock; a top clock raised by one step of
    /// "Faster" reads above that plus the tolerance under a light load, and a
    /// voltage offset lowers it again.
    #[test]
    fn the_amd_demo_card_runs_at_more_voltage_with_a_higher_top_clock() {
        let amd = |top: f64, volt_offset: f64, load: f64, intensity: f64, boost: f64, jitter: f64| {
            let v = DemoValues { amd_top: Some(top), volt_offset, ..DemoValues::default() };
            amd_reading(0, load, 60.0, boost, jitter, intensity, top, v)
        };
        let ceiling = amd_curve_mv(AMD_TOP).round();
        for (load, intensity) in [(0.3, 1.0), (1.0, 1.0), (1.0, 1.45), (0.8, 0.8)] {
            for (boost, jitter) in [(0.0, -10.0), (45.0, 10.0)] {
                assert!(amd(AMD_TOP, 0.0, load, intensity, boost, jitter).voltage_mv.unwrap() <= ceiling);
            }
        }
        let light = amd(AMD_TOP + 25.0, 0.0, 0.3, 1.0, 0.0, -10.0);
        assert_eq!(light.clock_mhz, Some(AMD_TOP + 25.0));
        assert!(light.voltage_mv.unwrap() > ceiling + 6.0, "{light:?}");
        assert!(amd(AMD_TOP, -40.0, 1.0, 1.0, 0.0, 0.0).voltage_mv.unwrap() < ceiling - 30.0);
    }

    #[test]
    fn the_seeded_run_passed_with_coverage() {
        let r = finished_run("demo:gpu0", "Demo NVIDIA GPU");
        assert_eq!(r.state, candela_gputest::journal::State::Pass);
        let c = r.coverage();
        assert!(c.has_voltage() && c.cells.len() > 5 && c.seconds() > 200.0);
        let crash = crash("demo:gpu0", "Demo NVIDIA GPU");
        assert!(crash.summary.contains("while War Thunder ran"), "{}", crash.summary);
        assert!(crash.summary.contains("875 mV"), "{}", crash.summary);
    }
}
