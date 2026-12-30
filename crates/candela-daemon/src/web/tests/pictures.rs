//! Pictures for dashboards over HTTP: uploads kept encoded again, listed, served
//! and deleted, and a screen drawing one.

use super::{FORBIDDEN, NOT_FOUND, OK, TestApp};
use crate::web::router;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use candela_lcd::picture::{self, Format, Limits, Picture};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tower::ServiceExt;

const PICTURES: &str = "/api/lcd/pictures";
const AIO: &str = "/api/lcds/virtual_lcd%3Aaio";

/// Sends `body` as it is from `from` and returns the answer's status, headers and
/// bytes.
async fn send(app: &TestApp, method: &str, uri: &str, body: Vec<u8>, from: [u8; 4]) -> (StatusCode, HeaderMap, Vec<u8>) {
    let mut req = Request::builder().method(method).uri(uri).header("host", "127.0.0.1:7733");
    if from != super::LOOPBACK {
        // Paired, so only the checks for this PC can refuse it.
        req = req
            .header("host", "192.168.1.20:7733")
            .header("authorization", format!("Bearer {}", app.pairing_code()));
    }
    let mut req = req.body(Body::from(body)).unwrap();
    super::peer(&mut req, from);
    let resp = router(Arc::clone(&app.state)).oneshot(req).await.unwrap();
    let (status, headers) = (resp.status(), resp.headers().clone());
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 24).await.unwrap();
    (status, headers, bytes.to_vec())
}

fn json_of(bytes: &[u8]) -> Value {
    serde_json::from_slice(bytes).unwrap_or(Value::Null)
}

/// A two-frame animation: red, then green.
fn red_green_gif() -> Vec<u8> {
    let frame = |c: [u8; 4]| (c.repeat(64 * 64), Duration::from_millis(500));
    let a = Picture::animation(64, 64, vec![frame([255, 0, 0, 255]), frame([0, 255, 0, 255])]).unwrap();
    picture::encode(&a, Format::Gif).unwrap().bytes
}

#[tokio::test]
async fn pictures_are_uploaded_listed_served_and_deleted() {
    let app = TestApp::new("pictures");
    let (status, _, body) = send(&app, "GET", PICTURES, vec![], super::LOOPBACK).await;
    let list = json_of(&body);
    assert_eq!((status, &list["pictures"]), (OK, &json!([])));
    assert_eq!(list["album_art"], "media.art");
    assert_eq!(list["limits"]["max_bytes"], Limits::default().max_bytes);

    let (status, _, body) = send(&app, "POST", &format!("{PICTURES}?name=spin.gif"), red_green_gif(), super::LOOPBACK).await;
    let info = json_of(&body);
    assert_eq!(status, StatusCode::CREATED, "{info}");
    assert_eq!((info["name"].as_str(), info["format"].as_str(), info["frames"].as_u64()), (Some("spin.gif"), Some("gif"), Some(2)));
    assert_eq!((info["width"].as_u64(), info["duration_ms"].as_u64()), (Some(64), Some(1000)));
    let id = info["id"].as_str().unwrap().to_string();

    // Served as Candela keeps it, for good.
    let (status, headers, file) = send(&app, "GET", &format!("{PICTURES}/{id}"), vec![], super::LOOPBACK).await;
    assert_eq!(status, OK);
    assert_eq!(headers["content-type"], "image/gif");
    assert!(headers["cache-control"].to_str().unwrap().contains("immutable"));
    assert_eq!(headers["x-content-type-options"], "nosniff");
    assert!(file.starts_with(b"GIF89a"));

    // The layout check knows which pictures are kept.
    let layout = json!({ "background": { "type": "image", "image": id }, "elements": [
        { "type": "image", "image": "media.art", "rect": [0, 0, 0.2, 0.2] },
        { "type": "image", "image": "0123456789abcdef", "rect": [0.5, 0, 0.2, 0.2] } ] });
    let (status, v) = app.send("POST", "/api/lcd/layout/check", json!({ "layout": layout })).await;
    assert_eq!((status, &v["missing_pictures"]), (OK, &json!(["0123456789abcdef"])), "{v}");
    assert_eq!(v["unreadable_pictures"], json!([]), "{v}");

    // A screen draws it: its preview turns red, then green.
    let layout = json!({ "background": { "type": "image", "image": id, "fit": "cover" }, "elements": [] });
    let (status, v) = app.send("PATCH", AIO, json!({ "mode": "dashboard", "layout": layout, "fps": 10 })).await;
    assert_eq!(status, OK, "{v}");
    let (_, _, body) = send(&app, "GET", PICTURES, vec![], super::LOOPBACK).await;
    assert_eq!(json_of(&body)["pictures"][0]["used_by"], json!(["virtual_lcd:aio"]));
    let mut seen = (false, false);
    let deadline = Instant::now() + Duration::from_secs(30);
    while seen != (true, true) {
        assert!(Instant::now() < deadline, "the preview never showed both frames: {seen:?}");
        let (status, _, jpeg) = send(&app, "GET", &format!("{AIO}/preview"), vec![], super::LOOPBACK).await;
        if status == OK {
            let shown = picture::decode(&jpeg, &Limits::default()).unwrap();
            let c = &shown.frame_rgba(0)[(240 * 480 + 240) * 4..][..3];
            seen.0 |= c[0] > 200 && c[1] < 60;
            seen.1 |= c[1] > 200 && c[0] < 60;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // Only in a layout whose turn comes later: the screen uses it all the same, once.
    let picture = json!({ "background": { "type": "image", "image": id }, "elements": [] });
    let turn = json!({ "every_s": 60, "layouts": [picture, picture] });
    let (status, v) = app.send("PATCH", AIO, json!({ "layout": "square_clock", "turn": turn })).await;
    assert_eq!(status, OK, "{v}");
    let (_, _, body) = send(&app, "GET", PICTURES, vec![], super::LOOPBACK).await;
    assert_eq!(json_of(&body)["pictures"][0]["used_by"], json!(["virtual_lcd:aio"]));
    let (status, v) = app.send("PATCH", AIO, json!({ "layout": picture, "turn": null })).await;
    assert_eq!(status, OK, "{v}");

    // Deleted: gone, and the screen shows nothing in its place.
    let (status, _, body) = send(&app, "DELETE", &format!("{PICTURES}/{id}"), vec![], super::LOOPBACK).await;
    assert_eq!((status, json_of(&body)), (OK, json!({ "deleted": id })));
    let (status, ..) = send(&app, "GET", &format!("{PICTURES}/{id}"), vec![], super::LOOPBACK).await;
    assert_eq!(status, NOT_FOUND);
    let (status, ..) = send(&app, "DELETE", &format!("{PICTURES}/{id}"), vec![], super::LOOPBACK).await;
    assert_eq!(status, NOT_FOUND);
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let (_, _, jpeg) = send(&app, "GET", &format!("{AIO}/preview"), vec![], super::LOOPBACK).await;
        let shown = picture::decode(&jpeg, &Limits::default()).unwrap();
        if shown.frame_rgba(0)[(240 * 480 + 240) * 4..][..3].iter().all(|&v| v < 30) {
            break;
        }
        assert!(Instant::now() < deadline, "the screen still shows the deleted picture");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn the_layout_check_says_when_a_kept_picture_cant_be_read() {
    let app = TestApp::new("pictures-unreadable");
    let (status, _, body) = send(&app, "POST", &format!("{PICTURES}?name=spin.gif"), red_green_gif(), super::LOOPBACK).await;
    assert_eq!(status, StatusCode::CREATED);
    let id = json_of(&body)["id"].as_str().unwrap().to_string();
    std::fs::write(app.dir.join("pictures").join(format!("{id}.gif")), b"GIF89a broken").unwrap();
    let layout = json!({ "background": { "type": "image", "image": id }, "elements": [] });
    let (status, v) = app.send("POST", "/api/lcd/layout/check", json!({ "layout": layout })).await;
    assert_eq!((status, &v["missing_pictures"]), (OK, &json!([])), "{v}");
    let bad = &v["unreadable_pictures"][0];
    assert_eq!((&bad["id"], &bad["name"]), (&json!(id), &json!("spin.gif")), "{v}");
    assert!(bad["why"].as_str().is_some_and(|w| !w.is_empty()), "{v}");
}

#[tokio::test]
async fn bad_uploads_and_other_computers_are_refused() {
    let app = TestApp::new("pictures-refused");
    let (status, _, body) = send(&app, "POST", PICTURES, b"<svg/>".to_vec(), super::LOOPBACK).await;
    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE, "{}", json_of(&body));
    let gif = red_green_gif();
    let (status, ..) = send(&app, "POST", PICTURES, gif[..gif.len() / 2].to_vec(), super::LOOPBACK).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, ..) = send(&app, "POST", PICTURES, vec![0; (16 << 20) + 1], super::LOOPBACK).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    // Only this PC changes pictures; others may look.
    let (status, ..) = send(&app, "POST", PICTURES, gif.clone(), super::LAN).await;
    assert_eq!(status, FORBIDDEN);
    let (status, _, body) = send(&app, "POST", PICTURES, gif, super::LOOPBACK).await;
    let id = json_of(&body)["id"].as_str().unwrap().to_string();
    assert_eq!(status, StatusCode::CREATED);
    let (status, ..) = send(&app, "GET", &format!("{PICTURES}/{id}"), vec![], super::LAN).await;
    assert_eq!(status, OK);
    let (status, ..) = send(&app, "DELETE", &format!("{PICTURES}/{id}"), vec![], super::LAN).await;
    assert_eq!(status, FORBIDDEN);
    for bad in ["nope", "..%2Fconfig.json", "0123456789abcdef"] {
        let (status, ..) = send(&app, "GET", &format!("{PICTURES}/{bad}"), vec![], super::LOOPBACK).await;
        assert_eq!(status, NOT_FOUND, "{bad}");
    }
}
