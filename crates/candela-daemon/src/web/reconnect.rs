//! `POST /api/devices/{id}/reconnect` and `POST /api/lcds/{id}/reconnect`: the
//! user's "Reconnect" for one device or screen. Its worker ends, dropping its
//! driver and its handle (an SMBus device's bus thread too), and a user's rescan
//! opens it afresh at once, as a restart of the service would: a new handle, a
//! new driver, nothing kept from before (`DeviceManager::close_to_reconnect`,
//! `LcdManager::close_to_reconnect`). The rescan also opens afresh any other
//! device or screen in trouble, as "look for devices again" does. From this PC
//! only.

use super::{ApiError, ApiResult, Peer, St, blocking, from_this_pc};
use crate::state::lock;
use axum::Json;
use axum::extract::{Path, State};
use serde_json::json;
use std::sync::Arc;

/// `POST /api/devices/{id}/reconnect`: `{"notes": [...], "device": {...} | null}`
/// (`null` when the rescan didn't find it again; the notes say why).
pub(super) async fn device(State(s): St, peer: Option<Peer>, Path(id): Path<String>) -> ApiResult {
    from_this_pc(peer)?;
    if !s.devices.snapshot().iter().any(|d| d.info.id == id) {
        return Err(ApiError::not_found(format!("no device {id}")));
    }
    let enabled = lock(&s.config).device(&id).enabled;
    let omen = super::is_omen(&s, &id);
    let (st, id2) = (Arc::clone(&s), id.clone());
    let notes = blocking(move || -> Result<Vec<String>, String> {
        st.devices.close_to_reconnect(&id2, enabled)?;
        // An HP OMEN laptop's keyboard is looked for again, also after a call that
        // failed or didn't answer.
        if omen {
            st.devices.omen_look_again();
        }
        Ok(st.rescan())
    })
    .await?
    .map_err(ApiError::busy)?;
    let device = super::device_view(&s, &id).ok().map(|Json(v)| v);
    Ok(Json(json!({ "notes": notes, "device": device })))
}

/// `POST /api/lcds/{id}/reconnect`: `{"notes": [...], "lcd": {...} | null}`.
pub(super) async fn screen(State(s): St, peer: Option<Peer>, Path(id): Path<String>) -> ApiResult {
    from_this_pc(peer)?;
    if s.lcds.get(&id).is_none() {
        return Err(ApiError::not_found(format!("no LCD screen {id}")));
    }
    if !lock(&s.config).lcd(&id).enabled {
        return Err(ApiError::busy("this screen is turned off; turn it on to open it again"));
    }
    let (st, id2) = (Arc::clone(&s), id.clone());
    let notes = blocking(move || -> Result<Vec<String>, String> {
        st.lcds.close_to_reconnect(&id2)?;
        Ok(st.rescan_lcds())
    })
    .await?
    .map_err(ApiError::busy)?;
    let lcd = super::lcd::one(&s, &id).ok().map(|Json(v)| v);
    Ok(Json(json!({ "notes": notes, "lcd": lcd })))
}
