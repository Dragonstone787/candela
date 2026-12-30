//! The fans a profile sets (see `profile_settings.rs`): while it runs, each channel
//! it names runs the profile's fields (`mode` with `preset`, `duty`, `curve` or `curves`)
//! over the channel's own settings, from the next tick on. The saved settings stay
//! as they are, so they come back as soon as a profile runs that doesn't name the
//! channel. Fast switching writes nothing extra: each tick runs what is in force.

use super::config::FanConfig;
use super::{FanCurve, PutError, curves, gpu};
use crate::profile_settings::{FAN_FIELDS, ProfileFans};
use crate::state::{AppState, lock};
use candela_core::FanChannel;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// Fan settings by device id, then channel id.
type Configs = BTreeMap<String, BTreeMap<String, FanConfig>>;

/// The settings in force: `configs` (the saved ones) with the running profile's
/// fields on top.
pub(super) fn overlaid(state: &AppState, mut configs: Configs, curves: &[FanCurve]) -> Configs {
    let (_, settings) = crate::profile_settings::active(state);
    for (device, channels) in &settings.fans {
        for (channel, fields) in channels {
            let base = configs
                .get(device)
                .and_then(|m| m.get(channel))
                .cloned()
                .unwrap_or_default();
            if let Some(c) = with_profile(device, &base, fields, curves) {
                configs
                    .entry(device.clone())
                    .or_default()
                    .insert(channel.clone(), c);
            }
        }
    }
    configs
}

/// `base` with a profile's `fields` on top; `None` when they don't fit any more (the
/// shared curve they follow was deleted), and then the channel's own settings run.
fn with_profile(
    device: &str,
    base: &FanConfig,
    fields: &Map<String, Value>,
    shared: &[FanCurve],
) -> Option<FanConfig> {
    // A graphics card's fan follows the card's temperature unless told otherwise.
    let fields = gpu::prepare(device, base, fields).ok()?;
    let c = base.patched(&whole(&fields)).ok()?;
    curves::unknown(&c, shared).is_none().then_some(c)
}

/// A profile's `fields` where they name a shared curve or say that the channel runs
/// its own (`curve: null`): then they name every curve it follows, so the channel's
/// own `curves` don't come on top.
fn whole(fields: &Map<String, Value>) -> Map<String, Value> {
    let mut fields = fields.clone();
    if fields.contains_key("curve") && !fields.contains_key("curves") {
        fields.insert("curves".into(), Value::Null);
    }
    fields
}

/// The fan channels this PC has now (graphics cards' included), as device id and
/// channel id.
pub fn present(state: &AppState) -> std::collections::BTreeSet<(String, String)> {
    gpu::for_change(state, state.devices.snapshot(), None)
        .iter()
        .flat_map(|s| s.fan_channels.iter().map(|c| (s.info.id.clone(), c.id.clone())))
        .collect()
}

/// Checks a profile's fan settings like changes on the Fan control page: each
/// channel must be there now (or be in the profile already, as it was: its device
/// may be unplugged), the fields must be [`FAN_FIELDS`] with a `mode`, they must
/// fit the channel, a shared curve must exist, and a graphics card's fans need the
/// rights a speed needs.
pub fn check(state: &AppState, fans: &ProfileFans, before: &ProfileFans) -> Result<(), PutError> {
    let curves = lock(&state.config).fan_curves.clone();
    check_with(state, fans, before, &curves)
}

/// [`check`] with the shared curves `shared` instead of the saved ones: a profile
/// file's import checks its channels against the curves it brings along.
pub fn check_with(
    state: &AppState,
    fans: &ProfileFans,
    before: &ProfileFans,
    shared: &[FanCurve],
) -> Result<(), PutError> {
    let snaps = gpu::for_change(state, state.devices.snapshot(), None);
    let saved = lock(&state.config).fans.clone();
    for (device, channels) in fans {
        let access = gpu::access(state, device);
        for (channel, fields) in channels {
            let at = format!("{device}/{channel}");
            if let Some(key) = fields.keys().find(|k| !FAN_FIELDS.contains(&k.as_str())) {
                return Err(PutError::Invalid(format!(
                    "{at}: a profile sets {}, not {key:?}",
                    FAN_FIELDS.join(", ")
                )));
            }
            if !fields.get("mode").is_some_and(Value::is_string) {
                return Err(PutError::Invalid(format!("{at}: mode is missing")));
            }
            let ch = snaps
                .iter()
                .find(|s| s.info.id == *device)
                .and_then(|s| s.fan_channels.iter().find(|c| c.id == *channel));
            let Some(ch) = ch else {
                let kept = before.get(device).and_then(|m| m.get(channel)) == Some(fields);
                if kept {
                    continue;
                }
                return Err(PutError::NotFound(format!(
                    "no fan channel {channel} on {device}"
                )));
            };
            let base = saved
                .get(device)
                .and_then(|m| m.get(channel))
                .cloned()
                .unwrap_or_default();
            let fields = gpu::prepare(device, &base, fields)?;
            let new = base
                .patched(&whole(&fields))
                .and_then(|c| c.normalize(ch))
                .map_err(|e| PutError::Invalid(format!("{at}: {e}")))?;
            gpu::check(&access, &new)?;
            if let Some(id) = curves::unknown(&new, shared) {
                return Err(PutError::Invalid(format!("{at}: no curve {id:?}")));
            }
        }
    }
    Ok(())
}

/// What the running profile sets on the fans, for `GET /api/fans`.
pub(super) struct Now {
    name: String,
    fans: ProfileFans,
    curves: Vec<FanCurve>,
}

pub(super) fn now(state: &AppState) -> Now {
    let (name, settings) = crate::profile_settings::active(state);
    let curves = lock(&state.config).fan_curves.clone();
    Now {
        name,
        fans: settings.fans,
        curves,
    }
}

/// Adds `"profile"` to a channel's view when the running profile sets it: the
/// profile's name, its fields, and the settings in force (`null`, with `"lost"`,
/// when they don't fit any more and the channel's own settings run).
pub(super) fn extend_view(
    now: &Now,
    v: &mut Value,
    device: &str,
    ch: &FanChannel,
    saved: &FanConfig,
) {
    let Some(fields) = now.fans.get(device).and_then(|m| m.get(&ch.id)) else {
        return;
    };
    let c = with_profile(device, saved, fields, &now.curves);
    v["profile"] = json!({
        "name": now.name,
        "set": fields,
        "config": c.as_ref().map(|c| c.effective(ch)),
        "lost": c.is_none(),
    });
}
