//! From the speed a channel's settings ask for to the one it is sent, with what is
//! known of its fan. Pure logic on the time the caller passes:
//!
//! - **Skipped speeds** (`skip`, ranges in which the fan hums): inside one the fan runs
//!   at its upper edge, never lower than asked for. Coming down it goes below only once
//!   the speed asked for is [`BACK`] below the range, so one that hovers at the lower
//!   edge doesn't make it jump. Either way it crosses the range in one step.
//! - **Stopping and starting** (a fan a test run saw stop, [`Edge`]): asked for less than
//!   it turns at, it is stopped cleanly (0 %, or the channel's lowest) instead of ticking;
//!   a little above that it runs at the lowest speed it keeps turning at. From
//!   standstill it gets a push (the duty it started at and [`PUSH`] more) until it
//!   turns: at once when asked for as much as it starts at or on an alarm, else once it
//!   has been asked to turn for [`PATIENCE`], so it doesn't stop and start all the time.
//! - One that stands though it should turn gets the push too, also right after a test
//!   run ended early ([`Shaper::after_test`]).
//! - One that stands when Candela takes the channel over (after a start, a crash, a USB
//!   device that dropped out) and doesn't start by itself in [`START_ALONE`] gets the push
//!   as well, though nothing is known of it: full speed until it turns. Once only: one
//!   that never turns (blocked, or without a speed signal) isn't kept at full speed.

use super::measured::Edge;
use std::time::{Duration, Instant};

/// A skipped range is left downwards this far below it, percent.
const BACK: f64 = 2.0;
/// The push is this much above the duty the fan started at, percent.
pub const PUSH: f64 = 5.0;
/// The push goes on for this long once the fan turns.
const PUSH_MORE: Duration = Duration::from_secs(3);
/// Without a speed reading the push takes this long.
const PUSH_BLIND: Duration = Duration::from_secs(5);
/// A fan of which nothing is known gets this long to start after a test run.
const PUSH_UNKNOWN: Duration = Duration::from_secs(15);
/// A fan of which nothing is known has this long to turn by itself once the channel is
/// taken over: the first readings after a start may be 0.
const START_ALONE: Duration = Duration::from_secs(5);
/// Asked for a speed it turns at, but less than it starts at, for this long: it starts.
const PATIENCE: Duration = Duration::from_secs(30);
/// 0 rpm for this long: it stands.
pub const STANDS_AFTER: Duration = Duration::from_secs(3);

/// What the fan does, as far as is known.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Motion {
    #[default]
    Turning,
    /// Stopped; since when it is asked for a speed it can turn at.
    Standing { asked: Option<Instant> },
    /// Getting its push, since then; since when it turns. `blind`: what it needs wasn't
    /// known when the push began.
    Starting { since: Instant, turns: Option<Instant>, blind: bool },
}

/// What a tick knows and wants.
#[derive(Clone, Copy, Debug)]
pub struct Ask<'a> {
    /// The duty the settings ask for, percent, and the channel's lowest and highest.
    pub duty: f64,
    pub low: f64,
    pub high: f64,
    /// The channel runs on an alarm (a lost sensor): it starts at once.
    pub alarm: bool,
    /// Ranges to skip, in percent, rising.
    pub skip: &'a [[f64; 2]],
    pub edge: Option<Edge>,
}

/// One channel's, from tick to tick.
#[derive(Debug, Default)]
pub struct Shaper {
    motion: Motion,
    /// The last speed, and since when it is 0.
    rpm: Option<u32>,
    zero: Option<Instant>,
    /// The lower edge of the range it was lifted out of.
    lifted: Option<f64>,
    /// It was seen turning since the channel was taken over.
    turned: bool,
    /// Since when it is asked to turn, while it wasn't seen turning yet.
    asked: Option<Instant>,
    /// Full speed didn't make it turn: not tried again until it is seen turning.
    gave_up: bool,
}

impl Shaper {
    /// The duty to send.
    pub fn next(&mut self, now: Instant, ask: &Ask) -> f64 {
        let Some(e) = ask.edge else {
            return self.unknown(now, ask);
        };
        let push = ask.duty.max(e.starts + PUSH).min(ask.high);
        if ask.duty <= e.stopped {
            self.motion = Motion::Standing { asked: None };
            self.lifted = None;
            return ask.low;
        }
        if let Motion::Standing { asked } = &mut self.motion {
            let asked = *asked.get_or_insert(now);
            let waited = now.saturating_duration_since(asked) >= PATIENCE;
            if !(ask.alarm || waited || ask.duty >= e.starts) {
                return ask.low;
            }
            self.start(now, false);
        }
        if self.motion == Motion::Turning
            && self.zero.is_some_and(|t| now.saturating_duration_since(t) >= STANDS_AFTER)
        {
            self.start(now, false);
        }
        if self.pushed(now, Duration::MAX) {
            return push;
        }
        self.motion = Motion::Turning;
        self.past(ask.duty.max(e.lowest), ask)
    }

    /// [`Shaper::next`] for a fan of which nothing is known. It only gets a push where it
    /// was left standing, by a test run or before the channel was taken over.
    fn unknown(&mut self, now: Instant, ask: &Ask) -> f64 {
        let wanted = ask.duty >= 1.0;
        let asked = self.asked.filter(|_| wanted).unwrap_or(now);
        self.asked = (wanted && !self.turned).then_some(asked);
        let long = |since: Instant, most: Duration| now.saturating_duration_since(since) >= most;
        let left_standing = !self.turned && self.zero.is_some_and(|t| long(t, STANDS_AFTER)) && long(asked, START_ALONE);
        let blind = |m: &Motion| matches!(m, Motion::Starting { blind: true, .. });
        if wanted && left_standing && !self.gave_up && !blind(&self.motion) {
            self.start(now, true);
        }
        if wanted && blind(&self.motion) {
            if self.pushed(now, PUSH_UNKNOWN) {
                return ask.high;
            }
            self.gave_up = matches!(self.motion, Motion::Starting { turns: None, .. });
        }
        self.motion = Motion::Turning;
        self.past(ask.duty, ask)
    }

    /// Whether it is getting its push, for `most` at the longest.
    fn pushed(&self, now: Instant, most: Duration) -> bool {
        let Motion::Starting { since, turns, .. } = self.motion else {
            return false;
        };
        let most = if self.rpm.is_none() { PUSH_BLIND } else { most };
        match turns {
            Some(t) => now.saturating_duration_since(t) < PUSH_MORE,
            None => now.saturating_duration_since(since) < most,
        }
    }

    fn start(&mut self, now: Instant, blind: bool) {
        self.motion = Motion::Starting { since: now, turns: None, blind };
        self.zero = None;
    }

    /// `duty` past the ranges to skip.
    fn past(&mut self, duty: f64, ask: &Ask) -> f64 {
        for [from, to] in ask.skip.iter().copied() {
            let back = (from - BACK).max(ask.low);
            let hovers = self.lifted == Some(from) && duty > back && duty <= from;
            if hovers || (duty > from && duty < to) {
                self.lifted = Some(from);
                return to.min(ask.high);
            }
        }
        self.lifted = None;
        duty
    }

    /// The channel runs at full speed whatever is known: it turns.
    pub fn flat_out(&mut self) {
        self.motion = Motion::Turning;
        self.lifted = None;
    }

    /// A test run let go of the channel: a fan it left standing is started.
    pub fn after_test(&mut self, now: Instant) {
        self.flat_out();
        if self.rpm == Some(0) {
            self.start(now, true);
        }
    }

    /// The device was opened afresh or didn't answer: whether the fan turns has to be seen
    /// again, and it may have been left standing.
    pub fn taken_over(&mut self) {
        (self.turned, self.asked) = (false, None);
    }

    /// Another one for the same channel, which knows whether trying to start its fan is any
    /// use.
    pub fn afresh(&self) -> Self {
        Self { gave_up: self.gave_up, ..Self::default() }
    }

    /// The fan stands though full speed was tried.
    pub fn gave_up(&self) -> bool {
        self.gave_up
    }

    /// Whether it reads 0 rpm, and for how long.
    pub fn stands(&self, now: Instant) -> Option<Duration> {
        self.zero.filter(|_| self.rpm == Some(0)).map(|t| now.saturating_duration_since(t))
    }

    /// The speed after this tick's command.
    pub fn saw(&mut self, now: Instant, rpm: Option<u32>) {
        self.rpm = rpm;
        if rpm.is_some_and(|r| r > 0) {
            (self.turned, self.asked, self.gave_up) = (true, None, false);
        }
        if rpm == Some(0) {
            self.zero.get_or_insert(now);
        } else {
            self.zero = None;
        }
        if let (Motion::Starting { turns, .. }, Some(1..)) = (&mut self.motion, rpm) {
            turns.get_or_insert(now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EDGE: Edge = Edge { stopped: 21.0, lowest: 24.0, starts: 30.0 };

    fn ask(duty: f64, edge: Option<Edge>, skip: &[[f64; 2]]) -> Ask<'_> {
        Ask { duty, low: 0.0, high: 100.0, alarm: false, skip, edge }
    }

    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    #[test]
    fn skipped_speeds_are_crossed_in_one_step_and_rounded_up() {
        let t = Instant::now();
        let skip = [[30.0, 45.0], [60.0, 70.0]];
        let mut s = Shaper::default();
        let mut at = |d: f64| s.next(t, &ask(d, None, &skip));
        assert_eq!([20.0, 30.0, 30.5, 44.0, 45.0, 50.0].map(&mut at), [20.0, 30.0, 45.0, 45.0, 45.0, 50.0]);
        // Coming down: up to 2 % below the range it stays at the upper edge.
        assert_eq!([44.0, 30.0, 28.5, 28.0, 29.0, 30.0].map(&mut at), [45.0, 45.0, 45.0, 28.0, 29.0, 30.0]);
        assert_eq!([60.5, 59.0, 57.9, 65.0, 100.0].map(&mut at), [70.0, 70.0, 57.9, 70.0, 100.0]);
        // Never inside, and never slower than asked for, whatever is asked.
        let mut s = Shaper::default();
        for i in 0..2000_u32 {
            let d = f64::from(i * 7919 % 1001) / 10.0;
            let got = s.next(t, &ask(d, None, &skip));
            assert!(got >= d && !skip.iter().any(|[a, b]| got > *a && got < *b), "{d} -> {got}");
        }
        // A range from the channel's lowest speed on: down to it, and up to its end.
        let mut s = Shaper::default();
        let low = [[10.0, 20.0]];
        let mut at = |d: f64| s.next(t, &Ask { low: 10.0, ..ask(d, None, &low) });
        assert_eq!([10.0, 11.0, 10.0].map(&mut at), [10.0, 20.0, 10.0]);
        // One that reaches the top ends there.
        let mut s = Shaper::default();
        assert_eq!(s.next(t, &Ask { high: 90.0, ..ask(85.0, None, &[[80.0, 100.0]]) }), 90.0);
    }

    #[test]
    fn a_fan_stops_cleanly_and_starts_with_a_push() {
        let t0 = Instant::now();
        let mut s = Shaper::default();
        let mut tick = |at: u64, duty: f64, rpm: u32| {
            let d = s.next(t0 + secs(at), &ask(duty, Some(EDGE), &[]));
            s.saw(t0 + secs(at), Some(rpm));
            d
        };
        assert_eq!(tick(0, 40.0, 800), 40.0);
        assert_eq!(tick(1, 22.0, 500), 24.0, "the lowest it keeps turning at");
        assert_eq!(tick(2, 21.0, 200), 0.0, "stops");
        assert_eq!(tick(3, 15.0, 0), 0.0);
        // Asked for a speed it turns at, not one it starts at: after 30 s.
        assert_eq!(tick(10, 26.0, 0), 0.0);
        assert_eq!(tick(39, 26.0, 0), 0.0);
        assert_eq!(tick(40, 26.0, 0), 35.0, "the push");
        assert_eq!(tick(41, 26.0, 0), 35.0);
        assert_eq!(tick(42, 26.0, 300), 35.0, "it turns");
        assert_eq!(tick(44, 26.0, 700), 35.0);
        assert_eq!(tick(45, 26.0, 700), 26.0);
        // Down and up again in between: the wait starts over.
        assert_eq!(tick(50, 10.0, 0), 0.0);
        assert_eq!(tick(60, 26.0, 0), 0.0);
        assert_eq!(tick(70, 10.0, 0), 0.0);
        assert_eq!(tick(80, 26.0, 0), 0.0);
        assert_eq!(tick(100, 26.0, 0), 0.0);
        // As much as it starts at: at once.
        assert_eq!(tick(101, 30.0, 0), 35.0);
        assert_eq!(tick(102, 70.0, 100), 70.0, "never slower than asked for");
        // Blocked or unplugged: it keeps trying, until it is asked to stand.
        let mut s = Shaper::default();
        for i in 0..100 {
            let d = s.next(t0 + secs(i), &ask(26.0, Some(EDGE), &[]));
            s.saw(t0 + secs(i), Some(0));
            assert_eq!(d, if i < 3 { 26.0 } else { 35.0 }, "at {i} s");
        }
        assert_eq!(s.next(t0 + secs(100), &ask(20.0, Some(EDGE), &[])), 0.0);
        // A lost sensor waits for nothing.
        assert_eq!(s.next(t0 + secs(101), &Ask { alarm: true, ..ask(25.0, Some(EDGE), &[]) }), 35.0);
        // The channel's own lowest speed instead of 0 %.
        assert_eq!(s.next(t0 + secs(102), &Ask { low: 10.0, ..ask(15.0, Some(EDGE), &[]) }), 10.0);
    }

    #[test]
    fn a_fan_without_readings_gets_a_short_push() {
        let t0 = Instant::now();
        let mut s = Shaper::default();
        assert_eq!(s.next(t0, &ask(0.0, Some(EDGE), &[])), 0.0);
        let got: Vec<f64> = (1..9)
            .map(|i| {
                let d = s.next(t0 + secs(i), &ask(32.0, Some(EDGE), &[]));
                s.saw(t0 + secs(i), None);
                d
            })
            .collect();
        assert_eq!(got, [35.0, 35.0, 35.0, 35.0, 35.0, 32.0, 32.0, 32.0]);
    }

    #[test]
    fn stopping_and_skipping_together() {
        let t = Instant::now();
        let skip = [[15.0, 40.0]];
        let mut s = Shaper::default();
        let mut at = |d: f64| s.next(t, &ask(d, Some(EDGE), &skip));
        // Below the speed it stops at it stands, though that is in the range.
        assert_eq!([50.0, 30.0, 22.0, 20.0].map(&mut at), [50.0, 40.0, 40.0, 0.0]);
    }

    #[test]
    fn a_fan_a_test_run_left_standing_is_started() {
        let t0 = Instant::now();
        // Nothing known of it: full speed until it turns, then as asked.
        let mut s = Shaper::default();
        s.saw(t0, Some(0));
        s.after_test(t0);
        let mut tick = |at: u64, rpm: u32| {
            let d = s.next(t0 + secs(at), &ask(26.0, None, &[]));
            s.saw(t0 + secs(at), Some(rpm));
            d
        };
        assert_eq!([(1, 0), (2, 400), (4, 900), (5, 900), (6, 500)].map(|(at, rpm)| tick(at, rpm)), [100.0, 100.0, 100.0, 26.0, 26.0]);
        // One that never does isn't kept at full speed, nor one asked for 0 %.
        s.after_test(t0);
        s.saw(t0, Some(0));
        s.after_test(t0);
        assert_eq!(s.next(t0 + secs(14), &ask(26.0, None, &[])), 100.0);
        assert_eq!(s.next(t0 + secs(15), &ask(26.0, None, &[])), 26.0);
        s.after_test(t0);
        assert_eq!(s.next(t0, &ask(0.0, None, &[])), 0.0);
        // One that turns goes on as asked.
        s.saw(t0, Some(700));
        s.after_test(t0);
        assert_eq!(s.next(t0, &ask(26.0, None, &[])), 26.0);
    }
}
