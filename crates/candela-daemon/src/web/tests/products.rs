//! Product drawings, the LS100 setup and edge map, highlights and option groups.

use super::*;
use candela_core::{Rgb, SignalBus};

/// The device's LEDs in device space, from `/api/layout` (`lx`, `ly`).
async fn device_space(app: &TestApp, id: &str) -> Vec<[f64; 2]> {
    let layout = app.get("/api/layout").await;
    let devices = layout["devices"].as_array().unwrap();
    let d = devices.iter().find(|d| d["id"] == id).unwrap();
    let (start, count) = (d["led_start"].as_u64().unwrap() as usize, d["led_count"].as_u64().unwrap() as usize);
    layout["leds"].as_array().unwrap()[start..start + count]
        .iter()
        .map(|l| [l[4].as_f64().unwrap(), l[5].as_f64().unwrap()])
        .collect()
}

#[tokio::test]
async fn every_demo_device_has_a_drawing_that_matches_the_engine() {
    let app = TestApp::new("drawings");
    let devices = app.get("/api/devices").await;
    let gen_now = app.get("/api/status").await["layout_gen"].clone();
    // The made-up lamp only has a generic one.
    for d in devices.as_array().unwrap().iter().filter(|d| d["id"] != "virtual:lamp") {
        let id = d["id"].as_str().unwrap();
        let drawing = app.get(&format!("/api/devices/{id}/drawing")).await;
        assert_eq!(drawing["gen"], gen_now, "{id}");
        assert_eq!(drawing["exact"], true, "{id}");
        assert_eq!(drawing["product"]["id"], d["info"]["product"], "{id}");
        let total: u64 = d["zones"].as_array().unwrap().iter().map(|z| z["led_count"].as_u64().unwrap()).sum();
        let leds = drawing["leds"].as_array().unwrap();
        assert_eq!(leds.len() as u64, total, "{id}: one entry per LED");
        let [w, h] = [drawing["size_mm"][0].as_f64().unwrap(), drawing["size_mm"][1].as_f64().unwrap()];
        // The engine's device-space position of LED i is (x / w, y / h).
        for (l, p) in leds.iter().zip(device_space(&app, id).await) {
            let (x, y) = (l["x"].as_f64().unwrap(), l["y"].as_f64().unwrap());
            assert!((x / w - p[0]).abs() < 2e-4 && (y / h - p[1]).abs() < 2e-4, "{id}: {l} vs {p:?}");
        }
        let zones = drawing["zones"].as_array().unwrap();
        assert_eq!(zones.len(), d["zones"].as_array().unwrap().len(), "{id}");
        assert!(drawing["paths"].as_array().unwrap().iter().all(|p| p["d"].as_str().unwrap().starts_with('M')));
    }
    let aio = app.get("/api/devices/virtual:aio/drawing").await;
    assert_eq!(aio["screen"]["lcd"], "virtual_lcd:aio");
    assert_eq!(aio["product"]["variant"], "360 · stock fans");
    assert_eq!(aio["zones"][0]["product"], "lianli.galahad2_lcd.pump");
    let board = app.get("/api/devices/virtual:motherboard/drawing").await;
    assert_eq!(board["screen"]["lcd"], "virtual_lcd:motherboard");
    let hub = app.get("/api/devices/virtual:hub/drawing").await;
    assert_eq!(hub["zones"][0]["name"], "Port 1 · Fan 1");
    assert_eq!(hub["zones"][0]["product"], "lianli.sl_inf_120");
    // The SL-INF frame strip: LED 8 of a fan has its copy on the bottom strip.
    assert_eq!(hub["leds"][8]["copies"].as_array().unwrap().len(), 1);
    assert!(app.get("/api/devices/virtual:keyboard/drawing").await["leds"][0]["shape"] == "key");
    let (status, _) = app.call("GET", "/api/devices/virtual:none/drawing", None, &[]).await;
    assert_eq!(status, NOT_FOUND);
}

#[tokio::test]
async fn unknown_products_get_a_generic_drawing() {
    let app = TestApp::new("generic");
    let strip = VirtualDevice::new(
        "strip",
        "Strip",
        DeviceKind::LedStrip,
        vec![ZoneInfo::new("Strip", 60, ZoneLayout::Linear).resizable(1, 300)],
    );
    app.state.devices.adopt(Box::new(strip), &DeviceSettings::default());
    app.state.rebuild_engine();
    let d = app.get("/api/devices/virtual:strip/drawing").await;
    assert_eq!(d["exact"], false);
    assert_eq!(d["product"]["id"], "generic.led_strip");
    assert_eq!(d["product"]["variant"], "60 LEDs");
    assert_eq!(d["size_mm"], json!([1000.0, 12.0]), "60 LEDs per metre");
    assert_eq!(d["screen"], Value::Null);
    let space = device_space(&app, "virtual:strip").await;
    assert!((d["leds"][0]["x"].as_f64().unwrap() / 1000.0 - space[0][0]).abs() < 1e-4);
    // Placed at true size: 1 m is 62.5 canvas units.
    let view = app.device("virtual:strip").await;
    assert_eq!(view["placement"]["w"], 62.5);
    assert_eq!(view["setup"], Value::Null);
}

/// A fan hub Candela has no drawing of (a UNI HUB SL, an NZXT controller) is drawn
/// as its fans in rows, one per port, every LED where the engine puts it, and
/// starts split into its rows on the layout.
#[tokio::test]
async fn a_fan_hub_without_a_drawing_shows_its_fans_in_rows() {
    let app = TestApp::new("fan-rows");
    let zones = [(1, 1), (1, 2), (2, 1)]
        .iter()
        .map(|(p, f)| ZoneInfo::new(format!("Port {p} · Fan {f}"), 16, ZoneLayout::Ring))
        .collect();
    let hub = VirtualDevice::new("plainhub", "Plain hub", DeviceKind::Fan, zones);
    app.state.devices.adopt(Box::new(hub), &DeviceSettings::default());
    app.state.rebuild_engine();
    let d = app.get("/api/devices/virtual:plainhub/drawing").await;
    assert_eq!(d["product"]["id"], "generic.fan_rows");
    assert_eq!(d["exact"], false);
    assert_eq!(d["product"]["variant"], "3 fans in 2 rows");
    let groups: Vec<&str> = d["groups"].as_array().unwrap().iter().map(|g| g["name"].as_str().unwrap()).collect();
    assert_eq!(groups, ["Port 1", "Port 2"]);
    let [w, h] = [d["size_mm"][0].as_f64().unwrap(), d["size_mm"][1].as_f64().unwrap()];
    assert_eq!([w, h], [240.0, 264.0]);
    let leds = d["leds"].as_array().unwrap();
    let space = device_space(&app, "virtual:plainhub").await;
    assert_eq!(leds.len(), space.len());
    for (l, p) in leds.iter().zip(&space) {
        let (x, y) = (l["x"].as_f64().unwrap(), l["y"].as_f64().unwrap());
        assert!((x / w - p[0]).abs() < 2e-4 && (y / h - p[1]).abs() < 2e-4, "{l} vs {p:?}");
    }
    let view = app.device("virtual:plainhub").await;
    assert!((view["placement"]["w"].as_f64().unwrap() - 240.0 / 16.0).abs() < 1e-3, "placed at its fans' size");
    assert!(view["zones"][2]["rect"].is_array(), "the zones sit in their fans");
    let parts: Vec<&str> = view["parts"].as_array().unwrap().iter().map(|p| p["group"].as_str().unwrap()).collect();
    assert_eq!(parts, ["Port 1", "Port 2"], "each row can be moved on its own");
}

#[tokio::test]
async fn devices_start_at_true_relative_size() {
    let app = TestApp::new("sizes");
    let ram = app.device("virtual:ram1").await;
    let p = &ram["placement"];
    // The sticks' top edges drawn upright in four slots 9.5 mm apart: 7.7 mm thick,
    // 135.9 mm long.
    assert!((p["w"].as_f64().unwrap() - (3.0 * 9.5 + 7.7) / 16.0).abs() < 1e-3, "{p}");
    assert!((p["h"].as_f64().unwrap() - 135.9 / 16.0).abs() < 1e-3, "{p}");
    assert_eq!(p["rotation"].as_f64().unwrap(), 0.0);
    let hub = app.device("virtual:hub").await;
    assert!((hub["placement"]["w"].as_f64().unwrap() - 3.0 * 122.1 / 16.0).abs() < 1e-3);
    let keyboard = app.device("virtual:keyboard").await;
    assert!((keyboard["placement"]["w"].as_f64().unwrap() - 446.0 / 16.0).abs() < 1e-3);
}

#[tokio::test]
async fn options_are_grouped_for_the_device_menus() {
    let app = TestApp::new("groups");
    let ram = app.device("virtual:ram1").await;
    let keys: Vec<&str> = ram["options"].as_array().unwrap().iter().map(|o| o["key"].as_str().unwrap()).collect();
    assert_eq!(keys, ["s1_fitted", "s1_reverse", "s2_fitted", "s2_reverse"]);
    assert!(ram["options"].as_array().unwrap().iter().all(|o| o["group"] == "layout"));
    let aio = app.device("virtual:aio").await;
    assert!(aio["options"].as_array().unwrap().iter().all(|o| o["group"] == "layout"));
    let hub = app.device("virtual:hub").await;
    assert_eq!(hub["options"][0]["key"], "fans_1");
    assert_eq!(hub["options"][0]["group"], "layout");

    // A physical option changes the zones and the drawing, and bumps the generation.
    let before = app.get("/api/status").await["layout_gen"].as_u64().unwrap();
    let (status, v) = app
        .send("PATCH", "/api/devices/virtual:ram1", json!({ "options": { "s1_fitted": false } }))
        .await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["zones"][0]["led_count"], 0);
    assert_eq!(v["zones"][1]["led_count"], 11, "only that stick");
    let after = app.get("/api/status").await["layout_gen"].as_u64().unwrap();
    assert!(after > before);
    let d = app.get("/api/devices/virtual:ram1/drawing").await;
    assert_eq!(d["product"]["variant"], "2 sticks in 4 slots · 11 LEDs");
    assert_eq!(d["gen"], after);

    // Options without a group leave the field out.
    app.state.devices.adopt(Box::new(Hub::new()), &DeviceSettings::default());
    let test_hub = app.device("virtual:test_hub").await;
    assert!(test_hub["options"][0].get("group").is_none());
}

#[tokio::test]
async fn the_memory_slots_set_the_order_of_the_sticks_and_are_saved() {
    let app = TestApp::new("memslots");
    let uri = "/api/devices/virtual:ram1/setup";
    assert_eq!(app.device("virtual:ram1").await["setup"], "memory_slots");
    let setup = app.get(uri).await;
    assert_eq!(setup["value"], json!({ "slots": 4, "rotation": 0, "sticks": { "s1": 2, "s2": 4 } }));
    assert_eq!(setup["limits"]["max_slots"], 16);
    assert_eq!(setup["limits"]["sticks"][1]["name"], "Stick 2");

    // Stick 2 in the first of eight slots, the drawing lying down.
    let (status, v) = app.send("PUT", uri, json!({ "slots": 8, "rotation": 90, "sticks": { "s1": 5, "s2": 1 } })).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["zones"][0]["name"], "Stick 2", "zones follow the slots");
    let saved = lock(&app.state.config).device("virtual:ram1").setup.unwrap();
    assert_eq!(saved["sticks"], json!({ "s1": 5, "s2": 1 }));
    let d = app.get("/api/devices/virtual:ram1/drawing").await;
    assert_eq!(d["size_mm"][0], 135.9, "lying down");

    // Two sticks in one slot: refused, nothing changes.
    let (status, _) = app.send("PUT", uri, json!({ "sticks": { "s1": 3, "s2": 3 } })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(app.get(uri).await["value"]["slots"], 8);
}

#[tokio::test]
async fn the_ls100_setup_is_checked_applied_saved_and_restored() {
    let app = TestApp::new("ls100");
    let uri = "/api/devices/virtual:ls100/setup";
    assert_eq!(app.device("virtual:ls100").await["setup"], "monitor_backlight");
    let setup = app.get(uri).await;
    assert_eq!(setup["kind"], "monitor_backlight");
    assert_eq!(setup["value"]["channels"][0]["mode"], "strips");
    assert_eq!(setup["value"]["channels"][0]["monitor"], json!({ "diagonal_in": 34.0, "aspect": [43, 18] }));
    assert_eq!(setup["limits"]["channel_leds"], 138);
    assert_eq!(setup["limits"]["total_leds"], 192);
    assert_eq!(setup["limits"]["strip_lengths_mm"], json!([250, 350, 450, 1400]));
    assert_eq!(setup["warnings"], json!([]), "the demo's strips fit its monitor");
    let (status, _) = app.call("GET", "/api/devices/virtual:keyboard/setup", None, &[]).await;
    assert_eq!(status, NOT_FOUND);

    // iCUE's ultrawide preset on the same 34" 43:18: 900 mm on edges 797 mm long, allowed and said.
    let ultrawide = json!({ "value": { "channels": [
        { "mode": "ultrawide", "monitor": { "diagonal_in": 34, "aspect": [43, 18] }, "direction": "clockwise" },
        { "mode": "none", "direction": "clockwise" } ], "fit": "physical" } });
    let (status, v) = app.send("PUT", uri, ultrawide).await;
    assert_eq!(status, OK, "{v}");
    let setup = app.get(uri).await;
    assert_eq!(setup["warnings"].as_array().unwrap().len(), 2, "{setup}");
    let (status, _) = app.call("GET", "/api/devices/virtual:keyboard/setup", None, &[]).await;
    assert_eq!(status, NOT_FOUND);

    // The starter kit around a 27" 16:9, counter-clockwise.
    let before = app.get("/api/status").await["layout_gen"].as_u64().unwrap();
    let single = json!({ "value": { "channels": [
        { "mode": "single", "monitor": { "diagonal_in": 27, "aspect": [16, 9] }, "direction": "counterclockwise" },
        { "mode": "none", "direction": "clockwise" } ], "fit": "physical" } });
    let (status, v) = app.send("PUT", uri, single).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["id"], "virtual:ls100", "the device view");
    assert_eq!(v["zones"][0]["led_count"], 84);
    assert_eq!(v["zones"][0]["name"], "Lighting Channel 1");
    assert!(app.get("/api/status").await["layout_gen"].as_u64().unwrap() > before);
    let saved = lock(&app.state.config).device("virtual:ls100").setup.unwrap();
    assert_eq!(saved["channels"][0]["direction"], "counterclockwise");
    assert_eq!(saved["channels"][0]["strips"].as_array().unwrap().len(), 4, "derived from the preset");

    // The edge map: research's worked example (counter-clockwise from the bottom-right).
    let map = app.get("/api/devices/virtual:ls100/edge_map").await;
    assert_eq!(map["unmapped"], "off");
    let entries = map["map"].as_array().unwrap();
    assert_eq!(entries.len(), 4);
    let e = |i: usize| &entries[i];
    assert_eq!((e(0)["edge"].clone(), e(0)["first"].clone(), e(0)["count"].clone()), (json!("right"), json!(0), json!(15)));
    assert!((e(0)["start"].as_f64().unwrap() - 0.847).abs() < 0.002);
    assert_eq!((e(1)["edge"].clone(), e(1)["first"].clone()), (json!("top"), json!(15)));
    assert!((e(1)["start"].as_f64().unwrap() - 0.863).abs() < 0.002 && (e(1)["end"].as_f64().unwrap() - 0.138).abs() < 0.002);
    assert_eq!(e(3)["device"], "virtual:ls100");
    assert_eq!(map["monitors"][0]["name"], "Lighting Channel 1");
    let (status, _) = app.call("GET", "/api/devices/virtual:mouse/edge_map", None, &[]).await;
    assert_eq!(status, NOT_FOUND);

    // Over the controller's 192 LEDs: 400 and nothing changes; a bare value works too.
    let too_many = json!({ "channels": [ { "mode": "dual", "direction": "clockwise" },
                                        { "mode": "single", "direction": "clockwise" } ] });
    let (status, v) = app.send("PUT", uri, too_many).await;
    assert_eq!(status, BAD);
    assert!(v["error"].as_str().unwrap().contains("192"), "{v}");
    assert_eq!(app.device("virtual:ls100").await["zones"][0]["led_count"], 84);
    let (status, _) = app.send("PUT", "/api/devices/virtual:keyboard/setup", json!({ "value": {} })).await;
    assert_eq!(status, NOT_FOUND);

    // Applied again when the device is opened.
    let st = Arc::clone(&app.state);
    tokio::task::spawn_blocking(move || st.rescan()).await.unwrap();
    let setup = app.get(uri).await;
    assert_eq!(setup["value"]["channels"][0]["mode"], "single");
    assert_eq!(setup["value"]["channels"][0]["direction"], "counterclockwise");
    assert!(setup["warnings"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn ambience_layers_in_every_profile_follow_a_new_ls100_setup() {
    let app = TestApp::new("ls100-follow");
    let uri = "/api/devices/virtual:ls100/setup";
    let setup = |direction: &str| json!({ "value": { "channels": [
        { "mode": "single", "monitor": { "diagonal_in": 27, "aspect": [16, 9] }, "direction": direction },
        { "mode": "none", "direction": "clockwise" } ], "fit": "physical" } });
    assert_eq!(app.send("PUT", uri, setup("clockwise")).await.0, OK);
    // "Use for screen ambience": a layer with the setup's map, here and in another profile.
    let map = app.get("/api/devices/virtual:ls100/edge_map").await["monitors"][0]["map"].clone();
    assert_eq!(map[0]["edge"], "left");
    let own = json!({ "layers": [{ "effect": { "type": "screen_ambience", "map": map, "unmapped": "off" } }] });
    assert_eq!(app.send("PUT", "/api/devices/virtual:ls100/scene", own).await.0, OK);
    let scene = lock(&app.state.engine).scene().clone();
    lock(&app.state.config).profiles.insert("Evening".into(), scene);

    // Turned round, as when the colours were mirrored.
    assert_eq!(app.send("PUT", uri, setup("counterclockwise")).await.0, OK);
    let first = |scene: Value| scene["devices"]["virtual:ls100"]["layers"][0]["effect"]["map"][0].clone();
    let running = first(app.get("/api/scene").await);
    assert_eq!((running["edge"].clone(), running["first"].clone()), (json!("right"), json!(0)));
    assert!((running["start"].as_f64().unwrap() - 0.847).abs() < 0.002, "{running}");
    let evening = serde_json::to_value(&lock(&app.state.config).profiles["Evening"]).unwrap();
    assert_eq!(first(evening)["edge"], "right", "the other profile too");
}

#[tokio::test]
async fn highlights_override_one_device_for_a_while() {
    let app = TestApp::new("highlight");
    let uri = "/api/devices/virtual:aio/highlight";
    let walk = json!({ "ranges": [ { "start": 2, "count": 1, "color": "#ffffff" },
                                   { "start": 12, "count": 24, "color": "#FF0000" } ],
                       "fill": "#000000", "ms": 1500 });
    let (status, v) = app.send("POST", uri, walk).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v, json!({ "ok": true }));
    let s = &app.state;
    let frame = |id: &str| {
        let mut engine = lock(&s.engine);
        engine.render(s.now_s(), 0.016, &SignalBus::new());
        let index = engine.devices().iter().position(|d| d.id == id).unwrap();
        let mut out = Vec::new();
        engine.device_frame(index, &mut out);
        out
    };
    let out = frame("virtual:aio");
    assert_eq!(out.len(), 36);
    assert_eq!(out[2], Rgb::WHITE);
    assert_eq!((out[0], out[11]), (Rgb::BLACK, Rgb::BLACK));
    assert!(out[12..].iter().all(|c| *c == Rgb::new(255, 0, 0)));

    // Identify: no ranges, white; a new call replaces the old one.
    let (status, _) = app.send("POST", uri, json!({ "fill": "#ffffff", "ms": 800 })).await;
    assert_eq!(status, OK);
    assert!(frame("virtual:aio").iter().all(|c| *c == Rgb::WHITE));
    // `ms: 0` ends it.
    assert_eq!(app.send("POST", uri, json!({ "ms": 0 })).await.0, OK);
    assert!(lock(&s.engine).highlight("virtual:aio").is_none());

    for bad in [
        json!({ "ms": 10001 }),
        json!({ "ranges": [ { "start": 30, "count": 7, "color": "#ffffff" } ] }),
        json!({ "ranges": [ { "start": 0, "color": "white" } ] }),
        json!({ "fill": "#12345" }),
    ] {
        let (status, v) = app.send("POST", uri, bad.clone()).await;
        assert_eq!(status, BAD, "{bad}: {v}");
    }
    let (status, _) = app.send("POST", "/api/devices/virtual:none/highlight", json!({})).await;
    assert_eq!(status, NOT_FOUND);
}

/// "Detect connected devices": the device list says how each device takes part,
/// `POST …/detect` returns what the device reads (the demo answers as the real
/// drivers do), and a device that can't tell or isn't there says so. Then the
/// requests the step-by-step setup makes on an ARGB header: made as long as it can
/// be, its last LED lit, set back.
#[tokio::test]
async fn detect_connected_devices_reads_the_report_and_a_header_is_lit_step_by_step() {
    let app = TestApp::new("detect");
    let detection = |d: Value| d["detection"].clone();
    assert_eq!(detection(app.device("virtual:motherboard").await), json!({ "reads": true, "guided": true }));
    assert_eq!(detection(app.device("virtual:wireless").await), json!({ "reads": true, "guided": false }));
    assert_eq!(detection(app.device("virtual:hub").await), json!({ "reads": false, "guided": false }));

    app.wait_state("virtual:wireless", "running").await;
    let (status, found) = app.send("POST", "/api/devices/virtual:wireless/detect", json!({})).await;
    assert_eq!(status, OK, "{found}");
    assert_eq!(found["channels"][0]["devices"], json!([{ "name": "UNI FAN SL-INF Wireless", "leds": 44, "count": 3 }]));
    assert_eq!(found["fans"], json!([{ "name": "Fans", "found": "fan", "count": 3 }]));
    let (status, v) = app.send("POST", "/api/devices/virtual:hub/detect", json!({})).await;
    assert_eq!(status, BAD, "{v}");
    assert!(v["error"].as_str().unwrap().contains("can't tell"), "{v}");
    assert_eq!(app.send("POST", "/api/devices/virtual:gone/detect", json!({})).await.0, NOT_FOUND);

    // The board's ARGB headers can't tell what is on them.
    app.wait_state("virtual:motherboard", "running").await;
    let (status, found) = app.send("POST", "/api/devices/virtual:motherboard/detect", json!({})).await;
    assert_eq!(status, OK, "{found}");
    let board = app.device("virtual:motherboard").await;
    let zones = board["zones"].as_array().unwrap();
    let header = zones.iter().position(|z| z["resizable"].is_array()).unwrap();
    let channels = found["channels"].as_array().unwrap();
    assert!(channels.iter().any(|c| c["name"] == zones[header]["name"] && c["unknown"] == true), "{found}");
    let max = zones[header]["resizable"][1].as_u64().unwrap();
    let uri = format!("/api/devices/virtual:motherboard/zones/{header}");
    let (status, v) = app.send("POST", &uri, json!({ "led_count": max })).await;
    assert_eq!(status, OK, "{v}");
    let start: u64 = v["zones"].as_array().unwrap()[..header].iter().map(|z| z["led_count"].as_u64().unwrap()).sum();
    let last = json!({ "ranges": [{ "start": start + max - 1, "count": 1, "color": "#ffffff" }],
                       "fill": "#000000", "ms": 10000 });
    let (status, v) = app.send("POST", "/api/devices/virtual:motherboard/highlight", last).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(app.send("POST", "/api/devices/virtual:motherboard/highlight", json!({ "ms": 0 })).await.0, OK);
    let (status, v) = app.send("POST", &uri, json!({ "led_count": 0 })).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["zones"][header]["led_count"], 0);
}

/// Parts on a motherboard's ARGB headers (the shared channel setup): offered from
/// every maker, checked against the board's limits, applied, saved in place of the
/// zone sizes, and restored when the board is opened again.
#[tokio::test]
async fn parts_on_the_boards_headers_are_checked_applied_saved_and_restored() {
    let app = TestApp::new("shared-parts");
    let id = "virtual:motherboard";
    let uri = "/api/devices/virtual:motherboard/setup";
    assert_eq!(app.device(id).await["setup"], "led_channels");
    let setup = app.get(uri).await;
    assert_eq!(setup["kind"], "led_channels");
    assert_eq!(setup["limits"]["channel_leds"], 120);
    assert_eq!(setup["limits"]["total_leds"], 500);
    let layouts: Vec<&str> = setup["limits"]["layouts"].as_array().unwrap().iter().map(|l| l["id"].as_str().unwrap()).collect();
    assert!(layouts.contains(&"corsair.rgb.ql120") && layouts.contains(&"generic.argb.fan120_8"), "{layouts:?}");
    assert!(!layouts.iter().any(|l| l.starts_with("corsair.icue_link.")), "iCUE LINK parts aren't plain ARGB");
    app.wait_state(id, "running").await;

    // A size set by hand first, saved as before.
    let (status, v) = app.send("POST", "/api/devices/virtual:motherboard/zones/2", json!({ "led_count": 30 })).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(lock(&app.state.config).device(id).zone_sizes.get(&2), Some(&30));

    // Two QL120s and a generic fan spun by the hub's port 1, then the 30 LEDs.
    let parts = json!({ "channels": [
        { "devices": [{ "component": "corsair.rgb.ql120", "count": 2 }, { "component": "generic.argb.fan120_8", "fan": "virtual:hub/port1" }] },
        {},
        { "devices": [{ "leds": 30 }] } ] });
    let (status, v) = app.send("PUT", uri, parts.clone()).await;
    assert_eq!(status, OK, "{v}");
    let names: Vec<&str> = v["zones"].as_array().unwrap().iter().map(|z| z["name"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        [
            "ADD_GEN2_12 · plug 1 · 1 · QL120 RGB",
            "ADD_GEN2_12 · plug 1 · 2 · QL120 RGB",
            "ADD_GEN2_12 · plug 1 · 3 · ARGB fan 120 mm, 8 LEDs",
            "ADD_GEN2_12 · plug 2",
            "ADD_GEN2_3",
            "ADD_GEN2_4"
        ]
    );
    let total: u64 = v["zones"].as_array().unwrap().iter().map(|z| z["led_count"].as_u64().unwrap()).sum();
    assert_eq!(total, 2 * 34 + 8 + 30);
    let saved = lock(&app.state.config).device(id);
    assert_eq!(saved.setup.as_ref().unwrap()["channels"][0]["devices"][1]["fan"], "virtual:hub/port1");
    assert!(saved.zone_sizes.is_empty(), "the setup sets the LED counts now");
    let drawing = app.get("/api/devices/virtual:motherboard/drawing").await;
    assert_eq!(drawing["product"]["id"], "asus.rog_crosshair_x870e_extreme");
    assert_eq!(drawing["leds"].as_array().unwrap().len() as u64, total);

    // A fan that isn't there, a header over its 120: refused, nothing changes.
    let mut gone = parts.clone();
    gone["channels"][0]["devices"][1]["fan"] = json!("virtual:hub/port9");
    let (status, v) = app.send("PUT", uri, gone).await;
    assert_eq!(status, BAD);
    assert!(v["error"].as_str().unwrap().contains("no fan virtual:hub/port9"), "{v}");
    let (status, v) = app.send("PUT", uri, json!({ "channels": [{ "devices": [{ "component": "corsair.rgb.ql120", "count": 4 }] }] })).await;
    assert_eq!(status, BAD);
    assert!(v["error"].as_str().unwrap().contains("136 LEDs: 16 over the 120"), "{v}");
    assert_eq!(app.device(id).await["zones"].as_array().unwrap().len(), 6);

    // Opened again: the same zones.
    let st = Arc::clone(&app.state);
    tokio::task::spawn_blocking(move || st.rescan()).await.unwrap();
    let again: Vec<String> =
        app.device(id).await["zones"].as_array().unwrap().iter().map(|z| z["name"].as_str().unwrap().to_string()).collect();
    assert_eq!(again, names);
}

/// Settings saved before the setup was shared: a Lighting Node's `corsair_channels`
/// value (the same shape) and a board's zone sizes restore the same zones.
#[tokio::test]
async fn settings_saved_before_parts_were_shared_restore_the_same_zones() {
    let app = TestApp::made("shared-parts-old", |state| {
        let mut cfg = lock(&state.config);
        let board = cfg.devices.entry("virtual:motherboard".into()).or_default();
        board.zone_sizes.insert(0, 12);
        board.zone_sizes.insert(3, 40);
    });
    let zones = app.device("virtual:motherboard").await["zones"].clone();
    let sizes: Vec<(&str, u64, bool)> = zones
        .as_array()
        .unwrap()
        .iter()
        .map(|z| (z["name"].as_str().unwrap(), z["led_count"].as_u64().unwrap(), z["resizable"].is_array()))
        .collect();
    assert_eq!(sizes, [("ADD_GEN2_12 · plug 1", 12, true), ("ADD_GEN2_12 · plug 2", 0, true), ("ADD_GEN2_3", 0, true), ("ADD_GEN2_4", 40, true)]);
    let setup = app.get("/api/devices/virtual:motherboard/setup").await;
    assert_eq!(setup["value"]["channels"][3], json!({ "devices": [{ "leds": 40 }] }), "shown as a plain run");

    // A value saved as a Commander PRO's `corsair_channels`, on the board.
    let old = json!({ "channels": [{ "devices": [{ "component": "corsair.rgb.ll120", "count": 2, "leds": 16 }, { "leds": 10 }] }] });
    let app = TestApp::made("shared-parts-old2", |state| {
        lock(&state.config).devices.entry("virtual:motherboard".into()).or_default().setup = Some(old.clone());
    });
    let v = app.device("virtual:motherboard").await;
    let first: Vec<(&str, u64)> =
        v["zones"].as_array().unwrap()[..3].iter().map(|z| (z["name"].as_str().unwrap(), z["led_count"].as_u64().unwrap())).collect();
    assert_eq!(
        first,
        [("ADD_GEN2_12 · plug 1 · 1 · LL120 RGB", 16), ("ADD_GEN2_12 · plug 1 · 2 · LL120 RGB", 16), ("ADD_GEN2_12 · plug 1 · 3 · LED strip (10 LEDs)", 10)]
    );
    // Checked against the board's limits while it isn't running.
    let (status, _) = app.send("PATCH", "/api/devices/virtual:motherboard", json!({ "enabled": false })).await;
    assert_eq!(status, OK);
    let (status, v) = app
        .send("PUT", "/api/devices/virtual:motherboard/setup", json!({ "channels": [{ "devices": [{ "leds": 121 }] }] }))
        .await;
    assert_eq!(status, BAD, "{v}");
    assert!(v["error"].as_str().unwrap().contains("1 over the 120"), "{v}");
}

/// A user's component on a board's header: changed, the board is opened again and
/// its zones follow the new layout.
#[tokio::test]
async fn a_changed_component_reopens_the_board_that_uses_it() {
    let app = TestApp::new("shared-parts-component");
    let fan = |leds: u16| {
        json!({
            "id": "user.shared_parts_fan", "name": "My ARGB fan", "vendor": "Someone", "size_mm": [120, 120],
            "groups": [ { "name": "Ring", "shape": "ring", "count": leds, "center": [60, 60], "radius": 50 } ],
            "fits": ["argb"]
        })
    };
    let (status, v) = app.call("PUT", "/api/components/user.shared_parts_fan", Some(fan(12)), &[]).await;
    assert_eq!(status, OK, "{v}");
    let uri = "/api/devices/virtual:motherboard/setup";
    let (status, v) = app.send("PUT", uri, json!({ "channels": [{ "devices": [{ "component": "user.shared_parts_fan", "count": 2 }] }] })).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["zones"][0]["led_count"], 12);
    assert_eq!(v["zones"][0]["name"], "ADD_GEN2_12 · plug 1 · 1 · My ARGB fan");
    let (status, v) = app.call("PUT", "/api/components/user.shared_parts_fan", Some(fan(16)), &[]).await;
    assert_eq!(status, OK, "{v}");
    let zones = app.device("virtual:motherboard").await["zones"].clone();
    assert_eq!((zones[0]["led_count"].clone(), zones[1]["led_count"].clone()), (json!(16), json!(16)), "{zones}");
    assert_eq!(app.get(uri).await["value"]["channels"][0]["devices"][0]["leds"], 16);
    let _ = app.call("DELETE", "/api/components/user.shared_parts_fan", None, &[]).await;
}

/// `GET /api/parts`: the same for every port, kept by the browser until it changes.
#[tokio::test]
async fn the_parts_list_is_whole_and_sent_once() {
    use axum::body::Body;
    use axum::http::{Request, header};
    use tower::ServiceExt;
    let app = TestApp::new("parts-list");
    let ask = |etag: Option<String>| {
        let mut req = Request::builder().uri("/api/parts").header("host", "127.0.0.1:7733");
        if let Some(e) = etag {
            req = req.header(header::IF_NONE_MATCH, e);
        }
        let mut req = req.body(Body::empty()).unwrap();
        super::peer(&mut req, super::LOOPBACK);
        crate::web::router(Arc::clone(&app.state)).oneshot(req)
    };
    let first = ask(None).await.unwrap();
    assert_eq!(first.status(), OK);
    let etag = first.headers()[header::ETAG].to_str().unwrap().to_string();
    let body = axum::body::to_bytes(first.into_body(), 1 << 20).await.unwrap();
    let v: Value = serde_json::from_slice(&body).unwrap();
    let brands: std::collections::BTreeSet<&str> = v["parts"].as_array().unwrap().iter().map(|p| p["brand"].as_str().unwrap()).collect();
    for b in ["Corsair", "Lian Li", "NZXT", "Arctic", "be quiet!", "Generic"] {
        assert!(brands.contains(b), "{b}: {brands:?}");
    }
    let again = ask(Some(etag.clone())).await.unwrap();
    assert_eq!((again.status().as_u16(), again.headers()[header::ETAG].to_str().unwrap()), (304, etag.as_str()));
    assert!(axum::body::to_bytes(again.into_body(), 1 << 20).await.unwrap().is_empty());
    assert_eq!(ask(Some("\"other\"".into())).await.unwrap().status(), OK);
}

/// A new part, a turned one and a universal one on a header: kept as sent, and shown
/// where they say. What a port has left, and what doesn't fit it.
#[tokio::test]
async fn ports_take_turned_and_universal_parts_and_say_what_is_left() {
    let app = TestApp::new("ports");
    let id = "virtual:motherboard";
    app.wait_state(id, "running").await;
    let uri = "/api/devices/virtual:motherboard/setup";
    let devices = json!([
        { "component": "lianli.al_120", "count": 1, "leds": 12, "turn": 270 },
        { "component": "nzxt.f120_rgb", "count": 1, "leds": 18, "mirror": true },
        { "component": "generic.universal", "count": 2, "leds": 9,
          "universal": { "kind": "fan", "size_mm": 140, "shape": "centre", "start_deg": 30, "clockwise": false, "name": "Rear" } }
    ]);
    let (status, v) = app.send("PUT", uri, json!({ "channels": [{ "devices": devices }] })).await;
    assert_eq!(status, OK, "{v}");
    let zones: Vec<(&str, u64)> =
        v["zones"].as_array().unwrap()[..4].iter().map(|z| (z["name"].as_str().unwrap().rsplit(" · ").next().unwrap(), z["led_count"].as_u64().unwrap())).collect();
    assert_eq!(zones, [("UNI FAN AL 120", 12), ("F120 RGB (2021)", 18), ("Rear", 9), ("Rear", 9)]);
    assert_eq!(app.get(uri).await["value"]["channels"][0]["devices"], devices);
    let ports = app.get("/api/devices/virtual:motherboard/ports").await;
    let p = &ports["ports"][0];
    assert_eq!((p["used"].as_u64(), p["free"].as_u64(), p["max_leds"].as_u64()), (Some(48), Some(72), Some(120)));
    assert_eq!((ports["total_leds"].as_u64(), ports["used_leds"].as_u64(), ports["plug"].as_str()), (Some(500), Some(48), Some("argb")));
    assert_eq!(ports["adapters"]["lianli"], "Needs Lian Li's ARGB adapter");
    assert_eq!((p["unfit"].clone(), p["count"].clone()), (json!({}), json!({ "can": true, "max": 120, "reason": null })));
    assert_eq!(app.call("GET", "/api/devices/virtual:mouse/ports", None, &[]).await.0, StatusCode::NOT_FOUND);
    // Hostile values end as an error, and change nothing.
    for bad in [
        json!([{ "component": "lianli.al_120", "turn": 91 }]),
        json!([{ "component": "generic.universal", "leds": 65535, "universal": {} }]),
        json!([{ "component": "generic.universal", "leds": 4, "universal": { "name": "x".repeat(4000) } }]),
        json!([{ "component": "generic.universal", "leds": 4, "universal": { "kind": "strip", "length_mm": 65535 } }]),
        json!([{ "component": "nzxt.f120_rgb", "count": 255 }]),
        json!(vec![json!({ "leds": 1 }); 500]),
    ] {
        let (status, v) = app.send("PUT", uri, json!({ "channels": [{ "devices": bad }] })).await;
        assert_eq!(status, BAD, "{v}");
    }
    assert_eq!(app.get(uri).await["value"]["channels"][0]["devices"], devices);
}

/// Counting a port's LEDs over HTTP: from the first call to the stop, nothing the
/// service knows or saves of the device changes.
#[tokio::test]
async fn counting_a_ports_leds_saves_nothing() {
    let app = TestApp::new("ports-count");
    let id = "virtual:motherboard";
    app.wait_state(id, "running").await;
    let ports = "/api/devices/virtual:motherboard/ports";
    let uri = "/api/devices/virtual:motherboard/ports/1/count";
    let look = async || {
        let d = app.device(id).await;
        (d["zones"].clone(), app.get("/api/devices/virtual:motherboard/setup").await, app.get("/api/devices/virtual:motherboard/drawing").await["leds"].clone())
    };
    let before = look().await;
    let saved = lock(&app.state.config).clone();
    let (status, v) = app.send("POST", uri, json!({ "leds": 5 })).await;
    assert_eq!((status, v), (OK, json!({ "port": 1, "leds": 5, "max": 120, "ends_in_s": 120 })));
    let v = app.get(ports).await;
    assert_eq!((v["counting"]["port"].as_u64(), v["counting"]["leds"].as_u64()), (Some(1), Some(5)));
    assert_eq!(look().await, before);
    for (uri, leds) in [(uri, 121), ("/api/devices/virtual:motherboard/ports/4/count", 1), ("/api/devices/virtual:mouse/ports/0/count", 1)] {
        assert!(app.send("POST", uri, json!({ "leds": leds })).await.0.is_client_error(), "{uri} {leds}");
    }
    assert!(app.send("POST", uri, json!({ "leds": -1 })).await.0.is_client_error());
    assert_eq!(app.send("POST", uri, json!({ "leds": 0 })).await.0, OK);
    assert_eq!(app.get(ports).await["counting"], Value::Null);
    assert_eq!(app.send("POST", uri, json!({ "leds": 2 })).await.0, OK);
    assert_eq!(app.call("DELETE", uri, None, &[]).await.0, OK);
    assert_eq!(app.get(ports).await["counting"], Value::Null);
    assert_eq!(look().await, before);
    assert_eq!(lock(&app.state.config).device(id), saved.device(id));
}

#[tokio::test]
async fn a_device_says_only_what_its_driver_states() {
    let app = TestApp::new("facts");
    let devices = app.get("/api/devices").await;
    let facts = |id: &str| devices.as_array().unwrap().iter().find(|d| d["id"] == id).unwrap()["facts"].clone();
    // The made-up cooler reads no coolant, and nothing tells how the made-up wireless
    // fans or mouse hang on the PC: nothing is said of it.
    for d in devices.as_array().unwrap() {
        assert_eq!(d["facts"]["coolant"], false, "{}", d["id"]);
        assert!(d["facts"]["link"].is_null(), "{}", d["id"]);
        assert_eq!(d["facts"]["firmware"], "never", "{}", d["id"]);
    }
    // Settings the mouse keeps itself, keys the keyboard keeps: written when asked.
    assert_eq!(facts("virtual:mouse")["memory"], "when_asked");
    assert_eq!(facts("virtual:keyboard")["memory"], "when_asked");
    assert_eq!(facts("virtual:hub")["memory"], "never");
}
