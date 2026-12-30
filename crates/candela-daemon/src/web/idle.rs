//! `/api/idle`: the lighting while the screen is off or the PC is locked, and
//! whether the LCD screens follow (see `session_events.rs`). Windows only:
//! elsewhere nothing reports these events, and the settings are kept but do
//! nothing (`supported` says which).

use super::{ApiError, ApiJson, ApiResult, St, lock};
use crate::state::AppState;
use axum::Json;
use axum::extract::State;
use serde_json::{Map, Value, json};

/// With `here` false (another computer) without whether the PC is locked or its
/// screen off now, which the brightness in force tells too.
fn view(s: &AppState, here: bool) -> Value {
    let idle = lock(&s.config).idle;
    json!({
        "screen_off": idle.screen_off,
        "locked": idle.locked,
        "screens": idle.screens,
        "session": if here { json!(s.session.view()) } else { Value::Null },
        // As a tidy number (an f32 shows its rounding in JSON).
        "dim": if here { json!((f64::from(s.devices.dim()) * 1000.0).round() / 1000.0) } else { Value::Null },
        "supported": cfg!(windows),
    })
}

/// `GET /api/idle`: the settings, what the session reports now, and the brightness
/// factor in force.
pub(super) async fn get(State(s): St, peer: Option<super::Peer>) -> Json<Value> {
    Json(view(&s, super::from_this_pc(peer).is_ok()))
}

/// `PATCH /api/idle` with `{"screen_off": {"action": "dim", "level": 30}}` and/or
/// `"locked"`, `"screens": false`: merged field by field (`null` restores a
/// default), saved, and applied at once.
pub(super) async fn patch(
    State(s): St,
    peer: Option<super::Peer>,
    ApiJson(body): ApiJson<Map<String, Value>>,
) -> ApiResult {
    // What the PC does when its screen is off or it is locked: set on the PC itself.
    super::from_this_pc(peer)?;
    {
        let mut cfg = lock(&s.config);
        cfg.idle = cfg.idle.patched(&body).map_err(ApiError::bad)?;
    }
    s.save_config();
    crate::session_events::apply_dim(&s);
    Ok(Json(view(&s, true)))
}
