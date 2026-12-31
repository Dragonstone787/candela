//! SteelSeries' GameSense as games see it: a web server on this PC that games post
//! events to ("HEALTH is 42", "KILL"), and which turns them into lighting. Built from
//! SteelSeries' public documentation.
//!
//! This module is the server without the sockets, which the service has
//! (`candela-daemon`, `chroma/steelseries`): [`GameSense::request`] answers one request
//! and shows what follows from it through [`ChromaHub::play`].
//!
//! - [`handlers`]: what a game wants to see for an event, and the colours that gives;
//! - [`zones`]: the lights it means;
//! - [`own`]: what Candela shows for events that come without colours. SteelSeries leaves
//!   those to the user, who picks lighting for each in its program.
//!
//! Screens, motors, clips and handlers written in Lisp are taken and not used: nothing a
//! game sends is ever run.
//!
//! Nothing of this has met a game yet. What the documentation leaves open is marked
//! "unverified" where it is decided.

mod handlers;
mod own;
mod zones;

pub(crate) use zones::picture;

use crate::chroma::canvas::{Light, Spot, paint};
use crate::chroma::served::{Reply, Sender};
use crate::chroma::{Act, ChromaHub, Player};
use crate::corsair::Stage;
use candela_core::{ChromaFrame, LightingSdk};
use handlers::{Handler, Problem, Update, number, object};
use own::Sign;
use serde_json::{Map, Value, json};
use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// The largest request read, in bytes. A picture of a keyboard has about 2000.
pub const MAX_BODY: usize = 1 << 20;
/// How long a game's lighting stays without a word from it, unless it says otherwise.
const TIMEOUT: Duration = Duration::from_secs(15);
/// What it may say, in milliseconds.
const TIMEOUTS: std::ops::RangeInclusive<f64> = 1000.0..=60_000.0;
/// Most games kept, and most events and handlers of each.
const MOST_GAMES: usize = 32;
const MOST_EVENTS: usize = 512;
const MOST_HANDLERS: usize = 64;
/// The longest name of a game or an event.
const LONGEST_NAME: usize = 128;

/// How Candela shows an event of this name and range by itself, when the game leaves
/// that open; `None` for a bar or nothing.
pub(crate) fn look_of(name: &str, range: Option<[f32; 2]>) -> Option<crate::corsair::Look> {
    let [min, max] = range.unwrap_or([0.0, 100.0]);
    match Sign::of(name, 0, f64::from(min), f64::from(max))? {
        Sign::Moment(look) | Sign::While(look) => Some(look),
        Sign::Bar(_) => None,
    }
}

/// The text of the file by which games find the server.
pub fn announcement(address: std::net::SocketAddr) -> String {
    json!({ "address": address.to_string() }).to_string()
}

/// The address in such a file.
pub fn announced(file: &str) -> Option<std::net::SocketAddr> {
    let v: Value = serde_json::from_str(file.trim_start_matches('\u{feff}')).ok()?;
    v.get("address")?.as_str()?.trim().parse().ok()
}

struct Event {
    name: String,
    /// It runs on every update, not only when its value changes.
    every: bool,
    handlers: Vec<Handler>,
    /// What Candela shows for it, when the game leaves that open.
    sign: Option<Sign>,
    /// The last update since the game's lighting began, when it changed something, and its
    /// place among those of the other events.
    last: Option<(Update, Instant, u64)>,
}

struct Game {
    name: String,
    title: String,
    number: u32,
    sender: Sender,
    timeout: Duration,
    heard: Instant,
    /// Its lighting shows.
    on: bool,
    events: Vec<Event>,
    /// What just happened, as Candela shows it by itself.
    stage: Stage,
    updates: u64,
}

#[derive(Default)]
struct State {
    games: Vec<Game>,
    numbers: u32,
}

/// Every game that posts events, and their lighting.
pub struct GameSense {
    hub: Arc<ChromaHub>,
    state: Mutex<State>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A game's or an event's name: SteelSeries takes capitals, digits, `-` and `_` only.
fn name<'a>(body: &'a Map<String, Value>, key: &str) -> Result<&'a str, Problem> {
    let name = body.get(key).and_then(Value::as_str).ok_or_else(|| format!("{key} is missing"))?;
    let fits = |b: u8| b.is_ascii_uppercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_');
    if name.is_empty() || name.len() > LONGEST_NAME || !name.bytes().all(fits) {
        return Err(format!("{key} may have only the characters A-Z, 0-9, - and _"));
    }
    Ok(name)
}

// Unverified: what else SteelSeries' server says. No client is known to read it.
fn done() -> Reply {
    Reply { status: 200, body: "{}".into() }
}

fn bad(problem: Problem) -> Reply {
    Reply { status: 400, body: json!({ "error": problem }).to_string() }
}

impl GameSense {
    pub fn new(hub: Arc<ChromaHub>) -> Self {
        Self { hub, state: Mutex::default() }
    }

    /// Games whose lighting shows now.
    pub fn playing(&self) -> usize {
        lock(&self.state).games.iter().filter(|g| g.on).count()
    }

    /// Answers one request.
    pub fn request(&self, method: &str, path: &str, body: &[u8], sender: &Sender, now: Instant) -> Reply {
        let path = path.trim_end_matches('/');
        // What clients ask to see whether the server is there, and which version.
        if matches!(path, "/supports_multiple_game_events" | "/ping") {
            return done();
        }
        let known = [
            "/game_metadata",
            "/register_game_event",
            "/bind_game_event",
            "/remove_game_event",
            "/remove_game",
            "/stop_game",
            "/game_heartbeat",
            "/game_event",
            "/multiple_game_events",
            // Taken, not used.
            "/load_golisp_handlers",
            "/register_autoclip_rules",
            "/autoclip",
            "/register_timeline_events",
        ];
        if !known.contains(&path) || method != "POST" {
            return Reply { status: 404, body: "Page not found".into() };
        }
        let body = serde_json::from_slice::<Value>(body).ok().and_then(|v| match v {
            Value::Object(o) => Some(o),
            _ => None,
        });
        let Some(body) = body else {
            return bad("the body isn't a JSON object".into());
        };
        match self.post(path, &body, sender, now) {
            Ok(()) => done(),
            Err(problem) => bad(problem),
        }
    }

    fn post(&self, path: &str, body: &Map<String, Value>, sender: &Sender, now: Instant) -> Result<(), Problem> {
        let game = name(body, "game")?;
        let mut state = lock(&self.state);
        match path {
            "/remove_game" => {
                if let Some(at) = state.games.iter().position(|g| g.name == game) {
                    self.hub.stop(LightingSdk::SteelSeries, state.games.remove(at).number);
                }
                return Ok(());
            }
            "/stop_game" => {
                if let Some(g) = state.games.iter_mut().find(|g| g.name == game) {
                    self.end(g);
                }
                return Ok(());
            }
            _ => {}
        }
        let g = self.game(&mut state, game, now);
        g.heard = now;
        g.sender = sender.clone();
        match path {
            "/game_metadata" => {
                if let Some(title) = body.get("game_display_name").and_then(Value::as_str) {
                    g.title = title.trim().to_string();
                }
                if let Some(ms) = body.get("deinitialize_timer_length_ms").and_then(number) {
                    g.timeout = Duration::from_secs_f64(ms.clamp(*TIMEOUTS.start(), *TIMEOUTS.end()) / 1000.0);
                }
            }
            "/register_game_event" => g.declare(body, Vec::new())?,
            "/bind_game_event" => {
                let handlers = body.get("handlers").and_then(Value::as_array).filter(|h| !h.is_empty());
                let handlers = handlers.ok_or("handlers is missing or empty")?;
                if handlers.len() > MOST_HANDLERS {
                    return Err("too many handlers".into());
                }
                g.declare(body, Handler::read_all(handlers)?)?;
            }
            "/remove_game_event" => {
                let event = name(body, "event")?;
                g.events.retain(|e| e.name != event);
                if g.on {
                    self.show(g, None, now);
                }
            }
            "/game_event" => {
                let event = name(body, "event")?.to_string();
                g.update(body, now)?;
                self.show(g, Some(&event), now);
            }
            "/multiple_game_events" => {
                let events = body.get("events").and_then(Value::as_array).ok_or("events is missing")?;
                let mut last = None;
                // Those that can be read count, also when one can't.
                let mut problem = None;
                for event in events.iter().take(MOST_EVENTS) {
                    let read = object(event).and_then(|e| {
                        g.update(&e, now)?;
                        Ok(name(&e, "event")?.to_string())
                    });
                    match read {
                        Ok(name) => last = Some(name),
                        Err(e) => problem = Some(e),
                    }
                }
                if last.is_some() {
                    self.show(g, last.as_deref(), now);
                }
                if let Some(problem) = problem {
                    return Err(problem);
                }
            }
            // A heartbeat has done all it does: the game was heard.
            _ => {}
        }
        Ok(())
    }

    /// The game of this name; the one silent for longest makes room for a new one.
    fn game<'a>(&self, state: &'a mut State, name: &str, now: Instant) -> &'a mut Game {
        if let Some(at) = state.games.iter().position(|g| g.name == name) {
            return &mut state.games[at];
        }
        if state.games.len() >= MOST_GAMES
            && let Some(at) = (0..state.games.len()).min_by_key(|&i| (state.games[i].on, state.games[i].heard))
        {
            self.hub.stop(LightingSdk::SteelSeries, state.games.remove(at).number);
        }
        state.numbers += 1;
        state.games.push(Game {
            name: name.to_string(),
            title: String::new(),
            number: state.numbers,
            sender: Sender::default(),
            timeout: TIMEOUT,
            heard: now,
            on: false,
            events: Vec::new(),
            stage: Stage::default(),
            updates: 0,
        });
        state.games.last_mut().expect("just pushed")
    }

    /// Hands a game's lighting to the hub.
    fn show(&self, g: &mut Game, event: Option<&str>, now: Instant) {
        g.on = true;
        let board = Arc::new(g.board(now));
        let named = title_of(&g.name);
        let player = Player {
            source: LightingSdk::SteelSeries,
            number: g.number,
            pid: g.sender.pid,
            title: if g.title.is_empty() { &named } else { &g.title },
            exe: &g.sender.exe,
        };
        self.hub.play(&player, board, event, now);
    }

    /// Ends a game's lighting. What it declared stays for its next event.
    fn end(&self, g: &mut Game) {
        g.on = false;
        g.stage = Stage::default();
        for e in &mut g.events {
            e.last = None;
        }
        self.hub.stop(LightingSdk::SteelSeries, g.number);
    }

    /// Ends the lighting of games that haven't said anything for too long.
    pub fn expire(&self, now: Instant) {
        for g in lock(&self.state).games.iter_mut().filter(|g| g.on) {
            if now.saturating_duration_since(g.heard) >= g.timeout {
                self.end(g);
            }
        }
    }

    /// Ends all lighting and forgets every game.
    pub fn clear(&self) {
        for g in std::mem::take(&mut *lock(&self.state)).games {
            self.hub.stop(LightingSdk::SteelSeries, g.number);
        }
    }
}

/// A game's name as people write it, when it hasn't said: `MY-GAME_2` gives `My Game 2`.
fn title_of(name: &str) -> String {
    let word = |w: &str| w[..1].to_string() + &w[1..].to_ascii_lowercase();
    name.split(['-', '_']).filter(|w| !w.is_empty()).map(word).collect::<Vec<_>>().join(" ")
}

impl Game {
    /// Takes an event's declaration, in place of an earlier one.
    fn declare(&mut self, body: &Map<String, Value>, handlers: Vec<Handler>) -> Result<(), Problem> {
        let name = name(body, "event")?;
        let of = |key: &str, or: f64| body.get(key).and_then(number).unwrap_or(or);
        let every = body.get("value_optional").and_then(number).is_some_and(|n| n != 0.0);
        // The rest of an event with a screen is for the screen.
        let bound = body.contains_key("handlers");
        let sign = (!bound).then(|| Sign::of(name, of("icon_id", 0.0) as i64, of("min_value", 0.0), of("max_value", 100.0))).flatten();
        let at = self.events.iter().position(|e| e.name == name);
        let last = at.and_then(|i| self.events[i].last.take());
        let event = Event { name: name.to_string(), every, handlers, sign, last };
        match at {
            // Registered again, it keeps the lighting it was bound to.
            Some(i) if !bound && !self.events[i].handlers.is_empty() => {
                self.events[i].last = event.last;
                self.events[i].every = every;
            }
            Some(i) => self.events[i] = event,
            None if self.events.len() < MOST_EVENTS => self.events.push(event),
            None => return Err("too many events".into()),
        }
        Ok(())
    }

    /// Takes one update of an event, declared or not.
    fn update(&mut self, body: &Map<String, Value>, now: Instant) -> Result<(), Problem> {
        let name = name(body, "event")?;
        let data = object(body.get("data").ok_or("data is missing")?)?;
        let update = Update::read(&data);
        let at = match self.events.iter().position(|e| e.name == name) {
            Some(at) => at,
            None => {
                self.declare(&Map::from_iter([("event".to_string(), name.into())]), Vec::new())?;
                self.events.len() - 1
            }
        };
        let event = &mut self.events[at];
        let before = event.last.as_ref().map(|(u, ..)| u);
        let changed = before.is_none_or(|b| b.value != update.value);
        if !(changed || event.every || before.is_some_and(|b| *b != update)) {
            return Ok(());
        }
        // Flashing begins anew with a new value, not with a new colour.
        let since = event.last.as_ref().filter(|_| !changed && !event.every).map_or(now, |(_, since, _)| *since);
        if let Some(sign) = &event.sign {
            sign.play(&mut self.stage, name, update.value, now);
        }
        self.updates += 1;
        event.last = Some((update, since, self.updates));
        Ok(())
    }

    /// All its lighting as it is now.
    fn board(&mut self, now: Instant) -> Board {
        self.stage.end_finished(now);
        let mut current: Vec<(&Event, &Update, Instant, u64)> =
            self.events.iter().filter_map(|e| e.last.as_ref().map(|(u, since, turn)| (e, u, *since, *turn))).collect();
        // The latest lies over the others.
        current.sort_by_key(|(.., turn)| *turn);
        let mut lights = Vec::new();
        let mut bars = 0;
        for (event, update, since, _) in &current {
            for handler in &event.handlers {
                let mut cells = handler.light(update);
                let around = handler.around(update);
                if !around.is_empty() {
                    let theirs: HashSet<Spot> = current
                        .iter()
                        .filter(|(e, ..)| e.name != event.name && around.contains(&e.name))
                        .flat_map(|(e, u, ..)| e.handlers.iter().flat_map(|h| h.light(u)))
                        .map(|(spot, _)| spot)
                        .collect();
                    cells.retain(|(spot, _)| !theirs.contains(spot));
                }
                if !cells.is_empty() {
                    lights.push(Light { cells, since: *since, flash: handler.flash(update) });
                }
            }
        }
        // Candela's own bars keep the rows they have while the game runs, health first.
        let mut own: Vec<(&own::Bar, f64)> = self
            .events
            .iter()
            .filter_map(|e| Some((e.sign.as_ref()?.bar()?, e.last.as_ref()?.0.value?)))
            .collect();
        own.sort_by_key(|(bar, _)| !bar.is_health());
        for (bar, value) in own {
            if let Some(cells) = bar.light(value, bars) {
                lights.push(Light { cells, since: now, flash: None });
                bars += 1;
            }
        }
        Board { lights, stage: self.stage.clone() }
    }
}

/// A game's lighting: what its handlers and Candela's bars light, and what just happened
/// over it.
struct Board {
    lights: Vec<Light>,
    stage: Stage,
}

impl Act for Board {
    fn shows(&self, now: Instant) -> bool {
        !self.lights.is_empty() || !self.stage.over(now)
    }

    fn lit(&self, now: Instant) -> bool {
        self.lights.iter().any(Light::lit) || self.stage.lit_at(now)
    }

    fn draw(&self, frame: &mut ChromaFrame, now: Instant) {
        paint(&self.lights, frame, now);
        if !self.stage.over(now) {
            self.stage.draw_over(frame, now);
        }
    }
}

#[cfg(test)]
mod tests;
