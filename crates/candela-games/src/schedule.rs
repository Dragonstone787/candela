//! Time-of-day windows for auto-profile rules: `{"from": "22:00", "to": "07:00",
//! "days": ["fri", "sat"]}`.
//!
//! - `from` is included and `to` is not; a window whose `to` is earlier than its
//!   `from` runs over midnight, and `from` equal to `to` lasts a whole day.
//! - `days` (optional, all days when missing or empty) are the days a window
//!   *starts* on: a Friday 22:00–07:00 window lasts into Saturday morning.
//! - Days are `mon`, `tue`, `wed`, `thu`, `fri`, `sat` and `sun` (full English
//!   names work too, in any case).
//!
//! Times are the PC's local time; the caller passes it in, so this is tested with
//! any clock.

use serde::{Deserialize, Serialize};

/// Minutes in a day.
const DAY: u16 = 24 * 60;
const DAY_NAMES: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
const FULL_NAMES: [&str; 7] = [
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
];

/// A local time: the day of the week and the minute of the day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalTime {
    /// 0 is Monday, 6 Sunday.
    pub weekday: u8,
    /// Minutes since midnight, 0 to 1439.
    pub minute: u16,
}

impl LocalTime {
    /// `weekday` (0 is Monday) at `hour:minute`.
    pub fn new(weekday: u8, hour: u8, minute: u8) -> Self {
        Self {
            weekday: weekday % 7,
            minute: (u16::from(hour) * 60 + u16::from(minute)) % DAY,
        }
    }
}

/// When an auto-profile rule applies (see the module documentation). Kept as
/// written, so a settings file with a mistake still loads; [`TimeWindow::check`]
/// says what is wrong, and a window that doesn't parse never applies.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TimeWindow {
    /// Start, `"HH:MM"` (24-hour clock), included.
    pub from: String,
    /// End, `"HH:MM"`, not included.
    pub to: String,
    /// The days the window starts on; every day when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub days: Vec<String>,
}

impl TimeWindow {
    /// What is wrong with the window, if anything.
    pub fn check(&self) -> Result<(), String> {
        self.parse().map(|_| ())
    }

    /// Whether `now` is inside the window.
    pub fn contains(&self, now: LocalTime) -> bool {
        let Ok((from, to, days)) = self.parse() else {
            return false;
        };
        let starts_on = |weekday: u8| days.is_empty() || days.contains(&weekday);
        let m = now.minute;
        if from < to {
            return (from..to).contains(&m) && starts_on(now.weekday);
        }
        // Over midnight (or a whole day from `from`): the part after `from`
        // belongs to today's window, the part before `to` to yesterday's.
        if m >= from {
            starts_on(now.weekday)
        } else {
            m < to && starts_on((now.weekday + 6) % 7)
        }
    }

    fn parse(&self) -> Result<(u16, u16, Vec<u8>), String> {
        let from = clock(&self.from).ok_or_else(|| {
            format!(
                "time.from must be a time such as \"18:30\" (24-hour clock), not {:?}",
                self.from
            )
        })?;
        let to = clock(&self.to).ok_or_else(|| {
            format!(
                "time.to must be a time such as \"23:00\" (24-hour clock), not {:?}",
                self.to
            )
        })?;
        let mut days = Vec::with_capacity(self.days.len());
        for d in &self.days {
            let lower = d.trim().to_ascii_lowercase();
            let day = DAY_NAMES
                .iter()
                .position(|n| *n == lower)
                .or_else(|| FULL_NAMES.iter().position(|n| *n == lower))
                .ok_or_else(|| {
                    format!(
                        "time.days: {d:?} is not a day; use {}",
                        DAY_NAMES.join(", ")
                    )
                })?;
            days.push(day as u8);
        }
        Ok((from, to, days))
    }
}

/// `"HH:MM"` as minutes since midnight (`"24:00"` is accepted as the end of the day).
fn clock(s: &str) -> Option<u16> {
    let (h, m) = s.trim().split_once(':')?;
    if !(1..=2).contains(&h.len())
        || m.len() != 2
        || !h.bytes().chain(m.bytes()).all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let (h, m): (u16, u16) = (h.parse().ok()?, m.parse().ok()?);
    match (h, m) {
        (24, 0) => Some(0),
        (0..=23, 0..=59) => Some(h * 60 + m),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(from: &str, to: &str, days: &[&str]) -> TimeWindow {
        TimeWindow {
            from: from.into(),
            to: to.into(),
            days: days.iter().map(|d| d.to_string()).collect(),
        }
    }

    const MON: u8 = 0;
    const FRI: u8 = 4;
    const SAT: u8 = 5;
    const SUN: u8 = 6;

    #[test]
    fn a_window_within_the_day() {
        let w = window("18:30", "23:00", &[]);
        assert!(!w.contains(LocalTime::new(MON, 18, 29)));
        assert!(w.contains(LocalTime::new(MON, 18, 30)), "from is included");
        assert!(w.contains(LocalTime::new(SUN, 22, 59)));
        assert!(!w.contains(LocalTime::new(MON, 23, 0)), "to is not");
    }

    #[test]
    fn a_window_over_midnight_belongs_to_the_day_it_starts() {
        let w = window("22:00", "07:00", &["fri", "Saturday"]);
        assert!(w.contains(LocalTime::new(FRI, 23, 0)));
        assert!(
            w.contains(LocalTime::new(SAT, 6, 59)),
            "Friday night's window"
        );
        assert!(!w.contains(LocalTime::new(SAT, 7, 0)));
        assert!(w.contains(LocalTime::new(SAT, 22, 0)));
        assert!(
            w.contains(LocalTime::new(SUN, 3, 0)),
            "Saturday night's window"
        );
        assert!(
            !w.contains(LocalTime::new(SUN, 22, 0)),
            "Sunday isn't listed"
        );
        assert!(
            !w.contains(LocalTime::new(FRI, 3, 0)),
            "Thursday night isn't either"
        );
        // Monday 00:30 belongs to Sunday's window.
        let sunday_nights = window("23:00", "01:00", &["sun"]);
        assert!(sunday_nights.contains(LocalTime::new(MON, 0, 30)));
        assert!(!sunday_nights.contains(LocalTime::new(SUN, 0, 30)));
    }

    #[test]
    fn equal_ends_mean_the_whole_day() {
        let weekends = window("00:00", "00:00", &["sat", "sun"]);
        assert!(weekends.contains(LocalTime::new(SAT, 0, 0)));
        assert!(weekends.contains(LocalTime::new(SUN, 23, 59)));
        assert!(!weekends.contains(LocalTime::new(MON, 12, 0)));
        assert!(window("06:00", "24:00", &[]).contains(LocalTime::new(MON, 23, 59)));
        // A whole day from 06:00 on Saturday lasts until Sunday 06:00.
        let from_six = window("06:00", "06:00", &["sat"]);
        assert!(from_six.contains(LocalTime::new(SUN, 5, 59)));
        assert!(!from_six.contains(LocalTime::new(SAT, 5, 59)));
    }

    #[test]
    fn mistakes_are_named_and_never_apply() {
        for (w, phrase) in [
            (window("6pm", "23:00", &[]), "time.from"),
            (window("18:00", "25:00", &[]), "time.to"),
            (window("18:00", "23:5", &[]), "time.to"),
            (
                window("18:00", "23:00", &["funday"]),
                "\"funday\" is not a day",
            ),
        ] {
            let e = w.check().unwrap_err();
            assert!(e.contains(phrase), "{e}");
            assert!(!w.contains(LocalTime::new(MON, 19, 0)));
        }
        assert!(window("7:05", "23:00", &["MON"]).check().is_ok());
    }

    #[test]
    fn windows_serialize_without_empty_days() {
        let w = window("18:00", "23:00", &[]);
        assert_eq!(
            serde_json::to_value(&w).unwrap(),
            serde_json::json!({ "from": "18:00", "to": "23:00" })
        );
        let back: TimeWindow =
            serde_json::from_value(serde_json::json!({ "from": "1:00", "to": "2:00" })).unwrap();
        assert!(back.days.is_empty());
    }
}
