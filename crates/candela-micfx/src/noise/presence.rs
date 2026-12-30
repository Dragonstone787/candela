//! Whether the frames a noise remover works on have a voice, and the limit that
//! gives each frame: the reduction's while someone speaks, deeper by the
//! pauses' while nobody does.

/// How long a voice is taken to go on after the last frame that had it, in
/// frames: the pauses' deeper removal waits this long ...
const VOICE_HOLD_FRAMES: u32 = 20;
/// ... and then comes in over this many frames.
const VOICE_FALL_FRAMES: f32 = 15.;
/// A voice is held only after this many frames of it in a row: a click (a key,
/// a mouse button), which a remover may keep a frame or two of, isn't, and the
/// pause comes back after it over [`CLICK_FALL_FRAMES`].
const VOICE_RUN_FRAMES: u32 = 3;
const CLICK_FALL_FRAMES: f32 = 3.;
/// A frame of which a remover keeps this much (dB of its energy) or more has a
/// voice; one of which it keeps [`NO_VOICE_DB`] or less has none.
const VOICE_DB: f32 = -6.;
const NO_VOICE_DB: f32 = -18.;

/// Whether the frames have a voice, from how much of each a remover kept: the
/// attenuation limit for each frame, the reduction's while someone speaks and
/// deeper by the pauses' while nobody does.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Presence {
    /// 1 while there is a voice (or one is held), 0 in a pause.
    voice: f32,
    /// The last frame's own judgement, unheld.
    now: f32,
    hold: u32,
    /// Frames in a row judged a voice.
    run: u32,
    /// How fast it falls now: slowly after a voice, quickly after a click.
    fall: f32,
}

impl Default for Presence {
    fn default() -> Self {
        // Starts as a voice, so the first words are never cut.
        Presence { voice: 1., now: 1., hold: VOICE_HOLD_FRAMES, run: VOICE_RUN_FRAMES, fall: 1. / VOICE_FALL_FRAMES }
    }
}

impl Presence {
    /// The limit (a gain) for a frame of which the remover kept `kept` (its
    /// energy out over its energy in), with the limit `lim` while there is a
    /// voice and `pause` more (a gain) while there isn't.
    pub(crate) fn limit(&mut self, kept: f32, lim: f32, pause: f32) -> f32 {
        let db = 10. * (kept.max(0.) + 1e-12).log10();
        let target = ((db - NO_VOICE_DB) / (VOICE_DB - NO_VOICE_DB)).clamp(0., 1.);
        self.now = target;
        self.run = if target >= 0.5 { self.run.saturating_add(1) } else { 0 };
        if self.run >= VOICE_RUN_FRAMES {
            self.hold = VOICE_HOLD_FRAMES;
            self.fall = 1. / VOICE_FALL_FRAMES;
        } else if self.run == 1 && self.hold == 0 {
            // Perhaps a click: it falls back quickly unless more frames follow.
            self.fall = 1. / CLICK_FALL_FRAMES;
        }
        if target >= self.voice {
            self.voice = target;
        } else if self.hold > 0 {
            self.hold -= 1;
        } else {
            self.voice = (self.voice - self.fall).max(target);
        }
        if pause >= 1. || self.voice >= 1. { lim } else { lim * pause.max(0.).powf(1. - self.voice) }
    }

    /// Whether the last frame had a voice by itself (0 to 1), unheld: what the
    /// automatic level listens to.
    pub(crate) fn now(&self) -> f32 {
        self.now
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIM: f32 = 0.1;
    const PAUSE: f32 = 0.01;

    /// The limits for frames of which the remover keeps `kept`, one after another.
    fn limits(p: &mut Presence, kept: &[f32]) -> Vec<f32> {
        kept.iter().map(|&k| p.limit(k, LIM, PAUSE)).collect()
    }

    #[test]
    fn a_voice_keeps_the_reduction_and_a_pause_goes_deeper_after_a_hold() {
        let mut p = Presence::default();
        // A voice: the remover keeps nearly all of each frame.
        assert!(limits(&mut p, &[0.9; 30]).iter().all(|&l| l == LIM));
        // Then nothing kept: held for 200 ms, then down to the pause's over 150 ms.
        let after = limits(&mut p, &[0.001; 60]);
        assert!(after[..VOICE_HOLD_FRAMES as usize].iter().all(|&l| l == LIM));
        assert!(after.windows(2).all(|w| w[1] <= w[0]));
        let deep = LIM * PAUSE;
        assert!((after[40] - deep).abs() < 1e-6, "{after:?}");
        // A word again: at once, in the same frame.
        assert_eq!(p.limit(0.9, LIM, PAUSE), LIM);
        // No pauses' removal asked: the reduction throughout.
        let mut p = Presence::default();
        assert!(kept_then(&mut p, 0.001, 60, 1.).iter().all(|&l| l == LIM));
    }

    fn kept_then(p: &mut Presence, kept: f32, n: usize, pause: f32) -> Vec<f32> {
        (0..n).map(|_| p.limit(kept, LIM, pause)).collect()
    }

    #[test]
    fn a_click_isnt_held_like_a_voice() {
        let mut p = Presence::default();
        limits(&mut p, &[0.001; 60]);
        assert!((p.limit(0.001, LIM, PAUSE) - LIM * PAUSE).abs() < 1e-6);
        // Two frames the remover kept (a key's click), then nothing again: back
        // to the pause's within a few frames, not after 350 ms.
        let l = limits(&mut p, &[0.9, 0.9, 0.001, 0.001, 0.001, 0.001, 0.001]);
        assert_eq!((l[0], l[1]), (LIM, LIM));
        assert!((l[5] - LIM * PAUSE).abs() < 1e-6, "{l:?}");
        // Halfway frames are halfway, in dB.
        let mut p = Presence::default();
        limits(&mut p, &[0.001; 60]);
        let half = p.limit(10f32.powf(-1.2), LIM, PAUSE);
        assert!((half - LIM * PAUSE.sqrt()).abs() < 1e-4, "{half}");
        assert!((p.now() - 0.5).abs() < 1e-3);
    }
}
