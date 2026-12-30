//! The parametric equaliser both chains share (a microphone's and an output's):
//! up to [`MAX_BANDS`] bands in a row, each a peak, a low or high shelf, or a low
//! or high cut, with its own switch; and the maths of their filters, Robert
//! Bristow-Johnson's Audio EQ Cookbook formulas (public,
//! <https://www.w3.org/TR/audio-eq-cookbook/>). The engine runs these
//! coefficients ([`Coefs`]) and the website draws the curve from the same
//! formulas (`web/js/lib/eq.js`); `web/test/fixtures/eq/response.json` holds the
//! values both must give ([`response_db`]).
//!
//! Up to 0.1.19-beta.7 a microphone's equaliser had four fixed bands: a low shelf, two
//! peaks and a high shelf (`low_shelf`, `peak_1`, `peak_2`, `high_shelf`). Settings
//! that have only those read as a list of those four bands, in that order, so they
//! sound exactly as before; a file for a host keeps writing them too (the
//! [`Legacy`] view), for the plugin of 0.1.19-beta.7, which knows only them.

#![cfg_attr(not(test), deny(clippy::indexing_slicing, clippy::unwrap_used, clippy::expect_used, clippy::panic))]

use std::f64::consts::TAU;
use std::fmt;

use serde::de::{self, SeqAccess, Visitor};
use serde::ser::SerializeSeq;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The most bands an equaliser has.
pub const MAX_BANDS: usize = 10;

/// What a band does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BandKind {
    /// A bell around its frequency, as wide as its Q says.
    #[default]
    Peak,
    /// Everything below its frequency up or down.
    LowShelf,
    /// Everything above its frequency up or down.
    HighShelf,
    /// A high-pass: takes out what is below its frequency (12 dB per octave); no
    /// gain.
    LowCut,
    /// A low-pass: takes out what is above its frequency (12 dB per octave); no
    /// gain.
    HighCut,
}

impl BandKind {
    pub const ALL: [BandKind; 5] = [BandKind::Peak, BandKind::LowShelf, BandKind::HighShelf, BandKind::LowCut, BandKind::HighCut];

    /// Whether the band has a gain (the cuts don't).
    pub fn has_gain(self) -> bool {
        !matches!(self, BandKind::LowCut | BandKind::HighCut)
    }
}

/// One band of the equaliser.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Band {
    #[serde(rename = "type")]
    pub kind: BandKind,
    pub on: bool,
    pub hz: f32,
    /// Ignored by the cuts.
    pub gain_db: f32,
    pub q: f32,
}

impl Default for Band {
    fn default() -> Self {
        Band { kind: BandKind::Peak, on: true, hz: 1000.0, gain_db: 0.0, q: 1.0 }
    }
}

impl Band {
    pub const fn new(kind: BandKind, hz: f32, gain_db: f32, q: f32) -> Band {
        Band { kind, on: true, hz, gain_db, q }
    }

    /// The band passes the sound as it is: off, or a peak or shelf at 0 dB.
    pub fn is_flat(&self) -> bool {
        !self.on || (self.kind.has_gain() && self.gain_db == 0.0)
    }

    /// The band's filter at `rate` Hz.
    pub fn coefs(&self, rate: f64) -> Coefs {
        Coefs::band(self.kind, rate, self.hz as f64, self.gain_db as f64, self.q as f64)
    }
}

/// The bands, at most [`MAX_BANDS`], kept in place (no allocation), so the
/// settings stay `Copy` and reach the audio thread whole. As JSON, a list.
#[derive(Clone, Copy)]
pub struct Bands {
    len: u8,
    items: [Band; MAX_BANDS],
}

impl Bands {
    pub const fn new() -> Bands {
        Bands { len: 0, items: [Band::new(BandKind::Peak, 1000.0, 0.0, 1.0); MAX_BANDS] }
    }

    /// `bands`, if there are at most [`MAX_BANDS`].
    pub fn from_slice(bands: &[Band]) -> Option<Bands> {
        let mut out = Bands::new();
        bands.iter().all(|b| out.push(*b)).then_some(out)
    }

    pub fn as_slice(&self) -> &[Band] {
        self.items.get(..self.len as usize).unwrap_or(&[])
    }

    pub fn as_mut_slice(&mut self) -> &mut [Band] {
        self.items.get_mut(..self.len as usize).unwrap_or(&mut [])
    }

    pub fn len(&self) -> usize {
        self.len as usize
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn iter(&self) -> std::slice::Iter<'_, Band> {
        self.as_slice().iter()
    }

    pub fn get(&self, i: usize) -> Option<&Band> {
        self.as_slice().get(i)
    }

    pub fn get_mut(&mut self, i: usize) -> Option<&mut Band> {
        self.as_mut_slice().get_mut(i)
    }

    /// Adds a band at the end; false when there are [`MAX_BANDS`] already.
    pub fn push(&mut self, band: Band) -> bool {
        let Some(slot) = self.items.get_mut(self.len as usize) else { return false };
        *slot = band;
        self.len += 1;
        true
    }

    /// Takes band `i` out; the ones after it move up.
    pub fn remove(&mut self, i: usize) -> Option<Band> {
        let len = self.len as usize;
        let band = *self.get(i)?;
        if let Some(rest) = self.items.get_mut(i..len) {
            rest.rotate_left(1);
        }
        self.len -= 1;
        Some(band)
    }
}

impl Default for Bands {
    fn default() -> Self {
        Bands::new()
    }
}

impl PartialEq for Bands {
    fn eq(&self, other: &Bands) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl fmt::Debug for Bands {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.as_slice()).finish()
    }
}

impl Serialize for Bands {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut seq = s.serialize_seq(Some(self.len()))?;
        for b in self.as_slice() {
            seq.serialize_element(b)?;
        }
        seq.end()
    }
}

impl<'de> Deserialize<'de> for Bands {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Bands, D::Error> {
        struct List;
        impl<'de> Visitor<'de> for List {
            type Value = Bands;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "a list of at most {MAX_BANDS} bands")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Bands, A::Error> {
                let mut out = Bands::new();
                while let Some(b) = seq.next_element::<Band>()? {
                    if !out.push(b) {
                        return Err(de::Error::custom(format!("an equaliser has at most {MAX_BANDS} bands")));
                    }
                }
                Ok(out)
            }
        }
        d.deserialize_seq(List)
    }
}

/// The equaliser: its switch and its bands, in the order they run.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Equaliser {
    pub on: bool,
    pub bands: Bands,
}

impl Default for Equaliser {
    /// The four bands the equaliser always had, flat: a low shelf at 120 Hz, peaks
    /// at 400 Hz and 3 kHz and a high shelf at 10 kHz, ready to be moved.
    fn default() -> Self {
        Equaliser { on: true, bands: Legacy::default().bands() }
    }
}

impl Equaliser {
    /// The equaliser's gain at `hz` (dB) at `rate` Hz: 0 while it is off.
    pub fn response_db(&self, rate: f64, hz: f64) -> f64 {
        if self.on { response_db(self.bands.as_slice(), rate, hz) } else { 0.0 }
    }

    /// The four fixed bands of 0.1.19-beta.7's equaliser that stand for these bands, and
    /// for each the band it stands for (none: written flat, so 0.1.19-beta.7 skips it).
    /// Each takes the first band that is on, of its type, and inside that band's
    /// old frequency range ([`LEGACY_HZ`]); the two peaks are shared out so that as
    /// many as can are carried. A cut has no place there: 0.1.19-beta.7 doesn't run it.
    pub fn legacy(&self) -> (Legacy, [Option<usize>; 4]) {
        let bands = self.bands.as_slice();
        let fits = |i: usize, slot: usize| {
            let (kind, (lo, hi)) = (LEGACY_KINDS.get(slot).copied(), LEGACY_HZ.get(slot).copied().unwrap_or((0.0, 0.0)));
            bands.get(i).is_some_and(|b| b.on && Some(b.kind) == kind && b.hz >= lo && b.hz <= hi)
        };
        let n = bands.len();
        let first = |slot: usize| (0..n).find(|&i| fits(i, slot));
        let mut peaks = (None, None);
        let mut carried = 0;
        // `n` stands for none, tried last, so the earliest bands win a tie.
        for a in 0..=n {
            for b in 0..=n {
                let a = (a < n && fits(a, 1)).then_some(a);
                let b = (b < n && fits(b, 2) && Some(b) != a).then_some(b);
                let count = a.is_some() as usize + b.is_some() as usize;
                if count > carried {
                    carried = count;
                    peaks = (a, b);
                }
            }
        }
        let map = [first(0), peaks.0, peaks.1, first(3)];
        let defaults = Legacy::default().slots();
        let mut slots = defaults;
        for ((slot, at), d) in slots.iter_mut().zip(map).zip(defaults) {
            *slot = match at.and_then(|i| bands.get(i)) {
                Some(b) => LegacyBand { hz: b.hz, gain_db: b.gain_db, q: b.q },
                None => d,
            };
        }
        let [low_shelf, peak_1, peak_2, high_shelf] = slots;
        (Legacy { low_shelf, peak_1, peak_2, high_shelf }, map)
    }

    /// Some of the four old bands, as an older client changes them (`slots`, in
    /// [`LEGACY_NAMES`]' order), over these bands: one that differs from what
    /// [`Equaliser::legacy`] shows for it changes the band it stands for, or, where
    /// none does and it isn't flat, comes as a new band of its type at the end.
    pub fn apply_legacy(&mut self, slots: [Option<LegacyBand>; 4]) -> Result<(), String> {
        let (now, map) = self.legacy();
        for (((new, old), at), kind) in slots.into_iter().zip(now.slots()).zip(map).zip(LEGACY_KINDS) {
            let Some(new) = new.filter(|n| *n != old) else { continue };
            if let Some(b) = at.and_then(|i| self.bands.get_mut(i)) {
                (b.hz, b.gain_db, b.q) = (new.hz, new.gain_db, new.q);
            } else if new.gain_db != 0.0 && !self.bands.push(Band::new(kind, new.hz, new.gain_db, new.q)) {
                return Err(format!("an equaliser has at most {MAX_BANDS} bands"));
            }
        }
        Ok(())
    }
}

/// The equaliser as JSON: `on` and `bands`; or, from 0.1.19-beta.7, `on` and the
/// four fixed bands (any of them missing takes its default, a value missing from
/// one 1000 Hz, 0 dB, Q 1, as 0.1.19-beta.7 read them). Both: the four change the
/// bands, as [`Equaliser::apply_legacy`] does (the service gives an older client's
/// change this way).
impl<'de> Deserialize<'de> for Equaliser {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Equaliser, D::Error> {
        #[derive(Deserialize)]
        #[serde(default)]
        struct Written {
            on: bool,
            bands: Option<Bands>,
            low_shelf: Option<LegacyBand>,
            peak_1: Option<LegacyBand>,
            peak_2: Option<LegacyBand>,
            high_shelf: Option<LegacyBand>,
        }
        impl Default for Written {
            fn default() -> Self {
                Written { on: true, bands: None, low_shelf: None, peak_1: None, peak_2: None, high_shelf: None }
            }
        }
        let w = Written::deserialize(d)?;
        let slots = [w.low_shelf, w.peak_1, w.peak_2, w.high_shelf];
        let Some(bands) = w.bands else {
            let d = Legacy::default();
            let [low_shelf, peak_1, peak_2, high_shelf] = slots;
            let old = Legacy {
                low_shelf: low_shelf.unwrap_or(d.low_shelf),
                peak_1: peak_1.unwrap_or(d.peak_1),
                peak_2: peak_2.unwrap_or(d.peak_2),
                high_shelf: high_shelf.unwrap_or(d.high_shelf),
            };
            return Ok(Equaliser { on: w.on, bands: old.bands() });
        };
        let mut eq = Equaliser { on: w.on, bands };
        if slots.iter().any(Option::is_some) {
            eq.apply_legacy(slots).map_err(de::Error::custom)?;
        }
        Ok(eq)
    }
}

/// The names of 0.1.19-beta.7's four bands, in their order.
pub const LEGACY_NAMES: [&str; 4] = ["low_shelf", "peak_1", "peak_2", "high_shelf"];
/// Their types.
pub const LEGACY_KINDS: [BandKind; 4] = [BandKind::LowShelf, BandKind::Peak, BandKind::Peak, BandKind::HighShelf];
/// Their frequency ranges (Hz), as 0.1.19-beta.7 pulls them in.
pub const LEGACY_HZ: [(f32, f32); 4] = [(20.0, 500.0), (40.0, 4000.0), (200.0, 16000.0), (1000.0, 20000.0)];

/// One of 0.1.19-beta.7's bands: its type is its place.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LegacyBand {
    pub hz: f32,
    pub gain_db: f32,
    pub q: f32,
}

impl Default for LegacyBand {
    fn default() -> Self {
        LegacyBand { hz: 1000.0, gain_db: 0.0, q: 1.0 }
    }
}

/// 0.1.19-beta.7's four bands, as a file for a host still carries them.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Legacy {
    pub low_shelf: LegacyBand,
    pub peak_1: LegacyBand,
    pub peak_2: LegacyBand,
    pub high_shelf: LegacyBand,
}

impl Default for Legacy {
    fn default() -> Self {
        Legacy {
            low_shelf: LegacyBand { hz: 120.0, gain_db: 0.0, q: 0.71 },
            peak_1: LegacyBand { hz: 400.0, gain_db: 0.0, q: 1.0 },
            peak_2: LegacyBand { hz: 3000.0, gain_db: 0.0, q: 1.0 },
            high_shelf: LegacyBand { hz: 10000.0, gain_db: 0.0, q: 0.71 },
        }
    }
}

impl Legacy {
    pub fn slots(&self) -> [LegacyBand; 4] {
        [self.low_shelf, self.peak_1, self.peak_2, self.high_shelf]
    }

    /// The four as bands, in their order, all on.
    pub fn bands(&self) -> Bands {
        let mut out = Bands::new();
        for (b, kind) in self.slots().into_iter().zip(LEGACY_KINDS) {
            out.push(Band::new(kind, b.hz, b.gain_db, b.q));
        }
        out
    }
}

/// A filter's coefficients, divided by a0, for transposed direct form II:
/// `y = b0·x + s1; s1 = b1·x − a1·y + s2; s2 = b2·x − a2·y`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coefs {
    pub b0: f64,
    pub b1: f64,
    pub b2: f64,
    pub a1: f64,
    pub a2: f64,
}

impl Coefs {
    fn new(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Coefs {
        Coefs { b0: b0 / a0, b1: b1 / a0, b2: b2 / a0, a1: a1 / a0, a2: a2 / a0 }
    }

    /// The filter that passes everything as it is.
    pub const FLAT: Coefs = Coefs { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0 };

    /// cos and sin of the corner's angle, the corner kept below Nyquist.
    fn angle(rate: f64, hz: f64) -> (f64, f64) {
        let w0 = TAU * hz.clamp(1., rate * 0.45) / rate;
        (w0.cos(), w0.sin())
    }

    /// A band of type `kind` at `rate` Hz (a cut ignores `gain_db`).
    pub fn band(kind: BandKind, rate: f64, hz: f64, gain_db: f64, q: f64) -> Coefs {
        match kind {
            BandKind::Peak => Coefs::peaking(rate, hz, gain_db, q),
            BandKind::LowShelf => Coefs::low_shelf(rate, hz, gain_db, q),
            BandKind::HighShelf => Coefs::high_shelf(rate, hz, gain_db, q),
            BandKind::LowCut => Coefs::highpass(rate, hz, q),
            BandKind::HighCut => Coefs::lowpass(rate, hz, q),
        }
    }

    pub fn highpass(rate: f64, hz: f64, q: f64) -> Coefs {
        let (cos, sin) = Self::angle(rate, hz);
        let alpha = sin / (2. * q.max(0.05));
        Coefs::new((1. + cos) / 2., -(1. + cos), (1. + cos) / 2., 1. + alpha, -2. * cos, 1. - alpha)
    }

    pub fn lowpass(rate: f64, hz: f64, q: f64) -> Coefs {
        let (cos, sin) = Self::angle(rate, hz);
        let alpha = sin / (2. * q.max(0.05));
        Coefs::new((1. - cos) / 2., 1. - cos, (1. - cos) / 2., 1. + alpha, -2. * cos, 1. - alpha)
    }

    pub fn peaking(rate: f64, hz: f64, gain_db: f64, q: f64) -> Coefs {
        let (cos, sin) = Self::angle(rate, hz);
        let alpha = sin / (2. * q.max(0.05));
        let a = 10f64.powf(gain_db / 40.);
        Coefs::new(1. + alpha * a, -2. * cos, 1. - alpha * a, 1. + alpha / a, -2. * cos, 1. - alpha / a)
    }

    pub fn low_shelf(rate: f64, hz: f64, gain_db: f64, q: f64) -> Coefs {
        let (cos, sin) = Self::angle(rate, hz);
        let alpha = sin / (2. * q.max(0.05));
        let a = 10f64.powf(gain_db / 40.);
        let k = 2. * a.sqrt() * alpha;
        Coefs::new(
            a * ((a + 1.) - (a - 1.) * cos + k),
            2. * a * ((a - 1.) - (a + 1.) * cos),
            a * ((a + 1.) - (a - 1.) * cos - k),
            (a + 1.) + (a - 1.) * cos + k,
            -2. * ((a - 1.) + (a + 1.) * cos),
            (a + 1.) + (a - 1.) * cos - k,
        )
    }

    pub fn high_shelf(rate: f64, hz: f64, gain_db: f64, q: f64) -> Coefs {
        let (cos, sin) = Self::angle(rate, hz);
        let alpha = sin / (2. * q.max(0.05));
        let a = 10f64.powf(gain_db / 40.);
        let k = 2. * a.sqrt() * alpha;
        Coefs::new(
            a * ((a + 1.) + (a - 1.) * cos + k),
            -2. * a * ((a - 1.) + (a + 1.) * cos),
            a * ((a + 1.) + (a - 1.) * cos - k),
            (a + 1.) - (a - 1.) * cos + k,
            2. * ((a - 1.) - (a + 1.) * cos),
            (a + 1.) - (a - 1.) * cos - k,
        )
    }

    /// The filter's gain at `hz`, as a factor: |H(e^jw)|.
    pub fn gain_at(&self, rate: f64, hz: f64) -> f64 {
        let w = TAU * hz / rate;
        let (c1, s1, c2, s2) = (w.cos(), -w.sin(), (2. * w).cos(), -(2. * w).sin());
        let num = ((self.b0 + self.b1 * c1 + self.b2 * c2).powi(2) + (self.b1 * s1 + self.b2 * s2).powi(2)).sqrt();
        let den = ((1. + self.a1 * c1 + self.a2 * c2).powi(2) + (self.a1 * s1 + self.a2 * s2).powi(2)).sqrt();
        num / den
    }
}

/// The gain at `hz` (dB) of `bands` in a row at `rate` Hz: the sum of the bands
/// that are on. The website draws the curve with the same sum.
pub fn response_db(bands: &[Band], rate: f64, hz: f64) -> f64 {
    bands.iter().filter(|b| b.on).map(|b| 20. * b.coefs(rate).gain_at(rate, hz).max(1e-12).log10()).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db(x: f64) -> f64 {
        20. * x.log10()
    }

    #[test]
    fn the_cookbook_filters_have_their_gains() {
        let r = 48000.;
        let peak = Coefs::peaking(r, 1000., 6., 1.);
        assert!((db(peak.gain_at(r, 1000.)) - 6.).abs() < 1e-9);
        assert!(db(peak.gain_at(r, 50.)).abs() < 0.1);
        let low = Coefs::low_shelf(r, 200., -4., 0.71);
        assert!((db(low.gain_at(r, 10.)) + 4.).abs() < 0.05);
        assert!(db(low.gain_at(r, 10000.)).abs() < 0.05);
        let high = Coefs::high_shelf(r, 5000., 3., 0.71);
        assert!((db(high.gain_at(r, 20000.)) - 3.).abs() < 0.1);
        let hp = Coefs::highpass(r, 80., std::f64::consts::FRAC_1_SQRT_2);
        // -3 dB at the corner, -12 dB an octave below (a little less), flat above.
        assert!((db(hp.gain_at(r, 80.)) + 3.01).abs() < 0.05);
        assert!(db(hp.gain_at(r, 40.)) < -11.);
        assert!(db(hp.gain_at(r, 1000.)).abs() < 0.05);
        let lp = Coefs::lowpass(r, 8000., std::f64::consts::FRAC_1_SQRT_2);
        assert!((db(lp.gain_at(r, 8000.)) + 3.01).abs() < 0.05);
        assert!(db(lp.gain_at(r, 16000.)) < -11.);
        assert!(db(lp.gain_at(r, 100.)).abs() < 0.01);
        // At 0 dB the shelves and peaks are exactly flat.
        for c in [Coefs::peaking(r, 900., 0., 2.), Coefs::low_shelf(r, 100., 0., 0.7), Coefs::high_shelf(r, 9000., 0., 0.7)] {
            assert_eq!((c.b0, c.b1, c.b2), (1., c.a1, c.a2));
        }
        assert_eq!(Coefs::FLAT.gain_at(r, 1234.), 1.);
    }

    #[test]
    fn bands_are_a_list_of_at_most_ten() {
        let mut b = Bands::new();
        assert!(b.is_empty());
        for i in 0..MAX_BANDS {
            assert!(b.push(Band::new(BandKind::Peak, 100. * (i + 1) as f32, 1., 1.)));
        }
        assert!(!b.push(Band::default()));
        assert_eq!(b.len(), MAX_BANDS);
        assert_eq!(b.remove(0).map(|x| x.hz), Some(100.));
        assert_eq!(b.get(0).map(|x| x.hz), Some(200.));
        assert_eq!(b.len(), MAX_BANDS - 1);
        assert_eq!(b.remove(20), None);
        // Equal by what they hold, not by what is left behind the end.
        let mut c = b;
        c.push(Band::default());
        c.remove(MAX_BANDS - 1);
        assert_eq!(b, c);
        let json = serde_json::to_value(b).unwrap();
        assert_eq!(json.as_array().map(Vec::len), Some(MAX_BANDS - 1));
        assert_eq!(json[0], serde_json::json!({ "type": "peak", "on": true, "hz": 200.0, "gain_db": 1.0, "q": 1.0 }));
        let back: Bands = serde_json::from_value(json).unwrap();
        assert_eq!(back, b);
        let eleven = serde_json::Value::Array(vec![serde_json::json!({}); 11]);
        assert!(serde_json::from_value::<Bands>(eleven).unwrap_err().to_string().contains("at most 10 bands"));
        let kinds: Vec<_> = BandKind::ALL.iter().map(|k| serde_json::to_value(k).unwrap()).collect();
        assert_eq!(kinds, ["peak", "low_shelf", "high_shelf", "low_cut", "high_cut"]);
    }

    #[test]
    fn the_four_old_bands_read_as_the_list_they_were() {
        // 0.1.19-beta.7's equaliser, some bands changed, one missing (its default), one
        // with a value missing (1000 Hz, 0 dB, Q 1 as 0.1.19-beta.7 filled it in).
        let old = r#"{"on": true, "low_shelf": {"hz": 90, "gain_db": 3, "q": 0.71}, "peak_1": {"gain_db": -2}, "high_shelf": {"hz": 12000, "gain_db": 2, "q": 0.71}}"#;
        let eq: Equaliser = serde_json::from_str(old).unwrap();
        let want = [
            Band::new(BandKind::LowShelf, 90., 3., 0.71),
            Band::new(BandKind::Peak, 1000., -2., 1.),
            Band::new(BandKind::Peak, 3000., 0., 1.),
            Band::new(BandKind::HighShelf, 12000., 2., 0.71),
        ];
        assert_eq!(eq.bands.as_slice(), want);
        assert!(eq.on);
        let empty: Equaliser = serde_json::from_str("{}").unwrap();
        assert_eq!(empty, Equaliser::default());
        let off: Equaliser = serde_json::from_str(r#"{"on": false}"#).unwrap();
        assert_eq!(off, Equaliser { on: false, ..Equaliser::default() });
        // Written back: the list (the old names only go into a host's file).
        let v = serde_json::to_value(eq).unwrap();
        assert_eq!(v.as_object().map(|o| o.len()), Some(2));
        let back: Equaliser = serde_json::from_value(v).unwrap();
        assert_eq!(back, eq);
        // The four come back as they were.
        let (legacy, map) = eq.legacy();
        assert_eq!(map, [Some(0), Some(1), Some(2), Some(3)]);
        assert_eq!(legacy.bands().as_slice(), want);
    }

    #[test]
    fn the_old_view_carries_what_it_can() {
        let eq = Equaliser {
            on: true,
            bands: Bands::from_slice(&[
                Band::new(BandKind::LowCut, 60., 0., 0.71),
                Band::new(BandKind::Peak, 6000., 3., 2.),
                Band::new(BandKind::Peak, 100., -4., 1.),
                Band { on: false, ..Band::new(BandKind::LowShelf, 100., 5., 0.71) },
                Band::new(BandKind::LowShelf, 700., 5., 0.71),
                Band::new(BandKind::HighShelf, 9000., -1., 0.71),
                Band::new(BandKind::Peak, 2000., 1., 1.),
            ])
            .unwrap(),
        };
        let (legacy, map) = eq.legacy();
        // No low shelf in 20–500 Hz that is on; the peaks shared out so both are
        // carried (100 Hz fits only the first, 6 kHz only the second); the cut
        // and the third peak stay out.
        assert_eq!(map, [None, Some(2), Some(1), Some(5)]);
        assert_eq!(legacy.low_shelf, Legacy::default().low_shelf);
        assert_eq!(legacy.peak_1, LegacyBand { hz: 100., gain_db: -4., q: 1. });
        assert_eq!(legacy.peak_2, LegacyBand { hz: 6000., gain_db: 3., q: 2. });
        assert_eq!(legacy.high_shelf, LegacyBand { hz: 9000., gain_db: -1., q: 0.71 });
        // An older client's change goes to the band it stands for, or comes as a
        // new band; one that changes nothing changes nothing.
        let mut changed = eq;
        let mut slots = [None; 4];
        slots[2] = Some(LegacyBand { gain_db: 6., ..legacy.peak_2 });
        slots[3] = Some(legacy.high_shelf);
        changed.apply_legacy(slots).unwrap();
        assert_eq!(changed.bands.get(1).map(|b| b.gain_db), Some(6.));
        assert_eq!(changed.bands.len(), eq.bands.len());
        let mut added = eq;
        added.apply_legacy([Some(LegacyBand { gain_db: 2., ..legacy.low_shelf }), None, None, None]).unwrap();
        assert_eq!(added.bands.as_slice().last(), Some(&Band::new(BandKind::LowShelf, 120., 2., 0.71)));
        // Through JSON, as the service gives it.
        let mut v = serde_json::to_value(eq).unwrap();
        v["peak_2"] = serde_json::json!({ "hz": 6000.0, "gain_db": 6.0, "q": 2.0 });
        let read: Equaliser = serde_json::from_value(v).unwrap();
        assert_eq!(read, changed);
        // No room for a new band: refused.
        let mut full = Equaliser { on: true, bands: Bands::from_slice(&[Band::new(BandKind::LowCut, 30., 0., 0.71); MAX_BANDS]).unwrap() };
        assert!(full.apply_legacy([None, Some(LegacyBand { gain_db: 3., ..LegacyBand::default() }), None, None]).unwrap_err().contains("at most 10"));
    }

    #[test]
    fn a_band_off_or_flat_adds_nothing() {
        let r = 48000.;
        let mut bands = [Band::new(BandKind::Peak, 1000., 6., 1.), Band::new(BandKind::HighCut, 5000., 9., 0.71)];
        assert!((response_db(&bands, r, 1000.) - 6.).abs() < 0.01);
        assert!(response_db(&bands, r, 10000.) < -9.);
        bands[1].on = false;
        assert!(bands[1].is_flat() && !bands[0].is_flat());
        assert!((response_db(&bands, r, 1000.) - 6.).abs() < 1e-9);
        assert!(Band::new(BandKind::Peak, 300., 0., 1.).is_flat());
        assert!(!Band::new(BandKind::LowCut, 300., 0., 1.).is_flat());
        let eq = Equaliser { on: false, bands: Bands::from_slice(&bands).unwrap() };
        assert_eq!(eq.response_db(r, 1000.), 0.);
    }

    /// The curve's values both sides must give, computed here from the engine's
    /// coefficients: `web/test/fixtures/eq/response.json`, read by the website's
    /// test of its curve (`web/test/eq.test.js`). `UPDATE_GOLDEN=1` writes it again.
    #[test]
    fn the_curve_matches_its_golden_values() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/test/fixtures/eq/response.json");
        let rate = 48000.;
        // The third-octave centres, and a few where the cases have their bands.
        let mut hz = vec![20., 25., 31.5, 40., 50., 63., 80., 100., 125., 160., 200., 250., 315., 400., 500., 630., 800., 1000., 1250., 1600.];
        hz.extend([2000., 2500., 3150., 4000., 5000., 6300., 8000., 10000., 12500., 16000., 20000., 30., 90., 120., 180., 3000., 12000., 18000., 21000., 23000.]);
        let cases: Vec<(&str, Vec<Band>)> = vec![
            ("clean voice (flat)", Equaliser::default().bands.as_slice().to_vec()),
            ("one peak", vec![Band::new(BandKind::Peak, 1000., 6., 1.)]),
            ("narrow cut", vec![Band::new(BandKind::Peak, 3150., -12., 8.)]),
            ("shelves", vec![Band::new(BandKind::LowShelf, 100., 6., 0.71), Band::new(BandKind::HighShelf, 8000., -4.5, 0.71)]),
            ("steep shelves", vec![Band::new(BandKind::LowShelf, 250., -9., 2.), Band::new(BandKind::HighShelf, 2500., 7., 1.5)]),
            ("cuts", vec![Band::new(BandKind::LowCut, 80., 0., 0.71), Band::new(BandKind::HighCut, 12000., 0., 0.71)]),
            ("resonant cuts", vec![Band::new(BandKind::LowCut, 200., 5., 4.), Band::new(BandKind::HighCut, 3000., -5., 0.3)]),
            ("near nyquist", vec![Band::new(BandKind::HighShelf, 20000., 12., 0.71), Band::new(BandKind::Peak, 23000., 6., 1.)]),
            (
                "ten bands, one off",
                vec![
                    Band::new(BandKind::LowCut, 30., 0., 0.71),
                    Band::new(BandKind::LowShelf, 90., 4., 0.71),
                    Band::new(BandKind::Peak, 180., -3., 1.4),
                    Band::new(BandKind::Peak, 400., 2.5, 0.8),
                    Band { on: false, ..Band::new(BandKind::Peak, 900., 12., 1.) },
                    Band::new(BandKind::Peak, 1500., -1.5, 2.),
                    Band::new(BandKind::Peak, 3000., 4., 1.),
                    Band::new(BandKind::Peak, 6000., -6., 5.),
                    Band::new(BandKind::HighShelf, 10000., 3., 0.71),
                    Band::new(BandKind::HighCut, 18000., 0., 0.71),
                ],
            ),
            ("broadcast", crate::settings::Settings::broadcast().eq.bands.as_slice().to_vec()),
        ];
        let made = serde_json::json!({
            "rate": rate,
            "hz": hz,
            "cases": cases.iter().map(|(name, bands)| serde_json::json!({
                "name": name,
                "bands": bands,
                "db": hz.iter().map(|&f| response_db(bands, rate, f)).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
        });
        if std::env::var_os("UPDATE_GOLDEN").is_some() {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, serde_json::to_string_pretty(&made).unwrap() + "\n").unwrap();
        }
        // (serde_json reads a float to within a unit in the last place.)
        let close = |a: &serde_json::Value, b: &serde_json::Value| {
            let (a, b) = (a.as_array().unwrap(), b.as_array().unwrap());
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a.as_f64().unwrap() - b.as_f64().unwrap()).abs() < 1e-9)
        };
        let kept: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(close(&kept["hz"], &made["hz"]));
        let (kept, made) = (kept["cases"].as_array().unwrap(), made["cases"].as_array().unwrap());
        assert_eq!(kept.len(), made.len());
        for (k, m) in kept.iter().zip(made) {
            let bands = |v: &serde_json::Value| serde_json::from_value::<Vec<Band>>(v["bands"].clone()).unwrap();
            assert_eq!(bands(k), bands(m), "{}", m["name"]);
            assert!(close(&k["db"], &m["db"]), "{}", m["name"]);
        }
    }
}
