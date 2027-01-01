//! Programs' sound on the Audio page's Mixer: each program's output, volume and
//! ChatMix tag; ChatMix; and game profiles (built in `candela_audio::apps`).
//!
//! - **Per-app output.** The user chooses the output a program plays on; the
//!   choice is kept by program file (`audio_apps.programs`) and Candela sets it
//!   again whenever the program plays and plays elsewhere (Windows keeps a
//!   program's choice per process, and forgets it in some updates; EarTrumpet,
//!   whose way this is, doesn't set it again). Windows: the per-app output of
//!   Settings › Sound › Volume mixer. Linux: the program's streams moved to that
//!   sink (PulseAudio or PipeWire, through `pactl`). An output that isn't
//!   connected waits until it is.
//! - **Per-app volume and mute**: set now (Windows and PulseAudio keep them for
//!   the program's next run themselves); not kept by Candela.
//! - **ChatMix** ([`chatmix`]): programs tagged Game or Chat (kept by program
//!   file); one value −100 (all game) .. +100 (all chat) turns the other group
//!   down. Every level it changes is journaled and put back when ChatMix is
//!   turned off, the service stops or after a crash. A headset's own ChatMix
//!   dial drives the value when `dial` is on and a headset Candela runs reports
//!   one (from the dial's first move; the slider wins until it moves again).
//!   Programs in an audio mix's channel are left alone: their Windows level is
//!   the channel's monitor level.
//! - **Quieter music** ([`quiet`]): programs tagged Music fade down while someone
//!   talks in a program tagged Chat.
//! - **Game profiles** ([`profiles`]): while a program of the table is in front,
//!   its row's headphones and microphone effects presets (written to Candela's
//!   audio plugin without being saved), ChatMix value and default output apply;
//!   when none is, what was set before comes back (or "everything else").
//!
//! A thread (`audio-apps`) does the work once a second, and only while
//! something needs it: a program with an output chosen, ChatMix or quieter music
//! on, game profiles on, or something still to put back. Otherwise it waits
//! without looking at anything. It listens for talk ten times a second, and only
//! while a call and music play.
//!
//! Routes (see "Programs, ChatMix and game profiles" in docs/develop/api/audio-programs.md):
//!
//! - `GET /api/audio/apps` (this PC only): the outputs and inputs (each with
//!   the Candela device it belongs to, `audio_link.rs`) and the programs, running
//!   or remembered.
//! - `PATCH /api/audio/apps/{exe}` (this PC only): `"output"`, `"tag"`,
//!   `"volume"`, `"muted"`.
//! - `GET /api/audio/apps/{exe}/icon` (this PC only): the program's own icon
//!   ([`icons`]), where `"icon"` of `GET /api/audio/apps` names it.
//! - `GET /api/audio/chatmix`, `PATCH /api/audio/chatmix` (both this PC only):
//!   `"enabled"`, `"value"`, `"dial"`, `"quiet_music"`.
//! - `GET /api/audio/game-profiles`, `PATCH /api/audio/game-profiles` (both this
//!   PC only): `"enabled"`, `"rows"`, `"everything_else"`.

pub mod chatmix;
pub mod icons;
pub mod profiles;
pub mod quiet;

use crate::state::{AppState, lock};
use crate::web::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc};
use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch};
use axum::{Json, Router};
use candela_audio::apps::{AppAudio, AppSound, AppsSnapshot};
use candela_audio::mixes::Volume;
use chatmix::{Dial, Journal, Step, Want};
use profiles::{GameProfilesConfig, Switcher};
use quiet::QuietMusic;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// The most programs remembered.
pub const MAX_PROGRAMS: usize = 256;
/// The longest name kept.
pub const MAX_NAME: usize = 64;
/// The longest device id taken (Windows' endpoint ids are about 55 characters,
/// PulseAudio's sink names about 80).
const MAX_ID: usize = 512;
/// The longest program file name taken (Windows' longest file name).
const MAX_EXE: usize = 260;
/// How often the thread looks while it is needed.
const TICK: Duration = Duration::from_secs(1);
/// The programs are listed at most this often by the thread.
const LOOK_EVERY: Duration = Duration::from_secs(2);
/// After a setting changed they are listed at once, at most this often.
const LOOK_SOON: Duration = Duration::from_millis(250);
/// The shortest wait between two rounds of the thread.
const SHORTEST: Duration = Duration::from_millis(5);
/// A list this fresh answers the routes.
const FRESH: Duration = Duration::from_millis(800);
/// A program whose output couldn't be set is tried again after this long.
const RETRY: Duration = Duration::from_secs(30);
/// The most problems kept for the status.
const MAX_PROBLEMS: usize = 8;

/// A program's group under ChatMix.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tag {
    Game,
    Chat,
    Music,
}

impl Tag {
    fn parse(v: &Value) -> Result<Option<Tag>, ApiError> {
        if v.is_null() {
            return Ok(None);
        }
        serde_json::from_value(v.clone()).map(Some).map_err(|_| ApiError::bad(r#"tag must be "game", "chat", "music" or null"#))
    }
}

/// What Candela keeps for one program.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProgramPrefs {
    /// The output it plays on, by id; `None`: the default output.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    /// That output's name when it was chosen, to show it by while it isn't
    /// connected.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub output_name: String,
    /// Its group under ChatMix.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tag: Option<Tag>,
}

impl ProgramPrefs {
    fn is_empty(&self) -> bool {
        self.output.is_none() && self.tag.is_none()
    }
}

fn d_true() -> bool {
    true
}

/// ChatMix's settings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChatMixConfig {
    pub enabled: bool,
    /// −100 (all game) .. +100 (all chat).
    pub value: i32,
    /// A headset's own ChatMix dial (of a headset Candela runs) moves the value.
    #[serde(default = "d_true")]
    pub dial: bool,
    /// Quieter music while someone talks (with ChatMix off too).
    #[serde(skip_serializing_if = "QuietMusic::is_default")]
    pub quiet_music: QuietMusic,
}

impl Default for ChatMixConfig {
    fn default() -> Self {
        Self { enabled: false, value: 0, dial: true, quiet_music: QuietMusic::default() }
    }
}

/// The settings (`audio_apps` in the configuration).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioAppsConfig {
    /// By program file, lower case.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub programs: BTreeMap<String, ProgramPrefs>,
    pub chatmix: ChatMixConfig,
    #[serde(skip_serializing_if = "GameProfilesConfig::is_empty")]
    pub game_profiles: GameProfilesConfig,
}

impl AudioAppsConfig {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// A program's file name: some text without path separators or control
/// characters.
pub fn valid_exe(exe: &str) -> bool {
    let t = exe.trim();
    !t.is_empty() && t.len() <= MAX_EXE && !t.contains(['/', '\\']) && !t.chars().any(char::is_control)
}

/// A device's id as the sound system lists it.
pub fn valid_id(id: &str) -> bool {
    !id.trim().is_empty() && id.len() <= MAX_ID && !id.chars().any(char::is_control)
}

/// What a game profile changed, to put back.
#[derive(Debug, Default)]
struct Before {
    /// The default output before a row set one.
    default_output: Option<String>,
    /// The default output a row set.
    set_output: Option<String>,
    /// The row's output wasn't listed when it switched in: it is set once it comes,
    /// while the default output is still this one (nobody changed it meanwhile).
    output_awaited: Option<Option<String>>,
    /// Devices whose effects a row's preset stands in for: (output, id).
    overlays: Vec<(bool, String)>,
}

/// A program whose output Candela set, for which processes or streams.
struct OutputSet {
    handles: Vec<u32>,
    failed: Option<Instant>,
}

#[derive(Default)]
struct Inner {
    /// The last list, and when.
    look: Option<(Instant, Result<AppsSnapshot, String>)>,
    /// The last list of programs recording, and when.
    recordings: Option<(Instant, Result<Vec<candela_audio::apps::Recording>, String>)>,
    journal: Journal,
    outputs: BTreeMap<String, OutputSet>,
    /// The ChatMix value moved by the dial, until the slider moves it again.
    from_dial: Option<i32>,
    /// The dial as last seen, and when it moved.
    dial: Option<Dial>,
    /// The music under quieter music.
    quiet: quiet::Now,
    switcher: Switcher,
    before: Option<Before>,
    /// The ChatMix value a game profile sets while it applies.
    profile_chatmix: Option<i32>,
    /// The program in front, as last seen, and how it is known (`foreground`,
    /// `running`).
    in_front: Option<String>,
    how: &'static str,
    problems: Vec<String>,
    /// Set by [`AudioApps::stop`].
    stopped: bool,
}

impl Inner {
    fn problem(&mut self, what: String) {
        if self.problems.last() != Some(&what) {
            tracing::warn!("audio apps: {what}");
            self.problems.push(what);
            if self.problems.len() > MAX_PROBLEMS {
                self.problems.remove(0);
            }
        }
    }
}

/// The service's part: the backend, the state and the thread's wake-up.
pub struct AudioApps {
    backend: Mutex<Box<dyn AppAudio>>,
    /// Whether the backend can tell how loud programs play (quieter music).
    can_hold: bool,
    inner: Mutex<Inner>,
    wake: Condvar,
    /// A setting changed since the thread last looked.
    changed: AtomicBool,
    /// The programs' own icons found.
    pub icons: icons::Icons,
}

impl AudioApps {
    /// The demo's programs where the sound devices are made up (`demo`), this
    /// system's otherwise; ChatMix's journal in `journal` (`None`: in memory).
    pub fn new(demo: bool, journal: Option<std::path::PathBuf>) -> AudioApps {
        let source = if demo { candela_audio::DeviceSource::Demo } else { candela_audio::DeviceSource::Native };
        let backend = candela_audio::apps::open(source);
        AudioApps {
            can_hold: backend.can_hold(),
            backend: Mutex::new(backend),
            inner: Mutex::new(Inner {
                journal: journal.map_or_else(Journal::in_memory, Journal::open),
                how: if cfg!(windows) { "foreground" } else { "running" },
                ..Inner::default()
            }),
            wake: Condvar::new(),
            changed: AtomicBool::new(false),
            icons: icons::Icons::default(),
        }
    }

    /// Whether programs' icons are read from their files: Windows' own
    /// programs, not the demo's.
    fn reads_icons(&self) -> bool {
        lock(&self.backend).backend() == "windows"
    }

    /// Wakes the thread: a setting changed.
    pub fn poke(&self) {
        self.changed.store(true, Ordering::Relaxed);
        self.wake.notify_all();
    }

    /// The programs now: the thread's list when fresh enough, else a new one.
    /// Blocking.
    fn look(&self, fresh: Duration) -> Result<AppsSnapshot, String> {
        if let Some((at, look)) = &lock(&self.inner).look
            && at.elapsed() < fresh
        {
            return look.clone();
        }
        let look = lock(&self.backend).snapshot();
        lock(&self.inner).look = Some((Instant::now(), look.clone()));
        look
    }

    /// The programs recording now, by input (`GET /api/micfx/listeners`): a
    /// list fresher than [`FRESH`] answers. Blocking.
    pub fn recordings(&self) -> Result<Vec<candela_audio::apps::Recording>, String> {
        if let Some((at, list)) = &lock(&self.inner).recordings
            && at.elapsed() < FRESH
        {
            return list.clone();
        }
        let list = lock(&self.backend).recordings();
        lock(&self.inner).recordings = Some((Instant::now(), list.clone()));
        list
    }

    /// The program files of the programs playing now (their sessions on the
    /// outputs). Blocking.
    pub fn playing(&self) -> Vec<String> {
        self.look(FRESH).map(|snap| snap.apps.into_iter().map(|a| a.exe).collect()).unwrap_or_default()
    }

    /// Program `app`'s own icon, read from its file on Windows (and kept for
    /// `GET /api/audio/apps/{exe}/icon`). Blocking.
    pub fn icon_of(&self, app: &AppSound) -> Option<icons::Icon> {
        self.icons.of(app, self.reads_icons())
    }

    /// The ChatMix value now and where it comes from.
    fn chatmix_value(&self, cfg: &ChatMixConfig) -> (i32, &'static str) {
        let inner = lock(&self.inner);
        match (inner.profile_chatmix, inner.from_dial) {
            (Some(v), _) => (v, "game_profile"),
            (None, Some(v)) => (v, "dial"),
            (None, None) => (cfg.value, "setting"),
        }
    }

    /// Puts back everything ChatMix and the game profiles changed: the service
    /// stops. Blocking.
    pub fn stop(&self, state: &AppState) {
        let mut backend = lock(&self.backend);
        let mut inner = lock(&self.inner);
        inner.stopped = true;
        if inner.switcher.reset() || inner.before.is_some() {
            profile_switch(state, &mut **backend, &mut inner, None);
        }
        if !inner.journal.entries.is_empty() {
            match backend.snapshot() {
                Ok(snap) => {
                    let steps = chatmix::put_back_all(&inner.journal, levels(&snap));
                    run_steps(&mut |exe, to| backend.set_volume(exe, to), &mut inner, steps);
                }
                Err(e) => inner.problem(format!("putting back the levels ChatMix changed: {e}")),
            }
        }
        drop(inner);
        drop(backend);
        self.wake.notify_all();
    }
}

/// The programs' levels, as listed.
fn levels(snap: &AppsSnapshot) -> impl Iterator<Item = (&str, Volume)> {
    snap.apps.iter().map(|a| (a.exe.as_str(), Volume { level: a.volume, muted: a.muted }))
}

/// Whether the thread has work: a choice to keep, ChatMix, quieter music or game
/// profiles on, or something to put back.
fn needed(cfg: &AudioAppsConfig, inner: &Inner) -> bool {
    cfg.chatmix.enabled
        || quiet_music_wanted(cfg)
        || cfg.game_profiles.enabled
        || cfg.programs.values().any(|p| p.output.is_some())
        || !inner.journal.entries.is_empty()
        || inner.journal.output.is_some()
        || inner.switcher.applied.is_some()
        || inner.before.is_some()
}

/// Whether quieter music is on and there are programs for it.
fn quiet_music_wanted(cfg: &AudioAppsConfig) -> bool {
    let tagged = |tag| cfg.programs.values().any(|p| p.tag == Some(tag));
    cfg.chatmix.quiet_music.enabled && tagged(Tag::Chat) && tagged(Tag::Music)
}

/// Starts the thread.
pub fn spawn(state: Arc<AppState>) {
    let spawned = std::thread::Builder::new().name("audio-apps".into()).spawn(move || run(&state));
    if let Err(e) = spawned {
        tracing::warn!("cannot start the audio apps thread: {e}");
    }
}

fn run(state: &AppState) {
    let me = &state.audio_apps;
    let mut guard = crate::supervise::Guard::new("the audio apps thread");
    let mut looked: Option<Instant> = None;
    let mut ticked: Option<Instant> = None;
    let mut listening = quiet::Watch::default();
    loop {
        let cfg = lock(&state.config).audio_apps.clone();
        let inner = lock(&me.inner);
        if inner.stopped || state.shutdown.load(Ordering::Relaxed) {
            return;
        }
        if !needed(&cfg, &inner) {
            // Nothing to do: wait to be told of a change.
            (looked, ticked, listening) = (None, None, quiet::Watch::default());
            drop(me.wake.wait(inner).unwrap_or_else(std::sync::PoisonError::into_inner));
            continue;
        }
        drop(inner);
        let round = guard.run(|| {
            // Changed since: looked at now rather than at the next turn.
            let since = looked.map_or(LOOK_SOON, |t| t.elapsed());
            let changed = me.changed.load(Ordering::Relaxed);
            if changed && since >= LOOK_SOON {
                me.changed.store(false, Ordering::Relaxed);
                (looked, ticked) = (None, None);
            }
            if ticked.is_none_or(|t| t.elapsed() >= TICK) {
                ticked = Some(Instant::now());
                tick(state, &mut looked, &mut listening);
            }
            let next = TICK.saturating_sub(ticked.map_or(TICK, |t| t.elapsed()));
            let soon = if me.changed.load(Ordering::Relaxed) { LOOK_SOON.saturating_sub(since) } else { next };
            listening.step(state).unwrap_or(next).min(next).min(soon)
        });
        let pause = round.unwrap_or_else(|failed| {
            listening = quiet::Watch::default();
            failed
        });
        let inner = lock(&me.inner);
        if inner.stopped {
            return;
        }
        drop(me.wake.wait_timeout(inner, pause.max(SHORTEST)).unwrap_or_else(std::sync::PoisonError::into_inner));
    }
}

/// The program in front, where Candela can tell (Windows): `Some(None)` for a
/// window it can't name (a program with higher rights, the secure desktop);
/// `None` where it can't tell at all.
fn in_front() -> Option<Option<String>> {
    if !cfg!(windows) {
        return None;
    }
    Some(candela_osd::foreground::foreground().map(|f| f.process).filter(|p| !p.is_empty()))
}

/// The programs in audio mixes' channels (their Windows level is the channel's
/// monitor level, which ChatMix leaves alone).
fn in_mixes(state: &AppState) -> Vec<String> {
    let cfg = lock(&state.config);
    if !crate::mixes::enabled(&cfg) {
        return Vec::new();
    }
    cfg.mixes
        .channels
        .iter()
        .filter_map(|c| match &c.source {
            candela_audio::mixes::Source::App { exe } => Some(exe.to_lowercase()),
            _ => None,
        })
        .collect()
}

/// One look: game profiles, programs' outputs, ChatMix, whether to listen for talk.
fn tick(state: &AppState, looked: &mut Option<Instant>, listening: &mut quiet::Watch) {
    let me = &state.audio_apps;
    let cfg = lock(&state.config).audio_apps.clone();
    let now = Instant::now();
    let mut backend = lock(&me.backend);

    // Game profiles first: their ChatMix value counts below.
    {
        let front = in_front();
        let mut inner = lock(&me.inner);
        let wanted = match &front {
            _ if !cfg.game_profiles.enabled => None,
            Some(Some(p)) => cfg.game_profiles.wanted(Some(p), &|_| false),
            // A window Candela can't name (a program with higher rights, the
            // secure desktop): no change.
            Some(None) => inner.switcher.applied.clone(),
            None => {
                let processes = &state.game_ctx.processes;
                cfg.game_profiles.wanted(None, &|p| processes.is_running(p))
            }
        };
        inner.in_front = front.flatten();
        if let Some(change) = inner.switcher.step(now, wanted) {
            profile_switch(state, &mut **backend, &mut inner, change);
        }
    }

    if looked.is_some_and(|t| t.elapsed() < LOOK_EVERY) {
        return;
    }
    *looked = Some(now);
    let snap = backend.snapshot();
    let mut inner = lock(&me.inner);
    inner.look = Some((Instant::now(), snap.clone()));
    let snap = match snap {
        Ok(s) => s,
        Err(e) => {
            inner.problem(format!("listing the programs: {e}"));
            return;
        }
    };

    output_after_crash(&snap, &mut **backend, &mut inner);
    awaited_output(state, &snap, &mut **backend, &mut inner);

    // Programs' outputs, set again where they play elsewhere.
    for app in &snap.apps {
        let Some(want) = cfg.programs.get(&app.exe).and_then(|p| output_now(p, &snap.outputs)) else {
            inner.outputs.remove(&app.exe);
            continue;
        };
        let want = want.as_str();
        if app.chosen.as_deref() == Some(want) {
            continue;
        }
        if let Some(set) = inner.outputs.get(&app.exe)
            && set.handles == app.handles
            && set.failed.is_some_and(|t| t.elapsed() < RETRY)
        {
            continue;
        }
        match backend.set_output(&app.exe, Some(want)) {
            Ok(()) => {
                tracing::info!("audio apps: {} plays on {want} again", app.exe);
                inner.outputs.insert(app.exe.clone(), OutputSet { handles: app.handles.clone(), failed: None });
            }
            Err(e) => {
                inner.problem(format!("{} can't be moved to its output: {e}", app.exe));
                inner.outputs.insert(app.exe.clone(), OutputSet { handles: app.handles.clone(), failed: Some(Instant::now()) });
            }
        }
    }

    // ChatMix: the dial, then the levels.
    if cfg.chatmix.enabled && cfg.chatmix.dial {
        let found = chatmix::dial(&state.fans.device_sensors());
        if let Some(d) = &found
            && inner.dial.as_ref().is_none_or(|was| was.value != d.value || was.device != d.device)
            && inner.dial.is_some()
        {
            inner.from_dial = Some(d.value);
        }
        inner.dial = found;
    }
    let mut wanted = BTreeMap::new();
    let skip = in_mixes(state);
    if cfg.chatmix.enabled {
        let value = match (inner.profile_chatmix, inner.from_dial) {
            (Some(v), _) | (None, Some(v)) => v,
            (None, None) => cfg.chatmix.value,
        };
        for (exe, prefs) in &cfg.programs {
            if prefs.tag.is_some() && !skip.contains(exe) {
                wanted.insert(exe.clone(), Want::at(chatmix::share(prefs.tag, value)));
            }
        }
    }
    listening.look(&cfg, &snap, &skip, &mut **backend, &mut inner);
    if let Some(want) = inner.quiet.want(cfg.chatmix.quiet_music) {
        wanted.extend(listening.music().iter().map(|exe| (exe.clone(), want)));
    }
    let steps = chatmix::plan(&inner.journal, levels(&snap), &wanted);
    if !steps.is_empty() {
        run_steps(&mut |exe, to| backend.set_volume(exe, to), &mut inner, steps);
        inner.look = None;
    }
}

/// Carries out ChatMix's steps: journal first, then the level (`set`).
fn run_steps(set: &mut dyn FnMut(&str, Volume) -> Result<(), String>, inner: &mut Inner, steps: Vec<Step>) {
    for step in steps {
        let done = match &step {
            Step::Turn { exe, entry } => inner
                .journal
                .record(exe, *entry)
                .and_then(|()| set(exe, entry.set))
                .map_err(|e| format!("ChatMix can't set {exe}'s level: {e}")),
            Step::PutBack { exe, to } => set(exe, *to)
                .map_err(|e| format!("ChatMix can't put {exe}'s level back: {e}"))
                .and_then(|()| inner.journal.forget(exe)),
            Step::Forget { exe } => inner.journal.forget(exe),
        };
        if let Err(e) = done {
            inner.problem(e);
        }
    }
}

/// A game profile's output that wasn't there when it switched in: once it is listed,
/// the profile switches in again, so it becomes the default and the headphones' preset
/// goes on it, unless the default output was changed to another one meanwhile.
fn awaited_output(state: &AppState, snap: &AppsSnapshot, backend: &mut dyn AppAudio, inner: &mut Inner) {
    let Some(was) = inner.before.as_ref().and_then(|b| b.output_awaited.clone()) else {
        return;
    };
    let row = {
        let cfg = lock(&state.config);
        inner.switcher.applied.as_deref().and_then(|k| cfg.audio_apps.game_profiles.row(k)).cloned()
    };
    let default_now = snap.default_output().map(|d| d.id.clone());
    let output = row.as_ref().and_then(|r| row_output(r, &snap.outputs));
    let Some(before) = inner.before.as_mut() else {
        return;
    };
    // Windows itself may have made it the default as it came.
    let by_hand = default_now != was && (output.is_none() || default_now != output);
    if row.is_none_or(|r| r.output.is_none()) || by_hand {
        before.output_awaited = None;
        return;
    }
    let Some(id) = output else {
        return;
    };
    tracing::info!("game profiles: {id} came");
    let applied = inner.switcher.applied.clone();
    profile_switch(state, backend, inner, applied);
}

/// Switches game profiles to row `to` (a program's key, `*`, or `None`: back to
/// what was set before).
fn profile_switch(state: &AppState, backend: &mut dyn AppAudio, inner: &mut Inner, to: Option<String>) {
    let row = {
        let cfg = lock(&state.config);
        to.as_deref().and_then(|k| cfg.audio_apps.game_profiles.row(k)).cloned()
    };
    tracing::info!(
        "game profiles: {}",
        match (&to, &row) {
            (Some(k), Some(r)) if k != profiles::EVERYTHING_ELSE => format!("{} is in front", r.program),
            (Some(_), Some(_)) => "everything else".to_string(),
            _ => "back to what was set before".to_string(),
        }
    );
    let snap = backend.snapshot().ok();
    let default_now = snap.as_ref().and_then(|s| s.default_output()).map(|d| d.id.clone());
    let Some(row) = row else {
        // Back to what was before.
        inner.profile_chatmix = None;
        if let Some(before) = inner.before.take() {
            if let (Some(set), Some(was)) = (&before.set_output, &before.default_output)
                && default_now.as_ref() == Some(set)
                && let Err(e) = backend.set_default_output(was)
            {
                inner.problem(format!("game profiles: the default output can't be put back: {e}"));
            }
            for (output, id) in &before.overlays {
                crate::micfx::put_back_settings(state, *output, id);
            }
        }
        journal_output(inner);
        return;
    };
    let before = inner.before.get_or_insert_with(|| Before { default_output: default_now.clone(), ..Before::default() });
    let mut problems = Vec::new();
    // The default output: found by its name under a new id, and set once it comes.
    let listed = snap.as_ref().map_or(&[][..], |s| s.outputs.as_slice());
    let output = row_output(&row, listed);
    before.output_awaited = (row.output.is_some() && output.is_none()).then(|| default_now.clone());
    match &output {
        Some(id) if default_now.as_ref() != Some(id) => match backend.set_default_output(id) {
            Ok(()) => before.set_output = Some(id.clone()),
            Err(e) => problems.push(format!("game profiles: {id} can't be made the default output: {e}")),
        },
        Some(_) => {}
        None if row.output.is_some() => {}
        None => {
            if let (Some(set), Some(was)) = (before.set_output.take(), &before.default_output)
                && default_now.as_ref() == Some(&set)
                && let Err(e) = backend.set_default_output(was)
            {
                problems.push(format!("game profiles: the default output can't be put back: {e}"));
            }
        }
    }
    // The effects presets: on the row's output (else the default) and the
    // default microphone. While the row's output isn't there, its preset waits
    // there for it, not on the speakers.
    let headphones = output.or_else(|| row.output.clone()).or(default_now);
    let microphone = snap.as_ref().and_then(|s| s.default_input()).map(|d| d.id.clone());
    let mut overlays = Vec::new();
    for (output, preset, id) in [(true, &row.headphones, headphones), (false, &row.microphone, microphone)] {
        if let (Some(p), Some(id)) = (preset, id)
            && crate::micfx::overlay(state, output, &id, p)
        {
            overlays.push((output, id));
        }
    }
    for old in std::mem::replace(&mut before.overlays, overlays.clone()) {
        if !overlays.contains(&old) {
            crate::micfx::put_back_settings(state, old.0, &old.1);
        }
    }
    inner.profile_chatmix = row.chatmix;
    for p in problems {
        inner.problem(p);
    }
    journal_output(inner);
}

/// Keeps the default output a game profile set in the journal, with the one before
/// it, so that a start after a crash puts it back ([`output_after_crash`]).
fn journal_output(inner: &mut Inner) {
    let set = inner.before.as_ref().and_then(|b| {
        Some(chatmix::OutputSet { was: b.default_output.clone()?, set: b.set_output.clone()? })
    });
    if let Err(e) = inner.journal.set_output(set) {
        inner.problem(format!("game profiles: {e}"));
    }
}

/// After a crash or a power cut: the default output a game profile set goes back to the
/// one before it, if it is still the default (nobody changed it since).
fn output_after_crash(snap: &AppsSnapshot, backend: &mut dyn AppAudio, inner: &mut Inner) {
    if inner.before.is_some() {
        return;
    }
    let Some(journaled) = inner.journal.output.clone() else {
        return;
    };
    if snap.default_output().is_some_and(|d| d.id == journaled.set) {
        match backend.set_default_output(&journaled.was) {
            Ok(()) => tracing::info!("game profiles: the default output is {} again, as before the game", journaled.was),
            Err(e) => inner.problem(format!("game profiles: the default output can't be put back: {e}")),
        }
    }
    if let Err(e) = inner.journal.set_output(None) {
        inner.problem(format!("game profiles: {e}"));
    }
}

/// The output a program's settings send it to, as listed now: by its id, or,
/// when Windows lists it under a new id (plugged into another port, its driver
/// reinstalled), by its name, if exactly one output has it. `None` while it
/// isn't listed.
fn output_now(prefs: &ProgramPrefs, outputs: &[candela_audio::AudioDevice]) -> Option<String> {
    output_by(prefs.output.as_deref()?, &prefs.output_name, outputs)
}

/// The output `id` (named `name`) as listed now: by its id, else by its name if
/// exactly one output has it.
fn output_by(id: &str, name: &str, outputs: &[candela_audio::AudioDevice]) -> Option<String> {
    if outputs.iter().any(|d| d.id == id) {
        return Some(id.to_string());
    }
    match outputs.iter().filter(|d| crate::micfx::same_name(&d.name, name)).collect::<Vec<_>>().as_slice() {
        [one] => Some(one.id.clone()),
        _ => None,
    }
}

/// A game profile's output as listed now ([`output_by`]); `None` while it isn't.
fn row_output(row: &profiles::GameProfile, outputs: &[candela_audio::AudioDevice]) -> Option<String> {
    output_by(row.output.as_deref()?, &row.output_name, outputs)
}

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/audio/apps", get(get_apps))
        .route("/api/audio/apps/{exe}", patch(patch_app))
        .route("/api/audio/apps/{exe}/icon", get(get_app_icon))
        .route("/api/audio/chatmix", get(get_chatmix).patch(patch_chatmix))
        .route("/api/audio/game-profiles", get(get_profiles).patch(patch_profiles))
}

/// One program as the routes show it: running (`app`) or only remembered.
fn program_view(
    exe: &str,
    app: Option<&AppSound>,
    prefs: Option<&ProgramPrefs>,
    snap: &AppsSnapshot,
    own: Option<Volume>,
    chatmix: Value,
    icon: Option<icons::Icon>,
) -> Value {
    let prefs = prefs.cloned().unwrap_or_default();
    // The chosen output as it is listed now, maybe under a new id; the saved one while
    // it isn't.
    let now = output_now(&prefs, &snap.outputs);
    let output = now.clone().or_else(|| prefs.output.clone());
    let output_name = now
        .as_ref()
        .and_then(|id| snap.outputs.iter().find(|d| &d.id == id))
        .map_or(prefs.output_name.clone(), |d| d.name.clone());
    json!({
        "exe": exe,
        "name": app.map_or_else(|| exe.to_string(), |a| a.name.clone()),
        "running": app.is_some(),
        "playing": app.is_some_and(|a| a.playing),
        // Its own level: under ChatMix, what it plays at without ChatMix.
        "volume": app.map(|a| own.map_or(a.volume, |o| o.level)),
        "heard": app.map(|a| a.volume),
        "muted": app.map(|a| a.muted),
        "plays_on": app.map_or_else(Vec::new, |a| a.plays_on.clone()),
        "output": output,
        "output_name": if output.is_some() { json!(output_name) } else { Value::Null },
        "output_connected": output.as_ref().map(|_| now.is_some()),
        // Windows has the chosen output set for it (while it plays elsewhere, it
        // must start again to move).
        "output_set": app.zip(output.as_ref()).map(|(a, id)| a.chosen.as_ref() == Some(id)),
        "tag": prefs.tag,
        "chatmix": chatmix,
        // Its own icon's address, while the service has one (Windows).
        "icon": icon.map(|i| format!("/api/audio/apps/{}/icon?v={}", icons::path_part(exe), i.key)),
    })
}

/// How ChatMix (for Music: quieter music) treats a program: `turned_down`
/// (playing at `share` of its own level), `own_level`, `in_mix` (an audio mix's
/// channel, left alone) or `off`.
fn chatmix_view(cfg: &AudioAppsConfig, value: i32, quiet: quiet::Now, exe: &str, mixed: &[String], turned: bool) -> Value {
    let tag = cfg.programs.get(exe).and_then(|p| p.tag);
    let used = cfg.chatmix.enabled || cfg.chatmix.quiet_music.enabled && tag == Some(Tag::Music);
    let state = if !used || tag.is_none() {
        "off"
    } else if mixed.iter().any(|m| m == exe) {
        "in_mix"
    } else if turned {
        "turned_down"
    } else {
        "own_level"
    };
    let share = if tag == Some(Tag::Music) && turned { quiet.share } else { chatmix::share(tag, value) };
    json!({ "state": state, "share": share })
}

/// The whole answer of `GET /api/audio/apps`.
fn apps_answer(state: &AppState, snap: Result<AppsSnapshot, String>) -> Value {
    let cfg = lock(&state.config).audio_apps.clone();
    let backend = lock(&state.audio_apps.backend).backend();
    let (value, _) = state.audio_apps.chatmix_value(&cfg.chatmix);
    let (journal, quiet) = {
        let inner = lock(&state.audio_apps.inner);
        (inner.journal.entries.clone(), inner.quiet)
    };
    let mixed = in_mixes(state);
    // Programs' icons are read from their files for Windows' own programs, not the demo's.
    let read_icons = backend == "windows";
    let (snap, error) = match snap {
        Ok(s) => (s, None),
        Err(e) => (AppsSnapshot::default(), Some(e)),
    };
    let owners = crate::audio_link::owners(&state.devices.snapshot());
    let view = |list: &[candela_audio::AudioDevice]| list.iter().map(|d| crate::audio_link::device_view(d, &owners)).collect::<Vec<_>>();
    let mut programs: Vec<Value> = snap
        .apps
        .iter()
        .map(|a| {
            let entry = journal.get(&a.exe);
            let own = entry.map(|e| e.own);
            let cm = chatmix_view(&cfg, value, quiet, &a.exe, &mixed, entry.is_some_and(chatmix::Entry::turned_down));
            let icon = state.audio_apps.icons.of(a, read_icons);
            program_view(&a.exe, Some(a), cfg.programs.get(&a.exe), &snap, own, cm, icon)
        })
        .collect();
    for (exe, prefs) in cfg.programs.iter().filter(|(exe, _)| snap.app(exe).is_none()) {
        let cm = chatmix_view(&cfg, value, quiet, exe, &mixed, false);
        let icon = state.audio_apps.icons.kept(exe);
        programs.push(program_view(exe, None, Some(prefs), &snap, None, cm, icon));
    }
    json!({
        "supported": candela_audio::apps::supported() || backend == "demo",
        "backend": backend,
        "error": error,
        "outputs": view(&snap.outputs),
        "inputs": view(&snap.inputs),
        "programs": programs,
    })
}

/// `GET /api/audio/apps` (this PC only: which programs run is for this PC).
async fn get_apps(State(s): St, peer: Option<Peer>) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    Ok(Json(blocking(move || apps_answer(&st, st.audio_apps.look(FRESH))).await?))
}

#[derive(Deserialize)]
struct IconQuery {
    /// The key `"icon"` of `GET /api/audio/apps` carries.
    #[serde(default)]
    v: Option<String>,
}

/// `GET /api/audio/apps/{exe}/icon[?v=<key>]` (this PC only): program `exe`'s own
/// icon as a PNG, the one `"icon"` of `GET /api/audio/apps` names; 404 when the
/// service has none (off Windows, in the demo, or none found). The program is
/// looked up among those with sound open (or the icons kept of those that had),
/// by the process ids the service holds for its sessions: no path is taken from
/// the request. The icon belongs to the program's maker: nothing is bundled or
/// downloaded, it is only read from this PC's own copy of the program while
/// Candela runs ([`icons`]). Kept for good when asked by its key, otherwise not
/// kept, as `GET /api/media/art`.
async fn get_app_icon(State(s): St, peer: Option<Peer>, Path(exe): Path<String>, Query(q): Query<IconQuery>) -> Result<Response, ApiError> {
    from_this_pc(peer)?;
    let exe = exe.trim().to_lowercase();
    if !valid_exe(&exe) {
        return Err(ApiError::not_found("no such program"));
    }
    let st = Arc::clone(&s);
    let icon = blocking(move || {
        let me = &st.audio_apps;
        let running = me.look(FRESH).ok().and_then(|snap| snap.app(&exe).cloned());
        match running {
            Some(app) => me.icons.of(&app, me.reads_icons()),
            None => me.icons.kept(&exe),
        }
    })
    .await?
    .ok_or_else(|| ApiError::not_found("no icon of this program was found on this PC"))?;
    let keep = q.v.as_deref() == Some(icon.key.as_str());
    Ok((
        [
            (header::CONTENT_TYPE, "image/png".to_string()),
            (header::CACHE_CONTROL, if keep { "private, max-age=31536000, immutable" } else { "no-store" }.to_string()),
            (header::ETAG, format!("\"{}\"", icon.key)),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
        ],
        icon.png.to_vec(),
    )
        .into_response())
}

/// `PATCH /api/audio/apps/{exe}` with any of `"output"` (an output's id, or null
/// for the default), `"tag"` (`"game"`, `"chat"`, `"music"` or null), `"volume"`
/// (0..1) and `"muted"`. Output and tag are kept; volume and mute are set now on
/// a running program (409 when it isn't). Nothing changes when a value is wrong.
async fn patch_app(State(s): St, peer: Option<Peer>, Path(exe): Path<String>, ApiJson(body): ApiJson<Map<String, Value>>) -> ApiResult {
    from_this_pc(peer)?;
    let exe = exe.trim().to_lowercase();
    if !valid_exe(&exe) {
        return Err(ApiError::bad(format!("{exe:?} isn't a program's file name")));
    }
    let mut output: Option<Option<String>> = None;
    let mut tag: Option<Option<Tag>> = None;
    let mut level: Option<f32> = None;
    let mut muted: Option<bool> = None;
    for (key, v) in &body {
        match key.as_str() {
            "output" => {
                output = Some(match v {
                    Value::Null => None,
                    Value::String(id) if valid_id(id) => Some(id.clone()),
                    _ => return Err(ApiError::bad("output must be an output's id, or null for the default output")),
                })
            }
            "tag" => tag = Some(Tag::parse(v)?),
            "volume" => {
                level = Some(
                    v.as_f64()
                        .filter(|x| (0.0..=1.0).contains(x))
                        .ok_or_else(|| ApiError::bad("volume must be a number from 0 to 1"))? as f32,
                )
            }
            "muted" => muted = Some(v.as_bool().ok_or_else(|| ApiError::bad("muted must be true or false"))?),
            other => return Err(ApiError::bad(format!("unknown program setting {other:?}"))),
        }
    }
    let st = Arc::clone(&s);
    let answer = blocking(move || -> Result<Value, ApiError> {
        let me = &st.audio_apps;
        let snap = me.look(Duration::ZERO).map_err(ApiError::upstream)?;
        let output_name = match &output {
            Some(Some(id)) => Some(
                snap.outputs
                    .iter()
                    .find(|d| &d.id == id)
                    .map(|d| d.name.clone())
                    .ok_or_else(|| ApiError::bad(format!("there is no output {id:?} now")))?,
            ),
            _ => None,
        };
        let running = snap.app(&exe).cloned();
        if (level.is_some() || muted.is_some()) && running.is_none() {
            return Err(ApiError::busy(format!("{exe} has no sound open now")));
        }
        // Kept first.
        if output.is_some() || tag.is_some() {
            let mut cfg = lock(&st.config);
            let before = cfg.audio_apps.programs.get(&exe).cloned();
            if before.is_none() && cfg.audio_apps.programs.len() >= MAX_PROGRAMS {
                return Err(ApiError::bad(format!("Candela remembers at most {MAX_PROGRAMS} programs")));
            }
            let mut prefs = before.clone().unwrap_or_default();
            if let Some(o) = &output {
                prefs.output.clone_from(o);
                prefs.output_name = output_name.clone().unwrap_or_default();
            }
            if let Some(t) = tag {
                prefs.tag = t;
            }
            if prefs.is_empty() {
                cfg.audio_apps.programs.remove(&exe);
            } else {
                cfg.audio_apps.programs.insert(exe.clone(), prefs.clone());
            }
            if before.as_ref() != Some(&prefs) {
                drop(cfg);
                st.save_config();
            }
        }
        let mut problems = Vec::new();
        if let (Some(o), Some(_)) = (&output, &running) {
            let mut backend = lock(&me.backend);
            if let Err(e) = backend.set_output(&exe, o.as_deref()) {
                problems.push(e);
            }
            lock(&me.inner).outputs.remove(&exe);
        }
        if let Some(app) = &running
            && (level.is_some() || muted.is_some())
        {
            let mut backend = lock(&me.backend);
            let mut inner = lock(&me.inner);
            let journaled = inner.journal.entries.get(&exe).copied();
            let own = Volume {
                level: level.unwrap_or_else(|| journaled.map_or(app.volume, |e| e.own.level)),
                muted: muted.unwrap_or(app.muted),
            };
            let result = match journaled {
                // Under ChatMix: its own level changes; it plays at its share.
                Some(e) => {
                    let share = if e.own.level > 0.0 { e.set.level / e.own.level } else { 1.0 };
                    let low = e.low.filter(|_| e.own.level > 0.0).map(|low| own.level * low / e.own.level);
                    let entry = chatmix::Entry { low, ..chatmix::Entry::new(own, Volume { level: own.level * share, muted: own.muted }) };
                    inner.journal.record(&exe, entry).and_then(|()| backend.set_volume(&exe, entry.set))
                }
                None => backend.set_volume(&exe, own),
            };
            if let Err(e) = result {
                problems.push(e);
            }
        }
        lock(&me.inner).look = None;
        me.poke();
        if let Some(e) = problems.into_iter().next() {
            return Err(ApiError::upstream(e));
        }
        let answer = apps_answer(&st, me.look(Duration::ZERO));
        let program = answer["programs"].as_array().and_then(|l| l.iter().find(|p| p["exe"] == exe.as_str()).cloned()).unwrap_or(Value::Null);
        Ok(json!({ "ok": true, "program": program }))
    })
    .await??;
    Ok(Json(answer))
}

/// The answer of `GET /api/audio/chatmix`.
fn chatmix_answer(state: &AppState) -> Value {
    let cfg = lock(&state.config).audio_apps.clone();
    let (value, source) = state.audio_apps.chatmix_value(&cfg.chatmix);
    let (game, chat) = chatmix::shares(value);
    let inner = lock(&state.audio_apps.inner);
    let mixed = in_mixes(state);
    let programs: Vec<Value> = cfg
        .programs
        .iter()
        .filter(|(_, p)| p.tag.is_some())
        .map(|(exe, p)| {
            let turned = inner.journal.entries.get(exe).is_some_and(chatmix::Entry::turned_down);
            let mut v = chatmix_view(&cfg, value, inner.quiet, exe, &mixed, turned);
            v["exe"] = json!(exe);
            v["tag"] = json!(p.tag);
            v
        })
        .collect();
    json!({
        "enabled": cfg.chatmix.enabled,
        "value": value,
        "setting": cfg.chatmix.value,
        "source": source,
        "game": game,
        "chat": chat,
        "dial": { "use": cfg.chatmix.dial, "found": inner.dial },
        "quiet_music": {
            "supported": state.audio_apps.can_hold,
            "enabled": cfg.chatmix.quiet_music.enabled,
            "level": cfg.chatmix.quiet_music.level,
            "active": inner.quiet.on,
            "talking": inner.quiet.talking,
        },
        "programs": programs,
        "turned_down": inner.journal.entries.iter().filter(|(_, e)| e.turned_down()).map(|(exe, _)| exe).collect::<Vec<_>>(),
        "problems": inner.problems,
    })
}

/// `GET /api/audio/chatmix` (this PC only: it names the programs turned down).
async fn get_chatmix(State(s): St, peer: Option<Peer>) -> ApiResult {
    from_this_pc(peer)?;
    Ok(Json(chatmix_answer(&s)))
}

/// `PATCH /api/audio/chatmix` with any of `"enabled"`, `"value"` (an integer
/// −100..=100; the slider, which wins over the dial until the dial moves),
/// `"dial"` (a linked headset's dial moves the value) and `"quiet_music"` (with
/// `"enabled"` and `"level"`, 0..=100). Saved.
async fn patch_chatmix(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<Map<String, Value>>) -> ApiResult {
    from_this_pc(peer)?;
    // Read, checked and written under one lock: two changes at the same moment both stay.
    let (slider, changed) = {
        let mut cfg = lock(&s.config);
        let mut next = cfg.audio_apps.chatmix.clone();
        let mut slider = false;
        for (key, v) in &body {
            match key.as_str() {
                "enabled" => next.enabled = v.as_bool().ok_or_else(|| ApiError::bad("chatmix.enabled must be true or false"))?,
                "dial" => next.dial = v.as_bool().ok_or_else(|| ApiError::bad("chatmix.dial must be true or false"))?,
                "value" => {
                    next.value = v
                        .as_i64()
                        .filter(|x| (-100..=100).contains(x))
                        .ok_or_else(|| ApiError::bad("chatmix.value must be a whole number from -100 to 100"))? as i32;
                    slider = true;
                }
                "quiet_music" => {
                    for (key, v) in v.as_object().ok_or_else(|| ApiError::bad("chatmix.quiet_music must be an object"))? {
                        match key.as_str() {
                            "enabled" => next.quiet_music.enabled = v.as_bool().ok_or_else(|| ApiError::bad("quiet_music.enabled must be true or false"))?,
                            "level" => {
                                next.quiet_music.level = v
                                    .as_u64()
                                    .and_then(|x| u8::try_from(x).ok())
                                    .filter(|x| *x <= 100)
                                    .ok_or_else(|| ApiError::bad("quiet_music.level must be a whole number from 0 to 100"))?;
                            }
                            other => return Err(ApiError::bad(format!("unknown quieter music setting {other:?}"))),
                        }
                    }
                }
                other => return Err(ApiError::bad(format!("unknown ChatMix setting {other:?}"))),
            }
        }
        let changed = {
            let changed = cfg.audio_apps.chatmix != next;
            cfg.audio_apps.chatmix = next;
            changed
        };
        (slider, changed)
    };
    {
        let mut inner = lock(&s.audio_apps.inner);
        if slider || !lock(&s.config).audio_apps.chatmix.dial {
            inner.from_dial = None;
        }
    }
    if changed {
        let st = Arc::clone(&s);
        blocking(move || st.save_config()).await?;
    }
    s.audio_apps.poke();
    Ok(Json(chatmix_answer(&s)))
}

/// The answer of `GET /api/audio/game-profiles`.
fn profiles_answer(state: &AppState) -> Value {
    let cfg = lock(&state.config);
    let table = cfg.audio_apps.game_profiles.clone();
    let effects = crate::micfx::enabled(&cfg);
    drop(cfg);
    let inner = lock(&state.audio_apps.inner);
    // Each row's output as it is listed now, maybe under a new id.
    let outputs = inner.look.as_ref().and_then(|(_, look)| look.as_ref().ok()).map_or(&[][..], |l| &l.outputs);
    let shown = |mut row: profiles::GameProfile| {
        if let Some(id) = row_output(&row, outputs) {
            row.output = Some(id);
        }
        row
    };
    json!({
        "enabled": table.enabled,
        "rows": table.rows.into_iter().map(shown).collect::<Vec<_>>(),
        "everything_else": table.everything_else.map(shown),
        "active": inner.switcher.applied,
        "in_front": inner.in_front,
        "how": inner.how,
        "effects": effects,
        "presets": {
            "headphones": candela_micfx::OutputPreset::ALL.iter().map(|p| json!({ "id": p.id(), "name": p.name() })).collect::<Vec<_>>(),
            "microphone": candela_micfx::Preset::ALL.iter().map(|p| json!({ "id": p.id(), "name": p.name() })).collect::<Vec<_>>(),
        },
        "problems": inner.problems,
    })
}

/// Gives a row's output its name: the listed one's, else the one it had.
fn name_output(row: &mut profiles::GameProfile, listed: &[candela_audio::AudioDevice], olds: &[&profiles::GameProfile]) {
    let Some(id) = row.output.clone() else {
        row.output_name.clear();
        return;
    };
    if let Some(d) = listed.iter().find(|d| d.id == id) {
        row.output_name = d.name.clone();
    } else if row.output_name.is_empty()
        && let Some(o) = olds.iter().find(|o| o.output.as_deref() == Some(id.as_str()) && !o.output_name.is_empty())
    {
        row.output_name = o.output_name.clone();
    }
}

/// `GET /api/audio/game-profiles` (this PC only: it names the program in front).
async fn get_profiles(State(s): St, peer: Option<Peer>) -> ApiResult {
    from_this_pc(peer)?;
    Ok(Json(profiles_answer(&s)))
}

/// `PATCH /api/audio/game-profiles` with any of `"enabled"`, `"rows"` (the whole
/// table) and `"everything_else"` (a row without a program, or null). Checked,
/// then saved; a row that applies now applies again with its new values.
async fn patch_profiles(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<Map<String, Value>>) -> ApiResult {
    from_this_pc(peer)?;
    // The outputs' names, so that each row finds its output again under a new id.
    let st = Arc::clone(&s);
    let listed = blocking(move || st.audio_apps.look(Duration::ZERO).map(|l| l.outputs).unwrap_or_default()).await?;
    // Read, checked and written under one lock: two changes at the same moment both stay.
    let changed = {
        let mut cfg = lock(&s.config);
        let mut next = cfg.audio_apps.game_profiles.clone();
        for (key, v) in &body {
            match key.as_str() {
                "enabled" => next.enabled = v.as_bool().ok_or_else(|| ApiError::bad("game_profiles.enabled must be true or false"))?,
                "rows" => next.rows = crate::web::parse_checked(v.clone())?,
                "everything_else" => next.everything_else = crate::web::parse_checked(v.clone())?,
                other => return Err(ApiError::bad(format!("unknown game profiles setting {other:?}"))),
            }
        }
        for r in &mut next.rows {
            r.program = r.program.trim().to_lowercase();
        }
        let old = &cfg.audio_apps.game_profiles;
        let olds: Vec<&profiles::GameProfile> = old.rows.iter().chain(&old.everything_else).collect();
        for r in next.rows.iter_mut().chain(&mut next.everything_else) {
            name_output(r, &listed, &olds);
        }
        profiles::check(&next).map_err(ApiError::bad)?;
        if let Some(e) = &mut next.everything_else {
            e.program.clear();
        }
        let changed = cfg.audio_apps.game_profiles != next;
        cfg.audio_apps.game_profiles = next;
        changed
    };
    if changed {
        let st = Arc::clone(&s);
        blocking(move || {
            st.save_config();
            // The row that applies takes its new values (or goes, turned off).
            let me = &st.audio_apps;
            let mut backend = lock(&me.backend);
            let mut inner = lock(&me.inner);
            let applied = inner.switcher.applied.clone();
            let enabled = lock(&st.config).audio_apps.game_profiles.enabled;
            if applied.is_some() {
                let to = if enabled { applied } else { inner.switcher.reset().then_some(None).flatten() };
                profile_switch(&st, &mut **backend, &mut inner, to);
            }
        })
        .await?;
    }
    s.audio_apps.poke();
    Ok(Json(profiles_answer(&s)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_programs_output_is_found_by_its_name_under_a_new_id() {
        let dev = |id: &str, name: &str| candela_audio::AudioDevice { id: id.into(), name: name.into(), default: false, hardware: Default::default() };
        let prefs = ProgramPrefs { output: Some("old".into()), output_name: "Headphones (USB Audio)".into(), tag: None };
        assert_eq!(output_now(&prefs, &[dev("old", "Headphones (USB Audio)")]).as_deref(), Some("old"));
        assert_eq!(output_now(&prefs, &[dev("new", "Headphones (2- USB Audio)"), dev("sp", "Speakers")]).as_deref(), Some("new"));
        assert_eq!(output_now(&prefs, &[dev("a", "Headphones (USB Audio)"), dev("b", "Headphones (2- USB Audio)")]), None, "two alike");
        assert_eq!(output_now(&prefs, &[dev("sp", "Speakers")]), None);
        assert_eq!(output_now(&ProgramPrefs::default(), &[dev("sp", "Speakers")]), None, "the default output");
    }

    #[test]
    fn an_output_listed_under_a_new_id_shows_as_the_programs_own_and_connected() {
        let dev = |id: &str, name: &str| candela_audio::AudioDevice { id: id.into(), name: name.into(), default: false, hardware: Default::default() };
        let prefs = ProgramPrefs { output: Some("old".into()), output_name: "Headphones (USB Audio)".into(), tag: None };
        let view = |outputs: Vec<candela_audio::AudioDevice>| {
            let snap = AppsSnapshot { outputs, ..Default::default() };
            let v = program_view("game.exe", None, Some(&prefs), &snap, None, json!({}), None);
            (v["output"].clone(), v["output_name"].clone(), v["output_connected"].clone())
        };
        assert_eq!(view(vec![dev("new", "Headphones (2- USB Audio)")]), (json!("new"), json!("Headphones (2- USB Audio)"), json!(true)));
        assert_eq!(view(vec![dev("sp", "Speakers")]), (json!("old"), json!("Headphones (USB Audio)"), json!(false)), "not connected");
        let v = program_view("game.exe", None, None, &AppsSnapshot::default(), None, json!({}), None);
        assert_eq!((&v["output"], &v["output_name"], &v["output_connected"]), (&Value::Null, &Value::Null, &Value::Null), "the default output");
    }

    /// Outputs that come and go, and the default one.
    struct Plugged {
        outputs: Vec<candela_audio::AudioDevice>,
        default: String,
    }

    impl AppAudio for Plugged {
        fn backend(&self) -> &'static str {
            "test"
        }
        fn snapshot(&mut self) -> Result<AppsSnapshot, String> {
            let mut outputs = self.outputs.clone();
            for d in &mut outputs {
                d.default = d.id == self.default;
            }
            Ok(AppsSnapshot { outputs, inputs: Vec::new(), apps: Vec::new() })
        }
        fn set_volume(&mut self, _: &str, _: Volume) -> Result<(), String> {
            Ok(())
        }
        fn set_output(&mut self, _: &str, _: Option<&str>) -> Result<(), String> {
            Ok(())
        }
        fn set_default_output(&mut self, id: &str) -> Result<(), String> {
            if !self.outputs.iter().any(|d| d.id == id) {
                return Err(format!("there is no output {id:?}"));
            }
            self.default = id.to_string();
            Ok(())
        }
    }

    fn dev(id: &str, name: &str) -> candela_audio::AudioDevice {
        candela_audio::AudioDevice { id: id.into(), name: name.into(), default: false, hardware: Default::default() }
    }

    fn with_game(name: &str) -> Arc<AppState> {
        let dir = std::env::temp_dir().join(format!("candela-audio-apps-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut cfg: crate::config::Config = serde_json::from_value(json!({ "audio_apps": { "game_profiles": { "enabled": true, "rows": [
            { "program": "aces.exe", "output": "old", "output_name": "Headset Earphone (USB Headset)" },
        ] } } }))
        .unwrap();
        cfg.ensure_profiles();
        AppState::new(cfg, dir.join("config.json"), crate::config::Overrides { demo: true, no_hid: true, ..Default::default() })
    }

    #[test]
    fn a_game_profiles_output_turned_on_after_the_game_came_to_the_front_is_set_then() {
        let state = with_game("later");
        let mut plugged = Plugged { outputs: vec![dev("sp", "Speakers")], default: "sp".into() };
        let mut inner = Inner::default();
        inner.switcher.applied = Some("aces.exe".into());
        profile_switch(&state, &mut plugged, &mut inner, Some("aces.exe".into()));
        assert_eq!(plugged.default, "sp", "the headset is off");
        // Turned on, at another USB port: a new id, the same name.
        plugged.outputs.push(dev("new", "Headset Earphone (USB Headset)"));
        let snap = plugged.snapshot().unwrap();
        awaited_output(&state, &snap, &mut plugged, &mut inner);
        assert_eq!(plugged.default, "new");
        // Back to what was before when the game goes.
        profile_switch(&state, &mut plugged, &mut inner, None);
        assert_eq!(plugged.default, "sp");
    }

    #[test]
    fn a_game_profiles_headphones_preset_goes_on_its_output_when_that_comes_not_on_the_speakers() {
        let state = with_game("preset");
        {
            let mut cfg = lock(&state.config);
            cfg.audio_apps.game_profiles.rows[0].headphones = Some("night".into());
            assert!(crate::modules::set_installed(&mut cfg, crate::modules::MICFX, true));
        }
        let mut plugged = Plugged { outputs: vec![dev("sp", "Speakers")], default: "sp".into() };
        let mut inner = Inner::default();
        inner.switcher.applied = Some("aces.exe".into());
        profile_switch(&state, &mut plugged, &mut inner, Some("aces.exe".into()));
        let on = |inner: &Inner| inner.before.as_ref().map(|b| b.overlays.clone());
        assert_eq!(on(&inner), Some(vec![(true, "old".to_string())]), "waits on the headset");
        // Turned on under a new id, and Windows makes it the default itself.
        plugged.outputs.push(dev("new", "Headset Earphone (USB Headset)"));
        plugged.default = "new".into();
        let snap = plugged.snapshot().unwrap();
        awaited_output(&state, &snap, &mut plugged, &mut inner);
        assert_eq!(on(&inner), Some(vec![(true, "new".to_string())]));
        assert_eq!(plugged.default, "new");
        assert!(inner.before.as_ref().is_some_and(|b| b.output_awaited.is_none()));
        profile_switch(&state, &mut plugged, &mut inner, None);
        assert!(inner.before.is_none());
    }

    #[test]
    fn a_game_profiles_late_output_leaves_a_default_changed_by_hand_meanwhile() {
        let state = with_game("by-hand");
        let mut plugged = Plugged { outputs: vec![dev("sp", "Speakers"), dev("tv", "TV")], default: "sp".into() };
        let mut inner = Inner::default();
        inner.switcher.applied = Some("aces.exe".into());
        profile_switch(&state, &mut plugged, &mut inner, Some("aces.exe".into()));
        plugged.default = "tv".into();
        plugged.outputs.push(dev("old", "Headset Earphone (USB Headset)"));
        let snap = plugged.snapshot().unwrap();
        awaited_output(&state, &snap, &mut plugged, &mut inner);
        assert_eq!(plugged.default, "tv");
    }

    #[test]
    fn a_start_after_a_crash_during_a_game_puts_the_default_output_back() {
        let state = with_game("crash");
        let dir = std::env::temp_dir().join(format!("candela-audio-apps-crash-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join(chatmix::JOURNAL_FILE);
        let mut plugged = Plugged { outputs: vec![dev("sp", "Speakers"), dev("old", "Headset Earphone (USB Headset)"), dev("tv", "TV")], default: "sp".into() };
        let mut inner = Inner { journal: Journal::open(path.clone()), ..Inner::default() };
        inner.switcher.applied = Some("aces.exe".into());
        profile_switch(&state, &mut plugged, &mut inner, Some("aces.exe".into()));
        assert_eq!(plugged.default, "old");
        // The power goes: the next start finds the journal.
        let mut inner = Inner { journal: Journal::open(path.clone()), ..Inner::default() };
        let snap = plugged.snapshot().unwrap();
        output_after_crash(&snap, &mut plugged, &mut inner);
        assert_eq!(plugged.default, "sp");
        assert!(!path.exists(), "nothing left to put back");
        // Changed by hand before the start: theirs stays.
        let mut inner = Inner { journal: Journal::open(path.clone()), ..Inner::default() };
        inner.switcher.applied = Some("aces.exe".into());
        profile_switch(&state, &mut plugged, &mut inner, Some("aces.exe".into()));
        plugged.default = "tv".into();
        let mut inner = Inner { journal: Journal::open(path.clone()), ..Inner::default() };
        let snap = plugged.snapshot().unwrap();
        output_after_crash(&snap, &mut plugged, &mut inner);
        assert_eq!(plugged.default, "tv");
        assert!(inner.journal.output.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_game_profiles_output_keeps_its_name_while_it_isnt_listed() {
        let row = |output: Option<&str>, name: &str| profiles::GameProfile { program: "aces.exe".into(), output: output.map(str::to_string), output_name: name.into(), ..Default::default() };
        let old = row(Some("old"), "Headset Earphone (USB Headset)");
        let mut r = row(Some("old"), "");
        name_output(&mut r, &[dev("sp", "Speakers")], &[&old]);
        assert_eq!(r.output_name, "Headset Earphone (USB Headset)");
        let mut r = row(Some("sp"), "Headset Earphone (USB Headset)");
        name_output(&mut r, &[dev("sp", "Speakers")], &[&old]);
        assert_eq!(r.output_name, "Speakers", "another output chosen");
        let mut r = row(None, "Speakers");
        name_output(&mut r, &[], &[]);
        assert_eq!(r.output_name, "");
    }

    #[test]
    fn settings_read_with_their_defaults_and_stay_out_of_the_file_unused() {
        let cfg: AudioAppsConfig = serde_json::from_str("{}").unwrap();
        assert!(cfg.is_default());
        assert!(cfg.chatmix.dial, "the dial is used by default");
        let cfg: AudioAppsConfig = serde_json::from_value(json!({
            "programs": { "discord.exe": { "tag": "chat" }, "spotify.exe": { "output": "x", "output_name": "Speakers" } },
            "chatmix": { "enabled": true, "value": -30 },
        }))
        .unwrap();
        assert_eq!(cfg.programs["discord.exe"].tag, Some(Tag::Chat));
        assert_eq!(cfg.chatmix, ChatMixConfig { enabled: true, value: -30, ..Default::default() });
        assert_eq!(cfg.chatmix.quiet_music, QuietMusic { enabled: false, level: 30 });
        let back = serde_json::to_value(&cfg).unwrap();
        assert!(back.get("game_profiles").is_none() && back["chatmix"].get("quiet_music").is_none());
        assert_eq!(back["programs"]["discord.exe"], json!({ "tag": "chat" }));
    }

    #[test]
    fn names_and_ids_are_checked() {
        assert!(valid_exe("spotify.exe") && valid_exe("firefox"));
        assert!(!valid_exe("") && !valid_exe("a/b") && !valid_exe("a\\b") && !valid_exe("a\nb"));
        assert!(!valid_exe(&"x".repeat(MAX_EXE + 1)));
        assert!(valid_id("{0.0.0.00000000}.{1b2c}") && valid_id("alsa_output.usb-x.analog-stereo"));
        assert!(!valid_id(" ") && !valid_id("a\u{7}"));
    }

    #[test]
    fn the_thread_works_only_while_needed() {
        let mut cfg = AudioAppsConfig::default();
        let mut inner = Inner::default();
        assert!(!needed(&cfg, &inner));
        cfg.programs.insert("x.exe".into(), ProgramPrefs { tag: Some(Tag::Game), ..Default::default() });
        assert!(!needed(&cfg, &inner), "a tag alone, ChatMix off");
        cfg.programs.insert("y.exe".into(), ProgramPrefs { output: Some("o".into()), ..Default::default() });
        assert!(needed(&cfg, &inner), "an output to keep");
        cfg.programs.clear();
        cfg.chatmix.quiet_music.enabled = true;
        cfg.programs.insert("spotify.exe".into(), ProgramPrefs { tag: Some(Tag::Music), ..Default::default() });
        assert!(!needed(&cfg, &inner), "music, and nobody to talk");
        cfg.programs.insert("discord.exe".into(), ProgramPrefs { tag: Some(Tag::Chat), ..Default::default() });
        assert!(needed(&cfg, &inner), "quieter music");
        cfg.programs.clear();
        inner.journal.entries.insert("x.exe".into(), chatmix::Entry::new(Volume { level: 1.0, muted: false }, Volume { level: 0.5, muted: false }));
        assert!(needed(&cfg, &inner), "a level to put back");
    }
}
