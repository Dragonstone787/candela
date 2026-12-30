//! The compressor (a microphone's stage 5, an output's second), feed-forward in
//! the log domain with a soft knee and the attack and release applied to the gain
//! reduction (Giannoulis, Massberg and Reiss, "Digital Dynamic Range Compressor
//! Design — A Tutorial and Analysis", JAES 60(6), 2012: the gain computer of their
//! eq. 4 and the smooth branching detector of eq. 17). On several channels it is
//! linked: the loudest channel of each frame sets one gain for all of them, so
//! the stereo image doesn't move.

#![cfg_attr(not(test), deny(clippy::indexing_slicing, clippy::unwrap_used, clippy::expect_used, clippy::panic))]

use super::{FADE_MS, Ramp, Switch, db_to_gain, peak, samples};
use crate::settings;

/// The level below which the input counts as silence (dB).
const FLOOR_DB: f32 = -120.;

pub(crate) struct Compressor {
    rate: u32,
    switch: Switch,
    threshold: f32,
    ratio: f32,
    knee: f32,
    attack: f32,
    release: f32,
    /// The smoothed gain reduction, dB (zero or more).
    reduction: f32,
    makeup: Ramp,
    /// The gain for the last reduction and make-up, so a steady state skips the
    /// power.
    last: (f32, f32, f32),
}

/// One pole's factor for a time constant of `ms`.
fn pole(rate: u32, ms: f32) -> f32 {
    (-1. / (rate as f32 * ms.max(0.01) / 1000.)).exp()
}

impl Compressor {
    pub(crate) fn new(rate: u32, s: &settings::Compressor) -> Self {
        let mut c = Compressor {
            rate,
            switch: Switch::new(rate, s.on),
            threshold: 0.,
            ratio: 1.,
            knee: 0.,
            attack: 0.,
            release: 0.,
            reduction: 0.,
            makeup: Ramp::new(0., samples(rate, FADE_MS)),
            last: (0., 0., 1.),
        };
        c.set(s, true);
        c
    }

    pub(crate) fn set(&mut self, s: &settings::Compressor, snap: bool) {
        if self.switch.set(s.on, snap) {
            self.reduction = 0.;
        }
        // The curve changes at once; the reduction it asks for still moves with
        // the attack and release, so that doesn't click.
        self.threshold = s.threshold_db;
        self.ratio = s.ratio.max(1.);
        self.knee = s.knee_db.max(0.);
        self.attack = pole(self.rate, s.attack_ms);
        self.release = pole(self.rate, s.release_ms);
        if snap {
            self.makeup.snap(s.makeup_db);
        } else {
            self.makeup.set(s.makeup_db);
        }
    }

    /// The level out for a level in (dB): the static curve.
    pub(crate) fn curve(&self, x: f32) -> f32 {
        let over = x - self.threshold;
        if 2. * over < -self.knee {
            x
        } else if 2. * over.abs() <= self.knee && self.knee > 0. {
            x + (1. / self.ratio - 1.) * (over + self.knee / 2.).powi(2) / (2. * self.knee)
        } else {
            self.threshold + over / self.ratio
        }
    }

    /// The gain for the next frame, whose loudest sample is `a` (its absolute
    /// value).
    #[inline]
    fn gain(&mut self, a: f32) -> f32 {
        let level = if a > 1e-6 { 20. * a.log10() } else { FLOOR_DB };
        let wanted = level - self.curve(level);
        let pole = if wanted > self.reduction { self.attack } else { self.release };
        self.reduction = pole * self.reduction + (1. - pole) * wanted;
        if self.reduction < 1e-6 {
            self.reduction = 0.;
        }
        let makeup = self.makeup.next();
        if (self.reduction, makeup) != (self.last.0, self.last.1) {
            self.last = (self.reduction, makeup, db_to_gain(makeup - self.reduction));
        }
        self.last.2
    }

    /// Interleaved frames of `channels` channels, one gain per frame.
    pub(crate) fn process(&mut self, chunk: &mut [f32], channels: usize) {
        if self.switch.is_off() {
            return;
        }
        let channels = channels.max(1);
        if self.switch.is_on() {
            for frame in chunk.chunks_exact_mut(channels) {
                let g = self.gain(peak(frame));
                frame.iter_mut().for_each(|x| *x *= g);
            }
        } else {
            for frame in chunk.chunks_exact_mut(channels) {
                let wet = self.switch.next();
                let g = self.gain(peak(frame));
                for x in frame.iter_mut() {
                    let y = *x * g;
                    *x += wet * (y - *x);
                }
            }
        }
    }

    /// Leaves not-a-number in the gain reduction, as an overflow would.
    #[cfg(test)]
    pub(crate) fn poison(&mut self) {
        self.reduction = f32::NAN;
    }

    #[cfg(test)]
    pub(crate) fn reduction(&self) -> f32 {
        self.reduction
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> settings::Compressor {
        settings::Compressor { on: true, threshold_db: -20., ratio: 4., attack_ms: 5., release_ms: 50., knee_db: 0., makeup_db: 0. }
    }

    /// A square wave of `db` dBFS: its level is the same at every sample.
    fn square(n: usize, db: f32) -> Vec<f32> {
        let a = db_to_gain(db);
        (0..n).map(|i| if (i / 40) % 2 == 0 { a } else { -a }).collect()
    }

    #[test]
    fn the_gain_at_a_known_level() {
        let mut c = Compressor::new(48000, &settings());
        // -8 dBFS is 12 dB over: at 4:1 it comes out 3 dB over, 9 dB down.
        let mut x = square(48000, -8.);
        c.process(&mut x, 1);
        assert!((c.reduction() - 9.).abs() < 1e-3, "{}", c.reduction());
        let out = 20. * x[47999].abs().log10();
        assert!((out + 17.).abs() < 1e-3, "{out}");
        // Below the threshold: untouched, but for the make-up gain.
        let mut s = settings();
        s.makeup_db = 6.;
        let mut c = Compressor::new(48000, &s);
        let input = square(4800, -30.);
        let mut x = input.clone();
        c.process(&mut x, 1);
        assert_eq!(c.reduction(), 0.);
        assert!((x[100] / input[100] - db_to_gain(6.)).abs() < 1e-6);
    }

    #[test]
    fn the_soft_knee_bends_the_curve_around_the_threshold() {
        let mut s = settings();
        s.knee_db = 10.;
        let c = Compressor::new(48000, &s);
        assert_eq!(c.curve(-40.), -40.);
        assert!((c.curve(-20.) - (-20. + (0.25 - 1.) * 25. / 20.)).abs() < 1e-5);
        assert_eq!(c.curve(0.), -15.);
        // Continuous at the knee's edges.
        assert!((c.curve(-25.) + 25.).abs() < 1e-4);
        assert!((c.curve(-15.) - (-20. + 5. / 4.)).abs() < 1e-4);
    }

    #[test]
    fn attack_and_release_take_their_time() {
        let mut c = Compressor::new(48000, &settings());
        let mut x = square(240, -8.);
        c.process(&mut x, 1);
        // 5 ms in: one time constant, 63 % of the way.
        assert!((c.reduction() / 9. - 0.632).abs() < 0.01, "{}", c.reduction());
        let mut x = square(48000, -8.);
        c.process(&mut x, 1);
        let mut quiet = square(2400, -60.);
        c.process(&mut quiet, 1);
        // 50 ms later: 37 % left.
        assert!((c.reduction() / 9. - 0.368).abs() < 0.01, "{}", c.reduction());
    }

    #[test]
    fn linked_channels_share_one_gain() {
        // Loud on the left, silent on the right: both turned down alike, so a
        // sound in the middle doesn't move to the right.
        let mut c = Compressor::new(48000, &settings());
        let left = square(48000, -8.);
        let mut x: Vec<f32> = left.iter().flat_map(|&l| [l, l * 0.1]).collect();
        c.process(&mut x, 2);
        assert!((c.reduction() - 9.).abs() < 1e-3, "{}", c.reduction());
        let (l, r) = (x[95998], x[95999]);
        assert!((r / l - 0.1).abs() < 1e-6, "{l} {r}");
        // One channel: what the microphone's chain always had.
        let mut mono = Compressor::new(48000, &settings());
        let mut m = left.clone();
        mono.process(&mut m, 1);
        assert_eq!(m[47999], l);
    }
}
