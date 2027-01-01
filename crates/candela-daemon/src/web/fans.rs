//! `/api/fans`: fan control. See "Fan control" in `docs/develop/api/fans.md`.

use super::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc};
use crate::fans::{self, PutError, measure};
use axum::Json;
use axum::extract::{Path, State};
use serde_json::{Map, Value};
use std::sync::Arc;

/// `GET /api/fans`: every channel with its state and settings, the sensors curves
/// can follow, and the presets.
pub(super) async fn list(State(s): St) -> ApiResult {
    // Blocking: the graphics cards' fans are read through their drivers.
    Ok(Json(blocking(move || fans::view_all(&s)).await?))
}

/// `PUT /api/fans/{device}/{channel}`: changes a channel's settings (merged into the
/// saved ones) and returns the channel once they apply. Fan writes are from this PC
/// only.
pub(super) async fn put_one(
    State(s): St,
    peer: Option<Peer>,
    Path((device, channel)): Path<(String, String)>,
    ApiJson(body): ApiJson<Map<String, Value>>,
) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    match blocking(move || fans::put(&st, &device, &channel, &body)).await? {
        Ok(view) => Ok(Json(view)),
        Err(PutError::NotFound(m)) => Err(ApiError::not_found(m)),
        Err(PutError::Invalid(m)) => Err(ApiError::bad(m)),
        Err(PutError::NeedsAdmin(m)) => Err(ApiError::forbidden(m)),
    }
}

fn answer(r: Result<Value, PutError>) -> ApiResult {
    match r {
        Ok(view) => Ok(Json(view)),
        Err(PutError::NotFound(m)) => Err(ApiError::not_found(m)),
        Err(PutError::Invalid(m)) => Err(ApiError::bad(m)),
        Err(PutError::NeedsAdmin(m)) => Err(ApiError::forbidden(m)),
    }
}

/// `POST /api/fans/curves`: makes a shared curve (and assigns `channels`).
pub(super) async fn create_curve(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<Map<String, Value>>) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    answer(blocking(move || fans::create_curve(&st, &body)).await?)
}

/// `PUT /api/fans/curves/{id}`: changes a shared curve (and which channels follow it).
pub(super) async fn update_curve(
    State(s): St,
    peer: Option<Peer>,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Map<String, Value>>,
) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    answer(blocking(move || fans::update_curve(&st, &id, &body)).await?)
}

#[derive(serde::Deserialize)]
pub(super) struct DeleteCurve {
    #[serde(default)]
    release: bool,
}

/// `GET /api/fans/safety`: the critical-temperature override's settings, and
/// whether it is on now.
pub(super) async fn get_safety(State(s): St) -> Json<Value> {
    Json(fans::get_safety(&s))
}

/// `PUT /api/fans/safety`: changes the override's settings (merged; `null`
/// restores a default).
pub(super) async fn put_safety(
    State(s): St,
    peer: Option<Peer>,
    ApiJson(body): ApiJson<Map<String, Value>>,
) -> ApiResult {
    // Fan safety is the PC's own business: never turned off from another computer.
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    answer(blocking(move || fans::put_safety(&st, &body)).await?)
}

/// `POST /api/fans/imported/keep`: keeps the fan settings a file brought as they are.
pub(super) async fn keep_imported(State(s): St, peer: Option<Peer>) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    answer(blocking(move || fans::unkept::keep(&st)).await?)
}

/// `DELETE /api/fans/curves/{id}[?release=true]`: removes a shared curve.
pub(super) async fn delete_curve(
    State(s): St,
    peer: Option<Peer>,
    Path(id): Path<String>,
    axum::extract::Query(q): axum::extract::Query<DeleteCurve>,
) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    answer(blocking(move || fans::delete_curve(&st, &id, q.release)).await?)
}

/// `GET /api/fans/test`: the test run going on, or the last one (`null` without one).
pub(super) async fn get_test(State(s): St) -> ApiResult {
    Ok(Json(blocking(move || measure::view(&s)).await?))
}

/// `POST /api/fans/test`: starts a test run of `channels`.
pub(super) async fn start_test(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<Map<String, Value>>) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    answer(blocking(move || measure::start(&st, &body)).await?)
}

/// `POST /api/fans/test/keep`: whoever started the run is still there.
pub(super) async fn keep_test(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<Map<String, Value>>) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    answer(blocking(move || measure::keep(&st, &body)).await?)
}

/// `POST /api/fans/test/stop`: ends it.
pub(super) async fn stop_test(State(s): St, peer: Option<Peer>) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    Ok(Json(blocking(move || measure::stop(&st)).await?))
}

/// `DELETE /api/fans/{device}`: forgets the fan settings of a device that is missing
/// now; 409 while it is there.
pub(super) async fn forget_device(State(s): St, peer: Option<Peer>, Path(device): Path<String>) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    match blocking(move || fans::forget_missing(&st, &device)).await? {
        Err(PutError::Invalid(m)) => Err(ApiError::conflict(m)),
        r => answer(r),
    }
}

/// `DELETE /api/fans/{device}/{channel}/measured`: forgets what a run measured.
pub(super) async fn forget_measured(
    State(s): St,
    peer: Option<Peer>,
    Path((device, channel)): Path<(String, String)>,
) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    answer(blocking(move || measure::forget(&st, &device, &channel)).await?)
}
