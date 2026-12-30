//! The link from the service to its emergency service: single bytes on one pipe,
//! the guard's stdin, and nothing else. Pure logic: the guard feeds it what came in
//! each of its own wake-ups, so the tests run it without a pipe or a clock.
//!
//! - [`BEAT`] about once a second while fan control is alive;
//! - [`ASLEEP`]: the service handed everything back for sleep and will be silent;
//!   nothing is counted until the next beat;
//! - [`HANDED_BACK`]: the service ends on purpose and has handed its fans back
//!   (the records are final); nothing is counted any more;
//! - the pipe closing: the service is gone.
//!
//! The guard counts its own wake-ups in which no byte came, not clock time, so a PC
//! that slept without notice (or a guard that stood still) costs nothing: what the
//! service wrote meanwhile waits in the pipe. Counting starts with the first beat.
//! [`FROZEN_AFTER`] silent wake-ups in a row, not asleep: the service is frozen.

/// Fan control is alive.
pub const BEAT: u8 = b'b';
/// The service handed everything back for sleep.
pub const ASLEEP: u8 = b's';
/// The service ends on purpose, its fans handed back.
pub const HANDED_BACK: u8 = b'h';

/// Silent wake-ups in a row (one a second) after which the service counts as frozen.
pub const FROZEN_AFTER: u32 = 60;

/// What the guard makes of the link after a wake-up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Nothing to do yet.
    Wait,
    /// No beat for [`FROZEN_AFTER`] wake-ups: the service stands still.
    Frozen,
    /// The pipe closed: the service is gone (on purpose, if it said so first).
    Gone { handed_back: bool },
}

/// The link's state as the guard sees it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Link {
    /// A beat came since the start, or since the service last said it was asleep.
    counting: bool,
    /// The service said it ends on purpose.
    handed_back: bool,
    /// Silent wake-ups in a row while counting.
    silent: u32,
}

impl Link {
    /// One wake-up of the guard, with the bytes that came since the last one.
    pub fn woke(&mut self, bytes: &[u8]) -> Verdict {
        if bytes.is_empty() {
            if self.counting && !self.handed_back {
                self.silent += 1;
            }
        } else {
            self.silent = 0;
            for &b in bytes {
                match b {
                    BEAT => self.counting = true,
                    ASLEEP => self.counting = false,
                    HANDED_BACK => self.handed_back = true,
                    // (Nothing else is ever sent; an unknown byte still shows life.)
                    _ => {}
                }
            }
        }
        if self.silent >= FROZEN_AFTER { Verdict::Frozen } else { Verdict::Wait }
    }

    /// The pipe closed.
    pub fn closed(&self) -> Verdict {
        Verdict::Gone { handed_back: self.handed_back }
    }

    /// Silent wake-ups in a row so far.
    #[cfg(test)]
    pub fn silent(&self) -> u32 {
        self.silent
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn silent(link: &mut Link, n: u32) -> Verdict {
        let mut v = Verdict::Wait;
        for _ in 0..n {
            v = link.woke(&[]);
        }
        v
    }

    #[test]
    fn beats_keep_it_waiting() {
        let mut link = Link::default();
        for _ in 0..500 {
            assert_eq!(link.woke(&[BEAT]), Verdict::Wait);
        }
        // A gap shorter than a minute changes nothing.
        assert_eq!(silent(&mut link, FROZEN_AFTER - 1), Verdict::Wait);
        assert_eq!(link.woke(&[BEAT]), Verdict::Wait);
        assert_eq!(link.silent(), 0);
    }

    #[test]
    fn sixty_silent_wake_ups_mean_frozen() {
        let mut link = Link::default();
        link.woke(&[BEAT]);
        assert_eq!(silent(&mut link, FROZEN_AFTER - 1), Verdict::Wait);
        assert_eq!(link.woke(&[]), Verdict::Frozen);
    }

    #[test]
    fn nothing_counts_before_the_first_beat() {
        // A service that takes long to open its devices, or never starts fan control.
        let mut link = Link::default();
        assert_eq!(silent(&mut link, 10 * FROZEN_AFTER), Verdict::Wait);
        assert_eq!(link.silent(), 0);
        link.woke(&[BEAT]);
        assert_eq!(silent(&mut link, FROZEN_AFTER), Verdict::Frozen);
    }

    #[test]
    fn asleep_stops_the_count_until_the_next_beat() {
        let mut link = Link::default();
        link.woke(&[BEAT]);
        silent(&mut link, 30);
        assert_eq!(link.woke(&[ASLEEP]), Verdict::Wait);
        assert_eq!(silent(&mut link, 10 * FROZEN_AFTER), Verdict::Wait);
        // Awake again: counting from the beat on.
        link.woke(&[BEAT]);
        assert_eq!(silent(&mut link, FROZEN_AFTER - 1), Verdict::Wait);
        assert_eq!(link.woke(&[]), Verdict::Frozen);
        // A beat and then asleep in the same wake-up: asleep.
        let mut link = Link::default();
        link.woke(&[BEAT, ASLEEP]);
        assert_eq!(silent(&mut link, 2 * FROZEN_AFTER), Verdict::Wait);
    }

    #[test]
    fn handed_back_stops_the_count_and_is_told_with_the_end() {
        let mut link = Link::default();
        link.woke(&[BEAT]);
        assert_eq!(link.closed(), Verdict::Gone { handed_back: false });
        link.woke(&[HANDED_BACK]);
        // A slow shutdown after the hand-back isn't a freeze.
        assert_eq!(silent(&mut link, 10 * FROZEN_AFTER), Verdict::Wait);
        assert_eq!(link.closed(), Verdict::Gone { handed_back: true });
    }

    #[test]
    fn the_pipe_closing_is_the_end_whatever_came_before() {
        assert_eq!(Link::default().closed(), Verdict::Gone { handed_back: false });
        let mut link = Link::default();
        link.woke(&[BEAT]);
        silent(&mut link, FROZEN_AFTER - 1);
        assert_eq!(link.closed(), Verdict::Gone { handed_back: false });
    }

    /// The guard itself stood still (the PC slept without notice, it was stopped):
    /// what the service wrote meanwhile comes in one wake-up, and the time it stood
    /// still isn't counted.
    #[test]
    fn a_guard_that_stood_still_counts_only_its_wake_ups() {
        let mut link = Link::default();
        link.woke(&[BEAT]);
        silent(&mut link, 20);
        // An hour of beats at once.
        assert_eq!(link.woke(&[BEAT; 3600]), Verdict::Wait);
        assert_eq!(link.silent(), 0);
        // It stood still while the service did too: one silent wake-up is one.
        assert_eq!(link.woke(&[]), Verdict::Wait);
        assert_eq!(link.silent(), 1);
    }
}
