//! Fan settings that came with a file (a whole setup's or a profile's) and nobody kept at
//! this PC yet. What is quiet and cool in the PC the file is from may leave this one's
//! processor fan or pump too slow, and an import puts everything on at once, with nobody
//! asked about each fan. So such a channel is marked ([`FanConfig::unkept`]), and until the
//! user keeps the settings here ([`keep`], one press on the Cooling page) it follows them,
//! but in doubt faster ([`careful`]):
//!
//! - never slower than the built-in Balanced curve on the processor's temperature, and at
//!   full speed without that temperature;
//! - a lost sensor means full speed, and Candela leaves it at the exit setting it has by
//!   default (its own control, or full speed where nothing takes over), whatever the file
//!   says;
//! - a graphics card's fan stays with the card.
//!
//! The critical-temperature override's settings are marked the same way when they are less
//! careful than the defaults: then the more careful of the two counts, level by level
//! ([`FanSafety::in_force`]).
//!
//! What this PC has already isn't marked: each channel's own settings and what each profile
//! sets on it are compared with this PC's, with the shared curves and calculated sensors
//! they follow ([`mark`]). The mark is this PC's alone: a file's says nothing, except that
//! of a backup of this PC.

use super::config::{Effective, FanConfig, FanMode};
use super::curves::{Line, Running};
use super::measured::names_a_pump;
use super::{FanCurve, FanSafety, Key, PutError, present_channels, tick};
use crate::calculated::CalcSensor;
use crate::config::Config;
use crate::state::{AppState, lock};
use candela_core::FanChannel;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// `run` as a channel with settings nobody kept here runs it.
pub(super) fn careful(run: &mut Running, device: &str, ch: &FanChannel) {
    if candela_gpu::fans::is_gpu_id(device) {
        run.cfg.mode = FanMode::Unmanaged;
        run.lines.clear();
        return;
    }
    let default = FanConfig { mode: FanMode::Preset, ..Default::default() }.effective(ch);
    let Effective { fallback_duty, on_exit, exit_duty, .. } = default;
    (run.cfg.fallback_duty, run.cfg.on_exit, run.cfg.exit_duty) = (fallback_duty, on_exit, exit_duty);
    if !run.cfg.mode.sets_speed() {
        return;
    }
    let balanced = Line { guard: true, ..Line::own(&default, ch.kind) };
    if run.cfg.mode == FanMode::Fixed {
        // Its speed as a curve that never changes, so that the other can lead.
        run.cfg.mode = FanMode::Curve;
        let points = vec![[0.0, run.cfg.duty], [100.0, run.cfg.duty]];
        run.lines = vec![Line { points, ..balanced.clone() }];
    }
    run.lines.push(balanced);
}

impl FanSafety {
    /// These settings as they run: ones from a file nobody kept here never let a part get
    /// hotter than the defaults do.
    pub fn in_force(&self) -> Self {
        if !self.unkept {
            return self.clone();
        }
        let d = Self::default();
        Self {
            enabled: true,
            cpu_critical: self.cpu_critical.min(d.cpu_critical),
            gpu_critical: self.gpu_critical.min(d.gpu_critical),
            coolant_critical: self.coolant_critical.min(d.coolant_critical),
            hysteresis: self.hysteresis.max(d.hysteresis),
            game_cpu_temp: self.game_cpu_temp.max(d.game_cpu_temp),
            unkept: true,
        }
    }
}

/// Marks what `new` sets on the fans that none of `known` has: this PC's settings before a
/// file came in, and a backup of this PC itself. (What is marked in one of those isn't known
/// either.) A channel that had a pump here keeps it, by its name or "Connected here": its
/// alarm goes by that.
pub fn mark(new: &mut Config, known: &[&Config]) {
    for here in known {
        for (device, channels) in &here.fans {
            for (channel, c) in channels.iter().filter(|(_, c)| c.says_pump()) {
                let pump = c.label.as_deref().filter(|l| names_a_pump(l));
                let c = new.fans.entry(device.clone()).or_default().entry(channel.clone()).or_default();
                match pump {
                    Some(pump) if c.connected.is_none() && !c.label.as_deref().is_some_and(names_a_pump) => {
                        c.label = Some(pump.to_string());
                    }
                    _ if !c.says_pump() => c.connected = Some(super::config::Connected::Pump),
                    _ => {}
                }
            }
        }
    }
    let kept: Vec<BTreeMap<Key, Vec<Value>>> = known
        .iter()
        .map(|c| {
            let mut all = set_on_fans(c);
            all.retain(|(d, ch), _| !c.fans.get(d).and_then(|m| m.get(ch)).is_some_and(|f| f.unkept));
            all
        })
        .collect();
    let unkept: BTreeSet<Key> = set_on_fans(new)
        .into_iter()
        .filter(|(key, set)| !set.iter().all(|v| kept.iter().any(|k| k.get(key).is_some_and(|l| l.contains(v)))))
        .map(|(key, _)| key)
        .collect();
    new.fans.values_mut().flat_map(BTreeMap::values_mut).for_each(|c| c.unkept = false);
    for (device, channel) in unkept {
        new.fans.entry(device).or_default().entry(channel).or_default().unkept = true;
    }
    let s = &mut new.fan_safety;
    s.unkept = false;
    let marked = FanSafety { unkept: true, ..s.clone() };
    s.unkept = marked.in_force() != marked && !known.iter().any(|c| c.fan_safety == *s);
}

/// What `cfg` sets on each channel: its own settings and what each profile sets on it,
/// without names, and with what they follow in place of the ids.
fn set_on_fans(cfg: &Config) -> BTreeMap<Key, Vec<Value>> {
    let mut out: BTreeMap<Key, Vec<Value>> = BTreeMap::new();
    let mut add = |device: &str, channel: &str, mut fields: Map<String, Value>| {
        fields.remove("label");
        fields.remove("unkept");
        let follows = follows(&fields, &cfg.fan_curves, &cfg.calculated_sensors);
        fields.remove("curve");
        fields.remove("curves");
        if !fields.is_empty() {
            let set = json!({ "set": fields, "follows": follows });
            out.entry((device.to_string(), channel.to_string())).or_default().push(set);
        }
    };
    for (device, channels) in &cfg.fans {
        for (channel, c) in channels {
            // (One Candela leaves alone and that has nothing else set isn't worth a word.)
            let plain = FanConfig { label: None, unkept: false, ..c.clone() } == FanConfig::default();
            if !plain && let Ok(Value::Object(fields)) = serde_json::to_value(c) {
                add(device, channel, fields);
            }
        }
    }
    for profile in cfg.profile_settings.values() {
        for (device, channels) in &profile.fans {
            for (channel, fields) in channels {
                add(device, channel, fields.clone());
            }
        }
    }
    out
}

/// The shared curves `fields` name, as they are (`null` for one that isn't there), and the
/// calculated sensors behind all they follow.
fn follows(fields: &Map<String, Value>, curves: &[FanCurve], calculated: &[CalcSensor]) -> Vec<Value> {
    let one = |v: Option<&Value>| v.and_then(Value::as_str).map(str::to_string);
    let list = |v: Option<&Value>| -> Vec<String> {
        v.and_then(Value::as_array).into_iter().flatten().filter_map(|x| one(Some(x))).collect()
    };
    let mut sensors: Vec<String> = one(fields.get("sensor")).into_iter().chain(list(fields.get("sensors"))).collect();
    let mut out = Vec::new();
    for id in one(fields.get("curve")).into_iter().chain(list(fields.get("curves"))) {
        let curve = curves.iter().find(|c| c.id == id);
        sensors.extend(curve.into_iter().flat_map(|c| c.sensors.clone()));
        out.push(curve.map_or(Value::Null, |c| {
            json!(FanCurve { id: String::new(), name: String::new(), ..c.clone() })
        }));
    }
    // (A calculated sensor may follow others.)
    let mut i = 0;
    while let Some(signal) = sensors.get(i).cloned() {
        i += 1;
        if sensors[..i - 1].contains(&signal) {
            continue;
        }
        if let Some(d) = calculated.iter().find(|d| d.signal() == signal) {
            sensors.extend(d.inputs.iter().cloned());
            let mut d = json!(d);
            d["name"] = Value::Null;
            out.push(d);
        }
    }
    out
}

/// Whether anything of `cfg`'s fans waits to be kept here.
pub fn any(cfg: &Config) -> bool {
    cfg.fan_safety.unkept || cfg.fans.values().flat_map(BTreeMap::values).any(|c| c.unkept)
}

/// `POST /api/fans/imported/keep`: the user keeps the fan settings a file brought as they
/// are, for the channels there now (the others have to be seen first). They count in full
/// from the next tick, which this runs. Blocking.
pub fn keep(state: &AppState) -> Result<Value, PutError> {
    let present = present_channels(state);
    let (channels, safety) = {
        let mut cfg = lock(&state.config);
        let safety = std::mem::take(&mut cfg.fan_safety.unkept);
        let mut channels = 0;
        for (device, m) in &mut cfg.fans {
            for (channel, c) in m.iter_mut() {
                if c.unkept && present.contains(&(device.clone(), channel.clone())) {
                    c.unkept = false;
                    channels += 1;
                }
            }
        }
        (channels, safety)
    };
    state.save_config();
    tick(state);
    tracing::info!("fans: imported settings kept for {channels} channel(s){}", if safety { " and the safety" } else { "" });
    Ok(json!({ "ok": true, "channels": channels, "safety": safety }))
}
