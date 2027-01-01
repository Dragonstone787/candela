//! Sensor history: chosen readings logged once a second to files in the data
//! folder, kept as they are for a day and as per-minute summaries (minimum,
//! average, maximum) for a month. The Monitor and Home pages graph them.
//!
//! A thread of its own samples the readings every second (whole seconds, UTC)
//! and keeps the rows in memory: every minute they go to the files as one
//! record, and every quarter of an hour the finished minutes' summaries. The files
//! are segments that are only appended to and removed once old (format in
//! `history/format.rs`, files in `history/store.rs`): no database, no other
//! process, nothing synced to the disk. A crash loses at most the last minute of
//! seconds; the summaries it left unwritten are made from the seconds at the next
//! start.
//!
//! Times are UTC, so daylight saving changes nothing; a clock set back starts new
//! segments, and reading merges them by time. A write that fails (a full disk)
//! stops logging until a try 10 minutes later: the status says why, and what
//! waits in memory meanwhile stays within bounds. Nothing here can stop the
//! service: the thread recovers from a panic like the others.
//!
//! Logged by default: CPU and GPU temperature and load, GPU power and clock, the
//! coolant, the WireView's power and every fan and pump that reports its speed.
//! Any other reading can be added (`history` in the settings). What happened
//! meanwhile is kept with them (`history/events.rs`), and longer than both a summary
//! of each game played (`sessions.rs`, on this thread too).

mod api;
mod block;
mod csv;
mod events;
mod format;
mod query;
mod read;
mod store;

pub(crate) use api::only;
pub use api::{get_events, routes};
#[cfg(test)]
pub use csv::iso;
pub use events::{EventKind, HistoryEvent};
pub use query::Ask;

use crate::devices::DeviceSnapshot;
use crate::quick;
use crate::state::{AppState, lock};
use block::{Block, Info, Minute};
use format::{Summary, Tier};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use store::{Keep, Store};

/// The readings logged unless the settings leave them out, besides every fan and
/// pump that reports its speed.
pub const DEFAULTS: &[&str] = &[
    "cpu.temp",
    "cpu.load",
    "cpu.power",
    "gpu.temp",
    "gpu.hotspot",
    "gpu.vram_temp",
    "gpu.load",
    "gpu.power",
    "gpu.clock",
    quick::COOLANT,
    "mem.load",
    crate::pc_power::PC_POWER,
    "wireview.power",
    "disk.temp",
    "disk.read",
    "disk.write",
    "net.down",
    "net.up",
];
/// A fan's or pump's speed: `fan:<device>/<channel>`.
pub const FAN: &str = "fan:";
/// Most readings logged.
pub const MAX_READINGS: usize = 512;
/// Longest reading name, bytes.
const MAX_NAME: usize = 200;
/// How old a value may be to be logged.
const FRESH: Duration = Duration::from_secs(5);
/// Per-second rows are written this often.
const WRITE_ROWS: Duration = Duration::from_secs(60);
/// Finished minutes are written this often.
const WRITE_MINUTES: Duration = Duration::from_secs(15 * 60);
/// Old files are removed this often.
const TRIM_EVERY: Duration = Duration::from_secs(10 * 60);
/// After a failed write, the next try waits this long.
const RETRY: Duration = Duration::from_secs(10 * 60);
/// The list of readings and their names are made again this often.
const REFRESH: Duration = Duration::from_secs(10);
/// Most rows that wait in memory while writing fails: 10 minutes of seconds,
/// 2 hours of minutes.
const MAX_WAITING_ROWS: usize = 600;
const MAX_WAITING_MINUTES: usize = 120;
const MAX_WAITING_EVENTS: usize = 1000;
/// A step back of the clock by less than this skips seconds; more starts new
/// segments.
const SMALL_STEP_BACK_S: i64 = 5;

/// What is logged and for how long (`history` in the settings file).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HistorySettings {
    /// Logging on (the default).
    pub enabled: bool,
    /// Readings logged besides the defaults (`sensor:<id>`, `gpu.hotspot`, ...).
    pub readings: Vec<String>,
    /// Default readings not logged.
    pub excluded: Vec<String>,
    /// Hours the per-second values are kept (1 to 168).
    pub raw_hours: u32,
    /// Days the per-minute summaries and the events are kept (1 to 365).
    pub days: u32,
    /// Most megabytes the files may take (16 to 65536): past it the oldest
    /// per-second values go first.
    pub max_mb: u32,
    /// The frame rate is measured while a game runs, for its record
    /// (`sessions.rs`) and logged as `game.fps`. Off by default: Windows wants
    /// administrator rights or RivaTuner Statistics Server for it.
    pub game_frames: bool,
}

impl Default for HistorySettings {
    fn default() -> Self {
        Self {
            enabled: true,
            readings: Vec::new(),
            excluded: Vec::new(),
            raw_hours: 24,
            days: 30,
            max_mb: 256,
            game_frames: false,
        }
    }
}

impl HistorySettings {
    pub const RAW_HOURS: std::ops::RangeInclusive<u32> = 1..=168;
    pub const DAYS: std::ops::RangeInclusive<u32> = 1..=365;
    pub const MAX_MB: std::ops::RangeInclusive<u32> = 16..=65536;

    /// Refuses settings out of range; drops repeated names.
    pub fn checked(mut self) -> Result<Self, String> {
        let range = |what: &str, v: u32, r: std::ops::RangeInclusive<u32>| {
            if r.contains(&v) {
                Ok(())
            } else {
                Err(format!("{what} must be from {} to {}", r.start(), r.end()))
            }
        };
        range("raw_hours", self.raw_hours, Self::RAW_HOURS)?;
        range("days", self.days, Self::DAYS)?;
        range("max_mb", self.max_mb, Self::MAX_MB)?;
        for (what, list) in [("readings", &mut self.readings), ("excluded", &mut self.excluded)] {
            if list.len() > MAX_READINGS {
                return Err(format!("{what}: at most {MAX_READINGS} names"));
            }
            if let Some(bad) = list.iter().find(|n| !valid_name(n)) {
                return Err(format!(
                    "{what}: {:?} is not a reading's name (1 to {MAX_NAME} bytes, no spaces, commas or control characters)",
                    bad.chars().take(40).collect::<String>()
                ));
            }
            let mut seen = std::collections::HashSet::new();
            list.retain(|n| seen.insert(n.clone()));
        }
        Ok(self)
    }

    /// How long each tier is kept, and the size cap (out-of-range values in a
    /// hand-edited file are brought into range).
    fn keep(&self) -> Keep {
        let hours = i64::from(self.raw_hours.clamp(*Self::RAW_HOURS.start(), *Self::RAW_HOURS.end()));
        let days = i64::from(self.days.clamp(*Self::DAYS.start(), *Self::DAYS.end()));
        Keep {
            seconds_ms: hours * 3_600_000,
            minutes_ms: days * 86_400_000,
            events_ms: days * 86_400_000,
            max_bytes: u64::from(self.max_mb.clamp(*Self::MAX_MB.start(), *Self::MAX_MB.end())) << 20,
        }
    }
}

/// A reading's name as the settings and the API take it: no spaces, and no
/// commas, which part the names asked for.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME
        && !name.chars().any(|c| c.is_control() || c.is_whitespace() || c == ',')
}

/// The history folder: the data folder's `candela/history` for the account's own
/// service, else `history` beside the settings file (`--config`).
pub fn folder(own_service: bool, config_path: &Path) -> PathBuf {
    let data = own_service.then(dirs::data_local_dir).flatten();
    match data {
        Some(d) => d.join("candela").join("history"),
        None => config_path
            .parent()
            .map_or_else(|| PathBuf::from("history"), |p| p.join("history")),
    }
}

/// Now, in milliseconds since 1970 (UTC).
pub fn now_ms() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_millis()).unwrap_or(i64::MAX),
        Err(e) => -i64::try_from(e.duration().as_millis()).unwrap_or(i64::MAX),
    }
}

/// The logging's state, for `/api/status` and the settings.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Status {
    /// Values are being logged.
    pub logging: bool,
    /// Readings with a value in the last second.
    pub readings: usize,
    /// Why logging stopped (a full disk, the folder can't be made), if it did.
    pub error: Option<String>,
    /// Bytes the files take.
    pub bytes: u64,
    pub files: usize,
    /// The oldest time kept, ms since 1970.
    pub oldest_ms: Option<i64>,
}

/// The history: its files and what waits to be written, once started.
#[derive(Default)]
pub struct HistoryService {
    inner: Mutex<Option<Inner>>,
    status: Mutex<Status>,
    /// Events recorded, waiting for the history thread.
    queue: Mutex<events::Queue>,
}

impl HistoryService {
    /// Whether its folder is open, so that what it kept can be read.
    pub fn is_open(&self) -> bool {
        lock(&self.inner).is_some()
    }

    /// The logging's state now.
    pub fn status(&self) -> Status {
        lock(&self.status).clone()
    }

    /// Opens the folder: reads the index of the files there, makes the minutes a
    /// crash left unwritten and removes what is too old. Logging starts with
    /// [`spawn`]. False when the folder can't be used (the status says why).
    pub fn open(&self, dir: &Path, settings: &HistorySettings) -> bool {
        let now = now_ms();
        match Store::open(dir) {
            Ok(mut store) => {
                let made = catch_up(&mut store, now.div_euclid(1000));
                if made > 0 {
                    tracing::info!("history: {made} minutes made from the seconds a stop left unwritten");
                }
                store.trim(now, settings.keep());
                tracing::info!(
                    "history: {} ({} files, {} kB)",
                    dir.display(),
                    store.files(),
                    store.bytes() / 1024
                );
                let inner = Inner::new(store);
                *lock(&self.status) = inner.status(settings.enabled, 0);
                *lock(&self.inner) = Some(inner);
                true
            }
            Err(e) => {
                let error = format!("the history's folder can't be used: {e}");
                let mut status = lock(&self.status);
                // Said once while it stays the same: it is tried again every minute.
                if status.error.as_deref() == Some(error.as_str()) {
                    tracing::debug!("history: still cannot open {}: {e}", dir.display());
                } else {
                    tracing::warn!("history: cannot open {}: {e}; tried again every minute", dir.display());
                }
                status.error = Some(error);
                false
            }
        }
    }

    /// Writes what waits and closes the files (shutting down). Nothing is logged
    /// after this.
    pub fn close(&self) {
        let mut inner = lock(&self.inner);
        if let Some(i) = inner.as_mut() {
            // Taken under `inner`'s lock, like the history thread and queries do.
            i.events.extend(self.take_events());
            i.write_all(Instant::now(), true);
            i.store.close();
            let status = i.status(false, 0);
            *lock(&self.status) = status;
        }
        *inner = None;
    }

    /// Writes what waits now, the minute being summed up excepted (the PC goes
    /// to sleep).
    pub fn write_now(&self) {
        self.with(|inner| {
            inner.events.extend(self.take_events());
            inner.write_all(Instant::now(), false);
        });
    }

    /// Runs `f` on the opened history, if it is.
    fn with<T>(&self, f: impl FnOnce(&mut Inner) -> T) -> Option<T> {
        lock(&self.inner).as_mut().map(f)
    }
}

/// How often a history folder that can't be opened is tried again.
pub const OPEN_AGAIN: Duration = Duration::from_secs(60);

/// Opens the history's folder and starts logging there, with the games' records;
/// when it can't be opened (a full drive at the start), tries again every `every`
/// until it can or the service stops. True when it opened at once.
pub fn start(state: &Arc<AppState>, folder: PathBuf, every: Duration) -> bool {
    let open = move |state: &Arc<AppState>| {
        let settings = lock(&state.config).history.clone();
        if !state.history.open(&folder, &settings) {
            return false;
        }
        state.sessions.open(&folder);
        spawn(Arc::clone(state));
        true
    };
    if open(state) {
        return true;
    }
    let st = Arc::clone(state);
    let spawned = std::thread::Builder::new().name("history-open".into()).spawn(move || {
        while st.shutdown.wait_until(Instant::now() + every) {
            if open(&st) {
                tracing::info!("history: the folder can be used now");
                return;
            }
        }
    });
    if let Err(e) = spawned {
        tracing::error!("cannot start trying the history's folder again: {e}");
    }
    false
}

/// Starts logging: a sample every second until shutdown. Call after
/// [`HistoryService::open`].
pub fn spawn(state: Arc<AppState>) {
    let spawned = std::thread::Builder::new()
        .name("history".into())
        .spawn(move || run(&state));
    if let Err(e) = spawned {
        tracing::error!("cannot start the history thread: {e}");
    }
}

fn run(state: &Arc<AppState>) {
    let mut guard = crate::supervise::Guard::new("the history thread");
    let mut sampler = Sampler::default();
    let mut watch = events::Watch::default();
    while !state.shutdown.load(Ordering::Relaxed) {
        let pause = guard.run(|| tick(state, &mut sampler, &mut watch)).err();
        // Just after the next whole second: the monitor has published by then.
        let wait = pause.unwrap_or_else(|| {
            let into = now_ms().rem_euclid(1000);
            Duration::from_millis(u64::try_from(1000 - into + 200).unwrap_or(1000))
        });
        state.shutdown.wait_until(Instant::now() + wait);
    }
}

/// One second: a sample, the events, and what is due to be written or removed.
fn tick(state: &Arc<AppState>, sampler: &mut Sampler, watch: &mut events::Watch) {
    {
        let cfg = lock(&state.config);
        if sampler.settings != cfg.history {
            sampler.settings = cfg.history.clone();
            sampler.made = None;
        }
    }
    let settings = &sampler.settings;
    let mono = Instant::now();
    state.history.keep_events(settings.enabled);
    if !settings.enabled {
        crate::sessions::off(state);
        let status = state.history.with(|inner| {
            if !inner.paused {
                inner.events.clear();
                inner.write_all(mono, true);
                inner.store.close();
                inner.paused = true;
            }
            inner.status(false, 0)
        });
        if let Some(s) = status {
            *lock(&state.history.status) = s;
        }
        return;
    }
    sampler.refresh(state, mono);
    let games = watch.look(state, mono);
    crate::sessions::tick(state, games, sampler.settings.game_frames, mono);
    let values = sampler.sample(state);
    let t = now_ms().div_euclid(1000);
    let slots = &sampler.slots;
    let settings = &sampler.settings;
    let status = state.history.with(|inner| {
        inner.paused = false;
        inner.add(t, values.iter().map(|&(i, v)| (&slots[i].info, v)), mono);
        // Under `inner`'s lock, so a query sees each event in one place or the other.
        inner.events.extend(state.history.take_events());
        inner.write_due(mono, settings);
        inner.status(true, values.len())
    });
    if let Some(s) = status {
        *lock(&state.history.status) = s;
    }
}

/// Where a reading's value comes from.
#[derive(Clone, Debug, PartialEq)]
enum Source {
    /// A signal on the bus.
    Signal(String),
    /// The coolant's, wherever it comes from (see [`quick::coolant_signal`]).
    Coolant,
    /// A fan's or pump's speed: device and channel.
    Fan(String, String),
}

struct Slot {
    info: Info,
    source: Source,
}

/// The readings to log and how to read them, made again every [`REFRESH`] or
/// when the settings change.
#[derive(Default)]
struct Sampler {
    settings: HistorySettings,
    slots: Vec<Slot>,
    /// When the slots were made.
    made: Option<Instant>,
    /// The coolant's signal, as last found.
    coolant: Option<String>,
}

impl Sampler {
    fn refresh(&mut self, state: &AppState, now: Instant) {
        if self.made.is_some_and(|at| now.saturating_duration_since(at) < REFRESH) {
            return;
        }
        let snaps = state.devices.snapshot();
        let names = logged(&self.settings, &snaps);
        let infos = describe(state, &names, &snaps);
        self.slots = names
            .into_iter()
            .zip(infos)
            .map(|(name, info)| Slot {
                source: source_of(&name),
                info,
            })
            .collect();
        self.coolant = quick::coolant_signal(state);
        self.made = Some(now);
    }

    /// The readings' values now: slot and value.
    fn sample(&self, state: &AppState) -> Vec<(usize, f32)> {
        let mut out = Vec::with_capacity(self.slots.len());
        {
            let bus = lock(&state.signals);
            for (i, slot) in self.slots.iter().enumerate() {
                let name = match &slot.source {
                    Source::Signal(n) => Some(n.as_str()),
                    Source::Coolant => self.coolant.as_deref(),
                    Source::Fan(..) => None,
                };
                if let Some(v) = name.and_then(|n| bus.get_fresh(n, FRESH)).filter(|v| v.is_finite()) {
                    out.push((i, v));
                }
            }
        }
        let fans: Vec<(usize, &str, &str)> = self
            .slots
            .iter()
            .enumerate()
            .filter_map(|(i, s)| match &s.source {
                Source::Fan(d, c) => Some((i, d.as_str(), c.as_str())),
                _ => None,
            })
            .collect();
        if !fans.is_empty() {
            let rpms = state.fans.rpms(fans.iter().map(|&(_, d, c)| (d, c)));
            for ((i, _, _), rpm) in fans.iter().zip(rpms) {
                if let Some(r) = rpm {
                    out.push((*i, r as f32));
                }
            }
        }
        out
    }
}

fn source_of(name: &str) -> Source {
    if name == quick::COOLANT {
        return Source::Coolant;
    }
    match name.strip_prefix(FAN).and_then(|rest| rest.rsplit_once('/')) {
        Some((d, c)) => Source::Fan(d.to_string(), c.to_string()),
        None => Source::Signal(name.to_string()),
    }
}

/// The names logged with `settings`: the defaults with every fan and pump that
/// reports its speed, less the excluded ones, then the added ones.
fn logged(settings: &HistorySettings, snaps: &[DeviceSnapshot]) -> Vec<String> {
    let mut names: Vec<String> = DEFAULTS.iter().map(ToString::to_string).collect();
    names.extend(fan_names(snaps));
    if settings.game_frames && candela_osd::SUPPORTED {
        names.push(crate::osd::FPS_SIGNAL.to_string());
    }
    names.retain(|n| !settings.excluded.contains(n));
    for r in &settings.readings {
        if !names.contains(r) {
            names.push(r.clone());
        }
    }
    names.truncate(MAX_READINGS);
    names
}

/// `fan:<device>/<channel>` of every channel that reports its speed.
fn fan_names(snaps: &[DeviceSnapshot]) -> Vec<String> {
    snaps
        .iter()
        .flat_map(|s| {
            s.fan_channels
                .iter()
                .filter(|c| c.has_rpm)
                .map(|c| format!("{FAN}{}/{}", s.info.id, c.id))
        })
        .collect()
}

/// Each reading named and with its unit.
fn describe(state: &AppState, names: &[String], snaps: &[DeviceSnapshot]) -> Vec<Info> {
    let others: Vec<&str> = names.iter().map(String::as_str).filter(|n| !n.starts_with(FAN)).collect();
    let mut described = quick::describe_all(state, &others).into_iter();
    let cfg = lock(&state.config);
    names
        .iter()
        .map(|name| {
            let fan = name.strip_prefix(FAN).and_then(|rest| rest.rsplit_once('/'));
            let (label, unit) = match fan {
                Some((d, c)) => (crate::fans::channel_title(&cfg, snaps, d, c), "RPM".to_string()),
                None => described.next().unwrap_or_default(),
            };
            Info {
                name: name.clone(),
                label,
                unit,
            }
        })
        .collect()
}

/// The opened history: the files, and what waits to be written.
struct Inner {
    store: Store,
    /// Seconds not written yet.
    raw: Block<f32>,
    /// Finished minutes not written yet.
    minutes: Block<Summary>,
    /// The minute being summed up.
    minute: Option<Minute>,
    /// Events not written yet.
    events: Vec<HistoryEvent>,
    /// The last second logged.
    last_t: Option<i64>,
    /// Logging is off in the settings.
    paused: bool,
    /// A write failed: nothing is written before then.
    retry_at: Option<Instant>,
    error: Option<String>,
    rows_written: Instant,
    minutes_written: Instant,
    trimmed: Instant,
}

impl Inner {
    fn new(store: Store) -> Self {
        let now = Instant::now();
        Self {
            store,
            raw: Block::default(),
            minutes: Block::default(),
            minute: None,
            events: Vec::new(),
            last_t: None,
            paused: false,
            retry_at: None,
            error: None,
            rows_written: now,
            minutes_written: now,
            trimmed: now,
        }
    }

    /// Adds a second's values (`t` in seconds since 1970). A second already
    /// logged, or a step back of moments, is skipped; the clock set further
    /// back writes what waits first, so the new times go to new segments (rows
    /// that can't be written then and aren't older than the new time are dropped).
    fn add<'a>(&mut self, t: i64, values: impl Iterator<Item = (&'a Info, f32)> + Clone, mono: Instant) {
        if let Some(last) = self.last_t
            && t <= last
        {
            if last - t < SMALL_STEP_BACK_S {
                return;
            }
            tracing::info!("history: the clock went back {} s", last - t);
            self.write_all(mono, true);
            // What still waits (writing fails just now) and isn't older than the
            // new time is dropped: a block's times only ever rise, and a record
            // can't be made of ones that don't.
            self.raw.keep_before(t);
            self.minutes.keep_before(t.div_euclid(60) * 60);
        }
        self.last_t = Some(t);
        self.raw.push(t, values.clone());
        let minute_t = t.div_euclid(60) * 60;
        if self.minute.as_ref().is_some_and(|m| m.t != minute_t)
            && let Some(m) = self.minute.take()
        {
            m.finish_into(&mut self.minutes);
        }
        let m = self.minute.get_or_insert_with(|| Minute::new(minute_t));
        for (info, v) in values {
            m.add(info, f64::from(v));
        }
    }

    /// Writes what is due: the seconds every minute, the finished minutes every
    /// quarter of an hour; removes old files every 10 minutes.
    fn write_due(&mut self, mono: Instant, settings: &HistorySettings) {
        if self.retry_at.is_some_and(|at| mono < at) {
            self.raw.keep_last(MAX_WAITING_ROWS);
            self.minutes.keep_last(MAX_WAITING_MINUTES);
            let extra = self.events.len().saturating_sub(MAX_WAITING_EVENTS);
            self.events.drain(..extra);
            return;
        }
        // Events go out within a second: there are few, and they matter.
        self.write_events();
        if self.raw.len() >= 60 || mono.saturating_duration_since(self.rows_written) >= WRITE_ROWS {
            self.write_rows(mono);
        }
        if mono.saturating_duration_since(self.minutes_written) >= WRITE_MINUTES {
            self.write_minutes(mono);
        }
        if mono.saturating_duration_since(self.trimmed) >= TRIM_EVERY {
            self.trimmed = mono;
            self.store.trim(now_ms(), settings.keep());
        }
    }

    /// Writes everything that waits; with `finish`, the minute being summed up
    /// too (shutting down, the clock going back, logging turned off).
    fn write_all(&mut self, mono: Instant, finish: bool) {
        if finish && let Some(m) = self.minute.take() {
            m.finish_into(&mut self.minutes);
        }
        if self.retry_at.is_some_and(|at| mono < at) {
            return;
        }
        self.write_events();
        self.write_rows(mono);
        self.write_minutes(mono);
    }

    fn write_events(&mut self) {
        if self.events.is_empty() {
            return;
        }
        let json: Vec<(i64, String)> = self
            .events
            .iter()
            .filter_map(|e| Some((e.t, serde_json::to_string(e).ok()?)))
            .collect();
        match self.store.write_events(&json) {
            Ok(()) => {
                self.events.clear();
                self.wrote();
            }
            Err(e) => self.failed(&e, Instant::now()),
        }
    }

    fn write_rows(&mut self, mono: Instant) {
        self.rows_written = mono;
        if self.raw.is_empty() {
            return;
        }
        match self.store.write_rows(&self.raw) {
            Ok(()) => {
                self.raw = Block::default();
                self.wrote();
            }
            Err(e) => self.failed(&e, mono),
        }
    }

    fn write_minutes(&mut self, mono: Instant) {
        self.minutes_written = mono;
        if self.minutes.is_empty() {
            return;
        }
        match self.store.write_minutes(&self.minutes) {
            Ok(()) => {
                self.minutes = Block::default();
                self.wrote();
            }
            Err(e) => self.failed(&e, mono),
        }
    }

    fn wrote(&mut self) {
        self.retry_at = None;
        if self.error.take().is_some() {
            tracing::info!("history: writing works again");
        }
    }

    fn failed(&mut self, e: &std::io::Error, mono: Instant) {
        let why = match e.kind() {
            std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded => "the disk is full".to_string(),
            _ => e.to_string(),
        };
        let text = format!("logging stopped: {why}; Candela tries again every 10 minutes");
        if self.error.as_deref() != Some(text.as_str()) {
            tracing::warn!("history: {text}");
        }
        self.error = Some(text);
        self.retry_at = Some(mono + RETRY);
        self.store.close();
        self.raw.keep_last(MAX_WAITING_ROWS);
        self.minutes.keep_last(MAX_WAITING_MINUTES);
        let extra = self.events.len().saturating_sub(MAX_WAITING_EVENTS);
        self.events.drain(..extra);
    }

    fn status(&self, enabled: bool, readings: usize) -> Status {
        let oldest = Tier::ALL.iter().filter_map(|t| self.store.tier(*t).first_ms()).min();
        Status {
            logging: enabled && self.error.is_none(),
            readings: if enabled { readings } else { 0 },
            error: self.error.clone(),
            bytes: self.store.bytes(),
            files: self.store.files(),
            oldest_ms: oldest,
        }
    }
}

/// Makes the minutes a stop left unwritten from the seconds after the last minute
/// written, up to `now_s`. Returns how many it made.
fn catch_up(store: &mut Store, now_s: i64) -> usize {
    let after = store
        .tier(Tier::Minutes)
        .last_ms()
        .map_or(i64::MIN, |ms| ms.div_euclid(1000).div_euclid(60) * 60 + 60);
    let Some(first) = store.tier(Tier::Seconds).first_ms() else { return 0 };
    let from = after.max(first.div_euclid(1000));
    if from > now_s {
        return 0;
    }
    let parts = store.parts(Tier::Seconds, from.saturating_mul(1000), now_s.saturating_mul(1000));
    let mut infos: Vec<Info> = Vec::new();
    for c in parts.iter().flat_map(|p| p.columns.iter().flatten()) {
        if !infos.iter().any(|i| i.name == c.name) {
            infos.push(Info {
                name: c.name.clone(),
                label: c.label.clone(),
                unit: c.unit.clone(),
            });
        }
    }
    let mut minutes: Block<Summary> = Block::default();
    let mut current: Option<Minute> = None;
    let mut written = 0;
    for part in &parts {
        read::seconds(
            std::slice::from_ref(part),
            from,
            now_s,
            |c| infos.iter().position(|i| i.name == c.name),
            |t, slot, v| {
                let mt = t.div_euclid(60) * 60;
                if current.as_ref().is_some_and(|m| m.t != mt)
                    && let Some(m) = current.take()
                {
                    m.finish_into(&mut minutes);
                }
                current.get_or_insert_with(|| Minute::new(mt)).add(&infos[slot], v);
            },
        );
        // A segment's minutes at a time: memory stays small.
        if minutes.len() >= 60 {
            if store.write_minutes(&minutes).is_err() {
                return written;
            }
            written += minutes.len();
            minutes = Block::default();
        }
    }
    if let Some(m) = current.take() {
        m.finish_into(&mut minutes);
    }
    if store.write_minutes(&minutes).is_ok() {
        written += minutes.len();
    }
    written
}

#[cfg(test)]
mod tests;
