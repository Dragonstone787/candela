//! What a game has said through Corsair's game state SDK: the states that are on and the
//! events that run, drawn together as one lighting. Like the timed effects of the other
//! SDKs it is worked out for the frame the hub is asked for, so nothing runs between
//! frames.

use super::looks::{Cell, Look, Rank, blend, scaled};
use candela_core::{ChromaDevice, ChromaFrame, ChromaGrid, Rgb};
use std::time::{Duration, Instant};

/// How long a state takes to come and to go.
const FADE: Duration = Duration::from_millis(350);
/// Most states and most events kept, each; the oldest goes first.
const MOST: usize = 32;

/// What a game says, in its own names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Says {
    /// Something is so from now on.
    State(String),
    /// That is over.
    StateOver(String),
    /// Something happened.
    Event(String),
    StatesOver,
    EventsOver,
    /// The game gives the lighting back.
    Nothing,
}

impl Says {
    /// The name in it that says what is going on.
    pub fn name(&self) -> Option<&str> {
        match self {
            Says::State(name) | Says::Event(name) => Some(name),
            _ => None,
        }
    }

    /// How that is shown; `None` for nothing.
    pub fn look(&self) -> Option<Look> {
        Look::of(self.name()?, matches!(self, Says::Event(_)))
    }
}

struct Running {
    name: String,
    look: Look,
    event: bool,
    since: Instant,
    /// Gone by then: an event from the start, a state once it is over.
    ends: Option<Instant>,
}

impl Running {
    /// How much of it there is as it comes and goes, 0 to 1.
    fn strength(&self, now: Instant) -> f32 {
        let of_fade = |d: Duration| (d.as_secs_f32() / FADE.as_secs_f32()).min(1.0);
        // An event that starts at full strength shall do so.
        // Never quite nothing: a state that comes alone has its colour from the start.
        let comes = if self.event && !self.look.fills() {
            1.0
        } else {
            of_fade(now.saturating_duration_since(self.since)).max(0.01)
        };
        comes * self.ends.map_or(1.0, |ends| of_fade(ends.saturating_duration_since(now)))
    }
}

/// Everything a game has said that still counts, what lies beneath first.
#[derive(Default)]
pub struct Stage {
    running: Vec<Running>,
}

impl Stage {
    pub fn is_empty(&self) -> bool {
        self.running.is_empty()
    }

    /// Whether any of it shows light, now or later.
    pub fn lit(&self) -> bool {
        self.running.iter().any(|r| !r.look.is_dark())
    }

    pub fn hear(&mut self, says: &Says, now: Instant) {
        match says {
            Says::State(name) => {
                // Said again, or again before it was gone: it goes on.
                if let Some(r) = self.running.iter_mut().find(|r| !r.event && r.name == *name) {
                    r.ends = None;
                } else if let Some(look) = says.look() {
                    self.start(name, look, false, now);
                }
            }
            Says::Event(name) => {
                self.running.retain(|r| !(r.event && r.name == *name));
                if let Some(look) = says.look() {
                    self.start(name, look, true, now);
                }
            }
            Says::StateOver(name) => self.end_states(|r| r.name == *name, now),
            Says::StatesOver => self.end_states(|_| true, now),
            Says::EventsOver => self.running.retain(|r| !r.event),
            Says::Nothing => self.running.clear(),
        }
    }

    fn start(&mut self, name: &str, look: Look, event: bool, now: Instant) {
        let alike = || self.running.iter().enumerate().filter(|(_, r)| r.event == event);
        if alike().count() >= MOST
            && let Some((oldest, _)) = alike().min_by_key(|(_, r)| r.since)
        {
            self.running.remove(oldest);
        }
        let ends = event.then(|| now + Duration::from_secs_f32(look.seconds()));
        // Over everything of its rank: the newest counts.
        let at = self.running.iter().position(|r| r.look.rank > look.rank).unwrap_or(self.running.len());
        self.running.insert(at, Running { name: name.to_string(), look, event, since: now, ends });
    }

    fn end_states(&mut self, which: impl Fn(&Running) -> bool, now: Instant) {
        for r in self.running.iter_mut().filter(|r| !r.event && r.ends.is_none() && which(r)) {
            r.ends = Some(now + FADE);
        }
    }

    /// Forgets what is over by `now`; returns when the last of it ended, if any did.
    pub fn end_finished(&mut self, now: Instant) -> Option<Instant> {
        let over = |r: &Running| r.ends.filter(|ends| *ends <= now);
        let last = self.running.iter().filter_map(over).max()?;
        self.running.retain(|r| over(r).is_none());
        Some(last)
    }

    /// Draws all of it as it is at `now` over `frame`.
    pub fn draw(&self, frame: &mut ChromaFrame, now: Instant) {
        if self.is_empty() {
            return;
        }
        let parts: Vec<_> = self
            .running
            .iter()
            .map(|r| (r, now.saturating_duration_since(r.since).as_secs_f32(), r.strength(now)))
            .collect();
        let mut daylight = None;
        for (r, _, strength) in &parts {
            if let Some(own) = r.look.daylight() {
                daylight = Some(daylight.map_or(own, |before| before + (own - before) * strength));
            }
        }
        let daylight = daylight.unwrap_or(1.0);
        for device in ChromaDevice::ALL {
            let (rows, cols) = device.size();
            // Chroma Link is every other device: fans, strips, the board.
            let alone = matches!(device, ChromaDevice::Mouse | ChromaDevice::Headset | ChromaDevice::ChromaLink);
            let below = frame.grid(device).cloned();
            let mut colors = Vec::with_capacity(usize::from(rows) * usize::from(cols));
            for row in 0..rows {
                for col in 0..cols {
                    let cell = Cell {
                        x: (f32::from(col) + 0.5) / f32::from(cols),
                        y: (f32::from(row) + 0.5) / f32::from(rows),
                        edge: rows == 1 || row == 0 || col == 0 || row + 1 == rows || col + 1 == cols,
                        alone,
                        seed: u32::from(row) * 97 + u32::from(col),
                    };
                    let mut color = below.as_ref().map_or(Rgb::BLACK, |g| g.at(row.into(), col.into()));
                    // How much of what lies beneath is there already. Surroundings that
                    // come or go alone show in full: the engine fades the whole.
                    let mut there = if below.is_some() { 1.0 } else { 0.0 };
                    for (r, t, strength) in &parts {
                        let (over, cover) = r.look.at(cell, *t, r.event);
                        let cover = cover * strength;
                        if !r.look.fills() {
                            color = blend(color, over, cover);
                            there = 1.0;
                        } else if cover > 0.0 {
                            let over = if r.look.rank == Rank::Place { scaled(over, daylight) } else { over };
                            let both = cover + there * (1.0 - cover);
                            color = blend(color, over, cover / both);
                            there = both;
                        }
                    }
                    colors.push(color);
                }
            }
            frame.set(device, Some(ChromaGrid::new(rows, cols, colors)));
        }
    }
}
