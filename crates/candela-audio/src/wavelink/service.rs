//! The Wave Link service: one thread that finds Wave Link, follows it, remembers
//! which effects the user wants on, and re-arms them.
//!
//! - **Searching.** While Wave Link isn't there the thread looks again after 1 s,
//!   then a pause that doubles up to 30 s (as WaveLink-Bridge does), quietly.
//!   While it isn't even installed for this user (no package folder) the thread
//!   looks only every five minutes. A trigger looks at once. When Wave Link's
//!   answers don't match the sources, the card says why and the thread looks again
//!   only after ten minutes (or a trigger).
//! - **Windows.** A re-arm happens by itself only in a window, two minutes long,
//!   that opens when the service starts at sign-in, at sign-in, at wake, and when
//!   Wave Link starts (Candela connects after Wave Link wasn't there, or after the
//!   connection was lost). Each trigger reads the lists again and waits afresh for
//!   them to settle; triggers while a window waits extend it. Nothing opens a
//!   window mid-session, and with "Re-arm effects after sign-in and wake" off none
//!   opens at all.
//! - **Ready.** In a window the re-arm waits until Wave Link is connected, the
//!   lists have stopped changing for 5 s, and every effect that should be on is
//!   listed (with its channel or input) and can run. Wave Link gives no sign of an
//!   input being available beyond being listed, and doesn't say which channel an
//!   input feeds. When a remembered effect stays missing, the re-arm goes ahead 30 s
//!   after Wave Link connected (or the window opened) and reports it; when the
//!   window ends first, nothing is switched and the card says what was missing.
//! - **Re-arm.** The lists are read afresh; each effect that should be on is
//!   switched off, then on 300 ms later; the switches are read back. Effects that
//!   came up off are switched on again after 5, 15 and 45 s, while the read-back
//!   doesn't match. An effect is never left between off and on by the service
//!   stopping. A lost connection can: the effect is remembered from before it is
//!   switched off until it is on again, and the next connection switches it on
//!   first, whether re-arms by themselves are on or not.
//! - **Remembering.** Once the lists have settled, effects Candela doesn't know
//!   yet are remembered as they are (on or off); the card's switches change what
//!   is remembered, and so do switches made in Wave Link itself while Candela is
//!   connected, except during a re-arm and in the first [`Timing::window`] after
//!   a wake, a sign-in or Wave Link's start: what changes then may be the fault
//!   itself or the re-arm's own switching. (The fault leaves effects on but dead;
//!   it doesn't switch them off.)
//! - **Left out.** Channels and inputs can be left out of re-arms
//!   ([`Settings::excluded`], the card's "Re-arm" off), by their ids: their
//!   effects are neither switched nor waited for by any re-arm (by itself or on
//!   request), and a retry drops them. They are still remembered, and the card's
//!   switches still switch them.
//!
//! The windows, the readiness wait, the remembering and the re-arm are Candela's,
//! from the survey of option A. The search's back-off (1 s, doubling up to 30 s,
//! back to 1 s once connected) is from WaveLink-Bridge
//! (<https://github.com/kickfireice/WaveLink-Bridge>, commit 2194043131, MIT; the
//! licence is in `THIRD-PARTY-NOTICES.md`):
//! `src/WaveLinkBridgeUnofficial/WaveLink/WaveLinkClient.cs` (`LoopAsync`).

use super::client::{CallError, Connection, Limits, OpenError};
use super::discovery::Discovery;
use super::model::{Effect, EffectKey, Mix, Owner, Snapshot};
use super::protocol::Request;
use super::rearm;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::VecDeque;
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// At most this many effects are remembered; past it, ones Wave Link no longer
/// lists are forgotten first.
pub const MAX_REMEMBERED: usize = 256;
/// At most this many channels and inputs are left out of re-arms.
pub const MAX_EXCLUDED: usize = 256;
/// Why nothing can be asked of it now ([`Refusal::Unavailable`]).
pub const NOT_RUNNING: &str = "Wave Link isn't running.";

/// What Candela remembers about Wave Link, kept with the service's settings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Re-arm by itself in the window after sign-in, wake and Wave Link starting
    /// ("Re-arm effects after sign-in and wake").
    pub auto_rearm: bool,
    /// Wave Link has been seen on this PC (connected to once).
    pub seen: bool,
    /// The effects Candela keeps on or off, by ids. Entries it can't read are
    /// dropped rather than failing the whole settings file.
    #[serde(deserialize_with = "lenient")]
    pub effects: Vec<Wanted>,
    /// The channels and inputs re-arms leave out (the card's "Re-arm" off), by
    /// ids: `{"channel": "…"}` or `{"device": "…", "input": "…"}`. Empty (every one
    /// re-armed) unless the user chose so; left out of the file while empty.
    /// Entries it can't read, and repeats, are dropped.
    #[serde(deserialize_with = "lenient_owners", skip_serializing_if = "Vec::is_empty")]
    pub excluded: Vec<Owner>,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings { auto_rearm: true, seen: false, effects: Vec::new(), excluded: Vec::new() }
    }
}

impl Settings {
    /// Whether re-arms include this channel's or input's effects.
    pub fn rearms(&self, owner: &Owner) -> bool {
        !self.excluded.contains(owner)
    }
}

fn lenient_owners<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Owner>, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    let list = match value {
        serde_json::Value::Array(list) => list,
        _ => Vec::new(),
    };
    Ok(distinct(list.into_iter().filter_map(|v| serde_json::from_value::<Owner>(v).ok()).collect()))
}

/// Channels and inputs, each once, in their order, at most [`MAX_EXCLUDED`].
fn distinct(owners: Vec<Owner>) -> Vec<Owner> {
    let mut out: Vec<Owner> = Vec::new();
    for owner in owners {
        if out.len() < MAX_EXCLUDED && !out.contains(&owner) {
            out.push(owner);
        }
    }
    out
}

fn lenient<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Wanted>, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    let list = match value {
        serde_json::Value::Array(list) => list,
        _ => Vec::new(),
    };
    let mut out: Vec<Wanted> = Vec::new();
    for wanted in list.into_iter().filter_map(|v| serde_json::from_value::<Wanted>(v).ok()) {
        if !out.iter().any(|w| w.key == wanted.key) {
            out.push(wanted);
        }
    }
    Ok(out)
}

/// One effect Candela keeps on or off:
/// `{"channel": "…", "effect": "…", "on": true}` or
/// `{"device": "…", "input": "…", "effect": "…", "on": true}`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wanted {
    #[serde(flatten)]
    pub key: EffectKey,
    pub on: bool,
}

/// Called with the settings after every change, to save them.
pub type Store = Box<dyn Fn(&Settings) + Send>;

/// Why the service didn't do what it was asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Wave Link isn't connected: not on this system, not running, or a version
    /// Candela doesn't know. Why, for people.
    Unavailable(String),
    /// Wave Link doesn't list that effect (or it is a mic setting).
    NotListed,
    /// Wave Link didn't do it, or didn't answer in time: why.
    Failed(String),
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::Unavailable(why) | Refusal::Failed(why) => f.write_str(why),
            Refusal::NotListed => f.write_str("Wave Link doesn't list this effect."),
        }
    }
}

/// An event after which Candela re-arms by itself, in a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    /// A user signed in to this session (or back to it).
    SignIn,
    /// The PC woke from sleep or hibernation.
    Wake,
}

/// What started a re-arm.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Cause {
    /// The service started at sign-in.
    Start,
    SignIn,
    Wake,
    /// Wave Link started, or came back after the connection was lost.
    WaveLink,
    /// On request: the card's button, a hotkey, the local API.
    Request,
}

/// Where the service stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Not running: not on this platform, or not started.
    #[default]
    Off,
    /// Wave Link isn't running (or isn't installed).
    Absent,
    Connected,
    /// Wave Link answers, but not as the sources describe: see the message.
    Incompatible,
}

/// What the re-arm is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Busy {
    /// A window is open: waiting for Wave Link to be ready.
    Waiting,
    /// Switching and reading back.
    Rearming,
    /// Waiting to switch on effects that came up off.
    Retrying,
}

/// How a re-arm ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Every effect switched is on.
    Done,
    /// Some stayed off after the retries.
    Partly,
    /// It couldn't finish (Wave Link went away, or refused).
    Failed,
    /// The window ended before Wave Link was ready; nothing was switched.
    NotReady,
    /// No effect that should be on is listed.
    Nothing,
}

/// The last re-arm, for the card.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Rearmed {
    /// When it ended, in milliseconds since 1970.
    pub at_ms: u64,
    pub cause: Cause,
    pub outcome: Outcome,
    /// Effects switched off and on.
    pub rearmed: usize,
    /// Effects still off after the retries, by name.
    pub stayed_off: Vec<String>,
    /// Remembered effects that weren't there or couldn't run, by name.
    pub missing: Vec<String>,
    /// In words.
    pub message: String,
}

/// One effect on the card.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EffectView {
    #[serde(flatten)]
    pub key: EffectKey,
    pub name: String,
    /// Wave Link's switch now.
    pub on: bool,
    /// What Candela keeps (Wave Link's switch until it remembers the effect).
    pub wanted: bool,
    pub supported: bool,
}

/// A channel on the card.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ChannelView {
    pub id: String,
    pub name: String,
    /// Re-arms include its effects (it isn't in [`Settings::excluded`]).
    pub rearm: bool,
    pub effects: Vec<EffectView>,
}

/// An input on the card.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct InputView {
    pub device: String,
    pub device_name: String,
    pub id: String,
    pub name: String,
    /// Elgato Wave hardware.
    pub wave: bool,
    /// Re-arms include its effects (it isn't in [`Settings::excluded`]).
    pub rearm: bool,
    pub effects: Vec<EffectView>,
}

/// An open window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct WindowView {
    pub cause: Cause,
    /// Seconds until it closes.
    pub left_s: u64,
}

/// Everything the card shows.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Status {
    /// Wave Link can run on this platform.
    pub supported: bool,
    pub state: State,
    /// Why the feature is off (state `incompatible`).
    pub message: Option<String>,
    /// Wave Link's version, while connected.
    pub version: Option<String>,
    pub seen: bool,
    pub auto_rearm: bool,
    /// The channels and inputs re-arms leave out, by ids ([`Settings::excluded`]),
    /// whether Wave Link lists them now or not.
    pub excluded: Vec<Owner>,
    pub channels: Vec<ChannelView>,
    pub inputs: Vec<InputView>,
    pub mixes: Vec<Mix>,
    pub busy: Option<Busy>,
    pub window: Option<WindowView>,
    /// Seconds until the next retry.
    pub retry_in_s: Option<u64>,
    pub last: Option<Rearmed>,
}

impl Status {
    /// Each channel's and input's `rearm`, from `excluded`.
    fn mark(&mut self) {
        let excluded = &self.excluded;
        for c in &mut self.channels {
            c.rearm = !excluded.iter().any(|o| matches!(o, Owner::Channel(id) if *id == c.id));
        }
        for i in &mut self.inputs {
            i.rearm = !excluded.iter().any(|o| matches!(o, Owner::Input { device, input } if *device == i.device && *input == i.id));
        }
    }
}

/// How long things take. The defaults are the service's; tests shorten them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Timing {
    /// A window's length.
    pub window: Duration,
    /// How long the lists must stay unchanged.
    pub settle: Duration,
    /// How long a window waits for missing effects before going ahead.
    pub grace: Duration,
    /// The delays before switching on effects that came up off.
    pub retries: Vec<Duration>,
    /// Between switching an effect off and on.
    pub gap: Duration,
    /// The first and the longest pause between searches.
    pub search_first: Duration,
    pub search_max: Duration,
    /// The pause while Wave Link isn't installed for this user at all.
    pub not_installed: Duration,
    /// The pause after Wave Link answered as Candela doesn't know.
    pub incompatible: Duration,
    /// Connecting (and the handshake), an answer, and the silence before a ping.
    pub connect: Duration,
    pub answer: Duration,
    pub ping: Duration,
    /// How often the connection is read while connected.
    pub tick: Duration,
}

impl Default for Timing {
    fn default() -> Timing {
        Timing {
            window: Duration::from_secs(120),
            settle: Duration::from_secs(5),
            grace: Duration::from_secs(30),
            retries: vec![Duration::from_secs(5), Duration::from_secs(15), Duration::from_secs(45)],
            gap: Duration::from_millis(300),
            search_first: Duration::from_secs(1),
            search_max: Duration::from_secs(30),
            not_installed: Duration::from_secs(300),
            incompatible: Duration::from_secs(600),
            connect: Duration::from_secs(1),
            answer: Duration::from_secs(5),
            ping: Duration::from_secs(20),
            tick: Duration::from_millis(100),
        }
    }
}

/// The service: idle until started (on Windows, by the daemon).
pub struct WaveLink {
    shared: Arc<Shared>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

struct Shared {
    inner: Mutex<Inner>,
    wake: Condvar,
}

struct Inner {
    stop: bool,
    commands: VecDeque<Command>,
    status: Status,
}

enum Command {
    Trigger(Cause),
    Rearm,
    Switch { key: EffectKey, on: bool, reply: mpsc::Sender<Result<(), Refusal>> },
    Auto(bool),
    Excluded(Vec<Owner>),
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Default for WaveLink {
    fn default() -> WaveLink {
        WaveLink::idle()
    }
}

impl WaveLink {
    /// A service that doesn't run: its status says so and requests are refused.
    pub fn idle() -> WaveLink {
        let status = Status { supported: super::supported(), ..Status::default() };
        WaveLink {
            shared: Arc::new(Shared {
                inner: Mutex::new(Inner { stop: false, commands: VecDeque::new(), status }),
                wake: Condvar::new(),
            }),
            thread: Mutex::new(None),
        }
    }

    /// Starts the thread; while it runs, starting again does nothing (after
    /// [`WaveLink::shutdown`] it starts afresh). `settings` is what Candela
    /// remembers, `store` saves it after each change; `at_sign_in` opens a window
    /// right away (the service started at sign-in, not mid-session).
    pub fn start(&self, settings: Settings, discovery: Discovery, timing: Timing, store: Store, at_sign_in: bool) {
        let mut thread = lock(&self.thread);
        if thread.is_some() {
            return;
        }
        {
            let mut inner = lock(&self.shared.inner);
            inner.stop = false;
            inner.status.state = State::Absent;
            inner.status.seen = settings.seen;
            inner.status.auto_rearm = settings.auto_rearm;
            inner.status.excluded.clone_from(&settings.excluded);
        }
        let worker = Worker::new(Arc::clone(&self.shared), settings, discovery, timing, store);
        match std::thread::Builder::new().name("wavelink".into()).spawn(move || worker.run(at_sign_in)) {
            Ok(handle) => *thread = Some(handle),
            Err(e) => {
                tracing::warn!("Wave Link: the service's thread didn't start: {e}");
                lock(&self.shared.inner).status.state = State::Off;
            }
        }
    }

    /// Whether the thread runs.
    pub fn running(&self) -> bool {
        lock(&self.thread).is_some()
    }

    pub fn status(&self) -> Status {
        lock(&self.shared.inner).status.clone()
    }

    /// Sign-in or wake: opens a window (when re-arming by itself is on).
    pub fn trigger(&self, trigger: Trigger) {
        let cause = match trigger {
            Trigger::SignIn => Cause::SignIn,
            Trigger::Wake => Cause::Wake,
        };
        if self.running() {
            self.send(Command::Trigger(cause));
        }
    }

    /// Re-arms now, on request. Refused (with why) unless Wave Link is connected.
    /// The status says so at once (`busy`), until the service has done it.
    pub fn rearm(&self) -> Result<(), Refusal> {
        let mut inner = lock(&self.shared.inner);
        refuse_unless_connected(&inner.status)?;
        inner.status.busy = Some(Busy::Rearming);
        inner.commands.push_back(Command::Rearm);
        self.shared.wake.notify_all();
        Ok(())
    }

    /// Switches an effect on or off in Wave Link and remembers it, waiting up to
    /// `wait` for Wave Link's answer.
    pub fn switch(&self, key: EffectKey, on: bool, wait: Duration) -> Result<(), Refusal> {
        let (reply, answer) = mpsc::channel();
        {
            let mut inner = lock(&self.shared.inner);
            refuse_unless_connected(&inner.status)?;
            inner.commands.push_back(Command::Switch { key, on, reply });
            self.shared.wake.notify_all();
        }
        answer.recv_timeout(wait).unwrap_or_else(|e| {
            Err(Refusal::Failed(match e {
                mpsc::RecvTimeoutError::Timeout => "Wave Link didn't answer in time.".into(),
                mpsc::RecvTimeoutError::Disconnected => "Candela stopped talking to Wave Link.".into(),
            }))
        })
    }

    /// Turns re-arming by itself on or off (and remembers it). Refused when the
    /// service doesn't run.
    pub fn set_auto(&self, on: bool) -> Result<(), Refusal> {
        if !self.running() {
            return Err(Refusal::Unavailable("Wave Link isn't available on this system.".into()));
        }
        let mut inner = lock(&self.shared.inner);
        inner.status.auto_rearm = on;
        inner.commands.push_back(Command::Auto(on));
        self.shared.wake.notify_all();
        Ok(())
    }

    /// Which channels and inputs re-arms leave out, by ids (and remembers it);
    /// repeats are dropped. Their effects can still be switched. Takes effect at
    /// the next re-arm or retry, not in the middle of one. Refused when the service
    /// doesn't run.
    pub fn set_excluded(&self, excluded: Vec<Owner>) -> Result<(), Refusal> {
        if !self.running() {
            return Err(Refusal::Unavailable("Wave Link isn't available on this system.".into()));
        }
        let excluded = distinct(excluded);
        let mut inner = lock(&self.shared.inner);
        inner.status.excluded.clone_from(&excluded);
        inner.status.mark();
        inner.commands.push_back(Command::Excluded(excluded));
        self.shared.wake.notify_all();
        Ok(())
    }

    /// Stops the thread and closes the connection (an effect being re-armed is
    /// switched back on first). The status says off and lists nothing (the last
    /// re-arm stays); requests still waiting are dropped, so a switch waiting for
    /// its answer hears at once.
    pub fn shutdown(&self) {
        lock(&self.shared.inner).stop = true;
        self.shared.wake.notify_all();
        if let Some(thread) = lock(&self.thread).take() {
            let _ = thread.join();
        }
        let mut inner = lock(&self.shared.inner);
        inner.commands.clear();
        let was = std::mem::take(&mut inner.status);
        inner.status = Status {
            supported: was.supported,
            seen: was.seen,
            auto_rearm: was.auto_rearm,
            excluded: was.excluded,
            last: was.last,
            ..Status::default()
        };
    }

    fn send(&self, command: Command) {
        lock(&self.shared.inner).commands.push_back(command);
        self.shared.wake.notify_all();
    }
}

impl Drop for WaveLink {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn refuse_unless_connected(status: &Status) -> Result<(), Refusal> {
    let why = match status.state {
        State::Connected => return Ok(()),
        State::Off => "Wave Link isn't available on this system.".to_owned(),
        State::Absent => NOT_RUNNING.to_owned(),
        State::Incompatible => status.message.clone().unwrap_or_else(|| "This Wave Link isn't supported.".into()),
    };
    Err(Refusal::Unavailable(why))
}

/// Why a request to Wave Link went wrong, for the service.
enum Fail {
    /// The connection is gone.
    Lost(String),
    /// Wave Link's API isn't the one the sources describe.
    Mismatch(String),
    /// Wave Link answered this one request with an error.
    Error(String),
}

struct Window {
    cause: Cause,
    opened: Instant,
    until: Instant,
    /// Wave Link was connected at some point in it.
    connected: bool,
}

struct Retry {
    cause: Cause,
    at: Instant,
    delays: VecDeque<Duration>,
    /// The effects that came up off.
    keys: Vec<EffectKey>,
    /// From the first pass.
    rearmed: usize,
    missing: Vec<String>,
    left_out: usize,
}

/// How many effects that should be on a re-arm left out, for its message.
fn left_out_text(n: usize) -> String {
    if n == 0 { String::new() } else { format!(" ({n} left out)") }
}

struct Worker {
    shared: Arc<Shared>,
    settings: Settings,
    discovery: Discovery,
    timing: Timing,
    store: Store,
    conn: Option<Connection>,
    snapshot: Snapshot,
    state: State,
    message: Option<String>,
    version: Option<String>,
    /// When to look for Wave Link next, and the pause after that.
    next_try: Instant,
    pause: Duration,
    /// No search has run yet: Wave Link found at the first was already running.
    first_search: bool,
    /// The lists' fingerprint, and when it last changed (or a trigger asked to
    /// wait afresh).
    shape: u64,
    changed: Instant,
    connected_at: Instant,
    /// Read the lists again at the next turn (after a trigger).
    reread: bool,
    window: Option<Window>,
    retry: Option<Retry>,
    /// The effect a re-arm switched off and not yet on again: a connection lost in
    /// between leaves it off, and the next one switches it on first.
    left_off: Option<EffectKey>,
    busy: Option<Busy>,
    last: Option<Rearmed>,
    /// The effects' switches as last seen, to tell a switch made in Wave Link.
    seen: Vec<(EffectKey, bool)>,
    /// Until then a switch made in Wave Link isn't remembered (after a wake, a
    /// sign-in or Wave Link's start).
    calm_until: Instant,
}

impl Worker {
    fn new(shared: Arc<Shared>, settings: Settings, discovery: Discovery, timing: Timing, store: Store) -> Worker {
        let now = Instant::now();
        Worker {
            shared,
            settings,
            discovery,
            pause: timing.search_first,
            timing,
            store,
            conn: None,
            snapshot: Snapshot::default(),
            state: State::Absent,
            message: None,
            version: None,
            next_try: now,
            first_search: true,
            shape: Snapshot::default().shape(),
            changed: now,
            connected_at: now,
            reread: false,
            window: None,
            retry: None,
            left_off: None,
            busy: None,
            last: None,
            seen: Vec::new(),
            calm_until: now,
        }
    }

    fn run(mut self, at_sign_in: bool) {
        if at_sign_in {
            self.open_window(Cause::Start);
        }
        loop {
            let Some(commands) = self.take_commands() else { break };
            for command in commands {
                self.handle(command);
            }
            if self.stopping() {
                break;
            }
            if self.conn.is_some() {
                self.follow();
            } else if Instant::now() >= self.next_try {
                self.search();
            }
            self.tend();
            self.publish();
            let wait = self.wait_time();
            let inner = lock(&self.shared.inner);
            if inner.stop || !inner.commands.is_empty() || wait.is_zero() {
                continue;
            }
            drop(self.shared.wake.wait_timeout(inner, wait));
        }
        if let Some(conn) = self.conn.take() {
            conn.close();
        }
    }

    fn take_commands(&self) -> Option<Vec<Command>> {
        let mut inner = lock(&self.shared.inner);
        if inner.stop {
            return None;
        }
        Some(inner.commands.drain(..).collect())
    }

    fn stopping(&self) -> bool {
        lock(&self.shared.inner).stop
    }

    fn handle(&mut self, command: Command) {
        match command {
            Command::Trigger(cause) => self.open_window(cause),
            Command::Rearm => {
                if self.conn.is_some() {
                    // The window's purpose is served.
                    self.window = None;
                    self.rearm(Cause::Request);
                }
            }
            Command::Switch { key, on, reply } => {
                let result = self.switch(&key, on);
                // The answer's caller reads the status next: it shows the switch.
                self.publish();
                let _ = reply.send(result);
            }
            Command::Auto(on) => {
                if self.settings.auto_rearm != on {
                    self.settings.auto_rearm = on;
                    self.save();
                }
                if !on {
                    self.window = None;
                }
            }
            Command::Excluded(excluded) => {
                if self.settings.excluded != excluded {
                    self.settings.excluded = excluded;
                    self.save();
                }
            }
        }
    }

    fn limits(&self) -> Limits {
        Limits { connect: self.timing.connect, answer: self.timing.answer, ping: self.timing.ping }
    }

    /// The longest the loop may sleep before something is due.
    fn wait_time(&self) -> Duration {
        let now = Instant::now();
        let mut until = if self.conn.is_some() { now + self.timing.tick } else { self.next_try };
        if let Some(r) = &self.retry {
            until = until.min(r.at);
        }
        if let Some(w) = &self.window {
            // Each second, for the seconds left on the card.
            until = until.min(w.until).min(now + Duration::from_secs(1));
        }
        until.saturating_duration_since(now)
    }

    /// Looks for Wave Link on the ports there are to try.
    fn search(&mut self) {
        let first = std::mem::take(&mut self.first_search);
        let limits = self.limits();
        let ports = self.discovery.candidates();
        if ports.is_empty() {
            // Not installed for this user: no port is tried, and the next look is
            // much later (or at a trigger).
            self.state = State::Absent;
            self.message = None;
            self.next_try = Instant::now() + self.timing.not_installed;
            return;
        }
        let mut refused = None;
        for port in ports {
            if self.stopping() {
                return;
            }
            match Connection::open(port, limits) {
                Ok(conn) => {
                    self.connected(conn, !first);
                    return;
                }
                Err(OpenError::Absent) => {}
                Err(OpenError::Incompatible(why)) => {
                    refused = Some(why);
                    break;
                }
            }
        }
        if let Some(why) = refused {
            self.incompatible(why);
            return;
        }
        // Not running (or not installed): again later, quietly.
        self.state = State::Absent;
        self.message = None;
        self.again_later();
    }

    fn again_later(&mut self) {
        self.next_try = Instant::now() + self.pause;
        self.pause = (self.pause * 2).min(self.timing.search_max);
    }

    /// A connection to Wave Link 3: reads the lists, and opens a window when Wave
    /// Link has just started.
    fn connected(&mut self, conn: Connection, started: bool) {
        let port = conn.port;
        let version = conn.info.version.clone();
        self.conn = Some(conn);
        self.snapshot = Snapshot::default();
        match self.read_lists(true) {
            Ok(()) => {}
            Err(Fail::Mismatch(why)) => return self.incompatible(why),
            Err(Fail::Lost(why) | Fail::Error(why)) => {
                tracing::debug!("Wave Link: no lists yet ({why:?})");
                self.conn = None;
                self.snapshot = Snapshot::default();
                return self.again_later();
            }
        }
        tracing::info!("Wave Link {} found on port {port}", version.as_deref().unwrap_or("3"));
        self.state = State::Connected;
        self.message = None;
        self.version = version;
        self.pause = self.timing.search_first;
        let now = Instant::now();
        self.connected_at = now;
        self.changed = now;
        self.reread = false;
        if !self.settings.seen {
            self.settings.seen = true;
            self.save();
        }
        if started {
            self.open_window(Cause::WaveLink);
        }
        if let Some(w) = &mut self.window {
            w.connected = true;
        }
        self.switch_left_off();
    }

    /// Switches on the effect a re-arm left off when the connection broke, if it is
    /// there and still off; it stays remembered while that can't be done.
    fn switch_left_off(&mut self) {
        let Some(key) = self.left_off.clone() else { return };
        match self.snapshot.effect(&key).map(|e: &Effect| e.on) {
            // Not listed (yet): kept for a later connection.
            None => return,
            Some(true) => {}
            Some(false) => match self.switch_effect(&key, true) {
                Ok(()) => tracing::info!("Wave Link: an effect a broken re-arm left off is on again"),
                Err(Fail::Error(why)) => tracing::debug!("Wave Link: {why:?}"),
                Err(f) => return self.failed(f),
            },
        }
        self.left_off = None;
    }

    /// The connection is gone: look again at once (Wave Link may be restarting).
    fn lost(&mut self, why: &str) {
        if self.conn.take().is_some() {
            tracing::info!("Wave Link went away ({why})");
        }
        self.snapshot = Snapshot::default();
        self.state = State::Absent;
        self.version = None;
        self.pause = self.timing.search_first;
        self.next_try = Instant::now();
    }

    /// Wave Link answers as Candela doesn't know: the feature stays off, with why.
    fn incompatible(&mut self, why: String) {
        if let Some(conn) = self.conn.take() {
            conn.close();
        }
        if self.message.as_deref() != Some(why.as_str()) {
            tracing::warn!("Wave Link: {why} Candela leaves it alone.");
        }
        self.snapshot = Snapshot::default();
        self.state = State::Incompatible;
        self.message = Some(why);
        self.version = None;
        self.window = None;
        self.retry = None;
        self.busy = None;
        self.next_try = Instant::now() + self.timing.incompatible;
    }

    fn failed(&mut self, fail: Fail) {
        match fail {
            Fail::Lost(why) => self.lost(&why),
            Fail::Mismatch(why) => self.incompatible(why),
            Fail::Error(why) => tracing::debug!("Wave Link: {why:?}"),
        }
    }

    /// What came in, and the keep-alive.
    fn follow(&mut self) {
        let polled = self.conn.as_mut().map(Connection::poll);
        self.apply_notes();
        if let Some(Err(e)) = polled {
            self.lost(&e.to_string());
        }
    }

    fn apply_notes(&mut self) {
        let notes = match self.conn.as_mut() {
            Some(conn) => conn.take_notes(),
            None => return,
        };
        for (method, params) in notes {
            self.snapshot.apply(&method, &params);
        }
    }

    /// One request; notifications that came before its answer are applied first.
    fn call(&mut self, request: &Request) -> Result<serde_json::Value, Fail> {
        let Some(conn) = self.conn.as_mut() else {
            return Err(Fail::Lost("not connected".into()));
        };
        let result = conn.call(request);
        self.apply_notes();
        match result {
            Ok(value) => Ok(value),
            Err(CallError::Lost(why)) => Err(Fail::Lost(why)),
            Err(CallError::Rpc(e)) if e.unknown() => Err(Fail::Mismatch(format!("Wave Link doesn't take {} as the sources describe it ({e}).", request.method()))),
            Err(CallError::Rpc(e)) => Err(Fail::Error(format!("{}: {e}", request.method()))),
            Err(CallError::Refused(r)) => {
                tracing::error!("Wave Link: {r}");
                Err(Fail::Error(r.to_string()))
            }
        }
    }

    fn read(&mut self, request: Request) -> Result<(), Fail> {
        let result = self.call(&request)?;
        let fits = match request {
            Request::InputDevices => self.snapshot.set_devices(&result),
            Request::Channels => self.snapshot.set_channels(&result),
            Request::Mixes => self.snapshot.set_mixes(&result),
            _ => true,
        };
        if fits {
            Ok(())
        } else {
            Err(Fail::Mismatch(format!("Wave Link's answer to {} isn't shaped as the sources describe it.", request.method())))
        }
    }

    /// The input devices and channels (and the mixes).
    fn read_lists(&mut self, mixes: bool) -> Result<(), Fail> {
        self.read(Request::InputDevices)?;
        self.read(Request::Channels)?;
        if mixes {
            self.read(Request::Mixes)?;
        }
        Ok(())
    }

    /// The one write: an existing effect switched on or off.
    fn switch_effect(&mut self, key: &EffectKey, on: bool) -> Result<(), Fail> {
        let request = match &key.owner {
            Owner::Channel(channel) => Request::ChannelEffect { channel: channel.clone(), effect: key.effect.clone(), on },
            Owner::Input { device, input } => {
                Request::InputEffect { device: device.clone(), input: input.clone(), effect: key.effect.clone(), on }
            }
        };
        self.call(&request).map(drop)
    }

    /// Opens (or extends) a window; in any case the lists are read again and must
    /// settle afresh, and Wave Link is looked for at once.
    fn open_window(&mut self, cause: Cause) {
        let now = Instant::now();
        if cause != Cause::Request {
            self.calm_until = self.calm_until.max(now + self.timing.window);
        }
        self.changed = now;
        self.reread = true;
        self.pause = self.timing.search_first;
        if self.conn.is_none() {
            self.next_try = now;
        }
        if !self.settings.auto_rearm {
            return;
        }
        let until = now + self.timing.window;
        let connected = self.conn.is_some();
        match &mut self.window {
            Some(w) => {
                w.until = w.until.max(until);
                w.connected |= connected;
            }
            None => self.window = Some(Window { cause, opened: now, until, connected }),
        }
    }

    /// Everything that is due: the lists read again, defaults remembered, a retry,
    /// the window's re-arm.
    fn tend(&mut self) {
        if self.reread && self.conn.is_some() {
            self.reread = false;
            if let Err(f) = self.read_lists(false) {
                self.failed(f);
            }
        }
        let now = Instant::now();
        let shape = self.snapshot.shape();
        if shape != self.shape {
            self.shape = shape;
            self.changed = now;
        }
        let settled = self.conn.is_some() && now.duration_since(self.changed) >= self.timing.settle;
        if settled {
            self.remember_defaults();
        }
        self.follow_switches(now);
        if self.retry.as_ref().is_some_and(|r| now >= r.at) {
            self.retry_now();
        }
        let Some(window) = &self.window else { return };
        if now >= window.until {
            let window = self.window.take().expect("a window");
            if window.connected && self.settings.auto_rearm {
                let missing = self.plan().missing;
                let missing = self.names(&missing);
                let message = if missing.is_empty() {
                    "Wave Link's lists didn't settle in time; nothing was switched.".to_owned()
                } else {
                    format!("Wave Link wasn't ready in time (missing: {}); nothing was switched.", missing.join(", "))
                };
                self.record(window.cause, Outcome::NotReady, 0, Vec::new(), missing, message);
            }
            return;
        }
        if !settled || !self.settings.auto_rearm {
            return;
        }
        let missing = self.plan().missing;
        let waited = now.duration_since(window.opened.max(self.connected_at));
        if missing.is_empty() || waited >= self.timing.grace {
            let cause = window.cause;
            self.window = None;
            self.rearm(cause);
        }
    }

    /// Effects seen for the first time, remembered as they are.
    fn remember_defaults(&mut self) {
        let new = rearm::unknown(&self.settings.effects, &self.snapshot);
        if !new.is_empty() {
            self.settings.effects.extend(new);
            self.prune();
            self.save();
        }
    }

    /// Remembers what was switched in Wave Link itself since the last look: an
    /// effect seen before that is on or off now as it wasn't then. Not during a
    /// re-arm or its retries, nor while it is calm after a wake, a sign-in or Wave
    /// Link's start; the switches are taken as seen then all the same, so nothing
    /// of those times counts later.
    fn follow_switches(&mut self, now: Instant) {
        let current: Vec<(EffectKey, bool)> = self
            .snapshot
            .effects()
            .into_iter()
            .filter(|(_, e)| e.supported)
            .map(|(key, e)| (key, e.on))
            .collect();
        let quiet = self.conn.is_none() || self.busy.is_some() || self.retry.is_some() || now < self.calm_until;
        let switched: Vec<(EffectKey, bool)> = if quiet {
            Vec::new()
        } else {
            current
                .iter()
                .filter(|(key, on)| {
                    self.seen.iter().any(|(k, was)| k == key && was != on) && self.wanted(key).is_some_and(|w| w != *on)
                })
                .cloned()
                .collect()
        };
        self.seen = current;
        for (key, on) in switched {
            tracing::info!("Wave Link: {:?} switched {} there; remembered", rearm::name(&key, &self.snapshot), if on { "on" } else { "off" });
            self.set_wanted(&key, on);
        }
    }

    /// Past the limit, forgets effects Wave Link doesn't list first, oldest first.
    fn prune(&mut self) {
        while self.settings.effects.len() > MAX_REMEMBERED {
            let gone = self.settings.effects.iter().position(|w| self.snapshot.effect(&w.key).is_none()).unwrap_or(0);
            self.settings.effects.remove(gone);
        }
    }

    fn wanted(&self, key: &EffectKey) -> Option<bool> {
        self.settings.effects.iter().find(|w| w.key == *key).map(|w| w.on)
    }

    /// What a re-arm would do now, without the channels and inputs left out.
    fn plan(&self) -> rearm::Plan {
        rearm::plan(&self.settings.effects, &self.settings.excluded, &self.snapshot)
    }

    fn set_wanted(&mut self, key: &EffectKey, on: bool) {
        match self.settings.effects.iter_mut().find(|w| w.key == *key) {
            Some(w) if w.on == on => return,
            Some(w) => w.on = on,
            None => self.settings.effects.push(Wanted { key: key.clone(), on }),
        }
        self.prune();
        self.save();
    }

    fn save(&self) {
        (self.store)(&self.settings);
    }

    fn names(&self, keys: &[EffectKey]) -> Vec<String> {
        keys.iter().map(|k| rearm::name(k, &self.snapshot)).collect()
    }

    /// The card's switch: Wave Link's switch, and what Candela remembers.
    fn switch(&mut self, key: &EffectKey, on: bool) -> Result<(), Refusal> {
        if self.conn.is_none() {
            return Err(Refusal::Unavailable(NOT_RUNNING.into()));
        }
        if self.snapshot.effect(key).is_none() {
            return Err(Refusal::NotListed);
        }
        match self.switch_effect(key, on) {
            Ok(()) => {}
            Err(Fail::Error(why)) => return Err(Refusal::Failed(format!("Wave Link didn't switch the effect ({why})."))),
            Err(f) => {
                self.failed(f);
                return Err(Refusal::Failed("The connection to Wave Link was lost.".into()));
            }
        }
        self.set_wanted(key, on);
        let list = match key.owner {
            Owner::Channel(_) => Request::Channels,
            Owner::Input { .. } => Request::InputDevices,
        };
        if let Err(f) = self.read(list) {
            self.failed(f);
        }
        Ok(())
    }

    /// Switches each effect that should be on off and on, reads them back, and
    /// schedules a retry for any that came up off.
    fn rearm(&mut self, cause: Cause) {
        self.retry = None;
        self.busy = Some(Busy::Rearming);
        self.publish();
        if let Err(f) = self.read_lists(false) {
            return self.abandon(cause, f);
        }
        let plan = self.plan();
        let missing = self.names(&plan.missing);
        let left_out = plan.left_out.len();
        if plan.targets.is_empty() {
            self.busy = None;
            let message = match missing.is_empty() {
                true => format!("No effect to re-arm{}.", left_out_text(left_out)),
                false => format!("No effect to re-arm{}; not there: {}.", left_out_text(left_out), missing.join(", ")),
            };
            return self.record(cause, Outcome::Nothing, 0, Vec::new(), missing, message);
        }
        for key in &plan.targets {
            // Between effects only: an effect is never left off by stopping.
            if self.stopping() {
                self.busy = None;
                return;
            }
            // Remembered before it goes out: the answer may never come.
            self.left_off = Some(key.clone());
            match self.switch_effect(key, false) {
                Ok(()) => {}
                Err(Fail::Error(why)) => {
                    tracing::debug!("Wave Link: {why:?}");
                    self.left_off = None;
                    continue;
                }
                Err(f) => return self.abandon(cause, f),
            }
            std::thread::sleep(self.timing.gap);
            let back = self.switch_effect(key, true);
            if !matches!(back, Err(Fail::Lost(_))) {
                self.left_off = None;
            }
            match back {
                Ok(()) => {}
                // Read back as off, and switched on again by the retry.
                Err(Fail::Error(why)) => tracing::debug!("Wave Link: {why:?}"),
                Err(f) => return self.abandon(cause, f),
            }
        }
        if let Err(f) = self.read_lists(false) {
            return self.abandon(cause, f);
        }
        let off = rearm::still_off(&plan.targets, &self.snapshot);
        self.after_pass(cause, off, plan.targets.len(), missing, left_out, self.timing.retries.iter().copied().collect());
    }

    /// After a pass: done, or a retry for what came up off, or given up.
    fn after_pass(&mut self, cause: Cause, off: Vec<EffectKey>, rearmed: usize, missing: Vec<String>, left_out: usize, mut delays: VecDeque<Duration>) {
        if off.is_empty() {
            self.busy = None;
            let mut message = format!("Re-armed {rearmed} effect{}{}.", if rearmed == 1 { "" } else { "s" }, left_out_text(left_out));
            if !missing.is_empty() {
                message.push_str(&format!(" Not there: {}.", missing.join(", ")));
            }
            return self.record(cause, Outcome::Done, rearmed, Vec::new(), missing, message);
        }
        match delays.pop_front() {
            Some(delay) => {
                self.busy = Some(Busy::Retrying);
                self.retry = Some(Retry { cause, at: Instant::now() + delay, delays, keys: off, rearmed, missing, left_out });
            }
            None => {
                self.busy = None;
                let stayed = self.names(&off);
                let outcome = if stayed.len() >= rearmed { Outcome::Failed } else { Outcome::Partly };
                let message = format!("Re-armed {rearmed}; still off after the retries: {}.", stayed.join(", "));
                self.record(cause, outcome, rearmed, stayed, missing, message);
            }
        }
    }

    /// Switches on the effects that came up off (those still wanted on, on
    /// channels and inputs not left out meanwhile), and reads them back.
    fn retry_now(&mut self) {
        let Some(mut retry) = self.retry.take() else { return };
        if self.conn.is_none() {
            self.busy = None;
            let stayed = self.names(&retry.keys);
            let message = "Wave Link went away before the effects came back on.".to_owned();
            return self.record(retry.cause, Outcome::Failed, retry.rearmed, stayed, retry.missing, message);
        }
        self.busy = Some(Busy::Rearming);
        self.publish();
        if let Err(f) = self.read_lists(false) {
            return self.abandon(retry.cause, f);
        }
        retry.keys.retain(|k| self.wanted(k) == Some(true) && self.settings.rearms(&k.owner));
        for key in retry.keys.clone() {
            if self.snapshot.effect(&key).is_some_and(|e: &Effect| !e.on) {
                match self.switch_effect(&key, true) {
                    Ok(()) => {}
                    Err(Fail::Error(why)) => tracing::debug!("Wave Link: {why:?}"),
                    Err(f) => return self.abandon(retry.cause, f),
                }
            }
        }
        if let Err(f) = self.read_lists(false) {
            return self.abandon(retry.cause, f);
        }
        let off = rearm::still_off(&retry.keys, &self.snapshot);
        self.after_pass(retry.cause, off, retry.rearmed, retry.missing, retry.left_out, retry.delays);
    }

    /// A re-arm that couldn't finish.
    fn abandon(&mut self, cause: Cause, fail: Fail) {
        self.busy = None;
        self.retry = None;
        let message = match &fail {
            Fail::Lost(_) => "Wave Link went away during the re-arm.".to_owned(),
            Fail::Mismatch(why) | Fail::Error(why) => why.clone(),
        };
        self.record(cause, Outcome::Failed, 0, Vec::new(), Vec::new(), message);
        self.failed(fail);
    }

    fn record(&mut self, cause: Cause, outcome: Outcome, rearmed: usize, stayed_off: Vec<String>, missing: Vec<String>, message: String) {
        let at_ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
        tracing::info!("Wave Link: {outcome:?}, {rearmed} effects re-armed: {message:?}");
        self.last = Some(Rearmed { at_ms, cause, outcome, rearmed, stayed_off, missing, message });
    }

    /// Puts the status where the card reads it. Requests still waiting show as
    /// asked: a re-arm as busy, the settings as set.
    fn publish(&self) {
        let mut status = self.status();
        let mut inner = lock(&self.shared.inner);
        for command in &inner.commands {
            match command {
                Command::Rearm => status.busy = Some(Busy::Rearming),
                Command::Auto(on) => status.auto_rearm = *on,
                Command::Excluded(excluded) => status.excluded.clone_from(excluded),
                Command::Trigger(_) | Command::Switch { .. } => {}
            }
        }
        status.mark();
        inner.status = status;
    }

    fn status(&self) -> Status {
        let now = Instant::now();
        let view = |key: EffectKey, e: &Effect| EffectView {
            wanted: self.wanted(&key).unwrap_or(e.on),
            key,
            name: e.name.clone(),
            on: e.on,
            supported: e.supported,
        };
        let channels = self
            .snapshot
            .channels
            .iter()
            .map(|c| ChannelView {
                id: c.id.clone(),
                name: c.name.clone(),
                rearm: true,
                effects: c.effects.iter().map(|e| view(EffectKey::channel(&c.id, &e.id), e)).collect(),
            })
            .collect();
        let inputs = self
            .snapshot
            .devices
            .iter()
            .flat_map(|d| d.inputs.iter().map(move |i| (d, i)))
            .map(|(d, i)| InputView {
                device: d.id.clone(),
                device_name: d.name.clone(),
                id: i.id.clone(),
                name: i.name.clone(),
                wave: d.wave,
                rearm: true,
                effects: i.effects.iter().map(|e| view(EffectKey::input(&d.id, &i.id, &e.id), e)).collect(),
            })
            .collect();
        let waiting = self.window.is_some() && self.settings.auto_rearm;
        let mut status = Status {
            supported: super::supported(),
            state: self.state,
            message: self.message.clone(),
            version: self.version.clone(),
            seen: self.settings.seen,
            auto_rearm: self.settings.auto_rearm,
            excluded: self.settings.excluded.clone(),
            channels,
            inputs,
            mixes: self.snapshot.mixes.clone(),
            busy: self.busy.or(waiting.then_some(Busy::Waiting)),
            window: self.window.as_ref().map(|w| WindowView { cause: w.cause, left_s: w.until.saturating_duration_since(now).as_secs() }),
            retry_in_s: self.retry.as_ref().map(|r| r.at.saturating_duration_since(now).as_secs()),
            last: self.last.clone(),
        };
        status.mark();
        status
    }
}
