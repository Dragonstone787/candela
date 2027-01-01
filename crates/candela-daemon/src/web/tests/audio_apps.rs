//! Programs' sound over HTTP in demo mode (the demo's programs and outputs):
//! listing them, an output and a tag kept per program, volume set now, ChatMix
//! turning a group down and putting it back, and the game profiles' table with
//! its checks. Only this PC may list programs or change anything.

use super::{BAD, FORBIDDEN, OK, TestApp};
use crate::state::lock;
use axum::http::StatusCode;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A program of `GET /api/audio/apps`.
fn program(v: &Value, exe: &str) -> Value {
    v["programs"].as_array().unwrap().iter().find(|p| p["exe"] == exe).cloned().unwrap_or_else(|| panic!("no {exe}: {v}"))
}

/// Waits until `ok` holds for `GET /api/audio/apps`.
async fn wait_for(app: &TestApp, what: &str, ok: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let v = app.get("/api/audio/apps").await;
        if ok(&v) {
            return v;
        }
        assert!(Instant::now() < deadline, "{what}: {v}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// `GET uri` from `from`: the status, the type, the caching header and the body.
async fn image(app: &TestApp, uri: &str, from: [u8; 4]) -> (StatusCode, String, String, Vec<u8>) {
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;
    let mut req = Request::builder().uri(uri).header("host", "127.0.0.1:7733").body(Body::empty()).unwrap();
    super::peer(&mut req, from);
    let resp = crate::web::router(Arc::clone(&app.state)).oneshot(req).await.unwrap();
    let header = |name: &str| resp.headers().get(name).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let (status, kind, cache) = (resp.status(), header("content-type"), header("cache-control"));
    let body = axum::body::to_bytes(resp.into_body(), 1 << 22).await.unwrap().to_vec();
    (status, kind, cache, body)
}

#[tokio::test]
async fn program_icons_only_where_the_service_has_one() {
    let app = TestApp::new("audio-app-icons");
    if !app.state.audio.demo_devices() {
        return;
    }
    let here = super::LOOPBACK;
    // The demo reads no icon: none listed, none served.
    let v = app.get("/api/audio/apps").await;
    assert!(v["programs"].as_array().unwrap().iter().all(|p| p["icon"].is_null()), "{v}");
    assert_eq!(image(&app, "/api/audio/apps/spotify.exe/icon", here).await.0, StatusCode::NOT_FOUND);
    // Only names of programs, never a path; nothing for a program without sound open.
    for uri in ["/api/audio/apps/..%2F..%2Fwindows%2Fexplorer.exe/icon", "/api/audio/apps/C:%5Cx%5Cy.exe/icon", "/api/audio/apps/nothing.exe/icon", "/api/audio/apps/%20/icon"] {
        assert_eq!(image(&app, uri, here).await.0, StatusCode::NOT_FOUND, "{uri}");
    }

    // An icon found for Spotify (on Windows, read from the program's file): listed with its key, served as a PNG.
    let png = b"\x89PNG\r\n\x1a\nspotify".to_vec();
    app.state.audio_apps.icons.put("spotify.exe", png.clone());
    let v = app.get("/api/audio/apps").await;
    let url = program(&v, "spotify.exe")["icon"].as_str().unwrap_or_else(|| panic!("{v}")).to_string();
    assert!(url.starts_with("/api/audio/apps/spotify.exe/icon?v="), "{url}");
    assert!(v["programs"].as_array().unwrap().iter().filter(|p| p["exe"] != "spotify.exe").all(|p| p["icon"].is_null()), "the others still have none");
    let (status, kind, cache, body) = image(&app, &url, here).await;
    assert_eq!((status, kind.as_str(), cache.as_str()), (StatusCode::OK, "image/png", "private, max-age=31536000, immutable"));
    assert_eq!(body, png);
    // Without its key (or an old one): served, not kept.
    let (status, _, cache, _) = image(&app, "/api/audio/apps/Spotify.exe/icon?v=old", here).await;
    assert_eq!((status, cache.as_str()), (StatusCode::OK, "no-store"));
    // Another computer, even paired, gets nothing.
    assert_eq!(app.lan_call("GET", &url, None).await.0, FORBIDDEN);
}

#[tokio::test]
async fn programs_outputs_chatmix_and_game_profiles() {
    let app = TestApp::new("audio-apps");
    if !app.state.audio.demo_devices() {
        // The system's own sound devices (Windows): nothing here to pretend with.
        return;
    }
    let v = app.get("/api/audio/apps").await;
    assert_eq!((v["backend"].clone(), v["supported"].clone(), v["error"].clone()), (json!("demo"), json!(true), Value::Null), "{v}");
    assert_eq!(v["outputs"].as_array().unwrap().len(), 4, "with the pretended VB-CABLE");
    assert_eq!(v["outputs"][0], json!({ "id": "demo-out-speakers", "name": "Speakers (High Definition Audio)", "default": true, "bluetooth": false, "linked": null }));
    let spotify = program(&v, "spotify.exe");
    assert_eq!((spotify["running"].clone(), spotify["output"].clone(), spotify["tag"].clone()), (json!(true), Value::Null, Value::Null));
    assert_eq!(spotify["plays_on"], json!(["demo-out-speakers"]));
    assert_eq!(spotify["output_set"], Value::Null, "no output chosen");
    assert_eq!(spotify["chatmix"]["state"], "off");
    assert_eq!(spotify["icon"], Value::Null, "the demo's programs have no icon of their own");

    // Other computers neither see nor change programs.
    for path in ["/api/audio/apps", "/api/audio/chatmix", "/api/audio/game-profiles"] {
        assert_eq!(app.lan_call("GET", path, None).await.0, FORBIDDEN, "{path}");
    }
    assert_eq!(app.lan_call("PATCH", "/api/audio/apps/spotify.exe", Some(json!({"tag": "music"}))).await.0, FORBIDDEN);
    assert_eq!(app.lan_call("PATCH", "/api/audio/chatmix", Some(json!({"enabled": true}))).await.0, FORBIDDEN);
    assert_eq!(app.lan_call("PATCH", "/api/audio/game-profiles", Some(json!({"enabled": true}))).await.0, FORBIDDEN);

    // What is refused changes nothing.
    for (path, body) in [
        ("/api/audio/apps/spotify.exe", json!({"output": "nowhere"})),
        ("/api/audio/apps/spotify.exe", json!({"output": 3})),
        ("/api/audio/apps/spotify.exe", json!({"volume": 1.5})),
        ("/api/audio/apps/spotify.exe", json!({"muted": "yes"})),
        ("/api/audio/apps/spotify.exe", json!({"tag": "loud"})),
        ("/api/audio/apps/spotify.exe", json!({"colour": "red"})),
        ("/api/audio/apps/%20", json!({"tag": "game"})),
        ("/api/audio/chatmix", json!({"value": 101})),
        ("/api/audio/chatmix", json!({"value": 0.5})),
        ("/api/audio/chatmix", json!({"enabled": 1})),
        ("/api/audio/chatmix", json!({"mode": "x"})),
        ("/api/audio/chatmix", json!({"quiet_music": true})),
        ("/api/audio/chatmix", json!({"quiet_music": {"level": 101}})),
        ("/api/audio/chatmix", json!({"quiet_music": {"enabled": true, "speed": 1}})),
    ] {
        let (status, r) = app.send("PATCH", path, body.clone()).await;
        assert_eq!(status, BAD, "{path} {body}: {r}");
    }
    let (status, _) = app.send("PATCH", "/api/audio/apps/nothing.exe", json!({"volume": 0.5})).await;
    assert_eq!(status, StatusCode::CONFLICT, "no sound open");
    assert!(lock(&app.state.config).audio_apps.is_default());

    // An output and a tag are kept; the program plays there at once.
    let (status, r) = app.send("PATCH", "/api/audio/apps/Spotify.exe", json!({"output": "demo-out-headset", "tag": "music"})).await;
    assert_eq!(status, OK, "{r}");
    assert_eq!(r["program"]["output"], "demo-out-headset");
    assert_eq!(r["program"]["output_name"], "Headset Earphone (USB Headset)");
    assert_eq!(r["program"]["output_connected"], true);
    assert_eq!(r["program"]["plays_on"], json!(["demo-out-headset"]));
    assert_eq!(r["program"]["output_set"], true, "Windows has it set");
    assert_eq!(r["program"]["tag"], "music");
    let kept = lock(&app.state.config).audio_apps.programs["spotify.exe"].clone();
    assert_eq!(kept.output.as_deref(), Some("demo-out-headset"));
    // A program that isn't running is remembered all the same.
    let (status, r) = app.send("PATCH", "/api/audio/apps/discord.exe", json!({"tag": "chat"})).await;
    assert_eq!(status, OK, "{r}");
    assert_eq!((r["program"]["running"].clone(), r["program"]["volume"].clone()), (json!(false), Value::Null));
    // Volume and mute now.
    let (status, r) = app.send("PATCH", "/api/audio/apps/firefox.exe", json!({"volume": 0.4, "muted": true})).await;
    assert_eq!(status, OK, "{r}");
    assert_eq!((r["program"]["volume"].clone(), r["program"]["muted"].clone()), (json!(0.4f32), json!(true)));
    // Both cleared: forgotten.
    app.send("PATCH", "/api/audio/apps/discord.exe", json!({"tag": null})).await;
    assert!(!lock(&app.state.config).audio_apps.programs.contains_key("discord.exe"));

    // ChatMix: the game at 50 towards chat plays at half its level; off, it
    // comes back.
    crate::audio_apps::spawn(Arc::clone(&app.state));
    app.send("PATCH", "/api/audio/apps/aces.exe", json!({"tag": "game"})).await;
    let (status, r) = app.send("PATCH", "/api/audio/chatmix", json!({"enabled": true, "value": 50})).await;
    assert_eq!(status, OK, "{r}");
    assert_eq!((r["value"].clone(), r["source"].clone(), r["game"].clone(), r["chat"].clone()), (json!(50), json!("setting"), json!(0.5), json!(1.0)));
    let v = wait_for(&app, "the game turned down", |v| program(v, "aces.exe")["chatmix"]["state"] == "turned_down").await;
    let aces = program(&v, "aces.exe");
    assert_eq!((aces["volume"].clone(), aces["heard"].clone()), (json!(1.0), json!(0.5)), "{aces}");
    assert_eq!(program(&v, "spotify.exe")["chatmix"]["state"], "own_level", "music stays");
    let cm = app.get("/api/audio/chatmix").await;
    assert_eq!(cm["turned_down"], json!(["aces.exe"]));
    // Its own level set while turned down: it plays at half of that.
    let (_, r) = app.send("PATCH", "/api/audio/apps/aces.exe", json!({"volume": 0.8})).await;
    assert_eq!((r["program"]["volume"].clone(), r["program"]["heard"].clone()), (json!(0.8f32), json!(0.4f32)), "{r}");
    app.send("PATCH", "/api/audio/chatmix", json!({"enabled": false})).await;
    let v = wait_for(&app, "the game back at its own level", |v| program(v, "aces.exe")["heard"] == json!(0.8f32)).await;
    assert_eq!(program(&v, "aces.exe")["chatmix"]["state"], "off");
    assert_eq!(app.get("/api/audio/chatmix").await["turned_down"], json!([]));

    // Game profiles: the table is checked, then kept.
    let presets = app.get("/api/audio/game-profiles").await;
    assert_eq!(presets["enabled"], false);
    assert!(presets["presets"]["headphones"].as_array().unwrap().iter().any(|p| p["id"] == "bass_boost"));
    for body in [
        json!({"rows": [{"program": "aces.exe", "headphones": "loud"}]}),
        json!({"rows": [{"program": "aces.exe"}, {"program": "ACES"}]}),
        json!({"rows": [{"program": "aces.exe", "chatmix": -101}]}),
        json!({"rows": [{"program": "aces.exe", "volume": 1}]}),
        json!({"rows": "aces.exe"}),
        json!({"everything_else": {"program": "x.exe"}}),
    ] {
        let (status, r) = app.send("PATCH", "/api/audio/game-profiles", body.clone()).await;
        assert!(status == BAD || status == StatusCode::UNPROCESSABLE_ENTITY, "{body}: {status} {r}");
    }
    let (status, r) = app
        .send(
            "PATCH",
            "/api/audio/game-profiles",
            json!({"enabled": true, "rows": [{"program": "Aces.exe", "name": "War Thunder", "headphones": "bass_boost", "microphone": "broadcast", "chatmix": -40, "output": "demo-out-headset"}], "everything_else": {"chatmix": 0}}),
        )
        .await;
    assert_eq!(status, OK, "{r}");
    assert_eq!(r["rows"][0]["program"], "aces.exe");
    assert_eq!(r["everything_else"]["chatmix"], 0);
    let kept = lock(&app.state.config).audio_apps.game_profiles.clone();
    assert!(kept.enabled && kept.rows.len() == 1);

    app.state.audio_apps.stop(&app.state);
}

#[tokio::test]
async fn music_plays_quieter_while_someone_talks() {
    let app = TestApp::new("audio-quiet-music");
    if !app.state.audio.demo_devices() {
        return;
    }
    let cm = app.get("/api/audio/chatmix").await;
    assert_eq!(cm["quiet_music"], json!({ "supported": true, "enabled": false, "level": 30, "active": false, "talking": false }));
    // The demo's War Thunder does the talking (every program of the demo has the
    // same voice: three seconds in every ten).
    crate::audio_apps::spawn(Arc::clone(&app.state));
    for (exe, tag) in [("aces.exe", "chat"), ("spotify.exe", "music")] {
        assert_eq!(app.send("PATCH", &format!("/api/audio/apps/{exe}"), json!({ "tag": tag })).await.0, OK);
    }
    let (status, r) = app.send("PATCH", "/api/audio/chatmix", json!({"quiet_music": {"enabled": true, "level": 25}})).await;
    assert_eq!((status, r["enabled"].clone(), r["quiet_music"]["level"].clone()), (OK, json!(false), json!(25)), "ChatMix itself stays off: {r}");

    let close = |v: &Value, to: f64| v.as_f64().is_some_and(|x| (x - to).abs() < 0.01);
    let v = wait_for(&app, "the music turned down", |v| close(&program(v, "spotify.exe")["heard"], 0.2)).await;
    let spotify = program(&v, "spotify.exe");
    assert!(close(&spotify["volume"], 0.8), "its own level is still shown: {spotify}");
    assert_eq!((spotify["chatmix"]["state"].clone(), spotify["chatmix"]["share"].clone()), (json!("turned_down"), json!(0.25)));
    assert_eq!(program(&v, "aces.exe")["chatmix"]["state"], "off");
    let cm = app.get("/api/audio/chatmix").await;
    assert_eq!((cm["quiet_music"]["active"].clone(), cm["turned_down"].clone()), (json!(true), json!(["spotify.exe"])), "{cm}");

    // Quiet again: back up by itself, and nothing is turned down. (By its state: just
    // before the fade's last step it already sounds like its own level.)
    let v = wait_for(&app, "the music back up", |v| program(v, "spotify.exe")["chatmix"]["state"] == "own_level").await;
    assert!(close(&program(&v, "spotify.exe")["heard"], 0.8), "{v}");
    let cm = app.get("/api/audio/chatmix").await;
    assert_eq!((cm["quiet_music"]["talking"].clone(), cm["turned_down"].clone()), (json!(false), json!([])), "{cm}");

    // Turned off: nothing is held or kept to put back.
    app.send("PATCH", "/api/audio/chatmix", json!({"quiet_music": {"enabled": false}})).await;
    let deadline = Instant::now() + Duration::from_secs(30);
    while app.get("/api/audio/chatmix").await["quiet_music"]["active"] == json!(true) {
        assert!(Instant::now() < deadline, "still held");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    wait_for(&app, "off", |v| program(v, "spotify.exe")["chatmix"]["state"] == "off").await;
    app.state.audio_apps.stop(&app.state);
}
