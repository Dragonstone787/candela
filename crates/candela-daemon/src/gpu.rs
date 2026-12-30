//! GPU tuning (the `candela-gpu` crate): the power limit and the core and memory
//! clock offsets of NVIDIA (NVML) and AMD (ADLX, experimental) graphics cards,
//! and what else each vendor's interface offers: NVIDIA's core clock limit and
//! target temperature, AMD's current limit, core voltage, minimum core clock
//! and fan tuning.
//!
//! - `GET /api/gpu`: every GPU with its values, the card's limits, and whether
//!   each value can be changed now (admin mode, experimental drivers).
//! - `PUT /api/gpu`: `{"apply_at_start": bool, "apply_after_sleep": bool}`,
//!   either or both.
//! - `PUT /api/gpu/{id}`: `{"power_limit_w"|"power_limit_pct", "core_offset_mhz",
//!   "mem_offset_mhz", "core_clock_max_mhz", "temp_target_c", "tdc_limit_pct",
//!   "voltage_mv", "core_clock_min_mhz", "zero_rpm", "fan_min_rpm",
//!   "fan_target_rpm", "fan_acoustic_limit_mhz"}`, any of them (see
//!   `candela_gpu::Values`). NVIDIA's `"core_clock_max_mhz": null` is no
//!   limit; a number is always a limit at that clock.
//! - `POST /api/gpu/{id}/reset`: the driver defaults; `{"factory": true}`: AMD's
//!   own reset of all its tuning.
//! - `POST /api/gpu/{id}/keep` and `.../revert`: keep or undo a change made on
//!   trial (`"confirm_s"` in the `PUT`), which is undone by itself unless kept in
//!   time, like a display resolution change; only a kept change is saved for
//!   "Apply at start". A write-back the driver refuses isn't taken for done: the
//!   card is listed under `revert_failed` with the error, tried again a few times
//!   by itself, and `.../revert` tries again at once (`.../keep` leaves the card as
//!   it is). A write-back counts only when the card reads back what was asked
//!   (within its step). What a trial writes back is noted on disk before the
//!   change goes out ([`journal`]): after a crash or kill of Candela in the same
//!   boot, the next start writes it back and says so (`journal_restored`).
//!   Changes, undos, resets and profiles' presets of one card never interleave
//!   ([`with_card`]). A change of several values is one unit: when the driver
//!   refuses one, the ones written before it are put back
//!   (`candela_gpu::tuning::execute`), and nothing of it is saved or put on
//!   trial; a value that couldn't be put back is noted under `revert_failed`
//!   and tried again like a trial's write-back ([`put_back_left`]).
//!
//! Candela never overwrites what is on a card by itself. At start it doesn't even
//! open the GPU drivers, unless the user turned on "Apply at start", and then it
//! writes only the values they saved. The drivers open when the GPU page asks and
//! close again two minutes after its last request. Every change comes from this
//! PC (never the network), is checked against the card's own limits and read back.
//!
//! - `POST /api/gpu/{id}/keep-stock`: after stock was put back by itself (a
//!   driver reset, a wake, a lost card: `stock_back` in `GET /api/gpu`), keeps
//!   it: the card's saved clock and voltage values are forgotten.
//!
//! "Apply at start" doesn't apply the values after the PC went down while they
//! were on the card (a crash, a freeze, a power cut) without Candela seeing a clean
//! end: once, saying why (see [`marker`]). After a driver reset, a wake from
//! sleep, a lost card, a driver install or a card restarted, or a start after
//! Candela or the PC stopped while tuned values were on a card, stock clocks go
//! back on it and the user is asked whether to apply them again (see
//! [`stock_back`]). With "Apply again after sleep" on (off by default), a wake
//! doesn't end with that question: once the driver settled and stock is back,
//! the saved values go on again through the steps of "Apply at start", its
//! watch window and lock-out included ([`after_wake`]).
//!
//! More guards (docs/protocols/gpu-tuning-safety-survey.md, section 7):
//!
//! - **The driver and card values were made with** ([`candela_gpu::MadeWith`])
//!   are kept with the saved values, each preset and each tuning result.
//!   "Apply at start" and profiles don't apply values made with another driver
//!   or on another card: the card's note asks ("Apply anyway", "Re-run the
//!   confirmation", "Keep stock"). Values saved before Candela kept the driver
//!   take the one they first meet as theirs.
//! - **The start guard** ([`start_guard`]): "Apply at start" waits 20 s after
//!   the service starts, watches the minute after it applies, and goes off
//!   after a driver failure or a PC that went down in that minute, or after
//!   two unclean ends of boots it applied in; `--no-gpu-apply` or a file
//!   `no-gpu-apply` next to the configuration skips every GPU value at start.
//! - **The crash watcher runs while tuned values are on a card** ([`watch`]),
//!   which also notices a driver installed or a card restarted.
//! - **GPU to stock** ([`emergency`]): `POST /api/gpu/stock`, a hotkey, the
//!   tray app's menu and `candela gpu-stock` put every card back to stock.
//!
//! - `POST /api/gpu/{id}/accept-driver`: the card's note says its values were
//!   made with another driver or card; the user accepts them for this one
//!   ("Apply anyway"): its saved values and presets count as made with it now.
//! - `POST /api/gpu/stock`: every card back to stock ([`emergency`]).

use crate::state::{AppState, lock};
use crate::web::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc};
use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use candela_gpu::{Context, Done, Refusal, Service, Values};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub(crate) mod emergency;
mod import;
mod journal;
pub(crate) mod marker;
mod presets;
pub use presets::{apply_known, has as has_preset, refusals};
pub mod profile;
pub(crate) mod start_guard;
pub(crate) mod stock_back;
pub(crate) mod volt_watch;
pub(crate) mod watch;

/// GPU tuning's state in the service, beside [`candela_gpu::Service`].
#[derive(Default)]
pub struct Tuning {
    /// Why "Apply at start" didn't apply the values at this start (the PC went
    /// down while they were on a card), until values are applied or the setting
    /// switched.
    pub(crate) start_skipped: Mutex<Option<String>>,
    /// Changes on trial, by GPU id: undone unless kept in time.
    trials: Mutex<BTreeMap<String, Trial>>,
    /// Numbers the trials, so a timer only undoes its own.
    serial: AtomicU64,
    /// Write-backs that didn't take, by GPU id: the card may still have the
    /// values on trial.
    failed: Mutex<BTreeMap<String, Failed>>,
    /// Profiles' GPU presets on the cards ([`profile`]).
    profiles: profile::ProfileTuning,
    /// Stock put back after a driver reset, a wake or a lost card ([`stock_back`]).
    stock_back: stock_back::StockBack,
    /// What trials and profiles' presets write back, as on disk ([`journal`]).
    journal: Mutex<journal::Journal>,
    /// What this start wrote back from the journal, for the page.
    journal_restored: Mutex<Option<String>>,
    /// One lock per card: a change, an undo, a reset and a profile's preset
    /// of one card go one after the other ([`with_card`]).
    cards: Mutex<BTreeMap<String, Arc<Mutex<()>>>>,
    /// The service's state, for code that only has a reference ([`watch`]).
    me: std::sync::OnceLock<std::sync::Weak<AppState>>,
    /// The thread that follows the tuned cards runs ([`watch`]).
    following: std::sync::atomic::AtomicBool,
    /// What the last reading said of each tuned card ([`watch`]).
    seen: Mutex<BTreeMap<String, watch::Seen>>,
    /// Writes of values going on now ([`watch::writing`]).
    writing: std::sync::atomic::AtomicUsize,
    /// "Apply at start" wrote these cards at this time: its watch window
    /// ([`start_guard`]).
    start_window: Mutex<Option<(Instant, Vec<String>)>>,
    /// The start switch is on: why ([`start_guard::switch`]).
    start_switch: Mutex<Option<String>>,
    /// When the PC last woke from sleep ([`after_wake`] waits from then).
    last_wake: Mutex<Option<Instant>>,
    /// What "Apply again after sleep" did after the last wake, for the page:
    /// `{at_ms, applied, text}`.
    after_sleep: Mutex<Option<Value>>,
    /// The open watch window is "Apply again after sleep"'s, not "Apply at
    /// start"'s (for the words when it switches them off).
    window_after_sleep: std::sync::atomic::AtomicBool,
    /// "GPU to stock" was asked since this start: "Apply at start", if it
    /// still waits, writes nothing ([`start_left`]).
    pub(crate) to_stock: std::sync::atomic::AtomicBool,
}

/// Runs `f` while no other change, undo, reset or profile's preset of card
/// `id` runs: a check ("does a trial wait?") and the change it allows can't
/// be split by another request or a timer.
pub(crate) fn with_card<T>(st: &AppState, id: &str, f: impl FnOnce() -> T) -> T {
    let card = Arc::clone(lock(&st.gpu_tuning.cards).entry(id.to_string()).or_default());
    let _only = lock(&*card);
    f()
}

impl Tuning {
    /// Why "Apply at start" skipped the values at this start, if it did.
    pub fn start_skipped(&self) -> Option<String> {
        lock(&self.start_skipped).clone()
    }
}

/// The longest a change may wait to be kept, in seconds.
pub const MAX_CONFIRM_S: u64 = 60;

/// A change on trial.
struct Trial {
    serial: u64,
    /// What the card had before the first change on trial: written back to undo.
    previous: Values,
    /// The changes on trial, in order: saved for "Apply at start" when kept.
    changes: Vec<Done>,
    /// A change on trial set clock or voltage values: kept, it answers a
    /// stock-back note ([`stock_back::answers`]).
    answers: bool,
    /// The last change was a preset's: which one, and the values it had then. Kept, the
    /// preset is one that was applied and kept.
    preset: Option<(String, Values)>,
    /// When it is undone unless kept.
    until: Instant,
}

/// A write-back of a trial's values that didn't take.
struct Failed {
    /// Numbers it like a trial, so a retry timer only tries its own.
    serial: u64,
    /// What is still to write back (values that did go back are left out).
    previous: Values,
    /// Why the last try failed.
    error: String,
    /// Tries so far.
    tries: u32,
    /// When the next automatic try is due; none after the last of [`RETRY_AFTER`].
    next: Option<Instant>,
}

/// How long after a failed write-back it is tried again by itself, try by try.
const RETRY_AFTER: [Duration; 3] = [
    Duration::from_secs(5),
    Duration::from_secs(30),
    Duration::from_secs(120),
];

/// The values to write back to undo `done`: what the card had before, for each
/// value a write was sent for.
fn previous_values(done: &Done) -> Values {
    let mut previous = Values::default();
    let Some(before) = &done.before else {
        return previous;
    };
    for r in done.results.iter().filter(|r| r.written) {
        if let Some(range) = before
            .control(r.setting)
            .and_then(candela_gpu::Control::range)
        {
            previous.set(r.field, Some(range.current));
        }
    }
    previous
}

/// Before a change on trial of GPU `id` with `values`: notes on disk what its
/// undo writes back ([`journal`]): the values from before of a trial already
/// running, and what the card has now for the values `values` changes beyond
/// those. Nothing goes on trial unless the note is on disk. Run under
/// [`with_card`], before the change.
fn journal_before(st: &AppState, id: &str, values: &Values, ctx: Context) -> Result<(), ApiError> {
    let mut previous = lock(&st.gpu_tuning.trials)
        .get(id)
        .map(|t| t.previous.clone())
        .unwrap_or_default();
    add_values_now(st, id, Some(values), ctx, &mut previous);
    if previous.is_empty() {
        return Ok(());
    }
    journal::note_trial(st, id, &previous).map_err(|e| {
        ApiError::internal(format!(
            "the values to go back to can't be noted on disk, so nothing is tried: {e}"
        ))
    })
}

/// Adds to `previous` what GPU `id` has now (a reading at most a second old)
/// for each value of `values` it doesn't hold yet (`None`: every value the
/// card has, what a reset may write). A card that isn't there adds nothing.
pub(super) fn add_values_now(st: &AppState, id: &str, values: Option<&Values>, ctx: Context, previous: &mut Values) {
    let Some(gpu) = st.gpu.list(ctx).gpus.into_iter().find(|g| g.id == id) else {
        return;
    };
    for setting in candela_gpu::Setting::ALL {
        let field = gpu.field(setting);
        if values.is_some_and(|v| v.get(field).is_none()) || previous.get(field).is_some() {
            continue;
        }
        if let Some(range) = gpu.control(setting).and_then(candela_gpu::Control::range) {
            previous.set(field, Some(range.current));
        }
    }
}

/// After a change on trial of GPU `id`: the journal holds exactly what its
/// undo writes back now, or nothing when no trial runs (nothing was written).
fn journal_after(st: &AppState, id: &str) {
    let previous = lock(&st.gpu_tuning.trials).get(id).map(|t| t.previous.clone());
    match previous {
        Some(p) => {
            if let Err(e) = journal::note_trial(st, id, &p) {
                tracing::warn!("GPU {id}: can't update the journal of values to write back: {e}");
            }
        }
        None => journal::forget_trial(st, id),
    }
}

/// Puts `done` on trial on GPU `id` for `secs` seconds: undone unless kept by then.
/// It joins a trial already running on the card, whose earlier values stay the ones
/// to go back to; nothing goes on trial when nothing was written. Returns the
/// seconds left of the card's trial, if one runs now. `answers`: the change set
/// clock or voltage values (kept, it answers a stock-back note). Run under
/// [`with_card`].
fn try_out(st: &Arc<AppState>, id: &str, done: Done, secs: u64, answers: bool) -> Option<f64> {
    let previous = previous_values(&done);
    let mut trials = lock(&st.gpu_tuning.trials);
    if previous.is_empty() {
        let left = trials
            .get(id)?
            .until
            .saturating_duration_since(Instant::now());
        return Some(left.as_secs_f64());
    }
    let serial = st.gpu_tuning.serial.fetch_add(1, Ordering::SeqCst) + 1;
    let until = Instant::now() + Duration::from_secs(secs);
    let trial = trials.entry(id.to_string()).or_insert_with(|| Trial {
        serial,
        previous: Values::default(),
        changes: Vec::new(),
        answers: false,
        preset: None,
        until,
    });
    trial.answers |= answers;
    for field in Values::FIELDS {
        if trial.previous.get(field).is_none() {
            trial.previous.set(field, previous.get(field));
        }
    }
    trial.changes.push(done);
    // (A change after a preset's: what is kept then isn't the preset any more.)
    trial.preset = None;
    trial.serial = serial;
    trial.until = until;
    drop(trials);
    let (timer_st, timer_id) = (Arc::clone(st), id.to_string());
    let spawned = std::thread::Builder::new()
        .name("gpu-trial".into())
        .spawn(move || undo_when_due(&timer_st, &timer_id, serial, until));
    if let Err(e) = spawned {
        // Without a timer nothing would undo it: undone at once instead.
        tracing::warn!("GPU {id}: can't time the change on trial, so it is undone now: {e}");
        undo_due_locked(st, id, serial);
        return None;
    }
    Some(secs as f64)
}

/// Takes GPU `id`'s trial if it is still trial `serial` (a newer change on trial
/// has a timer of its own).
fn take_trial(st: &AppState, id: &str, serial: u64) -> Option<Trial> {
    let mut trials = lock(&st.gpu_tuning.trials);
    if trials.get(id).is_some_and(|t| t.serial == serial) {
        trials.remove(id)
    } else {
        None
    }
}

/// Why a write-back didn't take, and the values still to write back.
struct NotBack {
    error: String,
    left: Values,
}

/// Whether the card read back what write `r` of `done` asked: within less than
/// one of its steps (one MHz, watt or degree at least; on or off exactly), no
/// limit as no limit.
fn read_back_holds(done: &Done, r: &candela_gpu::WriteResult) -> bool {
    let Some(have) = r.applied else {
        return false;
    };
    let step = done
        .after
        .as_ref()
        .and_then(|g| g.control(r.setting).and_then(candela_gpu::Control::range))
        .map_or(1.0, |range| range.step);
    candela_gpu::presets::same_value(have, r.requested, step)
}

/// Writes `previous` back to GPU `id`. Only a write-back every value took counts:
/// a refusal, a value the driver didn't take, one it skipped or one the card
/// doesn't read back as asked fails it.
fn write_back(st: &AppState, id: &str, previous: &Values) -> Result<Done, Box<NotBack>> {
    let done = st.gpu.change(id, previous, context(st)).map_err(|e| {
        Box::new(NotBack {
            error: e.to_string(),
            left: previous.clone(),
        })
    })?;
    let held = |r: &candela_gpu::WriteResult| r.ok && read_back_holds(&done, r);
    if done.results.iter().all(held) && done.skipped.is_empty() {
        return Ok(done);
    }
    let mut left = previous.clone();
    for r in done.results.iter().filter(|r| held(r)) {
        left.set(r.field, None);
    }
    let unit = |r: &candela_gpu::WriteResult| {
        done.after.as_ref().map_or_else(|| r.setting.unit(), |g| g.unit(r.setting))
    };
    let shown = |v: f64, r: &candela_gpu::WriteResult| {
        if candela_gpu::is_no_limit(v) {
            "no limit".to_string()
        } else {
            format!("{} {}", (v * 100.0).round() / 100.0, unit(r).symbol())
        }
    };
    let why: Vec<String> = done
        .results
        .iter()
        .filter(|r| !held(r))
        .map(|r| match (&r.error, r.ok, r.applied) {
            (Some(e), _, _) => format!("{}: {e}", r.setting.label()),
            (None, true, Some(have)) => format!(
                "{}: the card reads {} after {} was written",
                r.setting.label(),
                shown(have, r),
                shown(r.requested, r)
            ),
            _ => format!("{}: the card didn't take it", r.setting.label()),
        })
        .chain(done.skipped.iter().cloned())
        .collect();
    Err(Box::new(NotBack {
        error: why.join("; "),
        left: if left.is_empty() {
            previous.clone()
        } else {
            left
        },
    }))
}

/// Whether write `r` of change `d` left NVIDIA's core clock limit at no limit:
/// the card read it at the top of its span afterwards. The driver moves that
/// top with the core offset on Linux (2130 MHz at +0, 2190 at +60 on an RTX 3090:
/// docs/protocols/gpu-undervolt-interfaces.md 4.1), so the number alone isn't
/// a tuned value.
pub(crate) fn no_limit_taken(d: &Done, r: &candela_gpu::WriteResult) -> bool {
    r.setting == candela_gpu::Setting::CoreClockMax
        && d.after.as_ref().is_some_and(|g| {
            g.takes_no_limit(r.setting)
                && g.control(r.setting)
                    .and_then(candela_gpu::Control::range)
                    .is_some_and(|range| candela_gpu::is_no_limit(range.current))
        })
}

/// Writes back what the card had before its changes on trial; a write-back that
/// doesn't take is noted under `revert_failed` and tried again (see [`RETRY_AFTER`]).
/// A change to a card, for the history's events: "RTX 4090: preset Quiet: power
/// limit 300 W, core clock offset +100 MHz". With `values`, the values the card
/// took are listed, and a change that wrote none isn't recorded.
pub(crate) fn record(st: &AppState, id: &str, what: &str, how: &str, done: Option<&Done>, values: bool) {
    let name = done
        .and_then(|d| d.after.as_ref().or(d.before.as_ref()))
        .map_or_else(|| id.to_string(), |g| g.name.clone());
    let list: Vec<String> = done
        .filter(|_| values)
        .map(|d| {
            d.results
                .iter()
                .filter(|r| r.ok && r.written)
                .map(|r| {
                    if no_limit_taken(d, r) {
                        return format!("no {}", r.setting.label());
                    }
                    let v = r.applied.unwrap_or(r.requested);
                    let unit = d.after.as_ref().map_or_else(|| r.setting.unit(), |g| g.unit(r.setting));
                    let shown = match unit {
                        candela_gpu::Unit::Toggle => if v > 0.5 { "on" } else { "off" }.to_string(),
                        _ => {
                            let offset = matches!(r.setting, candela_gpu::Setting::CoreOffset | candela_gpu::Setting::MemOffset);
                            let sign = if offset && v > 0.0 { "+" } else { "" };
                            let unit = serde_json::to_value(unit).ok();
                            let unit = unit.as_ref().and_then(Value::as_str).unwrap_or_default();
                            format!("{sign}{} {unit}", (v * 10.0).round() / 10.0)
                        }
                    };
                    format!("{} {shown}", r.setting.label())
                })
                .collect()
        })
        .unwrap_or_default();
    if values && list.is_empty() {
        return;
    }
    let text = if list.is_empty() {
        format!("{name}: {how}")
    } else {
        format!("{name}: {how}: {}", list.join(", "))
    };
    st.history.event(crate::history::EventKind::Gpu, what, text, Some(id));
}

/// Writes `previous` back to GPU `id` (a trial's undo, or a retry of one); one
/// that doesn't take is noted under `revert_failed`, tried again later, and
/// stays in the [`journal`]. Run under [`with_card`].
fn undo(st: &Arc<AppState>, id: &str, previous: Values, tries: u32) -> Result<Done, String> {
    match write_back(st, id, &previous) {
        Ok(done) => {
            lock(&st.gpu_tuning.failed).remove(id);
            journal::forget_trial(st, id);
            Ok(done)
        }
        Err(not_back) => {
            let NotBack { error, left } = *not_back;
            if let Err(e) = journal::note_trial(st, id, &left) {
                tracing::warn!("GPU {id}: can't update the journal of values to write back: {e}");
            }
            let tries = tries + 1;
            tracing::error!(
                "GPU {id}: the values from before couldn't be written back (try {tries}): {error}"
            );
            let serial = st.gpu_tuning.serial.fetch_add(1, Ordering::SeqCst) + 1;
            let wait = RETRY_AFTER.get(tries as usize - 1).copied();
            let next = wait.map(|w| Instant::now() + w);
            lock(&st.gpu_tuning.failed).insert(
                id.to_string(),
                Failed {
                    serial,
                    previous: left,
                    error: error.clone(),
                    tries,
                    next,
                },
            );
            if let Some(until) = next {
                let (timer_st, timer_id) = (Arc::clone(st), id.to_string());
                let spawned = std::thread::Builder::new()
                    .name("gpu-revert".into())
                    .spawn(move || retry_when_due(&timer_st, &timer_id, serial, until));
                if let Err(e) = spawned {
                    tracing::warn!("GPU {id}: can't time another try of the write-back: {e}");
                }
            }
            Err(error)
        }
    }
}

/// A change of GPU `id` didn't take whole and its roll-back left values on the
/// card: `left` is what the card had before, for each of them. Written back
/// like a trial's undo: tried again now and, failing that, noted under
/// `revert_failed` and tried again a few times ([`undo`]; without the timers
/// where the caller has only a reference and the service hasn't started).
/// Run under [`with_card`].
pub(super) fn put_back_left(st: &AppState, id: &str, left: Values) {
    if left.is_empty() {
        return;
    }
    if let Some(arc) = st.gpu_tuning.me.get().and_then(std::sync::Weak::upgrade) {
        let _ = undo(&arc, id, left, 0);
        return;
    }
    if let Err(not_back) = write_back(st, id, &left) {
        let NotBack { error, left } = *not_back;
        tracing::error!("GPU {id}: the values from before couldn't be written back: {error}");
        if let Err(e) = journal::note_trial(st, id, &left) {
            tracing::warn!("GPU {id}: can't update the journal of values to write back: {e}");
        }
        let serial = st.gpu_tuning.serial.fetch_add(1, Ordering::SeqCst) + 1;
        lock(&st.gpu_tuning.failed).insert(
            id.to_string(),
            Failed { serial, previous: left, error, tries: 1, next: None },
        );
    }
}

/// The retry timer of failed write-back `serial` on GPU `id`.
fn retry_when_due(st: &Arc<AppState>, id: &str, serial: u64, until: Instant) {
    loop {
        let now = Instant::now();
        if now >= until {
            break;
        }
        if st.shutdown.load(Ordering::SeqCst) {
            return;
        }
        std::thread::sleep((until - now).min(Duration::from_millis(100)));
    }
    with_card(st, id, || {
        let taken = {
            let mut failed = lock(&st.gpu_tuning.failed);
            match failed.get(id) {
                Some(f) if f.serial == serial => failed.remove(id),
                _ => None,
            }
        };
        if let Some(f) = taken
            && undo(st, id, f.previous, f.tries).is_ok()
        {
            tracing::info!(
                "GPU {id}: the values from before are back (try {})",
                f.tries + 1
            );
        }
    });
}

/// The failed write-backs, by GPU id: for `GET /api/gpu`.
fn failed_view(st: &AppState) -> Value {
    let now = Instant::now();
    let failed = lock(&st.gpu_tuning.failed);
    let map: Map<String, Value> = failed
        .iter()
        .map(|(id, f)| {
            let retry = f
                .next
                .map(|t| (t.saturating_duration_since(now).as_secs_f64() * 10.0).round() / 10.0);
            (
                id.clone(),
                json!({ "error": f.error, "tries": f.tries, "retry_in_s": retry }),
            )
        })
        .collect();
    Value::Object(map)
}

/// The timer of trial `serial` on GPU `id`: undoes the change when due, unless it
/// was kept, undone or joined by a newer change meanwhile. When the service stops
/// first, [`undo_trials`] does it.
fn undo_when_due(st: &Arc<AppState>, id: &str, serial: u64, until: Instant) {
    loop {
        let now = Instant::now();
        if now >= until {
            break;
        }
        if st.shutdown.load(Ordering::SeqCst) {
            return;
        }
        std::thread::sleep((until - now).min(Duration::from_millis(100)));
    }
    undo_due(st, id, serial);
}

/// Undoes trial `serial` on GPU `id`, if it still waits.
fn undo_due(st: &Arc<AppState>, id: &str, serial: u64) {
    with_card(st, id, || undo_due_locked(st, id, serial));
}

/// [`undo_due`] under [`with_card`] already.
fn undo_due_locked(st: &Arc<AppState>, id: &str, serial: u64) {
    let Some(trial) = take_trial(st, id, serial) else {
        return;
    };
    tracing::warn!("GPU {id}: the change wasn't kept in time: writing back the values from before");
    // A failure is logged, noted and tried again by `undo`.
    if let Ok(done) = undo(st, id, trial.previous, 0) {
        record(st, id, "undone", "the change wasn't kept in time, so it is undone", Some(&done), false);
    }
}

/// Undoes every change still on trial, and tries once more the write-backs that
/// failed: the service stops before they were kept.
pub fn undo_trials(st: &AppState) {
    let trials = std::mem::take(&mut *lock(&st.gpu_tuning.trials));
    let failed = std::mem::take(&mut *lock(&st.gpu_tuning.failed));
    let pending = trials
        .into_iter()
        .map(|(id, t)| (id, t.previous))
        .chain(failed.into_iter().map(|(id, f)| (id, f.previous)));
    for (id, previous) in pending {
        tracing::info!(
            "GPU {id}: the change on trial wasn't kept before Candela stopped: undoing it"
        );
        match with_card(st, &id, || write_back(st, &id, &previous)) {
            // Back: nothing for the next start to write back.
            Ok(_) => journal::forget_trial(st, &id),
            Err(e) => tracing::error!(
                "GPU {id}: the values from before couldn't be written back: {}",
                e.error
            ),
        }
    }
}

/// The changes on trial, by GPU id, with the seconds left: for `GET /api/gpu`.
fn trials_view(st: &AppState) -> Value {
    let now = Instant::now();
    let trials = lock(&st.gpu_tuning.trials);
    let map: Map<String, Value> = trials
        .iter()
        .map(|(id, t)| {
            let left = t.until.saturating_duration_since(now).as_secs_f64();
            (
                id.clone(),
                json!({ "seconds_left": (left * 10.0).round() / 10.0 }),
            )
        })
        .collect();
    Value::Object(map)
}

/// `"confirm_s"` of a `PUT /api/gpu/{id}`: the change goes on trial for that many
/// seconds (1 to [`MAX_CONFIRM_S`]).
fn confirm_seconds(v: Option<Value>) -> Result<Option<u64>, ApiError> {
    match v {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .filter(|s| (1..=MAX_CONFIRM_S).contains(s))
            .map(Some)
            .ok_or_else(|| {
                ApiError::bad(format!("confirm_s must be 1 to {MAX_CONFIRM_S} (seconds)"))
            }),
    }
}

const SKIPPED: &str = "the PC didn't shut down cleanly while your GPU values were applied (a crash, a freeze or a power cut), so Candela didn't apply them at this start. If they made it crash, change them before you apply them again; otherwise they are applied again at the next start";

/// Why the automatic tuning can't start on GPU `id` now: a change waits to be
/// kept, or one couldn't be undone.
pub fn busy_with(st: &AppState, id: &str) -> Option<&'static str> {
    if lock(&st.gpu_tuning.trials).contains_key(id) {
        return Some("a change to this card waits to be kept or undone: keep it or undo it first");
    }
    if lock(&st.gpu_tuning.failed).contains_key(id) {
        return Some("the values from before couldn't be written back to this card: reset it first");
    }
    None
}

/// The crash marker's folder: the configuration's.
fn marker_dir(s: &AppState) -> PathBuf {
    s.config_path
        .parent()
        .map(std::path::Path::to_path_buf)
        .unwrap_or_default()
}

/// Tuned values are on a card now (some of the user's values took), or none are
/// left saved (all back at the defaults): the crash marker follows.
fn note_tuned(s: &AppState, took: bool) {
    let dir = marker_dir(s);
    // A profile's preset on a card counts as tuned values too.
    if lock(&s.config).gpu.saved.is_empty() && !s.gpu_tuning.profiles.on_cards() {
        marker::clear(&dir);
    } else if took && let Err(e) = marker::write(&dir, &marker::Boot::current()) {
        tracing::warn!("GPU: can't note the applied values for a crash check at start: {e}");
    }
}

/// The service ends cleanly, or the session does: values on a card now are no
/// sign of a crash at the next start, and a boot whose "Apply at start" wrote
/// values ended cleanly ([`start_guard::clean_end`]).
pub fn ended_cleanly(s: &AppState) {
    let dir = marker_dir(s);
    start_guard::clean_end(s, marker::start_of(&dir).as_ref());
    marker::clear(&dir);
}

/// The GPU service: ADLX (AMD, experimental) opens only with experimental
/// drivers on, and says so only on a PC with an AMD graphics card. Tests only
/// ever see the demo GPUs: no test can reach a real card, let alone change one.
#[cfg(not(test))]
pub fn service() -> Arc<Service> {
    Service::following_experimental(Box::new(|how| candela_gpu::open_with(how, &candela_sensors::amd_card_listed)))
}

/// The GPU service. Tests only ever see the demo GPUs: no test can reach a real
/// card, let alone change one.
#[cfg(test)]
pub fn service() -> Arc<Service> {
    Service::new(Box::new(|_demo| candela_gpu::Opened {
        backends: vec![Box::new(candela_gpu::fake::FakeBackend::demo())],
        notes: Vec::new(),
    }))
}

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/gpu", get(list).put(put_settings))
        .route("/api/gpu/{id}", axum::routing::put(put_one))
        .route("/api/gpu/{id}/reset", post(reset_one))
        .route("/api/gpu/{id}/keep", post(keep_one))
        .route("/api/gpu/{id}/revert", post(revert_one))
        .route("/api/gpu/{id}/keep-stock", post(keep_stock))
        .route("/api/gpu/{id}/accept-driver", post(accept_driver))
        .route("/api/gpu/stock", post(emergency::post_stock))
        .route("/api/gpu/board-sensors/{model}", axum::routing::put(put_board_sensors))
        .merge(presets::routes())
        .merge(import::routes())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BoardSensors {
    placed: BTreeMap<String, String>,
}

/// `PUT /api/gpu/board-sensors/{model}` with `{"placed": {"w0": "SU317", …}}`:
/// where the owner found each of Power Detector+'s board temperatures on a card
/// model (`1043:89E3`), as the GPU page's sensor finder places them. Replaces
/// the model's placing; `{}` forgets it. Only labels: nothing goes to the card.
async fn put_board_sensors(
    State(s): St,
    Path(model): Path<String>,
    ApiJson(body): ApiJson<BoardSensors>,
) -> ApiResult {
    let layout = model
        .strip_prefix("1043:")
        .and_then(|d| u16::from_str_radix(d, 16).ok())
        .and_then(candela_smbus::asus_power::board_layout)
        .ok_or_else(|| ApiError::not_found(format!("Candela doesn't know where the sensors are on card model {model}")))?;
    candela_smbus::asus_power::check_placing(layout, body.placed.iter().map(|(w, s)| (w.as_str(), s.as_str())))
        .map_err(ApiError::bad)?;
    let key = model.to_ascii_uppercase();
    {
        let mut cfg = lock(&s.config);
        if body.placed.is_empty() {
            cfg.gpu_board_sensors.remove(&key);
        } else {
            cfg.gpu_board_sensors.insert(key.clone(), body.placed.clone());
        }
    }
    s.save_config();
    tracing::info!("GPU: board sensors of {key} placed: {} of 8", body.placed.len());
    Ok(Json(json!({ "model": key, "placed": body.placed })))
}

/// Whether Candela runs with administrator rights (root on Linux), which most
/// drivers want for changes. Tests count as without.
pub(crate) fn elevated() -> Option<bool> {
    #[cfg(test)]
    {
        Some(false)
    }
    #[cfg(all(not(test), windows))]
    {
        crate::winctl::is_admin()
    }
    #[cfg(all(not(test), not(windows)))]
    {
        candela_gpu::is_root()
    }
}

pub(crate) fn context(s: &AppState) -> Context {
    let cfg = lock(&s.config);
    Context {
        elevated: elevated(),
        experimental: s.overrides.experimental(&cfg),
        demo: s.overrides.demo(&cfg),
    }
}

/// The body of `GET /api/gpu` (and of `PUT /api/gpu`).
fn overview(s: &AppState) -> Value {
    let ctx = context(s);
    let listing = s.gpu.list(ctx);
    let cfg = lock(&s.config).gpu.clone();
    json!({
        // Each with what the sensor thread reads for it (ASUS Power Detector+).
        "gpus": crate::gpu_sensors::with_sensors(s, candela_gpu::views(&listing, ctx, &cfg.saved), ctx.experimental),
        "apply_at_start": cfg.apply_at_start,
        // After a wake from sleep the saved values are applied again by
        // themselves (off: the page asks), and what that did last time:
        // `{at_ms, applied, text}`.
        "apply_after_sleep": cfg.apply_after_sleep,
        "after_sleep": lock(&s.gpu_tuning.after_sleep).clone(),
        // Why "Apply at start" didn't apply the values at this start, if it didn't.
        "start_skipped": s.gpu_tuning.start_skipped(),
        // Changes waiting to be kept, by GPU id.
        "trials": trials_view(s),
        // Write-backs of changes on trial that didn't take, by GPU id: the card may
        // still have the values tried.
        "revert_failed": failed_view(s),
        // Administrator rights (root on Linux); null where Candela can't tell.
        "admin": ctx.elevated,
        // Experimental drivers are on: AMD's values can be changed.
        "experimental": ctx.experimental,
        // Why some vendor's GPUs aren't listed ("AMD: no AMD driver found").
        "notes": listing.notes,
        // The user's presets of each card, by GPU id ("Default" first).
        "presets": presets::view(s, &listing),
        // What profiles' presets did to each card, by GPU id.
        "profile_presets": profile::status(s),
        // Stock put back by itself (a driver reset, a wake, a lost card), by GPU
        // id: the page asks whether to apply the values again.
        "stock_back": stock_back::view(s),
        // What this start wrote back from the journal (a change on trial or a
        // profile's preset Candela stopped during), in words.
        "journal_restored": lock(&s.gpu_tuning.journal_restored).clone(),
        // Why "Apply at start" was switched off by itself (a crash soon after
        // it applied, or repeated unclean ends): `{reason, at_ms, cards}`.
        "start_off": start_guard::view(s),
        "start_unclean": start_guard::unclean(s),
        // The start switch is on: no GPU values at this start, and why.
        "start_switch": lock(&s.gpu_tuning.start_switch).clone(),
        // Where the start switch's file goes, the wait before "Apply at start"
        // and its watch window, for the page's words.
        "start_switch_file": start_guard::switch_file(s).display().to_string(),
        "start_delay_s": start_guard::DELAY.as_secs(),
        "start_window_s": start_guard::WINDOW.as_secs(),
        // The crash watcher runs (the module, or tuned values on a card).
        "watching": crate::gpu_test::watching(s),
    })
}

/// `GET /api/gpu`: reads the GPUs (at most once a second; never writes).
async fn list(State(s): St) -> ApiResult {
    let st = Arc::clone(&s);
    Ok(Json(blocking(move || overview(&st)).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    apply_at_start: Option<bool>,
    apply_after_sleep: Option<bool>,
}

/// `PUT /api/gpu` with `{"apply_at_start": bool}`: whether the saved values are
/// written again when Candela starts; with `{"apply_after_sleep": bool}`:
/// whether they are written again after the PC woke from sleep. From this PC
/// only.
async fn put_settings(
    State(s): St,
    peer: Option<Peer>,
    ApiJson(body): ApiJson<Settings>,
) -> ApiResult {
    from_this_pc(peer)?;
    if let Some(on) = body.apply_at_start {
        *lock(&s.gpu_tuning.start_skipped) = None;
        if on {
            // Turned on again by the user: the start guard starts afresh.
            start_guard::turned_on(&s);
        }
        let changed = {
            let mut cfg = lock(&s.config);
            std::mem::replace(&mut cfg.gpu.apply_at_start, on) != on
        };
        if changed {
            tracing::info!("GPU: apply at start {}", if on { "on" } else { "off" });
            s.save_config();
        }
    }
    if let Some(on) = body.apply_after_sleep {
        let changed = {
            let mut cfg = lock(&s.config);
            std::mem::replace(&mut cfg.gpu.apply_after_sleep, on) != on
        };
        if changed {
            tracing::info!("GPU: apply again after sleep {}", if on { "on" } else { "off" });
            s.save_config();
        }
    }
    let st = Arc::clone(&s);
    Ok(Json(blocking(move || overview(&st)).await?))
}

/// The values of a `PUT /api/gpu/{id}` body; unknown fields are refused, so a
/// typo can't pass for "nothing to change".
fn parse_values(body: Map<String, Value>) -> Result<Values, ApiError> {
    if let Some(unknown) = body.keys().find(|k| !Values::FIELDS.contains(&k.as_str())) {
        return Err(ApiError::bad(format!(
            "unknown field {unknown:?} (expected {})",
            Values::FIELDS.join(", ")
        )));
    }
    serde_json::from_value(Value::Object(body))
        .map_err(|e| ApiError::bad(format!("bad value: {e}")))
}

fn api_error(e: candela_gpu::Error) -> ApiError {
    match e {
        candela_gpu::Error::NotFound(m) => ApiError::not_found(m),
        candela_gpu::Error::Refused(Refusal::NeedsAdmin(m)) => ApiError::forbidden(m),
        candela_gpu::Error::Refused(r) => ApiError::bad(r.message()),
    }
}

/// The answer to a change or reset: what each value did, and the GPU afterwards.
fn answer(s: &AppState, ctx: Context, done: &Done) -> Value {
    let saved = lock(&s.config).gpu.saved.clone();
    let blocked = s.gpu.blocked();
    let gpu = done
        .after
        .as_ref()
        .map(|g| candela_gpu::tuning::view(g, ctx, &blocked, saved.get(&g.id)));
    json!({
        "ok": done.ok(),
        "results": done.results,
        "skipped": done.skipped,
        "factory": done.factory.as_ref().map(|r| match r {
            Ok(()) => json!({ "ok": true }),
            Err(e) => json!({ "ok": false, "error": e }),
        }),
        "gpu": gpu,
    })
}

/// Saves what the user set (as the card took it) for "Apply at start". A value
/// back at the driver default is forgotten instead: at start there is nothing to
/// apply for it, and Candela won't overwrite another program's value with it.
/// Nothing is saved from a change that didn't take whole: its values were put
/// back, and a part of them (an offset without its limit) is never applied at
/// a start.
fn remember(s: &AppState, id: &str, done: &Done) {
    if !done.ok() {
        return;
    }
    let changed = {
        let mut cfg = lock(&s.config);
        let saved = &mut cfg.gpu.saved;
        let entry = saved.entry(id.to_string()).or_default();
        let before = entry.clone();
        for r in done.results.iter().filter(|r| r.ok) {
            let value = r.applied.unwrap_or(r.requested);
            let default = done
                .after
                .as_ref()
                .and_then(|g| g.control(r.setting).and_then(candela_gpu::Control::range))
                .and_then(|range| range.default);
            // No clock limit is the limit's default: not saved, like any.
            let at_default = candela_gpu::is_no_limit(value)
                || default.is_some_and(|d| (d - value).abs() < 1e-6);
            entry.set(r.field, (!at_default).then_some(value));
        }
        let changed = *entry != before;
        if entry.is_empty() {
            saved.remove(id);
        }
        // Saved by hand on the driver the card has now.
        let made = done.after.as_ref().map(candela_gpu::MadeWith::of);
        let stamped = if saved.contains_key(id) {
            match made {
                Some(m) if cfg.gpu.made.get(id) != Some(&m) => {
                    cfg.gpu.made.insert(id.to_string(), m);
                    true
                }
                _ => false,
            }
        } else {
            cfg.gpu.made.remove(id).is_some()
        };
        changed || stamped
    };
    if changed {
        s.save_config();
    }
    // The user's values stay when a profile's preset on the card ends.
    profile::manual_change(s, id, Some(done));
}

/// After a reset nothing is left to apply at start for this GPU.
fn forget(s: &AppState, id: &str) {
    let removed = {
        let mut cfg = lock(&s.config);
        cfg.gpu.made.remove(id);
        cfg.gpu.saved.remove(id).is_some()
    };
    if removed {
        s.save_config();
    }
    profile::manual_change(s, id, None);
}

/// `PUT /api/gpu/{id}` with any of `power_limit_w` (NVIDIA, watts),
/// `power_limit_pct` (AMD, percent), `core_offset_mhz` and `mem_offset_mhz`: checks
/// every value against the card's own limits (any problem and nothing is
/// written), writes those that differ, reads the GPU back and saves what it took.
/// From this PC only.
async fn put_one(
    State(s): St,
    peer: Option<Peer>,
    Path(id): Path<String>,
    ApiJson(mut body): ApiJson<Map<String, Value>>,
) -> ApiResult {
    from_this_pc(peer)?;
    let confirm = confirm_seconds(body.remove("confirm_s"))?;
    let values = parse_values(body)?;
    let st = Arc::clone(&s);
    let body = blocking(move || -> Result<Value, ApiError> {
        with_card(&st, &id, || change_one(&st, &id, &values, confirm, None))
    })
    .await??;
    Ok(Json(body))
}

/// A change of GPU `id` from the page (`PUT /api/gpu/{id}`, or a preset named
/// `preset`): on trial for `confirm` seconds, or saved for "Apply at start".
/// What a trial writes back is on disk before anything is written
/// ([`journal`]). A change on trial doesn't answer a stock-back note until it
/// is kept. Run under [`with_card`].
pub(super) fn change_one(
    st: &Arc<AppState>,
    id: &str,
    values: &Values,
    confirm: Option<u64>,
    preset: Option<&str>,
) -> Result<Value, ApiError> {
    let ctx = context(st);
    if confirm.is_none() && lock(&st.gpu_tuning.trials).contains_key(id) {
        return Err(ApiError::busy(
            "a change to this card waits to be kept or undone: keep it or undo it first",
        ));
    }
    if lock(&st.gpu_tuning.failed).contains_key(id) {
        return Err(ApiError::busy(
            "the values from before couldn't be written back to this card: try again, reset it or leave it as it is first",
        ));
    }
    if confirm.is_some() {
        journal_before(st, id, values, ctx)?;
    }
    // The crash watcher runs before tuned values go on the card.
    let _writing = watch::writing(st);
    let done = match st.gpu.change(id, values, ctx) {
        Ok(done) => done,
        Err(e) => {
            if confirm.is_some() {
                journal_after(st, id);
            }
            return Err(api_error(e));
        }
    };
    if !done.ok() {
        // One unit: the driver refused a value, and the ones written before
        // it were put back. Nothing is saved, nothing goes on trial.
        let left = done.not_put_back();
        if left.is_empty() {
            if confirm.is_some() {
                journal_after(st, id);
            }
        } else {
            // A value that couldn't be put back: the values from before are
            // written back, with those of a trial running on the card (its
            // undo, now), and tried again until they take.
            let mut previous = lock(&st.gpu_tuning.trials).remove(id).map(|t| t.previous).unwrap_or_default();
            for field in Values::FIELDS {
                if previous.get(field).is_none() {
                    previous.set(field, left.get(field));
                }
            }
            let _ = undo(st, id, previous, 0);
        }
        let mut out = answer(st, ctx, &done);
        let left_s = lock(&st.gpu_tuning.trials)
            .get(id)
            .map(|t| t.until.saturating_duration_since(Instant::now()).as_secs_f64());
        out["trial"] = json!(left_s.map(|s| json!({ "seconds_left": s })));
        return Ok(out);
    }
    *lock(&st.gpu_tuning.start_skipped) = None;
    // Clock or voltage values applied for good: the question after a
    // stock-back is answered (a trial answers it once kept).
    let answers = stock_back::answers(values);
    if answers && confirm.is_none() {
        stock_back::clear(st, id);
    }
    let what = match preset {
        Some(p) => format!("preset {p}"),
        None => "changed".to_string(),
    };
    match (confirm, preset) {
        (Some(secs), _) => record(st, id, "trial", &format!("{what} on trial for {secs} s"), Some(&done), true),
        (None, Some(_)) => record(st, id, "preset", &what, Some(&done), true),
        (None, None) => record(st, id, "changed", &what, Some(&done), true),
    }
    let Some(secs) = confirm else {
        remember(st, id, &done);
        presets::note_kept(st, id, None);
        note_tuned(st, done.results.iter().any(|r| r.ok));
        let mut out = answer(st, ctx, &done);
        out["trial"] = Value::Null;
        return Ok(out);
    };
    // On trial: saved only once kept.
    let mut out = answer(st, ctx, &done);
    let left = try_out(st, id, done, secs, answers);
    journal_after(st, id);
    out["trial"] = json!(left.map(|s| json!({ "seconds_left": s })));
    Ok(out)
}

/// The trial on GPU `id`, taken to be kept or undone; 409 when none waits.
fn waiting_trial(st: &AppState, id: &str) -> Result<Trial, ApiError> {
    lock(&st.gpu_tuning.trials).remove(id).ok_or_else(|| {
        ApiError::busy("no change on this card waits to be kept: it was undone (not kept in time) or kept already")
    })
}

/// `POST /api/gpu/{id}/keep`: keeps the change on trial, and saves it for "Apply at
/// start". After a write-back that failed: leaves the card as it is and stops
/// trying (nothing is saved for start). Answers like `GET /api/gpu`. From this PC
/// only.
async fn keep_one(State(s): St, peer: Option<Peer>, Path(id): Path<String>) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    let body = blocking(move || -> Result<Value, ApiError> {
        with_card(&st, &id, || {
            if lock(&st.gpu_tuning.failed).remove(&id).is_some() {
                journal::forget_trial(&st, &id);
                tracing::info!("GPU {id}: left as it is after the write-back failed");
                return Ok(());
            }
            let trial = waiting_trial(&st, &id)?;
            journal::forget_trial(&st, &id);
            for done in &trial.changes {
                remember(&st, &id, done);
            }
            presets::note_kept(&st, &id, trial.preset.as_ref());
            // Kept clock or voltage values answer a stock-back note.
            if trial.answers {
                stock_back::clear(&st, &id);
            }
            note_tuned(&st, true);
            tracing::info!("GPU {id}: the change is kept");
            record(&st, &id, "kept", "the change on trial is kept", trial.changes.last(), false);
            Ok(())
        })?;
        Ok(overview(&st))
    })
    .await??;
    Ok(Json(body))
}

/// `POST /api/gpu/{id}/revert`: undoes the change on trial at once: the values from
/// before it are written back; after a write-back that failed, tries it again.
/// Answers like a change; a write-back that fails again is a 502 with why, and the
/// card stays under `revert_failed`. From this PC only.
async fn revert_one(State(s): St, peer: Option<Peer>, Path(id): Path<String>) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    let body = blocking(move || -> Result<Value, ApiError> {
        with_card(&st, &id, || {
            let failed = lock(&st.gpu_tuning.failed).remove(&id);
            let (previous, tries) = match failed {
                Some(f) => (f.previous, f.tries),
                None => (waiting_trial(&st, &id)?.previous, 0),
            };
            let ctx = context(&st);
            let done = undo(&st, &id, previous, tries).map_err(|e| {
                ApiError::upstream(format!(
                    "the values from before couldn't be written back: {e}"
                ))
            })?;
            tracing::info!("GPU {id}: the change on trial is undone");
            record(&st, &id, "undone", "the change on trial is undone", Some(&done), false);
            Ok(answer(&st, ctx, &done))
        })
    })
    .await??;
    Ok(Json(body))
}

/// `POST /api/gpu/{id}/keep-stock`: stock was put back on the card by itself
/// (`stock_back`); the user keeps it. The card's saved clock and voltage values
/// are forgotten (so "Apply at start" doesn't put them back), its other saved
/// values stay, and nothing is written. Answers like `GET /api/gpu`. From this
/// PC only.
async fn keep_stock(State(s): St, peer: Option<Peer>, Path(id): Path<String>) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    let body = blocking(move || -> Result<Value, ApiError> {
        if !stock_back::pending_on(&st, &id) {
            return Err(ApiError::busy("stock wasn't put back on this card by itself: nothing to keep"));
        }
        let changed = {
            let mut cfg = lock(&st.config);
            let saved = &mut cfg.gpu.saved;
            let changed = saved.get_mut(&id).is_some_and(|v| {
                let before = v.clone();
                for s in stock_back::TUNED {
                    v.set(candela_gpu::field(s, s.unit()), None);
                }
                *v != before
            });
            if saved.get(&id).is_some_and(Values::is_empty) {
                saved.remove(&id);
            }
            if !saved.contains_key(&id) {
                cfg.gpu.made.remove(&id);
            }
            changed
        };
        if changed {
            st.save_config();
        }
        stock_back::clear(&st, &id);
        note_tuned(&st, false);
        tracing::info!("GPU {id}: stock kept after it was put back");
        record(&st, &id, "kept", "stock clocks kept", None, false);
        Ok(overview(&st))
    })
    .await??;
    Ok(Json(body))
}

/// `POST /api/gpu/{id}/accept-driver`: the card's note says its saved values
/// or a preset were made with another driver or card ("Apply anyway"); the
/// user accepts them for the driver and card it has now: they count as made
/// with it from now on (the saved values and every preset of the card), and
/// the note goes. Writes nothing to the card: the page applies the saved
/// values through "Keep these values?", and a profile applies its preset at
/// its next look. Answers like `GET /api/gpu`. From this PC only.
async fn accept_driver(State(s): St, peer: Option<Peer>, Path(id): Path<String>) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    let body = blocking(move || -> Result<Value, ApiError> {
        if !stock_back::driver_note_on(&st, &id) {
            return Err(ApiError::busy("no question about another driver waits on this card"));
        }
        let made = presets::made_now(&st, &id).ok_or_else(|| ApiError::not_found(format!("no GPU {id}")))?;
        {
            let mut cfg = lock(&st.config);
            if cfg.gpu.saved.contains_key(&id) {
                cfg.gpu.made.insert(id.clone(), made.clone());
            }
        }
        st.save_config();
        presets::restamp(&st, &id);
        stock_back::clear(&st, &id);
        profile::changed(&st);
        tracing::info!("GPU {id}: values accepted for {}", made.words());
        record(&st, &id, "accepted", &format!("values accepted for {}", made.words()), None, false);
        Ok(overview(&st))
    })
    .await??;
    Ok(Json(body))
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ResetBody {
    #[serde(default)]
    factory: bool,
}

/// `POST /api/gpu/{id}/reset`: the driver defaults (default power limit, offsets
/// 0) for the values that differ from them; with `{"factory": true}`, AMD's own
/// reset of all its tuning (fan and voltage tuning too). Forgets the saved values.
/// The body is optional. From this PC only.
async fn reset_one(
    State(s): St,
    peer: Option<Peer>,
    Path(id): Path<String>,
    body: axum::body::Bytes,
) -> ApiResult {
    from_this_pc(peer)?;
    let body: ResetBody = if body.iter().all(u8::is_ascii_whitespace) {
        ResetBody::default()
    } else {
        serde_json::from_slice(&body).map_err(|e| ApiError::bad(format!("bad body: {e}")))?
    };
    let st = Arc::clone(&s);
    let body = blocking(move || -> Result<Value, ApiError> {
        with_card(&st, &id, || {
            let ctx = context(&st);
            let done = reset_card(&st, &id, body.factory, ctx)?;
            let how = if body.factory { "back to the factory settings" } else { "back to the driver's defaults" };
            record(&st, &id, "reset", how, Some(&done), false);
            Ok(answer(&st, ctx, &done))
        })
    })
    .await??;
    Ok(Json(body))
}

/// Reset of GPU `id` (Reset, or the "Default" preset): the defaults replace a
/// change on trial only when every value went back; otherwise the trial stays,
/// and its timer still undoes it (a raised target temperature the reset
/// couldn't put back, say). Forgets the saved values. Run under [`with_card`].
pub(super) fn reset_card(st: &AppState, id: &str, factory: bool, ctx: Context) -> Result<Done, ApiError> {
    let done = st.gpu.reset(id, factory, ctx).map_err(api_error)?;
    if done.ok() {
        lock(&st.gpu_tuning.trials).remove(id);
        lock(&st.gpu_tuning.failed).remove(id);
        journal::forget_trial(st, id);
    } else if lock(&st.gpu_tuning.trials).contains_key(id) {
        tracing::warn!("GPU {id}: the reset didn't take whole: the change on trial stays, and is undone unless kept");
    }
    forget(st, id);
    stock_back::clear(st, id);
    *lock(&st.gpu_tuning.start_skipped) = None;
    note_tuned(st, false);
    Ok(done)
}

/// How long to wait before each try of "Apply at start": a GPU missing at first
/// may still be coming up after a reboot or a driver update.
const START_TRIES: [Duration; 3] = [
    Duration::ZERO,
    Duration::from_secs(15),
    Duration::from_secs(45),
];

/// "Apply at start": when the user turned it on and saved values, writes them once
/// on a thread of its own that ends when done, [`start_guard::DELAY`] after the
/// start. Otherwise nothing happens at start: no driver is opened, nothing is
/// written. Nor when the PC went down while values were on a card, without a
/// clean end of Candela's (see [`marker`]): then this start only says why; nor
/// while the start switch is on; and after an unclean end within the watch window
/// or the second after an apply at start, "Apply at start" goes off
/// ([`start_guard`]).
pub fn start(state: &Arc<AppState>) {
    watch::know(state);
    let saved = lock(&state.config).gpu.saved.clone();
    let dir = marker_dir(state);
    // What the driver can't report (NVIDIA's clock limit Candela set, the
    // target temperature first read) is kept for the boot there.
    candela_gpu::boot::keep_in(&dir);
    // A change on trial or a profile's preset Candela didn't see to its end
    // in this boot: the values from before go back first.
    let restored = journal::recover(state);
    if let Some(r) = &restored {
        tracing::warn!("GPU: {r}");
    }
    *lock(&state.gpu_tuning.journal_restored) = restored;
    let found = marker::check(&dir, &marker::Boot::current());
    let earlier = matches!(found, marker::Found::EarlierBoot { .. });
    // What "Apply at start" wrote in a boot that ended without a clean end:
    // counted; within its watch window or at the second, it goes off.
    if earlier {
        start_guard::after_unclean_end(state, marker::start_of(&dir).as_ref());
    }
    let on = lock(&state.config).gpu.apply_at_start;
    // Tuned values Candela left on a card (it or the PC stopped without a
    // clean end): stock goes back on it and the page asks; "Apply at start"
    // leaves those cards, and those still asked about, alone.
    stock_back::load(state);
    let leave = stock_back::at_start(
        state,
        (found != marker::Found::Nothing).then_some(earlier),
        &START_TRIES,
    );
    let mut saved = saved;
    saved.retain(|id, _| !leave.contains(id));
    if !leave.is_empty() {
        tracing::warn!(
            "GPU apply at start: stock clocks were put back on {}: not applied there until you answer on the GPU page",
            leave.iter().cloned().collect::<Vec<_>>().join(", ")
        );
    }
    if earlier {
        // That boot's values are gone from the cards with it.
        marker::clear(&dir);
        state.gpu_tuning.profiles.crashed_at_start();
    }
    // A search of the automatic tuning ended in a crash: stock this start.
    let tune_crash = crate::gpu_tune::skip_apply(state);
    if tune_crash.is_some() {
        state.gpu_tuning.profiles.crashed_at_start();
    }
    // The start switch: no GPU values at this start, neither "Apply at
    // start" nor profiles' presets.
    let switch = start_guard::switch(state);
    if let Some(why) = &switch {
        tracing::warn!("GPU: no values applied at this start: {why}");
        *lock(&state.gpu_tuning.start_switch) = Some(why.clone());
        state.gpu_tuning.profiles.switched_off(why);
    }
    // Profiles' presets: a thread that writes only when a profile names one, and
    // waits for "Apply at start" if that runs now.
    let applies = on && !saved.is_empty() && !earlier && tune_crash.is_none() && switch.is_none();
    state.gpu_tuning.profiles.starting(applies);
    profile::spawn(state);
    // Values the automatic tuning found, on an AMD card: their voltage watched.
    volt_watch::spawn(state);
    if !on || saved.is_empty() {
        return;
    }
    if let Some(why) = switch {
        *lock(&state.gpu_tuning.start_skipped) = Some(format!("the start switch is on: {why}"));
        return;
    }
    if earlier {
        tracing::warn!("GPU apply at start: {SKIPPED}");
        *lock(&state.gpu_tuning.start_skipped) = Some(SKIPPED.to_string());
        return;
    }
    if let Some(why) = tune_crash {
        tracing::warn!("GPU apply at start: {why}");
        *lock(&state.gpu_tuning.start_skipped) = Some(why.to_string());
        return;
    }
    state.gpu_tuning.to_stock.store(false, Ordering::SeqCst);
    let st = Arc::clone(state);
    let spawned = std::thread::Builder::new()
        .name("gpu-start".into())
        .spawn(move || {
            // The driver settles first (after sign-in, a reboot or an install).
            if !start_guard::DELAY.is_zero() {
                tracing::info!("GPU apply at start: in {} s", start_guard::DELAY.as_secs());
                let until = Instant::now() + start_guard::DELAY;
                while Instant::now() < until && !st.shutdown.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(200));
                }
            }
            apply_at_start(&st, saved, &START_TRIES);
            st.gpu_tuning.profiles.starting(false);
        });
    if let Err(e) = spawned {
        state.gpu_tuning.profiles.starting(false);
        tracing::warn!("GPU: apply at start couldn't run: {e}");
    }
}

/// Whether GPU `g`'s saved values were made with the driver and card it has
/// now; how it differs otherwise. Saved values without that note (from before
/// Candela kept it) take the card as it is now as theirs.
fn saved_made(st: &AppState, g: &candela_gpu::GpuReading) -> Result<(), String> {
    let made = lock(&st.config).gpu.made.get(&g.id).cloned();
    match made {
        Some(m) => m.differs(g).map_or(Ok(()), Err),
        None => {
            lock(&st.config).gpu.made.insert(g.id.clone(), candela_gpu::MadeWith::of(g));
            st.save_config();
            Ok(())
        }
    }
}

/// What one run of [`apply_saved_now`] did.
#[derive(Default)]
struct Applied {
    /// The cards it wrote to (or was about to), noted in the crash marker.
    written: Vec<String>,
    /// The cards that have their saved values now.
    on: Vec<String>,
    /// Why a card's values weren't applied, by GPU id.
    why_not: BTreeMap<String, String>,
}

fn apply_at_start(st: &AppState, pending: BTreeMap<String, Values>, tries: &[Duration]) {
    let applied = apply_saved_now(st, pending, tries, "Apply at start", &|id, v| start_left(st, id, v));
    watch_after(st, &applied);
}

/// Why "Apply at start" leaves GPU `id` after its wait, or before a further try,
/// looked at as [`after_wake`] does: the switch went off, the saved values aren't
/// `values` any more (a Reset, other values saved), the start switch is on, "GPU to
/// stock" was asked, or the card has a note or a change on trial.
fn start_left(st: &AppState, id: &str, values: &Values) -> Option<String> {
    let (on, saved) = {
        let c = lock(&st.config);
        (c.gpu.apply_at_start, c.gpu.saved.get(id).cloned())
    };
    let why = if !on {
        "Apply at start was switched off meanwhile".to_string()
    } else if saved.as_ref() != Some(values) {
        "the saved values changed meanwhile".to_string()
    } else if let Some(w) = lock(&st.gpu_tuning.start_switch).clone() {
        format!("the start switch is on ({w})")
    } else if st.gpu_tuning.to_stock.load(Ordering::SeqCst) {
        "GPU to stock was asked meanwhile".to_string()
    } else if stock_back::pending_on(st, id) {
        "the card has a note that asks first".to_string()
    } else if lock(&st.gpu_tuning.trials).contains_key(id) || lock(&st.gpu_tuning.failed).contains_key(id) {
        "a change on trial runs on the card".to_string()
    } else {
        return None;
    };
    Some(why)
}

/// Writes the saved values `pending` to their cards, as "Apply at start" does
/// (`what`: its name for the log, or "Apply again after sleep"'s): values made
/// with another driver or card stay off, the cards and the open watch window
/// are on disk before anything goes out, each card's values go on as one unit,
/// and a card that isn't there yet is tried again after each wait of `tries`.
/// `left`: why a card is left alone now, looked at before each try.
fn apply_saved_now(
    st: &AppState,
    mut pending: BTreeMap<String, Values>,
    tries: &[Duration],
    what: &str,
    left: &dyn Fn(&str, &Values) -> Option<String>,
) -> Applied {
    let dir = marker_dir(st);
    let mut out = Applied::default();
    for wait in tries {
        if !wait.is_zero() {
            std::thread::sleep(*wait);
        }
        if st.shutdown.load(Ordering::SeqCst) {
            break;
        }
        // Values made with another driver or on another card stay off the
        // card: its note asks.
        let ctx = context(st);
        let listing = st.gpu.list(ctx);
        pending.retain(|id, values| match left(id, values) {
            Some(why) => {
                tracing::info!("GPU {what}: {id} left alone: {why}");
                out.why_not.insert(id.clone(), why);
                false
            }
            None => true,
        });
        pending.retain(|id, values| {
            let Some(g) = listing.gpus.iter().find(|g| &g.id == id) else { return true };
            match saved_made(st, g) {
                Ok(()) => true,
                Err(diff) => {
                    stock_back::ask_driver(st, id, &g.name, values, &diff, None);
                    out.why_not.insert(id.clone(), format!("they were made with another driver or card ({diff})"));
                    false
                }
            }
        });
        if pending.is_empty() {
            break;
        }
        // Before the values go out: the cards and the open watch window on
        // disk (a PC that goes down within it switches "Apply at start" off).
        for g in listing.gpus.iter().filter(|g| pending.contains_key(&g.id)) {
            if !out.written.contains(&g.id) {
                out.written.push(g.id.clone());
            }
        }
        if !out.written.is_empty() {
            if let Err(e) = marker::write_start(&dir, &marker::Boot::current(), &out.written) {
                tracing::warn!("GPU {what}: can't note the cards for the crash check, so nothing is applied: {e}");
                for id in pending.keys() {
                    out.why_not.insert(id.clone(), format!("the cards couldn't be noted on disk for the crash check ({e})"));
                }
                out.written.clear();
                return out;
            }
            start_guard::window_opens(st, out.written.clone());
        }
        let report = {
            let _writing = watch::writing(st);
            st.gpu.apply_saved(&pending, ctx)
        };
        for line in &report.lines {
            tracing::info!("GPU {what}: {line}");
        }
        // A card whose values didn't take whole has none of them; what
        // couldn't be put back is written back like a trial's undo.
        for (id, left) in &report.failed {
            tracing::warn!("GPU {what}: {id}: the saved values didn't take whole, so none of them is applied");
            out.why_not.insert(id.clone(), "the driver didn't take them whole, so none of them is applied".into());
            with_card(st, id, || put_back_left(st, id, left.clone()));
        }
        if !report.failed.is_empty() {
            let lines: Vec<&str> = report.lines.iter().filter(|l| l.contains("weren't applied")).map(String::as_str).collect();
            st.history.event(
                crate::history::EventKind::Gpu,
                "apply_failed",
                format!("{what}: {}", lines.join("; ")),
                None,
            );
        }
        if report.tuned {
            note_tuned(st, true);
            st.history.event(
                crate::history::EventKind::Gpu,
                "applied",
                format!("{what}: {}", report.lines.join("; ")),
                None,
            );
        }
        out.on.extend(report.on.iter().cloned());
        pending.retain(|id, _| report.missing.contains(id));
        if pending.is_empty() {
            break;
        }
    }
    if !pending.is_empty() && !st.shutdown.load(Ordering::SeqCst) {
        let ids: Vec<&str> = pending.keys().map(String::as_str).collect();
        tracing::warn!("GPU {what}: not found, so not applied: {}", ids.join(", "));
        for id in pending.keys() {
            out.why_not.insert(id.clone(), "the card wasn't found".into());
        }
    }
    out
}

/// The watch window after [`apply_saved_now`] wrote: a driver failure in it
/// switches "Apply at start" off (`stock_back::seen`); once it passed, the
/// marker says so. Returns when the window closed.
fn watch_after(st: &AppState, applied: &Applied) {
    if applied.written.is_empty() {
        return;
    }
    if applied.on.is_empty() {
        // Nothing went on a card: nothing to watch.
        start_guard::window_closes(st, true);
        return;
    }
    let until = Instant::now() + start_guard::WINDOW;
    while Instant::now() < until && !st.shutdown.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(100));
    }
    if !st.shutdown.load(Ordering::SeqCst) {
        start_guard::window_closes(st, false);
    }
}

/// The PC woke from sleep: [`after_wake`] counts its wait from now.
pub(crate) fn woke(st: &AppState) {
    *lock(&st.gpu_tuning.last_wake) = Some(Instant::now());
}

/// "Apply again after sleep" (off by default): the PC woke, and stock clocks
/// went back on `cards` (those with tuned values; their notes ask). The steps
/// of docs/protocols/gpu-undervolt-interfaces.md 8.4: wait for the driver to
/// settle ([`start_guard::DELAY`] after the wake, as at start), stock first
/// (done: only a card whose stock is back as read is touched), then the saved
/// values through the steps of "Apply at start" ([`apply_saved_now`]: the
/// limit before the offset, one unit per card, values made with another
/// driver left off), with its watch window and lock-out: a driver failure or
/// the PC going down within the window switches both settings off.
///
/// A card's note goes when its values are on again; otherwise it stays and
/// says why they aren't (`stock_back::not_applied`). Not applied: while the
/// start switch is on, after a start that skipped the values for a crash, on a
/// card a profile's preset was on (the profile's, not the saved values), and
/// on a card the user answered about meanwhile. Run on the stock-back thread.
pub(crate) fn after_wake(st: &AppState, cards: &[String]) {
    if cards.is_empty() || !lock(&st.config).gpu.apply_after_sleep {
        return;
    }
    // The driver settles first; a PC that went back to sleep counts anew.
    loop {
        if st.shutdown.load(Ordering::SeqCst) {
            return;
        }
        let woke = *lock(&st.gpu_tuning.last_wake);
        let settled = woke.is_none_or(|at| at.elapsed() >= start_guard::DELAY);
        if settled && !crate::session_events::asleep(st) {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let saved = lock(&st.config).gpu.saved.clone();
    let on_profile: Vec<String> = profile::tuned_cards(st).into_iter().map(|(id, _)| id).collect();
    let mut pending = BTreeMap::new();
    for id in cards {
        // Only where stock is back after this wake and nobody answered since.
        if !stock_back::waits_after_wake(st, id) {
            continue;
        }
        let why = if !lock(&st.config).gpu.apply_after_sleep {
            Some("Apply again after sleep was switched off".to_string())
        } else if let Some(w) = lock(&st.gpu_tuning.start_switch).clone() {
            Some(format!("the start switch is on ({w})"))
        } else if let Some(w) = st.gpu_tuning.start_skipped() {
            Some(format!("they weren't applied at this start either ({w})"))
        } else if on_profile.contains(id) {
            Some("a profile's preset was on this card, not your saved values".to_string())
        } else if st.gpu.is_held(id) {
            Some("the automatic tuning runs on this card".to_string())
        } else {
            match saved.get(id) {
                Some(v) if !v.is_empty() => {
                    pending.insert(id.clone(), v.clone());
                    None
                }
                _ => Some("no values are saved for this card".to_string()),
            }
        };
        if let Some(why) = why {
            stock_back::not_applied(st, id, &why);
        }
    }
    if pending.is_empty() {
        return;
    }
    st.gpu_tuning.window_after_sleep.store(true, Ordering::SeqCst);
    let applied = apply_saved_now(st, pending.clone(), &[Duration::ZERO], "Apply again after sleep", &|_, _| None);
    let mut names = Vec::new();
    for id in pending.keys() {
        if applied.on.contains(id) {
            names.push(stock_back::applied_again(st, id));
        } else {
            let why = applied.why_not.get(id).cloned().unwrap_or_else(|| "the card didn't take them".into());
            stock_back::not_applied(st, id, &why);
        }
    }
    let text = if names.is_empty() {
        "After the PC woke from sleep your values weren't applied again: see the card's note".to_string()
    } else {
        format!("After the PC woke from sleep, stock clocks went back on {0} and your saved values were applied again", names.join(", "))
    };
    tracing::info!("GPU: {text}");
    *lock(&st.gpu_tuning.after_sleep) = Some(json!({
        "at_ms": crate::history::now_ms(),
        "applied": !names.is_empty(),
        "text": text,
    }));
    watch_after(st, &applied);
    st.gpu_tuning.window_after_sleep.store(false, Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, Overrides};
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use candela_gpu::fake::{FakeBackend, FakeGpu, WriteLog};
    use candela_gpu::{Opened, Setting};
    use std::path::PathBuf;
    use std::sync::Mutex;
    use tower::ServiceExt;

    /// The service with fake GPUs of the test's choosing, in a folder of its own.
    struct App {
        state: Arc<AppState>,
        dir: PathBuf,
        log: WriteLog,
    }

    impl App {
        fn new(name: &str, gpus: Vec<FakeGpu>, cfg: Config) -> Self {
            let dir =
                std::env::temp_dir().join(format!("candela-gpu-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let mut state = AppState::new(cfg, dir.join("config.json"), Overrides::default());
            let backend = FakeBackend::new(gpus);
            let log = backend.log();
            let slot = Mutex::new(Some(backend));
            let opener: candela_gpu::Opener = Box::new(move |_demo| Opened {
                backends: slot
                    .lock()
                    .unwrap()
                    .take()
                    .map(|b| vec![Box::new(b) as Box<dyn candela_gpu::GpuBackend>])
                    .unwrap_or_default(),
                notes: vec!["AMD: no AMD driver found".into()],
            });
            Arc::get_mut(&mut state)
                .expect("nothing else holds the state yet")
                .gpu = Service::new(opener);
            Self { state, dir, log }
        }

        /// Sends a request from this PC (or from the network with `lan`).
        async fn call(
            &self,
            method: &str,
            uri: &str,
            body: Option<Value>,
            lan: bool,
        ) -> (StatusCode, Value) {
            let peer: std::net::SocketAddr = if lan {
                ([192, 168, 1, 50], 50_000).into()
            } else {
                ([127, 0, 0, 1], 50_000).into()
            };
            let mut req = Request::builder().method(method).uri(uri).header(
                "host",
                if lan {
                    "192.168.1.20:7733"
                } else {
                    "127.0.0.1:7733"
                },
            );
            if body.is_some() {
                req = req.header("content-type", "application/json");
            }
            let mut req = req
                .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
                .unwrap();
            req.extensions_mut()
                .insert(axum::extract::ConnectInfo(peer));
            crate::web::pairing::pair_for_test(&self.state, &mut req);
            let resp = crate::web::router(Arc::clone(&self.state))
                .oneshot(req)
                .await
                .unwrap();
            let status = resp.status();
            let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20)
                .await
                .unwrap();
            (
                status,
                serde_json::from_slice(&bytes).unwrap_or(Value::Null),
            )
        }

        fn saved_config(&self) -> Config {
            Config::load(&self.state.config_path).unwrap()
        }
    }

    impl Drop for App {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// An RTX-like card whose changes need no admin mode (tests run without it).
    fn rtx() -> FakeGpu {
        let mut g = FakeGpu::nvidia("nvml:GPU-1", "NVIDIA GeForce RTX 5090");
        g.writes_need_admin = false;
        g
    }

    #[tokio::test]
    async fn the_owner_places_the_astral_board_sensors() {
        // Like the demo's Astral: Power Detector+ reads made-up values.
        let mut astral = FakeGpu::nvidia("demo:gpu0", "Demo NVIDIA GPU");
        astral.backend = "demo";
        astral.pci = Some(candela_gpu::Pci {
            bus: 1,
            device: 0,
            function: 0,
            vendor: 0x10DE,
            device_id: 0x2B85,
            subsystem_vendor: 0x1043,
            subsystem_device: 0x89E3,
        });
        let app = App::new("board-sensors", vec![astral], Config::default());
        let board = |v: &Value| v["gpus"][0]["power_detector"]["board"].clone();
        let (status, v) = app.call("GET", "/api/gpu", None, false).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        assert_eq!(v["gpus"][0]["power_detector"]["state"], "ok");
        let b = board(&v);
        assert_eq!(b["model"], "1043:89E3");
        assert_eq!(b["layout"]["id"], "astral-5090");
        assert_eq!(b["layout"]["spots"].as_array().unwrap().len(), 8);
        assert_eq!(b["layout"]["spots"][0], json!({"name": "SU317", "x": 0.11, "y": 0.16, "place": "top of the left VRM column, by the bracket", "word": 7, "words": [0, 7]}));
        assert_eq!(b["placed"], json!({}));
        assert_eq!(b["words"][0]["name"], "Left VRM");
        assert_eq!(b["words"][1]["id"], "w1");
        // The owner places two words; they show with the card's readings.
        let placed = json!({"placed": {"w0": "SU310", "w7": "SU317"}});
        let (status, v) = app.call("PUT", "/api/gpu/board-sensors/1043:89E3", Some(placed.clone()), false).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        assert_eq!(v, json!({"model": "1043:89E3", "placed": placed["placed"]}));
        let (_, v) = app.call("GET", "/api/gpu", None, false).await;
        assert_eq!(board(&v)["placed"], placed["placed"]);
        let word = |v: &Value, name: &str| board(v)["layout"]["spots"].as_array().unwrap().iter().find(|s| s["name"] == name).unwrap()["word"].clone();
        assert_eq!((word(&v, "SU317"), word(&v, "SU310")), (json!(7), json!(0)));
        assert_eq!(lock(&app.state.config).gpu_board_sensors["1043:89E3"]["w0"], "SU310");
        // A spot given twice, an unknown spot or word, or a card without a known
        // board is refused, and changes nothing.
        for (uri, body) in [
            ("/api/gpu/board-sensors/1043:89E3", json!({"placed": {"w0": "SU310", "w1": "SU310"}})),
            ("/api/gpu/board-sensors/1043:89E3", json!({"placed": {"w0": "SU300"}})),
            ("/api/gpu/board-sensors/1043:89E3", json!({"placed": {"core": "SU310"}})),
            ("/api/gpu/board-sensors/1043:89DF", json!({"placed": {"w0": "SU310"}})),
        ] {
            let (status, v) = app.call("PUT", uri, Some(body), false).await;
            assert!(status.is_client_error(), "{uri}: {v}");
        }
        let (_, v) = app.call("GET", "/api/gpu", None, false).await;
        assert_eq!(board(&v)["placed"], placed["placed"]);
        // `{}` forgets the placing.
        let (status, _) = app.call("PUT", "/api/gpu/board-sensors/1043:89E3", Some(json!({"placed": {}})), false).await;
        assert_eq!(status, StatusCode::OK);
        assert!(lock(&app.state.config).gpu_board_sensors.is_empty());
    }

    #[tokio::test]
    async fn listing_reads_without_writing_and_says_what_can_change() {
        let mut admin_only = FakeGpu::nvidia("nvml:GPU-2", "NVIDIA GeForce RTX 4090");
        // As if MSI Afterburner had raised the core clock.
        admin_only.core.current = 120.0;
        let app = App::new("list", vec![rtx(), admin_only], Config::default());
        let (status, v) = app.call("GET", "/api/gpu", None, true).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        assert_eq!(v["apply_at_start"], false);
        assert_eq!(v["admin"], false);
        assert_eq!(v["notes"], json!(["AMD: no AMD driver found"]));
        let gpus = v["gpus"].as_array().unwrap();
        assert_eq!(gpus.len(), 2);
        let pl = &gpus[0]["power_limit"];
        assert_eq!(
            (
                &pl["current"],
                &pl["default"],
                &pl["min"],
                &pl["max"],
                &pl["unit"],
                &pl["field"]
            ),
            (
                &json!(575.0),
                &json!(575.0),
                &json!(400.0),
                &json!(600.0),
                &json!("W"),
                &json!("power_limit_w")
            )
        );
        assert_eq!(pl["writable"], true);
        let core = &gpus[1]["core_offset"];
        assert_eq!(
            (&core["current"], &core["changed"]),
            (&json!(120.0), &json!(true))
        );
        assert_eq!(
            (&core["writable"], &core["needs_admin"]),
            (&json!(false), &json!(true))
        );
        assert!(core["reason"].as_str().unwrap().starts_with("Needs"));
        assert!(app.log.writes().is_empty(), "reading never writes");
    }

    #[tokio::test]
    async fn changes_come_from_this_pc_fit_the_card_and_are_saved() {
        let app = App::new("change", vec![rtx()], Config::default());
        let change = json!({ "power_limit_w": 600, "core_offset_mhz": 150 });
        let (status, _) = app
            .call("PUT", "/api/gpu/nvml:GPU-1", Some(change.clone()), true)
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "never from the network");
        let (status, _) = app
            .call("POST", "/api/gpu/nvml:GPU-1/reset", None, true)
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let (status, _) = app
            .call(
                "PUT",
                "/api/gpu",
                Some(json!({ "apply_at_start": true })),
                true,
            )
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert!(app.log.writes().is_empty());

        let (status, v) = app
            .call("PUT", "/api/gpu/nvml:GPU-1", Some(change), false)
            .await;
        assert_eq!(status, StatusCode::OK, "{v}");
        assert_eq!(v["ok"], true);
        assert_eq!(v["results"][0]["field"], "power_limit_w");
        assert_eq!(v["results"][0]["applied"], 600.0);
        assert_eq!(v["gpu"]["core_offset"]["current"], 150.0);
        assert_eq!(v["gpu"]["power_limit"]["saved"], 600.0);
        assert_eq!(app.log.writes().len(), 2);
        let saved = &app.saved_config().gpu.saved["nvml:GPU-1"];
        assert_eq!(
            (saved.power_limit_w, saved.core_offset_mhz),
            (Some(600.0), Some(150.0))
        );

        // Beyond the card's maximum: refused, nothing written.
        let (status, v) = app
            .call(
                "PUT",
                "/api/gpu/nvml:GPU-1",
                Some(json!({ "mem_offset_mhz": 3500 })),
                false,
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
        assert!(
            v["error"].as_str().unwrap().contains("maximum of 3000 MHz"),
            "{v}"
        );
        let (status, v) = app
            .call(
                "PUT",
                "/api/gpu/nvml:GPU-1",
                Some(json!({ "power_limit": 500 })),
                false,
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
        assert!(
            v["error"].as_str().unwrap().starts_with("unknown field"),
            "{v}"
        );
        let (status, _) = app
            .call("PUT", "/api/gpu/nvml:GPU-1", Some(json!({})), false)
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let (status, _) = app
            .call(
                "PUT",
                "/api/gpu/nvml:GPU-9",
                Some(json!({ "power_limit_w": 500 })),
                false,
            )
            .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(app.log.writes().len(), 2);
    }

    #[tokio::test]
    async fn admin_mode_and_experimental_drivers_gate_changes() {
        let mut needs_admin = rtx();
        needs_admin.writes_need_admin = true;
        let amd = FakeGpu::amd("adlx:1", "AMD Radeon RX 9070 XT");
        let app = App::new("gates", vec![needs_admin, amd], Config::default());
        let (status, v) = app
            .call(
                "PUT",
                "/api/gpu/nvml:GPU-1",
                Some(json!({ "power_limit_w": 500 })),
                false,
            )
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{v}");
        assert!(v["error"].as_str().unwrap().starts_with("Needs"), "{v}");
        let (status, v) = app
            .call(
                "PUT",
                "/api/gpu/adlx:1",
                Some(json!({ "power_limit_pct": 5 })),
                false,
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
        assert!(v["error"].as_str().unwrap().contains("experimental"), "{v}");
        let (_, v) = app.call("GET", "/api/gpu", None, false).await;
        assert_eq!(v["gpus"][1]["experimental"], true);
        assert_eq!(v["gpus"][1]["power_limit"]["unit"], "%");
        assert!(app.log.writes().is_empty());
    }

    #[tokio::test]
    async fn reset_writes_the_defaults_and_forgets_the_saved_values() {
        let mut cfg = Config::default();
        cfg.gpu.saved.insert(
            "nvml:GPU-1".into(),
            Values {
                power_limit_w: Some(590.0),
                ..Values::default()
            },
        );
        let mut gpu = rtx();
        gpu.power.current = 590.0;
        gpu.mem.current = 800.0;
        let app = App::new("reset", vec![gpu], cfg);
        let (status, v) = app
            .call("POST", "/api/gpu/nvml:GPU-1/reset", None, false)
            .await;
        assert_eq!(status, StatusCode::OK, "{v}");
        assert_eq!(v["ok"], true);
        assert_eq!(
            app.log.writes(),
            [
                ("nvml:GPU-1".to_string(), Setting::PowerLimit, 575.0),
                // NVML can't report a clock limit: Reset always removes it.
                ("nvml:GPU-1".to_string(), Setting::CoreClockMax, candela_gpu::NO_LIMIT),
                ("nvml:GPU-1".to_string(), Setting::MemOffset, 0.0)
            ]
        );
        assert_eq!(v["gpu"]["power_limit"]["current"], 575.0);
        assert!(app.saved_config().gpu.saved.is_empty());
        let events = app.state.history.queued();
        let reset = events.last().expect("an event");
        assert_eq!((reset.what.as_str(), reset.subject.as_deref()), ("reset", Some("nvml:GPU-1")));
        assert!(reset.text.ends_with(": back to the driver's defaults"), "{}", reset.text);
        // NVIDIA has no reset of its own.
        let (status, _) = app
            .call(
                "POST",
                "/api/gpu/nvml:GPU-1/reset",
                Some(json!({ "factory": true })),
                false,
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let (status, _) = app
            .call(
                "POST",
                "/api/gpu/nvml:GPU-1/reset",
                Some(json!({ "all": true })),
                false,
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn nothing_is_written_at_start_unless_apply_at_start_is_on() {
        let saved = Values {
            power_limit_w: Some(590.0),
            core_offset_mhz: Some(100.0),
            ..Values::default()
        };
        // Saved values, but "Apply at start" off (the default): nothing opens or writes.
        let mut cfg = Config::default();
        cfg.gpu.saved.insert("nvml:GPU-1".into(), saved.clone());
        let app = App::new("start-off", vec![rtx()], cfg);
        start(&app.state);
        std::thread::sleep(Duration::from_millis(50));
        assert!(!app.state.gpu.is_open(), "the drivers weren't even opened");
        assert!(app.log.writes().is_empty());

        // On: the saved values are written once, and only those.
        let mut cfg = Config::default();
        cfg.gpu.apply_at_start = true;
        cfg.gpu.saved.insert("nvml:GPU-1".into(), saved.clone());
        cfg.gpu.saved.insert("nvml:GPU-gone".into(), saved);
        let app = App::new("start-on", vec![rtx()], cfg.clone());
        apply_at_start(
            &app.state,
            cfg.gpu.saved.clone(),
            &[Duration::ZERO, Duration::from_millis(1)],
        );
        assert_eq!(
            app.log.writes(),
            [
                ("nvml:GPU-1".to_string(), Setting::PowerLimit, 590.0),
                ("nvml:GPU-1".to_string(), Setting::CoreOffset, 100.0)
            ]
        );
    }

    /// What happens to the card during "Apply at start"'s wait counts after it:
    /// switched off, the saved values reset or changed, "GPU to stock" on a card
    /// at stock. Nothing is written then.
    #[test]
    fn apply_at_start_looks_again_after_its_wait() {
        let saved = Values { power_limit_w: Some(590.0), core_offset_mhz: Some(100.0), ..Values::default() };
        let mut cfg = Config::default();
        cfg.gpu.apply_at_start = true;
        cfg.gpu.saved.insert("nvml:GPU-1".into(), saved.clone());
        type Change = (&'static str, fn(&AppState));
        let changes: [Change; 4] = [
            ("switched off", |st| lock(&st.config).gpu.apply_at_start = false),
            ("reset", |st| {
                lock(&st.config).gpu.saved.clear();
            }),
            ("other values saved", |st| {
                lock(&st.config).gpu.saved.insert("nvml:GPU-1".into(), Values { power_limit_w: Some(500.0), ..Values::default() });
            }),
            ("GPU to stock", |st| {
                let cards = emergency::all_to_stock(st);
                assert_eq!(cards[0]["note"], "already at stock");
            }),
        ];
        for (what, change) in changes {
            let app = App::new(&format!("start-again-{}", what.replace(' ', "-")), vec![rtx()], cfg.clone());
            change(&app.state);
            apply_at_start(&app.state, cfg.gpu.saved.clone(), &[Duration::ZERO]);
            assert!(app.log.writes().is_empty(), "{what}: {:?}", app.log.writes());
        }
    }

    /// Waits until `ok`, for at most 30 s (a busy computer takes its time).
    fn wait_for(what: &str, ok: impl Fn() -> bool) {
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while !ok() {
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for {what}"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// The PC went down while values were on the card, without a clean end of
    /// Candela's: "Apply at start" skips them once and says why; the next start
    /// applies them again. A service that only restarted in the same boot applies
    /// them as usual.
    #[tokio::test]
    async fn apply_at_start_skips_once_after_the_pc_went_down_with_values_on() {
        let mut cfg = Config::default();
        cfg.gpu.apply_at_start = true;
        let saved = Values {
            power_limit_w: Some(590.0),
            ..Values::default()
        };
        cfg.gpu.saved.insert("nvml:GPU-1".into(), saved);
        let app = App::new("start-after-crash", vec![rtx()], cfg);
        let earlier = marker::Boot {
            id: Some("an earlier boot".into()),
            started_ms: Some(1), ..Default::default()
        };
        marker::write(&app.dir, &earlier).unwrap();
        start(&app.state);
        std::thread::sleep(Duration::from_millis(50));
        assert!(!app.state.gpu.is_open(), "the drivers weren't even opened");
        assert!(app.log.writes().is_empty());
        let (_, v) = app.call("GET", "/api/gpu", None, false).await;
        let why = v["start_skipped"].as_str().unwrap().to_string();
        assert!(why.contains("didn't shut down cleanly"), "{why}");
        let (_, status) = app.call("GET", "/api/status", None, false).await;
        assert_eq!(status["gpu_start_skipped"], json!(why));
        let now = marker::Boot::current();
        assert_eq!(
            marker::check(&app.dir, &now),
            marker::Found::Nothing,
            "said once"
        );

        // The next start applies them, and notes it.
        *lock(&app.state.gpu_tuning.start_skipped) = None;
        start(&app.state);
        wait_for("the saved power limit", || !app.log.writes().is_empty());
        wait_for("the marker", || {
            marker::check(&app.dir, &now) == marker::Found::ThisBoot
        });
        // Candela restarts in the same boot: applied as usual (the card has them).
        start(&app.state);
        std::thread::sleep(Duration::from_millis(100));
        assert!(lock(&app.state.gpu_tuning.start_skipped).is_none());
        // A clean end: nothing to look out for at the next start.
        crate::session_events::hand_back(
            &app.state,
            Duration::from_millis(10),
            Duration::from_millis(10),
        );
        assert_eq!(marker::check(&app.dir, &now), marker::Found::Nothing);
    }

    /// Values applied by hand count too ("Apply at start" applies them next time);
    /// back at the defaults there is nothing to look out for.
    #[tokio::test]
    async fn values_applied_by_hand_are_noted_until_reset() {
        let app = App::new("marker-by-hand", vec![rtx()], Config::default());
        let now = marker::Boot::current();
        let (status, v) = app
            .call(
                "PUT",
                "/api/gpu/nvml:GPU-1",
                Some(json!({ "core_offset_mhz": 100 })),
                false,
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{v}");
        assert_eq!(marker::check(&app.dir, &now), marker::Found::ThisBoot);
        let (status, v) = app
            .call("POST", "/api/gpu/nvml:GPU-1/reset", None, false)
            .await;
        assert_eq!(status, StatusCode::OK, "{v}");
        assert_eq!(marker::check(&app.dir, &now), marker::Found::Nothing);
    }

    /// NVIDIA's "no limit" is `null`, whatever the offset: a change on trial
    /// that raises the offset with no limit is no tuned limit, and its undo
    /// writes no limit back explicitly, after the offset.
    #[tokio::test(flavor = "multi_thread")]
    async fn no_limit_on_trial_stays_no_limit_whatever_the_offset() {
        // The top stays on Windows and moves with the offset on Linux.
        no_limit_on_trial("trial-no-limit", rtx(), 3090.0, 3090.0).await;
        let moving = FakeGpu { writes_need_admin: false, ..FakeGpu::nvidia_3090(GPU1, "NVIDIA GeForce RTX 3090") };
        no_limit_on_trial("trial-no-limit-3090", moving, 2190.0, 2160.0).await;
    }

    /// `at_60`, `at_30`: the top `card` states with that offset on.
    async fn no_limit_on_trial(dir: &str, card: FakeGpu, at_60: f64, at_30: f64) {
        let app = App::new(dir, vec![card], Config::default());
        let (_, v) = app
            .call("PUT", "/api/gpu/nvml:GPU-1", Some(json!({ "core_offset_mhz": 60, "core_clock_max_mhz": null, "confirm_s": 30 })), false)
            .await;
        assert_eq!(v["ok"], true, "{v}");
        let limit = |v: &Value| {
            let c = &v["gpus"][0]["core_clock_max"];
            (c["current"].clone(), c["max"].clone(), c["no_limit"].clone(), c["takes_no_limit"].clone())
        };
        let (_, listed) = app.call("GET", "/api/gpu", None, false).await;
        assert_eq!(limit(&listed), (json!(at_60), json!(at_60), json!(true), json!(true)), "no limit, read at the top");
        let on = stock_back::applied_now(&app.state);
        assert_eq!(on[GPU1].core_offset_mhz, Some(60.0));
        assert_eq!(on[GPU1].core_clock_max_mhz, None, "no limit is no tuned value");
        let n = app.log.writes().len();
        let (status, v) = app.call("POST", "/api/gpu/nvml:GPU-1/revert", None, false).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        // The offset back first, then no limit, explicitly.
        assert_eq!(
            app.log.writes()[n..],
            [(GPU1.to_string(), Setting::CoreOffset, 0.0), (GPU1.to_string(), Setting::CoreClockMax, candela_gpu::NO_LIMIT)]
        );
        let (_, v) = app.call("PUT", "/api/gpu/nvml:GPU-1", Some(json!({ "core_offset_mhz": 30 })), false).await;
        assert_eq!(v["ok"], true, "{v}");
        let (_, listed) = app.call("GET", "/api/gpu", None, false).await;
        assert_eq!(limit(&listed), (json!(at_30), json!(at_30), json!(true), json!(true)), "no limit left on the card");
    }

    /// A write-back the driver refuses isn't taken for done: the card is listed
    /// under `revert_failed`, other changes wait, and it is tried again.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_write_back_the_driver_refuses_is_shown_and_tried_again() {
        use Setting::CoreOffset;
        let app = App::new("revert-failed", vec![rtx()], Config::default());
        let gpu = "nvml:GPU-1";
        let put = |body: Value| app.call("PUT", "/api/gpu/nvml:GPU-1", Some(body), false);
        put(json!({ "core_offset_mhz": 100, "confirm_s": 30 })).await;
        // The driver won't go back to 0.
        app.log.refuse_value(Some((CoreOffset, 0.0)));
        let (status, v) = app
            .call("POST", "/api/gpu/nvml:GPU-1/revert", None, false)
            .await;
        assert_eq!(status, StatusCode::BAD_GATEWAY, "{v}");
        assert!(v["error"].as_str().unwrap().contains("refused"), "{v}");
        let (_, listed) = app.call("GET", "/api/gpu", None, false).await;
        let failed = &listed["revert_failed"][gpu];
        assert_eq!(failed["tries"], json!(1), "{listed}");
        assert!(failed["error"].as_str().unwrap().contains("refused"));
        assert!(
            failed["retry_in_s"].as_f64().is_some(),
            "tried again by itself"
        );
        assert_eq!(listed["trials"], json!({}));
        // Nothing else is written meanwhile.
        let (status, _) = put(json!({ "mem_offset_mhz": 50 })).await;
        assert_eq!(status, StatusCode::CONFLICT);

        // Tried again by hand once the driver takes it.
        app.log.refuse_value(None);
        let (status, v) = app
            .call("POST", "/api/gpu/nvml:GPU-1/revert", None, false)
            .await;
        assert_eq!(status, StatusCode::OK, "{v}");
        assert_eq!(v["ok"], json!(true));
        let (_, listed) = app.call("GET", "/api/gpu", None, false).await;
        assert_eq!(listed["revert_failed"], json!({}));
        assert_eq!(
            app.log.writes().last().map(|w| (w.1, w.2)),
            Some((CoreOffset, 0.0))
        );

        // Not kept in time and refused: noted the same way; "keep" leaves it as it is.
        put(json!({ "core_offset_mhz": 100, "confirm_s": 1 })).await;
        app.log.refuse_value(Some((CoreOffset, 0.0)));
        wait_for("the failed write-back", || {
            lock(&app.state.gpu_tuning.failed).contains_key(gpu)
        });
        let (status, v) = app
            .call("POST", "/api/gpu/nvml:GPU-1/keep", None, false)
            .await;
        assert_eq!(status, StatusCode::OK, "{v}");
        assert_eq!(v["revert_failed"], json!({}));
        assert!(
            app.saved_config().gpu.saved.is_empty(),
            "nothing saved for start"
        );
    }

    /// A change on trial is undone by itself unless kept in time, like a display
    /// resolution change, and only a kept change is saved for "Apply at start".
    #[tokio::test(flavor = "multi_thread")]
    async fn a_change_on_trial_is_undone_unless_kept() {
        use Setting::{CoreOffset, MemOffset};
        let app = App::new("trial", vec![rtx()], Config::default());
        let gpu = "nvml:GPU-1";
        let put = |body: Value| app.call("PUT", "/api/gpu/nvml:GPU-1", Some(body), false);
        // The writes since the `from`th.
        let writes = |from: usize| {
            app.log
                .writes()
                .into_iter()
                .skip(from)
                .map(|(_, s, v)| (s, v))
                .collect::<Vec<_>>()
        };

        // Not kept: the value from before is written back, nothing saved.
        let (status, v) = put(json!({ "core_offset_mhz": 100, "confirm_s": 1 })).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        assert_eq!(v["trial"]["seconds_left"], json!(1.0));
        let (_, listed) = app.call("GET", "/api/gpu", None, false).await;
        assert!(listed["trials"][gpu]["seconds_left"].as_f64().unwrap() <= 1.0);
        // Another change without a trial must wait for this one.
        let (status, _) = put(json!({ "mem_offset_mhz": 50 })).await;
        assert_eq!(status, StatusCode::CONFLICT);
        wait_for("the change undone", || {
            writes(0) == [(CoreOffset, 100.0), (CoreOffset, 0.0)]
        });
        assert!(app.saved_config().gpu.saved.is_empty(), "nothing saved");
        let (status, _) = app
            .call("POST", "/api/gpu/nvml:GPU-1/keep", None, false)
            .await;
        assert_eq!(status, StatusCode::CONFLICT, "too late to keep it");
        let from = app.log.writes().len();

        // Kept in time: saved, and not undone later.
        put(json!({ "core_offset_mhz": 100, "confirm_s": 1 })).await;
        let (status, v) = app
            .call("POST", "/api/gpu/nvml:GPU-1/keep", None, false)
            .await;
        assert_eq!(status, StatusCode::OK, "{v}");
        assert_eq!(v["trials"], json!({}));
        assert_eq!(
            app.saved_config().gpu.saved[gpu].core_offset_mhz,
            Some(100.0)
        );
        std::thread::sleep(Duration::from_millis(1300));
        assert_eq!(writes(from), [(CoreOffset, 100.0)]);
        let from = app.log.writes().len();

        // Two changes on trial join: undoing goes back to before the first.
        put(json!({ "core_offset_mhz": 150, "confirm_s": 30 })).await;
        put(json!({ "core_offset_mhz": 200, "mem_offset_mhz": 300, "confirm_s": 30 })).await;
        let (status, v) = app
            .call("POST", "/api/gpu/nvml:GPU-1/revert", None, false)
            .await;
        assert_eq!(status, StatusCode::OK, "{v}");
        let mut undone = writes(from).split_off(3);
        undone.sort_by(|a, b| a.0.key().cmp(b.0.key()));
        assert_eq!(undone, [(CoreOffset, 100.0), (MemOffset, 0.0)]);
        assert_eq!(
            app.saved_config().gpu.saved[gpu].core_offset_mhz,
            Some(100.0),
            "the kept value stays saved"
        );
        let (_, listed) = app.call("GET", "/api/gpu", None, false).await;
        assert_eq!(listed["trials"], json!({}));
        // A bad trial length is refused before anything is written.
        let (status, _) = put(json!({ "core_offset_mhz": 120, "confirm_s": 0 })).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn apply_at_start_is_switched_from_this_pc() {
        let app = App::new("setting", vec![rtx()], Config::default());
        let (status, v) = app
            .call(
                "PUT",
                "/api/gpu",
                Some(json!({ "apply_at_start": true })),
                false,
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{v}");
        assert_eq!(v["apply_at_start"], true);
        assert!(app.saved_config().gpu.apply_at_start);
        let (status, _) = app
            .call("PUT", "/api/gpu", Some(json!({ "apply": true })), false)
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(
            app.log.writes().is_empty(),
            "switching it writes nothing to the card"
        );
    }

    /// Without a test's own fakes the service has the demo GPUs only.
    #[tokio::test]
    async fn tests_never_reach_a_real_gpu() {
        let state = AppState::new(
            Config::default(),
            PathBuf::from("unused.json"),
            Overrides::default(),
        );
        let listing = state.gpu.list(context(&state));
        assert!(
            listing.gpus.iter().all(|g| g.backend == "demo"),
            "{:?}",
            listing.gpus
        );
    }

    /// Setting a value back to its default forgets it: "Apply at start" never
    /// writes a default over what another program may have set.
    #[tokio::test]
    async fn values_back_at_default_are_not_kept_for_start() {
        let app = App::new("defaults", vec![rtx()], Config::default());
        let change = json!({ "power_limit_w": 590, "core_offset_mhz": 90 });
        let (status, _) = app
            .call("PUT", "/api/gpu/nvml:GPU-1", Some(change), false)
            .await;
        assert_eq!(status, StatusCode::OK);
        let back = json!({ "power_limit_w": 575 });
        let (status, v) = app
            .call("PUT", "/api/gpu/nvml:GPU-1", Some(back), false)
            .await;
        assert_eq!(status, StatusCode::OK, "{v}");
        assert_eq!(v["gpu"]["power_limit"]["saved"], Value::Null);
        assert_eq!(v["gpu"]["core_offset"]["saved"], 90.0);
        let saved = &app.saved_config().gpu.saved["nvml:GPU-1"];
        assert_eq!(
            (saved.power_limit_w, saved.core_offset_mhz),
            (None, Some(90.0))
        );
        let (_, v) = app
            .call(
                "PUT",
                "/api/gpu/nvml:GPU-1",
                Some(json!({ "core_offset_mhz": 0 })),
                false,
            )
            .await;
        assert_eq!(v["ok"], true);
        assert!(app.saved_config().gpu.saved.is_empty());
    }

    /* ─── Stock back after a driver reset (stock_back) ─── */

    const GPU1: &str = "nvml:GPU-1";

    /// The writes since the `n`th.
    fn writes_since(app: &App, n: usize) -> Vec<(String, Setting, f64)> {
        app.log.writes()[n..].to_vec()
    }

    /// An "Efficient" result: the clock limit and a positive core offset.
    async fn apply_tuned(app: &App, id: &str) {
        let (status, v) = app
            .call(
                "PUT",
                &format!("/api/gpu/{id}"),
                Some(json!({ "core_clock_max_mhz": 1905, "core_offset_mhz": 150 })),
                false,
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{v}");
        assert_eq!(v["ok"], true, "{v}");
    }

    /// The crash watcher's ring with `id` at PCI 01:00.0.
    fn ring_with(id: &str) -> crate::gpu_test::crashes::Ring {
        use candela_gputest::logs::{PciAddr, Vendor};
        let ring: crate::gpu_test::crashes::Ring = Arc::default();
        lock(&ring).insert(
            id.to_string(),
            crate::gpu_test::crashes::CardRing {
                name: "NVIDIA GeForce RTX 5090".into(),
                vendor: Some(Vendor::Nvidia),
                pci: PciAddr::parse("0000:01:00.0"),
                samples: std::collections::VecDeque::new(),
            },
        );
        ring
    }

    /// The crash watcher sees `event`.
    fn watcher_sees(app: &App, ring: &crate::gpu_test::crashes::Ring, event: candela_gputest::logs::LogEvent) {
        let f = candela_gputest::watch::Found {
            at_ms: crate::history::now_ms() as u64,
            raw: format!("{event:?}"),
            event,
            source: candela_gputest::watch::Source::KernelLog,
        };
        crate::gpu_test::crashes::record(&app.state, ring, f);
    }

    fn xid(n: u32) -> candela_gputest::logs::LogEvent {
        candela_gputest::logs::LogEvent::NvidiaXid {
            pci: candela_gputest::logs::PciAddr::parse("0000:01:00.0"),
            xid: n,
            pid: None,
            process: None,
        }
    }

    /// An Xid the crash watcher sees while tuned values are on the card: the
    /// offset goes to 0 first, then the clock limit; the page asks, and nothing
    /// is applied again until the user applies the values.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_xid_puts_stock_back_offset_first_and_asks() {
        let app = App::new("stock-back-xid", vec![rtx()], Config::default());
        apply_tuned(&app, GPU1).await;
        let n = app.log.writes().len();
        let ring = ring_with(GPU1);
        watcher_sees(&app, &ring, xid(13));
        wait_for("the note", || stock_back::pending_on(&app.state, GPU1));
        assert_eq!(
            writes_since(&app, n),
            [
                (GPU1.to_string(), Setting::CoreOffset, 0.0),
                (GPU1.to_string(), Setting::CoreClockMax, candela_gpu::NO_LIMIT)
            ],
            "the offset first, then the limit"
        );
        let (_, v) = app.call("GET", "/api/gpu", None, false).await;
        let note = &v["stock_back"][GPU1];
        assert_eq!(note["heading"], "Stock clocks are back after a driver reset; apply again?", "{v}");
        assert_eq!((&note["cause"], &note["restored"]), (&json!("driver_reset"), &json!(true)));
        assert!(note["detail"].as_str().unwrap().contains("Xid 13"), "{note}");
        assert_eq!(note["values"], json!({ "core_clock_max_mhz": 1905.0, "core_offset_mhz": 150.0 }));
        // The card reads stock; the saved values stay (for "Apply again").
        let core = &v["gpus"][0]["core_offset"];
        assert_eq!(core["current"], json!(0.0));
        assert_eq!(app.saved_config().gpu.saved[GPU1].core_offset_mhz, Some(150.0));

        // More events (the reset's other lines, a TDR): stock is back already.
        watcher_sees(&app, &ring, xid(79));
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(app.log.writes().len(), n + 2, "nothing applied again, nothing written twice");

        // "Apply again" (the page's change, with its checks): the question is answered.
        apply_tuned(&app, GPU1).await;
        let (_, v) = app.call("GET", "/api/gpu", None, false).await;
        assert_eq!(v["stock_back"], json!({}));
        assert!(!app.state.config_path.with_file_name(stock_back::FILE).exists());
    }

    /// A TDR that names no card counts for every card with tuned values, and
    /// only for those; events that aren't the driver's don't count; a card the
    /// automatic tuning holds is left to the search.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_tdr_without_a_card_counts_for_each_tuned_card() {
        let mut other = FakeGpu::nvidia("nvml:GPU-2", "NVIDIA GeForce RTX 4090");
        other.writes_need_admin = false;
        let app = App::new("stock-back-tdr", vec![rtx(), other], Config::default());
        apply_tuned(&app, GPU1).await;
        let (_, v) = app
            .call("PUT", "/api/gpu/nvml:GPU-2", Some(json!({ "power_limit_w": 590 })), false)
            .await;
        assert_eq!(v["ok"], true, "{v}");
        let n = app.log.writes().len();
        let empty: crate::gpu_test::crashes::Ring = Arc::default();
        // Not the driver's: nothing happens.
        watcher_sees(&app, &empty, candela_gputest::logs::LogEvent::HardwareError { id: 18 });
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(app.log.writes().len(), n);
        // Held by a search: left alone.
        let hold = app.state.gpu.hold(GPU1, context(&app.state)).unwrap();
        stock_back::seen(&app.state, None, stock_back::Event::DriverReset("test".into()));
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(app.log.writes().len(), n);
        assert!(!stock_back::pending_on(&app.state, GPU1));
        drop(hold);

        watcher_sees(
            &app,
            &empty,
            candela_gputest::logs::LogEvent::Tdr {
                vendor: Some(candela_gputest::logs::Vendor::Nvidia),
                driver: Some("nvlddmkm".into()),
            },
        );
        wait_for("the note", || stock_back::pending_on(&app.state, GPU1));
        assert_eq!(
            writes_since(&app, n),
            [
                (GPU1.to_string(), Setting::CoreOffset, 0.0),
                (GPU1.to_string(), Setting::CoreClockMax, candela_gpu::NO_LIMIT)
            ]
        );
        assert!(!stock_back::pending_on(&app.state, "nvml:GPU-2"), "a power limit isn't tuned clocks");
    }

    /// The PC wakes with a change on trial: the trial is dropped (its timer
    /// can't write anything back), its power limit goes back as on undo, and
    /// the core offset goes to stock.
    #[tokio::test(flavor = "multi_thread")]
    async fn waking_from_sleep_puts_stock_back_and_drops_a_trial() {
        let app = App::new("stock-back-wake", vec![rtx()], Config::default());
        let (_, v) = app
            .call(
                "PUT",
                "/api/gpu/nvml:GPU-1",
                Some(json!({ "power_limit_w": 590, "core_offset_mhz": 150, "confirm_s": 30 })),
                false,
            )
            .await;
        assert_eq!(v["ok"], true, "{v}");
        let n = app.log.writes().len();
        crate::session_events::resumed(&app.state);
        wait_for("the note", || stock_back::pending_on(&app.state, GPU1));
        assert_eq!(
            writes_since(&app, n),
            [
                (GPU1.to_string(), Setting::PowerLimit, 575.0),
                (GPU1.to_string(), Setting::CoreOffset, 0.0)
            ]
        );
        assert!(lock(&app.state.gpu_tuning.trials).is_empty(), "nothing left to undo");
        let (_, v) = app.call("GET", "/api/gpu", None, false).await;
        assert_eq!(v["stock_back"][GPU1]["heading"], "Stock clocks are back after the PC woke from sleep; apply again?");
        assert_eq!(v["stock_back"][GPU1]["values"], json!({}), "nothing was kept, so nothing to apply again");
        // "Keep stock" answers it; nothing is written.
        let (status, v) = app.call("POST", "/api/gpu/nvml:GPU-1/keep-stock", None, false).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        assert_eq!(v["stock_back"], json!({}));
        assert_eq!(app.log.writes().len(), n + 2);
        let (status, _) = app.call("POST", "/api/gpu/nvml:GPU-1/keep-stock", None, false).await;
        assert_eq!(status, StatusCode::CONFLICT);
    }

    /// An "Efficient" result the automatic tuning found on the fake AMD card
    /// (core voltage 1100 mV, 50 under stock), with the stock ceiling it
    /// measured: `max_mv`.
    fn amd_result(app: &App, max_mv: f64) -> crate::gpu_tune::TuneRecord {
        use crate::gpu_tune::{TuneRecord, TuneState};
        let g = app.state.gpu.list(context(&app.state)).gpus.into_iter().find(|g| g.id == "adlx:1").unwrap();
        let stock = candela_gpu::guard::Stock::of(&g).unwrap();
        let mut result = stock.state();
        result.insert(Setting::Voltage, 1100.0);
        let mut at_stock = candela_gpu::guard::StockVolts::default();
        for _ in 0..4 {
            at_stock.add("medium", Some(2970.0), Some(max_mv));
        }
        TuneRecord {
            id: "20261217-100000-000".into(),
            card_id: "adlx:1".into(),
            card_name: g.name.clone(),
            goal: candela_gpu::guard::Goal::Efficient,
            started_ms: 1000,
            ended_ms: Some(2000),
            state: TuneState::Found,
            reason: None,
            why: None,
            stock,
            baseline: None,
            tuned: None,
            gain: None,
            result: Some(result),
            confirmed: true,
            tried: Vec::new(),
            game_minutes: None,
            handled_crashes: Vec::new(),
            crashed_at: None,
            ceiling: at_stock.ceiling(6.0),
            volt_stop: None,
            voltage_note: None,
            heat_note: None,
            made: None,
            length: Default::default(),
            baseline_after: None,
            notes: Vec::new(),
            saved_at_start: None,
            tested_s: None,
        }
    }

    /// Values the tuning found on an AMD card, on trial: a voltage reading
    /// above the card's stock ceiling for more than two seconds puts stock
    /// back once, with a note, drops the trial, and applies nothing again; a
    /// reading at or under it, or above it for less, does nothing.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_voltage_above_the_stock_ceiling_after_apply_puts_stock_back_once() {
        use std::time::Instant;
        let mut amd = FakeGpu::amd("adlx:1", "AMD Radeon RX 7900 XTX");
        amd.experimental = false;
        // The fake card reads 680 mV.
        let app = App::new("volt-watch", vec![amd], Config::default());
        let (_, v) = app
            .call("PUT", "/api/gpu/adlx:1", Some(json!({ "voltage_mv": 1100, "confirm_s": 30 })), false)
            .await;
        assert_eq!(v["ok"], true, "{v}");
        let n = app.log.writes().len();
        let store = crate::gpu_tune::TuneStore::of(&app.state);

        // At stock this card used up to 680 mV: nothing to do.
        store.save(&app.state.gpu_tune, &amd_result(&app, 680.0)).unwrap();
        let mut w = volt_watch::Watching::default();
        let t0 = Instant::now();
        for s in [0, 1, 3, 5] {
            assert!(volt_watch::look(&app.state, &mut w, t0 + Duration::from_secs(s)).is_empty());
        }
        assert!(w.watching);

        // Up to 650 mV: 680 is over, for more than two seconds.
        store.save(&app.state.gpu_tune, &amd_result(&app, 650.0)).unwrap();
        let mut w = volt_watch::Watching::default();
        assert!(volt_watch::look(&app.state, &mut w, t0).is_empty());
        assert!(volt_watch::look(&app.state, &mut w, t0 + Duration::from_secs(1)).is_empty());
        assert!(volt_watch::look(&app.state, &mut w, t0 + Duration::from_millis(2000)).is_empty(), "two seconds: not yet");
        assert_eq!(volt_watch::look(&app.state, &mut w, t0 + Duration::from_millis(2500)), ["adlx:1"]);
        wait_for("the note", || stock_back::pending_on(&app.state, "adlx:1"));
        assert_eq!(writes_since(&app, n), [("adlx:1".to_string(), Setting::Voltage, 1150.0)]);
        assert!(lock(&app.state.gpu_tuning.trials).is_empty(), "the trial is dropped");
        let (_, v) = app.call("GET", "/api/gpu", None, false).await;
        let note = &v["stock_back"]["adlx:1"];
        assert_eq!(note["cause"], "voltage_above", "{note}");
        assert_eq!(note["heading"], "Stock clocks are back: the voltage went above what this card uses at stock");
        assert_eq!(note["detail"], "680 mV at 2,970 MHz; at stock this card used at most 650 mV");
        assert_eq!(note["restored"], true);

        // Once: the card isn't watched again, nothing is written or applied again.
        for s in [3, 6, 9] {
            assert!(volt_watch::look(&app.state, &mut w, t0 + Duration::from_secs(s)).is_empty());
        }
        assert!(!w.watching);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(app.log.writes().len(), n + 1);
    }

    /// A stability test with values the tuning found on the card: its readings
    /// are held against the stock ceiling as during the search; the first one
    /// over stops the step and puts stock back through the same flow.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_stability_test_on_tuned_values_stops_above_the_stock_ceiling() {
        use candela_gputest::coverage::Sample;
        use candela_gputest::pattern::StepKind;
        let mut amd = FakeGpu::amd("adlx:1", "AMD Radeon RX 7900 XTX");
        amd.experimental = false;
        let app = App::new("volt-watch-test", vec![amd], Config::default());
        assert!(volt_watch::for_test(&app.state, "adlx:1").is_none(), "stock: nothing to watch");
        let (_, v) = app
            .call("PUT", "/api/gpu/adlx:1", Some(json!({ "voltage_mv": 1100, "confirm_s": 30 })), false)
            .await;
        assert_eq!(v["ok"], true, "{v}");
        assert!(volt_watch::for_test(&app.state, "adlx:1").is_none(), "no search found these values");
        let store = crate::gpu_tune::TuneStore::of(&app.state);
        store.save(&app.state.gpu_tune, &amd_result(&app, 650.0)).unwrap();
        let n = app.log.writes().len();
        let mut watch = volt_watch::for_test(&app.state, "adlx:1").unwrap();
        let at = |mv: Option<f64>| Sample { clock_mhz: Some(2970.0), voltage_mv: mv, ..Sample::default() };
        assert_eq!(watch(StepKind::Medium, &at(None)), None, "no voltage read: nothing to say");
        assert_eq!(watch(StepKind::Medium, &at(Some(655.0))), None, "within the tolerance");
        let why = watch(StepKind::Medium, &at(Some(662.0))).unwrap();
        assert_eq!(
            why,
            "the voltage went above what this card uses at stock (662 mV at 2,970 MHz; at stock this card used at most 650 mV): stock clocks are back"
        );
        wait_for("the note", || stock_back::pending_on(&app.state, "adlx:1"));
        assert_eq!(writes_since(&app, n), [("adlx:1".to_string(), Setting::Voltage, 1150.0)]);
        assert_eq!(watch(StepKind::Medium, &at(Some(700.0))), None, "once");
    }

    /// No watch without values the tuning found: values typed by hand beyond
    /// a result, or an NVIDIA card's, read no driver for it.
    #[tokio::test(flavor = "multi_thread")]
    async fn values_beyond_a_result_and_nvidia_cards_are_not_watched() {
        let mut amd = FakeGpu::amd("adlx:1", "AMD Radeon RX 7900 XTX");
        amd.experimental = false;
        let app = App::new("volt-watch-not", vec![amd, rtx()], Config::default());
        let store = crate::gpu_tune::TuneStore::of(&app.state);
        store.save(&app.state.gpu_tune, &amd_result(&app, 650.0)).unwrap();
        let (_, v) = app
            .call("PUT", "/api/gpu/adlx:1", Some(json!({ "voltage_mv": 1050 })), false)
            .await;
        assert_eq!(v["ok"], true, "{v}");
        apply_tuned(&app, GPU1).await;
        let mut w = volt_watch::Watching::default();
        let t0 = std::time::Instant::now();
        for s in [0, 3, 6] {
            assert!(volt_watch::look(&app.state, &mut w, t0 + Duration::from_secs(s)).is_empty());
        }
        assert!(!w.watching);
        assert!(!stock_back::pending_on(&app.state, "adlx:1"));
    }

    /// A card lost under the stability test: when stock can't be put back the
    /// note says why, and the next event tries again.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_lost_card_gets_stock_back_or_says_why_not() {
        let app = App::new("stock-back-lost", vec![rtx()], Config::default());
        apply_tuned(&app, GPU1).await;
        let n = app.log.writes().len();
        app.log.refuse_value(Some((Setting::CoreOffset, 0.0)));
        stock_back::seen(&app.state, Some(GPU1), stock_back::Event::DeviceLost("the stability test lost the card: VK_ERROR_DEVICE_LOST".into()));
        wait_for("the note", || stock_back::pending_on(&app.state, GPU1));
        let (_, v) = app.call("GET", "/api/gpu", None, false).await;
        let note = &v["stock_back"][GPU1];
        assert_eq!(note["restored"], false, "{note}");
        assert!(note["error"].as_str().unwrap().contains("refused"), "{note}");
        assert_eq!(note["heading"], "Stock clocks couldn't be put back after the card was lost");
        // While the offset stays up, so does the limit that keeps it from an overclock.
        assert!(note["error"].as_str().unwrap().contains("core clock limit left in place"), "{note}");
        assert!(writes_since(&app, n).iter().all(|w| w.1 != Setting::CoreClockMax), "{:?}", writes_since(&app, n));
        // The driver takes it again: the next event (Xid 79, off the bus) puts stock back.
        app.log.refuse_value(None);
        watcher_sees(&app, &ring_with(GPU1), xid(79));
        wait_for("stock back", || {
            lock(&app.state.gpu_tuning.stock_back.notes).get(GPU1).is_some_and(|n| n.restored)
        });
        let w = writes_since(&app, n);
        assert_eq!(w.last(), Some(&(GPU1.to_string(), Setting::CoreClockMax, candela_gpu::NO_LIMIT)), "{w:?}");
        assert!(w.contains(&(GPU1.to_string(), Setting::CoreOffset, 0.0)), "{w:?}");
        let note = lock(&app.state.gpu_tuning.stock_back.notes)[GPU1].clone();
        assert_eq!(
            (note.cause.as_str(), note.heading.as_str()),
            ("device_lost", "Stock clocks are back after the card was lost; apply again?")
        );
    }

    /// A start after Candela stopped (same boot) with tuned values on the card:
    /// stock goes back, "Apply at start" leaves the card alone, and the note
    /// outlives a restart. After the PC went down: the same, said so.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_start_after_an_unclean_end_puts_stock_back_instead_of_applying() {
        let mut cfg = Config::default();
        cfg.gpu.apply_at_start = true;
        cfg.gpu.saved.insert(
            GPU1.into(),
            Values {
                power_limit_w: Some(590.0),
                core_offset_mhz: Some(150.0),
                core_clock_max_mhz: Some(1905.0),
                ..Values::default()
            },
        );
        // The card still has them (Candela itself stopped).
        let mut card = rtx();
        card.core.current = 150.0;
        card.extra[0].2.current = 1905.0;
        let app = App::new("stock-back-start", vec![card], cfg.clone());
        marker::write(&app.dir, &marker::Boot::current()).unwrap();
        start(&app.state);
        wait_for("the note", || stock_back::pending_on(&app.state, GPU1));
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(
            app.log.writes(),
            [
                (GPU1.to_string(), Setting::CoreOffset, 0.0),
                (GPU1.to_string(), Setting::CoreClockMax, candela_gpu::NO_LIMIT)
            ],
            "stock back, nothing applied (not even the power limit)"
        );
        let (_, v) = app.call("GET", "/api/gpu", None, false).await;
        assert_eq!(
            v["stock_back"][GPU1]["heading"],
            "Stock clocks are back after Candela stopped without a clean end; apply again?"
        );
        assert_eq!(v["stock_back"][GPU1]["values"]["core_offset_mhz"], json!(150.0));
        // Candela starts again before the user answered: still nothing applied.
        *lock(&app.state.gpu_tuning.stock_back.notes) = BTreeMap::new();
        start(&app.state);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(app.log.writes().len(), 2);
        assert!(stock_back::pending_on(&app.state, GPU1), "kept in its file");

        // The PC went down with them: they are gone with the boot; stock is
        // written where the driver can't tell (the clock limit), and asked.
        let app = App::new("stock-back-earlier", vec![rtx()], cfg);
        let earlier = marker::Boot {
            id: Some("an earlier boot".into()),
            started_ms: Some(1), ..Default::default()
        };
        marker::write(&app.dir, &earlier).unwrap();
        start(&app.state);
        wait_for("the note", || stock_back::pending_on(&app.state, GPU1));
        assert_eq!(app.log.writes(), [(GPU1.to_string(), Setting::CoreClockMax, candela_gpu::NO_LIMIT)]);
        let (_, v) = app.call("GET", "/api/gpu", None, false).await;
        assert_eq!(
            v["stock_back"][GPU1]["heading"],
            "Stock clocks are back after the PC went down with tuned values on; apply again?"
        );
        // The note says it: "Apply at start" had nothing else to skip.
        assert_eq!(v["start_skipped"], Value::Null);
    }

    #[test]
    fn the_watchers_events_that_count() {
        use candela_gputest::logs::LogEvent;
        use stock_back::{Event, of_log};
        assert!(matches!(of_log(&xid(13)), Some(Event::DriverReset(w)) if w.contains("Xid 13")));
        assert!(matches!(of_log(&xid(79)), Some(Event::DeviceLost(_))));
        let wedged = LogEvent::DrmWedged { card: "card1".into(), method: "rebind".into() };
        assert!(matches!(of_log(&wedged), Some(Event::DeviceLost(_))));
        let tdr = LogEvent::Tdr { vendor: None, driver: None };
        assert!(matches!(of_log(&tdr), Some(Event::DriverReset(_))));
        // A reset that recovered still lost the limit.
        let reset = LogEvent::AmdResetDone { pci: None, ok: true };
        assert!(matches!(of_log(&reset), Some(Event::DriverReset(_))));
        for e in [
            LogEvent::HardwareError { id: 18 },
            LogEvent::UnexpectedShutdown { bugcheck: None },
            LogEvent::PreviousShutdownUnexpected,
        ] {
            assert_eq!(of_log(&e), None, "{e:?}");
        }
    }

    mod import;
    mod kept;
    mod manual;
    mod safety;

    /// Configuration files from before GPU tuning load with it off and empty.
    #[test]
    fn old_configs_load_with_reading_only() {
        let old: Config =
            serde_json::from_str(r#"{ "demo": true, "sensors": { "nvml": true } }"#).unwrap();
        assert_eq!(old.gpu, candela_gpu::GpuConfig::default());
        assert!(!old.gpu.apply_at_start && old.gpu.saved.is_empty());
        assert!(
            old.sensors.gpu_counters,
            "Windows' GPU counters are on by default"
        );
    }
}
