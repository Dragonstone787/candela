//! `GET` and `POST /api/lighting/import`: another program's lighting profiles
//! listed with their devices, matches and translations; the chosen ones saved
//! as new profiles with each device on its own stack, nothing applied, the
//! other program's file left as it was.

use super::{BAD, FORBIDDEN, OK, TestApp};
use crate::lighting_import::tests::{Dir, L1, l2};
use crate::state::lock;
use serde_json::{Value, json};

/// `s` for a query string.
fn query(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn chosen_profiles_are_saved_as_new_profiles_and_nothing_else_changes() {
    let dir = Dir::new("api");
    let app = TestApp::new("lighting-import");
    // An OpenRGB profile for the demo's keyboard, by its name and maker.
    let kb = app.get("/api/devices").await;
    let kb = kb.as_array().map(|a| a.iter().find(|d| d["id"] == "virtual:keyboard").cloned().unwrap()).unwrap_or_else(|| kb["devices"].as_array().unwrap().iter().find(|d| d["id"] == "virtual:keyboard").cloned().unwrap());
    let mut profile = l2();
    profile["controllers"][0]["name"] = kb["name"].clone();
    profile["controllers"][0]["vendor"] = kb["vendor"].clone();
    profile["controllers"][0]["type"] = json!(5);
    let path = dir.file("OpenRGB/profiles/Evening.json", profile.to_string().as_bytes());
    let old = dir.file("OpenRGB/Old.orp", &L1);
    let folder = dir.0.join("OpenRGB").display().to_string();
    let uri = format!("/api/lighting/import?folder={}", query(&folder));
    let (status, _) = app.lan_call("GET", &uri, None).await;
    assert_eq!(status, FORBIDDEN, "from this PC only");
    let v = app.get(&uri).await;
    let programs = v["programs"].as_array().unwrap();
    assert_eq!(programs.len(), 1, "{v:#}");
    assert_eq!(programs[0]["program_name"], "OpenRGB");
    let files = programs[0]["files"].as_array().unwrap();
    assert_eq!(files.len(), 2);
    let evening = files.iter().find(|f| f["file"] == "Evening.json").unwrap();
    let p = &evening["profiles"][0];
    assert_eq!((p["name"].as_str(), p["key"].as_str()), (Some("Evening"), Some("profile")));
    let d = &p["devices"][0];
    assert_eq!(d["match"]["device"], "virtual:keyboard");
    assert_eq!(d["match"]["sure"], false, "a name is only a guess: the user checks");
    assert!(d["pieces"][0]["what"].as_str().unwrap().starts_with("Breathing #008000"), "{d:#}");
    assert!(d["preview"]["layers"][0].as_str().unwrap().contains("approximate"), "{d:#}");
    assert!(v["devices"].as_array().unwrap().iter().any(|x| x["id"] == "virtual:keyboard"));
    assert!(v["fight"].as_str().unwrap().contains("two programs"));

    let before = std::fs::read(&path).unwrap();
    let when = std::fs::metadata(&path).unwrap().modified().unwrap();
    let item = |profile: &str, file: &std::path::Path, devices: Value| json!({"path": file.display().to_string(), "profile": profile, "devices": devices});
    let body = json!({"folder": folder, "items": [
        item("profile", &path, json!({"device:0": "virtual:keyboard"})),
        item("profile", &old, json!({"device:0": "virtual:mouse"})),
    ]});
    let (status, _) = app.lan_call("POST", "/api/lighting/import", Some(body.clone())).await;
    assert_eq!(status, FORBIDDEN);
    let active = lock(&app.state.config).active_profile.clone();
    let (status, v) = app.send("POST", "/api/lighting/import", body.clone()).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["saved"], 2);
    let r = &v["results"][0];
    assert_eq!((r["ok"].as_bool(), r["name"].as_str()), (Some(true), Some("Evening")));
    assert_eq!(v["results"][1]["name"], "Old");
    {
        let cfg = lock(&app.state.config);
        let scene = &cfg.profiles["Evening"];
        assert!(scene.layers.is_empty());
        let own = &scene.devices["virtual:keyboard"];
        assert!(!own.over_linked);
        assert_eq!(own.layers.len(), 1);
        assert!(matches!(own.layers[0].effect, candela_core::effects::EffectSpec::Breathing { .. }));
        assert_eq!(cfg.active_profile, active, "nothing applied");
    }
    // Again: a new name.
    let (status, v) = app.send("POST", "/api/lighting/import", json!({"folder": folder, "items": [item("profile", &path, json!({"device:0": "virtual:keyboard"}))]})).await;
    assert_eq!((status, v["results"][0]["name"].as_str()), (OK, Some("Evening (2)")), "{v}");
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert_eq!(std::fs::metadata(&path).unwrap().modified().unwrap(), when);

    // A device Candela doesn't have, no device, a file the search doesn't find.
    for bad in [
        json!({"folder": folder, "items": [item("profile", &path, json!({"device:0": "nope"}))]}),
        json!({"folder": folder, "items": [item("profile", &path, json!({}))]}),
        json!({"items": [item("profile", std::path::Path::new("/etc/passwd"), json!({"device:0": "virtual:keyboard"}))]}),
        json!({"items": []}),
    ] {
        let (status, v) = app.send("POST", "/api/lighting/import", bad).await;
        assert_eq!(status, BAD, "{v}");
    }
    assert_eq!(lock(&app.state.config).profiles.keys().filter(|k| k.starts_with("Evening") || *k == "Old").count(), 3);
}
