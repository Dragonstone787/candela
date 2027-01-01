//! When the stream mix's captures rest: after [`REST_AFTER`] without anybody to hear
//! the mix (no program records the microphone or the cable's recording end, the plugin
//! doesn't read the ring, and the Mixer's meters aren't asked for), they are closed,
//! and opened again as soon as somebody is there. While it can't be told whether
//! somebody records, they stay open, as they always were.

use std::time::{Duration, Instant};

/// How long nobody must hear the mix before its captures rest.
pub const REST_AFTER: Duration = Duration::from_secs(30);

/// Whether somebody hears the stream mix now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard {
    Yes,
    No,
    /// It can't be told (Windows' sessions couldn't be read).
    Unknown,
}

impl Heard {
    /// From what the engine sees: the plugin reads the ring, the programs recording
    /// (`None`: they couldn't be listed), the meters asked for.
    pub fn of(ring_read: bool, recorders: Option<&[String]>, meters_asked: bool) -> Heard {
        match recorders {
            _ if ring_read || meters_asked => Heard::Yes,
            Some(list) if !list.is_empty() => Heard::Yes,
            Some(_) => Heard::No,
            None => Heard::Unknown,
        }
    }
}

/// Follows [`Heard`] over time.
#[derive(Debug, Default)]
pub struct Rest {
    nobody_since: Option<Instant>,
    resting: bool,
}

impl Rest {
    /// One look: whether the captures run now.
    pub fn step(&mut self, heard: Heard, now: Instant) -> bool {
        match heard {
            Heard::Yes | Heard::Unknown => {
                self.nobody_since = None;
                self.resting = false;
            }
            Heard::No => {
                let since = *self.nobody_since.get_or_insert(now);
                if now.saturating_duration_since(since) >= REST_AFTER {
                    self.resting = true;
                }
            }
        }
        !self.resting
    }

    /// Whether the captures rest now.
    pub fn resting(&self) -> bool {
        self.resting
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_captures_rest_after_half_a_minute_without_a_listener_and_wake_at_once() {
        let mut r = Rest::default();
        let t = Instant::now();
        assert!(r.step(Heard::No, t));
        assert!(r.step(Heard::No, t + REST_AFTER - Duration::from_millis(1)));
        assert!(!r.step(Heard::No, t + REST_AFTER), "nobody for 30 s: closed");
        assert!(r.resting());
        assert!(r.step(Heard::Yes, t + REST_AFTER + Duration::from_millis(2)), "somebody records: open at once");
        // A listener for a moment starts the half minute again.
        assert!(r.step(Heard::No, t + REST_AFTER * 2));
        assert!(!r.step(Heard::No, t + REST_AFTER * 3));
    }

    #[test]
    fn while_it_cant_be_told_the_captures_stay_open() {
        let mut r = Rest::default();
        let t = Instant::now();
        r.step(Heard::No, t);
        assert!(!r.step(Heard::No, t + REST_AFTER));
        assert!(r.step(Heard::Unknown, t + REST_AFTER * 2));
        assert!(r.step(Heard::Unknown, t + REST_AFTER * 10));
    }

    #[test]
    fn a_reader_a_recorder_or_the_meters_count_as_a_listener() {
        let obs = ["obs64.exe".to_string()];
        assert_eq!(Heard::of(false, Some(&[]), false), Heard::No);
        assert_eq!(Heard::of(true, Some(&[]), false), Heard::Yes, "the plugin reads the ring");
        assert_eq!(Heard::of(false, Some(&obs), false), Heard::Yes, "a program records the cable's end");
        assert_eq!(Heard::of(false, Some(&[]), true), Heard::Yes, "the Mixer's meters are open");
        assert_eq!(Heard::of(false, None, false), Heard::Unknown);
    }
}
