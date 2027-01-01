//! An output's engine: the gain before the equaliser, the equaliser, the
//! compressor, the limiter and the output gain, run on every channel of an output at once (interleaved frames, 1 to
//! [`MAX_CHANNELS`] channels), and the [`OutputHandle`] its settings thread
//! changes the settings through.
//!
//! ```text
//! let (mut engine, mut handle) = OutputEngine::new(48000, 2, &settings)?;   // any thread
//! engine.process(&mut frames);             // audio thread, any number of frames
//! handle.set(&new_settings);               // settings thread, at any time
//! ```
//!
//! Made for the audio engine's own callback: [`OutputEngine::process`] never
//! allocates, frees, locks, waits, logs or panics, and needs no thread of its
//! own. It adds no delay ([`OutputEngine::LATENCY`]): the equaliser's filters,
//! the compressor and the limiter all work on the sample in hand (the limiter
//! without looking ahead, see `dsp/peak.rs`). The equaliser runs each channel
//! through the same bands; the compressor and the limiter are linked, one gain
//! for every channel of a frame from the loudest, so the stereo (or surround)
//! image doesn't move. Everything is ramped, so changes don't click.
//!
//! The limiter has the last word, whatever the settings (the render description,
//! docs/protocols/windows-render-apo.md, section 6: nothing may raise the sound
//! past the limiter's ceiling, and the limiter can't be off while a gain or a
//! boost could take it above full scale). After the output gain comes a guard:
//! the same limiter, always on, at the limiter's ceiling, or at
//! [`OutputEngine::GUARD_DB`] while the limiter is off. Below that ceiling it
//! touches nothing. While no stage can make the sound louder (no equaliser band
//! up, no make-up gain, no output gain above 0 dB) and the limiter is off, the
//! guard is at full scale instead: Flat then gives out exactly what came in, even
//! music that reaches 0 dBFS.

#![cfg_attr(not(test), deny(clippy::indexing_slicing, clippy::unwrap_used, clippy::expect_used, clippy::panic))]

use std::sync::Arc;

use super::handover::Shared;
use super::{Error, INPUT_LIMIT, MAX_RATE, MIN_RATE};
use crate::dsp::biquad::Equaliser;
use crate::dsp::compressor::Compressor;
use crate::dsp::peak::PeakLimiter;
use crate::dsp::{CHUNK, Gain};
use crate::output::OutputSettings;
use crate::settings::Limiter;

/// The most channels an output's engine runs on (7.1).
pub const MAX_CHANNELS: usize = crate::dsp::MAX_CHANNELS;

/// One output's chain: gain before the equaliser, equaliser, compressor, limiter, gain.
pub struct OutputEngine {
    rate: u32,
    channels: usize,
    shared: Arc<Shared<OutputSettings>>,
    settings: OutputSettings,
    pre_gain: Gain,
    eq: Equaliser,
    compressor: Compressor,
    limiter: PeakLimiter,
    gain: Gain,
    /// The last stage, always on (see the module's notes).
    guard: PeakLimiter,
    /// Where the stream is in the current [`CHUNK`] of frames.
    phase: usize,
}

/// The guard's limiter for `s`: on, at the limiter's ceiling, or, while the limiter
/// is off, at [`OutputEngine::GUARD_DB`] where a stage can make the sound louder and
/// at full scale where none can.
fn guard(s: &OutputSettings) -> Limiter {
    let off = if louder(s) { OutputEngine::GUARD_DB } else { 0. };
    Limiter { on: true, ceiling_db: if s.limiter.on { s.limiter.ceiling_db.min(0.) } else { off } }
}

/// Whether a stage of `s` can make the sound louder anywhere: an equaliser band up
/// (or a shelf or a cut whose Q gives it a bump), make-up gain, a gain above 0 dB.
/// In doubt, it can.
fn louder(s: &OutputSettings) -> bool {
    let band = |b: &crate::eq::Band| {
        let bump = !matches!(b.kind, crate::eq::BandKind::Peak) && b.q > std::f32::consts::FRAC_1_SQRT_2 + 1e-4;
        b.on && ((b.kind.has_gain() && b.gain_db > 0.) || bump)
    };
    (s.eq.on && s.eq.bands.iter().any(band))
        || (s.compressor.on && s.compressor.makeup_db > 0.)
        || (s.gain.on && s.gain.db > 0.)
        || (s.pre_gain.on && s.pre_gain.db > 0.)
}

/// Changes the settings of a running [`OutputEngine`], from the host's settings
/// thread.
pub struct OutputHandle {
    shared: Arc<Shared<OutputSettings>>,
    settings: OutputSettings,
}

impl OutputEngine {
    /// The delay the engine adds: none.
    pub const LATENCY: usize = 0;
    /// The ceiling the sound stays under while the limiter is off, in dBFS: just
    /// under full scale.
    pub const GUARD_DB: f32 = -1.0;

    /// A chain for an output of `channels` channels at `rate` Hz, with `settings`
    /// (checked into their limits first). Allocates: call it off the audio
    /// thread, and drop the engine off it too.
    pub fn new(rate: u32, channels: usize, settings: &OutputSettings) -> Result<(OutputEngine, OutputHandle), Error> {
        if !(MIN_RATE..=MAX_RATE).contains(&rate) {
            return Err(Error::Rate(rate));
        }
        if !(1..=MAX_CHANNELS).contains(&channels) {
            return Err(Error::Channels(channels));
        }
        let settings = settings.sanitized();
        let shared = Arc::new(Shared::new());
        let handle = OutputHandle { shared: shared.clone(), settings };
        let engine = OutputEngine {
            rate,
            channels,
            shared,
            settings,
            pre_gain: Gain::new(rate, &settings.pre_gain),
            eq: Equaliser::new(rate, channels, &settings.eq),
            compressor: Compressor::new(rate, &settings.compressor),
            limiter: PeakLimiter::new(rate, &settings.limiter),
            gain: Gain::new(rate, &settings.gain),
            guard: PeakLimiter::new(rate, &guard(&settings)),
            phase: 0,
        };
        Ok((engine, handle))
    }

    /// Starts again from silence with the settings it runs: the filters' memory,
    /// the compressor's and the limiters' gain reduction and every ramp cleared
    /// (I Audio Processing Object's Reset). Allocates nothing, so the audio
    /// thread may call it.
    pub fn reset(&mut self) {
        let (rate, s) = (self.rate, self.settings);
        self.pre_gain = Gain::new(rate, &s.pre_gain);
        self.eq = Equaliser::new(rate, self.channels, &s.eq);
        self.compressor = Compressor::new(rate, &s.compressor);
        self.limiter = PeakLimiter::new(rate, &s.limiter);
        self.gain = Gain::new(rate, &s.gain);
        self.guard = PeakLimiter::new(rate, &guard(&s));
        self.phase = 0;
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    /// The delay the engine adds, in frames: none.
    pub fn latency(&self) -> usize {
        Self::LATENCY
    }

    /// The settings the engine runs (once the last change has arrived).
    pub fn settings(&self) -> &OutputSettings {
        &self.settings
    }

    /// Picks up the newest settings, if there are new ones.
    fn pick_up(&mut self) {
        let Some(mut taken) = self.shared.take() else { return };
        self.settings = *taken.update();
        self.shared.retire(taken);
        let s = self.settings;
        self.pre_gain.set(&s.pre_gain, false);
        self.eq.set(&s.eq, false);
        self.compressor.set(&s.compressor, false);
        self.limiter.set(&s.limiter, false);
        self.gain.set(&s.gain, false);
        self.guard.set(&guard(&s), false);
    }

    /// Processes interleaved frames in place, any number of them; the output
    /// isn't delayed. Samples past the last whole frame are left as they are; a
    /// sample that isn't a number goes in as silence, and one beyond
    /// [`INPUT_LIMIT`](super::INPUT_LIMIT) as that limit, so the filters can't
    /// overflow. Should a stage give something that isn't a number all the
    /// same, those frames come out as silence and the chain starts again from
    /// silence ([`OutputEngine::reset`]).
    pub fn process(&mut self, interleaved: &mut [f32]) {
        self.pick_up();
        let ch = self.channels;
        let whole = interleaved.len() / ch * ch;
        let Some((mut rest, _)) = interleaved.split_at_mut_checked(whole) else { return };
        while !rest.is_empty() {
            let frames = (CHUNK - self.phase).min(rest.len() / ch);
            let Some((chunk, tail)) = rest.split_at_mut_checked(frames * ch) else { return };
            rest = tail;
            for x in chunk.iter_mut() {
                *x = if x.is_finite() { x.clamp(-INPUT_LIMIT, INPUT_LIMIT) } else { 0. };
            }
            self.pre_gain.process(chunk, ch);
            self.eq.process(chunk);
            self.compressor.process(chunk, ch);
            self.limiter.process(chunk, ch);
            self.gain.process(chunk, ch);
            self.guard.process(chunk, ch);
            // A stage that overflowed keeps not-a-number in its memory and gives
            // nothing else from then on: silence for these frames, and the
            // chain starts again.
            if chunk.iter().any(|x| !x.is_finite()) {
                chunk.fill(0.);
                self.reset();
                continue;
            }
            self.phase += frames;
            if self.phase >= CHUNK {
                self.phase = 0;
                self.eq.tick();
            }
        }
    }
}

impl OutputHandle {
    /// New settings for the engine (checked into their limits first). It picks
    /// them up at the start of its next block and moves to them smoothly.
    pub fn set(&mut self, settings: &OutputSettings) {
        let settings = settings.sanitized();
        self.shared.collect();
        drop(self.shared.take_back());
        self.shared.post(Box::new(settings));
        self.settings = settings;
    }

    /// The settings last set.
    pub fn settings(&self) -> &OutputSettings {
        &self.settings
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::db_to_gain;
    use crate::eq::{Band, BandKind, response_db};
    use crate::output::OutputPreset;

    /// `channels` channels of tones at different frequencies and levels.
    fn music(frames: usize, channels: usize, amp: f32) -> Vec<f32> {
        (0..frames * channels)
            .map(|i| {
                let (f, k) = ((i / channels) as f32, (i % channels) as f32);
                ((f * (0.013 + 0.007 * k)).sin() * 0.6 + (f * 0.21).sin() * 0.4) * amp / (1. + 0.2 * k)
            })
            .collect()
    }

    #[test]
    fn rates_and_channels_outside_the_limits_are_refused() {
        let s = OutputSettings::default();
        assert_eq!(OutputEngine::new(8000, 2, &s).err(), Some(Error::Rate(8000)));
        assert_eq!(OutputEngine::new(48000, 0, &s).err(), Some(Error::Channels(0)));
        assert_eq!(OutputEngine::new(48000, 9, &s).err(), Some(Error::Channels(9)));
        assert!(Error::Channels(9).to_string().contains("1 to 8 channels"));
        let (e, _) = OutputEngine::new(44100, 8, &s).unwrap();
        assert_eq!((e.rate(), e.channels(), e.latency()), (44100, 8, 0));
    }

    #[test]
    fn flat_gives_out_full_scale_music_exactly_as_it_came_in() {
        for channels in [1, 2, 8] {
            let (mut e, _) = OutputEngine::new(48000, channels, &OutputPreset::Flat.settings()).unwrap();
            let mut input = music(9600, channels, 1.0);
            // Peaks at full scale, as mastered music has.
            input.iter_mut().step_by(97).for_each(|x| *x = x.signum());
            let top = input.iter().fold(0f32, |m, x| m.max(x.abs()));
            assert_eq!(top, 1.0);
            let mut x = input.clone();
            for b in x.chunks_mut(441 * channels) {
                e.process(b);
            }
            assert_eq!(x, input, "{channels}");
        }
    }

    #[test]
    fn the_gain_before_the_equaliser_turns_the_boosts_down_before_the_limiter() {
        // A loud tone, a band up 6 dB at its frequency, the limiter at -1 dBFS.
        let mut s = OutputSettings::flat();
        s.eq.on = true;
        s.eq.bands.as_mut_slice()[1] = Band { kind: BandKind::Peak, on: true, hz: 1000., gain_db: 6., q: 1. };
        s.limiter = crate::settings::Limiter { on: true, ceiling_db: -1. };
        let tone = |amp: f32| (0..48000).map(|i| (i as f32 * std::f32::consts::TAU * 1000. / 48000.).sin() * amp).collect::<Vec<f32>>();
        let peak = |x: &[f32]| x[24000..].iter().fold(0f32, |m, v| m.max(v.abs()));
        let run = |s: &OutputSettings| {
            let (mut e, _) = OutputEngine::new(48000, 1, s).unwrap();
            let mut x = tone(0.5);
            e.process(&mut x);
            x
        };
        // Turned down after: the limiter has already cut the boosted peaks.
        let mut after = s;
        after.gain = crate::settings::Gain { on: true, db: -6. };
        // Turned down before: the tone reaches the limiter as it is, under its ceiling.
        let mut before = s;
        before.pre_gain = crate::settings::Gain { on: true, db: -6. };
        let (a, b) = (peak(&run(&after)), peak(&run(&before)));
        assert!((b - 0.5).abs() < 0.02, "{b}");
        assert!(a < b - 0.05, "{a} {b}");
    }

    #[test]
    fn a_stage_that_can_make_it_louder_keeps_the_guard_under_full_scale() {
        let flat = OutputPreset::Flat.settings();
        assert_eq!(guard(&flat).ceiling_db, 0.);
        let mut up = flat;
        up.gain = crate::settings::Gain { on: true, db: 2. };
        assert_eq!(guard(&up).ceiling_db, OutputEngine::GUARD_DB);
        let mut down = flat;
        down.gain = crate::settings::Gain { on: true, db: -6. };
        assert_eq!(guard(&down).ceiling_db, 0., "turned down only");
        for p in [OutputPreset::BassBoost, OutputPreset::ClearVoices, OutputPreset::Night] {
            assert!(guard(&p.settings()).ceiling_db < 0., "{p:?}");
        }
        // Loud music with a boost: nothing over the guard's ceiling.
        let (mut e, _) = OutputEngine::new(48000, 2, &up).unwrap();
        let mut x = music(9600, 2, 1.0);
        e.process(&mut x);
        assert!(x.iter().all(|v| v.abs() <= db_to_gain(OutputEngine::GUARD_DB) + 1e-6));
    }

    #[test]
    fn flat_passes_every_channel_untouched_and_on_time() {
        // Everything under the guard's ceiling comes out as it went in.
        for channels in [1, 2, 6, 8] {
            let (mut e, _) = OutputEngine::new(48000, channels, &OutputPreset::Flat.settings()).unwrap();
            let input = music(4800, channels, 0.85);
            let mut x = input.clone();
            for b in x.chunks_mut(441 * channels) {
                e.process(b);
            }
            assert_eq!(x, input, "{channels}");
        }
        // A part of a frame at the end is left alone; not-a-number is silence.
        let (mut e, _) = OutputEngine::new(48000, 2, &OutputPreset::Flat.settings()).unwrap();
        let mut x = [f32::NAN, 0.5, 0.25];
        e.process(&mut x);
        assert_eq!(x, [0., 0.5, 0.25]);
    }

    #[test]
    fn one_overflowing_sample_doesnt_leave_the_output_without_numbers() {
        for preset in [OutputPreset::Flat, OutputPreset::Night, OutputPreset::BassBoost, OutputPreset::ClearVoices] {
            let mut s = preset.settings();
            s.eq.on = true;
            s.compressor.on = true;
            let (mut e, _) = OutputEngine::new(48000, 2, &s).unwrap();
            let mut x = music(48000, 2, 0.5);
            x[2 * 1000] = 3e38;
            x[2 * 1000 + 1] = -3e38;
            x[2 * 1001] = f32::INFINITY;
            for b in x.chunks_mut(480 * 2) {
                e.process(b);
            }
            assert!(x.iter().all(|v| v.is_finite() && v.abs() <= 1.), "{preset:?}");
            // The sound goes on after it.
            let tail = &x[2 * 24000..];
            assert!(tail.iter().filter(|v| v.abs() > 0.02).count() > tail.len() / 4, "{preset:?}");
        }
    }

    #[test]
    fn a_stage_that_lost_its_numbers_is_reset_and_the_block_is_silence() {
        let mut s = OutputPreset::Night.settings();
        s.compressor.on = true;
        let (mut e, _) = OutputEngine::new(48000, 2, &s).unwrap();
        e.compressor.poison();
        let mut x = music(CHUNK, 2, 0.5);
        e.process(&mut x);
        assert!(x.iter().all(|v| *v == 0.), "the frames that came out wrong are silence");
        let (mut fresh, _) = OutputEngine::new(48000, 2, &s).unwrap();
        let (mut a, mut b) = (music(480, 2, 0.5), music(480, 2, 0.5));
        e.process(&mut a);
        fresh.process(&mut b);
        assert!(a == b, "and the chain is as new");
    }

    #[test]
    fn any_block_length_gives_the_same_sound() {
        let s = OutputPreset::ClearVoices.settings();
        let input = music(9600, 2, 0.8);
        let run = |block: usize| {
            let (mut e, _) = OutputEngine::new(48000, 2, &s).unwrap();
            let mut x = input.clone();
            for b in x.chunks_mut(block * 2) {
                e.process(b);
            }
            x
        };
        let whole = run(9600);
        for block in [1, 7, 32, 441, 480, 1000] {
            assert_eq!(run(block), whole, "{block}");
        }
    }

    #[test]
    fn the_equaliser_is_heard_on_every_channel_without_delay() {
        let mut s = OutputSettings::flat();
        s.eq.on = true;
        s.eq.bands.as_mut_slice()[2] = Band::new(BandKind::Peak, 1000., 6., 1.);
        let want = response_db(s.eq.bands.as_slice(), 48000., 1000.);
        let (mut e, _) = OutputEngine::new(48000, 6, &s).unwrap();
        let tone: Vec<f32> = (0..48000 * 6).map(|i| ((i / 6) as f32 * std::f32::consts::TAU * 1000. / 48000.).sin() * 0.25).collect();
        let mut x = tone.clone();
        for b in x.chunks_mut(480 * 6) {
            e.process(b);
        }
        for k in 0..6 {
            let top = x.iter().skip(24000 * 6 + k).step_by(6).fold(0f32, |m, v| m.max(v.abs()));
            assert!((20. * (top / 0.25).log10() as f64 - want).abs() < 0.05, "channel {k}: {top}");
        }
    }

    #[test]
    fn the_limiter_keeps_every_channel_under_its_ceiling() {
        let mut s = OutputPreset::BassBoost.settings();
        s.limiter.ceiling_db = -3.;
        let c = db_to_gain(-3.);
        let (mut e, _) = OutputEngine::new(48000, 8, &s).unwrap();
        let mut x = music(48000, 8, 1.4);
        for b in x.chunks_mut(256 * 8) {
            e.process(b);
        }
        assert!(x.iter().all(|v| v.abs() <= c));
        assert!(x.iter().any(|v| v.abs() > c * 0.95), "it limits, it doesn't silence");
    }

    #[test]
    fn nothing_leaves_above_the_ceiling_whatever_the_settings() {
        let loud = |s: &OutputSettings| {
            let (mut e, _) = OutputEngine::new(48000, 2, s).unwrap();
            let mut x = music(48000, 2, 1.5);
            for b in x.chunks_mut(480 * 2) {
                e.process(b);
            }
            x.iter().fold(0f32, |m, v| m.max(v.abs()))
        };
        // Everything off but the gain, the most there is: the guard holds -1 dBFS.
        let mut s = OutputSettings::flat();
        s.gain = crate::settings::Gain { on: true, db: 12. };
        let top = loud(&s);
        assert!(top <= db_to_gain(OutputEngine::GUARD_DB) && top > db_to_gain(-1.5), "{top}");
        // Bands boosted as far as they go, the compressor's make-up up, no limiter.
        let mut s = OutputSettings::bass_boost().sanitized();
        s.limiter.on = false;
        s.eq.bands.as_mut_slice().iter_mut().for_each(|b| b.gain_db = 12.);
        s.compressor.on = true;
        s.compressor.makeup_db = 24.;
        assert!(loud(&s) <= db_to_gain(OutputEngine::GUARD_DB));
        // The limiter on: its own ceiling, even with the gain after it.
        let mut s = OutputSettings::bass_boost();
        s.limiter.ceiling_db = -6.;
        s.gain = crate::settings::Gain { on: true, db: 12. };
        assert!(loud(&s) <= db_to_gain(-6.));
    }

    #[test]
    fn reset_starts_again_from_silence() {
        let s = OutputPreset::ClearVoices.settings();
        let (mut used, _) = OutputEngine::new(48000, 2, &s).unwrap();
        let mut x = music(4800, 2, 1.2);
        used.process(&mut x);
        used.reset();
        let (mut fresh, _) = OutputEngine::new(48000, 2, &s).unwrap();
        let (mut a, mut b) = (music(960, 2, 0.7), music(960, 2, 0.7));
        used.process(&mut a);
        fresh.process(&mut b);
        assert_eq!(a, b);
    }

    #[test]
    fn night_evens_loud_and_quiet() {
        let level = |s: &OutputSettings, amp: f32| {
            let (mut e, _) = OutputEngine::new(48000, 2, s).unwrap();
            let mut x = music(48000, 2, amp);
            for b in x.chunks_mut(960) {
                e.process(b);
            }
            let tail = &x[48000..];
            (tail.iter().map(|v| v * v).sum::<f32>() / tail.len() as f32).sqrt()
        };
        let flat = OutputPreset::Flat.settings();
        let night = OutputPreset::Night.settings();
        let spread = |s: &OutputSettings| 20. * (level(s, 0.8) / level(s, 0.008)).log10();
        // 40 dB apart as they come; much closer at night.
        assert!((spread(&flat) - 40.).abs() < 0.5);
        assert!(spread(&night) < 25., "{}", spread(&night));
    }

    #[test]
    fn new_settings_arrive_at_the_next_block_and_glide() {
        let (mut e, mut h) = OutputEngine::new(48000, 2, &OutputPreset::Flat.settings()).unwrap();
        let mut x = music(480, 2, 0.5);
        e.process(&mut x);
        h.set(&OutputPreset::Night.settings());
        h.set(&OutputPreset::BassBoost.settings());
        assert_eq!(*h.settings(), OutputPreset::BassBoost.settings());
        assert_eq!(*e.settings(), OutputPreset::Flat.settings());
        let mut x = music(480, 2, 0.5);
        e.process(&mut x);
        assert_eq!(*e.settings(), OutputPreset::BassBoost.settings(), "only the newest");
        // Out of limits: pulled in.
        let mut wild = OutputPreset::Night.settings();
        wild.gain.db = 90.;
        h.set(&wild);
        assert_eq!(h.settings().gain.db, 12.);
    }
}
