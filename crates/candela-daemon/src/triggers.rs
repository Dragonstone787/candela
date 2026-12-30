//! What automatic profile rules wait for besides a time: their program, and
//! ([`candela_games::conditions`]) a game that fills the screen, a microphone in use,
//! a device that is plugged in.
//!
//! The auto-profile thread (`profiles.rs`) looks at these every time before it checks
//! the rules, and only at those an enabled rule waits for; nothing here has a thread
//! of its own:
//!
//! - **A rule's program runs**: from the process list, which holds names only. A game
//!   of the games library whose first program the rule names counts too while another
//!   of its programs runs from its folder (`bg3_dx11.exe` for a rule for `bg3.exe`,
//!   see [`crate::programs::library_games`]).
//! - **A game fills the screen** (Windows): the window in front, as the on-screen
//!   display and the game hold tell a game (`game_hold.rs`). A game Candela knows or
//!   that is installed counts from then on until it exits, so looking at another
//!   window for a while doesn't end it; another program only while it fills the screen.
//! - **The microphone is in use** ([`microphone`]).
//! - **A device is plugged in**: the system's own list of devices
//!   (`hid_util::plugged`), so none is opened. On Windows it is read when Windows says
//!   that a device came or went, and every 45 s in case that was missed
//!   ([`crate::hotplug::Lookout`]).
//!
//! **Damping** ([`Damped`]): something counts once it has been so for a moment, and no
//! longer once it hasn't been for [`LINGER`]: a device that reconnects, a microphone
//! that is opened for a second or a game that starts itself anew doesn't switch the
//! profile to and fro. A program counts at once when it starts. How it is at the first
//! look counts at once (Candela starts with the stick plugged in), and so it does for a
//! program whose rules were changed: a rule changed or removed counts at once.
//!
//! What counts now is kept in [`AppState::triggers`] for whoever checks the rules (an
//! alert does as well), and for `GET /api/triggers`, which also lists the devices to
//! choose from. Which program records, or fills the screen, is neither kept nor told.

mod microphone;

use crate::hotplug::Lookout;
use crate::state::{AppState, lock};
use crate::web::{ApiResult, Peer, St, blocking, from_this_pc};
use axum::extract::{Query, State};
use axum::routing::get;
use axum::{Json, Router};
use candela_drivers::hid_util::plugged::{Plugged, plugged};
use crate::programs::{Runs, bare};
use candela_games::conditions::usb_key;
use candela_games::{AutoProfileRule, Named};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long it takes until something counts no longer.
const LINGER: Duration = Duration::from_secs(10);
/// How long a game has to fill the screen, and a device to be there, to count.
const SETTLE: Duration = Duration::from_secs(2);
/// How long a microphone has to be in use to count.
const SETTLE_MICROPHONE: Duration = Duration::from_secs(3);
/// How often the games of the library that rules name are looked up again (they also
/// are when the installed games were looked for again).
const LOOK_UP: Duration = Duration::from_secs(30);

/// What the enabled rules wait for.
#[derive(Clone, Debug, Default, PartialEq)]
struct Wanted {
    fullscreen_game: bool,
    microphone: bool,
    /// USB ids (see [`usb_key`]).
    devices: BTreeSet<String>,
    /// The programs they name (see [`bare`]), each with the rules that name it.
    programs: BTreeMap<String, Vec<AutoProfileRule>>,
}

impl Wanted {
    fn by(rules: &[AutoProfileRule]) -> Self {
        let mut w = Self::default();
        for r in rules.iter().filter(|r| r.enabled && r.check().is_ok()) {
            w.fullscreen_game |= r.fullscreen_game;
            w.microphone |= r.microphone;
            w.devices.extend(r.device.iter().map(|d| d.usb.clone()));
            let program = bare(&r.process);
            if !program.is_empty() {
                w.programs.entry(program).or_default().push(r.clone());
            }
        }
        w
    }
}

/// What is so right now, as one look found it.
#[derive(Clone, Debug, Default, PartialEq)]
struct Seen {
    fullscreen_game: bool,
    microphone: bool,
    /// The USB ids of what is plugged in.
    devices: BTreeSet<String>,
    /// The programs of the rules that run (see [`bare`]).
    programs: BTreeSet<String>,
}

/// Something that comes and goes, damped.
#[derive(Clone, Copy, Debug, Default)]
struct Damped {
    /// Whether it counts; `None` before the first look.
    on: Option<bool>,
    /// It has been otherwise since.
    otherwise: Option<Instant>,
}

impl Damped {
    /// One look: whether it counts now. `settle`: how long it has to be so first.
    fn step(&mut self, now: Instant, so: bool, settle: Duration) -> bool {
        let on = *self.on.get_or_insert(so);
        if so == on {
            self.otherwise = None;
            return on;
        }
        let since = *self.otherwise.get_or_insert(now);
        if now.saturating_duration_since(since) < if so { settle } else { LINGER } {
            return on;
        }
        *self = Self { on: Some(so), otherwise: None };
        so
    }

    fn counts(&self) -> bool {
        self.on == Some(true)
    }
}

/// What counts now, of what the rules wait for ([`AppState::triggers`]).
#[derive(Clone, Debug, Default)]
pub struct Triggers {
    /// `None` while no rule waits for it.
    fullscreen_game: Option<Damped>,
    microphone: Option<Damped>,
    /// By USB ids.
    devices: BTreeMap<String, Damped>,
    /// By program (see [`bare`]), with the rules that named it at the last look.
    programs: BTreeMap<String, (Vec<AutoProfileRule>, Damped)>,
}

impl Triggers {
    /// With these counting now.
    #[cfg(test)]
    pub fn with(fullscreen_game: bool, microphone: bool, devices: &[&str]) -> Self {
        let on = |so: bool| Damped { on: Some(so), otherwise: None };
        Self {
            fullscreen_game: Some(on(fullscreen_game)),
            microphone: Some(on(microphone)),
            devices: devices.iter().map(|usb| (usb.to_string(), on(true))).collect(),
            programs: BTreeMap::new(),
        }
    }

    /// Takes in one look at which programs of `rules` run (as named).
    #[cfg(test)]
    pub fn see_programs(&mut self, now: Instant, rules: &[AutoProfileRule], running: &[&str]) {
        let seen = Seen { programs: running.iter().map(|p| bare(p)).collect(), ..Seen::default() };
        self.step(now, &Wanted::by(rules), &seen);
    }

    pub fn fullscreen_game(&self) -> bool {
        self.fullscreen_game.is_some_and(|d| d.counts())
    }

    pub fn microphone(&self) -> bool {
        self.microphone.is_some_and(|d| d.counts())
    }

    pub fn plugged_in(&self, usb: &str) -> bool {
        self.devices.get(usb).is_some_and(Damped::counts)
    }

    /// Whether a rule's `program` counts as running: it runs, or did until less than
    /// [`LINGER`] ago. Only for programs the rules named at the last look.
    pub fn program_runs(&self, program: &str) -> bool {
        self.programs.get(&bare(program)).is_some_and(|(_, d)| d.counts())
    }

    /// Takes in one look; what no rule waits for any more is forgotten.
    fn step(&mut self, now: Instant, wanted: &Wanted, seen: &Seen) {
        let one = |d: &mut Option<Damped>, wanted: bool, so: bool, settle: Duration| {
            if wanted {
                d.get_or_insert_default().step(now, so, settle);
            } else {
                *d = None;
            }
        };
        one(&mut self.fullscreen_game, wanted.fullscreen_game, seen.fullscreen_game, SETTLE);
        one(&mut self.microphone, wanted.microphone, seen.microphone, SETTLE_MICROPHONE);
        self.devices.retain(|usb, _| wanted.devices.contains(usb));
        for usb in &wanted.devices {
            self.devices.entry(usb.clone()).or_default().step(now, seen.devices.contains(usb), SETTLE);
        }
        self.programs.retain(|p, _| wanted.programs.contains_key(p));
        for (p, rules) in &wanted.programs {
            let (named, damped) = self.programs.entry(p.clone()).or_insert_with(|| (rules.clone(), Damped::default()));
            // Its rules changed: how it is now counts at once.
            if named != rules {
                (*named, *damped) = (rules.clone(), Damped::default());
            }
            damped.step(now, seen.programs.contains(p), Duration::ZERO);
        }
    }

    /// `now` of `GET /api/triggers`: `null` for what no rule waits for.
    fn view(&self) -> Value {
        json!({
            "fullscreen_game": self.fullscreen_game.map(|d| d.counts()),
            "microphone": self.microphone.map(|d| d.counts()),
            "devices": self.devices.iter().filter(|(_, d)| d.counts()).map(|(usb, _)| usb).collect::<Vec<_>>(),
        })
    }
}

/// Looks at what the rules wait for; for the auto-profile thread, which keeps it.
#[derive(Default)]
pub struct Looker {
    /// The known game that filled the screen last, while it runs.
    game: Option<String>,
    microphone: microphone::Look,
    lookout: Lookout,
    /// The devices at the last reading of the list.
    devices: BTreeSet<String>,
    /// The games of the library the rules' programs are.
    library: Library,
}

/// The games of the library that the rules' programs are, as the list of programs last
/// had them.
#[derive(Default)]
struct Library {
    /// When that was, by which look at the installed games.
    read: Option<(Instant, Option<Instant>)>,
    programs: BTreeSet<String>,
    runs: BTreeMap<String, Runs>,
}

impl Library {
    /// The games of `programs` (see [`bare`]), looked up again when they changed, the
    /// installed games were looked for again, or [`LOOK_UP`] has passed.
    fn of(&mut self, state: &AppState, programs: BTreeSet<String>, now: Instant) -> &BTreeMap<String, Runs> {
        let look = crate::programs::looked_at();
        if self.programs != programs || self.read.is_none_or(|(at, by)| by != look || now.saturating_duration_since(at) >= LOOK_UP) {
            self.runs = crate::programs::library_games(state, &programs);
            self.programs = programs;
            self.read = Some((now, look));
        }
        &self.runs
    }
}

/// Which of `programs` (see [`bare`]) run: by name, or as the game of the library
/// `games` has for it, from one of its folder's programs (`running`).
fn running_programs<'a>(
    programs: impl Iterator<Item = &'a String>,
    by_name: impl Fn(&str) -> bool,
    games: &BTreeMap<String, Runs>,
    running: &[Named],
) -> BTreeSet<String> {
    programs
        .filter(|p| by_name(p) || games.get(*p).is_some_and(|g| running.iter().any(|r| g.is(r))))
        .cloned()
        .collect()
}

impl Looker {
    /// One look, taken into [`AppState::triggers`].
    pub fn look(&mut self, state: &AppState, now: Instant) {
        let wanted = Wanted::by(&lock(&state.config).games.auto_profiles);
        if wanted == Wanted::default() {
            *self = Self::default();
        }
        let seen = Seen {
            fullscreen_game: wanted.fullscreen_game && self.game(state),
            microphone: wanted.microphone && self.microphone.in_use(state, now),
            devices: if wanted.devices.is_empty() { BTreeSet::new() } else { self.devices(now) },
            programs: self.programs(state, &wanted, now),
        };
        lock(&state.triggers).step(now, &wanted, &seen);
    }

    /// Which programs of the rules run now (see [`running_programs`]).
    fn programs(&mut self, state: &AppState, wanted: &Wanted, now: Instant) -> BTreeSet<String> {
        if wanted.programs.is_empty() {
            return BTreeSet::new();
        }
        let processes = &state.game_ctx.processes;
        let games = self.library.of(state, wanted.programs.keys().cloned().collect(), now);
        let names: BTreeSet<String> = games.values().flat_map(Runs::names).cloned().collect();
        let running = if names.is_empty() { Vec::new() } else { processes.named(&names) };
        running_programs(wanted.programs.keys(), |p| processes.is_running(p), games, &running)
    }

    /// Whether a game fills the screen, or did and still runs.
    fn game(&mut self, state: &AppState) -> bool {
        match crate::game_hold::filling_the_screen(state) {
            Some(program) => {
                self.game = Some(program).filter(|p| crate::game_hold::is_known_game(state, p));
                true
            }
            None => {
                self.game = self.game.take().filter(|p| state.game_ctx.processes.is_running(p));
                self.game.is_some()
            }
        }
    }

    /// The USB ids of what is plugged in, read again when that may have changed.
    fn devices(&mut self, now: Instant) -> BTreeSet<String> {
        let (changes, notified) = crate::hotplug::changes();
        if self.lookout.due(now, changes, notified) {
            self.lookout.read(now, changes);
            // A list that can't be read says nothing: what was there still counts.
            if let Some(list) = plugged() {
                self.devices = list.iter().map(|d| usb_key(d.vid, d.pid)).collect();
            }
        }
        self.devices.clone()
    }
}

pub fn routes() -> Router<Arc<AppState>> {
    Router::new().route("/api/triggers", get(view))
}

#[derive(Deserialize)]
struct Ask {
    /// The devices to choose from as well (their list is read for it).
    #[serde(default)]
    devices: bool,
}

/// `GET /api/triggers[?devices=true]`: which conditions this system can tell
/// (`available`), which of those the rules wait for hold (`now`), and the devices a
/// rule can wait for (`devices`). From this PC only: what is plugged in and whether
/// the microphone is in use are private.
async fn view(State(s): St, peer: Option<Peer>, Query(q): Query<Ask>) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    blocking(move || {
        let mut out = json!({
            "available": {
                "fullscreen_game": cfg!(windows),
                "microphone": microphone::available(&st),
                "device": true,
            },
            "now": lock(&st.triggers).view(),
        });
        if q.devices {
            let named = st.devices.snapshot().into_iter().filter_map(|d| {
                let ids = usb_of(&d.info.id)?;
                let given = lock(&st.config).devices.get(&d.info.id).and_then(|c| c.name.clone());
                Some((ids, given.filter(|n| !n.trim().is_empty()).unwrap_or(d.info.name)))
            });
            let list = if st.overrides.demo(&lock(&st.config)) { made_up() } else { plugged().unwrap_or_default() };
            out["devices"] = to_choose(list, named.collect());
        }
        Json(out)
    })
    .await
}

/// What is plugged in, in the demo: nothing of this computer's shows there. (The ids are
/// pid.codes' for tests.)
fn made_up() -> Vec<Plugged> {
    let names = ["Joystick", "Wireless headset", "Webcam"];
    (1..).zip(names).map(|(pid, name)| Plugged { vid: 0x1209, pid, name: name.into() }).collect()
}

/// The devices to choose from: Candela's own first, by the names they have there, then
/// the others by what they call themselves.
fn to_choose(list: Vec<Plugged>, named: BTreeMap<String, String>) -> Value {
    let mut out: Vec<(bool, String, String)> = list
        .into_iter()
        .map(|d| {
            let usb = usb_key(d.vid, d.pid);
            let own = named.get(&usb).cloned();
            (own.is_none(), own.unwrap_or(d.name), usb)
        })
        .collect();
    out.sort_by_cached_key(|(other, name, usb)| (*other, name.is_empty(), name.to_lowercase(), usb.clone()));
    out.into_iter().map(|(other, name, usb)| json!({ "usb": usb, "name": name, "candela": !other })).collect()
}

/// The USB ids in one of Candela's device ids (`driver:vid:pid:…`), as rules write them.
fn usb_of(id: &str) -> Option<String> {
    let mut parts = id.split(':').skip(1);
    let hex4 = |s: &str| (s.len() == 4).then(|| u16::from_str_radix(s, 16).ok()).flatten();
    Some(usb_key(hex4(parts.next()?)?, hex4(parts.next()?)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: fn(Instant, u64) -> Instant = |t0, s| t0 + Duration::from_secs(s);

    #[test]
    fn what_is_so_at_the_first_look_counts_at_once() {
        let t0 = Instant::now();
        assert!(Damped::default().step(t0, true, SETTLE));
        assert!(!Damped::default().step(t0, false, SETTLE));
    }

    #[test]
    fn a_device_that_reconnects_switches_nothing() {
        let t0 = Instant::now();
        let mut stick = Damped::default();
        // There, gone for 8 s, there again.
        let seen = |s: u64| !(10..18).contains(&s);
        for s in (0..40).step_by(2) {
            assert!(stick.step(T(t0, s), seen(s), SETTLE), "at {s} s");
        }
        // Unplugged for good: it counts for 10 s more.
        assert!(stick.step(T(t0, 40), false, SETTLE));
        assert!(stick.step(T(t0, 48), false, SETTLE));
        assert!(!stick.step(T(t0, 50), false, SETTLE));
        // Back: counts once it has been there for a moment.
        assert!(!stick.step(T(t0, 60), true, SETTLE));
        assert!(stick.step(T(t0, 62), true, SETTLE));
    }

    #[test]
    fn a_microphone_opened_for_a_second_switches_nothing() {
        let t0 = Instant::now();
        let mut mic = Damped::default();
        for (s, so) in [(0, false), (2, true), (4, false), (6, true), (8, false)] {
            assert!(!mic.step(T(t0, s), so, SETTLE_MICROPHONE), "at {s} s");
        }
        for (s, want) in [(10, false), (12, false), (14, true)] {
            assert_eq!(mic.step(T(t0, s), true, SETTLE_MICROPHONE), want, "at {s} s");
        }
    }

    fn rules(v: Value) -> Vec<AutoProfileRule> {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn only_what_an_enabled_rule_waits_for_is_looked_at() {
        let w = Wanted::by(&rules(json!([
            { "process": "aces.exe", "profile": "WT" },
            { "profile": "Call", "microphone": true, "enabled": false },
            { "profile": "Fly", "device": { "usb": "044f:0402" } },
            { "profile": "Fly", "device": { "usb": "044f:0404" }, "fullscreen_game": true },
            { "profile": "Bad", "device": { "usb": "what" }, "microphone": true },
        ])));
        assert!(w.fullscreen_game && !w.microphone);
        assert_eq!(w.devices, BTreeSet::from(["044f:0402".to_string(), "044f:0404".to_string()]));
        assert_eq!(w.programs.keys().collect::<Vec<_>>(), ["aces"], "a rule that is off names none");
        let only = Wanted::by(&rules(json!([{ "process": "a", "profile": "b" }])));
        assert_eq!(Wanted { programs: BTreeMap::new(), ..only }, Wanted::default());
    }

    #[test]
    fn what_no_rule_waits_for_any_more_is_forgotten() {
        let t0 = Instant::now();
        let all = Wanted { fullscreen_game: true, microphone: true, devices: BTreeSet::from(["044f:0402".into()]), ..Wanted::default() };
        let seen = Seen { fullscreen_game: true, microphone: true, devices: BTreeSet::from(["044f:0402".into(), "1b1c:0c10".into()]), ..Seen::default() };
        let mut t = Triggers::default();
        assert!(!t.fullscreen_game() && !t.microphone() && !t.plugged_in("044f:0402"));
        t.step(t0, &all, &seen);
        assert!(t.fullscreen_game() && t.microphone() && t.plugged_in("044f:0402"));
        assert!(!t.plugged_in("1b1c:0c10"), "no rule waits for it");
        assert_eq!(t.view(), json!({ "fullscreen_game": true, "microphone": true, "devices": ["044f:0402"] }));
        t.step(T(t0, 2), &Wanted::default(), &Seen::default());
        assert_eq!(t.view(), json!({ "fullscreen_game": null, "microphone": null, "devices": [] }));
    }

    #[test]
    fn a_program_that_starts_itself_anew_keeps_counting() {
        let t0 = Instant::now();
        let game = rules(json!([{ "process": "Game.exe", "profile": "Game" }]));
        let mut t = Triggers::default();
        // Gone for 8 s while it starts again.
        let seen = |s: u64| !(10..18).contains(&s);
        for s in (0..30).step_by(2) {
            t.see_programs(T(t0, s), &game, if seen(s) { &["game"] } else { &[] });
            assert!(t.program_runs("game.exe") && t.program_runs("GAME"), "at {s} s");
        }
        // Quit for good: it counts for 10 s more.
        t.see_programs(T(t0, 30), &game, &[]);
        t.see_programs(T(t0, 38), &game, &[]);
        assert!(t.program_runs("game.exe"));
        t.see_programs(T(t0, 40), &game, &[]);
        assert!(!t.program_runs("game.exe"));
        // Started: it counts at once. A program no rule names never does.
        t.see_programs(T(t0, 42), &game, &["game", "other"]);
        assert!(t.program_runs("game.exe") && !t.program_runs("other"));
        assert_eq!(t.view()["devices"], json!([]), "which program runs isn't told");
    }

    #[test]
    fn a_changed_or_removed_rule_counts_at_once() {
        let t0 = Instant::now();
        let game = rules(json!([{ "process": "game.exe", "profile": "Game", "pause_devices": ["ram"] }]));
        let mut t = Triggers::default();
        t.see_programs(t0, &game, &["game"]);
        t.see_programs(T(t0, 2), &game, &[]);
        assert!(t.program_runs("game.exe"), "lingers");
        let resumed = rules(json!([{ "process": "game.exe", "profile": "Game", "pause_devices": [] }]));
        t.see_programs(T(t0, 3), &resumed, &[]);
        assert!(!t.program_runs("game.exe"), "changed");
        t.see_programs(T(t0, 4), &resumed, &["game"]);
        t.see_programs(T(t0, 5), &[], &[]);
        assert!(!t.program_runs("game.exe"), "removed");
        let mut off = resumed.clone();
        off[0].enabled = false;
        t.see_programs(T(t0, 6), &resumed, &["game"]);
        t.see_programs(T(t0, 7), &off, &[]);
        assert!(!t.program_runs("game.exe"), "switched off");
    }

    #[test]
    fn a_rule_for_a_games_first_program_counts_while_another_of_its_programs_runs() {
        let bg3 = r"D:\Steam\steamapps\common\Baldurs Gate 3";
        let programs: BTreeSet<String> = ["bg3".to_string(), "notepad".to_string()].into();
        let games = crate::programs::testing::steam_games(&[("Baldur's Gate 3", bg3, &["bg3.exe", "bg3_dx11.exe"])], &programs);
        let dx11 = Named { name: "bg3_dx11".into(), path: Some(format!(r"{bg3}\bin\bg3_dx11.exe")) };
        let none = |_: &str| false;
        assert_eq!(running_programs(programs.iter(), none, &games, std::slice::from_ref(&dx11)), BTreeSet::from(["bg3".to_string()]));
        // The same name from elsewhere isn't the game.
        let elsewhere = Named { path: Some(r"C:\Mods\bg3_dx11.exe".into()), ..dx11 };
        assert!(running_programs(programs.iter(), none, &games, &[elsewhere]).is_empty());
        // By name, as before.
        let notepad = |p: &str| p == "notepad";
        assert_eq!(running_programs(programs.iter(), notepad, &games, &[]), BTreeSet::from(["notepad".to_string()]));
    }

    #[test]
    fn candelas_devices_come_first_under_their_names_there() {
        let d = |vid, pid, name: &str| Plugged { vid, pid, name: name.into() };
        assert_eq!(usb_of("corsair_lighting_node:1b1c:0c10:serial-1").as_deref(), Some("1b1c:0c10"));
        assert_eq!(usb_of("virtual:keyboard"), None);
        assert_eq!(usb_of("wled:192.168.1.20"), None);
        let got = to_choose(
            vec![d(0x044f, 0x0402, "Joystick"), d(0x1b1c, 0x0c10, "CORSAIR Commander PRO"), d(0x0001, 0x0002, ""), d(0x3344, 0x8193, "boom")],
            BTreeMap::from([("1b1c:0c10".to_string(), "Case fans".to_string())]),
        );
        assert_eq!(
            got,
            json!([
                { "usb": "1b1c:0c10", "name": "Case fans", "candela": true },
                { "usb": "3344:8193", "name": "boom", "candela": false },
                { "usb": "044f:0402", "name": "Joystick", "candela": false },
                { "usb": "0001:0002", "name": "", "candela": false },
            ])
        );
    }
}
