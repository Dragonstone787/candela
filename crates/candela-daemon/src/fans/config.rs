//! A channel's fan settings: what is saved (`fans.{device}.{channel}` in the
//! configuration), the values in force once the channel's defaults are filled in,
//! and the checks a new setting must pass.

use super::curve::{MAX_POINTS, MIN_POINTS};
use super::presets;
use candela_core::{FanChannel, FanKind, FanSet};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// How Candela runs a channel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FanMode {
    /// Never touched (the default): no command at all.
    #[default]
    Unmanaged,
    /// Handed back to the motherboard or the device's own control.
    Hardware,
    /// One duty, whatever the temperature.
    Fixed,
    /// A built-in curve on a sensor.
    Preset,
    /// The user's curve on a sensor: the channel's own, or a shared one (`curve`).
    Curve,
}

impl FanMode {
    /// Candela sets the speed: neither left alone nor handed back.
    pub fn sets_speed(self) -> bool {
        matches!(self, Self::Fixed | Self::Preset | Self::Curve)
    }
}

/// How a curve combines its sensors.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Combine {
    /// The hottest one drives the curve (the default: the fans cool whichever part
    /// needs it, CPU or graphics card).
    #[default]
    Max,
    /// Their average.
    Average,
}

impl Combine {
    /// One value from the fresh readings (`None` when there is none).
    pub fn apply(self, values: &[f64]) -> Option<f64> {
        if values.is_empty() {
            return None;
        }
        Some(match self {
            Combine::Max => values.iter().copied().fold(f64::NEG_INFINITY, f64::max),
            Combine::Average => values.iter().sum::<f64>() / values.len() as f64,
        })
    }
}

/// What a managed channel is left at when Candela stops managing it (the service
/// stops, the PC signs out or goes to sleep, the device is disabled or paused, or
/// the mode goes back to unmanaged). When the PC shuts down or restarts, a `Duty`
/// exit is not used: the channel keeps the speed it runs at (see
/// `control::power_off_exit`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnExit {
    /// Hand it back to the motherboard or the device.
    Hardware,
    /// Leave it at the last duty.
    Keep,
    /// Set `exit_duty`.
    Duty,
}

/// What the user says is plugged into a channel ("Connected here").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Connected {
    Fan,
    /// A pump: the channel counts as one ([`super::measured::counted`]).
    Pump,
}

/// A channel's settings as saved. Unset fields take defaults that depend on the
/// channel ([`FanConfig::effective`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FanConfig {
    pub mode: FanMode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// What is plugged in, as the user says. Unset: a pump if `label` names one
    /// ([`super::measured::says_pump`]). A header Candela knows to be a pump's stays one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connected: Option<Connected>,
    /// Fixed mode, percent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duty: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    /// A signal name: `cpu.temp`, `sensor:<id>`, ...
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sensor: Option<String>,
    /// More sensors for the same curve (`gpu.temp`, ...), combined with `sensor`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sensors: Option<Vec<String>>,
    /// How the sensors are combined: the hottest (default) or their average.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub combine: Option<Combine>,
    /// Curve mode: follow this shared curve (its id in `fan_curves`) instead of the
    /// channel's own sensors and points, which are kept for going back.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub curve: Option<String>,
    /// Curve mode: more shared curves (their ids) the channel follows as well as
    /// `curve` (or its own curve, without one): each works out its speed by itself,
    /// the highest counts. A field of its own, so that a version of Candela that
    /// doesn't know it still follows the first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub curves: Option<Vec<String>>,
    /// Curve mode: `[input, duty %]` (the input in the sensor's unit, °C for
    /// temperatures), sorted by input.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub points: Option<Vec<[f64; 2]>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub smooth: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hysteresis: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub response_s: Option<f64>,
    /// Speeds the fan never stays at (it hums there): `[from, to]` in percent, rising.
    /// Inside a range it runs at the upper edge ([`super::shape`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skip: Option<Vec<[f64; 2]>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fallback_duty: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_exit: Option<OnExit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit_duty: Option<f64>,
    /// Something set on this channel, here or by a profile, came with a file and nobody
    /// kept it at this PC yet: until then it runs carefully ([`super::unkept`]). Never
    /// taken from a request or another PC's file.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unkept: bool,
    /// What the channel ran before a cooling profile (Quiet, Balanced, Performance) put
    /// it on its preset, for "Custom" to bring back ([`super::cooling`]). Gone once the
    /// user sets its mode or preset again. Never taken from a request; a version of
    /// Candela that doesn't know it leaves it out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before_profile: Option<BeforeProfile>,
}

/// A channel's mode, and its preset, before a cooling profile ([`FanConfig::before_profile`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BeforeProfile {
    pub mode: FanMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
}

/// The fields of [`FanConfig`] a request may set, for rejecting unknown keys in a request.
pub const FIELDS: [&str; 18] = [
    "mode",
    "label",
    "connected",
    "duty",
    "preset",
    "sensor",
    "sensors",
    "combine",
    "curve",
    "curves",
    "points",
    "smooth",
    "hysteresis",
    "response_s",
    "skip",
    "fallback_duty",
    "on_exit",
    "exit_duty",
];

/// The sensor curves use when none is chosen.
pub const DEFAULT_SENSOR: &str = "cpu.temp";
/// Longest label, in characters.
pub const MAX_LABEL: usize = 64;
/// Longest sensor name.
pub const MAX_SENSOR: usize = 128;
/// Most sensors one curve combines.
pub const MAX_SENSORS: usize = 8;
/// Most curves one channel follows, the first included.
pub const MAX_FOLLOWED: usize = 8;
/// Most ranges of speeds one channel skips, and the narrowest, percent.
pub const MAX_SKIPS: usize = 4;
pub const MIN_SKIP: f64 = 1.0;
/// Limits of the tuning values (the hysteresis in the sensor's unit).
pub const MAX_HYSTERESIS: f64 = super::curves::MAX_CURVE_HYSTERESIS;
pub const MAX_RESPONSE_S: f64 = 120.0;
/// Curve inputs: whatever the sensor measures (°C, %, W, ...).
pub const INPUT_RANGE: [f64; 2] = super::curves::INPUT_RANGE;

/// The settings in force for one channel: [`FanConfig`] with every default filled in.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Effective {
    pub mode: FanMode,
    pub label: Option<String>,
    pub connected: Option<Connected>,
    pub duty: f64,
    pub preset: String,
    /// The first sensor (what older settings call the sensor).
    pub sensor: String,
    /// Every sensor the curve follows: `sensor`, then the others, each once.
    pub sensors: Vec<String>,
    pub combine: Combine,
    /// The shared curve it follows in curve mode, if any.
    pub curve: Option<String>,
    /// More shared curves it follows in curve mode, `curve` not among them; the
    /// highest speed counts.
    pub curves: Vec<String>,
    /// The user's curve (or the preset's, until one is set).
    pub points: Vec<[f64; 2]>,
    pub smooth: bool,
    pub hysteresis: f64,
    pub response_s: f64,
    /// Speeds it skips, `[from, to]` in percent, rising and apart.
    pub skip: Vec<[f64; 2]>,
    pub fallback_duty: f64,
    pub on_exit: OnExit,
    pub exit_duty: f64,
}

impl Effective {
    /// The curve that runs: the preset's in preset mode, the user's in curve mode.
    pub fn curve(&self, kind: FanKind) -> &[[f64; 2]] {
        match (self.mode, presets::find(&self.preset, kind)) {
            (FanMode::Preset, Some(p)) => p.points,
            _ => &self.points,
        }
    }

    /// What the channel is left at when Candela stops managing it (`None`: keep the
    /// last duty), never below a pump's floor.
    pub fn exit_set(&self, ch: &FanChannel) -> Option<FanSet> {
        match self.on_exit {
            OnExit::Hardware => Some(FanSet::Hardware),
            OnExit::Keep => None,
            OnExit::Duty => Some(FanSet::Duty(ch.clamp(self.exit_duty as f32))),
        }
    }

    pub fn managed(&self) -> bool {
        self.mode != FanMode::Unmanaged
    }

    pub fn uses_sensor(&self) -> bool {
        matches!(self.mode, FanMode::Preset | FanMode::Curve)
    }
}

impl FanConfig {
    /// The shared curves the channel follows now, the first first (none outside
    /// curve mode, and none for its own curve).
    pub fn followed(&self) -> impl Iterator<Item = &String> {
        let on = self.mode == FanMode::Curve;
        self.curve.iter().chain(self.curves.iter().flatten()).filter(move |_| on)
    }

    /// Whether it follows shared curve `id` now.
    pub fn follows(&self, id: &str) -> bool {
        self.followed().any(|c| c == id)
    }

    /// Follows only shared curve `id`.
    pub fn follow_only(&mut self, id: &str) {
        self.mode = FanMode::Curve;
        self.curve = Some(id.to_string());
        self.curves = None;
    }

    /// Follows shared curve `id` no more: the other curves it follows stay (the next
    /// one becomes the first); with none left the channel is no longer managed.
    pub fn unfollow(&mut self, id: &str) {
        if !self.follows(id) {
            return;
        }
        let mut more = self.curves.take().unwrap_or_default();
        more.retain(|c| c != id);
        if self.curve.as_deref() == Some(id) {
            self.curve = if more.is_empty() { None } else { Some(more.remove(0)) };
            if self.curve.is_none() {
                self.mode = FanMode::Unmanaged;
            }
        }
        self.curves = (!more.is_empty()).then_some(more);
    }
}

impl FanConfig {
    /// Whether Candela sets this channel.
    pub fn managed(&self) -> bool {
        self.mode != FanMode::Unmanaged
    }

    /// Whether it runs one of the cooling profiles' presets (Quiet, Balanced, Performance).
    pub fn on_profile(&self) -> bool {
        self.mode == FanMode::Preset
            && super::cooling::CHOICES.contains(&self.preset.as_deref().unwrap_or(presets::DEFAULT))
    }

    /// What ran before a cooling profile, once this, which ran `was` before, is on one:
    /// what `was` kept already, or `was` itself.
    pub fn kept_before(was: &FanConfig) -> BeforeProfile {
        was.before_profile.clone().unwrap_or_else(|| BeforeProfile { mode: was.mode, preset: was.preset.clone() })
    }

    /// Keeps [`FanConfig::before_profile`] true after a change to the mode or preset
    /// (`patch`) turned `was` into this: on a cooling profile's preset it keeps what ran
    /// before, on anything else the user chose it is gone.
    pub fn note_profile(&mut self, was: &FanConfig, patch: &Map<String, Value>) {
        if !patch.contains_key("mode") && !patch.contains_key("preset") {
            return;
        }
        self.before_profile = self.on_profile().then(|| Self::kept_before(was));
    }

    /// The settings in force on `ch`. Defaults: fixed 50 % (pumps 70 %), the
    /// Balanced preset on `cpu.temp`, a smooth curve with 2 °C hysteresis and a 2 s
    /// response, 100 % when the sensor is lost, and on exit fans back to the
    /// motherboard, pumps and fans nothing would take over at 100 %.
    pub fn effective(&self, ch: &FanChannel) -> Effective {
        let pump = ch.kind == FanKind::Pump;
        let preset = self
            .preset
            .clone()
            .filter(|p| presets::find(p, ch.kind).is_some())
            .unwrap_or_else(|| presets::DEFAULT.to_string());
        let points = self.points.clone().unwrap_or_else(|| {
            presets::find(&preset, ch.kind)
                .map(|p| p.points.to_vec())
                .unwrap_or_default()
        });
        let sensor = self
            .sensor
            .clone()
            .unwrap_or_else(|| DEFAULT_SENSOR.to_string());
        let mut sensors = vec![sensor.clone()];
        for s in self.sensors.iter().flatten() {
            if !sensors.contains(s) {
                sensors.push(s.clone());
            }
        }
        let mut more: Vec<String> = Vec::new();
        for id in self.curves.iter().flatten() {
            if self.curve.as_ref() != Some(id) && !more.contains(id) {
                more.push(id.clone());
            }
        }
        Effective {
            mode: self.mode,
            label: self.label.clone(),
            connected: self.connected,
            duty: self.duty.unwrap_or(if pump { 70.0 } else { 50.0 }),
            preset,
            sensor,
            sensors,
            combine: self.combine.unwrap_or_default(),
            curve: self.curve.clone(),
            curves: more,
            points,
            smooth: self.smooth.unwrap_or(true),
            hysteresis: self.hysteresis.unwrap_or(2.0),
            response_s: self.response_s.unwrap_or(2.0),
            skip: self.skip.clone().unwrap_or_default(),
            fallback_duty: self.fallback_duty.unwrap_or(100.0),
            on_exit: match self.on_exit {
                _ if ch.only_hands_back => OnExit::Hardware,
                // Its driver leaves it at full speed, whatever is set.
                _ if ch.left_at_full => OnExit::Duty,
                // Nothing would take over (a setting from before Candela knew): a
                // speed of its own.
                Some(OnExit::Hardware) | None if !ch.can_hand_back => OnExit::Duty,
                Some(on_exit) => on_exit,
                None if pump => OnExit::Duty,
                None => OnExit::Hardware,
            },
            exit_duty: if ch.left_at_full { 100.0 } else { self.exit_duty.unwrap_or(100.0) },
        }
    }

    /// Tidies the values (trims the label, sorts the points) and checks them against
    /// `ch`. Every duty must be 0-100 %, and on a pump at or above its floor. On a
    /// channel nothing takes over, "hand back" isn't a mode, and as the exit setting
    /// it becomes the default (a speed: settings copied from other fans have it). A
    /// device that always takes the channel back by itself has no other exit setting,
    /// nor has a channel its driver always leaves at full speed: a stored one is
    /// ignored.
    pub fn normalize(mut self, ch: &FanChannel) -> Result<Self, String> {
        if !ch.can_hand_back {
            if self.mode == FanMode::Hardware {
                return Err("mode: nothing takes this channel over when Candela hands it back; give it a speed".into());
            }
            if self.on_exit == Some(OnExit::Hardware) {
                self.on_exit = None;
            }
        }
        if ch.only_hands_back || ch.left_at_full {
            (self.on_exit, self.exit_duty) = (None, None);
        }
        self.label = self
            .label
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty());
        if self
            .label
            .as_ref()
            .is_some_and(|l| l.chars().count() > MAX_LABEL)
        {
            return Err(format!("label: at most {MAX_LABEL} characters"));
        }
        let floor = ch.floor.filter(|_| ch.kind == FanKind::Pump);
        let duty = |name: &str, v: f64| -> Result<(), String> {
            if !v.is_finite() || !(0.0..=100.0).contains(&v) {
                return Err(format!("{name} must be 0 to 100 (%), got {v}"));
            }
            match floor {
                Some(f) if v < f64::from(f) => {
                    Err(format!("{name} {v} % is below the pump's minimum of {f} %"))
                }
                _ => Ok(()),
            }
        };
        if let Some(v) = self.duty {
            duty("duty", v)?;
        }
        if let Some(v) = self.fallback_duty {
            duty("fallback_duty", v)?;
        }
        if let Some(v) = self.exit_duty {
            duty("exit_duty", v)?;
        }
        if let Some(p) = &self.preset
            && presets::find(p, ch.kind).is_none()
        {
            let kind = if ch.kind == FanKind::Pump {
                "pump"
            } else {
                "fan"
            };
            return Err(format!("preset: no {kind} preset {p:?}"));
        }
        if let Some(s) = &self.sensor {
            let s = s.trim();
            if s.is_empty() || s.chars().count() > MAX_SENSOR {
                return Err(format!("sensor: 1 to {MAX_SENSOR} characters"));
            }
            self.sensor = Some(s.to_string());
        }
        if let Some(list) = &mut self.sensors {
            for s in list.iter_mut() {
                *s = s.trim().to_string();
                if s.is_empty() || s.chars().count() > MAX_SENSOR {
                    return Err(format!("sensors: each 1 to {MAX_SENSOR} characters"));
                }
            }
            list.dedup();
            if list.len() + 1 > MAX_SENSORS {
                return Err(format!("sensors: at most {MAX_SENSORS} sensors in all"));
            }
        }
        if let Some(id) = &self.curve {
            let id = id.trim();
            if id.is_empty() || id.chars().count() > super::curves::MAX_NAME {
                return Err("curve: a curve id".into());
            }
            self.curve = Some(id.to_string());
        }
        if let Some(list) = self.curves.take() {
            let mut more: Vec<String> = Vec::new();
            for id in &list {
                let id = id.trim();
                if id.is_empty() || id.chars().count() > super::curves::MAX_NAME {
                    return Err("curves: curve ids".into());
                }
                if self.curve.as_deref() != Some(id) && !more.iter().any(|x| x == id) {
                    more.push(id.to_string());
                }
            }
            if more.len() + 1 > MAX_FOLLOWED {
                return Err(format!("curves: at most {MAX_FOLLOWED} curves in all"));
            }
            self.curves = (!more.is_empty()).then_some(more);
        }
        if let Some(points) = &mut self.points {
            if !(MIN_POINTS..=MAX_POINTS).contains(&points.len()) {
                return Err(format!("points: {MIN_POINTS} to {MAX_POINTS} points"));
            }
            for [t, d] in points.iter() {
                if !t.is_finite() || !(INPUT_RANGE[0]..=INPUT_RANGE[1]).contains(t) {
                    return Err(format!(
                        "points: inputs must be {} to {}, got {t}",
                        INPUT_RANGE[0], INPUT_RANGE[1]
                    ));
                }
                duty("points: a duty", *d)?;
            }
            points.sort_by(|a, b| a[0].total_cmp(&b[0]));
            if points.windows(2).any(|w| w[0][0] == w[1][0]) {
                return Err("points: two points at the same input".into());
            }
        }
        if let Some(list) = self.skip.take() {
            let list = skips(list)?;
            self.skip = (!list.is_empty()).then_some(list);
        }
        if let Some(h) = self.hysteresis
            && (!h.is_finite() || !(0.0..=MAX_HYSTERESIS).contains(&h))
        {
            return Err(format!("hysteresis must be 0 to {MAX_HYSTERESIS}"));
        }
        if let Some(r) = self.response_s
            && (!r.is_finite() || !(0.0..=MAX_RESPONSE_S).contains(&r))
        {
            return Err(format!("response_s must be 0 to {MAX_RESPONSE_S} (s)"));
        }
        Ok(self)
    }

    /// Whether the user says a pump is plugged in ([`super::measured::says_pump`]).
    pub fn says_pump(&self) -> bool {
        super::measured::says_pump(self.label.as_deref(), self.connected)
    }

    /// This configuration with `patch` merged in: present keys replace values,
    /// `null` restores a default. Unknown keys are refused.
    pub fn patched(&self, patch: &Map<String, Value>) -> Result<Self, String> {
        if let Some(key) = patch.keys().find(|k| !FIELDS.contains(&k.as_str())) {
            return Err(format!("unknown field {key:?}"));
        }
        // Each field on its own first, so an error names it.
        for (key, v) in patch.iter().filter(|(_, v)| !v.is_null()) {
            let one = Value::Object(Map::from_iter([(key.clone(), v.clone())]));
            serde_json::from_value::<FanConfig>(one).map_err(|e| format!("{key}: {e}"))?;
        }
        let mut value = serde_json::to_value(self).map_err(|e| e.to_string())?;
        if let Value::Object(fields) = &mut value {
            for (key, v) in patch {
                if v.is_null() {
                    fields.remove(key);
                } else {
                    fields.insert(key.clone(), v.clone());
                }
            }
        }
        serde_json::from_value(value).map_err(|e| e.to_string())
    }
}

/// The ranges to skip, tidied: rising, those that touch joined.
fn skips(mut list: Vec<[f64; 2]>) -> Result<Vec<[f64; 2]>, String> {
    if let Some([a, b]) = list.iter().find(|[a, b]| !(*a >= 0.0 && *b <= 100.0 && b - a >= MIN_SKIP)) {
        return Err(format!("skip: each a range [from, to] in 0 to 100 (%), at least {MIN_SKIP} wide, got [{a}, {b}]"));
    }
    list.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let mut out: Vec<[f64; 2]> = Vec::new();
    for [a, b] in list {
        match out.last_mut().filter(|last| a <= last[1]) {
            Some(last) => last[1] = last[1].max(b),
            None => out.push([a, b]),
        }
    }
    if out.len() > MAX_SKIPS {
        return Err(format!("skip: at most {MAX_SKIPS} ranges"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// What ran before a cooling profile is a field of its own, read back as saved; a
    /// version of Candela that doesn't know a field reads past it, as this one does.
    #[test]
    fn what_ran_before_a_cooling_profile_is_saved_and_a_field_unknown_is_read_past() {
        let saved = json!({ "mode": "preset", "preset": "quiet", "before_profile": { "mode": "curve" }, "from_later": { "x": 1 } });
        let c: FanConfig = serde_json::from_value(saved).unwrap();
        assert_eq!(c.before_profile, Some(BeforeProfile { mode: FanMode::Curve, preset: None }));
        assert_eq!(serde_json::to_value(&c).unwrap()["before_profile"], json!({ "mode": "curve" }));
        assert!(FanConfig::default().patched(&json!({ "before_profile": null }).as_object().unwrap().clone()).is_err(), "not from a request");
    }

    fn fan() -> FanChannel {
        FanChannel::fan("port1", "Port 1", 3).with_min_duty(10.0)
    }

    fn pump() -> FanChannel {
        FanChannel::pump("pump", "Pump", 50.0)
    }

    fn patch(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn a_channel_can_follow_several_curves() {
        let c = FanConfig::default()
            .patched(&patch(json!({ "mode": "curve", "curve": "c1", "curves": [" c2 ", "c1", "c2", "c3"] })))
            .unwrap()
            .normalize(&fan())
            .unwrap();
        assert_eq!(c.curves.as_deref(), Some(&["c2".to_string(), "c3".to_string()][..]), "each once, the first not again");
        assert_eq!(c.followed().collect::<Vec<_>>(), ["c1", "c2", "c3"]);
        assert_eq!(c.effective(&fan()).curves, ["c2", "c3"]);
        // Nothing left of the list: as if it had never been there.
        let one = c.patched(&patch(json!({ "curves": ["c1"] }))).unwrap().normalize(&fan()).unwrap();
        assert_eq!(serde_json::to_value(&one).unwrap(), json!({ "mode": "curve", "curve": "c1" }));
        // Another mode follows none of them, and keeps them for going back.
        let fixed = c.patched(&patch(json!({ "mode": "fixed" }))).unwrap();
        assert_eq!((fixed.followed().count(), fixed.curves.is_some()), (0, true));
        let many: Vec<String> = (0..9).map(|i| format!("c{i}")).collect();
        let e = c.patched(&patch(json!({ "curves": many }))).unwrap().normalize(&fan()).unwrap_err();
        assert!(e.contains("at most 8 curves"), "{e}");
        assert!(c.patched(&patch(json!({ "curves": "c2" }))).unwrap_err().contains("curves"));

        // One curve less: the others stay, the next one becomes the first.
        let mut left = c.clone();
        left.unfollow("c1");
        assert_eq!((left.curve.as_deref(), left.curves.clone()), (Some("c2"), Some(vec!["c3".to_string()])));
        left.unfollow("c3");
        assert_eq!((left.curve.as_deref(), left.curves.clone(), left.mode), (Some("c2"), None, FanMode::Curve));
        left.unfollow("c9");
        assert_eq!(left.mode, FanMode::Curve);
        // The last one: let go.
        left.unfollow("c2");
        assert_eq!((left.curve.clone(), left.mode), (None, FanMode::Unmanaged));
        // Its own curve and a shared one: its own stays.
        let mut own = FanConfig { mode: FanMode::Curve, curves: Some(vec!["c2".into()]), ..Default::default() };
        own.unfollow("c2");
        assert_eq!((own.mode, own.curves), (FanMode::Curve, None));
    }

    #[test]
    fn speeds_to_skip_are_tidied() {
        let set = |v: Value| FanConfig::default().patched(&patch(json!({ "skip": v }))).and_then(|c| c.normalize(&fan()));
        assert_eq!(set(json!([[60, 70], [30, 40], [38, 45.5]])).unwrap().skip, Some(vec![[30.0, 45.5], [60.0, 70.0]]));
        assert_eq!(set(json!([[30, 40], [40, 50]])).unwrap().skip, Some(vec![[30.0, 50.0]]), "those that touch are one");
        assert_eq!(set(json!([])).unwrap().skip, None);
        assert_eq!(set(json!(null)).unwrap().effective(&fan()).skip, Vec::<[f64; 2]>::new());
        for bad in [json!([[40, 30]]), json!([[30, 30.5]]), json!([[-1, 30]]), json!([[90, 101]]), json!([[30]]), json!([30, 40])] {
            let e = set(bad.clone()).unwrap_err();
            assert!(e.starts_with("skip"), "{bad}: {e}");
        }
        let five: Vec<[f64; 2]> = (0..5).map(|i| [f64::from(i) * 10.0, f64::from(i) * 10.0 + 5.0]).collect();
        assert!(set(json!(five)).unwrap_err().contains("at most 4"));
    }

    /// What a version of Candela from before several curves makes of the setting: the
    /// first curve, as it ignores fields it doesn't know.
    #[test]
    fn an_older_version_follows_the_first_curve() {
        #[derive(Deserialize)]
        struct Older {
            mode: FanMode,
            curve: Option<String>,
        }
        let c = FanConfig { mode: FanMode::Curve, curve: Some("c1".into()), curves: Some(vec!["c2".into()]), ..Default::default() };
        let old: Older = serde_json::from_value(serde_json::to_value(&c).unwrap()).unwrap();
        assert_eq!((old.mode, old.curve.as_deref()), (FanMode::Curve, Some("c1")));
    }

    #[test]
    fn a_curve_can_follow_several_sensors() {
        let c = FanConfig {
            sensor: Some("cpu.temp".into()),
            sensors: Some(vec!["gpu.temp".into(), "cpu.temp".into()]),
            ..Default::default()
        };
        let e = c.effective(&fan());
        assert_eq!(e.sensors, ["cpu.temp", "gpu.temp"], "each once, the first first");
        assert_eq!(e.combine, Combine::Max);
        assert_eq!(Combine::Max.apply(&[61.0, 74.5]), Some(74.5));
        assert_eq!(Combine::Average.apply(&[60.0, 70.0]), Some(65.0));
        assert_eq!(Combine::Max.apply(&[]), None);
        let p = c.patched(&patch(json!({ "combine": "average", "sensors": [" gpu.temp ", "wireview.temp_max"] }))).unwrap();
        let p = p.normalize(&fan()).unwrap();
        assert_eq!(p.sensors.as_deref(), Some(&["gpu.temp".to_string(), "wireview.temp_max".to_string()][..]));
        assert_eq!(p.effective(&fan()).combine, Combine::Average);
        let many = FanConfig { sensors: Some((0..8).map(|i| format!("s{i}")).collect()), ..Default::default() };
        assert!(many.normalize(&fan()).unwrap_err().contains("at most"));
        assert!(c.patched(&patch(json!({ "combine": "sum" }))).is_err());
    }

    /// The website's curve limits (`web/js/lib/fans.js`) are the service's, for a
    /// channel's own curve and a shared one alike.
    #[test]
    fn the_website_has_the_curve_limits() {
        use super::super::curve::{MAX_POINTS, MIN_POINTS};
        let js = include_str!("../../../../web/js/lib/fans.js");
        let limits = [
            ("response_s", MAX_RESPONSE_S.to_string()),
            ("hysteresis", MAX_HYSTERESIS.to_string()),
            ("min_points", MIN_POINTS.to_string()),
            ("max_points", MAX_POINTS.to_string()),
            ("sensors", MAX_SENSORS.to_string()),
            ("curves", MAX_FOLLOWED.to_string()),
            ("skips", MAX_SKIPS.to_string()),
            ("skip_width", MIN_SKIP.to_string()),
        ];
        for (name, v) in limits {
            assert!(
                js.contains(&format!("  {name}: {v},")),
                "CURVE_LIMITS.{name} should be {v}"
            );
        }
    }

    /// A device that takes its channel back by itself can't leave it at a speed: that
    /// is said nowhere, whatever settings from another fan claim.
    #[test]
    fn a_channel_that_only_goes_back_has_one_exit_setting() {
        for ch in [FanChannel::pump("p", "Pump", 50.0), FanChannel::fan("f", "Fans", 3)] {
            let ch = ch.always_handed_back();
            for on_exit in [None, Some(OnExit::Keep), Some(OnExit::Duty), Some(OnExit::Hardware)] {
                let c = FanConfig { mode: FanMode::Fixed, on_exit, exit_duty: Some(70.0), ..Default::default() };
                assert_eq!(c.effective(&ch).exit_set(&ch), Some(FanSet::Hardware), "{on_exit:?}");
                let saved = c.normalize(&ch).unwrap();
                assert_eq!((saved.on_exit, saved.exit_duty), (None, None));
            }
        }
    }

    /// A pump its driver always leaves at full speed (Corsair's older Asetek coolers):
    /// full speed is its exit setting, whatever is stored, and a stored one is ignored,
    /// not refused, even below the pump's floor.
    #[test]
    fn a_channel_always_left_at_full_speed_has_full_speed_as_its_exit_setting() {
        let ch = FanChannel::pump("pump", "Pump", 50.0).without_hand_back().always_left_at_full();
        let stored = [
            (None, None),
            (Some(OnExit::Keep), None),
            (Some(OnExit::Duty), Some(50.0)),
            (Some(OnExit::Duty), Some(10.0)),
        ];
        for (on_exit, exit_duty) in stored {
            let c = FanConfig { mode: FanMode::Fixed, duty: Some(60.0), on_exit, exit_duty, ..Default::default() };
            assert_eq!(c.effective(&ch).exit_set(&ch), Some(FanSet::Duty(100.0)), "{on_exit:?} {exit_duty:?}");
            let saved = c.normalize(&ch).unwrap();
            assert_eq!((saved.on_exit, saved.exit_duty), (None, None));
        }
    }

    /// The Commander Pro keeps the last duty and the wireless SL-INF stops being
    /// refreshed: nothing takes their fans over, so they get a speed when Candela
    /// stops, and "hand back" is no mode there.
    #[test]
    fn fans_nothing_takes_over_get_a_speed_on_exit() {
        let pro = fan().without_hand_back();
        let e = FanConfig::default().effective(&pro);
        assert_eq!((e.on_exit, e.exit_duty), (OnExit::Duty, 100.0));
        assert_eq!(e.exit_set(&pro), Some(FanSet::Duty(100.0)));
        // A setting from before, or one copied from another fan.
        let copied = FanConfig {
            on_exit: Some(OnExit::Hardware),
            exit_duty: Some(60.0),
            ..Default::default()
        };
        assert_eq!(
            copied.effective(&pro).exit_set(&pro),
            Some(FanSet::Duty(60.0))
        );
        let saved = copied.normalize(&pro).unwrap();
        assert_eq!(saved.on_exit, None);
        assert_eq!(saved.effective(&pro).on_exit, OnExit::Duty);
        let keep = FanConfig {
            on_exit: Some(OnExit::Keep),
            ..Default::default()
        };
        assert_eq!(
            keep.effective(&pro).exit_set(&pro),
            None,
            "keeping the speed is the user's choice"
        );
        let hardware = FanConfig {
            mode: FanMode::Hardware,
            ..Default::default()
        };
        assert!(
            hardware
                .clone()
                .normalize(&pro)
                .unwrap_err()
                .contains("hands it back")
        );
        assert!(hardware.normalize(&fan()).is_ok());
    }

    #[test]
    fn defaults_depend_on_the_channel() {
        let c = FanConfig::default();
        let f = c.effective(&fan());
        assert_eq!(f.mode, FanMode::Unmanaged);
        assert!(!f.managed());
        assert_eq!(
            (f.duty, f.preset.as_str(), f.sensor.as_str()),
            (50.0, "balanced", "cpu.temp")
        );
        assert_eq!(
            (f.smooth, f.hysteresis, f.response_s, f.fallback_duty),
            (true, 2.0, 2.0, 100.0)
        );
        assert_eq!(f.on_exit, OnExit::Hardware);
        assert_eq!(
            f.points,
            presets::find("balanced", FanKind::Fan).unwrap().points
        );
        assert_eq!(f.exit_set(&fan()), Some(FanSet::Hardware));
        let p = c.effective(&pump());
        assert_eq!(
            (p.duty, p.on_exit, p.exit_duty),
            (70.0, OnExit::Duty, 100.0)
        );
        assert_eq!(p.exit_set(&pump()), Some(FanSet::Duty(100.0)));
        assert_eq!(
            p.points,
            presets::find("balanced", FanKind::Pump).unwrap().points
        );
        // Keep leaves it; an exit duty never goes below the floor.
        let keep = FanConfig {
            on_exit: Some(OnExit::Keep),
            ..c.clone()
        };
        assert_eq!(keep.effective(&pump()).exit_set(&pump()), None);
        let low = Effective {
            exit_duty: 20.0,
            ..p
        };
        assert_eq!(low.exit_set(&pump()), Some(FanSet::Duty(50.0)));
    }

    #[test]
    fn the_preset_decides_the_curve_in_preset_mode() {
        let c = FanConfig {
            mode: FanMode::Preset,
            preset: Some("quiet".into()),
            points: Some(vec![[20.0, 100.0], [30.0, 100.0]]),
            ..Default::default()
        };
        let e = c.effective(&fan());
        assert_eq!(
            e.curve(FanKind::Fan),
            presets::find("quiet", FanKind::Fan).unwrap().points
        );
        let curve = FanConfig {
            mode: FanMode::Curve,
            ..c
        };
        assert_eq!(
            curve.effective(&fan()).curve(FanKind::Fan),
            &[[20.0, 100.0], [30.0, 100.0]]
        );
    }

    #[test]
    fn checks_refuse_bad_values_and_pumps_below_the_floor() {
        let ok = |c: FanConfig, ch: &FanChannel| c.normalize(ch).unwrap();
        let bad = |c: FanConfig, ch: &FanChannel| c.normalize(ch).unwrap_err();
        let base = FanConfig::default();
        // A fan may be asked for less than its minimum (it runs at the minimum).
        ok(
            FanConfig {
                duty: Some(0.0),
                ..base.clone()
            },
            &fan(),
        );
        assert!(
            bad(
                FanConfig {
                    duty: Some(101.0),
                    ..base.clone()
                },
                &fan()
            )
            .contains("0 to 100")
        );
        assert!(
            bad(
                FanConfig {
                    duty: Some(f64::NAN),
                    ..base.clone()
                },
                &fan()
            )
            .contains("duty")
        );
        for field in ["duty", "fallback_duty", "exit_duty"] {
            let mut c = base.clone();
            match field {
                "duty" => c.duty = Some(30.0),
                "fallback_duty" => c.fallback_duty = Some(30.0),
                _ => c.exit_duty = Some(30.0),
            }
            let e = bad(c, &pump());
            assert!(e.contains(field) && e.contains("minimum of 50"), "{e}");
        }
        let low_curve = FanConfig {
            points: Some(vec![[30.0, 40.0], [80.0, 100.0]]),
            ..base.clone()
        };
        assert!(bad(low_curve.clone(), &pump()).contains("minimum"));
        ok(low_curve, &fan());
        assert!(
            bad(
                FanConfig {
                    preset: Some("turbo".into()),
                    ..base.clone()
                },
                &fan()
            )
            .contains("turbo")
        );
        assert!(
            bad(
                FanConfig {
                    points: Some(vec![[30.0, 40.0]]),
                    ..base.clone()
                },
                &fan()
            )
            .contains("2 to 8")
        );
        assert!(
            bad(
                FanConfig {
                    points: Some(vec![[30.0, 40.0]; 9]),
                    ..base.clone()
                },
                &fan()
            )
            .contains("2 to 8")
        );
        assert!(
            bad(
                FanConfig {
                    points: Some(vec![[30.0, 40.0], [30.0, 50.0]]),
                    ..base.clone()
                },
                &fan()
            )
            .contains("same")
        );
        assert!(
            bad(
                FanConfig {
                    points: Some(vec![[1e9, 40.0], [30.0, 50.0]]),
                    ..base.clone()
                },
                &fan()
            )
            .contains("inputs")
        );
        // Not only temperatures: a curve on a power draw in watts.
        ok(
            FanConfig {
                points: Some(vec![[100.0, 30.0], [450.0, 100.0]]),
                ..base.clone()
            },
            &fan(),
        );
        assert!(
            bad(
                FanConfig {
                    hysteresis: Some(-1.0),
                    ..base.clone()
                },
                &fan()
            )
            .contains("hysteresis")
        );
        assert!(
            bad(
                FanConfig {
                    response_s: Some(1000.0),
                    ..base.clone()
                },
                &fan()
            )
            .contains("response_s")
        );
        assert!(
            bad(
                FanConfig {
                    sensor: Some("  ".into()),
                    ..base.clone()
                },
                &fan()
            )
            .contains("sensor")
        );
        assert!(
            bad(
                FanConfig {
                    label: Some("x".repeat(65)),
                    ..base.clone()
                },
                &fan()
            )
            .contains("label")
        );
        // Tidied: points sorted, the label trimmed (empty means none).
        let tidy = ok(
            FanConfig {
                points: Some(vec![[80.0, 100.0], [30.0, 20.0]]),
                label: Some("  Front intake ".into()),
                ..base.clone()
            },
            &fan(),
        );
        assert_eq!(tidy.points, Some(vec![[30.0, 20.0], [80.0, 100.0]]));
        assert_eq!(tidy.label.as_deref(), Some("Front intake"));
        assert_eq!(
            ok(
                FanConfig {
                    label: Some(" ".into()),
                    ..base
                },
                &fan()
            )
            .label,
            None
        );
    }

    #[test]
    fn patches_merge_and_null_restores_defaults() {
        let c = FanConfig::default()
            .patched(&patch(
                json!({"mode": "fixed", "duty": 40, "label": "Rear"}),
            ))
            .unwrap();
        assert_eq!(
            (c.mode, c.duty, c.label.as_deref()),
            (FanMode::Fixed, Some(40.0), Some("Rear"))
        );
        let c = c
            .patched(&patch(json!({"mode": "preset", "preset": "quiet"})))
            .unwrap();
        assert_eq!(c.duty, Some(40.0), "kept");
        let c = c.patched(&patch(json!({"duty": null}))).unwrap();
        assert_eq!(c.duty, None);
        assert!(
            c.patched(&patch(json!({"speed": 3})))
                .unwrap_err()
                .contains("speed")
        );
        assert!(c.patched(&patch(json!({"mode": "turbo"}))).is_err());
        assert!(c.patched(&patch(json!({"duty": "high"}))).is_err());
        // An effective config can be sent back as it is.
        let e = serde_json::to_value(c.effective(&fan())).unwrap();
        let back = c.patched(e.as_object().unwrap()).unwrap();
        assert_eq!(back.effective(&fan()), c.effective(&fan()));
        // Saved compactly: unset fields are left out.
        assert_eq!(
            serde_json::to_value(FanConfig::default()).unwrap(),
            json!({"mode": "unmanaged"})
        );
    }
}
