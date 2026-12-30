//! The plugin's timing, without COM, tested everywhere: the processing call (the
//! [`Front`]) never runs the effects itself. DeepFilterNet allocates in its
//! frames, which the audio engine's real-time thread may not do (section 8.1), so
//! the effects run on a worker thread of the plugin's own (the [`Back`]):
//!
//! - The processing call copies each block into a lock-free ring (frames counted
//!   from the start of the stream) and takes the processed frames from a second
//!   ring, a fixed [`Layout::delay`] later: one engine period (or the largest block
//!   the engine agreed to, if longer), the cross-fade and a small margin. The
//!   worker has a whole period for each block.
//! - Every setting goes through the worker, Off included, so the delay never
//!   changes when the user switches; the effects' own delay
//!   ([`Layout::engine_latency`], DeepFilterNet's lookahead) comes on top, and the
//!   plugin reports the sum ([`Layout::latency_100ns`]).
//! - If the worker hasn't delivered a block in time, the processing call passes
//!   the sound itself, from a delay line of its own at exactly the same delay,
//!   cross-fades to it and back ([`FADE_MS`]), and counts the block
//!   ([`Shared::fallbacks`]). It only commits to the processed sound for a block
//!   when the frames after it are ready as well, so a fade to the dry sound is
//!   always possible.
//! - A worker that fell further behind skips what the processing call has passed
//!   already and starts again from there ([`Shared::valid_from`]).
//! - Effects that fail (a panic, or a sample that isn't a number) leave the dry
//!   sound until the worker gets new ones ([`Back::recover`]): it starts again
//!   from the newest frame, and the processing call fades back to the processed
//!   sound once it is there.
//!
//! The processing call allocates nothing, takes no lock, waits for nothing and
//! makes no system call: atomics only (`tests::the_processing_call_allocates_nothing`).

#![cfg_attr(not(test), deny(clippy::indexing_slicing, clippy::unwrap_used, clippy::expect_used, clippy::panic))]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

/// The most channels the effects run on, one effect state each (section 9);
/// further channels pass through untouched, at the same delay.
pub const EFFECT_CHANNELS: usize = 2;
/// The most channels the plugin delays and processes. A stream with more passes
/// through untouched, without delay.
pub const MAX_CHANNELS: usize = 8;
/// The cross-fade between the processed and the dry sound, in milliseconds.
pub const FADE_MS: u32 = 2;
/// The margin on top of one period and the cross-fade, in milliseconds.
pub const MARGIN_MS: u32 = 1;
/// How much sound the rings hold, in seconds: far more than the delay.
const RING_SECONDS: u32 = 1;
/// The largest block (frames in one processing call) the plugin's effects take
/// at locking: 65536 frames, over a third of a second at 192 kHz, where the
/// audio engine's own blocks are about 10 ms. The plugin sizes its rings and
/// its copies of a block by this number, so a lock that names more passes its
/// sound untouched instead (a failed allocation would end the audio engine's
/// process).
pub const MAX_BLOCK_FRAMES: u32 = 65_536;
/// The most frames the worker runs through the effects at once.
pub const CHUNK: usize = 1024;

/// The effects on one channel, as the worker runs them.
pub trait Effects {
    /// Runs the effects on `samples` (one channel, in order), in place.
    fn process(&mut self, samples: &mut [f32]);
}

/// The stream the plugin was locked for, and the delays that follow from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    /// Frames per second.
    pub rate: u32,
    /// Channels, interleaved (at most [`MAX_CHANNELS`]).
    pub channels: usize,
    /// The largest block the engine agreed to pass at locking.
    pub max_frames: usize,
    /// The frames the effects themselves delay the sound by (their lookahead).
    pub engine_latency: usize,
}

impl Layout {
    fn ms(&self, ms: u32) -> usize {
        (self.rate as usize * ms as usize).div_ceil(1000).max(1)
    }

    /// The cross-fade, in frames.
    pub fn fade(&self) -> usize {
        self.ms(FADE_MS)
    }

    /// The fixed delay between a block coming in and its processed frames going
    /// out: one period (10 ms, or the largest block if longer), the cross-fade and
    /// the margin.
    pub fn delay(&self) -> usize {
        self.max_frames.max(self.ms(10)) + self.fade() + self.ms(MARGIN_MS)
    }

    /// Everything the plugin delays the sound by, in frames.
    pub fn total_latency(&self) -> usize {
        self.delay() + self.engine_latency
    }

    /// [`Layout::total_latency`] in 100 ns units, as Get Latency answers.
    pub fn latency_100ns(&self) -> i64 {
        let frames = self.total_latency() as u128 * 10_000_000;
        i64::try_from(frames / u128::from(self.rate.max(1))).unwrap_or(i64::MAX)
    }

    /// The frames each ring holds: a power of two, at least a second and far more
    /// than the delay and two blocks.
    fn ring_frames(&self) -> usize {
        let least = (self.rate * RING_SECONDS) as usize + self.total_latency() + 4 * self.max_frames;
        least.next_power_of_two()
    }
}

/// Frames in flight from one thread to another, interleaved, without locks: the
/// writer publishes how far it wrote (`written`, release), the reader how far it
/// is done (`read`). Frames are counted from the start of the stream; frame `f` is
/// in slot `f % frames`. The samples are `f32` bits in atomics, so a frame
/// overwritten while it is read is a wrong sample, never undefined behaviour.
struct Ring {
    samples: Box<[AtomicU32]>,
    /// Slots, a power of two.
    frames: u64,
    channels: usize,
    written: AtomicU64,
    read: AtomicU64,
}

impl Ring {
    fn new(frames: usize, channels: usize) -> Ring {
        Ring {
            samples: (0..frames * channels).map(|_| AtomicU32::new(0)).collect(),
            frames: frames as u64,
            channels,
            written: AtomicU64::new(0),
            read: AtomicU64::new(0),
        }
    }

    fn slot(&self, frame: u64, channel: usize) -> Option<&AtomicU32> {
        let at = (frame & (self.frames - 1)) as usize * self.channels + channel;
        self.samples.get(at)
    }

    fn put(&self, frame: u64, channel: usize, value: f32) {
        if let Some(s) = self.slot(frame, channel) {
            s.store(value.to_bits(), Ordering::Relaxed);
        }
    }

    fn get(&self, frame: u64, channel: usize) -> f32 {
        self.slot(frame, channel).map_or(0.0, |s| f32::from_bits(s.load(Ordering::Relaxed)))
    }
}

/// What the processing call and the worker share.
pub struct Shared {
    layout: Layout,
    /// The incoming sound, from the processing call to the worker.
    input: Ring,
    /// The processed sound, from the worker to the processing call.
    output: Ring,
    /// The first processed frame that belongs to the sound since the worker last
    /// skipped ahead (frames before it carry the effects' memory of older sound).
    valid_from: AtomicU64,
    /// Blocks that went out (partly) unprocessed because the worker was late.
    pub fallbacks: AtomicU64,
    /// Blocks the processing call has handled.
    pub blocks: AtomicU64,
    /// Times the worker fell behind and skipped ahead.
    pub skips: AtomicU64,
    /// The effects failed (a panic, or a sample that isn't a number): the dry
    /// sound from now on, at the same delay.
    pub failed: AtomicBool,
    /// Asks the processing call to forget the sound in flight (Reset).
    pub reset: AtomicBool,
}

impl Shared {
    pub fn layout(&self) -> Layout {
        self.layout
    }
}

/// The two ends for a stream: the processing call's and the worker's.
pub fn pipe(layout: Layout) -> (Front, Back) {
    let layout = Layout {
        rate: layout.rate.max(1),
        channels: layout.channels.clamp(1, MAX_CHANNELS),
        max_frames: layout.max_frames.clamp(1, MAX_BLOCK_FRAMES as usize),
        engine_latency: layout.engine_latency,
    };
    let frames = layout.ring_frames();
    let shared = Arc::new(Shared {
        layout,
        input: Ring::new(frames, layout.channels),
        output: Ring::new(frames, layout.channels),
        valid_from: AtomicU64::new(0),
        fallbacks: AtomicU64::new(0),
        blocks: AtomicU64::new(0),
        skips: AtomicU64::new(0),
        failed: AtomicBool::new(false),
        reset: AtomicBool::new(false),
    });
    let dry_frames = (layout.total_latency() + 2 * layout.max_frames + 1).next_power_of_two();
    let front = Front {
        shared: Arc::clone(&shared),
        dry: vec![0.0; dry_frames * layout.channels].into_boxed_slice(),
        dry_frames: dry_frames as u64,
        pos: 0,
        mix: 0,
        mute_until: 0,
    };
    let channels = layout.channels;
    let back = Back {
        shared,
        next: 0,
        scratch: (0..channels).map(|_| vec![0.0; CHUNK]).collect(),
        delays: (EFFECT_CHANNELS..channels).map(|_| Delay::new(layout.engine_latency)).collect(),
    };
    (front, back)
}

/// The processing call's end: owned by the plugin object, used only from the
/// processing call.
pub struct Front {
    shared: Arc<Shared>,
    /// The dry sound, for the fallback: interleaved, a power of two of frames.
    dry: Box<[f32]>,
    dry_frames: u64,
    /// Frames taken in so far.
    pos: u64,
    /// How much of the processed sound is heard, 0 (dry) to [`Layout::fade`].
    mix: usize,
    /// Output frames before this one are silence (after a Reset).
    mute_until: u64,
}

impl Front {
    pub fn shared(&self) -> &Arc<Shared> {
        &self.shared
    }

    /// Runs one block, in place: `block` holds whole interleaved frames (at most
    /// the largest block agreed at locking; anything beyond passes untouched).
    /// Its sound goes in, the sound from [`Layout::delay`] earlier, processed (or
    /// dry, if the worker was late), comes out.
    pub fn run(&mut self, block: &mut [f32]) {
        let layout = self.shared.layout;
        let ch = layout.channels;
        let n = (block.len() / ch).min(layout.max_frames);
        let fade = layout.fade();
        if self.shared.reset.swap(false, Ordering::AcqRel) {
            self.dry.fill(0.0);
            self.mix = 0;
            self.mute_until = self.pos + layout.total_latency() as u64;
        }
        let start = self.pos;
        // In: the dry line and the ring to the worker. A sample that isn't a
        // number goes in as silence.
        for (f, frame) in block.chunks_exact(ch).take(n).enumerate() {
            let at = start + f as u64;
            let row = (at & (self.dry_frames - 1)) as usize * ch;
            for (c, &v) in frame.iter().enumerate() {
                let v = if v.is_finite() { v } else { 0.0 };
                if let Some(d) = self.dry.get_mut(row + c) {
                    *d = v;
                }
                self.shared.input.put(at, c, v);
            }
        }
        self.pos = start + n as u64;
        self.shared.input.written.store(self.pos, Ordering::Release);

        // Out: the frames from `delay` earlier.
        let delay = layout.delay() as u64;
        let total = layout.total_latency() as u64;
        let failed = self.shared.failed.load(Ordering::Acquire);
        let written = self.shared.output.written.load(Ordering::Acquire);
        let valid_from = self.shared.valid_from.load(Ordering::Acquire);
        // Output frame `o` carries processed frame `o - delay`; `None` before the
        // stream began.
        let first = start.checked_sub(delay);
        let end = start + n as u64;
        let ready = !failed
            && match end.checked_sub(delay) {
                // Nothing of the stream is due yet: silence either way.
                None => true,
                Some(last) => first.unwrap_or(0) >= valid_from && written >= last + fade as u64,
            };
        if !ready && end > delay {
            self.shared.fallbacks.fetch_add(1, Ordering::Relaxed);
        }
        for (f, frame) in block.chunks_exact_mut(ch).take(n).enumerate() {
            let o = start + f as u64;
            let processed_at = o.checked_sub(delay);
            let dry_at = o.checked_sub(total);
            if ready {
                self.mix = (self.mix + 1).min(fade);
            } else {
                self.mix = self.mix.saturating_sub(1);
            }
            // The processed frame must be there whenever any of it is heard; when
            // it isn't (the worker skipped ahead mid-fade), the dry sound at once.
            let have = |j: u64| j >= valid_from && j < written;
            if self.mix > 0 && processed_at.is_some_and(|j| !have(j)) {
                self.mix = 0;
            }
            let g = self.mix as f32 / fade as f32;
            for (c, out) in frame.iter_mut().enumerate() {
                let dry = match dry_at {
                    Some(j) => self.dry.get((j & (self.dry_frames - 1)) as usize * ch + c).copied().unwrap_or(0.0),
                    None => 0.0,
                };
                let wet = match processed_at {
                    Some(j) if self.mix > 0 => self.shared.output.get(j, c),
                    _ => 0.0,
                };
                let mixed = if self.mix == 0 {
                    dry
                } else if self.mix == fade {
                    wet
                } else {
                    wet * g + dry * (1.0 - g)
                };
                *out = if o < self.mute_until || !mixed.is_finite() { 0.0 } else { mixed };
            }
        }
        // The worker may reuse what came before this block's last frame.
        if let Some(last) = end.checked_sub(delay) {
            self.shared.output.read.store(last, Ordering::Release);
        }
        self.shared.blocks.fetch_add(1, Ordering::Relaxed);
    }
}

/// A fixed delay for a channel the effects don't run on, so it stays in step
/// with the processed ones.
struct Delay {
    line: Vec<f32>,
    at: usize,
}

impl Delay {
    fn new(frames: usize) -> Delay {
        Delay { line: vec![0.0; frames], at: 0 }
    }

    fn run(&mut self, samples: &mut [f32]) {
        if self.line.is_empty() {
            return;
        }
        for s in samples {
            if let Some(slot) = self.line.get_mut(self.at) {
                std::mem::swap(slot, s);
            }
            self.at = (self.at + 1) % self.line.len();
        }
    }
}

/// What one turn of the worker did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Nothing new came in.
    Idle,
    /// Ran this many frames through the effects.
    Worked(usize),
    /// The effects failed; the plugin passes the dry sound from now on.
    Failed,
}

/// The worker's end: runs the effects on what came in, in order.
pub struct Back {
    shared: Arc<Shared>,
    /// The next frame to process.
    next: u64,
    /// One channel's samples of the frames being processed.
    scratch: Vec<Vec<f32>>,
    /// The delays for the channels beyond [`EFFECT_CHANNELS`].
    delays: Vec<Delay>,
}

impl Back {
    pub fn shared(&self) -> &Arc<Shared> {
        &self.shared
    }

    /// Takes what came in (up to [`CHUNK`] frames), runs `effects` on it (one per
    /// channel, up to [`EFFECT_CHANNELS`]) and hands it on.
    pub fn step<E: Effects>(&mut self, effects: &mut [E]) -> Step {
        let shared = Arc::clone(&self.shared);
        if shared.failed.load(Ordering::Acquire) {
            return Step::Failed;
        }
        let layout = shared.layout;
        let input = &shared.input;
        let output = &shared.output;
        // What the processing call has passed already is of no use: skip it.
        let passed = output.read.load(Ordering::Acquire);
        if self.next < passed {
            self.skip_to(passed);
        }
        let written = input.written.load(Ordering::Acquire);
        if written <= self.next {
            return Step::Idle;
        }
        let k = ((written - self.next) as usize).min(CHUNK);
        let ch = layout.channels;
        for (c, samples) in self.scratch.iter_mut().enumerate().take(ch) {
            for (f, s) in samples.iter_mut().take(k).enumerate() {
                *s = input.get(self.next + f as u64, c);
            }
        }
        // Frames the processing call overwrote while they were read: start again
        // from the newest.
        if input.written.load(Ordering::Acquire) > self.next + input.frames {
            let newest = input.written.load(Ordering::Acquire);
            self.skip_to(newest.saturating_sub(layout.max_frames as u64));
            return Step::Worked(0);
        }
        // Room in the ring back (always, unless the processing call stopped).
        if self.next + k as u64 > output.read.load(Ordering::Acquire) + output.frames {
            return Step::Idle;
        }
        let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut delays = self.delays.iter_mut();
            for (c, samples) in self.scratch.iter_mut().enumerate().take(ch) {
                let Some(part) = samples.get_mut(..k) else { continue };
                if c < EFFECT_CHANNELS {
                    if let Some(e) = effects.get_mut(c) {
                        e.process(part);
                    }
                } else if let Some(d) = delays.next() {
                    d.run(part);
                }
            }
        }));
        let good = ran.is_ok() && self.scratch.iter().take(ch).all(|s| s.iter().take(k).all(|v| v.is_finite()));
        if !good {
            shared.failed.store(true, Ordering::Release);
            return Step::Failed;
        }
        for (c, samples) in self.scratch.iter().enumerate().take(ch) {
            for (f, &s) in samples.iter().take(k).enumerate() {
                output.put(self.next + f as u64, c, s);
            }
        }
        self.next += k as u64;
        output.written.store(self.next, Ordering::Release);
        input.read.store(self.next, Ordering::Release);
        Step::Worked(k)
    }

    /// After the effects failed, with new effects to run: goes on from the newest
    /// frame that came in, and the processing call fades back to the processed
    /// sound once it is ready.
    pub fn recover(&mut self) {
        let newest = self.shared.input.written.load(Ordering::Acquire);
        self.skip_to(newest);
        self.shared.failed.store(false, Ordering::Release);
    }

    /// Goes on from frame `to`; what the effects put out for the frames after it
    /// still carries older sound for as long as their own delay.
    fn skip_to(&mut self, to: u64) {
        let shared = &self.shared;
        self.next = to;
        shared.valid_from.store(to + shared.layout.engine_latency as u64, Ordering::Release);
        shared.skips.fetch_add(1, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Halves the sound and delays it by `latency` frames, like an effect with a
    /// lookahead.
    struct Half {
        line: Vec<f32>,
        at: usize,
    }

    impl Half {
        fn new(latency: usize) -> Half {
            Half { line: vec![0.0; latency], at: 0 }
        }
    }

    impl Effects for Half {
        fn process(&mut self, samples: &mut [f32]) {
            for s in samples {
                let v = *s * 0.5;
                if self.line.is_empty() {
                    *s = v;
                } else {
                    *s = std::mem::replace(&mut self.line[self.at], v);
                    self.at = (self.at + 1) % self.line.len();
                }
            }
        }
    }

    /// Passes the sound, delayed by `latency` frames: processed and dry are the
    /// same sound, so every switch between them must be seamless.
    struct Same(Delay);

    impl Effects for Same {
        fn process(&mut self, samples: &mut [f32]) {
            self.0.run(samples);
        }
    }

    fn layout(channels: usize, engine_latency: usize) -> Layout {
        Layout { rate: 48000, channels, max_frames: 480, engine_latency }
    }

    fn sine(at: u64, channel: usize) -> f32 {
        ((at as f32) * 0.01 + channel as f32).sin() * 0.5
    }

    fn block(start: u64, frames: usize, channels: usize) -> Vec<f32> {
        (0..frames).flat_map(|f| (0..channels).map(move |c| sine(start + f as u64, c))).collect()
    }

    fn drain<E: Effects>(back: &mut Back, effects: &mut [E]) {
        while let Step::Worked(_) = back.step(effects) {}
    }

    #[test]
    fn a_block_size_past_the_limit_doesnt_size_the_rings() {
        let (front, _back) = pipe(Layout { max_frames: usize::MAX, ..layout(1, 0) });
        assert_eq!(front.shared().layout().max_frames, MAX_BLOCK_FRAMES as usize);
    }

    #[test]
    fn the_delay_is_one_period_the_fade_and_a_margin() {
        let l = layout(2, 1968);
        assert_eq!((l.fade(), l.delay()), (96, 480 + 96 + 48));
        assert_eq!(l.total_latency(), 624 + 1968);
        assert_eq!(l.latency_100ns(), 2592 * 10_000_000 / 48000);
        let big = Layout { max_frames: 1024, ..l };
        assert_eq!(big.delay(), 1024 + 96 + 48, "a longer block than a period counts whole");
        let odd = Layout { rate: 44100, channels: 1, max_frames: 441, engine_latency: 0 };
        assert_eq!((odd.fade(), odd.delay()), (89, 441 + 89 + 45));
    }

    #[test]
    fn the_processed_sound_comes_out_exactly_a_delay_later() {
        let l = layout(2, 30);
        let (mut front, mut back) = pipe(l);
        let mut effects = [Half::new(30), Half::new(30)];
        let delay = l.delay() as u64;
        let mut at = 0;
        for _ in 0..50 {
            let mut b = block(at, 480, 2);
            front.run(&mut b);
            for (f, frame) in b.chunks(2).enumerate() {
                let o = at + f as u64;
                for (c, &v) in frame.iter().enumerate() {
                    // Processed frame o - delay: half of the input 30 frames before it.
                    let want = match (o.checked_sub(delay)).and_then(|j| j.checked_sub(30)) {
                        Some(i) => sine(i, c) * 0.5,
                        None => 0.0,
                    };
                    assert!((v - want).abs() < 1e-6, "frame {o} channel {c}: {v} != {want}");
                }
            }
            drain(&mut back, &mut effects);
            at += 480;
        }
        assert_eq!(front.shared().fallbacks.load(Ordering::Relaxed), 0);
        assert_eq!(front.shared().blocks.load(Ordering::Relaxed), 50);
    }

    #[test]
    fn a_late_worker_brings_the_dry_sound_at_the_same_delay_cross_faded() {
        let latency = 40;
        let l = layout(1, latency);
        let (mut front, mut back) = pipe(l);
        let mut effects = [Same(Delay::new(latency))];
        let total = l.total_latency() as u64;
        let mut at = 0;
        let mut out = Vec::new();
        for round in 0..60 {
            let mut b = block(at, 480, 1);
            front.run(&mut b);
            out.extend_from_slice(&b);
            // The worker misses blocks 20 to 29, then catches up.
            if !(20..30).contains(&round) {
                drain(&mut back, &mut effects);
            }
            at += 480;
        }
        // Processed and dry are the same sound here: the output is the input,
        // `total` frames later, without a seam anywhere.
        for (o, &v) in out.iter().enumerate() {
            let want = (o as u64).checked_sub(total).map_or(0.0, |i| sine(i, 0));
            assert!((v - want).abs() < 1e-5, "frame {o}: {v} != {want}");
        }
        let missed = front.shared().fallbacks.load(Ordering::Relaxed);
        assert!((10..=12).contains(&missed), "the missed blocks are counted: {missed}");
    }

    #[test]
    fn the_switch_to_the_dry_sound_and_back_is_a_fade_not_a_jump() {
        let l = layout(1, 0);
        let (mut front, mut back) = pipe(l);
        let mut effects = [Half::new(0)];
        let mut out = Vec::new();
        for round in 0..40 {
            let mut b = vec![0.5f32; 480];
            front.run(&mut b);
            out.extend_from_slice(&b);
            if !(15..20).contains(&round) {
                drain(&mut back, &mut effects);
            }
        }
        // Steady: 0.25 processed, 0.5 dry; every step between them takes a fade.
        let fade = l.fade() as f32;
        let biggest = out.windows(2).skip(l.delay() + 1).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        assert!(biggest <= 0.25 / fade + 1e-6, "a step of {biggest}");
        assert!(out.contains(&0.5), "the dry sound was heard");
        assert_eq!(*out.last().unwrap(), 0.25, "and the processed one again");
    }

    #[test]
    fn a_worker_far_behind_skips_ahead_and_its_stale_frames_are_never_heard() {
        let latency = 100;
        let l = layout(1, latency);
        let (mut front, mut back) = pipe(l);
        let mut effects = [Half::new(latency)];
        let mut at = 0;
        let mut out = Vec::new();
        for round in 0..300 {
            let mut b = block(at, 480, 1);
            front.run(&mut b);
            out.extend_from_slice(&b);
            // The worker sleeps through 1.5 s: longer than the ring holds.
            if !(50..200).contains(&round) {
                drain(&mut back, &mut effects);
            }
            at += 480;
        }
        assert!(back.shared().skips.load(Ordering::Relaxed) >= 1);
        // Every frame is the dry input, half of it, or a fade between them.
        let total = l.total_latency() as u64;
        for (o, &v) in out.iter().enumerate() {
            let x = (o as u64).checked_sub(total).map_or(0.0, |i| sine(i, 0));
            let (lo, hi) = (x.min(x * 0.5), x.max(x * 0.5));
            assert!(v >= lo - 1e-5 && v <= hi + 1e-5, "frame {o}: {v} outside {lo}..{hi}");
        }
        let tail = &out[out.len() - 480..];
        let want: Vec<f32> = (0..480).map(|f| sine(at - 480 + f - total, 0) * 0.5).collect();
        assert!(tail.iter().zip(&want).all(|(a, b)| (a - b).abs() < 1e-5), "processed again at the end");
    }

    #[test]
    fn channels_beyond_two_pass_untouched_in_step_with_the_others() {
        let latency = 25;
        let l = layout(3, latency);
        let (mut front, mut back) = pipe(l);
        let mut effects = [Half::new(latency), Half::new(latency)];
        let total = l.total_latency() as u64;
        let mut at = 0;
        for _ in 0..20 {
            let mut b = block(at, 480, 3);
            front.run(&mut b);
            for (f, frame) in b.chunks(3).enumerate() {
                let i = (at + f as u64).checked_sub(total);
                let want = |c| i.map_or(0.0, |i| sine(i, c));
                assert!((frame[0] - want(0) * 0.5).abs() < 1e-6);
                assert!((frame[1] - want(1) * 0.5).abs() < 1e-6);
                assert!((frame[2] - want(2)).abs() < 1e-6, "the third channel is delayed, not processed");
            }
            drain(&mut back, &mut effects);
            at += 480;
        }
    }

    #[test]
    fn what_isnt_a_number_goes_in_as_silence_and_failing_effects_leave_the_dry_sound() {
        struct Broken;
        impl Effects for Broken {
            fn process(&mut self, samples: &mut [f32]) {
                samples.fill(f32::NAN);
            }
        }
        let l = layout(1, 0);
        let (mut front, mut back) = pipe(l);
        let mut b = vec![f32::NAN; 480];
        b[3] = f32::INFINITY;
        front.run(&mut b);
        assert!(b.iter().all(|v| *v == 0.0));
        assert_eq!(back.step(&mut [Broken]), Step::Failed);
        let mut at = 480;
        for _ in 0..10 {
            let mut b = block(at, 480, 1);
            front.run(&mut b);
            assert!(b.iter().all(|v| v.is_finite()));
            assert_eq!(back.step(&mut [Broken]), Step::Failed);
            at += 480;
        }
        let mut b = block(at, 480, 1);
        front.run(&mut b);
        assert!((b[0] - sine(at - l.total_latency() as u64, 0)).abs() < 1e-6, "dry, at the same delay");
    }

    #[test]
    fn new_effects_after_a_failure_bring_the_processed_sound_back() {
        struct Broken;
        impl Effects for Broken {
            fn process(&mut self, samples: &mut [f32]) {
                samples.fill(f32::NAN);
            }
        }
        let l = layout(1, 30);
        let (mut front, mut back) = pipe(l);
        let mut at = 0;
        for _ in 0..5 {
            let mut b = block(at, 480, 1);
            front.run(&mut b);
            let _ = back.step(&mut [Broken]);
            at += 480;
        }
        assert!(front.shared().failed.load(Ordering::Relaxed));
        back.recover();
        assert!(!front.shared().failed.load(Ordering::Relaxed));
        let mut effects = [Half::new(30)];
        let delay = l.delay() as u64;
        let mut last = Vec::new();
        for _ in 0..20 {
            let mut b = block(at, 480, 1);
            front.run(&mut b);
            assert!(b.iter().all(|v| v.is_finite()));
            last = b;
            drain(&mut back, &mut effects);
            at += 480;
        }
        // Processed again, exactly as before the failure: half the input, a delay
        // and the effects' 30 frames later.
        let start = at - 480;
        for (f, v) in last.iter().enumerate() {
            let want = sine(start + f as u64 - delay - 30, 0) * 0.5;
            assert!((v - want).abs() < 1e-6, "frame {f}: {v} != {want}");
        }
    }

    #[test]
    fn a_panic_in_the_effects_stays_in_the_worker() {
        struct Panics;
        impl Effects for Panics {
            fn process(&mut self, _: &mut [f32]) {
                panic!("an effect broke");
            }
        }
        let (mut front, mut back) = pipe(layout(1, 0));
        let mut b = block(0, 480, 1);
        front.run(&mut b);
        assert_eq!(back.step(&mut [Panics]), Step::Failed);
        assert!(front.shared().failed.load(Ordering::Relaxed));
    }

    #[test]
    fn a_reset_forgets_the_sound_in_flight() {
        let l = layout(1, 0);
        let (mut front, mut back) = pipe(l);
        let mut effects = [Half::new(0)];
        for round in 0..10 {
            let mut b = block(round * 480, 480, 1);
            front.run(&mut b);
            drain(&mut back, &mut effects);
        }
        front.shared().reset.store(true, Ordering::Release);
        let mut heard = Vec::new();
        for round in 10..14 {
            let mut b = block(round * 480, 480, 1);
            front.run(&mut b);
            heard.extend_from_slice(&b);
            drain(&mut back, &mut effects);
        }
        let quiet = l.total_latency();
        assert!(heard[..quiet].iter().all(|v| *v == 0.0), "nothing from before the reset");
        assert!(heard[quiet..].iter().any(|v| *v != 0.0));
    }

    #[test]
    fn short_and_uneven_blocks_keep_the_same_delay() {
        let l = layout(1, 7);
        let (mut front, mut back) = pipe(l);
        let mut effects = [Half::new(7)];
        let delay = l.delay() as u64;
        let mut at = 0u64;
        for (i, n) in [480usize, 13, 1, 480, 200, 333, 480, 479].iter().cycle().take(80).enumerate() {
            let mut b = block(at, *n, 1);
            front.run(&mut b);
            for (f, &v) in b.iter().enumerate() {
                let o = at + f as u64;
                let want = o.checked_sub(delay).and_then(|j| j.checked_sub(7)).map_or(0.0, |x| sine(x, 0) * 0.5);
                assert!((v - want).abs() < 1e-6, "block {i} frame {o}: {v} != {want}");
            }
            drain(&mut back, &mut effects);
            at += *n as u64;
        }
    }

    #[test]
    fn the_processing_call_allocates_nothing() {
        let l = layout(2, 1968);
        let (mut front, mut back) = pipe(l);
        let mut effects = [Half::new(1968), Half::new(1968)];
        let mut b = block(0, 480, 2);
        let mut count = 0;
        for round in 0..200 {
            count += crate::counting::counted(|| front.run(&mut b));
            // Late now and then, so the fallback and the fades run too.
            if round % 7 != 3 {
                drain(&mut back, &mut effects);
            }
        }
        front.shared().reset.store(true, Ordering::Release);
        count += crate::counting::counted(|| front.run(&mut b));
        assert_eq!(count, 0, "the processing call allocated");
        assert!(front.shared().fallbacks.load(Ordering::Relaxed) > 0);
    }
}
