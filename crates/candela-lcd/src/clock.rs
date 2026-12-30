//! Time for drivers: real in production, virtual in tests so pacing can be checked
//! exactly and timeouts don't slow the test suite down.

use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How often [`Clock::sleep_unless`] looks at its stop condition.
const STOP_CHECK: Duration = Duration::from_millis(100);

/// The time source drivers use for every delay and deadline.
pub trait Clock: Send + Sync {
    fn now(&self) -> Instant;
    fn sleep(&self, d: Duration);

    /// Sleeps for `d` unless `stop` becomes true first (checked at least every
    /// 100 ms). Returns false when it stopped early.
    fn sleep_unless(&self, d: Duration, stop: &dyn Fn() -> bool) -> bool {
        let end = self.now() + d;
        loop {
            if stop() {
                return false;
            }
            let left = end.saturating_duration_since(self.now());
            if left.is_zero() {
                return true;
            }
            self.sleep(left.min(STOP_CHECK));
        }
    }
}

/// Wall-clock time and real sleeps.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn sleep(&self, d: Duration) {
        if !d.is_zero() {
            std::thread::sleep(d);
        }
    }
}

static LOCAL_OFFSET: OnceLock<fn() -> i32> = OnceLock::new();

/// Tells this crate how far local time is from UTC, in seconds; the service calls it
/// once at its start. Without it, local time is UTC.
pub fn set_local_offset(offset: fn() -> i32) {
    let _ = LOCAL_OFFSET.set(offset);
}

/// The local date and time now, as [`utc_civil`] gives it: for a screen with a clock
/// of its own.
pub fn local_civil() -> (u16, u8, u8, u8, u8, u8) {
    let offset = LOCAL_OFFSET.get().map_or(0, |f| f());
    let utc = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    utc_civil(utc.saturating_add_signed(i64::from(offset)))
}

/// Seconds since the Unix epoch broken down into UTC calendar fields
/// `(year, month, day, hour, minute, second)`.
pub fn utc_civil(unix_secs: u64) -> (u16, u8, u8, u8, u8, u8) {
    let days = (unix_secs / 86_400) as i64;
    let secs = unix_secs % 86_400;
    // Days to civil date (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u8;
    let year = (yoe + era * 400 + i64::from(month <= 2)) as u16;
    (
        year,
        month,
        day,
        (secs / 3_600) as u8,
        (secs / 60 % 60) as u8,
        (secs % 60) as u8,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sleep_unless_stops_early() {
        let clock = SystemClock;
        let t0 = Instant::now();
        assert!(!clock.sleep_unless(Duration::from_secs(10), &|| true));
        assert!(clock.sleep_unless(Duration::from_millis(5), &|| false));
        let calls = std::sync::atomic::AtomicU32::new(0);
        let stop = || calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed) >= 1;
        assert!(!clock.sleep_unless(Duration::from_secs(10), &stop));
        assert!(t0.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn civil_dates() {
        assert_eq!(utc_civil(0), (1970, 1, 1, 0, 0, 0));
        // 2024-02-29T12:34:56Z
        assert_eq!(utc_civil(1_709_210_096), (2024, 2, 29, 12, 34, 56));
        // 2026-12-07T23:59:59Z
        assert_eq!(utc_civil(1_796_687_999), (2026, 12, 7, 23, 59, 59));
    }
}
