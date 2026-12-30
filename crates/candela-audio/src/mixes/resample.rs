//! A band-limited fractional resampler: a windowed sinc (Kaiser window, 64 taps,
//! read from a table of 256 phases with linear interpolation between them) whose
//! step can change on every call. It converts a channel's rate to the
//! microphone's and carries drift control's small corrections (section 8.2 of
//! docs/protocols/windows-audio-mixes.md: at least 32 taps; linear interpolation
//! would dull the highs and fold noise into the audible range).
//!
//! The step is the number of input frames per output frame: the input rate over
//! the output rate, times 1 plus the correction. The filter's cutoff is set once,
//! for the step it is made for, a little below the lower of the two Nyquist
//! frequencies, so going down in rate doesn't fold the highs back.

/// Taps of the filter: 32 input frames on each side of the output's position.
pub const TAPS: usize = 64;
const HALF: usize = TAPS / 2;
/// Rows of the table: the filter at this many fractional positions (and one
/// more, for interpolating past the last).
const PHASES: usize = 256;
/// The Kaiser window's shape: about 80 dB of stop band.
const BETA: f64 = 8.0;
/// The cutoff, as a share of the lower Nyquist frequency (22 kHz at 48 kHz).
const CUTOFF: f64 = 0.92;
/// Consumed input is dropped once this many frames of it pile up at the front.
const COMPACT: usize = 4096;

/// One resampler for interleaved frames of a fixed channel count.
pub struct Resampler {
    channels: usize,
    /// (PHASES + 1) rows of TAPS coefficients.
    table: Vec<f32>,
    /// Input frames, interleaved; the first HALF − 1 are history.
    input: Vec<f32>,
    /// Where the next output frame lies in `input`, in frames.
    pos: f64,
    /// One row, interpolated for the output frame being made.
    row: [f32; TAPS],
}

impl Resampler {
    /// A resampler for `channels` channels whose step stays near `step` (input
    /// frames per output frame).
    pub fn new(channels: usize, step: f64) -> Resampler {
        let mut r = Resampler {
            channels: channels.max(1),
            table: table(cutoff(step)),
            input: Vec::new(),
            pos: 0.0,
            row: [0.0; TAPS],
        };
        r.reset();
        r
    }

    /// Forgets the input: what comes next starts from silence.
    pub fn reset(&mut self) {
        self.input.clear();
        self.input.resize((HALF - 1) * self.channels, 0.0);
        self.pos = (HALF - 1) as f64;
    }

    /// Appends interleaved input frames (a partial frame at the end is dropped).
    pub fn push(&mut self, samples: &[f32]) {
        let whole = samples.len() - samples.len() % self.channels;
        self.input.extend_from_slice(&samples[..whole]);
    }

    /// Input frames from the next output's position on: what drift control
    /// measures (the FIFO's fill as far as it reached the resampler).
    pub fn buffered(&self) -> f64 {
        (self.input.len() / self.channels) as f64 - self.pos
    }

    /// Makes output frames into `out` (interleaved, as many as fit) stepping
    /// `step` input frames per output frame, while there is input for them.
    /// Returns the frames made.
    pub fn pull(&mut self, out: &mut [f32], step: f64) -> usize {
        let ch = self.channels;
        let frames_in = self.input.len() / ch;
        let step = if step.is_finite() && step > 0.0 { step } else { 1.0 };
        let mut made = 0;
        for frame in out.chunks_exact_mut(ch) {
            let whole = self.pos.floor();
            let first = whole as usize + 1 - HALF;
            if first + TAPS > frames_in {
                break;
            }
            let x = (self.pos - whole) * PHASES as f64;
            let phase = (x.floor() as usize).min(PHASES - 1);
            let w = (x - phase as f64) as f32;
            let a = &self.table[phase * TAPS..(phase + 1) * TAPS];
            let b = &self.table[(phase + 1) * TAPS..(phase + 2) * TAPS];
            for ((r, a), b) in self.row.iter_mut().zip(a).zip(b) {
                *r = a + w * (b - a);
            }
            let window = &self.input[first * ch..(first + TAPS) * ch];
            for (c, sample) in frame.iter_mut().enumerate() {
                let mut acc = 0.0f32;
                for (k, coef) in self.row.iter().enumerate() {
                    acc += coef * window[k * ch + c];
                }
                *sample = acc;
            }
            self.pos += step;
            made += 1;
        }
        // Drop input no output needs any more, now and then.
        let keep_from = (self.pos.floor() as usize + 1).saturating_sub(HALF);
        if keep_from >= COMPACT {
            self.input.drain(..keep_from * ch);
            self.pos -= keep_from as f64;
        }
        made
    }
}

/// The cutoff for a resampler near `step`, as a share of the input's Nyquist
/// frequency.
fn cutoff(step: f64) -> f64 {
    let step = if step.is_finite() && step > 0.0 { step } else { 1.0 };
    CUTOFF * (1.0 / step).min(1.0)
}

/// The filter table for cutoff `fc`: row p holds the taps for an output frame
/// p / PHASES of a frame past an input frame, each row summing to 1.
fn table(fc: f64) -> Vec<f32> {
    let mut table = Vec::with_capacity((PHASES + 1) * TAPS);
    let i0_beta = bessel_i0(BETA);
    for p in 0..=PHASES {
        let frac = p as f64 / PHASES as f64;
        let row: Vec<f64> = (0..TAPS)
            .map(|k| {
                // Distance from the output's position to tap k's input frame.
                let t = k as f64 - (HALF - 1) as f64 - frac;
                let u = t / HALF as f64;
                let window = if u.abs() >= 1.0 { 0.0 } else { bessel_i0(BETA * (1.0 - u * u).sqrt()) / i0_beta };
                fc * sinc(fc * t) * window
            })
            .collect();
        let sum: f64 = row.iter().sum();
        table.extend(row.iter().map(|c| (c / sum) as f32));
    }
    table
}

fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-12 {
        1.0
    } else {
        let px = std::f64::consts::PI * x;
        px.sin() / px
    }
}

/// The modified Bessel function of the first kind, order 0 (its series).
fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let half = x / 2.0;
    for k in 1..64 {
        term *= half / k as f64;
        let add = term * term;
        sum += add;
        if add < sum * 1e-17 {
            break;
        }
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    fn sine(freq: f64, rate: f64, frames: usize, channels: usize) -> Vec<f32> {
        (0..frames)
            .flat_map(|n| {
                let v = (TAU * freq * n as f64 / rate).sin() as f32 * 0.5;
                std::iter::repeat_n(v, channels)
            })
            .collect()
    }

    /// Resamples `input` in blocks of `block` output frames, as the mix thread
    /// does, feeding the input in packets of `packet` frames.
    fn run(input: &[f32], channels: usize, step: f64, packet: usize, block: usize) -> Vec<f32> {
        let mut r = Resampler::new(channels, step);
        let mut out = Vec::new();
        let mut buf = vec![0.0; block * channels];
        for chunk in input.chunks(packet * channels) {
            r.push(chunk);
            loop {
                let n = r.pull(&mut buf, step);
                out.extend_from_slice(&buf[..n * channels]);
                if n < block {
                    break;
                }
            }
        }
        out
    }

    /// The largest difference between `out` and a sine of `freq` at `rate`, past
    /// the start (which begins from silence) and before the end.
    fn error_against_sine(out: &[f32], channels: usize, freq: f64, rate: f64) -> f32 {
        let frames = out.len() / channels;
        (HALF * 2..frames - HALF)
            .flat_map(|m| (0..channels).map(move |c| (m, c)))
            .map(|(m, c)| {
                let want = (TAU * freq * m as f64 / rate).sin() as f32 * 0.5;
                (out[m * channels + c] - want).abs()
            })
            .fold(0.0, f32::max)
    }

    #[test]
    fn the_same_rate_passes_music_through() {
        let input = sine(1000.0, 48_000.0, 48_000, 2);
        let out = run(&input, 2, 1.0, 480, 96);
        assert!(out.len() / 2 > 47_000, "made {} frames", out.len() / 2);
        let err = error_against_sine(&out, 2, 1000.0, 48_000.0);
        assert!(err < 1e-3, "error {err}");
    }

    #[test]
    fn converts_44100_to_48000_without_changing_the_pitch() {
        let step = 44_100.0 / 48_000.0;
        let input = sine(1000.0, 44_100.0, 44_100, 2);
        let out = run(&input, 2, step, 441, 96);
        // One second in, one second out (less the lookahead at the end).
        let frames = out.len() / 2;
        assert!((47_900..=48_000).contains(&frames), "made {frames} frames");
        // A 1 kHz sine at 48 kHz: same pitch, same level.
        let err = error_against_sine(&out, 2, 1000.0, 48_000.0);
        assert!(err < 2e-3, "error {err}");
    }

    #[test]
    fn converts_48000_to_16000_and_keeps_what_would_fold_back_out() {
        let step = 3.0;
        // 1 kHz passes.
        let out = run(&sine(1000.0, 48_000.0, 48_000, 1), 1, step, 480, 32);
        let err = error_against_sine(&out, 1, 1000.0, 16_000.0);
        assert!(err < 2e-3, "error {err}");
        // 12 kHz is above 16 kHz's Nyquist (8 kHz): it would fold to 4 kHz.
        let out = run(&sine(12_000.0, 48_000.0, 48_000, 1), 1, step, 480, 32);
        let peak = out[HALF * 2..out.len() - HALF].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak < 0.5 * 0.01, "12 kHz leaked at {peak} (from 0.5)");
    }

    #[test]
    fn a_changing_step_moves_smoothly() {
        // Drift control nudges the step by up to 1000 ppm: no clicks.
        let input = sine(440.0, 48_000.0, 96_000, 2);
        let mut r = Resampler::new(2, 1.0);
        r.push(&input);
        let mut out = vec![0.0; 96 * 2];
        let mut all = Vec::new();
        for i in 0..800 {
            let step = 1.0 + if i % 2 == 0 { 0.001 } else { -0.001 };
            let n = r.pull(&mut out, step);
            all.extend_from_slice(&out[..n * 2]);
        }
        // Neighbouring frames of a 440 Hz sine at half scale differ by at most
        // 2π · 440 / 48000 · 0.5 ≈ 0.029.
        let jump = all.chunks_exact(2).collect::<Vec<_>>().windows(2).skip(HALF).map(|w| (w[1][0] - w[0][0]).abs()).fold(0.0, f32::max);
        assert!(jump < 0.03, "jump {jump}");
    }

    #[test]
    fn it_waits_for_enough_input_and_counts_what_it_holds() {
        let mut r = Resampler::new(2, 1.0);
        assert_eq!(r.buffered(), 0.0);
        let mut out = vec![0.0; 2 * 10];
        assert_eq!(r.pull(&mut out, 1.0), 0, "nothing in, nothing out");
        r.push(&vec![0.1; 2 * HALF]);
        assert_eq!(r.buffered(), HALF as f64);
        assert_eq!(r.pull(&mut out, 1.0), 0, "the lookahead isn't there yet");
        r.push(&[0.1, 0.1, 0.1]);
        assert_eq!(r.pull(&mut out, 1.0), 1);
        assert_eq!(r.buffered(), HALF as f64);
        r.reset();
        assert_eq!(r.buffered(), 0.0);
        // Long runs drop what they used, so the input doesn't grow.
        let mut r = Resampler::new(2, 1.0);
        let block = vec![0.0; 2 * 480];
        let mut out = vec![0.0; 2 * 480];
        for _ in 0..1000 {
            r.push(&block);
            r.pull(&mut out, 1.0);
        }
        assert!(r.input.len() < (COMPACT + 2 * 480 + TAPS) * 2, "input kept {}", r.input.len());
    }
}
