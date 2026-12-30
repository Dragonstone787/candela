//! The service's side: one process for every NVIDIA card, started when a card's port
//! is first used, replaced after a number of calls or when it hangs or dies.
//!
//! What a caller can count on:
//! - A sequence goes over whole, and once. It is never sent a second time, so it is
//!   either reported done or failed.
//! - An answer or an error comes within [`Limits::answer`].
//! - After a process was ended in the middle of a request, nothing more goes to the
//!   card until Windows says that process is gone. A process whose call hangs in the
//!   driver isn't gone before the call is, and a write that still went through then
//!   would land behind the register address of the next sequence.

use super::protocol::{Answer, Card, Failure, Hello, Request, line};
use crate::bus::{Op, Reply};
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// How long things may take, and how much one process does.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// From asking to the answer, with the wait for another caller's sequence or for
    /// a process that is still starting. Below [`crate::bus::DEFAULT_TIMEOUT`], so
    /// the bus's own deadline, after which it has to be opened afresh, isn't missed.
    pub answer: Duration,
    /// From starting a process to its hello (the driver's library loads meanwhile).
    pub start: Duration,
    /// Calls into the driver one process makes. Then a fresh one takes over.
    pub calls: u64,
}

/// The pause after a process that was to take over failed.
const NEXT_PAUSE: Duration = Duration::from_secs(60);

/// A started process, as far as the client deals with it.
pub trait Process: Send {
    fn id(&self) -> u32;
    /// Ends it at once.
    fn kill(&mut self);
    /// Whether it is gone, with every call it had with the driver.
    fn gone(&mut self) -> bool;
}

/// What starting a process gives: itself and its two pipes.
pub struct Started {
    pub process: Box<dyn Process>,
    pub to: Box<dyn Write + Send>,
    pub from: Box<dyn Read + Send>,
}

/// Starts a process. `Err`: why not, for the user.
pub type Launch = Arc<dyn Fn() -> Result<Started, String> + Send + Sync>;

/// What a process's thread ([`talk`]) tells.
enum Event {
    Started(Box<dyn Process>),
    Ready,
    Answer(Answer),
    /// It can't be started, ended, or said something nobody understands.
    Broken(String),
}

/// One process and the thread that writes to it and reads from it.
struct Helper {
    requests: mpsc::Sender<Vec<u8>>,
    events: mpsc::Receiver<Event>,
    process: Option<Box<dyn Process>>,
    ready: bool,
    since: Instant,
    calls: u64,
}

/// How far a starting process is.
enum Readiness {
    Ready,
    NotYet,
    Broken(String),
}

impl Helper {
    fn start(launch: &Launch) -> Result<Self, String> {
        let (requests, take) = mpsc::channel();
        let (tell, events) = mpsc::channel();
        let launch = Arc::clone(launch);
        std::thread::Builder::new()
            .name("card-bus".into())
            .spawn(move || talk(&launch, &take, &tell))
            .map_err(|e| format!("its thread can't be started: {e}"))?;
        Ok(Self { requests, events, process: None, ready: false, since: Instant::now(), calls: 0 })
    }

    /// Takes in what the thread told, waiting until `until` for the hello.
    fn ready_by(&mut self, until: Instant) -> Readiness {
        while !self.ready {
            match self.events.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(Event::Started(process)) => self.process = Some(process),
                Ok(Event::Ready) => self.ready = true,
                Ok(Event::Broken(why)) => return Readiness::Broken(why),
                Ok(Event::Answer(_)) => return Readiness::Broken("it answered before it was asked".into()),
                Err(RecvTimeoutError::Timeout) => return Readiness::NotYet,
                Err(RecvTimeoutError::Disconnected) => return Readiness::Broken("its thread ended".into()),
            }
        }
        Readiness::Ready
    }

    /// Whether it ended while nobody asked it anything.
    fn ended(&mut self) -> bool {
        self.ready
            && (self.process.as_mut().is_some_and(|p| p.gone())
                || !matches!(self.events.try_recv(), Err(TryRecvError::Empty)))
    }

    /// Ends it. What is left of it, for as long as it isn't gone.
    fn kill(mut self) -> Option<Box<dyn Process>> {
        let mut process = self.process.take()?;
        process.kill();
        (!process.gone()).then_some(process)
    }

    fn id(&self) -> u32 {
        self.process.as_ref().map_or(0, |p| p.id())
    }
}

impl Drop for Helper {
    /// Nobody asks it anything any more: it needn't notice its closed pipe first.
    fn drop(&mut self) {
        if let Some(process) = &mut self.process {
            process.kill();
        }
    }
}

/// A process's thread: starts it, waits for its hello, then hands requests over one
/// by one. Its pipes close when this ends, and the process ends with them.
fn talk(launch: &Launch, requests: &mpsc::Receiver<Vec<u8>>, tell: &mpsc::Sender<Event>) {
    let broken = |why: String| {
        let _ = tell.send(Event::Broken(why));
    };
    let Started { process, mut to, from } = match launch() {
        Ok(started) => started,
        Err(why) => return broken(why),
    };
    if let Err(mpsc::SendError(Event::Started(mut process))) = tell.send(Event::Started(process)) {
        // Nobody waits for it any more.
        process.kill();
        return;
    }
    let mut from = BufReader::new(from);
    let mut next_line = || {
        let mut text = Vec::new();
        match from.read_until(b'\n', &mut text) {
            Ok(_) if text.ends_with(b"\n") => Ok(text),
            Ok(_) => Err("it ended".to_string()),
            Err(e) => Err(format!("it can't be read from: {e}")),
        }
    };
    let hello = next_line().and_then(|text| {
        serde_json::from_slice::<Hello>(&text).map_err(|_| "its first line isn't one of Candela's".to_string())?.check()
    });
    if let Err(why) = hello {
        return broken(why);
    }
    let _ = tell.send(Event::Ready);
    for request in requests {
        if let Err(e) = to.write_all(&request).and_then(|()| to.flush()) {
            return broken(format!("it takes nothing more: {e}"));
        }
        match next_line().and_then(|text| serde_json::from_slice::<Answer>(&text).map_err(|e| format!("its answer makes no sense: {e}"))) {
            Ok(answer) => {
                let _ = tell.send(Event::Answer(answer));
            }
            Err(why) => return broken(why),
        }
    }
}

/// What only the caller whose turn it is uses.
#[derive(Default)]
struct Slot {
    current: Option<Helper>,
    /// Started to take over from `current`, which goes on until it is ready.
    next: Option<Helper>,
    /// None is started to take over before this: the last one failed.
    next_not_before: Option<Instant>,
    /// Ended in the middle of a request, and not gone yet.
    dying: Option<Box<dyn Process>>,
    last_id: u64,
    /// Processes in a row that couldn't be started, hung or died, and the last one's
    /// reason; none is started before `not_before`.
    failures: u32,
    why: String,
    not_before: Option<Instant>,
}

/// Numbers for the problem report.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// The process id now; 0 without one.
    pub process: u32,
    /// Processes that worked so far.
    pub processes: u32,
    /// Those that couldn't be started, hung or died.
    pub failed: u32,
    /// Calls into the driver so far.
    pub calls: u64,
}

#[derive(Default)]
struct Counts {
    process: AtomicU32,
    processes: AtomicU32,
    failed: AtomicU32,
    calls: AtomicU64,
}

/// The process every NVIDIA card's port goes through.
pub struct Client {
    launch: Launch,
    limits: Limits,
    /// Empty while a caller has its turn.
    slot: Mutex<Option<Slot>>,
    free: Condvar,
    /// [`Client::end`] was called: nothing more is started.
    ended: AtomicBool,
    counts: Counts,
}

/// A caller's turn; ends when dropped.
struct Turn<'a> {
    client: &'a Client,
    slot: Slot,
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        *self.client.lock() = Some(std::mem::take(&mut self.slot));
        self.client.free.notify_one();
    }
}

impl Client {
    pub fn new(launch: Launch, limits: Limits) -> Self {
        Self { launch, limits, slot: Mutex::new(Some(Slot::default())), free: Condvar::new(), ended: AtomicBool::new(false), counts: Counts::default() }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Slot>> {
        self.slot.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The caller's turn, or `None` when another has it until `until`.
    fn turn(&self, until: Instant) -> Option<Turn<'_>> {
        let wait = until.saturating_duration_since(Instant::now());
        let (mut held, _) =
            self.free.wait_timeout_while(self.lock(), wait, |slot| slot.is_none()).unwrap_or_else(|e| e.into_inner());
        held.take().map(|slot| Turn { client: self, slot })
    }

    pub fn status(&self) -> Status {
        let c = &self.counts;
        Status {
            process: c.process.load(Ordering::Relaxed),
            processes: c.processes.load(Ordering::Relaxed),
            failed: c.failed.load(Ordering::Relaxed),
            calls: c.calls.load(Ordering::Relaxed),
        }
    }

    /// Starts the process if there is none, and waits for it: before a card is
    /// opened, so the first transaction's deadline doesn't have to cover it. A
    /// failure comes back with that transaction.
    pub fn warm_up(&self) {
        let until = Instant::now() + self.limits.start;
        if let Some(mut turn) = self.turn(until)
            && !self.ended.load(Ordering::Relaxed)
            && let Err(e) = self.working(&mut turn.slot, until)
        {
            tracing::debug!("card bus: {}", e.error());
        }
    }

    /// Ends the process for good and waits up to `limit` for it to be gone.
    pub fn end(&self, limit: Duration) {
        self.ended.store(true, Ordering::Relaxed);
        let until = Instant::now() + limit;
        // (While a request hangs its process can't be reached from here: it ends with
        // the service then, as its pipe closes.)
        let Some(mut turn) = self.turn(until) else {
            return;
        };
        self.counts.process.store(0, Ordering::Relaxed);
        let slot = &mut turn.slot;
        let left = [slot.current.take(), slot.next.take()].into_iter().flatten().filter_map(Helper::kill);
        for mut process in left.chain(slot.dying.take()) {
            gone_by(process.as_mut(), until);
        }
    }

    /// Runs `ops` on `card`'s port as one sequence.
    pub fn run(&self, card: Card, speed: u32, ops: &[Op]) -> Result<Vec<Reply>, Failure> {
        let until = Instant::now() + self.limits.answer;
        let Some(mut turn) = self.turn(until) else {
            return Err(Failure::Timeout);
        };
        if self.ended.load(Ordering::Relaxed) {
            return Err(Failure::Io("Candela is stopping".into()));
        }
        let slot = &mut turn.slot;
        if let Some(helper) = &mut slot.current
            && helper.ended()
        {
            // Nothing was asked of it, so nothing is lost.
            slot.current = None;
            self.failed(slot, "it ended by itself".into());
        }
        self.change_over(slot);
        self.working(slot, until)?;
        // The rest of the time must do for the sequence itself.
        if until.saturating_duration_since(Instant::now()) < self.limits.answer / 2 {
            return Err(Failure::Timeout);
        }
        self.ask(slot, until, card, speed, ops)
    }

    /// After its number of calls a fresh process takes over from the current one, as
    /// soon as it is ready. Until then the current one goes on.
    fn change_over(&self, slot: &mut Slot) {
        if slot.current.as_ref().is_none_or(|h| h.calls < self.limits.calls) {
            return;
        }
        let Some(mut next) = slot.next.take() else {
            if slot.next_not_before.is_none_or(|t| Instant::now() >= t) {
                match Helper::start(&self.launch) {
                    Ok(helper) => slot.next = Some(helper),
                    Err(why) => self.next_failed(slot, &why),
                }
            }
            return;
        };
        match next.ready_by(Instant::now()) {
            Readiness::Ready => {
                tracing::debug!("card bus: process {} takes over from {}", next.id(), slot.current.as_ref().map_or(0, Helper::id));
                self.works(&next);
                // The old one has nothing to do: it is ended here, idle.
                slot.current = Some(next);
            }
            Readiness::NotYet if next.since.elapsed() < self.limits.start => slot.next = Some(next),
            Readiness::NotYet => self.next_failed(slot, &self.too_slow()),
            Readiness::Broken(why) => self.next_failed(slot, &why),
        }
    }

    /// The process that was to take over failed. The current one goes on (there is a
    /// long way to the driver's limit), and another try follows after a pause.
    fn next_failed(&self, slot: &mut Slot, why: &str) {
        self.counts.failed.fetch_add(1, Ordering::Relaxed);
        slot.next_not_before = Some(Instant::now() + NEXT_PAUSE);
        tracing::warn!("a fresh process for NVIDIA's I2C calls failed: {why}; the one before goes on");
    }

    fn too_slow(&self) -> String {
        format!("it wasn't ready within {} s", self.limits.start.as_secs_f32())
    }

    /// Sees to a process that is ready for a request, by `until`.
    fn working(&self, slot: &mut Slot, until: Instant) -> Result<(), Failure> {
        if let Some(process) = &mut slot.dying {
            if !gone_by(process.as_mut(), until) {
                return Err(Failure::Io(
                    "the process for the graphics card's I2C port hangs in the NVIDIA driver and can't be ended yet".into(),
                ));
            }
            slot.dying = None;
        }
        if slot.current.is_none() {
            slot.current = Some(match slot.next.take() {
                Some(next) => next,
                None => self.start(slot)?,
            });
        }
        let Some(helper) = &mut slot.current else {
            return Err(Failure::Timeout);
        };
        if helper.ready {
            return Ok(());
        }
        let why = match helper.ready_by(until) {
            Readiness::Ready => {
                self.works(helper);
                return Ok(());
            }
            Readiness::NotYet if helper.since.elapsed() < self.limits.start => return Err(Failure::Timeout),
            Readiness::NotYet => self.too_slow(),
            Readiness::Broken(why) => why,
        };
        slot.current = None;
        self.failed(slot, why.clone());
        Err(unusable(&why))
    }

    /// A process started, unless the ones before it failed just now.
    fn start(&self, slot: &mut Slot) -> Result<Helper, Failure> {
        if slot.not_before.is_some_and(|t| Instant::now() < t) {
            return Err(unusable(&slot.why));
        }
        Helper::start(&self.launch).map_err(|why| {
            self.failed(slot, why.clone());
            unusable(&why)
        })
    }

    /// `helper` said hello and is the current one from now on.
    fn works(&self, helper: &Helper) {
        self.counts.process.store(helper.id(), Ordering::Relaxed);
        if self.counts.processes.fetch_add(1, Ordering::Relaxed) == 0 {
            tracing::info!("NVIDIA's I2C calls run in a process of their own (process {})", helper.id());
        }
    }

    /// A process failed: another is started at once the first time, then after a
    /// pause that grows, so one that dies at every request isn't started for each.
    fn failed(&self, slot: &mut Slot, why: String) {
        slot.failures += 1;
        if slot.current.is_none() {
            self.counts.process.store(0, Ordering::Relaxed);
        }
        self.counts.failed.fetch_add(1, Ordering::Relaxed);
        let pause = match slot.failures {
            1 => Duration::ZERO,
            n => Duration::from_secs(1 << (n - 2).min(6)).min(Duration::from_secs(60)),
        };
        slot.not_before = Some(Instant::now() + pause);
        if slot.why != why || slot.failures == 1 {
            tracing::warn!("the process for NVIDIA's I2C calls failed: {why}");
        }
        slot.why = why;
    }

    /// Sends one request to the current process, which is ready, and waits for its
    /// answer until `until`.
    fn ask(&self, slot: &mut Slot, until: Instant, card: Card, speed: u32, ops: &[Op]) -> Result<Vec<Reply>, Failure> {
        slot.last_id += 1;
        let id = slot.last_id;
        let Some(helper) = &mut slot.current else {
            return Err(Failure::Timeout);
        };
        helper.calls += ops.len() as u64;
        self.counts.calls.fetch_add(ops.len() as u64, Ordering::Relaxed);
        // (A thread that is gone has said why.)
        let _ = helper.requests.send(line(&Request { id, card, speed, ops: ops.to_vec() }));
        let why = match helper.events.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(Event::Answer(answer)) if answer.id == id => {
                slot.failures = 0;
                if let Err(Failure::Disconnected(_)) = &answer.result {
                    // Its handles are stale. Another process starts with fresh ones,
                    // when somebody opens the card again.
                    slot.current = None;
                    self.counts.process.store(0, Ordering::Relaxed);
                }
                return answer.result;
            }
            Ok(Event::Broken(why)) => why,
            Ok(_) => "it answered something else than it was asked".into(),
            Err(RecvTimeoutError::Timeout) => format!("it didn't answer within {} s", self.limits.answer.as_secs_f32()),
            Err(RecvTimeoutError::Disconnected) => "its thread ended".into(),
        };
        // How far the sequence came isn't known, and it isn't repeated.
        slot.dying = slot.current.take().and_then(Helper::kill);
        self.failed(slot, why.clone());
        Err(unusable(&why))
    }
}

fn unusable(why: &str) -> Failure {
    Failure::Io(format!("the process for the graphics card's I2C port failed: {why}"))
}

/// Waits for `process` to be gone, until `until` at most.
fn gone_by(process: &mut dyn Process, until: Instant) -> bool {
    loop {
        if process.gone() {
            return true;
        }
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}
