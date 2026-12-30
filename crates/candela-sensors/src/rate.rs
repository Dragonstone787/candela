//! Speeds from counters that only grow (bytes sent, sectors read).

use std::time::{Duration, Instant};

/// Longer without a look (the PC slept, the thread waited) says nothing of now.
const LONGEST: Duration = Duration::from_secs(10);

/// One counter's speed.
#[derive(Debug, Default)]
pub(crate) struct Rate {
    last: Option<(u64, Instant)>,
}

impl Rate {
    /// How much `count` grew a second since the last look. None at the first, after a
    /// long gap, and when it went back: it was reset (the drive or adapter came anew).
    pub(crate) fn step(&mut self, count: u64, now: Instant) -> Option<f64> {
        let (before, at) = self.last.replace((count, now))?;
        let time = now.saturating_duration_since(at);
        let grown = count.checked_sub(before)?;
        (!time.is_zero() && time <= LONGEST).then(|| grown as f64 / time.as_secs_f64())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_counters_speed() {
        let t = Instant::now();
        let ms = Duration::from_millis;
        let mut r = Rate::default();
        assert_eq!(r.step(1000, t), None, "the first look");
        assert_eq!(r.step(3000, t + ms(2000)), Some(1000.0));
        assert_eq!(r.step(3000, t + ms(3000)), Some(0.0));
        assert_eq!(r.step(3000, t + ms(3000)), None, "no time passed");
        assert_eq!(r.step(10, t + ms(4000)), None, "reset");
        assert_eq!(r.step(510, t + ms(4500)), Some(1000.0));
        assert_eq!(r.step(9_000_000, t + ms(60_000)), None, "the PC slept");
        assert_eq!(r.step(9_000_100, t + ms(61_000)), Some(100.0));
    }
}
