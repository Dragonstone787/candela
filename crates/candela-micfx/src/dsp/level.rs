//! Stage 1: the input gain, by hand or automatic (`settings::InputGain`).
//!
//! The automatic level listens to the sound after noise removal ([`Level::listen`]),
//! in blocks of 10 ms: a block is the voice when the noise remover heard says so
//! (`noise::Presence`), or without one when the block stands
//! [`VOICE_OVER_FLOOR_DB`] over the quietest the sound has been lately (the
//! noise); either way for [`VOICE_BLOCKS`] blocks in a row (so a click doesn't
//! count), louder than [`SILENCE_DB`] and, once the voice's level is known, no
//! more than [`BELOW_VOICE_DB`] under it ([`YOUNG_BELOW_VOICE_DB`] for the first
//! [`KNOWN_S`] of speech, so a call that begins loud settles). The voice's level is
//! the mean power of those blocks over the last second or two, taken back to before
//! the gain; the gain moves towards what brings it to the target, a few dB a second
//! (faster for the first seconds of speech, while it finds the level, and faster
//! down than up), and only while someone speaks: in pauses it stays, so the noise
//! between words is never turned up. A voice that would reach full scale turns it
//! down at once, and the gain comes back quickly after.
//!
//! **The user's usual level** ([`Usual`]) keeps the voice's level from following a
//! shout or a laugh: above it the level rises only slowly, so the normal voice after
//! a loud moment still counts as the voice. And once [`KNOWN_S`] of the user's speech
//! are known, a voice far under it (another voice in the room, the television while
//! the user only listens) turns the gain up only very slowly.
//!
//! It listens after the noise removal, some 45 ms after the gain was applied,
//! which a level that moves this slowly doesn't notice.

#![cfg_attr(not(test), deny(clippy::indexing_slicing, clippy::unwrap_used, clippy::expect_used, clippy::panic))]

use super::{FADE_MS, Ramp, db_to_gain, samples};
use crate::settings::{self, AUTO_MAX_DB, AUTO_MIN_DB};

/// How far over the floor a block must be to be the voice, dB.
const VOICE_OVER_FLOOR_DB: f32 = 10.;
/// How many blocks in a row it must be so.
const VOICE_BLOCKS: u32 = 3;
/// Quieter than this (dBFS, before the gain) is never a voice.
const SILENCE_DB: f32 = -75.;
/// Nor is a block this far under the voice's level, once that is known.
const BELOW_VOICE_DB: f32 = 20.;
/// A remover says a frame is a voice from this on (0 to 1).
const REMOVER_VOICE: f32 = 0.5;
/// The floor is the quietest block in [`FLOOR_SPANS`] spans of this many blocks.
const FLOOR_SPAN: u32 = 25;
const FLOOR_SPANS: usize = 8;
/// The voice's level averages over this long (s) once found, and this long
/// while it is being found (the first [`FINDING_S`] of speech).
const SETTLED_TAU_S: f32 = 1.5;
const FINDING_TAU_S: f32 = 0.3;
const FINDING_S: f32 = 3.;
/// Once found, the voice's level rises at once as far as [`OVER_USUAL_DB`] over the
/// user's usual level ([`Usual`]), beyond it at most [`RISE_DB_S`] a second of speech:
/// a shout isn't the voice's new level (the normal voice after it would fall out of
/// the window under it), a voice that stays louder (the user came closer) is within
/// seconds.
const RISE_DB_S: f32 = 2.;
const OVER_USUAL_DB: f32 = 6.;
/// The window under the voice's level for the first [`KNOWN_S`] of speech.
const YOUNG_BELOW_VOICE_DB: f32 = 30.;
/// Once this much of the user's speech is known (s), a voice more than [`FAR_DB`]
/// under their usual level turns the gain up at most [`FAR_UP_DB_S`] dB a second.
const KNOWN_S: f32 = 10.;
const FAR_DB: f32 = 8.;
const FAR_UP_DB_S: f32 = 0.1;
/// The usual level follows the voice's level over the last [`NOW_TAU_S`] (s) of
/// speech: at most [`USUAL_YOUNG_DB_S`] a second either way for the first
/// [`KNOWN_S`], then [`USUAL_DB_S`], and only [`USUAL_FAR_DB_S`] down while the
/// voice is [`FAR_DB`] under it.
const NOW_TAU_S: f32 = 0.3;
const USUAL_YOUNG_DB_S: f32 = 3.;
const USUAL_DB_S: f32 = 0.5;
const USUAL_FAR_DB_S: f32 = 0.1;
/// How fast the gain moves, dB a second: up, down, and either way while finding.
const UP_DB_S: f32 = 3.;
const DOWN_DB_S: f32 = 8.;
const FINDING_DB_S: f32 = 15.;
/// Closer than this to where it should be, the gain rests (dB).
const DEADBAND_DB: f32 = 0.5;
/// A voice block whose peak, after the gain, reaches this turns the gain down
/// by [`OVERLOAD_STEP_DB`] at once.
const OVERLOAD: f32 = 0.9;
const OVERLOAD_STEP_DB: f32 = 1.;
/// How fast the gain comes back after that, dB a second, as far as the voice's
/// level wants it.
const OVERLOAD_BACK_DB_S: f32 = 10.;

/// How much of a voice a stage has heard, for [`Usual`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Heard {
    /// Its level is being found.
    Finding,
    /// Less than [`KNOWN_S`] of it.
    Young,
    Known,
}

impl Heard {
    /// After `seconds` of the voice, of which the first are spent `finding` its level.
    pub(crate) fn after(seconds: f32, finding: bool) -> Heard {
        match (finding, seconds < KNOWN_S) {
            (true, _) => Heard::Finding,
            (false, true) => Heard::Young,
            (false, false) => Heard::Known,
        }
    }
}

/// The level the user's voice usually has, beside the voice's level a stage
/// remembers (the automatic level's, and the noise stage's in `noise::around`),
/// from the voice's steps of 10 ms.
pub(crate) struct Usual {
    /// The usual level, dB.
    db: f32,
    /// The voice's mean power over the last [`NOW_TAU_S`], and in dB.
    now: f32,
    now_db: f32,
}

impl Usual {
    pub(crate) const fn new() -> Self {
        Usual { db: -200., now: 0., now_db: -200. }
    }

    /// The remembered voice's power after one more step of the voice: `average`,
    /// its mean with the step in, risen at most [`RISE_DB_S`] over `was` (`steps_s`
    /// steps a second) where it goes more than [`OVER_USUAL_DB`] over the usual level.
    pub(crate) fn hold(&self, was: f32, average: f32, steps_s: f32) -> f32 {
        let most = (was * db_to_gain(RISE_DB_S / steps_s).powi(2)).max(db_to_gain(self.db + OVER_USUAL_DB).powi(2));
        average.min(most)
    }

    /// Hears a step of the voice of power `p`; `remembered_db` is the voice's level
    /// the stage remembers now, which the usual level is while it is being found.
    pub(crate) fn hear(&mut self, p: f32, remembered_db: f32, heard: Heard, steps_s: f32) {
        let a = (-1. / (NOW_TAU_S * steps_s)).exp();
        self.now = if self.now <= 0. { p } else { a * self.now + (1. - a) * p };
        self.now_db = 10. * (self.now + 1e-20).log10();
        let gap = self.now_db - self.db;
        let most = |db_s: f32| gap.clamp(-db_s / steps_s, db_s / steps_s);
        self.db += match heard {
            Heard::Finding => remembered_db - self.db,
            Heard::Young => most(USUAL_YOUNG_DB_S),
            Heard::Known if gap < -FAR_DB => -USUAL_FAR_DB_S / steps_s,
            Heard::Known => most(USUAL_DB_S),
        };
    }

    /// Whether the voice now is more than [`FAR_DB`] under the usual level.
    pub(crate) fn far(&self) -> bool {
        self.now_db < self.db - FAR_DB
    }
}

pub(crate) struct Level {
    /// The gain applied, moved over [`FADE_MS`] to each new value.
    gain: Ramp,
    on: bool,
    auto: bool,
    manual_db: f32,
    target_db: f32,
    /// The automatic gain now, dB.
    auto_db: f32,
    /// Samples a block, and this block's so far: its energy and its peak.
    block: u32,
    count: u32,
    energy: f32,
    peak: f32,
    /// The quietest block (dB before the gain) in each of the last spans, and in
    /// this one.
    floors: [f32; FLOOR_SPANS],
    span_min: f32,
    span_left: u32,
    slot: usize,
    /// Voice blocks in a row, and in all.
    run: u32,
    seen: u32,
    /// The voice's mean power (before the gain); 0 until heard.
    speech: f32,
    usual: Usual,
    /// How far under what the voice's level wants a voice at full scale has
    /// turned the gain (dB), for it to come back at [`OVERLOAD_BACK_DB_S`].
    ducked: f32,
    /// Blocks a second.
    blocks_s: f32,
    /// What the noise remover heard says of the sound now: a voice (0 to 1), or
    /// `None` while none is heard.
    remover_voice: Option<f32>,
}

impl Level {
    pub(crate) fn new(rate: u32, s: &settings::InputGain) -> Self {
        let block = samples(rate, 10.);
        let mut l = Level {
            gain: Ramp::new(1., samples(rate, FADE_MS)),
            on: s.on,
            auto: s.auto,
            manual_db: s.db,
            target_db: s.target_db,
            auto_db: s.db.clamp(AUTO_MIN_DB, AUTO_MAX_DB),
            block,
            count: 0,
            energy: 0.,
            peak: 0.,
            floors: [f32::INFINITY; FLOOR_SPANS],
            span_min: f32::INFINITY,
            span_left: FLOOR_SPAN,
            slot: 0,
            run: 0,
            seen: 0,
            speech: 0.,
            usual: Usual::new(),
            ducked: 0.,
            blocks_s: rate as f32 / block as f32,
            remover_voice: None,
        };
        l.set(s, true);
        l
    }

    pub(crate) fn set(&mut self, s: &settings::InputGain, snap: bool) {
        if s.auto && !(self.auto && self.on) {
            // Switched to automatic: it starts from the gain by hand.
            self.auto_db = s.db.clamp(AUTO_MIN_DB, AUTO_MAX_DB);
            self.ducked = 0.;
        }
        self.on = s.on;
        self.auto = s.auto;
        self.manual_db = s.db;
        self.target_db = s.target_db;
        let to = db_to_gain(self.wanted_db());
        if snap {
            self.gain.snap(to);
        } else {
            self.gain.set(to);
        }
    }

    /// The gain it is going to, dB.
    fn wanted_db(&self) -> f32 {
        match (self.on, self.auto) {
            (false, _) => 0.,
            (true, false) => self.manual_db,
            (true, true) => self.auto_db,
        }
    }

    /// The gain now, dB: the automatic level's, or the one by hand.
    pub(crate) fn gain_db(&self) -> f32 {
        20. * self.gain.value().max(1e-9).log10()
    }

    /// How far a voice at full scale holds the automatic gain under what the
    /// voice's level wants, dB (0 by hand).
    pub(crate) fn ducked_db(&self) -> f32 {
        if self.on && self.auto { self.ducked } else { 0. }
    }

    /// Applies the gain to `chunk` (mono).
    pub(crate) fn process(&mut self, chunk: &mut [f32]) {
        if self.gain.settled() {
            let g = self.gain.value();
            if g != 1. {
                chunk.iter_mut().for_each(|x| *x *= g);
            }
        } else {
            for x in chunk.iter_mut() {
                *x *= self.gain.next();
            }
        }
    }

    /// Listens to `chunk`, the sound after noise removal, for the automatic
    /// level, with what the noise remover heard says of it (`voice`: whether it
    /// is a voice, 0 to 1; `None` without one).
    pub(crate) fn listen(&mut self, chunk: &[f32], voice: Option<f32>) {
        if !(self.on && self.auto) {
            return;
        }
        self.remover_voice = voice;
        for &x in chunk {
            self.energy += x * x;
            self.peak = self.peak.max(x.abs());
            self.count += 1;
            if self.count >= self.block {
                self.end_block();
            }
        }
    }

    fn end_block(&mut self) {
        let power = self.energy / self.count.max(1) as f32;
        let peak = self.peak;
        (self.energy, self.peak, self.count) = (0., 0., 0);
        // Back to before the gain.
        let applied = self.gain_db();
        let db = 10. * (power + 1e-20).log10() - applied;
        self.span_min = self.span_min.min(db);
        self.span_left -= 1;
        if self.span_left == 0 {
            if let Some(f) = self.floors.get_mut(self.slot) {
                *f = self.span_min;
            }
            self.slot = (self.slot + 1) % FLOOR_SPANS;
            self.span_min = f32::INFINITY;
            self.span_left = FLOOR_SPAN;
        }
        let floor = self.floors.iter().fold(self.span_min, |m, &f| m.min(f));
        let stands_out = match self.remover_voice {
            Some(v) => v >= REMOVER_VOICE,
            None => db > floor + VOICE_OVER_FLOOR_DB,
        };
        let heard_s = self.seen as f32 / self.blocks_s;
        let known = self.speech > 0. && heard_s >= FINDING_S;
        let window = if heard_s < KNOWN_S { YOUNG_BELOW_VOICE_DB } else { BELOW_VOICE_DB };
        let near_voice = !known || db > 10. * self.speech.log10() - window;
        if stands_out && near_voice && db > SILENCE_DB {
            self.run = self.run.saturating_add(1);
        } else {
            self.run = 0;
        }
        if self.run < VOICE_BLOCKS {
            return;
        }
        let finding = heard_s < FINDING_S;
        self.seen = self.seen.saturating_add(1);
        // Before the gain; nothing counts as louder than full scale (one wild
        // sample mustn't set the level for seconds).
        let p = (power * db_to_gain(-applied).powi(2)).min(1.);
        let tau = if finding { FINDING_TAU_S } else { SETTLED_TAU_S };
        let a = (-1. / (tau * self.blocks_s)).exp();
        let average = if self.speech <= 0. { p } else { a * self.speech + (1. - a) * p };
        self.speech = if finding || self.speech <= 0. { average } else { self.usual.hold(self.speech, average, self.blocks_s) };
        let speech_db = 10. * (self.speech + 1e-20).log10();
        let heard = Heard::after(self.seen as f32 / self.blocks_s, finding);
        self.usual.hear(p, speech_db, heard, self.blocks_s);
        let far = heard == Heard::Known && self.usual.far();
        let to = (self.target_db - speech_db).clamp(AUTO_MIN_DB, AUTO_MAX_DB);
        let step = |db_s: f32| db_s / self.blocks_s;
        let gap = to - self.auto_db;
        self.ducked = self.ducked.min(gap.max(0.));
        if peak >= OVERLOAD {
            let before = self.auto_db;
            self.auto_db = (self.auto_db - OVERLOAD_STEP_DB).max(AUTO_MIN_DB);
            self.ducked += before - self.auto_db;
        } else if self.ducked > 0. && !finding {
            let back = self.ducked.min(step(OVERLOAD_BACK_DB_S));
            self.auto_db += back;
            self.ducked -= back;
        } else if gap.abs() > DEADBAND_DB {
            let rate = if finding {
                FINDING_DB_S
            } else if gap > 0. && far {
                FAR_UP_DB_S
            } else if gap > 0. {
                UP_DB_S
            } else {
                DOWN_DB_S
            };
            self.auto_db += gap.clamp(-step(rate), step(rate));
        }
        self.gain.set(db_to_gain(self.auto_db));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::peak;
    use crate::noise::tests::{voice, white};

    const RATE: u32 = 48000;

    fn auto(target_db: f32) -> settings::InputGain {
        settings::InputGain { on: true, db: 0., auto: true, target_db }
    }

    /// Runs `input` through the gain, listening to what comes out (no noise
    /// removal between), in 10 ms blocks; the gain (dB) after each second.
    fn run(level: &mut Level, input: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let mut out = input.to_vec();
        let mut gains = Vec::new();
        for (i, b) in out.chunks_mut(480).enumerate() {
            level.process(b);
            level.listen(b, None);
            if (i + 1) % 100 == 0 {
                gains.push(level.gain_db());
            }
        }
        (out, gains)
    }

    /// The voice's RMS over its syllables (dB).
    fn voice_db(x: &[f32]) -> f32 {
        let parts: Vec<f32> = x.iter().enumerate().filter(|(i, _)| crate::noise::tests::speaking(*i)).map(|(_, v)| *v).collect();
        10. * (parts.iter().map(|v| v * v).sum::<f32>() / parts.len().max(1) as f32).log10()
    }

    #[test]
    fn a_quiet_voice_is_brought_up_to_the_target_and_a_loud_one_down() {
        for (voice_rms_db, noise_db) in [(-45f32, -85f32), (-30., -70.), (-12., -60.)] {
            let n = RATE as usize * 12;
            let v = voice(n, 10f32.powf(voice_rms_db / 20.));
            let x: Vec<f32> = v.iter().zip(white(n, 10f32.powf(noise_db / 20.), 3)).map(|(a, b)| a + b).collect();
            let mut l = Level::new(RATE, &auto(-20.));
            let (out, gains) = run(&mut l, &x);
            // Within a few seconds the voice is at the target, within 1.5 dB, and
            // stays there.
            let late = &out[n / 2..];
            let got = voice_db(late);
            assert!((got - -20.).abs() < 1.5, "{voice_rms_db} dB in: {got:.1} dB out, gains {gains:?}");
            assert!(gains[6..].windows(2).all(|w| (w[1] - w[0]).abs() < 1.), "{gains:?}");
        }
    }

    #[test]
    fn the_gain_stays_where_it_is_in_pauses_and_noise_alone() {
        // A voice with the room's noise under it, 30 dB down.
        let n = RATE as usize * 8;
        let v: Vec<f32> = voice(n, 10f32.powf(-40. / 20.)).iter().zip(white(n, 10f32.powf(-70. / 20.), 4)).map(|(a, b)| a + b).collect();
        let mut l = Level::new(RATE, &auto(-20.));
        let (_, gains) = run(&mut l, &v);
        let found = *gains.last().unwrap();
        assert!(found > 15., "{gains:?}");
        // That noise alone for 10 s: the gain doesn't move.
        let (out, gains) = run(&mut l, &white(RATE as usize * 10, 10f32.powf(-70. / 20.), 5));
        assert!(gains.iter().all(|g| (g - found).abs() < 0.01), "{found} then {gains:?}");
        // The noise came out as loud as the voice's gain makes it, no louder.
        let rms = (out.iter().map(|v| v * v).sum::<f32>() / out.len() as f32).sqrt();
        assert!((20. * rms.log10() - (-70. + found)).abs() < 0.5);
    }

    #[test]
    fn it_never_goes_past_its_range_and_a_voice_at_full_scale_turns_it_down() {
        let n = RATE as usize * 8;
        // Too quiet to reach the target: the most it gives.
        let mut l = Level::new(RATE, &auto(-10.));
        let (_, gains) = run(&mut l, &voice(n, 10f32.powf(-60. / 20.)));
        assert!(*gains.last().unwrap() > AUTO_MAX_DB - 1. && gains.iter().all(|&g| g <= AUTO_MAX_DB), "{gains:?}");
        // A loud voice after it: down, at once, so it doesn't stay at full scale.
        let (out, _) = run(&mut l, &voice(RATE as usize * 4, 0.3));
        let tail = &out[RATE as usize * 2..];
        assert!(peak(tail) < 1.5, "{}", peak(tail));
    }

    /// `seconds` of [`voice`] at `db` dBFS while sounding.
    fn talk(seconds: usize, db: f32) -> Vec<f32> {
        voice(RATE as usize * seconds, db_to_gain(db))
    }

    #[test]
    fn a_shout_leaves_the_gain_as_it_was_within_seconds() {
        // A quiet microphone (the voice at -38 dBFS) at each rate: one level hears
        // a second 25 dB louder in the middle (a shout, a laugh), the other the
        // normal voice; 10 s after, both are where they were.
        for rate in [48000, 44100, 16000] {
            let mut shouted = Level::new(rate, &auto(-20.));
            let mut calm = Level::new(rate, &auto(-20.));
            for l in [&mut shouted, &mut calm] {
                run(l, &talk(20, -38.));
            }
            let found = calm.gain_db();
            run(&mut shouted, &talk(1, -13.));
            run(&mut calm, &talk(1, -38.));
            let (_, gains) = run(&mut shouted, &talk(10, -38.));
            run(&mut calm, &talk(10, -38.));
            assert!((shouted.gain_db() - calm.gain_db()).abs() < 1. && (calm.gain_db() - found).abs() < 1., "{rate} Hz: {found:.1} before, {gains:?} after");
        }
    }

    #[test]
    fn a_voice_far_under_the_users_is_hardly_turned_up() {
        // 25 s of the user at -30 dBFS, then 30 s of only a voice 15 dB under (the
        // television while the user listens): the gain rises less than 5 dB, where
        // it would bring that voice to the target. Another level hears silence
        // instead; seconds after the user speaks again both are as they were.
        let mut listened = Level::new(RATE, &auto(-20.));
        let mut silent = Level::new(RATE, &auto(-20.));
        for l in [&mut listened, &mut silent] {
            run(l, &talk(25, -30.));
        }
        let found = silent.gain_db();
        let (_, gains) = run(&mut listened, &talk(30, -45.));
        assert!(gains.iter().all(|g| g - found < 5.), "{found:.1} before, {gains:?}");
        run(&mut silent, &vec![0.; RATE as usize * 30]);
        for l in [&mut listened, &mut silent] {
            run(l, &talk(4, -30.));
        }
        assert!((listened.gain_db() - silent.gain_db()).abs() < 1.5, "{:.1} {:.1}", listened.gain_db(), silent.gain_db());
    }

    #[test]
    fn a_call_that_begins_loud_or_a_voice_that_stays_louder_settles_within_seconds() {
        // The first 4 s 16 dB louder (a greeting), then the voice at -30 dBFS: 20 s
        // into the call the gain is within 3 dB of right (+10).
        let mut l = Level::new(RATE, &auto(-20.));
        run(&mut l, &talk(4, -14.));
        let (_, gains) = run(&mut l, &talk(16, -30.));
        assert!((l.gain_db() - 10.).abs() < 3., "{gains:?}");
        // 10 dB louder for good (the user came closer): right within 10 s.
        run(&mut l, &talk(20, -30.));
        let (_, gains) = run(&mut l, &talk(10, -20.));
        assert!(l.gain_db().abs() < 2., "{gains:?}");
    }

    #[test]
    fn by_hand_or_off_it_is_the_gain_set() {
        let x = white(4800, 0.1, 1);
        let mut l = Level::new(RATE, &settings::InputGain::manual(true, 12.));
        let (out, _) = run(&mut l, &x);
        assert!((out[100] / x[100] - db_to_gain(12.)).abs() < 1e-4);
        let mut l = Level::new(RATE, &settings::InputGain { on: false, ..auto(-20.) });
        let (out, _) = run(&mut l, &x);
        assert_eq!(out, x);
        // Switched to automatic, it starts from the gain by hand.
        let mut l = Level::new(RATE, &settings::InputGain::manual(true, 9.));
        l.set(&settings::InputGain { db: 9., ..auto(-20.) }, false);
        assert_eq!(l.auto_db, 9.);
    }
}
