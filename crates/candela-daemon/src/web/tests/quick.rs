//! Quick control over HTTP: lighting, brightness, profiles and the cooling
//! profile, as hotkeys, the Stream Deck and Home Assistant use them.

use super::{BAD, FORBIDDEN, NOT_FOUND, OK, TestApp};
use crate::state::lock;
use axum::http::StatusCode;
use candela_core::SceneSpec;
use serde_json::{Value, json};

const PORT1: &str = "/api/fans/virtual%3Ahub/port1";

async fn act(app: &TestApp, body: serde_json::Value) -> serde_json::Value {
    let (status, v) = app.send("POST", "/api/quick", body.clone()).await;
    assert_eq!(status, OK, "{body}: {v}");
    v
}

#[tokio::test]
async fn lighting_goes_off_and_comes_back_at_its_brightness() {
    let app = TestApp::new("quick-lighting");
    let v = act(&app, json!({"action": "brightness", "value": 0.6})).await;
    assert_eq!((v["lighting"].clone(), v["brightness"].as_f64().map(|b| (b * 100.0).round())), (json!(true), Some(60.0)));
    let v = act(&app, json!({"action": "lighting_toggle"})).await;
    assert_eq!(v["lighting"], false);
    assert_eq!(v["brightness"], 0.0);
    assert_eq!(lock(&app.state.engine).master_brightness(), 0.0);
    // On again: the brightness from before, which is saved.
    let v = act(&app, json!({"action": "lighting_on"})).await;
    assert_eq!((v["brightness"].as_f64().unwrap() * 100.0).round(), 60.0);
    let saved = crate::config::Config::load(&app.dir.join("config.json")).unwrap();
    assert!((saved.brightness - 0.6).abs() < 1e-6);
    // "On" while on changes nothing.
    act(&app, json!({"action": "brightness", "value": 0.3})).await;
    let v = act(&app, json!({"action": "lighting_on"})).await;
    assert_eq!((v["brightness"].as_f64().unwrap() * 100.0).round(), 30.0);
    // Off through Settings is remembered too.
    let (status, _) = app.send("PATCH", "/api/settings", json!({"brightness": 0})).await;
    assert_eq!(status, OK);
    let v = act(&app, json!({"action": "lighting_toggle"})).await;
    assert_eq!((v["brightness"].as_f64().unwrap() * 100.0).round(), 30.0);
}

#[tokio::test]
async fn brightness_steps_and_bad_values() {
    let app = TestApp::new("quick-steps");
    act(&app, json!({"action": "lighting_off"})).await;
    let v = act(&app, json!({"action": "brightness_up"})).await;
    assert_eq!((v["brightness"].as_f64().unwrap() * 100.0).round(), 10.0);
    act(&app, json!({"action": "brightness_down"})).await;
    let v = act(&app, json!({"action": "brightness_down"})).await;
    assert_eq!((v["brightness"].as_f64().unwrap() * 100.0).round(), 5.0);
    for bad in [json!({"action": "brightness", "value": 1.5}), json!({"action": "brightness", "value": -1})] {
        let (status, v) = app.send("POST", "/api/quick", bad).await;
        assert_eq!(status, BAD, "{v}");
    }
    let (status, _) = app.send("POST", "/api/quick", json!({"action": "explode"})).await;
    assert_eq!(status.as_u16(), 422);
}

#[tokio::test]
async fn profiles_go_round_and_can_be_chosen_by_name() {
    let app = TestApp::new("quick-profiles");
    {
        let mut cfg = lock(&app.state.config);
        cfg.profiles.clear();
        for name in ["Calm", "Gaming", "Work"] {
            cfg.profiles.insert(name.into(), SceneSpec::default());
        }
    }
    app.state.activate_profile("Calm").unwrap();
    let v = act(&app, json!({"action": "profile_next"})).await;
    assert_eq!(v["profile"], "Gaming");
    assert_eq!(v["profiles"], json!(["Calm", "Gaming", "Work"]));
    act(&app, json!({"action": "profile_next"})).await;
    let v = act(&app, json!({"action": "profile_next"})).await;
    assert_eq!(v["profile"], "Calm");
    let v = act(&app, json!({"action": "profile_previous"})).await;
    assert_eq!(v["profile"], "Work");
    assert_eq!(lock(&app.state.config).active_profile, "Work");
    let v = act(&app, json!({"action": "profile", "name": "Gaming"})).await;
    assert_eq!(v["profile"], "Gaming");
    let (status, _) = app.send("POST", "/api/quick", json!({"action": "profile", "name": "Nope"})).await;
    assert_eq!(status, NOT_FOUND);
}

#[tokio::test]
async fn the_cooling_profile_changes_only_channels_candela_runs() {
    let app = TestApp::new("quick-cooling");
    // Nothing controlled yet: nothing to change, and no profile to show.
    assert_eq!(app.get("/api/quick").await["cooling"], json!(null));
    let (status, v) = app.send("POST", "/api/quick", json!({"action": "cooling", "preset": "quiet"})).await;
    assert_eq!(status, NOT_FOUND, "{v}");
    assert!(v["error"].as_str().unwrap().contains("Cooling page"));
    let (status, v) = app.send("PUT", PORT1, json!({"mode": "fixed", "duty": 40})).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(app.get("/api/quick").await["cooling"], "custom");
    let v = act(&app, json!({"action": "cooling", "preset": "quiet"})).await;
    assert_eq!(v["cooling"], "quiet");
    {
        let cfg = lock(&app.state.config);
        let port1 = &cfg.fans["virtual:hub"]["port1"];
        assert_eq!(port1.mode, crate::fans::FanMode::Preset);
        assert_eq!(port1.preset.as_deref(), Some("quiet"));
        assert_eq!(port1.sensor.as_deref(), Some("cpu.temp"));
        // Channels Candela leaves alone stay so.
        assert!(!cfg.fans.get("virtual:aio").is_some_and(|m| m.contains_key("pump")));
    }
    let v = act(&app, json!({"action": "cooling_cycle"})).await;
    assert_eq!(v["cooling"], "balanced");
    act(&app, json!({"action": "cooling_cycle"})).await;
    // After Performance, Custom: each channel back on what it ran before the first one.
    let v = act(&app, json!({"action": "cooling_cycle"})).await;
    assert_eq!((v["cooling"].clone(), v["done"].clone()), (json!("custom"), json!("Cooling: Custom")));
    let port1 = lock(&app.state.config).fans["virtual:hub"]["port1"].clone();
    assert_eq!((port1.mode, port1.duty, port1.before_profile), (crate::fans::FanMode::Fixed, Some(40.0), None));
    let v = act(&app, json!({"action": "cooling_cycle"})).await;
    assert_eq!(v["cooling"], "quiet");
    let (status, _) = app.send("POST", "/api/quick", json!({"action": "cooling", "preset": "full_speed"})).await;
    assert_eq!(status, BAD);
    assert_eq!(
        v["cooling_profiles"],
        json!([{"id": "quiet", "name": "Quiet"}, {"id": "balanced", "name": "Balanced"}, {"id": "performance", "name": "Performance"}, {"id": "custom", "name": "Custom"}])
    );
}

/// "Custom" brings back each channel's own setting from before the cooling profiles, also
/// after a restart, unless the user chose its mode since; the running profile's channels
/// are named.
#[tokio::test]
async fn custom_brings_back_what_each_channel_ran_before_a_cooling_profile() {
    let app = TestApp::new("quick-custom");
    let (status, _) = app.send("POST", "/api/quick", json!({"action": "cooling", "preset": "custom"})).await;
    assert_eq!(status, NOT_FOUND, "nothing controlled");
    app.send("PUT", PORT1, json!({"mode": "fixed", "duty": 40})).await;
    let (status, v) = app.send("POST", "/api/quick", json!({"action": "cooling", "preset": "custom"})).await;
    assert_eq!(status, NOT_FOUND, "nothing to go back to: {v}");
    act(&app, json!({"action": "cooling", "preset": "quiet"})).await;
    act(&app, json!({"action": "cooling", "preset": "performance"})).await;
    // Kept in the settings as saved: a restart keeps it.
    let saved = serde_json::to_value(&*lock(&app.state.config)).unwrap();
    assert_eq!(saved["fans"]["virtual:hub"]["port1"]["before_profile"], json!({ "mode": "fixed" }));
    let v = act(&app, json!({"action": "cooling", "preset": "custom"})).await;
    assert_eq!(v["cooling"], "custom");
    assert_eq!(lock(&app.state.config).fans["virtual:hub"]["port1"].mode, crate::fans::FanMode::Fixed);
    // A preset chosen by hand after a profile's: what it ran before is forgotten.
    act(&app, json!({"action": "cooling", "preset": "quiet"})).await;
    app.send("PUT", PORT1, json!({"mode": "preset", "preset": "full_speed"})).await;
    assert_eq!(lock(&app.state.config).fans["virtual:hub"]["port1"].before_profile, None);
    // The profile picked on the page, one channel at a time, keeps it as well.
    app.send("PUT", PORT1, json!({"mode": "fixed", "duty": 35})).await;
    app.send("PUT", PORT1, json!({"mode": "preset", "preset": "balanced"})).await;
    let v = act(&app, json!({"action": "cooling", "preset": "custom"})).await;
    assert_eq!(v["cooling"], "custom");
    assert_eq!(lock(&app.state.config).fans["virtual:hub"]["port1"].duty, Some(35.0));
    // A running profile that sets the channel keeps it, and says so.
    {
        let mut cfg = lock(&app.state.config);
        let name = cfg.active_profile.clone();
        let fields = json!({ "mode": "fixed", "duty": 60 }).as_object().unwrap().clone();
        cfg.profile_settings.entry(name).or_default().fans.entry("virtual:hub".into()).or_default().insert("port1".into(), fields);
    }
    let v = act(&app, json!({"action": "cooling", "preset": "quiet"})).await;
    assert!(v["done"].as_str().unwrap().ends_with("keeps Port 1"), "{v}");
}

#[tokio::test]
async fn other_computers_may_switch_profiles_only() {
    let app = TestApp::new("quick-lan");
    let (status, v) = app.lan_call("POST", "/api/quick", Some(json!({"action": "profile_next"}))).await;
    assert_eq!(status, OK, "{v}");
    for body in [
        json!({"action": "lighting_toggle"}),
        json!({"action": "brightness", "value": 0.2}),
        json!({"action": "cooling_cycle"}),
        json!({"action": "volume", "value": 0.2}),
        json!({"action": "mute", "on": true}),
        json!({"action": "media_play_pause"}),
    ] {
        let (status, _) = app.lan_call("POST", "/api/quick", Some(body.clone())).await;
        assert_eq!(status, FORBIDDEN, "{body}");
    }
    let (status, _) = app.lan_call("GET", "/api/quick", None).await;
    assert_eq!(status, OK);
}

#[tokio::test]
async fn values_come_with_their_units_and_the_coolant_is_found() {
    let app = TestApp::new("quick-values");
    lock(&app.state.signals).set("cpu.temp", 54.4);
    lock(&app.state.signals).set("aio.coolant_temp", 31.26);
    let v = app.get("/api/quick?sensors=cpu.temp,coolant,nothing.here").await;
    let sensors = v["sensors"].as_array().unwrap();
    assert_eq!(sensors[0]["label"], "CPU");
    assert_eq!(sensors[0]["text"], "54 °C");
    assert_eq!(sensors[1]["label"], "Coolant");
    assert_eq!(sensors[1]["signal"], "aio.coolant_temp");
    // The demo's cooler may have written its own coolant since, so the value is
    // ours or its; either way it shows with one decimal (the rounding itself is
    // checked in quick.rs).
    let coolant = sensors[1]["value"].as_f64().unwrap();
    assert_eq!(sensors[1]["text"], format!("{coolant:.1} °C"), "{v}");
    assert_eq!(sensors[2]["value"], json!(null));
    assert_eq!(sensors[2]["text"], "–");
    let list = app.get("/api/quick/sensors").await;
    let names: Vec<&str> = list["sensors"].as_array().unwrap().iter().filter_map(|s| s["name"].as_str()).collect();
    assert_eq!(names[0], "coolant");
    assert!(names.contains(&"cpu.temp"));
}

/// The hotkeys as `id key action`, one that is off in brackets.
fn listed(v: &serde_json::Value) -> Vec<String> {
    let of = |h: &serde_json::Value| {
        let text = |k: &str| h[k].as_str().unwrap().to_string();
        let line = format!("{} {} {}", text("id"), text("key"), h["do"]["action"].as_str().unwrap());
        if h["on"] == true { line } else { format!("({line})") }
    };
    v["hotkeys"].as_array().unwrap().iter().map(of).collect()
}

#[tokio::test]
async fn hotkeys_are_added_changed_and_removed() {
    let app = TestApp::new("quick-hotkeys");
    let v = app.get("/api/hotkeys").await;
    assert_eq!((v["supported"].clone(), v["note"].clone(), v["hotkeys"].clone()), (json!(cfg!(windows)), json!(true), json!([])));
    assert_eq!((v["display"]["key"].clone(), v["display"]["state"].clone()), (json!("Ctrl+Shift+O"), json!("off")));
    // Saved in its written form.
    let (status, v) = app.send("POST", "/api/hotkeys", json!({"key": "alt+ctrl+l", "do": {"action": "lighting_toggle"}})).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(listed(&v), ["k1 Ctrl+Alt+L lighting_toggle"]);
    assert_eq!((v["hotkeys"][0]["name"].clone(), v["hotkeys"][0]["last"].clone()), (json!("Lighting on/off"), json!(null)));
    let saved = crate::config::Config::load(&app.dir.join("config.json")).unwrap();
    assert_eq!(saved.hotkeys[0].key, "Ctrl+Alt+L");
    let (status, v) = app
        .send("POST", "/api/hotkeys", json!({"key": "F13", "do": {"action": "cooling", "preset": "quiet"}, "on": false}))
        .await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(listed(&v), ["k1 Ctrl+Alt+L lighting_toggle", "(k2 F13 cooling)"]);
    // Another key, another action, switched on: what isn't said stays.
    let (_, v) = app.send("PATCH", "/api/hotkeys/k2", json!({"on": true})).await;
    assert_eq!(listed(&v)[1], "k2 F13 cooling");
    let (_, v) = app.send("PATCH", "/api/hotkeys/k2", json!({"key": "Pause", "do": {"action": "gpu_stock"}})).await;
    assert_eq!(listed(&v)[1], "k2 Pause gpu_stock");
    let (status, v) = app.send("PATCH", "/api/hotkeys", json!({"note": false})).await;
    assert_eq!((status, v["note"].clone()), (OK, json!(false)));
    let (status, v) = app.send("DELETE", "/api/hotkeys/k1", json!(null)).await;
    assert_eq!((status, listed(&v)), (OK, vec!["k2 Pause gpu_stock".to_string()]));
    for (method, uri) in [("PATCH", "/api/hotkeys/k1"), ("DELETE", "/api/hotkeys/k1")] {
        let (status, _) = app.send(method, uri, json!({"on": true})).await;
        assert_eq!(status, NOT_FOUND, "{method}");
    }
}

#[tokio::test]
async fn a_hotkey_needs_a_free_key_and_something_to_do() {
    let app = TestApp::new("quick-hotkeys-bad");
    let add = async |body: serde_json::Value| app.send("POST", "/api/hotkeys", body).await;
    let light = json!({"action": "lighting_toggle"});
    let (status, v) = add(json!({"key": "Ctrl+Alt+L", "do": light})).await;
    assert_eq!(status, OK, "{v}");
    for (body, want, why) in [
        (json!({"key": "Ctrl+Alt+L", "do": {"action": "gpu_stock"}}), 409, "already the key for Lighting on/off"),
        (json!({"key": "Ctrl+Shift+O", "do": light}), 409, "already the key for On-screen display on/off"),
        (json!({"key": "L", "do": light}), 400, "need Ctrl, Alt or Win"),
        (json!({"key": "Alt+F4", "do": light}), 400, "belongs to Windows"),
        (json!({"key": "Ctrl+F12", "do": light}), 400, "keeps F12 for debuggers"),
        (json!({"key": "", "do": light}), 400, "which key"),
        (json!({"key": "F13"}), 400, "what should the key do"),
        (json!({"key": "F13", "do": {"action": "profile", "name": "Nope"}}), 404, "Profile: Nope"),
        (json!({"key": "F13", "do": {"action": "brightness", "value": 7}}), 400, "0 to 1"),
        (json!({"key": "F13", "do": {"action": "make_coffee"}}), 422, "make_coffee"),
        (json!({"key": 5, "do": light}), 422, "key"),
        (json!({"key": "F13", "do": light, "colour": "red"}), 422, "colour"),
    ] {
        let (status, v) = add(body.clone()).await;
        assert_eq!(status.as_u16(), want, "{body}: {v}");
        assert!(v["error"].as_str().unwrap().contains(why), "{body}: {v}");
    }
    // Taken over: the hotkey that had the key goes, the display is left without one.
    let (status, v) = add(json!({"key": "Ctrl+Alt+L", "do": {"action": "gpu_stock"}, "replace": true})).await;
    assert_eq!((status, listed(&v)), (OK, vec!["k2 Ctrl+Alt+L gpu_stock".to_string()]));
    let (status, v) = add(json!({"key": "Ctrl+Shift+O", "do": light, "replace": true})).await;
    assert_eq!((status, v["display"]["key"].clone()), (OK, json!("")));
    // The display can't take one either.
    let (status, v) = app.send("PUT", "/api/osd", json!({"hotkey": "Ctrl+Alt+L"})).await;
    assert_eq!(status, BAD, "{v}");
    assert!(v["error"].as_str().unwrap().contains("GPU to stock"), "{v}");
    // A hotkey that is off keeps its key from nobody, and asks again when it is switched on.
    app.send("PATCH", "/api/hotkeys/k2", json!({"on": false})).await;
    let (status, v) = add(json!({"key": "Ctrl+Alt+L", "do": light})).await;
    assert_eq!(status, OK, "{v}");
    let (status, _) = app.send("PATCH", "/api/hotkeys/k2", json!({"on": true})).await;
    assert_eq!(status.as_u16(), 409);
}

#[tokio::test]
async fn a_key_is_looked_at_and_the_keys_can_be_let_go() {
    let app = TestApp::new("quick-hotkeys-check");
    let (status, v) = app.send("POST", "/api/hotkeys/check", json!({"code": "KeyG", "ctrl": true, "alt": true})).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(
        v,
        json!({"key": "Ctrl+Alt+G", "sign": null, "problem": null, "used_by": null, "types": [], "common": false, "taken": false, "heard": null,
            "device": null, "shared": false})
    );
    // A button of the mouse takes nothing from anyone: the program in front gets the click too.
    let (status, v) = app.send("POST", "/api/hotkeys/check", json!({"key": "Ctrl+Mouse4"})).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(
        v,
        json!({"key": "Ctrl+MouseBack", "sign": null, "problem": null, "used_by": null, "types": [], "common": false, "taken": false, "heard": null,
            "device": null, "shared": true})
    );
    let (status, v) = app.send("POST", "/api/hotkeys/check", json!({"key": "MouseLeft"})).await;
    assert_eq!(status.as_u16(), 400, "{v}");
    // What the key or the button does in the games here whose keys were read (the demo's).
    let (_, v) = app.send("POST", "/api/hotkeys/check", json!({"key": "Mouse4"})).await;
    assert_eq!(v["games"], json!([{"id": "demo_rally", "name": "Lumen Rally", "actions": ["Boost"]}]), "{v}");
    let (_, v) = app.send("POST", "/api/hotkeys/check", json!({"code": "KeyI", "ctrl": true})).await;
    assert_eq!(v["games"], json!([{"id": "demo_rally", "name": "Lumen Rally", "actions": ["Telemetry"]}]), "{v}");
    let (_, v) = app.send("POST", "/api/hotkeys/check", json!({"key": "Ctrl+I"})).await;
    assert_eq!(v["games"][0]["actions"], json!(["Telemetry"]), "written out, the key is looked up by its place: {v}");
    let (status, _) = app.send("POST", "/api/hotkeys/check", json!({"code": 5})).await;
    assert_eq!(status.as_u16(), 422);
    let (status, v) = app.send("POST", "/api/hotkeys/pause", json!({"seconds": 3600})).await;
    assert_eq!((status, v["seconds"].clone()), (OK, json!(60)), "a page that was closed gives them back");
    let (status, v) = app.send("POST", "/api/hotkeys/pause", json!({"seconds": 0})).await;
    assert_eq!((status, v["seconds"].clone()), (OK, json!(0)));
    // A key for a hotkey to press may type something; one of Candela's own may not be it.
    let press = |key: &str| app.send("POST", "/api/hotkeys/check", json!({"key": key, "press": true}));
    assert_eq!(press("b").await, (OK, json!({"key": "B", "sign": null, "problem": null})));
    assert_eq!(press("Ctrl+Oem3").await.1["sign"], "`");
    assert_eq!(press("G1").await.1["problem"], "unpressable");
    // Escape and Shift alone too, which are no hotkeys.
    for (code, press, key, problem) in [("Escape", true, json!("Escape"), json!(null)), ("ShiftLeft", true, json!("ShiftLeft"), json!(null)), ("Escape", false, json!(null), json!("unknown"))] {
        let (_, v) = app.send("POST", "/api/hotkeys/check", json!({"code": code, "press": press})).await;
        assert_eq!((&v["key"], &v["problem"]), (&key, &problem), "{code}");
    }
    let (status, v) = app.send("POST", "/api/hotkeys", json!({"key": "F13", "do": {"action": "key_press", "keys": "ctrl+oem3"}})).await;
    assert_eq!((status, &v["hotkeys"][0]["do"]["keys"], &v["hotkeys"][0]["what"]), (OK, &json!("Ctrl+Oem3"), &json!("Ctrl+`")));
    assert_eq!(press("F13").await.1["problem"], "own");
}

#[tokio::test]
async fn the_actions_to_choose_from_are_listed() {
    let app = TestApp::new("quick-actions");
    let v = app.get("/api/quick/actions").await;
    let ids: Vec<&str> = v["actions"].as_array().unwrap().iter().filter_map(|a| a["id"].as_str()).collect();
    assert_eq!(ids[0], "lighting_toggle");
    assert!(ids.contains(&"profile") && !ids.contains(&"wavelink_rearm"), "{ids:?}");
    // What was done comes in words.
    let v = act(&app, json!({"action": "brightness", "value": 0.4})).await;
    assert_eq!(v["done"], "Brightness 40\u{a0}%");
}

#[tokio::test]
async fn a_look_lies_over_the_profile_until_it_is_asked_for_again() {
    let app = TestApp::new("quick-look");
    let look = |name: &str, colour: &str| {
        json!({"name": name, "scene": {"layers": [{"name": "Base", "effect": {"type": "solid", "color": colour}}]}})
    };
    lock(&app.state.config).lighting_library =
        serde_json::from_value(json!({"looks": [look("Evening", "#ff8800"), look("Focus", "#ffffff"), {"name": "Empty", "scene": {}}]})).unwrap();
    let cover = || lock(&app.state.engine).cover().map(|layers| layers[0].name.clone());
    let v = act(&app, json!({"action": "look", "name": "Evening"})).await;
    assert_eq!((v["done"].as_str(), cover().as_deref()), (Some("Look: Evening"), Some("Evening")));
    act(&app, json!({"action": "look", "name": "Focus"})).await;
    assert_eq!(cover().as_deref(), Some("Focus"));
    let v = act(&app, json!({"action": "look", "name": "Focus"})).await;
    assert_eq!((v["done"].as_str(), cover()), (Some("The profile’s own lighting again"), None));
    for (name, want) in [("Nope", NOT_FOUND), ("Empty", BAD)] {
        let (status, v) = app.send("POST", "/api/quick", json!({"action": "look", "name": name})).await;
        assert_eq!(status, want, "{v}");
    }
}

#[tokio::test]
async fn the_tray_shows_the_temperatures_there_are() {
    let app = TestApp::new("quick-tray");
    assert_eq!(app.get("/api/status").await["tray"], json!({"temps": true, "icon": false}));
    lock(&app.state.signals).set("cpu.temp", 61.6);
    lock(&app.state.signals).set("gpu.temp", 48.2);
    // The demo's cooler reports its coolant as soon as its screen starts, so
    // whether there is a coolant yet would be a race: there is one.
    lock(&app.state.signals).set("aio.coolant_temp", 30.4);
    let v = app.get("/api/tray").await;
    let lines = v["lines"].as_array().unwrap();
    assert_eq!(lines[..2], [json!("CPU 62 °C"), json!("GPU 48 °C")], "{v}");
    // The demo may have written its own value since.
    assert!(lines.len() == 3 && lines[2].as_str().unwrap().starts_with("Coolant "), "{v}");
    assert_eq!(v["icon_value"], json!(null));
    // A value there isn't is left out.
    let sensors = json!({"sensors": ["cpu.temp", "sensor:none-such", "gpu.temp"]});
    let (status, v) = app.send("PUT", "/api/tray", sensors).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["lines"], json!(["CPU 62 °C", "GPU 48 °C"]));
    let (status, v) = app.send("PUT", "/api/tray", json!({"icon": "gpu.temp", "sensors": ["gpu.temp"]})).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["lines"], json!(["GPU 48 °C"]));
    assert_eq!(v["icon_value"]["text"], "48");
    assert_eq!(v["icon_value"]["tooltip"], "GPU 48 °C");
    assert_eq!(app.get("/api/status").await["tray"], json!({"temps": true, "icon": true}));
    let saved = crate::config::Config::load(&app.dir.join("config.json")).unwrap();
    assert_eq!(saved.tray_temps.icon.as_deref(), Some("gpu.temp"));
    // In the interface's language, with its decimal comma; the API's label stays.
    lock(&app.state.config).appearance.language = "de".into();
    lock(&app.state.signals).set("aio.coolant_temp", 30.4);
    let (status, v) = app.send("PUT", "/api/tray", json!({"icon": "coolant", "sensors": ["cpu.temp", "coolant"]})).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["lines"][0], "CPU 62 °C", "{v}");
    assert!(v["lines"][1].as_str().unwrap().starts_with("Kühlmittel "), "{v}");
    assert_eq!(v["icon_value"]["label"], "Kühlmittel");
    let shown = app.get("/api/quick?sensors=coolant").await;
    assert_eq!(shown["sensors"][0]["label"], "Coolant", "{shown}");
    lock(&app.state.config).appearance.language = "en".into();
    let (status, v) = app.send("PUT", "/api/tray", json!({"tooltip": false, "icon": null})).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["lines"], json!([]));
    assert_eq!(app.get("/api/status").await["tray"], json!({"temps": false, "icon": false}));
    let (status, _) = app.send("PUT", "/api/tray", json!({"tooltip": "yes"})).await;
    assert_eq!(status, BAD);
    let (status, _) = app.lan_call("PUT", "/api/tray", Some(json!({"tooltip": true}))).await;
    assert_eq!(status, FORBIDDEN);
}

#[tokio::test]
async fn the_volume_is_set_only_when_asked_and_the_demo_leaves_the_pc_alone() {
    let app = TestApp::new("quick-sound");
    lock(&app.state.config).demo = true;
    assert!(app.get("/api/quick").await.get("sound").is_none(), "only when asked for");
    let v = act(&app, json!({"action": "volume", "value": 0.25})).await;
    assert!(v.get("sound").is_none());
    let sound = app.get("/api/quick?sound=true").await["sound"].clone();
    assert_eq!(sound["volume"]["level"], 0.25);
    act(&app, json!({"action": "mute", "on": true})).await;
    let sound = app.get("/api/quick?sound=true").await["sound"].clone();
    assert_eq!(sound["volume"], json!({"level": 0.25, "muted": true}), "muted at the volume it had");
    let (status, _) = app.send("POST", "/api/quick", json!({"action": "volume", "value": 1.2})).await;
    assert_eq!(status, BAD);
    // Another computer hears nothing of the PC's sound, as it can't change it.
    let (status, v) = app.lan_call("GET", "/api/quick?sound=true", None).await;
    assert_eq!((status, v.get("sound")), (OK, Some(&json!(null))), "{v}");
    // The demo's songs are made up: nothing to control.
    // And the PC's microphones stay as they are.
    for action in ["media_next", "microphone_toggle"] {
        let (status, v) = app.send("POST", "/api/quick", json!({ "action": action })).await;
        assert_eq!(status.as_u16(), 409, "{v}");
    }
}

#[tokio::test]
async fn the_monitors_brightness_is_set_by_its_route_and_by_actions() {
    let app = TestApp::new("quick-monitors");
    let path = "/api/displays/brightness";
    let v = app.get("/api/displays/brightness?fresh=false").await;
    if v["monitors"][0]["id"] != "demo-display-1" {
        // This PC's own monitors: nothing here to pretend with.
        return;
    }
    let levels = |v: &serde_json::Value| v["monitors"].as_array().unwrap().iter().map(|m| m["level"].clone()).collect::<Vec<_>>();
    assert_eq!((levels(&v), v["monitors"][0]["error"].clone()), (vec![Value::Null, Value::Null], Value::Null), "nobody asked them yet");
    let (status, v) = app.lan_call("GET", path, None).await;
    assert_eq!((status, levels(&v)), (OK, vec![Value::Null, Value::Null]), "another computer doesn't wake them");
    let v = app.get(path).await;
    assert_eq!((v["supported"].clone(), levels(&v)), (json!(true), vec![json!(70), json!(40)]), "{v}");

    let (status, v) = app.send("PUT", path, json!({"id": "demo-display-2", "level": 60})).await;
    assert_eq!((status, levels(&v)), (OK, vec![json!(70), json!(60)]), "{v}");
    let (_, v) = app.send("PUT", path, json!({"level": 35})).await;
    assert_eq!(levels(&v), [json!(35), json!(35)]);
    for (bad, code) in [
        (json!({"level": 101}), BAD),
        (json!({"id": "gone", "level": 10}), NOT_FOUND),
        (json!({"level": 10, "contrast": 5}), StatusCode::UNPROCESSABLE_ENTITY),
    ] {
        assert_eq!(app.send("PUT", path, bad.clone()).await.0, code, "{bad}");
    }
    assert_eq!(app.lan_call("PUT", path, Some(json!({"level": 10}))).await.0, FORBIDDEN);

    assert_eq!(act(&app, json!({"action": "monitor_brightness_up"})).await["done"], "Monitor brightness 40\u{a0}%");
    assert_eq!(act(&app, json!({"action": "monitor_brightness", "value": 0.8})).await["done"], "Monitor brightness 80\u{a0}%");
    assert_eq!(act(&app, json!({"action": "monitor_brightness_down"})).await["done"], "Monitor brightness 70\u{a0}%");
    assert_eq!(app.send("POST", "/api/quick", json!({"action": "monitor_brightness", "value": 1.5})).await.0, BAD);
    assert_eq!(app.lan_call("POST", "/api/quick", Some(json!({"action": "monitor_brightness_up"}))).await.0, FORBIDDEN);
    let offered = app.get("/api/quick/actions").await;
    let ids: Vec<&str> = offered["actions"].as_array().unwrap().iter().filter_map(|a| a["id"].as_str()).collect();
    assert!(ids.contains(&"monitor_brightness_up") && ids.contains(&"monitor_brightness"), "{ids:?}");
}

#[tokio::test]
async fn another_computer_asking_for_the_sound_starts_no_media_watcher() {
    let app = TestApp::new("quick-sound-lan");
    let asked = || app.state.audio.texts().demand(std::time::Duration::from_secs(60)).media;
    let (status, v) = app.lan_call("GET", "/api/quick?sound=true&sensors=cpu.temp", None).await;
    assert_eq!((status, v.get("sound")), (OK, Some(&json!(null))), "{v}");
    assert!(v["sensors"].is_array());
    assert!(!asked(), "asking from elsewhere is no use of the media session");
    // From this PC it is.
    assert!(app.get("/api/quick?sound=true").await["sound"].is_object());
    assert!(asked());
}
