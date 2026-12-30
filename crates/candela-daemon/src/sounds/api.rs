//! `/api/sounds`: the sounds an alert or a display's messages may have. See "Sounds"
//! in `docs/develop/api/sound.md`. Everything but the list is for this PC only: sounds are kept and
//! heard there.

use super::built_in::BUILT_IN;
use super::{AddError, MAX_FILE, MAX_SECONDS, MAX_SOUNDS, MAX_STORED, NONE, SoundInfo, VOLUME, WINDOWS};
use crate::state::{AppState, lock};
use crate::web::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc};
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/sounds", get(list).post(upload).layer(DefaultBodyLimit::max(MAX_FILE as usize)))
        .route("/api/sounds/play", post(play))
        .route("/api/sounds/stop", post(stop))
        .route("/api/sounds/{id}", delete(remove))
}

/// What has each sound, by name: alerts, and layers of the on-screen display.
fn used_by(state: &AppState) -> BTreeMap<String, Vec<String>> {
    let cfg = lock(&state.config);
    let alerts = cfg.alerts.iter().map(|a| (&a.sound, a.name.as_str()));
    let layers = cfg.osd.layers.iter().map(|l| (&l.sound, if l.name.is_empty() { "On-screen display" } else { &l.name }));
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (sound, name) in alerts.chain(layers) {
        out.entry(sound.clone()).or_default().push(name.into());
    }
    out
}

fn entry(info: &SoundInfo, used: &BTreeMap<String, Vec<String>>) -> Value {
    let mut v = serde_json::to_value(info).unwrap_or_default();
    v["used_by"] = json!(used.get(&info.id).cloned().unwrap_or_default());
    v
}

/// `GET /api/sounds`: Candela's own and the user's, with what has each, and the
/// limits. `supported` is false where Candela can't play sounds.
async fn list(State(s): St) -> ApiResult {
    let st = Arc::clone(&s);
    let own = blocking(move || st.sounds.list()).await?;
    let used = used_by(&s);
    let built_in: Vec<Value> =
        BUILT_IN.iter().map(|b| json!({ "id": b.id, "name": b.name, "seconds": b.seconds() })).collect();
    Ok(Json(json!({
        "supported": s.sounds.supported(),
        "built_in": built_in,
        "own": own.iter().map(|i| entry(i, &used)).collect::<Vec<_>>(),
        "stored": own.iter().map(|i| i.bytes).sum::<u64>(),
        "limits": {
            "max_sounds": MAX_SOUNDS,
            "max_stored": MAX_STORED,
            "max_bytes": MAX_FILE,
            "max_seconds": MAX_SECONDS,
        },
    })))
}

#[derive(Deserialize)]
struct Upload {
    /// What the user calls the sound (its file name, say).
    #[serde(default)]
    name: String,
}

/// `POST /api/sounds?name=…`: keeps the WAV file sent as the body, made as loud as
/// the other sounds. 201 with its details.
async fn upload(State(s): St, peer: Option<Peer>, Query(q): Query<Upload>, body: Bytes) -> Result<Response, ApiError> {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    let info = blocking(move || st.sounds.add(&q.name, &body)).await?.map_err(|e| match &e {
        AddError::Sound(why) => ApiError::bad(why),
        AddError::Full(why) => ApiError::busy(why),
        AddError::Io(why) => ApiError::internal(why),
    })?;
    tracing::info!("sound {:?} added ({:.1} s)", info.name, info.seconds);
    Ok((StatusCode::CREATED, Json(entry(&info, &BTreeMap::new()))).into_response())
}

/// `DELETE /api/sounds/{id}`: deletes a sound of the user's. Alerts that have it go
/// back to Windows' own, layers to none: `changed` names them.
async fn remove(State(s): St, peer: Option<Peer>, Path(id): Path<String>) -> ApiResult {
    from_this_pc(peer)?;
    let (st, id2) = (Arc::clone(&s), id.clone());
    let deleted = blocking(move || st.sounds.remove(&id2))
        .await?
        .map_err(|e| ApiError::internal(format!("deleting the sound: {e}")))?;
    if !deleted {
        return Err(ApiError::not_found(format!("no sound {id}")));
    }
    let changed = used_by(&s).remove(&id).unwrap_or_default();
    if !changed.is_empty() {
        let mut cfg = lock(&s.config);
        for a in cfg.alerts.iter_mut().filter(|a| a.sound == id) {
            a.sound = WINDOWS.into();
        }
        for l in cfg.osd.layers.iter_mut().filter(|l| l.sound == id) {
            l.sound = NONE.into();
        }
        drop(cfg);
        s.save_config();
    }
    tracing::info!("sound {id} deleted");
    Ok(Json(json!({ "ok": true, "changed": changed })))
}

#[derive(Deserialize)]
struct Play {
    /// One of Candela's or the user's sounds, or Windows' own.
    sound: String,
    /// Percent.
    #[serde(default = "volume")]
    volume: u8,
}

fn volume() -> u8 {
    VOLUME
}

/// `POST /api/sounds/play`: plays a sound on this PC's default output, as an alert
/// would, in place of the last one tried. Answers when it is over: `finished` is
/// false when it was stopped.
async fn play(State(s): St, peer: Option<Peer>, ApiJson(p): ApiJson<Play>) -> ApiResult {
    from_this_pc(peer)?;
    if p.sound == NONE || !s.sounds.exists(&p.sound) {
        return Err(ApiError::not_found(format!("no sound {}", p.sound)));
    }
    let finished = blocking(move || s.sounds.try_out(&p.sound, p.volume)).await?.map_err(ApiError::upstream)?;
    Ok(Json(json!({ "ok": true, "finished": finished })))
}

/// `POST /api/sounds/stop`: stops the sound being tried.
async fn stop(State(s): St, peer: Option<Peer>) -> ApiResult {
    from_this_pc(peer)?;
    s.sounds.stop_trying();
    Ok(Json(json!({ "ok": true })))
}
