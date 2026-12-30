//! The frame times of the app in front: its 1 % and 0.1 % lows, and the data of
//! the OSD's frame-time graph.
//!
//! Only Candela's own ETW session sees every frame ([`crate::fps`]). RivaTuner
//! Statistics Server's shared memory, as Candela reads it ([`crate::rtss`]), has
//! the frames of its last measuring period and the last frame's time, not each
//! frame's time, so while RTSS runs there are no lows and no graph.
//!
//! - [`FrameTimes`] takes the frames of the app in front from the
//!   [`PresentTracker`] once they can't change any more: events arrive in batches
//!   up to about a second late, and from different processors a little out of
//!   order, so a frame is taken [`SETTLE`] seconds after it happened. A frame's
//!   time is the time since the frame before it in the same stream (what
//!   PresentMon calls `MsBetweenPresents`). Another app in front, or another
//!   stream, starts over, with the frames from the moment it came in front: those
//!   drawn behind another window don't count. A pause longer than [`STALE`] (the
//!   app stopped presenting: minimised, or loading) is not a frame.
//! - **Frame generation** with the graphics card spacing the frames (DLSS on
//!   RTX 50 cards): the game hands over the frames of one round together, then
//!   waits for the next rendered frame, and the card shows them evenly spaced.
//!   The time between two presents then says nothing about what is seen. A round
//!   is a present after a long gap and those after it within [`SHORT`] of the
//!   recent long gaps; when [`RUN`] rounds of 2 to [`MOST_IN_ROUND`] frames come
//!   in a row, each frame of a round gets an equal share of it, ending evenly
//!   spaced, until [`RUN`] single frames come in a row. The number of frames a
//!   round may change from round to round. A late rendered frame makes its round
//!   long, so its frames stay slow: stutter isn't smoothed away. A game without
//!   frame generation has single frames, which go on exactly as they came.
//!   Rounds that start a run but stop short of [`RUN`] can't be told; with more
//!   than a twentieth of such frames ([`SURE`]) there are no lows and no graph
//!   rather than wrong ones.
//! - [`FrameHistory`] keeps the last frames in a ring allocated once: taking a
//!   frame allocates nothing, and the lows are worked out in room kept for them.
//! - [`lows`]: the x % low is the frame rate of the slowest x % of frames: 1000
//!   divided by the average frame time (ms) of the slowest ⌈n × x %⌉ of the n
//!   frames (at least one). This is CapFrameX's "1% low average" and "0.1% low
//!   average" (CapFrameX averages the frames at or above its 99th or 99.9th
//!   percentile frame time: the same frames but for ties, and rounding on short
//!   windows). CapFrameX's "integral" lows, which it says are MSI Afterburner's,
//!   are another measure: the frame rate of the frame at which the slowest
//!   frames add up to x % of the time. Either can read lower than the other.
//! - [`FrameHistory::graph`]: the graph's points, each the slowest frame under
//!   its slice of time, so a stutter shows however many frames a point covers.
//!
//! The OSD shows and publishes the lows of the last [`LOWS_SECONDS`].
//! [`FrameHistory::lows_between`] gives them for any time range the history
//! still holds. A whole game is longer than that: [`FrameTimes::news`] gives each
//! frame once, for a tally of it ([`crate::tally`]), and [`FrameTimes::doubtful`] how
//! many of them can't be told.

use crate::fps::{PresentTracker, STALE, Stream, last_second};
use serde::Serialize;
use std::collections::VecDeque;

/// Frames kept: about two minutes at 144 fps, ten seconds at 1600 fps.
pub const HISTORY_FRAMES: usize = 16_384;
/// A frame is taken this many seconds after it happened (the ETW session's
/// events arrive up to about a second late).
pub const SETTLE: f64 = 1.25;
/// The OSD's lows are of the frames of this many seconds.
pub const LOWS_SECONDS: f64 = 10.0;
/// Lows need frames over at least this many seconds (before that they jump).
pub const LOWS_MIN_SECONDS: f64 = 1.0;
/// The graph shows this many seconds, in this many points.
pub const GRAPH_SECONDS: f64 = 4.0;
pub const GRAPH_POINTS: usize = 120;
/// Presents closer together than this part of the recent long gaps (the 90th
/// percentile of the last [`GAPS`] gaps) are of one round.
pub const SHORT: f64 = 1.0 / 3.0;
/// The recent gaps that tell long from short: at most this many, at least
/// [`GAPS_NEEDED`] (with fewer, every frame is a round of its own).
const GAPS: usize = 240;
const GAPS_NEEDED: usize = 12;
/// Rounds of more than one frame in a row that make frame generation; as many
/// single frames in a row end it.
pub const RUN: usize = 8;
/// Most frames in one round (today's drivers make up to 6 of each rendered one).
pub const MOST_IN_ROUND: usize = 8;
/// The lows and the graph need this part of their frames to be told for sure.
pub const SURE: f64 = 0.95;

/// The 1 % and 0.1 % lows of some frames, as frame rates.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Lows {
    /// The frame rate of the slowest 1 % of the frames.
    pub low_1: f32,
    /// The frame rate of the slowest 0.1 %.
    pub low_01: f32,
    /// How many frames they are of.
    pub frames: usize,
}

/// The lows of `times` (frame times in milliseconds), which this reorders;
/// `None` without a frame. The module docs say how they are worked out.
pub fn lows(times: &mut [f32]) -> Option<Lows> {
    let n = times.len();
    if n == 0 {
        return None;
    }
    let k1 = slowest(n, 100);
    let low_1 = mean_of_largest(times, k1);
    // The slowest 0.1 % are among the slowest 1 %, which are now at the end.
    let low_01 = mean_of_largest(&mut times[n - k1..], slowest(n, 1000));
    Some(Lows {
        low_1: fps(low_1)?,
        low_01: fps(low_01)?,
        frames: n,
    })
}

/// How many of `n` frames are the slowest one in `one_in` (100 for 1 %):
/// rounded up, at least one.
fn slowest(n: usize, one_in: usize) -> usize {
    n.div_ceil(one_in.max(1)).clamp(1, n.max(1))
}

/// Moves the `k` largest of `times` (not empty) to its end; their average.
fn mean_of_largest(times: &mut [f32], k: usize) -> f64 {
    let n = times.len();
    let k = k.clamp(1, n);
    if k < n {
        times.select_nth_unstable_by(n - k, f32::total_cmp);
    }
    times[n - k..].iter().map(|&t| f64::from(t)).sum::<f64>() / k as f64
}

/// The frame rate of a frame time in milliseconds.
fn fps(frame_ms: f64) -> Option<f32> {
    (frame_ms.is_finite() && frame_ms > 0.0).then(|| (1000.0 / frame_ms) as f32)
}

/// The data of the frame-time graph.
#[derive(Clone, Debug, PartialEq)]
pub struct FrameGraph {
    /// Oldest first: the longest frame time (ms) under each slice of time, NaN
    /// where none is known.
    pub points: Vec<f32>,
    /// The frame time at the graph's top: twice the average frame time shown,
    /// so a steady line sits halfway up and a frame twice as long as the others
    /// reaches the top.
    pub top_ms: f32,
}

impl FrameGraph {
    /// Each point as a part of the graph's height, from 0 to 1 (longer frames
    /// are cut at the top); NaN where none is known.
    pub fn heights(&self) -> Vec<f32> {
        self.points
            .iter()
            .map(|&p| {
                if p.is_nan() || self.top_ms.is_nan() || self.top_ms <= 0.0 {
                    f32::NAN
                } else {
                    (p / self.top_ms).clamp(0.0, 1.0)
                }
            })
            .collect()
    }

    /// The longest frame time shown.
    pub fn slowest(&self) -> Option<f32> {
        self.points
            .iter()
            .copied()
            .filter(|p| !p.is_nan())
            .reduce(f32::max)
    }
}

/// The last frames of one app, oldest first: when each ended, on the clock of
/// the ETW session's timestamps, and how long it took. The ring and the room to
/// work out lows in are allocated once.
#[derive(Debug)]
pub struct FrameHistory {
    /// When each frame ended (clock ticks), its frame time (ms), and whether it
    /// can't be told for sure.
    frames: VecDeque<(u64, f32, bool)>,
    capacity: usize,
    scratch: Vec<f32>,
    /// Clock ticks per second.
    freq: f64,
}

impl FrameHistory {
    /// Room for `capacity` frames, timed by a clock of `ticks_per_second`.
    pub fn new(capacity: usize, ticks_per_second: u64) -> Self {
        let capacity = capacity.max(1);
        Self {
            frames: VecDeque::with_capacity(capacity),
            capacity,
            scratch: Vec::with_capacity(capacity),
            freq: ticks_per_second.max(1) as f64,
        }
    }

    fn ticks(&self, seconds: f64) -> u64 {
        (seconds * self.freq) as u64
    }

    /// Adds a frame that ended at `end`, no earlier than the newest, and took
    /// `ms` milliseconds; when the ring is full the oldest frame makes room.
    /// Frame times that aren't positive numbers are left out.
    pub fn push(&mut self, end: u64, ms: f32) {
        self.push_told(end, ms, false);
    }

    /// The same for a frame that may be `doubtful`: of rounds that can't be told
    /// (see the module docs).
    pub fn push_told(&mut self, end: u64, ms: f32, doubtful: bool) {
        if !ms.is_finite() || ms <= 0.0 || self.newest().is_some_and(|newest| end < newest) {
            return;
        }
        if self.frames.len() == self.capacity {
            self.frames.pop_front();
        }
        self.frames.push_back((end, ms, doubtful));
    }

    /// Forgets every frame.
    pub fn clear(&mut self) {
        self.frames.clear();
    }

    /// How many frames it holds.
    pub fn len(&self) -> usize {
        self.frames.len()
    }

    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// When the newest frame ended.
    pub fn newest(&self) -> Option<u64> {
        self.frames.back().map(|&(end, ..)| end)
    }

    /// The lows of the frames that ended from `from` to `to` (clock ticks, both
    /// included) as far as the history reaches back; `None` without a frame
    /// there, or when too many of them can't be told ([`SURE`]).
    pub fn lows_between(&mut self, from: u64, to: u64) -> Option<Lows> {
        let a = self.frames.partition_point(|&(end, ..)| end < from);
        let b = self.frames.partition_point(|&(end, ..)| end <= to);
        if a >= b {
            return None;
        }
        self.scratch.clear();
        self.scratch
            .extend(self.frames.range(a..b).map(|&(_, ms, _)| ms));
        let doubtful = self.frames.range(a..b).filter(|&&(.., d)| d).count();
        if !sure(doubtful, b - a) {
            return None;
        }
        lows(&mut self.scratch)
    }

    /// The lows of the `seconds` up to the newest frame; `None` while the frames
    /// cover less than [`LOWS_MIN_SECONDS`].
    pub fn lows(&mut self, seconds: f64) -> Option<Lows> {
        let newest = self.newest()?;
        let oldest = self.frames.front()?.0;
        if newest - oldest < self.ticks(LOWS_MIN_SECONDS) {
            return None;
        }
        self.lows_between(newest.saturating_sub(self.ticks(seconds)), newest)
    }

    /// The graph of the `seconds` up to the newest frame, in `points` points:
    /// each the longest frame time under its slice of time (a frame covers the
    /// time since the frame before it), NaN before the history begins; `None`
    /// without a frame in that time, or when too many of them can't be told.
    pub fn graph(&self, seconds: f64, points: usize) -> Option<FrameGraph> {
        let end = self.newest()?;
        let points = points.max(1);
        let span = self.ticks(seconds).max(1);
        let start = end.saturating_sub(span);
        let column = |t: u64| {
            let x = t.saturating_sub(start) as f64 / span as f64 * points as f64;
            (x as usize).min(points - 1)
        };
        let mut out = vec![f32::NAN; points];
        let (mut sum, mut n, mut doubtful) = (0.0f64, 0usize, 0usize);
        let first = self.frames.partition_point(|&(e, ..)| e < start);
        for &(e, ms, d) in self.frames.range(first..) {
            let began = e.saturating_sub((f64::from(ms) / 1000.0 * self.freq) as u64);
            for p in &mut out[column(began.max(start))..=column(e)] {
                *p = p.max(ms);
            }
            sum += f64::from(ms);
            n += 1;
            doubtful += usize::from(d);
        }
        (n > 0 && sure(doubtful, n)).then(|| FrameGraph {
            points: out,
            top_ms: (2.0 * sum / n as f64) as f32,
        })
    }
}

/// Whether `doubtful` of `n` frames are few enough for lows and a graph.
fn sure(doubtful: usize, n: usize) -> bool {
    doubtful as f64 <= n as f64 * (1.0 - SURE)
}

/// The frame times of the app in front; see the module docs.
#[derive(Debug)]
pub struct FrameTimes {
    history: FrameHistory,
    /// The process and the stream followed.
    source: Option<(u32, Stream)>,
    /// The last frame taken from it (clock ticks).
    last: Option<u64>,
    /// The program in front at the last look, whether there was a look, and when
    /// the program in front last changed (clock ticks): earlier frames don't count.
    front: Option<u32>,
    looked: bool,
    since: u64,
    /// The rounds of frame generation.
    rounds: Rounds,
    /// The frame times (ms) the last [`FrameTimes::update`] took, and how many of
    /// them can't be told.
    news: Vec<f32>,
    doubtful: usize,
    freq: f64,
}

impl FrameTimes {
    /// For the ETW session's clock of `ticks_per_second`, with room for
    /// [`HISTORY_FRAMES`] frames.
    pub fn new(ticks_per_second: u64) -> Self {
        Self::with_capacity(HISTORY_FRAMES, ticks_per_second)
    }

    pub fn with_capacity(capacity: usize, ticks_per_second: u64) -> Self {
        Self {
            history: FrameHistory::new(capacity, ticks_per_second),
            source: None,
            last: None,
            front: None,
            looked: false,
            since: 0,
            rounds: Rounds::new(ticks_per_second),
            news: Vec::new(),
            doubtful: 0,
            freq: ticks_per_second.max(1) as f64,
        }
    }

    fn ticks(&self, seconds: f64) -> u64 {
        (seconds * self.freq) as u64
    }

    /// Forgets the frames and the app followed.
    pub fn reset(&mut self) {
        self.history.clear();
        self.news.clear();
        self.doubtful = 0;
        self.rounds.clear();
        self.source = None;
        self.last = None;
    }

    /// Takes from `tracker` the frames of `pid`, the app in front, that are at
    /// least [`SETTLE`] older than `now` (the tracker's clock). Without an app in
    /// front it forgets; with another one it starts over, with the frames from
    /// now on (also when the one in between presented nothing).
    pub fn update(&mut self, tracker: &PresentTracker, pid: Option<u32>, now: u64) {
        self.news.clear();
        self.doubtful = 0;
        if self.looked && self.front != pid {
            self.since = now;
            self.reset();
        }
        (self.front, self.looked) = (pid, true);
        let Some(pid) = pid else {
            self.reset();
            return;
        };
        let followed = self.source.filter(|&(p, _)| p == pid).map(|(_, s)| s);
        let Some(stream) = pick(tracker, pid, now, followed, self.freq) else {
            // Not presenting now; frames that come later start afresh.
            return;
        };
        if self.source != Some((pid, stream)) {
            self.reset();
            self.source = Some((pid, stream));
        }
        let Some(q) = tracker.timestamps(pid, stream) else {
            return;
        };
        let until = now.saturating_sub(self.ticks(SETTLE));
        let gap = self.ticks(STALE);
        let start = match self.last {
            // The tracker let go of frames before they were taken (nothing asked
            // for a while): the next frame starts afresh.
            Some(last) if q.front().is_some_and(|&first| first > last) => {
                self.last = None;
                0
            }
            Some(last) => q.partition_point(|&t| t <= last),
            None => 0,
        };
        let start = start.max(q.partition_point(|&t| t < self.since));
        self.rounds.learn(q, self.since, gap);
        let ms_of = |ticks: u64| (ticks as f64 * 1000.0 / self.freq) as f32;
        let Self { history, rounds, news, doubtful, last, .. } = self;
        let mut out = |end: u64, ms: f32, unsure: bool| {
            history.push_told(end, ms, unsure);
            news.push(ms);
            *doubtful += usize::from(unsure);
        };
        for i in start..q.len() {
            let t = q[i];
            if t > until {
                break;
            }
            match *last {
                Some(prev) if t - prev <= gap => {
                    // Whether the next present is of the same round. Without one yet
                    // (nothing for SETTLE seconds) the round is over.
                    let next = q.get(i + 1).is_some_and(|&n| n - t <= gap && rounds.short(ms_of(n - t)));
                    rounds.frame(t, t - prev, next, &mut out);
                }
                // A pause: what is held goes out before it.
                Some(_) => rounds.finish(&mut out),
                None => {}
            }
            *last = Some(t);
        }
        // It stopped presenting: what is held goes out.
        if let Some(l) = *last
            && q.back() == Some(&l)
            && now.saturating_sub(l) > gap
        {
            rounds.finish(&mut out);
        }
    }

    /// How many of the [`FrameTimes::news`] can't be told for sure: frames of
    /// rounds that may be frame generation or not (see the module docs).
    pub fn doubtful(&self) -> usize {
        self.doubtful
    }

    /// The lows of the last [`LOWS_SECONDS`].
    pub fn lows(&mut self) -> Option<Lows> {
        self.history.lows(LOWS_SECONDS)
    }

    /// The graph of the last [`GRAPH_SECONDS`].
    pub fn graph(&self) -> Option<FrameGraph> {
        self.history.graph(GRAPH_SECONDS, GRAPH_POINTS)
    }

    /// The times (ms) of the frames the last [`FrameTimes::update`] took: each frame
    /// is among them once.
    pub fn news(&self) -> &[f32] {
        &self.news
    }

    /// The frames taken so far, for lows over other times.
    pub fn history(&mut self) -> &mut FrameHistory {
        &mut self.history
    }
}

/// Tells the rounds of frame generation (see the module docs) and gives each
/// frame of one an equal share of it. Frames are held while it can't be told yet:
/// those of the open round, and of rounds that may start a run.
#[derive(Debug)]
struct Rounds {
    /// Gaps (ms) shorter than this are within a round; 0 while too few are known.
    short_ms: f32,
    /// Room for the recent gaps, allocated once.
    gaps: Vec<f32>,
    /// The frames held, each when it ended and the gap before it (clock ticks):
    /// first those of the rounds in `sizes`, then those of the open round.
    held: Vec<(u64, u64)>,
    /// How many frames each closed round held has (a run not yet long enough).
    sizes: Vec<usize>,
    /// Frames of the open round.
    open: usize,
    /// The open round has more than [`MOST_IN_ROUND`] frames: no round, its
    /// frames go out as they come.
    too_long: bool,
    /// Frame generation was told, and how many single frames came since in a row.
    on: bool,
    singles: usize,
    freq: f64,
}

impl Rounds {
    fn new(ticks_per_second: u64) -> Self {
        Self {
            short_ms: 0.0,
            gaps: Vec::with_capacity(GAPS),
            held: Vec::with_capacity(RUN * MOST_IN_ROUND + 1),
            sizes: Vec::with_capacity(RUN),
            open: 0,
            too_long: false,
            on: false,
            singles: 0,
            freq: ticks_per_second.max(1) as f64,
        }
    }

    fn clear(&mut self) {
        self.held.clear();
        self.sizes.clear();
        (self.open, self.too_long, self.on, self.singles) = (0, false, false, 0);
    }

    fn ms(&self, ticks: u64) -> f32 {
        (ticks as f64 * 1000.0 / self.freq) as f32
    }

    /// Learns what is short from the newest gaps of `q` since `since` (pauses
    /// longer than `pause` ticks left out).
    fn learn(&mut self, q: &VecDeque<u64>, since: u64, pause: u64) {
        self.gaps.clear();
        let mut newer: Option<u64> = None;
        for &t in q.iter().rev() {
            if t < since || self.gaps.len() == GAPS {
                break;
            }
            if let Some(n) = newer
                && n - t <= pause
            {
                let ms = self.ms(n - t);
                self.gaps.push(ms);
            }
            newer = Some(t);
        }
        self.short_ms = if self.gaps.len() < GAPS_NEEDED {
            0.0
        } else {
            let k = self.gaps.len() * 9 / 10;
            let (_, p90, _) = self.gaps.select_nth_unstable_by(k, f32::total_cmp);
            *p90 * SHORT as f32
        };
    }

    fn short(&self, ms: f32) -> bool {
        ms < self.short_ms
    }

    /// Takes a frame that ended at `end`, `gap` ticks after the present before it;
    /// `next`: whether the next present is of the same round. What can be told goes
    /// to `out` (end, ms, doubtful), in order.
    fn frame(&mut self, end: u64, gap: u64, next: bool, out: &mut impl FnMut(u64, f32, bool)) {
        if !self.short(self.ms(gap)) {
            self.close(out);
            self.held.push((end, gap));
            self.open = 1;
        } else if self.too_long {
            out(end, self.ms(gap), false);
        } else if self.open == 0 {
            // No round to belong to (what is short changed since): as it came.
            self.end_run(out);
            out(end, self.ms(gap), false);
        } else {
            self.held.push((end, gap));
            self.open += 1;
            if self.open > MOST_IN_ROUND {
                // Not frame generation: as they came, and the run is broken.
                self.end_run(out);
                self.on = false;
                for (end, gap) in self.held.drain(..) {
                    out(end, (gap as f64 * 1000.0 / self.freq) as f32, false);
                }
                (self.open, self.too_long) = (0, true);
            }
        }
        if !next {
            self.close(out);
        }
    }

    /// The open round is complete.
    fn close(&mut self, out: &mut impl FnMut(u64, f32, bool)) {
        if std::mem::take(&mut self.too_long) {
            return;
        }
        let k = std::mem::take(&mut self.open);
        if k == 0 {
            return;
        }
        if self.on {
            self.share(0, k, out);
            self.held.clear();
            self.singles = if k == 1 { self.singles + 1 } else { 0 };
            if self.singles >= RUN {
                (self.on, self.singles) = (false, 0);
            }
        } else if k > 1 {
            self.sizes.push(k);
            if self.sizes.len() >= RUN {
                // Frame generation: each round held gets its share.
                let mut at = 0;
                for i in 0..self.sizes.len() {
                    self.share(at, self.sizes[i], out);
                    at += self.sizes[i];
                }
                self.held.clear();
                self.sizes.clear();
                (self.on, self.singles) = (true, 0);
            }
        } else {
            // A frame of its own after the rounds held: no run.
            let single = self.held.pop();
            self.end_run(out);
            if let Some((end, gap)) = single {
                out(end, self.ms(gap), false);
            }
        }
    }

    /// The rounds held that didn't make a run go out as they came: in doubt when
    /// there were more than one (a game's stutter makes one now and then).
    fn end_run(&mut self, out: &mut impl FnMut(u64, f32, bool)) {
        let n: usize = self.sizes.iter().sum();
        let doubtful = self.sizes.len() > 1;
        for &(end, gap) in &self.held[..n] {
            out(end, self.ms(gap), doubtful);
        }
        self.held.drain(..n);
        self.sizes.clear();
    }

    /// The frames held from `at`, `k` of them, a round: each gets an equal share of
    /// the time from the present before the round to its last, ending evenly spaced.
    fn share(&self, at: usize, k: usize, out: &mut impl FnMut(u64, f32, bool)) {
        let round = &self.held[at..at + k];
        let begin = round[0].0 - round[0].1;
        let time = round[k - 1].0 - begin;
        let ms = (time as f64 / k as f64 * 1000.0 / self.freq) as f32;
        for j in 1..=k as u64 {
            out(begin + time * j / k as u64, ms, false);
        }
    }

    /// A pause, or the end: what is held goes out as far as it can be told.
    fn finish(&mut self, out: &mut impl FnMut(u64, f32, bool)) {
        self.close(out);
        self.end_run(out);
    }
}

/// The stream whose frames count for `pid`: the graphics runtime's while it
/// presents (what PresentMon and RTSS count), otherwise the kernel stream
/// `followed` so far while it goes on, otherwise the busier kernel stream, as
/// [`PresentTracker::stats`] chooses.
fn pick(
    t: &PresentTracker,
    pid: u32,
    now: u64,
    followed: Option<Stream>,
    freq: f64,
) -> Option<Stream> {
    let stale = (STALE * freq) as u64;
    let fresh = |s: Stream| {
        t.timestamps(pid, s)
            .and_then(|q| q.back())
            .is_some_and(|&b| now.saturating_sub(b) <= stale)
    };
    if fresh(Stream::Runtime) {
        return Some(Stream::Runtime);
    }
    if let Some(s) = followed.filter(|&s| s != Stream::Runtime && fresh(s)) {
        return Some(s);
    }
    let window = freq as u64;
    [Stream::History, Stream::Flip]
        .into_iter()
        .filter(|&s| fresh(s))
        .max_by_key(|&s| {
            t.timestamps(pid, s)
                .and_then(|q| last_second(q, window))
                .map_or(0, |(n, ..)| n)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 10 MHz clock, as QueryPerformanceCounter has on current Windows.
    const HZ: u64 = 10_000_000;

    fn at(seconds: f64) -> u64 {
        (seconds * HZ as f64).round() as u64
    }

    fn close(a: f32, b: f64) -> bool {
        (f64::from(a) - b).abs() < 1e-3 * b.abs().max(1.0)
    }

    #[test]
    fn lows_by_hand() {
        // 1000 frames: 990 of 10 ms, 9 of 20 ms and one of 50 ms. The slowest
        // 1 % are the 10 slowest: (9 × 20 + 50) / 10 = 23 ms, 43.48 fps. The
        // slowest 0.1 %: the one of 50 ms, 20 fps.
        let mut times = vec![10.0f32; 990];
        times.extend([20.0; 9]);
        times.push(50.0);
        times.reverse();
        let l = lows(&mut times).unwrap();
        assert!(close(l.low_1, 1000.0 / 23.0), "{l:?}");
        assert!(close(l.low_01, 20.0), "{l:?}");
        assert_eq!(l.frames, 1000);
        // 250 frames: ⌈2.5⌉ = 3 for 1 %, ⌈0.25⌉ = 1 for 0.1 %.
        let mut times: Vec<f32> = (1..=250).map(|i| i as f32 / 10.0).collect();
        let l = lows(&mut times).unwrap();
        assert!(
            close(l.low_1, 1000.0 / ((25.0 + 24.9 + 24.8) / 3.0)),
            "{l:?}"
        );
        assert!(close(l.low_01, 1000.0 / 25.0), "{l:?}");
        // A steady line has lows equal to its frame rate.
        let mut steady = vec![1000.0 / 144.0; 1440];
        let l = lows(&mut steady).unwrap();
        assert!(close(l.low_1, 144.0) && close(l.low_01, 144.0), "{l:?}");
    }

    #[test]
    fn lows_of_few_frames_and_of_none() {
        assert_eq!(lows(&mut []), None);
        // One frame is its own slowest 1 % and 0.1 %.
        let l = lows(&mut [40.0]).unwrap();
        assert!(close(l.low_1, 25.0) && close(l.low_01, 25.0));
        // 101 frames: ⌈1.01⌉ = 2 frames for 1 %.
        let mut times = vec![5.0f32; 99];
        times.extend([8.0, 12.0]);
        let l = lows(&mut times).unwrap();
        assert!(close(l.low_1, 100.0), "{l:?}");
        assert!(close(l.low_01, 1000.0 / 12.0), "{l:?}");
    }

    #[test]
    fn the_ring_keeps_the_newest_frames_and_allocates_once() {
        let mut h = FrameHistory::new(4, HZ);
        let room = (h.frames.capacity(), h.scratch.capacity());
        for i in 1..=10u64 {
            h.push(at(i as f64 / 100.0), i as f32);
        }
        assert_eq!(h.len(), 4);
        let kept: Vec<f32> = h.frames.iter().map(|&(_, ms, _)| ms).collect();
        assert_eq!(kept, [7.0, 8.0, 9.0, 10.0]);
        assert_eq!(h.newest(), Some(at(0.1)));
        // Working out lows uses the room kept for it.
        let l = h.lows_between(0, u64::MAX).unwrap();
        assert_eq!(l.frames, 4);
        assert!(close(l.low_1, 100.0));
        assert_eq!((h.frames.capacity(), h.scratch.capacity()), room);
        // Frames out of order, and times that aren't positive numbers, are left
        // out.
        h.push(at(0.05), 3.0);
        h.push(at(0.2), f32::NAN);
        h.push(at(0.2), 0.0);
        h.push(at(0.2), -1.0);
        assert_eq!(h.len(), 4);
        assert_eq!(h.newest(), Some(at(0.1)));
        h.clear();
        assert!(h.is_empty() && h.lows_between(0, u64::MAX).is_none());
        // A ring of none still holds one.
        let mut one = FrameHistory::new(0, HZ);
        one.push(1, 1.0);
        one.push(2, 2.0);
        assert_eq!(one.len(), 1);
    }

    #[test]
    fn lows_over_a_time_range() {
        let mut h = FrameHistory::new(1000, HZ);
        // 1 s of 10 ms frames, then 1 s of 20 ms frames.
        let mut t = 0.0;
        for _ in 0..100 {
            t += 0.010;
            h.push(at(t), 10.0);
        }
        for _ in 0..50 {
            t += 0.020;
            h.push(at(t), 20.0);
        }
        let first = h.lows_between(0, at(1.0)).unwrap();
        assert_eq!(first.frames, 100);
        assert!(close(first.low_1, 100.0));
        let second = h.lows_between(at(1.001), at(2.0)).unwrap();
        assert_eq!(second.frames, 50);
        assert!(close(second.low_1, 50.0));
        // Both ends count.
        assert_eq!(h.lows_between(at(0.5), at(0.5)).unwrap().frames, 1);
        assert_eq!(h.lows_between(at(5.0), at(6.0)), None);
        assert_eq!(h.lows_between(at(2.0), at(1.0)), None);
        // The last half second: 25 frames of 20 ms (those that ended in it).
        let l = h.lows(0.5).unwrap();
        assert_eq!(l.frames, 26, "from 1.5 s to 2.0 s, both ends included");
        assert!(close(l.low_1, 50.0));
        // Under a second of frames: no lows yet.
        let mut short = FrameHistory::new(100, HZ);
        short.push(at(0.1), 10.0);
        short.push(at(0.9), 10.0);
        assert_eq!(short.lows(10.0), None);
        short.push(at(1.1), 10.0);
        assert!(short.lows(10.0).is_some());
    }

    #[test]
    fn the_graph_shows_the_slowest_frame_of_each_point() {
        let mut h = FrameHistory::new(1000, HZ);
        // 4 s at 100 fps with one 50 ms frame ending at 3.0 s.
        let mut t = 0.0f64;
        while t < 4.0 - 1e-9 {
            let ms: f32 = if (t + 0.050 - 3.0).abs() < 1e-9 {
                50.0
            } else {
                10.0
            };
            t += f64::from(ms) / 1000.0;
            h.push(at(t), ms);
        }
        let end = h.newest().unwrap();
        let g = h.graph(4.0, 40).unwrap();
        assert_eq!(g.points.len(), 40);
        // 40 points of 100 ms: the spike is in the one from 2.9 s to 3.0 s, and
        // in the one it ends in (each point takes the slowest frame under it).
        let spikes: Vec<usize> = (0..40).filter(|&i| g.points[i] == 50.0).collect();
        let column = |s: f64| ((at(s) - (end - at(4.0))) as f64 / at(4.0) as f64 * 40.0) as usize;
        assert_eq!(spikes, [column(2.951), column(3.0)]);
        assert!(
            g.points
                .iter()
                .enumerate()
                .all(|(i, &p)| spikes.contains(&i) || p == 10.0),
            "{:?}",
            g.points
        );
        // Twice the average frame time is the top: the steady line halfway up,
        // the spike cut at the top.
        assert!((g.top_ms - 20.1).abs() < 0.2, "{}", g.top_ms);
        let heights = g.heights();
        assert!((heights[0] - 10.0 / g.top_ms).abs() < 1e-6);
        assert_eq!(heights[spikes[0]], 1.0);
        assert_eq!(g.slowest(), Some(50.0));
    }

    #[test]
    fn the_graph_before_the_history_and_across_long_frames() {
        let mut h = FrameHistory::new(100, HZ);
        assert_eq!(h.graph(4.0, 8), None);
        // Frames only in the last second and a bit of four: the points before
        // have none. (Points of half a second; a frame ending on the line
        // between two is under both.)
        h.push(at(10.0), 10.0);
        h.push(at(10.5), 500.0);
        h.push(at(11.0), 500.0);
        let g = h.graph(4.0, 8).unwrap();
        assert!(g.points[..5].iter().all(|p| p.is_nan()), "{:?}", g.points);
        // Half-second frames cover every point they span: no gaps.
        assert_eq!(&g.points[5..], &[10.0, 500.0, 500.0]);
        let heights = g.heights();
        assert!(heights[0].is_nan());
        assert_eq!(g.slowest(), Some(500.0));
        // A graph of no height draws nothing.
        let flat = FrameGraph {
            points: vec![1.0],
            top_ms: 0.0,
        };
        assert!(flat.heights()[0].is_nan());
    }

    fn feed(t: &mut PresentTracker, pid: u32, stream: Stream, from: f64, to: f64, every: f64) {
        let mut s = from;
        while s <= to + 1e-9 {
            t.record(pid, stream, at(s));
            s += every;
        }
    }

    #[test]
    fn frames_are_taken_once_they_settle() {
        let mut t = PresentTracker::new(HZ);
        let mut f = FrameTimes::with_capacity(1000, HZ);
        // 100 fps from 10 s to 12 s, looked at four times a second.
        feed(&mut t, 7, Stream::Runtime, 10.0, 12.0, 0.010);
        f.update(&t, Some(7), at(11.0));
        // Only frames 1.25 s old: up to 9.75 s, none.
        assert!(f.history().is_empty() && f.news().is_empty());
        f.update(&t, Some(7), at(11.5));
        // Up to 10.25 s: frames from 10.01 to 10.25.
        assert_eq!((f.history().len(), f.news().len()), (25, 25));
        f.update(&t, Some(7), at(12.0));
        // Each frame is news once.
        assert_eq!((f.history().len(), f.news().len()), (75, 50));
        assert!(
            f.history()
                .frames
                .iter()
                .all(|&(_, ms, _)| (ms - 10.0).abs() < 1e-3)
        );
        // A frame that arrives late, but within the settling time, is in place.
        t.record(7, Stream::Runtime, at(12.005));
        feed(&mut t, 7, Stream::Runtime, 12.01, 13.5, 0.010);
        t.record(7, Stream::Runtime, at(11.995));
        f.update(&t, Some(7), at(13.5));
        let times: Vec<f32> = f.history().frames.iter().map(|&(_, ms, _)| ms).collect();
        // Up to 12.25 s: 150 frames on the beat and the two late ones.
        assert_eq!((times.len(), f.news().len()), (75 + 152, 152));
        f.update(&t, Some(7), at(13.5));
        assert!(f.news().is_empty());
        assert!(
            times.iter().filter(|&&ms| (ms - 5.0).abs() < 1e-3).count() == 4,
            "{times:?}"
        );
        // The lows and the graph need a second of frames: here there is more.
        assert!(f.lows().is_some() && f.graph().is_some());
    }

    #[test]
    fn another_app_another_stream_or_a_pause_starts_over() {
        let mut t = PresentTracker::new(HZ);
        let mut f = FrameTimes::with_capacity(1000, HZ);
        feed(&mut t, 1, Stream::Runtime, 0.0, 3.0, 0.010);
        feed(&mut t, 2, Stream::Runtime, 0.0, 3.0, 0.020);
        f.update(&t, Some(1), at(3.0));
        assert_eq!(f.history().len(), 175);
        // Another app in front: its own frames only, from the moment it came in front.
        f.update(&t, Some(2), at(3.0));
        assert!(f.history().is_empty());
        feed(&mut t, 2, Stream::Runtime, 3.02, 5.0, 0.020);
        f.update(&t, Some(2), at(5.0));
        assert_eq!(f.history().len(), 37);
        assert!(
            f.history()
                .frames
                .iter()
                .all(|&(_, ms, _)| (ms - 20.0).abs() < 1e-3)
        );
        // Nothing in front: forgotten.
        f.update(&t, None, at(3.0));
        assert!(f.history().is_empty());
        // The app goes on after a pause of 2.8 s (minimised, loading): the
        // pause isn't a frame, the frames on both sides are.
        let mut t = PresentTracker::new(HZ);
        let mut f = FrameTimes::with_capacity(1000, HZ);
        feed(&mut t, 3, Stream::Runtime, 0.0, 1.0, 0.010);
        f.update(&t, Some(3), at(2.3));
        assert_eq!(f.history().len(), 100);
        assert!(
            f.update_is_quiet(&t, 3, at(3.7)),
            "not presenting: nothing changes"
        );
        feed(&mut t, 3, Stream::Runtime, 3.8, 3.9, 0.010);
        f.update(&t, Some(3), at(5.2));
        assert_eq!(f.history().len(), 110);
        assert!(
            f.history()
                .frames
                .iter()
                .all(|&(_, ms, _)| (ms - 10.0).abs() < 1e-3)
        );
        // A kernel stream that takes over when the runtime's stops starts over.
        feed(&mut t, 3, Stream::History, 8.0, 12.0, 0.0125);
        f.update(&t, Some(3), at(12.0));
        assert!(f.history().len() < 300);
        assert!(
            f.history()
                .frames
                .iter()
                .all(|&(_, ms, _)| (ms - 12.5).abs() < 1e-3)
        );
    }

    #[test]
    fn frames_the_tracker_let_go_of_are_a_break_not_a_frame() {
        let mut t = PresentTracker::new(HZ);
        let mut f = FrameTimes::with_capacity(1000, HZ);
        feed(&mut t, 4, Stream::Runtime, 0.0, 2.0, 0.010);
        f.update(&t, Some(4), at(2.0));
        let before = f.history().len();
        // Not asked for 6 s; the tracker only keeps the last 3 s.
        feed(&mut t, 4, Stream::Runtime, 2.01, 8.0, 0.010);
        f.update(&t, Some(4), at(8.0));
        let times: Vec<f32> = f.history().frames.iter().map(|&(_, ms, _)| ms).collect();
        assert!(times.len() > before);
        assert!(
            times.iter().all(|&ms| (ms - 10.0).abs() < 1e-3),
            "no made-up long frame"
        );
    }

    /// What looking four times a second, as the service does, took of presents at
    /// `times` (seconds, in order) of program 7, while `front` says which program is in
    /// front: every frame time, a tally of them, and the lows and the graph at the end.
    struct Looked {
        news: Vec<f32>,
        tally: crate::Tally,
        lows: Option<Lows>,
        graph: Option<FrameGraph>,
    }

    fn look(presents: &[(f64, u32)], front: impl Fn(f64) -> u32) -> Looked {
        let mut t = PresentTracker::new(HZ);
        let mut f = FrameTimes::new(HZ);
        let (mut news, mut tally) = (Vec::new(), crate::Tally::default());
        let end = presents.last().map_or(0.0, |p| p.0) + SETTLE + 0.5;
        let (mut i, mut now) = (0, 0.0);
        while now < end {
            now += 0.25;
            while i < presents.len() && presents[i].0 <= now {
                t.record(presents[i].1, Stream::Runtime, at(presents[i].0));
                i += 1;
            }
            t.prune(at(now));
            f.update(&t, Some(front(now)), at(now));
            news.extend_from_slice(f.news());
            tally.add(crate::News::Doubtful { times: f.news(), doubtful: f.doubtful() });
        }
        Looked { news, tally, lows: f.lows(), graph: f.graph() }
    }

    fn of_7(times: &[f64]) -> Vec<(f64, u32)> {
        times.iter().map(|&s| (s, 7)).collect()
    }

    /// `rendered` frames a second from 1 s for `seconds`, each handed over as `each(i)`
    /// presents `apart` seconds apart (frame generation with the card spacing them).
    fn rounds(rendered: f64, seconds: f64, apart: f64, each: impl Fn(usize) -> usize) -> Vec<f64> {
        let mut out = Vec::new();
        for i in 0..(rendered * seconds) as usize {
            for k in 0..each(i) {
                out.push(1.0 + i as f64 / rendered + k as f64 * apart);
            }
        }
        out
    }

    fn near(a: f32, b: f64, part: f64) -> bool {
        (f64::from(a) / b - 1.0).abs() <= part
    }

    #[test]
    fn frame_generation_s_rounds_are_shared_out_evenly() {
        let dynamic = |i: usize| [4, 5, 6, 5, 4][(i / 60 / 3).min(4)];
        let cases: [(Vec<f64>, f64); 6] = [
            (rounds(60.0, 15.0, 0.0005, |_| 2), 120.0),
            (rounds(60.0, 15.0, 0.0005, |_| 3), 180.0),
            (rounds(60.0, 15.0, 0.0005, |_| 4), 240.0),
            (rounds(60.0, 15.0, 0.0005, |_| 6), 360.0),
            (rounds(60.0, 15.0, 0.0014, |_| 4), 240.0),
            (rounds(60.0, 15.0, 0.0005, dynamic), 240.0),
        ];
        for (n, (times, fps)) in cases.into_iter().enumerate() {
            let l = look(&of_7(&times), |_| 7);
            let lows = l.lows.expect("lows");
            // The last 10 s of the dynamic case: 4, 5 and 4 frames a round.
            let least = if n == 5 { 240.0 } else { fps };
            assert!(near(lows.low_1, least, 0.02) && near(lows.low_01, least, 0.02), "case {n}: {lows:?}");
            let heights = l.graph.expect("graph").heights();
            assert!(heights.iter().all(|h| (0.4..=0.6).contains(h)), "case {n}: {heights:?}");
            let record = l.tally.lows().expect("record");
            assert!(record.low_01 > 0.9 * 240.0_f32.min(fps as f32), "case {n}: {record:?}");
            // The time stays the time: the shares add up to what passed.
            let total: f64 = l.news.iter().map(|&ms| f64::from(ms)).sum();
            let passed = (times[times.len() - 1] - times[0]) * 1000.0;
            assert!(total <= passed + 0.1 && total > passed - 20.0, "case {n}: {total} of {passed} ms");
        }
    }

    /// Uneven frames: 5 to 9 ms, and every 2 s a stutter of 60 ms with a frame 1 ms
    /// after it.
    fn uneven(seconds: f64) -> Vec<f64> {
        let mut x = 0x9e37_79b9_7f4a_7c15u64;
        let (mut s, mut out, mut next_stutter) = (1.0, Vec::new(), 3.0);
        while s < 1.0 + seconds {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            s += 0.005 + 0.004 * (x >> 40) as f64 / (1u64 << 24) as f64;
            if s > next_stutter {
                s += 0.060;
                out.push(s);
                s += 0.001;
                next_stutter += 2.0;
            }
            out.push(s);
        }
        out
    }

    #[test]
    fn real_stutter_stays_with_and_without_frame_generation() {
        // Without frame generation every frame's time is the time since the one before,
        // exactly as before: also the stutters, and the quick frame after each.
        let times = uneven(15.0);
        let l = look(&of_7(&times), |_| 7);
        let raw: Vec<f32> = times.windows(2).map(|w| ((at(w[1]) - at(w[0])) as f64 * 1000.0 / HZ as f64) as f32).collect();
        assert!(l.news.len() > 2000 && l.news.len() <= raw.len());
        assert_eq!(&raw[..l.news.len()], &l.news[..]);
        assert!(l.lows.expect("lows").low_01 < 1000.0 / 55.0);
        // With frame generation (4 frames a round, 60 rendered) a rendered frame 40 ms
        // late every 2 s: its round's four frames are each a quarter of it long.
        let mut times = rounds(60.0, 15.0, 0.0005, |_| 4);
        for (i, s) in times.iter_mut().enumerate() {
            *s += 0.040 * (i / 4 / 120) as f64;
        }
        let lows = look(&of_7(&times), |_| 7).lows.expect("lows");
        let late = 1000.0 / ((1000.0 / 60.0 + 40.0) / 4.0);
        assert!(near(lows.low_01, late, 0.03), "{lows:?}, {late}");
        assert!(lows.low_1 < 100.0 && lows.low_1 > 70.0, "{lows:?}");
    }

    #[test]
    fn frame_generation_switched_on_and_off() {
        // 60 rendered: 4 s without, 4 s with 4 frames a round, 4 s without, 4 s with 3.
        let times = rounds(60.0, 16.0, 0.0005, |i| [1, 4, 1, 3][i / 240]);
        let l = look(&of_7(&times), |_| 7);
        let (plain, four, three) = (1000.0 / 60.0, 1000.0 / 240.0, 1000.0 / 180.0);
        let odd: Vec<f32> = l.news.iter().copied().filter(|&ms| ![plain, four, three].iter().any(|&e| near(ms, e, 0.01))).collect();
        // Only where it switches: the frames of the first round, the first frame after
        // the last.
        assert!(odd.len() <= 4 + 1 + 3, "{odd:?}");
        for (e, n) in [(plain, 2 * 240), (four, 4 * 240), (three, 3 * 240)] {
            assert!(l.news.iter().filter(|&&ms| near(ms, e, 0.01)).count() > n - 20, "{e}");
        }
        let heights = l.graph.expect("graph").heights();
        assert!(heights.iter().all(|h| (0.4..=0.6).contains(h)), "{heights:?}");
    }

    #[test]
    fn after_alt_tab_only_the_frames_from_coming_back_count() {
        // A game at 120 fps; from 10 s to 20 s another program is in front, and the
        // game draws 30 a second behind it. That program presents 60 a second itself,
        // or nothing (a browser presents from another process).
        for other_presents in [true, false] {
            let mut presents = of_7(&(0..1200).map(|i| 1.0 + i as f64 / 120.0).collect::<Vec<_>>());
            presents.extend((1..300).map(|i| (11.0 + i as f64 / 30.0, 7)));
            presents.extend((0..1200).map(|i| (21.0 + i as f64 / 120.0, 7)));
            if other_presents {
                presents.extend((0..600).map(|i| (11.0 + i as f64 / 60.0, 9)));
            }
            presents.sort_by(|a, b| a.0.total_cmp(&b.0));
            let front = |now: f64| if (11.0..21.0).contains(&now) { 9 } else { 7 };
            let mut t = PresentTracker::new(HZ);
            let mut f = FrameTimes::new(HZ);
            let (mut i, mut now) = (0, 0.0);
            let mut seen = Vec::new();
            while now < 24.0 {
                now += 0.25;
                while i < presents.len() && presents[i].0 <= now {
                    t.record(presents[i].1, Stream::Runtime, at(presents[i].0));
                    i += 1;
                }
                t.prune(at(now));
                f.update(&t, Some(front(now)), at(now));
                if front(now) == 7 && now > 21.0 {
                    seen.extend_from_slice(f.news());
                    if let Some(l) = f.lows() {
                        assert!(near(l.low_01, 120.0, 0.01), "at {now} s: {l:?}");
                    }
                }
            }
            assert!(!seen.is_empty() && seen.iter().all(|&ms| near(ms, 1000.0 / 120.0, 0.01)), "{seen:?}");
            assert!(f.lows().is_some());
        }
    }

    #[test]
    fn rounds_that_cannot_be_told_leave_the_lows_and_the_graph_out() {
        // Three rounds of two, then five single frames, over and over: never enough
        // rounds in a row to be frame generation, too many to be a game's stutter.
        let times = rounds(60.0, 15.0, 0.0005, |i| if i % 8 < 3 { 2 } else { 1 });
        let l = look(&of_7(&times), |_| 7);
        assert_eq!((l.lows, l.graph), (None, None));
        assert_eq!(l.tally.lows(), None);
        assert!(l.tally.fps().is_some());
    }

    impl FrameTimes {
        /// Updates and says whether nothing was taken.
        fn update_is_quiet(&mut self, t: &PresentTracker, pid: u32, now: u64) -> bool {
            let before = (self.history.len(), self.last, self.source);
            self.update(t, Some(pid), now);
            before == (self.history.len(), self.last, self.source)
        }
    }
}
