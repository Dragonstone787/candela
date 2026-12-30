//! The stream mix's engine, the same on every system (section 3.8.1 of
//! docs/protocols/windows-audio-mixes.md): each channel's sound waits in a FIFO,
//! is resampled to the microphone's rate with drift control, multiplied by its
//! compensation and its stream level (each ramped), summed with the others, and
//! limited to −1 dBFS. The mix thread calls [`Mixer::render`] for as many frames
//! as the ring wants, paced by the microphone (4.4), so the mix runs on the
//! microphone's clock. Meters follow each channel (after the compensation, before
//! the stream level: what the program plays) and the mix.

use super::drift::Drift;
use super::levels::{COMPENSATION_FALL_MS, COMPENSATION_HOLD_MS, Ramp, ramp_frames};
use super::resample::Resampler;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Inside Candela every channel is 48 kHz stereo float (9.1).
pub const MIX_RATE: u32 = 48_000;
pub const MIX_CHANNELS: usize = 2;
/// A channel's FIFO is kept at this fill (8.4).
pub const FIFO_TARGET_MS: u32 = 20;
/// Sound older than this is dropped from a FIFO (8.4): a capture that stalled
/// must not add its delay to the stream for good.
pub const FIFO_MAX_MS: u32 = 100;
/// The ceiling of the sum: −1 dBFS (9.4).
pub const LIMIT: f32 = 0.891_250_9;
/// How fast the limiter lets go again (my choice).
const LIMITER_RELEASE_MS: f64 = 100.0;
/// A sample beyond this is a broken capture, not sound: it counts as silence.
const WILD: f32 = 16.0;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Where a capture thread leaves a channel's sound for the mix thread:
/// interleaved stereo at the channel's rate, the oldest dropped beyond
/// [`FIFO_MAX_MS`].
pub struct Fifo {
    rate: u32,
    inner: Mutex<FifoInner>,
}

#[derive(Default)]
struct FifoInner {
    samples: VecDeque<f32>,
    dropped: u64,
}

impl Fifo {
    /// An empty FIFO for stereo sound at `rate`.
    pub fn new(rate: u32) -> Arc<Fifo> {
        Arc::new(Fifo { rate: rate.max(1), inner: Mutex::new(FifoInner::default()) })
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// The most frames it holds.
    pub fn max_frames(&self) -> usize {
        (u64::from(self.rate) * u64::from(FIFO_MAX_MS) / 1000) as usize
    }

    /// Appends interleaved stereo frames; drops the oldest beyond the limit.
    /// Samples that aren't numbers, or are far beyond full scale, become silence.
    pub fn push(&self, samples: &[f32]) {
        let mut inner = lock(&self.inner);
        let whole = samples.len() - samples.len() % MIX_CHANNELS;
        inner.samples.extend(samples[..whole].iter().map(|&v| if v.is_finite() && v.abs() <= WILD { v } else { 0.0 }));
        let max = self.max_frames() * MIX_CHANNELS;
        if inner.samples.len() > max {
            let extra = inner.samples.len() - max;
            inner.samples.drain(..extra);
            inner.dropped += (extra / MIX_CHANNELS) as u64;
        }
    }

    /// Frames held.
    #[cfg(test)]
    pub fn frames(&self) -> usize {
        lock(&self.inner).samples.len() / MIX_CHANNELS
    }

    /// Frames dropped so far because the mix fell behind.
    pub fn dropped(&self) -> u64 {
        lock(&self.inner).dropped
    }

    /// Moves everything held into `resampler`.
    fn drain_into(&self, resampler: &mut Resampler) {
        let mut inner = lock(&self.inner);
        let (a, b) = inner.samples.as_slices();
        resampler.push(a);
        resampler.push(b);
        inner.samples.clear();
    }

    pub fn clear(&self) {
        lock(&self.inner).samples.clear();
    }
}

/// A compensation to rise to: after `wait` more frames, over `frames`.
#[derive(Clone, Copy)]
struct Rise {
    wait: u32,
    to: f32,
    frames: u32,
}

/// One channel in the mix.
struct Input {
    id: String,
    fifo: Arc<Fifo>,
    resampler: Resampler,
    drift: Drift,
    /// The nominal step: the channel's rate over the microphone's.
    ratio: f64,
    /// Gain undoing the session level (option A), ramped.
    compensation: Ramp,
    /// A higher compensation that waits for the quieter capture to arrive.
    rise: Option<Rise>,
    /// The stream level, ramped.
    stream: Ramp,
    /// Taking from the FIFO: it reached its target fill once and hasn't run dry.
    started: bool,
    /// The loudest sample since the meters were read (after the compensation).
    peak: f32,
    underruns: u64,
}

impl Input {
    fn target(&self) -> f64 {
        f64::from(self.fifo.rate()) * f64::from(FIFO_TARGET_MS) / 1000.0
    }
}

/// What one channel is doing, for the status.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InputState {
    pub id: String,
    /// The loudest sample since the last read (after the compensation, before
    /// the stream level), full scale 1.
    pub peak: f32,
    /// Its sound reaches the mix (the FIFO filled once and hasn't run dry).
    pub running: bool,
    /// Drift control's correction now, in parts per million.
    pub ppm: f64,
    /// The FIFO's low-passed fill, in milliseconds.
    pub fill_ms: f64,
    pub underruns: u64,
    pub dropped: u64,
}

/// The engine: channels in, the stream mix out at the microphone's rate.
pub struct Mixer {
    rate: u32,
    inputs: Vec<Input>,
    scratch: Vec<f32>,
    /// In `f64`: near 1 a 100 ms release moves the gain by less than an `f32`
    /// can show, and it would stick just under 1.
    limiter_gain: f64,
    release: f64,
    limited: bool,
    peak: f32,
}

impl Mixer {
    /// A mixer whose output runs at `rate` (the microphone's), stereo.
    pub fn new(rate: u32) -> Mixer {
        let rate = rate.max(1);
        Mixer {
            rate,
            inputs: Vec::new(),
            scratch: Vec::new(),
            limiter_gain: 1.0,
            release: 1.0 - (-1.0 / (LIMITER_RELEASE_MS / 1000.0 * f64::from(rate))).exp(),
            limited: false,
            peak: 0.0,
        }
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Adds channel `id` reading `fifo`, or gives an existing one this FIFO
    /// (starting it over when it is another).
    pub fn add(&mut self, id: &str, fifo: Arc<Fifo>, compensation: f32, stream: f32) {
        let ramp = ramp_frames(super::levels::STREAM_RAMP_MS, self.rate);
        let ratio = f64::from(fifo.rate()) / f64::from(self.rate);
        if let Some(input) = self.inputs.iter_mut().find(|i| i.id == id) {
            if !Arc::ptr_eq(&input.fifo, &fifo) {
                input.fifo = fifo;
                input.ratio = ratio;
                input.resampler = Resampler::new(MIX_CHANNELS, ratio);
                input.started = false;
            }
            return;
        }
        let target = f64::from(fifo.rate()) * f64::from(FIFO_TARGET_MS) / 1000.0;
        self.inputs.push(Input {
            id: id.to_string(),
            drift: Drift::new(target, f64::from(fifo.rate())),
            resampler: Resampler::new(MIX_CHANNELS, ratio),
            ratio,
            fifo,
            compensation: Ramp::new(compensation, ramp),
            rise: None,
            stream: Ramp::new(stream, ramp),
            started: false,
            peak: 0.0,
            underruns: 0,
        });
    }

    /// Takes channel `id` out.
    pub fn remove(&mut self, id: &str) {
        self.inputs.retain(|i| i.id != id);
    }

    /// The channels in the mix.
    #[cfg(test)]
    pub fn ids(&self) -> Vec<String> {
        self.inputs.iter().map(|i| i.id.clone()).collect()
    }

    /// Moves channel `id`'s gains: its stream level over 20 ms, and its
    /// compensation after a change of the program's session level, which the
    /// capture only shows some time later (3.7.3). The two must never be high
    /// together, or the stream gets a burst at full scale, so the compensation
    /// moves on the quiet side of the change: down at once (over
    /// [`COMPENSATION_FALL_MS`], before the louder capture arrives), up only
    /// after [`COMPENSATION_HOLD_MS`] (once the quieter capture has arrived),
    /// then over `compensation_ms`.
    pub fn set_gains(&mut self, id: &str, compensation: f32, compensation_ms: u32, stream: f32) {
        let rate = self.rate;
        if let Some(input) = self.inputs.iter_mut().find(|i| i.id == id) {
            let (now, target) = (input.compensation.now(), input.compensation.target());
            let heading_for = input.rise.map_or(target, |r| r.to);
            if heading_for != compensation {
                if compensation > now.min(target) {
                    // A rise under way stops where it is; a fall goes on to its
                    // end, and the rise starts from there.
                    if target > now {
                        input.compensation.jump(now);
                    }
                    let wait = ramp_frames(COMPENSATION_HOLD_MS, rate);
                    input.rise = Some(Rise { wait, to: compensation, frames: ramp_frames(compensation_ms, rate) });
                } else {
                    input.rise = None;
                    input.compensation = Ramp::new(now, ramp_frames(COMPENSATION_FALL_MS, rate));
                    input.compensation.set(compensation);
                }
            }
            input.stream.set(stream);
        }
    }

    /// Mixes interleaved stereo frames into `out` (all of it), and says whether
    /// the limiter worked on them.
    pub fn render(&mut self, out: &mut [f32]) -> bool {
        out.fill(0.0);
        let frames = out.len() / MIX_CHANNELS;
        let dt = frames as f64 / f64::from(self.rate);
        if self.scratch.len() < out.len() {
            self.scratch.resize(out.len(), 0.0);
        }
        for input in &mut self.inputs {
            input.fifo.drain_into(&mut input.resampler);
            let fill = input.resampler.buffered();
            if !input.started {
                if fill < input.target() {
                    continue;
                }
                input.started = true;
                let ppm = input.drift.ppm();
                input.drift.reset(ppm);
            }
            let correction = input.drift.update(fill, dt);
            let step = input.ratio * (1.0 + correction);
            let scratch = &mut self.scratch[..frames * MIX_CHANNELS];
            let made = input.resampler.pull(scratch, step);
            if made < frames {
                input.underruns += 1;
                scratch[made * MIX_CHANNELS..].fill(0.0);
                // Ran dry: wait until the FIFO holds its target again.
                input.started = false;
            }
            for (o, s) in out.chunks_exact_mut(MIX_CHANNELS).zip(scratch.chunks_exact(MIX_CHANNELS)) {
                if let Some(rise) = &mut input.rise {
                    rise.wait = rise.wait.saturating_sub(1);
                    if rise.wait == 0 {
                        input.compensation = Ramp::new(input.compensation.now(), rise.frames);
                        input.compensation.set(rise.to);
                        input.rise = None;
                    }
                }
                let comp = input.compensation.advance();
                let stream = input.stream.advance();
                for (o, s) in o.iter_mut().zip(s) {
                    let v = s * comp;
                    input.peak = input.peak.max(v.abs());
                    *o += v * stream;
                }
            }
        }
        self.limit(out)
    }

    /// Keeps `out` at or below [`LIMIT`]: the gain drops at once to what the
    /// loudest frame needs and recovers over about 100 ms.
    fn limit(&mut self, out: &mut [f32]) -> bool {
        let mut limited = false;
        for frame in out.chunks_exact_mut(MIX_CHANNELS) {
            let loudest = frame.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            let room = if loudest > LIMIT { f64::from(LIMIT / loudest) } else { 1.0 };
            let mut recovered = self.limiter_gain + (1.0 - self.limiter_gain) * self.release;
            if recovered > 0.999_99 {
                recovered = 1.0;
            }
            self.limiter_gain = recovered.min(room);
            if self.limiter_gain < 1.0 {
                limited = true;
            }
            let gain = self.limiter_gain as f32;
            for v in frame.iter_mut() {
                *v *= gain;
                self.peak = self.peak.max(v.abs());
            }
        }
        self.limited = limited;
        limited
    }

    /// Each channel's state, its peak reset.
    pub fn take_states(&mut self) -> Vec<InputState> {
        self.inputs
            .iter_mut()
            .map(|i| {
                let rate = f64::from(i.fifo.rate());
                InputState {
                    id: i.id.clone(),
                    peak: std::mem::take(&mut i.peak),
                    running: i.started,
                    ppm: i.drift.ppm(),
                    fill_ms: i.drift.fill().map_or(0.0, |f| f / rate * 1000.0),
                    underruns: i.underruns,
                    dropped: i.fifo.dropped(),
                }
            })
            .collect()
    }

    /// The mix's loudest sample since the last read (after the limiter), reset.
    pub fn take_peak(&mut self) -> f32 {
        std::mem::take(&mut self.peak)
    }

    /// The limiter worked on the last block.
    pub fn limited(&self) -> bool {
        self.limited
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    fn tone(level: f32, freq: f32, rate: u32, frames: usize, from: usize) -> Vec<f32> {
        (from..from + frames)
            .flat_map(|n| {
                let v = level * (TAU * freq * n as f32 / rate as f32).sin();
                [v, v]
            })
            .collect()
    }

    /// Feeds `fifo` 10 ms packets and renders 2 ms blocks for `ms` milliseconds;
    /// returns everything rendered.
    fn play(mixer: &mut Mixer, fifos: &[(&Arc<Fifo>, f32)], ms: usize) -> Vec<f32> {
        let mut out = Vec::new();
        let mut block = vec![0.0; 96 * 2];
        for t in 0..ms / 2 {
            if t % 5 == 0 {
                for (fifo, level) in fifos {
                    let rate = fifo.rate() as usize;
                    let packet = rate / 100;
                    fifo.push(&tone(*level, 1000.0, fifo.rate(), packet, t / 5 * packet));
                }
            }
            mixer.render(&mut block);
            out.extend_from_slice(&block);
        }
        out
    }

    fn peak(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0f32, |m, v| m.max(v.abs()))
    }

    #[test]
    fn a_channel_starts_once_its_fifo_holds_20_ms_and_plays_at_its_stream_level() {
        let mut mixer = Mixer::new(48_000);
        let fifo = Fifo::new(48_000);
        mixer.add("game", Arc::clone(&fifo), 1.0, 0.5);
        let out = play(&mut mixer, &[(&fifo, 0.8)], 1000);
        // Nothing until the FIFO holds 20 ms: two packets, the second at 10 ms.
        assert_eq!(peak(&out[..2 * 48 * 9]), 0.0);
        // Then the tone at 0.8 × 0.5.
        let late = &out[out.len() / 2..];
        assert!((peak(late) - 0.4).abs() < 0.01, "peak {}", peak(late));
        let states = mixer.take_states();
        assert!(states[0].running && (states[0].peak - 0.8).abs() < 0.01, "{states:?}");
        assert_eq!(states[0].underruns, 0);
        assert_eq!(mixer.take_states()[0].peak, 0.0, "reading resets the meter");
    }

    #[test]
    fn mute_and_levels_ramp_without_jumps() {
        let mut mixer = Mixer::new(48_000);
        let fifo = Fifo::new(48_000);
        mixer.add("music", Arc::clone(&fifo), 1.0, 1.0);
        play(&mut mixer, &[(&fifo, 0.5)], 500);
        // Muted (stream level 0): silent after the 20 ms ramp, and the meter
        // still shows the program playing.
        mixer.set_gains("music", 1.0, 50, 0.0);
        let out = play(&mut mixer, &[(&fifo, 0.5)], 200);
        assert!(peak(&out[2 * 48 * 22..]) < 1e-6, "muted: {}", peak(&out[2 * 48 * 22..]));
        assert!(peak(&out[..2 * 48 * 5]) > 0.1, "the ramp starts from where it was");
        assert!((mixer.take_states()[0].peak - 0.5).abs() < 0.01);
        // Monitor at a quarter, stream back at full: compensation × 4 brings the
        // captured quarter back to full.
        mixer.set_gains("music", 4.0, 50, 1.0);
        let out = play(&mut mixer, &[(&fifo, 0.125)], 500);
        assert!((peak(&out[out.len() / 2..]) - 0.5).abs() < 0.01);
    }

    #[test]
    fn a_session_level_change_never_bursts_while_the_capture_still_has_the_old_level() {
        // The stream level is 0.2, so a tone of 0.5 at session level 1 is 0.1 in
        // the mix, far under the limiter.
        let mut mixer = Mixer::new(48_000);
        let fifo = Fifo::new(48_000);
        mixer.add("game", Arc::clone(&fifo), 1.0, 0.2);
        play(&mut mixer, &[(&fifo, 0.5)], 500);
        // Monitor to "stream only": the session level goes to 0.001 and the
        // compensation to 1000, but the capture keeps the old level for 60 ms.
        mixer.set_gains("game", 1000.0, 50, 0.2);
        let lag = play(&mut mixer, &[(&fifo, 0.5)], 60);
        assert!(peak(&lag) < 0.11, "burst of {}", peak(&lag));
        let after = play(&mut mixer, &[(&fifo, 0.0005)], 600);
        assert!(peak(&after) < 0.11, "burst of {}", peak(&after));
        assert!((peak(&after[after.len() / 2..]) - 0.1).abs() < 0.005, "the stream level is back: {}", peak(&after[after.len() / 2..]));
        // And back up: the compensation is down before the louder capture comes.
        mixer.set_gains("game", 1.0, 50, 0.2);
        let lag = play(&mut mixer, &[(&fifo, 0.0005)], 20);
        let after = play(&mut mixer, &[(&fifo, 0.5)], 400);
        assert!(peak(&lag) < 0.11 && peak(&after) < 0.11, "burst of {} / {}", peak(&lag), peak(&after));
        assert!((peak(&after[after.len() / 2..]) - 0.1).abs() < 0.005);
        // A change taken back within the wait: the rise never happens.
        mixer.set_gains("game", 1000.0, 50, 0.2);
        play(&mut mixer, &[(&fifo, 0.5)], 40);
        mixer.set_gains("game", 1.0, 50, 0.2);
        let out = play(&mut mixer, &[(&fifo, 0.5)], 400);
        assert!((peak(&out) - 0.1).abs() < 0.005, "{}", peak(&out));
    }

    #[test]
    fn the_sum_is_limited_to_minus_one_dbfs() {
        let mut mixer = Mixer::new(48_000);
        let a = Fifo::new(48_000);
        let b = Fifo::new(48_000);
        mixer.add("a", Arc::clone(&a), 1.0, 1.0);
        mixer.add("b", Arc::clone(&b), 1.0, 1.0);
        let out = play(&mut mixer, &[(&a, 0.9), (&b, 0.9)], 500);
        assert!(peak(&out) <= LIMIT + 1e-6, "peak {}", peak(&out));
        assert!(mixer.limited());
        assert!(mixer.take_peak() <= LIMIT + 1e-6);
        // Quiet again: the limiter lets go.
        let out = play(&mut mixer, &[(&a, 0.1), (&b, 0.1)], 1500);
        assert!(!mixer.limited());
        assert_eq!(mixer.limiter_gain, 1.0, "fully let go, not stuck just under 1");
        assert!((peak(&out[out.len() / 2..]) - 0.2).abs() < 0.01);
    }

    #[test]
    fn a_44100_channel_is_converted_to_the_microphones_48000() {
        let mut mixer = Mixer::new(48_000);
        let fifo = Fifo::new(44_100);
        mixer.add("line", Arc::clone(&fifo), 1.0, 1.0);
        let out = play(&mut mixer, &[(&fifo, 0.5)], 2000);
        let late = &out[out.len() / 2..];
        assert!((peak(late) - 0.5).abs() < 0.01, "peak {}", peak(late));
        // 1 kHz at 48 kHz: 48 frames a period, so in the last second the left
        // channel crosses zero upwards about 1000 times.
        let left: Vec<f32> = late.chunks_exact(2).map(|f| f[0]).collect();
        assert_eq!(left.len(), 48_000);
        let ups = left.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        assert!((ups as i64 - 1000).abs() <= 2, "{ups} rising zero crossings in 1 s");
        assert_eq!(mixer.take_states()[0].underruns, 0);
    }

    #[test]
    fn a_stalled_channel_waits_and_old_sound_is_dropped() {
        let mut mixer = Mixer::new(48_000);
        let fifo = Fifo::new(48_000);
        mixer.add("chat", Arc::clone(&fifo), 1.0, 1.0);
        play(&mut mixer, &[(&fifo, 0.5)], 200);
        // The capture stops: one underrun, then the channel waits.
        let mut block = vec![0.0; 96 * 2];
        for _ in 0..50 {
            mixer.render(&mut block);
        }
        let s = mixer.take_states();
        assert!(!s[0].running && s[0].underruns == 1, "{s:?}");
        // A burst of 300 ms arrives at once: only the last 100 ms stay.
        fifo.push(&tone(0.5, 1000.0, 48_000, 14_400, 0));
        assert_eq!(fifo.frames(), 4800);
        assert_eq!(fifo.dropped(), 9600);
        // Wild samples become silence.
        fifo.clear();
        fifo.push(&[f32::NAN, f32::INFINITY, 1e9, 0.25]);
        assert_eq!(fifo.frames(), 2);
        mixer.remove("chat");
        assert!(mixer.ids().is_empty());
    }
}
