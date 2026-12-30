//! Recording an installed benchmark: its frames, as the on-screen display's
//! counter sees them (only the program in front is counted), and the card's
//! readings beside them, in slices of half a second. Which slices count is
//! decided at the end ([`Recorder::counted`]): a menu, a loading screen or a test
//! of the processor leaves the card mostly idle, so only what kept it busy does.

use super::installed::Program;
use super::readings::{Gathered, round};
use candela_gputest::coverage::Sample;
use crate::state::lock;
use candela_osd::{News, Tally};
use std::sync::Mutex;

/// The card is taken for busy with the test from this load on, %.
pub const BUSY: f64 = 30.0;
/// A slice counts when its load is at least this share of the recording's high.
const SHARE: f64 = 0.6;
/// Left out at each end of what counts, seconds, in a recording long enough
/// ([`TRIM_FROM`]).
const TRIM_S: f64 = 2.0;
const TRIM_FROM: f64 = 15.0;
/// A recording that counts less than this is none, seconds.
pub const LEAST_S: f64 = 5.0;

/// The frames of the program that is recorded, on their way from the counter's
/// thread to the recording's.
#[derive(Default)]
pub struct Counter(Mutex<Option<Counting>>);

struct Counting {
    program: &'static Program,
    fresh: Fresh,
}

/// What the counter saw since the last look.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fresh {
    /// Each frame's time, ms.
    pub frames: Vec<f32>,
    /// Frames and their time (ms) where the times of each aren't known.
    pub periods: Vec<(u32, u32)>,
    /// How many of `frames` can't be told for sure ([`News::Doubtful`]).
    pub doubtful: usize,
}

impl Fresh {
    pub fn any(&self) -> bool {
        !self.frames.is_empty() || !self.periods.is_empty()
    }

    fn tally(&self, t: &mut Tally) {
        t.add(News::Doubtful { times: &self.frames, doubtful: self.doubtful });
        for &(frames, ms) in &self.periods {
            t.add(News::Period { frames, ms });
        }
    }

    /// The frame rate over these.
    pub fn fps(&self) -> Option<f64> {
        let mut t = Tally::default();
        self.tally(&mut t);
        t.fps()
    }
}

impl Counter {
    /// Counts `program`'s frames from now on.
    pub fn begin(&self, program: &'static Program) {
        *lock(&self.0) = Some(Counting { program, fresh: Fresh::default() });
    }

    pub fn end(&self) {
        lock(&self.0).take();
    }

    /// Whether the frame rate has to be measured.
    pub fn wanted(&self) -> bool {
        lock(&self.0).is_some()
    }

    /// What the counter saw of the program in front, `process`.
    pub fn saw(&self, process: Option<&str>, news: Option<News<'_>>) {
        let mut on = lock(&self.0);
        let (Some(on), Some(process), Some(news)) = (on.as_mut(), process, news) else { return };
        if !on.program.draws(process) {
            return;
        }
        match news {
            News::Frames(times) => on.fresh.frames.extend_from_slice(times),
            News::Doubtful { times, doubtful } => {
                on.fresh.frames.extend_from_slice(times);
                on.fresh.doubtful += doubtful;
            }
            News::Period { frames, ms } => on.fresh.periods.push((frames, ms)),
        }
    }

    pub fn take(&self) -> Fresh {
        lock(&self.0).as_mut().map(|c| std::mem::take(&mut c.fresh)).unwrap_or_default()
    }
}

/// Half a second of a recording.
#[derive(Clone, Debug, Default)]
struct Slice {
    seconds: f64,
    reading: Option<Sample>,
    fresh: Fresh,
}

impl Slice {
    fn load(&self) -> Option<f64> {
        self.reading.and_then(|r| r.load_pct)
    }
}

/// What a recording came to.
#[derive(Clone, Debug, Default)]
pub struct Counted {
    pub seconds: f64,
    pub fps: Option<f64>,
    pub low_1: Option<f64>,
    pub card: Gathered,
}

#[derive(Default)]
pub struct Recorder {
    /// The program has no menu: every slice counts, whatever the card's load.
    every: bool,
    slices: Vec<Slice>,
}

impl Recorder {
    pub fn new(every: bool) -> Self {
        Self { every, slices: Vec::new() }
    }

    pub fn add(&mut self, seconds: f64, reading: Option<Sample>, fresh: Fresh) {
        self.slices.push(Slice { seconds, reading, fresh });
    }

    /// The highest load the card had, but for a few slices; `None` where its load
    /// isn't read.
    pub fn load(&self) -> Option<f64> {
        let mut loads: Vec<f64> = self.slices.iter().filter_map(Slice::load).collect();
        loads.sort_by(f64::total_cmp);
        loads.get(loads.len() * 9 / 10).copied()
    }

    /// The slices that count, put together.
    pub fn counted(&self) -> Counted {
        // Where the load isn't read every slice may count.
        let least = if self.every { 0.0 } else { self.load().map_or(0.0, |high| high * SHARE) };
        let mut busy: Vec<&Slice> = self.slices.iter().filter(|s| s.load().unwrap_or(0.0) >= least).collect();
        let length = |s: &[&Slice]| s.iter().map(|s| s.seconds).sum::<f64>();
        if length(&busy) >= TRIM_FROM {
            for _ in 0..2 {
                let mut cut = 0.0;
                while cut < TRIM_S {
                    cut += busy.pop().map_or(TRIM_S, |s| s.seconds);
                }
                busy.reverse();
            }
        }
        let mut out = Counted { seconds: round(length(&busy), 1), ..Counted::default() };
        let mut tally = Tally::default();
        for s in &busy {
            s.fresh.tally(&mut tally);
            if let Some(r) = &s.reading {
                out.card.add(r);
            }
        }
        for r in self.slices.iter().filter_map(|s| s.reading.as_ref()) {
            out.card.hot(r);
        }
        out.fps = tally.fps().map(|v| round(v, 1));
        out.low_1 = tally.lows().map(|l| round(f64::from(l.low_1), 1));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(load: Option<f64>, watts: f64) -> Option<Sample> {
        Some(Sample { load_pct: load, power_w: Some(watts), ..Sample::default() })
    }

    /// Half a second at `fps`.
    fn frames(fps: usize) -> Fresh {
        Fresh { frames: vec![1000.0 / fps as f32; fps / 2], ..Fresh::default() }
    }

    #[test]
    fn menus_and_the_processors_test_dont_count() {
        let mut r = Recorder::default();
        // A menu at 60 fps, the test at 200, a processor test at 30, the test again.
        for (n, load, fps, watts) in [(20, 12.0, 60, 60.0), (40, 99.0, 200, 340.0), (20, 25.0, 30, 90.0), (40, 97.0, 200, 340.0), (6, 5.0, 60, 60.0)] {
            (0..n).for_each(|_| r.add(0.5, at(Some(load), watts), frames(fps)));
        }
        let c = r.counted();
        assert_eq!((c.fps, c.card.power_w()), (Some(200.0), Some(340.0)));
        assert_eq!(c.seconds, 36.0, "without two seconds at each end");
        assert!(c.low_1.is_some_and(|l| (l - 200.0).abs() < 4.0), "{:?}", c.low_1);
    }

    #[test]
    fn without_a_load_everything_counts() {
        let mut r = Recorder::default();
        (0..12).for_each(|_| r.add(0.5, at(None, 100.0), frames(100)));
        let c = r.counted();
        assert_eq!((c.seconds, c.fps), (6.0, Some(100.0)));
        assert_eq!(Recorder::default().counted().fps, None);
    }

    #[test]
    fn only_the_recorded_program_is_counted() {
        let c = Counter::default();
        assert!(!c.wanted());
        c.saw(Some("furmark.exe"), Some(News::Frames(&[5.0])));
        assert!(!c.take().any(), "nothing is recorded");
        c.begin(super::super::installed::program("furmark2").unwrap());
        c.saw(Some("notepad.exe"), Some(News::Frames(&[5.0])));
        c.saw(None, Some(News::Frames(&[5.0])));
        c.saw(Some("FurMark.exe"), Some(News::Frames(&[5.0, 5.0])));
        let f = c.take();
        assert_eq!((f.frames.len(), f.fps()), (2, Some(200.0)));
        assert!(!c.take().any(), "each frame once");
        c.end();
        assert!(!c.wanted());
    }
}
