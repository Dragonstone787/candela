//! Animations: one look for everything that happens, drawn on any light. A reaction to
//! an event, a level of a game's value and a name a game sends through a maker's SDK
//! all show as one: a round of `duration_ms`, with up to eight tracks drawn over each
//! other, each a [`Motion`] in its colours over an area of the desk.
//!
//! A track's time runs from `start_ms` for `length_ms`, and its motion runs `runs` times
//! in it. Motions that happen once start again for each run and each round; those that
//! go on carry on where they were, round after round, and run faster with more runs.
//! Nothing flashes more than three times a second, whatever the numbers say.
//!
//! Each light shows its place in the picture of its device ([`Fit::Device`]), of the
//! part of its device the area takes ([`Fit::Area`]) or of the whole desk
//! ([`Fit::Canvas`]). [`Lights`] works those places out once for a set of lights; the
//! drawing then only looks them up. `web/js/lib/animation.js` draws the same in the
//! browser, checked against `web/test/fixtures/animation.json`.

pub mod area;
pub mod motion;
pub mod paint;
pub mod pattern;
pub mod presets;
pub mod room;
pub mod shape;

pub use area::{Area, AreaPart};
pub use motion::{Motion, MotionInfo, Pen, Shape, turned};
pub use paint::Colors;
pub use pattern::{Frames, Move, Order, Pattern, Shares};
pub use room::{Load, Room};
pub use shape::{Figure, Keyframe, Stage};

use crate::color::{BlendMode, Rgb};
use crate::device::DeviceKind;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Shortest and longest round.
pub const MIN_DURATION_MS: u32 = 100;
pub const MAX_DURATION_MS: u32 = 20_000;
/// Longest rest between two rounds.
pub const MAX_PAUSE_MS: u32 = 10_000;
pub const MAX_TRACKS: usize = 8;
pub const MAX_COLORS: usize = 8;
pub const MIN_RUNS: f32 = 0.1;
pub const MAX_RUNS: f32 = 50.0;
pub const MIN_SIZE: f32 = 0.02;
pub const MAX_SIZE: f32 = 2.0;
/// A flash comes again after this long at the soonest: three times a second.
pub const FLASH_MS: f64 = 334.0;
/// How many times faster than its own pace a motion that doesn't flash may run.
pub const FASTEST: f64 = 4.0;
/// This many points of a pattern a light of a small device stands for take as long to
/// look up as a light takes to draw.
const SHARED: usize = 3;

/// Where a light is in a track's picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cell {
    /// From the left, 0 to 1.
    pub x: f32,
    /// From the top, 0 to 1.
    pub y: f32,
    /// On the border of a picture with more than one row; every light of the others.
    pub edge: bool,
    pub place: Place,
    /// The light's own number, for what looks like chance.
    pub seed: u32,
}

/// What a light is part of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// A keyboard or a keypad, with room for every shape.
    Keys,
    /// Fewer lights: a fan, a strip, a mouse. Shapes that need keys show as a whole.
    Few,
}

/// What a track's picture is stretched over.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fit {
    /// Every device shows the whole picture.
    #[default]
    Device,
    /// The picture is stretched over the part of each device the area takes.
    Area,
    /// One picture over the whole desk.
    Canvas,
}

fn d_runs() -> f32 {
    1.0
}
fn d_origin() -> [f32; 2] {
    [0.5, 0.5]
}
fn is_zero(v: &u32) -> bool {
    *v == 0
}
fn is_zero_f(v: &f32) -> bool {
    *v == 0.0
}
fn is_one(v: &f32) -> bool {
    *v == 1.0
}
fn is_middle(v: &[f32; 2]) -> bool {
    *v == [0.5, 0.5]
}
fn is_device(v: &Fit) -> bool {
    *v == Fit::Device
}
fn is_normal(v: &BlendMode) -> bool {
    *v == BlendMode::Normal
}

/// An animation: what reactions, levels of a game's value and the names of games that
/// light through a maker's program show.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Animation {
    /// One round, 100 to 20000 ms.
    pub duration_ms: u32,
    /// The rest between two rounds when it repeats, 0 to 10000 ms.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub pause_ms: u32,
    /// 1 to 8, drawn from the first (bottom) to the last (top).
    pub tracks: Vec<Track>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub motion: Motion,
    /// 1 to 8; none gives the motion's own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub colors: Vec<Rgb>,
    /// Where it draws; none is everywhere.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area: Option<Area>,
    #[serde(default, skip_serializing_if = "is_device")]
    pub fit: Fit,
    /// When it shows within a round: from `start_ms`, for `length_ms` (none: to the end).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub start_ms: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length_ms: Option<u32>,
    /// How often the motion runs within its time, 0.1 to 50.
    #[serde(default = "d_runs", skip_serializing_if = "is_one")]
    pub runs: f32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fade_in_ms: u32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fade_out_ms: u32,
    /// Degrees the motion's way is turned by, clockwise: for those that go from left to
    /// right, 0 is left to right and 90 top to bottom.
    #[serde(default, skip_serializing_if = "is_zero_f")]
    pub angle: f32,
    /// How wide its band, ring or bolt is, 0.02 to 2; none gives the motion's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<f32>,
    /// How soft its edge is, 0 to 1; none gives the motion's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub softness: Option<f32>,
    /// Where its middle is, 0 to 1.
    #[serde(default = "d_origin", skip_serializing_if = "is_middle")]
    pub origin: [f32; 2],
    /// 0 to 1.
    #[serde(default = "d_runs", skip_serializing_if = "is_one")]
    pub opacity: f32,
    /// How it mixes with the tracks beneath it.
    #[serde(default, skip_serializing_if = "is_normal")]
    pub blend: BlendMode,
    /// What a track of [`Motion::Pattern`] draws; none with any other motion.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<Pattern>,
    /// The shape with keyframes a track of [`Motion::Shape`] moves; none with any other.
    #[serde(default, rename = "shape", skip_serializing_if = "Option::is_none")]
    pub figure: Option<Figure>,
}

impl Track {
    /// A track of `motion` with everything else as it comes.
    pub fn new(motion: Motion) -> Self {
        Track {
            motion,
            colors: Vec::new(),
            area: None,
            fit: Fit::Device,
            start_ms: 0,
            length_ms: None,
            runs: 1.0,
            fade_in_ms: 0,
            fade_out_ms: 0,
            angle: 0.0,
            size: None,
            softness: None,
            origin: [0.5, 0.5],
            opacity: 1.0,
            blend: BlendMode::Normal,
            pattern: None,
            figure: None,
        }
    }

    /// A pen for its motion in `palette`'s colours and its shape.
    pub fn pen<'a>(&'a self, palette: &'a Palette) -> Pen<'a> {
        Pen::new(self.motion, palette.colors(), self.shape()).with_pattern(self.pattern.as_ref()).with_figure(self.figure.as_ref())
    }

    /// What is worked out once for it before it is drawn again and again. A shape's
    /// trail is counted as in the longest round there can be, which holds it back the
    /// most; [`Track::plan_in`] knows the round.
    pub fn plan(&self) -> Plan {
        self.plan_in(f64::from(MAX_DURATION_MS))
    }

    /// The same in a round of `duration` ms.
    pub fn plan_in(&self, duration: f64) -> Plan {
        let palette = self.palette();
        match (&self.pattern, &self.figure, self.motion) {
            (Some(p), _, Motion::Pattern) => Plan { shortest_run_ms: p.shortest_run_ms(&palette.colors(), &self.shape()) },
            (_, Some(f), Motion::Shape) => {
                let run = self.shown_ms(duration) / f64::from(self.runs_within());
                Plan { shortest_run_ms: f.shortest_run_ms(&palette.colors(), f64::from(self.shape().softness), run) }
            }
            _ => Plan::default(),
        }
    }

    /// How long it shows within a round of `duration` ms.
    fn shown_ms(&self, duration: f64) -> f64 {
        let start = f64::from(self.start_ms);
        let end = self.length_ms.map_or(duration, |l| (start + f64::from(l)).min(duration));
        (end - start).max(0.0)
    }

    /// How often its motion runs within its time, within bounds.
    fn runs_within(&self) -> f32 {
        if self.runs.is_finite() { self.runs.clamp(MIN_RUNS, MAX_RUNS) } else { 1.0 }
    }

    /// Whether its motion goes on from round to round instead of beginning anew: as
    /// the motion says, but a pattern that grows or shrinks begins again.
    pub fn goes_on(&self) -> bool {
        let starts_again = self.motion == Motion::Pattern && self.pattern.as_ref().is_some_and(|p| p.moves.starts_again());
        self.motion.info().goes_on && !starts_again
    }

    /// From how many of its motion's own seconds on it doesn't change any more: as the
    /// motion says, and at once for a pattern of one frame that doesn't move.
    fn settles(&self) -> Option<f32> {
        match (&self.pattern, &self.figure, self.motion) {
            (Some(p), _, Motion::Pattern) => p.still().then_some(0.0),
            (_, Some(f), Motion::Shape) => f.still().then_some(0.0),
            _ => self.motion.info().settles,
        }
    }

    /// Its shape fields with the motion's where it gives none, within their bounds.
    pub fn shape(&self) -> Shape {
        let own = Shape::of(self.motion);
        let fine = |v: f32, lo: f32, hi: f32, or: f32| if v.is_finite() { v.clamp(lo, hi) } else { or };
        Shape {
            angle: fine(self.angle, -3600.0, 3600.0, 0.0),
            size: fine(self.size.unwrap_or(own.size), MIN_SIZE, MAX_SIZE, own.size),
            softness: fine(self.softness.unwrap_or(own.softness), 0.0, 1.0, own.softness),
            origin: self.origin.map(|v| fine(v, 0.0, 1.0, 0.5)),
        }
    }

    /// Its colours, as many as the motion is made for at least: the last one goes on.
    pub fn palette(&self) -> Palette {
        let own = self.motion.info().colors;
        let given: &[Rgb] = if self.colors.is_empty() { own } else { &self.colors[..self.colors.len().min(MAX_COLORS)] };
        let n = given.len().max(own.len()).min(MAX_COLORS);
        let mut colors = [Rgb::BLACK; MAX_COLORS];
        for (i, c) in colors.iter_mut().enumerate().take(n) {
            *c = given[i.min(given.len() - 1)];
        }
        Palette { colors, n }
    }

    /// Where it is at `within` ms into round `round` of a round of `duration` ms, with
    /// what was worked out for it once ([`Track::plan`]); `None` while it shows nothing.
    pub fn time(&self, plan: &Plan, duration: f64, round: f64, within: f64) -> Option<TrackTime> {
        let start = f64::from(self.start_ms);
        let end = self.length_ms.map_or(duration, |l| (start + f64::from(l)).min(duration));
        let len = end - start;
        if len <= 0.0 || within < start || within >= end {
            return None;
        }
        let at = within - start;
        let info = self.motion.info();
        let seconds = f64::from(info.seconds);
        let pace = self.pace(plan, len);
        let (t, u) = if self.goes_on() {
            let t = (round * len + at) / 1000.0 * pace;
            (t, (t / seconds).min(1.0))
        } else {
            let u = (at % pace) / pace;
            (u * seconds, u)
        };
        let fade = |ms: u32, left: f64| if ms == 0 { 1.0 } else { (left / f64::from(ms)).min(1.0) };
        let opacity = if self.opacity.is_finite() { self.opacity.clamp(0.0, 1.0) } else { 1.0 };
        let alpha = opacity * (fade(self.fade_in_ms, at) * fade(self.fade_out_ms, len - at)) as f32;
        Some(TrackTime { t: t as f32, u: u as f32, alpha })
    }

    /// How fast it runs when it shows for `len` ms: for a motion that goes on, its own
    /// seconds for each second; for one that happens once, how many ms a run lasts.
    fn pace(&self, plan: &Plan, len: f64) -> f64 {
        let info = self.motion.info();
        let runs = if self.runs.is_finite() { f64::from(self.runs.clamp(MIN_RUNS, MAX_RUNS)) } else { 1.0 };
        let seconds = f64::from(info.seconds);
        let goes_on = self.goes_on();
        // The fastest it may run, in its own seconds for each second: one that flashes
        // as a whole no more than three times a second, one whose lights each go their
        // own way (grain, sparkles) no more than four times its own pace. A pattern's
        // run lasts 334 ms for each time it flashes, as counted once from its frames, and
        // a shape's from its keyframes.
        let fastest = match (info.flashes, goes_on) {
            _ if matches!(self.motion, Motion::Pattern | Motion::Shape) => (seconds * 1000.0 / plan.shortest_run_ms.max(1.0)).min(FASTEST),
            (Some(p), _) => f64::from(p) * 1000.0 / FLASH_MS,
            // Each run of one that happens once comes and goes.
            (None, false) => seconds * 1000.0 / FLASH_MS,
            (None, true) => FASTEST,
        };
        if goes_on { (runs * seconds * 1000.0 / len).min(fastest) } else { (len / runs).max(seconds * 1000.0 / fastest) }
    }

    /// When a track shown through every round of `duration` ms, round after round,
    /// stands still for good, in ms after the animation began: its motion goes on and
    /// settles. `None` for one that moves for ever.
    fn settles_ms(&self, duration: f64) -> Option<f64> {
        let settles = f64::from(self.settles()?);
        // What settles doesn't flash: its pace needs no plan.
        self.goes_on().then(|| settles / self.pace(&Plan::default(), duration) * 1000.0)
    }

    pub fn validate(&self, duration_ms: u32) -> Result<(), String> {
        if self.colors.len() > MAX_COLORS {
            return Err(format!("{} colours, at most {MAX_COLORS}", self.colors.len()));
        }
        if let Some(area) = &self.area {
            area::validate(area).map_err(|e| format!("its area: {e}"))?;
        }
        if self.start_ms >= duration_ms {
            return Err(format!("it starts at {} ms, after the round is over ({duration_ms} ms)", self.start_ms));
        }
        if self.length_ms == Some(0) {
            return Err("it lasts no time".into());
        }
        let within = |v: f32, lo: f32, hi: f32, what: &str| {
            if v.is_finite() && (lo..=hi).contains(&v) { Ok(()) } else { Err(format!("{what} must be {lo} to {hi}, not {v}")) }
        };
        within(self.runs, MIN_RUNS, MAX_RUNS, "runs")?;
        within(self.angle, -3600.0, 3600.0, "the angle")?;
        within(self.size.unwrap_or(0.3), MIN_SIZE, MAX_SIZE, "the size")?;
        within(self.softness.unwrap_or(0.0), 0.0, 1.0, "the softness")?;
        within(self.origin[0], 0.0, 1.0, "the origin")?;
        within(self.origin[1], 0.0, 1.0, "the origin")?;
        within(self.opacity, 0.0, 1.0, "the opacity")?;
        for (ms, what) in [(self.fade_in_ms, "fade in"), (self.fade_out_ms, "fade out")] {
            if ms > MAX_DURATION_MS {
                return Err(format!("its {what} is {ms} ms, at most {MAX_DURATION_MS}"));
            }
        }
        match (&self.pattern, self.motion == Motion::Pattern) {
            (Some(p), true) => p.validate().map_err(|e| format!("its pattern: {e}"))?,
            (None, true) => return Err("a pattern track needs its pattern".into()),
            (Some(_), false) => return Err("only a track of the motion pattern has a pattern".into()),
            (None, false) => {}
        }
        match (&self.figure, self.motion == Motion::Shape) {
            (Some(f), true) => f.validate().map_err(|e| format!("its shape: {e}")),
            (None, true) => Err("a shape track needs its shape".into()),
            (Some(_), false) => Err("only a track of the motion shape has a shape".into()),
            (None, false) => Ok(()),
        }
    }
}

/// What is worked out once for a track before it is drawn again and again
/// ([`Track::plan`]), never for a picture.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Plan {
    /// The shortest a run of its pattern may last, in ms, for how often it flashes.
    pub shortest_run_ms: f64,
}

/// A track's colours, at most eight.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    colors: [Rgb; MAX_COLORS],
    n: usize,
}

impl Palette {
    pub fn colors(&self) -> Colors<'_> {
        Colors(&self.colors[..self.n.max(1)])
    }
}

/// Where a track is at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrackTime {
    /// The motion's own seconds since it began.
    pub t: f32,
    /// How far into a run of a motion that happens once, 0 to 1.
    pub u: f32,
    /// Its opacity with its fades.
    pub alpha: f32,
}

impl Animation {
    /// An animation of one track.
    pub fn of(duration_ms: u32, track: Track) -> Self {
        Animation { duration_ms, pause_ms: 0, tracks: vec![track] }
    }

    pub fn validate(&self) -> Result<(), String> {
        if !(MIN_DURATION_MS..=MAX_DURATION_MS).contains(&self.duration_ms) {
            return Err(format!("a round lasts {MIN_DURATION_MS} to {MAX_DURATION_MS} ms, not {}", self.duration_ms));
        }
        if self.pause_ms > MAX_PAUSE_MS {
            return Err(format!("the pause is {} ms, at most {MAX_PAUSE_MS}", self.pause_ms));
        }
        if self.tracks.is_empty() || self.tracks.len() > MAX_TRACKS {
            return Err(format!("an animation has 1 to {MAX_TRACKS} tracks, this one {}", self.tracks.len()));
        }
        for (i, t) in self.tracks.iter().enumerate() {
            t.validate(self.duration_ms).map_err(|e| format!("track {} ({}): {e}", i + 1, t.motion.id()))?;
        }
        Ok(())
    }

    /// One round in ms, within its bounds.
    pub fn round_ms(&self) -> f64 {
        f64::from(self.duration_ms.clamp(MIN_DURATION_MS, MAX_DURATION_MS))
    }

    /// One round and the rest after it, when it repeats. Each round that begins anew
    /// is a flash, so a round comes at most three times a second; unless nothing in it
    /// starts again, as with motions that go on through the whole round.
    pub fn period_ms(&self) -> f64 {
        let period = self.round_ms() + f64::from(self.pause_ms.min(MAX_PAUSE_MS));
        if self.goes_on_smoothly() { period } else { period.max(FLASH_MS) }
    }

    /// Whether its rounds follow each other without a seam: no pause, and every track a
    /// motion that goes on, shown the whole round without fading.
    fn goes_on_smoothly(&self) -> bool {
        let whole = |t: &Track| {
            t.start_ms == 0
                && t.length_ms.is_none_or(|l| l >= self.duration_ms)
                && t.fade_in_ms == 0
                && t.fade_out_ms == 0
                && t.goes_on()
        };
        self.pause_ms == 0 && self.tracks.iter().all(whole)
    }

    /// From when on it no longer changes while it is held, in ms after it began: its
    /// rounds follow each other without a seam and every motion in it settles. `None`
    /// for one that moves for as long as it is held. A loop drawing nothing else may
    /// rest from then on.
    pub fn still_from(&self) -> Option<f64> {
        if !self.goes_on_smoothly() {
            return None;
        }
        self.tracks.iter().try_fold(0.0, |from: f64, t| Some(from.max(t.settles_ms(self.round_ms())?)))
    }

    /// Which round it is in at `ms` after it began, and how far into it; `None` once it
    /// is over (it plays once unless `held`) and while it rests between two rounds.
    pub fn round_at(&self, ms: f64, held: bool) -> Option<(f64, f64)> {
        let duration = self.round_ms();
        if ms.is_nan() || ms < 0.0 {
            return None;
        }
        if !held {
            return (ms < duration).then_some((0.0, ms));
        }
        let period = self.period_ms();
        let round = (ms / period).floor();
        let within = ms - round * period;
        (within < duration).then_some((round, within))
    }

    /// What is worked out once for each track ([`Track::plan`]).
    pub fn plans(&self) -> Vec<Plan> {
        self.tracks.iter().map(|t| t.plan_in(self.round_ms())).collect()
    }

    /// Works out how often its shapes flash, which takes a while for a long one and stays
    /// with them: to be done before it gets to the engine, whose lock the lights wait for.
    pub fn prepare(&self) {
        self.plans();
    }

    /// Where each track is at `ms`: `None` for one that shows nothing then. `plans` are
    /// the tracks' ([`Animation::plans`]).
    pub fn times(&self, plans: &[Plan], ms: f64, held: bool) -> Vec<Option<TrackTime>> {
        let at = self.round_at(ms, held);
        let plan = |i: usize| plans.get(i).copied().unwrap_or_default();
        let time = |(i, t): (usize, &Track)| at.and_then(|(round, within)| t.time(&plan(i), self.round_ms(), round, within));
        self.tracks.iter().enumerate().map(time).collect()
    }

    /// Draws it at `ms` over `lights`: the colour of each and how much of what lies
    /// beneath it covers, 0 to 1. Lays it over them first: to draw it again and again,
    /// lay it once ([`Placed::new`]) and draw with [`Animation::draw_placed`].
    pub fn draw(&self, lights: &Lights, ms: f64, held: bool) -> Vec<(Rgb, f32)> {
        let placed = Placed::new(self, lights, |_| true);
        let mut out = vec![(Rgb::BLACK, 0.0); lights.len()];
        self.draw_placed(&placed, ms, held, |i, color, cover| out[i as usize] = (color, cover));
        out
    }

    /// Draws it at `ms` over the lights it was `placed` on, giving `out` the number of
    /// each light a track covers then, with its colour and how much it covers.
    pub fn draw_placed(&self, placed: &Placed, ms: f64, held: bool, out: impl FnMut(u32, Rgb, f32)) {
        self.draw_within(placed, ms, held, room::TRAIL, out);
    }

    /// The same with its trails drawn from at most `trail` earlier moments (see [`Room`]).
    pub fn draw_within(&self, placed: &Placed, ms: f64, held: bool, trail: usize, mut out: impl FnMut(u32, Rgb, f32)) {
        let times = self.times(&placed.plans, ms, held);
        if times.iter().all(Option::is_none) {
            return;
        }
        let mut mixed = vec![Mix::default(); placed.lights.len()];
        for (n, ((track, time), cells)) in self.tracks.iter().zip(times).zip(&placed.tracks).enumerate() {
            let Some(time) = time else { continue };
            if time.alpha <= 0.0 {
                continue;
            }
            let palette = track.palette();
            if let (Some(pattern), Motion::Pattern) = (&track.pattern, track.motion) {
                // Where the pattern is, once for all its lights.
                let (colors, shape) = (palette.colors(), track.shape());
                let moment = pattern.moment(time.t / track.motion.info().seconds, &shape);
                let shares = placed.shares.get(n).and_then(Option::as_ref);
                for (j, &(slot, cell)) in cells.iter().enumerate() {
                    let (color, cover) = match shares.and_then(|s| s.of(j)) {
                        Some(points) => pattern.over(&moment, &colors, &shape, points),
                        None => pattern.at(&moment, &colors, &shape, cell.x, cell.y),
                    };
                    mixed[slot as usize].add(color, cover * time.alpha, track.blend);
                }
                continue;
            }
            if let (Some(figure), Motion::Shape) = (&track.figure, track.motion) {
                // The lights near the shape, and its trail, from where it was before.
                if let Some(stage) = placed.stages.get(n).and_then(Option::as_ref) {
                    let plan = placed.plans.get(n).copied().unwrap_or_default();
                    let seconds = f64::from(track.motion.info().seconds);
                    let past = |back: f64| {
                        let (round, within) = self.round_at(ms - back, held)?;
                        track.time(&plan, self.round_ms(), round, within).map(|t| f64::from(t.t) / seconds)
                    };
                    let (colors, softness) = (palette.colors(), f64::from(track.shape().softness));
                    let runs = f64::from(time.t) / seconds;
                    stage.draw(figure, &colors, softness, runs, &past, trail, |j, color, cover| {
                        mixed[cells[j as usize].0 as usize].add(color, cover * time.alpha, track.blend);
                    });
                }
                continue;
            }
            let pen = track.pen(&palette);
            for &(slot, cell) in cells {
                let (color, cover) = pen.draw(cell, time.t, time.u);
                mixed[slot as usize].add(color, cover * time.alpha, track.blend);
            }
        }
        for (i, m) in placed.lights.iter().zip(mixed) {
            let (color, cover) = m.result();
            if cover > 0.0 {
                out(*i, color, cover);
            }
        }
    }

    /// The same over cells that are already where they are in the picture: every track
    /// on all of them, whatever its area and fit.
    pub fn draw_cells(&self, cells: &[Cell], ms: f64, held: bool) -> Vec<(Rgb, f32)> {
        self.draw_cells_of(cells, ms, held, None, |_| true)
    }

    /// The same with only the tracks `keep` lets through, and what was worked out for
    /// the tracks once ([`Animation::plans`]; none: worked out now).
    pub fn draw_cells_of(&self, cells: &[Cell], ms: f64, held: bool, plans: Option<&[Plan]>, keep: impl Fn(&Track) -> bool) -> Vec<(Rgb, f32)> {
        let mut mixed = vec![Mix::default(); cells.len()];
        let worked_out;
        let plans = match plans {
            Some(p) => p,
            None => {
                worked_out = self.plans();
                &worked_out
            }
        };
        for (track, time) in self.tracks.iter().zip(self.times(plans, ms, held)) {
            let Some(time) = time.filter(|_| keep(track)) else { continue };
            let palette = track.palette();
            let pen = track.pen(&palette);
            for (m, cell) in mixed.iter_mut().zip(cells) {
                let (color, cover) = pen.draw(*cell, time.t, time.u);
                m.add(color, cover * time.alpha, track.blend);
            }
        }
        mixed.into_iter().map(Mix::result).collect()
    }
}

/// Tracks put together over one light, in sRGB from 0 to 1, as the W3C's compositing
/// does it: a track over nothing shows as it is, over a track beneath it in its blend.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mix {
    /// Times its cover.
    color: [f32; 3],
    cover: f32,
}

impl Mix {
    pub fn add(&mut self, color: Rgb, cover: f32, mode: BlendMode) {
        let a = cover.clamp(0.0, 1.0);
        if a.is_nan() || a <= 0.0 {
            return;
        }
        let b = self.cover;
        let src = [color.r, color.g, color.b].map(|v| f32::from(v) / 255.0);
        for (i, dst) in self.color.iter_mut().enumerate() {
            let below = if b > 0.0 { *dst / b } else { 0.0 };
            let s = src[i];
            let mixed = match mode {
                BlendMode::Normal => s,
                BlendMode::Add => (below + s).min(1.0),
                BlendMode::Multiply => below * s,
                BlendMode::Screen => 1.0 - (1.0 - below) * (1.0 - s),
                BlendMode::Lighten => below.max(s),
                BlendMode::Darken => below.min(s),
            };
            let s = (1.0 - b) * s + b * mixed;
            *dst = a * s + *dst * (1.0 - a);
        }
        self.cover = a + b * (1.0 - a);
    }

    pub fn result(self) -> (Rgb, f32) {
        if self.cover <= 0.0 {
            return (Rgb::BLACK, 0.0);
        }
        let c = self.color.map(|v| ((v / self.cover).clamp(0.0, 1.0) * 255.0).round() as u8);
        (Rgb::new(c[0], c[1], c[2]), self.cover.min(1.0))
    }
}

/// A light as an animation sees it.
#[derive(Clone, Copy, Debug)]
pub struct Light<'a> {
    /// Where it is in its device's own space, in any unit: each device is fitted to the
    /// picture from 0 to 1.
    pub at: [f32; 2],
    /// Where it is on the whole desk, 0 to 1.
    pub canvas: [f32; 2],
    pub place: Place,
    /// Its own number, for what looks like chance.
    pub seed: u32,
    pub device: &'a str,
    pub kind: Option<DeviceKind>,
    /// Its place on a keyboard ([`crate::keys::place_of`]).
    pub key: Option<&'a str>,
    /// Its number on its device, in output order.
    pub led: u32,
}

/// Lights with each one's place in the picture of its device, worked out once.
pub struct Lights<'a> {
    lights: &'a [Light<'a>],
    fitted: Vec<Cell>,
    /// The lights of each device, in their order.
    devices: Vec<Vec<u32>>,
}

impl<'a> Lights<'a> {
    pub fn new(lights: &'a [Light<'a>]) -> Self {
        let mut index: HashMap<&str, usize> = HashMap::new();
        let mut devices: Vec<Vec<u32>> = Vec::new();
        for (i, l) in lights.iter().enumerate() {
            let d = *index.entry(l.device).or_insert_with(|| {
                devices.push(Vec::new());
                devices.len() - 1
            });
            devices[d].push(i as u32);
        }
        let mut fitted = vec![Cell { x: 0.5, y: 0.5, edge: true, place: Place::Few, seed: 0 }; lights.len()];
        for members in &devices {
            for (i, cell) in members.iter().zip(fit_to_picture(lights, members)) {
                fitted[*i as usize] = cell;
            }
        }
        Lights { lights, fitted, devices }
    }

    pub fn len(&self) -> usize {
        self.lights.len()
    }

    pub fn is_empty(&self) -> bool {
        self.lights.is_empty()
    }

    /// Light `i`.
    pub fn light(&self, i: u32) -> &Light<'a> {
        &self.lights[i as usize]
    }

    /// Each light fitted to its own device.
    pub fn fitted(&self) -> &[Cell] {
        &self.fitted
    }

    /// Each light's device, as a number.
    fn device_numbers(&self) -> Vec<usize> {
        let mut out = vec![0; self.lights.len()];
        for (d, members) in self.devices.iter().enumerate() {
            for i in members {
                out[*i as usize] = d;
            }
        }
        out
    }

    /// The lights in `area` (none: all of them), each with its place in a picture
    /// stretched as `fit` says.
    pub fn place(&self, fit: Fit, area: Option<&[AreaPart]>) -> Vec<(u32, Cell)> {
        self.place_where(fit, |i| {
            let at = self.fitted[i as usize];
            area.is_none_or(|parts| parts.iter().any(|p| p.holds(&self.lights[i as usize], [at.x, at.y])))
        })
    }

    /// The lights `inside` takes (by their number), each with its place in a picture
    /// stretched as `fit` says.
    pub fn place_where(&self, fit: Fit, inside: impl Fn(u32) -> bool) -> Vec<(u32, Cell)> {
        let mut out = Vec::new();
        for members in &self.devices {
            let members: Vec<u32> = members.iter().copied().filter(|i| inside(*i)).collect();
            match fit {
                Fit::Device => out.extend(members.iter().map(|i| (*i, self.fitted[*i as usize]))),
                Fit::Area => out.extend(members.iter().copied().zip(fit_to_picture(self.lights, &members))),
                Fit::Canvas => out.extend(members.iter().map(|i| {
                    let l = &self.lights[*i as usize];
                    let [x, y] = l.canvas;
                    (*i, Cell { x, y, place: Place::Keys, ..self.fitted[*i as usize] })
                })),
            }
        }
        out.sort_unstable_by_key(|(i, _)| *i);
        out
    }
}

/// An animation laid over lights once, to be drawn again and again: the lights its
/// tracks take, each with its place in the track's picture. Made again when the lights
/// or the animation change, never for a frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Placed {
    /// The lights any track takes, by their number in the lights it was laid over.
    lights: Vec<u32>,
    /// For each track, its lights (as places in `lights`) with their cells.
    tracks: Vec<Vec<(u32, Cell)>>,
    /// For each track, what was worked out for it once.
    plans: Vec<Plan>,
    /// For each pattern track with lights of devices without keys, what each of those
    /// stands for in the picture.
    shares: Vec<Option<Shares>>,
    /// For each shape track, its lights' rectangles in keys and how long a key is.
    stages: Vec<Option<Stage>>,
    /// What drawing it once takes.
    load: Load,
}

impl Placed {
    /// `animation`'s tracks over `lights`, without the lights `keep` says no to.
    pub fn new(animation: &Animation, lights: &Lights, keep: impl Fn(u32) -> bool) -> Self {
        let mut slot = vec![u32::MAX; lights.len()];
        let mut taken = Vec::new();
        let mut shares = Vec::with_capacity(animation.tracks.len());
        let mut stages = Vec::with_capacity(animation.tracks.len());
        let mut tracks: Vec<Vec<(u32, Cell)>> = animation
            .tracks
            .iter()
            .map(|t| {
                let placed: Vec<(u32, Cell)> = lights.place(t.fit, t.area.as_deref()).into_iter().filter(|(i, _)| keep(*i)).collect();
                shares.push(t.pattern.as_ref().filter(|_| t.motion == Motion::Pattern).and_then(|p| {
                    let devices = lights.device_numbers();
                    let of: Vec<(usize, [f32; 2], bool)> =
                        placed.iter().map(|(i, c)| (devices[*i as usize], [c.x, c.y], c.place == Place::Few)).collect();
                    Shares::new(p, &t.shape(), &of)
                }));
                stages.push((t.motion == Motion::Shape && t.figure.is_some()).then(|| Stage::new(lights, &placed, t.fit)));
                placed
                    .into_iter()
                    .map(|(i, cell)| {
                        let s = &mut slot[i as usize];
                        if *s == u32::MAX {
                            *s = taken.len() as u32;
                            taken.push(i);
                        }
                        (*s, cell)
                    })
                    .collect()
            })
            .collect();
        let loads = animation.tracks.iter().zip(&tracks).zip(shares.iter().zip(&stages)).map(|((t, cells), (shares, stage))| {
            match (&t.figure, stage) {
                (Some(figure), Some(stage)) => stage.load(figure),
                _ => {
                    let points = shares.as_ref().map_or(0, Shares::points);
                    Load { plain: (cells.len() + points / SHARED) as u64, moment: 0 }
                }
            }
        });
        let loads: Vec<Load> = loads.collect();
        // The topmost animation is drawn whatever it takes, so one that alone is too much
        // for a picture goes without its lowest tracks.
        let mut room = Room::of(loads.iter().copied());
        for (n, load) in loads.iter().enumerate() {
            if room.take(*load).is_none() {
                tracks[n].clear();
                stages[n] = None;
            }
        }
        let load = loads.into_iter().sum();
        Placed { lights: taken, tracks, plans: animation.plans(), shares, stages, load }
    }

    /// What drawing it once takes (see [`Room`]).
    pub fn load(&self) -> Load {
        self.load
    }

    /// The lights it draws on, by their number in the lights it was laid over.
    pub fn lights(&self) -> &[u32] {
        &self.lights
    }

    /// What was worked out once for each track.
    pub fn plans(&self) -> &[Plan] {
        &self.plans
    }
}

/// A point of the whole desk (0 to 1 each way) as a cell of a picture over all of it.
pub fn canvas_cell(x: f32, y: f32, seed: u32) -> Cell {
    let edge = !(0.04..=0.96).contains(&x) || !(0.04..=0.96).contains(&y);
    Cell { x, y, edge, place: Place::Keys, seed }
}

/// The lights `members` of one device fitted to a picture from 0 to 1: the outer ones
/// half a step in from its border, as the cells of a grid are, and those on its border
/// marked. A single row (or column) takes the place along it for both: what changes
/// from top to bottom does so along a strip.
fn fit_to_picture(lights: &[Light], members: &[u32]) -> Vec<Cell> {
    let axis = |k: usize| {
        let mut v: Vec<f32> = members.iter().map(|i| lights[*i as usize].at[k]).filter(|v| v.is_finite()).collect();
        v.sort_by(f32::total_cmp);
        let (lo, hi) = (v.first().copied().unwrap_or(0.0), v.last().copied().unwrap_or(0.0));
        let tol = ((hi - lo) * 1e-3).max(1e-6);
        let steps = v.windows(2).filter(|w| w[1] - w[0] > tol).count();
        (lo, hi, steps)
    };
    let (x, y) = (axis(0), axis(1));
    let place = |v: f32, (lo, hi, steps): (f32, f32, usize)| {
        if steps == 0 {
            return None;
        }
        let step = (hi - lo) / steps as f32;
        Some(((v - lo + step / 2.0) / (hi - lo + step)).clamp(0.0, 1.0))
    };
    let near = |v: f32, steps: usize| {
        let k = (1.0 / (steps + 1) as f32).max(0.04);
        v < k || v > 1.0 - k
    };
    members
        .iter()
        .map(|i| {
            let l = &lights[*i as usize];
            let (px, py) = (place(l.at[0], x), place(l.at[1], y));
            let (cx, cy) = match (px, py) {
                (Some(a), Some(b)) => (a, b),
                (Some(a), None) => (a, a),
                (None, Some(b)) => (b, b),
                (None, None) => (0.5, 0.5),
            };
            let edge = px.is_none() || py.is_none() || near(cx, x.2) || near(cy, y.2);
            Cell { x: cx, y: cy, edge, place: l.place, seed: l.seed }
        })
        .collect()
}

#[cfg(test)]
mod tests;
