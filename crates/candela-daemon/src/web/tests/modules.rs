//! The Modules page over HTTP: every module with its devices (tested or not),
//! installing and removing modules, and the hardware found on this PC.

use super::{NOT_FOUND, OK, TestApp};
use crate::state::lock;
use serde_json::{Value, json};
use std::sync::atomic::Ordering;

#[tokio::test]
async fn modules_are_listed_with_their_devices() {
    let app = TestApp::new("modules-list");
    let (status, v) = app.call("GET", "/api/modules", None, &[]).await;
    assert_eq!(status, OK, "{v}");
    let list = v["modules"].as_array().unwrap();
    let node = list.iter().find(|p| p["id"] == "corsair_lighting_node").unwrap();
    assert!(node["installed"].is_boolean() && node["built_in"] == true);
    assert!(node["adds"].as_array().unwrap().iter().any(|a| a == "channels"));
    let ls100 = node["devices"].as_array().unwrap().iter().find(|d| d["pid"] == "0c1e").expect("the LS100");
    for key in ["name", "vendor", "vid", "tested", "found"] {
        assert!(ls100.get(key).is_some(), "{key} missing in {ls100}");
    }
    let wireless = list.iter().find(|p| p["id"] == "lianli_wireless").unwrap();
    assert!(wireless["components"].as_u64().unwrap() >= 1, "built-in fan types fit it: {wireless}");
    // A sensor module without a driver still lists its device.
    let wireview = list.iter().find(|p| p["id"] == "wireview").unwrap();
    assert_eq!(wireview["devices"][0]["pid"], "5740", "{wireview}");
    // The tests run without native drivers: nothing is looked for.
    assert_eq!(v["search"], false);
    assert!(v["found"].as_array().unwrap().is_empty());
}

/// The website's test that every module is translated (`web/test/service-said.test.js`)
/// reads the demo's recorded answer: this one says when that is no longer the service's.
#[tokio::test]
async fn the_demos_modules_say_what_the_service_says() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../web/demo/data/modules.json");
    let recorded: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let now = TestApp::new("modules-words").get("/api/modules").await;
    // Id, name and description, and how its devices are connected and what they can do.
    let words = |v: &Value| -> std::collections::BTreeMap<String, Value> {
        let texts = |m: &Value, key: &str| {
            let of: std::collections::BTreeSet<String> =
                m["devices"].as_array().into_iter().flatten().map(|d| d[key].to_string()).collect();
            json!(of)
        };
        let list = v["modules"].as_array().unwrap().iter();
        list.map(|m| (m["id"].as_str().unwrap().to_string(), json!([m["name"], m["about"], texts(m, "connection"), texts(m, "features")]))).collect()
    };
    let (now, recorded) = (words(&now), words(&recorded));
    let changed: Vec<&String> =
        now.keys().chain(recorded.keys()).filter(|id| now.get(*id) != recorded.get(*id)).collect();
    assert!(changed.is_empty(), "run scripts/record-demo.sh, then `npm --prefix web test`: {changed:?} changed");
}

#[tokio::test]
async fn modules_are_installed_and_removed() {
    let app = TestApp::new("modules-install");
    let installed = |id: &str| crate::modules::installed(&lock(&app.state.config), id);
    let (status, v) = app.call("PUT", "/api/modules/keychron_qmk", Some(json!({ "installed": true })), &[]).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["module"]["installed"], true);
    assert!(installed("keychron_qmk"));
    let (_, v) = app.call("PUT", "/api/modules/keychron_qmk", Some(json!({ "installed": false })), &[]).await;
    assert_eq!(v["module"]["installed"], false);
    assert!(!installed("keychron_qmk"));
    assert!(lock(&app.state.config).modules.as_ref().is_some_and(|m| !m.iter().any(|x| x == "keychron_qmk")));
    // Screens are modules too.
    let (status, v) = app.call("PUT", "/api/modules/asus_rog_lcd", Some(json!({ "installed": false })), &[]).await;
    assert_eq!(status, OK, "{v}");
    assert!(!installed("asus_rog_lcd"));
    // Unknown modules and fields are refused.
    let (status, _) = app.call("PUT", "/api/modules/nope", Some(json!({ "installed": true })), &[]).await;
    assert_eq!(status, NOT_FOUND);
    let (status, _) = app.call("PUT", "/api/modules/keychron_qmk", Some(json!({ "enabled": true })), &[]).await;
    assert_eq!(status, axum::http::StatusCode::UNPROCESSABLE_ENTITY);
    // The status names hardware whose module isn't installed (none without a search).
    assert_eq!(app.get("/api/status").await["modules_missing"], json!([]));
}

#[tokio::test]
async fn memory_sticks_wait_to_be_chosen_and_list_their_switches() {
    let app = TestApp::new("modules-dram");
    let module = |v: &Value| {
        let list = v["modules"].as_array().unwrap();
        list.iter().find(|m| m["id"] == "dram_lighting").cloned().expect("the module")
    };
    let m = module(&app.get("/api/modules").await);
    assert_eq!((m["installed"].clone(), m["category"].clone()), (json!(false), json!("Memory")), "{m}");
    let switches = m["switches"].as_array().unwrap();
    let keys: Vec<&str> = switches.iter().filter_map(|s| s["key"].as_str()).collect();
    assert_eq!(keys, ["ene_ddr5", "ene_ddr4", "ene_ddr4_move", "xtreem", "kingston", "corsair_ddr4"]);
    for s in switches {
        assert!(s["on"] == false && !s["label"].as_str().unwrap().is_empty() && !s["warning"].as_str().unwrap().is_empty(), "{s}");
    }
    assert_eq!(switches[2]["needs"], "ene_ddr4");
    // Its devices are named with the sticks' makers.
    let makers: Vec<&str> = m["devices"].as_array().unwrap().iter().filter_map(|d| d["vendor"].as_str()).collect();
    assert!(["G.Skill", "TeamGroup", "GeIL", "Corsair"].iter().all(|v| makers.contains(v)), "{makers:?}");
    // KLEVV's DDR5 sticks are named but never lit (dram-lighting.md, question 37).
    assert!(!makers.contains(&"KLEVV"), "{makers:?}");
    // A switch is a setting like the other SMBus ones.
    let body = json!({ "smbus": { "dram_lighting": { "ene_ddr5": true } } });
    let (status, v) = app.call("PATCH", "/api/settings", Some(body), &[]).await;
    assert_eq!(status, OK, "{v}");
    assert!(lock(&app.state.config).smbus.dram_lighting.ene_ddr5);
    let m = module(&app.get("/api/modules").await);
    assert_eq!((m["switches"][0]["on"].clone(), m["switches"][1]["on"].clone()), (json!(true), json!(false)));
    // Other modules have none.
    let v = app.get("/api/modules").await;
    let node = v["modules"].as_array().unwrap().iter().find(|p| p["id"] == "corsair_dram").unwrap();
    assert_eq!(node["switches"], json!([]));
}

#[tokio::test]
async fn icue_link_lists_its_hub_its_chains_devices_and_their_layouts() {
    let app = TestApp::new("modules-link");
    let (status, v) = app.call("GET", "/api/modules", None, &[]).await;
    assert_eq!(status, OK, "{v}");
    let link = v["modules"].as_array().unwrap().iter().find(|m| m["id"] == "corsair_icue_link").expect("the module");
    // No rules: its driver runs fans and a pump, so no rule may name its devices.
    assert_eq!(link["adds"], json!(["components"]));
    let names: Vec<&str> = link["devices"].as_array().unwrap().iter().filter_map(|d| d["name"].as_str()).collect();
    for want in ["iCUE LINK System Hub", "iCUE LINK QX RGB", "iCUE LINK H150i pump head", "iCUE LINK XC7 RGB ELITE"] {
        assert!(names.contains(&want), "{want} in {names:?}");
    }
    // Candela's own layouts for LINK devices fit it.
    assert!(link["components"].as_u64().unwrap() >= 17, "{link}");
    // The chain's devices have no USB ids of their own.
    let supported = app.get("/api/supported").await;
    let qx = supported.as_array().unwrap().iter().find(|d| d["name"] == "iCUE LINK QX RGB").unwrap();
    assert_eq!((qx["vid"].clone(), qx["via"].clone()), (json!(null), json!("iCUE LINK System Hub")));
    assert_eq!(qx["features"], json!(["Lighting", "Fan speed"]));
    // Components say where they fit, in words.
    let comps = app.get("/api/components").await;
    let qx120 = comps["components"].as_array().unwrap().iter().find(|c| c["id"] == "corsair.icue_link.qx120_rgb").unwrap();
    assert_eq!(qx120["fits_text"], json!(["iCUE LINK QX RGB"]));
}

#[tokio::test]
async fn the_capture_tool_is_a_module_without_devices() {
    use candela_capture::backend::Scripted;
    use candela_capture::devices::UsbDevice;
    use candela_capture::format::{EXTENSION, Interface};
    let app = TestApp::new("modules-tool");
    let (status, v) = app.call("GET", "/api/modules", None, &[]).await;
    assert_eq!(status, OK, "{v}");
    let tool = v["modules"].as_array().unwrap().iter().find(|m| m["id"] == "capture").expect("the capture tool").clone();
    assert_eq!(
        (tool["kind"].clone(), tool["category"].clone(), tool["installed"].clone(), tool["vendor"].clone()),
        (json!("tool"), json!("Tools"), json!(false), json!("Candela"))
    );
    for key in ["devices", "connected", "adds", "rules"] {
        assert_eq!(tool[key], json!([]), "{key}");
    }
    assert_eq!((tool["found"].clone(), tool["components"].clone()), (json!(0), json!(0)));
    // Installing it switches it on and looks for no devices (a device search
    // rebuilds the engine's layout).
    let searches = || app.state.layout_gen.load(Ordering::Relaxed);
    let before = searches();
    let (status, v) = app.call("PUT", "/api/modules/capture", Some(json!({ "installed": true })), &[]).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!((v["module"]["installed"].clone(), v["notes"].clone()), (json!(true), json!([])));
    assert_eq!(searches(), before, "no device search for a tool");
    assert_eq!(app.get("/api/capture/status").await["installed"], true);
    assert!(lock(&app.state.config).modules.as_ref().unwrap().iter().any(|m| m == "capture"));
    // A driver's module still looks for its devices.
    let (status, _) = app.call("PUT", "/api/modules/keychron_qmk", Some(json!({ "installed": true })), &[]).await;
    assert_eq!(status, OK);
    assert!(searches() > before);
    // Removing it stops a running capture there and then: it is saved before any
    // capture route is asked.
    let hub = UsbDevice {
        id: "0cf2:a102@001-4".into(),
        vid: 0x0cf2,
        pid: 0xa102,
        interfaces: vec![Interface { number: 0, class: 3, ..Default::default() }],
        ..Default::default()
    };
    let (backend, _feed) = Scripted::fed(vec![hub]);
    app.state.capture.set_backend(std::sync::Arc::new(backend));
    let (status, v) = app.send("POST", "/api/capture/start", json!({ "devices": ["0cf2:a102@001-4"] })).await;
    assert_eq!(status, OK, "{v}");
    let id = v["running"]["id"].as_str().unwrap().to_string();
    let saved = crate::capture::dir(&app.state).join(format!("{id}{EXTENSION}"));
    assert!(!saved.exists());
    let (status, v) = app.call("PUT", "/api/modules/capture", Some(json!({ "installed": false })), &[]).await;
    assert_eq!((status, v["module"]["installed"].clone()), (OK, json!(false)));
    assert!(saved.is_file(), "the running capture was stopped and saved");
    let v = app.get("/api/capture/status").await;
    assert_eq!((v["installed"].clone(), v["running"].clone(), v["last"]["id"].clone()), (json!(false), Value::Null, json!(id)));
}

/// The library Candela had until 0.1.19 is gone, and what it left behind is the
/// user's own: a component, a theme and the record beside them.
#[tokio::test]
async fn files_from_the_old_library_are_the_users_own() {
    let app = TestApp::new("old-library");
    for (method, uri) in [("GET", "/api/library"), ("POST", "/api/library/install"), ("POST", "/api/library/remove"), ("POST", "/api/library/import")] {
        let (status, v) = app.send(method, uri, json!({})).await;
        assert_eq!(status, super::NOT_FOUND, "{method} {uri}: {v}");
    }
    let dir = app.state.config_path.parent().unwrap().to_path_buf();
    let sha = "0".repeat(64);
    let record = |path: &str| json!({ "sha256": sha, "version": 1, "path": path, "name": "x" });
    let records = json!({ "format": "candela.library.installed/1", "installed": {
        "device": { "test.aura_rev8": record("devices/test.aura_rev8.json") }, "theme": { "tiny-sea": record("themes/tiny-sea.json") } } });
    std::fs::write(dir.join("library.json"), records.to_string()).unwrap();
    for folder in ["devices", "themes"] {
        std::fs::create_dir_all(dir.join(folder)).unwrap();
    }
    let rule = json!({ "format": "candela.device/1", "id": "test.aura_rev8", "name": "Aura LED controller (rev. 8)", "vendor": "ASUS",
        "usb": { "vid": "0cf2", "pid": "a1f8" }, "like": { "vid": "0b05", "pid": "19af" } });
    std::fs::write(dir.join("devices/test.aura_rev8.json"), rule.to_string()).unwrap();
    // One like the UNI HUB SL-INF, whose driver runs fans: refused since, but still
    // listed with why, under the hub's module, and deletable.
    let mut hub = rule.clone();
    hub["id"] = json!("test.hub_rev7");
    hub["usb"]["pid"] = json!("a1f7");
    hub["like"] = json!({ "vid": "0cf2", "pid": "a102" });
    std::fs::write(dir.join("devices/test.hub_rev7.json"), hub.to_string()).unwrap();
    std::fs::write(dir.join("themes/tiny-sea.json"), r##"{"name":"Tiny Sea","type":"light","colors":{"editor.background":"#eeeeff"}}"##).unwrap();
    let rules = app.get("/api/device-rules").await;
    assert_eq!(rules["rules"].as_array().unwrap().len(), 1, "{rules}");
    assert_eq!(rules["rules"][0]["id"], "test.aura_rev8");
    let refused = &rules["refused"][0];
    assert_eq!((refused["id"].clone(), refused["module"].clone(), refused["file"].clone()), (json!("test.hub_rev7"), json!("lianli_uni_hub_slinf"), json!("test.hub_rev7.json")), "{rules}");
    assert!(refused["reason"].as_str().unwrap().contains("its driver runs fans, a pump or power"), "{rules}");
    assert!(rules["notes"].as_array().unwrap().contains(&refused["note"]), "{rules}");
    let themes = app.get("/api/themes").await;
    let mine = themes["themes"].as_array().unwrap().iter().find(|t| t["id"] == "tiny-sea").expect("listed");
    assert_eq!((mine["origin"].clone(), mine.get("library")), (json!("user"), None));
    // A setup exported now leaves the record out.
    let built = crate::setup::file::build(&app.state, &crate::setup::file::Options { secrets: false, why: crate::setup::file::Why::Export, update_to: None }).unwrap();
    let names: Vec<&str> = built.manifest.files.iter().map(|f| f.name.as_str()).collect();
    assert!(names.contains(&"themes/tiny-sea.json") && !names.contains(&"library.json"), "{names:?}");
    // Removable like any other; the record stays where it is, unread.
    for uri in ["/api/device-rules/test.aura_rev8", "/api/device-rules/test.hub_rev7", "/api/themes/tiny-sea"] {
        let (status, v) = app.send("DELETE", uri, json!({})).await;
        assert_eq!(status, OK, "{uri}: {v}");
    }
    assert!(!dir.join("devices/test.aura_rev8.json").exists() && !dir.join("themes/tiny-sea.json").exists());
    assert!(!dir.join("devices/test.hub_rev7.json").exists());
    let rules = app.get("/api/device-rules").await;
    assert_eq!((rules["refused"].clone(), rules["notes"].clone()), (json!([]), json!([])), "{rules}");
    assert!(dir.join("library.json").exists());
}

#[tokio::test]
async fn shared_files_are_checked_previewed_and_saved_as_the_users_own() {
    let app = TestApp::new("modules-import");
    let rule = json!({
        "format": "candela.device/1", "id": "test.aura_rev9", "name": "Aura LED controller (rev. 9)", "vendor": "ASUS",
        "usb": { "vid": "0cf2", "pid": "a1f9" }, "like": { "vid": "0b05", "pid": "19af" }, "author": "a friend"
    });
    let text = serde_json::to_string_pretty(&rule).unwrap();
    // A preview: what it is and where it goes, nothing written.
    let (status, v) = app.send("POST", "/api/import", json!({ "text": text })).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!((v["kind"].clone(), v["item"]["id"].clone(), v["existing"].clone()), (json!("device"), json!("test.aura_rev9"), json!("none")));
    assert_eq!(v["modules"], json!(["asus_aura_usb"]));
    assert_eq!(v["saved"], false);
    assert!(app.get("/api/device-rules").await["rules"].as_array().unwrap().is_empty());
    // Not from another computer: the answers name files of this PC.
    for save in [true, false] {
        let (status, _) = app.lan_call("POST", "/api/import", Some(json!({ "text": text, "save": save }))).await;
        assert_eq!(status, super::FORBIDDEN);
    }
    // Saved: listed under its module as the user's own.
    let (status, v) = app.send("POST", "/api/import", json!({ "text": text, "save": true })).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["saved"], true);
    let rules = app.get("/api/device-rules").await;
    let r = &rules["rules"][0];
    assert_eq!((r["id"].clone(), r["module"].clone(), r["usb"].clone()), (json!("test.aura_rev9"), json!("asus_aura_usb"), json!("0cf2:a1f9")));
    assert_eq!(r["rule"]["author"], "a friend");
    // Again with other bytes: only with replace.
    let mut changed = rule.clone();
    changed["name"] = json!("Aura LED controller (rev. 9b)");
    let (status, v) = app.send("POST", "/api/import", json!({ "text": changed.to_string(), "save": true })).await;
    assert_eq!((status, v["needs_replace"].clone()), (axum::http::StatusCode::CONFLICT, json!(true)), "{v}");
    let (status, v) = app.send("POST", "/api/import", json!({ "text": changed.to_string() })).await;
    assert_eq!((status, v["existing"].clone()), (OK, json!("own")));
    let (status, _) = app.send("POST", "/api/import", json!({ "text": changed.to_string(), "save": true, "replace": true })).await;
    assert_eq!(status, OK);
    // Another rule for the same device clashes, whatever its id.
    let mut twin = rule.clone();
    twin["id"] = json!("test.twin");
    let (status, v) = app.send("POST", "/api/import", json!({ "text": twin.to_string() })).await;
    assert_eq!(status, OK);
    assert!(v["clash"].as_str().unwrap_or_default().contains("same device"), "{v}");
    let (status, _) = app.send("POST", "/api/import", json!({ "text": twin.to_string(), "save": true, "replace": true })).await;
    assert_eq!(status, axum::http::StatusCode::CONFLICT);
    // Deleted.
    let (status, v) = app.send("DELETE", "/api/device-rules/test.aura_rev9", json!({})).await;
    assert_eq!(status, OK, "{v}");
    assert!(app.get("/api/device-rules").await["rules"].as_array().unwrap().is_empty());
    let (status, _) = app.call("DELETE", "/api/device-rules/test.aura_rev9", None, &[]).await;
    assert_eq!(status, NOT_FOUND);
    // A rule like the UNI HUB SL-INF, whose driver runs fans, is refused, saved or not.
    let mut hub = rule.clone();
    hub["like"] = json!({ "vid": "0cf2", "pid": "a102" });
    for save in [false, true] {
        let (status, v) = app.send("POST", "/api/import", json!({ "text": hub.to_string(), "save": save })).await;
        assert_eq!(status, axum::http::StatusCode::BAD_REQUEST, "{v}");
        assert!(v["error"].as_str().unwrap().contains("its driver runs fans, a pump or power"), "{v}");
    }
    assert!(app.get("/api/device-rules").await["rules"].as_array().unwrap().is_empty());

    // An adapter loses its push token; a script adapter, junk and a wrong kind are refused.
    let poll = json!({ "id": "friend_poll", "type": "http_poll", "url": "http://127.0.0.1:8111/state", "signals": [], "events": [] });
    let (status, v) = app.send("POST", "/api/import", json!({ "text": poll.to_string() })).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["item"]["details"]["reads"], json!(["http://127.0.0.1:8111/state"]), "the preview names what it reads");
    let udp = json!({ "id": "friend_udp", "type": "udp_json", "bind": 4123, "signals": [], "events": [] });
    let (status, v) = app.send("POST", "/api/import", json!({ "text": udp.to_string() })).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["item"]["details"]["reads"], json!(["4123"]), "a bare port counts too");
    let adapter = json!({ "id": "friend_game", "name": "Friend's game", "type": "http_push", "token": "secret", "signals": [], "events": [] });
    let (status, v) = app.send("POST", "/api/import", json!({ "text": adapter.to_string(), "save": true })).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["kind"], "adapter");
    assert!(v["notes"][0].as_str().unwrap().contains("push token"), "{v}");
    let (_, a) = app.call("GET", "/api/adapters/friend_game", None, &[]).await;
    assert!(a["definition"].get("token").is_none(), "{a}");
    let script = json!({ "id": "runs_things", "type": "script", "command": "calc.exe" });
    let (status, _) = app.send("POST", "/api/import", json!({ "text": script.to_string() })).await;
    assert_eq!(status, axum::http::StatusCode::BAD_REQUEST);
    let (status, _) = app.send("POST", "/api/import", json!({ "text": "{ nope" })).await;
    assert_eq!(status, axum::http::StatusCode::BAD_REQUEST);
    let (status, v) = app.send("POST", "/api/import", json!({ "text": text, "kind": "component" })).await;
    assert_eq!(status, axum::http::StatusCode::BAD_REQUEST);
    assert!(v["error"].as_str().unwrap().contains("not a component"), "{v}");
}

/// The ids the drivers leave out, for the search: with a name where the driver gives
/// one, "as above" spelled out, no protocol sections.
#[tokio::test]
async fn the_left_out_devices_say_what_they_are_and_why() {
    let v = TestApp::new("modules-left-out").get("/api/modules").await;
    let list = v["left_out"].as_array().unwrap();
    let of = |usb: &str| {
        let found = list.iter().find(|x| format!("{}:{}", x["vid"].as_str().unwrap(), x["pid"].as_str().unwrap()) == usb);
        found.unwrap_or_else(|| panic!("{usb}: {list:?}")).clone()
    };
    let cloth = of("1038:150a");
    assert_eq!((cloth["name"].as_str(), cloth["why"].as_str()), (Some("QcK Prism Cloth"), Some("nobody knows whether the mat saves every colour")));
    assert_eq!(cloth["module"], "steelseries");
    assert_eq!(of("1038:150d")["why"], "nobody knows whether the mat saves every colour");
    for x in list {
        let why = x["why"].as_str().unwrap();
        assert!(!why.starts_with("as above") && !why.contains("section") && !why.contains(".md"), "{x}");
    }
    assert!(list.iter().any(|x| x["name"].is_null()), "one that is only a kind of device keeps its words whole");
}
