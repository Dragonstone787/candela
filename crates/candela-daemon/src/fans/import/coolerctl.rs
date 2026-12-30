//! CoolerControl's `/etc/coolercontrol/config.toml` (description 3.2, 4.6):
//! `[devices]` names each device uid, `[device-settings.<uid>]` gives each
//! channel a profile or a fixed speed, `[[profiles]]` are the curves (graph,
//! fixed, mix, overlay, or the device's own control), `[[functions]]` the
//! tuning a profile runs through (hysteresis, delays, step limits).

use super::super::config::Combine;
use super::plan::{self, Input, Line, Offer, Outcome, Ref, Shape, Skip, Translated, fmt};
use super::points::{self, Pt};
use std::collections::BTreeMap;
use toml::{Table, Value};

/// A channel's setting.
#[derive(Clone, Debug, PartialEq)]
pub enum Setting {
    Profile(String),
    Fixed(f64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub uid: String,
    pub name: String,
    pub p_type: String,
    pub function: String,
    pub speed_fixed: Option<f64>,
    /// `speed_profile`; the error when a pair doesn't read.
    pub points: Result<Vec<Pt>, String>,
    /// `(device uid, temperature channel)`.
    pub temp: Option<(String, String)>,
    pub members: Vec<String>,
    pub mix: String,
    /// `offset_profile`: `[duty, offset]`.
    pub offsets: Vec<Pt>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Function {
    pub uid: String,
    pub name: String,
    pub f_type: String,
    pub values: Table,
}

/// A configuration read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CcFile {
    /// Device uid → name.
    pub devices: BTreeMap<String, String>,
    /// `(device uid, channel, setting)`, in the file's order of devices.
    pub settings: Vec<(String, String, Setting)>,
    pub profiles: Vec<Profile>,
    pub functions: Vec<Function>,
}

impl CcFile {
    fn profile(&self, uid: &str) -> Option<&Profile> {
        self.profiles.iter().find(|p| p.uid == uid)
    }

    fn function(&self, uid: &str) -> Option<&Function> {
        self.functions.iter().find(|f| f.uid == uid)
    }

    fn device(&self, uid: &str) -> String {
        self.devices.get(uid).cloned().unwrap_or_else(|| uid.chars().take(12).collect())
    }
}

/// A number; integers where a float is meant occur (3.2).
fn num(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Integer(i) => Some(*i as f64),
        Value::Float(f) if f.is_finite() => Some(*f),
        _ => None,
    }
}

fn text(t: &Table, key: &str) -> Option<String> {
    t.get(key).and_then(Value::as_str).map(str::to_string)
}

fn pairs(v: Option<&Value>) -> Result<Vec<Pt>, String> {
    let Some(v) = v else {
        return Ok(Vec::new());
    };
    let a = v.as_array().ok_or("a list of points that isn’t a list")?;
    a.iter()
        .map(|p| {
            let p = p.as_array().filter(|p| p.len() == 2).ok_or("a point that isn’t two numbers")?;
            Ok([num(p.first()).ok_or("a point that isn’t a number")?, num(p.get(1)).ok_or("a point that isn’t a number")?])
        })
        .collect()
}

/// Reads the file; refuses one whose `profiles` or `device-settings` aren't
/// as described (5.5).
pub fn parse(bytes: &[u8]) -> Result<CcFile, String> {
    let text_all = std::str::from_utf8(bytes).map_err(|_| "not UTF-8 text")?;
    let root: Table = text_all.parse().map_err(|e: toml::de::Error| format!("not TOML: {}", e.message()))?;
    let mut f = CcFile::default();
    if !root.contains_key("profiles") && !root.contains_key("device-settings") {
        return Err("no profiles and no device settings: not CoolerControl’s configuration".into());
    }
    if let Some(d) = root.get("devices") {
        for (uid, name) in d.as_table().ok_or("devices isn’t a table")? {
            if let Some(n) = name.as_str() {
                f.devices.insert(uid.clone(), n.to_string());
            }
        }
    }
    if let Some(ds) = root.get("device-settings") {
        for (uid, chans) in ds.as_table().ok_or("device-settings isn’t a table")? {
            let chans = chans.as_table().ok_or("a device’s settings aren’t a table")?;
            for (ch, s) in chans {
                let Some(s) = s.as_table() else {
                    continue;
                };
                // Both: the fixed speed wins, as in CoolerControl itself.
                let setting = match (num(s.get("speed_fixed")), text(s, "profile_uid")) {
                    (Some(d), _) => Setting::Fixed(d),
                    (None, Some(p)) => Setting::Profile(p),
                    // Lighting, screens: not fan settings.
                    (None, None) => continue,
                };
                f.settings.push((uid.clone(), ch.clone(), setting));
            }
        }
    }
    if let Some(ps) = root.get("profiles") {
        for p in ps.as_array().ok_or("profiles isn’t a list of tables")? {
            let p = p.as_table().ok_or("a profile isn’t a table")?;
            let temp = p.get("temp_source").and_then(Value::as_table).and_then(|t| Some((text(t, "device_uid")?, text(t, "temp_name")?)));
            f.profiles.push(Profile {
                uid: text(p, "uid").unwrap_or_default(),
                name: text(p, "name").unwrap_or_default(),
                p_type: text(p, "p_type").unwrap_or_default(),
                function: text(p, "function_uid").or_else(|| text(p, "function")).unwrap_or_else(|| "0".into()),
                speed_fixed: num(p.get("speed_fixed")),
                points: pairs(p.get("speed_profile")),
                temp,
                members: p
                    .get("member_profile_uids")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|m| m.as_str().map(str::to_string))
                    .collect(),
                mix: text(p, "mix_function_type").unwrap_or_else(|| "Max".into()),
                offsets: pairs(p.get("offset_profile")).unwrap_or_default(),
            });
        }
    }
    if let Some(fs) = root.get("functions").and_then(Value::as_array) {
        for x in fs.iter().filter_map(Value::as_table) {
            f.functions.push(Function {
                uid: text(x, "uid").unwrap_or_default(),
                name: text(x, "name").unwrap_or_default(),
                f_type: text(x, "f_type").unwrap_or_default(),
                values: x.clone(),
            });
        }
    }
    Ok(f)
}

struct Ctx<'a> {
    f: &'a CcFile,
    notes: Vec<String>,
    skips: Vec<Skip>,
}

impl Ctx<'_> {
    fn skip(&mut self, what: String, why: &str) {
        let s = Skip::new(what, why);
        if !self.skips.contains(&s) {
            self.skips.push(s);
        }
    }

    /// Profile `p`'s function: its hysteresis, and the rest into what is left
    /// out (description 6.3).
    fn function(&mut self, p: &Profile) -> f64 {
        let Some(func) = self.f.function(&p.function).cloned() else {
            return 0.0;
        };
        let v = &func.values;
        let n = if func.name.is_empty() { p.name.clone() } else { func.name.clone() };
        match func.f_type.as_str() {
            "Identity" => {
                if let (Some(lo), Some(hi)) = (num(v.get("duty_minimum")), num(v.get("duty_maximum"))) {
                    self.skip(format!("“{n}”: duty changes limited to {} to {} %", fmt(lo), fmt(hi)), "what these limits do exactly isn’t confirmed, and Candela has no limit per update");
                }
                0.0
            }
            "Standard" => {
                if let (Some(lo), Some(hi)) = (num(v.get("duty_minimum")), num(v.get("duty_maximum"))) {
                    self.skip(format!("“{n}”: duty changes limited to {} to {} %", fmt(lo), fmt(hi)), "what these limits do exactly isn’t confirmed, and Candela has no limit per update");
                }
                if let Some(d) = num(v.get("response_delay")).filter(|d| *d > 0.0) {
                    self.skip(format!("“{n}”: a delay of {} s before changes", fmt(d)), "Candela’s response time is how long a change takes, not a wait");
                }
                if v.get("only_downward").and_then(Value::as_bool) == Some(true) {
                    self.skip(format!("“{n}”: hysteresis and delay only while cooling"), "Candela applies its hysteresis both ways");
                }
                if v.get("threshold_hopping").and_then(Value::as_bool) == Some(true) {
                    self.skip(format!("“{n}”: threshold hopping"), "no equivalent in Candela");
                }
                if let (Some(lo), Some(hi)) = (num(v.get("step_size_min_decreasing")), num(v.get("step_size_max_decreasing"))) {
                    self.skip(format!("“{n}”: falling steps of {} to {} %", fmt(lo), fmt(hi)), "Candela has no limit per update");
                }
                if v.get("bypass_min_at_extremes").and_then(Value::as_bool) == Some(true) {
                    self.skip(format!("“{n}”: no step limit at the ends"), "Candela has no limit per update");
                }
                let d = num(v.get("deviance")).unwrap_or(0.0).max(0.0);
                if d > 0.0 {
                    self.notes.push(format!("“{n}”: a change of {} °C before acting becomes Candela’s hysteresis.", fmt(d)));
                }
                d
            }
            "ExponentialMovingAvg" => {
                let w = num(v.get("sample_window")).map_or(String::new(), |w| format!(" over {} samples", fmt(w)));
                self.skip(format!("“{n}”: a moving average{w}"), "CoolerControl’s newer versions dropped it; Candela averages over seconds with a calculated sensor, which you can make yourself");
                0.0
            }
            other => {
                self.skip(format!("“{n}”: a function of the kind {other:?}"), "a kind Candela doesn’t know");
                0.0
            }
        }
    }

    fn shape(&mut self, uid: &str, stack: &mut Vec<String>) -> Shape {
        if stack.iter().any(|s| s == uid) || stack.len() > 12 {
            return Shape::not("it refers to itself through other profiles");
        }
        let Some(p) = self.f.profile(uid).cloned() else {
            return Shape::not(format!("the profile {uid} isn’t in the file"));
        };
        stack.push(uid.to_string());
        // Whether a mix's or overlay's own function applies on top of its
        // members' isn't documented (open question 18): listed, not used.
        if matches!(p.p_type.as_str(), "Mix" | "Overlay")
            && let Some(func) = self.f.function(&p.function).filter(|f| f.uid != "0")
        {
            let n = if func.name.is_empty() { func.uid.clone() } else { func.name.clone() };
            self.skip(format!("“{}”: its own function “{n}”", p.name), "whether it applies on top of its members’ isn’t known; Candela uses the members’ settings");
        }
        let out = match p.p_type.as_str() {
            "Fixed" => match p.speed_fixed {
                Some(v) if (0.0..=100.0).contains(&v) => Shape::Flat { value: v, rpm: false },
                _ => Shape::not("its speed isn’t 0 to 100 %"),
            },
            "Graph" => match (&p.points, &p.temp) {
                (Err(e), _) => Shape::not(e.clone()),
                (_, None) => Shape::not("it follows no temperature"),
                (Ok(pts), Some((dev, temp))) => match plan::check(pts, true) {
                    Err(e) => Shape::not(e),
                    Ok(()) => Shape::Line(Line {
                        points: pts.clone(),
                        inputs: vec![Input::Sensor(Ref {
                            id: format!("{dev}/{temp}"),
                            name: Some(temp.clone()),
                            device: Some(self.f.device(dev)),
                            ..Ref::default()
                        })],
                        combine: Combine::Max,
                        hysteresis: self.function(&p),
                        rpm: false,
                    }),
                },
            },
            "Mix" => {
                let named = |uid: &String| self.f.profile(uid).map_or_else(|| uid.clone(), |p| p.name.clone());
                let names: Vec<String> = p.members.iter().map(named).collect();
                let shapes: Vec<(String, Shape)> = names.into_iter().zip(&p.members).map(|(n, m)| (n, self.shape(m, stack))).collect();
                let mut notes = Vec::new();
                let s = match p.mix.as_str() {
                    "Max" => plan::mix(&shapes, true, &mut notes),
                    "Min" => plan::mix(&shapes, false, &mut notes),
                    // The average of one curve is that curve.
                    "Avg" if shapes.windows(2).all(|w| w[0].1 == w[1].1) => shapes.first().map(|(_, s)| s.clone()).unwrap_or_else(|| Shape::not("a mix without members")),
                    "Avg" => Shape::not("the average of different curves: a fan in Candela follows the highest of its curves"),
                    "Diff" => Shape::not("the difference of curves: Candela’s curve can’t subtract curves"),
                    "Sum" => Shape::not("the sum of curves: Candela’s curve can’t add curves"),
                    other => Shape::not(format!("a mix of the kind {other:?}, which Candela doesn’t know")),
                };
                let name = p.name.clone();
                self.notes.extend(notes.into_iter().map(|x| format!("“{name}”: {x}")));
                s
            }
            "Overlay" => match p.members.first() {
                None => Shape::not("an overlay without a base profile"),
                Some(base) => match self.shape(base, stack) {
                    Shape::Line(mut l) => {
                        let mut offs = p.offsets.clone();
                        offs.sort_by(|a, b| a[0].total_cmp(&b[0]));
                        offs.dedup_by(|a, b| a[0] == b[0]);
                        let levels: Vec<f64> = offs.iter().map(|o| o[0]).collect();
                        let off = |d: f64| if offs.is_empty() { 0.0 } else { points::at(&offs, d) };
                        l.points = points::clamp(&points::transform(&l.points, &levels, |d| d + off(d)), 0.0, 100.0);
                        self.notes.push(format!("“{}”: the base curve with its offsets applied at each point, points added where the offset bends.", p.name));
                        Shape::Line(l)
                    }
                    Shape::Flat { value, .. } => Shape::Flat {
                        value: (value + if p.offsets.is_empty() { 0.0 } else { points::at(&p.offsets, value) }).clamp(0.0, 100.0),
                        rpm: false,
                    },
                    Shape::Highest(_) => Shape::not("offsets on the highest of different curves: Candela’s curves take none"),
                    not => not,
                },
            },
            "Default" => Shape::not("the device’s own control"),
            other => Shape::not(format!("a profile of the kind {other:?}, which Candela doesn’t know")),
        };
        stack.pop();
        out
    }
}

/// Lines as they are.
fn percent(list: Vec<(String, plan::Line)>) -> Vec<(String, plan::Line, f64)> {
    list.into_iter().map(|(n, l)| (n, l, 0.0)).collect()
}

fn member_key(uid: &str) -> String {
    format!("member:{uid}")
}

/// Translates a CoolerControl configuration: one offer per profile in use
/// (with every channel on it), per fixed speed, and the channels handed to
/// their device's own control.
pub fn translate(f: &CcFile) -> Translated {
    let mut out = Translated::default();
    let mut wanted: Vec<(String, String)> = Vec::new();
    for (dev, ch, setting) in &f.settings {
        let output = Ref { id: format!("{dev}/{ch}"), name: Some(ch.clone()), device: Some(f.device(dev)), ..Ref::default() };
        let key = match setting {
            Setting::Fixed(d) => format!("fixed:{}", fmt(*d)),
            Setting::Profile(uid) if uid == "0" || f.profile(uid).is_some_and(|p| p.p_type == "Default") => "default".into(),
            Setting::Profile(uid) => format!("profile:{uid}"),
        };
        if let Some(o) = out.offers.iter_mut().find(|o| o.key == key) {
            o.outputs.push(output);
            continue;
        }
        let mut ctx = Ctx { f, notes: Vec::new(), skips: Vec::new() };
        let (name, kind, outcome) = match setting {
            Setting::Fixed(d) => (format!("Fixed {} %", fmt(*d)), "fixed".to_string(), Outcome::Fixed { duty: d.clamp(0.0, 100.0) }),
            Setting::Profile(_) if key == "default" => ("Device’s own control".to_string(), "default".to_string(), Outcome::HandBack),
            Setting::Profile(uid) => {
                let p = f.profile(uid);
                let name = p.map_or_else(|| uid.clone(), |p| p.name.clone());
                let kind = p.map_or("unknown".to_string(), |p| p.p_type.to_ascii_lowercase());
                let outcome = match ctx.shape(uid, &mut Vec::new()) {
                    Shape::Line(l) => match plan::finish(&l, 0.0, &mut ctx.notes) {
                        Ok(p) => Outcome::Curve(p),
                        Err(why) => Outcome::No { why, members: Vec::new(), approx: None },
                    },
                    Shape::Highest(list) => plan::finish_each(&percent(list), &mut ctx.notes),
                    Shape::Flat { value, .. } => Outcome::Fixed { duty: points::round2(value) },
                    Shape::Not { why, .. } => {
                        let members = p.map(|p| p.members.clone()).unwrap_or_default();
                        wanted.extend(members.iter().map(|m| (m.clone(), name.clone())));
                        Outcome::No { why, members: members.iter().map(|m| member_key(m)).collect(), approx: None }
                    }
                };
                (name, kind, outcome)
            }
        };
        out.offers.push(Offer { key, name, kind, outputs: vec![output], outcome, left_out: ctx.skips, notes: ctx.notes });
    }
    let mut i = 0;
    while i < wanted.len() && i < 256 {
        let (uid, of) = wanted[i].clone();
        i += 1;
        if out.offers.iter().any(|o| o.key == member_key(&uid)) {
            continue;
        }
        let Some(p) = f.profile(&uid).cloned() else {
            continue;
        };
        let mut ctx = Ctx { f, notes: vec![format!("One of the profiles “{of}” combines. Saved on its own, it runs no fan until you tick its fans under Curves.")], skips: Vec::new() };
        let outcome = match ctx.shape(&uid, &mut Vec::new()) {
            Shape::Line(l) => match plan::finish(&l, 0.0, &mut ctx.notes) {
                Ok(c) => Outcome::Curve(c),
                Err(why) => Outcome::No { why, members: Vec::new(), approx: None },
            },
            Shape::Highest(list) => plan::finish_each(&percent(list), &mut ctx.notes),
            Shape::Flat { .. } => continue,
            // Not a curve itself: its own members may be.
            Shape::Not { .. } => {
                wanted.extend(p.members.iter().map(|m| (m.clone(), p.name.clone())));
                continue;
            }
        };
        out.offers.push(Offer { key: member_key(&uid), name: p.name.clone(), kind: p.p_type.to_ascii_lowercase(), outputs: Vec::new(), outcome, left_out: ctx.skips, notes: ctx.notes });
    }
    let offered: Vec<String> = out.offers.iter().map(|o| o.key.clone()).collect();
    for o in &mut out.offers {
        if let Outcome::No { members, .. } = &mut o.outcome {
            members.retain(|k| offered.contains(k));
        }
    }
    out
}
