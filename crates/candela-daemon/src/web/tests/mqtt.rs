//! Settings → Connections over HTTP: the settings, checked; the password never
//! shown; this PC only. The link itself is tested against a fake broker in
//! `mqtt/tests.rs`.

use super::{BAD, FORBIDDEN, OK, TestApp};
use crate::state::lock;
use serde_json::json;

#[tokio::test]
async fn home_assistant_settings_are_checked_and_the_password_never_shown() {
    let app = TestApp::new("mqtt-settings");
    let v = app.get("/api/mqtt").await;
    assert_eq!(v["enabled"], false);
    assert_eq!(v["port"], 1883);
    assert_eq!(v["password_set"], false);
    assert_eq!(v["discovery_prefix"], "homeassistant");
    assert_eq!(v["control"], json!({"lighting": true, "cooling": false}));
    assert_eq!(v["sensors"], json!(["cpu.temp", "gpu.temp", "coolant", "cpu.load", "gpu.load"]));
    assert_eq!(v["interval_s"], 10);
    assert_eq!(v["status"]["state"], "off");
    // The broker's address comes first.
    let (status, v) = app.send("PUT", "/api/mqtt", json!({"enabled": true})).await;
    assert_eq!(status, BAD, "{v}");
    for bad in [
        json!({"host": "mqtt://broker"}),
        json!({"port": 0}),
        json!({"port": 70000}),
        json!({"interval_s": 1}),
        json!({"discovery_prefix": "home/#"}),
        json!({"node_id": "my pc"}),
        json!({"control": {"fans": true}}),
        json!({"sensors": "cpu.temp"}),
        json!({"tls": "yes"}),
        json!({"colour": "red"}),
        // One wrong part: nothing of the rest is kept.
        json!({"host": "broker.local", "port": -1}),
    ] {
        let (status, v) = app.send("PUT", "/api/mqtt", bad.clone()).await;
        assert_eq!(status, BAD, "{bad}: {v}");
    }
    assert_eq!(lock(&app.state.config).mqtt, crate::mqtt::MqttConfig::default());

    // The password: set, never shown, kept in the settings file.
    let (status, v) = app
        .send(
            "PUT",
            "/api/mqtt",
            json!({
                "host": " broker.local ",
                "username": "ha",
                "password": "secret",
                "sensors": ["cpu.temp", "cpu.temp", "coolant"],
                "control": {"cooling": true},
                "interval_s": 30,
            }),
        )
        .await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["host"], "broker.local");
    assert_eq!(v["password_set"], true);
    assert!(v.get("password").is_none());
    assert!(!v.to_string().contains("secret"));
    assert_eq!(v["sensors"], json!(["cpu.temp", "coolant"]));
    assert_eq!(v["control"], json!({"lighting": true, "cooling": true}));
    let saved = crate::config::Config::load(&app.dir.join("config.json")).unwrap();
    assert_eq!(saved.mqtt.password.as_deref(), Some("secret"));
    assert_eq!(saved.mqtt.interval_s, 30);
    assert!(!app.get("/api/settings").await.to_string().contains("secret"));
    // Absent: kept. Empty: removed.
    let (_, v) = app.send("PUT", "/api/mqtt", json!({"username": "homeassistant"})).await;
    assert_eq!(v["password_set"], true);
    let (_, v) = app.send("PUT", "/api/mqtt", json!({"password": ""})).await;
    assert_eq!(v["password_set"], false);
    assert_eq!(lock(&app.state.config).mqtt.password, None);
    // Nothing runs while the link is off.
    assert_eq!(v["status"]["state"], "off");
}

#[tokio::test]
async fn turning_home_assistant_on_keeps_the_pcs_id() {
    let app = TestApp::new("mqtt-on");
    // A port nothing listens on, on this PC: never a real broker.
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let (status, v) = app
        .send("PUT", "/api/mqtt", json!({"enabled": true, "host": "127.0.0.1", "port": port}))
        .await;
    assert_eq!(status, OK, "{v}");
    assert_ne!(v["status"]["state"], "off");
    let id = lock(&app.state.config).mqtt.node_id.clone();
    assert!(!id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'), "{id}");
    assert_eq!(v["node_id"], id.as_str());
    // Off again: the id stays, so Home Assistant's entities do too.
    let (status, v) = app.send("PUT", "/api/mqtt", json!({"enabled": false})).await;
    assert_eq!(status, OK);
    assert_eq!(v["status"]["state"], "off");
    assert_eq!(lock(&app.state.config).mqtt.node_id, id);
    let (status, v) = app.send("PUT", "/api/mqtt", json!({"node_id": "desk-pc"})).await;
    assert_eq!(status, OK);
    assert_eq!(v["node_id"], "desk-pc");
}

#[tokio::test]
async fn only_this_pc_sees_or_changes_home_assistant() {
    let app = TestApp::new("mqtt-lan");
    let (status, _) = app.lan_call("GET", "/api/mqtt", None).await;
    assert_eq!(status, FORBIDDEN);
    let (status, _) = app.lan_call("PUT", "/api/mqtt", Some(json!({"host": "evil.example"}))).await;
    assert_eq!(status, FORBIDDEN);
    assert_eq!(lock(&app.state.config).mqtt.host, "");
}
