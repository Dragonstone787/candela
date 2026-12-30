//! The service's end, and how its threads wait: until their next round is due, or
//! until the service stops, without waking up in between to look.

use crate::state::lock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

/// Waits as short as this (a running game is asked 10 to 20 times a second) sleep
/// instead of listening for the bell: on Windows a sleep ends on time, while a wait
/// that can be woken ends with the system's clock tick, up to 16 ms late.
const SHORT: Duration = Duration::from_millis(100);

/// Whether the service is stopping (`AppState::shutdown`), and the bell that wakes
/// the threads waiting for their next round.
#[derive(Default)]
pub struct Shutdown {
    stopping: AtomicBool,
    bell: Mutex<()>,
    rung: Condvar,
}

impl Shutdown {
    pub fn load(&self, order: Ordering) -> bool {
        self.stopping.load(order)
    }

    /// Sets it, and wakes everyone who waits.
    pub fn store(&self, stopping: bool, order: Ordering) {
        self.stopping.store(stopping, order);
        self.ring();
    }

    /// Wakes everyone who waits, to look again at what they wait for: after
    /// something their `go_on` asks about changed, and after the PC woke up, when
    /// the clock may have moved on further than the wait did.
    pub fn ring(&self) {
        // Taken so that nobody is between looking and waiting now.
        drop(lock(&self.bell));
        self.rung.notify_all();
    }

    /// Waits until `until`; false as soon as the service stops.
    pub fn wait_until(&self, until: Instant) -> bool {
        self.wait_while(until, || true)
    }

    /// Waits until `until`; false as soon as the service stops or `go_on` says no
    /// (within [`SHORT`] when no more than that is left). Whoever changes what `go_on`
    /// looks at calls [`Shutdown::ring`] after that.
    /// `go_on` is asked under the bell's lock: it must not ring.
    pub fn wait_while(&self, until: Instant, go_on: impl Fn() -> bool) -> bool {
        let mut bell = lock(&self.bell);
        loop {
            if self.load(Ordering::SeqCst) || !go_on() {
                return false;
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return true;
            }
            if left <= SHORT {
                drop(bell);
                std::thread::sleep(left);
                bell = lock(&self.bell);
                continue;
            }
            bell = self.rung.wait_timeout(bell, left).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    const LONG: Duration = Duration::from_secs(30);

    #[test]
    fn a_wait_ends_when_it_is_due() {
        let s = Shutdown::default();
        let from = Instant::now();
        let pause = Duration::from_millis(30);
        assert!(s.wait_until(from + pause));
        assert!(from.elapsed() >= pause, "never early");
        assert!(s.wait_until(from), "one in the past is due at once");
    }

    #[test]
    fn stopping_ends_every_wait_at_once() {
        let s = Arc::new(Shutdown::default());
        let from = Instant::now();
        let waiting: Vec<_> = (0..3)
            .map(|_| {
                let s = Arc::clone(&s);
                std::thread::spawn(move || s.wait_until(from + LONG))
            })
            .collect();
        std::thread::sleep(Duration::from_millis(20));
        s.store(true, Ordering::SeqCst);
        for w in waiting {
            assert!(!w.join().unwrap());
        }
        assert!(!s.wait_until(from + LONG), "and no other begins");
        assert!(from.elapsed() < LONG / 2);
    }

    #[test]
    fn a_ring_makes_a_wait_look_again() {
        let s = Arc::new(Shutdown::default());
        let go_on = Arc::new(AtomicBool::new(true));
        let from = Instant::now();
        let waiting = {
            let (s, go_on) = (Arc::clone(&s), Arc::clone(&go_on));
            std::thread::spawn(move || s.wait_while(from + LONG, || go_on.load(Ordering::SeqCst)))
        };
        s.ring();
        std::thread::sleep(Duration::from_millis(20));
        assert!(!waiting.is_finished(), "nothing changed: it goes on waiting");
        go_on.store(false, Ordering::SeqCst);
        s.ring();
        assert!(!waiting.join().unwrap());
        assert!(from.elapsed() < LONG / 2);
    }
}
