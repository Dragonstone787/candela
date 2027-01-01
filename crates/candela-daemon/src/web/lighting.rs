//! The lighting editor's helpers (Lighting › Effects):
//!
//! - `/api/scene/clock`: Pause and slow motion, to judge an effect. The layers'
//!   animations run at a share of their speed on the devices themselves (see
//!   `Engine::set_time_scale`). It isn't saved: it goes back to normal speed
//!   [`CLOCK_HOLD`] after the last request, so a page closed while paused never
//!   leaves the lights standing still; the editor asks again while it shows.
//! - `/api/lighting/library`: saved looks (a whole scene under a name) and own
//!   palettes, kept in the configuration for every profile and every browser.
//! - `/api/lighting/quick`: quick lighting, the Now block's looks. One effect
//!   covers the running profile's linked layers on every linked device for a
//!   while (`Engine::set_cover`): nothing of the profile changes and nothing is
//!   saved. Device and group scenes ("This device only", a group's effects),
//!   reactions, the brightness and the Lights switch stay as they are. It ends
//!   with `DELETE`, a profile switch (by hand, an automatic rule, an alert) and
//!   the service's restart.

use super::{ApiError, ApiJson, ApiResult, St, lock, parse_checked};
use crate::state::AppState;
use axum::Json;
use axum::extract::State;
use candela_core::effects::EffectSpec;
use candela_core::palette::PaletteSpec;
use candela_core::scene::{LayerSpec, SceneSpec};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// How long a slowed or paused clock holds after the last request.
pub(crate) const CLOCK_HOLD: Duration = Duration::from_secs(180);
/// Counts the clock's requests: a hold ends only if no request came after it.
static CLOCK_ASKED: AtomicU64 = AtomicU64::new(0);

/// `GET /api/scene/clock`: `{ "speed": 1 }` (1 as set, 0.25 slow, 0 paused).
pub(super) async fn clock_get(State(s): St) -> Json<Value> {
    Json(json!({ "speed": lock(&s.engine).time_scale() }))
}

#[derive(Deserialize)]
pub(super) struct ClockBody {
    speed: f32,
}

/// `PUT /api/scene/clock` `{ "speed": 0.25 }`: runs the layers at that share of
/// their speed (0 to 1) for [`CLOCK_HOLD`], then at full speed again.
pub(super) async fn clock_put(State(s): St, ApiJson(body): ApiJson<ClockBody>) -> ApiResult {
    if !body.speed.is_finite() || !(0.0..=1.0).contains(&body.speed) {
        return Err(ApiError::bad("speed is from 0 (paused) to 1 (as set)"));
    }
    lock(&s.engine).set_time_scale(body.speed);
    let asked = CLOCK_ASKED.fetch_add(1, Ordering::Relaxed) + 1;
    if body.speed < 1.0 {
        let state = s.clone();
        tokio::spawn(async move {
            tokio::time::sleep(CLOCK_HOLD).await;
            if CLOCK_ASKED.load(Ordering::Relaxed) == asked {
                lock(&state.engine).set_time_scale(1.0);
            }
        });
    }
    Ok(Json(json!({ "speed": body.speed, "hold_s": CLOCK_HOLD.as_secs() })))
}

/// Most looks and own palettes the library keeps, each.
pub(crate) const MAX_LIBRARY: usize = 64;
/// Longest name of a look or a palette, in characters.
const MAX_NAME: usize = 64;

/// Saved looks and own palettes (`/api/lighting/library`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LightingLibrary {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub looks: Vec<Look>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub palettes: Vec<OwnPalette>,
}

impl LightingLibrary {
    pub fn is_empty(&self) -> bool {
        self.looks.is_empty() && self.palettes.is_empty()
    }
}

/// A whole scene (layers and reactions) under a name. The scene is kept as it
/// was sent, once it reads as a scene: a look saved by a newer version, with an
/// effect this one doesn't know, stays in the file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Look {
    pub name: String,
    pub scene: Value,
}

/// Colour stops under a name, offered next to the built-in palettes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OwnPalette {
    pub name: String,
    pub stops: Value,
}

/// `GET /api/lighting/library`: `{ "looks": [...], "palettes": [...] }`.
pub(super) async fn library_get(State(s): St) -> Json<Value> {
    let lib = lock(&s.config).lighting_library.clone();
    Json(json!({ "looks": lib.looks, "palettes": lib.palettes }))
}

/// Why `lib` can't be kept, if it can't.
pub(crate) fn library_problem(lib: &LightingLibrary) -> Option<String> {
    if lib.looks.len() > MAX_LIBRARY || lib.palettes.len() > MAX_LIBRARY {
        return Some(format!("at most {MAX_LIBRARY} looks and {MAX_LIBRARY} palettes"));
    }
    let names = lib.looks.iter().map(|l| &l.name).chain(lib.palettes.iter().map(|p| &p.name));
    if let Some(n) = names.into_iter().find(|n| n.trim().is_empty() || n.chars().count() > MAX_NAME) {
        return Some(format!("a name needs 1 to {MAX_NAME} characters, not “{n}”"));
    }
    for look in &lib.looks {
        match serde_json::from_value::<SceneSpec>(look.scene.clone()) {
            Ok(scene) => {
                // A look can come from a file someone sent: one that couldn't run isn't kept.
                if let Err(e) = scene.check_limits() {
                    return Some(format!("the look “{}”: {e}", look.name));
                }
            }
            Err(e) => return Some(format!("the look “{}” isn't a scene: {e}", look.name)),
        }
    }
    for p in &lib.palettes {
        match serde_json::from_value::<PaletteSpec>(p.stops.clone()) {
            Ok(PaletteSpec::Stops(stops)) if stops.len() >= 2 => {}
            _ => return Some(format!("the palette “{}” needs two colour stops or more", p.name)),
        }
    }
    None
}

/// `PUT /api/lighting/library`: replaces the looks and the palettes.
pub(super) async fn library_put(State(s): St, ApiJson(lib): ApiJson<LightingLibrary>) -> ApiResult {
    super::one_at_a_time(move || {
        if let Some(why) = library_problem(&lib) {
            return Err(ApiError::bad(why));
        }
        lock(&s.config).lighting_library = lib;
        s.save_config();
        Ok(Json(json!({ "ok": true })))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_library_needs_names_scenes_and_stops() {
        let look = |name: &str, scene: Value| Look { name: name.into(), scene };
        let pal = |name: &str, stops: Value| OwnPalette { name: name.into(), stops };
        let rainbow = json!({ "layers": [{ "name": "Rainbow", "effect": { "type": "rainbow_wave" } }] });
        let stops = json!([{ "pos": 0, "color": "#ff0000" }, { "pos": 1, "color": "#0000ff" }]);
        let ok = LightingLibrary { looks: vec![look("Evening", rainbow.clone())], palettes: vec![pal("Mine", stops.clone())] };
        assert_eq!(library_problem(&ok), None);
        let bad = LightingLibrary { looks: vec![look(" ", rainbow.clone())], ..Default::default() };
        assert!(library_problem(&bad).unwrap().contains("name"));
        let bad = LightingLibrary { looks: vec![look("Odd", json!({ "layers": 3 }))], ..Default::default() };
        assert!(library_problem(&bad).unwrap().contains("isn't a scene"));
        let layer = rainbow["layers"][0].clone();
        let bad = LightingLibrary { looks: vec![look("Tall", json!({ "layers": vec![layer; 65] }))], ..Default::default() };
        assert!(library_problem(&bad).unwrap().contains("too many layers"));
        // A look from a file has a binding without a signal where it followed a sensor of another PC.
        let unset = json!({ "layers": [{ "name": "Drive", "effect": { "type": "gauge", "value": { "signal": "", "input": [30, 70], "output": [0, 1] } } }] });
        assert_eq!(library_problem(&LightingLibrary { looks: vec![look("Drive", unset)], ..Default::default() }), None);
        let bad = LightingLibrary { palettes: vec![pal("Preset", json!("fire"))], ..Default::default() };
        assert!(library_problem(&bad).unwrap().contains("two colour stops"));
        let many = LightingLibrary { palettes: vec![pal("P", stops); MAX_LIBRARY + 1], ..Default::default() };
        assert!(library_problem(&many).unwrap().contains("at most"));
    }
}

/// The quick look's name when the request gives none.
const QUICK_NAME: &str = "Quick lighting";

/// What `GET /api/lighting/quick` says, and `quick` in the profile view (`GET
/// /api/profiles`, the live status): `{ "name", "effect", "accent" }` of the quick
/// look covering the profile's lighting, or `null`.
pub(crate) fn quick_view(s: &AppState) -> Value {
    match lock(&s.engine).cover() {
        Some([layer, ..]) => json!({ "name": layer.name, "effect": layer.effect, "accent": layer.accent }),
        _ => Value::Null,
    }
}

/// `GET /api/lighting/quick`: `{ "quick": { "name", "effect", "accent" } | null, "profile" }`.
pub(super) async fn quick_get(State(s): St) -> Json<Value> {
    Json(json!({ "quick": quick_view(&s), "profile": s.active_profile() }))
}

#[derive(Deserialize, Serialize)]
pub(super) struct QuickBody {
    effect: EffectSpec,
    /// What the Now block calls it ("Rainbow wave"); [`QUICK_NAME`] without one.
    #[serde(default)]
    name: Option<String>,
    /// The effect draws in shades of the accent colour ([`LayerSpec::accent`]).
    #[serde(default)]
    accent: bool,
}

/// `PUT /api/lighting/quick` `{ "effect": {...}, "name": "Rainbow wave" }`: the
/// effect covers the running profile's linked layers (checked as a layer's
/// effect is) until `DELETE`, a profile switch or a restart. Answers like `GET`.
pub(super) async fn quick_put(State(s): St, ApiJson(body): ApiJson<Value>) -> ApiResult {
    let body: QuickBody = parse_checked(body)?;
    let name = body.name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).unwrap_or_else(|| QUICK_NAME.into());
    if name.chars().count() > MAX_NAME {
        return Err(ApiError::bad(format!("the name takes at most {MAX_NAME} characters")));
    }
    let layer = LayerSpec { accent: body.accent, ..LayerSpec::new(name, body.effect) };
    SceneSpec { layers: vec![layer.clone()], ..Default::default() }
        .check_limits()
        .map_err(ApiError::bad)?;
    {
        // Under the profile lock: a profile switch comes before or after, whole.
        let _ps = lock(&s.profile);
        let fade = s.profile_fade();
        lock(&s.engine).set_cover(Some(vec![layer]), fade).map_err(ApiError::bad)?;
    }
    Ok(quick_get(State(s)).await)
}

/// `DELETE /api/lighting/quick`: the profile's own lighting again (nothing
/// happens when no quick look covers it). Answers like `GET`.
pub(super) async fn quick_delete(State(s): St) -> ApiResult {
    {
        let _ps = lock(&s.profile);
        let fade = s.profile_fade();
        lock(&s.engine).set_cover(None, fade).map_err(ApiError::bad)?;
    }
    Ok(quick_get(State(s)).await)
}
