//! Quick lighting (`/api/lighting/quick`): a look that covers the running
//! profile's linked lighting for a while, never saved.

use super::{OK, TestApp};
use crate::profiles;
use crate::state::lock;
use candela_core::Rgb;
use serde_json::{Value, json};

const RAINBOW: &str = r#"{ "name": "Rainbow wave", "effect": { "type": "rainbow_wave", "speed": 0.4 } }"#;

fn body(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

/// What the profile file on disk holds for `name`.
fn saved_profile(app: &TestApp, name: &str) -> Value {
    let text = std::fs::read_to_string(app.dir.join("config.json")).unwrap_or_default();
    let cfg: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    cfg["profiles"][name].clone()
}

#[tokio::test]
async fn a_quick_look_covers_the_lighting_and_is_never_saved() {
    let app = TestApp::new("quick-look");
    let s = &app.state;
    assert_eq!(app.get("/api/lighting/quick").await["quick"], Value::Null);
    let profile_before = lock(&s.config).profiles["Default"].clone();
    let scene_before = app.get("/api/scene").await;
    s.save_config();
    let saved_before = saved_profile(&app, "Default");

    let (status, v) = app.send("PUT", "/api/lighting/quick", json!({ "name": "Green", "effect": { "type": "solid", "color": "#00ff00" } })).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["quick"]["name"], "Green");
    assert_eq!(v["quick"]["effect"]["type"], "solid");
    assert_eq!(v["profile"], "Default");
    // It renders: every linked device shows it.
    {
        let mut engine = lock(&s.engine);
        engine.render(0.0, 0.016, &candela_core::signals::SignalBus::new());
        let mut out = Vec::new();
        engine.device_frame(0, &mut out);
        assert!(!out.is_empty());
        assert!(out.iter().all(|c| *c == Rgb::new(0, 255, 0)), "{out:?}");
    }
    // The profile, the scene the editor loads and the file are as they were.
    assert_eq!(lock(&s.config).profiles["Default"], profile_before);
    assert_eq!(app.get("/api/scene").await, scene_before);
    s.save_config();
    assert_eq!(saved_profile(&app, "Default"), saved_before);
    assert!(!std::fs::read_to_string(app.dir.join("config.json")).unwrap_or_default().contains("Green"));
    // The profile view says so, for the Now block.
    assert_eq!(app.get("/api/profiles").await["quick"]["name"], "Green");

    // Another look replaces it; an edit of the profile keeps it.
    let (status, _) = app.send("PUT", "/api/lighting/quick", body(RAINBOW)).await;
    assert_eq!(status, OK);
    let edit = json!({ "layers": [ { "name": "Edited", "effect": { "type": "solid", "color": "#0000ff" } } ] });
    assert_eq!(app.send("PUT", "/api/scene", edit).await.0, OK);
    assert_eq!(lock(&s.config).profiles["Default"].layers[0].name, "Edited");
    assert_eq!(app.get("/api/scene").await["layers"][0]["name"], "Edited");
    assert_eq!(app.get("/api/lighting/quick").await["quick"]["name"], "Rainbow wave");

    // Back: the profile's own lighting.
    let (status, v) = app.call("DELETE", "/api/lighting/quick", None, &[]).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["quick"], Value::Null);
    assert!(lock(&s.engine).cover().is_none());
    assert_eq!(app.get("/api/profiles").await["quick"], Value::Null);
}

#[tokio::test]
async fn a_quick_look_can_be_in_the_accent_colour() {
    let app = TestApp::new("quick-look-accent");
    let s = &app.state;
    let (status, v) = app.send("PUT", "/api/lighting/quick", json!({ "name": "Accent", "effect": { "type": "solid", "color": "#00ff00" }, "accent": true })).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!((&v["quick"]["accent"], &v["quick"]["effect"]["color"]), (&json!(true), &json!("#00ff00")));
    assert_eq!(app.get("/api/profiles").await["quick"]["accent"], true);
    let shows = || {
        let mut engine = lock(&s.engine);
        // Past the fade a quick look comes in with.
        engine.render(0.0, 10.0, &candela_core::signals::SignalBus::new());
        engine.render(0.0, 0.016, &candela_core::signals::SignalBus::new());
        let mut out = Vec::new();
        engine.device_frame(0, &mut out);
        out[0].to_hex()
    };
    // The accent comes with the appearance settings, and follows them.
    let (_, a) = app.send("PUT", "/api/appearance", json!({ "mode": "dark" })).await;
    assert_eq!((a["led_accent"].as_str(), shows()), (Some("#267bff"), "#267bff".into()));
    let (_, a) = app.send("PUT", "/api/appearance", json!({ "dark": "dracula" })).await;
    assert_eq!((a["led_accent"].as_str(), shows()), (Some("#ff26a3"), "#ff26a3".into()));
    let (_, a) = app.send("PUT", "/api/appearance", json!({ "accent": "graphite" })).await;
    assert_eq!((a["led_accent"].as_str(), shows()), (Some("#ffffff"), "#ffffff".into()));
    let (_, a) = app.send("POST", "/api/appearance/reset", json!({})).await;
    assert_eq!((a["led_accent"].as_str(), shows()), (Some("#2669ff"), "#2669ff".into()));
    // Without the switch, as before.
    let (_, v) = app.send("PUT", "/api/lighting/quick", json!({ "effect": { "type": "solid", "color": "#00ff00" } })).await;
    assert_eq!(v["quick"]["accent"], false);
    assert_eq!(shows(), "#00ff00");
}

#[tokio::test]
async fn bad_quick_looks_are_refused() {
    let app = TestApp::new("quick-look-bad");
    for bad in [
        json!({ "effect": { "type": "no_such_effect" } }),
        json!({ "effect": { "type": "solid", "color": "green" } }),
        json!({ "name": "x".repeat(65), "effect": { "type": "solid", "color": "#00ff00" } }),
        json!({ "effect": { "type": "solid", "color": "#00ff00" }, "accent": "yes" }),
        json!({}),
    ] {
        let (status, v) = app.send("PUT", "/api/lighting/quick", bad.clone()).await;
        assert!(status.is_client_error(), "{bad}: {status} {v}");
    }
    assert!(lock(&app.state.engine).cover().is_none());
    // A look without a name has one.
    let (status, v) = app.send("PUT", "/api/lighting/quick", json!({ "effect": { "type": "spectrum_cycle" } })).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["quick"]["name"], "Quick lighting");
}

#[tokio::test]
async fn a_profile_switch_ends_a_quick_look() {
    let app = TestApp::new("quick-look-switch");
    let s = &app.state;
    assert_eq!(app.send("PUT", "/api/profiles/Game", json!({ "layers": [] })).await.0, OK);

    // By hand.
    assert_eq!(app.send("PUT", "/api/lighting/quick", body(RAINBOW)).await.0, OK);
    assert_eq!(app.send("POST", "/api/profiles/Game/activate", json!({})).await.0, OK);
    assert_eq!(app.get("/api/lighting/quick").await["quick"], Value::Null);
    assert_eq!(lock(&s.engine).scene(), &lock(&s.config).profiles["Game"]);

    // By an automatic rule, and back.
    assert_eq!(app.send("POST", "/api/profiles/Default/activate", json!({})).await.0, OK);
    assert_eq!(app.send("PUT", "/api/lighting/quick", body(RAINBOW)).await.0, OK);
    lock(&s.config).games.auto_profiles =
        serde_json::from_value(json!([{ "process": "game.exe", "profile": "Game" }])).unwrap();
    let mut failed = None;
    profiles::check(s, |p| p.eq_ignore_ascii_case("game.exe"), &mut failed);
    assert_eq!(app.get("/api/profiles").await["active"], "Game");
    assert_eq!(app.get("/api/lighting/quick").await["quick"], Value::Null);
    assert_eq!(app.send("PUT", "/api/lighting/quick", body(RAINBOW)).await.0, OK);
    profiles::check(s, |_| false, &mut failed);
    assert_eq!(app.get("/api/profiles").await["active"], "Default");
    assert_eq!(app.get("/api/lighting/quick").await["quick"], Value::Null);
    // The rules ran without switching: it stays.
    assert_eq!(app.send("PUT", "/api/lighting/quick", body(RAINBOW)).await.0, OK);
    profiles::check(s, |_| false, &mut failed);
    assert_eq!(app.get("/api/lighting/quick").await["quick"]["name"], "Rainbow wave");
}
