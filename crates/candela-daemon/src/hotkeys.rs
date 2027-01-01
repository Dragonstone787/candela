//! Global hotkeys (the Keybinds page's Hotkeys tab): a key that does one of quick
//! control's actions ([`crate::quick`]) from any program, from a game too. There is none
//! by default. The on-screen display's show/hide key is one of them, kept with the
//! display's settings.
//!
//! They live in the service, not in the Candela app: the service runs whenever Candela
//! works (the app and its tray icon can be closed), the actions are the service's own, and
//! a key registered with `RegisterHotKey` reaches the thread that registered it whatever
//! window is in front, with or without administrator rights on either side. It is no
//! keyboard hook, which an elevated window in front would cut off, which games' cheat
//! protection watches for, and through which everything typed would go.
//!
//! - One thread registers the keys and waits for them (`hotkeys/win.rs`); what a key does
//!   goes on elsewhere ([`press`]), so a slow action never holds up the next key.
//! - The keys follow the settings by themselves: every save looks whether the keys asked
//!   for changed ([`settings_changed`]). A hotkey for a profile that went lets its key go
//!   and takes it again once the profile is back.
//! - A key another program has is tried again every minute.
//! - Which key was pressed, and what stands on it, depends on the keyboard layout
//!   ([`keyboards`]): the page asks `POST /api/hotkeys/check`.
//! - Keys that only the device itself tells of, such as Corsair's G keys, aren't Windows'
//!   to register: Candela listens to the device ([`heard`]). So it does to the numbered
//!   buttons of sticks, gamepads, button boxes and Stream Decks ([`devices`]).
//! - Three buttons of the mouse (the wheel's press, back, forward) aren't either: Candela
//!   looks whether one is down, while a hotkey has one ([`mouse`]). The program in front
//!   gets the click too.
//! - Elsewhere than on Windows the hotkeys are kept but do nothing; there `candela do`
//!   does the same from the desktop's own shortcuts.
//!
//! Routes (see "Hotkeys" in docs/develop/api/quick-control.md), changes from this PC only: `GET|POST|PATCH
//! /api/hotkeys`, `PATCH|DELETE /api/hotkeys/{id}`, `POST /api/hotkeys/check`,
//! `POST /api/hotkeys/pause`, `POST /api/hotkeys/heard`, `POST /api/hotkeys/pressed`.

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) mod devices;
#[cfg_attr(not(windows), allow(dead_code))]
mod heard;
mod keyboards;
#[cfg_attr(not(windows), allow(dead_code))]
mod mouse;
#[cfg_attr(not(windows), allow(dead_code))]
mod press;
#[cfg_attr(not(windows), allow(dead_code))]
mod registered;
pub(crate) mod send;
#[cfg(windows)]
mod win;

use crate::config::Config;
use crate::game_keys::Input;
use crate::quick::words::{self, Lang};
use crate::quick::{Action, Done, Refused, catalog};
use crate::state::{AppState, lock};
use crate::web::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc, parse_checked};
use axum::extract::{Path, Query, State};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use candela_core::heard::HeardKey;
use candela_osd::Hotkey;
use heard::Reach;
use keyboards::Keyboards;
use registered::{Keys, Registered};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::pin::pin;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::watch;

/// Whether this system has global hotkeys.
pub const SUPPORTED: bool = cfg!(windows);
/// The on-screen display's key among the hotkeys (theirs are `k1`, `k2`, …).
const DISPLAY: &str = "osd";
/// More than anyone remembers.
const MAX_HOTKEYS: usize = 64;
/// How often a key another program has is tried again.
const AGAIN: Duration = Duration::from_secs(60);
/// How long a change waits for its keys to be registered, so the answer can say which
/// Windows refused.
const REGISTER_WAIT: Duration = Duration::from_secs(2);
/// The longest pause: a page that was closed while it waited for a key gives them back.
const MAX_PAUSE_S: u64 = 60;

/* ───────────────────────── In the settings ───────────────────────── */

/// A hotkey as the settings have it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bound {
    pub id: String,
    /// `Ctrl+Alt+L`; a numbered button with its device, `Button5@3344-0194`.
    pub key: String,
    /// What that device called itself when the hotkey was made: a page can name it while
    /// it is unplugged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    #[serde(rename = "do")]
    pub action: Action,
    /// Switched off it keeps its place on the page, but not its key.
    #[serde(default = "on", skip_serializing_if = "is_on")]
    pub on: bool,
}

fn on() -> bool {
    true
}

fn is_on(on: &bool) -> bool {
    *on
}

/// What a hotkey could do before format 5, in the order the page had them.
const BEFORE: [&str; 11] = [
    "lighting_toggle",
    "brightness_up",
    "brightness_down",
    "profile_next",
    "profile_previous",
    "cooling_quiet",
    "cooling_balanced",
    "cooling_performance",
    "cooling_cycle",
    "wavelink_rearm",
    "gpu_stock",
];

/// Format 4 to 5: from one key per action (`"lighting_toggle": "Ctrl+Alt+L"`) to a list.
pub fn migrate(mut file: Value) -> Value {
    // The Keybinds page's test versions wrote the list already, with another name for this.
    for h in file.get_mut("hotkeys").and_then(Value::as_array_mut).into_iter().flatten() {
        if h["do"]["action"] == "media_play" {
            h["do"]["action"] = json!("media_play_pause");
        }
    }
    let Some(Value::Object(keys)) = file.get("hotkeys").cloned() else {
        return file;
    };
    let place = |id: &str| BEFORE.iter().position(|b| *b == id).unwrap_or(BEFORE.len());
    let mut keys: Vec<(String, Value)> = keys.into_iter().filter(|(_, key)| key.as_str() != Some("")).collect();
    keys.sort_by_key(|(id, _)| place(id));
    let bound = |(n, (id, key)): (usize, (String, Value))| {
        let action = match id.as_str() {
            "cooling_quiet" | "cooling_balanced" | "cooling_performance" => {
                json!({ "action": "cooling", "preset": id.trim_start_matches("cooling_") })
            }
            _ => json!({ "action": id }),
        };
        json!({ "id": format!("k{}", n + 1), "key": key, "do": action })
    };
    file["hotkeys"] = keys.into_iter().enumerate().map(bound).collect();
    file
}

/// The hotkeys that switch to profile `from` switch to `to`.
pub fn rename_profile(hotkeys: &mut [Bound], from: &str, to: &str) {
    for h in hotkeys {
        rename_in(&mut h.action, from, to);
    }
}

fn rename_in(action: &mut Action, from: &str, to: &str) {
    if let Action::Profile { name } = action
        && name == from
    {
        *name = to.to_string();
    }
}

/// Profile `from` is now called `to` (`AppState::rename_profile`): so does what its
/// hotkeys did last say.
pub fn profile_renamed(state: &AppState, from: &str, to: &str) {
    for last in lock(&state.hotkeys.lasts).values_mut() {
        rename_in(&mut last.action, from, to);
        if let Ok(Done::Profile(name)) = &mut last.done
            && name == from
        {
            *name = to.to_string();
        }
    }
}

/// The id for a new hotkey: one above the highest.
fn next_id(hotkeys: &[Bound]) -> String {
    let highest = hotkeys.iter().filter_map(|h| h.id.strip_prefix('k')?.parse::<u32>().ok()).max();
    format!("k{}", highest.unwrap_or(0).saturating_add(1))
}

fn read_key(text: &str) -> Option<Hotkey> {
    Hotkey::parse(text).ok().flatten()
}

/// Who keeps a key from the others.
enum Holder<'a> {
    /// The on-screen display, also while it is off.
    Display,
    Hotkey(&'a Bound),
}

impl Holder<'_> {
    fn id(&self) -> &str {
        match self {
            Holder::Display => DISPLAY,
            Holder::Hotkey(h) => &h.id,
        }
    }

    fn action(&self) -> &Action {
        match self {
            Holder::Display => &Action::DisplayToggle,
            Holder::Hotkey(h) => &h.action,
        }
    }
}

/// Who has `key`, apart from `except`. A hotkey that is off, or whose profile is gone,
/// keeps it from nobody.
fn holder<'a>(cfg: &'a Config, key: &Hotkey, except: Option<&str>) -> Option<Holder<'a>> {
    let has = |text: &str| read_key(text).as_ref() == Some(key);
    if except != Some(DISPLAY) && has(&cfg.osd.hotkey) {
        return Some(Holder::Display);
    }
    let holds = |h: &&Bound| h.on && except != Some(h.id.as_str()) && has(&h.key) && h.action.possible(cfg);
    cfg.hotkeys.iter().find(holds).map(Holder::Hotkey)
}

/// Whether the on-screen display can have this key; the reason if not.
pub fn free_for_display(cfg: &Config, text: &str) -> Result<(), String> {
    let holder = read_key(text).and_then(|key| holder(cfg, &key, Some(DISPLAY)));
    holder.map_or(Ok(()), |h| Err(format!("hotkey: {text} is the hotkey for {}; choose another key", catalog::describe(cfg, h.action()))))
}

/* ───────────────────────── The keys asked for ───────────────────────── */

/// A key to register, and what for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Wanted {
    /// A hotkey's id, or [`DISPLAY`].
    id: String,
    key: Hotkey,
    action: Action,
}

/// Why a hotkey's key isn't asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Idle {
    Off,
    /// What it is for isn't in the settings any more.
    Gone,
    /// Another one before it has the key.
    SameKey,
    /// A file someone wrote by hand.
    Unreadable,
}

/// Every hotkey, the display's first, with its key or the reason it has none.
fn hotkeys(cfg: &Config) -> Vec<(String, Result<Wanted, Idle>)> {
    let mut given: Vec<Hotkey> = Vec::new();
    let mut one = |id: &str, key: &str, action: &Action, on: bool| {
        let key = read_key(key).ok_or(Idle::Unreadable)?;
        if !on {
            return Err(Idle::Off);
        }
        if !action.possible(cfg) {
            return Err(Idle::Gone);
        }
        if given.contains(&key) {
            return Err(Idle::SameKey);
        }
        given.push(key);
        Ok(Wanted { id: id.to_string(), key, action: action.clone() })
    };
    let mut out = Vec::new();
    if !cfg.osd.hotkey.trim().is_empty() {
        out.push((DISPLAY.to_string(), one(DISPLAY, &cfg.osd.hotkey, &Action::DisplayToggle, cfg.osd.enabled)));
    }
    out.extend(cfg.hotkeys.iter().map(|h| (h.id.clone(), one(&h.id, &h.key, &h.action, h.on))));
    out
}

/// What presses the keys of "Press a key" ([`send`]).
#[cfg(test)]
type Presser = Arc<send::tests::Fake>;
#[cfg(all(windows, not(test)))]
type Presser = win::WinTypist;
#[cfg(not(any(windows, test)))]
type Presser = send::Nobody;

/// The hotkeys' thread, what it is asked for and what became of it.
#[derive(Default)]
pub struct HotkeyService {
    #[cfg(windows)]
    running: Mutex<Option<win::Running>>,
    asked: Mutex<Asked>,
    status: Mutex<Status>,
    /// Told whenever `status` is new.
    settled: Condvar,
    /// What each hotkey did last, by its id.
    lasts: Mutex<BTreeMap<String, Last>>,
    /// The keys that only a keyboard itself tells of.
    heard: heard::Heard,
    /// The mouse's buttons.
    mouse: mouse::Mouse,
    typist: Presser,
    /// The keys "Press a key" holds down.
    holding: send::Holding,
    /// What tests plug in ([`devices::plugged_in`]).
    #[cfg(test)]
    plugged: Mutex<Vec<devices::tests::Plugged>>,
}

/// What the thread should do.
#[derive(Default)]
struct Asked {
    /// Goes up with every change.
    serial: u64,
    wanted: Vec<Wanted>,
    /// Every key is let go until then.
    paused: Option<Instant>,
}

/// What the thread did.
#[derive(Clone, Default)]
struct Status {
    /// The change ([`Asked::serial`]) this is from.
    serial: u64,
    /// The hotkeys that have their key.
    have: BTreeSet<String>,
    /// Those whose key another program has.
    refused: BTreeSet<String>,
    /// The thread that looks at the mouse's buttons runs.
    mouse: bool,
}

/// What a hotkey did last.
#[derive(Clone)]
struct Last {
    action: Action,
    at: SystemTime,
    done: Result<Done, Refused>,
}

impl HotkeyService {
    /// Changes what is asked for; the thread follows.
    fn ask(&self, change: impl FnOnce(&mut Asked) -> bool) {
        {
            let mut asked = lock(&self.asked);
            if !change(&mut asked) {
                return;
            }
            asked.serial += 1;
        }
        #[cfg(windows)]
        if let Some(running) = lock(&self.running).as_ref() {
            running.reload();
        }
        self.heard.look_again();
        self.mouse.look_again();
    }

    fn is_running(&self) -> bool {
        #[cfg(windows)]
        {
            lock(&self.running).is_some()
        }
        #[cfg(not(windows))]
        {
            false
        }
    }
}

/// The settings were saved: the keys follow, if they changed.
pub fn settings_changed(state: &AppState) {
    state.hotkeys.ask(|asked| {
        // Read while nobody else can ask, so the newest settings stay the last word.
        let wanted: Vec<Wanted> = hotkeys(&lock(&state.config)).into_iter().filter_map(|(_, h)| h.ok()).collect();
        let changed = asked.wanted != wanted;
        asked.wanted = wanted;
        changed
    });
}

/// Starts the thread, for as long as the service runs (Windows).
pub fn start(state: &Arc<AppState>) {
    // Microphones hold to talk left muted when the service last ended without putting
    // them back (a crash, the PC switched off).
    if let Ok(microphone) = crate::quick::microphone(state) {
        microphone.recover();
    }
    settings_changed(state);
    #[cfg(windows)]
    match win::start(state) {
        Ok(running) => *lock(&state.hotkeys.running) = Some(running),
        Err(e) => tracing::warn!("cannot start the hotkeys: {e}"),
    }
}

/// Lets go of the keys and of the microphone (the service is stopping).
pub fn stop(state: &AppState) {
    #[cfg(windows)]
    {
        let running = lock(&state.hotkeys.running).take();
        if let Some(running) = running {
            running.stop(state);
        }
    }
    state.microphone.put_back();
}

/// Waits until the keys asked for last are registered or refused. Blocking.
pub fn settle(state: &AppState) {
    if state.hotkeys.is_running() {
        let serial = lock(&state.hotkeys.asked).serial;
        let status = lock(&state.hotkeys.status);
        let _ = state.hotkeys.settled.wait_timeout_while(status, REGISTER_WAIT, |s| s.serial < serial);
    }
}

/// Brings the registered keys in line with what is asked for (on the hotkeys' thread).
/// Returns when to look again without being asked: once a pause is over, and in a minute
/// while another program has one of the keys.
#[cfg_attr(not(windows), allow(dead_code))]
fn reload(state: &AppState, registered: &mut Registered, keys: &mut dyn Keys) -> Option<Duration> {
    let (serial, wanted, paused) = {
        let asked = lock(&state.hotkeys.asked);
        // Windows' clock can read the same twice: a pause with nothing left is over.
        let paused = asked.paused.map(|until| until.saturating_duration_since(Instant::now())).filter(|left| !left.is_zero());
        (asked.serial, asked.wanted.clone(), paused)
    };
    // Windows has none of the keys that only a keyboard tells of, nor the mouse's buttons.
    let its_own: Vec<Wanted> = wanted.iter().filter(|w| w.key.heard().is_none() && !w.key.is_mouse()).cloned().collect();
    let refused = registered.sync(if paused.is_some() { &[] } else { &its_own }, keys);
    if !wanted.iter().any(|w| w.action == Action::MicrophoneTalk) {
        // Nobody could switch it on again with the key.
        state.microphone.put_back();
    }
    let again = paused.or((!refused.is_empty()).then_some(AGAIN));
    {
        let mut status = lock(&state.hotkeys.status);
        status.serial = serial;
        // The page goes on showing what works while it waits for a key.
        if paused.is_none() {
            for want in wanted.iter().filter(|w| refused.contains(&w.id) && !status.refused.contains(&w.id)) {
                tracing::info!("hotkeys: another program has {}, for {}", want.key, want.action.id());
            }
            status.have = registered.ids();
            status.refused = refused;
        }
    }
    state.hotkeys.settled.notify_all();
    again
}

/// Whether hold to talk has the microphone muted while no key for it can be pressed: each
/// of its hotkeys is on a device that is gone. It stays muted (opening it by itself, as
/// a stick loses contact, would be worse); the page offers to turn it on.
pub(crate) fn talk_without_key(state: &AppState, reach: &Reach) -> bool {
    let gone = |w: &Wanted| w.key.heard().is_some_and(|key| !reach.contains(&(w.key.on, key)));
    let talks: Vec<bool> = lock(&state.hotkeys.asked).wanted.iter().filter(|w| w.action == Action::MicrophoneTalk).map(gone).collect();
    !talks.is_empty() && talks.iter().all(|g| *g) && state.microphone.muted_by_hold()
}

/* ───────────────────────── API ───────────────────────── */

/// How a hotkey is doing, for the page. `reach`: the keys that a device would tell of now
/// ([`heard::within_reach`]).
fn standing(hotkey: &Result<Wanted, Idle>, status: &Status, reach: &Reach) -> &'static str {
    match hotkey {
        Err(Idle::Off) => "off",
        Err(Idle::Gone) => "gone",
        Err(Idle::SameKey) => "same_key",
        Err(Idle::Unreadable) => "unreadable",
        Ok(_) if !SUPPORTED => "unsupported",
        Ok(want) => of_key(want, status, reach),
    }
}

/// The same for one that asks for its key, where there are hotkeys.
fn of_key(want: &Wanted, status: &Status, reach: &Reach) -> &'static str {
    match want.key.heard() {
        Some(key) if reach.contains(&(want.key.on, key)) => "works",
        Some(_) if want.key.on.is_some() => "no_device",
        Some(_) => "no_keyboard",
        None if want.key.is_mouse() => if status.mouse { "works" } else { "starting" },
        None if status.have.contains(&want.id) => "works",
        None if status.refused.contains(&want.id) => "taken",
        None => "starting",
    }
}

/// The on-screen display's key as its page shows it.
pub struct DisplayKey {
    /// While it works.
    pub registered: Option<String>,
    /// What stands on it, where its name doesn't say ("Ö" for `Oem3`).
    pub sign: Option<String>,
    pub error: Option<String>,
}

pub fn display_key(state: &AppState) -> DisplayKey {
    let status = lock(&state.hotkeys.status).clone();
    let (hotkey, set) = {
        let cfg = lock(&state.config);
        (hotkeys(&cfg).into_iter().find(|(id, _)| id == DISPLAY), read_key(&cfg.osd.hotkey))
    };
    let key = hotkey.and_then(|(_, h)| h.ok()).map(|w| w.key);
    let heard = key.and_then(|key| Some((key.on, key.heard()?))).map(|key| heard::within_reach(state).contains(&key));
    let error = |key: &Hotkey| match heard {
        Some(false) if SUPPORTED && key.on.is_some() => Some(format!("the device with {key} isn't plugged in, or can't be read")),
        Some(false) if SUPPORTED => Some(format!("no keyboard with {key} runs now: Candela hears that key only while it lights the keyboard")),
        _ => status.refused.contains(DISPLAY).then(|| format!("{key} is in use by another program; choose another key")),
    };
    // A button of the mouse works while Candela looks at the buttons.
    let works = |key: &Hotkey| if key.is_mouse() { status.mouse } else { heard.unwrap_or(status.have.contains(DISPLAY)) };
    DisplayKey {
        sign: set.and_then(|key| keyboards::sign(&key, &*keyboards::of_this_pc())),
        error: key.as_ref().and_then(error),
        registered: key.filter(works).map(|key| key.to_string()),
    }
}

/// What goes with an action, for the page: a key to press with what stands on it, where its
/// name doesn't say ("Ctrl+Ö" for `Ctrl+Oem3`).
fn what(cfg: &Config, action: &Action, keyboards: &dyn Keyboards) -> Option<String> {
    let sign = match action {
        Action::KeyPress { keys } => read_key(keys).and_then(|key| keyboards::sign(&key, keyboards)).map(|sign| (keys, sign)),
        _ => None,
    };
    let Some((keys, sign)) = sign else { return catalog::what(cfg, action) };
    Some(keys.rsplit_once('+').map_or_else(|| sign.clone(), |(held, _)| format!("{held}+{sign}")))
}

/// `{"supported", "note", "hotkeys": [...], "display": {...}}`.
fn view(state: &AppState, lang: Lang, keyboards: &dyn Keyboards) -> Value {
    let (status, lasts) = (lock(&state.hotkeys.status).clone(), lock(&state.hotkeys.lasts).clone());
    let reach = heard::within_reach(state);
    let talk_muted = talk_without_key(state, &reach);
    let cfg = lock(&state.config);
    let all = hotkeys(&cfg);
    let state_of = |id: &str| all.iter().find(|(i, _)| i == id).map(|(_, h)| standing(h, &status, &reach));
    let sign = |key: &str| keyboards::sign(&read_key(key)?, keyboards);
    let one = |h: &Bound| {
        let last = lasts.get(&h.id).filter(|l| l.action == h.action).map(|l| {
            let text = match &l.done {
                Ok(done) => words::done(lang, done),
                Err(why) => words::refused(lang, why),
            };
            let at = l.at.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
            json!({ "at": at, "ok": l.done.is_ok(), "text": text })
        });
        json!({
            "id": h.id,
            "key": h.key,
            "sign": sign(&h.key),
            "device": h.device,
            "do": h.action,
            "name": catalog::describe(&cfg, &h.action),
            "what": what(&cfg, &h.action, keyboards),
            "on": h.on,
            "state": state_of(&h.id),
            "types": read_key(&h.key).map(|key| keyboards::types(&key, keyboards)).unwrap_or_default(),
            "last": last,
        })
    };
    let display = &cfg.osd.hotkey;
    json!({
        "supported": SUPPORTED,
        "note": cfg.hotkey_note,
        "talk_muted": talk_muted,
        // Windows: whether the service has administrator rights (without them, Windows
        // hides keys held over a window that has them); null elsewhere.
        "admin": crate::winctl::is_admin(),
        "hotkeys": cfg.hotkeys.iter().map(one).collect::<Vec<_>>(),
        "display": { "key": display, "sign": sign(display), "on": cfg.osd.enabled, "state": state_of(DISPLAY) },
    })
}

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/hotkeys", get(get_hotkeys).post(add_hotkey).patch(patch_settings))
        .route("/api/hotkeys/{id}", patch(change_hotkey).delete(remove_hotkey))
        .route("/api/hotkeys/check", post(check_key))
        .route("/api/hotkeys/pause", post(pause))
        .route("/api/hotkeys/heard", post(wait_for_key))
        .route("/api/hotkeys/pressed", post(look_at_keys))
}

#[derive(Deserialize)]
struct InWords {
    /// The language of what each hotkey did last (`de`).
    #[serde(default)]
    language: String,
}

/// The answer to every request that changes something: the list, once its keys are
/// registered or refused.
async fn answer(s: Arc<AppState>, words: InWords) -> ApiResult {
    let view = blocking(move || {
        settle(&s);
        view(&s, Lang::of(&words.language), &*keyboards::of_this_pc())
    })
    .await?;
    Ok(Json(view))
}

/// `GET /api/hotkeys`, with `?language=de` what each did last in that language.
async fn get_hotkeys(State(s): St, Query(words): Query<InWords>) -> ApiResult {
    answer(s, words).await
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SettingsPatch {
    note: bool,
}

/// `PATCH /api/hotkeys` with `{"note": false}`: whether what a hotkey did shows on the
/// screen for a moment.
async fn patch_settings(State(s): St, peer: Option<Peer>, Query(words): Query<InWords>, ApiJson(body): ApiJson<Value>) -> ApiResult {
    from_this_pc(peer)?;
    let change: SettingsPatch = parse_checked(body)?;
    lock(&s.config).hotkey_note = change.note;
    s.save_config();
    answer(s, words).await
}

/// A hotkey as the page sends it; a change leaves out what stays.
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Sent {
    key: Option<String>,
    #[serde(rename = "do")]
    action: Option<Action>,
    on: Option<bool>,
    /// The key is taken from the hotkey that has it now, which goes; from the on-screen
    /// display, which is left without one.
    #[serde(default)]
    replace: bool,
}

/// What the device of a numbered button calls itself; `had`: the hotkey as it was, whose
/// device may not be there now.
fn device_of(state: &AppState, key: &str, had: Option<&Bound>) -> Option<String> {
    let tag = read_key(key)?.on?;
    let before = || had.filter(|h| read_key(&h.key).and_then(|k| k.on) == Some(tag))?.device.clone();
    devices::name_of(state, tag).or_else(before)
}

/// Puts `new` into the list, in place of the one with its id if there is one.
fn put(cfg: &mut Config, mut new: Bound, replace: bool) -> Result<(), ApiError> {
    let at = cfg.hotkeys.iter().position(|h| h.id == new.id);
    if at.is_none() && cfg.hotkeys.len() >= MAX_HOTKEYS {
        return Err(ApiError::bad(format!("at most {MAX_HOTKEYS} hotkeys")));
    }
    let key = Hotkey::parse(&new.key).map_err(ApiError::bad)?.ok_or_else(|| ApiError::bad("key: which key?"))?;
    new.key = key.to_string();
    let had_it = at.is_some_and(|i| cfg.hotkeys[i].key == new.key);
    if let Some(problem) = key.problem_when_new().filter(|_| !had_it) {
        return Err(ApiError::bad(key.refused(problem)));
    }
    if new.action == Action::MicrophoneTalk && key.heard().is_some_and(HeardKey::is_turn) {
        return Err(ApiError::bad(format!("{key}: a dial can't be held down while it turns, and hold to talk needs a key that can")));
    }
    new.action.check().map_err(Refused::api)?;
    if let Action::KeyPress { keys } = &mut new.action {
        // As it is written from now on, whoever wrote it.
        let pressed = send::readable(keys).map_err(ApiError::bad)?;
        if pressed == key {
            return Err(ApiError::bad(format!("{key} can't press itself")));
        }
        *keys = pressed.to_string();
    }
    if new.on {
        if !new.action.possible(cfg) {
            return Err(ApiError::not_found(catalog::gone(cfg, &new.action)));
        }
        if let Some(holder) = holder(cfg, &key, Some(&new.id)) {
            if !replace {
                return Err(ApiError::busy(format!("{key} is already the key for {}", catalog::describe(cfg, holder.action()))));
            }
            let loses = holder.id().to_string();
            if loses == DISPLAY {
                cfg.osd.hotkey.clear();
            }
            cfg.hotkeys.retain(|h| h.id != loses);
        }
    }
    match cfg.hotkeys.iter_mut().find(|h| h.id == new.id) {
        Some(old) => *old = new,
        None => cfg.hotkeys.push(new),
    }
    Ok(())
}

/// `POST /api/hotkeys` with `{"key": "Ctrl+Alt+G", "do": {"action": "profile", "name":
/// "Gaming"}}`: a new hotkey.
async fn add_hotkey(State(s): St, peer: Option<Peer>, Query(words): Query<InWords>, ApiJson(body): ApiJson<Value>) -> ApiResult {
    from_this_pc(peer)?;
    let sent: Sent = parse_checked(body)?;
    let action = sent.action.ok_or_else(|| ApiError::bad("do: what should the key do?"))?;
    let key = sent.key.unwrap_or_default();
    // Before the settings are locked: it asks which devices there are.
    let device = device_of(&s, &key, None);
    {
        let mut cfg = lock(&s.config);
        let new = Bound { id: next_id(&cfg.hotkeys), key, device, action, on: sent.on.unwrap_or(true) };
        put(&mut cfg, new, sent.replace)?;
    }
    s.save_config();
    answer(s, words).await
}

fn no_hotkey(id: &str) -> ApiError {
    ApiError::not_found(format!("no hotkey {id}"))
}

/// `PATCH /api/hotkeys/{id}`: another key, another action, on or off.
async fn change_hotkey(
    State(s): St,
    peer: Option<Peer>,
    Path(id): Path<String>,
    Query(words): Query<InWords>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult {
    from_this_pc(peer)?;
    let sent: Sent = parse_checked(body)?;
    let had = lock(&s.config).hotkeys.iter().find(|h| h.id == id).cloned().ok_or_else(|| no_hotkey(&id))?;
    let device = device_of(&s, sent.key.as_deref().unwrap_or(&had.key), Some(&had));
    {
        let mut cfg = lock(&s.config);
        let mut hotkey = cfg.hotkeys.iter().find(|h| h.id == id).cloned().ok_or_else(|| no_hotkey(&id))?;
        hotkey.key = sent.key.unwrap_or(hotkey.key);
        hotkey.device = device;
        hotkey.action = sent.action.unwrap_or(hotkey.action);
        hotkey.on = sent.on.unwrap_or(hotkey.on);
        put(&mut cfg, hotkey, sent.replace)?;
    }
    s.save_config();
    answer(s, words).await
}

/// `DELETE /api/hotkeys/{id}`.
async fn remove_hotkey(State(s): St, peer: Option<Peer>, Path(id): Path<String>, Query(words): Query<InWords>) -> ApiResult {
    from_this_pc(peer)?;
    {
        let mut cfg = lock(&s.config);
        let before = cfg.hotkeys.len();
        cfg.hotkeys.retain(|h| h.id != id);
        if cfg.hotkeys.len() == before {
            return Err(no_hotkey(&id));
        }
    }
    s.save_config();
    answer(s, words).await
}

/// The key at each place on a keyboard (`KeyboardEvent.code`) with the layout in use, for
/// a drawn one: `key`, as hotkeys name it, and `sign`, what stands on it where that name
/// doesn't say. Places without a key that can be a hotkey aren't in it.
pub fn keys_by_place() -> Value {
    let keyboards = keyboards::of_this_pc();
    let at = |code: &str| {
        let vk = keyboards::key_of(code, &*keyboards)?;
        let key = Hotkey { vk, ..Hotkey::NONE };
        let mut v = json!({ "key": key.to_string() });
        if let Some(sign) = keyboards::sign(&key, &*keyboards) {
            v["sign"] = json!(sign);
        }
        Some((code.to_string(), v))
    };
    Value::Object(candela_core::keys::places().filter_map(at).collect())
}

/// The layout in use for a game's file that names the letter on a key (Elite
/// Dangerous): its language, and the sign each character key types, by its place.
#[cfg(windows)]
pub(crate) fn letters_in_use() -> (Option<String>, Vec<(char, &'static str)>) {
    let keyboards = keyboards::of_this_pc();
    let typed = candela_kbd::places::PLACES
        .iter()
        .filter_map(|p| {
            let vk = keyboards.key_at(p.scan)?;
            let sign = match vk {
                0x30..=0x39 | 0x41..=0x5A => char::from(u8::try_from(vk).ok()?).to_ascii_lowercase(),
                _ => keyboards.label(vk)?.chars().next()?.to_lowercase().next()?,
            };
            Some((sign, p.code))
        })
        .collect();
    let language = win::language_in_use();
    ((!language.is_empty()).then_some(language), typed)
}

/// A key to look at: as a browser saw it pressed (`code`, a place on the keyboard), or
/// written out.
#[derive(Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Pressed {
    code: Option<String>,
    ctrl: bool,
    alt: bool,
    shift: bool,
    win: bool,
    key: Option<String>,
    /// The hotkey it is for, which may have it already.
    except: Option<String>,
    /// It is a key for a hotkey to press ([`send`]), not one to have.
    press: bool,
}

/// What `POST /api/hotkeys/check` answers.
fn checked(state: &AppState, pressed: &Pressed, keyboards: &dyn Keyboards) -> Result<Value, ApiError> {
    let key = match (&pressed.code, &pressed.key) {
        (Some(code), None) => {
            let to_press = || candela_osd::hotkey::code_to_press(code).filter(|_| pressed.press);
            let Some(vk) = keyboards::key_of(code, keyboards).or_else(to_press) else {
                return Ok(json!({ "key": null, "problem": "unknown" }));
            };
            Hotkey { ctrl: pressed.ctrl, alt: pressed.alt, shift: pressed.shift, win: pressed.win, vk, on: None }
        }
        (None, Some(text)) => if pressed.press { Hotkey::read_to_press(text) } else { Hotkey::read(text) }.map_err(ApiError::bad)?.ok_or_else(|| ApiError::bad("key: which key?"))?,
        _ => return Err(ApiError::bad("a key as \"code\" or as \"key\"")),
    };
    if pressed.press {
        let cfg = lock(&state.config);
        let problem = if send::readable(&key.to_string()).is_err() {
            Some("unpressable")
        } else {
            // One of Candela's own is never pressed.
            holder(&cfg, &key, None).map(|_| "own")
        };
        return Ok(json!({ "key": key.to_string(), "sign": keyboards::sign(&key, keyboards), "problem": problem }));
    }
    let problem = key.problem_when_new();
    // Whether a device tells of it now, for a key that only one can.
    let heard = key.heard().map(|k| heard::within_reach(state).contains(&(key.on, k)));
    // Windows says no to a key of Candela's own, too; and it has no hotkeys on the mouse.
    let own = heard.is_some() || key.is_mouse() || lock(&state.hotkeys.asked).wanted.iter().any(|w| w.key == key);
    // What the key or the button does in the games here whose keys were read (before the
    // settings are locked).
    let held = [key.ctrl, key.alt, key.shift, key.win];
    let games = match mouse::in_games(key.vk) {
        Some(button) => crate::game_keys::doing(state, Input::Mouse(button), held),
        None => {
            let place = pressed.code.clone().or_else(|| candela_core::keys::places().find(|p| keyboards::key_of(p, keyboards) == Some(key.vk)).map(str::to_string));
            place.map(|p| crate::game_keys::doing(state, Input::Key(&p), held)).unwrap_or_default()
        }
    };
    let cfg = lock(&state.config);
    // A number pad's digit whose key with Num Lock off is another hotkey's: it works with
    // Num Lock on only.
    let twin = key.numpad_twin().and_then(|t| holder(&cfg, &t, pressed.except.as_deref()).map(|h| (t, catalog::describe(&cfg, h.action()))));
    let holder = holder(&cfg, &key, pressed.except.as_deref());
    let mut answer = json!({
        "key": key.to_string(),
        "sign": keyboards::sign(&key, keyboards),
        "problem": problem,
        "used_by": holder.map(|h| {
            json!({ "id": h.id(), "do": h.action(), "name": catalog::describe(&cfg, h.action()), "what": what(&cfg, h.action(), keyboards) })
        }),
        "types": keyboards::types(&key, keyboards),
        "common": key.is_common(),
        "taken": problem.is_none() && !own && !keyboards.is_free(&key),
        "heard": heard,
        "device": key.on.and_then(|tag| devices::name_of(state, tag)),
        // The program in front gets a click of the mouse too, and a game a stick's button.
        "shared": key.is_mouse() || key.on.is_some_and(devices::shared),
    });
    if !games.is_empty() {
        answer["games"] = json!(games);
    }
    if let Some((twin, name)) = twin {
        answer["num_lock"] = json!({ "key": twin.to_string(), "name": name });
    }
    Ok(answer)
}

/// `POST /api/hotkeys/check`: which key was pressed, and whether it can be a hotkey.
async fn check_key(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<Value>) -> ApiResult {
    from_this_pc(peer)?;
    let pressed: Pressed = parse_checked(body)?;
    blocking(move || checked(&s, &pressed, &*keyboards::of_this_pc())).await?.map(Json)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pause {
    seconds: u64,
}

/// `POST /api/hotkeys/pause` with `{"seconds": 20}`: every key is let go for that long,
/// so that the page can be told one that is a hotkey already; 0 ends it.
async fn pause(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<Value>) -> ApiResult {
    from_this_pc(peer)?;
    let seconds = parse_checked::<Pause>(body)?.seconds.min(MAX_PAUSE_S);
    s.hotkeys.ask(|asked| {
        let before = asked.paused.is_some_and(|until| until > Instant::now());
        asked.paused = (seconds > 0).then(|| Instant::now() + Duration::from_secs(seconds));
        before || asked.paused.is_some()
    });
    blocking(move || settle(&s)).await?;
    Ok(Json(json!({ "seconds": seconds })))
}

/// Waits for `told` to change, at most `seconds`; whether it did. The service's end ends
/// the wait too.
async fn waits_for<T>(s: &AppState, told: &mut watch::Receiver<T>, seconds: u64) -> bool {
    // Asked for before it is looked whether the service stops, so that it can't be missed.
    let mut stops = pin!(s.shutdown_notify.notified());
    stops.as_mut().enable();
    !s.shutdown.load(Ordering::SeqCst)
        && tokio::select! {
            changed = tokio::time::timeout(Duration::from_secs(seconds), told.changed()) => matches!(changed, Ok(Ok(()))),
            () = stops => false,
        }
}

/// `POST /api/hotkeys/heard` with `{"seconds": 20}`: waits that long for one of the keys
/// that only the device itself tells of, as no browser sees those. `{"key": "Ctrl+G1"}`, or
/// `null` when there was none. Meanwhile such a key does nothing else.
async fn wait_for_key(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<Value>) -> ApiResult {
    from_this_pc(peer)?;
    let seconds = parse_checked::<Pause>(body)?.seconds.min(MAX_PAUSE_S);
    let mut told = s.hotkeys.heard.page_waits();
    let pressed = waits_for(&s, &mut told, seconds).await;
    let key = pressed.then(|| *told.borrow()).flatten();
    Ok(Json(json!({ "key": key.map(|key| key.to_string()) })))
}

/// What a page that shows the buttons asks.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Looks {
    seconds: u64,
    /// The `count` of the last answer; without one, whatever comes next.
    #[serde(default)]
    after: Option<u64>,
}

/// `POST /api/hotkeys/pressed` with `{"seconds": 20, "after": 41}`: waits that long for one
/// of those keys to be pressed or let go, for a page that shows it; what it is for happens
/// all the same. `{"count", "last", "down"}`: the number to ask with next, the key pressed
/// last and all that are down.
async fn look_at_keys(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<Value>) -> ApiResult {
    from_this_pc(peer)?;
    let asked: Looks = parse_checked(body)?;
    let seconds = asked.seconds.min(MAX_PAUSE_S);
    let mut shown = s.hotkeys.heard.page_looks(Duration::from_secs(seconds));
    let missed = asked.after.is_some_and(|after| shown.borrow_and_update().count != after);
    if !missed {
        waits_for(&s, &mut shown, seconds).await;
    }
    s.hotkeys.heard.page_looked();
    let now = shown.borrow().clone();
    let name = |key: &Hotkey| key.to_string();
    Ok(Json(json!({ "count": now.count, "last": now.last.as_ref().map(name), "down": now.down.iter().map(name).collect::<Vec<_>>() })))
}

#[cfg(test)]
mod tests;
