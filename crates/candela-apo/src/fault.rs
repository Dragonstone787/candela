//! What the processing call does after a panic in it, plain Rust, tested
//! everywhere: the sound passes untouched for a while, then the effects are
//! tried again from silence, each further wait twice as long. Counted in
//! processing calls, since the processing call may not ask for the time;
//! atomics only.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Processing calls an object passes the sound untouched for after a panic in
/// one, before it tries its effects again: about 2 seconds of 10 ms blocks. Each
/// further panic doubles the wait, up to [`RETRY_CALLS_MOST`] (about a minute).
pub const RETRY_CALLS: u32 = 200;
pub const RETRY_CALLS_MOST: u32 = 6400;

/// What the processing call's turn finds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    /// The effects run.
    Run,
    /// A panic broke them: the sound passes untouched.
    Broken,
    /// The first turn after the wait that follows a panic: the effects run
    /// again, and must start from silence.
    Back,
}

/// One lock's fault state.
pub struct Fault {
    broken: AtomicBool,
    /// Calls passed since the panic, and how many to pass before trying again.
    passed: AtomicU32,
    wait: AtomicU32,
}

impl Default for Fault {
    fn default() -> Fault {
        Fault { broken: AtomicBool::new(false), passed: AtomicU32::new(0), wait: AtomicU32::new(RETRY_CALLS) }
    }
}

impl Fault {
    /// A new lock: nothing broken, the first wait again.
    pub fn clear(&self) {
        self.broken.store(false, Ordering::SeqCst);
        self.passed.store(0, Ordering::SeqCst);
        self.wait.store(RETRY_CALLS, Ordering::SeqCst);
    }

    /// This call's turn: broken until the wait after a panic is over, then back
    /// once, then running.
    pub fn turn(&self) -> Turn {
        if !self.broken.load(Ordering::Relaxed) {
            return Turn::Run;
        }
        let passed = self.passed.fetch_add(1, Ordering::Relaxed) + 1;
        if passed <= self.wait.load(Ordering::Relaxed) {
            return Turn::Broken;
        }
        self.broken.store(false, Ordering::Relaxed);
        Turn::Back
    }

    /// A panic in the processing call. One that comes after a try doubles the
    /// wait before the next.
    pub fn break_down(&self) {
        if !self.broken.swap(true, Ordering::SeqCst) && self.passed.swap(0, Ordering::SeqCst) > 0 {
            let wait = self.wait.load(Ordering::SeqCst);
            self.wait.store(wait.saturating_mul(2).min(RETRY_CALLS_MOST), Ordering::SeqCst);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Calls until the effects are tried again.
    fn passes(f: &Fault) -> u32 {
        let mut n = 0;
        while f.turn() == Turn::Broken {
            n += 1;
        }
        n
    }

    #[test]
    fn the_effects_come_back_after_a_wait_that_doubles_to_a_limit() {
        let f = Fault::default();
        assert_eq!(f.turn(), Turn::Run);
        f.break_down();
        // Broken twice in one call (both objects of a lock): one wait.
        f.break_down();
        assert_eq!(passes(&f), RETRY_CALLS);
        assert_eq!(f.turn(), Turn::Run, "back once, then running");
        let mut waits = Vec::new();
        for _ in 0..7 {
            f.break_down();
            waits.push(passes(&f));
        }
        assert_eq!(waits, [400, 800, 1600, 3200, 6400, 6400, 6400]);
        // The next lock starts over.
        f.break_down();
        f.clear();
        assert_eq!(f.turn(), Turn::Run);
        f.break_down();
        assert_eq!(passes(&f), RETRY_CALLS);
    }
}
