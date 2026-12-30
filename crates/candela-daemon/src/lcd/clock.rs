//! The local time for dashboards and hardware-monitor templates (`{time}`,
//! `{date}`, a clock's hands), written as this PC writes it: a 12- or 24-hour
//! clock, the month or the day first. Windows: the user's region settings.
//! Elsewhere: the territory of the locale (`LC_ALL`, `LC_TIME`, `LANG`).

use crate::state::lock;
use candela_lcd::render::LocalTime;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How the PC writes times and dates is read again after this long, so a change
/// in its settings shows within a minute.
const STYLE_FOR: Duration = Duration::from_secs(60);

/// How this PC writes times and dates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Style {
    twelve_hour: bool,
    month_first: bool,
}

static STYLE: Mutex<Option<(Style, Instant)>> = Mutex::new(None);

/// The local date and time now.
pub fn now() -> LocalTime {
    let t = time::OffsetDateTime::now_utc().to_offset(crate::gamelog::local_offset());
    let style = style();
    LocalTime {
        year: t.year(),
        month: u8::from(t.month()),
        day: t.day(),
        weekday: t.weekday().number_days_from_monday(),
        hour: t.hour(),
        minute: t.minute(),
        second: t.second(),
        twelve_hour: style.twelve_hour,
        month_first: style.month_first,
    }
}

fn style() -> Style {
    let mut cached = lock(&STYLE);
    let now = Instant::now();
    match *cached {
        Some((style, at)) if now.saturating_duration_since(at) < STYLE_FOR => style,
        _ => {
            let style = read_style();
            *cached = Some((style, now));
            style
        }
    }
}

#[cfg(windows)]
fn read_style() -> Style {
    use windows::Win32::System::Registry::HKEY_CURRENT_USER;
    let read = |name: &str| crate::system::win::reg_string(HKEY_CURRENT_USER, r"Control Panel\International", Some(name));
    // The long date is the one written with names ("Wednesday, December 16").
    let time = read("sShortTime").or_else(|| read("sTimeFormat"));
    let date = read("sLongDate").or_else(|| read("sShortDate"));
    Style {
        twelve_hour: time.as_deref().is_some_and(twelve_hour_pattern),
        month_first: date.as_deref().is_some_and(month_first_pattern),
    }
}

#[cfg(not(windows))]
fn read_style() -> Style {
    ["LC_ALL", "LC_TIME", "LANG"]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
        .map_or_else(Style::default, |locale| locale_style(&locale))
}

/// The pattern's letters outside quoted text (`'Uhr'`), in runs of the same letter.
#[cfg(any(windows, test))]
fn runs(pattern: &str) -> Vec<(char, usize)> {
    let mut quoted = false;
    let mut out: Vec<(char, usize)> = Vec::new();
    for c in pattern.chars() {
        if c == '\'' || c == '"' {
            quoted = !quoted;
            continue;
        }
        if quoted || !c.is_ascii_alphabetic() {
            out.push((' ', 1));
            continue;
        }
        match out.last_mut() {
            Some((last, n)) if *last == c => *n += 1,
            _ => out.push((c, 1)),
        }
    }
    out
}

/// A Windows time pattern (`h:mm tt`, `HH:mm`) with a 12-hour clock: `h` is the
/// hour of a 12-hour clock, `H` of a 24-hour one.
#[cfg(any(windows, test))]
fn twelve_hour_pattern(pattern: &str) -> bool {
    runs(pattern).iter().find(|(c, _)| matches!(c, 'h' | 'H')).is_some_and(|(c, _)| *c == 'h')
}

/// A Windows date pattern (`dddd, MMMM d, yyyy`, `dd MMMM yyyy`) with the month
/// before the day. `ddd` and `dddd` are the weekday, not the day.
#[cfg(any(windows, test))]
fn month_first_pattern(pattern: &str) -> bool {
    let runs = runs(pattern);
    let month = runs.iter().position(|&(c, _)| c == 'M');
    let day = runs.iter().position(|&(c, n)| c == 'd' && n <= 2);
    matches!((month, day), (Some(m), Some(d)) if m < d)
}

/// The style of a POSIX locale (`en_US.UTF-8`) by its territory: a 12-hour clock
/// where most people use one, the month first in the US and the Philippines.
#[cfg(any(not(windows), test))]
fn locale_style(locale: &str) -> Style {
    let base = locale.split(['.', '@']).next().unwrap_or("");
    let mut parts = base.split(['_', '-']);
    let language = parts.next().unwrap_or("");
    let territory = parts.next().unwrap_or("");
    Style {
        twelve_hour: matches!(territory, "US" | "AU" | "NZ" | "PH" | "IN" | "PK")
            || (territory == "CA" && language == "en"),
        month_first: matches!(territory, "US" | "PH"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_time_patterns() {
        assert!(twelve_hour_pattern("h:mm tt"));
        assert!(twelve_hour_pattern("hh:mm tt"));
        assert!(!twelve_hour_pattern("HH:mm"));
        assert!(!twelve_hour_pattern("H:mm"));
        assert!(!twelve_hour_pattern("'h' HH:mm"), "quoted text is not the clock");
        assert!(!twelve_hour_pattern(""));
    }

    #[test]
    fn windows_date_patterns() {
        assert!(month_first_pattern("dddd, MMMM d, yyyy"), "US");
        assert!(month_first_pattern("MMMM d, yyyy"), "English Canada");
        assert!(month_first_pattern("M/d/yyyy"));
        assert!(month_first_pattern("yyyy'年'M'月'd'日'"));
        assert!(!month_first_pattern("dd MMMM yyyy"), "UK");
        assert!(!month_first_pattern("dddd, d. MMMM yyyy"), "Germany");
        assert!(!month_first_pattern("'den 'd MMMM yyyy"), "Sweden: the quoted d is not the day");
        assert!(!month_first_pattern("dd.MM.yyyy"));
        assert!(!month_first_pattern(""));
    }

    #[test]
    fn locales() {
        let style = |l: &str| {
            let s = locale_style(l);
            (s.twelve_hour, s.month_first)
        };
        assert_eq!(style("en_US.UTF-8"), (true, true));
        assert_eq!(style("en_GB.UTF-8"), (false, false));
        assert_eq!(style("de_DE.UTF-8@euro"), (false, false));
        assert_eq!(style("en_AU.UTF-8"), (true, false));
        assert_eq!(style("en_CA.UTF-8"), (true, false));
        assert_eq!(style("fr_CA.UTF-8"), (false, false));
        assert_eq!(style("C.UTF-8"), (false, false));
        assert_eq!(style("POSIX"), (false, false));
    }

    #[test]
    fn now_is_a_plausible_time() {
        let t = now();
        assert!(t.year >= 2024 && (1..=12).contains(&t.month) && (1..=31).contains(&t.day));
        assert!(t.weekday < 7 && t.hour < 24 && t.minute < 60 && t.second < 61);
    }
}
