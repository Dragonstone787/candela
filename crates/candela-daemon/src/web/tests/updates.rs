//! Updates over HTTP: what the status says, and that only this PC's own website can
//! have an update installed with administrator rights.

use super::{BAD, FORBIDDEN, TestApp};
use crate::state::lock;
use serde_json::json;
use std::sync::atomic::Ordering;

#[tokio::test]
async fn the_status_says_where_updates_come_from() {
    let app = TestApp::new("update-status");
    let st = app.get("/api/update").await;
    for key in [
        "current", "state", "available", "progress", "error", "checked_at", "updated_from", "package",
        "repo", "repo_locked", "needs_admin", "note",
        "choice", "went_back_from",
    ] {
        assert!(st.get(key).is_some(), "{key} missing in {st}");
    }
    // Tests run without administrator rights, from a folder of their own.
    assert_eq!(st["repo"], crate::update::DEFAULT_REPO);
    assert_eq!(st["repo_locked"], false);
    assert_eq!(st["needs_admin"], false);
    assert!(st["note"].is_null(), "{st}");
}

#[tokio::test]
async fn installing_with_administrator_rights_is_for_this_pcs_own_website() {
    // The made-up devices of a demo, which the service then no longer is: a demo installs
    // nothing.
    let app = TestApp::made("update-admin", |state| {
        state.overrides.demo = false;
        lock(&state.config).demo = true;
    });
    lock(&app.state.config).demo = false;
    let uri = "/api/update/install_admin";
    // Another computer can't, even paired while the service listens on the network.
    assert_eq!(app.lan_call("POST", uri, None).await.0, FORBIDDEN, "from another computer");
    // Nor can a web page elsewhere, directly or through DNS rebinding.
    let (status, _) = app.call("POST", uri, None, &[("origin", "https://evil.example")]).await;
    assert_eq!(status, FORBIDDEN, "from another site");
    let (status, _) = app.call("POST", uri, None, &[("host", "rebind.example:7733")]).await;
    assert_eq!(status, FORBIDDEN, "through DNS rebinding");
    // Candela's own page gets through. The tests' folder needs no administrator
    // rights, and off Windows they are asked for another way.
    let (status, v) = app
        .call("POST", uri, None, &[("origin", "http://127.0.0.1:7733")])
        .await;
    assert_eq!(status, BAD, "{v}");
    if !cfg!(windows) {
        assert!(v["error"].as_str().unwrap().contains("sudo candela update --install"), "{v}");
    }
    assert_eq!(app.get("/api/update").await["state"], "idle", "nothing started");
    assert!(!app.state.shutdown.load(Ordering::SeqCst));
}

#[tokio::test]
async fn choices_are_about_the_version_available() {
    let app = TestApp::new("update-choice");
    let body = json!({ "version": "99.0.0", "choice": "skip" });
    let (status, v) = app.call("POST", "/api/update/choice", Some(body.clone()), &[]).await;
    assert_eq!(status, BAD, "nothing is available: {v}");
    let (status, _) = app.call("POST", "/api/update/choice", Some(json!({ "version": "99.0.0", "choice": "never" })), &[]).await;
    assert!(status.is_client_error());
    assert_eq!(app.lan_call("POST", "/api/update/choice", Some(body)).await.0, FORBIDDEN, "from another computer");
    // An install names a version of the list; this one is no version, so GitHub isn't asked.
    let pick = json!({ "version": env!("CARGO_PKG_VERSION") });
    assert_eq!(app.lan_call("POST", "/api/update/install", Some(pick)).await.0, FORBIDDEN);
}

#[tokio::test]
async fn release_notes_are_asked_for_by_version() {
    let app = TestApp::new("update-notes");
    let (status, v) = app.call("GET", "/api/update/notes?version=latest", None, &[]).await;
    assert_eq!(status, BAD, "{v}");
    assert!(v["error"].as_str().unwrap().contains("not a version"), "{v}");
}
