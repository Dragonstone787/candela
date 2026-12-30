//! An output's limiter: never lets a sample above its ceiling, and adds no delay
//! (a microphone's limiter looks 1 ms ahead; an output's sound is already late
//! enough by the time it plays). Without looking ahead, the gain has to drop at
//! once: on the sample that would go over, it becomes exactly what brings that
//! sample to the ceiling, so the sound doesn't jump (the first rise of a peak is
//! rounded off at the ceiling), then it holds for 20 ms, which covers a whole
//! cycle of the lowest notes so the next peak finds the gain already down, and
//! comes back up over 100 ms. Linked: one gain for every channel of a frame, from
//! the loudest.

#![cfg_attr(not(test), deny(clippy::indexing_slicing, clippy::unwrap_used, clippy::expect_used, clippy::panic))]

use super::{FADE_MS, Ramp, Switch, db_to_gain, peak, samples};
use crate::settings;

/// How long the gain stays down after a peak.
const HOLD_MS: f32 = 20.;
/// How fast it comes back after that.
const RELEASE_MS: f64 = 100.;

pub(crate) struct PeakLimiter {
    switch: Switch,
    ceiling: Ramp,
    /// The gain now, 1 or less.
    gain: f64,
    hold: u32,
    held: u32,
    release: f64,
}

impl PeakLimiter {
    pub(crate) fn new(rate: u32, s: &settings::Limiter) -> Self {
        let mut l = PeakLimiter {
            switch: Switch::new(rate, s.on),
            ceiling: Ramp::new(1., samples(rate, FADE_MS)),
            gain: 1.,
            hold: samples(rate, HOLD_MS),
            held: 0,
            release: (-1. / (rate as f64 * RELEASE_MS / 1000.)).exp(),
        };
        l.set(s, true);
        l
    }

    pub(crate) fn set(&mut self, s: &settings::Limiter, snap: bool) {
        if self.switch.set(s.on, snap) {
            self.gain = 1.;
            self.held = 0;
        }
        let c = db_to_gain(s.ceiling_db.min(0.));
        if snap {
            self.ceiling.snap(c);
        } else {
            self.ceiling.set(c);
        }
    }

    /// The gain for a frame whose loudest sample is `a`, under ceiling `c`.
    #[inline]
    fn gain(&mut self, a: f32, c: f32) -> f32 {
        let need = if a > c { (c / a) as f64 } else { 1. };
        if need < self.gain {
            self.gain = need;
            self.held = self.hold;
        } else if self.held > 0 {
            self.held -= 1;
        } else {
            self.gain = need.min(1. - (1. - self.gain) * self.release);
        }
        self.gain as f32
    }

    /// Interleaved frames of `channels` channels, in place.
    pub(crate) fn process(&mut self, chunk: &mut [f32], channels: usize) {
        if self.switch.is_off() {
            return;
        }
        for frame in chunk.chunks_exact_mut(channels.max(1)) {
            let c = self.ceiling.next();
            let g = self.gain(peak(frame), c);
            if self.switch.is_on() {
                // The clamp only catches rounding.
                frame.iter_mut().for_each(|x| *x = (*x * g).clamp(-c, c));
            } else {
                let wet = self.switch.next();
                for x in frame.iter_mut() {
                    let y = (*x * g).clamp(-c, c);
                    *x += wet * (y - *x);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(n: usize, hz: f32, amp: f32, channels: usize) -> Vec<f32> {
        (0..n * channels).map(|i| ((i / channels) as f32 * std::f32::consts::TAU * hz / 48000.).sin() * amp * if i % channels == 1 { 0.5 } else { 1. }).collect()
    }

    #[test]
    fn nothing_goes_over_the_ceiling_and_nothing_is_late() {
        let s = settings::Limiter { on: true, ceiling_db: -6. };
        let c = db_to_gain(-6.);
        for channels in [1, 2, 8] {
            let mut l = PeakLimiter::new(48000, &s);
            let mut x = tone(48000, 60., 1.5, channels);
            for chunk in x.chunks_mut(32 * channels) {
                l.process(chunk, channels);
            }
            assert!(x.iter().all(|v| v.abs() <= c), "{channels}");
            // After the first peak the gain holds: the 60 Hz tone comes out clean,
            // at the ceiling, every channel by the same gain (the second at half).
            let tail = &x[24000 * channels..];
            let top = tail.iter().step_by(channels).fold(0f32, |m, v| m.max(v.abs()));
            assert!((top - c).abs() < 0.01, "{top}");
            if channels > 1 {
                let half = tail.iter().skip(1).step_by(channels).fold(0f32, |m, v| m.max(v.abs()));
                assert!((half / top - 0.5).abs() < 1e-3, "{half} {top}");
            }
        }
        // Below the ceiling: untouched, sample for sample (no delay).
        let mut l = PeakLimiter::new(48000, &s);
        let quiet = tone(4800, 440., 0.3, 1);
        let mut x = quiet.clone();
        l.process(&mut x, 1);
        assert_eq!(x, quiet);
    }

    #[test]
    fn the_gain_holds_then_comes_back() {
        let s = settings::Limiter { on: true, ceiling_db: 0. };
        let mut l = PeakLimiter::new(48000, &s);
        let mut x = vec![2.0f32];
        l.process(&mut x, 1);
        assert_eq!(x[0], 1.);
        assert_eq!(l.gain, 0.5);
        let mut quiet = vec![0.1f32; 959];
        l.process(&mut quiet, 1);
        assert_eq!(l.gain, 0.5, "held 20 ms");
        let mut quiet = vec![0.1f32; 4800];
        l.process(&mut quiet, 1);
        // 100 ms after the hold: 37 % of the way down is left.
        assert!(((1. - l.gain) / 0.5 - 0.368).abs() < 0.01, "{}", l.gain);
    }
}
