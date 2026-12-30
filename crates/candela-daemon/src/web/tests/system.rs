//! Settings → This PC over HTTP: what the page gets on this (Linux) machine, and
//! that only this PC's own website can install anything or change autostart.

use super::{BAD, FORBIDDEN, NOT_FOUND, OK, TestApp};
use crate::state::lock;
use axum::http::StatusCode;
use serde_json::json;

#[tokio::test]
async fn the_page_lists_dependencies_programs_and_autostart() {
    let app = TestApp::new("system-view");
    let (status, v) = app.call("GET", "/api/system", None, &[]).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["platform"], std::env::consts::OS);
    let deps = v["dependencies"].as_array().unwrap();
    for d in deps {
        for key in ["id", "name", "kind", "needed_for", "optional", "state", "links", "actions"] {
            assert!(d.get(key).is_some(), "{key} missing in {d}");
        }
        assert!(d["job"].is_null(), "no install ran: {d}");
    }
    // Every known lighting program is listed, running or not.
    let programs = v["programs"].as_array().unwrap();
    let names: Vec<&str> = programs.iter().map(|p| p["app"].as_str().unwrap()).collect();
    for name in ["L-Connect", "iCUE", "Armoury Crate / Aura", "SignalRGB", "OpenRGB"] {
        assert!(names.contains(&name), "{name} missing: {names:?}");
    }
    assert!(programs.iter().all(|p| p["running"].is_boolean() && p["processes"].is_array()));
    if cfg!(target_os = "linux") {
        let ids: Vec<&str> = deps.iter().map(|d| d["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["udev", "i2c", "nvidia", "lhm"]);
        assert!(v["admin"].is_null() && v["winget"].is_null());
        // The icon in the notification area is a Windows thing.
        assert!(v["tray_icon"].is_null());
        assert_eq!(v["autostart"]["supported"], false);
        // The login task is a Windows thing.
        assert!(v["autostart"]["task_name"].is_null());
        assert_eq!(v["autostart"]["task_unreadable"], false);
        assert!(programs.iter().all(|p| p["installed_known"] == false));
    }
}

/// Only what the page offers can be installed, with or without administrator
/// rights. (Nothing here starts an install: a test run on Windows, like CI's,
/// must not install anything.)
#[tokio::test]
async fn only_offered_dependencies_can_be_installed() {
    let app = TestApp::made("system-install", |s| s.overrides.demo = false);
    let (status, v) = app.call("POST", "/api/system/install", Some(json!({ "id": "nope" })), &[]).await;
    assert_eq!(status, NOT_FOUND, "{v}");
    // An optional program is never installed from the page.
    let (status, v) = app.call("POST", "/api/system/install", Some(json!({ "id": "lhm" })), &[]).await;
    assert_eq!(status, BAD, "{v}");
    assert!(v["error"].as_str().unwrap().contains("can't be installed from here"), "{v}");
    // Only an id: a package name can't be slipped in.
    let (status, v) = app
        .call("POST", "/api/system/install", Some(json!({ "id": "pawnio", "package": "evil.Thing" })), &[])
        .await;
    assert!(status.is_client_error(), "{status} {v}");
}

#[tokio::test]
async fn autostart_changes_are_checked() {
    let app = TestApp::made("system-autostart", |s| s.overrides.demo = false);
    let (status, v) = app
        .call("PUT", "/api/system/autostart", Some(json!({ "service": "sometimes" })), &[])
        .await;
    assert!(status.is_client_error(), "{status} {v}");
    if !cfg!(windows) {
        let (status, v) = app
            .call("PUT", "/api/system/autostart", Some(json!({ "service": "admin", "app": true })), &[])
            .await;
        assert_eq!(status, BAD, "{v}");
        assert!(v["error"].as_str().unwrap().contains("Windows only"), "{v}");
    }
}

/// A demo changes nothing on the PC itself: starting with Windows, installs,
/// other programs, the games' libraries in Windows' folders.
#[tokio::test]
async fn a_demo_changes_nothing_on_this_pc() {
    let app = TestApp::new("system-demo");
    lock(&app.state.config).tray_icon = false;
    for (method, uri, body) in [
        ("PUT", "/api/system/autostart", json!({ "service": "admin", "app": true })),
        ("POST", "/api/system/install", json!({ "id": "pawnio" })),
        ("POST", "/api/conflicts/stop", json!({ "app": "L-Connect", "processes": ["l-connect 3"] })),
        ("POST", "/api/conflicts/autostart", json!({ "app": "iCUE", "start_with_windows": false })),
        ("POST", "/api/conflicts/keep-stopped", json!({ "app": "iCUE", "keep_stopped": true })),
        ("POST", "/api/chroma/library", json!({ "action": "install" })),
    ] {
        let (status, v) = app.call(method, uri, Some(body), &[]).await;
        assert_eq!(status, StatusCode::CONFLICT, "{method} {uri}: {v}");
        assert!(v["error"].as_str().unwrap().contains("demo"), "{v}");
    }
    assert!(lock(&app.state.config).vendor_autostart.is_empty(), "nothing saved");
    assert!(!lock(&app.state.config).tray_icon, "the icon's setting is untouched");
}

#[tokio::test]
async fn other_computers_and_other_sites_are_refused() {
    let app = TestApp::new("system-local");
    let requests = [
        ("GET", "/api/system", None),
        ("POST", "/api/system/install", Some(json!({ "id": "pawnio" }))),
        ("PUT", "/api/system/autostart", Some(json!({ "service": "admin" }))),
    ];
    for (method, uri, body) in &requests {
        let (status, _) = app.lan_call(method, uri, body.clone()).await;
        assert_eq!(status, FORBIDDEN, "{method} {uri} from another computer");
    }
    // A web page elsewhere can't make the browser do it either.
    for (method, uri, body) in requests.iter().skip(1) {
        let (status, v) = app
            .call(method, uri, body.clone(), &[("origin", "https://evil.example")])
            .await;
        assert_eq!(status, FORBIDDEN, "{method} {uri} from another site: {v}");
    }
}
