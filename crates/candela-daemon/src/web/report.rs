//! `GET /api/report`: the problem report (`report/mod.rs`), section by section, for
//! Settings → Expert, which shows it before it is saved; `POST /api/report/mask`: a
//! page's text with the same values hidden. See "Problem report" in
//! `docs/develop/api/status.md`.

use super::{ApiResult, Peer, St, blocking, from_this_pc};
use axum::Json;
use axum::extract::State;
use serde_json::{Value, json};
use std::sync::Arc;

/// From this PC only, as the log. Takes a second: it looks at the threads that long.
pub(super) async fn get(State(s): St, peer: Option<Peer>) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    let report = blocking(move || crate::report::from_service(&st, &crate::report::load())).await?;
    Ok(Json(serde_json::to_value(report).map_err(super::ApiError::internal)?))
}

/// The most a text to mask may hold.
const MASK_MOST: usize = 256 * 1024;

/// `POST /api/report/mask` `{ "text": "..." }`: the text as a problem report would
/// show it. It changes nothing, so a paired computer may ask too.
pub(super) async fn mask(State(s): St, super::ApiJson(body): super::ApiJson<Value>) -> ApiResult {
    let Some(text) = body.get("text").and_then(Value::as_str).map(str::to_string) else {
        return Err(super::ApiError::bad("text is missing"));
    };
    if text.len() > MASK_MOST {
        return Err(super::ApiError::bad(format!("text is longer than {} KB", MASK_MOST / 1024)));
    }
    let st = Arc::clone(&s);
    let text = blocking(move || crate::report::mask_text(&st, &text)).await?;
    Ok(Json(json!({ "text": text })))
}
