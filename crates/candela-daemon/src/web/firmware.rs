//! `/api/firmware`: new firmware for the manufacturers' devices (makers/firmware.rs). What
//! changes something is for this PC only. See "New firmware" in
//! `docs/develop/api/makers.md`.

use super::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc};
use crate::makers::firmware;
use crate::update::Decide;
use axum::Json;
use axum::extract::State;
use serde::Deserialize;
use std::sync::Arc;

/// `GET /api/firmware`.
pub(super) async fn list(State(s): St) -> ApiResult {
    Ok(Json(firmware::view(&s)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Choice {
    maker: String,
    product: String,
    version: String,
    choice: Decide,
}

/// `POST /api/firmware/choice` with `{"maker": …, "product": …, "version": "1.4.0",
/// "choice": "later"}`: as for Candela's own updates.
pub(super) async fn choice(State(s): St, peer: Option<Peer>, ApiJson(b): ApiJson<Choice>) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    blocking(move || firmware::decide(&st, &b.maker, &b.product, &b.version, b.choice)).await?.map_err(ApiError::bad)?;
    list(State(s)).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Install {
    maker: String,
    product: String,
    version: String,
}

/// `POST /api/firmware/install` with `{"maker": …, "product": …, "version": "1.4.0"}`: begins
/// it. How far it is: `job` in `GET /api/firmware`.
pub(super) async fn install(State(s): St, peer: Option<Peer>, ApiJson(b): ApiJson<Install>) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    blocking(move || firmware::install(&st, &b.maker, &b.product, &b.version)).await?.map_err(ApiError::bad)?;
    list(State(s)).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Forget {
    maker: String,
    product: String,
}

/// `POST /api/firmware/forget` with `{"maker": …, "product": …}`: the device of an
/// update that was cut off isn't here any more; its note and kept file go.
pub(super) async fn forget(State(s): St, peer: Option<Peer>, ApiJson(b): ApiJson<Forget>) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    blocking(move || firmware::forget_cut_off(&st, &b.maker, &b.product)).await?.map_err(ApiError::bad)?;
    list(State(s)).await
}
