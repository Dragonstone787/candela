//! A tally of a program's frames over any length of time: the average frame rate,
//! the 1 % and 0.1 % lows and the time under 60 fps of a whole evening, in the same
//! few kilobytes as of a minute.
//!
//! [`crate::frametimes`] keeps the last frames themselves; hours of them would be
//! millions. Here each frame is only counted, in the bin of its frame time: the bins
//! are [`WIDTH`] wide (1 %), from [`SHORTEST`] to [`LONGEST`], and each knows how many
//! frames it has and how long they took together. Taking a frame is one logarithm and
//! a few additions, and allocates nothing.
//!
//! - **Average**: frames divided by the time they took, not the mean of each second's
//!   frame rate (which would count a fast second for more than a slow one).
//! - **Lows**: as [`crate::frametimes::lows`] defines them, 1000 divided by the average
//!   frame time (ms) of the slowest 1 % (0.1 %) of the frames. The bins from the slow
//!   end up are taken whole, with their own sums; only of the last one a part is
//!   needed, taken at the bin's average. So a low is off by less than a bin's width.
//! - **Time under 60**: the frames are put together to stretches of about a second; a
//!   stretch counts when its frame rate, rounded, is below 60. (59.94 fps on a
//!   television is 60; one late frame in a fast second doesn't make it a slow one.)
//! - **Pauses**: a time without frames longer than [`crate::fps::STALE`] is no frame
//!   (minimised, or loading without a picture), as everywhere in this crate. A loading
//!   screen that keeps drawing counts: nothing tells it from the game for certain.
//!
//! RivaTuner Statistics Server gives the frames of each of its measuring periods, not
//! each frame's time: from it there is an average and the time under 60, but no lows
//! ([`Tally::add_period`]). Frames of rounds that may be frame generation or not
//! ([`crate::frametimes`]) count, but they aren't known one by one for the lows either.

use crate::fps::STALE;
use crate::frametimes::Lows;
use serde::{Deserialize, Serialize};

/// The shortest and longest frame times (ms) that have a bin of their own; what is
/// shorter or longer goes to the first or last one.
pub const SHORTEST: f64 = 0.1;
pub const LONGEST: f64 = STALE * 1000.0;
/// A bin's upper edge is this many times its lower one.
pub const WIDTH: f64 = 1.01;
/// Below this frame rate the time counts as slow.
pub const SLOW: f64 = 60.0;
/// Frames are looked at in stretches of this long (ms) for the time under [`SLOW`].
const STRETCH: f64 = 1000.0;
/// The lows need this part of the frames to be known one by one.
const ENOUGH: f64 = crate::frametimes::SURE;

/// What one look newly saw of the program in front (see [`crate::FrameRate::news`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum News<'a> {
    /// Each frame's time, in milliseconds.
    Frames(&'a [f32]),
    /// The same, of which `doubtful` can't be told for sure (see
    /// [`crate::FrameRate::news`]).
    Doubtful { times: &'a [f32], doubtful: usize },
    /// A finished measuring period of RivaTuner Statistics Server.
    Period { frames: u32, ms: u32 },
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Bin {
    frames: u64,
    /// Their frame times added up, ms.
    ms: f64,
}

/// The tally; see the module docs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "Kept", into = "Kept")]
pub struct Tally {
    bins: Vec<Bin>,
    /// Every frame, also those of RTSS's periods, and the time they took (ms).
    frames: u64,
    ms: f64,
    /// The stretch being put together: its frames and time.
    open: Bin,
    /// The time of the finished stretches, and of the slow ones among them (ms).
    looked_at: f64,
    slow: f64,
    /// Frames among those in the bins that can't be told for sure.
    doubtful: u64,
}

impl Default for Tally {
    fn default() -> Self {
        Self {
            bins: vec![Bin::default(); bin_of(LONGEST) + 1],
            frames: 0,
            ms: 0.0,
            open: Bin::default(),
            looked_at: 0.0,
            slow: 0.0,
            doubtful: 0,
        }
    }
}

/// The bin of a frame time.
fn bin_of(ms: f64) -> usize {
    ((ms.clamp(SHORTEST, LONGEST) / SHORTEST).ln() / WIDTH.ln()) as usize
}

impl Tally {
    /// Counts what one look saw.
    pub fn add(&mut self, news: News<'_>) {
        match news {
            News::Frames(times) => times.iter().for_each(|&ms| self.add_frame(ms)),
            News::Doubtful { times, doubtful } => {
                times.iter().for_each(|&ms| self.add_frame(ms));
                self.doubtful += doubtful.min(times.len()) as u64;
            }
            News::Period { frames, ms } => self.add_period(frames, ms),
        }
    }

    /// Counts a frame that took `ms`; what is no time or a pause is left out.
    pub fn add_frame(&mut self, ms: f32) {
        let ms = f64::from(ms);
        if !(ms > 0.0 && ms <= LONGEST) {
            return;
        }
        let bin = &mut self.bins[bin_of(ms)];
        bin.frames += 1;
        bin.ms += ms;
        self.count(1, ms);
    }

    /// Counts a measuring period without the times of its frames.
    pub fn add_period(&mut self, frames: u32, ms: u32) {
        if frames > 0 && ms > 0 {
            self.count(u64::from(frames), f64::from(ms));
        }
    }

    fn count(&mut self, frames: u64, ms: f64) {
        self.frames += frames;
        self.ms += ms;
        self.open.frames += frames;
        self.open.ms += ms;
        if self.open.ms >= STRETCH {
            let done = std::mem::take(&mut self.open);
            self.looked_at += done.ms;
            if (done.frames as f64 * 1000.0 / done.ms).round() < SLOW {
                self.slow += done.ms;
            }
        }
    }

    /// How many frames were counted.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// How long they took together, in seconds: how long was measured.
    pub fn seconds(&self) -> f64 {
        self.ms / 1000.0
    }

    /// The average frame rate; `None` without a frame.
    pub fn fps(&self) -> Option<f64> {
        (self.frames > 0 && self.ms > 0.0).then(|| self.frames as f64 * 1000.0 / self.ms)
    }

    /// The part of the time under [`SLOW`] fps, 0 to 1; `None` before the first second.
    pub fn slow_share(&self) -> Option<f64> {
        (self.looked_at > 0.0).then(|| self.slow / self.looked_at)
    }

    /// The 1 % and 0.1 % lows; `None` without a frame, or when too many of the frames
    /// came without their times or can't be told for sure.
    pub fn lows(&self) -> Option<Lows> {
        let timed: u64 = self.bins.iter().map(|b| b.frames).sum();
        if timed == 0 || (timed.saturating_sub(self.doubtful) as f64) < self.frames as f64 * ENOUGH {
            return None;
        }
        Some(Lows {
            low_1: (1000.0 / self.slowest(timed.div_ceil(100))) as f32,
            low_01: (1000.0 / self.slowest(timed.div_ceil(1000))) as f32,
            frames: usize::try_from(timed).unwrap_or(usize::MAX),
        })
    }

    /// The average frame time of the `n` slowest frames (`n` from 1 to all of them).
    fn slowest(&self, n: u64) -> f64 {
        let (mut left, mut ms) = (n, 0.0);
        for bin in self.bins.iter().rev().filter(|b| b.frames > 0) {
            let take = left.min(bin.frames);
            ms += if take == bin.frames { bin.ms } else { bin.ms / bin.frames as f64 * take as f64 };
            left -= take;
            if left == 0 {
                break;
            }
        }
        ms / (n - left).max(1) as f64
    }
}

/// The tally as it is kept in a file: only the bins with frames.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    frames: u64,
    ms: f64,
    looked_at: f64,
    slow: f64,
    #[serde(skip_serializing_if = "is_zero")]
    doubtful: u64,
    /// Bin, frames, their time (ms).
    bins: Vec<(usize, u64, f64)>,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

impl From<Tally> for Kept {
    fn from(t: Tally) -> Self {
        let bins = t.bins.iter().enumerate().filter(|(_, b)| b.frames > 0).map(|(i, b)| (i, b.frames, b.ms));
        Self { frames: t.frames, ms: t.ms, looked_at: t.looked_at, slow: t.slow, doubtful: t.doubtful, bins: bins.collect() }
    }
}

impl From<Kept> for Tally {
    fn from(k: Kept) -> Self {
        let mut t = Self { frames: k.frames, ms: k.ms, looked_at: k.looked_at, slow: k.slow, doubtful: k.doubtful, ..Self::default() };
        for (i, frames, ms) in k.bins {
            if let Some(bin) = t.bins.get_mut(i).filter(|_| ms.is_finite() && ms > 0.0) {
                *bin = Bin { frames, ms };
            }
        }
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frametimes::lows;

    /// A made-up evening: about 7 ms a frame with noise, a slower part, some stutters.
    fn evening(n: usize) -> Vec<f32> {
        let mut x = 0x2545_f491_4f6c_dd1du64;
        let mut random = || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 40) as f32 / (1u64 << 24) as f32
        };
        (0..n)
            .map(|i| {
                let base = if (n / 2..n * 5 / 8).contains(&i) { 18.0 } else { 6.9 };
                let stutter = if random() < 0.003 { 20.0 + 90.0 * random() } else { 0.0 };
                base * (0.85 + 0.3 * random()) + stutter
            })
            .collect()
    }

    fn close(a: f64, b: f64, part: f64) -> bool {
        (a / b - 1.0).abs() <= part
    }

    #[test]
    fn the_lows_are_those_of_the_same_frames_in_a_list() {
        for n in [1, 7, 99, 100, 101, 5_000, 400_000] {
            let mut times = evening(n);
            let mut t = Tally::default();
            t.add(News::Frames(&times));
            let exact = lows(&mut times).expect("frames");
            let got = t.lows().expect("frames");
            assert_eq!(got.frames, n);
            // Off by less than a bin; in practice by far less.
            for (g, e) in [(got.low_1, exact.low_1), (got.low_01, exact.low_01)] {
                assert!(close(g.into(), e.into(), 0.003), "{n} frames: {got:?}, exactly {exact:?}");
            }
        }
    }

    #[test]
    fn the_average_is_frames_by_time_not_the_mean_of_the_seconds() {
        let mut t = Tally::default();
        // Ten seconds at 200 fps, ten at 40, then one frame that takes a second.
        t.add(News::Frames(&vec![5.0; 2000]));
        t.add(News::Frames(&vec![25.0; 400]));
        t.add(News::Frames(&[1000.0]));
        assert_eq!(t.frames(), 2401);
        assert!(close(t.seconds(), 21.0, 1e-6));
        assert!(close(t.fps().expect("frames"), 2401.0 / 21.0, 1e-6));
        // Under 60: the ten slow seconds and the stutter.
        assert!(close(t.slow_share().expect("time"), 11.0 / 21.0, 1e-6));
    }

    #[test]
    fn a_television_s_59_94_is_not_under_60() {
        let mut t = Tally::default();
        t.add(News::Frames(&vec![1000.0 / 59.94; 6000]));
        assert_eq!(t.slow_share(), Some(0.0));
        let mut t = Tally::default();
        t.add(News::Frames(&vec![1000.0 / 58.0; 6000]));
        assert_eq!(t.slow_share(), Some(1.0));
    }

    #[test]
    fn pauses_and_nonsense_are_no_frames() {
        let mut t = Tally::default();
        t.add(News::Frames(&[2501.0, 0.0, -3.0, f32::NAN, f32::INFINITY]));
        t.add(News::Period { frames: 0, ms: 1000 });
        t.add(News::Period { frames: 10, ms: 0 });
        assert_eq!(t, Tally::default());
        assert_eq!((t.fps(), t.lows(), t.slow_share()), (None, None, None));
        // The shortest and longest still have a bin.
        t.add(News::Frames(&[0.01, 2500.0]));
        assert_eq!(t.lows().map(|l| (l.low_1, l.frames)), Some((0.4, 2)));
    }

    #[test]
    fn from_rivatuner_there_is_an_average_and_no_lows() {
        let mut t = Tally::default();
        for _ in 0..60 {
            t.add(News::Period { frames: 143, ms: 1001 });
        }
        assert!(close(t.fps().expect("frames"), 142.86, 1e-3));
        assert_eq!((t.lows(), t.slow_share()), (None, Some(0.0)));
        // RTSS started late: nearly all frames are known one by one.
        let mut t = Tally::default();
        t.add(News::Frames(&vec![7.0; 10_000]));
        t.add(News::Period { frames: 143, ms: 1001 });
        assert!(t.lows().is_some());
        for _ in 0..10 {
            t.add(News::Period { frames: 143, ms: 1001 });
        }
        assert!(t.lows().is_none());
    }

    #[test]
    fn frames_that_cannot_be_told_leave_the_lows_out_past_a_twentieth() {
        let mut t = Tally::default();
        t.add(News::Doubtful { times: &vec![7.0; 1000], doubtful: 50 });
        assert_eq!(t.lows().map(|l| l.frames), Some(1000));
        t.add(News::Doubtful { times: &[7.0; 10], doubtful: 10 });
        assert_eq!(t.lows(), None);
        assert_eq!(t.frames(), 1010);
        // It is kept in the file, and only where there are some.
        let again: Tally = serde_json::from_str(&serde_json::to_string(&t).expect("json")).expect("json");
        assert_eq!(again.lows(), None);
        assert!(!serde_json::to_string(&Tally::default()).expect("json").contains("doubtful"));
    }

    #[test]
    fn it_goes_on_from_a_file_and_takes_no_harm_from_a_broken_one() {
        let times = evening(20_000);
        let mut whole = Tally::default();
        whole.add(News::Frames(&times));
        let mut first = Tally::default();
        first.add(News::Frames(&times[..9_000]));
        let kept = serde_json::to_string(&first).expect("json");
        assert!(kept.len() < 16_000, "{} bytes", kept.len());
        let mut second: Tally = serde_json::from_str(&kept).expect("json");
        second.add(News::Frames(&times[9_000..]));
        assert_eq!(second.frames(), whole.frames());
        let (a, b) = (second.lows().expect("lows"), whole.lows().expect("lows"));
        assert!(close(a.low_1.into(), b.low_1.into(), 1e-4) && close(a.low_01.into(), b.low_01.into(), 1e-4));
        assert!(close(second.fps().expect("fps"), whole.fps().expect("fps"), 1e-6));

        let broken = r#"{"frames": 5, "bins": [[999999, 3, 1.0], [4, 3, -1.0]]}"#;
        let t: Tally = serde_json::from_str(broken).expect("json");
        assert_eq!((t.lows(), t.fps()), (None, None));
    }
}
