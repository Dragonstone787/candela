//! Stage 2: noise removal, light (RNNoise) or strong (DeepFilterNet 3), each
//! limited to the reduction the settings ask for.
//!
//! Both removers work on 10 ms frames at 48 kHz, so at that rate the stage
//! gathers the sound into frames (10 ms of delay) and runs the wanted remover on
//! each. Every path, the dry sound included, is delayed to line up with the
//! slowest remover built in, so the stage's delay never changes and switching is a
//! cross-fade: a remover that starts runs unheard for a few frames first (its
//! memory fills), then fades in over 50 ms while the other path fades out; one
//! faded out stops running. With no remover built in, or at another rate, the
//! stage does nothing and adds no delay.
//!
//! While nobody speaks the removal goes deeper than the reduction, by the
//! settings' `pause_db` (`presence.rs`): a remover tells a frame with a voice from
//! one without by how much of the frame it keeps, so the voice keeps the
//! reduction's naturalness (some of the sound mixed back in) and the pauses don't
//! keep the noise that comes with it. It needs no lookahead: each frame is judged
//! before it is put together, and a voice is taken to go on for a moment after
//! its last frame.
//!
//! Around the remover (`around.rs`): the drive brings the voice to the level
//! the remover works best at and back after it (DeepFilterNet takes far more of
//! a quiet voice), and a downward expander keyed by the remover's own judgement
//! turns down what it leaves between words, up to the settings' `expand_db`,
//! with clicks of keys and mice ducked. Neither adds delay: the stage knows each
//! frame before it plays, and the sound before the remover further ahead.
//!
//! A remover is made on the settings thread (`engine::Handle`) and handed over
//! with the settings; the stage keeps it until the engine is dropped, or until a
//! new one replaces it (`engine::NoiseWatch` rebuilds one that stopped working).
//!
//! The stage watches its removers ([`Counters`], read by the handle): the frames
//! it gathered and the frames each remover ran. A remover whose output isn't
//! numbers is never heard (those frames become silence), and after
//! [`BROKEN_NAN_FRAMES`] such frames in a row, or [`BROKEN_SILENT_FRAMES`]
//! frames of silence while the microphone had sound, it is taken out of the
//! sound (the stage fades to the dry sound) and reported broken until a new one
//! comes.

#![cfg_attr(not(test), deny(clippy::indexing_slicing, clippy::unwrap_used, clippy::expect_used, clippy::panic))]

mod around;
#[cfg(feature = "deepfilter")]
pub(crate) mod deepfilter;
#[cfg(any(feature = "rnnoise", feature = "deepfilter"))]
mod presence;
#[cfg(feature = "rnnoise")]
pub(crate) mod rnnoise;
#[cfg(test)]
pub(crate) mod tests;

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};

#[cfg(any(feature = "rnnoise", feature = "deepfilter"))]
pub(crate) use self::presence::Presence;
use self::around::Around;
use crate::dsp::{Delay, Ramp, db_to_gain, peak, samples};
use crate::settings::{NoiseMode, NoiseRemoval};

/// The rate both removers run at.
pub(crate) const RATE: u32 = 48000;
/// Their frame: 10 ms.
pub(crate) const FRAME: usize = 480;

/// Whether this build has a noise remover at all.
pub(crate) const BUILT: bool = cfg!(any(feature = "rnnoise", feature = "deepfilter"));

/// What every path is delayed by inside a frame's processing: the slowest
/// remover's lag.
const DELAY: usize = if cfg!(feature = "deepfilter") { 3 * FRAME } else { FRAME };

/// Frames a remover runs unheard after it starts.
const WARMUP_FRAMES: u32 = 10;
/// How long a cross-fade between removers takes.
const FADE_MS: f32 = 50.;
/// A reduction below this is none: the stage stays dry.
const MIN_REDUCTION_DB: f32 = 0.5;
/// Frames in a row whose output isn't numbers after which a remover is broken.
pub(crate) const BROKEN_NAN_FRAMES: u32 = 3;
/// Frames in a row of silence from a remover while its input had sound after
/// which it is broken: half a second.
pub(crate) const BROKEN_SILENT_FRAMES: u32 = 50;
/// A frame whose loudest sample reaches this has sound (-60 dBFS).
const SIGNAL: f32 = 1e-3;
/// A remover's output this quiet throughout a frame is silence. Even 60 dB of
/// reduction leaves far more of a frame with sound.
const SILENT: f32 = 1e-9;

/// Why a remover was taken out of the sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Fault {
    /// Its output wasn't numbers.
    NotANumber = 1,
    /// It put out silence while the microphone had sound.
    Silent = 2,
}

impl Fault {
    fn from_u8(v: u8) -> Option<Fault> {
        match v {
            1 => Some(Fault::NotANumber),
            2 => Some(Fault::Silent),
            _ => None,
        }
    }
}

/// What the stage has done, shared with the handle (atomics: the audio thread
/// only stores and adds).
#[derive(Debug, Default)]
pub(crate) struct Counters {
    /// Frames the stage gathered (at 48 kHz with a remover built in).
    pub(crate) frames: AtomicU64,
    /// Frames each remover ran: the light one's, the strong one's.
    runs: [AtomicU64; 2],
    /// Why each was taken out of the sound ([`Fault`]), 0 while it wasn't.
    broken: [AtomicU8; 2],
}

/// A remover's place among the counters.
fn index(mode: NoiseMode) -> Option<usize> {
    match mode {
        NoiseMode::Light => Some(0),
        NoiseMode::Strong => Some(1),
        NoiseMode::Off => None,
    }
}

impl Counters {
    /// Frames remover `mode` has run.
    pub(crate) fn runs(&self, mode: NoiseMode) -> u64 {
        index(mode).and_then(|i| self.runs.get(i)).map_or(0, |r| r.load(Ordering::Relaxed))
    }

    /// Why remover `mode` was taken out of the sound, if it was.
    pub(crate) fn broken(&self, mode: NoiseMode) -> Option<Fault> {
        index(mode).and_then(|i| self.broken.get(i)).and_then(|b| Fault::from_u8(b.load(Ordering::Acquire)))
    }

    fn ran(&self, i: usize) {
        if let Some(r) = self.runs.get(i) {
            r.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn set_broken(&self, i: usize, fault: Option<Fault>) {
        if let Some(b) = self.broken.get(i) {
            b.store(fault.map_or(0, |f| f as u8), Ordering::Release);
        }
    }
}

/// A noise remover: one frame in, a frame `DELAY` samples older out, the noise
/// turned down to at most `lim` (a gain) where the frame has a voice, and by
/// `pause` (a gain) more where it hasn't (`presence::Presence`).
pub(crate) trait Remover {
    const DELAY: usize;
    /// Whether this kind exists in the build ([`Absent`] doesn't).
    const BUILT: bool = true;
    fn process(&mut self, input: &[f32], output: &mut [f32], lim: f32, pause: f32);
    /// Whether its last frame had a voice, 0 to 1 (`Presence::now`).
    fn voice(&self) -> f32;
}

/// The remover of a kind this build doesn't have: there are none.
#[cfg_attr(all(feature = "rnnoise", feature = "deepfilter"), allow(dead_code))]
pub(crate) enum Absent {}

impl Remover for Absent {
    const DELAY: usize = 0;
    const BUILT: bool = false;
    fn process(&mut self, _: &[f32], _: &mut [f32], _: f32, _: f32) {
        match *self {}
    }
    fn voice(&self) -> f32 {
        match *self {}
    }
}

#[cfg(feature = "rnnoise")]
pub(crate) type Light = rnnoise::Rnnoise;
#[cfg(not(feature = "rnnoise"))]
pub(crate) type Light = Absent;
#[cfg(feature = "deepfilter")]
pub(crate) type Strong = deepfilter::DeepFilter;
#[cfg(not(feature = "deepfilter"))]
pub(crate) type Strong = Absent;

#[cfg(feature = "rnnoise")]
impl Remover for rnnoise::Rnnoise {
    const DELAY: usize = FRAME;
    fn process(&mut self, input: &[f32], output: &mut [f32], lim: f32, pause: f32) {
        rnnoise::Rnnoise::process(self, input, output, lim, pause)
    }
    fn voice(&self) -> f32 {
        self.presence.now()
    }
}

#[cfg(feature = "deepfilter")]
impl Remover for deepfilter::DeepFilter {
    const DELAY: usize = deepfilter::DELAY;
    fn process(&mut self, input: &[f32], output: &mut [f32], lim: f32, pause: f32) {
        deepfilter::DeepFilter::process(self, input, output, lim, pause)
    }
    fn voice(&self) -> f32 {
        self.presence.now()
    }
}

/// Makes the light remover (settings thread): `Err` says why there's none.
pub(crate) fn build_light() -> Result<Box<Light>, Unavailable> {
    #[cfg(feature = "rnnoise")]
    return Ok(Box::new(rnnoise::Rnnoise::new()));
    #[cfg(not(feature = "rnnoise"))]
    Err(Unavailable::NotBuilt)
}

/// Makes the strong remover (settings thread; loading the model takes a moment).
pub(crate) fn build_strong() -> Result<Box<Strong>, Unavailable> {
    #[cfg(feature = "deepfilter")]
    return deepfilter::DeepFilter::new().map(Box::new).map_err(|_| Unavailable::Failed);
    #[cfg(not(feature = "deepfilter"))]
    Err(Unavailable::NotBuilt)
}

/// Why a remover can't run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unavailable {
    NotBuilt,
    #[cfg_attr(not(feature = "deepfilter"), allow(dead_code))]
    Failed,
}

/// One remover's place in the stage.
struct Slot<R> {
    /// Its place among the counters.
    index: usize,
    remover: Option<Box<R>>,
    out: Vec<f32>,
    /// The rest of the way to the stage's delay.
    align: Delay,
    running: bool,
    /// Frames left before it may be heard.
    warm: u32,
    weight: Ramp,
    /// Frames in a row whose output wasn't numbers, and of silence while the
    /// input had sound.
    nan_run: u32,
    silent_run: u32,
    /// Taken out of the sound until a new remover comes.
    broken: bool,
}

impl<R: Remover> Slot<R> {
    fn new(index: usize, framing: bool, delay: usize, fade: u32) -> Self {
        Slot {
            index,
            remover: None,
            out: vec![0.; if framing { FRAME } else { 0 }],
            align: Delay::new(if framing { delay.saturating_sub(R::DELAY) } else { 0 }),
            running: false,
            warm: 0,
            weight: Ramp::new(0., fade),
            nan_run: 0,
            silent_run: 0,
            broken: false,
        }
    }

    /// Takes `r` if it has no remover, or (once it is silent) in place of one
    /// that broke or that the settings thread wants replaced (`replace`); the
    /// old one, or `r` if not taken, goes back.
    fn give(&mut self, r: Box<R>, framing: bool, replace: bool, counters: &Counters) -> Option<Box<R>> {
        let free = self.remover.is_none() || ((self.broken || replace) && self.silent() && !self.running);
        if !framing || !free {
            return Some(r);
        }
        let old = self.remover.replace(r);
        self.running = false;
        self.warm = 0;
        self.nan_run = 0;
        self.silent_run = 0;
        self.broken = false;
        self.out.fill(0.);
        counters.set_broken(self.index, None);
        old
    }

    /// Whether the remover's last frame says it works; breaks it when it has
    /// said otherwise too often. A frame that isn't numbers becomes silence.
    fn judge(&mut self, input: &[f32], counters: &Counters) {
        if self.out.iter().any(|x| !x.is_finite()) {
            self.out.fill(0.);
            self.nan_run += 1;
        } else {
            self.nan_run = 0;
            if peak(input) >= SIGNAL {
                // Its output lags its input by up to three frames, so a word
                // after digital silence gives a few silent frames: far fewer than
                // it takes to break it.
                if self.warm == 0 && self.out.iter().all(|x| x.abs() < SILENT) {
                    self.silent_run += 1;
                } else {
                    self.silent_run = 0;
                }
            }
        }
        let fault = if self.nan_run >= BROKEN_NAN_FRAMES {
            Some(Fault::NotANumber)
        } else if self.silent_run >= BROKEN_SILENT_FRAMES {
            Some(Fault::Silent)
        } else {
            None
        };
        if let Some(f) = fault
            && !self.broken
        {
            self.broken = true;
            counters.set_broken(self.index, Some(f));
        }
    }

    /// Starts it (unheard for a while) if it's wanted and isn't running.
    fn start(&mut self, wanted: bool) {
        if wanted && !self.running {
            self.running = true;
            self.warm = WARMUP_FRAMES;
        }
    }

    fn ready(&self) -> bool {
        self.running && self.warm == 0
    }

    fn run(&mut self, input: &[f32], lim: f32, pause: f32, counters: &Counters) {
        if !self.running {
            return;
        }
        if let Some(r) = self.remover.as_mut() {
            r.process(input, &mut self.out, lim, pause);
            counters.ran(self.index);
            self.judge(input, counters);
        }
        for x in self.out.iter_mut() {
            *x = self.align.push(*x);
        }
        self.warm = self.warm.saturating_sub(1);
    }

    /// Stops it once it's faded out and isn't wanted.
    fn stop(&mut self, wanted: bool) {
        if self.running && !wanted && self.weight.settled() && self.weight.value() == 0. {
            self.running = false;
        }
    }

    fn silent(&self) -> bool {
        self.weight.settled() && self.weight.value() == 0.
    }
}

/// The noise stage with the removers of this build ([`Light`], [`Strong`]); the
/// tests give it others.
pub(crate) struct NoiseStage<L = Light, S = Strong> {
    /// 48 kHz with a remover built in: the stage gathers frames.
    framing: bool,
    pos: usize,
    input: Vec<f32>,
    /// The input with the drive on, which the removers hear.
    driven: Vec<f32>,
    output: Vec<f32>,
    dry: Vec<f32>,
    dry_delay: Delay,
    light: Slot<L>,
    strong: Slot<S>,
    w_dry: Ramp,
    /// The attenuation limit as a gain, moved once a frame.
    lim: Ramp,
    /// How much more the pauses are turned down, as a gain, moved the same way.
    pause: Ramp,
    /// The remover the settings ask for (`Off` for a reduction of 0 dB).
    want: NoiseMode,
    /// The drive and the expander around the removers.
    around: Around,
    counters: Arc<Counters>,
}

impl NoiseStage {
    /// Whether the stage gathers frames at `rate`.
    pub(crate) fn frames_at(rate: u32) -> bool {
        BUILT && rate == RATE
    }

    /// The delay it adds at `rate`.
    pub(crate) fn latency(rate: u32) -> usize {
        if Self::frames_at(rate) { FRAME + DELAY } else { 0 }
    }
}

impl<L: Remover, S: Remover> NoiseStage<L, S> {
    pub(crate) fn new(rate: u32, s: &NoiseRemoval, counters: Arc<Counters>) -> Self {
        let framing = (L::BUILT || S::BUILT) && rate == RATE;
        // Every path waits for the slowest remover (this build's: [`DELAY`]).
        let delay = L::DELAY.max(S::DELAY);
        let len = if framing { FRAME } else { 0 };
        let fade = samples(rate, FADE_MS);
        let mut stage = NoiseStage {
            framing,
            pos: 0,
            input: vec![0.; len],
            driven: vec![0.; len],
            output: vec![0.; len],
            dry: vec![0.; len],
            dry_delay: Delay::new(if framing { delay } else { 0 }),
            light: Slot::new(0, framing, delay, fade),
            strong: Slot::new(1, framing, delay, fade),
            w_dry: Ramp::new(1., fade),
            lim: Ramp::new(1., (FADE_MS / 10.) as u32),
            pause: Ramp::new(1., (FADE_MS / 10.) as u32),
            want: NoiseMode::Off,
            around: Around::new(delay / FRAME, s.expand_db),
            counters,
        };
        stage.set(s, true);
        stage
    }

    pub(crate) fn set(&mut self, s: &NoiseRemoval, snap: bool) {
        self.want = if s.reduction_db < MIN_REDUCTION_DB { NoiseMode::Off } else { s.mode };
        let lim = db_to_gain(-s.reduction_db);
        let pause = db_to_gain(-s.pause_db.max(0.));
        self.around.set(s.expand_db);
        if snap {
            self.lim.snap(lim);
            self.pause.snap(pause);
        } else {
            self.lim.set(lim);
            self.pause.set(pause);
        }
    }

    /// Takes the light remover if it has none, or in place of a broken one (or
    /// any, with `replace`) once that is silent; gives back what it doesn't
    /// keep: the old one, or `r`. Never frees: the caller does, off the audio
    /// thread.
    pub(crate) fn give_light(&mut self, r: Box<L>, replace: bool) -> Option<Box<L>> {
        self.light.give(r, self.framing, replace, &self.counters)
    }

    pub(crate) fn give_strong(&mut self, r: Box<S>, replace: bool) -> Option<Box<S>> {
        self.strong.give(r, self.framing, replace, &self.counters)
    }

    /// Whether the last frame had a voice (0 to 1), by the remover being heard;
    /// `None` while none is.
    pub(crate) fn voice(&self) -> Option<f32> {
        match self.running()? {
            NoiseMode::Strong => self.strong.remover.as_ref().map(|r| r.voice()),
            NoiseMode::Light => self.light.remover.as_ref().map(|r| r.voice()),
            NoiseMode::Off => None,
        }
    }

    /// The remover being heard, once its fade-in has begun.
    pub(crate) fn running(&self) -> Option<NoiseMode> {
        if self.strong.ready() && !self.strong.broken && self.want == NoiseMode::Strong {
            Some(NoiseMode::Strong)
        } else if self.light.ready() && !self.light.broken && self.want == NoiseMode::Light {
            Some(NoiseMode::Light)
        } else {
            None
        }
    }

    /// The automatic level holds the input gain `db` under what it wants for a
    /// moment (`Around::duck`).
    pub(crate) fn duck(&mut self, db: f32) {
        self.around.duck(db);
    }

    pub(crate) fn process(&mut self, chunk: &mut [f32]) {
        if !self.framing {
            return;
        }
        for x in chunk.iter_mut() {
            if let (Some(i), Some(o)) = (self.input.get_mut(self.pos), self.output.get(self.pos)) {
                *i = *x;
                *x = *o;
            }
            self.pos += 1;
            if self.pos >= FRAME {
                self.pos = 0;
                self.frame();
            }
        }
    }

    /// One full frame in `input`: the processed one goes to `output`, to be read
    /// out over the next frame.
    fn frame(&mut self) {
        self.counters.frames.fetch_add(1, Ordering::Relaxed);
        let lim = self.lim.next();
        let pause = self.pause.next();
        // A broken remover isn't wanted: the stage fades to the dry sound.
        let want_light = self.want == NoiseMode::Light && self.light.remover.is_some() && !self.light.broken;
        let want_strong = self.want == NoiseMode::Strong && self.strong.remover.is_some() && !self.strong.broken;
        self.light.start(want_light);
        self.strong.start(want_strong);
        // Where the weights go: to the wanted remover once it's warm; while it
        // warms up, they stay where they were heading.
        let targets = if want_light && self.light.ready() {
            Some((0., 1., 0.))
        } else if want_strong && self.strong.ready() {
            Some((0., 0., 1.))
        } else if want_light || want_strong {
            None
        } else {
            Some((1., 0., 0.))
        };
        if let Some((d, l, s)) = targets {
            self.w_dry.set(d);
            self.light.weight.set(l);
            self.strong.weight.set(s);
        }
        // The removers hear the input at the drive's level ...
        let drive = self.around.input(&self.input);
        for (i, (d, &x)) in self.driven.iter_mut().zip(&self.input).enumerate() {
            *d = x * drive.at(i);
        }
        self.light.run(&self.driven, lim, pause, &self.counters);
        self.strong.run(&self.driven, lim, pause, &self.counters);
        for (d, &x) in self.dry.iter_mut().zip(&self.input) {
            *d = self.dry_delay.push(x);
        }
        // ... and their output goes back to the user's: the drive the frame it
        // came from had, taken off.
        let undo = self.around.undo();
        let NoiseStage { output, dry, light, strong, w_dry, .. } = self;
        if light.silent() && strong.silent() && w_dry.settled() {
            // Dry: exactly the sound, delayed.
            output.copy_from_slice(dry);
        } else {
            for (i, o) in output.iter_mut().enumerate() {
                let mut y = w_dry.next() * dry.get(i).copied().unwrap_or(0.);
                let back = 1. / undo.at(i).max(1e-6);
                if !light.silent() {
                    y += light.weight.next() * light.out.get(i).copied().unwrap_or(0.) * back;
                }
                if !strong.silent() {
                    y += strong.weight.next() * strong.out.get(i).copied().unwrap_or(0.) * back;
                }
                *o = y;
            }
        }
        self.light.stop(want_light);
        self.strong.stop(want_strong);
        let voice = self.voice();
        self.around.output(&mut self.output, voice);
    }
}
