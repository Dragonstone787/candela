//! Who drives a group of fans that hangs on its own USB cable too: its cable's driver
//! ([`crate::lianli_flex_usb`]) asks each time it is about to send, because both ways at
//! once would fight over the fans. The cable is silent while
//!
//! - **Candela's radio drives the group**: its wireless device is started, and the
//!   receiver heard it within the last [`GAP`]. Only the group's own address counts: one
//!   that is merely bound to the controller Candela has open isn't driven by it.
//! - **somebody else may**: the group says it is bound to a controller, one is on USB,
//!   and Candela isn't the one that uses it. That holds until Candela starts a device of
//!   it or finds nothing to start, and again once it lets go of it (handed back, its
//!   module turned off) or finds it in use.
//!
//! Otherwise the cable drives the group. The radio's side tells what it does as it does
//! it, so the cable follows without a new look for devices. No lock is held across I/O.

use super::protocol::Mac;
use super::usb;
use crate::lianli_flex_usb::Group;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// How long the radio may not reach a group before the cable takes over: a short gap
/// changes nothing.
const GAP: Duration = Duration::from_secs(10);
/// How long a look at the USB devices holds.
const LOOK_AGAIN: Duration = Duration::from_secs(10);
/// The radio opens the controller anew by itself at most this often (see
/// [`Reach::may_reopen`]).
pub const REOPEN_EVERY: Duration = Duration::from_secs(600);

// For the user: why nothing is sent.
const BY_RADIO: &str = "Driven through the L-Wireless controller: nothing is sent by cable. Turn \
    the wireless device off to use the cable.";
const ELSEWHERE: &str = "Bound to an L-Wireless controller that Candela doesn't use (handed back, \
    its module off, or taken by another program): nothing is sent by cable.";

pub struct Reach {
    state: Mutex<State>,
    /// Whether a controller is on USB; `None` when that can't be told.
    on_usb: fn() -> Option<bool>,
}

struct State {
    /// The devices the radio drives, and when it last reached each.
    driven: Vec<(Mac, Instant)>,
    /// Candela doesn't use the controller, so another program may.
    elsewhere: bool,
    /// The last look at the USB devices.
    looked: Option<(Instant, bool)>,
    /// Groups a cable may have left below full speed. Here, because its device can be
    /// stopped or opened afresh before it could end that.
    slow: Vec<(Mac, Group)>,
    /// When a radio last had the controller opened anew by itself.
    reopened: Option<Instant>,
}

/// The process's own.
pub static REACH: Reach = Reach::new(usb::on_usb);

impl Reach {
    pub const fn new(on_usb: fn() -> Option<bool>) -> Self {
        Self {
            state: Mutex::new(State {
                driven: Vec::new(),
                elsewhere: true,
                looked: None,
                slow: Vec::new(),
                reopened: None,
            }),
            on_usb,
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The radio reached the started device `group` at `at`, or is about to.
    pub fn driven(&self, group: Mac, at: Instant) {
        let mut state = self.state();
        state.driven.retain(|d| d.0 != group);
        state.driven.push((group, at));
    }

    /// The radio sends `group` nothing more.
    pub fn stopped(&self, group: &Mac) {
        self.state().driven.retain(|d| d.0 != *group);
    }

    /// The cable gives `mac` less than full speed; `None`: that has ended.
    pub fn set_slow(&self, mac: &Mac, group: Option<Group>) {
        let mut state = self.state();
        state.slow.retain(|s| s.0 != *mac);
        state.slow.extend(group.map(|g| (*mac, g)));
    }

    /// The fans on it now, for one that is slow.
    pub fn slow_group(&self, mac: &Mac, group: Group) {
        if let Some(s) = self.state().slow.iter_mut().find(|s| s.0 == *mac) {
            s.1 = group;
        }
    }

    pub fn slow(&self, mac: &Mac) -> Option<Group> {
        self.state().slow.iter().find(|s| s.0 == *mac).map(|s| s.1)
    }

    /// Whether a radio may give its controller up at `now` to have it opened anew
    /// by itself, and if so, notes that it does: at most once in [`REOPEN_EVERY`]
    /// for the whole process (a radio is made afresh each time), so a device that
    /// comes and goes can't reset the controller again and again.
    pub fn may_reopen(&self, now: Instant) -> bool {
        let mut state = self.state();
        if state.reopened.is_some_and(|t| now.saturating_duration_since(t) < REOPEN_EVERY) {
            return false;
        }
        state.reopened = Some(now);
        true
    }

    /// Whether another program may use the controller from now on.
    pub fn elsewhere(&self, yes: bool) {
        let mut state = self.state();
        state.elsewhere = yes;
        // It may have been plugged in since.
        state.looked = None;
    }

    /// Why nothing may go out by cable to `group`, which says it is bound to
    /// `controller` (zeros: to none). `None`: the cable drives it.
    pub fn why_silent(&self, group: &Mac, controller: &Mac, now: Instant) -> Option<&'static str> {
        let state = self.state();
        let within = |at: Instant, limit| now.saturating_duration_since(at) < limit;
        if state
            .driven
            .iter()
            .any(|d| d.0 == *group && within(d.1, GAP))
        {
            return Some(BY_RADIO);
        }
        if !state.elsewhere || *controller == [0; 6] {
            return None;
        }
        let looked = state.looked;
        drop(state);
        let there = match looked {
            Some((at, there)) if within(at, LOOK_AGAIN) => there,
            _ => {
                // What can't be told stays as it was, and counts as there at first.
                let there = (self.on_usb)().unwrap_or(looked.is_none_or(|l| l.1));
                self.state().looked = Some((now, there));
                there
            }
        };
        there.then_some(ELSEWHERE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    const GROUP: Mac = [1; 6];
    const MASTER: Mac = [2; 6];
    const NONE: Mac = [0; 6];

    fn after(t: Instant, s: u64) -> Instant {
        t + Duration::from_secs(s)
    }

    #[test]
    fn the_radio_drives_what_it_reached_within_ten_seconds() {
        let reach = Reach::new(|| Some(true));
        reach.elsewhere(false);
        let t = Instant::now();
        // Bound to Candela's controller, but no device of it: nobody's.
        assert_eq!(reach.why_silent(&GROUP, &MASTER, t), None);
        reach.driven(GROUP, t);
        // Whatever controller the group names.
        for controller in [MASTER, NONE, [3; 6]] {
            let why = reach.why_silent(&GROUP, &controller, after(t, 9));
            assert_eq!(why, Some(BY_RADIO));
        }
        assert_eq!(reach.why_silent(&[4; 6], &MASTER, t), None);
        assert_eq!(reach.why_silent(&GROUP, &MASTER, after(t, 10)), None);
        // Back at once.
        reach.driven(GROUP, after(t, 12));
        assert!(reach.why_silent(&GROUP, &MASTER, after(t, 12)).is_some());
        reach.stopped(&GROUP);
        assert_eq!(reach.why_silent(&GROUP, &MASTER, after(t, 12)), None);
    }

    /// What the USB list says (2: it can't be read), and how often it was asked.
    static LISTED: AtomicU32 = AtomicU32::new(0);
    static LOOKS: AtomicU32 = AtomicU32::new(0);

    fn list() -> Option<bool> {
        LOOKS.fetch_add(1, Ordering::Relaxed);
        [Some(false), Some(true), None][LISTED.load(Ordering::Relaxed) as usize]
    }

    #[test]
    fn a_controller_candela_does_not_use_may_be_somebody_elses() {
        let reach = Reach::new(list);
        let t = Instant::now();
        let at = |s| reach.why_silent(&GROUP, &MASTER, after(t, s));
        let looks = || LOOKS.load(Ordering::Relaxed);
        // Not used by Candela so far. A group bound to none doesn't care.
        LISTED.store(2, Ordering::Relaxed);
        assert_eq!(reach.why_silent(&GROUP, &NONE, t), None);
        assert_eq!(looks(), 0);
        assert_eq!(at(0), Some(ELSEWHERE), "not known: silent");
        // Looked for at most every ten seconds: gone, not known again, back.
        LISTED.store(0, Ordering::Relaxed);
        assert_eq!((at(9), looks()), (Some(ELSEWHERE), 1));
        assert_eq!((at(10), looks()), (None, 2));
        LISTED.store(2, Ordering::Relaxed);
        assert_eq!((at(20), looks()), (None, 3));
        LISTED.store(1, Ordering::Relaxed);
        assert_eq!((at(30), looks()), (Some(ELSEWHERE), 4));
        // Candela uses it: no need to look.
        reach.elsewhere(false);
        assert_eq!((at(50), looks()), (None, 4));
        // Let go of: an older answer doesn't count.
        LISTED.store(0, Ordering::Relaxed);
        reach.elsewhere(true);
        assert_eq!((at(50), looks()), (None, 5));
        LISTED.store(1, Ordering::Relaxed);
        reach.elsewhere(true);
        assert_eq!((at(51), looks()), (Some(ELSEWHERE), 6));
    }
}
