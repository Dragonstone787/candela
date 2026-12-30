//! `/api/lcd/windows`: dashboard windows, screens shown in a window on a monitor.
//! See "Dashboard windows" in `docs/develop/api/lcd-screens.md`.

use super::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc};
use crate::lcd::window::{self, MAX_NAME, MAX_PIXELS, MAX_SIDE, MAX_WINDOWS, MIN_SIDE, WindowScreen};
use crate::state::lock;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde_json::{Map, Value, json};
use std::sync::Arc;
use std::time::Duration;

/// The fields a window has.
const FIELDS: [&str; 3] = ["name", "width", "height"];

fn not_found(id: &str) -> ApiError {
    ApiError::not_found(format!("no dashboard window {id}"))
}

fn entry(w: &WindowScreen) -> Value {
    json!({ "id": w.id, "name": w.name, "width": w.width, "height": w.height })
}

/// The name and size in `body`, with those of `cur` where it has none; checked.
fn read(body: &Map<String, Value>, cur: Option<&WindowScreen>) -> Result<(String, u32, u32), ApiError> {
    if let Some(k) = body.keys().find(|k| !FIELDS.contains(&k.as_str())) {
        return Err(ApiError::bad(format!("unknown field {k}")));
    }
    let side = |key: &str, cur: Option<u32>| match body.get(key) {
        None => cur.ok_or_else(|| ApiError::bad(format!("{key} is missing"))),
        Some(v) => v
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| ApiError::bad(format!("{key} must be a whole number of pixels"))),
    };
    let width = side("width", cur.map(|w| w.width))?;
    let height = side("height", cur.map(|w| w.height))?;
    window::check_size(width, height).map_err(ApiError::bad)?;
    let name = match body.get("name") {
        None => cur.map_or_else(|| "Dashboard window".to_string(), |w| w.name.clone()),
        Some(Value::String(n)) => window::tidy_name(n).map_err(ApiError::bad)?,
        Some(_) => return Err(ApiError::bad("name must be text")),
    };
    Ok((name, width, height))
}

/// `GET /api/lcd/windows`: the dashboard windows and the limits.
pub(super) async fn list(State(s): St) -> Json<Value> {
    let windows = lock(&s.config).window_screens.clone();
    Json(json!({
        "windows": windows.iter().map(entry).collect::<Vec<_>>(),
        "limits": {
            "max_windows": MAX_WINDOWS,
            "min_side": MIN_SIDE,
            "max_side": MAX_SIDE,
            "max_pixels": MAX_PIXELS,
            "max_name": MAX_NAME,
        },
    }))
}

/// `POST /api/lcd/windows`: a new dashboard window (201, with the window). It is a
/// screen from then on, in `/api/lcds`.
pub(super) async fn create(
    State(s): St,
    peer: Option<Peer>,
    ApiJson(body): ApiJson<Map<String, Value>>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    from_this_pc(peer)?;
    let (name, width, height) = read(&body, None)?;
    let w = {
        let mut cfg = lock(&s.config);
        if cfg.window_screens.len() >= MAX_WINDOWS {
            return Err(ApiError::busy(format!("there are {MAX_WINDOWS} dashboard windows already")));
        }
        let w = WindowScreen {
            id: window::next_id(&cfg.window_screens),
            name,
            width,
            height,
        };
        // A number used before starts afresh.
        cfg.lcds.remove(&w.id);
        cfg.window_screens.push(w.clone());
        w
    };
    s.save_config();
    let st = Arc::clone(&s);
    blocking(move || st.rescan_lcds()).await?;
    Ok((StatusCode::CREATED, Json(entry(&w))))
}

/// `PATCH /api/lcd/windows/{id}`: renames or resizes a window (answers with it).
/// Its screen is opened again as it is now; the dashboard stays.
pub(super) async fn patch(
    State(s): St,
    peer: Option<Peer>,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Map<String, Value>>,
) -> ApiResult {
    from_this_pc(peer)?;
    let find = |list: &[WindowScreen]| list.iter().find(|w| w.id == id).cloned();
    let cur = find(&lock(&s.config).window_screens).ok_or_else(|| not_found(&id))?;
    let (name, width, height) = read(&body, Some(&cur))?;
    let next = WindowScreen {
        name,
        width,
        height,
        ..cur.clone()
    };
    if next != cur {
        {
            let mut cfg = lock(&s.config);
            let w = cfg.window_screens.iter_mut().find(|w| w.id == id).ok_or_else(|| not_found(&id))?;
            *w = next.clone();
        }
        s.save_config();
        // The old screen hands over first, so the rescan opens it at once.
        let (st, id) = (Arc::clone(&s), id.clone());
        blocking(move || {
            st.lcds.stop(&id);
            st.lcds.wait_stopped(&id, Duration::from_secs(5));
            st.rescan_lcds();
        })
        .await?;
    }
    Ok(Json(entry(&next)))
}

/// `DELETE /api/lcd/windows/{id}`: removes a window and its dashboard settings.
pub(super) async fn delete(State(s): St, peer: Option<Peer>, Path(id): Path<String>) -> ApiResult {
    from_this_pc(peer)?;
    {
        let mut cfg = lock(&s.config);
        let before = cfg.window_screens.len();
        cfg.window_screens.retain(|w| w.id != id);
        if cfg.window_screens.len() == before {
            return Err(not_found(&id));
        }
        cfg.lcds.remove(&id);
    }
    s.save_config();
    let st = Arc::clone(&s);
    blocking(move || st.rescan_lcds()).await?;
    Ok(Json(json!({ "ok": true })))
}
