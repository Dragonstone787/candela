//! A streamed Kraken's screen and its cooler are two Candela devices on one USB
//! device: the screen's frames go out from the LCD crate's driver, the duty tables
//! and the colours from this one, each on its own thread. Part 2, section 7.3 step 5:
//! a `26 14` goes out between frames, never while frame data is on its way; the third
//! check adds the duty tables (part 1, section 11 and question 28) and the 2024
//! Elite's per-LED sets (part 2, question 31). Both drivers hold the unit's lock from
//! [`frame_lock`]: the screen from a frame's start to the answer to its end, this
//! driver while it writes a table or colours.
//!
//! - A duty table asks the screen to let it go first ([`table_waiting`]): the screen
//!   waits before its next frame ([`let_tables_through`]), at most [`TABLE_TURN`], so
//!   a table gets out within a frame. It waits for the lock a frame's time; a table
//!   that must go out (full speed, a hand-back) as long as a frame can hold it.
//! - Colours never hold the screen up. The 2024 Elite drops its sets while its screen
//!   takes frame data and for about half a second after (question 31): the screen
//!   notes when its last frame ended ([`frame_ended`]), and a set goes out only once
//!   that is half a second ago; otherwise it waits for a later turn.
//!
//! Where Candela doesn't stream the screen, as in the emergency service, nobody holds
//! the lock and nothing waits.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

/// The Krakens whose screens Candela streams (the 2023 on firmware 2, the 2023 Elite,
/// the 2024 Elite and the 2024 Plus): their duty tables go out between the screen's
/// frames. The 2023 is listed whatever its firmware: where nothing streams, its lock
/// is free.
pub(crate) const STREAMED: [u16; 4] = [0x300E, 0x300C, 0x3012, 0x3014];

/// The longest the screen waits for a duty table before its next frame: one table's
/// time and more, so that a flag left set slows a frame by this much at most.
pub const TABLE_TURN: Duration = Duration::from_millis(50);
const TURN_POLL: Duration = Duration::from_millis(1);

/// What the two drivers of one unit share.
#[derive(Default)]
struct Unit {
    /// Held by the screen for a frame, by the cooling driver for a table or colours.
    frame: Arc<Mutex<()>>,
    /// When the screen's last frame ended.
    ended: Mutex<Option<Instant>>,
    /// When the cooling driver last said that a duty table waits for the lock.
    table: Mutex<Option<Instant>>,
}

/// Every unit, by the key of its USB device ([`crate::hid_util::physical_key`]).
static UNITS: LazyLock<Mutex<HashMap<String, Arc<Unit>>>> = LazyLock::new(Default::default);

fn entry(key: &str) -> Arc<Unit> {
    let mut units = UNITS.lock().unwrap_or_else(|e| e.into_inner());
    units.entry(key.to_string()).or_default().clone()
}

fn get<T: Copy>(m: &Mutex<T>) -> T {
    *m.lock().unwrap_or_else(|e| e.into_inner())
}

fn set<T>(m: &Mutex<T>, value: T) {
    *m.lock().unwrap_or_else(|e| e.into_inner()) = value;
}

/// The lock that keeps `unit`'s frame data apart from its duty tables and colours;
/// `unit` is the key of its USB device ([`crate::hid_util::physical_key`] of its HID
/// collection).
pub fn frame_lock(unit: &str) -> Arc<Mutex<()>> {
    entry(unit).frame.clone()
}

/// The screen's driver: its frame ended now (it lets the lock go next).
pub fn frame_ended(unit: &str) {
    set(&entry(unit).ended, Some(Instant::now()));
}

/// When `unit`'s screen last ended a frame.
pub fn last_frame_end(unit: &str) -> Option<Instant> {
    get(&entry(unit).ended)
}

/// The cooling driver: a duty table waits for the lock (said again while it waits).
pub fn table_waiting(unit: &str) {
    set(&entry(unit).table, Some(Instant::now()));
}

/// The cooling driver: the table went out, or it gave up.
pub fn table_done(unit: &str) {
    set(&entry(unit).table, None);
}

/// Whether a duty table said that it waits for `unit`'s lock, and wasn't done yet.
#[cfg(test)]
pub(crate) fn table_asked(unit: &str) -> bool {
    get(&entry(unit).table).is_some()
}

/// The screen's driver, before it takes the lock for a frame: waits while a duty
/// table waits for it, at most [`TABLE_TURN`], and not at all for a flag older than
/// that.
pub fn let_tables_through(unit: &str) {
    turn(&entry(unit), &mut Instant::now, &mut std::thread::sleep);
}

/// [`let_tables_through`] on the clock of `now` and `sleep`.
fn turn(u: &Unit, now: &mut dyn FnMut() -> Instant, sleep: &mut dyn FnMut(Duration)) {
    let started = now();
    loop {
        let at = now();
        let waiting = get(&u.table).is_some_and(|t| at.saturating_duration_since(t) < TABLE_TURN);
        if !waiting || at.saturating_duration_since(started) >= TABLE_TURN {
            return;
        }
        sleep(TURN_POLL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// How long the screen waits before a frame, on a clock of its own that starts at
    /// `t0`, for a table that said it waits at `flag`; `again`: and says so again
    /// whenever the screen looks, as a table that can't get the lock does.
    fn waited(flag: Option<Instant>, again: bool, t0: Instant) -> Duration {
        let u = Unit::default();
        set(&u.table, flag);
        let clock = Cell::new(t0);
        turn(&u, &mut || clock.get(), &mut |d: Duration| {
            clock.set(clock.get() + d);
            if again {
                set(&u.table, Some(clock.get()));
            }
        });
        clock.get() - t0
    }

    /// Review of the third check: a duty table's turn holds the screen up
    /// [`TABLE_TURN`] at most, also when the flag was left set (the table's driver
    /// went away) or is said again and again; a flag cleared or older than that holds
    /// nothing up. On a clock of the test's own, so a busy machine changes nothing.
    #[test]
    fn a_tables_turn_holds_the_screen_up_a_little_at_most() {
        let t0 = Instant::now() + Duration::from_secs(1);
        assert_eq!(waited(None, false, t0), Duration::ZERO, "no table waits");
        assert_eq!(waited(Some(t0), false, t0), TABLE_TURN, "left set");
        let half = TABLE_TURN / 2;
        assert_eq!(waited(Some(t0 - half), false, t0), TABLE_TURN - half);
        assert_eq!(waited(Some(t0 - TABLE_TURN), false, t0), Duration::ZERO, "stale");
        assert_eq!(waited(Some(t0), true, t0), TABLE_TURN, "said again and again");
        // Cleared once the table is out.
        let unit = "nzxt frames test unit: a cleared turn";
        table_waiting(unit);
        assert!(table_asked(unit));
        table_done(unit);
        assert!(!table_asked(unit));
    }
}
