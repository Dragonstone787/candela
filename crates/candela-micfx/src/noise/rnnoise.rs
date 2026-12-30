//! Light noise removal: RNNoise (Jean-Marc Valin's recurrent network, from
//! Xiph.Org and Mozilla), through nnnoiseless, its port to Rust by Joe Neeman
//! (BSD-3-Clause; credited with the other crates in `THIRD-PARTY-LICENSES.txt`).
//!
//! RNNoise works on 10 ms frames at 48 kHz in the range of 16-bit samples, and
//! its output lags its input by one frame. It has no limit of its own on how far
//! it turns noise down, so the dry frame it lags by is mixed back in to give the
//! same ceiling as DeepFilterNet's attenuation limit.
//!
//! nnnoiseless's FFT (easyfft) keeps its plans in thread-local maps that it fills
//! the first time a thread runs a frame; after that a frame allocates nothing
//! (`tests/no_alloc.rs`).

#![cfg_attr(not(test), deny(clippy::indexing_slicing, clippy::unwrap_used, clippy::expect_used, clippy::panic))]

use nnnoiseless::DenoiseState;

use super::{FRAME, Presence};

/// RNNoise's scale: 16-bit samples.
const SCALE: f32 = 32768.;

pub(crate) struct Rnnoise {
    state: Box<DenoiseState<'static>>,
    scaled: Vec<f32>,
    out: Vec<f32>,
    /// The frame before, which the output lines up with.
    dry: Vec<f32>,
    /// The limit at the end of the last frame: within a frame it moves in a line.
    lim: f32,
    pub(super) presence: Presence,
}

impl Rnnoise {
    pub(crate) fn new() -> Self {
        Rnnoise { state: DenoiseState::new(), scaled: vec![0.; FRAME], out: vec![0.; FRAME], dry: vec![0.; FRAME], lim: 0., presence: Presence::default() }
    }

    /// One frame in, the frame before out, its noise reduced to at most `lim` (a
    /// gain: 0 removes all it can, 1 nothing) while it has a voice, and by
    /// `pause` more while it hasn't.
    pub(crate) fn process(&mut self, input: &[f32], output: &mut [f32], lim: f32, pause: f32) {
        if input.len() != FRAME || output.len() != FRAME {
            return;
        }
        for (s, &x) in self.scaled.iter_mut().zip(input) {
            *s = x * SCALE;
        }
        self.state.process_frame(&mut self.out, &self.scaled);
        let kept = self.out.iter().map(|y| (y / SCALE).powi(2)).sum::<f32>() / self.dry.iter().map(|d| d * d).sum::<f32>().max(1e-20);
        let lim = self.presence.limit(kept, lim, pause);
        let step = (lim - self.lim) / FRAME as f32;
        let mut l = self.lim;
        for ((o, &y), &d) in output.iter_mut().zip(&self.out).zip(&self.dry) {
            l += step;
            *o = y / SCALE * (1. - l) + d * l;
        }
        self.lim = lim;
        self.dry.copy_from_slice(input);
    }
}
