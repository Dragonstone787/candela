//! A channel's levels: the stream and monitor faders, what a program's Windows
//! session level and the capture gain become in the default monitor mode
//! (option A, section 3.7.3 of docs/protocols/windows-audio-mixes.md), and the
//! ramps that move them.
//!
//! Option A: a program keeps playing to the user's output, so what the user hears
//! of it is its Windows session level, which is set to the monitor level m.
//! Process loopback records after that level (3.2.7), so the capture is
//! multiplied by s / m to keep the stream level s its own. Mute and level 0 would
//! silence the capture too, so "stream only" (monitor muted or at 0) is the
//! near-silent session level [`NEAR_SILENT`] with a capture gain up to
//! [`MAX_COMPENSATION`]; that needs float capture (3.2.3). With 16-bit capture
//! the session level never goes below [`PCM16_FLOOR`] (see there).

use serde::{Deserialize, Serialize};

/// The session level for "stream only": −60 dB, near silent but not muted
/// (section 8.4).
pub const NEAR_SILENT: f32 = 0.001;
/// The largest capture gain the compensation uses: 1 / [`NEAR_SILENT`].
pub const MAX_COMPENSATION: f32 = 1000.0;
/// With 16-bit capture (when Windows refuses float, 3.2.3) the session level
/// stays at least this (−20 dB), so the compensation lifts the capture's noise
/// floor by 20 dB at most. The description only says "no near-silent levels" for
/// 16-bit capture; this floor is my choice (section 14).
pub const PCM16_FLOOR: f32 = 0.1;
/// A stream level change takes this long (7.3).
pub const STREAM_RAMP_MS: u32 = 20;
/// A compensation that goes up after a session level change takes this long,
/// once its wait is over (3.7.3).
pub const SESSION_RAMP_MS: u32 = 50;
/// After a session level change the capture keeps the old level for a while
/// (3.7.3: "a varying delay"), and a channel's FIFO adds its 20 ms. A
/// compensation that goes down does so over this long, at once: before the
/// louder capture can arrive.
pub const COMPENSATION_FALL_MS: u32 = 5;
/// A compensation that goes up waits this long first: until the quieter
/// capture has arrived for sure. The stream is quieter for that long, which is
/// the small bump the description accepts; the other way round would be a
/// burst at full scale. My choice: several times the delays the description
/// names (30 to 50 ms of capture delay, a 20 ms FIFO).
pub const COMPENSATION_HOLD_MS: u32 = 200;
/// Session levels closer than this count as the same (what Windows hands back is
/// the float it was given, but a little slack costs nothing).
pub const SAME_LEVEL: f32 = 0.0005;

/// One fader: a level 0..1 and a mute.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fader {
    pub level: f32,
    pub muted: bool,
}

impl Default for Fader {
    fn default() -> Self {
        Fader { level: 1.0, muted: false }
    }
}

impl Fader {
    pub fn new(level: f32, muted: bool) -> Fader {
        Fader { level: clean(level), muted }
    }

    /// The level in use: 0 when muted, else the level within 0..1 (anything that
    /// isn't a number counts as 0).
    pub fn gain(self) -> f32 {
        if self.muted { 0.0 } else { clean(self.level) }
    }

    /// The same fader with its level made valid.
    pub fn tidy(self) -> Fader {
        Fader::new(self.level, self.muted)
    }
}

/// `level` within 0..1; not a number counts as 0.
pub fn clean(level: f32) -> f32 {
    if level.is_nan() { 0.0 } else { level.clamp(0.0, 1.0) }
}

/// How a program's sound is captured, which decides how low its session level
/// may go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capture {
    /// 32-bit float: the session level may go down to [`NEAR_SILENT`].
    Float,
    /// 16-bit PCM: not below [`PCM16_FLOOR`].
    Pcm16,
}

impl Capture {
    /// The lowest session level this capture can be compensated from.
    pub fn floor(self) -> f32 {
        match self {
            Capture::Float => NEAR_SILENT,
            Capture::Pcm16 => PCM16_FLOOR,
        }
    }
}

/// The session level that gives monitor fader `monitor`: its level, but never
/// below what `capture` can be compensated from, so muting the monitor (or
/// taking it to 0) gives the near-silent level rather than silence.
pub fn session_level(monitor: Fader, capture: Capture) -> f32 {
    monitor.gain().max(capture.floor())
}

/// The gain on a program's capture that makes its stream level `stream` while its
/// session level is `session`: s / m, at most [`MAX_COMPENSATION`]. A session
/// level of 0 (muted by the user in Windows) leaves nothing to compensate: the
/// capture is silent whatever the gain, so the gain is just the stream level.
pub fn capture_gain(stream: Fader, session: f32) -> f32 {
    let s = stream.gain();
    let m = clean(session);
    if s == 0.0 {
        0.0
    } else if m <= 0.0 {
        s
    } else {
        (s / m).min(MAX_COMPENSATION)
    }
}

/// The monitor level a session level the user set in Windows' Volume Mixer
/// stands for (Candela takes it as the new monitor level, 3.7.3): the level
/// itself, or "muted" at the near-silent level and below.
pub fn monitor_from_session(level: f32, muted: bool) -> Fader {
    let level = clean(level);
    if muted || level <= NEAR_SILENT + SAME_LEVEL {
        Fader { level: 0.0, muted: true }
    } else {
        Fader { level, muted: false }
    }
}

/// Frames in `ms` milliseconds at `rate`, at least 1.
pub fn ramp_frames(ms: u32, rate: u32) -> u32 {
    (u64::from(ms) * u64::from(rate) / 1000).clamp(1, u64::from(u32::MAX)) as u32
}

/// A gain that moves to its target in a straight line over a set number of
/// frames.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ramp {
    now: f32,
    target: f32,
    step: f32,
    left: u32,
    length: u32,
}

impl Ramp {
    /// A gain at `gain` that takes `length` frames to move.
    pub fn new(gain: f32, length: u32) -> Ramp {
        Ramp { now: gain, target: gain, step: 0.0, left: 0, length: length.max(1) }
    }

    /// Starts moving to `target` (from where it is now).
    pub fn set(&mut self, target: f32) {
        if target == self.target {
            return;
        }
        self.target = target;
        self.left = self.length;
        self.step = (target - self.now) / self.length as f32;
    }

    /// Jumps to `gain` at once.
    pub fn jump(&mut self, gain: f32) {
        *self = Ramp::new(gain, self.length);
    }

    /// The gain for the next frame.
    pub fn advance(&mut self) -> f32 {
        if self.left > 0 {
            self.left -= 1;
            self.now = if self.left == 0 { self.target } else { self.now + self.step };
        }
        self.now
    }

    pub fn now(&self) -> f32 {
        self.now
    }

    pub fn target(&self) -> f32 {
        self.target
    }

    /// It has reached its target.
    pub fn settled(&self) -> bool {
        self.left == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn faders_mute_and_clamp() {
        assert_eq!(Fader::new(0.5, false).gain(), 0.5);
        assert_eq!(Fader::new(0.5, true).gain(), 0.0);
        assert_eq!(Fader::new(1.7, false).gain(), 1.0);
        assert_eq!(Fader::new(-0.2, false).gain(), 0.0);
        assert_eq!(Fader { level: f32::NAN, muted: false }.gain(), 0.0);
        assert_eq!(Fader::default(), Fader { level: 1.0, muted: false });
    }

    #[test]
    fn the_session_level_is_the_monitor_level_but_never_silent() {
        let float = Capture::Float;
        assert_eq!(session_level(Fader::new(0.6, false), float), 0.6);
        // "Stream only": muted or at 0 gives the near-silent level, not mute.
        assert_eq!(session_level(Fader::new(0.6, true), float), NEAR_SILENT);
        assert_eq!(session_level(Fader::new(0.0, false), float), NEAR_SILENT);
        // 16-bit capture can't be lifted from −60 dB.
        assert_eq!(session_level(Fader::new(0.6, true), Capture::Pcm16), PCM16_FLOOR);
        assert_eq!(session_level(Fader::new(0.05, false), Capture::Pcm16), PCM16_FLOOR);
        assert_eq!(session_level(Fader::new(0.5, false), Capture::Pcm16), 0.5);
    }

    #[test]
    fn the_capture_gain_keeps_the_stream_level_its_own() {
        // Heard at half, streamed at full: the capture is doubled.
        let g = capture_gain(Fader::new(1.0, false), 0.5);
        assert!((g - 2.0).abs() < 1e-6);
        // Heard at full, streamed at a quarter.
        assert!((capture_gain(Fader::new(0.25, false), 1.0) - 0.25).abs() < 1e-6);
        // Stream only: the near-silent session is lifted back by 1000.
        let session = session_level(Fader::new(0.8, true), Capture::Float);
        let g = capture_gain(Fader::new(1.0, false), session);
        assert!((g - MAX_COMPENSATION).abs() < 1e-3);
        assert!((g * session - 1.0).abs() < 1e-6, "what reaches the stream is the stream level");
        // Monitor only: the stream fader at 0 or muted.
        assert_eq!(capture_gain(Fader::new(0.0, false), 0.7), 0.0);
        assert_eq!(capture_gain(Fader::new(0.9, true), 0.7), 0.0);
        // Never more than the cap, whatever the session reports.
        assert_eq!(capture_gain(Fader::new(1.0, false), 0.000_01), MAX_COMPENSATION);
        // A session the user muted to 0 in Windows: nothing to lift.
        assert_eq!(capture_gain(Fader::new(0.5, false), 0.0), 0.5);
        // Every combination: stream level = session × gain while the gain isn't capped.
        for s in [0.1f32, 0.5, 1.0] {
            for m in [0.001f32, 0.01, 0.3, 1.0] {
                let g = capture_gain(Fader::new(s, false), m);
                assert!((g * m - s).abs() < 1e-5, "s {s} m {m} g {g}");
            }
        }
    }

    #[test]
    fn a_volume_mixer_level_becomes_the_monitor_level() {
        assert_eq!(monitor_from_session(0.4, false), Fader { level: 0.4, muted: false });
        assert_eq!(monitor_from_session(NEAR_SILENT, false), Fader { level: 0.0, muted: true });
        assert_eq!(monitor_from_session(0.4, true), Fader { level: 0.0, muted: true });
    }

    #[test]
    fn ramps_move_in_a_straight_line_and_land_exactly() {
        let mut r = Ramp::new(0.0, 4);
        r.set(1.0);
        let steps: Vec<f32> = (0..6).map(|_| r.advance()).collect();
        assert_eq!(steps, [0.25, 0.5, 0.75, 1.0, 1.0, 1.0]);
        assert!(r.settled());
        // A new target mid-way starts from where it is.
        r.set(0.0);
        r.advance();
        r.advance();
        r.set(1.0);
        assert!((r.advance() - 0.625).abs() < 1e-6);
        r.jump(0.3);
        assert_eq!((r.now(), r.advance(), r.settled()), (0.3, 0.3, true));
        assert_eq!(ramp_frames(20, 48_000), 960);
        assert_eq!(ramp_frames(0, 48_000), 1);
    }
}
