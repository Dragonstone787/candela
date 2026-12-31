//! `GET /api/games`, and the games that light through a maker's program (iCUE,
//! SteelSeries GG, ASUS' service): `GET /api/games/{id}/names` lists what one of them
//! says, `POST /api/games/{id}/names/try` plays a name as if the game had said it. See
//! `docs/develop/api/game-lighting.md`.

use super::{ApiError, ApiJson, ApiResult, Peer, St, from_this_pc};
use crate::chroma::makers::{self, KIND};
use crate::state::{AppState, EventLogEntry, GameEntry, lock};
use axum::Json;
use axum::Router;
use axum::extract::{Path, State};
use axum::routing::{get, post};
use candela_core::signals::Event;
use candela_games::maker_games::{Kind, Maker, NamesView, TRIAL};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

pub(super) fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/games", get(games_view))
        .route("/api/games/{id}/names", get(names))
        .route("/api/games/{id}/names/try", post(try_name))
}

async fn games_view(State(s): St, peer: Option<Peer>) -> Json<Value> {
    let local = from_this_pc(peer).is_ok();
    let games: Vec<Value> = crate::games::shown(&s, local).into_values().filter_map(|g| shown(g, local)).collect();
    let recent: Vec<EventLogEntry> = lock(&s.recent_events).iter().cloned().collect();
    Json(json!({ "games": games, "recent_events": recent }))
}

/// One game of the list. Those of makers' programs say so (`source`, `maker` and the
/// rest at the top). Another computer doesn't learn of a known game that is only
/// installed here.
fn shown(g: GameEntry, local: bool) -> Option<Value> {
    let maker = g.kind == KIND;
    let mut v = serde_json::to_value(&g).ok()?;
    if !maker {
        return Some(v);
    }
    let info = v.pointer_mut("/status/info").map(Value::take).unwrap_or_default();
    if !local && info.get("seen").is_none_or(Value::is_null) {
        return None;
    }
    if let (Some(o), Some(status)) = (info.as_object(), v.get_mut("status").and_then(Value::as_object_mut)) {
        status.remove("info");
        let top = v.as_object_mut()?;
        for (k, x) in o {
            top.insert(k.clone(), x.clone());
        }
    }
    Some(v)
}

fn game_names(s: &AppState, id: &str) -> Result<NamesView, ApiError> {
    s.chroma.makers.names(id).ok_or_else(|| ApiError::not_found("no game of a maker's program has this id"))
}

/// `GET /api/games/{id}/names`.
async fn names(State(s): St, Path(id): Path<String>) -> ApiResult {
    let view = game_names(&s, &id)?;
    let mut v = serde_json::to_value(&view).map_err(ApiError::internal)?;
    if let Some(list) = v.get_mut("names").and_then(Value::as_array_mut) {
        for (n, out) in view.names.iter().zip(list) {
            if let (Some(o), Some(look)) = (out.as_object_mut(), n.look) {
                o.insert("look".into(), json!({ "motion": format!("{:?}", look.motion).to_lowercase(), "seconds": look.seconds() }));
            }
        }
    }
    Ok(Json(v))
}

#[derive(Deserialize)]
struct TryBody {
    name: String,
    /// For a value: the number it plays; else the top of its range.
    #[serde(default)]
    value: Option<f32>,
}

/// `POST /api/games/{id}/names/try` `{"name"}`: the name as if the game had said it, onto
/// the bus (a state for 3 s), and in Candela's own look unless the running profile takes
/// it over.
async fn try_name(State(s): St, Path(id): Path<String>, ApiJson(body): ApiJson<TryBody>) -> ApiResult {
    let view = game_names(&s, &id)?;
    let wanted = body.name.trim();
    let n = view
        .names
        .iter()
        .find(|n| n.name == wanted || n.event == wanted)
        .or_else(|| view.names.iter().find(|n| n.name.eq_ignore_ascii_case(wanted)))
        .ok_or_else(|| ApiError::not_found("the game has no such name"))?;
    let value = body.value.filter(|v| v.is_finite());
    match n.kind {
        Kind::Event => s.push_event(Event::new(&n.event).with_text(&n.name)),
        Kind::State => {
            lock(&s.signals).set_for(&n.event, 1.0, TRIAL);
            s.push_event(Event::new(&n.event).with_text(&n.name));
        }
        Kind::Value => {
            let top = n.range.map_or(100.0, |[_, top]| top);
            lock(&s.signals).set_for(&n.event, value.unwrap_or(top), TRIAL);
        }
    }
    let taken = s.chroma.makers.is_taken(&n.event);
    let title = s.chroma.makers.game_view(&id).map(|g| g.name).unwrap_or_default();
    let maker = Maker::of_id(&id).unwrap_or(view.maker);
    let lit = !taken && n.look.is_some_and(|look| makers::try_look(&s.chroma, maker, &title, &n.name, look, n.kind));
    Ok(Json(json!({ "event": n.event, "kind": n.kind, "taken": taken, "lit": lit })))
}
