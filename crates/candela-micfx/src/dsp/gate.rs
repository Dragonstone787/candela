//! Stage 5: the noise gate. It listens to a key, the sound before noise removal,
//! [`LOOKAHEAD_MS`] ahead of the sound it turns down: the noise stage's own delay
//! gives that lead at 48 kHz (the key is delayed by what is left over), and where
//! it gives less the gate delays the sound itself by the rest. So the gate is
//! open before a word starts.
//!
//! What opens it ([`GateMode`]):
//!
//! - **Voice**: the sound stands out from the background noise, in the voice's
//!   band (below 3 kHz) or the band of its hiss and sibilants (above), by
//!   [`MARGIN_DB`], for [`CONFIRM_MS`] in a row, and its peak is above the
//!   threshold. (A click rings on in the bands' 5 ms average long enough to
//!   open it in a quiet room; the click stage before takes clicks out.) The background noise in each band is
//!   the lowest the band's level has been in the last 1.6 s (minimum tracking:
//!   G. Doblinger, "Computationally efficient speech enhancement by spectral
//!   minima tracking in subbands", Eurospeech 1995, and R. Martin, "Noise power
//!   spectral density estimation based on optimal smoothing and minimum
//!   statistics", IEEE Transactions on Speech and Audio Processing 9(5), 2001,
//!   whose search over sub-windows this follows, without its optimal smoothing
//!   and bias correction: the margin covers them).
//! - **Level**: the sound's peak (falling 10 ms a time constant) is above the
//!   threshold.
//!
//! Once open it stays open while the sound keeps standing out a little less
//! ([`STAY_DB`] less, or 4 dB below the threshold), then for the hold time after
//! the sound it turns down has stopped, then closes over the release time, down
//! by the range. Opening and closing move the gain in a straight line in dB.

#![cfg_attr(not(test), deny(clippy::indexing_slicing, clippy::unwrap_used, clippy::expect_used, clippy::panic))]

use super::{CHUNK, Delay, Switch, db_to_gain, flush32, samples};
use crate::settings::{self, GateMode};

/// How far ahead of the sound the gate listens.
pub(crate) const LOOKAHEAD_MS: f32 = 30.;
/// How long a voice must stand out before the gate opens.
const CONFIRM_MS: f32 = 10.;
/// How far a voice stands out from the background noise.
const MARGIN_DB: f32 = 9.;
/// How much less it must stand out to keep the gate open.
const STAY_DB: f32 = 3.;
/// How far below the threshold the peak must fall before the gate may close.
const HYSTERESIS_DB: f32 = 4.;
/// How fast the peak follower falls between peaks.
const LEVEL_FALL_MS: f32 = 10.;
/// The bands' level is the average over this long.
const SMOOTH_MS: f32 = 5.;
/// The background noise is the lowest level in [`FLOOR_SPANS`] spans of this.
const FLOOR_SPAN_MS: f32 = 200.;
const FLOOR_SPANS: usize = 8;
/// Where the voice's band and the hiss band meet.
const SPLIT_HZ: f32 = 3000.;
/// The most chunks the average spans (5 ms at 192 kHz is 30).
const MAX_SMOOTH: usize = 64;

/// A second-order filter (transposed direct form II).
struct Biquad {
    b: [f32; 3],
    a: [f32; 2],
    z: [f32; 2],
}

impl Biquad {
    /// A Butterworth low-pass (`high` false) or high-pass at `hz` (R. Bristow-Johnson's
    /// cookbook formulas).
    fn new(rate: u32, hz: f32, high: bool) -> Self {
        let w = std::f32::consts::TAU * hz.min(rate as f32 * 0.45) / rate as f32;
        let (sin, cos) = w.sin_cos();
        let alpha = sin / (2. * std::f32::consts::FRAC_1_SQRT_2);
        let a0 = 1. + alpha;
        let (b0, b1) = if high { ((1. + cos) / 2., -(1. + cos)) } else { ((1. - cos) / 2., 1. - cos) };
        Biquad { b: [b0 / a0, b1 / a0, b0 / a0], a: [-2. * cos / a0, (1. - alpha) / a0], z: [0.; 2] }
    }

    #[inline]
    fn run(&mut self, x: f32) -> f32 {
        let [b0, b1, b2] = self.b;
        let [a1, a2] = self.a;
        let y = b0 * x + self.z[0];
        self.z[0] = b1 * x - a1 * y + self.z[1];
        self.z[1] = b2 * x - a2 * y;
        y
    }

    fn flush(&mut self) {
        self.z = self.z.map(flush32);
    }
}

/// One band of the key: its level, and the background noise under it.
struct Band {
    filter: Biquad,
    /// This chunk's energy so far.
    sum: f32,
    /// The last chunks' mean squares, for the average.
    recent: [f32; MAX_SMOOTH],
    smooth: usize,
    pos: usize,
    /// The lowest level (dB) in each of the last spans, and in this one.
    floors: [f32; FLOOR_SPANS],
    span_min: f32,
    span_len: u32,
    span_left: u32,
    slot: usize,
}

impl Band {
    fn new(rate: u32, high: bool) -> Self {
        let chunk_ms = CHUNK as f32 * 1000. / rate as f32;
        let span_len = ((FLOOR_SPAN_MS / chunk_ms).round() as u32).max(1);
        Band {
            filter: Biquad::new(rate, SPLIT_HZ, high),
            sum: 0.,
            recent: [0.; MAX_SMOOTH],
            smooth: ((SMOOTH_MS / chunk_ms).round() as usize).clamp(1, MAX_SMOOTH),
            pos: 0,
            floors: [f32::INFINITY; FLOOR_SPANS],
            span_min: f32::INFINITY,
            span_len,
            span_left: span_len,
            slot: 0,
        }
    }

    fn reset(&mut self) {
        self.filter.z = [0.; 2];
        self.sum = 0.;
        self.recent = [0.; MAX_SMOOTH];
        self.floors = [f32::INFINITY; FLOOR_SPANS];
        self.span_min = f32::INFINITY;
        self.span_left = self.span_len;
    }

    #[inline]
    fn push(&mut self, x: f32) {
        let y = self.filter.run(x);
        self.sum += y * y;
    }

    /// At the end of a chunk of `n` samples: by how much (dB) the band's level
    /// stands out from the background noise.
    fn chunk(&mut self, n: usize) -> f32 {
        if let Some(r) = self.recent.get_mut(self.pos) {
            *r = self.sum / n.max(1) as f32;
        }
        self.sum = 0.;
        self.pos = (self.pos + 1) % self.smooth;
        let mean = self.recent.iter().take(self.smooth).sum::<f32>() / self.smooth as f32;
        let db = 10. * (mean + 1e-20).log10();
        self.span_min = self.span_min.min(db);
        self.span_left -= 1;
        if self.span_left == 0 {
            if let Some(f) = self.floors.get_mut(self.slot) {
                *f = self.span_min;
            }
            self.slot = (self.slot + 1) % FLOOR_SPANS;
            self.span_min = f32::INFINITY;
            self.span_left = self.span_len;
        }
        let floor = self.floors.iter().fold(self.span_min, |m, &f| m.min(f));
        self.filter.flush();
        db - floor
    }
}

pub(crate) struct Gate {
    rate: u32,
    switch: Switch,
    mode: GateMode,
    /// The key's delay (the lead the noise stage gives beyond the lookahead) and
    /// the sound's (the lookahead it doesn't give).
    key_delay: Delay,
    audio_delay: Delay,
    lookahead: u32,
    /// The peak follower: the peak, falling by `fall` each sample.
    level: f32,
    fall: f32,
    open_at: f32,
    close_at: f32,
    low: Band,
    high: Band,
    /// Samples in this chunk so far.
    phase: usize,
    confirm: u32,
    /// How long the voice has stood out, in samples.
    standing: u32,
    hold: u32,
    held: u32,
    open: bool,
    /// The gain in dB at the end of this chunk, how far it closes, and how fast
    /// it moves, in dB a sample.
    db: f32,
    range: f32,
    attack: f32,
    release: f32,
    /// The gain now, where it is going by the end of this chunk, and its step a
    /// sample.
    gain: f32,
    to: f32,
    step: f32,
}

impl Gate {
    /// The delay the gate adds at `rate` when the key leads the sound by `lead`
    /// samples (the noise stage's delay).
    pub(crate) fn latency(rate: u32, lead: usize) -> usize {
        (samples(rate, LOOKAHEAD_MS) as usize).saturating_sub(lead)
    }

    pub(crate) fn new(rate: u32, s: &settings::Gate, lead: usize) -> Self {
        let lookahead = samples(rate, LOOKAHEAD_MS);
        let mut g = Gate {
            rate,
            switch: Switch::new(rate, s.on),
            mode: s.mode,
            key_delay: Delay::new(lead.saturating_sub(lookahead as usize)),
            audio_delay: Delay::new(Self::latency(rate, lead)),
            lookahead,
            level: 0.,
            fall: (-1. / (rate as f32 * LEVEL_FALL_MS / 1000.)).exp(),
            open_at: 1.,
            close_at: 1.,
            low: Band::new(rate, false),
            high: Band::new(rate, true),
            phase: 0,
            confirm: samples(rate, CONFIRM_MS),
            standing: 0,
            hold: 0,
            held: 0,
            open: true,
            db: 0.,
            range: 0.,
            attack: 1.,
            release: 1.,
            gain: 1.,
            to: 1.,
            step: 0.,
        };
        g.set(s, true);
        g
    }

    pub(crate) fn set(&mut self, s: &settings::Gate, snap: bool) {
        self.mode = s.mode;
        self.open_at = db_to_gain(s.threshold_db);
        self.close_at = db_to_gain(s.threshold_db - HYSTERESIS_DB);
        // Held from the key's end: the sound ends the lookahead later.
        self.hold = samples(self.rate, s.hold_ms.max(0.)) + self.lookahead;
        self.range = s.range_db.max(0.);
        // Over the attack (release) time the gain crosses the whole range (a
        // decibel at least, so a range of 0 still lets it come back).
        let span = self.range.max(1.);
        self.attack = span / samples(self.rate, s.attack_ms) as f32;
        self.release = span / samples(self.rate, s.release_ms) as f32;
        if self.switch.set(s.on, snap) {
            // From fully off: start open, as the sound was heard, and listen afresh.
            self.level = 0.;
            self.low.reset();
            self.high.reset();
            self.standing = 0;
            self.db = 0.;
            self.to = 1.;
            self.gain = 1.;
            self.step = 0.;
            self.open = true;
            self.held = self.hold;
        }
        if snap || self.switch.is_off() {
            self.db = self.db.max(-self.range);
            self.to = db_to_gain(self.db);
            self.gain = self.to;
            self.step = 0.;
        }
    }

    /// Turns down `chunk` (at most a [`CHUNK`], within one) by what `key` (as
    /// long) says.
    pub(crate) fn process(&mut self, chunk: &mut [f32], key: &[f32]) {
        if self.switch.is_off() {
            for (x, &k) in chunk.iter_mut().zip(key) {
                self.key_delay.push(k);
                *x = self.audio_delay.push(*x);
            }
            return;
        }
        let fading = !self.switch.is_on();
        for (x, &k) in chunk.iter_mut().zip(key) {
            let k = self.key_delay.push(k);
            let a = k.abs();
            self.level = if a > self.level { a } else { self.level * self.fall };
            self.low.push(k);
            self.high.push(k);
            self.phase += 1;
            self.gain += self.step;
            let dry = self.audio_delay.push(*x);
            let wet = dry * self.gain;
            *x = if fading { dry + self.switch.next() * (wet - dry) } else { wet };
        }
    }

    /// At the end of each [`CHUNK`]: decides whether the gate is open and where
    /// the gain goes over the next chunk.
    pub(crate) fn tick(&mut self) {
        self.level = flush32(self.level);
        if self.switch.is_off() {
            self.phase = 0;
            return;
        }
        let n = std::mem::take(&mut self.phase).max(1);
        let low = self.low.chunk(n);
        let high = self.high.chunk(n);
        let loud = self.level >= if self.open { self.close_at } else { self.open_at };
        let active = match self.mode {
            GateMode::Level => loud,
            GateMode::Voice => {
                let margin = if self.open { MARGIN_DB - STAY_DB } else { MARGIN_DB };
                if loud && (low > margin || high > margin) {
                    self.standing = self.standing.saturating_add(n as u32);
                } else {
                    self.standing = 0;
                }
                self.standing > 0 && (self.open || self.standing >= self.confirm)
            }
        };
        if active {
            self.open = true;
            self.held = self.hold;
        } else if self.held > n as u32 {
            self.held -= n as u32;
        } else {
            self.held = 0;
            self.open = false;
        }
        let target = if self.open { 0. } else { -self.range };
        self.db = if self.db < target { (self.db + self.attack * n as f32).min(target) } else { (self.db - self.release * n as f32).max(target) };
        // Exactly where the last chunk was going, then on to the next.
        self.gain = self.to;
        self.to = db_to_gain(self.db);
        self.step = (self.to - self.gain) / CHUNK as f32;
    }
}

#[cfg(test)]
mod tests;
