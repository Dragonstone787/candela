//! What a profile sets besides its lighting: fan modes and curves, a GPU preset for
//! each graphics card, the monitors' HDR and refresh rate, and a mouse's own settings.
//! Saved as `profile_settings` in the configuration, by profile name. A profile carries only what the user puts in it.
//!
//! While a profile runs, each fan channel it names runs the profile's fields over
//! the channel's own settings (see `fans/profiles.rs`), and each graphics card it
//! names gets the preset (see `gpu/profile.rs`), each monitor what it sets there (see
//! `displays.rs`), each mouse its settings, for now (see `profile_devices.rs`).
//! Everything else keeps what was set outside profiles. When a profile that doesn't
//! name a channel or card runs, the channel's own settings come back at the next tick
//! of fan control, and the card, monitor or mouse gets back the values it had before.
//!
//! - `GET /api/profiles/{name}/settings`: `{"fans": {device: {channel: {...}}},
//!   "gpu": {gpu id: preset id}, "displays": {monitor id: {...}}, "devices":
//!   {device id: {option: value}}, "active": bool, "gpu_status": {...},
//!   "display_status": {...}, "device_status": {...}}`.
//! - `PUT /api/profiles/{name}/settings` with any of `"fans"`, `"gpu"`, `"displays"`
//!   and `"devices"`: each part given replaces the profile's part. Fans are checked
//!   like a change on the Fan control page; a GPU preset must be one of the card's, or
//!   `"default"` (the card's defaults); a device's options must be ones that can be set
//!   for now. Only this PC may change them, as on the Fan control and GPU pages.
//!
//! Paired computers may switch profiles (the lighting), but not when the switch
//! changes fans, graphics cards, monitors or a mouse's settings ([`AppState::activate_lighting`]).

use crate::config::Config;
use crate::devices::for_now::Wishes;
use crate::displays::ProfileDisplays;
use crate::state::{AppState, lock};
use crate::web::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc};
use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;

/// The fields a profile may set on a fan channel (`mode` always).
pub const FAN_FIELDS: [&str; 5] = ["mode", "preset", "duty", "curve", "curves"];

/// The shared curves a profile's fan `fields` name (`curve`, then `curves`).
pub fn fan_curves(fields: &Map<String, Value>) -> impl Iterator<Item = &str> {
    let more = fields.get("curves").and_then(Value::as_array);
    fields.get("curve").into_iter().chain(more.into_iter().flatten()).filter_map(Value::as_str)
}

/// Fan fields by device id, then channel id.
pub type ProfileFans = BTreeMap<String, BTreeMap<String, Map<String, Value>>>;

/// One profile's settings besides its lighting.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ProfileSettings {
    /// The fan channels it sets, by device id and channel id: the fields of
    /// [`FAN_FIELDS`] it sets over the channel's own settings.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fans: ProfileFans,
    /// The preset it applies, by GPU id: a preset of that card, or `"default"`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub gpu: BTreeMap<String, String>,
    /// What it sets on the monitors, by their lasting ids.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub displays: ProfileDisplays,
    /// What it sets on devices that keep settings themselves (a mouse's DPI), by device
    /// id and option.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub devices: Wishes,
}

impl ProfileSettings {
    pub fn is_empty(&self) -> bool {
        self.fans.is_empty() && self.gpu.is_empty() && self.displays.is_empty() && self.devices.is_empty()
    }
}

/// Whether choosing `to` while `running` runs changes fans, graphics cards, monitors
/// or a mouse's settings: now, or once the game's profile that covers the selected one ends.
/// Whoever may only change the lighting makes no such switch
/// ([`AppState::activate_lighting`]).
pub fn switch_changes_hardware(cfg: &Config, running: &str, to: &str) -> bool {
    let none = ProfileSettings::default();
    let of = |name: &str| cfg.profile_settings.get(name).unwrap_or(&none);
    [running, cfg.active_profile.as_str()].iter().any(|from| of(from) != of(to))
}

/// The running profile's name and settings (empty when it has none).
pub fn active(state: &AppState) -> (String, ProfileSettings) {
    // The profile lock is taken before (never inside) the configuration's.
    let name = state.active_profile();
    let settings = lock(&state.config)
        .profile_settings
        .get(&name)
        .cloned()
        .unwrap_or_default();
    (name, settings)
}

/// The profiles (of `settings`, every profile's) that apply preset `preset` to GPU
/// `gpu`.
pub fn preset_users(
    settings: &BTreeMap<String, ProfileSettings>,
    gpu: &str,
    preset: &str,
) -> Vec<String> {
    settings
        .iter()
        .filter(|(_, s)| s.gpu.get(gpu).is_some_and(|p| p == preset))
        .map(|(name, _)| name.clone())
        .collect()
}

/// Preset `preset` of GPU `gpu` is deleted: the profiles that applied it don't any
/// more. Returns their names.
pub fn unlink_preset(cfg: &mut Config, gpu: &str, preset: &str) -> Vec<String> {
    let users = preset_users(&cfg.profile_settings, gpu, preset);
    for name in &users {
        if let Some(s) = cfg.profile_settings.get_mut(name) {
            s.gpu.remove(gpu);
        }
    }
    cfg.profile_settings.retain(|_, s| !s.is_empty());
    users
}

/// Profile `name` is deleted: its settings go with it.
pub fn forget(cfg: &mut Config, name: &str) {
    cfg.profile_settings.remove(name);
}

pub fn routes() -> Router<Arc<AppState>> {
    Router::new().route(
        "/api/profiles/{name}/settings",
        get(get_settings).put(put_settings),
    )
}

/// The answer of both requests.
fn view(state: &AppState, name: &str) -> Value {
    let settings = lock(&state.config)
        .profile_settings
        .get(name)
        .cloned()
        .unwrap_or_default();
    json!({
        "fans": settings.fans,
        "gpu": settings.gpu,
        "displays": settings.displays,
        "devices": crate::profile_devices::shown(&state.devices, &settings.devices),
        // It runs now: its settings are in force.
        "active": state.active_profile() == name,
        // What profiles did to each graphics card, by GPU id.
        "gpu_status": crate::gpu::profile::status(state),
        // What the running profile did to each monitor, by its id.
        "display_status": state.displays.status(),
        // What the running profile did to each mouse, by device id.
        "device_status": crate::profile_devices::status(&state.devices),
    })
}

fn exists(state: &AppState, name: &str) -> Result<(), ApiError> {
    if lock(&state.config).profiles.contains_key(name) {
        Ok(())
    } else {
        Err(ApiError::not_found(format!("no profile {name:?}")))
    }
}

/// `GET /api/profiles/{name}/settings`.
async fn get_settings(State(s): St, Path(name): Path<String>) -> ApiResult {
    exists(&s, &name)?;
    Ok(Json(view(&s, &name)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Body {
    fans: Option<ProfileFans>,
    gpu: Option<BTreeMap<String, String>>,
    displays: Option<ProfileDisplays>,
    devices: Option<Wishes>,
}

/// `PUT /api/profiles/{name}/settings`: checks the parts given, saves them, and
/// applies them at once when the profile runs.
async fn put_settings(
    State(s): St,
    peer: Option<Peer>,
    Path(name): Path<String>,
    ApiJson(body): ApiJson<Body>,
) -> ApiResult {
    from_this_pc(peer)?;
    exists(&s, &name)?;
    let st = Arc::clone(&s);
    let out = blocking(move || -> Result<Value, ApiError> {
        let before = lock(&st.config)
            .profile_settings
            .get(&name)
            .cloned()
            .unwrap_or_default();
        if let Some(fans) = &body.fans {
            crate::fans::profiles::check(&st, fans, &before.fans).map_err(|e| match e {
                crate::fans::PutError::NotFound(m) => ApiError::not_found(m),
                crate::fans::PutError::Invalid(m) => ApiError::bad(m),
                crate::fans::PutError::NeedsAdmin(m) => ApiError::forbidden(m),
            })?;
        }
        let displays = body.displays.map(crate::displays::check).transpose().map_err(|e| ApiError::bad(format!("displays: {e}")))?;
        let devices = body.devices.map(|d| crate::profile_devices::check(&st.devices, d, &before.devices)).transpose();
        let devices = devices.map_err(|e| match e {
            crate::profile_devices::Refused::NotFound(m) => ApiError::not_found(format!("devices: {m}")),
            crate::profile_devices::Refused::Invalid(m) => ApiError::bad(format!("devices: {m}")),
        })?;
        {
            let mut cfg = lock(&st.config);
            if let Some(gpu) = &body.gpu {
                check_gpu(&cfg, gpu)?;
            }
            let entry = cfg.profile_settings.entry(name.clone()).or_default();
            if let Some(fans) = body.fans {
                entry.fans = fans.into_iter().filter(|(_, c)| !c.is_empty()).collect();
            }
            if let Some(gpu) = body.gpu {
                entry.gpu = gpu;
            }
            if let Some(displays) = displays {
                entry.displays = displays;
            }
            if let Some(devices) = devices {
                entry.devices = devices;
            }
            if entry.is_empty() {
                cfg.profile_settings.remove(&name);
            }
        }
        st.save_config();
        if st.active_profile() == name {
            crate::fans::tick(&st);
            crate::gpu::profile::changed(&st);
            st.displays.changed();
            crate::profile_devices::changed(&st);
        }
        Ok(view(&st, &name))
    })
    .await??;
    Ok(Json(out))
}

/// Each GPU's preset must exist: one of the card's own, or `"default"`.
fn check_gpu(cfg: &Config, gpu: &BTreeMap<String, String>) -> Result<(), ApiError> {
    for (id, preset) in gpu {
        let known = preset == candela_gpu::presets::DEFAULT_ID
            || cfg
                .gpu
                .presets
                .get(id)
                .is_some_and(|list| list.iter().any(|p| p.id == *preset));
        if !known {
            return Err(ApiError::bad(format!(
                "gpu: {id} has no preset {preset:?} (save it on the Performance page first, or use \"default\")"
            )));
        }
    }
    Ok(())
}
