//! Games that light the devices through a maker's SDK: `GET /api/chroma`, their
//! settings and their libraries.

use super::*;

fn patch(games: Value) -> SettingsPatch {
    serde_json::from_value(json!({ "games": games })).unwrap()
}

#[tokio::test]
async fn the_status_covers_every_source() {
    let app = TestApp::new("game-lighting-status");
    let v = app.get("/api/chroma").await;
    // Razer's fields are where they were.
    assert_eq!((&v["enabled"], &v["blocked"]), (&json!(false), &json!([])));
    assert_eq!(v["rest"]["port"], 54235);
    assert_eq!(v["library"]["listening"], false);
    let names = |files: &Value| -> Vec<String> {
        files.as_array().unwrap().iter().map(|f| f["name"].as_str().unwrap().to_string()).collect()
    };
    assert_eq!(names(&v["files"]), ["RzChromaSDK64.dll", "RzChromaSDK.dll"]);
    assert_eq!(v["apps"], json!([]));

    assert_eq!(v["order"], json!(["razer", "corsair", "logitech", "steelseries", "asus", "lightfx"]));
    let sources = &v["sources"];
    assert_eq!(sources.as_object().unwrap().len(), 6);
    assert_eq!(sources["razer"], json!({ "enabled": false }));
    for served in ["corsair", "steelseries", "asus"] {
        assert_eq!(sources[served], json!({ "enabled": false, "listening": false, "error": null, "reason": null, "clients": 0 }), "{served}");
    }
    assert_eq!(names(&sources["logitech"]["files"]), ["CandelaLogitechLed.dll"; 2]);
    assert_eq!(names(&sources["lightfx"]["files"]), ["LightFX.dll"; 2]);
    let registry = sources["logitech"]["registry"].as_array().unwrap();
    assert_eq!(registry.iter().map(|r| r["bits"].as_str().unwrap()).collect::<Vec<_>>(), ["x64", "x86"]);
    if cfg!(not(windows)) {
        assert_eq!(registry[0], json!({ "bits": "x64", "state": "missing", "path": null, "before": null }));
    }

    // Each app says what it uses; the test pattern uses nothing.
    let hub = &app.state.chroma.hub;
    let mut config = lock(&app.state.config).games.game_lighting();
    config.logitech.enabled = true;
    hub.configure(&config);
    let game = candela_games::chroma::GameApp {
        source: candela_core::LightingSdk::Logitech,
        pid: std::process::id(),
        title: "A Game",
        exe: "game.exe",
    };
    hub.show(&game, [], std::time::Instant::now());
    hub.start_test(std::time::Instant::now());
    let v = app.get("/api/chroma").await;
    let of = |name: &str| v["apps"].as_array().unwrap().iter().find(|a| a["name"] == name).cloned();
    assert_eq!(of("A Game").unwrap()["source"], "logitech");
    assert!(v["apps"].as_array().unwrap().iter().any(|a| a["source"].is_null()), "{v}");
}

#[tokio::test]
async fn the_order_is_a_setting() {
    let app = TestApp::new("game-lighting-order");
    assert_eq!(app.get("/api/settings").await["games"]["lighting"]["order"].as_array().unwrap().len(), 6);
    let body = json!({ "games": { "lighting": { "order": ["lightfx", "nope", "razer"] } } });
    let (status, v) = app.send("PATCH", "/api/settings", body).await;
    assert_eq!(status, OK, "{v}");
    let want = json!(["lightfx", "razer", "corsair", "logitech", "steelseries", "asus"]);
    assert_eq!(app.get("/api/settings").await["games"]["lighting"]["order"], want);
    assert_eq!(app.get("/api/chroma").await["order"], want);
}

#[tokio::test]
async fn a_library_is_installed_for_one_source() {
    let app = TestApp::made("game-lighting-library", |s| s.overrides.demo = false);
    let unknown = json!({ "action": "install", "source": "toaster" });
    let (status, v) = app.send("POST", "/api/chroma/library", unknown).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    for body in [
        json!({ "action": "nope", "source": "logitech" }),
        // Their games load none of Candela's.
        json!({ "action": "install", "source": "corsair" }),
        json!({ "action": "install", "source": "steelseries" }),
        json!({ "action": "remove", "source": "asus" }),
    ] {
        let (status, v) = app.send("POST", "/api/chroma/library", body.clone()).await;
        assert_eq!(status, BAD, "{body}: {v}");
    }
    if cfg!(not(windows)) {
        for body in [json!({ "action": "install" }), json!({ "action": "remove", "source": "lightfx" })] {
            let (status, v) = app.send("POST", "/api/chroma/library", body).await;
            assert_eq!(status, BAD);
            assert!(v["error"].as_str().unwrap().contains("Windows"), "{v}");
        }
    }
}

#[test]
fn changes_reload_neither_devices_nor_integrations() {
    let mut cfg = Config::default();
    for games in [
        json!({ "logitech": { "enabled": true } }),
        json!({ "lightfx": { "enabled": true } }),
        json!({ "corsair": { "enabled": true } }),
        json!({ "steelseries": { "enabled": true } }),
        json!({ "asus": { "enabled": true } }),
        json!({ "lighting": { "order": ["logitech"] } }),
    ] {
        let fx = apply_settings(&mut cfg, patch(games.clone())).unwrap();
        assert!(fx.chroma && !fx.games && !fx.rules && !fx.rescan, "{games}");
        // The same again changes nothing.
        let fx = apply_settings(&mut cfg, patch(games)).unwrap();
        assert!(!fx.chroma && !fx.games);
    }
    let l = cfg.games.game_lighting();
    assert!(l.logitech.enabled && l.lightfx.enabled && l.corsair.enabled && !l.chroma.enabled);
    assert!(l.steelseries.enabled && l.asus.enabled);
}

/// The games of these makers are answered while their source is on, without a restart.
/// What they need may be taken here (the maker's software, a running Candela), or be
/// Windows': that is reported.
async fn starts_and_stops_with_its_setting(source: &str) {
    let app = TestApp::new(&format!("game-lighting-{source}"));
    let set = |on: bool| app.send("PATCH", "/api/settings", json!({ "games": { source: { "enabled": on } } }));
    let off = json!({ "enabled": false, "listening": false, "error": null, "reason": null, "clients": 0 });
    for _ in 0..2 {
        let (status, v) = set(true).await;
        assert_eq!(status, OK, "{v}");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        let on = loop {
            let on = app.get("/api/chroma").await["sources"][source].clone();
            if on["listening"] == true || on["error"].is_string() {
                break on;
            }
            assert!(std::time::Instant::now() < deadline, "{on}");
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        };
        assert_eq!((&on["enabled"], &on["clients"]), (&json!(true), &json!(0)));
        if cfg!(not(windows)) && source != "asus" {
            assert!(on["error"].as_str().unwrap().contains("only on Windows"), "{on}");
            assert_eq!(on["reason"], "windows");
        }
        assert_eq!(set(false).await.0, OK);
        assert_eq!(app.get("/api/chroma").await["sources"][source], off);
    }
}

#[tokio::test]
async fn corsair_starts_and_stops_with_its_setting() {
    starts_and_stops_with_its_setting("corsair").await;
}

/// Not on Windows, where the test would write the file that games on this PC look for.
#[cfg(not(windows))]
#[tokio::test]
async fn steelseries_starts_and_stops_with_its_setting() {
    starts_and_stops_with_its_setting("steelseries").await;
}

#[tokio::test]
async fn asus_starts_and_stops_with_its_setting() {
    starts_and_stops_with_its_setting("asus").await;
}

/// The receiver runs for any library source; Razer's REST API only for Razer's.
/// The port may be taken here (a running Candela): that is reported then.
#[tokio::test]
async fn the_receiver_runs_without_razer() {
    let app = TestApp::new("game-lighting-receiver");
    let set = |games: Value| app.send("PATCH", "/api/settings", json!({ "games": games }));
    // Corsair's games load none of Candela's libraries.
    assert_eq!(set(json!({ "corsair": { "enabled": true } })).await.0, OK);
    let v = app.get("/api/chroma").await;
    assert_eq!((&v["library"]["listening"], &v["library"]["error"]), (&json!(false), &Value::Null));
    assert_eq!(set(json!({ "lightfx": { "enabled": true } })).await.0, OK);
    let v = app.get("/api/chroma").await;
    assert!(v["library"]["listening"] == true || v["library"]["error"].is_string(), "{v}");
    assert_eq!((&v["rest"]["listening"], &v["rest"]["error"]), (&json!(false), &Value::Null));
    assert_eq!(set(json!({ "lightfx": { "enabled": false } })).await.0, OK);
    let v = app.get("/api/chroma").await;
    assert_eq!((&v["library"]["listening"], &v["library"]["error"]), (&json!(false), &Value::Null));
}
