//! Reading the history's files: the values in a stretch of segments, for the
//! queries and for making the minutes a crash left unwritten.

use super::format::{self, Column, MINUTES, ROWS, Summary};
use super::store::Part;

/// Calls `visit(t, slot, value)` for every per-second value from `from_s` to
/// `to_s` (seconds since 1970) of the columns `wanted` gives a slot, row by row
/// within each record. Records that don't check out and files that can't be read
/// (removed meanwhile) are skipped.
pub fn seconds(
    parts: &[Part],
    from_s: i64,
    to_s: i64,
    mut wanted: impl FnMut(&Column) -> Option<usize>,
    mut visit: impl FnMut(i64, usize, f64),
) {
    each_rows(parts, ROWS, &mut wanted, |times, cols| {
        let cells: Vec<(usize, u8, Vec<Option<i64>>)> = cols
            .iter()
            .filter_map(|&(slot, scale, data)| Some((slot, scale, format::raw_cells(data, times.len())?)))
            .collect();
        for (r, &t) in times.iter().enumerate() {
            if t < from_s || t > to_s {
                continue;
            }
            for (slot, scale, cells) in &cells {
                if let Some(q) = cells[r] {
                    visit(t, *slot, format::unquantize(q, *scale));
                }
            }
        }
    });
}

/// Like [`seconds`], for the per-minute summaries (`t` is the minute's start).
pub fn minutes(
    parts: &[Part],
    from_s: i64,
    to_s: i64,
    mut wanted: impl FnMut(&Column) -> Option<usize>,
    mut visit: impl FnMut(i64, usize, Summary),
) {
    each_rows(parts, MINUTES, &mut wanted, |times, cols| {
        let cells: Vec<(usize, u8, Vec<Option<format::QSummary>>)> = cols
            .iter()
            .filter_map(|&(slot, scale, data)| Some((slot, scale, format::minute_cells(data, times.len())?)))
            .collect();
        for (r, &t) in times.iter().enumerate() {
            if t < from_s || t > to_s {
                continue;
            }
            for (slot, scale, cells) in &cells {
                if let Some(q) = cells[r] {
                    visit(
                        t,
                        *slot,
                        Summary {
                            n: q.n,
                            min: format::unquantize(q.min, *scale),
                            avg: format::unquantize(q.avg, *scale),
                            max: format::unquantize(q.max, *scale),
                        },
                    );
                }
            }
        }
    });
}

/// Calls `visit(ms, json)` for every event from `from_ms` to `to_ms`.
pub fn events(parts: &[Part], from_ms: i64, to_ms: i64, mut visit: impl FnMut(i64, &str)) {
    for part in parts {
        let Ok(buf) = part.read() else { continue };
        for (_, h, payload) in format::records(&buf) {
            if h.kind != format::EVENTS || h.first_ms > to_ms || h.last_ms < from_ms || !h.checks(payload) {
                continue;
            }
            for (t, json) in format::parse_events(payload).unwrap_or_default() {
                if (from_ms..=to_ms).contains(&t) {
                    visit(t, json);
                }
            }
        }
    }
}

/// Calls `each(times, [(slot, scale, cells)])` for every rows record of `kind`
/// in `parts` that checks out, with the wanted columns' encoded cells.
fn each_rows(
    parts: &[Part],
    kind: u8,
    wanted: &mut dyn FnMut(&Column) -> Option<usize>,
    mut each: impl FnMut(&[i64], &[(usize, u8, &[u8])]),
) {
    for part in parts {
        let slots: Vec<Option<(usize, u8)>> = part
            .columns
            .iter()
            .map(|c| c.as_ref().and_then(|c| Some((wanted(c)?, c.scale))))
            .collect();
        if slots.iter().all(Option::is_none) {
            continue;
        }
        let Ok(buf) = part.read() else { continue };
        for (_, h, payload) in format::records(&buf) {
            if h.kind != kind || !h.checks(payload) {
                continue;
            }
            let Some(rows) = format::parse_rows(payload) else { continue };
            let cols: Vec<(usize, u8, &[u8])> = rows
                .columns
                .iter()
                .filter_map(|&(i, data)| {
                    let (slot, scale) = (*slots.get(i as usize)?)?;
                    Some((slot, scale, data))
                })
                .collect();
            if !cols.is_empty() {
                each(&rows.times, &cols);
            }
        }
    }
}
