//! Stage 3: click removal. A click (a mouse button, a key, a lip smack) is a
//! burst too short and too sudden for the voice around it to predict, so the
//! stage looks for it where a prediction from the sound before fails, and fills
//! it in from the sound on both sides.
//!
//! An autoregressive model (linear prediction, order 24 at 48 kHz) is fitted to
//! the last 20 ms every 10 ms, by the autocorrelation method with a Hann window
//! and the Levinson-Durbin recursion. Each sample's prediction error (the
//! residual) is taken with the model fitted before it, so a click can't hide in
//! the model. The residual's peak in each millisecond is compared with the
//! peaks around it: with the loudest of the 34 ms before (a voice's own pulses,
//! one per period down to 30 Hz, stand that high) and with the quieter of the
//! 2nd and 3rd milliseconds after (a consonant's burst, a vowel's start or a
//! sibilant goes on that long; a click has died away). A millisecond whose peak
//! stands out from both by more than the strength allows (20 dB at 0 %, 14 dB
//! at 50 %, 8 dB at 100 %; from the milliseconds after by 12 dB at least, which
//! keeps the bursts of t and k at any strength) holds a click: the samples from
//! where the residual first stands out by half as much (in dB) to where the
//! click's ringing has fallen back to the neighbours' level, a few samples
//! before and a quarter of a millisecond after, at most 4 ms of them, are
//! replaced by the least-squares autoregressive interpolation from the samples
//! on both sides. A longer stretch is no click and is left alone.
//!
//! The interpolation alone would leave a hole in a vowel (it can't know a
//! glottal pulse falls in the gap) and in hiss (it fills with the smoothest
//! sound that fits), so the gap's excitation is predicted first. Where the 10 ms
//! before are voiced (normalised autocorrelation of 0.4 or more at a period of
//! 60 to 400 Hz), it is the residual one period (or a few) earlier, the period
//! refined on the residual and scaled to its energy (a long-term predictor);
//! the samples after the gap then count a hundredth as much as the ones before,
//! as whatever is left of the click's ringing there would otherwise be carried
//! in. Elsewhere it is noise at the residual's level before the gap.
//!
//! The stage looks 3 ms ahead and needs the residual 1 ms before the click, so it
//! delays the sound by 5 ms and a little ([`Declick::latency`]), always, on or
//! off. Turned on, it listens 40 ms before it repairs anything.
//!
//! Methods from the published literature, written here from the papers:
//!
//! - S. V. Vaseghi and P. J. W. Rayner, "Detection and suppression of impulsive
//!   noise in speech communication systems", IEE Proceedings I 137(1), 1990:
//!   detecting impulses in speech by the residual of an autoregressive model
//!   (inverse filtering) against a threshold.
//! - S. J. Godsill and P. J. W. Rayner, "Digital Audio Restoration", Springer,
//!   1998, chapter 5: click detection by the AR residual and least-squares AR
//!   (LSAR) interpolation of the detected samples.
//! - A. J. E. M. Janssen, R. N. J. Veldhuis and L. B. Vries, "Adaptive
//!   interpolation of discrete-time signals that can be modeled as autoregressive
//!   processes", IEEE Transactions on Acoustics, Speech, and Signal Processing
//!   34(2), 1986: the interpolation as a banded Toeplitz system, solved here by
//!   a banded Cholesky factorisation.
//! - J. Makhoul, "Linear prediction: a tutorial review", Proceedings of the IEEE
//!   63(4), 1975: the autocorrelation method and the Levinson-Durbin recursion.
//!
//! - The long-term (pitch) predictor of the excitation follows the pitch-based
//!   extension of the autoregressive interpolator for speech in chapter 5 of
//!   Godsill and Rayner.
//!
//! Comparing a peak with its neighbours on both sides, rather than with one
//! threshold, the weights after the gap and the noise in voiceless gaps are
//! Candela's: they keep the voice's own pulses and the bursts of t, k and p.
//!
//! Measured on synthetic speech at 48 kHz, strength 50 % (`tests.rs`): clicks
//! between words come down by 18 to 35 dB (a key's thud rings on past the
//! 4 ms a repair may take), in vowels by 2 to 31 dB (13 to 31 in four of five,
//! by the energy the click added in 500 Hz bands), in an "s" by 15 dB; speech
//! without clicks, its plosives and sibilants, comes through bit for bit.

#![cfg_attr(not(test), deny(clippy::indexing_slicing, clippy::unwrap_used, clippy::expect_used, clippy::panic))]

use crate::settings;

/// How often the model is fitted again, in blocks (milliseconds).
const UPDATE_BLOCKS: usize = 10;
/// The window the model is fitted to.
const WINDOW_MS: usize = 20;
/// How far back a click is compared, in blocks: a voice's period at 30 Hz, and
/// a block more.
const PAST_BLOCKS: usize = 34;
/// How far ahead, in blocks.
const AHEAD_BLOCKS: usize = 3;
/// The blocks the peaks are kept for (a power of two above the two).
const PEAK_RING: usize = 64;
/// The longest repair, in blocks.
const MAX_GAP_BLOCKS: usize = 4;
/// A residual below this is silence, never a click (-80 dBFS).
const FLOOR: f32 = 1e-4;
/// The pitches a voice's period is looked for in, and over how long.
const PITCH_MIN_HZ: usize = 60;
const PITCH_MAX_HZ: usize = 400;
const PITCH_WINDOW_MS: usize = 10;
/// How alike two periods must be (normalised correlation) to count as voiced.
const VOICED: f64 = 0.4;
/// The weight of the predictions past a gap in a voice.
const VOICED_RIGHT: f64 = 0.1;
/// How far a click's peak must stand out from the sound 2 to 3 ms later at any
/// strength (12 dB): a "t" or "k" bursts out and goes on.
const MIN_AHEAD_RATIO: f32 = 4.;

pub(crate) struct Declick {
    on: bool,
    /// How far a click's peak stands out from its neighbours' (a ratio).
    ratio: f32,
    /// Samples per block (a millisecond).
    block: usize,
    order: usize,
    /// How many samples before its peak's block a repair may start.
    before: u64,
    delay: usize,
    /// The input, and its residual, in rings of `mask + 1` samples.
    ring: Vec<f32>,
    residual: Vec<f32>,
    mask: usize,
    /// Samples taken in.
    written: u64,
    /// Each block's residual peak, by block number.
    peaks: [f32; PEAK_RING],
    /// The model (`a[0]` = 1), the one before it, and the block the newer one
    /// starts at.
    model: Vec<f64>,
    previous: Vec<f64>,
    model_from: u64,
    hann: Vec<f64>,
    /// The window's samples, windowed.
    segment: Vec<f64>,
    acf: Vec<f64>,
    scratch: Vec<f64>,
    /// The interpolation's work space, for the longest repair, and the
    /// excitation (the model's residual) before it, for the pitch.
    max_gap: usize,
    chol: Vec<f64>,
    rhs: Vec<f64>,
    known: Vec<f64>,
    excitation: Vec<f64>,
    /// The periods looked for, in samples, and the stride the search takes.
    lags: (usize, usize),
    stride: usize,
    pitch_window: usize,
    /// Blocks before it may repair.
    warm: usize,
    repairs: u64,
    /// The noise the gaps in hiss are filled with.
    seed: u32,
}

impl Declick {
    /// Samples per block at `rate`.
    fn block_at(rate: u32) -> usize {
        ((rate as usize + 500) / 1000).max(8)
    }

    fn order_at(rate: u32) -> usize {
        (rate as usize / 2000).clamp(8, 32)
    }

    /// How many samples before a click's peak block a repair may start.
    fn before_at(rate: u32) -> usize {
        Self::block_at(rate) / 6
    }

    /// The delay it adds at `rate`, in samples: the blocks it looks ahead, the
    /// block before a click and the block it is in, and the few samples before.
    pub(crate) fn latency(rate: u32) -> usize {
        (AHEAD_BLOCKS + 2) * Self::block_at(rate) + Self::before_at(rate)
    }

    pub(crate) fn new(rate: u32, s: &settings::Declick) -> Self {
        let block = Self::block_at(rate);
        let order = Self::order_at(rate);
        let delay = Self::latency(rate);
        let window = WINDOW_MS * block;
        let max_gap = MAX_GAP_BLOCKS * block;
        let lags = (rate as usize / PITCH_MAX_HZ, rate as usize / PITCH_MIN_HZ);
        let pitch_window = PITCH_WINDOW_MS * block;
        let history = pitch_window + lags.1 + order;
        let size = (window.max(delay + order).max(history + delay + max_gap) + block).next_power_of_two();
        let hann = (0..window).map(|i| 0.5 - 0.5 * (2. * std::f64::consts::PI * (i as f64 + 0.5) / window as f64).cos()).collect();
        let mut identity = vec![0.; order + 1];
        if let Some(a0) = identity.first_mut() {
            *a0 = 1.;
        }
        let mut d = Declick {
            on: false,
            ratio: 1.,
            block,
            order,
            before: Self::before_at(rate) as u64,
            delay,
            ring: vec![0.; size],
            residual: vec![0.; size],
            mask: size - 1,
            written: 0,
            peaks: [0.; PEAK_RING],
            model: identity.clone(),
            previous: identity,
            model_from: 0,
            hann,
            segment: vec![0.; window],
            acf: vec![0.; order + 1],
            scratch: vec![0.; 2 * (order + 1)],
            max_gap,
            chol: vec![0.; max_gap * (order + 1)],
            rhs: vec![0.; max_gap],
            known: vec![0.; max_gap + order],
            excitation: vec![0.; pitch_window + lags.1],
            lags,
            stride: (rate as usize / 48000).max(1),
            pitch_window,
            warm: 0,
            repairs: 0,
            seed: 0x2545_f491,
        };
        d.set(s);
        d
    }

    pub(crate) fn set(&mut self, s: &settings::Declick) {
        if s.on && !self.on {
            // Start listening afresh.
            self.peaks = [0.; PEAK_RING];
            self.model.fill(0.);
            if let Some(a0) = self.model.first_mut() {
                *a0 = 1.;
            }
            self.previous.copy_from_slice(&self.model);
            self.model_from = 0;
            self.warm = PAST_BLOCKS + AHEAD_BLOCKS + 3;
        }
        self.on = s.on;
        let strength = s.strength.clamp(0., 100.);
        self.ratio = 10f32.powf((20. - 0.12 * strength) / 20.);
    }

    /// Clicks repaired so far.
    #[cfg(test)]
    pub(crate) fn repairs(&self) -> u64 {
        self.repairs
    }

    #[inline]
    fn at(&self, n: u64) -> f32 {
        self.ring.get(n as usize & self.mask).copied().unwrap_or(0.)
    }

    pub(crate) fn process(&mut self, chunk: &mut [f32]) {
        for x in chunk.iter_mut() {
            let n = self.written;
            let i = n as usize & self.mask;
            if let Some(slot) = self.ring.get_mut(i) {
                *slot = *x;
            }
            if self.on {
                let mut e = 0f64;
                for (k, &a) in self.model.iter().enumerate() {
                    if k as u64 > n {
                        break;
                    }
                    e += a * self.at(n - k as u64) as f64;
                }
                if let Some(slot) = self.residual.get_mut(i) {
                    *slot = e as f32;
                }
            }
            self.written = n + 1;
            if self.on && self.written.is_multiple_of(self.block as u64) {
                self.block_done();
            }
            *x = if n >= self.delay as u64 { self.at(n - self.delay as u64) } else { 0. };
        }
    }

    fn peak_of(&self, block: u64) -> f32 {
        self.peaks.get(block as usize % PEAK_RING).copied().unwrap_or(0.)
    }

    /// The residual's peak in `block` through the model before the newest.
    fn peak_through_previous(&self, block: u64) -> f32 {
        let b = self.block as u64;
        let mut peak = 0f64;
        for n in block * b..(block + 1) * b {
            let e: f64 = self.previous.iter().enumerate().map(|(k, &a)| a * self.at(n - k as u64) as f64).sum();
            peak = peak.max(e.abs());
        }
        peak as f32
    }

    fn block_done(&mut self) {
        let b = self.block as u64;
        let c = self.written / b - 1;
        let mut peak = 0f32;
        for n in c * b..(c + 1) * b {
            peak = peak.max(self.residual.get(n as usize & self.mask).copied().unwrap_or(0.).abs());
        }
        if let Some(p) = self.peaks.get_mut(c as usize % PEAK_RING) {
            *p = peak;
        }
        if (c + 1).is_multiple_of(UPDATE_BLOCKS as u64) {
            self.fit();
            self.model_from = c + 1;
        }
        if self.warm > 0 {
            self.warm -= 1;
            return;
        }
        let Some(j) = c.checked_sub(AHEAD_BLOCKS as u64) else { return };
        if j < PAST_BLOCKS as u64 {
            return;
        }
        let pk = self.peak_of(j);
        let past = (j - PAST_BLOCKS as u64..=j - 2).map(|k| self.peak_of(k)).fold(0f32, f32::max);
        let mut ahead = (j + 2..=j + AHEAD_BLOCKS as u64).map(|k| self.peak_of(k)).fold(f32::INFINITY, f32::min);
        let stands_out = |ahead: f32| pk > self.ratio * past.max(FLOOR) && pk > self.ratio.max(MIN_AHEAD_RATIO) * ahead.max(FLOOR);
        if !stands_out(ahead) || pk < self.peak_of(j - 1) || pk < self.peak_of(j + 1) {
            return;
        }
        if self.model_from > j && self.model_from <= j + AHEAD_BLOCKS as u64 {
            // The blocks ahead had a newer model than this one, which may predict
            // what this one's couldn't (a vowel that has just begun): compare them
            // through this block's model.
            ahead = (j + 2..=j + AHEAD_BLOCKS as u64).map(|k| self.peak_through_previous(k)).fold(f32::INFINITY, f32::min);
        }
        if !stands_out(ahead) {
            return;
        }
        let reference = past.max(ahead).max(FLOOR);
        // The click: from where the residual first stands out by half as much
        // (in dB), to where its ringing has fallen back to the neighbours' level
        // (left in the samples after the gap, the interpolation would carry it
        // in), and a quarter of a block more; the samples after that and the
        // model's order must have come in.
        let edge = self.ratio.sqrt() * reference;
        let residual = |n: u64| self.residual.get(n as usize & self.mask).copied().unwrap_or(0.).abs();
        let Some(first) = ((j - 1) * b..(j + 2) * b).find(|&n| residual(n) > edge) else { return };
        let after = b / 4;
        let limit = self.written - self.order as u64 - after;
        let last = (first..limit).rev().find(|&n| residual(n) > reference).unwrap_or(first);
        let start = first.saturating_sub(self.before);
        let end = last + 1 + after;
        if end - start > self.max_gap as u64 {
            return;
        }
        // The model fitted before the click came in.
        let use_previous = self.model_from * b > start;
        if self.interpolate(start, (end - start) as usize, use_previous) {
            self.repairs += 1;
            // The click no longer counts as the neighbours' level.
            for k in j - 1..=j + 1 {
                if let Some(p) = self.peaks.get_mut(k as usize % PEAK_RING) {
                    *p = p.min(reference);
                }
            }
        }
    }

    /// Fits the model to the last [`WINDOW_MS`].
    fn fit(&mut self) {
        let window = self.hann.len() as u64;
        let Some(start) = self.written.checked_sub(window) else { return };
        let Declick { ring, mask, segment, hann, acf, .. } = self;
        for (i, (s, &w)) in segment.iter_mut().zip(hann.iter()).enumerate() {
            *s = w * ring.get((start + i as u64) as usize & *mask).copied().unwrap_or(0.) as f64;
        }
        for (lag, r) in acf.iter_mut().enumerate() {
            let (Some(head), Some(tail)) = (segment.get(lag..), segment.get(..segment.len().saturating_sub(lag))) else { continue };
            *r = head.iter().zip(tail).map(|(x, y)| x * y).sum();
        }
        std::mem::swap(&mut self.previous, &mut self.model);
        if !levinson(&mut self.acf, &mut self.model, &mut self.scratch) {
            self.model.fill(0.);
            if let Some(a0) = self.model.first_mut() {
                *a0 = 1.;
            }
        }
    }

    /// Replaces `len` samples from `start` by the least-squares interpolation
    /// from the `order` samples on each side; false if it couldn't.
    ///
    /// The model's excitation in the gap is taken to be what it was a whole
    /// number of periods earlier, scaled to the last period's energy, where the
    /// sound before is voiced (the long-term predictor), and noise at the
    /// excitation's level where it isn't. Only the predictions the gap touches
    /// are minimised (in a voice those past it count less), so nothing after the
    /// gap's last `order` samples is needed; the period used is at least that
    /// long, which keeps the system banded.
    fn interpolate(&mut self, start: u64, len: usize, use_previous: bool) -> bool {
        let p = self.order;
        let (lag, beta, level) = self.pitch(start, len, use_previous);
        let Declick { ring, mask, model, previous, chol, rhs, known, scratch, excitation, seed, .. } = self;
        let a: &[f64] = if use_previous { previous.as_slice() } else { model.as_slice() };
        let at = |n: u64| ring.get(n as usize & *mask).copied().unwrap_or(0.) as f64;
        let end = start + len as u64;
        if start < p as u64 || len == 0 || chol.len() < len * (p + 1) {
            return false;
        }
        // The excitation before the gap, by its distance back from `start`.
        let back = excitation.len();
        let before = |d: usize| if d >= 1 && d <= back { excitation.get(back - d).copied().unwrap_or(0.) } else { 0. };
        // The autocorrelation of the coefficients: the system's bands.
        let Some(bands) = scratch.get_mut(..=p) else { return false };
        for (d, c) in bands.iter_mut().enumerate() {
            *c = (0..=p - d).map(|k| a.get(k).copied().unwrap_or(0.) * a.get(k + d).copied().unwrap_or(0.)).sum();
        }
        // The known samples' part of each prediction error that the gap touches,
        // less the excitation expected there.
        for (r, slot) in known.iter_mut().take(len + p).enumerate() {
            let n = start + r as u64;
            let mut e = 0f64;
            for (l, &al) in a.iter().enumerate() {
                let m = n - l as u64;
                if m < start || m >= end {
                    e += al * at(m);
                }
            }
            if beta > 0. {
                e -= beta * before(lag - r);
            } else if r < len {
                // White noise at the excitation's level: hiss or background
                // noise goes on through the gap instead of dropping out.
                *seed ^= *seed << 13;
                *seed ^= *seed >> 17;
                *seed ^= *seed << 5;
                e -= level * (f64::from(*seed) / f64::from(u32::MAX) * 2. - 1.) * 3f64.sqrt();
            }
            *slot = e;
        }
        // In a voice, the predictions past the gap count a hundredth as much: the
        // click's ringing is still in the samples there, and the inverse filter
        // would amplify it into the gap; the pitch carries the gap instead.
        let right = if beta > 0. { VOICED_RIGHT * VOICED_RIGHT } else { 1. };
        let weight = |r: usize| if r < len { 1. } else { right };
        for (i, b) in rhs.iter_mut().take(len).enumerate() {
            *b = -(0..=p).map(|k| weight(i + k) * a.get(k).copied().unwrap_or(0.) * known.get(i + k).copied().unwrap_or(0.)).sum::<f64>();
        }
        // Banded Cholesky: row i keeps columns i - p ..= i at offsets 0 ..= p.
        let w = p + 1;
        let cell = |i: usize, j: usize| i * w + (j + p - i);
        for i in 0..len {
            for j in i.saturating_sub(p)..=i {
                let mut sum = bands.get(i - j).copied().unwrap_or(0.);
                for r in i.max(len)..=j + p {
                    sum -= (1. - weight(r)) * a.get(r - i).copied().unwrap_or(0.) * a.get(r - j).copied().unwrap_or(0.);
                }
                for k in i.saturating_sub(p).max(j.saturating_sub(p))..j {
                    sum -= chol.get(cell(i, k)).copied().unwrap_or(0.) * chol.get(cell(j, k)).copied().unwrap_or(0.);
                }
                let v = if i == j {
                    if sum <= 0. || !sum.is_finite() {
                        return false;
                    }
                    sum.sqrt()
                } else {
                    sum / chol.get(cell(j, j)).copied().unwrap_or(1.)
                };
                if let Some(c) = chol.get_mut(cell(i, j)) {
                    *c = v;
                }
            }
        }
        // Forward, then back, in `rhs`.
        for i in 0..len {
            let mut sum = rhs.get(i).copied().unwrap_or(0.);
            for k in i.saturating_sub(p)..i {
                sum -= chol.get(cell(i, k)).copied().unwrap_or(0.) * rhs.get(k).copied().unwrap_or(0.);
            }
            if let Some(y) = rhs.get_mut(i) {
                *y = sum / chol.get(cell(i, i)).copied().unwrap_or(1.);
            }
        }
        for i in (0..len).rev() {
            let mut sum = rhs.get(i).copied().unwrap_or(0.);
            for k in i + 1..(i + p + 1).min(len) {
                sum -= chol.get(cell(k, i)).copied().unwrap_or(0.) * rhs.get(k).copied().unwrap_or(0.);
            }
            if let Some(x) = rhs.get_mut(i) {
                *x = sum / chol.get(cell(i, i)).copied().unwrap_or(1.);
            }
        }
        if rhs.iter().take(len).any(|x| !x.is_finite()) {
            return false;
        }
        for (i, &x) in rhs.iter().take(len).enumerate() {
            if let Some(slot) = ring.get_mut((start + i as u64) as usize & *mask) {
                *slot = x as f32;
            }
        }
        true
    }
}

impl Declick {
    /// The period (a lag at least `len + order` long) and the gain to predict the
    /// excitation in a gap at `start` from, or a gain of 0 where the sound
    /// before isn't voiced, and the excitation's RMS level before the gap.
    /// Leaves the excitation before the gap in `self.excitation`.
    ///
    /// The voice's period is where the waveform before the gap best matches
    /// itself a period earlier ([`VOICED`] or better); the lag is then the whole
    /// number of periods that clears the gap, moved by up to 3 % to where the
    /// excitation of the last period best matches its own, since the pitch
    /// glides.
    fn pitch(&mut self, start: u64, len: usize, use_previous: bool) -> (usize, f64, f64) {
        let p = self.order;
        let Declick { ring, mask, model, previous, excitation, lags, stride, pitch_window, .. } = self;
        let a: &[f64] = if use_previous { previous.as_slice() } else { model.as_slice() };
        let back = excitation.len() as u64;
        if start < back + p as u64 {
            return (0, 0., 0.);
        }
        let x = |n: u64| ring.get(n as usize & *mask).copied().unwrap_or(0.) as f64;
        let w = *pitch_window as u64;
        let (lo, hi) = *lags;
        let s = *stride;
        // The excitation before the gap, and its level.
        for (i, u) in excitation.iter_mut().enumerate() {
            let n = start - back + i as u64;
            *u = a.iter().enumerate().map(|(k, &ak)| ak * x(n - k as u64)).sum();
        }
        let total = excitation.len();
        let level = {
            let tail = excitation.get(total.saturating_sub(w as usize)..).unwrap_or(&[]);
            (tail.iter().map(|u| u * u).sum::<f64>() / tail.len().max(1) as f64).sqrt()
        };
        // The period, from the waveform.
        let energy: f64 = (start - w..start).step_by(s).map(|n| x(n) * x(n)).sum();
        if energy <= 0. {
            return (0, 0., level);
        }
        let match_at = |lag: u64| {
            let (mut xy, mut yy) = (0., 0.);
            for n in (start - w..start).step_by(s) {
                let y = x(n - lag);
                xy += x(n) * y;
                yy += y * y;
            }
            if xy > 0. && yy > 0. { xy / (energy * yy).sqrt() } else { 0. }
        };
        let (mut period, mut score) = (0usize, 0f64);
        for lag in (lo..=hi).step_by(s) {
            let sc = match_at(lag as u64);
            if sc > score {
                period = lag;
                score = sc;
            }
        }
        for lag in period.saturating_sub(s)..=(period + s).min(hi) {
            let sc = match_at(lag as u64);
            if sc > score {
                period = lag;
                score = sc;
            }
        }
        if period == 0 || score < VOICED {
            return (0, 0., level);
        }
        let periods = (len + p).div_ceil(period);
        let around = periods * period;
        let slack = (around / 33).max(2);
        let last = period.min(total);
        let Some(recent) = excitation.get(total - last..) else { return (0, 0., level) };
        let (mut lag, mut best, mut gain) = (0usize, 0f64, 0f64);
        for l in around.saturating_sub(slack)..=around + slack {
            if l + last > total {
                break;
            }
            let Some(old) = excitation.get(total - last - l..total - l) else { continue };
            let (mut xy, mut yy, mut xx) = (0., 0., 0.);
            for (u, v) in recent.iter().zip(old) {
                xy += u * v;
                yy += v * v;
                xx += u * u;
            }
            let sc = if xy > 0. && yy > 0. && xx > 0. { xy / (xx * yy).sqrt() } else { 0. };
            if sc > best {
                best = sc;
                lag = l;
                gain = (xx / yy).sqrt();
            }
        }
        if lag == 0 {
            return (0, 0., level);
        }
        (lag, gain.clamp(0., 1.), level)
    }
}

/// The Levinson-Durbin recursion: the prediction-error filter (`a[0]` = 1) from
/// the autocorrelation `r`, which it may change (a little white noise is added
/// so the recursion stays stable). False for silence or a failure.
fn levinson(r: &mut [f64], a: &mut [f64], scratch: &mut [f64]) -> bool {
    let p = a.len().saturating_sub(1);
    let Some(r0) = r.first_mut() else { return false };
    if *r0 < 1e-12 {
        return false;
    }
    *r0 *= 1. + 1e-5;
    let mut err = *r0;
    a.fill(0.);
    if let Some(a0) = a.first_mut() {
        *a0 = 1.;
    }
    let Some(prev) = scratch.get_mut(..=p) else { return false };
    for i in 1..=p {
        let mut acc = r.get(i).copied().unwrap_or(0.);
        for j in 1..i {
            acc += a.get(j).copied().unwrap_or(0.) * r.get(i - j).copied().unwrap_or(0.);
        }
        let k = -acc / err;
        if !k.is_finite() || k.abs() >= 1. {
            return false;
        }
        prev.copy_from_slice(a);
        for j in 1..i {
            if let Some(aj) = a.get_mut(j) {
                *aj = prev.get(j).copied().unwrap_or(0.) + k * prev.get(i - j).copied().unwrap_or(0.);
            }
        }
        if let Some(ai) = a.get_mut(i) {
            *ai = k;
        }
        err *= 1. - k * k;
        if err <= 0. {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests;
