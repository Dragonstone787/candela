//! The records' API: `GET /api/sessions` (the list), `GET /api/sessions/{id}` (one, and
//! the last time the same game ran), `POST /api/sessions/start` and `/stop` (by hand),
//! `DELETE /api/sessions/{id}` and `/api/sessions`. Read wherever the history is
//! (paired computers too, without the programs' names); changed from this PC only.

use super::{DAYS, MOST, Session};
use crate::state::{AppState, lock};
use crate::web::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc};
use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// Longest name a recording gets, characters.
const MAX_NAME: usize = 80;

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/sessions", get(list).delete(delete_all))
        .route("/api/sessions/start", post(start))
        .route("/api/sessions/stop", post(stop))
        .route("/api/sessions/{id}", get(one).delete(delete))
}

/// A record as it is answered: whether it runs now, its icon, and for another computer
/// no program's name (as everywhere: which programs run is private to this PC), so no
/// name at all for a game that is known only by it.
fn view(session: &Session, running: bool, icons: &BTreeMap<String, String>, this_pc: bool) -> Value {
    let mut v = json!(session);
    v["running"] = json!(running);
    if let Some(icon) = session.game.as_ref().and_then(|g| icons.get(g)) {
        v["icon"] = json!(icon);
    }
    if !this_pc && let Some(o) = v.as_object_mut() {
        o.remove("program");
        o.remove("game");
        if session.only_program() {
            o.insert("name".into(), json!(""));
        }
    }
    v
}

/// Every record with whether it runs, the newest first.
fn all(state: &AppState) -> Vec<(Session, bool)> {
    let kept = lock(&state.sessions.kept);
    let mut out = lock(&state.sessions.open).summaries();
    out.sort_by_key(|(s, _)| std::cmp::Reverse(s.begin));
    out.extend(kept.iter().flat_map(|k| k.newest_first()).map(|s| (s.clone(), false)));
    out.sort_by_key(|(s, _)| std::cmp::Reverse(s.begin));
    out
}

/// What the records say of the frame rate: whether this system can measure it, whether
/// the user wants it measured for games, and why it can't be now.
fn frames(state: &AppState) -> Value {
    let wanted = lock(&state.config).history.game_frames;
    json!({ "supported": candela_osd::SUPPORTED, "measured": wanted, "problem": crate::osd::frames_problem(state) })
}

/// `GET /api/sessions[?game=<id>&limit=<n>]`.
async fn list(State(s): St, peer: Option<Peer>, Query(q): Query<HashMap<String, String>>) -> ApiResult {
    crate::history::only(&q, &["game", "limit"])?;
    let limit = match q.get("limit") {
        None => MOST,
        Some(l) => l
            .parse::<usize>()
            .ok()
            .filter(|l| (1..=MOST).contains(l))
            .ok_or_else(|| ApiError::bad(format!("limit must be from 1 to {MOST}")))?,
    };
    let game = q.get("game").cloned();
    let this_pc = from_this_pc(peer).is_ok();
    blocking(move || {
        // Asked for a program by another computer, a record says no more than the list.
        let fits = |r: &Session| game.is_none() || r.game == game && (this_pc || !r.only_program());
        let found: Vec<(Session, bool)> = all(&s).into_iter().filter(|(r, _)| fits(r)).take(limit).collect();
        let icons = if found.is_empty() { BTreeMap::new() } else { crate::programs::icons(&s, !this_pc) };
        let enabled = lock(&s.config).history.enabled;
        let error = lock(&s.sessions.kept).as_ref().and_then(|k| k.error().map(str::to_string));
        Json(json!({
            "enabled": enabled,
            "error": error,
            "sessions": found.iter().map(|(r, running)| view(r, *running, &icons, this_pc)).collect::<Vec<_>>(),
            "most": MOST,
            "days": DAYS,
            "frames": frames(&s),
        }))
    })
    .await
}

/// `GET /api/sessions/{id}`: the record, and as `previous` the one before it of the same
/// game (of the same name, by hand).
async fn one(State(s): St, peer: Option<Peer>, Path(id): Path<String>) -> ApiResult {
    let this_pc = from_this_pc(peer).is_ok();
    blocking(move || {
        let all = all(&s);
        let at = all.iter().position(|(r, _)| r.id == id).ok_or_else(|| ApiError::not_found("no such record"))?;
        let (record, running) = &all[at];
        let previous = all[at + 1..].iter().find(|(r, _)| r.same_as(record));
        let icons = crate::programs::icons(&s, !this_pc);
        Ok(Json(json!({
            "session": view(record, *running, &icons, this_pc),
            "previous": previous.map(|(r, running)| view(r, *running, &icons, this_pc)),
            "frames": frames(&s),
        })))
    })
    .await?
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Start {
    #[serde(default)]
    name: String,
}

/// `POST /api/sessions/start` `{"name": "Cinebench"}`: records until it is stopped.
async fn start(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<Start>) -> ApiResult {
    from_this_pc(peer)?;
    if !lock(&s.config).history.enabled {
        return Err(ApiError::busy("the history is off: nothing is recorded"));
    }
    if lock(&s.sessions.kept).is_none() {
        return Err(ApiError::busy("the history's folder can't be used: nothing is recorded"));
    }
    let name: String = crate::gamelog::sanitize(body.name.trim()).chars().take(MAX_NAME).collect();
    let session = s
        .sessions
        .start(&name, crate::history::now_ms())
        .ok_or_else(|| ApiError::busy("a recording runs already: stop it first"))?;
    Ok(Json(json!({ "session": view(&session, true, &BTreeMap::new(), true) })))
}

/// `POST /api/sessions/stop`: ends the recording by hand and keeps it.
async fn stop(State(s): St, peer: Option<Peer>) -> ApiResult {
    from_this_pc(peer)?;
    blocking(move || {
        let session =
            s.sessions.stop(crate::history::now_ms()).ok_or_else(|| ApiError::busy("no recording runs"))?;
        Ok(Json(json!({ "session": view(&session, false, &BTreeMap::new(), true) })))
    })
    .await?
}

/// `DELETE /api/sessions/{id}`; not while it runs.
async fn delete(State(s): St, peer: Option<Peer>, Path(id): Path<String>) -> ApiResult {
    from_this_pc(peer)?;
    blocking(move || {
        if s.sessions.delete(Some(&id))? > 0 {
            return Ok(Json(json!({ "deleted": 1 })));
        }
        Err(ApiError::not_found("no such record"))
    })
    .await?
}

/// `DELETE /api/sessions`: all but what runs now.
async fn delete_all(State(s): St, peer: Option<Peer>) -> ApiResult {
    from_this_pc(peer)?;
    blocking(move || Ok(Json(json!({ "deleted": s.sessions.delete(None)? })))).await?
}

impl super::SessionService {
    /// Deletes record `id`, or all but those that run now; how many there were.
    fn delete(&self, id: Option<&str>) -> Result<usize, ApiError> {
        let mut kept = lock(&self.kept);
        let (over, open) = {
            let mut open = lock(&self.open);
            let over = open.forget(id).map_err(|()| ApiError::busy("it is being recorded now"))?;
            (over, open.to_file())
        };
        let Some(store) = kept.as_mut() else { return Ok(over) };
        store.write_open(&open);
        Ok(over
            + match id {
                Some(id) => usize::from(store.delete(id)),
                None => store.delete_all(),
            })
    }
}
