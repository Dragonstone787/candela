//! Game integration threads: each polls its game, publishes values as signals and
//! queues events for the reactions.
//!
//! Every integration runs on a thread of its own with its own stop flag. Saving
//! an adapter, importing one or changing the games settings
//! starts again only the integrations whose definition changed
//! ([`reload_changed`]); the adapters page's Reload starts every one again
//! ([`spawn_all`]). A thread that is stopped is waited for before its replacement
//! starts: each source is dropped when its thread ends, so script adapters have
//! killed their process and UDP adapters have freed their port first.
//!
//! A game that stops answering for a moment doesn't count as gone at once: it
//! counts as not running only after [`STOP_MISSES`] polls in a row and
//! [`STOP_GRACE`] without a running answer. Until then its status and values stay
//! as they were, so a lost request or a hiccup in a game's telemetry doesn't
//! flash the lighting, switch profiles or let an update in.
//!
//! Each poll runs under a [`crate::supervise::Guard`]: a panic (a bug, likely in
//! parsing what a game sent) makes the game count as stopped at once, without
//! that grace, and the thread polls again after a growing pause.

use crate::state::{AppState, GameEntry, lock};
use candela_core::{GameSource, GameStatus};
use candela_games::AdapterInfo;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// How long stopping waits for the threads to finish their current poll.
const STOP_TIMEOUT: Duration = Duration::from_secs(5);
/// A running game counts as stopped only after this long without a running
/// answer ...
pub const STOP_GRACE: Duration = Duration::from_secs(3);
/// ... and this many polls in a row that said it isn't running.
pub const STOP_MISSES: u32 = 2;

/// The running integrations; without what stays on this PC unless `local`.
pub fn shown(state: &AppState, local: bool) -> std::collections::BTreeMap<String, GameEntry> {
    let mut games = lock(&state.games).clone();
    // A path holds the account's name: other computers get the file's name.
    if !local {
        for g in games.values_mut() {
            let file = g.status.info.as_mut().and_then(|i| i.pointer_mut("/limits/file"));
            if let Some(f) = file.filter(|f| f.is_string()) {
                let name = std::path::Path::new(f.as_str().unwrap_or_default()).file_name().map(|n| n.to_string_lossy().into_owned());
                *f = serde_json::json!(name);
            }
        }
    }
    games
}

/// The running integration threads, and the one that brings the games of makers'
/// programs onto the bus (it runs from the first start on, through every reload).
#[derive(Default)]
pub struct Threads(Vec<Running>, Option<crate::chroma::makers::Drain>);

struct Running {
    id: String,
    /// What the integration was built from (see [`candela_games::Built`]).
    fingerprint: u64,
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

/// What a (re)load found.
#[derive(Clone, Debug, Default)]
pub struct Reload {
    /// Integrations now running, built-in ones included.
    pub running: usize,
    /// Adapters that could not be loaded, as `"file name: error"` (and the
    /// adapters folder's problem, if it has one).
    pub errors: Vec<String>,
}

/// Stops the running integrations, re-reads the adapter files and starts every
/// enabled integration. Blocking (it waits for the old threads); call it from a
/// blocking context.
pub fn spawn_all(state: &Arc<AppState>) -> Reload {
    let mut threads = lock(&state.game_threads);
    stop(state, std::mem::take(&mut threads.0));
    lock(&state.games).clear();
    // The games of makers' programs aren't threads here: back at once.
    crate::chroma::makers::list(state);
    state.game_ctx.push.clear();
    let plan = plan(state);
    let reload = start(state, &mut threads, plan, &HashSet::new());
    state.minecraft_file.sync(&state.game_ctx.push);
    if threads.1.is_none() {
        threads.1 = crate::chroma::makers::start(state);
    }
    reload
}

/// Re-reads the settings and adapter files and starts again only what changed:
/// integrations whose definition changed are stopped and started anew, removed or
/// disabled ones are stopped, new ones started; the others keep running
/// untouched. Blocking; call it from a blocking context.
pub fn reload_changed(state: &Arc<AppState>) -> Reload {
    let mut threads = lock(&state.game_threads);
    let plan = plan(state);
    let wanted: HashMap<String, u64> = plan.runnable().into_iter().collect();
    let (keep, changed): (Vec<Running>, Vec<Running>) = std::mem::take(&mut threads.0)
        .into_iter()
        .partition(|r| wanted.get(&r.id) == Some(&r.fingerprint) && !r.thread.is_finished());
    for r in &changed {
        // A changed push adapter gets its inbox back when it is built again.
        state.game_ctx.push.unregister(&r.id);
    }
    stop(state, changed);
    threads.0 = keep;
    let unchanged: HashSet<String> = threads.0.iter().map(|r| r.id.clone()).collect();
    let reload = start(state, &mut threads, plan, &unchanged);
    state.minecraft_file.sync(&state.game_ctx.push);
    if threads.1.is_none() {
        threads.1 = crate::chroma::makers::start(state);
    }
    reload
}

/// What the settings and the adapters folder would run. War Thunder is an
/// optional module: until installed it neither runs nor is listed.
fn plan(state: &AppState) -> candela_games::Plan {
    let (mut games, wt) = {
        let cfg = lock(&state.config);
        (cfg.games.clone(), crate::modules::installed(&cfg, crate::modules::WAR_THUNDER))
    };
    if !wt {
        games.war_thunder.enabled = false;
    }
    let mut plan = candela_games::plan(&games, &state.game_ctx);
    if !wt {
        plan.adapters.retain(|a| a.id != candela_games::WAR_THUNDER_ID);
    }
    plan
}

/// Stops every integration and waits for the threads to end (at shutdown). The
/// Minecraft mod's file goes too.
pub fn stop_all(state: &AppState) {
    let mut threads = lock(&state.game_threads);
    stop(state, std::mem::take(&mut threads.0));
    if let Some(drain) = threads.1.take() {
        drain.stop();
    }
    lock(&state.games).clear();
    state.minecraft_file.remove();
}

/// Builds and starts the integrations of `plan` that aren't in `running` yet, and
/// records what the plan found.
fn start(state: &Arc<AppState>, threads: &mut Threads, plan: candela_games::Plan, running: &HashSet<String>) -> Reload {
    let kinds: HashMap<String, String> = plan
        .adapters
        .iter()
        .filter(|a| a.error.is_none())
        .map(|a| (a.id.clone(), a.kind.clone()))
        .collect();
    let mut errors: Vec<String> = plan.adapters.iter().filter_map(load_error).collect();
    if let Some(e) = &plan.folder_error {
        errors.insert(0, e.clone());
    }
    *lock(&state.adapters) = plan.adapters.clone();
    for built in plan.build(&state.game_ctx, |id, _| !running.contains(id)) {
        let id = built.source.id().to_string();
        let kind = kinds.get(&id).cloned().unwrap_or_else(|| "builtin".into());
        let stop = Arc::new(AtomicBool::new(false));
        let (st, flag, src) = (Arc::clone(state), Arc::clone(&stop), built.source);
        let spawned = std::thread::Builder::new()
            .name(format!("game-{id}"))
            .spawn(move || run(st, src, kind, flag));
        match spawned {
            Ok(thread) => threads.0.push(Running {
                id,
                fingerprint: built.fingerprint,
                stop,
                thread,
            }),
            Err(e) => tracing::error!("cannot start game thread: {e}"),
        }
    }
    Reload {
        running: threads.0.len(),
        errors,
    }
}

/// `"cs2.json: <error>"` for an adapter that could not be loaded.
fn load_error(a: &AdapterInfo) -> Option<String> {
    let error = a.error.as_ref()?;
    let name = a
        .file
        .as_ref()
        .and_then(|f| f.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| a.id.clone());
    Some(format!("{name}: {error}"))
}

/// Tells these threads to stop and waits for them, giving up on any still busy
/// after `STOP_TIMEOUT`. Their entries go from the games list.
fn stop(state: &AppState, list: Vec<Running>) {
    for r in &list {
        r.stop.store(true, Ordering::SeqCst);
    }
    state.shutdown.ring();
    let deadline = Instant::now() + STOP_TIMEOUT;
    for r in list {
        while !r.thread.is_finished() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        if r.thread.is_finished() {
            let _ = r.thread.join();
        } else {
            tracing::warn!(
                "{:?} did not stop within {} s; leaving it behind",
                r.thread.thread().name().unwrap_or("a game thread"),
                STOP_TIMEOUT.as_secs()
            );
        }
        lock(&state.games).remove(&r.id);
    }
}

fn alive(state: &AppState, stop: &AtomicBool) -> bool {
    !state.shutdown.load(Ordering::Relaxed) && !stop.load(Ordering::SeqCst)
}

/// Whether a game counts as running, from what its polls say: a running answer
/// counts at once, "not running" only after [`STOP_MISSES`] polls in a row and
/// [`STOP_GRACE`] since the last running one.
#[derive(Debug, Default)]
struct Debounce {
    running: bool,
    misses: u32,
    last_running: Option<Instant>,
}

impl Debounce {
    /// Takes one poll's answer; returns whether the game counts as running.
    fn update(&mut self, running: bool, now: Instant) -> bool {
        if running {
            self.misses = 0;
            self.last_running = Some(now);
            self.running = true;
        } else if self.running {
            self.misses += 1;
            let quiet = self.last_running.map_or(Duration::MAX, |t| now.saturating_duration_since(t));
            self.running = self.misses < STOP_MISSES || quiet < STOP_GRACE;
        }
        self.running
    }
}

fn run(state: Arc<AppState>, mut src: Box<dyn GameSource>, kind: String, stop: Arc<AtomicBool>) {
    let id = src.id().to_string();
    let prefix = format!("{id}.");
    lock(&state.games).insert(
        id.clone(),
        GameEntry {
            id: id.clone(),
            name: src.display_name().to_string(),
            kind,
            status: GameStatus {
                game: id.clone(),
                ..Default::default()
            },
            signals: src.signals(),
            events: src.events(),
            values: Default::default(),
            diagnostics: src.diagnostics(),
        },
    );
    tracing::info!("game integration started: {:?}", src.display_name());
    let name = src.display_name().to_string();

    let mut shown = Debounce::default();
    // The signal list was full (logged once).
    let mut told_full = false;
    // Adapters parse what games and other programs send, the least trusted input
    // there is: a bug there must not end the integration, nor leave the game
    // showing as running (which also holds updates back).
    let mut guard = crate::supervise::Guard::new("a game integration");
    while alive(&state, &stop) {
        let round = guard.run(|| poll(&state, &mut *src, &stop, &mut shown, &mut told_full));
        let wait = match round {
            Ok(Some(wait)) => wait,
            Ok(None) => break, // Stopped: a newer thread may own this id's state now.
            Err(wait) => {
                if !alive(&state, &stop) {
                    break;
                }
                failed(&state, &name, &id, &prefix);
                shown = Debounce::default();
                wait
            }
        };
        let deadline = Instant::now() + wait;
        state.shutdown.wait_while(deadline, || !stop.load(Ordering::SeqCst));
    }
    lock(&state.signals).remove_prefix(&prefix);
    // Dropped before the thread ends, so a reload that joins it knows the source
    // has released everything (script adapters kill their process on drop).
    drop(src);
    tracing::info!("game integration stopped: {name:?}");
}

/// After a panic in a poll: the game counts as stopped (its values leave the
/// signals, its status shows it not running) until a poll says otherwise.
fn failed(state: &AppState, name: &str, id: &str, prefix: &str) {
    lock(&state.signals).remove_prefix(prefix);
    if let Some(g) = lock(&state.games).get_mut(id) {
        g.status = GameStatus {
            game: id.to_string(),
            ..Default::default()
        };
        g.values = Default::default();
    }
    state
        .game_log
        .from(name, "stopped by an error in Candela (the service log has it); trying again");
}

/// One poll: publishes the game's values, events and status. `None` when the
/// thread was told to stop meanwhile, else the pause before the next poll.
fn poll(
    state: &AppState,
    src: &mut dyn GameSource,
    stop: &AtomicBool,
    shown: &mut Debounce,
    told_full: &mut bool,
) -> Option<Duration> {
    let id = src.id().to_string();
    let prefix = format!("{id}.");
    let update = src.poll();
    if !alive(state, stop) {
        return None;
    }
    for line in &update.log {
        state.game_log.from(src.display_name(), line);
    }
    let was_running = shown.running;
    let running = shown.update(update.status.running, Instant::now());
    // Shown as running although this poll said otherwise: everything stays.
    let holding = running && !update.status.running;
    {
        let mut signals = lock(&state.signals);
        if update.status.running {
            let ttl = candela_core::signals::game_ttl(src.poll_interval(&update.status));
            let max = candela_core::signals::MAX_SIGNALS;
            let left_out = signals.extend_within(update.signals.iter().cloned(), ttl, max);
            if left_out > 0 && !*told_full {
                *told_full = true;
                let why = format!("{left_out} values left out: Candela keeps at most {max} signals");
                tracing::warn!("{:?}: {why}", src.display_name());
                state.game_log.from(src.display_name(), why);
            }
        } else if was_running && !running {
            signals.remove_prefix(&prefix);
        }
    }
    if running != was_running {
        tracing::info!(
            "{:?}: {}",
            src.display_name(),
            if running { "connected" } else { "disconnected" }
        );
    }
    for ev in update.events {
        state.push_event(ev);
    }
    let lists = src.lists_changed().then(|| (src.signals(), src.events()));
    if let Some(g) = lock(&state.games).get_mut(&id) {
        if let Some((signals, events)) = lists {
            (g.signals, g.events) = (signals, events);
        }
        if !holding {
            g.status = update.status.clone();
            g.values = update.signals.into_iter().collect();
        }
        g.diagnostics = src.diagnostics();
    }

    Some(src.poll_interval(&update.status))
}

/// The running threads' ids and thread ids, for tests that check what restarted.
#[cfg(test)]
pub fn threads(state: &AppState) -> Vec<(String, std::thread::ThreadId)> {
    lock(&state.game_threads).0.iter().map(|r| (r.id.clone(), r.thread.thread().id())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, Overrides};

    #[test]
    fn a_moment_without_an_answer_is_not_the_game_ending() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut d = Debounce::default();
        assert!(!d.update(false, at(0)), "never ran");
        assert!(d.update(true, at(100)), "a running answer counts at once");
        // Polls every 150 ms: misses pile up, but not 3 s yet.
        for ms in [250, 400, 1000, 3000] {
            assert!(d.update(false, at(ms)), "{ms}");
        }
        assert!(!d.update(false, at(3100)), "3 s and two misses");
        assert!(!d.update(false, at(3200)));
        // A slow poller: 3 s pass with the first miss, the second one ends it.
        let mut d = Debounce::default();
        d.update(true, at(0));
        assert!(d.update(false, at(4000)), "one miss is not enough");
        assert!(!d.update(false, at(6000)));
        // Answering again in between starts over.
        let mut d = Debounce::default();
        d.update(true, at(0));
        d.update(false, at(1000));
        d.update(true, at(2000));
        assert!(d.update(false, at(4000)) && d.update(false, at(4500)));
        assert!(!d.update(false, at(5000)));
    }

    /// A state whose adapters folder is a fresh temporary one.
    fn state(name: &str) -> (Arc<AppState>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("candela-games-reload-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("adapters")).unwrap();
        let mut cfg = Config::default();
        cfg.games.war_thunder.enabled = false;
        let overrides = Overrides {
            demo: true,
            no_hid: true,
            ..Default::default()
        };
        (AppState::new(cfg, dir.join("config.json"), overrides), dir)
    }

    /// A game that runs and sends `values` signals, polled every 10 ms. Its next
    /// poll panics once `explode` is set.
    struct Fake {
        values: usize,
        explode: Arc<AtomicBool>,
        /// Set: it offers an event it didn't when it started.
        offers: Arc<AtomicBool>,
        told: bool,
    }

    impl Fake {
        fn new(values: usize) -> Self {
            Self {
                values,
                explode: Arc::default(),
                offers: Arc::default(),
                told: false,
            }
        }
    }

    impl GameSource for Fake {
        fn id(&self) -> &str {
            "fake"
        }
        fn display_name(&self) -> &str {
            "Fake"
        }
        fn signals(&self) -> Vec<candela_core::SignalDesc> {
            Vec::new()
        }
        fn events(&self) -> Vec<candela_core::EventDesc> {
            let offers = self.offers.load(Ordering::SeqCst);
            offers.then(|| candela_core::EventDesc { name: "fake.late".into(), description: String::new(), state: None, meaning: None }).into_iter().collect()
        }
        fn lists_changed(&mut self) -> bool {
            let offers = self.offers.load(Ordering::SeqCst);
            std::mem::replace(&mut self.told, offers) != offers
        }
        fn poll_interval(&self, _: &GameStatus) -> Duration {
            Duration::from_millis(10)
        }
        fn poll(&mut self) -> candela_core::GameUpdate {
            if self.explode.swap(false, Ordering::SeqCst) {
                panic!("a datagram the parser didn't expect");
            }
            candela_core::GameUpdate {
                status: GameStatus {
                    game: "fake".into(),
                    running: true,
                    ..Default::default()
                },
                signals: (0..self.values).map(|i| (format!("fake.s{i}"), 1.0)).collect(),
                events: Vec::new(),
                log: Vec::new(),
            }
        }
    }

    /// Runs `src` on a thread of its own, as [`start`] does.
    fn spawn_fake(st: &Arc<AppState>, src: Fake) -> (Arc<AtomicBool>, JoinHandle<()>) {
        let stop = Arc::new(AtomicBool::new(false));
        let (st, flag) = (Arc::clone(st), Arc::clone(&stop));
        let thread = std::thread::spawn(move || run(st, Box::new(src), "builtin".into(), flag));
        (stop, thread)
    }

    fn wait_for(what: &str, ok: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !ok() {
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn game_values_count_against_the_signal_limit() {
        let (st, dir) = state("limit");
        let max = candela_core::signals::MAX_SIGNALS;
        {
            // Pushed values leave room for 10 more.
            let mut bus = lock(&st.signals);
            let fill = max - bus.len() - 10;
            bus.extend_for((0..fill).map(|i| (format!("push.v{i}"), 1.0)), Duration::from_secs(600));
        }
        let (stop, thread) = spawn_fake(&st, Fake::new(20));
        wait_for("the game's values", || lock(&st.signals).get("fake.s0").is_some());
        std::thread::sleep(Duration::from_millis(50));
        {
            let bus = lock(&st.signals);
            assert_eq!(bus.len(), max);
            let from_game = bus.snapshot().keys().filter(|k| k.starts_with("fake.")).count();
            assert_eq!(from_game, 10);
        }
        // The game's page still shows all of them.
        assert_eq!(lock(&st.games)["fake"].values.len(), 20);
        stop.store(true, Ordering::SeqCst);
        thread.join().unwrap();
        assert_eq!(lock(&st.signals).get("fake.s0"), None, "gone when it stops");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn events_that_come_and_go_while_a_game_is_followed() {
        let (st, dir) = state("lists");
        let fake = Fake::new(1);
        let offers = Arc::clone(&fake.offers);
        let (stop, thread) = spawn_fake(&st, fake);
        let listed = || lock(&st.games).get("fake").map(|g| g.events.len());
        wait_for("the game", || listed() == Some(0));
        offers.store(true, Ordering::SeqCst);
        wait_for("its new event", || listed() == Some(1));
        offers.store(false, Ordering::SeqCst);
        wait_for("the event gone", || listed() == Some(0));
        stop.store(true, Ordering::SeqCst);
        thread.join().unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_poll_that_panics_stops_the_game_until_it_answers_again() {
        let (st, dir) = state("panic");
        let fake = Fake::new(3);
        let explode = Arc::clone(&fake.explode);
        let (stop, thread) = spawn_fake(&st, fake);
        let running = || lock(&st.games).values().any(|g| g.status.running);
        wait_for("running", || running() && lock(&st.signals).get("fake.s0").is_some());

        explode.store(true, Ordering::SeqCst);
        // Stopped at once (no grace, which is for games that don't answer), so
        // nothing waits on it, such as an update; its values go.
        wait_for("stopped", || !running());
        assert_eq!(lock(&st.signals).get("fake.s0"), None);
        assert!(lock(&st.games)["fake"].values.is_empty());
        assert!(!thread.is_finished(), "the thread lives on");
        // Polled again after the guard's pause (1 s): running again.
        let failed = Instant::now();
        wait_for("running again", || running() && lock(&st.signals).get("fake.s0").is_some());
        assert!(failed.elapsed() >= Duration::from_millis(900), "{:?}", failed.elapsed());

        stop.store(true, Ordering::SeqCst);
        thread.join().unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn saving_one_adapter_restarts_only_that_one() {
        let (st, dir) = state("one");
        let adapters = dir.join("adapters");
        std::fs::write(adapters.join("a.json"), r#"{ "type": "http_push" }"#).unwrap();
        std::fs::write(adapters.join("b.json"), r#"{ "type": "http_push" }"#).unwrap();
        let r = spawn_all(&st);
        assert_eq!((r.running, r.errors.len()), (2, 0));
        let before = threads(&st);
        let token_a = st.game_ctx.push.token("a").unwrap();
        assert!(st.game_ctx.push.push("a", serde_json::json!({}), Some(&token_a)).is_ok());

        // Nothing changed: nothing restarts.
        reload_changed(&st);
        assert_eq!(threads(&st), before);

        // b changes, c appears: a keeps its thread and its inbox.
        std::fs::write(adapters.join("b.json"), r#"{ "type": "http_push", "stale_ms": 9000 }"#).unwrap();
        std::fs::write(adapters.join("c.json"), r#"{ "type": "udp_json", "bind": 0 }"#).unwrap();
        let r = reload_changed(&st);
        let after = threads(&st);
        assert_eq!(after.iter().find(|t| t.0 == "a"), before.iter().find(|t| t.0 == "a"));
        assert_ne!(after.iter().find(|t| t.0 == "b"), before.iter().find(|t| t.0 == "b"));
        assert_eq!(r.running, 2, "c has a bad port: {:?}", r.errors);
        assert!(r.errors.iter().any(|e| e.starts_with("c.json: ")));
        assert!(st.game_ctx.push.push("a", serde_json::json!({}), Some(&token_a)).is_ok());
        assert!(st.game_ctx.push.token("b").is_some(), "b's inbox is back");

        // b goes: its thread and inbox go too.
        std::fs::remove_file(adapters.join("b.json")).unwrap();
        reload_changed(&st);
        let ids: Vec<String> = threads(&st).into_iter().map(|t| t.0).collect();
        assert_eq!(ids, ["a"]);
        assert_eq!(st.game_ctx.push.token("b"), None);
        assert!(lock(&st.games).get("b").is_none());

        // Reload restarts everything.
        let a_before = threads(&st);
        spawn_all(&st);
        assert_ne!(threads(&st), a_before);
        stop_all(&st);
        assert!(threads(&st).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }
}
