//! `/api/lcd/pictures`: pictures for LCD dashboards. See "Pictures for dashboards"
//! in `docs/develop/api/lcd-layouts.md`.

use super::{ApiError, ApiResult, Peer, St, blocking, from_this_pc};
use crate::lcd::pictures::{AddError, MAX_PICTURES, MAX_STORED, PictureInfo, valid_id};
use crate::state::{AppState, lock};
use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use candela_lcd::picture::{ALBUM_ART, Limits, PictureError};
use candela_lcd::render::Layout;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;

/// The largest upload, [`Limits::max_bytes`].
pub(super) const BODY_LIMIT: usize = 16 << 20;

fn not_found(id: &str) -> ApiError {
    ApiError::not_found(format!("no picture {id}"))
}

/// Which screens' dashboards draw each picture, by picture id.
fn used_by(s: &AppState) -> BTreeMap<String, Vec<String>> {
    let cfg = lock(&s.config);
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (screen, settings) in &cfg.lcds {
        let in_turn = settings.turn.iter().flat_map(|t| &t.layouts);
        for v in settings.layout.iter().chain(settings.rules.iter().map(|r| &r.layout)).chain(in_turn) {
            let Ok(layout) = serde_json::from_value::<Layout>(v.clone()) else {
                continue;
            };
            for name in layout.image_names() {
                let screens = out.entry(name.to_string()).or_default();
                if !screens.contains(screen) {
                    screens.push(screen.clone());
                }
            }
        }
    }
    out
}

/// Which layouts kept under "My layouts" draw each picture, by name, by picture id.
fn kept_by(s: &AppState) -> BTreeMap<String, Vec<String>> {
    let cfg = lock(&s.config);
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for saved in &cfg.screen_layouts {
        for name in saved.layout.image_names() {
            let layouts = out.entry(name.to_string()).or_default();
            if !layouts.contains(&saved.name) {
                layouts.push(saved.name.clone());
            }
        }
    }
    out
}

fn entry(info: &PictureInfo, used: &BTreeMap<String, Vec<String>>, kept: &BTreeMap<String, Vec<String>>) -> Value {
    let mut v = serde_json::to_value(info).unwrap_or_default();
    v["used_by"] = json!(used.get(&info.id).cloned().unwrap_or_default());
    v["used_by_layouts"] = json!(kept.get(&info.id).cloned().unwrap_or_default());
    v
}

/// `GET /api/lcd/pictures`: the kept pictures, newest first, with the screens that
/// draw each; the name of the song's cover; and the limits.
pub(super) async fn list(State(s): St) -> ApiResult {
    let st = Arc::clone(&s);
    let pictures = blocking(move || st.pictures.list()).await?;
    let (used, kept) = (used_by(&s), kept_by(&s));
    let limits = Limits::default();
    Ok(Json(json!({
        "pictures": pictures.iter().map(|p| entry(p, &used, &kept)).collect::<Vec<_>>(),
        "album_art": ALBUM_ART,
        "album_art_used_by": used.get(ALBUM_ART).cloned().unwrap_or_default(),
        "stored": pictures.iter().map(|p| p.bytes).sum::<u64>(),
        "limits": {
            "max_pictures": MAX_PICTURES,
            "max_stored": MAX_STORED,
            "max_bytes": limits.max_bytes,
            "max_side": limits.max_side,
            "max_pixels": limits.max_pixels,
            "max_gif_pixels": limits.max_gif_pixels,
            "max_frames": limits.max_frames,
            "still_side": limits.still_side,
            "animation_side": limits.animation_side,
            "animation_pixels": limits.animation_pixels,
        },
    })))
}

#[derive(Deserialize)]
pub(super) struct Upload {
    /// What the user calls the picture (its file name, say).
    #[serde(default)]
    name: String,
}

/// `POST /api/lcd/pictures?name=…`: keeps the PNG, JPEG or GIF sent as the body,
/// decoded, checked and encoded again. From this PC only. 201 with its details.
pub(super) async fn upload(
    State(s): St,
    peer: Option<Peer>,
    Query(q): Query<Upload>,
    body: Bytes,
) -> Result<Response, ApiError> {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    let info = blocking(move || st.pictures.add(&q.name, &body))
        .await?
        .map_err(|e| {
            let status = match &e {
                AddError::Picture(PictureError::Unsupported) => StatusCode::UNSUPPORTED_MEDIA_TYPE,
                AddError::Picture(PictureError::TooLarge(_)) => StatusCode::PAYLOAD_TOO_LARGE,
                AddError::Picture(PictureError::Invalid(_)) => StatusCode::BAD_REQUEST,
                AddError::Full(_) => StatusCode::CONFLICT,
                AddError::Io(_) => StatusCode::INTERNAL_SERVER_ERROR,
            };
            ApiError(status, e.to_string())
        })?;
    Ok((StatusCode::CREATED, Json(entry(&info, &BTreeMap::new(), &BTreeMap::new()))).into_response())
}

/// `GET /api/lcd/pictures/{id}`: the picture as Candela keeps it (PNG, JPEG or
/// GIF). An id always shows the same picture, so it may be cached for good.
pub(super) async fn file(State(s): St, Path(id): Path<String>) -> Result<Response, ApiError> {
    if !valid_id(&id) {
        return Err(not_found(&id));
    }
    let (st, id2) = (Arc::clone(&s), id.clone());
    let (format, bytes) = blocking(move || st.pictures.file(&id2))
        .await?
        .ok_or_else(|| not_found(&id))?;
    Ok((
        [
            (header::CONTENT_TYPE, format.mime()),
            (header::CACHE_CONTROL, "private, max-age=31536000, immutable"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        bytes,
    )
        .into_response())
}

/// `DELETE /api/lcd/pictures/{id}`: deletes a picture; dashboards that draw it show
/// nothing in its place. From this PC only.
pub(super) async fn delete(State(s): St, peer: Option<Peer>, Path(id): Path<String>) -> ApiResult {
    from_this_pc(peer)?;
    let (st, id2) = (Arc::clone(&s), id.clone());
    let deleted = blocking(move || st.pictures.remove(&id2))
        .await?
        .map_err(|e| ApiError::internal(format!("deleting the picture: {e}")))?;
    if !deleted {
        return Err(not_found(&id));
    }
    Ok(Json(json!({ "deleted": id })))
}
