//! `GET /api/report`: the problem report (`report/mod.rs`), section by section, for
//! Settings → Expert, which shows it before it is saved. See "Problem report" in
//! `docs/develop/api/status.md`.

use super::{ApiResult, Peer, St, blocking, from_this_pc};
use axum::Json;
use axum::extract::State;
use std::sync::Arc;

/// From this PC only, as the log. Takes a second: it looks at the threads that long.
pub(super) async fn get(State(s): St, peer: Option<Peer>) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    let report = blocking(move || crate::report::from_service(&st, &crate::report::load())).await?;
    Ok(Json(serde_json::to_value(report).map_err(super::ApiError::internal)?))
}
