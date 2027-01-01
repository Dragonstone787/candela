//! The animations' library and trials (Lighting › Game effects):
//!
//! - `GET /api/lighting/animations`: the program's presets, and the user's own
//!   animations and areas, kept in the configuration for every profile.
//! - `PUT /api/lighting/animations` `{"own", "areas"}`: replaces those (a list left out
//!   stays as it is).
//! - `POST /api/lighting/animations/try`: `{"animation"}` plays one once on the lights;
//!   `{"game_effect", "value"}` shows a game effect as if its value were that (an event
//!   or a change plays that level); `{"stop": true}` ends a trial. A trial of a value
//!   ends by itself ten seconds after the last call, so a page closed in the middle
//!   leaves nothing behind. Nothing of it is saved.

use super::{ApiError, ApiJson, ApiResult, St, lock, one_at_a_time, parse_checked};
use crate::state::AppState;
use axum::Json;
use axum::extract::State;
use candela_core::animation::{Animation, area};
use candela_core::game_effects::GameEffect;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Most own animations and own areas, each.
pub(crate) const MAX_OWN: usize = 128;
/// Longest name or id, in characters.
const MAX_NAME: usize = 64;

/// The user's own animations and areas (`/api/lighting/animations`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AnimationLibrary {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub own: Vec<OwnAnimation>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub areas: Vec<OwnArea>,
}

impl AnimationLibrary {
    pub fn is_empty(&self) -> bool {
        self.own.is_empty() && self.areas.is_empty()
    }
}

/// An animation under a name. Kept as it was sent, once it reads: one saved by a newer
/// version, with a motion this one doesn't know, stays in the file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OwnAnimation {
    pub id: String,
    pub name: String,
    pub animation: Value,
}

/// An area under a name, kept the same way.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OwnArea {
    pub id: String,
    pub name: String,
    pub area: Value,
}

/// Why an animation as JSON can't be used, if it can't.
pub(crate) fn animation_problem(v: &Value) -> Option<String> {
    match serde_json::from_value::<Animation>(v.clone()) {
        Ok(a) => a.validate().err(),
        Err(e) => Some(format!("it isn't an animation: {e}")),
    }
}

/// Why an area as JSON can't be used, if it can't.
pub(crate) fn area_problem(v: &Value) -> Option<String> {
    match serde_json::from_value::<candela_core::animation::Area>(v.clone()) {
        Ok(a) => area::validate(&a).err(),
        Err(e) => Some(format!("it isn't an area: {e}")),
    }
}

/// Why a list of `what` (named items with ids) can't be kept, if it can't.
fn names_problem<'a>(what: &str, items: impl Iterator<Item = (&'a str, &'a str)>) -> Option<String> {
    let mut ids = std::collections::HashSet::new();
    for (id, name) in items {
        if name.trim().is_empty() || name.chars().count() > MAX_NAME {
            return Some(format!("a name needs 1 to {MAX_NAME} characters, not “{name}”"));
        }
        if id.trim().is_empty() || id.chars().count() > MAX_NAME {
            return Some(format!("the {what} “{name}” needs an id of 1 to {MAX_NAME} characters"));
        }
        if !ids.insert(id) {
            return Some(format!("two {what}s have the id “{id}”"));
        }
    }
    None
}

/// Why `lib` can't be kept, if it can't. What `kept` has already, exactly so, isn't
/// checked again: an animation a newer version saved, with a motion this one doesn't
/// know, comes back with the list and mustn't stop it from being saved.
pub(crate) fn library_problem(lib: &AnimationLibrary, kept: &AnimationLibrary) -> Option<String> {
    if lib.own.len() > MAX_OWN || lib.areas.len() > MAX_OWN {
        return Some(format!("at most {MAX_OWN} animations and {MAX_OWN} areas"));
    }
    let new_animations = lib.own.iter().filter(|a| !kept.own.contains(a));
    let new_areas = lib.areas.iter().filter(|a| !kept.areas.contains(a));
    names_problem("animation", lib.own.iter().map(|a| (a.id.as_str(), a.name.as_str())))
        .or_else(|| names_problem("area", lib.areas.iter().map(|a| (a.id.as_str(), a.name.as_str()))))
        .or_else(|| new_animations.clone().find_map(|a| animation_problem(&a.animation).map(|e| format!("the animation “{}”: {e}", a.name))))
        .or_else(|| new_areas.clone().find_map(|a| area_problem(&a.area).map(|e| format!("the area “{}”: {e}", a.name))))
}

/// `GET /api/lighting/animations`: `{"presets": [{"id", "group", "name", "animation"}],
/// "own": [...], "areas": [...]}`.
pub(super) async fn get(State(s): St) -> Json<Value> {
    let lib = lock(&s.config).animation_library.clone();
    Json(json!({ "presets": candela_core::animation::presets::presets(), "own": lib.own, "areas": lib.areas }))
}

#[derive(Deserialize)]
pub(super) struct PutBody {
    own: Option<Vec<OwnAnimation>>,
    areas: Option<Vec<OwnArea>>,
}

/// `PUT /api/lighting/animations`: replaces the own animations, the own areas or both.
pub(super) async fn put(State(s): St, ApiJson(body): ApiJson<PutBody>) -> ApiResult {
    one_at_a_time(move || save(&s, body)).await
}

fn save(s: &AppState, body: PutBody) -> ApiResult {
    {
        // Held from reading to writing: of two pages saving at once, each keeps what the
        // other sent.
        let mut config = lock(&s.config);
        let kept = &config.animation_library;
        let lib = AnimationLibrary {
            own: body.own.unwrap_or_else(|| kept.own.clone()),
            areas: body.areas.unwrap_or_else(|| kept.areas.clone()),
        };
        if let Some(why) = library_problem(&lib, kept) {
            return Err(ApiError::bad(why));
        }
        config.animation_library = lib;
    }
    s.save_config();
    Ok(Json(json!({ "ok": true })))
}

/// `POST /api/lighting/animations/try`.
pub(super) async fn try_one(State(s): St, ApiJson(body): ApiJson<serde_json::Map<String, Value>>) -> ApiResult {
    one_at_a_time(move || trial(&s, &body)).await
}

fn trial(s: &AppState, body: &serde_json::Map<String, Value>) -> ApiResult {
    let now = s.now_s();
    if body.get("stop").and_then(Value::as_bool) == Some(true) {
        lock(&s.engine).stop_trial(now);
        return Ok(Json(json!({ "ok": true })));
    }
    if let Some(animation) = body.get("animation") {
        let animation: Animation = parse_checked(animation.clone())?;
        animation.validate().map_err(ApiError::bad)?;
        // Before the engine's lock, which the lights wait for.
        animation.prepare();
        lock(&s.engine).try_animation(animation, now).map_err(ApiError::bad)?;
        return Ok(Json(json!({ "ok": true })));
    }
    if let Some(effect) = body.get("game_effect") {
        let effect: GameEffect = parse_checked(effect.clone())?;
        let Some(value) = body.get("value").and_then(Value::as_f64) else {
            return Err(ApiError::bad("a game effect is tried with a value: {\"game_effect\", \"value\"}"));
        };
        effect.validate().map_err(ApiError::bad)?;
        // (A slider sends the same effect with one value after another.)
        let shown = lock(&s.engine).tries(&effect);
        if !shown {
            effect.prepare();
        }
        lock(&s.engine).try_game_effect(effect, value as f32, now).map_err(ApiError::bad)?;
        let lasts = candela_core::game_effects::TRIAL_S;
        return Ok(Json(json!({ "ok": true, "lasts_s": lasts })));
    }
    Err(ApiError::bad("send {\"animation\"}, {\"game_effect\", \"value\"} or {\"stop\": true}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own(id: &str, name: &str, animation: Value) -> OwnAnimation {
        OwnAnimation { id: id.into(), name: name.into(), animation }
    }

    #[test]
    fn a_library_needs_names_ids_and_what_can_be_drawn() {
        let flash = json!({ "duration_ms": 400, "tracks": [{ "motion": "flash" }] });
        let keys = json!([{ "keys": ["KeyW", "KeyA", "KeyS", "KeyD"] }]);
        let area = |id: &str, area: Value| OwnArea { id: id.into(), name: "WASD".into(), area };
        let ok = AnimationLibrary { own: vec![own("a", "Hit", flash.clone())], areas: vec![area("w", keys.clone())] };
        let none = AnimationLibrary::default();
        assert_eq!(library_problem(&ok, &none), None);
        let twice = AnimationLibrary { own: vec![own("a", "Hit", flash.clone()), own("a", "Other", flash.clone())], ..ok.clone() };
        assert_eq!(library_problem(&twice, &none).unwrap(), "two animations have the id “a”");
        let nameless = AnimationLibrary { own: vec![own("a", " ", flash.clone())], ..ok.clone() };
        assert!(library_problem(&nameless, &none).unwrap().contains("a name needs"));
        let short = AnimationLibrary { own: vec![own("a", "Hit", json!({ "duration_ms": 50, "tracks": [{ "motion": "flash" }] }))], ..ok.clone() };
        assert!(library_problem(&short, &none).unwrap().starts_with("the animation “Hit”: a round lasts 100 to 20000 ms"));
        let unknown = AnimationLibrary { own: vec![own("a", "Hit", json!({ "duration_ms": 400, "tracks": [{ "motion": "warp" }] }))], ..ok.clone() };
        assert!(library_problem(&unknown, &none).unwrap().contains("isn't an animation"));
        // Kept already, as a newer version saved it: it comes back with the list, and stays.
        let more = AnimationLibrary { own: vec![unknown.own[0].clone(), own("b", "Other", flash.clone())], ..ok.clone() };
        assert_eq!(library_problem(&more, &unknown), None);
        let empty = AnimationLibrary { areas: vec![area("w", json!([]))], ..ok.clone() };
        assert!(library_problem(&empty, &none).unwrap().starts_with("the area “WASD”"));
        let many = AnimationLibrary { own: (0..=MAX_OWN).map(|i| own(&i.to_string(), "Hit", flash.clone())).collect(), ..ok };
        assert!(library_problem(&many, &none).unwrap().contains("at most 128"));
    }
}
