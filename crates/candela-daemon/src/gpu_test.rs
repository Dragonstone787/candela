//! The GPU stability test, the "GPU stability test" module: runs Candela's own
//! self-checking load on a graphics card in short game-like steps, counts every
//! wrong result, records which clock and voltage the card ran at while it did
//! (the coverage), and, while the module is installed, watches the logs for
//! driver resets in normal use. The work is `candela_gputest`'s; this side starts
//! the worker process, keeps the journal and serves the page
//! (docs/protocols/gpu-stability-testing.md).
//!
//! - **It writes nothing to a card**: no clock, voltage, power limit or fan, no
//!   lock, no driver or watchdog setting, no reset (description 11). It reads the
//!   GPU service's readings and runs its load through Vulkan in a process of its
//!   own (`candela gpu-test-worker`), so a driver reset ends only that process. A
//!   test below proves these files call none of the GPU service's changes.
//! - The module is a tool: nothing runs until the user installs it
//!   ([`enabled`]); removing it stops a running test. The crash watcher (it
//!   only reads the logs) runs while the module is installed, and also while
//!   Candela has tuned values on any card, so stock goes back after a driver
//!   reset whether the module is installed or not ([`crate::gpu::watch`]).
//! - The journal is written before each step, so a crash or a restart leaves the
//!   step that ran open, and the next start counts it as unstable
//!   ([`recover`]). Runs are kept in `<config dir>/gpu-test/runs/<id>.json`,
//!   crash records in `<config dir>/gpu-test/crashes/<id>.json`.
//! - Every route answers this PC only.
//! - `--demo` runs a simulated load (`gpu_test/demo.rs`) through the same
//!   controller, and keeps its runs and crash records in memory.
//!
//! Routes (see "GPU stability test" in docs/develop/api/gpu-stability-test.md):
//! `GET /api/gpu-test`, `POST /api/gpu-test/start|stop`, `GET /api/gpu-test/live`,
//! `GET /api/gpu-test/samples`,
//! `GET /api/gpu-test/runs`, `GET|DELETE /api/gpu-test/runs/{id}`,
//! `GET /api/gpu-test/crashes`, `DELETE /api/gpu-test/crashes/{id}`.

pub(crate) mod cards;
pub(crate) mod control;
pub(crate) mod crashes;
pub(crate) mod demo;
pub(crate) mod pins;
pub(crate) mod samples;

use crate::config::Config;
use crate::state::{AppState, lock};
use crate::web::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc};
use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use candela_gputest::journal::{self, CrashRecord, RunRecord, State as Verdict};
use candela_gputest::logs::LogEvent;
use candela_gputest::matching::VkDevice;
use candela_gputest::pattern::{MAX_STEP_SECONDS, Preset, StepKind};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path as FsPath, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The module's id on the Modules page: the whole of GPU stability, as a later
/// stage adds automatic tuning to the same module.
pub const MODULE_ID: &str = "gpu_stability";
/// The page's promise, in the API so the page and the docs say the same.
pub const WRITES_NOTHING: &str = "The test runs its own work on the card and reads the card's sensors. It changes nothing on the card: no clock, voltage, power limit or fan, and no driver setting.";
/// The Vulkan devices are listed again after this long.
const VULKAN_FOR: Duration = Duration::from_secs(60);
/// Most runs listed.
const MAX_RUNS: usize = 200;
/// The demo's card (`candela_gpu::fake`'s).
const DEMO_CARD: (&str, &str) = ("demo:gpu0", "Demo NVIDIA GPU");

/// Whether the module is installed: the one switch for everything here.
pub fn enabled(cfg: &Config) -> bool {
    crate::modules::installed(cfg, MODULE_ID)
}

fn is_demo(s: &AppState) -> bool {
    s.overrides.demo(&lock(&s.config))
}

/// The folder runs and crash records are kept in.
pub fn dir(s: &AppState) -> PathBuf {
    s.config_path.parent().unwrap_or(FsPath::new(".")).join("gpu-test")
}

/// This boot, as the journal keeps it (Linux boot id, else when the PC started).
pub fn boot_text() -> String {
    serde_json::to_string(&crate::gpu::marker::Boot::current()).unwrap_or_default()
}

/// The Vulkan devices as last listed, and when.
type VulkanList = Option<(Instant, Result<Vec<VkDevice>, String>)>;

/// The service's part in the shared state.
#[derive(Default)]
pub struct GpuTestService {
    /// The running test, or the last one (until the next starts).
    pub run: Mutex<Option<control::Handle>>,
    /// Worker processes: pid and, once ended by Candela, when (ms since 1970).
    pub workers: Mutex<Vec<(u32, Option<i64>)>>,
    /// Events the crash watcher saw while a test ran, for its step.
    pub step_events: Mutex<Vec<LogEvent>>,
    watching: Mutex<Option<crashes::Watching>>,
    vulkan: Mutex<VulkanList>,
    demo_runs: Mutex<Option<Vec<RunRecord>>>,
    demo_crashes: Mutex<Option<Vec<CrashRecord>>>,
    /// The corrected hardware errors counted, and when they were last written (ms).
    corrected: Mutex<Option<(Corrected, i64)>>,
    recovered: AtomicBool,
}

/// Hardware errors the PC corrected itself: only counted, never a crash record.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Corrected {
    pub count: u64,
    /// When the last one came, ms since 1970.
    pub last_ms: i64,
}

/// The count of corrected hardware errors is written at most this often, ms.
const CORRECTED_WRITE_MS: i64 = 60_000;

impl GpuTestService {
    pub fn new() -> Self {
        Self::default()
    }

    /// A test runs now, or a tuning (it is made of tests).
    pub(crate) fn running(&self) -> bool {
        lock(&self.run).as_ref().is_some_and(|h| !h.done())
    }
}

/// Where runs and crash records go: files, or the demo's memory.
pub enum Store {
    Disk(PathBuf),
    Demo,
}

/// Makes `rec`'s id unique among `all`, with `-2`, `-3`… after it.
fn unique_id(rec: &mut CrashRecord, all: &[CrashRecord]) {
    let base = rec.id.clone();
    let mut n = 2;
    while all.iter().any(|c| c.id == rec.id) {
        rec.id = format!("{base}-{n}");
        n += 1;
    }
}

/// Ids are times (`20261217-101112-123`, with `-2` when two collide): digits and
/// dashes only, so an id is never a path.
fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.chars().all(|c| c.is_ascii_digit() || c == '-')
}

/// Writes `value` to `path` so that a crash or a power cut right after leaves
/// either the file as it was or the new one, never an empty or half one: a
/// temporary file, flushed to the disk, then moved in (`candela_games::files`), and
/// the folder flushed. The journal is written before each step for exactly that moment.
pub(crate) fn write_json(path: &FsPath, value: &impl serde::Serialize) -> Result<(), String> {
    let dir = path.parent().ok_or("no folder")?;
    let text = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    candela_games::files::write(path, &text).map_err(|e| format!("{}: {e}", path.display()))?;
    crate::update::durable::sync_moved_in(dir, path.file_name().and_then(|n| n.to_str()));
    Ok(())
}

fn read_all<T: serde::de::DeserializeOwned>(dir: &FsPath) -> Vec<T> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    rd.flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| std::fs::read(e.path()).ok())
        .filter_map(|b| serde_json::from_slice(&b).ok())
        .collect()
}

/// Every run kept in `dir` ([`read_run`]).
fn read_runs(dir: &FsPath) -> Vec<RunRecord> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    rd.flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| read_run(&e.path()))
        .collect()
}

/// The run in file `path`. A file that is there but can't be read as a run
/// (empty or cut off: the PC went down while it was written) is a run that
/// was interrupted, and counts as unstable; it is never left out. The file
/// itself stays as it is.
fn read_run(path: &FsPath) -> Option<RunRecord> {
    let bytes = std::fs::read(path).ok()?;
    if let Ok(run) = serde_json::from_slice(&bytes) {
        return Some(run);
    }
    let id = path.file_stem()?.to_str().filter(|id| valid_id(id))?;
    // The id is the run's start (`20261217-101112-123`); else the file's time.
    let d = id.as_bytes();
    let from_id = (d.len() >= 19).then(|| {
        let p = |a: usize, b: usize| &id[a..b];
        format!("{}-{}-{}T{}:{}:{}.{}Z", p(0, 4), p(4, 6), p(6, 8), p(9, 11), p(11, 13), p(13, 15), p(16, 19))
    });
    let started = from_id
        .and_then(|t| candela_gputest::watch::parse_utc(&t))
        .or_else(|| {
            let at = std::fs::metadata(path).ok()?.modified().ok()?;
            Some(at.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as u64)
        })
        .unwrap_or(0) as i64;
    let mut run = RunRecord::new(id.to_string(), String::new(), "Unknown card".into(), None, Vec::new(), 0, started);
    run.ended_ms = Some(started);
    run.state = Verdict::Fail;
    run.reason = Some("unstable: this run's record is cut off, so the PC went down while the run was on (it crashed, froze or lost power)".into());
    run.notes.push(format!("The record in {} couldn't be read; what the run had done until then is lost.", path.display()));
    Some(run)
}

impl Store {
    pub fn of(s: &AppState) -> Store {
        if is_demo(s) { Store::Demo } else { Store::Disk(dir(s)) }
    }

    fn seed(svc: &GpuTestService) {
        let mut runs = lock(&svc.demo_runs);
        if runs.is_none() {
            *runs = Some(vec![demo::finished_run(DEMO_CARD.0, DEMO_CARD.1)]);
            *lock(&svc.demo_crashes) = Some(vec![demo::crash(DEMO_CARD.0, DEMO_CARD.1)]);
        }
    }

    pub fn save_run(&self, svc: &GpuTestService, run: &RunRecord) -> Result<(), String> {
        match self {
            Store::Disk(d) => write_json(&d.join("runs").join(format!("{}.json", run.id)), run),
            Store::Demo => {
                Self::seed(svc);
                let mut g = lock(&svc.demo_runs);
                let list = g.get_or_insert_with(Vec::new);
                match list.iter_mut().find(|r| r.id == run.id) {
                    Some(r) => *r = run.clone(),
                    None => list.push(run.clone()),
                }
                Ok(())
            }
        }
    }

    /// Every run, newest first.
    pub fn runs(&self, svc: &GpuTestService) -> Vec<RunRecord> {
        let mut all: Vec<RunRecord> = match self {
            Store::Disk(d) => read_runs(&d.join("runs")),
            Store::Demo => {
                Self::seed(svc);
                lock(&svc.demo_runs).clone().unwrap_or_default()
            }
        };
        all.sort_by_key(|r| std::cmp::Reverse(r.started_ms));
        all
    }

    pub fn run(&self, svc: &GpuTestService, id: &str) -> Option<RunRecord> {
        if !valid_id(id) {
            return None;
        }
        match self {
            Store::Disk(d) => read_run(&d.join("runs").join(format!("{id}.json"))),
            Store::Demo => self.runs(svc).into_iter().find(|r| r.id == id),
        }
    }

    pub fn delete_run(&self, svc: &GpuTestService, id: &str) -> bool {
        if !valid_id(id) {
            return false;
        }
        match self {
            Store::Disk(d) => candela_games::files::remove(&d.join("runs").join(format!("{id}.json"))).is_ok(),
            Store::Demo => {
                Self::seed(svc);
                let mut g = lock(&svc.demo_runs);
                let list = g.get_or_insert_with(Vec::new);
                let n = list.len();
                list.retain(|r| r.id != id);
                list.len() != n
            }
        }
    }

    /// Keeps a crash record (its id made unique), the oldest let go past
    /// [`crashes::MAX_CRASHES`]. The same event on the same card within a minute
    /// of the last is joined to that record ([`CrashRecord::join`]).
    pub fn save_crash(&self, svc: &GpuTestService, rec: &CrashRecord) -> Result<(), String> {
        let mut rec = rec.clone();
        match self {
            Store::Disk(d) => {
                let folder = d.join("crashes");
                let mut all: Vec<CrashRecord> = read_all(&folder);
                all.sort_by_key(|c| c.at_ms);
                if let Some(same) = all.iter_mut().rev().find(|c| c.event == rec.event && c.card_id == rec.card_id)
                    && same.join(&rec)
                {
                    return write_json(&folder.join(format!("{}.json", same.id)), same);
                }
                unique_id(&mut rec, &all);
                write_json(&folder.join(format!("{}.json", rec.id)), &rec)?;
                all.push(rec);
                if all.len() > crashes::MAX_CRASHES {
                    all.sort_by_key(|c| c.at_ms);
                    for old in &all[..all.len() - crashes::MAX_CRASHES] {
                        let _ = candela_games::files::remove(&folder.join(format!("{}.json", old.id)));
                    }
                }
                Ok(())
            }
            Store::Demo => {
                Self::seed(svc);
                let mut g = lock(&svc.demo_crashes);
                let list = g.get_or_insert_with(Vec::new);
                list.sort_by_key(|c| c.at_ms);
                if let Some(same) = list.iter_mut().rev().find(|c| c.event == rec.event && c.card_id == rec.card_id)
                    && same.join(&rec)
                {
                    return Ok(());
                }
                unique_id(&mut rec, list);
                list.push(rec);
                Ok(())
            }
        }
    }

    /// Counts a hardware error the PC corrected, at `at_ms`. Written to the disk at
    /// most once a minute, as some PCs log thousands.
    pub fn count_corrected(&self, svc: &GpuTestService, at_ms: i64, now_ms: i64) {
        let mut g = lock(&svc.corrected);
        let (c, written) = g.get_or_insert_with(|| (self.read_corrected(), 0));
        c.count += 1;
        c.last_ms = c.last_ms.max(at_ms);
        if let Store::Disk(d) = self
            && now_ms - *written >= CORRECTED_WRITE_MS
        {
            *written = now_ms;
            if let Err(e) = write_json(&d.join("corrected.json"), c) {
                tracing::warn!("GPU test: the count of corrected hardware errors couldn't be written: {e}");
            }
        }
    }

    /// The corrected hardware errors counted, none when there were none.
    pub fn corrected(&self, svc: &GpuTestService) -> Option<Corrected> {
        let c = match lock(&svc.corrected).as_ref() {
            Some((c, _)) => *c,
            None => self.read_corrected(),
        };
        (c.count > 0).then_some(c)
    }

    fn read_corrected(&self) -> Corrected {
        match self {
            Store::Disk(d) => std::fs::read(d.join("corrected.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default(),
            Store::Demo => Corrected::default(),
        }
    }

    /// Every crash record, newest first.
    pub fn crashes(&self, svc: &GpuTestService) -> Vec<CrashRecord> {
        let mut all: Vec<CrashRecord> = match self {
            Store::Disk(d) => read_all(&d.join("crashes")),
            Store::Demo => {
                Self::seed(svc);
                lock(&svc.demo_crashes).clone().unwrap_or_default()
            }
        };
        all.sort_by_key(|c| std::cmp::Reverse(c.at_ms));
        all
    }

    pub fn delete_crash(&self, svc: &GpuTestService, id: &str) -> bool {
        if !valid_id(id) {
            return false;
        }
        match self {
            Store::Disk(d) => candela_games::files::remove(&d.join("crashes").join(format!("{id}.json"))).is_ok(),
            Store::Demo => {
                Self::seed(svc);
                let mut g = lock(&svc.demo_crashes);
                let list = g.get_or_insert_with(Vec::new);
                let n = list.len();
                list.retain(|r| r.id != id);
                list.len() != n
            }
        }
    }
}

/// "GPU test (Quick): Game at 60 fps" while a test runs on the card (or any card
/// when the card isn't known), or what a benchmark is called.
pub fn test_label(s: &AppState, card: Option<&str>) -> Option<String> {
    if let Some(bench) = crate::gpu_bench::label(s, card) {
        return Some(bench);
    }
    let g = lock(&s.gpu_test.run);
    let h = g.as_ref().filter(|h| !h.done())?;
    if card.is_some_and(|c| c != h.card_id) {
        return None;
    }
    let l = lock(&h.live);
    let what = l.preset.as_deref().and_then(Preset::parse).map(|p| format!(" ({})", p.name())).unwrap_or_default();
    let step = l.step.and_then(|i| l.steps.get(i)).map(|s| format!(": {}", s.name)).unwrap_or_default();
    Some(format!("GPU test {}{what}{step}", h.run_id))
}

/// After a start: runs left open are over, the step that ran counted unstable
/// (description 7.3); after a restart, the GPU events the logs kept from then
/// become crash records.
pub fn recover(s: &AppState) {
    let store = Store::of(s);
    let now = cards::now_ms();
    let boot_now = crate::gpu::marker::Boot::current();
    for mut run in store.runs(&s.gpu_test) {
        if run.state != Verdict::Running {
            continue;
        }
        let stored: Option<crate::gpu::marker::Boot> = run.boot.as_deref().and_then(|b| serde_json::from_str(b).ok());
        let same = stored.as_ref().and_then(|b| b.same(&boot_now));
        let compare = match same {
            Some(true) => run.boot.clone(),
            Some(false) => Some(boot_text()),
            None => None,
        };
        let step = run.running_step();
        let since = step.and_then(|i| run.steps[i].started_ms).unwrap_or(run.started_ms);
        let mut found = Vec::new();
        if same == Some(false) {
            match crashes::after_restart(since) {
                // An error the hardware corrected is no crash (and isn't counted twice).
                Ok(f) => found = f.into_iter().filter(|f| !matches!(f.event, LogEvent::CorrectedHardwareError { .. })).collect(),
                Err(e) => run.notes.push(format!("The logs from before the restart couldn't be read: {e}")),
            }
        }
        if let Some(i) = step {
            run.steps[i].events.extend(found.iter().map(|f| f.event.clone()));
        }
        run.recover(now, compare.as_deref());
        tracing::warn!("GPU test {}: {}", run.id, run.reason.as_deref().unwrap_or("ended unfinished"));
        if let Err(e) = store.save_run(&s.gpu_test, &run) {
            tracing::warn!("GPU test {}: {e}", run.id);
        }
        let label = step.map(|i| format!("GPU test {}: {}", run.id, run.steps[i].kind.name()));
        for f in found {
            let rec = CrashRecord {
                id: control::run_id(f.at_ms as i64),
                at_ms: f.at_ms as i64,
                source: crashes::source_words(f.source).into(),
                summary: journal::crash_summary(&f.event, None, None),
                event: f.event,
                card_id: Some(run.card_id.clone()),
                card_name: Some(run.card_name.clone()),
                readings: Vec::new(),
                last: None,
                game: None,
                test: label.clone(),
                text: f.raw,
                repeats: 0,
                last_ms: None,
            };
            let _ = store.save_crash(&s.gpu_test, &rec);
        }
    }
}

/// Follows the module and the tuned values: installed, runs left open are
/// recovered once; removed, a running test stops. The watcher runs (not in
/// the demo) while the module is installed or Candela has tuned values on a
/// card ([`crate::gpu::watch::tuned_anywhere`]), and ends otherwise. Called at
/// the start, by the Modules page, by the routes, and while values are tuned
/// ([`crate::gpu::watch`]).
pub fn sync(s: &Arc<AppState>) {
    crate::gpu::watch::know(s);
    let installed = enabled(&lock(&s.config));
    let tuned = crate::gpu::watch::tuned_anywhere(s);
    if !installed {
        control::stop(&s.gpu_test);
    } else if !s.gpu_test.recovered.swap(true, Ordering::SeqCst) {
        recover(s);
        crate::gpu_bench::recover(s);
    }
    let want = (installed || tuned) && !is_demo(s);
    if want {
        let mut w = lock(&s.gpu_test.watching);
        if w.is_none() {
            if !installed {
                tracing::info!("GPU: tuned values are on a card: watching the logs for driver resets");
            }
            *w = Some(crashes::start(s));
        }
    } else {
        // Taken out first: its threads end while nothing else waits for the lock.
        let w = lock(&s.gpu_test.watching).take();
        if w.is_some() {
            tracing::info!("GPU: no tuned values on any card and the stability module is off: the crash watcher stops");
        }
        drop(w);
    }
    if tuned {
        crate::gpu::watch::follow(s);
    }
}

/// Whether the crash watcher runs now.
pub fn watching(s: &AppState) -> bool {
    lock(&s.gpu_test.watching).is_some()
}

/// On shutdown: a running test stops (its step without a verdict) and the
/// watcher ends.
pub fn shutdown(s: &AppState) {
    control::stop(&s.gpu_test);
    let handle = lock(&s.gpu_test.run).as_mut().and_then(|h| h.thread.take());
    if let Some(t) = handle {
        let _ = t.join();
    }
    drop(lock(&s.gpu_test.watching).take());
}

/// The Vulkan devices are listed again at the next ask.
pub(crate) fn forget_vulkan(s: &AppState) {
    lock(&s.gpu_test.vulkan).take();
}

/// The Vulkan devices, from the worker (`list`), kept for a minute.
pub(crate) fn vulkan_devices(s: &Arc<AppState>) -> Result<Vec<VkDevice>, String> {
    if let Some((at, v)) = lock(&s.gpu_test.vulkan).as_ref()
        && (at.elapsed() < VULKAN_FOR || s.gpu_test.running())
    {
        return v.clone();
    }
    let v = list_vulkan(s);
    *lock(&s.gpu_test.vulkan) = Some((Instant::now(), v.clone()));
    v
}

#[cfg(test)]
fn list_vulkan(_s: &Arc<AppState>) -> Result<Vec<VkDevice>, String> {
    // Tests never start a worker (it would be the test program).
    Err("not in tests".into())
}

#[cfg(not(test))]
fn list_vulkan(s: &Arc<AppState>) -> Result<Vec<VkDevice>, String> {
    use candela_gputest::protocol::{Command, Event};
    use control::{Load, Next};
    let mut w = control::Worker::spawn(s)?;
    w.send(&Command::List)?;
    let until = Instant::now() + Duration::from_secs(20);
    let out = loop {
        match w.next(Duration::from_millis(200)) {
            Next::Event(Event::Devices { devices }) => break Ok(devices),
            Next::Event(Event::Failed { message, .. }) => break Err(message),
            Next::Gone(why) => break Err(why),
            _ if Instant::now() > until => break Err("listing the Vulkan devices took too long".into()),
            _ => {}
        }
    };
    w.end("listed");
    out
}

fn vendor_word(v: Option<candela_gputest::logs::Vendor>) -> Option<&'static str> {
    v.map(|v| match v {
        candela_gputest::logs::Vendor::Nvidia => "nvidia",
        candela_gputest::logs::Vendor::Amd => "amd",
        candela_gputest::logs::Vendor::Intel => "intel",
    })
}

/// The cards and whether each can be tested.
fn cards_view(s: &Arc<AppState>) -> (Vec<Value>, Value) {
    let demo = is_demo(s);
    let list = cards::list(s);
    let devices = if demo || list.is_empty() { Ok(Vec::new()) } else { vulkan_devices(s) };
    let running = lock(&s.gpu_test.run).as_ref().filter(|h| !h.done()).map(|h| h.card_id.clone());
    let views = list
        .iter()
        .map(|(card, reading)| {
            let t = if demo { demo::device(card) } else { cards::testable(card, &devices) };
            json!({
                "id": card.id,
                "name": card.name,
                "vendor": vendor_word(card.vendor),
                "testable": t.is_ok(),
                "why_not": t.as_ref().err(),
                "device": t.as_ref().ok().map(|d| d.0.name.clone()),
                "matched": t.as_ref().ok().map(|d| d.1.words()),
                "voltage": cards::voltage_readable(card, reading.as_ref()),
                "reading": reading,
                "limits": cards::limits_of(card),
                "running": running.as_deref() == Some(card.id.as_str()),
            })
        })
        .collect();
    let vulkan = match &devices {
        Ok(_) => json!({ "available": true, "problem": null }),
        Err(e) => json!({ "available": false, "problem": e }),
    };
    (views, vulkan)
}

pub(crate) fn presets_view() -> Value {
    Preset::ALL
        .iter()
        .map(|p| {
            json!({
                "id": p.id(),
                "name": p.name(),
                "seconds": p.seconds(),
                "steps": p.steps().iter().map(|(k, s)| json!({ "kind": k.id(), "name": k.name(), "seconds": s, "work": k.work() })).collect::<Vec<_>>(),
            })
        })
        .collect()
}

fn steps_view() -> Value {
    StepKind::ALL
        .iter()
        .map(|k| {
            json!({
                "kind": k.id(),
                "name": k.name(),
                "about": k.about(),
                "seconds": k.default_seconds(),
                "min_seconds": k.min_seconds(),
                "max_seconds": MAX_STEP_SECONDS,
                "work": k.work(),
                "work_name": k.work().name(),
            })
        })
        .collect()
}

fn watcher_view(s: &AppState) -> Value {
    let installed = enabled(&lock(&s.config)) || watching(s);

    let sources = if is_demo(s) {
        demo::sources()
    } else {
        lock(&s.gpu_test.watching).as_ref().map(crashes::Watching::states).unwrap_or_default()
    };
    json!({
        "on": installed,
        "reading": sources.iter().any(|x| x.reading),
        "sources": sources,
    })
}

fn live_view(s: &AppState) -> Value {
    lock(&s.gpu_test.run)
        .as_ref()
        // A benchmark in the slot has a view of its own.
        .filter(|h| !lock(&h.live).bench)
        .map(|h| serde_json::to_value(&*lock(&h.live)).unwrap_or(Value::Null))
        .unwrap_or(Value::Null)
}

/// A run as the history lists it.
fn summary(r: &RunRecord) -> Value {
    let c = r.coverage();
    let errors = r.errors();
    json!({
        "id": r.id,
        "card_id": r.card_id,
        "card_name": r.card_name,
        "preset": r.preset,
        "started_ms": r.started_ms,
        "ended_ms": r.ended_ms,
        "state": r.state,
        "reason": r.reason,
        "why": r.why,
        "steps": r.steps.len(),
        "passed": r.steps.iter().filter(|s| s.state == Verdict::Pass).count(),
        "step": (r.preset.is_none()).then(|| r.steps.first().map(|s| s.kind.name())).flatten(),
        "errors": errors.count(),
        "covered_s": (c.seconds() * 10.0).round() / 10.0,
        "clock_span": c.clock_span(),
        "voltage": c.has_voltage(),
        "loads": r.loads(),
    })
}

/// Refuses other computers, and everything while the module isn't installed.
fn gate(s: &Arc<AppState>, peer: Option<Peer>) -> Result<(), ApiError> {
    from_this_pc(peer)?;
    if !enabled(&lock(&s.config)) {
        sync(s);
        return Err(ApiError::not_found("the GPU stability test module is off (Modules page)"));
    }
    Ok(())
}

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/gpu-test", get(status))
        .route("/api/gpu-test/start", post(start))
        .route("/api/gpu-test/stop", post(stop))
        .route("/api/gpu-test/live", get(live))
        .route("/api/gpu-test/samples", get(run_samples))
        .route("/api/gpu-test/runs", get(runs))
        .route("/api/gpu-test/runs/{id}", get(run).delete(delete_run))
        .route("/api/gpu-test/crashes", get(crash_list))
        .route("/api/gpu-test/crashes/{id}", axum::routing::delete(delete_crash))
}

/// `GET /api/gpu-test`: whether the module is installed, the cards and whether
/// each can be tested (and why not), the presets and steps, the running test and
/// the crash watcher's sources.
async fn status(State(s): St, peer: Option<Peer>) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    let view = blocking(move || {
        let installed = enabled(&lock(&st.config));
        if installed {
            sync(&st);
        }
        let (cards, vulkan) = if installed { cards_view(&st) } else { (Vec::new(), Value::Null) };
        json!({
            "installed": installed,
            "demo": is_demo(&st),
            "writes_nothing": WRITES_NOTHING,
            "cards": cards,
            "vulkan": vulkan,
            "presets": presets_view(),
            "steps": steps_view(),
            "live": if installed { live_view(&st) } else { Value::Null },
            "watcher": watcher_view(&st),
            "folder": dir(&st).display().to_string(),
        })
    })
    .await?;
    Ok(Json(view))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StartBody {
    pub card: String,
    #[serde(default)]
    pub preset: Option<String>,
    #[serde(default)]
    pub step: Option<String>,
    #[serde(default)]
    pub seconds: Option<u32>,
}

/// `POST /api/gpu-test/start` with `{"card": id, "preset": "quick"}` or
/// `{"card": id, "step": "frames_144", "seconds": 60}`.
async fn start(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<StartBody>) -> ApiResult {
    gate(&s, peer)?;
    let steps: Vec<(StepKind, u32)> = match (&body.preset, &body.step) {
        (Some(p), None) => Preset::parse(p).ok_or_else(|| ApiError::bad(format!("no preset {p}")))?.steps(),
        (None, Some(k)) => {
            let kind = StepKind::parse(k).ok_or_else(|| ApiError::bad(format!("no step {k}")))?;
            let sec = body.seconds.unwrap_or(kind.default_seconds());
            if sec < kind.min_seconds() || sec > MAX_STEP_SECONDS {
                return Err(ApiError::bad(format!(
                    "{} runs {} to {} seconds",
                    kind.name(),
                    kind.min_seconds(),
                    MAX_STEP_SECONDS
                )));
            }
            vec![(kind, sec)]
        }
        _ => return Err(ApiError::bad("give a preset or a step")),
    };
    let st = Arc::clone(&s);
    let live = blocking(move || -> Result<Value, ApiError> {
        if st.gpu_test.running() {
            return Err(ApiError::busy("a test is running"));
        }
        let demo = is_demo(&st);
        let list = cards::list(&st);
        let (card, reading) = list
            .into_iter()
            .find(|(c, _)| c.id == body.card)
            .ok_or_else(|| ApiError::not_found(format!("no card {}", body.card)))?;
        let t = if demo {
            demo::device(&card)
        } else {
            // Listed again: the card must match a Vulkan device now.
            lock(&st.gpu_test.vulkan).take();
            cards::testable(&card, &vulkan_devices(&st))
        };
        let (device, matched) = t.map_err(ApiError::bad)?;
        if let Some(why) = reading.as_ref().and_then(|r| cards::too_hot(r, &cards::limits_of(&card))) {
            return Err(ApiError::busy(format!("too hot to start: {why}")));
        }
        if let Some(why) = pins_refuse(&st, &card) {
            return Err(ApiError::busy(why));
        }
        let load: Box<dyn control::Load> = if demo {
            Box::new(demo::DemoLoad::new(cards::now_ms() as u64).for_card(&card.id))
        } else {
            Box::new(control::Worker::spawn(&st).map_err(ApiError::internal)?)
        };
        // Values the automatic tuning found on the card: every reading held
        // against what the card used at stock.
        let watch = crate::gpu::volt_watch::for_test(&st, &card.id);
        let plan = control::Plan {
            voltage: cards::voltage_readable(&card, reading.as_ref()) || demo,
            card,
            preset: body.preset.clone(),
            steps,
            device: Some(device),
            matched: Some(matched),
            tuning: None,
            heat: None,
        };
        take_run(&st, "a test is running", || {
            control::start_with(&st, plan, load, Store::of(&st), move |r| {
                r.set_watch(watch);
                r.go();
            })
        })
    })
    .await??;
    Ok(Json(json!({ "live": live })))
}

/// Starts a run with `start` in the one place for a test, a search or a benchmark,
/// unless another one took it since the first look (listing the Vulkan devices
/// takes seconds, and the lock isn't held meanwhile): its view, or `busy`. What a
/// refused start was given (its load, its hold on the card) goes with `start`.
pub(crate) fn take_run(s: &AppState, busy: &str, start: impl FnOnce() -> control::Handle) -> Result<Value, ApiError> {
    let mut slot = lock(&s.gpu_test.run);
    if slot.as_ref().is_some_and(|h| !h.done()) {
        return Err(ApiError::busy(busy));
    }
    let handle = start();
    let view = serde_json::to_value(&*lock(&handle.live)).unwrap_or(Value::Null);
    *slot = Some(handle);
    Ok(view)
}

/// `POST /api/gpu-test/stop`: stops the running test (its step gets no verdict).
async fn stop(State(s): St, peer: Option<Peer>) -> ApiResult {
    gate(&s, peer)?;
    let stopping = s.gpu_test.running() && control::stop(&s.gpu_test);
    Ok(Json(json!({ "stopping": stopping })))
}

/// `GET /api/gpu-test/live`: the running (or last) test as it goes.
async fn live(State(s): St, peer: Option<Peer>) -> ApiResult {
    gate(&s, peer)?;
    Ok(Json(json!({ "live": live_view(&s) })))
}

#[derive(Debug, Deserialize)]
struct Since {
    #[serde(default)]
    since: i64,
}

/// `GET /api/gpu-test/samples?since=<ms>`: the readings of the running (or
/// last) test, search or benchmark after `since`, one a second at most, and the
/// values that were on the card ([`samples`]).
async fn run_samples(State(s): St, peer: Option<Peer>, axum::extract::Query(q): axum::extract::Query<Since>) -> ApiResult {
    gate(&s, peer)?;
    let g = lock(&s.gpu_test.run);
    let v = match g.as_ref() {
        Some(h) => serde_json::to_value(lock(&h.log).view(&h.run_id, &h.card_id, q.since)),
        None => serde_json::to_value(samples::nothing(q.since)),
    };
    Ok(Json(v.map_err(ApiError::internal)?))
}

/// Why no load may start on `card` now: a pin of its power plug carries too
/// much already, or nothing while the others do ([`pins`]). The demo's plug is
/// made up.
pub(crate) fn pins_refuse(s: &AppState, card: &cards::Card) -> Option<String> {
    if is_demo(s) {
        return None;
    }
    let pci = card.identity.pci.map(|p| (p.bus, p.device, p.function.unwrap_or(0)));
    let plugs = crate::gpu_sensors::plugs(s, pci);
    plugs.iter().filter_map(|p| crate::gpu_sensors::pin_amps(s, p)).find_map(|a| pins::refusal(&a))
}

/// `GET /api/gpu-test/runs`: every run, newest first.
async fn runs(State(s): St, peer: Option<Peer>) -> ApiResult {
    gate(&s, peer)?;
    let st = Arc::clone(&s);
    let list = blocking(move || {
        Store::of(&st)
            .runs(&st.gpu_test)
            .iter()
            .take(MAX_RUNS)
            .map(summary)
            .collect::<Vec<_>>()
    })
    .await?;
    Ok(Json(json!({ "runs": list })))
}

/// `GET /api/gpu-test/runs/{id}`: a run with its steps and its coverage.
async fn run(State(s): St, peer: Option<Peer>, Path(id): Path<String>) -> ApiResult {
    gate(&s, peer)?;
    let st = Arc::clone(&s);
    let r = blocking(move || Store::of(&st).run(&st.gpu_test, &id))
        .await?
        .ok_or_else(|| ApiError::not_found("no such run"))?;
    let c = r.coverage();
    let mut v = serde_json::to_value(&r).map_err(ApiError::internal)?;
    // Each step's power, its limit and whether the card ran at it, where the
    // page looks for them (`GET /api/gpu-test`'s `live` has them there too).
    for (o, st) in v["steps"].as_array_mut().into_iter().flatten().filter_map(Value::as_object_mut).zip(&r.steps) {
        let Some(m) = &st.measured else { continue };
        o.insert("power_w".into(), json!(m.power_w.map(f64::round)));
        o.insert("power_limit_w".into(), json!(m.power_limit_w));
        o.insert("limited".into(), json!(m.limited));
    }
    if let Some(o) = v.as_object_mut() {
        o.insert("summary".into(), summary(&r));
        o.insert("coverage".into(), serde_json::to_value(c.to_list()).unwrap_or_default());
        o.insert("voltage".into(), json!(c.has_voltage()));
        o.insert("errors_text".into(), json!(journal::errors_text(&r.errors())));
    }
    Ok(Json(v))
}

/// `DELETE /api/gpu-test/runs/{id}`; not the running one.
async fn delete_run(State(s): St, peer: Option<Peer>, Path(id): Path<String>) -> ApiResult {
    gate(&s, peer)?;
    if lock(&s.gpu_test.run).as_ref().is_some_and(|h| !h.done() && h.run_id == id) {
        return Err(ApiError::busy("the test is running"));
    }
    let st = Arc::clone(&s);
    let gone = blocking(move || Store::of(&st).delete_run(&st.gpu_test, &id)).await?;
    if !gone {
        return Err(ApiError::not_found("no such run"));
    }
    Ok(Json(json!({ "deleted": true })))
}

/// `GET /api/gpu-test/crashes`: the crash records, newest first, and what the
/// watcher reads.
async fn crash_list(State(s): St, peer: Option<Peer>) -> ApiResult {
    gate(&s, peer)?;
    let st = Arc::clone(&s);
    let v = blocking(move || {
        let store = Store::of(&st);
        let list = store.crashes(&st.gpu_test);
        json!({ "crashes": list, "corrected": store.corrected(&st.gpu_test), "watcher": watcher_view(&st) })
    })
    .await?;
    Ok(Json(v))
}

/// `DELETE /api/gpu-test/crashes/{id}`.
async fn delete_crash(State(s): St, peer: Option<Peer>, Path(id): Path<String>) -> ApiResult {
    gate(&s, peer)?;
    let st = Arc::clone(&s);
    let gone = blocking(move || Store::of(&st).delete_crash(&st.gpu_test, &id)).await?;
    if !gone {
        return Err(ApiError::not_found("no such crash record"));
    }
    Ok(Json(json!({ "deleted": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Stage 1 writes nothing to a card (description 11): these files call none
    /// of the GPU service's changes, no fan control, no driver tool, and no
    /// vendor library of their own (`candela_gputest` checks its own files).
    #[test]
    fn nothing_here_changes_a_card() {
        let files = [
            include_str!("gpu_test.rs"),
            include_str!("gpu_test/cards.rs"),
            include_str!("gpu_test/control.rs"),
            include_str!("gpu_test/crashes.rs"),
            include_str!("gpu_test/demo.rs"),
            include_str!("gpu_test/pins.rs"),
            include_str!("gpu_test/samples.rs"),
        ];
        let forbidden = [
            ".change(",
            ".reset(",
            "apply_saved",
            "crate::fans",
            "fans::",
            "nvidia-smi",
            "nvml_wrapper",
            "candela_smbus",
            "set_installed",
            "gpu::record",
            "undo_trials",
        ];
        for text in files {
            let code: String = text
                .split("#[cfg(test)]\nmod tests")
                .next()
                .unwrap()
                .lines()
                .filter(|l| !l.trim_start().starts_with("//"))
                .collect::<Vec<_>>()
                .join("\n");
            for f in forbidden {
                assert!(!code.contains(f), "{f} in the GPU test's code");
            }
        }
    }

    /// Two starts at once (two windows): the later one finds the place taken
    /// under the lock and starts nothing; the first is still the one held.
    #[test]
    fn a_second_start_finds_the_place_taken() {
        let (s, dir) = app("taken", true);
        let card = cards::Card { id: "demo:gpu0".into(), name: "Demo".into(), vendor: None, identity: Default::default(), from: cards::From::Service };
        let handle = |id: &str| control::Handle {
            run_id: id.into(),
            card_id: card.id.clone(),
            stop: Arc::default(),
            live: Arc::new(Mutex::new(control::Live::new(id, &card, cards::limits_of(&card)))),
            log: Arc::default(),
            thread: std::thread::Builder::new().spawn(|| std::thread::sleep(std::time::Duration::from_millis(300))).ok(),
        };
        take_run(&s, "busy", || handle("first")).unwrap();
        let mut second = false;
        assert!(take_run(&s, "busy", || {
            second = true;
            handle("second")
        })
        .is_err());
        assert!(!second, "nothing of the second was started");
        let t = lock(&s.gpu_test.run).as_mut().map(|h| (h.run_id.clone(), h.thread.take().unwrap())).unwrap();
        assert_eq!(t.0, "first");
        t.1.join().unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    use crate::config::Overrides;
    use candela_gputest::check::Errors;
    use candela_gputest::coverage::Sample;
    use candela_gputest::journal::{State as V, StepRecord};
    use candela_gputest::matching::Matched;
    use candela_gputest::protocol::{Command, Event, Setup};
    use control::{Load, Next};
    use std::collections::VecDeque;

    fn app(name: &str, demo: bool) -> (Arc<AppState>, PathBuf) {
        let dir = std::env::temp_dir().join(format!("candela-gputest-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut cfg = Config::default();
        cfg.ensure_profiles();
        let overrides = Overrides {
            demo,
            no_hid: true,
            ..Default::default()
        };
        (AppState::new(cfg, dir.join("config.json"), overrides), dir)
    }

    /// What the scripted load does in a step.
    #[derive(Clone, Copy, PartialEq)]
    enum Does {
        Clean,
        WrongResult,
        /// The process ends mid-step (a driver reset took it down).
        Dies,
        /// The device is lost mid-step, as the worker says it: one line with
        /// the failure and the step's counts (two wrong results until then).
        Lost,
        /// The same from a load that sends the step's end first and the
        /// failure right after it.
        EndThenLost,
        /// The step's end, then the process ends by itself.
        EndThenDies,
        /// A wrong result in a report, then the step runs on until it is
        /// told to stop.
        WrongThenRunsOn,
        /// Runs until it is told to stop.
        RunsOn,
        /// Windows announces a sleep; at the wake the step's end lies in the
        /// past, and the worker reports it done at once.
        Sleeps,
    }

    /// What the scripted load answers to the start.
    #[derive(Clone, Copy, PartialEq)]
    enum Start {
        Ready,
        Fails(candela_gputest::protocol::FailKind),
        Dies,
    }

    /// A load that answers from a script, with fixed readings, and checks that
    /// the journal on disk has each step open before the step starts.
    struct Scripted {
        start: Start,
        plan: Vec<Does>,
        out: VecDeque<Next>,
        journal: PathBuf,
        open_on_disk: Arc<Mutex<Vec<bool>>>,
        /// Whether the journal on disk said "preparing" when the start came.
        preparing_on_disk: Arc<Mutex<Option<bool>>>,
        /// Stops asked of the load.
        stops: Arc<Mutex<usize>>,
        /// The step that runs until a stop, and what it has counted.
        running: Option<(usize, Errors)>,
        /// Events the crash watcher "sees" when the first step starts.
        events: Vec<LogEvent>,
        svc: std::sync::Weak<AppState>,
    }

    fn done(index: usize, errors: Errors, stopped: bool) -> Next {
        Next::Event(Event::StepDone {
            index,
            errors,
            dispatches: 100,
            busy_pct: 55.0,
            stopped,
            work_per_s: 1000.0,
            mem_gbps: None,
            work: candela_gputest::pattern::Work::Compute,
            frames: 0,
            note: None,
        })
    }

    fn tick(index: usize, errors: &Errors) -> Next {
        Next::Event(Event::Tick {
            index,
            t_ms: 250,
            phase: "frames".into(),
            dispatches: 50,
            errors: errors.clone(),
            trace: vec![40, 90, 0],
        })
    }

    impl Load for Scripted {
        fn send(&mut self, c: &Command) -> Result<(), String> {
            use candela_gputest::protocol::FailKind;
            match c {
                Command::Start { .. } => {
                    let runs: Vec<RunRecord> = read_runs(&self.journal);
                    *lock(&self.preparing_on_disk) = runs.first().map(|r| r.preparing);
                    self.out.push_back(match self.start {
                        Start::Ready => Next::Event(Event::Ready {
                            device: demo::device(&card()).unwrap().0,
                            matched: Matched::Uuid,
                            setup: Setup::default(),
                        }),
                        Start::Fails(kind) => Next::Event(Event::Failed { kind, message: "vkQueueSubmit".into() }),
                        Start::Dies => Next::Gone("the test process ended (exit code 139)".into()),
                    });
                }
                Command::Step { index, .. } => {
                    let runs: Vec<RunRecord> = read_runs(&self.journal);
                    let open = runs.first().is_some_and(|r| r.steps[*index].state == V::Running);
                    lock(&self.open_on_disk).push(open);
                    if let Some(s) = self.svc.upgrade() {
                        lock(&s.gpu_test.step_events).append(&mut self.events);
                    }
                    let mut errors = Errors::default();
                    match self.plan[*index] {
                        Does::Dies => {
                            self.out.push_back(Next::Gone("the test process ended (exit code 139)".into()));
                            return Ok(());
                        }
                        Does::Lost => {
                            errors.wrong_words = 2;
                            self.out.push_back(tick(*index, &Errors::default()));
                            self.out.push_back(Next::Event(Event::StepFailed {
                                index: *index,
                                kind: FailKind::DeviceLost,
                                message: "vkQueueSubmit".into(),
                                errors,
                                dispatches: 70,
                                busy_pct: 55.0,
                                work: candela_gputest::pattern::Work::Compute,
                                frames: 0,
                                note: None,
                            }));
                            return Ok(());
                        }
                        Does::EndThenLost | Does::EndThenDies => {
                            self.out.push_back(tick(*index, &errors));
                            self.out.push_back(done(*index, errors, false));
                            self.out.push_back(if self.plan[*index] == Does::EndThenLost {
                                Next::Event(Event::Failed { kind: FailKind::DeviceLost, message: "vkQueueSubmit".into() })
                            } else {
                                Next::Gone("the test process ended (exit code 4)".into())
                            });
                            return Ok(());
                        }
                        Does::WrongThenRunsOn | Does::RunsOn => {
                            if self.plan[*index] == Does::WrongThenRunsOn {
                                errors.wrong_words = 1;
                            }
                            self.out.push_back(tick(*index, &errors));
                            self.running = Some((*index, errors));
                            return Ok(());
                        }
                        Does::WrongResult => {
                            errors.wrong_words = 1;
                            errors.bits = 4;
                        }
                        Does::Sleeps => {
                            if let Some(s) = self.svc.upgrade() {
                                crate::session_events::suspending(&s);
                            }
                        }
                        Does::Clean => {}
                    }
                    self.out.push_back(tick(*index, &errors));
                    self.out.push_back(done(*index, errors, false));
                }
                Command::Stop => {
                    *lock(&self.stops) += 1;
                    if let Some((index, errors)) = self.running.take() {
                        self.out.push_back(done(index, errors, true));
                    }
                }
                _ => {}
            }
            Ok(())
        }
        fn next(&mut self, wait: Duration) -> Next {
            if let Some(n) = self.out.pop_front() {
                return n;
            }
            std::thread::sleep(wait.min(Duration::from_millis(5)));
            // A step that runs on keeps reporting.
            match &self.running {
                Some((index, errors)) => tick(*index, errors),
                None => Next::Quiet,
            }
        }
        fn end(&mut self, _why: &str) {}
        fn kill(&mut self) {}
        fn reading(&mut self, _s: &AppState, _card: &cards::Card) -> Option<Sample> {
            Some(Sample {
                at_ms: cards::reading_ms(),
                clock_mhz: Some(1845.0),
                voltage_mv: Some(875.0),
                temp_c: Some(72.0),
                power_w: Some(310.0),
                load_pct: Some(97.0),
                ..Sample::default()
            })
        }
    }

    fn card() -> cards::Card {
        cards::Card {
            id: DEMO_CARD.0.into(),
            name: DEMO_CARD.1.into(),
            vendor: Some(candela_gputest::logs::Vendor::Nvidia),
            identity: Default::default(),
            from: cards::From::Service,
        }
    }

    /// What a scripted run left behind.
    struct Ran {
        run: RunRecord,
        /// Whether each step was open on disk when it started.
        open: Vec<bool>,
        preparing: Option<bool>,
        stops: usize,
    }

    /// Runs three steps with the script; the run as saved, and whether each step
    /// was open on disk when it started.
    fn run_script(name: &str, plan: [Does; 3]) -> (RunRecord, Vec<bool>) {
        let r = run_with(name, Start::Ready, &plan, Vec::new());
        (r.run, r.open)
    }

    fn run_with(name: &str, start: Start, plan: &[Does], events: Vec<LogEvent>) -> Ran {
        let (s, dir) = app(name, false);
        let journal = super::dir(&s).join("runs");
        let open = Arc::new(Mutex::new(Vec::new()));
        let preparing = Arc::new(Mutex::new(None));
        let stops = Arc::new(Mutex::new(0));
        let load = Scripted {
            start,
            plan: plan.to_vec(),
            out: VecDeque::new(),
            journal,
            open_on_disk: Arc::clone(&open),
            preparing_on_disk: Arc::clone(&preparing),
            stops: Arc::clone(&stops),
            running: None,
            events,
            svc: Arc::downgrade(&s),
        };
        let kinds = [StepKind::Frames60, StepKind::Medium, StepKind::Heavy];
        let p = control::Plan {
            card: card(),
            preset: Some("quick".into()),
            steps: plan.iter().enumerate().map(|(i, _)| (kinds[i % 3], 5)).collect(),
            device: None,
            matched: None,
            voltage: true,
            tuning: None,
            heat: None,
        };
        let mut h = control::start(&s, p, Box::new(load), Store::Disk(super::dir(&s)));
        h.thread.take().unwrap().join().unwrap();
        let run = Store::Disk(super::dir(&s)).run(&s.gpu_test, &h.run_id).unwrap();
        let _ = std::fs::remove_dir_all(dir);
        Ran { run, open: lock(&open).clone(), preparing: *lock(&preparing), stops: *lock(&stops) }
    }

    #[test]
    fn a_step_the_pc_slept_in_has_no_verdict_and_ends_the_run() {
        let (run, _) = run_script("slept", [Does::Clean, Does::Sleeps, Does::Clean]);
        let states: Vec<V> = run.steps.iter().map(|s| s.state).collect();
        assert_eq!(states, [V::Pass, V::NoVerdict, V::Waiting]);
        assert_eq!(run.steps[1].reason.as_deref(), Some(control::SLEPT));
        assert_eq!(run.state, V::NoVerdict);
        assert!(run.reason.as_deref().unwrap().ends_with(control::SLEPT), "{:?}", run.reason);
    }

    #[test]
    fn a_wrong_result_fails_its_step_in_its_bin_and_ends_the_run() {
        let (run, open) = run_script("wrong", [Does::Clean, Does::WrongResult, Does::Clean]);
        assert_eq!(open, [true, true], "the journal is written before each step");
        let states: Vec<V> = run.steps.iter().map(|s| s.state).collect();
        assert_eq!(states, [V::Pass, V::Fail, V::Waiting]);
        assert_eq!(run.state, V::Fail);
        assert!(run.reason.as_deref().unwrap().starts_with("Medium load failed: 1 wrong result"), "{:?}", run.reason);
        // The error sits in the bin the card was in: 1,845 MHz, 875 mV.
        let cells = run.steps[1].coverage.to_list();
        let hit: Vec<_> = cells.iter().filter(|c| c.errors > 0).collect();
        assert_eq!(hit.len(), 1);
        assert!((hit[0].clock_mhz - 1845.0).abs() <= 15.0 && hit[0].volt_mv.is_some_and(|v| (v - 875.0).abs() <= 12.5));
        assert_eq!(run.steps[0].dispatches, 100);
    }

    #[test]
    fn a_crash_mid_step_counts_that_step_unstable() {
        let (run, _) = run_script("dies", [Does::Clean, Does::Dies, Does::Clean]);
        assert_eq!(run.steps[0].state, V::Pass);
        assert_eq!(run.steps[1].state, V::Fail);
        assert!(run.steps[1].reason.as_deref().unwrap().contains("stopped answering"), "{:?}", run.steps[1].reason);
        assert_eq!(run.steps[2].state, V::Waiting);
    }

    /// The device lost in the last step of a run, as the worker's lines come:
    /// that step fails with what it counted, and the run doesn't pass.
    #[test]
    fn a_device_lost_mid_step_fails_that_step_with_its_counts() {
        let r = run_with("lost", Start::Ready, &[Does::Clean, Does::Lost], Vec::new());
        let st = &r.run.steps[1];
        assert_eq!((r.run.steps[0].state, st.state, r.run.state), (V::Pass, V::Fail, V::Fail));
        assert_eq!(st.reason.as_deref(), Some("the device was lost: vkQueueSubmit"));
        assert_eq!((st.errors.wrong_words, st.dispatches), (2, 70), "the step's counts came with the failure");
        assert!(r.run.reason.as_deref().unwrap().starts_with("Medium load failed: the device was lost"), "{:?}", r.run.reason);
    }

    /// A load that sends the step's end and the failure as two lines, the end
    /// first: the failure is still that step's, not the next one's and not lost
    /// after the last step.
    #[test]
    fn a_failure_right_after_a_steps_end_is_that_steps() {
        for (name, plan) in [("lost-last", vec![Does::Clean, Does::EndThenLost]), ("lost-mid", vec![Does::EndThenLost, Does::Clean, Does::Clean])] {
            let r = run_with(name, Start::Ready, &plan, Vec::new());
            let at = plan.iter().position(|d| *d == Does::EndThenLost).unwrap();
            assert_eq!(r.run.steps[at].state, V::Fail, "{name}");
            assert_eq!(r.run.steps[at].reason.as_deref(), Some("the device was lost: vkQueueSubmit"), "{name}");
            assert_eq!(r.run.state, V::Fail, "{name}");
            assert!(r.run.steps[at + 1..].iter().all(|s| s.state == V::Waiting), "{name}: nothing runs after it");
            assert_eq!(r.open.len(), at + 1, "{name}");
        }
        // The same when the process ends right after the step's end.
        let r = run_with("dies-after", Start::Ready, &[Does::Clean, Does::EndThenDies], Vec::new());
        assert_eq!((r.run.steps[1].state, r.run.state), (V::Fail, V::Fail));
        assert!(r.run.steps[1].reason.as_deref().unwrap().contains("exit code 4"), "{:?}", r.run.steps[1].reason);
    }

    /// What a caller that drives the steps itself (the automatic tuning) sees
    /// of a step that counted wrong results and then lost the card.
    #[test]
    fn a_lost_step_says_so_to_who_drives_the_run() {
        let (s, dir) = app("driven", false);
        let load = Scripted {
            start: Start::Ready,
            plan: vec![Does::Lost],
            out: VecDeque::new(),
            journal: super::dir(&s).join("runs"),
            open_on_disk: Arc::default(),
            preparing_on_disk: Arc::default(),
            stops: Arc::default(),
            running: None,
            events: Vec::new(),
            svc: Arc::downgrade(&s),
        };
        let p = control::Plan { card: card(), preset: None, steps: Vec::new(), device: None, matched: None, voltage: true, tuning: Some("balanced".into()), heat: None };
        let seen = Arc::new(Mutex::new(None));
        let seen2 = Arc::clone(&seen);
        let mut h = control::start_with(&s, p, Box::new(load), Store::Disk(super::dir(&s)), move |r| {
            r.setup().unwrap();
            let i = r.push_step(StepKind::Heavy, 5, None);
            let verdict = r.step(i);
            let st = &r.record().steps[i];
            *lock(&seen2) = Some((verdict, st.errors.any(), st.reason.clone(), r.last_outcome().cloned()));
            r.end_run(true, None);
        });
        h.thread.take().unwrap().join().unwrap();
        let (verdict, errors, reason, last) = lock(&seen).take().unwrap();
        assert_eq!((verdict, errors), (V::Fail, true));
        assert_eq!(reason.as_deref(), Some("the device was lost: vkQueueSubmit"));
        assert_eq!(last, Some(journal::Outcome::DeviceLost("vkQueueSubmit".into())));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_step_stops_at_its_first_wrong_result() {
        let r = run_with("first-wrong", Start::Ready, &[Does::WrongThenRunsOn, Does::Clean], Vec::new());
        assert_eq!(r.stops, 1, "the step was told to stop");
        assert_eq!((r.run.steps[0].state, r.run.steps[1].state, r.run.state), (V::Fail, V::Waiting, V::Fail));
        assert_eq!(r.run.steps[0].reason.as_deref(), Some("1 wrong result"));
    }

    #[test]
    fn only_the_cards_own_faults_fail_a_step() {
        use candela_gputest::logs::Vendor;
        // A hardware error of some device, another driver's live dump and the
        // integrated GPU's driver reset, all without an address (Windows).
        let unrelated = vec![
            LogEvent::HardwareError { id: 17 },
            LogEvent::LiveKernelEvent { code: "1a8".into() },
            LogEvent::Tdr { vendor: Some(Vendor::Intel), driver: Some("igfx".into()) },
        ];
        let r = run_with("unrelated", Start::Ready, &[Does::Clean, Does::Clean], unrelated);
        assert_eq!(r.run.state, V::Pass, "{:?}", r.run.reason);
        assert!(r.run.steps[0].events.is_empty());
        assert_eq!(r.run.steps[0].other_events, [LogEvent::HardwareError { id: 17 }, LogEvent::LiveKernelEvent { code: "1a8".into() }]);
        let notes = r.run.notes.join(" ");
        assert!(notes.contains("Hardware error (WHEA event 17)") && notes.contains("isn't tied to this card"), "{notes}");
        // The card's own driver reset fails the step, and stops it.
        let own = vec![LogEvent::HardwareError { id: 17 }, LogEvent::Tdr { vendor: Some(Vendor::Nvidia), driver: Some("nvlddmkm".into()) }];
        let r = run_with("own-reset", Start::Ready, &[Does::RunsOn, Does::Clean], own);
        assert_eq!(r.stops, 1, "the step was told to stop");
        assert_eq!((r.run.steps[0].state, r.run.steps[1].state), (V::Fail, V::Waiting));
        assert!(r.run.steps[0].reason.as_deref().unwrap().starts_with("the driver logged a fault: NVIDIA"), "{:?}", r.run.steps[0].reason);
    }

    #[test]
    fn trouble_while_the_load_is_set_up_fails_the_run() {
        use candela_gputest::protocol::FailKind;
        let plan = [Does::Clean, Does::Clean];
        let r = run_with("setup-lost", Start::Fails(FailKind::DeviceLost), &plan, Vec::new());
        assert_eq!(r.preparing, Some(true), "the journal said the setup runs before it started");
        assert!(!r.run.preparing);
        assert_eq!((r.run.state, r.run.steps[0].state, r.run.steps[1].state), (V::Fail, V::Fail, V::Waiting));
        assert_eq!(r.run.steps[0].reason.as_deref(), Some("the device was lost: while the load was set up: vkQueueSubmit"));
        let r = run_with("setup-hang", Start::Fails(FailKind::Hang), &plan, Vec::new());
        assert_eq!((r.run.state, r.run.steps[0].state), (V::Fail, V::Fail));
        let r = run_with("setup-dies", Start::Dies, &plan, Vec::new());
        assert_eq!((r.run.state, r.run.steps[0].state), (V::Fail, V::Fail));
        assert!(r.run.steps[0].reason.as_deref().unwrap().contains("exit code 139"));
        // Results that didn't repeat during the setup are wrong results.
        let r = run_with("setup-wrong", Start::Fails(FailKind::WrongResults), &plan, Vec::new());
        assert_eq!((r.run.state, r.run.steps[0].state), (V::Fail, V::Fail));
        assert_eq!(r.run.steps[0].reason.as_deref(), Some("the reference didn't repeat"));
        // No Vulkan, no such device: nothing learned about the card.
        let r = run_with("setup-none", Start::Fails(FailKind::Setup), &plan, Vec::new());
        assert_eq!((r.run.state, r.run.steps[0].state, r.run.steps[1].state), (V::NoVerdict, V::NoVerdict, V::NoVerdict));
        // A clean start takes the marker back.
        let r = run_with("setup-ok", Start::Ready, &plan, Vec::new());
        assert_eq!((r.preparing, r.run.preparing, r.run.state), (Some(true), false, V::Pass));
    }

    /// A load with a plug and three mixes of the full-power load: 300 W at
    /// 1500 MHz, 345 W at 1400 MHz, 349 W at 1900 MHz. Says what it was asked.
    struct Plugged {
        /// Every pin's current while the step runs.
        amps: crate::gpu_sensors::PinAmps,
        said: Arc<Mutex<Vec<String>>>,
        mix: usize,
        step: Option<usize>,
        looks: usize,
        out: VecDeque<Next>,
    }

    impl Load for Plugged {
        fn send(&mut self, c: &Command) -> Result<(), String> {
            let word = match c {
                Command::Start { .. } => {
                    let setup = Setup { power: vec![Default::default(); 3], ..Setup::default() };
                    self.out.push_back(Next::Event(Event::Ready { device: demo::device(&card()).unwrap().0, matched: Matched::Uuid, setup }));
                    return Ok(());
                }
                Command::Mix { mix } => {
                    self.mix = *mix;
                    format!("mix {mix}")
                }
                Command::Step { index, kind, .. } => {
                    (self.step, self.looks) = (Some(*index), 0);
                    kind.name().to_string()
                }
                Command::Stop => {
                    let i = self.step.take().unwrap();
                    self.out.push_back(done(i, Errors::default(), true));
                    "stop".into()
                }
                _ => return Ok(()),
            };
            lock(&self.said).push(word);
            Ok(())
        }
        fn next(&mut self, _wait: Duration) -> Next {
            if let Some(n) = self.out.pop_front() {
                return n;
            }
            self.looks += 1;
            match self.step {
                Some(i) if self.looks > 8 => {
                    self.step = None;
                    done(i, Errors::default(), false)
                }
                Some(i) => tick(i, &Errors::default()),
                None => Next::Quiet,
            }
        }
        fn end(&mut self, _why: &str) {}
        fn kill(&mut self) {}
        fn sample_every(&self) -> Duration {
            Duration::ZERO
        }
        fn reading(&mut self, _s: &AppState, _card: &cards::Card) -> Option<Sample> {
            let (w, mhz) = [(300.0, 1500.0), (345.0, 1400.0), (349.0, 1900.0)][self.mix];
            Some(Sample { at_ms: cards::now_ms(), power_w: Some(w), clock_mhz: Some(mhz), power_limit_w: Some(350.0), ..Sample::default() })
        }
        fn pins(&mut self, _s: &AppState, plugs: &super::pins::Plugs) -> Vec<Option<crate::gpu_sensors::PinAmps>> {
            assert_eq!(plugs.plugs.len(), 1);
            vec![Some(if self.step.is_some() { self.amps } else { [0.3; 6] })]
        }
    }

    /// Two steps with [`Plugged`], a search's hook set: the record, what the
    /// load was asked and when stock went back, and the graph's readings.
    fn plugged(name: &str, amps: crate::gpu_sensors::PinAmps, steps: [StepKind; 2]) -> (RunRecord, Vec<String>, Value) {
        let (s, dir) = app(name, false);
        let said: Arc<Mutex<Vec<String>>> = Arc::default();
        let load = Plugged { amps, said: Arc::clone(&said), mix: 0, step: None, looks: 0, out: VecDeque::new() };
        let mut card = card();
        card.identity.pci = Some(candela_gputest::logs::PciAddr { domain: 0, bus: 1, device: 0, function: Some(0) });
        let p = control::Plan { card, preset: None, steps: steps.map(|k| (k, 5)).to_vec(), device: None, matched: None, voltage: true, tuning: None, heat: None };
        let hook = Arc::clone(&said);
        let mut h = control::start_with(&s, p, Box::new(load), Store::Disk(super::dir(&s)), move |r| {
            r.set_stock_first(Some(Box::new(move |_: &str| lock(&hook).push("stock".into()))));
            r.go();
        });
        h.thread.take().unwrap().join().unwrap();
        let run = Store::Disk(super::dir(&s)).run(&s.gpu_test, &h.run_id).unwrap();
        let view = serde_json::to_value(lock(&h.log).view(&h.run_id, &h.card_id, 0)).unwrap();
        let _ = std::fs::remove_dir_all(dir);
        (run, lock(&said).clone(), view)
    }

    #[test]
    fn the_full_power_load_takes_the_mix_that_draws_the_most() {
        let (run, said, view) = plugged("mixes", [8.0; 6], [StepKind::Power, StepKind::Heavy]);
        assert_eq!(said, ["mix 0", "Full power", "mix 1", "Full power", "mix 2", "Full power", "mix 2", "Full power", "Heavy load"]);
        assert!(run.notes.iter().any(|n| n == "Full power: mix 3 of 3 (300 W at 1500 MHz, 345 W at 1400 MHz, 349 W at 1900 MHz)"), "{:?}", run.notes);
        let m = run.steps[0].measured.unwrap();
        assert_eq!((m.power_w, m.power_limit_w, m.limited), (Some(349.0), Some(350.0), Some(true)));
        assert_eq!((run.state, run.why), (V::Pass, None));
        assert_eq!(view["points"][0]["pin_a"], 0.3);
        assert_eq!((&view["pin_rating_a"], &view["power_limit_w"]), (&json!(9.5), &json!(350.0)));
        assert_eq!(view["groups"], json!([{ "id": 0, "kind": "stock", "text": "Stock", "state": "held" }]));
        // A run without a full-power step doesn't try them.
        let (_, said, _) = plugged("no-mixes", [8.0; 6], [StepKind::Frames60, StepKind::Heavy]);
        assert_eq!(said, ["Game at 60 fps", "Heavy load"]);
    }

    #[test]
    fn a_pin_with_too_much_current_puts_stock_back_then_stops_the_load_and_the_run() {
        for (name, amps, why) in [
            ("pin-high", [8.0, 8.0, 12.9, 8.0, 8.0, 8.0], "pin 3 of the power plug carried 12.9 A"),
            ("pin-idle", [8.0, 0.0, 8.0, 8.0, 8.0, 8.0], "pin 2 of the power plug carried no current"),
        ] {
            let (run, said, view) = plugged(name, amps, [StepKind::Frames60, StepKind::Heavy]);
            assert_eq!(said, ["Game at 60 fps", "stock", "stop"], "{name}: once, and in this order");
            assert_eq!((run.steps[0].state, run.steps[1].state, run.state), (V::NoVerdict, V::Waiting, V::NoVerdict));
            let w = run.why.unwrap();
            assert_eq!(w.code, "pin_current");
            assert!(w.text.starts_with(why) && w.text.contains("Shut the PC down"), "{}", w.text);
            assert!(run.reason.unwrap().contains(why));
            assert_eq!(view["groups"][0]["state"], "stopped");
        }
        // While the load is set up too.
        let (run, said, _) = plugged("pin-setup", [13.0; 6], [StepKind::Power, StepKind::Heavy]);
        assert_eq!(said, ["mix 0", "Full power", "stock"]);
        assert_eq!((run.state, run.why.unwrap().code.as_str()), (V::NoVerdict, "pin_current"));
    }

    #[test]
    fn a_clean_run_passes() {
        let (run, _) = run_script("clean", [Does::Clean; 3]);
        assert_eq!(run.state, V::Pass);
        assert!(run.coverage().seconds() >= 0.0 && run.device.is_some());
    }

    #[test]
    fn the_journal_is_flushed_and_a_cut_off_run_counts_as_unstable() {
        let (s, dir) = app("flush", false);
        let store = Store::Disk(super::dir(&s));
        let runs = super::dir(&s).join("runs");
        let r = RunRecord::new("20261217-101112-123".into(), "nvml:GPU-1".into(), "RTX".into(), None, vec![StepRecord::new(StepKind::Heavy, 30)], 1, 1000);
        crate::update::durable::tests::take();
        store.save_run(&s.gpu_test, &r).unwrap();
        // The folder with its new name in it (the file's bytes went first, in
        // `candela_core::files`).
        use crate::update::durable::Synced;
        assert_eq!(
            crate::update::durable::tests::take(),
            [Synced::Dir(runs.clone(), vec!["20261217-101112-123.json".into()])]
        );
        // A file the PC went down on: empty, or cut off.
        std::fs::write(runs.join("20261217-111112-456.json"), b"").unwrap();
        std::fs::write(runs.join("20261217-121112-789.json"), b"{ \"id\": \"2026").unwrap();
        std::fs::write(runs.join("not-a-run.json"), b"").unwrap();
        let all = store.runs(&s.gpu_test);
        let ids: Vec<&str> = all.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["20261217-121112-789", "20261217-111112-456", "20261217-101112-123"], "newest first, none left out");
        assert_eq!((all[0].state, all[1].state, all[2].state), (V::Fail, V::Fail, V::Running));
        assert!(all[1].reason.as_deref().unwrap().starts_with("unstable: this run's record is cut off"));
        assert_eq!(all[1].started_ms, 1_797_505_872_456);
        assert_eq!(store.run(&s.gpu_test, "20261217-111112-456").map(|r| r.state), Some(V::Fail));
        // It can be deleted like any run.
        assert!(store.delete_run(&s.gpu_test, "20261217-111112-456"));
        assert_eq!(store.runs(&s.gpu_test).len(), 2);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A corrected hardware error makes no crash record and is only counted; the
    /// same crash again within a minute joins its record, later it is a new one.
    #[test]
    fn corrected_errors_are_counted_and_equal_crashes_joined() {
        let (s, dir) = app("corrected", false);
        lock(&s.config).modules = Some(vec![MODULE_ID.to_string()]);
        let ring: crashes::Ring = Arc::default();
        let seen = |event: LogEvent, at_ms: u64| {
            let f = candela_gputest::watch::Found { at_ms, raw: format!("{event:?}"), event, source: candela_gputest::watch::Source::WindowsSystem };
            crashes::record(&s, &ring, f);
        };
        let at = 1_797_505_872_000;
        for k in 0..500 {
            seen(LogEvent::CorrectedHardwareError { id: 17 }, at + k);
        }
        let store = Store::of(&s);
        assert!(store.crashes(&s.gpu_test).is_empty(), "no crash record");
        assert_eq!(store.corrected(&s.gpu_test), Some(Corrected { count: 500, last_ms: (at + 499) as i64 }));
        assert!(lock(&s.gpu_test.step_events).is_empty());

        seen(LogEvent::HardwareError { id: 18 }, at);
        seen(LogEvent::HardwareError { id: 18 }, at + 50_000);
        seen(LogEvent::HardwareError { id: 18 }, at + 100_000);
        seen(LogEvent::HardwareError { id: 19 }, at + 100_000);
        seen(LogEvent::HardwareError { id: 18 }, at + 200_000);
        let list = store.crashes(&s.gpu_test);
        let got: Vec<(i64, u64, Option<i64>)> = list.iter().map(|c| (c.at_ms - at as i64, c.repeats, c.last_ms.map(|l| l - at as i64))).collect();
        assert_eq!(got, [(200_000, 0, None), (100_000, 0, None), (0, 2, Some(100_000))]);
        assert!(list[0].summary.starts_with("Crashed"));
        // Kept on the disk for the next start: the first at once, then at most once a minute.
        let again = GpuTestService::new();
        assert_eq!(store.corrected(&again).map(|c| c.count), Some(1));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_run_left_open_is_counted_at_the_next_start() {
        let (s, dir) = app("recover", false);
        let store = Store::Disk(super::dir(&s));
        let steps = vec![StepRecord::new(StepKind::WarmUp, 20), StepRecord::new(StepKind::Frames60, 30)];
        let mut r = RunRecord::new("20261217-101112-123".into(), "nvml:GPU-1".into(), "RTX".into(), Some("quick".into()), steps, 1, 1000);
        r.boot = Some(boot_text());
        r.open_step(0, 1000, None);
        r.steps[0].dispatches = 5;
        r.close_step(0, &journal::Outcome::Done, 2000);
        r.open_step(1, 2000, None);
        store.save_run(&s.gpu_test, &r).unwrap();
        recover(&s);
        let after = store.run(&s.gpu_test, &r.id).unwrap();
        assert_eq!(after.steps[0].state, V::Pass);
        assert_eq!(after.steps[1].state, V::Fail);
        // Same boot: Candela or the driver stopped, not the PC.
        assert!(after.steps[1].reason.as_deref().unwrap().contains("the test ended"), "{:?}", after.steps[1].reason);
        assert_eq!(after.state, V::Fail);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn ids_are_never_paths() {
        assert!(valid_id("20261217-101112-123"));
        assert!(valid_id("20261217-101112-123-2"));
        for bad in ["", "../x", "a", "1/2", "1.json", &"1".repeat(41)] {
            assert!(!valid_id(bad), "{bad}");
        }
    }
}
