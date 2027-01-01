//! Quick control: what the global hotkeys (`hotkeys.rs`), `candela do`
//! ([`command`]), the Stream Deck plugin and Home Assistant (`mqtt/`) do, in one place
//! so they all behave the same: lighting on and off, brightness up and down, a profile,
//! a saved look, the cooling profile, a graphics card's preset, the PC's volume and the
//! song playing, a mixer channel or the microphone muted, the monitors' brightness, and
//! more ([`Action`]). Also
//! what they show: a sensor's value with its unit, and the coolant temperature wherever
//! it comes from.
//!
//! - `GET /api/quick`: lighting, brightness, profile and cooling profile; with
//!   `?sensors=cpu.temp,coolant` the values of those signals too, and with
//!   `?sound=true` the PC's volume and the song playing (this PC only).
//! - `POST /api/quick`: `{"action": ...}` (see [`Action`]), answered like the `GET`, with
//!   what it did in words as `done`.
//! - `GET /api/quick/actions`: every action, with what can be chosen for it now
//!   ([`catalog`]).
//! - `GET /api/quick/sensors`: the values a key or Home Assistant can show.

pub mod catalog;
pub mod command;
mod microphone;
pub mod words;

pub use microphone::MicrophoneService;

use crate::config::Config;
use crate::monitor_light::{self, MonitorLight};
use crate::profiles::NotSwitched;
use crate::state::{AppState, lock};
use crate::web::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc};
use axum::extract::{Query, State};
use axum::routing::get;
use axum::{Json, Router};
use candela_audio::{MediaCommand, VolumeKey};
use candela_core::SceneSpec;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

/// One thing quick control does.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    /// Lighting off when it is on (brightness above 0), else back on.
    LightingToggle,
    /// Back to the brightness it had before it went off (full when unknown);
    /// nothing when it is on.
    LightingOn,
    /// Brightness 0. The brightness before is kept for [`Action::LightingOn`].
    LightingOff,
    /// Up to the next 10 %; from off, 10 %.
    BrightnessUp,
    /// Down to the 10 % below, 5 % at least (off is [`Action::LightingOff`]).
    BrightnessDown,
    /// The master brightness, 0 to 1.
    Brightness { value: f32 },
    /// The next profile by name, going round.
    ProfileNext,
    /// The profile before, going round.
    ProfilePrevious,
    Profile { name: String },
    /// `quiet`, `balanced` or `performance` on every fan and pump Candela
    /// controls (see `fans/cooling.rs`).
    Cooling { preset: String },
    /// Quiet, Balanced, Performance, then Quiet again.
    CoolingCycle,
    /// Elgato Wave Link's effects that should be on switched off and on again
    /// (see `wavelink.rs`); refused while the Wave Link module isn't installed or
    /// Wave Link isn't connected.
    WavelinkRearm,
    /// "GPU to stock": every graphics card's clock and voltage values back to
    /// stock, offsets first (see `gpu/emergency.rs`). This PC only.
    GpuStock,
    /// A saved look over the profile's lighting, as quick lighting is: until it is asked
    /// for again, for another one, or the profile changes.
    Look { name: String },
    /// A graphics card's preset, for good. Nobody is at the page to keep or undo it, so
    /// only one that was applied there before (see `gpu/presets.rs`).
    GpuPreset { card: String, preset: String },
    /// The on-screen display hidden, or shown again; switched on when it is off.
    DisplayToggle,
    /// Stops the countdown of an alert that would shut the PC down or suspend it.
    CancelShutdown,
    /// A mixer channel muted, or heard again.
    MixerMute {
        channel: String,
        #[serde(default)]
        mix: Mix,
    },
    /// Windows' default microphones muted, or on again.
    MicrophoneToggle,
    /// Hold to talk: the microphone is on while the key is down. Only a key can.
    MicrophoneTalk,
    /// The PC's volume (the default output's), 0 to 1. Muted or not stays.
    Volume { value: f32 },
    /// The default output muted, or not.
    Mute { on: bool },
    /// What a keyboard's volume keys do. A keyboard whose dial does nothing by itself
    /// while Candela lights it gets that back.
    VolumeUp,
    VolumeDown,
    VolumeMute,
    /// What the media keys do: play or pause, the next song, the one before.
    MediaPlayPause,
    MediaNext,
    MediaPrevious,
    /// Every monitor that answers up to its next 10 % (see `monitor_light.rs`).
    MonitorBrightnessUp,
    /// Down to the 10 % below. 0 is a monitor's darkest, not off.
    MonitorBrightnessDown,
    /// Every monitor that answers to this, 0 to 1.
    MonitorBrightness { value: f32 },
    /// Presses these keys (`Ctrl+Shift+S`) for as long as the hotkey is held, as if they
    /// were pressed on the keyboard (see `hotkeys/send.rs`). Only a key can.
    KeyPress { keys: String },
}

/// Which of a mixer channel's two levels: what the stream hears, what the user hears, or
/// both.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mix {
    #[default]
    Both,
    Stream,
    Monitor,
}

/// What an action did. In words: [`words::done`].
#[derive(Clone, Debug, PartialEq)]
pub enum Done {
    /// On, or off.
    Lighting(bool),
    /// In percent.
    Brightness(u32),
    Profile(String),
    /// A cooling profile's id, and the channels the running profile kept as they were.
    Cooling(String, Option<crate::fans::cooling::Kept>),
    WaveLink,
    /// The cards that aren't back at stock; none: all of them are.
    GpuStock(Vec<String>),
    /// The look there is now; `None`: the profile's own lighting again.
    Look(Option<String>),
    /// The preset's name.
    GpuPreset(String),
    Display(Display),
    ShutdownCancelled,
    Channel { name: String, muted: bool },
    /// On, or muted.
    Microphone(bool),
    /// In percent; `None`: muted.
    Volume(Option<u32>),
    Media(MediaCommand),
    /// What each monitor that answers has now, in percent.
    MonitorBrightness(Vec<u32>),
    /// The keys were pressed and let go.
    Key,
}

/// The on-screen display after [`Action::DisplayToggle`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Shown,
    Hidden,
    /// On, but it doesn't show over the program in front.
    Waiting,
}

impl Action {
    /// Its name in JSON, which is also its name in [`catalog`].
    pub fn id(&self) -> &'static str {
        match self {
            Action::LightingToggle => "lighting_toggle",
            Action::LightingOn => "lighting_on",
            Action::LightingOff => "lighting_off",
            Action::BrightnessUp => "brightness_up",
            Action::BrightnessDown => "brightness_down",
            Action::Brightness { .. } => "brightness",
            Action::ProfileNext => "profile_next",
            Action::ProfilePrevious => "profile_previous",
            Action::Profile { .. } => "profile",
            Action::Cooling { .. } => "cooling",
            Action::CoolingCycle => "cooling_cycle",
            Action::WavelinkRearm => "wavelink_rearm",
            Action::GpuStock => "gpu_stock",
            Action::Look { .. } => "look",
            Action::GpuPreset { .. } => "gpu_preset",
            Action::DisplayToggle => "display_toggle",
            Action::CancelShutdown => "cancel_shutdown",
            Action::MixerMute { .. } => "mixer_mute",
            Action::MicrophoneToggle => "microphone_toggle",
            Action::MicrophoneTalk => "microphone_talk",
            Action::Volume { .. } => "volume",
            Action::Mute { .. } => "mute",
            Action::VolumeUp => "volume_up",
            Action::VolumeDown => "volume_down",
            Action::VolumeMute => "volume_mute",
            Action::MediaPlayPause => "media_play_pause",
            Action::MediaNext => "media_next",
            Action::MediaPrevious => "media_previous",
            Action::MonitorBrightnessUp => "monitor_brightness_up",
            Action::MonitorBrightnessDown => "monitor_brightness_down",
            Action::MonitorBrightness { .. } => "monitor_brightness",
            Action::KeyPress { .. } => "key_press",
        }
    }

    /// Whether holding a key repeats it. The other actions happen once per press.
    pub fn repeats(&self) -> bool {
        matches!(
            self,
            Action::BrightnessUp
                | Action::BrightnessDown
                | Action::VolumeUp
                | Action::VolumeDown
                | Action::MonitorBrightnessUp
                | Action::MonitorBrightnessDown
        )
    }

    /// Whether it waits for the monitors, which may take seconds to answer.
    pub fn is_monitors(&self) -> bool {
        matches!(self, Action::MonitorBrightnessUp | Action::MonitorBrightnessDown | Action::MonitorBrightness { .. })
    }

    /// Whether the settings have what it is for. What needs a device says so when it is
    /// asked for: a graphics card or a fan may be back any time.
    pub fn possible(&self, cfg: &Config) -> bool {
        match self {
            Action::Profile { name } => cfg.profiles.contains_key(name),
            Action::Look { name } => cfg.lighting_library.looks.iter().any(|l| l.name == *name),
            Action::GpuPreset { card, preset } => crate::gpu::has_preset(cfg, card, preset),
            Action::MixerMute { channel, mix } => crate::mixes::can_mute(cfg, channel, *mix),
            Action::WavelinkRearm => crate::wavelink::enabled(cfg),
            _ => true,
        }
    }

    /// What it was given that it can't take, if anything.
    pub fn check(&self) -> Result<(), Refused> {
        match self {
            Action::Brightness { value } | Action::MonitorBrightness { value } if !(0.0..=1.0).contains(value) => {
                Err(Refused::Invalid("value: the brightness is 0 to 1".into()))
            }
            Action::Volume { value } if !(0.0..=1.0).contains(value) => {
                Err(Refused::Invalid("value: the volume is 0 to 1".into()))
            }
            Action::Cooling { preset } => crate::fans::cooling::check(preset),
            Action::KeyPress { keys } => crate::hotkeys::send::readable(keys).map(|_| ()).map_err(Refused::Invalid),
            _ => Ok(()),
        }
    }

    /// Whether only this PC may ask for it. The brightness is a setting and the
    /// fans are this PC's, as with `PATCH /api/settings` and `/api/fans`; paired
    /// computers may switch profiles, as with `POST /api/profiles/{name}/activate`: only
    /// the lighting ([`run_lighting`]).
    pub fn this_pc_only(&self) -> bool {
        !matches!(
            self,
            Action::ProfileNext | Action::ProfilePrevious | Action::Profile { .. }
        )
    }
}

/// Why an action wasn't done, in English. [`words::refused`] has it in the other
/// languages.
#[derive(Clone, Debug, PartialEq)]
pub enum Refused {
    /// Nothing to do it with: no such profile, no fan Candela controls, the Wave
    /// Link module not installed.
    NotFound(String),
    Invalid(String),
    /// Not now: Wave Link isn't connected.
    Unavailable(String),
    /// A profile that changes more than the lighting, asked for by someone who may
    /// change only that ([`run_lighting`]).
    MoreThanLighting(String),
}

/// Nothing to cancel for [`Action::CancelShutdown`].
pub const NO_COUNTDOWN: &str = "No countdown is running";
/// A media key's player didn't answer in time.
pub const NO_ANSWER: &str = "The player didn't answer";
/// [`Action::MicrophoneTalk`] asked for by something that isn't a key.
const ONLY_A_KEY: &str = "Hold to talk works with a key only: set a hotkey for it";
/// [`Action::KeyPress`] asked for by something that isn't a key.
pub const ONLY_A_KEY_PRESSES: &str = "Only a hotkey can press a key: set one for it";
/// What demo mode leaves alone: its songs are made up, the PC's own aren't.
const DEMO_SONGS: &str = "the demo's songs can't be controlled";
const DEMO_MICROPHONES: &str = "the demo leaves this PC's microphones alone";

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::NotFound(m) | Refused::Invalid(m) | Refused::Unavailable(m) | Refused::MoreThanLighting(m) => f.write_str(m),
        }
    }
}

impl Refused {
    /// The API's answer: 404, 400, 409 or 403. (Not a `From`: a second conversion into
    /// `ApiError` would leave `?` on other errors without a type to infer.)
    pub fn api(self) -> ApiError {
        match self {
            Refused::NotFound(m) => ApiError::not_found(m),
            Refused::Invalid(m) => ApiError::bad(m),
            Refused::Unavailable(m) => ApiError::busy(m),
            Refused::MoreThanLighting(m) => ApiError::forbidden(format!("{m}: only possible from the PC Candela runs on")),
        }
    }
}

/// Does `action`, and says what it did. Blocking: a cooling profile runs a fan tick so it
/// applies at once, a graphics card's values are read back.
pub fn run(state: &Arc<AppState>, action: &Action) -> Result<Done, Refused> {
    action.check()?;
    Ok(match action {
        Action::LightingToggle => set_lighting(state, brightness(state) <= 0.0),
        Action::LightingOn => set_lighting(state, true),
        Action::LightingOff => set_lighting(state, false),
        Action::BrightnessUp => set_brightness(state, step_up(brightness(state))),
        Action::BrightnessDown => set_brightness(state, step_down(brightness(state))),
        Action::Brightness { value } => set_brightness(state, *value),
        Action::ProfileNext => step_profile(state, true)?,
        Action::ProfilePrevious => step_profile(state, false)?,
        Action::Profile { name } => {
            known_profile(state, name)?;
            activate(state, name)?
        }
        Action::Cooling { preset } => Done::Cooling(preset.clone(), crate::fans::cooling::apply(state, preset)?),
        Action::CoolingCycle => {
            let (preset, kept) = crate::fans::cooling::cycle(state)?;
            Done::Cooling(preset, kept)
        }
        Action::WavelinkRearm => {
            if !crate::wavelink::enabled(&lock(&state.config)) {
                return Err(Refused::NotFound(crate::wavelink::NOT_INSTALLED.into()));
            }
            state.wavelink.rearm().map_err(|r| Refused::Unavailable(r.to_string()))?;
            Done::WaveLink
        }
        Action::GpuStock => {
            let cards = crate::gpu::emergency::all_to_stock(state);
            for line in crate::gpu::emergency::lines(&json!({ "cards": cards })) {
                tracing::info!("GPU to stock: {line}");
            }
            let left = cards.iter().filter(|c| c["ok"] != json!(true));
            Done::GpuStock(left.filter_map(|c| c["name"].as_str().map(str::to_string)).collect())
        }
        Action::Look { name } => look(state, name)?,
        Action::GpuPreset { card, preset } => Done::GpuPreset(crate::gpu::apply_known(state, card, preset)?),
        Action::DisplayToggle => Done::Display(crate::osd::toggle(state)?),
        Action::CancelShutdown => {
            if !crate::alerts::cancel(state, crate::alerts::Canceller::QuickControl) {
                return Err(Refused::Unavailable(NO_COUNTDOWN.into()));
            }
            Done::ShutdownCancelled
        }
        Action::MixerMute { channel, mix } => {
            let (name, muted) = crate::mixes::toggle_mute(state, channel, *mix)?;
            Done::Channel { name, muted }
        }
        Action::MicrophoneToggle => Done::Microphone(microphone(state)?.toggle()?),
        Action::MicrophoneTalk => return Err(Refused::Invalid(ONLY_A_KEY.into())),
        Action::KeyPress { .. } => return Err(Refused::Invalid(ONLY_A_KEY_PRESSES.into())),
        Action::Volume { value } => volume(crate::osd::set_volume(state, Some(*value), None))?,
        Action::Mute { on } => volume(crate::osd::set_volume(state, None, Some(*on)))?,
        Action::VolumeUp => volume(crate::osd::press_volume(state, VolumeKey::Up))?,
        Action::VolumeDown => volume(crate::osd::press_volume(state, VolumeKey::Down))?,
        Action::VolumeMute => volume(crate::osd::press_volume(state, VolumeKey::Mute))?,
        Action::MediaPlayPause => media(state, MediaCommand::PlayPause)?,
        Action::MediaNext => media(state, MediaCommand::Next)?,
        Action::MediaPrevious => media(state, MediaCommand::Previous)?,
        Action::MonitorBrightnessUp => monitors(state, |light| light.step(true))?,
        Action::MonitorBrightnessDown => monitors(state, |light| light.step(false))?,
        Action::MonitorBrightness { value } => monitors(state, |light| light.set_all(percent(*value)))?,
    })
}

fn known_profile(state: &AppState, name: &str) -> Result<(), Refused> {
    if lock(&state.config).profiles.contains_key(name) {
        return Ok(());
    }
    Err(Refused::NotFound(format!("no profile {name:?}")))
}

/// Does `action` for whoever may only change the lighting (a paired computer, Home
/// Assistant without the cooling): a profile that changes more isn't switched to.
pub fn run_lighting(state: &Arc<AppState>, action: &Action) -> Result<Done, Refused> {
    let name = match action {
        Action::Profile { name } => {
            known_profile(state, name)?;
            name.clone()
        }
        Action::ProfileNext => next_profile(state, true)?,
        Action::ProfilePrevious => next_profile(state, false)?,
        other => return run(state, other),
    };
    state.activate_lighting(&name).map_err(|e| match e {
        NotSwitched::Hardware(_) => Refused::MoreThanLighting(e.to_string()),
        NotSwitched::Failed(why) => Refused::Invalid(why),
    })?;
    Ok(Done::Profile(name))
}

fn volume(now: Result<candela_audio::Volume, String>) -> Result<Done, Refused> {
    let now = now.map_err(Refused::Unavailable)?;
    Ok(Done::Volume((!now.muted).then(|| percent(now.level))))
}

/// Changes the monitors' brightness, and tells the open pages.
fn monitors(state: &AppState, change: impl FnOnce(&Arc<MonitorLight>) -> Result<Vec<u32>, String>) -> Result<Done, Refused> {
    if !state.monitor_light.supported() {
        return Err(Refused::NotFound(monitor_light::NOT_HERE.into()));
    }
    let levels = change(&state.monitor_light);
    monitor_light::tell(state);
    levels.map(Done::MonitorBrightness).map_err(Refused::Unavailable)
}

/// The microphones to turn. Not in demo mode, which leaves the PC's sound as it is.
pub(crate) fn microphone(state: &AppState) -> Result<&MicrophoneService, Refused> {
    if state.overrides.demo(&lock(&state.config)) {
        return Err(Refused::Unavailable(DEMO_MICROPHONES.into()));
    }
    Ok(&state.microphone)
}

/// Lays a saved look over the profile's lighting, or takes it off when it is the one
/// there. Its reactions stay the profile's.
fn look(state: &AppState, name: &str) -> Result<Done, Refused> {
    let scene = lock(&state.config).lighting_library.looks.iter().find(|l| l.name == name).map(|l| l.scene.clone());
    let scene = scene.ok_or_else(|| Refused::NotFound(format!("no saved look {name:?}")))?;
    let scene: SceneSpec = serde_json::from_value(scene).map_err(|e| Refused::Invalid(format!("the look {name:?} can't be read: {e}")))?;
    scene.check_limits().map_err(Refused::Invalid)?;
    let mut layers = scene.layers;
    // Quick lighting goes by the name of its first layer.
    let Some(first) = layers.first_mut() else {
        return Err(Refused::Invalid(format!("the look {name:?} has no effects")));
    };
    first.name = name.to_string();
    // Under the profile lock: a profile switch comes before or after, whole.
    let _ps = lock(&state.profile);
    let fade = state.profile_fade();
    let mut engine = lock(&state.engine);
    let on = engine.cover() != Some(layers.as_slice());
    engine.set_cover(on.then_some(layers), fade).map_err(Refused::Invalid)?;
    Ok(Done::Look(on.then(|| name.to_string())))
}

fn activate(state: &AppState, name: &str) -> Result<Done, Refused> {
    state.activate_profile(name).map_err(Refused::Invalid)?;
    Ok(Done::Profile(name.to_string()))
}

/// Tells the app that plays. Not in demo mode, whose songs are made up: the PC's
/// own player is left alone there.
fn media(state: &AppState, command: MediaCommand) -> Result<Done, Refused> {
    if state.overrides.demo(&lock(&state.config)) {
        return Err(Refused::Unavailable(DEMO_SONGS.into()));
    }
    candela_audio::media_command(command).map_err(Refused::Unavailable)?;
    Ok(Done::Media(command))
}

/// The volume and the song, for `GET /api/quick?sound=true`. Asking counts as a use
/// of the media session, which is watched while somebody asks (see `audio`).
fn sound(state: &AppState) -> Value {
    let (title, artist, playing) = crate::osd::now_playing(state);
    let art = state.audio.texts().media_art().map(|a| a.key.clone());
    json!({
        "volume": crate::osd::volume(state).map(|v| json!({ "level": v.level, "muted": v.muted })),
        "song": (!title.is_empty()).then(|| json!({ "title": title, "artist": artist, "playing": playing, "art": art })),
    })
}

fn brightness(state: &AppState) -> f32 {
    lock(&state.config).brightness
}

/// Sets the master brightness as Settings does (saved, at once). One that is as it was
/// isn't saved again: a key held at 100 % would write the settings file all the time.
fn set_brightness(state: &AppState, b: f32) -> Done {
    let b = b.clamp(0.0, 1.0);
    let changed = {
        let mut cfg = lock(&state.config);
        remember_restore(&mut cfg, b);
        std::mem::replace(&mut cfg.brightness, b) != b
    };
    lock(&state.engine).set_master_brightness(b);
    if changed {
        state.save_config();
    }
    Done::Brightness(percent(b))
}

/// Keeps the brightness the lighting had when it goes off (`b` is the new one),
/// for [`Action::LightingOn`]. Settings' brightness calls this too.
pub fn remember_restore(cfg: &mut Config, b: f32) {
    if b <= 0.0 && cfg.brightness > 0.0 {
        cfg.lighting_restore = Some(cfg.brightness);
    }
}

fn set_lighting(state: &AppState, on: bool) -> Done {
    let b = brightness(state);
    if on && b <= 0.0 {
        let back = lock(&state.config)
            .lighting_restore
            .filter(|r| r.is_finite() && *r > 0.0)
            .unwrap_or(1.0);
        set_brightness(state, back);
    } else if !on && b > 0.0 {
        set_brightness(state, 0.0);
    }
    Done::Lighting(on)
}

/// Brightness steps, in points of percent.
const STEP: u32 = 10;
/// The lowest [`Action::BrightnessDown`] goes.
const LOWEST: u32 = 5;

fn percent(b: f32) -> u32 {
    (b.clamp(0.0, 1.0) * 100.0).round() as u32
}

/// Up to the next multiple of 10 %, 100 % at most.
fn step_up(b: f32) -> f32 {
    ((percent(b) / STEP + 1) * STEP).min(100) as f32 / 100.0
}

/// Down to the multiple of 10 % below, 5 % at least; at 5 % or less it stays.
fn step_down(b: f32) -> f32 {
    let p = percent(b);
    if p <= LOWEST {
        return b;
    }
    (((p - 1) / STEP) * STEP).max(LOWEST) as f32 / 100.0
}

fn step_profile(state: &AppState, forward: bool) -> Result<Done, Refused> {
    activate(state, &next_profile(state, forward)?)
}

/// The profile after (or before) the running one.
fn next_profile(state: &AppState, forward: bool) -> Result<String, Refused> {
    let names: Vec<String> = lock(&state.config).profiles.keys().cloned().collect();
    neighbour(&names, &state.active_profile(), forward)
        .ok_or_else(|| Refused::NotFound("there are no profiles".into()))
}

/// The name after (or before) `current` in `names`, going round; the first (or
/// the last) when `current` isn't one of them.
fn neighbour(names: &[String], current: &str, forward: bool) -> Option<String> {
    let n = names.len();
    if n == 0 {
        return None;
    }
    let i = match names.iter().position(|x| x == current) {
        Some(i) if forward => (i + 1) % n,
        Some(i) => (i + n - 1) % n,
        None if forward => 0,
        None => n - 1,
    };
    Some(names[i].clone())
}

/// `{"lighting", "brightness", "profile", "profiles", "cooling",
/// "cooling_profiles"}`: the state quick control shows.
pub fn view(state: &AppState) -> Value {
    let (brightness, profiles) = {
        let cfg = lock(&state.config);
        (cfg.brightness, cfg.profiles.keys().cloned().collect::<Vec<_>>())
    };
    json!({
        "lighting": brightness > 0.0,
        "brightness": brightness,
        "profile": state.active_profile(),
        "profiles": profiles,
        // A preset's id, "custom" when the channels differ, null when Candela
        // controls no fan or pump.
        "cooling": crate::fans::cooling::current(state),
        "cooling_profiles": crate::fans::cooling::choices(),
    })
}

/// `coolant` names the coolant temperature, wherever it comes from.
pub const COOLANT: &str = "coolant";
/// How old a value may be to be shown (the monitor reads every second).
pub const FRESH: Duration = Duration::from_secs(5);
/// Most values one request asks for.
const MAX_ASKED: usize = 32;

/// A value to show, from a signal (`cpu.temp`, `sensor:<id>`) or [`COOLANT`].
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Shown {
    /// The name asked for.
    pub name: String,
    /// The signal it is read from (the coolant's own for `coolant`), if any.
    pub signal: Option<String>,
    /// A short name: "CPU", "GPU", "Coolant", a sensor's own label.
    pub label: String,
    /// The part a sensor's reading is of ("Samsung 990 PRO"), for a name that tells
    /// two drives apart; `None` for the friendly signals.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    pub value: Option<f64>,
    pub unit: String,
    /// The value with its unit, rounded for people ("54 °C"), "–" without one.
    pub text: String,
}

/// The value of `name` now, named and rounded for people.
pub fn shown(state: &AppState, name: &str) -> Shown {
    let signal = if name == COOLANT {
        coolant_signal(state)
    } else {
        Some(name.to_string())
    };
    let value = signal
        .as_deref()
        .and_then(|s| lock(&state.signals).get_fresh(s, FRESH))
        .map(f64::from)
        .filter(|v| v.is_finite());
    let (label, unit) = describe(state, name);
    let coolant = name == COOLANT || name == AIO_COOLANT;
    let text = value.map_or_else(|| "–".to_string(), |v| format_value(v, &unit, coolant));
    let part = name.strip_prefix("sensor:").and_then(|id| {
        let sensors = lock(&state.sensors);
        let hardware = sensors.entries.get(id)?.0.reading.hardware.trim();
        (!hardware.is_empty()).then(|| hardware.to_string())
    });
    Shown {
        name: name.to_string(),
        signal,
        label,
        part,
        value,
        unit,
        text,
    }
}

const AIO_COOLANT: &str = "aio.coolant_temp";

/// Short names for the friendly signals, as a tooltip or a key shows them.
fn short_label(name: &str) -> Option<&'static str> {
    Some(match name {
        "cpu.temp" => "CPU",
        "cpu.load" => "CPU load",
        "cpu.power" => "CPU power",
        "cpu.clock" => "CPU clock",
        "gpu.temp" => "GPU",
        "gpu.hotspot" => "GPU hot spot",
        "gpu.vram_temp" => "GPU memory",
        "gpu.load" => "GPU load",
        "gpu.power" => "GPU power",
        "gpu.clock" => "GPU clock",
        "gpu.fan" => "GPU fan",
        "mem.load" => "Memory",
        crate::pc_power::PC_POWER => "Whole PC",
        "disk.temp" => "Drives",
        "disk.used" => "Fullest volume",
        "disk.read" => "Disk read",
        "disk.write" => "Disk write",
        "net.down" => "Download",
        "net.up" => "Upload",
        crate::batteries::LOWEST => "Battery",
        COOLANT | AIO_COOLANT => "Coolant",
        _ => return None,
    })
}

/// A friendly signal's short name in `lang` ("Kühlmittel"), for the tray; keys, Home
/// Assistant and the API keep [`Shown::label`]'s English one. `None` for others.
pub(crate) fn short_name(name: &str, lang: words::Lang) -> Option<&'static str> {
    short_label(name).and_then(|english| words::short_name(english, lang))
}

/// A signal's short name and unit.
fn describe(state: &AppState, name: &str) -> (String, String) {
    describe_all(state, &[name]).pop().unwrap_or_default()
}

/// Each signal's short name and unit, like [`shown`] gives them (the catalogue
/// read once for all of them).
pub(crate) fn describe_all(state: &AppState, names: &[&str]) -> Vec<(String, String)> {
    let catalog: Vec<candela_core::SignalDesc> = candela_sensors::alias_catalog()
        .into_iter()
        .chain(crate::pc_power::signal_catalog())
        .chain(state.lcds.reading_catalog())
        .collect();
    let sensors = lock(&state.sensors);
    names
        .iter()
        .map(|&name| {
            if name == COOLANT {
                return ("Coolant".into(), "°C".into());
            }
            if let Some(d) = catalog.iter().find(|d| d.name == name) {
                let label = short_label(name).map_or_else(|| d.description.clone(), str::to_string);
                return (label, d.unit.clone());
            }
            if let Some(id) = name.strip_prefix("sensor:")
                && let Some((e, _)) = sensors.entries.get(id)
            {
                return (e.reading.label.clone(), e.reading.unit.clone());
            }
            (name.to_string(), String::new())
        })
        .collect()
}

/// A value for people: whole numbers, one decimal for the coolant (which moves
/// slowly) and currents, two for volts.
pub fn format_value(v: f64, unit: &str, fine: bool) -> String {
    let digits = match unit {
        "V" => 2,
        "A" => 1,
        _ if fine => 1,
        _ => 0,
    };
    let n = format!("{v:.digits$}");
    // "-0" after rounding a small negative value.
    let n = if n.trim_start_matches('-').chars().all(|c| c == '0' || c == '.') {
        n.trim_start_matches('-').to_string()
    } else {
        n
    };
    if unit.is_empty() {
        n
    } else {
        format!("{n} {unit}")
    }
}

/// The coolant temperature's signal, if one has a value now: an AIO's own
/// (`aio.coolant_temp`), else a temperature sensor named for the coolant or the
/// liquid, as fan control's safety net finds it.
pub fn coolant_signal(state: &AppState) -> Option<String> {
    if lock(&state.signals).get_fresh(AIO_COOLANT, FRESH).is_some() {
        return Some(AIO_COOLANT.into());
    }
    let found: Vec<String> = lock(&state.sensors)
        .entries
        .values()
        .map(|(e, _)| &e.reading)
        .filter(|r| {
            crate::fans::part_of(&format!("sensor:{}", r.id), Some(r))
                == Some(crate::fans::Part::Coolant)
        })
        .map(|r| format!("sensor:{}", r.id))
        .collect();
    let bus = lock(&state.signals);
    found.into_iter().find(|s| bus.get_fresh(s, FRESH).is_some())
}

/// What a key, the tray icon or Home Assistant can show, with the values now:
/// the coolant (when there is one), the friendly signals that have a value
/// (`cpu.temp`, ...), then every sensor under its hardware.
/// `[{"name", "label", "group", "unit", "text"}]`.
pub fn choices(state: &AppState) -> Vec<Value> {
    let mut out = Vec::new();
    let item = |s: Shown, group: &str| {
        json!({ "name": s.name, "label": s.label, "group": group, "unit": s.unit, "text": s.text })
    };
    if coolant_signal(state).is_some() {
        out.push(item(shown(state, COOLANT), "Common"));
    }
    let friendly: Vec<candela_core::SignalDesc> = candela_sensors::alias_catalog()
        .into_iter()
        .chain(state.lcds.reading_catalog())
        .collect();
    for d in friendly {
        let s = shown(state, &d.name);
        if s.value.is_some() {
            let mut v = item(s, "Common");
            // The longer description, for a picker.
            v["description"] = json!(d.description);
            out.push(v);
        }
    }
    // Every sensor under its part of the PC (`sensor_parts.rs`).
    let view = crate::sensor_parts::View::with(state, true);
    let mut sensors: Vec<(String, String, String)> = view
        .entries
        .iter()
        .map(|e| {
            let r = &e.reading;
            let part = view.parts.of(&r.id).map_or_else(|| r.hardware.clone(), |(p, _)| view.parts.title(p));
            (part, r.label.clone(), r.id.clone())
        })
        .collect();
    sensors.sort();
    for (part, _, id) in sensors {
        out.push(item(shown(state, &format!("sensor:{id}")), &part));
    }
    out
}

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/quick", get(get_quick).post(post_quick))
        .route("/api/quick/actions", get(get_actions))
        .route("/api/quick/sensors", get(get_sensors))
}

#[derive(Deserialize)]
struct QuickQuery {
    /// Names joined by commas.
    sensors: Option<String>,
    /// The PC's volume and the song too.
    #[serde(default)]
    sound: bool,
}

/// `GET /api/quick`, with `?sensors=cpu.temp,coolant` their values too, and with
/// `?sound=true` the volume and the song (this PC only; `null` for other
/// computers, whose asking must not start the media session's watcher either).
async fn get_quick(State(s): St, peer: Option<Peer>, Query(q): Query<QuickQuery>) -> ApiResult {
    let here = from_this_pc(peer).is_ok();
    let st = Arc::clone(&s);
    let view = blocking(move || {
        let mut v = view(&st);
        if let Some(list) = q.sensors {
            let shown: Vec<Shown> = list
                .split(',')
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .take(MAX_ASKED)
                .map(|n| shown(&st, n))
                .collect();
            v["sensors"] = json!(shown);
        }
        if q.sound {
            v["sound"] = if here { sound(&st) } else { Value::Null };
        }
        v
    })
    .await?;
    Ok(Json(view))
}

/// `POST /api/quick` with `{"action": ...}`: does it and answers like the `GET`, with what
/// it did as `done` ("Profile: Gaming").
async fn post_quick(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<Value>) -> ApiResult {
    let action: Action = crate::web::parse_checked(body)?;
    let this_pc = from_this_pc(peer);
    let run = if this_pc.is_ok() { run } else { run_lighting };
    if action.this_pc_only() {
        this_pc?;
    }
    let st = Arc::clone(&s);
    let done = blocking(move || {
        run(&st, &action).map(|done| {
            let mut v = view(&st);
            v["done"] = json!(words::done(words::Lang::En, &done));
            v
        })
    })
    .await?;
    done.map(Json).map_err(Refused::api)
}

/// `GET /api/quick/actions`: `{"actions": [...]}` (see [`catalog::view`]).
async fn get_actions(State(s): St) -> ApiResult {
    Ok(Json(json!({ "actions": catalog::view(&lock(&s.config), s.monitor_light.supported()) })))
}

/// `GET /api/quick/sensors`: `{"sensors": [...]}` (see [`choices`]).
async fn get_sensors(State(s): St) -> ApiResult {
    let st = Arc::clone(&s);
    let list = blocking(move || choices(&st)).await?;
    Ok(Json(json!({ "sensors": list })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn every_short_name_has_its_words_in_the_five_languages() {
        let all = [
            "cpu.temp", "cpu.load", "cpu.power", "cpu.clock", "gpu.temp", "gpu.hotspot", "gpu.vram_temp", "gpu.load",
            "gpu.power", "gpu.clock", "gpu.fan", "mem.load", "disk.temp", "disk.used", "disk.read", "disk.write",
            "net.down", "net.up", crate::batteries::LOWEST, COOLANT, AIO_COOLANT,
        ];
        for name in all {
            let english = short_label(name).unwrap();
            assert_eq!(short_name(name, words::Lang::En), Some(english), "{name}");
            for lang in words::Lang::ALL {
                assert!(short_name(name, lang).is_some_and(|w| !w.is_empty()), "{name} in {lang:?}");
            }
        }
        assert_eq!(short_name(COOLANT, words::Lang::De), Some("Kühlmittel"));
        assert_eq!(short_name("sensor:cpu-0", words::Lang::De), None);
    }

    #[test]
    fn brightness_steps_by_ten_and_down_stops_at_five() {
        let up = |p: u32| percent(step_up(p as f32 / 100.0));
        let down = |p: u32| percent(step_down(p as f32 / 100.0));
        assert_eq!([up(0), up(5), up(42), up(90), up(95), up(100)], [10, 10, 50, 100, 100, 100]);
        assert_eq!([down(100), down(95), down(42), down(10), down(7), down(5), down(3), down(0)], [90, 90, 40, 5, 5, 5, 3, 0]);
    }

    #[test]
    fn profiles_go_round_by_name() {
        let list = names(&["A", "B", "C"]);
        assert_eq!(neighbour(&list, "A", true).as_deref(), Some("B"));
        assert_eq!(neighbour(&list, "C", true).as_deref(), Some("A"));
        assert_eq!(neighbour(&list, "A", false).as_deref(), Some("C"));
        // A profile that went away: from the start (or the end).
        assert_eq!(neighbour(&list, "gone", true).as_deref(), Some("A"));
        assert_eq!(neighbour(&list, "gone", false).as_deref(), Some("C"));
        assert_eq!(neighbour(&[], "A", true), None);
    }

    #[test]
    fn values_are_rounded_for_people() {
        assert_eq!(format_value(54.46, "°C", false), "54 °C");
        assert_eq!(format_value(31.26, "°C", true), "31.3 °C");
        assert_eq!(format_value(12.034, "V", false), "12.03 V");
        assert_eq!(format_value(-0.2, "W", false), "0 W");
        assert_eq!(format_value(87.0, "%", false), "87 %");
        assert_eq!(format_value(3.0, "", false), "3");
    }

    #[test]
    fn actions_read_from_json_and_say_who_may_ask() {
        let a: Action = serde_json::from_value(json!({"action": "brightness", "value": 0.5})).unwrap();
        assert_eq!(a, Action::Brightness { value: 0.5 });
        assert!(a.this_pc_only());
        let p: Action = serde_json::from_value(json!({"action": "profile", "name": "Calm"})).unwrap();
        assert!(!p.this_pc_only());
        let c: Action = serde_json::from_value(json!({"action": "cooling_cycle"})).unwrap();
        assert!(c.this_pc_only());
        let w: Action = serde_json::from_value(json!({"action": "wavelink_rearm"})).unwrap();
        assert_eq!(w, Action::WavelinkRearm);
        assert!(w.this_pc_only());
        for sound in [json!({"action": "volume", "value": 0.4}), json!({"action": "mute", "on": true}), json!({"action": "media_next"})] {
            assert!(serde_json::from_value::<Action>(sound).unwrap().this_pc_only());
        }
        assert!(serde_json::from_value::<Action>(json!({"action": "reboot"})).is_err());
    }
}
