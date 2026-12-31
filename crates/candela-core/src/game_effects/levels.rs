//! What an effect shows as its value moves: the level the value is in (with the
//! margin), what starts and when, and how a change and a count of events are measured.

use super::{Entered, FADE_S, GameEffect, LEAST_S, Level, Play, Way, When};
use crate::signals::{Event, event_matches};
use std::collections::VecDeque;

/// At most this many values of a change, or times of events, are kept.
const MAX_KEPT: usize = 4096;

/// The level `v` is in: the last whose `from` it has reached. Coming from `current`,
/// it goes down out of a level only once it is `margin` below that level's `from`.
pub(super) fn level_of(levels: &[Level], v: f32, current: Option<usize>, margin: f32) -> Option<usize> {
    let up = levels.iter().rposition(|l| v >= l.from);
    if current.is_none() || up > current {
        return up;
    }
    let down = levels.iter().rposition(|l| v >= l.from - margin);
    if down < current { down } else { current }
}

/// A level's animation as an effect shows it: from `start` (seconds), repeating while
/// `held`, fading out from `out` on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Shown {
    pub level: usize,
    pub start: f64,
    pub held: bool,
    pub out: Option<f64>,
}

impl Shown {
    /// How strongly it shows at `now`, 0 to 1; `None` once it is over.
    pub fn strength(&self, e: &GameEffect, now: f64) -> Option<f32> {
        let a = e.levels.get(self.level)?.animation.as_ref()?;
        if !self.held && (now - self.start) * 1000.0 >= a.round_ms() {
            return None;
        }
        match self.out {
            None => Some(1.0),
            Some(at) => Some((1.0 - (now - at) / FADE_S) as f32).filter(|k| *k > 0.0),
        }
    }

    /// Whether what it shows changes at `now`: all but a held picture that has
    /// settled (see [`crate::animation::Animation::still_from`]).
    fn moves(&self, e: &GameEffect, now: f64) -> bool {
        let still = |a: &crate::animation::Animation| a.still_from().is_some_and(|from| (now - self.start) * 1000.0 >= from);
        let animation = e.levels.get(self.level).and_then(|l| l.animation.as_ref());
        !(self.held && self.out.is_none() && animation.is_some_and(still))
    }
}

/// Where an effect is: its level, what it shows and what it remembers.
#[derive(Debug, Default)]
pub(super) struct State {
    /// The level the value is in, with the margin; for a change, the highest one
    /// started within the change going on.
    pub level: Option<usize>,
    /// The value read at the last frame, while there is one.
    pub value: Option<f32>,
    /// When the value came: the clock of bars and blends.
    pub since: f64,
    /// For bars and blends: when the value went and what it was then, while what they
    /// showed fades out.
    pub gone: Option<(f64, f32)>,
    /// What shows, oldest first.
    pub shown: Vec<Shown>,
    /// The values of a change within its time, oldest first: each held from its time
    /// until the next one's, the first from before the time began.
    history: VecDeque<(f64, f32)>,
    /// When events came, within the time they are counted over.
    events: VecDeque<f64>,
    /// When the last once started, and a once waiting for its turn.
    last_start: Option<f64>,
    pending: Option<usize>,
    /// Other values (`only`) kept it out at the last frame.
    blocked: bool,
}

impl State {
    /// Brings it to `now`, with the value read then (`None`: not there or stale) and
    /// whether other values allow it.
    pub fn update(&mut self, e: &GameEffect, value: Option<f32>, allowed: bool, now: f64) {
        let on = allowed && e.enabled;
        self.blocked = !on;
        let value = value.filter(|_| on);
        match &e.when {
            When::Value { .. } => self.on_value(e, value, now),
            When::Change { way, within_ms, .. } => self.on_change(e, value, *way, *within_ms, now),
            When::Event { .. } if !on => self.stop(now),
            When::Event { .. } => {}
        }
        if let Some(level) = self.pending.filter(|_| self.last_start.is_none_or(|t| now - t >= LEAST_S)) {
            self.pending = None;
            self.start(e, level, false, now);
        }
        self.shown.retain(|s| s.strength(e, now).is_some());
        if self.gone.is_some_and(|(at, _)| now - at >= FADE_S) {
            self.gone = None;
        }
    }

    /// An event came at `now`: one of the effect's starts its level.
    pub fn event(&mut self, e: &GameEffect, ev: &Event, now: f64) -> bool {
        let When::Event { event, count_ms } = &e.when else { return false };
        if self.blocked || !e.enabled || !event_matches(event, &ev.name) {
            return false;
        }
        let amount = match count_ms {
            Some(ms) => {
                self.events.push_back(now);
                while self.events.front().is_some_and(|t| now - t >= f64::from(*ms) / 1000.0) || self.events.len() > MAX_KEPT {
                    self.events.pop_front();
                }
                self.events.len() as f32
            }
            None => ev.value.filter(|v| v.is_finite()).unwrap_or(1.0),
        };
        match level_of(&e.levels, amount, None, 0.0) {
            Some(level) => self.start(e, level, false, now),
            None => false,
        }
    }

    /// The value of an effect that reads a value.
    fn on_value(&mut self, e: &GameEffect, value: Option<f32>, now: f64) {
        let Some(v) = value else {
            if let Some(last) = self.value.take() {
                self.stop(now);
                if e.lasting() {
                    self.gone = Some((now, last));
                }
            }
            self.level = None;
            return;
        };
        let first = self.value.is_none();
        if first {
            self.since = now;
            self.gone = None;
        }
        self.value = Some(v);
        let old = if first { None } else { self.level };
        let new = level_of(&e.levels, v, old, e.margin);
        self.level = new;
        // Bars and blends draw from the value itself.
        if e.lasting() || (new == old && !first) {
            return;
        }
        // The picture of the level it leaves fades out; a once plays on to its end.
        for s in &mut self.shown {
            if s.held && s.out.is_none() {
                s.out = Some(now);
            }
        }
        let Some(n) = new else { return };
        let level = &e.levels[n];
        let way = match level.entered {
            Entered::Any => true,
            Entered::Rising => new > old,
            Entered::Falling => new < old,
        };
        match level.play {
            Play::While => {
                self.start(e, n, true, now);
            }
            // The first value only tells where it is.
            Play::Once if first || !way => {}
            Play::Once => {
                self.start(e, n, false, now);
            }
        }
    }

    /// The value of an effect that reads by how much a signal changed.
    fn on_change(&mut self, e: &GameEffect, value: Option<f32>, way: Way, within_ms: u32, now: f64) {
        let Some(v) = value else {
            self.history.clear();
            self.level = None;
            self.value = None;
            return;
        };
        self.value = Some(v);
        if self.history.back().is_none_or(|(_, last)| *last != v) {
            self.history.push_back((now, v));
        }
        // The value when the time began stays: it held until the next one came.
        let began = now - f64::from(within_ms) / 1000.0;
        while self.history.get(1).is_some_and(|(t, _)| *t <= began) || self.history.len() > MAX_KEPT {
            self.history.pop_front();
        }
        let (lo, hi) = self.history.iter().fold((v, v), |(lo, hi), (_, x)| (lo.min(*x), hi.max(*x)));
        let amount = match way {
            Way::Up => v - lo,
            Way::Down => hi - v,
            Way::Any => (v - lo).max(hi - v),
        };
        let new = level_of(&e.levels, amount, self.level, e.margin);
        if new > self.level
            && let Some(n) = new
        {
            self.start(e, n, false, now);
        }
        self.level = new;
    }

    /// Starts level `level`'s animation at `now`, repeating while `held`. A once comes
    /// at most every [`LEAST_S`]: one sooner waits for its turn (the highest of those
    /// waiting goes), and starting puts out the once before it. Returns whether
    /// something started or waits.
    pub fn start(&mut self, e: &GameEffect, level: usize, held: bool, now: f64) -> bool {
        if e.levels.get(level).is_none_or(|l| l.animation.is_none()) {
            return false;
        }
        if !held {
            if self.last_start.is_some_and(|t| now - t < LEAST_S) {
                self.pending = Some(self.pending.map_or(level, |p| p.max(level)));
                return true;
            }
            self.last_start = Some(now);
            for s in &mut self.shown {
                if !s.held && s.out.is_none() {
                    s.out = Some(now);
                }
            }
        }
        self.shown.push(Shown { level, start: now, held, out: None });
        true
    }

    /// Everything it shows fades out from `now`; nothing waits any more.
    pub fn stop(&mut self, now: f64) {
        for s in &mut self.shown {
            s.out.get_or_insert(now);
        }
        self.pending = None;
    }

    /// The value a bar or a blend shows at `now` and how strongly (fading out once the
    /// value has gone); `None` while there is none.
    pub fn lasting(&self, now: f64) -> Option<(f32, f32)> {
        match (self.value, self.gone) {
            (Some(v), _) => Some((v, 1.0)),
            (None, Some((at, v))) => Some((v, (1.0 - (now - at) / FADE_S).max(0.0) as f32)),
            _ => None,
        }
    }

    /// Whether what it shows changes from frame to frame while nothing comes in.
    pub fn moves(&self, e: &GameEffect, now: f64) -> bool {
        if self.pending.is_some() || self.gone.is_some() || self.shown.iter().any(|s| s.moves(e, now)) {
            return true;
        }
        if !e.lasting() || self.value.is_none() {
            return false;
        }
        // A bar or a blend shows the pictures of its levels from when the value came.
        let still = |l: &Level| {
            l.animation.as_ref().is_none_or(|a| a.still_from().is_some_and(|from| (now - self.since) * 1000.0 >= from))
        };
        !e.levels.iter().all(still)
    }

    /// Whether it shows anything at all now.
    pub fn shows(&self) -> bool {
        !self.shown.is_empty() || self.value.is_some() || self.gone.is_some()
    }
}
