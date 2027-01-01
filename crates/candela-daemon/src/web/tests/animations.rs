//! The animations' library, trials, the motions in `/api/effects` and game effects in
//! the scene.

use super::{BAD, OK, TestApp, lock};
use serde_json::json;

fn flash() -> serde_json::Value {
    json!({ "duration_ms": 400, "tracks": [{ "motion": "flash", "colors": ["#ff0000"] }] })
}

#[tokio::test]
async fn the_library_has_the_presets_and_keeps_own_animations_and_areas() {
    let app = TestApp::new("animations-library");
    let v = app.get("/api/lighting/animations").await;
    let presets = v["presets"].as_array().unwrap();
    assert_eq!(presets.len(), candela_core::animation::presets::presets().len());
    assert!(presets.iter().all(|p| p["id"].is_string() && p["group"].is_string() && p["animation"]["tracks"].is_array()));
    assert_eq!((&v["own"], &v["areas"]), (&json!([]), &json!([])));

    let own = json!([{ "id": "a1", "name": "Hit", "animation": flash() }]);
    let areas = json!([{ "id": "wasd", "name": "WASD", "area": [{ "keys": ["KeyW", "KeyA", "KeyS", "KeyD"] }] }]);
    let (status, v) = app.call("PUT", "/api/lighting/animations", Some(json!({ "own": own, "areas": areas })), &[]).await;
    assert_eq!(status, OK, "{v}");
    let v = app.get("/api/lighting/animations").await;
    assert_eq!((&v["own"], &v["areas"]), (&own, &areas));
    // A list left out stays.
    let (status, _) = app.call("PUT", "/api/lighting/animations", Some(json!({ "own": [] })), &[]).await;
    assert_eq!(status, OK);
    let v = app.get("/api/lighting/animations").await;
    assert_eq!((&v["own"], &v["areas"]), (&json!([]), &areas));
    assert!(!lock(&app.state.config).animation_library.is_empty(), "kept in the configuration");

    let short = json!([{ "id": "a1", "name": "Hit", "animation": { "duration_ms": 10, "tracks": [{ "motion": "flash" }] } }]);
    let (status, v) = app.call("PUT", "/api/lighting/animations", Some(json!({ "own": short })), &[]).await;
    assert_eq!(status, BAD);
    assert_eq!(v["error"], "the animation “Hit”: a round lasts 100 to 20000 ms, not 10");
}

#[tokio::test]
async fn trials_play_an_animation_or_a_game_effect_and_stop() {
    let app = TestApp::new("animations-try");
    let (status, v) = app.call("POST", "/api/lighting/animations/try", Some(json!({ "animation": flash() })), &[]).await;
    assert_eq!(status, OK, "{v}");
    let effect = json!({ "when": { "type": "value", "signal": "hp" }, "levels": [{ "from": 0, "animation": flash() }] });
    let (status, v) = app.call("POST", "/api/lighting/animations/try", Some(json!({ "game_effect": effect, "value": 10 })), &[]).await;
    assert_eq!((status, &v["lasts_s"]), (OK, &json!(10.0)), "{v}");
    let (status, _) = app.call("POST", "/api/lighting/animations/try", Some(json!({ "stop": true })), &[]).await;
    assert_eq!(status, OK);
    let (status, v) = app.call("POST", "/api/lighting/animations/try", Some(json!({ "game_effect": effect })), &[]).await;
    assert_eq!(status, BAD);
    assert!(v["error"].as_str().unwrap().contains("with a value"), "{v}");
    let (status, v) = app.call("POST", "/api/lighting/animations/try", Some(json!({ "animation": { "duration_ms": 400, "tracks": [] } })), &[]).await;
    assert_eq!(status, BAD);
    assert!(v["error"].as_str().unwrap().contains("1 to 8 tracks"), "{v}");
    let (status, _) = app.call("POST", "/api/lighting/animations/try", Some(json!({})), &[]).await;
    assert_eq!(status, BAD);
}

#[tokio::test]
async fn the_effects_list_names_the_animation_reaction_and_every_motion() {
    let app = TestApp::new("animations-effects");
    let v = app.get("/api/effects").await;
    let kinds: Vec<&str> = v["reactions"].as_array().unwrap().iter().map(|r| r["kind"].as_str().unwrap()).collect();
    assert!(kinds.contains(&"animation"), "{kinds:?}");
    let motions = v["motions"].as_array().unwrap();
    assert_eq!(motions.len(), candela_core::animation::Motion::ALL.len());
    let ring = motions.iter().find(|m| m["id"] == "ring").unwrap();
    for key in ["group", "uses", "colors", "size", "softness", "seconds", "goes_on"] {
        assert!(ring.get(key).is_some(), "{key}: {ring}");
    }
    let shape = motions.iter().find(|m| m["id"] == "shape").unwrap();
    assert_eq!((&shape["group"], &shape["uses"]), (&json!("shapes"), &json!(["shape", "softness"])), "{shape}");
}

#[tokio::test]
async fn the_scene_keeps_its_game_effects_unless_a_put_names_them() {
    let app = TestApp::new("animations-scene");
    let mut scene = app.get("/api/scene").await;
    let effect = json!({ "id": "hp", "name": "Low health", "when": { "type": "value", "signal": "hp" },
        "levels": [{ "from": 0.0, "animation": flash() }, { "from": 30.0 }] });
    scene["game_effects"] = json!([effect]);
    let (status, v) = app.call("PUT", "/api/scene", Some(scene.clone()), &[]).await;
    assert_eq!(status, OK, "{v}");
    let saved = app.get("/api/scene").await;
    assert_eq!(saved["game_effects"], json!([effect]));
    // An editor of the layers that doesn't know game effects leaves them be.
    let (status, _) = app.call("PUT", "/api/scene", Some(json!({ "layers": scene["layers"], "reactions": [] })), &[]).await;
    assert_eq!(status, OK);
    assert_eq!(app.get("/api/scene").await["game_effects"], json!([effect]));
    let active = app.get("/api/status").await["active_profile"].as_str().unwrap().to_string();
    assert_eq!(app.get(&format!("/api/profiles/{active}")).await["game_effects"], json!([effect]), "in the profile");
    // One out of bounds is refused in words.
    scene["game_effects"] = json!([{ "when": { "type": "value", "signal": "hp" }, "levels": [] }]);
    let (status, v) = app.call("PUT", "/api/scene", Some(scene.clone()), &[]).await;
    assert_eq!(status, BAD);
    assert_eq!(v["error"], "game effect 1: an effect has 1 to 16 levels, this one 0");
    // And `[]` takes them away.
    scene["game_effects"] = json!([]);
    let (status, _) = app.call("PUT", "/api/scene", Some(scene), &[]).await;
    assert_eq!(status, OK);
    assert!(app.get("/api/scene").await.get("game_effects").is_none());
}
