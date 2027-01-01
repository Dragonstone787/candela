//! The graphics card benchmark, part of the "GPU stability test" module: Candela's
//! own, which does the same work on every card and gives a score, and the installed
//! benchmark programs Candela knows, which it opens and records. It is for one
//! question: what did an undervolt (a preset, a new driver) cost or bring, in speed,
//! watts and heat.
//!
//! - **It writes nothing to a card.** It reads the card and notes which values were
//!   on it ([`readings::on_card`]). Candela's own work runs in a process of its own
//!   (`candela gpu-bench-worker`, `candela_gputest::bench`), so a driver reset ends
//!   only that process. A test below holds these files to it.
//! - **One run at a time**, shared with the stability test and the automatic tuning:
//!   it takes their slot (`gpu_test.run`), so each refuses while another runs. Heat,
//!   a fault of the card's driver in the logs, and the watch of tuned values end it as
//!   they end a test.
//! - Installed programs are started by Explorer as the signed-in user, never with
//!   Candela's rights, and only from the places `installed.rs` names.
//! - Results: `<config dir>/gpu-bench/results.json` (`results.rs`).
//! - Every route answers this PC only.
//!
//! Routes (docs/develop/api/gpu-benchmark.md): `GET /api/gpu-bench`,
//! `POST /api/gpu-bench/start|stop`, `PUT|DELETE /api/gpu-bench/results/{id}`.

pub(crate) mod demo;
pub(crate) mod installed;
pub(crate) mod own;
pub(crate) mod program;
pub(crate) mod readings;
pub(crate) mod record;
pub(crate) mod results;
pub(crate) mod run;
#[cfg(test)]
mod tests;

use crate::gpu_test::pins::Plugs;
use crate::gpu_test::{self, cards, control, samples};
use crate::state::{AppState, lock};
use crate::web::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc};
use axum::extract::{Path, State as Shared};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use candela_gputest::bench::Part;
use installed::{Found, Mode, PROGRAMS};
pub(crate) use readings::moved;
use results::{Kind, LONGEST_NAME, Named, Outcome, Store};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The number of the way installed programs are recorded: results of different
/// numbers aren't compared. (A smaller test has the next ones: `Program::smaller`.)
pub const PROGRAM_VERSION: u32 = 1;
/// The programs are looked for again after this long.
const LOOK_AGAIN: Duration = Duration::from_secs(20);

/// Where a run is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    #[default]
    Starting,
    Warming,
    Running,
    /// The program is open; the user starts its test there.
    Waiting,
    Recording,
    Finishing,
}

/// The card and the picture now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Now {
    pub fps: Option<f64>,
    pub power_w: Option<f64>,
    pub clock_mhz: Option<f64>,
    pub temp_c: Option<f64>,
}

/// The benchmark that runs, for the page.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Running {
    pub id: String,
    pub card: String,
    pub kind: Kind,
    pub program: Option<&'static str>,
    pub state: Stage,
    pub part: Option<Part>,
    pub part_name: Option<&'static str>,
    pub elapsed_s: f64,
    /// Not known while a program's own test runs.
    pub total_s: Option<f64>,
    pub live: Now,
}

/// The service's part in the shared state.
#[derive(Default)]
pub struct GpuBenchService {
    pub running: Mutex<Option<Running>>,
    /// The demo's results; held while the file is changed, too.
    pub results: Mutex<Option<Vec<Outcome>>>,
    /// Why the saved results aren't shown, if they aren't.
    pub unread: Mutex<Option<results::Unread>>,
    /// The frames of the program that is recorded.
    pub frames: record::Counter,
    found: Mutex<Option<(Instant, Vec<Found>)>>,
    recovered: AtomicBool,
}

fn is_demo(s: &AppState) -> bool {
    s.overrides.demo(&lock(&s.config))
}

/// The folder the results are kept in.
fn dir(s: &AppState) -> PathBuf {
    s.config_path.parent().unwrap_or(std::path::Path::new(".")).join("gpu-bench")
}

/// "GPU benchmark 20261225-101112-123" while one runs on the card (or any, when the
/// card isn't known): crash records name it, as they name a test.
pub fn label(s: &AppState, card: Option<&str>) -> Option<String> {
    let r = lock(&s.gpu_bench.running);
    let r = r.as_ref().filter(|r| card.is_none_or(|c| c == r.card))?;
    let what = r.program.and_then(installed::program).map(|p| format!(" ({})", p.name)).unwrap_or_default();
    Some(format!("GPU benchmark {}{what}", r.id))
}

/// Once after the start, with the module installed: a benchmark left open failed.
pub fn recover(s: &AppState) {
    if !s.gpu_bench.recovered.swap(true, Ordering::SeqCst) {
        Store::of(s).recover(s);
    }
}

/// The installed programs of the list, looked for now and then.
pub fn programs(s: &AppState) -> Vec<Found> {
    if is_demo(s) {
        return demo::found();
    }
    let mut kept = lock(&s.gpu_bench.found);
    if let Some((at, found)) = kept.as_ref()
        && at.elapsed() < LOOK_AGAIN
    {
        return found.clone();
    }
    let found = installed::find();
    *kept = Some((Instant::now(), found.clone()));
    found
}

/// Refuses other computers, and everything while the module isn't installed.
fn gate(s: &Arc<AppState>, peer: Option<Peer>) -> Result<(), ApiError> {
    from_this_pc(peer)?;
    if !gpu_test::enabled(&lock(&s.config)) {
        return Err(ApiError::not_found("the GPU stability test module is off (Modules page)"));
    }
    gpu_test::sync(s);
    Ok(())
}

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/gpu-bench", get(status))
        .route("/api/gpu-bench/start", post(start))
        .route("/api/gpu-bench/stop", post(stop))
        .route("/api/gpu-bench/results/{id}", put(rename).delete(delete))
}

/// `GET /api/gpu-bench`: the cards, the programs, what runs, and the results.
async fn status(Shared(s): St, peer: Option<Peer>) -> ApiResult {
    gate(&s, peer)?;
    let st = Arc::clone(&s);
    Ok(Json(blocking(move || view(&st)).await?))
}

fn view(s: &Arc<AppState>) -> Value {
    let demo = is_demo(s);
    let list = cards::list(s);
    let devices = if demo || list.is_empty() { Ok(Vec::new()) } else { gpu_test::vulkan_devices(s) };
    let cards: Vec<Value> = list
        .iter()
        .map(|(card, _)| {
            let t = if demo { gpu_test::demo::device(card) } else { cards::testable(card, &devices) };
            json!({ "id": card.id, "name": card.name, "can": t.is_ok(), "why": t.err() })
        })
        .collect();
    let found = programs(s);
    let programs: Vec<Value> = PROGRAMS
        .iter()
        .map(|p| {
            json!({
                "id": p.id,
                "name": p.name,
                "found": found.iter().any(|f| f.program.id == p.id),
                "mode": p.mode,
                "website": p.website,
                "picture": null,
            })
        })
        .collect();
    json!({
        "cards": cards,
        "seconds": own::SECONDS,
        "running": *lock(&s.gpu_bench.running),
        "programs": programs,
        "results": Store::of(s).all(s),
        "results_unread": lock(&s.gpu_bench.unread).clone(),
    })
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StartBody {
    pub card: String,
    /// One of the installed programs instead of Candela's own.
    #[serde(default)]
    pub program: Option<String>,
}

/// `POST /api/gpu-bench/start` with `{"card": id}` or `{"card": id, "program": "furmark2"}`.
async fn start(Shared(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<StartBody>) -> ApiResult {
    gate(&s, peer)?;
    let st = Arc::clone(&s);
    let running = blocking(move || start_run(&st, &body)).await??;
    Ok(Json(json!({ "running": running })))
}

const BUSY: &str = "a test, a tuning or a benchmark runs: stop it first";

fn start_run(s: &Arc<AppState>, body: &StartBody) -> Result<Running, ApiError> {
    if s.gpu_test.running() {
        return Err(ApiError::busy(BUSY));
    }
    let demo = is_demo(s);
    let found = match body.program.as_deref() {
        None => None,
        Some(id) => {
            let p = installed::program(id).ok_or_else(|| ApiError::not_found(format!("no benchmark {id}")))?;
            // Looked for again: it may be gone since the page was opened.
            lock(&s.gpu_bench.found).take();
            let found = programs(s).into_iter().find(|f| f.program.id == id);
            Some(found.ok_or_else(|| ApiError::bad(format!("{} isn't installed", p.name)))?)
        }
    };
    let (card, reading) = cards::list(s)
        .into_iter()
        .find(|(c, _)| c.id == body.card)
        .ok_or_else(|| ApiError::not_found(format!("no card {}", body.card)))?;
    let limits = cards::limits_of(&card);
    if let Some(why) = reading.as_ref().and_then(|r| cards::too_hot(r, &limits)) {
        return Err(ApiError::busy(format!("too hot to start: {why}")));
    }
    if let Some(why) = gpu_test::pins_refuse(s, &card).or_else(|| crate::gpu::busy_with(s, &card.id).map(Into::into)) {
        return Err(ApiError::busy(why));
    }
    let devices = if demo {
        Ok(Vec::new())
    } else {
        // Listed again: the card must match a Vulkan device now.
        gpu_test::forget_vulkan(s);
        gpu_test::vulkan_devices(s)
    };
    let device = if demo { gpu_test::demo::device(&card) } else { cards::testable(&card, &devices) };
    match found {
        None => {
            device.map_err(ApiError::bad)?;
            let source = if demo { Box::new(demo::Played::new(&card.id)) } else { own::spawn(s, &card).map_err(ApiError::internal)? };
            begin(s, card, limits, None, move |run| own::drive(run, source))
        }
        Some(found) => {
            let p = found.program;
            if p.mode == Mode::Itself && s.game_ctx.processes.running().iter().any(|n| p.draws(n)) {
                return Err(ApiError::busy(format!("{} runs already: close it first", p.name)));
            }
            // Several devices: the program is told which one is the card.
            let index = device.ok().filter(|_| devices.as_ref().is_ok_and(|d| d.len() > 1)).map(|(d, _)| d.index as u32);
            let named = Named { id: p.id.into(), name: p.name.into(), version: found.version.clone() };
            let id = card.id.clone();
            let st = Arc::clone(s);
            begin(s, card, limits, Some(named), move |run| {
                let desk: Box<dyn program::Desk> = if demo { Box::new(demo::Opened::new(&id, p)) } else { Box::new(program::Pc::new(&st, found, index)) };
                program::drive(run, p, desk);
            })
        }
    }
}

/// Takes the slot of the tests and starts the run's thread.
fn begin(
    s: &Arc<AppState>,
    card: cards::Card,
    limits: cards::Limits,
    program: Option<Named>,
    body: impl FnOnce(run::Run) + Send + 'static,
) -> Result<Running, ApiError> {
    let at = cards::now_ms();
    let id = control::run_id(at);
    let (driver, values) = readings::on_card(s, &card.id);
    let kind = if program.is_some() { Kind::Program } else { Kind::Candela };
    let running = Running {
        id: id.clone(),
        card: card.id.clone(),
        kind,
        program: program.as_ref().and_then(|p| installed::program(&p.id)).map(|p| p.id),
        ..Running::default()
    };
    let result = Outcome {
        id: id.clone(),
        at,
        card: card.id.clone(),
        card_name: card.name.clone(),
        kind,
        version: PROGRAM_VERSION,
        program,
        driver,
        values,
        ..Outcome::default()
    };
    let mut live = control::Live::new(&id, &card, limits);
    live.bench = true;
    let live = Arc::new(Mutex::new(live));
    let mut log = samples::Log::default();
    let (kind, text) = samples::on_card(&result.values.text);
    log.begin(kind, text);
    let log = Arc::new(Mutex::new(log));
    let stop = Arc::new(AtomicBool::new(false));
    let mut slot = lock(&s.gpu_test.run);
    // Another one may have started meanwhile.
    if slot.as_ref().is_some_and(|h| !h.done()) {
        return Err(ApiError::busy(BUSY));
    }
    // Events from before this run aren't its own.
    lock(&s.gpu_test.step_events).clear();
    *lock(&s.gpu_bench.running) = Some(running.clone());
    let card_id = card.id.clone();
    let run = run::Run {
        s: Arc::clone(s),
        plugs: Plugs::of(s, &card),
        watch: crate::gpu::volt_watch::for_test(s, &card.id),
        card,
        result,
        store: Store::of(s),
        stop: Arc::clone(&stop),
        live: Arc::clone(&live),
        log: Arc::clone(&log),
        limits,
        pin_stop: None,
        t0: Instant::now(),
        last_read: None,
        last_name: Instant::now(),
        missing: 0,
    };
    run.store.open(&run.result);
    let thread = std::thread::Builder::new().name("gpu-bench-run".into()).spawn(move || body(run)).map_err(ApiError::internal)?;
    *slot = Some(control::Handle { run_id: id, card_id, stop, live, log, thread: Some(thread) });
    Ok(running)
}

/// `POST /api/gpu-bench/stop`: ends the benchmark; the recording of a program whose
/// test the user started is done then, and is kept.
async fn stop(Shared(s): St, peer: Option<Peer>) -> ApiResult {
    gate(&s, peer)?;
    let runs = lock(&s.gpu_bench.running).is_some();
    Ok(Json(json!({ "stopping": runs && s.gpu_test.running() && control::stop(&s.gpu_test) })))
}

/// `DELETE /api/gpu-bench/results/{id}`.
async fn delete(Shared(s): St, peer: Option<Peer>, Path(id): Path<String>) -> ApiResult {
    gate(&s, peer)?;
    let st = Arc::clone(&s);
    let gone = blocking(move || Store::of(&st).delete(&st, &id)).await?.map_err(ApiError::internal)?;
    if gone { Ok(Json(json!({ "deleted": true }))) } else { Err(ApiError::not_found("no such result")) }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NameBody {
    pub name: String,
}

/// `PUT /api/gpu-bench/results/{id}` with `{"name": "Before the undervolt"}`; an empty
/// name takes it away.
async fn rename(Shared(s): St, peer: Option<Peer>, Path(id): Path<String>, ApiJson(body): ApiJson<NameBody>) -> ApiResult {
    gate(&s, peer)?;
    let name = body.name.trim().to_string();
    if name.chars().count() > LONGEST_NAME || name.chars().any(char::is_control) {
        return Err(ApiError::bad(format!("a name has {LONGEST_NAME} characters at most, on one line")));
    }
    let st = Arc::clone(&s);
    let r = blocking(move || Store::of(&st).rename(&st, &id, &name)).await?.map_err(ApiError::internal)?;
    r.map(|r| Json(json!({ "result": r }))).ok_or_else(|| ApiError::not_found("no such result"))
}
