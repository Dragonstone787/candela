//! The graphics card benchmark over HTTP, in the demo (nothing is computed, no
//! program is started): the module gate and this-PC-only rule, the page's data,
//! a run that takes the tests' slot, and the results' names.

use super::{BAD, FORBIDDEN, NOT_FOUND, OK, TestApp};
use crate::state::lock;
use axum::http::StatusCode;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const URI: &str = "/api/gpu-bench";

fn app(name: &str) -> TestApp {
    let app = TestApp::new(name);
    crate::modules::set_installed(&mut lock(&app.state.config), crate::gpu_test::MODULE_ID, true);
    app
}

#[tokio::test]
async fn it_answers_this_pc_and_only_with_the_module() {
    let app = app("gpubench-gate");
    let start = json!({"card": "demo:gpu0"});
    for (method, uri, body) in [("GET", URI, None), ("POST", "/api/gpu-bench/start", Some(start.clone())), ("POST", "/api/gpu-bench/stop", Some(json!({})))] {
        assert_eq!(app.lan_call(method, uri, body).await.0, FORBIDDEN, "{uri}");
    }
    crate::modules::set_installed(&mut lock(&app.state.config), crate::gpu_test::MODULE_ID, false);
    assert_eq!(app.call("GET", URI, None, &[]).await.0, NOT_FOUND);
    assert_eq!(app.send("POST", "/api/gpu-bench/start", start).await.0, NOT_FOUND);
}

#[tokio::test]
async fn the_page_gets_cards_programs_and_results() {
    let app = app("gpubench-lists");
    let v = app.get(URI).await;
    assert_eq!(v["running"], Value::Null);
    assert_eq!(v["seconds"], 96);
    let card = |id: &str| v["cards"].as_array().unwrap().iter().find(|c| c["id"] == id).unwrap().clone();
    assert_eq!((card("demo:gpu0")["can"].clone(), card("demo:gpu0")["why"].clone()), (json!(true), Value::Null));
    assert_eq!(card("demo:gpu1")["can"], false);
    assert!(card("demo:gpu1")["why"].as_str().unwrap().contains("no Vulkan device matches"));
    let program = |id: &str| v["programs"].as_array().unwrap().iter().find(|p| p["id"] == id).unwrap().clone();
    assert_eq!(
        program("furmark2"),
        json!({"id": "furmark2", "name": "FurMark 2", "found": true, "mode": "itself", "website": "https://www.geeks3d.com/furmark/", "picture": null})
    );
    assert_eq!((program("superposition")["mode"].clone(), program("valley")["found"].clone()), (json!("you"), json!(false)));
    let results = v["results"].as_array().unwrap();
    assert!(results.is_sorted_by_key(|r| -r["at"].as_i64().unwrap()));
    let first = &results[0];
    for key in [
        "id", "at", "card", "card_name", "kind", "program", "version", "driver", "name", "values", "state", "why", "score", "parts", "fps", "low_1", "seconds",
        "power_w", "score_per_w", "clock_mhz", "volt_mv", "temp_c", "hotspot_c", "vram_c", "pin_a", "limited", "energy_wh",
    ] {
        assert!(first.get(key).is_some(), "{key}");
    }
    assert_eq!((first["kind"].clone(), first["values"]["kind"].clone(), first["parts"][0]["unit"].clone()), (json!("candela"), json!("tuning"), json!("fps")));
    let states: Vec<&str> = results.iter().map(|r| r["state"].as_str().unwrap()).collect();
    assert!(states.contains(&"done") && states.contains(&"stopped") && states.contains(&"failed"));
}

#[tokio::test]
async fn one_run_at_a_time_with_the_tests_and_the_tuning() {
    let app = app("gpubench-run");
    for (body, status, why) in [
        (json!({"card": "demo:gpu1"}), BAD, "no Vulkan device matches"),
        (json!({"card": "nope"}), NOT_FOUND, "no card"),
        (json!({"card": "demo:gpu0", "program": "doom"}), NOT_FOUND, "no benchmark"),
        (json!({"card": "demo:gpu0", "program": "valley"}), BAD, "isn't installed"),
    ] {
        let (got, v) = app.send("POST", "/api/gpu-bench/start", body).await;
        assert_eq!(got, status, "{v}");
        assert!(v["error"].as_str().unwrap().contains(why), "{v}");
    }
    let before = app.get(URI).await["results"].as_array().unwrap().len();
    let (status, v) = app.send("POST", "/api/gpu-bench/start", json!({"card": "demo:gpu0"})).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!((v["running"]["kind"].clone(), v["running"]["state"].clone(), v["running"]["program"].clone()), (json!("candela"), json!("starting"), Value::Null));
    for (uri, body) in [
        ("/api/gpu-bench/start", json!({"card": "demo:gpu0", "program": "furmark2"})),
        ("/api/gpu-test/start", json!({"card": "demo:gpu0", "preset": "quick"})),
        ("/api/gpu-tune/start", json!({"card": "demo:gpu0", "goal": "efficient"})),
    ] {
        let (status, v) = app.send("POST", uri, body).await;
        assert_eq!(status, StatusCode::CONFLICT, "{uri}: {v}");
    }
    // It has a view of its own; the test's page shows no test.
    assert_eq!(app.get("/api/gpu-test/live").await["live"], Value::Null);
    let until = Instant::now() + Duration::from_secs(30);
    loop {
        let r = app.get(URI).await["running"].clone();
        if r["state"] == "warming" && r["live"]["power_w"].is_number() && r["live"]["fps"].is_number() {
            assert!(r["total_s"].as_f64().unwrap() > 0.0, "{r}");
            break;
        }
        assert!(Instant::now() < until, "never ran: {r}");
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    let (status, v) = app.send("POST", "/api/gpu-bench/stop", json!({})).await;
    assert_eq!((status, v["stopping"].clone()), (OK, json!(true)));
    while app.get(URI).await["running"] != Value::Null {
        assert!(Instant::now() < until, "never stopped");
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    assert_eq!(app.get(URI).await["results"].as_array().unwrap().len(), before, "stopped in its warm-up: nothing to keep");
    assert_eq!(app.send("POST", "/api/gpu-bench/stop", json!({})).await.1["stopping"], false);
}

#[tokio::test]
async fn a_result_gets_a_name_and_goes() {
    let app = app("gpubench-names");
    let id = app.get(URI).await["results"][0]["id"].as_str().unwrap().to_string();
    let uri = format!("{URI}/results/{id}");
    let (status, v) = app.send("PUT", &uri, json!({"name": "  Undervolt 2 "})).await;
    assert_eq!((status, v["result"]["name"].clone()), (OK, json!("Undervolt 2")));
    assert_eq!(app.get(URI).await["results"][0]["name"], "Undervolt 2");
    assert_eq!(app.send("PUT", &uri, json!({"name": "x".repeat(61)})).await.0, BAD);
    assert_eq!(app.send("PUT", &uri, json!({"name": "two\nlines"})).await.0, BAD);
    assert_eq!(app.send("DELETE", &uri, json!({})).await.0, OK);
    assert_eq!(app.send("DELETE", &uri, json!({})).await.0, NOT_FOUND);
    assert_eq!(app.send("PUT", &uri, json!({"name": "gone"})).await.0, NOT_FOUND);
}
