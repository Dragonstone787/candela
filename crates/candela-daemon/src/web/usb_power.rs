//! `POST /api/devices/{id}/usb-power-saving`: turns off the USB power saving of a
//! Corsair hub that hangs with it on (Windows; see `usb_power.rs`). Each device's
//! view has its state as `usb_power_saving`. From this PC only: it changes the
//! PC's registry, with administrator rights.
//!
//! `POST /api/devices/{id}/usb-reset`: resets the USB connection of one that hung
//! (see `usb_reset.rs`), from this PC only too.

use super::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc};
use crate::usb_power::OffError;
use crate::usb_reset::{ByHand, ResetError};
use axum::Json;
use axum::extract::{Path, State};
use serde_json::{Value, json};
use std::sync::Arc;

/// `POST /api/devices/{id}/usb-power-saving` with `{"off": true}`: `{"on": false,
/// "restart_needed": true}`. Windows applies it when the hub starts again (a
/// replug or a restart of the PC). 404 for an unknown device; 409 where it
/// doesn't apply (another device, not Windows); 403 when the prompt for
/// administrator rights was declined; 502 when Windows refused or kept it on.
pub(super) async fn turn_off(
    State(s): St,
    peer: Option<Peer>,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult {
    from_this_pc(peer)?;
    if body.get("off") != Some(&Value::Bool(true)) {
        return Err(ApiError::bad(r#"send {"off": true}"#));
    }
    let info = s
        .devices
        .snapshot()
        .into_iter()
        .find(|d| d.info.id == id)
        .ok_or_else(|| ApiError::not_found(format!("no device {id}")))?
        .info;
    let hub = s
        .usb_power
        .hub(&info)
        .ok_or_else(|| ApiError::busy("USB power saving can't be changed for this device here"))?;
    let st = Arc::clone(&s);
    let on = blocking(move || st.usb_power.turn_off(hub)).await?.map_err(|e| match e {
        OffError::Declined => ApiError::forbidden("needs administrator rights, which were declined"),
        OffError::Failed(e) => ApiError::upstream(e),
    })?;
    if on {
        return Err(ApiError::upstream("Windows kept USB power saving on"));
    }
    Ok(Json(json!({ "on": false, "restart_needed": true })))
}

/// `POST /api/devices/{id}/usb-reset`: `{"reset": true}` once it is done and the hub is
/// opened again. 404 for an unknown device; 409 where it doesn't apply (another device,
/// not Windows) or the hub isn't hung now; 403 when the prompt for administrator rights
/// was declined; 502 when it couldn't be reset.
pub(super) async fn reset(State(s): St, peer: Option<Peer>, Path(id): Path<String>) -> ApiResult {
    from_this_pc(peer)?;
    let info = s
        .devices
        .snapshot()
        .into_iter()
        .find(|d| d.info.id == id)
        .ok_or_else(|| ApiError::not_found(format!("no device {id}")))?
        .info;
    let st = Arc::clone(&s);
    blocking(move || st.usb_reset.by_hand(&st, &info)).await?.map_err(|e| match e {
        ByHand::NotNow(why) => ApiError::busy(why),
        ByHand::Error(ResetError::Declined) => ApiError::forbidden("needs administrator rights, which were declined"),
        ByHand::Error(e) => ApiError::upstream(e.to_string()),
    })?;
    Ok(Json(json!({ "reset": true })))
}
