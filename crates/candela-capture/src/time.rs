//! Wall-clock time in microseconds since the Unix epoch, the base of every capture
//! timestamp (USBPcap's and usbmon's packets carry wall-clock times too), and the
//! dates and ids made from it.

use std::time::{SystemTime, UNIX_EPOCH};

/// Now, in microseconds since 1970-01-01 UTC.
pub fn now_us() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_micros()).unwrap_or(i64::MAX),
        Err(e) => -i64::try_from(e.duration().as_micros()).unwrap_or(i64::MAX),
    }
}

/// The civil date of a day count since 1970-01-01 (proleptic Gregorian), after
/// Howard Hinnant's `civil_from_days` (public domain).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// Date and time (UTC) of `us`: `(year, month, day, hour, minute, second)`.
fn parts(us: i64) -> (i64, u32, u32, u32, u32, u32) {
    let secs = us.div_euclid(1_000_000);
    let (date, time) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let (y, m, d) = civil_from_days(date);
    let time = time as u32;
    (y, m, d, time / 3600, time / 60 % 60, time % 60)
}

/// `us` as an RFC 3339 UTC time to the second: `"2026-12-10T15:30:12Z"`.
pub fn rfc3339(us: i64) -> String {
    let (y, mo, d, h, mi, s) = parts(us);
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")
}

/// A capture's id from its start: `"20261210-153012-4f2a"` (UTC), the last part from
/// the microseconds so two captures in one second still differ. Only digits, letters
/// and `-`, so it is safe in file names and URLs.
pub fn session_id(us: i64) -> String {
    let (y, mo, d, h, mi, s) = parts(us);
    let micros = us.rem_euclid(1_000_000) as u32;
    // Spread the microseconds over four hex digits.
    let tail = (micros.wrapping_mul(2_654_435_761) >> 16) & 0xFFFF;
    format!("{y:04}{mo:02}{d:02}-{h:02}{mi:02}{s:02}-{tail:04x}")
}

/// Whether `id` looks like an id this crate makes (and so is safe as a file name).
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        && !id.starts_with('-')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_ids() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        // 2026-12-10 15:30:12 UTC.
        let t = 1_796_916_612_000_000;
        assert_eq!(rfc3339(t), "2026-12-10T15:30:12Z");
        assert_eq!(rfc3339(t + 999_999), "2026-12-10T15:30:12Z");
        // A leap day and the turn of a century.
        assert_eq!(rfc3339(951_782_400_000_000), "2000-02-29T00:00:00Z");
        assert_eq!(rfc3339(-1), "1969-12-31T23:59:59Z");
        let id = session_id(t + 123);
        assert!(id.starts_with("20261210-153012-"), "{id}");
        assert_ne!(id, session_id(t + 124));
        assert!(valid_id(&id));
        for bad in ["", "../x", "a/b", "-x", "a b", &"x".repeat(65)] {
            assert!(!valid_id(bad), "{bad}");
        }
        assert!(now_us() > t - 400 * 86_400 * 1_000_000);
    }
}
