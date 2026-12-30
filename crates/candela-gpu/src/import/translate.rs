//! One saved set into Candela's values for one card (description 6 and 7).
//!
//! Every value is checked against the limits the card states now, one by one,
//! as a preset's values are ([`crate::presets::check`]): one that doesn't fit
//! is left out with the reason and the others stay; nothing is clamped (5.3).

use super::afterburner::{CardFile, CurvePoint, Set, SetRead};
use super::tweak::TweakView;
use crate::guard::Limit;
use crate::model::{Control, GpuReading, NO_LIMIT, Setting, Unit, Values, Vendor, is_no_limit};
use serde::Serialize;

/// Points whose stock clock is below this are placeholders the driver ignores:
/// left out of every calculation (4.3).
const COUNTS_FROM: f64 = 500.0;
/// Clocks within this of each other are the same point of a flat top or of a
/// uniform offset (4.4, 7.3 step 2).
const SAME: f64 = 1.0;
/// The highest clock a counting point may have (5.3).
const TOP_CLOCK: f64 = 4500.0;
/// One clock step: stock clocks from two sources further apart than this are
/// shown both (7.4).
const STEP: f64 = 15.0;

/// One point of the card's own stock V/F curve, read from the card (7.4 step 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StockPoint {
    pub mv: f64,
    pub mhz: f64,
}

/// The card a set is translated for: its reading and, where Candela read it,
/// its stock V/F curve (none yet: description 10's NVAPI read isn't built).
#[derive(Clone, Copy, Debug)]
pub struct Card<'a> {
    pub gpu: &'a GpuReading,
    pub stock_curve: Option<&'a [StockPoint]>,
}

/// A value Candela would set, and where it comes from.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Line {
    /// The setting's key in `GET /api/gpu` (`core_offset`).
    pub setting: &'static str,
    /// The preset's field (`core_offset_mhz`).
    pub field: &'static str,
    /// `None`: NVIDIA's "no limit".
    pub value: Option<f64>,
    pub unit: Unit,
    /// What in the file it comes from, in words.
    pub from: String,
}

/// Something in the set that isn't imported, and why.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Skip {
    pub what: String,
    pub why: String,
}

/// A clock difference at one voltage.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Gap {
    pub mhz: f64,
    pub mv: f64,
}

/// What the curve is (4.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    /// One offset on every point: the offset slider.
    Uniform,
    /// One clock from a voltage on: an undervolt.
    Flattened,
    /// Anything else (the OC scanner's curve, a hand-shaped one).
    Shaped,
}

/// What the translation made of the set's curve.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CurveReport {
    pub shape: Shape,
    /// Flattened: the flat top's clock F.
    pub flat_mhz: Option<f64>,
    /// Flattened: the voltage V where it starts.
    pub knee_mv: Option<f64>,
    /// The core clock offset it comes to.
    pub offset_mhz: Option<f64>,
    /// Where the stock clocks came from (`None` when none was reliable).
    pub stock_from: Option<String>,
    /// Flattened: the stock clock at V.
    pub stock_at_knee_mhz: Option<f64>,
    /// Flattened: below V, the most Candela's curve runs faster than the
    /// file's (less voltage margin there), and the least.
    pub faster_below: Option<Gap>,
    pub least_below: Option<Gap>,
    /// Shaped: the most the file raised a point above stock.
    pub best_mhz: Option<Gap>,
    /// What the user must know before adding it (the below-V difference).
    pub warning: Option<String>,
}

/// A set turned into Candela's values for one card.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Translation {
    /// The preset's values: what Candela would set.
    pub values: Values,
    /// The same, one by one, with where each comes from.
    pub lines: Vec<Line>,
    pub skipped: Vec<Skip>,
    pub notes: Vec<String>,
    pub curve: Option<CurveReport>,
    /// Why nothing of the set can be imported.
    pub refused: Option<String>,
}

impl Translation {
    /// Whether it can become a preset.
    pub fn importable(&self) -> bool {
        self.refused.is_none() && !self.values.is_empty()
    }

    fn refuse(why: impl Into<String>) -> Self {
        Translation {
            refused: Some(why.into()),
            ..Translation::default()
        }
    }

    fn skip(&mut self, what: impl Into<String>, why: impl Into<String>) {
        self.skipped.push(Skip {
            what: what.into(),
            why: why.into(),
        });
    }

    /// Takes `value` for `setting` when the card has the setting and the value
    /// fits its limits now; else lists it as skipped with the card's reason.
    fn put(&mut self, gpu: &GpuReading, setting: Setting, value: f64, from: String) {
        let field = gpu.field(setting);
        let mut one = Values::default();
        one.set(field, Some(value));
        match crate::presets::check(gpu, &one) {
            Ok(()) => {
                self.values.set(field, Some(value));
                self.lines.push(Line {
                    setting: setting.key(),
                    field,
                    value: (!is_no_limit(value)).then_some(value),
                    unit: gpu.unit(setting),
                    from,
                });
            }
            Err(why) => {
                let shown = if is_no_limit(value) {
                    "no limit".to_string()
                } else {
                    format!("{value} {}", gpu.unit(setting).symbol())
                };
                self.skip(format!("{} {}", setting.label(), shown.trim_end()), why);
            }
        }
    }
}

/// Section `section` of an Afterburner card file, for `card` (description 6.1
/// and 6.2). The file must be the card's (5.1); the daemon matches them.
pub fn afterburner(file: &CardFile, section: &str, card: Card<'_>) -> Translation {
    let set = match file.set(section) {
        None | Some(SetRead::Empty) => {
            return Translation::refuse("this set holds nothing (never saved, or nothing applied at start)");
        }
        Some(SetRead::Refused(why)) => return Translation::refuse(format!("this set can't be read: {why}")),
        Some(SetRead::Read(set)) => set,
    };
    let mut t = match card.gpu.vendor {
        Vendor::Nvidia => nvidia(set, file, card),
        Vendor::Amd => amd(set, card.gpu),
    };
    // Applying stays the usual way, with its trial (7.1 step 6).
    t.notes.push(
        "Adding it saves a preset only. Applying it is the usual change, with “Keep these values?” after."
            .into(),
    );
    t
}

/// What a GPU Tweak III curve that can't be translated is listed as.
pub const TWEAK_CURVE: &str = "V/F curve";

/// One profile of a GPU Tweak III file, for `card` (description 6.3): its
/// V/F curve only. The slider values (boost clock, memory clock, power
/// target, temperature target) aren't translated until a real file confirms
/// what they hold (14.1 b); the page shows them as read. The card must be the
/// file's card folder's, or the one the user chose for an exported file (5.2).
pub fn gpu_tweak(view: &TweakView, card: Card<'_>) -> Translation {
    let mut t = Translation::default();
    tweak_curve(&mut t, view, card);
    for what in &view.never {
        if what == "fans" {
            t.skip("fan settings", "Candela's fan control has its own curves: fan settings are never imported");
        } else {
            t.skip(format!("{what} settings"), "Candela never imports GPU Tweak III's voltage settings");
        }
    }
    t.notes.push(
        "Adding it saves a preset only. Applying it is the usual change, with “Keep these values?” after."
            .into(),
    );
    t
}

/// 6.3: with its curve switched on, the curve as a flattened or shaped one
/// (7.3), each point's clock the file's absolute clock.
fn tweak_curve(t: &mut Translation, view: &TweakView, card: Card<'_>) {
    let gpu = card.gpu;
    if let Some(why) = &view.curve_problem {
        t.skip(TWEAK_CURVE, format!("it can't be used: {why}"));
        return;
    }
    if view.curve.is_empty() {
        return;
    }
    if view.curve_mode != Some(1.0) {
        // On is taken to be 1 (4.5, low); anything else isn't imported.
        let why = match view.curve_mode {
            Some(0.0) => "the profile has its curve switched off".to_string(),
            Some(m) => format!("the profile's curve switch holds {m}, not the 1 taken to mean on"),
            None => "the profile doesn't say that it uses its curve".to_string(),
        };
        t.skip(TWEAK_CURVE, why);
        return;
    }
    if gpu.vendor != Vendor::Nvidia {
        t.skip(TWEAK_CURVE, "a GPU Tweak III curve is described for NVIDIA cards only");
        return;
    }
    if view.exchanged {
        t.notes.push("This file holds its curve's voltages and clocks exchanged, as files made for GPU Tweak III's import do: Candela read it the right way round.".into());
    }
    // 7.4 step 1 only: the file has no stock clocks of its own, and whether
    // the card folder's Default Mode.xml holds stock is open (14.1 d).
    let Some(stock) = card.stock_curve else {
        t.skip(
            TWEAK_CURVE,
            "Candela needs this card's stock V/F curve to translate it, and doesn't read that from the card yet",
        );
        return;
    };
    let matches = stock.len() == view.curve.len()
        && stock.iter().zip(&view.curve).all(|(s, (mv, _))| (s.mv - mv).abs() <= 1.0);
    if !matches {
        t.skip(
            TWEAK_CURVE,
            "its points don't match this card's (their number or voltages differ): it is from another card or driver",
        );
        return;
    }
    let from = "this card's stock curve";
    let points: Vec<(CurvePoint, f64)> = view
        .curve
        .iter()
        .zip(stock)
        .filter(|(_, s)| s.mhz >= COUNTS_FROM)
        .map(|((mv, mhz), s)| {
            let p = CurvePoint {
                mv: *mv,
                base: *mhz,
                offset: 0.0,
            };
            (p, s.mhz)
        })
        .collect();
    if let Some((p, _)) = points.iter().find(|(p, _)| !(p.clock() > 0.0 && p.clock() <= TOP_CLOCK)) {
        t.skip(TWEAK_CURVE, format!("it runs {} MHz at {} mV, not a clock a card runs", p.clock(), p.mv));
        return;
    }
    if points.len() < 2 {
        t.skip(TWEAK_CURVE, "it has too few points above the placeholder clocks");
        return;
    }
    let takes_limit = matches!(gpu.control(Setting::CoreClockMax), Some(Control::Supported { .. }));
    // The same raise over stock everywhere: the offset slider (4.4).
    let raises: Vec<f64> = points.iter().map(|(p, s)| p.clock() - s).collect();
    let lo = raises.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = raises.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if hi - lo <= SAME {
        let o = ((hi + lo) / 2.0).round();
        t.curve = Some(CurveReport {
            shape: Shape::Uniform,
            offset_mhz: Some(o),
            stock_from: Some(from.into()),
            ..report()
        });
        t.put(gpu, Setting::CoreOffset, o, format!("{o:+} MHz over {from} on every point"));
        if takes_limit {
            t.put(gpu, Setting::CoreClockMax, NO_LIMIT, "the curve has no flat top".into());
        }
        return;
    }
    match flat_top(&points) {
        Some(knee) => flattened(t, &points, knee, from, card, takes_limit),
        None => shaped(t, &points, from, takes_limit, gpu),
    }
}

/// Rounds a kHz value to whole MHz.
fn mhz(khz: i64) -> f64 {
    (khz as f64 / 1000.0).round()
}

fn listed_fans(t: &mut Translation, set: &Set) {
    if !set.fans.is_empty() {
        t.skip(
            format!("fan settings ({})", set.fans.join(", ")),
            "Candela's fan control has its own curves: fan settings are never imported",
        );
    }
}

fn listed_voltage_boost(t: &mut Translation, set: &Set) {
    if let Some(v) = set.voltage_boost.filter(|v| *v != 0) {
        t.skip(
            format!("voltage boost {v} %"),
            "it raises the voltage: Candela never imports that",
        );
    }
}

/// The default power limit in watts, or why there's none.
fn default_watts(gpu: &GpuReading) -> Result<f64, String> {
    match &gpu.power_limit {
        Control::Supported { range, .. } => range
            .default
            .ok_or_else(|| "the driver states no default power limit for this card".to_string()),
        Control::Unsupported { reason, .. } => Err(format!("this card has no power limit Candela can set: {reason}")),
    }
}

fn nvidia(set: &Set, file: &CardFile, card: Card<'_>) -> Translation {
    let gpu = card.gpu;
    let mut t = Translation::default();
    if let Some(pct) = set.power {
        match default_watts(gpu) {
            Ok(w) => {
                let watts = (w * pct as f64 / 100.0).round();
                t.put(gpu, Setting::PowerLimit, watts, format!("power limit {pct} % of this card's default {w} W"));
            }
            Err(why) => t.skip(format!("power limit {pct} %"), why),
        }
    }
    core(&mut t, set, file, card);
    if let Some(khz) = set.mem_boost_khz {
        let v = mhz(khz) * 2.0;
        t.put(
            gpu,
            Setting::MemOffset,
            v,
            format!("memory offset {:+} MHz in Afterburner, which counts half the effective rate Candela uses", mhz(khz)),
        );
    }
    if let Some(c) = set.thermal {
        t.put(gpu, Setting::TempTarget, c as f64, format!("temperature limit {c} °C"));
        if t.values.temp_target_c.is_some() {
            t.notes.push("Afterburner's temperature limit is taken to be the same target temperature Candela sets (not yet confirmed on a card).".into());
        }
    }
    if let Some(khz) = set.core_clock_khz {
        t.skip(
            format!("absolute core clock {khz}"),
            "its unit on NVIDIA files is unknown",
        );
    }
    listed_voltage_boost(&mut t, set);
    listed_fans(&mut t, set);
    t
}

/// The core clock offset and limit (6.1, 7.3).
fn core(t: &mut Translation, set: &Set, file: &CardFile, card: Card<'_>) {
    let gpu = card.gpu;
    let takes_limit = matches!(gpu.control(Setting::CoreClockMax), Some(Control::Supported { .. }));
    let Some(curve) = &set.curve else {
        // No curve (Maxwell): the slider alone.
        if let Some(khz) = set.core_boost_khz {
            t.put(gpu, Setting::CoreOffset, mhz(khz), format!("core offset {:+} MHz", mhz(khz)));
            if takes_limit {
                t.put(gpu, Setting::CoreClockMax, NO_LIMIT, "no core clock limit in the file".into());
            }
        }
        return;
    };
    let what = "core clock offset and limit (from the curve)";
    if curve.word8 != 0 {
        t.skip(
            what,
            format!("the curve's header holds a value not seen on NVIDIA files ({:#x}; it might be a locked point)", curve.word8),
        );
        return;
    }
    if let Some(offset) = uniform(&curve.points) {
        let o = offset.round();
        if let Some(khz) = set.core_boost_khz
            && (mhz(khz) - o).abs() > SAME
        {
            t.notes.push(format!(
                "The file's core offset slider says {:+} MHz, its curve {o:+} MHz on every point: the curve is what Afterburner applies, so it is taken.",
                mhz(khz)
            ));
        }
        t.curve = Some(CurveReport {
            shape: Shape::Uniform,
            offset_mhz: Some(o),
            ..report()
        });
        t.put(gpu, Setting::CoreOffset, o, format!("core offset {o:+} MHz on every point of the curve"));
        if takes_limit {
            t.put(gpu, Setting::CoreClockMax, NO_LIMIT, "the curve has no flat top".into());
        }
        return;
    }
    let stock = match stock(curve.points.as_slice(), file, card) {
        Ok(s) => s,
        Err(why) => {
            t.skip(what, why);
            return;
        }
    };
    t.notes.extend(stock.notes.iter().cloned());
    let points: Vec<(CurvePoint, f64)> = curve
        .points
        .iter()
        .zip(&stock.clocks)
        .filter(|(_, s)| **s >= COUNTS_FROM)
        .map(|(p, s)| (*p, *s))
        .collect();
    if let Some((p, _)) = points.iter().find(|(p, _)| !(p.clock() > 0.0 && p.clock() <= TOP_CLOCK)) {
        t.skip(what, format!("the curve runs {} MHz at {} mV, not a clock a card runs", p.clock(), p.mv));
        return;
    }
    if points.len() < 2 {
        t.skip(what, "the curve has too few points above the placeholder clocks");
        return;
    }
    match flat_top(&points) {
        Some(knee) => flattened(t, &points, knee, &stock.from, card, takes_limit),
        None => shaped(t, &points, &stock.from, takes_limit, gpu),
    }
}

fn report() -> CurveReport {
    CurveReport {
        shape: Shape::Shaped,
        flat_mhz: None,
        knee_mv: None,
        offset_mhz: None,
        stock_from: None,
        stock_at_knee_mhz: None,
        faster_below: None,
        least_below: None,
        best_mhz: None,
        warning: None,
    }
}

/// The one offset of a curve whose points (above the placeholders) all have
/// it within 1 MHz; `None` otherwise (4.4).
fn uniform(points: &[CurvePoint]) -> Option<f64> {
    let offsets: Vec<f64> = points
        .iter()
        .filter(|p| p.base >= COUNTS_FROM)
        .map(|p| p.offset)
        .collect();
    let lo = offsets.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = offsets.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    (!offsets.is_empty() && hi - lo <= SAME).then(|| (hi + lo) / 2.0)
}

/// The index (into the counting points) where a flat top starts: every point
/// from there on within 1 MHz of the highest clock, at least two (7.3 steps
/// 1 to 3).
fn flat_top(points: &[(CurvePoint, f64)]) -> Option<usize> {
    let top = points.iter().map(|(p, _)| p.clock()).fold(f64::NEG_INFINITY, f64::max);
    let knee = points.iter().position(|(p, _)| p.clock() >= top - SAME)?;
    let flat = points[knee..].iter().all(|(p, _)| (p.clock() - top).abs() <= SAME);
    (flat && points.len() - knee >= 2).then_some(knee)
}

/// 7.3 steps 4 to 6: limit F, offset F − s(V).
fn flattened(
    t: &mut Translation,
    points: &[(CurvePoint, f64)],
    knee: usize,
    from: &str,
    card: Card<'_>,
    takes_limit: bool,
) {
    let gpu = card.gpu;
    let (k, s_knee) = points[knee];
    let top = points[knee..].iter().map(|(p, _)| p.clock()).fold(f64::NEG_INFINITY, f64::max);
    // Whole MHz, never above the file's clock.
    let f = (top + 0.01).floor();
    let o = (f - s_knee).round();
    let below: Vec<Gap> = points[..knee]
        .iter()
        .map(|(p, s)| Gap {
            mhz: s + o - p.clock(),
            mv: p.mv,
        })
        .collect();
    let most = below.iter().copied().reduce(|a, b| if b.mhz > a.mhz { b } else { a });
    let least = below.iter().copied().reduce(|a, b| if b.mhz < a.mhz { b } else { a });
    let warning = most.filter(|g| g.mhz > 0.5).map(|g| {
        format!(
            "Below {} mV Candela's settings run the card faster than this curve: up to {:+} MHz (at {} mV), so with less voltage margin there. The file's curve held those points lower.",
            k.mv, g.mhz.round(), g.mv
        )
    });
    t.curve = Some(CurveReport {
        shape: Shape::Flattened,
        // The file's clock, in its half-MHz steps (Pascal).
        flat_mhz: Some((top * 2.0).round() / 2.0),
        knee_mv: Some(k.mv),
        offset_mhz: Some(o),
        stock_from: Some(from.to_string()),
        stock_at_knee_mhz: Some(s_knee),
        faster_below: most,
        least_below: least,
        warning,
        ..report()
    });
    let what = format!("core clock limit {f} MHz with offset {o:+} MHz (the flattened curve)");
    if !takes_limit {
        let why = match gpu.control(Setting::CoreClockMax) {
            Some(Control::Unsupported { reason, .. }) => format!("this card has no core clock limit Candela can set ({reason}), and a flattened curve needs one"),
            _ => "this card has no core clock limit in Candela (cards before Volta), and a flattened curve needs one".into(),
        };
        t.skip(what, why);
        return;
    }
    let range = gpu.control(Setting::CoreOffset).and_then(Control::range);
    let stock_top = Limit::of(gpu, Setting::CoreClockMax).map(|l| l.max);
    if let (Some(r), Some(top)) = (range, stock_top) {
        if f > top + r.max {
            t.skip(what, format!("{f} MHz is above this card's stock top {top} MHz plus its largest core offset {} MHz", r.max));
            return;
        }
        if f > top {
            t.notes.push(format!("{f} MHz is above this card's stock top clock of {top} MHz: an overclock."));
        }
    }
    let mut both = Translation::default();
    both.put(gpu, Setting::CoreClockMax, f, String::new());
    both.put(gpu, Setting::CoreOffset, o, String::new());
    if let Some(s) = both.skipped.into_iter().next() {
        t.skip(what, s.why);
        return;
    }
    t.put(gpu, Setting::CoreClockMax, f, format!("the curve's flat top: {f} MHz from {} mV", k.mv));
    t.put(
        gpu,
        Setting::CoreOffset,
        o,
        format!("{f} MHz less the stock {s_knee} MHz at {} mV ({from}), so the card reaches {f} MHz there", k.mv),
    );
}

/// 7.3 step 7: the largest offset that keeps Candela's curve at or below the
/// file's everywhere, without a limit.
fn shaped(t: &mut Translation, points: &[(CurvePoint, f64)], from: &str, takes_limit: bool, gpu: &GpuReading) {
    let gaps: Vec<Gap> = points
        .iter()
        .map(|(p, s)| Gap {
            mhz: p.clock() - s,
            mv: p.mv,
        })
        .collect();
    let least = gaps.iter().copied().reduce(|a, b| if b.mhz < a.mhz { b } else { a }).expect("two points or more");
    let best = gaps.iter().copied().reduce(|a, b| if b.mhz > a.mhz { b } else { a }).expect("two points or more");
    let o = (least.mhz + 0.01).floor();
    t.curve = Some(CurveReport {
        shape: Shape::Shaped,
        offset_mhz: Some(o),
        stock_from: Some(from.to_string()),
        best_mhz: Some(best),
        warning: Some(format!(
            "Candela has one offset for the whole curve, so this curve's shape can't be kept: {o:+} MHz keeps every point at or below the file's (it reached {:+} MHz at {} mV).",
            best.mhz.round(),
            best.mv
        )),
        ..report()
    });
    t.put(gpu, Setting::CoreOffset, o, format!("the smallest raise over stock on the curve: {o:+} MHz at {} mV ({from})", least.mv));
    if takes_limit {
        t.put(gpu, Setting::CoreClockMax, NO_LIMIT, "the curve has no flat top".into());
    }
}

/// The stock clock at each of the curve's points, where it came from, and
/// what the other sources said.
struct Stock {
    clocks: Vec<f64>,
    from: String,
    notes: Vec<String>,
}

/// 7.4: the card's curve, else a stock copy in the same file, else the set's
/// own bases when they look like stock; the reason when none is reliable.
fn stock(points: &[CurvePoint], file: &CardFile, card: Card<'_>) -> Result<Stock, String> {
    let stock_top = Limit::of(card.gpu, Setting::CoreClockMax).map(|l| l.max);
    let copy = stock_copy(points, file);
    let own = own_bases(points, stock_top);
    let mut sources: Vec<(String, Vec<f64>)> = Vec::new();
    if let Some(curve) = card.stock_curve {
        let same = curve.len() == points.len()
            && curve.iter().zip(points).all(|(c, p)| (c.mv - p.mv).abs() <= 1.0);
        if !same {
            return Err("the curve's points don't match this card's: it is from another card or driver".into());
        }
        sources.push(("this card's stock curve".into(), curve.iter().map(|c| c.mhz).collect()));
    }
    if let Some((name, clocks)) = copy {
        sources.push((format!("the stock copy in the file's {name} set"), clocks));
    }
    match own {
        Ok(clocks) => sources.push(("this set's own stock clocks".into(), clocks)),
        Err(why) if sources.is_empty() => {
            return Err(format!(
                "Candela needs this card's stock curve to translate the curve: the file holds no stock copy, and {why}"
            ));
        }
        Err(_) => {}
    }
    let mut sources = sources.into_iter();
    let (from, clocks) = sources.next().expect("one source at least");
    let mut notes = Vec::new();
    for (other, theirs) in sources {
        let (most, at) = clocks
            .iter()
            .zip(&theirs)
            .zip(points)
            .filter(|((s, _), _)| **s >= COUNTS_FROM)
            .map(|((a, b), p)| ((a - b).abs(), p.mv))
            .fold((0.0, 0.0), |m, x| if x.0 > m.0 { x } else { m });
        if most > STEP {
            notes.push(format!(
                "The stock clocks differ by up to {} MHz (at {at} mV) between {from} and {other}: the stock curve moves with the temperature. Candela uses {from}.",
                most.round()
            ));
        }
    }
    Ok(Stock { clocks, from, notes })
}

/// 7.4 step 2: a set of the same file with the same points, every offset 0
/// and no core offset key; `Defaults` first.
fn stock_copy(points: &[CurvePoint], file: &CardFile) -> Option<(String, Vec<f64>)> {
    let order = std::iter::once("Defaults").chain(file.sets.iter().map(|(n, _)| n.as_str()).filter(|n| *n != "Defaults"));
    for name in order {
        let Some(SetRead::Read(other)) = file.set(name) else {
            continue;
        };
        let Some(c) = other.curve.as_ref().filter(|_| other.is_stock()) else {
            continue;
        };
        if c.points.len() == points.len() && c.points.iter().zip(points).all(|(a, b)| (a.mv - b.mv).abs() <= 1.0) {
            return Some((name.to_string(), c.points.iter().map(|p| p.base).collect()));
        }
    }
    None
}

/// 7.4 step 3: the set's own bases, when they never fall from one counting
/// point to the next and none is above the card's stock top.
fn own_bases(points: &[CurvePoint], stock_top: Option<f64>) -> Result<Vec<f64>, String> {
    let top = stock_top.ok_or("the card states no stock top clock to check the set's own against")?;
    let counting: Vec<&CurvePoint> = points.iter().filter(|p| p.base >= COUNTS_FROM).collect();
    if let Some(p) = counting.iter().find(|p| p.base > top + 0.5) {
        return Err(format!(
            "the set's own stock clocks aren't stock ({} MHz at {} mV is above the card's top of {top} MHz)",
            p.base, p.mv
        ));
    }
    if let Some(w) = counting.windows(2).find(|w| w[1].base < w[0].base) {
        return Err(format!(
            "the set's own stock clocks aren't stock (they fall from {} MHz at {} mV to {} MHz at {} mV)",
            w[0].base, w[0].mv, w[1].base, w[1].mv
        ));
    }
    Ok(points.iter().map(|p| p.base).collect())
}

/// 6.2: Afterburner's absolute AMD keys as Candela's offsets from the
/// driver's defaults; the voltage as is, never above stock.
fn amd(set: &Set, gpu: &GpuReading) -> Translation {
    // Older cards' sets carry a P-state table of more than two states
    // (Polaris-class, 4.6); Candela's AMD tuning (ADLX's manual tuning)
    // doesn't drive them (reader's choice on how to tell them apart).
    if set.curve.as_ref().is_some_and(|c| c.points.len() > 2) {
        return Translation::refuse(
            "this set is an older AMD card's (Polaris class, a table of 8 clock states): Candela's AMD tuning doesn't cover those cards",
        );
    }
    let mut t = Translation::default();
    if let Some(pct) = set.power {
        if gpu.unit(Setting::PowerLimit) == Unit::Percent {
            t.put(gpu, Setting::PowerLimit, pct as f64, format!("power limit {pct:+} %"));
        } else {
            t.skip(format!("power limit {pct:+} %"), "this card's power limit isn't in percent");
        }
    }
    for (setting, khz, base, what) in [
        (Setting::CoreOffset, set.core_clock_khz, gpu.bases.core_max_mhz, "core"),
        (Setting::MemOffset, set.mem_clock_khz, gpu.bases.mem_max_mhz, "memory"),
    ] {
        let Some(khz) = khz else { continue };
        let clock = mhz(khz);
        match base {
            Some(b) => t.put(
                gpu,
                setting,
                clock - b,
                format!("highest {what} clock {clock} MHz, the driver's default being {b} MHz"),
            ),
            None => t.skip(
                format!("highest {what} clock {clock} MHz"),
                format!("the driver states no default highest {what} clock to count the offset from"),
            ),
        }
    }
    if let Some(mv) = set.core_voltage_mv {
        let what = format!("core voltage {mv} mV");
        match gpu.control(Setting::Voltage) {
            Some(Control::Supported { range, .. }) if range.min < 0.0 => t.skip(
                what,
                "this card's voltage is an offset (RDNA 4): how Afterburner saves it there is unknown",
            ),
            Some(Control::Supported { range, .. }) => {
                let stock = range.default.unwrap_or(range.max);
                if mv as f64 > stock {
                    t.skip(what, format!("it is above the card's stock {stock} mV: Candela never raises the voltage"));
                } else {
                    t.put(gpu, Setting::Voltage, mv as f64, format!("core voltage {mv} mV"));
                }
            }
            _ => t.put(gpu, Setting::Voltage, mv as f64, format!("core voltage {mv} mV")),
        }
    }
    if let Some(c) = set.thermal {
        t.skip(format!("temperature limit {c} °C"), "Candela has no target temperature on AMD cards");
    }
    for (khz, what) in [(set.core_boost_khz, "core"), (set.mem_boost_khz, "memory")] {
        if let Some(khz) = khz.filter(|k| *k != 0) {
            t.skip(format!("{what} offset slider {:+} MHz", mhz(khz)), "not known on AMD files");
        }
    }
    listed_voltage_boost(&mut t, set);
    listed_fans(&mut t, set);
    t
}
