//! When a drive is asked something: slowly, and a hard disk that rests not at all.
//!
//! Asking a drive for its temperature or health is a command to the drive itself.
//! It would wake a hard disk that stopped spinning, and asked again and again, one
//! would never stop. Whether it sleeps can't be asked without administrator rights,
//! so a hard disk is asked only while it works: up to [`WORKS_FOR`] after it last
//! read or wrote something, by the system's own counters, which don't touch it.
//! Meanwhile the last values stay: a disk at rest only cools down, and a fan curve
//! on it keeps its input.

use std::time::{Duration, Instant};

/// How long after its last transfer a hard disk counts as working.
const WORKS_FOR: Duration = Duration::from_secs(30);
/// A PC that started this recently has its disks still spinning.
const JUST_STARTED: Duration = Duration::from_secs(300);
/// A question a drive never answered is asked again this often.
const NO_ANSWER: Duration = Duration::from_secs(600);
/// The last answer is dropped after this many without one in a row.
const FORGET_AFTER: u32 = 3;

/// Whether a hard disk works, by what it transferred.
#[derive(Debug)]
pub(crate) struct Rest {
    count: Option<u64>,
    worked: Option<Instant>,
}

impl Rest {
    /// `up`: how long the PC has been running. Of a disk found later nothing is
    /// known until it transfers something.
    pub(crate) fn new(up: Duration, now: Instant) -> Self {
        Self { count: None, worked: (up < JUST_STARTED).then_some(now) }
    }

    /// `count`: anything that grows with each transfer (bytes, sectors).
    pub(crate) fn saw(&mut self, count: u64, now: Instant) {
        if self.count.replace(count).is_some_and(|c| c != count) {
            self.worked = Some(now);
        }
    }

    pub(crate) fn works(&self, now: Instant) -> bool {
        self.worked.is_some_and(|t| now.saturating_duration_since(t) < WORKS_FOR)
    }
}

/// A value asked for now and then.
#[derive(Debug)]
pub(crate) struct Paced<T> {
    every: Duration,
    next: Option<Instant>,
    value: Option<T>,
    /// Answers missing since the last one.
    missed: u32,
}

impl<T> Paced<T> {
    pub(crate) fn new(every: Duration) -> Self {
        Self { every, next: None, value: None, missed: 0 }
    }

    pub(crate) fn due(&self, now: Instant) -> bool {
        self.next.is_none_or(|t| now >= t)
    }

    /// Keeps the answer (or that there was none) of a question asked `now`.
    pub(crate) fn keep(&mut self, answer: Option<T>, now: Instant) {
        if answer.is_some() {
            self.value = answer;
            self.missed = 0;
        } else {
            self.missed = self.missed.saturating_add(1);
            if self.missed >= FORGET_AFTER {
                self.value = None;
            }
        }
        let wait = if self.value.is_none() && self.missed >= FORGET_AFTER { NO_ANSWER.max(self.every) } else { self.every };
        self.next = Some(now + wait);
    }

    pub(crate) fn value(&self) -> Option<&T> {
        self.value.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Duration = Duration::from_secs(1);

    #[test]
    fn a_disk_works_only_a_while_after_a_transfer() {
        let t0 = Instant::now();
        let mut r = Rest::new(Duration::from_secs(86_400), t0);
        assert!(!r.works(t0), "found later: it may sleep");
        r.saw(100, t0);
        assert!(!r.works(t0), "the first count tells nothing");
        r.saw(100, t0 + S);
        assert!(!r.works(t0 + S));
        r.saw(108, t0 + 2 * S);
        assert!(r.works(t0 + 2 * S));
        r.saw(108, t0 + 20 * S);
        assert!(r.works(t0 + 31 * S));
        assert!(!r.works(t0 + 32 * S), "30 s after its last transfer");
        // Right after the PC started it spins anyway.
        let r = Rest::new(60 * S, t0);
        assert!(r.works(t0 + 29 * S) && !r.works(t0 + 30 * S));
    }

    #[test]
    fn a_value_is_kept_between_questions() {
        let t0 = Instant::now();
        let mut p = Paced::new(5 * S);
        assert!(p.due(t0) && p.value().is_none());
        p.keep(Some(41), t0);
        assert!(!p.due(t0 + 4 * S) && p.due(t0 + 5 * S));
        assert_eq!(p.value(), Some(&41));
        // A failed read or two change nothing; the third drops the value.
        p.keep(None, t0 + 5 * S);
        p.keep(None, t0 + 10 * S);
        assert_eq!(p.value(), Some(&41));
        p.keep(None, t0 + 15 * S);
        assert_eq!(p.value(), None);
        assert!(!p.due(t0 + 600 * S) && p.due(t0 + 615 * S), "then every 10 minutes");
        p.keep(Some(42), t0 + 615 * S);
        assert!(p.due(t0 + 620 * S));
    }
}
