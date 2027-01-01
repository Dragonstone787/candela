//! What a game has said happens in it, through Corsair's game state SDK or another
//! maker's: the states that are on and the events that run, drawn together as one
//! lighting. Like the timed effects of the other
//! SDKs it is worked out for the frame the hub is asked for, so nothing runs between
//! frames.

use super::looks::{Cell, Look, Place, blend};
use crate::maker_games::Skip;
use candela_core::{ChromaDevice, ChromaFrame, ChromaGrid, Rgb};
use std::time::{Duration, Instant};

/// How long a state takes to come and to go.
const FADE: Duration = Duration::from_millis(350);
/// An event said again this soon goes on instead of starting over: games say "shot" for
/// every bullet, and more than three flashes a second can cause seizures.
const AGAIN: Duration = Duration::from_millis(334);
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

#[derive(Clone)]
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
#[derive(Clone, Default)]
pub struct Stage {
    running: Vec<Running>,
    /// The names the user's profile shows its own way: kept, but neither drawn nor
    /// counted as light.
    skip: Skip,
}

impl Stage {
    /// Leaves out the names `skip` says, from now on.
    pub fn set_skip(&mut self, skip: Skip) {
        self.skip = skip;
    }

    /// What it leaves out.
    pub fn skip(&self) -> &Skip {
        &self.skip
    }

    /// What of it shows: all but the names taken over.
    fn shown(&self) -> impl Iterator<Item = &Running> {
        self.running.iter().filter(|r| !self.skip.skips(&r.name))
    }

    /// Whether nothing of it shows, now or later.
    pub fn is_empty(&self) -> bool {
        self.shown().next().is_none()
    }

    /// Whether any of it shows light, now or later.
    pub fn lit(&self) -> bool {
        self.shown().any(|r| !r.look.is_dark())
    }

    /// Whether all of it is over by `now`.
    pub fn over(&self, now: Instant) -> bool {
        self.shown().all(|r| r.ends.is_some_and(|ends| ends <= now))
    }

    /// Whether any of it shows light at `now` or later.
    pub fn lit_at(&self, now: Instant) -> bool {
        self.shown().any(|r| !r.look.is_dark() && r.ends.is_none_or(|ends| ends > now))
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
                if let Some(look) = says.look() {
                    self.play(name, look, true, now);
                }
            }
            Says::StateOver(name) => self.end_states(|r| r.name == *name, now),
            Says::StatesOver => self.end_states(|_| true, now),
            Says::EventsOver => self.running.retain(|r| !r.event),
            Says::Nothing => self.running.clear(),
        }
    }

    /// Starts an event that looks like `look`, over again if it runs, or turns a state on.
    pub fn play(&mut self, name: &str, look: Look, event: bool, now: Instant) {
        if event {
            let same = |r: &Running| r.event && r.name == name;
            if self.running.iter().any(|r| same(r) && now.saturating_duration_since(r.since) < AGAIN) {
                return;
            }
            self.running.retain(|r| !same(r));
        } else if let Some(r) = self.running.iter_mut().find(|r| !r.event && r.name == name) {
            (r.look, r.ends) = (look, None);
            return;
        }
        self.start(name, look, event, now);
    }

    /// Ends a state [`Stage::play`] turned on.
    pub fn finish(&mut self, name: &str, now: Instant) {
        self.end_states(|r| r.name == name, now);
    }

    /// Ends every state but this one.
    pub fn finish_others(&mut self, name: &str, now: Instant) {
        self.end_states(|r| r.name != name, now);
    }

    /// Ends a state or an event before its time.
    pub fn forget(&mut self, name: &str, now: Instant) {
        self.finish(name, now);
        self.running.retain(|r| !(r.event && r.name == name));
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

    /// Draws all of it as it is at `now` over `frame`, on every device and on all of it:
    /// black where nothing shows.
    pub fn draw(&self, frame: &mut ChromaFrame, now: Instant) {
        self.draw_with(frame, now, false);
    }

    /// The same, but the scene shows wherever this covers nothing.
    pub fn draw_over(&self, frame: &mut ChromaFrame, now: Instant) {
        self.draw_with(frame, now, true);
    }

    fn draw_with(&self, frame: &mut ChromaFrame, now: Instant, see_through: bool) {
        if self.is_empty() {
            return;
        }
        // A rule of the profile draws beneath: let it show.
        let see_through = see_through || self.skip.see_through();
        let parts: Vec<_> = self.shown().map(|r| (r, now.saturating_duration_since(r.since).as_secs_f32(), r.strength(now))).collect();
        let grid = |(rows, cols): (u8, u8), below: Option<&ChromaGrid>, place: Place, shapeless: bool| {
            // A keyboard's first column is for macro keys, which most don't have, and its
            // letters have a border of their own at Enter.
            let inner: &[u8] = if place == Place::Keys && cols == 22 { &[1, 14] } else { &[] };
            let mut cells = Vec::with_capacity(usize::from(rows) * usize::from(cols));
            for row in 0..rows {
                for col in 0..cols {
                    let along = |i: u8, n: u8| if shapeless { 0.5 } else { (f32::from(i) + 0.5) / f32::from(n) };
                    let x = along(col, cols);
                    let cell = Cell {
                        x,
                        // What changes from top to bottom does so along a single row.
                        y: if rows == 1 { x } else { along(row, rows) },
                        edge: rows == 1 || row == 0 || col == 0 || row + 1 == rows || col + 1 == cols || inner.contains(&col),
                        place,
                        seed: if shapeless { 0 } else { u32::from(row) * 97 + u32::from(col) },
                    };
                    let mut color = below.map_or(Rgb::BLACK, |g| g.at(row.into(), col.into()));
                    // How much of what lies beneath is there already. Surroundings that
                    // come or go alone show in full: the engine fades the whole.
                    let mut there = below.map_or(0.0, |g| f32::from(g.cover(row.into(), col.into())) / 255.0);
                    for (r, t, strength) in &parts {
                        let (over, cover) = r.look.at(cell, *t, r.event);
                        let cover = cover * strength;
                        if !r.look.fills() && !see_through {
                            color = blend(color, over, cover);
                            there = 1.0;
                        } else if cover > 0.0 {
                            let both = cover + there * (1.0 - cover);
                            color = blend(color, over, cover / both);
                            there = both;
                        }
                    }
                    cells.push((color, if see_through { (there * 255.0).round() as u8 } else { u8::MAX }));
                }
            }
            ChromaGrid::over(rows, cols, cells)
        };
        // Fans, strips, the board: over the game's one colour for them, if it sent any.
        let below = frame
            .rest()
            .cloned()
            .or_else(|| frame.grid(ChromaDevice::ChromaLink).map(|g| ChromaGrid::over(1, 1, [(g.at(0, 0), g.cover(0, 0))])));
        frame.set_rest(Some(grid(ChromaFrame::REST_SIZE, below.as_ref(), Place::Few, false)));
        for device in ChromaDevice::ALL {
            let place = match device {
                ChromaDevice::Keyboard | ChromaDevice::Keypad => Place::Keys,
                _ => Place::Few,
            };
            // One colour for a mouse and a headset, and as the main colour of the rest.
            let shapeless = matches!(device, ChromaDevice::Mouse | ChromaDevice::Headset | ChromaDevice::ChromaLink);
            let drawn = grid(device.size(), frame.grid(device), place, shapeless);
            frame.set(device, Some(drawn));
        }
    }
}
