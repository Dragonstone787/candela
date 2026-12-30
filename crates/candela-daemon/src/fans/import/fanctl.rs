//! Rem0o's FanControl configuration files (description 3.1 and 4.1 to 4.5):
//! one JSON object with `__VERSION__` and the lists of controls (fan
//! outputs), curves and custom sensors, inside `Main` (versions up to 254) or
//! `FanControl` (260 on). A curve's kind follows from its keys; references
//! name a curve by `Name` and a sensor or control by `Identifier`, and before
//! version 235 they are whole copies of what they name.
//!
//! Only read here; [`super::fanctl_plan`] turns it into offers.

use super::points::{Calib, Pt};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// The newest version whose files were seen (description 2); newer files are
/// read and marked.
pub const NEWEST_SEEN: u32 = 289;

/// A fan output.
#[derive(Clone, Debug, PartialEq)]
pub struct Control {
    pub id: String,
    /// The user's name, else FanControl's.
    pub name: Option<String>,
    pub enable: bool,
    pub manual: bool,
    pub manual_value: f64,
    /// The curve's name.
    pub curve: Option<String>,
    pub offset: f64,
    pub minimum: f64,
    pub maximum: f64,
    pub start: f64,
    pub stop: f64,
    pub step_up: f64,
    pub step_down: f64,
    pub force_apply: bool,
    pub calibration: Vec<Calib>,
}

/// Hysteresis and response time of a graph or linear curve (4.3): one form
/// before version 226, separate rising and falling values after.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hyst {
    pub up: f64,
    pub down: f64,
    pub response_up: f64,
    pub response_down: f64,
    pub one_way: bool,
    pub ignore_at_limits: bool,
}

/// A curve kind and what it holds (4.3).
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Graph { points: Vec<Pt>, source: Option<String>, hyst: Hyst },
    Linear { min_temp: f64, max_temp: f64, min_speed: f64, max_speed: f64, source: Option<String>, hyst: Hyst },
    Flat { value: f64 },
    /// `function`: 0 maximum, 1 sum, 2 average, 3 minimum, 4 subtract.
    Mix { members: Vec<String>, function: i64 },
    Trigger { idle_temp: f64, load_temp: f64, idle_speed: f64, load_speed: f64, source: Option<String>, response_up: f64, response_down: f64 },
    Auto { idle_temp: f64, load_temp: f64, min_speed: f64, max_speed: f64, step: f64, deadband: f64, source: Option<String> },
    Sync { control: String, offset: f64, proportional: bool },
    Unknown,
    /// A point that doesn't parse.
    Bad(String),
}

impl Kind {
    pub fn word(&self) -> &'static str {
        match self {
            Kind::Graph { .. } => "graph",
            Kind::Linear { .. } => "linear",
            Kind::Flat { .. } => "flat",
            Kind::Mix { .. } => "mix",
            Kind::Trigger { .. } => "trigger",
            Kind::Auto { .. } => "auto",
            Kind::Sync { .. } => "sync",
            Kind::Unknown | Kind::Bad(_) => "unknown",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Curve {
    pub name: String,
    /// Outputs in RPM (`Command·Mode` 1), not percent.
    pub rpm: bool,
    pub kind: Kind,
}

/// A sensor the user made from others (4.4).
#[derive(Clone, Debug, PartialEq)]
pub enum Custom {
    /// `function`, its own numbering: 0 average, 1 maximum, 2 minimum, 3 sum,
    /// 4 subtract.
    Mix { sensors: Vec<String>, function: i64 },
    Time { source: Option<String>, seconds: f64 },
    Offset { source: Option<String>, offset: f64, proportional: bool },
    File,
    Unknown,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CustomSensor {
    pub id: String,
    pub name: String,
    pub kind: Custom,
}

/// A configuration file read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FcFile {
    pub version: u32,
    /// `FanControl` rather than `Main`.
    pub new_layout: bool,
    pub controls: Vec<Control>,
    pub curves: Vec<Curve>,
    /// Curves known only from a reference's copy (files before 235 whose
    /// `Fan·Curves` lacks that name).
    pub copies: Vec<Curve>,
    pub customs: Vec<CustomSensor>,
    /// FanControl's names of sensors and controls (`Name`), by id.
    pub names: BTreeMap<String, String>,
    /// The user's names (`Nick·Name`), by id.
    pub nicks: BTreeMap<String, String>,
}

impl FcFile {
    /// The curve called `name`: the list's entry, else a reference's copy
    /// (the flag is true then; description 4.1).
    pub fn curve(&self, name: &str) -> Option<(&Curve, bool)> {
        self.curves
            .iter()
            .find(|c| c.name == name)
            .map(|c| (c, false))
            .or_else(|| self.copies.iter().find(|c| c.name == name).map(|c| (c, true)))
    }

    pub fn custom(&self, id: &str) -> Option<&CustomSensor> {
        self.customs.iter().find(|c| c.id == id)
    }

    pub fn control(&self, id: &str) -> Option<&Control> {
        self.controls.iter().find(|c| c.id == id)
    }

    /// A sensor's or control's name for people: the user's, else FanControl's.
    pub fn display(&self, id: &str) -> Option<String> {
        self.nicks.get(id).or_else(|| self.names.get(id)).cloned()
    }
}

/// A number, also one written as a string.
fn num(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
    .filter(|f: &f64| f.is_finite())
}

fn num_or(o: &Map<String, Value>, key: &str, default: f64) -> f64 {
    num(o.get(key)).unwrap_or(default)
}

fn flag(o: &Map<String, Value>, key: &str, default: bool) -> bool {
    o.get(key).and_then(Value::as_bool).unwrap_or(default)
}

fn text(o: &Map<String, Value>, key: &str) -> Option<String> {
    o.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

/// The `Identifier` a sensor or control reference names.
fn ident(v: Option<&Value>) -> Option<String> {
    v?.as_object().and_then(|o| text(o, "Identifier"))
}

/// The curve a reference names; a full copy (before 235) goes to `copies`.
fn curve_ref(v: Option<&Value>, copies: &mut Vec<Map<String, Value>>) -> Option<String> {
    let o = v?.as_object()?;
    let name = text(o, "Name")?;
    if o.len() > 1 {
        copies.push(o.clone());
    }
    Some(name)
}

fn list<'a>(o: &'a Map<String, Value>, key: &str) -> impl Iterator<Item = &'a Map<String, Value>> {
    o.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_object)
}

fn hyst(o: &Map<String, Value>) -> Hyst {
    match o.get("HysteresisConfig").and_then(Value::as_object) {
        Some(h) => Hyst {
            up: num_or(h, "HysteresisValueUp", 0.0),
            down: num_or(h, "HysteresisValueDown", 0.0),
            response_up: num_or(h, "ResponseTimeUp", 0.0),
            response_down: num_or(h, "ResponseTimeDown", 0.0),
            one_way: false,
            ignore_at_limits: flag(h, "IgnoreHysteresisAtLimits", true),
        },
        None => {
            let h = num_or(o, "SelectedHysteresis", 0.0);
            let r = num_or(o, "SelectedResponseTime", 0.0);
            Hyst {
                up: h,
                down: h,
                response_up: r,
                response_down: r,
                one_way: flag(o, "OneWayHysteresis", false),
                ignore_at_limits: flag(o, "IgnoreHysteresisAtLimits", true),
            }
        }
    }
}

/// A graph point: `"<temperature>,<output>"`, a full stop as decimal mark.
fn point(v: &Value) -> Result<Pt, String> {
    let s = v.as_str().ok_or_else(|| format!("a point that isn’t text: {v}"))?;
    let (t, d) = s.split_once(',').ok_or_else(|| format!("the point {s:?} has no comma"))?;
    let t: f64 = t.trim().parse().map_err(|_| format!("the point {s:?} doesn’t parse"))?;
    let d: f64 = d.trim().parse().map_err(|_| format!("the point {s:?} doesn’t parse"))?;
    if !t.is_finite() || !d.is_finite() {
        return Err(format!("the point {s:?} isn’t a number"));
    }
    Ok([t, d])
}

/// One curve; the identifying keys are tested in the order of the table in 4.3.
fn curve(o: &Map<String, Value>, copies: &mut Vec<Map<String, Value>>) -> Option<Curve> {
    let name = text(o, "Name")?;
    let rpm = num(o.get("CommandMode")) == Some(1.0);
    let source = ident(o.get("SelectedTempSource"));
    let has = |k: &str| o.contains_key(k);
    let kind = if let Some(points) = o.get("Points").and_then(Value::as_array) {
        match points.iter().map(point).collect::<Result<Vec<_>, _>>() {
            Ok(points) => Kind::Graph { points, source, hyst: hyst(o) },
            Err(e) => Kind::Bad(e),
        }
    } else if has("MinimumFanSpeed") && has("MaximumFanSpeed") {
        Kind::Linear {
            min_temp: num_or(o, "MinimumTemperature", f64::NAN),
            max_temp: num_or(o, "MaximumTemperature", f64::NAN),
            min_speed: num_or(o, "MinimumFanSpeed", f64::NAN),
            max_speed: num_or(o, "MaximumFanSpeed", f64::NAN),
            source,
            hyst: hyst(o),
        }
    } else if has("Percent") {
        Kind::Flat { value: num_or(o, "Percent", f64::NAN) }
    } else if let Some(members) = o.get("SelectedFanCurves").and_then(Value::as_array) {
        Kind::Mix {
            members: members.iter().filter_map(|m| curve_ref(Some(m), copies)).collect(),
            function: num(o.get("SelectedMixFunction")).map_or(0, |f| f as i64),
        }
    } else if has("IdleFanSpeed") && has("LoadFanSpeed") {
        let (up, down) = match o.get("ResponseTimeConfig").and_then(Value::as_object) {
            Some(r) => (num_or(r, "ResponseTimeUp", 0.0), num_or(r, "ResponseTimeDown", 0.0)),
            None => {
                let r = num_or(o, "SelectedResponseTime", 0.0);
                (r, r)
            }
        };
        Kind::Trigger {
            idle_temp: num_or(o, "IdleTemperature", f64::NAN),
            load_temp: num_or(o, "LoadTemperature", f64::NAN),
            idle_speed: num_or(o, "IdleFanSpeed", f64::NAN),
            load_speed: num_or(o, "LoadFanSpeed", f64::NAN),
            source,
            response_up: up,
            response_down: down,
        }
    } else if has("Deadband") || has("Step") {
        Kind::Auto {
            idle_temp: num_or(o, "IdleTemperature", f64::NAN),
            load_temp: num_or(o, "LoadTemperature", f64::NAN),
            min_speed: num_or(o, "MinFanSpeed", f64::NAN),
            max_speed: num_or(o, "MaxFanSpeed", f64::NAN),
            step: num_or(o, "Step", 0.0),
            deadband: num_or(o, "Deadband", 0.0),
            source,
        }
    } else if let Some(control) = ident(o.get("SelectedControl")) {
        Kind::Sync { control, offset: num_or(o, "SelectedOffset", 0.0), proportional: flag(o, "Proportional", false) }
    } else {
        Kind::Unknown
    };
    Some(Curve { name, rpm, kind })
}

fn control(o: &Map<String, Value>, copies: &mut Vec<Map<String, Value>>) -> Option<Control> {
    let id = text(o, "Identifier")?;
    let calibration = o
        .get("Calibration")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let p = p.as_array()?;
            Some(Calib {
                percent: num(p.first())?,
                rpm: num(p.get(1))?,
                avoid: p.get(2).and_then(Value::as_bool).unwrap_or(false),
            })
        })
        .collect();
    Some(Control {
        name: text(o, "NickName").or_else(|| text(o, "Name")),
        enable: flag(o, "Enable", false),
        manual: flag(o, "ManualControl", false),
        manual_value: num_or(o, "ManualControlValue", 0.0),
        curve: curve_ref(o.get("SelectedFanCurve"), copies),
        offset: num_or(o, "SelectedOffset", 0.0),
        minimum: num_or(o, "MinimumPercent", 0.0),
        maximum: num_or(o, "MaximumPercent", 100.0),
        start: num_or(o, "SelectedStart", 0.0),
        stop: num_or(o, "SelectedStop", 0.0),
        step_up: num_or(o, "SelectedCommandStepUp", 8.0),
        step_down: num_or(o, "SelectedCommandStepDown", 8.0),
        force_apply: flag(o, "ForceApply", false),
        calibration,
        id,
    })
}

fn custom(o: &Map<String, Value>) -> Option<CustomSensor> {
    let id = text(o, "Identifier")?;
    let (kind_word, rest) = id.split_once('/').unwrap_or(("", &id));
    let name = text(o, "NickName").or_else(|| text(o, "Name")).unwrap_or_else(|| rest.to_string());
    let kind = match kind_word {
        "Mix" => Custom::Mix {
            sensors: o
                .get("SelectedSensors")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|s| ident(Some(s)))
                .collect(),
            function: num(o.get("SelectedMixFunction")).map_or(0, |f| f as i64),
        },
        "Time" => Custom::Time { source: ident(o.get("SelectedTempSource")), seconds: num_or(o, "SelectedTime", 0.0) },
        "Offset" => Custom::Offset {
            source: ident(o.get("SelectedTempSource")),
            offset: num_or(o, "Offset", 0.0),
            proportional: flag(o, "Proportional", false),
        },
        "File" => Custom::File,
        _ => Custom::Unknown,
    };
    Some(CustomSensor { id, name, kind })
}

/// Every name the file gives an id, in references and lists alike.
fn collect_names(v: &Value, f: &mut FcFile) {
    match v {
        Value::Object(o) => {
            if let Some(id) = text(o, "Identifier") {
                if let Some(n) = text(o, "Name") {
                    f.names.entry(id.clone()).or_insert(n);
                }
                if let Some(n) = text(o, "NickName") {
                    f.nicks.entry(id).or_insert(n);
                }
            }
            o.values().for_each(|x| collect_names(x, f));
        }
        Value::Array(a) => a.iter().for_each(|x| collect_names(x, f)),
        _ => {}
    }
}

/// Reads a configuration file (4.1). Refuses what isn't one (5.5).
pub fn parse(bytes: &[u8]) -> Result<FcFile, String> {
    if bytes.iter().all(|&b| b == 0) {
        return Err("the file is empty or holds only zero bytes: damaged (FanControl has been seen to do that after an update); try one of its backups".into());
    }
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let root: Value = serde_json::from_slice(bytes).map_err(|e| format!("not JSON: {e}"))?;
    let root = root.as_object().ok_or("not a FanControl configuration: no JSON object")?;
    let version = match root.get("__VERSION__") {
        Some(Value::String(s)) => s.trim().parse::<u32>().ok(),
        Some(Value::Number(n)) => n.as_u64().and_then(|n| u32::try_from(n).ok()),
        _ => None,
    }
    .ok_or("no __VERSION__: not a FanControl configuration, or one of about version 130 or older")?;
    let has_lists = |o: &Map<String, Value>| ["Controls", "FanCurves"].iter().any(|k| o.get(*k).is_some_and(Value::is_array));
    let (lists, new_layout) = match (root.get("FanControl").and_then(Value::as_object), root.get("Main").and_then(Value::as_object)) {
        (Some(o), _) if has_lists(o) => (o, true),
        (_, Some(o)) if has_lists(o) => (o, false),
        _ => return Err("neither Main nor FanControl holds the controls and curves: not a configuration Candela knows".into()),
    };
    let mut f = FcFile { version, new_layout, ..FcFile::default() };
    let mut copies = Vec::new();
    f.curves = list(lists, "FanCurves").filter_map(|o| curve(o, &mut copies)).collect();
    f.controls = list(lists, "Controls").filter_map(|o| control(o, &mut copies)).collect();
    f.customs = list(lists, "CustomSensors").filter_map(custom).collect();
    // Copies of curves the list lacks; a copy's own members may be copies too.
    let mut seen = 0;
    while seen < copies.len() && seen < 1000 {
        let o = copies[seen].clone();
        seen += 1;
        let name = text(&o, "Name").unwrap_or_default();
        if f.curves.iter().chain(&f.copies).any(|c| c.name == name) {
            continue;
        }
        if let Some(c) = curve(&o, &mut copies) {
            f.copies.push(c);
        }
    }
    collect_names(&Value::Object(lists.clone()), &mut f);
    Ok(f)
}

/// The configuration in use, from the `CACHE` file next to them (3.1): its
/// key `Current·Config·File·Name`. The file's format is a guess (JSON), so
/// anything else names none (open question 2).
pub fn active_name(cache: &[u8]) -> Option<String> {
    let cache = cache.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(cache);
    let v: Value = serde_json::from_slice(cache).ok()?;
    let name = v.get("CurrentConfigFileName")?.as_str()?.trim();
    // A full path or a bare name: the file's name is what counts.
    let name = name.rsplit(['\\', '/']).next().unwrap_or(name);
    (!name.is_empty()).then(|| name.to_string())
}
