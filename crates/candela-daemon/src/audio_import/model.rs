//! What the readers make: per item found, the lines of the translation table
//! (each value as found, as Candela would set it, and whether that is exact,
//! approximate or left out, with why: description 6) and the Candela settings
//! it gives. A [`Chain`] collects an output's or a microphone's effects within
//! Candela's limits (section 1, targets 1 and 2); a [`HeadsetWant`] a
//! headset's own settings, which the import only shows (target 3).

use candela_micfx::eq::{Band, BandKind, MAX_BANDS};
use candela_micfx::settings::{limit, output_limit};
use serde::Serialize;
use serde_json::{Map, Value, json};

/// What an item is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Target {
    /// An output's effects: saved as a preset of Candela's own.
    Output,
    /// A microphone's effects: saved as a preset of Candela's own.
    Microphone,
    /// A headset's own settings: shown, set by the user on the device's page.
    Headset,
    /// Listed with what it holds; nothing of it fits Candela.
    Listed,
}

/// How a value comes over.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Quality {
    Exact,
    Approximate,
    LeftOut,
}

/// One row of the translation table.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(super) struct Line {
    /// The value as the file has it.
    pub found: String,
    /// Where in the file (`config.txt line 6`), when that helps.
    pub from: Option<String>,
    /// What Candela would set; `None` when left out.
    pub candela: Option<String>,
    pub quality: Quality,
    pub why: Option<String>,
}

impl Line {
    pub fn exact(found: impl Into<String>, from: Option<String>, candela: impl Into<String>) -> Line {
        Line { found: found.into(), from, candela: Some(candela.into()), quality: Quality::Exact, why: None }
    }

    pub fn approx(found: impl Into<String>, from: Option<String>, candela: impl Into<String>, why: impl Into<String>) -> Line {
        Line { found: found.into(), from, candela: Some(candela.into()), quality: Quality::Approximate, why: Some(why.into()) }
    }

    pub fn left_out(found: impl Into<String>, from: Option<String>, why: impl Into<String>) -> Line {
        Line { found: found.into(), from, candela: None, quality: Quality::LeftOut, why: Some(why.into()) }
    }
}

/// A number as the table writes it: at most `places` decimals, no trailing zeros.
pub(super) fn num(v: f64, places: i32) -> String {
    let r = super::filters::round(v, places);
    let r = if r == 0.0 { 0.0 } else { r };
    format!("{r}")
}

/// A gain: "+3 dB", "−2.5 dB", "0 dB".
pub(super) fn db(v: f64) -> String {
    let n = num(v.abs(), 2);
    if v > 0.0 && n != "0" {
        format!("+{n} dB")
    } else if v < 0.0 && n != "0" {
        format!("−{n} dB")
    } else {
        "0 dB".into()
    }
}

/// A band in words: "peak 1000 Hz +3 dB Q 1.41", "low cut 30 Hz Q 0.7071",
/// with "(switched off)" for a band that is.
pub(super) fn band_words(b: &Band) -> String {
    let kind = match b.kind {
        BandKind::Peak => "peak",
        BandKind::LowShelf => "low shelf",
        BandKind::HighShelf => "high shelf",
        BandKind::LowCut => "low cut",
        BandKind::HighCut => "high cut",
    };
    let gain = if b.kind.has_gain() { format!(" {}", db(f64::from(b.gain_db))) } else { String::new() };
    let off = if b.on { "" } else { " (switched off)" };
    format!("{kind} {} Hz{gain} Q {}{off}", num(f64::from(b.hz), 2), num(f64::from(b.q), 4))
}

/// An output's or a microphone's effects as an import translates them.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Chain {
    /// An output's (else a microphone's): their limits differ.
    pub output: bool,
    /// The equaliser on or off, when the file says.
    pub eq_on: Option<bool>,
    pub bands: Vec<Band>,
    /// The sum of the gains found (an output's gain, a microphone's input
    /// gain), before Candela's limits.
    pub gain_db: Option<f64>,
    /// The device's effects on or off, when the file says.
    pub enabled: Option<bool>,
    /// A microphone's noise gate: on, and its threshold when known.
    pub gate: Option<(bool, Option<f64>)>,
    pub lines: Vec<Line>,
    pub notes: Vec<String>,
}

impl Chain {
    pub fn new(output: bool) -> Chain {
        Chain { output, eq_on: None, bands: Vec::new(), gain_db: None, enabled: None, gate: None, lines: Vec::new(), notes: Vec::new() }
    }

    /// The limits of a value (`eq.gain_db`) on this kind of device.
    fn limits(&self, path: &str) -> (f64, f64) {
        let l = if self.output { output_limit(path) } else { limit(path) };
        l.map_or((f64::MIN, f64::MAX), |l| (f64::from(l.min), f64::from(l.max)))
    }

    /// Adds band `b` (from what was `found`), clamped to Candela's limits; a
    /// band past the tenth is left out (6.1).
    pub fn band(&mut self, found: impl Into<String>, from: Option<String>, mut b: Band, approx: Option<String>) {
        let found = found.into();
        if self.bands.len() >= MAX_BANDS {
            self.lines.push(Line::left_out(found, from, format!("Candela’s equaliser has at most {MAX_BANDS} bands: the first {MAX_BANDS} are kept")));
            return;
        }
        let mut why: Vec<String> = approx.into_iter().collect();
        let mut clamp = |v: f32, path: &str, unit: &str| -> f32 {
            let (lo, hi) = self.limits(path);
            let x = f64::from(v);
            if x < lo || x > hi {
                let c = x.clamp(lo, hi);
                let say = |n: f64| if unit == "dB" { db(n) } else { format!("{} {unit}", num(n, 4)).trim_end().to_string() };
                why.push(format!("{} clamped to {}", say(x), say(c)));
                c as f32
            } else {
                v
            }
        };
        b.hz = clamp(b.hz, "eq.hz", "Hz");
        if b.kind.has_gain() {
            b.gain_db = clamp(b.gain_db, "eq.gain_db", "dB");
        } else {
            b.gain_db = 0.0;
        }
        b.q = clamp(b.q, "eq.q", "");
        let words = band_words(&b);
        self.bands.push(b);
        self.lines.push(if why.is_empty() { Line::exact(found, from, words) } else { Line::approx(found, from, words, why.join("; ")) });
    }

    pub fn left_out(&mut self, found: impl Into<String>, from: Option<String>, why: impl Into<String>) {
        self.lines.push(Line::left_out(found, from, why));
    }

    /// The gain's word: an output's gain before the equaliser (a preamp turns the
    /// equaliser's boosts down before the compressor and the limiter), a microphone's
    /// input gain.
    pub fn gain_name(&self) -> &'static str {
        if self.output { "gain before the equaliser" } else { "input gain" }
    }

    /// Adds `db` to the gain (several add up, 4.1).
    pub fn gain(&mut self, found: impl Into<String>, from: Option<String>, db_: f64) {
        self.gain_db = Some(self.gain_db.unwrap_or(0.0) + db_);
        let name = self.gain_name();
        self.lines.push(Line::exact(found, from, format!("{name} {}", db(db_))));
    }

    /// The gain within Candela's limits, and why it differs when it does.
    fn gain_set(&self) -> Option<(f64, Option<String>)> {
        let g = self.gain_db?;
        let path = if self.output { "pre_gain.db" } else { "input_gain.db" };
        let (lo, hi) = self.limits(path);
        let c = g.clamp(lo, hi);
        Some((super::filters::round(c, 2), (c != g).then(|| format!("{} clamped to {}", db(g), db(c)))))
    }

    /// Ends the translation: a gain outside Candela's limits gets its own line.
    pub fn finish(&mut self) {
        if let Some((c, Some(why))) = self.gain_set() {
            let name = self.gain_name();
            let total = db(self.gain_db.unwrap_or(0.0));
            self.lines.push(Line::approx(format!("{name} in all {total}"), None, format!("{name} {}", db(c)), why));
        }
    }

    /// The settings this sets, as `PATCH /api/micfx` takes them: only the
    /// stages the file says something about; the rest stays as it is.
    pub fn patch(&self) -> Map<String, Value> {
        let mut out = Map::new();
        if !self.bands.is_empty() || self.eq_on.is_some() {
            let mut eq = Map::new();
            eq.insert("on".into(), json!(self.eq_on.unwrap_or(true)));
            if !self.bands.is_empty() {
                // Through text, so the `f32`s read as written (1.41, not 1.4099999…).
                let bands = serde_json::to_string(&self.bands).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
                eq.insert("bands".into(), bands);
            }
            out.insert("eq".into(), Value::Object(eq));
        }
        if let Some((g, _)) = self.gain_set() {
            // A microphone's gain from a file is one by hand: the automatic level
            // would ignore it.
            let gain = if self.output { json!({"on": true, "db": g}) } else { json!({"on": true, "db": g, "auto": false}) };
            out.insert(if self.output { "pre_gain" } else { "input_gain" }.into(), gain);
        }
        if !self.output && let Some((on, threshold)) = self.gate {
            let mut gate = Map::new();
            gate.insert("on".into(), json!(on));
            if let Some(t) = threshold {
                let (lo, hi) = self.limits("gate.threshold_db");
                gate.insert("mode".into(), json!("level"));
                gate.insert("threshold_db".into(), json!(t.clamp(lo, hi)));
            }
            out.insert("gate".into(), Value::Object(gate));
        }
        out
    }

    /// Whether there is anything to save.
    pub fn importable(&self) -> bool {
        !self.patch().is_empty() || self.enabled.is_some()
    }
}

/// A value for a headset's option.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Wanted {
    /// This value as it is.
    Exact(Value),
    /// A share of the option's range, in %.
    Percent(f64),
    /// Minutes: the nearest of the option's choices ("Never" is 0).
    Minutes(f64),
}

/// One setting for a headset option.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct OptionWant {
    /// The option's key (`sidetone`).
    pub key: &'static str,
    /// What the file has.
    pub found: String,
    pub value: Wanted,
}

/// A headset's own settings an item holds (description 6.3, 6.4).
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct HeadsetWant {
    /// The Candela drivers the settings fit.
    pub drivers: Vec<&'static str>,
    /// The device's serial and name in the file, to find it.
    pub serial: Option<String>,
    pub name: Option<String>,
    pub settings: Vec<OptionWant>,
}

/// The device an item is suggested for (5): `sure` when the file names it
/// beyond doubt, else the user checks ("Check"); none where the user picks.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub(super) struct Suggest {
    pub device: Option<String>,
    pub name: Option<String>,
    pub sure: bool,
    pub why: Option<String>,
}

/// One thing found: an equaliser preset, a device's settings.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Item {
    /// Unique in its file.
    pub key: String,
    pub name: String,
    pub target: Target,
    pub labels: Vec<String>,
    pub chain: Option<Chain>,
    pub headset: Option<HeadsetWant>,
    /// What is listed for an item of nothing Candela has.
    pub lines: Vec<Line>,
    pub notes: Vec<String>,
    /// Why this item can't be read (the rest of the file can).
    pub problem: Option<String>,
    /// The device suggested for it, where the reader knows (Equalizer APO).
    pub suggest: Option<Suggest>,
}

impl Item {
    pub fn new(key: impl Into<String>, name: impl Into<String>, target: Target) -> Item {
        Item { key: key.into(), name: name.into(), target, labels: Vec::new(), chain: None, headset: None, lines: Vec::new(), notes: Vec::new(), problem: None, suggest: None }
    }

    /// An item with `chain`'s effects.
    pub fn effects(key: impl Into<String>, name: impl Into<String>, mut chain: Chain) -> Item {
        chain.finish();
        let target = if chain.output { Target::Output } else { Target::Microphone };
        Item { chain: Some(chain), ..Item::new(key, name, target) }
    }

    /// Whether it can be saved as a preset.
    pub fn importable(&self) -> bool {
        self.problem.is_none() && self.chain.as_ref().is_some_and(Chain::importable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bands_are_held_to_candelas_limits_and_counted() {
        let mut c = Chain::new(true);
        c.band("2.5 Hz", None, Band::new(BandKind::Peak, 2.5, 1.0, 1.0), None);
        assert_eq!(c.bands[0].hz, 20.0);
        assert_eq!(c.lines[0].quality, Quality::Approximate);
        assert_eq!(c.lines[0].why.as_deref(), Some("2.5 Hz clamped to 20 Hz"));
        c.band("+15", None, Band::new(BandKind::Peak, 100.0, 15.0, 20.0), None);
        assert_eq!((c.bands[1].gain_db, c.bands[1].q), (12.0, 10.0));
        assert!(c.lines[1].why.as_deref().unwrap().starts_with("+15 dB clamped to +12 dB"));
        for _ in 0..9 {
            c.band("x", None, Band::new(BandKind::LowCut, 30.0, 4.0, 0.7), None);
        }
        assert_eq!(c.bands.len(), MAX_BANDS);
        assert_eq!(c.bands[2].gain_db, 0.0, "a cut has no gain");
        assert_eq!(c.lines.last().unwrap().quality, Quality::LeftOut);
        // A microphone's bands go to ±18 dB, its input gain from -24 to +36, by
        // hand.
        let mut m = Chain::new(false);
        m.band("x", None, Band::new(BandKind::Peak, 100.0, 15.0, 1.0), None);
        m.gain("Preamp: 40 dB", None, 40.0);
        m.finish();
        assert_eq!(m.bands[0].gain_db, 15.0);
        assert_eq!(m.patch()["input_gain"], json!({"on": true, "db": 36.0, "auto": false}));
        assert_eq!(m.lines.last().unwrap().quality, Quality::Approximate);
    }
}
