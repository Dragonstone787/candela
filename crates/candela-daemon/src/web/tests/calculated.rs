//! Calculated sensors over HTTP: made, listed, published, changed and removed.

use super::{BAD, NOT_FOUND, OK, TestApp};
use crate::config::Config;
use crate::state::lock;
use axum::http::StatusCode;
use serde_json::json;

/// One round of the sensor thread: `cpu.temp` and `gpu.temp` as given, then the
/// calculated sensors made from them.
fn round(app: &TestApp, cpu: f32, gpu: f32) {
    {
        let mut bus = lock(&app.state.signals);
        bus.set("cpu.temp", cpu);
        bus.set("gpu.temp", gpu);
    }
    let made = crate::calculated::tick(&app.state, &[]);
    let mut table = lock(&app.state.sensors);
    for r in made {
        table
            .entries
            .insert(r.id.clone(), (crate::state::SensorEntry::new(r), 0));
    }
}

#[tokio::test]
async fn calculated_sensors_are_made_published_and_saved() {
    let app = TestApp::new("calculated");
    let (status, v) = app
        .send(
            "POST",
            "/api/sensors/calculated",
            json!({ "name": " CPU over GPU ", "kind": "difference", "inputs": ["cpu.temp", "gpu.temp"] }),
        )
        .await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["sensor"]["id"], "cpu_over_gpu");
    assert_eq!(v["sensor"]["name"], "CPU over GPU");
    let (status, v) = app
        .send(
            "POST",
            "/api/sensors/calculated",
            json!({ "name": "Hottest", "kind": "max", "inputs": ["cpu.temp", "gpu.temp", "sensor:calc/cpu_over_gpu"] }),
        )
        .await;
    assert_eq!(status, OK, "{v}");

    round(&app, 70.0, 55.0);
    let list = app.get("/api/sensors/calculated").await;
    let first = &list["sensors"][0];
    assert_eq!(first["signal"], "sensor:calc/cpu_over_gpu");
    assert_eq!((first["value"].clone(), first["unit"].clone()), (json!(15.0), json!("°C")));
    assert_eq!(list["sensors"][1]["value"], 70.0);
    assert_eq!(list["limits"]["sensors"], 32);
    // Published like any sensor: a signal, and a reading under "Calculated".
    let signals = app.get("/api/signals").await;
    assert_eq!(signals["signals"]["sensor:calc/cpu_over_gpu"], 15.0);
    let listed = signals["sensors"].as_array().unwrap();
    assert!(
        listed.iter().any(|s| s["name"] == "sensor:calc/cpu_over_gpu" && s["hardware"] == "Calculated" && s["kind"] == "temperature"),
        "{listed:?}"
    );
    // Fan curves can pick it.
    let fans = app.get("/api/fans").await;
    assert!(fans["sensors"].as_array().unwrap().iter().any(|s| s["id"] == "sensor:calc/hottest"));

    // Saved, and read back by a new start.
    let saved = Config::load(&app.dir.join("config.json")).unwrap();
    assert_eq!(saved.calculated_sensors.len(), 2);

    // Changed: the id stays.
    let (status, v) = app
        .send(
            "PUT",
            "/api/sensors/calculated/cpu_over_gpu",
            json!({ "name": "CPU warmer by", "kind": "offset", "inputs": ["cpu.temp"], "offset": -10 }),
        )
        .await;
    assert_eq!((status, v["sensor"]["id"].clone()), (OK, json!("cpu_over_gpu")), "{v}");
    round(&app, 70.0, 55.0);
    let list = app.get("/api/sensors/calculated").await;
    assert_eq!((list["sensors"][0]["name"].clone(), list["sensors"][0]["value"].clone()), (json!("CPU warmer by"), json!(60.0)));

    // An input without a value: no value, and which input it waits for.
    lock(&app.state.signals).remove_prefix("gpu.");
    let made = crate::calculated::tick(&app.state, &[]);
    assert_eq!(made.len(), 1, "only the offset still has its input");
    let list = app.get("/api/sensors/calculated").await;
    assert_eq!((list["sensors"][1]["value"].clone(), list["sensors"][1]["missing"].clone()), (json!(null), json!("gpu.temp")));

    // Removed.
    let (status, _) = app.call("DELETE", "/api/sensors/calculated/hottest", None, &[]).await;
    assert_eq!(status, OK);
    let (status, _) = app.call("DELETE", "/api/sensors/calculated/hottest", None, &[]).await;
    assert_eq!(status, NOT_FOUND);
    assert_eq!(app.get("/api/sensors/calculated").await["sensors"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn wrong_calculated_sensors_are_refused() {
    let app = TestApp::new("calculated-bad");
    let post = |body| app.send("POST", "/api/sensors/calculated", body);
    for body in [
        json!({ "name": "One", "kind": "difference", "inputs": ["cpu.temp"] }),
        json!({ "name": "", "kind": "offset", "inputs": ["cpu.temp"] }),
        json!({ "name": "Slow", "kind": "moving_average", "inputs": ["cpu.temp"], "window_s": 900 }),
        json!({ "name": "Self", "kind": "offset", "inputs": ["sensor:calc/self"] }),
        json!({ "name": "Many", "kind": "max", "inputs": ["a", "b", "c", "d", "e", "f", "g", "h", "i"] }),
    ] {
        let (status, v) = post(body.clone()).await;
        assert_eq!(status, BAD, "{body}: {v}");
        assert!(v["error"].is_string());
    }
    let (status, _) = post(json!({ "name": "No kind", "inputs": ["cpu.temp"] })).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _) = post(json!({ "name": "Twin", "kind": "offset", "inputs": ["cpu.temp"] })).await;
    assert_eq!(status, OK);
    let (status, v) = post(json!({ "name": "twin", "kind": "offset", "inputs": ["gpu.temp"] })).await;
    assert_eq!(status, BAD, "names are unique: {v}");
    let (status, _) = app
        .send("PUT", "/api/sensors/calculated/nope", json!({ "name": "X", "kind": "offset", "inputs": ["a"] }))
        .await;
    assert_eq!(status, NOT_FOUND);
    // Nothing wrong was saved.
    assert_eq!(lock(&app.state.config).calculated_sensors.len(), 1);
}
