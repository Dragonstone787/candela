//! The date and time on dashboards: `{time}` and `{date}` fields in text, clock
//! values for rings and bars (`time.second`), and the hands of an analog clock.
//! The local time comes with the values ([`super::Values::local_time`]), written
//! as the PC writes it: a 12- or 24-hour clock, the month or the day first.
//!
//! | Field | Shows |
//! |---|---|
//! | `{time}` | `14:05`, or `2:05` where the PC uses a 12-hour clock |
//! | `{time.ampm}` | `AM` or `PM` with a 12-hour clock, nothing with a 24-hour one |
//! | `{time.hour}` | `14`, or `2` with a 12-hour clock |
//! | `{time.minute}`, `{time.second}` | `05`, `09` |
//! | `{date}` | `Wed 16 Dec`, or `Wed, Dec 16` where the PC writes the month first |
//! | `{date.weekday}` | `Wednesday` (`{date.weekday:3}`: the first three letters, `Wed`) |
//! | `{date.day}` | `16` |
//! | `{date.month}` | `December` (`{date.month:3}`: `Dec`) |
//! | `{date.year}` | `2026` |
//!
//! `{time:24}` and `{time:12}` (also on `time.hour` and `time.ampm`) choose the
//! clock whatever the PC uses. Without a time every field shows `--` (`--:--` for
//! `{time}`) and `{time.ampm}` nothing. These names are not signals: a layout that
//! shows them doesn't list them as bindings.

/// The local date and time, with how this PC writes them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalTime {
    pub year: i32,
    /// 1 to 12.
    pub month: u8,
    /// 1 to 31.
    pub day: u8,
    /// 0 for Monday to 6 for Sunday.
    pub weekday: u8,
    /// 0 to 23.
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    /// The PC shows a 12-hour clock with AM and PM.
    pub twelve_hour: bool,
    /// The PC writes the month before the day (`12/16/2026`).
    pub month_first: bool,
}

impl LocalTime {
    /// The widest date and time, for measuring text: Wednesday 30 September,
    /// 23:58:58.
    pub const WIDEST: LocalTime = LocalTime {
        year: 2026,
        month: 9,
        day: 30,
        weekday: 2,
        hour: 23,
        minute: 58,
        second: 58,
        twelve_hour: false,
        month_first: false,
    };
}

const WEEKDAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// The field names that show the date or time (not signals).
const TEXT_FIELDS: [&str; 10] = [
    "time",
    "time.ampm",
    "time.hour",
    "time.minute",
    "time.second",
    "date",
    "date.weekday",
    "date.day",
    "date.month",
    "date.year",
];

/// Whether `name` is a date or time field rather than a signal.
pub fn is_time_name(name: &str) -> bool {
    TEXT_FIELDS.contains(&name)
}

/// The first `n` characters of `s`, or all of it when `n` is 0.
fn first(s: &str, n: usize) -> String {
    if n == 0 { s.to_string() } else { s.chars().take(n).collect() }
}

/// Whether to show a 12-hour clock: as the option says (`12` or `24`), else as the PC.
fn twelve(t: &LocalTime, option: &str) -> bool {
    match option.trim() {
        "12" => true,
        "24" => false,
        _ => t.twelve_hour,
    }
}

/// The hour as shown: `14` or `02` on a 24-hour clock, `2` on a 12-hour one.
fn hour_text(t: &LocalTime, option: &str) -> String {
    if twelve(t, option) {
        let h = t.hour % 12;
        (if h == 0 { 12 } else { h }).to_string()
    } else {
        format!("{:02}", t.hour)
    }
}

/// What field `name` shows (with its `option`, the part after `:`), or `None` when
/// `name` is not a date or time field.
pub fn field_text(name: &str, option: &str, t: Option<&LocalTime>) -> Option<String> {
    if !is_time_name(name) {
        return None;
    }
    let Some(t) = t else {
        return Some(
            match name {
                "time" => "--:--",
                "time.ampm" => "",
                _ => "--",
            }
            .to_string(),
        );
    };
    let letters = option.trim().parse::<usize>().unwrap_or(0);
    let weekday = WEEKDAYS[t.weekday.min(6) as usize];
    let month = MONTHS[(t.month.clamp(1, 12) - 1) as usize];
    Some(match name {
        "time" => format!("{}:{:02}", hour_text(t, option), t.minute),
        "time.ampm" if twelve(t, option) => (if t.hour < 12 { "AM" } else { "PM" }).to_string(),
        "time.ampm" => String::new(),
        "time.hour" => hour_text(t, option),
        "time.minute" => format!("{:02}", t.minute),
        "time.second" => format!("{:02}", t.second),
        "date" if t.month_first => format!("{}, {} {}", first(weekday, 3), first(month, 3), t.day),
        "date" => format!("{} {} {}", first(weekday, 3), t.day, first(month, 3)),
        "date.weekday" => first(weekday, letters),
        "date.day" => t.day.to_string(),
        "date.month" => first(month, letters),
        _ => t.year.to_string(),
    })
}

/// The number a ring, bar or value bound to `name` shows: `time.hour` (0 to 23),
/// `time.minute`, `time.second`, `date.day`, `date.month` (1 to 12) and
/// `date.year`. `None` when `name` is no such field; `Some(None)` without a time.
pub fn field_value(name: &str, t: Option<&LocalTime>) -> Option<Option<f64>> {
    let get: fn(&LocalTime) -> f64 = match name {
        "time.hour" => |t| f64::from(t.hour),
        "time.minute" => |t| f64::from(t.minute),
        "time.second" => |t| f64::from(t.second),
        "date.day" => |t| f64::from(t.day),
        "date.month" => |t| f64::from(t.month),
        "date.year" => |t| f64::from(t.year),
        _ => return None,
    };
    Some(t.map(get))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(hour: u8, minute: u8, twelve_hour: bool, month_first: bool) -> LocalTime {
        LocalTime {
            year: 2026,
            month: 12,
            day: 6,
            weekday: 6,
            hour,
            minute,
            second: 7,
            twelve_hour,
            month_first,
        }
    }

    fn show(name: &str, option: &str, t: &LocalTime) -> String {
        field_text(name, option, Some(t)).unwrap()
    }

    #[test]
    fn times_follow_the_pc_unless_the_field_chooses() {
        let day = at(9, 5, false, false);
        assert_eq!(show("time", "", &day), "09:05");
        assert_eq!(show("time.ampm", "", &day), "");
        assert_eq!(show("time", "12", &day), "9:05");
        assert_eq!(show("time.ampm", "12", &day), "AM");
        let us = at(21, 5, true, true);
        assert_eq!(show("time", "", &us), "9:05");
        assert_eq!(show("time.hour", "", &us), "9");
        assert_eq!(show("time.ampm", "", &us), "PM");
        assert_eq!(show("time", "24", &us), "21:05");
        assert_eq!(show("time.ampm", "24", &us), "");
        // Midnight and noon on a 12-hour clock.
        assert_eq!(show("time", "", &at(0, 30, true, true)), "12:30");
        assert_eq!(show("time.ampm", "", &at(0, 30, true, true)), "AM");
        assert_eq!(show("time", "", &at(12, 0, true, true)), "12:00");
        assert_eq!(show("time.ampm", "", &at(12, 0, true, true)), "PM");
        assert_eq!(show("time.minute", "", &us), "05");
        assert_eq!(show("time.second", "", &us), "07");
    }

    #[test]
    fn dates_in_the_pcs_order_with_names_cut_to_size() {
        let eu = at(9, 5, false, false);
        assert_eq!(show("date", "", &eu), "Sun 6 Dec");
        assert_eq!(show("date", "", &at(9, 5, true, true)), "Sun, Dec 6");
        assert_eq!(show("date.weekday", "", &eu), "Sunday");
        assert_eq!(show("date.weekday", "3", &eu), "Sun");
        assert_eq!(show("date.month", "", &eu), "December");
        assert_eq!(show("date.month", "3", &eu), "Dec");
        assert_eq!(show("date.month", "x", &eu), "December");
        assert_eq!(show("date.day", "", &eu), "6");
        assert_eq!(show("date.year", "", &eu), "2026");
    }

    #[test]
    fn without_a_time_fields_show_dashes_and_signals_are_left_alone() {
        assert_eq!(field_text("time", "", None).as_deref(), Some("--:--"));
        assert_eq!(field_text("date.month", "3", None).as_deref(), Some("--"));
        assert_eq!(field_text("time.ampm", "", None).as_deref(), Some(""));
        assert_eq!(field_text("cpu.temp", "", None), None);
        assert_eq!(field_text("time.minutes", "", Some(&LocalTime::WIDEST)), None, "not a field: a signal");
        assert!(is_time_name("date.weekday") && !is_time_name("time.from"));
        let t = at(21, 5, true, true);
        assert_eq!(field_value("time.hour", Some(&t)), Some(Some(21.0)));
        assert_eq!(field_value("time.second", Some(&t)), Some(Some(7.0)));
        assert_eq!(field_value("date.month", Some(&t)), Some(Some(12.0)));
        assert_eq!(field_value("time.second", None), Some(None));
        assert_eq!(field_value("time", Some(&t)), None, "text only");
        assert_eq!(field_value("gpu.load", Some(&t)), None);
    }
}
