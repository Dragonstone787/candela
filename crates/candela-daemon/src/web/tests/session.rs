//! Device health and the idle lighting over HTTP.

use super::{BAD, OK, TestApp};
use crate::config::Config;
use serde_json::json;

#[tokio::test]
async fn devices_show_their_health() {
    let app = TestApp::new("health");
    app.wait_state("virtual:hub", "running").await;
    let hub = app.device("virtual:hub").await;
    let status = &hub["status"];
    assert_eq!(status["health"], "connected");
    assert_eq!(
        (status["reconnects"].clone(), status["panics"].clone()),
        (json!(0), json!(0))
    );
    assert!(status["last_error"].is_null() && status["retry_in_s"].is_null());
    // Turned off: off, and listed still.
    let (code, v) = app
        .send(
            "PATCH",
            "/api/devices/virtual%3Ahub",
            json!({ "enabled": false }),
        )
        .await;
    assert_eq!(code, OK, "{v}");
    assert_eq!(v["status"]["health"], "off");
}

#[tokio::test]
async fn idle_lighting_is_a_setting_off_by_default() {
    let app = TestApp::new("idle");
    let v = app.get("/api/idle").await;
    assert_eq!(v["screen_off"], json!({ "action": "keep", "level": 30 }));
    assert_eq!(v["locked"], json!({ "action": "keep", "level": 30 }));
    assert_eq!(
        v["session"],
        json!({ "screen_off": false, "locked": false })
    );
    assert_eq!(
        (v["dim"].clone(), v["supported"].clone()),
        (json!(1.0), json!(cfg!(windows)))
    );
    let (code, v) = app
        .send("PATCH", "/api/idle", json!({ "screen_off": { "action": "dim", "level": 20 }, "locked": { "action": "off" } }))
        .await;
    assert_eq!(code, OK, "{v}");
    assert_eq!(v["screen_off"], json!({ "action": "dim", "level": 20 }));
    assert_eq!(v["locked"]["action"], "off");
    assert_eq!(
        v["dim"], 1.0,
        "nothing applies while the screen is on and the PC unlocked"
    );
    let saved = Config::load(&app.state.config_path).unwrap();
    assert_eq!(
        saved.idle.locked.action,
        crate::session_events::IdleAction::Off
    );
    // The session's events dim the lighting, and undo it.
    crate::session_events::set_locked(&app.state, true);
    assert_eq!(app.get("/api/idle").await["dim"], 0.0);
    crate::session_events::set_screen_off(&app.state, true);
    crate::session_events::set_locked(&app.state, false);
    assert_eq!(app.get("/api/idle").await["dim"], 0.2);
    crate::session_events::set_screen_off(&app.state, false);
    assert_eq!(app.get("/api/idle").await["dim"], 1.0);
    let (code, _) = app
        .send(
            "PATCH",
            "/api/idle",
            json!({ "screen_off": { "level": 101 } }),
        )
        .await;
    assert_eq!(code, BAD);
}
