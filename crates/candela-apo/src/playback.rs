//! An output's sound inside the playback plugin, as plain Rust so it is tested
//! everywhere (docs/protocols/windows-render-apo.md, sections 4.2, 6, 8 and 9).
//!
//! - **In the processing call itself.** [`Playback::run`] runs the output's
//!   chain (`candela_micfx::OutputEngine`: equaliser, compressor, limiter, gain,
//!   and the guard that keeps everything under the limiter's ceiling) on each
//!   block, in place. No worker thread, no ring, no delay: the capture plugin's
//!   pipe is out of the question here (section 8.3), and the limiter doesn't look
//!   ahead, so the plugin reports a latency of 0. It allocates, frees, locks,
//!   waits, logs and panics nothing (`counting` holds it to that).
//! - **Formats.** 32-bit float only, the same rate, channel count and layout on
//!   both sides ([`Format::matches`]). Up to [`MAX_CHANNELS`] channels at 16 to
//!   192 kHz the effects run; anything else that is float passes through
//!   untouched and the status says why, since a refusal would count towards the
//!   ten failures after which Windows turns off all of the output's effects.
//! - **Settings** ([`settings_from`]): the service's value for the output, read
//!   as untrusted, clamped (`candela_micfx::settings::OUTPUT_LIMITS`). Until
//!   there is one, or when it can't be read, the chain is [`neutral`].
//! - **Bypass.** An output whose effects are off in Candela passes its sound
//!   through unchanged after a 20 ms fade, without being unregistered (section
//!   6), and fades back in from silence when they are on again.
//! - **Faults.** After a panic the processing call passes the sound through
//!   untouched, never garbage, and tries the effects again from silence after
//!   a while (`fault.rs`). A block the chain can't give as numbers comes out as
//!   silence and the chain starts again (`candela_micfx::OutputEngine`).
//! - **Block size.** A lock whose largest block is over
//!   [`MAX_BLOCK_FRAMES`](crate::pipe::MAX_BLOCK_FRAMES) frames passes untouched:
//!   the plugin keeps a copy of a block for its fades, and won't size that by
//!   whatever number it is handed.

use crate::ids::MAX_SETTINGS_BYTES;
use crate::pipe::MAX_BLOCK_FRAMES;
use candela_micfx::settings::Limiter;
use candela_micfx::{MAX_RATE, MIN_RATE, OutputEngine, OutputHandle, OutputSettings};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// The most channels the effects run on (7.1); more pass through untouched.
pub const MAX_CHANNELS: usize = candela_micfx::MAX_CHANNELS;

/// How long the bypass fades, in milliseconds.
const FADE_MS: u32 = 20;

/// A float format as the engine offers it: rate, channels and channel mask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    pub rate: u32,
    pub channels: u32,
    pub mask: u32,
}

impl Format {
    /// Whether the plugin's two sides may have these formats: the same rate,
    /// channel count and layout (section 4.2: in the endpoint slot both sides
    /// must match; in the stream slot the plugin declares that they must). A
    /// mask of 0 is the default layout for the channel count (section 9), so it
    /// matches any mask of the same count: the effects treat every channel
    /// alike, so the layout changes nothing they do.
    pub fn matches(self, other: Format) -> bool {
        self.rate == other.rate && self.channels == other.channels && (self.mask == other.mask || self.mask == 0 || other.mask == 0)
    }
}

/// The settings the chain starts from, and runs whenever there are none to read
/// (section 6): a flat equaliser, 0 dB gain, the compressor off, and the limiter
/// on just under full scale.
pub fn neutral() -> OutputSettings {
    OutputSettings { limiter: Limiter { on: true, ceiling_db: OutputEngine::GUARD_DB }, ..OutputSettings::flat() }
}

/// An output's value as the plugin runs it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Output {
    pub settings: OutputSettings,
    /// The effects are on; off bypasses them.
    pub on: bool,
}

impl Output {
    pub fn neutral() -> Output {
        Output { settings: neutral(), on: true }
    }
}

/// The settings in the service's value for the output with endpoint GUID
/// `endpoint` (in braces): `candela_micfx::file`'s output text, read as untrusted
/// (any signed-in user may write the key), every value pulled into an output's
/// limits by `file::parse_output`. A microphone's file, another output's or
/// another version is refused, in words.
pub fn settings_from(text: &str, endpoint: &str) -> Result<Output, String> {
    if text.len() > MAX_SETTINGS_BYTES {
        return Err(format!("the settings are too long ({} bytes)", text.len()));
    }
    let file = candela_micfx::file::parse_output(text)?;
    if endpoint.is_empty() || !file.device.to_ascii_lowercase().ends_with(&endpoint.to_ascii_lowercase()) {
        return Err("the settings name another output".to_string());
    }
    Ok(Output { settings: file.settings.sanitized(), on: file.enabled })
}

/// What the processing call and the settings thread share, for one lock:
/// atomics only.
#[derive(Debug, Default)]
pub struct Shared {
    /// Bypass the effects (the output's effects are off in Candela).
    pub bypass: AtomicBool,
    /// A setup call's Reset, for the processing call to carry out.
    pub reset: AtomicBool,
    /// Processing calls since the lock.
    pub blocks: AtomicU64,
    /// Blocks that went out untouched because of a fault.
    pub fallbacks: AtomicU64,
    /// Blocks go out untouched now, after a fault, until the effects are tried
    /// again.
    pub passing: AtomicBool,
}

/// The processing call's own part of one lock.
pub struct Playback {
    /// `None`: the format is one the effects can't take; the sound passes
    /// untouched.
    engine: Option<OutputEngine>,
    channels: usize,
    /// The block as it came, for the fades (the lock's largest block).
    dry: Vec<f32>,
    /// How much of the effects is heard, 0 to 1; moves by `step` a frame.
    wet: f32,
    step: f32,
    shared: Arc<Shared>,
}

/// A lock's start: the processing call's part, the settings thread's handle on
/// the effects (none when they don't run), and why the sound passes untouched
/// if it does.
pub struct Started {
    pub playback: Playback,
    pub handle: Option<OutputHandle>,
    pub why: Option<String>,
}

impl Playback {
    /// For a lock at `format`, with blocks of at most `max_frames` frames,
    /// starting from `output`. Allocates: off the audio thread.
    pub fn start(format: Format, max_frames: u32, output: &Output, shared: Arc<Shared>) -> Started {
        let channels = format.channels as usize;
        shared.bypass.store(!output.on, Ordering::SeqCst);
        let passing = |why: String, shared: Arc<Shared>| Started {
            playback: Playback { engine: None, channels: channels.max(1), dry: Vec::new(), wet: 1.0, step: 1.0, shared },
            handle: None,
            why: Some(why),
        };
        if !(MIN_RATE..=MAX_RATE).contains(&format.rate) {
            return passing(format!("the effects don't run at {} Hz, so the sound passes untouched", format.rate), shared);
        }
        if channels > MAX_CHANNELS {
            return passing(format!("the output has {channels} channels, more than the effects take ({MAX_CHANNELS}), so the sound passes untouched"), shared);
        }
        if max_frames > MAX_BLOCK_FRAMES {
            return passing(format!("the audio engine asks for blocks of {max_frames} frames, more than the effects take ({MAX_BLOCK_FRAMES}), so the sound passes untouched"), shared);
        }
        match OutputEngine::new(format.rate, channels, &output.settings) {
            Ok((engine, handle)) => {
                let fade = (format.rate * FADE_MS / 1000).max(1);
                let wet = if output.on { 1.0 } else { 0.0 };
                let dry = vec![0.0; max_frames as usize * channels];
                Started { playback: Playback { engine: Some(engine), channels, dry, wet, step: 1.0 / fade as f32, shared }, handle: Some(handle), why: None }
            }
            Err(e) => passing(format!("the effects didn't start ({e}), so the sound passes untouched"), shared),
        }
    }

    /// Whether the effects run at this format.
    #[cfg(test)]
    pub fn runs(&self) -> bool {
        self.engine.is_some()
    }

    /// One block of interleaved frames, in place (any number of frames up to
    /// the lock's largest). Counts the block.
    pub fn run(&mut self, block: &mut [f32]) {
        self.shared.blocks.fetch_add(1, Ordering::Relaxed);
        let Some(engine) = self.engine.as_mut() else { return };
        if self.shared.reset.swap(false, Ordering::AcqRel) {
            engine.reset();
        }
        let target = if self.shared.bypass.load(Ordering::Relaxed) { 0.0 } else { 1.0 };
        if self.wet == target {
            if target == 1.0 {
                engine.process(block);
            }
            // Bypassed: untouched.
            return;
        }
        if self.wet == 0.0 {
            // Back from a bypass: from silence, fading in.
            engine.reset();
        }
        let ch = self.channels;
        let whole = block.len() / ch * ch;
        let (Some(dry), Some(frames)) = (self.dry.get_mut(..whole), block.get(..whole)) else {
            // Longer than the lock's largest (the processing call cuts such
            // blocks, so never): no fade, the new state at once.
            self.wet = target;
            if target == 1.0 {
                engine.process(block);
            }
            return;
        };
        dry.copy_from_slice(frames);
        engine.process(block);
        for (frame, d) in block.chunks_exact_mut(ch).zip(dry.chunks_exact(ch)) {
            self.wet = if target > self.wet { (self.wet + self.step).min(1.0) } else { (self.wet - self.step).max(0.0) };
            let w = self.wet;
            if w == 0.0 {
                frame.copy_from_slice(d);
            } else {
                for (x, d) in frame.iter_mut().zip(d) {
                    *x = d + (*x - d) * w;
                }
            }
        }
    }

    /// A block that went out untouched because of a fault: counted only.
    pub fn passed(&self) {
        self.shared.blocks.fetch_add(1, Ordering::Relaxed);
        self.shared.fallbacks.fetch_add(1, Ordering::Relaxed);
        self.shared.passing.store(true, Ordering::Relaxed);
    }

    /// The effects are tried again after a fault: the next block starts from
    /// silence, with whatever the fault left in the chain cleared.
    pub fn restart(&self) {
        self.shared.passing.store(false, Ordering::Relaxed);
        self.shared.reset.store(true, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::counting::counted;
    use candela_micfx::OutputPreset;
    use candela_micfx::file::render_output;

    const ENDPOINT: &str = "{8c4e2a71-3f5b-4d09-b6e8-1a7c9d0f3e52}";
    const ID: &str = "{0.0.0.00000000}.{8c4e2a71-3f5b-4d09-b6e8-1a7c9d0f3e52}";
    const STEREO: Format = Format { rate: 48000, channels: 2, mask: 3 };

    fn music(frames: usize, channels: usize, amp: f32) -> Vec<f32> {
        (0..frames * channels).map(|i| (((i / channels) as f32 * 0.031).sin() * 0.7 + ((i / channels) as f32 * 0.27).sin() * 0.3) * amp).collect()
    }

    fn start(output: &Output) -> (Playback, Option<OutputHandle>, Arc<Shared>) {
        let shared = Arc::new(Shared::default());
        let s = Playback::start(STEREO, 480, output, shared.clone());
        assert_eq!(s.why, None);
        (s.playback, s.handle, shared)
    }

    #[test]
    fn both_sides_must_match_and_mask_0_is_the_default_layout() {
        assert!(STEREO.matches(STEREO));
        assert!(STEREO.matches(Format { mask: 0, ..STEREO }));
        assert!(!STEREO.matches(Format { channels: 6, mask: 0x3f, ..STEREO }), "2 channels against 6 (call order, step 7)");
        assert!(!STEREO.matches(Format { rate: 44100, ..STEREO }));
        assert!(!STEREO.matches(Format { mask: 0x600, ..STEREO }), "another layout of 2");
    }

    #[test]
    fn the_settings_are_the_outputs_own_and_untrusted() {
        let night = OutputPreset::Night.settings();
        let out = settings_from(&render_output(ID, "Speakers", true, &night), ENDPOINT).unwrap();
        assert_eq!(out, Output { settings: night, on: true });
        // Off: bypassed.
        assert!(!settings_from(&render_output(ID, "Speakers", false, &night), ENDPOINT).unwrap().on);
        // Another output's, a microphone's, another version, too long: refused.
        assert!(settings_from(&render_output("{0.0.0.00000000}.{11111111-2222-3333-4444-555555555555}", "", true, &night), ENDPOINT).is_err());
        let mic = candela_micfx::file::render(ID, "Mic", true, &candela_micfx::Settings::default());
        assert!(settings_from(&mic, ENDPOINT).unwrap_err().contains("a microphone's"));
        let v3 = render_output(ID, "", true, &night).replace("\"version\": 2", "\"version\": 3");
        assert!(settings_from(&v3, ENDPOINT).unwrap_err().contains("version 3"));
        assert!(settings_from(&" ".repeat(MAX_SETTINGS_BYTES + 1), ENDPOINT).is_err());
        assert!(settings_from(&render_output(ID, "", true, &night), "").is_err(), "no endpoint: nothing is ours");
        // Out of an output's limits: pulled in (a boost of 12 dB at most).
        let mut wild = OutputSettings::flat();
        wild.gain.on = true;
        wild.gain.db = 40.0;
        wild.eq.bands.as_mut_slice()[0].gain_db = 18.0;
        let held = settings_from(&render_output(ID, "", true, &wild), ENDPOINT).unwrap().settings;
        assert_eq!((held.gain.db, held.eq.bands.as_slice()[0].gain_db), (12.0, 12.0));
    }

    #[test]
    fn neutral_is_flat_with_the_limiter_just_under_full_scale() {
        let n = neutral();
        assert!(!n.eq.on && !n.compressor.on && !n.gain.on);
        assert!(n.limiter.on && n.limiter.ceiling_db == -1.0);
        let (mut p, _, _) = start(&Output::neutral());
        let input = music(480, 2, 0.5);
        let mut x = input.clone();
        p.run(&mut x);
        assert_eq!(x, input, "quiet sound passes as it came");
    }

    #[test]
    fn the_output_never_goes_past_the_ceiling() {
        let mut s = OutputPreset::BassBoost.settings();
        s.gain.on = true;
        s.gain.db = 12.0;
        s.limiter.on = false;
        let (mut p, _, shared) = start(&Output { settings: s, on: true });
        let mut x = music(48000, 2, 1.8);
        for b in x.chunks_mut(441 * 2) {
            p.run(b);
        }
        let ceiling = 10f32.powf(-1.0 / 20.0) * 1.000_001;
        assert!(x.iter().all(|v| v.is_finite() && v.abs() <= ceiling));
        assert_eq!(shared.blocks.load(Ordering::Relaxed), 48000_u64.div_ceil(441));
    }

    #[test]
    fn the_bypass_fades_out_to_the_untouched_sound_and_back() {
        let (mut p, _, shared) = start(&Output { settings: OutputPreset::Night.settings(), on: true });
        let mut x = music(480, 2, 0.5);
        p.run(&mut x);
        shared.bypass.store(true, Ordering::Relaxed);
        // 20 ms at 48 kHz: 960 frames of fade, no jump between two frames.
        let input = music(2400, 2, 0.5);
        let mut x = input.clone();
        for b in x.chunks_mut(480 * 2) {
            p.run(b);
        }
        let steps = x.windows(4).step_by(2).map(|w| (w[2] - w[0]).abs()).fold(0f32, f32::max);
        assert!(steps < 0.15, "{steps}");
        assert_eq!(x[1000 * 2..], input[1000 * 2..], "bypassed: unchanged, sample for sample");
        // And back: from silence, fading in, never above the ceiling.
        shared.bypass.store(false, Ordering::Relaxed);
        let mut x = music(2400, 2, 0.5);
        for b in x.chunks_mut(480 * 2) {
            p.run(b);
        }
        assert!(x.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
        // Started bypassed: untouched from the first block.
        let (mut off, _, _) = start(&Output { settings: OutputPreset::Night.settings(), on: false });
        let mut x = input.clone();
        off.run(&mut x);
        assert_eq!(x, input);
    }

    #[test]
    fn formats_the_effects_dont_take_pass_untouched_and_say_why() {
        for (format, word) in [(Format { rate: 8000, channels: 1, mask: 4 }, "8000 Hz"), (Format { rate: 384000, channels: 2, mask: 3 }, "384000 Hz"), (Format { rate: 48000, channels: 12, mask: 0 }, "12 channels")] {
            let shared = Arc::new(Shared::default());
            let s = Playback::start(format, 480, &Output::neutral(), shared.clone());
            assert!(s.why.as_deref().is_some_and(|w| w.contains(word) && w.contains("passes untouched")), "{:?}", s.why);
            assert!(s.handle.is_none() && !s.playback.runs());
            let mut p = s.playback;
            let input = music(480, format.channels as usize, 1.5);
            let mut x = input.clone();
            p.run(&mut x);
            assert_eq!(x, input);
            assert_eq!(shared.blocks.load(Ordering::Relaxed), 1, "still counted");
        }
    }

    #[test]
    fn a_block_size_past_the_limit_passes_untouched_without_a_buffer_for_it() {
        let shared = Arc::new(Shared::default());
        let s = Playback::start(STEREO, u32::MAX, &Output::neutral(), shared.clone());
        assert!(s.why.as_deref().is_some_and(|w| w.contains("4294967295 frames") && w.contains("passes untouched")), "{:?}", s.why);
        assert!(s.handle.is_none() && !s.playback.runs());
        let mut p = s.playback;
        let input = music(480, 2, 1.5);
        let mut x = input.clone();
        p.run(&mut x);
        assert_eq!(x, input);
        // The largest block the effects take still runs.
        let s = Playback::start(STEREO, MAX_BLOCK_FRAMES, &Output::neutral(), Arc::new(Shared::default()));
        assert!(s.why.is_none() && s.playback.runs());
    }

    #[test]
    fn one_absurd_sample_costs_a_block_not_the_output() {
        let mut s = OutputPreset::Night.settings();
        s.eq.on = true;
        let (mut p, _, _) = start(&Output { settings: s, on: true });
        let mut x = music(480, 2, 0.5);
        p.run(&mut x);
        let mut x = music(480, 2, 0.5);
        x[100] = 3e38;
        x[301] = f32::NEG_INFINITY;
        p.run(&mut x);
        assert!(x.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
        // The sound after it is sound again, and not silence.
        let mut heard = 0;
        for _ in 0..100 {
            let mut x = music(480, 2, 0.5);
            p.run(&mut x);
            assert!(x.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
            heard += x.iter().filter(|v| v.abs() > 0.05).count();
        }
        assert!(heard > 20000, "{heard}");
    }

    #[test]
    fn after_a_fault_the_effects_start_again_from_silence() {
        let (mut p, _, shared) = start(&Output { settings: OutputPreset::ClearVoices.settings(), on: true });
        let mut x = music(4800, 2, 1.2);
        p.run(&mut x[..960]);
        p.passed();
        assert!(shared.passing.load(Ordering::Relaxed));
        assert_eq!(shared.fallbacks.load(Ordering::Relaxed), 1);
        p.restart();
        assert!(!shared.passing.load(Ordering::Relaxed));
        let (mut fresh, _, _) = start(&Output { settings: OutputPreset::ClearVoices.settings(), on: true });
        let (mut a, mut b) = (music(480, 2, 0.6), music(480, 2, 0.6));
        p.run(&mut a);
        fresh.run(&mut b);
        assert_eq!(a, b);
    }

    #[test]
    fn silence_stays_silence_once_the_tails_have_died_away() {
        let (mut p, _, _) = start(&Output { settings: OutputPreset::BassBoost.settings(), on: true });
        let mut x = music(4800, 2, 0.9);
        for b in x.chunks_mut(480 * 2) {
            p.run(b);
        }
        // The equaliser's tail after the music, then exact zeros, which the
        // processing call marks silent again.
        let mut silent_from = None;
        for n in 0..200 {
            let mut z = vec![0.0f32; 480 * 2];
            p.run(&mut z);
            assert!(z.iter().all(|v| v.is_finite() && v.abs() < 1.0));
            if z.iter().all(|v| *v == 0.0) {
                silent_from.get_or_insert(n);
            } else {
                assert!(silent_from.is_none(), "zeros stay zeros");
            }
        }
        assert!(silent_from.is_some_and(|n| n < 100), "{silent_from:?}");
    }

    #[test]
    fn a_reset_starts_again_from_silence() {
        let (mut p, _, shared) = start(&Output { settings: OutputPreset::ClearVoices.settings(), on: true });
        let mut x = music(4800, 2, 1.2);
        p.run(&mut x);
        shared.reset.store(true, Ordering::Relaxed);
        let (mut fresh, _, _) = start(&Output { settings: OutputPreset::ClearVoices.settings(), on: true });
        let (mut a, mut b) = (music(480, 2, 0.6), music(480, 2, 0.6));
        p.run(&mut a);
        fresh.run(&mut b);
        assert_eq!(a, b);
    }

    #[test]
    fn the_processing_allocates_nothing_even_while_settings_change_and_fade() {
        let (mut p, handle, shared) = start(&Output { settings: OutputPreset::Flat.settings(), on: true });
        let mut handle = handle.unwrap();
        let mut x = music(480, 2, 0.8);
        let presets = [OutputPreset::Night, OutputPreset::BassBoost, OutputPreset::ClearVoices, OutputPreset::Flat];
        for (i, preset) in presets.iter().cycle().take(40).enumerate() {
            // The settings thread's side may allocate; the processing call not.
            handle.set(&preset.settings());
            shared.bypass.store(i % 3 == 0, Ordering::Relaxed);
            shared.reset.store(i % 7 == 0, Ordering::Relaxed);
            for frames in [480, 441, 128, 1, 0] {
                let block = &mut x[..frames * 2];
                assert_eq!(counted(|| p.run(block)), 0, "block {i}, {frames} frames");
            }
            assert_eq!(counted(|| p.passed()), 0);
        }
    }
}
