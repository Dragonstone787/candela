//! Stock back after a driver reset: the hazard of description
//! gpu-undervolt-interfaces 8.4 (its open question 14). An applied "Efficient"
//! result on NVIDIA is a clock limit plus a positive core offset; after a driver
//! reset, a resume from sleep or a lost card, the limit may be gone while the
//! offset stays, and the offset alone is an overclock. NVML can't say so (it
//! reports no limit), so Candela doesn't guess:
//!
//! - **The events**: the crash watcher's GPU events (an Xid, a TDR, an amdgpu
//!   reset or fault, a wedged card: [`of_log`]), the PC waking from sleep, a
//!   card lost under the stability test, and a start of Candela's after it (or
//!   the PC) stopped with tuned values on a card (the crash marker, [`super::marker`]).
//!   Also a driver installed or a card restarted while tuned values are on it
//!   (survey candidate 5): a driver install event in the logs (Windows'
//!   UserPnp 20003 naming a GPU driver, a DRM device added on Linux), the
//!   driver's version changing between two readings, or the card gone from
//!   the readings and back ([`super::watch`]). And "GPU to stock"
//!   ([`super::emergency`]), which puts every card back.
//! - **Values made with another driver** ([`ask_driver`]): "Apply at start" and
//!   profiles don't apply saved values or a preset made with another driver
//!   or on another card; the note asks instead ("Apply anyway", "Re-run the
//!   confirmation" where a tuning result covers them, "Keep stock"). Nothing
//!   is written for it: the card keeps what it has.
//! - **Which cards**: those with tuned values on them now ([`TUNED`]: the core
//!   and memory clock offsets, the core clock limit, the voltage), from the GPU
//!   page (saved, or on trial) or a profile's preset. A card the automatic
//!   tuning holds is left to the search: every event goes to it too
//!   ([`crate::gpu_tune::upset`]), and it stops at once and puts stock back
//!   itself, offsets first. An event that names no card counts for every card
//!   with tuned values.
//! - **A search that couldn't put stock back** at its end keeps the card held
//!   while it tries again; its note says so ([`tuning_left`]) and goes once
//!   stock is back ([`tuning_back`]).
//! - **What is written**: only those values go back to stock, through the
//!   tuning's guarded restore: the offsets to 0 first, then the clock limit
//!   ([`candela_gpu::guard::RESTORE_ORDER`]), and read back. A voltage the
//!   driver states no stock value for is left to AMD Software's own reset,
//!   and the note says so; the rest still goes back ([`stock_of`]). A change on trial is
//!   dropped (its timer would write the values from before, which may be tuned
//!   values too); its other values (a power limit) go back as on undo.
//! - **After a wake, with "Apply again after sleep" on** (off by default): once
//!   stock is back and the driver settled, the saved values go on again
//!   through the steps of "Apply at start", and the note goes
//!   (`super::after_wake`); where they don't, the note stays and says why.
//! - **Otherwise nothing is applied again by itself**: the card gets a note on the GPU page
//!   ("Stock clocks are back after a driver reset; apply again?") with the
//!   values to apply again, through the page's own warnings and "Keep these
//!   values?". Until the user applies values, keeps stock or resets the card,
//!   "Apply at start" and profiles leave it alone. The notes are kept in a file
//!   next to the configuration ([`FILE`]), so a restart doesn't forget them.

use crate::state::{AppState, lock};
use candela_gpu::guard::{Goal, Guard, Limit, Stock, TUNABLE};
use candela_gpu::{GpuReading, Setting, Values};
use candela_gputest::logs::LogEvent;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

/// The notes' file, in the configuration's folder.
pub const FILE: &str = "gpu-stock-back.json";

/// The values put back to stock: the four the automatic tuning changes.
pub const TUNED: [Setting; 4] = TUNABLE;

/// The waits before each try after an event: the driver may still be coming
/// back after a reset or a wake.
#[cfg(not(test))]
pub const EVENT_TRIES: [Duration; 4] = [
    Duration::ZERO,
    Duration::from_secs(5),
    Duration::from_secs(20),
    Duration::from_secs(60),
];
#[cfg(test)]
pub const EVENT_TRIES: [Duration; 2] = [Duration::ZERO, Duration::from_millis(20)];

/// What happened.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A driver reset or error the crash watcher saw (its words).
    DriverReset(String),
    /// The card was lost (fell off the bus, wedged, or lost under a test).
    DeviceLost(String),
    /// The PC woke from sleep.
    Resumed,
    /// Candela starts after it stopped without a clean end while tuned values
    /// were on a card (`earlier_boot`: the PC went down with them).
    Start { earlier_boot: bool },
    /// The card ran at more voltage than it used at stock with values the
    /// automatic tuning found ([`super::volt_watch`], or a stability test's
    /// readings): the reading and the stock voltage, in words.
    VoltageAbove(String),
    /// A driver was installed while the card had tuned values (its words:
    /// "driver 560.94 → 566.03", or the log's event).
    DriverInstalled(String),
    /// The card went away and came back, or was added again (a device restart
    /// or a driver install), in words.
    DeviceRestarted(String),
    /// The user asked for every card at stock ("GPU to stock").
    Emergency,
}

impl Event {
    fn cause(&self) -> &'static str {
        match self {
            Event::DriverReset(_) => "driver_reset",
            Event::DeviceLost(_) => "device_lost",
            Event::Resumed => "resume",
            Event::Start { .. } => "start",
            Event::VoltageAbove(_) => "voltage_above",
            Event::DriverInstalled(_) => "driver_install",
            Event::DeviceRestarted(_) => "device_restart",
            Event::Emergency => "emergency",
        }
    }

    /// After what, in words.
    fn after(&self) -> &'static str {
        match self {
            Event::DriverReset(_) => "a driver reset",
            Event::DeviceLost(_) => "the card was lost",
            Event::Resumed => "the PC woke from sleep",
            Event::Start { earlier_boot: false } => "Candela stopped without a clean end",
            Event::Start { earlier_boot: true } => "the PC went down with tuned values on",
            Event::VoltageAbove(_) => "the voltage went above what this card uses at stock",
            Event::DriverInstalled(_) => "a driver install",
            Event::DeviceRestarted(_) => "the card went away and came back",
            Event::Emergency => "you asked for stock (GPU to stock)",
        }
    }

    /// A driver failure or a driver change, which counts in the watch window
    /// after "Apply at start" ([`super::start_guard::event`]).
    fn upsets_start(&self) -> bool {
        matches!(self, Event::DriverReset(_) | Event::DeviceLost(_) | Event::DriverInstalled(_) | Event::DeviceRestarted(_))
    }

    /// The note's heading: "Stock clocks are back after a driver reset; apply
    /// again?", or that they couldn't be put back.
    fn heading(&self, restored: bool) -> String {
        match (self, restored) {
            // Not a question: the values themselves did it.
            (Event::VoltageAbove(_), true) => format!("Stock clocks are back: {}", self.after()),
            (Event::Emergency, true) => "Stock clocks are back: you asked for it (GPU to stock); apply again?".into(),
            (_, true) => format!("Stock clocks are back after {}; apply again?", self.after()),
            (_, false) => format!("Stock clocks couldn't be put back after {}", self.after()),
        }
    }

    fn detail(&self) -> Option<String> {
        match self {
            Event::DriverReset(w) | Event::DeviceLost(w) | Event::VoltageAbove(w) | Event::DriverInstalled(w) | Event::DeviceRestarted(w) => {
                Some(w.clone())
            }
            Event::Resumed | Event::Start { .. } | Event::Emergency => None,
        }
    }
}

/// The crash watcher's event as one of these: every GPU driver event, a reset
/// that recovered included (the reset is what loses the clock limit), but not
/// the PC's own shutdowns and hardware errors.
pub fn of_log(e: &LogEvent) -> Option<Event> {
    match e {
        LogEvent::HardwareError { .. }
        | LogEvent::CorrectedHardwareError { .. }
        | LogEvent::UnexpectedShutdown { .. }
        | LogEvent::PreviousShutdownUnexpected => {
            None
        }
        // Xid 79: the card fell off the bus.
        LogEvent::NvidiaXid { xid: 79, .. } | LogEvent::DrmWedged { .. } => Some(Event::DeviceLost(e.summary())),
        LogEvent::DriverInstalled { .. } => Some(Event::DriverInstalled(e.summary())),
        LogEvent::DeviceAdded { .. } => Some(Event::DeviceRestarted(e.summary())),
        _ => Some(Event::DriverReset(e.summary())),
    }
}

/// A card's note on the GPU page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub card_name: String,
    /// `driver_reset`, `device_lost`, `resume` or `start`.
    pub cause: String,
    pub heading: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub at_ms: i64,
    /// Stock is back; `false`: it couldn't be put back (`error` says why).
    pub restored: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The values to apply again (the fields of `PUT /api/gpu/{id}`).
    pub values: Values,
    /// `driver_changed` for a profile's preset: its name ("Apply anyway" lets
    /// the profile apply it; the page writes nothing itself).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    /// `driver_changed`: the tuning result whose confirmation can be run again
    /// on the new driver, where one covers the values.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm: Option<ConfirmOffer>,
}

/// A tuning result whose confirmation can run again ("Re-run the confirmation").
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ConfirmOffer {
    pub record_id: String,
    pub goal: String,
}

/// The note's cause when values were made with another driver or card.
pub const DRIVER_CAUSE: &str = "driver_changed";

/// The state, part of [`super::Tuning`].
#[derive(Default)]
pub struct StockBack {
    /// The notes, by GPU id.
    pub(super) notes: std::sync::Mutex<BTreeMap<String, Note>>,
    /// Cards being put back now.
    busy: std::sync::Mutex<BTreeSet<String>>,
}

/// The API fields of the tuned values.
fn fields() -> Vec<&'static str> {
    TUNED.iter().map(|s| candela_gpu::field(*s, s.unit())).collect()
}

/// The tuned settings among `v`.
fn tuned_in(v: &Values) -> BTreeSet<Setting> {
    TUNED
        .iter()
        .copied()
        .filter(|s| v.get(candela_gpu::field(*s, s.unit())).is_some())
        .collect()
}

fn path(st: &AppState) -> PathBuf {
    st.config_path.with_file_name(FILE)
}

fn save(st: &AppState) {
    let notes = lock(&st.gpu_tuning.stock_back.notes).clone();
    let p = path(st);
    let result = if notes.is_empty() {
        match candela_games::files::remove(&p) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        }
    } else {
        serde_json::to_vec_pretty(&notes)
            .map_err(|e| e.to_string())
            .and_then(|b| candela_games::files::write(&p, &b).map_err(|e| e.to_string()))
    };
    if let Err(e) = result {
        tracing::warn!("GPU: can't keep the stock-back notes in {}: {e}", p.display());
    }
}

/// At start: the notes a restart kept.
pub fn load(st: &AppState) {
    let Ok(bytes) = std::fs::read(path(st)) else { return };
    match serde_json::from_slice::<BTreeMap<String, Note>>(&bytes) {
        Ok(notes) => *lock(&st.gpu_tuning.stock_back.notes) = notes,
        Err(e) => tracing::warn!("GPU: the stock-back notes can't be read: {e}"),
    }
}

/// The cards with a note: "Apply at start" and profiles leave them alone.
pub fn pending(st: &AppState) -> BTreeSet<String> {
    lock(&st.gpu_tuning.stock_back.notes).keys().cloned().collect()
}

/// Whether GPU `id` has a note.
pub fn pending_on(st: &AppState, id: &str) -> bool {
    lock(&st.gpu_tuning.stock_back.notes).contains_key(id)
}

/// The user applied values, kept stock or reset GPU `id`: its note goes.
pub fn clear(st: &AppState, id: &str) {
    if lock(&st.gpu_tuning.stock_back.notes).remove(id).is_some() {
        save(st);
    }
}

/// Whether a change touches the tuned values (and so answers a note).
pub fn answers(v: &Values) -> bool {
    !tuned_in(v).is_empty()
}

/// The notes for `GET /api/gpu`, by GPU id.
pub fn view(st: &AppState) -> Value {
    json!(*lock(&st.gpu_tuning.stock_back.notes))
}

/// The cards with tuned values on them now, with the settings to put back and
/// the values to apply again. Held cards and cards stock is back on already
/// are left out.
fn tuned_now(st: &AppState) -> BTreeMap<String, (BTreeSet<Setting>, Values)> {
    let mut out: BTreeMap<String, (BTreeSet<Setting>, Values)> = BTreeMap::new();
    // Saved values are on the cards while the crash marker says values took.
    let on = !matches!(
        super::marker::check(&super::marker_dir(st), &super::marker::Boot::current()),
        super::marker::Found::Nothing
    );
    let saved = lock(&st.config).gpu.saved.clone();
    if on {
        for (id, v) in &saved {
            let s = tuned_in(v);
            if !s.is_empty() {
                out.insert(id.clone(), (s, v.clone()));
            }
        }
    }
    for (id, t) in lock(&st.gpu_tuning.trials).iter() {
        let s: BTreeSet<Setting> = t
            .changes
            .iter()
            .flat_map(|d| d.results.iter().filter(|r| r.ok && TUNED.contains(&r.setting)).map(|r| r.setting))
            .collect();
        if !s.is_empty() {
            let e = out.entry(id.clone()).or_insert_with(|| (BTreeSet::new(), saved.get(id).cloned().unwrap_or_default()));
            e.0.extend(s);
        }
    }
    for (id, v) in super::profile::tuned_cards(st) {
        let s = tuned_in(&v);
        if !s.is_empty() {
            let e = out.entry(id).or_insert_with(|| (BTreeSet::new(), v.clone()));
            e.0.extend(s);
            e.1 = v;
        }
    }
    let notes = lock(&st.gpu_tuning.stock_back.notes);
    out.retain(|id, _| !st.gpu.is_held(id) && !notes.get(id).is_some_and(|n| n.restored));
    out
}

/// The tuned values on each card now, as Candela put them there: the saved
/// ones (while the crash marker says values took), a profile's preset over
/// them, and a change on trial over both (the values it wrote). Only the
/// tuned fields ([`TUNED`]); held cards and cards stock is back on already are
/// left out. Reads no driver.
pub(crate) fn applied_now(st: &AppState) -> BTreeMap<String, Values> {
    let on = !matches!(
        super::marker::check(&super::marker_dir(st), &super::marker::Boot::current()),
        super::marker::Found::Nothing
    );
    let mut out: BTreeMap<String, Values> = BTreeMap::new();
    let put = |out: &mut BTreeMap<String, Values>, id: &str, field: &str, v: Option<f64>| {
        if let Some(v) = v {
            out.entry(id.to_string()).or_default().set(field, Some(v));
        }
    };
    if on {
        for (id, v) in lock(&st.config).gpu.saved.iter() {
            for f in fields() {
                put(&mut out, id, f, v.get(f));
            }
        }
    }
    for (id, v) in super::profile::tuned_cards(st) {
        for f in fields() {
            put(&mut out, &id, f, v.get(f));
        }
    }
    for (id, t) in lock(&st.gpu_tuning.trials).iter() {
        for d in &t.changes {
            for r in d.results.iter().filter(|r| r.ok && TUNED.contains(&r.setting)) {
                if super::no_limit_taken(d, r) {
                    // No clock limit is no tuned value, as a saved value back
                    // at its default is forgotten (and the top it reads at
                    // moves with the offset: 2190 MHz at +60 on a card whose
                    // stock top is 2130).
                    if let Some(v) = out.get_mut(id.as_str()) {
                        v.set(r.field, None);
                    }
                    continue;
                }
                put(&mut out, id, r.field, Some(r.applied.unwrap_or(r.requested)));
            }
        }
    }
    out.retain(|_, v| !v.is_empty());
    let notes = lock(&st.gpu_tuning.stock_back.notes);
    out.retain(|id, _| !st.gpu.is_held(id) && !notes.get(id).is_some_and(|n| n.restored));
    out
}

/// An event: stock goes back on the cards with tuned values (`card`, or all of
/// them when the event names none), on a thread of its own. Nothing happens,
/// and no driver is opened, when no card has tuned values.
pub fn seen(st: &Arc<AppState>, card: Option<&str>, event: Event) {
    if event == Event::Resumed {
        super::woke(st);
    }
    // A search running on the card stops and puts stock back itself.
    crate::gpu_tune::upset(st, card, &event);
    // Within a minute of "Apply at start" a driver failure switches it off.
    if event.upsets_start() {
        super::start_guard::event(st, card, event.after());
    }
    let mut cards = tuned_now(st);
    if let Some(id) = card {
        cards.retain(|k, _| k == id);
    }
    if cards.is_empty() {
        return;
    }
    tracing::warn!(
        "GPU: {} with tuned values on {}: putting stock back",
        event.detail().unwrap_or_else(|| event.cause().to_string()),
        cards.keys().cloned().collect::<Vec<_>>().join(", ")
    );
    let st = Arc::clone(st);
    let spawned = std::thread::Builder::new()
        .name("gpu-stock-back".into())
        .spawn(move || {
            let ids: Vec<String> = cards.keys().cloned().collect();
            put_back(&st, cards, &event, &EVENT_TRIES);
            // "Apply again after sleep": the saved values go on again by
            // themselves, where the user turned that on.
            if event == Event::Resumed {
                super::after_wake(&st, &ids);
            }
        });
    if let Err(e) = spawned {
        tracing::error!("GPU: stock couldn't be put back (no thread): {e}");
    }
}

/// Whether GPU `id`'s note is the one a wake left with stock back on the
/// card: what "Apply again after sleep" applies over (`super::after_wake`).
pub(super) fn waits_after_wake(st: &AppState, id: &str) -> bool {
    lock(&st.gpu_tuning.stock_back.notes)
        .get(id)
        .is_some_and(|n| n.restored && n.cause == Event::Resumed.cause())
}

/// "Apply again after sleep" didn't put GPU `id`'s values back on (`why`):
/// its note keeps asking, and says so.
pub(super) fn not_applied(st: &AppState, id: &str, why: &str) {
    let name = {
        let mut notes = lock(&st.gpu_tuning.stock_back.notes);
        let Some(n) = notes.get_mut(id) else { return };
        n.detail = Some(format!("Apply again after sleep didn't apply your values: {why}"));
        n.card_name.clone()
    };
    save(st);
    tracing::warn!("GPU {name}: not applied again after sleep: {why}");
    st.history.event(
        crate::history::EventKind::Gpu,
        "stock_back",
        format!("{name}: values not applied again after sleep: {why}"),
        Some(id),
    );
}

/// "Apply again after sleep" put GPU `id`'s saved values back on: its note
/// goes. Returns the card's name.
pub(super) fn applied_again(st: &AppState, id: &str) -> String {
    let name = lock(&st.gpu_tuning.stock_back.notes)
        .remove(id)
        .map_or_else(|| id.to_string(), |n| n.card_name);
    save(st);
    st.history.event(
        crate::history::EventKind::Gpu,
        "applied",
        format!("{name}: saved values applied again after the PC woke from sleep"),
        Some(id),
    );
    name
}

/// At start, after the crash marker was found (`earlier_boot`: from an earlier
/// boot): the cards with saved tuned values get stock back, on a thread of its
/// own. Returns every card "Apply at start" must leave alone: those, and those
/// with a note kept from before.
pub fn at_start(st: &Arc<AppState>, marker: Option<bool>, tries: &'static [Duration]) -> BTreeSet<String> {
    let mut skip = pending(st);
    let Some(earlier_boot) = marker else { return skip };
    let mut cards = tuned_now(st);
    cards.retain(|id, _| !skip.contains(id));
    if cards.is_empty() {
        return skip;
    }
    skip.extend(cards.keys().cloned());
    let st = Arc::clone(st);
    let spawned = std::thread::Builder::new()
        .name("gpu-stock-back".into())
        .spawn(move || put_back(&st, cards, &Event::Start { earlier_boot }, tries));
    if let Err(e) = spawned {
        tracing::error!("GPU: stock couldn't be put back at start (no thread): {e}");
    }
    skip
}

/// Puts stock back on each card, tries a few times, and notes the outcome.
pub(super) fn put_back(
    st: &AppState,
    cards: BTreeMap<String, (BTreeSet<Setting>, Values)>,
    event: &Event,
    tries: &[Duration],
) {
    for (id, (settings, values)) in cards {
        if !lock(&st.gpu_tuning.stock_back.busy).insert(id.clone()) {
            continue;
        }
        drop_trial(st, &id);
        super::profile::stock_back(st, &id, &fields());
        let mut outcome: Result<(String, Option<String>), String> = Err("not tried".into());
        for wait in tries {
            if !wait.is_zero() {
                std::thread::sleep(*wait);
            }
            if st.shutdown.load(Ordering::SeqCst) {
                break;
            }
            outcome = restore(st, &id, &settings);
            if outcome.is_ok() {
                break;
            }
        }
        lock(&st.gpu_tuning.stock_back.busy).remove(&id);
        let (restored, error, name, remark) = match outcome {
            Ok((name, remark)) => (true, None, name, remark),
            Err(e) => (false, Some(e), id.clone(), None),
        };
        // What happened, and what was left as it is (a voltage only AMD
        // Software can reset).
        let detail: Vec<String> = event.detail().into_iter().chain(remark.clone()).collect();
        let note = Note {
            card_name: name.clone(),
            cause: event.cause().into(),
            heading: event.heading(restored),
            detail: (!detail.is_empty()).then(|| detail.join(". ")),
            at_ms: crate::history::now_ms(),
            restored,
            error: error.clone(),
            values,
            preset: None,
            confirm: None,
        };
        match &error {
            None => tracing::warn!("GPU {name}: {}", note.heading),
            Some(e) => tracing::error!("GPU {name}: stock couldn't be put back: {e}"),
        }
        if let Some(r) = &remark {
            tracing::warn!("GPU {name}: {r}");
        }
        let text = match (&error, &remark) {
            (None, Some(r)) => format!("{name}: stock clocks put back after {}. {r}", event.after()),
            (None, None) => format!("{name}: stock clocks put back after {}", event.after()),
            (Some(e), _) => format!("{name}: stock clocks couldn't be put back after {}: {e}", event.after()),
        };
        st.history.event(crate::history::EventKind::Gpu, "stock_back", text, Some(&id));
        lock(&st.gpu_tuning.stock_back.notes).insert(id, note);
        save(st);
    }
}

/// The note's cause when a search couldn't put stock back at its end.
const TUNING_CAUSE: &str = "tuning";

/// A search of the automatic tuning couldn't put stock back on GPU `id` at its
/// end (`error`): the card's note says so, and "Apply at start" and profiles
/// leave it alone until stock is back or the user resets it.
pub fn tuning_left(st: &AppState, id: &str, name: &str, error: &str) {
    let note = Note {
        card_name: name.to_string(),
        cause: TUNING_CAUSE.into(),
        heading: "Stock clocks couldn't be put back after the automatic tuning: Candela tries again; reset the card if they don't come back".into(),
        detail: None,
        at_ms: crate::history::now_ms(),
        restored: false,
        error: Some(error.to_string()),
        values: Values::default(),
        preset: None,
        confirm: None,
    };
    tracing::error!("GPU {name}: the automatic tuning couldn't put stock back: {error}");
    st.history.event(
        crate::history::EventKind::Gpu,
        "stock_back",
        format!("{name}: the automatic tuning couldn't put stock clocks back: {error}"),
        Some(id),
    );
    lock(&st.gpu_tuning.stock_back.notes).insert(id.to_string(), note);
    save(st);
}

/// Stock is back on GPU `id` after [`tuning_left`]: its note goes.
pub fn tuning_back(st: &AppState, id: &str, name: &str) {
    let gone = {
        let mut notes = lock(&st.gpu_tuning.stock_back.notes);
        let ours = notes.get(id).is_some_and(|n| n.cause == TUNING_CAUSE);
        ours && notes.remove(id).is_some()
    };
    if gone {
        save(st);
    }
    tracing::info!("GPU {name}: stock is back after the automatic tuning");
    st.history.event(
        crate::history::EventKind::Gpu,
        "stock_back",
        format!("{name}: stock clocks put back after the automatic tuning"),
        Some(id),
    );
}

/// A change on trial is dropped without writing its tuned values back; its
/// other values (a power limit) go back as on undo. The same for a write-back
/// that failed.
fn drop_trial(st: &AppState, id: &str) {
    // Stock goes over it: nothing for a start after a crash to write back.
    super::journal::forget_trial(st, id);
    let mut previous = Values::default();
    if let Some(t) = lock(&st.gpu_tuning.trials).remove(id) {
        previous = t.previous;
    }
    if let Some(f) = lock(&st.gpu_tuning.failed).remove(id) {
        for field in Values::FIELDS {
            if previous.get(field).is_none() {
                previous.set(field, f.previous.get(field));
            }
        }
    }
    for f in fields() {
        previous.set(f, None);
    }
    if previous.is_empty() {
        return;
    }
    if let Err(e) = super::write_back(st, id, &previous) {
        tracing::warn!("GPU {id}: the other values from before the change on trial didn't go back: {}", e.error);
    }
}

/// The stock values of `settings` as the card states them now (the driver's
/// defaults; NVIDIA's clock limit as at the stock offset, since the driver
/// moves its span with the offset still on the card: [`Limit::of`]). Unlike
/// the tuning's start, the live readings aren't checked: after a reset they
/// may be odd, and stock is the safe way back. Its clock limit goes back as
/// no limit, a reset of the locked clocks, whatever offset is on.
///
/// A core voltage the driver states no default for (AMD on Windows without
/// ADLX's newer tuning interface) can't be put back by Candela. That doesn't
/// stop the rest: the other values go back, and the second part of the answer
/// says plainly that the voltage is left for AMD Software's own reset. A
/// lowered core clock is left with it: the voltage may be lowered for that
/// clock, and a low voltage at the full clock is the less stable state.
pub(crate) fn stock_of(g: &GpuReading, settings: &BTreeSet<Setting>) -> Result<(Stock, Option<String>), String> {
    let mut limits = BTreeMap::new();
    let mut unknown = Vec::new();
    let mut voltage_left = false;
    for s in settings {
        match Limit::of(g, *s) {
            Some(l) => {
                limits.insert(*s, l);
            }
            None if *s == Setting::Voltage && g.control(*s).and_then(candela_gpu::Control::range).is_some() => {
                voltage_left = true;
            }
            None => unknown.push(s.label()),
        }
    }
    if !unknown.is_empty() {
        return Err(format!("the card states no stock value for the {}", unknown.join(", ")));
    }
    let mut remark = None;
    if voltage_left {
        let now = |s: Setting| g.control(s).and_then(candela_gpu::Control::range).map(|r| r.current);
        let mut clocks_left = Vec::new();
        for s in [Setting::CoreOffset, Setting::CoreClockMax] {
            let lowered = !g.takes_no_limit(s)
                && limits.get(&s).zip(now(s)).is_some_and(|(l, v)| v < l.stock - 1e-6);
            if lowered {
                limits.remove(&s);
                clocks_left.push(s.label());
            }
        }
        let mut text = "The core voltage is left as it is: this driver states no stock value for it, so Candela can't put it back. Reset it in AMD Software (its own reset of the tuning)".to_string();
        if !clocks_left.is_empty() {
            text.push_str(&format!(
                ". The lowered {} is left too, as the voltage may be lowered for it",
                clocks_left.join(" and ")
            ));
        }
        if limits.is_empty() {
            return Err(text);
        }
        remark = Some(text);
    }
    Ok((Stock { card: g.id.clone(), vendor: g.vendor, limits }, remark))
}

/// Stock back on one card: the card's name and what was left as it is (see
/// [`stock_of`]), or why not.
fn restore(st: &AppState, id: &str, settings: &BTreeSet<Setting>) -> Result<(String, Option<String>), String> {
    let ctx = super::context(st);
    let hold = st.gpu.hold(id, ctx).map_err(|e| e.to_string())?;
    let g = st.gpu.held_reading(&hold, ctx).ok_or_else(|| format!("{id} isn't listed"))?;
    let (stock, remark) = stock_of(&g, settings)?;
    st.gpu.guarded_restore(&hold, ctx, &Guard::new(Goal::Efficient, stock))?;
    Ok((g.name, remark))
}

/// Values made with another driver or card than GPU `id` has now (`diff`, in
/// words): "Apply at start" or a profile (`preset`: its name) leaves them off
/// the card, and the card's note asks. Nothing is written. A note already
/// there (stock put back after an event) stays.
pub fn ask_driver(st: &AppState, id: &str, name: &str, values: &Values, diff: &str, preset: Option<&str>) {
    if pending_on(st, id) {
        return;
    }
    let mut tuned = Values::default();
    for f in fields() {
        tuned.set(f, values.get(f));
    }
    let confirm = crate::gpu_tune::confirm_offer(st, id, values);
    let what = match preset {
        Some(p) => format!("Preset {p} was made with another driver or card ({diff})"),
        None => format!("Your values were made with another driver or card ({diff})"),
    };
    let note = Note {
        card_name: name.to_string(),
        cause: DRIVER_CAUSE.into(),
        heading: format!("{what}: apply them anyway?"),
        detail: None,
        at_ms: crate::history::now_ms(),
        restored: true,
        error: None,
        values: tuned,
        preset: preset.map(str::to_string),
        confirm,
    };
    tracing::warn!("GPU {name}: {what:?}: not applied by itself until you answer on the Performance page");
    st.history.event(
        crate::history::EventKind::Gpu,
        "driver_changed",
        format!("{name}: {what}: not applied by itself"),
        Some(id),
    );
    lock(&st.gpu_tuning.stock_back.notes).insert(id.to_string(), note);
    save(st);
}

/// Whether GPU `id`'s note is about values made with another driver.
pub fn driver_note_on(st: &AppState, id: &str) -> bool {
    lock(&st.gpu_tuning.stock_back.notes).get(id).is_some_and(|n| n.cause == DRIVER_CAUSE)
}
