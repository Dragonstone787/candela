//! The automatic tuning over HTTP, in the demo (a simulated load, the demo GPUs
//! in memory; no card, no worker process): the module gate and this-PC-only rule,
//! the cards and goals with why not, a search started, the card held against
//! other changes while it runs, a stop that leaves the card at stock, and the
//! results.

use super::gpu_test::covered;
use super::{BAD, FORBIDDEN, NOT_FOUND, OK, TestApp};
use crate::state::lock;
use axum::http::StatusCode;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

fn install(app: &TestApp, on: bool) {
    crate::modules::set_installed(&mut lock(&app.state.config), crate::gpu_test::MODULE_ID, on);
}

async fn overview(app: &TestApp) -> Value {
    app.get("/api/gpu-tune").await
}

/// The demo NVIDIA card's core offset now.
async fn core_offset(app: &TestApp) -> f64 {
    let v = app.get("/api/gpu").await;
    let g = v["gpus"].as_array().unwrap().iter().find(|g| g["id"] == "demo:gpu0").unwrap().clone();
    g["core_offset"]["current"].as_f64().unwrap()
}

#[tokio::test]
async fn nothing_answers_until_the_module_is_installed() {
    let app = TestApp::new("gputune-gate");
    for uri in ["/api/gpu-tune", "/api/gpu-tune/results"] {
        let (status, _) = app.call("GET", uri, None, &[]).await;
        assert_eq!(status, NOT_FOUND, "{uri}");
    }
    let (status, _) = app.send("POST", "/api/gpu-tune/start", json!({"card": "demo:gpu0", "goal": "efficient"})).await;
    assert_eq!(status, NOT_FOUND);
    install(&app, true);
    let (status, _) = app.lan_call("GET", "/api/gpu-tune", None).await;
    assert_eq!(status, FORBIDDEN);
    let (status, _) = app.lan_call("POST", "/api/gpu-tune/start", Some(json!({"card": "demo:gpu0", "goal": "efficient"}))).await;
    assert_eq!(status, FORBIDDEN);
}

#[tokio::test]
async fn cards_goals_and_the_game_step_are_listed() {
    let app = TestApp::new("gputune-list");
    install(&app, true);
    let v = overview(&app).await;
    assert_eq!(v["demo"], true);
    assert_eq!(v["rules"].as_array().unwrap().len(), 6);
    assert_eq!(v["game"]["found"], true);
    assert_eq!(v["game"]["starts_game"], false);
    let ends: Vec<&str> = v["end_with"].as_array().unwrap().iter().filter(|e| e["found"] == true).map(|e| e["id"].as_str().unwrap()).collect();
    assert!(ends[0] == "q2rtx" && ends.contains(&"furmark2") && !ends.contains(&"valley"), "{ends:?}");
    let cards = v["cards"].as_array().unwrap();
    let nvidia = cards.iter().find(|c| c["id"] == "demo:gpu0").unwrap();
    assert_eq!(nvidia["supported"], true, "{nvidia}");
    let goals: Vec<(&str, bool)> = nvidia["goals"].as_array().unwrap().iter().map(|g| (g["id"].as_str().unwrap(), g["available"] == true)).collect();
    assert_eq!(goals, [("efficient", true), ("balanced", true), ("faster", true)]);
    assert!(nvidia["goals"][0]["about"].as_str().unwrap().contains("lower voltage"));
    // The search lengths, and each one's time for each goal on this card.
    let lengths: Vec<&str> = v["lengths"].as_array().unwrap().iter().map(|l| l["id"].as_str().unwrap()).collect();
    assert_eq!(lengths, ["quick", "standard", "thorough"]);
    assert_eq!(v["lengths"][1]["default"], true);
    for g in nvidia["goals"].as_array().unwrap() {
        let m: Vec<u64> = g["lengths"].as_array().unwrap().iter().map(|l| l["minutes"].as_u64().unwrap()).collect();
        assert!(m.len() == 3 && m[0] < m[1] && m[1] < m[2], "{g}");
    }
    // The stability test's presets, for the section's Quick and Thorough.
    assert_eq!(nvidia["testable"], true);
    let tests: Vec<&str> = v["tests"].as_array().unwrap().iter().map(|p| p["id"].as_str().unwrap()).collect();
    assert_eq!(tests, ["quick", "thorough"]);
    // The demo's AMD card matches no Vulkan device.
    let amd = cards.iter().find(|c| c["id"] == "demo:gpu1").unwrap();
    assert_eq!(amd["supported"], false);
    assert!(amd["why_not"].is_string(), "{amd}");
    assert_eq!(amd["testable"], false);
    assert!(amd["test_why_not"].is_string(), "{amd}");
    assert_eq!(app.get("/api/gpu-tune/results").await["results"], json!([]));
}

#[tokio::test]
async fn a_search_holds_the_card_and_a_stop_leaves_it_at_stock() {
    let app = TestApp::new("gputune-run");
    install(&app, true);
    for (body, why) in [
        (json!({"card": "demo:gpu0", "goal": "fastest"}), "no goal"),
        (json!({"card": "demo:gpu0", "goal": "faster", "game_minutes": 0}), "game_minutes"),
        (json!({"card": "demo:gpu0", "goal": "faster", "end_with": "furmark2"}), "end_with needs game_minutes"),
        (json!({"card": "demo:gpu0", "goal": "faster", "game_minutes": 5, "end_with": "valley"}), "Unigine Valley isn't installed"),
        (json!({"card": "demo:gpu0", "goal": "faster", "length": "forever"}), "no length forever"),
        (json!({"card": "demo:gpu1", "goal": "faster"}), ""),
        (json!({"card": "demo:gpu0", "goal": "faster", "confirm": "20260101-000000-000"}), ""),
    ] {
        let (status, v) = app.send("POST", "/api/gpu-tune/start", body).await;
        assert!(status == BAD || status == NOT_FOUND, "{status} {v}");
        assert!(v["error"].as_str().unwrap_or_default().contains(why), "{v}");
    }
    let (status, v) = app.send("POST", "/api/gpu-tune/start", json!({"card": "demo:gpu0", "goal": "efficient", "length": "thorough"})).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["live"]["card_id"], "demo:gpu0");
    // One run at a time, test or tuning.
    let (status, _) = app.send("POST", "/api/gpu-test/start", json!({"card": "demo:gpu0", "preset": "quick"})).await;
    assert_eq!(status, StatusCode::CONFLICT);
    // The card is held: the GPU page can't change it meanwhile.
    let (status, v) = app.send("PUT", "/api/gpu/demo%3Agpu0", json!({"core_offset_mhz": 100})).await;
    assert_eq!(status, BAD, "{v}");
    assert!(v["error"].as_str().unwrap().contains("automatic tuning runs on this card"), "{v}");
    // It measures stock first.
    let until = Instant::now() + Duration::from_secs(30);
    loop {
        let l = overview(&app).await["live"].clone();
        if l["tune"]["stage"] == "baseline" && l["state"] == "running" {
            assert_eq!(l["tune"]["goal"], "efficient");
            assert_eq!(l["tune"]["values"], "stock");
            break;
        }
        assert!(Instant::now() < until, "never started: {l}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let (status, v) = app.send("POST", "/api/gpu-tune/stop", json!({})).await;
    assert_eq!(status, OK);
    assert_eq!(v["stopping"], true);
    let until = Instant::now() + Duration::from_secs(30);
    loop {
        let l = overview(&app).await["live"].clone();
        if l["state"] == "done" {
            assert_eq!(l["tune"]["stage"], "done");
            break;
        }
        assert!(Instant::now() < until, "never stopped: {l}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(core_offset(&app).await, 0.0);
    let results = app.get("/api/gpu-tune/results").await;
    let r = &results["results"][0];
    assert_eq!(r["state"], "stopped");
    assert_eq!(r["goal"], "efficient");
    assert_eq!((r["length"].as_str(), r["length_name"].as_str()), (Some("thorough"), Some("Thorough")));
    let id = r["id"].as_str().unwrap().to_string();
    let full = app.get(&format!("/api/gpu-tune/results/{id}")).await;
    assert_eq!(full["stock"]["card"], "demo:gpu0");
    // Free again.
    let (status, _) = app.send("PUT", "/api/gpu/demo%3Agpu0", json!({"core_offset_mhz": 0})).await;
    assert_eq!(status, OK);
    let (status, _) = app.call("DELETE", &format!("/api/gpu-tune/results/{id}"), None, &[]).await;
    assert_eq!(status, OK);
    let (status, _) = app.call("DELETE", "/api/gpu-tune/results/..%2Fconfig", None, &[]).await;
    assert_eq!(status, NOT_FOUND);
}

/// Every field the Performance page's browser test reads from its saved answers
/// (`web/test/fixtures/gpu-tune-demo.json`) is still in what the service
/// answers: the overview with a result found (a search with the tests' fast
/// load), a search going on in the demo, and a proposal after a crash.
#[tokio::test]
async fn the_page_fixture_matches_the_service() {
    use crate::gpu_tune::tests::{Fast, tune};
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../web/test/fixtures/gpu-tune-demo.json")).unwrap();
    let fixture: Value = serde_json::from_str(&text).unwrap();
    let app = TestApp::new("gputune-fixture");
    install(&app, true);
    let state = std::sync::Arc::clone(&app.state);
    let rec = tokio::task::spawn_blocking(move || tune(&state, candela_gpu::guard::Goal::Efficient, Fast::new())).await.unwrap();
    assert_eq!(rec.state, crate::gpu_tune::TuneState::Found);
    covered(&fixture["found"], &overview(&app).await, "found");
    let (status, v) = app.send("POST", "/api/gpu-tune/start", json!({"card": "demo:gpu0", "goal": "faster"})).await;
    assert_eq!(status, OK, "{v}");
    let until = Instant::now() + Duration::from_secs(30);
    loop {
        let l = overview(&app).await;
        if l["live"]["tune"]["stage"] == "baseline" && l["live"]["coverage"].as_array().is_some_and(|c| !c.is_empty()) {
            covered(&fixture["running"], &l, "running");
            break;
        }
        assert!(Instant::now() < until, "never started: {l}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    app.send("POST", "/api/gpu-tune/stop", json!({})).await;
    // A proposal as the service sends it.
    let p = crate::gpu_tune::learn::Proposal {
        record_id: rec.id.clone(),
        crash_id: "crash".into(),
        at_ms: 1,
        setting: candela_gpu::Setting::CoreOffset,
        from: 90.0,
        to: 60.0,
        values: Default::default(),
        apply: rec.apply(),
        text: String::new(),
    };
    covered(&fixture["proposal"], &serde_json::to_value(&p).unwrap(), "proposal");
}
