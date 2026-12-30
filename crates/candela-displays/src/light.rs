//! A monitor's own brightness, read and set over its cable ([`Lights`]): the "luminance"
//! control (0x10) of VESA's MCCS, carried by DDC/CI. It is the setting of the monitor's
//! own menu, and the monitor keeps it.
//!
//! What monitors do, as Microsoft's documentation and the notes of the programs that
//! have done this for years say:
//! - A read takes about 40 ms, a write about 50 ms. Some don't answer for seconds, or
//!   never: DDC/CI is off in their menu, or a dock or adapter doesn't carry it. So a call
//!   belongs on a thread nobody waits for.
//! - An answer may be garbled, most of all right after the picture came back: it is asked
//!   for again ([`TRIES`]).
//! - Some fill only the low byte of a value ([`Light::sane`]). Some take a value and have
//!   one next to it, or their own lowest, afterwards.
//! - In HDR, or with "dynamic contrast" on, many ignore it.
//! - Some wake up when they are asked anything: one that sleeps isn't asked regularly.
//!
//! Every call finds the monitor anew: Windows' handles to it end with the next change of
//! the displays. A laptop's own panel has no DDC/CI, and isn't set here.

use std::time::Duration;

/// How often a monitor is asked before it counts as not answering, and the pause between.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const TRIES: u32 = 3;
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const PAUSE: Duration = Duration::from_millis(60);

/// Why a brightness wasn't read or set.
pub const NO_ANSWER: &str = "the monitor doesn't answer";
pub const NONSENSE: &str = "the monitor's answer makes no sense";
pub const MIRRORED: &str = "monitors that show the same picture can't be told apart";

/// A monitor's brightness as it counts it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Light {
    pub now: u32,
    /// Its highest: 100 on most, not on all.
    pub max: u32,
}

impl Light {
    /// `None` for an answer no monitor can mean. One that is too high in its high byte
    /// only counts by the low one.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn sane(now: u32, max: u32) -> Option<Light> {
        let max = if max > 0xff && max & 0xff == 100 { 100 } else { max };
        let now = if now > max { now & 0xff } else { now };
        (max > 0 && now <= max).then_some(Light { now, max })
    }

    pub fn percent(self) -> u32 {
        (self.now * 100 + self.max / 2) / self.max.max(1)
    }

    /// What `percent` is on this monitor.
    pub fn at(self, percent: u32) -> u32 {
        (percent.min(100) * self.max + 50) / 100
    }
}

/// A monitor shown on now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Monitor {
    /// Its lasting id, as in [`crate::Display`].
    pub id: String,
    pub name: String,
    /// HDR is on: many then ignore their brightness.
    pub hdr: bool,
}

/// Reads and sets the monitors' brightness. `read` and `write` may take seconds, or not
/// come back at all; calls for different monitors may run at the same time.
pub trait Lights: Send + Sync {
    /// Whether this can be done here at all.
    fn supported(&self) -> bool {
        true
    }
    /// The monitors shown on now. Quick: it asks Windows, not them.
    fn monitors(&self) -> Vec<Monitor>;
    fn read(&self, id: &str) -> Result<Light, String>;
    /// Sets monitor `id` to `value`, on its own scale ([`Light::at`]). One write.
    fn write(&self, id: &str, value: u32) -> Result<(), String>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_percentage_stays_what_it_was_on_every_scale() {
        for max in [100, 255, 1000] {
            let light = Light { now: 0, max };
            for p in 0..=100 {
                assert_eq!(Light { now: light.at(p), ..light }.percent(), p, "of {max}");
            }
        }
        // A coarse scale has only some of them.
        let coarse = Light { now: 0, max: 10 };
        assert_eq!((coarse.at(55), Light { now: 6, max: 10 }.percent()), (6, 60));
        assert_eq!(coarse.at(500), 10);
    }

    #[test]
    fn an_answer_no_monitor_can_mean_is_none() {
        assert_eq!(Light::sane(60, 100), Some(Light { now: 60, max: 100 }));
        assert_eq!(Light::sane(0xff3c, 100), Some(Light { now: 60, max: 100 }), "the low byte counts");
        assert_eq!(Light::sane(0x3c, 0xff64), Some(Light { now: 60, max: 100 }));
        assert_eq!(Light::sane(300, 1000), Some(Light { now: 300, max: 1000 }));
        assert_eq!((Light::sane(50, 0), Light::sane(0, 0), Light::sane(120, 100)), (None, None, None));
    }
}
