//! A generated song that works on every platform: kick drum on every beat, snare
//! on the backbeat, hi-hats, a bass line and a chord, with a few seconds of quiet
//! now and then (loopback capture delivers nothing while nothing plays). Demo mode
//! uses it where there is no native backend, and the tests drive the capture
//! thread with it.

use super::{SoundError, Source, Waker};
use std::f32::consts::TAU;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Settings of the generated song.
#[derive(Clone, Debug)]
pub struct Synthetic {
    pub bpm: f32,
    pub sample_rate: u32,
    /// Every `cycle`, the last `quiet` of it is silence (none: always playing).
    pub quiet: Option<(Duration, Duration)>,
    /// When the song started.
    pub start: Instant,
}

impl Synthetic {
    /// The demo song: 120 BPM at 48 kHz, quiet for 4 s every 40 s.
    pub fn demo() -> Self {
        Self {
            bpm: 120.0,
            sample_rate: 48_000,
            quiet: Some((Duration::from_secs(40), Duration::from_secs(4))),
            start: Instant::now(),
        }
    }

    /// The demo song for one source: the default output plays the demo song, any
    /// other source a song of its own tempo, so their lights differ.
    pub fn demo_for(source: &candela_core::audio::AudioSourceRef) -> Self {
        let bpm = match source {
            candela_core::audio::AudioSourceRef::DefaultOutput => 120.0,
            other => {
                let tag = u32::from_str_radix(&other.tag(), 16).unwrap_or(0);
                90.0 + (tag % 60) as f32
            }
        };
        Self {
            bpm,
            ..Self::demo()
        }
    }

    /// Whether the song is quiet `t` seconds after its start.
    pub fn is_quiet(&self, t: f64) -> bool {
        self.quiet.is_some_and(|(cycle, quiet)| {
            let cycle = cycle.as_secs_f64().max(1e-3);
            t.rem_euclid(cycle) >= cycle - quiet.as_secs_f64()
        })
    }
}

/// The song's sample at `t` seconds; `noise` is white noise in -1..1.
pub(crate) fn sample(bpm: f32, t: f64, noise: f32) -> f32 {
    let beat = 60.0 / f64::from(bpm.clamp(30.0, 300.0));
    let beats = t / beat;
    let since = ((beats.fract()) * beat) as f32;
    let bar = (beats / 4.0) as u64;
    let in_bar = beats as u64 % 4;
    // Kick: a falling sine burst on every beat.
    let kick = (-since / 0.06).exp() * (TAU * (50.0 + 70.0 * (-since / 0.015).exp()) * since).sin();
    // Snare on beats 2 and 4: noise with a body.
    let snare = if in_bar % 2 == 1 {
        (-since / 0.08).exp() * (0.6 * noise + 0.4 * (TAU * 190.0 * since).sin())
    } else {
        0.0
    };
    // Hi-hat on every eighth: short noise.
    let eighth = (since as f64 % (beat / 2.0)) as f32;
    let hat = (-eighth / 0.015).exp() * noise;
    // Bass: A then D, one bar each, with a little edge.
    let tf = t as f32;
    let root = if bar.is_multiple_of(2) { 55.0 } else { 73.42 };
    let bass = (TAU * root * tf).sin() + 0.3 * (TAU * 2.0 * root * tf).sin();
    // A chord swelling over two bars.
    let swell = 0.5 - 0.5 * (TAU * tf / (8.0 * beat as f32)).cos();
    let chord = [220.0, 277.18, 329.63]
        .iter()
        .map(|f| (TAU * f * tf).sin())
        .sum::<f32>()
        / 3.0;
    0.45 * kick + 0.2 * snare + 0.06 * hat + 0.15 * bass + 0.08 * swell * chord
}

/// A tiny deterministic noise source (xorshift).
pub(crate) struct Noise(u64);

impl Noise {
    pub(crate) fn new() -> Self {
        Self(0x9e37_79b9_7f4a_7c15)
    }

    pub(crate) fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 23) as f32 - 1.0
    }
}

/// Plays the song in real time: each read returns the samples due since the last.
pub(crate) struct SyntheticSource {
    song: Synthetic,
    waker: Arc<Waker>,
    /// Frames produced so far, counted from the song's start.
    produced: u64,
    noise: Noise,
}

impl SyntheticSource {
    pub(crate) fn new(song: Synthetic, waker: Arc<Waker>) -> Self {
        // Start at "now" in the song rather than replaying it from the beginning.
        let produced = (song.start.elapsed().as_secs_f64() * f64::from(song.sample_rate)) as u64;
        Self {
            song,
            waker,
            produced,
            noise: Noise::new(),
        }
    }
}

impl Source for SyntheticSource {
    fn backend(&self) -> &'static str {
        "synthetic"
    }

    fn device(&self) -> Option<String> {
        Some("Demo song".into())
    }

    fn sample_rate(&self) -> u32 {
        self.song.sample_rate
    }

    fn channels(&self) -> u16 {
        2
    }

    fn read(&mut self, buf: &mut Vec<f32>, timeout: Duration) -> Result<(), SoundError> {
        let rate = f64::from(self.song.sample_rate.max(1));
        // Packets of 10 ms, like a sound card's.
        let packet = (rate / 100.0) as u64;
        let due = |s: &Self| (s.song.start.elapsed().as_secs_f64() * rate) as u64;
        let deadline = Instant::now() + timeout;
        loop {
            if self.waker.stopped() {
                return Ok(());
            }
            let end = due(self);
            if end >= self.produced + packet {
                let before = buf.len();
                for frame in self.produced..end {
                    let t = frame as f64 / rate;
                    // Like loopback capture: nothing at all while nothing plays.
                    if !self.song.is_quiet(t) {
                        let x = sample(self.song.bpm, t, self.noise.next());
                        buf.extend_from_slice(&[x, x]);
                    }
                }
                self.produced = end;
                if buf.len() > before {
                    return Ok(());
                }
            }
            let now = Instant::now();
            if now >= deadline {
                return Ok(());
            }
            let next = Duration::from_secs_f64(
                (self.produced + packet).saturating_sub(due(self)) as f64 / rate,
            );
            self.waker.sleep_until(deadline.min(now + next));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::Analyzer;

    #[test]
    fn the_song_has_beats_bass_and_quiet() {
        let song = Synthetic {
            quiet: Some((Duration::from_secs(10), Duration::from_secs(2))),
            ..Synthetic::demo()
        };
        assert!(!song.is_quiet(1.0) && song.is_quiet(9.0) && !song.is_quiet(10.5));
        let mut a = Analyzer::new(48_000, true);
        let mut noise = Noise::new();
        let samples: Vec<f32> = (0..48_000 * 6)
            .map(|i| sample(120.0, f64::from(i) / 48_000.0, noise.next()))
            .collect();
        let (mut beats, mut bass, mut count) = (0, 0.0, 0);
        a.push(&samples, 1, &mut |v| {
            beats += usize::from(v.beat == 1.0);
            bass += v.bass;
            count += 1;
        });
        // Two beats a second; the first second fills the beat history.
        assert!((9..=11).contains(&beats), "{beats} beats");
        assert!(bass / count as f32 > 0.5, "the bass shows");
        assert!(samples.iter().all(|x| x.abs() <= 1.0), "no clipping");
    }

    #[test]
    fn reads_come_in_real_time_and_stop_on_request() {
        let waker = Arc::new(Waker::new().unwrap());
        let song = Synthetic {
            quiet: None,
            ..Synthetic::demo()
        };
        let mut s = SyntheticSource::new(song, Arc::clone(&waker));
        assert_eq!(
            (s.sample_rate(), s.channels(), s.backend()),
            (48_000, 2, "synthetic")
        );
        let mut buf = Vec::new();
        let t = Instant::now();
        while t.elapsed() < Duration::from_millis(200) {
            s.read(&mut buf, Duration::from_millis(50)).unwrap();
        }
        // About 200 ms of stereo at 48 kHz (each read waits for a 10 ms packet).
        let frames = buf.len() / 2;
        assert!((8_000..=11_500).contains(&frames), "{frames}");
        waker.stop();
        let t = Instant::now();
        s.read(&mut buf, Duration::from_secs(5)).unwrap();
        assert!(
            t.elapsed() < Duration::from_millis(100),
            "returns once stopped"
        );
    }
}
