//! Stage 8, the last: the limiter, which never lets a sample above its ceiling.
//! It looks one millisecond ahead (the sound is delayed that much): the gain each
//! sample needs, `ceiling / |x|`, goes through a minimum over the window, a
//! release, and an average over the window, and the delayed sample is multiplied
//! by it. Every value the average takes is at most the gain the delayed sample
//! needs, so the result stays under the ceiling without clipping; a last clamp
//! covers rounding. Nothing comes after it, so whatever the gains and the
//! compressor's make-up do before, nothing leaves the chain above the ceiling.
//! Switched off it keeps running with the ceiling at full scale (0 dBFS), where
//! it leaves alone anything a microphone can send and still stops a boost from
//! clipping; the ceiling moves between the two over [`FADE_MS`].

#![cfg_attr(not(test), deny(clippy::indexing_slicing, clippy::unwrap_used, clippy::expect_used, clippy::panic))]

use super::{Delay, FADE_MS, Ramp, db_to_gain, samples};
use crate::settings;

/// How far it looks ahead.
const LOOKAHEAD_MS: f32 = 1.;
/// How fast the gain comes back after a peak.
const RELEASE_MS: f32 = 60.;

pub(crate) struct Limiter {
    /// The window, in samples.
    window: usize,
    delay: Delay,
    /// Each delayed sample's ceiling, for the last clamp.
    ceilings: Delay,
    ceiling: Ramp,
    /// The sliding minimum: a queue of (gain, sample number), rising from front
    /// to back, in a ring of `window` slots.
    queue: Vec<(f32, u64)>,
    front: usize,
    len: usize,
    n: u64,
    release: f64,
    /// The gain after the release.
    released: f64,
    /// The last `window` released gains, for the average.
    ring: Vec<f64>,
    pos: usize,
    sum: f64,
}

impl Limiter {
    /// The delay it adds, in samples, at `rate`.
    pub(crate) fn latency(rate: u32) -> usize {
        Self::window(rate) - 1
    }

    fn window(rate: u32) -> usize {
        (samples(rate, LOOKAHEAD_MS) as usize).max(16)
    }

    pub(crate) fn new(rate: u32, s: &settings::Limiter) -> Self {
        let window = Self::window(rate);
        let mut l = Limiter {
            window,
            delay: Delay::new(window - 1),
            ceilings: Delay::new(window - 1),
            ceiling: Ramp::new(1., samples(rate, FADE_MS)),
            queue: vec![(1., 0); window],
            front: 0,
            len: 0,
            n: 0,
            release: (-1. / (rate as f64 * RELEASE_MS as f64 / 1000.)).exp(),
            released: 1.,
            ring: vec![1.; window],
            pos: 0,
            sum: window as f64,
        };
        l.set(s, true);
        l
    }

    pub(crate) fn set(&mut self, s: &settings::Limiter, snap: bool) {
        let c = if s.on { db_to_gain(s.ceiling_db.min(0.)) } else { 1. };
        if snap {
            self.ceiling.snap(c);
        } else {
            self.ceiling.set(c);
        }
    }

    /// The gain for the sample `window - 1` before the one just pushed.
    #[inline]
    fn gain(&mut self, need: f32) -> f64 {
        let w = self.window;
        // The sliding minimum: drop the front once it has left the window, then
        // the gains behind that are larger than this one, and add it.
        while self.len > 0 {
            match self.queue.get(self.front) {
                Some(&(_, at)) if at + (w as u64) <= self.n => {
                    self.front = (self.front + 1) % w;
                    self.len -= 1;
                }
                _ => break,
            }
        }
        while self.len > 0 {
            match self.queue.get((self.front + self.len - 1) % w) {
                Some(&(g, _)) if g >= need => self.len -= 1,
                _ => break,
            }
        }
        // At most `w - 1` are left, all inside the window.
        if let Some(slot) = self.queue.get_mut((self.front + self.len) % w) {
            *slot = (need, self.n);
            self.len += 1;
        }
        let min = self.queue.get(self.front).map_or(1., |&(g, _)| g) as f64;
        self.n += 1;
        // Down at once, back up with the release.
        self.released = if min < self.released { min } else { min + (self.released - min) * self.release };
        // The average over the window.
        if let Some(old) = self.ring.get_mut(self.pos) {
            self.sum += self.released - *old;
            *old = self.released;
        }
        self.pos += 1;
        if self.pos == w {
            self.pos = 0;
            // Start the sum over now and then, so rounding can't pile up.
            self.sum = self.ring.iter().sum();
        }
        self.sum / w as f64
    }

    pub(crate) fn process(&mut self, chunk: &mut [f32]) {
        for x in chunk.iter_mut() {
            let c = self.ceiling.next();
            let a = x.abs();
            let need = if a > c { c / a } else { 1. };
            let g = self.gain(need);
            let delayed = self.delay.push(*x);
            let cd = self.ceilings.push(c);
            *x = if g == 1. { delayed.clamp(-cd, cd) } else { ((delayed as f64 * g) as f32).clamp(-cd, cd) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(n: usize, amp: f32) -> Vec<f32> {
        let mut seed = 1u32;
        (0..n)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed as f32 / u32::MAX as f32 * 2. - 1.) * amp
            })
            .collect()
    }

    #[test]
    fn the_ceiling_is_never_exceeded() {
        for (rate, ceiling) in [(48000, -1.), (44100, -6.), (16000, -0.1), (192000, -12.)] {
            let mut l = Limiter::new(rate, &settings::Limiter { on: true, ceiling_db: ceiling });
            let c = db_to_gain(ceiling);
            // Loud noise with bursts up to +12 dBFS.
            let mut x = noise(rate as usize, 1.);
            for (i, v) in x.iter_mut().enumerate() {
                if (i / 1000) % 7 == 3 {
                    *v *= 4.;
                }
            }
            l.process(&mut x);
            let peak = x.iter().fold(0f32, |m, v| m.max(v.abs()));
            assert!(peak <= c, "{rate} {ceiling}: {peak} > {c}");
            assert!(peak > c * 0.9);
        }
    }

    #[test]
    fn quiet_sound_passes_delayed_and_untouched() {
        let mut l = Limiter::new(48000, &settings::Limiter { on: true, ceiling_db: -1. });
        let input = noise(4800, 0.5);
        let mut x = input.clone();
        l.process(&mut x);
        let d = Limiter::latency(48000);
        assert_eq!(d, 47);
        assert_eq!(&x[d..], &input[..input.len() - d]);
        // Off: the same delay, and full scale still holds.
        let mut l = Limiter::new(48000, &settings::Limiter { on: false, ceiling_db: -1. });
        let input = noise(4800, 1.);
        let mut x = input.clone();
        l.process(&mut x);
        assert_eq!(&x[d..], &input[..input.len() - d]);
        let mut x = noise(4800, 4.);
        l.process(&mut x);
        let peak = x.iter().fold(0f32, |m, v| m.max(v.abs()));
        assert!(peak <= 1. && peak > 0.9, "{peak}");
    }

    #[test]
    fn a_peak_is_brought_down_smoothly() {
        let mut l = Limiter::new(48000, &settings::Limiter { on: true, ceiling_db: -6. });
        // A 1 kHz sine at full scale: 6 dB down, gain moving no faster than the
        // lookahead allows.
        let mut x: Vec<f32> = (0..48000).map(|i| (i as f32 * std::f32::consts::TAU * 1000. / 48000.).sin()).collect();
        l.process(&mut x);
        let tail = &x[24000..];
        let peak = tail.iter().fold(0f32, |m, v| m.max(v.abs()));
        assert!((peak - db_to_gain(-6.)).abs() < 0.01, "{peak}");
    }
}
