//! Lights for coding agents, over HTTP.

use super::{FORBIDDEN, NOT_FOUND, OK, TestApp};
use crate::agents::MODULE_ID;
use crate::state::lock;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

async fn app(name: &str) -> TestApp {
    let app = TestApp::new(name);
    let (status, v) = app.send("PUT", &format!("/api/modules/{MODULE_ID}"), json!({ "installed": true })).await;
    assert_eq!(status, OK, "{v}");
    app
}

async fn report(app: &TestApp, name: &str, session: &str, state: &str) -> Value {
    let (status, v) =
        app.send("POST", "/api/agents", json!({ "name": name, "session": session, "state": state })).await;
    assert_eq!(status, OK, "{v}");
    v["state"].clone()
}

/// The events waiting for the render thread (which a test hasn't), taken.
fn events(app: &TestApp) -> Vec<(String, Option<String>)> {
    std::mem::take(&mut *lock(&app.state.pending_events)).into_iter().map(|e| (e.name, e.text)).collect()
}

/// The signals `agents.waiting`, `.working` and `.done`.
fn signals(app: &TestApp) -> [Option<f32>; 3] {
    let bus = lock(&app.state.signals);
    ["agents.waiting", "agents.working", "agents.done"].map(|n| bus.get(n))
}

#[tokio::test]
async fn the_module_is_off_until_chosen_and_brings_its_lights() {
    let app = TestApp::new("agents-module");
    for (method, uri, body) in [
        ("GET", "/api/agents", None),
        ("POST", "/api/agents", Some(json!({ "state": "waiting" }))),
        ("PUT", "/api/agents/lights", Some(json!({}))),
    ] {
        let (status, v) = app.call(method, uri, body, &[]).await;
        assert_eq!((status, &v["error"]), (NOT_FOUND, &json!("the Coding agents module is off (Modules page)")), "{uri}");
    }
    assert_eq!(signals(&app), [None; 3]);
    let uri = format!("/api/modules/{MODULE_ID}");
    assert_eq!(app.send("PUT", &uri, json!({ "installed": true })).await.0, OK);
    // On the demo's keyboard, each held by its state.
    let scene = app.get("/api/scene").await;
    let lights: Vec<&Value> =
        scene["reactions"].as_array().unwrap().iter().filter(|r| r["event"].as_str().unwrap().starts_with("agents.")).collect();
    assert_eq!(lights.len(), 3);
    for r in &lights {
        assert_eq!((&r["hold"], &r["devices"], &r["effect"]["type"]), (&r["event"], &json!(["virtual:keyboard"]), &json!("solid")));
    }
    let catalog = app.get("/api/signals").await["catalog"].clone();
    assert!(catalog.as_array().unwrap().iter().any(|c| c["name"] == "agents.waiting"));
    // Off and on again: a profile with lights keeps them as they are.
    app.send("PUT", "/api/agents/lights", json!({ "done": { "enabled": false } })).await;
    report(&app, "Claude", "1", "waiting").await;
    assert_eq!(app.send("PUT", &uri, json!({ "installed": false })).await.0, OK);
    assert_eq!(signals(&app), [None; 3]);
    assert_eq!(app.send("PUT", &uri, json!({ "installed": true })).await.0, OK);
    let v = app.get("/api/agents").await;
    assert_eq!((&v["state"], &v["agents"], &v["lights"]["done"]["enabled"]), (&json!(null), &json!([]), &json!(false)));
    assert_eq!(app.get("/api/scene").await["reactions"].as_array().unwrap().len(), scene["reactions"].as_array().unwrap().len());
}

#[tokio::test]
async fn several_agents_make_one_state() {
    let app = app("agents-several").await;
    events(&app);
    assert_eq!(report(&app, "Claude", "1", "working").await, "working");
    assert_eq!(report(&app, "Codex", "7", "waiting").await, "waiting");
    assert_eq!(signals(&app), [Some(1.0), Some(0.0), Some(0.0)]);
    // Only what shows makes an event, with the agent's name; the same again none.
    report(&app, "Claude", "1", "working").await;
    report(&app, "Codex", "7", "waiting").await;
    report(&app, "Claude", "1", "waiting").await;
    let said = |name: &str, text: &str| (name.to_string(), Some(text.to_string()));
    assert_eq!(events(&app), [said("agents.working", "Claude"), said("agents.waiting", "Codex")]);
    let v = app.get("/api/agents").await;
    assert_eq!(v["state"], "waiting");
    let for_s = v["agents"][0]["for_s"].as_u64().unwrap();
    assert!(for_s < 60, "{v}");
    assert_eq!(v["agents"][0], json!({ "name": "Claude", "state": "waiting", "for_s": for_s }));
    assert!(v["command"]["program"].is_string());
    assert!(!v.to_string().contains("session"), "{v}");
    report(&app, "Codex", "7", "off").await;
    report(&app, "Claude", "1", "done").await;
    assert_eq!((signals(&app), events(&app)), ([Some(0.0), Some(0.0), Some(1.0)], vec![said("agents.done", "Claude")]));
    assert_eq!(report(&app, "Claude", "1", "off").await, json!(null));
    assert_eq!((signals(&app), events(&app)), ([None; 3], vec![]));
    // One without a name or a session, and what isn't a state.
    let (_, v) = app.send("POST", "/api/agents", json!({ "state": "done", "name": " \n" })).await;
    assert_eq!(v["state"], "done");
    assert_eq!(app.get("/api/agents").await["agents"][0]["name"], "Agent");
    assert!(app.send("POST", "/api/agents", json!({ "state": "asleep" })).await.0.is_client_error());
}

/// A session that crashed ends by its timer, and the one behind it shows.
#[tokio::test]
async fn a_crashed_session_ends_by_itself() {
    let app = app("agents-crash").await;
    report(&app, "Codex", "1", "working").await;
    report(&app, "Claude", "1", "waiting").await;
    // As if its last news were almost an hour old; the next report sets the timer.
    app.state.agents.age_for_test("Claude", Duration::from_secs(3600 - 3));
    report(&app, "Codex", "1", "working").await;
    assert_eq!(signals(&app)[0], Some(1.0));
    events(&app);
    let until = Instant::now() + Duration::from_secs(30);
    while signals(&app)[0] != Some(0.0) {
        assert!(Instant::now() < until, "the timer never came");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(signals(&app), [Some(0.0), Some(1.0), Some(0.0)]);
    assert_eq!(events(&app), [("agents.working".to_string(), Some("Codex".to_string()))]);
    assert_eq!(app.get("/api/agents").await["agents"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn the_lights_change_and_start_at_once() {
    let app = app("agents-lights").await;
    report(&app, "Claude", "1", "waiting").await;
    events(&app);
    let (status, v) = app
        .send("PUT", "/api/agents/lights", json!({ "waiting": { "color": "#ff0000" }, "devices": null }))
        .await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["waiting"], json!({ "enabled": true, "color": "#ff0000" }));
    assert_eq!(v["devices"], json!(null));
    // The one that shows starts again in its new colour; one that is off doesn't.
    assert_eq!(events(&app), [("agents.waiting".to_string(), None)]);
    app.send("PUT", "/api/agents/lights", json!({ "waiting": { "enabled": false } })).await;
    assert_eq!(events(&app), []);
    // Another profile that has the light starts it as well; one without says nothing.
    app.send("PUT", "/api/agents/lights", json!({ "waiting": { "enabled": true } })).await;
    let scene = app.get("/api/scene").await;
    app.send("PUT", "/api/profiles/With", scene).await;
    app.send("PUT", "/api/profiles/Without", json!({ "layers": [] })).await;
    events(&app);
    app.send("POST", "/api/profiles/Without/activate", json!({})).await;
    assert_eq!(events(&app), []);
    assert_eq!(app.get("/api/agents").await["lights"]["waiting"], json!({ "enabled": false, "color": "#ffb000" }));
    app.send("POST", "/api/profiles/With/activate", json!({})).await;
    assert_eq!(events(&app), [("agents.waiting".to_string(), None)]);
    // Bad input changes nothing.
    assert!(app.send("PUT", "/api/agents/lights", json!({ "waiting": { "color": "red" } })).await.0.is_client_error());
    assert!(app.send("PUT", "/api/agents/lights", json!({ "sleeping": {} })).await.0.is_client_error());
}

/// An agent on another computer may report, unless an alert that can turn this PC off
/// watches it; the path of this PC's program isn't told there.
#[tokio::test]
async fn an_agent_on_another_computer() {
    let app = app("agents-lan").await;
    let body = json!({ "name": "Server", "state": "waiting" });
    let (status, v) = app.lan_call("POST", "/api/agents", Some(body.clone())).await;
    assert_eq!((status, &v["state"]), (OK, &json!("waiting")));
    assert_eq!(app.lan_call("GET", "/api/agents", None).await.1["command"], json!(null));
    let rule = json!({ "name": "Off", "when": "above", "signal": "agents.done", "limit": 0.5, "for_s": 60, "power": "shutdown" });
    let (status, v) = app.send("POST", "/api/alerts", rule).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(app.lan_call("POST", "/api/agents", Some(body.clone())).await.0, FORBIDDEN);
    assert_eq!(app.send("POST", "/api/agents", body).await.0, OK);
}
