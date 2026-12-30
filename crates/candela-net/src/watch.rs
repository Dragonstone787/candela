//! Whether a light still answers, checked now and then on a thread of its own.
//!
//! Colours go to the lights over UDP, which never says whether anything arrived. So
//! while a light runs, a small thread asks it something cheap every few seconds
//! (WLED's info, a Nanoleaf's effect) with a short timeout.
//! The device's frames never wait for that: they only look at the result, and once
//! the light failed to answer [`GONE_AFTER`] times in a row its next frame reports
//! it gone, so the service shows it as reconnecting and starts it again when it
//! answers (see the crate's docs). The thread ends with the device's session.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::Thread;
use std::time::Duration;

/// Failed checks in a row before a light counts as gone.
pub const GONE_AFTER: u32 = 3;

struct Shared {
    stop: AtomicBool,
    failures: AtomicU32,
    last_error: Mutex<Option<String>>,
    thread: Mutex<Option<Thread>>,
}

/// A running check; dropping it ends the thread (without waiting for a check under
/// way, which ends at its own timeout).
pub struct Watch {
    shared: Arc<Shared>,
}

impl Watch {
    /// Runs `check` every `every` (the first time after one interval: the light
    /// was just reached), on a thread named after the light.
    pub fn start(
        name: &str,
        every: Duration,
        mut check: impl FnMut() -> Result<(), String> + Send + 'static,
    ) -> Self {
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            failures: AtomicU32::new(0),
            last_error: Mutex::new(None),
            thread: Mutex::new(None),
        });
        let s = Arc::clone(&shared);
        let started = std::thread::Builder::new()
            .name(format!("net-{name}"))
            .spawn(move || {
                *s.thread.lock().unwrap_or_else(|e| e.into_inner()) = Some(std::thread::current());
                loop {
                    std::thread::park_timeout(every);
                    if s.stop.load(Ordering::SeqCst) {
                        return;
                    }
                    match check() {
                        Ok(()) => {
                            s.failures.store(0, Ordering::SeqCst);
                        }
                        Err(e) => {
                            *s.last_error.lock().unwrap_or_else(|e| e.into_inner()) = Some(e);
                            s.failures.fetch_add(1, Ordering::SeqCst);
                        }
                    }
                }
            });
        if let Err(e) = started {
            tracing::warn!("{name:?}: cannot start its check: {e}");
        }
        Self { shared }
    }

    /// Why the light counts as gone: the last [`GONE_AFTER`] checks failed.
    pub fn gone(&self) -> Option<String> {
        if self.shared.failures.load(Ordering::SeqCst) < GONE_AFTER {
            return None;
        }
        Some(
            self.shared
                .last_error
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
                .unwrap_or_else(|| "it doesn't answer".into()),
        )
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self
            .shared
            .thread
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            t.unpark();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn three_failures_in_a_row_mean_gone_and_an_answer_brings_it_back() {
        let answer = Arc::new(AtomicBool::new(false));
        let checks = Arc::new(AtomicU32::new(0));
        let (a, c) = (Arc::clone(&answer), Arc::clone(&checks));
        let w = Watch::start("test", Duration::from_millis(10), move || {
            c.fetch_add(1, Ordering::SeqCst);
            if a.load(Ordering::SeqCst) {
                Ok(())
            } else {
                Err("no answer".into())
            }
        });
        let deadline = Instant::now() + Duration::from_secs(30);
        while w.gone().is_none() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(w.gone().as_deref(), Some("no answer"));
        assert!(checks.load(Ordering::SeqCst) >= GONE_AFTER);
        answer.store(true, Ordering::SeqCst);
        while w.gone().is_some() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(w.gone(), None);
        // Dropping it ends the checks.
        drop(w);
        std::thread::sleep(Duration::from_millis(30));
        let n = checks.load(Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(60));
        assert!(checks.load(Ordering::SeqCst) <= n + 1);
    }
}
