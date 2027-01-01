//! Calculated sensors: sensors the user makes from others. The usual one is a water
//! loop's coolant minus the room temperature (delta-T): a fan curve that follows it
//! speeds the radiator fans up with the heat the loop carries, not with the
//! weather. Also a sensor plus an offset, a moving average over some seconds, and
//! the highest, lowest or average of several.
//!
//! They are computed on the sensor thread right after the hardware readings
//! (`monitor.rs`), once a second, and published like them: the signal
//! `sensor:calc/<id>` and a reading in the hardware monitor under "Calculated". So
//! fan curves, shared curves, bindings, the on-screen display and LCD dashboards
//! use them as they use any sensor.
//!
//! A result is never made up: while an input has no fresh value, the result has
//! none either (it goes stale like a sensor that is gone), so a fan curve that
//! follows it falls back as it does for a lost sensor. Temperature inputs pass the
//! fan curves' plausibility check first (`fans/input.rs`), so one bad sample
//! doesn't become a jump of the difference. The critical-temperature override
//! looks through calculated sensors at the real temperatures ([`expand`]).

use crate::state::{AppState, lock};
use crate::web::{ApiError, ApiJson, ApiResult, Peer, St, from_this_pc, parse_checked};
use axum::extract::{Path, State};
use axum::routing::{get, put};
use axum::{Json, Router};
use candela_core::{SensorKind, SensorReading};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Most calculated sensors.
pub const MAX_SENSORS: usize = 32;
/// Most inputs of one (the highest, lowest or average of several).
pub const MAX_INPUTS: usize = 8;
/// Longest name, in characters.
const MAX_NAME: usize = 64;
/// Longest input signal name, in characters (as for fan curves).
const MAX_SIGNAL: usize = 128;
/// Longest id, in characters.
const MAX_ID: usize = 40;
/// The moving average's window, seconds: from 2 seconds to 10 minutes.
pub const WINDOW_S: (f64, f64) = (2.0, 600.0);
/// The largest offset, either way.
const MAX_OFFSET: f64 = 1000.0;
/// An input counts while its value is at most this old (as a fan curve's input); a
/// value a script pushed, for its own `ttl`.
const MAX_AGE: Duration = Duration::from_secs(3);
/// Calculated sensors' signals start with this; their id follows.
pub const PREFIX: &str = "sensor:calc/";
/// The hardware they are listed under.
pub const HARDWARE: &str = "Calculated";

/// How a calculated sensor is made from its inputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CalcKind {
    /// The first input minus the second (coolant minus room: delta-T).
    Difference,
    /// The input plus `offset` (negative to take away).
    Offset,
    /// The input's average over the last `window_s` seconds.
    MovingAverage,
    /// The highest of the inputs.
    Max,
    /// The lowest of the inputs.
    Min,
    /// The inputs' average.
    Average,
}

impl CalcKind {
    /// How many inputs it takes.
    fn inputs(self) -> std::ops::RangeInclusive<usize> {
        match self {
            Self::Difference => 2..=2,
            Self::Offset | Self::MovingAverage => 1..=1,
            Self::Max | Self::Min | Self::Average => 2..=MAX_INPUTS,
        }
    }
}

fn d_window() -> f64 {
    30.0
}

/// One calculated sensor, as `config.json` keeps it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CalcSensor {
    /// Made from the name when the sensor is added, then kept: its signal is
    /// `sensor:calc/<id>`, so renaming it doesn't break what follows it.
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub kind: CalcKind,
    /// The signals it is made from, in order (`sensor:<id>`, `cpu.temp`, another
    /// calculated sensor's `sensor:calc/<id>`).
    pub inputs: Vec<String>,
    /// What `offset` adds to its input, in the input's unit.
    #[serde(default)]
    pub offset: f64,
    /// The moving average's window, seconds.
    #[serde(default = "d_window")]
    pub window_s: f64,
}

impl CalcSensor {
    /// The signal it is published as.
    pub fn signal(&self) -> String {
        format!("{PREFIX}{}", self.id)
    }

    /// What's wrong with its settings, for people.
    pub(crate) fn check(&self) -> Result<(), String> {
        let name = self.name.trim();
        if name.is_empty() || name.chars().count() > MAX_NAME {
            return Err(format!("the name must be 1 to {MAX_NAME} characters"));
        }
        if !self.kind.inputs().contains(&self.inputs.len()) {
            return Err(match self.kind {
                CalcKind::Difference => "a difference takes two sensors: the first minus the second".into(),
                CalcKind::Offset | CalcKind::MovingAverage => "it takes one sensor".into(),
                _ => format!("it takes 2 to {MAX_INPUTS} sensors"),
            });
        }
        if self
            .inputs
            .iter()
            .any(|s| s.trim().is_empty() || s.chars().count() > MAX_SIGNAL)
        {
            return Err(format!("sensor names must be 1 to {MAX_SIGNAL} characters"));
        }
        if !self.offset.is_finite() || self.offset.abs() > MAX_OFFSET {
            return Err(format!("the offset must be from -{MAX_OFFSET} to {MAX_OFFSET}"));
        }
        if !(WINDOW_S.0..=WINDOW_S.1).contains(&self.window_s) {
            return Err(format!(
                "the average's window must be {} to {} seconds",
                WINDOW_S.0, WINDOW_S.1
            ));
        }
        Ok(())
    }
}

/// The calculated sensor a signal names, if it names one.
pub fn calc_id(signal: &str) -> Option<&str> {
    signal.strip_prefix(PREFIX)
}

/// Whether a hardware-monitor id (`calc/<id>`) is a calculated sensor's.
pub fn is_calc_reading(id: &str) -> bool {
    id.starts_with("calc/")
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

/// An id for a new sensor called `name`: its letters and digits in lower case,
/// words joined by `_`, made unique among `taken`.
fn new_id(name: &str, taken: &[&str]) -> String {
    let mut base = String::new();
    for c in name.chars() {
        if base.len() >= 32 {
            break;
        }
        if c.is_ascii_alphanumeric() {
            base.push(c.to_ascii_lowercase());
        } else if !base.is_empty() && !base.ends_with('_') {
            base.push('_');
        }
    }
    let base = match base.trim_end_matches('_') {
        "" => "calc",
        b => b,
    };
    if !taken.contains(&base) {
        return base.to_string();
    }
    (2..)
        .map(|n| format!("{base}_{n}"))
        .find(|id| !taken.contains(&id.as_str()))
        .unwrap_or_default()
}

/// The sensors in an order where each comes after the calculated sensors it
/// follows, and those that can't be ordered: caught in a loop, or following one.
fn order(defs: &[CalcSensor]) -> (Vec<usize>, Vec<usize>) {
    let mut done: HashSet<&str> = HashSet::new();
    let mut order = Vec::with_capacity(defs.len());
    let mut left: Vec<usize> = (0..defs.len()).collect();
    loop {
        let before = left.len();
        left.retain(|&i| {
            let ready = defs[i].inputs.iter().all(|s| match calc_id(s) {
                // A calculated sensor that doesn't exist has no value; no need to wait.
                Some(id) => done.contains(id) || !defs.iter().any(|d| d.id == id),
                None => true,
            });
            if ready {
                order.push(i);
                done.insert(defs[i].id.as_str());
            }
            !ready
        });
        if left.len() == before {
            return (order, left);
        }
    }
}

/// Checks a whole list before it is saved: each sensor's settings, then what
/// [`check_list`] checks.
pub(crate) fn check_all(defs: &[CalcSensor]) -> Result<(), String> {
    for d in defs {
        d.check().map_err(|e| format!("{}: {e}", d.name.trim()))?;
    }
    check_list(defs)
}

/// What a list must be as a whole: at most [`MAX_SENSORS`], unique ids and names, and
/// no loops (a sensor that follows itself through others). One sensor whose own
/// settings no longer pass (an older one on a value it may not follow) doesn't stop
/// changes to the others: it shows what it needs.
pub(crate) fn check_list(defs: &[CalcSensor]) -> Result<(), String> {
    if defs.len() > MAX_SENSORS {
        return Err(format!("at most {MAX_SENSORS} calculated sensors"));
    }
    let mut ids = HashSet::new();
    let mut names = HashSet::new();
    for d in defs {
        if !valid_id(&d.id) || !ids.insert(d.id.as_str()) {
            return Err(format!("{}: its id {:?} isn't valid or is taken", d.name.trim(), d.id));
        }
        if !names.insert(d.name.trim().to_lowercase()) {
            return Err(format!("another calculated sensor is called {}", d.name.trim()));
        }
    }
    let (_, stuck) = order(defs);
    if let Some(&i) = stuck.first() {
        return Err(format!(
            "{} would follow itself through other calculated sensors",
            defs[i].name.trim()
        ));
    }
    Ok(())
}

/// The signals behind `names`: each calculated sensor replaced by its inputs, all
/// the way down, each signal once. Unknown calculated sensors and loops leave
/// nothing. The critical-temperature override judges these real temperatures, not
/// a difference or an average made from them.
pub fn expand(defs: &[CalcSensor], names: Vec<String>) -> Vec<String> {
    if !names.iter().any(|n| calc_id(n).is_some()) {
        return names;
    }
    let mut out: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut stack: Vec<String> = names.into_iter().rev().collect();
    while let Some(name) = stack.pop() {
        match calc_id(&name) {
            Some(id) => {
                if seen.insert(id.to_string())
                    && let Some(d) = defs.iter().find(|d| d.id == id)
                {
                    stack.extend(d.inputs.iter().rev().cloned());
                }
            }
            None => {
                if !out.contains(&name) {
                    out.push(name);
                }
            }
        }
    }
    out
}

/// What a signal measures, when known: its unit and kind.
pub type UnitOf<'a> = dyn Fn(&str) -> Option<(String, SensorKind)> + 'a;

/// One calculated sensor's latest result.
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub value: Option<f64>,
    /// Its first input's unit ("" when unknown).
    pub unit: String,
    pub kind: SensorKind,
    /// The input without a value now, so this has none either.
    pub missing: Option<String>,
    /// Why it can't be made at all (it follows itself, its settings are wrong).
    pub error: Option<String>,
}

impl Outcome {
    fn error(e: impl Into<String>) -> Self {
        Self {
            value: None,
            unit: String::new(),
            kind: SensorKind::Other,
            missing: None,
            error: Some(e.into()),
        }
    }
}

/// A moving average's samples, and what they were taken for.
#[derive(Debug)]
struct Window {
    signal: String,
    span: Duration,
    samples: VecDeque<(Instant, f64)>,
}

/// What the calculation keeps from one round to the next.
#[derive(Debug, Default)]
pub struct Engine {
    /// Temperature inputs, checked as the fan curves check theirs.
    inputs: crate::fans::Inputs,
    /// Each moving average's samples, by sensor id.
    windows: HashMap<String, Window>,
    /// Each sensor's latest result, by id.
    outcomes: BTreeMap<String, Outcome>,
}

/// The unit and kind of a calculated sensor: its input's, a temperature for °C.
fn kind_of(unit: Option<(String, SensorKind)>) -> (String, SensorKind) {
    match unit {
        Some((u, _)) if u == "°C" => (u, SensorKind::Temperature),
        Some((u, k)) => (u, k),
        None => (String::new(), SensorKind::Other),
    }
}

impl Engine {
    /// Every sensor's latest result, by id.
    pub fn outcomes(&self) -> &BTreeMap<String, Outcome> {
        &self.outcomes
    }

    /// Makes every sensor of `defs` from the inputs' fresh values (`value`) at
    /// `now`. Returns each sensor's result, in the order of `defs`.
    pub fn run(
        &mut self,
        defs: &[CalcSensor],
        value: &dyn Fn(&str) -> Option<f64>,
        unit_of: &UnitOf<'_>,
        now: Instant,
    ) -> Vec<Outcome> {
        let (ready, stuck) = order(defs);
        let mut results: HashMap<&str, Outcome> = HashMap::new();
        // Each input checked once per round, however many sensors use it.
        let mut checked: HashMap<String, Option<f64>> = HashMap::new();
        let mut taken: HashSet<&str> = HashSet::new();
        for i in ready {
            let d = &defs[i];
            if !valid_id(&d.id) || !taken.insert(d.id.as_str()) {
                continue;
            }
            let outcome = match d.check() {
                Err(e) => Outcome::error(e),
                Ok(()) => self.make(d, &results, &mut checked, value, unit_of, now),
            };
            results.insert(d.id.as_str(), outcome);
        }
        for i in stuck {
            results
                .entry(defs[i].id.as_str())
                .or_insert_with(|| Outcome::error("it follows itself through other calculated sensors"));
        }
        self.windows.retain(|id, _| {
            defs.iter()
                .any(|d| d.id == *id && d.kind == CalcKind::MovingAverage)
        });
        self.inputs.retain(&|name| checked.contains_key(name));
        let mut seen = HashSet::new();
        let out = defs
            .iter()
            .map(|d| {
                let first = seen.insert(d.id.as_str());
                match results.get(d.id.as_str()) {
                    Some(o) if first => o.clone(),
                    _ => Outcome::error("its id isn't valid or another calculated sensor has it"),
                }
            })
            .collect();
        self.outcomes = results
            .into_iter()
            .map(|(id, o)| (id.to_string(), o))
            .collect();
        out
    }

    /// One sensor's result from its inputs.
    fn make(
        &mut self,
        d: &CalcSensor,
        done: &HashMap<&str, Outcome>,
        checked: &mut HashMap<String, Option<f64>>,
        value: &dyn Fn(&str) -> Option<f64>,
        unit_of: &UnitOf<'_>,
        now: Instant,
    ) -> Outcome {
        let mut values = Vec::with_capacity(d.inputs.len());
        let mut missing = None;
        let mut unit = None;
        for s in &d.inputs {
            let (v, u) = match calc_id(s) {
                Some(id) => match done.get(id) {
                    Some(o) => (o.value, (!o.unit.is_empty()).then(|| (o.unit.clone(), o.kind))),
                    None => (None, None),
                },
                None => {
                    let u = unit_of(s);
                    let temperature = u.as_ref().is_some_and(|(unit, _)| unit == "°C");
                    let inputs = &mut self.inputs;
                    let v = *checked
                        .entry(s.clone())
                        .or_insert_with(|| inputs.take(s, value(s), temperature, now));
                    (v, u)
                }
            };
            if unit.is_none() {
                unit = u;
            }
            match v {
                Some(v) => values.push(v),
                None => {
                    missing.get_or_insert_with(|| s.clone());
                }
            }
        }
        let (unit, kind) = kind_of(unit);
        let value = match d.kind {
            CalcKind::MovingAverage => self.average(d, values.first().copied(), now),
            _ if missing.is_some() => None,
            CalcKind::Difference => Some(values[0] - values[1]),
            CalcKind::Offset => Some(values[0] + d.offset),
            CalcKind::Max => values.iter().copied().reduce(f64::max),
            CalcKind::Min => values.iter().copied().reduce(f64::min),
            CalcKind::Average => Some(values.iter().sum::<f64>() / values.len() as f64),
        };
        let value = value.filter(|v| v.is_finite());
        Outcome {
            value: if missing.is_some() { None } else { value },
            unit,
            kind,
            missing,
            error: None,
        }
    }

    /// A moving average: takes the input's value now (if it has one) and averages
    /// the samples of the last window. None while the input has no value.
    fn average(&mut self, d: &CalcSensor, v: Option<f64>, now: Instant) -> Option<f64> {
        let span = Duration::from_secs_f64(d.window_s);
        let signal = &d.inputs[0];
        let w = self.windows.entry(d.id.clone()).or_insert_with(|| Window {
            signal: signal.clone(),
            span,
            samples: VecDeque::new(),
        });
        // Another input or window: start again.
        if w.signal != *signal || w.span != span {
            *w = Window {
                signal: signal.clone(),
                span,
                samples: VecDeque::new(),
            };
        }
        while w
            .samples
            .front()
            .is_some_and(|(at, _)| now.saturating_duration_since(*at) >= span)
        {
            w.samples.pop_front();
        }
        let v = v?;
        w.samples.push_back((now, v));
        Some(w.samples.iter().map(|(_, v)| v).sum::<f64>() / w.samples.len() as f64)
    }
}

/// The unit kind a catalog unit stands for.
fn kind_of_unit(unit: &str) -> SensorKind {
    match unit {
        "°C" => SensorKind::Temperature,
        "RPM" | "rpm" => SensorKind::Fan,
        "V" => SensorKind::Voltage,
        "A" => SensorKind::Current,
        "W" => SensorKind::Power,
        "MHz" => SensorKind::Clock,
        "%" => SensorKind::Load,
        _ => SensorKind::Other,
    }
}

/// Makes every calculated sensor from the values just published, sets their
/// signals and returns their readings for the hardware monitor. The sensor thread
/// calls it each round, after the hardware readings (`readings`).
pub fn tick(state: &AppState, readings: &[SensorReading]) -> Vec<SensorReading> {
    let defs = lock(&state.config).calculated_sensors.clone();
    if defs.is_empty() {
        let mut engine = lock(&state.calculated);
        if !engine.outcomes.is_empty() || !engine.windows.is_empty() {
            *engine = Engine::default();
        }
        return Vec::new();
    }
    let wanted: HashSet<&str> = defs
        .iter()
        .flat_map(|d| d.inputs.iter())
        .map(String::as_str)
        .filter(|s| calc_id(s).is_none())
        .collect();
    let units = units_of(state, readings, &wanted);
    let values: HashMap<&str, f64> = {
        let bus = lock(&state.signals);
        wanted
            .iter()
            .filter_map(|s| bus.get_current(s, MAX_AGE).map(|v| (*s, f64::from(v))))
            .collect()
    };
    let outcomes = lock(&state.calculated).run(
        &defs,
        &|s: &str| values.get(s).copied(),
        &|s: &str| units.get(s).cloned(),
        Instant::now(),
    );
    let out: Vec<SensorReading> = defs
        .iter()
        .zip(outcomes)
        .filter_map(|(d, o)| {
            Some(SensorReading {
                id: format!("calc/{}", d.id),
                hardware: HARDWARE.into(),
                kind: o.kind,
                label: d.name.trim().to_string(),
                value: o.value?,
                unit: o.unit,
            })
        })
        .collect();
    let mut bus = lock(&state.signals);
    for r in &out {
        bus.set(format!("sensor:{}", r.id), r.value as f32);
    }
    out
}

/// The unit and kind of each signal in `wanted`: the hardware monitor's sensors
/// (this round's readings, else the table), then the named signals' catalogs.
fn units_of(
    state: &AppState,
    readings: &[SensorReading],
    wanted: &HashSet<&str>,
) -> HashMap<String, (String, SensorKind)> {
    let mut units = HashMap::new();
    for r in readings {
        let name = format!("sensor:{}", r.id);
        if wanted.contains(name.as_str()) {
            units.insert(name, (r.unit.clone(), r.kind));
        }
    }
    if wanted.iter().any(|s| s.starts_with("sensor:") && !units.contains_key(*s)) {
        for (e, _) in lock(&state.sensors).entries.values() {
            let name = format!("sensor:{}", e.reading.id);
            if wanted.contains(name.as_str()) && !units.contains_key(&name) {
                units.insert(name, (e.reading.unit.clone(), e.reading.kind));
            }
        }
    }
    if wanted.iter().any(|s| !s.starts_with("sensor:")) {
        let catalogs = candela_sensors::alias_catalog()
            .into_iter()
            .chain(state.lcds.reading_catalog())
            .chain(crate::osd::signal_catalog())
            .chain(crate::audio::signal_catalog());
        for d in catalogs {
            if wanted.contains(d.name.as_str()) && !units.contains_key(&d.name) {
                let kind = kind_of_unit(&d.unit);
                units.insert(d.name, (d.unit, kind));
            }
        }
    }
    units
}

/* ─────────────────────────── API ─────────────────────────── */

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/sensors/calculated", get(list).post(create))
        .route("/api/sensors/calculated/{id}", put(update).delete(remove))
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// The sensors with their latest results, and the limits for editors.
fn view(state: &AppState) -> Value {
    let defs = lock(&state.config).calculated_sensors.clone();
    let outcomes = lock(&state.calculated).outcomes().clone();
    let sensors: Vec<Value> = defs
        .iter()
        .map(|d| {
            let o = outcomes.get(&d.id);
            json!({
                "id": d.id,
                "name": d.name,
                "kind": d.kind,
                "inputs": d.inputs,
                "offset": d.offset,
                "window_s": d.window_s,
                "signal": d.signal(),
                "value": o.and_then(|o| o.value).map(round2),
                "unit": o.map(|o| o.unit.clone()).filter(|u| !u.is_empty()),
                "missing": o.and_then(|o| o.missing.clone()),
                "error": d.check().err().or_else(|| o.and_then(|o| o.error.clone())),
            })
        })
        .collect();
    json!({
        "sensors": sensors,
        "limits": {
            "sensors": MAX_SENSORS,
            "inputs": MAX_INPUTS,
            "window_s": [WINDOW_S.0, WINDOW_S.1],
            "offset": MAX_OFFSET,
            "name": MAX_NAME,
        },
    })
}

/// `GET /api/sensors/calculated`: the calculated sensors, each with its value now
/// (`null` while an input has none: `missing` names it).
async fn list(State(s): St) -> Json<Value> {
    Json(view(&s))
}

/// Saves `defs` if the list passes [`check_list`] and `changed`, the sensor added or
/// changed, its own check. A removal is never refused for another sensor.
fn save(state: &AppState, defs: Vec<CalcSensor>, changed: Option<&CalcSensor>) -> Result<(), ApiError> {
    if let Some(d) = changed {
        d.check().map_err(|e| ApiError::bad(format!("{}: {e}", d.name.trim())))?;
    }
    if changed.is_some() {
        check_list(&defs).map_err(ApiError::bad)?;
    }
    lock(&state.config).calculated_sensors = defs;
    state.save_config();
    Ok(())
}

/// `POST /api/sensors/calculated`: adds a sensor; its id is made from the name.
async fn create(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<Value>) -> ApiResult {
    from_this_pc(peer)?;
    let mut new: CalcSensor = parse_checked(body)?;
    let mut defs = lock(&s.config).calculated_sensors.clone();
    if defs.len() >= MAX_SENSORS {
        return Err(ApiError::bad(format!("at most {MAX_SENSORS} calculated sensors")));
    }
    new.name = new.name.trim().to_string();
    let taken: Vec<&str> = defs.iter().map(|d| d.id.as_str()).collect();
    new.id = new_id(&new.name, &taken);
    defs.push(new.clone());
    save(&s, defs, Some(&new))?;
    tracing::info!("calculated sensor {:?} added ({:?})", new.name, new.signal());
    Ok(Json(json!({ "ok": true, "sensor": new })))
}

/// Adds `new` for an import from another fan program (`fans/import`), checked
/// as `POST /api/sensors/calculated` checks it: its id made from its name, the
/// name made unique with " (2)", " (3)", ... Returns it as saved.
pub(crate) fn add_imported(state: &AppState, mut new: CalcSensor) -> Result<CalcSensor, String> {
    let mut defs = lock(&state.config).calculated_sensors.clone();
    if defs.len() >= MAX_SENSORS {
        return Err(format!("at most {MAX_SENSORS} calculated sensors"));
    }
    let base: String = new.name.trim().chars().take(MAX_NAME - 5).collect();
    let taken = |n: &str| defs.iter().any(|d| d.name.trim().to_lowercase() == n.to_lowercase());
    let mut name = base.clone();
    let mut n = 2;
    while taken(&name) {
        name = format!("{base} ({n})");
        n += 1;
    }
    new.name = name;
    let ids: Vec<&str> = defs.iter().map(|d| d.id.as_str()).collect();
    new.id = new_id(&new.name, &ids);
    defs.push(new.clone());
    new.check().map_err(|e| format!("{}: {e}", new.name.trim()))?;
    check_list(&defs)?;
    lock(&state.config).calculated_sensors = defs;
    state.save_config();
    tracing::info!("calculated sensor {:?} added by an import ({:?})", new.name, new.signal());
    Ok(new)
}

/// Removes calculated sensors an import added, when the import failed after.
pub(crate) fn remove_imported(state: &AppState, ids: &[String]) {
    if ids.is_empty() {
        return;
    }
    lock(&state.config).calculated_sensors.retain(|d| !ids.contains(&d.id));
    state.save_config();
}

/// `PUT /api/sensors/calculated/{id}`: changes a sensor; its id stays.
async fn update(
    State(s): St,
    peer: Option<Peer>,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult {
    from_this_pc(peer)?;
    let mut changed: CalcSensor = parse_checked(body)?;
    let mut defs = lock(&s.config).calculated_sensors.clone();
    let slot = defs
        .iter_mut()
        .find(|d| d.id == id)
        .ok_or_else(|| ApiError::not_found(format!("no calculated sensor {id}")))?;
    changed.id = id;
    changed.name = changed.name.trim().to_string();
    *slot = changed.clone();
    save(&s, defs, Some(&changed))?;
    Ok(Json(json!({ "ok": true, "sensor": changed })))
}

/// `DELETE /api/sensors/calculated/{id}`: removes a sensor. What follows it loses
/// its value (a fan curve falls back as for a lost sensor).
async fn remove(State(s): St, peer: Option<Peer>, Path(id): Path<String>) -> ApiResult {
    from_this_pc(peer)?;
    let mut defs = lock(&s.config).calculated_sensors.clone();
    let before = defs.len();
    defs.retain(|d| d.id != id);
    if defs.len() == before {
        return Err(ApiError::not_found(format!("no calculated sensor {id}")));
    }
    save(&s, defs, None)?;
    tracing::info!("calculated sensor {id:?} removed");
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sensor(id: &str, kind: CalcKind, inputs: &[&str]) -> CalcSensor {
        CalcSensor {
            id: id.into(),
            name: id.replace('_', " "),
            kind,
            inputs: inputs.iter().map(|s| s.to_string()).collect(),
            offset: 0.0,
            window_s: 30.0,
        }
    }

    /// Units for the test signals: `*.temp` and `sensor:*temp*` in °C, the rest %.
    fn unit(s: &str) -> Option<(String, SensorKind)> {
        if s.contains("temp") || s.contains("coolant") || s.contains("room") {
            Some(("°C".into(), SensorKind::Temperature))
        } else if s == "gone" {
            None
        } else {
            Some(("%".into(), SensorKind::Load))
        }
    }

    fn run_with(engine: &mut Engine, defs: &[CalcSensor], values: &[(&str, f64)], now: Instant) -> Vec<Outcome> {
        let map: HashMap<String, f64> = values.iter().map(|(k, v)| (k.to_string(), *v)).collect();
        engine.run(defs, &|s: &str| map.get(s).copied(), &unit, now)
    }

    #[test]
    fn makes_differences_offsets_and_combinations() {
        let mut delta = sensor("delta", CalcKind::Difference, &["sensor:coolant", "sensor:room"]);
        delta.name = "Coolant delta".into();
        let mut warm = sensor("warm", CalcKind::Offset, &["cpu.temp"]);
        warm.offset = -5.0;
        let defs = vec![
            delta,
            warm,
            sensor("hottest", CalcKind::Max, &["cpu.temp", "gpu.temp", "sensor:coolant"]),
            sensor("coolest", CalcKind::Min, &["cpu.temp", "gpu.temp"]),
            sensor("mean", CalcKind::Average, &["cpu.temp", "gpu.temp"]),
            sensor("load_avg", CalcKind::Average, &["cpu.load", "gpu.load"]),
        ];
        let values = [
            ("sensor:coolant", 34.5),
            ("sensor:room", 24.0),
            ("cpu.temp", 60.0),
            ("gpu.temp", 50.0),
            ("cpu.load", 30.0),
            ("gpu.load", 90.0),
        ];
        let out = run_with(&mut Engine::default(), &defs, &values, Instant::now());
        let v: Vec<Option<f64>> = out.iter().map(|o| o.value).collect();
        assert_eq!(
            v,
            [Some(10.5), Some(55.0), Some(60.0), Some(50.0), Some(55.0), Some(60.0)]
        );
        assert_eq!(out[0].unit, "°C");
        assert_eq!(out[0].kind, SensorKind::Temperature);
        assert_eq!((out[5].unit.as_str(), out[5].kind), ("%", SensorKind::Load));
        assert!(out.iter().all(|o| o.missing.is_none() && o.error.is_none()));
    }

    #[test]
    fn a_difference_may_be_zero_or_below() {
        let defs = vec![sensor("delta", CalcKind::Difference, &["sensor:coolant", "sensor:room"])];
        let out = run_with(
            &mut Engine::default(),
            &defs,
            &[("sensor:coolant", 23.5), ("sensor:room", 24.0)],
            Instant::now(),
        );
        assert_eq!(out[0].value, Some(-0.5));
    }

    #[test]
    fn a_missing_input_makes_the_result_missing() {
        let defs = vec![
            sensor("delta", CalcKind::Difference, &["sensor:coolant", "sensor:room"]),
            sensor("hottest", CalcKind::Max, &["cpu.temp", "gpu.temp"]),
            // Follows the difference, so it has no value either.
            sensor("delta_plus", CalcKind::Offset, &["sensor:calc/delta"]),
            // A calculated sensor that doesn't exist.
            sensor("ghost", CalcKind::Offset, &["sensor:calc/nope"]),
        ];
        let out = run_with(
            &mut Engine::default(),
            &defs,
            &[("sensor:coolant", 35.0), ("cpu.temp", 60.0)],
            Instant::now(),
        );
        for o in &out {
            assert_eq!(o.value, None, "{o:?}");
            assert!(o.error.is_none(), "{o:?}");
        }
        assert_eq!(out[0].missing.as_deref(), Some("sensor:room"));
        // Not the hottest of what's left: a made-up value would mislead a curve.
        assert_eq!(out[1].missing.as_deref(), Some("gpu.temp"));
        assert_eq!(out[2].missing.as_deref(), Some("sensor:calc/delta"));
        assert_eq!(out[3].missing.as_deref(), Some("sensor:calc/nope"));
    }

    #[test]
    fn temperatures_pass_the_fan_curves_plausibility_check() {
        let defs = vec![sensor("delta", CalcKind::Difference, &["sensor:coolant", "sensor:room"])];
        let mut e = Engine::default();
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        let v = |out: Vec<Outcome>| out[0].value;
        assert_eq!(v(run_with(&mut e, &defs, &[("sensor:coolant", 34.0), ("sensor:room", 24.0)], at(0))), Some(10.0));
        // An unplugged sensor reading 0 °C (or 255) is no reading.
        let out = run_with(&mut e, &defs, &[("sensor:coolant", 34.0), ("sensor:room", 0.0)], at(1));
        assert_eq!((out[0].value, out[0].missing.as_deref()), (None, Some("sensor:room")));
        // One bad sample far off: the last value is used until it lasts.
        assert_eq!(v(run_with(&mut e, &defs, &[("sensor:coolant", 34.0), ("sensor:room", 24.0)], at(2))), Some(10.0));
        assert_eq!(v(run_with(&mut e, &defs, &[("sensor:coolant", 90.0), ("sensor:room", 24.0)], at(3))), Some(10.0));
        assert_eq!(v(run_with(&mut e, &defs, &[("sensor:coolant", 35.0), ("sensor:room", 24.0)], at(4))), Some(11.0));
    }

    #[test]
    fn a_moving_average_follows_its_window() {
        let mut avg = sensor("cpu_avg", CalcKind::MovingAverage, &["cpu.load"]);
        avg.window_s = 3.0;
        let mut defs = vec![avg];
        let mut e = Engine::default();
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        let mut v = |defs: &[CalcSensor], load: Option<f64>, s: u64| {
            let values: Vec<(&str, f64)> = load.map(|l| ("cpu.load", l)).into_iter().collect();
            run_with(&mut e, defs, &values, at(s))[0].clone()
        };
        assert_eq!(v(&defs, Some(10.0), 0).value, Some(10.0));
        assert_eq!(v(&defs, Some(40.0), 1).value, Some(25.0));
        assert_eq!(v(&defs, Some(70.0), 2).value, Some(40.0));
        // The first sample is 3 s old now: out of the window.
        assert_eq!(v(&defs, Some(70.0), 3).value, Some(60.0));
        // No value now: no average, never an old one.
        let gap = v(&defs, None, 4);
        assert_eq!((gap.value, gap.missing.as_deref()), (None, Some("cpu.load")));
        // Back: the samples still in the window count.
        assert_eq!(v(&defs, Some(100.0), 5).value, Some(85.0));
        // Another window starts again.
        defs[0].window_s = 10.0;
        assert_eq!(v(&defs, Some(20.0), 6).value, Some(20.0));
    }

    #[test]
    fn loops_are_refused_and_never_computed() {
        let a = sensor("a", CalcKind::Offset, &["sensor:calc/b"]);
        let b = sensor("b", CalcKind::Offset, &["sensor:calc/a"]);
        let c = sensor("c", CalcKind::Offset, &["sensor:calc/c"]);
        let fine = sensor("fine", CalcKind::Offset, &["cpu.temp"]);
        assert!(check_all(&[a.clone(), b.clone()]).unwrap_err().contains("follow itself"));
        assert!(check_all(std::slice::from_ref(&c)).is_err());
        assert_eq!(check_all(std::slice::from_ref(&fine)), Ok(()));
        // A file edited by hand: the loop has no value, the rest works.
        let out = run_with(&mut Engine::default(), &[a, b, c, fine], &[("cpu.temp", 50.0)], Instant::now());
        assert!(out[..3].iter().all(|o| o.value.is_none() && o.error.is_some()));
        assert_eq!(out[3].value, Some(50.0));
    }

    #[test]
    fn checks_settings_ids_and_names() {
        let ok = sensor("delta", CalcKind::Difference, &["a", "b"]);
        assert_eq!(check_all(std::slice::from_ref(&ok)), Ok(()));
        let mut one = ok.clone();
        one.inputs.pop();
        assert!(check_all(&[one]).unwrap_err().contains("two sensors"));
        let mut many = sensor("hot", CalcKind::Max, &["a"; 9]);
        assert!(check_all(std::slice::from_ref(&many)).is_err());
        many.inputs.truncate(8);
        assert_eq!(check_all(&[many]), Ok(()));
        let mut window = sensor("avg", CalcKind::MovingAverage, &["a"]);
        window.window_s = 1.0;
        assert!(check_all(&[window]).is_err());
        let mut offset = sensor("off", CalcKind::Offset, &["a"]);
        offset.offset = f64::NAN;
        assert!(check_all(&[offset]).is_err());
        let mut nameless = ok.clone();
        nameless.name = "  ".into();
        assert!(check_all(&[nameless]).is_err());
        let mut twin = ok.clone();
        twin.id = "delta_2".into();
        assert!(check_all(&[ok.clone(), twin.clone()]).unwrap_err().contains("called"));
        twin.name = "Other".into();
        assert_eq!(check_all(&[ok.clone(), twin]), Ok(()));
        let mut bad_id = ok;
        bad_id.id = "a/b".into();
        assert!(check_all(&[bad_id]).is_err());
    }

    #[test]
    fn ids_come_from_names() {
        assert_eq!(new_id("Coolant delta", &[]), "coolant_delta");
        assert_eq!(new_id("  Loop ΔT (radiator) ", &[]), "loop_t_radiator");
        assert_eq!(new_id("ΔT", &[]), "t");
        assert_eq!(new_id("—", &[]), "calc");
        assert_eq!(new_id("Coolant delta", &["coolant_delta"]), "coolant_delta_2");
        assert_eq!(new_id("Coolant delta", &["coolant_delta", "coolant_delta_2"]), "coolant_delta_3");
        let long = new_id(&"x".repeat(100), &[]);
        assert!(valid_id(&long) && long.len() <= 32);
    }

    #[test]
    fn expands_calculated_sensors_into_their_inputs() {
        let defs = vec![
            sensor("delta", CalcKind::Difference, &["sensor:coolant", "sensor:room"]),
            sensor("avg_delta", CalcKind::MovingAverage, &["sensor:calc/delta"]),
            sensor("a", CalcKind::Offset, &["sensor:calc/b"]),
            sensor("b", CalcKind::Offset, &["sensor:calc/a"]),
        ];
        let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            expand(&defs, names(&["cpu.temp", "sensor:calc/avg_delta", "sensor:coolant"])),
            names(&["cpu.temp", "sensor:coolant", "sensor:room"])
        );
        // Loops and unknown ones leave nothing.
        assert_eq!(expand(&defs, names(&["sensor:calc/a", "sensor:calc/gone"])), Vec::<String>::new());
        assert_eq!(expand(&defs, names(&["gpu.temp"])), names(&["gpu.temp"]));
    }

    #[test]
    fn old_files_and_new_sensors_read_with_defaults() {
        let d: CalcSensor = serde_json::from_value(json!({
            "id": "delta", "name": "Delta", "kind": "difference", "inputs": ["a", "b"]
        }))
        .unwrap();
        assert_eq!((d.offset, d.window_s), (0.0, 30.0));
        let cfg: crate::config::Config = serde_json::from_str("{}").unwrap();
        assert!(cfg.calculated_sensors.is_empty());
    }
}
