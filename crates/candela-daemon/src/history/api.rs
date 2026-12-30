//! The history's API: `GET /api/history` (the readings in steps),
//! `GET /api/history/readings` (what is and can be logged),
//! `GET|PUT /api/history/settings`, `GET /api/history/events` and the CSV file
//! (`GET /api/history/export`, csv.rs). Readings and events
//! can be read wherever the sensors can (paired computers too); the settings are
//! changed from this PC only. Every parameter is checked and every answer has a
//! limit.

use super::format::Tier;
use super::query::{Ask, STEPS, step_for, steps_in};
use super::{DEFAULTS, EventKind, FAN, FRESH, HistorySettings, MAX_READINGS, now_ms, valid_name};
use crate::state::{AppState, lock};
use crate::web::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc, parse_checked};
use axum::extract::{Query, State};
use axum::routing::get;
use axum::{Json, Router};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

/// Most readings one request asks for.
pub const MAX_ASKED: usize = 32;
/// Points an answer has by default, and at most.
pub const DEFAULT_POINTS: i64 = 600;
pub const MAX_POINTS: i64 = 4000;
/// The longest range one request covers.
pub const MAX_SPAN_MS: i64 = 400 * DAY_MS;
/// Events one answer has by default, and at most.
pub const DEFAULT_EVENTS: usize = 1000;
pub const MAX_EVENTS: usize = 5000;
/// The latest time a request may name: 2100-01-01.
const MAX_MS: i64 = 4_102_444_800_000;
const HOUR_MS: i64 = 3_600_000;
const DAY_MS: i64 = 86_400_000;

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/history", get(history))
        .route("/api/history/readings", get(readings))
        .route("/api/history/settings", get(get_settings).put(put_settings))
        .route("/api/history/export", get(super::csv::export))
}

/// Refuses parameters other than `known`.
pub(crate) fn only(q: &HashMap<String, String>, known: &[&str]) -> Result<(), ApiError> {
    match q.keys().find(|k| !known.contains(&k.as_str())) {
        Some(k) => Err(ApiError::bad(format!(
            "unknown parameter {:?} (expected {})",
            short(k),
            known.join(", ")
        ))),
        None => Ok(()),
    }
}

/// The start of what someone sent, for an error message.
fn short(s: &str) -> String {
    s.chars().take(40).collect()
}

/// A time: milliseconds since 1970, `now`, back from now (`-30s`, `-90m`,
/// `-24h`, `-7d`), or an ISO 8601 time with its offset
/// (`2026-12-12T08:00:00Z`).
pub(super) fn parse_time(what: &str, s: &str, now: i64) -> Result<i64, ApiError> {
    let bad = || {
        ApiError::bad(format!(
            "{what} must be milliseconds since 1970, \"now\", a time back from now such as \"-24h\" \
             (s, m, h or d), or an ISO 8601 time such as \"2026-12-12T08:00:00Z\""
        ))
    };
    let t = if s == "now" {
        now
    } else if let Some(back) = s.strip_prefix('-') {
        let unit = back.chars().last().ok_or_else(bad)?;
        let digits = &back[..back.len() - unit.len_utf8()];
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return Err(bad());
        }
        let n: i64 = digits.parse().map_err(|_| bad())?;
        let ms = match unit {
            's' => 1000,
            'm' => 60_000,
            'h' => HOUR_MS,
            'd' => DAY_MS,
            _ => return Err(bad()),
        };
        if n > MAX_SPAN_MS / ms {
            return Err(ApiError::bad(format!("{what} is more than 400 days back")));
        }
        now - n * ms
    } else if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) {
        s.parse::<i64>().map_err(|_| bad())?
    } else {
        parse_iso(s).ok_or_else(bad)?
    };
    if !(0..=MAX_MS).contains(&t) {
        return Err(ApiError::bad(format!("{what} must be from 1970 to 2100")));
    }
    Ok(t)
}

/// `YYYY-MM-DDTHH:MM[:SS[.fff]]` and `Z` or `±HH:MM`, in ms since 1970. A space
/// may stand for the `T`, and for the `+` (a URL's `+` arrives as one).
fn parse_iso(s: &str) -> Option<i64> {
    let num = |part: &str| -> Option<i64> {
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        part.parse().ok()
    };
    let (date, rest) = (s.get(..10)?, s.get(10..)?);
    let mut d = date.split('-');
    let (y, mo, day) = (num(d.next()?)?, num(d.next()?)?, num(d.next()?)?);
    if d.next().is_some() || !rest.starts_with(['T', 't', ' ']) {
        return None;
    }
    let rest = &rest[1..];
    // The offset starts at the last `Z`, `+`, `-` or space.
    let zone_at = rest.rfind(['Z', 'z', '+', '-', ' '])?;
    let (clock, zone) = rest.split_at(zone_at);
    let offset_s = match zone {
        "Z" | "z" => 0,
        _ => {
            let sign = if zone.starts_with('-') { -1 } else { 1 };
            let hm = &zone[1..];
            let (h, m) = hm.split_once(':')?;
            let (h, m) = (num(h)?, num(m)?);
            if hm.len() != 5 || h > 23 || m > 59 {
                return None;
            }
            sign * (h * 3600 + m * 60)
        }
    };
    let (hms, frac) = clock.split_once('.').map_or((clock, None), |(a, b)| (a, Some(b)));
    let mut t = hms.split(':');
    let (h, mi) = (num(t.next()?)?, num(t.next()?)?);
    let sec = match t.next() {
        Some(s) => num(s)?,
        None => 0,
    };
    if t.next().is_some() {
        return None;
    }
    let ms = match frac {
        None => 0,
        Some(f) => {
            num(f)?;
            // Digits only, so cutting at a byte is cutting at a character.
            let f = &f[..f.len().min(3)];
            num(f)? * 10_i64.pow(3 - f.len() as u32)
        }
    };
    let month = time::Month::try_from(u8::try_from(mo).ok()?).ok()?;
    let date = time::Date::from_calendar_date(i32::try_from(y).ok()?, month, u8::try_from(day).ok()?).ok()?;
    let clock = time::Time::from_hms(u8::try_from(h).ok()?, u8::try_from(mi).ok()?, u8::try_from(sec).ok()?).ok()?;
    let at = time::PrimitiveDateTime::new(date, clock).assume_utc().unix_timestamp();
    Some((at - offset_s) * 1000 + ms)
}

/// `from` and `to`, checked: `to` is now and `from` `default_back_ms` before it
/// when left out.
pub(super) fn range(q: &HashMap<String, String>, default_back_ms: i64) -> Result<(i64, i64), ApiError> {
    let now = now_ms();
    let to = q.get("to").map_or(Ok(now), |s| parse_time("to", s, now))?;
    let from = q
        .get("from")
        .map_or(Ok((to - default_back_ms).max(0)), |s| parse_time("from", s, now))?;
    if from >= to {
        return Err(ApiError::bad("from must be before to"));
    }
    if to - from > MAX_SPAN_MS {
        return Err(ApiError::bad("from to to is at most 400 days"));
    }
    Ok((from, to))
}

/// `readings`: names, comma-separated, 1 to [`MAX_ASKED`] of them.
pub(super) fn reading_names(q: &HashMap<String, String>) -> Result<Vec<String>, ApiError> {
    let raw = q
        .get("readings")
        .ok_or_else(|| ApiError::bad("readings is missing: the readings' names, comma-separated"))?;
    let mut names: Vec<String> = Vec::new();
    for n in raw.split(',').map(str::trim).filter(|n| !n.is_empty()) {
        if !valid_name(n) {
            return Err(ApiError::bad(format!("{:?} is not a reading's name", short(n))));
        }
        if !names.iter().any(|m| m == n) {
            names.push(n.to_string());
        }
        if names.len() > MAX_ASKED {
            return Err(ApiError::bad(format!("at most {MAX_ASKED} readings at a time")));
        }
    }
    if names.is_empty() {
        return Err(ApiError::bad("readings is empty"));
    }
    Ok(names)
}

/// What `readings`, `from`, `to` and `points` or `step` ask for, with at most
/// about `max_points` steps (`default_points` when neither is given).
pub(super) fn ask(q: &HashMap<String, String>, default_points: i64, max_points: i64) -> Result<Ask, ApiError> {
    let names = reading_names(q)?;
    let (from_ms, to_ms) = range(q, HOUR_MS)?;
    let step_s = match (q.get("points"), q.get("step")) {
        (Some(_), Some(_)) => return Err(ApiError::bad("give points or step, not both")),
        (None, Some(step)) => {
            let step = step.parse::<i64>().ok().filter(|s| STEPS.contains(s)).ok_or_else(|| {
                let steps: Vec<String> = STEPS.iter().map(ToString::to_string).collect();
                ApiError::bad(format!("step must be one of {} (seconds)", steps.join(", ")))
            })?;
            let n = steps_in(from_ms, to_ms, step);
            if n > max_points + 1 {
                return Err(ApiError::bad(format!(
                    "that is {n} steps of {step} s, at most {max_points}: ask for a longer step or a shorter range"
                )));
            }
            step
        }
        (points, None) => {
            let points = match points {
                None => default_points,
                Some(p) => p
                    .parse::<i64>()
                    .ok()
                    .filter(|p| (1..=max_points).contains(p))
                    .ok_or_else(|| ApiError::bad(format!("points must be from 1 to {max_points}")))?,
            };
            step_for((to_ms - from_ms + 999) / 1000, points)
        }
    };
    Ok(Ask {
        names,
        from_ms,
        to_ms,
        step_s,
        fixed: false,
    })
}

/// `GET /api/history?readings=cpu.temp,coolant&from=-24h&to=now&points=600`.
async fn history(State(s): St, Query(q): Query<HashMap<String, String>>) -> ApiResult {
    only(&q, &["readings", "from", "to", "points", "step"])?;
    let ask = ask(&q, DEFAULT_POINTS, MAX_POINTS)?;
    let answer = blocking(move || s.history.query(&ask)).await?;
    Ok(Json(answer.to_json()))
}

/// `GET /api/history/events?from=-24h&to=now&kinds=game,alert&limit=1000`: what
/// happened in the range, oldest first. The newest `limit` of them; `more` says
/// older ones were left out. Another computer gets each as [`HistoryEvent::shown`] has it.
pub async fn get_events(State(s): St, peer: Option<Peer>, Query(q): Query<HashMap<String, String>>) -> ApiResult {
    only(&q, &["from", "to", "kinds", "limit"])?;
    let (from, to) = range(&q, DAY_MS)?;
    let kinds = match q.get("kinds") {
        None => None,
        Some(list) => {
            let mut kinds = Vec::new();
            for k in list.split(',').map(str::trim).filter(|k| !k.is_empty()) {
                let kind = EventKind::parse(k).ok_or_else(|| {
                    let all: Vec<&str> = EventKind::ALL.iter().map(|k| k.name()).collect();
                    ApiError::bad(format!("unknown kind {:?} (expected {})", short(k), all.join(", ")))
                })?;
                if !kinds.contains(&kind) {
                    kinds.push(kind);
                }
            }
            Some(kinds)
        }
    };
    let limit = match q.get("limit") {
        None => DEFAULT_EVENTS,
        Some(l) => l
            .parse::<usize>()
            .ok()
            .filter(|l| (1..=MAX_EVENTS).contains(l))
            .ok_or_else(|| ApiError::bad(format!("limit must be from 1 to {MAX_EVENTS}")))?,
    };
    let here = from_this_pc(peer).is_ok();
    let (events, more) = blocking(move || s.history.events_between(from, to, kinds.as_deref(), limit)).await?;
    let events: Vec<_> = events.into_iter().filter_map(|e| e.shown(here)).collect();
    Ok(Json(json!({ "from": from, "to": to, "events": events, "more": more })))
}

/// One reading of `GET /api/history/readings`.
#[derive(Debug, Serialize)]
struct Entry {
    name: String,
    label: String,
    unit: String,
    /// `Common`, `Fans and pumps`, a sensor's hardware, `Other` (a script's or
    /// a game's), `Not available now` or `Kept from before`.
    group: String,
    /// Logged unless excluded: a default reading, a fan's or pump's speed.
    default: bool,
    /// Logged with the settings now.
    logged: bool,
    /// Has a value now.
    available: bool,
    /// Kept in the files (or waiting to be written).
    stored: bool,
    /// The key of the part of the PC its values belong to (`cpu`,
    /// `gpu:pci-1-0-0`, `dev:<device>`), where known.
    #[serde(skip_serializing_if = "Option::is_none")]
    part: Option<String>,
    /// The sensor readings it comes from now, by id: its own, or a friendly
    /// signal's (`gpu.temp` ← `nvml/pci-1-0-0/temp`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    from: Vec<String>,
}

/// `GET /api/history/readings`: every reading that is logged, could be, or is in
/// the files.
async fn readings(State(s): St) -> ApiResult {
    let readings = blocking(move || catalogue(&s)).await?;
    Ok(Json(json!({ "readings": readings, "max_logged": MAX_READINGS, "max_asked": MAX_ASKED })))
}

fn catalogue(state: &AppState) -> Vec<Entry> {
    let settings = lock(&state.config).history.clone();
    let snaps = state.devices.snapshot();
    let logged = super::logged(&settings, &snaps);
    let stored = state.history.stored();
    // Name, label, unit, group, and whether it has a value (`None`: ask the bus).
    let mut found: Vec<(String, String, String, String, Option<bool>)> = Vec::new();
    let text = |c: &Value, k: &str| c[k].as_str().unwrap_or_default().to_string();
    let choices = crate::quick::choices(state);
    let (common, sensors): (Vec<&Value>, Vec<&Value>) = choices.iter().partition(|c| c["group"] == "Common");
    for c in common {
        // The common readings are offered only while they have a value.
        found.push((text(c, "name"), text(c, "label"), text(c, "unit"), "Common".into(), Some(true)));
    }
    let fans = super::fan_names(&snaps);
    let channels: Vec<(&str, &str)> = fans
        .iter()
        .filter_map(|n| n.strip_prefix(FAN)?.rsplit_once('/'))
        .collect();
    let rpms = state.fans.rpms(channels.iter().copied());
    {
        let cfg = lock(&state.config);
        for ((name, &(d, c)), rpm) in fans.iter().zip(&channels).zip(rpms) {
            let label = crate::fans::channel_title(&cfg, &snaps, d, c);
            found.push((name.clone(), label, "RPM".into(), "Fans and pumps".into(), Some(rpm.is_some())));
        }
    }
    for c in sensors {
        found.push((text(c, "name"), text(c, "label"), text(c, "unit"), text(c, "group"), None));
    }
    // Logged without being offered above: a default this PC lacks, a sensor
    // gone, a script's or a game's signal.
    let offered: HashSet<&str> = found.iter().map(|f| f.0.as_str()).collect();
    let rest: Vec<String> = logged.iter().filter(|n| !offered.contains(n.as_str())).cloned().collect();
    for info in super::describe(state, &rest, &snaps) {
        let (label, unit) = stored.get(&info.name).cloned().unwrap_or((info.label, info.unit));
        found.push((info.name, label, unit, String::new(), None));
    }
    for (name, (label, unit)) in &stored {
        found.push((name.clone(), label.clone(), unit.clone(), "Kept from before".into(), None));
    }
    let view = crate::sensor_parts::View::with(state, true);
    let coolant = crate::quick::coolant_signal(state);
    let bus = lock(&state.signals);
    let mut seen = HashSet::new();
    found
        .into_iter()
        .filter(|f| seen.insert(f.0.clone()))
        .map(|(name, label, unit, group, available)| {
            let available = available.unwrap_or_else(|| {
                !name.starts_with(FAN) && bus.get_fresh(&name, FRESH).is_some_and(f32::is_finite)
            });
            let group = match group.as_str() {
                "" if available => "Other".to_string(),
                "" => "Not available now".to_string(),
                _ => group,
            };
            // The coolant is read from whichever signal has it now.
            let source = if name == crate::quick::COOLANT { coolant.as_deref().unwrap_or(&name) } else { name.as_str() };
            let (part, from) = crate::sensor_parts::of_history_name(&view, source);
            Entry {
                part: part.map(|p| p.key.clone()),
                from,
                default: DEFAULTS.contains(&name.as_str()) || name.starts_with(FAN),
                logged: logged.contains(&name),
                stored: stored.contains_key(&name),
                name,
                label,
                unit,
                group,
                available,
            }
        })
        .collect()
}

fn settings_view(s: &AppState) -> Value {
    let range = |r: std::ops::RangeInclusive<u32>| json!([r.start(), r.end()]);
    let settings = lock(&s.config).history.clone();
    json!({
        "settings": settings,
        "status": s.history.status(),
        "defaults": DEFAULTS,
        "limits": {
            "raw_hours": range(HistorySettings::RAW_HOURS),
            "days": range(HistorySettings::DAYS),
            "max_mb": range(HistorySettings::MAX_MB),
            "readings": MAX_READINGS,
        },
    })
}

/// `GET /api/history/settings`.
async fn get_settings(State(s): St) -> ApiResult {
    Ok(Json(settings_view(&s)))
}

/// `PUT /api/history/settings` with any of the settings' fields (the others stay
/// as they are). From this PC only. What the new settings no longer keep is
/// removed at once.
async fn put_settings(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<Map<String, Value>>) -> ApiResult {
    from_this_pc(peer)?;
    let current = lock(&s.config).history.clone();
    let mut merged = serde_json::to_value(&current).map_err(ApiError::internal)?;
    for (key, value) in body {
        match merged.get_mut(&key) {
            Some(slot) => *slot = value,
            None => return Err(ApiError::bad(format!("unknown setting {:?}", short(&key)))),
        }
    }
    let next: HistorySettings = parse_checked(merged)?;
    let next = next.checked().map_err(ApiError::bad)?;
    if next != current {
        lock(&s.config).history = next.clone();
        s.save_config();
        crate::osd::count_frames_if_wanted(&s);
        let st = Arc::clone(&s);
        blocking(move || st.history.trim_now(&next)).await?;
    }
    Ok(Json(settings_view(&s)))
}

impl super::HistoryService {
    /// Every reading the files or the memory hold, with its name and unit (the
    /// newest known).
    pub(super) fn stored(&self) -> BTreeMap<String, (String, String)> {
        let guard = lock(&self.inner);
        let mut out = BTreeMap::new();
        let Some(inner) = guard.as_ref() else { return out };
        for tier in [Tier::Seconds, Tier::Minutes] {
            for seg in &inner.store.tier(tier).segments {
                for c in seg.columns.iter().flatten() {
                    out.insert(c.name.clone(), (c.label.clone(), c.unit.clone()));
                }
            }
        }
        for col in &inner.raw.cols {
            out.insert(col.info.name.clone(), (col.info.label.clone(), col.info.unit.clone()));
        }
        out
    }

    /// Removes what `settings` no longer keep, now.
    fn trim_now(&self, settings: &HistorySettings) {
        let readings = lock(&self.status).readings;
        let status = self.with(|inner| {
            inner.store.trim(now_ms(), settings.keep());
            inner.status(settings.enabled, readings)
        });
        if let Some(s) = status {
            *lock(&self.status) = s;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_read_in_every_form() {
        let now = 1_765_526_400_000; // 2025-12-12T08:00:00Z
        let t = |s: &str| parse_time("from", s, now).ok();
        assert_eq!(t("now"), Some(now));
        assert_eq!(t("-30s"), Some(now - 30_000));
        assert_eq!(t("-90m"), Some(now - 90 * 60_000));
        assert_eq!(t("-24h"), Some(now - DAY_MS));
        assert_eq!(t("-7d"), Some(now - 7 * DAY_MS));
        assert_eq!(t("1765526400000"), Some(now));
        assert_eq!(t("2025-12-12T08:00:00Z"), Some(now));
        assert_eq!(t("2025-12-12T08:00Z"), Some(now));
        assert_eq!(t("2025-12-12 08:00:00.250Z"), Some(now + 250));
        assert_eq!(t("2025-12-12T09:00:00+01:00"), Some(now));
        assert_eq!(t("2025-12-12T09:00:00 01:00"), Some(now));
        assert_eq!(t("2025-12-12T03:30:00-04:30"), Some(now));
        for bad in [
            "", "-", "-5", "-5y", "-1x", "--5h", "-+5h", "-401d", "yesterday", "2025-12-12", "2025-12-12T08:00:00",
            "2025-13-12T08:00:00Z", "2025-02-30T08:00:00Z", "2025-12-12T24:00:00Z", "2025-12-12T08:00:00+1:00",
            "4102444800001", "99999999999999999999", "1e12", "-1.5h", "2025-12-12T08:00:00.Z", "2025-12-12T08Z",
            "2025-12-12T08:00:00.1\u{20ac}Z", "2025-12-12\u{e9}08:00:00Z",
        ] {
            assert_eq!(t(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn asks_are_checked() {
        let q = |pairs: &[(&str, &str)]| -> HashMap<String, String> {
            pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
        };
        let a = ask(&q(&[("readings", "cpu.temp, gpu.temp,cpu.temp"), ("from", "0"), ("to", "3600000")]), 600, 4000).unwrap();
        assert_eq!(a.names, ["cpu.temp", "gpu.temp"]);
        assert_eq!(a.step_s, 10);
        let a = ask(&q(&[("readings", "a"), ("from", "0"), ("to", "86400000"), ("step", "60")]), 600, 4000).unwrap();
        assert_eq!(a.step_s, 60);
        let a = ask(&q(&[("readings", "a"), ("from", "0"), ("to", "3600000"), ("points", "4000")]), 600, 4000).unwrap();
        assert_eq!(a.step_s, 1);
        let many = (0..33).map(|i| format!("r{i}")).collect::<Vec<_>>().join(",");
        for bad in [
            q(&[]),
            q(&[("readings", " , ")]),
            q(&[("readings", many.as_str())]),
            q(&[("readings", "a\u{1}b")]),
            q(&[("readings", "a"), ("points", "0")]),
            q(&[("readings", "a"), ("points", "4001")]),
            q(&[("readings", "a"), ("step", "7")]),
            q(&[("readings", "a"), ("step", "1"), ("points", "10")]),
            q(&[("readings", "a"), ("from", "0"), ("to", "86400000"), ("step", "1")]),
            q(&[("readings", "a"), ("from", "10"), ("to", "10")]),
            q(&[("readings", "a"), ("from", "0"), ("to", "34560000001")]),
        ] {
            assert!(ask(&bad, 600, 4000).is_err(), "{bad:?}");
        }
    }
}
