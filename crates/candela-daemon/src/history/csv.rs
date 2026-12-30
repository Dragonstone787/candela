//! `GET /api/history/export`: the history as a CSV file for a spreadsheet. UTF-8
//! with a byte order mark (Excel reads the file as UTF-8 then, "°C" included),
//! a header row, a row per step with its time in ISO 8601 UTC, and a column per
//! reading: each second's value, or each step's average. A cell without a value
//! is empty. With a game session's id, what the graphics card ran with then is in
//! every row too, so that two sessions' files put together can still be told apart.

use super::HistoryService;
use super::api::{ask, only, reading_names};
use super::query::{Answer, Ask, Cell, rounded};
use crate::web::{ApiError, St, blocking};
use axum::extract::{Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

/// Most rows one file has.
pub const MAX_ROWS: i64 = 100_000;
/// Most values one file has: rows times readings.
pub const MAX_CELLS: i64 = 2_000_000;
/// Steps read at a time while the file is made, so a long file doesn't hold
/// every step's minimum, maximum and sum at once.
const CHUNK_STEPS: i64 = 4000;

/// `GET /api/history/export?readings=cpu.temp,coolant&from=-24h&to=now`: the
/// finest steps that fit [`MAX_ROWS`] and [`MAX_CELLS`], or the `step` or about
/// the `points` asked for. `&session=<id>` adds that session's driver and tuning.
pub async fn export(State(s): St, Query(q): Query<HashMap<String, String>>) -> Result<Response, ApiError> {
    only(&q, &["readings", "from", "to", "points", "step", "session"])?;
    let readings = i64::try_from(reading_names(&q)?.len()).unwrap_or(i64::MAX).max(1);
    let max_rows = MAX_ROWS.min(MAX_CELLS / readings);
    let ask = ask(&q, max_rows, max_rows)?;
    let name = format!("candela-history-{}.csv", &iso(ask.to_ms)[..10]);
    let session = q.get("session").cloned();
    let text = blocking(move || {
        let ran_on = match &session {
            Some(id) => s.sessions.ran_on(id).ok_or_else(|| ApiError::not_found("no such record"))?.columns(),
            None => Vec::new(),
        };
        Ok::<_, ApiError>(write(&s.history, &ask, &ran_on))
    })
    .await??;
    Ok((
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_string()),
            (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{name}\"")),
            (header::CACHE_CONTROL, "no-store".to_string()),
        ],
        text,
    )
        .into_response())
}

/// The file: the whole range in one step, read [`CHUNK_STEPS`] at a time. `same`:
/// columns with one value for every row, heading and value.
fn write(history: &HistoryService, ask: &Ask, same: &[(&str, String)]) -> String {
    let titles: Vec<String> = same.iter().map(|(title, _)| (*title).to_string()).collect();
    let values: Vec<String> = same.iter().map(|(_, value)| value.clone()).collect();
    let values = cells(&values);
    let step = history.plan_step(ask);
    // The newest names and units, also of readings the first steps lack.
    let known = history.stored();
    let first_s = ask.from_ms.div_euclid(1000).div_euclid(step) * step;
    let last_s = ask.to_ms.div_euclid(1000).div_euclid(step) * step;
    let mut out = String::from("\u{feff}");
    let mut t = first_s;
    while t <= last_s {
        let end_s = (t + (CHUNK_STEPS - 1) * step).min(last_s);
        let part = history.query(&Ask {
            names: ask.names.clone(),
            from_ms: t * 1000,
            to_ms: end_s * 1000,
            step_s: step,
            fixed: true,
        });
        if t == first_s {
            header(&mut out, &part, &known, &cells(&titles));
        }
        rows(&mut out, &part, &values);
        t = end_s + step;
    }
    out
}

/// `time,CPU (°C),Coolant (°C)`: each reading's label and unit (as `known`, else
/// as the answer has them), with its name when two would read the same; `end` after them.
fn header(out: &mut String, answer: &Answer, known: &BTreeMap<String, (String, String)>, end: &str) {
    let titles: Vec<String> = answer
        .readings
        .iter()
        .map(|r| {
            let (label, unit) = known.get(&r.name).map_or((&r.label, &r.unit), |(l, u)| (l, u));
            if unit.is_empty() { label.clone() } else { format!("{label} ({unit})") }
        })
        .collect();
    out.push_str("time");
    for (i, (title, r)) in titles.iter().zip(&answer.readings).enumerate() {
        let twice = titles.iter().enumerate().any(|(j, t)| j != i && t == title);
        let title = if twice { format!("{title} [{}]", r.name) } else { title.clone() };
        out.push(',');
        out.push_str(&field(&title));
    }
    out.push_str(end);
    out.push_str("\r\n");
}

/// Texts as further cells of a row: `,Quiet,-15`. A number is no formula, whatever its sign.
fn cells(texts: &[String]) -> String {
    texts.iter().map(|t| if t.parse::<f64>().is_ok() { format!(",{t}") } else { format!(",{}", field(t)) }).collect()
}

/// The answer's steps, a row each, `end` after its values.
fn rows(out: &mut String, answer: &Answer, end: &str) {
    let seconds = answer.step_s == 1 && answer.source == "seconds";
    for (k, &t) in answer.times.iter().enumerate() {
        out.push_str(&iso(t));
        for r in &answer.readings {
            out.push(',');
            let c: &Cell = &r.cells[k];
            let v = if seconds { (c.n > 0.0).then_some(c.last) } else { c.avg() };
            if let Some(v) = v {
                // `+ 0.0` turns a rounded -0 into 0.
                let _ = write!(out, "{}", rounded(v, &r.unit) + 0.0);
            }
        }
        out.push_str(end);
        out.push_str("\r\n");
    }
}

/// A text field as CSV wants it: quoted when it holds a comma, a quote or a line
/// break, and never read as a formula (a leading `=`, `+`, `-` or `@` gets a `'`).
fn field(s: &str) -> String {
    let s = if s.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{s}") } else { s.to_string() };
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s
    }
}

/// `2026-12-12T08:00:00Z`.
pub fn iso(ms: i64) -> String {
    let at = time::OffsetDateTime::from_unix_timestamp(ms.div_euclid(1000)).unwrap_or(time::OffsetDateTime::UNIX_EPOCH);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        at.year(),
        u8::from(at.month()),
        at.day(),
        at.hour(),
        at.minute(),
        at.second()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::query::Series;

    fn cell(v: f64) -> Cell {
        let mut c = Cell::default();
        c.add(v);
        c
    }

    #[test]
    fn times_are_iso_in_utc() {
        assert_eq!(iso(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso(1_765_526_400_999), "2025-12-12T08:00:00Z");
        assert_eq!(iso(4_102_444_799_000), "2099-12-31T23:59:59Z");
    }

    #[test]
    fn labels_are_quoted_kept_apart_and_never_formulas() {
        assert_eq!(field("CPU (°C)"), "CPU (°C)");
        assert_eq!(field("Fan 1, rear"), "\"Fan 1, rear\"");
        assert_eq!(field("12\" fan"), "\"12\"\" fan\"");
        assert_eq!(field("=HYPERLINK(\"x\")"), "\"'=HYPERLINK(\"\"x\"\")\"");
        assert_eq!(field("-5V rail"), "'-5V rail");
        let series = |name: &str, label: &str, unit: &str, cells: Vec<Cell>| Series {
            name: name.into(),
            label: label.into(),
            unit: unit.into(),
            cells,
        };
        let answer = Answer {
            from_ms: 0,
            to_ms: 20_000,
            step_s: 10,
            source: "seconds",
            times: vec![0, 10_000],
            readings: vec![
                series("sensor:a/temp1", "Temp", "°C", vec![cell(40.004), Cell::default()]),
                series("sensor:b/temp1", "Temp", "°C", vec![cell(-0.001), cell(41.5)]),
                series("script.value", "script.value", "", vec![cell(3.0), cell(1.0 / 3.0)]),
            ],
            latest_ms: None,
        };
        let mut out = String::new();
        assert_eq!(cells(&["581.15".into(), "Quiet".into(), "-15".into(), "-5V".into()]), ",581.15,Quiet,-15,'-5V");
        header(&mut out, &answer, &BTreeMap::new(), &cells(&["GPU tuning".into()]));
        rows(&mut out, &answer, &cells(&["=Quiet, \"2\"".into()]));
        assert_eq!(
            out,
            "time,Temp (°C) [sensor:a/temp1],Temp (°C) [sensor:b/temp1],script.value,GPU tuning\r\n\
             1970-01-01T00:00:00Z,40,0,3,\"'=Quiet, \"\"2\"\"\"\r\n\
             1970-01-01T00:00:10Z,,41.5,0.33,\"'=Quiet, \"\"2\"\"\"\r\n"
        );
    }
}
