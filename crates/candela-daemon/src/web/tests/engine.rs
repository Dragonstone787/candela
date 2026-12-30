//! Profile crossfades, device output curves and the render loop's rest.

use super::*;
use candela_core::{Color, Gamma, OutputCurve, Rgb, SignalBus};

fn solid(color: &str) -> Value {
    json!({ "layers": [ { "name": "Solid", "effect": { "type": "solid", "color": color } } ], "reactions": [] })
}

/// Renders frames 0.1 s apart until the engine stops fading (at most 3 s).
fn finish_fade(app: &TestApp) {
    let mut engine = lock(&app.state.engine);
    for _ in 0..30 {
        if !engine.is_fading() {
            return;
        }
        engine.render(0.0, 0.1, &SignalBus::new());
    }
    panic!("the fade never ended");
}

#[tokio::test]
async fn profile_switches_crossfade_and_edits_stay_instant() {
    let app = TestApp::new("crossfade");
    assert_eq!(app.get("/api/settings").await["profile_fade_ms"], 400);
    let (status, v) = app
        .send("PUT", "/api/profiles/Blue", solid("#0000ff"))
        .await;
    assert_eq!(status, OK, "{v}");
    // Something was shown, so there is something to fade from.
    lock(&app.state.engine).render(0.0, 0.016, &SignalBus::new());
    let (status, v) = app
        .send("POST", "/api/profiles/Blue/activate", json!({}))
        .await;
    assert_eq!(status, OK, "{v}");
    assert!(
        lock(&app.state.engine).is_fading(),
        "switching by hand fades"
    );
    finish_fade(&app);
    // Edits of the running scene don't fade, nor does saving the active profile.
    let (status, v) = app.send("PUT", "/api/scene", solid("#00ff00")).await;
    assert_eq!(status, OK, "{v}");
    assert!(!lock(&app.state.engine).is_fading());
    let (status, _) = app
        .send("PUT", "/api/profiles/Blue", solid("#ff0000"))
        .await;
    assert_eq!(status, OK);
    assert!(!lock(&app.state.engine).is_fading());
    // Auto-profile switches fade too: they go through the same switch.
    {
        let mut ps = lock(&app.state.profile);
        app.state.run_profile(&mut ps, "Default").unwrap();
    }
    assert!(lock(&app.state.engine).is_fading());
    finish_fade(&app);
    // 0 cuts; the setting is capped at 10 s.
    let (status, v) = app
        .send("PATCH", "/api/settings", json!({ "profile_fade_ms": 0 }))
        .await;
    assert_eq!(status, OK, "{v}");
    app.send("POST", "/api/profiles/Blue/activate", json!({}))
        .await;
    assert!(!lock(&app.state.engine).is_fading());
    app.send(
        "PATCH",
        "/api/settings",
        json!({ "profile_fade_ms": 60000 }),
    )
    .await;
    assert_eq!(app.get("/api/settings").await["profile_fade_ms"], 10_000);
    assert_eq!(lock(&app.state.config).profile_fade_ms, 10_000);
}

#[tokio::test]
async fn a_scene_with_a_number_that_is_not_finite_is_refused() {
    let app = TestApp::new("non-finite");
    let before = app.get("/api/scene").await;
    // 1e39 is infinity in an f32: it would be saved as null and break the next start.
    let wave = json!({ "layers": [ { "name": "Wave", "effect": { "type": "rainbow_wave", "angle": 1e39 } } ] });
    let (status, v) = app.send("PUT", "/api/scene", wave.clone()).await;
    assert_eq!(status, BAD, "{v}");
    // Refused at the door (the engine refuses it too, should it get that far).
    let error = v["error"].as_str().unwrap_or_default();
    assert!(error.contains("effect.angle"), "{v}");
    let (status, _) = app.send("PUT", "/api/profiles/Other", wave).await;
    assert_eq!(status, BAD);
    assert_eq!(app.get("/api/scene").await, before);
    assert!(!lock(&app.state.config).profiles.contains_key("Other"));
}

#[tokio::test]
async fn a_device_output_curve_applies_at_once_and_is_saved() {
    let app = TestApp::new("output-curve");
    let id = "virtual:ram1";
    let d = app.device(id).await;
    assert_eq!(d["output"], json!({ "gamma": "srgb", "dither": false }));
    let (status, v) = app
        .send(
            "PATCH",
            &format!("/api/devices/{id}"),
            json!({ "output": { "gamma": "linear", "dither": true } }),
        )
        .await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["output"], json!({ "gamma": "linear", "dither": true }));
    let curve = OutputCurve {
        gamma: Gamma::Linear,
        dither: true,
    };
    assert_eq!(lock(&app.state.config).device(id).output, curve);
    assert_eq!(lock(&app.state.engine).output_curve(id), curve);
    let saved = std::fs::read_to_string(app.dir.join("config.json")).unwrap();
    assert!(saved.contains("\"dither\": true"), "{saved}");
    // A number from 1.0 to 3.0, or nothing.
    let (status, v) = app
        .send(
            "PATCH",
            &format!("/api/devices/{id}"),
            json!({ "output": { "gamma": 2.2 } }),
        )
        .await;
    assert_eq!(
        (status, &v["output"]),
        (OK, &json!({ "gamma": 2.2, "dither": false }))
    );
    let (status, v) = app
        .send(
            "PATCH",
            &format!("/api/devices/{id}"),
            json!({ "output": { "gamma": 5 } }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert!(
        v["error"]
            .as_str()
            .unwrap()
            .contains("a number from 1.0 to 3.0"),
        "{v}"
    );
    // Back to the default: left out of the configuration again.
    app.send(
        "PATCH",
        &format!("/api/devices/{id}"),
        json!({ "output": { "gamma": "srgb" } }),
    )
    .await;
    assert!(lock(&app.state.engine).output_curve(id).is_default());
    let saved = std::fs::read_to_string(app.dir.join("config.json")).unwrap();
    assert!(!saved.contains("\"output\""), "{saved}");
}

#[tokio::test]
async fn strobes_offered_by_the_effects_catalog_flash_at_most_three_times_a_second() {
    let app = TestApp::new("strobe");
    let effects = app.get("/api/effects").await;
    let strobe = effects["reactions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["kind"] == "strobe")
        .unwrap();
    assert!(strobe["example"]["hz"].as_f64().unwrap() <= 3.0, "{strobe}");
}

#[tokio::test]
async fn the_render_loop_rests_on_a_still_scene_and_wakes_for_changes() {
    let app = TestApp::new("rest");
    let s = Arc::clone(&app.state);
    app.send("PUT", "/api/scene", solid("#ff0000")).await;
    let render = crate::render::spawn(Arc::clone(&s)).unwrap();
    let wait = |what: &str, done: &dyn Fn() -> bool, within: Duration| {
        let deadline = Instant::now() + within;
        while !done() {
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let red = Color::from_rgb8(Rgb::new(255, 0, 0));
    wait(
        "it rests on a still scene",
        &|| lock(&s.stats).idle,
        Duration::from_secs(5),
    );
    assert!(lock(&s.engine).canvas().iter().all(|c| *c == red));
    // An edit is drawn at once, well before the next keep-alive frame.
    app.send("PUT", "/api/scene", solid("#0000ff")).await;
    let blue = Color::from_rgb8(Rgb::new(0, 0, 255));
    wait(
        "the edit is drawn",
        &|| lock(&s.engine).canvas().iter().all(|c| *c == blue),
        Duration::from_millis(900),
    );
    // A moving scene keeps it drawing.
    app.send(
        "PUT",
        "/api/scene",
        json!({ "layers": [ { "effect": { "type": "rainbow_wave" } } ] }),
    )
    .await;
    wait(
        "it draws while things move",
        &|| !lock(&s.stats).idle,
        Duration::from_millis(900),
    );
    // With the lights off and no preview open, nothing that goes out can change.
    app.send("PATCH", "/api/settings", json!({ "brightness": 0.0 }))
        .await;
    wait(
        "it rests with the lights off",
        &|| lock(&s.stats).idle,
        Duration::from_secs(5),
    );
    app.send("PATCH", "/api/settings", json!({ "brightness": 1.0 }))
        .await;
    wait(
        "it wakes when they come back on",
        &|| !lock(&s.stats).idle,
        Duration::from_millis(900),
    );
    s.shutdown.store(true, Ordering::SeqCst);
    render.join().unwrap();
}

#[tokio::test]
async fn runs_of_a_zone_can_be_placed_as_rings() {
    let app = TestApp::new("ring-parts");
    let id = "virtual:ram1";
    let n = app.device(id).await["zones"][0]["led_count"]
        .as_u64()
        .unwrap();
    assert!(n >= 4, "{n}");
    let ring = json!({ "zone": 0, "start": 0, "count": n / 2, "ring": true, "x": 10, "y": 10, "w": 20, "h": 20 });
    let (status, v) = app
        .send(
            "PATCH",
            &format!("/api/devices/{id}"),
            json!({ "parts": [ring] }),
        )
        .await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["parts"][0]["ring"], true);
    assert!(lock(&app.state.config).device(id).parts[0].ring);
    // The run's LEDs sit round the part's rectangle (centre 20, 20 on the canvas).
    let layout = app.get("/api/layout").await;
    let d = layout["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["id"] == id)
        .unwrap();
    let start = d["led_start"].as_u64().unwrap() as usize;
    let leds = &layout["leds"].as_array().unwrap()[start..start + (n / 2) as usize];
    for l in leds {
        let (x, y) = (
            l[0].as_f64().unwrap() * 100.0,
            l[1].as_f64().unwrap() * 100.0,
        );
        let r = ((x - 20.0).powi(2) + (y - 20.0).powi(2)).sqrt();
        assert!((r - 9.0).abs() < 0.01, "on a circle of radius 9: {x} {y}");
    }
}

#[tokio::test]
async fn the_effects_catalog_says_how_to_show_each_setting_and_reactions_have_theirs() {
    let app = TestApp::new("described");
    let effects = app.get("/api/effects").await;
    let rainbow = effects["effects"].as_array().unwrap().iter().find(|e| e["kind"] == "rainbow_wave").unwrap();
    let param = |key: &str| rainbow["params"].as_array().unwrap().iter().find(|p| p["key"] == key).cloned().unwrap();
    assert_eq!(param("speed")["show"], "speed", "{rainbow}");
    assert_eq!(param("angle")["show"], "direction");
    assert_eq!(param("saturation")["label"], "Colour strength");
    // Every reaction lists a setting for each of its example's values.
    for r in effects["reactions"].as_array().unwrap() {
        let keys: Vec<&str> = r["params"].as_array().unwrap().iter().map(|p| p["key"].as_str().unwrap()).collect();
        for k in r["example"].as_object().unwrap().keys().filter(|k| *k != "type") {
            assert!(keys.contains(&k.as_str()), "{}: no setting for {k}", r["kind"]);
        }
    }
}

#[tokio::test]
async fn pause_and_slow_motion_hold_for_a_while_and_are_never_saved() {
    let app = TestApp::new("clock");
    assert_eq!(app.get("/api/scene/clock").await["speed"], 1.0);
    let (status, v) = app.send("PUT", "/api/scene/clock", json!({ "speed": 0.25 })).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["hold_s"], crate::web::lighting::CLOCK_HOLD.as_secs());
    assert_eq!(lock(&app.state.engine).time_scale(), 0.25);
    assert_eq!(app.get("/api/scene/clock").await["speed"], 0.25);
    let (status, _) = app.send("PUT", "/api/scene/clock", json!({ "speed": 2 })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    app.send("PUT", "/api/scene/clock", json!({ "speed": 1 })).await;
    assert_eq!(lock(&app.state.engine).time_scale(), 1.0);
    let saved = std::fs::read_to_string(app.dir.join("config.json")).unwrap_or_default();
    assert!(!saved.contains("clock") && !saved.contains("time_scale"), "{saved}");
}

#[tokio::test]
async fn saved_looks_and_own_palettes_are_kept_in_the_configuration() {
    let app = TestApp::new("library");
    assert_eq!(app.get("/api/lighting/library").await, json!({ "looks": [], "palettes": [] }));
    let lib = json!({
        "looks": [{ "name": "Evening", "scene": { "layers": [{ "name": "Rainbow", "enabled": true, "effect": { "type": "rainbow_wave" } }], "reactions": [] } }],
        "palettes": [{ "name": "Sunrise", "stops": [{ "pos": 0, "color": "#ff4400" }, { "pos": 1, "color": "#ffdd00" }] }],
    });
    let (status, v) = app.send("PUT", "/api/lighting/library", lib.clone()).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(app.get("/api/lighting/library").await, lib);
    let saved = std::fs::read_to_string(app.dir.join("config.json")).unwrap();
    assert!(saved.contains("\"lighting_library\"") && saved.contains("Sunrise"), "{saved}");
    let (status, v) = app.send("PUT", "/api/lighting/library", json!({ "looks": [{ "name": "", "scene": {} }] })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(app.get("/api/lighting/library").await, lib, "a refused library changes nothing");
}
