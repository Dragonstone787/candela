//! Peace's saved configurations, `.peace` files (description 3.2, 4.2, 6.1):
//! INI text, one equaliser per speaker group. Group 0 (all channels) becomes
//! Candela's equaliser and gain; every band through the same filters as
//! Equalizer APO's lines Peace writes for it ([`super::filters`]). Peace's
//! current state needs nothing of this: `config.txt` includes it as
//! `peace.txt`, read with Equalizer APO's files.

use super::filters::{self, Filter, Made, Shape};
use super::model::{Chain, db, num};
use std::collections::BTreeMap;

/// Peace's most bands per group (4.2).
pub(super) const MAX_BANDS: usize = 31;
/// The Q a band without one gets when `peace.ini` doesn't say (3.2).
pub(super) const DEFAULT_Q: f64 = 1.41;
/// The gain limit when `peace.ini` doesn't say (3.2).
pub(super) const DEFAULT_DB_LIMIT: f64 = 30.0;

/// An INI file: sections and keys in lower case (Windows' INI functions
/// ignore case), the first of a repeated key counting.
pub(super) type Ini = BTreeMap<String, BTreeMap<String, String>>;

/// Reads INI text: `[Section]` lines and `key=value` lines; `;` starts a
/// comment line. `Err` for text that has no section at all.
pub(super) fn ini(bytes: &[u8]) -> Result<Ini, String> {
    let lines = crate::import_files::text_lines(bytes).ok_or("not text (UTF-8 or the Windows code page)")?;
    let mut out = Ini::new();
    let mut section: Option<String> = None;
    for line in &lines {
        let t = line.trim();
        if t.is_empty() || t.starts_with(';') {
            continue;
        }
        if let Some(name) = t.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
            let name = name.trim().to_lowercase();
            out.entry(name.clone()).or_default();
            section = Some(name);
            continue;
        }
        let (Some(s), Some((k, v))) = (&section, t.split_once('=')) else { continue };
        out.entry(s.clone()).or_default().entry(k.trim().to_lowercase()).or_insert_with(|| v.trim().to_string());
    }
    if out.is_empty() {
        return Err("no INI sections in it".into());
    }
    Ok(out)
}

fn get<'a>(ini: &'a Ini, section: &str, key: &str) -> Option<&'a str> {
    ini.get(&section.to_lowercase())?.get(&key.to_lowercase()).map(String::as_str)
}

/// The two values of `peace.ini` the import uses (3.2): the default Q and
/// the gain limit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Defaults {
    pub q: f64,
    pub db_limit: f64,
}

impl Default for Defaults {
    fn default() -> Self {
        Defaults { q: DEFAULT_Q, db_limit: DEFAULT_DB_LIMIT }
    }
}

/// `peace.ini`'s defaults; Peace's own where it says nothing.
pub(super) fn defaults(peace_ini: Option<&Ini>) -> Defaults {
    let mut d = Defaults::default();
    let Some(ini) = peace_ini else { return d };
    let pos = |v: Option<&str>| v.and_then(|t| filters::number(t, false)).filter(|v| v.is_finite() && *v > 0.0);
    if let Some(q) = pos(get(ini, "General", "Quality Default Value")) {
        d.q = q;
    }
    if let Some(l) = pos(get(ini, "GUI", "dB Limit")) {
        d.db_limit = l;
    }
    d
}

/// Peace's filter type codes (4.2) in words.
fn code_words(code: i64) -> &'static str {
    match code {
        0 => "peaking",
        1 => "low-pass",
        2 => "high-pass",
        3 => "band-pass",
        4 => "low shelf",
        5 => "high shelf",
        6 => "notch",
        7 => "all-pass",
        8 => "low shelf with slope",
        9 => "high shelf with slope",
        10 => "Butterworth low-pass",
        11 => "Butterworth high-pass",
        12 => "Linkwitz–Riley low-pass",
        13 => "Linkwitz–Riley high-pass",
        14 => "low shelf with Q",
        15 => "high shelf with Q",
        16 => "low shelf with Q at its corner",
        17 => "high shelf with Q at its corner",
        _ => "an unknown type",
    }
}

/// A group's section name: no number for group 0.
fn section(name: &str, group: usize) -> String {
    if group == 0 { name.to_string() } else { format!("{name}{group}") }
}

/// The Equalizer APO filter Peace writes for a band (4.2's table), and why it
/// is only approximate when it is.
fn filter_of(code: i64, fc: f64, gain: f64, q: f64) -> Result<(Filter, Option<String>), String> {
    let with = |shape: Shape, token: &str, gain: Option<f64>, q: Option<f64>, slope: Option<f64>| Filter { fc: Some(fc), gain, q, slope, ..Filter::new(shape, token) };
    let low = Shape::Shelf { high: false, centre: false };
    let high = Shape::Shelf { high: true, centre: false };
    let low_c = Shape::Shelf { high: false, centre: true };
    let high_c = Shape::Shelf { high: true, centre: true };
    Ok(match code {
        0 => (with(Shape::Peak, "PK", Some(gain), Some(q), None), None),
        1 => (with(Shape::LowPass, "LPQ", None, Some(q), None), None),
        2 => (with(Shape::HighPass, "HPQ", None, Some(q), None), None),
        3 => (with(Shape::BandPass, "BP", None, Some(q), None), None),
        4 => (with(low, "LS", Some(gain), None, None), None),
        5 => (with(high, "HS", Some(gain), None, None), None),
        6 => (with(Shape::Notch, "NO", None, Some(q), None), None),
        7 => (with(Shape::AllPass, "AP", None, Some(q), None), None),
        8 => (with(low_c, "LSC", Some(gain), None, Some(q)), None),
        9 => (with(high_c, "HSC", Some(gain), None, Some(q)), None),
        10..=13 => {
            let shape = if code % 2 == 0 { Shape::LowPass } else { Shape::HighPass };
            let butterworth = code <= 11;
            // A second-order Butterworth is one stage with Q 0.7071: Candela's cut.
            let why = (!(butterworth && q == 2.0)).then(|| {
                format!("{} of order {}: Candela’s cut is one 12 dB per octave stage at Q 0.7071, so it falls less steeply", if butterworth { "a Butterworth filter" } else { "a Linkwitz–Riley filter" }, num(q, 0))
            });
            (with(shape, "LPQ", None, Some(std::f64::consts::FRAC_1_SQRT_2), None), why)
        }
        14 => (with(low_c, "LSC", Some(gain), Some(q), None), None),
        15 => (with(high_c, "HSC", Some(gain), Some(q), None), None),
        16 => (with(low, "LS", Some(gain), Some(q), None), None),
        17 => (with(high, "HS", Some(gain), Some(q), None), None),
        c => return Err(format!("filter type {c}, which Peace’s list doesn’t have")),
    })
}

/// A `.peace` file's group 0 as an output's effects (6.1), with `d` from
/// `peace.ini`; the other groups and Peace's other effects are listed as left
/// out.
pub(super) fn chain(ini: &Ini, d: Defaults) -> Chain {
    let mut c = Chain::new(true);
    let at = |s: &str, k: &str| Some(format!("[{s}] {k}"));
    if let Some(v) = get(ini, "General", "PreAmp") {
        match filters::number(v, false).filter(|x| x.is_finite()) {
            Some(g) => c.gain(format!("PreAmp={v}"), at("General", "PreAmp"), g),
            None => c.left_out(format!("PreAmp={v}"), at("General", "PreAmp"), "not a number"),
        }
    }
    let off = get(ini, "General", "Off").is_some_and(|v| v.trim() == "1");
    let graphic = get(ini, "General", "GraphicEQ").is_some_and(|v| v.trim() == "1");
    if off {
        c.eq_on = Some(false);
        c.lines.push(super::model::Line::exact("Off=1", at("General", "Off"), "equaliser off"));
    } else if graphic {
        // Which filters Peace writes for a graphic group isn't described (14.13):
        // nothing is guessed.
        c.left_out("GraphicEQ=1", at("General", "GraphicEQ"), "the bands are a graphic equaliser, whose filters Peace’s description doesn’t give (14.13): not translated");
    } else {
        bands(ini, d, &mut c);
    }
    // The other groups: their own channels.
    let speakers = ini.get("speakers");
    for g in 1..=64usize {
        let used = ini.get(&section("frequencies", g)).is_some_and(|s| s.values().any(|v| filters::number(v, false).is_some_and(|f| f != 0.0)));
        if !used {
            continue;
        }
        let name = speakers.and_then(|s| s.get(&format!("speakername{g}"))).cloned().unwrap_or_else(|| format!("group {g}"));
        let targets = speakers.and_then(|s| s.get(&format!("speakertargets{g}"))).cloned().unwrap_or_default();
        c.left_out(format!("speaker group {name} ({targets})"), Some(format!("[{}]", section("Frequencies", g))), format!("its own equaliser for {}: Candela’s effects treat every channel alike", if targets.is_empty() { "some channels".to_string() } else { format!("the channels {targets}") }));
    }
    if let Some(v) = get(ini, "General", "Delay").filter(|v| filters::number(v, false).is_some_and(|x| x != 0.0)) {
        c.left_out(format!("Delay={v}"), at("General", "Delay"), "a delay: Candela has none");
    }
    if ini.get("commands").is_some_and(|s| s.values().any(|v| !v.trim().is_empty())) {
        c.left_out("[Commands]", None, "extra Equalizer APO lines Peace adds: not read");
    }
    c.notes.push("Peace’s other effects (bass and treble, crossfeed, routing, channel swapping, stereo expansion and others) aren’t imported: Candela has none of them.".into());
    c
}

/// Group 0's bands into `c`.
fn bands(ini: &Ini, d: Defaults, c: &mut Chain) {
    let at = |s: &str, k: usize| Some(format!("band {k}, [{s}]"));
    for k in 1..=MAX_BANDS {
        let Some(f_text) = get(ini, "Frequencies", &format!("Frequency{k}")) else { continue };
        let Some(fc) = filters::number(f_text, false).filter(|v| v.is_finite()) else {
            c.left_out(format!("Frequency{k}={f_text}"), at("Frequencies", k), "its frequency isn’t a number");
            continue;
        };
        if fc == 0.0 {
            continue;
        }
        let read = |sec: &str, key: &str, default: f64| -> Result<f64, String> {
            match get(ini, sec, &format!("{key}{k}")) {
                None => Ok(default),
                Some(t) => filters::number(t, false).filter(|v| v.is_finite()).ok_or_else(|| format!("{key}{k}={t} isn’t a number")),
            }
        };
        let values = (read("Gains", "Gain", 0.0), read("Qualities", "Quality", d.q), read("Filters", "Filter", 0.0));
        let (gain, q, code) = match values {
            (Ok(g), Ok(q), Ok(c)) => (g, q, c as i64),
            (Err(e), ..) | (_, Err(e), _) | (.., Err(e)) => {
                c.left_out(format!("band {k} at {} Hz", num(fc, 2)), at("Frequencies", k), e);
                continue;
            }
        };
        let disabled = get(ini, "Disabled", &format!("Disabled{k}")).is_some_and(|v| v.trim() == "1");
        // Peace holds the gain within its slider's limit when it reads a file.
        let gain = gain.clamp(-d.db_limit, d.db_limit);
        let found = format!("band {k}: {} {} Hz {} Q {}{}", code_words(code), num(fc, 2), db(gain), num(q, 4), if disabled { ", switched off" } else { "" });
        let where_ = at("Frequencies", k);
        let (f, approx) = match filter_of(code, fc, gain, q) {
            Ok(x) => x,
            Err(why) => {
                c.left_out(found, where_, why);
                continue;
            }
        };
        if gain == 0.0 && matches!(f.shape, Shape::Peak | Shape::Shelf { .. }) {
            c.left_out(found, where_, "0 dB: it changes nothing, and Peace leaves it out too");
            continue;
        }
        match filters::band(&f, 48000.0) {
            Made::Band(mut b, _) => {
                // Kept, switched off: not heard, as in Peace (G4). 6.1 says such a
                // band isn't translated; which is meant is open (14.12).
                b.on = !disabled;
                c.band(found, where_, b, approx);
            }
            Made::LeftOut(why) => c.left_out(found, where_, why),
            Made::Ignored(why) => c.left_out(found, where_, format!("Equalizer APO would ignore the line Peace writes for it: {why}")),
        }
    }
}

#[cfg(test)]
// 0.7071 is the Q the description's examples write, not 1/√2 itself.
#[allow(clippy::approx_constant)]
mod tests {
    use super::*;
    use candela_micfx::eq::BandKind;

    /// Golden G4.
    pub(crate) const G4: &str = "[Speakers]\nSpeakerId0=0\nSpeakerTargets0=all\nSpeakerName0=All\n[General]\nPreAmp=-4\n[Frequencies]\nFrequency1=60\nFrequency2=1000\nFrequency3=8000\nFrequency4=120\n[Gains]\nGain1=4\nGain2=-2\nGain3=3\n[Qualities]\nQuality1=0.7\nQuality2=1.41\nQuality3=12\n[Filters]\nFilter1=16\nFilter3=9\nFilter4=2\n[Disabled]\nDisabled2=1\n";

    #[test]
    fn a_peace_file_becomes_bands_and_the_gain() {
        let c = chain(&ini(G4.as_bytes()).unwrap(), Defaults::default());
        let got: Vec<(BandKind, bool, f32, f32, f32)> = c.bands.iter().map(|b| (b.kind, b.on, b.hz, b.gain_db, b.q)).collect();
        assert_eq!(
            got,
            [
                (BandKind::LowShelf, true, 67.48, 4.0, 0.7),
                (BandKind::Peak, false, 1000.0, -2.0, 1.41),
                (BandKind::HighShelf, true, 8000.0, 3.0, 0.7071),
                (BandKind::LowCut, true, 120.0, 0.0, 1.41),
            ]
        );
        assert_eq!(c.gain_db, Some(-4.0));
        assert!(c.lines.iter().all(|l| l.candela.is_some()), "{:#?}", c.lines);
    }

    /// Golden G9: a band that isn't a number is left out, the others kept.
    #[test]
    fn a_bad_band_is_left_out_and_the_rest_kept() {
        let text = G4.replace("Frequency1=60", "Frequency1=abc");
        let c = chain(&ini(text.as_bytes()).unwrap(), Defaults::default());
        assert_eq!(c.bands.len(), 3);
        assert!(c.lines[1].why.as_deref().unwrap().contains("isn’t a number"), "{:#?}", c.lines);
        assert!(ini(b"no sections").is_err());
    }

    #[test]
    fn other_groups_and_peace_ini_defaults() {
        let text = format!("{G4}[Frequencies1]\nFrequency1=100\n[Speakers]\nSpeakerName1=Left\nSpeakerTargets1=L\n");
        let c = chain(&ini(text.as_bytes()).unwrap(), Defaults::default());
        assert!(c.lines.iter().any(|l| l.found.contains("Left (L)") && l.candela.is_none()));
        let d = defaults(Some(&ini(b"[General]\nQuality Default Value=2\n[GUI]\ndB Limit=3\n").unwrap()));
        assert_eq!(d, Defaults { q: 2.0, db_limit: 3.0 });
        let c = chain(&ini(G4.as_bytes()).unwrap(), d);
        assert_eq!(c.bands[0].gain_db, 3.0, "Peace's own limit");
        assert_eq!(c.bands[3].q, 2.0, "no Quality4: the default");
    }
}
