//! One search, on its run's thread: the load starts, the card goes to stock and
//! is measured, each value is walked and checked, the result is confirmed and
//! measured, a real game may follow, and stock goes back whatever happened.
//!
//! The voltage as measured: the stock measurement's readings give the card's
//! ceiling ([`candela_gpu::guard::VoltCeiling`]); from then on every reading of
//! every step goes through the run's watch, which puts stock back at once when
//! one is too high ([`candela_gpu::guard::VoltWatch`]) and cuts the step. Such a
//! stop ends the search for "Efficient" and "Balanced" and after the
//! confirmation; for "Faster" it ends the walk of the value that raised it (the
//! core first: "the core can't be faster at stock voltage") and the search goes
//! on with the next one.
//!
//! Events: a driver reset, a lost card, a wake from sleep or demo mode switched
//! ([`super::upset`]) stop the search at the next reading; the watch puts stock
//! back at once (offsets first, NVIDIA's clock limit last). A hang, a lost card
//! or a driver fault never makes values a result: a walk falls back to the
//! values that passed before, the confirmation and the game to none, and a
//! driver fault that came in between two steps (or through the logs, which may
//! lag) takes the values that passed before with it.
//!
//! NVIDIA's clock limit as measured: a positive offset is an undervolt only
//! under the limit, and the driver can't report the limit. So while one is
//! set, the watch holds every loaded reading of the core clock against it
//! ([`candela_gpu::guard::LimitWatch`]): above it twice in a row, stock goes
//! back at once and the search ends with nothing offered, because every step
//! was an overclock by the offset.
//!
//! Measurements: stock goes on the card before the load takes its references;
//! stock is measured before the search and again after the result's
//! measurement, and the gain is the result against both
//! ([`search::gain_between`]). The memory's speed is measured again right
//! before its walk, with the core's values on the card.
//!
//! The readings a search needs ([`Needed`]): the card's power, clock and
//! temperature, and its voltage and its power plug's pins where they were read
//! once. One of them missing for ten seconds puts stock back and ends the
//! search: on 2026-12-25 a search ran for hours after the driver had stopped
//! giving the power, up to values that hung the card.
//!
//! The undervolt as measured: with the clock limit on, the voltage at that clock
//! against stock's there says how far a value goes; the walk ends at a floor
//! ([`search::UNDERVOLT_FLOOR`]).
//!
//! The power plug: a pin that carries too much current, or none, puts stock back
//! and ends the search ([`crate::gpu_test::pins`]).
//!
//! The heat stops: the readings the card gives during the stock measurement
//! say which can fire ([`heat_text`]); without a memory temperature no memory
//! clock is raised ([`search::plan_for`]).
//!
//! Failed values ([`super::failed`]): a hang, a lost card, a driver fault or
//! a wrong result notes the values on the card then for the card and its
//! driver version; a value one of them covers is never written: the walk
//! counts it as failed without trying it, and a confirmation stops before it.
//! After a hang the values near it count too, and none of them is offered.
//!
//! A panic in the search is caught: stock goes back as at any other end. Stock
//! that can't be put back keeps the card held while it is tried again, with a
//! note on the GPU page ([`crate::gpu::stock_back::tuning_left`]), and the crash
//! journal stays for the next start.

use super::search::{self, Balancer, Check, Length, Measure, NoEdge, Pace, Trust, Walker};
use super::{Active, TuneRecord, TuneState, TuneStore, Tried, Upset, failed, game, voltage_note};
use crate::gpu_test::cards::now_ms;
use crate::gpu_test::control::{Runner, Watch};
use crate::gpu_test::demo::{self, DemoCard, DemoValues};
use crate::gpu_test::samples::{GroupKind, GroupState};
use crate::state::{AppState, lock};
use candela_gpu::guard::{self, Goal, Guard, LimitWatch, State, Stock, StockVolts, VoltWatch, grouped};
use candela_gpu::{Hold, Setting, Vendor};
use candela_gputest::coverage::Sample;
use candela_gputest::journal::{Measured, Outcome, State as Verdict};
use candela_gputest::pattern::{StepKind, Work};
use serde_json::json;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The waits before each try when stock couldn't be put back at the end.
#[cfg(not(test))]
const LEFT_TRIES: [Duration; 4] = [
    Duration::from_secs(2),
    Duration::from_secs(10),
    Duration::from_secs(30),
    Duration::from_secs(60),
];
#[cfg(test)]
const LEFT_TRIES: [Duration; 2] = [Duration::from_millis(20), Duration::from_millis(50)];

/// Why a search goes no further after stock was measured again.
enum Halt {
    /// The user's Stop: the confirmed result stands.
    Stop,
    /// A pin of the power plug, in words: the search ends with them.
    Pins(String),
    /// A driver fault that may be the found values' (it came before the
    /// measurement, or through the logs, which lag), or a driver reset: they
    /// count as failed, as in the confirmation.
    Fault(String),
}

/// What a search is asked to do.
pub struct Job {
    pub goal: Goal,
    pub stock: Stock,
    pub card_name: String,
    /// The card, held for the search: nothing else changes it meanwhile. Shared
    /// with the run's watch, which puts stock back at once on a voltage stop.
    pub hold: Arc<Hold>,
    pub pace: Pace,
    /// How long each value is checked.
    pub length: Length,
    /// The demo card's values, for the demo's load.
    pub demo: Option<DemoCard>,
    /// Confirm these values instead of searching.
    pub confirm: Option<State>,
    /// End with a stretch of a real game or benchmark.
    pub game: Option<game::End>,
    /// The driver version and the card now.
    pub made: candela_gpu::MadeWith,
    /// The values that failed before (every card's; read at the start).
    pub failed: Vec<failed::Failed>,
    /// Candela's own values were on the card when the search started (as
    /// `PUT /api/gpu/{id}` fields): the search leaves the card at stock.
    pub saved: Option<std::collections::BTreeMap<String, f64>>,
}

/// A core clock reading may be this far above NVIDIA's clock limit, MHz: one
/// of the search's fine steps (readings fall on the card's own clock bins).
pub const LIMIT_TOLERANCE_MHZ: f64 = 15.0;
/// A reading a search needs may be missing this long, ms.
pub const READING_GONE_MS: i64 = 10_000;

/// The readings a search doesn't go on without: power, clock and temperature
/// always, the voltage and the pins once they were there.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Needed {
    voltage: bool,
    pins: bool,
    /// Since when each is missing.
    since: [Option<i64>; 5],
}

impl Needed {
    /// One reading of the card: what has been missing for
    /// [`READING_GONE_MS`], in words.
    pub(super) fn look(&mut self, r: &Sample) -> Option<String> {
        self.voltage |= r.voltage_mv.is_some();
        self.pins |= r.pin_a.is_some();
        let readings = [
            ("power", true, r.power_w.is_some()),
            ("clock", true, r.clock_mhz.is_some()),
            ("temperature", true, r.temp_c.is_some()),
            ("voltage", self.voltage, r.voltage_mv.is_some()),
            ("power plug's currents", self.pins, r.pin_a.is_some()),
        ];
        let mut gone = None;
        for ((what, needed, here), since) in readings.into_iter().zip(&mut self.since) {
            if here || !needed {
                *since = None;
            } else if r.at_ms - *since.get_or_insert(r.at_ms) >= READING_GONE_MS {
                gone = gone.or(Some(what));
            }
        }
        gone.map(|what| format!("the card's {what} couldn't be read for {} s, and a search needs it", READING_GONE_MS / 1000))
    }
}

/// Which readings a search can't start without aren't there, in words.
pub(super) fn unread(r: Option<&Sample>) -> Option<String> {
    let has = |f: fn(&Sample) -> Option<f64>| r.is_some_and(|r| f(r).is_some());
    let missing: Vec<&str> = [("power", has(|r| r.power_w)), ("clock", has(|r| r.clock_mhz)), ("temperature", has(|r| r.temp_c))]
        .into_iter()
        .filter(|x| !x.1)
        .map(|x| x.0)
        .collect();
    let (last, first) = missing.split_last()?;
    let list = if first.is_empty() { (*last).to_string() } else { format!("{} and {last}", first.join(", ")) };
    Some(format!("Not started: the card's {list} can't be read now, and a search needs its power, clock and temperature"))
}

/// A game step's reading counts when the tuned card is this busy, %: as the
/// benchmark's (`gpu_bench/record.rs`).
const GAME_BUSY_PCT: f64 = 30.0;
/// The share of a game step the card must be busy for it to count in full.
const GAME_BUSY_SHARE: f64 = 0.8;

/// The seconds of a game step of `seconds` the card was busy, from its
/// readings: `(all, busy)`.
fn game_busy_s(seconds: u32, (all, busy): (u32, u32)) -> u32 {
    if all == 0 { 0 } else { (u64::from(seconds) * u64::from(busy) / u64::from(all)) as u32 }
}

/// With the memory clock raised, this many readings in a row without the
/// memory's temperature (three seconds) end the step: its heat stop couldn't
/// fire. A single one that fails doesn't.
const MEMORY_BLIND: u32 = 6;

/// How a group of steps went.
enum Went {
    Held(Vec<(StepKind, Option<Measured>)>),
    /// A wrong result in a step of this kind: the value doesn't hold.
    Wrong(StepKind, String),
    /// The search can't go on: a lost device, a hang, a driver fault, heat, a stop.
    Stop(String),
    /// A reading above what the card used at stock: the reading in words, and
    /// why stock couldn't be put back, if it couldn't.
    Voltage(String, Option<String>),
    /// The card ran above its clock limit: the readings in words, and why
    /// stock couldn't be put back, if it couldn't.
    Limit(String, Option<String>),
    /// A hang, a lost card or a driver fault: the values on the card never
    /// count as stable. `before`: those that passed before may have caused it
    /// too (the fault came in between steps, or through the logs).
    Fault { why: String, before: bool },
    /// An event stopped the search ([`super::upset`]); `fault`: a driver
    /// failure, after which no values on the card count.
    Upset { why: String, fault: bool },
    /// A pin of the power plug: the search ends with stock back.
    Pins(String),
}

/// What the readings of a step are held against.
pub(super) enum Volts {
    Off,
    /// The stock measurement: gathered for the ceiling.
    Stock(StockVolts),
    /// Tuned values on the card: held against the ceiling.
    Tuned(VoltWatch),
}

/// The watch's state, shared between the session and the run's watch.
pub(super) struct VoltShared {
    pub(super) mode: Volts,
    /// The watch stopped a step: the reading in words, and the values on the
    /// card after it put stock back (or why it couldn't).
    pub(super) trip: Option<(String, Result<State, String>)>,
    /// The watch stopped a step for an event, and put stock back (or why it
    /// couldn't).
    pub(super) upset: Option<(Upset, Result<State, String>)>,
    /// The temperatures the readings had.
    pub(super) heat: HeatSeen,
    /// NVIDIA's clock limit on the card now: every loaded reading of the
    /// clock is held against it.
    pub(super) limit: Option<LimitWatch>,
    /// The card ran above it: the readings in words, and the values on the
    /// card after the watch put stock back (or why it couldn't).
    pub(super) limit_trip: Option<(String, Result<State, String>)>,
    /// The highest core temperature of the full-power step running now.
    pub(super) heavy_temp: Option<f64>,
    /// The memory clock on the card is above stock, which only a search whose
    /// memory temperature was read does.
    pub(super) memory_up: bool,
    /// Readings in a row without that temperature since.
    pub(super) memory_blind: u32,
    /// The readings of a game step, and those of them with the card busy.
    game: (u32, u32),
    /// The readings the search needs.
    needed: Needed,
    /// The voltages read with the tuned values on the card now.
    seen: StockVolts,
    /// A pin of the power plug stopped the run: the values on the card after
    /// stock was put back (or why it couldn't be), and why it stopped.
    pins: Option<(String, Result<State, String>)>,
}

impl VoltShared {
    pub(super) fn new(mode: Volts) -> Self {
        Self {
            mode,
            trip: None,
            upset: None,
            heat: HeatSeen::default(),
            limit: None,
            limit_trip: None,
            heavy_temp: None,
            memory_up: false,
            memory_blind: 0,
            game: (0, 0),
            needed: Needed::default(),
            seen: StockVolts::default(),
            pins: None,
        }
    }
}

/// Which temperatures a card's readings had: the heat stops that can fire.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct HeatSeen {
    pub(super) core: bool,
    pub(super) hotspot: bool,
    pub(super) memory: bool,
}

/// The heat stops a search on a card of `vendor` has, in words: those its
/// readings let fire, and those they don't.
pub(super) fn heat_text(vendor: Vendor, core: bool, hotspot: bool, memory: bool) -> String {
    let l = guard::limits(vendor);
    let stops = [(core, "GPU", l.core_c), (hotspot, "hot spot", l.hotspot_c), (memory, "memory", l.memory_c)];
    let on: Vec<String> = stops.iter().filter(|s| s.0).map(|(_, what, c)| format!("the {what} at {c} °C")).collect();
    let off: Vec<&str> = stops.iter().filter(|s| !s.0).map(|s| s.1).collect();
    if on.is_empty() {
        return "No heat stop can fire: this card reports no temperature.".into();
    }
    let mut text = format!("Heat stops: {}.", on.join(", "));
    match off.as_slice() {
        [] => {}
        [one] => text.push_str(&format!(" This card doesn't report its {one} temperature, so that stop can't fire.")),
        more => text.push_str(&format!(
            " This card doesn't report its {} temperatures, so those stops can't fire.",
            more.join(" and ")
        )),
    }
    text
}

/// The memory's temperature went missing while its clock was raised. No fault of
/// the card: what passed before counts.
fn memory_gone() -> Upset {
    Upset {
        card: None,
        why: "the memory's temperature couldn't be read any more while the memory clock was raised, so the memory heat stop couldn't fire".into(),
        fault: false,
    }
}

/// An event the search on the held card must stop at: one [`super::upset`]
/// noted, or demo mode or experimental drivers switched since the card was
/// held (stock goes back through the drivers it was held with).
fn event_now(s: &AppState, hold: &Hold) -> Option<Upset> {
    if let Some(u) = super::take_upset(s, hold.id()) {
        return Some(u);
    }
    let ctx = crate::gpu::context(s);
    let why = if ctx.demo != hold.demo() {
        "demo mode was switched during the search"
    } else if ctx.experimental != hold.experimental() {
        "experimental drivers were switched during the search"
    } else {
        return None;
    };
    Some(Upset {
        card: Some(hold.id().to_string()),
        why: why.into(),
        fault: false,
    })
}

pub(super) type Shared = Arc<Mutex<VoltShared>>;

/// The run's watch: the stock readings gathered, the tuned ones held against
/// the ceiling and the clock against NVIDIA's clock limit; readings too high
/// put stock back at once, before the step ends.
pub(super) fn watch(s: &Arc<AppState>, hold: Arc<Hold>, guard: Guard, shared: Shared) -> Watch {
    let s = Arc::clone(s);
    Box::new(move |kind, r| {
        let mut sh = lock(&shared);
        sh.heat.core |= r.temp_c.is_some();
        sh.heat.hotspot |= r.hotspot_c.is_some();
        sh.heat.memory |= r.mem_temp_c.is_some();
        if matches!(kind, StepKind::Power)
            && let Some(t) = r.temp_c
        {
            sh.heavy_temp = Some(sh.heavy_temp.map_or(t, |m| m.max(t)));
        }
        if matches!(kind, StepKind::Game) {
            sh.game.0 += 1;
            sh.game.1 += u32::from(r.load_pct.is_some_and(|l| l >= GAME_BUSY_PCT));
        }
        // A reset or a wake may have taken NVIDIA's clock limit while the
        // offset stays, and without its readings nothing here watches the
        // card: stock goes back now, offset first. So it does when a raised
        // memory's temperature is gone (PawnIO's module closes for an
        // anti-cheat game). A game step goes on: its values were confirmed.
        let gone = sh.needed.look(r);
        let blind = sh.memory_up && r.mem_temp_c.is_none() && !matches!(kind, StepKind::Game);
        sh.memory_blind = if blind { sh.memory_blind + 1 } else { 0 };
        if sh.upset.is_none()
            && let Some(u) = event_now(&s, &hold)
                .or_else(|| gone.map(|why| Upset { card: Some(hold.id().to_string()), why, fault: false }))
                .or_else(|| (sh.memory_blind >= MEMORY_BLIND).then(memory_gone))
        {
            sh.memory_up = false;
            let ctx = crate::gpu::context(&s);
            let restored = s.gpu.guarded_restore(&hold, ctx, &guard).map(|g| guard.state_of(&g));
            let back = if restored.is_ok() { "stock is back" } else { "stock couldn't be put back" };
            tracing::warn!("GPU tuning on {}: {} during {}: {back}", guard.stock.card, u.why, kind.name());
            let said = format!("{}: {back}", u.why);
            sh.mode = Volts::Off;
            sh.limit = None;
            sh.upset = Some((u, restored));
            return Some(said);
        }
        // The clock limit isn't in effect: every step is an overclock by the
        // offset. Stock goes back now.
        if let Some(why) = sh.limit.as_mut().and_then(|l| l.reading(r.clock_mhz, r.load_pct)) {
            let ctx = crate::gpu::context(&s);
            let restored = s.gpu.guarded_restore(&hold, ctx, &guard).map(|g| guard.state_of(&g));
            let back = if restored.is_ok() { "stock is back" } else { "stock couldn't be put back" };
            tracing::warn!("GPU tuning on {}: {why} during {}: {back}", guard.stock.card, kind.name());
            let said = format!("{why}: {back}");
            sh.mode = Volts::Off;
            sh.limit = None;
            sh.limit_trip = Some((why, restored));
            return Some(said);
        }
        let sh = &mut *sh;
        let over = match &mut sh.mode {
            Volts::Off => None,
            Volts::Stock(v) => {
                v.add(kind.id(), r.clock_mhz, r.voltage_mv);
                None
            }
            Volts::Tuned(w) => {
                sh.seen.add(kind.id(), r.clock_mhz, r.voltage_mv);
                w.step_reading(kind.id(), r.clock_mhz, r.voltage_mv)
            }
        }?;
        let ctx = crate::gpu::context(&s);
        let restored = s.gpu.guarded_restore(&hold, ctx, &guard).map(|g| guard.state_of(&g));
        tracing::warn!(
            "GPU tuning on {}: {} during {}: stock {}",
            guard.stock.card,
            over.text,
            kind.name(),
            if restored.is_ok() { "is back" } else { "couldn't be put back" }
        );
        sh.mode = Volts::Off;
        sh.limit = None;
        sh.trip = Some((over.text.clone(), restored));
        Some(format!("the voltage went above stock: {}", over.text))
    })
}

/// Puts stock back at once when a pin of the power plug stops the run, before
/// its load ends.
fn stock_first(s: &Arc<AppState>, hold: Arc<Hold>, guard: Guard, shared: Shared) -> crate::gpu_test::control::StockFirst {
    let s = Arc::clone(s);
    Box::new(move |why| {
        let ctx = crate::gpu::context(&s);
        let restored = s.gpu.guarded_restore(&hold, ctx, &guard).map(|g| guard.state_of(&g));
        tracing::warn!("GPU tuning on {}: {why}: {}", guard.stock.card, if restored.is_ok() { "stock is back" } else { "stock couldn't be put back" });
        let mut sh = lock(&shared);
        sh.mode = Volts::Off;
        sh.limit = None;
        sh.pins = Some((why.to_string(), restored));
    })
}

/// How a search ended early.
struct End {
    state: TuneState,
    why: String,
}

impl End {
    fn failed(why: impl Into<String>) -> Self {
        Self { state: TuneState::Failed, why: why.into() }
    }
}

struct Session {
    s: Arc<AppState>,
    job: Job,
    guard: Guard,
    store: TuneStore,
    rec: TuneRecord,
    /// The values on the card now, as read back.
    now: State,
    /// Something was written: stock goes back at the end.
    wrote: bool,
    /// The best values the search had when it was cut short (with their margin).
    partial: Option<State>,
    /// The temperatures the stock measurement's readings had.
    heat: HeatSeen,
    stage: &'static str,
    doing: String,
    /// Shared with the run's watch.
    volts: Shared,
    /// The highest GPU temperature of the last full-power step that passed.
    heavy_temp: Option<f64>,
    /// The voltages the stock measurement read.
    stock_volts: StockVolts,
    /// The clock an undervolt is measured at, and stock's voltage there.
    at: Option<(f64, f64)>,
}

fn same(a: &State, b: &State) -> bool {
    a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).is_some_and(|w| (v - w).abs() < 1e-9))
}

/// Runs a search; the run's thread calls it with the runner of its steps.
pub fn drive(s: &Arc<AppState>, r: &mut Runner, job: Job) {
    let ctx = crate::gpu::context(s);
    let guard = Guard::new(job.goal, job.stock.clone());
    let now = s.gpu.held_reading(&job.hold, ctx).map(|g| guard.state_of(&g)).unwrap_or_else(|| job.stock.state());
    let rec = TuneRecord {
        id: r.record().id.clone(),
        card_id: job.stock.card.clone(),
        card_name: job.card_name.clone(),
        goal: job.goal,
        started_ms: now_ms(),
        ended_ms: None,
        state: TuneState::Running,
        reason: None,
        why: None,
        stock: job.stock.clone(),
        baseline: None,
        tuned: None,
        gain: None,
        result: None,
        confirmed: false,
        tried: Vec::new(),
        game_minutes: None,
        handled_crashes: Vec::new(),
        crashed_at: None,
        ceiling: None,
        volt_stop: None,
        voltage_note: None,
        heat_note: None,
        made: Some(job.made.clone()),
        length: job.length,
        baseline_after: None,
        notes: Vec::new(),
        saved_at_start: job.saved.clone(),
        tested_s: None,
    };
    // Events count for this search from now on; one from before isn't its own.
    *lock(&s.gpu_tune.searching) = Some(job.stock.card.clone());
    let _ = super::take_upset(s, &job.stock.card);
    let volts: Shared = Arc::new(Mutex::new(VoltShared::new(Volts::Off)));
    r.set_watch(Some(watch(s, Arc::clone(&job.hold), guard.clone(), Arc::clone(&volts))));
    r.set_stock_first(Some(stock_first(s, Arc::clone(&job.hold), guard.clone(), Arc::clone(&volts))));
    let mut se = Session {
        store: TuneStore::of(s),
        s: Arc::clone(s),
        job,
        guard,
        rec,
        now,
        wrote: false,
        partial: None,
        heat: HeatSeen::default(),
        stage: "starting",
        doing: "Preparing the load".into(),
        volts,
        heavy_temp: None,
        stock_volts: StockVolts::default(),
        at: None,
    };
    // The demo's load starts from the card's values.
    se.follow();
    se.save();
    se.show(r);
    r.note(format!(
        "Automatic tuning, \"{}\": every value went through Candela's guard before it was written; steps that fail show where the card's edge is.",
        se.job.goal.name()
    ));
    let mut loaded = false;
    // A panic in the search ends it like any other end: stock goes back.
    let end = match catch_unwind(AssertUnwindSafe(|| se.run(r, &mut loaded))) {
        Ok(end) => end,
        Err(p) => {
            let what = panic_text(p.as_ref());
            tracing::error!("GPU tuning {} on {}: the search panicked: {what}", se.rec.id, se.rec.card_name);
            se.partial = None;
            se.wrote = true;
            Err(End::failed(format!("an internal error stopped the search ({what})")))
        }
    };
    // Stock goes back whatever happened; the result goes on the card only when
    // the user applies it.
    se.stage = "restoring";
    se.doing = "Putting the stock values back".into();
    se.show(r);
    let restored = catch_unwind(AssertUnwindSafe(|| se.restore()))
        .unwrap_or_else(|p| Err(format!("an internal error while stock went back ({})", panic_text(p.as_ref()))));
    *lock(&s.gpu_tune.searching) = None;
    let _ = super::take_upset(s, &se.job.stock.card);
    match end {
        Ok(()) => {}
        Err(e) => {
            se.rec.state = e.state;
            se.rec.reason = Some(e.why);
            if matches!(e.state, TuneState::Unconfirmed) {
                se.rec.result = se.partial.clone();
            }
        }
    }
    if let Err(e) = &restored {
        let why = format!("the stock values couldn't be put back ({e}): Candela keeps trying for a while; if they don't come back, reset the card on the Performance page");
        se.rec.reason = Some(match se.rec.reason.take() {
            Some(r) => format!("{r}; {why}"),
            None => why,
        });
    }
    if se.rec.saved_at_start.is_some() && restored.is_ok() {
        se.rec.notes.push(SAVED_LEFT.into());
    }
    se.rec.why = r.record().why.clone();
    se.rec.ended_ms = Some(now_ms());
    se.save();
    se.stage = "done";
    se.doing = se.rec.reason.clone().unwrap_or_default();
    se.show(r);
    let verdict = match se.rec.state {
        TuneState::Found | TuneState::Nothing if se.rec.confirmed => Verdict::Pass,
        _ => Verdict::NoVerdict,
    };
    let text = se.summary_text();
    tracing::info!("GPU tuning {} on {}: {:?}: {text}", se.rec.id, se.rec.card_name, se.rec.state);
    // The card is at stock: nothing left to watch (and the watch lets the card go).
    r.set_watch(None);
    r.set_stock_first(None);
    // Not at stock: the card stays held while stock is tried again.
    if let Err(e) = restored {
        keep_trying(s, Arc::clone(&se.job.hold), se.guard.clone(), se.store.clone(), se.rec.card_name.clone(), e);
    }
    r.end_run(loaded, Some((verdict, text)));
}

/// What a search that started over Candela's own values says at its end.
pub const SAVED_LEFT: &str = "This search started with your saved values on the card. The card is at stock now; your saved values are still saved, and go on again at the next start or with \"Apply the saved values again\".";

/// A panic's message.
fn panic_text(p: &(dyn std::any::Any + Send)) -> String {
    p.downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| p.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "a panic".into())
}

/// Stock couldn't be put back at the end of a search: the card stays held (no
/// change, preset or "Apply at start" reaches it) while stock is tried again,
/// the GPU page has a note, and the crash journal stays for the next start
/// until stock is back.
fn keep_trying(s: &Arc<AppState>, hold: Arc<Hold>, guard: Guard, store: TuneStore, name: String, error: String) {
    let id = hold.id().to_string();
    crate::gpu::stock_back::tuning_left(s, &id, &name, &error);
    let st = Arc::clone(s);
    let card = name.clone();
    let spawned = std::thread::Builder::new().name("gpu-tune-stock".into()).spawn(move || {
        for wait in LEFT_TRIES {
            std::thread::sleep(wait);
            if st.shutdown.load(std::sync::atomic::Ordering::SeqCst) {
                break;
            }
            let ctx = crate::gpu::context(&st);
            match catch_unwind(AssertUnwindSafe(|| st.gpu.guarded_restore(&hold, ctx, &guard))) {
                Ok(Ok(_)) => {
                    store.clear_active(&st.gpu_tune);
                    crate::gpu::stock_back::tuning_back(&st, &id, &name);
                    return;
                }
                Ok(Err(e)) => tracing::warn!("GPU tuning: stock still couldn't be put back on {name}: {e}"),
                Err(p) => tracing::error!("GPU tuning: putting stock back on {name} panicked: {}", panic_text(p.as_ref())),
            }
        }
        // The note stays until the card is reset; the journal for the next start.
        tracing::error!("GPU tuning: stock couldn't be put back on {name}: reset the card on the Performance page");
    });
    if let Err(e) = spawned {
        tracing::error!("GPU tuning: stock can't be tried again on {card} (no thread): {e}");
    }
}

impl Session {
    fn save(&self) {
        if let Err(e) = self.store.save(&self.s.gpu_tune, &self.rec) {
            tracing::warn!("GPU tuning {}: the record couldn't be written: {e}", self.rec.id);
        }
    }

    fn summary_text(&self) -> String {
        let result = self.rec.result.as_ref().map(|v| search::state_text(&self.job.stock, v));
        match self.rec.state {
            TuneState::Found => format!(
                "Found {}{}. {}",
                result.unwrap_or_default(),
                self.rec.tested_s.map(|s| format!(": it passed {} of tests", super::tested_text(s))).unwrap_or_default(),
                self.rec.gain.as_ref().map(|g| g.text.clone()).unwrap_or_default()
            ),
            TuneState::Nothing => self.rec.reason.clone().unwrap_or_else(|| {
                self.rec.gain.as_ref().map(|g| g.text.clone()).unwrap_or_default()
            }),
            TuneState::Unconfirmed => format!(
                "{} held during the search but isn't confirmed: {}",
                result.unwrap_or_default(),
                self.rec.reason.clone().unwrap_or_default()
            ),
            _ => self.rec.reason.clone().unwrap_or_default(),
        }
    }

    /// The tuning's part of the live view.
    fn show(&self, r: &Runner) {
        r.set_tune(json!({
            "record_id": self.rec.id,
            "goal": self.job.goal.id(),
            "goal_name": self.job.goal.name(),
            "stage": self.stage,
            "doing": self.doing,
            "values": search::state_text(&self.job.stock, &self.now),
            "tried": self.rec.tried,
            "baseline": self.rec.baseline,
            "state": self.rec.state,
            "result": self.rec.result.as_ref().map(|v| search::state_text(&self.job.stock, v)),
            "apply": self.rec.apply(),
            "gain": self.rec.gain,
            "confirmed": self.rec.confirmed,
            "ceiling_mv": self.rec.ceiling.as_ref().map(|c| c.max_mv),
            "volt_stop": self.rec.volt_stop,
            "heat_note": self.rec.heat_note,
            "notes": self.rec.notes,
        }));
    }

    fn set_stage(&mut self, r: &Runner, stage: &'static str, doing: String) {
        self.stage = stage;
        self.doing = doing;
        self.show(r);
    }

    /// Puts `target` on the card through the guard, the crash journal first.
    fn set(&mut self, target: &State) -> Result<(), End> {
        // Never a write after an event: the clock limit may be gone.
        if let Some(u) = event_now(&self.s, &self.job.hold) {
            return Err(self.upset_end(u.why, u.fault));
        }
        let a = Active {
            record_id: self.rec.id.clone(),
            card_id: self.job.stock.card.clone(),
            goal: self.job.goal,
            stock: self.job.stock.clone(),
            now: target.clone(),
            at_ms: now_ms(),
        };
        self.store
            .write_active(&self.s.gpu_tune, &a)
            .map_err(|e| End::failed(format!("the crash journal couldn't be written ({e}), so nothing was changed")))?;
        self.wrote = true;
        lock(&self.volts).seen = StockVolts::default();
        let ctx = crate::gpu::context(&self.s);
        match self.s.gpu.guarded_set(&self.job.hold, ctx, &self.guard, &self.now, target) {
            Ok(reading) => {
                self.now = self.guard.state_of(&reading);
                self.follow();
                self.watch_limit(target);
                self.watch_memory(target);
                Ok(())
            }
            Err(stop) => {
                lock(&self.volts).limit = None;
                if stop.restored.is_ok() {
                    self.now = self.job.stock.state();
                    self.follow();
                }
                Err(End::failed(format!("the guard stopped the search: {}", stop.why)))
            }
        }
    }

    /// From now on the clock's readings are held against the NVIDIA clock
    /// limit `target` sets, if it sets one (a limit at the card's top is none).
    fn watch_limit(&self, target: &State) {
        let k = Setting::CoreClockMax;
        let limit = self.job.stock.complete(target).get(&k).copied().filter(|v| self.job.stock.vendor == Vendor::Nvidia && !self.guard.no_limit(k, *v));
        lock(&self.volts).limit = limit.map(|l| LimitWatch::new(l, LIMIT_TOLERANCE_MHZ));
    }

    /// From now on a memory temperature that goes missing ends the step, if
    /// `target` raises the memory clock.
    fn watch_memory(&self, target: &State) {
        let k = Setting::MemOffset;
        let up = target.get(&k).zip(self.job.stock.limits.get(&k)).is_some_and(|(v, l)| *v > l.stock + 1e-9);
        let mut sh = lock(&self.volts);
        (sh.memory_up, sh.memory_blind) = (up, 0);
    }

    /// A note in the search's record, for the result's page.
    fn remark(&mut self, r: &Runner, text: String) {
        if !self.rec.notes.contains(&text) {
            self.rec.notes.push(text);
        }
        self.save();
        self.show(r);
    }

    /// The watch saw the card above its clock limit in the last step: stock
    /// is back (the values on the card as read). The readings in words, and
    /// why stock couldn't be put back, if it couldn't.
    fn take_limit_trip(&mut self) -> Option<(String, Option<String>)> {
        let (text, restored) = lock(&self.volts).limit_trip.take()?;
        let failed = match restored {
            Ok(now) => {
                self.now = now;
                self.follow();
                None
            }
            Err(e) => Some(e),
        };
        if let Some(c) = &self.rec.ceiling {
            lock(&self.volts).mode = Volts::Tuned(VoltWatch::new(c.clone(), self.job.goal));
        }
        Some((text, failed))
    }

    /// The clock limit isn't in effect on this card: the search ends, and
    /// nothing it found under the limit is offered.
    fn over_limit(&mut self, text: &str, failed: Option<String>) -> End {
        self.partial = None;
        let what = format!(
            "{text}. The driver didn't hold the clock limit, so the offset ran the card faster instead of at less voltage; nothing from this search is offered"
        );
        match failed {
            Some(e) => End::failed(format!("{what}, and the stock values couldn't be put back ({e})")),
            None => End::failed(format!("{what}: Candela put stock back at once and stopped")),
        }
    }

    /// How far below stock's the voltage at the clock limit is with the values
    /// on the card, as a share: from the readings since they were written.
    fn undervolt(&self) -> Option<f64> {
        let (clock, stock_mv) = self.at?;
        let mv = lock(&self.volts).seen.at_clock(clock, search::AT_CLOCK_MHZ)?;
        Some(1.0 - mv / stock_mv)
    }

    /// What the stock measurement lets this search rely on, and where it
    /// measures an undervolt from now on.
    fn trust(&mut self, r: &Runner, base: &Measure, top: Option<f64>) -> Trust {
        let short = Trust { voltage: self.rec.ceiling.is_some(), memory_temp: self.heat.memory, long: false };
        self.at = None;
        if !self.job.goal.raises_clocks() {
            let fixed = search::plan_for(self.job.goal, &self.job.stock, top, short).ok().and_then(|p| p.fixed.get(&Setting::CoreClockMax).copied());
            self.at = fixed.or(top).and_then(|c| Some((c, self.stock_volts.at_clock(c, search::AT_CLOCK_MHZ)?)));
        }
        Trust { long: self.at.is_some() && base.limited == Some(true) && r.runs(Work::Rays), ..short }
    }

    /// `p` with what failed moved back towards stock until nothing that failed
    /// covers it; `None` when that leaves stock.
    fn clear_of_failed(&self, mut p: State) -> Option<State> {
        let st = &self.job.stock;
        loop {
            let full = st.complete(&p);
            let Some(f) = failed::blocking(&self.job.failed, &st.card, self.job.made.driver.as_deref(), st, &full) else { return Some(p) };
            let k = f.values.first()?.setting;
            let l = st.limits.get(&k)?;
            let dir = if full[&k] > l.stock { 1.0 } else { -1.0 };
            let back = search::snap(l, full[&k] - dir * search::fine_step(st, k));
            if (back - l.stock) * dir <= 1e-9 {
                return None;
            }
            p.insert(k, back);
        }
    }

    /// What a group of measurement steps found, with the full-power step's
    /// temperature.
    fn measure(&mut self, ms: &[(StepKind, Option<Measured>)]) -> Measure {
        Measure { temp_c: self.heavy_temp.take(), ..Measure::of(ms) }
    }

    /// The demo's load follows the demo card's values.
    fn follow(&self) {
        let Some(d) = &self.job.demo else { return };
        let limit = self.job.stock.limits.get(&Setting::CoreClockMax);
        let get = |s: Setting| self.now.get(&s).copied();
        let amd = self.job.stock.vendor == Vendor::Amd;
        let stock_volt = self.job.stock.limits.get(&Setting::Voltage).map(|l| l.stock);
        *lock(d) = DemoValues {
            core_offset: if amd { 0.0 } else { get(Setting::CoreOffset).unwrap_or(0.0) },
            clock_limit: if amd { None } else { get(Setting::CoreClockMax).filter(|v| limit.is_none_or(|l| *v < l.max)) },
            mem_offset: get(Setting::MemOffset).unwrap_or(0.0),
            volt_offset: get(Setting::Voltage).zip(stock_volt).map_or(0.0, |(v, s)| v - s),
            // AMD's top clock: the clock limit (Linux), or the offset that moves it.
            amd_top: amd.then(|| {
                get(Setting::CoreClockMax)
                    .or_else(|| get(Setting::CoreOffset).map(|o| demo::AMD_TOP + o))
                    .unwrap_or(demo::AMD_TOP)
            }),
            power_limit_w: None,
        };
    }

    /// The watch's ceiling from the stock readings gathered: kept with the
    /// record, and armed for every tuned reading from now on.
    fn measured_ceiling(&mut self) {
        self.heat = lock(&self.volts).heat;
        let h = self.heat;
        self.rec.heat_note = Some(heat_text(self.job.stock.vendor, h.core, h.hotspot, h.memory));
        let gathered = std::mem::replace(&mut lock(&self.volts).mode, Volts::Off);
        let ceiling = match gathered {
            Volts::Stock(v) => {
                let c = v.ceiling(guard::volt_tolerance(&self.job.stock));
                self.stock_volts = v;
                c
            }
            _ => None,
        };
        self.rec.voltage_note = Some(match &ceiling {
            Some(c) => format!(
                "Every reading with tuned values on the card was held against what it used at stock: at most {} mV ({} readings), with {} mV of tolerance.",
                grouped(c.max_mv),
                c.readings,
                grouped(c.tolerance_mv)
            ),
            None => voltage_note(self.job.stock.vendor, false).to_string(),
        });
        if let Some(c) = &ceiling {
            lock(&self.volts).mode = Volts::Tuned(VoltWatch::new(c.clone(), self.job.goal));
        }
        self.rec.ceiling = ceiling;
        self.save();
    }

    /// The watch stopped the last step: stock is back (the values on the card
    /// as read), and the watch is armed again for what comes next. The
    /// reading in words, and why stock couldn't be put back, if it couldn't.
    fn take_trip(&mut self) -> Option<(String, Option<String>)> {
        let (text, restored) = lock(&self.volts).trip.take()?;
        let failed = match restored {
            Ok(now) => {
                self.now = now;
                self.follow();
                None
            }
            Err(e) => Some(e),
        };
        if let Some(c) = &self.rec.ceiling {
            lock(&self.volts).mode = Volts::Tuned(VoltWatch::new(c.clone(), self.job.goal));
        }
        Some((text, failed))
    }

    /// A voltage stop that ends the search: no result is kept.
    fn over_voltage(&mut self, text: &str, failed: Option<String>) -> End {
        self.partial = None;
        self.rec.volt_stop = Some(format!("The voltage went above what this card uses at stock: {text}."));
        match failed {
            Some(e) => End::failed(format!(
                "the voltage went above what this card uses at stock ({text}), and the stock values couldn't be put back ({e})"
            )),
            None => End::failed(format!(
                "the voltage went above what this card uses at stock ({text}): Candela put stock back at once and stopped"
            )),
        }
    }

    /// Stock back; the crash journal goes once it is.
    fn restore(&mut self) -> Result<(), String> {
        if !self.wrote {
            return Ok(());
        }
        let ctx = crate::gpu::context(&self.s);
        {
            let mut sh = lock(&self.volts);
            sh.limit = None;
            sh.memory_up = false;
        }
        let reading = self.s.gpu.guarded_restore(&self.job.hold, ctx, &self.guard)?;
        self.now = self.guard.state_of(&reading);
        self.follow();
        self.store.clear_active(&self.s.gpu_tune);
        Ok(())
    }

    /// A pin of the power plug stopped the run: stock is back, or the end of the
    /// search tries again. Why.
    fn take_pins(&mut self) -> Option<String> {
        let (why, restored) = lock(&self.volts).pins.take()?;
        if let Ok(now) = restored {
            self.now = now;
            self.follow();
        }
        Some(why)
    }

    /// Steps in turn, each labelled with the values; stops at the first that
    /// fails. On the page's graph they are one group, with the values on the card.
    fn steps(&mut self, r: &mut Runner, group: GroupKind, list: &[(StepKind, u32)], label: &str) -> Went {
        r.begin_group(group, search::short_text(&self.job.stock, &self.now));
        let went = self.steps_in(r, list, label);
        r.end_group(match &went {
            Went::Held(_) => GroupState::Held,
            Went::Stop(_) | Went::Pins(_) | Went::Upset { fault: false, .. } => GroupState::Stopped,
            Went::Wrong(..) | Went::Voltage(..) | Went::Limit(..) | Went::Fault { .. } | Went::Upset { .. } => GroupState::Failed,
        });
        went
    }

    fn steps_in(&mut self, r: &mut Runner, list: &[(StepKind, u32)], label: &str) -> Went {
        let mut out = Vec::new();
        for (k, sec) in list {
            if let Some(w) = self.upset_now() {
                return w;
            }
            if r.stop_asked() {
                return Went::Stop("stopped".into());
            }
            let i = r.push_step(*k, *sec, Some(label.to_string()));
            lock(&self.volts).heavy_temp = None;
            let verdict = r.step(i);
            if let Some(why) = self.take_pins() {
                return Went::Pins(why);
            }
            if let Some((text, failed)) = self.take_limit_trip() {
                return Went::Limit(text, failed);
            }
            if let Some((text, failed)) = self.take_trip() {
                return Went::Voltage(text, failed);
            }
            let st = &r.record().steps[i];
            let why = st.reason.clone().unwrap_or_else(|| "no verdict".into());
            match verdict {
                Verdict::Pass => {
                    if *k == StepKind::Power {
                        // The watch sees every reading; the step's own
                        // record only the sampled ones.
                        self.heavy_temp = lock(&self.volts).heavy_temp.take().or(st.max_temp_c);
                    }
                    out.push((*k, st.measured));
                }
                // Wrong results alone: the load still runs. A card that was
                // lost or hung after it had counted some is a fault all the
                // same, since no further step can run.
                Verdict::Fail if st.errors.any() && !r.last_outcome().is_some_and(Outcome::is_lost) => {
                    return Went::Wrong(*k, why);
                }
                // A hang, a lost card or a driver fault (an event of the same
                // fault is taken with it).
                Verdict::Fail => {
                    let logged = st.events.iter().any(|e| e.is_fault());
                    let before = r.fault_before() || logged;
                    let _ = self.upset_now();
                    return Went::Fault { why, before };
                }
                _ => return self.upset_now().unwrap_or(Went::Stop(why)),
            }
        }
        Went::Held(out)
    }

    /// An event that stops the search: one the watch acted on (stock is back,
    /// or why not), or one that came in since (stock goes back at the end).
    fn upset_now(&mut self) -> Option<Went> {
        let tripped = lock(&self.volts).upset.take();
        let (u, failed) = match tripped {
            Some((u, restored)) => match restored {
                Ok(now) => {
                    self.now = now;
                    self.follow();
                    (u, None)
                }
                Err(e) => (u, Some(e)),
            },
            None => (event_now(&self.s, &self.job.hold)?, None),
        };
        let why = match failed {
            Some(e) => format!("{}, and stock couldn't be put back at once ({e})", u.why),
            None => u.why,
        };
        Some(Went::Upset { why, fault: u.fault })
    }

    /// An event ended the search: after a driver failure no values on the
    /// card count, after a wake those that passed before do.
    fn upset_end(&mut self, why: String, fault: bool) -> End {
        if fault {
            self.partial = None;
        }
        self.cut(why)
    }

    /// A hang, a lost card or a driver fault ended the search: values that
    /// passed before it count unless `before` (they may have caused it).
    fn fault_end(&mut self, why: String, before: bool) -> End {
        if before {
            self.partial = None;
        }
        self.cut(why)
    }

    /// Values that failed (`state`, all of them on the card) are noted for the
    /// card and its driver: never tried again. `only`: the one value of them
    /// that failed (a walk's step, the value a confirmation backs off), noted
    /// with the others it ran with; `None`: the whole set ([`failed::entry`]).
    /// `hung`: they hung the card, lost it or reset its driver.
    fn failed(&mut self, state: &State, only: Option<Setting>, why: &str, hung: bool) {
        let full = self.job.stock.complete(state);
        let (values, with) = failed::entry(&self.job.stock, &full, only);
        if values.is_empty() {
            return;
        }
        let entry = failed::Failed {
            card_id: self.job.stock.card.clone(),
            driver: self.job.made.driver.clone(),
            text: failed::entry_text(&values, &with),
            values,
            with: Some(with),
            why: why.to_string(),
            hung: Some(hung),
            at_ms: now_ms(),
            record_id: self.rec.id.clone(),
        };
        self.job.failed.push(entry.clone());
        failed::add(&self.store, &self.s.gpu_tune, entry);
    }

    /// The entry that covers `state`, in words, if one does.
    fn failed_before(&self, state: &State) -> Option<String> {
        let full = self.job.stock.complete(state);
        failed::blocking(&self.job.failed, &self.job.stock.card, self.job.made.driver.as_deref(), &self.job.stock, &full)
            .map(|f| format!("failed before ({}: {})", f.text, f.why))
    }

    fn tried(&mut self, r: &Runner, setting: Setting, value: f64, values: &str, held: bool, why: Option<String>) {
        self.rec.tried.push(Tried { setting, value, values: values.to_string(), held, why });
        self.save();
        self.show(r);
    }

    /// The search was cut short: what held so far, unconfirmed.
    fn cut(&self, why: String) -> End {
        let state = if self.partial.is_some() {
            TuneState::Unconfirmed
        } else if why == "stopped" {
            TuneState::Stopped
        } else {
            TuneState::Failed
        };
        End { state, why }
    }

    /// With a core clock offset on the card at the start, NVIDIA's clock limit
    /// span was worked out from how the driver moves it: the offset goes back
    /// first and the span is read again, so every later check is against what
    /// the driver states at stock.
    fn read_stock_span(&mut self, r: &mut Runner) -> Result<(), End> {
        let k = Setting::CoreOffset;
        let at_stock = self.now.get(&k).zip(self.job.stock.limits.get(&k)).is_none_or(|(v, l)| (v - l.stock).abs() < 1e-9);
        if at_stock || !self.job.stock.limits.contains_key(&Setting::CoreClockMax) {
            return Ok(());
        }
        let ctx = crate::gpu::context(&self.s);
        // Only stock is written, so the crash journal has nothing to put back.
        self.wrote = true;
        let stock = self
            .s
            .gpu
            .guarded_restore(&self.job.hold, ctx, &self.guard)
            .and_then(|g| {
                let stock = self.job.stock.with_span_of(&g)?;
                self.now = guard::state_of(&g, &stock);
                Ok(stock)
            })
            .map_err(|e| End::failed(format!("the card couldn't be put at stock before the search: {e}")))?;
        self.guard = Guard::new(self.job.goal, stock.clone());
        self.rec.stock = stock.clone();
        self.job.stock = stock;
        r.set_watch(Some(watch(&self.s, Arc::clone(&self.job.hold), self.guard.clone(), Arc::clone(&self.volts))));
        self.follow();
        Ok(())
    }

    fn run(&mut self, r: &mut Runner, loaded: &mut bool) -> Result<(), End> {
        // Stock goes on the card before the load starts: the load takes its
        // references (the pictures later frames are compared with) as it
        // starts, and they must be the stock card's. A clock limit the driver
        // can't report is written in any case, which resets NVIDIA's locked
        // clocks: a cap another tool left would be measured as stock.
        let stock = self.job.stock.state();
        let hidden = self.job.stock.limits.values().any(|l| l.unreported);
        if !same(&self.now, &stock) || hidden {
            self.set_stage(r, "baseline", "Putting the stock values on the card".into());
            self.read_stock_span(r)?;
            self.set(&stock)?;
        }
        r.setup().map_err(|why| {
            self.take_pins();
            End::failed(why)
        })?;
        *loaded = true;
        self.set_stage(r, "baseline", "Measuring the card at stock".into());
        // The stock readings give the ceiling of every tuned one.
        lock(&self.volts).mode = Volts::Stock(StockVolts::default());
        let base = match self.steps(r, GroupKind::Stock, &search::baseline_steps(self.job.pace), "stock") {
            Went::Held(ms) => self.measure(&ms),
            Went::Wrong(_, why) => {
                return Err(End::failed(format!(
                    "the card isn't stable at stock ({why}): Candela doesn't tune an unstable card; check its cooling and drivers first"
                )));
            }
            Went::Stop(why) | Went::Voltage(why, _) | Went::Limit(why, _) | Went::Fault { why, .. } | Went::Upset { why, .. } | Went::Pins(why) => {
                return Err(self.cut(why));
            }
        };
        self.rec.baseline = Some(base);
        self.measured_ceiling();
        let top = r.record().coverage().top_clock(1.0).or(base.top_mhz());
        let trust = self.trust(r, &base, top);
        let target = match self.job.confirm.clone() {
            Some(v) => {
                // The same rules as a search on the card now.
                search::plan_for(self.job.goal, &self.job.stock, top, trust)
                    .and_then(|p| search::planned(&p, &self.job.stock, &v))
                    .map_err(|e| End::failed(format!("the result can't be confirmed on this card now: {e}")))?;
                v
            }
            None => self.search(r, &base, top, trust)?,
        };
        if same(&self.job.stock.complete(&target), &stock) {
            return Err(End {
                state: TuneState::Nothing,
                why: format!("No value beyond stock held: this card has no room for \"{}\".", self.job.goal.name()),
            });
        }
        let (values, tuned) = self.confirm(r, target)?;
        // Stock again, after the result: the first stock measurement is of a
        // cooler card, and the gain is held against both.
        let memory = values.get(&Setting::MemOffset).zip(stock.get(&Setting::MemOffset)).is_some_and(|(a, b)| (a - b).abs() > 1e-9);
        let (after, halt) = self.stock_again(r, memory);
        match halt {
            // A pin of the power plug ends the search with its words; stock is back.
            Some(Halt::Pins(why)) => return Err(self.cut(why)),
            // A driver fault from before, or a driver reset: as in the confirmation.
            Some(Halt::Fault(why)) => {
                self.failed(&values, None, &why, true);
                return Err(self.fault_end(why, true));
            }
            _ => {}
        }
        let mut gain = search::gain_between(self.job.goal, &base, after.as_ref(), &tuned);
        if let Some(note) = self.job.length.note() {
            gain.text = format!("{} {note}", gain.text);
        }
        self.rec.result = Some(values.clone());
        self.rec.confirmed = true;
        self.rec.tuned = Some(tuned);
        self.rec.baseline_after = after;
        self.rec.state = if gain.nothing { TuneState::Nothing } else { TuneState::Found };
        self.rec.gain = Some(gain);
        self.save();
        self.show(r);
        // After the user's Stop the confirmed result stands, and nothing more runs.
        if halt.is_some() || r.stop_asked() {
            return Ok(());
        }
        if let Some(end) = self.job.game.clone() {
            // The card is at stock since its second measurement.
            if let Err(e) = self.set(&values) {
                self.remark(r, format!("The game step didn't run: {}.", e.why));
                return Ok(());
            }
            // Once more right before the program starts.
            if let Some(why) = self.take_pins() {
                return Err(self.cut(why));
            }
            if r.stop_asked() {
                return Ok(());
            }
            lock(&self.volts).game = (0, 0);
            let doing = end.begin(&self.s, self.job.demo.is_some());
            self.set_stage(r, "game", doing);
            let (minutes, label) = (end.minutes, format!("{} ({})", search::state_text(&self.job.stock, &values), end.name));
            let went = self.steps(r, GroupKind::Result, &[(StepKind::Game, minutes * 60)], &label);
            // Stock first: the program may go on a while until it is found and closed.
            let _ = self.restore();
            end.over(&self.s, self.job.demo.is_some());
            let hung = !matches!(went, Went::Wrong(..));
            match went {
                // Only the seconds the program kept the tuned card busy count.
                Went::Held(_) => {
                    let busy = game_busy_s(minutes * 60, lock(&self.volts).game);
                    self.rec.game_minutes = Some(busy / 60).filter(|m| *m > 0);
                    if f64::from(busy) < f64::from(minutes * 60) * GAME_BUSY_SHARE {
                        self.remark(r, format!("{} kept the card busy for only {busy} of {} s.", end.name, minutes * 60));
                    }
                }
                Went::Voltage(text, failed) => {
                    // Not a result to apply, confirmed or not.
                    self.rec.confirmed = false;
                    self.rec.result = None;
                    return Err(self.over_voltage(&text, failed));
                }
                Went::Limit(text, failed) => {
                    self.rec.confirmed = false;
                    self.rec.result = None;
                    return Err(self.over_limit(&text, failed));
                }
                Went::Stop(why) if why == "stopped" => {}
                // Wrong results, a hang, a lost card, a driver fault: these
                // values didn't pass, confirmed or not.
                Went::Wrong(_, why) | Went::Fault { why, .. } | Went::Upset { why, fault: true } => {
                    self.failed(&values, None, &why, hung);
                    self.rec.confirmed = false;

                    self.rec.result = None;
                    self.partial = None;
                    return Err(End::failed(format!("the game step ended: {why}")));
                }
                Went::Stop(why) | Went::Pins(why) | Went::Upset { why, fault: false } => {
                    self.rec.confirmed = false;
                    self.partial = Some(values);
                    return Err(End { state: TuneState::Unconfirmed, why: format!("the game step ended: {why}") });
                }
            }
            self.save();
        }
        Ok(())
    }

    /// Stock measured again after the result's measurement, with the same
    /// steps; `None` (and a note why) when it couldn't be: the confirmed
    /// result stands, compared with the first stock measurement alone. A stop
    /// or a pin of the power plug comes back too: the search goes no further.
    fn stock_again(&mut self, r: &mut Runner, memory: bool) -> (Option<Measure>, Option<Halt>) {
        self.set_stage(r, "measure", "Measuring the card at stock again".into());
        // Stock is on the card: its readings are what the ceiling is made of.
        lock(&self.volts).mode = Volts::Off;
        let stock = self.job.stock.state();
        let mut halt = None;
        let out = match self.set(&stock) {
            Err(e) => Err(e.why),
            Ok(()) => match self.steps(r, GroupKind::Stock, &search::measure_steps(self.job.pace, memory), "stock, measured again") {
                Went::Held(ms) => Ok(self.measure(&ms)),
                Went::Pins(why) => {
                    halt = Some(Halt::Pins(why.clone()));
                    Err(why)
                }
                Went::Stop(why) => {
                    halt = Some(Halt::Stop);
                    Err(why)
                }
                Went::Fault { why, before: true } | Went::Upset { why, fault: true } => {
                    halt = Some(Halt::Fault(why.clone()));
                    Err(why)
                }
                Went::Wrong(_, why) | Went::Fault { why, .. } | Went::Upset { why, .. } => Err(why),
                Went::Voltage(text, _) | Went::Limit(text, _) => Err(text),
            },
        };
        if let Some(c) = &self.rec.ceiling {
            lock(&self.volts).mode = Volts::Tuned(VoltWatch::new(c.clone(), self.job.goal));
        }
        match out {
            Ok(m) => (Some(m), halt),
            Err(why) => {
                if matches!(halt, None | Some(Halt::Stop)) {
                    self.remark(
                        r,
                        format!("Stock couldn't be measured again after the result ({why}), so the gain compares the result with the one stock measurement from before the search, when the card was cooler."),
                    );
                }
                (None, halt)
            }
        }
    }

    /// The memory's speed right before its walk, with the walk's other values
    /// (`current`) on the card; `Ok(None)`: the memory check didn't pass
    /// there, so the memory isn't raised.
    fn memory_reference(&mut self, r: &mut Runner, current: &State) -> Result<Option<f64>, End> {
        self.set_stage(r, "search", "Measuring the memory's speed before it is raised".into());
        self.set(current).map_err(|e| self.cut_with(e))?;
        let label = format!("{} (the memory's speed)", search::state_text(&self.job.stock, current));
        match self.steps(r, GroupKind::Try, &search::memory_reference_steps(self.job.pace, self.job.length), &label) {
            Went::Held(ms) => Ok(Measure::of(&ms).mem_gbps),
            Went::Wrong(_, why) => {
                self.remark(r, format!("The memory clock wasn't raised: the memory check failed before it was ({why})."));
                Ok(None)
            }
            Went::Voltage(text, failed) => Err(self.over_voltage(&text, failed)),
            Went::Limit(text, failed) => Err(self.over_limit(&text, failed)),
            Went::Fault { why, before } => Err(self.fault_end(why, before)),
            Went::Upset { why, fault } => Err(self.upset_end(why, fault)),
            Went::Stop(why) | Went::Pins(why) => Err(self.cut(why)),
        }
    }

    /// The walks and the balance of the goal's plan; the values found.
    fn search(&mut self, r: &mut Runner, base: &Measure, top: Option<f64>, trust: Trust) -> Result<State, End> {
        let plan = search::plan_for(self.job.goal, &self.job.stock, top, trust).map_err(End::failed)?;
        if let Some(note) = &plan.note {
            r.note(note.clone());
            if note.contains(search::AMD_FASTER_MEMORY_ONLY) {
                self.rec.voltage_note = Some(search::AMD_FASTER_MEMORY_ONLY.into());
            }
        }
        let fixed = self.job.stock.complete(&plan.fixed);
        let mut current = fixed.clone();
        for walk in &plan.walks {
            let start = current.get(&walk.setting).copied().unwrap_or(walk.range.stock);
            let mut w = Walker::new(walk.clone(), start, self.job.length);
            // The memory's candidates are compared with the fastest speed so
            // far, from the speed right before the walk on.
            let memory = walk.check == Check::Memory;
            let mut best_bw = None;
            let mut fastest = start;
            if memory {
                match self.memory_reference(r, &current)? {
                    Some(bw) => best_bw = Some(bw),
                    None => continue,
                }
            }
            while let Some(v) = w.candidate() {
                let mut t = current.clone();
                t.insert(walk.setting, v);
                let label = search::state_text(&self.job.stock, &t);
                // Never written again: counted as failed without a try.
                if let Some(why) = self.failed_before(&t) {
                    w.failed();
                    self.tried(r, walk.setting, v, &label, false, Some(why));
                    continue;
                }
                self.set_stage(r, "search", format!("Trying {}", search::value_text(walk.setting, v)));
                self.set(&t).map_err(|e| self.cut_with(e))?;
                match self.steps(r, GroupKind::Try, &search::check_steps(walk.check, self.job.pace, self.job.length), &label) {
                    Went::Held(ms) => {
                        let bw = Measure::of(&ms).mem_gbps;
                        // An advance only when no slower than the fastest so far.
                        if !memory || search::memory_held(best_bw, bw, 0) {
                            if memory && bw.zip(best_bw).is_none_or(|(now, best)| now > best) {
                                best_bw = bw.or(best_bw);
                                fastest = v;
                            }
                            w.passed(self.undervolt());
                            let mut p = current.clone();
                            p.insert(walk.setting, if memory { w.back_from(fastest, 0.0) } else { w.result() });
                            self.partial = Some(p).filter(|p| !same(p, &fixed));
                            self.tried(r, walk.setting, v, &label, true, None);
                        } else {
                            w.failed();
                            self.tried(r, walk.setting, v, &label, false, Some("the memory got slower: its error correction is at work".into()));
                        }
                    }
                    Went::Wrong(_, why) => {
                        w.failed();
                        self.failed(&t, Some(walk.setting), &why, false);
                        self.tried(r, walk.setting, v, &label, false, Some(why));
                    }
                    Went::Voltage(text, failed) => {
                        w.over_voltage();
                        self.tried(r, walk.setting, v, &label, false, Some(format!("the voltage went above stock: {text}")));
                        // Only "Faster" raises clocks; for the others a voltage
                        // above stock is no edge of the card but a fault.
                        if !self.job.goal.raises_clocks() || failed.is_some() {
                            return Err(self.over_voltage(&text, failed));
                        }
                        let core = matches!(walk.setting, Setting::CoreOffset | Setting::CoreClockMax);
                        let said = if core && w.none_held() {
                            format!("The core can't be faster at stock voltage: {text}.")
                        } else {
                            format!(
                                "The {} stops below {}: there the card ran at more voltage than at stock ({text}).",
                                walk.setting.label(),
                                search::value_text(walk.setting, v).trim_start_matches(walk.setting.label()).trim()
                            )
                        };
                        r.note(said.clone());
                        self.rec.volt_stop = Some(said);
                        self.save();
                    }
                    Went::Limit(text, failed) => {
                        self.tried(r, walk.setting, v, &label, false, Some(text.clone()));
                        return Err(self.over_limit(&text, failed));
                    }
                    Went::Fault { why, before } => {
                        w.failed();
                        self.failed(&t, Some(walk.setting), &why, true);
                        self.tried(r, walk.setting, v, &label, false, Some(why.clone()));
                        // What held before a hang or a reset is closer to the
                        // edge than it looked: one fine step further back at
                        // least, nothing near the value that hung, and only
                        // after a confirmation.
                        let mut p = current.clone();
                        p.insert(walk.setting, if memory { w.back_from(fastest, 1.0) } else { w.result_after_fault() });
                        self.partial = self.clear_of_failed(p).filter(|p| !same(p, &fixed));
                        return Err(self.fault_end(why, before));
                    }
                    Went::Upset { why, fault } => {
                        if fault {
                            self.failed(&t, Some(walk.setting), &why, true);
                        }
                        return Err(self.upset_end(why, fault));
                    }
                    Went::Stop(why) | Went::Pins(why) => return Err(self.cut(why)),
                }
            }
            // Nothing failed: the card's edge wasn't found.
            if let Some(end) = w.no_edge() {
                let (at, place) = match end {
                    NoEdge::Floor(v) => (v, format!("where its voltage was {:.0} % below stock's", self.undervolt().unwrap_or(search::UNDERVOLT_FLOOR) * 100.0)),
                    NoEdge::Bound(v) if (walk.range.max - v) * walk.dir > 0.5 || (walk.range.min - v) * walk.dir > 0.5 => (v, "as far as this search goes".into()),
                    NoEdge::Bound(v) => (v, "the end of the driver's range".into()),
                };
                self.remark(
                    r,
                    format!(
                        "The search stopped at {}, {place}, with nothing failed: this card's edge wasn't found, so the result stays well short of that value.",
                        search::value_text(walk.setting, at)
                    ),
                );
            }
            if !memory && let Some(v) = w.capped() {
                self.remark(
                    r,
                    format!(
                        "The short checks passed up to {}, but a game runs for hours: the result uses at most {:.0} % less voltage than stock.",
                        search::value_text(walk.setting, v),
                        search::UNDERVOLT_USUAL * 100.0
                    ),
                );
            }
            current.insert(walk.setting, if memory { w.back_from(fastest, 0.0) } else { w.result() });
        }
        // "Efficient" and "Balanced" on NVIDIA: the limit alone is no
        // undervolt. Without a balance to follow, values that are stock in
        // everything but the limit (no step held, or the one that did is
        // within the margin of stock) are nothing found.
        if same(&current, &fixed) && plan.balance.is_none() {
            self.partial = None;
            return Ok(self.job.stock.state());
        }
        if let Some(walk) = &plan.balance {
            let start = current.get(&walk.setting).copied().unwrap_or(walk.range.stock);
            let mut b = Balancer::new(walk.clone(), start, base.loads());
            while let Some(v) = b.candidate() {
                let mut t = current.clone();
                t.insert(walk.setting, v);
                let label = search::state_text(&self.job.stock, &t);
                if let Some(why) = self.failed_before(&t) {
                    b.failed();
                    self.tried(r, walk.setting, v, &label, false, Some(why));
                    continue;
                }
                self.set_stage(r, "balance", format!("Measuring the work per watt at {}", search::value_text(walk.setting, v)));
                self.set(&t).map_err(|e| self.cut_with(e))?;
                match self.steps(r, GroupKind::Try, &search::check_steps(Check::Balance, self.job.pace, self.job.length), &label) {
                    Went::Held(ms) => {
                        b.measured(Measure::of(&ms).loads());
                        self.tried(r, walk.setting, v, &label, true, None);
                    }
                    // The whole set failed, not the lowered clock: what asks
                    // too much of the card is the value under it, which goes
                    // one step back for the confirmation.
                    Went::Wrong(kind, why) => {
                        b.failed();
                        self.failed(&t, None, &why, false);
                        self.tried(r, walk.setting, v, &label, false, Some(why));
                        if let Some((s, back)) = search::back_off(&self.job.stock, &t, kind == StepKind::Memory) {
                            current.insert(s, back);
                        }
                    }
                    Went::Voltage(text, failed) => {
                        b.failed();
                        self.tried(r, walk.setting, v, &label, false, Some(format!("the voltage went above stock: {text}")));
                        return Err(self.over_voltage(&text, failed));
                    }
                    Went::Limit(text, failed) => {
                        self.tried(r, walk.setting, v, &label, false, Some(text.clone()));
                        return Err(self.over_limit(&text, failed));
                    }
                    Went::Fault { why, before } => {
                        b.failed();
                        self.failed(&t, None, &why, true);
                        self.tried(r, walk.setting, v, &label, false, Some(why.clone()));
                        // As after a walk's fault: a step back at least,
                        // nothing near what hung, unconfirmed.
                        self.partial = search::back_off(&self.job.stock, &current, false).and_then(|(s, back)| {
                            let mut p = current.clone();
                            p.insert(s, back);
                            self.clear_of_failed(p)
                        });
                        return Err(self.fault_end(why, before));
                    }
                    Went::Upset { why, fault } => {
                        if fault {
                            self.failed(&t, None, &why, true);
                        }
                        return Err(self.upset_end(why, fault));
                    }
                    Went::Stop(why) | Went::Pins(why) => return Err(self.cut(why)),
                }
            }
            current.insert(walk.setting, b.result());
            self.partial = Some(current.clone());
        }
        Ok(current)
    }

    /// A guard stop with what held so far.
    fn cut_with(&self, e: End) -> End {
        if self.partial.is_some() { End { state: TuneState::Unconfirmed, why: e.why } } else { e }
    }

    /// The confirmation over the whole curve, then the result's measurement; a
    /// wrong result backs the value that asks too much off and starts it
    /// again, each time further back ([`search::confirm_back`]: 1, 2, 4, 8
    /// fine steps). [`search::CONFIRM_TRIES`] failures end the search with no
    /// result: the values tried are in its reason and in the failed values.
    fn confirm(&mut self, r: &mut Runner, mut values: State) -> Result<(State, Measure), End> {
        let stock = self.job.stock.state();
        let mut failures: Vec<String> = Vec::new();
        for _ in 0..search::CONFIRM_TRIES {
            let words = search::state_text(&self.job.stock, &values);
            let label = format!("{words} (confirmation)");
            if let Some(why) = self.failed_before(&values) {
                self.partial = None;
                return Err(End::failed(format!("{words} {why}: it isn't tried again")));
            }
            self.set_stage(r, "confirm", format!("Confirming {words}"));
            self.partial = Some(values.clone());
            self.set(&values).map_err(|e| self.cut_with(e))?;
            let memory = values.get(&Setting::MemOffset).zip(stock.get(&Setting::MemOffset)).is_some_and(|(a, b)| (a - b).abs() > 1e-9);
            let t0 = std::time::Instant::now();
            let went = match self.steps(r, GroupKind::Confirm, &search::confirm_steps(self.job.pace, self.job.length), &label) {
                Went::Held(_) => self.steps(r, GroupKind::Result, &search::measure_steps(self.job.pace, memory), &label),
                other => other,
            };
            match went {
                Went::Held(ms) => {
                    self.rec.tested_s = Some(t0.elapsed().as_secs() as u32);
                    return Ok((values, self.measure(&ms)));
                }
                Went::Wrong(kind, why) => {
                    failures.push(format!("{words}: {why}"));
                    // Further back with each failure: 1, 2, 4, 8 fine steps.
                    let memory = kind == StepKind::Memory;
                    // A jump that would land on stock is shortened: the
                    // values between aren't given up untried.
                    let mut steps = search::confirm_back(failures.len());
                    let back = loop {
                        let back = search::back_steps(&self.job.stock, &values, memory, steps);
                        let at_stock = back.is_some_and(|(s, v)| stock.get(&s).is_some_and(|at| (at - v).abs() < 1e-9));
                        if steps == 1 || !at_stock {
                            break back;
                        }
                        steps /= 2;
                    };
                    let Some((s, back)) = back else {
                        self.failed(&values, None, &why, false);
                        self.partial = None;
                        return Err(End::failed(format!("the confirmation failed: {why}")));
                    };
                    // The value backed off is the one that failed, with the others as they are.
                    self.failed(&values, Some(s), &why, false);
                    self.tried(r, s, values[&s], &label, false, Some(why));
                    values.insert(s, back);
                    // Back at stock; for "Efficient" also stock under its
                    // clock limit alone, which is no undervolt.
                    let full = self.job.stock.complete(&values);
                    let limit_only = self.job.goal == Goal::Efficient
                        && full.iter().all(|(k, v)| *k == Setting::CoreClockMax || stock.get(k).is_none_or(|at| (at - v).abs() < 1e-9));
                    if limit_only || same(&full, &stock) {
                        self.partial = None;
                        return Err(End { state: TuneState::Nothing, why: "Neither the value found nor the ones below it passed the confirmation: this card stays at stock.".into() });
                    }
                }
                Went::Voltage(text, failed) => return Err(self.over_voltage(&text, failed)),
                Went::Limit(text, failed) => return Err(self.over_limit(&text, failed)),
                // These values hung the card or came with a driver fault: no result.
                Went::Fault { why, .. } => {
                    self.failed(&values, None, &why, true);
                    return Err(self.fault_end(why, true));
                }
                Went::Upset { why, fault } => {
                    if fault {
                        self.failed(&values, None, &why, true);
                    }
                    return Err(self.upset_end(why, fault));
                }
                Went::Stop(why) | Went::Pins(why) => return Err(self.cut(why)),
            }
        }
        // Nothing passed: the values that failed are no result, and the next
        // one back was never tried.
        self.partial = None;
        Err(End::failed(format!(
            "the confirmation failed {} times, each further back ({}): no result",
            failures.len(),
            failures.join("; ")
        )))
    }
}
