//! Simulated graphics cards that behave like real ones, for demo mode and the
//! tests of the automatic tuning. Nothing here reaches a card: the numbers
//! describe made-up cards in memory only, and they are never used as defaults,
//! limits or starting values on a real card (description 11).
//!
//! The data and the facts the model rests on are in
//! `docs/protocols/gpu-vf-curves.md` (its section 12, "How to model it"); each
//! card in [`cards`] says where its numbers come from and which are guesses.
//!
//! - **The curve** (NVIDIA): a fixed voltage grid with a stock clock at each
//!   point, rebuilt from the description's tables (4.1, 4.2) on 15 MHz bins
//!   (Blackwell 7.5 MHz). A core offset adds the same MHz to every point except
//!   the placeholders below 500 MHz; the card's maximum clock caps every point;
//!   a clock limit makes every point above it run at the limit, so the card
//!   takes the lowest voltage that reaches it (a flattened curve, 12.4).
//!   Temperature bins take 15 MHz per 5 °C off every point (8.1).
//! - **The curve** (AMD): no point table. The firmware picks the voltage for a
//!   clock from its own curve; a voltage offset moves that curve down, a highest
//!   core clock (RDNA 1 to 3) caps it, a clock offset (RDNA 4) moves it sideways
//!   (12.11). The firmware never runs a clock whose voltage is above its maximum.
//! - **Operating point** (12.5): under load the card takes the highest clock its
//!   curve, the clock limit, its maximum clock, its default voltage limit and
//!   the power budget allow, never below the load voltage floor (7.3).
//! - **Power** (7.2, 12.6): board power = S + a·k·f·V², f in MHz and V in volts,
//!   with S and k per card and `a` the load's activity (busy share times how hard
//!   the work is). Idle is its own reading. Temperature's own effect on power
//!   (leakage) isn't in the model: no source separates it (question 5).
//! - **Power limit** (12.7): the card steps down the curve until the power is
//!   within the limit, so an undervolt on a power-limited card raises the clock
//!   at the same power.
//! - **Heat** (12.8): the temperature follows the power with the cooler's lag
//!   (one time constant per card); at the card's slowdown temperature a heat
//!   budget falls below the power until the temperature holds, as the RTX 3090
//!   of this machine did (5.2): its clock fell in 15–30 MHz steps while the power
//!   went from 345 to 270 W. A lighter load is under the budget at once, so the
//!   clock comes back within a reading. AMD cards slow down at their junction
//!   (hot spot) limit of 110 °C. The fan follows the temperature (shown only:
//!   each card's heating constants are fitted with its fan as it ran).
//! - **Silicon** ([`Chip`], 12.9 and 12.10): each card has a hidden headroom
//!   drawn from the spread real samples show. Run beyond it, the card first
//!   gives wrong results, sooner the larger the shortfall (an hour at a fraction
//!   of a bin, seconds at three bins); far beyond, the driver resets or the card
//!   hangs. Partial load and load changes make it fail more often.
//! - **Memory** (10): faster with its offset up to a hidden best, then slower
//!   (error detection and retries); GDDR7 gives wrong results further up.
//!
//! The work a card does follows its clock and how busy it is; the caller counts
//! it. [`LoadKind`] says what kind of work runs.
//!
//! Credit: the RTX 5060 Ti, RTX 3060, RTX 2060 Super and RTX 3070 power fits and
//! the RTX 5060 Ti curve come from the Headroom data set by Zi Chen Raymond
//! Chuang (CC BY 4.0, doi 10.5281/zenodo.24333433); the published undervolt
//! results from the undervolt results data set of techfuelhq.com (CC BY 4.0),
//! each row naming its original source. Both through the description, which
//! cites them as [HR] and [TF].

pub mod backend;
pub mod cards;
mod chip;

pub use backend::SimBackend;
pub use cards::{Amd, AmdClock, Heat, Memory, Nvidia, Power, Preset};
pub use chip::Chip;

use crate::model::{Control, GpuReading, Setting};

/// Who made the chip: the curve and the settings work differently.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Maker {
    Nvidia,
    Amd,
}

/// The kind of work the card runs. Each kind has its own sensitivity to a
/// chip's headroom: in 6.1 an RTX 3090 failed a ray-tracing benchmark 15 to
/// 30 MHz below the clock a game held. The callers pass the kind with each
/// [`Demand`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LoadKind {
    /// Compute shaders that check their own results, and rendered scenes.
    #[default]
    Compute,
    /// The stability test's full-power load: it takes the card to its power
    /// limit.
    FullPower,
    /// Traced rays.
    RayTracing,
}

impl LoadKind {
    /// How much less headroom the chip has under this kind of work, MHz.
    pub fn cut_mhz(self, chip: &Chip) -> f64 {
        match self {
            LoadKind::Compute => 0.0,
            LoadKind::FullPower => chip.full_cut_mhz,
            LoadKind::RayTracing => chip.rt_cut_mhz,
        }
    }

    /// Its power at the same busy share and clock, against compute's. Full
    /// power's is a guess that takes every card here to its limit: on an RTX 3090
    /// the real load ran at the limit at 0.75 to 0.9 of the lighter load's clock.
    pub fn activity(self) -> f64 {
        match self {
            LoadKind::Compute | LoadKind::RayTracing => 1.0,
            LoadKind::FullPower => 1.3,
        }
    }
}

/// The values set on the card, as its driver holds them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Settings {
    /// NVIDIA: MHz added to every point of the curve. AMD RDNA 4: the clock
    /// offset that moves the curve sideways.
    pub core_offset: f64,
    /// NVIDIA: the clock limit (`None`: none). AMD RDNA 1 to 3: the highest core
    /// clock (`None`: stock).
    pub clock_limit: Option<f64>,
    /// NVIDIA: the memory offset in NVML's unit; AMD: MHz above the stock
    /// highest memory clock, in the overdrive table's unit.
    pub mem_offset: f64,
    /// The power limit, W (`None`: the default).
    pub power_limit_w: Option<f64>,
    /// AMD: the voltage offset, mV (0 or below).
    pub volt_offset_mv: f64,
}

impl Settings {
    /// The values on a simulated card as its reading states them (the fake
    /// backend's controls, which [`backend`] builds from the preset).
    pub fn of(r: &GpuReading, p: &Preset) -> Settings {
        let cur = |s: Setting| r.control(s).and_then(Control::range).map(|x| x.current);
        let power = cur(Setting::PowerLimit);
        match p.maker {
            Maker::Nvidia => Settings {
                core_offset: cur(Setting::CoreOffset).unwrap_or(0.0),
                clock_limit: cur(Setting::CoreClockMax).filter(|v| !crate::is_no_limit(*v)),
                mem_offset: cur(Setting::MemOffset).unwrap_or(0.0),
                power_limit_w: power,
                volt_offset_mv: 0.0,
            },
            Maker::Amd => Settings {
                core_offset: cur(Setting::CoreOffset).unwrap_or(0.0),
                clock_limit: cur(Setting::CoreClockMax),
                mem_offset: cur(Setting::MemOffset).unwrap_or(0.0),
                // AMD's power limit is a share of the card's own, in %.
                power_limit_w: power.map(|pct| p.power.default_w * (1.0 + pct / 100.0)),
                volt_offset_mv: cur(Setting::Voltage).unwrap_or(0.0),
            },
        }
    }
}

/// What runs on the card now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Demand {
    /// The share of the time the card is busy, 0–1.
    pub busy: f64,
    /// How hard the work is while busy: 1 is full compute (the activity each
    /// card's `k` is fitted to), lighter work less, the heaviest a little more.
    pub activity: f64,
    pub kind: LoadKind,
}

impl Demand {
    pub const IDLE: Demand = Demand { busy: 0.0, activity: 1.0, kind: LoadKind::Compute };

    /// Full load of `kind`.
    pub fn full(kind: LoadKind) -> Demand {
        Demand { busy: 1.0, activity: 1.0, kind }
    }
}

/// What holds the clock down, as NVML's flags name them (5.2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reasons {
    pub idle: bool,
    /// The power limit (NVML's software power cap).
    pub power_cap: bool,
    /// The heat budget (NVML's software thermal slowdown).
    pub thermal: bool,
    /// The clock limit set on the card (NVML's applications clocks setting).
    pub clock_limit: bool,
}

impl Reasons {
    /// As NVML's bit mask: 0x1 idle, 0x2 applications clocks, 0x4 software power
    /// cap, 0x20 software thermal slowdown.
    pub fn nvml_mask(&self) -> u64 {
        u64::from(self.idle) | u64::from(self.clock_limit) << 1 | u64::from(self.power_cap) << 2 | u64::from(self.thermal) << 5
    }
}

/// One reading of a simulated card.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reading {
    pub clock_mhz: f64,
    /// The core voltage applied (the curve's point, or the load floor).
    pub voltage_mv: f64,
    pub power_w: f64,
    pub temp_c: f64,
    /// AMD's junction temperature; NVIDIA's isn't read (8.1).
    pub hotspot_c: Option<f64>,
    pub mem_temp_c: f64,
    pub mem_clock_mhz: f64,
    pub fan_pct: f64,
    pub load_pct: f64,
    pub reasons: Reasons,
    /// How far the clock is beyond what the chip holds at this voltage, MHz
    /// (0 or below: stable). Hidden from the card's readings; for tests.
    pub shortfall_mhz: f64,
}

/// How a simulated card fails (9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// The work's results are wrong (the self-check finds them).
    WrongResults,
    /// The card stops answering (a freeze).
    Hang,
    /// The driver resets and the application loses its device.
    DeviceLost,
}

/// The mean time to a failure at `shortfall` MHz beyond the chip's headroom,
/// seconds: about an hour at a fraction of a bin, minutes at one bin, seconds at
/// three (12.10: "within the first seconds to minutes at a large shortfall,
/// after 10 minutes to 2 hours at a small one").
pub fn mean_time_to_fail_s(shortfall: f64) -> f64 {
    3600.0 * (-shortfall / 6.0).exp()
}

/// An AMD chip's voltage shortfall as the MHz shortfall [`mean_time_to_fail_s`]
/// takes: 10 mV short fails within minutes to the better part of an hour, as an
/// RX 7900 XT that held 1040 mV and "sometimes crashed" at 1030 (6.2); 25 mV
/// within a minute, as −125 mV failed within 20 minutes on an RX 9070 XT that
/// held −75 (D7). Calibrated, not measured.
pub const AMD_MHZ_PER_MV: f64 = 1.0;

/// A small seeded random generator (splitmix64), so a simulated card behaves
/// the same for the same seed.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed ^ 0x9E37_79B9_7F4A_7C15)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in [0, 1).
    pub fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// A point the card can run: its clock, the voltage applied and the curve's
/// voltage for it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Point {
    clock: f64,
    mv: f64,
}

/// A simulated card: a chip and its state (temperature, heat budget).
#[derive(Clone, Debug)]
pub struct SimCard {
    pub chip: Chip,
    temp: f64,
    /// The heat budget while the card slows down for heat, W.
    heat_budget: Option<f64>,
    last_busy: f64,
    rng: Rng,
    last: Reading,
    /// A driver that takes NVIDIA's clock limit and doesn't act on it: the
    /// card runs as if none were set (what a search must notice by itself,
    /// because the limit can't be read back).
    pub ignores_clock_limit: bool,
}

impl SimCard {
    /// A card of `preset` with a chip drawn from `seed`, idle and at its idle
    /// temperature.
    pub fn new(preset: &'static Preset, seed: u64) -> Self {
        Self::with_chip(Chip::draw(preset, seed), seed)
    }

    pub fn with_chip(chip: Chip, seed: u64) -> Self {
        let p = chip.preset;
        let temp = p.heat.t0_c + p.heat.c_per_w * p.power.idle_w;
        let mut c = SimCard { chip, temp, heat_budget: None, last_busy: 0.0, rng: Rng::new(seed.rotate_left(17) ^ 0x51u64), last: Reading::default(), ignores_clock_limit: false };
        c.last = c.read(&Settings::default(), Demand::IDLE);
        c
    }

    pub fn preset(&self) -> &'static Preset {
        self.chip.preset
    }

    pub fn temp(&self) -> f64 {
        self.temp
    }

    /// Puts the card at `temp` (°C), as if it had run until then.
    pub fn set_temp(&mut self, temp: f64) {
        self.temp = temp;
    }

    /// The last reading [`SimCard::advance`] gave.
    pub fn last(&self) -> Reading {
        self.last
    }

    /// The power limit with `s`, W.
    pub fn power_limit(&self, s: &Settings) -> f64 {
        let p = &self.preset().power;
        s.power_limit_w.unwrap_or(p.default_w).clamp(p.min_w, p.max_w)
    }

    /// The reading now, without moving time on.
    pub fn read(&self, s: &Settings, d: Demand) -> Reading {
        let p = self.preset();
        let busy = d.busy.clamp(0.0, 1.0);
        let mem_clock = p.memory.load_mhz + self.mem_clock_shift(s);
        if busy < 0.05 {
            let (clock, mv) = p.idle();
            let power = p.power.idle_w;
            return Reading {
                clock_mhz: clock,
                voltage_mv: mv,
                power_w: power,
                temp_c: self.temp,
                hotspot_c: p.heat.hotspot(self.temp, power),
                mem_temp_c: self.temp + p.heat.mem_above(power),
                mem_clock_mhz: p.memory.idle_mhz,
                fan_pct: p.heat.fan_pct(self.temp),
                load_pct: (busy * 100.0).round(),
                reasons: Reasons { idle: true, ..Reasons::default() },
                shortfall_mhz: f64::NEG_INFINITY,
            };
        }
        let activity = busy * d.activity * d.kind.activity();
        let points = self.points(s, self.temp);
        let limit = self.power_limit(s);
        let budget = self.heat_budget.map_or(limit, |b| b.min(limit));
        let power_of = |pt: &Point| p.power.at(pt.clock, pt.mv, activity);
        let top = points.last().copied().unwrap_or(Point { clock: p.idle().0, mv: p.idle().1 });
        let chosen = points.iter().rev().find(|pt| power_of(pt) <= budget).copied().or_else(|| points.first().copied()).unwrap_or(top);
        let held_back = chosen.clock < top.clock;
        let reasons = Reasons {
            idle: false,
            power_cap: held_back && power_of(&top) > limit && self.heat_budget.is_none_or(|b| b >= limit),
            thermal: held_back && self.heat_budget.is_some_and(|b| b < limit),
            clock_limit: self.locked(s).is_some_and(|l| chosen.clock >= l - 0.5),
        };
        let power = power_of(&chosen);
        Reading {
            clock_mhz: chosen.clock,
            voltage_mv: chosen.mv,
            power_w: power,
            temp_c: self.temp,
            hotspot_c: p.heat.hotspot(self.temp, power),
            mem_temp_c: self.temp + p.heat.mem_above(power),
            mem_clock_mhz: mem_clock,
            fan_pct: p.heat.fan_pct(self.temp),
            load_pct: (busy * 100.0).round(),
            reasons,
            shortfall_mhz: self.shortfall(&chosen, d.kind),
        }
    }

    /// Moves time on by `dt` seconds with `s` on the card and `d` running: the
    /// reading at the start of the stretch, and a failure if one came in it.
    pub fn advance(&mut self, dt: f64, s: &Settings, d: Demand) -> (Reading, Option<Trouble>) {
        let dt = dt.max(0.0);
        let r = self.read(s, d);
        let h = &self.preset().heat;
        // The temperature follows the power with the cooler's lag.
        let settle = h.t0_c + h.c_per_w * r.power_w;
        self.temp += (settle - self.temp) * (1.0 - (-dt / h.tau_s).exp());
        self.heat_control(dt, &r, s);
        let trouble = self.trouble(dt, s, &r, d);
        self.last_busy = d.busy;
        self.last = r;
        (r, trouble)
    }

    /// The heat budget: it falls below the power while the slowdown sensor is
    /// at its limit, and rises again once it is below (5.2: 345 → 270 W in 30 s).
    fn heat_control(&mut self, dt: f64, r: &Reading, s: &Settings) {
        let h = &self.preset().heat;
        let sensor = match self.preset().maker {
            Maker::Nvidia => r.temp_c,
            Maker::Amd => r.hotspot_c.unwrap_or(r.temp_c),
        };
        let limit = self.power_limit(s);
        if sensor >= h.slowdown_c && !r.reasons.idle {
            // Down by 2.5 W a second, to the power that holds the slowdown
            // temperature, while the temperature catches up with the cooler's
            // lag (5.2: 79–81 °C meanwhile).
            let holds = match self.preset().maker {
                Maker::Nvidia => (h.slowdown_c - h.t0_c) / h.c_per_w,
                Maker::Amd => h.hotspot.map_or(limit, |(base, per_w)| (h.slowdown_c - base - h.t0_c) / (h.c_per_w + per_w)),
            };
            let from = self.heat_budget.unwrap_or(limit).min(r.power_w + 3.0);
            self.heat_budget = Some((from - 2.5 * dt).max(holds).min(from));
        } else if sensor < h.slowdown_c - 0.5
            && let Some(b) = self.heat_budget
        {
            let up = b + 4.0 * dt;
            self.heat_budget = (up < limit).then_some(up);
        }
    }

    /// A failure in the next `dt` seconds, drawn from the shortfall's rate.
    fn trouble(&mut self, dt: f64, s: &Settings, r: &Reading, d: Demand) -> Option<Trouble> {
        if r.reasons.idle {
            return None;
        }
        let busy = d.busy.clamp(0.0, 1.0);
        let mut rate = 0.0;
        if r.shortfall_mhz > 0.0 {
            rate += 1.0 / mean_time_to_fail_s(r.shortfall_mhz);
        }
        // Memory clocked beyond where it gives wrong data (GDDR7, 10).
        if self.chip.mem_fails.is_some_and(|f| s.mem_offset > f) {
            rate += 0.5;
        }
        if rate == 0.0 {
            return None;
        }
        // Partial load and load changes fail more often (9, 12.10).
        let partial = if busy < 0.7 { 2.0 } else { 1.0 };
        let change = if dt > 0.0 && (busy - self.last_busy).abs() / dt > 0.8 { 3.0 } else { 1.0 };
        let p = 1.0 - (-rate * busy.max(0.2) * partial * change * dt).exp();
        if self.rng.unit() >= p {
            return None;
        }
        if r.shortfall_mhz <= self.chip.hang_from_mhz {
            return Some(Trouble::WrongResults);
        }
        Some(if self.rng.unit() < 0.7 { Trouble::DeviceLost } else { Trouble::Hang })
    }

    /// The clock limit that caps the curve (NVIDIA's lock), if one does.
    fn locked(&self, s: &Settings) -> Option<f64> {
        match self.preset().maker {
            Maker::Nvidia => s.clock_limit.filter(|_| !self.ignores_clock_limit),
            Maker::Amd => None,
        }
    }

    /// The points the card can run at `temp` with `s`, lowest clock first: for
    /// each clock the lowest voltage that reaches it.
    fn points(&self, s: &Settings, temp: f64) -> Vec<Point> {
        let p = self.preset();
        let mut out: Vec<Point> = Vec::new();
        let mut push = |pt: Point| match out.last() {
            Some(last) if pt.clock <= last.clock => {}
            _ => out.push(pt),
        };
        match (&p.nvidia, &p.amd) {
            (Some(nv), _) => {
                let bins = nv.bins_mhz(temp);
                let cap = self.locked(s).unwrap_or(f64::INFINITY).min(nv.max_clock);
                for &(mv, stock) in &self.chip.table {
                    if mv > nv.volt_limit_mv + 0.01 {
                        break;
                    }
                    let clock = nv.clock_at(stock, s.core_offset, bins).min(cap);
                    push(Point { clock: nv.on_bin(clock), mv: mv.max(nv.floor_mv) });
                }
            }
            (None, Some(amd)) => {
                // Every 5 MHz, and the top clock itself.
                let top = amd.top_clock(s);
                let steps = ((top - amd.idle_mhz) / 5.0).floor().max(0.0) as usize;
                for f in (0..=steps).map(|i| amd.idle_mhz + 5.0 * i as f64).chain([top]) {
                    let mv = amd.mv_at(f, s);
                    if mv > amd.vmax_mv + 0.01 {
                        break;
                    }
                    push(Point { clock: f, mv: mv.max(amd.idle_mv) });
                }
            }
            (None, None) => {}
        }
        out
    }

    /// How far `pt` is beyond what the chip holds, MHz (0 or below: stable).
    fn shortfall(&self, pt: &Point, kind: LoadKind) -> f64 {
        let p = self.preset();
        let cut = kind.cut_mhz(&self.chip);
        match (&p.nvidia, &p.amd) {
            (Some(nv), _) => {
                // The clock the chip holds at this voltage: the stock curve
                // there, moved by the bins as the card moves it, plus the
                // chip's headroom.
                let hold = nv.stock_at(pt.mv) - nv.bins_mhz(self.temp) + self.chip.headroom_at(pt.mv) - cut;
                pt.clock - hold
            }
            (None, Some(amd)) => {
                // The voltage the chip needs for this clock: the firmware's
                // curve less the chip's margin.
                let short_mv = amd.stock_mv(pt.clock) - self.chip.margin_mv - pt.mv;
                short_mv * AMD_MHZ_PER_MV + cut
            }
            (None, None) => f64::NEG_INFINITY,
        }
    }

    /// How far the memory clock the card reports moves with `s`, MHz. NVIDIA:
    /// half the NVML offset, as Candela's unit is twice Afterburner's and the
    /// reported clock rose by Afterburner's number on an RTX 5060 Ti (10; which
    /// reported clock the NVML offset moves is question 9).
    fn mem_clock_shift(&self, s: &Settings) -> f64 {
        match self.preset().maker {
            Maker::Nvidia => s.mem_offset / 2.0,
            Maker::Amd => s.mem_offset,
        }
    }

    /// The memory check's speed with `s`, GB/s: it rises with the memory clock
    /// up to the chip's best offset, then falls (the memory repeats transfers
    /// its error detection caught, 10).
    pub fn memory_gbps(&self, s: &Settings) -> f64 {
        let m = &self.preset().memory;
        let rel = |off: f64| (m.load_mhz + off) / m.load_mhz;
        let shift = self.mem_clock_shift(s);
        let best = self.mem_clock_shift(&Settings { mem_offset: self.chip.mem_best, ..*s });
        let speed = if shift <= best { rel(shift) } else { rel(best) * (1.0 - (shift - best) / m.load_mhz * m.falloff) };
        m.check_gbps * speed.max(0.0)
    }
}

#[cfg(test)]
mod tests;
