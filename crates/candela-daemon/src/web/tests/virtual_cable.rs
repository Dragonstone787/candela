//! The Virtual cable module and the stream mix into the cable, over HTTP, with
//! the demo's sound devices and its pretended VB-CABLE (the system's sound
//! devices aren't listed here, so the demo's stand in): the Modules page lists
//! it found with its two ends, refuses to install or remove it, and the Mixer
//! sends the stream mix into it and back out of the microphone; neither end of
//! the cable can be a channel meanwhile.

use super::{BAD, OK, TestApp};
use crate::state::lock;
use serde_json::{Value, json};

/// Whether the demo's sound devices (and its pretended cable) stand in here.
fn demo() -> bool {
    !candela_audio::capture_supported()
}

/// The module as the Modules page lists it.
async fn module(app: &TestApp) -> Option<Value> {
    let v = app.get("/api/modules").await;
    v["modules"].as_array().unwrap().iter().find(|m| m["id"] == "virtual_cable").cloned()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_demo_finds_vb_cable_and_candela_never_installs_it() {
    if !demo() {
        return;
    }
    let app = TestApp::new("virtual-cable-module");
    let m = module(&app).await.expect("the Virtual cable module");
    assert_eq!((m["kind"].as_str(), m["installed"].as_bool(), m["built_in"].as_bool()), (Some("external"), Some(true), Some(false)), "{m}");
    assert_eq!(m["external"]["state"], "found");
    assert_eq!(m["external"]["url"], "https://vb-audio.com/Cable/");
    assert_eq!(m["external"]["cable"]["playback"]["id"], "demo-out-cable");
    assert_eq!(m["external"]["cable"]["recording"]["name"], "CABLE Output (VB-Audio Virtual Cable)");
    for on in [true, false] {
        let (status, v) = app.send("PUT", "/api/modules/virtual_cable", json!({ "installed": on })).await;
        assert_eq!(status, BAD, "{v}");
        assert!(v["error"].as_str().unwrap().contains("VB-Audio's own installer"), "{v}");
    }
    assert!(lock(&app.state.config).modules.as_ref().is_none_or(|m| !m.iter().any(|x| x == "virtual_cable")));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_stream_mix_goes_into_the_cable_and_back() {
    if !demo() {
        return;
    }
    let app = TestApp::new("virtual-cable-mix");
    let (status, v) = app.send("PUT", "/api/modules/micfx", json!({ "installed": true })).await;
    assert_eq!(status, OK, "{v}");
    let v = app.get("/api/mixes").await;
    assert_eq!(v["output"], "microphone");
    assert_eq!(v["cables"][0]["name"], "VB-CABLE", "{v}");
    assert_eq!(v["cables_offered"], true);
    // A channel of the cable's end, while the mix goes out of the microphone, is
    // allowed; it must go before the mix can go into the cable.
    let (status, v) = app.send("POST", "/api/mixes/channels", json!({ "source": { "kind": "input", "id": "demo-in-cable" } })).await;
    assert_eq!(status, OK, "{v}");
    let (status, v) = app.send("PATCH", "/api/mixes", json!({ "output": "cable" })).await;
    assert_eq!(status, BAD, "{v}");
    assert!(v["error"].as_str().unwrap().contains("virtual cable the stream mix goes into"), "{v}");
    let id = app_channel(&app);
    let (status, v) = app.send("DELETE", &format!("/api/mixes/channels/{id}"), json!(null)).await;
    assert_eq!(status, OK, "{v}");
    // Into the cable, with the microphone as the voice.
    let (status, v) = app.send("PATCH", "/api/mixes", json!({ "output": "cable", "microphone": "demo-in-mic" })).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["output"], "cable");
    assert_eq!(v["cable"]["recording"]["name"], "CABLE Output (VB-Audio Virtual Cable)");
    assert_eq!(v["cable"]["connected"], true);
    assert_eq!(v["stream_mix"]["state"], "cable", "{v}");
    assert!(v["stream_mix"]["text"].as_str().unwrap().contains("record it from CABLE Output"), "{v}");
    assert_eq!(v["cable_status"]["voice"], "running");
    assert_eq!(v["plugin"], Value::Null, "the plugin has no part in it");
    // Neither end can be a channel now.
    for (kind, dev) in [("output", "demo-out-cable"), ("input", "demo-in-cable")] {
        let (status, v) = app.send("POST", "/api/mixes/channels", json!({ "source": { "kind": kind, "id": dev } })).await;
        assert_eq!(status, BAD, "{v}");
        assert!(v["error"].as_str().unwrap().contains("virtual cable the stream mix goes into"), "{v}");
    }
    let (status, v) = app.send("PATCH", "/api/mixes", json!({ "cable": "nothing-like-it" })).await;
    assert_eq!(status, BAD, "{v}");
    // Out of the microphone again: the cable is remembered.
    let (status, v) = app.send("PATCH", "/api/mixes", json!({ "output": "microphone" })).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["output"], "microphone");
    assert_ne!(v["stream_mix"]["state"], "cable");
    let mixes = lock(&app.state.config).mixes.clone();
    assert_eq!(mixes.cable.as_ref().map(|c| c.playback.as_str()), Some("demo-out-cable"));
    let (status, v) = app.send("PATCH", "/api/mixes", json!({ "output": "satellite" })).await;
    assert_eq!(status, BAD, "{v}");
}

/// The first channel's id.
fn app_channel(app: &TestApp) -> String {
    lock(&app.state.config).mixes.channels[0].id.clone()
}
