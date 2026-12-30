//! The records of games over HTTP: the list, one beside the last time, recording by
//! hand, deleting, and who may do what.

use super::{FORBIDDEN, OK, TestApp};
use crate::history::HistorySettings;
use crate::sessions::testing;
use crate::state::lock;
use axum::http::StatusCode;
use serde_json::{Value, json};

const MISSING: StatusCode = StatusCode::NOT_FOUND;
const CONFLICT: StatusCode = StatusCode::CONFLICT;

/// The service with its history open, and records of `games` (id, days ago).
fn with_records(name: &str, games: &[(&str, i64)]) -> TestApp {
    let app = TestApp::new(name);
    let dir = app.dir.join("history");
    assert!(app.state.history.open(&dir, &HistorySettings::default()));
    app.state.sessions.open(&dir);
    testing::keep(&app.state, games);
    app
}

fn games(v: &Value) -> Vec<&str> {
    v["sessions"].as_array().expect("a list").iter().filter_map(|s| s["game"].as_str()).collect()
}

#[tokio::test]
async fn records_are_listed_and_one_comes_with_the_last_time() {
    let app = with_records("sessions-list", &[("aces", 9), ("hades", 5), ("aces", 3), ("hades", 1)]);
    let v = app.get("/api/sessions").await;
    assert_eq!(games(&v), ["hades", "aces", "hades", "aces"], "the newest first: {v}");
    assert_eq!((v["enabled"].as_bool(), v["error"].is_null()), (Some(true), true));
    assert_eq!((v["frames"]["supported"].as_bool(), v["frames"]["measured"].as_bool()), (Some(candela_osd::SUPPORTED), Some(false)));
    let v = app.get("/api/sessions?game=aces&limit=1").await;
    assert_eq!(games(&v), ["aces"]);
    let newest = &v["sessions"][0];
    assert_eq!((newest["running"].as_bool(), newest["program"].as_str()), (Some(false), Some("aces.exe")));
    // War Thunder is one of Candela's own: found or not, only its own icon is named.
    assert!(newest["icon"].as_str().is_none_or(|i| i.starts_with("/api/games/icons/")));

    let one = app.get(&format!("/api/sessions/{}", newest["id"].as_str().expect("an id"))).await;
    assert_eq!(one["session"]["id"], newest["id"]);
    let previous = &one["previous"];
    assert_eq!(previous["game"], "aces");
    assert!(previous["begin"].as_i64() < newest["begin"].as_i64());
    let first = app.get(&format!("/api/sessions/{}", previous["id"].as_str().expect("an id"))).await;
    assert!(first["previous"].is_null(), "there was none before: {first}");

    for (uri, status) in [
        ("/api/sessions/nope", MISSING),
        ("/api/sessions?limit=0", StatusCode::BAD_REQUEST),
        ("/api/sessions?limit=many", StatusCode::BAD_REQUEST),
        ("/api/sessions?games=aces", StatusCode::BAD_REQUEST),
    ] {
        let (got, v) = app.call("GET", uri, None, &[]).await;
        assert_eq!(got, status, "{uri}: {v}");
        assert!(v["error"].is_string());
    }
}

#[tokio::test]
async fn a_paired_computer_reads_without_programs_and_changes_nothing() {
    let app = with_records("sessions-lan", &[("aces", 4), ("private.exe", 3), ("private.exe", 2), ("aces", 1)]);
    // Here the program is the name; elsewhere there is a game without one.
    let names = |v: &Value| -> Vec<String> {
        v["sessions"].as_array().expect("a list").iter().map(|s| s["name"].as_str().expect("a name").to_string()).collect()
    };
    assert_eq!(names(&app.get("/api/sessions").await), ["ACES", "private.exe", "private.exe", "ACES"]);
    let (status, v) = app.lan_call("GET", "/api/sessions", None).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(names(&v), ["ACES", "", "", "ACES"]);
    let told = |v: &Value| v.to_string().contains("aces") || v.to_string().contains("private");
    assert!(!told(&v), "{v}");
    let id = v["sessions"][1]["id"].as_str().expect("an id").to_string();
    let (status, v) = app.lan_call("GET", &format!("/api/sessions/{id}"), None).await;
    assert!(status == OK && !told(&v) && v["previous"].is_object(), "{v}");
    // The game's own page asks by the program; for one without a name that says nothing.
    let (_, v) = app.lan_call("GET", "/api/sessions?game=aces", None).await;
    assert_eq!(names(&v), ["ACES", "ACES"]);
    let (_, v) = app.lan_call("GET", "/api/sessions?game=private", None).await;
    assert!(names(&v).is_empty(), "{v}");
    for (method, uri, body) in [
        ("POST", "/api/sessions/start".to_string(), Some(json!({}))),
        ("POST", "/api/sessions/stop".into(), None),
        ("DELETE", format!("/api/sessions/{id}"), None),
        ("DELETE", "/api/sessions".into(), None),
    ] {
        let (status, v) = app.lan_call(method, &uri, body).await;
        assert_eq!(status, FORBIDDEN, "{method} {uri}: {v}");
    }
    assert_eq!(games(&app.get("/api/sessions").await).len(), 4);
}

#[tokio::test]
async fn recording_by_hand() {
    let app = with_records("sessions-hand", &[]);
    let (status, v) = app.call("POST", "/api/sessions/stop", None, &[]).await;
    assert_eq!(status, CONFLICT, "{v}");
    let name = format!("  Cinebench\u{1b}{}", "x".repeat(200));
    let (status, v) = app.send("POST", "/api/sessions/start", json!({ "name": name })).await;
    assert_eq!(status, OK, "{v}");
    let session = &v["session"];
    assert_eq!((session["kind"].as_str(), session["running"].as_bool()), (Some("manual"), Some(true)));
    let kept = session["name"].as_str().expect("a name");
    assert!(kept.starts_with(r"Cinebench\u{1b}") && kept.chars().count() == 80, "{kept}");
    let (status, _) = app.send("POST", "/api/sessions/start", json!({})).await;
    assert_eq!(status, CONFLICT, "one at a time");
    let (status, _) = app.send("POST", "/api/sessions/start", json!({ "title": "x" })).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let v = app.get("/api/sessions").await;
    assert_eq!(v["sessions"][0]["running"], true);
    let id = v["sessions"][0]["id"].as_str().expect("an id").to_string();
    let (status, _) = app.call("DELETE", &format!("/api/sessions/{id}"), None, &[]).await;
    assert_eq!(status, CONFLICT, "not while it runs");
    let (status, v) = app.call("POST", "/api/sessions/stop", None, &[]).await;
    assert_eq!((status, v["session"]["id"].as_str()), (OK, Some(id.as_str())), "{v}");
    let v = app.get("/api/sessions").await;
    assert_eq!((v["sessions"].as_array().map(Vec::len), v["sessions"][0]["running"].as_bool()), (Some(1), Some(false)));
}

#[tokio::test]
async fn records_are_deleted_one_or_all() {
    let app = with_records("sessions-delete", &[("aces", 3), ("hades", 2), ("hades", 1)]);
    let v = app.get("/api/sessions?game=aces").await;
    let id = v["sessions"][0]["id"].as_str().expect("an id").to_string();
    let uri = format!("/api/sessions/{id}");
    assert_eq!(app.call("DELETE", &uri, None, &[]).await, (OK, json!({ "deleted": 1 })));
    assert_eq!(app.call("DELETE", &uri, None, &[]).await.0, MISSING);
    assert_eq!(games(&app.get("/api/sessions").await), ["hades", "hades"]);
    // What is being recorded stays.
    app.send("POST", "/api/sessions/start", json!({ "name": "now" })).await;
    assert_eq!(app.call("DELETE", "/api/sessions", None, &[]).await, (OK, json!({ "deleted": 2 })));
    let v = app.get("/api/sessions").await;
    assert_eq!(v["sessions"].as_array().map(Vec::len), Some(1));
    assert_eq!(v["sessions"][0]["name"], "now");
}

#[tokio::test]
async fn with_the_history_off_nothing_is_recorded_and_the_records_stay() {
    let app = with_records("sessions-off", &[("aces", 1)]);
    lock(&app.state.config).history.enabled = false;
    let (status, v) = app.send("POST", "/api/sessions/start", json!({})).await;
    assert_eq!(status, CONFLICT, "{v}");
    let v = app.get("/api/sessions").await;
    assert_eq!((v["enabled"].as_bool(), games(&v)), (Some(false), vec!["aces"]));
}

#[tokio::test]
async fn measuring_the_frame_rate_of_games_is_a_setting_off_by_default() {
    let app = with_records("sessions-frames", &[]);
    assert_eq!(app.get("/api/history/settings").await["settings"]["game_frames"], false);
    let (status, v) = app.send("PUT", "/api/history/settings", json!({ "game_frames": true })).await;
    assert_eq!(status, OK, "{v}");
    assert!(lock(&app.state.config).history.game_frames);
    assert_eq!(app.get("/api/sessions").await["frames"]["measured"], true);
    let (status, _) = app.lan_call("PUT", "/api/history/settings", Some(json!({ "game_frames": false }))).await;
    assert_eq!(status, FORBIDDEN);
}

/// The demo's NVIDIA card; no real one is touched here.
const GPU0: &str = "/api/gpu/demo%3Agpu0";

/// Waits until the card is noted as `kind` (the thread that follows tuned cards saw it).
async fn noted(app: &TestApp, kind: &str) -> Value {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let card = json!(testing::card(&app.state));
        if card["tuning"]["kind"] == kind {
            return card;
        }
        assert!(std::time::Instant::now() < end, "not {kind}: {card}");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_card_s_driver_and_preset_are_noted_without_asking_it() {
    let app = TestApp::new("sessions-card");
    crate::gpu::watch::know(&app.state);
    // Nothing of Candela's on a card: no driver is opened to find that out.
    assert_eq!(json!(testing::card(&app.state)), json!({ "tuning": { "kind": "default" } }));
    assert_eq!(app.state.gpu.times_opened(), 0);

    let (status, v) = app.send("POST", &format!("{GPU0}/presets"), json!({ "name": "Quiet", "values": { "power_limit_w": 450, "core_offset_mhz": 60 } })).await;
    assert_eq!(status, OK, "{v}");
    let preset = v["preset"]["id"].as_str().expect("an id").to_string();
    let (status, v) = app.send("POST", &format!("{GPU0}/presets/{preset}/apply"), json!({})).await;
    assert_eq!(status, OK, "{v}");
    let card = noted(&app, "preset").await;
    let driver = app.get("/api/gpu").await["gpus"][0]["driver_version"].clone();
    assert!(driver.is_string());
    assert_eq!(card, json!({ "driver": driver, "tuning": { "kind": "preset", "preset": "Quiet", "power_limit_w": 450.0, "core_offset_mhz": 60.0 } }));
    // A paired computer reads the preset's name there too, so a record may tell it.
    let (status, v) = app.lan_call("GET", "/api/gpu", None).await;
    assert_eq!((status, &v["presets"]["demo:gpu0"][1]["name"]), (OK, &json!("Quiet")));
    // One value changed by hand: no longer the preset.
    let (status, v) = app.send("PUT", GPU0, json!({ "core_offset_mhz": 30 })).await;
    assert_eq!(status, OK, "{v}");
    let card = noted(&app, "own").await;
    assert_eq!(card["tuning"], json!({ "kind": "own", "power_limit_w": 450.0, "core_offset_mhz": 30.0 }));
    let (status, v) = app.send("POST", &format!("{GPU0}/reset"), json!({})).await;
    assert_eq!(status, OK, "{v}");
    noted(&app, "default").await;
}

#[tokio::test]
async fn what_a_record_ran_on_is_told_in_its_file_and_to_paired_computers() {
    let app = with_records("sessions-ran-on", &[("aces", 9)]);
    let card = json!({ "driver": "581.15", "tuning": { "kind": "preset", "preset": "Quiet, 2", "power_limit_w": 450.0 } });
    testing::keep_on(&app.state, &[("aces", 1)], serde_json::from_value(card.clone()).ok());
    let v = app.get("/api/sessions").await;
    let id = v["sessions"][0]["id"].as_str().expect("an id").to_string();
    assert_eq!(v["sessions"][0]["gpu"], card);
    assert!(v["sessions"][1].get("gpu").is_none(), "one from before has none: {v}");
    // A paired computer is told the same.
    let (status, v) = app.lan_call("GET", &format!("/api/sessions/{id}"), None).await;
    assert_eq!((status, &v["session"]["gpu"]), (OK, &card));

    let file = async |session: &str| {
        let (status, _, text) = super::history::fetch(&app, &format!("/api/history/export?readings=cpu.temp&from=-2s&step=1{session}")).await;
        (status, text)
    };
    let (status, text) = file(&format!("&session={id}")).await;
    let lines: Vec<&str> = text.trim_start_matches('\u{feff}').lines().collect();
    assert_eq!((status, lines[0]), (OK, "time,cpu.temp,GPU driver,GPU tuning,GPU power limit (W)"));
    assert!(lines.len() > 1 && lines[1..].iter().all(|l| l.ends_with(",,581.15,\"Quiet, 2\",450")), "{text}");
    let old = v["previous"]["id"].as_str().expect("an id");
    let (status, text) = file(&format!("&session={old}")).await;
    assert!(status == OK && text.lines().all(|l| l.split(',').count() == 2), "{text}");
    assert_eq!(file("&session=nope").await.0, MISSING);
}
