//! Records of games: when one was played, for how long, how hot and loud the PC got
//! meanwhile, what it drew, and how it ran. A record is worked out once, when the game
//! is over, and kept as one line of about half a kilobyte for years, long after the
//! history's own files (`history.rs`) are gone.
//!
//! - **Which games**: the programs of the games Candela knows, of installed ones and
//!   of the automatic profiles (`programs::Library`, by which the history marks games
//!   too), a game whose integration says that it runs, and a program that fills the
//!   screen and may be a game (as `triggers.rs` tells one). See `sessions/games.rs`.
//! - **Begin and end**: a record begins when a game is seen and ends when it is gone. A
//!   game back within [`GRACE`] goes on in the same record, whether it crashed, Candela
//!   was started again or the PC slept for a moment; the time away isn't counted.
//!   Less than [`LEAST`] isn't kept. Recording by hand (`POST /api/sessions/start`) is
//!   for anything else. See `sessions/track.rs`.
//! - **Frame rate**: counted when the on-screen display measures it anyway, or while a
//!   game runs with `game_frames` in the history's settings (off by default), into a
//!   tally of constant size (`candela_osd::tally`).
//! - **What it ran on**: the graphics card's driver, as the system has it installed, and
//!   the card's tuning, as far as Candela knows it without asking the card. See
//!   `sessions/card.rs`.
//! - **Files**: `sessions.jsonl` in the history's folder, a line of JSON for each, and
//!   `sessions-open.json`, what runs now, written every minute. See `sessions/store.rs`.
//!
//! No thread of its own: the history's looks every second ([`tick`]), and only while
//! something is recorded does it read a dozen values. With the history off nothing is
//! recorded; what is there can still be read and deleted.

mod api;
mod card;
mod games;
mod store;
mod track;

pub use api::routes;
pub use card::Card;
pub(crate) use card::{Tuning, TuningKind, stated_driver, tuning_of};

use crate::programs::RunningGame;
use crate::state::{AppState, lock};
use candela_osd::News;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use store::Store;
use track::{Gauge, Tracker};

/// A game gone for no longer than this goes on in the same record.
pub const GRACE: Duration = Duration::from_secs(5 * 60);
/// A game played for less isn't worth a record.
pub const LEAST: Duration = Duration::from_secs(2 * 60);
/// A recording by hand that nobody stops ends after this.
pub const LONGEST_BY_HAND: Duration = Duration::from_secs(24 * 3600);
/// Records kept, and for how many days.
pub const MOST: usize = 1000;
pub const DAYS: i64 = 730;
/// What runs is written to its file this often.
const SAVE_EVERY: Duration = Duration::from_secs(60);

/// How a record came about.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Game,
    /// Started and stopped by hand.
    Manual,
}

/// A reading over the whole record.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Stat {
    pub avg: f64,
    pub max: f64,
    /// Which one had the highest value: the fan's name, for the fastest fan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub of: Option<String>,
}

/// The energy used, in watt-hours, where the power is known.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Energy {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_wh: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gpu_wh: Option<f64>,
}

/// How it ran.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Frames {
    /// Frames divided by the time they took.
    pub fps: f64,
    /// The frame rate of the slowest 1 % and 0.1 % of all frames; none from RivaTuner
    /// Statistics Server, which doesn't say how long each took.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub low_1: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub low_01: Option<f64>,
    /// The part of the time below 60 fps, 0 to 1.
    pub under_60: f64,
    /// How many were counted, and over how long: only while the game was in front.
    pub frames: u64,
    pub seconds: f64,
}

/// A record, as kept and as `GET /api/sessions` gives it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Session {
    /// When it began as first noted, in digits: unique.
    pub id: String,
    #[serde(default)]
    pub kind: Kind,
    /// The game's name, or the one given by hand (may be empty).
    pub name: String,
    /// The game, as the same one is told again; none by hand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game: Option<String>,
    /// Its program's file name, never a path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    /// Milliseconds since 1970 (UTC).
    pub begin: i64,
    pub end: i64,
    /// How long it ran, without the time away in between.
    pub played_ms: i64,
    /// The profile that ran the longest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// The graphics card's driver and tuning.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu: Option<Card>,
    /// By the readings' names in the history; `fan` is the fastest fan of each moment.
    #[serde(default)]
    pub readings: BTreeMap<String, Stat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub energy: Option<Energy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frames: Option<Frames>,
}

impl Session {
    /// Whether nothing but its program's name is known of the game.
    fn only_program(&self) -> bool {
        crate::programs::named_by_program(&self.name, self.program.as_deref())
    }

    /// Whether `other` is of the same game (or a recording by hand of the same name).
    fn same_as(&self, other: &Self) -> bool {
        self.kind == other.kind
            && match self.kind {
                Kind::Game => self.game == other.game,
                Kind::Manual => self.name == other.name,
            }
    }
}

/// The records: what runs now and what is kept.
#[derive(Default)]
pub struct SessionService {
    /// The files, once opened. Lock it before `open` when you need both.
    kept: Mutex<Option<Store>>,
    open: Mutex<Tracker>,
    /// Something is recorded now, or was moments ago: the frame-rate thread's frames
    /// are counted.
    recording: AtomicBool,
    /// The frame rate is measured for the records.
    measure: AtomicBool,
    /// What each second reads, and when what runs is written next.
    gauge: Mutex<Gauge>,
    save_at: Mutex<Option<Instant>>,
    lookout: Mutex<games::Lookout>,
}

impl SessionService {
    /// Reads the records in the history's folder, and what ran when Candela stopped:
    /// that goes on when it still runs. Call before the history's thread starts.
    pub fn open(&self, dir: &Path) {
        let (store, open) = Store::open(dir, crate::history::now_ms());
        self.recording.store(open.any(), Ordering::Relaxed);
        *lock(&self.kept) = Some(store);
        *lock(&self.open) = open;
    }

    /// Writes what runs (Candela stops, or the PC goes to sleep).
    pub fn save(&self) {
        let kept = lock(&self.kept);
        if let Some(store) = kept.as_ref() {
            let open = lock(&self.open).to_file();
            store.write_open(&open);
        }
    }

    /// Whether the frame rate is to be measured now for a record.
    pub fn wants_frames(&self) -> bool {
        self.measure.load(Ordering::Relaxed)
    }

    /// Takes what the frame-rate thread newly saw of `process`, the program in front.
    pub fn frames(&self, process: Option<&str>, news: Option<News<'_>>, may_be_game: impl Fn(&str) -> bool) {
        if let (true, Some(process), Some(news)) = (self.recording.load(Ordering::Relaxed), process, news) {
            lock(&self.open).frames(process, news, may_be_game);
        }
    }

    /// What record `id` ran on; `None` when there is no such record.
    pub fn ran_on(&self, id: &str) -> Option<Card> {
        let open = lock(&self.open).summaries().into_iter().map(|(s, _)| s).find(|s| s.id == id);
        let found = open.or_else(|| lock(&self.kept).as_ref()?.newest_first().into_iter().find(|s| s.id == id).cloned());
        found.map(|s| s.gpu.unwrap_or_default())
    }

    /// Starts a recording by hand; none when one runs already.
    fn start(&self, name: &str, now: i64) -> Option<Session> {
        let started = lock(&self.open).start(name, now)?;
        self.recording.store(true, Ordering::Relaxed);
        Some(started)
    }

    /// Stops the recording by hand and keeps it.
    fn stop(&self, now: i64) -> Option<Session> {
        let mut kept = lock(&self.kept);
        let done = lock(&self.open).stop(now)?;
        if let Some(store) = kept.as_mut() {
            store.add(vec![done.clone()], now);
            store.write_open(&lock(&self.open).to_file());
        }
        Some(done)
    }
}

/// One second, from the history's thread. `games`: the games whose programs run, when
/// it has just looked; `measure`: the user wants the frame rate of games measured.
pub fn tick(state: &Arc<AppState>, games: Option<Vec<RunningGame>>, measure: bool, mono: Instant) {
    let service = &state.sessions;
    let games = games.map(|g| lock(&service.lookout).look(state, g));
    let now = crate::history::now_ms();
    // The values are read only for something that is recorded.
    let sample = {
        let (running, begins) = {
            let open = lock(&service.open);
            (open.running(), open.begins())
        };
        let wanted = running > 0 || games.as_ref().is_some_and(|g| !g.is_empty());
        wanted.then(|| lock(&service.gauge).read(state, begins, mono))
    };
    let (changed, running) = {
        let mut kept = lock(&service.kept);
        let mut open = lock(&service.open);
        let before = open.running();
        let done = open.step(now, games.as_deref(), sample.as_ref());
        let running = open.running();
        service.recording.store(open.any(), Ordering::Relaxed);
        // One that begins is in the file at once, not only with the next minute.
        let changed = before != running || !done.is_empty();
        let file = {
            let mut at = lock(&service.save_at);
            let due = open.any() && at.is_none_or(|t| mono >= t);
            (changed || due).then(|| {
                *at = Some(mono + SAVE_EVERY);
                open.to_file()
            })
        };
        drop(open);
        if let Some(store) = kept.as_mut() {
            if !done.is_empty() {
                store.add(done, now);
            }
            if let Some(file) = file {
                store.write_open(&file);
            }
        }
        (changed, running > 0)
    };
    let measure = measure && running && candela_osd::SUPPORTED;
    service.measure.store(measure, Ordering::Relaxed);
    if measure {
        crate::osd::measure_frames(state);
    }
    if changed {
        tracing::debug!("sessions: {}", if running { "recording" } else { "nothing runs" });
    }
}

/// The history is off: what runs ends here, and nothing begins.
pub fn off(state: &AppState) {
    let service = &state.sessions;
    service.measure.store(false, Ordering::Relaxed);
    if !service.recording.swap(false, Ordering::Relaxed) {
        return;
    }
    let now = crate::history::now_ms();
    let mut kept = lock(&service.kept);
    let done = lock(&service.open).end_all(now);
    if let Some(store) = kept.as_mut() {
        store.add(done, now);
        store.write_open(&lock(&service.open).to_file());
    }
}

/// Records for other modules' tests.
#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    /// What the graphics card runs with, as the next second would note it.
    pub(crate) fn card(state: &AppState) -> Card {
        card::look(state)
    }

    /// Keeps a record of an hour for each of `games`: its id, and how many days ago. One
    /// given as `x.exe` is known only by that name.
    pub(crate) fn keep(state: &AppState, games: &[(&str, i64)]) {
        keep_on(state, games, None);
    }

    /// The same, played on `gpu`.
    pub(crate) fn keep_on(state: &AppState, games: &[(&str, i64)], gpu: Option<Card>) {
        let now = crate::history::now_ms();
        let done = games.iter().map(|&(game, days)| {
            let begin = now - days * 86_400_000;
            let bare = game.trim_end_matches(".exe");
            Session {
                id: begin.to_string(),
                name: if bare == game { game.to_uppercase() } else { game.into() },
                game: Some(bare.into()),
                program: Some(format!("{bare}.exe")),
                begin,
                end: begin + 3_600_000,
                played_ms: 3_600_000,
                gpu: gpu.clone(),
                ..Session::default()
            }
        });
        let done = done.collect();
        lock(&state.sessions.kept).as_mut().expect("opened").add(done, now);
    }
}

#[cfg(test)]
mod tests;
