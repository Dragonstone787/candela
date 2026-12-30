//! Even live uploads: the radio carries a live frame to a cluster at most every
//! 200 ms, and any upload at most every 150 ms (lian-li-linux's limits, see
//! `radio.rs`). Uploads taken whenever the limits allow come in uneven bursts as
//! frames, other traffic and clusters interleave, which looks worse than a
//! steady low rate. So uploads go out on a fixed grid of slots, and the
//! clusters streaming live frames take turns on it: each gets every n-th slot,
//! the same time apart every time, and the frame it gets is the lighting at that
//! slot's moment (`Cluster::frame_at`), not whichever came last.
//!
//! | streaming clusters | slot every | each cluster        |
//! |--------------------|------------|---------------------|
//! | 1                  | 200 ms     | every 200 ms, 5/s   |
//! | 2                  | 150 ms     | every 300 ms, 3.3/s |
//! | 3                  | 150 ms     | every 450 ms, 2.2/s |
//!
//! Slots nobody streaming needs (and every slot while no cluster streams) carry
//! the rest: loops, uploads sent again, a cluster's first frame.

use super::radio::{FRAME_GAP, UPLOAD_SPACING};
use std::time::{Duration, Instant};

/// Time between two slots while `live` clusters stream: as close as the limits
/// allow, so each of them gets its turn as often as possible.
pub(crate) fn slot_interval(live: usize) -> Duration {
    let n = u32::try_from(live.max(1)).unwrap_or(u32::MAX);
    UPLOAD_SPACING.max(FRAME_GAP / n)
}

/// Time between two live uploads to one of `live` streaming clusters.
pub(crate) fn cluster_interval(live: usize) -> Duration {
    slot_interval(live) * u32::try_from(live.max(1)).unwrap_or(u32::MAX)
}

/// Live uploads a second each of `live` streaming clusters gets.
pub(crate) fn cluster_rate(live: usize) -> f32 {
    1.0 / cluster_interval(live).as_secs_f32()
}

/// The slot grid: slot `k` is at `epoch + k * interval`, and belongs to streaming
/// cluster `k % live` (in the radio's order of them).
#[derive(Clone, Debug)]
pub(crate) struct Slots {
    epoch: Instant,
    interval: Duration,
    live: usize,
    /// The first slot not used or passed yet.
    next: u64,
}

impl Slots {
    /// A grid for `live` streaming clusters whose first slot is at `start`.
    pub fn new(start: Instant, live: usize) -> Self {
        Self {
            epoch: start,
            interval: slot_interval(live),
            live,
            next: 0,
        }
    }

    /// How many clusters it was made for.
    pub fn live(&self) -> usize {
        self.live
    }

    pub fn time(&self, k: u64) -> Instant {
        self.epoch + self.interval * u32::try_from(k).unwrap_or(u32::MAX)
    }

    /// The newest slot that has come by `now` and isn't used yet: its number and
    /// time. Slots passed while the radio was busy are skipped (their owners wait
    /// for their next turn, which keeps the spacing even).
    pub fn due(&self, now: Instant) -> Option<(u64, Instant)> {
        let since = now.checked_duration_since(self.epoch)?;
        let k = (since.as_nanos() / self.interval.as_nanos().max(1)) as u64;
        (k >= self.next).then(|| (k, self.time(k)))
    }

    /// Slot `k` is used (or passed): the next one counts from after it.
    pub fn done(&mut self, k: u64) {
        self.next = self.next.max(k + 1);
    }

    /// When the next unused slot comes.
    pub fn next_time(&self) -> Instant {
        self.time(self.next)
    }

    /// The streaming cluster whose turn slot `k` is (an index into the radio's
    /// list of streaming clusters), if any streams.
    pub fn owner(&self, k: u64) -> Option<usize> {
        (self.live > 0).then(|| (k % self.live as u64) as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every live upload of `live` always-streaming clusters over `seconds`, with
    /// the radio looking in every millisecond: (cluster, time).
    fn run(live: usize, seconds: u64) -> Vec<(usize, Instant)> {
        let t0 = Instant::now();
        let mut slots = Slots::new(t0, live);
        let mut out = Vec::new();
        for ms in 0..seconds * 1000 {
            let now = t0 + Duration::from_millis(ms);
            if let Some((k, at)) = slots.due(now) {
                slots.done(k);
                out.push((slots.owner(k).unwrap(), at));
            }
        }
        out
    }

    #[test]
    fn one_two_or_three_clusters_get_evenly_spaced_turns_within_the_limits() {
        for (live, every_ms, per_second) in [(1usize, 200u64, 5.0f32), (2, 300, 3.333), (3, 450, 2.222)] {
            assert_eq!(cluster_interval(live), Duration::from_millis(every_ms));
            assert!((cluster_rate(live) - per_second).abs() < 0.01, "{live}: {}", cluster_rate(live));
            let uploads = run(live, 6);
            // Any two uploads at least 150 ms apart.
            for w in uploads.windows(2) {
                assert!(w[1].1 - w[0].1 >= UPLOAD_SPACING, "{live} clusters");
            }
            for cluster in 0..live {
                let mine: Vec<Instant> = uploads.iter().filter(|u| u.0 == cluster).map(|u| u.1).collect();
                assert!(mine.len() as f32 >= 6.0 * per_second - 1.0, "{live} clusters, cluster {cluster}: {}", mine.len());
                // Exactly the same time apart, every time, and never under 200 ms.
                assert!(mine.windows(2).all(|w| w[1] - w[0] == Duration::from_millis(every_ms)), "{live} clusters");
                assert!(Duration::from_millis(every_ms) >= FRAME_GAP);
            }
            // The radio's whole budget: 5 a second for one cluster, 6.67 shared.
            let total = uploads.len() as f32 / 6.0;
            assert!(total <= 1000.0 / 150.0 + 0.2, "{total}");
        }
    }

    #[test]
    fn a_busy_radio_skips_slots_instead_of_bunching_them() {
        let t0 = Instant::now();
        let mut slots = Slots::new(t0, 2);
        // Looking in only after 500 ms: one slot (the newest), not four at once.
        let (k, at) = slots.due(t0 + Duration::from_millis(500)).unwrap();
        assert_eq!((k, at), (3, t0 + Duration::from_millis(450)));
        slots.done(k);
        assert!(slots.due(t0 + Duration::from_millis(500)).is_none());
        assert_eq!(slots.next_time(), t0 + Duration::from_millis(600));
        assert_eq!(slots.owner(k), Some(1));
        assert!(Slots::new(t0, 0).owner(5).is_none());
        assert!(slots.due(t0 - Duration::from_millis(1)).is_none());
    }
}
