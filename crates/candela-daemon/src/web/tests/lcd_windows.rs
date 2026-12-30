//! Dashboard windows over HTTP: made, listed as screens, renamed, resized and
//! removed, and their pictures drawn while a window fetches them.

use super::{BAD, FORBIDDEN, NOT_FOUND, OK, TestApp};
use crate::state::lock;
use axum::http::StatusCode;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const WINDOWS: &str = "/api/lcd/windows";
const SCREEN: &str = "/api/lcds/window%3A1";

#[tokio::test]
async fn dashboard_windows_are_made_changed_and_removed() {
    let app = TestApp::new("lcd-windows");
    let list = app.get(WINDOWS).await;
    assert_eq!(list["windows"], json!([]));
    assert_eq!((list["limits"]["max_windows"].as_u64(), list["limits"]["max_pixels"].as_u64()), (Some(8), Some(2560 * 1600)));

    let (status, w) = app.send("POST", WINDOWS, json!({ "name": " Side panel ", "width": 1920, "height": 480 })).await;
    assert_eq!(status, StatusCode::CREATED, "{w}");
    assert_eq!(w, json!({ "id": "window:1", "name": "Side panel", "width": 1920, "height": 480 }));
    assert_eq!(app.get(WINDOWS).await["windows"], json!([w]));
    // A screen like any other, showing a dashboard.
    let screen = app.get(SCREEN).await;
    assert_eq!((screen["source"].as_str(), screen["name"].as_str()), (Some("window"), Some("Side panel")));
    assert_eq!(screen["settings"]["mode"], "dashboard");
    assert_eq!((screen["info"]["width"].as_u64(), screen["info"]["height"].as_u64()), (Some(1920), Some(480)));
    // Its picture is there for a window to fetch.
    let deadline = Instant::now() + Duration::from_secs(30);
    while app.call("GET", &format!("{SCREEN}/preview"), None, &[]).await.0 != OK {
        assert!(Instant::now() < deadline, "no picture");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    // Mistakes change nothing.
    for (body, why) in [
        (json!({ "width": 1920 }), "height is missing"),
        (json!({ "width": 20, "height": 480 }), "64 to 7680"),
        (json!({ "width": 3840, "height": 2160 }), "same shape"),
        (json!({ "width": 800, "height": 480.5 }), "whole number"),
        (json!({ "name": 7, "width": 800, "height": 480 }), "name must be text"),
        (json!({ "name": "  ", "width": 800, "height": 480 }), "empty"),
        (json!({ "width": 800, "height": 480, "fps": 30 }), "unknown field fps"),
    ] {
        let (status, v) = app.send("POST", WINDOWS, body).await;
        assert_eq!(status, BAD, "{v}");
        assert!(v["error"].as_str().unwrap().contains(why), "{v}");
    }
    assert_eq!(app.get(WINDOWS).await["windows"].as_array().unwrap().len(), 1);
    // Only from this PC.
    let (status, _) = app.lan_call("POST", WINDOWS, Some(json!({ "width": 800, "height": 480 }))).await;
    assert_eq!(status, FORBIDDEN);
    let (status, _) = app.lan_call("DELETE", &format!("{WINDOWS}/window:1"), None).await;
    assert_eq!(status, FORBIDDEN);

    // Its dashboard stays through a new size and name.
    let (status, v) = app.send("PATCH", SCREEN, json!({ "fps": 5 })).await;
    assert_eq!(status, OK, "{v}");
    let (status, w) = app.send("PATCH", &format!("{WINDOWS}/window:1"), json!({ "name": "Case panel", "width": 1280 })).await;
    assert_eq!(status, OK, "{w}");
    assert_eq!(w, json!({ "id": "window:1", "name": "Case panel", "width": 1280, "height": 480 }));
    let screen = app.get(SCREEN).await;
    assert_eq!((screen["name"].as_str(), screen["info"]["width"].as_u64()), (Some("Case panel"), Some(1280)));
    assert_eq!(screen["settings"]["fps"], 5.0);
    let (status, _) = app.send("PATCH", &format!("{WINDOWS}/window:1"), json!({ "height": 1 })).await;
    assert_eq!(status, BAD);
    let (status, _) = app.send("PATCH", &format!("{WINDOWS}/window:9"), json!({ "height": 600 })).await;
    assert_eq!(status, NOT_FOUND);

    // Eight at most.
    for n in 2..=8 {
        let (status, w) = app.send("POST", WINDOWS, json!({ "name": format!("Panel {n}"), "width": 800, "height": 480 })).await;
        assert_eq!((status, w["id"].as_str()), (StatusCode::CREATED, Some(format!("window:{n}").as_str())));
    }
    let (status, v) = app.send("POST", WINDOWS, json!({ "width": 800, "height": 480 })).await;
    assert_eq!(status, StatusCode::CONFLICT, "{v}");

    // Removed with its settings; its number is free again, and starts afresh.
    let (status, _) = app.call("DELETE", &format!("{WINDOWS}/window:1"), None, &[]).await;
    assert_eq!(status, OK);
    let (status, _) = app.call("GET", SCREEN, None, &[]).await;
    assert_eq!(status, NOT_FOUND);
    let (status, _) = app.call("DELETE", &format!("{WINDOWS}/window:1"), None, &[]).await;
    assert_eq!(status, NOT_FOUND);
    assert!(!lock(&app.state.config).lcds.contains_key("window:1"));
    let (status, w) = app.send("POST", WINDOWS, json!({ "width": 1024, "height": 600 })).await;
    assert_eq!((status, &w["id"], &w["name"]), (StatusCode::CREATED, &Value::from("window:1"), &Value::from("Dashboard window")));
    assert_eq!(app.get(SCREEN).await["settings"]["fps"], 10.0, "the default, not the old window's 5");
    // Saved.
    let saved = lock(&app.state.config).window_screens.clone();
    assert_eq!(saved.len(), 8);
    assert_eq!((saved[7].id.as_str(), saved[7].width), ("window:1", 1024));
}
