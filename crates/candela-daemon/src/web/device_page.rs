//! A device's page of its own, which its manufacturer's package describes
//! (`candela_core::page`): its buttons and drawing areas. The page itself is in the device's
//! view. See "A device's own page" in `docs/develop/api/devices.md`.

use super::{ApiError, ApiJson, ApiResult, Peer, St, blocking, device_view, from_this_pc};
use crate::devices::{AskError, PageAsk};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use candela_core::page::{Shape, Touch, TouchKind};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::sync::Arc;

/// Presses or touches something, and saves what that changed of the device's settings.
async fn change(s: &Arc<crate::state::AppState>, id: &str, what: PageAsk) -> Result<(), ApiError> {
    let before = super::snapshot(s, id)?;
    ask(s, id, what).await?;
    super::keep_changed_by_page(s, id, &before.options);
    let after = super::snapshot(s, id)?;
    if (before.zones, before.drawing) != (after.zones, after.drawing) {
        let st = Arc::clone(s);
        blocking(move || st.rebuild_engine()).await?;
    }
    Ok(())
}

async fn ask(s: &Arc<crate::state::AppState>, id: &str, ask: PageAsk) -> Result<Vec<Shape>, ApiError> {
    let (st, id2) = (Arc::clone(s), id.to_string());
    blocking(move || st.devices.page(&id2, ask)).await?.map_err(|e| match e {
        AskError::NoDevice => ApiError::not_found(format!("no device {id}")),
        AskError::Unsupported(e) => ApiError::not_found(e),
        AskError::Failed(e) => ApiError(StatusCode::CONFLICT, e),
    })
}

/// `GET /api/devices/{id}/page`: what the device's sensors measure now, by their ids on its
/// page. Its fans are in `GET /api/fans`.
pub(super) async fn readings(State(s): St, Path(id): Path<String>) -> ApiResult {
    super::snapshot(&s, &id)?;
    let of = |full: &str| full.strip_prefix(&id)?.strip_prefix('/').map(str::to_string);
    let read = s.fans.device_sensors();
    let readings: Map<String, Value> = read
        .iter()
        .filter_map(|r| Some((of(&r.id)?, json!({ "label": r.label, "kind": r.kind, "value": r.value, "unit": r.unit }))))
        .collect();
    Ok(Json(json!({ "readings": readings })))
}

#[derive(Deserialize)]
pub(super) struct Press {
    button: String,
}

/// `POST /api/devices/{id}/page/press` with `{"button": "fill"}`. Answers with the device.
/// From this PC only, as its settings are.
pub(super) async fn press(State(s): St, peer: Option<Peer>, Path(id): Path<String>, ApiJson(b): ApiJson<Press>) -> ApiResult {
    from_this_pc(peer)?;
    change(&s, &id, PageAsk::Press(b.button)).await?;
    device_view(&s, &id)
}

/// `GET /api/devices/{id}/page/areas/{area}`: what a drawing area shows now.
pub(super) async fn area(State(s): St, Path((id, area)): Path<(String, String)>) -> ApiResult {
    let shapes = ask(&s, &id, PageAsk::Draw(area)).await?;
    Ok(Json(json!({ "shapes": shapes })))
}

#[derive(Deserialize)]
pub(super) struct At {
    what: TouchKind,
    x: f32,
    y: f32,
}

/// `POST /api/devices/{id}/page/areas/{area}` with `{"what": "down", "x": 12, "y": 30}`: a
/// click or drag on it. Answers with the device when it ends. From this PC only.
pub(super) async fn touch(
    State(s): St,
    peer: Option<Peer>,
    Path((id, area)): Path<(String, String)>,
    ApiJson(b): ApiJson<At>,
) -> ApiResult {
    from_this_pc(peer)?;
    let done = b.what == TouchKind::Up;
    change(&s, &id, PageAsk::Touch(Touch { area, what: b.what, x: b.x, y: b.y })).await?;
    if done { device_view(&s, &id) } else { Ok(Json(json!({ "ok": true }))) }
}
