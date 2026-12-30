//! The tries at the ASUS motherboard panel's picture. The panel can't be plugged in
//! again, another program (Armoury Crate) may hold it, and at boot it may take a
//! while, so Candela tries again by itself, but not for ever: at most [`LIMIT`]
//! times in a row, whatever failed (the panel wasn't found, couldn't be opened, or
//! its mode or pictures failed), within about 15 minutes ([`WAITS`]). Then nothing
//! more is sent to it.
//!
//! One count for both who can try: a rescan while no worker has the panel
//! ([`super::LcdManager`]), and the worker while it has it open ([`super::worker`]).
//! A try begins with [`PanelTries::begin`] and fails with [`PanelTries::fail`]; what
//! else goes wrong until the next one belongs to the same try. A screen that went
//! well for [`HEALTHY_AFTER`] has none behind it. [`PanelTries::again`] starts the
//! count over and is due at once, but never sooner than [`LEAST`] after a failure.

use super::worker::HEALTHY_AFTER;
use crate::state::lock;
use candela_lcd::drivers::asus_rog_lcd::LIVE_RETRY_MIN;
use serde::Serialize;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Tries in a row before Candela stops.
pub const LIMIT: u32 = 10;
/// The least time from a failure to the next try: the driver's own floor.
pub const LEAST: Duration = LIVE_RETRY_MIN;
/// Seconds from a failure to the next try, by the tries made so far (none: the
/// picture had run well). Together just under 15 minutes.
const WAITS: [u64; LIMIT as usize] = [20, 20, 30, 45, 60, 90, 120, 150, 180, 180];
/// The panel appearing this soon after a failure is no plugging in: it restarted
/// (perhaps over what it was sent), which must not start the count over each time.
const RESTARTED: Duration = Duration::from_secs(30);

/// Why there is no picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// Armoury Crate runs, which may hold the panel: told rather than the others.
    ArmouryCrate,
    NotFound,
    NotOpened,
    /// It failed while it was open.
    NoAnswer,
}

impl Reason {
    fn text(self) -> &'static str {
        match self {
            Reason::ArmouryCrate => "Armoury Crate is running",
            Reason::NotFound => "It wasn't found",
            Reason::NotOpened => "It can't be opened",
            Reason::NoAnswer => "It doesn't answer",
        }
    }
}

/// The tries as the API tells them, while there is no picture.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TriesView {
    /// The try under way or coming next; once stopped, all that were made.
    pub count: u32,
    pub limit: u32,
    /// Candela tries no more by itself.
    pub stopped: bool,
    pub reason: Reason,
    /// What failed, as the driver said it.
    #[serde(skip)]
    pub detail: String,
}

impl TriesView {
    /// For `status.error`.
    pub fn text(&self) -> String {
        format!("{} ({})", self.reason.text(), self.detail)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Phase {
    /// Nothing to try: it runs well, or isn't wanted.
    #[default]
    Idle,
    /// A try is under way; since when it goes well.
    Trying(Option<Instant>),
    /// The next try is at this time.
    Waiting(Instant),
    Stopped,
}

#[derive(Debug, Default)]
struct Inner {
    phase: Phase,
    /// Tries begun since it last ran well, or since the count started over.
    made: u32,
    /// Why there is no picture; none while there is one.
    trouble: Option<(Reason, String)>,
    /// The last failure, kept when the panel is turned off, so that turning it on
    /// doesn't try too soon either.
    failed: Option<(Instant, Reason, String)>,
    /// Whether Armoury Crate ran at the last look; none before the first.
    armoury: Option<bool>,
}

#[derive(Debug, Default)]
pub struct PanelTries(Mutex<Inner>);

impl PanelTries {
    /// A try begins, if one is due or none was needed so far (the first opening).
    /// Within a try under way it changes nothing.
    pub fn begin(&self, now: Instant) {
        let mut t = lock(&self.0);
        match t.phase {
            Phase::Waiting(at) if at <= now => {}
            Phase::Idle => t.made = 0,
            _ => return,
        }
        t.made += 1;
        t.phase = Phase::Trying(None);
    }

    /// The worker's next try, if one is due: a first mode, or another one on a panel
    /// that runs well, is none.
    pub fn begin_next(&self, now: Instant) {
        if self.in_trouble() {
            self.begin(now);
        }
    }

    /// There is no picture (any more).
    pub fn fail(&self, now: Instant, reason: Reason, detail: &str) {
        let mut t = lock(&self.0);
        let first = t.trouble.is_none();
        t.trouble = Some((reason, detail.to_string()));
        if matches!(t.phase, Phase::Waiting(_) | Phase::Stopped) {
            return; // The same try.
        }
        if t.phase == Phase::Idle {
            t.made = 0;
        }
        t.failed = Some((now, reason, detail.to_string()));
        let what = format!("the motherboard's LCD panel: {} ({detail})", reason.text());
        if t.made >= LIMIT {
            t.phase = Phase::Stopped;
            tracing::warn!("{what}; stopped after {LIMIT} tries");
            return;
        }
        let wait = Duration::from_secs(WAITS[t.made as usize]).max(LEAST);
        t.phase = Phase::Waiting(now + wait);
        let next = format!("{what}; try {} of {LIMIT} in {} s", t.made + 1, wait.as_secs());
        if first {
            tracing::warn!("{next}");
        } else {
            tracing::info!("{next}");
        }
    }

    /// The worker looked after its open screen, and it shows what it should (`well`)
    /// or something is amiss.
    pub fn runs(&self, now: Instant, well: bool) {
        let mut t = lock(&self.0);
        let Phase::Trying(since) = t.phase else { return };
        if !well {
            t.phase = Phase::Trying(None);
            return;
        }
        t.trouble = None;
        let since = since.unwrap_or(now);
        t.phase = if now.saturating_duration_since(since) >= HEALTHY_AFTER {
            t.made = 0;
            Phase::Idle
        } else {
            Phase::Trying(Some(since))
        };
    }

    /// Starts the count over (the user asked, the PC woke, the panel was plugged in,
    /// Armoury Crate ended) with a try at `at`, or [`LEAST`] after the last failure if
    /// that is later. Nothing while there is no trouble.
    pub fn again(&self, at: Instant) {
        let mut t = lock(&self.0);
        if !matches!(t.phase, Phase::Waiting(_) | Phase::Stopped) {
            return;
        }
        t.made = 0;
        t.phase = Phase::Waiting(t.failed.as_ref().map_or(at, |f| at.max(f.0 + LEAST)));
        tracing::info!("the motherboard's LCD panel: its tries start over");
    }

    /// The panel appeared among the USB devices. Whether that counts as plugged in.
    pub fn plugged(&self, now: Instant) -> bool {
        let new = {
            let t = lock(&self.0);
            matches!(t.phase, Phase::Waiting(_) | Phase::Stopped)
                && t.failed.as_ref().is_none_or(|f| now.saturating_duration_since(f.0) >= RESTARTED)
        };
        if new {
            self.again(now);
        }
        new
    }

    /// Whether Armoury Crate runs, as the process list says. Its end starts the count
    /// over. Only told while there is trouble.
    pub fn armoury(&self, running: bool, now: Instant) {
        let before = lock(&self.0).armoury.replace(running);
        if before == Some(true) && !running {
            self.again(now);
        }
    }

    /// The panel isn't wanted (turned off, handed back) or isn't expected: nothing is tried.
    pub fn clear(&self) {
        let mut t = lock(&self.0);
        *t = Inner { failed: t.failed.take(), ..Inner::default() };
    }

    /// The panel is wanted, and nobody has it: a first try too soon after a failure
    /// (the panel was turned off and on) waits.
    pub fn wanted(&self, now: Instant) {
        let mut t = lock(&self.0);
        if t.phase == Phase::Idle
            && let Some((at, reason, detail)) = t.failed.clone()
            && at + LEAST > now
        {
            t.phase = Phase::Waiting(at + LEAST);
            t.trouble = Some((reason, detail));
        }
    }

    /// Nothing may be sent now: the next try isn't due, or there is none.
    pub fn rests(&self, now: Instant) -> bool {
        match lock(&self.0).phase {
            Phase::Waiting(at) => at > now,
            Phase::Stopped => true,
            _ => false,
        }
    }

    /// The next try, while one is waited for.
    pub fn next(&self) -> Option<Instant> {
        match lock(&self.0).phase {
            Phase::Waiting(at) => Some(at),
            _ => None,
        }
    }

    /// Whether it waits for its next try or has stopped.
    pub fn in_trouble(&self) -> bool {
        matches!(lock(&self.0).phase, Phase::Waiting(_) | Phase::Stopped)
    }

    pub fn view(&self) -> Option<TriesView> {
        let t = lock(&self.0);
        let (reason, detail) = t.trouble.clone()?;
        let waiting = matches!(t.phase, Phase::Waiting(_));
        Some(TriesView {
            count: t.made + u32::from(waiting),
            limit: LIMIT,
            stopped: t.phase == Phase::Stopped,
            reason: if t.armoury == Some(true) { Reason::ArmouryCrate } else { reason },
            detail,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Duration = Duration::from_secs(1);

    /// Lets every try fail at once, looking each second for `secs`; when each began.
    fn failing(t: &PanelTries, t0: Instant, from: u32, secs: u32) -> Vec<u32> {
        let mut tried = Vec::new();
        for n in from..from + secs {
            let now = t0 + S * n;
            if t.next().is_some_and(|at| at <= now) {
                t.begin(now);
                t.fail(now, Reason::NoAnswer, "x");
                tried.push(n);
            }
        }
        tried
    }

    #[test]
    fn ten_tries_within_a_quarter_of_an_hour_then_none() {
        let (t, t0) = (PanelTries::default(), Instant::now());
        // The picture ran well, then stopped: ten tries.
        t.fail(t0, Reason::NoAnswer, "x");
        assert_eq!(t.view().unwrap().count, 1);
        let tried = failing(&t, t0, 0, 100_000);
        assert_eq!(tried.len(), 10);
        assert!(tried[0] >= 20 && tried.windows(2).all(|w| w[1] - w[0] >= 20), "{tried:?}");
        assert!(tried[9] <= 15 * 60, "{tried:?}");
        let v = t.view().unwrap();
        assert!(v.stopped && (v.count, v.limit) == (10, 10));
        // At boot the first opening is the first try.
        let t = PanelTries::default();
        t.begin(t0);
        t.fail(t0, Reason::NotFound, "x");
        assert_eq!(t.view().unwrap().count, 2);
        assert_eq!(failing(&t, t0, 0, 100_000).len(), 9);
    }

    #[test]
    fn what_fails_within_a_try_counts_once_and_a_good_run_ends_the_count() {
        let (t, t0) = (PanelTries::default(), Instant::now());
        t.begin(t0);
        t.begin(t0); // The worker's part of the rescan's try.
        t.fail(t0, Reason::NoAnswer, "live");
        t.fail(t0 + S, Reason::NoAnswer, "the worker ended");
        assert_eq!(t.view().unwrap().count, 2);
        assert_eq!(t.next(), Some(t0 + S * 20), "a second failure doesn't move the next try");
        t.begin(t0 + S * 19);
        assert!(t.rests(t0 + S * 19), "not before its time");
        // Try 2 goes well, but not for long: it counts.
        let t1 = t0 + S * 20;
        t.begin(t1);
        assert_eq!(t.view().unwrap().count, 2);
        t.runs(t1, true);
        assert_eq!(t.view(), None, "a picture: nothing to tell");
        t.runs(t1 + S * 59, true);
        t.fail(t1 + S * 59, Reason::NoAnswer, "x");
        assert_eq!(t.view().unwrap().count, 3);
        // Try 3 runs a minute: forgotten.
        let t2 = t1 + S * 200;
        t.begin(t2);
        t.runs(t2, true);
        t.runs(t2 + S * 60, true);
        t.fail(t2 + S * 61, Reason::NoAnswer, "x");
        assert_eq!(t.view().unwrap().count, 1);
    }

    #[test]
    fn starting_over_tries_at_once_but_never_too_soon() {
        let (t, t0) = (PanelTries::default(), Instant::now());
        t.again(t0);
        assert_eq!(t.next(), None, "nothing is wrong");
        t.fail(t0, Reason::NoAnswer, "x");
        failing(&t, t0, 0, 2000);
        assert!(t.view().unwrap().stopped);
        t.again(t0 + S * 5000);
        assert_eq!(t.next(), Some(t0 + S * 5000));
        assert_eq!(t.view().unwrap().count, 1);
        // The user asks again and again: still 20 s apart, and ten tries each time.
        t.begin(t0 + S * 5000);
        t.fail(t0 + S * 5000, Reason::NoAnswer, "x");
        for n in 0..5 {
            t.again(t0 + S * (5001 + n));
            assert_eq!(t.next(), Some(t0 + S * 5020));
        }
        assert_eq!(failing(&t, t0, 5001, 100_000).len(), 10);
        // Turned off and on: the least pause still holds.
        t.again(t0 + S * 200_000);
        t.begin(t0 + S * 200_000);
        t.fail(t0 + S * 200_000, Reason::NoAnswer, "x");
        t.clear();
        assert_eq!((t.view(), t.next()), (None, None));
        t.wanted(t0 + S * 200_005);
        assert_eq!(t.next(), Some(t0 + S * 200_020));
        t.clear();
        t.wanted(t0 + S * 200_020);
        assert_eq!(t.next(), None, "long enough ago");
    }

    #[test]
    fn plugging_it_in_and_the_end_of_armoury_crate_start_over() {
        let (t, t0) = (PanelTries::default(), Instant::now());
        t.fail(t0, Reason::NoAnswer, "x");
        let last = *failing(&t, t0, 0, 2000).last().unwrap();
        assert!(!t.plugged(t0 + S * (last + 5)), "it restarted by itself");
        assert!(t.view().unwrap().stopped);
        assert!(t.plugged(t0 + S * (last + 100)));
        assert_eq!(failing(&t, t0, last + 100, 2000).len(), 10);
        let at = last + 5000;
        // Not running, starting and running on change nothing; its end does.
        for (n, running) in [false, true, true].into_iter().enumerate() {
            t.armoury(running, t0 + S * (at + n as u32));
            assert!(t.view().unwrap().stopped);
        }
        assert_eq!(t.view().unwrap().reason, Reason::ArmouryCrate);
        t.armoury(false, t0 + S * (at + 10));
        assert_eq!(t.view().unwrap().reason, Reason::NoAnswer);
        assert_eq!(failing(&t, t0, at + 10, 2000).len(), 10);
    }
}
