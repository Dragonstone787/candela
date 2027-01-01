//! Effect parameters that are either constants or bound to a live signal.

use crate::audio::{BeatLimit, is_beat};
use crate::signals::SignalBus;
use serde::de::{self, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use std::fmt;

fn unit_range() -> [f32; 2] {
    [0.0, 1.0]
}
fn is_zero(v: &f32) -> bool {
    *v == 0.0
}

/// Most points a binding's `curve` may have.
pub const MAX_CURVE_POINTS: usize = 32;
/// Longest `smooth_ms` a binding takes: ten minutes.
pub const MAX_SMOOTH_MS: f32 = 600_000.0;

/// A parameter: a plain number, or a binding to a signal.
///
/// In JSON a constant is just a number (`0.5`); a binding is an object:
/// `{"signal": "gpu.temp", "input": [40, 85], "output": [0, 1], "smoothing": 0.5}`
/// (see [`Binding`] for all it takes).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Param {
    Const(f32),
    Bound(Binding),
}

impl From<f32> for Param {
    fn from(v: f32) -> Self {
        Param::Const(v)
    }
}

/// Read by hand rather than derived (`untagged`), so a binding's own error ("curve
/// needs at least 2 points") reaches the user instead of "data did not match any
/// variant".
impl<'de> Deserialize<'de> for Param {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct ParamVisitor;

        impl<'de> Visitor<'de> for ParamVisitor {
            type Value = Param;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str(r#"a number, or a binding such as {"signal": "gpu.temp"}"#)
            }

            fn visit_f64<E: de::Error>(self, v: f64) -> Result<Param, E> {
                let x = v as f32;
                if x.is_finite() {
                    Ok(Param::Const(x))
                } else {
                    Err(E::custom(format!("{v:e} is too large for a parameter")))
                }
            }

            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Param, E> {
                Ok(Param::Const(v as f32))
            }

            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Param, E> {
                Ok(Param::Const(v as f32))
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Param, A::Error> {
                Binding::deserialize(de::value::MapAccessDeserializer::new(map)).map(Param::Bound)
            }
        }

        d.deserialize_any(ParamVisitor)
    }
}

/// Drives a parameter from a signal. Each frame the binding takes
///
/// 1. the value of `signal`, or with `combine` that of two signals;
/// 2. holds it while it moves less than `hysteresis` (in the signal's units) from
///    the value it holds, so a jittery sensor doesn't make the light flicker;
/// 3. maps it through `curve`, or linearly from `input` onto `output`; both clamp
///    at their ends;
/// 4. smooths the result exponentially, with `smooth_ms` (or `smoothing`, in
///    seconds) as the time constant.
///
/// While the signal is missing or stale (see [`SignalBus`]), `fallback` takes the
/// place of the mapped value: by default the bottom of the mapping (`output[0]`,
/// or the first point of the curve). Only `signal` is required.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "BindingDef")]
pub struct Binding {
    pub signal: String,
    pub input: [f32; 2],
    pub output: [f32; 2],
    /// Exponential smoothing time constant in seconds (0 = none). `smooth_ms`
    /// replaces it when set.
    pub smoothing: f32,
    /// Value used while the signal is missing or stale.
    pub fallback: Option<f32>,
    /// `[input, output]` points, sorted by input, joined by straight lines and
    /// flat beyond the first and last: used instead of `input` and `output`. Two
    /// points at one input make a step (the second applies from that input on).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub curve: Option<Vec<[f32; 2]>>,
    /// Exponential smoothing time constant in milliseconds (0 = none).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub smooth_ms: Option<f32>,
    /// A deadband in the signal's units: changes smaller than this are ignored.
    #[serde(skip_serializing_if = "is_zero")]
    pub hysteresis: f32,
    /// A second signal joined with the first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub combine: Option<Combine>,
}

impl Default for Binding {
    /// No signal yet, mapping 0..1 onto 0..1.
    fn default() -> Self {
        Self {
            signal: String::new(),
            input: unit_range(),
            output: unit_range(),
            smoothing: 0.0,
            fallback: None,
            curve: None,
            smooth_ms: None,
            hysteresis: 0.0,
            combine: None,
        }
    }
}

/// Two signals joined into one value: `{"op": "max", "with": "cpu.temp"}`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Combine {
    pub op: CombineOp,
    /// The second signal.
    pub with: String,
}

/// How [`Combine`] joins the binding's signal (a) with the second one (b).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CombineOp {
    /// The lower of a and b.
    Min,
    /// The higher of a and b.
    Max,
    /// Their mean.
    Avg,
    /// a + b.
    Sum,
    /// a − b.
    Diff,
}

impl CombineOp {
    fn apply(self, a: f32, b: f32) -> f32 {
        match self {
            CombineOp::Min => a.min(b),
            CombineOp::Max => a.max(b),
            CombineOp::Avg => (a + b) / 2.0,
            CombineOp::Sum => a + b,
            CombineOp::Diff => a - b,
        }
    }
}

/// [`Binding`] as written, before it is checked.
#[derive(Deserialize)]
struct BindingDef {
    signal: String,
    #[serde(default = "unit_range")]
    input: [f32; 2],
    #[serde(default = "unit_range")]
    output: [f32; 2],
    #[serde(default)]
    smoothing: f32,
    #[serde(default)]
    fallback: Option<f32>,
    #[serde(default)]
    curve: Option<Vec<[f32; 2]>>,
    #[serde(default)]
    smooth_ms: Option<f32>,
    #[serde(default)]
    hysteresis: Option<f32>,
    #[serde(default)]
    combine: Option<Combine>,
}

impl TryFrom<BindingDef> for Binding {
    type Error = String;

    fn try_from(d: BindingDef) -> Result<Self, String> {
        let b = Binding {
            signal: d.signal,
            input: d.input,
            output: d.output,
            smoothing: d.smoothing,
            fallback: d.fallback,
            curve: d.curve,
            smooth_ms: d.smooth_ms,
            hysteresis: d.hysteresis.unwrap_or(0.0),
            combine: d.combine,
        };
        b.check()?;
        Ok(b)
    }
}

impl Binding {
    /// Checks the binding. The error names the signal and says what is wrong.
    pub fn check(&self) -> Result<(), String> {
        let fail = |what: String| {
            Err(if self.signal.trim().is_empty() {
                format!("a binding without a signal: {what}")
            } else {
                format!("the binding to {}: {what}", self.signal)
            })
        };
        let finite = |v: &[f32]| v.iter().all(|x| x.is_finite());
        if !finite(&self.input) || !finite(&self.output) {
            return fail("input and output must be pairs of finite numbers".into());
        }
        if !self.smoothing.is_finite() {
            return fail("smoothing must be a finite number of seconds".into());
        }
        if self.fallback.is_some_and(|f| !f.is_finite()) {
            return fail("fallback must be a finite number".into());
        }
        if let Some(points) = &self.curve {
            let n = points.len();
            if n < 2 {
                return fail(format!(
                    "a curve needs at least 2 points (this one has {n})"
                ));
            }
            if n > MAX_CURVE_POINTS {
                return fail(format!(
                    "a curve can have at most {MAX_CURVE_POINTS} points (this one has {n})"
                ));
            }
            if let Some(i) = points.iter().position(|p| !finite(p)) {
                return fail(format!("curve point {} must be two finite numbers", i + 1));
            }
            if let Some(i) = points.windows(2).position(|w| w[1][0] < w[0][0]) {
                return fail(format!(
                    "curve points must be sorted by input: point {} (at {}) comes after point {} (at {})",
                    i + 2,
                    points[i + 1][0],
                    i + 1,
                    points[i][0]
                ));
            }
        }
        if let Some(ms) = self.smooth_ms
            && !(0.0..=MAX_SMOOTH_MS).contains(&ms)
        {
            return fail(format!("smooth_ms must be from 0 to {MAX_SMOOTH_MS}"));
        }
        if !self.hysteresis.is_finite() || self.hysteresis < 0.0 {
            return fail("hysteresis must be a number from 0 up, in the signal's units".into());
        }
        if let Some(c) = &self.combine
            && c.with.trim().is_empty()
        {
            return fail("combine needs the second signal's name in `with`".into());
        }
        Ok(())
    }

    /// Maps an input value onto the output: through `curve`, or linearly from
    /// `input` onto `output`; both clamp at their ends.
    pub fn map(&self, v: f32) -> f32 {
        if let Some(points) = self.curve.as_deref().filter(|p| !p.is_empty()) {
            return curve_at(points, v);
        }
        let [i0, i1] = self.input;
        let [o0, o1] = self.output;
        let span = i1 - i0;
        let t = if span.abs() < f32::EPSILON {
            if v >= i1 { 1.0 } else { 0.0 }
        } else {
            ((v - i0) / span).clamp(0.0, 1.0)
        };
        o0 + (o1 - o0) * t
    }

    /// What the binding gives while its signal is missing or stale.
    pub fn fallback_value(&self) -> f32 {
        self.fallback.unwrap_or(match self.curve.as_deref() {
            Some([first, ..]) => first[1],
            _ => self.output[0],
        })
    }

    /// The smoothing time constant in seconds (0 or less: none).
    pub fn time_constant(&self) -> f32 {
        self.smooth_ms.map_or(self.smoothing, |ms| ms / 1000.0)
    }

    /// The signal's value, joined with the second signal when there is one;
    /// `None` while it is missing or stale. With one of the two missing, `min`,
    /// `max` and `avg` take the one there is; `sum` and `diff` need both.
    pub fn input_value(&self, signals: &SignalBus) -> Option<f32> {
        let a = signals.get(&self.signal);
        let Some(c) = &self.combine else {
            return a;
        };
        match (a, signals.get(&c.with)) {
            (Some(a), Some(b)) => Some(c.op.apply(a, b)),
            (a, b) if matches!(c.op, CombineOp::Min | CombineOp::Max | CombineOp::Avg) => a.or(b),
            _ => None,
        }
    }
}

/// `v` through the curve `points` (sorted by input), flat beyond its ends. At a
/// step (two points at one input) the later point applies from that input on.
fn curve_at(points: &[[f32; 2]], v: f32) -> f32 {
    let (first, last) = (points[0], points[points.len() - 1]);
    if v < first[0] {
        return first[1];
    }
    if v >= last[0] {
        return last[1];
    }
    for w in points.windows(2) {
        let ([x0, y0], [x1, y1]) = (w[0], w[1]);
        // The earlier windows ended at or below `v`, so x0 <= v < x1 here.
        if v < x1 {
            return y0 + (y1 - y0) * (v - x0) / (x1 - x0);
        }
    }
    last[1]
}

/// The input a binding uses: `v`, unless it is within `band` of the value held,
/// which then stays. Nothing is held while the signal is missing.
fn hold(held: &mut Option<f32>, v: Option<f32>, band: f32) -> Option<f32> {
    match (v, *held) {
        (Some(v), Some(h)) if (v - h).abs() < band => Some(h),
        (v, _) => {
            *held = v;
            v
        }
    }
}

/// A parameter plus the state needed for smoothing and hysteresis; effects own
/// one per parameter.
#[derive(Clone, Debug)]
pub struct LiveParam {
    spec: Param,
    /// The value given last frame, which smoothing starts from.
    state: Option<f32>,
    /// The input the binding holds within its hysteresis.
    held: Option<f32>,
    /// Whether the value given last frame was still on its way.
    gliding: bool,
    /// What a binding to a beat goes through, so it flashes no faster than a
    /// pulse on the beat may.
    beat: Option<BeatLimit>,
}

/// How near its target a smoothed value counts as arrived: a thousandth, less than
/// a step of the 8 bits a colour channel has. (It never quite gets there: each frame
/// takes a part of what is left.)
const ARRIVED: f32 = 1e-3;

impl LiveParam {
    pub fn new(spec: Param) -> Self {
        let beat = match &spec {
            Param::Bound(b)
                if is_beat(&b.signal) || b.combine.as_ref().is_some_and(|c| is_beat(&c.with)) =>
            {
                Some(BeatLimit::new())
            }
            _ => None,
        };
        Self {
            spec,
            state: None,
            held: None,
            gliding: false,
            beat,
        }
    }

    /// Whether the value still moves by itself, although its signal stands still: it
    /// is smoothed and hasn't arrived yet.
    pub fn glides(&self) -> bool {
        self.gliding
    }

    /// Current value; `dt` is the frame time in seconds (for smoothing).
    pub fn get(&mut self, signals: &SignalBus, dt: f32) -> f32 {
        match &self.spec {
            Param::Const(v) => *v,
            Param::Bound(b) => {
                let mut input = b.input_value(signals);
                let mut flashing = false;
                if let Some(limit) = &mut self.beat {
                    let before = limit.shown();
                    let v = limit.step(input.unwrap_or(0.0), dt);
                    flashing = (v - before).abs() > ARRIVED || v > ARRIVED;
                    // Missing while nothing flashes: the fallback, as for any signal.
                    if input.is_some() || v > ARRIVED {
                        input = Some(v);
                    }
                }
                let input = hold(&mut self.held, input, b.hysteresis);
                let target = input.map_or_else(|| b.fallback_value(), |v| b.map(v));
                let tau = b.time_constant();
                let value = match self.state {
                    Some(prev) if tau > 0.0 => {
                        let k = 1.0 - (-dt.max(0.0) / tau).exp();
                        prev + (target - prev) * k
                    }
                    _ => target,
                };
                self.gliding = (target - value).abs() > ARRIVED || flashing;
                self.state = Some(value);
                value
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signals::SENSOR_TTL;
    use std::time::Duration;

    fn live(json: &str) -> LiveParam {
        LiveParam::new(serde_json::from_str(json).unwrap())
    }

    fn error(json: &str) -> String {
        serde_json::from_str::<Param>(json).unwrap_err().to_string()
    }

    #[test]
    fn json_forms() {
        let c: Param = serde_json::from_str("0.5").unwrap();
        assert_eq!(c, Param::Const(0.5));
        assert_eq!(
            serde_json::from_str::<Param>("2").unwrap(),
            Param::Const(2.0)
        );
        assert_eq!(
            serde_json::from_str::<Param>("-3").unwrap(),
            Param::Const(-3.0)
        );
        let b: Param =
            serde_json::from_str(r#"{"signal":"gpu.temp","input":[40,80],"output":[0,1]}"#)
                .unwrap();
        assert!(matches!(b, Param::Bound(_)));
        assert!(error("1e39").contains("too large"));
        assert!(error(r#""fast""#).contains("a number, or a binding"));
    }

    /// A binding saved before the new fields reads and writes as it did.
    #[test]
    fn old_bindings_are_unchanged() {
        let old = serde_json::json!({
            "signal": "gpu.temp", "input": [30.0, 90.0], "output": [0.0, 1.0],
            "smoothing": 1.0, "fallback": null
        });
        let p: Param = serde_json::from_value(old.clone()).unwrap();
        assert_eq!(serde_json::to_value(&p).unwrap(), old);
        let Param::Bound(b) = p else { panic!() };
        assert_eq!(
            b,
            Binding {
                signal: "gpu.temp".into(),
                input: [30.0, 90.0],
                smoothing: 1.0,
                ..Default::default()
            }
        );
        let full = r#"{"signal":"x","curve":[[0,0],[1,1]],"smooth_ms":250,"hysteresis":0.5,"combine":{"op":"max","with":"y"}}"#;
        let p: Param = serde_json::from_str(full).unwrap();
        assert_eq!(
            serde_json::from_value::<Param>(serde_json::to_value(&p).unwrap()).unwrap(),
            p
        );
    }

    #[test]
    fn binding_maps_and_clamps() {
        let mut bus = SignalBus::new();
        let mut p = live(r#"{"signal":"t","input":[40,80],"output":[0,100]}"#);
        assert_eq!(p.get(&bus, 0.016), 0.0, "missing signal uses output[0]");
        bus.set("t", 60.0);
        assert_eq!(p.get(&bus, 0.016), 50.0);
        bus.set("t", 200.0);
        assert_eq!(p.get(&bus, 0.016), 100.0);
    }

    #[test]
    fn stale_signals_take_the_fallback() {
        let mut bus = SignalBus::new();
        let mut p = live(r#"{"signal":"gpu.temp","input":[40,80],"fallback":0.25}"#);
        bus.set("gpu.temp", 80.0);
        assert_eq!(p.get(&bus, 0.016), 1.0);
        bus.set_aged("gpu.temp", 80.0, SENSOR_TTL, Duration::from_secs(11));
        assert_eq!(
            p.get(&bus, 0.016),
            0.25,
            "a dead sensor's last value is not kept"
        );
    }

    #[test]
    fn smoothing_approaches_target() {
        let mut bus = SignalBus::new();
        bus.set("x", 0.0);
        let mut p = live(r#"{"signal":"x","smoothing":0.5}"#);
        assert_eq!(p.get(&bus, 0.1), 0.0);
        bus.set("x", 1.0);
        let v1 = p.get(&bus, 0.1);
        assert!(v1 > 0.0 && v1 < 0.5);
        let mut v = v1;
        for _ in 0..100 {
            v = p.get(&bus, 0.1);
        }
        assert!(v > 0.99);
    }

    #[test]
    fn a_smoothed_value_glides_until_it_has_arrived() {
        let mut bus = SignalBus::new();
        bus.set("x", 0.0);
        let mut p = live(r#"{"signal":"x","smoothing":0.5}"#);
        p.get(&bus, 0.1);
        assert!(!p.glides(), "it starts at the signal's value");
        bus.set("x", 1.0);
        p.get(&bus, 0.1);
        assert!(p.glides());
        let frames = (1..100).find(|_| {
            p.get(&bus, 0.1);
            !p.glides()
        });
        // e^(-t / 0.5 s) is a thousandth after 3.5 s.
        assert!(frames.is_some_and(|n| (30..40).contains(&n)), "{frames:?}");
        // Without smoothing it is there at once, and a constant never moves.
        let mut p = live(r#"{"signal":"x"}"#);
        p.get(&bus, 0.1);
        bus.set("x", 0.0);
        p.get(&bus, 0.1);
        assert!(!p.glides());
        assert!(!LiveParam::new(Param::Const(1.0)).glides());
    }

    #[test]
    fn smooth_ms_is_smoothing_in_milliseconds() {
        let mut bus = SignalBus::new();
        bus.set("x", 0.0);
        let mut secs = live(r#"{"signal":"x","smoothing":0.5}"#);
        let mut ms = live(r#"{"signal":"x","smooth_ms":500}"#);
        // smooth_ms wins over smoothing: 0 turns it off.
        let mut off = live(r#"{"signal":"x","smoothing":0.5,"smooth_ms":0}"#);
        for p in [&mut secs, &mut ms, &mut off] {
            p.get(&bus, 0.1);
        }
        bus.set("x", 1.0);
        let (a, b) = (secs.get(&bus, 0.1), ms.get(&bus, 0.1));
        assert!((a - b).abs() < 1e-6 && a > 0.1 && a < 0.5, "{a} {b}");
        assert_eq!(off.get(&bus, 0.1), 1.0);

        for (bad, says) in [
            (
                r#"{"signal":"x","smooth_ms":-1}"#,
                "smooth_ms must be from 0 to 600000",
            ),
            (
                r#"{"signal":"x","smooth_ms":1e9}"#,
                "smooth_ms must be from 0",
            ),
            (
                r#"{"signal":"x","smoothing":1e39}"#,
                "smoothing must be a finite number",
            ),
        ] {
            let e = error(bad);
            assert!(
                e.contains(says) && e.contains("the binding to x"),
                "{bad}: {e}"
            );
        }
    }

    #[test]
    fn curves_map_piecewise_and_clamp() {
        let b: Binding = serde_json::from_str(
            r#"{"signal":"t","curve":[[30,0],[60,0.2],[80,1],[80,0.5],[90,0.5]]}"#,
        )
        .unwrap();
        let cases = [
            (0.0, 0.0),
            (30.0, 0.0),
            (45.0, 0.1),
            (60.0, 0.2),
            (70.0, 0.6),
            (79.9, 0.996),
            (80.0, 0.5), // the step's second point applies from 80 on
            (85.0, 0.5),
            (200.0, 0.5),
        ];
        for (v, want) in cases {
            assert!(
                (b.map(v) - want).abs() < 1e-4,
                "{v}: {} instead of {want}",
                b.map(v)
            );
        }
        assert_eq!(b.fallback_value(), 0.0, "the bottom of the curve");

        let mut p =
            live(r#"{"signal":"t","curve":[[0,10],[100,20]],"input":[0,1],"output":[0,1]}"#);
        let mut bus = SignalBus::new();
        assert_eq!(
            p.get(&bus, 0.016),
            10.0,
            "missing: the curve's first output"
        );
        bus.set("t", 50.0);
        assert_eq!(
            p.get(&bus, 0.016),
            15.0,
            "the curve wins over input and output"
        );
    }

    #[test]
    fn bad_curves_say_why() {
        for (bad, says) in [
            (
                r#"{"signal":"t","curve":[[1,1]]}"#,
                "at least 2 points (this one has 1)",
            ),
            (r#"{"signal":"t","curve":[]}"#, "at least 2 points"),
            (
                r#"{"signal":"t","curve":[[60,1],[50,0]]}"#,
                "sorted by input: point 2 (at 50) comes after point 1 (at 60)",
            ),
            (
                r#"{"signal":"t","curve":[[0,0],[1e39,1]]}"#,
                "curve point 2 must be two finite numbers",
            ),
        ] {
            let e = error(bad);
            assert!(e.contains(says), "{bad}: {e}");
        }
        let many: Vec<[f32; 2]> = (0..33).map(|i| [i as f32, 0.0]).collect();
        let json = serde_json::json!({ "signal": "t", "curve": many }).to_string();
        assert!(error(&json).contains("at most 32 points (this one has 33)"));
    }

    #[test]
    fn hysteresis_ignores_small_changes() {
        let mut bus = SignalBus::new();
        let mut p = live(r#"{"signal":"t","input":[0,100],"output":[0,100],"hysteresis":2}"#);
        let mut seen = Vec::new();
        for v in [50.0, 51.0, 51.9, 48.5, 52.5, 51.0, 55.0] {
            bus.set("t", v);
            seen.push((p.get(&bus, 0.016) * 100.0).round() / 100.0);
        }
        assert_eq!(seen, [50.0, 50.0, 50.0, 50.0, 52.5, 52.5, 55.0]);
        // Gone and back: the new value applies at once.
        bus.remove_prefix("t");
        assert_eq!(p.get(&bus, 0.016), 0.0);
        bus.set("t", 54.0);
        assert!((p.get(&bus, 0.016) - 54.0).abs() < 1e-3);

        for bad in [
            r#"{"signal":"t","hysteresis":-1}"#,
            r#"{"signal":"t","hysteresis":1e39}"#,
        ] {
            assert!(
                error(bad).contains("hysteresis must be a number from 0 up"),
                "{bad}"
            );
        }
        let p = serde_json::from_str::<Param>(r#"{"signal":"t","hysteresis":null}"#);
        assert!(
            matches!(p, Ok(Param::Bound(b)) if b.hysteresis == 0.0),
            "null: none"
        );
    }

    #[test]
    fn two_signals_combine() {
        let mut bus = SignalBus::new();
        bus.set("a", 30.0);
        bus.set("b", 50.0);
        let value = |op: &str, bus: &SignalBus| {
            let json = format!(
                r#"{{"signal":"a","input":[-100,100],"output":[-100,100],"combine":{{"op":"{op}","with":"b"}}}}"#
            );
            live(&json).get(bus, 0.016)
        };
        let ops = ["min", "max", "avg", "sum", "diff"];
        let got: Vec<f32> = ops.iter().map(|op| value(op, &bus)).collect();
        assert_eq!(got, [30.0, 50.0, 40.0, 80.0, -20.0]);

        // With b missing, min, max and avg use a; sum and diff fall back.
        bus.remove_prefix("b");
        let got: Vec<f32> = ops.iter().map(|op| value(op, &bus)).collect();
        assert_eq!(got, [30.0, 30.0, 30.0, -100.0, -100.0]);
        // With a missing too, everything falls back.
        bus.remove_prefix("a");
        assert_eq!(value("max", &bus), -100.0);

        assert!(
            error(r#"{"signal":"a","combine":{"op":"mul","with":"b"}}"#)
                .contains("unknown variant `mul`")
        );
        assert!(
            error(r#"{"signal":"a","combine":{"op":"max","with":" "}}"#)
                .contains("second signal's name")
        );
        assert!(error(r#"{"signal":"a","combine":{"op":"max"}}"#).contains("missing field `with`"));
    }

    /// Errors come through the effect and the scene that hold the binding, rather
    /// than "data did not match any variant".
    #[test]
    fn errors_reach_the_scene() {
        let scene = r#"{"layers": [{"effect": {"type": "gauge",
            "value": {"signal": "gpu.temp", "curve": [[1, 1]]}}}]}"#;
        let e = serde_json::from_str::<crate::scene::SceneSpec>(scene)
            .unwrap_err()
            .to_string();
        assert!(
            e.contains("the binding to gpu.temp: a curve needs at least 2 points"),
            "{e}"
        );
        let fine = r#"{"layers": [{"effect": {"type": "gauge",
            "value": {"signal": "gpu.temp", "curve": [[40, 0], [90, 1]], "hysteresis": 1}}}]}"#;
        assert!(serde_json::from_str::<crate::scene::SceneSpec>(fine).is_ok());
    }

    #[test]
    fn a_binding_to_the_beat_flashes_at_most_three_times_a_second() {
        for signal in ["audio.beat", "audio.src.1f2e3d4c.beat"] {
            let mut p = live(&format!(r#"{{"signal": "{signal}"}}"#));
            let mut bus = SignalBus::new();
            let (mut starts, mut prev, mut rising) = (0, 0.0, false);
            // Five beats a second for two seconds.
            for f in 0..120 {
                bus.set(signal, (-((f % 12) as f32) / 60.0 / 0.15).exp());
                let v = p.get(&bus, 1.0 / 60.0);
                let up = v > prev + 0.05;
                starts += usize::from(up && !rising);
                (prev, rising) = (v, up);
            }
            assert!((5..=7).contains(&starts), "{signal}: {starts} rises");
        }
        // Other signals pass as they come.
        let mut p = live(r#"{"signal": "audio.level"}"#);
        let mut bus = SignalBus::new();
        bus.set("audio.level", 1.0);
        assert_eq!(p.get(&bus, 1.0 / 60.0), 1.0);
    }
}
