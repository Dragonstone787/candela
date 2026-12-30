//! `PUT /api/devices/{id}/screen`: which screen a device shows whose drawing has one
//! to pair (an ELITE LCD cap beside its COMMANDER CORE; see `lcd/pairing.rs`). Such
//! a device's view has it as `screen_pairing`.

use super::{ApiError, ApiJson, ApiResult, Peer, St, blocking, device_view, lock};
use crate::config::Config;
use crate::devices::DeviceSnapshot;
use crate::lcd::LcdSnapshot;
use crate::lcd::pairing::{Pairing, ScreenPick};
use axum::extract::{Path, State};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;

/// The ids a device's screen may have; empty when its drawing has none to pair.
fn prefixes(d: &DeviceSnapshot) -> Vec<String> {
    d.drawing
        .as_ref()
        .and_then(|dr| dr.screen.as_ref())
        .map(|s| s.pairs_with.clone())
        .unwrap_or_default()
}

/// A serial number worth remembering a pick by.
fn serial(s: Option<&str>) -> Option<String> {
    s.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

/// A device's `screen_pairing`: `null` unless its drawing has a screen to pair, else
/// `{screen, how, pick, choices}`: the screen it shows (`null`: none), how it was
/// found (`"picked"`, `"only"`, `"hub"`), the user's pick (`null` automatic,
/// `"none"`, a screen's id, or `"missing"` for a picked screen that isn't there),
/// and the screens it may have (`[{id, name, serial}]`).
pub(super) fn view(d: &DeviceSnapshot, pairs: &HashMap<String, Pairing>, cfg: &Config, lcds: &[LcdSnapshot]) -> Value {
    let prefixes = prefixes(d);
    if prefixes.is_empty() {
        return Value::Null;
    }
    let fits = |l: &&LcdSnapshot| prefixes.iter().any(|p| l.id.starts_with(p.as_str()));
    let pair = pairs.get(&d.info.id);
    let pick = serial(d.info.serial.as_deref())
        .and_then(|own| cfg.screen_picks.iter().find(|p| p.device == own))
        .map(|p| match &p.screen {
            None => json!("none"),
            Some(s) => lcds
                .iter()
                .filter(fits)
                .find(|l| serial(l.info.serial.as_deref()).as_deref() == Some(s.as_str()))
                .map_or_else(|| json!("missing"), |l| json!(l.id)),
        });
    json!({
        "screen": pair.map(|p| p.screen.clone()),
        "how": pair.map(|p| p.how),
        "pick": pick,
        "choices": lcds
            .iter()
            .filter(fits)
            .map(|l| json!({ "id": l.id, "name": l.info.name, "serial": l.info.serial }))
            .collect::<Vec<_>>(),
    })
}

/// `PUT /api/devices/{id}/screen` with `{"screen": "<screen id>"}`, `{"screen":
/// "none"}` (it has no screen) or `{"screen": "auto"}` (Candela works it out):
/// remembered by the device's and the screen's serial numbers, and a screen goes
/// with one device only. Answers the device's view. From this PC only.
pub(super) async fn put(State(s): St, peer: Option<Peer>, Path(id): Path<String>, ApiJson(body): ApiJson<Value>) -> ApiResult {
    super::from_this_pc(peer)?;
    let want = body
        .get("screen")
        .and_then(Value::as_str)
        .ok_or_else(|| ApiError::bad("screen must be a screen id, \"none\" or \"auto\""))?
        .to_string();
    let d = s
        .devices
        .snapshot()
        .into_iter()
        .find(|d| d.info.id == id)
        .ok_or_else(|| ApiError::not_found(format!("no device {id}")))?;
    let prefixes = prefixes(&d);
    if prefixes.is_empty() {
        return Err(ApiError::bad(format!("{} has no screen to pick", d.info.name)));
    }
    let own = serial(d.info.serial.as_deref())
        .ok_or_else(|| ApiError::bad(format!("{} reports no serial number, so Candela can't remember its screen", d.info.name)))?;
    let screen = match want.as_str() {
        "auto" => None,
        "none" => Some(None),
        lcd => {
            let l = s
                .lcds
                .snapshot()
                .into_iter()
                .find(|l| l.id == lcd && prefixes.iter().any(|p| l.id.starts_with(p.as_str())))
                .ok_or_else(|| ApiError::bad(format!("{lcd} isn't a screen {} can have", d.info.name)))?;
            let theirs = serial(l.info.serial.as_deref())
                .ok_or_else(|| ApiError::bad(format!("{} reports no serial number, so Candela can't remember it", l.info.name)))?;
            Some(Some(theirs))
        }
    };
    let snaps = s.devices.snapshot();
    let any_off = {
        let mut cfg = lock(&s.config);
        cfg.screen_picks.retain(|p| p.device != own);
        if let Some(screen) = screen {
            if let Some(theirs) = &screen {
                cfg.screen_picks.retain(|p| p.screen.as_ref() != Some(theirs));
            }
            cfg.screen_picks.push(ScreenPick { device: own, screen });
        }
        snaps.iter().any(|d| !self::prefixes(d).is_empty() && !cfg.device(&d.info.id).enabled)
    };
    s.save_config();
    if any_off {
        // A turned-off device's screen is off with it, and which screen that is may
        // have changed (also for another device, whose screen this one took).
        let st = Arc::clone(&s);
        blocking(move || st.rescan_lcds()).await?;
    }
    device_view(&s, &id)
}
