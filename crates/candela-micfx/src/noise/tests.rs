//! Noise removal against known signals: a voice-like sound with pauses, and
//! white noise under it.

use crate::engine::Engine;
use crate::settings::{NoiseMode, Settings};

const RATE: u32 = 48000;

/// A small random generator, so the tests don't depend on a crate.
pub(crate) struct Rng(u64);

impl Rng {
    pub(crate) fn new(seed: u64) -> Self {
        Rng(seed.max(1))
    }

    /// Uniform in [-1, 1).
    pub(crate) fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 40) as f32 / (1u64 << 24) as f32) * 2. - 1.
    }
}

/// White noise of `rms` (linear).
pub(crate) fn white(n: usize, rms: f32, seed: u64) -> Vec<f32> {
    let mut r = Rng::new(seed);
    // Uniform noise in [-a, a] has an RMS of a / sqrt(3).
    let a = rms * 3f32.sqrt();
    (0..n).map(|_| r.next() * a).collect()
}

/// Whether sample `i` is inside a "syllable" of [`voice`]: 300 ms of sound, then
/// 200 ms of pause.
pub(crate) fn speaking(i: usize) -> bool {
    i % (RATE as usize / 2) < (RATE as usize * 3 / 10)
}

/// A voice-like sound: a buzz at 110-190 Hz (its pitch gliding) with harmonics up
/// to 5 kHz shaped by three formants that move from syllable to syllable, in
/// syllables of 300 ms with 200 ms pauses, at `rms` while sounding.
pub(crate) fn voice(n: usize, rms: f32) -> Vec<f32> {
    let rate = RATE as f32;
    let formants = [[700., 1200., 2600.], [300., 2300., 3000.], [500., 900., 2400.], [400., 1900., 2600.]];
    let mut phase = 0f32;
    let mut out: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f32 / rate;
            let syllable = i / (RATE as usize / 2);
            let f0 = 150. + 40. * (t * 2.1).sin() + 10. * (t * 5.3).sin();
            phase = (phase + f0 / rate).fract();
            if !speaking(i) {
                return 0.;
            }
            let f = formants[syllable % formants.len()];
            // A short fade at each end of the syllable.
            let pos = (i % (RATE as usize / 2)) as f32 / rate;
            let env = (pos / 0.02).min(1.) * ((0.3 - pos) / 0.02).clamp(0., 1.);
            let mut s = 0.;
            let mut h = 1.;
            while h * f0 < 5000. {
                let fh = h * f0;
                let shape: f32 = f.iter().map(|&fc| 1. / (1. + ((fh - fc) / (fc * 0.12)).powi(2))).sum::<f32>() + 0.05;
                s += (std::f32::consts::TAU * phase * h).sin() * shape / h.sqrt();
                h += 1.;
            }
            s * env
        })
        .collect();
    // Scale to `rms` over the sounding parts.
    let (sum, count) = out.iter().enumerate().filter(|(i, _)| speaking(*i)).fold((0f64, 0usize), |(s, c), (_, v)| (s + (*v as f64).powi(2), c + 1));
    let k = rms / ((sum / count.max(1) as f64).sqrt() as f32).max(1e-9);
    out.iter_mut().for_each(|v| *v *= k);
    out
}

#[cfg(any(feature = "rnnoise", feature = "deepfilter"))]
pub(crate) fn rms_db(x: &[f32]) -> f64 {
    let p = x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len().max(1) as f64;
    10. * p.max(1e-30).log10()
}

/// Settings with only noise removal on, as deep in pauses as in speech, without
/// the expander: the remover alone.
pub(crate) fn only_noise(mode: NoiseMode, reduction_db: f32) -> Settings {
    let mut s = Settings::off();
    s.noise.mode = mode;
    s.noise.reduction_db = reduction_db;
    s.noise.pause_db = 0.;
    s.noise.expand_db = 0.;
    s
}

/// `input` through an engine with `settings`, in 10 ms blocks, the output moved
/// back by the engine's latency so it lines up with the input.
pub(crate) fn run(settings: &Settings, input: &[f32]) -> Vec<f32> {
    let (mut e, _h) = Engine::new(RATE, settings).unwrap();
    let lat = e.latency();
    let mut x = input.to_vec();
    x.extend(std::iter::repeat_n(0., lat));
    for block in x.chunks_mut(480) {
        e.process(block);
    }
    x.split_off(lat)
}

/// The samples of `x` in the pauses (`speaking == false`) or the syllables, away
/// from their edges, after the first second.
#[cfg(any(feature = "rnnoise", feature = "deepfilter"))]
pub(crate) fn parts(x: &[f32], sounding: bool) -> Vec<f32> {
    let edge = RATE as usize / 20;
    x.iter()
        .enumerate()
        .filter(|(i, _)| *i > RATE as usize && speaking(*i) == sounding && speaking(i + edge) == sounding && speaking(i.saturating_sub(edge)) == sounding)
        .map(|(_, v)| *v)
        .collect()
}

#[cfg(any(feature = "rnnoise", feature = "deepfilter"))]
fn db(x: f32) -> f32 {
    10f32.powf(x / 20.)
}

/// A voice-like sound at -20 dBFS with white noise 25 dB under it, the noise, and
/// the sound alone.
#[cfg(any(feature = "rnnoise", feature = "deepfilter"))]
fn noisy_voice(seconds: usize) -> (Vec<f32>, Vec<f32>, Vec<f32>) {
    let n = RATE as usize * seconds;
    let v = voice(n, 0.1);
    let noise = white(n, 0.1 * db(-25.), 7);
    let noisy = v.iter().zip(&noise).map(|(a, b)| a + b).collect();
    (noisy, noise, v)
}

/// How far the noise in the pauses came down, dB.
#[cfg(any(feature = "rnnoise", feature = "deepfilter"))]
fn reduction(noise: &[f32], out: &[f32]) -> f64 {
    rms_db(&parts(noise, false)) - rms_db(&parts(out, false))
}

#[cfg(feature = "deepfilter")]
#[test]
fn strong_removal_turns_noise_down_by_the_reduction_asked_and_keeps_a_clean_voice() {
    let (noisy, noise, v) = noisy_voice(3);
    // Every frame goes through the whole model, as DeepFilterNet's own program
    // runs it: the white noise between the syllables comes down by what is
    // asked up to about 12 dB, and past that as far as the model's own mask
    // takes it (13 to 16 dB here; real room noise comes down by 17.5 dB of 18).
    // The voice stays, within 0.5 dB (with libDF's shortcuts, which silence
    // frames it rates below -10 dB, this one lost 6 to 8 dB).
    for (r, min, max) in [(6., 4.5, 6.5), (12., 9., 12.5), (24., 13., 16.5), (60., 13., 18.)] {
        let out = run(&only_noise(NoiseMode::Strong, r), &noisy);
        let down = reduction(&noise, &out);
        assert!(down > min && down < max, "{r} dB asked, {down:.1} dB");
        let kept = rms_db(&parts(&out, true)) - rms_db(&parts(&v, true));
        assert!(kept.abs() < 0.5, "{kept:.1}");
    }
    let clean = run(&only_noise(NoiseMode::Strong, 60.), &v);
    assert!((rms_db(&parts(&clean, true)) - rms_db(&parts(&v, true))).abs() < 0.5);
}

#[cfg(feature = "rnnoise")]
#[test]
fn light_removal_turns_noise_down_as_far_as_rnnoise_goes_and_keeps_the_voice() {
    let (noisy, noise, v) = noisy_voice(3);
    // RNNoise alone takes white noise down by about 20 dB: up to there the
    // reduction asked is roughly what comes out.
    for (r, min, max) in [(6., 4.5, 7.), (12., 9., 13.), (24., 15., 25.)] {
        let out = run(&only_noise(NoiseMode::Light, r), &noisy);
        let down = reduction(&noise, &out);
        assert!(down > min && down < max, "{r} dB asked, {down:.1} dB");
        let kept = rms_db(&parts(&out, true)) - rms_db(&parts(&v, true));
        assert!(kept.abs() < 1., "{kept:.1}");
    }
    let clean = run(&only_noise(NoiseMode::Light, 60.), &v);
    assert!((rms_db(&parts(&clean, true)) - rms_db(&parts(&v, true))).abs() < 0.5);
}

#[cfg(feature = "deepfilter")]
#[test]
fn the_pauses_go_deeper_and_the_voice_keeps_its_reduction() {
    // Real room noise would come down further; white noise is the hardest case
    // for the model, and still the pauses' removal takes it a good way more.
    // Two seconds of words, then a second of noise alone.
    let (mut noisy, noise, v) = noisy_voice(3);
    let words = RATE as usize * 2;
    for (x, n) in noisy.iter_mut().zip(&noise).skip(words) {
        *x = *n;
    }
    let mut s = only_noise(NoiseMode::Strong, 12.);
    let flat = run(&s, &noisy);
    s.noise.pause_db = 24.;
    let deeper = run(&s, &noisy);
    let alone = |x: &[f32]| rms_db(&x[words + RATE as usize / 2..]);
    let (a, b) = (alone(&noise) - alone(&flat), alone(&noise) - alone(&deeper));
    assert!(b > a + 15., "{a:.1} dB, with the pauses' {b:.1} dB");
    // The voice: as it was, within 0.5 dB.
    let kept = rms_db(&parts(&deeper[..words], true)) - rms_db(&parts(&v[..words], true));
    assert!(kept.abs() < 0.5, "{kept:.1}");
}

#[cfg(feature = "deepfilter")]
#[test]
fn the_expander_takes_the_pauses_further_and_leaves_the_voice() {
    // Medium's remover, with and without the expander: two seconds of words,
    // white noise 25 dB under them, then a second of the noise alone.
    let (mut noisy, noise, v) = noisy_voice(3);
    let words = RATE as usize * 2;
    for (x, n) in noisy.iter_mut().zip(&noise).skip(words) {
        *x = *n;
    }
    let mut s = only_noise(NoiseMode::Strong, 24.);
    s.noise.pause_db = 24.;
    let without = run(&s, &noisy);
    s.noise.expand_db = 25.;
    let with = run(&s, &noisy);
    let alone = |x: &[f32]| rms_db(&x[words + RATE as usize / 2..]);
    let more = alone(&without) - alone(&with);
    assert!(more > 20., "{more:.1} dB more");
    // The syllables come through as they did, within 0.5 dB ...
    let kept = rms_db(&parts(&with[..words], true)) - rms_db(&parts(&without[..words], true));
    assert!(kept.abs() < 0.5, "{kept:.1}");
    // ... and a clean voice as it went in.
    let clean = run(&s, &v);
    let kept = rms_db(&parts(&clean, true)) - rms_db(&parts(&v, true));
    assert!(kept.abs() < 0.5, "{kept:.1}");
}

/// A 16-bit mono WAV file of `tests/fixtures/speech/`.
#[cfg(feature = "deepfilter")]
fn speech(name: &str) -> Vec<f32> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/speech").join(name);
    let bytes = std::fs::read(&path).unwrap();
    let data = bytes.windows(4).position(|w| w == b"data").unwrap() + 8;
    bytes[data..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.).collect()
}

#[cfg(feature = "deepfilter")]
#[test]
fn a_quiet_voice_is_driven_into_the_remover_and_comes_out_at_its_own_level() {
    // Real speech at -46 dBFS while speaking (a microphone turned well down),
    // white noise 25 dB under it, twice over: once the drive has found the
    // voice, the words come out at their level and the noise well down. (A
    // voice that quiet, undriven, loses 2 to 6 dB of its spectrum to
    // DeepFilterNet: `examples/measure.rs levels`.)
    let mut v = speech("voice-a.wav");
    v.extend(speech("voice-a.wav"));
    let frames: Vec<f64> = v.chunks(480).map(rms_db).collect();
    let top = frames.iter().copied().fold(f64::MIN, f64::max);
    let loud = |i: usize| frames[i] > top - 20.;
    let speaking: Vec<usize> = (0..frames.len()).filter(|&i| loud(i)).collect();
    let level = 10. * (speaking.iter().map(|&i| 10f64.powf(frames[i] / 10.)).sum::<f64>() / speaking.len() as f64).log10();
    let k = db((-46. - level) as f32);
    v.iter_mut().for_each(|x| *x *= k);
    let noise = white(v.len(), db(-46. - 25.), 9);
    let noisy: Vec<f32> = v.iter().zip(&noise).map(|(a, b)| a + b).collect();
    let mut s = only_noise(NoiseMode::Strong, 24.);
    s.noise.pause_db = 24.;
    s.noise.expand_db = 25.;
    let out = run(&s, &noisy);
    let second = v.len() / 2 / 480;
    let pick = |x: &[f32], words: bool| -> Vec<f32> {
        (second..frames.len()).filter(|&i| loud(i) == words && (words || frames[i] < top - 40.)).flat_map(|i| x[i * 480..(i * 480 + 480).min(x.len())].to_vec()).collect()
    };
    let kept = rms_db(&pick(&out, true)) - rms_db(&pick(&v, true));
    assert!(kept.abs() < 1., "{kept:.1}");
    // White noise is the hardest for the model: 22 dB here, fans 40 and more.
    let down = rms_db(&pick(&noise, false)) - rms_db(&pick(&out, false));
    assert!(down > 18., "{down:.1}");
}

/// What's left of `v` after taking `out` from it, relative to `v`, in dB: very
/// low only if `out` lines up with `v` to the sample.
#[cfg(any(feature = "rnnoise", feature = "deepfilter"))]
fn residual(v: &[f32], out: &[f32]) -> f64 {
    let d: Vec<f32> = parts(v, true).iter().zip(parts(out, true)).map(|(a, b)| a - b).collect();
    rms_db(&d) - rms_db(&parts(v, true))
}

#[test]
fn each_path_lines_up_with_the_reported_latency() {
    let v = voice(RATE as usize * 2, 0.1);
    // Dry: exact.
    assert_eq!(run(&only_noise(NoiseMode::Off, 24.), &v), v);
    #[cfg(feature = "deepfilter")]
    {
        // A clean voice comes through DeepFilterNet nearly as it went in (32 dB
        // apart); one sample off would leave far more (see below).
        let r = residual(&v, &run(&only_noise(NoiseMode::Strong, 24.), &v));
        assert!(r < -25., "{r:.1}");
    }
    #[cfg(feature = "rnnoise")]
    {
        // RNNoise changes it a little, but one sample off would leave far more.
        let r = residual(&v, &run(&only_noise(NoiseMode::Light, 24.), &v));
        assert!(r < -25., "{r:.1}");
        let mut late = vec![0.; 1];
        late.extend_from_slice(&v[..v.len() - 1]);
        assert!(residual(&v, &late) > -15.);
    }
}

/// A stand-in remover: one frame late, halving the sound, until told to fail
/// (its output not numbers, or silence).
pub(crate) struct Fake {
    last: Vec<f32>,
    pub(crate) fail: Option<super::Fault>,
}

impl Fake {
    pub(crate) fn new(fail: Option<super::Fault>) -> Box<Fake> {
        Box::new(Fake { last: vec![0.; super::FRAME], fail })
    }
}

impl super::Remover for Fake {
    const DELAY: usize = super::FRAME;
    fn voice(&self) -> f32 {
        1.
    }
    fn process(&mut self, input: &[f32], output: &mut [f32], _lim: f32, _pause: f32) {
        for ((o, l), &x) in output.iter_mut().zip(self.last.iter_mut()).zip(input) {
            *o = match self.fail {
                Some(super::Fault::NotANumber) => f32::NAN,
                Some(super::Fault::Silent) => 0.,
                None => *l * 0.5,
            };
            *l = x;
        }
    }
}

mod watch {
    use super::super::{BROKEN_SILENT_FRAMES, Counters, Fault, NoiseStage};
    use super::*;
    use std::sync::Arc;

    type Stage = NoiseStage<Fake, Fake>;

    fn stage(mode: NoiseMode, fail: Option<Fault>) -> (Stage, Arc<Counters>) {
        let counters = Arc::new(Counters::default());
        let mut s = Stage::new(RATE, &only_noise(mode, 24.).noise, counters.clone());
        assert!(s.give_light(Fake::new(fail), false).is_none());
        assert!(s.give_strong(Fake::new(fail), false).is_none());
        (s, counters)
    }

    fn feed(s: &mut Stage, x: &[f32]) -> Vec<f32> {
        let mut y = x.to_vec();
        for b in y.chunks_mut(480) {
            s.process(b);
        }
        y
    }

    #[test]
    fn a_working_remover_is_counted_and_never_broken() {
        let (mut s, c) = stage(NoiseMode::Strong, None);
        let out = feed(&mut s, &white(RATE as usize, 0.1, 1));
        assert_eq!(c.frames.load(std::sync::atomic::Ordering::Relaxed), 100);
        assert_eq!((c.runs(NoiseMode::Strong), c.runs(NoiseMode::Light)), (100, 0));
        assert_eq!(c.broken(NoiseMode::Strong), None);
        assert_eq!(s.running(), Some(NoiseMode::Strong));
        assert!(out.iter().all(|v| v.is_finite()));
        // Digital silence in between doesn't count against it.
        feed(&mut s, &vec![0.; RATE as usize]);
        feed(&mut s, &white(RATE as usize / 2, 0.1, 2));
        assert_eq!(c.broken(NoiseMode::Strong), None);
    }

    #[test]
    fn a_remover_that_puts_out_no_numbers_is_never_heard_and_is_taken_out() {
        let (mut s, c) = stage(NoiseMode::Light, Some(Fault::NotANumber));
        let input = white(RATE as usize, 0.1, 3);
        let out = feed(&mut s, &input);
        // Nothing that isn't a number leaves the stage …
        assert!(out.iter().all(|v| v.is_finite()));
        // … it is broken, and the stage is back on the dry sound.
        assert_eq!(c.broken(NoiseMode::Light), Some(Fault::NotANumber));
        assert_eq!(s.running(), None);
        let lat = NoiseStage::latency(RATE).max(2 * 480);
        let out = feed(&mut s, &input);
        assert!(out[lat..].iter().zip(&input).all(|(a, b)| a.is_finite() && b.is_finite()));
        assert!(out[lat..].iter().any(|v| v.abs() > 0.05), "the dry sound comes through");
        let runs = c.runs(NoiseMode::Light);
        feed(&mut s, &input);
        assert_eq!(c.runs(NoiseMode::Light), runs, "a broken remover stops once faded out");
    }

    #[test]
    fn a_remover_silent_on_sound_is_taken_out_and_a_new_one_replaces_it() {
        let (mut s, c) = stage(NoiseMode::Strong, Some(Fault::Silent));
        // Under half a second of it isn't enough.
        feed(&mut s, &white(480 * (BROKEN_SILENT_FRAMES as usize - 5), 0.1, 4));
        assert_eq!(c.broken(NoiseMode::Strong), None);
        feed(&mut s, &white(RATE as usize, 0.1, 5));
        assert_eq!(c.broken(NoiseMode::Strong), Some(Fault::Silent));
        // A new one: taken in place of the broken one, which comes back.
        let old = s.give_strong(Fake::new(None), true);
        assert!(old.is_some_and(|o| o.fail == Some(Fault::Silent)));
        assert_eq!(c.broken(NoiseMode::Strong), None);
        let input = white(RATE as usize, 0.1, 6);
        feed(&mut s, &input);
        assert_eq!(s.running(), Some(NoiseMode::Strong));
        assert_eq!(c.broken(NoiseMode::Strong), None);
        // A working one that is heard isn't replaced: the new one comes back.
        let back = s.give_strong(Fake::new(Some(Fault::NotANumber)), true);
        assert!(back.is_some_and(|b| b.fail == Some(Fault::NotANumber)));
        assert_eq!(s.running(), Some(NoiseMode::Strong));
    }
}

