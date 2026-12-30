//! The sensor history over HTTP: readings in steps, what can be logged, the
//! settings, and what happened.

use super::{BAD, FORBIDDEN, LOOPBACK, OK, TestApp};
use crate::history::{EventKind, HistorySettings, now_ms};
use crate::state::lock;
use crate::web::router;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use serde_json::{Value, json};
use std::sync::Arc;
use tower::ServiceExt;

/// A GET from this PC: the status, the headers and the body as text.
pub(super) async fn fetch(app: &TestApp, uri: &str) -> (StatusCode, HeaderMap, String) {
    let mut req = Request::builder()
        .uri(uri)
        .header("host", "127.0.0.1:7733")
        .body(Body::empty())
        .unwrap();
    super::peer(&mut req, LOOPBACK);
    let resp = router(Arc::clone(&app.state)).oneshot(req).await.unwrap();
    let (status, headers) = (resp.status(), resp.headers().clone());
    let body = axum::body::to_bytes(resp.into_body(), 1 << 26).await.unwrap();
    (status, headers, String::from_utf8(body.to_vec()).expect("UTF-8"))
}

fn open(app: &TestApp) {
    assert!(app.state.history.open(&app.dir.join("history"), &HistorySettings::default()));
}

/// A whole minute `back` minutes ago, in seconds since 1970.
fn minutes_ago(back: i64) -> i64 {
    (now_ms().div_euclid(60_000) - back) * 60
}

fn numbers(v: &Value) -> Vec<Option<f64>> {
    v.as_array().expect("an array").iter().map(Value::as_f64).collect()
}

#[tokio::test]
async fn readings_come_as_seconds_or_in_steps() {
    let app = TestApp::new("history-steps");
    open(&app);
    let t0 = minutes_ago(10);
    app.state
        .history
        .log_for_test(t0..t0 + 300, &[("cpu.temp", "CPU", "°C")], |t, _| 40.0 + ((t - t0) % 10) as f32);
    let (from, to) = (t0 * 1000, (t0 + 299) * 1000);

    // Each second, as it was logged.
    let v = app.get(&format!("/api/history?readings=cpu.temp&from={from}&to={to}&step=1")).await;
    assert_eq!((v["step_s"].as_i64(), v["source"].as_str()), (Some(1), Some("seconds")), "{v}");
    assert_eq!(v["t"].as_array().map(Vec::len), Some(300));
    assert_eq!(v["t"][0], from);
    let cpu = &v["readings"][0];
    assert_eq!((cpu["name"].as_str(), cpu["label"].as_str(), cpu["unit"].as_str()), (Some("cpu.temp"), Some("CPU"), Some("°C")));
    assert_eq!(numbers(&cpu["v"])[..3], [Some(40.0), Some(41.0), Some(42.0)]);
    assert!(cpu.get("min").is_none());
    assert_eq!(v["latest_ms"], to);

    // About 30 points: ten-second steps, each with its lowest, average and highest.
    let v = app
        .get(&format!("/api/history?readings=cpu.temp,gpu.temp&from={from}&to={to}&points=30"))
        .await;
    assert_eq!(v["step_s"], 10);
    assert_eq!(v["t"].as_array().map(Vec::len), Some(30));
    let cpu = &v["readings"][0];
    assert!(numbers(&cpu["min"]).iter().all(|m| *m == Some(40.0)));
    assert!(numbers(&cpu["avg"]).iter().all(|m| *m == Some(44.5)));
    assert!(numbers(&cpu["max"]).iter().all(|m| *m == Some(49.0)));
    // Nothing logged for the GPU here: empty steps.
    assert!(numbers(&v["readings"][1]["avg"]).iter().all(Option::is_none));

    // Minutes, as a long range comes.
    let v = app.get(&format!("/api/history?readings=cpu.temp&from={from}&to={to}&step=60")).await;
    assert_eq!((v["step_s"].as_i64(), v["source"].as_str()), (Some(60), Some("minutes")));
    assert_eq!(numbers(&v["readings"][0]["avg"]), [Some(44.5); 5]);

    // Times back from now; the default range is the last hour.
    let v = app.get("/api/history?readings=cpu.temp&from=-2h&to=now").await;
    assert_eq!(v["step_s"], 15);
    let v = app.get("/api/history?readings=cpu.temp").await;
    let span = v["to"].as_i64().unwrap() - v["from"].as_i64().unwrap();
    assert_eq!(span, 3_600_000);
    assert_eq!(v["step_s"], 10, "600 points by default");

    // A paired computer may read the history.
    let (status, v) = app.lan_call("GET", &format!("/api/history?readings=cpu.temp&from={from}&to={to}"), None).await;
    assert_eq!(status, OK, "{v}");
}

#[tokio::test]
async fn every_parameter_is_checked() {
    let app = TestApp::new("history-checks");
    open(&app);
    let many = (0..33).map(|i| format!("r{i}")).collect::<Vec<_>>().join(",");
    for uri in [
        "/api/history".to_string(),
        "/api/history?readings=".into(),
        format!("/api/history?readings={many}"),
        "/api/history?readings=cpu.temp&points=0".into(),
        "/api/history?readings=cpu.temp&points=4001".into(),
        "/api/history?readings=cpu.temp&points=many".into(),
        "/api/history?readings=cpu.temp&step=7".into(),
        "/api/history?readings=cpu.temp&step=1&points=10".into(),
        "/api/history?readings=cpu.temp&from=-24h&step=1".into(),
        "/api/history?readings=cpu.temp&from=-401d".into(),
        "/api/history?readings=cpu.temp&from=now&to=-1h".into(),
        "/api/history?readings=cpu.temp&from=yesterday".into(),
        "/api/history?readings=cpu.temp&to=9999999999999".into(),
        "/api/history?readings=cpu.temp&colour=red".into(),
        "/api/history/events?kinds=explosion".into(),
        "/api/history/events?limit=0".into(),
        "/api/history/events?limit=5001".into(),
        "/api/history/events?from=-1h&to=-2h".into(),
        "/api/history/events?readings=cpu.temp".into(),
    ] {
        let (status, v) = app.call("GET", &uri, None, &[]).await;
        assert_eq!(status, BAD, "{uri}: {v}");
        assert!(v["error"].as_str().is_some_and(|e| !e.is_empty()), "{uri}: {v}");
    }
    // At most 4000 steps: a day of seconds is too many, at 30 s fine.
    let v = app.get("/api/history?readings=cpu.temp&from=-24h&step=30").await;
    assert_eq!(v["t"].as_array().map(Vec::len), Some(2881));
    // An ISO time, its + sent as %2B.
    let v = app.get("/api/history?readings=cpu.temp&from=2026-01-01T09:00:00%2B01:00&to=2026-01-01T09:00:00Z").await;
    assert_eq!(v["from"], 1_767_254_400_000_i64);
}

#[tokio::test]
async fn the_readings_say_what_is_logged_and_what_could_be() {
    let app = TestApp::new("history-readings");
    open(&app);
    // A script's value, logged by its name; a reading kept from before.
    lock(&app.state.signals).set("script.value", 5.0);
    lock(&app.state.config).history.readings = vec!["script.value".into(), "gone.reading".into()];
    let t0 = minutes_ago(5);
    app.state.history.log_for_test(t0..t0 + 5, &[("old.reading", "Old", "W")], |_, _| 1.0);

    let v = app.get("/api/history/readings").await;
    assert_eq!((v["max_logged"].as_i64(), v["max_asked"].as_i64()), (Some(512), Some(32)));
    let list = v["readings"].as_array().expect("readings");
    let find = |name: &str| {
        list.iter()
            .find(|r| r["name"] == name)
            .unwrap_or_else(|| panic!("no {name} in {list:?}"))
            .clone()
    };
    let cpu = find("cpu.temp");
    assert_eq!((cpu["default"].as_bool(), cpu["logged"].as_bool()), (Some(true), Some(true)), "{cpu}");
    let script = find("script.value");
    assert_eq!((script["group"].as_str(), script["logged"].as_bool(), script["available"].as_bool()), (Some("Other"), Some(true), Some(true)));
    assert_eq!(script["default"], false);
    let gone = find("gone.reading");
    assert_eq!((gone["group"].as_str(), gone["available"].as_bool()), (Some("Not available now"), Some(false)));
    let old = find("old.reading");
    assert_eq!((old["group"].as_str(), old["label"].as_str(), old["unit"].as_str()), (Some("Kept from before"), Some("Old"), Some("W")));
    assert_eq!((old["stored"].as_bool(), old["logged"].as_bool()), (Some(true), Some(false)));
    // Each name once.
    let mut names: Vec<&str> = list.iter().filter_map(|r| r["name"].as_str()).collect();
    let all = names.len();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), all);
    // Every fan or pump that reports its speed is logged by default.
    for fan in list.iter().filter(|r| r["name"].as_str().is_some_and(|n| n.starts_with("fan:"))) {
        assert_eq!((fan["group"].as_str(), fan["unit"].as_str(), fan["logged"].as_bool()), (Some("Fans and pumps"), Some("RPM"), Some(true)));
    }
    let (status, _) = app.lan_call("GET", "/api/history/readings", None).await;
    assert_eq!(status, OK);
}

#[tokio::test]
async fn settings_change_by_parts_from_this_pc_only() {
    let app = TestApp::new("history-settings");
    open(&app);
    let v = app.get("/api/history/settings").await;
    assert_eq!(v["settings"], json!({"enabled": true, "readings": [], "excluded": [], "raw_hours": 24, "days": 30, "max_mb": 256, "game_frames": false}));
    assert_eq!(v["defaults"][0], "cpu.temp");
    assert_eq!(v["limits"]["raw_hours"], json!([1, 168]));
    assert_eq!(v["status"]["error"], Value::Null);

    // One part changes; the others stay.
    let (status, v) = app
        .send("PUT", "/api/history/settings", json!({"days": 7, "readings": ["gpu.hotspot", "gpu.hotspot"]}))
        .await;
    assert_eq!(status, OK, "{v}");
    assert_eq!((v["settings"]["days"].as_i64(), v["settings"]["raw_hours"].as_i64()), (Some(7), Some(24)));
    assert_eq!(v["settings"]["readings"], json!(["gpu.hotspot"]));
    let saved = crate::config::Config::load(&app.dir.join("config.json")).expect("saved");
    assert_eq!(saved.history.days, 7);

    // Not from another computer, even a paired one; reading is fine.
    let (status, _) = app.lan_call("PUT", "/api/history/settings", Some(json!({"enabled": false}))).await;
    assert_eq!(status, FORBIDDEN);
    assert!(lock(&app.state.config).history.enabled);
    let (status, _) = app.lan_call("GET", "/api/history/settings", None).await;
    assert_eq!(status, OK);

    for bad in [
        json!({"days": 0}),
        json!({"raw_hours": 169}),
        json!({"max_mb": 8}),
        json!({"readings": ["a b"]}),
        json!({"excluded": [""]}),
        json!({"colour": "red"}),
        json!({"enabled": "yes"}),
        json!({"days": 1e40}),
    ] {
        let (status, v) = app.send("PUT", "/api/history/settings", bad.clone()).await;
        assert!(status == BAD || status.as_u16() == 422, "{bad}: {status} {v}");
    }
    assert_eq!(lock(&app.state.config).history.days, 7, "nothing wrong was kept");
}

#[tokio::test]
async fn events_come_by_time_and_kind_newest_kept() {
    let app = TestApp::new("history-events");
    open(&app);
    let h = &app.state.history;
    h.event(EventKind::Service, "started", "Candela started", None);
    h.event(EventKind::Game, "started", "War Thunder started", Some("War Thunder"));
    h.event(EventKind::Alert, "raised", "Hot CPU: 95 °C", Some("a1"));
    // Still waiting for the history thread: answered all the same.
    let v = app.get("/api/history/events").await;
    let kinds = |v: &Value| -> Vec<String> {
        v["events"].as_array().expect("events").iter().map(|e| e["kind"].as_str().unwrap_or("").to_string()).collect()
    };
    assert_eq!(kinds(&v), ["service", "game", "alert"]);
    assert_eq!(v["more"], false);
    let e = &v["events"][1];
    assert_eq!((e["what"].as_str(), e["text"].as_str(), e["subject"].as_str()), (Some("started"), Some("War Thunder started"), Some("War Thunder")));
    assert!(e["t"].as_i64().is_some_and(|t| (now_ms() - t).abs() < 60_000));

    // Written, then read from the file.
    h.write_now();
    let v = app.get("/api/history/events?kinds=alert,game").await;
    assert_eq!(kinds(&v), ["game", "alert"]);
    let v = app.get("/api/history/events?limit=1").await;
    assert_eq!((kinds(&v), v["more"].as_bool()), (vec!["alert".to_string()], Some(true)));
    let v = app.get("/api/history/events?from=-10d&to=-9d").await;
    assert_eq!(kinds(&v), Vec::<String>::new());

    // A paired computer may read them. `/api/events` only fires events for the
    // effects: GET there is no history.
    let (status, _) = app.lan_call("GET", "/api/history/events", None).await;
    assert_eq!(status, OK);
    let (status, _) = app.send("POST", "/api/events", json!({"name": "my.event"})).await;
    assert_eq!(status, OK);
    let (status, _) = app.call("GET", "/api/events", None, &[]).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
}

#[tokio::test]
async fn the_history_downloads_as_a_csv_file() {
    let app = TestApp::new("history-csv");
    open(&app);
    // Two hours: more steps than one read takes.
    let t0 = minutes_ago(130);
    app.state.history.log_for_test(
        t0..t0 + 7200,
        &[("cpu.temp", "CPU", "°C"), ("sensor:lhm/rear", "=Rear, \"big\"", "RPM")],
        |t, i| if i == 0 { 40.0 + ((t - t0) % 60) as f32 / 4.0 } else { 1200.0 },
    );
    let (from, to) = (t0 * 1000, (t0 + 7199) * 1000);
    let uri = format!("/api/history/export?readings=cpu.temp,sensor:lhm/rear,gpu.temp&from={from}&to={to}");
    let (status, headers, text) = fetch(&app, &uri).await;
    assert_eq!(status, OK, "{text}");
    assert_eq!(headers["content-type"], "text/csv; charset=utf-8");
    let date = &crate::history::iso(to)[..10];
    assert_eq!(headers["content-disposition"].to_str().unwrap(), format!("attachment; filename=\"candela-history-{date}.csv\""));
    let text = text.strip_prefix('\u{feff}').expect("a byte order mark");
    let lines: Vec<&str> = text.split_terminator("\r\n").collect();
    // A label is quoted and never read as a formula.
    assert_eq!(lines[0], "time,CPU (°C),\"'=Rear, \"\"big\"\" (RPM)\",gpu.temp");
    assert_eq!(lines.len(), 1 + 7200, "each second once");
    assert_eq!(lines[1], format!("{},40,1200,", crate::history::iso(from)));
    assert_eq!(lines[2].split(',').nth(1), Some("40.25"));
    for (k, line) in lines[1..].iter().enumerate() {
        let time = line.split(',').next().unwrap();
        assert_eq!(time, crate::history::iso(from + k as i64 * 1000), "row {k}");
    }

    // Minutes: each one's average.
    let (status, _, text) = fetch(&app, &format!("/api/history/export?readings=cpu.temp&from={from}&to={to}&step=60")).await;
    assert_eq!(status, OK);
    let lines: Vec<&str> = text.split_terminator("\r\n").collect();
    assert_eq!(lines.len(), 1 + 120);
    assert_eq!(lines[1].split(',').nth(1), Some("47.38"), "{}", lines[1]);

    // Too many values: the finest steps that fit are chosen, an asked step is refused.
    let many = (0..32).map(|i| format!("r{i}")).collect::<Vec<_>>().join(",");
    let (status, _, text) = fetch(&app, &format!("/api/history/export?readings={many}&from=-24h")).await;
    assert_eq!(status, OK);
    assert_eq!(text.split_terminator("\r\n").count(), 1 + 43_201, "2-second steps");
    let (status, _, _) = fetch(&app, &format!("/api/history/export?readings={many}&from=-24h&step=1")).await;
    assert_eq!(status, BAD);
    let (status, _, _) = fetch(&app, "/api/history/export?readings=cpu.temp&format=xlsx").await;
    assert_eq!(status, BAD);

    // A paired computer may download it.
    let (status, _) = app.lan_call("GET", &format!("/api/history/export?readings=cpu.temp&from={from}&to={to}"), None).await;
    assert_eq!(status, OK);
}

#[tokio::test]
async fn a_game_known_only_by_its_program_is_marked_on_this_pc_alone() {
    let app = TestApp::new("history-private");
    for (name, program) in [("War Thunder", false), ("private.exe", true)] {
        app.state.history.note(crate::history::EventKind::Game, "started", &format!("{name} started"), Some(name), program);
    }
    let subjects = |v: &Value| -> Vec<String> {
        v["events"].as_array().expect("events").iter().map(|e| e["subject"].as_str().unwrap_or("").to_string()).collect()
    };
    let v = app.get("/api/history/events").await;
    assert_eq!(subjects(&v), ["War Thunder", "private.exe"]);
    assert_eq!((v["events"][0]["program"].is_null(), v["events"][1]["program"].as_bool()), (true, Some(true)));
    let (status, v) = app.lan_call("GET", "/api/history/events", None).await;
    assert_eq!((status, subjects(&v)), (OK, vec!["War Thunder".to_string()]), "{v}");
}
