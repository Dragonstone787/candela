//! Signals and events over HTTP: lifetimes, limits and thresholds.

use super::{BAD, OK, TestApp};
use crate::config::Config;
use crate::state::{MAX_PENDING_EVENTS, lock};
use axum::http::StatusCode;
use candela_core::Event;
use serde_json::{Map, Value, json};
use std::time::Duration;

#[tokio::test]
async fn pushed_signals_last_their_ttl() {
    let app = TestApp::new("signals-ttl");
    let (status, v) = app
        .send(
            "POST",
            "/api/signals",
            json!({ "ttl": 2, "short": 1, "x.y": 2 }),
        )
        .await;
    assert_eq!(
        (status, v),
        (OK, json!({ "ok": true, "set": 2 })),
        "ttl is not a signal"
    );
    let (status, _) = app
        .send("POST", "/api/signals", json!({ "long": 3, "ttl": null }))
        .await;
    assert_eq!(status, OK);
    assert_eq!(app.get("/api/signals").await["signals"]["short"], 1.0);

    tokio::time::sleep(Duration::from_millis(2100)).await;
    let later = app.get("/api/signals").await;
    assert!(
        later["signals"].get("short").is_none(),
        "stale signals are left out: {later}"
    );
    assert_eq!(later["signals"]["long"], 3.0, "pushes last 30 s by default");
    assert_eq!(
        lock(&app.state.signals).get("x.y"),
        None,
        "and read as missing"
    );

    for bad in [
        json!({ "ttl": 0, "a": 1 }),
        json!({ "ttl": -1, "a": 1 }),
        json!({ "ttl": 86401, "a": 1 }),
        json!({ "ttl": "5", "a": 1 }),
    ] {
        let (status, v) = app.send("POST", "/api/signals", bad.clone()).await;
        assert_eq!(status, BAD, "{bad}: {v}");
        assert!(v["error"].as_str().unwrap().contains("ttl"), "{v}");
    }
    assert_eq!(
        lock(&app.state.signals).get("a"),
        None,
        "nothing set from a refused push"
    );
}

#[tokio::test]
async fn a_pushed_room_sensor_drives_a_curve_for_its_whole_ttl() {
    let app = TestApp::new("signals-curve");
    let (status, _) = app.send("POST", "/api/signals", json!({ "room.temp": 22, "ttl": 90 })).await;
    assert_eq!(status, OK);
    let bus = lock(&app.state.signals);
    // A curve and a calculated sensor read it like this, and not only for 3 s.
    assert_eq!(bus.get_current("room.temp", Duration::ZERO), Some(22.0));
}

#[tokio::test]
async fn stale_signals_make_room_under_the_limit() {
    let app = TestApp::new("signals-limit");
    let push = |prefix: &str| {
        let body: Map<String, Value> = (0..256)
            .map(|i| (format!("{prefix}.{i}"), json!(i)))
            .collect();
        app.send("POST", "/api/signals", Value::Object(body))
    };
    // The bus full of values that are already stale ...
    {
        let mut bus = lock(&app.state.signals);
        for i in 0..4096 {
            bus.set_for(format!("old.{i}"), 1.0, Duration::ZERO);
        }
    }
    tokio::time::sleep(Duration::from_millis(5)).await;
    // ... takes new ones: the stale ones make room.
    let (status, v) = push("new").await;
    assert_eq!(status, OK, "{v}");
    assert!(lock(&app.state.signals).len() < 1024);

    // Fresh values count: the limit holds.
    {
        let mut bus = lock(&app.state.signals);
        for i in 0..4096 {
            bus.set(format!("live.{i}"), 1.0);
        }
    }
    let (status, v) = push("more").await;
    assert_eq!(status, BAD, "{v}");
}

#[tokio::test]
async fn events_are_cut_to_the_limits() {
    let app = TestApp::new("events-limits");
    let (status, _) = app
        .send(
            "POST",
            "/api/events",
            json!({ "name": "test.long", "value": 0.5, "text": "y".repeat(1000) }),
        )
        .await;
    assert_eq!(status, OK);
    let ev = lock(&app.state.pending_events).pop().unwrap();
    assert_eq!(ev.name, "test.long");
    assert_eq!(ev.value, Some(0.5));
    let text = ev.text.unwrap();
    assert_eq!(text.chars().count(), 256);
    assert!(text.ends_with('…'));

    for bad in [
        json!({ "name": "n".repeat(129) }),
        json!({ "name": " " }),
        json!({ "name": "test.big", "value": 1e39 }),
    ] {
        let (status, v) = app.send("POST", "/api/events", bad.clone()).await;
        assert_eq!(status, BAD, "{bad}: {v}");
    }
    // A name of 128 characters that aren't ASCII is fine.
    let (status, _) = app
        .send("POST", "/api/events", json!({ "name": "é".repeat(128) }))
        .await;
    assert_eq!(status, OK);

    // A flood waits no further than the limit, whatever its source.
    lock(&app.state.pending_events).clear();
    for _ in 0..MAX_PENDING_EVENTS + 100 {
        app.state
            .push_event(Event::new("flood").with_text("z".repeat(300)));
    }
    let pending = lock(&app.state.pending_events);
    assert_eq!(pending.len(), MAX_PENDING_EVENTS);
    assert!(
        pending
            .iter()
            .all(|e| e.text.as_ref().unwrap().chars().count() == 256)
    );
}

#[tokio::test]
async fn thresholds_fire_events_as_signals_cross_them() {
    let app = TestApp::new("thresholds");
    let rule = json!({ "signal": "room.temp", "above": 25, "hysteresis": 1, "event": "room_hot" });
    let (status, v) = app
        .send("PUT", "/api/thresholds", json!({ "thresholds": [rule] }))
        .await;
    assert_eq!((status, v), (OK, json!({ "ok": true })));

    // Noise around 25 fires once; below 24 it can fire again.
    for t in [24.0, 25.5, 24.5, 25.5, 23.0, 26.0] {
        let (status, _) = app
            .send("POST", "/api/signals", json!({ "room.temp": t }))
            .await;
        assert_eq!(status, OK);
    }
    let fired = lock(&app.state.signals).take_events();
    let got: Vec<(&str, Option<f32>)> = fired.iter().map(|e| (e.name.as_str(), e.value)).collect();
    assert_eq!(got, [("room_hot", Some(25.5)), ("room_hot", Some(26.0))]);
    assert_eq!(fired[0].text.as_deref(), Some("room.temp rose above 25"));

    let view = app.get("/api/thresholds").await;
    assert_eq!(
        view,
        json!({
            "thresholds": [{ "enabled": true, "signal": "room.temp", "above": 25.0, "hysteresis": 1.0, "event": "room_hot" }],
            "status": [{ "value": 26.0, "above": "tripped", "below": null }],
        })
    );
    // Kept in the configuration file, and applied again at the next start.
    let saved = Config::load(&app.dir.join("config.json")).unwrap();
    assert_eq!(saved.thresholds, lock(&app.state.config).thresholds);
    let restarted =
        crate::state::AppState::new(saved, app.dir.join("other.json"), Default::default());
    assert_eq!(lock(&restarted.signals).thresholds().len(), 1);

    // Bad rules are refused, saying why, and change nothing.
    for (bad, says) in [
        (json!({ "signal": "x", "event": "e" }), "give `above`"),
        (
            json!({ "signal": "x", "above": 1, "hysteresis": -1, "event": "e" }),
            "hysteresis can't be negative",
        ),
        (
            json!({ "signal": "", "above": 1, "event": "e" }),
            "name of a signal",
        ),
        (
            json!({ "signal": "x", "below": 1, "event": "" }),
            "the event needs a name",
        ),
    ] {
        let (status, v) = app
            .send("PUT", "/api/thresholds", json!({ "thresholds": [bad] }))
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
        assert!(v["error"].as_str().unwrap().contains(says), "{v}");
    }
    let many: Vec<Value> = (0..65)
        .map(|i| json!({ "signal": format!("s{i}"), "above": 1, "event": "e" }))
        .collect();
    let (status, _) = app
        .send("PUT", "/api/thresholds", json!({ "thresholds": many }))
        .await;
    assert_eq!(status, BAD);
    assert_eq!(
        app.get("/api/thresholds").await["thresholds"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    let (status, _) = app
        .send("PUT", "/api/thresholds", json!({ "thresholds": [] }))
        .await;
    assert_eq!(status, OK);
    assert!(lock(&app.state.config).thresholds.is_empty());
}
