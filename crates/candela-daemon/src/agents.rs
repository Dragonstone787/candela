//! Lights for coding agents (the Coding agents module, off until turned on): the
//! keyboard, or whatever the user picks, glows in one colour while Claude Code or
//! Codex waits for an answer, and in others while it works and once it is done.
//!
//! The agents tell Candela themselves: both can run a command at certain moments (their
//! hooks), and that command is `candela agent waiting|working|done|off` ([`cli`]). The
//! user pastes the lines into the agent's own settings (the module's page shows them);
//! Candela never changes those files. The command passes the state on to the running
//! service (`POST /api/agents`), with the agent's name and its session's id; nothing
//! else of what the agent hands its hooks is read.
//!
//! Several agents run at once, so each session has its own state, and one shows:
//! waiting before working before done. A session's sub-agents (Claude Code's, which
//! report with the same session and an `agent` of their own) each have a state of their
//! own too, so one that waits isn't covered by the main agent at work; a session shows
//! its most urgent one. A sub-agent's `off` ends its state, and the end of the main
//! agent's turn (`done`) or of the session (`off`) ends all of them. A session that ended without saying so (it
//! crashed, its terminal was closed) is forgotten after a while without news
//! ([`Kind::lasts`]). Nothing polls for that: each report sets one timer for the next
//! session to forget.
//!
//! What shows is a signal, `agents.waiting`, `agents.working` or `agents.done` (1 for
//! the one that shows, 0 for the others, none without a session), and an event of the
//! same name when it changes, so everything in Candela that takes signals and events
//! can use them. The lights are three ordinary reactions of the profile, held by those
//! signals, which turning the module on adds to it ([`add_lights`]).

pub mod cli;

use crate::config::Config;
use crate::state::{AppState, lock};
use crate::web::{ApiError, ApiJson, ApiResult, Peer, St, from_this_pc, present, update_scene};
use axum::extract::State;
use axum::routing::{get, put};
use axum::{Json, Router};
use candela_core::color::Rgb;
use candela_core::device::DeviceKind;
use candela_core::game::SignalDesc;
use candela_core::reactions::{ReactionRule, ReactionSpec};
use candela_core::scene::SceneSpec;
use candela_core::signals::Event;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The module's id.
pub const MODULE_ID: &str = "coding_agents";
/// What its signals and events start with.
const PREFIX: &str = "agents.";
/// Most sessions kept: the one without news for longest goes first.
const MAX_SESSIONS: usize = 64;
/// Longest name of an agent and longest session id, in characters.
const MAX_NAME: usize = 40;
const MAX_SESSION: usize = 128;
/// What an agent is called that doesn't say.
const NAMELESS: &str = "Agent";

/// What an agent does. The order is what shows when several run: the last one wins.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Done,
    Working,
    Waiting,
}

impl Kind {
    const ALL: [Kind; 3] = [Kind::Waiting, Kind::Working, Kind::Done];

    /// As in the API and on the command line.
    fn id(self) -> &'static str {
        match self {
            Kind::Waiting => "waiting",
            Kind::Working => "working",
            Kind::Done => "done",
        }
    }

    /// Its signal and its event.
    fn signal(self) -> String {
        format!("{PREFIX}{}", self.id())
    }

    /// How long it counts without news. An agent at work reports after every step, but
    /// one step (a build, a long answer) may take a good while; a question may wait for
    /// somebody who is away; being done is only news for some minutes.
    fn lasts(self) -> Duration {
        Duration::from_secs(60 * match self {
            Kind::Waiting => 60,
            Kind::Working => 30,
            Kind::Done => 5,
        })
    }

    /// Its light at first: amber asks for something, blue is at work, green is done.
    fn color(self) -> Rgb {
        match self {
            Kind::Waiting => Rgb::new(255, 176, 0),
            Kind::Working => Rgb::new(0, 90, 255),
            Kind::Done => Rgb::new(0, 255, 80),
        }
    }

    /// Its light: a steady colour on `devices` (none: all) for as long as it shows.
    fn light(self, devices: Option<Vec<String>>) -> ReactionRule {
        ReactionRule {
            enabled: true,
            event: self.signal(),
            effect: ReactionSpec::Solid { color: self.color(), duration_ms: 1000, fade_ms: 150 },
            devices,
            scale_by_value: false,
            hold: Some(self.signal()),
            under: false,
        }
    }
}

/// One run of an agent.
#[derive(Clone, Debug)]
struct Session {
    name: String,
    /// The agent's own id of it, empty when it gave none.
    id: String,
    /// A sub-agent's id in that session; empty for the main agent.
    agent: String,
    kind: Kind,
    /// Since when it does this.
    since: Instant,
    /// The last news of it.
    seen: Instant,
}

impl Session {
    fn ends(&self) -> Instant {
        self.seen + self.kind.lasts()
    }
}

/// The agents that run now ([`AppState::agents`]).
#[derive(Debug, Default)]
pub struct Agents(Mutex<Sessions>);

#[cfg(test)]
impl Agents {
    /// Makes the last news of `name` older.
    pub fn age_for_test(&self, name: &str, by: Duration) {
        for s in lock(&self.0).list.iter_mut().filter(|s| s.name == name) {
            s.seen -= by;
        }
    }
}

#[derive(Debug, Default)]
struct Sessions {
    list: Vec<Session>,
    /// What the signals say.
    shown: Option<Kind>,
    /// Counts the timers, so one that a later report replaced does nothing.
    timer: u64,
}

impl Sessions {
    /// Takes a report: what the session (or its sub-agent `agent`) does now, or that it
    /// ended (`None`). The main agent done or ended ends its sub-agents too.
    fn report(&mut self, name: &str, id: &str, agent: &str, kind: Option<Kind>, now: Instant) {
        if agent.is_empty() && matches!(kind, None | Some(Kind::Done)) {
            self.list.retain(|s| s.agent.is_empty() || s.name != name || s.id != id);
        }
        let at = self.list.iter().position(|s| s.name == name && s.id == id && s.agent == agent);
        match (at, kind) {
            (Some(i), None) => {
                self.list.remove(i);
            }
            (None, None) => {}
            (Some(i), Some(kind)) => {
                let s = &mut self.list[i];
                if s.kind != kind {
                    s.kind = kind;
                    s.since = now;
                }
                s.seen = now;
            }
            (None, Some(kind)) => {
                if self.list.len() >= MAX_SESSIONS
                    && let Some(i) = (0..self.list.len()).min_by_key(|&i| self.list[i].seen)
                {
                    self.list.remove(i);
                }
                self.list.push(Session { name: name.into(), id: id.into(), agent: agent.into(), kind, since: now, seen: now });
            }
        }
    }

    /// Forgets the sessions without news for too long.
    fn forget(&mut self, now: Instant) {
        self.list.retain(|s| s.ends() > now);
    }

    /// The session that shows: of those that ask for most, the one that did first.
    fn winner(&self) -> Option<&Session> {
        self.list.iter().min_by_key(|s| (std::cmp::Reverse(s.kind), s.since))
    }

    /// Each session once, with its most urgent state (its main agent's or a sub-agent's).
    fn by_session(&self) -> Vec<&Session> {
        let mut out: Vec<&Session> = Vec::new();
        for s in &self.list {
            match out.iter_mut().find(|o| o.name == s.name && o.id == s.id) {
                Some(o) if (std::cmp::Reverse(s.kind), s.since) < (std::cmp::Reverse(o.kind), o.since) => *o = s,
                Some(_) => {}
                None => out.push(s),
            }
        }
        out
    }

    /// When the next session is forgotten.
    fn next_end(&self) -> Option<Instant> {
        self.list.iter().map(Session::ends).min()
    }
}

/// Whether the module is on.
fn on(s: &AppState) -> bool {
    crate::modules::installed(&lock(&s.config), MODULE_ID)
}

fn check_on(s: &AppState) -> Result<(), ApiError> {
    if on(s) { Ok(()) } else { Err(ApiError::not_found("the Coding agents module is off (Modules page)")) }
}

/// Puts what shows now into the signals, says so when it changed, and sets the timer
/// for the next session to forget. In the service's runtime only (for the timer).
fn refresh(s: &Arc<AppState>) {
    let now = Instant::now();
    // Held to the end, so two reports at once can't leave the older one showing.
    let mut agents = lock(&s.agents.0);
    agents.forget(now);
    agents.timer += 1;
    let timer = agents.timer;
    let next = agents.next_end();
    let winner = agents.winner().map(|w| (w.kind, w.name.clone()));
    let kind = winner.as_ref().map(|w| w.0);
    {
        let mut signals = lock(&s.signals);
        if kind.is_none() {
            signals.remove_prefix(PREFIX);
        } else {
            for k in Kind::ALL {
                // The timer takes them away in time; this is only for a late one.
                signals.set_for(k.signal(), if Some(k) == kind { 1.0 } else { 0.0 }, k.lasts() + Duration::from_secs(60));
            }
        }
    }
    if agents.shown != kind {
        agents.shown = kind;
        if let Some((kind, name)) = winner {
            s.push_event(Event::new(kind.signal()).with_text(name));
        }
        // A light that ends has no event: the lighting may be resting.
        s.render_wake.wake();
    }
    drop(agents);
    if let Some(at) = next {
        let s = Arc::clone(s);
        tokio::spawn(async move {
            tokio::time::sleep_until(at.into()).await;
            if lock(&s.agents.0).timer == timer {
                refresh(&s);
            }
        });
    }
}

/// Starts the light of what shows once more, when `scene` (which has just begun to run)
/// has one: a reaction starts with its event, and that one was before this scene.
pub fn lights_again(s: &AppState, scene: &SceneSpec) {
    let Some(kind) = lock(&s.agents.0).shown else { return };
    let name = kind.signal();
    if scene.reactions.iter().any(|r| r.enabled && r.event == name && r.hold.as_deref() == Some(&name)) {
        s.push_event(Event::new(name));
    }
}

/// The module was turned on or off: off, every session is forgotten.
pub fn sync(s: &AppState) {
    if on(s) {
        return;
    }
    let mut agents = lock(&s.agents.0);
    agents.list.clear();
    agents.shown = None;
    agents.timer += 1;
    lock(&s.signals).remove_prefix(PREFIX);
    s.render_wake.wake();
}

/// The module was turned on: the active profile gets the three lights, on the
/// keyboards or without one on everything, unless it has some already.
pub fn add_lights(s: &AppState) {
    let devices = keyboards(s);
    let added = update_scene(s, |scene| {
        if scene.reactions.iter().any(|r| r.event.starts_with(PREFIX)) {
            return false;
        }
        let before = scene.reactions.len();
        scene.reactions.extend(Kind::ALL.map(|k| k.light(devices.clone())));
        // A profile that is full stays as it is; its lights can be turned on later.
        if scene.check_limits().is_err() {
            scene.reactions.truncate(before);
            return false;
        }
        true
    });
    if let Err(e) = added {
        tracing::warn!("the coding agents' lights: {}", e.message());
    }
}

/// The keyboards there are, `None` without one.
fn keyboards(s: &AppState) -> Option<Vec<String>> {
    let ids: Vec<String> = s
        .devices
        .snapshot()
        .into_iter()
        .filter(|d| d.info.kind == DeviceKind::Keyboard)
        .map(|d| d.info.id)
        .collect();
    (!ids.is_empty()).then_some(ids)
}

/// Its signals, for the pickers.
pub fn signal_catalog(cfg: &Config) -> Vec<SignalDesc> {
    if !crate::modules::installed(cfg, MODULE_ID) {
        return Vec::new();
    }
    let what = |k| match k {
        Kind::Waiting => "A coding agent waits for an answer (1)",
        Kind::Working => "A coding agent works and none waits for an answer (1)",
        Kind::Done => "A coding agent is done and none works or waits (1)",
    };
    Kind::ALL
        .map(|k| SignalDesc { name: k.signal(), description: what(k).into(), unit: String::new(), range: [0.0, 1.0] })
        .into()
}

pub fn routes() -> Router<Arc<AppState>> {
    Router::new().route("/api/agents", get(view).post(report)).route("/api/agents/lights", put(lights_put))
}

/// `text` without control characters and spaces around it, at most `max` characters.
fn clean(text: &str, max: usize) -> String {
    text.chars().filter(|c| !c.is_control()).take(max).collect::<String>().trim().to_string()
}

/// What `candela agent` sends.
#[derive(Deserialize)]
struct Report {
    #[serde(default)]
    name: String,
    #[serde(default)]
    session: String,
    /// A sub-agent's id in the session (Claude Code's `agent_id`); none for the main agent.
    #[serde(default)]
    agent: String,
    state: Reported,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Reported {
    Waiting,
    Working,
    Done,
    /// The session ended.
    Off,
}

/// `POST /api/agents` `{"state": "waiting", "name": "Claude", "session": "…", "agent": "…"}`:
/// what an agent (or a sub-agent of its session) does now. Paired computers too, for an agent that runs on another one, unless
/// an alert that may turn this PC off watches these signals (as `POST /api/signals`).
async fn report(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<Report>) -> ApiResult {
    check_on(&s)?;
    let names = Kind::ALL.map(Kind::signal);
    crate::alerts::check_push(&s, from_this_pc(peer).is_ok(), names.iter().map(String::as_str))
        .map_err(ApiError::forbidden)?;
    let kind = match body.state {
        Reported::Waiting => Some(Kind::Waiting),
        Reported::Working => Some(Kind::Working),
        Reported::Done => Some(Kind::Done),
        Reported::Off => None,
    };
    let name = Some(clean(&body.name, MAX_NAME)).filter(|n| !n.is_empty()).unwrap_or_else(|| NAMELESS.into());
    lock(&s.agents.0).report(&name, &clean(&body.session, MAX_SESSION), &clean(&body.agent, MAX_SESSION), kind, Instant::now());
    refresh(&s);
    Ok(Json(json!({ "state": lock(&s.agents.0).shown })))
}

/// `GET /api/agents`: the agents that run now, their lights in the active profile, and
/// for this PC the program their hooks run.
async fn view(State(s): St, peer: Option<Peer>) -> ApiResult {
    check_on(&s)?;
    let (state, agents) = {
        let now = Instant::now();
        let mut agents = lock(&s.agents.0);
        agents.forget(now);
        let list: Vec<Value> = agents
            .by_session()
            .into_iter()
            .map(|a| json!({ "name": a.name, "state": a.kind, "for_s": now.duration_since(a.since).as_secs() }))
            .collect();
        (agents.winner().map(|w| w.kind), list)
    };
    let command = from_this_pc(peer).is_ok().then(program).flatten();
    Ok(Json(json!({
        "state": state,
        "agents": agents,
        "lights": lights(&s),
        "command": command.map(|p| json!({ "program": p, "windows": cfg!(windows) })),
    })))
}

/// The program the agents' hooks run: `candela`, or on Windows `candelaw.exe` beside it,
/// which passes the arguments on, shows no window and is done at once.
fn program() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let quiet = exe.with_file_name("candelaw.exe");
    Some(if cfg!(windows) && quiet.is_file() { quiet } else { exe })
}

/// The lights in the active profile. A state's reactions are those to its event; the
/// first one's colour and devices are shown.
fn lights(s: &AppState) -> Value {
    let profile = lock(&s.profile).active.clone();
    let engine = lock(&s.engine);
    let reactions = &engine.scene().reactions;
    let mut view = json!({
        "profile": profile,
        "devices": reactions.iter().find(|r| kind_of(r).is_some()).and_then(|r| r.devices.clone()),
    });
    for k in Kind::ALL {
        let mine: Vec<_> = reactions.iter().filter(|r| kind_of(r) == Some(k)).collect();
        view[k.id()] = json!({
            "enabled": mine.iter().any(|r| r.enabled),
            "color": mine.first().map_or(k.color(), |r| r.effect.color()),
        });
    }
    view
}

/// The state whose light a reaction is.
fn kind_of(r: &ReactionRule) -> Option<Kind> {
    let state = r.event.strip_prefix(PREFIX)?;
    Kind::ALL.into_iter().find(|k| k.id() == state)
}

#[derive(Clone, Default, Deserialize)]
struct LightPatch {
    enabled: Option<bool>,
    color: Option<Rgb>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LightsPatch {
    #[serde(default)]
    waiting: LightPatch,
    #[serde(default)]
    working: LightPatch,
    #[serde(default)]
    done: LightPatch,
    /// `null`: all of them. Absent: as they are.
    #[serde(default, deserialize_with = "present")]
    devices: Option<Option<Vec<String>>>,
}

impl LightsPatch {
    fn of(&self, k: Kind) -> &LightPatch {
        match k {
            Kind::Waiting => &self.waiting,
            Kind::Working => &self.working,
            Kind::Done => &self.done,
        }
    }

    /// Changes `scene`'s lights; whether that changed anything. A state without a
    /// light gets Candela's once it is turned on, on the devices of the others.
    fn apply(&self, scene: &mut SceneSpec, keyboards: Option<Vec<String>>) -> bool {
        let before = scene.reactions.clone();
        let others = scene.reactions.iter().find(|r| kind_of(r).is_some()).map(|r| r.devices.clone());
        for k in Kind::ALL {
            let patch = self.of(k);
            if patch.enabled == Some(true) && !scene.reactions.iter().any(|r| kind_of(r) == Some(k)) {
                scene.reactions.push(k.light(others.clone().unwrap_or(keyboards.clone())));
            }
            for r in scene.reactions.iter_mut().filter(|r| kind_of(r) == Some(k)) {
                if let Some(on) = patch.enabled {
                    r.enabled = on;
                }
                if let Some(color) = patch.color {
                    *r.effect.color_mut() = color;
                }
                if let Some(devices) = &self.devices {
                    r.devices = devices.clone();
                }
            }
        }
        scene.reactions != before
    }
}

/// `PUT /api/agents/lights`: changes the lights in the active profile, only what the
/// body has: `{"waiting": {"enabled": true, "color": "#ffb000"}, "devices": ["…"]}`.
async fn lights_put(State(s): St, ApiJson(body): ApiJson<LightsPatch>) -> ApiResult {
    check_on(&s)?;
    let mut refused = None;
    let keyboards = keyboards(&s);
    update_scene(&s, |scene| {
        let changed = body.apply(scene, keyboards);
        refused = if changed { scene.check_limits().err() } else { None };
        changed && refused.is_none()
    })?;
    if let Some(e) = refused {
        return Err(ApiError::bad(e));
    }
    // One turned on or given another colour while its state lasts starts now.
    let scene = lock(&s.engine).scene().clone();
    lights_again(&s, &scene);
    Ok(Json(lights(&s)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(start: Instant, minutes: u64) -> Instant {
        start + Duration::from_secs(60 * minutes)
    }

    #[test]
    fn waiting_wins_over_working_over_done() {
        let t = Instant::now();
        let mut a = Sessions::default();
        let shows = |a: &Sessions| a.winner().map(|w| (w.name.clone(), w.kind));
        assert_eq!(shows(&a), None);
        a.report("Claude", "1", "", Some(Kind::Done), t);
        a.report("Codex", "x", "", Some(Kind::Working), t);
        assert_eq!(shows(&a), Some(("Codex".into(), Kind::Working)));
        // Another run of the same agent is one of its own.
        a.report("Claude", "2", "", Some(Kind::Waiting), at(t, 1));
        assert_eq!((a.list.len(), shows(&a)), (3, Some(("Claude".into(), Kind::Waiting))));
        // Answered: back to who works longest; ended: what is left.
        a.report("Claude", "2", "", Some(Kind::Working), at(t, 2));
        assert_eq!(shows(&a), Some(("Codex".into(), Kind::Working)));
        a.report("Codex", "x", "", None, at(t, 2));
        a.report("Claude", "2", "", None, at(t, 2));
        assert_eq!(shows(&a), Some(("Claude".into(), Kind::Done)));
        // An end of a session nobody knows is nothing.
        a.report("Claude", "9", "", None, at(t, 2));
        a.report("Claude", "1", "", None, at(t, 2));
        assert_eq!((a.list.len(), shows(&a)), (0, None));
    }

    #[test]
    fn a_sub_agent_has_a_state_of_its_own_until_it_or_its_main_agent_ends() {
        let t = Instant::now();
        let mut a = Sessions::default();
        let shows = |a: &Sessions| a.winner().map(|w| w.kind);
        a.report("Claude", "1", "", Some(Kind::Working), t);
        // A sub-agent asks; the main agent works on: the question shows all the same.
        a.report("Claude", "1", "sub-a", Some(Kind::Waiting), at(t, 1));
        a.report("Claude", "1", "", Some(Kind::Working), at(t, 2));
        assert_eq!(shows(&a), Some(Kind::Waiting));
        // The session is listed once, with its most urgent state.
        assert_eq!(a.by_session().iter().map(|s| s.kind).collect::<Vec<_>>(), [Kind::Waiting]);
        // Its stop ends its state alone.
        a.report("Claude", "1", "sub-b", Some(Kind::Working), at(t, 3));
        a.report("Claude", "1", "sub-a", None, at(t, 4));
        assert_eq!((a.list.len(), shows(&a)), (2, Some(Kind::Working)));
        // The main agent's turn ends: so do its sub-agents.
        a.report("Claude", "1", "sub-a", Some(Kind::Waiting), at(t, 5));
        a.report("Claude", "1", "", Some(Kind::Done), at(t, 6));
        assert_eq!((a.list.len(), shows(&a)), (1, Some(Kind::Done)));
        // And the session's end, all of them; another session's stay.
        a.report("Claude", "1", "sub-c", Some(Kind::Working), at(t, 7));
        a.report("Claude", "2", "sub-c", Some(Kind::Waiting), at(t, 7));
        a.report("Claude", "1", "", None, at(t, 8));
        assert_eq!((a.list.len(), shows(&a)), (1, Some(Kind::Waiting)));
    }

    #[test]
    fn a_session_without_news_is_forgotten_and_the_others_show() {
        let t = Instant::now();
        let mut a = Sessions::default();
        a.report("Claude", "crashed", "", Some(Kind::Waiting), t);
        a.report("Codex", "1", "", Some(Kind::Working), at(t, 50));
        a.forget(at(t, 59));
        assert_eq!(a.winner().unwrap().kind, Kind::Waiting);
        assert_eq!(a.next_end(), Some(at(t, 60)));
        a.forget(at(t, 60));
        assert_eq!((a.list.len(), a.winner().unwrap().kind), (1, Kind::Working));
        // News of the same state keep it, and it began when it began.
        a.report("Codex", "1", "", Some(Kind::Working), at(t, 70));
        assert_eq!((a.next_end(), a.list[0].since), (Some(at(t, 100)), at(t, 50)));
        a.report("Codex", "1", "", Some(Kind::Done), at(t, 71));
        a.forget(at(t, 76));
        assert!(a.list.is_empty() && a.next_end().is_none());
    }

    #[test]
    fn a_flood_of_sessions_stays_small() {
        let t = Instant::now();
        let mut a = Sessions::default();
        for i in 0..200u64 {
            a.report("Claude", &i.to_string(), "", Some(Kind::Working), t + Duration::from_secs(i));
        }
        assert_eq!((a.list.len(), a.list[0].id.as_str()), (MAX_SESSIONS, "136"));
    }

    #[test]
    fn names_are_cleaned() {
        assert_eq!(clean("  Claude\n", 40), "Claude");
        assert_eq!(clean("a\u{1b}[31mb", 40), "a[31mb");
        assert_eq!(clean(&"é".repeat(300), MAX_NAME).chars().count(), MAX_NAME);
    }

    #[test]
    fn a_change_keeps_the_rest_of_a_light() {
        let patch = |v: Value| serde_json::from_value::<LightsPatch>(v).unwrap();
        let mut scene = SceneSpec::default();
        // Nothing to change in a profile without lights, until one is turned on.
        assert!(!patch(json!({ "waiting": { "color": "#ff0000" }, "devices": null })).apply(&mut scene, None));
        assert!(patch(json!({ "waiting": { "enabled": true } })).apply(&mut scene, Some(vec!["kb".into()])));
        assert_eq!(scene.reactions, [Kind::Waiting.light(Some(vec!["kb".into()]))]);
        // Another one follows its devices, not the keyboards there are now.
        assert!(patch(json!({ "done": { "enabled": true, "color": "#00ff00" } })).apply(&mut scene, None));
        assert_eq!(scene.reactions[1].devices, Some(vec!["kb".into()]));
        assert_eq!(scene.reactions[1].effect.color(), Rgb::new(0, 255, 0));
        // An animation chosen on the Lighting page stays; only its colour changes.
        scene.reactions[0].effect = ReactionSpec::Pulse { color: Rgb::new(1, 2, 3), count: 4, period_ms: 500 };
        assert!(patch(json!({ "waiting": { "color": "#ff0000" }, "devices": null })).apply(&mut scene, None));
        assert_eq!(scene.reactions[0].effect, ReactionSpec::Pulse { color: Rgb::new(255, 0, 0), count: 4, period_ms: 500 });
        assert!(scene.reactions.iter().all(|r| r.devices.is_none()));
        // The same again changes nothing.
        assert!(!patch(json!({ "waiting": { "color": "#ff0000", "enabled": true }, "devices": null })).apply(&mut scene, None));
        assert!(serde_json::from_value::<LightsPatch>(json!({ "wating": {} })).is_err());
    }
}
