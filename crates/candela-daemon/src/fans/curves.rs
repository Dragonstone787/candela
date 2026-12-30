//! Shared fan curves: a curve with its sensors, made once and followed by any
//! number of channels, so ten fans on four devices need one curve rather than ten
//! copies of it. Saved under `fan_curves` in the configuration; a channel follows
//! one with `mode: curve` and `curve: <id>`, and then takes the curve's sensors,
//! points and tuning instead of its own (which are kept for going back). With
//! `curves: [<id>, ...]` it follows those as well: a case fan the processor's curve
//! and the graphics card's. Each curve then works out its speed by itself, with its
//! own sensors, hysteresis and response, and the fan runs at the highest of them
//! ([`Running`]).
//!
//! A curve's input is whatever its sensors measure: temperatures, but also loads
//! (`cpu.load`, %) or power (`gpu.power`, W). Its output is the duty in percent; a
//! pump that follows it never goes below its floor (the controller clamps).

use super::config::{Combine, Effective, FanConfig, FanMode, MAX_RESPONSE_S, MAX_SENSOR, MAX_SENSORS};
use super::curve::{MAX_POINTS, MIN_POINTS};
use super::presets;
use candela_core::{FanChannel, FanKind};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Most shared curves.
pub const MAX_CURVES: usize = 32;
/// Longest curve name, in characters.
pub const MAX_NAME: usize = 64;
/// Curve inputs, in the sensors' own unit (°C, %, W, rpm, ...).
pub const INPUT_RANGE: [f64; 2] = [-100.0, 100_000.0];
/// Largest hysteresis, in the sensors' unit.
pub const MAX_CURVE_HYSTERESIS: f64 = 100.0;
/// The fields a request may set.
pub const FIELDS: [&str; 7] = ["name", "sensors", "combine", "points", "smooth", "hysteresis", "response_s"];

fn d_true() -> bool {
    true
}

fn d_two() -> f64 {
    2.0
}

/// One shared curve.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FanCurve {
    /// Stable id (`c1`, `c2`, ...), given when the curve is made.
    pub id: String,
    pub name: String,
    /// The signals it follows (1 to 8): `cpu.temp`, `gpu.temp`, `sensor:<id>`, ...
    pub sensors: Vec<String>,
    #[serde(default)]
    pub combine: Combine,
    /// `[input, duty %]`, 2 to 8, sorted by input.
    pub points: Vec<[f64; 2]>,
    #[serde(default = "d_true")]
    pub smooth: bool,
    /// In the sensors' unit: the curve only follows them once they moved this far.
    #[serde(default = "d_two")]
    pub hysteresis: f64,
    /// Seconds to reach a new duty.
    #[serde(default = "d_two")]
    pub response_s: f64,
}

impl FanCurve {
    /// A new curve's starting point: the Balanced fan curve on the CPU temperature.
    pub fn starter(id: String, name: String) -> Self {
        Self {
            id,
            name,
            sensors: vec![super::config::DEFAULT_SENSOR.to_string()],
            combine: Combine::Max,
            points: presets::find(presets::DEFAULT, FanKind::Fan).map(|p| p.points.to_vec()).unwrap_or_default(),
            smooth: true,
            hysteresis: 2.0,
            response_s: 2.0,
        }
    }

    /// This curve with `patch` merged in (only [`FIELDS`]; the id stays), checked.
    pub fn patched(&self, patch: &Map<String, Value>) -> Result<Self, String> {
        if let Some(key) = patch.keys().find(|k| !FIELDS.contains(&k.as_str())) {
            return Err(format!("unknown field {key:?}"));
        }
        // Each field on its own first, so an error names it.
        for (key, v) in patch {
            if v.is_null() {
                return Err(format!("{key} can't be null"));
            }
            let typed = match key.as_str() {
                "name" => serde_json::from_value::<String>(v.clone()).map(drop),
                "sensors" => serde_json::from_value::<Vec<String>>(v.clone()).map(drop),
                "combine" => serde_json::from_value::<Combine>(v.clone()).map(drop),
                "points" => serde_json::from_value::<Vec<[f64; 2]>>(v.clone()).map(drop),
                "smooth" => serde_json::from_value::<bool>(v.clone()).map(drop),
                _ => serde_json::from_value::<f64>(v.clone()).map(drop),
            };
            typed.map_err(|e| format!("{key}: {e}"))?;
        }
        let mut value = serde_json::to_value(self).map_err(|e| e.to_string())?;
        if let Value::Object(fields) = &mut value {
            for (key, v) in patch {
                fields.insert(key.clone(), v.clone());
            }
        }
        let next: Self = serde_json::from_value(value).map_err(|e| e.to_string())?;
        next.normalize()
    }

    /// Tidies the values (trims, sorts the points, drops repeated sensors) and
    /// checks them.
    pub fn normalize(mut self) -> Result<Self, String> {
        self.name = self.name.trim().to_string();
        if self.name.is_empty() || self.name.chars().count() > MAX_NAME {
            return Err(format!("name: 1 to {MAX_NAME} characters"));
        }
        let mut sensors: Vec<String> = Vec::new();
        for s in &self.sensors {
            let s = s.trim();
            if s.is_empty() || s.chars().count() > MAX_SENSOR {
                return Err(format!("sensors: each 1 to {MAX_SENSOR} characters"));
            }
            if !sensors.iter().any(|x| x == s) {
                sensors.push(s.to_string());
            }
        }
        if sensors.is_empty() || sensors.len() > MAX_SENSORS {
            return Err(format!("sensors: 1 to {MAX_SENSORS} sensors"));
        }
        self.sensors = sensors;
        if !(MIN_POINTS..=MAX_POINTS).contains(&self.points.len()) {
            return Err(format!("points: {MIN_POINTS} to {MAX_POINTS} points"));
        }
        for [x, d] in &self.points {
            if !x.is_finite() || !(INPUT_RANGE[0]..=INPUT_RANGE[1]).contains(x) {
                return Err(format!("points: inputs must be {} to {}, got {x}", INPUT_RANGE[0], INPUT_RANGE[1]));
            }
            if !d.is_finite() || !(0.0..=100.0).contains(d) {
                return Err(format!("points: a duty must be 0 to 100 (%), got {d}"));
            }
        }
        self.points.sort_by(|a, b| a[0].total_cmp(&b[0]));
        if self.points.windows(2).any(|w| w[0][0] == w[1][0]) {
            return Err("points: two points at the same input".into());
        }
        if !self.hysteresis.is_finite() || !(0.0..=MAX_CURVE_HYSTERESIS).contains(&self.hysteresis) {
            return Err(format!("hysteresis must be 0 to {MAX_CURVE_HYSTERESIS}"));
        }
        if !self.response_s.is_finite() || !(0.0..=MAX_RESPONSE_S).contains(&self.response_s) {
            return Err(format!("response_s must be 0 to {MAX_RESPONSE_S} (s)"));
        }
        Ok(self)
    }
}

/// An id no curve in `curves` has and nothing in `named` still names: `c1`, `c2`,
/// ... A channel or a profile that followed a deleted curve isn't handed the next
/// new one.
pub fn new_id(curves: &[FanCurve], named: &[String]) -> String {
    (1..)
        .map(|n| format!("c{n}"))
        .find(|id| !curves.iter().any(|c| c.id == *id) && !named.contains(id))
        .expect("an unused id")
}

/// The shared curves `settings` (the configuration as JSON) names anywhere: the
/// `curve` and `curves` of the channels' own settings and of every profile's.
pub fn named(settings: &Value) -> Vec<String> {
    fn walk(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::Object(map) => {
                for (key, v) in map {
                    match (key.as_str(), v) {
                        ("curve", Value::String(id)) => out.push(id.clone()),
                        ("curves", Value::Array(ids)) => out.extend(ids.iter().filter_map(Value::as_str).map(str::to_string)),
                        _ => walk(v, out),
                    }
                }
            }
            Value::Array(list) => list.iter().for_each(|v| walk(v, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(settings, &mut out);
    out
}

/// One curve a channel runs: its own (or a preset's), or a shared one.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// The shared curve it is; none for the channel's own.
    pub id: Option<String>,
    pub sensors: Vec<String>,
    pub combine: Combine,
    pub points: Vec<[f64; 2]>,
    pub smooth: bool,
    pub hysteresis: f64,
    pub response_s: f64,
    /// A shared curve that doesn't exist (any more): it follows nothing and asks for
    /// the channel's fallback speed.
    pub missing: bool,
    /// Not of the settings: it only keeps settings nobody kept here from being too slow
    /// ([`super::unkept`]).
    pub guard: bool,
}

impl Line {
    /// The curve of the channel's own settings (a preset's in preset mode).
    pub fn own(cfg: &Effective, kind: FanKind) -> Self {
        Self {
            id: None,
            sensors: cfg.sensors.clone(),
            combine: cfg.combine,
            points: cfg.curve(kind).to_vec(),
            smooth: cfg.smooth,
            hysteresis: cfg.hysteresis,
            response_s: cfg.response_s,
            missing: false,
            guard: false,
        }
    }

    fn shared(id: &str, curves: &[FanCurve]) -> Self {
        let found = curves.iter().find(|c| c.id == id && !c.sensors.is_empty());
        Self {
            id: Some(id.to_string()),
            sensors: found.map(|c| c.sensors.clone()).unwrap_or_default(),
            combine: found.map_or(Combine::Max, |c| c.combine),
            points: found.map(|c| c.points.clone()).unwrap_or_default(),
            smooth: found.is_none_or(|c| c.smooth),
            hysteresis: found.map_or(0.0, |c| c.hysteresis),
            response_s: found.map_or(0.0, |c| c.response_s),
            missing: found.is_none(),
            guard: false,
        }
    }
}

/// A channel's settings as they run.
#[derive(Clone, Debug, PartialEq)]
pub struct Running {
    pub cfg: Effective,
    /// The curves it follows, the first first; the highest speed counts. Empty in a
    /// mode without a curve.
    pub lines: Vec<Line>,
}

impl Running {
    /// Every sensor its curves follow, each once.
    pub fn sensors(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for s in self.lines.iter().flat_map(|l| &l.sensors) {
            if !out.contains(s) {
                out.push(s.clone());
            }
        }
        out
    }
}

/// The first shared curve `c` follows that isn't in `curves`.
pub fn unknown<'a>(c: &'a FanConfig, curves: &[FanCurve]) -> Option<&'a str> {
    c.followed().find(|id| !curves.iter().any(|x| x.id == **id)).map(String::as_str)
}

/// Drops from `c` the shared curves that no longer exist and that `patch` doesn't name:
/// curves deleted while the channel didn't follow them (it was on a preset, say). Back
/// on "Curve" it goes by the next one it follows, or by its own points.
pub fn forget_deleted(c: &mut FanConfig, patch: &Map<String, Value>, curves: &[FanCurve]) {
    let known = |id: &String| curves.iter().any(|x| x.id == *id);
    let mut more = c.curves.take().unwrap_or_default();
    if !patch.contains_key("curves") {
        more.retain(known);
    }
    if !patch.contains_key("curve") && c.curve.as_ref().is_some_and(|id| !known(id)) {
        c.curve = (!more.is_empty()).then(|| more.remove(0));
    }
    c.curves = (!more.is_empty()).then_some(more);
}

/// A channel's saved settings on `ch` with the shared curves they name.
pub fn resolve(saved: &FanConfig, ch: &FanChannel, curves: &[FanCurve]) -> Running {
    let cfg = saved.effective(ch);
    let lines = if !cfg.uses_sensor() {
        Vec::new()
    } else if cfg.mode == FanMode::Preset {
        vec![Line::own(&cfg, ch.kind)]
    } else {
        let first = match &cfg.curve {
            Some(id) => Line::shared(id, curves),
            None => Line::own(&cfg, ch.kind),
        };
        std::iter::once(first).chain(cfg.curves.iter().map(|id| Line::shared(id, curves))).collect()
    };
    Running { cfg, lines }
}

/// The sensors a preset on `device` runs on, of the channel's `sensors`. The presets are
/// drawn for a processor's or a graphics card's temperature, so it leaves out those that
/// `unfit` names (a coolant, a calculated difference, a value not in °C): on them it would
/// stay near its slowest speed. With none left it runs on the processor's temperature, a
/// graphics card's fans on the card's. The channel's saved sensors stay as they are, for
/// its own curve.
pub fn preset_sensors(sensors: &[String], device: &str, unfit: &dyn Fn(&str) -> bool) -> Vec<String> {
    let fit: Vec<String> = sensors.iter().filter(|s| !unfit(s)).cloned().collect();
    if !fit.is_empty() {
        return fit;
    }
    let own = if candela_gpu::fans::is_gpu_id(device) { super::gpu::GPU_SENSOR } else { super::config::DEFAULT_SENSOR };
    vec![own.to_string()]
}

/// [`resolve`] as the channel `ch` of `device` runs: a preset on the sensors that suit it
/// ([`preset_sensors`]), and carefully while its settings came with a file and nobody kept
/// them here ([`super::unkept`]).
pub fn in_force(
    saved: &FanConfig,
    device: &str,
    ch: &FanChannel,
    curves: &[FanCurve],
    unfit: &dyn Fn(&str) -> bool,
) -> Running {
    let mut run = resolve(saved, ch, curves);
    if run.cfg.mode == FanMode::Preset
        && let Some(line) = run.lines.first_mut()
    {
        line.sensors = preset_sensors(&line.sensors, device, unfit);
    }
    if saved.unkept {
        super::unkept::careful(&mut run, device, ch);
    }
    run
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn obj(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn curves_are_checked_and_tidied() {
        let base = FanCurve::starter("c1".into(), "Case fans".into());
        assert!(base.clone().normalize().is_ok());
        let c = base
            .patched(&obj(json!({
                "name": "  Case fans ",
                "sensors": ["cpu.temp", " gpu.temp ", "cpu.temp"],
                "combine": "average",
                "points": [[90, 100], [40, 30]],
            })))
            .unwrap();
        assert_eq!(c.name, "Case fans");
        assert_eq!(c.sensors, ["cpu.temp", "gpu.temp"], "trimmed, each once");
        assert_eq!(c.points, [[40.0, 30.0], [90.0, 100.0]], "sorted");
        assert_eq!((c.combine, c.id.as_str()), (Combine::Average, "c1"));
        // Any input: a load in percent, a power in watts.
        let load = base.patched(&obj(json!({ "sensors": ["cpu.load"], "points": [[0, 20], [100, 100]] }))).unwrap();
        assert_eq!(load.points[1], [100.0, 100.0]);
        assert!(base.patched(&obj(json!({ "points": [[0, 20], [450, 100]], "sensors": ["gpu.power"] }))).is_ok());
        for (bad, says) in [
            (json!({ "name": " " }), "name"),
            (json!({ "sensors": [] }), "sensors"),
            (json!({ "sensors": ["a", "b", "c", "d", "e", "f", "g", "h", "i"] }), "sensors"),
            (json!({ "points": [[30, 20]] }), "points"),
            (json!({ "points": [[30, 20], [30, 50]] }), "same"),
            (json!({ "points": [[30, 120], [60, 50]] }), "duty"),
            (json!({ "points": [[1e9, 20], [60, 50]] }), "inputs"),
            (json!({ "hysteresis": -1 }), "hysteresis"),
            (json!({ "response_s": 500 }), "response_s"),
            (json!({ "combine": "sum" }), "combine"),
            (json!({ "id": "x" }), "unknown field"),
            (json!({ "name": null }), "null"),
        ] {
            let e = base.patched(&obj(bad.clone())).unwrap_err();
            assert!(e.contains(says), "{bad}: {e}");
        }
    }

    #[test]
    fn ids_are_short_and_unused() {
        let a = FanCurve::starter("c1".into(), "A".into());
        let c = FanCurve::starter("c3".into(), "C".into());
        assert_eq!(new_id(&[], &[]), "c1");
        assert_eq!(new_id(&[a.clone(), c], &[]), "c2");
        assert_eq!(new_id(std::slice::from_ref(&a), &[]), "c2");
        // Named by a channel or a profile, though deleted: skipped.
        let settings = json!({
            "fans": {"dev": {"fans": {"mode": "curve", "curve": "c2"}}},
            "profile_settings": {"Gaming": {"fans": {"dev": {"pump": {"curves": ["c3", "c4"]}}}}}
        });
        assert_eq!(named(&settings), ["c2", "c3", "c4"]);
        assert_eq!(new_id(&[a], &named(&settings)), "c5");
    }

    fn port() -> FanChannel {
        FanChannel::fan("port1", "Port 1", 3)
    }

    #[test]
    fn a_channel_runs_its_shared_curve() {
        let curve = FanCurve {
            sensors: vec!["cpu.temp".into(), "gpu.temp".into()],
            combine: Combine::Average,
            points: vec![[30.0, 25.0], [80.0, 100.0]],
            hysteresis: 3.0,
            ..FanCurve::starter("c1".into(), "Case".into())
        };
        let own = FanConfig {
            mode: FanMode::Curve,
            curve: Some("c1".into()),
            points: Some(vec![[20.0, 50.0], [60.0, 60.0]]),
            label: Some("Top".into()),
            ..Default::default()
        };
        let run = resolve(&own, &port(), std::slice::from_ref(&curve));
        let [line] = &run.lines[..] else { panic!("one curve: {run:?}") };
        assert!(!line.missing);
        assert_eq!((line.id.as_deref(), &line.points), (Some("c1"), &curve.points));
        assert_eq!(run.sensors(), ["cpu.temp", "gpu.temp"]);
        assert_eq!((line.combine, line.hysteresis, run.cfg.label.as_deref()), (Combine::Average, 3.0, Some("Top")));
        // Its own points stay saved, for going back; other modes ignore `curve`.
        assert_eq!(run.cfg.points, [[20.0, 50.0], [60.0, 60.0]]);
        let fixed = FanConfig { mode: FanMode::Fixed, ..own.clone() };
        assert!(resolve(&fixed, &port(), std::slice::from_ref(&curve)).lines.is_empty());
        // A deleted curve: flagged, so the channel falls back.
        let lost = resolve(&own, &port(), &[]);
        assert!(lost.lines[0].missing && lost.sensors().is_empty());
        // A preset is a curve of the channel's own, whatever `curves` says.
        let preset = FanConfig { mode: FanMode::Preset, curves: Some(vec!["c1".into()]), ..own };
        let run = resolve(&preset, &port(), &[curve]);
        assert_eq!((run.lines.len(), run.lines[0].id.as_deref()), (1, None));
        assert_eq!(run.lines[0].points, presets::find(presets::DEFAULT, FanKind::Fan).unwrap().points);
    }

    #[test]
    fn a_preset_runs_on_the_sensors_its_curves_are_drawn_for() {
        let coolant = |s: &str| s == "aio.coolant_temp";
        let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(preset_sensors(&names(&["aio.coolant_temp"]), "test:rec", &coolant), ["cpu.temp"]);
        assert_eq!(preset_sensors(&names(&["aio.coolant_temp"]), "nvml:0", &coolant), ["gpu.temp"]);
        let chosen = names(&["gpu.temp", "aio.coolant_temp", "cpu.temp"]);
        assert_eq!(preset_sensors(&chosen, "test:rec", &coolant), ["gpu.temp", "cpu.temp"]);
        // Through `in_force`: only the preset, and only what runs; the saved sensor stays.
        let saved = FanConfig { mode: FanMode::Preset, sensor: Some("aio.coolant_temp".into()), ..Default::default() };
        let run = in_force(&saved, "test:rec", &port(), &[], &coolant);
        assert_eq!((run.sensors(), run.cfg.sensor.as_str()), (vec!["cpu.temp".to_string()], "aio.coolant_temp"));
        let own = FanConfig { mode: FanMode::Curve, ..saved };
        assert_eq!(in_force(&own, "test:rec", &port(), &[], &coolant).sensors(), ["aio.coolant_temp"]);
    }

    #[test]
    fn a_channel_can_follow_several_curves() {
        let cpu = FanCurve::starter("c1".into(), "CPU".into());
        let gpu = FanCurve { sensors: vec!["gpu.temp".into()], ..FanCurve::starter("c2".into(), "GPU".into()) };
        let both = FanConfig {
            mode: FanMode::Curve,
            curve: Some("c1".into()),
            curves: Some(vec!["c2".into()]),
            ..Default::default()
        };
        let ids = |c: &FanConfig| -> Vec<Option<String>> {
            resolve(c, &port(), &[cpu.clone(), gpu.clone()]).lines.into_iter().map(|l| l.id).collect()
        };
        assert_eq!(ids(&both), [Some("c1".to_string()), Some("c2".to_string())]);
        assert_eq!(resolve(&both, &port(), &[cpu.clone(), gpu.clone()]).sensors(), ["cpu.temp", "gpu.temp"]);
        // Its own curve can be one of them.
        let own = FanConfig { curve: None, sensor: Some("aio.coolant_temp".into()), ..both.clone() };
        assert_eq!(ids(&own), [None, Some("c2".to_string())]);
        // One of them deleted: only that one is missing.
        let lost = resolve(&both, &port(), std::slice::from_ref(&cpu));
        assert_eq!(lost.lines.iter().map(|l| l.missing).collect::<Vec<_>>(), [false, true]);
    }
}
