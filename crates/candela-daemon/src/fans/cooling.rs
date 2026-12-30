//! The cooling profile: one built-in preset (Quiet, Balanced, Performance) on every
//! fan and pump Candela controls, as the Cooling page's "Cooling profile" sets
//! it, for the hotkeys, the Stream Deck and Home Assistant (`crate::quick`).
//!
//! Unlike the page, which asks first, this never takes a channel over: channels
//! Candela leaves alone or has handed back to the motherboard stay as they are.
//! Only channels with a fixed speed, a preset or a curve change. Pumps take their
//! own preset of the same name, which never goes below the pump's minimum.
//!
//! Each channel keeps what it ran before the first of them
//! ([`FanConfig::before_profile`]), and "Custom" ([`CUSTOM`]) brings that back: its
//! fixed speed, its own preset or its curves (a shared curve deleted meanwhile gives
//! way to the next it follows, or to its own points). Channels the running profile
//! sets stay as it sets them, and are named.

use super::Key;
use super::config::{DEFAULT_SENSOR, FanConfig, FanMode};
use super::curves;
use super::presets;
use crate::quick::Refused;
use crate::state::{AppState, lock};
use candela_core::{FanChannel, FanKind};
use serde_json::{Value, json};

/// The cooling profiles, in the order they cycle.
pub const CHOICES: [&str; 3] = ["quiet", "balanced", "performance"];

/// "Custom": every channel back on what it ran before a cooling profile.
pub const CUSTOM: &str = "custom";

/// Every choice there is: [`CHOICES`] and [`CUSTOM`].
pub const ALL: [&str; 4] = ["quiet", "balanced", "performance", CUSTOM];

/// What "Custom" gets when no channel has anything to go back to.
pub const NOTHING_BEFORE: &str = "no fan or pump ran anything else before a cooling profile";

/// What a request gets when Candela controls no channel.
pub const NONE_CONTROLLED: &str =
    "Candela controls no fan or pump yet: set them up on the Cooling page first";

/// `[{"id", "name"}]` of [`CHOICES`] and [`CUSTOM`].
pub fn choices() -> Vec<Value> {
    ALL
        .iter()
        .map(|id| json!({ "id": id, "name": name(id) }))
        .collect()
}

/// A cooling profile's name for people ("Quiet").
pub fn name(id: &str) -> &str {
    if id == CUSTOM {
        return "Custom";
    }
    presets::find(id, FanKind::Fan).map_or(id, |p| p.name)
}

/// The channels a cooling profile left as they were because the running profile sets
/// them: the profile's name and theirs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kept {
    pub profile: String,
    pub channels: Vec<String>,
}

/// Whether Candela runs the channel itself (rather than leaving it alone or to
/// the hardware).
fn controlled(mode: FanMode) -> bool {
    matches!(mode, FanMode::Fixed | FanMode::Preset | FanMode::Curve)
}

/// The channels there now that Candela runs, with their settings.
fn controlled_channels(state: &AppState) -> Vec<(Key, FanChannel, FanConfig)> {
    let snaps = state.devices.snapshot();
    let cfg = lock(&state.config);
    let mut out = Vec::new();
    for snap in &snaps {
        for ch in &snap.fan_channels {
            let Some(fc) = cfg.fans.get(&snap.info.id).and_then(|m| m.get(&ch.id)) else {
                continue;
            };
            if controlled(fc.mode) {
                out.push(((snap.info.id.clone(), ch.id.clone()), ch.clone(), fc.clone()));
            }
        }
    }
    out
}

/// The cooling profile now: the preset every channel Candela runs has,
/// `"custom"` when they differ (or one has a fixed speed or a curve), `None` when
/// Candela runs none.
pub fn current(state: &AppState) -> Option<String> {
    let list = controlled_channels(state);
    let preset_of = |fc: &FanConfig| {
        (fc.mode == FanMode::Preset)
            .then(|| fc.preset.clone().unwrap_or_else(|| presets::DEFAULT.to_string()))
    };
    let first = preset_of(&list.first()?.2);
    let same = list.iter().all(|(_, _, fc)| preset_of(fc) == first);
    match first {
        Some(p) if same && CHOICES.contains(&p.as_str()) => Some(p),
        _ => Some("custom".into()),
    }
}

/// Refuses a preset that is no cooling profile.
pub fn check(preset: &str) -> Result<(), Refused> {
    if CHOICES.contains(&preset) || preset == CUSTOM {
        return Ok(());
    }
    Err(Refused::Invalid(format!("preset: {preset:?} is not quiet, balanced, performance or custom")))
}

/// Whether a channel has something "Custom" brings back.
fn has_before(state: &AppState) -> bool {
    let cfg = lock(&state.config);
    cfg.fans.values().flat_map(|m| m.values()).any(|fc| fc.before_profile.is_some())
}

/// The channels of `list` that the running profile sets, by name.
fn kept_by_profile(state: &AppState, list: &[Key]) -> Option<Kept> {
    let (profile, settings) = crate::profile_settings::active(state);
    let set: Vec<Key> = list
        .iter()
        .filter(|(d, c)| settings.fans.get(d).is_some_and(|m| m.contains_key(c)))
        .cloned()
        .collect();
    if set.is_empty() {
        return None;
    }
    let channels = super::channel_names(state, &set).into_iter().map(|(name, _)| name).collect();
    Some(Kept { profile, channels })
}

/// Runs `preset` on every channel Candela runs, saves it, and ticks the fans so
/// it applies at once; [`CUSTOM`] brings back what each ran before. Gives the channels
/// the running profile keeps. Blocking.
pub fn apply(state: &AppState, preset: &str) -> Result<Option<Kept>, Refused> {
    check(preset)?;
    if preset == CUSTOM {
        return back(state);
    }
    let list = controlled_channels(state);
    if list.is_empty() {
        return Err(Refused::NotFound(NONE_CONTROLLED.into()));
    }
    {
        let mut cfg = lock(&state.config);
        for ((device, channel), ch, _) in &list {
            let Some(fc) = cfg.fans.get_mut(device).and_then(|m| m.get_mut(channel)) else {
                continue;
            };
            if !controlled(fc.mode) || presets::find(preset, ch.kind).is_none() {
                continue;
            }
            let mut new = fc.clone();
            new.mode = FanMode::Preset;
            new.preset = Some(preset.to_string());
            new.before_profile = Some(FanConfig::kept_before(fc));
            if new.sensor.is_none() {
                new.sensor = Some(DEFAULT_SENSOR.to_string());
            }
            match new.normalize(ch) {
                Ok(n) => *fc = n,
                Err(e) => tracing::warn!("cooling profile: {device} {channel} kept: {e}"),
            }
        }
    }
    state.save_config();
    super::tick(state);
    tracing::info!("cooling profile: {}", name(preset));
    let keys: Vec<Key> = list.into_iter().map(|(k, _, _)| k).collect();
    Ok(kept_by_profile(state, &keys))
}

/// "Custom": every channel that kept what it ran before a cooling profile runs that
/// again (one on a profile's preset still; the user may have chosen otherwise since).
fn back(state: &AppState) -> Result<Option<Kept>, Refused> {
    let mut keys = Vec::new();
    {
        let mut cfg = lock(&state.config);
        let shared = cfg.fan_curves.clone();
        for (device, channels) in cfg.fans.iter_mut() {
            for (channel, fc) in channels.iter_mut() {
                let Some(before) = fc.before_profile.take() else {
                    continue;
                };
                if !fc.on_profile() {
                    continue;
                }
                fc.mode = before.mode;
                fc.preset = before.preset;
                curves::forget_deleted(fc, &serde_json::Map::new(), &shared);
                keys.push((device.clone(), channel.clone()));
            }
        }
    }
    if keys.is_empty() {
        return Err(Refused::NotFound(NOTHING_BEFORE.into()));
    }
    state.save_config();
    super::tick(state);
    tracing::info!("cooling profile: custom, {} channels back on their own settings", keys.len());
    Ok(kept_by_profile(state, &keys))
}

/// The next cooling profile: Quiet, Balanced, Performance, Custom (when a channel has
/// something to go back to), then Quiet again (Quiet after a custom mix). Returns the one
/// now in force and the channels the running profile keeps. Blocking.
pub fn cycle(state: &AppState) -> Result<(String, Option<Kept>), Refused> {
    let next = match current(state) {
        None => return Err(Refused::NotFound(NONE_CONTROLLED.into())),
        Some(now) => match CHOICES.iter().position(|p| *p == now) {
            Some(i) if i + 1 < CHOICES.len() => CHOICES[i + 1],
            Some(_) if has_before(state) => CUSTOM,
            _ => CHOICES[0],
        },
    };
    let kept = apply(state, next)?;
    Ok((next.to_string(), kept))
}
