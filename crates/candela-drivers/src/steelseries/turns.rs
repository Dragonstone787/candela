//! An Arctis Nova Pro base station is two devices in Candela on one HID interface:
//! the headset's settings and battery (this crate's driver) and the base's screen
//! (the LCD crate's). Each has its own handle, and the system puts every input
//! report into each handle's own queue, so neither can take the other's replies;
//! the screen driver never asks for one either.
//!
//! What is left is that only one message may be in flight on the base at a time,
//! 50 ms apart (`docs/protocols/steelseries-base-screen.md`, sections 8 and 14,
//! question 9). Both drivers take a [`Turn`] from the unit's [`Turns`] for that:
//! the headset driver from a request to its reply, the screen driver for one
//! report. The gap counts from the end of the last turn, whoever had it. The
//! headset goes first when both wait, so a busy screen never holds it up for longer
//! than one report.

use std::collections::HashMap;
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Between two messages to a base (section 8).
const GAP: Duration = Duration::from_millis(50);

/// Every base's turns, by the key of its USB device ([`crate::hid_util::physical_key`]).
static BASES: LazyLock<Mutex<HashMap<String, Arc<Turns>>>> = LazyLock::new(Default::default);

/// The turns on the base with key `unit` ([`crate::hid_util::physical_key`] of its
/// HID interface), the same ones for both drivers.
pub fn base_turns(unit: &str) -> Arc<Turns> {
    let mut bases = BASES.lock().unwrap_or_else(|e| e.into_inner());
    bases
        .entry(unit.to_string())
        .or_insert_with(|| Turns::new(GAP))
        .clone()
}

/// Who asks for a turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Headset,
    Screen,
}

#[derive(Debug, Default)]
struct State {
    taken: bool,
    /// When the last turn ended.
    ended: Option<Instant>,
    /// Headset messages waiting for a turn.
    headset_waits: usize,
}

/// The turns on one base.
#[derive(Debug)]
pub struct Turns {
    gap: Duration,
    state: Mutex<State>,
    changed: Condvar,
}

impl Turns {
    /// Turns at least `gap` apart.
    pub fn new(gap: Duration) -> Arc<Turns> {
        Arc::new(Turns {
            gap,
            state: Mutex::default(),
            changed: Condvar::new(),
        })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether a message is in flight now.
    pub fn taken(&self) -> bool {
        self.lock().taken
    }

    /// Waits until the other driver is done and the gap is over. The turn ends when
    /// the result is dropped.
    pub fn take(self: &Arc<Self>, side: Side) -> Turn {
        let mut s = self.lock();
        if side == Side::Headset {
            s.headset_waits += 1;
        }
        loop {
            if s.taken || (side == Side::Screen && s.headset_waits > 0) {
                s = self.changed.wait(s).unwrap_or_else(|e| e.into_inner());
                continue;
            }
            let left = s
                .ended
                .map_or(Duration::ZERO, |t| self.gap.saturating_sub(t.elapsed()));
            if left.is_zero() {
                break;
            }
            s = self
                .changed
                .wait_timeout(s, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        if side == Side::Headset {
            s.headset_waits -= 1;
        }
        s.taken = true;
        Turn(Arc::clone(self))
    }
}

/// The right to have one message in flight on a base.
#[derive(Debug)]
pub struct Turn(Arc<Turns>);

impl Drop for Turn {
    fn drop(&mut self) {
        let mut s = self.0.lock();
        s.taken = false;
        s.ended = Some(Instant::now());
        drop(s);
        self.0.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn both_drivers_get_the_same_turns_and_bases_have_their_own() {
        let a = base_turns("turns-test-a");
        assert!(Arc::ptr_eq(&a, &base_turns("turns-test-a")));
        assert!(!Arc::ptr_eq(&a, &base_turns("turns-test-b")));
        assert_eq!(a.gap, Duration::from_millis(50));
    }

    #[test]
    fn a_turn_waits_for_the_gap_after_the_others() {
        let turns = Turns::new(Duration::from_millis(30));
        drop(turns.take(Side::Headset));
        let ended = Instant::now();
        drop(turns.take(Side::Screen));
        assert!(ended.elapsed() >= Duration::from_millis(25));
    }

    #[test]
    fn one_at_a_time_and_the_headset_first() {
        let turns = Turns::new(Duration::ZERO);
        let held = turns.take(Side::Screen);
        let (tx, rx) = mpsc::channel();
        let wait = |side: Side| {
            let (turns, tx) = (Arc::clone(&turns), tx.clone());
            std::thread::spawn(move || {
                let _turn = turns.take(side);
                tx.send(side).unwrap();
            })
        };
        let screen = wait(Side::Screen);
        let headset = wait(Side::Headset);
        while turns.lock().headset_waits == 0 {
            std::thread::yield_now();
        }
        assert!(rx.try_recv().is_err(), "nobody while the turn is taken");
        drop(held);
        assert_eq!(rx.recv().unwrap(), Side::Headset);
        assert_eq!(rx.recv().unwrap(), Side::Screen);
        screen.join().unwrap();
        headset.join().unwrap();
        assert!(!turns.taken());
    }
}
