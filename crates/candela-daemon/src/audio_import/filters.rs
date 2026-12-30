//! Equalizer APO's filters (description 4.1.1): the `Filter` line read into a
//! [`Filter`], and a filter turned into one of Candela's equaliser bands with
//! the same response. Peace's bands (4.2) and EasyEffects' (4.6) become the
//! same [`Filter`]s first.
//!
//! Peaks and shelves are the Audio EQ Cookbook's filters with the cookbook's Q
//! and centre frequency, as Candela's equaliser is (`candela_micfx::eq`), so a
//! bandwidth becomes a Q and a shelf slope becomes a Q at the centre frequency
//! with the formulas of 4.1.1; nothing else changes.

use candela_micfx::eq::{Band, BandKind};

/// What a filter is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Shape {
    Peak,
    LowPass,
    HighPass,
    BandPass,
    /// A shelf: high or low, and whether its type keeps the frequency as the
    /// centre whatever is given (`LSC`, `HSC`), or treats it as the corner
    /// once a slope or a Q is given (`LS`, `HS`, 4.1.1).
    Shelf { high: bool, centre: bool },
    Notch,
    AllPass,
    /// `IIR`: coefficients of its own.
    Iir,
}

/// One filter as found.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Filter {
    pub shape: Shape,
    /// Its type as the file writes it (`PK`, `LSC`).
    pub token: String,
    pub fc: Option<f64>,
    pub gain: Option<f64>,
    pub q: Option<f64>,
    /// Bandwidth in octaves.
    pub bw: Option<f64>,
    /// A shelf's slope in dB per octave.
    pub slope: Option<f64>,
}

impl Filter {
    pub fn new(shape: Shape, token: &str) -> Filter {
        Filter { shape, token: token.to_string(), fc: None, gain: None, q: None, bw: None, slope: None }
    }
}

/// The types Equalizer APO knows (4.1.1), by token, case as written.
fn shape_of(token: &str) -> Option<Shape> {
    Some(match token {
        "PK" | "PEQ" | "Modal" => Shape::Peak,
        "LP" | "LPQ" => Shape::LowPass,
        "HP" | "HPQ" => Shape::HighPass,
        "BP" => Shape::BandPass,
        "LS" => Shape::Shelf { high: false, centre: false },
        "HS" => Shape::Shelf { high: true, centre: false },
        "LSC" => Shape::Shelf { high: false, centre: true },
        "HSC" => Shape::Shelf { high: true, centre: true },
        "NO" => Shape::Notch,
        "AP" => Shape::AllPass,
        "IIR" => Shape::Iir,
        _ => return None,
    })
}

/// A number as Equalizer APO reads one (4.1.1): a comma is a decimal point, a
/// non-breaking space inside is dropped; with `thousands`, a text of at least
/// five characters without an exponent whose fourth character from the end is
/// a point has that point as a thousands separator (Room EQ Wizard's `1.000`).
pub(super) fn number(text: &str, thousands: bool) -> Option<f64> {
    let t: String = text.chars().filter(|c| *c != '\u{a0}').map(|c| if c == ',' { '.' } else { c }).collect();
    let chars: Vec<char> = t.chars().collect();
    let exponent = chars.iter().any(|c| matches!(c, 'e' | 'E'));
    let t = if thousands && chars.len() >= 5 && !exponent && chars[chars.len() - 4] == '.' { t.replacen('.', "", 1) } else { t };
    t.parse::<f64>().ok()
}

/// Splits a token like `6dB` into its number and its unit; `None` when it
/// doesn't start with a number.
fn split_unit(token: &str) -> Option<(&str, &str)> {
    let at = token.char_indices().find(|(_, c)| !(c.is_ascii_digit() || matches!(c, '.' | ',' | '-' | '+' | '\u{a0}'))).map_or(token.len(), |(i, _)| i);
    let (num, unit) = token.split_at(at);
    num.chars().any(|c| c.is_ascii_digit()).then_some((num, unit))
}

/// What a `Filter` line holds.
#[derive(Debug, PartialEq)]
pub(super) enum Read {
    /// Switched off (`OFF`): Equalizer APO ignores it, so does Candela.
    Off,
    /// A filter whose type Equalizer APO knows.
    Filter(Filter),
    /// Equalizer APO ignores the line: why.
    Ignored(String),
}

/// The parameters of a `Filter` line, after its colon (4.1.1). The tokens are
/// separated by spaces or tabs, any number (a non-breaking space is part of a
/// number).
pub(super) fn filter_line(params: &str) -> Read {
    let mut tokens = params.split([' ', '\t']).filter(|t| !t.is_empty()).peekable();
    match tokens.next() {
        Some("ON") => {}
        Some(_) => return Read::Off,
        None => return Read::Ignored("no state and no type".into()),
    }
    let Some(token) = tokens.next() else {
        return Read::Ignored("no filter type".into());
    };
    if token == "None" {
        return Read::Ignored("a filter of type None".into());
    }
    let Some(shape) = shape_of(token) else {
        return Read::Ignored(format!("a filter type Equalizer APO doesn’t know ({token})"));
    };
    let mut f = Filter::new(shape, token);
    if shape == Shape::Iir {
        return Read::Filter(f);
    }
    let rest: Vec<&str> = tokens.collect();
    // A number, with its unit in the same token (`6dB`) or the next one.
    let value = |i: usize| -> Option<(f64, usize)> {
        let t = rest.get(i)?;
        let (num, unit) = split_unit(t)?;
        let v = number(num, false)?;
        let used = if unit.is_empty() && rest.get(i + 1).is_some_and(|u| matches!(u.to_ascii_lowercase().as_str(), "db" | "hz" | "ms")) { 2 } else { 1 };
        Some((v, used))
    };
    let mut i = 0;
    // A shelf's slope comes right after its type (`LSC 10.8 dB`, `LS 6dB`).
    if let Shape::Shelf { .. } = shape
        && let Some((v, used)) = value(0)
    {
        f.slope = Some(v);
        i = used;
    }
    while i < rest.len() {
        match rest[i] {
            "Fc" => {
                let Some(t) = rest.get(i + 1) else { break };
                let num = split_unit(t).map_or(*t, |(n, _)| n);
                f.fc = number(num, true);
                i += if split_unit(t).is_some_and(|(_, u)| u.is_empty()) && rest.get(i + 2).is_some_and(|u| u.eq_ignore_ascii_case("hz")) { 3 } else { 2 };
            }
            "Gain" => match value(i + 1) {
                Some((v, used)) => {
                    f.gain = Some(v);
                    i += 1 + used;
                }
                None => i += 1,
            },
            "Q" => match value(i + 1) {
                Some((v, used)) => {
                    f.q = Some(v);
                    i += 1 + used;
                }
                None => i += 1,
            },
            "BW" if rest.get(i + 1) == Some(&"Oct") => match value(i + 2) {
                Some((v, used)) => {
                    f.bw = Some(v);
                    i += 2 + used;
                }
                None => i += 2,
            },
            // `Modal`'s decay target: not needed.
            _ => i += 1,
        }
    }
    Read::Filter(f)
}

/// The cookbook's A of a gain in dB.
fn amp(gain: f64) -> f64 {
    10f64.powf(gain / 40.0)
}

/// A bandwidth in octaves as the cookbook's Q at `fc` and the sample rate `fs`
/// (4.1.1: Equalizer APO's digital form).
pub(super) fn q_of_bandwidth(bw: f64, fc: f64, fs: f64) -> f64 {
    let w = std::f64::consts::TAU * fc / fs;
    1.0 / (2.0 * (std::f64::consts::LN_2 / 2.0 * bw * w / w.sin()).sinh())
}

/// A shelf's Q from its slope S (4.1.1).
pub(super) fn q_of_slope(s: f64, gain: f64) -> f64 {
    let a = amp(gain);
    1.0 / ((a + 1.0 / a) * (1.0 / s - 1.0) + 2.0).sqrt()
}

/// A shelf's slope S from its Q (4.1.1).
fn slope_of_q(q: f64, gain: f64) -> f64 {
    let a = amp(gain);
    1.0 / ((1.0 / (q * q) - 2.0) / (a + 1.0 / a) + 1.0)
}

/// Rounds to `places` decimals, as a band keeps its values.
pub(super) fn round(v: f64, places: i32) -> f64 {
    let m = 10f64.powi(places);
    (v * m).round() / m
}

/// What a filter becomes.
#[derive(Debug, PartialEq)]
pub(super) enum Made {
    /// A band; approximate with why.
    Band(Band, Option<String>),
    /// Nothing Candela has: why.
    LeftOut(String),
    /// Equalizer APO itself ignores it: why.
    Ignored(String),
}

/// Whether a value is usable: finite and above zero.
fn positive(v: Option<f64>) -> Result<Option<f64>, ()> {
    match v {
        Some(x) if !x.is_finite() || x <= 0.0 => Err(()),
        other => Ok(other),
    }
}

/// Filter `f` as a band of Candela's equaliser at sample rate `fs` (6.1).
/// Values aren't clamped here ([`super::model::Chain`] does that).
pub(super) fn band(f: &Filter, fs: f64) -> Made {
    let what = |s: &str| Made::LeftOut(format!("Candela’s equaliser has no {s}"));
    match f.shape {
        Shape::BandPass => return what("band-pass filter"),
        Shape::Notch => return what("notch filter"),
        Shape::AllPass => return what("all-pass filter"),
        Shape::Iir => return what("filter of its own coefficients (IIR)"),
        _ => {}
    }
    let Ok(Some(fc)) = positive(f.fc) else {
        return Made::Ignored(if f.fc.is_none() { "no frequency".into() } else { "its frequency isn’t a number above 0".into() });
    };
    let (Ok(q), Ok(bw), Ok(slope)) = (positive(f.q), positive(f.bw), positive(f.slope)) else {
        return Made::Ignored("a Q, bandwidth or slope that isn’t a number above 0".into());
    };
    if f.gain.is_some_and(|g| !g.is_finite()) {
        return Made::Ignored("its gain isn’t a number".into());
    }
    let q_of = |q: Option<f64>| q.or_else(|| bw.map(|b| q_of_bandwidth(b, fc, fs)));
    let make = |kind, hz: f64, gain: f64, q: f64| {
        let b = Band { kind, on: true, hz: round(hz, 2) as f32, gain_db: round(gain, 2) as f32, q: round(q, 4) as f32 };
        Made::Band(b, None)
    };
    match f.shape {
        Shape::Peak => {
            let Some(gain) = f.gain else { return Made::Ignored("a peaking filter without gain".into()) };
            match q_of(q) {
                Some(q) => make(BandKind::Peak, fc, gain, q),
                None => Made::Ignored("a peaking filter without Q or bandwidth".into()),
            }
        }
        Shape::HighPass => make(BandKind::LowCut, fc, 0.0, q_of(q).unwrap_or(std::f64::consts::FRAC_1_SQRT_2)),
        Shape::LowPass => make(BandKind::HighCut, fc, 0.0, q_of(q).unwrap_or(std::f64::consts::FRAC_1_SQRT_2)),
        Shape::Shelf { high, centre } => {
            let Some(gain) = f.gain else { return Made::Ignored("a shelving filter without gain".into()) };
            let kind = if high { BandKind::HighShelf } else { BandKind::LowShelf };
            // With neither, S = 0.9 at the centre frequency, whatever the type.
            let s = match (slope, q) {
                (Some(sl), _) => Some(sl / 12.0),
                (None, Some(q)) => Some(slope_of_q(q, gain)),
                (None, None) => None,
            };
            let Some(s) = s else {
                return make(kind, fc, gain, q_of_slope(0.9, gain));
            };
            if !s.is_finite() || s <= 0.0 {
                return Made::Ignored("a shelf whose slope works out below 0".into());
            }
            let hz = if centre {
                fc
            } else {
                let k = 10f64.powf(gain.abs() / (80.0 * s));
                if high { fc / k } else { fc * k }
            };
            make(kind, hz, gain, q.unwrap_or_else(|| q_of_slope(s, gain)))
        }
        _ => unreachable!("handled above"),
    }
}

#[cfg(test)]
// 0.7071 is the Q the description's examples write, not 1/√2 itself.
#[allow(clippy::approx_constant)]
mod tests {
    use super::*;

    /// Golden G2 (a to k, m to o): each line, its band.
    #[test]
    fn the_conversions_of_the_description() {
        let fs = 48000.0;
        let b = |line: &str| match filter_line(line) {
            Read::Filter(f) => band(&f, fs),
            other => panic!("{line}: {other:?}"),
        };
        let is = |m: Made, kind: BandKind, hz: f32, gain: f32, q: f32| match m {
            Made::Band(x, None) => assert_eq!((x.kind, x.hz, x.gain_db, x.q), (kind, hz, gain, q)),
            other => panic!("{other:?}"),
        };
        is(b("ON PK Fc 1000 Hz Gain 3 dB BW Oct 1"), BandKind::Peak, 1000.0, 3.0, 1.41);
        is(b("ON PEQ Fc 100 Hz Gain 1.0 dB BW Oct 0.167"), BandKind::Peak, 100.0, 1.0, 8.6338);
        is(b("ON LS Fc 300 Hz Gain 5.0 dB"), BandKind::LowShelf, 300.0, 5.0, 0.6694);
        is(b("ON LSC 10.8 dB Fc 300 Hz Gain 5.0 dB"), BandKind::LowShelf, 300.0, 5.0, 0.6694);
        is(b("ON HS Fc 1000 Hz Gain -3.0 dB"), BandKind::HighShelf, 1000.0, -3.0, 0.6703);
        is(b("ON LS 6dB Fc 50.0 Hz Gain 7.2 dB"), BandKind::LowShelf, 75.68, 7.2, 0.4895);
        is(b("ON HS 12dB Fc 500 Hz Gain 5.0 dB"), BandKind::HighShelf, 432.98, 5.0, 0.7071);
        is(b("ON LS Fc 105 Hz Gain 6 dB Q 0.7"), BandKind::LowShelf, 125.21, 6.0, 0.7);
        is(b("ON   HP    Fc   30   Hz"), BandKind::LowCut, 30.0, 0.0, 0.7071);
        is(b("ON LPQ Fc 10000 Hz Q 0.400"), BandKind::HighCut, 10000.0, 0.0, 0.4);
        is(b("ON PK Fc 1.000 Hz Gain 2 dB Q 1"), BandKind::Peak, 1000.0, 2.0, 1.0);
        is(b("ON PK Fc 2,5 Hz Gain 1 dB Q 1"), BandKind::Peak, 2.5, 1.0, 1.0);
        assert_eq!(filter_line("OFF PK Fc 1000 Hz Gain 3 dB Q 1"), Read::Off);
        assert!(matches!(b("ON PK Fc 1000 Hz Gain 3 dB"), Made::Ignored(_)));
        assert!(matches!(b("ON NO Fc 50 Hz"), Made::LeftOut(w) if w.contains("notch")));
    }

    #[test]
    fn numbers_read_as_equalizer_apo_reads_them() {
        assert_eq!(number("12.500", true), Some(12500.0));
        assert_eq!(number("1.000", false), Some(1.0));
        assert_eq!(number("1000.5", true), Some(1000.5));
        assert_eq!(number("1e3", true), Some(1000.0));
        assert_eq!(number("1\u{a0}000", true), Some(1000.0));
        assert_eq!(number("-0,5", false), Some(-0.5));
        assert_eq!(number("abc", true), None);
        // Odd lines don't panic.
        for line in ["ON", "ON LS", "ON LS dB", "ON PK Fc", "ON PK Fc Hz Gain", "ON PK Q -1 Fc 100 Gain 1", "ON HS 0 dB Fc 100 Gain 3", "ON PK BW Oct", "ON PK Fc 1e999 Gain 1 Q 1", "ON X"] {
            if let Read::Filter(f) = filter_line(line) {
                let _ = band(&f, 48000.0);
            }
        }
    }
}
