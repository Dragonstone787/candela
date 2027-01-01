//! Games that light through a maker's program: those Candela answers in the place of
//! Corsair's iCUE, SteelSeries' GG or ASUS' service. Each is a game of its own in
//! Candela, with an id made of its maker and the name it gives itself (`icue_farcry6`),
//! and what it says happens in it becomes events and signals of that id
//! (`icue_farcry6.fc6_spotted`):
//!
//! - an event is an event, with the value the game sent, if any;
//! - a state is a signal, 1 while it is so and 0 after, and an event when it starts;
//! - a value (SteelSeries', ASUS' health) is a signal.
//!
//! [`MakerGames`] is the register of them: what each game said, from the sources in
//! [`crate::corsair`], [`crate::gamesense`] and [`crate::aura`] as they hear it. It keeps
//! the games and their names for the next start ([`MakerGames::to_file`]), and holds
//! what goes onto the bus until the service takes it ([`MakerGames::take`]). Nothing
//! here waits on a file or on the bus: the sources answer their games first.
//!
//! [`known`] has the games Candela has looks for, which are listed before they ever
//! ran when they are on this PC.

mod kept;
pub mod known;
mod taken;
mod trial;
mod view;
pub mod words;

pub use known::{KNOWN, Known};
pub use taken::{Skip, Taken};
pub use trial::{TRIAL, Trial};
pub use view::{GameView, NameView, NamesView, animation_of, look_of};

use candela_core::LightingSdk;
use candela_core::signals::Event;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

/// Most games kept, and most names of each. A game that sends thousands makes room
/// with its oldest one the user didn't change.
pub const MOST_GAMES: usize = 128;
pub const MOST_NAMES: usize = 512;
/// An event of one name goes onto the bus at most this often: games say "shot" for
/// every bullet.
pub const AGAIN: Duration = Duration::from_millis(334);
/// Most events of one game in a second.
const EVENTS_A_SECOND: u32 = 20;
/// Most events waiting for the service.
const MOST_WAITING: usize = 1024;

/// The maker whose program a game lights through.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Maker {
    Corsair,
    SteelSeries,
    Asus,
}

impl Maker {
    pub const ALL: [Maker; 3] = [Maker::Corsair, Maker::SteelSeries, Maker::Asus];

    pub fn id(self) -> &'static str {
        match self {
            Maker::Corsair => "corsair",
            Maker::SteelSeries => "steelseries",
            Maker::Asus => "asus",
        }
    }

    /// What its games' ids start with.
    pub fn prefix(self) -> &'static str {
        match self {
            Maker::Corsair => "icue_",
            Maker::SteelSeries => "steelseries_",
            Maker::Asus => "aura_",
        }
    }

    pub fn source(self) -> LightingSdk {
        match self {
            Maker::Corsair => LightingSdk::Corsair,
            Maker::SteelSeries => LightingSdk::SteelSeries,
            Maker::Asus => LightingSdk::Asus,
        }
    }

    pub fn of(source: LightingSdk) -> Option<Maker> {
        Maker::ALL.into_iter().find(|m| m.source() == source)
    }

    /// The maker of a game by its id.
    pub fn of_id(id: &str) -> Option<Maker> {
        Maker::ALL.into_iter().find(|m| id.strip_prefix(m.prefix()).is_some_and(|rest| !rest.is_empty()))
    }
}

/// A game's id: its maker's prefix and the letters and digits of the name it gives
/// itself, small. `None` when that has none.
pub fn id_of(maker: Maker, calls_itself: &str) -> Option<String> {
    Some(format!("{}{}", maker.prefix(), words::game_part(calls_itself)?))
}

/// What a game is known by that gave `title` (may be empty) from the program `exe`: its
/// title, else the program's name without its folder and ending.
pub fn calls_itself<'a>(title: &'a str, exe: &'a str) -> &'a str {
    if !title.trim().is_empty() {
        return title.trim();
    }
    let file = exe.rsplit(['\\', '/']).next().unwrap_or_default().trim();
    file.rsplit_once('.').filter(|(_, end)| end.eq_ignore_ascii_case("exe")).map_or(file, |(name, _)| name)
}

/// The full name of one of a game's names, as events and signals have it.
pub fn full_name(game: &str, name: &str) -> Option<String> {
    Some(format!("{game}.{}", words::name_part(name)?))
}

/// What a name stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Something happened.
    Event,
    /// Something is so until the game says it isn't.
    State,
    /// A number, such as health.
    Value,
}

/// What a game sends to its maker's program.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sends {
    /// Names of what happens, for the program to light.
    #[default]
    Names,
    /// Numbers (and names), as SteelSeries' games do.
    Values,
    /// Its own colours.
    Colours,
}

/// What a game says, as the register takes it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Said<'a> {
    Event(&'a str, Option<f32>),
    State(&'a str),
    StateOver(&'a str),
    StatesOver,
    Value(&'a str, f32),
    /// A name the game announces before it says it.
    Declared(&'a str, Kind, Option<[f32; 2]>),
    /// It lights the devices with colours of its own.
    Colours,
    /// It gives the lighting back: its states are over.
    Nothing,
}

/// The game that says something.
#[derive(Clone, Copy, Debug)]
pub struct Who<'a> {
    pub maker: Maker,
    /// The name it gives itself; for ASUS' games, which give none, their program's.
    pub calls_itself: &'a str,
    /// Its title, if it gave one.
    pub title: &'a str,
    /// Its name as the lighting's status lists it, which block lists go by.
    pub app: &'a str,
}

/// What goes onto the bus ([`MakerGames::take`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outbox {
    pub events: Vec<Event>,
    /// The values now of the games that are there: set them again each time.
    pub values: Vec<(String, f32)>,
    /// The games that went: everything of theirs leaves the bus (`icue_farcry6.`).
    pub gone: Vec<String>,
}

/// One name of a game, kept.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Name {
    /// As the game spells it, checked.
    name: String,
    kind: Kind,
    #[serde(default)]
    heard: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    range: Option<[f32; 2]>,
    /// When it was last heard, in seconds since 1970.
    #[serde(default)]
    last: u64,
}

/// A game while it is there.
#[derive(Clone, Debug, Default)]
struct Live {
    app: String,
    /// Its signals now, by full name: states 1 or 0, values.
    values: BTreeMap<String, f32>,
    /// When each event last went onto the bus.
    sent: HashMap<String, Instant>,
    /// The second its events are counted in, and how many there were.
    second: Option<(Instant, u32)>,
    /// Its values are on the bus.
    on_bus: bool,
}

/// One game, kept.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Game {
    maker: Maker,
    calls_itself: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    title: String,
    /// When it was last heard, in seconds since 1970.
    #[serde(default)]
    seen: u64,
    #[serde(default)]
    sends: Sends,
    #[serde(default)]
    names: Vec<Name>,
    #[serde(skip)]
    live: Option<Live>,
}

impl Game {
    fn id(&self) -> String {
        id_of(self.maker, &self.calls_itself).unwrap_or_default()
    }
}

#[derive(Default)]
struct Inner {
    games: Vec<Game>,
    /// Events for the bus, each with its game's id.
    waiting: Vec<(String, Event)>,
    /// Games whose values must leave the bus.
    gone: Vec<String>,
    /// Something kept is new since the file was last written: a game, a name, a range.
    dirty: bool,
    /// Something was heard again: only how often and when changed.
    counted: bool,
    /// Something waits for the service.
    news: bool,
}

/// Every game that lights through a maker's program, and what they said.
#[derive(Default)]
pub struct MakerGames {
    inner: Mutex<Inner>,
    told: Condvar,
    /// The full names the running profile takes over.
    taken: Arc<Taken>,
}

fn seconds(at: SystemTime) -> u64 {
    at.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl MakerGames {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Takes what a game says.
    pub fn hear(&self, who: &Who<'_>, said: &Said<'_>, now: Instant) {
        self.hear_at(who, said, now, SystemTime::now());
    }

    fn hear_at(&self, who: &Who<'_>, said: &Said<'_>, now: Instant, clock: SystemTime) {
        let Some(calls_itself) = words::checked(who.calls_itself, words::LONGEST_GAME) else {
            return;
        };
        let Some(id) = id_of(who.maker, &calls_itself) else {
            return;
        };
        let mut inner = self.lock();
        let Some(at) = inner.game(who.maker, &calls_itself, &id) else {
            return;
        };
        let taken = &|full: &str| self.taken.takes(full);
        let Inner { games, waiting, dirty, counted, .. } = &mut *inner;
        let game = &mut games[at];
        let stamp = seconds(clock);
        *dirty |= game.live.is_none();
        *counted = true;
        game.seen = stamp;
        if let Some(title) = words::checked(who.title, words::LONGEST_GAME) {
            *dirty |= game.title != title;
            game.title = title;
        }
        let live = game.live.get_or_insert_with(Live::default);
        live.app = words::clip(who.app, 255).to_string();
        let mut event = None;
        match *said {
            Said::Event(name, value) => {
                if let Some(n) = name_in(game, &id, name, Kind::Event, taken, stamp) {
                    *dirty |= game.names[n].heard == 1;
                    event = Some((n, value.filter(|v| v.is_finite())));
                }
                game.sends = game.sends.max(Sends::Names);
            }
            Said::State(name) => {
                if let Some(n) = name_in(game, &id, name, Kind::State, taken, stamp) {
                    *dirty |= game.names[n].heard == 1;
                    let full = full_name(&id, &game.names[n].name).unwrap_or_default();
                    let live = game.live.get_or_insert_with(Live::default);
                    if live.values.insert(full, 1.0) != Some(1.0) {
                        event = Some((n, None));
                    }
                }
                game.sends = game.sends.max(Sends::Names);
            }
            Said::StateOver(name) => {
                if let (Some(full), Some(live)) = (full_name(&id, name), game.live.as_mut())
                    && let Some(v) = live.values.get_mut(&full)
                {
                    *v = 0.0;
                }
            }
            Said::StatesOver | Said::Nothing => {
                let states: HashSet<String> = game
                    .names
                    .iter()
                    .filter(|n| n.kind == Kind::State)
                    .filter_map(|n| full_name(&id, &n.name))
                    .collect();
                if let Some(live) = game.live.as_mut() {
                    live.values.iter_mut().filter(|(k, _)| states.contains(*k)).for_each(|(_, v)| *v = 0.0);
                }
            }
            Said::Value(name, value) if value.is_finite() => {
                if let Some(n) = name_in(game, &id, name, Kind::Value, taken, stamp) {
                    *dirty |= game.names[n].heard == 1;
                    let full = full_name(&id, &game.names[n].name).unwrap_or_default();
                    game.live.get_or_insert_with(Live::default).values.insert(full, value);
                }
                game.sends = game.sends.max(Sends::Values);
            }
            Said::Value(..) => {}
            Said::Declared(name, kind, range) => {
                let had = game.names.len();
                if let Some(n) = name_in(game, &id, name, kind, taken, stamp) {
                    *dirty |= game.names[n].heard == 1;
                    // Announcing is no hearing.
                    if game.names.len() > had {
                        game.names[n].heard = 0;
                    }
                    let range = range.filter(|[a, b]| a.is_finite() && b.is_finite() && a < b);
                    *dirty |= game.names[n].range != range;
                    game.names[n].range = range;
                }
            }
            Said::Colours => {
                *dirty |= game.sends != Sends::Colours;
                game.sends = Sends::Colours;
            }
        }
        if let Some((n, value)) = event {
            let name = game.names[n].name.clone();
            let full = full_name(&id, &name).unwrap_or_default();
            let live = game.live.get_or_insert_with(Live::default);
            if may_send(live, &full, now) && waiting.len() < MOST_WAITING {
                let mut ev = Event::new(full).with_text(name);
                ev.value = value;
                waiting.push((id, ev.limited()));
            }
        }
        inner.news = true;
        drop(inner);
        self.told.notify_all();
    }

    /// The game has gone: its values leave the bus. What it said is kept.
    pub fn leave(&self, maker: Maker, calls_itself: &str) {
        let Some(id) = words::checked(calls_itself, words::LONGEST_GAME).and_then(|c| id_of(maker, &c)) else {
            return;
        };
        self.leave_where(|g| g.id() == id);
    }

    /// Every game of this maker has gone: its source is off, or its server stopped.
    pub fn leave_all(&self, maker: Maker) {
        self.leave_where(|g| g.maker == maker);
    }

    fn leave_where(&self, which: impl Fn(&Game) -> bool) {
        let mut inner = self.lock();
        let Inner { games, waiting, gone, news, .. } = &mut *inner;
        for g in games.iter_mut().filter(|g| which(g)) {
            if let Some(live) = g.live.take() {
                let id = g.id();
                waiting.retain(|(of, _)| *of != id);
                if live.on_bus {
                    gone.push(format!("{id}."));
                }
                *news = true;
            }
        }
        drop(inner);
        self.told.notify_all();
    }

    /// Takes what goes onto the bus. `allowed` says whether a game's lighting may show
    /// (by its maker and its name as the status lists it): those it doesn't allow send
    /// nothing, and leave the bus.
    pub fn take(&self, allowed: &dyn Fn(Maker, &str) -> bool) -> Outbox {
        let mut inner = self.lock();
        inner.news = false;
        let mut out = Outbox { gone: std::mem::take(&mut inner.gone), ..Outbox::default() };
        let mut blocked = HashSet::new();
        for g in &mut inner.games {
            let id = g.id();
            let Some(live) = g.live.as_mut() else { continue };
            if allowed(g.maker, &live.app) {
                live.on_bus = true;
                out.values.extend(live.values.iter().map(|(k, v)| (k.clone(), *v)));
            } else {
                if std::mem::take(&mut live.on_bus) {
                    out.gone.push(format!("{id}."));
                }
                blocked.insert(id);
            }
        }
        out.events = std::mem::take(&mut inner.waiting).into_iter().filter(|(id, _)| !blocked.contains(id)).map(|(_, e)| e).collect();
        out
    }

    /// Waits until something new is there for [`MakerGames::take`], or `timeout`.
    pub fn wait(&self, timeout: Duration) {
        let inner = self.lock();
        let _ = self.told.wait_timeout_while(inner, timeout, |i| !i.news);
    }

    /// Takes the names the running profile shows its own way (see
    /// [`candela_core::game::names_taken`]); those of other games are left aside. A
    /// taken surrounding (time, place, weather) lets what lies beneath show through the
    /// rest of its game, as a rule drawn beneath does. Returns whether that changed
    /// anything.
    pub fn take_over(&self, names: &candela_core::game::NamesTaken) -> bool {
        let ours = |n: &&String| Maker::ALL.iter().any(|m| n.starts_with(m.prefix()));
        let taken: HashSet<String> = names.taken.iter().filter(ours).cloned().collect();
        let mut under: HashSet<String> = names.under.iter().filter(|n| taken.contains(*n)).cloned().collect();
        let games: HashSet<&str> = taken.iter().filter_map(|n| n.split_once('.').map(|(g, _)| g)).collect();
        for game in games {
            let Some(view) = self.names(game) else { continue };
            under.extend(view.names.into_iter().filter(|n| n.under && taken.contains(&n.event)).map(|n| n.event));
        }
        self.taken.set(taken, under, names.draws_under)
    }

    /// Whether the running profile takes this full name over.
    pub fn is_taken(&self, full: &str) -> bool {
        self.taken.takes(full)
    }

    /// The names taken over, for the stages of these games ([`Skip`]).
    pub fn taken(&self) -> Arc<Taken> {
        Arc::clone(&self.taken)
    }

    /// The text of the register's file, if anything in it is new since the last call; with
    /// `counts` also if only something was heard again.
    pub fn to_file(&self, counts: bool) -> Option<String> {
        let mut inner = self.lock();
        if !(inner.dirty || counts && inner.counted) {
            return None;
        }
        (inner.dirty, inner.counted) = (false, false);
        let games = inner.games.clone();
        // Written outside the lock: a game waiting for its answer doesn't wait for it.
        drop(inner);
        Some(kept::write(&games))
    }

    /// Takes the games of the file of an earlier run. What can't be read is left out;
    /// what was heard since stays.
    pub fn read_file(&self, text: &str) {
        let read = kept::read(text);
        let mut inner = self.lock();
        for g in read {
            if inner.games.len() >= MOST_GAMES {
                break;
            }
            let id = g.id();
            if !inner.games.iter().any(|x| x.id() == id) {
                inner.games.push(g);
            }
        }
    }
}

impl Inner {
    /// The game of this id, kept from now on; makes room by forgetting the one heard
    /// longest ago that isn't there, a known game last. `None` when all are there.
    fn game(&mut self, maker: Maker, calls_itself: &str, id: &str) -> Option<usize> {
        if let Some(at) = self.games.iter().position(|g| g.id() == id) {
            return Some(at);
        }
        if self.games.len() >= MOST_GAMES {
            let away = (0..self.games.len()).filter(|&i| self.games[i].live.is_none());
            let at = away.min_by_key(|&i| (known::by_id(&self.games[i].id()).is_some(), self.games[i].seen))?;
            self.games.remove(at);
        }
        self.games.push(Game {
            maker,
            calls_itself: calls_itself.to_string(),
            title: String::new(),
            seen: 0,
            sends: Sends::default(),
            names: Vec::new(),
            live: None,
        });
        self.dirty = true;
        Some(self.games.len() - 1)
    }
}

/// The place of a name in a game's, heard now as `kind`; kept from now on. A full list
/// makes room with the name heard longest ago that the user didn't take over and that
/// isn't on. `None` for a name that can't be kept.
fn name_in(game: &mut Game, id: &str, name: &str, kind: Kind, taken: &dyn Fn(&str) -> bool, stamp: u64) -> Option<usize> {
    let name = words::checked(name, words::LONGEST_NAME)?;
    let part = words::name_part(&name)?;
    let at = match game.names.iter().position(|n| words::name_part(&n.name).as_deref() == Some(&part)) {
        Some(at) => at,
        None => {
            if game.names.len() >= MOST_NAMES {
                let full = |n: &Name| full_name(id, &n.name).unwrap_or_default();
                let on = |n: &Name| game.live.as_ref().is_some_and(|l| l.values.get(&full(n)).is_some_and(|v| *v != 0.0));
                let free = (0..game.names.len()).filter(|&i| !taken(&full(&game.names[i])) && !on(&game.names[i]));
                let oldest = free.min_by_key(|&i| game.names[i].last)?;
                let gone = game.names.remove(oldest);
                if let Some(live) = game.live.as_mut() {
                    live.values.remove(&full(&gone));
                }
            }
            game.names.push(Name { name, kind, heard: 0, range: None, last: 0 });
            game.names.len() - 1
        }
    };
    let n = &mut game.names[at];
    n.kind = kind;
    n.heard = n.heard.saturating_add(1);
    n.last = stamp;
    Some(at)
}

/// Whether an event of this name may go onto the bus now: not again within [`AGAIN`],
/// and not more than [`EVENTS_A_SECOND`] of the game's.
fn may_send(live: &mut Live, full: &str, now: Instant) -> bool {
    if live.sent.get(full).is_some_and(|t| now.saturating_duration_since(*t) < AGAIN) {
        return false;
    }
    let (start, count) = live.second.get_or_insert((now, 0));
    if now.saturating_duration_since(*start) >= Duration::from_secs(1) {
        (*start, *count) = (now, 0);
    }
    if *count >= EVENTS_A_SECOND {
        return false;
    }
    *count += 1;
    // Only so many names remembered: those of long ago don't count any more.
    if live.sent.len() >= MOST_NAMES {
        live.sent.retain(|_, t| now.saturating_duration_since(*t) < AGAIN);
    }
    live.sent.insert(full.to_string(), now);
    true
}

#[cfg(test)]
mod tests;
