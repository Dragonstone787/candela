//! ASUS GPU Tweak III's profile files (description 3.2 and 4.5): XML with one
//! profile's settings as the attributes of one element.
//!
//! The profile element is found wherever it is: the one that carries the
//! curve's point count or the boost clock (4.5; a tool that edits exported
//! files finds it three levels below the root, but nothing here relies on
//! that). A file with several such elements has several profiles.
//!
//! What is settled (14.1): the curve's points, a voltage in mV and an
//! absolute clock in MHz each, whole numbers. Files made for GPU Tweak III's
//! import by other tools hold each point's voltage and clock exchanged, which
//! [`read`] tells from the third copy of the voltages the file keeps (4.5).
//! What isn't: the slider values (boost clock, memory clock, power target,
//! temperature target), shown as read and never translated (14.1 b).

use serde::Serialize;
use std::collections::BTreeMap;

/// Where the program keeps its tuning profiles, below its program folder: one
/// folder per card, then the XML files (3.2).
pub const PROFILES_FOLDER: &str = "TuningProfiles";

/// The three modes GPU Tweak III makes from the card's BIOS table (3.2): file
/// names without `.xml`. `User Mode.xml` is the user's own.
pub const BUILT_IN_MODES: [&str; 3] = ["Oc Mode", "Silent Mode", "Default Mode"];

/// The curve's point count; with the boost clock, what marks a profile's
/// element (4.5).
const COUNT: &str = "OC_OV_OffsetNodeCounts";
const BOOST: &str = "_3D_GPUClock";

/// Room for this many points, as in Afterburner's block (4.3).
const MAX_POINTS: usize = 256;

/// The voltages a point may have (5.3, and 4.5's check of a file that is
/// neither plainly the usual way round nor plainly exchanged).
const VOLTS: std::ops::RangeInclusive<f64> = 400.0..=1300.0;

/// What one profile in a file says.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct TweakView {
    /// The name of the element that holds it.
    pub element: String,
    /// The card model text, where the file has it.
    pub model: Option<String>,
    /// The slider values as the file has them. What they mean (absolute or
    /// offset, which scale) isn't confirmed (14.1 b): never translated.
    pub gpu_clock_mhz: Option<f64>,
    pub memory_clock_mhz: Option<f64>,
    pub power_target_pct: Option<f64>,
    pub temp_target_c: Option<f64>,
    /// Its own V/F curve: (mV, absolute MHz) per point, the right way round.
    pub curve: Vec<(f64, f64)>,
    /// Whether the profile uses that curve (guess: 1 on, 0 off).
    pub curve_mode: Option<f64>,
    /// The file held the curve's voltages and clocks exchanged, as files made
    /// for GPU Tweak III's import do (4.5); `curve` is put back the right way.
    pub exchanged: bool,
    /// Why the curve can't be used, when it can't.
    pub curve_problem: Option<String>,
    /// Slider attributes whose value isn't a number.
    pub unreadable: Vec<String>,
    /// Settings in the profile Candela never imports (voltages, fans: 11).
    pub never: Vec<String>,
}

/// One element: its name and attributes (the first of a name wins).
struct Element {
    name: String,
    attrs: BTreeMap<String, String>,
}

/// Every element of the text with its attributes, in order. Lenient: the
/// nesting isn't checked, only that each tag is well formed.
fn elements(text: &str) -> Result<Vec<Element>, String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        rest = &rest[open + 1..];
        if let Some(after) = rest.strip_prefix("!--") {
            let end = after.find("-->").ok_or("a comment isn't closed")?;
            rest = &after[end + 3..];
            continue;
        }
        if rest.starts_with('!') || rest.starts_with('/') {
            let end = rest.find('>').ok_or("a tag isn't closed")?;
            rest = &rest[end + 1..];
            continue;
        }
        // A declaration (`<?xml …?>`) is read like an element, then dropped.
        let declaration = rest.starts_with('?');
        rest = rest.strip_prefix('?').unwrap_or(rest);
        let name_end = rest
            .find(|c: char| c.is_whitespace() || c == '>' || c == '/' || c == '?')
            .ok_or("a tag isn't closed")?;
        let name = rest[..name_end].to_string();
        rest = &rest[name_end..];
        let mut attrs = BTreeMap::new();
        loop {
            rest = rest.trim_start();
            if let Some(r) = rest.strip_prefix("?>").or_else(|| rest.strip_prefix("/>")).or_else(|| rest.strip_prefix('>')) {
                rest = r;
                break;
            }
            let eq = rest.find('=').ok_or("an attribute has no value")?;
            let key = rest[..eq].trim();
            if key.is_empty() || key.contains(['<', '>', '"', '\'']) {
                return Err("a tag isn't well formed".into());
            }
            let after = rest[eq + 1..].trim_start();
            let quote = after.chars().next().filter(|c| *c == '"' || *c == '\'').ok_or("an attribute's value isn't quoted")?;
            let body = &after[1..];
            let end = body.find(quote).ok_or("an attribute's value isn't closed")?;
            attrs.entry(key.to_string()).or_insert_with(|| unescape(&body[..end]));
            rest = &body[end + 1..];
        }
        if !declaration {
            out.push(Element { name, attrs });
        }
    }
    Ok(out)
}

fn unescape(v: &str) -> String {
    v.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// A value as GPU Tweak III writes numbers: a decimal integer, or one with a
/// decimal point (4.5: the reader allows that too); `None` for anything else.
pub fn number(v: &str) -> Option<f64> {
    let v = v.trim();
    let digits = v.strip_prefix('-').unwrap_or(v);
    let (whole, frac) = match digits.split_once('.') {
        Some((w, f)) if !f.is_empty() => (w, f),
        Some(_) => return None,
        None => (digits, ""),
    };
    let all = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if whole.is_empty() || !all(whole) || !all(frac) {
        return None;
    }
    v.parse::<f64>().ok().filter(|x| x.is_finite())
}

/// The voltage attributes Candela never imports (4.5 and 11): voltages, the
/// load line, the switching frequency.
const VOLTAGES: [(&str, &str); 9] = [
    ("_3D_GPUVoltage", "voltage"),
    ("MaxGPUVoltage", "voltage"),
    ("_3D_MemoryVoltage", "memory voltage"),
    ("VDDCI", "voltage"),
    ("_1V8Volt", "voltage"),
    ("_3V3Volt", "voltage"),
    ("_0V95Volt", "voltage"),
    ("LoadLine", "load line"),
    ("PowerFreq", "switching frequency"),
];

/// Whether `name` is one of the fan attributes (4.5's fan row): never imported.
fn is_fan(name: &str) -> bool {
    let numbered = |prefix: &str| name.strip_prefix(prefix).is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    ["FanDuty", "_0dBFan", "ExternalFanDuty"].iter().any(|p| name.starts_with(p))
        || numbered("GPUTemp")
        || ["FanNodeCounts", "TargetFanSpeed", "MinFanLimit", "TargetTemperature", "MaxOperatingTemperature"].contains(&name)
}

/// Every profile in a file's bytes; an error when the file holds none, or
/// when a profile's curve count and its points disagree (4.5: the file is
/// then unknown).
pub fn read(bytes: &[u8]) -> Result<Vec<TweakView>, String> {
    if bytes.len() as u64 > super::MAX_BYTES {
        return Err("the file is larger than 1 MB: not a profile".into());
    }
    let text = super::text(bytes).ok_or("the file isn't UTF-8 or UTF-16 text")?;
    let all = elements(&text)?;
    let model = all.iter().find_map(|e| e.attrs.get("Model_Name"));
    let profiles: Vec<&Element> = all
        .iter()
        .filter(|e| e.attrs.contains_key(COUNT) || e.attrs.contains_key(BOOST))
        .collect();
    if profiles.is_empty() {
        return Err("no GPU Tweak III profile in it (no element has a curve's point count or a boost clock)".into());
    }
    profiles.into_iter().map(|e| view(e, model)).collect()
}

/// One profile element read.
fn view(e: &Element, model: Option<&String>) -> Result<TweakView, String> {
    let attrs = &e.attrs;
    let mut unreadable = Vec::new();
    let mut num = |k: &str| {
        let v = attrs.get(k)?;
        let n = number(v);
        if n.is_none() {
            unreadable.push(k.to_string());
        }
        n
    };
    let mut view = TweakView {
        element: e.name.clone(),
        model: attrs
            .get("Model_Name")
            .or(model)
            .map(|m| m.trim().to_string())
            .filter(|m| !m.is_empty()),
        gpu_clock_mhz: num(BOOST),
        memory_clock_mhz: num("_3D_MemoryClock"),
        power_target_pct: num("PowerTarget"),
        temp_target_c: num("GPUTempTarget"),
        curve_mode: num("OC_OV_Offset_Mode"),
        ..TweakView::default()
    };
    view.unreadable = unreadable;
    for (name, what) in VOLTAGES {
        if attrs.contains_key(name) && !view.never.iter().any(|w| w == what) {
            view.never.push(what.to_string());
        }
    }
    if attrs.keys().any(|k| is_fan(k)) {
        view.never.push("fans".into());
    }
    if let Some(count) = attrs.get(COUNT) {
        match curve(attrs, count)? {
            Ok(c) => {
                view.curve = c.points;
                view.exchanged = c.exchanged;
            }
            Err(why) => view.curve_problem = Some(why),
        }
    }
    Ok(view)
}

/// A curve read the right way round.
struct CurveRead {
    points: Vec<(f64, f64)>,
    exchanged: bool,
}

/// The numbers `n` of the attributes `prefix`n.
fn numbers(attrs: &BTreeMap<String, String>, prefix: &str) -> Vec<usize> {
    attrs
        .keys()
        .filter_map(|k| k.strip_prefix(prefix))
        .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        .filter_map(|n| n.parse().ok())
        .collect()
}

/// Two whole-number values that are the same.
fn same(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.5
}

/// The curve's points (4.5). Each point has its voltage in `GPUVolOffset`n
/// and its absolute clock in `GPUClkOffset`n, and the file may keep the
/// voltage once more in `VolOffset`n; numbered from 0 (or from 1).
///
/// The outer error: the count and the points disagree (the file is unknown).
/// The inner one: the curve can't be used, and why.
fn curve(attrs: &BTreeMap<String, String>, count: &str) -> Result<Result<CurveRead, String>, String> {
    let count: usize = count
        .trim()
        .parse()
        .ok()
        .filter(|c| (1..=MAX_POINTS).contains(c))
        .ok_or_else(|| format!("its curve's point count ({}) isn't a number of points", count.trim()))?;
    let first = if attrs.contains_key("GPUVolOffset0") { 0 } else { 1 };
    let expected: Vec<usize> = (first..first + count).collect();
    let sorted = |mut v: Vec<usize>| {
        v.sort_unstable();
        v
    };
    let disagree = || format!("its curve's point count ({count}) and its points disagree");
    let with_vol = !numbers(attrs, "VolOffset").is_empty();
    for prefix in ["GPUVolOffset", "GPUClkOffset"].into_iter().chain(with_vol.then_some("VolOffset")) {
        if sorted(numbers(attrs, prefix)) != expected {
            return Err(disagree());
        }
    }
    let column = |prefix: &str, what: &str| -> Result<Vec<f64>, String> {
        expected
            .iter()
            .map(|n| number(&attrs[&format!("{prefix}{n}")]).ok_or_else(|| format!("its curve's point {n} has a {what} that isn't a number")))
            .collect()
    };
    let read = || -> Result<CurveRead, String> {
        let gv = column("GPUVolOffset", "voltage")?;
        let gc = column("GPUClkOffset", "clock")?;
        let vol = if with_vol { Some(column("VolOffset", "voltage")?) } else { None };
        let usual = vol.as_ref().is_some_and(|v| v.iter().zip(&gv).all(|(a, b)| same(*a, *b)));
        let exchanged = !usual && vol.as_ref().is_some_and(|v| is_exchanged(&gv, &gc, v));
        if !usual && !exchanged {
            // Neither plainly: the usual way round only when the voltages read
            // that way look like voltages (4.5).
            if gv.iter().any(|mv| !VOLTS.contains(mv)) {
                let lo = gv.iter().copied().fold(f64::INFINITY, f64::min);
                let hi = gv.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                return Err(format!(
                    "read the usual way, its voltages run from {lo} to {hi} mV, outside 400 to 1300 mV, and it isn't the exchanged kind either"
                ));
            }
            if let Some(w) = gv.windows(2).find(|w| w[1] < w[0]) {
                return Err(format!("read the usual way, its voltages fall from {} to {} mV", w[0], w[1]));
            }
        }
        // The voltage: the third copy where there is one (it keeps the card's
        // grid, where files made for the import repeat one voltage, 4.5).
        let volts = vol.unwrap_or_else(|| gv.clone());
        if let Some(mv) = volts.iter().find(|mv| !VOLTS.contains(*mv)) {
            return Err(format!("a voltage of {mv} mV is outside 400 to 1300 mV"));
        }
        if with_vol && let Some(w) = volts.windows(2).find(|w| w[1] <= w[0]) {
            return Err(format!("its voltages don't rise ({} mV, then {} mV)", w[0], w[1]));
        }
        let clocks = if exchanged { gv } else { gc };
        Ok(CurveRead {
            points: volts.into_iter().zip(clocks).collect(),
            exchanged,
        })
    };
    Ok(read())
}

/// Whether a curve holds its voltages and clocks exchanged (4.5): wherever
/// `GPUVolOffset`n isn't the voltage `VolOffset`n, `GPUClkOffset`n holds that
/// voltage instead.
///
/// The tools that write such files also give every point from the chosen
/// voltage up the same pair (the top clock and the chosen voltage), so in a
/// run of equal pairs the voltage is that of the run's first point (G14). The
/// description's rule says "equals `VolOffset`n" only; the run is the
/// builder's reading of its next paragraph (14.18).
fn is_exchanged(gv: &[f64], gc: &[f64], vol: &[f64]) -> bool {
    let mut start = 0;
    let mut any = false;
    for i in 0..vol.len() {
        if i > 0 && !(same(gv[i], gv[i - 1]) && same(gc[i], gc[i - 1])) {
            start = i;
        }
        if same(gv[i], vol[i]) {
            continue;
        }
        any = true;
        if !same(gc[i], vol[i]) && !same(gc[start], vol[start]) {
            return false;
        }
    }
    any
}

/// Whether a profile's model text names the card called `card` (5.2: the
/// card to offer first). The card's name without the maker's words
/// ("NVIDIA GeForce RTX 4090" is RTX4090) must appear in the model text
/// ("ROG-STRIX-RTX4090-O24G"), both compared as letters and digits only
/// (builder's rule, 14.19).
pub fn model_names_card(model: &str, card: &str) -> bool {
    let squash = |s: &str| s.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_uppercase()).collect::<String>();
    let words: Vec<&str> = card
        .split_whitespace()
        .filter(|w| !["NVIDIA", "GEFORCE", "AMD", "RADEON", "(TM)", "GRAPHICS"].contains(&w.to_ascii_uppercase().as_str()))
        .collect();
    let key = squash(&words.join(""));
    key.len() >= 4 && key.bytes().any(|b| b.is_ascii_digit()) && squash(model).contains(&key)
}
