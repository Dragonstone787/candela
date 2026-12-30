//! The engines: one microphone's chain ([`Engine`]) or one output's
//! ([`OutputEngine`], `output.rs`), run by a host on its audio thread, and the
//! handle its settings thread changes the settings through.
//!
//! ```text
//! let (mut engine, mut handle) = Engine::new(48000, &settings)?;   // any thread
//! engine.process(&mut block);              // audio thread, any block length
//! handle.set(&new_settings);               // settings thread, at any time
//! ```
//!
//! [`Engine::new`] allocates everything the chain needs, the noise remover the
//! settings ask for included, so call it off the audio thread; drop the engine
//! off it too. [`Engine::process`] works on mono samples in place and never
//! allocates, locks, waits, logs or panics, with two exceptions inside the noise
//! removers' libraries: RNNoise's FFT makes its plans the first time a thread
//! runs it (once, in the audio thread's first frame of Light noise removal), and
//! DeepFilterNet's model allocates in every frame it runs (Strong noise removal,
//! see `noise::deepfilter`). New settings reach it through a lock-free hand-over
//! (`handover.rs`) at the start of a block; everything is ramped, so changes
//! don't click. The engine also watches its input before anything touches it:
//! the loudest sample and how many arrived at full scale, which a microphone set
//! too loud sends (clipping before the effects, which nothing after can undo);
//! the handle reads them ([`Handle::input_meter`]) through two atomics.
//!
//! Whether noise removal really works, not only whether it is on, is the
//! [`NoiseWatch`]'s (`health.rs`): the host asks it now and then, and it
//! rebuilds a remover that stopped working, with a backoff, or tells the host to
//! rebuild the engine.

#![cfg_attr(not(test), deny(clippy::indexing_slicing, clippy::unwrap_used, clippy::expect_used, clippy::panic))]

mod handover;
mod health;
mod output;
#[cfg(test)]
mod tests;

pub use health::{Action, NoiseReport, NoiseWatch, Restart};
pub use output::{MAX_CHANNELS, OutputEngine, OutputHandle};

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use self::handover::{Shared, Update};
use crate::dsp::biquad::{Equaliser, LowCut};
use crate::dsp::compressor::Compressor;
use crate::dsp::declick::Declick;
use crate::dsp::gate::Gate;
use crate::dsp::level::Level;
use crate::dsp::limiter::Limiter;
use crate::dsp::CHUNK;
use crate::noise::{self, Counters, Light, NoiseStage, Strong, Unavailable};
use crate::settings::{NoiseMode, Settings};

/// The rates the engine runs at. The noise removers need 48 kHz.
pub const MIN_RATE: u32 = 16000;
pub const MAX_RATE: u32 = 192000;

/// How many frames [`Engine::process_interleaved`] mixes down at a time.
const SCRATCH: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// A rate outside [`MIN_RATE`]..=[`MAX_RATE`].
    Rate(u32),
    /// An output with no channels or more than [`MAX_CHANNELS`].
    Channels(usize),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Rate(r) => write!(f, "the effects run at {MIN_RATE} to {MAX_RATE} Hz, not {r} Hz"),
            Error::Channels(n) => write!(f, "the effects run on 1 to {MAX_CHANNELS} channels, not {n}"),
        }
    }
}

impl std::error::Error for Error {}

/// What the engine does with noise removal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoiseStatus {
    /// Off in the settings (or a reduction of 0 dB).
    Off,
    /// The remover runs (it fades in once it has warmed up, 100 ms).
    Running(NoiseMode),
    /// Skipped: the removers run at 48 kHz only.
    WrongRate,
    /// Skipped: this build of the engine doesn't have that remover.
    NotBuilt,
    /// Skipped: the remover's model didn't load.
    Failed,
}

/// A sample at least this loud arrived at full scale: the microphone (or
/// Windows' level for it) clipped it before the effects. 16-bit full scale is
/// 32767/32768, 0.99997.
pub const CLIPPED: f32 = 0.999;
/// The largest sample a chain takes in, as a gain: 40 dB over full scale, far
/// more than any sound that means something. Anything beyond goes in as this,
/// so that no filter overflows (a sample near the largest `f32` would, and
/// leave not-a-number in the stages' memory for good).
pub const INPUT_LIMIT: f32 = 100.0;

/// What the engine's input has done, for the host to show.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InputMeter {
    /// The loudest sample since the handle last looked, as a gain (1 is full
    /// scale), before the input gain.
    pub peak: f32,
    /// How many samples have arrived at full scale ([`CLIPPED`]) since the engine
    /// started.
    pub clipped: u64,
    /// The input gain now in dB: the one set, or the automatic level's (see
    /// [`InputGain::auto`](crate::settings::InputGain::auto)); 0 while it is
    /// off.
    pub gain_db: f32,
}

/// The input meter's atomics: the peak as the bits of an `f32` (a positive
/// float's bits order as its values do), and the count.
#[derive(Default)]
struct Meter {
    peak: AtomicU32,
    clipped: AtomicU64,
    /// The input gain now in dB, as the bits of an `f32`.
    gain: AtomicU32,
    /// Samples the engine has processed: whether it still gets sound.
    processed: AtomicU64,
}

/// The engine's state, for the host to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Status {
    pub rate: u32,
    /// The delay the engine adds, in samples ([`Engine::latency`]).
    pub latency: usize,
    pub noise: NoiseStatus,
}

/// Where a remover stands, as the handle knows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Made {
    No,
    Yes,
    Not(Unavailable),
}

/// The remover the settings ask for: none for a reduction of 0 dB.
fn wanted(s: &Settings) -> NoiseMode {
    if s.noise.reduction_db < 0.5 { NoiseMode::Off } else { s.noise.mode }
}

fn status(rate: u32, s: &Settings, made: impl Fn(NoiseMode) -> Made) -> Status {
    let noise = match wanted(s) {
        NoiseMode::Off => NoiseStatus::Off,
        mode => match made(mode) {
            Made::Not(Unavailable::NotBuilt) => NoiseStatus::NotBuilt,
            _ if !NoiseStage::frames_at(rate) => NoiseStatus::WrongRate,
            Made::Not(Unavailable::Failed) => NoiseStatus::Failed,
            Made::Yes => NoiseStatus::Running(mode),
            // Not made yet: the next `set` makes it.
            Made::No => NoiseStatus::Off,
        },
    };
    Status { rate, latency: Engine::latency_at(rate), noise }
}

/// One microphone's chain: input gain, low cut, click removal, noise removal,
/// noise gate, equaliser, compressor, limiter.
pub struct Engine {
    rate: u32,
    shared: Arc<Shared<Update>>,
    settings: Settings,
    meter: Arc<Meter>,
    input_gain: Level,
    low_cut: LowCut,
    declick: Declick,
    noise: NoiseStage,
    /// The sound before noise removal, which the gate listens to.
    key: [f32; CHUNK],
    gate: Gate,
    eq: Equaliser,
    compressor: Compressor,
    limiter: Limiter,
    /// Where the stream is in the current [`CHUNK`].
    phase: usize,
    scratch: Vec<f32>,
}

/// Changes the settings of a running [`Engine`], from the host's settings thread.
pub struct Handle {
    rate: u32,
    shared: Arc<Shared<Update>>,
    settings: Settings,
    meter: Arc<Meter>,
    counters: Arc<Counters>,
    light: Made,
    strong: Made,
}

impl Engine {
    /// A chain for a microphone at `rate` Hz, with `settings` (checked into their
    /// limits first). Loads the noise remover the settings ask for: call it off the
    /// audio thread.
    pub fn new(rate: u32, settings: &Settings) -> Result<(Engine, Handle), Error> {
        if !(MIN_RATE..=MAX_RATE).contains(&rate) {
            return Err(Error::Rate(rate));
        }
        let settings = settings.sanitized();
        let shared = Arc::new(Shared::new());
        let meter = Arc::new(Meter::default());
        let counters = Arc::new(Counters::default());
        let mut handle =
            Handle { rate, shared: shared.clone(), settings, meter: meter.clone(), counters: counters.clone(), light: Made::No, strong: Made::No };
        let mut engine = Engine {
            rate,
            shared,
            settings,
            meter,
            input_gain: Level::new(rate, &settings.input_gain),
            low_cut: LowCut::new(rate, &settings.low_cut),
            declick: Declick::new(rate, &settings.declick),
            noise: NoiseStage::new(rate, &settings.noise, counters),
            key: [0.; CHUNK],
            gate: Gate::new(rate, &settings.gate, NoiseStage::latency(rate)),
            eq: Equaliser::new(rate, 1, &settings.eq),
            compressor: Compressor::new(rate, &settings.compressor),
            limiter: Limiter::new(rate, &settings.limiter),
            phase: 0,
            scratch: vec![0.; SCRATCH],
        };
        let (light, strong) = handle.make(&settings);
        if let Some(l) = light {
            drop(engine.noise.give_light(l, false));
        }
        if let Some(s) = strong {
            drop(engine.noise.give_strong(s, false));
        }
        Ok((engine, handle))
    }

    /// The delay the engine adds at `rate`, in samples, whatever the settings:
    /// click removal's 5 ms (and a little), the noise stage's 40 ms at 48 kHz
    /// with DeepFilterNet built in (20 ms with only RNNoise, none at other rates),
    /// what of the gate's 30 ms lookahead the noise stage doesn't already give,
    /// and the limiter's 1 ms: 46 ms at 48 kHz (2215 samples), 36 ms at
    /// 44.1 kHz. It never changes while the engine runs.
    pub fn latency_at(rate: u32) -> usize {
        let noise = NoiseStage::latency(rate);
        Declick::latency(rate) + noise + Gate::latency(rate, noise) + Limiter::latency(rate)
    }

    pub fn latency(&self) -> usize {
        Self::latency_at(self.rate)
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// The remover being heard, once it has warmed up and begun to fade in.
    pub fn noise_running(&self) -> Option<NoiseMode> {
        self.noise.running()
    }

    /// The settings the engine runs (once the last change has arrived).
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    fn configure(&mut self, snap: bool) {
        let s = self.settings;
        self.input_gain.set(&s.input_gain, snap);
        self.low_cut.set(&s.low_cut, snap);
        self.declick.set(&s.declick);
        self.noise.set(&s.noise, snap);
        self.gate.set(&s.gate, snap);
        self.eq.set(&s.eq, snap);
        self.compressor.set(&s.compressor, snap);
        self.limiter.set(&s.limiter, snap);
    }

    /// Picks up the newest settings, if there are new ones.
    fn pick_up(&mut self) {
        let Some(mut taken) = self.shared.take() else { return };
        let u: &mut Update = taken.update();
        self.settings = u.settings;
        // What the stage doesn't keep (an old remover a new one replaces, or the
        // new one if the old can't go yet) goes back to be freed there.
        if let Some(l) = u.light.take() {
            u.light = self.noise.give_light(l, u.replace);
        }
        if let Some(s) = u.strong.take() {
            u.strong = self.noise.give_strong(s, u.replace);
        }
        self.shared.retire(taken);
        self.configure(false);
    }

    /// Processes one block of mono samples in place. Any length; the output lags
    /// the input by [`Engine::latency`] samples. A sample that isn't a number
    /// goes in as silence, and one beyond [`INPUT_LIMIT`] as that limit.
    pub fn process(&mut self, samples: &mut [f32]) {
        self.pick_up();
        let mut peak = 0f32;
        let mut clipped = 0u64;
        for x in samples.iter_mut() {
            *x = if x.is_finite() { x.clamp(-INPUT_LIMIT, INPUT_LIMIT) } else { 0. };
            let a = x.abs();
            peak = peak.max(a);
            clipped += u64::from(a >= CLIPPED);
        }
        self.meter.peak.fetch_max(peak.to_bits(), Ordering::Relaxed);
        self.meter.processed.fetch_add(samples.len() as u64, Ordering::Relaxed);
        if clipped > 0 {
            self.meter.clipped.fetch_add(clipped, Ordering::Relaxed);
        }
        let mut rest = samples;
        while !rest.is_empty() {
            let n = (CHUNK - self.phase).min(rest.len());
            let (chunk, tail) = rest.split_at_mut(n);
            rest = tail;
            self.input_gain.process(chunk);
            self.low_cut.process(chunk);
            self.declick.process(chunk);
            let key = self.key.get_mut(..n).unwrap_or_default();
            key.copy_from_slice(chunk);
            self.noise.duck(self.input_gain.ducked_db());
            self.noise.process(chunk);
            self.input_gain.listen(chunk, self.noise.voice());
            self.gate.process(chunk, key);
            self.eq.process(chunk);
            self.compressor.process(chunk, 1);
            self.limiter.process(chunk);
            self.phase += n;
            if self.phase >= CHUNK {
                self.phase = 0;
                self.low_cut.tick();
                self.gate.tick();
                self.eq.tick();
            }
        }
        self.meter.gain.store(self.input_gain.gain_db().to_bits(), Ordering::Relaxed);
    }

    /// Processes interleaved frames of `channels` channels in place: the channels
    /// are mixed down to one ([`downmix`]), processed, and the result goes to every
    /// channel ([`spread`]).
    pub fn process_interleaved(&mut self, data: &mut [f32], channels: usize) {
        if channels <= 1 {
            self.process(data);
            return;
        }
        let mut scratch = std::mem::take(&mut self.scratch);
        for frames in data.chunks_mut(SCRATCH * channels) {
            let n = frames.len() / channels;
            if let Some(mono) = scratch.get_mut(..n) {
                downmix(frames, channels, mono);
                self.process(mono);
                spread(mono, channels, frames);
            }
        }
        self.scratch = scratch;
    }
}

impl Handle {
    /// Makes the removers `settings` need that the engine doesn't have (here, on
    /// the settings thread).
    fn make(&mut self, settings: &Settings) -> (Option<Box<Light>>, Option<Box<Strong>>) {
        if !NoiseStage::frames_at(self.rate) {
            return (None, None);
        }
        let mut light = None;
        let mut strong = None;
        match wanted(settings) {
            NoiseMode::Light if self.light == Made::No => match noise::build_light() {
                Ok(r) => {
                    light = Some(r);
                    self.light = Made::Yes;
                }
                Err(why) => self.light = Made::Not(why),
            },
            NoiseMode::Strong if self.strong == Made::No => match noise::build_strong() {
                Ok(r) => {
                    strong = Some(r);
                    self.strong = Made::Yes;
                }
                Err(why) => self.strong = Made::Not(why),
            },
            _ => {}
        }
        (light, strong)
    }

    /// New settings for the engine (checked into their limits first). It picks
    /// them up at the start of its next block and moves to them smoothly. Switching
    /// to a noise remover for the first time loads it here, which takes a moment
    /// for DeepFilterNet.
    pub fn set(&mut self, settings: &Settings) {
        let settings = settings.sanitized();
        self.shared.collect();
        let (light, strong) = self.make(&settings);
        self.post(Update { settings, light, strong, replace: false });
        self.settings = settings;
    }

    /// Hands `update` over; one still waiting gives it what it carried.
    fn post(&mut self, update: Update) {
        let mut update = Box::new(update);
        if let Some(mut old) = self.shared.take_back() {
            // Not picked up yet: what it carried goes with this one.
            update.replace |= old.replace;
            if update.light.is_none() {
                update.light = old.light.take();
            }
            if update.strong.is_none() {
                update.strong = old.strong.take();
            }
        }
        self.shared.post(update);
    }

    /// Makes the remover the settings ask for anew and hands it to the engine,
    /// which takes it in place of the one it has (once that one is silent).
    /// Whether one was made: the reason it wasn't stays in [`Handle::status`].
    pub(crate) fn rebuild_remover(&mut self) -> bool {
        let mode = wanted(&self.settings);
        match mode {
            NoiseMode::Light => self.light = Made::No,
            NoiseMode::Strong => self.strong = Made::No,
            NoiseMode::Off => return false,
        }
        self.shared.collect();
        let settings = self.settings;
        let (light, strong) = self.make(&settings);
        let made = light.is_some() || strong.is_some();
        if made {
            self.post(Update { settings, light, strong, replace: true });
        }
        made
    }

    /// What the watch looks at: the remover wanted and where it stands, and
    /// what the engine and its noise stage have done.
    pub(crate) fn probe(&self) -> health::Probe {
        let want = wanted(&self.settings);
        let made = match want {
            NoiseMode::Light => self.light,
            NoiseMode::Strong => self.strong,
            NoiseMode::Off => Made::Yes,
        };
        let status = self.status().noise;
        health::Probe {
            want,
            status,
            made: made == Made::Yes,
            waiting: self.shared.waiting(),
            frames: self.counters.frames.load(Ordering::Relaxed),
            runs: self.counters.runs(want),
            broken: self.counters.broken(want),
            processed: self.meter.processed.load(Ordering::Relaxed),
        }
    }

    /// The settings last set.
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// The input's loudest sample since the last call, and the samples that have
    /// arrived at full scale since the engine started.
    pub fn input_meter(&self) -> InputMeter {
        InputMeter {
            peak: f32::from_bits(self.meter.peak.swap(0, Ordering::Relaxed)),
            clipped: self.meter.clipped.load(Ordering::Relaxed),
            gain_db: f32::from_bits(self.meter.gain.load(Ordering::Relaxed)),
        }
    }

    /// What the engine runs once it has the last settings.
    pub fn status(&self) -> Status {
        let (light, strong) = (self.light, self.strong);
        let built = |mode: NoiseMode| match mode {
            NoiseMode::Light => cfg!(feature = "rnnoise"),
            NoiseMode::Strong => cfg!(feature = "deepfilter"),
            NoiseMode::Off => true,
        };
        status(self.rate, &self.settings, |mode| {
            if !built(mode) {
                Made::Not(Unavailable::NotBuilt)
            } else {
                match mode {
                    NoiseMode::Light => light,
                    NoiseMode::Strong => strong,
                    NoiseMode::Off => Made::Yes,
                }
            }
        })
    }
}

/// Mixes interleaved frames of `channels` channels down to one (their mean),
/// into `mono` (one sample per frame).
pub fn downmix(interleaved: &[f32], channels: usize, mono: &mut [f32]) {
    let channels = channels.max(1);
    let k = 1. / channels as f32;
    for (m, frame) in mono.iter_mut().zip(interleaved.chunks_exact(channels)) {
        *m = frame.iter().sum::<f32>() * k;
    }
}

/// Copies each mono sample to every channel of the interleaved frames.
pub fn spread(mono: &[f32], channels: usize, interleaved: &mut [f32]) {
    for (frame, &m) in interleaved.chunks_exact_mut(channels.max(1)).zip(mono) {
        frame.fill(m);
    }
}
