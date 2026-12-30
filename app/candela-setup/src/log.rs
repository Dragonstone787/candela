//! Setup's log, next to the service's and the tray app's:
//! `%LOCALAPPDATA%\candela\setup.log`. Setup shows its problems in its window; the
//! log keeps every step for when something needs explaining later. The parts that
//! run with administrator rights write nothing in the user's profile: their log is
//! `setup.log` in the program folder for all users.

use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

/// The log's file name.
pub const FILE: &str = "setup.log";

static LOG: Mutex<Option<File>> = Mutex::new(None);

/// Opens the log for appending; starts it over once it exceeds 1 MB.
pub fn init(path: &Path) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let too_big = std::fs::metadata(path).is_ok_and(|m| m.len() > 1 << 20);
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(!too_big)
        .write(true)
        .truncate(too_big)
        .open(path);
    if let Ok(file) = file {
        *LOG.lock().unwrap_or_else(|e| e.into_inner()) = Some(file);
    }
}

/// Closes the log (before the uninstaller deletes its folder).
pub fn close() {
    *LOG.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Appends a line with a UTC timestamp (as the service's and the app's logs do).
pub fn write(message: &str) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let line = format!("{} {message}\n", utc_timestamp(now));
    if let Some(file) = LOG.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        let _ = file.write_all(line.as_bytes());
    }
}

/// `2026-12-08T19:20:01Z` for seconds since 1970.
pub fn utc_timestamp(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rest = secs % 86_400;
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    )
}

/// Logs a formatted line.
#[cfg_attr(not(windows), allow(unused_macros))]
macro_rules! log {
    ($($arg:tt)*) => { $crate::log::write(&format!($($arg)*)) };
}
#[cfg_attr(not(windows), allow(unused_imports))]
pub(crate) use log;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_are_utc_dates() {
        assert_eq!(utc_timestamp(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc_timestamp(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(utc_timestamp(1_796_843_201), "2026-12-09T19:06:41Z");
    }

    #[test]
    fn lines_go_to_the_file() {
        let dir = crate::package::tests::temp_dir("log");
        let path = dir.join("candela").join("setup.log");
        init(&path);
        log!("installing into {}", "C:\\x");
        close();
        write("not written after close");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.ends_with("Z installing into C:\\x\n"), "{text}");
        assert_eq!(text.lines().count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
