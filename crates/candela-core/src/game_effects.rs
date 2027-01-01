//! Effects from a game's values: health that turns the keyboard red as it runs low, a
//! rev limiter, a kill streak. Each effect reads one value (a signal now, by how much a
//! signal changed, or an event), finds the level that value is in and shows that level's
//! animation, while the value stays there or once when it gets there.
//!
//! Effects lie over the layers and a game's own lighting and beneath the reactions;
//! those marked `under` lie beneath the game's own lighting too. Later effects lie over
//! earlier ones. Devices with game effects turned off take none.
//!
//! Nothing here looks at the clock: every call is told the time, so the tests can run
//! a minute of play in no time.

mod bar;
mod draw;
mod levels;
#[cfg(test)]
mod tests;

use crate::animation::{Animation, Fit};
use crate::signals::SignalBus;
use serde::{Deserialize, Serialize};

pub use draw::{GameEffects, TRIAL_S};

/// At most this many effects in a scene.
pub const MAX_EFFECTS: usize = 64;
/// Levels of one effect.
pub const MAX_LEVELS: usize = 16;
/// Rules of `only`.
pub const MAX_RULES: usize = 8;
/// Longest name, id, signal or event, in characters.
pub const MAX_TEXT: usize = 256;
/// Longest time a change or a count looks back over.
pub const MAX_WINDOW_MS: u32 = 600_000;
/// A once that has just started keeps the next one waiting this long: nothing flashes
/// more than three times a second.
pub const LEAST_S: f64 = crate::animation::FLASH_MS / 1000.0;
/// How long what an effect shows takes to fade out when it stops.
pub const FADE_S: f64 = crate::reactions::ANIMATION_FADE_S as f64;

fn d_true() -> bool {
    true
}
fn is_true(v: &bool) -> bool {
    *v
}
fn is_false(v: &bool) -> bool {
    !*v
}
fn d_one() -> f32 {
    1.0
}
fn is_one(v: &f32) -> bool {
    *v == 1.0
}
fn is_zero(v: &f32) -> bool {
    *v == 0.0
}

/// An effect from a game's value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GameEffect {
    /// Its own name for the website and for saving: the scene keeps what plays when
    /// it is saved for effects whose id and content stay the same.
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "d_true", skip_serializing_if = "is_true")]
    pub enabled: bool,
    /// The game it was made for, as the website groups them; it plays whatever runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game: Option<String>,
    pub when: When,
    /// 1 to 16, `from` going up.
    pub levels: Vec<Level>,
    /// How far the value must go back over a border before the level changes back.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub margin: f32,
    /// For a value shown while it lasts: between two levels' `from` their pictures mix
    /// by where the value is.
    #[serde(default, skip_serializing_if = "is_false")]
    pub blend: bool,
    /// For a value shown while it lasts: only the lights up to the value show.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bar: Option<Bar>,
    /// Shows only while other values allow it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub only: Option<Only>,
    /// Drawn beneath a game's own lighting too.
    #[serde(default, skip_serializing_if = "is_false")]
    pub under: bool,
}

/// The value an effect reads.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum When {
    /// The signal now; with `of`, as a share of that signal, 0 to 100.
    Value {
        signal: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        of: Option<String>,
    },
    /// By how much the signal changed within `within_ms`, which way `way` says.
    Change {
        signal: String,
        #[serde(default)]
        way: Way,
        #[serde(default = "d_within_ms")]
        within_ms: u32,
    },
    /// An event: its value (none: 1), or with `count_ms` how often it came within that
    /// time, this one included.
    Event {
        event: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        count_ms: Option<u32>,
    },
}

fn d_within_ms() -> u32 {
    1000
}

/// Which way a change counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Way {
    Up,
    Down,
    #[default]
    Any,
}

/// A level: from its `from` up to the next one's.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Level {
    pub from: f32,
    /// What it shows; none shows nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub animation: Option<Animation>,
    #[serde(default = "d_one", skip_serializing_if = "is_one")]
    pub opacity: f32,
    /// For a value: while it is in the level, or once when it gets there.
    #[serde(default, skip_serializing_if = "Play::is_while")]
    pub play: Play,
    /// For one that plays once: from which side the value must come.
    #[serde(default, skip_serializing_if = "Entered::is_any")]
    pub entered: Entered,
}

impl Level {
    /// A level from `from` showing `animation` while the value is in it.
    pub fn new(from: f32, animation: Option<Animation>) -> Self {
        Level { from, animation, opacity: 1.0, play: Play::While, entered: Entered::Any }
    }

    fn opacity(&self) -> f32 {
        if self.opacity.is_finite() { self.opacity.clamp(0.0, 1.0) } else { 1.0 }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Play {
    #[default]
    While,
    Once,
}

impl Play {
    fn is_while(&self) -> bool {
        *self == Play::While
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Entered {
    #[default]
    Any,
    Rising,
    Falling,
}

impl Entered {
    fn is_any(&self) -> bool {
        *self == Entered::Any
    }
}

/// Lights as a bar: each light stands for a value from `from` to `to` along the way
/// `angle` turns (0: left to right, 90: top to bottom), in a picture stretched as `fit`
/// says; those up to the value show.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bar {
    #[serde(default)]
    pub from: f32,
    #[serde(default = "d_to")]
    pub to: f32,
    #[serde(default)]
    pub angle: f32,
    #[serde(default = "d_bar_fit")]
    pub fit: Fit,
    /// Every light shows the level of the value now, not the level it stands for.
    #[serde(default)]
    pub whole: bool,
}

fn d_to() -> f32 {
    100.0
}
fn d_bar_fit() -> Fit {
    Fit::Area
}

/// Other values that must allow an effect.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Only {
    #[serde(rename = "match", default)]
    pub matches: Match,
    /// 1 to 8.
    pub rules: Vec<OnlyRule>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Match {
    #[default]
    All,
    Any,
}

/// A signal at or above `above` and at or below `below`; one that isn't there holds
/// nothing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OnlyRule {
    pub signal: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub above: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub below: Option<f32>,
}

impl Only {
    /// Whether `signals` allow the effect now.
    pub fn holds(&self, signals: &SignalBus) -> bool {
        let holds = |r: &OnlyRule| {
            signals.get(&r.signal).is_some_and(|v| r.above.is_none_or(|a| v >= a) && r.below.is_none_or(|b| v <= b))
        };
        match self.matches {
            Match::All => self.rules.iter().all(holds),
            Match::Any => self.rules.iter().any(holds),
        }
    }
}

impl GameEffect {
    /// The value it reads now, for one that reads a signal: `None` when the signal
    /// isn't there or has gone stale (and, with `of`, when that one is 0 or not there).
    pub fn value(&self, signals: &SignalBus) -> Option<f32> {
        let v = match &self.when {
            When::Value { signal, of: None } | When::Change { signal, .. } => signals.get(signal)?,
            When::Value { signal, of: Some(of) } => {
                let of = signals.get(of).filter(|of| *of != 0.0)?;
                signals.get(signal)? / of * 100.0
            }
            When::Event { .. } => return None,
        };
        v.is_finite().then_some(v)
    }

    /// Whether other values allow it now (see [`Only`]).
    pub fn allowed(&self, signals: &SignalBus) -> bool {
        self.only.as_ref().is_none_or(|o| o.holds(signals))
    }

    /// Whether it shows a value for as long as it is in a level, as a bar or blending
    /// two levels: then every level plays while the value is in it.
    fn lasting(&self) -> bool {
        matches!(self.when, When::Value { .. }) && (self.blend || self.bar.is_some())
    }

    /// Every signal it reads: the loop that draws must wake when any changes.
    pub fn signals(&self) -> impl Iterator<Item = &str> {
        let (signal, of) = match &self.when {
            When::Value { signal, of } => (Some(signal.as_str()), of.as_deref()),
            When::Change { signal, .. } => (Some(signal.as_str()), None),
            When::Event { .. } => (None, None),
        };
        let only = self.only.iter().flat_map(|o| o.rules.iter().map(|r| r.signal.as_str()));
        signal.into_iter().chain(of).chain(only)
    }

    /// Works out what takes a while in its animations (see
    /// [`crate::animation::Animation::prepare`]).
    pub fn prepare(&self) {
        self.levels.iter().filter_map(|l| l.animation.as_ref()).for_each(crate::animation::Animation::prepare);
    }

    /// Checks it against the limits; the error says what is wrong in words.
    pub fn validate(&self) -> Result<(), String> {
        let text = |s: &str, what: &str| {
            let n = s.chars().count();
            if n > MAX_TEXT { Err(format!("{what} is too long: {n} characters (at most {MAX_TEXT})")) } else { Ok(()) }
        };
        let named = |s: &str, what: &str| if s.trim().is_empty() { Err(format!("it needs {what}")) } else { text(s, what) };
        text(&self.id, "its id")?;
        text(&self.name, "its name")?;
        if let Some(game) = &self.game {
            text(game, "its game")?;
        }
        let window = |ms: u32, what: &str| {
            if (1..=MAX_WINDOW_MS).contains(&ms) { Ok(()) } else { Err(format!("{what} is 1 to {MAX_WINDOW_MS} ms, not {ms}")) }
        };
        match &self.when {
            When::Value { signal, of } => {
                named(signal, "a signal")?;
                if let Some(of) = of {
                    named(of, "a signal to be a share of")?;
                }
            }
            When::Change { signal, within_ms, .. } => {
                named(signal, "a signal")?;
                window(*within_ms, "the time a change counts over")?;
            }
            When::Event { event, count_ms } => {
                named(event, "an event")?;
                if let Some(ms) = count_ms {
                    window(*ms, "the time events are counted over")?;
                }
            }
        }
        if self.levels.is_empty() || self.levels.len() > MAX_LEVELS {
            return Err(format!("an effect has 1 to {MAX_LEVELS} levels, this one {}", self.levels.len()));
        }
        for (i, level) in self.levels.iter().enumerate() {
            let at = |e: String| format!("level {} (from {}): {e}", i + 1, level.from);
            if !level.from.is_finite() {
                return Err(at("its start must be a number".into()));
            }
            if i > 0 && level.from <= self.levels[i - 1].from {
                return Err(at("levels must start higher and higher".into()));
            }
            if !(0.0..=1.0).contains(&level.opacity) {
                return Err(at(format!("the opacity must be 0 to 1, not {}", level.opacity)));
            }
            if let Some(a) = &level.animation {
                a.validate().map_err(|e| at(format!("its animation: {e}")))?;
            }
        }
        if !self.margin.is_finite() || self.margin < 0.0 {
            return Err(format!("the margin must be 0 or more, not {}", self.margin));
        }
        if let Some(bar) = &self.bar {
            if !bar.from.is_finite() || !bar.to.is_finite() || bar.from == bar.to {
                return Err(format!("a bar goes from one number to another, not from {} to {}", bar.from, bar.to));
            }
            if !bar.angle.is_finite() || bar.angle.abs() > 3600.0 {
                return Err(format!("the bar's angle must be -3600 to 3600, not {}", bar.angle));
            }
        }
        if let Some(only) = &self.only {
            if only.rules.is_empty() || only.rules.len() > MAX_RULES {
                return Err(format!("`only` has 1 to {MAX_RULES} rules, this one {}", only.rules.len()));
            }
            for r in &only.rules {
                named(&r.signal, "a signal in each rule of `only`")?;
                if r.above.is_some_and(|v| !v.is_finite()) || r.below.is_some_and(|v| !v.is_finite()) {
                    return Err(format!("the rule on {} needs numbers", r.signal));
                }
            }
        }
        Ok(())
    }
}

/// Checks a scene's effects; the error names the effect.
pub fn validate(effects: &[GameEffect]) -> Result<(), String> {
    if effects.len() > MAX_EFFECTS {
        return Err(format!("too many game effects: {} (at most {MAX_EFFECTS})", effects.len()));
    }
    for (i, e) in effects.iter().enumerate() {
        let name = if e.name.is_empty() { format!("game effect {}", i + 1) } else { format!("game effect {:?}", e.name) };
        e.validate().map_err(|err| format!("{name}: {err}"))?;
    }
    Ok(())
}
