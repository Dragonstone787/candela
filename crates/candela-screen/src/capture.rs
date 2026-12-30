//! The capture thread: grabs pictures at up to `max_fps`, turns them into small
//! frames, keeps the status and recovers from lost access with backoff.
//!
//! A game in exclusive fullscreen can take the screen away from desktop
//! duplication right after every reopen. The thread then switches to the
//! source's fallback API (Windows.Graphics.Capture) while that delivers, and goes
//! back once the game's window no longer covers the monitor, or after a while
//! ([`Apis`]). While neither captures, the last real picture is held, unless
//! nothing opens at all any more (the PC was locked): then it is let go.

use crate::backend::{self, Api, CaptureError, Foreground, Grab, Session};
use crate::pipeline::Processor;
use crate::{GRID_LONG_SIDE, TestPattern};
use candela_core::ScreenFrame;
use candela_core::screen::ScreenTarget;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// First retry after a failure; doubles up to [`RETRY_MAX`].
const RETRY_MIN: Duration = Duration::from_millis(100);
const RETRY_MAX: Duration = Duration::from_secs(2);
/// The longest wait between retries while the desktop can't be captured at all (a
/// locked PC): a try every two seconds for hours would open a graphics device each
/// time, for nothing. A short prompt is still over within the first quick tries.
const NO_ACCESS_RETRY_MAX: Duration = Duration::from_secs(15);
/// A capture counts as working again (the retries start from [`RETRY_MIN`]) once
/// it has run this long without being lost.
const STABLE: Duration = Duration::from_secs(2);
/// Lost this many times within [`FLAP_WINDOW`], the capture is flapping: some
/// fullscreen games take the screen away from desktop duplication right after
/// every reopen. The last real picture is kept then (the LEDs hold its colours
/// instead of fading and jumping back), the first picture of each reopen, stale
/// or black, isn't shown, and reopens slow down to [`RETRY_MAX`].
const FLAP_LOSSES: usize = 3;
const FLAP_WINDOW: Duration = Duration::from_secs(10);
/// A held picture is let go when no capture could be opened for this long: the PC
/// is locked, or the monitor is gone, for hours maybe. A game that takes the
/// screen away lets it open each time, and a prompt is over sooner.
const HOLD_UNOPENED: Duration = FLAP_WINDOW;
/// Retry interval when the platform can't capture at all.
const UNSUPPORTED_RETRY: Duration = Duration::from_secs(30);
/// Back on the primary API after the fallback, it is lost within this time: the
/// fallback is switched to again right away.
const PROBATION: Duration = Duration::from_secs(10);
/// The fallback is kept at most this long while the window in front still covers
/// the monitor; then the primary is tried again (the game may have left
/// exclusive fullscreen, and desktop duplication costs less and shows no border).
const FALLBACK_KEEP: Duration = Duration::from_secs(300);
/// How often the fallback looks at the window in front.
const FALLBACK_CHECK: Duration = Duration::from_secs(2);
/// A fallback that showed no picture this long after opening has failed. Black
/// ones don't count until it has shown another: a game it can't see either may
/// come out black, and the last real picture stays held meanwhile.
const FALLBACK_FIRST: Duration = Duration::from_secs(3);
/// After the fallback failed, it isn't tried again for this long.
const FALLBACK_RETRY: Duration = Duration::from_secs(60);
/// Lost captures are logged at most this often, with how many there were.
const LOSS_LOG_EVERY: Duration = Duration::from_secs(5);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Where pictures come from.
#[derive(Clone, Debug, Default)]
pub enum CaptureSource {
    /// The operating system's capture API (DXGI desktop duplication on Windows).
    #[default]
    Native,
    /// Synthetic pictures; works everywhere.
    TestPattern(TestPattern),
}

impl CaptureSource {
    /// The monitors this source can capture, for `GET /api/screens`. Native
    /// listing takes a few milliseconds on Windows: call it from a blocking task.
    pub fn monitors(&self) -> Vec<crate::MonitorInfo> {
        match self {
            CaptureSource::Native => crate::list_monitors(),
            CaptureSource::TestPattern(pattern) => vec![pattern.monitor()],
        }
    }
}

/// What to capture.
#[derive(Clone, Debug)]
pub struct CaptureConfig {
    /// The monitor: by its id from [`list_monitors`](crate::list_monitors) while
    /// it is connected, else by its index. Resolved whenever the capture (re)opens,
    /// so a monitor plugged in meanwhile doesn't switch the picture.
    pub target: ScreenTarget,
    /// Most frames per second to capture (clamped to 1..=240; 30 is plenty).
    pub max_fps: f32,
    pub source: CaptureSource,
}

impl CaptureConfig {
    /// Native capture of `target` (a capture index converts).
    pub fn native(target: impl Into<ScreenTarget>, max_fps: f32) -> Self {
        Self {
            target: target.into(),
            max_fps,
            source: CaptureSource::Native,
        }
    }
}

/// `capture.state` in `GET /api/screens`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureState {
    /// No layer uses the screen, so nothing is captured.
    Idle,
    /// Capturing (also while waiting for the first picture).
    Ok,
    /// The picture is all black, for example protected video.
    Black,
    /// Capture failed or access was lost; retrying.
    Lost,
    /// No capture backend on this platform.
    Unsupported,
}

/// The `capture` object of `GET /api/screens`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CaptureStatus {
    /// A capture thread is running.
    pub active: bool,
    /// The capture index of the monitor captured (the one asked for until the
    /// capture opens).
    pub screen: Option<u32>,
    /// The stable id of the monitor captured, once the capture is open.
    pub screen_id: Option<String>,
    /// Pictures per second (new or confirmed unchanged), over the last second.
    pub fps: f32,
    pub state: CaptureState,
    /// `dxgi` (desktop duplication) or `wgc` (Windows.Graphics.Capture, while a
    /// game keeps taking the screen away from desktop duplication) on Windows,
    /// `test_pattern` (or `test_pattern_fallback`) for the test pattern; `null`
    /// while none could be opened.
    pub backend: Option<String>,
    pub error: Option<String>,
}

impl CaptureStatus {
    /// The status while nothing is captured.
    pub fn idle() -> Self {
        Self {
            active: false,
            screen: None,
            screen_id: None,
            fps: 0.0,
            state: CaptureState::Idle,
            backend: None,
            error: None,
        }
    }
}

/// The latest picture and the status, changed together.
struct Latest {
    frame: Option<Arc<ScreenFrame>>,
    status: CaptureStatus,
}

/// State shared between a [`Capture`] handle and its thread.
struct Shared {
    stop: AtomicBool,
    sleep: Mutex<()>,
    wake: Condvar,
    latest: Mutex<Latest>,
}

impl Shared {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    fn request_stop(&self) {
        self.stop.store(true, Ordering::Release);
        let _guard = lock(&self.sleep);
        self.wake.notify_all();
    }

    /// Sleeps until `deadline`; returns early when stopped.
    fn sleep_until(&self, deadline: Instant) {
        let mut guard = lock(&self.sleep);
        while !self.stopped() {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            guard = self
                .wake
                .wait_timeout(guard, deadline - now)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}

/// A running capture of one monitor on its own thread.
///
/// Every method returns at once, so the render thread can use it. Dropping it
/// stops the thread without waiting; it exits within about one frame and releases
/// the monitor before another native capture starts.
pub struct Capture {
    target: ScreenTarget,
    max_fps: f32,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Capture {
    /// Starts capturing. Problems (no such monitor, lost access, unsupported
    /// platform) show up in [`Capture::status`]; the thread keeps retrying.
    pub fn start(config: CaptureConfig) -> Self {
        let max_fps = if config.max_fps.is_finite() {
            config.max_fps.clamp(1.0, 240.0)
        } else {
            30.0
        };
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            sleep: Mutex::new(()),
            wake: Condvar::new(),
            latest: Mutex::new(Latest {
                frame: None,
                status: CaptureStatus {
                    active: true,
                    screen: Some(config.target.index),
                    screen_id: None,
                    fps: 0.0,
                    state: CaptureState::Ok,
                    backend: None,
                    error: None,
                },
            }),
        });
        let worker = Worker {
            shared: shared.clone(),
            target: config.target.clone(),
            interval: Duration::from_secs_f32(1.0 / max_fps),
            source: config.source,
        };
        let thread = std::thread::Builder::new()
            .name(format!("screen-capture-{}", config.target.index))
            .spawn(move || worker.run());
        let thread = match thread {
            Ok(t) => Some(t),
            Err(e) => {
                let s = &mut lock(&shared.latest).status;
                s.active = false;
                s.state = CaptureState::Lost;
                s.error = Some(format!("starting the capture thread: {e}"));
                None
            }
        };
        Self {
            target: config.target,
            max_fps,
            shared,
            thread,
        }
    }

    /// The monitor this capture was asked for.
    pub fn target(&self) -> &ScreenTarget {
        &self.target
    }

    pub fn max_fps(&self) -> f32 {
        self.max_fps
    }

    /// The latest picture, or `None` while there is none (starting, lost,
    /// unsupported). A static screen keeps its last picture. Cheap: an `Arc` clone.
    pub fn frame(&self) -> Option<Arc<ScreenFrame>> {
        lock(&self.shared.latest).frame.clone()
    }

    pub fn status(&self) -> CaptureStatus {
        lock(&self.shared.latest).status.clone()
    }

    /// The latest picture and the status at the same moment.
    pub fn snapshot(&self) -> (Option<Arc<ScreenFrame>>, CaptureStatus) {
        let latest = lock(&self.shared.latest);
        (latest.frame.clone(), latest.status.clone())
    }

    /// Stops and waits for the thread to finish (normally within one frame).
    pub fn stop(mut self) {
        self.shared.request_stop();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.shared.request_stop();
    }
}

/// Native sessions never overlap (DXGI allows one duplication of an output per
/// process, and two requests may name the same monitor differently, by id and by
/// index): each native capture thread holds this gate while it runs, so a new
/// capture opens only once the one it replaces has let go.
static NATIVE_GATE: Mutex<()> = Mutex::new(());

/// Exponential retry delays.
#[derive(Default)]
struct Backoff {
    failures: u32,
}

impl Backoff {
    fn next(&mut self) -> Duration {
        self.next_up_to(RETRY_MAX)
    }

    /// The next wait, doubling up to `max`.
    fn next_up_to(&mut self, max: Duration) -> Duration {
        let delay = RETRY_MIN * 2u32.pow(self.failures.min(10));
        self.failures = self.failures.saturating_add(1);
        delay.min(max)
    }

    /// The wait after failing to open a capture with `e`.
    fn after(&mut self, e: &CaptureError) -> Duration {
        match e {
            CaptureError::Unsupported(_) => UNSUPPORTED_RETRY,
            CaptureError::NoAccess { .. } => self.next_up_to(NO_ACCESS_RETRY_MAX),
            CaptureError::Lost { .. } => self.next(),
        }
    }

    fn reset(&mut self) {
        self.failures = 0;
    }
}

/// When the capture was lost within the last [`FLAP_WINDOW`].
#[derive(Default)]
struct Losses {
    at: std::collections::VecDeque<Instant>,
}

impl Losses {
    fn add(&mut self, now: Instant) {
        self.at.push_back(now);
        self.forget(now);
    }

    fn forget(&mut self, now: Instant) {
        while self.at.front().is_some_and(|t| now.saturating_duration_since(*t) > FLAP_WINDOW) {
            self.at.pop_front();
        }
    }

    /// Lost at least [`FLAP_LOSSES`] times within [`FLAP_WINDOW`] before `now`.
    fn flapping(&mut self, now: Instant) -> bool {
        self.forget(now);
        self.at.len() >= FLAP_LOSSES
    }
}

/// Counts pictures and reports a rate about once a second.
struct FpsMeter {
    since: Instant,
    count: u32,
}

impl FpsMeter {
    fn poll(&mut self) -> Option<f32> {
        let elapsed = self.since.elapsed();
        if elapsed < Duration::from_secs(1) {
            return None;
        }
        let fps = self.count as f32 / elapsed.as_secs_f32();
        self.since = Instant::now();
        self.count = 0;
        Some(fps)
    }
}

/// Why the capture changes API, for the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Switch {
    /// To the fallback: the primary keeps being lost, was lost again soon after
    /// coming back, or can't be opened.
    ToFallback,
    /// Back to the primary: the window that covered the monitor is gone.
    WindowGone,
    /// Back to the primary after [`FALLBACK_KEEP`], to try it again.
    Retry,
    /// Back to the primary: the fallback can't open, delivered no picture, or
    /// keeps being lost too.
    FallbackFailed,
}

impl Switch {
    fn why(self) -> &'static str {
        match self {
            Switch::ToFallback => "lost again and again",
            Switch::WindowGone => "the window that covered the monitor is gone",
            Switch::Retry => "time to try the other again",
            Switch::FallbackFailed => "it doesn't capture either",
        }
    }
}

/// Which API the capture uses and when that changes: the primary until it keeps
/// being lost, then the fallback while that delivers, then the primary again
/// once the window that covered the monitor is gone or after
/// [`FALLBACK_KEEP`] (only the latter when the primary couldn't be opened at all).
/// A fallback that fails is given up for [`FALLBACK_RETRY`]
/// (for good where it can't capture at all).
struct Apis {
    /// The source has a fallback.
    has_fallback: bool,
    api: Api,
    /// When the API last changed.
    since: Instant,
    /// When the fallback last looked at the window in front.
    checked: Instant,
    /// The fallback isn't tried again before then.
    blocked: Option<Instant>,
    /// The fallback can't capture on this system.
    unsupported: bool,
    /// The fallback's own losses.
    fallback_losses: Losses,
    /// Back on the primary until then: one loss switches to the fallback again.
    probation: Option<Instant>,
    /// Back on the primary while the window still covered the monitor: the next
    /// primary session's first picture is likely stale, as a flapping one's is.
    distrust_first: bool,
    /// The fallback is in use because the primary can't be opened, not because a
    /// window took the screen away: that window's end is no reason to go back.
    stay: bool,
}

impl Apis {
    fn new(has_fallback: bool, now: Instant) -> Self {
        Self {
            has_fallback,
            api: Api::Primary,
            since: now,
            checked: now,
            blocked: None,
            unsupported: false,
            fallback_losses: Losses::default(),
            probation: None,
            distrust_first: false,
            stay: false,
        }
    }

    fn switch(&mut self, api: Api, now: Instant) {
        self.api = api;
        self.since = now;
        self.checked = now;
    }

    /// Whether the fallback may be tried now.
    fn fallback_ready(&self, now: Instant) -> bool {
        self.has_fallback && !self.unsupported && self.blocked.is_none_or(|until| now >= until)
    }

    /// The primary was lost; `flapping`: again and again. Switches to the
    /// fallback when that may be tried.
    fn primary_lost(&mut self, now: Instant, flapping: bool) -> Option<Switch> {
        let probation = self.probation.is_some_and(|until| now < until);
        if self.api != Api::Primary || !(flapping || probation) || !self.fallback_ready(now) {
            return None;
        }
        self.probation = None;
        self.distrust_first = false;
        self.stay = false;
        self.fallback_losses = Losses::default();
        self.switch(Api::Fallback, now);
        Some(Switch::ToFallback)
    }

    /// The primary couldn't be opened `failures` times in a row (about 3 s for
    /// five), and not because the PC is locked or a prompt is up.
    fn primary_unopened(&mut self, now: Instant, failures: u32) -> Option<Switch> {
        let again = self.stay && self.probation.is_some_and(|until| now < until);
        if failures < 5 && !again {
            return None;
        }
        let switch = self.primary_lost(now, true)?;
        self.stay = true;
        Some(switch)
    }

    /// The fallback failed (`unsupported`: it can't capture on this system at
    /// all): back to the primary, and the fallback rests. The game is likely
    /// still there, so the primary's first picture isn't trusted.
    fn give_up_fallback(&mut self, now: Instant, unsupported: bool) -> Switch {
        self.unsupported |= unsupported;
        self.blocked = Some(now + FALLBACK_RETRY);
        self.probation = None;
        self.distrust_first = true;
        self.switch(Api::Primary, now);
        Switch::FallbackFailed
    }

    /// A fallback session was lost. Gives the fallback up when it is lost again
    /// and again too.
    fn fallback_lost(&mut self, now: Instant) -> Option<Switch> {
        self.fallback_losses.add(now);
        self.fallback_losses
            .flapping(now)
            .then(|| self.give_up_fallback(now, false))
    }

    /// On the fallback, after each grab: whether to go back to the primary now.
    /// `opened` and `shown`: when the session opened and whether it has shown a
    /// picture (see [`FALLBACK_FIRST`]); `covers`: whether the window in front
    /// still covers the monitor (`None`: can't tell), asked every
    /// [`FALLBACK_CHECK`].
    fn check(
        &mut self,
        now: Instant,
        opened: Instant,
        shown: bool,
        covers: impl FnOnce() -> Option<bool>,
    ) -> Option<Switch> {
        if self.api != Api::Fallback {
            return None;
        }
        if !shown && now.saturating_duration_since(opened) >= FALLBACK_FIRST {
            return Some(self.give_up_fallback(now, false));
        }
        if now.saturating_duration_since(self.checked) < FALLBACK_CHECK {
            return None;
        }
        self.checked = now;
        let back = if !self.stay && covers() == Some(false) {
            Switch::WindowGone
        } else if now.saturating_duration_since(self.since) >= FALLBACK_KEEP {
            Switch::Retry
        } else {
            return None;
        };
        self.distrust_first = back == Switch::Retry;
        self.probation = Some(now + PROBATION);
        self.switch(Api::Primary, now);
        Some(back)
    }
}

/// Lost captures logged at most once per [`LOSS_LOG_EVERY`]: a game that takes
/// the screen away several times a second gives a line every few seconds, with
/// how many losses it stands for.
#[derive(Default)]
struct LossLog {
    last: Option<Instant>,
    count: u32,
}

impl LossLog {
    /// Counts a loss at `now`; `Some(n)` when a line is due, for the `n` losses
    /// since the last one.
    fn due(&mut self, now: Instant) -> Option<u32> {
        self.count = self.count.saturating_add(1);
        if self
            .last
            .is_some_and(|t| now.saturating_duration_since(t) < LOSS_LOG_EVERY)
        {
            return None;
        }
        self.last = Some(now);
        Some(std::mem::take(&mut self.count))
    }
}

/// What a lost session leaves for the log.
struct Lost<'a> {
    backend: &'static str,
    error: &'a CaptureError,
    /// How long the session lived and how many pictures it delivered.
    lived: Duration,
    pictures: u64,
    foreground: Option<&'a Foreground>,
}

impl Lost<'_> {
    fn describe(&self) -> String {
        let code = self
            .error
            .code()
            .map(|c| format!(" [{:#010X}]", c as u32))
            .unwrap_or_default();
        let front = self
            .foreground
            .map_or_else(|| "no window".to_string(), Foreground::describe);
        format!(
            "{}{code} ({}) after {} ms and {} picture{}; in front: {front}",
            self.error.message(),
            self.backend,
            self.lived.as_millis(),
            self.pictures,
            if self.pictures == 1 { "" } else { "s" }
        )
    }
}

struct Worker {
    shared: Arc<Shared>,
    target: ScreenTarget,
    interval: Duration,
    source: CaptureSource,
}

impl Worker {
    fn run(self) {
        let _turn = matches!(self.source, CaptureSource::Native).then(|| lock(&NATIVE_GATE));
        let clock = Instant::now();
        let mut processor = Processor::new(self.target.index, GRID_LONG_SIDE);
        let mut session: Option<Box<dyn Session>> = None;
        let mut backoff = Backoff::default();
        let mut meter = FpsMeter {
            since: clock,
            count: 0,
        };
        // When the primary API was lost lately, which API is in use, and the
        // losses not logged yet.
        let mut losses = Losses::default();
        let mut apis = Apis::new(backend::has_fallback(&self.source), clock);
        let mut loss_log = LossLog::default();
        let mut unopened = 0u32;
        // When the session was opened, how many pictures it delivered and whether
        // it has shown one (see FALLBACK_FIRST).
        let mut opened = clock;
        let mut pictures = 0u64;
        let mut shown = false;
        // The last picture that wasn't the first of a primary session: what a
        // flapping capture holds; whether it is held (until a session shows
        // another); and the window in front at the last loss, which names the game.
        let mut steady: Option<Arc<ScreenFrame>> = None;
        let mut holding = false;
        let mut front: Option<Foreground> = None;
        while !self.shared.stopped() {
            let Some(active) = session.as_mut() else {
                match backend::open(&self.source, &self.target, apis.api) {
                    Ok(s) => {
                        unopened = 0;
                        opened = Instant::now();
                        pictures = 0;
                        shown = false;
                        // The monitor the target means now, which a reopen after a
                        // monitor was plugged in finds again by its id.
                        let monitors = s.monitors();
                        let id = monitors
                            .as_ref()
                            .and_then(|m| m.get(s.screen() as usize).cloned());
                        processor.set_monitor(s.screen(), monitors);
                        let status = &mut lock(&self.shared.latest).status;
                        status.backend = Some(s.backend().to_string());
                        status.screen = Some(s.screen());
                        status.screen_id = id;
                        if status.error.take().is_some() {
                            tracing::info!(screen = s.screen(), backend = s.backend(), "screen capture recovered");
                        }
                        // Capturing again; the first picture follows.
                        status.state = CaptureState::Ok;
                        meter = FpsMeter {
                            since: Instant::now(),
                            count: 0,
                        };
                        session = Some(s);
                    }
                    Err(e) if apis.api == Api::Fallback => {
                        // The fallback can't capture this either: back to the
                        // primary, whose losses keep the last real picture held.
                        let unsupported = matches!(e, CaptureError::Unsupported(_));
                        let switch = apis.give_up_fallback(Instant::now(), unsupported);
                        let why = format!("it can't open: {}", e.message());
                        self.switched(switch, Api::Fallback, &why, None);
                    }
                    Err(e) => {
                        let now = Instant::now();
                        if !matches!(e, CaptureError::NoAccess { .. }) {
                            unopened += 1;
                            if let Some(switch) = apis.primary_unopened(now, unopened) {
                                unopened = 0;
                                self.switched(switch, Api::Primary, e.message(), None);
                                continue;
                            }
                        }
                        let wait = backoff.after(&e);
                        holding = (holding || losses.flapping(now))
                            && now.saturating_duration_since(opened) <= HOLD_UNOPENED;
                        self.failed(e, holding.then(|| steady.clone()), front.as_ref());
                        self.shared.sleep_until(Instant::now() + wait);
                    }
                }
                continue;
            };
            let started = Instant::now();
            if started.saturating_duration_since(opened) >= STABLE {
                backoff.reset();
            }
            match active.grab(self.interval) {
                Ok(Grab::Frame(raw)) => {
                    pictures += 1;
                    // The first picture of a primary session that keeps being lost
                    // is stale or black, not the game: the last real one stays.
                    let first = pictures == 1;
                    let suspect = first
                        && apis.api == Api::Primary
                        && (losses.flapping(started) || apis.distrust_first);
                    apis.distrust_first = false;
                    if !suspect {
                        let frame = Arc::new(processor.process(&raw, clock.elapsed().as_secs_f64()));
                        // The fallback took over from a primary that kept being
                        // lost: until it shows something, a black picture is more
                        // likely a game it can't see either than a dark scene.
                        let fallback = apis.api == Api::Fallback;
                        if !fallback || shown || !frame.is_black() {
                            shown = true;
                            holding = false;
                            if !first || fallback {
                                steady = Some(Arc::clone(&frame));
                            }
                            self.publish(frame);
                            meter.count += 1;
                        }
                    }
                }
                Ok(Grab::Unchanged) => {
                    if lock(&self.shared.latest).frame.is_some() {
                        meter.count += 1;
                    }
                }
                Err(e) => {
                    let now = Instant::now();
                    front = active.foreground(true);
                    let lost = Lost {
                        backend: active.backend(),
                        error: &e,
                        lived: now.saturating_duration_since(opened),
                        pictures,
                        foreground: front.as_ref(),
                    };
                    if let Some(count) = loss_log.due(now) {
                        tracing::info!(
                            screen = self.target.index,
                            losses = count,
                            "screen capture lost: {}",
                            lost.describe()
                        );
                    }
                    session = None;
                    match apis.api {
                        Api::Primary => {
                            losses.add(now);
                            let flapping = losses.flapping(now);
                            let switch = apis.primary_lost(now, flapping);
                            // Lost again and again, or again soon after coming back
                            // from the fallback: the last real picture stays until
                            // a session shows another.
                            holding |= flapping || switch.is_some();
                            self.failed(e, holding.then(|| steady.clone()), front.as_ref());
                            if let Some(switch) = switch {
                                self.switched(switch, Api::Primary, switch.why(), front.as_ref());
                                // The fallback opens right away.
                                continue;
                            }
                        }
                        Api::Fallback => {
                            // The primary is the one that kept being lost: the last
                            // real picture stays held.
                            holding = true;
                            self.failed(e, Some(steady.clone()), front.as_ref());
                            if apis.fallback_lost(now).is_some() {
                                self.switched(
                                    Switch::FallbackFailed,
                                    Api::Fallback,
                                    "lost again and again too",
                                    front.as_ref(),
                                );
                            }
                        }
                    }
                    self.shared.sleep_until(now + backoff.next());
                    continue;
                }
            }
            let covers = || active.foreground(false).map(|f| f.covers);
            if let Some(switch) = apis.check(started, opened, shown, covers) {
                let lived = started.saturating_duration_since(opened).as_secs();
                let s = if pictures == 1 { "" } else { "s" };
                let why = match switch {
                    Switch::FallbackFailed if pictures == 0 => format!("no picture from it in {lived} s"),
                    Switch::FallbackFailed => format!("only black pictures from it, {pictures} in {lived} s"),
                    other => format!("{}; it gave {pictures} picture{s} in {lived} s", other.why()),
                };
                self.switched(switch, Api::Fallback, &why, None);
                session = None;
                // Without the game the primary starts afresh; while it is there,
                // the primary is likely lost again soon.
                if switch == Switch::WindowGone {
                    losses = Losses::default();
                }
                continue;
            }
            if let Some(fps) = meter.poll() {
                lock(&self.shared.latest).status.fps = fps;
            }
            self.shared.sleep_until(started + self.interval);
        }
        // Release the OS capture before the gate lets the next capture in.
        drop(session);
        lock(&self.shared.latest).status.active = false;
    }

    /// Logs a change of API (once per change): from `from` to the other one,
    /// and why.
    fn switched(&self, switch: Switch, from: Api, why: &str, foreground: Option<&Foreground>) {
        let to = match from {
            Api::Primary => Api::Fallback,
            Api::Fallback => Api::Primary,
        };
        let front = foreground.map(|f| format!("; in front: {}", f.describe()));
        tracing::warn!(
            screen = self.target.index,
            ?switch,
            "screen capture switches from {} to {} ({why}){}",
            backend::name(&self.source, from),
            backend::name(&self.source, to),
            front.unwrap_or_default()
        );
    }

    fn publish(&self, frame: Arc<ScreenFrame>) {
        let state = if frame.is_black() {
            CaptureState::Black
        } else {
            CaptureState::Ok
        };
        let mut latest = lock(&self.shared.latest);
        latest.frame = Some(frame);
        latest.status.state = state;
    }

    /// The capture failed. `keep` is set while the last real picture is held (it
    /// is lost again and again, see [`FLAP_LOSSES`]): the picture to hold.
    /// `foreground`: the window in front then, which names the game taking the
    /// screen away.
    fn failed(
        &self,
        e: CaptureError,
        keep: Option<Option<Arc<ScreenFrame>>>,
        foreground: Option<&Foreground>,
    ) {
        let flapping = keep.is_some();
        let (state, message) = match e {
            CaptureError::Unsupported(m) => (CaptureState::Unsupported, m),
            CaptureError::Lost { message: m, .. } if flapping => {
                let game = match foreground {
                    Some(f) if f.covers && !f.process.is_empty() => format!(
                        "{} fills the screen in exclusive fullscreen and keeps taking it away",
                        f.process
                    ),
                    Some(f) if f.covers => {
                        "a window in exclusive fullscreen keeps taking the screen away".into()
                    }
                    _ => "a fullscreen game may keep taking the screen away".into(),
                };
                (
                    CaptureState::Lost,
                    format!(
                        "{m}, again and again: {game}; the last colours are held while Candela tries \
                         another way to capture it"
                    ),
                )
            }
            CaptureError::Lost { message: m, .. } | CaptureError::NoAccess { message: m, .. } => (CaptureState::Lost, m),
        };
        let mut latest = lock(&self.shared.latest);
        // No picture now: the effect holds its colours and fades out slowly. A
        // flapping capture holds its last real picture instead.
        latest.frame = match keep {
            Some(frame) if state != CaptureState::Unsupported => frame,
            _ => None,
        };
        let s = &mut latest.status;
        if s.error.as_deref() != Some(message.as_str()) {
            tracing::warn!(screen = self.target.index, id = ?self.target.id, "screen capture: {message}");
        }
        if state == CaptureState::Unsupported {
            s.backend = None;
        }
        s.state = state;
        s.error = Some(message);
        s.fps = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TestScene;

    fn pattern(script: &[(TestScene, u64)]) -> CaptureSource {
        let script = script
            .iter()
            .map(|&(s, ms)| (s, Duration::from_millis(ms)))
            .collect();
        CaptureSource::TestPattern(TestPattern {
            width: 128,
            height: 72,
            ..TestPattern::new(script)
        })
    }

    #[test]
    fn status_serialises_like_the_api() {
        let json = serde_json::to_value(CaptureStatus::idle()).unwrap();
        assert_eq!(
            json,
            serde_json::json!({ "active": false, "screen": null, "screen_id": null, "fps": 0.0,
                                "state": "idle", "backend": null, "error": null })
        );
        assert_eq!(
            serde_json::to_value(CaptureState::Unsupported).unwrap(),
            "unsupported"
        );
    }

    #[test]
    fn backoff_doubles_up_to_a_limit() {
        let mut b = Backoff::default();
        let delays: Vec<_> = (0..8).map(|_| b.next().as_millis()).collect();
        assert_eq!(delays, [100, 200, 400, 800, 1600, 2000, 2000, 2000]);
        b.reset();
        assert_eq!(b.next(), RETRY_MIN);
    }

    #[test]
    fn a_locked_pc_is_asked_less_and_less_often() {
        let mut b = Backoff::default();
        let denied = CaptureError::NoAccess { message: "locked".into(), code: None };
        let delays: Vec<_> = (0..10).map(|_| b.after(&denied).as_millis()).collect();
        assert_eq!(delays, [100, 200, 400, 800, 1600, 3200, 6400, 12800, 15000, 15000]);
        // Any other loss keeps the quick retries, and what can't capture waits long.
        let mut b = Backoff::default();
        let lost = CaptureError::lost("mode change");
        assert!((0..10).all(|_| b.after(&lost) <= RETRY_MAX));
        assert_eq!(b.after(&CaptureError::Unsupported("no".into())), UNSUPPORTED_RETRY);
    }

    #[test]
    fn states_follow_the_picture_and_capture_loss() {
        let source = pattern(&[
            (TestScene::Edges, 1200),
            (TestScene::Black, 1200),
            (TestScene::Lost, 1200),
            (TestScene::Edges, 600_000),
        ]);
        let capture = Capture::start(CaptureConfig {
            target: 0.into(),
            max_fps: 60.0,
            source,
        });
        let mut states = vec![CaptureState::Ok];
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline && states.len() < 4 {
            let (frame, status) = capture.snapshot();
            match status.state {
                CaptureState::Lost => {
                    assert!(frame.is_none(), "no picture while lost");
                    assert!(status.error.is_some());
                }
                CaptureState::Black => assert!(frame.is_some_and(|f| f.is_black())),
                _ => assert!(frame.is_none_or(|f| !f.is_black())),
            }
            assert!(matches!(
                status.backend.as_deref(),
                None | Some("test_pattern")
            ));
            if states.last() != Some(&status.state) {
                states.push(status.state);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        use CaptureState::*;
        assert_eq!(states, [Ok, Black, Lost, Ok]);
        // Open again; its first picture comes a moment later.
        while capture.frame().is_none() {
            assert!(Instant::now() < deadline, "no picture after the loss");
            std::thread::sleep(Duration::from_millis(5));
        }
        let started = Instant::now();
        capture.stop();
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "stops promptly"
        );
    }

    #[test]
    fn a_capture_lost_again_and_again_holds_its_last_real_picture() {
        // A real picture, then a fullscreen game that takes the screen away right
        // after every reopen (each reopen gives one black picture first), and
        // that the fallback can't capture either.
        let capture = Capture::start(CaptureConfig {
            target: 0.into(),
            max_fps: 60.0,
            source: pattern(&[(TestScene::Edges, 800), (TestScene::Flapping, 600_000)]),
        });
        let deadline = Instant::now() + Duration::from_secs(30);
        // Flapping: the status says so and names the game, and the picture is the
        // last real one.
        loop {
            let (frame, status) = capture.snapshot();
            if status.error.as_deref().is_some_and(|e| e.contains("again and again")) {
                assert_eq!(status.state, CaptureState::Lost);
                let error = status.error.unwrap();
                assert!(error.contains("game.exe fills the screen"), "{error}");
                let frame = frame.expect("the last real picture is held");
                assert!(!frame.is_black());
                break;
            }
            assert!(Instant::now() < deadline, "never flapping: {status:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
        // From then on the reopens' black pictures never show, and the held
        // picture stays: the fallback was tried and failed.
        let held = capture.frame().expect("held").seq();
        let until = Instant::now() + Duration::from_secs(5);
        while Instant::now() < until {
            let (frame, status) = capture.snapshot();
            let frame = frame.expect("still held");
            assert!(!frame.is_black(), "{status:?}");
            assert_eq!(frame.seq(), held);
            assert_ne!(status.backend.as_deref(), Some("test_pattern_fallback"));
            std::thread::sleep(Duration::from_millis(5));
        }
        capture.stop();
    }

    #[test]
    fn a_held_picture_is_let_go_once_nothing_opens_any_more() {
        // A game that keeps taking the screen away, then the PC is locked.
        let capture = Capture::start(CaptureConfig {
            target: 0.into(),
            max_fps: 60.0,
            source: pattern(&[
                (TestScene::Edges, 800),
                (TestScene::Flapping, 2500),
                (TestScene::Locked, 600_000),
            ]),
        });
        let deadline = Instant::now() + Duration::from_secs(30);
        let wait = |what: &str, done: &dyn Fn(&Option<Arc<ScreenFrame>>, &CaptureStatus) -> bool| loop {
            let (frame, status) = capture.snapshot();
            if done(&frame, &status) {
                return Instant::now();
            }
            assert!(Instant::now() < deadline, "{what}: {status:?}");
            std::thread::sleep(Duration::from_millis(5));
        };
        let error = |s: &CaptureStatus, text: &str| s.error.as_deref().is_some_and(|e| e.contains(text));
        wait("never held", &|f, s| f.is_some() && error(s, "again and again"));
        // Locked: held at first, as over a prompt, then let go for good, so the
        // effect fades out as it does for any locked PC.
        let locked = wait("never locked", &|f, s| f.is_some() && error(s, "locked"));
        let gone = wait("held for ever", &|f, _| f.is_none());
        let held = gone - locked;
        assert!(held > HOLD_UNOPENED / 3 && held < HOLD_UNOPENED + NO_ACCESS_RETRY_MAX, "held {held:?}");
        assert_eq!(capture.status().state, CaptureState::Lost);
        capture.stop();
    }

    #[test]
    fn a_game_only_the_fallback_captures_switches_to_it_and_back() {
        // A real picture, a game that only the fallback captures, then the
        // desktop again (the game's window no longer covers the monitor).
        let capture = Capture::start(CaptureConfig {
            target: 0.into(),
            max_fps: 60.0,
            source: pattern(&[
                (TestScene::Edges, 800),
                (TestScene::FullscreenGame, 5000),
                (TestScene::Edges, 600_000),
            ]),
        });
        let deadline = Instant::now() + Duration::from_secs(20);
        // The fallback takes over and delivers the game, live.
        let mut seen = Vec::new();
        while seen.len() < 10 {
            let (frame, status) = capture.snapshot();
            if status.backend.as_deref() == Some("test_pattern_fallback")
                && let Some(frame) = frame
                && seen.last() != Some(&frame.seq())
            {
                assert_eq!(status.state, CaptureState::Ok, "{status:?}");
                assert!(status.error.is_none(), "{status:?}");
                assert!(!frame.is_black());
                seen.push(frame.seq());
            }
            assert!(Instant::now() < deadline, "no pictures from the fallback: {status:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
        // Once the game's window is gone, desktop duplication's stand-in is back
        // with the desktop (the edges: top red, right green, bottom blue).
        loop {
            let (frame, status) = capture.snapshot();
            if status.backend.as_deref() == Some("test_pattern")
                && let Some(frame) = frame
                && frame.pixel(32, 0) == [1.0, 0.0, 0.0]
                && frame.pixel(63, 18) == [0.0, 1.0, 0.0]
                && frame.pixel(32, 35) == [0.0, 0.0, 1.0]
            {
                assert_eq!(status.state, CaptureState::Ok);
                break;
            }
            assert!(Instant::now() < deadline, "never back: {status:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
        capture.stop();
    }

    #[test]
    fn a_game_the_fallback_sees_only_as_black_keeps_the_held_picture() {
        // A real picture, then a game the primary keeps losing and the fallback
        // sees only as black pictures.
        let capture = Capture::start(CaptureConfig {
            target: 0.into(),
            max_fps: 60.0,
            source: pattern(&[(TestScene::Edges, 800), (TestScene::UnseenGame, 600_000)]),
        });
        let deadline = Instant::now() + Duration::from_secs(30);
        // The fallback is tried, with the last real picture held.
        let held = loop {
            let (frame, status) = capture.snapshot();
            if status.backend.as_deref() == Some("test_pattern_fallback") {
                break frame.expect("the last real picture is held");
            }
            assert!(Instant::now() < deadline, "the fallback never tried: {status:?}");
            std::thread::sleep(Duration::from_millis(5));
        };
        assert!(!held.is_black());
        // Its black pictures never show, and after FALLBACK_FIRST it is given up.
        let tried = Instant::now();
        loop {
            let (frame, status) = capture.snapshot();
            assert_eq!(frame.map(|f| f.seq()), Some(held.seq()), "{status:?}");
            if status.backend.as_deref() == Some("test_pattern") {
                break;
            }
            assert!(Instant::now() < deadline, "never given up: {status:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(tried.elapsed() >= FALLBACK_FIRST / 2, "not before it had a chance");
        // Back on the primary, which keeps being lost: still held, the game named.
        loop {
            let (frame, status) = capture.snapshot();
            assert_eq!(frame.map(|f| f.seq()), Some(held.seq()), "{status:?}");
            if let Some(error) = status.error.as_deref()
                && error.contains("again and again")
            {
                assert!(error.contains("game.exe fills the screen"), "{error}");
                break;
            }
            assert!(Instant::now() < deadline, "never flapping: {status:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
        capture.stop();
    }

    #[test]
    fn apis_switch_to_the_fallback_while_the_primary_flaps() {
        let t0 = Instant::now();
        let s = Duration::from_secs;
        let mut a = Apis::new(true, t0);
        assert_eq!(a.primary_lost(t0, false), None, "one loss isn't flapping");
        assert_eq!(a.primary_lost(t0, true), Some(Switch::ToFallback));
        assert_eq!(a.api, Api::Fallback);
        // Delivering, with the game's window in front: kept, looked at every
        // FALLBACK_CHECK.
        let asked = std::cell::Cell::new(0);
        let covered = |c| {
            asked.set(asked.get() + 1);
            Some(c)
        };
        assert_eq!(a.check(t0 + s(1), t0, true, || covered(true)), None);
        assert_eq!(a.check(t0 + s(2), t0, true, || covered(true)), None);
        assert_eq!(a.check(t0 + s(3), t0, true, || covered(true)), None);
        assert_eq!(asked.get(), 1, "not on every picture");
        // The window is gone: back to the primary, on probation.
        assert_eq!(
            a.check(t0 + s(5), t0, true, || covered(false)),
            Some(Switch::WindowGone)
        );
        assert_eq!(a.api, Api::Primary);
        assert!(!a.distrust_first, "the desktop's first picture is fine");
        // Lost once within PROBATION: straight back to the fallback.
        assert_eq!(a.primary_lost(t0 + s(6), false), Some(Switch::ToFallback));
        // Can't tell what is in front: kept until FALLBACK_KEEP, then the
        // primary is tried again and its first picture isn't trusted.
        let t1 = t0 + s(6);
        assert_eq!(a.check(t1 + s(60), t1, true, || None), None);
        assert_eq!(
            a.check(t1 + FALLBACK_KEEP, t1, true, || covered(true)),
            Some(Switch::Retry)
        );
        assert!(a.distrust_first);
        // After probation one loss is just a loss again.
        assert_eq!(a.primary_lost(t1 + FALLBACK_KEEP + PROBATION, false), None);
    }

    #[test]
    fn apis_give_a_failing_fallback_up() {
        let t0 = Instant::now();
        let s = Duration::from_secs;
        // No picture within FALLBACK_FIRST: given up for FALLBACK_RETRY.
        let mut a = Apis::new(true, t0);
        assert!(a.primary_lost(t0, true).is_some());
        assert_eq!(a.check(t0 + s(1), t0, false, || Some(true)), None);
        assert_eq!(
            a.check(t0 + FALLBACK_FIRST, t0, false, || Some(true)),
            Some(Switch::FallbackFailed)
        );
        assert_eq!(a.api, Api::Primary);
        assert!(a.distrust_first, "the game is likely still there");
        let t1 = t0 + FALLBACK_FIRST;
        assert_eq!(a.primary_lost(t1 + s(1), true), None, "resting");
        assert!(a.primary_lost(t1 + FALLBACK_RETRY, true).is_some(), "tried again");
        // Lost again and again too: given up.
        let t2 = t1 + FALLBACK_RETRY;
        assert_eq!(a.fallback_lost(t2), None);
        assert_eq!(a.fallback_lost(t2 + s(1)), None);
        assert_eq!(a.fallback_lost(t2 + s(2)), Some(Switch::FallbackFailed));
        assert_eq!(a.api, Api::Primary);
        // Can't capture at all: never again.
        let mut a = Apis::new(true, t0);
        assert!(a.primary_lost(t0, true).is_some());
        assert_eq!(a.give_up_fallback(t0, true), Switch::FallbackFailed);
        assert_eq!(a.primary_lost(t0 + s(3600), true), None);
        // No fallback at all.
        let mut a = Apis::new(false, t0);
        assert_eq!(a.primary_lost(t0, true), None);
        assert_eq!(a.check(t0 + s(10), t0, false, || Some(false)), None);
    }

    #[test]
    fn apis_take_the_fallback_when_the_primary_cant_open() {
        let t0 = Instant::now();
        let s = Duration::from_secs;
        let mut a = Apis::new(true, t0);
        assert_eq!(a.primary_unopened(t0, 4), None, "a few failures are just failures");
        assert_eq!(a.primary_unopened(t0 + s(3), 5), Some(Switch::ToFallback));
        assert_eq!(a.api, Api::Fallback);
        // No window covers the monitor, and still it stays until FALLBACK_KEEP.
        let t1 = t0 + s(3);
        assert_eq!(a.check(t1 + s(2), t1, true, || Some(false)), None);
        assert_eq!(a.check(t1 + s(60), t1, true, || Some(false)), None);
        assert_eq!(
            a.check(t1 + FALLBACK_KEEP, t1, true, || Some(false)),
            Some(Switch::Retry)
        );
        // The primary still doesn't open: straight back.
        let t2 = t1 + FALLBACK_KEEP;
        assert_eq!(a.primary_unopened(t2, 1), Some(Switch::ToFallback));
        // No fallback, or one that can't capture: the primary is tried on.
        let mut a = Apis::new(false, t0);
        assert_eq!(a.primary_unopened(t0, 50), None);
    }

    #[test]
    fn a_desktop_only_the_fallback_can_open_is_captured_by_it() {
        let capture = Capture::start(CaptureConfig {
            target: 0.into(),
            max_fps: 60.0,
            source: pattern(&[(TestScene::Unduplicated, 600_000)]),
        });
        let deadline = Instant::now() + Duration::from_secs(30);
        let first = loop {
            let (frame, status) = capture.snapshot();
            if status.backend.as_deref() == Some("test_pattern_fallback")
                && let Some(frame) = frame
            {
                break frame.seq();
            }
            assert!(Instant::now() < deadline, "the fallback never tried: {status:?}");
            std::thread::sleep(Duration::from_millis(5));
        };
        // It stays there with new pictures, though no window covers the monitor.
        let mut last = first;
        let until = Instant::now() + 2 * FALLBACK_CHECK + Duration::from_millis(500);
        while Instant::now() < until {
            let (frame, status) = capture.snapshot();
            assert_eq!(status.backend.as_deref(), Some("test_pattern_fallback"), "{status:?}");
            assert_eq!(status.state, CaptureState::Ok, "{status:?}");
            last = frame.map_or(last, |f| f.seq());
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(last > first + 10, "pictures keep coming: {first} to {last}");
        capture.stop();
    }

    #[test]
    fn losses_are_logged_every_few_seconds_with_a_count() {
        let t0 = Instant::now();
        let mut log = LossLog::default();
        assert_eq!(log.due(t0), Some(1), "the first at once");
        for i in 1..12 {
            assert_eq!(log.due(t0 + Duration::from_millis(300 * i)), None);
        }
        assert_eq!(log.due(t0 + LOSS_LOG_EVERY), Some(12));
        assert_eq!(log.due(t0 + LOSS_LOG_EVERY * 3), Some(1));
        let error = CaptureError::Lost {
            message: "access lost".into(),
            code: Some(0x887A_0026_u32 as i32),
        };
        let game = Foreground {
            process: "javaw.exe".into(),
            covers: true,
        };
        let lost = Lost {
            backend: "dxgi",
            error: &error,
            lived: Duration::from_millis(35),
            pictures: 1,
            foreground: Some(&game),
        };
        assert_eq!(
            lost.describe(),
            "access lost [0x887A0026] (dxgi) after 35 ms and 1 picture; in front: \"javaw.exe\", covering the monitor"
        );
        let nothing = Lost {
            error: &CaptureError::lost("gone"),
            pictures: 0,
            foreground: None,
            ..lost
        };
        assert_eq!(nothing.describe(), "gone (dxgi) after 35 ms and 0 pictures; in front: no window");
    }

    #[test]
    fn losses_count_within_a_window() {
        let t0 = Instant::now();
        let mut l = Losses::default();
        l.add(t0);
        l.add(t0 + Duration::from_secs(1));
        assert!(!l.flapping(t0 + Duration::from_secs(1)));
        l.add(t0 + Duration::from_secs(2));
        assert!(l.flapping(t0 + Duration::from_secs(2)));
        assert!(!l.flapping(t0 + FLAP_WINDOW + Duration::from_millis(1500)), "the first is forgotten");
    }

    #[test]
    fn static_screens_keep_the_last_picture() {
        let capture = Capture::start(CaptureConfig {
            target: 0.into(),
            max_fps: 50.0,
            source: pattern(&[(TestScene::Static, 600_000)]),
        });
        let deadline = Instant::now() + Duration::from_secs(30);
        let first = loop {
            if let Some(f) = capture.frame() {
                break f;
            }
            assert!(Instant::now() < deadline, "no first picture");
            std::thread::sleep(Duration::from_millis(5));
        };
        // The status reports a rate even though nothing changes.
        while capture.status().fps == 0.0 {
            assert!(Instant::now() < deadline, "no fps");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(capture.status().fps > 5.0, "{:?}", capture.status());
        assert_eq!(capture.frame().unwrap().seq(), first.seq(), "same picture");
    }

    #[test]
    fn a_monitor_is_found_by_its_id_and_named_in_the_status() {
        let target = ScreenTarget {
            index: 4,
            id: Some(crate::backend::test_pattern::ID.into()),
        };
        let capture = Capture::start(CaptureConfig {
            target: target.clone(),
            max_fps: 50.0,
            source: pattern(&[(TestScene::Edges, 600_000)]),
        });
        let deadline = Instant::now() + Duration::from_secs(30);
        let frame = loop {
            if let Some(f) = capture.frame() {
                break f;
            }
            assert!(Instant::now() < deadline, "no picture");
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(capture.target(), &target);
        assert_eq!(
            (frame.screen(), frame.monitor_id()),
            (0, Some("test-pattern"))
        );
        assert!(
            frame.shows(&target),
            "the layer that asked takes the picture"
        );
        let status = capture.status();
        assert_eq!(
            (status.screen, status.screen_id.as_deref()),
            (Some(0), Some("test-pattern"))
        );
        capture.stop();
    }

    #[cfg(not(windows))]
    #[test]
    fn native_capture_is_unsupported_here() {
        let capture = Capture::start(CaptureConfig::native(0, 30.0));
        let deadline = Instant::now() + Duration::from_secs(30);
        while capture.status().state != CaptureState::Unsupported {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        let s = capture.status();
        assert!(
            s.active && s.backend.is_none() && s.error.is_some(),
            "{s:?}"
        );
        assert!(capture.frame().is_none());
        capture.stop();
    }
}
