//! The chains' own processing, in Candela's code: the gains (a microphone's
//! automatic level among them), the filters (low
//! cut and equaliser), click removal, the noise gate, the compressor and the
//! limiters, with what they share: ramps that keep every change click-free, delay lines,
//! and the flushing of values about to become denormal. The equaliser, the
//! compressor and the gain work on interleaved frames of up to [`MAX_CHANNELS`]
//! channels (a microphone's chain gives them one).
//!
//! Everything here runs on the audio thread: no allocation after construction,
//! no locks, no panics (indexes are checked, `unwrap` isn't used).

#![cfg_attr(not(test), deny(clippy::indexing_slicing, clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub(crate) mod biquad;
pub(crate) mod compressor;
pub(crate) mod declick;
pub(crate) mod gate;
pub(crate) mod level;
pub(crate) mod limiter;
pub(crate) mod peak;
#[cfg(test)]
pub(crate) mod signals;

/// The engine works through a block in steps of this many samples, counted from
/// the start of the stream (not of the block, so any block length gives the same
/// output): a filter whose settings are moving gets new coefficients at each
/// step, and the states are flushed of near-denormals.
pub(crate) const CHUNK: usize = 32;

/// The most channels an output's chain runs on (7.1).
pub(crate) const MAX_CHANNELS: usize = 8;

/// How long a stage takes to switch on or off, and a gain to move.
pub(crate) const FADE_MS: f32 = 20.;
/// How long a filter's frequency, gain and Q take to move.
pub(crate) const GLIDE_MS: f32 = 30.;

pub(crate) fn db_to_gain(db: f32) -> f32 {
    10f32.powf(db / 20.)
}

/// `ms` in samples at `rate`, at least one.
pub(crate) fn samples(rate: u32, ms: f32) -> u32 {
    ((rate as f32 * ms / 1000.).round() as u32).max(1)
}

/// A value that has decayed below anything audible, as zero: an IIR state left
/// to decay would otherwise end in denormals, which are slow on x86.
#[inline]
pub(crate) fn flush(x: f64) -> f64 {
    if x.abs() < 1e-30 { 0. } else { x }
}

#[inline]
pub(crate) fn flush32(x: f32) -> f32 {
    if x.abs() < 1e-30 { 0. } else { x }
}

/// A value that moves to its target in a straight line over a set number of
/// steps, and lands on it exactly.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ramp {
    value: f32,
    target: f32,
    step: f32,
    left: u32,
    len: u32,
}

impl Ramp {
    pub(crate) fn new(value: f32, len: u32) -> Self {
        Ramp { value, target: value, step: 0., left: 0, len: len.max(1) }
    }

    /// Starts moving to `target` (from wherever it is now).
    pub(crate) fn set(&mut self, target: f32) {
        if target != self.target {
            self.target = target;
            self.left = self.len;
            self.step = (target - self.value) / self.len as f32;
        }
    }

    /// Jumps to `target`.
    pub(crate) fn snap(&mut self, target: f32) {
        self.value = target;
        self.target = target;
        self.left = 0;
    }

    #[inline]
    pub(crate) fn next(&mut self) -> f32 {
        if self.left > 0 {
            self.left -= 1;
            self.value = if self.left == 0 { self.target } else { self.value + self.step };
        }
        self.value
    }

    pub(crate) fn settled(&self) -> bool {
        self.left == 0
    }

    pub(crate) fn value(&self) -> f32 {
        self.value
    }

    #[cfg(test)]
    pub(crate) fn target(&self) -> f32 {
        self.target
    }
}

/// A stage's switch: how much of the processed sound is heard, moved over
/// [`FADE_MS`] so switching doesn't click. Fully off, the stage is skipped and
/// the sound passes untouched.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Switch(Ramp);

impl Switch {
    pub(crate) fn new(rate: u32, on: bool) -> Self {
        Switch(Ramp::new(if on { 1. } else { 0. }, samples(rate, FADE_MS)))
    }

    /// Switches; true when the stage starts from fully off, so it can clear its
    /// state first.
    pub(crate) fn set(&mut self, on: bool, snap: bool) -> bool {
        let starts = on && self.is_off();
        let to = if on { 1. } else { 0. };
        if snap {
            self.0.snap(to);
        } else {
            self.0.set(to);
        }
        starts
    }

    /// Fully off: skip the stage.
    pub(crate) fn is_off(&self) -> bool {
        self.0.settled() && self.0.value() == 0.
    }

    /// Fully on: the processed sound only.
    pub(crate) fn is_on(&self) -> bool {
        self.0.settled() && self.0.value() == 1.
    }

    #[inline]
    pub(crate) fn next(&mut self) -> f32 {
        self.0.next()
    }
}

/// Runs `stage` on every sample of `chunk`, mixed in by `switch`.
#[inline]
pub(crate) fn switched(switch: &mut Switch, chunk: &mut [f32], mut stage: impl FnMut(f32) -> f32) {
    if switch.is_on() {
        for x in chunk.iter_mut() {
            *x = stage(*x);
        }
    } else {
        for x in chunk.iter_mut() {
            let wet = switch.next();
            let y = stage(*x);
            *x += wet * (y - *x);
        }
    }
}

/// A fixed delay.
pub(crate) struct Delay {
    buf: Vec<f32>,
    pos: usize,
}

impl Delay {
    pub(crate) fn new(len: usize) -> Self {
        Delay { buf: vec![0.; len], pos: 0 }
    }

    /// `x` in, the sample from `len` samples before out.
    #[inline]
    pub(crate) fn push(&mut self, x: f32) -> f32 {
        let Some(slot) = self.buf.get_mut(self.pos) else { return x };
        let y = std::mem::replace(slot, x);
        self.pos += 1;
        if self.pos == self.buf.len() {
            self.pos = 0;
        }
        y
    }

}

/// The largest absolute value in a frame.
#[inline]
pub(crate) fn peak(frame: &[f32]) -> f32 {
    frame.iter().fold(0f32, |m, x| m.max(x.abs()))
}

/// A gain: an output's last stage.
pub(crate) struct Gain(Ramp);

impl Gain {
    pub(crate) fn new(rate: u32, s: &crate::settings::Gain) -> Self {
        let mut g = Gain(Ramp::new(1., samples(rate, FADE_MS)));
        g.set(s, true);
        g
    }

    pub(crate) fn set(&mut self, s: &crate::settings::Gain, snap: bool) {
        let to = if s.on { db_to_gain(s.db) } else { 1. };
        if snap {
            self.0.snap(to);
        } else {
            self.0.set(to);
        }
    }

    /// Interleaved frames of `channels` channels.
    pub(crate) fn process(&mut self, chunk: &mut [f32], channels: usize) {
        if self.0.settled() {
            let g = self.0.value();
            if g != 1. {
                chunk.iter_mut().for_each(|x| *x *= g);
            }
        } else {
            for frame in chunk.chunks_exact_mut(channels.max(1)) {
                let g = self.0.next();
                frame.iter_mut().for_each(|x| *x *= g);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ramp_lands_on_its_target() {
        let mut r = Ramp::new(0., 4);
        r.set(1.);
        let v: Vec<f32> = (0..6).map(|_| r.next()).collect();
        assert_eq!(v, [0.25, 0.5, 0.75, 1., 1., 1.]);
        assert!(r.settled());
        // A new target mid-way starts from where it is.
        r.set(0.);
        r.next();
        r.set(0.5);
        let mid = r.value();
        assert!((r.next() - (mid + (0.5 - mid) / 4.)).abs() < 1e-6);
        r.snap(3.);
        assert_eq!((r.value(), r.target(), r.settled()), (3., 3., true));
    }

    #[test]
    fn a_delay_delays() {
        let mut d = Delay::new(3);
        let out: Vec<f32> = (1..=6).map(|x| d.push(x as f32)).collect();
        assert_eq!(out, [0., 0., 0., 1., 2., 3.]);
        let mut none = Delay::new(0);
        assert_eq!(none.push(5.), 5.);
    }

    #[test]
    fn a_switch_fades_and_then_skips() {
        let mut s = Switch::new(48000, false);
        assert!(s.is_off());
        assert!(s.set(true, false));
        let mut chunk = [1f32; 960];
        switched(&mut s, &mut chunk, |x| x * 0.);
        // From all dry to all processed, in steps no larger than one 960th.
        assert!(chunk.windows(2).all(|w| w[1] <= w[0] && w[0] - w[1] < 1.1 / 960.));
        assert_eq!(chunk[959], 0.);
        assert!(s.is_on());
        assert!(!s.set(false, true));
        assert!(s.is_off());
    }
}
