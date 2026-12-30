//! Commands to Lian Li controllers that may keep what they are told.
//!
//! Speeds: the Galahad II Trinity keeps its commanded pump and fan duties across a
//! full power cut and has no thermal failsafe of its own (FanControl.LianLi, on
//! hardware); whether the UNI FAN TL controller does is not known, so it is treated
//! the same way. Writing such a command every second could wear the memory that
//! keeps it, so a channel's command goes out only when it changes, and small changes
//! are thinned out: the rules Candela's Galahad II LCD pump and fans follow
//! (`candela-lcd`, `lianli_aio_fans`). Safety never waits: a first command, a
//! hand-back, full speed or a large rise go out at once, and a release first writes
//! what the channel was last told (its exit setting) if the controller doesn't have
//! it yet.
//!
//! Colours: nobody knows whether these controllers write each light command to
//! their flash memory either, so a colour goes out only when it visibly changes
//! ([`visibly_different`], the Galahad II LCD's rule), and the service sends these
//! devices at most one frame a second.

use std::time::{Duration, Instant};

use candela_core::Rgb;

/// Whether `a` and `b` look different: one is off and the other isn't, or a channel
/// differs by more than 3 steps and 6 %.
pub(crate) fn visibly_different(a: Rgb, b: Rgb) -> bool {
    if (a == Rgb::BLACK) != (b == Rgb::BLACK) {
        return true;
    }
    [(a.r, b.r), (a.g, b.g), (a.b, b.b)].iter().any(|&(x, y)| {
        let d = x.abs_diff(y);
        d > 3 && f32::from(d) > 0.06 * f32::from(x.max(y))
    })
}

/// The mean colour of `leds` (black for none).
pub(crate) fn average(leds: &[Rgb]) -> Rgb {
    if leds.is_empty() {
        return Rgb::BLACK;
    }
    let n = leds.len() as u32;
    let sum = leds.iter().fold([0u32; 3], |s, c| {
        [
            s[0] + u32::from(c.r),
            s[1] + u32::from(c.g),
            s[2] + u32::from(c.b),
        ]
    });
    Rgb::new((sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8)
}

/// A duty this close (percent points) to the one written is not written.
pub(crate) const DEADBAND: u8 = 2;
/// The shortest time between two writes to a channel, unless safety says otherwise.
pub(crate) const MIN_INTERVAL: Duration = Duration::from_secs(3);
/// A rise of this many percent points (or more) goes out at once.
pub(crate) const LARGE_RISE: u8 = 10;

/// What a channel is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    /// The controller runs this duty (percent) itself.
    Duty(u8),
    /// Back to the motherboard's signal.
    Hardware,
}

/// One channel's wish and what its controller was last sent.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Kept {
    /// What Candela wants, while it manages the channel.
    pub want: Option<Command>,
    /// The command last written, and when.
    written: Option<(Command, Instant)>,
}

impl Kept {
    /// The command to write now, if any: the wish when it is new or changed by
    /// enough, and not too soon after the last write (see the module docs).
    pub fn due(&self, now: Instant) -> Option<Command> {
        let want = self.want?;
        let Some((have, at)) = self.written else {
            return Some(want);
        };
        match (have, want) {
            _ if have == want => None,
            (Command::Duty(h), Command::Duty(w)) => {
                if w == 100 || w >= h.saturating_add(LARGE_RISE) {
                    Some(want)
                } else if w.abs_diff(h) < DEADBAND {
                    None
                } else {
                    (now.saturating_duration_since(at) >= MIN_INTERVAL).then_some(want)
                }
            }
            // To or from the motherboard: at once.
            _ => Some(want),
        }
    }

    /// The command to write before the channel is released: the wish, unless the
    /// controller has it already, however small or soon the change.
    pub fn settle(&self) -> Option<Command> {
        let want = self.want?;
        (self.written.map(|w| w.0) != Some(want)).then_some(want)
    }

    /// What the controller runs isn't known: a command is on its way, and one that
    /// arrived can still report an error. So unless it is noted ([`Self::wrote`]) the
    /// wish goes out again, even if it is what was written before. Returns the last
    /// command written until now, if any.
    pub fn forget(&mut self) -> Option<Command> {
        self.written.take().map(|w| w.0)
    }

    /// Notes that `cmd` was written at `now`.
    pub fn wrote(&mut self, cmd: Command, now: Instant) {
        self.written = Some((cmd, now));
    }

    /// The last command written, if any.
    pub fn written(&self) -> Option<Command> {
        self.written.map(|w| w.0)
    }

    /// Candela stops managing the channel: no more writes for it. Something else may
    /// change it from now on, so the next wish goes out whatever was written before.
    pub fn release(&mut self) {
        self.want = None;
        self.written = None;
    }

    /// Whether Candela manages the channel.
    pub fn managed(&self) -> bool {
        self.want.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_and_quick_changes_wait_and_safety_does_not() {
        let t0 = Instant::now();
        let mut k = Kept::default();
        assert_eq!(k.due(t0), None, "nothing until a wish");
        k.want = Some(Command::Duty(40));
        assert_eq!(
            k.due(t0),
            Some(Command::Duty(40)),
            "the first goes out at once"
        );
        k.wrote(Command::Duty(40), t0);
        assert_eq!(k.due(t0), None, "unchanged");
        k.want = Some(Command::Duty(41));
        assert_eq!(
            k.due(t0 + Duration::from_secs(60)),
            None,
            "within the deadband"
        );
        k.want = Some(Command::Duty(45));
        assert_eq!(k.due(t0 + Duration::from_secs(1)), None, "too soon");
        assert_eq!(
            k.due(t0 + MIN_INTERVAL),
            Some(Command::Duty(45)),
            "then it goes"
        );
        k.want = Some(Command::Duty(30));
        assert_eq!(k.due(t0 + Duration::from_secs(1)), None, "a fall waits too");
        k.want = Some(Command::Duty(50));
        assert_eq!(
            k.due(t0),
            Some(Command::Duty(50)),
            "a large rise doesn't wait"
        );
        k.want = Some(Command::Duty(100));
        assert_eq!(k.due(t0), Some(Command::Duty(100)), "nor does full speed");
        k.want = Some(Command::Hardware);
        assert_eq!(k.due(t0), Some(Command::Hardware), "nor a hand-back");
        k.wrote(Command::Hardware, t0);
        k.want = Some(Command::Duty(30));
        assert_eq!(
            k.due(t0),
            Some(Command::Duty(30)),
            "nor taking it over again"
        );
    }

    #[test]
    fn after_a_failed_write_the_old_command_goes_out_again_too() {
        let t0 = Instant::now();
        let mut k = Kept {
            want: Some(Command::Duty(80)),
            written: None,
        };
        k.wrote(Command::Duty(80), t0);
        // Full speed is on its way and reports an error; then 80 % is wanted again.
        assert_eq!(k.forget(), Some(Command::Duty(80)));
        k.want = Some(Command::Duty(80));
        assert_eq!(k.written(), None);
        assert_eq!(k.due(t0), Some(Command::Duty(80)));
        assert_eq!(k.settle(), Some(Command::Duty(80)));
        k.wrote(Command::Duty(80), t0);
        assert_eq!(k.due(t0), None);
    }

    #[test]
    fn a_release_first_writes_what_was_held_back() {
        let t0 = Instant::now();
        let mut k = Kept {
            want: Some(Command::Duty(40)),
            written: None,
        };
        k.wrote(Command::Duty(40), t0);
        k.want = Some(Command::Duty(41));
        assert_eq!(k.due(t0), None);
        assert_eq!(
            k.settle(),
            Some(Command::Duty(41)),
            "the exit setting is never lost"
        );
        k.wrote(Command::Duty(41), t0);
        assert_eq!(k.settle(), None, "nothing when the controller has it");
        k.release();
        assert!(!k.managed() && k.due(t0).is_none() && k.settle().is_none());
        // Managed again at the same duty: written again, as it may have changed.
        k.want = Some(Command::Duty(41));
        assert_eq!(k.due(t0), Some(Command::Duty(41)));
    }

    #[test]
    fn only_visible_colour_changes_count() {
        let c = Rgb::new(200, 100, 0);
        assert!(!visibly_different(c, Rgb::new(203, 98, 3)), "a few steps");
        assert!(
            !visibly_different(c, Rgb::new(210, 100, 0)),
            "under 6 % of 210"
        );
        assert!(visibly_different(c, Rgb::new(220, 100, 0)));
        assert!(
            visibly_different(Rgb::BLACK, Rgb::new(1, 0, 0)),
            "off and on"
        );
        assert_eq!(
            average(&[Rgb::new(255, 0, 10), Rgb::new(1, 0, 20)]),
            Rgb::new(128, 0, 15)
        );
        assert_eq!(average(&[]), Rgb::BLACK);
    }
}
