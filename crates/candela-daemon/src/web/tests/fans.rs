//! Fan control over HTTP, with the demo's simulated fans and AIO.

use super::{BAD, NOT_FOUND, OK, TestApp};
use crate::config::Config;
use crate::state::lock;
use serde_json::{Value, json};

const PORT1: &str = "/api/fans/virtual%3Ahub/port1";
const PUMP: &str = "/api/fans/virtual%3Aaio/pump";

fn channel<'a>(all: &'a Value, device: &str, channel: &str) -> &'a Value {
    all["channels"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["device"] == device && c["channel"] == channel)
        .unwrap_or_else(|| panic!("no channel {device} {channel}: {all}"))
}

#[tokio::test]
async fn the_demo_channels_are_listed_unmanaged_with_presets_and_sensors() {
    let app = TestApp::new("fans-list");
    lock(&app.state.signals).set("cpu.temp", 52.25);
    let all = app.get("/api/fans").await;
    let ids: Vec<(String, String)> = all["channels"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            (
                c["device"].as_str().unwrap().into(),
                c["channel"].as_str().unwrap().into(),
            )
        })
        .collect();
    let want: Vec<(String, String)> = [
        ("virtual:hub", "port1"),
        ("virtual:hub", "port2"),
        ("virtual:hub", "port3"),
        ("virtual:aio", "pump"),
        ("virtual:aio", "fans"),
        ("virtual:wireless", "fans"),
        // The demo NVIDIA GPU's fans, after the devices'.
        ("demo:gpu0", "fan1"),
        ("demo:gpu0", "fan2"),
    ]
    .iter()
    .map(|(d, c)| (d.to_string(), c.to_string()))
    .collect();
    assert_eq!(ids, want);
    let pump = channel(&all, "virtual:aio", "pump");
    assert_eq!(pump["kind"], "pump");
    assert_eq!(pump["state"], "unmanaged");
    assert_eq!(pump["device_name"], "Galahad II LCD");
    assert_eq!(
        pump["limits"],
        json!({"min_duty": 50.0, "max_duty": 100.0, "floor": 50.0, "can_stop": false, "can_hand_back": true, "only_hands_back": false, "left_at_full": false})
    );
    // The wireless fans: nothing takes them over, so they stop at a speed.
    let wireless = channel(&all, "virtual:wireless", "fans");
    assert_eq!(wireless["limits"]["can_hand_back"], false);
    assert_eq!(
        (
            wireless["config"]["on_exit"].as_str(),
            wireless["config"]["exit_duty"].as_f64()
        ),
        (Some("duty"), Some(100.0))
    );
    let cfg = &pump["config"];
    assert_eq!(cfg["mode"], "unmanaged");
    assert_eq!(
        (cfg["preset"].as_str(), cfg["sensor"].as_str()),
        (Some("balanced"), Some("cpu.temp"))
    );
    assert_eq!(
        (cfg["on_exit"].as_str(), cfg["exit_duty"].as_f64()),
        (Some("duty"), Some(100.0))
    );
    let fan = channel(&all, "virtual:hub", "port1");
    assert_eq!(fan["config"]["on_exit"], "hardware");
    assert_eq!(
        (fan["name"].as_str(), fan["fans"].as_u64()),
        (Some("Port 1"), Some(3))
    );
    assert_eq!(channel(&all, "virtual:hub", "port3")["fans"], 1);
    assert_eq!(fan["label"], Value::Null);
    let presets = all["presets"].as_array().unwrap();
    assert_eq!(presets.len(), 8);
    let quiet_pump = presets
        .iter()
        .find(|p| p["id"] == "quiet" && p["kind"] == "pump")
        .unwrap();
    assert!(
        quiet_pump["points"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p[1].as_f64().unwrap() >= 50.0)
    );
    let cpu = all["sensors"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == "cpu.temp")
        .unwrap();
    assert_eq!(
        *cpu,
        json!({"id": "cpu.temp", "name": "CPU", "hardware": null, "value": 52.3, "unit": "°C", "presets": true, "range": [30.0, 95.0]})
    );

    // Devices list their channels.
    let aio = app.device("virtual:aio").await;
    assert_eq!(
        aio["fan_channels"],
        json!([{"id": "pump", "name": "Pump", "kind": "pump"}, {"id": "fans", "name": "Fans", "kind": "fan"}])
    );
    assert_eq!(app.device("virtual:ram1").await["fan_channels"], json!([]));
}

#[tokio::test]
async fn settings_apply_at_once_are_saved_and_can_be_undone() {
    let app = TestApp::new("fans-put");
    let (status, v) = app
        .send(
            "PUT",
            PORT1,
            json!({"mode": "fixed", "duty": 45, "label": " Front intake "}),
        )
        .await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(
        (v["state"].as_str(), v["duty"].as_f64()),
        (Some("ok"), Some(45.0))
    );
    assert_eq!(v["label"], "Front intake");
    assert_eq!(v["config"]["mode"], "fixed");
    assert!(
        v["rpm"].as_u64().is_some(),
        "the simulated fan reports its speed: {v}"
    );
    let saved = Config::load(&app.dir.join("config.json")).unwrap();
    assert_eq!(saved.fans["virtual:hub"]["port1"].duty, Some(45.0));
    assert_eq!(
        saved.fans["virtual:hub"]["port1"].label.as_deref(),
        Some("Front intake")
    );

    // Partial updates keep the rest; the live status carries every channel.
    let (_, v) = app
        .send("PUT", PORT1, json!({"duty": 60, "response_s": 0}))
        .await;
    assert_eq!(
        (v["duty"].as_f64(), v["label"].as_str()),
        (Some(60.0), Some("Front intake"))
    );
    let live = app.state.fans.live_summary();
    let entry = live
        .iter()
        .find(|e| e["device"] == "virtual:hub" && e["channel"] == "port1")
        .unwrap();
    assert_eq!(
        (
            entry["channel"].as_str(),
            entry["duty"].as_f64(),
            entry["state"].as_str()
        ),
        (Some("port1"), Some(60.0), Some("ok"))
    );

    // A curve on a pushed signal.
    let (status, _) = app
        .send("POST", "/api/signals", json!({"test.temp": 50}))
        .await;
    assert_eq!(status, OK);
    let curve = json!({"mode": "curve", "sensor": "test.temp", "points": [[70, 100], [30, 20]], "smooth": false});
    let (status, v) = app.send("PUT", PORT1, curve).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(
        (v["duty"].as_f64(), v["temp"].as_f64()),
        (Some(60.0), Some(50.0))
    );
    assert_eq!(
        v["config"]["points"],
        json!([[30.0, 20.0], [70.0, 100.0]]),
        "sorted"
    );
    let all = app.get("/api/fans").await;
    assert!(
        all["sensors"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["id"] == "test.temp" && s["value"] == 50.0),
        "a signal in use is listed too: {}",
        all["sensors"]
    );
    lock(&app.state.config).fans.clear();
    let (_, v) = app
        .send(
            "PUT",
            PORT1,
            json!({"mode": "curve", "sensor": "gone.temp"}),
        )
        .await;
    assert_eq!(v["state"], "ok", "it waits for a first value");
    crate::fans::waited(&app.state);
    crate::fans::tick(&app.state);
    let live = app.state.fans.live_summary();
    let entry = live.iter().find(|e| e["device"] == "virtual:hub" && e["channel"] == "port1").unwrap();
    assert_eq!(entry["state"], "fallback");
    let all = app.get("/api/fans").await;
    let gone = all["sensors"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == "gone.temp")
        .unwrap();
    assert_eq!(gone["value"], Value::Null);
    app.send(
        "PUT",
        PORT1,
        json!({"mode": "fixed", "duty": 60, "label": "Front intake"}),
    )
    .await;

    // Back to unmanaged: the fan is handed back (the simulation reports no duty).
    let (_, v) = app.send("PUT", PORT1, json!({"mode": "unmanaged"})).await;
    assert_eq!(
        (v["state"].as_str(), v["duty"].clone()),
        (Some("unmanaged"), Value::Null)
    );
    assert_eq!(
        v["label"], "Front intake",
        "the settings are kept for next time"
    );
    // `null` restores a default.
    let (_, v) = app.send("PUT", PORT1, json!({"label": null})).await;
    assert_eq!(v["label"], Value::Null);
}

#[tokio::test]
async fn pumps_take_their_presets_and_never_less_than_the_floor() {
    let app = TestApp::new("fans-pump");
    lock(&app.state.signals).set("cpu.temp", 30.0);
    let (status, v) = app
        .send("PUT", PUMP, json!({"mode": "preset", "preset": "quiet"}))
        .await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["duty"], 50.0, "the quiet pump preset idles at the floor");
    for bad in [
        json!({"mode": "fixed", "duty": 30}),
        json!({"fallback_duty": 49}),
        json!({"exit_duty": 0}),
        json!({"points": [[30, 40], [80, 100]]}),
    ] {
        let (status, v) = app.send("PUT", PUMP, bad.clone()).await;
        assert_eq!(status, BAD, "{bad}: {v}");
        assert!(
            v["error"].as_str().unwrap().contains("minimum of 50"),
            "{v}"
        );
    }
    // A change ramps over the response time (2 s by default); 0 applies it at once.
    let (_, v) = app
        .send("PUT", PUMP, json!({"mode": "fixed", "duty": 55}))
        .await;
    assert!((50.0..=55.0).contains(&v["duty"].as_f64().unwrap()), "{v}");
    let (_, v) = app.send("PUT", PUMP, json!({"response_s": 0})).await;
    assert_eq!(v["duty"], 55.0);
}

#[tokio::test]
async fn invalid_settings_and_unknown_channels_are_refused() {
    let app = TestApp::new("fans-invalid");
    for (body, needle) in [
        (json!({"mode": "turbo"}), "turbo"),
        (json!({"speed": 3}), "speed"),
        (json!({"duty": 120}), "0 to 100"),
        (json!({"duty": "loud"}), "duty"),
        (json!({"preset": "loudest"}), "loudest"),
        (json!({"points": [[30, 40]]}), "2 to 8"),
        (json!({"points": [[30, 40], [30, 50]]}), "same input"),
        (json!({"hysteresis": 150}), "hysteresis"),
        (json!({"response_s": -1}), "response_s"),
        (json!({"on_exit": "explode"}), "explode"),
        (json!({"label": "x".repeat(65)}), "label"),
    ] {
        let (status, v) = app.send("PUT", PORT1, body.clone()).await;
        assert_eq!(status, BAD, "{body}: {v}");
        assert!(v["error"].as_str().unwrap().contains(needle), "{body}: {v}");
    }
    let (status, _) = app
        .send("PUT", "/api/fans/virtual%3Anone/fan", json!({}))
        .await;
    assert_eq!(status, NOT_FOUND);
    let (status, v) = app
        .send("PUT", "/api/fans/virtual%3Aram1/fan", json!({}))
        .await;
    assert_eq!(status, NOT_FOUND, "{v}");
    let (status, _) = app.send("PUT", PORT1, json!([1, 2])).await;
    assert!(status.is_client_error());
    // Nothing was saved or changed.
    assert!(lock(&app.state.config).fans.is_empty());
    let all = app.get("/api/fans").await;
    assert_eq!(channel(&all, "virtual:hub", "port1")["state"], "unmanaged");
}

#[tokio::test]
async fn channels_follow_the_hubs_ports_and_the_aios_version() {
    let app = TestApp::new("fans-setup");
    let ids = |all: &Value| -> Vec<String> {
        all["channels"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| {
                format!(
                    "{} {}",
                    c["device"].as_str().unwrap(),
                    c["channel"].as_str().unwrap()
                )
            })
            .collect()
    };
    // A managed port that loses its fans loses its channel (and is handed back).
    let (status, _) = app
        .send(
            "PUT",
            "/api/fans/virtual%3Ahub/port3",
            json!({"mode": "fixed"}),
        )
        .await;
    assert_eq!(status, OK);
    let (status, v) = app
        .send(
            "PATCH",
            "/api/devices/virtual%3Ahub",
            json!({"options": {"fans_3": 0, "fans_4": 2}}),
        )
        .await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(
        v["fan_channels"],
        json!([{"id": "port1", "name": "Port 1", "kind": "fan"}, {"id": "port2", "name": "Port 2", "kind": "fan"},
               {"id": "port4", "name": "Port 4", "kind": "fan"}])
    );
    crate::fans::tick(&app.state);
    let all = app.get("/api/fans").await;
    assert!(ids(&all).contains(&"virtual:hub port4".to_string()));
    assert!(!ids(&all).contains(&"virtual:hub port3".to_string()));
    let (status, _) = app
        .send(
            "PUT",
            "/api/fans/virtual%3Ahub/port3",
            json!({"mode": "fixed"}),
        )
        .await;
    assert_eq!(status, NOT_FOUND);

    // The AIO's SL-INF version: its fans are the hub's, only the pump is left.
    let sl_inf = json!({"options": {"variant": "SL-INF (fans on a UNI HUB SL-INF)"}});
    let (status, v) = app
        .send("PATCH", "/api/devices/virtual%3Aaio", sl_inf)
        .await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(
        v["fan_channels"],
        json!([{"id": "pump", "name": "Pump", "kind": "pump"}])
    );
    let all = app.get("/api/fans").await;
    assert!(ids(&all).contains(&"virtual:aio pump".to_string()));
    assert!(!ids(&all).contains(&"virtual:aio fans".to_string()));
}

#[tokio::test]
async fn shared_curves_over_http() {
    let app = TestApp::new("fans-curves");
    let body = json!({
        "name": "Case fans", "sensors": ["cpu.temp", "gpu.temp"], "points": [[40, 25], [80, 100]],
        "channels": [ { "device": "virtual:hub", "channel": "port1" }, { "device": "virtual:aio", "channel": "fans" } ],
    });
    let (status, v) = app.send("POST", "/api/fans/curves", body).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!((v["id"].as_str(), v["channels"].as_array().map(Vec::len)), (Some("c1"), Some(2)));
    // Not taken for a device called "curves" by the channel route.
    let (status, v) = app.send("PUT", "/api/fans/curves/c1", json!({ "combine": "average" })).await;
    assert_eq!((status, v["combine"].as_str()), (OK, Some("average")), "{v}");
    let all = app.get("/api/fans").await;
    assert_eq!(all["curves"][0]["name"], "Case fans");
    let port1 = all["channels"].as_array().unwrap().iter().find(|c| c["channel"] == "port1").unwrap().clone();
    assert_eq!((port1["config"]["mode"].as_str(), port1["config"]["curve"].as_str()), (Some("curve"), Some("c1")));
    let (status, v) = app.send("PUT", "/api/fans/curves/c9", json!({ "name": "x" })).await;
    assert_eq!(status, NOT_FOUND, "{v}");
    let (status, v) = app.send("POST", "/api/fans/curves", json!({ "points": [[1, 2]] })).await;
    assert_eq!(status, BAD, "{v}");
    let (status, v) = app.call("DELETE", "/api/fans/curves/c1", None, &[]).await;
    assert_eq!(status, BAD, "in use: {v}");
    let (status, v) = app.call("DELETE", "/api/fans/curves/c1?release=true", None, &[]).await;
    assert_eq!((status, v["released"].as_u64()), (OK, Some(2)), "{v}");
    assert_eq!(app.get("/api/fans").await["curves"], json!([]));
}

#[tokio::test]
async fn a_fan_put_on_a_preset_goes_back_to_curve_after_its_shared_curve_was_deleted() {
    let app = TestApp::new("fans-deleted-curve");
    let body = json!({ "name": "Case", "channels": [ { "device": "virtual:hub", "channel": "port1" } ] });
    assert_eq!(app.send("POST", "/api/fans/curves", body).await.0, OK);
    assert_eq!(app.send("PUT", PORT1, json!({ "mode": "preset" })).await.0, OK);
    let (status, v) = app.call("DELETE", "/api/fans/curves/c1", None, &[]).await;
    assert_eq!(status, OK, "nobody follows it now: {v}");
    // "Curve": its own points, as the curve it followed is gone.
    let (status, v) = app.send("PUT", PORT1, json!({ "mode": "curve" })).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!((v["config"]["mode"].as_str(), &v["config"]["curve"]), (Some("curve"), &Value::Null));
    // One named in the change itself still has to exist.
    let (status, v) = app.send("PUT", PORT1, json!({ "curve": "c1" })).await;
    assert!(status == BAD && v["error"].as_str().unwrap().contains("c1"), "{v}");
}

#[tokio::test]
async fn a_channel_on_several_curves_over_http() {
    let app = TestApp::new("fans-several");
    for (name, sensor) in [("CPU", "cpu.temp"), ("Card", "gpu.temp")] {
        let body = json!({ "name": name, "sensors": [sensor], "points": [[40, 25], [80, 100]], "smooth": false, "response_s": 0 });
        assert_eq!(app.send("POST", "/api/fans/curves", body).await.0, OK);
    }
    lock(&app.state.signals).set("cpu.temp", 40.0);
    lock(&app.state.signals).set("gpu.temp", 60.0);
    let port = "/api/fans/virtual:hub/port1";
    let (status, v) = app.send("PUT", port, json!({ "mode": "curve", "curve": "c1", "curves": ["c2"] })).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!((v["config"]["curve"].as_str(), &v["config"]["curves"]), (Some("c1"), &json!(["c2"])));
    assert_eq!((v["duty"].as_f64(), v["temp"].as_f64()), (Some(62.5), Some(60.0)), "the card's is higher");
    assert_eq!(
        v["curves"],
        json!([{ "curve": "c1", "duty": 25.0, "temp": 40.0, "lost": false }, { "curve": "c2", "duty": 62.5, "temp": 60.0, "lost": false }])
    );
    // Both list it.
    let all = app.get("/api/fans").await;
    assert!(all["curves"].as_array().unwrap().iter().all(|c| c["channels"].as_array().unwrap().len() == 1), "{}", all["curves"]);
    let (status, v) = app.send("PUT", port, json!({ "curves": ["c9"] })).await;
    assert!(status == BAD && v["error"].as_str().unwrap().contains("c9"), "{v}");
    // One curve only: nothing to compare.
    let (_, v) = app.send("PUT", port, json!({ "curves": null })).await;
    assert_eq!((v["duty"].as_f64(), &v["curves"], &v["config"]["curves"]), (Some(25.0), &json!([]), &json!([])));
}

#[tokio::test]
async fn the_critical_override_is_shown_and_its_levels_are_settings() {
    let app = TestApp::new("fans-safety");
    let all = app.get("/api/fans").await;
    let safety = &all["safety"];
    assert_eq!(
        (safety["enabled"].clone(), safety["cpu_critical"].clone(), safety["gpu_critical"].clone()),
        (json!(true), json!(95.0), json!(90.0))
    );
    assert_eq!((safety["coolant_critical"].clone(), safety["active"].clone()), (json!(60.0), json!(false)));
    let (status, v) = app.send("PUT", "/api/fans/safety", json!({ "gpu_critical": 85, "hysteresis": 4 })).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!((v["gpu_critical"].clone(), v["hysteresis"].clone()), (json!(85.0), json!(4.0)));
    assert_eq!(app.get("/api/fans/safety").await["gpu_critical"], 85.0);
    let saved = Config::load(&app.state.config_path).unwrap();
    assert_eq!(saved.fan_safety.gpu_critical, 85.0);
    let (status, v) = app.send("PUT", "/api/fans/safety", json!({ "coolant_critical": 500 })).await;
    assert_eq!(status, BAD, "{v}");
    assert!(v["error"].as_str().unwrap().contains("coolant_critical"));
    let (status, _) = app.send("PUT", "/api/fans/safety", json!({ "loud": true })).await;
    assert_eq!(status, BAD);
}

#[tokio::test]
async fn the_demo_gpus_fans_take_speeds_and_go_back_to_the_card() {
    let app = TestApp::new("fans-gpu");
    const FAN1: &str = "/api/fans/demo%3Agpu0/fan1";
    let all = app.get("/api/fans").await;
    let fan1 = channel(&all, "demo:gpu0", "fan1");
    assert_eq!((&fan1["name"], &fan1["state"]), (&json!("Fan 1"), &json!("unmanaged")));
    assert_eq!(fan1["gpu"]["name"], "Demo NVIDIA GPU");
    // 20 % is below the card's 30 %.
    let (status, v) = app
        .send("PUT", FAN1, json!({"mode": "fixed", "duty": 20, "response_s": 0}))
        .await;
    assert_eq!(status, OK, "{v}");
    assert_eq!((v["state"].as_str(), v["duty"].as_f64()), (Some("ok"), Some(30.0)));
    assert_eq!(app.state.gpu.held_fans(), [("demo:gpu0".to_string(), 0)]);
    let (status, v) = app.send("PUT", FAN1, json!({"on_exit": "duty"})).await;
    assert_eq!(status, BAD, "{v}");
    let (status, _) = app.send("PUT", FAN1, json!({"mode": "unmanaged"})).await;
    assert_eq!(status, OK);
    assert!(app.state.gpu.held_fans().is_empty());
}

#[tokio::test]
async fn a_test_run_is_started_watched_and_stopped_over_http() {
    let app = TestApp::new("fans-test-run");
    lock(&app.state.signals).set("cpu.temp", 42.0);
    // Read again and again, as on a real PC: a run ends when its sensor's last reading is old.
    let signals = std::sync::Arc::downgrade(&app.state.signals);
    std::thread::spawn(move || {
        while let Some(signals) = signals.upgrade() {
            lock(&signals).set("cpu.temp", 42.0);
            drop(signals);
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    });
    assert_eq!(app.get("/api/fans/test").await, Value::Null);
    let port1 = json!({ "channels": [{ "device": "virtual:hub", "channel": "port1" }] });
    let all = app.get("/api/fans").await;
    assert_eq!(all["test"], Value::Null);
    let fan = channel(&all, "virtual:hub", "port1");
    assert_eq!((&fan["measured"], &fan["no_test"], &fan["off"]), (&Value::Null, &json!("mode"), &Value::Null));

    // Candela has to set its speed first.
    let (status, v) = app.send("POST", "/api/fans/test", port1.clone()).await;
    assert_eq!(status, BAD, "{v}");
    assert!(v["error"].as_str().unwrap().contains("choose a preset"), "{v}");
    let (status, _) = app.send("PUT", PORT1, json!({ "mode": "fixed", "duty": 50 })).await;
    assert_eq!(status, OK);
    for body in [json!({}), json!({ "channels": [] }), json!({ "channels": [{ "device": "virtual:hub", "channel": "port1" }], "fast": true })] {
        let (status, v) = app.send("POST", "/api/fans/test", body).await;
        assert_eq!(status, BAD, "{v}");
    }
    let gone = json!({ "channels": [{ "device": "virtual:hub", "channel": "port9" }] });
    assert_eq!(app.send("POST", "/api/fans/test", gone).await.0, NOT_FOUND);

    let (status, run) = app.send("POST", "/api/fans/test", port1.clone()).await;
    assert_eq!(status, OK, "{run}");
    assert_eq!((&run["running"], &run["ended"]), (&json!(true), &Value::Null));
    let one = &run["channels"][0];
    assert_eq!((&one["name"], &one["state"], &one["step"], &one["duty"]), (&json!("Port 1"), &json!("running"), &json!("down"), &json!(100.0)));
    // The coolant is watched though no curve follows it.
    // (The made-up coolant warms and cools a little as time goes by.)
    let coolant = run["temps"][1]["temp"].as_f64().unwrap();
    assert!((25.0..40.0).contains(&coolant), "{run}");
    assert_eq!(run["temps"], json!([{ "part": "cpu", "temp": 42.0, "limit": 85.0 }, { "part": "coolant", "temp": coolant, "limit": 50.0 }]));
    let all = app.get("/api/fans").await;
    assert_eq!(all["test"]["id"], run["id"]);
    let fan = channel(&all, "virtual:hub", "port1");
    assert_eq!((&fan["state"], &fan["config"]["duty"]), (&json!("testing"), &json!(50.0)));

    // One at a time; the page says it is still there; an older run's page doesn't.
    assert_eq!(app.send("POST", "/api/fans/test", port1).await.0, BAD);
    let (status, v) = app.send("POST", "/api/fans/test/keep", json!({ "id": run["id"] })).await;
    assert_eq!((status, &v["running"]), (OK, &json!(true)), "{v}");
    assert_eq!(app.send("POST", "/api/fans/test/keep", json!({ "id": 1 })).await.0, NOT_FOUND);

    let (status, v) = app.call("POST", "/api/fans/test/stop", None, &[]).await;
    assert_eq!((status, &v["running"], &v["ended"]), (OK, &json!(false), &json!({ "how": "stopped" })), "{v}");
    assert_eq!(v["channels"][0]["state"], "left");
    let all = app.get("/api/fans").await;
    let fan = channel(&all, "virtual:hub", "port1");
    assert_eq!((&fan["state"], &fan["duty"], &fan["measured"]), (&json!("ok"), &json!(50.0), &Value::Null));
}

#[tokio::test]
async fn a_measurement_is_shown_and_can_be_forgotten() {
    let app = TestApp::new("fans-measured");
    let hub = app.state.devices.snapshot().into_iter().find(|s| s.info.id == "virtual:hub").unwrap().info;
    let measured = json!({ "virtual:hub": { "port1": {
        "at": 1_766_000_000, "driver": hub.driver, "controller": hub.name, "fans": 3,
        "points": [[24, 500], [50, 1050], [100, 2100]], "stopped_at": 21, "starts_at": 30,
    } } });
    lock(&app.state.config).fan_measured = serde_json::from_value(measured).unwrap();
    // (Without it none can be tested.)
    lock(&app.state.signals).set("cpu.temp", 42.0);
    let (status, v) = app.send("PUT", PORT1, json!({ "mode": "fixed", "duty": 50, "skip": [[40, 60], [58, 65]] })).await;
    assert_eq!(status, OK, "{v}");
    let all = app.get("/api/fans").await;
    let fan = channel(&all, "virtual:hub", "port1");
    assert_eq!(
        fan["measured"],
        json!({
            "at": 1_766_000_000, "controller": hub.name, "fans": 3,
            "points": [[24.0, 500.0], [50.0, 1050.0], [100.0, 2100.0]],
            "stops_below": 24.0, "starts_at": 30.0, "fits": true,
        })
    );
    assert_eq!((&fan["config"]["skip"], &fan["no_test"]), (&json!([[40.0, 65.0]]), &Value::Null));
    // 50 % is inside the speeds to skip: it runs at their upper edge.
    assert_eq!(fan["duty"], 65.0);
    assert_eq!(channel(&all, "virtual:hub", "port2")["measured"], Value::Null);

    // Kept in the file, and not part of an export's settings.
    assert!(Config::load(&app.state.config_path).unwrap().fan_measured["virtual:hub"].contains_key("port1"));
    let uri = format!("{PORT1}/measured");
    assert_eq!(app.call("DELETE", &uri, None, &[]).await.0, OK);
    assert_eq!(app.call("DELETE", &uri, None, &[]).await.0, NOT_FOUND);
    let all = app.get("/api/fans").await;
    assert_eq!(channel(&all, "virtual:hub", "port1")["measured"], Value::Null);
    assert!(Config::load(&app.state.config_path).unwrap().fan_measured.is_empty());
}

#[tokio::test]
async fn only_this_pc_starts_and_ends_a_test_run() {
    let app = TestApp::new("fans-test-lan");
    let body = json!({ "channels": [{ "device": "virtual:hub", "channel": "port1" }] });
    for (method, uri, body) in [
        ("POST", "/api/fans/test".to_string(), Some(body)),
        ("POST", "/api/fans/test/keep".into(), Some(json!({ "id": 1 }))),
        ("POST", "/api/fans/test/stop".into(), None),
        ("DELETE", format!("{PORT1}/measured"), None),
    ] {
        assert_eq!(app.lan_call(method, &uri, body).await.0, super::FORBIDDEN, "{method} {uri}");
    }
    assert_eq!(app.lan_call("GET", "/api/fans/test", None).await.0, OK);
}

#[tokio::test]
async fn the_fan_settings_of_a_controller_taken_out_can_be_forgotten_from_this_pc_only() {
    let app = TestApp::new("fans-forget");
    {
        let mut cfg = lock(&app.state.config);
        let fixed = crate::fans::FanConfig { mode: crate::fans::FanMode::Fixed, duty: Some(40.0), ..Default::default() };
        cfg.fans.entry("test:gone".into()).or_default().insert("port1".into(), fixed);
    }
    let (status, _) = app.lan_call("DELETE", "/api/fans/test%3Agone", None).await;
    assert_eq!(status, super::FORBIDDEN, "not from another computer");
    // The demo's hub is there.
    app.send("PUT", PORT1, json!({ "mode": "fixed", "duty": 40 })).await;
    let (status, v) = app.call("DELETE", "/api/fans/virtual%3Ahub", None, &[]).await;
    assert_eq!(status, axum::http::StatusCode::CONFLICT, "{v}");
    assert_eq!(v["error"], crate::fans::STILL_THERE);
    let (status, v) = app.call("DELETE", "/api/fans/test%3Agone", None, &[]).await;
    assert_eq!((status, v), (OK, json!({ "ok": true })));
    let kept: Vec<String> = lock(&app.state.config).fans.keys().cloned().collect();
    assert!(!kept.iter().any(|k| k == "test:gone"));
    assert!(kept.iter().any(|k| k == "virtual:hub"), "the others stay");
    let (status, _) = app.call("DELETE", "/api/fans/test%3Agone", None, &[]).await;
    assert_eq!(status, NOT_FOUND);
}
