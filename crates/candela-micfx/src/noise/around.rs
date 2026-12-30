//! What the noise stage does around its remover, a 10 ms frame at a time: it
//! brings the voice to the level the remover works best at and back after it
//! (the drive), and it turns down what the remover leaves between words (the
//! expander, with the clicks of keys and mice ducked).
//!
//! **The drive.** DeepFilterNet works far worse on a quiet voice: with the voice
//! at -46 dBFS it takes three to seven times as much of it away (log-spectral
//! distance 2.2 to 5.9 dB against 0.7 to 0.8 at -26 to -20 dBFS, `examples/measure.rs`,
//! "levels"), and a voice at -56 dBFS is under its own silence threshold. So the
//! stage turns its input up (or down) by the drive before the remover and back
//! down by as much after it, the remover's output lined up with the input it
//! came from: the user's own level (by hand or automatic) stays as it was, and
//! the remover always hears the voice near [`DRIVE_TARGET_DB`]. The drive
//! follows the voice's level as the stage tracks it, slowly, only while the user
//! speaks.
//!
//! **The voice's level** is the mean power of the frames the remover keeps as a
//! voice ([`super::Presence`]), three in a row, within [`TRACK_WITHIN_DB`] of the
//! level once known (so a quieter voice further away doesn't pull it down), and
//! not bursts (below). Beside it the stage keeps the user's usual level as the
//! automatic level does (`dsp::level::Usual`): over it the voice's level rises only
//! slowly, so a shout or a laugh doesn't leave the normal voice after it under the
//! window, and the expander closed on it. While the automatic level holds the
//! input gain under what the voice's level wants for a moment (a voice at full
//! scale turned it down, [`Around::duck`]), the stage measures the sound as if it
//! didn't.
//!
//! **The expander** (a downward expander keyed by the remover's judgement):
//! a frame is the user speaking when the remover keeps it as a voice and it is
//! within [`LOUD_DB`] of the voice's level; it opens the expander, which stays open
//! [`HOLD_FRAMES`] after (word ends, quiet syllables). It also opens early, before
//! a word reaches the output, when the sound before the remover (30 ms ahead of
//! the frame the stage puts out) rises near the voice's level and stays there.
//! Otherwise what the remover left is turned down: by twice as much as it is
//! under [`BELOW_DB`] under the voice's level (a ratio of 1:3), up to the
//! setting's `expand_db`, closing at most [`RELEASE_DB`] a frame and coming back
//! up at most [`RECOVER_DB`] a frame (so changing the setting doesn't click).
//!
//! **Clicks.** A frame where the sound before the remover jumps [`BURST_RISE_DB`]
//! over the frames before and is back within [`BURST_BACK_DB`] of them 20 to 30 ms
//! later (a key, a mouse button, a tap on the desk: a voice lasts longer) never
//! opens the expander or counts as the voice, and between words it is turned
//! down by the whole `expand_db` at once. While the user speaks (the expander
//! open or held) nothing is ducked, so "t", "k" and "p" keep their bursts.
//!
//! The stage knows the frame it puts out a whole frame before it plays and the
//! sound before the remover 30 ms further ahead, so none of this adds delay. It
//! runs while a remover is heard; with none, the expander comes back open
//! (smoothly) and the drive stays where it was.

#![cfg_attr(not(test), deny(clippy::indexing_slicing, clippy::unwrap_used, clippy::expect_used, clippy::panic))]

use crate::dsp::db_to_gain;
use crate::dsp::level::{Heard, Usual};

use super::FRAME;

/// The voice's level (RMS while speaking, dBFS) the remover hears.
pub(crate) const DRIVE_TARGET_DB: f32 = -20.;
/// The drive's range, dB.
const DRIVE_MIN_DB: f32 = -10.;
const DRIVE_MAX_DB: f32 = 30.;
/// How fast the drive moves, dB a voice frame: while the voice's level is first
/// being found (30 dB a second), and after (3 dB a second).
const DRIVE_FINDING_DB: f32 = 0.3;
const DRIVE_STEP_DB: f32 = 0.03;
/// Voice frames before the voice's level is known (the expander acts), and
/// while it is being found.
const KNOWN_FRAMES: u32 = 30;
const FINDING_FRAMES: u32 = 200;
/// Frames a second.
const FRAMES_S: f32 = super::RATE as f32 / FRAME as f32;
/// The voice's level averages over this many voice frames (and this many while
/// it is being found).
const TAU_FRAMES: f32 = 150.;
const FINDING_TAU_FRAMES: f32 = 20.;
/// A voice frame counts towards the level only within this of it.
const TRACK_WITHIN_DB: f32 = 15.;
/// Frames in a row the remover must keep as a voice for them to count.
const TRACK_RUN: u32 = 3;
/// Without the remover's word, a frame this far over the quietest the sound
/// has been is the voice.
const STANDS_OUT_DB: f32 = 15.;
/// Quieter than this is never the voice (dBFS).
const SILENCE_DB: f32 = -75.;
/// A frame within this of the voice's level that the remover keeps as a voice
/// is the user speaking.
pub(crate) const LOUD_DB: f32 = 12.;
/// The remover keeps a frame as a voice from this on (`Presence::now`).
const VOICE: f32 = 0.5;
/// The expander's threshold, under the voice's level.
pub(crate) const BELOW_DB: f32 = 20.;
/// dB turned down for each dB under the threshold.
const SLOPE: f32 = 2.;
/// How long it stays open after the user's voice, in frames.
pub(crate) const HOLD_FRAMES: u32 = 12;
/// How fast it closes, dB a frame ...
const RELEASE_DB: f32 = 3.;
/// ... and comes back up when nobody speaks (what it turns down got louder,
/// or the setting changed).
const RECOVER_DB: f32 = 6.;
/// How fast it opens for the voice (and ducks a click): over this many samples
/// at the start of the frame.
const ATTACK: usize = 48;
/// A burst: this far over the two frames before ...
const BURST_RISE_DB: f32 = 6.;
/// ... and back within this of them two and three frames later.
const BURST_BACK_DB: f32 = 6.;
/// The sound before the remover rising this near the voice's level, for two
/// frames, opens the expander early; and it must stand this far over the
/// quietest it has been lately.
const COMING_OVER_FLOOR_DB: f32 = 10.;
/// The quietest the sound before the remover has been: the lowest frame in
/// [`FLOOR_SPANS`] spans of [`FLOOR_SPAN`] frames.
const FLOOR_SPAN: u32 = 20;
const FLOOR_SPANS: usize = 8;
/// The most frames the frame put out is older than the newest input frame (the
/// remover's delay: three frames for DeepFilterNet, one for RNNoise).
pub(crate) const MAX_AHEAD: usize = 3;
/// Frames of the sound before the remover kept: two before the frame put out,
/// that frame, and the ones after it.
const RAW: usize = 3 + MAX_AHEAD;

fn level_db(frame: &[f32]) -> f32 {
    let p = frame.iter().map(|x| x * x).sum::<f32>() / frame.len().max(1) as f32;
    10. * (p + 1e-20).log10()
}

/// How the expander's gain moves.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Move {
    /// To the target at once (over [`ATTACK`] samples): it opens for the voice,
    /// or ducks a click.
    Open,
    Duck,
    /// Over the frame, at most [`RELEASE_DB`] down or [`RECOVER_DB`] up.
    Smooth,
}

/// A gain moving from `from` to `to` over the first `len` samples of a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Glide {
    pub(crate) from: f32,
    pub(crate) to: f32,
    pub(crate) len: usize,
}

impl Glide {
    const fn still(g: f32) -> Self {
        Glide { from: g, to: g, len: 1 }
    }

    #[inline]
    pub(crate) fn at(&self, i: usize) -> f32 {
        if i + 1 >= self.len { self.to } else { self.from + (self.to - self.from) * (i + 1) as f32 / self.len as f32 }
    }
}

pub(crate) struct Around {
    /// How many frames the frame put out is older than the newest input frame.
    ahead: usize,
    /// The sound before the remover: the levels of the frames from two before
    /// the frame put out to the newest (at `2 + ahead`).
    raw: [f32; RAW],
    floors: [f32; FLOOR_SPANS],
    span_min: f32,
    span_left: u32,
    slot: usize,
    /// The drive now, dB, and the glide each of the frames on their way
    /// through the remover had (the oldest first, the newest at `ahead`).
    drive_db: f32,
    drives: [Glide; MAX_AHEAD + 1],
    /// The voice's mean power (dBFS when known), voice frames counted, and the
    /// run of frames the remover keeps.
    voice_power: f32,
    voice_frames: u32,
    run: u32,
    usual: Usual,
    /// How far the automatic level holds the input gain under what it wants for
    /// a moment, dB.
    back_db: f32,
    /// The expander: how far it turns down at most (dB), where it is (dB),
    /// and the frames left of its hold.
    range_db: f32,
    gain_db: f32,
    hold: u32,
}

impl Around {
    /// For a stage whose output is `ahead` frames (at most [`MAX_AHEAD`]) behind
    /// its input.
    pub(crate) fn new(ahead: usize, expand_db: f32) -> Self {
        Around {
            ahead: ahead.clamp(1, MAX_AHEAD),
            raw: [-120.; RAW],
            floors: [f32::INFINITY; FLOOR_SPANS],
            span_min: f32::INFINITY,
            span_left: FLOOR_SPAN,
            slot: 0,
            drive_db: 0.,
            drives: [Glide::still(1.); MAX_AHEAD + 1],
            voice_power: 0.,
            voice_frames: 0,
            run: 0,
            usual: Usual::new(),
            back_db: 0.,
            range_db: expand_db.max(0.),
            gain_db: 0.,
            hold: 0,
        }
    }

    pub(crate) fn set(&mut self, expand_db: f32) {
        self.range_db = expand_db.max(0.);
    }

    /// The automatic level holds the input gain `db` under what it wants for a
    /// moment.
    pub(crate) fn duck(&mut self, db: f32) {
        self.back_db = db.max(0.);
    }

    /// The voice's level, dBFS, once known.
    pub(crate) fn voice_db(&self) -> Option<f32> {
        (self.voice_frames >= KNOWN_FRAMES).then(|| 10. * (self.voice_power + 1e-20).log10())
    }

    /// The drive now, dB.
    #[cfg(test)]
    pub(crate) fn drive_db(&self) -> f32 {
        self.drive_db
    }

    /// A new frame before the remover (`input`, the user's level): notes its
    /// level and gives the glide of the drive to put on it.
    pub(crate) fn input(&mut self, input: &[f32]) -> Glide {
        let db = level_db(input);
        let newest = 2 + self.ahead;
        if let Some(r) = self.raw.get_mut(..=newest) {
            r.rotate_left(1);
        }
        if let Some(last) = self.raw.get_mut(newest) {
            *last = db;
        }
        self.span_min = self.span_min.min(db);
        self.span_left = self.span_left.saturating_sub(1);
        if self.span_left == 0 {
            if let Some(f) = self.floors.get_mut(self.slot) {
                *f = self.span_min;
            }
            self.slot = (self.slot + 1) % FLOOR_SPANS;
            self.span_min = f32::INFINITY;
            self.span_left = FLOOR_SPAN;
        }
        let from = self.drives.get(self.ahead).map_or(1., |g| g.to);
        let glide = Glide { from, to: db_to_gain(self.drive_db), len: FRAME };
        if let Some(d) = self.drives.get_mut(..=self.ahead) {
            d.rotate_left(1);
        }
        if let Some(last) = self.drives.get_mut(self.ahead) {
            *last = glide;
        }
        glide
    }

    /// The drive's glide on the frame the remover puts out now (the input frame
    /// `ahead` frames back), to take off its output.
    pub(crate) fn undo(&self) -> Glide {
        self.drives.first().copied().unwrap_or(Glide::still(1.))
    }

    /// The level of the sound before the remover, `k` frames after the frame
    /// put out (negative: before it).
    fn raw_at(&self, k: isize) -> f32 {
        let k = k.clamp(-2, self.ahead as isize);
        usize::try_from(2 + k).ok().and_then(|i| self.raw.get(i)).copied().unwrap_or(-120.)
    }

    /// Whether the frame put out holds a burst: a click, not a voice. It is
    /// back down in the last two frames the stage has seen after it (the last
    /// one when that is the only one).
    fn burst(&self) -> bool {
        let a = self.ahead as isize;
        let before = self.raw_at(-1).min(self.raw_at(-2));
        let now = self.raw_at(0);
        let after = self.raw_at(a).min(self.raw_at((a - 1).max(1)));
        now >= before + BURST_RISE_DB && after <= before + BURST_BACK_DB
    }

    fn floor(&self) -> f32 {
        self.floors.iter().fold(self.span_min, |m, &f| m.min(f))
    }

    /// The frame the remover put out (`out`, back at the user's level), whose
    /// voice the remover judged `voice` (`None`: no remover is heard): tracks
    /// the voice and the drive, and runs the expander on it.
    pub(crate) fn output(&mut self, out: &mut [f32], voice: Option<f32>) {
        let level = level_db(out);
        let burst = self.burst();
        let Some(voice) = voice else {
            // No remover heard: back to open, smoothly.
            self.run = 0;
            self.hold = 0;
            self.apply(out, 0., Move::Smooth);
            return;
        };
        // The voice's level, and the drive after it, from the sound before the
        // remover: frames the remover keeps as a voice or, while the drive is
        // far from right (a remover hearing a very quiet voice takes much of it
        // away), frames that stand well over the quietest the sound has been.
        let raw = self.raw_at(0);
        let back = self.back_db;
        let known = self.voice_db();
        let stands_out = raw >= self.floor() + STANDS_OUT_DB && known.is_none_or(|v| (v + self.drive_db - DRIVE_TARGET_DB).abs() > 6.);
        self.run = if (voice >= VOICE || stands_out) && !burst { self.run.saturating_add(1) } else { 0 };
        if self.run >= TRACK_RUN && raw > SILENCE_DB && known.is_none_or(|v| raw + back > v - TRACK_WITHIN_DB) {
            let finding = self.voice_frames < FINDING_FRAMES;
            let tau = if finding { FINDING_TAU_FRAMES } else { TAU_FRAMES };
            let a = (-1. / tau).exp();
            let p = 10f32.powf((raw + back) / 10.);
            let average = if self.voice_frames == 0 { p } else { a * self.voice_power + (1. - a) * p };
            self.voice_power = if finding || self.voice_frames == 0 { average } else { self.usual.hold(self.voice_power, average, FRAMES_S) };
            let v = 10. * (self.voice_power + 1e-20).log10();
            self.usual.hear(p, v, Heard::after(self.voice_frames as f32 / FRAMES_S, finding), FRAMES_S);
            self.voice_frames = self.voice_frames.saturating_add(1);
            let to = (DRIVE_TARGET_DB - v).clamp(DRIVE_MIN_DB, DRIVE_MAX_DB);
            let step = if finding { DRIVE_FINDING_DB } else { DRIVE_STEP_DB };
            self.drive_db += (to - self.drive_db).clamp(-step, step);
        }
        // The expander, at the voice's level as the input gain has it now.
        let Some(v) = self.voice_db().map(|v| v - back) else {
            self.apply(out, 0., Move::Smooth);
            return;
        };
        let speaking = voice >= VOICE && !burst && level >= v - LOUD_DB;
        if speaking {
            self.hold = HOLD_FRAMES;
        } else {
            self.hold = self.hold.saturating_sub(1);
        }
        let floor = self.floor();
        let rising = |k: isize| self.raw_at(k) >= v - LOUD_DB && self.raw_at(k) >= floor + COMING_OVER_FLOOR_DB;
        let coming = (1..self.ahead as isize).any(|k| rising(k) && rising(k + 1));
        if speaking || self.hold > 0 || coming {
            self.apply(out, 0., Move::Open);
        } else if burst {
            self.apply(out, -self.range_db, Move::Duck);
        } else {
            let target = -((v - BELOW_DB - level) * SLOPE).clamp(0., self.range_db);
            self.apply(out, target, Move::Smooth);
        }
    }

    /// Moves the expander's gain towards `target` (dB) and puts it on `out`.
    fn apply(&mut self, out: &mut [f32], target: f32, how: Move) {
        let from = self.gain_db;
        let (to, len) = match how {
            Move::Open | Move::Duck => (target, ATTACK),
            Move::Smooth => (target.clamp(from - RELEASE_DB, from + RECOVER_DB), out.len()),
        };
        self.gain_db = to;
        if from == 0. && to == 0. {
            return;
        }
        let g = Glide { from: db_to_gain(from), to: db_to_gain(to), len };
        for (i, x) in out.iter_mut().enumerate() {
            *x *= g.at(i);
        }
    }

    /// The expander's gain now, dB.
    #[cfg(test)]
    pub(crate) fn gain_db(&self) -> f32 {
        self.gain_db
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::noise::tests::{Rng, white};

    /// [`Around`] as the stage runs it, around a remover that keeps everything
    /// and is `ahead` frames late, judging a frame a voice by `voice`.
    struct Sim {
        a: Around,
        frames: Vec<Vec<f32>>,
        glides: Vec<Glide>,
    }

    impl Sim {
        fn new(ahead: usize, expand_db: f32) -> Sim {
            Sim { a: Around::new(ahead, expand_db), frames: vec![vec![0.; FRAME]; ahead], glides: vec![Glide::still(1.); ahead] }
        }

        /// One frame in; the frame put out (`ahead` frames back) and that frame
        /// as it went in.
        fn frame(&mut self, x: &[f32], voice: Option<f32>) -> (Vec<f32>, Vec<f32>) {
            let g = self.a.input(x);
            self.frames.push(x.to_vec());
            self.glides.push(g);
            let orig = self.frames.remove(0);
            let heard = self.glides.remove(0);
            // The drive taken off the remover's output is the one its input had.
            assert_eq!(self.a.undo(), heard);
            let mut out: Vec<f32> = orig.iter().enumerate().map(|(i, x)| x * heard.at(i) / self.a.undo().at(i)).collect();
            self.a.output(&mut out, voice);
            (out, orig)
        }

        /// The gain of each sample of the frame put out.
        fn gains(&mut self, x: &[f32], voice: Option<f32>) -> Vec<f32> {
            let (out, orig) = self.frame(x, voice);
            out.iter().zip(&orig).map(|(y, x)| y / x).collect()
        }
    }

    /// Equal but for rounding.
    fn same(a: &[f32], b: &[f32]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() <= 1e-6 * y.abs().max(1e-3))
    }

    fn tone(rms_db: f32, seed: u64) -> Vec<f32> {
        white(FRAME, db_to_gain(rms_db), seed)
    }

    /// Speech-like: frames of `db` judged a voice, then quieter frames judged
    /// none, `n` frames in all.
    fn talk(sim: &mut Sim, db: f32, room_db: f32, n: usize) {
        for i in 0..n {
            let speaking = i % 50 < 30;
            let x = if speaking { tone(db, i as u64 + 1) } else { tone(room_db, i as u64 + 1) };
            sim.frame(&x, Some(if speaking { 1. } else { 0. }));
        }
    }

    #[test]
    fn silence_stays_silence() {
        for ahead in 1..=MAX_AHEAD {
            let mut s = Sim::new(ahead, 40.);
            for _ in 0..500 {
                let (out, _) = s.frame(&[0.; FRAME], Some(0.));
                assert!(out.iter().all(|&y| y == 0.));
            }
            assert_eq!(s.a.drive_db(), 0.);
            assert!(s.a.voice_db().is_none());
        }
    }

    #[test]
    fn the_drive_brings_a_quiet_voice_to_the_remover_and_back() {
        // A voice at -46 dBFS in a room 25 dB under it: within a few seconds the
        // remover hears it near -20 dBFS, and each frame's drive is the one
        // taken off it after (`Sim::frame`).
        let mut s = Sim::new(3, 0.);
        talk(&mut s, -46., -71., 600);
        let v = s.a.voice_db().unwrap();
        assert!((v + 46.).abs() < 1., "{v:.1}");
        assert!((s.a.drive_db() - 26.).abs() < 1., "{:.1}", s.a.drive_db());
        // Without the expander, what comes out is what went in.
        for i in 0..20 {
            let (out, orig) = s.frame(&tone(-46., 100 + i), Some(1.));
            assert!(same(&out, &orig));
        }
        // A loud voice is turned down for it, as far as the drive goes.
        let mut s = Sim::new(1, 0.);
        talk(&mut s, -6., -40., 600);
        assert!((s.a.drive_db() - DRIVE_MIN_DB).abs() < 0.5, "{:.1}", s.a.drive_db());
        // With no remover heard it stays where it is.
        let d = s.a.drive_db();
        for i in 0..200 {
            s.frame(&tone(-30., i), None);
        }
        assert_eq!(s.a.drive_db(), d);
    }

    #[test]
    fn the_drive_finds_the_voice_without_the_removers_word() {
        // A remover that hears no voice at all (DeepFilterNet on a voice far
        // under its range): the frames that stand well out of the room still
        // bring the drive up.
        let mut s = Sim::new(3, 0.);
        for i in 0..800 {
            let x = if i % 50 < 30 { tone(-56., i) } else { tone(-80., i) };
            s.frame(&x, Some(0.));
        }
        assert!(s.a.drive_db() > 25., "{:.1}", s.a.drive_db());
    }

    #[test]
    fn the_expander_turns_down_the_pauses_and_keeps_the_voice() {
        let mut s = Sim::new(3, 25.);
        talk(&mut s, -26., -60., 600);
        // The voice: untouched, and the frames after it for the hold.
        for i in 0..30 {
            let (out, orig) = s.frame(&tone(-26., 1000 + i), Some(1.));
            if i >= 3 {
                assert!(same(&out, &orig));
            }
        }
        for i in 0..HOLD_FRAMES as u64 - 1 {
            s.frame(&tone(-60., 2000 + i), Some(0.));
            assert_eq!(s.a.gain_db(), 0.);
        }
        // Then the room is turned down, at most 3 dB a frame, to the whole
        // range ...
        let mut last = 0.;
        for i in 0..40 {
            s.frame(&tone(-60., 3000 + i), Some(0.));
            let g = s.a.gain_db();
            assert!(g <= last && g >= last - RELEASE_DB, "{g} after {last}");
            last = g;
        }
        assert_eq!(last, -25.);
        // ... a quiet one only as far as it is under the threshold (2 dB under
        // it: 4 dB down).
        for i in 0..40 {
            s.frame(&tone(-48., 4000 + i), Some(0.));
        }
        assert!((s.a.gain_db() + 4.).abs() < 0.5, "{}", s.a.gain_db());
        // The voice coming back opens it before its first frame is put out:
        // the sound before the remover is three frames ahead.
        s.frame(&tone(-26., 5000), Some(0.));
        s.frame(&tone(-26., 5001), Some(0.));
        let (out, orig) = s.frame(&tone(-48., 5002), Some(0.));
        assert_eq!(s.a.gain_db(), 0.);
        assert!(same(&out[ATTACK..], &orig[ATTACK..]));
    }

    #[test]
    fn a_shout_leaves_the_voices_level_as_it_was_within_seconds() {
        // Two stages hear the same talk; one of them a second 20 dB louder in the
        // middle. 10 s after, both have the voice's level and drive they had, and
        // the shouted one keeps the words untouched.
        let (mut shouted, mut calm) = (Sim::new(3, 25.), Sim::new(3, 25.));
        for s in [&mut shouted, &mut calm] {
            talk(s, -26., -60., 1500);
        }
        talk(&mut shouted, -6., -60., 100);
        talk(&mut calm, -26., -60., 100);
        for s in [&mut shouted, &mut calm] {
            talk(s, -26., -60., 1000);
        }
        let (a, b) = (shouted.a.voice_db().unwrap(), calm.a.voice_db().unwrap());
        assert!((a - b).abs() < 1. && (b + 26.).abs() < 1., "{a:.1} and {b:.1}");
        assert!((shouted.a.drive_db() - calm.a.drive_db()).abs() < 1., "{:.1} {:.1}", shouted.a.drive_db(), calm.a.drive_db());
        for i in 0..30 {
            let (out, orig) = shouted.frame(&tone(-26., 8000 + i), Some(1.));
            if i >= 3 {
                assert!(same(&out, &orig));
            }
        }
    }

    #[test]
    fn a_click_between_words_is_ducked_and_never_opens_it() {
        let mut s = Sim::new(3, 25.);
        talk(&mut s, -26., -60., 600);
        for i in 0..60 {
            s.frame(&tone(-60., 6000 + i), Some(0.));
        }
        assert_eq!(s.a.gain_db(), -25.);
        // A key: one frame 30 dB over the room (louder than the voice), judged
        // a voice by the remover when it comes out.
        let mut r = Rng::new(5);
        let mut gains = Vec::new();
        for i in 0..10 {
            let x: Vec<f32> = if i == 3 { (0..FRAME).map(|_| r.next() * 0.3).collect() } else { tone(-60., 7000 + i) };
            s.frame(&x, Some(if i == 6 { 1. } else { 0. }));
            gains.push(s.a.gain_db());
        }
        assert!(gains.iter().all(|&g| g == -25.), "{gains:?}");
        let v = s.a.voice_db().unwrap();
        assert!((v + 26.).abs() < 1., "the voice's level stays: {v:.1}");
    }

    /// The largest step from one sample's gain to the next over `frames` frames
    /// of a steady sound, starting from `last`.
    fn steps(s: &mut Sim, frames: usize, voice: Option<f32>, last: &mut f32) -> f32 {
        let x = vec![0.001; FRAME];
        let mut most = 0f32;
        for _ in 0..frames {
            for g in s.gains(&x, voice) {
                most = most.max((g - *last).abs());
                *last = g;
            }
        }
        most
    }

    #[test]
    fn changing_the_setting_moves_it_smoothly() {
        let mut s = Sim::new(3, 0.);
        talk(&mut s, -26., -60., 600);
        let mut last = 1.;
        steps(&mut s, 30, Some(0.), &mut last);
        assert_eq!((s.a.gain_db(), last), (0., 1.));
        // Switched on in a pause: it closes at the release, sample by sample.
        s.a.set(40.);
        let most = steps(&mut s, 30, Some(0.), &mut last);
        assert!(most < 0.002, "{most}");
        assert!((s.a.gain_db() + 28.).abs() < 0.1, "{}", s.a.gain_db());
        // Off again: back up as smoothly.
        s.a.set(0.);
        let most = steps(&mut s, 30, Some(0.), &mut last);
        assert!(most < 0.002, "{most}");
        assert_eq!(s.a.gain_db(), 0.);
        // And with the remover gone.
        s.a.set(40.);
        steps(&mut s, 30, Some(0.), &mut last);
        let most = steps(&mut s, 30, None, &mut last);
        assert!(most < 0.002, "{most}");
        assert_eq!(s.a.gain_db(), 0.);
    }
}
