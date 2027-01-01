//! Size limits for scenes (`candela_core::scene::limits`): every way a scene comes
//! in refuses one that is too big with 400, and a saved one still loads.

use super::*;
use crate::config::load_for_service;
use candela_core::SignalBus;

fn layer(n: usize) -> Value {
    json!({ "name": format!("L{n}"), "effect": { "type": "solid", "color": "#102030" } })
}

/// A scene of `layers` solid layers and `reactions` reactions.
fn scene(layers: usize, reactions: usize) -> Value {
    let reactions: Vec<Value> = (0..reactions)
        .map(|i| json!({ "event": format!("game.e{i}"), "effect": { "type": "flash", "color": "#ffffff" } }))
        .collect();
    json!({ "layers": (0..layers).map(layer).collect::<Vec<_>>(), "reactions": reactions })
}

/// A gradient whose palette has `n` stops.
fn stops(n: usize) -> Value {
    let stops: Vec<Value> = (0..n)
        .map(|i| json!({ "pos": i as f32 / n as f32, "color": "#ff0000" }))
        .collect();
    json!({ "layers": [ { "name": "Gradient", "effect": { "type": "gradient", "palette": stops } } ] })
}

#[tokio::test]
async fn scenes_over_the_limits_are_refused_by_every_route() {
    let app = TestApp::new("scene-limits");
    let before = app.get("/api/scene").await;

    let (status, v) = app.send("PUT", "/api/scene", scene(65, 0)).await;
    assert_eq!(status, BAD, "{v}");
    assert_eq!(v["error"], "too many layers: 65 (at most 64)");
    let (status, v) = app.send("PUT", "/api/scene", stops(65)).await;
    assert_eq!(status, BAD, "{v}");
    assert_eq!(v["error"], "layer 1 (Gradient): too many palette stops: 65 (at most 64)");
    assert_eq!(app.get("/api/scene").await, before, "nothing changed");

    let (status, v) = app.send("PUT", "/api/profiles/Big", scene(1, 129)).await;
    assert_eq!(status, BAD, "{v}");
    assert_eq!(v["error"], "too many reactions: 129 (at most 128)");
    let (status, _) = app.call("GET", "/api/profiles/Big", None, &[]).await;
    assert_eq!(status, NOT_FOUND, "not saved");

    let file = json!({ "kind": "candela-profile", "format": 1, "name": "Shared", "scene": scene(65, 0) });
    let (status, v) = app.send("POST", "/api/profiles/import", file).await;
    assert_eq!(status, BAD, "{v}");
    assert_eq!(v["error"], "scene: too many layers: 65 (at most 64)");

    let (status, v) = app
        .send("PUT", "/api/devices/virtual:keyboard/scene", scene(65, 0))
        .await;
    assert_eq!(status, BAD, "{v}");
    assert_eq!(v["error"], "too many layers: 65 (at most 64)");
    let (status, v) = app.send("PUT", "/api/groups/memory/scene", stops(65)).await;
    assert_eq!(status, BAD, "{v}");
    assert_eq!(v["error"], "layer 1 (Gradient): too many palette stops: 65 (at most 64)");
    assert_eq!(app.get("/api/scene").await, before, "nothing changed");

    // Up to the limits is fine.
    for (method, uri, body) in [
        ("PUT", "/api/scene", scene(64, 128)),
        ("PUT", "/api/profiles/Big", scene(64, 128)),
        ("PUT", "/api/devices/virtual:keyboard/scene", stops(64)),
        ("PUT", "/api/groups/memory/scene", stops(64)),
    ] {
        let (status, v) = app.send(method, uri, body).await;
        assert_eq!(status, OK, "{method} {uri}: {v}");
    }
    let file = json!({ "kind": "candela-profile", "format": 1, "name": "Shared", "scene": scene(64, 0) });
    let (status, v) = app.send("POST", "/api/profiles/import", file).await;
    assert_eq!(status, OK, "{v}");
}

/// A body without devices keeps the saved device scenes, which aren't counted
/// again: what was sent is checked.
#[tokio::test]
async fn only_what_was_sent_is_counted() {
    let app = TestApp::new("scene-limits-kept");
    let (status, v) = app
        .send("PUT", "/api/devices/virtual:keyboard/scene", scene(64, 0))
        .await;
    assert_eq!(status, OK, "{v}");
    let (status, v) = app.send("PUT", "/api/scene", scene(64, 0)).await;
    assert_eq!(status, OK, "{v}");
    let now = app.get("/api/scene").await;
    assert_eq!(now["layers"].as_array().unwrap().len(), 64);
    assert_eq!(now["devices"]["virtual:keyboard"]["layers"].as_array().unwrap().len(), 64);
}

/// A configuration saved before the limits (or edited by hand) keeps its scene:
/// it loads, runs and can still be read and exported.
#[tokio::test]
async fn a_saved_scene_over_the_limits_still_loads() {
    let dir = std::env::temp_dir().join(format!("candela-web-{}-scene-limits-saved", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.json");
    let file = json!({ "active_profile": "Huge", "profiles": { "Huge": scene(100, 200) } });
    std::fs::write(&path, file.to_string()).unwrap();

    let (mut cfg, _) = load_for_service(&path).unwrap();
    assert_eq!(cfg.profiles["Huge"].layers.len(), 100, "nothing set aside");
    cfg.ensure_profiles();
    let overrides = Overrides {
        demo: true,
        no_hid: true,
        ..Default::default()
    };
    let state = AppState::new(cfg, path, overrides);
    state.rescan();
    let app = TestApp { state, dir };
    {
        let mut ps = lock(&app.state.profile);
        app.state.run_profile(&mut ps, "Huge").unwrap();
    }
    lock(&app.state.engine).render(0.0, 0.016, &SignalBus::new());

    let now = app.get("/api/scene").await;
    assert_eq!(now["layers"].as_array().unwrap().len(), 100);
    assert_eq!(now["reactions"].as_array().unwrap().len(), 200);
    let saved = app.get("/api/profiles/Huge").await;
    assert_eq!(saved["layers"].as_array().unwrap().len(), 100);
    // Turning a layer off sends the whole scene, so that is refused, with a message
    // that says what to remove.
    let (status, v) = app.send("PUT", "/api/scene", now.clone()).await;
    assert_eq!(status, BAD, "{v}");
    assert_eq!(v["error"], "too many layers: 100 (at most 64)");
    // Saving the configuration for something else keeps the scene.
    app.state.save_config();
    let (cfg, _) = load_for_service(&app.dir.join("config.json")).unwrap();
    assert_eq!(cfg.profiles["Huge"].layers.len(), 100);
}

/// `n` shapes, as eight tracks an animation: each stands still, so nothing of it has to be
/// worked out.
fn shapes(n: usize) -> Vec<Value> {
    let track = json!({ "motion": "shape", "shape": { "keyframes": [{ "at": 0, "form": "circle", "x": 0.5, "y": 0.5, "w": 1, "h": 1 }] } });
    vec![json!({ "duration_ms": 1000, "tracks": vec![track; 8] }); n / 8]
}

fn effects(n: usize) -> Value {
    let levels = |some: &[Value]| -> Vec<Value> { some.iter().enumerate().map(|(i, a)| json!({ "from": i, "animation": a })).collect() };
    let effect = |(i, some): (usize, &[Value])| json!({ "id": format!("e{i}"), "when": { "type": "value", "signal": "mem.load" }, "levels": levels(some) });
    shapes(n).chunks(10).enumerate().map(effect).collect()
}

/// What is sent and what is kept count together, or the scene couldn't be saved again.
#[tokio::test]
async fn game_effects_that_are_kept_count_with_the_reactions_sent() {
    let app = TestApp::new("scene-limits-kept");
    let reactions = |n: usize| -> Vec<Value> {
        let rule = |mut a: Value| {
            a["type"] = json!("animation");
            json!({ "event": "hit", "effect": a })
        };
        shapes(n).into_iter().map(rule).collect()
    };
    let (status, v) = app.send("PUT", "/api/scene", json!({ "layers": [], "game_effects": effects(160) })).await;
    assert_eq!(status, OK, "{v}");
    let before = app.get("/api/scene").await;
    let (status, v) = app.send("PUT", "/api/scene", json!({ "layers": [], "reactions": reactions(160) })).await;
    assert_eq!(status, BAD, "{v}");
    assert_eq!(v["error"], "too many shapes in its animations together: 320 (at most 256)");
    assert_eq!(app.get("/api/scene").await, before, "nothing changed");
    let (status, v) = app.send("PUT", "/api/scene", json!({ "layers": [], "reactions": reactions(96) })).await;
    assert_eq!(status, OK, "{v}");
    let (status, v) = app.send("PUT", "/api/scene", app.get("/api/scene").await).await;
    assert_eq!(status, OK, "as it was read: {v}");
}

/// What may take seconds to read and work out waits for its turn away from the web
/// server's own threads, which answer meanwhile.
#[tokio::test]
async fn whole_scenes_are_read_one_at_a_time_while_everything_else_is_answered() {
    let app = TestApp::new("scene-turn");
    let (go, wait) = std::sync::mpsc::channel::<()>();
    let (began, begins) = tokio::sync::oneshot::channel();
    let here = std::thread::current().id();
    let first = tokio::spawn(crate::web::one_at_a_time(move || {
        let _ = began.send(());
        let _ = wait.recv();
        Ok(std::thread::current().id())
    }));
    begins.await.unwrap();
    let file = json!({ "kind": "candela-profile", "format": 1, "name": "Shared", "scene": scene(1, 0) });
    let sent = [
        ("PUT", "/api/scene", scene(1, 0)),
        ("PUT", "/api/profiles/Big", scene(1, 0)),
        ("POST", "/api/profiles/import", file),
        ("PUT", "/api/lighting/animations", json!({ "own": [] })),
        ("PUT", "/api/lighting/library", json!({ "looks": [], "palettes": [] })),
        ("POST", "/api/lighting/animations/try", json!({ "animation": { "duration_ms": 400, "tracks": [{ "motion": "flash" }] } })),
    ];
    let app = Arc::new(app);
    let others: Vec<_> = sent
        .into_iter()
        .map(|(method, uri, body)| {
            let app = Arc::clone(&app);
            (uri, tokio::spawn(async move { app.send(method, uri, body).await }))
        })
        .collect();
    for _ in 0..20 {
        assert!(app.get("/api/scene").await["layers"].is_array(), "answered");
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    for (uri, waits) in &others {
        assert!(!waits.is_finished(), "{uri} didn't wait for its turn");
    }
    go.send(()).unwrap();
    assert_ne!(first.await.unwrap().unwrap(), here, "on a thread of its own");
    for (uri, done) in others {
        let (status, v) = done.await.unwrap();
        assert_eq!(status, OK, "{uri}: {v}");
    }
}
