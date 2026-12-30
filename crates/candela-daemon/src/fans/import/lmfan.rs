//! lm-sensors' fancontrol file, `/etc/fancontrol` (description 3.3, 4.7):
//! one variable per line, `NAME=<output>=<value> <output>=<value> …`, the
//! outputs PWM files relative to `/sys/class/hwmon` (or to
//! `/sys/bus/i2c/devices`, or absolute). Each output runs one straight line
//! from `MINTEMP` to `MAXTEMP`; raw PWM values are 0 to 255.
//!
//! A temperature "file" that starts with `!` is a command fancontrol runs:
//! never run here, and that output isn't imported (description 11).

use super::super::config::Combine;
use super::plan::{self, Input, Line, Offer, Outcome, Ref, Skip, Translated, fmt};
use super::points::round2;
use crate::calculated::{CalcKind, WINDOW_S};
use std::collections::BTreeMap;

/// The variables a file must have (description 5.5).
const REQUIRED: [&str; 6] = ["INTERVAL", "FCTEMPS", "MINTEMP", "MAXTEMP", "MINSTART", "MINSTOP"];

/// The reader's choice for the step after `MINTEMP` where the line starts at
/// `MINSTOP` (Candela's inputs rise strictly), °C.
const STEP: f64 = 0.1;

/// One PWM output's settings.
#[derive(Clone, Debug, PartialEq)]
pub struct Output {
    pub pwm: String,
    pub temp: String,
    pub min_temp: Option<f64>,
    pub max_temp: Option<f64>,
    pub min_start: Option<f64>,
    pub min_stop: Option<f64>,
    pub min_pwm: f64,
    pub max_pwm: f64,
    pub average: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LmFile {
    pub interval: f64,
    pub outputs: Vec<Output>,
    /// `hwmonN` → its device path (`devices/platform/nct6775.656`).
    pub devpath: BTreeMap<String, String>,
    /// `hwmonN` → its chip name (`nct6798`).
    pub devname: BTreeMap<String, String>,
}

/// Whether a path is in one of the forms fancontrol takes (4.7).
fn known_path(p: &str) -> bool {
    let first = p.split('/').next().unwrap_or("");
    let hwmon = first.strip_prefix("hwmon").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    let i2c = first
        .split_once('-')
        .is_some_and(|(bus, addr)| !bus.is_empty() && bus.bytes().all(|b| b.is_ascii_digit()) && addr.len() == 4 && addr.bytes().all(|b| b.is_ascii_hexdigit()));
    (p.starts_with('/') || hwmon || i2c) && p.contains('/')
}

/// The `hwmonN` a path is under, for the hwmon form.
pub fn hwmon_of(p: &str) -> Option<&str> {
    let first = p.split('/').next()?;
    first.strip_prefix("hwmon").filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).map(|_| first)
}

/// Reads the file (4.7); refuses one without a required variable or with an
/// output in an unknown path form (5.5).
pub fn parse(bytes: &[u8]) -> Result<LmFile, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "not text")?;
    let mut vars: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((name, rest)) = line.split_once('=') else {
            return Err(format!("a line that isn’t NAME=…: {line:?}"));
        };
        let entries = rest
            .split_whitespace()
            .map(|e| e.split_once('=').map(|(k, v)| (k.to_string(), v.to_string())).unwrap_or((String::new(), e.to_string())))
            .collect();
        vars.insert(name.trim().to_string(), entries);
    }
    if let Some(missing) = REQUIRED.iter().find(|v| !vars.contains_key(**v)) {
        return Err(format!("{missing} is missing: not a complete fancontrol file"));
    }
    let interval = vars["INTERVAL"].first().and_then(|(_, v)| v.parse::<f64>().ok()).filter(|v| *v >= 1.0).ok_or("INTERVAL isn’t a number of seconds")?;
    let map = |name: &str| -> BTreeMap<String, String> { vars.get(name).into_iter().flatten().cloned().collect() };
    let numbers = |name: &str| -> BTreeMap<String, f64> {
        vars.get(name).into_iter().flatten().filter_map(|(k, v)| Some((k.clone(), v.parse::<f64>().ok().filter(|v| v.is_finite())?))).collect()
    };
    let (min_temp, max_temp, min_start, min_stop) = (numbers("MINTEMP"), numbers("MAXTEMP"), numbers("MINSTART"), numbers("MINSTOP"));
    let (min_pwm, max_pwm, average) = (numbers("MINPWM"), numbers("MAXPWM"), numbers("AVERAGE"));
    let mut outputs = Vec::new();
    for (pwm, temp) in map("FCTEMPS") {
        if !known_path(&pwm) || (!temp.starts_with('!') && !known_path(&temp)) {
            return Err(format!("{pwm}={temp}: a path in a form Candela doesn’t know"));
        }
        outputs.push(Output {
            min_temp: min_temp.get(&pwm).copied(),
            max_temp: max_temp.get(&pwm).copied(),
            min_start: min_start.get(&pwm).copied(),
            min_stop: min_stop.get(&pwm).copied(),
            min_pwm: min_pwm.get(&pwm).copied().unwrap_or(0.0),
            max_pwm: max_pwm.get(&pwm).copied().unwrap_or(255.0),
            average: average.get(&pwm).copied().unwrap_or(1.0),
            pwm,
            temp,
        });
    }
    Ok(LmFile { interval, outputs, devpath: map("DEVPATH"), devname: map("DEVNAME") })
}

/// `hwmon2/pwm2` as people read it: "pwm2 of nct6798".
fn label(f: &LmFile, path: &str) -> String {
    let last = path.rsplit('/').next().unwrap_or(path).trim_end_matches("_input");
    match hwmon_of(path).and_then(|h| f.devname.get(h)) {
        Some(chip) => format!("{last} of {chip}"),
        None => path.to_string(),
    }
}

fn reference(f: &LmFile, path: &str) -> Ref {
    let h = hwmon_of(path);
    Ref {
        id: path.to_string(),
        name: Some(label(f, path)),
        device: h.and_then(|h| f.devname.get(h).cloned()),
        path: h.and_then(|h| f.devpath.get(h).cloned()),
        note: h.is_none().then(|| "not under /sys/class/hwmon: pick the channel or sensor".to_string()),
    }
}

/// One output's curve (6.1): (`MINTEMP`, `MINPWM`), then, when `MINSTOP`
/// differs, the line from (`MINTEMP`, `MINSTOP`) a step later, then
/// (`MAXTEMP`, `MAXPWM`), each PWM × 100 / 255.
fn curve(o: &Output) -> Result<Vec<[f64; 2]>, String> {
    let (Some(t0), Some(t1), Some(stop)) = (o.min_temp, o.max_temp, o.min_stop) else {
        return Err("MINTEMP, MAXTEMP or MINSTOP is missing for it".into());
    };
    if t0.partial_cmp(&t1) != Some(std::cmp::Ordering::Less) {
        return Err("its MINTEMP isn’t below its MAXTEMP".into());
    }
    if o.min_pwm > o.max_pwm {
        return Err("MINPWM above MAXPWM: an inverted output, which Candela’s percent can’t say".into());
    }
    for v in [o.min_pwm, o.max_pwm, stop] {
        if !(0.0..=255.0).contains(&v) {
            return Err(format!("a PWM value of {}: outside 0 to 255", fmt(v)));
        }
    }
    let pct = |raw: f64| raw * 100.0 / 255.0;
    let mut pts = vec![[t0, pct(o.min_pwm)]];
    if stop != o.min_pwm {
        let t = t0 + STEP;
        pts.push([t, pct(stop + (o.max_pwm - stop) * (t - t0) / (t1 - t0))]);
    }
    pts.push([t1, pct(o.max_pwm)]);
    Ok(pts)
}

/// Translates a fancontrol file: one offer per output.
pub fn translate(f: &LmFile) -> Translated {
    let mut out = Translated::default();
    for o in &f.outputs {
        let mut notes = Vec::new();
        let mut left_out = vec![Skip::new(format!("Checks every {} s", fmt(f.interval)), "Candela runs its curves every second")];
        if let Some(s) = o.min_start {
            left_out.push(Skip::new(format!("Start at {} % ({} of 255) when the fan stood", fmt(round2(s * 100.0 / 255.0)), fmt(s)), "Candela measures it itself: Cooling → Test fans"));
        }
        let outcome = if o.temp.starts_with('!') {
            Outcome::No { why: "its temperature comes from a command fancontrol runs; Candela never runs it: pick a sensor and make the curve yourself".into(), members: Vec::new(), approx: None }
        } else {
            match curve(o) {
                Err(why) => Outcome::No { why, members: Vec::new(), approx: None },
                Ok(points) => {
                    let mut input = Input::Sensor(reference(f, &o.temp));
                    if o.average > 1.0 {
                        let window = o.average * f.interval;
                        if window >= WINDOW_S.0 {
                            let window = window.min(WINDOW_S.1);
                            notes.push(format!("fancontrol averages the last {} readings; Candela uses a moving average over {} s (about the same).", fmt(o.average), fmt(window)));
                            input = Input::Calc { name: format!("{} average", label(f, &o.temp)), kind: CalcKind::MovingAverage, inputs: vec![input], offset: 0.0, window_s: window };
                        }
                    }
                    let line = Line { points, inputs: vec![input], combine: Combine::Max, hysteresis: 0.0, rpm: false };
                    match plan::finish(&line, 0.0, &mut notes) {
                        Ok(p) => Outcome::Curve(p),
                        Err(why) => Outcome::No { why, members: Vec::new(), approx: None },
                    }
                }
            }
        };
        let name = label(f, &o.pwm);
        out.offers.push(Offer { key: format!("output:{}", o.pwm), name, kind: "fancontrol".into(), outputs: vec![reference(f, &o.pwm)], outcome, left_out, notes });
    }
    out
}
