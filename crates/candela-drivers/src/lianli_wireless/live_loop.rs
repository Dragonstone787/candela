//! Repeating lighting as one upload: every live frame to a wireless cluster costs
//! a whole radio upload (at most about five a second), but the fans can play an
//! uploaded animation of many frames on their own, in step with the controller's
//! RF clock. When the lighting comes from an effect that repeats (a rainbow wave,
//! breathing), the engine hands over one exact cycle of it ([`Cycle::exact`]),
//! which goes up as a loop at once. Otherwise the live frames are recorded, and
//! once they repeat, one period of them goes up. An unchanged frame isn't handed
//! over again, so a pause in the frames is the lighting standing still, and part
//! of what repeats (a blink's dark half). Either way the fans play the loop
//! smoothly until the frames stop matching it (another effect, a game's flash) and
//! live uploads take over again.
//!
//! Ported from lian-li-linux (<https://github.com/sgtaziz/lian-li-linux>, commit
//! 09b7ffecc8, MIT, see `mod.rs` for the licence):
//! `crates/lianli-daemon/src/controllers/rgb/live_loop.rs` (the recorder, the
//! period search and the phase alignment) and `live_wireless.rs` (holding,
//! breaking and fitting a loop), adapted to frames of raw wire bytes.

use candela_core::engine::{SEAMLESS_LEAST_S, seamless_least};
use candela_core::{Color, Rgb};
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// One frame: R, G, B per LED, in wire order.
pub(crate) type Frame = Arc<[u8]>;

/// The grid the live frames are resampled onto (20 a second).
pub(crate) const SLOT: Duration = Duration::from_millis(50);
/// Shortest and longest period searched, in slots (0.5 s to 12 s).
const MIN_PERIOD: usize = 10;
const MAX_PERIOD: usize = 240;
const HISTORY: usize = 2 * MAX_PERIOD;
/// No frame for this long: the lighting stands still (an unchanged frame isn't
/// handed over again). The frames aren't searched for a period until they come
/// again, and a loop found in them is held against the last one (see
/// `Radio::check_still`).
pub(crate) const STALL: Duration = Duration::from_millis(500);
/// Slots compared per lag.
const SAMPLES: usize = 24;
const MATCH_TOLERANCE: f32 = 3.0;
/// How far a colour byte may be off for two loops to count as the same: the
/// engine works an unchanged cycle out again with a step of rounding here and
/// there, which isn't worth uploading anew.
const SAME_FRAMES: u8 = 2;
const MIN_CONTRAST: f32 = 12.0;
const CONTRAST_RATIO: f32 = 4.0;
/// One RF clock tick of the controller.
const RF_TICK_NANOS: i128 = 625_000;

/// How far frames may differ from the loop before it counts as broken, and how
/// many such frames in a row break it.
const MIN_BREAK_DISTANCE: f32 = 10.0;
const BREAK_STRIKES: u8 = 3;
/// Frames in a row a little off (the loop drifts from the stream) before it is
/// fitted again, at most every [`RELOCK_INTERVAL`].
const DRIFT_STRIKES: u8 = 10;
pub(crate) const RELOCK_INTERVAL: Duration = Duration::from_secs(5);
/// A loop's frames are at most this far apart; slower loops aren't uploaded.
pub(crate) const MAX_LOOP_INTERVAL: Duration = Duration::from_millis(200);
/// A loop may use every slot, or every second, third or fourth, to fit.
pub(crate) const MAX_LOOP_DIVISOR: usize = 4;
/// The parts, in seconds, a seamless loop over nothing that comes round may be cut
/// to, keeping all its frames, when the fans can't hold all of it: the longest that
/// fits, down to [`SEAMLESS_LEAST_S`].
const SEAMLESS_PARTS_S: [f64; 6] = [15.0, 10.0, 7.5, 5.0, 4.0, SEAMLESS_LEAST_S];
/// A lap of a seamless loop that doesn't fit even with its frames thinned out is cut
/// to its first half, quarter, ..., but not below this.
const SHORTEST_SEAMLESS: Duration = Duration::from_secs(2);

/// How the parts of a seamless loop begin, as the engine gives them (see
/// [`LightCycle`](candela_core::LightCycle)): its first frames as drawn, and the
/// first frames of its shortest part as a loop of its own. Empty: a part starts
/// with the loop's own frames.
#[derive(Clone, Debug, Default)]
pub struct Starts {
    pub unfaded: Vec<Frame>,
    pub shortest: Vec<Frame>,
}

/// Live frames resampled onto a fixed grid with sample-and-hold.
#[derive(Clone, Debug)]
pub(crate) struct Recorder {
    origin: Instant,
    slots: VecDeque<Frame>,
    emitted: u64,
    latest: Option<Frame>,
    last_input: Option<Instant>,
}

/// One period of a repeating stream, played back from `start` over `period`.
#[derive(Clone, Debug)]
pub(crate) struct Cycle {
    pub frames: Vec<Frame>,
    pub start: Instant,
    pub period: Duration,
    pub tolerance: f32,
    /// A seamless loop of lighting that never repeats (the engine's, see
    /// [`Cycle::seamless`]): its phase doesn't matter, and the live frames, which
    /// go on differently, aren't held against it.
    pub seamless: bool,
}

/// The frames' colour at `at`, from `recent` (frames and the moments they were
/// handed over, oldest first): between two frames, a blend of them by where `at`
/// falls; before the first, the first; after the last, the last.
pub(crate) fn frame_at(recent: &VecDeque<(Instant, Frame)>, at: Instant) -> Option<Vec<u8>> {
    let after = recent.iter().position(|(t, _)| *t > at);
    let (before, next) = match after {
        Some(0) => return recent.front().map(|(_, f)| f.to_vec()),
        Some(i) => (&recent[i - 1], &recent[i]),
        None => return recent.back().map(|(_, f)| f.to_vec()),
    };
    let span = (next.0 - before.0).as_secs_f32();
    let k = if span > 0.0 { (at - before.0).as_secs_f32() / span } else { 1.0 };
    if before.1.len() != next.1.len() {
        return Some(next.1.to_vec());
    }
    Some(
        before
            .1
            .iter()
            .zip(next.1.iter())
            .map(|(&a, &b)| (f32::from(a) + (f32::from(b) - f32::from(a)) * k).round() as u8)
            .collect(),
    )
}

impl Recorder {
    pub fn new() -> Self {
        Self {
            origin: Instant::now(),
            slots: VecDeque::new(),
            emitted: 0,
            latest: None,
            last_input: None,
        }
    }

    /// Adds the frame shown from `at` on. The slots since the one before hold
    /// that one, however long ago it came: an unchanged frame isn't handed over
    /// again, so a pause in the frames is the lighting standing still on the
    /// last one (a blink's dark half, breathing that rests at dark), and part of
    /// what repeats.
    pub fn push(&mut self, at: Instant, frame: Frame) {
        let resized = self
            .latest
            .as_ref()
            .is_some_and(|latest| latest.len() != frame.len());
        if resized {
            *self = Self::new();
        }
        if let Some(latest) = &self.latest {
            // Of a pause longer than the history, only the end is kept.
            let behind = at.saturating_duration_since(self.slot_time(self.emitted)).as_nanos() / SLOT.as_nanos();
            if let Some(skip) = u64::try_from(behind).ok().and_then(|b| b.checked_sub(HISTORY as u64)) {
                self.emitted += skip;
            }
            while self.slot_time(self.emitted) < at {
                self.slots.push_back(latest.clone());
                self.emitted += 1;
                if self.slots.len() > HISTORY {
                    self.slots.pop_front();
                }
            }
        } else {
            self.origin = at;
        }
        self.latest = Some(frame);
        self.last_input = Some(at);
    }

    /// Frames are still coming.
    pub fn is_live(&self, now: Instant) -> bool {
        self.last_input
            .is_some_and(|last| now.saturating_duration_since(last) <= STALL)
    }

    fn slot_time(&self, index: u64) -> Instant {
        self.origin + SLOT * u32::try_from(index).unwrap_or(u32::MAX)
    }

    /// The stream's period, if the recent frames repeat: the period whose lag
    /// matches within the stream's own motion, while half of it doesn't.
    pub fn detect(&self) -> Option<Cycle> {
        let count = self.slots.len();
        let longest = (count / 2).min(MAX_PERIOD);
        if longest < MIN_PERIOD {
            return None;
        }
        let motion = self.lag_distance(1, longest, SAMPLES);
        let tolerance = MATCH_TOLERANCE + motion / 2.0;
        let error = |period| self.lag_distance(period, period, SAMPLES);
        let first = (MIN_PERIOD..=longest).find(|&period| {
            let error = error(period);
            error <= tolerance && {
                let contrast = self.lag_distance(period / 2, period, SAMPLES);
                contrast >= MIN_CONTRAST && contrast >= CONTRAST_RATIO * error
            }
        })?;
        let period =
            (first..=(first + 2).min(longest)).min_by(|a, b| error(*a).total_cmp(&error(*b)))?;
        if self.lag_distance(period, period, 1) > tolerance {
            return None;
        }
        // The mean error grows linearly with the phase error, so a V fit recovers
        // the fraction of a slot that whole slots can't express.
        let refined = if period > MIN_PERIOD && period < longest {
            let (before, at, after) = (error(period - 1), error(period), error(period + 1));
            let rise = before.max(after) - at;
            if rise > f32::EPSILON {
                f64::from(((before - after) / (2.0 * rise)).clamp(-0.5, 0.5))
            } else {
                0.0
            }
        } else {
            0.0
        };
        let first_slot = count - period;
        Some(Cycle {
            frames: self.slots.range(first_slot..).cloned().collect(),
            start: self.slot_time(self.emitted - period as u64),
            period: SLOT.mul_f64(period as f64 + refined),
            tolerance,
            seamless: false,
        })
    }

    fn lag_distance(&self, lag: usize, span: usize, samples: usize) -> f32 {
        let count = self.slots.len();
        let step = (span / samples).max(1);
        let (sum, measured) = (count - span..count)
            .step_by(step)
            .fold((0.0, 0u32), |(sum, measured), index| {
                (sum + distance(&self.slots[index], &self.slots[index - lag]), measured + 1)
            });
        sum / measured.max(1) as f32
    }
}

impl Cycle {
    /// One exact cycle of the lighting, as the engine worked it out: `frames`
    /// spread evenly over `period`, the first one showing at `start`. Live frames
    /// match it within the lighting's own motion between two frames.
    pub fn exact(frames: Vec<Frame>, start: Instant, period: Duration) -> Self {
        let count = frames.len();
        let motion = if count < 2 {
            0.0
        } else {
            (0..count).map(|i| distance(&frames[i], &frames[(i + 1) % count])).sum::<f32>() / count as f32
        };
        Self {
            frames,
            start,
            period,
            tolerance: MATCH_TOLERANCE + motion / 2.0,
            seamless: false,
        }
    }

    /// The engine's seamless loop of lighting that never repeats (fire,
    /// twinkling): `frames` spread evenly over `period`, its last frame leading
    /// into its first; `starts` and `lap` as in
    /// [`LightCycle`](candela_core::LightCycle).
    /// Smooth first, long second, to fit the fans' memory
    /// ([`MAX_COMPRESSED`](super::protocol::MAX_COMPRESSED) bytes compressed):
    /// - all of it, or the longest part that fits with every frame, down to its
    ///   shortest ([`seamless_least`]): whole laps, or one of [`SEAMLESS_PARTS_S`];
    /// - else that shortest part thinned out, its frames at most
    ///   [`MAX_LOOP_INTERVAL`] apart;
    /// - else fewer whole laps thinned out, down to one;
    /// - else the first half, quarter, ... of a lap, down to [`SHORTEST_SEAMLESS`];
    ///
    /// a part with the frames after it faded into its start. `None` when nothing fits.
    pub fn seamless(frames: Vec<Frame>, starts: Starts, period: Duration, lap: Option<Duration>) -> Option<Self> {
        let total = frames.len();
        if total < 2 || period.is_zero() {
            return None;
        }
        let each = period.as_secs_f64() / total as f64;
        let frames_of = |seconds: f64| ((seconds / each).round() as usize).clamp(2, total);
        let length = |part: usize| period.mul_f64(part as f64 / total as f64);
        let least = seamless_least(lap.map(|l| l.as_secs_f64())).min(period.as_secs_f64());
        let shortest = frames_of(least);
        let part = |part: usize| {
            if part == total {
                frames.clone()
            } else if part == shortest && !starts.shortest.is_empty() && starts.shortest.len() <= part {
                starts.shortest.iter().chain(&frames[starts.shortest.len()..part]).cloned().collect()
            } else {
                refaded(&frames, &starts.unfaded, part)
            }
        };
        let laps = |from: f64, to: f64| -> Vec<f64> {
            let lap = lap.map_or(1.0, |l| l.as_secs_f64());
            let (from, to) = (((from / lap) + 1e-6).floor() as usize, ((to / lap) + 1e-6).floor() as usize);
            (to.max(1)..=from).rev().map(|k| k as f64 * lap).collect()
        };
        let lengths: Vec<f64> = match lap {
            Some(_) => laps(period.as_secs_f64(), least),
            None => std::iter::once(period.as_secs_f64())
                .chain(SEAMLESS_PARTS_S.iter().copied().filter(|&s| s < period.as_secs_f64() - 1e-6 && s >= least))
                .collect(),
        };
        for seconds in lengths {
            let count = frames_of(seconds);
            let these = part(count);
            if length(count) / count as u32 <= MAX_LOOP_INTERVAL && seamless_upload(&these, length(count)).is_ok() {
                return Some(Self { frames: these, start: Instant::now(), period: length(count), tolerance: 0.0, seamless: true });
            }
        }
        if let Some(cycle) = Self::fitted(part(shortest), length(shortest)) {
            return Some(cycle);
        }
        if lap.is_some() {
            for seconds in laps(least, 0.0).into_iter().skip(1) {
                let count = frames_of(seconds);
                if let Some(cycle) = Self::fitted(part(count), length(count)) {
                    return Some(cycle);
                }
            }
        }
        let mut count = frames_of(lap.map_or(least, |l| l.as_secs_f64().min(least))) / 2;
        while lap.is_some() && count >= 2 && length(count) >= SHORTEST_SEAMLESS {
            if let Some(cycle) = Self::fitted(part(count), length(count)) {
                return Some(cycle);
            }
            count /= 2;
        }
        None
    }

    /// A seamless loop of all of `frames`, thinned out to fit.
    fn fitted(frames: Vec<Frame>, period: Duration) -> Option<Self> {
        let total = frames.len();
        let fewest = ((period.as_secs_f64() / MAX_LOOP_INTERVAL.as_secs_f64()).ceil() as usize).max(2);
        let fits = |count: usize| seamless_upload(&blended(&frames, count), period).is_ok();
        if total < fewest {
            return None;
        }
        // The most frames that fit: the compressed size grows with the count.
        let count = if fits(total) {
            total
        } else if !fits(fewest) {
            return None;
        } else {
            let (mut lo, mut hi) = (fewest, total);
            while hi - lo > 1 {
                let mid = (lo + hi) / 2;
                if fits(mid) { lo = mid } else { hi = mid }
            }
            lo
        };
        Some(Self {
            frames: blended(&frames, count),
            start: Instant::now(),
            period,
            tolerance: 0.0,
            seamless: true,
        })
    }

    /// The same cycle, started again where the live frame `frame`, shown at `at`,
    /// stands in it: for when the live lighting and the loop drifted apart.
    pub fn rephased(&self, at: Instant, frame: &[u8]) -> Self {
        let count = self.frames.len().max(1);
        let index = self
            .frames
            .iter()
            .enumerate()
            .map(|(i, f)| (i, distance(f, frame)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map_or(0, |(i, _)| i);
        let into = self.period.mul_f64(index as f64 / count as f64);
        Self {
            start: at.checked_sub(into).unwrap_or(at),
            ..self.clone()
        }
    }

    /// Whether `other` is this cycle: the same frames (but for rounding, see
    /// [`same_frames`]) over the same period, in the same phase (within half a
    /// frame).
    pub fn same_as(&self, other: &Cycle) -> bool {
        let count = self.frames.len();
        if count == 0 || !same_frames(&self.frames, &other.frames) {
            return false;
        }
        let period = self.period.as_secs_f64();
        if (period - other.period.as_secs_f64()).abs() > 1e-3 {
            return false;
        }
        let offset = if other.start >= self.start {
            (other.start - self.start).as_secs_f64()
        } else {
            -(self.start - other.start).as_secs_f64()
        };
        let laps = offset / period;
        (laps - laps.round()).abs() * (count as f64) < 0.5
    }

    /// Distance from a live frame to the nearest loop frame around its phase,
    /// which absorbs arrival jitter of about one frame.
    pub fn distance(&self, at: Instant, frame: &[u8]) -> f32 {
        let count = self.frames.len() as u64;
        let position = at.saturating_duration_since(self.start).as_secs_f64()
            / self.period.as_secs_f64()
            * count as f64;
        let index = position as u64 % count;
        [count - 1, 0, 1]
            .into_iter()
            .map(|offset| distance(&self.frames[((index + offset) % count) as usize], frame))
            .fold(f32::MAX, f32::min)
    }

    /// `count` frames spread evenly over the period (of a seamless loop: as
    /// they are, [`Cycle::seamless`] fitted them).
    pub fn resampled(&self, count: usize) -> Vec<Frame> {
        if self.seamless {
            return blended(&self.frames, count);
        }
        let available = self.frames.len();
        (0..count)
            .map(|index| self.frames[index * available / count].clone())
            .collect()
    }
}

/// The first `part` frames of the seamless loop `frames` as a loop of their own: the
/// frames that follow them faded into its first ones as drawn (`unfaded`, one for
/// each frame of the fade), in linear light as the engine fades its loop's end into
/// its start (the loop goes on from its last frame into its first).
pub(crate) fn refaded(frames: &[Frame], unfaded: &[Frame], part: usize) -> Vec<Frame> {
    let total = frames.len();
    let fade = unfaded.len().min(part);
    (0..part)
        .map(|i| {
            if i >= fade {
                return frames[i].clone();
            }
            let k = i as f32 / fade as f32;
            let after = &frames[(part + i) % total];
            let mut out = unfaded[i].to_vec();
            for (o, a) in out.chunks_exact_mut(3).zip(after.chunks_exact(3)) {
                let to = Color::from_rgb8(Rgb::new(o[0], o[1], o[2]));
                let c = Color::from_rgb8(Rgb::new(a[0], a[1], a[2])).lerp(to, k).to_rgb8();
                o.copy_from_slice(&[c.r, c.g, c.b]);
            }
            out.into()
        })
        .collect()
}

/// `count` frames spread evenly over a loop of `frames`, each a blend of the two
/// it falls between (the last and the first are neighbours too).
pub(crate) fn blended(frames: &[Frame], count: usize) -> Vec<Frame> {
    let total = frames.len();
    if count == total || total == 0 {
        return frames.to_vec();
    }
    (0..count)
        .map(|i| {
            let at = i as f64 * total as f64 / count as f64;
            let (a, b) = (&frames[at as usize % total], &frames[(at as usize + 1) % total]);
            let k = at.fract() as f32;
            if k == 0.0 {
                return a.clone();
            }
            a.iter().zip(b.iter()).map(|(&x, &y)| (f32::from(x) + (f32::from(y) - f32::from(x)) * k).round() as u8).collect()
        })
        .collect()
}

/// The upload of a seamless loop: `frames` evenly over `period`, from frame 0
/// (its phase doesn't matter).
pub(crate) fn seamless_upload(frames: &[Frame], period: Duration) -> Result<super::protocol::Upload, String> {
    let interval_hundredths = (period.as_secs_f64() / frames.len().max(1) as f64 * 160_000.0).round() as u32;
    let refs: Vec<&[u8]> = frames.iter().map(|f| &f[..]).collect();
    super::protocol::Upload::animation(&refs, interval_hundredths)
}

/// Rotates a loop so the device, which shows frame
/// `ticks * 100 / interval_hundredths % len` of the RF master clock, shows
/// `frames[0]` at `start`. `clock`: the master's tick count, read at that moment.
pub(crate) fn phase_aligned(
    frames: &[Frame],
    start: Instant,
    interval_hundredths: u32,
    clock: (u32, Instant),
) -> Vec<Frame> {
    let (ticks, sampled) = clock;
    let offset = if start >= sampled {
        (start - sampled).as_nanos() as i128
    } else {
        -((sampled - start).as_nanos() as i128)
    };
    let start_ticks = (i128::from(ticks) + offset / RF_TICK_NANOS).rem_euclid(1 << 32) as u64;
    let shift = start_ticks * 100 / u64::from(interval_hundredths.max(1)) % frames.len().max(1) as u64;
    let mut aligned = frames.to_vec();
    aligned.rotate_right(shift as usize);
    aligned
}

/// Whether two loops have the same frames, every colour byte within
/// [`SAME_FRAMES`] of the other's.
pub(crate) fn same_frames(a: &[Frame], b: &[Frame]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| x.abs_diff(*y) <= SAME_FRAMES))
}

/// Mean difference per colour byte.
fn distance(a: &[u8], b: &[u8]) -> f32 {
    let sum: u32 = a.iter().zip(b).map(|(x, y)| u32::from(x.abs_diff(*y))).sum();
    sum as f32 / a.len().max(1) as f32
}

/// What a loop's live frames say.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    Holding,
    Drifting,
    Broken,
}

/// A loop the fans play, and how well the live frames still match it.
#[derive(Clone, Debug)]
pub(crate) struct Locked {
    pub cycle: Cycle,
    pub since: Instant,
    /// The engine's exact cycle, not one found in the live frames.
    pub exact: bool,
    /// Frames in the uploaded loop.
    pub frames: usize,
    strikes: u8,
    drift: u8,
    pub relock_failures: u8,
}

impl Locked {
    pub fn new(cycle: Cycle, since: Instant) -> Self {
        Self {
            frames: cycle.frames.len(),
            cycle,
            since,
            exact: false,
            strikes: 0,
            drift: 0,
            relock_failures: 0,
        }
    }

    /// Compares a live frame with what the loop shows at `at`.
    pub fn observe(&mut self, at: Instant, frame: &[u8]) -> Verdict {
        if self.cycle.seamless {
            // The live frames go on differently: only the engine ends it.
            return Verdict::Holding;
        }
        let distance = self.cycle.distance(at, frame);
        let tolerance = self.cycle.tolerance;
        if distance > MIN_BREAK_DISTANCE.max(3.0 * tolerance) {
            self.strikes += 1;
            return if self.strikes >= BREAK_STRIKES {
                Verdict::Broken
            } else {
                Verdict::Holding
            };
        }
        self.strikes = 0;
        self.drift = if distance > 1.5 * tolerance {
            self.drift.saturating_add(1)
        } else {
            0
        };
        if self.drift >= DRIFT_STRIKES {
            Verdict::Drifting
        } else {
            Verdict::Holding
        }
    }

    /// The loop has drifted for a while: fit it again.
    pub fn wants_relock(&self, now: Instant) -> bool {
        self.drift >= DRIFT_STRIKES && now >= self.since + RELOCK_INTERVAL
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FPS: f64 = 60.0;

    fn hue(position: f64) -> [u8; 3] {
        let h = position.rem_euclid(1.0) * 6.0;
        let x = 1.0 - ((h % 2.0) - 1.0).abs();
        let (r, g, b) = match h as u32 {
            0 => (1.0, x, 0.0),
            1 => (x, 1.0, 0.0),
            2 => (0.0, 1.0, x),
            3 => (0.0, x, 1.0),
            4 => (x, 0.0, 1.0),
            _ => (1.0, 0.0, x),
        };
        [(r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8]
    }

    pub(crate) fn wave(seconds: f64, period: f64) -> Frame {
        (0..48)
            .flat_map(|led| hue(led as f64 / 48.0 + seconds / period))
            .collect::<Vec<u8>>()
            .into()
    }

    fn feed(recorder: &mut Recorder, origin: Instant, seconds: f64, mut frame: impl FnMut(f64) -> Frame) {
        for step in 0..(seconds * FPS) as u32 {
            let elapsed = f64::from(step) / FPS;
            let delivery = Duration::from_millis(u64::from(step * 7 % 9));
            recorder.push(origin + Duration::from_secs_f64(elapsed) + delivery, frame(elapsed));
        }
    }

    #[test]
    fn locks_onto_a_fractional_period_and_predicts_the_stream() {
        let origin = Instant::now();
        let mut recorder = Recorder::new();
        feed(&mut recorder, origin, 9.0, |t| wave(t, 3.27));
        let cycle = recorder.detect().expect("periodic stream");
        assert!((cycle.period.as_secs_f64() - 3.27).abs() < 0.01, "{:?}", cycle.period);
        assert_eq!(cycle.frames.len(), 65);
        for step in 0..120 {
            let elapsed = 9.0 + f64::from(step) / 7.0;
            let at = origin + Duration::from_secs_f64(elapsed);
            assert!(cycle.distance(at, &wave(elapsed, 3.27)) <= cycle.tolerance);
        }
        let changed: Vec<u8> = wave(9.0, 3.27).chunks(3).flat_map(|c| [c[2], c[0], c[1]]).collect();
        assert!(cycle.distance(origin + Duration::from_secs(9), &changed) > 4.0 * cycle.tolerance);
    }

    #[test]
    fn ignores_streams_that_do_not_repeat() {
        let origin = Instant::now();
        let mut state = 0x2545_f491u32;
        let mut random = Recorder::new();
        feed(&mut random, origin, 25.0, |_| {
            (0..48 * 3)
                .map(|_| {
                    state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    state.to_be_bytes()[0]
                })
                .collect::<Vec<u8>>()
                .into()
        });
        assert!(random.detect().is_none());
        let mut fixed = Recorder::new();
        feed(&mut fixed, origin, 25.0, |_| vec![10u8; 48 * 3].into());
        assert!(fixed.detect().is_none());
        let mut drifting = Recorder::new();
        feed(&mut drifting, origin, 25.0, |t| wave(t * t / 4.0, 30.0));
        assert!(drifting.detect().is_none());
    }

    #[test]
    fn a_pause_in_the_frames_is_the_lighting_standing_still() {
        // Each 2 s lap: a 1 s wave, then a second's rest on its last frame,
        // which isn't handed over again: the frames pause every lap.
        let origin = Instant::now();
        let mut recorder = Recorder::new();
        for step in 0..(9.0 * FPS) as u32 {
            let elapsed = f64::from(step) / FPS;
            let phase = elapsed.rem_euclid(2.0);
            if phase < 1.0 {
                recorder.push(origin + Duration::from_secs_f64(elapsed), wave(phase, 1.0));
            }
        }
        let cycle = recorder.detect().expect("it repeats, rests and all");
        assert!((cycle.period.as_secs_f64() - 2.0).abs() < 0.03, "{:?}", cycle.period);
        assert!(recorder.is_live(origin + Duration::from_millis(8_990)));
        assert!(!recorder.is_live(origin + Duration::from_millis(9_500)), "the frames stopped");
        // A rest longer than the history keeps only its end, and still
        // lighting doesn't repeat.
        let mut recorder = Recorder::new();
        recorder.push(origin, wave(0.0, 1.0));
        recorder.push(origin + Duration::from_secs(3600), wave(0.5, 1.0));
        assert_eq!(recorder.slots.len(), HISTORY);
        assert!(recorder.slots.iter().all(|s| *s == wave(0.0, 1.0)));
        assert!(recorder.detect().is_none());
    }

    #[test]
    fn an_aligned_loop_shows_its_first_frame_at_the_recorded_start() {
        let frames: Vec<Frame> = (0..40u8).map(|value| vec![value; 3].into()).collect();
        let sampled = Instant::now() + Duration::from_secs(5);
        let start = sampled - Duration::from_millis(1_234);
        let interval = 8_000;
        let ticks = 0x1234_5678u32;
        let aligned = phase_aligned(&frames, start, interval, (ticks, sampled));
        let start_ticks = u64::from(ticks) - 1_974;
        for frame in [0u64, 1, 17, 39, 40, 95] {
            let ticks_then = start_ticks + frame * u64::from(interval) / 100;
            let shown = ticks_then * 100 / u64::from(interval) % 40;
            assert_eq!(aligned[shown as usize][0], (frame % 40) as u8);
        }
    }

    #[test]
    fn the_lighting_between_two_frames_is_their_blend() {
        let t0 = Instant::now();
        let ms = |m: u64| t0 + Duration::from_millis(m);
        let mut recent = VecDeque::new();
        assert_eq!(frame_at(&recent, t0), None);
        recent.push_back((ms(0), Frame::from(vec![0u8, 100, 200])));
        recent.push_back((ms(50), Frame::from(vec![100u8, 100, 0])));
        assert_eq!(frame_at(&recent, ms(0)).unwrap(), [0, 100, 200]);
        assert_eq!(frame_at(&recent, ms(10)).unwrap(), [20, 100, 160]);
        assert_eq!(frame_at(&recent, ms(50)).unwrap(), [100, 100, 0]);
        assert_eq!(frame_at(&recent, ms(500)).unwrap(), [100, 100, 0], "after the last: the last");
        assert_eq!(frame_at(&recent, t0 - Duration::from_millis(5)).unwrap(), [0, 100, 200]);
    }

    #[test]
    fn an_exact_cycle_knows_itself_and_starts_again_where_the_lighting_stands() {
        let start = Instant::now();
        let frames: Vec<Frame> = (0..40).map(|k| wave(f64::from(k) * 0.05, 2.0)).collect();
        let cycle = Cycle::exact(frames.clone(), start, Duration::from_secs(2));
        // The wave moves a little between frames: the tolerance allows that much.
        assert!(cycle.tolerance > MATCH_TOLERANCE);
        let lap = Cycle::exact(frames.clone(), start + Duration::from_secs(4), Duration::from_secs(2));
        assert!(cycle.same_as(&lap), "two laps later is the same loop");
        let shifted = Cycle::exact(frames.clone(), start + Duration::from_millis(300), Duration::from_secs(2));
        assert!(!cycle.same_as(&shifted), "out of phase");
        let other = Cycle::exact(frames.iter().rev().cloned().collect(), start, Duration::from_secs(2));
        assert!(!cycle.same_as(&other));
        // Worked out again, a step of rounding off here and there: still the same.
        let nudge = |by: i16| -> Vec<Frame> {
            frames.iter().map(|f| f.iter().map(|&b| (i16::from(b) + by).clamp(0, 255) as u8).collect::<Vec<u8>>().into()).collect()
        };
        assert!(cycle.same_as(&Cycle::exact(nudge(1), start, Duration::from_secs(2))));
        assert!(cycle.same_as(&Cycle::exact(nudge(-2), start, Duration::from_secs(2))));
        assert!(!cycle.same_as(&Cycle::exact(nudge(6), start, Duration::from_secs(2))), "changed lighting");
        // The live lighting shows frame 10 at `at`: the cycle started 0.5 s before.
        let at = start + Duration::from_secs(7);
        let again = cycle.rephased(at, &frames[10]);
        assert_eq!(again.start, at - Duration::from_millis(500));
        assert!(again.distance(at + Duration::from_millis(250), &frames[15]) < 0.5);
    }

    /// A loop's first second (20 frames) as its frames as drawn.
    fn unfaded(frames: &[Frame]) -> Starts {
        Starts { unfaded: frames[..20.min(frames.len())].to_vec(), shortest: Vec::new() }
    }

    #[test]
    fn a_seamless_loop_is_thinned_out_to_fit_and_joins_up() {
        // Noise compresses badly: 60 frames of it for 4 fans don't fit.
        let mut x = 0x2545_F491_4F6C_DD1Du64;
        let mut noise = || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 32) as u8
        };
        let frames: Vec<Frame> = (0..60).map(|_| (0..528).map(|_| noise()).collect::<Vec<u8>>().into()).collect();
        let cycle = Cycle::seamless(frames.clone(), unfaded(&frames), Duration::from_secs(3), None).unwrap();
        let n = cycle.frames.len();
        assert!((15..60).contains(&n), "{n}");
        assert!(seamless_upload(&cycle.frames, cycle.period).is_ok());
        assert!(seamless_upload(&blended(&frames, n + 1), cycle.period).is_err(), "the most that fit");
        // Too little time between frames even then: no loop.
        assert!(Cycle::seamless(frames[..10].to_vec(), Starts::default(), Duration::from_secs(3), None).is_none());
        // Thinning blends neighbours, the last into the first too.
        let ramp: Vec<Frame> = (0..4u8).map(|k| vec![k * 60; 3].into()).collect();
        let thin = blended(&ramp, 3);
        assert_eq!(thin.iter().map(|f| f[0]).collect::<Vec<_>>(), [0, 80, 160]);
        assert_eq!(blended(&ramp, 8)[7][0], 90, "half-way from the last back to the first");
        // Live frames never break it.
        let mut locked = Locked::new(cycle, Instant::now());
        for _ in 0..10 {
            assert_eq!(locked.observe(Instant::now(), &[255; 528]), Verdict::Holding);
        }
    }

    #[test]
    fn a_long_seamless_loop_too_big_for_the_fans_keeps_its_pace_in_a_shorter_part() {
        let mut x = 0x2545_F491_4F6C_DD1Du64;
        let mut noise = || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 32) as u8
        };
        let sparse = |noise: &mut dyn FnMut() -> u8, n: usize, every: usize| -> Vec<Frame> {
            (0..n).map(|_| (0..528).map(|i| if i % every == 0 { noise() } else { 0 }).collect::<Vec<u8>>().into()).collect()
        };
        // 10 s at 20 frames a second, a sixteenth of each frame noise: all of it doesn't
        // fit, a shorter part with every frame does, rather than all of it thinned out.
        let frames = sparse(&mut noise, 200, 16);
        assert!(seamless_upload(&frames, Duration::from_secs(10)).is_err());
        let cycle = Cycle::seamless(frames.clone(), unfaded(&frames), Duration::from_secs(10), None).unwrap();
        let n = cycle.frames.len();
        assert_eq!(cycle.period / n as u32, Duration::from_millis(50), "every frame");
        assert!([7.5, 5.0, 4.0, 3.0].iter().any(|&s| (cycle.period.as_secs_f64() - s).abs() < 1e-9), "{:?}", cycle.period);
        assert!(seamless_upload(&cycle.frames, cycle.period).is_ok());
        // Over a wave of 4 s a lap: whole laps of it.
        let cycle = Cycle::seamless(frames.clone(), unfaded(&frames), Duration::from_secs(12), Some(Duration::from_secs(4))).unwrap();
        let laps = cycle.period.as_secs_f64() / 4.0;
        assert!((laps - laps.round()).abs() * 4.0 <= 0.06 && laps.round() < 3.0, "{:?}: within a frame", cycle.period);
        // The part's start is faded in from what came after it, so its end leads into it.
        let part = refaded(&frames, &frames[..20], 100);
        assert_eq!(part.len(), 100);
        assert_eq!(part[0], frames[100]);
        let half = |a: u8, b: u8| Color::from_rgb8(Rgb::new(a, 0, 0)).lerp(Color::from_rgb8(Rgb::new(b, 0, 0)), 0.5).to_rgb8().r;
        assert_eq!(part[10][0], half(frames[110][0], frames[10][0]), "half-way, in linear light");
        assert_eq!(part[20..], frames[20..100]);
        // All noise: 3 s thinned out (23 frames, 200 ms apart, are the most) ...
        let full = sparse(&mut noise, 400, 1);
        let cycle = Cycle::seamless(full.clone(), unfaded(&full), Duration::from_secs(20), None).unwrap();
        assert_eq!(cycle.period, Duration::from_secs(3));
        assert!(cycle.frames.len() >= 15);
        // ... and over a wave of 20 s a lap, of which not even all of one fits: the
        // first half of it, a quarter, ... (5 s takes 25 frames, 2.5 s 13).
        let cycle = Cycle::seamless(full.clone(), unfaded(&full), Duration::from_secs(20), Some(Duration::from_secs(20))).unwrap();
        assert_eq!(cycle.period, Duration::from_millis(2500));
    }

    fn ramp_lock(start: Instant) -> Locked {
        let frames = (0..20u8).map(|step| vec![step * 10; 12].into()).collect();
        Locked::new(Cycle { frames, start, period: Duration::from_secs(1), tolerance: 4.0, seamless: false }, start)
    }

    #[test]
    fn a_loop_holds_for_matching_frames_and_breaks_on_a_new_effect() {
        let start = Instant::now();
        let mut locked = ramp_lock(start);
        for step in 0..60u32 {
            let at = start + Duration::from_millis(u64::from(step) * 50);
            let value = (step % 20) as u8 * 10;
            assert_eq!(locked.observe(at, &[value; 12]), Verdict::Holding);
        }
        let at = start + Duration::from_secs(3);
        let red = [255, 0, 0].repeat(4);
        assert_eq!(locked.observe(at, &red), Verdict::Holding);
        assert_eq!(locked.observe(at, &red), Verdict::Holding);
        assert_eq!(locked.observe(at, &red), Verdict::Broken);
    }

    #[test]
    fn a_small_lasting_mismatch_asks_for_a_new_fit_after_a_while() {
        let start = Instant::now();
        let mut locked = ramp_lock(start);
        let mut verdict = Verdict::Holding;
        for step in 0..DRIFT_STRIKES {
            let at = start + Duration::from_millis(u64::from(step) * 50);
            let value = (step % 20) * 10;
            verdict = locked.observe(at, &[value + 21, value, value].repeat(4));
        }
        assert_eq!(verdict, Verdict::Drifting);
        assert!(!locked.wants_relock(start + Duration::from_secs(1)));
        assert!(locked.wants_relock(start + RELOCK_INTERVAL));
        let at = start + Duration::from_millis(500);
        assert_eq!(locked.observe(at, &[100; 12]), Verdict::Holding);
        assert!(!locked.wants_relock(start + RELOCK_INTERVAL));
    }
}
