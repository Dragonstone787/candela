//! Turns sound into the values lighting uses: loudness, peak, beat, bass, mid,
//! treble and 16 spectrum bands, each 0..1 (see the `audio.*` signal names in
//! [`candela_core::audio`]).
//!
//! The sound is mixed to mono and analysed every hop (about 10 ms) over the last
//! window (about 43 ms: a 2048-point FFT at 48 kHz, Hann windowed).
//!
//! - Loudness is the RMS over the window, peak the largest sample in it. Both are
//!   shown on one dB scale: [`RANGE_DB`] decibels up to a reference map to 0..1.
//!   Without auto gain the reference is full scale (0 dBFS); with it, it follows
//!   the recent loudness ([`HEADROOM_DB`] above it, never below [`MIN_REF_DB`]),
//!   so the lights look alike at any volume setting (loopback capture is usually
//!   after the volume control).
//! - Bands sum the power of their frequencies, divided by their share of the
//!   octaves analysed, so pink noise (equal energy per octave, roughly how music
//!   spreads) lights every band alike and as high as the loudness. Bass, mid and
//!   treble are three wider bands, normalised the same way.
//! - The lowest bands are narrower than that window can tell apart. They come from
//!   one four times as long ([`Low`]), at an eighth of the rate, that weighs the
//!   newest sound most: a deep note shows in one band instead of four, and a kick
//!   about 30 ms later there. Loudness, bass and beat keep the short one.
//! - Beats are onsets: a jump in the spectrum (spectral flux of log magnitudes,
//!   weighted to the low end where kick and snare drums sit) well above its
//!   average over the last second. A beat sets `beat` to 1, which then decays.
//! - Values rise at once and fall smoothly, so lights don't flicker between hops.

use crate::fft::{Complex, Fft};
use candela_core::audio::{BAND_COUNT, BANDS, BASS, BEAT, LEVEL, MID, PEAK, TREBLE};
use serde::Serialize;
use std::collections::VecDeque;
use std::ops::Range;

/// The spectrum bands run from here...
pub const SPECTRUM_LOW_HZ: f32 = 30.0;
/// ...to here (or just below half the sample rate, if that is lower).
pub const SPECTRUM_HIGH_HZ: f32 = 16_000.0;
/// Bass is below this, mid from here...
pub const BASS_MID_HZ: f32 = 250.0;
/// ...to here, treble above.
pub const MID_TREBLE_HZ: f32 = 4_000.0;
/// The lowest frequency counted as bass.
const BASS_LOW_HZ: f32 = 20.0;

/// Band `i`'s frequencies (Hz), where the sample rate is 44.1 kHz or more.
pub fn band_range(i: usize) -> (f32, f32) {
    let edge = |i: usize| {
        SPECTRUM_LOW_HZ * (SPECTRUM_HIGH_HZ / SPECTRUM_LOW_HZ).powf(i as f32 / BAND_COUNT as f32)
    };
    (edge(i), edge(i + 1))
}

/// Decibels shown between 0 and 1.
pub const RANGE_DB: f32 = 40.0;
/// With auto gain, the reference (shown as 1) sits this far above the recent
/// loudness, so loud moments reach the top without sitting there.
pub const HEADROOM_DB: f32 = 6.0;
/// Auto gain never puts the reference below this (dBFS): quiet sound stays quiet
/// and background noise stays dark.
pub const MIN_REF_DB: f32 = -30.0;
/// How fast auto gain follows sound getting quieter; louder sound is followed at
/// once.
const RELEASE_DB_PER_S: f32 = 3.0;
/// Time constant of the loudness that auto gain follows (seconds).
const LOUDNESS_TAU: f32 = 1.0;
/// Quieter than this (dBFS) is silence.
const SILENCE_DB: f32 = -80.0;

/// Fall time constants (seconds): loudness and bands, peak, beat.
const FALL: f32 = 0.12;
const PEAK_FALL: f32 = 0.3;
const BEAT_FALL: f32 = 0.15;
/// Falling values below this show as 0 (less than one step of an 8-bit LED), so
/// quiet ends cleanly.
const FLOOR: f32 = 0.003;

/// A beat's onset strength must exceed the last second's average by this many
/// standard deviations...
const BEAT_SPREAD: f32 = 1.5;
/// ...and this much at least (log-magnitude units), so steady sound has none...
const BEAT_MIN_FLUX: f32 = 0.04;
/// ...come at least this long after the previous beat (seconds)...
const BEAT_GAP: f32 = 0.2;
/// ...and while the loudness shows at least this.
const BEAT_MIN_LEVEL: f32 = 0.15;
/// How much onset history the threshold looks at (seconds).
const BEAT_HISTORY: f32 = 1.0;
/// Onsets are looked for here (Hz): kick drums and bass...
const ONSET_LOW: (f32, f32) = (30.0, 200.0);
/// ...and here, counting half: snares and other hits.
const ONSET_MID: (f32, f32) = (200.0, 1500.0);
/// Log-magnitude compression: `ln(1 + C·amplitude)`.
const LOG_C: f32 = 1000.0;

/// One set of values, as published.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct AudioValues {
    pub level: f32,
    pub peak: f32,
    pub beat: f32,
    pub bass: f32,
    pub mid: f32,
    pub treble: f32,
    pub bands: [f32; BAND_COUNT],
}

impl AudioValues {
    /// Every value with its signal name (`audio.level`, ..., `audio.band.15`).
    pub fn signals(&self) -> impl Iterator<Item = (&'static str, f32)> + '_ {
        [
            (LEVEL, self.level),
            (PEAK, self.peak),
            (BEAT, self.beat),
            (BASS, self.bass),
            (MID, self.mid),
            (TREBLE, self.treble),
        ]
        .into_iter()
        .chain(BANDS.iter().copied().zip(self.bands))
    }

    /// Nothing shows: every value is (about) zero.
    pub fn is_silent(&self) -> bool {
        self.signals().all(|(_, v)| v < 1e-3)
    }
}

/// FFT bins with the share of each that lies in a frequency range.
#[derive(Clone, Debug, Default)]
struct BinWeights(Vec<(usize, f32)>);

impl BinWeights {
    /// Bin `k` covers `(k - 0.5) * df .. (k + 0.5) * df`.
    fn new(lo: f32, hi: f32, df: f32, bins: usize) -> Self {
        let mut out = Vec::new();
        for k in 0..bins {
            let (a, b) = ((k as f32 - 0.5) * df, (k as f32 + 0.5) * df);
            let overlap = b.min(hi) - a.max(lo);
            if overlap > 0.0 {
                out.push((k, overlap / df));
            }
        }
        Self(out)
    }

    fn sum(&self, power: &[f32]) -> f32 {
        self.0.iter().map(|&(k, w)| power[k] * w).sum()
    }
}

/// The low end of the sound at a lower rate, for the bands the short window can't
/// tell apart: bins a quarter as wide, for half the work of the short window.
struct Low {
    fft: Fft,
    /// Samples averaged into one.
    every: usize,
    /// The average being filled and the next: each sample counts for both, for the
    /// next the more the later it comes. That takes out what the lower rate would
    /// fold down onto the low end (52 dB there).
    now: f32,
    next: f32,
    filled: usize,
    window: Vec<f32>,
    power_scale: f32,
    /// The last averages, as a ring; `pos` is the oldest.
    ring: Vec<f32>,
    pos: usize,
    buf: Vec<Complex>,
    /// The bins of the bands, and no more.
    power: Vec<f32>,
}

impl Low {
    /// Averages kept: the length of its FFT.
    const POINTS: usize = 1024;
    /// How far the window's top lies from the oldest sound towards the newest.
    const TOP: f32 = 0.75;

    /// For a short window of `n` samples; `bins` of its own are looked at.
    fn new(n: usize, bins: usize) -> Self {
        let m = Self::POINTS;
        let window: Vec<f32> = (0..m)
            .map(|i| {
                let at = (i as f32 + 0.5) / m as f32;
                let up = if at < Self::TOP { at / Self::TOP } else { (1.0 - at) / (1.0 - Self::TOP) };
                0.5 - 0.5 * (std::f32::consts::PI * up).cos()
            })
            .collect();
        let energy: f32 = window.iter().map(|w| w * w).sum();
        Self {
            fft: Fft::new(m),
            every: (4 * n / m).max(1),
            now: 0.0,
            next: 0.0,
            filled: 0,
            power_scale: 2.0 / (m as f32 * energy),
            window,
            ring: vec![0.0; m],
            pos: 0,
            buf: vec![(0.0, 0.0); m],
            power: vec![0.0; bins.min(m / 2)],
        }
    }

    fn feed(&mut self, sample: f32) {
        let later = (self.filled as f32 + 0.5) / self.every as f32;
        self.now += sample * (1.0 - later);
        self.next += sample * later;
        self.filled += 1;
        if self.filled == self.every {
            self.ring[self.pos] = self.now / self.every as f32;
            self.pos = (self.pos + 1) % self.ring.len();
            (self.now, self.next, self.filled) = (self.next, 0.0, 0);
        }
    }

    fn analyse(&mut self) {
        let m = self.ring.len();
        for (i, (b, w)) in self.buf.iter_mut().zip(&self.window).enumerate() {
            *b = (self.ring[(self.pos + i) % m] * w, 0.0);
        }
        self.fft.forward(&mut self.buf);
        for (p, (re, im)) in self.power.iter_mut().zip(&self.buf) {
            *p = (re * re + im * im) * self.power_scale;
        }
    }
}

/// Decibels of a power ratio; silence is minus infinity.
fn db(power: f32) -> f32 {
    if power > 0.0 {
        10.0 * power.log10()
    } else {
        f32::NEG_INFINITY
    }
}

/// Moves a shown value towards `target`: at once when it rises, with time
/// constant `tau` when it falls (to 0 once below [`FLOOR`]).
fn follow(shown: &mut f32, target: f32, dt: f32, tau: f32) {
    if target >= *shown {
        *shown = target;
    } else {
        *shown += (target - *shown) * (1.0 - (-dt / tau).exp());
        if *shown < FLOOR {
            *shown = target.max(0.0);
        }
    }
}

/// Analyses a stream of sound. Feed it samples; it hands out values every hop.
pub struct Analyzer {
    sample_rate: f32,
    fft: Fft,
    /// Samples between analyses.
    hop: usize,
    window: Vec<f32>,
    /// Scales `|X[k]|²` to the mean-square power of bin `k`.
    power_scale: f32,
    /// The last `n` mono samples, as a ring; `pos` is the oldest.
    ring: Vec<f32>,
    pos: usize,
    /// Samples since the last analysis.
    fresh: usize,
    buf: Vec<Complex>,
    /// One-sided power spectrum, `n / 2 + 1` bins.
    power: Vec<f32>,
    low: Low,
    /// The first `low_bands` are bins of `low`, the rest of `power`.
    bands: Vec<BinWeights>,
    low_bands: usize,
    /// Each band's share of the octaves analysed.
    band_share: f32,
    /// Bass, mid and treble with their shares.
    wide: [(BinWeights, f32); 3],
    onset_low: Range<usize>,
    onset_mid: Range<usize>,
    /// Log magnitudes of the onset bins at the last analysis.
    last_log: Vec<f32>,
    flux_history: VecDeque<f32>,
    history_len: usize,
    since_beat: f32,
    /// Slow mean-square power, and the loudness auto gain follows (dBFS).
    loudness: f32,
    track_db: f32,
    auto_gain: bool,
    values: AudioValues,
}

impl Analyzer {
    /// An analyser for sound at `sample_rate` Hz, with or without auto gain.
    pub fn new(sample_rate: u32, auto_gain: bool) -> Self {
        let sr = sample_rate.clamp(8_000, 768_000) as f32;
        // About 43 ms: 2048 points at 44.1 and 48 kHz, more at higher rates.
        let n = ((sr / 24.0) as usize)
            .next_power_of_two()
            .clamp(512, 32_768);
        let hop = n / 4;
        let window: Vec<f32> = (0..n)
            .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos())
            .collect();
        let window_energy: f32 = window.iter().map(|w| w * w).sum();
        let bins = n / 2 + 1;
        let df = sr / n as f32;
        let high = SPECTRUM_HIGH_HZ.min(sr * 0.475);
        let octaves = (high / SPECTRUM_LOW_HZ).log2();
        let edge = |i: usize| {
            SPECTRUM_LOW_HZ * (high / SPECTRUM_LOW_HZ).powf(i as f32 / BAND_COUNT as f32)
        };
        // Bands less than three bins wide are the long window's.
        let low_bands = (0..BAND_COUNT).take_while(|&i| edge(i + 1) - edge(i) < 3.0 * df).count();
        let low = Low::new(n, (edge(low_bands) / (df / 4.0)) as usize + 2);
        let bands = (0..BAND_COUNT)
            .map(|i| {
                let (df, bins) = if i < low_bands { (df / 4.0, low.power.len()) } else { (df, bins) };
                BinWeights::new(edge(i), edge(i + 1), df, bins)
            })
            .collect();
        let wide = |lo: f32, hi: f32| {
            let hi = hi.min(high);
            (
                BinWeights::new(lo, hi, df, bins),
                ((hi / lo).log2() / octaves).max(1e-3),
            )
        };
        let range = |(lo, hi): (f32, f32)| {
            let k = |f: f32| ((f / df).round() as usize).clamp(1, bins - 1);
            k(lo)..k(hi).max(k(lo) + 1)
        };
        let history_len = ((BEAT_HISTORY * sr / hop as f32) as usize).max(8);
        let (onset_low, onset_mid) = (range(ONSET_LOW), range(ONSET_MID));
        Self {
            sample_rate: sr,
            fft: Fft::new(n),
            hop,
            window,
            power_scale: 1.0 / (n as f32 * window_energy),
            ring: vec![0.0; n],
            pos: 0,
            fresh: 0,
            buf: vec![(0.0, 0.0); n],
            power: vec![0.0; bins],
            low,
            bands,
            low_bands,
            band_share: 1.0 / BAND_COUNT as f32,
            wide: [
                wide(BASS_LOW_HZ, BASS_MID_HZ),
                wide(BASS_MID_HZ, MID_TREBLE_HZ),
                wide(MID_TREBLE_HZ, high),
            ],
            last_log: vec![0.0; onset_low.len() + onset_mid.len()],
            onset_low,
            onset_mid,
            flux_history: VecDeque::with_capacity(history_len),
            history_len,
            since_beat: BEAT_GAP,
            loudness: 0.0,
            track_db: MIN_REF_DB - HEADROOM_DB,
            auto_gain,
            values: AudioValues::default(),
        }
    }

    /// Seconds between two sets of values.
    pub fn hop_seconds(&self) -> f32 {
        self.hop as f32 / self.sample_rate
    }

    /// The latest values.
    pub fn values(&self) -> &AudioValues {
        &self.values
    }

    /// Feeds interleaved samples of `channels` channels (full scale is ±1); calls
    /// `out` with the values after every hop. The channels are summed and
    /// halved, as stereo is, however many there are: music on a 5.1 or 7.1
    /// output plays on the two front channels and leaves the others silent, and
    /// a mean over all six or eight would show it 9.5 or 12 dB too low.
    pub fn push(&mut self, samples: &[f32], channels: usize, out: &mut dyn FnMut(&AudioValues)) {
        let channels = channels.max(1);
        let scale = 1.0 / channels.min(2) as f32;
        for frame in samples.chunks_exact(channels) {
            let mono: f32 = frame.iter().sum::<f32>() * scale;
            self.feed(if mono.is_finite() { mono } else { 0.0 }, out);
        }
    }

    /// Starts again from silence: the samples, the beat's history and the
    /// loudness forgotten, the values at zero. For sound that begins after a
    /// long break (the PC slept), which has nothing to do with what came before.
    pub fn reset(&mut self) {
        *self = Self::new(self.sample_rate as u32, self.auto_gain);
    }

    /// Feeds `frames` frames of silence: what loopback capture means by no data.
    pub fn push_silence(&mut self, frames: usize, out: &mut dyn FnMut(&AudioValues)) {
        for _ in 0..frames {
            self.feed(0.0, out);
        }
    }

    fn feed(&mut self, sample: f32, out: &mut dyn FnMut(&AudioValues)) {
        self.ring[self.pos] = sample;
        self.pos = (self.pos + 1) % self.ring.len();
        self.low.feed(sample);
        self.fresh += 1;
        if self.fresh >= self.hop {
            self.fresh = 0;
            self.analyse();
            out(&self.values);
        }
    }

    /// Maps decibels to 0..1 below the reference `reference`.
    fn show(db: f32, reference: f32) -> f32 {
        if db < SILENCE_DB {
            return 0.0;
        }
        ((db - (reference - RANGE_DB)) / RANGE_DB).clamp(0.0, 1.0)
    }

    fn analyse(&mut self) {
        let n = self.ring.len();
        let dt = self.hop_seconds();
        let mut peak = 0.0f32;
        for i in 0..n {
            let x = self.ring[(self.pos + i) % n];
            peak = peak.max(x.abs());
            self.buf[i] = (x * self.window[i], 0.0);
        }
        self.fft.forward(&mut self.buf);
        let last = self.power.len() - 1;
        for (k, p) in self.power.iter_mut().enumerate() {
            let (re, im) = self.buf[k];
            let one_sided = if k == 0 || k == last { 1.0 } else { 2.0 };
            *p = (re * re + im * im) * self.power_scale * one_sided;
        }
        self.low.analyse();
        let mean_square: f32 = self.power.iter().sum();

        // The reference: full scale, or with auto gain the recent loudness.
        self.loudness += (mean_square - self.loudness) * (1.0 - (-dt / LOUDNESS_TAU).exp());
        let loud_db = db(self.loudness).max(-200.0);
        self.track_db = (self.track_db - RELEASE_DB_PER_S * dt).max(loud_db);
        let reference = if self.auto_gain {
            (self.track_db + HEADROOM_DB).max(MIN_REF_DB)
        } else {
            0.0
        };

        let level = Self::show(db(mean_square), reference);
        let peak = Self::show(20.0 * peak.max(1e-12).log10(), reference);
        let v = &mut self.values;
        follow(&mut v.level, level, dt, FALL);
        follow(&mut v.peak, peak.max(level), dt, PEAK_FALL);
        v.peak = v.peak.max(v.level);
        for (i, (shown, weights)) in v.bands.iter_mut().zip(&self.bands).enumerate() {
            let power = if i < self.low_bands { &self.low.power } else { &self.power };
            let x = Self::show(db(weights.sum(power) / self.band_share), reference);
            follow(shown, x, dt, FALL);
        }
        for (shown, (weights, share)) in [&mut v.bass, &mut v.mid, &mut v.treble]
            .into_iter()
            .zip(&self.wide)
        {
            let x = Self::show(db(weights.sum(&self.power) / share), reference);
            follow(shown, x, dt, FALL);
        }
        self.beat(level, dt);
    }

    /// Onset detection; updates `values.beat`.
    fn beat(&mut self, level: f32, dt: f32) {
        let power = &self.power;
        let logs = self
            .onset_low
            .clone()
            .chain(self.onset_mid.clone())
            .map(|k| (1.0 + LOG_C * power[k].sqrt()).ln());
        let (mut low, mut mid) = (0.0f32, 0.0f32);
        let split = self.onset_low.len();
        for (i, (now, last)) in logs.zip(self.last_log.iter_mut()).enumerate() {
            let rise = (now - *last).max(0.0);
            *last = now;
            if i < split {
                low += rise;
            } else {
                mid += rise;
            }
        }
        let flux = low / split.max(1) as f32 + 0.5 * mid / self.onset_mid.len().max(1) as f32;
        let count = self.flux_history.len().max(1) as f32;
        let mean = self.flux_history.iter().sum::<f32>() / count;
        let var = self
            .flux_history
            .iter()
            .map(|f| (f - mean) * (f - mean))
            .sum::<f32>()
            / count;
        let threshold = mean + BEAT_SPREAD * var.sqrt() + BEAT_MIN_FLUX;
        let full = self.flux_history.len() >= self.history_len / 2;
        if self.flux_history.len() == self.history_len {
            self.flux_history.pop_front();
        }
        self.flux_history.push_back(flux);
        self.since_beat += dt;
        if full && flux > threshold && self.since_beat >= BEAT_GAP && level >= BEAT_MIN_LEVEL {
            self.since_beat = 0.0;
            self.values.beat = 1.0;
        } else {
            self.values.beat *= (-dt / BEAT_FALL).exp();
            if self.values.beat < FLOOR {
                self.values.beat = 0.0;
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const SR: u32 = 48_000;

    /// Runs `seconds` of `f(t)` (mono) through `a`; returns every set of values.
    pub(crate) fn feed(
        a: &mut Analyzer,
        seconds: f32,
        start: f32,
        f: impl Fn(f32) -> f32,
    ) -> Vec<AudioValues> {
        let sr = a.sample_rate;
        let samples: Vec<f32> = (0..(seconds * sr) as usize)
            .map(|i| f(start + i as f32 / sr))
            .collect();
        let mut out = Vec::new();
        a.push(&samples, 1, &mut |v| out.push(*v));
        out
    }

    fn sine(freq: f32, amp: f32) -> impl Fn(f32) -> f32 {
        move |t| amp * (std::f32::consts::TAU * freq * t).sin()
    }

    fn last(a: &mut Analyzer, seconds: f32, f: impl Fn(f32) -> f32) -> AudioValues {
        *feed(a, seconds, 0.0, f).last().unwrap()
    }

    fn argmax(bands: &[f32]) -> usize {
        (0..bands.len())
            .max_by(|&a, &b| bands[a].total_cmp(&bands[b]))
            .unwrap()
    }

    /// A tiny deterministic noise source.
    pub(crate) struct Noise(u64);

    impl Noise {
        pub(crate) fn new() -> Self {
            Self(0x2545_f491_4f6c_dd1d)
        }

        /// White noise, -1..1.
        pub(crate) fn white(&mut self) -> f32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 40) as f32 / (1u64 << 23) as f32 - 1.0
        }
    }

    #[test]
    fn silence_shows_nothing() {
        let mut a = Analyzer::new(SR, true);
        let values = feed(&mut a, 2.0, 0.0, |_| 0.0);
        assert!(values.iter().all(|v| v.is_silent() && v.beat == 0.0));
        // About one set every 10.7 ms.
        assert!((180..=190).contains(&values.len()), "{}", values.len());
        let mut out = 0;
        a.push_silence(48_000, &mut |_| out += 1);
        assert!((90..=95).contains(&out), "{out}");
    }

    #[test]
    fn loudness_and_peak_on_the_db_scale() {
        // Without auto gain: a full-scale sine is -3 dBFS RMS, 0 dBFS peak.
        let mut a = Analyzer::new(SR, false);
        let v = last(&mut a, 1.0, sine(1000.0, 1.0));
        assert!((v.level - (1.0 - 3.0 / RANGE_DB)).abs() < 0.01, "{v:?}");
        assert!(v.peak > 0.99, "{v:?}");
        // 20 dB quieter reads 20 dB lower.
        let mut a = Analyzer::new(SR, false);
        let quiet = last(&mut a, 1.0, sine(1000.0, 0.1));
        assert!(
            (quiet.level - (1.0 - 23.0 / RANGE_DB)).abs() < 0.01,
            "{quiet:?}"
        );
        assert!(quiet.peak > quiet.level && quiet.peak < 0.6, "{quiet:?}");
    }

    #[test]
    fn auto_gain_shows_loud_and_quiet_alike() {
        let settle = |amp: f32| {
            let mut a = Analyzer::new(SR, true);
            last(&mut a, 6.0, sine(440.0, amp)).level
        };
        let (loud, quiet) = (settle(1.0), settle(0.1));
        let want = 1.0 - HEADROOM_DB / RANGE_DB;
        assert!(
            (loud - want).abs() < 0.03 && (quiet - want).abs() < 0.03,
            "{loud} {quiet}"
        );
        // Very quiet sound stays quiet: the gain has a limit.
        let whisper = settle(0.001);
        assert!(whisper < 0.3, "{whisper}");
        // Sound getting louder shows at once; the gain then settles.
        let mut a = Analyzer::new(SR, true);
        feed(&mut a, 4.0, 0.0, sine(440.0, 0.05));
        let jump = feed(&mut a, 0.1, 4.0, sine(440.0, 0.5));
        assert!(jump.last().unwrap().level > 0.95, "{:?}", jump.last());
    }

    #[test]
    fn bands_follow_frequency() {
        let high = SPECTRUM_HIGH_HZ;
        for band in 0..BAND_COUNT {
            // A sine at the band's centre (geometric) lights that band most.
            let lo = SPECTRUM_LOW_HZ * (high / SPECTRUM_LOW_HZ).powf(band as f32 / 16.0);
            let hi = SPECTRUM_LOW_HZ * (high / SPECTRUM_LOW_HZ).powf((band + 1) as f32 / 16.0);
            let mut a = Analyzer::new(SR, false);
            let v = last(&mut a, 0.5, sine((lo * hi).sqrt(), 0.5));
            assert_eq!(argmax(&v.bands), band, "{v:?}");
            assert!(v.bands[band] > 0.9);
            // Far bands stay dark.
            for (i, b) in v.bands.iter().enumerate() {
                if i.abs_diff(band) >= 3 {
                    assert!(*b < 0.35, "band {band}: band {i} is {b}");
                }
            }
        }
    }

    #[test]
    fn deep_notes_show_in_a_band_of_their_own() {
        // A bass's lowest notes, E1 to A2, and a kick's 55 Hz.
        for freq in [41.2, 55.0, 73.4, 82.4, 110.0] {
            let own = (0..BAND_COUNT).find(|&i| (band_range(i).0..band_range(i).1).contains(&freq)).unwrap();
            for sr in [44_100, 48_000, 192_000] {
                let mut a = Analyzer::new(sr, false);
                let v = last(&mut a, 0.5, sine(freq, 0.5));
                assert_eq!(argmax(&v.bands), own, "{freq} Hz at {sr}: {v:?}");
                let dark = v.bands.iter().enumerate().filter(|(i, b)| i.abs_diff(own) >= 2 && **b > 0.35).count();
                assert_eq!(dark, 0, "{freq} Hz at {sr}: {:?}", v.bands);
            }
        }
        // Two notes an octave apart are two bars with a gap between them.
        let mut a = Analyzer::new(SR, false);
        let v = last(&mut a, 0.5, |t| sine(36.0, 0.3)(t) + sine(118.0, 0.3)(t));
        assert!(v.bands[0] > 0.8 && v.bands[3] > 0.8 && v.bands[1].min(v.bands[2]) < 0.45, "{:?}", v.bands);
        // High sound doesn't fold down onto them, not even next to the lower rate.
        for freq in [5_900.0, 6_050.0, 12_100.0] {
            let mut a = Analyzer::new(SR, false);
            let v = last(&mut a, 0.5, sine(freq, 1.0));
            assert!(v.bands[..5].iter().all(|b| *b < 0.05), "{freq} Hz: {:?}", v.bands);
        }
    }

    #[test]
    fn a_deep_note_shows_within_50_ms() {
        let mut a = Analyzer::new(SR, false);
        feed(&mut a, 0.5, 0.0, |_| 0.0);
        let values = feed(&mut a, 0.2, 0.0, sine(55.0, 0.5));
        let half = values.iter().position(|v| v.bands[1] > 0.5).unwrap() as f32 * a.hop_seconds();
        let bass = values.iter().position(|v| v.bass > 0.5).unwrap() as f32 * a.hop_seconds();
        assert!(half < 0.05 && bass < 0.02, "band after {half} s, bass after {bass} s");
    }

    #[test]
    fn bass_mid_and_treble() {
        // A -9 dBFS sine (0.775 on the loudness scale) reads higher in a range
        // narrower than the whole spectrum: bass and mid cover four of its nine
        // octaves (+4 dB), treble two (+6.5 dB).
        let mut a = Analyzer::new(SR, false);
        let low = last(&mut a, 0.5, sine(60.0, 0.5));
        assert!(
            low.bass > 0.85 && low.treble < 0.05 && low.mid < 0.05,
            "{low:?}"
        );
        let mut a = Analyzer::new(SR, false);
        let mid = last(&mut a, 0.5, sine(1000.0, 0.5));
        assert!(
            mid.mid > 0.85 && mid.bass < 0.05 && mid.treble < 0.05,
            "{mid:?}"
        );
        let mut a = Analyzer::new(SR, false);
        let high = last(&mut a, 0.5, sine(9000.0, 0.5));
        assert!(
            high.treble > 0.9 && high.bass < 0.05 && high.mid < 0.05,
            "{high:?}"
        );
        assert!(
            high.treble > mid.mid && mid.mid > a.values().level,
            "narrower ranges read higher"
        );
    }

    #[test]
    fn pink_noise_lights_every_band_alike() {
        // Pink noise from white through a sum of first-order lowpass stages
        // (Paul Kellet's well-known approximation, -3 dB per octave).
        let mut noise = Noise::new();
        let mut b = [0.0f32; 7];
        let samples: Vec<f32> = (0..SR as usize * 4)
            .map(|_| {
                let w = noise.white();
                b[0] = 0.99886 * b[0] + w * 0.0555179;
                b[1] = 0.99332 * b[1] + w * 0.0750759;
                b[2] = 0.96900 * b[2] + w * 0.153_852;
                b[3] = 0.86650 * b[3] + w * 0.3104856;
                b[4] = 0.55000 * b[4] + w * 0.5329522;
                b[5] = -0.7616 * b[5] - w * 0.0168980;
                let pink = b[0] + b[1] + b[2] + b[3] + b[4] + b[5] + b[6] + w * 0.5362;
                b[6] = w * 0.115926;
                pink * 0.05
            })
            .collect();
        let mut a = Analyzer::new(SR, false);
        let mut sum = [0.0f32; BAND_COUNT];
        let mut count = 0;
        a.push(&samples, 1, &mut |v| {
            for (s, b) in sum.iter_mut().zip(v.bands) {
                *s += b;
            }
            count += 1;
        });
        let avg: Vec<f32> = sum.iter().map(|s| s / count as f32).collect();
        let (lo, hi) = avg
            .iter()
            .fold((1.0f32, 0.0f32), |(l, h), &v| (l.min(v), h.max(v)));
        assert!(hi - lo < 0.2, "bands {avg:?}");
        // ... and about as high as the loudness.
        let level = a.values().level;
        assert!(
            avg.iter().all(|b| (b - level).abs() < 0.2),
            "{avg:?} vs {level}"
        );
    }

    /// A kick drum: a falling sine burst, every beat at `bpm`, over a soft pad.
    pub(crate) fn kicks(bpm: f32) -> impl Fn(f32) -> f32 {
        move |t| {
            let beat = 60.0 / bpm;
            let since = t % beat;
            let kick = (-since / 0.05).exp()
                * (std::f32::consts::TAU * (50.0 + 60.0 * (-since / 0.02).exp()) * since).sin();
            let pad = 0.1 * (std::f32::consts::TAU * 330.0 * t).sin()
                + 0.08 * (std::f32::consts::TAU * 440.0 * t).sin();
            0.8 * kick + pad
        }
    }

    /// Times (s) at which `beat` jumped to 1.
    fn beat_times(a: &Analyzer, values: &[AudioValues], start: f32) -> Vec<f32> {
        let hop = a.hop_seconds();
        values
            .iter()
            .enumerate()
            .filter(|(_, v)| v.beat == 1.0)
            .map(|(i, _)| start + (i + 1) as f32 * hop)
            .collect()
    }

    #[test]
    fn beats_follow_a_kick_drum() {
        for bpm in [90.0, 128.0] {
            let mut a = Analyzer::new(SR, true);
            let values = feed(&mut a, 10.0, 0.0, kicks(bpm));
            let times = beat_times(&a, &values, 0.0);
            // Every kick after the first second (the threshold's history) is found,
            // close to when it hit, and nothing else.
            let period = 60.0 / bpm;
            let expected = ((10.0 - 1.0) / period) as usize;
            let found: Vec<f32> = times.iter().copied().filter(|&t| t > 1.0).collect();
            assert!(found.len().abs_diff(expected) <= 1, "{bpm} BPM: {found:?}");
            for t in &found {
                let late = t % period;
                assert!(
                    late < 0.05,
                    "{bpm} BPM: a beat {late:.3} s after the kick: {found:?}"
                );
            }
        }
    }

    #[test]
    fn steady_sound_has_no_beats_and_beats_decay() {
        let mut a = Analyzer::new(SR, true);
        let values = feed(&mut a, 4.0, 0.0, sine(220.0, 0.5));
        assert!(
            beat_times(&a, &values, 0.0).iter().all(|&t| t < 1.0),
            "only at the start"
        );
        let mut a = Analyzer::new(SR, true);
        let values = feed(&mut a, 3.0, 0.0, kicks(60.0));
        let hit = values.iter().rposition(|v| v.beat == 1.0).unwrap();
        let after = &values[hit..];
        let hop = a.hop_seconds();
        // e^-1 after one time constant.
        let one_tau = (BEAT_FALL / hop).round() as usize;
        assert!(
            (after[one_tau].beat - (-1.0f32).exp()).abs() < 0.05,
            "{}",
            after[one_tau].beat
        );
        assert!(after.windows(2).take(40).all(|w| w[1].beat < w[0].beat));
    }

    #[test]
    fn values_fall_smoothly_when_sound_stops() {
        let mut a = Analyzer::new(SR, false);
        feed(&mut a, 0.5, 0.0, sine(1000.0, 0.5));
        let before = a.values().level;
        let mut after = Vec::new();
        a.push_silence(SR as usize, &mut |v| after.push(v.level));
        assert!(after.windows(2).all(|w| w[1] <= w[0]), "only falls");
        let hop = a.hop_seconds();
        let one_tau = (FALL / hop).round() as usize;
        // The first hop of silence may still hold the tail of the window.
        let k = (after[one_tau + 4] / after[4]).ln() / -(one_tau as f32 * hop);
        assert!(
            (k - 1.0 / FALL).abs() < 2.0,
            "falls with tau {FALL}: {k} ({before})"
        );
        assert!(*after.last().unwrap() < 0.01);
    }

    #[test]
    fn other_sample_rates_and_stereo() {
        for sr in [44_100, 96_000, 192_000] {
            let mut a = Analyzer::new(sr, false);
            assert!(
                (0.009..0.012).contains(&a.hop_seconds()),
                "{sr}: {}",
                a.hop_seconds()
            );
            let freq = 2000.0;
            let samples: Vec<f32> = (0..sr as usize / 2)
                .flat_map(|i| {
                    let x = 0.5 * (std::f32::consts::TAU * freq * i as f32 / sr as f32).sin();
                    [x, x]
                })
                .collect();
            let mut v = AudioValues::default();
            a.push(&samples, 2, &mut |x| v = *x);
            assert!(
                (v.level - (1.0 - 9.0 / RANGE_DB)).abs() < 0.02,
                "{sr}: {v:?}"
            );
            let band = (16.0 * (freq / SPECTRUM_LOW_HZ).ln()
                / (SPECTRUM_HIGH_HZ / SPECTRUM_LOW_HZ).ln()) as usize;
            assert_eq!(argmax(&v.bands), band, "{sr}: {v:?}");
        }
        // Stereo music on a 5.1 or 7.1 output (the other channels silent) shows
        // as loud as on a stereo one.
        let level = |channels: usize| {
            let mut a = Analyzer::new(SR, false);
            let samples: Vec<f32> = (0..SR as usize / 2)
                .flat_map(|i| {
                    let x = 0.5 * (std::f32::consts::TAU * 2000.0 * i as f32 / SR as f32).sin();
                    (0..channels).map(move |c| if c < 2 { x } else { 0.0 })
                })
                .collect();
            let mut v = AudioValues::default();
            a.push(&samples, channels, &mut |x| v = *x);
            v.level
        };
        assert!((level(6) - level(2)).abs() < 0.005 && (level(8) - level(2)).abs() < 0.005, "{} {} {}", level(2), level(6), level(8));
        // Starting over forgets everything.
        let mut a = Analyzer::new(SR, true);
        let mut v = AudioValues::default();
        a.push(&[0.5, 0.5].repeat(24_000), 2, &mut |x| v = *x);
        assert!(!a.values().is_silent());
        a.reset();
        assert!(a.values().is_silent());
        assert_eq!(a.hop_seconds(), Analyzer::new(SR, true).hop_seconds());
        // Opposite channels cancel in the mono mix; garbage counts as silence.
        let mut a = Analyzer::new(SR, false);
        let mut v = AudioValues::default();
        a.push(&[0.5, -0.5].repeat(24_000), 2, &mut |x| v = *x);
        a.push(&[f32::NAN; 48_000], 1, &mut |x| v = *x);
        assert!(v.is_silent(), "{v:?}");
    }

    #[test]
    fn band_ranges_are_log_spaced() {
        assert_eq!(band_range(0).0, SPECTRUM_LOW_HZ);
        assert!((band_range(15).1 - SPECTRUM_HIGH_HZ).abs() < 0.1);
        for i in 0..BAND_COUNT - 1 {
            let (a, b) = (band_range(i), band_range(i + 1));
            assert!((a.1 - b.0).abs() < 1e-3 && (b.1 / b.0 - a.1 / a.0).abs() < 1e-3);
        }
    }

    #[test]
    fn signal_names() {
        let v = AudioValues {
            level: 0.1,
            bands: std::array::from_fn(|i| i as f32),
            ..Default::default()
        };
        let all: Vec<(&str, f32)> = v.signals().collect();
        assert_eq!(all.len(), 22);
        assert_eq!(all[0], ("audio.level", 0.1));
        assert_eq!(all[5].0, "audio.treble");
        assert_eq!(all[21], ("audio.band.15", 15.0));
    }

    #[test]
    fn analysis_is_cheap() {
        let mut a = Analyzer::new(SR, true);
        let samples: Vec<f32> = (0..SR as usize)
            .map(|i| kicks(120.0)(i as f32 / SR as f32))
            .collect();
        let budget = if cfg!(debug_assertions) { 600.0 } else { 30.0 };
        // The quickest of a few: a slow one may only mean that the computer is busy.
        let mut ms = f64::MAX;
        for _ in 0..5 {
            let t = std::time::Instant::now();
            a.push(&samples, 1, &mut |_| {});
            ms = ms.min(t.elapsed().as_secs_f64() * 1000.0);
            if ms < budget {
                break;
            }
        }
        eprintln!("one second of sound analysed in {ms:.1} ms");
        assert!(ms < budget, "{ms} ms");
    }
}
