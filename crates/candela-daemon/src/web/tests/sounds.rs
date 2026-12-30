//! Sounds over HTTP: kept, listed with what has them, tried and deleted; the rules
//! and layers that name one.

use super::{BAD, FORBIDDEN, NOT_FOUND, OK, TestApp};
use crate::state::lock;
use crate::web::router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::{Value, json};
use std::sync::Arc;
use tower::ServiceExt;

const SOUNDS: &str = "/api/sounds";

/// A WAV file as the page makes one: `frames` of a tone at 8 kHz.
pub(super) fn wav(frames: usize) -> Vec<u8> {
    let data = (frames * 2) as u32;
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    for v in [16u32, 1 | 1 << 16, 8_000, 16_000, 2 | 16 << 16] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    out.extend((0..frames).flat_map(|i| (((i as f32 * 0.4).sin() * 9_000.0) as i16).to_le_bytes()));
    out
}

/// Sends `body` as it is, from this PC.
async fn upload(app: &TestApp, name: &str, body: Vec<u8>) -> (StatusCode, Value) {
    let uri = format!("{SOUNDS}?name={name}");
    let mut req = Request::post(uri).header("host", "127.0.0.1:7733").body(Body::from(body)).unwrap();
    super::peer(&mut req, super::LOOPBACK);
    let resp = router(Arc::clone(&app.state)).oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

#[tokio::test]
async fn sounds_are_kept_listed_tried_and_deleted() {
    let app = TestApp::new("sounds");
    let v = app.get(SOUNDS).await;
    assert_eq!((&v["supported"], &v["own"], &v["stored"]), (&json!(true), &json!([]), &json!(0)));
    assert_eq!(v["limits"], json!({ "max_sounds": 50, "max_stored": 25165824, "max_bytes": 3145728, "max_seconds": 15 }));
    let ids: Vec<&str> = v["built_in"].as_array().unwrap().iter().map(|b| b["id"].as_str().unwrap()).collect();
    assert_eq!(
        ids,
        [
            "ariel", "carme", "cascade", "chime", "elara", "europa", "iapetus", "io", "rhea", "salacia", "tethys",
            "ambient", "simple-1", "simple-2", "decorative-1", "decorative-2", "strong", "alert", "strong-alert", "urgent"
        ]
    );
    let first = &v["built_in"][0];
    assert_eq!((&first["id"], &first["name"]), (&json!("ariel"), &json!("Ariel")));
    assert!((first["seconds"].as_f64().unwrap() - 1.54).abs() < 0.01, "{first}");

    let (status, bell) = upload(&app, "Door%20bell.mp3", wav(4_000)).await;
    assert_eq!(status, StatusCode::CREATED, "{bell}");
    assert_eq!((&bell["name"], &bell["seconds"], &bell["used_by"]), (&json!("Door bell"), &json!(0.5), &json!([])));
    let id = bell["id"].as_str().unwrap().to_string();
    // Not where the settings are read from, but beside them.
    assert!(app.dir.join("sounds").join(format!("{id}.wav")).is_file());

    // An alert and a layer have it.
    let rule = json!({ "name": "Hot", "when": "above", "signal": "cpu.temp", "limit": 90, "sound": id, "sound_volume": 55 });
    let (status, v) = app.send("POST", "/api/alerts", rule.clone()).await;
    assert_eq!((status, &v["alert"]["sound"], &v["alert"]["sound_volume"]), (OK, &json!(id), &json!(55)), "{v}");
    let mut layers = app.get("/api/osd").await["settings"]["layers"].clone();
    let layer = layers.as_array_mut().unwrap().iter_mut().find(|l| l["kind"] == "notifications").unwrap();
    assert_eq!((&layer["sound"], &layer["sound_volume"]), (&json!("none"), &json!(80)));
    layer["sound"] = json!(id);
    let (status, v) = app.send("PUT", "/api/osd", json!({ "layers": layers })).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(app.get(SOUNDS).await["own"][0]["used_by"], json!(["Hot", "Notifications"]));

    // Tried: the answer comes when it is over.
    for sound in ["io", id.as_str(), "windows"] {
        let (status, v) = app.send("POST", "/api/sounds/play", json!({ "sound": sound, "volume": 30 })).await;
        assert_eq!((status, &v["finished"]), (OK, &json!(true)), "{v}");
    }
    // Stopped: a long one, asked until it stops, as on a busy PC it may begin late.
    let (_, long) = upload(&app, "long", wav(8_000 * 14)).await;
    let playing = app.send("POST", "/api/sounds/play", json!({ "sound": long["id"] }));
    tokio::pin!(playing);
    let (status, v) = loop {
        tokio::select! {
            answer = &mut playing => break answer,
            () = tokio::time::sleep(std::time::Duration::from_millis(20)) => {
                assert_eq!(app.call("POST", "/api/sounds/stop", None, &[]).await.0, OK);
            }
        }
    };
    assert_eq!((status, &v["finished"]), (OK, &json!(false)), "{v}");
    for sound in ["none", "bagpipe", "0123456789abcdef", "../config"] {
        let (status, _) = app.send("POST", "/api/sounds/play", json!({ "sound": sound })).await;
        assert_eq!(status, NOT_FOUND, "{sound}");
    }

    // Deleted: what had it goes back to what it had before there was a choice.
    let (status, v) = app.call("DELETE", &format!("{SOUNDS}/{id}"), None, &[]).await;
    assert_eq!((status, &v["changed"]), (OK, &json!(["Hot", "Notifications"])), "{v}");
    {
        let cfg = lock(&app.state.config);
        assert_eq!(cfg.alerts.last().unwrap().sound, "windows");
        assert!(cfg.osd.layers.iter().all(|l| l.sound == "none"));
    }
    let (status, _) = app.call("DELETE", &format!("{SOUNDS}/{id}"), None, &[]).await;
    assert_eq!(status, NOT_FOUND);
    // Candela's own can't be.
    let (status, _) = app.call("DELETE", &format!("{SOUNDS}/ariel"), None, &[]).await;
    assert_eq!(status, NOT_FOUND);
}

#[tokio::test]
async fn what_cant_be_heard_is_refused() {
    let app = TestApp::new("sounds-refused");
    for (body, why) in [
        (b"ID3".to_vec(), "this isn't a WAV file"),
        (wav(4_000)[..1_000].to_vec(), "the file is cut short"),
        (wav(8_000 * 16), "it is longer than 15 seconds"),
    ] {
        let (status, v) = upload(&app, "x", body).await;
        assert_eq!((status, &v["error"]), (BAD, &json!(why)));
    }
    let (status, _) = upload(&app, "x", vec![0; (3 << 20) + 1]).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    // Rules and layers can't name what isn't there, or a volume there isn't.
    let rule = |sound: &str, volume: u8| json!({ "name": "Hot", "when": "critical", "sound": sound, "sound_volume": volume });
    for (sound, volume) in [("bagpipe", 80), ("0123456789abcdef", 80), ("", 80), ("io", 0), ("io", 101)] {
        let (status, v) = app.send("POST", "/api/alerts", rule(sound, volume)).await;
        assert_eq!(status, BAD, "{sound} {volume}: {v}");
    }
    let layers = |sound: &str| json!({ "layers": [{ "id": "n", "name": "N", "kind": "notifications", "sound": sound }] });
    for (sound, status) in [("bagpipe", BAD), ("windows", OK)] {
        let (got, v) = app.send("PUT", "/api/osd", layers(sound)).await;
        assert_eq!(got, status, "{sound}: {v}");
    }
    // One whose file is gone doesn't keep the rest of a rule or of the display from
    // being changed.
    {
        let mut cfg = lock(&app.state.config);
        cfg.alerts[0].sound = "0123456789abcdef".into();
        cfg.osd.layers[0].sound = "0123456789abcdef".into();
    }
    let mut first = serde_json::to_value(&lock(&app.state.config).alerts[0]).unwrap();
    first["enabled"] = json!(false);
    let (status, v) = app.send("PUT", "/api/alerts/a1", first).await;
    assert_eq!(status, OK, "{v}");
    let (status, v) = app.send("PUT", "/api/osd", json!({ "layers": app.get("/api/osd").await["settings"]["layers"] })).await;
    assert_eq!(status, OK, "{v}");
}

/// A paired computer sees the list; sounds are kept, heard and deleted here only.
#[tokio::test]
async fn other_computers_only_see_them() {
    let app = TestApp::new("sounds-lan");
    let (status, v) = app.lan_call("GET", SOUNDS, None).await;
    assert_eq!((status, v["built_in"].as_array().map(Vec::len)), (OK, Some(20)));
    let (status, _) = app.lan_call("POST", "/api/sounds/play", Some(json!({ "sound": "io" }))).await;
    assert_eq!(status, FORBIDDEN);
}
