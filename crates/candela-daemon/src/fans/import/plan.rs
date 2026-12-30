//! What an import offers, whatever program it comes from (description 6 and
//! 7.1): per fan output of the other program, the Candela curve it becomes (or
//! a fixed speed, or the hand-back), what was approximated and by how much, and
//! what was left out and why. Sensors and fans stay in the other program's
//! terms here; matching them to Candela's is the service's part (`mod.rs`),
//! since it needs this PC's channels and sensors.

use super::super::config::{Combine, MAX_FOLLOWED, MAX_SENSORS};
use super::points::{self, Pt};
use crate::calculated::CalcKind;
use serde::Serialize;

/// The largest change of a curve the import makes without the user accepting
/// it, in percent points (description 6.2).
pub const MAX_ERROR: f64 = 5.0;
/// The temperatures a point may have, °C (description 5.5, the reader's choice).
pub const TEMP_RANGE: [f64; 2] = [-50.0, 150.0];

/// A sensor or a fan output as the other program names it.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Ref {
    /// The other program's id (`/lpc/nct6799d/control/1`, `hwmon2/pwm2`).
    pub id: String,
    /// Its name there, where the file has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The device it is on, by the other program's name for it (CoolerControl's
    /// device name, fancontrol's `DEVNAME`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// fancontrol: the device path of its hwmon (`DEVPATH`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Why the user has to pick for it, when Candela can't know.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// A reference by id alone (the tests build them).
#[cfg(test)]
impl Ref {
    pub fn id(id: impl Into<String>) -> Self {
        Ref { id: id.into(), ..Ref::default() }
    }
}

/// What a curve follows.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Input {
    /// One of the other program's sensors: a Candela signal, matched or picked.
    Sensor(Ref),
    /// A calculated sensor Candela makes for the import.
    Calc {
        name: String,
        kind: CalcKind,
        inputs: Vec<Input>,
        offset: f64,
        window_s: f64,
    },
}

impl Input {
    /// Every sensor it is made of, in order.
    pub fn sensors<'a>(&'a self, out: &mut Vec<&'a Ref>) {
        match self {
            Input::Sensor(r) => out.push(r),
            Input::Calc { inputs, .. } => inputs.iter().for_each(|i| i.sensors(out)),
        }
    }

    /// How many calculated sensors it needs.
    pub fn calculated(&self) -> usize {
        match self {
            Input::Sensor(_) => 0,
            Input::Calc { inputs, .. } => 1 + inputs.iter().map(Input::calculated).sum::<usize>(),
        }
    }
}

/// Something in the other program's settings that isn't imported, and why.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Skip {
    pub what: String,
    pub why: String,
}

impl Skip {
    pub fn new(what: impl Into<String>, why: impl Into<String>) -> Self {
        Skip { what: what.into(), why: why.into() }
    }
}

/// A Candela shared curve, ready to save once its sensors are matched.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CurvePlan {
    /// `[°C, %]`, 2 to 8, straight lines between them.
    pub points: Vec<Pt>,
    pub inputs: Vec<Input>,
    pub combine: Combine,
    /// °C, both ways.
    pub hysteresis: f64,
    /// The largest difference from the other program's curve, percent points.
    pub error: f64,
    pub exact: bool,
}

/// One of the curves a mix takes the highest of.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Named {
    pub name: String,
    #[serde(flatten)]
    pub plan: CurvePlan,
}

/// What a fan output's setting becomes.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Outcome {
    Curve(CurvePlan),
    /// The highest of several curves (a mix): each a shared curve, for a fan that
    /// follows them all.
    Highest { curves: Vec<Named> },
    /// A fixed duty, percent: the channel's Fixed mode, set on the Cooling page.
    Fixed { duty: f64 },
    /// The device's own control.
    HandBack,
    /// Not representable. `members`: keys of offers the user may take instead;
    /// `approx`: a curve that behaves differently, offered only on request.
    No {
        why: String,
        members: Vec<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        approx: Option<CurvePlan>,
    },
}

/// One thing the import offers.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Offer {
    /// What `POST /api/fans/import` names; the same for the same file.
    pub key: String,
    /// The other program's name for the curve.
    pub name: String,
    /// The curve's kind there (`graph`, `linear`, `mix`, ...).
    pub kind: String,
    /// The fan outputs there that run it as translated here (none for a
    /// member of a mix offered on its own).
    pub outputs: Vec<Ref>,
    pub outcome: Outcome,
    pub left_out: Vec<Skip>,
    pub notes: Vec<String>,
}

impl Offer {
    /// The curves it saves as, each with its name (with `approximate`, also an
    /// approximation); none when it can't be saved.
    pub fn plans(&self, approximate: bool) -> Vec<(&str, &CurvePlan)> {
        match &self.outcome {
            Outcome::Curve(p) => vec![(&self.name, p)],
            Outcome::Highest { curves } => curves.iter().map(|c| (c.name.as_str(), &c.plan)).collect(),
            Outcome::No { approx: Some(p), .. } if approximate => vec![(&self.name, p)],
            _ => Vec::new(),
        }
    }
}

/// What one file offers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Translated {
    pub offers: Vec<Offer>,
    /// Outputs the other program doesn't drive (off, or on without a curve):
    /// not imported (description 4.2).
    pub idle: Vec<String>,
    pub notes: Vec<String>,
}

/// A curve as the other program runs it, before Candela's limits.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub points: Vec<Pt>,
    pub inputs: Vec<Input>,
    pub combine: Combine,
    pub hysteresis: f64,
    /// Its outputs are RPM (FanControl's RPM mode), not percent.
    pub rpm: bool,
}

/// A curve kind reduced to what matters for Candela.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Line(Line),
    /// The highest of several, each with its name.
    Highest(Vec<(String, Line)>),
    Flat { value: f64, rpm: bool },
    Not { why: String, approx: Option<Line> },
}

impl Shape {
    pub fn not(why: impl Into<String>) -> Self {
        Shape::Not { why: why.into(), approx: None }
    }

    fn rpm(&self) -> bool {
        match self {
            Shape::Line(l) => l.rpm,
            Shape::Highest(l) => l.first().is_some_and(|(_, l)| l.rpm),
            Shape::Flat { rpm, .. } => *rpm,
            Shape::Not { .. } => false,
        }
    }
}

/// The highest (`max`) or lowest of curves, each with its name, that are all lines or
/// flat values (description 6.1). Lines with the same points on different sensors
/// become one curve on all of them (highest only); one line with flat values is the
/// line raised to (lowered to) the flat level; different lines stay curves of their
/// own, for a fan that follows them all (highest only). Anything else isn't one curve.
pub fn mix(members: &[(String, Shape)], max: bool, notes: &mut Vec<String>) -> Shape {
    let Some((_, first)) = members.first() else {
        return Shape::not("a mix without members");
    };
    if let Some(why) = members.iter().find_map(|(_, m)| match m {
        Shape::Not { why, .. } => Some(why),
        _ => None,
    }) {
        return Shape::not(format!("a member can’t be taken over: {why}"));
    }
    let rpm = first.rpm();
    if members.iter().any(|(_, m)| m.rpm() != rpm) {
        return Shape::not("it mixes curves in RPM with curves in percent");
    }
    let pick = |a: f64, b: f64| if max { a.max(b) } else { a.min(b) };
    let mut flat: Option<f64> = None;
    let mut lines: Vec<(String, Line)> = Vec::new();
    for (name, m) in members {
        match m {
            Shape::Flat { value, .. } => flat = Some(flat.map_or(*value, |f| pick(f, *value))),
            Shape::Line(l) => lines.push((name.clone(), l.clone())),
            Shape::Highest(_) if !max => return Shape::not("the lowest of curves of which one is the highest of others"),
            Shape::Highest(l) => lines.extend(l.iter().cloned()),
            Shape::Not { .. } => {}
        }
    }
    // The same curve through two of its members counts once.
    let mut each: Vec<(String, Line)> = Vec::new();
    for l in lines {
        if !each.iter().any(|(_, x)| *x == l.1) {
            each.push(l);
        }
    }
    if each.is_empty() {
        return Shape::Flat { value: flat.unwrap_or(0.0), rpm };
    }
    if let Some(f) = flat {
        for (_, l) in &mut each {
            l.points = points::transform(&l.points, &[f], |d| pick(d, f));
        }
        let level = format!("{} {}", fmt(f), if rpm { "rpm" } else { "%" });
        notes.push(match (max, each.len()) {
            (true, 1) => format!("At least {level}: the curve is raised to that level."),
            (true, _) => format!("At least {level}: the curves are raised to that level."),
            (false, _) => format!("At most {level}: the curve is lowered to that level."),
        });
    }
    if let Some(one) = as_one(&each, max, notes) {
        return Shape::Line(one);
    }
    if !max {
        return Shape::not(if each.windows(2).all(|w| w[0].1.points == w[1].1.points) {
            "the lowest of one curve on different sensors: Candela combines a curve’s sensors by their highest or their average"
        } else {
            "the lowest of different curves: a fan in Candela follows the highest of its curves"
        });
    }
    if each.len() > MAX_FOLLOWED {
        return Shape::not(format!("the highest of {} curves: a fan in Candela follows at most {MAX_FOLLOWED}", each.len()));
    }
    Shape::Highest(each)
}

/// `lines` as one curve, where they differ in their sensors only.
fn as_one(lines: &[(String, Line)], max: bool, notes: &mut Vec<String>) -> Option<Line> {
    let (_, first) = lines.first()?;
    if lines.iter().any(|(_, l)| l.points != first.points) {
        return None;
    }
    let mut line = first.clone();
    if lines.iter().any(|(_, l)| l.inputs != first.inputs || l.combine != first.combine) {
        // (A member that averages its sensors, among others: Candela combines a
        // curve's sensors one way.)
        if !max || lines.iter().any(|(_, l)| l.inputs.len() > 1 && l.combine != Combine::Max) {
            return None;
        }
        line.inputs.clear();
        for i in lines.iter().flat_map(|(_, l)| &l.inputs) {
            if !line.inputs.contains(i) {
                line.inputs.push(i.clone());
            }
        }
        if line.inputs.len() > MAX_SENSORS {
            return None;
        }
        line.combine = Combine::Max;
        notes.push("The same points on different sensors: one curve on all of them, the hottest drives it.".into());
    }
    line.hysteresis = lines.iter().map(|(_, l)| l.hysteresis).fold(0.0, f64::max);
    if lines.iter().any(|(_, l)| l.hysteresis != line.hysteresis) {
        notes.push(format!("The members’ hysteresis differs; Candela uses the largest, {} °C.", line.hysteresis));
    }
    Some(line)
}

/// A number as the page shows it: up to two decimals, no trailing zeros.
pub fn fmt(v: f64) -> String {
    let r = points::round2(v);
    if r.fract() == 0.0 { format!("{r:.0}") } else { format!("{r}") }
}

/// Checks a curve's points as the other program has them (description 5.5):
/// finite, temperatures in [`TEMP_RANGE`], percent outputs 0 to 100.
pub fn check(points: &[Pt], percent: bool) -> Result<(), String> {
    if points.is_empty() {
        return Err("the curve has no points".into());
    }
    for [t, d] in points {
        if !t.is_finite() || !d.is_finite() {
            return Err("a point isn’t a number".into());
        }
        if !(TEMP_RANGE[0]..=TEMP_RANGE[1]).contains(t) {
            return Err(format!("a point at {} °C: outside {} to {} °C", fmt(*t), TEMP_RANGE[0], TEMP_RANGE[1]));
        }
        if percent && !(0.0..=100.0).contains(d) {
            return Err(format!("a point at {} %: outside 0 to 100 %", fmt(*d)));
        }
        if !percent && *d < 0.0 {
            return Err(format!("a point at {} rpm", fmt(*d)));
        }
    }
    Ok(())
}

/// Every line of a mix into a Candela curve; the reason one can't be with its name.
pub fn finish_each(lines: &[(String, Line, f64)], notes: &mut Vec<String>) -> Outcome {
    let mut curves = Vec::new();
    for (name, line, error) in lines {
        match finish(line, *error, notes) {
            Ok(plan) => curves.push(Named { name: name.clone(), plan }),
            Err(why) => return Outcome::No { why: format!("“{name}”: {why}"), members: Vec::new(), approx: None },
        }
    }
    notes.push("The highest of these curves: each becomes a shared curve, and a fan that follows them all runs at the highest.".into());
    Outcome::Highest { curves }
}

/// A percent line into a Candela curve: sorted (two points at one temperature
/// refuse it), one point made two (flat either way, as the other program runs
/// it), reduced to 8 points, rounded to two decimals. `error`: what earlier
/// steps changed already (an RPM conversion), percent points.
pub fn finish(line: &Line, error: f64, notes: &mut Vec<String>) -> Result<CurvePlan, String> {
    check(&line.points, true)?;
    let mut pts = line.points.clone();
    pts.sort_by(|a, b| a[0].total_cmp(&b[0]));
    if !points::rising(&pts) {
        return Err("two points at the same temperature".into());
    }
    if pts.len() == 1 {
        let [t, d] = pts[0];
        pts.push([t + 1.0, d]);
    }
    let (mut pts, cut) = points::reduce(&pts);
    if line.points.len() > pts.len() {
        notes.push(format!("{} points reduced to {}: the curve moves by up to {} %.", line.points.len(), pts.len(), fmt(cut)));
    }
    for p in &mut pts {
        *p = [points::round2(p[0]), points::round2(p[1])];
    }
    if !points::rising(&pts) {
        return Err("points closer than 0.01 °C".into());
    }
    if line.inputs.is_empty() {
        return Err("the curve follows no sensor".into());
    }
    let error = points::round2(error.max(cut));
    Ok(CurvePlan {
        points: pts,
        inputs: line.inputs.clone(),
        combine: line.combine,
        hysteresis: points::round2(line.hysteresis.clamp(0.0, super::super::curves::MAX_CURVE_HYSTERESIS)),
        error,
        exact: error < 0.005,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A member called as its sensor.
    fn line(points: &[Pt], sensor: &str) -> (String, Shape) {
        let line = Line {
            points: points.to_vec(),
            inputs: vec![Input::Sensor(Ref::id(sensor))],
            combine: Combine::Max,
            hysteresis: 2.0,
            rpm: false,
        };
        (sensor.to_string(), Shape::Line(line))
    }

    fn flat(value: f64) -> (String, Shape) {
        ("flat".into(), Shape::Flat { value, rpm: false })
    }

    #[test]
    fn mixes_become_one_curve_only_where_description_6_1_says() {
        let pts = [[30.0, 20.0], [70.0, 100.0]];
        let mut notes = Vec::new();
        // The same points on two sensors: one curve on both.
        let Shape::Line(l) = mix(&[line(&pts, "a"), line(&pts, "b")], true, &mut notes) else { panic!() };
        assert_eq!((l.inputs.len(), l.combine, l.points.clone()), (2, Combine::Max, pts.to_vec()));
        // A curve and a flat 50 %: raised to 50, the crossing point added.
        let Shape::Line(l) = mix(&[line(&pts, "a"), flat(50.0)], true, &mut notes) else { panic!() };
        assert_eq!(l.points, vec![[30.0, 50.0], [45.0, 50.0], [70.0, 100.0]]);
        // The lowest of a curve and a flat 90 %.
        let Shape::Line(l) = mix(&[line(&pts, "a"), flat(90.0)], false, &mut notes) else { panic!() };
        assert_eq!(l.points, vec![[30.0, 20.0], [65.0, 90.0], [70.0, 90.0]]);
        let bad = ("x".to_string(), Shape::not("x"));
        assert!(matches!(mix(&[line(&pts, "a"), bad], true, &mut notes), Shape::Not { .. }));
    }

    #[test]
    fn the_highest_of_different_curves_stays_several_curves() {
        let (pts, other) = ([[30.0, 20.0], [70.0, 100.0]], [[30.0, 30.0], [70.0, 90.0]]);
        let mut notes = Vec::new();
        let names = |s: &Shape| match s {
            Shape::Highest(l) => l.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>(),
            s => panic!("{s:?}"),
        };
        let two = mix(&[line(&pts, "a"), line(&other, "b")], true, &mut notes);
        assert_eq!(names(&two), ["a", "b"]);
        // A mix within a mix, and the same curve again: each once. A flat 50 % raises
        // them all.
        let nested = mix(&[("two".into(), two.clone()), line(&other, "b"), line(&other, "c"), flat(50.0)], true, &mut notes);
        assert_eq!(names(&nested), ["a", "b", "c"]);
        let Shape::Highest(l) = &nested else { unreachable!() };
        assert!(l.iter().all(|(_, l)| l.points[0][1] == 50.0), "{l:?}");
        assert!(notes.iter().any(|n| n.starts_with("At least 50 %: the curves are raised")), "{notes:?}");
        // The lowest isn't what a fan on several curves runs at.
        for lowest in [vec![line(&pts, "a"), line(&other, "b")], vec![line(&pts, "a"), line(&pts, "b")], vec![line(&pts, "a"), ("two".into(), two)]] {
            let Shape::Not { why, .. } = mix(&lowest, false, &mut notes) else { panic!() };
            assert!(why.starts_with("the lowest of"), "{why}");
        }
        // More than a fan follows.
        let many: Vec<_> = (0..9).map(|i| line(&[[30.0, f64::from(i)], [70.0, 100.0]], "a")).collect();
        let Shape::Not { why, .. } = mix(&many, true, &mut notes) else { panic!() };
        assert!(why.contains("9 curves") && why.contains("at most 8"), "{why}");
    }

    #[test]
    fn a_finished_curve_fits_candela() {
        let mut notes = Vec::new();
        let l = Line { points: vec![[50.0, 40.0]], inputs: vec![Input::Sensor(Ref::id("a"))], combine: Combine::Max, hysteresis: 1.0, rpm: false };
        let p = finish(&l, 0.0, &mut notes).unwrap();
        assert_eq!(p.points, vec![[50.0, 40.0], [51.0, 40.0]], "one point: flat both ways");
        assert!(p.exact);
        let bad = Line { points: vec![[50.0, 40.0], [50.0, 60.0]], ..l.clone() };
        assert!(finish(&bad, 0.0, &mut notes).unwrap_err().contains("same temperature"));
        let hot = Line { points: vec![[50.0, 40.0], [160.0, 60.0]], ..l.clone() };
        assert!(finish(&hot, 0.0, &mut notes).unwrap_err().contains("150"));
        let over = Line { points: vec![[50.0, 40.0], [60.0, 160.0]], ..l };
        assert!(finish(&over, 0.0, &mut notes).unwrap_err().contains("100 %"));
    }
}
