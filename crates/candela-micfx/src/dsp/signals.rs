//! Synthetic speech and clicks for the tests: vowels made the way a voice makes
//! them (a train of glottal pulses through formant resonators, so their
//! prediction error has the sharp pulses real speech has), sibilants, plosives
//! with their closure, burst and aspiration, and clicks like a key's or a mouse
//! button's (a sharp impulse ringing in a few high resonances).

use crate::noise::tests::Rng;

/// One part of an utterance.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Part {
    /// Nothing (the background noise the test adds).
    Pause(f32),
    /// A vowel: length (ms), pitch from and to (Hz), its formants (Hz), and its
    /// level (dB RMS while steady).
    Vowel { ms: f32, from: f32, to: f32, formants: [f32; 3], db: f32 },
    /// A vowel in creaky voice: irregular pulses at about `hz`.
    Creak { ms: f32, hz: f32, db: f32 },
    /// An "s" (or "sh" with `low` true): hiss in a band, rising and falling over
    /// 20 ms.
    Sibilant { ms: f32, db: f32, low: bool },
    /// A "t", "k" or "p": 40 ms of closure, a 10 ms burst (its peak at `db`
    /// dBFS) above `hz`, then 25 ms of aspiration 12 dB down.
    Plosive { db: f32, hz: f32 },
}

/// A second-order section, for the resonators and band filters.
struct Section {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

impl Section {
    fn resonator(rate: f64, hz: f64, bandwidth: f64) -> Self {
        let r = (-std::f64::consts::PI * bandwidth / rate).exp();
        let w = std::f64::consts::TAU * hz / rate;
        let a1 = -2. * r * w.cos();
        let a2 = r * r;
        // Unity gain at DC.
        Section { b: [1. + a1 + a2, 0., 0.], a: [a1, a2], z: [0.; 2] }
    }

    fn pass(rate: f64, hz: f64, high: bool) -> Self {
        let w = std::f64::consts::TAU * hz.min(rate * 0.45) / rate;
        let alpha = w.sin() / std::f64::consts::SQRT_2;
        let cos = w.cos();
        let a0 = 1. + alpha;
        let (b0, b1) = if high { ((1. + cos) / 2., -(1. + cos)) } else { ((1. - cos) / 2., 1. - cos) };
        Section { b: [b0 / a0, b1 / a0, b0 / a0], a: [-2. * cos / a0, (1. - alpha) / a0], z: [0.; 2] }
    }

    fn run(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

fn scale_to(x: &mut [f64], db: f32, steady: std::ops::Range<usize>) {
    let part = &x[steady.start.min(x.len())..steady.end.min(x.len())];
    let rms = (part.iter().map(|v| v * v).sum::<f64>() / part.len().max(1) as f64).sqrt();
    let k = 10f64.powf(db as f64 / 20.) / rms.max(1e-12);
    x.iter_mut().for_each(|v| *v *= k);
}

/// A raised-cosine rise over `rise` samples and fall over `fall`.
fn envelope(i: usize, n: usize, rise: usize, fall: usize) -> f64 {
    let up = if i < rise { 0.5 - 0.5 * (std::f64::consts::PI * i as f64 / rise as f64).cos() } else { 1. };
    let left = n - i;
    let down = if left < fall { 0.5 - 0.5 * (std::f64::consts::PI * left as f64 / fall as f64).cos() } else { 1. };
    up * down
}

fn vowel(rate: f64, n: usize, pulses: &mut dyn FnMut(usize) -> bool, formants: [f32; 3], db: f32) -> Vec<f64> {
    let mut sections: Vec<Section> = formants.iter().zip([70., 100., 140.]).map(|(&f, bw)| Section::resonator(rate, f as f64, bw)).collect();
    sections.push(Section::resonator(rate, 3500f64.min(rate * 0.4), 250.));
    let mut tilt = 0.;
    let mut x: Vec<f64> = (0..n)
        .map(|i| {
            // A glottal closure: a sharp negative pulse; a gentle tilt.
            let e = if pulses(i) { -1. } else { 0. };
            tilt = 0.7 * tilt + e;
            let mut y = tilt - 0.5 * e;
            for s in sections.iter_mut() {
                y = s.run(y);
            }
            y * envelope(i, n, (rate * 0.015) as usize, (rate * 0.04) as usize)
        })
        .collect();
    scale_to(&mut x, db, n / 4..n * 3 / 4);
    x
}

/// An utterance of `parts` at `rate`, and where each part is (start, end).
pub(crate) fn speech(rate: u32, parts: &[Part], seed: u64) -> (Vec<f32>, Vec<(usize, usize)>) {
    let r = rate as f64;
    let ms = |m: f32| (r * m as f64 / 1000.) as usize;
    let mut rng = Rng::new(seed);
    let mut out: Vec<f64> = Vec::new();
    let mut spans = Vec::new();
    for &part in parts {
        let start = out.len();
        match part {
            Part::Pause(m) => out.extend(std::iter::repeat_n(0., ms(m))),
            Part::Vowel { ms: m, from, to, formants, db } => {
                let n = ms(m);
                let mut phase = 0f64;
                let mut pulses = |i: usize| {
                    let f0 = from as f64 + (to - from) as f64 * i as f64 / n as f64;
                    phase += f0 / r;
                    if phase >= 1. {
                        phase -= 1.;
                        true
                    } else {
                        false
                    }
                };
                out.extend(vowel(r, n, &mut pulses, formants, db));
            }
            Part::Creak { ms: m, hz, db } => {
                let n = ms(m);
                let mut next = 0usize;
                let mut jitter = Rng::new(seed ^ 0x5eed);
                let mut pulses = |i: usize| {
                    if i >= next {
                        next = i + (r / hz as f64 * (1. + 0.3 * jitter.next() as f64)) as usize;
                        true
                    } else {
                        false
                    }
                };
                out.extend(vowel(r, n, &mut pulses, [500., 1400., 2500.], db));
            }
            Part::Sibilant { ms: m, db, low } => {
                let n = ms(m);
                let (lo, hi) = if low { (2000., 6000.) } else { (4000., 9000.) };
                let (mut a, mut b) = (Section::pass(r, lo, true), Section::pass(r, hi, false));
                let mut x: Vec<f64> = (0..n).map(|i| b.run(a.run(rng.next() as f64)) * envelope(i, n, ms(20.), ms(20.))).collect();
                scale_to(&mut x, db, n / 4..n * 3 / 4);
                out.extend(x);
            }
            Part::Plosive { db, hz } => {
                out.extend(std::iter::repeat_n(0., ms(40.)));
                let mut high = Section::pass(r, hz as f64, true);
                let burst: Vec<f64> = (0..ms(10.)).map(|i| high.run(rng.next() as f64) * (-(i as f64) / (r * 0.003)).exp()).collect();
                let peak = burst.iter().fold(0f64, |m, v| m.max(v.abs()));
                let k = 10f64.powf(db as f64 / 20.) / peak.max(1e-12);
                out.extend(burst.iter().map(|v| v * k));
                let mut air = Section::pass(r, 1000., true);
                let n = ms(25.);
                let level = 10f64.powf((db - 12.) as f64 / 20.) / 3f64.sqrt();
                out.extend((0..n).map(|i| air.run(rng.next() as f64) * level * envelope(i, n, 1, ms(10.))));
            }
        }
        spans.push((start, out.len()));
    }
    (out.iter().map(|&v| v as f32).collect(), spans)
}

/// A click, `ms` long, its peak at `peak`: a key's (`bright` false: a thud ringing
/// at 2-5 kHz) or a mouse button's (`bright` true: a tick at 4-9 kHz).
pub(crate) fn click(rate: u32, peak: f32, bright: bool, seed: u64) -> Vec<f32> {
    let r = rate as f64;
    let n = (r * 0.006) as usize;
    let mut rng = Rng::new(seed);
    let (freqs, decay): ([f64; 3], f64) = if bright { ([4200., 6100., 8700.], 0.00035) } else { ([1900., 3100., 4700.], 0.0006) };
    let mut x: Vec<f64> = (0..n)
        .map(|i| {
            let t = i as f64 / r;
            let ring: f64 = freqs.iter().enumerate().map(|(k, &f)| (std::f64::consts::TAU * f.min(r * 0.45) * t + k as f64).sin() * (-t / (decay * (1. + k as f64 * 0.3))).exp()).sum();
            let snap = if t < 0.0002 { rng.next() as f64 * 2. } else { 0. };
            ring + snap
        })
        .collect();
    let top = x.iter().fold(0f64, |m, v| m.max(v.abs()));
    x.iter_mut().for_each(|v| *v *= peak as f64 / top);
    x.iter().map(|&v| v as f32).collect()
}

/// `x` with `y` added from `at`.
pub(crate) fn add(x: &mut [f32], y: &[f32], at: usize) {
    for (a, b) in x.iter_mut().skip(at).zip(y) {
        *a += b;
    }
}

pub(crate) fn db(x: f32) -> f32 {
    10f32.powf(x / 20.)
}

/// Energy of `x` in dB (relative to full scale).
pub(crate) fn energy_db(x: impl Iterator<Item = f32>) -> f64 {
    10. * x.map(|v| (v as f64).powi(2)).sum::<f64>().max(1e-30).log10()
}

/// Three words over background noise at `noise_db`: a quiet "s" into a vowel
/// and a "t"; a "p" into a vowel, another "p" and a vowel fading to a whisper;
/// a creaky "uh". Returns the sound and where each word is.
pub(crate) fn words(rate: u32, noise_db: f32) -> (Vec<f32>, Vec<(usize, usize)>) {
    use Part::*;
    let parts = [
        Pause(1500.),
        Sibilant { ms: 120., db: -42., low: false },
        Vowel { ms: 220., from: 120., to: 105., formants: [700., 1200., 2600.], db: -24. },
        Plosive { db: -26., hz: 2500. },
        Pause(700.),
        Plosive { db: -24., hz: 500. },
        Vowel { ms: 180., from: 200., to: 190., formants: [800., 1300., 2600.], db: -22. },
        Plosive { db: -28., hz: 500. },
        Vowel { ms: 250., from: 190., to: 150., formants: [800., 1300., 2600.], db: -40. },
        Pause(700.),
        Creak { ms: 250., hz: 40., db: -34. },
        Pause(700.),
    ];
    let (mut x, spans) = speech(rate, &parts, 3);
    let noise = crate::noise::tests::white(x.len(), db(noise_db), 5);
    add(&mut x, &noise, 0);
    // A plosive starts with its closure, which is silence.
    let closure = rate as usize * 40 / 1000;
    let words = vec![(spans[1].0, spans[3].1), (spans[5].0 + closure, spans[8].1), spans[10]];
    (x, words)
}
