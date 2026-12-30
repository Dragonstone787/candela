//! Programs that start with a game (`games.companions`): when one of a rule's games
//! or programs starts, Candela starts the rule's own program (TrackIR for War Thunder
//! and Star Citizen), and can ask it to close again after the last one has ended.
//!
//! - A thread looks every [`EVERY`] at the process list the games use (no process is
//!   opened), and only while there are rules.
//! - A game (`games`) runs when `programs.rs` says so, as on the Games page: one of
//!   its own programs, from its folder. A program (`when`) runs when one of its file
//!   name does, wherever it is.
//! - A rule acts when its games and programs go from "none runs" to "one runs". What
//!   already runs when Candela starts, when the rule is made or gets other games or
//!   programs, or when a game is found on this PC, is where it starts from, not a
//!   start. The games have ended once none was seen for [`END_PATIENCE`]: a launcher
//!   handing over to the game is no end.
//! - The program starts once per game start, and not while one of the same file name
//!   runs. A shortcut's target is read from its file; one that names none (some
//!   Store apps) starts without that check, and can't be closed.
//! - It starts through Explorer, so as the signed-in user without administrator
//!   rights (`elevation::start_unelevated`), whatever rights Candela has. There is
//!   no other way in here: a path in the user's own settings must never run with
//!   Candela's rights. While Explorer isn't there it tries again for [`START_FOR`].
//! - It closes only what the rule itself started, and only by asking (`WM_CLOSE`, as
//!   its × does). Nothing is ever ended by force. After Candela restarts it no longer
//!   knows what it started, and leaves it open.
//!
//! [`Engine`] decides (pure, for the tests); [`Os`] is what Windows does.
//! Route: `GET /api/games/companions`, for this PC only.

use crate::programs::{self, Runs};
use crate::state::{AppState, lock};
use crate::web::{ApiResult, Peer, St, from_this_pc};
use axum::Json;
use axum::extract::State;
use candela_games::companions::{CompanionRule, file_name};
use candela_games::{Named, program_key};
use serde::Serialize;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How often it looks.
const EVERY: Duration = Duration::from_secs(2);
/// The games have ended when none was seen for this long.
const END_PATIENCE: Duration = Duration::from_secs(10);
/// How long, and how often, starting a program is tried while Explorer isn't there.
const START_FOR: Duration = Duration::from_secs(60);
const RETRY: Duration = Duration::from_secs(4);
/// How long a program may take to close, or to show a window to ask.
const CLOSE_FOR: Duration = Duration::from_secs(15);
/// How long a program just started may be missing from the process list.
const APPEARS: Duration = Duration::from_secs(6);

/// What tells a rule from the others: its program and arguments.
type Key = (String, String);

/// What became of a rule's program.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Phase {
    /// The rule is off.
    Off,
    /// None of its games and programs has started yet.
    #[default]
    Waiting,
    Starting,
    /// Started at this time (Unix seconds).
    Started { at: u64 },
    /// It ran already, so it wasn't started and won't be closed.
    AlreadyRunning,
    Failed { error: String },
    Closing,
    /// It has ended.
    Closed { at: u64 },
    /// It was asked to close, or has no window to ask, and still runs.
    StillOpen,
}

/// What starting a program came to.
#[derive(Clone, Debug, PartialEq)]
enum Outcome {
    /// Started; its file name, if known.
    Started(Option<String>),
    /// A program of this file name runs already.
    AlreadyRunning(String),
    /// Not now: worth trying again.
    Later(String),
    /// Trying again won't help.
    Never(String),
}

/// Something for the thread to do.
#[derive(Clone, Debug, PartialEq)]
enum Do {
    Start { key: Key, program: String, args: String },
    /// Ask the program of this file name to close, then tell [`Engine::asked`].
    Close { key: Key, name: String },
}

/// A program this rule started.
struct Ours {
    name: Option<String>,
    /// It was in the process list; and since when it no longer is.
    seen: bool,
    gone: Option<Instant>,
}

struct Closing {
    name: String,
    since: Instant,
    seen: bool,
    asked: bool,
}

/// How often a rule's games are looked up again (a data source may have been added).
const LOOK_UP: Duration = Duration::from_secs(10);

/// The games the rules name, as the list of programs last had them.
#[derive(Default)]
struct Library {
    /// When that was, by which look at the installed games.
    read: Option<(Instant, Instant)>,
    ids: BTreeSet<String>,
    runs: BTreeMap<String, Runs>,
}

impl Library {
    /// Takes how the games `ids` are found now. One that isn't found any more keeps
    /// what was known: a store's file that can't be read for a moment ends no game.
    fn take(&mut self, ids: BTreeSet<String>, found: BTreeMap<String, Runs>) {
        self.runs.retain(|id, _| ids.contains(id));
        self.runs.extend(found);
        self.ids = ids;
    }

    /// The names of the programs that tell which of the games run.
    fn names(&self) -> BTreeSet<String> {
        self.runs.values().flat_map(Runs::names).cloned().collect()
    }
}

/// A rule at one look.
struct Watched {
    rule: CompanionRule,
    /// How each of its games is told to run; none for one that isn't on this PC.
    games: Vec<Option<Runs>>,
    /// Whether one of its games runs.
    plays: bool,
}

impl Watched {
    /// `rule` with its games from `library`, and `running` programs.
    fn new(rule: CompanionRule, library: &Library, running: &[Named]) -> Self {
        let games: Vec<Option<Runs>> = rule.games.iter().map(|g| library.runs.get(g).cloned()).collect();
        // A tool in the game's folder doesn't count as the game that starts it.
        let own = (!rule.is_shortcut()).then(|| program_key(file_name(&rule.program)));
        let plays = running.iter().any(|p| own.as_ref() != Some(&p.name) && games.iter().flatten().any(|g| g.is(p)));
        Self { rule, games, plays }
    }
}

/// One rule's memory.
struct Track {
    when: Vec<String>,
    games: Vec<Option<Runs>>,
    close: bool,
    /// Whether one of its games or programs runs.
    active: bool,
    /// When one was last seen.
    last: Instant,
    phase: Phase,
    /// The program's file name, once known.
    target: Option<String>,
    /// A start being tried: until when, and when next.
    pending: Option<(Instant, Instant)>,
    /// A thread is starting it now.
    in_flight: bool,
    ours: Option<Ours>,
    closing: Option<Closing>,
}

impl Track {
    fn fail(&mut self, program: &str, error: String) {
        tracing::warn!("could not start {} with its game: {error}", file_name(program));
        self.pending = None;
        self.phase = Phase::Failed { error };
    }
}

/// Decides what to start and close, from what runs.
#[derive(Default)]
pub struct Engine {
    tracks: BTreeMap<Key, Track>,
}

impl Engine {
    /// One look: `running` tells whether a program of a file name runs, `wall` is the
    /// time in Unix seconds.
    fn step(&mut self, now: Instant, wall: u64, rules: &[Watched], running: &dyn Fn(&str) -> bool) -> Vec<Do> {
        let on: BTreeMap<Key, &Watched> = rules.iter().filter(|w| w.rule.enabled).map(|w| (w.rule.key(), w)).collect();
        self.tracks.retain(|k, _| on.contains_key(k));
        let mut todo = Vec::new();
        let mut handed_over = Vec::new();
        for (key, watched) in on {
            let rule = &watched.rule;
            let runs = watched.plays || rule.when.iter().any(|w| running(w));
            let t = self.tracks.entry(key.clone()).or_insert_with(|| Track {
                when: rule.when.clone(),
                games: watched.games.clone(),
                close: rule.close,
                active: runs,
                last: now,
                phase: Phase::Waiting,
                target: None,
                pending: None,
                in_flight: false,
                ours: None,
                closing: None,
            });
            t.close = rule.close;
            if t.when != rule.when || t.games != watched.games {
                t.when = rule.when.clone();
                t.games = watched.games.clone();
                // A game added while it runs is no start.
                if !t.active {
                    t.active = runs;
                    t.last = now;
                }
            }
            if runs {
                t.last = now;
                if !t.active {
                    t.active = true;
                    t.pending = Some((now + START_FOR, now));
                    t.phase = Phase::Starting;
                }
            } else if t.active && now.saturating_duration_since(t.last) >= END_PATIENCE {
                t.active = false;
                if t.pending.take().is_some() {
                    t.phase = Phase::Waiting;
                }
            }

            // What it started may end by itself: from then on it is no longer the rule's.
            if let Some(ours) = &mut t.ours
                && let Some(name) = &ours.name
            {
                if running(name) {
                    ours.seen = true;
                    ours.gone = None;
                } else if ours.seen && now.saturating_duration_since(*ours.gone.get_or_insert(now)) >= END_PATIENCE {
                    t.ours = None;
                    t.phase = Phase::Closed { at: wall };
                }
            }
            if !t.active && !t.in_flight && let Some(ours) = t.ours.take() {
                match ours.name {
                    Some(name) => handed_over.push((key.clone(), name, ours.seen)),
                    None if t.close => t.phase = Phase::StillOpen,
                    None => {}
                }
            }

            if let Some(c) = &mut t.closing {
                let waited = now.saturating_duration_since(c.since);
                let runs = running(&c.name);
                c.seen |= runs;
                let done = if !runs && (c.seen || waited >= APPEARS) {
                    Some(Phase::Closed { at: wall })
                } else if waited >= CLOSE_FOR {
                    Some(Phase::StillOpen)
                } else {
                    None
                };
                if let Some(phase) = done {
                    t.closing = None;
                    if t.pending.is_none() {
                        t.phase = phase;
                    }
                } else if runs && !c.asked {
                    todo.push(Do::Close { key: key.clone(), name: c.name.clone() });
                }
            }

            // A program still closing from the last game is waited for.
            if let Some((until, next)) = t.pending
                && t.closing.is_none()
            {
                if t.in_flight {
                    if now >= until {
                        t.fail(&rule.program, "Windows did not answer".into());
                    }
                } else if now >= next {
                    t.in_flight = true;
                    todo.push(Do::Start { key: key.clone(), program: rule.program.clone(), args: rule.args.clone() });
                }
            }
        }
        // A program whose games ended: another rule whose game runs may want it too,
        // and closes it later then.
        for (key, name, seen) in handed_over {
            let wants = |t: &Track| t.active && t.target.as_deref().is_some_and(|n| program_key(n) == program_key(&name));
            if let Some((_, other)) = self.tracks.iter_mut().find(|(k, t)| **k != key && wants(t)) {
                if other.ours.is_none() {
                    other.ours = Some(Ours { name: Some(name), seen, gone: None });
                }
                continue;
            }
            if let Some(t) = self.tracks.get_mut(&key).filter(|t| t.close) {
                t.phase = Phase::Closing;
                if running(&name) {
                    todo.push(Do::Close { key, name: name.clone() });
                }
                t.closing = Some(Closing { name, since: now, seen, asked: false });
            }
        }
        todo
    }

    /// A start came to `outcome`.
    fn started(&mut self, key: &Key, now: Instant, wall: u64, program: &str, outcome: Outcome) {
        let Some(t) = self.tracks.get_mut(key) else { return };
        t.in_flight = false;
        match outcome {
            // Also after its game has ended meanwhile: the next look closes it then.
            Outcome::Started(name) => {
                tracing::info!("started {} with its game", file_name(program));
                t.pending = None;
                t.phase = Phase::Started { at: wall };
                t.target = name.clone();
                t.ours = Some(Ours { name, seen: false, gone: None });
            }
            Outcome::AlreadyRunning(name) => {
                t.target = Some(name);
                if t.pending.take().is_some() {
                    t.phase = Phase::AlreadyRunning;
                }
            }
            Outcome::Later(error) => {
                if let Some((until, _)) = t.pending {
                    if now + RETRY > until {
                        t.fail(program, error);
                    } else {
                        t.pending = Some((until, now + RETRY));
                    }
                }
            }
            Outcome::Never(error) => {
                if t.pending.is_some() {
                    t.fail(program, error);
                }
            }
        }
    }

    /// A [`Do::Close`] was done: `asked` when the program had a window to ask. One
    /// without is looked at again (it may just be starting), one that was asked isn't
    /// asked twice: it may be asking the user whether to save.
    fn asked(&mut self, key: &Key, asked: bool) {
        if let Some(c) = self.tracks.get_mut(key).and_then(|t| t.closing.as_mut()) {
            c.asked |= asked;
        }
    }

    /// What became of the program of `rule`.
    fn phase(&self, rule: &CompanionRule) -> Phase {
        if !rule.enabled {
            return Phase::Off;
        }
        self.tracks.get(&rule.key()).map(|t| t.phase.clone()).unwrap_or_default()
    }
}

/// What Windows does for the rules.
trait Os: Send + Sync {
    /// The file name of the program that `program` starts, if it can be told.
    fn target(&self, program: &str) -> Option<String>;
    /// Whether a program of this file name runs in the user's session.
    fn running(&self, name: &str) -> bool;
    /// Starts a program, never with administrator rights. `Err`: why not, and
    /// whether trying again may help.
    fn start(&self, program: &str, args: &str) -> Result<(), (String, bool)>;
    /// Asks the programs of this file name to close; whether there was a window to ask.
    fn close(&self, name: &str) -> bool;
}

/// Starts `program` once as the signed-in user, never with administrator rights: for the
/// benchmark programs the GPU benchmark knows (`gpu_bench/installed.rs`).
pub(crate) fn start_as_user(state: &AppState, program: &Path, args: &str) -> Result<(), String> {
    let system = imp::System(Arc::clone(&state.game_ctx.processes));
    system.start(&program.display().to_string(), args).map_err(|(why, _)| why)
}

/// Asks the programs of this file name to close, as their × does.
pub(crate) fn ask_to_close(state: &AppState, name: &str) -> bool {
    imp::System(Arc::clone(&state.game_ctx.processes)).close(name)
}

/// One try at starting a program.
fn attempt(os: &dyn Os, program: &str, args: &str) -> Outcome {
    let target = os.target(program);
    if let Some(name) = target.as_ref().filter(|n| os.running(n)) {
        return Outcome::AlreadyRunning(name.clone());
    }
    match os.start(program, args) {
        Ok(()) => Outcome::Started(target),
        Err((error, true)) => Outcome::Later(error),
        Err((error, false)) => Outcome::Never(error),
    }
}

/// The file name of the program a path starts, with a shortcut's target read by
/// `read` (its path; nothing for a shortcut without one).
#[cfg_attr(not(windows), allow(dead_code))]
fn target_of(program: &str, read: impl Fn(&Path) -> Option<String>) -> Option<String> {
    let exe = |path: &str| {
        let name = file_name(path.trim());
        name.to_lowercase().ends_with(".exe").then(|| name.to_string())
    };
    if program.to_lowercase().ends_with(".lnk") {
        return read(Path::new(program)).and_then(|t| exe(&t));
    }
    exe(program)
}

/// The rules' memory, part of [`AppState`].
#[derive(Default)]
pub struct Companions {
    engine: Mutex<Engine>,
    library: Mutex<Library>,
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Starts the thread.
pub fn spawn(state: Arc<AppState>) {
    let os: Arc<dyn Os> = Arc::new(imp::System(Arc::clone(&state.game_ctx.processes)));
    let started = std::thread::Builder::new().name("companions".into()).spawn(move || {
        loop {
            std::thread::sleep(EVERY);
            tick(&state, &os);
        }
    });
    if let Err(e) = started {
        tracing::error!("cannot watch for games that start other programs: {e}");
    }
}

/// The rules with what is known of their games now. Those with games wait for the
/// first look at the installed games: what runs then is no start.
fn watched(state: &AppState, rules: Vec<CompanionRule>) -> Vec<Watched> {
    let mut library = lock(&state.companions.library);
    let ids: BTreeSet<String> = rules.iter().flat_map(|r| r.games.iter().cloned()).collect();
    if ids.is_empty() {
        *library = Library::default();
        return rules.into_iter().map(|r| Watched::new(r, &library, &[])).collect();
    }
    let Some(look) = programs::looked_at() else {
        return rules.into_iter().filter(|r| r.games.is_empty()).map(|r| Watched::new(r, &library, &[])).collect();
    };
    if library.ids != ids || library.read.is_none_or(|(at, by)| by != look || at.elapsed() >= LOOK_UP) {
        let found = programs::library_runs(state, &ids);
        library.take(ids, found);
        library.read = Some((Instant::now(), look));
    }
    let processes = &state.game_ctx.processes;
    // A game that wasn't on this PC at the last look, and may be now.
    if library.ids.iter().any(|id| !library.runs.contains_key(id) && processes.is_running(id)) {
        programs::look_again();
    }
    let running = processes.named(&library.names());
    rules.into_iter().map(|r| Watched::new(r, &library, &running)).collect()
}

/// Looks once, and does what the rules ask.
fn tick(state: &Arc<AppState>, os: &Arc<dyn Os>) {
    // A rule edited into the file by hand is checked here too.
    let rules: Vec<CompanionRule> =
        lock(&state.config).games.companions.iter().filter(|r| r.enabled && r.check().is_ok()).cloned().collect();
    if rules.is_empty() {
        lock(&state.companions.engine).tracks.clear();
        return; // The process list isn't read.
    }
    // Just started, or the first rule in a while: an old or empty list is no news.
    if !state.game_ctx.processes.ready() {
        return;
    }
    let rules = watched(state, rules);
    let todo = lock(&state.companions.engine).step(Instant::now(), unix_now(), &rules, &|name| os.running(name));
    for x in todo {
        match x {
            Do::Start { key, program, args } => {
                // On a thread of its own: Explorer may take its time, or hang.
                let (st, os, k, p) = (Arc::clone(state), Arc::clone(os), key.clone(), program.clone());
                let spawned = std::thread::Builder::new().name("companion-start".into()).spawn(move || {
                    let outcome = attempt(&*os, &p, &args);
                    lock(&st.companions.engine).started(&k, Instant::now(), unix_now(), &p, outcome);
                });
                if let Err(e) = spawned {
                    let outcome = Outcome::Later(e.to_string());
                    lock(&state.companions.engine).started(&key, Instant::now(), unix_now(), &program, outcome);
                }
            }
            Do::Close { key, name } => {
                let asked = os.close(&name);
                if asked {
                    tracing::info!("asked {name} to close: its game has ended");
                }
                lock(&state.companions.engine).asked(&key, asked);
            }
        }
    }
}

/// `GET /api/games/companions`: what became of each rule's program, in the order of
/// `games.companions`. For this PC only: it names programs by their paths.
pub async fn status(State(s): St, peer: Option<Peer>) -> ApiResult {
    from_this_pc(peer)?;
    let rules = lock(&s.config).games.companions.clone();
    let engine = lock(&s.companions.engine);
    let list: Vec<_> = rules
        .iter()
        .map(|r| {
            let mut v = json!(engine.phase(r));
            v["program"] = json!(r.program);
            v["args"] = json!(r.args);
            v
        })
        .collect();
    Ok(Json(json!({ "rules": list })))
}

#[cfg(windows)]
#[path = "companions/win.rs"]
mod imp;

#[cfg(not(windows))]
mod imp {
    use candela_games::ProcessWatcher;
    use std::sync::Arc;

    /// Elsewhere nothing starts: the rules are for Windows programs.
    pub struct System(pub Arc<ProcessWatcher>);

    impl super::Os for System {
        fn target(&self, _: &str) -> Option<String> {
            None
        }
        fn running(&self, name: &str) -> bool {
            self.0.is_running(name)
        }
        fn start(&self, _: &str, _: &str) -> Result<(), (String, bool)> {
            Err(("only possible on Windows".into(), false))
        }
        fn close(&self, _: &str) -> bool {
            false
        }
    }
}

#[cfg(test)]
#[path = "companions/tests.rs"]
mod tests;
