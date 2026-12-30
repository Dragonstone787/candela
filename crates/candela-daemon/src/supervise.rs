//! Keeping the service's threads alive: a panic hook that puts every panic in the
//! log (with the thread's name and where it happened), growing pauses between
//! restarts, and the render thread's supervisor.
//!
//! Device workers and the fan-control thread catch their own panics (see
//! `devices/worker.rs` and `fans::spawn`); the render thread (`render.rs`) is
//! restarted from outside, by the thread that spawned it. The sensor, presence
//! check (hot-plug) and auto-profile threads run each round of their loop under a
//! [`Guard`], and game integrations each poll (`games.rs`); screen workers
//! restart themselves (`lcd/worker.rs`).

use crate::state::AppState;
use std::any::Any;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// A pause that doubles with every failure in a row, from `min` up to `max`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Backoff {
    min: Duration,
    max: Duration,
    next: Duration,
}

impl Backoff {
    pub const fn new(min: Duration, max: Duration) -> Self {
        Self {
            min,
            max,
            next: min,
        }
    }

    /// The pause before the next attempt; the one after it doubles.
    pub fn next(&mut self) -> Duration {
        let now = self.next;
        self.next = self.next.saturating_mul(2).min(self.max);
        now
    }

    /// Things work again: the next failure waits the shortest pause.
    pub fn reset(&mut self) {
        self.next = self.min;
    }
}

/// Catches the panics of a long-lived thread's loop one round at a time, so a bug
/// in one round doesn't end the thread for the rest of the session: the panic is
/// logged (by the hook) and the next round waits a pause that grows with every
/// panic in a row (1 s doubling up to 30 s).
pub struct Guard {
    what: &'static str,
    backoff: Backoff,
    panics: u32,
}

impl Guard {
    /// `what` names the thread's job in the log ("the sensor thread").
    pub fn new(what: &'static str) -> Self {
        Self {
            what,
            backoff: Backoff::new(Duration::from_secs(1), Duration::from_secs(30)),
            panics: 0,
        }
    }

    /// Runs one round. After a panic, `Err` holds the pause before the next one.
    pub fn run<T>(&mut self, round: impl FnOnce() -> T) -> Result<T, Duration> {
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(round)) {
            Ok(v) => {
                if self.panics > 0 {
                    tracing::info!("{} runs again", self.what);
                }
                self.panics = 0;
                self.backoff.reset();
                Ok(v)
            }
            Err(_) => {
                self.panics += 1;
                let wait = self.backoff.next();
                tracing::error!(
                    "{} failed ({} in a row); trying again in {} s",
                    self.what,
                    self.panics,
                    wait.as_secs()
                );
                Err(wait)
            }
        }
    }
}

/// The text of a panic's payload.
pub fn panic_message(payload: &(dyn Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "(no message)".to_string()
    }
}

/// Logs every panic through `tracing` (the log file in the background, where
/// standard error goes nowhere): the thread, the place and the message, and a
/// backtrace when `RUST_BACKTRACE` asks for one. Threads that catch their panics
/// then log what they do about it.
pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let thread = std::thread::current();
        let name = thread.name().unwrap_or("unnamed");
        let place = info.location().map_or_else(
            || "an unknown place".to_string(),
            |l| format!("{}:{}", l.file(), l.line()),
        );
        let message = panic_message(info.payload());
        let backtrace = std::backtrace::Backtrace::capture();
        if backtrace.status() == std::backtrace::BacktraceStatus::Captured {
            tracing::error!("thread {name:?} panicked at {place}: {message}\n{backtrace}");
        } else {
            tracing::error!("thread {name:?} panicked at {place}: {message}");
        }
    }));
}

/// The render thread is restarted after a panic, after this pause at first...
const RENDER_RESTART_MIN: Duration = Duration::from_secs(1);
/// ...doubling with every panic in a row up to this.
const RENDER_RESTART_MAX: Duration = Duration::from_secs(30);
/// A render thread that ran this long before it panicked starts the pauses afresh.
const RENDER_HEALTHY: Duration = Duration::from_secs(60);

/// Starts the render thread (`render::spawn`) and a small thread that waits for it:
/// when it panics (the panic is logged by the hook) it is started again after a
/// pause, until the service shuts down. Join the returned thread at shutdown.
pub fn spawn_render(state: Arc<AppState>) -> std::io::Result<JoinHandle<()>> {
    let first = crate::render::spawn(Arc::clone(&state))?;
    std::thread::Builder::new()
        .name("render-watch".into())
        .spawn(move || watch_render(&state, first))
}

fn watch_render(state: &Arc<AppState>, first: JoinHandle<()>) {
    let backoff = Backoff::new(RENDER_RESTART_MIN, RENDER_RESTART_MAX);
    watch(state, first, backoff, || crate::render::spawn(Arc::clone(state)));
}

/// Waits for the thread `first`, and for each that `spawn` starts after it: one
/// that panicked is started again after `backoff`'s pause, and so is one that
/// couldn't be started (no thread to be had just then), until one ends by itself
/// or the service shuts down.
fn watch(
    state: &AppState,
    first: JoinHandle<()>,
    mut backoff: Backoff,
    mut spawn: impl FnMut() -> std::io::Result<JoinHandle<()>>,
) {
    let mut thread = Some(first);
    let mut started = Instant::now();
    loop {
        // No thread: the last start failed, which is no clean end.
        let ended = thread.take().map(JoinHandle::join);
        if matches!(ended, Some(Ok(()))) || state.shutdown.load(Ordering::Relaxed) {
            return; // It ends at shutdown.
        }
        if started.elapsed() >= RENDER_HEALTHY {
            backoff.reset();
        }
        let wait = backoff.next();
        if ended.is_some() {
            tracing::error!(
                "the render thread stopped after a panic; starting it again in {:.0} s",
                wait.as_secs_f32()
            );
        }
        if !sleep_unless_shutdown(state, wait) {
            return;
        }
        match spawn() {
            Ok(t) => {
                started = Instant::now();
                thread = Some(t);
            }
            Err(e) => tracing::error!("cannot start the render thread: {e}; trying again"),
        }
    }
}

/// Sleeps `d`; false when the service shuts down meanwhile.
pub fn sleep_unless_shutdown(state: &AppState, d: Duration) -> bool {
    state.shutdown.wait_until(Instant::now() + d)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The render thread panics, and starting it again fails twice (no thread to
    /// be had): the watcher keeps trying instead of taking that for a clean end.
    #[test]
    fn a_render_thread_that_cannot_be_started_is_tried_again() {
        let dir = std::env::temp_dir().join(format!("candela-supervise-{}", std::process::id()));
        let state = AppState::new(crate::config::Config::default(), dir.join("config.json"), Default::default());
        let first = std::thread::spawn(|| std::panic::resume_unwind(Box::new("render panic")));
        let (mut tries, mut ran) = (0, false);
        let ran_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let backoff = Backoff::new(Duration::from_millis(1), Duration::from_millis(4));
        watch(&state, first, backoff, || {
            tries += 1;
            if tries <= 2 {
                return Err(std::io::Error::other("no thread"));
            }
            ran = true;
            let flag = Arc::clone(&ran_flag);
            Ok(std::thread::spawn(move || flag.store(true, Ordering::SeqCst)))
        });
        assert_eq!((tries, ran), (3, true));
        assert!(ran_flag.load(Ordering::SeqCst), "the watcher waited for the thread it started");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn pauses_double_up_to_the_limit_and_start_over() {
        let mut b = Backoff::new(Duration::from_secs(1), Duration::from_secs(30));
        let pauses: Vec<u64> = (0..7).map(|_| b.next().as_secs()).collect();
        assert_eq!(pauses, [1, 2, 4, 8, 16, 30, 30]);
        b.reset();
        assert_eq!(b.next(), Duration::from_secs(1));
    }

    #[test]
    fn a_guard_catches_a_round_that_panics_and_pauses_longer_each_time() {
        let mut g = Guard::new("the test loop");
        assert_eq!(g.run(|| 5), Ok(5));
        assert_eq!(
            g.run(|| -> u8 { panic!("one") }),
            Err(Duration::from_secs(1))
        );
        assert_eq!(
            g.run(|| -> u8 { panic!("two") }),
            Err(Duration::from_secs(2))
        );
        // A good round starts the pauses afresh.
        assert_eq!(g.run(|| 6), Ok(6));
        assert_eq!(
            g.run(|| -> u8 { panic!("three") }),
            Err(Duration::from_secs(1))
        );
    }

    #[test]
    fn panic_messages_are_read_from_either_payload() {
        let r = std::panic::catch_unwind(|| panic!("plain"));
        assert_eq!(panic_message(r.unwrap_err().as_ref()), "plain");
        let n = 3;
        let r = std::panic::catch_unwind(|| panic!("formatted {n}"));
        assert_eq!(panic_message(r.unwrap_err().as_ref()), "formatted 3");
        let r = std::panic::catch_unwind(|| std::panic::panic_any(7u8));
        assert_eq!(panic_message(r.unwrap_err().as_ref()), "(no message)");
    }
}
