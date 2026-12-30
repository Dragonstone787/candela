//! What a microphone's chain leaves of noise, and what it does to a voice:
//! real speech (`tests/fixtures/speech/`, two LibriVox readers) mixed with the
//! noises of a gaming room, run through the real chain with both noise removers.
//!
//! ```text
//! cargo run --release -p candela-micfx --features rnnoise,deepfilter --example measure
//! cargo run ... --example measure -- medium high        # only rows whose name has one of these
//! cargo run ... --example measure -- all                # with the variations (`variations`)
//! cargo run ... --example measure -- --listen listen/ --tag new   # also write WAV files to listen to
//! ```
//!
//! **The noises.** Only the voices are recordings. Every noise is made up here,
//! from a fixed random seed, and the output says so: no recording of a fan, a
//! keyboard, a mouse or a game with a clear licence is kept in the repository.
//!
//! - fans: pink noise low-passed at 1.5 kHz with the blades' hum (117 Hz and two
//!   harmonics, slowly wavering), 25 dB under the voice;
//! - hiss: white noise (a microphone preamplifier turned up) with some pink room
//!   tone, 25 dB under;
//! - keyboard: a mechanical keyboard, a key every 90 to 260 ms in bursts, each a
//!   press and a release (a ring at 2 to 5 kHz and a thump), peaks 9 dB over the
//!   voice's RMS;
//! - mouse: clicks of a gaming mouse (a 1 ms tick at 5 to 8 kHz and a softer
//!   release 60 to 110 ms later), two to six a second in bursts, peaks 3 dB over;
//! - second voice: the other reader, duller and in a room's echo, 15 dB under;
//! - game / music: a synthesized song (chords, bass, kick, snare, hi-hat) with
//!   a game's shots, through a small speaker into the room, 20 dB under.
//!
//! **What is measured**, each against the clean voice it was mixed from, in
//! STFT frames of 20 ms every 10 ms, the power summed in bands of a sixth of an
//! octave from 100 Hz to 10 kHz, the output's level lined up with the clean
//! voice's over each half second first (by the median difference in the bands
//! the voice dominates), so that the automatic level and the compressor, which a
//! listener doesn't hear as damage, cost nothing:
//!
//! - **pause**: by how much further under the voice the pauses (and the 2 s of
//!   noise before the speech) are than they came in, dB; **below**: how far
//!   under the voice they end up (dB). Higher is better.
//! - **segSNRi**: noise left while someone speaks: the frequency-weighted
//!   segmental SNR (Hu and Loizou, "Evaluation of objective quality measures for
//!   speech enhancement", IEEE TASLP 16(1), 2008: bands weighted by the clean
//!   voice's magnitude to the power 0.2, each band's SNR held to -10..35 dB) of
//!   the output, minus that of the input. Higher is better. It counts voice
//!   taken away as well as noise left, so a remover can't win it by gutting the
//!   voice.
//! - **LSD**: damage to the voice: the log-spectral distance (dB, RMS over the
//!   bands, mean over the frames) between output and clean voice, only in the
//!   bands where the voice is 10 dB or more over the noise and within 40 dB of
//!   the frame's loudest band, so the noise left barely counts. **LSDc** is the
//!   same on the clean voice alone run through the chain. Lower is better.
//!   Chosen over SI-SDR because SI-SDR is phase-sensitive and only
//!   scale-invariant over the whole clip: the low cut's and the equaliser's phase
//!   shifts and the compressor's moving gain, which nobody hears, would count as
//!   distortion, and they would hide the spectral losses (a thin, dull or
//!   "underwater" voice) that removers cause and listeners do hear.
//! - **soft**: what quiet speech loses: the voice's frames 12 to 35 dB under its
//!   level within 60 ms of speech (word ends, soft syllables, the edges an
//!   expander or a gate cuts), their level against the clean voice's, less that
//!   of the loud frames, dB (**softc** on the clean voice alone). Positive is
//!   lost; lower is better.
//! - **thin**: how much thinner the voice is: its loss below 500 Hz less its
//!   loss at 1 to 4 kHz, dB. Positive is thinner.
//! - **level**: the voice's level as it comes out (RMS while speaking, dBFS).
//!
//! **The rows.** "input" is the noisy voice as it came in; "b23 settings" are
//! 0.1.19-beta.23's strengths (no expander) run through this chain, and "now"
//! this version's strengths, both on Clean voice; the "try:" rows are the
//! variations tried (`all`).
//!
//! Then the consonants: in frames of the clean voice that are sibilants (most
//! of their energy above 4 kHz: "s", "sh", "f") or onsets (2 to 10 kHz rising
//! 12 dB or more within 30 ms: the bursts of "t", "k", "p" and word starts),
//! how much of the voice above 2 kHz is lost (dB, after the same lining up), on
//! the clean voice and under the keyboard and the mouse.
//!
//! Then a quiet microphone: the voice arriving at -45, -35 and -25 dBFS with a
//! room (fans and hiss, with the keyboard's and the mouse's peaks 10 and 6 dB
//! over them) 15, 25 and 35 dB under it.
//!
//! Then what each chain costs: the share of one core it takes for its 10 ms
//! blocks (the real-time factor, on this machine) and the delay it adds.
//!
//! Every number is the mean over both voices, each with the other as the second
//! voice.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use candela_micfx::settings::NoiseRemoval;
use candela_micfx::{Engine, NoiseMode, NoiseStrength, Preset, Settings};
use realfft::RealFftPlanner;

const RATE: usize = 48000;
/// Noise alone before the speech starts.
const LEAD: usize = 2 * RATE;
/// What the measurement leaves out at the start.
const SETTLE: usize = RATE / 2;
/// The analysis: 20 ms Hann windows every 10 ms, an FFT of 1024.
const WIN: usize = 960;
const HOP: usize = 480;
const NFFT: usize = 1024;

fn read_wav(path: &Path) -> Vec<f32> {
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    // A plain 16-bit mono PCM WAV file, as the fixtures are.
    let mut i = 12;
    while i + 8 <= bytes.len() {
        let id = &bytes[i..i + 4];
        let len = u32::from_le_bytes([bytes[i + 4], bytes[i + 5], bytes[i + 6], bytes[i + 7]]) as usize;
        if id == b"data" {
            return bytes[i + 8..(i + 8 + len).min(bytes.len())].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.).collect();
        }
        i += 8 + len + (len & 1);
    }
    panic!("{}: no data", path.display())
}

/// A mono 32-bit float WAV file.
fn write_wav(path: &Path, x: &[f32]) {
    let data = x.len() * 4;
    let mut b = Vec::with_capacity(44 + data);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&((36 + data) as u32).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&3u16.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&(RATE as u32).to_le_bytes());
    b.extend_from_slice(&(RATE as u32 * 4).to_le_bytes());
    b.extend_from_slice(&4u16.to_le_bytes());
    b.extend_from_slice(&32u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&(data as u32).to_le_bytes());
    for v in x {
        b.extend_from_slice(&v.to_le_bytes());
    }
    std::fs::write(path, b).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
}

/// A small, fixed random source (xorshift).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32 * 2. - 1.
    }

    /// Uniform in [0, 1).
    fn unit(&mut self) -> f32 {
        self.next() * 0.5 + 0.5
    }
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0f32, |m, v| m.max(v.abs()))
}

fn db(x: f32) -> f32 {
    20. * (x + 1e-12).log10()
}

fn scale(x: &mut [f32], g: f32) {
    x.iter_mut().for_each(|v| *v *= g);
}

fn to_rms(mut x: Vec<f32>, r: f32) -> Vec<f32> {
    let now = rms(&x);
    scale(&mut x, r / now.max(1e-12));
    x
}

/// A one-pole low-pass at `hz`.
fn low_pass(x: &mut [f32], hz: f32) {
    let a = (-std::f32::consts::TAU * hz / RATE as f32).exp();
    let mut y = 0.;
    for v in x.iter_mut() {
        y = (1. - a) * *v + a * y;
        *v = y;
    }
}

/// A one-pole high-pass at `hz`.
fn high_pass(x: &mut [f32], hz: f32) {
    let mut lp = x.to_vec();
    low_pass(&mut lp, hz);
    for (v, l) in x.iter_mut().zip(lp) {
        *v -= l;
    }
}

/// A two-pole band-pass (constant peak gain) at `hz`, `q`.
fn band_pass(x: &mut [f32], hz: f32, q: f32) {
    let w = std::f32::consts::TAU * hz / RATE as f32;
    let alpha = w.sin() / (2. * q);
    let a0 = 1. + alpha;
    let (b0, b2, a1, a2) = (alpha / a0, -alpha / a0, -2. * w.cos() / a0, (1. - alpha) / a0);
    let (mut z1, mut z2) = (0., 0.);
    for v in x.iter_mut() {
        let y = b0 * *v + z1;
        z1 = -a1 * y + z2;
        z2 = b2 * *v - a2 * y;
        *v = y;
    }
}

/// Pink noise (Paul Kellet's filter), unit RMS.
fn pink(n: usize, rng: &mut Rng) -> Vec<f32> {
    let mut b = [0f32; 7];
    let out: Vec<f32> = (0..n)
        .map(|_| {
            let w = rng.next();
            b[0] = 0.99886 * b[0] + w * 0.0555179;
            b[1] = 0.99332 * b[1] + w * 0.0750759;
            b[2] = 0.96900 * b[2] + w * 0.153_852;
            b[3] = 0.86650 * b[3] + w * 0.3104856;
            b[4] = 0.55000 * b[4] + w * 0.5329522;
            b[5] = -0.7616 * b[5] - w * 0.0168980;
            let y = b.iter().sum::<f32>() + w * 0.5362;
            b[6] = w * 0.115926;
            y
        })
        .collect();
    to_rms(out, 1.)
}

/// A PC's fans: a broad whoosh, low-passed, with the blades' hum (117 Hz and its
/// harmonics, slowly wavering). Unit RMS.
fn fan(n: usize, rng: &mut Rng) -> Vec<f32> {
    let mut x = pink(n, rng);
    low_pass(&mut x, 1500.);
    let mut x = to_rms(x, 1.);
    for (i, v) in x.iter_mut().enumerate() {
        let t = i as f32 / RATE as f32;
        let w = 1. + 0.1 * (t * 0.7).sin();
        *v += [(1., 0.6), (2., 0.3), (3., 0.15)].iter().map(|(h, a)| a * (std::f32::consts::TAU * 117. * h * w * t).sin()).sum::<f32>();
    }
    to_rms(x, 1.)
}

/// A preamplifier's hiss (white) with some pink room tone. Unit RMS.
fn hiss(n: usize, rng: &mut Rng) -> Vec<f32> {
    let p = pink(n, rng);
    let w: Vec<f32> = (0..n).map(|_| rng.next()).collect();
    let w = to_rms(w, 1.);
    to_rms(w.iter().zip(&p).map(|(a, b)| a + 0.5 * b).collect(), 1.)
}

/// Adds `click` to `x` at `start`, its peak scaled to `loud`.
fn add_at(x: &mut [f32], start: usize, click: &[f32], loud: f32) {
    let p = peak(click).max(1e-12);
    for (i, c) in click.iter().enumerate() {
        if let Some(v) = x.get_mut(start + i) {
            *v += c / p * loud;
        }
    }
}

/// A mechanical keyboard: a key every 90 to 260 ms in bursts of typing, each a
/// press and a release (a sharp ring at 2 to 5 kHz and a thump), peaks at 1.
fn keyboard(n: usize, rng: &mut Rng) -> Vec<f32> {
    let mut x = vec![0f32; n];
    let mut at = (rng.unit() * 0.2 * RATE as f32) as usize;
    while at < n {
        for (k, loud) in [(0usize, 1.0f32), ((0.07 * RATE as f32) as usize, 0.6)] {
            let ring = 3500. + rng.next() * 1500.;
            let mut click: Vec<f32> = (0..(0.03 * RATE as f32) as usize)
                .map(|i| {
                    let t = i as f32 / RATE as f32;
                    rng.next() * (-t / 0.002).exp() + 0.5 * (std::f32::consts::TAU * 180. * t).sin() * (-t / 0.006).exp()
                })
                .collect();
            band_pass(&mut click, ring, 1.5);
            let l = loud * (0.7 + 0.3 * rng.unit());
            add_at(&mut x, at + k, &click, l);
        }
        // A pause between bursts now and then.
        at += ((0.09 + 0.17 * rng.unit()) * RATE as f32) as usize;
        if rng.next() > 0.8 {
            at += (0.6 * RATE as f32) as usize;
        }
    }
    let p = peak(&x);
    scale(&mut x, 1. / p);
    x
}

/// A gaming mouse: a short tick (a microswitch, ringing at 5 to 8 kHz for about
/// a millisecond, with a little body at 2.5 kHz) on press and a softer one on
/// release 60 to 110 ms later, two to six clicks a second in bursts, now and
/// then a double click. Peaks at 1.
fn mouse(n: usize, rng: &mut Rng) -> Vec<f32> {
    let mut x = vec![0f32; n];
    let mut at = (rng.unit() * 0.3 * RATE as f32) as usize;
    let tick = |rng: &mut Rng| {
        let ring = 5000. + 3000. * rng.unit();
        let mut c: Vec<f32> = (0..(0.008 * RATE as f32) as usize)
            .map(|i| {
                let t = i as f32 / RATE as f32;
                rng.next() * (-t / 0.0004).exp() + 0.3 * (std::f32::consts::TAU * 2500. * t).sin() * (-t / 0.0015).exp()
            })
            .collect();
        band_pass(&mut c, ring, 2.);
        c
    };
    while at < n {
        let press = tick(rng);
        add_at(&mut x, at, &press, 0.8 + 0.2 * rng.unit());
        let release = tick(rng);
        add_at(&mut x, at + ((0.06 + 0.05 * rng.unit()) * RATE as f32) as usize, &release, 0.5 + 0.2 * rng.unit());
        at += if rng.next() > 0.85 { (0.13 * RATE as f32) as usize } else { ((0.17 + 0.33 * rng.unit()) * RATE as f32) as usize };
        if rng.next() > 0.85 {
            at += (0.8 * RATE as f32) as usize;
        }
    }
    let p = peak(&x);
    scale(&mut x, 1. / p);
    x
}

/// A small room's echo (a Schroeder reverb: four combs, two all-passes), mixed
/// with the dry sound.
fn room(dry: &[f32], wet_mix: f32) -> Vec<f32> {
    let n = dry.len();
    let mut wet = vec![0f32; n];
    for (len, g) in [(1557usize, 0.84f32), (1617, 0.83), (1491, 0.85), (1422, 0.86)] {
        let mut buf = vec![0f32; len];
        let mut p = 0;
        for (w, &x) in wet.iter_mut().zip(dry) {
            let y = buf[p];
            buf[p] = x + y * g;
            p = (p + 1) % len;
            *w += y * 0.25;
        }
    }
    for len in [225usize, 556] {
        let mut buf = vec![0f32; len];
        let mut p = 0;
        for w in wet.iter_mut() {
            let b = buf[p];
            let y = -0.5 * *w + b;
            buf[p] = *w + 0.5 * y;
            p = (p + 1) % len;
            *w = y;
        }
    }
    dry.iter().zip(&wet).map(|(d, w)| (1. - wet_mix) * d + wet_mix * 2. * w).collect()
}

/// Another voice further away: `voice`, duller (high frequencies lost with
/// distance) and in a room's echo, from `offset`.
fn distant(voice: &[f32], n: usize, offset: usize) -> Vec<f32> {
    let mut dry = vec![0f32; n];
    for (i, v) in voice.iter().enumerate() {
        if let Some(d) = dry.get_mut(offset + i) {
            *d = *v;
        }
    }
    low_pass(&mut dry, 3500.);
    room(&dry, 0.5)
}

/// A game with music from speakers: a song at 120 beats a minute (four chords
/// of sawtooth voices over a bass, kick on every beat, snare on two and four,
/// hi-hat on the eighths) and a shot every one to three seconds, through a small
/// speaker (120 Hz to 9 kHz) into the room. Unit RMS.
fn game(n: usize, rng: &mut Rng) -> Vec<f32> {
    let r = RATE as f32;
    let beat = (0.5 * r) as usize;
    let chords: [[f32; 3]; 4] = [[220., 261.6, 329.6], [174.6, 220., 261.6], [196., 246.9, 293.7], [164.8, 207.7, 246.9]];
    let mut x = vec![0f32; n];
    for (i, v) in x.iter_mut().enumerate() {
        let t = i as f32 / r;
        let chord = chords[(i / (4 * beat)) % 4];
        let saw = |f: f32| -> f32 { (1..12).map(|h| (std::f32::consts::TAU * f * h as f32 * t).sin() / h as f32).sum::<f32>() };
        let pad: f32 = chord.iter().map(|&f| saw(f)).sum::<f32>() * 0.15;
        let bass = (std::f32::consts::TAU * chord[0] / 2. * t).sin() * 0.5;
        let in_beat = (i % beat) as f32 / r;
        let kick = (std::f32::consts::TAU * (50. + 70. * (-in_beat / 0.03).exp()) * in_beat).sin() * (-in_beat / 0.08).exp();
        *v = pad + bass + kick;
    }
    // Snare and hi-hat: noise bursts.
    let mut b = 0;
    while b * beat / 2 < n {
        let start = b * beat / 2;
        let snare = b % 4 == 2;
        let len = if snare { (0.15 * r) as usize } else { (0.04 * r) as usize };
        let mut burst: Vec<f32> = (0..len).map(|k| rng.next() * (-(k as f32 / r) / if snare { 0.05 } else { 0.01 }).exp()).collect();
        if snare {
            band_pass(&mut burst, 2500., 0.7);
        } else {
            high_pass(&mut burst, 7000.);
        }
        add_at(&mut x, start, &burst, if snare { 0.8 } else { 0.25 });
        b += 1;
    }
    // Shots.
    let mut at = (r * (0.5 + rng.unit())) as usize;
    while at < n {
        let len = (0.4 * r) as usize;
        let mut shot: Vec<f32> =
            (0..len).map(|k| (rng.next() + 0.8 * (std::f32::consts::TAU * 60. * k as f32 / r).sin()) * (-(k as f32 / r) / 0.09).exp()).collect();
        low_pass(&mut shot, 4000.);
        add_at(&mut x, at, &shot, 2.5);
        at += (r * (1. + 2. * rng.unit())) as usize;
    }
    high_pass(&mut x, 120.);
    low_pass(&mut x, 9000.);
    let x = room(&x, 0.35);
    to_rms(x, 1.)
}

/// The noise kinds, made for `n` samples: unit RMS for the steady ones, peaks
/// at 1 for the clicks.
struct Noises {
    fan: Vec<f32>,
    hiss: Vec<f32>,
    keys: Vec<f32>,
    mouse: Vec<f32>,
    game: Vec<f32>,
}

fn noises(n: usize) -> Noises {
    let mut rng = Rng(0x5eed_1234_abcd_0001);
    Noises { fan: fan(n, &mut rng), hiss: hiss(n, &mut rng), keys: keyboard(n, &mut rng), mouse: mouse(n, &mut rng), game: game(n, &mut rng) }
}

/// The noise kinds of the first table: a name, how it was made, and the noise
/// for a voice whose level while speaking is `v` (linear RMS).
const KINDS: [(&str, &str); 6] = [
    ("fans", "synthesized: pink whoosh below 1.5 kHz and a 117 Hz blade hum, 25 dB under the voice"),
    ("hiss", "synthesized: white preamplifier hiss and pink room tone, 25 dB under the voice"),
    ("keyboard", "synthesized: mechanical key presses and releases, peaks 9 dB over the voice's RMS"),
    ("mouse", "synthesized: microswitch clicks and releases, peaks 3 dB over the voice's RMS"),
    ("second voice", "the other LibriVox reader, duller and in a room's echo, 15 dB under the voice"),
    ("game / music", "synthesized: a song and gunshots from a small speaker in the room, 20 dB under the voice"),
];

fn kind_noise(k: usize, nz: &Noises, other: &[f32], n: usize, v: f32) -> Vec<f32> {
    let under = |x: &[f32], d: f32| x.iter().map(|s| s * v * 10f32.powf(-d / 20.)).collect::<Vec<f32>>();
    match k {
        0 => under(&nz.fan, 25.),
        1 => under(&nz.hiss, 25.),
        2 => under(&nz.keys, -9.),
        3 => under(&nz.mouse, -3.),
        4 => {
            let d = distant(other, n, LEAD + RATE / 2);
            let d = to_rms(d, 1.);
            under(&d, 15.)
        }
        _ => under(&nz.game, 20.),
    }
}

/// A room for the quiet microphone: fans and hiss at `steady` (linear RMS), the
/// keyboard's peaks 10 dB and the mouse's 6 dB over it.
fn room_noise(nz: &Noises, steady: f32) -> Vec<f32> {
    let st = to_rms(nz.fan.iter().zip(&nz.hiss).map(|(f, h)| f + 0.5 * h).collect(), steady);
    st.iter().zip(&nz.keys).zip(&nz.mouse).map(|((s, k), m)| s + k * steady * 10f32.powf(10. / 20.) + m * steady * 10f32.powf(6. / 20.)).collect()
}

/// `input` through a chain with `settings`, lined up with the input. The chain
/// has heard `input` once before, as one that has been running a while has
/// heard the voice (the automatic level has found it).
fn run(settings: &Settings, input: &[f32]) -> Vec<f32> {
    let (mut e, _) = Engine::new(RATE as u32, settings).expect("48 kHz");
    let mut warm = input.to_vec();
    for b in warm.chunks_mut(480) {
        e.process(b);
    }
    let lat = e.latency();
    let mut x = input.to_vec();
    x.extend(std::iter::repeat_n(0., lat));
    for b in x.chunks_mut(480) {
        e.process(b);
    }
    x.split_off(lat)
}

/// The analysis bands: sixth-octave from 100 Hz to 10 kHz, as FFT bins, two
/// bins at least; and each band's centre.
fn band_edges() -> Vec<(usize, usize, f32)> {
    let bin = RATE as f32 / NFFT as f32;
    let mut out = Vec::new();
    let mut lo = (100. / bin).round() as usize;
    let mut f = 100f32;
    while f < 10000. {
        f *= 2f32.powf(1. / 6.);
        let hi = ((f / bin).round() as usize).max(lo + 2);
        if hi as f32 * bin > 10500. {
            break;
        }
        out.push((lo, hi, (lo + hi) as f32 * 0.5 * bin));
        lo = hi;
        f = hi as f32 * bin;
    }
    out
}

/// Band powers (dB) of `x` in each analysis frame.
fn spectra(x: &[f32], edges: &[(usize, usize, f32)]) -> Vec<Vec<f32>> {
    let mut planner = RealFftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(NFFT);
    let window: Vec<f32> = (0..WIN).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / WIN as f32).cos()).collect();
    let mut buf = fft.make_input_vec();
    let mut spec = fft.make_output_vec();
    let frames = x.len().saturating_sub(WIN) / HOP + 1;
    (0..frames)
        .map(|f| {
            buf.fill(0.);
            for (i, b) in buf.iter_mut().take(WIN).enumerate() {
                *b = x.get(f * HOP + i).copied().unwrap_or(0.) * window[i];
            }
            fft.process(&mut buf, &mut spec).expect("fft");
            edges.iter().map(|&(lo, hi, _)| 10. * (spec[lo..hi].iter().map(|c| c.norm_sqr()).sum::<f32>() + 1e-12).log10()).collect()
        })
        .collect()
}

/// One clean voice in its scene: its signal, its band powers, and which frames
/// are speech, pauses, sibilants and onsets.
struct Voice {
    clean: Vec<f32>,
    spec: Vec<Vec<f32>>,
    speaking: Vec<bool>,
    pause: Vec<bool>,
    /// The starts and ends of words: 12 to 35 dB under the voice's level.
    soft: Vec<bool>,
    sibilant: Vec<bool>,
    onset: Vec<bool>,
}

impl Voice {
    /// `speech` placed after the lead, at `level` (linear RMS while speaking).
    fn new(speech: &[f32], n: usize, level: f32, edges: &[(usize, usize, f32)]) -> Voice {
        let mut clean = vec![0f32; n];
        clean[LEAD..LEAD + speech.len()].copy_from_slice(speech);
        let fr = |x: &[f32]| -> Vec<f32> { (0..(x.len().saturating_sub(WIN) / HOP + 1)).map(|f| rms(&x[f * HOP..(f * HOP + WIN).min(x.len())])).collect() };
        let f0 = fr(&clean);
        let loudest = f0.iter().fold(0f32, |m, &v| m.max(v));
        // The level while speaking: frames within 20 dB of the loudest.
        let loud: Vec<f32> = (0..f0.len()).filter(|&f| f0[f] > loudest * 0.1).flat_map(|f| clean[f * HOP..f * HOP + HOP].to_vec()).collect();
        let r = rms(&loud);
        scale(&mut clean, level / r);
        let f1 = fr(&clean);
        let spec = spectra(&clean, edges);
        let speaking: Vec<bool> = f1.iter().map(|&v| v > level * 0.1).collect();
        let pause: Vec<bool> = f1.iter().enumerate().map(|(f, &v)| f * HOP >= SETTLE && v < level * 10f32.powf(-45. / 20.)).collect();
        let sum_db = |s: &[f32], lo: f32, hi: f32| -> f32 {
            10. * edges.iter().zip(s).filter(|((_, _, c), _)| *c >= lo && *c < hi).map(|(_, d)| 10f32.powf(d / 10.)).sum::<f32>().max(1e-12).log10()
        };
        let top = spec.iter().map(|s| sum_db(s, 0., 2e4)).fold(f32::MIN, f32::max);
        let sibilant: Vec<bool> = spec.iter().map(|s| sum_db(s, 0., 2e4) > top - 35. && sum_db(s, 4000., 2e4) > sum_db(s, 0., 3000.)).collect();
        let onset: Vec<bool> = (0..spec.len())
            .map(|f| {
                let now = sum_db(&spec[f], 2000., 2e4);
                f >= 3 && sum_db(&spec[f], 0., 2e4) > top - 35. && now > sum_db(&spec[f - 3], 2000., 2e4) + 12. && !sibilant[f - 1]
            })
            .collect();
        let in_speech = |f: usize| f * HOP + WIN > LEAD && f * HOP < LEAD + speech.len();
        // Soft: 12 to 35 dB under the voice's level, within 60 ms of speech (a
        // breath or the recording's room tone in a longer gap isn't a word).
        let near_speech = |f: usize| (f.saturating_sub(6)..(f + 7).min(speaking.len())).any(|g| speaking[g]);
        let soft: Vec<bool> = f1
            .iter()
            .enumerate()
            .map(|(f, &v)| in_speech(f) && near_speech(f) && v < level * 10f32.powf(-12. / 20.) && v > level * 10f32.powf(-35. / 20.))
            .collect();
        Voice { clean, spec, speaking, pause, soft, sibilant, onset }
    }
}

/// The output's level lined up with a reference's (the clean voice, or the
/// clean voice through the same chain) over windows of `window` frames (50: half
/// a second; 1: each frame): the median of out - reference in the bands the
/// voice dominates (by 10 dB over `noise`, when given) within 25 dB of the
/// frame's loudest, of the speaking frames; for each frame.
fn shifts(v: &Voice, reference: &[Vec<f32>], out: &[Vec<f32>], noise: Option<&[Vec<f32>]>, window: usize) -> Vec<f32> {
    let n = v.spec.len();
    let mut shift = vec![0f32; n];
    let mut d = Vec::new();
    for w in (0..n).step_by(window) {
        d.clear();
        for f in w..(w + window).min(n) {
            if !v.speaking[f] {
                continue;
            }
            let top = v.spec[f].iter().fold(f32::MIN, |m, &x| m.max(x));
            for (b, (&c, (&r, &o))) in v.spec[f].iter().zip(reference[f].iter().zip(&out[f])).enumerate() {
                let dominant = noise.is_none_or(|nz| c > nz[f][b] + 10.);
                if c > top - 25. && dominant {
                    d.push(o - r);
                }
            }
        }
        if d.is_empty() {
            continue;
        }
        d.sort_by(|a, b| a.total_cmp(b));
        let m = d[d.len() / 2];
        for s in shift.iter_mut().skip(w).take(window) {
            *s = m;
        }
    }
    shift
}

/// The frequency-weighted segmental SNR (Hu and Loizou 2008) of `out` against
/// `reference`, on the speaking frames, after `shift`.
fn fw_seg_snr(v: &Voice, reference: &[Vec<f32>], out: &[Vec<f32>], shift: &[f32]) -> f32 {
    let (mut sum, mut n) = (0f64, 0usize);
    for f in 0..v.spec.len() {
        if !v.speaking[f] {
            continue;
        }
        let (mut num, mut den) = (0f64, 0f64);
        for (&c, &o) in reference[f].iter().zip(&out[f]) {
            let mc = 10f64.powf(c as f64 / 20.);
            let mo = 10f64.powf((o - shift[f]) as f64 / 20.);
            let w = mc.powf(0.2);
            let snr = (10. * (mc * mc / ((mc - mo).powi(2) + 1e-20)).log10()).clamp(-10., 35.);
            num += w * snr;
            den += w;
        }
        sum += num / den.max(1e-20);
        n += 1;
    }
    (sum / n.max(1) as f64) as f32
}

/// The log-spectral distance between `out` and the clean voice on the speaking
/// frames, in the bands the voice dominates (by 10 dB over `noise`, when given)
/// within 40 dB of the frame's loudest, each frame's level lined up first: what
/// is left is the spectrum's shape (a thin, dull, hollow or rough voice), not
/// its loudness.
fn lsd(v: &Voice, out: &[Vec<f32>], noise: Option<&[Vec<f32>]>) -> f32 {
    let shift = shifts(v, &v.spec, out, noise, 1);
    let (mut sum, mut n) = (0f64, 0usize);
    for f in 0..v.spec.len() {
        if !v.speaking[f] {
            continue;
        }
        let top = v.spec[f].iter().fold(f32::MIN, |m, &x| m.max(x));
        let (mut sq, mut k) = (0f64, 0usize);
        for (b, (&c, &o)) in v.spec[f].iter().zip(&out[f]).enumerate() {
            if c > top - 40. && noise.is_none_or(|nz| c > nz[f][b] + 10.) {
                sq += ((o - shift[f]) as f64 - c as f64).powi(2);
                k += 1;
            }
        }
        if k > 0 {
            sum += (sq / k as f64).sqrt();
            n += 1;
        }
    }
    (sum / n.max(1) as f64) as f32
}

/// How much thinner the voice is: the voice lost below 500 Hz (its body) less
/// that lost from 1 to 4 kHz, in the bands the voice dominates by 10 dB, mean
/// over the speaking frames, dB. Positive: thinner.
fn thinness(v: &Voice, out: &[Vec<f32>], noise: Option<&[Vec<f32>]>, edges: &[(usize, usize, f32)]) -> f32 {
    let (mut sum, mut n) = (0f64, 0usize);
    for f in 0..v.spec.len() {
        if !v.speaking[f] {
            continue;
        }
        let top = v.spec[f].iter().fold(f32::MIN, |m, &x| m.max(x));
        let (mut lo, mut nlo, mut hi, mut nhi) = (0f64, 0usize, 0f64, 0usize);
        for (b, (&c, &o)) in v.spec[f].iter().zip(&out[f]).enumerate() {
            if c < top - 40. || noise.is_some_and(|nz| c < nz[f][b] + 10.) {
                continue;
            }
            let hz = edges[b].2;
            if hz < 500. {
                lo += (c - o) as f64;
                nlo += 1;
            } else if (1000. ..4000.).contains(&hz) {
                hi += (c - o) as f64;
                nhi += 1;
            }
        }
        if nlo > 0 && nhi > 0 {
            sum += lo / nlo as f64 - hi / nhi as f64;
            n += 1;
        }
    }
    (sum / n.max(1) as f64) as f32
}

/// The voice lost in the soft frames of speech (the starts and ends of words,
/// 12 to 35 dB under the voice's level within 60 ms of speech), dB against the loud frames around them
/// (`shift`, half a second), in the bands the voice dominates by 6 dB: what a
/// gate or an expander chops.
fn soft_loss(v: &Voice, out: &[Vec<f32>], shift: &[f32], noise: Option<&[Vec<f32>]>) -> f32 {
    let (mut sum, mut n) = (0f64, 0usize);
    for f in 0..v.spec.len() {
        if !v.soft[f] {
            continue;
        }
        let top = v.spec[f].iter().fold(f32::MIN, |m, &x| m.max(x));
        for (b, (&c, &o)) in v.spec[f].iter().zip(&out[f]).enumerate() {
            if c > top - 30. && noise.is_none_or(|nz| c > nz[f][b] + 6.) {
                sum += c as f64 - (o - shift[f]) as f64;
                n += 1;
            }
        }
    }
    (sum / n.max(1) as f64) as f32
}

/// The voice lost above 2 kHz in the frames of `mask` (dB, mean over the bands
/// the voice dominates), after `shift`.
fn consonant_loss(v: &Voice, mask: &[bool], out: &[Vec<f32>], shift: &[f32], noise: Option<&[Vec<f32>]>, edges: &[(usize, usize, f32)]) -> f32 {
    let (mut sum, mut n) = (0f64, 0usize);
    for f in 0..v.spec.len() {
        if !mask[f] {
            continue;
        }
        let top = v.spec[f].iter().fold(f32::MIN, |m, &x| m.max(x));
        for (b, (&c, &o)) in v.spec[f].iter().zip(&out[f]).enumerate() {
            if edges[b].2 >= 2000. && c > top - 30. && noise.is_none_or(|nz| c > nz[f][b] + 6.) {
                sum += c as f64 - (o - shift[f]) as f64;
                n += 1;
            }
        }
    }
    (sum / n.max(1) as f64) as f32
}

/// The time-domain RMS of `x` over the frames of `mask`.
fn masked_rms(x: &[f32], mask: &[bool]) -> f32 {
    let (mut s, mut n) = (0f64, 0usize);
    for (f, &m) in mask.iter().enumerate() {
        if m {
            for v in x.iter().skip(f * HOP).take(HOP) {
                s += (*v as f64).powi(2);
                n += 1;
            }
        }
    }
    (s / n.max(1) as f64).sqrt() as f32
}

/// What one chain did in one scene.
#[derive(Clone, Copy, Default)]
struct Measured {
    /// The pauses further under the voice than they came in, and how far under
    /// it they end up (dB).
    pause: f32,
    below: f32,
    seg_snr_i: f32,
    lsd: f32,
    /// The voice lost in its soft frames (dB).
    soft: f32,
    /// How much thinner the voice is (dB).
    thin: f32,
    level: f32,
    /// The voice lost above 2 kHz in sibilants and in onsets (dB).
    sib: f32,
    ons: f32,
}

/// What a chain did with `input` (the clean voice `v` and `noise`): `out`, and
/// `reference`, what it made of the clean voice alone.
fn measure(v: &Voice, noise: &[f32], input: &[f32], out: &[f32], reference: &[f32], edges: &[(usize, usize, f32)]) -> Measured {
    let nspec = spectra(noise, edges);
    let (ispec, ospec, rspec) = (spectra(input, edges), spectra(out, edges), spectra(reference, edges));
    let nz = Some(&nspec[..]);
    let ishift = shifts(v, &v.spec, &ispec, nz, 50);
    let rshift = shifts(v, &rspec, &ospec, nz, 50);
    let oshift = shifts(v, &v.spec, &ospec, nz, 50);
    let below_in = db(masked_rms(input, &v.speaking)) - db(masked_rms(input, &v.pause));
    let below = db(masked_rms(out, &v.speaking)) - db(masked_rms(out, &v.pause));
    Measured {
        pause: below - below_in,
        below,
        seg_snr_i: fw_seg_snr(v, &rspec, &ospec, &rshift) - fw_seg_snr(v, &v.spec, &ispec, &ishift),
        lsd: lsd(v, &ospec, nz),
        soft: soft_loss(v, &ospec, &oshift, nz),
        thin: thinness(v, &ospec, nz, edges),
        level: db(masked_rms(out, &v.speaking)),
        sib: consonant_loss(v, &v.sibilant, &ospec, &oshift, nz, edges),
        ons: consonant_loss(v, &v.onset, &ospec, &oshift, nz, edges),
    }
}

/// What a chain does to the clean voice alone: its LSD, the soft frames and the
/// consonants lost.
fn measure_clean(v: &Voice, out: &[f32], edges: &[(usize, usize, f32)]) -> Measured {
    let ospec = spectra(out, edges);
    let shift = shifts(v, &v.spec, &ospec, None, 50);
    Measured {
        lsd: lsd(v, &ospec, None),
        soft: soft_loss(v, &ospec, &shift, None),
        thin: thinness(v, &ospec, None, edges),
        level: db(masked_rms(out, &v.speaking)),
        sib: consonant_loss(v, &v.sibilant, &ospec, &shift, None, edges),
        ons: consonant_loss(v, &v.onset, &ospec, &shift, None, edges),
        ..Measured::default()
    }
}

struct Row {
    name: String,
    settings: Option<Settings>,
}

/// 0.1.19-beta.23's Clean voice at strength `st`, as that version had it (run
/// by this version's code: what the settings do now).
fn beta23(st: NoiseStrength) -> Settings {
    let noise = match st {
        NoiseStrength::Off => NoiseRemoval { mode: NoiseMode::Off, reduction_db: 24., pause_db: 24., expand_db: 0. },
        NoiseStrength::Low => NoiseRemoval { mode: NoiseMode::Strong, reduction_db: 12., pause_db: 12., expand_db: 0. },
        NoiseStrength::Medium => NoiseRemoval { mode: NoiseMode::Strong, reduction_db: 24., pause_db: 24., expand_db: 0. },
        NoiseStrength::High => NoiseRemoval { mode: NoiseMode::Strong, reduction_db: 40., pause_db: 40., expand_db: 0. },
    };
    Settings { noise, ..Settings::default() }
}

const STRENGTHS: [NoiseStrength; 4] = [NoiseStrength::Off, NoiseStrength::Low, NoiseStrength::Medium, NoiseStrength::High];

fn rows() -> Vec<Row> {
    let mut rows = vec![Row { name: "input (no effects)".into(), settings: None }];
    for st in STRENGTHS {
        rows.push(Row { name: format!("b23 settings {}", st.name()), settings: Some(beta23(st)) });
    }
    let clean = Preset::CleanVoice.settings();
    for st in STRENGTHS {
        let mut s = clean;
        st.apply(&mut s.noise);
        rows.push(Row { name: format!("now {}", st.name()), settings: Some(s) });
    }
    for (name, change) in variations() {
        let mut s = clean;
        change(&mut s);
        rows.push(Row { name: name.into(), settings: Some(s) });
    }
    rows
}

/// Settings to try against the presets: a name and a change to Clean voice.
type Change = fn(&mut Settings);

fn variations() -> Vec<(&'static str, Change)> {
    vec![
        ("try: Medium, gain by hand", |s| s.input_gain.auto = false),
        ("try: Light 24 + pauses 24", |s| s.noise = NoiseRemoval { mode: NoiseMode::Light, reduction_db: 24., pause_db: 24., expand_db: 0. }),
        ("try: Medium, gate on", |s| s.gate.on = true),
        ("try: Medium, declick 80", |s| s.declick.strength = 80.),
        ("try: Medium, declick 100", |s| s.declick.strength = 100.),
        ("try: Medium, declick off", |s| s.declick.on = false),
        ("try: Low 10/14/15", |s| s.noise = NoiseRemoval { mode: NoiseMode::Strong, reduction_db: 10., pause_db: 14., expand_db: 15. }),
        ("try: High 30/30/30", |s| s.noise = NoiseRemoval { mode: NoiseMode::Strong, reduction_db: 30., pause_db: 30., expand_db: 30. }),
        ("try: High 30/40/35", |s| s.noise = NoiseRemoval { mode: NoiseMode::Strong, reduction_db: 30., pause_db: 40., expand_db: 35. }),
        ("try: Medium 20/26/25", |s| s.noise = NoiseRemoval { mode: NoiseMode::Strong, reduction_db: 20., pause_db: 26., expand_db: 25. }),
    ]
}

/// A scene: a clean voice and a noise, mixed.
struct Scene {
    /// Its table: a noise kind (0..6) or a quiet microphone's (6 + level * 3 + room).
    table: usize,
    voice: usize,
    noise: Vec<f32>,
    input: Vec<f32>,
}

/// Runs `jobs` on all cores.
fn parallel<T: Send>(jobs: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let next = AtomicUsize::new(0);
    let out: Mutex<Vec<Option<T>>> = Mutex::new((0..jobs).map(|_| None).collect());
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= jobs {
                        break;
                    }
                    let r = f(i);
                    out.lock().expect("results")[i] = Some(r);
                }
            });
        }
    });
    out.into_inner().expect("results").into_iter().map(|r| r.expect("a job")).collect()
}

fn mean(xs: impl Iterator<Item = Measured>) -> Measured {
    let v: Vec<Measured> = xs.collect();
    let k = 1. / v.len().max(1) as f32;
    let mut m = Measured::default();
    for x in &v {
        m.pause += x.pause * k;
        m.below += x.below * k;
        m.seg_snr_i += x.seg_snr_i * k;
        m.lsd += x.lsd * k;
        m.soft += x.soft * k;
        m.thin += x.thin * k;
        m.level += x.level * k;
        m.sib += x.sib * k;
        m.ons += x.ons * k;
    }
    m
}

const VOICE_DB: f32 = -26.;
const QUIET_LEVELS: [f32; 3] = [-45., -35., -25.];
const QUIET_ROOMS: [f32; 3] = [15., 25., 35.];

fn main() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/speech");
    let speech = [read_wav(&dir.join("voice-a.wav")), read_wav(&dir.join("voice-b.wav"))];
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut listen: Option<PathBuf> = None;
    let mut tag = "now".to_string();
    let mut only_listen = false;
    while let Some(i) = args.iter().position(|a| a.starts_with("--")) {
        let flag = args.remove(i);
        match flag.as_str() {
            "--listen" => listen = Some(PathBuf::from(args.remove(i))),
            "--tag" => tag = args.remove(i),
            "--only-listen" => only_listen = true,
            other => panic!("unknown option {other}"),
        }
    }
    let mut filter: Vec<String> = args.iter().map(|s| s.to_lowercase()).collect();
    let want_levels = filter.iter().any(|f| f == "levels");
    filter.retain(|f| f != "levels");
    let rows: Vec<Row> = rows()
        .into_iter()
        .filter(|r| {
            let name = r.name.to_lowercase();
            let named = filter.iter().any(|f| f == "all" || name.contains(f));
            r.settings.is_none() || if name.starts_with("try:") { named } else { filter.is_empty() || named }
        })
        .collect();
    if let Some(dir) = &listen {
        write_listening(dir, &tag, &speech);
        if only_listen {
            return;
        }
    }

    let edges = band_edges();
    let n = LEAD + speech.iter().map(Vec::len).max().unwrap_or(0) + RATE / 2;
    let nz = noises(n);
    let level = 10f32.powf(VOICE_DB / 20.);
    // The voices: at -26 dBFS, and the quiet microphone's.
    let mut voices: Vec<Voice> = Vec::new();
    for s in &speech {
        voices.push(Voice::new(s, n, level, &edges));
    }
    for &l in &QUIET_LEVELS {
        for s in &speech {
            voices.push(Voice::new(s, n, 10f32.powf(l / 20.), &edges));
        }
    }
    let mut scenes: Vec<Scene> = Vec::new();
    for k in 0..KINDS.len() {
        for vi in 0..2 {
            let noise = kind_noise(k, &nz, &speech[1 - vi], n, level);
            let input = voices[vi].clean.iter().zip(&noise).map(|(c, x)| c + x).collect();
            scenes.push(Scene { table: k, voice: vi, noise, input });
        }
    }
    for (li, &l) in QUIET_LEVELS.iter().enumerate() {
        for (ri, &r) in QUIET_ROOMS.iter().enumerate() {
            for vi in 0..2 {
                let voice = 2 + li * 2 + vi;
                let noise = room_noise(&nz, 10f32.powf((l - r) / 20.));
                let input = voices[voice].clean.iter().zip(&noise).map(|(c, x)| c + x).collect();
                scenes.push(Scene { table: KINDS.len() + li * 3 + ri, voice, noise, input });
            }
        }
    }
    let started = Instant::now();
    // Each voice through each chain alone: the reference for the noisy runs.
    let references: Vec<Vec<f32>> = parallel(rows.len() * voices.len(), |i| {
        let (r, vi) = (i / voices.len(), i % voices.len());
        let v = &voices[vi];
        rows[r].settings.as_ref().map_or_else(|| v.clean.clone(), |st| run(st, &v.clean))
    });
    let clean: Vec<Measured> = (0..rows.len()).map(|r| mean((0..2).map(|vi| measure_clean(&voices[vi], &references[r * voices.len() + vi], &edges)))).collect();
    let results: Vec<Measured> = parallel(rows.len() * scenes.len(), |i| {
        let (r, s) = (i / scenes.len(), i % scenes.len());
        let sc = &scenes[s];
        let out = rows[r].settings.as_ref().map_or_else(|| sc.input.clone(), |st| run(st, &sc.input));
        measure(&voices[sc.voice], &sc.noise, &sc.input, &out, &references[r * voices.len() + sc.voice], &edges)
    });
    let at = |r: usize, s: usize| results[r * scenes.len() + s];
    let table = |r: usize, t: usize| mean(scenes.iter().enumerate().filter(|(_, sc)| sc.table == t).map(|(s, _)| at(r, s)));

    println!("Candela microphone chain: noise left and damage to the voice");
    println!("Voices: two LibriVox readers (public domain), each with the other as the second voice; numbers are the mean of both.");
    println!("Every noise but the second voice is synthesized here (see the example's header); no recorded noise is used.");
    println!("pause: pauses this much further under the voice than they came in (dB, higher better); below: pauses under the voice (dB)");
    println!("segSNRi: frequency-weighted segmental SNR improvement while speaking (dB, higher better)");
    println!("segSNRi compares the output with the clean voice through the same chain, so the chain's own level changes don't count");
    println!("LSD: log-spectral distance to the clean voice in the bands it dominates, each frame's level lined up (dB, lower better)");
    println!("soft: the voice lost in the starts and ends of words against the loud parts around them (dB, lower better)");
    println!("thin: the voice's body (below 500 Hz) lost more than its 1-4 kHz (dB, lower better)");
    println!("LSDc, softc: the same on the clean voice alone");
    println!("level: the voice's level out (dBFS)\n");
    println!("=== Noise kinds, the voice at {VOICE_DB} dBFS ===");
    for (k, (name, how)) in KINDS.iter().enumerate() {
        println!("\n{name} ({how})");
        println!("{:<28} {:>7} {:>7} {:>8} {:>6} {:>6} {:>6} {:>6} {:>6} {:>7}", "", "pause", "below", "segSNRi", "LSD", "LSDc", "soft", "softc", "thin", "level");
        for (r, row) in rows.iter().enumerate() {
            let m = table(r, k);
            let c = clean[r];
            println!(
                "{:<28} {:>7.1} {:>7.1} {:>8.2} {:>6.2} {:>6.2} {:>6.2} {:>6.2} {:>6.2} {:>7.1}",
                row.name, m.pause, m.below, m.seg_snr_i, m.lsd, c.lsd, m.soft, c.soft, m.thin, m.level
            );
        }
    }

    let count = |m: fn(&Voice) -> &Vec<bool>| voices[..2].iter().map(|v| m(v).iter().filter(|&&b| b).count()).sum::<usize>();
    println!(
        "\n=== Consonants: voice lost above 2 kHz (dB, lower better; {} sibilant and {} onset frames) ===",
        count(|v| &v.sibilant),
        count(|v| &v.onset)
    );
    println!("{:<28} {:>9} {:>9} {:>9} {:>9} {:>9} {:>9}", "", "clean s", "clean t/k", "keys s", "keys t/k", "mouse s", "mouse t/k");
    for (r, row) in rows.iter().enumerate() {
        let (keys, mouse) = (table(r, 2), table(r, 3));
        println!(
            "{:<28} {:>9.2} {:>9.2} {:>9.2} {:>9.2} {:>9.2} {:>9.2}",
            row.name,
            clean[r].sib,
            clean[r].ons,
            keys.sib,
            keys.ons,
            mouse.sib,
            mouse.ons
        );
    }

    println!("\n=== A quiet microphone: the voice at -45/-35/-25 dBFS, the room (fans, hiss, keys, mouse) 15/25/35 dB under it ===");
    println!("each cell: below / segSNRi / LSD / level out");
    print!("{:<28}", "");
    for &l in &QUIET_LEVELS {
        for &r in &QUIET_ROOMS {
            print!(" {:>20}", format!("{l:.0}, -{r:.0}"));
        }
    }
    println!();
    for (r, row) in rows.iter().enumerate() {
        print!("{:<28}", row.name);
        for li in 0..3 {
            for ri in 0..3 {
                let m = table(r, KINDS.len() + li * 3 + ri);
                print!(" {:>20}", format!("{:.0}/{:.1}/{:.2}/{:.0}", m.below, m.seg_snr_i, m.lsd, m.level));
            }
        }
        println!();
    }
    if want_levels {
        levels(&voices[..2], &scenes, &nz, &edges);
    }
    println!("\nmeasured in {:.1} s", started.elapsed().as_secs_f32());

    // What each chain costs, one at a time on one thread: 20 s of a voice in
    // all the noises, in 10 ms blocks.
    println!("\n=== Cost: share of one core for 10 ms blocks (real-time factor) and delay ===");
    let long: Vec<f32> = scenes[8].input.iter().chain(&scenes[9].input).chain(&scenes[0].input).cycle().take(RATE * 20).copied().collect();
    for row in &rows {
        let Some(s) = &row.settings else { continue };
        let (mut e, _) = Engine::new(RATE as u32, s).expect("48 kHz");
        let mut x = long.clone();
        let mut times: Vec<f64> = Vec::new();
        for (i, b) in x.chunks_mut(480).enumerate() {
            let t = Instant::now();
            e.process(b);
            if i >= 100 {
                times.push(t.elapsed().as_secs_f64());
            }
        }
        times.sort_by(f64::total_cmp);
        let mean = times.iter().sum::<f64>() / times.len() as f64;
        let p99 = times[times.len() * 99 / 100];
        println!(
            "{:<28} real-time factor {:.3} (99th percentile block {:.2} ms of 10), delay {:.1} ms",
            row.name,
            mean / 0.01,
            p99 * 1000.,
            e.latency() as f32 * 1000. / RATE as f32
        );
    }
}

/// Whether the removers work worse on a quiet input: the fans scene and the
/// keyboard's run through noise removal alone (no gain, nothing else), the
/// input scaled from -30 to +6 dB, the output scaled back.
fn levels(voices: &[Voice], scenes: &[Scene], _nz: &Noises, edges: &[(usize, usize, f32)]) {
    println!("\n=== Noise removal alone, by how loud its input is (voice at -26 dBFS moved by the gain) ===");
    println!("each cell: pause / segSNRi / LSD");
    let gains = [-30f32, -20., -10., 0., 6.];
    print!("{:<28}", "");
    for g in gains {
        print!(" {:>16}", format!("{g:+.0} dB"));
    }
    println!();
    for (name, mode, red) in [("Strong 24+24", NoiseMode::Strong, 24.), ("Strong 40+40", NoiseMode::Strong, 40.), ("Light 24+24", NoiseMode::Light, 24.)] {
        let mut s = Settings::off();
        s.noise = NoiseRemoval { mode, reduction_db: red, pause_db: red, expand_db: 0. };
        for (kind, label) in [(0usize, "fans"), (2, "keyboard"), (4, "second voice")] {
            let cells: Vec<Measured> = parallel(gains.len() * 2, |i| {
                let (g, vi) = (gains[i / 2], i % 2);
                let sc = scenes.iter().find(|sc| sc.table == kind && sc.voice == vi).expect("scene");
                let k = 10f32.powf(g / 20.);
                let input: Vec<f32> = sc.input.iter().map(|x| x * k).collect();
                let out: Vec<f32> = run(&s, &input).iter().map(|x| x / k).collect();
                let clean: Vec<f32> = voices[vi].clean.iter().map(|x| x * k).collect();
                let reference: Vec<f32> = run(&s, &clean).iter().map(|x| x / k).collect();
                measure(&voices[vi], &sc.noise, &sc.input, &out, &reference, edges)
            });
            print!("{:<28}", format!("{name}, {label}"));
            for gi in 0..gains.len() {
                let m = mean(cells[gi * 2..gi * 2 + 2].iter().copied());
                print!(" {:>16}", format!("{:.0}/{:.1}/{:.2}", m.pause, m.seg_snr_i, m.lsd));
            }
            println!();
        }
    }
}

/// Three short sets to listen to: fans, keyboard and mouse, a quiet microphone;
/// each the input and the chain's output at Medium and High.
fn write_listening(dir: &Path, tag: &str, speech: &[Vec<f32>; 2]) {
    std::fs::create_dir_all(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    let lead = RATE;
    let gap = (0.6 * RATE as f32) as usize;
    let n = lead + speech[0].len() + gap + speech[1].len() + RATE / 2;
    let mut clean = vec![0f32; n];
    clean[lead..lead + speech[0].len()].copy_from_slice(&speech[0]);
    let b0 = lead + speech[0].len() + gap;
    clean[b0..b0 + speech[1].len()].copy_from_slice(&speech[1]);
    let speaking_rms = |x: &[f32]| {
        let loud = x.chunks(480).map(rms).fold(0f32, f32::max);
        rms(&x.chunks(480).filter(|c| rms(c) > loud * 0.1).flat_map(|c| c.iter().copied()).collect::<Vec<f32>>())
    };
    let r = speaking_rms(&clean);
    let nz = noises(n);
    let at = |db_: f32| {
        let mut c = clean.clone();
        scale(&mut c, 10f32.powf(db_ / 20.) / r);
        c
    };
    let mix = |c: &[f32], x: &[f32]| -> Vec<f32> { c.iter().zip(x).map(|(a, b)| a + b).collect() };
    let v26 = 10f32.powf(-26. / 20.);
    let fans = mix(&at(-26.), &nz.fan.iter().map(|f| f * v26 * 10f32.powf(-20. / 20.)).collect::<Vec<f32>>());
    let keys: Vec<f32> = nz.keys.iter().zip(&nz.mouse).map(|(k, m)| k * v26 * 10f32.powf(9. / 20.) + m * v26 * 10f32.powf(3. / 20.)).collect();
    let keys = mix(&at(-26.), &keys);
    let quiet = mix(&at(-45.), &room_noise(&nz, 10f32.powf((-45. - 25.) / 20.)));
    let sets = [("fans", fans), ("keyboard", keys), ("quiet-voice", quiet), ("clean-voice", at(-26.))];
    let chains: Vec<(String, Settings)> = if tag == "beta23" {
        vec![("beta23-medium".into(), beta23(NoiseStrength::Medium)), ("beta23-high".into(), beta23(NoiseStrength::High))]
    } else {
        let mut high = Preset::CleanVoice.settings();
        NoiseStrength::High.apply(&mut high.noise);
        vec![(format!("{tag}-medium"), Preset::CleanVoice.settings()), (format!("{tag}-high"), high)]
    };
    for (name, input) in &sets {
        write_wav(&dir.join(format!("{name}-0-input.wav")), input);
        for (cname, s) in &chains {
            write_wav(&dir.join(format!("{name}-{cname}.wav")), &run(s, input));
        }
    }
    println!("wrote {} sets to {}", sets.len(), dir.display());
}
