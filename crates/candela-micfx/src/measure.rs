//! "Set up by measuring": a microphone's levels from two short takes of its
//! sound before any of Candela's effects, one of the room (the user stays
//! quiet) and one of the voice (the user talks normally), and what to set from
//! them ([`advise`]): where the microphone's own gain should be, the automatic
//! level, the noise removal's strength and the gate's threshold.
//!
//! Plain arithmetic on samples: the service records the takes (the plugin's
//! effects off meanwhile) and applies the advice through its usual settings
//! path; nothing here opens a device.
//!
//! - **The room** is the median level of the quiet take's 20 ms frames, after
//!   its first half second (the click of the button, the end of a word): a
//!   sound now and then (a key, a chair) doesn't move a median.
//! - **The voice** is the level of the voice take's frames that stand out from
//!   the room and are within 25 dB of its loudest (the 95th percentile frame),
//!   averaged as power: the pauses between words are left out. Its peaks are
//!   the 95th percentile of those frames' peaks, so one bump of the desk
//!   doesn't count as the voice's peak; the loudest sample is kept apart.
//! - **The gain** moves the voice's peaks to [`PEAK_TARGET_DB`] before the
//!   effects, keeping the loudest sample under [`CEILING_DB`]; a take that
//!   clipped is turned down at least [`CLIP_CUT_DB`] (how loud it really was
//!   isn't known). Moves smaller than [`GAIN_DEADBAND_DB`] are left out.
//! - **Noise removal**: Low from [`LOW_ABOVE_DB`] between voice and room,
//!   Medium from [`MEDIUM_ABOVE_DB`], High below.
//! - **The gate** listens to the sound after the input gain and before noise
//!   removal (`settings::Gate`): with the automatic level on, the voice reaches
//!   it at the target and the room at the target less the distance between
//!   them. Its threshold goes [`GATE_SHARE`] of the way from the room to the
//!   voice, at least [`GATE_ABOVE_ROOM_DB`] over the room and at least
//!   [`GATE_BELOW_VOICE_DB`] under the voice; where that doesn't fit, the gate
//!   stays off.
//! - **Too far**: a voice less than [`MIN_DISTANCE_DB`] over the room can't be
//!   fixed by any setting; the advice says so (the microphone has to come
//!   closer), and still sets High.

use crate::settings::{AUTO_MAX_DB, AUTO_MIN_DB, InputGain, NoiseStrength, limit};
use serde::Serialize;

/// How long the room is recorded, and the voice.
pub const QUIET_SECONDS: f32 = 4.0;
pub const VOICE_SECONDS: f32 = 6.0;
/// Where the voice's peaks should be before the effects, dBFS.
pub const PEAK_TARGET_DB: f32 = -12.0;
/// The loudest sample stays under this, dBFS.
pub const CEILING_DB: f32 = -3.0;
/// A take that clipped is turned down at least this much.
pub const CLIP_CUT_DB: f32 = 6.0;
/// Gain moves smaller than this aren't advised.
pub const GAIN_DEADBAND_DB: f32 = 2.0;
/// The voice must be this far over the room for any setting to help.
pub const MIN_DISTANCE_DB: f32 = 10.0;
/// Noise removal's strength by the distance between voice and room.
pub const LOW_ABOVE_DB: f32 = 30.0;
pub const MEDIUM_ABOVE_DB: f32 = 20.0;
/// The gate's threshold: this share of the way from the room to the voice ...
pub const GATE_SHARE: f32 = 0.4;
/// ... at least this far over the room and this far under the voice.
pub const GATE_ABOVE_ROOM_DB: f32 = 6.0;
pub const GATE_BELOW_VOICE_DB: f32 = 10.0;

/// A frame's length, seconds.
const FRAME_SECONDS: f32 = 0.02;
/// The start of the quiet take that is left out, seconds.
const SKIP_SECONDS: f32 = 0.5;
/// Silence, dBFS (a digital zero has no level).
const FLOOR_DB: f32 = -120.0;
/// The voice frames: over the room by this ...
const VOICE_OVER_ROOM_DB: f32 = 3.0;
/// ... and within this of the loudest frames.
const VOICE_RANGE_DB: f32 = 25.0;
/// The voice must be heard this long.
const MIN_VOICE_SECONDS: f32 = 0.6;
/// A sample this loud counts as clipped.
const CLIPPED: f32 = 0.999;

/// The levels measured, before any of Candela's effects, dBFS.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Levels {
    /// The room, while nobody speaks.
    pub room_db: f32,
    /// The voice while speaking (pauses left out).
    pub voice_db: f32,
    /// The voice's peaks.
    pub voice_peak_db: f32,
    /// The loudest sample of the voice take.
    pub max_peak_db: f32,
    /// How long the voice was heard, seconds.
    pub voice_seconds: f32,
    /// Samples of the voice take at full scale.
    pub clipped: u32,
}

impl Levels {
    /// How far the voice is over the room, dB.
    pub fn distance_db(&self) -> f32 {
        self.voice_db - self.room_db
    }
}

/// Why the takes give no levels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unmeasured {
    /// Both takes are silence: the microphone is muted, or sends nothing.
    Silent,
    /// No voice stood out from the room.
    NoVoice,
    /// A take is too short to measure (less than a second).
    TooShort,
}

impl Unmeasured {
    pub fn id(self) -> &'static str {
        match self {
            Unmeasured::Silent => "silent",
            Unmeasured::NoVoice => "no_voice",
            Unmeasured::TooShort => "too_short",
        }
    }

    /// What the user reads.
    pub fn words(self) -> &'static str {
        match self {
            Unmeasured::Silent => "The microphone sent only silence: it may be muted (on the microphone or in Windows), or another app holds it",
            Unmeasured::NoVoice => "No voice stood out from the room's noise: talk as you do in a call, close to the microphone, and measure again",
            Unmeasured::TooShort => "The recording was too short to measure",
        }
    }
}

fn db(x: f32) -> f32 {
    if x > 0.0 { (20.0 * x.log10()).max(FLOOR_DB) } else { FLOOR_DB }
}

/// Each 20 ms frame's RMS and peak level, dBFS.
fn frames(rate: u32, samples: &[f32]) -> Vec<(f32, f32)> {
    let n = ((rate as f32 * FRAME_SECONDS) as usize).max(1);
    samples
        .chunks_exact(n)
        .map(|f| {
            let power = f.iter().map(|s| s * s).sum::<f32>() / n as f32;
            let peak = f.iter().fold(0f32, |m, s| m.max(s.abs()));
            (db(power.sqrt()), db(peak))
        })
        .collect()
}

/// The value at share `q` (0..1) of `values`, sorted.
fn quantile(mut values: Vec<f32>, q: f32) -> f32 {
    if values.is_empty() {
        return FLOOR_DB;
    }
    values.sort_by(f32::total_cmp);
    let i = ((values.len() - 1) as f32 * q.clamp(0.0, 1.0)).round() as usize;
    values.get(i).copied().unwrap_or(FLOOR_DB)
}

/// Samples that are numbers, within full scale.
fn clean(samples: &[f32]) -> Vec<f32> {
    samples.iter().map(|s| if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 }).collect()
}

/// The levels of a quiet take and a voice take, both at `rate`.
pub fn levels(rate: u32, quiet: &[f32], voice: &[f32]) -> Result<Levels, Unmeasured> {
    let rate = rate.max(1);
    if (quiet.len() as f32) < rate as f32 || (voice.len() as f32) < rate as f32 {
        return Err(Unmeasured::TooShort);
    }
    let (quiet, voice) = (clean(quiet), clean(voice));
    if quiet.iter().chain(&voice).all(|s| *s == 0.0) {
        return Err(Unmeasured::Silent);
    }
    let skip = ((rate as f32 * SKIP_SECONDS) as usize).min(quiet.len());
    let room_db = quantile(frames(rate, quiet.get(skip..).unwrap_or_default()).into_iter().map(|f| f.0).collect(), 0.5);
    let voice_frames = frames(rate, &voice);
    let loud = quantile(voice_frames.iter().map(|f| f.0).collect(), 0.95);
    let threshold = (room_db + VOICE_OVER_ROOM_DB).max(loud - VOICE_RANGE_DB);
    let speech: Vec<(f32, f32)> = voice_frames.iter().copied().filter(|f| f.0 >= threshold && f.0 > FLOOR_DB).collect();
    let voice_seconds = speech.len() as f32 * FRAME_SECONDS;
    if voice_seconds < MIN_VOICE_SECONDS {
        return Err(Unmeasured::NoVoice);
    }
    let power = speech.iter().map(|f| 10f32.powf(f.0 / 10.0)).sum::<f32>() / speech.len() as f32;
    let voice_db = (10.0 * power.log10()).max(FLOOR_DB);
    let voice_peak_db = quantile(speech.iter().map(|f| f.1).collect(), 0.95);
    let max = voice.iter().fold(0f32, |m, s| m.max(s.abs()));
    let clipped = voice.iter().filter(|s| s.abs() >= CLIPPED).count().min(u32::MAX as usize) as u32;
    Ok(Levels { room_db, voice_db, voice_peak_db, max_peak_db: db(max), voice_seconds, clipped })
}

/// A gain the advice may set: where it is now and its range, dB.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct GainRange {
    pub now_db: f32,
    pub min_db: f32,
    pub max_db: f32,
}

/// What to set, from the levels.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Advice {
    /// How far the voice is over the room, dB.
    pub distance_db: f32,
    /// Under [`MIN_DISTANCE_DB`]: no setting fixes it; the microphone has to
    /// come closer.
    pub too_far: bool,
    /// How much the microphone's own gain should move, dB (0: leave it).
    pub gain_change_db: f32,
    /// Where a gain Candela can set goes: the move, within its range (`None`
    /// without one, or with nothing to move).
    pub gain_to_db: Option<f32>,
    /// What the range leaves of the move, dB (the automatic level makes it up).
    pub gain_short_db: f32,
    pub noise: NoiseStrength,
    /// The automatic level's target: its default, which the advice puts back
    /// where it was changed.
    pub target_db: f32,
    /// The gate: on, and its threshold.
    pub gate_on: bool,
    pub gate_threshold_db: f32,
}

/// Rounded to half a decibel.
fn half(db: f32) -> f32 {
    (db * 2.0).round() / 2.0
}

/// What to set for a microphone whose takes gave `levels`, with the gain
/// Candela can set (`gain`, `None` when it can't).
pub fn advise(levels: &Levels, gain: Option<GainRange>) -> Advice {
    let distance_db = levels.distance_db();
    // The gain: the peaks to the target, the loudest sample under the ceiling.
    let mut change = (PEAK_TARGET_DB - levels.voice_peak_db).min(CEILING_DB - levels.max_peak_db);
    if levels.clipped > 0 {
        change = change.min(-CLIP_CUT_DB);
    }
    let mut change = half(change);
    if change.abs() < GAIN_DEADBAND_DB && levels.clipped == 0 {
        change = 0.0;
    }
    let (gain_to_db, gain_short_db) = match gain {
        Some(g) if change != 0.0 => {
            let to = (g.now_db + change).clamp(g.min_db.min(g.max_db), g.max_db.max(g.min_db));
            (Some(half(to)), half(g.now_db + change - to))
        }
        _ => (None, 0.0),
    };
    let noise = if distance_db >= LOW_ABOVE_DB {
        NoiseStrength::Low
    } else if distance_db >= MEDIUM_ABOVE_DB {
        NoiseStrength::Medium
    } else {
        NoiseStrength::High
    };
    let target_db = InputGain::default().target_db;
    // The gate hears the sound after the input gain: the voice comes at the
    // target (as far as the automatic level reaches), the room `distance` under it.
    let made = change - gain_short_db;
    let auto = (target_db - (levels.voice_db + made)).clamp(AUTO_MIN_DB, AUTO_MAX_DB);
    let voice_at_gate = levels.voice_db + made + auto;
    let room_at_gate = levels.room_db + made + auto;
    let lowest = room_at_gate + GATE_ABOVE_ROOM_DB;
    let highest = voice_at_gate - GATE_BELOW_VOICE_DB;
    let wanted = room_at_gate + GATE_SHARE * (voice_at_gate - room_at_gate);
    let (min, max) = limit("gate.threshold_db").map_or((-80.0, 0.0), |l| (l.min, l.max));
    let gate_on = lowest <= highest;
    let gate_threshold_db = wanted.clamp(lowest.min(highest), highest.max(lowest)).clamp(min, max).round();
    Advice {
        distance_db: (distance_db * 10.0).round() / 10.0,
        too_far: distance_db < MIN_DISTANCE_DB,
        gain_change_db: change,
        gain_to_db,
        gain_short_db,
        noise,
        target_db,
        gate_on,
        gate_threshold_db,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    /// White-ish noise at `rms` (a fixed sequence).
    fn noise(seconds: f32, rms: f32, seed: u64) -> Vec<f32> {
        let mut s = seed | 1;
        (0..(RATE as f32 * seconds) as usize)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 7;
                s ^= s << 17;
                // Uniform in -1..1 has an RMS of 1/sqrt(3).
                ((s >> 40) as f32 / (1u64 << 24) as f32 * 2.0 - 1.0) * rms * 3f32.sqrt()
            })
            .collect()
    }

    /// The room's noise with a voice in it: a tone of `amp` peak, on for 0.6 s
    /// of each second.
    fn talk(seconds: f32, amp: f32, room: f32) -> Vec<f32> {
        noise(seconds, room, 7)
            .into_iter()
            .enumerate()
            .map(|(i, n)| {
                let t = i as f32 / RATE as f32;
                n + if t.fract() < 0.6 { amp * (std::f32::consts::TAU * 180.0 * t).sin() } else { 0.0 }
            })
            .collect()
    }

    fn near(a: f32, b: f32, by: f32) -> bool {
        (a - b).abs() <= by
    }

    #[test]
    fn the_room_and_the_voice_are_measured_apart() {
        // Room at -60 dBFS RMS; a voice whose peaks are at -30 dBFS (RMS -33).
        let quiet = noise(4.0, 0.001, 3);
        let voice = talk(6.0, 10f32.powf(-30.0 / 20.0), 0.001);
        let l = levels(RATE, &quiet, &voice).unwrap();
        assert!(near(l.room_db, -60.0, 0.5), "{l:?}");
        assert!(near(l.voice_db, -33.0, 0.5), "{l:?}");
        assert!(near(l.voice_peak_db, -30.0, 0.5), "{l:?}");
        assert!(near(l.voice_seconds, 3.6, 0.2), "the pauses are left out: {l:?}");
        assert_eq!(l.clipped, 0);
        assert!(near(l.distance_db(), 27.0, 1.0));
    }

    #[test]
    fn a_click_at_the_start_and_a_bump_do_not_count() {
        let mut quiet = noise(4.0, 0.001, 3);
        // The button's click in the first half second, a key later.
        for s in &mut quiet[1000..3000] {
            *s = 0.5;
        }
        for s in &mut quiet[100_000..100_480] {
            *s = 0.3;
        }
        let mut voice = talk(6.0, 10f32.powf(-30.0 / 20.0), 0.001);
        voice[200_000] = 0.9;
        let l = levels(RATE, &quiet, &voice).unwrap();
        assert!(near(l.room_db, -60.0, 0.5), "{l:?}");
        assert!(near(l.voice_peak_db, -30.0, 0.5), "{l:?}");
        assert!(near(l.max_peak_db, 20.0 * 0.9f32.log10(), 0.1), "the loudest sample is kept apart: {l:?}");
    }

    #[test]
    fn silence_and_no_voice_are_said() {
        assert_eq!(levels(RATE, &vec![0.0; 4 * 48_000], &vec![0.0; 6 * 48_000]), Err(Unmeasured::Silent));
        assert_eq!(levels(RATE, &noise(4.0, 0.01, 3), &noise(6.0, 0.01, 9)), Err(Unmeasured::NoVoice));
        assert_eq!(levels(RATE, &[0.1; 100], &[0.1; 100]), Err(Unmeasured::TooShort));
        // Nonsense samples are silence.
        assert_eq!(levels(RATE, &vec![f32::NAN; 48_000], &vec![0.0; 48_000]), Err(Unmeasured::Silent));
        for u in [Unmeasured::Silent, Unmeasured::NoVoice, Unmeasured::TooShort] {
            assert!(!u.id().is_empty() && !u.words().is_empty());
        }
    }

    fn at(room: f32, voice: f32, peak: f32, max: f32, clipped: u32) -> Levels {
        Levels { room_db: room, voice_db: voice, voice_peak_db: peak, max_peak_db: max, voice_seconds: 3.0, clipped }
    }

    #[test]
    fn a_quiet_microphone_is_turned_up_to_the_target_within_its_range() {
        // Peaks at -30: 18 dB up, Windows' level at 0 dB of -10..+30.
        let a = advise(&at(-62.0, -36.0, -30.0, -26.0, 0), Some(GainRange { now_db: 0.0, min_db: -10.0, max_db: 30.0 }));
        assert_eq!(a.gain_change_db, 18.0);
        assert_eq!((a.gain_to_db, a.gain_short_db), (Some(18.0), 0.0));
        // Only 10 dB left in the range: the rest is the automatic level's.
        let a = advise(&at(-62.0, -36.0, -30.0, -26.0, 0), Some(GainRange { now_db: 20.0, min_db: -10.0, max_db: 30.0 }));
        assert_eq!((a.gain_to_db, a.gain_short_db), (Some(30.0), 8.0));
        // Nothing Candela can set: the move is advised, not set.
        let a = advise(&at(-62.0, -36.0, -30.0, -26.0, 0), None);
        assert_eq!((a.gain_change_db, a.gain_to_db), (18.0, None));
        // The loudest sample stays under the ceiling.
        let a = advise(&at(-62.0, -36.0, -30.0, -8.0, 0), None);
        assert_eq!(a.gain_change_db, 5.0);
    }

    #[test]
    fn a_loud_or_clipping_microphone_is_turned_down_and_a_good_one_left() {
        let a = advise(&at(-50.0, -10.0, -4.0, -1.0, 0), None);
        assert_eq!(a.gain_change_db, -8.0);
        let a = advise(&at(-50.0, -8.0, -1.0, 0.0, 120), None);
        assert!(a.gain_change_db <= -CLIP_CUT_DB, "{a:?}");
        let a = advise(&at(-60.0, -18.0, -12.8, -9.0, 0), Some(GainRange { now_db: 0.0, min_db: 0.0, max_db: 30.0 }));
        assert_eq!((a.gain_change_db, a.gain_to_db), (0.0, None), "within the dead band: left alone");
    }

    #[test]
    fn the_noise_removal_follows_the_distance() {
        let strength = |room: f32| advise(&at(room, -20.0, -12.0, -10.0, 0), None).noise;
        assert_eq!(strength(-55.0), NoiseStrength::Low);
        assert_eq!(strength(-45.0), NoiseStrength::Medium);
        assert_eq!(strength(-38.0), NoiseStrength::High);
        let far = advise(&at(-28.0, -20.0, -12.0, -10.0, 0), None);
        assert!(far.too_far && far.noise == NoiseStrength::High && far.distance_db == 8.0);
        assert!(!advise(&at(-31.0, -20.0, -12.0, -10.0, 0), None).too_far);
    }

    #[test]
    fn the_gate_sits_between_the_room_and_the_voice_as_the_gate_hears_them() {
        // 40 dB apart: the voice at the target (-20), the room at -60; 40 % of
        // the way up is -44.
        let a = advise(&at(-70.0, -30.0, -24.0, -20.0, 0), None);
        assert_eq!(a.target_db, -20.0);
        assert!(a.gate_on);
        assert_eq!(a.gate_threshold_db, -44.0);
        // 18 dB apart: room -38, voice -20; at least 6 over the room, 10 under
        // the voice.
        let a = advise(&at(-48.0, -30.0, -24.0, -20.0, 0), None);
        assert!(a.gate_on && (-32.0..=-30.0).contains(&a.gate_threshold_db), "{a:?}");
        // 14 dB: no room for a gate.
        let a = advise(&at(-44.0, -30.0, -24.0, -20.0, 0), None);
        assert!(!a.gate_on, "{a:?}");
        // A very quiet voice that the gain's range and the automatic level
        // can't lift all the way: the gate's levels come from what they reach.
        let a = advise(&at(-100.0, -70.0, -64.0, -60.0, 0), Some(GainRange { now_db: 0.0, min_db: 0.0, max_db: 10.0 }));
        assert_eq!((a.gain_to_db, a.gain_short_db), (Some(10.0), 42.0));
        assert!(a.gate_on && a.gate_threshold_db == -48.0, "{a:?}");
    }

    #[test]
    fn measured_takes_give_advice_end_to_end() {
        let quiet = noise(4.0, 0.0005, 3);
        let voice = talk(6.0, 10f32.powf(-32.0 / 20.0), 0.0005);
        let l = levels(RATE, &quiet, &voice).unwrap();
        let a = advise(&l, Some(GainRange { now_db: 0.0, min_db: 0.0, max_db: 30.0 }));
        assert!(near(a.gain_change_db, 20.0, 1.0), "{a:?}");
        assert_eq!(a.noise, NoiseStrength::Low);
        assert!(!a.too_far && a.gate_on);
    }
}
