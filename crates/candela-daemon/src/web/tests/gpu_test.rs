//! The GPU stability test over HTTP, in the demo (a simulated load; no card, no
//! worker process): the module gate and this-PC-only rule, the cards and why one
//! can't be tested, a run started, watched and stopped, the results with their
//! coverage, and the crash records.

use super::{BAD, FORBIDDEN, NOT_FOUND, OK, TestApp};
use crate::state::lock;
use axum::http::StatusCode;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

fn install(app: &TestApp, on: bool) {
    crate::modules::set_installed(&mut lock(&app.state.config), crate::gpu_test::MODULE_ID, on);
}

async fn live(app: &TestApp) -> Value {
    app.get("/api/gpu-test/live").await["live"].clone()
}

#[tokio::test]
async fn nothing_answers_until_the_module_is_installed() {
    let app = TestApp::new("gputest-gate");
    let v = app.get("/api/gpu-test").await;
    assert_eq!(v["installed"], false);
    assert_eq!(v["cards"], json!([]));
    assert_eq!(v["watcher"]["on"], false);
    for uri in ["/api/gpu-test/runs", "/api/gpu-test/crashes", "/api/gpu-test/live"] {
        let (status, _) = app.call("GET", uri, None, &[]).await;
        assert_eq!(status, NOT_FOUND, "{uri}");
    }
    let (status, _) = app.send("POST", "/api/gpu-test/start", json!({"card": "demo:gpu0", "preset": "quick"})).await;
    assert_eq!(status, NOT_FOUND);
    install(&app, true);
    // Another computer gets nothing, even paired.
    for uri in ["/api/gpu-test", "/api/gpu-test/runs"] {
        let (status, _) = app.lan_call("GET", uri, None).await;
        assert_eq!(status, FORBIDDEN, "{uri}");
    }
    let (status, _) = app.lan_call("POST", "/api/gpu-test/start", Some(json!({"card": "demo:gpu0", "preset": "quick"}))).await;
    assert_eq!(status, FORBIDDEN);
}

#[tokio::test]
async fn the_demo_lists_cards_runs_and_crashes() {
    let app = TestApp::new("gputest-lists");
    install(&app, true);
    let v = app.get("/api/gpu-test").await;
    assert_eq!(v["installed"], true);
    assert_eq!(v["demo"], true);
    assert!(v["writes_nothing"].as_str().unwrap().contains("changes nothing on the card"));
    let cards = v["cards"].as_array().unwrap();
    let nvidia = cards.iter().find(|c| c["id"] == "demo:gpu0").unwrap();
    assert_eq!(nvidia["testable"], true);
    assert_eq!(nvidia["matched"], "by its UUID");
    assert_eq!(nvidia["voltage"], true);
    let amd = cards.iter().find(|c| c["id"] == "demo:gpu1").unwrap();
    assert_eq!(amd["testable"], false);
    assert!(amd["why_not"].as_str().unwrap().contains("no Vulkan device matches"));
    let presets = v["presets"].as_array().unwrap();
    assert_eq!(presets[0]["id"], "quick");
    assert!((280..=320).contains(&presets[0]["seconds"].as_u64().unwrap()));
    assert_eq!(presets[1]["id"], "thorough");
    let steps = v["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 20);
    // The rendered and traced steps are listed with their load.
    let step = |id: &str| steps.iter().find(|s| s["kind"] == id).unwrap().clone();
    assert_eq!((step("scene_60")["work"].clone(), step("ray_trace")["work"].clone()), (json!("scene"), json!("rays")));
    assert_eq!(step("heavy")["work"], "compute");
    assert!(v["watcher"]["sources"].as_array().unwrap().iter().any(|s| s["reading"] == false && s["problem"].is_string()));

    let runs = app.get("/api/gpu-test/runs").await;
    let first = &runs["runs"][0];
    assert_eq!(first["state"], "pass");
    assert_eq!(first["voltage"], true);
    let id = first["id"].as_str().unwrap();
    let run = app.get(&format!("/api/gpu-test/runs/{id}")).await;
    let cells = run["coverage"].as_array().unwrap();
    assert!(cells.len() > 5);
    assert!(cells.iter().all(|c| c["clock_mhz"].is_number() && c["seconds"].is_number()));
    assert_eq!(run["steps"].as_array().unwrap().len(), 11);

    let crashes = app.get("/api/gpu-test/crashes").await;
    let c = &crashes["crashes"][0];
    assert!(c["summary"].as_str().unwrap().contains("while War Thunder ran"));
    assert_eq!(c["readings"].as_array().unwrap().len(), 12);
    let cid = c["id"].as_str().unwrap().to_string();
    let (status, _) = app.call("DELETE", &format!("/api/gpu-test/crashes/{cid}"), None, &[]).await;
    assert_eq!(status, OK);
    assert_eq!(app.get("/api/gpu-test/crashes").await["crashes"], json!([]));
    let (status, _) = app.call("DELETE", "/api/gpu-test/crashes/..%2Fconfig", None, &[]).await;
    assert_eq!(status, NOT_FOUND);
}

#[tokio::test]
async fn a_run_starts_shows_its_progress_and_stops() {
    let app = TestApp::new("gputest-run");
    install(&app, true);
    // What can't run is refused with a reason.
    for (body, why) in [
        (json!({"card": "demo:gpu0"}), "give a preset or a step"),
        (json!({"card": "demo:gpu0", "step": "nothing"}), "no step"),
        (json!({"card": "demo:gpu0", "step": "frames_60", "seconds": 2}), "runs 5 to 900 seconds"),
        (json!({"card": "demo:gpu1", "preset": "quick"}), "no Vulkan device matches"),
    ] {
        let (status, v) = app.send("POST", "/api/gpu-test/start", body).await;
        assert_eq!(status, BAD, "{v}");
        assert!(v["error"].as_str().unwrap_or_default().contains(why), "{v}");
    }
    let (status, v) = app.send("POST", "/api/gpu-test/start", json!({"card": "demo:gpu0", "step": "frames_144", "seconds": 60})).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["live"]["card_id"], "demo:gpu0");
    let id = v["live"]["run_id"].as_str().unwrap().to_string();
    // One at a time.
    let (status, _) = app.send("POST", "/api/gpu-test/start", json!({"card": "demo:gpu0", "preset": "quick"})).await;
    assert_eq!(status, StatusCode::CONFLICT);
    // It runs: ticks with the load's trace and readings come in.
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        let l = live(&app).await;
        if l["state"] == "running" && l["busy"].as_array().is_some_and(|b| b.len() >= 3) && l["trace"].as_array().is_some_and(|t| !t.is_empty()) {
            assert_eq!(l["steps"][0]["state"], "running");
            assert!(l["reading"]["clock_mhz"].is_number());
            break;
        }
        assert!(Instant::now() < until, "never ran: {l}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let (status, v) = app.send("POST", "/api/gpu-test/stop", json!({})).await;
    assert_eq!(status, OK);
    assert_eq!(v["stopping"], true);
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        let l = live(&app).await;
        if l["state"] == "done" {
            assert_eq!(l["steps"][0]["state"], "no_verdict");
            break;
        }
        assert!(Instant::now() < until, "never stopped: {l}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let runs = app.get("/api/gpu-test/runs").await;
    let newest = &runs["runs"][0];
    assert_eq!(newest["id"], id.as_str());
    assert_eq!(newest["state"], "no_verdict");
    assert_eq!(newest["step"], "Game at 144 fps");
    let run = app.get(&format!("/api/gpu-test/runs/{id}")).await;
    assert!(!run["coverage"].as_array().unwrap().is_empty(), "the stopped step's readings count as coverage");
    let (status, _) = app.call("DELETE", &format!("/api/gpu-test/runs/{id}"), None, &[]).await;
    assert_eq!(status, OK);
    // Removing the module stops everything; its routes answer no more.
    install(&app, false);
    crate::gpu_test::sync(&app.state);
    let (status, _) = app.call("GET", "/api/gpu-test/runs", None, &[]).await;
    assert_eq!(status, NOT_FOUND);
}

/// Whether every field of a saved answer (`fixture`) is in the service's
/// (`actual`) under the same name and of the same kind (the first item of a list
/// for all of it; null on either side for a missing reading).
pub(super) fn covered(fixture: &Value, actual: &Value, path: &str) {
    match (fixture, actual) {
        (Value::Object(f), Value::Object(a)) => {
            for (key, value) in f {
                let Some(other) = a.get(key) else { panic!("{path}.{key} is in the fixture but not in the service's answer") };
                covered(value, other, &format!("{path}.{key}"));
            }
        }
        (Value::Array(f), Value::Array(a)) => {
            if let (Some(f), Some(a)) = (f.first(), a.first()) {
                covered(f, a, &format!("{path}[0]"));
            }
        }
        // Missing readings are null on one side or the other.
        (Value::Null, _) | (_, Value::Null) => {}
        (Value::Number(_), Value::Number(_)) | (Value::String(_), Value::String(_)) | (Value::Bool(_), Value::Bool(_)) => {}
        _ => panic!("{path} is {fixture} in the fixture but {actual} in the service's answer"),
    }
}

/// Every field the website's browser test reads from its saved answers
/// (`web/test/fixtures/gpu-test-demo.json`) is still in what the service answers,
/// under the same name and of the same kind, so a rename here fails here and not
/// only in the browser.
#[tokio::test]
async fn the_page_fixture_matches_the_service() {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../web/test/fixtures/gpu-test-demo.json")).unwrap();
    let fixture: Value = serde_json::from_str(&text).unwrap();
    let app = TestApp::new("gputest-fixture");
    install(&app, true);
    covered(&fixture["status"], &app.get("/api/gpu-test").await, "status");
    let runs = app.get("/api/gpu-test/runs").await;
    covered(&fixture["runs"], &runs, "runs");
    let id = runs["runs"][0]["id"].as_str().unwrap().to_string();
    covered(&fixture["run"], &app.get(&format!("/api/gpu-test/runs/{id}")).await, "run");
    covered(&fixture["crashes"], &app.get("/api/gpu-test/crashes").await, "crashes");
    let (status, v) = app.send("POST", "/api/gpu-test/start", json!({"card": "demo:gpu0", "preset": "quick"})).await;
    assert_eq!(status, OK, "{v}");
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        let l = app.get("/api/gpu-test/live").await;
        if l["live"]["trace"].as_array().is_some_and(|t| t.len() >= 2) && l["live"]["coverage"].as_array().is_some_and(|c| !c.is_empty()) {
            covered(&fixture["running"], &l, "running");
            break;
        }
        assert!(Instant::now() < until, "never ran: {l}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    app.send("POST", "/api/gpu-test/stop", json!({})).await;
}
