//! Alerts over HTTP: the default rules, adding, changing and removing rules, the
//! checks, the status, and cancelling a countdown.

use super::{BAD, NOT_FOUND, OK, TestApp};
use crate::config::Config;
use crate::state::lock;
use axum::http::StatusCode;
use serde_json::json;

#[tokio::test]
async fn alert_rules_over_http() {
    let app = TestApp::new("alerts");
    let v = app.get("/api/alerts").await;
    let list = v["alerts"].as_array().unwrap();
    assert_eq!(list.len(), 4, "the defaults: {v}");
    assert!(list.iter().all(|a| a["power"] == "none" && a["notify"] == true));
    // Before the first round no temperature is judged yet.
    let state = |a: &serde_json::Value| if a["when"] == "critical" { "unwatched" } else { "ok" };
    assert!(list.iter().all(|a| a["state"] == state(a)), "{v}");
    assert_eq!(v["demo"], true);
    assert_eq!(v["power_grace_s"], 120);

    let (status, v) = app
        .send(
            "POST",
            "/api/alerts",
            json!({ "name": " Coolant too warm ", "when": "above", "signal": "aio.coolant_temp", "limit": 45, "for_s": 10, "power": "shutdown", "countdown_s": 90 }),
        )
        .await;
    assert_eq!(status, OK, "{v}");
    assert_eq!((v["alert"]["id"].clone(), v["alert"]["name"].clone()), (json!("a5"), json!("Coolant too warm")));
    let saved = Config::load(&app.dir.join("config.json")).unwrap();
    assert_eq!(saved.alerts.len(), 5);

    // Its state: the demo AIO's coolant is well below the limit.
    crate::alerts::tick(&app.state);
    let v = app.get("/api/alerts").await;
    // A critical temperature: the demo AIO's coolant is watched.
    let critical = &v["alerts"][1];
    assert_eq!((critical["state"].clone(), critical["watched"].clone()), (json!("ok"), json!(["coolant"])), "{critical}");
    let added = &v["alerts"][4];
    assert_eq!((added["state"].clone(), added["unit"].clone()), (json!("ok"), json!("°C")), "{added}");
    assert!(added["value"].is_null() || added["value"].as_f64() < Some(45.0), "{added}");

    let (status, v) = app
        .send(
            "PUT",
            "/api/alerts/a5",
            json!({ "name": "Coolant warm", "when": "above", "signal": "aio.coolant_temp", "limit": 40, "notify": false }),
        )
        .await;
    assert_eq!((status, v["alert"]["id"].clone()), (OK, json!("a5")), "{v}");
    assert_eq!(lock(&app.state.config).alerts[4].limit, 40.0);

    let (status, _) = app.call("DELETE", "/api/alerts/a1", None, &[]).await;
    assert_eq!(status, OK);
    let (status, _) = app.call("DELETE", "/api/alerts/a1", None, &[]).await;
    assert_eq!(status, NOT_FOUND);
    let ids: Vec<String> = lock(&app.state.config).alerts.iter().map(|a| a.id.clone()).collect();
    assert_eq!(ids, ["a2", "a3", "a4", "a5"]);

    // The status carries what's on, for the tray and every page.
    let status = app.get("/api/status").await;
    assert_eq!(status["alerts"], json!({ "language": "en", "active": [], "ended": [], "countdown": null }));
    // An alert Candela offers: the name saved, and the one to show.
    lock(&app.state.config).appearance.language = "de".into();
    let list = app.get("/api/alerts").await;
    let first = &list["alerts"][0];
    assert_eq!((first["name"].clone(), first["title"].clone()), (json!("Critical temperature"), json!("Kritische Temperatur")));
}

#[tokio::test]
async fn wrong_alert_rules_are_refused() {
    let app = TestApp::new("alerts-bad");
    let post = |body| app.send("POST", "/api/alerts", body);
    for body in [
        // One bad reading could shut the PC down.
        json!({ "name": "Quick", "when": "above", "signal": "cpu.temp", "limit": 90, "for_s": 1, "power": "shutdown" }),
        json!({ "name": "Short", "when": "above", "signal": "cpu.temp", "limit": 90, "power": "suspend", "countdown_s": 3 }),
        json!({ "name": "Blind", "when": "below", "limit": 10 }),
        json!({ "name": "", "when": "critical" }),
        json!({ "name": "Elsewhere", "when": "critical", "profile": "Nope" }),
    ] {
        let (status, v) = post(body.clone()).await;
        assert_eq!(status, BAD, "{body}: {v}");
        assert!(v["error"].is_string());
    }
    let (status, _) = post(json!({ "name": "No condition" })).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _) = post(json!({ "name": "Shape", "when": "sideways" })).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _) = app
        .send("PUT", "/api/alerts/a9", json!({ "name": "X", "when": "critical" }))
        .await;
    assert_eq!(status, NOT_FOUND);
    assert_eq!(lock(&app.state.config).alerts.len(), 4, "nothing wrong was saved");
}

#[tokio::test]
async fn a_temperature_limit_no_pc_reaches_is_refused() {
    let app = TestApp::new("alerts-hot");
    let rule = |limit: f64| json!({ "name": "Coolant", "when": "above", "signal": "aio.coolant_temp", "limit": limit, "for_s": 10 });
    // "62,5" read without its comma.
    let (status, v) = app.send("POST", "/api/alerts", rule(625.0)).await;
    assert_eq!(status, BAD, "{v}");
    assert!(v["error"].as_str().unwrap().contains("at most 150 °C"), "{v}");
    let (status, v) = app.send("POST", "/api/alerts", rule(62.5)).await;
    assert_eq!(status, OK, "{v}");
    let id = v["alert"]["id"].as_str().unwrap().to_string();
    let (status, _) = app.send("PUT", &format!("/api/alerts/{id}"), rule(625.0)).await;
    assert_eq!(status, BAD);
    // A reading in another unit may go higher: a clock.
    let fast = json!({ "name": "Fast", "when": "above", "signal": "gpu.clock", "limit": 2000, "for_s": 10 });
    let (status, v) = app.send("POST", "/api/alerts", fast).await;
    assert_eq!(status, OK, "{v}");
}

#[tokio::test]
async fn an_alert_without_its_limit_is_refused() {
    let app = TestApp::new("alerts-no-limit");
    let rule = json!({ "name": "Typo", "when": "above", "signal": "cpu.temp", "lmit": 90, "for_s": 10, "power": "shutdown" });
    let (status, v) = app.send("POST", "/api/alerts", rule).await;
    assert_eq!(status, BAD, "{v}");
    assert_eq!(v["error"], "above and below need a limit");
    let (status, _) = app.send("POST", "/api/alerts", json!({ "name": "Cold", "when": "below", "signal": "x", "limit": null })).await;
    assert_eq!(status, BAD);
    let (status, v) = app.send("POST", "/api/alerts", json!({ "name": "Pump", "when": "stalled" })).await;
    assert_eq!(status, OK, "other conditions need none: {v}");
    let id = v["alert"]["id"].as_str().unwrap().to_string();
    let (status, _) = app.send("PUT", &format!("/api/alerts/{id}"), json!({ "name": "Hot", "when": "above", "signal": "cpu.temp" })).await;
    assert_eq!(status, BAD, "nor when changed");
    // A saved rule without one still loads.
    let saved: crate::alerts::AlertRule = serde_json::from_value(json!({ "name": "Old", "when": "above", "signal": "cpu.temp" })).unwrap();
    assert_eq!(saved.limit, 0.0);
}

#[tokio::test]
async fn a_countdown_can_be_cancelled_from_a_paired_computer() {
    let app = TestApp::new("alerts-cancel");
    // Nothing counts down: nothing to cancel, from here or a paired computer.
    let (status, v) = app.send("POST", "/api/alerts/cancel", json!({})).await;
    assert_eq!((status, v["cancelled"].clone()), (OK, json!(false)));
    let (status, v) = app.lan_call("POST", "/api/alerts/cancel", Some(json!({}))).await;
    assert_eq!((status, v["cancelled"].clone()), (OK, json!(false)), "{v}");
    // Reading them is fine from there too; changing them is not.
    let (status, _) = app.lan_call("GET", "/api/alerts", None).await;
    assert_eq!(status, OK);
}

#[tokio::test]
async fn other_computers_cant_fake_what_a_shutdown_alert_watches() {
    let app = TestApp::new("alerts-push");
    // No alert turns the PC off: hardware readings are still this PC's, which the fans follow.
    let (status, v) = app.lan_call("POST", "/api/signals", Some(json!({ "cpu.temp": 30 }))).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{v}");
    let (status, v) = app.lan_call("POST", "/api/signals", Some(json!({ "loop.flow": 1 }))).await;
    assert_eq!(status, OK, "{v}");
    let (status, v) = app
        .send(
            "POST",
            "/api/alerts",
            json!({ "name": "Flow", "when": "below", "signal": "loop.flow", "limit": 0.5, "power": "shutdown" }),
        )
        .await;
    assert_eq!(status, OK, "{v}");
    for body in [json!({ "loop.flow": 0 }), json!({ "cpu.temp": 99 }), json!({ "sensor:hwmon/x/temp1": 99, "mine": 1 })] {
        let (status, v) = app.lan_call("POST", "/api/signals", Some(body.clone())).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}: {v}");
    }
    let (status, _) = app.lan_call("POST", "/api/signals", Some(json!({ "mine": 1 }))).await;
    assert_eq!(status, OK, "other names still work");
    // This PC's own scripts may push anything.
    let (status, _) = app.send("POST", "/api/signals", json!({ "loop.flow": 2.0 })).await;
    assert_eq!(status, OK);
}
