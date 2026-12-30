//! DeepFilterNet's signal side: the STFT with its window, the ERB bands, and the
//! two features the model reads, each normalised as it goes.
//!
//! Ported from DeepFilterNet's libDF (<https://github.com/Rikorose/DeepFilterNet>,
//! commit 7b14b895fe, by Hendrik Schröter, MIT OR Apache-2.0, used under MIT; the
//! licence is in `mod.rs`): `libDF/src/lib.rs`, `freq2erb`, `erb2freq`,
//! `erb_fb`, `DFState` (`new`, `init_mean_norm_state`, `init_unit_norm_state`,
//! `feat_erb`, `feat_cplx`, `apply_mask`), `band_mean_norm_erb`,
//! `band_unit_norm`, `compute_band_corr`, `apply_interp_band_gain`,
//! `frame_analysis` and `frame_synthesis`.
//!
//! Changed for Candela: one channel; the FFT's buffers are made once, so a frame
//! allocates nothing; every index is checked; a failed FFT (wrong lengths, which
//! [`DfState::new`] rules out) leaves silence instead of a panic.

use std::sync::Arc;

use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};

/// Where the running means of the ERB feature start, from the lowest band to the
/// highest (dB).
const MEAN_NORM_INIT: [f32; 2] = [-60., -90.];
/// Where the running magnitudes of the complex feature start.
const UNIT_NORM_INIT: [f32; 2] = [0.001, 0.0001];

fn freq2erb(freq_hz: f32) -> f32 {
    9.265 * (freq_hz / (24.7 * 9.265)).ln_1p()
}

fn erb2freq(n_erb: f32) -> f32 {
    24.7 * 9.265 * ((n_erb / 9.265).exp() - 1.)
}

/// How many FFT bins each ERB band holds, lowest first; they add up to
/// `fft_size / 2 + 1`.
pub(super) fn erb_fb(sr: usize, fft_size: usize, nb_bands: usize, min_nb_freqs: usize) -> Vec<usize> {
    let nyq_freq = sr / 2;
    let freq_width = sr as f32 / fft_size as f32;
    let erb_low = freq2erb(0.);
    let erb_high = freq2erb(nyq_freq as f32);
    let mut erb = vec![0; nb_bands];
    let step = (erb_high - erb_low) / nb_bands as f32;
    // At least this many bins per band.
    let min_nb_freqs = min_nb_freqs as i32;
    // The last bin of the band before.
    let mut prev_freq = 0;
    // Bins already given to the bands before.
    let mut freq_over = 0;
    for (i, band) in erb.iter_mut().enumerate() {
        let f = erb2freq(erb_low + (i + 1) as f32 * step);
        let fb = (f / freq_width).round() as usize;
        let mut nb_freqs = fb as i32 - prev_freq as i32 - freq_over;
        if nb_freqs < min_nb_freqs {
            // Not enough bins in this band: take more, and count them.
            freq_over = min_nb_freqs - nb_freqs;
            nb_freqs = min_nb_freqs;
        } else {
            freq_over = 0
        }
        *band = nb_freqs.max(0) as usize;
        prev_freq = fb;
    }
    // There are fft_size / 2 + 1 bins: the last band takes the extra one, and
    // gives back what the minimum per band added.
    let total = erb.iter().sum::<usize>() + 1;
    if let Some(last) = erb.last_mut() {
        *last = (*last + 1).saturating_sub(total.saturating_sub(fft_size / 2 + 1));
    }
    erb
}

/// The STFT and feature state of one channel.
pub(super) struct DfState {
    frame_size: usize,
    window_size: usize,
    fft_forward: Arc<dyn RealToComplex<f32>>,
    fft_inverse: Arc<dyn ComplexToReal<f32>>,
    window: Vec<f32>,
    wnorm: f32,
    /// Bins per ERB band ([`erb_fb`]).
    erb: Vec<usize>,
    analysis_mem: Vec<f32>,
    analysis_scratch: Vec<Complex32>,
    synthesis_mem: Vec<f32>,
    synthesis_scratch: Vec<Complex32>,
    /// The FFT's time-domain side, both ways (libDF makes one per frame).
    fft_buf: Vec<f32>,
    mean_norm_state: Vec<f32>,
    unit_norm_state: Vec<f32>,
}

impl DfState {
    /// `nb_df`: how many of the lowest bins the complex feature covers.
    pub(super) fn new(sr: usize, fft_size: usize, hop_size: usize, nb_bands: usize, min_nb_freqs: usize, nb_df: usize) -> Self {
        let mut fft = RealFftPlanner::<f32>::new();
        let fft_forward = fft.plan_fft_forward(fft_size);
        let fft_inverse = fft.plan_fft_inverse(fft_size);
        let analysis_scratch = fft_forward.make_scratch_vec();
        let synthesis_scratch = fft_inverse.make_scratch_vec();
        let window_size_h = fft_size / 2;
        // The Vorbis window: sin(pi/2 sin^2(pi (n + 1/2) / N)).
        let pi = std::f64::consts::PI;
        let window = (0..fft_size)
            .map(|i| {
                let sin = (0.5 * pi * (i as f64 + 0.5) / window_size_h as f64).sin();
                (0.5 * pi * sin * sin).sin() as f32
            })
            .collect();
        let wnorm = 1. / (fft_size.pow(2) as f32 / (2 * hop_size) as f32);
        let erb = erb_fb(sr, fft_size, nb_bands, min_nb_freqs);
        // The running means start from -60 dB in the lowest band to -90 in the
        // highest, the magnitudes from 0.001 to 0.0001.
        let ramp = |[from, to]: [f32; 2], n: usize| -> Vec<f32> {
            let step = (to - from) / n.saturating_sub(1).max(1) as f32;
            (0..n).map(|i| from + i as f32 * step).collect()
        };
        DfState {
            frame_size: hop_size,
            window_size: fft_size,
            fft_forward,
            fft_inverse,
            window,
            wnorm,
            mean_norm_state: ramp(MEAN_NORM_INIT, erb.len()),
            unit_norm_state: ramp(UNIT_NORM_INIT, nb_df),
            erb,
            analysis_mem: vec![0.; fft_size - hop_size],
            analysis_scratch,
            synthesis_mem: vec![0.; fft_size - hop_size],
            synthesis_scratch,
            fft_buf: vec![0.; fft_size],
        }
    }

    pub(super) fn erb(&self) -> &[usize] {
        &self.erb
    }

    /// One frame of `hop_size` samples into its spectrum (`fft_size / 2 + 1`
    /// bins), windowed over this frame and the ones before.
    pub(super) fn analysis(&mut self, input: &[f32], output: &mut [Complex32]) {
        let split = self.window_size - self.frame_size;
        // The first part of the window on the frames before, the second on this one.
        let (buf_first, buf_second) = self.fft_buf.split_at_mut(split);
        let (window_first, window_second) = self.window.split_at(split);
        for ((x, &y), &w) in buf_first.iter_mut().zip(&self.analysis_mem).zip(window_first) {
            *x = y * w;
        }
        for ((x, &y), &w) in buf_second.iter_mut().zip(input).zip(window_second) {
            *x = y * w;
        }
        // Keep this frame for the next.
        let analysis_split = self.analysis_mem.len().saturating_sub(self.frame_size);
        if analysis_split > 0 {
            self.analysis_mem.rotate_left(self.frame_size);
        }
        for (x, &y) in self.analysis_mem.iter_mut().skip(analysis_split).zip(input) {
            *x = y;
        }
        if self.fft_forward.process_with_scratch(&mut self.fft_buf, output, &mut self.analysis_scratch).is_err() {
            output.fill(Complex32::default());
        }
        // The normalisation is applied in the analysis only.
        for x in output.iter_mut() {
            *x *= self.wnorm;
        }
    }

    /// A spectrum back into `hop_size` samples, overlapped with the frames before.
    /// `input` is used up.
    pub(super) fn synthesis(&mut self, input: &mut [Complex32], output: &mut [f32]) {
        // The inverse FFT takes the imaginary parts of the first and last bins as
        // zero (realfft says so with an error that libDF ignores).
        if let Some(first) = input.first_mut() {
            first.im = 0.;
        }
        if let Some(last) = input.last_mut() {
            last.im = 0.;
        }
        if self.fft_inverse.process_with_scratch(input, &mut self.fft_buf, &mut self.synthesis_scratch).is_err() {
            self.fft_buf.fill(0.);
        }
        for (x, &w) in self.fft_buf.iter_mut().zip(&self.window) {
            *x *= w;
        }
        let (x_first, x_second) = self.fft_buf.split_at(self.frame_size.min(self.fft_buf.len()));
        for ((out, &xi), &mem) in output.iter_mut().zip(x_first).zip(&self.synthesis_mem) {
            *out = xi + mem;
        }
        let split = self.synthesis_mem.len().saturating_sub(self.frame_size);
        if split > 0 {
            self.synthesis_mem.rotate_left(self.frame_size);
        }
        let (s_first, s_second) = self.synthesis_mem.split_at_mut(split);
        let (xs_first, xs_second) = x_second.split_at(split.min(x_second.len()));
        // Overlap-add for the next frame…
        for (mem, &xi) in s_first.iter_mut().zip(xs_first) {
            *mem += xi;
        }
        // …and the rest replaces what moved out.
        for (mem, &xi) in s_second.iter_mut().zip(xs_second) {
            *mem = xi;
        }
    }

    /// The ERB feature: the power in each band in dB, minus its running mean,
    /// over 40.
    pub(super) fn feat_erb(&mut self, input: &[Complex32], alpha: f32, output: &mut [f32]) {
        compute_band_corr(output, input, &self.erb);
        for o in output.iter_mut() {
            *o = (*o + 1e-10).log10() * 10.;
        }
        band_mean_norm_erb(output, &mut self.mean_norm_state, alpha);
    }

    /// The complex feature: the lowest bins over the square root of their running
    /// magnitude.
    pub(super) fn feat_cplx(&mut self, input: &[Complex32], alpha: f32, output: &mut [Complex32]) {
        for (o, &i) in output.iter_mut().zip(input) {
            *o = i;
        }
        band_unit_norm(output, &mut self.unit_norm_state, alpha)
    }

    /// The mask: each band's gain on its bins.
    pub(super) fn apply_mask(&self, output: &mut [Complex32], gains: &[f32]) {
        apply_interp_band_gain(output, gains, &self.erb)
    }
}

fn band_mean_norm_erb(xs: &mut [f32], state: &mut [f32], alpha: f32) {
    for (x, s) in xs.iter_mut().zip(state.iter_mut()) {
        *s = *x * (1. - alpha) + *s * alpha;
        *x -= *s;
        *x /= 40.;
    }
}

fn band_unit_norm(xs: &mut [Complex32], state: &mut [f32], alpha: f32) {
    for (x, s) in xs.iter_mut().zip(state.iter_mut()) {
        *s = x.norm() * (1. - alpha) + *s * alpha;
        *x /= s.sqrt();
    }
}

/// The mean power of each band.
fn compute_band_corr(out: &mut [f32], x: &[Complex32], erb_fb: &[usize]) {
    let mut bins = x.iter();
    for (&band_size, out_b) in erb_fb.iter().zip(out.iter_mut()) {
        let k = 1. / band_size.max(1) as f32;
        *out_b = 0.;
        for x in bins.by_ref().take(band_size) {
            *out_b += (x.re * x.re + x.im * x.im) * k;
        }
    }
}

fn apply_interp_band_gain(out: &mut [Complex32], band_e: &[f32], erb_fb: &[usize]) {
    let mut bins = out.iter_mut();
    for (&band_size, &b) in erb_fb.iter().zip(band_e) {
        for x in bins.by_ref().take(band_size) {
            *x *= b;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_erb_bands_cover_every_bin() {
        let erb = erb_fb(48000, 960, 32, 2);
        assert_eq!(erb.len(), 32);
        assert_eq!(erb.iter().sum::<usize>(), 481);
        assert!(erb.iter().all(|&n| n >= 2));
        // Narrow at the bottom, wide at the top.
        assert!(erb[0] < erb[31]);
    }

    #[test]
    fn analysis_then_synthesis_gives_the_input_back_a_frame_later() {
        let mut st = DfState::new(48000, 960, 480, 32, 2, 96);
        let input: Vec<f32> = (0..480 * 6).map(|i| ((i as f32) * 0.05).sin() * 0.5 + ((i * 7919 % 13) as f32 - 6.) * 0.01).collect();
        let mut out = vec![0f32; input.len()];
        let mut spec = vec![Complex32::default(); 481];
        for (i, o) in input.chunks(480).zip(out.chunks_mut(480)) {
            st.analysis(i, &mut spec);
            st.synthesis(&mut spec, o);
        }
        // The window's two halves add up to one: the STFT delays by one hop.
        for n in 480..out.len() {
            assert!((out[n] - input[n - 480]).abs() < 1e-5, "{n}: {} vs {}", out[n], input[n - 480]);
        }
    }

    #[test]
    fn a_mask_scales_each_band() {
        let st = DfState::new(48000, 960, 480, 32, 2, 96);
        let mut spec = vec![Complex32::new(1., -1.); 481];
        let mut gains = vec![1.; 32];
        gains[0] = 0.5;
        gains[31] = 0.;
        st.apply_mask(&mut spec, &gains);
        let first = st.erb()[0];
        assert!(spec[..first].iter().all(|x| *x == Complex32::new(0.5, -0.5)));
        assert_eq!(spec[first], Complex32::new(1., -1.));
        assert_eq!(spec[480], Complex32::new(0., 0.));
    }
}
