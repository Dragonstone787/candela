//! The search, apart from any card: which value moves for each goal and vendor,
//! in which steps and how far ([`plan`]); one value walked step by step to the
//! last good one ([`Walker`]) or to the best work per watt ([`Balancer`]); the
//! steps that check a value; and the gain in words ([`gain`]). Everything a
//! search computes still goes through the GPU service's guard before a write.
//!
//! **The hard steps**: every value a search tries, from the first on and at
//! every length, runs at the card's power limit ([`StepKind::Power`]) and traces
//! rays, the hardest last. On 2026-12-25 a walk with a lighter load held
//! everywhere up to the driver's +1000 MHz on an RTX 5090, and its result hung
//! the card at the confirmation's first ray-traced step.
//!
//! **How far a walk goes**: NVIDIA's core offset [`NVIDIA_CORE_REACH`], in equal
//! steps all the way. Further only where the hard steps work on the card and
//! its voltage is read ([`Trust::long`]): the voltage at the clock limit is the
//! measure of an undervolt, and at [`UNDERVOLT_FLOOR`] below stock's the walk
//! ends. A walk that ends there, or at its bound, with nothing failed hasn't
//! found the card's edge, and the record says so ([`Walker::no_edge`]).
//!
//! **How far a result goes**: where the voltage is read, a usual undervolt
//! ([`UNDERVOLT_USUAL`]) and no more, an edge found or not. A value is held for
//! a minute or two; far down the curve one that holds that long is close to one
//! that fails in a game an hour later, and two fine steps are about 10 mV there.
//!
//! **Lengths** ([`Length`]): the owner picks how long each value is checked.
//! Standard checks each value with game-like frames (one rendered step among
//! them), load changes, full load and the hard steps, and confirms after a short
//! heat soak with the Quick test, a rendered game, a ray-traced step and a cold
//! start; Quick checks each value more briefly and confirms in a shorter run (a
//! less certain result, and the record says so); Thorough checks each value
//! about three times as long, holds the card at full power until its
//! temperature stops rising before the confirmation and confirms with every
//! step for longer. The result keeps two fine steps back from the last good value
//! (Thorough three): a ray-traced load failed 15 to 30 MHz before a game did
//! on the same card, and a small shortfall shows only after ten minutes to
//! two hours (gpu-vf-curves 6.1, 12.10), longer than a search checks a value.
//! [`estimate`] gives each length's time on a card.
//!
//! **Measurements**: the card is measured at stock before the search and
//! again after the result's measurement (stock, tuned, stock). The gain is
//! the result against the mean of both stock runs, and a difference smaller
//! than the two stock runs are apart is no gain ([`gain`]): the first stock
//! run is of a cooler card than the result's.
//!
//! Each measurement has two loads ([`Measure`]): full power, which holds most
//! cards at their power limit as a demanding game does, and the heavy step,
//! which stays a little under it. At the limit an undervolt shows as more work
//! for the same watts, under it as fewer watts for the same work: "Balanced"
//! weighs both ([`Balancer`]), and the gain says both ([`gain_between`]).

use candela_gpu::guard::{Goal, Limit, State, Stock, memory_too_high};
use candela_gpu::{Setting, Vendor};
use candela_gputest::journal::Measured;
use candela_gputest::pattern::{Preset, StepKind};
use serde::{Deserialize, Serialize};

/// The NVIDIA core offset is walked up to this, MHz: the headroom of every card
/// before the RTX 50 series ends well inside it (gpu-vf-curves 6.1: +75 to
/// +210 MHz on RTX 30 cards).
pub const NVIDIA_CORE_REACH: f64 = 300.0;
/// ...and on a card whose undervolt is measured ([`Trust::long`]) up to this at
/// most, or the driver's own range: RTX 50 cards hold +450 to about +990 MHz at
/// undervolt voltages (gpu-vf-curves 6.1). The voltage ends such a walk
/// ([`UNDERVOLT_FLOOR`]), not this number.
pub const NVIDIA_CORE_REACH_MAX: f64 = 1000.0;
/// A walk ends when the voltage at the clock limit is this share below stock's
/// at that clock: owners' RTX 5090 results run 2805 to 2895 MHz at 895 mV,
/// against 1045 to 1075 mV at stock (gpu-vf-curves 6.1).
pub const UNDERVOLT_FLOOR: f64 = 0.15;
/// What a result may use of that at most.
pub const UNDERVOLT_USUAL: f64 = 0.10;
/// Readings within this many MHz of a clock are "at" it.
pub const AT_CLOCK_MHZ: f64 = 22.5;
/// The search's steps: the fine one of each walk, and "Balanced"'s down the
/// clock (MHz; the AMD voltage in mV). The driver's grid may make them larger
/// ([`fine_step`]).
const NVIDIA_CORE_STEP: f64 = 15.0;
const NVIDIA_MEMORY_STEP: f64 = 50.0;
const NVIDIA_LIMIT_STEP: f64 = 60.0;
const AMD_VOLT_STEP: f64 = 10.0;
const AMD_CLOCK_STEP: f64 = 25.0;
const AMD_MEMORY_STEP: f64 = 20.0;
const AMD_LIMIT_STEP: f64 = 50.0;
/// The NVIDIA memory offset never goes further than this, MHz.
pub const NVIDIA_MEMORY_REACH: f64 = 1500.0;
/// The AMD voltage goes at most this far below stock, mV.
pub const AMD_VOLT_REACH: f64 = 200.0;
/// AMD clocks (core and memory) move at most this far from stock, MHz.
pub const AMD_CLOCK_REACH: f64 = 300.0;
/// "Balanced" lowers the clock limit at most this far below where it starts, MHz.
pub const BALANCE_REACH: f64 = 600.0;
/// "Balanced" keeps lowering while the work per watt rises by this share...
pub const BALANCE_BETTER: f64 = 0.01;
/// ...the work stays at least this share of stock's...
pub const BALANCE_KEEPS: f64 = 0.90;
/// ...and the step saves at least this many times the share of stock's power
/// that it costs of stock's speed.
pub const BALANCE_WORTH: f64 = 2.0;
/// A change smaller than this share of the work is "the same speed".
pub const SAME_SPEED: f64 = 0.01;
/// A change smaller than this is "the same power", W.
pub const SAME_POWER_W: f64 = 3.0;

/// What a candidate value is checked with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Check {
    /// Game-like steps and full load: the core's stability.
    Core,
    /// The memory check (its speed and its data) and full load.
    Memory,
    /// Full load for the work per watt, and frames for stability.
    Balance,
}

/// One value walked away from where it starts.
#[derive(Clone, Debug, PartialEq)]
pub struct Walk {
    pub setting: Setting,
    /// 1 upwards, -1 downwards.
    pub dir: f64,
    /// The step near the edge, and the margin kept from the last good value.
    pub fine: f64,
    /// The step while far from the edge.
    pub coarse: f64,
    /// The farthest value tried (inclusive).
    pub limit: f64,
    pub check: Check,
    /// The driver's range and steps.
    pub range: Limit,
    /// How far this value is moved on any card, from stock. Beyond it a value
    /// is tried only while the undervolt of the last one was measured.
    pub reach: f64,
}

/// What a goal does on a card.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// Set before the first walk and kept (NVIDIA's clock limit, which makes a
    /// positive offset an undervolt: description 7.1).
    pub fixed: State,
    pub walks: Vec<Walk>,
    /// "Balanced": the clock walked down for the work per watt.
    pub balance: Option<Walk>,
    /// What the goal leaves out on this card, and why.
    pub note: Option<String>,
}

/// "Faster" on an AMD card whose core voltage isn't read: the memory only.
pub const AMD_FASTER_MEMORY_ONLY: &str = "This card's core voltage can't be read, so \"Faster\" raises the memory clock only: on AMD cards the firmware picks a higher voltage for a higher core clock, and Candela couldn't check it against stock.";

/// `v` on the driver's grid, inside its range.
pub fn snap(l: &Limit, v: f64) -> f64 {
    let on = if l.step > 1.0 { l.min + ((v - l.min) / l.step).round() * l.step } else { v.round() };
    on.clamp(l.min, l.max)
}

/// A step of at least `want` that the driver's grid has.
fn grid_step(l: &Limit, want: f64) -> f64 {
    if l.step > 1.0 { (want / l.step).ceil().max(1.0) * l.step } else { want }
}

/// The search's fine step of a setting on this card.
pub fn fine_step(stock: &Stock, s: Setting) -> f64 {
    let want = match (stock.vendor, s) {
        (Vendor::Nvidia, Setting::MemOffset) => NVIDIA_MEMORY_STEP,
        (Vendor::Nvidia, _) => NVIDIA_CORE_STEP,
        (Vendor::Amd, Setting::Voltage) => AMD_VOLT_STEP,
        (Vendor::Amd, Setting::MemOffset) => AMD_MEMORY_STEP,
        (Vendor::Amd, _) => AMD_CLOCK_STEP,
    };
    stock.limits.get(&s).map_or(want, |l| grid_step(l, want))
}

/// "Balanced"'s step down a clock on this card.
pub fn balance_step(stock: &Stock, s: Setting) -> f64 {
    let want = if stock.vendor == Vendor::Nvidia { NVIDIA_LIMIT_STEP } else { AMD_LIMIT_STEP };
    stock.limits.get(&s).map_or(want, |l| grid_step(l, want))
}

fn walk(stock: &Stock, setting: Setting, dir: f64, fine: f64, reach: f64, check: Check) -> Option<Walk> {
    let l = stock.limits.get(&setting)?.clone();
    let fine = grid_step(&l, fine);
    let far = l.stock + dir * reach;
    let limit = if dir > 0.0 { far.min(l.max) } else { far.max(l.min) };
    let limit = snap(&l, limit);
    // Nothing to walk: the range ends at stock.
    if (limit - l.stock) * dir < fine {
        return None;
    }
    Some(Walk { setting, dir, fine, coarse: fine * 2.0, limit, check, range: l, reach })
}

/// What the stock measurement says a search can rely on.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Trust {
    /// The card's core voltage is read: the measurement gave a ceiling.
    pub voltage: bool,
    /// Its memory temperature is read.
    pub memory_temp: bool,
    /// The card ran the full-power load at its power limit, it traces rays, and
    /// its voltage at the clock limit is known: a walk may go past
    /// [`NVIDIA_CORE_REACH`]. One of them missing: it may not.
    pub long: bool,
}

impl Trust {
    /// Everything.
    #[cfg(test)]
    pub const ALL: Trust = Trust { voltage: true, memory_temp: true, long: true };
}

/// NVIDIA's core offset: up to [`NVIDIA_CORE_REACH`], or with `long` as far as
/// the driver's range and [`NVIDIA_CORE_REACH_MAX`] go.
fn nvidia_core(stock: &Stock, long: bool) -> Option<Walk> {
    let far = if long { NVIDIA_CORE_REACH_MAX } else { NVIDIA_CORE_REACH };
    let w = walk(stock, Setting::CoreOffset, 1.0, NVIDIA_CORE_STEP, far, Check::Core)?;
    Some(Walk { reach: NVIDIA_CORE_REACH, ..w })
}

/// The search for `goal` on a card with `stock`. `top_clock` is the highest
/// clock the card reached at stock during the baseline (NVIDIA's clock limit
/// for "Efficient" and "Balanced" is set there). Without `trust.voltage`
/// "Faster" raises no core clock on AMD cards (the firmware's curve may pick
/// more voltage than stock for a higher clock, which only a reading shows).
/// `trust.long` lets NVIDIA's undervolts go further; "Faster" has no clock
/// limit to measure the voltage at, so it never does.
fn plan(goal: Goal, stock: &Stock, top_clock: Option<f64>, trust: Trust) -> Result<Plan, String> {
    let has = |s: Setting| stock.limits.contains_key(&s);
    let mut p = Plan { fixed: State::new(), walks: Vec::new(), balance: None, note: None };
    match (stock.vendor, goal) {
        (Vendor::Nvidia, Goal::Efficient | Goal::Balanced) => {
            let (Some(l), true) = (stock.limits.get(&Setting::CoreClockMax), has(Setting::CoreOffset)) else {
                return Err("this card offers no clock limit and core offset, which the undervolt needs on NVIDIA cards".into());
            };
            let top = top_clock.ok_or("the card's clock under load wasn't read at stock")?;
            // At the highest clock reached at stock, on 15 MHz bins, below the
            // card's own top (a limit at the top is none: description 7.1).
            let below_top = l.max - grid_step(l, 15.0);
            let ceiling = snap(l, ((top.min(l.stock.min(l.max)) / 15.0).floor() * 15.0).min(below_top));
            if ceiling < l.min {
                return Err("the card's clock under load is below the lowest clock limit the driver allows".into());
            }
            p.fixed.insert(Setting::CoreClockMax, ceiling);
            p.walks.extend(nvidia_core(stock, trust.long));
            if goal == Goal::Balanced {
                let mut down = Stock { limits: stock.limits.clone(), ..stock.clone() };
                if let Some(cl) = down.limits.get_mut(&Setting::CoreClockMax) {
                    cl.stock = ceiling;
                }
                p.balance = walk(&down, Setting::CoreClockMax, -1.0, NVIDIA_LIMIT_STEP, BALANCE_REACH, Check::Balance);
            }
        }
        (Vendor::Nvidia, Goal::Faster) => {
            p.walks.extend(nvidia_core(stock, false));
            p.walks.extend(walk(stock, Setting::MemOffset, 1.0, NVIDIA_MEMORY_STEP, NVIDIA_MEMORY_REACH, Check::Memory));
        }
        (Vendor::Amd, Goal::Efficient | Goal::Balanced) => {
            let w = walk(stock, Setting::Voltage, -1.0, AMD_VOLT_STEP, AMD_VOLT_REACH, Check::Core)
                .ok_or("this card offers no core voltage to lower")?;
            p.walks.push(w);
            if goal == Goal::Balanced {
                // The maximum clock: a limit (Linux, RDNA 1 to 3) or an offset
                // (Windows, and Linux on RDNA 4), lowered from stock.
                p.balance = walk(stock, Setting::CoreClockMax, -1.0, AMD_LIMIT_STEP, BALANCE_REACH, Check::Balance)
                    .or_else(|| walk(stock, Setting::CoreOffset, -1.0, AMD_LIMIT_STEP, BALANCE_REACH, Check::Balance));
            }
        }
        (Vendor::Amd, Goal::Faster) => {
            let core = walk(stock, Setting::CoreOffset, 1.0, AMD_CLOCK_STEP, AMD_CLOCK_REACH, Check::Core)
                .or_else(|| walk(stock, Setting::CoreClockMax, 1.0, AMD_CLOCK_STEP, AMD_CLOCK_REACH, Check::Core));
            let memory = walk(stock, Setting::MemOffset, 1.0, AMD_MEMORY_STEP, AMD_CLOCK_REACH, Check::Memory);
            if core.is_some() && !trust.voltage {
                if memory.is_none() {
                    return Err("this card's core voltage can't be read, so \"Faster\" can't raise its core clock (on AMD cards a higher core clock can run at more voltage than stock, which Candela couldn't check), and it offers no memory clock to raise".into());
                }
                p.note = Some(AMD_FASTER_MEMORY_ONLY.into());
            } else {
                p.walks.extend(core);
            }
            p.walks.extend(memory);
        }
    }
    if p.walks.is_empty() && p.balance.is_none() {
        return Err(format!("this card offers nothing \"{}\" can move", goal.name()));
    }
    Ok(p)
}

/// The memory isn't raised: its temperature can't be read, so the memory heat
/// stop couldn't fire.
pub const MEMORY_UNWATCHED: &str = "This card's memory temperature can't be read, so the memory clock isn't raised: the memory heat stop couldn't fire, and fast memory (GDDR6X) runs hottest when its clock goes up.";

/// [`plan`] with what the card's readings allow. Without a memory temperature
/// no memory clock is raised (the memory heat stop couldn't fire; the safe
/// choice of gpu-undervolt-interfaces 8.3), and the plan says so; a goal that
/// then moves nothing can't run.
pub fn plan_for(goal: Goal, stock: &Stock, top_clock: Option<f64>, trust: Trust) -> Result<Plan, String> {
    let mut p = plan(goal, stock, top_clock, trust)?;
    let raises_memory = |w: &Walk| w.setting == Setting::MemOffset && w.dir > 0.0;
    if !trust.memory_temp && p.walks.iter().any(raises_memory) {
        p.walks.retain(|w| !raises_memory(w));
        if p.walks.is_empty() && p.balance.is_none() {
            return Err(format!(
                "this card's memory temperature can't be read, so \"{}\" can't raise its memory clock (the memory heat stop couldn't fire), and it has nothing else to move",
                goal.name()
            ));
        }
        p.note = Some(match p.note.take() {
            Some(n) => format!("{n} {MEMORY_UNWATCHED}"),
            None => MEMORY_UNWATCHED.into(),
        });
    }
    Ok(p)
}

/// Whether `values` move only what `p` moves, and no walked value further than
/// its walk goes: values to confirm again pass the same rules as a search on
/// the card now (a stored result of an AMD card whose voltage was read then
/// isn't, say, or one from when the core offset was walked further).
pub fn planned(p: &Plan, stock: &Stock, values: &State) -> Result<(), String> {
    for (k, v) in values {
        let Some(l) = stock.limits.get(k) else {
            return Err(format!("this card has no {} now", k.label()));
        };
        // At stock, or NVIDIA's "no limit" (the clock limit at the top).
        let no_limit = *k == Setting::CoreClockMax && stock.vendor == Vendor::Nvidia && *v >= l.max - 0.5;
        if (v - l.stock).abs() < 0.5 || no_limit {
            continue;
        }
        let moved = p.fixed.contains_key(k) || p.walks.iter().chain(p.balance.as_ref()).any(|w| w.setting == *k);
        if !moved {
            return Err(format!("the {} isn't something this goal may move on the card now", k.label()));
        }
        if let Some(w) = p.walks.iter().find(|w| w.setting == *k && (v - w.limit) * w.dir > 0.5) {
            return Err(format!("{} is further than a search goes now ({})", value_text(*k, *v), value_text(*k, w.limit)));
        }
    }
    Ok(())
}

/// How a walk ended without a failure: the card's edge wasn't found.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NoEdge {
    /// At this value, as far as the walk goes.
    Bound(f64),
    /// At this value the voltage was [`UNDERVOLT_FLOOR`] below stock's.
    Floor(f64),
}

/// One value walked in coarse steps until one fails, then in steps half as
/// large each time between the last good value and the one that failed, down to
/// the fine step; the last good value less the margin ([`Length::margin`] fine
/// steps) is the result, and a usual undervolt at most ([`Walker::result`]).
#[derive(Clone, Debug)]
pub struct Walker {
    pub walk: Walk,
    /// Fine steps kept back from the last good value.
    margin: f64,
    start: f64,
    good: f64,
    trying: Option<f64>,
    /// The step now, in fine steps.
    step: f64,
    bad: Option<f64>,
    /// The voltage reached its floor at the last good value.
    floor: bool,
    /// The values that held, with the share their voltage at the clock limit
    /// was below stock's (`None`: not measured).
    held: Vec<(f64, Option<f64>)>,
    /// Every value tried and whether it held.
    pub tried: Vec<(f64, bool)>,
}

impl Walker {
    /// From `start`, keeping `length`'s margin.
    pub fn new(walk: Walk, start: f64, length: Length) -> Self {
        let step = (walk.coarse / walk.fine).round().max(1.0);
        let mut w = Self { walk, margin: length.margin(), start, good: start, trying: None, step, bad: None, floor: false, held: Vec::new(), tried: Vec::new() };
        w.trying = w.next();
        w
    }

    /// The value one step beyond the last good one, inside the walk's limit;
    /// `None` when it isn't beyond, is at or past a value that failed, or is
    /// past the reach of any card with nothing measured to go by.
    fn after(&self) -> Option<f64> {
        let w = &self.walk;
        let mut v = self.good + w.dir * w.fine * self.step;
        if (v - w.limit) * w.dir > 0.0 {
            v = w.limit;
        }
        let v = snap(&w.range, v);
        if (v - self.good) * w.dir <= 0.0 || self.bad.is_some_and(|b| (v - b) * w.dir >= 0.0) {
            return None;
        }
        let measured = self.held.last().is_some_and(|h| h.1.is_some());
        if (v - w.range.stock) * w.dir > w.reach + 1e-9 && !measured {
            return None;
        }
        Some(v)
    }

    /// The next value: one step on; once a value failed, the step halves
    /// until one fits between the last good value and it.
    fn next(&mut self) -> Option<f64> {
        loop {
            if let Some(v) = self.after() {
                return Some(v);
            }
            if self.bad.is_none() || self.step <= 1.0 {
                return None;
            }
            self.step = (self.step / 2.0).floor().max(1.0);
        }
    }

    /// The value to try next; `None` when the walk is over.
    pub fn candidate(&self) -> Option<f64> {
        self.trying
    }

    /// The candidate held, its voltage at the clock limit `undervolt` (a share)
    /// below stock's there, where that was measured.
    pub fn passed(&mut self, undervolt: Option<f64>) {
        let Some(v) = self.trying else { return };
        self.tried.push((v, true));
        self.held.push((v, undervolt));
        self.good = v;
        self.floor = undervolt.is_some_and(|u| u >= UNDERVOLT_FLOOR);
        self.trying = if self.floor { None } else { self.next() };
    }

    /// The candidate didn't hold: smaller steps from the last good value, or done.
    pub fn failed(&mut self) {
        let Some(v) = self.trying else { return };
        self.tried.push((v, false));
        self.bad = Some(v);
        self.trying = if self.step > 1.0 {
            self.step = (self.step / 2.0).floor().max(1.0);
            self.next()
        } else {
            None
        };
    }

    /// The candidate ran the card at more voltage than it used at stock: the
    /// walk ends at the last good value (a finer step towards the candidate
    /// only comes closer to the same voltage).
    pub fn over_voltage(&mut self) {
        let Some(v) = self.trying else { return };
        self.tried.push((v, false));
        self.bad = Some(v);
        self.trying = None;
    }

    /// No candidate held yet.
    pub fn none_held(&self) -> bool {
        self.good == self.start
    }

    /// The walk is over with nothing failed: where, and why it ended there.
    pub fn no_edge(&self) -> Option<NoEdge> {
        if self.trying.is_some() || self.bad.is_some() || self.none_held() {
            return None;
        }
        Some(if self.floor { NoEdge::Floor(self.good) } else { NoEdge::Bound(self.good) })
    }

    /// `good` (a value that held) less the margin and `extra` fine steps
    /// more, never past the start, and no further than a usual undervolt.
    pub fn back_from(&self, good: f64, extra: f64) -> f64 {
        if good == self.start {
            return self.start;
        }
        let dir = self.walk.dir;
        let mut r = self.less_margin(good, extra);
        if let Some(usual) = self.usual()
            && (r - usual) * dir > 0.0
        {
            r = usual;
        }
        if (r - self.start) * dir < 0.0 { self.start } else { r }
    }

    fn less_margin(&self, good: f64, extra: f64) -> f64 {
        snap(&self.walk.range, good - self.walk.dir * self.walk.fine * (self.margin + extra))
    }

    /// The last value that held, when the card's edge was found and the result
    /// still isn't the margin from it but a usual undervolt.
    pub fn capped(&self) -> Option<f64> {
        self.bad?;
        let usual = self.usual()?;
        ((self.less_margin(self.good, 0.0) - usual) * self.walk.dir > 0.0).then_some(self.good)
    }

    /// The most a result may be: the farthest value that held whose voltage was
    /// at most [`UNDERVOLT_USUAL`] below stock's. With nothing measured, half of
    /// what any card is moved while no edge was found, else the margin alone.
    fn usual(&self) -> Option<f64> {
        if self.held.iter().any(|h| h.1.is_some()) {
            let far = self
                .held
                .iter()
                .take_while(|h| h.1.is_none_or(|u| u <= UNDERVOLT_USUAL))
                .filter(|h| h.1.is_some())
                .last()
                .map_or(self.start, |h| h.0);
            return Some(far);
        }
        if self.bad.is_some() {
            return None;
        }
        let w = &self.walk;
        let half = (w.reach / 2.0 / w.fine).floor() * w.fine;
        Some(snap(&w.range, self.start + w.dir * half))
    }

    /// The last good value less the margin, never past the start; a usual
    /// undervolt at most.
    pub fn result(&self) -> f64 {
        self.back_from(self.good, 0.0)
    }

    /// The result one fine step further back: for what held before a value
    /// that hung the card or reset its driver, which is closer to the edge
    /// than a value that only gave wrong results.
    pub fn result_after_fault(&self) -> f64 {
        self.back_from(self.good, 1.0)
    }
}

/// One load of a measurement: its work per second and its power.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Load {
    pub work: f64,
    pub power_w: f64,
}

/// "Balanced": the clock lowered while each step is worth it, and the best
/// value is the result. A step is worth it while the work per watt rises by
/// [`BALANCE_BETTER`], the work stays at least [`BALANCE_KEEPS`] of stock's,
/// and the step saves at least [`BALANCE_WORTH`] times the share of stock's
/// power that it costs of stock's speed: without that last rule every step
/// down a card's curve raises the work per watt a little, and the search runs
/// to its floor for watts that cost as much speed.
///
/// Work and power are shares of stock's, the mean of the measurement's loads
/// ([`Measure::loads`]). A card at its power limit doesn't notice a clock limit
/// above the clock it runs there: full power alone would call every step down
/// to that clock "no better" and never see what they save a game that stays
/// under the limit. The heavy step alone would lower the clock without a look
/// at what a game at the limit does.
#[derive(Clone, Debug)]
pub struct Balancer {
    pub walk: Walk,
    base: [Option<Load>; 2],
    /// The share of stock's work the result keeps at least, under each load.
    pub keeps: f64,
    best: f64,
    /// The best value's work and power, as shares of stock's.
    best_at: Option<(f64, f64)>,
    trying: Option<f64>,
    pub tried: Vec<(f64, Option<f64>)>,
}

impl Balancer {
    /// From `start` (measured first) downwards; `base` is stock's measurement.
    pub fn new(walk: Walk, start: f64, base: [Option<Load>; 2]) -> Self {
        Self { walk, base, keeps: BALANCE_KEEPS, best: start, best_at: None, trying: Some(start), tried: Vec::new() }
    }

    pub fn candidate(&self) -> Option<f64> {
        self.trying
    }

    /// The candidate held, with its measurement.
    pub fn measured(&mut self, now: [Option<Load>; 2]) {
        let Some(v) = self.trying else { return };
        let shares: Vec<(f64, f64)> = self
            .base
            .iter()
            .zip(&now)
            .filter_map(|(b, n)| {
                let (b, n) = (b.as_ref()?, n.as_ref()?);
                (b.work > 0.0 && b.power_w > 0.0 && n.power_w > 0.0).then(|| (n.work / b.work, n.power_w / b.power_w))
            })
            .collect();
        if shares.is_empty() {
            return self.failed();
        }
        let n = shares.len() as f64;
        let work = shares.iter().map(|x| x.0).sum::<f64>() / n;
        let power = shares.iter().map(|x| x.1).sum::<f64>() / n;
        self.tried.push((v, Some(work / power)));
        let better = self.best_at.is_none_or(|(best_work, best_power)| {
            let (lost, saved) = (best_work - work, best_power - power);
            work / power >= best_work / best_power * (1.0 + BALANCE_BETTER)
                && shares.iter().all(|x| x.0 >= self.keeps)
                && (lost <= 0.0 || saved >= BALANCE_WORTH * lost)
        });
        self.trying = None;
        if better {
            self.best = v;
            self.best_at = Some((work, power));
            let w = &self.walk;
            let next = snap(&w.range, v + w.dir * w.fine);
            self.trying = ((next - v) * w.dir > 0.0 && (next - w.limit) * w.dir <= 0.0).then_some(next);
        }
    }

    /// The candidate didn't hold (or wasn't measured): the walk ends.
    pub fn failed(&mut self) {
        if let Some(v) = self.trying {
            self.tried.push((v, None));
        }
        self.trying = None;
    }

    pub fn result(&self) -> f64 {
        self.best
    }
}

/// How long the search's steps run: the real ones, or the demo's short ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pace {
    Real,
    Demo,
}

/// How long a search checks each value: the owner's choice at the start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Length {
    Quick,
    #[default]
    Standard,
    Thorough,
}

impl Length {
    pub const ALL: [Length; 3] = [Length::Quick, Length::Standard, Length::Thorough];

    pub fn id(self) -> &'static str {
        match self {
            Length::Quick => "quick",
            Length::Standard => "standard",
            Length::Thorough => "thorough",
        }
    }

    pub fn parse(s: &str) -> Option<Length> {
        Length::ALL.into_iter().find(|l| l.id() == s)
    }

    pub fn name(self) -> &'static str {
        match self {
            Length::Quick => "Quick",
            Length::Standard => "Standard",
            Length::Thorough => "Thorough",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Length::Quick => "About two thirds of the time: each value is checked briefly, at full power and with ray tracing, and the confirmation is shorter. The result is less certain; a value that fails later in games is likelier.",
            Length::Standard => "Each value is checked with game-like frames (one of them rendered), load changes, full power and ray tracing, then the result is confirmed over the whole clock range after a short heat soak.",
            Length::Thorough => "About three times as long per value, with rendered and ray-traced frames; the card is held at full power until its temperature stops rising before a long confirmation; the result keeps three steps back from the edge instead of two.",
        }
    }

    /// Fine steps a walk's result keeps back from the last good value. A
    /// search checks a value for a minute or so, and a small shortfall shows
    /// only after ten minutes to two hours (gpu-vf-curves 12.10); loads differ
    /// by one or two steps in where they fail (6.1).
    pub fn margin(self) -> f64 {
        match self {
            Length::Thorough => 3.0,
            Length::Quick | Length::Standard => 2.0,
        }
    }

    /// What the result's text adds about how it was found.
    pub fn note(self) -> Option<&'static str> {
        match self {
            Length::Quick => Some("Found with a quick search: each value was checked briefly, so this result is less certain than a standard search's."),
            Length::Standard => None,
            Length::Thorough => Some("Found with a thorough search: longer checks, a heat soak before the confirmation and three steps of margin."),
        }
    }
}

/// The steps that check a candidate. Every one, whatever is walked, meets the
/// hard steps last: full power, then ray tracing, which fails before games do
/// (gpu-vf-curves 6.1). A value that can't bear them must fail one step past
/// the edge, not first in the confirmation.
pub fn check_steps(check: Check, pace: Pace, length: Length) -> Vec<(StepKind, u32)> {
    use StepKind::*;
    match (pace, length, check) {
        (Pace::Real, Length::Quick, Check::Core) => vec![(Frames144, 5), (Spikes, 15), (Power, 8), (RayTrace, 12)],
        (Pace::Real, Length::Quick, Check::Memory) => vec![(Memory, 8), (Power, 5), (RayTrace, 12)],
        (Pace::Real, Length::Quick, Check::Balance) => vec![(Frames144, 5), (Heavy, 6), (Power, 8), (RayTrace, 12)],
        (Pace::Real, Length::Standard, Check::Core) => vec![(Scene144, 8), (Spikes, 15), (Medium, 8), (Heavy, 5), (Power, 12), (RayTrace, 12)],
        (Pace::Real, Length::Standard, Check::Memory) => vec![(Memory, 12), (Scene144, 6), (Power, 8), (RayTrace, 12)],
        (Pace::Real, Length::Standard, Check::Balance) => vec![(Scene144, 8), (Heavy, 12), (Power, 15), (RayTrace, 12)],
        (Pace::Real, Length::Thorough, Check::Core) => {
            vec![(Frames144, 20), (Scene144, 20), (Spikes, 30), (Medium, 20), (Heavy, 15), (Power, 30), (RayTrace, 30)]
        }
        (Pace::Real, Length::Thorough, Check::Memory) => vec![(Memory, 25), (SceneFull, 15), (Power, 15), (RayTrace, 30)],
        (Pace::Real, Length::Thorough, Check::Balance) => vec![(Scene144, 15), (Frames144, 15), (Heavy, 20), (Power, 30), (RayTrace, 30)],
        (Pace::Demo, Length::Quick, Check::Core) => vec![(Frames144, 5), (Power, 5), (RayTrace, 12)],
        (Pace::Demo, _, Check::Core) => vec![(Scene144, 5), (Medium, 5), (Power, 5), (RayTrace, 12)],
        (Pace::Demo, _, Check::Memory) => vec![(Memory, 5), (Power, 5), (RayTrace, 12)],
        (Pace::Demo, _, Check::Balance) => vec![(Heavy, 5), (Power, 5), (RayTrace, 12)],
    }
}

/// Stock's measurement before the search: warm, then a game at 60 fps, full
/// power, the heavy step and memory ([`measure_steps`]; the game first, so full
/// power follows the same light load each time: a card at its heat limit still
/// runs slower right after a hard step), then the spikes and
/// bursts the checks have, short: they reach the top voltage steps a steady
/// load doesn't, and the stock voltage of each pattern is what a tuned reading
/// of it is held against (`candela_gpu::guard::VoltWatch::step_reading`). Ray
/// tracing last: a card that fails it at stock isn't tuned.
pub fn baseline_steps(pace: Pace) -> Vec<(StepKind, u32)> {
    use StepKind::*;
    match pace {
        Pace::Real => {
            vec![(WarmUp, 20), (Frames60, 15), (Power, 15), (Heavy, 12), (Memory, 12), (Spikes, 15), (BurstAfterIdle, 19), (RayTrace, 12)]
        }
        Pace::Demo => vec![(WarmUp, 5), (Frames60, 5), (Power, 5), (Heavy, 5), (Memory, 5), (Spikes, 15), (BurstAfterIdle, 19), (RayTrace, 12)],
    }
}

/// The steps of [`baseline_steps`] a measurement is taken from, and the warm-up
/// before them.
fn measured(k: StepKind) -> bool {
    matches!(k, StepKind::WarmUp | StepKind::Power | StepKind::Heavy | StepKind::Memory | StepKind::Frames60)
}

/// The memory's speed right before its walk, with the walk's other values on
/// the card: what its candidates are compared with (the stock measurement's
/// speed is of a cooler card at other core values).
pub fn memory_reference_steps(pace: Pace, length: Length) -> Vec<(StepKind, u32)> {
    check_steps(Check::Memory, pace, length).into_iter().filter(|(k, _)| *k == StepKind::Memory).collect()
}

/// The longest a thorough confirmation's heat soak runs, s (it ends earlier,
/// as done, once the temperature stops rising).
pub const HEAT_SOAK_S: u32 = 480;
/// The longest a standard confirmation's heat soak runs, s: short, the card
/// is warm from the search.
pub const STANDARD_SOAK_S: u32 = 120;
/// What [`estimate`] counts for a heat soak, s: most cards settle in a few minutes.
const HEAT_SOAK_TYPICAL_S: u32 = 300;

/// The confirmation over the whole curve with load changes (description 7.2).
/// Standard: a short heat soak (a result is used on a warm card), the Quick
/// test, a rendered game at 60 fps, a ray-traced step (it fails a step or two
/// before a game does, gpu-vf-curves 6.1) and a cold start.
/// Quick: the same patterns, shorter, without the cold start, then the hard
/// steps. Thorough: a heat
/// soak, then every step of the Thorough test (rendered and ray-traced ones
/// too) for about half its time, and a cold start.
pub fn confirm_steps(pace: Pace, length: Length) -> Vec<(StepKind, u32)> {
    use StepKind::*;
    match (pace, length) {
        (Pace::Real, Length::Quick) => vec![
            (WarmUp, 10),
            (Frames60, 15),
            (Frames144, 12),
            (Frames240, 12),
            (Medium, 15),
            (Spikes, 15),
            (BurstAfterIdle, 19),
            (Loading, 25),
            (Heavy, 8),
            (Memory, 10),
            (Scene60, 10),
            (Power, 12),
            (RayTrace, 12),
        ],
        (Pace::Real, Length::Standard) => {
            let mut v = vec![(HeatSoak, STANDARD_SOAK_S)];
            v.extend(Preset::Quick.steps());
            v.push((Scene60, 30));
            v.push((RayTrace, 20));
            v.push((ColdStart, 35));
            v
        }
        (Pace::Real, Length::Thorough) => vec![
            (HeatSoak, HEAT_SOAK_S),
            (Frames60, 60),
            (Frames144, 45),
            (Frames240, 45),
            (Medium, 60),
            (Spikes, 60),
            (Ramp, 30),
            (BurstAfterIdle, 72),
            (Loading, 90),
            (Heavy, 30),
            (Memory, 45),
            (Scene60, 60),
            (Scene144, 45),
            (SceneSpikes, 45),
            (SceneFull, 60),
            (Power, 60),
            (RayTrace, 60),
            (ColdStart, 45),
        ],
        (Pace::Demo, Length::Quick) => vec![(Frames60, 5), (Spikes, 15), (Memory, 5), (Power, 5), (RayTrace, 12)],
        (Pace::Demo, Length::Standard) => {
            vec![(HeatSoak, 60), (Frames60, 5), (Spikes, 15), (BurstAfterIdle, 19), (Memory, 5), (Power, 5), (RayTrace, 12)]
        }
        (Pace::Demo, Length::Thorough) => vec![
            (HeatSoak, 120),
            (Frames60, 5),
            (Scene60, 5),
            (Spikes, 15),
            (BurstAfterIdle, 19),
            (Memory, 5),
            (SceneFull, 5),
            (Power, 5),
            (RayTrace, 12),
        ],
    }
}

/// Where a walk past [`NVIDIA_CORE_REACH`] usually ends, MHz: the edge, or the
/// voltage's floor, on the simulated RTX 50 cards.
const LONG_REACH_TYPICAL: f64 = 510.0;

/// What a search with `plan` takes at `length`, about, s: the stock
/// measurement, the candidates a walk usually tries (half its coarse steps to
/// the edge, the one that fails and a fine one; on a long reach those to
/// [`LONG_REACH_TYPICAL`]), the memory's reference, the balance's few, the
/// confirmation, the result's measurement and stock's second one, with the
/// time between steps (the values written, the readings settled) and the
/// load's setup.
pub fn estimate(plan: &Plan, pace: Pace, length: Length) -> u32 {
    const SETUP_S: f64 = 40.0;
    const PER_CANDIDATE_S: f64 = 3.0;
    const PER_STEP_S: f64 = 0.5;
    let steps_s = |v: &[(StepKind, u32)]| {
        v.iter().map(|(k, s)| f64::from(if *k == StepKind::HeatSoak { (*s).min(HEAT_SOAK_TYPICAL_S) } else { *s }) + PER_STEP_S).sum::<f64>()
    };
    let check_s = |c: Check| steps_s(&check_steps(c, pace, length)) + PER_CANDIDATE_S;
    let mut total = SETUP_S + steps_s(&baseline_steps(pace));
    for w in &plan.walks {
        let reach = ((w.limit - w.range.stock) * w.dir).abs();
        let coarse = |reach: f64| (reach / w.coarse.max(1.0)).ceil().max(1.0);
        let tries = if reach > w.reach {
            coarse(reach.min(LONG_REACH_TYPICAL))
        } else {
            ((coarse(reach) / 2.0).ceil() + 2.0).min(coarse(reach) + 1.0)
        };
        total += tries * check_s(w.check);
    }
    if plan.balance.is_some() {
        total += 4.0 * check_s(Check::Balance);
    }
    let memory = plan.walks.iter().any(|w| w.setting == Setting::MemOffset);
    if memory {
        total += steps_s(&memory_reference_steps(pace, length)) + PER_CANDIDATE_S;
    }
    total += steps_s(&confirm_steps(pace, length)) + 2.0 * steps_s(&measure_steps(pace, memory)) + PER_CANDIDATE_S;
    total.round() as u32
}

/// The result's measurement, and stock's second one after it: the same steps
/// as stock's first, the warm-up too. The confirmation ends with a cold start,
/// and a card that slows down for heat runs faster for a while after it.
pub fn measure_steps(pace: Pace, memory: bool) -> Vec<(StepKind, u32)> {
    baseline_steps(pace).into_iter().filter(|(k, _)| measured(*k) && (memory || *k != StepKind::Memory)).collect()
}

/// The heavy step's part of a measurement: the card a little under its power
/// limit, at the clocks a game runs that doesn't reach it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, serde::Deserialize)]
pub struct Light {
    pub work_per_s: Option<f64>,
    pub power_w: Option<f64>,
    pub clock_mhz: Option<f64>,
    /// The card ran at its power limit all the same.
    pub limited: Option<bool>,
}

/// What a set of measurement steps found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, serde::Deserialize)]
pub struct Measure {
    /// Full power: work per second (millions of job steps), power, clock,
    /// voltage. (In records from before the full-power load, the heavy step's:
    /// never compared with these, as every search measures stock itself.)
    pub work_per_s: Option<f64>,
    pub power_w: Option<f64>,
    pub clock_mhz: Option<f64>,
    pub voltage_mv: Option<f64>,
    /// The card's power limit then, W, and whether it ran at it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power_limit_w: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limited: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light: Option<Light>,
    /// The game at 60 fps: the same work at any clock, so only its power.
    pub game_power_w: Option<f64>,
    /// The memory check's speed, GB/s.
    pub mem_gbps: Option<f64>,
    /// The highest GPU temperature during the full-power step, °C: two
    /// measurements at different temperatures are of two different cards
    /// (the clock bins and the leakage follow it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temp_c: Option<f64>,
}

impl Measure {
    /// From the steps' kinds and averages.
    pub fn of(steps: &[(StepKind, Option<Measured>)]) -> Measure {
        let mut m = Measure::default();
        for (k, me) in steps {
            let Some(me) = me else { continue };
            let work = Some(me.work_per_s).filter(|w| *w > 0.0);
            match k {
                StepKind::Power => {
                    m.work_per_s = work;
                    m.power_w = me.power_w;
                    m.clock_mhz = me.clock_mhz;
                    m.voltage_mv = me.voltage_mv;
                    m.power_limit_w = me.power_limit_w;
                    m.limited = me.limited;
                }
                StepKind::Heavy => m.light = Some(Light { work_per_s: work, power_w: me.power_w, clock_mhz: me.clock_mhz, limited: me.limited }),
                StepKind::Frames60 => m.game_power_w = me.power_w,
                StepKind::Memory => m.mem_gbps = me.mem_gbps,
                _ => {}
            }
        }
        m
    }

    /// Full power and the heavy step, for the work per watt.
    pub fn loads(&self) -> [Option<Load>; 2] {
        let load = |work: Option<f64>, power_w: Option<f64>| Some(Load { work: work?, power_w: power_w? });
        [load(self.work_per_s, self.power_w), self.light.and_then(|l| load(l.work_per_s, l.power_w))]
    }

    /// The clock the card runs under a load that doesn't reach its power
    /// limit: near the top of its curve.
    pub fn top_mhz(&self) -> Option<f64> {
        self.light.and_then(|l| l.clock_mhz).or(self.clock_mhz)
    }
}

/// Whether a memory candidate held: no data error and no slower than the last
/// good value (description 5.2).
pub fn memory_held(before_gbs: Option<f64>, now_gbs: Option<f64>, errors: u64) -> bool {
    match (before_gbs, now_gbs) {
        (Some(b), Some(n)) => !memory_too_high(b, n, errors),
        // Without a speed only the data counts; no speed at all is no verdict
        // the search can use, so it counts as too high.
        (None, Some(_)) => errors == 0,
        (_, None) => false,
    }
}

/// The gain of the result over stock, measured the same way.
#[derive(Clone, Debug, Default, PartialEq, Serialize, serde::Deserialize)]
pub struct Gain {
    /// Full power: work per second against stock's, %.
    pub speed_pct: Option<f64>,
    /// Full power: power against stock's, W (negative: less).
    pub power_w: Option<f64>,
    /// Both ran at the card's power limit: the same power by definition.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub at_limit: bool,
    /// The heavy step, under the limit: the same two.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light_speed_pct: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light_power_w: Option<f64>,
    /// The game at 60 fps: power against stock's, W.
    pub game_power_w: Option<f64>,
    /// The memory check's speed against stock's, %.
    pub memory_pct: Option<f64>,
    /// Nothing measurably better.
    pub nothing: bool,
    /// In words: "+4 % faster, 12 W more; in a game at 60 fps 38 W less".
    pub text: String,
}

fn watts(d: f64) -> String {
    if d.abs() < SAME_POWER_W {
        "the same power".into()
    } else if d < 0.0 {
        format!("{} W less", (-d).round())
    } else {
        format!("{} W more", d.round())
    }
}

/// Two cards' full-load temperatures this far apart, °C, are said in the
/// gain's text: the clock bins and the leakage differ by then.
pub const WARMER_C: f64 = 5.0;

impl Measure {
    /// The mean of two measurements of the same values, field by field
    /// (a field only one has is that one's).
    pub fn mean(a: &Measure, b: &Measure) -> Measure {
        let m = |x: Option<f64>, y: Option<f64>| match (x, y) {
            (Some(x), Some(y)) => Some((x + y) / 2.0),
            (x, y) => x.or(y),
        };
        Measure {
            work_per_s: m(a.work_per_s, b.work_per_s),
            power_w: m(a.power_w, b.power_w),
            clock_mhz: m(a.clock_mhz, b.clock_mhz),
            voltage_mv: m(a.voltage_mv, b.voltage_mv),
            power_limit_w: a.power_limit_w.or(b.power_limit_w),
            // At the limit in one of them is enough: the other ran there too or
            // only just didn't.
            limited: a.limited.zip(b.limited).map(|(a, b)| a || b).or(a.limited).or(b.limited),
            light: match (a.light, b.light) {
                (Some(a), Some(b)) => Some(Light {
                    work_per_s: m(a.work_per_s, b.work_per_s),
                    power_w: m(a.power_w, b.power_w),
                    clock_mhz: m(a.clock_mhz, b.clock_mhz),
                    limited: a.limited.zip(b.limited).map(|(a, b)| a || b),
                }),
                (a, b) => a.or(b),
            },
            game_power_w: m(a.game_power_w, b.game_power_w),
            mem_gbps: m(a.mem_gbps, b.mem_gbps),
            temp_c: m(a.temp_c, b.temp_c),
        }
    }
}

/// Compares the result with stock, measured once.
#[cfg(test)]
pub fn gain(goal: Goal, base: &Measure, tuned: &Measure) -> Gain {
    gain_between(goal, base, None, tuned)
}

/// Compares the result with stock as measured before the search (`before`)
/// and again after the result (`after`): against the mean of both, and a
/// difference no larger than the two stock runs are apart isn't counted
/// (the card warmed up in between, which moves speed and power by itself).
/// Without `after` the result is compared with `before` alone, and the text
/// says so when the two were measured at clearly different temperatures.
pub fn gain_between(goal: Goal, before: &Measure, after: Option<&Measure>, tuned: &Measure) -> Gain {
    let mean = after.map(|a| Measure::mean(before, a));
    let base = mean.as_ref().unwrap_or(before);
    let pct = |b: Option<f64>, t: Option<f64>| match (b, t) {
        (Some(b), Some(t)) if b > 0.0 => Some((t / b - 1.0) * 100.0),
        _ => None,
    };
    let diff = |a: Option<f64>, b: Option<f64>| Some(b? - a?);
    // How far apart the two stock runs are: what a difference must exceed.
    let apart = |f: fn(&Measure) -> Option<f64>, share: bool| -> f64 {
        match (f(before), after.and_then(f)) {
            (Some(a), Some(b)) if share && a > 0.0 => ((b / a - 1.0) * 100.0).abs(),
            (Some(a), Some(b)) if !share => (b - a).abs(),
            _ => 0.0,
        }
    };
    let speed_apart = apart(|m| m.work_per_s, true);
    let power_apart = apart(|m| m.power_w, false);
    let game_apart = apart(|m| m.game_power_w, false);
    let memory_apart = apart(|m| m.mem_gbps, true);
    let light_work: fn(&Measure) -> Option<f64> = |m| m.light?.work_per_s;
    let light_watts: fn(&Measure) -> Option<f64> = |m| m.light?.power_w;
    let speed = pct(base.work_per_s, tuned.work_per_s);
    let power = diff(base.power_w, tuned.power_w);
    let light_speed = pct(light_work(base), light_work(tuned));
    let light_power = diff(light_watts(base), light_watts(tuned));
    let game = diff(base.game_power_w, tuned.game_power_w);
    let memory = pct(base.mem_gbps, tuned.mem_gbps);
    // Work per watt under each load against stock's, and how far apart stock's
    // two runs are in it.
    let per_watt = |l: Load| l.work / l.power_w;
    let per_watts: Vec<(f64, f64)> = (0..2)
        .filter_map(|i| {
            let (b, t) = (base.loads()[i]?, tuned.loads()[i]?);
            let spread = match (before.loads()[i], after.and_then(|a| a.loads()[i])) {
                (Some(a), Some(b)) => (per_watt(b) / per_watt(a) - 1.0).abs(),
                _ => 0.0,
            };
            Some((per_watt(t) / per_watt(b) - 1.0, spread))
        })
        .collect();
    // At the card's power limit the two draw the same whatever the values are:
    // what the result does shows as speed there, and as watts under the limit.
    let at_limit = base.limited == Some(true) && tuned.limited == Some(true);
    let light_limited = |m: &Measure| m.light.and_then(|l| l.limited) == Some(true);
    let mut parts = Vec::new();
    let said = |speed: Option<f64>, watts_too: Option<f64>| {
        let sp = speed.map(|s| {
            if s.abs() < SAME_SPEED * 100.0 {
                "the same speed".to_string()
            } else if s > 0.0 {
                format!("+{:.0} % faster", s.max(1.0))
            } else {
                format!("{:.0} % slower", (-s).max(1.0))
            }
        });
        let both: Vec<String> = sp.into_iter().chain(watts_too.map(watts)).collect();
        (!both.is_empty()).then(|| both.join(", "))
    };
    if at_limit {
        parts.extend(said(speed, None).map(|t| format!("at the power limit: {t}")));
        if !(light_limited(base) && light_limited(tuned)) {
            parts.extend(said(light_speed, light_power).map(|t| format!("below it: {t}")));
        }
    } else {
        parts.extend(said(speed, power).map(|t| format!("full load: {t}")));
    }
    if let Some(g) = game {
        parts.push(format!("a game at 60 fps: {}", watts(g)));
    }
    if let Some(m) = memory.filter(|m| m.abs() >= 0.5) {
        parts.push(format!("memory {}{:.1} %", if m > 0.0 { "+" } else { "" }, m));
    }
    // Each kind of gain twice: as measured, and beyond what stock's two runs
    // are apart.
    let faster_by = |extra: bool| {
        speed.is_some_and(|s| s >= SAME_SPEED * 100.0 && (!extra || s > speed_apart))
            || light_speed.is_some_and(|s| s >= SAME_SPEED * 100.0 && (!extra || s > apart(light_work, true)))
            || memory.is_some_and(|m| m >= 0.5 && (!extra || m > memory_apart))
    };
    let saves_by = |extra: bool| {
        power.is_some_and(|p| p <= -SAME_POWER_W && (!extra || -p > power_apart))
            || light_power.is_some_and(|p| p <= -SAME_POWER_W && (!extra || -p > apart(light_watts, false)))
            || game.is_some_and(|g| g <= -SAME_POWER_W && (!extra || -g > game_apart))
    };
    let per_watt_by = |extra: bool| per_watts.iter().any(|(more, spread)| *more >= SAME_SPEED && (!extra || more > spread));
    let gains = |extra: bool| match goal {
        Goal::Faster => faster_by(extra),
        Goal::Efficient | Goal::Balanced => saves_by(extra) || per_watt_by(extra) || faster_by(extra),
    };
    let nothing = !gains(true);
    // Something measured, but no more than stock differs from itself.
    let drowned = nothing && gains(false);
    let body = parts.join("; ");
    let mut text = if nothing {
        if body.is_empty() {
            format!("\"{}\" gains nothing measurable on this card.", goal.name())
        } else {
            format!("\"{}\" gains nothing measurable on this card ({body}).", goal.name())
        }
    } else {
        match body.get(..1) {
            Some(first) => format!("{}{}.", first.to_uppercase(), &body[1..]),
            None => body,
        }
    };
    if drowned {
        let mut apart = Vec::new();
        if speed_apart >= 0.5 {
            apart.push(format!("{speed_apart:.0} % in speed"));
        }
        if power_apart >= 1.0 {
            apart.push(format!("{:.0} W", power_apart));
        }
        if game_apart >= 1.0 {
            apart.push(format!("{:.0} W in a game", game_apart));
        }
        text.push_str(&format!(
            " The card at stock, measured before and after, was as far apart itself{}.",
            if apart.is_empty() { String::new() } else { format!(" ({})", apart.join(", ")) }
        ));
    }
    match (after, before.temp_c, tuned.temp_c) {
        (None, Some(b), Some(t)) if (t - b).abs() >= WARMER_C => text.push_str(&format!(
            " Stock was measured at {b:.0} °C and the result at {t:.0} °C, and stock couldn't be measured again after it: part of the difference is the temperature."
        )),
        _ => {}
    }
    Gain {
        speed_pct: speed,
        power_w: power,
        at_limit,
        light_speed_pct: light_speed,
        light_power_w: light_power,
        game_power_w: game,
        memory_pct: memory,
        nothing,
        text,
    }
}

/// The value that failed when a set of values did, by which way each was
/// moved: a lowered voltage first, then a raised core clock offset, a raised
/// highest clock, a raised memory offset. Never a lowered clock or clock
/// limit: backing that off raises the clock at the same low voltage, which
/// asks more of the card, not less. `memory`: what failed points at the
/// memory (the memory check's step; a crash low on the curve), so a raised
/// memory offset comes first.
pub fn culprit(stock: &Stock, values: &State, memory: bool) -> Option<Setting> {
    let moved = |s: Setting| values.get(&s).zip(stock.limits.get(&s)).map_or(0.0, |(v, l)| v - l.stock);
    let raised = |s: Setting| moved(s) > 1e-9;
    if memory && raised(Setting::MemOffset) {
        return Some(Setting::MemOffset);
    }
    if moved(Setting::Voltage) < -1e-9 {
        return Some(Setting::Voltage);
    }
    [Setting::CoreOffset, Setting::CoreClockMax, Setting::MemOffset].into_iter().find(|s| raised(*s))
}

/// The value a failed confirmation (or a "Balanced" step) of `values` backs
/// off, one of the search's fine steps towards stock and never past it:
/// the [`culprit`], and where it goes.
pub fn back_off(stock: &Stock, values: &State, memory: bool) -> Option<(Setting, f64)> {
    back_steps(stock, values, memory, 1)
}

/// How many confirmations a result gets: the first, and one after each
/// back-off of [`confirm_back`].
pub const CONFIRM_TRIES: usize = 5;

/// How many fine steps the confirmation backs off after its `failures`-th
/// failure in a row: 1, 2, 4, 8. The walk checks a value for seconds on a
/// card that isn't hot, so the edge the heat soak finds can lie well below
/// the walk's; steps that double reach it in a few tries and still end near
/// it, where one step at a time would fail again and again.
pub fn confirm_back(failures: usize) -> u32 {
    1 << failures.saturating_sub(1).min(3)
}

/// [`back_off`] by `steps` fine steps.
pub fn back_steps(stock: &Stock, values: &State, memory: bool, steps: u32) -> Option<(Setting, f64)> {
    let s = culprit(stock, values, memory)?;
    let fine = fine_step(stock, s);
    let l = stock.limits.get(&s)?;
    let v = values[&s];
    let dir = if v > l.stock { 1.0 } else { -1.0 };
    let back = snap(l, v - dir * fine * f64::from(steps.max(1)));
    // Never past stock.
    let back = if (back - l.stock) * dir < 0.0 { l.stock } else { back };
    Some((s, back))
}

/// A value in words: "core offset +45 MHz".
pub fn value_text(s: Setting, v: f64) -> String {
    let unit = if s == Setting::Voltage { "mV" } else { "MHz" };
    let signed = matches!(s, Setting::CoreOffset | Setting::MemOffset);
    let num = if signed && v > 0.0 { format!("+{v}") } else { format!("{v}") };
    format!("{} {num} {unit}", s.label())
}

/// A value as short as it goes, for the page's graph: "+90 MHz", "1950 MHz".
fn short(s: Setting, v: f64) -> String {
    let signed = |v: f64| if v < 0.0 { format!("−{}", -v) } else { format!("+{v}") };
    match s {
        Setting::CoreOffset => format!("{} MHz", signed(v)),
        Setting::MemOffset => format!("memory {} MHz", signed(v)),
        Setting::Voltage if v > 0.0 => format!("{v} mV"),
        Setting::Voltage => format!("{} mV", signed(v)),
        Setting::PowerLimit => format!("{v} W"),
        _ => format!("{v} MHz"),
    }
}

/// The order the graph names values in.
const SHORT_ORDER: [Setting; 5] = [Setting::CoreOffset, Setting::Voltage, Setting::CoreClockMax, Setting::MemOffset, Setting::PowerLimit];

/// The values that differ from stock, short: "+90 MHz · 1950 MHz"; "Stock" when
/// none do.
pub fn short_text(stock: &Stock, s: &State) -> String {
    let parts: Vec<String> = SHORT_ORDER
        .iter()
        .filter_map(|k| {
            let (v, l) = (s.get(k)?, stock.limits.get(k)?);
            ((l.stock - v).abs() > 1e-9).then(|| short(*k, *v))
        })
        .collect();
    if parts.is_empty() { "Stock".into() } else { parts.join(" · ") }
}

/// The values that differ from stock, in words; "stock" when none do.
pub fn state_text(stock: &Stock, s: &State) -> String {
    let parts: Vec<String> = s
        .iter()
        .filter(|(k, v)| stock.limits.get(k).is_some_and(|l| (l.stock - **v).abs() > 1e-9))
        .map(|(k, v)| value_text(*k, *v))
        .collect();
    if parts.is_empty() { "stock".into() } else { parts.join(", ") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use candela_gputest::pattern::Work;
    use std::collections::BTreeMap;

    fn lim(stock: f64, min: f64, max: f64, step: f64, unreported: bool) -> Limit {
        Limit { stock, min, max, step, unreported }
    }

    /// A search's trust without the longer reach.
    const SHORT: Trust = Trust { long: false, ..Trust::ALL };
    /// ...and without a voltage reading.
    const BLIND: Trust = Trust { voltage: false, ..SHORT };

    /// An RTX 3090 through NVML: clock limit 210..2100 (stock 2100, unreported),
    /// core offset -1000..1000, memory offset -2000..1500.
    fn nvidia() -> Stock {
        let mut limits = BTreeMap::new();
        limits.insert(Setting::CoreClockMax, lim(2100.0, 210.0, 2100.0, 1.0, true));
        limits.insert(Setting::CoreOffset, lim(0.0, -1000.0, 1000.0, 1.0, false));
        limits.insert(Setting::MemOffset, lim(0.0, -2000.0, 1500.0, 1.0, false));
        Stock { card: "nvml:GPU-1".into(), vendor: Vendor::Nvidia, limits }
    }

    /// A Radeon through ADLX: voltage 700..1150 (stock) in steps of 5, core offset
    /// ±500 in steps of 2.
    fn amd() -> Stock {
        let mut limits = BTreeMap::new();
        limits.insert(Setting::Voltage, lim(1150.0, 700.0, 1150.0, 5.0, false));
        limits.insert(Setting::CoreOffset, lim(0.0, -500.0, 500.0, 2.0, false));
        Stock { card: "adlx:1".into(), vendor: Vendor::Amd, limits }
    }

    #[test]
    fn nvidia_efficient_sets_a_limit_at_the_top_clock_then_raises_the_offset() {
        let p = plan(Goal::Efficient, &nvidia(), Some(1968.0), SHORT).unwrap();
        assert_eq!(p.fixed[&Setting::CoreClockMax], 1965.0);
        assert_eq!(p.walks.len(), 1);
        let w = &p.walks[0];
        assert_eq!((w.setting, w.dir, w.fine, w.coarse, w.limit), (Setting::CoreOffset, 1.0, 15.0, 30.0, 300.0), "never to the driver's +1000");
        // A driver whose range ends inside the reach.
        let mut short = nvidia();
        short.limits.get_mut(&Setting::CoreOffset).unwrap().max = 250.0;
        let w = plan(Goal::Efficient, &short, Some(1968.0), SHORT).unwrap().walks[0].clone();
        assert_eq!(w.limit, 250.0);
        // With the undervolt measured: as far as the driver goes; "Faster" never.
        let w = plan(Goal::Efficient, &nvidia(), Some(1968.0), Trust::ALL).unwrap().walks[0].clone();
        assert_eq!((w.limit, w.reach, w.coarse), (1000.0, 300.0, 30.0));
        assert_eq!(plan(Goal::Faster, &nvidia(), None, Trust::ALL).unwrap().walks[0].limit, 300.0);
        // Never at the card's own top (that is no limit).
        let p = plan(Goal::Efficient, &nvidia(), Some(2200.0), SHORT).unwrap();
        assert_eq!(p.fixed[&Setting::CoreClockMax], 2085.0);
        assert!(plan(Goal::Efficient, &nvidia(), None, SHORT).is_err());
        // Balanced also walks the limit down from there.
        let p = plan(Goal::Balanced, &nvidia(), Some(1968.0), SHORT).unwrap();
        let b = p.balance.unwrap();
        assert_eq!((b.setting, b.dir, b.fine, b.limit), (Setting::CoreClockMax, -1.0, 60.0, 1365.0));
    }

    /// The result that hung an RTX 5090 (2026-12-25), from when the walk went
    /// to the driver's end: not confirmed again.
    #[test]
    fn a_result_past_the_reach_is_not_confirmed_again() {
        let st = nvidia();
        let p = plan(Goal::Balanced, &st, Some(1968.0), SHORT).unwrap();
        let v = |offset: f64| -> State { [(Setting::CoreOffset, offset), (Setting::CoreClockMax, 1905.0)].into_iter().collect() };
        assert_eq!(
            planned(&p, &st, &v(970.0)),
            Err("core clock offset +970 MHz is further than a search goes now (core clock offset +300 MHz)".into())
        );
        assert_eq!(planned(&p, &st, &v(270.0)), Ok(()));
    }

    #[test]
    fn nvidia_faster_raises_core_then_memory() {
        let p = plan(Goal::Faster, &nvidia(), None, SHORT).unwrap();
        assert!(p.fixed.is_empty());
        let s: Vec<(Setting, f64, Check)> = p.walks.iter().map(|w| (w.setting, w.limit, w.check)).collect();
        assert_eq!(s, [(Setting::CoreOffset, 300.0, Check::Core), (Setting::MemOffset, 1500.0, Check::Memory)]);
    }

    #[test]
    fn amd_plans_follow_the_drivers_steps() {
        let p = plan(Goal::Efficient, &amd(), None, SHORT).unwrap();
        let w = &p.walks[0];
        assert_eq!((w.setting, w.dir, w.fine, w.coarse, w.limit), (Setting::Voltage, -1.0, 10.0, 20.0, 950.0));
        let p = plan(Goal::Balanced, &amd(), None, SHORT).unwrap();
        let b = p.balance.unwrap();
        assert_eq!((b.setting, b.fine, b.limit), (Setting::CoreOffset, 50.0, -500.0));
        let p = plan(Goal::Faster, &amd(), None, SHORT).unwrap();
        assert_eq!((p.walks[0].setting, p.walks[0].fine, p.walks[0].limit), (Setting::CoreOffset, 26.0, 300.0));
        // AMD on Linux: a voltage offset of 0 stock down to -100 (RDNA 2's own
        // floor), the clock limit for Balanced.
        let mut l = BTreeMap::new();
        l.insert(Setting::Voltage, lim(0.0, -100.0, 0.0, 1.0, false));
        l.insert(Setting::CoreClockMax, lim(2430.0, 500.0, 3000.0, 1.0, false));
        let linux = Stock { card: "amdgpu:0000:03:00.0".into(), vendor: Vendor::Amd, limits: l };
        let p = plan(Goal::Balanced, &linux, None, SHORT).unwrap();
        assert_eq!(p.walks[0].limit, -100.0);
        assert_eq!(p.balance.unwrap().setting, Setting::CoreClockMax);
        // Faster on Linux (description 11.1): the same search as on Windows, the
        // highest core clock and the memory raised within the kernel's range.
        let mut linux = linux;
        linux.limits.insert(Setting::MemOffset, lim(0.0, -1122.0, 281.0, 1.0, false));
        let p = plan(Goal::Faster, &linux, None, SHORT).unwrap();
        assert_eq!((p.walks[0].setting, p.walks[0].fine, p.walks[0].limit), (Setting::CoreClockMax, 25.0, 2730.0));
        let m = &p.walks[1];
        assert_eq!((m.setting, m.fine, m.check), (Setting::MemOffset, 20.0, Check::Memory));
        assert!(m.limit > 0.0 && m.limit <= 281.0, "{}", m.limit);
        // Efficient and Balanced leave the memory alone.
        assert!(plan(Goal::Balanced, &linux, None, SHORT).unwrap().walks.iter().all(|w| w.setting != Setting::MemOffset));
        // No voltage: no undervolt.
        let mut none = amd();
        none.limits.remove(&Setting::Voltage);
        assert!(plan(Goal::Efficient, &none, None, SHORT).unwrap_err().contains("voltage"));
    }

    #[test]
    fn amd_faster_raises_the_core_only_where_the_voltage_is_read() {
        // Linux, the voltage read (hwmon in0_input): the core, then the memory.
        let mut l = BTreeMap::new();
        l.insert(Setting::Voltage, lim(0.0, -450.0, 0.0, 1.0, false));
        l.insert(Setting::CoreClockMax, lim(2430.0, 500.0, 3000.0, 1.0, false));
        l.insert(Setting::MemOffset, lim(0.0, -1122.0, 281.0, 1.0, false));
        let linux = Stock { card: "amdgpu:0000:03:00.0".into(), vendor: Vendor::Amd, limits: l };
        let p = plan(Goal::Faster, &linux, None, SHORT).unwrap();
        let s: Vec<Setting> = p.walks.iter().map(|w| w.setting).collect();
        assert_eq!((s, p.note), (vec![Setting::CoreClockMax, Setting::MemOffset], None));
        // Not read: the memory only, and why.
        let p = plan(Goal::Faster, &linux, None, BLIND).unwrap();
        let s: Vec<Setting> = p.walks.iter().map(|w| w.setting).collect();
        assert_eq!(s, [Setting::MemOffset]);
        assert_eq!(p.note.as_deref(), Some(AMD_FASTER_MEMORY_ONLY));
        // No memory clock either (ADLX's fake card): nothing "Faster" may move.
        let e = plan(Goal::Faster, &amd(), None, BLIND).unwrap_err();
        assert!(e.contains("core voltage can't be read") && e.contains("no memory clock"), "{e}");
        // The undervolts and NVIDIA don't depend on it: NVIDIA's offsets move
        // clocks, not the curve's voltages.
        assert_eq!(plan(Goal::Efficient, &linux, None, BLIND).unwrap().walks.len(), 1);
        let n = plan(Goal::Faster, &nvidia(), None, BLIND).unwrap();
        assert_eq!((n.walks.len(), n.note), (2, None));
    }

    #[test]
    fn a_voltage_stop_ends_the_walk_at_the_last_good_value() {
        let w = plan(Goal::Faster, &nvidia(), None, SHORT).unwrap().walks[0].clone();
        let mut k = Walker::new(w.clone(), 0.0, Length::Standard);
        assert!(k.none_held());
        k.over_voltage();
        assert_eq!((k.candidate(), k.result(), k.tried.clone()), (None, 0.0, vec![(30.0, false)]));
        let mut k = Walker::new(w, 0.0, Length::Standard);
        k.passed(None);
        k.passed(None);
        assert!(!k.none_held());
        k.over_voltage();
        assert_eq!((k.candidate(), k.result()), (None, 30.0));
    }

    #[test]
    fn the_walker_goes_coarse_then_fine_and_keeps_a_margin() {
        let w = plan(Goal::Faster, &nvidia(), None, SHORT).unwrap().walks[0].clone();
        let mut k = Walker::new(w, 0.0, Length::Standard);
        // +30, +60, +90 hold, +120 fails; +105 holds, +120 is known bad: done.
        let mut seen = Vec::new();
        while let Some(v) = k.candidate() {
            seen.push(v);
            if v <= 105.0 { k.passed(None) } else { k.failed() }
        }
        assert_eq!(seen, [30.0, 60.0, 90.0, 120.0, 105.0]);
        assert_eq!(k.good, 105.0);
        assert_eq!(k.result(), 75.0, "two fine steps back");
        assert_eq!(k.result_after_fault(), 60.0, "one more after a hang");
        assert_eq!(k.no_edge(), None);
        // The first step fails: stock stays.
        let w = plan(Goal::Faster, &nvidia(), None, SHORT).unwrap().walks[0].clone();
        let mut k = Walker::new(w, 0.0, Length::Standard);
        k.failed();
        assert_eq!(k.candidate(), Some(15.0));
        k.failed();
        assert_eq!((k.candidate(), k.result()), (None, 0.0));
        // Downwards on a grid of 5 mV: AMD's voltage.
        let w = plan(Goal::Efficient, &amd(), None, SHORT).unwrap().walks[0].clone();
        let mut k = Walker::new(w, 1150.0, Length::Standard);
        let mut seen = Vec::new();
        while let Some(v) = k.candidate() {
            seen.push(v);
            if v >= 1100.0 { k.passed(None) } else { k.failed() }
        }
        assert_eq!(seen, [1130.0, 1110.0, 1090.0, 1100.0]);
        assert_eq!(k.result(), 1120.0);
        // Stops at its limit.
        let mut w = plan(Goal::Faster, &nvidia(), None, SHORT).unwrap().walks[0].clone();
        w.limit = 45.0;
        let mut k = Walker::new(w, 0.0, Length::Standard);
        let mut seen = Vec::new();
        while let Some(v) = k.candidate() {
            seen.push(v);
            k.passed(None);
        }
        assert_eq!(seen, [30.0, 45.0]);
        assert_eq!(k.result(), 15.0);
        assert_eq!(k.no_edge(), Some(NoEdge::Bound(45.0)), "ended at its own bound with nothing failed");
    }

    /// Past +300 MHz only with the undervolt measured, in equal steps, down to
    /// the voltage's floor. Without a failure the result is a usual undervolt.
    #[test]
    fn a_long_reach_needs_the_voltage_and_ends_at_its_floor() {
        let w = plan(Goal::Efficient, &nvidia(), Some(1968.0), Trust::ALL).unwrap().walks[0].clone();
        // The voltage falls by 1 % every 30 MHz.
        let run = |edge: f64, blind_from: f64| {
            let mut k = Walker::new(w.clone(), 0.0, Length::Standard);
            while let Some(v) = k.candidate() {
                if v <= edge { k.passed((v < blind_from).then_some(v / 3000.0)) } else { k.failed() }
            }
            k
        };
        let k = run(5000.0, 5000.0);
        let seen: Vec<f64> = k.tried.iter().map(|t| t.0).collect();
        let equal: Vec<f64> = (1..=15).map(|n| f64::from(n) * 30.0).collect();
        assert_eq!(seen, equal, "30 MHz at a time, to 15 % below stock");
        assert_eq!((k.no_edge(), k.result(), k.capped()), (Some(NoEdge::Floor(450.0)), 300.0, None), "10 % below stock at most");
        // An edge past that changes nothing: what held for a minute there is no result.
        let k = run(400.0, 5000.0);
        assert_eq!((k.no_edge(), k.good, k.result(), k.capped()), (None, 390.0, 300.0, Some(390.0)));
        assert_eq!(k.result_after_fault(), 300.0);
        // An edge before it: two fine steps back from it.
        let k = run(310.0, 5000.0);
        assert_eq!((k.no_edge(), k.good, k.result(), k.capped()), (None, 300.0, 270.0, None));
        // The voltage not read any more at +240: no further than any card goes.
        let k = run(5000.0, 240.0);
        assert_eq!((k.no_edge(), k.result()), (Some(NoEdge::Bound(300.0)), 210.0));
        // Never read: half of what any card is moved.
        let k = run(5000.0, 0.0);
        assert_eq!((k.no_edge(), k.result()), (Some(NoEdge::Bound(300.0)), 150.0));
        // Stopped on the way with nothing failed: no more than that either.
        let mut k = Walker::new(w.clone(), 0.0, Length::Standard);
        for v in [30.0, 60.0, 90.0, 120.0, 150.0, 180.0, 210.0] {
            assert_eq!(k.candidate(), Some(v));
            k.passed(None);
        }
        assert_eq!(k.result(), 150.0);
        // The memory the same way: +1500 MHz without a failure is no edge.
        let w = plan(Goal::Faster, &nvidia(), None, SHORT).unwrap().walks[1].clone();
        let mut k = Walker::new(w, 0.0, Length::Standard);
        while k.candidate().is_some() {
            k.passed(None);
        }
        assert_eq!((k.no_edge(), k.result()), (Some(NoEdge::Bound(1500.0)), 750.0));
    }

    #[test]
    fn the_balancer_stops_when_the_work_per_watt_stops_rising() {
        let at = |work: f64, power_w: f64| Some(Load { work, power_w });
        let w = plan(Goal::Balanced, &nvidia(), Some(1968.0), SHORT).unwrap().balance.unwrap();
        let mut b = Balancer::new(w, 1965.0, [at(1000.0, 350.0), None]);
        assert_eq!(b.candidate(), Some(1965.0));
        b.measured([at(1000.0, 350.0), None]);
        assert_eq!(b.candidate(), Some(1905.0));
        b.measured([at(980.0, 320.0), None]); // +7 % per watt
        assert_eq!(b.candidate(), Some(1845.0));
        b.measured([at(960.0, 313.0), None]); // +0.2 %: not enough
        assert_eq!((b.candidate(), b.result()), (None, 1905.0));
        // Too slow ends it too.
        let w = plan(Goal::Balanced, &nvidia(), Some(1968.0), SHORT).unwrap().balance.unwrap();
        let mut b = Balancer::new(w.clone(), 1965.0, [at(1000.0, 350.0), None]);
        b.measured([at(1000.0, 350.0), None]);
        b.measured([at(850.0, 250.0), None]);
        assert_eq!(b.result(), 1965.0);
        // A step must save twice the share of power that it costs of speed:
        // 3 % slower for 4 % less power is more work per watt, and not worth it.
        let mut b = Balancer::new(w.clone(), 1965.0, [at(1000.0, 350.0), None]);
        b.measured([at(1000.0, 350.0), None]);
        b.measured([at(970.0, 336.0), None]);
        assert_eq!((b.candidate(), b.result()), (None, 1965.0));
        // 3 % slower for 8 % less power is.
        let mut b = Balancer::new(w, 1965.0, [at(1000.0, 350.0), None]);
        b.measured([at(1000.0, 350.0), None]);
        b.measured([at(970.0, 322.0), None]);
        assert_eq!((b.candidate(), b.result()), (Some(1845.0), 1905.0));
        // The next step is judged against the one before, not against stock:
        // 2 % more speed lost for 2 % more power saved ends it.
        b.measured([at(950.0, 315.0), None]);
        assert_eq!((b.candidate(), b.result()), (None, 1905.0));
    }

    /// A card at its power limit: full power stays as it is until the clock
    /// limit reaches the clock it runs there, so the heavy step says what a lower
    /// limit saves, and full power that it costs nothing there.
    #[test]
    fn the_balancer_weighs_both_loads_on_a_card_at_its_power_limit() {
        let at = |work: f64, power_w: f64| Some(Load { work, power_w });
        let w = plan(Goal::Balanced, &nvidia(), Some(1968.0), SHORT).unwrap().balance.unwrap();
        let mut b = Balancer::new(w.clone(), 1965.0, [at(1000.0, 350.0), at(1300.0, 342.0)]);
        // The undervolt: 6 % more work at the limit, 12 % less power under it.
        b.measured([at(1060.0, 350.0), at(1300.0, 301.0)]);
        assert_eq!(b.candidate(), Some(1905.0));
        b.measured([at(1060.0, 350.0), at(1261.0, 277.0)]);
        assert_eq!((b.candidate(), b.result()), (Some(1845.0), 1905.0), "3 % less work under the limit for 7 % less power");
        // Under one load 10 % slower than stock is too slow, whatever the mean is.
        b.measured([at(1060.0, 350.0), at(1160.0, 230.0)]);
        assert_eq!((b.candidate(), b.result()), (None, 1905.0));
        // Full power alone would have ended at the top.
        let mut b = Balancer::new(w.clone(), 1965.0, [at(1000.0, 350.0), None]);
        b.measured([at(1060.0, 350.0), None]);
        b.measured([at(1060.0, 350.0), None]);
        assert_eq!((b.candidate(), b.result()), (None, 1965.0));
        // Nothing measured: the walk ends.
        let mut b = Balancer::new(w, 1965.0, [at(1000.0, 350.0), None]);
        b.measured([None, None]);
        assert_eq!((b.candidate(), b.tried.clone()), (None, vec![(1965.0, None)]));
    }

    #[test]
    fn memory_holds_only_without_errors_and_without_slowing() {
        assert!(memory_held(Some(936.0), Some(950.0), 0));
        assert!(memory_held(Some(936.0), Some(934.0), 0), "within 0.5 %");
        assert!(!memory_held(Some(936.0), Some(930.0), 0));
        assert!(!memory_held(Some(936.0), Some(990.0), 1));
        assert!(!memory_held(Some(936.0), None, 0));
    }

    #[test]
    fn the_lengths_check_longer_or_shorter_and_keep_their_margin() {
        let total = |v: Vec<(StepKind, u32)>| v.iter().map(|(_, s)| *s).sum::<u32>();
        for c in [Check::Core, Check::Memory, Check::Balance] {
            let (q, s, t) = (
                total(check_steps(c, Pace::Real, Length::Quick)),
                total(check_steps(c, Pace::Real, Length::Standard)),
                total(check_steps(c, Pace::Real, Length::Thorough)),
            );
            assert!(q * 10 <= s * 7 && t >= 2 * s, "{c:?}: {q} {s} {t}");
            // Beside ray tracing: quick compute only, standard one rendered step.
            let rendered = |l: Length| check_steps(c, Pace::Real, l).iter().filter(|(k, _)| k.work() == Work::Scene).count();
            assert_eq!((rendered(Length::Quick), rendered(Length::Standard)), (0, 1), "{c:?}");
            assert!(rendered(Length::Thorough) >= 1);
        }
        // No value is called good without full power and ray tracing, last.
        for p in [Pace::Real, Pace::Demo] {
            for l in Length::ALL {
                for c in [Check::Core, Check::Memory, Check::Balance] {
                    let v: Vec<StepKind> = check_steps(c, p, l).iter().map(|x| x.0).collect();
                    assert_eq!(v[v.len() - 2..], [StepKind::Power, StepKind::RayTrace], "{c:?} {p:?} {l:?}");
                }
                let all = confirm_steps(p, l);
                assert_eq!(all.iter().filter(|(k, _)| matches!(k, StepKind::Power | StepKind::RayTrace)).count(), 2, "{p:?} {l:?}");
            }
            assert!(measure_steps(p, false).iter().map(|x| x.0).eq([StepKind::WarmUp, StepKind::Frames60, StepKind::Power, StepKind::Heavy]));
        }
        // Every step at least as long as its pattern needs.
        for p in [Pace::Real, Pace::Demo] {
            for l in Length::ALL {
                let all = [Check::Core, Check::Memory, Check::Balance].into_iter().flat_map(|c| check_steps(c, p, l)).chain(confirm_steps(p, l));
                for (k, s) in all {
                    assert!(s >= k.min_seconds(), "{p:?} {l:?}: {k:?} {s} s");
                }
            }
        }
        // The confirmations: quick about half of standard, thorough with the heat soak first.
        let (q, s) = (total(confirm_steps(Pace::Real, Length::Quick)), total(confirm_steps(Pace::Real, Length::Standard)));
        assert!(q * 10 <= s * 6, "{q} {s}");
        assert_eq!(confirm_steps(Pace::Real, Length::Thorough)[0], (StepKind::HeatSoak, HEAT_SOAK_S));
        assert!(!confirm_steps(Pace::Real, Length::Quick).iter().any(|(k, _)| *k == StepKind::ColdStart));
        // Standard confirms warm and with a ray-traced step too.
        let standard = confirm_steps(Pace::Real, Length::Standard);
        assert_eq!(standard[0], (StepKind::HeatSoak, STANDARD_SOAK_S));
        assert!(standard.iter().any(|(k, _)| *k == StepKind::RayTrace));
        // Standard keeps two fine steps back, thorough three.
        let w = walk(&nvidia(), Setting::CoreOffset, 1.0, 15.0, NVIDIA_CORE_REACH, Check::Core).unwrap();
        let mut std = Walker::new(w.clone(), 0.0, Length::Standard);
        let mut thorough = Walker::new(w, 0.0, Length::Thorough);
        for k in [&mut std, &mut thorough] {
            k.passed(None);
            k.passed(None);
            k.passed(None);
            k.failed();
        }
        assert_eq!((std.result(), thorough.result()), (60.0, 45.0));
        assert_eq!(Length::parse("thorough"), Some(Length::Thorough));
        assert_eq!(Length::default(), Length::Standard);
    }

    #[test]
    fn the_estimates_follow_the_lengths() {
        let p = plan(Goal::Faster, &nvidia(), Some(1950.0), SHORT).unwrap();
        let [q, s, t] = Length::ALL.map(|l| estimate(&p, Pace::Real, l));
        assert!(q * 10 <= s * 7 && t >= 2 * s, "{q} {s} {t}");
        assert!((15 * 60..=40 * 60).contains(&s), "standard {s} s");
        assert!(t <= 90 * 60, "thorough {t} s");
        // Efficient, Balanced and Faster, as the docs have them: on most cards, and
        // where the core offset goes past +300 MHz.
        let minutes = |trust: Trust| {
            Goal::ALL.map(|g| {
                let p = plan(g, &nvidia(), Some(1950.0), trust).unwrap();
                Length::ALL.map(|l| estimate(&p, Pace::Real, l).div_ceil(60))
            })
        };
        assert_eq!(minutes(SHORT), [[14, 22, 46], [16, 25, 53], [19, 30, 62]]);
        assert_eq!(minutes(Trust::ALL), [[21, 33, 74], [24, 36, 82], [19, 30, 62]]);
    }

    #[test]
    fn the_gain_is_said_honestly() {
        let base = Measure { work_per_s: Some(1000.0), power_w: Some(350.0), game_power_w: Some(180.0), ..Measure::default() };
        let fast = Measure { work_per_s: Some(1040.0), power_w: Some(362.0), game_power_w: Some(181.0), ..Measure::default() };
        let g = gain(Goal::Faster, &base, &fast);
        assert!(!g.nothing);
        assert_eq!(g.text, "Full load: +4 % faster, 12 W more; a game at 60 fps: the same power.");
        let eff = Measure { work_per_s: Some(1003.0), power_w: Some(312.0), game_power_w: Some(142.0), ..Measure::default() };
        let g = gain(Goal::Efficient, &base, &eff);
        assert_eq!(g.text, "Full load: the same speed, 38 W less; a game at 60 fps: 38 W less.");
        let same = Measure { work_per_s: Some(1002.0), power_w: Some(349.0), game_power_w: Some(179.0), ..Measure::default() };
        let g = gain(Goal::Efficient, &base, &same);
        assert!(g.nothing);
        assert!(g.text.starts_with("\"Efficient\" gains nothing measurable"), "{}", g.text);
        assert!(gain(Goal::Faster, &base, &same).nothing);
    }

    /// Stock measured before and after the result: the gain is against the
    /// mean of both, and one no larger than the two are apart is none.
    #[test]
    fn a_gain_inside_the_spread_of_the_two_stock_runs_is_none() {
        let m = |work: f64, power: f64, game: f64| Measure { work_per_s: Some(work), power_w: Some(power), game_power_w: Some(game), ..Measure::default() };
        let cool = m(1000.0, 350.0, 180.0);
        // Warm, stock itself is 3 % slower and draws 12 W more.
        let warm = m(970.0, 362.0, 181.0);
        // A result as fast as cool stock was: "+3 %" against warm stock alone.
        let tuned = m(1000.0, 356.0, 180.0);
        assert!(!gain(Goal::Faster, &warm, &tuned).nothing, "against one stock run it looks like a gain");
        let g = gain_between(Goal::Faster, &cool, Some(&warm), &tuned);
        assert!(g.nothing, "{g:?}");
        assert!((g.speed_pct.unwrap() - 1.52).abs() < 0.02, "against the mean of both: {g:?}");
        assert_eq!(g.text, "\"Faster\" gains nothing measurable on this card (full load: +2 % faster, the same power; a game at 60 fps: the same power). The card at stock, measured before and after, was as far apart itself (3 % in speed, 12 W, 1 W in a game).");
        // A saving larger than the spread is one.
        let saving = m(985.0, 318.0, 145.0);
        let g = gain_between(Goal::Efficient, &cool, Some(&warm), &saving);
        assert!(!g.nothing);
        assert_eq!(g.text, "Full load: the same speed, 38 W less; a game at 60 fps: 36 W less.");
        assert_eq!(Measure::mean(&cool, &warm).power_w, Some(356.0));
        // One stock run only, measured much cooler than the result: said.
        let cool = Measure { temp_c: Some(58.0), ..cool };
        let hot = Measure { temp_c: Some(74.0), ..saving };
        let g = gain_between(Goal::Efficient, &cool, None, &hot);
        assert!(g.text.ends_with("Stock was measured at 58 °C and the result at 74 °C, and stock couldn't be measured again after it: part of the difference is the temperature."), "{}", g.text);
    }

    /// At the power limit both draw the same: the gain there is speed, and the
    /// watts show under it.
    #[test]
    fn at_the_power_limit_the_gain_is_speed_and_below_it_watts() {
        let m = |work: f64, limited: bool, light: (f64, f64, bool), game: f64| Measure {
            work_per_s: Some(work),
            power_w: Some(350.0),
            limited: Some(limited),
            light: Some(Light { work_per_s: Some(light.0), power_w: Some(light.1), clock_mhz: Some(1935.0), limited: Some(light.2) }),
            game_power_w: Some(game),
            ..Measure::default()
        };
        let stock = m(1000.0, true, (1300.0, 342.0, false), 180.0);
        let g = gain(Goal::Efficient, &stock, &m(1060.0, true, (1301.0, 297.0, false), 142.0));
        assert_eq!(g.text, "At the power limit: +6 % faster; below it: the same speed, 45 W less; a game at 60 fps: 38 W less.");
        assert!(g.at_limit && !g.nothing);
        assert_eq!((g.light_power_w, g.power_w), (Some(-45.0), Some(0.0)));
        // Only the watts under the limit: a gain all the same.
        assert!(!gain(Goal::Balanced, &stock, &m(1000.0, true, (1300.0, 320.0, false), 180.0)).nothing);
        // The heavy step is held by the limit too: nothing "below it" to say.
        let held = m(1000.0, true, (1300.0, 350.0, true), 180.0);
        let g = gain(Goal::Efficient, &held, &m(1060.0, true, (1360.0, 350.0, true), 142.0));
        assert_eq!(g.text, "At the power limit: +6 % faster; a game at 60 fps: 38 W less.");
        // The result no longer reaches the limit: watts mean something again.
        let g = gain(Goal::Efficient, &stock, &Measure { power_w: Some(330.0), ..m(1060.0, false, (1300.0, 297.0, false), 142.0) });
        assert_eq!(g.text, "Full load: +6 % faster, 20 W less; a game at 60 fps: 38 W less.");
        // Stock differs from itself under the limit by as much: no gain there.
        let after = m(1000.0, true, (1300.0, 318.0, false), 180.0);
        let g = gain_between(Goal::Efficient, &stock, Some(&after), &m(1002.0, true, (1300.0, 325.0, false), 180.0));
        assert!(g.nothing, "{g:?}");
    }

    /// The value that asks too much, by which way each was moved.
    #[test]
    fn the_culprit_is_never_a_lowered_clock() {
        // AMD on Windows, "Balanced": the voltage lowered, the clock lowered.
        let st = amd();
        let v: State = [(Setting::Voltage, 1100.0), (Setting::CoreOffset, -100.0)].into_iter().collect();
        assert_eq!(culprit(&st, &v, false), Some(Setting::Voltage));
        assert_eq!(back_off(&st, &v, false), Some((Setting::Voltage, 1110.0)), "more voltage, the clock as it is");
        // The lowered clock alone is nothing to back off.
        let v: State = [(Setting::CoreOffset, -100.0)].into_iter().collect();
        assert_eq!(culprit(&st, &v, false), None);
        // NVIDIA: the raised offset, never the lowered limit; the memory when
        // the memory check failed.
        let st = nvidia();
        let v: State = [(Setting::CoreOffset, 90.0), (Setting::CoreClockMax, 1890.0)].into_iter().collect();
        assert_eq!(back_off(&st, &v, false), Some((Setting::CoreOffset, 75.0)));
        let v: State = [(Setting::CoreOffset, 90.0), (Setting::MemOffset, 500.0)].into_iter().collect();
        assert_eq!(back_off(&st, &v, true), Some((Setting::MemOffset, 450.0)));
        assert_eq!(back_off(&st, &v, false), Some((Setting::CoreOffset, 75.0)));
        // Never past stock.
        let v: State = [(Setting::CoreOffset, 10.0)].into_iter().collect();
        assert_eq!(back_off(&st, &v, false), Some((Setting::CoreOffset, 0.0)));
        // A confirmation backs off in steps that double: 1, 2, 4, 8.
        assert_eq!([1, 2, 3, 4, 5].map(confirm_back), [1, 2, 4, 8, 8]);
        let v: State = [(Setting::CoreOffset, 630.0), (Setting::CoreClockMax, 1890.0)].into_iter().collect();
        assert_eq!(back_steps(&st, &v, false, 4), Some((Setting::CoreOffset, 570.0)));
        let v: State = [(Setting::CoreOffset, 45.0)].into_iter().collect();
        assert_eq!(back_steps(&st, &v, false, 8), Some((Setting::CoreOffset, 0.0)), "never past stock");
    }

    #[test]
    fn values_in_words() {
        let st = nvidia();
        let mut s = st.state();
        assert_eq!(state_text(&st, &s), "stock");
        s.insert(Setting::CoreOffset, 45.0);
        s.insert(Setting::CoreClockMax, 1965.0);
        assert_eq!(state_text(&st, &s), "core clock offset +45 MHz, core clock limit 1965 MHz");
        assert_eq!(value_text(Setting::Voltage, -30.0), "core voltage -30 mV");
    }
}
