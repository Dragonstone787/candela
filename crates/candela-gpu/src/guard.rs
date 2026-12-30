//! The guard of the automatic tuning (the GPU stability module's stage 2): the
//! rules every value a search computes must pass before the service writes it,
//! apart from any driver so each rule is tested on its own. The service enforces
//! them in one place, [`crate::Service::guarded_set`]; nothing else in Candela
//! writes for the tuning.
//!
//! Sources: docs/protocols/gpu-undervolt-interfaces.md (sections 6, 7, 8.3, 11 and 11.1)
//! and docs/protocols/gpu-stability-testing.md (5.2, 7.3), plus the owner's rules
//! for the three goals.
//!
//! - **Only four values**, ever ([`TUNABLE`]): the core voltage (AMD), the core
//!   clock offset, the core clock limit and the memory clock offset. Power,
//!   current, temperature and voltage limits, fans, the minimum clock, P-state
//!   tables, firmware and driver settings are refused whatever the search asks.
//! - **Never more voltage than stock**: the voltage at or below the card's stock
//!   value; for "Faster" exactly at stock.
//! - **Within the driver's range**: every value inside the minimum and maximum
//!   the driver itself reports, in its steps, a whole number.
//! - **Not above the stock top clock** for "Efficient" and "Balanced": a clock
//!   limit at or below stock, an AMD clock offset (which moves AMD's maximum
//!   clock) at or below 0, no memory change; an NVIDIA positive core offset only
//!   while a clock limit below the card's top is in place (description 7.1 step 3:
//!   without it, it is an overclock). "Faster" may raise clocks within the range (11.1).
//! - **Every step of a change is checked**, not just its end: the writes are put
//!   in an order where each value written leaves the card in an allowed state
//!   (the NVIDIA limit before a positive offset, the offset back to 0 before the
//!   limit goes; [`Guard::order`]).
//! - **Read back** after every write: anything the card doesn't hold as asked
//!   (within its own step) stops the search and puts stock back
//!   ([`Guard::read_back`]); so does a value another program changed meanwhile.
//! - **Sanity** of every reading before it is used ([`sane`], [`curve_rises`],
//!   [`times_rise`]): ranges out of order, a value outside its range, a zero or
//!   impossible temperature, clock or voltage, readings out of time order, or
//!   limits that changed since the start: stop, write nothing.
//! - **NVIDIA's clock limit span moves with the core offset** ([`span_shift`]):
//!   the driver reports P0's lowest clock and the card's maximum moved by the
//!   offset on the card on Linux (Candela's own test on an RTX 3090,
//!   2026-12-17), the lowest clock only on Windows (2026-12-24). Stock
//!   holds the span at the stock offset, the sanity check takes a move of either
//!   end by up to the offset and nothing else, "no limit" (which the backend states as
//!   [`crate::NO_LIMIT`]) reads as the stock value whatever the offset
//!   ([`state_of`]), and goes to the driver as [`crate::NO_LIMIT`], a reset of
//!   the locked clocks ([`Guard::driver_value`]), never as a number: any
//!   number is a limit at that clock.
//! - **Heat** ([`too_hot`], [`limits`]): the core, its hot spot and the memory,
//!   below the vendors' throttle points.
//! - **Memory** ([`memory_too_high`]): a memory step measurably slower than the
//!   one before (0.5 %, description 5.2) is too high, as is any data error.
//! - **Never more voltage than stock, as measured** ([`VoltCeiling`],
//!   [`VoltWatch`]): the voltage *setting* is held at stock or below above, but
//!   on AMD cards the firmware picks the voltage for a clock from its own curve,
//!   so a higher top clock ("Faster", 11.1) can run at more voltage than the
//!   card ever used at stock. So the highest core voltage read during the stock
//!   measurement (and the stock curve per 100 MHz band) is the ceiling of every
//!   reading while tuned values are on: above it by more than one driver voltage
//!   step or 6 mV ([`volt_tolerance`]) is too high; for "Efficient" and
//!   "Balanced", so is a reading above the stock voltage of its clock band. On
//!   NVIDIA the clock offset moves clocks, not the curve's voltages, and the clock
//!   limit only caps (description 7.1), so the voltage can't go above the curve's
//!   own top; NVML has no voltage read (4.1), so where NVAPI isn't read (Linux)
//!   it isn't measured at all. A search's own steps ([`VoltWatch::step_reading`])
//!   hold a reading against the highest stock reading of its own load pattern
//!   where the stock measurement ran that pattern, and stop at the second
//!   reading in a row above it: the stock measurement runs the spike and burst
//!   patterns too, so their short peaks are part of the ceiling without loosening
//!   it for the steady patterns.
//! - **NVIDIA's clock limit as measured** ([`over_clock_limit`], [`LimitWatch`]):
//!   a positive offset is an undervolt only while the limit holds the clock
//!   (description 7.1), and no reading of the limit says whether it does (the
//!   driver can't report it). So while a limit is set, a loaded reading of the
//!   core clock above it by more than one clock step, twice in a row, means
//!   the driver ignored, moved or dropped the limit: stock goes back.

use crate::model::{Control, GpuReading, Setting, Vendor, is_no_limit, same};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The only values the automatic tuning may ever write.
pub const TUNABLE: [Setting; 4] = [
    Setting::Voltage,
    Setting::CoreOffset,
    Setting::CoreClockMax,
    Setting::MemOffset,
];

/// The order in which values go back to stock: voltage up first (more voltage
/// for the clocks there are), then the clocks, the NVIDIA limit last (its offset
/// back to 0 before the limit goes, description 7.1 step 5).
pub const RESTORE_ORDER: [Setting; 4] = [
    Setting::Voltage,
    Setting::CoreOffset,
    Setting::MemOffset,
    Setting::CoreClockMax,
];

/// What the search aims for, chosen per card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Goal {
    /// The same performance at a lower voltage: an undervolt.
    Efficient,
    /// The most work per watt.
    Balanced,
    /// The highest stable core and memory clocks at stock voltage.
    Faster,
}

impl Goal {
    pub const ALL: [Goal; 3] = [Goal::Efficient, Goal::Balanced, Goal::Faster];

    pub fn id(self) -> &'static str {
        match self {
            Goal::Efficient => "efficient",
            Goal::Balanced => "balanced",
            Goal::Faster => "faster",
        }
    }

    pub fn parse(s: &str) -> Option<Goal> {
        Self::ALL.into_iter().find(|g| g.id() == s)
    }

    pub fn name(self) -> &'static str {
        match self {
            Goal::Efficient => "Efficient",
            Goal::Balanced => "Balanced",
            Goal::Faster => "Faster",
        }
    }

    /// Whether the goal may go above the card's stock clocks.
    pub fn raises_clocks(self) -> bool {
        self == Goal::Faster
    }
}

/// The tunable values of a card: what it has, or what a step asks for.
pub type State = BTreeMap<Setting, f64>;

/// One tunable value as the driver stated it when the tuning began.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Limit {
    /// The driver's default: the card's stock value.
    pub stock: f64,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    /// The driver can't report it (NVIDIA's clock limit): it can't be read back.
    pub unreported: bool,
}

impl Limit {
    /// Setting `s` of `gpu` as its driver states it, if it states a default.
    /// NVIDIA's clock limit is moved back to where it is at the stock core
    /// offset: the driver moves its span with the offset on the card
    /// ([`span_shift`]; on Windows all but the top,
    /// [`crate::model::CardBases::top_stays`]), so the stock top clock comes
    /// out the same whatever offset another program, or values applied before,
    /// left on the card. The lowest clock may not: the driver lowers it only
    /// so far, so a search reads the span again once stock is on the card
    /// ([`Stock::with_span_of`]).
    pub fn of(gpu: &GpuReading, s: Setting) -> Option<Limit> {
        let Some(Control::Supported { range, .. }) = gpu.control(s) else {
            return None;
        };
        let stock = range.default?;
        let low = if s == Setting::CoreClockMax { span_shift(gpu, None) } else { 0.0 };
        let top = if gpu.bases.top_stays { 0.0 } else { low };
        Some(Limit {
            stock: stock - top,
            min: range.min - low,
            max: range.max - top,
            step: range.step,
            unreported: range.unreported,
        })
    }

    /// How far a read-back may be from the value asked (within one of the
    /// card's steps, description 7.2 step 3).
    fn tolerance(&self) -> f64 {
        self.step.max(1.0)
    }
}

/// What the guard holds every value against: the card's stock values and the
/// driver's ranges, read before the first write.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stock {
    pub card: String,
    pub vendor: Vendor,
    pub limits: BTreeMap<Setting, Limit>,
}

impl Stock {
    /// The tunable values `gpu` offers with a stated default. The reading must
    /// be sane ([`sane`]). NVIDIA's clock limit is taken as it is at the stock
    /// core offset, whatever offset is on the card now ([`Limit::of`]).
    pub fn of(gpu: &GpuReading) -> Result<Stock, String> {
        sane(gpu, None)?;
        let mut limits = BTreeMap::new();
        for s in TUNABLE {
            if let Some(l) = Limit::of(gpu, s) {
                limits.insert(s, l);
            }
        }
        if limits.is_empty() {
            return Err(format!(
                "{} offers none of the values the tuning changes",
                gpu.name
            ));
        }
        Ok(Stock {
            card: gpu.id.clone(),
            vendor: gpu.vendor,
            limits,
        })
    }

    /// This stock with the clock limit's span as `gpu` states it, read once
    /// stock is on the card: at the stock offset nothing has to be worked out
    /// from how the driver moves the span. Refused while another offset is on.
    pub fn with_span_of(&self, gpu: &GpuReading) -> Result<Stock, String> {
        let offset = self.limits.get(&Setting::CoreOffset).map(|l| l.stock);
        if gpu.id != self.card || !same(span_shift(gpu, offset), 0.0) {
            return Err("the card isn't at its stock core clock offset".into());
        }
        let mut stock = self.clone();
        if let Some(l) = Stock::of(gpu)?.limits.remove(&Setting::CoreClockMax) {
            stock.limits.insert(Setting::CoreClockMax, l);
        }
        Ok(stock)
    }

    /// The stock values.
    pub fn state(&self) -> State {
        self.limits.iter().map(|(s, l)| (*s, l.stock)).collect()
    }

    /// The card's stock top clock where a clock limit states it (NVIDIA: the
    /// card's own maximum; AMD on Linux: the stock maximum).
    pub fn top_clock(&self) -> Option<f64> {
        self.limits
            .get(&Setting::CoreClockMax)
            .map(|l| l.stock.min(l.max))
    }

    /// `s` with every value it leaves out at stock.
    pub fn complete(&self, s: &State) -> State {
        let mut full = self.state();
        for (k, v) in s {
            full.insert(*k, *v);
        }
        full
    }
}

/// Why the guard said no: written as a sentence part for the page and the log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused(pub String);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// The guard of one search on one card.
#[derive(Clone, Debug, PartialEq)]
pub struct Guard {
    pub goal: Goal,
    pub stock: Stock,
}

fn mhz_or_mv(s: Setting) -> &'static str {
    if s == Setting::Voltage { "mV" } else { "MHz" }
}

impl Guard {
    pub fn new(goal: Goal, stock: Stock) -> Self {
        Self { goal, stock }
    }

    /// Whether the card may be in state `s` (values left out are at stock).
    pub fn check_state(&self, s: &State) -> Result<(), Refused> {
        for k in s.keys() {
            if !TUNABLE.contains(k) {
                return Err(Refused(format!(
                    "the tuning never changes the {}",
                    k.label()
                )));
            }
            if !self.stock.limits.contains_key(k) {
                return Err(Refused(format!(
                    "this card offers no {} to tune",
                    k.label()
                )));
            }
        }
        let full = self.stock.complete(s);
        for (k, v) in &full {
            self.check_value(*k, *v)?;
        }
        let stock = |k: Setting| self.stock.limits.get(&k).map(|l| l.stock);
        let get = |k: Setting| full.get(&k).copied();
        let raises = self.goal.raises_clocks();
        if let (Some(v), Some(st)) = (get(Setting::Voltage), stock(Setting::Voltage)) {
            if v > st + 1e-9 {
                return Err(Refused(format!(
                    "{v} mV is more voltage than stock ({st} mV)"
                )));
            }
            if raises && !same(v, st) {
                return Err(Refused(format!(
                    "\"Faster\" keeps the stock voltage ({st} mV), not {v} mV"
                )));
            }
        }
        if let (Some(v), Some(st)) = (get(Setting::MemOffset), stock(Setting::MemOffset))
            && !raises
            && !same(v, st)
        {
            return Err(Refused(format!(
                "\"{}\" leaves the memory clock at stock",
                self.goal.name()
            )));
        }
        if let (Some(v), Some(st)) = (get(Setting::CoreClockMax), stock(Setting::CoreClockMax))
            && !raises
            && v > st + 1e-9
        {
            return Err(Refused(format!(
                "a clock limit of {v} MHz is above the card's stock top clock ({st} MHz)"
            )));
        }
        if let (Some(v), Some(st)) = (get(Setting::CoreOffset), stock(Setting::CoreOffset))
            && !raises
            && v > st + 1e-9
        {
            match self.stock.vendor {
                // AMD's offset moves the maximum clock itself.
                Vendor::Amd => {
                    return Err(Refused(format!(
                        "a core clock offset of +{v} MHz raises AMD's maximum clock above stock"
                    )));
                }
                // NVIDIA's offset moves the curve: only under a limit below the
                // card's top (description 7.1).
                Vendor::Nvidia => {
                    let limit = self.stock.limits.get(&Setting::CoreClockMax);
                    let armed = match (limit, get(Setting::CoreClockMax)) {
                        (Some(l), Some(c)) => c < l.max - 1e-9 && c <= l.stock.min(l.max) + 1e-9,
                        _ => false,
                    };
                    if !armed {
                        return Err(Refused(format!(
                            "a core clock offset of +{v} MHz without a clock limit below the card's top clock is an overclock"
                        )));
                    }
                }
            }
        }
        Ok(())
    }

    /// One value against its range and steps.
    fn check_value(&self, k: Setting, v: f64) -> Result<(), Refused> {
        let Some(l) = self.stock.limits.get(&k) else {
            return Err(Refused(format!(
                "this card offers no {} to tune",
                k.label()
            )));
        };
        let unit = mhz_or_mv(k);
        if !v.is_finite() || (v - v.round()).abs() > 1e-9 {
            return Err(Refused(format!(
                "the {} must be a whole number of {unit}",
                k.label()
            )));
        }
        if v < l.min - 1e-9 || v > l.max + 1e-9 {
            return Err(Refused(format!(
                "{v} {unit} is outside the {} the driver allows ({} to {} {unit})",
                k.label(),
                l.min,
                l.max
            )));
        }
        if l.step > 1.0 {
            let n = (v - l.min) / l.step;
            if (n - n.round()).abs() > 1e-9 {
                return Err(Refused(format!(
                    "the {} goes in steps of {} {unit}",
                    k.label(),
                    l.step
                )));
            }
        }
        Ok(())
    }

    /// The writes that take the card from `from` to `to`, in an order where the
    /// card is in an allowed state after each one. `to` must be allowed; `from`
    /// may not be (another program's values): then every state after the first
    /// allowed one must be allowed too.
    pub fn order(&self, from: &State, to: &State) -> Result<Vec<(Setting, f64)>, Refused> {
        self.check_state(to)?;
        let from = self.stock.complete(from);
        let to = self.stock.complete(to);
        let mut diff: Vec<(Setting, f64)> = Vec::new();
        for (k, v) in &to {
            let unreported = self.stock.limits.get(k).is_some_and(|l| l.unreported);
            // A value the driver can't report is always written: the card may
            // have another program's.
            if unreported || from.get(k).is_none_or(|f| !same(*f, *v)) {
                diff.push((*k, *v));
            }
        }
        // The fixed order first, then the others.
        diff.sort_by_key(|(k, _)| RESTORE_ORDER.iter().position(|r| r == k));
        let mut best: Option<Vec<(Setting, f64)>> = None;
        permutations(&mut diff, 0, &mut |order| {
            if best.is_some() {
                return;
            }
            let mut s = from.clone();
            // From an allowed state every step must be allowed; from another
            // program's values the steps must be allowed once one is.
            let mut was_ok = self.check_state(&s).is_ok();
            for (k, v) in order {
                s.insert(*k, *v);
                let ok = self.check_state(&s).is_ok();
                if was_ok && !ok {
                    return;
                }
                was_ok |= ok;
            }
            best = Some(order.to_vec());
        });
        best.ok_or_else(|| {
            Refused("no order of these writes keeps the card within the rules".into())
        })
    }

    /// The writes that put stock back, in [`RESTORE_ORDER`]: only those that
    /// differ (and the values the driver can't report).
    pub fn restore(&self, from: &State) -> Vec<(Setting, f64)> {
        let stock = self.stock.state();
        RESTORE_ORDER
            .iter()
            .filter_map(|k| {
                let l = self.stock.limits.get(k)?;
                let st = stock[k];
                (l.unreported || from.get(k).is_none_or(|f| !same(*f, st))).then_some((*k, st))
            })
            .collect()
    }

    /// The card's tunable values as read (`unreported` ones as the driver
    /// remembers Candela set them; NVIDIA's "no limit" as the stock value).
    pub fn state_of(&self, gpu: &GpuReading) -> State {
        state_of(gpu, &self.stock)
    }

    /// Whether value `v` of `k` is no clock limit: NVIDIA's limit at the stock
    /// top clock (a limit at the card's top is none, description 7.1).
    pub fn no_limit(&self, k: Setting, v: f64) -> bool {
        self.stock.vendor == Vendor::Nvidia
            && k == Setting::CoreClockMax
            && self.stock.limits.get(&k).is_some_and(|l| v >= l.max - 1e-6)
    }

    /// What to hand the driver for value `v` of `k` on `gpu`. No clock limit
    /// goes as [`crate::NO_LIMIT`], which the backend writes as a reset of the
    /// locked clocks (the NVIDIA backend's contract, crate::nvml): never as a
    /// number, which is always a limit at that clock (the stock top under an
    /// offset is a limit below the card's top). Everything else as it is.
    pub fn driver_value(&self, gpu: &GpuReading, k: Setting, v: f64) -> f64 {
        if self.no_limit(k, v) && gpu.takes_no_limit(k) {
            crate::model::NO_LIMIT
        } else {
            v
        }
    }

    /// Whether the card holds `asked` (each value within its own step; a value
    /// the driver can't report isn't compared). Used after every write and
    /// before the next one (another program may have changed a value).
    pub fn read_back(&self, asked: &State, gpu: &GpuReading) -> Result<(), Refused> {
        if gpu.id != self.stock.card {
            return Err(Refused(format!("another card ({}) answered", gpu.name)));
        }
        let now = self.state_of(gpu);
        for (k, want) in asked {
            let Some(l) = self.stock.limits.get(k) else {
                continue;
            };
            if l.unreported {
                continue;
            }
            match now.get(k) {
                Some(have) if (have - want).abs() <= l.tolerance() => {}
                Some(have) => {
                    return Err(Refused(format!(
                        "the card reads {have} {} for the {} after {want} {} was written",
                        mhz_or_mv(*k),
                        k.label(),
                        mhz_or_mv(*k)
                    )));
                }
                None => {
                    return Err(Refused(format!(
                        "the card no longer reports its {}",
                        k.label()
                    )));
                }
            }
        }
        Ok(())
    }
}

/// Every order of `v[at..]`, each given to `f`.
fn permutations(v: &mut Vec<(Setting, f64)>, at: usize, f: &mut impl FnMut(&[(Setting, f64)])) {
    if at >= v.len() {
        f(v);
        return;
    }
    for i in at..v.len() {
        v.swap(at, i);
        permutations(v, at + 1, f);
        v.swap(at, i);
    }
}

/// The tunable values `gpu` has now, for the settings `stock` knows. NVIDIA's
/// clock limit at the top of its span is no limit, and reads as the stock
/// value whatever offset moved that top ([`span_shift`]): "no limit" with
/// +60 MHz on the card is the same state as at stock, not a limit of 2190 MHz.
pub fn state_of(gpu: &GpuReading, stock: &Stock) -> State {
    stock
        .limits
        .iter()
        .filter_map(|(k, l)| {
            let r = gpu.control(*k)?.range()?;
            Some((*k, if unlimited(gpu, *k, r) { l.stock } else { r.current }))
        })
        .collect()
}

/// How far the driver has moved `gpu`'s core clock limit span from where it
/// is at core offset `base` (`None`: the offset's default, 0): the core offset
/// on the card now less `base` on NVIDIA cards, 0 on others. NVIDIA's driver
/// moves the whole span (P0's lowest graphics clock and the card's maximum)
/// by the core offset on the card: Candela's own test on an RTX 3090 (driver
/// 595.112.07, 2026-12-17) read 240..2130 MHz at +0 and 255..2145 at +15
/// (docs/protocols/gpu-undervolt-interfaces.md 4.1). On Windows only the
/// lowest clock moves and the maximum leaves the offset out
/// ([`crate::model::CardBases::top_stays`]). The limit itself is a
/// clock in MHz the offset doesn't move. AMD's clock limit is a value of the
/// overdrive table, which no offset moves.
pub fn span_shift(gpu: &GpuReading, base: Option<f64>) -> f64 {
    if gpu.vendor != Vendor::Nvidia {
        return 0.0;
    }
    let Some(r) = gpu.control(Setting::CoreOffset).and_then(Control::range) else {
        return 0.0;
    };
    let base = base.or(r.default).unwrap_or(0.0);
    if r.current.is_finite() && base.is_finite() { r.current - base } else { 0.0 }
}

/// Whether `range`, setting `k` of `gpu`, is NVIDIA's clock limit with no
/// limit set ([`crate::NO_LIMIT`], as the backend states it).
fn unlimited(gpu: &GpuReading, k: Setting, range: &crate::model::Range) -> bool {
    gpu.takes_no_limit(k) && is_no_limit(range.current)
}

/// Whether a reading makes sense before anything is decided from it: every
/// tunable range in order with its value and default inside, live values
/// possible (no zero or impossible temperature, clock, voltage or power), and,
/// with `stock`, the same ranges as when the tuning began (a driver that
/// changed its limits meanwhile is not the card the search measured).
/// Each end of NVIDIA's clock limit span may lie anywhere from stock to stock
/// moved by the core offset on the card ([`span_shift`]): the top moves on
/// Linux and not on Windows, and a negative offset moves the lowest clock only
/// down to the driver's floor. Any other move (a maximum that changed at the
/// same offset, went the other way or further than the offset) is a stop.
pub fn sane(gpu: &GpuReading, stock: Option<&Stock>) -> Result<(), String> {
    let shift = stock.map_or(0.0, |st| {
        span_shift(gpu, st.limits.get(&Setting::CoreOffset).map(|l| l.stock))
    });
    for k in TUNABLE {
        let Some(Control::Supported { range, .. }) = gpu.control(k) else {
            continue;
        };
        // No clock limit is no number: checked as the top of its span.
        let mut range = range.clone();
        if unlimited(gpu, k, &range) {
            range.current = range.max;
        }
        let finite = [range.current, range.min, range.max, range.step]
            .iter()
            .all(|v| v.is_finite())
            && range.default.is_none_or(f64::is_finite);
        if !finite {
            return Err(format!("the {} reads as no number", k.label()));
        }
        if range.min > range.max {
            return Err(format!(
                "the {} range is upside down ({} to {})",
                k.label(),
                range.min,
                range.max
            ));
        }
        let inside = |v: f64| v >= range.min - 1e-6 && v <= range.max + 1e-6;
        if !inside(range.current) {
            return Err(format!(
                "the {} reads {}, outside its range ({} to {})",
                k.label(),
                range.current,
                range.min,
                range.max
            ));
        }
        if let Some(d) = range.default
            && !inside(d)
        {
            return Err(format!(
                "the {} default ({d}) is outside its range",
                k.label()
            ));
        }
        let moved = if k == Setting::CoreClockMax { shift } else { 0.0 };
        // At stock, or moved toward the offset by no more than it.
        let expected = |at: f64, now: f64| {
            now >= at + moved.min(0.0) - 1e-6 && now <= at + moved.max(0.0) + 1e-6
        };
        if let Some(st) = stock
            && let Some(l) = st.limits.get(&k)
            && (!expected(l.min, range.min)
                || !expected(l.max, range.max)
                || range.default.is_none_or(|d| !expected(l.stock, d)))
        {
            let mut why = format!(
                "the driver changed the range of the {} since the tuning began ({} to {}, default {}; it was {} to {}, default {}",
                k.label(),
                range.min,
                range.max,
                range.default.map_or_else(|| "none".to_string(), |d| d.to_string()),
                l.min,
                l.max,
                l.stock
            );
            if moved != 0.0 {
                why.push_str(&format!(", and the core clock offset of {moved:+} MHz explains only a move by that much"));
            }
            why.push(')');
            return Err(why);
        }
    }
    if let Some(st) = stock
        && st.limits.keys().any(|k| gpu.control(*k).and_then(Control::range).is_none())
    {
        return Err("the card no longer offers a value the tuning changes".into());
    }
    let live = &gpu.live;
    let check = |v: Option<f64>, lo: f64, hi: f64, what: &str| -> Result<(), String> {
        match v {
            Some(x) if !x.is_finite() || x <= lo || x > hi => {
                Err(format!("the {what} reads {x}, which can't be"))
            }
            _ => Ok(()),
        }
    };
    check(live.temp_c, 0.0, 150.0, "GPU temperature")?;
    check(live.hotspot_c, 0.0, 150.0, "hot spot temperature")?;
    check(live.vram_temp_c, 0.0, 150.0, "memory temperature")?;
    check(live.core_clock_mhz, 0.0, 5000.0, "core clock")?;
    check(live.core_voltage_mv, 0.0, 2000.0, "core voltage")?;
    match live.power_w {
        Some(p) if !p.is_finite() || !(0.0..=2000.0).contains(&p) => {
            Err(format!("the power reads {p} W, which can't be"))
        }
        _ => Ok(()),
    }
}

/// Readings must come in time order (a clock that ran backwards, or samples
/// mixed up, can't be measured from).
pub fn times_rise(at_ms: &[i64]) -> Result<(), String> {
    match at_ms.windows(2).find(|w| w[1] <= w[0]) {
        Some(_) => Err("the readings came out of time order".into()),
        None => Ok(()),
    }
}

/// How far a higher clock may read below the voltage of a lower one before the
/// curve is taken for nonsense (readings vary with temperature; a real V/F
/// curve only rises with the clock).
pub const CURVE_SLACK_MV: f64 = 50.0;

/// The card's curve as measured, clock and voltage per reading: the median
/// voltage of each 100 MHz band must rise with the clock (within
/// [`CURVE_SLACK_MV`]); voltages outside 300 to 1600 mV or clocks outside 100 to
/// 4500 MHz (description 7.2) are nonsense.
pub fn curve_rises(points: &[(f64, f64)]) -> Result<(), String> {
    let mut bands: BTreeMap<i64, Vec<f64>> = BTreeMap::new();
    for &(clock, mv) in points {
        if !(100.0..=4500.0).contains(&clock) || !(300.0..=1600.0).contains(&mv) {
            return Err(format!(
                "a reading of {clock} MHz at {mv} mV can't be a point of the card's curve"
            ));
        }
        bands.entry((clock / 100.0).floor() as i64).or_default().push(mv);
    }
    let mut highest: Option<(i64, f64)> = None;
    for (band, mut v) in bands {
        v.sort_by(f64::total_cmp);
        let median = v[v.len() / 2];
        if let Some((b, top)) = highest {
            if median < top - CURVE_SLACK_MV {
                return Err(format!(
                    "the card ran {} MHz at {median} mV but {} MHz at {top} mV: its curve doesn't rise",
                    band * 100,
                    b * 100
                ));
            }
            if median > top {
                highest = Some((band, median));
            }
        } else {
            highest = Some((band, median));
        }
    }
    Ok(())
}

/// The temperatures the tuning stops at, °C: below the stability test's own
/// (which are below the vendors' throttle points), because a hot card makes the
/// search judge a value by the wrong clock bins (description 7.2, A), and
/// GDDR6X memory runs hot (it throttles at about 110 °C).
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct HeatLimits {
    pub core_c: f64,
    pub hotspot_c: f64,
    pub memory_c: f64,
}

pub fn limits(vendor: Vendor) -> HeatLimits {
    match vendor {
        Vendor::Nvidia => HeatLimits {
            core_c: 84.0,
            hotspot_c: 95.0,
            memory_c: 96.0,
        },
        Vendor::Amd => HeatLimits {
            core_c: 88.0,
            hotspot_c: 100.0,
            memory_c: 96.0,
        },
    }
}

/// What is too hot, in words; `None` while everything is below its limit.
pub fn too_hot(
    temp_c: Option<f64>,
    hotspot_c: Option<f64>,
    memory_c: Option<f64>,
    l: &HeatLimits,
) -> Option<String> {
    let over = |v: Option<f64>, lim: f64, what: &str| {
        v.filter(|t| *t >= lim).map(|t| {
            format!(
                "{what} reached {} °C (the tuning stops at {lim} °C)",
                t.round()
            )
        })
    };
    over(temp_c, l.core_c, "the GPU")
        .or_else(|| over(hotspot_c, l.hotspot_c, "the hot spot"))
        .or_else(|| over(memory_c, l.memory_c, "the memory"))
}

/// A memory step this much slower than the one before is too high: the memory
/// repeats transfers its error detection caught before data goes wrong
/// (description 5.2, A).
pub const MEMORY_SLOWER: f64 = 0.005;

/// Whether a memory clock step was too high: any data error, or a bandwidth
/// measurably below the step before.
pub fn memory_too_high(before_gbs: f64, now_gbs: f64, errors: u64) -> bool {
    errors > 0 || !now_gbs.is_finite() || now_gbs < before_gbs * (1.0 - MEMORY_SLOWER)
}

/// A load below this share of the card (%) is idle: its clock says nothing
/// about a clock limit.
pub const LIMIT_LOADED_PCT: f64 = 20.0;

/// The clock limit check stops after this many loaded readings in a row above
/// the limit: one reading can be taken while the card changes clocks.
pub const LIMIT_READINGS: u32 = 2;

/// Whether a core clock reading is above a clock limit by more than
/// `tolerance_mhz` (one clock step of the search: readings fall on the card's
/// own 15 MHz bins, which need not be the limit's).
pub fn over_clock_limit(limit_mhz: f64, clock_mhz: f64, tolerance_mhz: f64) -> bool {
    clock_mhz.is_finite() && limit_mhz.is_finite() && clock_mhz > limit_mhz + tolerance_mhz.max(0.0)
}

/// Holds the core clock readings against a clock limit that is set on the
/// card: [`LIMIT_READINGS`] loaded readings in a row above it
/// ([`over_clock_limit`]) say the limit isn't in effect. Readings while the
/// card idles, or without a clock, are left out and don't break the row.
#[derive(Clone, Debug, PartialEq)]
pub struct LimitWatch {
    pub limit_mhz: f64,
    pub tolerance_mhz: f64,
    streak: u32,
}

impl LimitWatch {
    pub fn new(limit_mhz: f64, tolerance_mhz: f64) -> Self {
        Self { limit_mhz, tolerance_mhz, streak: 0 }
    }

    /// One reading (`load_pct`: the card's load, where it is read); what is
    /// wrong in words, if the limit isn't in effect: "the card ran above its
    /// clock limit: 2,010 MHz with a limit of 1,950".
    pub fn reading(&mut self, clock_mhz: Option<f64>, load_pct: Option<f64>) -> Option<String> {
        let clock = clock_mhz.filter(|c| c.is_finite() && *c > 0.0)?;
        if load_pct.is_some_and(|l| l < LIMIT_LOADED_PCT) {
            return None;
        }
        if !over_clock_limit(self.limit_mhz, clock, self.tolerance_mhz) {
            self.streak = 0;
            return None;
        }
        self.streak += 1;
        (self.streak >= LIMIT_READINGS).then(|| {
            format!(
                "the card ran above its clock limit: {} MHz with a limit of {}",
                grouped(clock),
                grouped(self.limit_mhz)
            )
        })
    }
}

/// The smallest tolerance of the measured voltage ceiling, mV: a reading this
/// far above what the card used at stock still counts as stock (readings
/// vary by a few mV with temperature and load).
pub const VOLT_TOLERANCE_MV: f64 = 6.0;

/// The clock-band rule of "Efficient" and "Balanced" stops after this many
/// readings in a row above their band: a clock and a voltage read a moment
/// apart while the card changes clocks can make one reading look too high.
pub const BAND_READINGS: u32 = 2;

/// A search's step stops after this many readings in a row above the ceiling
/// of its load pattern ([`VoltWatch::step_reading`]).
pub const CEILING_READINGS: u32 = 2;

/// The tolerance of the measured ceiling for a card: one of the driver's
/// voltage steps or [`VOLT_TOLERANCE_MV`], whichever is larger.
pub fn volt_tolerance(stock: &Stock) -> f64 {
    stock
        .limits
        .get(&Setting::Voltage)
        .map_or(VOLT_TOLERANCE_MV, |l| l.step.max(VOLT_TOLERANCE_MV))
}

/// A whole number with thousands grouped: `1,093`.
pub fn grouped(v: f64) -> String {
    let n = v.round() as i64;
    let digits = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 { format!("-{out}") } else { out }
}

/// The stock voltages of one 100 MHz clock band.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct BandVolts {
    pub median_mv: f64,
    pub max_mv: f64,
    pub readings: u32,
}

/// What the card used at stock, as measured during a search's stock
/// measurement: the highest core voltage read (the ceiling), the highest per
/// load pattern, and the stock curve per 100 MHz band. Kept with the search's
/// result; every reading while tuned values are on the card is held against it
/// ([`VoltWatch`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VoltCeiling {
    /// The highest core voltage read at stock, mV.
    pub max_mv: f64,
    /// The clock of that reading.
    #[serde(default)]
    pub max_at_mhz: Option<f64>,
    /// The highest voltage read at stock in each load pattern (the stability
    /// test's step ids).
    #[serde(default)]
    pub patterns: BTreeMap<String, f64>,
    /// The stock curve: by each band's lowest clock (MHz), the median and the
    /// highest voltage read there.
    #[serde(default)]
    pub bands: BTreeMap<u32, BandVolts>,
    /// How far above a stock voltage a reading may be, mV ([`volt_tolerance`]).
    pub tolerance_mv: f64,
    /// The readings it was measured from.
    pub readings: u32,
}

/// A reading above what the card used at stock.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VoltOver {
    pub mv: f64,
    #[serde(default)]
    pub clock_mhz: Option<f64>,
    /// The stock voltage it was held against, mV.
    pub stock_mv: f64,
    /// The band's lowest clock, for the band rule; `None`: the ceiling.
    #[serde(default)]
    pub band_mhz: Option<u32>,
    /// In words: "1,093 mV at 2,310 MHz; at stock this card used at most 1,081 mV".
    pub text: String,
}

/// The stock readings of a search's stock measurement, gathered for its
/// [`VoltCeiling`].
#[derive(Clone, Debug, Default)]
pub struct StockVolts {
    points: Vec<(String, Option<f64>, f64)>,
}

fn band_of(clock: f64) -> Option<u32> {
    (100.0..=4500.0).contains(&clock).then(|| ((clock / 100.0).floor() * 100.0) as u32)
}

fn reading_text(mv: f64, clock: Option<f64>) -> String {
    match clock {
        Some(c) => format!("{} mV at {} MHz", grouped(mv), grouped(c)),
        None => format!("{} mV", grouped(mv)),
    }
}

impl StockVolts {
    /// One reading at stock in load pattern `pattern`; readings without a
    /// voltage, or with one that can't be (0, above 2000 mV), are left out.
    pub fn add(&mut self, pattern: &str, clock_mhz: Option<f64>, mv: Option<f64>) {
        let Some(mv) = mv.filter(|v| v.is_finite() && *v > 0.0 && *v <= 2000.0) else {
            return;
        };
        let clock = clock_mhz.filter(|c| c.is_finite() && *c > 0.0);
        self.points.push((pattern.to_string(), clock, mv));
    }

    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    /// The median voltage of the readings within `within` MHz of `clock`;
    /// `None` with fewer than two.
    pub fn at_clock(&self, clock: f64, within: f64) -> Option<f64> {
        let mut v: Vec<f64> = self.points.iter().filter(|p| p.1.is_some_and(|c| (c - clock).abs() <= within)).map(|p| p.2).collect();
        v.sort_by(f64::total_cmp);
        (v.len() >= 2).then(|| v[v.len() / 2])
    }

    /// The ceiling these readings give; `None` without a voltage reading (the
    /// card doesn't report its voltage).
    pub fn ceiling(&self, tolerance_mv: f64) -> Option<VoltCeiling> {
        let (_, at, max) = self.points.iter().max_by(|a, b| a.2.total_cmp(&b.2))?.clone();
        let mut patterns: BTreeMap<String, f64> = BTreeMap::new();
        let mut raw: BTreeMap<u32, Vec<f64>> = BTreeMap::new();
        for (p, clock, mv) in &self.points {
            let e = patterns.entry(p.clone()).or_insert(*mv);
            *e = e.max(*mv);
            if let Some(b) = clock.and_then(band_of) {
                raw.entry(b).or_default().push(*mv);
            }
        }
        let bands = raw
            .into_iter()
            .map(|(b, mut v)| {
                v.sort_by(f64::total_cmp);
                let band = BandVolts {
                    median_mv: v[v.len() / 2],
                    max_mv: v[v.len() - 1],
                    readings: v.len() as u32,
                };
                (b, band)
            })
            .collect();
        Some(VoltCeiling {
            max_mv: max,
            max_at_mhz: at,
            patterns,
            bands,
            tolerance_mv: tolerance_mv.max(VOLT_TOLERANCE_MV),
            readings: self.points.len() as u32,
        })
    }
}

impl VoltCeiling {
    /// "at stock this card used at most 1,081 mV".
    pub fn stock_text(&self) -> String {
        format!("at stock this card used at most {} mV", grouped(self.max_mv))
    }

    /// A reading above the ceiling plus the tolerance: more voltage than the
    /// card ever used at stock.
    pub fn above_ceiling(&self, clock_mhz: Option<f64>, mv: f64) -> Option<VoltOver> {
        (mv > self.max_mv + self.tolerance_mv).then(|| VoltOver {
            mv,
            clock_mhz,
            stock_mv: self.max_mv,
            band_mhz: None,
            text: format!("{}; {}", reading_text(mv, clock_mhz), self.stock_text()),
        })
    }

    /// The same for a reading taken in load pattern `pattern` (the stability
    /// test's step id): held against the highest stock reading of that
    /// pattern where the stock measurement ran it (a steady load never
    /// reached the peaks of a burst at stock, and may not now), else against
    /// the ceiling. A reading on the stock curve is never too high: a card
    /// held by its power limit runs a steady load faster at less voltage per
    /// clock, further up the curve than the pattern went at stock, and that
    /// is the voltage stock used at that clock.
    pub fn above_pattern(&self, pattern: &str, clock_mhz: Option<f64>, mv: f64) -> Option<VoltOver> {
        let Some(stock) = self.patterns.get(pattern).copied() else {
            return self.above_ceiling(clock_mhz, mv);
        };
        // Above every clock stock ran at, the ceiling alone holds.
        let on_curve = clock_mhz.is_some_and(|c| {
            let at_clock = self.band_limit(c).map_or(self.max_mv, |(_, _, v)| v);
            mv <= at_clock + self.tolerance_mv
        });
        (mv > stock + self.tolerance_mv && !on_curve).then(|| VoltOver {
            mv,
            clock_mhz,
            stock_mv: stock,
            band_mhz: None,
            text: if stock >= self.max_mv - 1e-9 {
                format!("{}; {}", reading_text(mv, clock_mhz), self.stock_text())
            } else {
                format!(
                    "{}; at stock this card used at most {} mV under this kind of load",
                    reading_text(mv, clock_mhz),
                    grouped(stock)
                )
            },
        })
    }

    /// The stock voltage a reading at `clock` is held against by the band
    /// rule, with the clocks it was read at (MHz, from and to): the highest
    /// voltage read at stock in the reading's 100 MHz band and the band above
    /// (readings spread with the clock and the load inside a band, so a result
    /// on the stock curve under a lower clock limit reads up to its band's top
    /// edge); for bands the stock measurement didn't visit, that of the lowest
    /// band above (the curve rises with the clock). `None` above every band
    /// measured: the ceiling alone holds there.
    pub fn band_limit(&self, clock: f64) -> Option<(u32, u32, f64)> {
        let b = band_of(clock)?;
        let near: Vec<(u32, f64)> = self.bands.range(b..=b + 100).map(|(k, v)| (*k, v.max_mv)).collect();
        if near.is_empty() {
            return self.bands.range(b..).next().map(|(k, v)| (*k, *k + 99, v.max_mv));
        }
        let from = near.iter().map(|x| x.0).min().unwrap_or(b);
        let to = near.iter().map(|x| x.0).max().unwrap_or(b) + 99;
        let mv = near.iter().map(|x| x.1).fold(f64::MIN, f64::max);
        Some((from, to, mv))
    }

    /// A reading above the stock voltage of its clock band plus the tolerance.
    pub fn above_band(&self, clock_mhz: Option<f64>, mv: f64) -> Option<VoltOver> {
        let clock = clock_mhz?;
        let (from, to, stock) = self.band_limit(clock)?;
        if mv <= stock + self.tolerance_mv {
            return None;
        }
        let near = band_of(clock).is_some_and(|b| from <= b + 100);
        let text = format!(
            "{}; at stock this card used at most {} mV at {} to {} MHz{}",
            reading_text(mv, clock_mhz),
            grouped(stock),
            grouped(f64::from(from)),
            grouped(f64::from(to)),
            if near { "" } else { ", higher clocks" }
        );
        Some(VoltOver { mv, clock_mhz, stock_mv: stock, band_mhz: Some(from), text })
    }
}

/// Holds every reading of a tuned run against the card's [`VoltCeiling`]:
/// above the ceiling (more than the card ever used at stock) at once; for
/// "Efficient" and "Balanced", which never raise a clock, also above the stock
/// voltage of the reading's clock band, [`BAND_READINGS`] readings in a row.
#[derive(Clone, Debug, PartialEq)]
pub struct VoltWatch {
    pub ceiling: VoltCeiling,
    pub goal: Goal,
    streak: u32,
    /// Readings in a row above the ceiling ([`VoltWatch::step_reading`]).
    over: u32,
}

impl VoltWatch {
    pub fn new(ceiling: VoltCeiling, goal: Goal) -> Self {
        Self { ceiling, goal, streak: 0, over: 0 }
    }

    /// One reading of a search's step in load pattern `pattern`: above the
    /// stock ceiling of that pattern ([`VoltCeiling::above_pattern`])
    /// [`CEILING_READINGS`] readings in a row is too high (one reading can
    /// catch a peak the stock measurement's few seconds of the pattern
    /// missed); the band rule as in [`VoltWatch::reading`].
    pub fn step_reading(&mut self, pattern: &str, clock_mhz: Option<f64>, mv: Option<f64>) -> Option<VoltOver> {
        let mv = mv.filter(|v| v.is_finite() && *v > 0.0)?;
        let clock = clock_mhz.filter(|c| c.is_finite() && *c > 0.0);
        match self.ceiling.above_pattern(pattern, clock, mv) {
            Some(over) => {
                self.over += 1;
                if self.over >= CEILING_READINGS {
                    return Some(over);
                }
            }
            None => self.over = 0,
        }
        self.band(clock, mv)
    }

    /// The band rule of "Efficient" and "Balanced".
    fn band(&mut self, clock: Option<f64>, mv: f64) -> Option<VoltOver> {
        if self.goal.raises_clocks() {
            return None;
        }
        match self.ceiling.above_band(clock, mv) {
            Some(over) => {
                self.streak += 1;
                (self.streak >= BAND_READINGS).then_some(over)
            }
            None => {
                self.streak = 0;
                None
            }
        }
    }

    /// One reading; what is too high, if anything. A reading without a
    /// voltage says nothing.
    pub fn reading(&mut self, clock_mhz: Option<f64>, mv: Option<f64>) -> Option<VoltOver> {
        let mv = mv.filter(|v| v.is_finite() && *v > 0.0)?;
        let clock = clock_mhz.filter(|c| c.is_finite() && *c > 0.0);
        if let Some(over) = self.ceiling.above_ceiling(clock, mv) {
            return Some(over);
        }
        self.band(clock, mv)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::FakeGpu;
    use crate::model::Range;

    fn nvidia() -> GpuReading {
        // An RTX 5090 as the fake has it: core offset ±1000, memory -2000..3000,
        // clock limit 600..3090 (3090: none).
        FakeGpu::nvidia("nvml:GPU-1", "NVIDIA GeForce RTX 5090").reading()
    }

    fn amd() -> GpuReading {
        // Voltage 700..1150 mV (1150 stock) in steps of 5, clock offset ±500 in steps of 2.
        FakeGpu::amd("adlx:1", "AMD Radeon RX 7900 XTX").reading()
    }

    fn guard(goal: Goal, gpu: &GpuReading) -> Guard {
        Guard::new(goal, Stock::of(gpu).unwrap())
    }

    fn st(v: &[(Setting, f64)]) -> State {
        v.iter().copied().collect()
    }

    #[test]
    fn stock_has_the_tunable_values_only() {
        let s = Stock::of(&nvidia()).unwrap();
        assert_eq!(
            s.limits.keys().copied().collect::<Vec<_>>(),
            [Setting::CoreOffset, Setting::CoreClockMax, Setting::MemOffset]
        );
        assert_eq!(s.top_clock(), Some(3090.0));
        assert!(s.limits[&Setting::CoreClockMax].unreported);
        let a = Stock::of(&amd()).unwrap();
        // The fake AMD card has no memory offset; power, fans and the minimum clock are never taken.
        assert_eq!(
            a.limits.keys().copied().collect::<Vec<_>>(),
            [Setting::Voltage, Setting::CoreOffset]
        );
        assert_eq!(a.limits[&Setting::Voltage].stock, 1150.0);
    }

    #[test]
    fn only_the_four_values_are_ever_written() {
        let g = guard(Goal::Faster, &nvidia());
        for s in [
            Setting::PowerLimit,
            Setting::TdcLimit,
            Setting::TempTarget,
            Setting::CoreClockMin,
            Setting::ZeroRpm,
            Setting::FanMin,
            Setting::FanTarget,
            Setting::AcousticLimit,
        ] {
            let r = g.check_state(&st(&[(s, 1.0)]));
            assert!(
                matches!(&r, Err(Refused(m)) if m.starts_with("the tuning never changes")),
                "{s:?}: {r:?}"
            );
        }
        // A tunable value the card doesn't offer.
        let r = g.check_state(&st(&[(Setting::Voltage, 900.0)]));
        assert!(matches!(&r, Err(Refused(m)) if m.contains("offers no core voltage")), "{r:?}");
    }

    #[test]
    fn never_more_voltage_than_stock() {
        for goal in Goal::ALL {
            let g = guard(goal, &amd());
            let r = g.check_state(&st(&[(Setting::Voltage, 1155.0)]));
            // Above the driver's own maximum too, which says so first.
            assert!(r.is_err(), "{goal:?}");
        }
        // A card whose range allows more than stock: still refused.
        let mut a = amd();
        if let Some((_, Control::Supported { range, .. })) =
            a.extra.iter_mut().find(|(s, _)| *s == Setting::Voltage)
        {
            range.max = 1200.0;
        }
        let g = guard(Goal::Efficient, &a);
        let r = g.check_state(&st(&[(Setting::Voltage, 1160.0)]));
        assert_eq!(r, Err(Refused("1160 mV is more voltage than stock (1150 mV)".into())));
        assert!(g.check_state(&st(&[(Setting::Voltage, 1100.0)])).is_ok());
        // Faster keeps the voltage exactly at stock.
        let f = guard(Goal::Faster, &a);
        assert!(f.check_state(&st(&[(Setting::Voltage, 1100.0)])).is_err());
        assert!(f.check_state(&st(&[(Setting::Voltage, 1150.0)])).is_ok());
    }

    #[test]
    fn values_stay_in_the_drivers_range_and_steps() {
        let g = guard(Goal::Faster, &nvidia());
        assert!(g.check_state(&st(&[(Setting::CoreOffset, 1000.0)])).is_ok());
        let r = g.check_state(&st(&[(Setting::CoreOffset, 1001.0)]));
        assert!(matches!(&r, Err(Refused(m)) if m.contains("outside the core clock offset the driver allows")), "{r:?}");
        assert!(g.check_state(&st(&[(Setting::MemOffset, -2001.0)])).is_err());
        let r = g.check_state(&st(&[(Setting::CoreOffset, 12.5)]));
        assert!(matches!(&r, Err(Refused(m)) if m.contains("whole number")), "{r:?}");
        assert!(g.check_state(&st(&[(Setting::CoreOffset, f64::NAN)])).is_err());
        assert!(g.check_state(&st(&[(Setting::CoreOffset, f64::INFINITY)])).is_err());
        // AMD's voltage in steps of 5 mV.
        let a = guard(Goal::Efficient, &amd());
        let r = a.check_state(&st(&[(Setting::Voltage, 1102.0)]));
        assert!(matches!(&r, Err(Refused(m)) if m.contains("steps of 5")), "{r:?}");
    }

    #[test]
    fn efficient_and_balanced_never_go_above_the_stock_top_clock() {
        for goal in [Goal::Efficient, Goal::Balanced] {
            let g = guard(goal, &nvidia());
            // A positive offset alone is an overclock.
            let r = g.check_state(&st(&[(Setting::CoreOffset, 150.0)]));
            assert!(matches!(&r, Err(Refused(m)) if m.contains("without a clock limit")), "{r:?}");
            // Under a limit below the top it is an undervolt.
            assert!(g.check_state(&st(&[(Setting::CoreOffset, 150.0), (Setting::CoreClockMax, 2600.0)])).is_ok());
            // A limit at the top is no limit.
            assert!(g.check_state(&st(&[(Setting::CoreOffset, 150.0), (Setting::CoreClockMax, 3090.0)])).is_err());
            // The memory stays at stock.
            let r = g.check_state(&st(&[(Setting::MemOffset, 100.0)]));
            assert!(matches!(&r, Err(Refused(m)) if m.contains("leaves the memory clock at stock")), "{r:?}");
            assert!(g.check_state(&st(&[(Setting::MemOffset, -100.0)])).is_err());
            // AMD: the offset is the maximum clock itself.
            let a = guard(goal, &amd());
            let r = a.check_state(&st(&[(Setting::CoreOffset, 20.0)]));
            assert!(matches!(&r, Err(Refused(m)) if m.contains("raises AMD's maximum clock")), "{r:?}");
            assert!(a.check_state(&st(&[(Setting::CoreOffset, -50.0), (Setting::Voltage, 1100.0)])).is_ok());
        }
        // A clock limit above stock (AMD on Linux states its stock maximum below
        // the driver's highest): only Faster.
        let mut gpu = nvidia();
        if let Some((_, Control::Supported { range, .. })) =
            gpu.extra.iter_mut().find(|(s, _)| *s == Setting::CoreClockMax)
        {
            range.default = Some(2500.0);
            range.current = 2500.0;
        }
        let e = guard(Goal::Efficient, &gpu);
        let r = e.check_state(&st(&[(Setting::CoreClockMax, 2600.0)]));
        assert!(matches!(&r, Err(Refused(m)) if m.contains("above the card's stock top clock")), "{r:?}");
        assert!(guard(Goal::Faster, &gpu).check_state(&st(&[(Setting::CoreClockMax, 2600.0)])).is_ok());
        // Faster may raise clocks within the range, and the memory.
        let f = guard(Goal::Faster, &nvidia());
        assert!(f.check_state(&st(&[(Setting::CoreOffset, 150.0), (Setting::MemOffset, 1000.0)])).is_ok());
    }

    #[test]
    fn writes_are_ordered_so_every_step_is_allowed() {
        let g = guard(Goal::Efficient, &nvidia());
        let stock = g.stock.state();
        let tuned = st(&[(Setting::CoreOffset, 150.0), (Setting::CoreClockMax, 2600.0)]);
        // The limit first, then the offset (description 7.1 steps 2-3).
        assert_eq!(
            g.order(&stock, &tuned).unwrap(),
            [(Setting::CoreClockMax, 2600.0), (Setting::CoreOffset, 150.0)]
        );
        // Back: the offset first, the limit last (7.1 step 5).
        assert_eq!(
            g.order(&g.stock.complete(&tuned), &stock).unwrap(),
            [(Setting::CoreOffset, 0.0), (Setting::CoreClockMax, 3090.0)]
        );
        assert_eq!(
            g.restore(&g.stock.complete(&tuned)),
            [(Setting::CoreOffset, 0.0), (Setting::CoreClockMax, 3090.0)]
        );
        // The limit, which NVML can't read back, is always written.
        assert_eq!(
            g.order(&g.stock.complete(&tuned), &tuned).unwrap(),
            [(Setting::CoreClockMax, 2600.0)]
        );
        // A refused target is refused whatever the order.
        assert!(g.order(&stock, &st(&[(Setting::CoreOffset, 150.0)])).is_err());
        // AMD: the voltage back up before the clock goes back.
        let a = guard(Goal::Balanced, &amd());
        let tuned = st(&[(Setting::Voltage, 1050.0), (Setting::CoreOffset, -100.0)]);
        assert_eq!(
            a.order(&a.stock.complete(&tuned), &a.stock.state()).unwrap(),
            [(Setting::Voltage, 1150.0), (Setting::CoreOffset, 0.0)]
        );
        assert_eq!(a.restore(&a.stock.state()), []);
    }

    #[test]
    fn another_programs_values_are_left_by_a_safe_order() {
        // Afterburner left +100 MHz without a limit: the offset goes first.
        let g = guard(Goal::Efficient, &nvidia());
        let from = st(&[(Setting::CoreOffset, 100.0), (Setting::CoreClockMax, 3090.0), (Setting::MemOffset, 0.0)]);
        let to = st(&[(Setting::CoreOffset, 30.0), (Setting::CoreClockMax, 2600.0)]);
        let order = g.order(&from, &to).unwrap();
        assert_eq!(order.len(), 2);
        let mut s = g.stock.complete(&from);
        let mut ok = false;
        for (k, v) in order {
            s.insert(k, v);
            ok |= g.check_state(&s).is_ok();
            if ok {
                assert!(g.check_state(&s).is_ok());
            }
        }
    }

    fn with_core(gpu: &mut GpuReading, current: f64) {
        if let Control::Supported { range, .. } = &mut gpu.core_offset {
            range.current = current;
        }
    }

    #[test]
    fn a_read_back_mismatch_is_refused() {
        let g = guard(Goal::Faster, &nvidia());
        let asked = st(&[(Setting::CoreOffset, 150.0)]);
        let mut gpu = nvidia();
        with_core(&mut gpu, 150.0);
        assert!(g.read_back(&asked, &gpu).is_ok());
        // Within one step of the card's.
        with_core(&mut gpu, 151.0);
        assert!(g.read_back(&asked, &gpu).is_ok());
        // The driver ignored it, or another program set its own.
        with_core(&mut gpu, 0.0);
        assert_eq!(
            g.read_back(&asked, &gpu),
            Err(Refused("the card reads 0 MHz for the core clock offset after 150 MHz was written".into()))
        );
        with_core(&mut gpu, 165.0);
        assert!(g.read_back(&asked, &gpu).is_err());
        // The limit can't be read back: not compared.
        assert!(g.read_back(&st(&[(Setting::CoreClockMax, 2600.0)]), &nvidia()).is_ok());
        // A value the card stopped reporting.
        let mut gone = nvidia();
        gone.core_offset = Control::unsupported(crate::model::Unit::Mhz, "lost");
        assert!(g.read_back(&asked, &gone).is_err());
        // Another card.
        let other = FakeGpu::nvidia("nvml:GPU-2", "Other").reading();
        assert!(g.read_back(&asked, &other).is_err());
    }

    fn range_mut(gpu: &mut GpuReading) -> &mut Range {
        match &mut gpu.core_offset {
            Control::Supported { range, .. } => range,
            _ => unreachable!(),
        }
    }

    #[test]
    fn nonsense_readings_stop_everything() {
        assert!(sane(&nvidia(), None).is_ok());
        let stock = Stock::of(&nvidia()).unwrap();
        assert!(sane(&nvidia(), Some(&stock)).is_ok());
        type Change = Box<dyn Fn(&mut GpuReading)>;
        let cases: Vec<(&str, Change)> = vec![
            ("upside down", Box::new(|g| { range_mut(g).min = 2000.0; })),
            ("outside its range", Box::new(|g| { range_mut(g).current = 5000.0; })),
            ("no number", Box::new(|g| { range_mut(g).max = f64::NAN; })),
            ("default", Box::new(|g| { range_mut(g).default = Some(-5000.0); })),
            ("GPU temperature reads 0", Box::new(|g| { g.live.temp_c = Some(0.0); })),
            ("GPU temperature reads 300", Box::new(|g| { g.live.temp_c = Some(300.0); })),
            ("memory temperature", Box::new(|g| { g.live.vram_temp_c = Some(-3.0); })),
            ("core clock reads 0", Box::new(|g| { g.live.core_clock_mhz = Some(0.0); })),
            ("core clock reads 27970", Box::new(|g| { g.live.core_clock_mhz = Some(27970.0); })),
            ("core voltage", Box::new(|g| { g.live.core_voltage_mv = Some(0.0); })),
            ("power", Box::new(|g| { g.live.power_w = Some(-1.0); })),
            ("power", Box::new(|g| { g.live.power_w = Some(f64::NAN); })),
        ];
        for (want, change) in cases {
            let mut g = nvidia();
            change(&mut g);
            let r = sane(&g, None);
            assert!(matches!(&r, Err(m) if m.contains(want)), "{want}: {r:?}");
        }
        // Limits that changed since the start.
        let mut g = nvidia();
        range_mut(&mut g).max = 500.0;
        range_mut(&mut g).current = 0.0;
        assert!(sane(&g, None).is_ok());
        let r = sane(&g, Some(&stock));
        assert!(matches!(&r, Err(m) if m.contains("changed the range of the core clock offset")), "{r:?}");
        // A value the card stopped offering.
        let mut g = nvidia();
        g.mem_offset = Control::unsupported(crate::model::Unit::Mhz, "gone");
        assert!(sane(&g, Some(&stock)).is_err());
        // Readings out of time order.
        assert!(times_rise(&[1, 2, 3]).is_ok());
        assert!(times_rise(&[1, 3, 3]).is_err());
        assert!(times_rise(&[5, 4]).is_err());
    }

    /// The RTX 3090 of Candela's hardware test (2026-12-17, driver
    /// 595.112.07): a clock limit of 240..2130 MHz at +0, which the driver
    /// moves with the core offset; `offset` on the card and `limit` set
    /// (`None`: no limit).
    fn rtx3090(offset: f64, limit: Option<f64>) -> GpuReading {
        let mut g = FakeGpu::nvidia_3090("nvml:GPU-1", "NVIDIA GeForce RTX 3090");
        g.core.current = offset;
        g.value_mut(Setting::CoreClockMax).unwrap().current = limit.unwrap_or(FakeGpu::NO_LIMIT);
        g.reading()
    }

    fn limit_range(g: &GpuReading) -> (f64, f64, Option<f64>, f64) {
        let r = g.control(Setting::CoreClockMax).and_then(Control::range).unwrap();
        (r.min, r.max, r.default, r.current)
    }

    #[test]
    fn nvidias_clock_limit_span_moves_with_the_core_offset() {
        // As the card read through `GET /api/gpu`: +15 moves the whole span.
        let none = crate::NO_LIMIT;
        assert_eq!(limit_range(&rtx3090(0.0, None)), (240.0, 2130.0, Some(2130.0), none));
        assert_eq!(limit_range(&rtx3090(15.0, None)), (255.0, 2145.0, Some(2145.0), none));
        assert_eq!(limit_range(&rtx3090(15.0, Some(2000.0))), (255.0, 2145.0, Some(2145.0), 2000.0));
        // Stock is the span at the stock offset, whatever offset is on the card.
        let stock = Stock::of(&rtx3090(0.0, None)).unwrap();
        let l = &stock.limits[&Setting::CoreClockMax];
        assert_eq!((l.min, l.max, l.stock), (240.0, 2130.0, 2130.0));
        assert_eq!(Stock::of(&rtx3090(15.0, None)).unwrap().limits, stock.limits);
        assert_eq!(Stock::of(&rtx3090(-200.0, Some(1500.0))).unwrap().limits, stock.limits);
        assert_eq!(stock.top_clock(), Some(2130.0));
        // The first step of the real search: 1980 MHz and +30 make sense...
        assert_eq!(sane(&rtx3090(30.0, Some(1980.0)), Some(&stock)), Ok(()));
        assert_eq!(sane(&rtx3090(15.0, None), Some(&stock)), Ok(()));
        assert_eq!(sane(&rtx3090(-100.0, Some(1500.0)), Some(&stock)), Ok(()));
        // ...and read as what was written.
        let g = guard(Goal::Efficient, &rtx3090(0.0, None));
        let tuned = st(&[(Setting::CoreClockMax, 1980.0), (Setting::CoreOffset, 30.0)]);
        let on = rtx3090(30.0, Some(1980.0));
        assert_eq!(g.state_of(&on), g.stock.complete(&tuned));
        assert_eq!(g.read_back(&tuned, &on), Ok(()));
        // A span the driver moved any other way is not the card measured.
        let moved = |offset: f64, by: f64| {
            let mut r = rtx3090(offset, None);
            if let Some((_, Control::Supported { range, .. })) =
                r.extra.iter_mut().find(|(s, _)| *s == Setting::CoreClockMax)
            {
                range.max += by;
                range.current += by;
                range.default = range.default.map(|d| d + by);
            }
            r
        };
        // The maximum moved without an offset change.
        let r = sane(&moved(0.0, 15.0), Some(&stock));
        assert!(matches!(&r, Err(m) if m.contains("changed the range of the core clock limit")), "{r:?}");
        // More than the offset, or against it.
        assert!(sane(&moved(30.0, 15.0), Some(&stock)).is_err());
        assert!(sane(&moved(30.0, -45.0), Some(&stock)).is_err());
        assert!(sane(&moved(-30.0, 45.0), Some(&stock)).is_err());
        // The lowest clock alone, further than the offset.
        let mut low = rtx3090(30.0, None);
        if let Some((_, Control::Supported { range, .. })) =
            low.extra.iter_mut().find(|(s, _)| *s == Setting::CoreClockMax)
        {
            range.min = 300.0;
        }
        assert!(sane(&low, Some(&stock)).is_err());
        // AMD's clock limit doesn't move with an offset: compared as it is.
        assert_eq!(span_shift(&amd(), None), 0.0);
    }

    /// The owner's RTX 5090 (Windows, 2026-12-24): 255..3090 MHz at the
    /// search's first +30, the lowest clock moved and the top not. The guard
    /// expected 3120 and stopped the search.
    fn rtx5090(offset: f64, limit: Option<f64>) -> GpuReading {
        let mut g = FakeGpu::nvidia("nvml:GPU-1", "NVIDIA GeForce RTX 5090");
        g.core.current = offset;
        let v = g.value_mut(Setting::CoreClockMax).unwrap();
        v.min = 225.0;
        v.current = limit.unwrap_or(FakeGpu::NO_LIMIT);
        g.reading()
    }

    #[test]
    fn an_offset_may_leave_the_top_of_the_span_where_it_is() {
        let none = crate::NO_LIMIT;
        assert_eq!(limit_range(&rtx5090(0.0, None)), (225.0, 3090.0, Some(3090.0), none));
        assert_eq!(limit_range(&rtx5090(30.0, None)), (255.0, 3090.0, Some(3090.0), none));
        let stock = Stock::of(&rtx5090(0.0, None)).unwrap();
        assert_eq!(sane(&rtx5090(30.0, Some(2700.0)), Some(&stock)), Ok(()));
        assert_eq!(sane(&rtx5090(-200.0, None), Some(&stock)), Ok(()));
        // What was written reads back, and no limit is none.
        let g = guard(Goal::Efficient, &rtx5090(0.0, None));
        let tuned = st(&[(Setting::CoreClockMax, 2700.0), (Setting::CoreOffset, 30.0)]);
        assert_eq!(g.read_back(&tuned, &rtx5090(30.0, Some(2700.0))), Ok(()));
        assert_eq!(g.state_of(&rtx5090(30.0, None))[&Setting::CoreClockMax], 3090.0);
        // Stock is the same with an offset on the card (an OC mode's +30).
        assert_eq!(Stock::of(&rtx5090(30.0, None)).unwrap().limits, stock.limits);
        // The driver lowers the lowest clock by 30 MHz at most: worked out
        // from -200 it comes out wrong, read at stock it is right.
        let from_low = Stock::of(&rtx5090(-200.0, None)).unwrap();
        assert_eq!(from_low.top_clock(), Some(3090.0));
        assert_eq!(from_low.limits[&Setting::CoreClockMax].min, 395.0);
        assert!(sane(&rtx5090(0.0, None), Some(&from_low)).is_err());
        assert!(from_low.with_span_of(&rtx5090(-200.0, None)).is_err(), "not at stock");
        assert_eq!(from_low.with_span_of(&rtx5090(0.0, None)).unwrap(), stock);
        // A driver taken for one that moves both ends: from stock, either
        // behaviour passes.
        let unread = |offset: f64| {
            let mut r = rtx5090(offset, None);
            r.bases.top_stays = false;
            r
        };
        let stock = Stock::of(&unread(0.0)).unwrap();
        assert_eq!(sane(&unread(30.0), Some(&stock)), Ok(()));
        // The top changed at the same offset, or beyond it: still a stop.
        let top = |offset: f64, top: f64| {
            let mut r = rtx5090(offset, None);
            if let Some((_, Control::Supported { range, .. })) =
                r.extra.iter_mut().find(|(s, _)| *s == Setting::CoreClockMax)
            {
                range.max = top;
                range.default = Some(top);
            }
            r
        };
        for (offset, to) in [(0.0, 3060.0), (0.0, 3120.0), (30.0, 3060.0), (30.0, 3135.0)] {
            let r = sane(&top(offset, to), Some(&stock));
            assert!(matches!(&r, Err(m) if m.contains("changed the range of the core clock limit")), "{offset} {to}: {r:?}");
        }
        let words = sane(&top(30.0, 3060.0), Some(&stock)).unwrap_err();
        assert_eq!(
            words,
            "the driver changed the range of the core clock limit since the tuning began (255 to 3060, default 3060; it was 225 to 3090, default 3090, and the core clock offset of +30 MHz explains only a move by that much)"
        );
    }

    #[test]
    fn no_limit_is_no_limit_whatever_the_offset() {
        let g = guard(Goal::Faster, &rtx3090(0.0, None));
        // +60 and no limit: the driver states 2190, the guard's state is stock's
        // "no limit"; the read-back holds.
        let faster = st(&[(Setting::CoreOffset, 60.0)]);
        let on = rtx3090(60.0, None);
        assert_eq!(limit_range(&on).3, crate::NO_LIMIT);
        assert_eq!(g.state_of(&on), g.stock.complete(&faster));
        assert_eq!(g.read_back(&g.stock.complete(&faster), &on), Ok(()));
        assert_eq!(sane(&on, Some(&g.stock)), Ok(()));
        // A limit set reads as that limit, the top included under an offset.
        assert_eq!(g.state_of(&rtx3090(60.0, Some(2130.0)))[&Setting::CoreClockMax], 2130.0);
        assert_eq!(g.state_of(&rtx3090(60.0, Some(1900.0)))[&Setting::CoreClockMax], 1900.0);
        // No limit goes to the driver as the explicit no limit (a reset of the
        // locked clocks), never as stock's 2130, which under +60 is a limit
        // below the top, nor as the top read now.
        assert!(g.no_limit(Setting::CoreClockMax, 2130.0));
        assert!(!g.no_limit(Setting::CoreClockMax, 2129.0));
        assert!(!g.no_limit(Setting::CoreOffset, 2130.0));
        assert_eq!(g.driver_value(&on, Setting::CoreClockMax, 2130.0), crate::NO_LIMIT);
        assert_eq!(g.driver_value(&rtx3090(-45.0, None), Setting::CoreClockMax, 2130.0), crate::NO_LIMIT);
        assert_eq!(g.driver_value(&on, Setting::CoreClockMax, 1980.0), 1980.0);
        assert_eq!(g.driver_value(&on, Setting::CoreOffset, 60.0), 60.0);
        // The restore from there: the offset first, then no limit.
        assert_eq!(
            g.restore(&g.state_of(&on)),
            [(Setting::CoreOffset, 0.0), (Setting::CoreClockMax, 2130.0)]
        );
        // AMD's clock limit at its top is a clock, not "no limit".
        let mut a = FakeGpu::amd("od:1", "AMD");
        a.extra.push((Setting::CoreClockMax, crate::model::Unit::Mhz, crate::fake::FakeValue::new(2430.0, 500.0, 3000.0, 1.0)));
        let a = a.reading();
        let ga = guard(Goal::Faster, &a);
        assert!(!ga.no_limit(Setting::CoreClockMax, 3000.0));
        assert_eq!(ga.driver_value(&a, Setting::CoreClockMax, 3000.0), 3000.0);
    }

    #[test]
    fn the_measured_curve_must_rise() {
        let good = [(1500.0, 750.0), (1800.0, 850.0), (1950.0, 905.0), (1950.0, 890.0), (210.0, 681.0)];
        assert!(curve_rises(&good).is_ok());
        // Warm readings a bit lower at a higher clock: within the slack.
        assert!(curve_rises(&[(1800.0, 880.0), (1900.0, 850.0)]).is_ok());
        let r = curve_rises(&[(1500.0, 950.0), (1900.0, 800.0)]);
        assert!(matches!(&r, Err(m) if m.contains("doesn't rise")), "{r:?}");
        assert!(curve_rises(&[(1900.0, 0.0)]).is_err());
        assert!(curve_rises(&[(27970.0, 900.0)]).is_err());
    }

    #[test]
    fn heat_and_memory_rules() {
        let l = limits(Vendor::Nvidia);
        assert_eq!(too_hot(Some(70.0), None, Some(90.0), &l), None);
        assert!(too_hot(Some(84.0), None, None, &l).unwrap().starts_with("the GPU reached 84 °C"));
        assert!(too_hot(Some(70.0), Some(96.0), None, &l).unwrap().starts_with("the hot spot"));
        // The RTX 3090's memory runs hot: its own limit.
        assert!(too_hot(Some(70.0), None, Some(96.4), &l).unwrap().starts_with("the memory reached 96 °C"));
        assert!(limits(Vendor::Amd).hotspot_c > limits(Vendor::Amd).core_c);
        // Memory: 0.5 % slower than the step before is too high; so is an error.
        assert!(!memory_too_high(900.0, 900.0, 0));
        assert!(!memory_too_high(900.0, 896.0, 0));
        assert!(memory_too_high(900.0, 895.0, 0));
        assert!(memory_too_high(900.0, 950.0, 1));
        assert!(memory_too_high(900.0, f64::NAN, 0));
    }

    /// An AMD card's stock measurement: its curve, 750 mV at 1500 MHz rising
    /// 0.35 mV per MHz, up to its stock top of 2430 MHz (1,075.5 mV), idle at
    /// 500 MHz.
    fn amd_stock() -> VoltCeiling {
        let curve = |c: f64| 750.0 + (c - 1500.0) * 0.35;
        let mut s = StockVolts::default();
        for c in [2430.0, 2430.0, 2425.0, 2410.0, 1850.0, 1950.0] {
            s.add("frames_60", Some(c), Some(curve(c)));
        }
        for c in [2346.0, 2350.0, 2338.0] {
            s.add("heavy", Some(c), Some(curve(c)));
        }
        s.add("warm_up", Some(500.0), Some(700.0));
        // No voltage, or one that can't be: left out.
        s.add("heavy", Some(2350.0), None);
        s.add("heavy", Some(2350.0), Some(0.0));
        s.add("heavy", Some(2350.0), Some(f64::NAN));
        s.ceiling(volt_tolerance(&Stock::of(&amd()).unwrap())).unwrap()
    }

    #[test]
    fn the_voltage_at_a_clock_is_the_median_of_the_readings_near_it() {
        let mut s = StockVolts::default();
        for (c, mv) in [(2895.0, 1045.0), (2880.0, 1035.0), (2910.0, 1055.0), (2700.0, 960.0), (2400.0, 905.0)] {
            s.add("heavy", Some(c), Some(mv));
        }
        s.add("heavy", None, Some(700.0));
        assert_eq!(s.at_clock(2895.0, 22.5), Some(1045.0));
        assert_eq!(s.at_clock(2700.0, 22.5), None, "one reading is none");
    }

    #[test]
    fn the_stock_ceiling_is_measured_per_pattern_and_band() {
        let c = amd_stock();
        assert_eq!(c.max_mv, 1075.5);
        assert_eq!(c.max_at_mhz, Some(2430.0));
        assert_eq!(c.readings, 10);
        assert_eq!(c.patterns["frames_60"], 1075.5);
        assert_eq!(c.patterns["heavy"], 750.0 + 850.0 * 0.35);
        assert_eq!(c.patterns["warm_up"], 700.0);
        assert_eq!(c.bands.keys().copied().collect::<Vec<_>>(), [500, 1800, 1900, 2300, 2400]);
        let b = c.bands[&2400];
        assert_eq!((b.readings, b.max_mv), (4, 1075.5));
        assert_eq!(c.bands[&2300].median_mv, 750.0 + 846.0 * 0.35);
        // ADLX's 5 mV step is smaller than 6 mV; a coarser driver step counts.
        assert_eq!(c.tolerance_mv, 6.0);
        let mut coarse = Stock::of(&amd()).unwrap();
        coarse.limits.get_mut(&Setting::Voltage).unwrap().step = 12.5;
        assert_eq!(volt_tolerance(&coarse), 12.5);
        assert_eq!(volt_tolerance(&Stock::of(&nvidia()).unwrap()), 6.0);
        // No voltage at all (NVIDIA on Linux): no ceiling.
        let mut none = StockVolts::default();
        none.add("heavy", Some(1950.0), None);
        assert!(none.is_empty() && none.ceiling(6.0).is_none());
        // Kept with the result.
        let back: VoltCeiling = serde_json::from_value(serde_json::to_value(&c).unwrap()).unwrap();
        assert_eq!(back, c);
    }

    #[test]
    fn a_reading_above_the_stock_ceiling_stops_any_goal_at_once() {
        for goal in Goal::ALL {
            let mut w = VoltWatch::new(amd_stock(), goal);
            // At stock, and within the tolerance.
            assert_eq!(w.reading(Some(2430.0), Some(1075.0)), None);
            assert_eq!(w.reading(Some(2430.0), Some(1081.5)), None);
            assert_eq!(w.reading(Some(2430.0), None), None, "no voltage says nothing");
            // "Faster" raised the top clock and the firmware picked more voltage.
            let over = w.reading(Some(2480.0), Some(1093.0)).unwrap();
            assert_eq!(over.text, "1,093 mV at 2,480 MHz; at stock this card used at most 1,076 mV");
            assert_eq!((over.stock_mv, over.band_mhz), (1075.5, None));
        }
        assert_eq!(grouped(1093.4), "1,093");
        assert_eq!(grouped(999.6), "1,000");
        assert_eq!(grouped(12345678.0), "12,345,678");
        assert_eq!(grouped(-1250.0), "-1,250");
        let c = amd_stock();
        assert_eq!(c.above_ceiling(None, 1100.0).unwrap().text, "1,100 mV; at stock this card used at most 1,076 mV");
    }

    #[test]
    fn efficient_and_balanced_also_stay_under_the_stock_curve() {
        let curve = |c: f64| 750.0 + (c - 1500.0) * 0.35;
        for goal in [Goal::Efficient, Goal::Balanced] {
            let mut w = VoltWatch::new(amd_stock(), goal);
            // An undervolt: less voltage at every clock.
            assert_eq!(w.reading(Some(2350.0), Some(curve(2350.0) - 30.0)), None);
            // A lower clock limit on the stock curve: up to the band's top.
            assert_eq!(w.reading(Some(2399.0), Some(curve(2399.0))), None);
            // A band the stock measurement didn't visit: held against the next one up.
            assert_eq!(w.reading(Some(2050.0), Some(curve(2050.0))), None);
            // The voltage creeps up at the same clock: one reading may be a clock
            // and a voltage read a moment apart...
            let high = 940.0;
            assert_eq!(w.reading(Some(1850.0), Some(high)), None);
            // ...two in a row is the card.
            let over = w.reading(Some(1850.0), Some(high)).unwrap();
            assert_eq!(over.band_mhz, Some(1800));
            assert_eq!(over.text, "940 mV at 1,850 MHz; at stock this card used at most 908 mV at 1,800 to 1,999 MHz");
            // A reading back under resets the count.
            let mut w = VoltWatch::new(amd_stock(), goal);
            assert_eq!(w.reading(Some(1850.0), Some(high)), None);
            assert_eq!(w.reading(Some(1850.0), Some(curve(1850.0))), None);
            assert_eq!(w.reading(Some(1850.0), Some(high)), None);
            // A band below the ones the card ran at stock: their voltage.
            let mut w = VoltWatch::new(amd_stock(), goal);
            w.reading(Some(2150.0), Some(1060.0));
            let over = w.reading(Some(2150.0), Some(1060.0)).unwrap();
            assert!(over.text.ends_with("at 2,300 to 2,399 MHz, higher clocks"), "{}", over.text);
        }
        // "Faster" may run a clock at its stock voltage: only the ceiling counts.
        let mut w = VoltWatch::new(amd_stock(), Goal::Faster);
        assert_eq!(w.reading(Some(1850.0), Some(940.0)), None);
        assert_eq!(w.reading(Some(1850.0), Some(940.0)), None);
    }

    #[test]
    fn a_step_stops_at_the_second_reading_above_its_patterns_stock_voltage() {
        // Stock: steady load up to 1,000 mV, bursts up to 1,060.
        let mut at_stock = StockVolts::default();
        for _ in 0..4 {
            at_stock.add("heavy", Some(2250.0), Some(1000.0));
            at_stock.add("burst_after_idle", Some(2450.0), Some(1060.0));
        }
        let c = at_stock.ceiling(6.0).unwrap();
        assert_eq!((c.max_mv, c.patterns["heavy"]), (1060.0, 1000.0));
        let mut w = VoltWatch::new(c.clone(), Goal::Faster);
        // A burst reaches its own stock peak: fine; one reading above it may
        // be a peak the short stock run missed, two in a row is the card.
        assert_eq!(w.step_reading("burst_after_idle", Some(2450.0), Some(1060.0)), None);
        assert_eq!(w.step_reading("burst_after_idle", Some(2450.0), Some(1075.0)), None);
        assert_eq!(w.step_reading("burst_after_idle", Some(2450.0), Some(1060.0)), None, "back under: the count starts again");
        assert_eq!(w.step_reading("burst_after_idle", Some(2450.0), Some(1075.0)), None);
        let over = w.step_reading("burst_after_idle", Some(2450.0), Some(1075.0)).unwrap();
        assert_eq!(over.text, "1,075 mV at 2,450 MHz; at stock this card used at most 1,060 mV");
        // A steady load is held against the steady load's stock voltage, not
        // the bursts' peak.
        let mut w = VoltWatch::new(c.clone(), Goal::Faster);
        assert_eq!(w.step_reading("heavy", Some(2250.0), Some(1040.0)), None);
        let over = w.step_reading("heavy", Some(2250.0), Some(1040.0)).unwrap();
        assert_eq!(over.stock_mv, 1000.0);
        assert_eq!(over.text, "1,040 mV at 2,250 MHz; at stock this card used at most 1,000 mV under this kind of load");
        // The steady load running faster than it did at stock, at the voltage
        // stock used at that clock: the stock curve, not more voltage.
        let mut w = VoltWatch::new(c.clone(), Goal::Faster);
        for _ in 0..3 {
            assert_eq!(w.step_reading("heavy", Some(2450.0), Some(1040.0)), None);
        }
        // The same faster than stock ever ran: under the ceiling is fine.
        for _ in 0..3 {
            assert_eq!(w.step_reading("heavy", Some(2650.0), Some(1055.0)), None);
        }
        // A pattern the stock measurement didn't run: the ceiling.
        let mut w = VoltWatch::new(c, Goal::Faster);
        assert_eq!(w.step_reading("cold_start", Some(2400.0), Some(1050.0)), None);
        assert_eq!(w.step_reading("cold_start", Some(2400.0), Some(1070.0)), None);
        assert!(w.step_reading("cold_start", Some(2400.0), Some(1070.0)).is_some());
    }

    #[test]
    fn a_clock_above_the_limit_twice_under_load_says_the_limit_is_gone() {
        assert!(!over_clock_limit(1950.0, 1950.0, 15.0));
        assert!(!over_clock_limit(1950.0, 1965.0, 15.0), "within one clock step");
        assert!(over_clock_limit(1950.0, 1966.0, 15.0));
        let mut w = LimitWatch::new(1950.0, 15.0);
        assert_eq!(w.reading(Some(1950.0), Some(99.0)), None);
        assert_eq!(w.reading(Some(2010.0), Some(99.0)), None, "one reading may be a clock on its way");
        // Idle readings and readings without a clock neither count nor clear.
        assert_eq!(w.reading(Some(2010.0), Some(3.0)), None);
        assert_eq!(w.reading(None, Some(99.0)), None);
        let why = w.reading(Some(2010.0), None).unwrap();
        assert_eq!(why, "the card ran above its clock limit: 2,010 MHz with a limit of 1,950");
        // A loaded reading under the limit clears the count.
        let mut w = LimitWatch::new(1950.0, 15.0);
        assert_eq!(w.reading(Some(2010.0), Some(99.0)), None);
        assert_eq!(w.reading(Some(1935.0), Some(99.0)), None);
        assert_eq!(w.reading(Some(2010.0), Some(99.0)), None);
    }

    #[test]
    fn goals_read_and_write() {
        for g in Goal::ALL {
            assert_eq!(Goal::parse(g.id()), Some(g));
            assert_eq!(serde_json::to_value(g).unwrap(), g.id());
        }
        assert_eq!(Goal::parse("turbo"), None);
        let s = st(&[(Setting::CoreOffset, 15.0)]);
        assert_eq!(serde_json::to_string(&s).unwrap(), r#"{"core_offset":15.0}"#);
    }
}
