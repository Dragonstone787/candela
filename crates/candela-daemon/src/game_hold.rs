//! Graphics card and RAM lighting holds still while a game runs (the setting
//! `hold_in_games`, off by default).
//!
//! For a PC where a game stutters with that lighting moving: it goes over the SMBus
//! (or I²C), a slow bus shared with other hardware. With the setting on, those
//! devices get no frames while a game runs
//! ([`crate::devices::DeviceManager::set_held`]): they keep their last colours
//! and nothing is sent to them. Their animation comes back when the game ends.
//!
//! A game runs, for this, when (all without opening any process):
//! - a game integration says its game runs (the Games page shows it running);
//! - the program of a game in the games library (an adapter's, a template's, War
//!   Thunder's) or of an automatic profile rule runs, from the process list,
//!   which holds names only. A rule counts only while it is on, switches to a
//!   profile and its program isn't marked as no game
//!   ([`candela_games::AutoProfileRule::is_game`]), and not for a program known to be
//!   none, such as Wallpaper Engine (`crate::programs::no_games`);
//! - on Windows, the window in front fills its monitor (fullscreen or borderless),
//!   as the on-screen display tells a game, and its program may be one: not a
//!   browser, a video player and the like (`crate::programs::may_be_game`). Its
//!   name is from the process list.
//!
//! The hold starts [`SETTLE`] after a game appears, so a profile that an automatic
//! rule switches to for it shows first; it ends [`LINGER`] after the last sign
//! of a game. When the lighting changes during a game (another profile, an edit,
//! the brightness, the screen dimmed and back) the devices take the change for a
//! moment and hold again. While the lighting is dimmed (screen off, PC locked), or
//! one of the devices is being identified (or shows test colours), nothing holds. Reactions and game values on those devices wait too.
//!
//! The same look tells screen ambience whether a game runs now
//! ([`AppState::in_game`], without the delays above): in a game a black picture
//! is the game's own, so the LEDs follow it at once. A film in a browser is no
//! game there either: its black picture is often only one that can't be captured.

use crate::state::{AppState, lock};
use candela_osd::foreground::Foreground;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// How often it looks for a game.
const TICK: Duration = Duration::from_secs(1);
/// A game counts this long before the hold starts.
const SETTLE: Duration = Duration::from_secs(3);
/// Animation comes back this long after the last sign of a game (switching
/// windows for a moment doesn't end a game).
const LINGER: Duration = Duration::from_secs(5);
/// A new look shows for the profile crossfade plus this, then holds.
const NEW_LOOK: Duration = Duration::from_secs(1);

/// Settings format 6 to 7: up to 0.2.0-beta.4 the hold was on by default, and a file
/// that says "on" doesn't tell whether the user wanted it. It is off for everybody
/// once; who wants it turns it on again.
pub fn migrate(mut file: serde_json::Value) -> serde_json::Value {
    if let Some(root) = file.as_object_mut() {
        root.remove("hold_in_games");
    }
    file
}

/// What `GET /api/status` says of the hold (`game_hold`).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct HoldStatus {
    /// The devices it applies to: those whose lighting goes over the SMBus.
    pub devices: Vec<String>,
    /// Their lighting holds still now.
    pub holding: bool,
    /// Why, while it holds: `"War Thunder is running"`.
    pub reason: Option<String>,
}

impl HoldStatus {
    /// As a request from this PC or from another computer sees it: which programs
    /// run is private to this PC, so elsewhere no reason is given.
    pub fn seen_from(mut self, this_pc: bool) -> Self {
        if !this_pc {
            self.reason = None;
        }
        self
    }
}

/// The hold as it is now: a device that still gets frames before its hold begins
/// (it just started, or shows an almost black moment) means it doesn't hold yet.
pub fn status(state: &AppState) -> HoldStatus {
    let mut status = lock(&state.game_hold).clone();
    if status.holding && !state.devices.all_held(&status.devices) {
        status.holding = false;
        status.reason = None;
    }
    status
}

/// What the devices show: when it changes during a game, they take it before
/// they hold again.
#[derive(Clone, Debug, PartialEq)]
struct Look {
    /// The engine's `revision`: it changes with every change to what the lighting
    /// draws (a profile switch, an edit, the brightness, a device's setting, an
    /// identify flash), and not while effects simply run.
    revision: u64,
    dimmed: bool,
    /// One of the devices shows a highlight (it is being identified): that ends by
    /// itself, without a new revision, and must not be what is held.
    identifying: bool,
}

/// Whether to hold, from what each look for a game found.
#[derive(Debug, Default)]
pub(crate) struct Hold {
    /// A game runs since (with no gap of [`LINGER`]).
    since: Option<Instant>,
    /// When a game was last seen, and why it counted.
    seen: Option<Instant>,
    reason: Option<String>,
    /// The look during this game, and until when a new one shows.
    look: Option<Look>,
    showing_until: Option<Instant>,
}

impl Hold {
    /// One look. `active`: the setting is on and there are devices to hold;
    /// `game`: why a game runs now, if one does; `fade`: the profile crossfade.
    fn step(&mut self, now: Instant, active: bool, game: Option<String>, look: Look, fade: Duration) -> bool {
        if !active {
            *self = Self::default();
            return false;
        }
        if let Some(why) = game {
            self.since.get_or_insert(now);
            self.seen = Some(now);
            self.reason = Some(why);
        } else if self.seen.is_none_or(|t| now.saturating_duration_since(t) >= LINGER) {
            *self = Self::default();
            return false;
        }
        let Some(since) = self.since else { return false };
        match &self.look {
            Some(l) if *l == look => {}
            Some(_) => {
                self.showing_until = Some(now + fade + NEW_LOOK);
                self.look = Some(look.clone());
            }
            None => self.look = Some(look.clone()),
        }
        now.saturating_duration_since(since) >= SETTLE
            && self.showing_until.is_none_or(|t| now >= t)
            && !look.dimmed
            && !look.identifying
    }
}

/// The programs of the templates' games (they don't change while Candela runs).
/// The adapter templates' programs, with their games' names.
fn template_programs() -> &'static [(String, String)] {
    static PROGRAMS: OnceLock<Vec<(String, String)>> = OnceLock::new();
    PROGRAMS.get_or_init(|| {
        candela_games::adapter_templates()
            .iter()
            .filter_map(|t| {
                let process = t.get("process").and_then(serde_json::Value::as_str)?;
                let name = t.get("name").and_then(serde_json::Value::as_str).unwrap_or(process);
                Some((process.to_string(), name.to_string()))
            })
            .collect()
    })
}

/// The programs Candela knows as games: those of the games library and of the
/// automatic profile rules.
pub(crate) fn game_programs(state: &AppState) -> BTreeSet<String> {
    named_programs(state).into_keys().collect()
}

/// The games' programs (see [`game_programs`]), each with the game's name: the
/// integration's or template's, else the program's own.
fn named_programs(state: &AppState) -> BTreeMap<String, String> {
    // Asked for only with rules to compare: the first time looks at the installed games.
    let rules = !lock(&state.config).games.auto_profiles.is_empty();
    let no_games = if rules { crate::programs::no_games() } else { Arc::default() };
    named_programs_but(state, &no_games)
}

/// [`named_programs`], where rules for the programs `no_games` don't count, nor rules
/// whose program is no game ([`candela_games::AutoProfileRule::is_game`]).
fn named_programs_but(state: &AppState, no_games: &BTreeSet<String>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for r in lock(&state.config).games.auto_profiles.iter().filter(|r| r.is_game()) {
        let p = r.process.trim();
        if !crate::programs::is_no_game(no_games, p) {
            out.insert(p.to_string(), p.to_string());
        }
    }
    out.extend(library_programs(state));
    out.retain(|p, _| !p.trim().is_empty());
    out
}

/// The programs of the games library, each with its game's name.
fn library_programs(state: &AppState) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for (p, name) in template_programs() {
        out.insert(p.clone(), name.clone());
    }
    out.insert(candela_games::WAR_THUNDER_PROCESS.to_string(), "War Thunder".to_string());
    for a in lock(&state.adapters).iter() {
        if let Some(p) = &a.process {
            out.insert(p.clone(), a.name.clone());
        }
    }
    out
}

/// Whether `process` is a game's program for certain: one of the games library, or of
/// an installed game (from its folder). Automatic rules don't count: they may be for
/// any program.
pub(crate) fn is_known_game(state: &AppState, process: &str) -> bool {
    let bare = |p: &str| {
        let p = p.trim().to_ascii_lowercase();
        p.strip_suffix(".exe").map(str::to_string).unwrap_or(p)
    };
    let process = bare(process);
    !process.is_empty()
        && (library_programs(state).keys().any(|p| bare(p) == process)
            || crate::programs::plays_installed(&state.game_ctx.processes, &process))
}

/// The program whose window fills the screen now, if it may be a game (empty when the
/// program isn't known). Which one it is stays in the service.
pub(crate) fn filling_the_screen(state: &AppState) -> Option<String> {
    // The name is asked for only once a window fills the screen.
    if !candela_osd::foreground::fullscreen_in_front() {
        return None;
    }
    let front = candela_osd::foreground::foreground_with(true)?;
    fullscreen_game(&front, |p| crate::programs::may_be_game(&state.game_ctx.processes, p))?;
    Some(front.process.trim().to_string())
}

/// Why a game counts as running now, if one does (see the module notes).
pub(crate) fn game_now(state: &AppState) -> Option<String> {
    let running = lock(&state.games)
        .values()
        .find(|g| g.status.running)
        .map(|g| format!("{} is running", g.name));
    if running.is_some() {
        return running;
    }
    let processes = &state.game_ctx.processes;
    if let Some(name) = running_game_name(state, |p| processes.is_running(p)) {
        return Some(format!("{name} is running"));
    }
    // The name is asked for only once a window fills the screen.
    if !candela_osd::foreground::fullscreen_in_front() {
        return None;
    }
    let front = candela_osd::foreground::foreground_with(true)?;
    fullscreen_game(&front, |p| crate::programs::may_be_game(processes, p))
}

/// The game that runs now, by its name (its program's where that is all there
/// is; empty: a program whose name isn't known fills the screen), found as
/// [`game_now`] finds one.
pub(crate) fn game_name_now(state: &AppState) -> Option<String> {
    if let Some(name) = lock(&state.games).values().find(|g| g.status.running).map(|g| g.name.clone()) {
        return Some(name);
    }
    let processes = &state.game_ctx.processes;
    if let Some(name) = running_game_name(state, |p| processes.is_running(p)) {
        return Some(name);
    }
    if !candela_osd::foreground::fullscreen_in_front() {
        return None;
    }
    let front = candela_osd::foreground::foreground_with(true)?;
    fullscreen_game(&front, |p| crate::programs::may_be_game(processes, p))?;
    Some(front.process.trim().to_string())
}

/// The name of a game whose program runs (`is_running`), if one does: its
/// integration's or template's, else its program's.
fn running_game_name(state: &AppState, is_running: impl Fn(&str) -> bool) -> Option<String> {
    named_programs(state).into_iter().find(|(p, _)| is_running(p)).map(|(_, name)| name)
}

/// Why the window in front counts as a game, if it does: it fills the screen and
/// its program may be one (`may_be_game`).
fn fullscreen_game(front: &Foreground, may_be_game: impl Fn(&str) -> bool) -> Option<String> {
    match front.process.trim() {
        _ if !front.fullscreen => None,
        "" => Some("a program fills the screen".to_string()),
        p => may_be_game(p).then(|| format!("{p} fills the screen")),
    }
}

/// One look: holds or lets go of the SMBus lighting, and records the status.
pub(crate) fn tick(state: &AppState, hold: &mut Hold, now: Instant) {
    let devices = state.devices.smbus_lighting();
    let (enabled, fade) = {
        let cfg = lock(&state.config);
        (cfg.hold_in_games, cfg.profile_fade_ms)
    };
    let active = enabled && !devices.is_empty();
    let (revision, ambience, identifying) = {
        let now_s = state.now_s();
        let engine = lock(&state.engine);
        let identifying = devices.iter().any(|id| engine.highlight(id).is_some_and(|h| h.until > now_s));
        (engine.revision(), engine.screen_request().is_some(), identifying)
    };
    // Nothing to hold and no screen ambience: nothing to look for either.
    let game = if active || ambience { game_now(state) } else { None };
    state.in_game.store(game.is_some(), Ordering::Relaxed);
    let look = Look {
        revision,
        dimmed: state.devices.dimmed(),
        identifying,
    };
    let on = hold.step(now, active, game, look, Duration::from_millis(u64::from(fade)));
    let status = HoldStatus {
        devices: devices.iter().cloned().collect(),
        holding: on,
        reason: hold.reason.clone().filter(|_| on),
    };
    let was = std::mem::replace(&mut *lock(&state.game_hold), status.clone());
    if was.holding != on {
        if on {
            tracing::info!(
                "game: {}, so the lighting of {} SMBus devices holds still",
                status.reason.as_deref().unwrap_or("a game runs"),
                status.devices.len()
            );
        } else {
            tracing::info!("game: the SMBus lighting moves again");
        }
    }
    state.devices.set_held(&if on { devices } else { BTreeSet::new() });
}

/// Starts the thread that looks for a game every second.
pub fn spawn(state: Arc<AppState>) {
    let spawned = std::thread::Builder::new()
        .name("game-hold".into())
        .spawn(move || run(&state));
    if let Err(e) = spawned {
        tracing::warn!("cannot start the game hold: {e}");
    }
}

fn run(state: &AppState) {
    let mut hold = Hold::default();
    let mut guard = crate::supervise::Guard::new("the game hold");
    while !state.shutdown.load(Ordering::Relaxed) {
        let round = guard.run(|| tick(state, &mut hold, Instant::now()));
        if !crate::supervise::sleep_unless_shutdown(state, round.err().unwrap_or(TICK)) {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, Overrides};
    use crate::state::GameEntry;
    use candela_core::GameStatus;

    fn look(revision: u64) -> Look {
        Look { revision, dimmed: false, identifying: false }
    }

    /// Runs `hold` through looks one second apart: `games[i]` says whether a game
    /// runs at second `i`. Returns what each look decided.
    fn run(hold: &mut Hold, t0: Instant, looks: &[(bool, Look)]) -> Vec<bool> {
        looks
            .iter()
            .enumerate()
            .map(|(i, (game, l))| {
                let now = t0 + Duration::from_secs(i as u64);
                hold.step(now, true, game.then(|| "cs2.exe is running".into()), l.clone(), Duration::ZERO)
            })
            .collect()
    }

    #[test]
    fn it_holds_a_moment_after_a_game_starts_and_lets_go_after_it_ends() {
        let mut hold = Hold::default();
        let t0 = Instant::now();
        let mut looks = vec![(false, look(1))];
        looks.extend(std::iter::repeat_n((true, look(1)), 6));
        looks.extend(std::iter::repeat_n((false, look(1)), 7));
        let got = run(&mut hold, t0, &looks);
        // Second 1: the game appears; held from second 4 (3 s later) on, and until
        // 5 s after the last sign of it (second 6).
        let want = [false, false, false, false, true, true, true, true, true, true, true, false, false, false];
        assert_eq!(got, want);
        assert_eq!(hold.since, None, "starts afresh");
    }

    #[test]
    fn a_new_look_shows_before_the_hold_comes_back() {
        let mut hold = Hold::default();
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        let fade = Duration::from_millis(400);
        for s in 0..4 {
            hold.step(at(s), true, Some("x".into()), look(1), fade);
        }
        assert!(hold.step(at(4), true, Some("x".into()), look(1), fade));
        // An automatic rule switches the profile (or the user edits the
        // lighting): shown for the fade and 1 s.
        assert!(!hold.step(at(5), true, Some("x".into()), look(2), fade));
        assert!(!hold.step(at(6), true, Some("x".into()), look(2), fade));
        assert!(hold.step(at(7), true, Some("x".into()), look(2), fade));
        // Dimmed (the screen went off): nothing holds; back on, it shows first.
        let dimmed = Look { dimmed: true, ..look(2) };
        assert!(!hold.step(at(8), true, Some("x".into()), dimmed, fade));
        assert!(!hold.step(at(9), true, Some("x".into()), look(2), fade));
        assert!(hold.step(at(11), true, Some("x".into()), look(2), fade));
        // Turned off (or no device to hold): let go at once.
        assert!(!hold.step(at(12), false, Some("x".into()), look(2), fade));
        assert_eq!(hold.since, None);
    }

    fn state(name: &str) -> (Arc<AppState>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("candela-game-hold-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut cfg = Config {
            demo: true,
            ..Default::default()
        };
        cfg.games.war_thunder.enabled = false;
        let overrides = Overrides {
            demo: true,
            no_hid: true,
            ..Default::default()
        };
        let state = AppState::new(cfg, dir.join("config.json"), overrides);
        state.rescan();
        (state, dir)
    }

    fn running_game(state: &AppState, running: bool) {
        lock(&state.games).insert(
            "cs2".into(),
            GameEntry {
                id: "cs2".into(),
                name: "Counter-Strike 2".into(),
                kind: "adapter".into(),
                status: GameStatus {
                    game: "cs2".into(),
                    running,
                    ..Default::default()
                },
                signals: Vec::new(),
                events: Vec::new(),
                values: Default::default(),
                diagnostics: Default::default(),
            },
        );
    }

    /// The devices it holds show the lighting (no render loop runs in these tests).
    fn light_up(state: &AppState) {
        state.devices.light_up(&state.devices.smbus_lighting());
    }

    fn held(state: &AppState) -> Vec<String> {
        state.devices.snapshot().into_iter().filter(|d| d.held).map(|d| d.info.id).collect()
    }

    #[test]
    fn a_running_game_holds_the_smbus_lighting_and_the_setting_turns_it_off() {
        let (st, dir) = state("running");
        assert!(!lock(&st.config).hold_in_games, "off by default");
        lock(&st.config).hold_in_games = true;
        let mut hold = Hold::default();
        let t0 = Instant::now();
        tick(&st, &mut hold, t0);
        let status = lock(&st.game_hold).clone();
        assert!(status.devices.contains(&"virtual:gpu".to_string()), "{status:?}");
        assert!(!status.holding && held(&st).is_empty());
        light_up(&st);

        running_game(&st, true);
        tick(&st, &mut hold, t0 + Duration::from_secs(1));
        assert!(held(&st).is_empty(), "not at once");
        tick(&st, &mut hold, t0 + Duration::from_secs(4));
        let status = lock(&st.game_hold).clone();
        assert!(status.holding);
        assert_eq!(status.reason.as_deref(), Some("Counter-Strike 2 is running"));
        let now_held = held(&st);
        assert!(now_held.contains(&"virtual:gpu".to_string()) && now_held.contains(&"virtual:ram1".to_string()));
        assert!(!now_held.contains(&"virtual:keyboard".to_string()));

        // A change to the lighting (here the brightness) shows on them first.
        lock(&st.engine).set_master_brightness(0.5);
        let changed = t0 + Duration::from_millis(4500);
        tick(&st, &mut hold, changed);
        assert!(held(&st).is_empty(), "the change shows");
        light_up(&st);
        let fade = Duration::from_millis(u64::from(lock(&st.config).profile_fade_ms));
        tick(&st, &mut hold, changed + fade + NEW_LOOK);
        assert!(lock(&st.game_hold).holding && !held(&st).is_empty(), "then holds again");

        // Turned off: let go at the next look.
        lock(&st.config).hold_in_games = false;
        tick(&st, &mut hold, t0 + Duration::from_secs(7));
        assert!(held(&st).is_empty());
        assert!(!lock(&st.game_hold).holding);
        assert!(lock(&st.game_hold).devices.contains(&"virtual:gpu".to_string()), "still says what it is for");

        // On again: the game ends, animation comes back after the linger.
        lock(&st.config).hold_in_games = true;
        light_up(&st);
        for s in 8..12 {
            tick(&st, &mut hold, t0 + Duration::from_secs(s));
        }
        assert!(!held(&st).is_empty());
        running_game(&st, false);
        tick(&st, &mut hold, t0 + Duration::from_secs(14));
        assert!(!held(&st).is_empty(), "lingers");
        tick(&st, &mut hold, t0 + Duration::from_secs(17));
        assert!(held(&st).is_empty());
        st.devices.stop_all();
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A device identified during a game isn't held on the identify colour, however
    /// long that shows: it ends without a change to the engine's revision.
    #[test]
    fn identifying_a_device_ends_before_the_hold_comes_back() {
        let (st, dir) = state("identify");
        lock(&st.config).hold_in_games = true;
        let mut hold = Hold::default();
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        running_game(&st, true);
        light_up(&st);
        tick(&st, &mut hold, at(0));
        tick(&st, &mut hold, at(3));
        assert!(status(&st).holding);
        let until = st.now_s() + 60.0;
        let white = candela_core::Highlight { fill: candela_core::Rgb::WHITE, ranges: vec![], until };
        lock(&st.engine).set_highlight("virtual:gpu", Some(white));
        for s in [4, 6, 8, 10] {
            tick(&st, &mut hold, at(s));
            assert!(held(&st).is_empty() && !status(&st).holding, "second {s}: it is being identified");
        }
        // Over: the lighting shows, then holds.
        lock(&st.engine).set_highlight("virtual:gpu", None);
        tick(&st, &mut hold, at(11));
        assert!(held(&st).is_empty());
        // A dark moment of one device: the status doesn't say it holds yet.
        light_up(&st);
        st.devices.post_color("virtual:gpu", candela_core::Rgb::BLACK);
        tick(&st, &mut hold, at(13));
        assert!(held(&st).contains(&"virtual:ram1".to_string()) && !held(&st).contains(&"virtual:gpu".to_string()));
        assert_eq!((status(&st).holding, status(&st).reason), (false, None));
        st.devices.post_color("virtual:gpu", candela_core::Rgb::WHITE);
        assert!(status(&st).holding && status(&st).reason.is_some());
        st.devices.stop_all();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn screen_ambience_learns_of_a_game_at_once_with_the_hold_off() {
        let (st, dir) = state("ambience");
        lock(&st.config).hold_in_games = false;
        let in_game = || st.in_game.load(Ordering::Relaxed);
        let mut hold = Hold::default();
        let t0 = Instant::now();
        running_game(&st, true);
        tick(&st, &mut hold, t0);
        assert!(!in_game(), "nothing to hold and no screen ambience: no look");
        let scene = serde_json::from_value(serde_json::json!({ "layers": [
            { "name": "Screen", "effect": { "type": "screen_ambience" } }
        ] }))
        .unwrap();
        lock(&st.engine).set_scene(scene).unwrap();
        tick(&st, &mut hold, t0 + Duration::from_secs(1));
        assert!(in_game(), "at once, without the hold's settling");
        assert!(!lock(&st.game_hold).holding && held(&st).is_empty(), "the hold stays off");
        running_game(&st, false);
        tick(&st, &mut hold, t0 + Duration::from_secs(2));
        assert!(!in_game(), "gone at once, without the hold's linger");
        st.devices.stop_all();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_window_that_fills_the_screen_is_named_and_counts_only_when_it_may_be_a_game() {
        let front = |process: &str, fullscreen| Foreground { process: process.into(), fullscreen };
        let why = |f: Foreground| fullscreen_game(&f, |p| p != "chrome.exe");
        assert_eq!(why(front("game.exe", true)).as_deref(), Some("game.exe fills the screen"));
        assert_eq!(why(front("chrome.exe", true)), None);
        assert_eq!(why(front("game.exe", false)), None);
        assert_eq!(why(front("", true)).as_deref(), Some("a program fills the screen"), "its name isn't known");
    }

    #[test]
    fn programs_of_the_library_and_the_rules_count_as_games() {
        let (st, dir) = state("programs");
        lock(&st.config).games.auto_profiles = serde_json::from_value(serde_json::json!([
            { "process": "  ", "profile": "Default" },
            { "process": "eldenring.exe", "profile": "Default" }
        ]))
        .unwrap();
        let programs = game_programs(&st);
        assert!(programs.contains("eldenring.exe"), "{programs:?}");
        assert!(programs.contains(candela_games::WAR_THUNDER_PROCESS));
        assert!(programs.iter().all(|p| !p.trim().is_empty()));
        // A rule for a program known to be no game doesn't.
        let but = named_programs_but(&st, &BTreeSet::from(["eldenring".to_string()]));
        assert!(!but.contains_key("eldenring.exe") && but.contains_key(candela_games::WAR_THUNDER_PROCESS));
        st.devices.stop_all();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_running_game_is_named_by_its_name_where_it_is_known() {
        let (st, dir) = state("named");
        lock(&st.config).games.auto_profiles =
            serde_json::from_value(serde_json::json!([{ "process": "eldenring.exe", "profile": "Default" }])).unwrap();
        let wt = candela_games::WAR_THUNDER_PROCESS;
        assert_eq!(running_game_name(&st, |p| p == wt).as_deref(), Some("War Thunder"));
        assert_eq!(running_game_name(&st, |p| p == "eldenring.exe").as_deref(), Some("eldenring.exe"), "a rule has only its program");
        assert_eq!(running_game_name(&st, |_| false), None);
        st.devices.stop_all();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_rule_that_is_off_only_pauses_or_is_marked_as_no_game_names_no_game() {
        let (st, dir) = state("rules");
        lock(&st.config).games.auto_profiles = serde_json::from_value(serde_json::json!([
            { "process": "scphoto.exe", "profile": "Default", "enabled": false },
            { "process": "icue.exe", "profile": "", "pause_devices": ["virtual:ram1"] },
            { "process": "blender.exe", "profile": "Default", "game": false },
            { "process": "eldenring.exe", "profile": "Default", "game": true }
        ]))
        .unwrap();
        let programs = game_programs(&st);
        for p in ["scphoto.exe", "icue.exe", "blender.exe"] {
            assert!(!programs.contains(p), "{p}: {programs:?}");
        }
        assert!(programs.contains("eldenring.exe"));
        st.devices.stop_all();
        let _ = std::fs::remove_dir_all(dir);
    }
}
