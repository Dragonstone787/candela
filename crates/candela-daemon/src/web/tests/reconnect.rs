//! "Reconnect" over HTTP: one device or screen closed and opened afresh at once,
//! from this PC only, refused for what isn't listed, is turned off or is handed
//! back.

use super::{FORBIDDEN, NOT_FOUND, OK, TestApp};
use axum::http::StatusCode;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const BUSY: StatusCode = StatusCode::CONFLICT;
const HUB: &str = "/api/devices/virtual%3Ahub";
const AIO_SCREEN: &str = "/api/lcds/virtual_lcd%3Aaio";

async fn post(app: &TestApp, uri: &str) -> (StatusCode, Value) {
    app.call("POST", uri, None, &[]).await
}

async fn wait_for(app: &TestApp, uri: &str, ok: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let v = app.get(uri).await;
        if ok(&v) {
            return v;
        }
        assert!(Instant::now() < deadline, "{uri} never got there: {v}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn a_device_is_closed_and_opened_afresh() {
    let app = TestApp::new("reconnect-device");
    app.wait_state("virtual:hub", "running").await;
    let before = app.state.devices.snapshot().into_iter().find(|d| d.info.id == "virtual:hub").unwrap();
    let (status, v) = post(&app, &format!("{HUB}/reconnect")).await;
    assert_eq!(status, OK, "{v}");
    assert!(v["notes"].is_array(), "{v}");
    assert_eq!(v["device"]["id"], "virtual:hub");
    app.wait_state("virtual:hub", "running").await;
    let after = app.state.devices.snapshot().into_iter().find(|d| d.info.id == "virtual:hub").unwrap();
    assert!(after.status.reconnects > before.status.reconnects, "a new worker: {after:?}");
    assert_eq!(app.device("virtual:hub").await["in_engine"], true);
}

#[tokio::test]
async fn a_screen_is_closed_and_opened_afresh() {
    let app = TestApp::new("reconnect-screen");
    wait_for(&app, AIO_SCREEN, |l| l["status"]["state"] == "running").await;
    let (status, v) = post(&app, &format!("{AIO_SCREEN}/reconnect")).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["lcd"]["id"], "virtual_lcd:aio");
    wait_for(&app, AIO_SCREEN, |l| l["status"]["state"] == "running").await;
}

#[tokio::test]
async fn reconnecting_is_for_this_pc_and_what_is_listed_on_and_not_handed_back() {
    let app = TestApp::new("reconnect-checks");
    app.wait_state("virtual:hub", "running").await;
    for uri in [format!("{HUB}/reconnect"), format!("{AIO_SCREEN}/reconnect")] {
        let (status, _) = app.lan_call("POST", &uri, None).await;
        assert_eq!(status, FORBIDDEN, "{uri}");
    }
    assert_eq!(post(&app, "/api/devices/nothing/reconnect").await.0, NOT_FOUND);
    assert_eq!(post(&app, "/api/lcds/nothing/reconnect").await.0, NOT_FOUND);

    let (status, _) = app.call("PATCH", HUB, Some(json!({"enabled": false})), &[]).await;
    assert_eq!(status, OK);
    let (status, v) = post(&app, &format!("{HUB}/reconnect")).await;
    assert_eq!(status, BUSY, "{v}");
    assert!(v["error"].as_str().unwrap().contains("turned off"), "{v}");

    // (Confirmed: the AIO's fans can't be handed back since the third check.)
    let uri = "/api/devices/virtual%3Aaio/hand_back";
    let (status, v) = app.call("POST", uri, Some(json!({"confirm": true})), &[]).await;
    assert_eq!(status, OK, "{v}");
    let (status, v) = post(&app, "/api/devices/virtual%3Aaio/reconnect").await;
    assert_eq!(status, BUSY, "{v}");
    assert!(v["error"].as_str().unwrap().contains("handed back"), "{v}");
}
