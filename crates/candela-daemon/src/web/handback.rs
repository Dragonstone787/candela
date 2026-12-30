//! `GET|POST /api/devices/{id}/hand_back`, `POST /api/devices/{id}/take_back`, and
//! the same under `/api/lcds/{id}/`: handing a device back to its own lighting or
//! its maker's app, and taking it back (`crate::handback`;
//! docs/develop/api/device-connection.md and lcd-screens.md). Handing back and taking back are from this PC only.

use super::{ApiError, Peer, St, blocking, from_this_pc};
use crate::handback::{self, By, Kind, Refusal};
use crate::state::AppState;
use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::json;
use std::sync::Arc;

/// The body of a hand-back; none is the same as `{}`.
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct HandBackBody {
    /// The user knows what the fans that nothing takes over do (see the plan).
    #[serde(default)]
    confirm: bool,
    /// For good: everything that goes is turned off too, which is saved
    /// (`handback::hand_back_always`).
    #[serde(default)]
    always: bool,
}

/// A JSON body that may be left out: none (or only white space) is `T::default()`.
pub(crate) fn optional_body<T: DeserializeOwned + Default>(body: &Bytes) -> Result<T, ApiError> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(T::default());
    }
    serde_json::from_slice(body).map_err(|e| ApiError::bad(format!("the body: {e}")))
}

/// A refusal as an answer. One that needs the user's confirmation (409) comes with
/// the plan and `"needs_confirm": true`.
pub(crate) fn refused(r: Refusal) -> Response {
    match r {
        Refusal::NotFound(e) => ApiError::not_found(e).into_response(),
        Refusal::NotHardware(e) => ApiError::bad(e).into_response(),
        Refusal::NotHandedBack(e) => ApiError::busy(e).into_response(),
        Refusal::Confirm(plan) => {
            let mut v = plan.view();
            v["error"] = json!(
                "some fans would stay at a speed that nothing else changes: hand it back with \"confirm\": true once that is fine"
            );
            v["needs_confirm"] = json!(true);
            (StatusCode::CONFLICT, Json(v)).into_response()
        }
    }
}

async fn plan(s: Arc<AppState>, kind: Kind, id: String) -> Result<Response, ApiError> {
    let view = blocking(move || {
        handback::plan(&s, kind, &id).map(|p| {
            let mut v = p.view();
            v["handed_back"] = handback::view(&s.hand_back.units(), kind, &id);
            v
        })
    })
    .await?;
    Ok(view.map_or_else(refused, |v| Json(v).into_response()))
}

async fn hand_back(
    s: Arc<AppState>,
    peer: Option<Peer>,
    kind: Kind,
    id: String,
    body: Bytes,
) -> Result<Response, ApiError> {
    from_this_pc(peer)?;
    let body: HandBackBody = optional_body(&body)?;
    let done = blocking(move || {
        let outcome = if body.always {
            handback::hand_back_always(&s, kind, &id, body.confirm)
        } else {
            handback::hand_back(&s, kind, &id, By::User, body.confirm)
        };
        outcome.map(|o| o.view(kind, &id))
    })
    .await?;
    Ok(done.map_or_else(refused, |v| Json(v).into_response()))
}

async fn take_back(
    s: Arc<AppState>,
    peer: Option<Peer>,
    kind: Kind,
    id: String,
) -> Result<Response, ApiError> {
    from_this_pc(peer)?;
    let done = blocking(move || handback::take_back(&s, kind, &id)).await?;
    Ok(done.map_or_else(refused, |(members, notes)| {
        Json(json!({ "taken_back": members, "notes": notes })).into_response()
    }))
}

/// `GET /api/devices/{id}/hand_back`: what handing the device back would do.
pub(super) async fn device_plan(
    State(s): St,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    plan(s, Kind::Device, id).await
}

/// `POST /api/devices/{id}/hand_back` with `{"confirm": bool, "always": bool}`
/// (optional).
pub(super) async fn device_hand_back(
    State(s): St,
    peer: Option<Peer>,
    Path(id): Path<String>,
    body: Bytes,
) -> Result<Response, ApiError> {
    hand_back(s, peer, Kind::Device, id, body).await
}

/// `POST /api/devices/{id}/take_back`.
pub(super) async fn device_take_back(
    State(s): St,
    peer: Option<Peer>,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    take_back(s, peer, Kind::Device, id).await
}

/// `GET /api/lcds/{id}/hand_back`.
pub(super) async fn screen_plan(
    State(s): St,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    plan(s, Kind::Screen, id).await
}

/// `POST /api/lcds/{id}/hand_back` with `{"confirm": bool, "always": bool}`
/// (optional).
pub(super) async fn screen_hand_back(
    State(s): St,
    peer: Option<Peer>,
    Path(id): Path<String>,
    body: Bytes,
) -> Result<Response, ApiError> {
    hand_back(s, peer, Kind::Screen, id, body).await
}

/// `POST /api/lcds/{id}/take_back`.
pub(super) async fn screen_take_back(
    State(s): St,
    peer: Option<Peer>,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    take_back(s, peer, Kind::Screen, id).await
}

/// The body of `PUT /api/devices/{id}/hand_to`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HandToBody {
    /// The program, as `hand_to_apps` names it; `null`: Candela keeps it.
    app: Option<String>,
    /// Only these parts (a memory kit's sticks, by id); none: the whole device.
    #[serde(default)]
    parts: Vec<String>,
    /// The user knows what the fans do while it is handed back (see the plan).
    #[serde(default)]
    confirm: bool,
}

/// What `hand_to` refuses.
enum HandToRefusal {
    Api(ApiError),
    Plan(Refusal),
}

/// Saves the device's choice ([`crate::handoff`]) and acts on it at once.
fn hand_to(s: &AppState, id: &str, body: HandToBody) -> Result<(), HandToRefusal> {
    use crate::handoff::lit_by_key;
    let api = HandToRefusal::Api;
    let Some(d) = s.devices.snapshot().into_iter().find(|d| d.info.id == id) else {
        return Err(api(ApiError::not_found(format!("no device {id}"))));
    };
    let choice = match body.app {
        None => None,
        Some(app) => {
            let offered = {
                let cfg = crate::state::lock(&s.config);
                crate::vendors::for_device(&d.info.vendor, &d.info.driver, |a| crate::vendors::matters(a, &cfg, &s.overrides))
            };
            if !offered.contains(&app.as_str()) {
                return Err(api(ApiError::bad(if offered.is_empty() {
                    format!("no lighting program Candela knows drives {}", d.info.name)
                } else {
                    format!("{} can be handed to {}, not {app}", d.info.name, offered.join(", "))
                })));
            }
            let mut parts: Vec<String> = Vec::new();
            for p in body.parts {
                if !d.options.iter().any(|o| o.key == lit_by_key(&p)) {
                    return Err(api(ApiError::bad(format!(
                        "{} has no part {p} to leave to another program",
                        d.info.name
                    ))));
                }
                if !parts.contains(&p) {
                    parts.push(p);
                }
            }
            let mut confirmed = false;
            if parts.is_empty() {
                let plan = handback::plan(s, Kind::Device, id).map_err(HandToRefusal::Plan)?;
                if plan.confirm && !body.confirm {
                    return Err(HandToRefusal::Plan(Refusal::Confirm(Box::new(plan))));
                }
                confirmed = plan.confirm;
            }
            Some(crate::config::HandTo { app, parts, confirmed })
        }
    };
    crate::state::lock(&s.config)
        .devices
        .entry(id.to_string())
        .or_default()
        .hand_to = choice;
    s.save_config();
    s.handoff.forget(id);
    crate::handoff::tick(s);
    Ok(())
}

/// `PUT /api/devices/{id}/hand_to` with `{"app": "iCUE" | null, "parts": [...],
/// "confirm": bool}`: while that program runs, the device (or only those parts)
/// is handed to it (`crate::handoff`). Saved; from this PC only. Answers with the
/// device as `GET /api/devices` shows it.
pub(super) async fn device_hand_to(
    State(s): St,
    peer: Option<Peer>,
    Path(id): Path<String>,
    body: Bytes,
) -> Result<Response, ApiError> {
    from_this_pc(peer)?;
    let body: HandToBody = serde_json::from_slice(&body).map_err(|e| ApiError::bad(format!("the body: {e}")))?;
    let done = blocking(move || hand_to(&s, &id, body).map(|()| super::device_view(&s, &id))).await?;
    match done {
        Ok(view) => Ok(view?.into_response()),
        Err(HandToRefusal::Api(e)) => Err(e),
        Err(HandToRefusal::Plan(r)) => Ok(refused(r)),
    }
}
