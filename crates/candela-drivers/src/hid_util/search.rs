//! Looking for HID devices without getting in the way of a controller that is being
//! driven.
//!
//! On Windows a search asks **every** HID device for its serial number, its maker and
//! its name, also the ones Candela drives: hidapi opens each and reads the three
//! strings, and Windows passes the requests on to the device each time (measured on
//! 2026-12-23 with a fake Lighting Node Pro on Windows 11: three string requests a
//! search, seven searches within 60 ms when one device was plugged in; nusb's list of
//! USB devices sends none). iCUE reads its hubs' strings only when it opens them.
//!
//! So a search and a command to such a controller take turns: a search waits for the
//! command being answered, and the next command waits for the search. Both waits are
//! bounded, so a device that hangs in a search never stops the lighting for good.
//! Searches of other programs can't be held off.

use hidapi::{HidApi, HidResult};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

/// How long a search waits for the commands on their way: longer than a write that
/// isn't taken (a second) with the wait for the shared lock.
const SEARCH_WAITS: Duration = Duration::from_secs(2);
/// How long a command waits for a search: one takes some 10 ms, more with a device
/// that doesn't answer.
const COMMAND_WAITS: Duration = Duration::from_secs(2);

/// Who is at it now.
#[derive(Debug, Default)]
struct Now {
    searches: usize,
    commands: usize,
    /// When the last search began and, once it is over, ended.
    last: Option<(Instant, Option<Instant>)>,
    count: u64,
}

/// The turns of searches and commands.
#[derive(Debug, Default)]
struct Turns {
    now: Mutex<Now>,
    changed: Condvar,
}

/// A search or a command under way, until dropped.
#[must_use]
pub struct Turn<'a> {
    turns: &'a Turns,
    search: bool,
}

impl Turns {
    fn lock(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn begin(&self, search: bool, wait: Duration) -> Turn<'_> {
        let others = |n: &mut Now| if search { n.commands > 0 } else { n.searches > 0 };
        let (mut now, _) =
            self.changed.wait_timeout_while(self.lock(), wait, others).unwrap_or_else(|e| e.into_inner());
        if search {
            now.searches += 1;
            now.count += 1;
            now.last = Some((Instant::now(), None));
        } else {
            now.commands += 1;
        }
        drop(now);
        Turn { turns: self, search }
    }

    fn text(&self, at: Instant) -> String {
        let now = self.lock();
        let Some((began, ended)) = now.last else { return "no search for devices so far".into() };
        let ago = at.saturating_duration_since(began).as_secs_f32();
        let took = match ended {
            Some(e) => format!("took {:.0} ms", e.saturating_duration_since(began).as_secs_f32() * 1000.0),
            None => "still runs".into(),
        };
        format!("searches for devices so far: {}, the last began {ago:.1} s before and {took}", now.count)
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let mut now = self.turns.lock();
        if self.search {
            now.searches -= 1;
            if let Some((_, ended)) = &mut now.last {
                *ended = Some(Instant::now());
            }
        } else {
            now.commands -= 1;
        }
        drop(now);
        self.turns.changed.notify_all();
    }
}

fn turns() -> &'static Turns {
    static TURNS: OnceLock<Turns> = OnceLock::new();
    TURNS.get_or_init(Turns::default)
}

/// A command to a controller that must not be asked anything else meanwhile, from
/// its write to its answer. Never search while holding it.
pub fn command() -> Turn<'static> {
    turns().begin(false, COMMAND_WAITS)
}

/// When this process last searched, for the log of a controller that hung at `at`.
pub fn last_text(at: Instant) -> String {
    turns().text(at)
}

fn searching<T>(search: impl FnOnce() -> T) -> T {
    let _turn = turns().begin(true, SEARCH_WAITS);
    search()
}

/// `HidApi::new`, which lists every HID device.
pub fn list_all() -> HidResult<HidApi> {
    searching(HidApi::new)
}

/// [`HidApi::add_devices`].
pub fn add(api: &mut HidApi, vid: u16, pid: u16) -> HidResult<()> {
    searching(|| api.add_devices(vid, pid))
}

/// [`HidApi::refresh_devices`].
pub fn refresh(api: &mut HidApi) -> HidResult<()> {
    searching(|| api.refresh_devices())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    const LONG: Duration = Duration::from_secs(20);

    /// Begins `second` on another thread while `first` runs; whether it had to wait.
    fn waits(first_search: bool, second_search: bool) -> bool {
        let turns = Arc::new(Turns::default());
        let over = Arc::new(AtomicBool::new(false));
        let first = turns.begin(first_search, LONG);
        let other = std::thread::spawn({
            let (turns, over) = (Arc::clone(&turns), Arc::clone(&over));
            move || {
                let _turn = turns.begin(second_search, LONG);
                over.load(Ordering::SeqCst)
            }
        });
        std::thread::sleep(Duration::from_millis(80));
        over.store(true, Ordering::SeqCst);
        drop(first);
        other.join().unwrap()
    }

    #[test]
    fn a_search_and_a_command_wait_for_each_other() {
        assert!(waits(true, false), "a command waits for a search");
        assert!(waits(false, true), "a search waits for a command");
    }

    #[test]
    fn two_controllers_dont_wait_for_each_other() {
        assert!(!waits(false, false));
        assert!(!waits(true, true));
    }

    #[test]
    fn no_wait_is_for_good() {
        let turns = Turns::default();
        let _stuck = turns.begin(true, LONG);
        let began = Instant::now();
        let _command = turns.begin(false, Duration::from_millis(30));
        assert!(began.elapsed() >= Duration::from_millis(30));
        assert_eq!(turns.lock().commands, 1, "it goes on");
    }

    #[test]
    fn the_log_tells_of_the_last_search() {
        let turns = Turns::default();
        assert_eq!(turns.text(Instant::now()), "no search for devices so far");
        let search = turns.begin(true, LONG);
        assert!(turns.text(Instant::now()).ends_with("still runs"));
        drop(search);
        let text = turns.text(Instant::now() + Duration::from_secs(3));
        assert!(text.starts_with("searches for devices so far: 1, the last began 3.0 s before and took"), "{text}");
    }
}
