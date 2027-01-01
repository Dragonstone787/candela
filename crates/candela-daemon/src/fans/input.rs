//! Plausibility checks on the temperatures the curves follow, so one bad reading
//! can't slow the fans down (or race them up) for a moment:
//!
//! - **Out of range**: a temperature at or below [`MIN_C`] or above [`MAX_C`] is
//!   no reading (a sensor that reads 0 °C before it is ready, 255 when it is
//!   unplugged; the readers of board chips drop the 127 °C of an input without a
//!   probe themselves). It is left out, like a sensor that is gone: with no other value
//!   the channel falls back after a few seconds.
//! - **Sudden jumps**: a temperature more than [`JUMP_C`] away from the last value
//!   used is only believed once the sensor has stayed away that far for
//!   [`CONFIRM`]; meanwhile the last value is used. A single bad sample is ignored;
//!   a real change (a game starting) reaches the curve [`CONFIRM`] later, about as
//!   long as the curve's response ramp takes anyway.
//!
//! Loads, power and other signals that aren't temperatures pass unchanged: they
//! may jump from 0 to 100 % at once. Pure logic, on a time the caller passes.

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// At or below this a temperature is no reading, °C.
pub const MIN_C: f64 = 0.0;
/// Above this a temperature is no reading, °C (no PC part runs this hot).
pub const MAX_C: f64 = 150.0;
/// A change larger than this in one step is a jump, °C.
pub const JUMP_C: f64 = 20.0;
/// How long a jump must hold before it is believed.
pub const CONFIRM: Duration = Duration::from_secs(2);
/// A sensor with no value used for this long starts afresh: its next value is
/// believed at once.
const FORGET: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy)]
struct Track {
    /// The last value believed, and when.
    value: f64,
    at: Instant,
    /// Since when the sensor has read far from `value`.
    away_since: Option<Instant>,
}

/// Whether a part of the PC can have this temperature.
pub fn plausible(c: f64) -> bool {
    c > MIN_C && c <= MAX_C
}

/// The temperatures the curves follow, checked; one per signal name.
#[derive(Debug, Default)]
pub struct Inputs {
    tracks: HashMap<String, Track>,
}

impl Inputs {
    /// The value to use for signal `name` now, given its fresh reading `raw` (if
    /// any). `temperature`: the signal is a temperature, so it is checked.
    pub fn take(
        &mut self,
        name: &str,
        raw: Option<f64>,
        temperature: bool,
        now: Instant,
    ) -> Option<f64> {
        let v = raw.filter(|v| v.is_finite())?;
        if !temperature {
            return Some(v);
        }
        if !plausible(v) {
            return None;
        }
        let track = self
            .tracks
            .get_mut(name)
            .filter(|t| now.saturating_duration_since(t.at) < FORGET);
        let Some(t) = track else {
            self.tracks.insert(
                name.to_string(),
                Track {
                    value: v,
                    at: now,
                    away_since: None,
                },
            );
            return Some(v);
        };
        if (v - t.value).abs() <= JUMP_C {
            *t = Track {
                value: v,
                at: now,
                away_since: None,
            };
            return Some(v);
        }
        let since = *t.away_since.get_or_insert(now);
        if now.saturating_duration_since(since) >= CONFIRM {
            tracing::debug!(
                "fan curve input {name:?}: {:.1} °C after a jump from {:.1} °C",
                v,
                t.value
            );
            *t = Track {
                value: v,
                at: now,
                away_since: None,
            };
            return Some(v);
        }
        // Held: the value used before, still counted as in use.
        t.at = now;
        Some(t.value)
    }

    /// Forgets signals no curve follows any more.
    pub fn retain(&mut self, used: &dyn Fn(&str) -> bool) {
        self.tracks.retain(|name, _| used(name));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readings_out_of_range_are_left_out() {
        let mut i = Inputs::default();
        let now = Instant::now();
        for bad in [0.0, -5.0, 150.5, 255.0, f64::NAN, f64::INFINITY] {
            assert_eq!(i.take("cpu.temp", Some(bad), true, now), None, "{bad}");
        }
        assert_eq!(i.take("cpu.temp", Some(45.0), true, now), Some(45.0));
        // Not a temperature: anything finite passes.
        assert_eq!(i.take("cpu.load", Some(0.0), false, now), Some(0.0));
        assert_eq!(i.take("cpu.load", Some(f64::NAN), false, now), None);
        assert_eq!(i.take("cpu.temp", None, true, now), None);
    }

    #[test]
    fn a_single_jump_is_ignored_and_a_lasting_one_believed() {
        let mut i = Inputs::default();
        let t0 = Instant::now();
        let at = |s: f64| t0 + Duration::from_secs_f64(s);
        assert_eq!(i.take("cpu.temp", Some(50.0), true, at(0.0)), Some(50.0));
        // Ordinary moves pass at once, even quick ones.
        assert_eq!(i.take("cpu.temp", Some(68.0), true, at(1.0)), Some(68.0));
        // One bad sample (read on two ticks): the last value is used.
        assert_eq!(i.take("cpu.temp", Some(5.0), true, at(2.0)), Some(68.0));
        assert_eq!(i.take("cpu.temp", Some(5.0), true, at(3.0)), Some(68.0));
        assert_eq!(i.take("cpu.temp", Some(67.0), true, at(4.0)), Some(67.0));
        // A real jump that holds: believed after CONFIRM.
        assert_eq!(i.take("cpu.temp", Some(95.0), true, at(5.0)), Some(67.0));
        assert_eq!(i.take("cpu.temp", Some(96.0), true, at(6.0)), Some(67.0));
        assert_eq!(i.take("cpu.temp", Some(96.0), true, at(7.0)), Some(96.0));
        assert_eq!(i.take("cpu.temp", Some(94.0), true, at(8.0)), Some(94.0));
    }

    #[test]
    fn a_sensor_back_after_a_long_gap_is_believed_at_once() {
        let mut i = Inputs::default();
        let t0 = Instant::now();
        assert_eq!(i.take("gpu.temp", Some(40.0), true, t0), Some(40.0));
        let later = t0 + FORGET;
        assert_eq!(i.take("gpu.temp", Some(80.0), true, later), Some(80.0));
        i.retain(&|_| false);
        assert!(i.tracks.is_empty());
    }
}
