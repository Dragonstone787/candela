//! Home's dashboards over HTTP: the automatic Overview at first, saved whole and
//! checked, kept in the configuration file, and changeable from a paired phone.

use super::{BAD, OK, TestApp};
use crate::state::lock;
use serde_json::{Value, json};

const URI: &str = "/api/dashboards";

fn gaming() -> Value {
    json!({ "id": "gaming", "name": "Gaming", "sections": [ { "id": "main", "title": "Main", "span": 2, "cards": [
        { "id": "cpu-temp", "type": "gauge", "w": 1, "h": 2, "reading": "cpu.temp" },
        { "id": "sensor:nvml/gpu0/temp", "type": "stat", "w": 2, "h": 2, "reading": "sensor:nvml/gpu0/temp", "colour": "red" },
    ] } ] })
}

#[tokio::test]
async fn dashboards_are_saved_whole_checked_and_kept() {
    let app = TestApp::new("dashboards");
    let first = app.get(URI).await;
    assert_eq!(first["version"], 1);
    assert_eq!(first["dashboards"], json!([{ "id": "overview", "name": "Overview", "auto": true, "sections": [] }]));
    assert_eq!(first["limits"]["dashboards"], 16);
    assert!(first["types"].as_array().unwrap().iter().any(|t| t == "device"));

    // Saved: the Overview put back first, unknown fields left out.
    let (status, v) = app.send("PUT", URI, json!({ "version": 1, "dashboards": [gaming()] })).await;
    assert_eq!(status, OK, "{v}");
    let ids: Vec<&str> = v["dashboards"].as_array().unwrap().iter().map(|d| d["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["overview", "gaming"]);
    assert!(v["dashboards"][1]["sections"][0]["cards"][1].get("colour").is_none());
    assert_eq!(app.get(URI).await["dashboards"], v["dashboards"]);
    // In the configuration file.
    let file: Value = serde_json::from_str(&std::fs::read_to_string(app.dir.join("config.json")).unwrap()).unwrap();
    assert_eq!(file["dashboards"][1]["name"], "Gaming");

    // Mistakes change nothing.
    for (body, why) in [
        (json!({ "version": 2, "dashboards": [] }), "format 2"),
        (json!({ "dashboards": [ { "id": "x", "name": "X", "sections": [ { "id": "s", "cards": [ { "id": "a", "type": "radar", "w": 1, "h": 1 } ] } ] } ] }), "no card type"),
        (json!({ "dashboards": [ { "id": "x", "name": "X", "sections": [ { "id": "s", "span": 6, "cards": [] } ] } ] }), "span"),
    ] {
        let (status, v) = app.send("PUT", URI, body).await;
        assert_eq!(status, BAD, "{v}");
        assert!(v["error"].as_str().unwrap().contains(why), "{why}: {v}");
    }
    let (status, _) = app.send("PUT", URI, json!({ "dashboards": [ { "id": "x" } ] })).await;
    assert!(status.is_client_error(), "a dashboard without a name: {status}");
    assert_eq!(app.get(URI).await["dashboards"], v["dashboards"]);

    // From a paired phone too: back to only the automatic Overview, which the file doesn't keep.
    let (status, v) = app.lan_call("PUT", URI, Some(json!({ "dashboards": [] }))).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["dashboards"], first["dashboards"]);
    assert!(lock(&app.state.config).dashboards.is_empty());
}

#[tokio::test]
async fn a_layout_is_saved_and_an_older_page_does_not_lose_it() {
    let app = TestApp::new("dashboards-layout");
    let first = app.get(URI).await;
    assert_eq!(first["layouts"], json!(["tiles", "pc", "controls"]));
    assert_eq!(first["columns"], json!(["lighting", "fans", "gpu", "sound", "screens"]));
    assert_eq!(first["limits"]["beside"], 8);
    let desk = json!({ "id": "desk", "name": "Desk", "layout": "pc", "sections": [], "pc": [
        { "id": "cpu", "type": "readings", "side": "left", "device": "virtual:aio", "readings": ["cpu.temp"] } ] });
    let (status, v) = app.send("PUT", URI, json!({ "version": 1, "dashboards": [desk] })).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["dashboards"][1], desk);
    let file: Value = serde_json::from_str(&std::fs::read_to_string(app.dir.join("config.json")).unwrap()).unwrap();
    assert_eq!(file["dashboards"][1]["layout"], "pc");

    // A page from before layouts sends only what it knows.
    let old = json!({ "dashboards": [ { "id": "desk", "name": "Office", "sections": [] } ] });
    let (status, v) = app.send("PUT", URI, old).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!((&v["dashboards"][1]["name"], &v["dashboards"][1]["layout"], &v["dashboards"][1]["pc"]), (&json!("Office"), &json!("pc"), &desk["pc"]));

    // An unknown layout is refused, and nothing changes.
    let (status, _) = app.send("PUT", URI, json!({ "dashboards": [ { "id": "desk", "name": "Desk", "layout": "wheel" } ] })).await;
    assert!(status.is_client_error(), "{status}");
    assert_eq!(app.get(URI).await["dashboards"], v["dashboards"]);
}
