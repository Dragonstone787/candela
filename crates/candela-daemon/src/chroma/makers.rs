//! The games that light through a maker's program onto the bus: a thread of its own
//! takes what they said from the register (`candela_games::maker_games`) and puts it
//! where the reactions and game effects find it. It also writes the register's file,
//! for something new at most every 30 s, for counts every 10 min, and when it stops, so neither the render loop nor a game waiting
//! for its answer ever waits on a disk.

use crate::state::{AppState, GameEntry, lock};
use candela_core::GameStatus;
use candela_core::signals::MAX_SIGNALS;
use candela_games::library::InstalledGame;
use candela_games::chroma::{ChromaHub, Player};
use candela_games::corsair::Look;
use candela_games::maker_games::{GameView, Kind, Known, Maker, MakerGames, Said, TRIAL, Trial, Who};
use serde_json::json;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// How often the file is written at most, for what is new in it.
const SAVE_EVERY: Duration = Duration::from_secs(30);
/// How often for how many times and when a name was heard, which changes all the time.
const COUNTS_EVERY: Duration = Duration::from_secs(600);
/// How long a game's values last on the bus; they are set again every [`BEAT`] while
/// the game is there.
const TTL: Duration = Duration::from_secs(3);
const BEAT: Duration = Duration::from_secs(1);
/// The shortest time between two looks: a game that says a hundred things a second
/// doesn't keep the thread going.
const SPACING: Duration = Duration::from_millis(20);
/// The largest file read.
const MAX_FILE: u64 = 8 << 20;
/// The `kind` of these games in the games list.
pub const KIND: &str = "maker";

/// The thread, while it runs.
pub struct Drain {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

/// Where the register is kept: next to the log, in the account's data folder. Nowhere
/// in tests.
fn file() -> Option<PathBuf> {
    (!cfg!(test)).then(|| crate::desktop::log_path().with_file_name("maker-games.json"))
}

/// Reads the register's file and starts the thread.
pub fn start(state: &Arc<AppState>) -> Option<Drain> {
    if let Some(text) = file().and_then(|f| candela_games::files::read_text(&f, MAX_FILE).ok()) {
        state.chroma.makers.read_file(&text);
    }
    if state.overrides.demo(&lock(&state.config)) {
        demo(&state.chroma.makers, Instant::now());
    }
    let stop = Arc::new(AtomicBool::new(false));
    let (st, flag) = (Arc::clone(state), Arc::clone(&stop));
    match std::thread::Builder::new().name("maker-games".into()).spawn(move || run(&st, &flag)) {
        Ok(thread) => Some(Drain { stop, thread }),
        Err(e) => {
            tracing::error!("cannot start the thread for games that light through a maker's program: {e}");
            None
        }
    }
}

impl Drain {
    /// Stops the thread and waits for it: the games leave the bus, the file is written.
    pub fn stop(self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = self.thread.join();
    }
}

fn run(state: &AppState, stop: &AtomicBool) {
    let makers = Arc::clone(&state.chroma.makers);
    let mut saved = Instant::now();
    let mut counted = Instant::now();
    let mut listed: Option<Instant> = None;
    let mut scene = None;
    while !stop.load(Ordering::SeqCst) && !state.shutdown.load(Ordering::Relaxed) {
        makers.wait(BEAT);
        take_over(state, &mut scene);
        sync(state);
        state.chroma.trials.end(&state.chroma.hub, Instant::now());
        if listed.is_none_or(|t| t.elapsed() >= BEAT) {
            list(state);
            listed = Some(Instant::now());
        }
        if saved.elapsed() >= SAVE_EVERY {
            let counts = counted.elapsed() >= COUNTS_EVERY;
            save(&makers, counts);
            saved = Instant::now();
            if counts {
                counted = saved;
            }
        }
        std::thread::sleep(SPACING);
    }
    for maker in Maker::ALL {
        makers.leave_all(maker);
    }
    sync(state);
    list(state);
    save(&makers, true);
}

/// The demo's games: one that told iCUE what happened in it and one that told SteelSeries
/// GG, each with its names, as if they had run and ended. Once: a demo started again
/// keeps what it heard.
pub fn demo(makers: &MakerGames, now: Instant) {
    let icue = Who { maker: Maker::Corsair, calls_itself: "FarCry6", title: "", app: "FarCry6.exe" };
    let racer = Who { maker: Maker::SteelSeries, calls_itself: "DEMO_RACER", title: "Demo Racer", app: "Demo Racer" };
    let said: [(&Who, &[Said]); 2] = [
        (&icue, &[
            Said::State("FC6_MenuMain"),
            Said::StateOver("FC6_MenuMain"),
            Said::State("FC_Day"),
            Said::Event("FC_Equip", None),
            Said::Event("FC_Melee", None),
            Said::Event("FC_Death", None),
            Said::StatesOver,
        ]),
        (&racer, &[
            Said::Declared("HEALTH", Kind::Value, Some([0.0, 100.0])),
            Said::Declared("BOOST", Kind::Value, Some([0.0, 100.0])),
            Said::Declared("BURNING", Kind::State, None),
            Said::Declared("LAP", Kind::Event, None),
            Said::Value("HEALTH", 75.0),
            Said::Value("BOOST", 40.0),
            Said::State("BURNING"),
            Said::Event("LAP", Some(1.0)),
            Said::StateOver("BURNING"),
        ]),
    ];
    for (who, said) in said {
        let id = candela_games::maker_games::id_of(who.maker, who.calls_itself);
        if id.and_then(|id| makers.names(&id)).is_some_and(|n| n.seen.is_some()) {
            continue;
        }
        for s in said {
            makers.hear(who, s, now);
        }
        makers.leave(who.maker, who.calls_itself);
    }
}

/// Tells the register what the running profile shows its own way, once its scene is
/// another one.
pub fn take_over(state: &AppState, seen: &mut Option<u32>) {
    let names = {
        let engine = lock(&state.engine);
        if *seen == Some(engine.scene_gen()) {
            return;
        }
        *seen = Some(engine.scene_gen());
        candela_core::game::names_taken(engine.scene())
    };
    if state.chroma.makers.take_over(&names) {
        tracing::debug!(names = names.taken.len(), "names of makers' games taken over by the profile");
    }
}

/// Whether a known game is on this PC: by its Steam app, its program, or a title that
/// is what it calls itself.
fn here(k: &Known, installed: &[InstalledGame]) -> bool {
    installed.iter().any(|g| {
        (k.steam_app.is_some() && g.steam_app == k.steam_app)
            || k.program.is_some_and(|p| g.programs.iter().any(|q| q.eq_ignore_ascii_case(p)))
            || same_title(&g.name, k.calls_itself)
    })
}

/// Whether a title in small letters without spaces is what a game calls itself.
fn same_title(title: &str, calls_itself: &str) -> bool {
    let bare = |s: &str| -> String { s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect() };
    let title = bare(title);
    !title.is_empty() && title == bare(calls_itself)
}

/// Puts these games into the games list, beside the integrations: every walk over the
/// games (the signals' catalogue, what holds updates back, the records of game times)
/// takes them as it takes the others.
pub fn list(state: &AppState) {
    let installed = crate::programs::installed_games();
    let cfg = state.chroma.lighting();
    let views = state.chroma.makers.list(&|k| here(k, &installed));
    let entries: BTreeMap<String, GameEntry> = views
        .into_iter()
        .map(|v| {
            let allowed = v.app.as_deref().is_some_and(|app| cfg.enabled(v.maker.source()) && !cfg.is_blocked(app));
            (v.id.clone(), entry(v, allowed, &installed))
        })
        .collect();
    let mut games = lock(&state.games);
    games.retain(|id, g| g.kind != KIND || entries.contains_key(id));
    for (id, e) in entries {
        // An adapter of the same id is the user's own: it stays.
        if games.get(&id).is_none_or(|g| g.kind == KIND) {
            games.insert(id, e);
        }
    }
}

/// One game's entry. Where it says less about itself than the installed game of the
/// same title, that one's Steam app and program fill in.
fn entry(v: GameView, allowed: bool, installed: &[InstalledGame]) -> GameEntry {
    let found = installed.iter().find(|g| same_title(&g.name, &v.calls_itself) || (v.steam_app.is_some() && g.steam_app == v.steam_app));
    let steam_app = v.steam_app.or_else(|| found.and_then(|g| g.steam_app));
    let program = v.program.clone().or_else(|| found.and_then(|g| g.plays().into_iter().next()));
    let running = v.running && allowed;
    GameEntry {
        id: v.id.clone(),
        name: v.name.clone(),
        kind: KIND.into(),
        status: GameStatus {
            game: v.id.clone(),
            running,
            in_match: false,
            detail: None,
            info: Some(json!({
                "source": "maker",
                "maker": v.maker,
                "calls_itself": v.calls_itself,
                "steam_app": steam_app,
                "program": program,
                "seen": v.seen,
                "sends": v.sends,
            })),
        },
        signals: v.signals,
        events: v.events,
        values: if running { v.values } else { BTreeMap::new() },
        diagnostics: Default::default(),
    }
}

/// Puts what the games said onto the bus. A game whose source is off, or which the
/// settings block, sends nothing and leaves it.
pub fn sync(state: &AppState) {
    let cfg = state.chroma.lighting();
    let out = state.chroma.makers.take(&|maker, app| cfg.enabled(maker.source()) && !cfg.is_blocked(app));
    if !out.gone.is_empty() || !out.values.is_empty() {
        let mut bus = lock(&state.signals);
        for prefix in &out.gone {
            bus.remove_prefix(prefix);
        }
        bus.extend_within(out.values, TTL, MAX_SIGNALS);
    }
    for ev in out.events {
        state.push_event(ev);
    }
}

/// Writes the register's file if something in it is new, with `counts` also if only
/// something was heard again.
fn save(makers: &MakerGames, counts: bool) {
    let Some(path) = file() else { return };
    if let Some(text) = makers.to_file(counts)
        && let Err(e) = candela_games::files::write(&path, text.as_bytes())
    {
        tracing::warn!("the games of makers' programs aren't kept: {e}");
    }
}

/// The number of the hub's app that shows a trial, one for each maker.
fn trial_number(maker: Maker) -> u32 {
    u32::MAX - maker as u32
}

/// How long a trial stays in the hub's list of apps: until its look has faded too.
const TRIAL_LISTED: Duration = TRIAL.saturating_add(Duration::from_secs(1));

/// When each maker's trial leaves the hub's list of apps. A new trial takes the place of
/// the one before, so however many are asked for there is one for each maker.
#[derive(Default)]
pub struct Trials {
    until: Mutex<[Option<Instant>; Maker::ALL.len()]>,
}

impl Trials {
    fn begin(&self, maker: Maker, now: Instant) {
        lock(&self.until)[maker as usize] = Some(now + TRIAL_LISTED);
    }

    /// Takes the trials that are over from the hub's list.
    fn end(&self, hub: &ChromaHub, now: Instant) {
        let mut until = lock(&self.until);
        for maker in Maker::ALL {
            let slot = &mut until[maker as usize];
            if slot.is_some_and(|t| now >= t) {
                *slot = None;
                hub.stop(maker.source(), trial_number(maker));
            }
        }
    }
}

/// Shows Candela's own look of a name of a game for a moment, as if the game had said
/// it. False when the maker's source is off, so nothing can show.
pub fn try_look(chroma: &super::ChromaService, maker: Maker, title: &str, name: &str, look: Look, kind: Kind) -> bool {
    if !chroma.lighting().enabled(maker.source()) {
        return false;
    }
    let now = Instant::now();
    let trial = Trial::new(name, look, kind, now);
    let player = Player { source: maker.source(), number: trial_number(maker), pid: None, title, exe: "" };
    chroma.hub.play(&player, Arc::new(trial), Some(name), now);
    // Gone from the hub's list once it is over (see `run`).
    chroma.trials.begin(maker, now);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_trial_leaves_the_list_of_apps_and_a_new_one_takes_its_place() {
        let mut cfg = crate::config::Config::default();
        cfg.games.corsair.enabled = true;
        cfg.games.asus.enabled = false;
        let chroma = crate::chroma::ChromaService::new(&cfg.games.game_lighting());
        let start = Instant::now();
        let listed = || chroma.hub.status(None, &|_| false, start).len();
        let look = Look::of("FC6_Spotted", true).expect("a look for a name of Far Cry 6");
        // As many as anyone cares to ask for: one app, and no thread of its own.
        for _ in 0..200 {
            assert!(try_look(&chroma, Maker::Corsair, "Far Cry 6", "FC6_Spotted", look, Kind::Event));
        }
        assert_eq!(listed(), 1);
        chroma.trials.end(&chroma.hub, start + TRIAL);
        assert_eq!(listed(), 1, "its look may still fade");
        chroma.trials.end(&chroma.hub, Instant::now() + TRIAL_LISTED);
        assert_eq!(listed(), 0);
        assert!(!try_look(&chroma, Maker::Asus, "", "Shot", look, Kind::Event), "its source is off");
    }
}
