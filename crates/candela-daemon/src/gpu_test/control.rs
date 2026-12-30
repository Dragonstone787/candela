//! A run: the worker process (or the demo's simulated load) does the steps one at
//! a time; this side writes the journal before each step, samples the card twice
//! a second, stops at a temperature limit, a stop, a card that went away, a
//! worker that stopped answering, or a reading its watch refuses (a voltage
//! above what the card used at stock while tuned values are on: [`Watch`]), and
//! closes each step with its verdict. A heat soak ends early, as done, once the
//! card's temperature stops rising ([`heat_settled`]).
//!
//! A step also stops at its first wrong result and at the first fault of its
//! card the logs name, and fails: running on at a point that is known to be
//! unstable teaches nothing more and may crash the PC.
//!
//! The full-power load has several mixes, and which one a card draws the most
//! with differs: the setup ends with a moment of each, and the run keeps one
//! ([`Runner::choose_mix`]).
//!
//! The power plug's pins are read with the card where something measures them
//! ([`super::pins`]): too much current, or a pin without any, ends the run.
//!
//! A step the card didn't get through (the device lost, a hang) is closed as
//! that, with what it had counted: the worker says both in one line
//! (`step_failed`). A load that sends the step's end first and the failure right
//! after it, or ends right after it, is read the same way ([`AFTER_DONE`]), so
//! the failure is never taken for the next step's.
//!
//! The load's setup is in the journal too (`preparing`), and a device lost, a
//! hang or a timeout during it fails the run like one in a step.
//!
//! The run's thread keeps the PC awake while it runs (work on the card isn't
//! activity to Windows). A sleep all the same (the user's, a lid) ends the step
//! without a verdict, "the PC went to sleep", and the run with it: when Windows
//! announces it, and when the wake is noticed only afterwards. A time in which
//! this side stood still too isn't counted against the load by the watchdog.
//!
//! Each reading carries the moment the driver was read (`at_ms`): one taken
//! again before the next read is that reading, and the watch and the coverage
//! take it once.

use super::cards::{self, Card, Limits, now_ms};
use super::pins::Plugs;
use super::samples::{self, GroupKind, GroupState, Log};
use super::{GpuTestService, Store};
use crate::gpu_sensors::PinAmps;
use crate::state::{AppState, lock};
use candela_gputest::check::Errors;
use candela_gputest::coverage::{CellView, Sample};
use candela_gputest::journal::{self, Measured, Outcome, RunRecord, State, StepRecord, Why};
use candela_gputest::logs::{Concern, LogEvent, PciAddr};
use candela_gputest::matching::{Matched, VkDevice};
use candela_gputest::pattern::{StepKind, Work};
use candela_gputest::power;
use candela_gputest::protocol::{Command, Event, FailKind, Setup, WORKER_ARG};
use serde::Serialize;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Readings are taken this often while a step runs (description 8.3: 0.5–1 s).
pub const SAMPLE_EVERY: Duration = Duration::from_millis(500);
/// A worker silent this long is stuck (C's and A's 8 s watchdogs, description 7.4).
pub const WATCHDOG: Duration = Duration::from_secs(8);
/// What a step that the PC slept in ends with (no verdict).
pub const SLEPT: &str = "the PC went to sleep";
/// Setting the load up (calibration, memory, references) may take this long.
pub const SETUP_TIME: Duration = Duration::from_secs(90);
/// After a step's end the load is listened to this long: a failure (or the
/// load's own end) that follows at once is that step's.
pub const AFTER_DONE: Duration = if cfg!(test) { Duration::ZERO } else { Duration::from_millis(150) };
/// Events tied to no card kept with a step at most, and how many of them the
/// run's notes name.
const OTHER_EVENTS: usize = 20;
const OTHER_NOTES: usize = 3;
/// After the last step the card is watched this long without load, so the
/// live view shows it cool down (and nothing starts right away on a hot card).
/// Tests don't wait.
pub const COOL_DOWN: Duration = if cfg!(test) { Duration::ZERO } else { Duration::from_secs(20) };
/// The live trace keeps this much.
const TRACE_SECONDS: f64 = 90.0;
/// A step's averages leave out its first seconds, while the clocks settle.
const SETTLE_S: f64 = 3.0;
/// A heat soak runs at least this long, s.
pub const SOAK_MIN_S: f64 = 90.0;
/// And is over when the temperature rose less than [`SOAK_RISE_C`] over this
/// long (the last 10 s against 10 s this long before), s.
pub const SOAK_SPAN_S: f64 = 60.0;
pub const SOAK_RISE_C: f64 = 1.0;
/// Each mix of the full-power load is tried this long, s, and read from
/// [`MIX_SETTLE`] on (a card's power reading is an average over about a second).
const MIX_SECONDS: u32 = 2;
const MIX_SETTLE: Duration = if cfg!(test) { Duration::ZERO } else { Duration::from_millis(1400) };
/// A mix's mean power, W, and clock, MHz, as read.
type MixRead = (Option<f64>, Option<f64>);

/// Whether a heat soak's temperature (readings at seconds into the step) has
/// stopped rising. Without temperatures it never settles (and runs its time).
pub fn heat_settled(taken: &[(f64, Sample)]) -> bool {
    let Some(&(now, _)) = taken.last() else { return false };
    if now < SOAK_MIN_S {
        return false;
    }
    let mean = |from: f64, to: f64| {
        let v: Vec<f64> = taken.iter().filter(|(t, _)| *t >= from && *t <= to).filter_map(|(_, r)| r.temp_c).collect();
        (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
    };
    match (mean(now - 10.0, now), mean(now - SOAK_SPAN_S - 10.0, now - SOAK_SPAN_S)) {
        (Some(recent), Some(before)) => recent - before < SOAK_RISE_C,
        _ => false,
    }
}

/// What a load answers (handled at once, never kept: its size doesn't matter).
#[allow(clippy::large_enum_variant)]
pub enum Next {
    Event(Event),
    Quiet,
    /// The load ended without a word (the worker exited or was killed).
    Gone(String),
}

/// The load a run drives: the worker process or the demo's.
pub trait Load: Send {
    fn send(&mut self, c: &Command) -> Result<(), String>;
    fn next(&mut self, wait: Duration) -> Next;
    /// Ends it: asks it to quit, then makes sure it does.
    fn end(&mut self, why: &str);
    /// Kills it now (it stopped answering).
    fn kill(&mut self);
    /// A reading of the card.
    fn reading(&mut self, s: &AppState, card: &Card) -> Option<Sample> {
        cards::read(s, card)
    }
    /// The currents of the power plugs' pins now (`None`: no fresh reading).
    fn pins(&mut self, s: &AppState, plugs: &Plugs) -> Vec<Option<PinAmps>> {
        plugs.read(s)
    }
    /// How often one is taken while a step runs. Only a load that runs in
    /// simulated time (tests) asks for less.
    fn sample_every(&self) -> Duration {
        SAMPLE_EVERY
    }
    /// How long it may be silent ([`WATCHDOG`]; tests wait less).
    fn watchdog(&self) -> Duration {
        WATCHDOG
    }
}

/// A worker process: the test's, or (`E` is what it says) the benchmark's.
pub struct Worker<E = Event> {
    child: Child,
    stdin: Option<ChildStdin>,
    events: Receiver<Option<E>>,
    svc: Weak<AppState>,
}

impl Worker {
    pub fn spawn(s: &Arc<AppState>) -> Result<Worker, String> {
        Worker::start(s, WORKER_ARG)
    }
}

impl<E: serde::de::DeserializeOwned + Send + 'static> Worker<E> {
    /// Candela's own program with the word `arg`.
    pub fn start(s: &Arc<AppState>, arg: &str) -> Result<Worker<E>, String> {
        let exe = std::env::current_exe().map_err(|e| format!("Candela's program file: {e}"))?;
        let mut cmd = std::process::Command::new(exe);
        cmd.arg(arg)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(crate::desktop::CREATE_NO_WINDOW);
        }
        let mut child = cmd.spawn().map_err(|e| format!("the test process didn't start: {e}"))?;
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().ok_or("the test process has no output")?;
        let (tx, events) = channel();
        std::thread::Builder::new()
            .name("gpu-test-worker-out".into())
            .spawn(move || {
                for line in BufReader::new(stdout).lines() {
                    let Ok(line) = line else { break };
                    // Anything that isn't an event (a line a library printed) is
                    // left out.
                    if let Ok(e) = serde_json::from_str::<E>(&line)
                        && tx.send(Some(e)).is_err()
                    {
                        return;
                    }
                }
                let _ = tx.send(None);
            })
            .map_err(|e| e.to_string())?;
        lock(&s.gpu_test.workers).push((child.id(), None));
        Ok(Worker {
            child,
            stdin,
            events,
            svc: Arc::downgrade(s),
        })
    }

    /// Waits for its next word: `None` when it said nothing meanwhile, why it
    /// ended when it did.
    pub fn hear(&mut self, wait: Duration) -> Result<Option<E>, String> {
        match self.events.recv_timeout(wait) {
            Ok(Some(e)) => Ok(Some(e)),
            Ok(None) | Err(RecvTimeoutError::Disconnected) => {
                let code = self.child.wait().ok().and_then(|s| s.code());
                Err(match code {
                    Some(c) => format!("the test process ended (exit code {c})"),
                    None => "the test process was ended".into(),
                })
            }
            Err(RecvTimeoutError::Timeout) => Ok(None),
        }
    }
}

impl<E> Worker<E> {
    /// Writes a line to it.
    pub fn tell(&mut self, line: &str) -> Result<(), String> {
        let w = self.stdin.as_mut().ok_or("the test process's input is closed")?;
        writeln!(w, "{line}")
            .and_then(|()| w.flush())
            .map_err(|e| format!("the test process isn't listening: {e}"))
    }

    /// Closes its input, which tells it to quit, and makes sure it does.
    pub fn finish(&mut self, why: &str) {
        self.stdin = None;
        let until = Instant::now() + Duration::from_secs(5);
        while Instant::now() < until {
            if let Ok(Some(_)) = self.child.try_wait() {
                self.mark_ended();
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        tracing::warn!("GPU test: the test process didn't quit ({why}); ending it");
        self.kill_now();
    }

    pub fn kill_now(&mut self) {
        // Marked first: a driver message about the process it kills is its own
        // teardown, not a fault.
        if let Some(s) = self.svc.upgrade() {
            let id = self.child.id();
            for e in lock(&s.gpu_test.workers).iter_mut().filter(|e| e.0 == id) {
                e.1 = Some(now_ms());
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.mark_ended();
    }

    fn mark_ended(&self) {
        if let Some(s) = self.svc.upgrade() {
            let id = self.child.id();
            let mut w = lock(&s.gpu_test.workers);
            for e in w.iter_mut().filter(|e| e.0 == id) {
                e.1 = Some(now_ms());
            }
            // Only the last minute's matter (own teardown, description 13.2).
            let now = now_ms();
            w.retain(|e| e.1.is_none_or(|t| now - t < 60_000));
        }
    }
}

impl Load for Worker {
    fn send(&mut self, c: &Command) -> Result<(), String> {
        self.tell(&serde_json::to_string(c).map_err(|e| e.to_string())?)
    }

    fn next(&mut self, wait: Duration) -> Next {
        match self.hear(wait) {
            Ok(Some(e)) => Next::Event(e),
            Ok(None) => Next::Quiet,
            Err(why) => Next::Gone(why),
        }
    }

    fn end(&mut self, why: &str) {
        let _ = self.send(&Command::Quit);
        self.finish(why);
    }

    fn kill(&mut self) {
        self.kill_now();
    }
}

impl<E> Drop for Worker<E> {
    fn drop(&mut self) {
        if let Ok(None) = self.child.try_wait() {
            self.kill_now();
        }
    }
}

/// One point of the live trace.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Point {
    /// Seconds since the run started.
    pub t: f64,
    pub clock_mhz: Option<f64>,
    pub load_pct: Option<f64>,
    pub power_w: Option<f64>,
}

/// A step as the live view lists it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StepLive {
    pub kind: StepKind,
    pub name: &'static str,
    pub seconds: u32,
    pub state: State,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The automatic tuning's values for the step, in words.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Over the step: the card's power, its power limit, and whether it ran at it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub power_w: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub power_limit_w: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limited: Option<bool>,
}

/// The running test as the page shows it.
#[derive(Clone, Debug, Serialize)]
pub struct Live {
    pub run_id: String,
    pub card_id: String,
    pub card_name: String,
    pub preset: Option<String>,
    /// `starting`, `running`, `cooling`, `done`.
    pub state: &'static str,
    pub step: Option<usize>,
    pub steps: Vec<StepLive>,
    /// What the load does now: "frames", "idle", "full load", ...
    pub phase: String,
    pub step_elapsed_s: f64,
    pub run_elapsed_s: f64,
    pub total_s: u32,
    pub errors: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub errors_text: Option<String>,
    pub dispatches: u64,
    pub reading: Option<Sample>,
    /// Clock, load and power, twice a second.
    pub trace: VecDeque<Point>,
    /// The load's own share of each 100 ms (%), the newest last; `busy_t` is the
    /// time of the first.
    pub busy: VecDeque<u8>,
    pub busy_t: f64,
    pub voltage: bool,
    pub limits: Limits,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub matched: Option<Matched>,
    pub stopping: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    /// Why it ended, where a page must know it by a code ([`Why`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<Why>,
    /// The run's coverage so far (the running step's included).
    pub coverage: Vec<CellView>,
    /// The automatic tuning's own view (goal, stage, values tried), when the run
    /// is one of its searches (`gpu_tune`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tune: Option<serde_json::Value>,
    /// The run is a benchmark's (`gpu_bench`), which has a view of its own.
    #[serde(skip)]
    pub bench: bool,
}

impl Live {
    /// Run `id` on `card`, about to start.
    pub fn new(id: &str, card: &Card, limits: Limits) -> Live {
        Live {
            run_id: id.into(),
            card_id: card.id.clone(),
            card_name: card.name.clone(),
            preset: None,
            state: "starting",
            step: None,
            steps: Vec::new(),
            phase: "starting".into(),
            step_elapsed_s: 0.0,
            run_elapsed_s: 0.0,
            total_s: 0,
            errors: 0,
            errors_text: None,
            dispatches: 0,
            reading: None,
            trace: VecDeque::new(),
            busy: VecDeque::new(),
            busy_t: 0.0,
            voltage: false,
            limits,
            device: None,
            matched: None,
            stopping: false,
            result: None,
            why: None,
            coverage: Vec::new(),
            tune: None,
            bench: false,
        }
    }

    /// Takes reading `r`, `t` seconds after the run's start.
    pub fn add(&mut self, t: f64, r: Sample) {
        self.reading = Some(r);
        self.trace.push_back(Point {
            t: (t * 10.0).round() / 10.0,
            clock_mhz: r.clock_mhz,
            load_pct: r.load_pct,
            power_w: r.power_w,
        });
        while self.trace.front().is_some_and(|p| t - p.t > TRACE_SECONDS) {
            self.trace.pop_front();
        }
    }
}

/// What a run is asked to do.
pub struct Plan {
    pub card: Card,
    pub preset: Option<String>,
    pub steps: Vec<(StepKind, u32)>,
    pub device: Option<VkDevice>,
    pub matched: Option<Matched>,
    pub voltage: bool,
    /// The automatic tuning's goal, when the run is one of its searches.
    pub tuning: Option<String>,
    /// Temperatures to stop at instead of the test's own (the tuning's are lower).
    pub heat: Option<Limits>,
}

/// A run in progress.
pub struct Handle {
    pub run_id: String,
    pub card_id: String,
    pub stop: Arc<AtomicBool>,
    pub live: Arc<Mutex<Live>>,
    /// Its readings for the page's graph.
    pub log: Arc<Mutex<Log>>,
    pub thread: Option<JoinHandle<()>>,
}

impl Handle {
    pub fn done(&self) -> bool {
        self.thread.as_ref().is_none_or(|t| t.is_finished())
    }
}

/// A run's id from its start: `20261217-101112-123`.
pub fn run_id(ms: i64) -> String {
    let t = candela_gputest::watch::format_utc(ms.max(0) as u64);
    t.chars()
        .filter(|c| c.is_ascii_digit() || *c == 'T' || *c == '.')
        .map(|c| if c == 'T' || c == '.' { '-' } else { c })
        .collect()
}

/// Starts a run on its own thread (the service starts tests with [`start_with`],
/// to watch them).
#[cfg(test)]
pub fn start(s: &Arc<AppState>, plan: Plan, load: Box<dyn Load>, store: Store) -> Handle {
    start_with(s, plan, load, store, |r| r.go())
}

/// Starts a run on its own thread, which `body` drives (the automatic tuning
/// adds its steps as it goes; a test's run is [`Runner::go`]).
pub fn start_with(
    s: &Arc<AppState>,
    plan: Plan,
    load: Box<dyn Load>,
    store: Store,
    body: impl FnOnce(&mut Runner) + Send + 'static,
) -> Handle {
    let started = now_ms();
    let id = run_id(started);
    let steps: Vec<StepRecord> = plan.steps.iter().map(|(k, sec)| StepRecord::new(*k, *sec)).collect();
    let mut run = RunRecord::new(
        id.clone(),
        plan.card.id.clone(),
        plan.card.name.clone(),
        plan.preset.clone(),
        steps,
        started as u64,
        started,
    );
    run.vendor = plan.card.vendor;
    run.boot = Some(super::boot_text());
    run.device = plan.device.clone();
    run.matched = plan.matched;
    run.tuning = plan.tuning.clone();
    let live = Live {
        preset: plan.preset.clone(),
        steps: step_views(&run),
        total_s: plan.steps.iter().map(|s| s.1).sum(),
        voltage: plan.voltage,
        device: plan.device.as_ref().map(|d| d.name.clone()),
        matched: plan.matched,
        ..Live::new(&id, &plan.card, plan.heat.unwrap_or_else(|| cards::limits_of(&plan.card)))
    };
    let stop = Arc::new(AtomicBool::new(false));
    let live = Arc::new(Mutex::new(live));
    let log = Arc::new(Mutex::new(Log::default()));
    // Events from before this run aren't its steps'; those that come between
    // its steps go to the next one.
    lock(&s.gpu_test.step_events).clear();
    let (st, stop2, live2) = (Arc::clone(s), Arc::clone(&stop), Arc::clone(&live));
    let card_id = plan.card.id.clone();
    let limits = plan.heat.unwrap_or_else(|| cards::limits_of(&plan.card));
    let log2 = Arc::clone(&log);
    let thread = std::thread::Builder::new()
        .name("gpu-test-run".into())
        .spawn(move || {
            // A test or a search is meant to be left alone: the PC stays awake.
            let _awake = crate::session_events::StayAwake::new();
            let sleeps = crate::session_events::sleeps(&st);
            let mut r = Runner {
                s: &st,
                plugs: Plugs::of(&st, &plan.card),
                pin_stop: None,
                stock_first: None,
                log: log2,
                kind: None,
                mixes: 0,
                cannot: Vec::new(),
                card: plan.card,
                run,
                load,
                store,
                stop: stop2,
                live: live2,
                t0: Instant::now(),
                samples: Vec::new(),
                limits,
                watch: None,
                fault_before: false,
                setup_fault: None,
                last: None,
                counted: None,
                sleeps,
            };
            body(&mut r);
        })
        .ok();
    Handle {
        run_id: id,
        card_id,
        stop,
        live,
        log,
        thread,
    }
}

fn step_views(run: &RunRecord) -> Vec<StepLive> {
    run.steps
        .iter()
        .map(|s| StepLive {
            kind: s.kind,
            name: s.kind.name(),
            seconds: s.seconds,
            state: s.state,
            reason: s.reason.clone(),
            label: s.label.clone(),
            power_w: s.measured.as_ref().and_then(|m| m.power_w).map(f64::round),
            power_limit_w: s.measured.as_ref().and_then(|m| m.power_limit_w),
            limited: s.measured.as_ref().and_then(|m| m.limited),
        })
        .collect()
}

/// Drives a run: [`Runner::go`] for a test, the automatic tuning's own loop for
/// its searches.
pub struct Runner<'a> {
    s: &'a Arc<AppState>,
    card: Card,
    run: RunRecord,
    load: Box<dyn Load>,
    store: Store,
    stop: Arc<AtomicBool>,
    live: Arc<Mutex<Live>>,
    t0: Instant,
    /// The run's readings so far (for the trace).
    samples: Vec<Sample>,
    /// The temperatures a step stops at.
    limits: Limits,
    /// Looks at every reading of a step ([`Watch`]).
    watch: Option<Watch>,
    /// The last step failed on a driver fault that came in before it started
    /// (between steps): the values of the step before may have caused it.
    fault_before: bool,
    /// The load's setup failed on the card itself: what the first step (or
    /// the run) takes for it ([`Runner::not_run`], [`Runner::end_run`]).
    setup_fault: Option<SetupFault>,
    /// How the last step ended.
    last: Option<Outcome>,
    /// The power plugs whose pins are read.
    plugs: Plugs,
    /// A pin's current ends the run: why, with what to do.
    pin_stop: Option<String>,
    /// Called the moment `pin_stop` is set, before the load stops
    /// ([`Runner::set_stock_first`]).
    stock_first: Option<StockFirst>,
    /// The readings for the page's graph, and the step they belong to.
    log: Arc<Mutex<Log>>,
    kind: Option<StepKind>,
    /// How many mixes the full-power load has on this card.
    mixes: usize,
    /// The kinds of work it can't run: their steps run the compute load.
    cannot: Vec<Work>,
    /// The moment of the last reading the watch and the coverage took.
    counted: Option<i64>,
    /// The PC's sleeps when the run started ([`crate::session_events::sleeps`]).
    sleeps: u64,
}

/// Puts stock back before the load stops; it gets the reason.
pub type StockFirst = Box<dyn FnMut(&str) + Send>;

/// A setup that failed on the card itself, not on something around it.
enum SetupFault {
    /// The device was lost, or the card (or the worker) stopped answering.
    Ended(Outcome),
    /// The setup's own work came out different twice: wrong results.
    Wrong(String),
}

/// The PCI address of DRM card `name` (`card1`), from sysfs: a wedged-device
/// event names only the card.
#[cfg(target_os = "linux")]
fn drm_pci(name: &str) -> Option<PciAddr> {
    if !name.strip_prefix("card").is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())) {
        return None;
    }
    let dev = std::fs::read_link(format!("/sys/class/drm/{name}/device")).ok()?;
    PciAddr::parse(dev.file_name()?.to_str()?)
}

#[cfg(not(target_os = "linux"))]
fn drm_pci(_name: &str) -> Option<PciAddr> {
    None
}

/// Whose event `e` is to a run on `card` ([`LogEvent::concerns`]).
pub fn whose(e: &LogEvent, card: &Card) -> Concern {
    match (e, card.identity.pci) {
        // A wedged DRM device names its card: the address is in sysfs.
        (LogEvent::DrmWedged { card, .. }, Some(mine)) => match drm_pci(card) {
            Some(at) if !at.same(&mine) => Concern::AnotherCard,
            _ => Concern::Card,
        },
        (_, pci) => e.concerns(card.vendor, pci),
    }
}

/// Looks at every reading of a step, with the step's pattern: why the step
/// must stop now, if it must. The automatic tuning holds the readings against
/// the voltage the card used at stock (`candela_gpu::guard::VoltWatch`), and
/// puts stock back itself before it answers.
pub type Watch = Box<dyn FnMut(StepKind, &Sample) -> Option<String> + Send>;

/// Why a step ends early, as seen from this side.
enum Cut {
    Stopped,
    TooHot(String),
    CardChanged(String),
    /// The watch of the readings ([`Watch`]).
    Guard(String),
    /// A pin of the power plug ([`super::pins`]).
    Pins(String),
    /// A heat soak whose temperature stopped rising: done.
    Settled,
    /// The step counted a wrong result: it fails, and stops here.
    Wrong,
    /// The logs named a fault of this card: the step fails, and stops here.
    Fault,
}

impl Runner<'_> {
    fn save(&mut self) {
        if let Err(e) = self.store.save_run(&self.s.gpu_test, &self.run) {
            tracing::warn!("GPU test {}: the journal couldn't be written: {e}", self.run.id);
        }
    }

    fn live(&self, f: impl FnOnce(&mut Live)) {
        let mut l = lock(&self.live);
        l.run_elapsed_s = self.t0.elapsed().as_secs_f64();
        f(&mut l);
    }

    /// Reads the pins and holds them against what the plug takes; the highest
    /// current of a pin of this card's own plug.
    fn look_at_pins(&mut self) -> Option<f64> {
        let t = self.t0.elapsed().as_secs_f64();
        let read = self.load.pins(self.s, &self.plugs);
        let (highest, stop) = self.plugs.look(t, &read);
        // The first one counts; the load is over once the run ended.
        if let Some(why) = stop.filter(|_| self.run.ended_ms.is_none() && self.pin_stop.is_none()) {
            tracing::warn!("GPU test {} on {}: stopping: {why}", self.run.id, self.run.card_name);
            if let Some(f) = self.stock_first.as_mut() {
                f(&why);
            }
            self.run.why = Some(Why { code: Why::PIN_CURRENT.into(), text: why.clone() });
            self.pin_stop = Some(why);
        }
        highest
    }

    fn sample(&mut self) -> Option<Sample> {
        let pin_a = self.look_at_pins();
        let mut r = self.load.reading(self.s, &self.card)?;
        r.pin_a = pin_a.or(r.pin_a);
        let t = self.t0.elapsed().as_secs_f64();
        lock(&self.log).add(&r, self.kind);
        self.samples.push(r);
        self.live(|l| l.add(t, r));
        Some(r)
    }

    /// The whole run of a test: every step in turn.
    pub fn go(&mut self) {
        self.save();
        let ready = self.setup();
        if let Err(why) = &ready {
            self.not_run(why);
        } else {
            for i in 0..self.run.steps.len() {
                if self.stop.load(Ordering::Relaxed) {
                    break;
                }
                let state = self.step(i);
                self.live(|l| l.steps = step_views(&self.run));
                // The run stops at the first step that failed (description 7.1)
                // or couldn't go on (too hot, the card changed, the load ended).
                if matches!(state, State::Fail | State::NoVerdict) {
                    break;
                }
            }
        }
        self.end_run(ready.is_ok(), None);
    }

    /// Every step left closes without a verdict: the load couldn't start.
    /// When the setup failed on the card itself (the device lost, a hang,
    /// results that didn't repeat), the first step fails instead and the rest
    /// don't run, as after a failed step.
    pub fn not_run(&mut self, why: &str) {
        if let Some(f) = self.setup_fault.take()
            && self.fail_setup(f)
        {
            return;
        }
        for i in 0..self.run.steps.len() {
            if self.run.steps[i].state == State::Waiting {
                self.run.close_step(i, &Outcome::NotRun(why.to_string()), now_ms());
            }
        }
    }

    /// The first step that hasn't run takes the setup's failure; false when
    /// there is none (the automatic tuning adds its steps later).
    fn fail_setup(&mut self, f: SetupFault) -> bool {
        let outcome = match f {
            SetupFault::Ended(o) => o,
            SetupFault::Wrong(why) => {
                if let Some(st) = self.run.steps.iter_mut().find(|s| s.state == State::Waiting) {
                    st.errors.reference = 1;
                    st.errors.first = Some(why.clone());
                }
                Outcome::NotRun(why)
            }
        };
        self.run.fail_setup(&outcome, now_ms())
    }

    /// How the last step ended: after a lost device or a hang
    /// ([`Outcome::DeviceLost`], [`Outcome::Hang`]) the load is gone, whatever
    /// the step had counted before. For the automatic tuning: a step that
    /// counted wrong results and then lost the card reads as wrong results in
    /// the record, and no further step can run.
    pub fn last_outcome(&self) -> Option<&Outcome> {
        self.last.as_ref()
    }

    /// Whether the steps that work with `work` really do on this card.
    pub fn runs(&self, work: Work) -> bool {
        !self.cannot.contains(&work)
    }

    /// The record as it stands.
    pub fn record(&self) -> &RunRecord {
        &self.run
    }

    /// The user (or the service's end) asked the run to stop.
    pub fn stop_asked(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// A note in the record, saved with it.
    pub fn note(&mut self, text: String) {
        self.run.notes.push(text);
        self.save();
    }

    /// The automatic tuning's part of the live view.
    pub fn set_tune(&self, v: serde_json::Value) {
        self.live(|l| l.tune = Some(v));
    }

    /// Whether the last step failed on a driver fault the crash watcher saw
    /// before it started, between it and the step before.
    pub fn fault_before(&self) -> bool {
        self.fault_before
    }

    /// Other values are on the card from now on, for the page's graph. A run
    /// that never says so has one group: what is on the card at its first step.
    pub fn begin_group(&self, kind: GroupKind, text: String) {
        lock(&self.log).begin(kind, text);
    }

    /// How the values on the card went.
    pub fn end_group(&self, state: GroupState) {
        lock(&self.log).end(state);
    }

    /// `f` puts stock back when a pin of the power plug ends the run: at once,
    /// before the load stops.
    pub fn set_stock_first(&mut self, f: Option<StockFirst>) {
        self.stock_first = f;
    }

    /// From now on every reading of a step goes through `watch` too.
    pub fn set_watch(&mut self, watch: Option<Watch>) {
        self.watch = watch;
    }

    /// Whether `r` is a reading the watch and the coverage haven't had: a sample
    /// taken before the driver was read again has the moment of the one before,
    /// and counts once.
    fn new_reading(&mut self, r: &Sample) -> bool {
        let new = self.counted != Some(r.at_ms);
        self.counted = Some(r.at_ms);
        new
    }

    /// The PC went to sleep since the run started (announced, or noticed at
    /// the wake).
    fn slept(&self) -> bool {
        crate::session_events::asleep(self.s) || crate::session_events::sleeps(self.s) != self.sleeps
    }

    /// A reading through the watch: why the step must stop, if it must.
    fn watched(&mut self, kind: StepKind, r: &Sample) -> Option<String> {
        self.watch.as_mut().and_then(|w| w(kind, r))
    }

    /// Adds a step at the end; its index.
    pub fn push_step(&mut self, kind: StepKind, seconds: u32, label: Option<String>) -> usize {
        let mut st = StepRecord::new(kind, seconds);
        st.label = label;
        self.run.steps.push(st);
        self.save();
        self.live(|l| {
            l.steps = step_views(&self.run);
            l.total_s += seconds;
        });
        self.run.steps.len() - 1
    }

    /// The end of a run: the load ends, the verdict (the run's own, or the one
    /// given), the card watched while it cools when a load ran.
    pub fn end_run(&mut self, loaded: bool, verdict: Option<(State, String)>) {
        self.load.end("the run ended");
        // A setup that failed on the card and that no step took yet: the first
        // step left fails, or the run itself where it has none.
        let setup_failed = match self.setup_fault.take() {
            Some(SetupFault::Ended(o)) => {
                let why = match &o {
                    Outcome::DeviceLost(w) => format!("the device was lost: {w}"),
                    Outcome::Hang(w) => format!("the card stopped answering: {w}"),
                    _ => "the load's setup failed on the card".into(),
                };
                (!self.fail_setup(SetupFault::Ended(o))).then_some(why)
            }
            Some(SetupFault::Wrong(w)) => (!self.fail_setup(SetupFault::Wrong(w.clone()))).then_some(w),
            None => None,
        };
        self.run.preparing = false;
        self.run.finish(now_ms());
        if let Some(why) = setup_failed {
            self.run.state = State::Fail;
            self.run.reason = Some(why);
        }
        if let Some((state, why)) = verdict {
            self.run.state = state;
            self.run.reason = Some(why);
        }
        self.end_group(match self.run.state {
            State::Pass => GroupState::Held,
            State::Fail => GroupState::Failed,
            _ => GroupState::Stopped,
        });
        self.save();
        let result = match self.run.state {
            State::Pass => self.run.reason.clone().unwrap_or_else(|| "passed".to_string()),
            _ => self.run.reason.clone().unwrap_or_default(),
        };
        self.live(|l| {
            l.steps = step_views(&self.run);
            l.result = Some(result);
            l.why = self.run.why.clone();
            l.phase = "done".into();
        });
        // A load ran: the card is watched while it cools (a stop skips this).
        if loaded {
            self.cool_down();
        }
        self.live(|l| l.state = "done");
        tracing::info!(
            "GPU test {} on {}: {:?} {}",
            self.run.id,
            self.run.card_name,
            self.run.state,
            self.run.reason.as_deref().unwrap_or("")
        );
    }

    /// Starts the load: Ready, or why not. The journal says the setup runs
    /// before it starts (it loads the card too), so a PC that goes down
    /// meanwhile is found at the next start. A setup that fails on the card
    /// itself is kept for the run's verdict ([`Runner::not_run`],
    /// [`Runner::end_run`]): it fails, where anything else gives no verdict.
    pub fn setup(&mut self) -> Result<(), String> {
        self.run.preparing = true;
        self.save();
        let went = self.start_load().and_then(|()| self.choose_mix());
        if self.run.preparing {
            self.run.preparing = false;
            self.save();
        }
        went.map_err(|(fault, why)| {
            self.setup_fault = fault;
            why
        })
    }

    /// A lost device: tuned values on the card go back to stock (not while a
    /// search holds it: it does so itself).
    fn lost(&self, message: &str) {
        crate::gpu::stock_back::seen(
            self.s,
            Some(&self.card.id),
            crate::gpu::stock_back::Event::DeviceLost(format!("the stability test lost the card: {message}")),
        );
    }

    /// A step's failure as the load reports it.
    fn failure(&self, kind: FailKind, message: String) -> Outcome {
        match kind {
            FailKind::DeviceLost => {
                self.lost(&message);
                Outcome::DeviceLost(message)
            }
            FailKind::Hang => Outcome::Hang(message),
            FailKind::Setup | FailKind::Refused | FailKind::WrongResults => Outcome::NotRun(message),
        }
    }

    fn start_load(&mut self) -> Result<(), (Option<SetupFault>, String)> {
        let cmd = Command::Start {
            card: self.card.identity.clone(),
            cpu: false,
            seed: self.run.seed,
            small: false,
            inject_flip: false,
        };
        self.load.send(&cmd).map_err(|e| (None, e))?;
        self.live(|l| l.phase = "preparing the load".into());
        let until = Instant::now() + SETUP_TIME;
        let sample_every = self.load.sample_every();
        // None: the first sample is due at once (`Instant` can't go back before the
        // PC's start, so it isn't set that far back).
        let mut last_sample: Option<Instant> = None;
        loop {
            if self.stop.load(Ordering::Relaxed) {
                return Err((None, "stopped".into()));
            }
            if last_sample.is_none_or(|t| t.elapsed() >= sample_every) {
                last_sample = Some(Instant::now());
                self.sample();
            }
            if let Some(why) = &self.pin_stop {
                return Err((None, why.clone()));
            }
            match self.load.next(Duration::from_millis(100)) {
                Next::Event(Event::Ready { device, matched, setup }) => {
                    self.ready(device, matched, &setup);
                    return Ok(());
                }
                Next::Event(Event::Failed { kind, message }) => return Err(self.setup_failed(kind, message)),
                Next::Event(_) | Next::Quiet => {}
                // The worker says why when it can't start (no Vulkan, no such
                // device); one that ends without a word went down with the load.
                Next::Gone(why) => return Err(setup_gone(why)),
            }
            if Instant::now() > until {
                self.load.kill();
                let text = format!("the load wasn't set up within {} s", SETUP_TIME.as_secs());
                return Err((Some(SetupFault::Ended(Outcome::Hang(text.clone()))), text));
            }
        }
    }

    /// A failure the load reports while it is set up, in the step's words and
    /// the run's.
    fn setup_failed(&self, kind: FailKind, message: String) -> (Option<SetupFault>, String) {
        let during = format!("while the load was set up: {message}");
        let ended = |o: Outcome, text: String| (Some(SetupFault::Ended(o)), text);
        match kind {
            FailKind::Refused => (None, format!("the card was refused: {message}")),
            FailKind::Setup => (None, format!("the load couldn't start: {message}")),
            FailKind::DeviceLost => {
                self.lost(&message);
                ended(Outcome::DeviceLost(during), format!("the device was lost while the load was set up: {message}"))
            }
            FailKind::Hang => ended(Outcome::Hang(during), format!("the card stopped answering while the load was set up: {message}")),
            FailKind::WrongResults => (Some(SetupFault::Wrong(message.clone())), format!("wrong results while the load was set up: {message}")),
        }
    }

    /// The full-power load on this card: a moment of each mix, and the one it
    /// ran at its limit with at the highest clock from then on
    /// ([`power::choose`]). Part of the setup: what goes wrong here went wrong
    /// there. Nothing to do for a run without a full-power step.
    fn choose_mix(&mut self) -> Result<(), (Option<SetupFault>, String)> {
        let wanted = self.run.tuning.is_some() || self.run.steps.iter().any(|s| s.kind.full_power());
        if self.mixes < 2 || !wanted {
            return Ok(());
        }
        self.live(|l| l.phase = "finding this card's full power".into());
        let mut tried = Vec::new();
        for mix in 0..self.mixes {
            let (power, clock) = self.try_mix(mix)?;
            tried.push((mix, power, clock));
        }
        let best = power::choose(&tried);
        let mix = best.unwrap_or(power::UNREAD).min(self.mixes - 1);
        self.load.send(&Command::Mix { mix }).map_err(|e| (None, e))?;
        let read: Vec<String> = tried
            .iter()
            .map(|(_, w, c)| match (w, c) {
                (Some(w), Some(c)) => format!("{w:.0} W at {c:.0} MHz"),
                (Some(w), None) => format!("{w:.0} W"),
                _ => "no power reading".into(),
            })
            .collect();
        self.run.notes.push(format!("Full power: mix {} of {} ({})", mix + 1, self.mixes, read.join(", ")));
        Ok(())
    }

    /// One mix for [`MIX_SECONDS`]: its mean power and clock, as read.
    fn try_mix(&mut self, mix: usize) -> Result<MixRead, (Option<SetupFault>, String)> {
        self.load.send(&Command::Mix { mix }).map_err(|e| (None, e))?;
        self.load.send(&Command::Step { index: 0, kind: StepKind::Power, seconds: MIX_SECONDS }).map_err(|e| (None, e))?;
        let (from, sample_every) = (Instant::now(), self.load.sample_every());
        let (mut last_sample, mut last_word) = (Instant::now(), Instant::now());
        let mut taken: Vec<Sample> = Vec::new();
        loop {
            match self.load.next(Duration::from_millis(100)) {
                Next::Event(Event::StepDone { errors, .. }) => {
                    if errors.any() {
                        return Err(self.setup_failed(FailKind::WrongResults, journal::errors_text(&errors)));
                    }
                    let mean = |f: fn(&Sample) -> Option<f64>| {
                        let v: Vec<f64> = taken.iter().filter_map(f).collect();
                        (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
                    };
                    return Ok((mean(|r| r.power_w), mean(|r| r.clock_mhz)));
                }
                Next::Event(Event::StepFailed { kind, message, .. } | Event::Failed { kind, message }) => return Err(self.setup_failed(kind, message)),
                Next::Event(_) => last_word = Instant::now(),
                Next::Quiet => {}
                Next::Gone(why) => return Err(setup_gone(why)),
            }
            if last_sample.elapsed() >= sample_every {
                last_sample = Instant::now();
                if let Some(r) = self.sample() {
                    if let Some(why) = cards::too_hot(&r, &self.limits) {
                        return Err((None, format!("too hot: {why}")));
                    }
                    if from.elapsed() >= MIX_SETTLE {
                        taken.push(r);
                    }
                }
            }
            if let Some(why) = &self.pin_stop {
                return Err((None, why.clone()));
            }
            if self.stop.load(Ordering::Relaxed) {
                return Err((None, "stopped".into()));
            }
            if last_word.elapsed() >= WATCHDOG {
                self.load.kill();
                return Err(setup_gone(format!("the test process didn't answer for {} s", WATCHDOG.as_secs())));
            }
        }
    }

    fn ready(&mut self, device: VkDevice, matched: Matched, setup: &Setup) {
        self.run.notes.push(format!(
            "Load: {} jobs of {} steps per dispatch, {} ms each ({} ms while reading memory); {} MiB of memory checked",
            setup.capacity, setup.iters, setup.full_ms, setup.gather_ms, setup.memory_mib
        ));
        for (work, done) in [(Work::Scene, &setup.scene), (Work::Rays, &setup.rays)] {
            let what = if work == Work::Scene { "triangles per scene" } else { "rays per pixel" };
            self.run.notes.push(match (done, setup.missing(work)) {
                (Some(f), _) => format!(
                    "{}: {}×{} pixels, {} {what}, {} ms a frame; {} pictures repeated bit for bit at the start and are the references",
                    work.name(),
                    f.width,
                    f.height,
                    f.detail,
                    f.frame_ms,
                    f.references
                ),
                (None, why) => format!("{}: not on this card ({}); those steps run the compute load", work.name(), why.unwrap_or_default()),
            });
        }
        self.mixes = setup.power.len();
        self.cannot = [Work::Scene, Work::Rays].into_iter().filter(|w| setup.missing(*w).is_some()).collect();
        if let Some(why) = &setup.power_note {
            self.run.notes.push(format!("Full power: {why}; those steps run the ordinary full load"));
        }
        self.live(|l| {
            l.device = Some(device.name.clone());
            l.matched = Some(matched);
        });
        self.run.device = Some(device);
        self.run.matched = Some(matched);
        self.save();
    }

    /// Events the crash watcher saw since the last look: this card's and its
    /// driver's go to the step (a fault among them fails it), another card's
    /// are left out, and those tied to no card (a hardware error of some
    /// device, another driver's live dump) are kept with the step and named in
    /// the run's notes, without a say in the verdict ([`LogEvent::concerns`]).
    fn take_events(&mut self, i: usize) {
        let all: Vec<LogEvent> = lock(&self.s.gpu_test.step_events).drain(..).collect();
        for e in all {
            match whose(&e, &self.card) {
                Concern::Card => self.run.steps[i].events.push(e),
                Concern::AnotherCard => {}
                Concern::Untied => {
                    let kept = self.run.steps[i].other_events.len();
                    if kept < OTHER_NOTES {
                        self.run.notes.push(format!(
                            "During {} the logs also named: {}. It isn't tied to this card, so it doesn't count against it.",
                            self.run.steps[i].kind.name(),
                            e.summary()
                        ));
                    }
                    if kept < OTHER_EVENTS {
                        self.run.steps[i].other_events.push(e);
                    }
                }
            }
        }
    }

    /// Runs step `i` to its end; its verdict. Its end is kept for
    /// [`Runner::last_outcome`].
    pub fn step(&mut self, i: usize) -> State {
        let name = self.run.steps[i].kind.name();
        self.log_board_sensors(&format!("before '{name}'"));
        let began = Instant::now();
        self.kind = Some(self.run.steps[i].kind);
        if lock(&self.log).is_empty() {
            let (kind, text) = self.on_card();
            self.begin_group(kind, text);
        }
        let (state, outcome) = self.run_step(i);
        self.log_board_sensors(&format!("after '{name}' ({} s)", began.elapsed().as_secs()));
        self.last = Some(outcome);
        self.kind = None;
        state
    }

    fn log_board_sensors(&self, when: &str) {
        if let Some(p) = self.card.identity.pci {
            crate::gpu_sensors::log_board_sensors(self.s, p.bus, p.device, p.function.unwrap_or(0), when);
        }
    }

    /// What is on the card, for the graph: stock, or the values it has.
    fn on_card(&self) -> (GroupKind, String) {
        let listing = self.s.gpu.list(crate::gpu::context(self.s));
        samples::on_card(&listing.gpus.iter().find(|g| g.id == self.card.id).map(crate::gpu_bench::moved).unwrap_or_default())
    }

    fn run_step(&mut self, i: usize) -> (State, Outcome) {
        self.fault_before = false;
        let (kind, seconds) = (self.run.steps[i].kind, self.run.steps[i].seconds);
        let first = self.sample();
        if self.slept() {
            self.run.open_step(i, now_ms(), first);
            return self.close(i, Outcome::NotRun(SLEPT.into()));
        }
        if let Some(why) = first.as_ref().and_then(|r| cards::too_hot(r, &self.limits)) {
            self.run.open_step(i, now_ms(), first);
            return self.close(i, Outcome::TooHot(why));
        }
        if let Some(why) = self.pin_stop.clone() {
            self.run.open_step(i, now_ms(), first);
            return self.close(i, Outcome::PinCurrent(why));
        }
        let first_new = first.as_ref().is_some_and(|r| self.new_reading(r));
        if let Some(why) = first.filter(|_| first_new).and_then(|r| self.watched(kind, &r)) {
            self.run.open_step(i, now_ms(), first);
            return self.close(i, Outcome::Guard(why));
        }
        // The journal first: a crash from here on leaves this step open, which
        // the next start counts as unstable (description 7.3).
        self.run.open_step(i, now_ms(), first);
        if let Some(r) = first.filter(|_| first_new) {
            self.run.steps[i].coverage.add(&r);
        }
        // Events that came in since the step before go to this one; a driver
        // fault among them fails it before its load starts.
        self.take_events(i);
        if self.run.steps[i].events.iter().any(LogEvent::is_fault) {
            self.fault_before = true;
            return self.close(i, Outcome::NotRun("a driver fault came in before the step".into()));
        }
        self.save();
        let step_t0 = Instant::now();
        self.live(|l| {
            l.state = "running";
            l.step = Some(i);
            l.steps = step_views(&self.run);
            l.phase = "starting".into();
            l.step_elapsed_s = 0.0;
        });
        if let Err(e) = self.load.send(&Command::Step { index: i, kind, seconds }) {
            return self.close(i, Outcome::NotRun(e));
        }
        let limits = self.limits;
        let sample_every = self.load.sample_every();
        let watchdog = self.load.watchdog();
        // A wait for the load that took this long: this thread stood still too.
        let stood_still = watchdog / 4;
        let mut last_sample = Instant::now();
        let mut last_word = Instant::now();
        let mut last_name_check = Instant::now();
        let mut missing = 0;
        let mut counted = 0u64;
        let mut cut: Option<Cut> = None;
        let mut stop_sent = false;
        let mut taken: Vec<(f64, Sample)> = first.into_iter().map(|r| (0.0, r)).collect();
        let mut rates: Option<(f64, Option<f64>)> = None;
        let outcome = loop {
            let mut ended: Option<Outcome> = None;
            let waited = Instant::now();
            let next = self.load.next(Duration::from_millis(100));
            // Not the load's silence: the PC slept, or stood still as a whole.
            // The watchdog counts from now, while a wake's notice comes in.
            if waited.elapsed() >= stood_still {
                last_word = Instant::now();
            }
            match next {
                Next::Event(Event::Tick { phase, dispatches, errors, trace, .. }) => {
                    last_word = Instant::now();
                    counted = self.count_errors(i, &errors, counted);
                    // Kept as they come: a step that never reports its end (a
                    // hang) still has what it counted.
                    self.run.steps[i].errors = errors;
                    // The first wrong result ends the step.
                    if counted > 0 && cut.is_none() {
                        cut = Some(Cut::Wrong);
                    }
                    let el = step_t0.elapsed().as_secs_f64();
                    self.live(|l| {
                        l.phase = phase;
                        l.dispatches = dispatches;
                        l.step_elapsed_s = el;
                        push_busy(l, &trace);
                    });
                }
                Next::Event(Event::StepDone { errors, dispatches, busy_pct, stopped, work_per_s, mem_gbps, work, frames, note, .. }) => {
                    rates = Some((work_per_s, mem_gbps));
                    self.count_errors(i, &errors, counted);
                    let st = &mut self.run.steps[i];
                    st.errors = errors;
                    st.dispatches = dispatches;
                    st.busy_pct = Some(busy_pct);
                    st.work = work;
                    st.frames = frames;
                    st.note = note;
                    let stopping = matches!(cut, Some(Cut::Stopped | Cut::Guard(_) | Cut::Pins(_)));
                    let mut end = match cut.take() {
                        Some(Cut::Stopped) => Outcome::Stopped,
                        Some(Cut::TooHot(w)) => Outcome::TooHot(w),
                        Some(Cut::CardChanged(w)) => Outcome::CardChanged(w),
                        Some(Cut::Guard(w)) => Outcome::Guard(w),
                        Some(Cut::Pins(w)) => Outcome::PinCurrent(w),
                        // The errors and the fault are in the record: they
                        // fail the step whatever its end is called.
                        Some(Cut::Settled | Cut::Wrong | Cut::Fault) => Outcome::Done,
                        None if stopped => Outcome::Stopped,
                        None => Outcome::Done,
                    };
                    // A failure that follows the step's end at once is this
                    // step's (a load that sends the two apart); so is the
                    // load ending by itself, unless the step was being stopped.
                    match self.load.next(AFTER_DONE) {
                        Next::Event(Event::Failed { kind, message }) => end = self.failure(kind, message),
                        Next::Gone(why) if !stopping => end = Outcome::Hang(why),
                        _ => {}
                    }
                    ended = Some(end);
                }
                Next::Event(Event::StepFailed { kind: failed, message, errors, dispatches, busy_pct, work, frames, note, .. }) => {
                    self.count_errors(i, &errors, counted);
                    let st = &mut self.run.steps[i];
                    st.errors = errors;
                    st.dispatches = dispatches;
                    st.busy_pct = Some(busy_pct);
                    st.work = work;
                    st.frames = frames;
                    st.note = note;
                    ended = Some(self.failure(failed, message));
                }
                Next::Event(Event::Failed { kind, message }) => {
                    ended = Some(self.failure(kind, message));
                }
                Next::Event(_) => last_word = Instant::now(),
                Next::Quiet => {}
                Next::Gone(why) => {
                    ended = Some(match cut.take() {
                        // Ended while it was being stopped: no verdict on the card.
                        Some(Cut::Stopped) => Outcome::Stopped,
                        Some(Cut::Guard(w)) => Outcome::Guard(w),
                        Some(Cut::Pins(w)) => Outcome::PinCurrent(w),
                        _ => Outcome::Hang(why),
                    });
                }
            }
            // A step the PC slept in has no verdict, however it ended: its
            // time ran on while nothing ran, and a hang is the sleep's.
            if self.slept() {
                if ended.is_none() {
                    let _ = self.load.send(&Command::Stop);
                }
                break Outcome::NotRun(SLEPT.into());
            }
            if let Some(o) = ended {
                break o;
            }
            if last_sample.elapsed() >= sample_every {
                last_sample = Instant::now();
                match self.sample() {
                    Some(r) => {
                        missing = 0;
                        taken.push((step_t0.elapsed().as_secs_f64(), r));
                        let new = self.new_reading(&r);
                        let st = &mut self.run.steps[i];
                        if new {
                            st.coverage.add(&r);
                        }
                        st.max_temp_c = max_opt(st.max_temp_c, r.temp_c);
                        st.max_power_w = max_opt(st.max_power_w, r.power_w);
                        if cut.is_none()
                            && let Some(why) = cards::too_hot(&r, &limits)
                        {
                            cut = Some(Cut::TooHot(why));
                        }
                        if cut.is_none()
                            && new
                            && let Some(why) = self.watched(kind, &r)
                        {
                            cut = Some(Cut::Guard(why));
                        }
                        if cut.is_none() && kind == StepKind::HeatSoak && heat_settled(&taken) {
                            cut = Some(Cut::Settled);
                        }
                        self.show_coverage();
                    }
                    None => missing += 1,
                }
                self.take_events(i);
                // A fault of this card in the logs ends the step.
                if cut.is_none() && self.run.steps[i].events.iter().any(LogEvent::is_fault) {
                    cut = Some(Cut::Fault);
                }
            }
            if cut.is_none()
                && let Some(why) = &self.pin_stop
            {
                cut = Some(Cut::Pins(why.clone()));
            }
            if cut.is_none() && missing >= 6 {
                cut = Some(Cut::CardChanged("the card is no longer listed".into()));
            }
            if cut.is_none() && last_name_check.elapsed() >= Duration::from_secs(2) {
                last_name_check = Instant::now();
                match cards::listed_name(self.s, &self.card) {
                    Some(n) if n != self.card.name => {
                        cut = Some(Cut::CardChanged(format!("another card ({n}) is listed in its place")));
                    }
                    _ => {}
                }
            }
            if cut.is_none() && self.stop.load(Ordering::Relaxed) {
                cut = Some(Cut::Stopped);
                self.live(|l| l.stopping = true);
            }
            if cut.is_some() && !stop_sent {
                stop_sent = true;
                let _ = self.load.send(&Command::Stop);
            }
            if last_word.elapsed() >= watchdog {
                self.load.kill();
                break Outcome::Hang(format!(
                    "the test process didn't answer for {} s",
                    WATCHDOG.as_secs()
                ));
            }
        };
        self.take_events(i);
        if let Some((work_per_s, mem_gbps)) = rates {
            self.run.steps[i].measured = Some(averages(&taken, work_per_s, mem_gbps));
        }
        self.close(i, outcome)
    }

    /// New errors since the last count go to the bin of the latest reading.
    fn count_errors(&mut self, i: usize, errors: &Errors, counted: u64) -> u64 {
        let n = errors.count();
        if n > counted {
            self.run.steps[i].coverage.add_errors(n - counted);
            self.show_coverage();
        }
        let total: u64 = self.run.steps.iter().map(|s| s.errors.count()).sum::<u64>() - self.run.steps[i].errors.count() + n;
        let text = (total > 0).then(|| journal::errors_text(errors));
        self.live(|l| {
            l.errors = total;
            if text.is_some() {
                l.errors_text = text;
            }
        });
        n.max(counted)
    }

    /// The run's coverage so far into the live view.
    fn show_coverage(&self) {
        let cells = self.run.coverage().to_list();
        self.live(|l| l.coverage = cells);
    }

    fn close(&mut self, i: usize, outcome: Outcome) -> (State, Outcome) {
        let state = self.run.close_step(i, &outcome, now_ms());
        self.save();
        self.live(|l| l.steps = step_views(&self.run));
        (state, outcome)
    }

    fn cool_down(&mut self) {
        self.live(|l| {
            l.state = "cooling";
            l.phase = "cooling down".into();
            l.step = None;
        });
        let until = Instant::now() + COOL_DOWN;
        while Instant::now() < until && !self.stop.load(Ordering::Relaxed) {
            self.sample();
            std::thread::sleep(SAMPLE_EVERY);
        }
    }
}

/// A step's averages from its readings after the first [`SETTLE_S`] seconds
/// (all of them when the step was shorter).
pub(super) fn averages(taken: &[(f64, Sample)], work_per_s: f64, mem_gbps: Option<f64>) -> Measured {
    let settled: Vec<&Sample> = taken.iter().filter(|(t, _)| *t >= SETTLE_S).map(|(_, r)| r).collect();
    let pick: Vec<&Sample> = if settled.is_empty() { taken.iter().map(|(_, r)| r).collect() } else { settled };
    let mean = |f: fn(&Sample) -> Option<f64>| {
        let v: Vec<f64> = pick.iter().filter_map(|r| f(r)).collect();
        (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
    };
    Measured {
        work_per_s,
        mem_gbps,
        power_w: mean(|r| r.power_w),
        clock_mhz: mean(|r| r.clock_mhz),
        voltage_mv: mean(|r| r.voltage_mv),
        power_limit_w: pick.iter().rev().find_map(|r| r.power_limit_w),
        limited: {
            let v: Vec<bool> = pick.iter().filter_map(|r| r.limited()).collect();
            (!v.is_empty()).then(|| v.iter().filter(|x| **x).count() * 2 > v.len())
        },
    }
}

/// The load ended by itself while it was set up.
fn setup_gone(why: String) -> (Option<SetupFault>, String) {
    (Some(SetupFault::Ended(Outcome::Hang(format!("while the load was set up: {why}")))), format!("the load ended while it was set up: {why}"))
}

fn max_opt(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.max(y)),
        (x, y) => x.or(y),
    }
}

/// The worker's 100 ms busy shares into the live trace.
fn push_busy(l: &mut Live, trace: &[u8]) {
    l.busy.extend(trace.iter().copied());
    let keep = (TRACE_SECONDS * 10.0) as usize;
    let over = l.busy.len().saturating_sub(keep);
    l.busy.drain(..over);
    l.busy_t = (l.run_elapsed_s - l.busy.len() as f64 / 10.0).max(0.0);
}

/// Stops the running test, if any, and waits for it to end.
pub fn stop(svc: &GpuTestService) -> bool {
    let handle = lock(&svc.run).as_ref().map(|h| {
        h.stop.store(true, Ordering::Relaxed);
        lock(&h.live).stopping = true;
    });
    handle.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_ids_are_times() {
        assert_eq!(run_id(1_797_502_272_123), "20261217-101112-123");
    }

    #[test]
    fn a_heat_soak_settles_when_the_temperature_stops_rising() {
        let at = |t: f64, temp: Option<f64>| (t, Sample { temp_c: temp, ..Sample::default() });
        // Rising 0.1 °C a second: not settled; flat after a rise: settled, but
        // not before the shortest soak.
        let rising: Vec<_> = (0..400).map(|k| at(f64::from(k) * 0.5, Some(40.0 + f64::from(k) * 0.05))).collect();
        assert!(!heat_settled(&rising));
        let flat: Vec<_> = (0..600).map(|k| at(f64::from(k) * 0.5, Some((40.0 + f64::from(k) * 0.05).min(55.0)))).collect();
        assert!(heat_settled(&flat));
        assert!(!heat_settled(&flat[..150]), "settled before the shortest soak");
        // No temperatures: it runs its time.
        let blind: Vec<_> = (0..400).map(|k| at(f64::from(k) * 0.5, None)).collect();
        assert!(!heat_settled(&blind));
        assert!(!heat_settled(&[]));
    }
}
