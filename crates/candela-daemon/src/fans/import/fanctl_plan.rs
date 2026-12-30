//! A FanControl configuration into offers (description 4.2 for which setting
//! is in force, 6.1 to 6.3 for the translation): one offer per curve as the
//! outputs that run it end up (outputs with the same result share one), plus
//! the members of a mix that isn't one curve, offered on their own.

use super::super::config::Combine;
use super::fanctl::{Control, Curve, Custom, FcFile, Hyst, Kind, NEWEST_SEEN};
use super::plan::{self, Input, Line, Offer, Outcome, Ref, Shape, Skip, Translated, fmt};
use super::points::{self, Pt};
use crate::calculated::{CalcKind, MAX_INPUTS, WINDOW_S};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

/// How deep references may go (mixes of mixes, sensors of sensors, syncs of
/// syncs); real files nest three deep (description 8).
const DEPTH: usize = 12;

/// An output's setting after the control's own values (offset, floor,
/// ceiling, calibration).
enum Done {
    /// Percent.
    Line(Line, f64),
    /// The highest of several, each with its name.
    Highest(Vec<(String, Line, f64)>),
    Flat(f64),
    Not { why: String, members: Vec<String>, approx: Option<(Line, f64)> },
}

struct Ctx<'a> {
    f: &'a FcFile,
    notes: Vec<String>,
    skips: Vec<Skip>,
}

impl Ctx<'_> {
    fn note(&mut self, n: String) {
        if !self.notes.contains(&n) {
            self.notes.push(n);
        }
    }

    fn skip(&mut self, what: String, why: &str) {
        let s = Skip::new(what, why);
        if !self.skips.contains(&s) {
            self.skips.push(s);
        }
    }

    fn sensor(&self, id: &str, note: Option<String>) -> Input {
        Input::Sensor(Ref { id: id.to_string(), name: self.f.names.get(id).or_else(|| self.f.nicks.get(id)).cloned(), note, ..Ref::default() })
    }

    /// One signal for sensor `id`: a hardware sensor, or a calculated sensor
    /// made like FanControl's custom one (description 6.1, temperature
    /// sources).
    fn single(&mut self, id: &str, depth: usize) -> Result<Input, String> {
        if depth > DEPTH {
            return Err("its sensors refer to each other in a loop".into());
        }
        let Some(c) = self.f.custom(id).cloned() else {
            return Ok(self.sensor(id, None));
        };
        match c.kind {
            Custom::Mix { sensors, function } => {
                let inputs = sensors.iter().map(|s| self.single(s, depth + 1)).collect::<Result<Vec<_>, _>>()?;
                let kind = match (function, inputs.len()) {
                    (_, 0) => return Err(format!("the mix sensor “{}” has no sensors", c.name)),
                    (0..=2, 1) => return Ok(inputs.into_iter().next().expect("one")),
                    (0, _) => CalcKind::Average,
                    (1, _) => CalcKind::Max,
                    (2, _) => CalcKind::Min,
                    (4, 2) => {
                        self.note(format!("“{}” subtracts: Candela takes the first sensor minus the second (which way FanControl subtracts isn’t confirmed).", c.name));
                        CalcKind::Difference
                    }
                    (3, _) => return Err(format!("“{}” is the sum of sensors: Candela has no such calculated sensor", c.name)),
                    (4, _) => return Err(format!("“{}” subtracts more than one sensor: Candela’s difference takes two", c.name)),
                    _ => return Err(format!("“{}” combines its sensors in a way Candela doesn’t know", c.name)),
                };
                if inputs.len() > MAX_INPUTS {
                    return Err(format!("“{}” combines more than {MAX_INPUTS} sensors", c.name));
                }
                Ok(Input::Calc { name: c.name, kind, inputs, offset: 0.0, window_s: 30.0 })
            }
            Custom::Time { source, seconds } => {
                let inner = self.single(source.as_deref().ok_or(format!("“{}” averages no sensor", c.name))?, depth + 1)?;
                if seconds < WINDOW_S.0 {
                    self.note(format!("“{}” averages over {} s: Candela’s moving average takes at least {} s, so the sensor is used as it is.", c.name, fmt(seconds), WINDOW_S.0));
                    return Ok(inner);
                }
                let window = seconds.min(WINDOW_S.1);
                if window < seconds {
                    self.note(format!("“{}” averages over {} s: Candela’s moving average takes at most {} s.", c.name, fmt(seconds), WINDOW_S.1));
                }
                Ok(Input::Calc { name: c.name, kind: CalcKind::MovingAverage, inputs: vec![inner], offset: 0.0, window_s: window })
            }
            Custom::Offset { source, offset, proportional: false } => {
                let inner = self.single(source.as_deref().ok_or(format!("“{}” offsets no sensor", c.name))?, depth + 1)?;
                Ok(Input::Calc { name: c.name, kind: CalcKind::Offset, inputs: vec![inner], offset, window_s: 30.0 })
            }
            Custom::Offset { proportional: true, .. } => Ok(self.sensor(id, Some(format!("“{}” is a proportional offset, which Candela can’t calculate: pick a sensor", c.name)))),
            Custom::File => Ok(self.sensor(id, Some(format!("“{}” reads a file Candela doesn’t read: pick a sensor", c.name)))),
            Custom::Unknown => Ok(self.sensor(id, Some(format!("“{}” is a custom sensor of a kind Candela doesn’t know: pick a sensor", c.name)))),
        }
    }

    /// What a curve follows: the highest or average of a mix sensor of
    /// several becomes the curve's own sensors and combine; anything else one
    /// signal.
    fn inputs(&mut self, source: Option<&str>) -> Result<(Vec<Input>, Combine), String> {
        let id = source.ok_or("the curve follows no sensor")?;
        if let Some(Custom::Mix { sensors, function: f @ (0 | 1) }) = self.f.custom(id).map(|c| c.kind.clone())
            && sensors.len() > 1
            && sensors.len() <= super::super::config::MAX_SENSORS
        {
            let inputs = sensors.iter().map(|s| self.single(s, 1)).collect::<Result<Vec<_>, _>>()?;
            return Ok((inputs, if f == 1 { Combine::Max } else { Combine::Average }));
        }
        Ok((vec![self.single(id, 0)?], Combine::Max))
    }

    /// The hysteresis and response a graph or linear curve has, into the
    /// notes and the list of what is left out (description 6.3).
    fn hyst(&mut self, name: &str, h: &Hyst) -> f64 {
        let used = h.up.max(h.down);
        if h.up != h.down {
            self.note(format!("“{name}”: hysteresis {} °C rising, {} °C falling; Candela uses {} °C both ways.", fmt(h.up), fmt(h.down), fmt(used)));
        }
        if h.one_way && used > 0.0 {
            self.note(format!("“{name}”: FanControl applies the hysteresis only while the temperature falls; Candela applies it both ways."));
        }
        if h.response_up > 0.0 || h.response_down > 0.0 {
            let what = if h.response_up == h.response_down {
                format!("“{name}”: response time {} s", fmt(h.response_up))
            } else {
                format!("“{name}”: response time {} s up, {} s down", fmt(h.response_up), fmt(h.response_down))
            };
            self.skip(what, "FanControl waits that long before a change; Candela’s response time is how long a change takes, not a wait");
        }
        if !h.ignore_at_limits && used > 0.0 {
            self.skip(format!("“{name}”: hysteresis also at the curve’s ends"), "Candela has no switch for it; near the first and last point it behaves slightly differently");
        }
        used
    }

    /// Curve `name` as a shape, before any control's values.
    fn shape(&mut self, name: &str, stack: &mut Vec<String>) -> Shape {
        if stack.iter().any(|s| s == name) || stack.len() > DEPTH {
            return Shape::not("it refers to itself through other curves");
        }
        let Some((c, copy)) = self.f.curve(name).map(|(c, copy)| (c.clone(), copy)) else {
            return Shape::not(format!("the curve “{name}” isn’t in the file"));
        };
        if copy {
            self.note(format!("“{name}” is missing from the file’s list of curves: Candela uses the copy a reference to it holds."));
        }
        stack.push(name.to_string());
        let rpm = c.rpm;
        let out = match &c.kind {
            Kind::Graph { points, source, hyst } => self.line(name, points.clone(), source.as_deref(), hyst, rpm),
            Kind::Linear { min_temp, max_temp, min_speed, max_speed, source, hyst } => {
                if min_temp.partial_cmp(max_temp) != Some(Ordering::Less) {
                    Shape::not("its lower temperature isn’t below its upper one")
                } else {
                    self.line(name, vec![[*min_temp, *min_speed], [*max_temp, *max_speed]], source.as_deref(), hyst, rpm)
                }
            }
            Kind::Flat { value } if value.is_finite() && *value >= 0.0 && (rpm || *value <= 100.0) => Shape::Flat { value: *value, rpm },
            Kind::Flat { .. } => Shape::not("its speed isn’t 0 to 100 %"),
            Kind::Mix { members, function } => match function {
                0 | 3 => {
                    let shapes: Vec<(String, Shape)> = members.iter().map(|m| (m.clone(), self.shape(m, stack))).collect();
                    let mut notes = Vec::new();
                    let s = plan::mix(&shapes, *function == 0, &mut notes);
                    notes.into_iter().for_each(|n| self.note(format!("“{name}”: {n}")));
                    s
                }
                1 => Shape::not("the sum of curves: Candela’s curve can’t add curves"),
                2 => Shape::not("the average of different curves: a fan in Candela follows the highest of its curves"),
                4 => Shape::not("one curve minus others: Candela’s curve can’t subtract curves"),
                _ => Shape::not("a mix function Candela doesn’t know"),
            },
            Kind::Trigger { idle_temp, load_temp, idle_speed, load_speed, source, response_up, response_down } => {
                if *response_up > 0.0 || *response_down > 0.0 {
                    self.skip(format!("“{name}”: response time {} s up, {} s down", fmt(*response_up), fmt(*response_down)), "no equivalent in Candela");
                }
                let approx = self.approx([*idle_temp, *idle_speed], [*load_temp, *load_speed], source.as_deref(), rpm);
                Shape::Not { why: "a trigger holds its speed until the temperature reaches its other point: Candela’s curves have no such hold".into(), approx }
            }
            Kind::Auto { idle_temp, load_temp, min_speed, max_speed, source, .. } => {
                let approx = self.approx([*idle_temp, *min_speed], [*load_temp, *max_speed], source.as_deref(), rpm);
                Shape::Not { why: "an auto curve looks for the lowest speed that holds the temperature (a feedback loop), which isn’t a curve".into(), approx }
            }
            Kind::Sync { .. } => Shape::not("a sync inside a mix: Candela can’t follow another fan inside a curve"),
            Kind::Unknown => Shape::not("a curve kind Candela doesn’t know"),
            Kind::Bad(why) => Shape::not(why.clone()),
        };
        stack.pop();
        out
    }

    fn line(&mut self, name: &str, points: Vec<Pt>, source: Option<&str>, hyst: &Hyst, rpm: bool) -> Shape {
        if let Err(e) = plan::check(&points, !rpm) {
            return Shape::not(e);
        }
        match self.inputs(source) {
            Ok((inputs, combine)) => Shape::Line(Line { points, inputs, combine, hysteresis: self.hyst(name, hyst), rpm }),
            Err(e) => Shape::not(e),
        }
    }

    /// The two-point curve offered instead of a trigger or an auto curve.
    fn approx(&mut self, a: Pt, b: Pt, source: Option<&str>, rpm: bool) -> Option<Line> {
        let points = vec![a, b];
        if a[0].partial_cmp(&b[0]) != Some(Ordering::Less) || plan::check(&points, !rpm).is_err() {
            return None;
        }
        let (inputs, combine) = self.inputs(source).ok()?;
        Some(Line { points, inputs, combine, hysteresis: 0.0, rpm })
    }

    /// `line` (percent) with a control's offset, floor and ceiling (6.2).
    fn adjust(&mut self, ctl: &Control, mut line: Line) -> Line {
        let (off, lo, hi) = (ctl.offset, ctl.minimum.clamp(0.0, 100.0), ctl.maximum.clamp(0.0, 100.0));
        let before = line.points.clone();
        if off != 0.0 {
            line.points = line.points.iter().map(|p| [p[0], p[1] + off]).collect();
        }
        line.points = points::transform(&line.points, &[lo], |d| d.max(lo));
        line.points = points::transform(&line.points, &[hi], |d| d.min(hi));
        line.points = points::clamp(&line.points, 0.0, 100.0);
        if line.points != before {
            let mut what = Vec::new();
            if off != 0.0 {
                what.push(format!("{}{} % added", if off > 0.0 { "+" } else { "" }, fmt(off)));
            }
            if lo > 0.0 {
                what.push(format!("at least {} %", fmt(lo)));
            }
            if hi < 100.0 {
                what.push(format!("at most {} %", fmt(hi)));
            }
            self.note(format!("{}: {}, as FanControl runs it (points added where the curve crosses a limit).", ctl_name(ctl), what.join(", ")));
        }
        line
    }

    fn adjust_flat(ctl: &Control, v: f64) -> f64 {
        (v + ctl.offset).max(ctl.minimum).min(ctl.maximum).clamp(0.0, 100.0)
    }

    /// A shape run by `ctl`: RPM into percent by its calibration, then its
    /// offset, floor and ceiling.
    fn on_control(&mut self, ctl: &Control, line: Line) -> Result<(Line, f64), String> {
        let mut line = line;
        let mut err = 0.0;
        if line.rpm {
            let (pct, e) = points::rpm_curve(&line.points, &ctl.calibration).ok_or("the curve asks for RPM and this fan has no calibration to turn them into percent")?;
            self.note(format!("{}: RPM turned into percent with this fan’s calibration; between the points the result is up to {} % off FanControl’s RPM line.", ctl_name(ctl), fmt(e)));
            line.points = pct;
            line.rpm = false;
            err = e;
        }
        Ok((self.adjust(ctl, line), err))
    }

    /// What output `ctl` runs, as Candela would; `None`: FanControl doesn't
    /// drive it.
    fn control(&mut self, ctl: &Control, depth: usize) -> Option<Done> {
        if !ctl.enable {
            return None;
        }
        if ctl.manual {
            return Some(Done::Flat(Self::adjust_flat(ctl, ctl.manual_value)));
        }
        let name = ctl.curve.clone()?;
        let Some((c, _)) = self.f.curve(&name).map(|(c, x)| (c.clone(), x)) else {
            return Some(Done::Not { why: format!("its curve “{name}” isn’t in the file"), members: Vec::new(), approx: None });
        };
        if let Kind::Sync { control, offset, proportional } = &c.kind {
            return Some(self.sync(ctl, control, *offset, *proportional, depth));
        }
        let shape = self.shape(&name, &mut Vec::new());
        Some(match shape {
            Shape::Line(l) => match self.on_control(ctl, l) {
                Ok((l, e)) => Done::Line(l, e),
                Err(why) => Done::Not { why, members: Vec::new(), approx: None },
            },
            Shape::Highest(list) => {
                let each: Result<Vec<_>, String> =
                    list.into_iter().map(|(n, l)| self.on_control(ctl, l).map(|(l, e)| (n, l, e))).collect();
                match each {
                    Ok(list) => Done::Highest(list),
                    Err(why) => Done::Not { why, members: Vec::new(), approx: None },
                }
            }
            Shape::Flat { value, rpm } => match if rpm { points::rpm_to_percent(&ctl.calibration, value) } else { Some(value) } {
                Some(v) => Done::Flat(Self::adjust_flat(ctl, v)),
                None => Done::Not { why: "a speed in RPM, and this fan has no calibration to turn it into percent".into(), members: Vec::new(), approx: None },
            },
            Shape::Not { why, approx } => Done::Not {
                why,
                members: match &c.kind {
                    Kind::Mix { members, .. } => members.clone(),
                    _ => Vec::new(),
                },
                approx: approx.and_then(|l| self.on_control(ctl, l).ok()),
            },
        })
    }

    /// A sync (4.3): what the other control runs, plus the offset (6.1).
    fn sync(&mut self, ctl: &Control, target: &str, offset: f64, proportional: bool, depth: usize) -> Done {
        let not = |why: String| Done::Not { why, members: Vec::new(), approx: None };
        if depth > DEPTH {
            return not("it syncs to fans that sync back to it".into());
        }
        let Some(t) = self.f.control(target).cloned() else {
            return not(format!("it syncs to {target}, which isn’t in the file"));
        };
        let tn = ctl_name(&t);
        let shift = |d: f64| if proportional { d * (1.0 + offset / 100.0) } else { d + offset };
        match self.control(&t, depth + 1) {
            None => not(format!("it syncs to {tn}, which FanControl doesn’t drive")),
            Some(Done::Not { why, .. }) => not(format!("it syncs to {tn}, which Candela can’t take over: {why}")),
            Some(Done::Flat(v)) => Done::Flat(Self::adjust_flat(ctl, shift(v).clamp(0.0, 100.0))),
            Some(done) => {
                if offset != 0.0 {
                    let sign = if offset > 0.0 { "+" } else { "" };
                    self.note(if proportional {
                        format!("{}: {tn}’s speed {sign}{} % of it.", ctl_name(ctl), fmt(offset))
                    } else {
                        format!("{}: {tn}’s speed {sign}{} %.", ctl_name(ctl), fmt(offset))
                    });
                }
                let mut own = |mut l: Line| {
                    if offset != 0.0 {
                        l.points = points::clamp(&l.points.iter().map(|p| [p[0], shift(p[1])]).collect::<Vec<_>>(), 0.0, 100.0);
                    }
                    self.adjust(ctl, l)
                };
                match done {
                    Done::Line(l, e) => Done::Line(own(l), e),
                    Done::Highest(list) => Done::Highest(list.into_iter().map(|(n, l, e)| (n, own(l), e)).collect()),
                    done => done,
                }
            }
        }
    }
}

/// An output's name for people.
fn ctl_name(c: &Control) -> String {
    c.name.clone().unwrap_or_else(|| c.id.clone())
}

fn output(f: &FcFile, c: &Control) -> Ref {
    Ref {
        id: c.id.clone(),
        name: c.name.clone().or_else(|| f.display(&c.id)),
        ..Ref::default()
    }
}

/// What an output's own settings leave out (description 6.2, 6.3, 11).
fn control_skips(ctx: &mut Ctx, c: &Control, used_calibration: bool) {
    let n = ctl_name(c);
    ctx.skip(format!("{n}: steps of at most {} % up and {} % down per second", fmt(c.step_up), fmt(c.step_down)), "Candela has no limit per update; its response time (2 s) smooths changes");
    if c.start > 0.0 {
        ctx.skip(format!("{n}: start at {} %", fmt(c.start)), "Candela measures it itself: Cooling → Test fans");
    }
    if c.stop > 0.0 {
        ctx.skip(format!("{n}: stop below {} %", fmt(c.stop)), "Candela measures it itself (Cooling → Test fans) and then stops the fan below that; a point at 0 % would change the curve’s shape, so none is added");
    }
    if c.force_apply {
        ctx.skip(format!("{n}: force apply"), "Candela has no such setting");
    }
    if !c.calibration.is_empty() && !used_calibration {
        ctx.skip(format!("{n}: calibration ({} points)", c.calibration.len()), "only used to turn RPM into percent; this curve is in percent");
    }
}

fn finished(line: &Line, err: f64, notes: &mut Vec<String>) -> Result<plan::CurvePlan, String> {
    plan::finish(line, err, notes)
}

/// Translates a FanControl file.
pub fn translate(f: &FcFile) -> Translated {
    let mut out = Translated::default();
    if f.version > NEWEST_SEEN {
        out.notes.push(format!("Written by FanControl {}, newer than the files Candela knows (up to {NEWEST_SEEN}): check the result.", f.version));
    }
    let mut members_wanted: Vec<(String, String)> = Vec::new();
    // The curves a fan runs, directly or through a mix (for the unused ones below).
    let mut used: HashSet<String> = HashSet::new();
    // (The first of a name counts, as in `FcFile::curve`.)
    let by_name: HashMap<&str, &Curve> = f.copies.iter().rev().chain(f.curves.iter().rev()).map(|c| (c.name.as_str(), c)).collect();
    for c in &f.controls {
        let mut ctx = Ctx { f, notes: Vec::new(), skips: Vec::new() };
        let Some(done) = ctx.control(c, 0) else {
            out.idle.push(output(f, c).name.unwrap_or_else(|| c.id.clone()));
            continue;
        };
        if !c.manual {
            c.curve.iter().for_each(|n| uses(&by_name, n, &mut used));
        }
        let curve = if c.manual { None } else { c.curve.as_ref().and_then(|n| f.curve(n)).map(|(x, _)| x.clone()) };
        let rpm = curve.as_ref().is_some_and(|x| x.rpm);
        control_skips(&mut ctx, c, rpm);
        let (name, kind) = match (&curve, c.manual) {
            (_, true) => (format!("{}: manual {} %", ctl_name(c), fmt(c.manual_value)), "manual".to_string()),
            (Some(x), _) => (x.name.clone(), x.kind.word().to_string()),
            (None, _) => (c.curve.clone().unwrap_or_default(), "unknown".to_string()),
        };
        let mut notes = std::mem::take(&mut ctx.notes);
        let outcome = match done {
            Done::Line(l, e) => match finished(&l, e, &mut notes) {
                Ok(p) => Outcome::Curve(p),
                Err(why) => Outcome::No { why, members: Vec::new(), approx: None },
            },
            Done::Highest(list) => plan::finish_each(&list, &mut notes),
            Done::Flat(v) => Outcome::Fixed { duty: points::round2(v) },
            Done::Not { why, members, approx } => {
                for m in &members {
                    members_wanted.push((m.clone(), name.clone()));
                }
                Outcome::No {
                    why,
                    members: members.iter().map(|m| member_key(m)).collect(),
                    approx: approx.and_then(|(l, e)| finished(&l, e, &mut Vec::new()).ok()),
                }
            }
        };
        let offer = Offer { key: String::new(), name, kind, outputs: vec![output(f, c)], outcome, left_out: ctx.skips, notes };
        merge(&mut out.offers, offer);
    }
    // Members of mixes that aren't one curve, on their own (6.1).
    let mut i = 0;
    while i < members_wanted.len() && i < 256 {
        let (m, of) = members_wanted[i].clone();
        i += 1;
        used.insert(m.clone());
        if out.offers.iter().any(|o| o.key == member_key(&m)) {
            continue;
        }
        let mut ctx = Ctx { f, notes: Vec::new(), skips: Vec::new() };
        let shape = ctx.shape(&m, &mut Vec::new());
        let kind = f.curve(&m).map_or("unknown", |(c, _)| c.kind.word()).to_string();
        let mut notes = vec![format!("One of the curves “{of}” combines. Saved on its own, it runs no fan until you tick its fans under Curves.")];
        notes.append(&mut ctx.notes);
        let outcome = match shape {
            Shape::Line(l) if l.rpm => Outcome::No { why: "in RPM: only a fan’s calibration turns it into percent, and a curve on its own has none".into(), members: Vec::new(), approx: None },
            Shape::Line(l) => match finished(&l, 0.0, &mut notes) {
                Ok(p) => Outcome::Curve(p),
                Err(why) => Outcome::No { why, members: Vec::new(), approx: None },
            },
            // (A mix within the mix: its own members are curves.)
            Shape::Highest(list) => plan::finish_each(&percent(list), &mut notes),
            // A flat speed on its own is a channel's Fixed mode, nothing to save.
            Shape::Flat { .. } => continue,
            // Not a curve itself: its own members, if it is a mix, may be.
            Shape::Not { .. } => {
                if let Some(Kind::Mix { members, .. }) = f.curve(&m).map(|(c, _)| c.kind.clone()) {
                    members_wanted.extend(members.into_iter().map(|x| (x, m.clone())));
                }
                continue;
            }
        };
        out.offers.push(Offer { key: member_key(&m), name: m, kind, outputs: Vec::new(), outcome, left_out: ctx.skips, notes });
    }
    unused(f, &used, &mut out);
    // Keep only the members that are offered.
    let offered: Vec<String> = out.offers.iter().map(|o| o.key.clone()).collect();
    for o in &mut out.offers {
        if let Outcome::No { members, .. } = &mut o.outcome {
            members.retain(|k| offered.contains(k));
        }
    }
    out
}

/// The curves no fan runs there (on no control, nor in a mix one runs), listed
/// on their own, so none of the file's curves goes unmentioned: a curve as a
/// shared curve, a flat speed as the fixed speed it is (a fan's Fixed mode, not
/// a curve), anything else with why it can't be one.
fn unused(f: &FcFile, used: &HashSet<String>, out: &mut Translated) {
    for c in &f.curves {
        if used.contains(&c.name) {
            continue;
        }
        let key = format!("unused:{}", c.name);
        if out.offers.iter().any(|o| o.key == key) {
            continue;
        }
        let mut ctx = Ctx { f, notes: Vec::new(), skips: Vec::new() };
        let shape = ctx.shape(&c.name, &mut Vec::new());
        let mut notes = vec!["No fan runs this curve in FanControl. Saved, it runs no fan until you tick its fans under Curves.".to_string()];
        notes.append(&mut ctx.notes);
        let outcome = match shape {
            Shape::Line(l) if l.rpm => Outcome::No { why: "in RPM: only a fan’s calibration turns it into percent, and a curve on its own has none".into(), members: Vec::new(), approx: None },
            Shape::Line(l) => match finished(&l, 0.0, &mut notes) {
                Ok(p) => Outcome::Curve(p),
                Err(why) => Outcome::No { why, members: Vec::new(), approx: None },
            },
            Shape::Highest(list) => plan::finish_each(&percent(list), &mut notes),
            Shape::Flat { value, rpm: false } => Outcome::Fixed { duty: points::round2(value) },
            Shape::Flat { .. } => Outcome::No { why: "a fixed speed in RPM: only a fan’s calibration turns it into percent".into(), members: Vec::new(), approx: None },
            Shape::Not { why, approx } => Outcome::No {
                why,
                members: Vec::new(),
                approx: approx.filter(|l| !l.rpm).and_then(|l| finished(&l, 0.0, &mut Vec::new()).ok()),
            },
        };
        out.offers.push(Offer { key, name: c.name.clone(), kind: c.kind.word().to_string(), outputs: Vec::new(), outcome, left_out: ctx.skips, notes });
    }
}

/// Curve `name` and, for a mix, those it mixes, into `used`. (A list of what is left
/// to look at, not a function calling itself: the file may name a very long chain.)
fn uses<'a>(curves: &HashMap<&str, &'a Curve>, name: &'a str, used: &mut HashSet<String>) {
    let mut todo = vec![name];
    while let Some(name) = todo.pop() {
        if used.insert(name.to_string())
            && let Some(Kind::Mix { members, .. }) = curves.get(name).map(|c| &c.kind)
        {
            todo.extend(members.iter().map(String::as_str));
        }
    }
}

/// Lines no fan's calibration or limits change.
fn percent(list: Vec<(String, Line)>) -> Vec<(String, Line, f64)> {
    list.into_iter().map(|(n, l)| (n, l, 0.0)).collect()
}

fn member_key(name: &str) -> String {
    format!("member:{name}")
}

/// Adds `offer`, or its output to an offer with the same result (several
/// outputs on one curve with the same values: one Candela curve, 6.2). Each
/// different result of one curve is an offer of its own, keyed `curve:<name>`,
/// then `curve:<name>#2`, ...
fn merge(offers: &mut Vec<Offer>, mut offer: Offer) {
    let base = format!("curve:{}", offer.name);
    let of_curve = |o: &Offer| o.key == base || o.key.strip_prefix(base.as_str()).is_some_and(|r| r.starts_with('#'));
    if let Some(o) = offers.iter_mut().find(|o| of_curve(o) && o.kind == offer.kind && o.outcome == offer.outcome) {
        o.outputs.append(&mut offer.outputs);
        for s in offer.left_out {
            if !o.left_out.contains(&s) {
                o.left_out.push(s);
            }
        }
        for n in offer.notes {
            if !o.notes.contains(&n) {
                o.notes.push(n);
            }
        }
        return;
    }
    let same = offers.iter().filter(|o| of_curve(o)).count();
    offer.key = if same == 0 { base } else { format!("{base}#{}", same + 1) };
    if same > 0
        && let Some(o) = offer.outputs.first()
    {
        offer.name = format!("{} ({})", offer.name, o.name.clone().unwrap_or_else(|| o.id.clone()));
    }
    offers.push(offer);
}
