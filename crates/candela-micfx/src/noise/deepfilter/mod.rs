//! DeepFilterNet 3, the strong noise remover: a neural network that reads each
//! 10 ms frame's spectrum and gives a gain for each of 32 bands (the ERB mask) and,
//! for the 96 lowest bins (up to 4.8 kHz, where voice has its harmonics), a
//! short complex filter over this frame and the four before (deep filtering). It
//! looks two frames ahead, so with the STFT it delays by three frames
//! ([`DELAY`]). Runs at 48 kHz only.
//!
//! Ported from DeepFilterNet's libDF (<https://github.com/Rikorose/DeepFilterNet>,
//! commit 7b14b895fe7fc42cab72b4a4c1e49c982bd6404b, by Hendrik Schröter, MIT OR
//! Apache-2.0, used under MIT, licence below): `libDF/src/tract.rs`,
//! `DfTract::new`, `init`, `process`, `process_raw` and `apply_stages`, `df`,
//! `init_encoder_impl`, `init_erb_decoder_impl`, `init_df_decoder_impl` and
//! `calc_norm_alpha`, with `state.rs` from `libDF/src/lib.rs`. The model files are
//! DeepFilterNet 3's from the same commit, unchanged
//! (`models/deepfilternet3/README.md`).
//!
//! Changed for Candela: one channel, so the mask isn't reduced over channels; the
//! model and its configuration are built in (read with a small INI reader in place
//! of the `ini` crate, and no tar archive); the noisy spectra are kept in one ring
//! in place of two queues (libDF's queue of enhanced spectra only ever uses the
//! frame its mask goes on, which is the noisy queue's frame `lookahead` back, so
//! that frame is copied out and masked); no shortcut when the attenuation limit
//! lets all the noise through, so the delay never changes (the noise stage
//! cross-fades to the dry sound instead); no post-filter (off in libDF by
//! default); an error from the model leaves the frame as it came in instead of
//! ending the stream; no logging; tract 0.23's API. The thresholds that pick
//! the stages for a frame are those of DeepFilterNet's own `deep-filter`
//! program and Python package rather than the library's defaults
//! ([`Thresholds`]); the model rests after five nearly silent frames whatever
//! the stages did (libDF counts again from a frame given a mask, which with
//! these thresholds is every frame, so it would never rest).
//!
//! Checked against libDF: its `deep-filter` program, built from the same commit,
//! on a test signal with an attenuation limit of 18 dB, and the port agree to
//! within 1e-7 (125 dB below the signal; `tests/fixtures/deepfilter/`, test
//! `it_matches_libdf`). On DeepFilterNet's own noisy speech sample
//! (`assets/noisy_snr0.wav`, 10.6 s) they agree to within 2.2e-7 at 24 dB and
//! 5.5e-6 with no limit.
//!
//! ```text
//! The MIT License (MIT)
//! Copyright (c) 2021 Hendrik Schröter
//!
//! Permission is hereby granted, free of charge, to any person obtaining a copy of
//! this software and associated documentation files (the "Software"), to deal in
//! the Software without restriction, including without limitation the rights to
//! use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of
//! the Software, and to permit persons to whom the Software is furnished to do so,
//! subject to the following conditions:
//!
//! The above copyright notice and this permission notice shall be included in all
//! copies or substantial portions of the Software.
//!
//! THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
//! IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS
//! FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR
//! COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER
//! IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN
//! CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
//! ```
//!
//! # Allocation
//!
//! Everything but running the models (the STFT, the features, the mask, the deep
//! filter, the limit) works in buffers made in [`DeepFilter::new`]. Running them
//! allocates: their inputs and every node's output are new tensors, some 640
//! allocations and frees in a frame, as every frame runs all three
//! (`tests/no_alloc.rs` counts them), and a matrix product keeps its scratch
//! space in a thread-local map that takes a process-wide lock once after a tract
//! session elsewhere has ended. In silence (more than five frames below about
//! -70 dBFS) the models rest and a frame allocates nothing. So Strong noise
//! removal breaks [`crate::Engine::process`]'s promise not to allocate or lock: a
//! host that mustn't on its audio thread gives the engine an allocator that
//! doesn't block, or runs this remover on a thread of its own.

mod state;

use std::io::Cursor;
use std::str::FromStr;

use realfft::num_complex::Complex32;
use tract_onnx::prelude::*;
use tract_onnx::tract_hir::shapefactoid;
use tract_pulse::model::{PulsedModel, PulsedModelExt};

use self::state::DfState;

const ENC: &[u8] = include_bytes!("../../../models/deepfilternet3/enc.onnx");
const ERB_DEC: &[u8] = include_bytes!("../../../models/deepfilternet3/erb_dec.onnx");
const DF_DEC: &[u8] = include_bytes!("../../../models/deepfilternet3/df_dec.onnx");
const CONFIG: &str = include_str!("../../../models/deepfilternet3/config.ini");

/// The only rate the model knows.
pub(crate) const RATE: u32 = 48000;
/// Samples per frame (the model's hop).
pub(crate) const FRAME: usize = 480;
/// How far the output lags the input, in samples: one hop for the STFT and two
/// frames of lookahead. [`DeepFilter::new`] checks the model agrees.
pub(crate) const DELAY: usize = 3 * FRAME;

/// Where the model's local SNR estimate (dB) switches stages: below `min_db` a
/// frame is taken for noise only and silenced, above `max_db_erb` for clean speech
/// and left alone, above `max_db_df` it gets the mask without deep filtering.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Thresholds {
    pub min_db: f32,
    pub max_db_erb: f32,
    pub max_db_df: f32,
}

impl Thresholds {
    /// libDF's `RuntimeParams::default()`: the shortcuts on.
    #[cfg(test)]
    pub(crate) const LIBRARY: Thresholds = Thresholds { min_db: -10., max_db_erb: 30., max_db_df: 20. };
    /// What Candela runs, the defaults of DeepFilterNet's own `deep-filter`
    /// program and of its Python package: the model's estimate stays within
    /// `lsnr_min` and `lsnr_max` (-15 and 35 dB in `config.ini`), so every frame
    /// gets the full model, mask and deep filter, as it was trained. The library's
    /// shortcuts silence a frame outright below -10 dB, which takes soft starts and
    /// ends of words with it, and skip the deep filter above 20 dB, which leaves
    /// the harmonics of clear speech rough.
    pub(crate) const FULL: Thresholds = Thresholds { min_db: -15., max_db_erb: 35., max_db_df: 35. };
}

type Model = TypedSimpleState;

/// One running DeepFilterNet 3.
pub(crate) struct DeepFilter {
    enc: Model,
    erb_dec: Model,
    df_dec: Model,
    st: DfState,
    nb_erb: usize,
    nb_df: usize,
    n_freqs: usize,
    df_order: usize,
    lookahead: usize,
    alpha: f32,
    /// The last `ring_len` noisy spectra, `n_freqs` bins each; the oldest starts
    /// at `head`.
    ring: Vec<Complex32>,
    ring_len: usize,
    head: usize,
    /// This frame's spectrum, then the enhanced one.
    spec: Vec<Complex32>,
    enh: Vec<Complex32>,
    feat_erb: Vec<f32>,
    feat_cplx: Vec<Complex32>,
    /// The complex feature as the encoder takes it: the real parts, then the
    /// imaginary ones.
    feat_spec: Vec<f32>,
    mask: Vec<f32>,
    /// Deep-filter coefficients, `nb_df` × `df_order`.
    coefs: Vec<Complex32>,
    /// Frames in a row that were (nearly) silent: after five the output is silence
    /// and the model rests.
    skip_counter: usize,
    thresholds: Thresholds,
    pub(super) presence: super::Presence,
}

/// The values of DeepFilterNet's `config.ini`.
struct Ini(&'static str);

impl Ini {
    fn get(&self, section: &str, key: &str) -> Option<&'static str> {
        let mut current = "";
        for line in self.0.lines() {
            let line = line.trim();
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                current = name;
            } else if current == section
                && let Some((k, v)) = line.split_once('=')
                && k.trim() == key
            {
                return Some(v.trim());
            }
        }
        None
    }

    /// `key` from the first of `sections` that has it.
    fn num<T: FromStr>(&self, sections: &[&str], key: &str) -> TractResult<T> {
        let v = sections.iter().find_map(|s| self.get(s, key)).ok_or_else(|| anyhow::anyhow!("config.ini has no {key}"))?;
        v.parse().map_err(|_| anyhow::anyhow!("config.ini: {key} = {v} isn't a number"))
    }
}

/// The running mean's factor per frame for a time constant of `tau` seconds,
/// rounded as DeepFilterNet trained with it.
fn calc_norm_alpha(sr: usize, hop_size: usize, tau: f32) -> f32 {
    let dt = hop_size as f32 / sr as f32;
    let alpha = f32::exp(-dt / tau);
    let mut a = 1.0;
    let mut precision = 3;
    while a >= 1.0 {
        a = (alpha * 10i32.pow(precision) as f32).round() / 10i32.pow(precision) as f32;
        precision += 1;
    }
    a
}

/// Reads one ONNX model, gives it the input shapes `wire` sets (with `S` frames
/// along time), and turns it into a model that takes one frame at a time.
fn load(bytes: &[u8], wire: impl FnOnce(InferenceModel, &Symbol) -> TractResult<InferenceModel>) -> TractResult<Model> {
    let m = tract_onnx::onnx().with_ignore_output_shapes(true).model_for_read(&mut Cursor::new(bytes))?;
    let s = m.symbols.sym("S");
    let mut m = wire(m, &s)?;
    m.analyse(true)?;
    let mut typed = m.into_typed()?;
    typed.declutter()?;
    let pulsed = PulsedModel::new(&typed, s, &1.to_dim())?;
    // One thread, named for the plan: tract then doesn't read its process-wide
    // default executor, which sits behind a mutex, at every run.
    let options = RunOptions { executor: Some(tract_linalg::multithread::Executor::SingleThread), ..RunOptions::default() };
    let plan = pulsed.into_typed()?.into_optimized()?.into_runnable_with_options(&options)?;
    Model::new(&plan)
}

fn fact(dims: &[TDim]) -> InferenceFact {
    let mut f = InferenceFact::dt_shape(f32::datum_type(), shapefactoid!(..));
    f.shape = tract_onnx::tract_hir::infer::ShapeFactoid::closed(dims.iter().map(|d| tract_onnx::tract_hir::infer::GenericFactoid::Only(d.clone())).collect());
    f
}

/// The spectrum `back` frames before the newest in a ring of `n_freqs`-bin
/// frames whose oldest starts at `head` (0: the newest).
fn ring_frame(ring: &[Complex32], head: usize, n_freqs: usize, back: usize) -> &[Complex32] {
    let len = ring.len() / n_freqs.max(1);
    if len == 0 {
        return &[];
    }
    let i = (head + len - 1 - back.min(len - 1)) % len;
    ring.get(i * n_freqs..(i + 1) * n_freqs).unwrap_or(&[])
}

fn first_f32(v: &TValue) -> Option<f32> {
    v.as_plain_ram().and_then(|p| p.as_slice::<f32>().ok().and_then(|s| s.first().copied()))
}

impl DeepFilter {
    /// Loads the built-in model (some 100 ms of work and 30 MB: off the audio
    /// thread).
    pub(crate) fn new() -> TractResult<Self> {
        let ini = Ini(CONFIG);
        let df = &["df"][..];
        let df_or_net = &["df", "deepfilternet"][..];
        let net = &["deepfilternet"][..];
        let sr: usize = ini.num(df, "sr")?;
        let hop_size: usize = ini.num(df, "hop_size")?;
        let fft_size: usize = ini.num(df, "fft_size")?;
        let min_nb_erb_freqs: usize = ini.num(df, "min_nb_erb_freqs")?;
        let nb_erb: usize = ini.num(df, "nb_erb")?;
        let nb_df: usize = ini.num(df, "nb_df")?;
        let df_order: usize = ini.num(df_or_net, "df_order")?;
        let df_lookahead: usize = ini.num(df_or_net, "df_lookahead")?;
        let conv_lookahead: usize = ini.num(net, "conv_lookahead")?;
        let conv_ch: usize = ini.num(net, "conv_ch")?;
        let alpha = match ini.get("df", "norm_alpha") {
            Some(a) => a.parse()?,
            None => calc_norm_alpha(sr, hop_size, ini.num(df, "norm_tau")?),
        };
        let model = ini.get("train", "model").unwrap_or_default();
        if model != "deepfilternet3" {
            anyhow::bail!("unsupported model type {model}");
        }
        let lookahead = conv_lookahead.max(df_lookahead);
        // What the rest of Candela counts on: 48 kHz, 10 ms frames, three frames of
        // delay; and the masked frame is the noisy ring's (see the header).
        if sr != RATE as usize || hop_size != FRAME || fft_size != 2 * FRAME || hop_size + lookahead * hop_size != DELAY {
            anyhow::bail!("the model isn't 48 kHz with 10 ms frames and a delay of {DELAY} samples");
        }
        if conv_lookahead != lookahead || df_order == 0 || nb_df > fft_size / 2 + 1 || !nb_erb.is_multiple_of(4) {
            anyhow::bail!("the model's shape isn't DeepFilterNet 3's");
        }
        let n_freqs = fft_size / 2 + 1;

        let one = TDim::from(1);
        let n = |v: usize| TDim::from(v as i64);
        let enc = load(ENC, |m, s| {
            let s = TDim::from(s.clone());
            m.with_input_fact(0, fact(&[one.clone(), one.clone(), s.clone(), n(nb_erb)]))?
                .with_input_fact(1, fact(&[one.clone(), n(2), s, n(nb_df)]))?
                .with_input_names(["feat_erb", "feat_spec"])
                .and_then(|mut m| {
                    m.select_outputs_by_name(["e0", "e1", "e2", "e3", "emb", "c0", "lsnr"])?;
                    Ok(m)
                })
        })?;
        let n_hidden = conv_ch * nb_erb / 4;
        let erb_dec = load(ERB_DEC, |m, s| {
            let s = TDim::from(s.clone());
            let ch = n(conv_ch);
            m.with_input_fact(0, fact(&[one.clone(), s.clone(), n(n_hidden)]))?
                .with_input_fact(1, fact(&[one.clone(), ch.clone(), s.clone(), n(nb_erb / 4)]))?
                .with_input_fact(2, fact(&[one.clone(), ch.clone(), s.clone(), n(nb_erb / 4)]))?
                .with_input_fact(3, fact(&[one.clone(), ch.clone(), s.clone(), n(nb_erb / 2)]))?
                .with_input_fact(4, fact(&[one.clone(), ch, s, n(nb_erb)]))?
                .with_input_names(["emb", "e3", "e2", "e1", "e0"])
        })?;
        let df_dec = load(DF_DEC, |m, s| {
            let s = TDim::from(s.clone());
            m.with_input_fact(0, fact(&[one.clone(), s.clone(), n(n_hidden)]))?
                .with_input_fact(1, fact(&[one.clone(), n(conv_ch), s, n(nb_df)]))?
                .with_input_names(["emb", "c0"])
                .and_then(|mut m| {
                    m.select_outputs_by_name(["coefs"])?;
                    Ok(m)
                })
        })?;

        let st = DfState::new(sr, fft_size, hop_size, nb_erb, min_nb_erb_freqs, nb_df);
        if st.erb().iter().sum::<usize>() != n_freqs {
            anyhow::bail!("the ERB bands don't cover the spectrum");
        }
        let ring_len = df_order.max(lookahead);
        Ok(DeepFilter {
            enc,
            erb_dec,
            df_dec,
            st,
            nb_erb,
            nb_df,
            n_freqs,
            df_order,
            lookahead,
            alpha,
            ring: vec![Complex32::default(); ring_len * n_freqs],
            ring_len,
            head: 0,
            spec: vec![Complex32::default(); n_freqs],
            enh: vec![Complex32::default(); n_freqs],
            feat_erb: vec![0.; nb_erb],
            feat_cplx: vec![Complex32::default(); nb_df],
            feat_spec: vec![0.; 2 * nb_df],
            mask: vec![0.; nb_erb],
            coefs: vec![Complex32::default(); nb_df * df_order],
            skip_counter: 0,
            thresholds: Thresholds::FULL,
            presence: super::Presence::default(),
        })
    }

    #[cfg(test)]
    pub(crate) fn with_thresholds(mut self, t: Thresholds) -> Self {
        self.thresholds = t;
        self
    }

    /// Whether to apply the mask, a mask of zeros, and deep filtering, by the
    /// frame's local SNR.
    fn apply_stages(&self, lsnr: f32) -> (bool, bool, bool) {
        let t = self.thresholds;
        if lsnr < t.min_db {
            // Only noise: a zero mask.
            (false, true, false)
        } else if lsnr > t.max_db_erb {
            // Clean speech: nothing.
            (false, false, false)
        } else if lsnr > t.max_db_df {
            // A little noise: the mask only.
            (true, false, false)
        } else {
            // Noisy speech: the mask and deep filtering.
            (true, false, true)
        }
    }

    /// One frame of [`FRAME`] samples in, the frame [`DELAY`] samples before it
    /// out, its noise reduced to at most `lim` (the attenuation limit as a gain:
    /// 0 removes all the noise it can, 1 none) while it has a voice, and by
    /// `pause` (a gain) more while it hasn't (`noise::Presence`).
    pub(crate) fn process(&mut self, input: &[f32], output: &mut [f32], lim: f32, pause: f32) {
        // Nearly silent (below about -70 dBFS) for more than five frames: silence
        // out, and the model rests. (libDF starts counting again whenever a mask
        // goes on, so with every frame getting one it would never rest.)
        let e = input.iter().map(|x| x * x).sum::<f32>() / input.len().max(1) as f32;
        if e < 1e-7 {
            self.skip_counter += 1;
        } else {
            self.skip_counter = 0;
        }
        if self.skip_counter > 5 {
            output.fill(0.);
            return;
        }

        // The spectrum of this frame goes into the ring, over the oldest.
        self.st.analysis(input, &mut self.spec);
        let n_freqs = self.n_freqs;
        if let Some(slot) = self.ring.get_mut(self.head * n_freqs..(self.head + 1) * n_freqs) {
            slot.copy_from_slice(&self.spec);
        }
        self.head = (self.head + 1) % self.ring_len;

        let (apply_gains, apply_gain_zeros, apply_df) = self.run_model();

        // The frame `lookahead` back gets the mask; deep filtering replaces its
        // lowest bins.
        let noisy = ring_frame(&self.ring, self.head, n_freqs, self.lookahead);
        for (e, &x) in self.enh.iter_mut().zip(noisy) {
            *e = x;
        }
        if apply_gains {
            self.st.apply_mask(&mut self.enh, &self.mask);
        } else if apply_gain_zeros {
            self.enh.fill(Complex32::default());
        }
        if apply_df {
            self.deep_filter();
        }

        // Limit the attenuation: mix some of the noisy frame back in, less of
        // it where the frame has no voice.
        let noisy = ring_frame(&self.ring, self.head, n_freqs, self.lookahead);
        let energy = |x: &[Complex32]| x.iter().map(|c| c.norm_sqr()).sum::<f32>();
        let kept = energy(&self.enh) / energy(noisy).max(1e-20);
        let lim = self.presence.limit(kept, lim, pause);
        for (e, &x) in self.enh.iter_mut().zip(noisy) {
            *e = *e * (1. - lim) + x * lim;
        }
        self.st.synthesis(&mut self.enh, output);
    }

    /// Runs the encoder on this frame's features, then the decoders its local SNR
    /// calls for; fills `mask` and `coefs`. An error from tract leaves the frame
    /// unprocessed.
    fn run_model(&mut self) -> (bool, bool, bool) {
        let nb_df = self.nb_df;
        self.st.feat_erb(&self.spec, self.alpha, &mut self.feat_erb);
        let low = self.spec.get(..nb_df).unwrap_or(&[]);
        self.st.feat_cplx(low, self.alpha, &mut self.feat_cplx);
        let (re, im) = self.feat_spec.split_at_mut(nb_df);
        for ((r, i), c) in re.iter_mut().zip(im.iter_mut()).zip(&self.feat_cplx) {
            *r = c.re;
            *i = c.im;
        }
        // (false, false, false): the frame as it came in.
        self.try_run_model().unwrap_or_default()
    }

    fn try_run_model(&mut self) -> TractResult<(bool, bool, bool)> {
        let erb = Tensor::from_shape(&[1, 1, 1, self.nb_erb], &self.feat_erb)?;
        let spec = Tensor::from_shape(&[1, 2, 1, self.nb_df], &self.feat_spec)?;
        let mut enc = self.enc.run(tvec!(erb.into_tvalue(), spec.into_tvalue()))?;
        let lsnr = enc.pop().as_ref().and_then(first_f32).ok_or_else(|| anyhow::anyhow!("no lsnr"))?;
        let c0 = enc.pop().ok_or_else(|| anyhow::anyhow!("no c0"))?;
        let emb = enc.pop().ok_or_else(|| anyhow::anyhow!("no emb"))?;
        let stages @ (apply_gains, _, apply_df) = self.apply_stages(lsnr);
        if apply_gains {
            let (e3, e2, e1, e0) = match (enc.pop(), enc.pop(), enc.pop(), enc.pop()) {
                (Some(e3), Some(e2), Some(e1), Some(e0)) => (e3, e2, e1, e0),
                _ => anyhow::bail!("the encoder's outputs are missing"),
            };
            let m = self.erb_dec.run(tvec!(emb.clone(), e3, e2, e1, e0))?;
            let m = m.first().and_then(|m| m.as_plain_ram()).ok_or_else(|| anyhow::anyhow!("no mask"))?;
            let m = m.as_slice::<f32>()?;
            if m.len() != self.mask.len() {
                anyhow::bail!("the mask has {} bands", m.len());
            }
            self.mask.copy_from_slice(m);
        }
        if apply_df {
            let coefs = self.df_dec.run(tvec!(emb, c0))?;
            let coefs = coefs.first().and_then(|c| c.as_plain_ram()).ok_or_else(|| anyhow::anyhow!("no coefficients"))?;
            let coefs = coefs.as_slice::<f32>()?;
            if coefs.len() != 2 * self.coefs.len() {
                anyhow::bail!("{} coefficients", coefs.len());
            }
            for (c, pair) in self.coefs.iter_mut().zip(coefs.chunks_exact(2)) {
                if let [re, im] = *pair {
                    *c = Complex32::new(re, im);
                }
            }
        }
        Ok(stages)
    }

    /// Deep filtering: each of the lowest `nb_df` bins becomes the sum of the same
    /// bin over the last `df_order` noisy frames, each times its coefficient.
    fn deep_filter(&mut self) {
        let (nb_df, df_order, n_freqs) = (self.nb_df, self.df_order, self.n_freqs);
        for o in self.enh.iter_mut().take(nb_df) {
            *o = Complex32::default();
        }
        // Oldest frame first, as the coefficients are.
        for k in 0..df_order.min(self.ring_len) {
            let i = (self.head + k) % self.ring_len;
            let Some(frame) = self.ring.get(i * n_freqs..i * n_freqs + nb_df) else { continue };
            for ((o, &x), f) in self.enh.iter_mut().zip(frame).zip(0..) {
                if let Some(&c) = self.coefs.get(f * df_order + k) {
                    *o += x * c;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The input `tests/fixtures/deepfilter/` was made from: 0.4 s of a voice
    /// (a 140 Hz buzz with falling harmonics, gliding up, swelling in and out)
    /// in white noise, with noise alone before and after it.
    fn fixture_input() -> Vec<f32> {
        let mut seed = 0x9e37_79b9_u32;
        (0..40 * FRAME)
            .map(|i| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                let noise = (f64::from(seed) / f64::from(u32::MAX) - 0.5) * 0.02;
                let t = i as f64 / 48000.;
                let on = (t - 0.1).clamp(0., 0.2);
                let swell = (std::f64::consts::PI * on / 0.2).sin().powf(0.5);
                let phase = 2. * std::f64::consts::PI * (140. * t + 40. * t * t);
                let voice: f64 = (1..=24).map(|k| (f64::from(k) * phase).sin() / f64::from(k)).sum();
                (noise + 0.08 * swell * voice) as f32
            })
            .collect()
    }

    /// DeepFilterNet's own program on [`fixture_input`], with an attenuation limit
    /// of 18 dB and the thresholds Candela runs (`tests/fixtures/deepfilter/`).
    #[test]
    fn it_matches_libdf() {
        let want: Vec<f32> = include_bytes!("../../../tests/fixtures/deepfilter/libdf-a18.f32")
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .collect();
        let input = fixture_input();
        assert_eq!(want.len(), input.len());
        let mut df = DeepFilter::new().unwrap();
        let mut out = vec![0f32; input.len()];
        for (i, o) in input.chunks_exact(FRAME).zip(out.chunks_exact_mut(FRAME)) {
            df.process(i, o, 10f32.powf(-18. / 20.), 1.);
        }
        let worst = out.iter().zip(&want).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
        let error: f32 = out.iter().zip(&want).map(|(a, b)| (a - b) * (a - b)).sum();
        let below = 10. * (want.iter().map(|v| v * v).sum::<f32>() / error.max(1e-30)).log10();
        eprintln!("libDF and Candela at most {worst:.1e} apart, the difference {below:.0} dB below the signal");
        assert!(worst < 1e-5 && below > 90., "{worst:e} {below}");
    }

    #[test]
    fn every_frame_gets_the_whole_model() {
        // The model's estimate stays within -15 and 35 dB, so with the program's
        // thresholds every frame gets the mask and the deep filter; the library's
        // would silence a frame at -12 dB and skip the deep filter at 25 dB.
        let df = DeepFilter::new().unwrap();
        for lsnr in [-15., -12., 0., 25., 35.] {
            assert_eq!(df.apply_stages(lsnr), (true, false, true));
        }
        let library = DeepFilter::new().unwrap().with_thresholds(Thresholds::LIBRARY);
        assert_eq!(library.apply_stages(-12.), (false, true, false));
        assert_eq!(library.apply_stages(25.), (true, false, false));
    }

    #[test]
    fn the_configuration_is_read() {
        let ini = Ini(CONFIG);
        assert_eq!(ini.get("df", "sr"), Some("48000"));
        assert_eq!(ini.get("deepfilternet", "conv_lookahead"), Some("2"));
        assert_eq!(ini.get("train", "model"), Some("deepfilternet3"));
        assert_eq!(ini.get("df", "conv_lookahead"), None);
        assert_eq!(ini.num::<usize>(&["df", "deepfilternet"], "df_order").unwrap(), 5);
        assert_eq!(calc_norm_alpha(48000, 480, 1.), 0.99);
    }

    /// A tone in white noise, 48 kHz.
    fn noisy(frames: usize) -> Vec<f32> {
        let mut seed = 0x2545_f491_u32;
        (0..frames * FRAME)
            .map(|i| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                let noise = (seed as f32 / u32::MAX as f32 - 0.5) * 0.1;
                noise + 0.2 * (i as f32 * 2. * std::f32::consts::PI * 440. / 48000.).sin()
            })
            .collect()
    }

    #[test]
    fn the_model_loads_and_keeps_its_delay() {
        let mut df = DeepFilter::new().unwrap();
        let input = noisy(40);
        let mut out = vec![0f32; input.len()];
        // An attenuation limit of 0 dB gives the input back, three frames late.
        for (i, o) in input.chunks(FRAME).zip(out.chunks_mut(FRAME)) {
            df.process(i, o, 1., 1.);
        }
        for n in DELAY..out.len() {
            assert!((out[n] - input[n - DELAY]).abs() < 1e-4, "{n}: {} vs {}", out[n], input[n - DELAY]);
        }
        // Without a limit, noise alone goes away (an error from the model would
        // leave it as it is).
        let mut df = DeepFilter::new().unwrap();
        let noise: Vec<f32> = input.iter().enumerate().map(|(i, x)| x - 0.2 * (i as f32 * 2. * std::f32::consts::PI * 440. / 48000.).sin()).collect();
        for (i, o) in noise.chunks(FRAME).zip(out.chunks_mut(FRAME)) {
            df.process(i, o, 0., 1.);
        }
        let power = |x: &[f32]| x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32;
        let tail = 20 * FRAME;
        let reduction = 10. * (power(&noise[tail..]) / power(&out[tail..]).max(1e-20)).log10();
        eprintln!("white noise reduced by {reduction:.1} dB");
        assert!(reduction > 20., "{reduction}");
    }
}
