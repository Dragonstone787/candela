//! The automatic tuning of the "GPU stability test" module (its stage 2): for one
//! card and one goal it searches the values step by step, checks each with the
//! stability test's own game-like steps and self-checking load, confirms the
//! result over the whole curve, measures the gain against stock, and puts stock
//! back. The result goes on the card only when the user applies it on the
//! Performance page, through the GPU page's change on trial ("Keep these
//! values?").
//!
//! - **Goals** ([`candela_gpu::guard::Goal`]): "Efficient" (the same clocks at
//!   lower voltage), "Balanced" (the most work per watt), "Faster" (the highest
//!   stable clocks at stock voltage). [`search`] has what each moves, by vendor.
//! - **Every write goes through the guard**: the session writes only with
//!   [`candela_gpu::Service::guarded_set`], which checks every rule of
//!   [`candela_gpu::guard`] before it writes and reads the card back after. The
//!   card is held while the tuning runs, so nothing else changes it meanwhile.
//! - **Crash safety**: before every write the values about to go on the card are
//!   written to `<config dir>/gpu-test/tuning-active.json` with the stock values;
//!   the file goes once stock is back. Found at the next start, stock is put back
//!   before anything else and "Apply at start" skips this once ([`recover`],
//!   [`skip_apply`]); when the card isn't listed any more the file goes too,
//!   so one card taken out doesn't skip every later start. The search's run is a stability test run too, so the step
//!   that ran is counted unstable after a crash. A panic in the search puts
//!   stock back as any other end; stock that can't be put back keeps the card
//!   held while it is tried again, and leaves a note on the GPU page.
//! - **Events during a search** ([`upset`]): a driver reset, a lost card, the
//!   PC waking from sleep or demo mode switched stop the search at once; stock
//!   goes back (offsets first, the NVIDIA clock limit last), and values that
//!   hung the card or came before a driver fault are never offered.
//! - **Results** are kept in `<config dir>/gpu-test/tunes/<id>.json` (the demo:
//!   in memory), with the driver version and the card they were found with
//!   ([`candela_gpu::MadeWith`]). A crash in normal use while a result is
//!   applied leads to a proposal to lower only the value that needs it
//!   ([`learn`]), applied the same way, never by itself.
//! - **Failed values** ([`failed`]): values that hung the card, lost it, came
//!   with a driver fault or gave wrong results are kept per card and driver
//!   version across searches, with what else was on the card (a clock limit,
//!   say); no search tries them, or values that ask as much of the card,
//!   again, and no result, proposal or confirmation holds them.
//! - **NVIDIA's clock limit is checked as measured**: while a search has one
//!   set, a core clock above it under load, twice in a row, puts stock back
//!   and ends the search with nothing offered ([`session`]).
//! - **Another tool's tuning**: before a search measures stock, the card's
//!   values are read; offsets that aren't stock and that Candela didn't set
//!   (MSI Afterburner, GPU Tweak, a vendor app) stop the start with a note,
//!   unless the user asks for stock first (`reset_first`). A voltage-frequency
//!   curve another tool or NVIDIA's scanner changed can't be read here
//!   (description 11.2 of the safety survey): the page says to reset it there.
//! - **A real game** ([`game`]): where Quake II RTX is installed, the search can
//!   end with a stretch of play the readings and the crash watcher record.
//! - Nothing runs while the module isn't installed; every route answers this PC
//!   only. `--demo` searches on the demo card with a simulated load
//!   (`gpu_test::demo`), which follows the values the tuning writes to the demo
//!   GPU in memory.
//!
//! Routes (see docs/develop/api/gpu-automatic-tuning.md): `GET /api/gpu-tune`,
//! `POST /api/gpu-tune/start|stop`, `GET /api/gpu-tune/results`,
//! `GET|DELETE /api/gpu-tune/results/{id}`,
//! `POST /api/gpu-tune/results/{id}/dismiss`, `DELETE /api/gpu-tune/failed/{card}`,
//! `POST /api/gpu-tune/start-note/dismiss`.

pub mod failed;
pub mod game;
pub mod learn;
pub mod search;
mod session;
#[cfg(test)]
mod sim_tests;

use crate::gpu_test::{self, cards, control, demo};
use crate::state::{AppState, lock};
use crate::web::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc};
use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use candela_gpu::guard::{self, Goal, Stock, VoltCeiling};
use candela_gpu::{GpuReading, Setting};
use candela_gputest::journal::Why;
use candela_gputest::logs::Vendor as CardVendor;
use search::{Gain, Measure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The tuning's crash journal, in the module's folder.
pub const ACTIVE_FILE: &str = "tuning-active.json";
/// A game step runs at most this long, minutes.
pub const MAX_GAME_MINUTES: u32 = 30;
/// Why Intel cards aren't tuned (description 2.6, 11).
pub const INTEL_WHY: &str = "Intel cards aren't tuned: Intel's documented tuning interface needs an overclocking waiver the user accepts in Intel's own software, and Linux offers no voltage control for them";

/// The goals in words for the page.
pub fn goal_about(g: Goal) -> &'static str {
    match g {
        Goal::Efficient => "The same clocks at lower voltage: the same speed for less power and heat.",
        Goal::Balanced => "The most work per watt: a lower top clock where that saves much more power than it costs speed.",
        Goal::Faster => "The highest core and memory clocks that pass the tests at the card's stock voltage.",
    }
}

/// The rules every write passes, for the page (see [`candela_gpu::guard`]).
pub const RULES: [&str; 6] = [
    "Never more voltage than stock: no voltage setting above it, and where the card reports its voltage, no reading above the highest it used at stock (stock goes back at once); power, current and temperature limits, fans and firmware are never touched.",
    "Clocks only within the range the driver reports; \"Efficient\" and \"Balanced\" never above the card's stock top clock.",
    "Every value is read back after it is written; a value the card doesn't hold puts stock back and stops.",
    "Readings that make no sense, a card that gets too hot or goes away, or a stop put stock back and end the search.",
    "Nothing is saved on the card: the result goes on it only when you apply it and keep it.",
    "After a crash during the search Candela starts on stock values.",
];

/// How the voltage is held at stock on a card, for the page: by vendor and
/// whether the card reports its core voltage (NVML has no voltage read, so
/// NVIDIA's is read only through NVAPI on Windows; AMD's through hwmon
/// `in0_input` on Linux and ADLX on Windows).
pub fn voltage_note(vendor: candela_gpu::Vendor, readable: bool) -> &'static str {
    use candela_gpu::Vendor;
    match (vendor, readable) {
        (Vendor::Nvidia, false) => "This card's voltage can't be read; the clock offsets Candela uses don't change voltages: the offset moves the clocks along the card's own voltage curve and the clock limit only caps them, so the voltage stays within the curve's stock top.",
        (Vendor::Nvidia, true) => "The clock offsets Candela uses don't change voltages: the offset moves the clocks along the card's own voltage curve and the clock limit only caps them. During a search and a test every reading is also held against the highest voltage the card used at stock.",
        (Vendor::Amd, true) => "Every reading during a search, a test and while values found here are applied is held against the highest voltage the card used at stock: above it, stock goes back.",
        (Vendor::Amd, false) => "This card's voltage can't be read, so Candela can't hold it against stock: \"Faster\" raises the memory clock only, because on AMD cards the firmware picks a higher voltage for a higher core clock.",
    }
}

/// Whether values found by the automatic tuning are on a card, and which
/// search found them: `values` (the card's tuned values, as `PUT
/// /api/gpu/{id}` fields) each at stock or between stock and that search's
/// result (a proposal lowered from it counts), one at least not at stock. The
/// newest such search with a measured ceiling ([`TuneRecord::ceiling`]).
pub fn covering<'a>(records: &'a [TuneRecord], card: &str, values: &candela_gpu::Values) -> Option<&'a TuneRecord> {
    records.iter().filter(|r| r.card_id == card && r.ceiling.is_some()).find(|r| {
        let Some(result) = &r.result else { return false };
        let mut any = false;
        for s in guard::TUNABLE {
            let Some(v) = values.get(candela_gpu::field(s, s.unit())) else { continue };
            let Some(l) = r.stock.limits.get(&s) else { return false };
            // NVIDIA's clock limit at or above the stock top is no limit,
            // whatever offset moved the top it was read at (2190 MHz at +60 on
            // a card whose stock top is 2130).
            let no_limit = s == Setting::CoreClockMax && r.stock.vendor == candela_gpu::Vendor::Nvidia && v >= l.max - 0.5;
            if (v - l.stock).abs() < 0.5 || no_limit {
                continue;
            }
            let found = result.get(&s).copied().unwrap_or(l.stock) - l.stock;
            let now = v - l.stock;
            if now * found <= 0.0 || now.abs() > found.abs() + 0.5 {
                return false;
            }
            any = true;
        }
        any
    })
}

/// How a search ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TuneState {
    Running,
    /// A result that held through the confirmation and gains something.
    Found,
    /// Nothing better than stock held, or the result gains nothing measurable.
    Nothing,
    /// A value held during the search, but its confirmation didn't finish
    /// (the search was stopped or cut short; a confirmation that failed is
    /// [`TuneState::Failed`], with no result).
    Unconfirmed,
    /// The search couldn't run, the card failed at stock, or nothing passed
    /// the confirmation.
    Failed,
    Stopped,
}

/// One value tried.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tried {
    pub setting: Setting,
    pub value: f64,
    /// All the values on the card then, in words.
    pub values: String,
    pub held: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// A search and what it found.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TuneRecord {
    /// The stability test run that holds its steps.
    pub id: String,
    pub card_id: String,
    pub card_name: String,
    pub goal: Goal,
    pub started_ms: i64,
    #[serde(default)]
    pub ended_ms: Option<i64>,
    pub state: TuneState,
    #[serde(default)]
    pub reason: Option<String>,
    /// Why it ended early, where a page must know it by a code (`pin_current`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<Why>,
    /// The card's stock values and the driver's ranges, as read first.
    pub stock: Stock,
    #[serde(default)]
    pub baseline: Option<Measure>,
    #[serde(default)]
    pub tuned: Option<Measure>,
    #[serde(default)]
    pub gain: Option<Gain>,
    /// The values found (all tunable values, stock ones included).
    #[serde(default)]
    pub result: Option<guard::State>,
    /// They held through the confirmation.
    #[serde(default)]
    pub confirmed: bool,
    #[serde(default)]
    pub tried: Vec<Tried>,
    /// A real game ran with the result: minutes.
    #[serde(default)]
    pub game_minutes: Option<u32>,
    /// Crash records already answered (lowered or dismissed).
    #[serde(default)]
    pub handled_crashes: Vec<String>,
    /// Candela or the PC stopped during the search with these values on the card.
    #[serde(default)]
    pub crashed_at: Option<guard::State>,
    /// What the card used at stock, measured first: the ceiling of every
    /// reading while tuned values are on it (during the search, a test, and
    /// while the result is applied). `None`: the card's voltage isn't read.
    #[serde(default)]
    pub ceiling: Option<VoltCeiling>,
    /// A reading above it stopped the search, or the part of it that raised
    /// that value: why, with the numbers.
    #[serde(default)]
    pub volt_stop: Option<String>,
    /// How the voltage was checked, in words.
    #[serde(default)]
    pub voltage_note: Option<String>,
    /// Which heat stops could fire (the readings the card gives), in words.
    #[serde(default)]
    pub heat_note: Option<String>,
    /// The driver version and the card the search ran with (`None`: a record
    /// from before Candela noted them).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub made: Option<candela_gpu::MadeWith>,
    /// How long each value was checked (records from before lengths: standard).
    #[serde(default)]
    pub length: search::Length,
    /// Stock measured again after the result: the gain is the result against
    /// the mean of this and `baseline`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baseline_after: Option<Measure>,
    /// What the search has to say about its result, in sentences: a walk that
    /// ended at its own bound, stock that couldn't be measured again, the
    /// saved values it left off the card.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// Candela's own values that were on the card when the search started
    /// (as `PUT /api/gpu/{id}` fields): the search left the card at stock.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_at_start: Option<BTreeMap<String, f64>>,
    /// How long the confirmation the result passed ran, s.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tested_s: Option<u32>,
}

/// A time of tests in words: "12 minutes", "40 seconds".
pub fn tested_text(seconds: u32) -> String {
    match seconds {
        0..=89 => format!("{seconds} seconds"),
        s => format!("{} minutes", (f64::from(s) / 60.0).round()),
    }
}

impl TuneRecord {
    /// The fields of `PUT /api/gpu/{id}` that put the result on the card.
    pub fn apply(&self) -> BTreeMap<String, f64> {
        self.result.as_ref().map(|s| apply_fields(&self.stock, s)).unwrap_or_default()
    }
}

/// Values as the fields of `PUT /api/gpu/{id}`. NVIDIA's "no limit" (the
/// guard's stock top, [`guard::Guard::no_limit`]) goes as the explicit
/// [`candela_gpu::NO_LIMIT`] (JSON `null`): a number there is a limit at that
/// clock, which under a positive offset caps the card below its top.
pub fn apply_fields(stock: &Stock, s: &guard::State) -> BTreeMap<String, f64> {
    let guard = guard::Guard::new(Goal::Efficient, stock.clone());
    s.iter()
        .map(|(k, v)| {
            let v = if guard.no_limit(*k, *v) { candela_gpu::NO_LIMIT } else { *v };
            (candela_gpu::field(*k, k.unit()).to_string(), v)
        })
        .collect()
}

/// What the crash journal holds while a search writes.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Active {
    pub record_id: String,
    pub card_id: String,
    pub goal: Goal,
    pub stock: Stock,
    /// The values about to be (or last) put on the card.
    pub now: guard::State,
    pub at_ms: i64,
}

/// The service's part in the shared state.
#[derive(Default)]
pub struct TuneService {
    /// The demo's records.
    demo_records: Mutex<Vec<TuneRecord>>,
    /// The demo's crash journal.
    demo_active: Mutex<Option<Active>>,
    /// What the start found of a search a crash ended, for the page.
    start_note: Mutex<Option<String>>,
    /// A crash journal was found at this start: "Apply at start" skips once.
    crashed: AtomicBool,
    /// An event the running search must stop at ([`upset`]).
    upset: Mutex<Option<Upset>>,
    /// The card a search runs on, from its first step to stock back.
    searching: Mutex<Option<String>>,
    /// The demo's failed values.
    demo_failed: Mutex<Vec<failed::Failed>>,
    /// A search in simulated time runs the real steps, demo or not.
    #[cfg(test)]
    real_pace: AtomicBool,
}

impl TuneService {
    /// The demo's steps are short.
    fn pace(&self, demo: bool) -> search::Pace {
        #[cfg(test)]
        if self.real_pace.load(Ordering::Relaxed) {
            return search::Pace::Real;
        }
        if demo { search::Pace::Demo } else { search::Pace::Real }
    }
}

/// An event that stops the running search: a driver reset, a lost card, a
/// wake from sleep, demo mode switched.
#[derive(Clone, Debug, PartialEq)]
pub struct Upset {
    /// The card it names; `None`: every card.
    pub card: Option<String>,
    pub why: String,
    /// The driver failed (a reset, a lost card): the values on the card may
    /// have caused it, so they are never offered. A wake isn't one.
    pub fault: bool,
}

/// An event for the running search, if one runs on that card: it stops at
/// its next reading, puts stock back offset first, and the values on the card
/// don't count as stable. After a reset or a wake NVIDIA's clock limit may be
/// gone while the offset stays (gpu-undervolt-interfaces 8.4), which no
/// reading shows.
pub fn upset(s: &AppState, card: Option<&str>, event: &crate::gpu::stock_back::Event) {
    use crate::gpu::stock_back::Event;
    let (why, fault) = match event {
        Event::DriverReset(w) => (format!("the driver reset during the search ({w})"), true),
        Event::DeviceLost(w) => (format!("the card was lost during the search ({w})"), true),
        Event::Resumed => ("the PC slept and woke during the search".to_string(), false),
        // Not a failure of the values: a driver install, a card restarted, a
        // request for stock. A card lost on the way fails its step anyway.
        Event::DriverInstalled(w) => (format!("a driver was installed during the search ({w})"), false),
        Event::DeviceRestarted(w) => (format!("the card went away and came back during the search ({w})"), false),
        Event::Emergency => ("you asked for stock (GPU to stock)".to_string(), false),
        Event::Start { .. } | Event::VoltageAbove(_) => return,
    };
    let Some(running) = lock(&s.gpu_tune.searching).clone() else { return };
    if card.is_some_and(|c| c != running) {
        return;
    }
    tracing::warn!("GPU tuning on {running}: {why}: the search stops");
    let mut u = lock(&s.gpu_tune.upset);
    // A fault isn't overwritten by a wake.
    if u.as_ref().is_none_or(|old| !old.fault || fault) {
        *u = Some(Upset { card: card.map(str::to_string), why, fault });
    }
}

/// The search to confirm again on the Performance page when `values` were
/// made with another driver ("Re-run the confirmation"): the newest result on
/// card `id` that holds them, while the module is installed.
pub fn confirm_offer(s: &AppState, id: &str, values: &candela_gpu::Values) -> Option<crate::gpu::stock_back::ConfirmOffer> {
    if !gpu_test::enabled(&lock(&s.config)) {
        return None;
    }
    let records = TuneStore::of(s).all(&s.gpu_tune);
    let r = covering(&records, id, values)?;
    Some(crate::gpu::stock_back::ConfirmOffer { record_id: r.id.clone(), goal: r.goal.id().into() })
}

/// Values on a card that aren't stock and that Candela didn't set (`ours`:
/// what Candela has on the card, as `PUT /api/gpu/{id}` fields), in words:
/// another tool's lasting tuning. A clock limit the driver can't report isn't
/// read; neither is a voltage-frequency curve.
pub fn foreign(g: &GpuReading, stock: &Stock, ours: Option<&candela_gpu::Values>) -> Option<String> {
    let now = guard::Guard::new(Goal::Efficient, stock.clone()).state_of(g);
    let parts: Vec<String> = stock
        .limits
        .iter()
        .filter(|(_, l)| !l.unreported)
        .filter_map(|(k, l)| {
            let v = *now.get(k)?;
            let set = ours.and_then(|o| o.get(candela_gpu::field(*k, k.unit())));
            ((v - l.stock).abs() >= 0.5 && set.is_none_or(|x| (x - v).abs() >= 0.5)).then(|| search::value_text(*k, v))
        })
        .collect();
    (!parts.is_empty()).then(|| parts.join(", "))
}

/// Why the search doesn't start while another tool's values are on the card.
pub fn foreign_words(name: &str, values: &str) -> String {
    format!(
        "{name} has values Candela didn't set ({values}): another tuning tool (MSI Afterburner, ASUS GPU Tweak, the vendor's app) may keep them. A search measures the card at stock first, so reset them in that tool and switch its \"apply at start\" off, or let Candela put stock first."
    )
}

/// What can't be checked before a search, for the page.
pub const CURVE_NOTE: &str = "Candela can't read a voltage-frequency curve another tool changed (an NVIDIA scanner result, a curve editor): if you used one, reset it there before a search.";

/// The event for the search on `card`, if one came in.
pub(crate) fn take_upset(s: &AppState, card: &str) -> Option<Upset> {
    let mut u = lock(&s.gpu_tune.upset);
    if u.as_ref().is_some_and(|x| x.card.as_deref().is_none_or(|c| c == card)) {
        return u.take();
    }
    None
}

impl TuneService {
    pub fn new() -> Self {
        Self::default()
    }
}

fn is_demo(s: &AppState) -> bool {
    s.overrides.demo(&lock(&s.config))
}

/// Where records and the crash journal go: files, or the demo's memory.
#[derive(Clone)]
pub enum TuneStore {
    Disk(PathBuf),
    Demo,
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.chars().all(|c| c.is_ascii_digit() || c == '-')
}

fn write_json(path: &std::path::Path, value: &impl Serialize) -> Result<(), String> {
    let text = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    candela_games::files::write(path, &text).map_err(|e| format!("{}: {e}", path.display()))
}

impl TuneStore {
    pub fn of(s: &AppState) -> TuneStore {
        if is_demo(s) { TuneStore::Demo } else { TuneStore::Disk(gpu_test::dir(s)) }
    }

    pub fn save(&self, svc: &TuneService, r: &TuneRecord) -> Result<(), String> {
        match self {
            TuneStore::Disk(d) => write_json(&d.join("tunes").join(format!("{}.json", r.id)), r),
            TuneStore::Demo => {
                let mut list = lock(&svc.demo_records);
                match list.iter_mut().find(|x| x.id == r.id) {
                    Some(x) => *x = r.clone(),
                    None => list.push(r.clone()),
                }
                Ok(())
            }
        }
    }

    /// Every record, newest first.
    pub fn all(&self, svc: &TuneService) -> Vec<TuneRecord> {
        let mut v: Vec<TuneRecord> = match self {
            TuneStore::Disk(d) => {
                let Ok(rd) = std::fs::read_dir(d.join("tunes")) else { return Vec::new() };
                rd.flatten()
                    .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
                    .filter_map(|e| std::fs::read(e.path()).ok())
                    .filter_map(|b| serde_json::from_slice(&b).ok())
                    .collect()
            }
            TuneStore::Demo => lock(&svc.demo_records).clone(),
        };
        v.sort_by_key(|r| std::cmp::Reverse(r.started_ms));
        v
    }

    pub fn get(&self, svc: &TuneService, id: &str) -> Option<TuneRecord> {
        if !valid_id(id) {
            return None;
        }
        self.all(svc).into_iter().find(|r| r.id == id)
    }

    pub fn delete(&self, svc: &TuneService, id: &str) -> bool {
        if !valid_id(id) {
            return false;
        }
        match self {
            TuneStore::Disk(d) => candela_games::files::remove(&d.join("tunes").join(format!("{id}.json"))).is_ok(),
            TuneStore::Demo => {
                let mut list = lock(&svc.demo_records);
                let n = list.len();
                list.retain(|r| r.id != id);
                n != list.len()
            }
        }
    }

    /// Notes what is about to go on the card, before it is written.
    pub fn write_active(&self, svc: &TuneService, a: &Active) -> Result<(), String> {
        match self {
            TuneStore::Disk(d) => write_json(&d.join(ACTIVE_FILE), a),
            TuneStore::Demo => {
                *lock(&svc.demo_active) = Some(a.clone());
                Ok(())
            }
        }
    }

    pub fn read_active(&self, svc: &TuneService) -> Option<Active> {
        match self {
            TuneStore::Disk(d) => serde_json::from_slice(&std::fs::read(d.join(ACTIVE_FILE)).ok()?).ok(),
            TuneStore::Demo => lock(&svc.demo_active).clone(),
        }
    }

    /// Stock is back: the journal goes.
    pub fn clear_active(&self, svc: &TuneService) {
        match self {
            TuneStore::Disk(d) => match candela_games::files::remove(&d.join(ACTIVE_FILE)) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => tracing::warn!("GPU tuning: can't remove {}: {e}", d.join(ACTIVE_FILE).display()),
            },
            TuneStore::Demo => *lock(&svc.demo_active) = None,
        }
    }
}

/// After a start, before "Apply at start": a crash journal left by a search
/// means Candela or the PC went down while it wrote. Stock goes back on the card
/// (on a thread of its own: the drivers may take a moment), the search's record
/// says so, and "Apply at start" skips this once. A card that isn't listed
/// after every try (taken out, its driver gone) has nothing to put back: its
/// values stay noted as failed, and the journal goes, so later starts apply
/// saved values as usual. The page's note says what happened, and can be
/// dismissed.
pub fn recover(s: &std::sync::Arc<AppState>) {
    let store = TuneStore::of(s);
    let Some(active) = store.read_active(&s.gpu_tune) else { return };
    s.gpu_tune.crashed.store(true, Ordering::SeqCst);
    let values = search::state_text(&active.stock, &active.now);
    let what = format!(
        "The last automatic tuning of {} didn't end (Candela or the PC stopped with {values} on the card)",
        active.card_id
    );
    let note = format!("{what}: Candela is putting the stock values back and didn't apply saved values at this start.");
    tracing::warn!("GPU tuning: {note}");
    *lock(&s.gpu_tune.start_note) = Some(note);
    if let Some(mut rec) = store.get(&s.gpu_tune, &active.record_id)
        && rec.state == TuneState::Running
    {
        rec.state = TuneState::Stopped;
        rec.ended_ms = Some(cards::now_ms());
        rec.reason = Some(format!("Candela or the PC stopped during the search with {values} on the card"));
        rec.crashed_at = Some(active.now.clone());
        let _ = store.save(&s.gpu_tune, &rec);
        // The PC (or the driver under it) may have gone down with them: never again.
        let (failed, with) = failed::entry(&active.stock, &active.now, None);
        failed::add(
            &store,
            &s.gpu_tune,
            failed::Failed {
                card_id: active.card_id.clone(),
                driver: rec.made.as_ref().and_then(|m| m.driver.clone()),
                values: failed,
                with: Some(with),
                text: values.clone(),
                why: "Candela or the PC stopped with them on the card".into(),
                hung: Some(true),
                at_ms: cards::now_ms(),
                record_id: rec.id.clone(),
            },
        );
    }
    let st = std::sync::Arc::clone(s);
    let spawned = std::thread::Builder::new().name("gpu-tune-recover".into()).spawn(move || {
        let g = guard::Guard::new(active.goal, active.stock.clone());
        // Tried again while the card is held (the stock-back of "Apply at
        // start" may hold it a moment) or the driver isn't back yet.
        let mut done = Err("not tried".to_string());
        let mut listed = true;
        for wait in RECOVER_TRIES {
            if !wait.is_zero() {
                std::thread::sleep(wait);
            }
            if st.shutdown.load(Ordering::SeqCst) {
                return;
            }
            let ctx = crate::gpu::context(&st);
            let held = st.gpu.hold(&active.card_id, ctx);
            listed = !matches!(held, Err(candela_gpu::Error::NotFound(_)));
            done = held.map_err(|e| e.to_string()).and_then(|hold| st.gpu.guarded_restore(&hold, ctx, &g).map(|_| ()));
            if done.is_ok() {
                break;
            }
            tracing::warn!("GPU tuning: stock couldn't be put back on {} yet: {}", active.card_id, done.as_ref().err().map_or("", |e| e.as_str()));
        }
        let note = match done {
            Ok(()) => {
                tracing::info!("GPU tuning: stock is back on {}", active.card_id);
                TuneStore::of(&st).clear_active(&st.gpu_tune);
                format!("{what}: Candela put the stock values back and didn't apply saved values at this start. They are applied again at the next start.")
            }
            // Nothing to put back, now or at any later start.
            Err(_) if !listed => {
                tracing::warn!("GPU tuning: {} isn't listed any more: its crash journal is dropped", active.card_id);
                TuneStore::of(&st).clear_active(&st.gpu_tune);
                format!("{what}. That card isn't listed any more, so there was nothing to put back. Saved values weren't applied at this start; they are applied again at the next start.")
            }
            // The journal stays: the next start tries again.
            Err(e) => {
                tracing::error!("GPU tuning: stock couldn't be put back on {}: {e}", active.card_id);
                format!("{what}, and the stock values couldn't be put back ({e}): reset the card on the Performance page. Saved values weren't applied at this start, and Candela tries stock again at the next start.")
            }
        };
        *lock(&st.gpu_tune.start_note) = Some(note);
    });
    if let Err(e) = spawned {
        tracing::error!("GPU tuning: the recovery couldn't start: {e}");
    }
}

/// The waits before each try of [`recover`].
#[cfg(not(test))]
const RECOVER_TRIES: [Duration; 6] = [
    Duration::ZERO,
    Duration::from_secs(1),
    Duration::from_secs(3),
    Duration::from_secs(10),
    Duration::from_secs(30),
    Duration::from_secs(60),
];
#[cfg(test)]
const RECOVER_TRIES: [Duration; 4] =
    [Duration::ZERO, Duration::from_millis(30), Duration::from_millis(100), Duration::from_millis(300)];

/// Why "Apply at start" skips this start: a search ended in a crash.
pub fn skip_apply(s: &AppState) -> Option<&'static str> {
    s.gpu_tune.crashed.load(Ordering::SeqCst).then_some(
        "the last automatic tuning didn't end (Candela or the PC stopped while it ran), so Candela started on stock values; your values are applied again at the next start",
    )
}

/// The tuning's run, if the stability test's run is one: its card.
pub(crate) fn running_tune(s: &AppState) -> Option<String> {
    let g = lock(&s.gpu_test.run);
    let h = g.as_ref().filter(|h| !h.done())?;
    lock(&h.live).tune.is_some().then(|| h.card_id.clone())
}

/// On shutdown: a running search stops and puts stock back; waited for a
/// bounded time.
pub fn shutdown(s: &AppState) {
    if running_tune(s).is_none() {
        return;
    }
    control::stop(&s.gpu_test);
    let until = Instant::now() + Duration::from_secs(30);
    while Instant::now() < until && running_tune(s).is_some() {
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Whether a card can be tuned, and if so its reading and stock.
fn tunable(s: &std::sync::Arc<AppState>, card: &cards::Card, readings: &[GpuReading], devices: &Result<Vec<candela_gputest::matching::VkDevice>, String>) -> Result<(GpuReading, Stock), String> {
    if card.vendor == Some(CardVendor::Intel) {
        return Err(INTEL_WHY.into());
    }
    let Some(g) = readings.iter().find(|g| g.id == card.id) else {
        return Err(match card.vendor {
            Some(CardVendor::Amd) => "Candela can't change this AMD card's values here (on Linux the kernel's overdrive must be on: see the Performance page)".into(),
            _ => "Candela can't change this card's values".into(),
        });
    };
    let ctx = crate::gpu::context(s);
    candela_gpu::tuning::gpu_access(g, ctx).map_err(|u| u.reason().to_string())?;
    if is_demo(s) {
        demo::device(card)?;
    } else {
        cards::testable(card, devices)?;
    }
    let stock = Stock::of(g)?;
    Ok((g.clone(), stock))
}

/// Which goals a card can do, and why not; `voltage`: the card reports its
/// core voltage; `memory_temp`: its memory temperature. `note`: what a goal
/// leaves out on the card, and why.
fn goals_view(stock: Option<&Stock>, voltage: bool, memory_temp: bool, pace: search::Pace) -> Vec<Value> {
    [Goal::Efficient, Goal::Balanced, Goal::Faster]
        .iter()
        .map(|g| {
            // The clock under load isn't known before the search: its top for now.
            let plan = stock.map(|st| search::plan_for(*g, st, st.top_clock().or(Some(5000.0)), search::Trust { voltage, memory_temp, long: voltage }));
            let why = plan.as_ref().map(|p| p.as_ref().err().cloned());
            // Each length's time for this goal on this card, about.
            let lengths: Vec<Value> = match plan.as_ref().and_then(|p| p.as_ref().ok()) {
                Some(p) => search::Length::ALL
                    .iter()
                    .map(|l| {
                        let seconds = search::estimate(p, pace, *l);
                        json!({ "id": l.id(), "seconds": seconds, "minutes": seconds.div_ceil(60) })
                    })
                    .collect(),
                None => Vec::new(),
            };
            let note = plan.and_then(|p| p.ok()).and_then(|p| p.note);
            json!({
                "id": g.id(),
                "name": g.name(),
                "about": goal_about(*g),
                "available": matches!(why, Some(None)),
                "why_not": why.flatten(),
                "note": note,
                "lengths": lengths,
            })
        })
        .collect()
}

/// The search lengths the page offers, in words.
fn lengths_view() -> Vec<Value> {
    search::Length::ALL
        .iter()
        .map(|l| json!({ "id": l.id(), "name": l.name(), "about": l.about(), "default": *l == search::Length::default() }))
        .collect()
}

/// How a card's voltage is held at stock, for the page: whether it reports
/// it, whether it is watched while a result is applied, and in words.
fn voltage_view(card: &cards::Card, sample: Option<&candela_gputest::coverage::Sample>) -> Value {
    let vendor = match card.vendor {
        Some(CardVendor::Nvidia) => candela_gpu::Vendor::Nvidia,
        Some(CardVendor::Amd) => candela_gpu::Vendor::Amd,
        _ => return Value::Null,
    };
    let readable = cards::voltage_readable(card, sample);
    json!({
        "readable": readable,
        // While a result is applied: AMD cards only (NVIDIA's values can't
        // raise the voltage, and NVAPI read often stalls games: description 8.1).
        "watched": readable && vendor == candela_gpu::Vendor::Amd,
        "note": voltage_note(vendor, readable),
    })
}

/// A record as the page lists it.
pub fn summary(r: &TuneRecord) -> Value {
    json!({
        "id": r.id,
        "card_id": r.card_id,
        "card_name": r.card_name,
        "goal": r.goal.id(),
        "goal_name": r.goal.name(),
        "length": r.length.id(),
        "length_name": r.length.name(),
        "started_ms": r.started_ms,
        "ended_ms": r.ended_ms,
        "state": r.state,
        "reason": r.reason,
        "why": r.why,
        "confirmed": r.confirmed,
        "result": r.result.as_ref().map(|v| search::state_text(&r.stock, v)),
        "apply": r.apply(),
        "gain": r.gain,
        "game_minutes": r.game_minutes,
        "tried": r.tried.len(),
        "ceiling_mv": r.ceiling.as_ref().map(|c| c.max_mv),
        "volt_stop": r.volt_stop,
        "voltage_note": r.voltage_note,
        "heat_note": r.heat_note,
        "made_with": r.made.as_ref().map(|m| m.words()),
        "notes": r.notes,
        // "Passed 12 minutes of tests": what a confirmed result went through.
        "passed": r.tested_s.filter(|_| r.confirmed).map(|s| format!("Passed {} of tests", tested_text(s))),
    })
}

/// The driver of card `g` now, for the failed values' list.
fn driver_of(g: Option<&GpuReading>) -> Option<String> {
    g.and_then(|g| g.driver_version.clone()).filter(|d| !d.is_empty())
}

/// The run going on, or the last one: a search (with `tune`) or a test.
fn live_view(s: &AppState) -> Value {
    let g = lock(&s.gpu_test.run);
    g.as_ref().filter(|h| !lock(&h.live).bench).map(|h| serde_json::to_value(&*lock(&h.live)).unwrap_or(Value::Null)).unwrap_or(Value::Null)
}

/// Refuses other computers, and everything while the module isn't installed.
fn gate(s: &std::sync::Arc<AppState>, peer: Option<Peer>) -> Result<(), ApiError> {
    from_this_pc(peer)?;
    if !gpu_test::enabled(&lock(&s.config)) {
        return Err(ApiError::not_found("the GPU stability test module is off (Modules page)"));
    }
    gpu_test::sync(s);
    Ok(())
}

pub fn routes() -> Router<std::sync::Arc<AppState>> {
    Router::new()
        .route("/api/gpu-tune", get(status))
        .route("/api/gpu-tune/start", post(start))
        .route("/api/gpu-tune/stop", post(stop))
        .route("/api/gpu-tune/results", get(results))
        .route("/api/gpu-tune/results/{id}", get(result).delete(delete_result))
        .route("/api/gpu-tune/results/{id}/dismiss", post(dismiss))
        .route("/api/gpu-tune/failed/{card}", axum::routing::delete(clear_failed))
        .route("/api/gpu-tune/start-note/dismiss", post(dismiss_start_note))
}

/// `POST /api/gpu-tune/start-note/dismiss`: the note about a search a crash
/// ended (`start_note`) was read; it isn't shown again.
async fn dismiss_start_note(State(s): St, peer: Option<Peer>) -> ApiResult {
    gate(&s, peer)?;
    let had = lock(&s.gpu_tune.start_note).take().is_some();
    Ok(Json(json!({ "dismissed": had })))
}

/// The saved values the newest search on `card` left off it, if the card is
/// still at stock: `saved_at_start` of that search.
fn saved_left(records: &[TuneRecord], card: &str, reading: &GpuReading, stock: &Stock) -> Option<BTreeMap<String, f64>> {
    let rec = records.iter().find(|r| r.card_id == card && r.state != TuneState::Running)?;
    let saved = rec.saved_at_start.clone()?;
    let now = guard::Guard::new(Goal::Efficient, stock.clone()).state_of(reading);
    let at_stock = stock.limits.iter().filter(|(_, l)| !l.unreported).all(|(k, l)| now.get(k).is_none_or(|v| (v - l.stock).abs() < 0.5));
    at_stock.then_some(saved)
}

/// `GET /api/gpu-tune`: per card whether it can be tuned (and why not), the
/// goals, the latest result of each goal and a proposal after a crash; the game
/// step; the running search.
async fn status(State(s): St, peer: Option<Peer>) -> ApiResult {
    gate(&s, peer)?;
    let st = std::sync::Arc::clone(&s);
    let v = blocking(move || {
        let demo = is_demo(&st);
        let ctx = crate::gpu::context(&st);
        let readings = st.gpu.list(ctx).gpus;
        let list = cards::list(&st);
        let devices = if demo || list.is_empty() { Ok(Vec::new()) } else { gpu_test::vulkan_devices(&st) };
        let store = TuneStore::of(&st);
        let crashes = gpu_test::Store::of(&st).crashes(&st.gpu_test);
        let saved = lock(&st.config).gpu.saved.clone();
        adopt_kept(&st, &store, &crashes, &saved);
        let records = store.all(&st.gpu_tune);
        let running = running_tune(&st);
        let fails = failed::all(&store, &st.gpu_tune);
        let ours = crate::gpu::stock_back::applied_now(&st);
        let cards: Vec<Value> = list
            .iter()
            .map(|(card, sample)| {
                let t = tunable(&st, card, &readings, &devices);
                let reading = readings.iter().find(|g| g.id == card.id);
                let driver = driver_of(reading);
                let mine = failed::of_card(&fails, &card.id, driver.as_deref());
                let latest: Vec<Value> = [Goal::Efficient, Goal::Balanced, Goal::Faster]
                    .iter()
                    .filter_map(|g| records.iter().find(|r| r.card_id == card.id && r.goal == *g && r.state != TuneState::Running))
                    .map(|r| {
                        let mut v = summary(r);
                        // A result made with another driver or card: confirm it again.
                        let differs = reading.and_then(|g| r.made.as_ref().and_then(|m| m.differs(g)));
                        // A result that holds values that failed since: not offered.
                        let blocked = r.result.as_ref().and_then(|x| failed::blocking(&mine, &card.id, driver.as_deref(), &r.stock, x));
                        if let Some(o) = v.as_object_mut() {
                            o.insert("made_differs".into(), json!(differs));
                            if let Some(f) = blocked {
                                o.insert("failed_before".into(), json!(failed::words(f)));
                                o.insert("apply".into(), json!({}));
                            }
                        }
                        v
                    })
                    .collect();
                let proposal = learn::propose(&records, &card.id, saved.get(&card.id), &crashes).filter(|p| {
                    records
                        .iter()
                        .find(|r| r.id == p.record_id)
                        .is_none_or(|r| failed::blocking(&mine, &card.id, driver.as_deref(), &r.stock, &p.values).is_none())
                });
                let foreign_values = match (&t, reading) {
                    (Ok((_, stock)), Some(g)) if running.as_deref() != Some(card.id.as_str()) => foreign(g, stock, ours.get(&card.id)),
                    _ => None,
                };
                let test = if demo { demo::device(card).map(|_| ()) } else { cards::testable(card, &devices).map(|_| ()) };
                let left = match (&t, reading) {
                    (Ok((_, stock)), Some(g)) if running.as_deref() != Some(card.id.as_str()) => saved_left(&records, &card.id, g, stock),
                    _ => None,
                };
                json!({
                    "id": card.id,
                    "name": card.name,
                    "supported": t.is_ok(),
                    "why_not": t.as_ref().err(),
                    "goals": goals_view(
                        t.as_ref().ok().map(|x| &x.1),
                        cards::voltage_readable(card, sample.as_ref()),
                        sample.is_some_and(|r| r.mem_temp_c.is_some()),
                        if demo { search::Pace::Demo } else { search::Pace::Real },
                    ),
                    // The heat stops a search could use on this card, in words.
                    "heat": t.as_ref().ok().map(|x| session::heat_text(
                        x.0.vendor,
                        sample.is_some_and(|r| r.temp_c.is_some()),
                        sample.is_some_and(|r| r.hotspot_c.is_some()),
                        sample.is_some_and(|r| r.mem_temp_c.is_some()),
                    )),
                    "voltage": voltage_view(card, sample.as_ref()),
                    "latest": latest,
                    "proposal": proposal,
                    "running": running.as_deref() == Some(card.id.as_str()),
                    "testable": test.is_ok(),
                    "test_why_not": test.err(),
                    "foreign": foreign_values.as_ref().map(|v| foreign_words(&card.name, v)),
                    // Saved values the newest search left off the card, which
                    // is still at stock: the fields that put them back.
                    "saved_left": left,
                    // Values that failed with this driver, newest first: never tried again.
                    "failed_values": mine.iter().rev().map(|f| json!({ "text": f.text, "why": f.why, "at_ms": f.at_ms })).collect::<Vec<_>>(),
                    "driver": driver,
                })
            })
            .collect();
        json!({
            "demo": demo,
            "cards": cards,
            "rules": RULES,
            "tests": gpu_test::presets_view(),
            "game": game::view(demo),
            "end_with": game::choices(&st, demo),
            // A game that runs now: Start asks first, by its name.
            "game_running": crate::game_hold::game_name_now(&st),
            "max_game_minutes": MAX_GAME_MINUTES,
            "lengths": lengths_view(),
            "live": live_view(&st),
            "start_note": lock(&st.gpu_tune.start_note).clone(),
            "curve_note": CURVE_NOTE,
        })
    })
    .await?;
    Ok(Json(v))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StartBody {
    pub card: String,
    pub goal: String,
    /// End with this many minutes of Quake II RTX, or of `end_with`.
    #[serde(default)]
    pub game_minutes: Option<u32>,
    /// The program to end with (an id of the status's `end_with`): Candela opens it.
    #[serde(default)]
    pub end_with: Option<String>,
    /// Confirm this record's result again instead of searching.
    #[serde(default)]
    pub confirm: Option<String>,
    /// Another tool's values are on the card: the search puts stock first
    /// anyway (it always measures stock first), the user agreed.
    #[serde(default)]
    pub reset_first: bool,
    /// How long each value is checked: "quick", "standard" (the default) or
    /// "thorough".
    #[serde(default)]
    pub length: Option<String>,
}

/// `POST /api/gpu-tune/start` with `{"card": id, "goal": "efficient"}`.
async fn start(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<StartBody>) -> ApiResult {
    gate(&s, peer)?;
    let goal = Goal::parse(&body.goal).ok_or_else(|| ApiError::bad(format!("no goal {}", body.goal)))?;
    if let Some(m) = body.game_minutes
        && !(1..=MAX_GAME_MINUTES).contains(&m)
    {
        return Err(ApiError::bad(format!("game_minutes must be 1 to {MAX_GAME_MINUTES}")));
    }
    if body.end_with.is_some() && body.game_minutes.is_none() {
        return Err(ApiError::bad("end_with needs game_minutes"));
    }
    length_of(&body)?;
    let st = std::sync::Arc::clone(&s);
    let live = blocking(move || start_tune(&st, &body, goal, None)).await??;
    Ok(Json(json!({ "live": live })))
}

/// The length a start asks for.
fn length_of(body: &StartBody) -> Result<search::Length, ApiError> {
    match body.length.as_deref() {
        None => Ok(search::Length::default()),
        Some(l) => search::Length::parse(l).ok_or_else(|| ApiError::bad(format!("no length {l}: quick, standard or thorough"))),
    }
}

/// Starts a search: on the worker process, the demo's load, or (tests) `load`.
pub(crate) fn start_tune(
    s: &std::sync::Arc<AppState>,
    body: &StartBody,
    goal: Goal,
    load: Option<Box<dyn control::Load>>,
) -> Result<Value, ApiError> {
    if lock(&s.gpu_test.run).as_ref().is_some_and(|h| !h.done()) {
        return Err(ApiError::busy("a test or a tuning runs: stop it first"));
    }
    let length = length_of(body)?;
    let demo = is_demo(s);
    let ctx = crate::gpu::context(s);
    // What Candela has on the cards, before the hold (a held card isn't listed there).
    let ours = crate::gpu::stock_back::applied_now(s).remove(&body.card);
    // Held first, then checked: no change on trial can start in between (the
    // page's changes are refused for a held card). Let go on any refusal below.
    // A card the GPU service doesn't list: `tunable` below says why.
    let hold = match s.gpu.hold(&body.card, ctx) {
        Ok(h) => Some(h),
        Err(candela_gpu::Error::NotFound(_)) => None,
        Err(e) => return Err(ApiError::busy(e.to_string())),
    };
    if let Some(why) = crate::gpu::busy_with(s, &body.card) {
        return Err(ApiError::busy(why));
    }
    let readings = s.gpu.list(ctx).gpus;
    let list = cards::list(s);
    let (card, sample) = list
        .into_iter()
        .find(|(c, _)| c.id == body.card)
        .ok_or_else(|| ApiError::not_found(format!("no card {}", body.card)))?;
    let devices = if demo {
        Ok(Vec::new())
    } else {
        // Listed again: the card must match a Vulkan device now.
        gpu_test::forget_vulkan(s);
        gpu_test::vulkan_devices(s)
    };
    let (reading, stock) = tunable(s, &card, &readings, &devices).map_err(ApiError::bad)?;
    let hold = hold.ok_or_else(|| ApiError::busy(format!("{} wasn't listed a moment ago: try again", card.name)))?;
    // Another tool's lasting tuning: its values would be measured as "stock".
    if let Some(v) = foreign(&reading, &stock, ours.as_ref())
        && !body.reset_first
    {
        return Err(ApiError::busy(foreign_words(&card.name, &v)));
    }
    let made = candela_gpu::MadeWith::of(&reading);
    let driver = driver_of(Some(&reading));
    let fails = failed::all(&TuneStore::of(s), &s.gpu_tune);
    let volts = cards::voltage_readable(&card, sample.as_ref());
    let memory_temp = sample.is_some_and(|r| r.mem_temp_c.is_some());
    // A confirmation passes the same plan as a search (AMD without a voltage
    // reading: the memory only; no memory temperature: no memory raised). How
    // far it may go is known after the stock measurement, and checked again.
    let trust = search::Trust { voltage: volts, memory_temp, long: volts };
    let plan = search::plan_for(goal, &stock, stock.top_clock().or(Some(5000.0)), trust).map_err(ApiError::bad)?;
    let heat = guard::limits(reading.vendor);
    if let Some(why) = guard::too_hot(sample.and_then(|r| r.temp_c), sample.and_then(|r| r.hotspot_c), sample.and_then(|r| r.mem_temp_c), &heat) {
        return Err(ApiError::busy(format!("too hot to start: {why}")));
    }
    if let Some(why) = session::unread(sample.as_ref()).or_else(|| gpu_test::pins_refuse(s, &card)) {
        return Err(ApiError::busy(why));
    }
    let confirm = match &body.confirm {
        Some(id) => {
            let rec = TuneStore::of(s).get(&s.gpu_tune, id).ok_or_else(|| ApiError::not_found("no such result"))?;
            let values = rec.result.clone().ok_or_else(|| ApiError::bad("that search found no values to confirm"))?;
            if rec.card_id != card.id || rec.goal != goal {
                return Err(ApiError::bad("that result is of another card or goal"));
            }
            guard::Guard::new(goal, stock.clone()).check_state(&values).map_err(|e| ApiError::bad(e.to_string()))?;
            search::planned(&plan, &stock, &values).map_err(|e| ApiError::bad(format!("that result can't be confirmed on this card now: {e}")))?;
            if let Some(f) = failed::blocking(&fails, &card.id, driver.as_deref(), &stock, &stock.complete(&values)) {
                return Err(ApiError::bad(failed::words(f)));
            }
            Some(values)
        }
        None => None,
    };
    let game = body.game_minutes.map(|m| game::End::new(s, demo, body.end_with.as_deref(), m)).transpose().map_err(ApiError::bad)?;
    let (device, matched) = if demo { demo::device(&card) } else { cards::testable(&card, &devices) }.map_err(ApiError::bad)?;
    // FurMark is told which card, as the benchmark does.
    let index = devices.as_ref().is_ok_and(|d| d.len() > 1).then_some(device.index as u32);
    let game = game.map(|g| g.on_device(index));
    let plan = control::Plan {
        voltage: volts || demo,
        card: card.clone(),
        preset: None,
        steps: Vec::new(),
        device: Some(device),
        matched: Some(matched),
        tuning: Some(goal.id().into()),
        heat: Some(cards::Limits { core_c: heat.core_c, hotspot_c: heat.hotspot_c, memory_c: heat.memory_c }),
    };
    // The demo's load follows the values the session writes to the demo card.
    let values = demo::DemoCard::default();
    let load: Box<dyn control::Load> = match load {
        Some(l) => l,
        // A simulated card runs its model with the values read from it.
        None if demo => Box::new(demo::DemoLoad::tuned(cards::now_ms() as u64, values.clone()).for_card(&card.id)),
        None => Box::new(control::Worker::spawn(s).map_err(ApiError::internal)?),
    };
    let st = std::sync::Arc::clone(s);
    let job = session::Job {
        goal,
        stock,
        card_name: reading.name.clone(),
        hold: std::sync::Arc::new(hold),
        pace: s.gpu_tune.pace(demo),
        length,
        demo: demo.then_some(values),
        confirm,
        game,
        made,
        failed: fails,
        saved: ours
            .as_ref()
            .map(|o| {
                guard::TUNABLE
                    .iter()
                    .filter_map(|k| {
                        let f = candela_gpu::field(*k, k.unit());
                        o.get(f).map(|v| (f.to_string(), v))
                    })
                    .collect::<BTreeMap<String, f64>>()
            })
            .filter(|m| !m.is_empty()),
    };
    gpu_test::take_run(s, "a test or a tuning runs: stop it first", || {
        control::start_with(s, plan, load, gpu_test::Store::of(s), move |r| session::drive(&st, r, job))
    })
}

/// `POST /api/gpu-tune/stop`: the search stops and puts stock back.
async fn stop(State(s): St, peer: Option<Peer>) -> ApiResult {
    gate(&s, peer)?;
    let stopping = running_tune(&s).is_some() && control::stop(&s.gpu_test);
    Ok(Json(json!({ "stopping": stopping })))
}

/// `GET /api/gpu-tune/results`: every search, newest first.
async fn results(State(s): St, peer: Option<Peer>) -> ApiResult {
    gate(&s, peer)?;
    let st = std::sync::Arc::clone(&s);
    let list = blocking(move || TuneStore::of(&st).all(&st.gpu_tune).iter().map(summary).collect::<Vec<_>>()).await?;
    Ok(Json(json!({ "results": list })))
}

/// `GET /api/gpu-tune/results/{id}`: a search with every value tried.
async fn result(State(s): St, peer: Option<Peer>, Path(id): Path<String>) -> ApiResult {
    gate(&s, peer)?;
    let st = std::sync::Arc::clone(&s);
    let (r, fails) = blocking(move || {
        let store = TuneStore::of(&st);
        (store.get(&st.gpu_tune, &id), failed::all(&store, &st.gpu_tune))
    })
    .await?;
    let r = r.ok_or_else(|| ApiError::not_found("no such result"))?;
    let mut v = serde_json::to_value(&r).map_err(ApiError::internal)?;
    if let Some(o) = v.as_object_mut() {
        o.insert("summary".into(), summary(&r));
        // Every value that failed on the card (any driver version), newest first.
        let mut list: Vec<&failed::Failed> = fails.iter().filter(|f| f.card_id == r.card_id).collect();
        list.reverse();
        o.insert("failed_values".into(), json!(list));
    }
    Ok(Json(v))
}

/// `DELETE /api/gpu-tune/failed/{card}`: the card's failed values are
/// forgotten (every driver version); searches may try them again.
async fn clear_failed(State(s): St, peer: Option<Peer>, Path(card): Path<String>) -> ApiResult {
    gate(&s, peer)?;
    if running_tune(&s).as_deref() == Some(card.as_str()) {
        return Err(ApiError::busy("the search on this card is running"));
    }
    let st = std::sync::Arc::clone(&s);
    let n = blocking(move || {
        let n = failed::clear(&TuneStore::of(&st), &st.gpu_tune, &card);
        if let Ok(n) = n
            && n > 0
        {
            tracing::info!("GPU tuning: the failed values of {card} were cleared ({n})");
        }
        n
    })
    .await?
    .map_err(ApiError::internal)?;
    Ok(Json(json!({ "cleared": n })))
}

/// `DELETE /api/gpu-tune/results/{id}`.
async fn delete_result(State(s): St, peer: Option<Peer>, Path(id): Path<String>) -> ApiResult {
    gate(&s, peer)?;
    // The search's record is its run's id: it is written again until the end.
    if lock(&s.gpu_test.run).as_ref().is_some_and(|h| !h.done() && h.run_id == id) {
        return Err(ApiError::busy("the search is running"));
    }
    let st = std::sync::Arc::clone(&s);
    let gone = blocking(move || TuneStore::of(&st).delete(&st.gpu_tune, &id)).await?;
    if !gone {
        return Err(ApiError::not_found("no such result"));
    }
    Ok(Json(json!({ "deleted": true })))
}

/// A proposal the user applied and kept: its values become the result's, and
/// its crash is answered.
fn adopt_kept(s: &AppState, store: &TuneStore, crashes: &[candela_gputest::journal::CrashRecord], saved: &BTreeMap<String, candela_gpu::Values>) {
    let records = store.all(&s.gpu_tune);
    let cards: std::collections::BTreeSet<&str> = records.iter().map(|r| r.card_id.as_str()).collect();
    for card in cards {
        let Some(p) = learn::kept(&records, card, saved.get(card), crashes) else { continue };
        let Some(mut rec) = records.iter().find(|r| r.id == p.record_id).cloned() else { continue };
        rec.result = Some(p.values.clone());
        rec.handled_crashes.push(p.crash_id.clone());
        tracing::info!("GPU tuning {}: the lowered values were kept ({})", rec.id, p.text);
        let _ = store.save(&s.gpu_tune, &rec);
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DismissBody {
    crash: String,
}

/// `POST /api/gpu-tune/results/{id}/dismiss` with `{"crash": id}`: the proposal
/// after that crash isn't wanted; it isn't shown again.
async fn dismiss(State(s): St, peer: Option<Peer>, Path(id): Path<String>, ApiJson(body): ApiJson<DismissBody>) -> ApiResult {
    gate(&s, peer)?;
    let st = std::sync::Arc::clone(&s);
    let out = blocking(move || -> Result<Value, ApiError> {
        let store = TuneStore::of(&st);
        let mut rec = store.get(&st.gpu_tune, &id).ok_or_else(|| ApiError::not_found("no such result"))?;
        if !rec.handled_crashes.contains(&body.crash) {
            rec.handled_crashes.push(body.crash.clone());
        }
        store.save(&st.gpu_tune, &rec).map_err(ApiError::internal)?;
        Ok(summary(&rec))
    })
    .await??;
    Ok(Json(json!({ "result": out })))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::config::{Config, Overrides};
    use crate::gpu_test::control::{Load, Next};
    use candela_gputest::check::Errors;
    use candela_gputest::coverage::Sample;
    use candela_gputest::pattern::StepKind;
    use candela_gputest::protocol::{Command, Event, Setup};
    use std::collections::VecDeque;
    use std::sync::Arc;

    fn app(name: &str) -> (Arc<AppState>, PathBuf) {
        let dir = std::env::temp_dir().join(format!("candela-gputune-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut cfg = Config::default();
        cfg.ensure_profiles();
        crate::modules::set_installed(&mut cfg, gpu_test::MODULE_ID, true);
        let overrides = Overrides { demo: true, no_hid: true, ..Default::default() };
        (AppState::new(cfg, dir.join("config.json"), overrides), dir)
    }

    /// The demo card's tunable values as the GPU service reads them.
    fn values(s: &AppState) -> (f64, f64, f64) {
        let g = s.gpu.list(crate::gpu::context(s)).gpus.into_iter().find(|g| g.id == "demo:gpu0").unwrap();
        // No clock limit (candela_gpu::NO_LIMIT) as the top of its span.
        let v = |k: Setting| g.control(k).and_then(|c| c.range()).map(|r| if candela_gpu::is_no_limit(r.current) { r.max } else { r.current }).unwrap();
        (v(Setting::CoreOffset), v(Setting::CoreClockMax), v(Setting::MemOffset))
    }

    /// A load that answers each step at once from the values on the demo card,
    /// as the demo's simulated card does: wrong results above +105 MHz of core
    /// offset or +1100 MHz of memory offset, work that follows the clock, memory
    /// that is fastest at +600.
    pub(crate) struct Fast {
        out: VecDeque<Next>,
        now: (f64, f64, f64),
        /// Steps with a wrong result whatever the values (by index).
        fail_steps: Vec<usize>,
        /// The card reads no voltage (NVIDIA on Linux: NVML has none).
        no_voltage: bool,
        /// The card reads no memory temperature (GDDR6X through NVML on Linux).
        no_mem_temp: bool,
        /// Above this memory offset, MHz, the memory temperature is gone, and
        /// each step runs until it is stopped (or 40 readings).
        mem_temp_until: f64,
        /// Something happens when step `.0` starts (by index).
        at_step: Option<(usize, AtStep)>,
        /// The crash watcher sees an Xid just before this step (by index)
        /// opens: between it and the step before.
        xid_before: Option<usize>,
        /// Steps asked for so far.
        sent: usize,
        /// With tuned values on, the voltage creeps up this much per reading,
        /// and each step runs until it is stopped (or 40 readings).
        creep_mv: f64,
        /// The step running (index, kind) while it runs, and its readings.
        running: Option<(usize, StepKind)>,
        crept: u32,
        /// The driver takes the clock limit and doesn't act on it.
        ignores_limit: bool,
        /// Wrong results above this core offset, MHz.
        unstable_above: f64,
        /// Runs when the load starts (it takes its references then).
        at_start: Option<Box<dyn FnOnce() + Send>>,
        /// The watchdog, when not [`control::WATCHDOG`].
        watchdog: Option<Duration>,
        /// The PC sleeps at the next look (see [`AtStep::Sleeps`]).
        asleep: Option<Box<dyn FnOnce() + Send>>,
    }

    impl Fast {
        pub(crate) fn new() -> Self {
            Self {
                out: VecDeque::new(),
                now: (0.0, 3090.0, 0.0),
                fail_steps: Vec::new(),
                no_voltage: false,
                no_mem_temp: false,
                mem_temp_until: f64::INFINITY,
                at_step: None,
                xid_before: None,
                sent: 0,
                creep_mv: 0.0,
                running: None,
                crept: 0,
                ignores_limit: false,
                unstable_above: demo::UNSTABLE_ABOVE,
                at_start: None,
                watchdog: None,
                asleep: None,
            }
        }

        fn clock(&self) -> f64 {
            if self.ignores_limit { 1950.0 + self.now.0 } else { (1950.0 + self.now.0).min(self.now.1) }
        }

        fn tuned(&self) -> bool {
            self.now != (0.0, 3090.0, 0.0)
        }

        fn mem_temp_gone(&self) -> bool {
            self.now.2 > self.mem_temp_until
        }

        fn done(&mut self, index: usize, kind: StepKind, stopped: bool) {
            let mut errors = Errors::default();
            if self.now.0 > self.unstable_above || self.now.2 > demo::MEMORY_FAILS || self.fail_steps.contains(&index) {
                errors.wrong_words = 1;
            }
            let memory = kind == StepKind::Memory;
            self.out.push_back(Next::Event(Event::StepDone {
                index,
                errors,
                dispatches: 100,
                busy_pct: 100.0,
                stopped,
                work_per_s: 1000.0 * self.clock() / 1950.0,
                mem_gbps: memory.then(|| demo::memory_gbps(self.now.2)),
                work: candela_gputest::pattern::Work::Compute, frames: 0, note: None,
            }));
        }
    }

    impl Load for Fast {
        fn send(&mut self, c: &Command) -> Result<(), String> {
            if matches!(c, Command::Step { .. }) {
                self.sent += 1;
            }
            match c {
                Command::Start { .. } => {
                    if let Some(f) = self.at_start.take() {
                        f();
                    }
                    let (device, matched) = demo::device(&cards::Card {
                        id: "demo:gpu0".into(),
                        name: "Demo NVIDIA GPU".into(),
                        vendor: Some(CardVendor::Nvidia),
                        identity: Default::default(),
                        from: cards::From::Service,
                    })?;
                    self.out.push_back(Next::Event(Event::Ready { device, matched, setup: Setup::default() }));
                }
                Command::Step { index, .. } if self.at_step.as_ref().is_some_and(|(i, _)| i == index) => {
                    let (i, what) = self.at_step.take().unwrap();
                    match what {
                        AtStep::Hang => self.out.push_back(Next::Event(Event::Failed {
                            kind: candela_gputest::protocol::FailKind::Hang,
                            message: "the card stopped answering".into(),
                        })),
                        AtStep::Run(f) => {
                            f();
                            self.crept = 0;
                            self.running = Some((i, StepKind::Medium));
                        }
                        AtStep::Sleeps(f) => {
                            self.asleep = Some(f);
                            self.crept = 0;
                            self.running = Some((i, StepKind::Medium));
                        }
                    }
                }
                Command::Step { index, kind, .. } if (self.creep_mv > 0.0 && self.tuned()) || self.mem_temp_gone() => {
                    self.running = Some((*index, *kind));
                }
                Command::Step { index, kind, .. } => self.done(*index, *kind, false),
                Command::Stop => {
                    if let Some((i, k)) = self.running.take() {
                        self.done(i, k, true);
                    }
                }
                _ => {}
            }
            Ok(())
        }
        fn next(&mut self, wait: Duration) -> Next {
            if let Some(f) = self.asleep.take() {
                std::thread::sleep(self.watchdog() + Duration::from_millis(200));
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(50));
                    f();
                });
                return Next::Quiet;
            }
            if let Some(n) = self.out.pop_front() {
                return n;
            }
            match self.running {
                Some((index, _)) => {
                    std::thread::sleep(wait.min(Duration::from_millis(50)));
                    if (self.crept >= 40 || (self.creep_mv == 0.0 && !self.mem_temp_gone() && self.crept >= 4)) && let Some((i, k)) = self.running.take() {
                        self.done(i, k, false);
                    }
                    Next::Event(Event::Tick { index, t_ms: 0, phase: "frames".into(), dispatches: 1, errors: Errors::default(), trace: Vec::new() })
                }
                None => Next::Quiet,
            }
        }
        fn end(&mut self, _why: &str) {}
        fn kill(&mut self) {}
        fn watchdog(&self) -> Duration {
            self.watchdog.unwrap_or(control::WATCHDOG)
        }
        fn reading(&mut self, s: &AppState, _card: &cards::Card) -> Option<Sample> {
            // The first reading of a step comes before it opens.
            if self.running.is_none() && self.xid_before == Some(self.sent) {
                self.xid_before = None;
                let xid = candela_gputest::logs::LogEvent::NvidiaXid { pci: None, xid: 13, pid: None, process: None };
                lock(&s.gpu_test.step_events).push(xid);
            }
            self.now = values(s);
            let curve = |c: f64| 725.0 + (c - 1400.0) * 0.36;
            let clock = self.clock();
            let mut volt = curve(clock - self.now.0);
            if self.running.is_some() {
                self.crept += 1;
                volt += self.creep_mv * f64::from(self.crept);
            }
            Some(Sample {
                at_ms: cards::reading_ms(),
                clock_mhz: Some(clock),
                voltage_mv: (!self.no_voltage).then_some(volt),
                power_w: Some(300.0 * (volt / curve(1950.0)).powi(2) * clock / 1950.0),
                temp_c: Some(60.0),
                hotspot_c: Some(70.0),
                mem_temp_c: (!self.no_mem_temp && !self.mem_temp_gone()).then_some(70.0),
                load_pct: Some(100.0),
                ..Sample::default()
            })
        }
    }

    /// What happens when a step of [`Fast`] starts.
    pub(crate) enum AtStep {
        /// The worker reports a hang.
        Hang,
        /// This runs (an event comes in), then the step runs a few readings.
        Run(Box<dyn FnOnce() + Send>),
        /// The PC sleeps longer than the watchdog without a notice (everything
        /// stands still), and this (the wake's notice) comes a moment after.
        Sleeps(Box<dyn FnOnce() + Send>),
    }

    pub(crate) fn tune(s: &Arc<AppState>, goal: Goal, load: Fast) -> TuneRecord {
        tune_card(s, "demo:gpu0", goal, Box::new(load))
    }

    fn tune_card(s: &Arc<AppState>, card: &str, goal: Goal, load: Box<dyn Load>) -> TuneRecord {
        let body = StartBody { card: card.into(), goal: goal.id().into(), game_minutes: None, end_with: None, confirm: None, reset_first: false, length: None };
        start_tune(s, &body, goal, Some(load)).unwrap();
        let t = lock(&s.gpu_test.run).as_mut().unwrap().thread.take().unwrap();
        t.join().unwrap();
        TuneStore::of(s).all(&s.gpu_tune).into_iter().next().unwrap()
    }

    /// The demo AMD card's values: its highest core clock, voltage offset and
    /// memory offset.
    fn amd_values(s: &AppState) -> (f64, f64, f64) {
        let g = s.gpu.list(crate::gpu::context(s)).gpus.into_iter().find(|g| g.id == demo::AMD_CARD).unwrap();
        let v = |k: Setting| g.control(k).and_then(|c| c.range()).map(|r| r.current).unwrap();
        (v(Setting::CoreClockMax), v(Setting::Voltage), v(Setting::MemOffset))
    }

    /// A load that answers each step at once, like an AMD card whose firmware
    /// picks the voltage for a clock from its own curve: the card runs at its
    /// highest clock, so a raised one runs at more voltage than stock ever did
    /// (the demo card's curve). Every reading is noted: (highest clock, voltage).
    struct AmdFast {
        out: VecDeque<Next>,
        now: (f64, f64, f64),
        seen: Seen,
        /// The card's voltage isn't read.
        no_voltage: bool,
        /// Each reading of the driver is handed on twice (a sample taken
        /// before the driver was read again), and a step lasts four samples.
        twice: bool,
        again: Option<Sample>,
        done: Option<(u32, Next)>,
    }

    impl Load for AmdFast {
        fn send(&mut self, c: &Command) -> Result<(), String> {
            match c {
                Command::Start { .. } => {
                    let card = cards::Card {
                        id: demo::AMD_CARD.into(),
                        name: demo::AMD_NAME.into(),
                        vendor: Some(CardVendor::Amd),
                        identity: Default::default(),
                        from: cards::From::Service,
                    };
                    let (device, matched) = demo::device(&card)?;
                    self.out.push_back(Next::Event(Event::Ready { device, matched, setup: Setup::default() }));
                }
                Command::Step { index, kind, .. } => {
                    let mut errors = Errors::default();
                    if self.now.1 < demo::AMD_UNSTABLE_BELOW {
                        errors.wrong_words = 1;
                    }
                    let done = Next::Event(Event::StepDone {
                        index: *index,
                        errors,
                        dispatches: 100,
                        busy_pct: 100.0,
                        stopped: false,
                        work_per_s: 1000.0,
                        mem_gbps: (*kind == StepKind::Memory).then(|| demo::memory_gbps(self.now.2)),
                        work: candela_gputest::pattern::Work::Compute, frames: 0, note: None,
                    });
                    if self.twice {
                        self.done = Some((4, done));
                    } else {
                        self.out.push_back(done);
                    }
                }
                Command::Stop => {
                    if let Some((left, _)) = self.done.as_mut() {
                        *left = 0;
                    }
                }
                _ => {}
            }
            Ok(())
        }
        fn next(&mut self, _wait: Duration) -> Next {
            if self.done.as_ref().is_some_and(|(left, _)| *left == 0) {
                return self.done.take().unwrap().1;
            }
            self.out.pop_front().unwrap_or(Next::Quiet)
        }
        fn sample_every(&self) -> Duration {
            if self.twice { Duration::from_millis(5) } else { control::SAMPLE_EVERY }
        }
        fn end(&mut self, _why: &str) {}
        fn kill(&mut self) {}
        fn reading(&mut self, s: &AppState, _card: &cards::Card) -> Option<Sample> {
            if let Some((left, _)) = self.done.as_mut() {
                *left = left.saturating_sub(1);
            }
            if let Some(r) = self.again.take() {
                return Some(r);
            }
            self.now = amd_values(s);
            let clock = self.now.0;
            let volt = demo::amd_curve_mv(clock) + self.now.1;
            lock(&self.seen).push((clock, volt));
            let r = Sample {
                at_ms: cards::reading_ms(),
                clock_mhz: Some(clock),
                voltage_mv: (!self.no_voltage).then_some(volt),
                power_w: Some(250.0 * (volt / demo::amd_curve_mv(demo::AMD_TOP)).powi(2)),
                temp_c: Some(60.0),
                hotspot_c: Some(70.0),
                mem_temp_c: Some(70.0),
                load_pct: Some(100.0),
                ..Sample::default()
            };
            self.again = self.twice.then_some(r);
            Some(r)
        }
    }

    /// Each reading of [`AmdFast`]: (highest clock, voltage).
    type Seen = Arc<std::sync::Mutex<Vec<(f64, f64)>>>;

    fn amd_fast() -> (AmdFast, Seen) {
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        (AmdFast { out: VecDeque::new(), now: (demo::AMD_TOP, 0.0, 0.0), seen: Arc::clone(&seen), no_voltage: false, twice: false, again: None, done: None }, seen)
    }

    /// The tuning writes to a card only through the GPU service's guarded writes
    /// (`guarded_set`, `guarded_restore`): none of the service's other changes,
    /// no fan control, no driver tool, no vendor library of its own.
    #[test]
    fn the_tuning_writes_only_through_the_guard() {
        let files = [
            include_str!("gpu_tune.rs"),
            include_str!("gpu_tune/search.rs"),
            include_str!("gpu_tune/session.rs"),
            include_str!("gpu_tune/learn.rs"),
            include_str!("gpu_tune/game.rs"),
            include_str!("gpu_tune/failed.rs"),
        ];
        let forbidden = [
            ".change(",
            ".reset(",
            "apply_saved",
            "factory_reset",
            "set_fan",
            "crate::fans",
            "fans::",
            "nvidia-smi",
            "nvml_wrapper",
            "candela_smbus",
            "set_installed",
            "undo_trials",
            ".write(",
            "Command::new",
        ];
        let mut writes = 0;
        for text in files {
            let code: String = text
                .split("mod tests {")
                .next()
                .unwrap()
                .lines()
                .filter(|l| !l.trim_start().starts_with("//"))
                .collect::<Vec<_>>()
                .join("\n");
            for f in forbidden {
                assert!(!code.contains(f), "{f} in the tuning's code");
            }
            writes += code.matches(".guarded_set(").count();
        }
        assert_eq!(writes, 1, "one place sets values: the session's `set`");
        // The voltage watch and the stock-back after events and searches:
        // stock only, through the guarded restore; never a guarded set.
        let code = |text: &str| -> String {
            text.split("mod tests {")
                .next()
                .unwrap()
                .lines()
                .filter(|l| !l.trim_start().starts_with("//"))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let watch = code(include_str!("gpu/volt_watch.rs"));
        let back = code(include_str!("gpu/stock_back.rs"));
        for (name, text) in [("volt_watch", &watch), ("stock_back", &back)] {
            for f in forbidden {
                assert!(!text.contains(f), "{f} in {name}");
            }
            assert!(!text.contains(".guarded_set("), "{name} sets values");
        }
        // The watch writes nothing itself: it asks the stock-back.
        assert!(!watch.contains(".guarded_restore(") && !watch.contains("write_back"));
        assert!(watch.contains("stock_back::seen("));
        assert_eq!(back.matches(".guarded_restore(").count(), 1, "one restore: `restore`");
        // A change on trial dropped writes back only what isn't tuned.
        assert_eq!(back.matches("write_back(").count(), 1);
        assert!(back.contains("for f in fields() {\n        previous.set(f, None);"));
    }

    fn app_switchable(name: &str) -> (Arc<AppState>, PathBuf) {
        let dir = std::env::temp_dir().join(format!("candela-gputune-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut cfg = Config::default();
        cfg.ensure_profiles();
        cfg.demo = true;
        crate::modules::set_installed(&mut cfg, gpu_test::MODULE_ID, true);
        let overrides = Overrides { demo: false, no_hid: true, ..Default::default() };
        (AppState::new(cfg, dir.join("config.json"), overrides), dir)
    }

    /// The steps a candidate is checked with at the demo's pace.
    fn candidate_len(check: search::Check) -> usize {
        search::check_steps(check, search::Pace::Demo, search::Length::Standard).len()
    }

    /// The step of the demo's pace where candidate `n` (from 1) of a walk
    /// starts: the steps at stock, then those of each candidate's check.
    fn candidate_step(n: usize) -> usize {
        search::baseline_steps(search::Pace::Demo).len() + candidate_len(search::Check::Core) * (n - 1)
    }

    #[test]
    fn a_panic_in_a_step_puts_stock_back() {
        let (s, dir) = app("panic");
        let mut load = Fast::new();
        load.at_step = Some((candidate_step(2) + 1, AtStep::Run(Box::new(|| panic!("a test's panic in a step")))));
        let rec = tune(&s, Goal::Efficient, load);
        assert_eq!(rec.state, TuneState::Failed, "{:?}", rec.reason);
        assert!(rec.reason.as_deref().unwrap().contains("an internal error stopped the search (a test's panic in a step)"), "{:?}", rec.reason);
        assert!(rec.result.is_none() && rec.apply().is_empty());
        assert_eq!(values(&s), (0.0, 3090.0, 0.0));
        assert!(TuneStore::of(&s).read_active(&s.gpu_tune).is_none());
        assert!(!s.gpu.is_held("demo:gpu0"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_demo_switch_mid_search_stops_it_and_puts_stock_back() {
        let (s, dir) = app_switchable("demo-switch");
        let st = Arc::clone(&s);
        let mut load = Fast::new();
        load.at_step = Some((candidate_step(3) + 1, AtStep::Run(Box::new(move || lock(&st.config).demo = false))));
        let body = StartBody { card: "demo:gpu0".into(), goal: "efficient".into(), game_minutes: None, end_with: None, confirm: None, reset_first: false, length: None };
        start_tune(&s, &body, Goal::Efficient, Some(Box::new(load))).unwrap();
        let t = lock(&s.gpu_test.run).as_mut().unwrap().thread.take().unwrap();
        t.join().unwrap();
        // The demo's records are in memory.
        lock(&s.config).demo = true;
        let rec = TuneStore::of(&s).all(&s.gpu_tune).into_iter().next().unwrap();
        let why = rec.reason.clone().unwrap();
        assert_eq!(why, "demo mode was switched during the search");
        let run = gpu_test::Store::of(&s).run(&s.gpu_test, &rec.id).unwrap();
        assert!(run.steps.iter().any(|st| st.reason.as_deref() == Some("demo mode was switched during the search: stock is back")));
        assert!(!why.contains("couldn't be put back"), "{why}");
        // What passed before the switch is kept, unconfirmed: +60, less its margin.
        assert_eq!(rec.state, TuneState::Unconfirmed);
        assert_eq!(rec.result.unwrap()[&Setting::CoreOffset], 30.0, "+60 less two fine steps");
        assert!(TuneStore::of(&s).read_active(&s.gpu_tune).is_none());
        assert!(!s.gpu.is_held("demo:gpu0"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_wake_mid_search_stops_it_and_keeps_what_passed_before() {
        let (s, dir) = app("resume");
        let st = Arc::clone(&s);
        let mut load = Fast::new();
        let resumed = move || crate::gpu::stock_back::seen(&st, None, crate::gpu::stock_back::Event::Resumed);
        load.at_step = Some((candidate_step(3) + 1, AtStep::Run(Box::new(resumed))));
        let rec = tune(&s, Goal::Efficient, load);
        let why = rec.reason.clone().unwrap();
        assert_eq!(why, "the PC slept and woke during the search");
        assert_eq!(rec.state, TuneState::Unconfirmed);
        // +90 was on the card: it doesn't count; +60 passed before.
        assert_eq!(rec.result.unwrap()[&Setting::CoreOffset], 30.0, "+60 less two fine steps");
        assert!(!rec.tried.iter().any(|t| t.value == 90.0 && t.held));
        assert_eq!(values(&s), (0.0, 3090.0, 0.0));
        assert!(lock(&s.gpu_tune.upset).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A search the PC slept in: it ends, stock is back, the value it checked
    /// isn't kept as failed, and the next search finds what one without a
    /// sleep finds.
    fn after_a_sleep(name: &str, load: impl FnOnce(&Arc<AppState>) -> Fast) {
        let (s, dir) = app(name);
        let clean = tune(&s, Goal::Efficient, Fast::new());
        assert_eq!(clean.state, TuneState::Found, "{:?}", clean.reason);
        let rec = tune(&s, Goal::Efficient, load(&s));
        assert!(rec.reason.as_deref().is_some_and(|r| r.contains("slept") || r.contains(control::SLEPT)), "{:?}", rec.reason);
        let failed_now = failed::all(&TuneStore::of(&s), &s.gpu_tune);
        assert!(failed_now.iter().all(|f| f.record_id == clean.id), "only the clean search's edge failed: {failed_now:?}");
        assert_eq!(values(&s), (0.0, 3090.0, 0.0));
        assert!(!s.gpu.is_held("demo:gpu0"));
        let run = gpu_test::Store::of(&s).run(&s.gpu_test, &rec.id).unwrap();
        let slept = run.steps.iter().find(|st| st.reason.as_deref() == Some(control::SLEPT)).expect("the step the PC slept in");
        assert_eq!(slept.state, candela_gputest::journal::State::NoVerdict);
        if crate::session_events::asleep(&s) {
            crate::session_events::resumed(&s);
        }
        lock(&s.gpu_tune.upset).take();
        let after = tune(&s, Goal::Efficient, Fast::new());
        assert_eq!(after.result, clean.result, "{:?}", after.reason);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_sleep_windows_announces_ends_the_search_without_a_failed_value() {
        after_a_sleep("asleep", |s| {
            let st = Arc::clone(s);
            let mut load = Fast::new();
            let sleep = move || crate::session_events::suspending(&st);
            load.at_step = Some((candidate_step(3) + 1, AtStep::Run(Box::new(sleep))));
            load
        });
    }

    #[test]
    fn a_sleep_noticed_only_at_the_wake_isnt_taken_for_a_hang() {
        after_a_sleep("woke", |s| {
            let st = Arc::clone(s);
            let mut load = Fast::new();
            load.watchdog = Some(Duration::from_millis(400));
            let wake = move || crate::session_events::resumed(&st);
            load.at_step = Some((candidate_step(3) + 1, AtStep::Sleeps(Box::new(wake))));
            load
        });
    }

    #[test]
    fn a_driver_reset_mid_search_offers_no_values() {
        let (s, dir) = app("reset");
        let st = Arc::clone(&s);
        let mut load = Fast::new();
        let reset = move || {
            crate::gpu::stock_back::seen(&st, Some("demo:gpu0"), crate::gpu::stock_back::Event::DriverReset("NVIDIA Xid 79".into()))
        };
        load.at_step = Some((candidate_step(2) + 1, AtStep::Run(Box::new(reset))));
        let rec = tune(&s, Goal::Efficient, load);
        let why = rec.reason.clone().unwrap();
        assert_eq!(why, "the driver reset during the search (NVIDIA Xid 79)");
        assert_eq!(rec.state, TuneState::Failed);
        assert!(rec.result.is_none() && rec.apply().is_empty(), "{:?}", rec.result);
        assert_eq!(values(&s), (0.0, 3090.0, 0.0));
        assert!(!s.gpu.is_held("demo:gpu0"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_driver_fault_between_steps_fails_the_next_and_drops_what_passed() {
        let (s, dir) = app("between");
        let mut load = Fast::new();
        // After +30 passed, before +60's first step opens.
        load.xid_before = Some(candidate_step(2));
        let rec = tune(&s, Goal::Efficient, load);
        assert_eq!(rec.state, TuneState::Failed, "{:?}", rec.reason);
        assert!(rec.reason.as_deref().unwrap().contains("the driver logged a fault"), "{:?}", rec.reason);
        assert!(rec.result.is_none(), "+30 may have caused it: {:?}", rec.result);
        let run = gpu_test::Store::of(&s).run(&s.gpu_test, &rec.id).unwrap();
        let st = &run.steps[candidate_step(2)];
        assert_eq!(st.state, candela_gputest::journal::State::Fail);
        assert_eq!(st.dispatches, 0, "the step's load never started");
        assert_eq!(values(&s), (0.0, 3090.0, 0.0));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn values_that_hung_the_card_in_the_confirmation_are_never_offered() {
        let (s, dir) = app("hang-confirm");
        let mut load = Fast::new();
        // Five candidates, then the confirmation.
        load.at_step = Some((candidate_step(6), AtStep::Hang));
        let rec = tune(&s, Goal::Efficient, load);
        assert_eq!(rec.state, TuneState::Failed, "{:?}", rec.reason);
        assert!(rec.reason.as_deref().unwrap().contains("the card stopped answering"), "{:?}", rec.reason);
        assert!(rec.result.is_none() && rec.apply().is_empty() && !rec.confirmed);
        assert_eq!(values(&s), (0.0, 3090.0, 0.0));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_hang_in_a_walk_keeps_only_what_passed_before() {
        let (s, dir) = app("hang-walk");
        let mut load = Fast::new();
        load.at_step = Some((candidate_step(3), AtStep::Hang));
        let rec = tune(&s, Goal::Efficient, load);
        assert_eq!(rec.state, TuneState::Unconfirmed, "{:?}", rec.reason);
        // +60 held: less the margin's two fine steps, and one more because
        // the next value hung the card.
        assert_eq!(rec.result.unwrap()[&Setting::CoreOffset], 15.0);
        let last = rec.tried.last().unwrap();
        assert_eq!((last.value, last.held), (90.0, false));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn faster_without_a_memory_temperature_leaves_the_memory_alone() {
        let (s, dir) = app("no-mem-temp");
        let mut load = Fast::new();
        load.no_mem_temp = true;
        let rec = tune(&s, Goal::Faster, load);
        assert_eq!(rec.state, TuneState::Found, "{:?}", rec.reason);
        let r = rec.result.clone().unwrap();
        assert_eq!(r[&Setting::CoreOffset], 75.0);
        assert_eq!(r[&Setting::MemOffset], 0.0);
        assert!(rec.tried.iter().all(|t| t.setting != Setting::MemOffset), "{:?}", rec.tried);
        let heat = rec.heat_note.clone().unwrap();
        assert_eq!(heat, "Heat stops: the GPU at 84 °C, the hot spot at 95 °C. This card doesn't report its memory temperature, so that stop can't fire.");
        assert_eq!(summary(&rec)["heat_note"], heat.as_str());
        let run = gpu_test::Store::of(&s).run(&s.gpu_test, &rec.id).unwrap();
        assert!(run.notes.iter().any(|n| n == search::MEMORY_UNWATCHED), "{:?}", run.notes);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_memory_temperature_that_goes_missing_ends_the_search_with_stock_back() {
        let (s, dir) = app("mem-temp-gone");
        let mut load = Fast::new();
        // Read at stock, so "Faster" raises the memory; gone after its first steps.
        load.mem_temp_until = 250.0;
        let rec = tune(&s, Goal::Faster, load);
        assert_eq!(rec.state, TuneState::Unconfirmed, "{:?}", rec.reason);
        assert!(rec.reason.as_deref().unwrap().contains("the memory's temperature couldn't be read any more"), "{:?}", rec.reason);
        assert_eq!(values(&s), (0.0, 3090.0, 0.0), "stock is back");
        assert!(rec.tried.iter().all(|t| t.setting != Setting::MemOffset || t.value <= 250.0), "{:?}", rec.tried);
        // No fault of the card: nothing is noted as failed for it at that value.
        assert!(failed::all(&TuneStore::of(&s), &s.gpu_tune).iter().all(|f| !f.text.contains("memory")));
        let run = gpu_test::Store::of(&s).run(&s.gpu_test, &rec.id).unwrap();
        assert!(run.steps.last().unwrap().reason.as_deref().unwrap().ends_with("stock is back"), "{:?}", run.steps.last());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_confirmation_passes_the_plan_of_the_card_now() {
        let (s, dir) = app("reconfirm");
        // An AMD "Faster" result that raised the core while the voltage was read.
        let (load, _) = amd_fast();
        let rec = tune_card(&s, demo::AMD_CARD, Goal::Faster, Box::new(load));
        let mut old = rec.clone();
        old.id = "20261217-090000-000".into();
        old.started_ms -= 1000;
        let mut values = old.stock.state();
        values.insert(Setting::CoreClockMax, demo::AMD_TOP + 25.0);
        old.result = Some(values);
        old.state = TuneState::Unconfirmed;
        TuneStore::of(&s).save(&s.gpu_tune, &old).unwrap();
        // Now the voltage isn't read: "Faster" may raise the memory only.
        let (mut load, seen) = amd_fast();
        load.no_voltage = true;
        let body = StartBody { card: demo::AMD_CARD.into(), goal: "faster".into(), game_minutes: None, end_with: None, confirm: Some(old.id.clone()), reset_first: false, length: None };
        start_tune(&s, &body, Goal::Faster, Some(Box::new(load))).unwrap();
        let t = lock(&s.gpu_test.run).as_mut().unwrap().thread.take().unwrap();
        t.join().unwrap();
        let rec = TuneStore::of(&s).all(&s.gpu_tune).into_iter().next().unwrap();
        assert_eq!(rec.state, TuneState::Failed, "{:?}", rec.reason);
        assert!(rec.reason.as_deref().unwrap().contains("can't be confirmed on this card now: the core clock limit isn't something"), "{:?}", rec.reason);
        assert!(lock(&seen).iter().all(|(clock, _)| *clock <= demo::AMD_TOP), "the raised core never went on the card");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn start_up_recovery_waits_for_a_held_card() {
        let (s, dir) = app("recover-held");
        let ctx = crate::gpu::context(&s);
        let g = s.gpu.list(ctx).gpus.into_iter().find(|g| g.id == "demo:gpu0").unwrap();
        let stock = Stock::of(&g).unwrap();
        let mut tuned = stock.state();
        tuned.insert(Setting::MemOffset, 500.0);
        let hold = s.gpu.hold("demo:gpu0", ctx).unwrap();
        s.gpu.guarded_set(&hold, ctx, &guard::Guard::new(Goal::Faster, stock.clone()), &stock.state(), &tuned).unwrap();
        let a = Active { record_id: "1".into(), card_id: "demo:gpu0".into(), goal: Goal::Faster, stock, now: tuned, at_ms: 1 };
        TuneStore::of(&s).write_active(&s.gpu_tune, &a).unwrap();
        // The stock-back of "Apply at start" holds the card a moment.
        recover(&s);
        std::thread::sleep(Duration::from_millis(60));
        assert!(TuneStore::of(&s).read_active(&s.gpu_tune).is_some());
        drop(hold);
        let until = Instant::now() + Duration::from_secs(30);
        while TuneStore::of(&s).read_active(&s.gpu_tune).is_some() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(TuneStore::of(&s).read_active(&s.gpu_tune).is_none(), "the journal was restored");
        assert_eq!(values(&s), (0.0, 3090.0, 0.0));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_search_left_off_stock_keeps_a_note_until_stock_is_back() {
        let (s, dir) = app("left");
        crate::gpu::stock_back::tuning_left(&s, "demo:gpu0", "Demo NVIDIA GPU", "the driver didn't answer");
        assert!(crate::gpu::stock_back::pending_on(&s, "demo:gpu0"));
        let v = crate::gpu::stock_back::view(&s);
        assert_eq!(v["demo:gpu0"]["restored"], false);
        assert_eq!(v["demo:gpu0"]["cause"], "tuning");
        crate::gpu::stock_back::tuning_back(&s, "demo:gpu0", "Demo NVIDIA GPU");
        assert!(!crate::gpu::stock_back::pending_on(&s, "demo:gpu0"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn efficient_finds_the_offset_under_a_limit_and_puts_stock_back() {
        let (s, dir) = app("efficient");
        let rec = tune(&s, Goal::Efficient, Fast::new());
        assert_eq!(rec.state, TuneState::Found, "{:?}", rec.reason);
        assert!(rec.confirmed);
        let r = rec.result.clone().unwrap();
        // +30, +60, +90 held, +120 didn't, +105 held: two fine steps back.
        assert_eq!(r[&Setting::CoreOffset], 75.0);
        assert_eq!(r[&Setting::CoreClockMax], 1950.0);
        assert_eq!(r[&Setting::MemOffset], 0.0);
        let tried: Vec<(f64, bool)> = rec.tried.iter().map(|t| (t.value, t.held)).collect();
        assert_eq!(tried, [(30.0, true), (60.0, true), (90.0, true), (120.0, false), (105.0, true)]);
        let g = rec.gain.clone().unwrap();
        assert!(!g.nothing && g.power_w.unwrap() < -10.0, "{g:?}");
        assert!(g.text.starts_with("Full load: the same speed"), "{}", g.text);
        assert_eq!(rec.apply()["core_offset_mhz"], 75.0);
        assert_eq!(rec.apply()["core_clock_max_mhz"], 1950.0);
        // Stock was measured before the search and again after the result.
        assert!(rec.baseline.is_some() && rec.baseline_after.is_some() && rec.notes.is_empty(), "{:?}", rec.notes);
        assert_eq!(rec.baseline.unwrap().temp_c, Some(60.0));
        assert!(summary(&rec)["passed"].as_str().unwrap().starts_with("Passed "), "{}", summary(&rec)["passed"]);
        // Stock is back, the crash journal gone, the card free again.
        assert_eq!(values(&s), (0.0, 3090.0, 0.0));
        assert!(TuneStore::of(&s).read_active(&s.gpu_tune).is_none());
        assert!(!s.gpu.is_held("demo:gpu0"));
        // The run is in the test's history with its labelled steps.
        let run = gpu_test::Store::of(&s).run(&s.gpu_test, &rec.id).unwrap();
        assert_eq!(run.tuning.as_deref(), Some("efficient"));
        assert_eq!(run.state, candela_gputest::journal::State::Pass);
        assert!(run.steps.iter().any(|st| st.label.as_deref() == Some("core clock offset +120 MHz, core clock limit 1950 MHz")
            && st.state == candela_gputest::journal::State::Fail));
        let last = run.steps.last().unwrap();
        assert_eq!((last.label.as_deref(), last.state), (Some("stock, measured again"), candela_gputest::journal::State::Pass));
        // The spikes and bursts are part of the stock measurement.
        let stock: Vec<StepKind> = run.steps.iter().filter(|st| st.label.as_deref() == Some("stock")).map(|st| st.kind).collect();
        assert!(stock.contains(&StepKind::Spikes) && stock.contains(&StepKind::BurstAfterIdle), "{stock:?}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn faster_raises_core_then_memory_until_the_memory_slows() {
        let (s, dir) = app("faster");
        let rec = tune(&s, Goal::Faster, Fast::new());
        assert_eq!(rec.state, TuneState::Found, "{:?}", rec.reason);
        let r = rec.result.clone().unwrap();
        assert_eq!(r[&Setting::CoreOffset], 75.0);
        assert_eq!(r[&Setting::CoreClockMax], 3090.0, "no limit");
        // Fastest at +600; +700 and +650 slower: +600 less two steps.
        assert_eq!(r[&Setting::MemOffset], 500.0);
        // The memory's speed was measured with the core's result on, right
        // before the walk; its candidates are compared with that.
        let run = gpu_test::Store::of(&s).run(&s.gpu_test, &rec.id).unwrap();
        let at = run.steps.iter().position(|st| st.label.as_deref() == Some("core clock offset +75 MHz (the memory's speed)")).expect("the reference step");
        assert_eq!(run.steps[at].kind, StepKind::Memory);
        assert!(run.steps[at + 1].label.as_deref().unwrap().contains("memory clock offset +100 MHz"), "{:?}", run.steps[at + 1].label);
        let g = rec.gain.clone().unwrap();
        assert!(g.speed_pct.unwrap() > 3.0 && g.text.contains("faster"), "{}", g.text);
        assert_eq!(values(&s), (0.0, 3090.0, 0.0));
        // Applied, the result's "no limit" (3090 MHz, the top at +0) is no
        // limit with its +75 on: the top stays at 3090 then, as on Windows.
        let ctx = crate::gpu::context(&s);
        let mut apply = candela_gpu::Values::default();
        for (f, v) in rec.apply() {
            apply.set(&f, Some(v));
        }
        s.gpu.change("demo:gpu0", &apply, ctx).unwrap();
        assert_eq!(values(&s), (75.0, 3090.0, 500.0));
        // As read now, they are the result's values: no limit is no limit,
        // also where the offset moves the top (Linux: 3165 at +75).
        let mut now = candela_gpu::Values::default();
        now.set("core_offset_mhz", Some(75.0));
        now.set("mem_offset_mhz", Some(500.0));
        let recs = vec![rec.clone()];
        assert!(rec.ceiling.is_some());
        for top in [3165.0, 3090.0] {
            now.set("core_clock_max_mhz", Some(top));
            assert!(covering(&recs, "demo:gpu0", &now).is_some(), "{top}");
        }
        now.set("core_offset_mhz", Some(120.0));
        assert!(covering(&recs, "demo:gpu0", &now).is_none(), "beyond the result");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// "Balanced" on the NVIDIA card, whose clock limit span moves with the
    /// offset as the driver's does: the limit, the offset under it and a
    /// lower limit for the work per watt, stock back after.
    #[test]
    fn balanced_finds_a_limit_and_an_offset_and_puts_stock_back() {
        let (s, dir) = app("balanced");
        let rec = tune(&s, Goal::Balanced, Fast::new());
        assert!(matches!(rec.state, TuneState::Found | TuneState::Nothing), "{:?}: {:?}", rec.state, rec.reason);
        assert!(rec.confirmed, "{:?}", rec.reason);
        let r = rec.result.clone().unwrap();
        assert_eq!(r[&Setting::CoreOffset], 75.0);
        assert!(r[&Setting::CoreClockMax] <= 1950.0, "{r:?}");
        assert!(rec.tried.iter().any(|t| t.setting == Setting::CoreClockMax), "{:?}", rec.tried);
        assert_eq!(values(&s), (0.0, 3090.0, 0.0));
        assert!(!s.gpu.is_held("demo:gpu0"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_card_unstable_at_stock_is_not_tuned() {
        let (s, dir) = app("unstable");
        let mut load = Fast::new();
        load.fail_steps = vec![1];
        let rec = tune(&s, Goal::Faster, load);
        assert_eq!(rec.state, TuneState::Failed);
        assert!(rec.reason.unwrap().contains("isn't stable at stock"));
        assert!(rec.result.is_none() && rec.tried.is_empty());
        assert_eq!(values(&s), (0.0, 3090.0, 0.0));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_failed_confirmation_backs_off_one_step() {
        let (s, dir) = app("confirm");
        let mut load = Fast::new();
        // Five candidates, then the confirmation's first step.
        load.fail_steps = vec![candidate_step(6)];
        let rec = tune(&s, Goal::Efficient, load);
        assert_eq!(rec.state, TuneState::Found, "{:?}", rec.reason);
        assert_eq!(rec.result.unwrap()[&Setting::CoreOffset], 60.0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_crash_during_a_search_puts_stock_back_at_the_next_start() {
        let (s, dir) = app("recover");
        let ctx = crate::gpu::context(&s);
        let g = s.gpu.list(ctx).gpus.into_iter().find(|g| g.id == "demo:gpu0").unwrap();
        let stock = Stock::of(&g).unwrap();
        let guard = guard::Guard::new(Goal::Efficient, stock.clone());
        let mut tuned = stock.state();
        tuned.insert(Setting::CoreClockMax, 1950.0);
        tuned.insert(Setting::CoreOffset, 60.0);
        {
            let hold = s.gpu.hold("demo:gpu0", ctx).unwrap();
            s.gpu.guarded_set(&hold, ctx, &guard, &stock.state(), &tuned).unwrap();
        }
        assert_eq!(values(&s), (60.0, 1950.0, 0.0));
        let a = Active { record_id: "1".into(), card_id: "demo:gpu0".into(), goal: Goal::Efficient, stock, now: tuned, at_ms: 1 };
        TuneStore::of(&s).write_active(&s.gpu_tune, &a).unwrap();
        assert!(skip_apply(&s).is_none());
        recover(&s);
        assert!(skip_apply(&s).is_some());
        assert!(lock(&s.gpu_tune.start_note).as_deref().unwrap().contains("core clock offset +60 MHz"));
        let until = Instant::now() + Duration::from_secs(30);
        while TuneStore::of(&s).read_active(&s.gpu_tune).is_some() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(TuneStore::of(&s).read_active(&s.gpu_tune).is_none());
        assert_eq!(values(&s), (0.0, 3090.0, 0.0));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A reading of the driver that is taken twice (the sample came before the
    /// next read) is one reading: the voltage over stock still stops the step
    /// at the second reading of the driver, not at the first one seen twice.
    #[test]
    fn one_reading_of_the_driver_taken_twice_is_not_two_in_a_row() {
        let (s, dir) = app("amd-twice");
        let (mut load, seen) = amd_fast();
        load.twice = true;
        let rec = tune_card(&s, demo::AMD_CARD, Goal::Faster, Box::new(load));
        let c = rec.ceiling.clone().expect("a ceiling from the stock readings");
        let first = &rec.tried[0];
        assert!(!first.held && first.why.as_deref().unwrap().starts_with("the voltage went above stock: "), "{first:?}");
        let over: Vec<_> = lock(&seen).iter().copied().filter(|(_, v)| *v > c.max_mv + c.tolerance_mv).collect();
        assert_eq!(over.len(), 2, "two readings of the driver over the ceiling: {over:?}");
        assert_eq!(amd_values(&s), AMD_STOCK);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The demo AMD card's stock: highest core clock 2430 MHz, no offsets.
    const AMD_STOCK: (f64, f64, f64) = (demo::AMD_TOP, 0.0, 0.0);

    #[test]
    fn amd_faster_stops_the_core_at_the_first_step_over_stock_voltage() {
        let (s, dir) = app("amd-faster");
        let (load, seen) = amd_fast();
        let rec = tune_card(&s, demo::AMD_CARD, Goal::Faster, Box::new(load));
        // At stock the card ran at its top clock on its own curve.
        let c = rec.ceiling.clone().expect("a ceiling from the stock readings");
        let stock_mv = demo::amd_curve_mv(demo::AMD_TOP);
        assert!((c.max_mv - stock_mv).abs() < 1e-6, "{c:?}");
        assert_eq!(c.tolerance_mv, guard::VOLT_TOLERANCE_MV);
        // The first raised clock already runs at more voltage: the core stays.
        let first = &rec.tried[0];
        assert_eq!(first.setting, Setting::CoreClockMax);
        assert!(!first.held && first.why.as_deref().unwrap().starts_with("the voltage went above stock: "), "{first:?}");
        assert!(rec.tried.iter().all(|t| t.setting != Setting::CoreClockMax || !t.held));
        let stop = rec.volt_stop.clone().unwrap();
        assert!(stop.starts_with("The core can't be faster at stock voltage: "), "{stop}");
        assert!(stop.contains("at stock this card used at most 1,076 mV"), "{stop}");
        // Two readings in a row over the ceiling, no more: stock was back for the next.
        let over: Vec<_> = lock(&seen).iter().copied().filter(|(_, v)| *v > c.max_mv + c.tolerance_mv).collect();
        assert_eq!(over.len(), 2, "{over:?}");
        // The memory was still raised, at the core's stock clock.
        let r = rec.result.clone().expect("the memory's result");
        assert_eq!(r[&Setting::CoreClockMax], demo::AMD_TOP);
        assert!(r[&Setting::MemOffset] > 0.0, "{r:?}");
        assert!(rec.tried.iter().any(|t| t.setting == Setting::MemOffset && t.held));
        assert_eq!(amd_values(&s), AMD_STOCK);
        assert!(!s.gpu.is_held(demo::AMD_CARD));
        // The summary carries the ceiling and the stop.
        let sum = summary(&rec);
        assert_eq!(sum["volt_stop"], stop.as_str());
        assert!((sum["ceiling_mv"].as_f64().unwrap() - stock_mv).abs() < 1e-6);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn amd_efficient_on_a_card_that_holds_its_voltage_passes() {
        let (s, dir) = app("amd-efficient");
        let (load, seen) = amd_fast();
        let rec = tune_card(&s, demo::AMD_CARD, Goal::Efficient, Box::new(load));
        assert_eq!(rec.state, TuneState::Found, "{:?}", rec.reason);
        assert!(rec.confirmed && rec.volt_stop.is_none());
        let c = rec.ceiling.clone().unwrap();
        assert!(lock(&seen).iter().all(|(_, v)| *v <= c.max_mv + 1e-9));
        let r = rec.result.clone().unwrap();
        assert!(r[&Setting::Voltage] < 0.0 && r[&Setting::Voltage] >= demo::AMD_UNSTABLE_BELOW, "{r:?}");
        let note = rec.voltage_note.clone().unwrap();
        assert!(note.starts_with("Every reading with tuned values on the card was held against what it used at stock: at most 1,076 mV"), "{note}");
        assert_eq!(amd_values(&s), AMD_STOCK);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_voltage_that_creeps_up_during_a_step_stops_the_search() {
        let (s, dir) = app("creep");
        let mut load = Fast::new();
        load.creep_mv = 20.0;
        let t0 = Instant::now();
        let rec = tune(&s, Goal::Efficient, load);
        assert!(t0.elapsed() < Duration::from_secs(15), "stopped during the step, not at its end");
        assert_eq!(rec.state, TuneState::Failed, "{:?}", rec.reason);
        assert!(rec.result.is_none() && !rec.confirmed);
        let stop = rec.volt_stop.clone().unwrap();
        assert!(stop.starts_with("The voltage went above what this card uses at stock: "), "{stop}");
        assert!(stop.contains(" mV at 1,950 MHz; at stock this card used at most 923 mV"), "{stop}");
        let last = rec.tried.last().unwrap();
        assert!(!last.held && last.why.as_deref().unwrap().starts_with("the voltage went above stock"));
        assert_eq!(values(&s), (0.0, 3090.0, 0.0));
        assert!(!s.gpu.is_held("demo:gpu0"));
        // The step the watch stopped has no verdict on the card, and says why.
        let run = gpu_test::Store::of(&s).run(&s.gpu_test, &rec.id).unwrap();
        let st = run.steps.iter().find(|st| st.reason.as_deref().is_some_and(|r| r.starts_with("the voltage went above stock"))).unwrap();
        assert_eq!(st.state, candela_gputest::journal::State::NoVerdict);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn nvidia_without_a_readable_voltage_is_not_stopped() {
        let (s, dir) = app("no-voltage");
        let mut load = Fast::new();
        load.no_voltage = true;
        let rec = tune(&s, Goal::Efficient, load);
        assert_eq!(rec.state, TuneState::Found, "{:?}", rec.reason);
        assert_eq!(rec.result.unwrap()[&Setting::CoreOffset], 75.0);
        assert!(rec.ceiling.is_none() && rec.volt_stop.is_none());
        let note = rec.voltage_note.unwrap();
        assert_eq!(note, voltage_note(candela_gpu::Vendor::Nvidia, false));
        assert!(note.starts_with("This card's voltage can't be read; the clock offsets Candela uses don't change voltages"));
        // The cards' list says the same before a search.
        let card = cards::Card {
            id: "demo:gpu0".into(),
            name: "Demo NVIDIA GPU".into(),
            vendor: Some(CardVendor::Nvidia),
            identity: Default::default(),
            from: cards::From::Service,
        };
        let without = Sample { voltage_mv: None, ..Sample::default() };
        let v = voltage_view(&card, Some(&without));
        assert_eq!(v["readable"], false);
        assert_eq!(v["watched"], false);
        assert_eq!(v["note"], note.as_str());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_watch_puts_stock_back_before_the_step_hears_of_it() {
        let (s, dir) = app("watch");
        let ctx = crate::gpu::context(&s);
        let g = s.gpu.list(ctx).gpus.into_iter().find(|g| g.id == "demo:gpu0").unwrap();
        let stock = Stock::of(&g).unwrap();
        let guard = guard::Guard::new(Goal::Efficient, stock.clone());
        let mut tuned = stock.state();
        tuned.insert(Setting::CoreClockMax, 1950.0);
        tuned.insert(Setting::CoreOffset, 60.0);
        let hold = Arc::new(s.gpu.hold("demo:gpu0", ctx).unwrap());
        s.gpu.guarded_set(&hold, ctx, &guard, &stock.state(), &tuned).unwrap();
        let mut at_stock = guard::StockVolts::default();
        for _ in 0..4 {
            at_stock.add("medium", Some(1950.0), Some(900.0));
        }
        let ceiling = at_stock.ceiling(6.0).unwrap();
        let shared: session::Shared = Arc::new(std::sync::Mutex::new(session::VoltShared::new(
            session::Volts::Tuned(guard::VoltWatch::new(ceiling, Goal::Efficient)),
        )));
        let mut w = session::watch(&s, Arc::clone(&hold), guard, Arc::clone(&shared));
        let reading = |mv: f64| Sample { clock_mhz: Some(1950.0), voltage_mv: Some(mv), ..Sample::default() };
        assert_eq!(w(StepKind::Medium, &reading(880.0)), None);
        assert_eq!(w(StepKind::Medium, &reading(905.0)), None, "within the tolerance");
        assert_eq!(w(StepKind::Medium, &reading(907.0)), None, "one reading may be a peak");
        assert_eq!(values(&s), (60.0, 1950.0, 0.0));
        let why = w(StepKind::Medium, &reading(907.0)).unwrap();
        assert_eq!(why, "the voltage went above stock: 907 mV at 1,950 MHz; at stock this card used at most 900 mV");
        // Stock is on the card when the closure returns.
        assert_eq!(values(&s), (0.0, 3090.0, 0.0));
        let trip = lock(&shared).trip.take().unwrap();
        assert!(trip.1.is_ok());
        // Once: the watch is off until the session arms it again.
        assert_eq!(w(StepKind::Medium, &reading(990.0)), None);
        drop(w);
        drop(hold);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn covering_takes_values_between_stock_and_a_result_with_a_ceiling() {
        let (s, dir) = app("covering");
        let (load, _) = amd_fast();
        let rec = tune_card(&s, demo::AMD_CARD, Goal::Efficient, Box::new(load));
        let found = rec.result.clone().unwrap()[&Setting::Voltage];
        let recs = vec![rec];
        let at = |v: f64| {
            let mut m = candela_gpu::Values::default();
            m.set(candela_gpu::field(Setting::Voltage, Setting::Voltage.unit()), Some(v));
            m
        };
        assert!(covering(&recs, demo::AMD_CARD, &at(found)).is_some());
        assert!(covering(&recs, demo::AMD_CARD, &at(found / 2.0)).is_some());
        assert!(covering(&recs, demo::AMD_CARD, &at(found - 20.0)).is_none(), "beyond the result");
        assert!(covering(&recs, demo::AMD_CARD, &at(10.0)).is_none(), "the other way");
        assert!(covering(&recs, demo::AMD_CARD, &at(0.0)).is_none(), "stock is nothing to watch");
        assert!(covering(&recs, "demo:gpu0", &at(found)).is_none());
        let mut without = recs.clone();
        without[0].ceiling = None;
        assert!(covering(&without, demo::AMD_CARD, &at(found)).is_none(), "no ceiling, nothing to hold against");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Values that failed (wrong results, a hang) are kept for the card and its
    /// driver: the next search counts them as failed without writing them, and
    /// tries nothing beyond them; cleared, they are tried again.
    #[test]
    fn failed_values_are_kept_and_never_tried_again() {
        let (s, dir) = app("failed-kept");
        let mut load = Fast::new();
        load.at_step = Some((candidate_step(3), AtStep::Hang));
        let rec = tune(&s, Goal::Efficient, load);
        let driver = rec.made.as_ref().and_then(|m| m.driver.clone());
        assert!(driver.is_some(), "{:?}", rec.made);
        assert_eq!(summary(&rec)["made_with"], "driver fake 1.0");
        let store = TuneStore::of(&s);
        let list = failed::all(&store, &s.gpu_tune);
        assert_eq!(list.len(), 1, "{list:?}");
        assert_eq!((list[0].values[0].setting, list[0].values[0].value), (Setting::CoreOffset, 90.0));
        assert_eq!(list[0].driver, driver);
        assert!(list[0].why.contains("stopped answering"), "{}", list[0].why);
        assert_eq!(list[0].record_id, rec.id);

        // The next search: +90 hung the card, so nothing within three fine
        // steps below it is written, and nothing beyond it.
        let rec = tune(&s, Goal::Efficient, Fast::new());
        let tried: Vec<(f64, bool)> = rec.tried.iter().map(|t| (t.value, t.held)).collect();
        assert_eq!(tried, [(30.0, true), (60.0, false), (45.0, false)]);
        assert!(rec.tried[1].why.as_deref().unwrap().starts_with("failed before"), "{:?}", rec.tried[1]);
        let run = gpu_test::Store::of(&s).run(&s.gpu_test, &rec.id).unwrap();
        let written: std::collections::BTreeSet<_> = run.steps.iter().filter_map(|st| st.label.as_deref()).filter(|l| l.contains("core clock offset")).collect();
        assert_eq!(written.into_iter().collect::<Vec<_>>(), ["core clock offset +30 MHz, core clock limit 1950 MHz"]);
        assert_eq!(rec.state, TuneState::Nothing, "+30 less the margin is stock: {:?}", rec.reason);

        // Cleared: tried again (and +120's wrong results are kept this time).
        assert_eq!(failed::clear(&store, &s.gpu_tune, "demo:gpu0").unwrap(), 1);
        let rec = tune(&s, Goal::Efficient, Fast::new());
        assert_eq!(rec.result.as_ref().unwrap()[&Setting::CoreOffset], 75.0);
        let list = failed::all(&store, &s.gpu_tune);
        assert_eq!(list.len(), 1, "{list:?}");
        assert_eq!(list[0].values[0].value, 120.0);
        // Kept with the clock limit it ran under.
        assert_eq!(list[0].text, "core clock offset +120 MHz (with core clock limit 1950 MHz)");
        let with = list[0].with.clone().unwrap();
        assert_eq!((with.len(), with[0].setting, with[0].value), (1, Setting::CoreClockMax, 1950.0));
        assert!(list[0].why.contains("wrong"), "{}", list[0].why);
        // Another driver version: a list of its own.
        let at_120 = rec.stock.complete(&[(Setting::CoreOffset, 120.0)].into_iter().collect());
        assert!(failed::blocking(&list, "demo:gpu0", driver.as_deref(), &rec.stock, &at_120).is_some());
        assert!(failed::blocking(&list, "demo:gpu0", Some("another"), &rec.stock, &at_120).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A result that holds values that failed since isn't confirmed again.
    #[test]
    fn a_confirmation_of_values_that_failed_is_refused() {
        let (s, dir) = app("failed-confirm");
        let rec = tune(&s, Goal::Efficient, Fast::new());
        let result = rec.result.clone().unwrap();
        let store = TuneStore::of(&s);
        failed::clear(&store, &s.gpu_tune, "demo:gpu0").unwrap();
        failed::add(
            &store,
            &s.gpu_tune,
            failed::Failed {
                card_id: "demo:gpu0".into(),
                driver: rec.made.as_ref().and_then(|m| m.driver.clone()),
                values: failed::changed(&rec.stock, &[(Setting::CoreOffset, result[&Setting::CoreOffset])].into_iter().collect()),
                with: None,
                text: "core clock offset +75 MHz".into(),
                why: "the card stopped answering".into(),
                hung: None,
                at_ms: 0,
                record_id: "x".into(),
            },
        );
        let body = StartBody { card: "demo:gpu0".into(), goal: "efficient".into(), game_minutes: None, end_with: None, confirm: Some(rec.id.clone()), reset_first: false, length: None };
        let e = start_tune(&s, &body, Goal::Efficient, Some(Box::new(Fast::new()))).unwrap_err();
        assert!(format!("{e:?}").contains("failed on this card before"), "{e:?}");
        assert!(!s.gpu.is_held("demo:gpu0"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Offsets another tool left on the card stop the search before it
    /// measures them as stock, unless the user asks for stock first.
    #[test]
    fn another_tools_offsets_stop_a_search_unless_stock_goes_first() {
        let (s, dir) = app("foreign");
        let ctx = crate::gpu::context(&s);
        let other = candela_gpu::Values { core_offset_mhz: Some(100.0), ..candela_gpu::Values::default() };
        s.gpu.change("demo:gpu0", &other, ctx).unwrap();
        let body = StartBody { card: "demo:gpu0".into(), goal: "efficient".into(), game_minutes: None, end_with: None, confirm: None, reset_first: false, length: None };
        let e = start_tune(&s, &body, Goal::Efficient, Some(Box::new(Fast::new()))).unwrap_err();
        let text = format!("{e:?}");
        assert!(text.contains("values Candela didn't set (core clock offset +100 MHz)"), "{text}");
        assert!(text.contains("409"), "{text}");
        assert!(!s.gpu.is_held("demo:gpu0"));
        // Candela's own values on the card are no other tool's.
        let reading = s.gpu.list(ctx).gpus.into_iter().find(|g| g.id == "demo:gpu0").unwrap();
        let stock = Stock::of(&reading).unwrap();
        assert_eq!(foreign(&reading, &stock, None).as_deref(), Some("core clock offset +100 MHz"));
        assert_eq!(foreign(&reading, &stock, Some(&other)), None);
        // Asked for: the search puts stock first and runs.
        let body = StartBody { reset_first: true, ..body };
        start_tune(&s, &body, Goal::Efficient, Some(Box::new(Fast::new()))).unwrap();
        let t = lock(&s.gpu_test.run).as_mut().unwrap().thread.take().unwrap();
        t.join().unwrap();
        assert_eq!(values(&s), (0.0, 3090.0, 0.0), "stock at the end");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// With an offset on the card at the start, the clock limit's span is read
    /// again once stock is on it. Worked out from -100 MHz the lowest clock
    /// would be 670: the driver lowers it by 30 at most (600 at stock), and the
    /// guard would stop the search on the difference.
    #[test]
    fn a_search_reads_the_clock_span_again_at_stock() {
        for offset in [-100.0, 100.0] {
            let (s, dir) = app(&format!("span-again-{offset}"));
            let ctx = crate::gpu::context(&s);
            let other = candela_gpu::Values { core_offset_mhz: Some(offset), ..candela_gpu::Values::default() };
            s.gpu.change("demo:gpu0", &other, ctx).unwrap();
            let body = StartBody { card: "demo:gpu0".into(), goal: "efficient".into(), game_minutes: None, end_with: None, confirm: None, reset_first: true, length: None };
            start_tune(&s, &body, Goal::Efficient, Some(Box::new(Fast::new()))).unwrap();
            let t = lock(&s.gpu_test.run).as_mut().unwrap().thread.take().unwrap();
            t.join().unwrap();
            let rec = TuneStore::of(&s).all(&s.gpu_tune).remove(0);
            assert_eq!(rec.state, TuneState::Found, "{offset}: {:?}", rec.reason);
            let l = &rec.stock.limits[&Setting::CoreClockMax];
            assert_eq!((l.min, l.max, l.stock), (600.0, 3090.0, 3090.0), "{offset}");
            assert_eq!(values(&s), (0.0, 3090.0, 0.0), "stock at the end");
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// A driver that takes NVIDIA's clock limit and doesn't act on it: every
    /// "Efficient" step would be an overclock by the offset. The search sees
    /// the clock above the limit, puts stock back and ends.
    #[test]
    fn a_clock_limit_the_driver_ignores_ends_the_search() {
        let (s, dir) = app("limit-ignored");
        let mut load = Fast::new();
        load.ignores_limit = true;
        let rec = tune(&s, Goal::Efficient, load);
        assert_eq!(rec.state, TuneState::Failed, "{:?}", rec.reason);
        let why = rec.reason.clone().unwrap();
        assert!(why.starts_with("the card ran above its clock limit: 1,980 MHz with a limit of 1,950. "), "{why}");
        assert!(why.ends_with("Candela put stock back at once and stopped"), "{why}");
        assert!(rec.result.is_none() && rec.apply().is_empty() && !rec.confirmed);
        // The first value was the last: the search didn't walk on.
        assert_eq!(rec.tried.iter().map(|t| (t.value, t.held)).collect::<Vec<_>>(), [(30.0, false)]);
        assert_eq!(values(&s), (0.0, 3090.0, 0.0));
        assert!(!s.gpu.is_held("demo:gpu0"));
        let run = gpu_test::Store::of(&s).run(&s.gpu_test, &rec.id).unwrap();
        assert!(run.steps.iter().any(|st| st.reason.as_deref() == Some("the card ran above its clock limit: 1,980 MHz with a limit of 1,950: stock is back")));
        // No overclock is noted as a failed value of the card.
        assert!(failed::all(&TuneStore::of(&s), &s.gpu_tune).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// An offset that failed without a clock limit ("Faster") is tried under
    /// one ("Efficient"): another part of the curve.
    #[test]
    fn an_offset_that_failed_in_faster_is_still_tried_under_a_limit() {
        let (s, dir) = app("failed-context");
        let mut load = Fast::new();
        load.no_mem_temp = true;
        tune(&s, Goal::Faster, load);
        let list = failed::all(&TuneStore::of(&s), &s.gpu_tune);
        assert_eq!(list.len(), 1, "{list:?}");
        assert_eq!((list[0].text.as_str(), list[0].with.as_ref().map(Vec::len)), ("core clock offset +120 MHz", Some(0)));
        let rec = tune(&s, Goal::Efficient, Fast::new());
        let at_120 = rec.tried.iter().find(|t| t.value == 120.0).unwrap();
        assert_eq!(at_120.why.as_deref(), Some("1 wrong result"), "tried, not skipped: {at_120:?}");
        // The other way round it is blocked: no limit asks more than a limit.
        let rec = tune(&s, Goal::Faster, Fast::new());
        let at_120 = rec.tried.iter().find(|t| t.value == 120.0 && t.setting == Setting::CoreOffset).unwrap();
        assert!(at_120.why.as_deref().unwrap().starts_with("failed before"), "{at_120:?}");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A "Balanced" step that fails is noted as the offset under that limit,
    /// not as the lowered limit: lower limits stay open, and the offset goes
    /// one step back for the confirmation.
    #[test]
    fn a_failed_balance_step_is_noted_as_the_whole_set() {
        let (s, dir) = app("balance-set");
        let mut load = Fast::new();
        // Five candidates (the one that fails is one step, so 17 steps), the
        // limit as it is, then 60 MHz lower.
        load.fail_steps = vec![candidate_step(1) + 17 + candidate_len(search::Check::Balance)];
        let rec = tune(&s, Goal::Balanced, load);
        assert!(rec.confirmed, "{:?} {:?}", rec.state, rec.reason);
        let r = rec.result.clone().unwrap();
        assert_eq!((r[&Setting::CoreOffset], r[&Setting::CoreClockMax]), (60.0, 1950.0));
        let list = failed::all(&TuneStore::of(&s), &s.gpu_tune);
        let set = list.iter().find(|f| f.text.contains("1890")).unwrap_or_else(|| panic!("{list:?}"));
        assert_eq!(set.text, "core clock offset +75 MHz (with core clock limit 1890 MHz)");
        assert_eq!(set.values.iter().map(|v| v.setting).collect::<Vec<_>>(), [Setting::CoreOffset]);
        let at = |offset: f64, limit: f64| rec.stock.complete(&[(Setting::CoreOffset, offset), (Setting::CoreClockMax, limit)].into_iter().collect());
        assert!(!set.covers(&rec.stock, &at(60.0, 1830.0)) && !set.covers(&rec.stock, &at(75.0, 1830.0)), "lower limits stay open");
        assert!(set.covers(&rec.stock, &at(75.0, 1950.0)));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Power, clock and temperature always, the voltage and the pins once they
    /// were there: gone for 10 s, they end a search; a gap doesn't.
    #[test]
    fn a_search_needs_its_readings() {
        let all = Sample { power_w: Some(400.0), clock_mhz: Some(2800.0), temp_c: Some(60.0), voltage_mv: Some(1050.0), pin_a: Some(6.0), ..Sample::default() };
        type Without = fn(&mut Sample);
        let gone: [(&str, Without); 5] = [
            ("power", |r| r.power_w = None),
            ("clock", |r| r.clock_mhz = None),
            ("temperature", |r| r.temp_c = None),
            ("voltage", |r| r.voltage_mv = None),
            ("power plug's currents", |r| r.pin_a = None),
        ];
        for (what, take) in gone {
            let mut n = session::Needed::default();
            let mut look = |s: i64, without: bool| {
                let mut r = Sample { at_ms: s * 1000, ..all };
                if without {
                    take(&mut r);
                }
                n.look(&r)
            };
            assert!(look(0, false).is_none() && look(1, true).is_none() && look(10, true).is_none());
            assert!(look(10, false).is_none() && look(12, true).is_none() && look(21, true).is_none(), "{what}: a gap starts again");
            assert_eq!(look(22, true), Some(format!("the card's {what} couldn't be read for 10 s, and a search needs it")));
        }
        // A card that never read its voltage or its pins is searched without.
        let mut n = session::Needed::default();
        assert!((0..60).all(|s| n.look(&Sample { at_ms: s * 1000, voltage_mv: None, pin_a: None, ..all }).is_none()));

        assert_eq!(session::unread(Some(&all)), None);
        assert_eq!(
            session::unread(Some(&Sample { power_w: None, temp_c: None, ..all })).as_deref(),
            Some("Not started: the card's power and temperature can't be read now, and a search needs its power, clock and temperature")
        );
        assert!(session::unread(None).unwrap().starts_with("Not started: the card's power, clock and temperature can't"));
    }

    /// The page's graph: one group for each value on the card, in turn.
    #[test]
    fn a_searchs_graph_has_a_group_for_each_value() {
        let (s, dir) = app("groups");
        tune(&s, Goal::Efficient, Fast::new());
        let log = Arc::clone(&lock(&s.gpu_test.run).as_ref().unwrap().log);
        let view = serde_json::to_value(lock(&log).view("r", "demo:gpu0", 0)).unwrap();
        let groups: Vec<String> = view["groups"].as_array().unwrap().iter().map(|g| format!("{} {} {}", g["kind"].as_str().unwrap(), g["text"].as_str().unwrap(), g["state"].as_str().unwrap())).collect();
        let want = [
            "stock Stock held",
            "try +30 MHz · 1950 MHz held",
            "try +60 MHz · 1950 MHz held",
            "try +90 MHz · 1950 MHz held",
            "try +120 MHz · 1950 MHz failed",
            "try +105 MHz · 1950 MHz held",
            "confirm +75 MHz · 1950 MHz held",
            "result +75 MHz · 1950 MHz held",
            "stock Stock held",
        ];
        assert_eq!(groups, want);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Stock goes on the card before the load starts and takes its references.
    #[test]
    fn stock_is_on_the_card_before_the_load_starts() {
        let (s, dir) = app("stock-first");
        let ctx = crate::gpu::context(&s);
        let other = candela_gpu::Values { core_offset_mhz: Some(100.0), ..candela_gpu::Values::default() };
        s.gpu.change("demo:gpu0", &other, ctx).unwrap();
        let seen = Arc::new(std::sync::Mutex::new(None));
        let (st, at) = (Arc::clone(&s), Arc::clone(&seen));
        let mut load = Fast::new();
        load.at_start = Some(Box::new(move || *lock(&at) = Some(values(&st))));
        let body = StartBody { card: "demo:gpu0".into(), goal: "efficient".into(), game_minutes: None, end_with: None, confirm: None, reset_first: true, length: None };
        start_tune(&s, &body, Goal::Efficient, Some(Box::new(load))).unwrap();
        let t = lock(&s.gpu_test.run).as_mut().unwrap().thread.take().unwrap();
        t.join().unwrap();
        assert_eq!(*lock(&seen), Some((0.0, 3090.0, 0.0)), "the load started on the stock card");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// "Efficient" where only the smallest step holds: less the margin that
    /// is stock under a clock limit, which is no undervolt.
    #[test]
    fn efficient_with_nothing_but_the_limit_finds_nothing() {
        let (s, dir) = app("limit-only");
        let mut load = Fast::new();
        load.unstable_above = 20.0;
        let rec = tune(&s, Goal::Efficient, load);
        assert_eq!(rec.tried.iter().map(|t| (t.value, t.held)).collect::<Vec<_>>(), [(30.0, false), (15.0, true)]);
        assert_eq!(rec.state, TuneState::Nothing, "{:?}", rec.reason);
        assert!(rec.reason.as_deref().unwrap().starts_with("No value beyond stock held"), "{:?}", rec.reason);
        assert!(rec.result.is_none() && rec.apply().is_empty() && !rec.confirmed);
        let run = gpu_test::Store::of(&s).run(&s.gpu_test, &rec.id).unwrap();
        assert!(!run.steps.iter().any(|st| st.label.as_deref().is_some_and(|l| l.contains("confirmation"))), "nothing to confirm");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Confirmations that fail all the way back: no result, and nothing to
    /// apply. Each starts further back: one step, two, then (four would land
    /// on stock) the last step above it.
    #[test]
    fn failed_confirmations_end_with_no_result() {
        let (s, dir) = app("confirm-thrice");
        let mut load = Fast::new();
        // Each confirmation stops at its first step.
        load.fail_steps = (0..4).map(|n| candidate_step(6) + n).collect();
        let rec = tune(&s, Goal::Efficient, load);
        let why = rec.reason.clone().unwrap();
        assert!(why.starts_with("Neither the value found nor the ones below it passed the confirmation"), "{why}");
        assert!(rec.result.is_none() && rec.apply().is_empty() && !rec.confirmed);
        // +75, one step back, two more, then the last step above stock: all
        // four are failed values.
        let list = failed::all(&TuneStore::of(&s), &s.gpu_tune);
        let offsets: Vec<f64> = list.iter().map(|f| f.values[0].value).collect();
        assert_eq!(offsets, [120.0, 75.0, 60.0, 30.0, 15.0]);
        assert_eq!(values(&s), (0.0, 3090.0, 0.0));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A walk that reaches its end with nothing failed
    /// says so: the card's edge wasn't found.
    #[test]
    fn a_walk_that_ends_at_its_bound_says_so() {
        let (s, dir) = app("bound");
        let mut load = Fast::new();
        load.unstable_above = 5000.0;
        let rec = tune(&s, Goal::Efficient, load);
        assert_eq!(rec.state, TuneState::Found, "{:?}", rec.reason);
        assert_eq!(rec.tried.last().map(|t| (t.value, t.held)), Some((300.0, true)));
        // The demo's card is read under this load: a tenth below stock's voltage
        // at most, not +300 less the margin.
        assert_eq!(rec.result.as_ref().unwrap()[&Setting::CoreOffset], 240.0);
        let note = "The search stopped at core clock offset +300 MHz, as far as this search goes, with nothing failed: this card's edge wasn't found, so the result stays well short of that value.";
        assert_eq!(rec.notes, [note]);
        assert_eq!(summary(&rec)["notes"][0], note);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A crash journal whose card isn't listed any more: nothing to put back,
    /// so the journal goes (later starts aren't skipped), and the note says so
    /// and can be dismissed.
    #[test]
    fn a_crash_journal_of_a_card_that_is_gone_is_dropped() {
        let (s, dir) = app("recover-gone");
        let ctx = crate::gpu::context(&s);
        let g = s.gpu.list(ctx).gpus.into_iter().find(|g| g.id == "demo:gpu0").unwrap();
        let stock = Stock { card: "demo:gone".into(), ..Stock::of(&g).unwrap() };
        let mut tuned = stock.state();
        tuned.insert(Setting::CoreClockMax, 1950.0);
        tuned.insert(Setting::CoreOffset, 60.0);
        let a = Active { record_id: "1".into(), card_id: "demo:gone".into(), goal: Goal::Efficient, stock, now: tuned, at_ms: 1 };
        TuneStore::of(&s).write_active(&s.gpu_tune, &a).unwrap();
        recover(&s);
        assert!(skip_apply(&s).is_some(), "this start is skipped");
        assert!(lock(&s.gpu_tune.start_note).as_deref().unwrap().ends_with("Candela is putting the stock values back and didn't apply saved values at this start."));
        let until = Instant::now() + Duration::from_secs(30);
        while TuneStore::of(&s).read_active(&s.gpu_tune).is_some() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(TuneStore::of(&s).read_active(&s.gpu_tune).is_none(), "the journal is dropped");
        let until = Instant::now() + Duration::from_secs(30);
        let said = || lock(&s.gpu_tune.start_note).clone().unwrap_or_default();
        while !said().contains("isn't listed any more") && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(said().contains("That card isn't listed any more, so there was nothing to put back."), "{}", said());
        assert!(!said().contains("put the stock values back"), "{}", said());
        // The demo card was never touched.
        assert_eq!(values(&s), (0.0, 3090.0, 0.0));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The saved values a search left off the card are offered again while
    /// the card is still at stock.
    #[test]
    fn saved_values_a_search_left_off_are_offered_while_the_card_is_at_stock() {
        let (s, dir) = app("saved-left");
        let mut rec = tune(&s, Goal::Efficient, Fast::new());
        let ctx = crate::gpu::context(&s);
        let reading = || s.gpu.list(ctx).gpus.into_iter().find(|g| g.id == "demo:gpu0").unwrap();
        assert_eq!(saved_left(std::slice::from_ref(&rec), "demo:gpu0", &reading(), &rec.stock), None, "nothing was on the card");
        let saved: BTreeMap<String, f64> = [("core_offset_mhz".to_string(), 45.0)].into_iter().collect();
        rec.saved_at_start = Some(saved.clone());
        assert_eq!(saved_left(std::slice::from_ref(&rec), "demo:gpu0", &reading(), &rec.stock), Some(saved));
        // Back on the card: nothing to offer.
        let again = candela_gpu::Values { core_offset_mhz: Some(45.0), ..candela_gpu::Values::default() };
        s.gpu.change("demo:gpu0", &again, ctx).unwrap();
        assert_eq!(saved_left(std::slice::from_ref(&rec), "demo:gpu0", &reading(), &rec.stock), None);
        assert_eq!(tested_text(40), "40 seconds");
        assert_eq!(tested_text(700), "12 minutes");
        let _ = std::fs::remove_dir_all(dir);
    }
}
