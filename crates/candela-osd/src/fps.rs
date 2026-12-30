//! Each process's frame rate from the moments it presented frames, as the ETW
//! session reports them (see [`crate::etw`]).
//!
//! A present can show up as up to three kinds of events, so each kind is counted
//! on its own and only one is used, never their sum:
//!
//! 1. [`Stream::Runtime`]: the graphics runtime's own present call (DXGI for
//!    Direct3D 10-12 and DXGI-based Vulkan or OpenGL, Direct3D 9). One per frame
//!    the app presents: what PresentMon and RTSS count. Used whenever there is
//!    one.
//! 2. [`Stream::History`] and [`Stream::Flip`]: the kernel receiving a present
//!    for composition, or programming a flip. Apps that present without DXGI or
//!    Direct3D 9 (native Vulkan and OpenGL) only show up here, through one of
//!    them; the one with more frames is used.
//!
//! The rate is the frames over the last second of events: `(frames - 1) / time
//! from the first to the last`. Events arrive in batches, up to a second late,
//! so the second ends at the newest event rather than now; a process with no
//! frame for [`STALE`] seconds has stopped presenting.

use std::collections::{HashMap, VecDeque};

/// The kind of event that announced a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stream {
    Runtime = 0,
    History = 1,
    Flip = 2,
}

/// Frame rate and frame time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameStats {
    pub fps: f32,
    pub frame_time_ms: f32,
}

impl FrameStats {
    /// From a frame rate; `None` unless it is a positive number.
    pub fn from_fps(fps: f64) -> Option<Self> {
        (fps.is_finite() && fps > 0.0).then(|| Self {
            fps: fps as f32,
            frame_time_ms: (1000.0 / fps) as f32,
        })
    }
}

/// The frame rate is measured over this many seconds.
const WINDOW: f64 = 1.0;
/// Seconds of timestamps kept per stream: [`crate::frametimes`] takes frames
/// [`crate::frametimes::SETTLE`] after they happened, a poll or two later.
const KEEP: f64 = 3.0;
/// A stream without a frame for this many seconds has stopped.
pub const STALE: f64 = 2.5;
/// A process without any frame for this many seconds is forgotten.
const FORGET: f64 = 10.0;
/// Most timestamps kept per stream, whatever the frame rate.
const MAX_FRAMES: usize = 4096;

/// Present times of every process that presents, in clock ticks.
pub struct PresentTracker {
    /// Ticks per second of the clock the timestamps come from.
    freq: f64,
    procs: HashMap<u32, Proc>,
}

#[derive(Default)]
struct Proc {
    streams: [VecDeque<u64>; 3],
}

/// The frames of the last second of a stream: how many, the first and the last.
pub(crate) fn last_second(q: &VecDeque<u64>, window: u64) -> Option<(usize, u64, u64)> {
    let last = *q.back()?;
    let n = q.iter().rev().take_while(|&&t| last - t <= window).count();
    Some((n, q[q.len() - n], last))
}

impl PresentTracker {
    /// For timestamps from a clock with `ticks_per_second`.
    pub fn new(ticks_per_second: u64) -> Self {
        Self {
            freq: ticks_per_second.max(1) as f64,
            procs: HashMap::new(),
        }
    }

    fn ticks(&self, seconds: f64) -> u64 {
        (seconds * self.freq) as u64
    }

    /// Notes a frame of process `pid` at `at`.
    pub fn record(&mut self, pid: u32, stream: Stream, at: u64) {
        let keep = self.ticks(KEEP);
        let q = &mut self.procs.entry(pid).or_default().streams[stream as usize];
        match q.back() {
            // Events from different processors can arrive a little out of order.
            Some(&last) if at < last => {
                let i = q.partition_point(|&t| t <= at);
                q.insert(i, at);
            }
            _ => q.push_back(at),
        }
        let newest = q.back().copied().unwrap_or(at);
        while q.front().is_some_and(|&t| newest - t > keep) || q.len() > MAX_FRAMES {
            q.pop_front();
        }
    }

    /// Process `pid`'s frame rate at `now` (the same clock), or `None` when it
    /// hasn't presented two frames lately.
    pub fn stats(&self, pid: u32, now: u64) -> Option<FrameStats> {
        let p = self.procs.get(&pid)?;
        let stale = self.ticks(STALE);
        let window = self.ticks(WINDOW);
        let fresh = |q: &VecDeque<u64>| q.back().is_some_and(|&t| now.saturating_sub(t) <= stale);
        let [runtime, history, flip] = &p.streams;
        let q = if fresh(runtime) {
            runtime
        } else {
            [history, flip]
                .into_iter()
                .filter(|q| fresh(q))
                .max_by_key(|q| last_second(q, window).map_or(0, |(n, ..)| n))?
        };
        let (n, first, last) = match last_second(q, window)? {
            // Under one frame a second: the last two frames (both kept).
            (1, ..) if q.len() >= 2 => (2, q[q.len() - 2], q[q.len() - 1]),
            other => other,
        };
        if n < 2 || last <= first {
            return None;
        }
        FrameStats::from_fps((n - 1) as f64 * self.freq / (last - first) as f64)
    }

    /// Process `pid`'s present times in `stream`, oldest first.
    pub fn timestamps(&self, pid: u32, stream: Stream) -> Option<&VecDeque<u64>> {
        self.procs.get(&pid).map(|p| &p.streams[stream as usize])
    }

    /// Forgets processes that have presented nothing for a while.
    pub fn prune(&mut self, now: u64) {
        let forget = self.ticks(FORGET);
        self.procs.retain(|_, p| {
            p.streams
                .iter()
                .filter_map(|q| q.back())
                .any(|&t| now.saturating_sub(t) <= forget)
        });
    }

    /// How many processes are tracked.
    pub fn processes(&self) -> usize {
        self.procs.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 10 MHz clock, as QueryPerformanceCounter has on current Windows.
    const HZ: u64 = 10_000_000;

    /// Frames at `fps` from `start` seconds for `seconds`.
    fn frames(fps: f64, start: f64, seconds: f64) -> Vec<u64> {
        let n = (fps * seconds) as u64;
        (0..n)
            .map(|i| ((start + i as f64 / fps) * HZ as f64) as u64)
            .collect()
    }

    fn feed(t: &mut PresentTracker, pid: u32, stream: Stream, times: &[u64]) {
        for &at in times {
            t.record(pid, stream, at);
        }
    }

    fn at(seconds: f64) -> u64 {
        (seconds * HZ as f64) as u64
    }

    #[test]
    fn a_steady_frame_rate() {
        let mut t = PresentTracker::new(HZ);
        let times = frames(144.0, 10.0, 3.0);
        feed(&mut t, 42, Stream::Runtime, &times);
        let s = t.stats(42, *times.last().unwrap()).unwrap();
        assert!((s.fps - 144.0).abs() < 0.2, "{s:?}");
        assert!((s.frame_time_ms - 6.944).abs() < 0.02, "{s:?}");
        // Events arrive up to a second late: the rate is the same a moment later.
        let later = t.stats(42, *times.last().unwrap() + at(1.0)).unwrap();
        assert_eq!(later, s);
        // Other processes have nothing.
        assert_eq!(t.stats(7, at(13.0)), None);
    }

    #[test]
    fn the_runtime_wins_over_the_kernel_and_kernel_streams_are_never_added() {
        let mut t = PresentTracker::new(HZ);
        // DXGI at 60 fps; the kernel saw each present twice (history and flip).
        feed(&mut t, 1, Stream::Runtime, &frames(60.0, 0.0, 2.0));
        feed(&mut t, 1, Stream::History, &frames(60.0, 0.0, 2.0));
        feed(&mut t, 1, Stream::Flip, &frames(60.0, 0.001, 2.0));
        let s = t.stats(1, at(2.0)).unwrap();
        assert!((s.fps - 60.0).abs() < 0.2, "{s:?}");
        // Native Vulkan: only the kernel sees its frames; the busier stream counts.
        feed(&mut t, 2, Stream::History, &frames(90.0, 0.0, 2.0));
        feed(&mut t, 2, Stream::Flip, &frames(30.0, 0.0, 2.0));
        let s = t.stats(2, at(2.0)).unwrap();
        assert!((s.fps - 90.0).abs() < 0.2, "{s:?}");
    }

    #[test]
    fn a_stopped_runtime_stream_gives_way_to_a_running_kernel_stream() {
        let mut t = PresentTracker::new(HZ);
        feed(&mut t, 3, Stream::Runtime, &frames(60.0, 0.0, 1.0));
        feed(&mut t, 3, Stream::History, &frames(75.0, 0.0, 6.0));
        let s = t.stats(3, at(6.0)).unwrap();
        assert!((s.fps - 75.0).abs() < 0.2, "{s:?}");
    }

    #[test]
    fn a_process_that_stopped_presenting_has_no_frame_rate() {
        let mut t = PresentTracker::new(HZ);
        feed(&mut t, 4, Stream::Runtime, &frames(120.0, 0.0, 2.0));
        assert!(t.stats(4, at(2.0 + STALE - 0.1)).is_some());
        assert_eq!(t.stats(4, at(2.0 + STALE + 0.1)), None);
    }

    #[test]
    fn slow_and_single_frames() {
        let mut t = PresentTracker::new(HZ);
        t.record(5, Stream::Runtime, at(1.0));
        assert_eq!(t.stats(5, at(1.0)), None, "one frame is no rate");
        t.record(5, Stream::Runtime, at(1.7));
        let s = t.stats(5, at(1.8)).unwrap();
        assert!((s.fps - 1.0 / 0.7).abs() < 0.01, "{s:?}");
        assert!((s.frame_time_ms - 700.0).abs() < 0.1);
        // A menu drawing a frame every 1.5 s: under one a second, the last two
        // frames give the rate.
        t.record(5, Stream::Runtime, at(3.2));
        let s = t.stats(5, at(3.3)).unwrap();
        assert!((s.fps - 1.0 / 1.5).abs() < 0.01, "{s:?}");
    }

    #[test]
    fn out_of_order_events_count_the_same() {
        let mut sorted = PresentTracker::new(HZ);
        let mut shuffled = PresentTracker::new(HZ);
        let times = frames(100.0, 5.0, 2.0);
        feed(&mut sorted, 6, Stream::Runtime, &times);
        // Each batch of four arrives backwards (other processors' buffers).
        let mut mixed = times.clone();
        for chunk in mixed.chunks_mut(4) {
            chunk.reverse();
        }
        feed(&mut shuffled, 6, Stream::Runtime, &mixed);
        let now = *times.last().unwrap();
        assert_eq!(sorted.stats(6, now), shuffled.stats(6, now));
    }

    #[test]
    fn memory_stays_bounded() {
        let mut t = PresentTracker::new(HZ);
        // An app presenting 10 000 times a second for three seconds.
        feed(&mut t, 8, Stream::Runtime, &frames(10_000.0, 0.0, 3.0));
        assert!(t.procs[&8].streams[0].len() <= MAX_FRAMES);
        assert!(t.stats(8, at(3.0)).is_some());
        // Silent processes are forgotten, busy ones kept.
        feed(&mut t, 9, Stream::Flip, &frames(60.0, 20.0, 1.0));
        t.prune(at(21.0));
        assert_eq!(t.processes(), 1);
        assert!(t.stats(9, at(21.0)).is_some());
    }

    #[test]
    fn frame_stats_need_a_positive_rate() {
        assert_eq!(FrameStats::from_fps(0.0), None);
        assert_eq!(FrameStats::from_fps(f64::NAN), None);
        assert_eq!(
            FrameStats::from_fps(50.0),
            Some(FrameStats {
                fps: 50.0,
                frame_time_ms: 20.0
            })
        );
    }
}
