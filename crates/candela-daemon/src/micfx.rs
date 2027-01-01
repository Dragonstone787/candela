//! Candela's own audio effects (the Audio effects module, Modules → Audio, and
//! each device's page on the Audio page, under Devices): for
//! every microphone an input gain, click removal, noise removal (RNNoise, or
//! DeepFilterNet for stronger removal), a noise gate, an equaliser, a compressor
//! and a limiter; for every output (speakers,
//! headphones) an equaliser, a compressor and a limiter; built in
//! `candela-micfx`. They run in Candela's audio plugin (`crates/candela-apo`, set
//! up by `micfx_host`): on Windows, an audio processing object that Windows'
//! audio engine runs on the microphones and the outputs the user puts it on, so
//! every app's recording from them, and every app's sound played to them
//! (outputs are experimental), passes through the effects. The service keeps the
//! settings, writes each device's where its plugin reads them
//! (`candela_micfx::file`'s format), shows what the plugin reports, and starts
//! the plugin's jobs (Windows asks for permission) when the user presses the
//! window's buttons, and only then. Nothing here opens a sound device or runs an
//! effect.
//!
//! - **The module.** Optional, like Wave Link (`modules.rs`): until it is
//!   installed a device's page only points to it, no device is listed for it
//!   and the routes but `GET` answer 404 ([`NOT_INSTALLED`]). Removing it keeps
//!   the settings for when it is installed again, and turns the effects off in the
//!   plugin (which stays on its devices until removed in the window, or by
//!   Candela's uninstaller).
//! - **Remembered** in the configuration (`micfx` for microphones,
//!   `micfx_outputs` for outputs), by the id the sound devices list the device by
//!   (`GET /api/audio/devices`): its name when it was last listed, whether its
//!   effects are on, and their settings (a microphone's the "Clean voice"
//!   preset's until changed, an output's "Flat"). Devices that aren't connected
//!   keep theirs. A microphone's settings from before the equaliser's list of
//!   bands (0.1.19-beta.7) read as the same four bands; those from before the
//!   input gain (0.1.19-beta.8 and earlier, with a gain after the limiter) keep
//!   their loudness (`candela_micfx::Settings`).
//! - **The plugin** (Windows): each device's settings go to it on every change,
//!   at start and when the module is installed or removed, written as the user (no
//!   permission prompt) once the plugin is on that device; the window shows its
//!   state on each device (`plugin`, see `micfx_host::Host`), with whether the
//!   microphone's sound arrives clipped. An output's effects
//!   turned off are its bypass: the plugin passes its sound on untouched.
//! - **The demo** (demo mode with made-up sound devices): a pretended plugin
//!   takes the buttons (`micfx_host::demo`), on outputs too, and touches nothing.
//!
//! Routes (see "Audio effects" in docs/develop/api/audio-effects.md):
//!
//! - `GET /api/micfx`: whether the module is installed, whether the effects can
//!   run here (`host`), the microphones and the outputs with their settings and the
//!   plugin's state on them, the presets and every value's limits (an output's
//!   where they differ: `output_limits`).
//! - `PATCH /api/micfx` (this PC only): `{"microphone": id}` or `{"output": id}`
//!   with `"enabled"`, `"preset"`, a microphone's `"noise_strength"` (`off`,
//!   `low`, `medium`, `high`) and/or some of the `"settings"`, for that device.
//!   Each microphone says which strength its noise removal is (`noise_strength`,
//!   `custom` for any other mode and reduction, which stay the exact setting).
//!   A connected microphone's `"muted"` turns its own mute switch in Windows,
//!   which `GET` reads each time it is asked (`muted`; nothing polls it).
//! - `DELETE /api/micfx/saved` (this PC only) with `{"name"}`: forgets a saved
//!   preset (see **Saved presets** below).
//! - `POST /api/micfx/plugin` (this PC only, Windows): `{"microphone": id,
//!   "action": "add" | "remove" | "allow_unsigned"}` or `{"output": id, …}`:
//!   Candela's audio plugin on or off that microphone or output, or Windows'
//!   protected audio relaxed so it can load.
//! - `/api/micfx/test-recording` (this PC only): a five-second test recording
//!   from a microphone, after its effects (and with them off, to compare), or,
//!   without the plugin on it, plain: without Candela's effects; to play on an
//!   output or in the page (`micfx_test.rs`).
//!
//! **Saved presets** (`micfx_saved` in the configuration): settings saved under
//! a name of the user's, for an output or for a microphone, made by "Import
//! from other programs" (`audio_import`) from another program's equaliser. Each
//! holds only the settings it changes (as `PATCH /api/micfx`'s `settings`), and
//! may switch the device's effects off (`enabled`). `GET /api/micfx` lists them
//! (`saved`), also while the module isn't installed; a device's page applies
//! one with the usual `PATCH`, so nothing changes until the user applies it.
//!
//! Whether a microphone's noise removal really works is in its plugin state
//! (`plugin.noise_health`, `micfx_host::NoiseHealth`): the plugin's own watch,
//! which rebuilds what stopped working, and the service's check that the plugin
//! runs the noise removal the settings ask for (`micfx_host::expect_noise`).

use crate::config::Config;
use crate::micfx_host::ids::Flow;
use crate::micfx_host::plan::{Code, Endpoint};
use crate::micfx_host::{self, Job, Outcome, demo};
use crate::state::{AppState, lock};
use crate::web::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc};
use axum::extract::State;
use axum::routing::{get, post};
use axum::{Json, Router};
use candela_audio::{AudioDevice, DeviceSnapshot};
use candela_micfx::eq::{LEGACY_NAMES, MAX_BANDS};
use candela_micfx::settings::{LIMITS, LOW_CUT_HZ, Limit, OUTPUT_LIMITS};
use candela_micfx::settings::NoiseStrength;
use candela_micfx::{NoiseMode, OutputPreset, OutputSettings, Preset, Settings};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

/// The most saved presets kept.
pub const MAX_SAVED: usize = 64;
/// The longest name of a saved preset.
pub const MAX_SAVED_NAME: usize = 64;

/// What the routes but `GET` answer while the module isn't installed.
pub const NOT_INSTALLED: &str = "the Audio effects module is off (Modules page)";
/// The most microphones remembered.
pub const MAX_MICROPHONES: usize = 64;
/// The most outputs remembered.
pub const MAX_OUTPUTS: usize = 64;
/// The longest device id taken (Windows' endpoint ids are about 55 characters).
const MAX_ID: usize = 512;

/// One microphone's effects, as the configuration keeps them (`micfx`, by the id
/// the sound devices list it by).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Microphone {
    /// Its name when it was last listed, to show it by while it isn't connected.
    pub name: String,
    /// Whether its effects are on.
    pub enabled: bool,
    /// The effects' settings.
    pub settings: Settings,
}

/// One output's effects, as the configuration keeps them (`micfx_outputs`, by
/// the id the sound devices list it by).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Output {
    /// Its name when it was last listed.
    pub name: String,
    /// Whether its effects are on.
    pub enabled: bool,
    /// The effects' settings.
    pub settings: OutputSettings,
}

/// Settings saved under a name for an output or a microphone (see the module's
/// **Saved presets**): applied over a device's own when the user chooses so.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    pub name: String,
    /// For an output (else for a microphone).
    pub output: bool,
    /// Where it came from, in words ("Equalizer APO: C:\…\config.txt").
    #[serde(default)]
    pub from: String,
    /// The device it was made for, by the sound devices' id; any device of its
    /// kind can take it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// The settings it changes, as `PATCH /api/micfx`'s `settings`.
    #[serde(default)]
    pub settings: Map<String, Value>,
    /// Switches the device's effects on or off, when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
}

impl Saved {
    /// Whether its settings are ones an output's (or a microphone's) take,
    /// within their limits: merged over the defaults and checked as a `PATCH`
    /// would be.
    pub fn check(&self) -> Result<(), String> {
        let wrong = |e: ApiError| e.message().to_string();
        if self.output {
            patched_output(&OutputSettings::default(), &self.settings).map(|_| ()).map_err(wrong)
        } else {
            patched(&Settings::default(), &self.settings).map(|_| ()).map_err(wrong)
        }
    }
}

/// `DELETE /api/micfx/saved` with `{"name"}`: forgets that saved preset.
async fn delete_saved(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<Map<String, Value>>) -> ApiResult {
    from_this_pc(peer)?;
    let name = body.get("name").and_then(Value::as_str).ok_or_else(|| ApiError::bad("micfx.name is missing: the saved preset to forget"))?.to_string();
    {
        let mut cfg = lock(&s.config);
        let before = cfg.micfx_saved.len();
        cfg.micfx_saved.retain(|p| p.name != name);
        if cfg.micfx_saved.len() == before {
            return Err(ApiError::not_found(format!("no saved preset {name:?}")));
        }
    }
    let st = Arc::clone(&s);
    blocking(move || st.save_config()).await?;
    let listed = listed(&s).await?;
    Ok(Json(answer(&s, listed.as_ref()).await?))
}

/// Whether the Audio effects module is installed: the switch the page and the
/// routes follow.
pub fn enabled(cfg: &Config) -> bool {
    crate::modules::installed(cfg, crate::modules::MICFX)
}

/// Whether the settings use the effects already: a microphone with its effects on
/// or its settings changed from Clean voice (see `modules::used`).
pub fn used(mics: &BTreeMap<String, Microphone>) -> bool {
    mics.values().any(|m| m.enabled || m.settings != Settings::default())
}

/// Which kind of device a request names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Microphone,
    Output,
}

impl Kind {
    /// Its key in a request, and its word in messages.
    fn key(self) -> &'static str {
        match self {
            Kind::Microphone => "microphone",
            Kind::Output => "output",
        }
    }

    /// The devices of this kind in a list.
    fn of(self, snap: &DeviceSnapshot) -> &[AudioDevice] {
        match self {
            Kind::Microphone => &snap.list.inputs,
            Kind::Output => &snap.list.outputs,
        }
    }

    /// The plugin's word for it: a capture or a render endpoint.
    fn flow(self) -> Flow {
        match self {
            Kind::Microphone => Flow::Capture,
            Kind::Output => Flow::Render,
        }
    }
}

/// Device `id` as the plugin knows it: a Windows endpoint of the request's kind
/// (a capture endpoint for a microphone, a render endpoint for an output);
/// `None` for any other id, the demo's made-up ones included.
pub(crate) fn endpoint_of(kind: Kind, id: &str) -> Option<Endpoint> {
    Endpoint::parse(id).filter(|e| e.flow() == kind.flow())
}

/// Whether the effects can run on this PC (Windows, through Candela's audio
/// plugin on the microphones and outputs the user chooses), why not, whether one
/// of the plugin's jobs runs now (`busy`), and whether outputs take the plugin
/// (`outputs`, and why not: wherever the plugin runs, it runs on both); in the
/// demo, that the plugin is pretended (`demo`, `status`).
fn host(s: &AppState) -> Value {
    if let Some(demo) = &s.micfx_demo {
        return json!({ "available": true, "why": null, "busy": demo.busy(), "outputs": true, "outputs_why": null, "demo": true, "status": demo::STATUS });
    }
    match micfx_host::available() {
        Ok(()) => json!({ "available": true, "why": null, "busy": micfx_host::busy(), "outputs": true, "outputs_why": null, "demo": false, "status": null }),
        Err(why) => json!({ "available": false, "why": why, "busy": false, "outputs": false, "outputs_why": why, "demo": false, "status": null }),
    }
}

/// `v` as JSON with its `f32`s as written (0.71, not 0.7099999785423279).
fn tidy<T: Serialize>(v: &T) -> Value {
    serde_json::to_string(v).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or(Value::Null)
}

/// A device as the page lists it: listed now (`connected`) or remembered, its
/// effects, and the plugin's state on it (`null` where there is no plugin).
fn device(id: &str, listed: Option<&AudioDevice>, name: &str, enabled: bool, settings: Value, preset: Option<&str>, plugin: Option<&Value>) -> Value {
    json!({
        "id": id,
        "name": listed.map_or(name, |d| d.name.as_str()),
        "connected": listed.is_some(),
        "default": listed.is_some_and(|d| d.default),
        "enabled": enabled,
        "settings": settings,
        "preset": preset,
        "plugin": plugin,
    })
}

/// The plugin's state on each microphone and each output, by id, and each
/// connected microphone's mute switch in Windows ([`mutes`]); `held`: the ones hold
/// to talk mutes while its key is up.
#[derive(Default)]
struct Plugins {
    microphones: BTreeMap<String, Value>,
    outputs: BTreeMap<String, Value>,
    muted: BTreeMap<String, bool>,
    held: Vec<String>,
}

/// When the service last wrote each microphone's settings for its plugin
/// (milliseconds since 1970), for the check that the plugin took them.
static SENT: Mutex<BTreeMap<String, u64>> = Mutex::new(BTreeMap::new());

/// The devices a game profile's preset runs on now in place of their own
/// settings ([`overlay`]), by kind (output or not) and id: the preset's id.
static OVERLAYS: Mutex<BTreeMap<(bool, String), String>> = Mutex::new(BTreeMap::new());

/// Serialises the writes of settings for the plugin: each writes what the
/// configuration has when its turn comes, so two quick changes can't reach the
/// plugin in the wrong order (the older one last).
static WRITING: Mutex<()> = Mutex::new(());

/// The game profile's preset that runs on device `id` now, if one does.
fn overlaid(output: bool, id: &str) -> Option<String> {
    OVERLAYS.lock().unwrap_or_else(PoisonError::into_inner).get(&(output, id.to_string())).cloned()
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// A microphone's noise strength as the API names it: `custom` when its mode
/// and reduction are none of the four.
fn strength_id(s: &Settings) -> &'static str {
    s.noise.strength().map_or("custom", NoiseStrength::id)
}

/// The noise remover the plugin runs for a microphone's settings, in its words.
fn noise_word(mic: &Microphone) -> &'static str {
    let s = &mic.settings;
    match s.noise.mode {
        _ if !mic.enabled || s.noise.reduction_db < 0.5 => "off",
        NoiseMode::Off => "off",
        NoiseMode::Light => "light",
        NoiseMode::Strong => "strong",
    }
}

/// The plugin's state on the microphones `mics` and the outputs `outputs`: on
/// Windows' capture and render endpoints where the plugin is available (registry
/// values read as the user, in the background); the pretended plugin's on every
/// device in the demo. Empty elsewhere.
async fn plugins(s: &Arc<AppState>, mics: Vec<String>, outputs: Vec<String>) -> Result<Plugins, ApiError> {
    if let Some(demo) = &s.micfx_demo {
        let kept = lock(&s.config).micfx.clone();
        let microphones = mics
            .into_iter()
            .map(|id| {
                let m = kept.get(&id).cloned().unwrap_or_default();
                let mut h = demo.host(&id, false, Some(noise_word(&m)));
                h.input_gain_db = h.processing.then(|| micfx_host::demo::gain_db(&m.settings.input_gain));
                (id, json!(h))
            })
            .collect();
        let outputs = outputs.into_iter().map(|id| (id.clone(), json!(demo.host(&id, true, None)))).collect();
        return Ok(Plugins { microphones, outputs, ..Plugins::default() });
    }
    if micfx_host::available().is_err() {
        return Ok(Plugins::default());
    }
    let kept = lock(&s.config).micfx.clone();
    let st = Arc::clone(s);
    blocking(move || {
        let sent = SENT.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let states = |kind: Kind, ids: Vec<String>| -> BTreeMap<String, Value> {
            ids.into_iter()
                .filter_map(|id| {
                    let e = endpoint_of(kind, &id)?;
                    let seen = micfx_host::observe(&e);
                    let mut state = micfx_host::host(&seen, micfx_host::last_result(&id).as_ref());
                    if kind == Kind::Microphone {
                        // A comparison take runs it untouched on purpose.
                        let wanted = kept.get(&id).is_some_and(|m| m.enabled && m.settings.noise.on()) && !bypassing(&st, &id);
                        micfx_host::expect_noise(&mut state, &seen, wanted, sent.get(&id).copied());
                    }
                    Some((id, json!(state)))
                })
                .collect()
        };
        Plugins { microphones: states(Kind::Microphone, mics), outputs: states(Kind::Output, outputs), ..Plugins::default() }
    })
    .await
}

/// The microphones `ids`' own mute switches in Windows, read now: the page
/// asks, nothing polls them. The demo's pretended switches; none where they
/// can't be read (a microphone left out is unknown).
async fn mutes(s: &Arc<AppState>, ids: Vec<String>) -> Result<BTreeMap<String, bool>, ApiError> {
    if let Some(demo) = &s.micfx_demo {
        return Ok(ids.into_iter().map(|id| {
            let m = demo.muted(&id);
            (id, m)
        }).collect());
    }
    if ids.is_empty() || !candela_audio::microphones_supported() {
        return Ok(BTreeMap::new());
    }
    blocking(move || candela_audio::microphones_muted(&ids)).await
}

/// Turns connected microphone `id`'s own mute switch in Windows (the demo's
/// pretended one). Nothing is saved: it is Windows' switch.
async fn set_muted(s: &Arc<AppState>, id: &str, muted: bool) -> Result<(), ApiError> {
    if let Some(demo) = &s.micfx_demo {
        demo.set_muted(id, muted);
        return Ok(());
    }
    let id = id.to_string();
    blocking(move || candela_audio::mute_microphone(&id, muted)).await?.map_err(ApiError::bad)
}

/// The plugin's state on microphone `id` as `GET /api/micfx` has it (`plugin`);
/// `None` where there is no plugin.
pub(crate) async fn microphone_plugin(s: &Arc<AppState>, id: &str) -> Result<Option<Value>, ApiError> {
    Ok(plugins(s, vec![id.to_string()], Vec::new()).await?.microphones.remove(id))
}

/// Whether microphone `id`'s effects are off for a moment on purpose: a
/// comparison take, or "Set up by measuring" (`micfx_measure.rs`), records it
/// untouched.
pub(crate) fn bypassing(state: &AppState, id: &str) -> bool {
    state.micfx_test.bypassing(id) || state.micfx_measure.bypassing(id)
}

/// The page's status ([`view`]) with the plugin's state on each device.
async fn answer(s: &Arc<AppState>, listed: Option<&DeviceSnapshot>) -> Result<Value, ApiError> {
    let mut mics = Vec::new();
    let mut outputs = Vec::new();
    let mut connected = Vec::new();
    {
        let cfg = lock(&s.config);
        if enabled(&cfg) {
            if let Some(snap) = listed {
                connected.extend(snap.list.inputs.iter().map(|d| d.id.clone()));
                mics.extend(snap.list.inputs.iter().map(|d| d.id.clone()));
                outputs.extend(snap.list.outputs.iter().map(|d| d.id.clone()));
            }
            mics.extend(cfg.micfx.keys().cloned());
            outputs.extend(cfg.micfx_outputs.keys().cloned());
        }
    }
    for ids in [&mut mics, &mut outputs] {
        ids.sort();
        ids.dedup();
    }
    let mut plugins = plugins(s, mics, outputs).await?;
    plugins.muted = mutes(s, connected).await?;
    let st = Arc::clone(s);
    plugins.held = blocking(move || st.microphone.holds()).await?;
    Ok(view(s, listed, &plugins))
}

/// The page's status: whether the module is installed, the host, the
/// microphones and the outputs (those listed now, then those remembered that
/// aren't) with the plugin's state on them (`plugins`), the presets and every
/// value's limits. Devices only while the module is installed. A microphone
/// says whether it is muted in Windows (`muted`, `null` where that isn't known),
/// whether hold to talk mutes it while its key is up (`hold_to_talk`), and whether
/// it is connected by Bluetooth (`bluetooth`), where Windows hands it over at a
/// rate the noise removal can't take.
fn view(state: &AppState, listed: Option<&DeviceSnapshot>, plugins: &Plugins) -> Value {
    let (installed, mics, outs, saved) = {
        let cfg = lock(&state.config);
        (enabled(&cfg), cfg.micfx.clone(), cfg.micfx_outputs.clone(), cfg.micfx_saved.clone())
    };
    let mut microphones = Vec::new();
    let mut outputs = Vec::new();
    let mut devices_error = None;
    if installed {
        let inputs = listed.map(|snap| snap.list.inputs.as_slice()).unwrap_or_default();
        let mic = |id: &str, d: Option<&AudioDevice>, m: &Microphone| {
            let mut v = device(id, d, &m.name, m.enabled, tidy(&m.settings), m.settings.preset().map(Preset::id), plugins.microphones.get(id));
            v["noise_strength"] = json!(strength_id(&m.settings));
            v["profile_preset"] = json!(overlaid(false, id));
            v["muted"] = json!(plugins.muted.get(id));
            v["hold_to_talk"] = json!(plugins.held.iter().any(|h| h == id));
            v["bluetooth"] = json!(d.is_some_and(|d| d.hardware.bluetooth));
            v
        };
        for d in inputs {
            microphones.push(mic(&d.id, Some(d), &mics.get(&d.id).cloned().unwrap_or_default()));
        }
        for (id, m) in mics.iter().filter(|(id, _)| !inputs.iter().any(|d| d.id == **id)) {
            microphones.push(mic(id, None, m));
        }
        let listed_outputs = listed.map(|snap| snap.list.outputs.as_slice()).unwrap_or_default();
        let output = |id: &str, d: Option<&AudioDevice>, o: &Output| {
            let mut v = device(id, d, &o.name, o.enabled, tidy(&o.settings), o.settings.preset().map(OutputPreset::id), plugins.outputs.get(id));
            v["profile_preset"] = json!(overlaid(true, id));
            v
        };
        for d in listed_outputs {
            outputs.push(output(&d.id, Some(d), &outs.get(&d.id).cloned().unwrap_or_default()));
        }
        for (id, o) in outs.iter().filter(|(id, _)| !listed_outputs.iter().any(|d| d.id == **id)) {
            outputs.push(output(id, None, o));
        }
        devices_error = match listed {
            Some(snap) => snap.error.clone(),
            None => Some("the sound devices are still being listed".to_string()),
        };
    }
    let presets: Vec<Value> = Preset::ALL.iter().map(|p| json!({ "id": p.id(), "name": p.name() })).collect();
    let strengths: Vec<Value> = NoiseStrength::ALL
        .iter()
        .map(|st| {
            let r = st.removal();
            json!({
                "id": st.id(),
                "name": st.name(),
                "mode": r.map_or(NoiseMode::Off, |r| r.mode),
                "reduction_db": r.map(|r| r.reduction_db),
                "pause_db": r.map(|r| r.pause_db),
                "expand_db": r.map(|r| r.expand_db),
            })
        })
        .collect();
    let output_presets: Vec<Value> = OutputPreset::ALL.iter().map(|p| json!({ "id": p.id(), "name": p.name() })).collect();
    let limits: BTreeMap<&str, _> = LIMITS.iter().map(|(path, l)| (*path, l)).collect();
    json!({
        "installed": installed,
        "host": host(state),
        "microphones": microphones,
        "outputs": outputs,
        "devices_error": devices_error,
        "presets": presets,
        "noise_strengths": tidy(&strengths),
        "output_presets": output_presets,
        "limits": tidy(&limits),
        "output_limits": tidy(&output_limits()),
        "low_cut_hz": LOW_CUT_HZ,
        "max_bands": MAX_BANDS,
        "saved": saved,
    })
}

/// Every value's limits on an output: a microphone's, but where an output's
/// differ (the gain and the equaliser's bands, which the plugin clamps there).
fn output_limits() -> BTreeMap<&'static str, &'static Limit> {
    LIMITS.iter().chain(OUTPUT_LIMITS).map(|(path, l)| (*path, l)).collect()
}

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/micfx", get(get_micfx).patch(patch_micfx))
        .route("/api/micfx/plugin", post(post_plugin))
        .route("/api/micfx/saved", axum::routing::delete(delete_saved))
        .merge(crate::micfx_test::routes())
        .merge(crate::micfx_who::routes())
        .merge(crate::micfx_measure::routes())
}

/// Microphone `id`'s settings where Candela's audio plugin on it reads them
/// (`candela_micfx::file`'s text, written as the user), if the plugin is on it;
/// the effects off while the module isn't installed (`installed`). Blocking: a
/// registry value.
fn write_plugin_settings(id: &str, mic: &Microphone, installed: bool) {
    let Some(e) = endpoint_of(Kind::Microphone, id) else {
        return;
    };
    if micfx_host::available().is_err() || !micfx_host::added(&e) {
        return;
    }
    let text = candela_micfx::file::render(id, &mic.name, mic.enabled && installed, &mic.settings);
    match micfx_host::write_settings(&e, &text) {
        Ok(()) => {
            SENT.lock().unwrap_or_else(PoisonError::into_inner).insert(id.to_string(), now_ms());
        }
        Err(err) => tracing::warn!("audio effects: the settings of {id:?} didn't reach Candela's audio plugin: {err}"),
    }
}

/// Microphone `id`'s settings from the configuration to its plugin, its effects
/// off for now with `bypass` (a test recording's comparison take; written back
/// without it after). Blocking: a registry value.
pub(crate) fn resend_microphone(state: &AppState, id: &str, bypass: bool) {
    let (installed, mic) = {
        let cfg = lock(&state.config);
        (enabled(&cfg), cfg.micfx.get(id).cloned().unwrap_or_default())
    };
    let mic = Microphone { enabled: mic.enabled && !bypass, ..mic };
    let _turn = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
    write_plugin_settings(id, &mic, installed);
}

/// Output `id`'s settings where Candela's audio plugin on it reads them
/// (`candela_micfx::file`'s output file, written as the user, in the plugin's
/// own `Settings` key for outputs), if the plugin is on it; the effects off, which
/// the plugin takes as its bypass, while the module isn't installed
/// (`installed`). Blocking: a registry value.
fn write_output_settings(id: &str, output: &Output, installed: bool) {
    let Some(e) = endpoint_of(Kind::Output, id) else {
        return;
    };
    if micfx_host::available().is_err() || !micfx_host::added(&e) {
        return;
    }
    let text = candela_micfx::file::render_output(id, &output.name, output.enabled && installed, &output.settings);
    if let Err(err) = micfx_host::write_settings(&e, &text) {
        tracing::warn!("audio effects: the settings of output {id:?} didn't reach Candela's audio plugin: {err}");
    }
}

/// One device's settings on their way to the plugin.
enum Write {
    Microphone(String, Microphone),
    Output(String, Output),
}

impl Write {
    fn write(&self, installed: bool) {
        let _turn = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        match self {
            Write::Microphone(id, m) => write_plugin_settings(id, m, installed),
            Write::Output(id, o) => write_output_settings(id, o, installed),
        }
    }

    /// The device's own settings as the configuration has them when its turn
    /// comes (not as they were when the change was made), unless a game
    /// profile's preset runs on it; the effects off while the module isn't
    /// installed.
    fn write_latest(state: &AppState, output: bool, id: &str) {
        let _turn = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        if overlaid(output, id).is_some() {
            return;
        }
        let cfg = lock(&state.config);
        let installed = enabled(&cfg);
        let w = if output {
            Write::Output(id.to_string(), cfg.micfx_outputs.get(id).cloned().unwrap_or_default())
        } else {
            let mut m = cfg.micfx.get(id).cloned().unwrap_or_default();
            // A comparison take runs it untouched until it's done.
            m.enabled &= !bypassing(state, id);
            Write::Microphone(id.to_string(), m)
        };
        drop(cfg);
        match &w {
            Write::Microphone(id, m) => write_plugin_settings(id, m, installed),
            Write::Output(id, o) => write_output_settings(id, o, installed),
        }
    }
}

/// Every remembered device's settings where its plugin reads them, the effects
/// off while the module isn't installed: at start, and when the module is
/// installed or removed. In the background; nothing where there is no plugin.
pub fn sync(state: &Arc<AppState>) {
    if micfx_host::available().is_err() {
        return;
    }
    let devices: Vec<(bool, String)> = {
        let cfg = lock(&state.config);
        cfg.micfx.keys().map(|id| (false, id.clone())).chain(cfg.micfx_outputs.keys().map(|id| (true, id.clone()))).collect()
    };
    let st = Arc::clone(state);
    let spawned = std::thread::Builder::new().name("micfx-plugin".into()).spawn(move || {
        for (output, id) in &devices {
            Write::write_latest(&st, *output, id);
        }
    });
    if let Err(e) = spawned {
        tracing::warn!("audio effects: {e}");
    }
}

/// Game profiles (`audio_apps.rs`): preset `preset` (a microphone's, or with
/// `output` an output's), on, written where device `id`'s plugin reads its
/// settings while the profile applies. Nothing is saved: the device's own
/// settings come back with [`put_back_settings`], and at the next start. The
/// page sees it (`profile_preset` on the device), and a change the user makes
/// to the device meanwhile ends it: their settings are what they then hear.
/// Blocking (a registry value); nothing where there is no plugin. Returns
/// whether it was written (the module is installed).
pub fn overlay(state: &AppState, output: bool, id: &str, preset: &str) -> bool {
    let cfg = lock(&state.config);
    if !enabled(&cfg) {
        return false;
    }
    let write = if output {
        let Some(p) = OutputPreset::from_id(preset) else { return false };
        let mut o = cfg.micfx_outputs.get(id).cloned().unwrap_or_default();
        o.enabled = true;
        o.settings = p.settings();
        Write::Output(id.to_string(), o)
    } else {
        let Some(p) = Preset::from_id(preset) else { return false };
        let mut m = cfg.micfx.get(id).cloned().unwrap_or_default();
        m.enabled = true;
        m.settings = p.settings();
        Write::Microphone(id.to_string(), m)
    };
    drop(cfg);
    OVERLAYS.lock().unwrap_or_else(PoisonError::into_inner).insert((output, id.to_string()), preset.to_string());
    write.write(true);
    true
}

/// Device `id`'s own settings (a microphone's, or with `output` an output's)
/// where its plugin reads them again, after a game profile's [`overlay`].
/// Blocking; nothing where there is no plugin.
pub fn put_back_settings(state: &AppState, output: bool, id: &str) {
    OVERLAYS.lock().unwrap_or_else(PoisonError::into_inner).remove(&(output, id.to_string()));
    Write::write_latest(state, output, id);
}

/// The devices listed now (blocking a moment for the first look), while the
/// module is installed; nothing is measured or opened. A device Windows lists
/// under a new id keeps its settings ([`follow_new_ids`]).
pub(crate) async fn listed(s: &Arc<AppState>) -> Result<Option<DeviceSnapshot>, ApiError> {
    if !enabled(&lock(&s.config)) {
        return Ok(None);
    }
    let st = Arc::clone(s);
    blocking(move || {
        let snap = st.audio.devices(false);
        if let Some(snap) = &snap {
            follow_moved(&st, snap);
        }
        snap
    })
    .await
}

/// Settings follow a device Windows lists under a new id ([`follow_new_ids`]),
/// saved and written for its plugin: the devices moved (output or not, the new
/// id). Blocking.
pub(crate) fn follow_moved(state: &AppState, snap: &DeviceSnapshot) -> Vec<(bool, String)> {
    let moved = follow_new_ids(&mut lock(&state.config), snap);
    if !moved.is_empty() {
        state.save_config();
        for (output, id) in &moved {
            Write::write_latest(state, *output, id);
        }
    }
    moved
}

/// Whether two names are a sound device's, perhaps under two ids: the same but
/// for the number Windows puts before a second device of the same kind
/// ("Microphone (2- USB Audio)" is "Microphone (USB Audio)").
pub(crate) fn same_name(a: &str, b: &str) -> bool {
    fn plain(n: &str) -> String {
        let mut out = String::with_capacity(n.len());
        let mut rest = n.trim();
        while let Some(i) = rest.find('(') {
            out.push_str(&rest[..=i]);
            rest = &rest[i + 1..];
            let digits = rest.chars().take_while(char::is_ascii_digit).count();
            if digits > 0 && rest[digits..].starts_with("- ") {
                rest = &rest[digits + 2..];
            }
        }
        out.push_str(rest);
        out
    }
    !a.trim().is_empty() && plain(a) == plain(b)
}

/// Settings remembered by a device's id follow the device to a new id: Windows
/// gives a microphone or an output a new one when it is plugged into another
/// port (a USB device without a serial number), its driver is reinstalled or it
/// is paired again, and its settings would otherwise look reset to the
/// defaults. A device listed now without settings of its own takes those
/// remembered under its name, when exactly one device of its kind not listed
/// now has that name and exactly one listed without settings does (two alike
/// microphones are left alone). They move: the old id is forgotten, so they
/// follow it back too. Candela's audio plugin, which Windows keeps by id, has to
/// be added to it again. The devices moved (output or not, the new id).
fn follow_new_ids(cfg: &mut Config, snap: &DeviceSnapshot) -> Vec<(bool, String)> {
    fn follow<T: Clone>(list: &[AudioDevice], kept: &mut BTreeMap<String, T>, name: impl Fn(&T) -> &str, rename: impl Fn(&mut T, &str)) -> Vec<String> {
        let mut moved = Vec::new();
        let without: Vec<&AudioDevice> = list.iter().filter(|d| !kept.contains_key(&d.id) && !d.name.trim().is_empty()).collect();
        for d in without {
            let fresh = list.iter().filter(|o| same_name(&o.name, &d.name) && !kept.contains_key(&o.id)).count();
            let gone: Vec<String> =
                kept.iter().filter(|(id, v)| same_name(name(v), &d.name) && !list.iter().any(|o| &o.id == *id)).map(|(id, _)| id.clone()).collect();
            if let ([old], 1) = (gone.as_slice(), fresh)
                && let Some(mut v) = kept.remove(old)
            {
                tracing::info!("audio effects: {:?} is listed under a new id; its settings follow it ({old:?} -> {:?})", d.name, d.id);
                rename(&mut v, &d.name);
                kept.insert(d.id.clone(), v);
                moved.push(d.id.clone());
            }
        }
        moved
    }
    let mics = follow(&snap.list.inputs, &mut cfg.micfx, |m| &m.name, |m, n| m.name = n.to_string());
    let outputs = follow(&snap.list.outputs, &mut cfg.micfx_outputs, |o| &o.name, |o, n| o.name = n.to_string());
    mics.into_iter().map(|id| (false, id)).chain(outputs.into_iter().map(|id| (true, id))).collect()
}

/// `GET /api/micfx`, also while the module isn't installed (`installed` false,
/// no devices). Other computers aren't told whether a program records a
/// microphone now, nor how loud it is: [`LIVE`] goes.
async fn get_micfx(State(s): St, peer: Option<Peer>) -> ApiResult {
    let listed = listed(&s).await?;
    let mut v = answer(&s, listed.as_ref()).await?;
    if from_this_pc(peer).is_err() {
        for kind in ["microphones", "outputs"] {
            for device in v[kind].as_array_mut().into_iter().flatten() {
                not_live(&mut device["plugin"]);
            }
        }
    }
    Ok(Json(v))
}

/// A plugin's state without its [`LIVE`] parts.
pub(crate) fn not_live(plugin: &mut Value) {
    if let Some(plugin) = plugin.as_object_mut() {
        for key in LIVE {
            plugin.remove(*key);
        }
    }
}

/// The parts of a plugin's state that follow its use: whether a program records
/// the microphone (or plays to the output), since when, and its level.
const LIVE: &[&str] = &[
    "processing", "blocks", "streams", "fallbacks", "last_block_ms", "input_peak_db", "input_gain_db", "clipping",
    "noise_health",
];

/// Refuses other computers, and everything while the module isn't installed.
pub(crate) fn gate(s: &AppState, peer: Option<Peer>) -> Result<(), ApiError> {
    from_this_pc(peer)?;
    if !enabled(&lock(&s.config)) {
        return Err(ApiError::not_found(NOT_INSTALLED));
    }
    Ok(())
}

/// A device's id as the sound devices list it: some text, without control
/// characters.
pub(crate) fn valid_id(id: &str) -> bool {
    !id.trim().is_empty() && id.len() <= MAX_ID && !id.chars().any(char::is_control)
}

/// The device a request names by `key` (`microphone` or `output`); refused when
/// it names one already (`named`).
fn named_device(key: &str, value: &Value, named: &Option<(Kind, String)>) -> Result<(Kind, String), ApiError> {
    let kind = if key == "output" { Kind::Output } else { Kind::Microphone };
    if named.is_some() {
        return Err(ApiError::bad("micfx: name one microphone or one output, not both"));
    }
    let wrong = || ApiError::bad(format!("micfx.{key} must be {}'s id, as the sound devices list it", if kind == Kind::Output { "an output" } else { "a microphone" }));
    Ok((kind, value.as_str().filter(|v| valid_id(v)).ok_or_else(wrong)?.to_string()))
}

/// `patch` merged into `into` key by key (JSON merge patch without deleting): a
/// key that isn't one of the settings' is refused, named by its path. A list (the
/// equaliser's bands) is taken whole.
fn merge(into: &mut Value, patch: &Map<String, Value>, path: &str, kind: Kind) -> Result<(), ApiError> {
    let Value::Object(to) = into else {
        return Err(ApiError::bad(format!("micfx.{path} isn't a group of settings")));
    };
    for (key, value) in patch {
        let here = format!("{path}.{key}");
        let Some(slot) = to.get_mut(key) else {
            return Err(ApiError::bad(format!("unknown {} effects setting {here:?}", kind.key())));
        };
        match (slot.is_object(), value) {
            (true, Value::Object(inner)) => merge(slot, inner, &here, kind)?,
            (true, _) => return Err(ApiError::bad(format!("micfx.{here} must be an object"))),
            (false, _) => *slot = value.clone(),
        }
    }
    Ok(())
}

/// A microphone's `settings` with `patch` (some of them, as JSON) over them, read
/// and checked: 422 where a value doesn't fit its place, 400 outside its limits.
/// An older client's change to one of 0.1.19-beta.7's four bands (`eq.peak_2.gain_db`)
/// goes to the band that stands for it (`candela_micfx::eq::Equaliser::legacy`):
/// the four it names are put in first, as they are now, for it to merge over.
fn patched(settings: &Settings, patch: &Map<String, Value>) -> Result<Settings, ApiError> {
    let mut v = tidy(settings);
    if let (Some(Value::Object(eq)), Some(Value::Object(into))) = (patch.get("eq"), v.get_mut("eq")) {
        let legacy = tidy(&settings.eq.legacy().0);
        for name in LEGACY_NAMES.into_iter().filter(|n| eq.contains_key(*n)) {
            into.insert(name.to_string(), legacy[name].clone());
        }
    }
    merge(&mut v, patch, "settings", Kind::Microphone)?;
    let out: Settings = crate::web::parse_checked(v)?;
    out.check().map_err(|e| ApiError::bad(format!("micfx.settings.{e}")))?;
    Ok(out)
}

/// The same for an output's settings.
fn patched_output(settings: &OutputSettings, patch: &Map<String, Value>) -> Result<OutputSettings, ApiError> {
    let mut v = tidy(settings);
    merge(&mut v, patch, "settings", Kind::Output)?;
    let out: OutputSettings = crate::web::parse_checked(v)?;
    out.check().map_err(|e| ApiError::bad(format!("micfx.settings.{e}")))?;
    Ok(out)
}

/// `PATCH /api/micfx` with `{"microphone": id}` or `{"output": id}` and
/// `"enabled"` (its effects on or off), `"preset"` (a microphone's `off`,
/// `clean_voice`, `broadcast`; an output's `flat`, `bass_boost`, `clear_voices`,
/// `night`: every value), a microphone's `"noise_strength"` (`off`, `low`,
/// `medium`, `high`: noise removal's mode and reduction, over the preset) and/or
/// `"settings"` (some of them, merged over the preset and the strength when they
/// come too, so an exact `noise.reduction_db` wins), and a microphone's
/// `"microphone_gain_db"` (its own gain, set where Candela sets it:
/// `micfx_measure::set_gain`; 400 where it doesn't, with nothing saved). The
/// device needn't be connected; its name is taken from the list when it is.
/// Saved; from this PC only, with the module installed. Nothing is saved when a
/// value is wrong. A connected microphone's `"muted"` turns its own mute switch
/// in Windows, which isn't Candela's to save.
async fn patch_micfx(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<Map<String, Value>>) -> ApiResult {
    gate(&s, peer)?;
    let mut named = None;
    let mut on = None;
    let mut preset = None;
    let mut strength = None;
    let mut patch = None;
    let mut gain = None;
    let mut muted = None;
    for (key, value) in &body {
        match key.as_str() {
            "microphone" | "output" => named = Some(named_device(key, value, &named)?),
            "enabled" => on = Some(value.as_bool().ok_or_else(|| ApiError::bad("micfx.enabled must be true or false"))?),
            "muted" => muted = Some(value.as_bool().ok_or_else(|| ApiError::bad("micfx.muted must be true or false"))?),
            "microphone_gain_db" => gain = Some(crate::micfx_measure::gain_value(value)?),
            "preset" => preset = Some(value),
            "noise_strength" => {
                let wrong = || ApiError::bad(r#"micfx.noise_strength must be "off", "low", "medium" or "high""#);
                strength = Some(value.as_str().and_then(NoiseStrength::from_id).ok_or_else(wrong)?);
            }
            "settings" => patch = Some(value.as_object().ok_or_else(|| ApiError::bad("micfx.settings must be an object"))?),
            other => return Err(ApiError::bad(format!("unknown audio effects setting {other:?}"))),
        }
    }
    let Some((kind, id)) = named else {
        return Err(ApiError::bad("micfx.microphone is missing: the id of the microphone whose effects change (or micfx.output, an output's)"));
    };
    if gain.is_some() && kind == Kind::Output {
        return Err(ApiError::bad("micfx.microphone_gain_db is a microphone's own gain; an output has none here"));
    }
    if muted.is_some() && kind == Kind::Output {
        return Err(ApiError::bad("micfx.muted is a microphone's mute switch; an output's isn't turned here"));
    }
    let target = id.clone();
    let listed = listed(&s).await?;
    let now = listed.as_ref().and_then(|snap| kind.of(snap).iter().find(|d| d.id == id)).cloned();
    if muted.is_some() && now.is_none() {
        return Err(ApiError::bad("micfx.muted: that microphone isn't connected now"));
    }
    if let (Some(m), 2) = (muted, body.len()) {
        // Only the switch: the microphone isn't remembered because of it.
        set_muted(&s, &id, m).await?;
        return Ok(Json(answer(&s, listed.as_ref()).await?));
    }
    // A microphone's configuration before the change, for a gain Candela
    // couldn't set to take back.
    let mut was = None;
    let changed = {
        let mut cfg = lock(&s.config);
        match kind {
            Kind::Microphone => {
                let wrong = || ApiError::bad(r#"micfx.preset must be "off", "clean_voice" or "broadcast""#);
                let preset = preset.map(|p| p.as_str().and_then(Preset::from_id).ok_or_else(wrong)).transpose()?;
                let before = cfg.micfx.get(&id).cloned();
                if before.is_none() && cfg.micfx.len() >= MAX_MICROPHONES {
                    return Err(ApiError::bad(format!("Candela remembers the effects of at most {MAX_MICROPHONES} microphones")));
                }
                let mut mic = before.clone().unwrap_or_default();
                if let Some(p) = preset {
                    mic.settings = p.settings();
                }
                if let Some(st) = strength {
                    st.apply(&mut mic.settings.noise);
                }
                if let Some(patch) = patch {
                    mic.settings = patched(&mic.settings, patch)?;
                }
                if let Some(on) = on {
                    mic.enabled = on;
                }
                if let Some(d) = &now {
                    mic.name.clone_from(&d.name);
                }
                let changed = before.as_ref() != Some(&mic);
                if changed {
                    cfg.micfx.insert(id.clone(), mic.clone());
                    was = Some(before);
                }
                changed.then_some(Write::Microphone(id, mic))
            }
            Kind::Output => {
                if strength.is_some() {
                    return Err(ApiError::bad("micfx.noise_strength is a microphone's; an output has no noise removal"));
                }
                let wrong = || ApiError::bad(r#"micfx.preset must be "flat", "bass_boost", "clear_voices" or "night" for an output"#);
                let preset = preset.map(|p| p.as_str().and_then(OutputPreset::from_id).ok_or_else(wrong)).transpose()?;
                let before = cfg.micfx_outputs.get(&id).cloned();
                if before.is_none() && cfg.micfx_outputs.len() >= MAX_OUTPUTS {
                    return Err(ApiError::bad(format!("Candela remembers the effects of at most {MAX_OUTPUTS} outputs")));
                }
                let mut out = before.clone().unwrap_or_default();
                if let Some(p) = preset {
                    out.settings = p.settings();
                }
                if let Some(patch) = patch {
                    out.settings = patched_output(&out.settings, patch)?;
                }
                if let Some(on) = on {
                    out.enabled = on;
                }
                if let Some(d) = &now {
                    out.name.clone_from(&d.name);
                }
                let changed = before.as_ref() != Some(&out);
                if changed {
                    cfg.micfx_outputs.insert(id.clone(), out.clone());
                }
                changed.then_some(Write::Output(id, out))
            }
        }
    };
    if let Some(db) = gain {
        let (st, mic, l) = (Arc::clone(&s), target.clone(), listed.clone());
        if let Err(e) = blocking(move || crate::micfx_measure::set_gain(&st, &mic, db, l.as_ref())).await? {
            if let Some(before) = was {
                let mut cfg = lock(&s.config);
                match before {
                    Some(m) => cfg.micfx.insert(target, m),
                    None => cfg.micfx.remove(&target),
                };
            }
            return Err(ApiError::bad(e));
        }
    }
    if let Some(w) = changed {
        let (output, id) = match &w {
            Write::Microphone(id, _) => (false, id.clone()),
            Write::Output(id, _) => (true, id.clone()),
        };
        // The user's own change ends a game profile's preset on the device: they
        // hear what they set.
        OVERLAYS.lock().unwrap_or_else(PoisonError::into_inner).remove(&(output, id.clone()));
        let st = Arc::clone(&s);
        blocking(move || {
            st.save_config();
            Write::write_latest(&st, output, &id);
        })
        .await?;
    }
    if let Some(m) = muted {
        set_muted(&s, &target, m).await?;
    }
    Ok(Json(answer(&s, listed.as_ref()).await?))
}

/// The plugin job an action of `POST /api/micfx/plugin` names.
fn action(word: &str) -> Option<Job> {
    match word {
        "add" => Some(Job::Add),
        "remove" => Some(Job::Remove),
        "allow_unsigned" => Some(Job::AllowUnsigned),
        _ => None,
    }
}

/// `POST /api/micfx/plugin` with `{"microphone": id, "action": …}` or
/// `{"output": id, …}`: `add` puts Candela's audio plugin on that microphone or
/// output (a Windows capture or render endpoint, by the id the sound devices list
/// it by), `remove` takes it off, and `allow_unsigned` (offered when Windows'
/// protected audio kept the plugin out) allows unsigned audio plugins, then adds
/// it. Windows asks the user for permission first, and Windows Audio restarts
/// (the sound stops for a moment). One at a time (409 meanwhile); from this PC
/// only, with the module installed, where the plugin is available (Windows).
/// Answers the page's status with the job's result (`job`); a result other than
/// `done` stays on the device (`plugin.result`) until its next job. In the demo
/// the pretended plugin takes both (`micfx_host::demo`).
async fn post_plugin(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<Map<String, Value>>) -> ApiResult {
    gate(&s, peer)?;
    let mut named = None;
    let mut job = None;
    for (key, value) in &body {
        match key.as_str() {
            "microphone" | "output" => named = Some(named_device(key, value, &named)?),
            "action" => {
                let wrong = || ApiError::bad(r#"micfx.action must be "add", "remove" or "allow_unsigned""#);
                job = Some(value.as_str().and_then(action).ok_or_else(wrong)?);
            }
            other => return Err(ApiError::bad(format!("unknown audio effects plugin setting {other:?}"))),
        }
    }
    let Some((kind, id)) = named else {
        return Err(ApiError::bad("micfx.microphone is missing: the id of the microphone the plugin goes on or off"));
    };
    let Some(job) = job else {
        return Err(ApiError::bad(r#"micfx.action is missing: "add", "remove" or "allow_unsigned""#));
    };
    if s.micfx_demo.is_some() {
        return demo_job(&s, kind, id, job, body.get("action")).await;
    }
    micfx_host::available().map_err(ApiError::bad)?;
    let Some(endpoint) = endpoint_of(kind, &id) else {
        return Err(ApiError::bad(match kind {
            Kind::Microphone => "micfx.microphone must be a microphone's id as Windows lists it (a recording device)",
            Kind::Output => "micfx.output must be an output's id as Windows lists it (a playback device)",
        }));
    };
    let Some(running) = micfx_host::start_job() else {
        return Err(ApiError::busy("Candela's audio plugin is being changed already; try again once that is done"));
    };
    let outcome = blocking(move || {
        let _running = running;
        let mut outcome = Outcome::new(micfx_host::run_job(job, Some(&endpoint))?);
        // The helper says only that another program's effects are there (render
        // variant G); which program, the service reads as the user.
        if outcome.code == Code::AddOn {
            outcome.program = micfx_host::add_on_name(&endpoint);
        }
        Ok::<_, String>(outcome)
    })
    .await?
    .map_err(ApiError::bad)?;
    micfx_host::keep_result(&id, outcome.clone());
    if outcome.code == Code::Done && kind == Kind::Microphone {
        // What was told about it is mended or taken back; the next look tells
        // again what still isn't (`micfx_watch`).
        crate::micfx_watch::forget(&id);
    }
    let listed = listed(&s).await?;
    if outcome.code == Code::Done && job != Job::Remove {
        // The new plugin starts with this device's settings (a microphone's Off
        // without; an output's neutral start without, render section 6).
        let name = listed.as_ref().and_then(|snap| kind.of(snap).iter().find(|d| d.id == id)).map(|d| d.name.clone());
        let write = match kind {
            Kind::Microphone => {
                let mut mic = lock(&s.config).micfx.get(&id).cloned().unwrap_or_default();
                if let Some(name) = name {
                    mic.name = name;
                }
                Write::Microphone(id.clone(), mic)
            }
            Kind::Output => {
                let mut out = lock(&s.config).micfx_outputs.get(&id).cloned().unwrap_or_default();
                if let Some(name) = name {
                    out.name = name;
                }
                Write::Output(id.clone(), out)
            }
        };
        blocking(move || write.write(true)).await?;
    }
    let mut v = answer(&s, listed.as_ref()).await?;
    v["job"] = json!({
        kind.key(): id,
        "action": body.get("action"),
        "result": micfx_host::code_word(outcome.code),
        "message": outcome.message(kind.flow()),
    });
    Ok(Json(v))
}

/// A job for the pretended plugin of the demo: it takes a moment, then the
/// plugin is on or off the device (a device the demo doesn't list isn't
/// connected). Nothing on this PC changes.
async fn demo_job(s: &Arc<AppState>, kind: Kind, id: String, job: Job, action: Option<&Value>) -> ApiResult {
    let Some(demo) = s.micfx_demo.as_ref() else {
        return Err(ApiError::bad("the demo's plugin isn't here"));
    };
    let listed = listed(s).await?;
    let connected = listed.as_ref().is_some_and(|snap| kind.of(snap).iter().any(|d| d.id == id));
    let code = {
        let Some(_running) = demo.start() else {
            return Err(ApiError::busy("Candela's audio plugin is being changed already; try again once that is done"));
        };
        tokio::time::sleep(demo::JOB_TIME).await;
        if connected { demo.run(&id, job) } else { Code::NoEndpoint }
    };
    let mut v = answer(s, listed.as_ref()).await?;
    v["job"] = json!({
        kind.key(): id,
        "action": action,
        "result": micfx_host::code_word(code),
        "message": micfx_host::reason(code, kind.flow()),
    });
    Ok(Json(v))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_microphone_with_its_effects_on_or_changed_uses_them() {
        let mut mics = BTreeMap::new();
        assert!(!used(&mics));
        mics.insert("mic".to_string(), Microphone { name: "Wave:3".into(), ..Default::default() });
        assert!(!used(&mics), "remembered with Clean voice, off");
        mics.get_mut("mic").unwrap().enabled = true;
        assert!(used(&mics));
        let changed = Microphone { settings: Preset::Broadcast.settings(), ..Default::default() };
        mics.insert("mic".to_string(), changed);
        assert!(used(&mics));
    }

    #[test]
    fn values_come_as_written() {
        let v = tidy(&Settings::default());
        assert_eq!(v["eq"]["bands"][0], json!({ "type": "low_shelf", "on": true, "hz": 120.0, "gain_db": 0.0, "q": 0.71 }));
        assert_eq!(v["noise"]["mode"], "strong");
        let limits: BTreeMap<&str, _> = LIMITS.iter().map(|(path, l)| (*path, l)).collect();
        assert_eq!(tidy(&limits)["limiter.ceiling_db"], json!({ "min": -24.0, "max": 0.0, "step": 0.1, "unit": "dB" }));
        assert_eq!(tidy(&limits)["eq.hz"], json!({ "min": 20.0, "max": 20000.0, "step": 1.0, "unit": "Hz" }));
        // An output's: the plugin's clamps for the gain and the bands (render
        // section 6), a microphone's for the rest.
        let outputs = tidy(&output_limits());
        assert_eq!(outputs["gain.db"], json!({ "min": -30.0, "max": 12.0, "step": 0.5, "unit": "dB" }));
        assert_eq!(outputs["eq.gain_db"], json!({ "min": -12.0, "max": 12.0, "step": 0.5, "unit": "dB" }));
        assert_eq!(outputs["eq.hz"], tidy(&limits)["eq.hz"]);
        // And the two gains, which an output has before the equaliser and last (a
        // microphone's is the input gain, first).
        assert_eq!(outputs["pre_gain.db"], outputs["gain.db"]);
        assert_eq!(outputs.as_object().unwrap().len(), limits.len() + 2);
        assert!(limits.contains_key("input_gain.db") && !limits.contains_key("gain.db"));
    }

    #[test]
    fn an_older_clients_change_to_a_fixed_band_goes_to_its_band() {
        let mut settings = Preset::Broadcast.settings();
        let patch = json!({ "eq": { "peak_2": { "gain_db": 4.5 }, "high_shelf": { "hz": 12000 } } });
        let out = patched(&settings, patch.as_object().unwrap()).unwrap();
        settings.eq.bands.as_mut_slice()[2].gain_db = 4.5;
        settings.eq.bands.as_mut_slice()[3].hz = 12000.0;
        assert_eq!(out, settings);
        // The bands themselves, whole; a wrong key named by its path.
        let bands = json!({ "eq": { "bands": [{ "type": "high_cut", "hz": 9000, "q": 0.71 }] } });
        let out = patched(&settings, bands.as_object().unwrap()).unwrap();
        assert_eq!(out.eq.bands.len(), 1);
        assert_eq!(out.eq.bands.as_slice()[0].kind, candela_micfx::settings::BandKind::HighCut);
        let refused = |patch: Value| format!("{:?}", patched(&settings, patch.as_object().unwrap()).unwrap_err());
        let e = refused(json!({ "eq": { "peak_3": { "gain_db": 1 } } }));
        assert!(e.contains(r#"unknown microphone effects setting \"settings.eq.peak_3\""#), "{e}");
        let e = refused(json!({ "eq": { "bands": [{ "gain_db": 40 }] } }));
        assert!(e.contains("eq.bands.0.gain_db must be between -18 and 18 dB"), "{e}");
        assert!(refused(json!({ "eq": { "bands": vec![json!({}); 11] } })).contains("at most 10 bands"));
    }

    fn dev(id: &str, name: &str) -> AudioDevice {
        AudioDevice { id: id.into(), name: name.into(), default: false, hardware: Default::default() }
    }

    #[test]
    fn a_name_is_the_same_without_the_number_windows_adds() {
        assert!(same_name("Microphone (2- USB Audio)", "Microphone (USB Audio)"));
        assert!(same_name("Microphone (USB Audio)", "Microphone (12- USB Audio)"));
        assert!(same_name(" Speakers (Realtek(R) Audio)", "Speakers (Realtek(R) Audio)"));
        assert!(!same_name("Microphone (USB Audio)", "Microphone (Wave:3)"));
        assert!(!same_name("Microphone (2 USB Audio)", "Microphone (USB Audio)"), "only Windows' \"N- \"");
        assert!(!same_name("", ""), "no name is no device's");
    }

    #[test]
    fn settings_follow_a_device_to_its_new_id_only_when_its_sure() {
        let mut cfg = Config::default();
        let mine = Microphone { name: "Microphone (Wave:3)".into(), enabled: true, settings: Preset::Broadcast.settings() };
        cfg.micfx.insert("old-wave".into(), mine.clone());
        cfg.micfx.insert("headset".into(), Microphone { name: "Headset (USB Audio)".into(), ..Default::default() });
        cfg.micfx_outputs.insert("old-speakers".into(), crate::micfx::Output { name: "Speakers (Realtek(R) Audio)".into(), enabled: true, ..Default::default() });
        let mut snap = DeviceSnapshot::default();
        // The Wave:3 in another port: a new id, Windows' number before its name.
        snap.list.inputs = vec![dev("new-wave", "Microphone (2- Wave:3)"), dev("headset", "Headset (USB Audio)")];
        snap.list.outputs = vec![dev("new-speakers", "Speakers (Realtek(R) Audio)")];
        let moved = follow_new_ids(&mut cfg, &snap);
        assert_eq!(moved, vec![(false, "new-wave".to_string()), (true, "new-speakers".to_string())]);
        assert!(!cfg.micfx.contains_key("old-wave"));
        assert_eq!(cfg.micfx["new-wave"], Microphone { name: "Microphone (2- Wave:3)".into(), ..mine.clone() });
        assert!(cfg.micfx_outputs["new-speakers"].enabled);
        // Listed again under the old id: they follow it back.
        snap.list.inputs = vec![dev("old-wave", "Microphone (Wave:3)")];
        assert_eq!(follow_new_ids(&mut cfg, &snap), vec![(false, "old-wave".to_string())]);
        assert!(cfg.micfx["old-wave"].enabled && !cfg.micfx.contains_key("new-wave"));
        // Nothing moves while the device is listed under its id, or when it
        // isn't sure which: two alike microphones new, or two remembered.
        assert!(follow_new_ids(&mut cfg, &snap).is_empty());
        snap.list.inputs = vec![dev("a", "Microphone (Wave:3)"), dev("b", "Microphone (2- Wave:3)")];
        assert!(follow_new_ids(&mut cfg, &snap).is_empty());
        cfg.micfx.insert("other-wave".into(), Microphone { name: "Microphone (3- Wave:3)".into(), ..Default::default() });
        snap.list.inputs = vec![dev("a", "Microphone (Wave:3)")];
        assert!(follow_new_ids(&mut cfg, &snap).is_empty());
        assert!(cfg.micfx.contains_key("old-wave") && cfg.micfx.contains_key("other-wave"));
    }

    #[test]
    fn each_kind_of_device_takes_its_own_endpoints_for_the_plugin() {
        let output = "{0.0.0.00000000}.{5e0c7a12-8b34-4f6d-9c21-0a7d3e6b4f58}";
        let microphone = "{0.0.1.00000000}.{5e0c7a12-8b34-4f6d-9c21-0a7d3e6b4f58}";
        let e = endpoint_of(Kind::Output, output).unwrap();
        assert_eq!((e.guid(), e.flow(), e.id()), ("{5e0c7a12-8b34-4f6d-9c21-0a7d3e6b4f58}", Flow::Render, output));
        assert_eq!(endpoint_of(Kind::Microphone, microphone).unwrap().flow(), Flow::Capture);
        assert!(endpoint_of(Kind::Output, microphone).is_none());
        assert!(endpoint_of(Kind::Microphone, output).is_none());
        assert!(endpoint_of(Kind::Output, "demo-out-speakers").is_none());
    }
}
