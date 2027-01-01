//! Audio mixes (the Audio page's Mixer; docs/protocols/windows-audio-mixes.md,
//! built in `candela_audio::mixes`): channels of sound (one program, everything
//! an output plays, or another input device), each with a stream level and a
//! monitor level, and a stream mix of them that Candela's audio plugin adds to a
//! real microphone after its effects, so every program recording that microphone
//! hears voice and mix. No driver and no virtual device.
//!
//! - **Or into a virtual cable** (Windows, "Where it goes"): with VB-Audio's
//!   VB-CABLE installed (the Virtual cable module, `virtual_cable.rs`; Candela
//!   never installs it), the stream mix can go into the cable instead, and
//!   programs record it from "CABLE Output" as a microphone of its own. The
//!   service then plays it there itself: it captures the microphone as every
//!   program records it (after the plugin's effects when the plugin is on it),
//!   mixes it with the channels at their stream levels and plays the sum into
//!   "CABLE Input", paced by the cable's clock, every capture held to that clock
//!   by drift control (`candela_audio::mixes`). Why the service and not the
//!   plugin: the plugin runs inside Windows' audio engine on one device's
//!   stream and can't open another device; putting it on the cable's endpoint
//!   would need Windows' permission and an audio restart for a third-party
//!   driver and still leave the voice on the real microphone, out of its
//!   reach; the service already captures the channels, and has the WASAPI
//!   render code (the test recording's) and drift control. The plugin adds
//!   nothing to the microphone meanwhile (no ring is written).
//! - **The module.** Part of the Audio effects module (`modules.rs`): the stream
//!   mix goes out through the same audio plugin, put on a microphone on its
//!   page under Devices. Until the module is installed the tab only points to it and
//!   the routes but `GET` answer 404; removing it stops the mixes (every program's
//!   Windows level Candela changed goes back) and keeps their settings.
//! - **Remembered** in the configuration (`mixes`): the microphone, by the id
//!   the sound devices list it by, and the channels with their levels.
//! - **The monitor level** of a program's channel is the program's own Windows
//!   level (the default mode, option A of 3.7); a level the user sets in Windows'
//!   Volume mixer becomes the channel's monitor level here
//!   ([`adopt_windows_levels`]): once it has stood still for [`STILL`] (a thread
//!   looks while the module is installed, on Windows), and always before a mute,
//!   before another change and before the engine stops ([`take_windows_levels`]).
//!   An output's or an input device's channel has none.
//! - **Echo rules** (`candela_audio::mixes::guard`): a program that records the
//!   microphone can't be added, Candela can't be added, and the microphone can't
//!   be its own channel (nor be chosen while it is one).
//! - **The demo** (demo mode with made-up sound devices): pretend programs,
//!   meters and levels (`candela_audio::mixes`' demo), and the demo's pretended
//!   plugin (`micfx_host::demo`).
//!
//! Routes (see "Audio mixes" in docs/develop/api/audio-mixes.md):
//!
//! - `GET /api/mixes`: the microphone and the channels with their state, the
//!   devices to choose from, the plugin on the microphone and the stream mix's
//!   state in words (`stream_mix`).
//! - `GET /api/mixes/levels`: the meters since the last call (0..1 each).
//! - `GET /api/mixes/programs`: the programs with sound open, for a new channel.
//! - `PATCH /api/mixes` (this PC only): `{"microphone": id}` (`""`: none),
//!   `{"output": "microphone" | "cable", "cable"?: id}` (where the stream mix
//!   goes out of; the cable by its playback end's id, else VB-CABLE or the
//!   first virtual cable found), either or both.
//! - `POST /api/mixes/channels` (this PC only): `{"source": {"kind": "app",
//!   "exe": …} | {"kind": "output" | "input", "id": …}, "name"?: …}`.
//! - `PATCH /api/mixes/channels/{id}` (this PC only): `"name"`, `"stream"` and/or
//!   `"monitor"` (`{"level": 0..1, "muted": bool}`, either or both).
//! - `DELETE /api/mixes/channels/{id}` (this PC only).

use crate::config::Config;
use crate::micfx_host::ids::{Flow, MixStatus};
use crate::micfx_host::plan::Endpoint;
use crate::micfx_host::{self, Host};
use crate::quick::{Mix, Refused};
use crate::state::{AppState, lock};
use crate::web::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc};
use axum::extract::{Path, State};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use candela_audio::DeviceSnapshot;
use candela_audio::cables::{Cable, Found};
use candela_audio::mixes::{
    self, CableChoice, Channel, ChannelStatus, EngineStatus, Fader, MAX_CHANNELS, MixesConfig, Output, Program, Source,
    guard,
};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What the routes but `GET` answer while the module isn't installed.
pub const NOT_INSTALLED: &str =
    "audio mixes come with the Audio effects module, which is off (Modules page)";
/// The longest device id taken (Windows' endpoint ids are about 55 characters).
const MAX_ID: usize = 512;
/// The longest program file name taken (Windows' longest file name).
const MAX_EXE: usize = 260;
/// The longest channel name kept.
pub const MAX_NAME: usize = 64;
/// A level moved in Windows' Volume mixer is taken over once it has stood still this long.
const STILL: Duration = Duration::from_secs(3);
/// How often the thread looks at the engine for such levels.
const LOOK_EVERY: Duration = Duration::from_secs(1);

/// Whether the mixes are on: the Audio effects module is installed.
pub fn enabled(cfg: &Config) -> bool {
    crate::micfx::enabled(cfg)
}

/// The mixes the engine should run: the configuration's while the module is
/// installed, none otherwise (which puts every Windows level back).
fn wanted(cfg: &Config) -> MixesConfig {
    if enabled(cfg) { cfg.mixes.clone() } else { MixesConfig::default() }
}

/// Hands the configuration to the engine: at start (which also puts back what
/// a crash left changed), and when the module is installed or removed. In the
/// background: the engine may wait for its thread.
pub fn apply(state: &Arc<AppState>) {
    watch(state);
    let st = Arc::clone(state);
    let spawned = std::thread::Builder::new().name("mixes-apply".into()).spawn(move || apply_now(&st));
    if let Err(e) = spawned {
        tracing::warn!("audio mixes: {e}");
    }
}

/// Hands the engine the configuration as it is when the engine takes it, so a
/// change handed over meanwhile is never undone by an older one. Blocks.
fn apply_now(state: &AppState) {
    state.mixes.apply_with(|| wanted(&lock(&state.config)));
}

/// Takes the monitor levels moved in Windows' Volume mixer (in `status`, the engine's)
/// into the settings and saves them; true when one changed. The one way they are taken,
/// by the page's status as by the service itself.
fn take_windows_levels(state: &AppState, status: &EngineStatus) -> bool {
    let changed = {
        let mut cfg = lock(&state.config);
        enabled(&cfg) && adopt_windows_levels(&mut cfg.mixes, status)
    };
    if changed {
        state.save_config();
    }
    changed
}

/// The same with the engine's status now: before a mute, another change or a stop, so
/// none of them brings an older level back. Blocks.
fn take_windows_levels_now(state: &AppState) -> bool {
    if !enabled(&lock(&state.config)) {
        return false;
    }
    let status = state.mixes.status();
    take_windows_levels(state, &status)
}

/// Stops the engine, after taking the levels moved in Windows (the service stops).
pub fn stop(state: &AppState) {
    take_windows_levels_now(state);
    state.mixes.stop();
}

/// The levels moved in Windows, each with since when it stands where it is.
#[derive(Default)]
struct Still(BTreeMap<String, (Fader, Instant)>);

impl Still {
    /// `status` with only the levels moved in Windows that have stood still for [`STILL`].
    fn settled(&mut self, mut status: EngineStatus, now: Instant) -> EngineStatus {
        let moved: Vec<(String, Fader)> = status.channels.iter().filter_map(|c| Some((c.id.clone(), c.monitor_from_windows?))).collect();
        self.0.retain(|id, _| moved.iter().any(|(m, _)| m == id));
        for (id, at) in moved {
            match self.0.get(&id) {
                Some((was, _)) if *was == at => {}
                _ => {
                    self.0.insert(id, (at, now));
                }
            }
        }
        for c in &mut status.channels {
            if self.0.get(&c.id).is_none_or(|(_, since)| now.saturating_duration_since(*since) < STILL) {
                c.monitor_from_windows = None;
            }
        }
        status
    }
}

/// Whether the thread that takes Windows' levels runs.
static WATCHING: AtomicBool = AtomicBool::new(false);

/// Starts the thread that takes the levels moved in Windows' Volume mixer while nobody
/// looks at the page: on Windows (only its engine sees them), while the module is
/// installed. It ends when the module goes or the service stops.
fn watch(state: &Arc<AppState>) {
    if !cfg!(windows) || !enabled(&lock(&state.config)) || WATCHING.swap(true, Ordering::SeqCst) {
        return;
    }
    let st = Arc::clone(state);
    let spawned = std::thread::Builder::new().name("mixes-windows-levels".into()).spawn(move || {
        let mut still = Still::default();
        while enabled(&lock(&st.config)) && !st.shutdown.load(Ordering::Relaxed) {
            std::thread::sleep(LOOK_EVERY);
            let status = still.settled(st.mixes.status(), Instant::now());
            if take_windows_levels(&st, &status) {
                apply_now(&st);
            }
        }
        WATCHING.store(false, Ordering::SeqCst);
    });
    if let Err(e) = spawned {
        WATCHING.store(false, Ordering::SeqCst);
        tracing::warn!("audio mixes: {e}");
    }
}

/// Whether quick control can mute channel `id` in `mix`: the module is installed and the
/// channel there; only a program's has a monitor level.
pub fn can_mute(cfg: &Config, id: &str, mix: Mix) -> bool {
    let fits = |c: &Channel| c.id == id && (mix != Mix::Monitor || c.source.has_monitor());
    enabled(cfg) && cfg.mixes.channels.iter().any(fits)
}

/// Mutes channel `id` in `mix`, or lets it be heard again once it is muted there
/// (everywhere, for both). Returns its name and whether it is muted now. Blocks.
pub fn toggle_mute(state: &AppState, id: &str, mix: Mix) -> Result<(String, bool), Refused> {
    // Unmuted, it is heard at the level the user set in Windows, not at an older one.
    take_windows_levels_now(state);
    let done = {
        let mut cfg = lock(&state.config);
        if !can_mute(&cfg, id, mix) {
            let why = if enabled(&cfg) { format!("no audio mixes channel {id:?} to mute there") } else { NOT_INSTALLED.into() };
            return Err(Refused::NotFound(why));
        }
        let Some(c) = cfg.mixes.channels.iter_mut().find(|c| c.id == id) else {
            return Err(Refused::NotFound(NOT_INSTALLED.into()));
        };
        let monitor = c.source.has_monitor() && mix != Mix::Stream;
        let mut faders: Vec<&mut Fader> = Vec::new();
        if mix != Mix::Monitor {
            faders.push(&mut c.stream);
        }
        if monitor {
            faders.push(&mut c.monitor);
        }
        let muted = faders.iter().any(|f| !f.muted);
        faders.into_iter().for_each(|f| f.muted = muted);
        (c.name.clone(), muted)
    };
    state.save_config();
    apply_now(state);
    Ok(done)
}

/// The engine's backend for this service: the demo's where the sound devices
/// are made up (demo mode without the system's), this system's otherwise.
pub fn backend(demo_devices: bool) -> mixes::Backend {
    if demo_devices { mixes::Backend::Demo } else { mixes::Backend::Native }
}

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/mixes", get(get_mixes).patch(patch_mixes))
        .route("/api/mixes/levels", get(get_levels))
        .route("/api/mixes/programs", get(get_programs))
        .route("/api/mixes/channels", post(post_channel))
        .route("/api/mixes/channels/{id}", patch(patch_channel).delete(delete_channel))
}

/// Refuses other computers, and everything while the module isn't installed.
fn gate(s: &AppState, peer: Option<Peer>) -> Result<(), ApiError> {
    from_this_pc(peer)?;
    if !enabled(&lock(&s.config)) {
        return Err(ApiError::not_found(NOT_INSTALLED));
    }
    Ok(())
}

/// A device's id as the sound devices list it: some text, without control
/// characters.
fn valid_id(id: &str) -> bool {
    !id.trim().is_empty() && id.len() <= MAX_ID && !id.chars().any(char::is_control)
}

/// A program file's name (`spotify.exe`): no folder, no control characters.
fn valid_exe(exe: &str) -> bool {
    !exe.trim().is_empty()
        && exe.trim() == exe
        && exe.len() <= MAX_EXE
        && !exe.contains(['/', '\\', ':'])
        && !exe.chars().any(char::is_control)
}

/// A channel's name: trimmed, some text without control characters.
fn valid_name(v: &Value) -> Result<String, ApiError> {
    let wrong = || ApiError::bad(format!("mixes.name must be some text of at most {MAX_NAME} characters"));
    let name = v.as_str().ok_or_else(wrong)?.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME || name.chars().any(char::is_control) {
        return Err(wrong());
    }
    Ok(name.to_string())
}

/// A fader changed by `v` (`{"level": 0..1, "muted": bool}`, either or both).
fn fader(path: &str, v: &Value, now: Fader) -> Result<Fader, ApiError> {
    let obj = v.as_object().ok_or_else(|| ApiError::bad(format!("mixes.{path} must be an object with level and/or muted")))?;
    let mut f = now;
    for (key, value) in obj {
        match key.as_str() {
            "level" => {
                let level = value
                    .as_f64()
                    .filter(|l| l.is_finite() && (0.0..=1.0).contains(l))
                    .ok_or_else(|| ApiError::bad(format!("mixes.{path}.level must be a number from 0 to 1")))?;
                f.level = level as f32;
            }
            "muted" => {
                f.muted = value.as_bool().ok_or_else(|| ApiError::bad(format!("mixes.{path}.muted must be true or false")))?;
            }
            other => return Err(ApiError::bad(format!("unknown mixes.{path} setting {other:?}"))),
        }
    }
    Ok(f.tidy())
}

/// The devices listed now (blocking a moment for the first look); nothing is
/// measured or opened.
async fn listed(s: &Arc<AppState>) -> Result<Option<DeviceSnapshot>, ApiError> {
    let st = Arc::clone(s);
    blocking(move || st.audio.devices(false)).await
}

/// Candela's audio plugin on microphone `id`: its state as the device's page
/// shows it, and the stream mix's part of its last report; `None` where there
/// is no plugin (with why). In the demo, the pretended plugin's.
async fn plugin(s: &Arc<AppState>, id: &str) -> Result<Result<(Host, Option<MixStatus>), &'static str>, ApiError> {
    if let Some(demo) = &s.micfx_demo {
        let host = demo.host(id, false, None);
        let mix = host.added.then(|| MixStatus { route: "session".into(), mixing: true, ..MixStatus::default() });
        return Ok(Ok((host, mix)));
    }
    if let Err(why) = micfx_host::available() {
        return Ok(Err(why));
    }
    let Some(endpoint) = Endpoint::parse(id).filter(|e| e.flow() == Flow::Capture) else {
        return Ok(Err("the microphone's id isn't one Windows knows"));
    };
    let id = id.to_string();
    blocking(move || {
        let seen = micfx_host::observe(&endpoint);
        let host = micfx_host::host(&seen, micfx_host::last_result(&id).as_ref());
        let mix = seen.status.filter(|_| seen.added).map(|s| s.mix);
        Ok((host, mix))
    })
    .await
}

/// The stream mix's state, and the sentence the tab shows for it: added to the
/// microphone, or why not.
pub fn stream_mix(
    cfg: &MixesConfig,
    status: &EngineStatus,
    plugin: &Result<(Host, Option<MixStatus>), &'static str>,
) -> (&'static str, String) {
    let mic = if cfg.microphone_name.is_empty() { "the microphone" } else { cfg.microphone_name.as_str() };
    if matches!(status.backend, "none" | "pipewire") {
        let why = status.problem.clone().unwrap_or_else(|| "audio mixes aren't available here yet".into());
        return ("unavailable", why);
    }
    if let Some(cable) = cfg.to_cable() {
        return cable_line(cfg, cable, status);
    }
    if cfg.microphone.is_empty() {
        return ("no_microphone", "Choose the microphone the stream mix goes out of.".into());
    }
    let (host, mix) = match plugin {
        Ok(p) => p,
        Err(why) => return ("no_plugin", format!("The stream mix goes out through Candela's audio plugin: {why}.")),
    };
    match host.state {
        "running" => {}
        "not_added" => {
            return (
                "no_plugin",
                format!("Candela's audio plugin isn't on {mic}: add it on {mic}'s page (Audio › Devices), then the stream mix is added to it."),
            );
        }
        "not_loaded" => {
            let why = host.why.as_deref().map(|w| format!(": {w}")).unwrap_or_default();
            return ("plugin_not_loaded", format!("Candela's audio plugin on {mic} hasn't started yet{why}."));
        }
        _ => {
            let why = host.message.clone().or_else(|| host.why.clone()).unwrap_or_default();
            return ("plugin_refused", format!("Candela's audio plugin isn't working on {mic}: {why} (see its page under Audio › Devices)."));
        }
    }
    if cfg.channels.is_empty() {
        return ("no_channels", format!("Add a channel: its sound goes into the stream mix of {mic}."));
    }
    if let Some(problem) = &status.problem {
        return ("failed", format!("The stream mix isn't running: {problem}."));
    }
    if status.ring.reading {
        return ("added", format!("Stream mix is added to {mic}."));
    }
    if let Some(m) = mix.as_ref().filter(|m| m.route == "none" && !m.error.is_empty()) {
        return ("unreachable", format!("Candela can't reach its audio plugin on {mic}: {}.", m.error));
    }
    if let Some(e) = &status.ring.error {
        return ("unreachable", format!("Candela can't share the stream mix with its audio plugin on {mic}: {e}."));
    }
    ("idle", format!("Stream mix is added to {mic} whenever a program records it (none does now)."))
}

/// The stream mix's state and sentence while it goes into a virtual cable.
fn cable_line(cfg: &MixesConfig, cable: &CableChoice, status: &EngineStatus) -> (&'static str, String) {
    let name = if cable.name.is_empty() { "the virtual cable" } else { cable.name.as_str() };
    let out = if cable.recording_name.is_empty() { "its other end" } else { cable.recording_name.as_str() };
    let Some(c) = &status.cable else {
        return ("idle", format!("Stream mix goes into {name}."));
    };
    match c.state {
        "running" => {}
        "resting" => return ("idle", format!("Stream mix goes into {name} whenever a program records it from {out} (none does now).")),
        "failed" => {
            let why = c.why.clone().unwrap_or_default();
            return ("failed", format!("The stream mix can't be played into {name}: {why}."));
        }
        _ => {
            return (
                "no_cable",
                format!("{name} isn't there: install it from VB-Audio's page (Modules › Virtual cable), or let the stream mix go out of the microphone."),
            );
        }
    }
    if cfg.microphone.is_empty() && cfg.channels.is_empty() {
        return ("no_channels", format!("Choose your microphone or add a channel: they go into {name}."));
    }
    if let Some(problem) = &status.problem {
        return ("failed", format!("The stream mix isn't running: {problem}."));
    }
    let voice = match (c.voice, &c.voice_why) {
        ("running" | "none", _) => String::new(),
        (_, Some(why)) => format!(" Your voice isn't in it: {why}."),
        _ => " Your voice isn't in it yet.".to_string(),
    };
    ("cable", format!("Stream mix plays into {name}: programs record it from {out}.{voice}"))
}

/// The virtual cables the stream mix can go into, for the tab's choice.
fn cable_choice_view(c: &Cable) -> Option<Value> {
    let (p, r) = (c.playback.as_ref()?, c.recording.as_ref()?);
    Some(json!({ "id": p.id, "name": c.name, "playback": p, "recording": r, "family": c.family }))
}

/// The choice kept for cable `c`.
fn choice_of(c: &Cable) -> Option<CableChoice> {
    let (p, r) = (c.playback.as_ref()?, c.recording.as_ref()?);
    Some(CableChoice {
        name: c.name.clone(),
        playback: p.id.clone(),
        playback_name: p.name.clone(),
        recording: r.id.clone(),
        recording_name: r.name.clone(),
    })
}

/// The virtual cables found, where they are looked for (Windows, the demo).
async fn cables(s: &Arc<AppState>) -> Result<Option<Result<Found, String>>, ApiError> {
    if !crate::virtual_cable::offered(s) {
        return Ok(None);
    }
    let st = Arc::clone(s);
    blocking(move || Some(crate::virtual_cable::found(&st))).await
}

/// Takes monitor levels the user set in Windows' Volume mixer as the channels'
/// own (`monitor_from_windows`); true when one changed.
fn adopt_windows_levels(cfg: &mut MixesConfig, status: &EngineStatus) -> bool {
    let mut changed = false;
    for s in &status.channels {
        let Some(from) = s.monitor_from_windows else { continue };
        if let Some(c) = cfg.channels.iter_mut().find(|c| c.id == s.id && c.source.has_monitor())
            && c.monitor != from
        {
            tracing::info!("audio mixes: {:?}'s monitor level is {:.3}{} as set in Windows", c.name, from.level, if from.muted { " (muted)" } else { "" });
            c.monitor = from;
            changed = true;
        }
    }
    changed
}

/// Logs the plugin's report on the audio engine's token and its way to the
/// ring, once each time it changes (open question 6 of the description).
fn note_engine(mix: &MixStatus) {
    static LAST: Mutex<String> = Mutex::new(String::new());
    if mix.engine.is_empty() {
        return;
    }
    let line = format!("{} | {} {}", mix.engine, mix.route, mix.error);
    let mut last = lock(&LAST);
    if *last != line {
        let route = if mix.route.is_empty() { "not tried yet" } else { mix.route.as_str() };
        let why = if mix.error.is_empty() { String::new() } else { format!(" ({})", mix.error) };
        tracing::info!("audio mixes: the plugin's audio engine runs with {}; its way to the ring: {route}{why} (open question 6)", mix.engine);
        *last = line;
    }
}

/// One channel for the tab: its settings and its state.
fn channel_view(c: &Channel, s: Option<&ChannelStatus>) -> Value {
    json!({
        "id": c.id,
        "name": c.name,
        "source": c.source,
        "kind": c.source.kind(),
        "stream": c.stream,
        "monitor": c.source.has_monitor().then_some(c.monitor),
        "state": s.map_or("waiting", |s| s.state),
        "why": s.and_then(|s| s.why.clone()),
        "capture": s.and_then(|s| s.capture),
        "session_level": s.and_then(|s| s.session_level),
        "ppm": s.map(|s| s.ppm),
        "fill_ms": s.map(|s| s.fill_ms),
        "underruns": s.map_or(0, |s| s.underruns),
        "dropped": s.map_or(0, |s| s.dropped),
    })
}

/// A device for the tab's lists.
fn device_view(d: &candela_audio::AudioDevice) -> Value {
    json!({ "id": d.id, "name": d.name, "default": d.default })
}

/// The tab's status (`GET /api/mixes`, and every change's answer).
async fn answer(s: &Arc<AppState>, listed: Option<&DeviceSnapshot>) -> Result<Value, ApiError> {
    let installed = enabled(&lock(&s.config));
    let st = Arc::clone(s);
    let status = blocking(move || st.mixes.status()).await?;
    if installed {
        let st = Arc::clone(s);
        let taken = status.clone();
        if blocking(move || take_windows_levels(&st, &taken)).await? {
            save_and_apply(s).await?;
        }
    }
    let cfg = lock(&s.config).mixes.clone();
    // Into a cable the plugin has no part in the stream mix.
    let plugin = if installed && !cfg.microphone.is_empty() && cfg.to_cable().is_none() {
        plugin(s, &cfg.microphone).await?
    } else {
        Err("no microphone is chosen")
    };
    if let Ok((_, Some(mix))) = &plugin {
        note_engine(mix);
    }
    let (state, text) = stream_mix(&cfg, &status, &plugin);
    let found = if installed { cables(s).await? } else { None };
    let cable_list: Vec<Value> = match &found {
        Some(Ok(f)) => f.usable().filter_map(cable_choice_view).collect(),
        _ => Vec::new(),
    };
    let cable_here = |id: &str| matches!(&found, Some(Ok(f)) if f.by_playback(id).is_some_and(Cable::complete));
    let inputs: Vec<Value> = listed.map(|l| l.list.inputs.iter().map(device_view).collect()).unwrap_or_default();
    let outputs: Vec<Value> = listed.map(|l| l.list.outputs.iter().map(device_view).collect()).unwrap_or_default();
    let connected = listed.is_some_and(|l| l.list.inputs.iter().any(|d| d.id == cfg.microphone));
    let channels: Vec<Value> = cfg
        .channels
        .iter()
        .map(|c| channel_view(c, status.channels.iter().find(|s| s.id == c.id)))
        .collect();
    let (host, plugin_mix) = match &plugin {
        Ok((host, mix)) => (json!(host), mix.as_ref().map(|m| json!({
            "route": m.route,
            "error": m.error,
            "mixing": m.mixing,
            "underruns": m.underruns,
            "jumps": m.jumps,
            "engine": m.engine,
        }))),
        Err(_) => (Value::Null, None),
    };
    Ok(json!({
        "installed": installed,
        "backend": status.backend,
        "app_capture": status.app_capture,
        "app_capture_why": status.app_capture_why,
        "build": status.build,
        "microphone": (!cfg.microphone.is_empty()).then(|| json!({
            "id": cfg.microphone,
            "name": cfg.microphone_name,
            "connected": connected,
        })),
        "channels": channels,
        "output": cfg.output,
        "cable": cfg.cable.as_ref().map(|c| json!({
            "id": c.playback,
            "name": c.name,
            "playback": { "id": c.playback, "name": c.playback_name },
            "recording": { "id": c.recording, "name": c.recording_name },
            "connected": cable_here(&c.playback),
        })),
        "cables": cable_list,
        "cables_offered": found.is_some(),
        "cables_error": found.as_ref().and_then(|f| f.as_ref().err()),
        "cable_status": status.cable,
        "stream_mix": { "state": state, "text": text },
        "ring": status.ring,
        "plugin": host,
        "plugin_mix": plugin_mix,
        "problem": status.problem,
        "pipewire": status.pipewire,
        "inputs": inputs,
        "outputs": outputs,
        "devices_error": listed.and_then(|l| l.error.clone()),
        "max_channels": MAX_CHANNELS,
        "max_name": MAX_NAME,
    }))
}

/// `GET /api/mixes`, also while the module isn't installed (`installed` false).
/// Other computers aren't told whether a program records the microphone now.
async fn get_mixes(State(s): St, peer: Option<Peer>) -> ApiResult {
    let listed = listed(&s).await?;
    let mut v = answer(&s, listed.as_ref()).await?;
    if from_this_pc(peer).is_err() {
        not_in_use(&mut v);
    }
    Ok(Json(v))
}

/// The tab's status without what tells whether a program records the microphone
/// now: "idle" (none does) reads as "added", and the plugin's and the ring's live
/// parts go.
fn not_in_use(v: &mut Value) {
    let idle = v["stream_mix"]["text"].as_str().and_then(|t| t.strip_suffix(" whenever a program records it (none does now)."));
    if let Some(added) = idle.map(|t| format!("{t}.")) {
        v["stream_mix"] = json!({ "state": "added", "text": added });
    }
    v["ring"] = Value::Null;
    v["plugin_mix"] = Value::Null;
    crate::micfx::not_live(&mut v["plugin"]);
}

/// `GET /api/mixes/levels`: each channel's meter and the stream mix's since the
/// last call, 0..1 on the devices' decibel scale. Not for other computers: the
/// mix holds the microphone.
async fn get_levels(State(s): St, peer: Option<Peer>) -> ApiResult {
    if !enabled(&lock(&s.config)) || from_this_pc(peer).is_err() {
        return Ok(Json(json!({ "channels": {}, "mix": 0.0 })));
    }
    let st = Arc::clone(&s);
    let levels = blocking(move || st.mixes.levels()).await?;
    Ok(Json(json!(levels)))
}

/// The programs with sound open, and which record the microphone.
async fn programs(s: &Arc<AppState>) -> Result<Vec<Program>, ApiError> {
    let st = Arc::clone(s);
    blocking(move || st.mixes.programs()).await
}

/// `GET /api/mixes/programs`: the programs a channel can be made of, Candela
/// left out, each with whether it plays now and whether it records the
/// microphone (then it can't be added). For this PC only: what runs and records
/// here stays here.
async fn get_programs(State(s): St, peer: Option<Peer>) -> ApiResult {
    from_this_pc(peer)?;
    if !enabled(&lock(&s.config)) {
        return Ok(Json(json!({ "programs": [] })));
    }
    let list: Vec<Program> = programs(&s).await?.into_iter().filter(|p| guard::check_program(&p.exe, &[]).is_ok()).collect();
    Ok(Json(json!({ "programs": list })))
}

/// Takes the levels moved in Windows before a change, so the change starts from them.
async fn windows_levels_first(s: &Arc<AppState>) -> Result<(), ApiError> {
    let st = Arc::clone(s);
    blocking(move || {
        take_windows_levels_now(&st);
    })
    .await
}

/// Saves the configuration and hands it to the engine, before the answer is
/// made: it shows the change taken.
async fn save_and_apply(s: &Arc<AppState>) -> Result<(), ApiError> {
    let st = Arc::clone(s);
    blocking(move || {
        st.save_config();
        apply_now(&st);
    })
    .await
}

/// `PATCH /api/mixes` with `{"microphone": id}`: the microphone the stream mix
/// goes out of (`""`: none), by the id the sound devices list it by; it must be
/// connected, and can't be one of the channels. With `{"output": "cable",
/// "cable"?: id}`: the stream mix goes into a virtual cable found on this PC
/// (by its playback end's id; without one, VB-CABLE or the first found), none
/// of whose ends may be a channel; `"microphone"`: out of the microphone again
/// (the cable is remembered). From this PC only.
async fn patch_mixes(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<Map<String, Value>>) -> ApiResult {
    gate(&s, peer)?;
    windows_levels_first(&s).await?;
    let mut mic = None;
    let mut output = None;
    let mut cable_id = None;
    for (key, value) in &body {
        match key.as_str() {
            "microphone" => {
                let id = value.as_str().ok_or_else(|| ApiError::bad("mixes.microphone must be a microphone's id, or \"\" for none"))?;
                if !id.is_empty() && !valid_id(id) {
                    return Err(ApiError::bad("mixes.microphone must be a microphone's id, as the sound devices list it"));
                }
                mic = Some(id.to_string());
            }
            "output" => {
                let o = serde_json::from_value::<Output>(value.clone())
                    .map_err(|_| ApiError::bad("mixes.output must be \"microphone\" or \"cable\""))?;
                output = Some(o);
            }
            "cable" => {
                let id = value.as_str().filter(|id| valid_id(id)).ok_or_else(|| {
                    ApiError::bad("mixes.cable must be the id of a virtual cable's playback end, as the sound devices list it")
                })?;
                cable_id = Some(id.to_string());
            }
            other => return Err(ApiError::bad(format!("unknown audio mixes setting {other:?}"))),
        }
    }
    if mic.is_none() && output.is_none() && cable_id.is_none() {
        return Err(ApiError::bad("mixes.microphone or mixes.output is missing: where the stream mix goes out of"));
    }
    if output.is_some() || cable_id.is_some() {
        set_output(&s, output, cable_id.as_deref()).await?;
    }
    let listed = listed(&s).await?;
    let Some(id) = mic else {
        save_and_apply(&s).await?;
        return Ok(Json(answer(&s, listed.as_ref()).await?));
    };
    let found = listed.as_ref().and_then(|l| l.list.inputs.iter().find(|d| d.id == id)).cloned();
    {
        let mut cfg = lock(&s.config);
        let mixes = &mut cfg.mixes;
        if id.is_empty() {
            mixes.microphone.clear();
            mixes.microphone_name.clear();
        } else {
            let name = match &found {
                Some(d) => d.name.clone(),
                None if id == mixes.microphone => mixes.microphone_name.clone(),
                None => return Err(ApiError::bad(format!("no microphone {id:?} is connected"))),
            };
            if let Some(c) = mixes.channels.iter().find(|c| guard::check_input(source_id(&c.source), &id).is_err() && c.source.kind() == "input") {
                return Err(ApiError::bad(guard::Refusal::TheMicrophone.message(&c.name, &name)));
            }
            mixes.microphone = id;
            mixes.microphone_name = name;
        }
    }
    save_and_apply(&s).await?;
    Ok(Json(answer(&s, listed.as_ref()).await?))
}

/// Sends the stream mix out of the microphone or into a virtual cable (the one
/// whose playback end is `cable`, else the one chosen before if it is still
/// there, else VB-CABLE or the first found); not saved yet.
async fn set_output(s: &Arc<AppState>, output: Option<Output>, cable: Option<&str>) -> Result<(), ApiError> {
    let want = output.unwrap_or_else(|| lock(&s.config).mixes.output);
    if want == Output::Microphone && cable.is_none() {
        lock(&s.config).mixes.output = Output::Microphone;
        return Ok(());
    }
    let Some(found) = cables(s).await? else {
        return Err(ApiError::bad("the stream mix can go into a virtual cable on Windows only"));
    };
    let found = found.map_err(|e| ApiError::bad(format!("the virtual cables can't be listed: {e}")))?;
    let before = lock(&s.config).mixes.cable.as_ref().map(|c| c.playback.clone());
    let chosen = match cable {
        Some(id) => match found.by_playback(id) {
            Some(c) if c.complete() => c,
            Some(c) => return Err(ApiError::bad(format!("{} has only one of its ends; reinstall it from VB-Audio", c.name))),
            None => return Err(ApiError::bad(format!("no virtual cable {id:?} is installed"))),
        },
        None => match before.as_deref().and_then(|id| found.by_playback(id)).filter(|c| c.complete()) {
            Some(c) => c,
            None => found.usable().next().ok_or_else(|| {
                ApiError::bad(format!(
                    "no virtual cable is installed: VB-CABLE comes from VB-Audio's page ({}), not from Candela",
                    candela_audio::cables::VB_CABLE_URL
                ))
            })?,
        },
    };
    let Some(choice) = choice_of(chosen) else {
        return Err(ApiError::bad(format!("{} has only one of its ends", chosen.name)));
    };
    let mut cfg = lock(&s.config);
    let mixes = &mut cfg.mixes;
    if want == Output::Cable
        && let Some(c) = mixes.channels.iter().find(|c| c.source.kind() != "app" && guard::check_cable(source_id(&c.source), Some(&choice)).is_err())
    {
        return Err(ApiError::bad(format!("{}: remove that channel first", guard::Refusal::TheCable.message(&c.name, ""))));
    }
    mixes.cable = Some(choice);
    mixes.output = want;
    Ok(())
}

/// The device id or program file a source names.
fn source_id(source: &Source) -> &str {
    match source {
        Source::App { exe } => exe,
        Source::Output { id } | Source::Input { id } => id,
    }
}

/// `POST /api/mixes/channels` with `{"source": …, "name"?: …}`: a new channel
/// (at most [`MAX_CHANNELS`]), its stream level full and, for a program, its
/// monitor level the program's Windows level now (adding it changes nothing
/// heard). Refused: Candela itself, a program that records the microphone, the
/// microphone itself, a source that is a channel already, one program's sound
/// where Windows can't capture it. From this PC only.
async fn post_channel(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<Map<String, Value>>) -> ApiResult {
    gate(&s, peer)?;
    windows_levels_first(&s).await?;
    let mut source = None;
    let mut name = None;
    for (key, value) in &body {
        match key.as_str() {
            "source" => {
                let wrong = || ApiError::bad(r#"mixes.source must be {"kind": "app", "exe": …}, {"kind": "output", "id": …} or {"kind": "input", "id": …}"#);
                source = Some(serde_json::from_value::<Source>(value.clone()).map_err(|_| wrong())?);
            }
            "name" => name = Some(valid_name(value)?),
            other => return Err(ApiError::bad(format!("unknown audio mixes channel setting {other:?}"))),
        }
    }
    let Some(mut source) = source else {
        return Err(ApiError::bad("mixes.source is missing: the program, output or input the channel's sound comes from"));
    };
    match &mut source {
        Source::App { exe } => {
            if !valid_exe(exe) {
                return Err(ApiError::bad("mixes.source.exe must be a program's file name, like spotify.exe"));
            }
            *exe = exe.to_lowercase();
        }
        Source::Output { id } | Source::Input { id } => {
            if !valid_id(id) {
                return Err(ApiError::bad("mixes.source.id must be a device's id, as the sound devices list it"));
            }
        }
    }
    let listed = listed(&s).await?;
    let (cfg, status) = {
        let st = Arc::clone(&s);
        let status = blocking(move || st.mixes.status()).await?;
        (lock(&s.config).mixes.clone(), status)
    };
    if cfg.channels.len() >= MAX_CHANNELS {
        return Err(ApiError::bad(format!("a mix has at most {MAX_CHANNELS} channels")));
    }
    if let Some(c) = cfg.channels.iter().find(|c| c.source.kind() == source.kind() && source_id(&c.source).eq_ignore_ascii_case(source_id(&source))) {
        return Err(ApiError::busy(format!("{} is a channel already", c.name)));
    }
    let recorded = cfg.recorded().1;
    let mic = if recorded.is_empty() { "the microphone" } else { recorded };
    if let Source::Output { id } | Source::Input { id } = &source
        && let Err(r) = guard::check_cable(id, cfg.to_cable())
    {
        let name = cfg.to_cable().map_or("The cable", |c| if c.playback.eq_ignore_ascii_case(id) { &c.playback_name } else { &c.recording_name });
        return Err(ApiError::bad(r.message(name, mic)));
    }
    let default_name = match &source {
        Source::App { exe } => {
            if let Err(r) = guard::check_program(exe, &[]) {
                return Err(ApiError::bad(r.message(exe, mic)));
            }
            if !status.app_capture {
                let why = status.app_capture_why.clone().unwrap_or_else(|| "one program's sound can't be captured here".into());
                return Err(ApiError::bad(why));
            }
            let programs = programs(&s).await?;
            let recorders: Vec<String> = programs.iter().filter(|p| p.records_microphone).map(|p| p.exe.clone()).collect();
            let program = programs.iter().find(|p| p.exe.eq_ignore_ascii_case(exe));
            let shown = program.map_or_else(|| exe.clone(), |p| p.name.clone());
            if let Err(r) = guard::check_program(exe, &recorders) {
                return Err(ApiError::bad(r.message(&shown, mic)));
            }
            shown
        }
        Source::Output { id } => match listed.as_ref().and_then(|l| l.list.outputs.iter().find(|d| d.id == *id)) {
            Some(d) => d.name.clone(),
            None => return Err(ApiError::bad(format!("no output {id:?} is connected"))),
        },
        Source::Input { id } => {
            let Some(d) = listed.as_ref().and_then(|l| l.list.inputs.iter().find(|d| d.id == *id)) else {
                return Err(ApiError::bad(format!("no input {id:?} is connected")));
            };
            if let Err(r) = guard::check_input(id, &cfg.microphone) {
                return Err(ApiError::bad(r.message(&d.name, &cfg.microphone_name)));
            }
            d.name.clone()
        }
    };
    let name: String = name.unwrap_or(default_name).chars().take(MAX_NAME).collect();
    let monitor = match &source {
        Source::App { exe } => {
            let st = Arc::clone(&s);
            let exe = exe.clone();
            blocking(move || st.mixes.monitor_now(&exe)).await?.unwrap_or_default()
        }
        _ => Fader::default(),
    };
    {
        let mut cfg = lock(&s.config);
        let mixes = &mut cfg.mixes;
        if mixes.channels.len() >= MAX_CHANNELS {
            return Err(ApiError::bad(format!("a mix has at most {MAX_CHANNELS} channels")));
        }
        let taken: Vec<&str> = mixes.channels.iter().map(|c| c.id.as_str()).collect();
        let id = mixes::channel_id(&name, &taken);
        mixes.channels.push(Channel { id, name, source, stream: Fader::default(), monitor });
    }
    save_and_apply(&s).await?;
    Ok(Json(answer(&s, listed.as_ref()).await?))
}

/// `PATCH /api/mixes/channels/{id}` with `"name"`, `"stream"` and/or
/// `"monitor"` (`{"level": 0..1, "muted": bool}`, either or both; a monitor
/// level only for a program's channel). From this PC only.
async fn patch_channel(
    State(s): St,
    peer: Option<Peer>,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Map<String, Value>>,
) -> ApiResult {
    gate(&s, peer)?;
    windows_levels_first(&s).await?;
    {
        let mut cfg = lock(&s.config);
        let Some(c) = cfg.mixes.channels.iter_mut().find(|c| c.id == id) else {
            return Err(ApiError::not_found(format!("no audio mixes channel {id:?}")));
        };
        let mut next = c.clone();
        for (key, value) in &body {
            match key.as_str() {
                "name" => next.name = valid_name(value)?,
                "stream" => next.stream = fader("stream", value, next.stream)?,
                "monitor" if !next.source.has_monitor() => {
                    return Err(ApiError::bad(format!(
                        "{} has no monitor level: only a program's channel has one (its Windows level)",
                        next.name
                    )));
                }
                "monitor" => next.monitor = fader("monitor", value, next.monitor)?,
                other => return Err(ApiError::bad(format!("unknown audio mixes channel setting {other:?}"))),
            }
        }
        *c = next;
    }
    save_and_apply(&s).await?;
    let listed = listed(&s).await?;
    Ok(Json(answer(&s, listed.as_ref()).await?))
}

/// `DELETE /api/mixes/channels/{id}`: the channel goes; a program's Windows level
/// goes back to what it was before Candela changed it (unless the user changed it
/// since). From this PC only.
async fn delete_channel(State(s): St, peer: Option<Peer>, Path(id): Path<String>) -> ApiResult {
    gate(&s, peer)?;
    windows_levels_first(&s).await?;
    {
        let mut cfg = lock(&s.config);
        let before = cfg.mixes.channels.len();
        cfg.mixes.channels.retain(|c| c.id != id);
        if cfg.mixes.channels.len() == before {
            return Err(ApiError::not_found(format!("no audio mixes channel {id:?}")));
        }
    }
    save_and_apply(&s).await?;
    let listed = listed(&s).await?;
    Ok(Json(answer(&s, listed.as_ref()).await?))
}

/// `candela --restore-mixes` (Candela's uninstaller runs it as the user, once
/// the service has stopped): puts back every program's Windows level Candela's
/// mixes changed, as the journal next to the settings holds them; prints what
/// it did. Windows; nothing is journaled elsewhere.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn restore_command() -> i32 {
    let path = Config::default_path().with_file_name(mixes::journal::FILE_NAME);
    for line in mixes::restore_journal(path) {
        println!("{line}");
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use candela_audio::mixes::RingStatus;

    #[test]
    fn other_computers_arent_told_whether_a_program_records_the_microphone() {
        let shown = |state: &str, text: &str| {
            let mut v = json!({
                "stream_mix": { "state": state, "text": text },
                "ring": { "reading": true },
                "plugin_mix": { "mixing": true },
                "plugin": { "state": "running", "processing": true },
            });
            not_in_use(&mut v);
            v
        };
        let idle = shown("idle", "Stream mix is added to Wave:3 whenever a program records it (none does now).");
        let added = shown("added", "Stream mix is added to Wave:3.");
        assert_eq!(idle, added);
        assert_eq!(added["stream_mix"], json!({ "state": "added", "text": "Stream mix is added to Wave:3." }));
        assert_eq!((&added["ring"], &added["plugin_mix"]), (&Value::Null, &Value::Null));
        assert_eq!(added["plugin"], json!({ "state": "running" }));
        // Other lines stay as they are.
        assert_eq!(shown("cable", "Stream mix plays into CABLE.")["stream_mix"]["state"], "cable");
    }

    fn host(state: &'static str) -> Host {
        let mut h = crate::micfx_host::demo::DemoHost::new().host("mic", false, None);
        h.state = state;
        h.added = state != "not_added";
        h
    }

    fn cfg(channels: usize) -> MixesConfig {
        MixesConfig {
            microphone: "mic".into(),
            microphone_name: "Microphone (Wave:3)".into(),
            channels: (0..channels)
                .map(|i| Channel {
                    id: format!("c{i}"),
                    name: format!("C{i}"),
                    source: Source::App { exe: "spotify.exe".into() },
                    stream: Fader::default(),
                    monitor: Fader::default(),
                })
                .collect(),
            ..MixesConfig::default()
        }
    }

    fn status(reading: bool) -> EngineStatus {
        EngineStatus {
            backend: "windows",
            app_capture: true,
            ring: RingStatus { route: if reading { "local" } else { "none" }, reading, ..RingStatus::default() },
            ..EngineStatus::default()
        }
    }

    #[test]
    fn the_stream_mix_says_where_it_goes_or_why_not() {
        let running = Ok((host("running"), None));
        assert_eq!(stream_mix(&cfg(1), &status(true), &running), ("added", "Stream mix is added to Microphone (Wave:3).".into()));
        assert_eq!(stream_mix(&cfg(1), &status(false), &running).0, "idle");
        assert_eq!(stream_mix(&cfg(0), &status(true), &running).0, "no_channels");
        assert_eq!(stream_mix(&MixesConfig::default(), &status(false), &running).0, "no_microphone");
        let (state, text) = stream_mix(&cfg(1), &status(false), &Ok((host("not_added"), None)));
        assert_eq!(state, "no_plugin");
        assert!(text.contains("isn't on Microphone (Wave:3)"), "{text}");
        assert_eq!(stream_mix(&cfg(1), &status(false), &Ok((host("not_loaded"), None))).0, "plugin_not_loaded");
        let (state, text) = stream_mix(&cfg(1), &status(false), &Err("Not available on Linux yet"));
        assert_eq!(state, "no_plugin");
        assert!(text.ends_with("Not available on Linux yet."), "{text}");
        // The plugin tried both ways to the ring and said why neither worked.
        let refused = MixStatus { route: "none".into(), error: "0x80070005 Access is denied.".into(), ..MixStatus::default() };
        let (state, text) = stream_mix(&cfg(1), &status(false), &Ok((host("running"), Some(refused))));
        assert_eq!(state, "unreachable");
        assert!(text.contains("Access is denied"), "{text}");
        // Linux: the PipeWire plan isn't connected yet.
        let linux = EngineStatus { backend: "pipewire", problem: Some("not built yet".into()), ..EngineStatus::default() };
        assert_eq!(stream_mix(&cfg(1), &linux, &running), ("unavailable", "not built yet".into()));
    }

    #[test]
    fn into_a_cable_the_line_says_where_programs_record_it() {
        use candela_audio::mixes::CableStatus;
        let mut mixes = cfg(1);
        mixes.output = Output::Cable;
        mixes.cable = Some(CableChoice {
            name: "VB-CABLE".into(),
            playback: "out".into(),
            playback_name: "CABLE Input (VB-Audio Virtual Cable)".into(),
            recording: "in".into(),
            recording_name: "CABLE Output (VB-Audio Virtual Cable)".into(),
        });
        let no_plugin = Err("Not available on Linux yet");
        let mut st = status(false);
        st.cable = Some(CableStatus { state: "running", voice: "running", ..CableStatus::default() });
        let (state, text) = stream_mix(&mixes, &st, &no_plugin);
        assert_eq!(state, "cable", "the plugin isn't needed");
        assert_eq!(text, "Stream mix plays into VB-CABLE: programs record it from CABLE Output (VB-Audio Virtual Cable).");
        st.cable = Some(CableStatus { state: "running", voice: "waiting", voice_why: Some("Microphone (Wave:3) isn't connected".into()), ..CableStatus::default() });
        assert!(stream_mix(&mixes, &st, &no_plugin).1.ends_with("Your voice isn't in it: Microphone (Wave:3) isn't connected."));
        st.cable = Some(CableStatus { state: "waiting", ..CableStatus::default() });
        assert_eq!(stream_mix(&mixes, &st, &no_plugin).0, "no_cable");
        st.cable = Some(CableStatus { state: "failed", why: Some("playing into the cable: refused".into()), ..CableStatus::default() });
        assert_eq!(stream_mix(&mixes, &st, &no_plugin).0, "failed");
        // Resting while nothing records the cable's other end: not a missing cable.
        st.cable = Some(CableStatus { state: "resting", ..CableStatus::default() });
        assert_eq!(
            stream_mix(&mixes, &st, &no_plugin),
            ("idle", "Stream mix goes into VB-CABLE whenever a program records it from CABLE Output (VB-Audio Virtual Cable) (none does now).".to_string())
        );
        // Chosen but sent out of the microphone: the microphone's line again.
        mixes.output = Output::Microphone;
        assert_eq!(stream_mix(&mixes, &st, &no_plugin).0, "no_plugin");
        // Into the cable with nothing to play.
        let mut empty = MixesConfig { output: Output::Cable, cable: mixes.cable.clone(), ..MixesConfig::default() };
        st.cable = Some(CableStatus { state: "running", voice: "none", ..CableStatus::default() });
        assert_eq!(stream_mix(&empty, &st, &no_plugin).0, "no_channels");
        empty.microphone = "mic".into();
        assert!(empty.runs() && empty.recorded().0 == "in");
    }

    #[test]
    fn a_level_set_in_windows_becomes_the_monitor_level() {
        let mut mixes = cfg(1);
        let mut st = status(true);
        st.channels.push(ChannelStatus {
            id: "c0".into(),
            state: "running",
            monitor_from_windows: Some(Fader::new(0.25, false)),
            ..ChannelStatus::default()
        });
        assert!(adopt_windows_levels(&mut mixes, &st));
        assert_eq!(mixes.channels[0].monitor, Fader::new(0.25, false));
        assert!(!adopt_windows_levels(&mut mixes, &st), "only once");
    }

    #[test]
    fn a_level_moved_in_windows_is_kept_without_the_page_across_a_stop_and_a_start() {
        let dir = std::env::temp_dir().join(format!("candela-mixes-windows-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("config.json");
        let mut config = Config { modules: Some(vec![crate::modules::MICFX.into()]), ..Config::default() };
        config.mixes = cfg(1);
        config.ensure_profiles();
        let overrides = crate::config::Overrides { demo: true, no_hid: true, ..Default::default() };
        let state = AppState::new(config, path.clone(), overrides);
        let mut st = status(true);
        st.channels.push(ChannelStatus { id: "c0".into(), state: "running", monitor_from_windows: Some(Fader::new(0.25, false)), ..ChannelStatus::default() });
        let mut still = Still::default();
        let t0 = Instant::now();
        // Moving: not yet.
        assert!(!take_windows_levels(&state, &still.settled(st.clone(), t0)));
        st.channels[0].monitor_from_windows = Some(Fader::new(0.2, false));
        assert!(!take_windows_levels(&state, &still.settled(st.clone(), t0 + STILL)), "it moved again");
        // Still for a few seconds: taken and saved, though nobody asked for the page.
        assert!(take_windows_levels(&state, &still.settled(st.clone(), t0 + STILL * 2)));
        drop(state);
        // Stopped and started again: the user's level.
        let saved: Config = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved.mixes.channels[0].monitor, Fader::new(0.2, false));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn requests_are_checked() {
        assert!(valid_exe("spotify.exe") && valid_exe("Code - Insiders.exe"));
        for bad in ["", " spotify.exe", "C:\\x.exe", "a/b.exe", "x\u{7}.exe"] {
            assert!(!valid_exe(bad), "{bad:?}");
        }
        assert_eq!(fader("stream", &json!({"level": 0.5}), Fader::default()).unwrap(), Fader::new(0.5, false));
        assert_eq!(fader("stream", &json!({"muted": true}), Fader::default()).unwrap(), Fader::new(1.0, true));
        for bad in [json!({"level": 1.5}), json!({"level": "x"}), json!({"muted": 1}), json!({"gain": 1}), json!(3)] {
            assert!(fader("stream", &bad, Fader::default()).is_err(), "{bad}");
        }
        assert_eq!(valid_name(&json!("  Game  ")).unwrap(), "Game");
        assert!(valid_name(&json!("")).is_err() && valid_name(&json!("x".repeat(65))).is_err());
    }
}
