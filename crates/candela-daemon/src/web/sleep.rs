//! `PUT /api/devices/{id}/sleep`: what a device shows while the PC sleeps or is off
//! (see `sleep_lighting.rs`). Each device's view has it as `sleep`, with what the
//! device offers.

use super::{ApiError, ApiJson, ApiResult, Peer, St, blocking, device_view, lock};
use crate::sleep_lighting::SleepLook;
use axum::extract::{Path, State};
use serde_json::Value;
use std::sync::Arc;

/// `PUT /api/devices/{id}/sleep` with `{"look": "keep"}`, `{"look": "off"}`,
/// `{"look": "dim", "level": 20}` or `{"look": "effect", "effect": "rainbow"}`:
/// answers the device's view. From this PC only: an effect the device keeps in its
/// flash memory is written into it now (the device must be on), and not again while
/// it stays chosen.
pub(super) async fn put(
    State(s): St,
    peer: Option<Peer>,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult {
    super::from_this_pc(peer)?;
    let choices = s
        .devices
        .sleep_lighting(&id)
        .ok_or_else(|| ApiError::not_found(format!("no device {id}")))?;
    let look = SleepLook::parse(body, &choices).map_err(ApiError::bad)?;
    let old = lock(&s.config).device(&id).sleep;
    if let Some(effect) = look.to_store(&old, &choices) {
        let (st, id2, effect) = (Arc::clone(&s), id.clone(), effect.to_string());
        blocking(move || st.devices.store_sleep_effect(&id2, &effect))
            .await?
            .map_err(ApiError::upstream)?;
    }
    lock(&s.config).devices.entry(id.clone()).or_default().sleep = look;
    s.save_config();
    device_view(&s, &id)
}
