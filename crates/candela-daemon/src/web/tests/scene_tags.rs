//! Two pages at the same effects: a save made for a state that is gone is refused,
//! and one without a tag goes through as before (`web::scene_tags`).

use super::*;

const GONE: StatusCode = StatusCode::PRECONDITION_FAILED;
const KEYBOARD: &str = "/api/devices/virtual:keyboard/scene";

fn solid(color: &str) -> Value {
    json!({ "layers": [ { "name": "Plain", "effect": { "type": "solid", "color": color } } ] })
}

/// One request: its status, its tag and its answer.
async fn ask(app: &TestApp, method: &str, uri: &str, tag: Option<&str>, body: Option<Value>) -> (StatusCode, String, Value) {
    let mut req = Request::builder().method(method).uri(uri).header("host", "127.0.0.1:7733");
    if let Some(tag) = tag {
        req = req.header("if-match", tag);
    }
    if body.is_some() {
        req = req.header("content-type", "application/json");
    }
    let mut req = req.body(Body::from(body.map(|b| b.to_string()).unwrap_or_default())).unwrap();
    peer(&mut req, LOOPBACK);
    let resp = router(Arc::clone(&app.state)).oneshot(req).await.unwrap();
    let status = resp.status();
    let tag = resp.headers().get("etag").map_or("", |t| t.to_str().unwrap()).to_string();
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 22).await.unwrap();
    (status, tag, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

#[tokio::test]
async fn a_page_cant_overwrite_effects_changed_somewhere_else() {
    let app = TestApp::new("scene-tags");
    let (_, first, _) = ask(&app, "GET", "/api/scene", None, None).await;
    assert!(first.starts_with('"'), "{first}");

    // The phone saves, and its next save goes on from there.
    let (status, second, _) = ask(&app, "PUT", "/api/scene", Some(&first), Some(solid("#ff0000"))).await;
    assert_eq!(status, OK);
    assert_ne!(first, second);
    assert_eq!(ask(&app, "GET", "/api/scene", None, None).await.1, second, "the answer has the tag of what was saved");
    let (status, third, _) = ask(&app, "PUT", "/api/scene", Some(&second), Some(solid("#00ff00"))).await;
    assert_eq!(status, OK);

    // The app still has the first state.
    let (status, _, v) = ask(&app, "PUT", "/api/scene", Some(&first), Some(solid("#0000ff"))).await;
    assert_eq!(status, GONE, "{v}");
    let (_, now, v) = ask(&app, "GET", "/api/scene", None, None).await;
    assert_eq!(now, third);
    assert_eq!(v["layers"][0]["effect"]["color"], "#00ff00", "nothing changed");

    // Its tag as another computer got it, several tags, any state, and no tag at all.
    let weak = format!("W/{third}");
    let several = format!("{first}, {third}");
    for tag in [Some(weak.as_str()), Some(several.as_str()), Some("*"), None] {
        let (status, _, v) = ask(&app, "PUT", "/api/scene", tag, Some(solid("#00ff00"))).await;
        assert_eq!(status, OK, "{tag:?}: {v}");
    }
}

#[tokio::test]
async fn each_part_of_the_scene_has_a_tag_of_its_own() {
    let app = TestApp::new("scene-tags-parts");
    let (_, linked, _) = ask(&app, "GET", "/api/scene", None, None).await;
    for uri in [KEYBOARD, "/api/groups/memory/scene"] {
        let (_, none, v) = ask(&app, "GET", uri, None, None).await;
        assert_eq!(v["linked"], true);
        let (status, own, _) = ask(&app, "PUT", uri, Some(&none), Some(solid("#ff0000"))).await;
        assert_eq!(status, OK, "{uri}");
        assert_eq!(ask(&app, "GET", uri, None, None).await.1, own, "{uri}");
        assert_eq!(ask(&app, "PUT", uri, Some(&none), Some(solid("#0000ff"))).await.0, GONE, "{uri}");
        assert_eq!(ask(&app, "DELETE", uri, Some(&none), None).await.0, GONE, "{uri}");
        assert_eq!(ask(&app, "GET", uri, None, None).await.1, own, "{uri}: nothing changed");
        assert_eq!(ask(&app, "GET", "/api/scene", None, None).await.1, linked, "not the linked effects'");
        let (status, gone, _) = ask(&app, "DELETE", uri, Some(&own), None).await;
        assert_eq!((status, gone), (OK, none), "{uri}: linked again");
    }
}

#[tokio::test]
async fn the_status_tells_when_the_scene_was_set() {
    let app = TestApp::new("scene-gen");
    let count = async || app.get("/api/status").await["scene_gen"].as_u64().unwrap();
    let before = count().await;
    app.send("PUT", KEYBOARD, solid("#ff0000")).await;
    let after = count().await;
    assert!(after > before);
    app.get("/api/scene").await;
    ask(&app, "PUT", "/api/scene", Some("\"another\""), Some(solid("#ff0000"))).await;
    assert_eq!(count().await, after, "neither reading nor a refused save counts");
}
