//! Tags of the running scene's parts, so that two pages (the app and a phone) can't
//! silently overwrite each other's effects: `GET` gives the part's `ETag`, and a
//! `PUT` or `DELETE` with it in `If-Match` is refused (412) once the part changed. A
//! request without `If-Match` saves as it always did.

use super::{ApiError, assets};
use axum::Json;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use candela_core::{DeviceScene, SceneSpec};

/// The tag of the linked effects: the layers, the reactions and the game effects.
/// What devices and groups have of their own isn't in it (those have editors and tags
/// of their own). A scene without game effects keeps the tag it had before there were
/// any.
pub(super) fn linked(scene: &SceneSpec) -> String {
    if scene.game_effects.is_empty() {
        of(&(&scene.layers, &scene.reactions))
    } else {
        of(&(&scene.layers, &scene.reactions, &scene.game_effects))
    }
}

/// The tag of a device's or a group's own effects (`None`: it is linked).
pub(super) fn own(scene: Option<&DeviceScene>) -> String {
    of(&scene)
}

fn of(part: &impl serde::Serialize) -> String {
    assets::etag(&serde_json::to_vec(part).unwrap_or_default())
}

/// Refuses a request made for another state of the part than the one tagged `now`.
/// A tag may come back weak: a long answer goes packed to other computers.
pub(super) fn check(headers: &HeaderMap, now: &str) -> Result<(), ApiError> {
    let mut named = headers
        .get_all(header::IF_MATCH)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .map(|t| t.trim().trim_start_matches("W/"))
        .peekable();
    if named.peek().is_none() || named.any(|t| t == "*" || t == now) {
        return Ok(());
    }
    Err(ApiError(
        StatusCode::PRECONDITION_FAILED,
        "these effects were changed somewhere else meanwhile".into(),
    ))
}

/// An answer with the part's tag.
pub(super) fn tagged(tag: &str, body: impl serde::Serialize) -> Response {
    let tag = HeaderValue::from_str(tag).expect("an ETag is ASCII");
    ([(header::ETAG, tag)], Json(body)).into_response()
}
