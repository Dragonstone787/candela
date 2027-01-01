//! LCD screens over HTTP, with the demo's virtual screens (and a fake one whose
//! start is held, to show the API never waits for it).

use super::{BAD, FORBIDDEN, NOT_FOUND, OK, TestApp};
use crate::config::LcdSettings;
use crate::lcd::testing::{Call, FakeLcd};
use crate::state::lock;
use crate::web::router;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use base64::Engine;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tower::ServiceExt;

const AIO: &str = "/api/lcds/virtual_lcd%3Aaio";
const PANEL: &str = "/api/lcds/virtual_lcd%3Amotherboard";

/// A request whose answer is not JSON (previews).
async fn fetch(app: &TestApp, uri: &str, headers: &[(&str, &str)]) -> (StatusCode, HeaderMap, Vec<u8>) {
    let mut req = Request::builder().uri(uri).header("host", "127.0.0.1:7733");
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let mut req = req.body(Body::empty()).unwrap();
    super::peer(&mut req, super::LOOPBACK);
    let resp = router(Arc::clone(&app.state)).oneshot(req).await.unwrap();
    let (status, headers) = (resp.status(), resp.headers().clone());
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 24).await.unwrap();
    (status, headers, bytes.to_vec())
}

/// Polls `GET uri` until `ok` holds (3 s at most) and returns the last answer.
async fn wait_for(app: &TestApp, uri: &str, what: &str, ok: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let v = app.get(uri).await;
        if ok(&v) {
            return v;
        }
        assert!(Instant::now() < deadline, "{uri}: never {what}: {v}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn running(v: &Value) -> bool {
    v["status"]["state"] == "running"
}

#[tokio::test]
async fn lcds_are_listed_with_capabilities_settings_and_status() {
    let app = TestApp::new("lcd-list");
    let all = app.get("/api/lcds").await;
    let ids: Vec<&str> = all.as_array().unwrap().iter().map(|l| l["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["virtual_lcd:aio", "virtual_lcd:motherboard"]);

    let aio = wait_for(&app, AIO, "running with a preview", |v| running(v) && v["status"]["preview"] == true).await;
    assert_eq!(aio["modes"], json!(["dashboard", "idle", "off"]));
    assert_eq!(aio["info"]["shape"], "rectangle", "square, like the Galahad II LCD");
    assert_eq!(aio["suits"], "square");
    assert_eq!(aio["source"], "virtual");
    assert_eq!(aio["capabilities"]["live"]["max_fps"], 30.0);
    let s = &aio["settings"];
    assert_eq!((s["mode"].as_str(), s["layout"].as_str(), s["fps"].as_f64()), (Some("dashboard"), Some("square_gauges"), Some(10.0)));
    assert!(s["brightness"].is_null(), "never set: the screen keeps its own");
    assert!(s["hw_monitor"].is_null());

    let panel = wait_for(&app, PANEL, "running", running).await;
    assert_eq!(panel["modes"], json!(["hardware_monitor", "wallpaper", "flash_image", "animation", "off"]));
    assert!(panel["suits"].is_null(), "no dashboards on the panel");
    let hw = &panel["settings"]["hw_monitor"];
    assert_eq!((hw["layout"].as_str(), hw["theme"].as_u64()), (Some("triple"), Some(1)));
    assert_eq!(hw["slots"][0], json!({ "label": "CPU TEMP", "value": "{cpu.temp:1} °C" }));
    assert_eq!(panel["capabilities"]["flash_images"], json!({ "slots": 4, "width": 720, "height": 1280 }));
    assert_eq!(panel["options"][1]["key"], "on_stop");

    // The virtual AIO's readings become signals, with catalog entries.
    let aio = wait_for(&app, AIO, "a coolant reading", |v| v["status"]["readings"]["aio.coolant_temp"].is_number()).await;
    let t = aio["status"]["readings"]["aio.coolant_temp"].as_f64().unwrap();
    assert_eq!((t * 10.0).round() / 10.0, t, "readings are tidy decimals");
    let signals = app.get("/api/signals").await;
    assert!(signals["signals"]["aio.pump_rpm"].is_number());
    let cat = signals["catalog"].as_array().unwrap();
    assert!(cat.iter().any(|c| c["name"] == "aio.coolant_temp" && c["unit"] == "°C"));

    let (status, _) = app.call("GET", "/api/lcds/nope", None, &[]).await;
    assert_eq!(status, NOT_FOUND);

    // Supported hardware lists the LCDs next to the lighting devices.
    let sup = app.get("/api/supported").await;
    let sup = sup.as_array().unwrap();
    assert!(sup.iter().any(|d| d["type"] == "lcd" && d["vid"] == "0b05" && d["pid"] == "1c83" && d["usb_bulk"] == false));
    assert!(sup.iter().any(|d| d["type"] == "lcd" && d["pid"] == "a021" && d["usb_bulk"] == true));
    // The one that is a disk to the system doesn't count as raw USB.
    let disks: Vec<_> = sup.iter().filter(|d| d["disk"] == true).collect();
    assert_eq!(disks.len(), 1);
    assert!(disks[0]["type"] == "lcd" && disks[0]["vid"] == "0402" && disks[0]["pid"] == "3922" && disks[0]["usb_bulk"] == false);
    assert!(sup.iter().any(|d| d["type"] == "lighting"));
    for pid in ["7391", "7395"] {
        assert!(
            sup.iter().any(|d| d["type"] == "lighting" && d["driver"] == "lianli_aio" && d["vid"] == "0416"
                && d["pid"] == pid && d["experimental"] == true),
            "AIO lighting {pid}"
        );
    }
    let rescan = app.send("POST", "/api/devices/rescan", json!({})).await;
    assert_eq!(rescan.1["lcds"], 2);
}

#[tokio::test]
async fn lcd_settings_are_checked_saved_and_applied() {
    let app = TestApp::new("lcd-settings");
    wait_for(&app, AIO, "running", running).await;
    let (status, v) = app.send("PATCH", AIO, json!({ "layout": "square_big_number", "fps": 15, "brightness": 60 })).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["settings"]["layout"], "square_big_number");
    assert_eq!(v["settings"]["fps"], 15.0);
    assert_eq!(v["settings"]["brightness"], 60);
    let saved = lock(&app.state.config).lcd("virtual_lcd:aio");
    assert_eq!(saved.layout, Some(json!("square_big_number")));
    let file = std::fs::read_to_string(app.dir.join("config.json")).unwrap();
    assert!(file.contains("square_big_number"), "written to disk");

    let custom = json!({ "name": "Mine", "elements": [
        { "type": "value", "value": "cpu.temp", "pos": [0.5, 0.5], "size": 0.2, "unit": "°" } ] });
    let (status, v) = app.send("PATCH", AIO, json!({ "layout": custom })).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["settings"]["layout"]["name"], "Mine");

    for (bad, says) in [
        (json!({ "layout": { "elements": [ { "type": "ring" } ] } }), "element 0"),
        (json!({ "layout": "spiral" }), "unknown preset"),
        (json!({ "mode": "wallpaper" }), "can't show wallpaper"),
        (json!({ "fps": 0 }), "above 0"),
        (json!({ "speed": 1 }), "unknown field speed"),
        (json!({ "flash_slot": 1 }), "no flash slots"),
        (json!({ "mode": "off", "layout": 7 }), "layout"),
    ] {
        let (status, v) = app.send("PATCH", AIO, bad.clone()).await;
        assert_eq!(status, BAD, "{bad}: {v}");
        assert!(v["error"].as_str().unwrap().contains(says), "{bad}: {v}");
    }
    let v = app.get(AIO).await;
    assert_eq!(v["settings"]["layout"]["name"], "Mine", "a refused request changes nothing");
    assert_eq!(v["settings"]["mode"], "dashboard");

    // Off, and back to the default with null.
    app.send("PATCH", AIO, json!({ "mode": "off" })).await;
    wait_for(&app, AIO, "off without a preview", |v| v["status"]["mode"] == "off" && v["status"]["preview"] == false).await;
    let (status, v) = app.send("PATCH", AIO, json!({ "mode": null, "layout": null, "fps": null })).await;
    assert_eq!(status, OK);
    assert_eq!((v["settings"]["mode"].as_str(), v["settings"]["layout"].as_str()), (Some("dashboard"), Some("square_gauges")));
    wait_for(&app, AIO, "drawing again", |v| v["status"]["mode"] == "dashboard" && v["status"]["preview"] == true).await;

    // The panel's firmware modes.
    let (status, v) = app.send("PATCH", PANEL, json!({ "mode": "wallpaper", "wallpaper": 3 })).await;
    assert_eq!(status, OK, "{v}");
    wait_for(&app, PANEL, "on a wallpaper", |v| v["status"]["mode"] == "wallpaper").await;
    let (status, v) = app.send("PATCH", PANEL, json!({ "wallpaper": 9 })).await;
    assert_eq!(status, BAD);
    assert!(v["error"].as_str().unwrap().contains("0 to 5"));
    let (status, _) = app.send("PATCH", PANEL, json!({ "layout": "round_power" })).await;
    assert_eq!(status, BAD, "no dashboards on the panel");

    // Driver options: the same rules as for lighting devices.
    let (status, v) = app.send("PATCH", PANEL, json!({ "options": { "on_stop": "Screen off" } })).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["options"][1]["value"], "Screen off");
    let saved = lock(&app.state.config).lcd("virtual_lcd:motherboard");
    assert_eq!(saved.options["on_stop"], json!("Screen off"));
    let (status, v) = app.send("PATCH", PANEL, json!({ "options": { "on_stop": "Explode" } })).await;
    assert_eq!(status, BAD, "{v}");
    let saved = lock(&app.state.config).lcd("virtual_lcd:motherboard");
    assert_eq!(saved.options["on_stop"], json!("Screen off"), "a rejected value is not saved");
    let (status, v) = app.send("PATCH", PANEL, json!({ "options": { "on_stop": null } })).await;
    assert_eq!(status, OK);
    assert_eq!(v["options"][1]["value"], "Built-in wallpaper");
    assert!(lock(&app.state.config).lcd("virtual_lcd:motherboard").options.is_empty());

    // Turned off and on again: the worker stops, then a new one starts.
    let (status, v) = app.send("PATCH", PANEL, json!({ "enabled": false })).await;
    assert_eq!(status, OK);
    assert_eq!(v["enabled"], false);
    wait_for(&app, PANEL, "stopped", |v| v["status"]["state"] == "stopped").await;
    let (status, _) = app.send("PATCH", PANEL, json!({ "enabled": true })).await;
    assert_eq!(status, OK);
    let v = wait_for(&app, PANEL, "running again", running).await;
    assert_eq!(v["settings"]["mode"], "wallpaper", "with its settings");
}

#[tokio::test]
async fn previews_are_jpegs_with_etags() {
    let app = TestApp::new("lcd-preview");
    wait_for(&app, AIO, "a preview", |v| v["status"]["preview"] == true).await;
    let (status, headers, body) = fetch(&app, &format!("{AIO}/preview"), &[]).await;
    assert_eq!(status, OK);
    assert_eq!(headers["content-type"], "image/jpeg");
    assert_eq!(&body[..3], &[0xFF, 0xD8, 0xFF]);
    // Nothing moves on this dashboard without signals: an unchanged picture is a 304.
    tokio::time::sleep(Duration::from_millis(400)).await;
    let (_, headers, _) = fetch(&app, &format!("{AIO}/preview"), &[]).await;
    let etag = headers["etag"].to_str().unwrap().to_string();
    let (status, _, body) = fetch(&app, &format!("{AIO}/preview"), &[("if-none-match", &etag)]).await;
    assert_eq!(status, StatusCode::NOT_MODIFIED);
    assert!(body.is_empty());
    // The motherboard panel draws its own (virtual) picture.
    wait_for(&app, PANEL, "a preview", |v| v["status"]["preview"] == true).await;
    let (status, _, body) = fetch(&app, &format!("{PANEL}/preview"), &[]).await;
    assert_eq!(status, OK);
    assert!(body.len() > 1000);
    // Off: nothing to show (not an error).
    app.send("PATCH", AIO, json!({ "mode": "off" })).await;
    wait_for(&app, AIO, "no preview", |v| v["status"]["preview"] == false).await;
    let (status, _, body) = fetch(&app, &format!("{AIO}/preview"), &[]).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(body.is_empty());
    let (status, _, _) = fetch(&app, "/api/lcds/nope/preview", &[]).await;
    assert_eq!(status, NOT_FOUND);
}

#[tokio::test]
async fn presets_and_layout_checks() {
    let app = TestApp::new("lcd-presets");
    let p = app.get("/api/lcd/presets").await;
    let presets = p["presets"].as_array().unwrap();
    assert_eq!(presets.len(), 35);
    let twin = presets.iter().find(|p| p["id"] == "round_twin_rings").unwrap();
    assert_eq!((twin["suits"].as_str(), twin["shape"].as_str()), (Some("round"), Some("round")));
    assert_eq!(twin["lcds"], json!([]), "no round screen in the demo");
    let tiles = presets.iter().find(|p| p["id"] == "square_tiles").unwrap();
    assert_eq!(tiles["lcds"], json!(["virtual_lcd:aio"]));
    assert!(twin["layout"]["elements"].as_array().unwrap().len() > 3);
    assert!(twin["bindings"].as_array().unwrap().contains(&json!("cpu.temp")));
    let power = presets.iter().find(|p| p["id"] == "round_power").unwrap();
    assert_eq!(power["layout"]["background"]["radius"], json!(0.55), "f32 values read as written");
    let tall = presets.iter().find(|p| p["suits"] == "tall").unwrap();
    assert!(tall["sizes"].as_array().unwrap().contains(&json!([720, 1280])));
    assert_eq!(tall["lcds"], json!([]), "the panel takes no live frames");
    let wide = presets.iter().find(|p| p["id"] == "wide_strip").unwrap();
    assert_eq!((wide["suits"].as_str(), wide["shape"].as_str()), (Some("wide"), Some("rectangle")));
    assert!(wide["sizes"].as_array().unwrap().contains(&json!([1920, 480])));
    // The clock's fields are not signals.
    let clock = presets.iter().find(|p| p["id"] == "square_clock").unwrap();
    let bindings = clock["bindings"].as_array().unwrap();
    assert!(bindings.contains(&json!("cpu.temp")), "{bindings:?}");
    assert!(!bindings.iter().any(|b| b.as_str().is_some_and(|b| b.starts_with("time") || b.starts_with("date"))), "{bindings:?}");

    let check = |body: Value| app.send("POST", "/api/lcd/layout/check", body);
    let (status, v) = check(json!({ "layout": "round_power", "lcd": "virtual_lcd:aio" })).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["ok"], true);
    assert_eq!(v["warnings"], json!([]));
    assert_eq!(v["preset"], "round_power");
    assert!(v["missing_signals"].as_array().unwrap().contains(&json!("gpu.power")));
    let corner = json!({ "elements": [ { "type": "text", "text": "hi", "pos": [0.08, 0.08], "size": 0.05 } ] });
    let (_, v) = check(json!({ "layout": corner, "width": 480, "height": 480, "shape": "round" })).await;
    assert_eq!(v["ok"], true);
    assert!(v["warnings"][0].as_str().unwrap().contains("round"), "{v}");
    let (_, v) = check(json!({ "layout": corner, "lcd": "virtual_lcd:aio" })).await;
    assert_eq!(v["warnings"], json!([]), "the virtual AIO screen is square: {v}");
    let (_, v) = check(json!({ "layout": corner, "width": 480, "height": 480 })).await;
    assert_eq!(v["warnings"], json!([]), "fine on a square screen");
    let (_, v) = check(json!({ "layout": { "elements": [ { "type": "bar", "value": "x" } ] } })).await;
    assert_eq!(v["ok"], false);
    assert!(v["error"].as_str().unwrap().contains("element 0"), "{v}");
    let (status, _) = check(json!({ "layout": "round_power", "width": 480 })).await;
    assert_eq!(status, BAD);
    let (status, _) = check(json!({ "lcd": "virtual_lcd:aio" })).await;
    assert_eq!(status, BAD);
    let (status, _) = check(json!({ "layout": "round_power", "lcd": "nope" })).await;
    assert_eq!(status, NOT_FOUND);
}

#[tokio::test]
async fn hardware_monitor_slots_follow_templates_and_signals() {
    let app = TestApp::new("lcd-slots");
    wait_for(&app, PANEL, "running", running).await;
    app.send("POST", "/api/signals", json!({ "cpu.temp": 61.5 })).await;
    let slots = json!([ { "label": "CPU", "value": "{cpu.temp:1} °C" }, { "label": "PUMP", "value": "{aio.pump_rpm} rpm" } ]);
    let (status, v) = app.send("PATCH", PANEL, json!({ "hw_monitor": { "layout": "dual", "theme": 2, "slots": slots } })).await;
    assert_eq!(status, OK, "{v}");
    let v = wait_for(&app, PANEL, "filled slots", |v| {
        let s = &v["status"]["slots"];
        s[0] == json!({ "label": "CPU", "value": "61.5 °C" })
            && s[1]["value"].as_str().is_some_and(|x| x.ends_with(" rpm") && !x.starts_with("--"))
    })
    .await;
    assert_eq!(v["settings"]["hw_monitor"]["theme"], 2);
    let (status, v) = app.send("PATCH", PANEL, json!({ "hw_monitor": { "layout": "multi", "theme": 1 } })).await;
    assert_eq!(status, BAD);
    assert!(v["error"].as_str().unwrap().contains("theme"));
    let (status, v) = app.send("PATCH", PANEL, json!({ "hw_monitor": null })).await;
    assert_eq!(status, OK);
    assert_eq!(v["settings"]["hw_monitor"]["layout"], "triple");
    assert_eq!(v["settings"]["hw_monitor"]["slots"].as_array().unwrap().len(), 5);
}

#[tokio::test]
async fn flash_uploads_need_confirmation_the_panel_size_and_our_own_origin() {
    let app = TestApp::new("lcd-flash");
    wait_for(&app, PANEL, "running", running).await;
    let mut px = Vec::with_capacity(720 * 1280 * 4);
    for _ in 0..720 * 1280 {
        px.extend_from_slice(&[20, 140, 220, 255]);
    }
    let rgba = base64::engine::general_purpose::STANDARD.encode(&px);
    let good = json!({ "confirm": true, "width": 720, "height": 1280, "rgba": rgba });
    let with = |k: &str, v: Value| {
        let mut b = good.clone();
        b[k] = v;
        b
    };
    let url = format!("{PANEL}/flash/1");
    for (body, says) in [
        (with("confirm", json!(false)), "confirm"),
        (with("width", json!(100)), "720×1280"),
        (with("rgba", json!("AAAA")), "bytes"),
        (with("rgba", json!("not base64!")), "base64"),
    ] {
        let (status, v) = app.send("POST", &url, body).await;
        assert_eq!(status, BAD, "{v}");
        assert!(v["error"].as_str().unwrap().contains(says), "{v}");
    }
    let mut no_confirm = good.clone();
    no_confirm.as_object_mut().unwrap().remove("confirm");
    assert_eq!(app.send("POST", &url, no_confirm).await.0, BAD);
    assert_eq!(app.send("POST", &format!("{PANEL}/flash/7"), good.clone()).await.0, BAD);
    assert_eq!(app.send("POST", &format!("{AIO}/flash/0"), good.clone()).await.0, BAD, "no flash on the AIO");
    // Another web page can't trigger it.
    let (status, _) = app
        .call("POST", &url, Some(good.clone()), &[("origin", "http://evil.example")])
        .await;
    assert_eq!(status, FORBIDDEN);
    assert_eq!(lock(&app.state.config).lcd("virtual_lcd:motherboard").mode, None, "nothing happened");

    let (status, v) = app.send("POST", &url, good.clone()).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!((v["settings"]["mode"].as_str(), v["settings"]["flash_slot"].as_u64()), (Some("flash_image"), Some(1)));
    assert_eq!(v["status"]["mode"], "flash_image");
    let (_, _, jpeg) = fetch(&app, &format!("{PANEL}/preview"), &[]).await;
    assert_eq!(&jpeg[..2], &[0xFF, 0xD8], "the panel shows it");

    // Erasing needs the same confirmation; the panel then shows built-in wallpaper 1.
    let erase = format!("{PANEL}/flash/1/erase");
    assert_eq!(app.send("POST", &erase, json!({})).await.0, BAD);
    let (status, v) = app.send("POST", &erase, json!({ "confirm": true })).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!((v["settings"]["mode"].as_str(), v["settings"]["wallpaper"].as_u64()), (Some("wallpaper"), Some(0)));
}

/// A file the firmware check takes for the community's patched 0109: the stock
/// file's vector table and project string, the patch's two markers and its Sum32.
fn patched_firmware() -> Vec<u8> {
    use candela_lcd::drivers::asus_rog_lcd::firmware;
    let mut b = vec![0u8; firmware::IMAGE_LEN];
    b[..8].copy_from_slice(&[0x00, 0x00, 0x01, 0x20, 0x9D, 0x76, 0x00, 0x70]);
    b[0x300..0x30F].copy_from_slice(b"ALDR4-S7R7-0109");
    b[0x801A..0x801C].copy_from_slice(&[0x02, 0x22]);
    b[0xCFD8..0xCFDC].copy_from_slice(&[0x00, 0xBF, 0x00, 0xBF]);
    let (sum, _) = firmware::sum32(&b).unwrap();
    let n = b.len();
    b[n - 4..].copy_from_slice(&sum.to_le_bytes());
    b
}

#[tokio::test]
async fn panel_firmware_updates_check_the_file_and_need_both_confirmations() {
    use candela_lcd::drivers::asus_rog_lcd::firmware::PanelMode;
    use candela_lcd::drivers::asus_rog_lcd::firmware::mock::{MockPanel, Script};
    const FW: &str = "/api/lcd/firmware";
    let app = TestApp::new("lcd-firmware");
    let stuck = Arc::new(MockPanel::new(Script {
        start: Some(PanelMode::Update),
        ..Script::default()
    }));
    let p = Arc::clone(&stuck);
    app.state.lcds.firmware.use_link(move || Box::new(p.link()));
    // Offered only with experimental drivers on (the panel's driver is experimental).
    let v = app.get(FW).await;
    assert_eq!((v["panels"].clone(), v["job"].clone()), (json!([]), Value::Null));
    let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
    let file = b64(&patched_firmware());
    let good = json!({ "confirm": true, "custom_firmware": true, "data": file });
    let (status, v) = app.send("POST", &format!("{FW}/flash"), good.clone()).await;
    assert_eq!(status, StatusCode::CONFLICT, "{v}");
    {
        let mut cfg = lock(&app.state.config);
        cfg.experimental_drivers = true;
        cfg.modules.get_or_insert_with(Vec::new).push("asus_rog_lcd".into());
    }

    // A panel left in update mode has no screen; USB shows it.
    let v = app.get(FW).await;
    assert_eq!(v["panels"], json!([{ "lcd": null, "name": "ROG Crosshair X870E Extreme LCD (update mode)", "mode": "update" }]));
    // The demo's virtual panel isn't the Extreme's: no firmware for it.
    assert_eq!(app.get(PANEL).await["firmware_update"], false);

    // What a file is, or why it is refused.
    let (status, v) = app.send("POST", &format!("{FW}/check"), json!({ "data": b64(&[0x5A; 10]) })).await;
    assert_eq!(status, OK);
    assert_eq!(v["ok"], false);
    assert!(v["reason"].as_str().unwrap().contains("10 bytes"), "{v}");
    let (_, v) = app.send("POST", &format!("{FW}/check"), json!({ "data": file })).await;
    assert_eq!((v["ok"].clone(), v["kind"].clone(), v["version"].clone()), (json!(true), json!("patched_0109"), json!("0109")));
    let mut broken = patched_firmware();
    broken[0x2000] ^= 1;
    let (_, v) = app.send("POST", &format!("{FW}/check"), json!({ "data": b64(&broken) })).await;
    assert!(v["reason"].as_str().unwrap().contains("checksum"), "{v}");

    // Both confirmations, a file it takes, and only the Extreme's screen.
    let with = |k: &str, v: Value| {
        let mut b = good.clone();
        b[k] = v;
        b
    };
    for (body, says) in [
        (with("confirm", json!(false)), "confirm"),
        (with("custom_firmware", json!(false)), "custom_firmware"),
        (with("data", json!(b64(&broken))), "checksum"),
        (with("data", json!("not base64!")), "base64"),
        (with("lcd", json!("virtual_lcd:motherboard")), "Only the X870E Extreme"),
    ] {
        let (status, v) = app.send("POST", &format!("{FW}/flash"), body).await;
        assert_eq!(status, BAD, "{v}");
        assert!(v["error"].as_str().unwrap().contains(says), "{says}: {v}");
    }
    assert!(stuck.bus().events().is_empty(), "nothing went to the panel");

    // The stuck panel is restored from update mode, with progress to follow.
    let (status, v) = app.send("POST", &format!("{FW}/flash"), good.clone()).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{v}");
    assert_eq!((v["state"].as_str(), v["kind"].as_str()), (Some("running"), Some("patched_0109")));
    let v = wait_for(&app, FW, "done", |v| v["job"]["state"] != "running").await;
    let job = &v["job"];
    assert_eq!(job["state"], "done", "{v}");
    assert_eq!((job["chunks_done"].as_u64(), job["chunks_total"].as_u64()), (Some(2047), Some(2047)));
    assert_eq!(stuck.bus().hid_writes().len(), 4, "flash info, erase, announce, restart");
    assert_eq!(stuck.bus().bulk_writes().len(), 2047);
    assert_eq!(stuck.mode(), Some(PanelMode::Normal));
    assert!(!app.state.lcds.firmware.held(), "rescans see the panel again");
    // The patched firmware went on: the record names the panel (no serial number
    // in update mode: the one Extreme), which is what offers it live pictures.
    assert_eq!(lock(&app.state.config).lcd_patched_firmware, ["panel"]);

    // An update that fails before its erase wrote nothing: the record stays.
    let untouched = Arc::new(MockPanel::new(Script {
        start: Some(PanelMode::Update),
        ..Script::default()
    }));
    untouched.bus().fail_hid_writes(1, candela_lcd::transport::mock::Fail::Timeout);
    let u = Arc::clone(&untouched);
    app.state.lcds.firmware.use_link(move || Box::new(u.link()));
    let (status, v) = app.send("POST", &format!("{FW}/flash"), good.clone()).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{v}");
    let v = wait_for(&app, FW, "finished", |v| v["job"]["state"] != "running").await;
    assert_eq!((v["job"]["state"].as_str(), v["job"]["erased"].as_bool()), (Some("failed"), Some(false)), "{v}");
    assert_eq!(lock(&app.state.config).lcd_patched_firmware, ["panel"]);

    // One that fails after it clears the record: what the panel runs is unknown.
    let failing = Arc::new(MockPanel::new(Script {
        start: Some(PanelMode::Update),
        erase_status: 0x01,
        ..Script::default()
    }));
    let f = Arc::clone(&failing);
    app.state.lcds.firmware.use_link(move || Box::new(f.link()));
    let (status, v) = app.send("POST", &format!("{FW}/flash"), good.clone()).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{v}");
    let v = wait_for(&app, FW, "finished", |v| v["job"]["state"] != "running").await;
    let job = &v["job"];
    assert_eq!((job["state"].as_str(), job["stage"].as_str(), job["erased"].as_bool()), (Some("failed"), Some("erasing"), Some(true)), "{v}");
    assert!(job["next"].as_str().unwrap().contains("Restore ASUS firmware"), "{v}");
    assert!(failing.bus().bulk_writes().is_empty());
    assert!(lock(&app.state.config).lcd_patched_firmware.is_empty());

    // The Glacial's panel is never updated.
    let glacial = Arc::new(MockPanel::new(Script {
        start: None,
        glacial: true,
        ..Script::default()
    }));
    let g = Arc::clone(&glacial);
    app.state.lcds.firmware.use_link(move || Box::new(g.link()));
    let (status, v) = app.send("POST", &format!("{FW}/flash"), good).await;
    assert_eq!(status, StatusCode::CONFLICT, "{v}");
    assert!(v["error"].as_str().unwrap().contains("Glacial"), "{v}");
    assert!(glacial.bus().events().is_empty());
    assert_eq!(app.get(FW).await["panels"], json!([]));
}

#[tokio::test]
async fn panel_firmware_downloads_run_on_request_and_restore_takes_only_asus_file() {
    use crate::lcd::firmware_download::{self as dl, Sources};
    const DL: &str = "/api/lcd/firmware/downloads";
    let app = TestApp::new("lcd-firmware-downloads");
    // Nowhere to go: a closed local port.
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let closed = format!("http://127.0.0.1:{port}");
    app.state.lcds.downloads.use_sources(Sources {
        tool_api: format!("{closed}/releases"),
        tool_hosts: vec!["127.0.0.1".into()],
        asus_url: format!("{closed}/asus.zip"),
        asus_hosts: vec!["127.0.0.1".into()],
        plain_http: true,
        ..Sources::default()
    });
    let v = app.get(DL).await;
    assert_eq!(v["folder"], app.dir.join("downloads").display().to_string());
    assert_eq!((v["folder_exists"].clone(), v["saved"]["asus_0109"].clone()), (json!(false), Value::Null));
    assert_eq!((v["jobs"]["tool"].clone(), v["jobs"]["asus_0109"].clone()), (Value::Null, Value::Null), "nothing runs by itself");
    assert_eq!(v["sources"]["tool"]["releases"], dl::TOOL_RELEASES);
    assert_eq!(v["sources"]["asus_0109"]["image_sha256"], dl::STOCK_IMAGE_SHA256);

    let (status, v) = app.send("POST", DL, json!({ "what": "firmware" })).await;
    assert_eq!(status, BAD, "{v}");
    for what in ["tool", "asus_0109"] {
        let (status, v) = app.send("POST", DL, json!({ "what": what })).await;
        assert_eq!(status, StatusCode::ACCEPTED, "{v}");
        assert_eq!((v["what"].as_str(), v["state"].as_str()), (Some(what), Some("running")));
        let v = wait_for(&app, DL, what, |v| v["jobs"][what]["state"] != "running").await;
        let job = &v["jobs"][what];
        assert_eq!((job["state"].as_str(), job["problem"].as_str()), (Some("failed"), Some("offline")), "{v}");
        assert!(job["error"].as_str().unwrap().contains("online"), "{v}");
    }
    assert_eq!(app.get(DL).await["jobs"]["tool"]["release"], dl::TOOL_RELEASES, "the releases page to go to");
    let (status, v) = app.send("POST", &format!("{DL}/open"), json!({})).await;
    assert_eq!(status, StatusCode::CONFLICT, "nothing downloaded, no folder: {v}");

    // Restore from the download: only once there is one, and only ASUS's file.
    const FLASH: &str = "/api/lcd/firmware/flash";
    let body = json!({ "confirm": true, "downloaded": "asus_0109" });
    let (status, v) = app.send("POST", FLASH, body.clone()).await;
    assert_eq!(status, StatusCode::CONFLICT, "{v}");
    assert!(v["error"].as_str().unwrap().contains("Download from ASUS"), "{v}");
    let (status, _) = app.send("POST", FLASH, json!({ "confirm": true, "downloaded": "tool" })).await;
    assert_eq!(status, BAD);
    std::fs::create_dir_all(dl::folder(&app.state.config_path)).unwrap();
    std::fs::write(dl::saved_image(&app.state.config_path), patched_firmware()).unwrap();
    assert_eq!(app.get(DL).await["saved"]["asus_0109"]["size"], json!(patched_firmware().len()));
    let (status, v) = app.send("POST", FLASH, json!({ "confirm": true, "custom_firmware": true, "downloaded": "asus_0109" })).await;
    assert_eq!(status, BAD, "{v}");
    assert!(v["error"].as_str().unwrap().contains("isn't ASUS's firmware 0109"), "{v}");

    // The streaming firmware made here: only with a bundled patcher (Windows;
    // none in a test), and flashed from the saved file only when it is exactly
    // the patcher's output, not just a file with the patch's markers.
    let v = app.get(DL).await;
    assert_eq!(v["patcher"]["bundled"], false, "{v}");
    assert_eq!(v["patcher"]["output_sha256"], candela_lcd::drivers::asus_rog_lcd::firmware::PATCHER_OUTPUT_SHA256);
    assert_eq!(v["patcher"]["project"], "https://github.com/FireRat666/X870E-LCD-Tool");
    assert_eq!((v["saved"]["patched_0109"].clone(), v["jobs"]["patched_0109"].clone()), (Value::Null, Value::Null));
    let (status, v) = app.send("POST", DL, json!({ "what": "patched_0109" })).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{v}");
    let v = wait_for(&app, DL, "patched", |v| v["jobs"]["patched_0109"]["state"] != "running").await;
    let job = &v["jobs"]["patched_0109"];
    assert_eq!((job["state"].as_str(), job["problem"].as_str()), (Some("failed"), Some("no_patcher")), "{v}");
    let made = json!({ "confirm": true, "custom_firmware": true, "downloaded": "patched_0109" });
    let (status, v) = app.send("POST", FLASH, made.clone()).await;
    assert_eq!(status, StatusCode::CONFLICT, "nothing made yet: {v}");
    std::fs::write(dl::saved_patched(&app.state.config_path), patched_firmware()).unwrap();
    let (status, v) = app.send("POST", FLASH, made).await;
    assert_eq!(status, BAD, "{v}");
    assert!(v["error"].as_str().unwrap().contains("isn't the patcher's output"), "{v}");
    let (_, v) = app.send("POST", "/api/lcd/firmware/check", json!({ "data": base64::engine::general_purpose::STANDARD.encode(patched_firmware()) })).await;
    assert_eq!((v["kind"].as_str(), v["patcher_output"].as_bool()), (Some("patched_0109"), Some(false)), "{v}");
}

#[tokio::test]
async fn api_calls_never_wait_for_a_slow_start() {
    let app = TestApp::new("lcd-slow");
    let dev = FakeLcd::aio("fake:slow");
    let h = dev.handle.clone();
    h.hold_start();
    app.state.lcds.adopt_for_test(Box::new(dev), &LcdSettings::default(), &app.state.lcd_env());
    let url = "/api/lcds/fake%3Aslow";
    let t = Instant::now();
    let v = app.get(url).await;
    assert_eq!(v["status"]["state"], "starting");
    let (status, v) = app
        .send("PATCH", url, json!({ "options": { "on_stop": "Screen off" }, "brightness": 30, "layout": "round_power" }))
        .await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["options"][0]["value"], "Screen off");
    let (status, v) = app.send("PATCH", url, json!({ "options": { "on_stop": "Explode" } })).await;
    assert_eq!(status, BAD, "still checked against the description: {v}");
    app.get("/api/lcds").await;
    // (The start is held until `release`, so waiting for it would take for ever.)
    assert!(t.elapsed() < Duration::from_secs(20), "nothing waited for start");
    assert!(h.calls().is_empty());
    h.release();
    wait_for(&app, url, "running", running).await;
    let deadline = Instant::now() + Duration::from_secs(30);
    while !(h.calls().contains(&Call::Option("on_stop".into(), json!("Screen off"))) && h.calls().contains(&Call::Brightness(30))) {
        assert!(Instant::now() < deadline, "{:?}", h.calls());
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn a_screen_is_off_while_its_device_is() {
    let app = TestApp::new("lcd-device-off");
    let aio = wait_for(&app, AIO, "the AIO's screen drawing", |v| v["status"]["preview"] == true).await;
    assert_eq!(aio["device"], json!({ "id": "virtual:aio", "name": "Galahad II LCD", "enabled": true }));
    assert_eq!(aio["device_off"], false);

    // Turning the AIO off turns its screen off (handed back), not the other screen.
    let (status, v) = app.send("PATCH", "/api/devices/virtual:aio", json!({ "enabled": false })).await;
    assert_eq!(status, OK, "{v}");
    let off = wait_for(&app, AIO, "the screen off", |v| v["status"]["state"] == "stopped" && v["status"]["preview"] == false).await;
    assert_eq!((off["device_off"].clone(), off["enabled"].clone()), (json!(true), json!(true)), "its own setting is kept");
    assert_eq!(off["device"]["enabled"], false);
    assert!(lock(&app.state.config).lcd("virtual_lcd:aio").enabled);
    let panel = app.get(PANEL).await;
    assert_eq!((panel["device_off"].clone(), panel["status"]["state"].clone()), (json!(false), json!("running")));
    // A rescan leaves it off.
    let (status, _) = app.call("POST", "/api/devices/rescan", None, &[]).await;
    assert_eq!(status, OK);
    assert_eq!(app.get(AIO).await["status"]["state"], "stopped");

    // Back on with the AIO.
    let (status, v) = app.send("PATCH", "/api/devices/virtual:aio", json!({ "enabled": true })).await;
    assert_eq!(status, OK, "{v}");
    let on = wait_for(&app, AIO, "the screen drawing again", |v| v["status"]["preview"] == true).await;
    assert_eq!(on["device_off"], false);

    // A screen turned off on its own stays off when its device comes back on.
    app.send("PATCH", AIO, json!({ "enabled": false })).await;
    app.send("PATCH", "/api/devices/virtual:aio", json!({ "enabled": false })).await;
    app.send("PATCH", "/api/devices/virtual:aio", json!({ "enabled": true })).await;
    let v = wait_for(&app, AIO, "the screen still off", |v| v["status"]["state"] == "stopped").await;
    assert_eq!((v["enabled"].clone(), v["device_off"].clone()), (json!(false), json!(false)));

    // The motherboard's panel follows the motherboard.
    app.send("PATCH", "/api/devices/virtual:motherboard", json!({ "enabled": false })).await;
    let v = wait_for(&app, PANEL, "the panel off", |v| v["status"]["state"] == "stopped").await;
    assert_eq!(v["device_off"], true);
}

#[tokio::test]
async fn layout_rules_and_own_themes_are_saved() {
    let app = TestApp::new("lcd-rules-themes");
    wait_for(&app, AIO, "running", running).await;
    let rules = json!([ { "programs": ["cs2.exe"], "layout": "square_big_number" },
                        { "programs": ["aces.exe"], "layout": { "name": "War", "elements": [] } } ]);
    let (status, v) = app.send("PATCH", AIO, json!({ "rules": rules })).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["settings"]["rules"][0], json!({ "programs": ["cs2.exe"], "layout": "square_big_number" }));
    assert_eq!(v["settings"]["rules"][1]["layout"]["name"], "War");
    assert_eq!(lock(&app.state.config).lcd("virtual_lcd:aio").rules.len(), 2);
    assert_eq!(v["settings"]["turn"], json!(null));
    let turn = json!({ "every_s": 30, "layouts": ["square_big_number", { "name": "Picture", "background": { "type": "image", "image": "0123456789abcdef" }, "elements": [] }] });
    let (status, v) = app.send("PATCH", AIO, json!({ "turn": turn })).await;
    assert_eq!(status, 200, "{v}");
    assert_eq!((&v["settings"]["turn"]["every_s"], &v["settings"]["turn"]["layouts"][0]), (&json!(30), &json!("square_big_number")));
    assert_eq!(v["settings"]["turn"]["layouts"][1]["name"], "Picture");
    assert_eq!(v["settings"]["rules"].as_array().unwrap().len(), 2, "the rest stays");
    let (status, v) = app.send("PATCH", AIO, json!({ "rules": [ { "programs": ["x"], "layout": "spiral" } ] })).await;
    assert_eq!(status, BAD, "{v}");

    let v = app.get("/api/lcd/themes").await;
    assert_eq!(v["themes"][0]["name"], "Candela");
    assert_eq!(v["yours"], json!([]));
    let mine = json!({ "name": "Mine", "accent": "#ff00ff", "font": "bold" });
    let (status, v) = app.send("PUT", "/api/lcd/themes", json!({ "yours": [mine] })).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["yours"][0]["accent"], "#ff00ff");
    assert_eq!(v["yours"][0]["text"], "#ffffff", "unset colours are the default's");
    assert_eq!(lock(&app.state.config).screen_themes.len(), 1);
    for bad in [json!({ "yours": [ { "name": "" } ] }), json!({ "yours": [ { "name": "A" }, { "name": "a" } ] }), json!({ "yours": [ { "name": "A", "accent": "red" } ] })] {
        let (status, v) = app.send("PUT", "/api/lcd/themes", bad.clone()).await;
        assert_eq!(status, BAD, "{bad}: {v}");
    }
}

#[tokio::test]
async fn own_layouts_are_kept_by_the_kind_of_screen() {
    let app = TestApp::new("lcd-own-layouts");
    assert_eq!(app.get("/api/lcd/layouts").await, json!({ "yours": [] }));
    let mine = json!({ "name": "Desk", "suits": "square",
        "layout": { "name": "Desk", "elements": [ { "type": "value", "value": "cpu.temp", "pos": [0.5, 0.5], "size": 0.2 } ] } });
    let tall = json!({ "name": "Desk", "suits": "tall", "layout": { "elements": [] } });
    let (status, v) = app.send("PUT", "/api/lcd/layouts", json!({ "yours": [mine, tall] })).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["yours"][0]["layout"]["elements"][0]["value"], "cpu.temp");
    assert_eq!(v["yours"][1]["suits"], "tall", "the same name for another kind of screen");
    assert_eq!(lock(&app.state.config).screen_layouts.len(), 2);
    assert_eq!(app.get("/api/lcd/layouts").await["yours"][0]["name"], "Desk");
    let broken = json!({ "type": "ring", "value": "x", "center": [0.5, 0.5], "radius": 0, "thickness": 0.1 });
    for bad in [
        json!({ "yours": [ { "name": "", "suits": "round", "layout": {} } ] }),
        json!({ "yours": [ { "name": "A", "suits": "round", "layout": {} }, { "name": "a", "suits": "round", "layout": {} } ] }),
        json!({ "yours": [ { "name": "A", "suits": "oval", "layout": {} } ] }),
        json!({ "yours": [ { "name": "A", "suits": "round", "layout": { "elements": [broken] } } ] }),
        json!({}),
    ] {
        let (status, v) = app.send("PUT", "/api/lcd/layouts", bad.clone()).await;
        assert_eq!(status, BAD, "{bad}: {v}");
    }
    assert_eq!(lock(&app.state.config).screen_layouts.len(), 2, "nothing changed");
}

/// A Stream Deck is listed as turned off, and changing its other settings doesn't
/// turn it on: only the user does.
#[tokio::test]
async fn a_stream_deck_stays_closed_until_it_is_turned_on() {
    let app = TestApp::new("lcd-stream-deck");
    let id = "elgato_stream_deck:0fd9:0080:A1";
    let dev = FakeLcd::aio(id);
    let h = dev.handle.clone();
    let first = lock(&app.state.config).lcd(id);
    assert!(!first.enabled && LcdSettings::first("lianli_hid_lcd:0416:7391:A1").enabled);
    app.state.lcds.adopt_for_test(Box::new(dev), &first, &app.state.lcd_env());
    let url = "/api/lcds/elgato_stream_deck%3A0fd9%3A0080%3AA1";
    let v = app.get(url).await;
    assert_eq!((&v["enabled"], &v["status"]["state"]), (&json!(false), &json!("stopped")), "{v}");
    for body in [
        json!({ "options": { "on_stop": "Screen off" } }),
        json!({ "brightness": 30, "layout": "round_power" }),
        json!({ "enabled": null }),
    ] {
        let (status, v) = app.send("PATCH", url, body).await;
        assert_eq!(status, OK, "{v}");
        assert_eq!(v["enabled"], false, "{v}");
    }
    assert!(!lock(&app.state.config).lcd(id).enabled);
    assert!(h.calls().iter().all(|c| matches!(c, Call::Option(..))), "nothing started: {:?}", h.calls());
}

/// A panel that lost its record of streaming firmware: the dashboard stays the user's
/// choice, with its settings, and nothing the website does writes the fallback back.
#[tokio::test]
async fn a_dashboard_a_panel_cannot_show_now_stays_chosen() {
    const ID: &str = "asus_rog_lcd:0b05:1c83:SER";
    let app = TestApp::new("lcd-unavailable");
    let saved = LcdSettings {
        mode: Some(crate::config::LcdModeName::Dashboard),
        layout: Some(json!({ "name": "Mine", "elements": [] })),
        fps: Some(4.0),
        zoom: Some(120),
        ..Default::default()
    };
    // Saved under the id it had while its serial number couldn't be read.
    lock(&app.state.config).lcds.insert("asus_rog_lcd:0b05:1c83:_path".into(), saved.clone());
    app.state.lcds.moved_for_test("asus_rog_lcd:0b05:1c83:_path", ID);
    app.state.rescan_lcds();
    assert_eq!(lock(&app.state.config).lcds.get(ID), Some(&saved));
    assert!(!lock(&app.state.config).lcds.contains_key("asus_rog_lcd:0b05:1c83:_path"));

    let panel = FakeLcd::extreme("SER");
    let handle = panel.handle.clone();
    app.state.lcds.adopt_for_test(Box::new(panel), &saved, &app.state.lcd_env());
    let url = format!("/api/lcds/{}", ID.replace(':', "%3A"));
    let v = wait_for(&app, &url, "its status", |v| v["status"]["error"].is_string()).await;
    assert_eq!((v["settings"]["mode"].as_str(), v["mode_now"].as_str()), (Some("dashboard"), Some("hardware_monitor")));
    assert!(!v["modes"].as_array().unwrap().contains(&json!("dashboard")), "not one it can show");
    assert_eq!(v["capabilities"]["live"], Value::Null);
    let u = &v["unavailable_modes"][0];
    assert_eq!((u["mode"].as_str(), u["needs"].as_str(), u["max_fps"].as_f64()), (Some("dashboard"), Some("streaming_firmware"), Some(4.0)));
    assert_eq!(u["text"], v["status"]["error"]);
    assert_eq!((v["settings"]["layout"]["name"].as_str(), v["settings"]["zoom"].as_u64()), (Some("Mine"), Some(120)));

    // Its other settings and the dashboard's own can be changed meanwhile.
    for body in [json!({ "brightness": 40 }), json!({ "zoom": 90 }), json!({ "mode": "dashboard" })] {
        let (status, v) = app.send("PATCH", &url, body).await;
        assert_eq!(status, OK, "{v}");
        assert_eq!(v["settings"]["mode"], "dashboard");
    }
    let now = lock(&app.state.config).lcd(ID);
    assert_eq!(now, LcdSettings { brightness: Some(40), zoom: Some(90), ..saved });
    assert_eq!(handle.frames(), 0, "no live picture without the record");
}

/// The render loop's part for screens in the lighting's colours, as often as it
/// would, until `ok` holds for `GET uri`.
async fn lit_until(app: &TestApp, uri: &str, what: &str, ok: impl Fn(&Value) -> bool) -> Value {
    let start = Instant::now();
    let deadline = start + Duration::from_secs(30);
    loop {
        {
            let mut engine = lock(&app.state.engine);
            engine.render(start.elapsed().as_secs_f64(), 0.05, &Default::default());
            crate::lcd::lighting::sample(&app.state, &engine, &|_| None, Instant::now());
        }
        let v = app.get(uri).await;
        if ok(&v) {
            return v;
        }
        assert!(Instant::now() < deadline, "{uri}: never {what}: {v}");
        tokio::time::sleep(Duration::from_millis(70)).await;
    }
}

#[tokio::test]
async fn a_dashboard_takes_its_colours_from_the_lighting_when_asked() {
    use crate::lcd::lighting::LcdLighting;
    let app = TestApp::new("lcd-lighting");
    let v = wait_for(&app, AIO, "running", running).await;
    assert!(v["settings"]["lighting"].is_null(), "not unless asked");
    let own = v["device"]["id"].as_str().map(str::to_string);
    let scene = json!({ "layers": [{ "effect": { "type": "solid", "color": "#ff2000" } }] });
    lock(&app.state.engine).set_scene(serde_json::from_value(scene).unwrap()).unwrap();

    let (status, v) = app.send("PATCH", AIO, json!({ "lighting": { "from": "own" } })).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["settings"]["lighting"], json!({ "from": "own" }));
    assert_eq!(lock(&app.state.config).lcd("virtual_lcd:aio").lighting, Some(LcdLighting::default()));
    let v = lit_until(&app, AIO, "in the lighting's colours", |v| v["status"]["lighting"]["accent"].is_string()).await;
    let lit = &v["status"]["lighting"];
    assert_eq!(lit["from"].as_str(), Some(own.as_deref().unwrap_or("all")), "its own device's lights: {lit}");
    assert!(lit["accent"].as_str().unwrap().starts_with('#') && lit["secondary"].as_str().unwrap().len() == 7, "{lit}");
    assert!(lit["backdrop"].is_null());

    let (status, v) = app.send("PATCH", AIO, json!({ "lighting": { "from": "all", "background": true } })).await;
    assert_eq!(status, OK, "{v}");
    // (For a moment the lights it had are behind it already.)
    let all = |v: &Value| v["status"]["lighting"]["from"] == "all" && v["status"]["lighting"]["backdrop"]["colors"].is_array();
    let v = lit_until(&app, AIO, "all lights behind", all).await;
    let b = &v["status"]["lighting"]["backdrop"];
    assert_eq!(b["colors"].as_array().unwrap().len() as u64, b["cols"].as_u64().unwrap() * b["rows"].as_u64().unwrap());

    for (bad, says) in [
        (json!({ "lighting": "own" }), "lighting must be"),
        (json!({ "lighting": { "from": "" } }), "lighting.from"),
        (json!({ "lighting": { "from": 3 } }), "lighting.from"),
        (json!({ "lighting": { "background": "yes" } }), "lighting.background"),
        (json!({ "lighting": { "glow": true } }), "unknown field lighting.glow"),
    ] {
        let (status, v) = app.send("PATCH", AIO, bad.clone()).await;
        assert_eq!(status, BAD, "{bad}: {v}");
        assert!(v["error"].as_str().unwrap().contains(says), "{bad}: {v}");
    }
    let (status, v) = app.send("PATCH", PANEL, json!({ "lighting": { "from": "all" } })).await;
    assert_eq!(status, BAD, "the panel draws its own pictures: {v}");
    assert!(v["error"].as_str().unwrap().contains("colours from the lighting"), "{v}");

    // A device of another PC: kept as it was saved, and the screen's own lights shown.
    let (status, _) = app.send("PATCH", AIO, json!({ "lighting": { "from": "hid:not-here" } })).await;
    assert_eq!(status, OK);
    let v = lit_until(&app, AIO, "its own lights again", |v| v["status"]["lighting"]["from"] != "all").await;
    assert_eq!(v["settings"]["lighting"]["from"], "hid:not-here");
    assert_eq!(v["status"]["lighting"]["from"].as_str(), Some(own.as_deref().unwrap_or("all")));

    let (status, v) = app.send("PATCH", AIO, json!({ "lighting": null })).await;
    assert_eq!(status, OK, "{v}");
    assert!(v["settings"]["lighting"].is_null());
    lit_until(&app, AIO, "in its own colours", |v| v["status"]["lighting"].is_null()).await;
    let file: Value = serde_json::from_str(&std::fs::read_to_string(app.dir.join("config.json")).unwrap()).unwrap();
    let saved = &file["lcds"]["virtual_lcd:aio"];
    assert!(saved.is_object() && saved.get("lighting").is_none(), "nothing left of it in the settings: {saved}");
}

#[tokio::test]
async fn what_a_screen_shows_of_the_monitors_colours_stays_on_this_pc() {
    let app = TestApp::new("lcd-lighting-screen");
    wait_for(&app, AIO, "running", running).await;
    let preview = format!("{AIO}/preview");
    let scene = |effect: Value| serde_json::from_value(json!({ "layers": [{ "effect": effect }] })).unwrap();
    lock(&app.state.engine).set_scene(scene(json!({ "type": "solid", "color": "#ff2000" }))).unwrap();
    let (status, v) = app.send("PATCH", AIO, json!({ "lighting": { "from": "all", "background": true } })).await;
    assert_eq!(status, OK, "{v}");
    let lit = |v: &Value| v["status"]["lighting"]["accent"].is_string() && v["status"]["preview"] == true;
    lit_until(&app, AIO, "lit", lit).await;
    let (status, v) = app.lan_call("GET", AIO, None).await;
    assert!(status == OK && lit(&v), "a phone sees the lights' colours: {v}");
    assert_eq!(app.lan_call("GET", &preview, None).await.0, OK);

    {
        let mut engine = lock(&app.state.engine);
        engine.set_scene(scene(json!({ "type": "screen_ambience", "smoothing_ms": 0 }))).unwrap();
        let blue = candela_core::screen::ScreenFrame::new(0, 1, 4, 4, vec![[0.0, 0.0, 1.0]; 16]);
        engine.set_screen_frame(Some(std::sync::Arc::new(blue)));
    }
    let blue = |v: &Value| {
        let c = v["status"]["lighting"]["backdrop"]["colors"][0].as_str()?;
        let part = |i: usize| u8::from_str_radix(c.get(i..i + 2)?, 16).ok();
        Some(part(5)? > part(1)?)
    };
    lit_until(&app, AIO, "in the monitor's blue", |v| blue(v) == Some(true)).await;
    let (status, v) = app.lan_call("GET", AIO, None).await;
    assert_eq!(status, OK);
    assert!(v["status"]["lighting"].is_null(), "{v}");
    let (_, all) = app.lan_call("GET", "/api/lcds", None).await;
    let of = |all: &Value| all.as_array().unwrap().iter().find(|l| l["id"] == "virtual_lcd:aio").unwrap()["status"]["lighting"].clone();
    assert!(of(&all).is_null(), "{all}");
    // (The picture follows the status within the same look at the lights.)
    let start = Instant::now();
    while app.lan_call("GET", &preview, None).await.0 != StatusCode::NO_CONTENT {
        assert!(start.elapsed() < Duration::from_secs(20), "a phone still gets the picture");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!of(&app.get("/api/lcds").await).is_null(), "this PC sees it");
    assert_eq!(app.call("GET", &preview, None, &[]).await.0, OK);

    // Other lights again: a phone sees the screen again.
    lock(&app.state.engine).set_scene(scene(json!({ "type": "solid", "color": "#ff2000" }))).unwrap();
    let start = Instant::now();
    loop {
        lit_until(&app, AIO, "lit", lit).await;
        if app.lan_call("GET", &preview, None).await.0 == OK {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "a phone never sees the screen again");
    }
    assert!(!app.lan_call("GET", AIO, None).await.1["status"]["lighting"].is_null());
}
