//! Answering for a time range: the readings in steps (minimum, average and
//! maximum per step, or each second's value), and the events.
//!
//! The step is one of [`STEPS`]: the smallest that gives about the points asked
//! for, or the one asked for. Steps under a minute come from the seconds, longer
//! ones from the minutes' summaries, which add up exactly (steps are whole
//! minutes, aligned to them in UTC). A range that starts before the seconds
//! kept, where minutes are kept, comes in minutes. What waits in memory counts
//! too, so an answer reaches the last second logged.

use super::block::Info;
use super::events::{EventKind, HistoryEvent};
use super::format::{self, Summary, Tier};
use super::store::Part;
use super::{HistoryService, read};
use serde_json::{Value, json};

/// The steps an answer comes in, seconds.
pub const STEPS: [i64; 18] = [
    1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 900, 1800, 3600, 7200, 10800, 21600, 43200, 86400,
];

/// The smallest step that gives at most `points` whole steps over `span_s`
/// seconds (the answer has one more when the range doesn't start on a step).
pub fn step_for(span_s: i64, points: i64) -> i64 {
    let points = points.max(1);
    STEPS
        .into_iter()
        .find(|&s| span_s.max(1).div_euclid(s) <= points)
        .unwrap_or(STEPS[STEPS.len() - 1])
}

/// The steps an answer over `from_ms..=to_ms` has with `step_s`.
pub fn steps_in(from_ms: i64, to_ms: i64, step_s: i64) -> i64 {
    let step = step_s.max(1);
    to_ms.div_euclid(1000).div_euclid(step) - from_ms.div_euclid(1000).div_euclid(step) + 1
}

/// What is asked: readings by name, a range in ms since 1970, and the step (one
/// of [`STEPS`]; the minutes' when the range starts before the seconds kept,
/// unless `fixed`).
#[derive(Clone, Debug)]
pub struct Ask {
    pub names: Vec<String>,
    pub from_ms: i64,
    pub to_ms: i64,
    pub step_s: i64,
    pub fixed: bool,
}

/// The answer, before it becomes JSON or CSV.
#[derive(Clone, Debug)]
pub struct Answer {
    pub from_ms: i64,
    pub to_ms: i64,
    pub step_s: i64,
    /// `"seconds"` or `"minutes"`.
    pub source: &'static str,
    /// Each step's start, ms since 1970.
    pub times: Vec<i64>,
    pub readings: Vec<Series>,
    /// The last second logged, ms since 1970.
    pub latest_ms: Option<i64>,
}

/// One reading's steps.
#[derive(Clone, Debug)]
pub struct Series {
    pub name: String,
    pub label: String,
    pub unit: String,
    pub cells: Vec<Cell>,
}

/// One step of one reading.
#[derive(Clone, Copy, Debug, Default)]
pub struct Cell {
    /// Seconds with a value.
    pub n: f64,
    pub min: f64,
    pub max: f64,
    pub sum: f64,
    /// The value written last (a clock set back can log a second twice).
    pub last: f64,
}

impl Cell {
    pub(super) fn add(&mut self, v: f64) {
        if self.n == 0.0 {
            self.min = v;
            self.max = v;
        } else {
            self.min = self.min.min(v);
            self.max = self.max.max(v);
        }
        self.n += 1.0;
        self.sum += v;
        self.last = v;
    }

    fn add_summary(&mut self, s: &Summary) {
        let n = f64::from(s.n.max(1));
        if self.n == 0.0 {
            self.min = s.min;
            self.max = s.max;
        } else {
            self.min = self.min.min(s.min);
            self.max = self.max.max(s.max);
        }
        self.n += n;
        self.sum += s.avg * n;
        self.last = s.avg;
    }

    pub fn avg(&self) -> Option<f64> {
        (self.n > 0.0).then(|| self.sum / self.n)
    }
}

/// What a query reads, taken under the history's lock.
struct Snapshot {
    tier: Tier,
    step_s: i64,
    parts: Vec<Part>,
    /// Values not written yet: time (s), the reading's place in the ask, value.
    raw: Vec<(i64, usize, f64)>,
    minutes: Vec<(i64, usize, Summary)>,
    /// Names and units as the memory or the files know them.
    infos: Vec<Option<(String, String)>>,
    latest_ms: Option<i64>,
}

impl HistoryService {
    /// The readings asked for, in steps. Empty steps when the history isn't
    /// open. Reads files: call it off the async runtime.
    pub fn query(&self, ask: &Ask) -> Answer {
        let snap = self.snapshot(ask);
        let step = snap.step_s;
        let first_s = ask.from_ms.div_euclid(1000).div_euclid(step) * step;
        let last_s = ask.to_ms.div_euclid(1000).div_euclid(step) * step;
        let count = usize::try_from((last_s - first_s) / step + 1).unwrap_or(0);
        let mut cells = vec![vec![Cell::default(); count]; ask.names.len()];
        let at = |t: i64| -> Option<usize> {
            let i = (t - first_s).div_euclid(step);
            (t >= first_s && (i as usize) < count).then_some(i as usize)
        };
        let (from_s, to_s) = (first_s, last_s + step - 1);
        let mut infos = snap.infos.clone();
        let slot = |infos: &mut Vec<Option<(String, String)>>, c: &format::Column| {
            let i = ask.names.iter().position(|n| *n == c.name)?;
            infos[i] = Some((c.label.clone(), c.unit.clone()));
            Some(i)
        };
        match snap.tier {
            Tier::Seconds => {
                read::seconds(&snap.parts, from_s, to_s, |c| slot(&mut infos, c), |t, i, v| {
                    if let Some(k) = at(t) {
                        cells[i][k].add(v);
                    }
                });
                for &(t, i, v) in &snap.raw {
                    if let Some(k) = at(t) {
                        cells[i][k].add(v);
                    }
                }
            }
            _ => {
                read::minutes(&snap.parts, from_s, to_s, |c| slot(&mut infos, c), |t, i, s| {
                    if let Some(k) = at(t) {
                        cells[i][k].add_summary(&s);
                    }
                });
                for &(t, i, ref s) in &snap.minutes {
                    if let Some(k) = at(t) {
                        cells[i][k].add_summary(s);
                    }
                }
            }
        }
        // Memory knows the newest names; the files the older ones.
        for (i, info) in snap.infos.iter().enumerate() {
            if info.is_some() {
                infos[i].clone_from(info);
            }
        }
        let readings = ask
            .names
            .iter()
            .zip(cells)
            .zip(infos)
            .map(|((name, cells), info)| {
                let (label, unit) = info.unwrap_or_else(|| (name.clone(), String::new()));
                Series {
                    name: name.clone(),
                    label,
                    unit,
                    cells,
                }
            })
            .collect();
        Answer {
            from_ms: ask.from_ms,
            to_ms: ask.to_ms,
            step_s: step,
            source: if snap.tier == Tier::Seconds { "seconds" } else { "minutes" },
            times: (0..count).map(|k| (first_s + k as i64 * step) * 1000).collect(),
            readings,
            latest_ms: snap.latest_ms,
        }
    }

    /// The step `ask` is answered in.
    pub fn plan_step(&self, ask: &Ask) -> i64 {
        choose(crate::state::lock(&self.inner).as_ref(), ask).1
    }

    /// Takes what a query reads under the lock: which tier and step, the files'
    /// parts, and the asked readings' values waiting in memory.
    fn snapshot(&self, ask: &Ask) -> Snapshot {
        let guard = crate::state::lock(&self.inner);
        let (tier, step_s) = choose(guard.as_ref(), ask);
        let mut snap = Snapshot {
            tier,
            step_s,
            parts: Vec::new(),
            raw: Vec::new(),
            minutes: Vec::new(),
            infos: vec![None; ask.names.len()],
            latest_ms: None,
        };
        let Some(inner) = guard.as_ref() else { return snap };
        snap.latest_ms = inner.last_t.map(|t| t * 1000);
        // Whole steps: the first and the last reach outside the range.
        let first_ms = ask.from_ms.div_euclid(1000).div_euclid(step_s) * step_s * 1000;
        let end_ms = (ask.to_ms.div_euclid(1000).div_euclid(step_s) + 1) * step_s * 1000 - 1;
        snap.parts = inner.store.parts(snap.tier, first_ms, end_ms);
        let index = |name: &str| ask.names.iter().position(|n| n == name);
        let (from_s, to_s) = (ask.from_ms.div_euclid(1000) - snap.step_s, ask.to_ms.div_euclid(1000) + snap.step_s);
        let within = |t: &i64| (from_s..=to_s).contains(t);
        let mut infos = vec![None; ask.names.len()];
        let mut note = |info: &Info, i: usize| infos[i] = Some((info.label.clone(), info.unit.clone()));
        if snap.tier == Tier::Seconds {
            for col in &inner.raw.cols {
                let Some(i) = index(&col.info.name) else { continue };
                note(&col.info, i);
                for (t, v) in inner.raw.times.iter().zip(&col.cells) {
                    if let Some(v) = v.filter(|_| within(t)) {
                        snap.raw.push((*t, i, f64::from(v)));
                    }
                }
            }
        } else {
            for col in &inner.minutes.cols {
                let Some(i) = index(&col.info.name) else { continue };
                note(&col.info, i);
                for (t, s) in inner.minutes.times.iter().zip(&col.cells) {
                    if let Some(s) = s.filter(|_| within(t)) {
                        snap.minutes.push((*t, i, s));
                    }
                }
            }
            if let Some(m) = inner.minute.as_ref().filter(|m| within(&m.t)) {
                for (info, acc) in &m.cols {
                    if let Some(i) = index(&info.name) {
                        note(info, i);
                        snap.minutes.push((m.t, i, acc.summary()));
                    }
                }
            }
        }
        snap.infos = infos;
        snap
    }

    /// The events from `from_ms` to `to_ms` of `kinds` (all when `None`), oldest
    /// first: the newest `limit` of them, and whether older ones were left out.
    /// Reads files: call it off the async runtime.
    pub fn events_between(
        &self,
        from_ms: i64,
        to_ms: i64,
        kinds: Option<&[EventKind]>,
        limit: usize,
    ) -> (Vec<HistoryEvent>, bool) {
        let (parts, mut out) = {
            let guard = crate::state::lock(&self.inner);
            let (parts, mut waiting) = match guard.as_ref() {
                Some(inner) => (inner.store.parts(Tier::Events, from_ms, to_ms), inner.events.clone()),
                None => (Vec::new(), Vec::new()),
            };
            // Under the same lock: the history thread moves them from the queue to
            // `inner` and to the files under it.
            waiting.extend(crate::state::lock(&self.queue).events.iter().cloned());
            (parts, waiting)
        };
        out.retain(|e| (from_ms..=to_ms).contains(&e.t));
        read::events(&parts, from_ms, to_ms, |_, json| {
            if let Ok(e) = serde_json::from_str::<HistoryEvent>(json) {
                out.push(e);
            }
        });
        if let Some(kinds) = kinds {
            out.retain(|e| kinds.contains(&e.kind));
        }
        out.sort_by_key(|e| e.t);
        out.dedup();
        let more = out.len() > limit;
        if more {
            out.drain(..out.len() - limit);
        }
        (out, more)
    }
}

/// The tier and step an ask is answered in: steps of a minute or more from the
/// minutes, in whole minutes; shorter ones from the seconds, unless the range
/// starts before the seconds kept and the minutes go back further.
fn choose(inner: Option<&super::Inner>, ask: &Ask) -> (Tier, i64) {
    let wanted = ask.step_s.max(1);
    if wanted >= 60 {
        return (Tier::Minutes, (wanted + 59) / 60 * 60);
    }
    let Some(inner) = inner.filter(|_| !ask.fixed) else {
        return (Tier::Seconds, wanted);
    };
    let seconds_from = [inner.store.tier(Tier::Seconds).first_ms(), inner.raw.times.first().map(|t| t * 1000)]
        .into_iter()
        .flatten()
        .min();
    let minutes_from = inner.store.tier(Tier::Minutes).first_ms();
    let older_minutes = match (seconds_from, minutes_from) {
        (Some(s), Some(m)) => m < s && ask.from_ms < s,
        (None, Some(_)) => true,
        _ => false,
    };
    if older_minutes { (Tier::Minutes, 60) } else { (Tier::Seconds, wanted) }
}

/// A value rounded to the places its unit is kept at.
pub(super) fn rounded(v: f64, unit: &str) -> f64 {
    let p = 10f64.powi(i32::from(format::scale_for(unit)));
    (v * p).round() / p
}

impl Answer {
    /// As `GET /api/history` gives it.
    pub fn to_json(&self) -> Value {
        let seconds = self.step_s == 1 && self.source == "seconds";
        let readings: Vec<Value> = self
            .readings
            .iter()
            .map(|r| {
                let unit = r.unit.as_str();
                let pick = |f: &dyn Fn(&Cell) -> f64| -> Vec<Value> {
                    r.cells
                        .iter()
                        .map(|c| if c.n > 0.0 { json!(rounded(f(c), unit)) } else { Value::Null })
                        .collect()
                };
                let mut v = json!({ "name": r.name, "label": r.label, "unit": r.unit });
                if seconds {
                    v["v"] = json!(pick(&|c| c.last));
                } else {
                    v["min"] = json!(pick(&|c| c.min));
                    v["avg"] = json!(pick(&|c| c.avg().unwrap_or_default()));
                    v["max"] = json!(pick(&|c| c.max));
                }
                v
            })
            .collect();
        json!({
            "from": self.from_ms,
            "to": self.to_ms,
            "step_s": self.step_s,
            "source": self.source,
            "t": self.times,
            "readings": readings,
            "latest_ms": self.latest_ms,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_step_gives_about_the_points_asked() {
        assert_eq!(step_for(3600, 3600), 1);
        assert_eq!(step_for(3600, 600), 10);
        assert_eq!(step_for(86_400, 720), 120);
        assert_eq!(step_for(86_400, 4000), 30);
        assert_eq!(step_for(30 * 86_400, 720), 3600);
        assert_eq!(step_for(400 * 86_400, 10), 86_400);
        for (span, points) in [(1, 1), (59, 2), (7 * 86_400, 1000), (86_400, 86_400)] {
            let s = step_for(span, points);
            assert!(span / s <= points || s == 86_400, "{span} {points} {s}");
        }
        // An hour from a whole second to a whole second: 3601 seconds, both ends in.
        assert_eq!(steps_in(0, 3_600_000, 1), 3601);
        assert_eq!(steps_in(500, 3_599_999, 60), 60);
        assert_eq!(steps_in(-1, 0, 1), 2);
    }

    #[test]
    fn cells_add_seconds_and_summaries() {
        let mut c = Cell::default();
        c.add(3.0);
        c.add(1.0);
        assert_eq!((c.n, c.min, c.max, c.avg()), (2.0, 1.0, 3.0, Some(2.0)));
        let mut m = Cell::default();
        m.add_summary(&Summary { n: 60, min: 1.0, avg: 2.0, max: 3.0 });
        m.add_summary(&Summary { n: 20, min: 0.0, avg: 6.0, max: 9.0 });
        assert_eq!((m.n, m.min, m.max, m.avg()), (80.0, 0.0, 9.0, Some(3.0)));
    }
}
