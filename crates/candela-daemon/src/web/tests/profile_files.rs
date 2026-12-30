//! Profile files of format 2 over HTTP: the whole profile goes out, and an import
//! says what came in, what this PC doesn't have, and what was left out. Rules older
//! versions can't follow are in a list of their own.

use super::{BAD, OK, TestApp};
use crate::state::lock;
use serde_json::{Value, json};

/// A profile "Night" with a fan channel on a shared curve, a GPU preset and a rule.
async fn night(app: &TestApp) {
    let scene = json!({ "layers": [ { "name": "Warm", "effect": { "type": "solid", "color": "#ff8800" }, "accent": true } ] });
    assert_eq!(app.send("PUT", "/api/profiles/Night", scene).await.0, OK);
    let curve = json!({ "name": "Quiet", "sensors": ["cpu.temp"], "points": [[40, 20], [80, 90]] });
    let (status, v) = app.send("POST", "/api/fans/curves", curve).await;
    assert_eq!((status, v["id"].as_str()), (OK, Some("c1")), "{v}");
    let settings = json!({
        "fans": { "virtual:hub": { "port2": { "mode": "curve", "curve": "c1" } } },
        "gpu": { "demo:gpu0": "default" },
    });
    let (status, v) = app.send("PUT", "/api/profiles/Night/settings", settings).await;
    assert_eq!(status, OK, "{v}");
    let rule: candela_games::AutoProfileRule =
        serde_json::from_value(json!({ "process": "game.exe", "profile": "Night" })).unwrap();
    lock(&app.state.config).games.auto_profiles.push(rule);
}

#[tokio::test]
async fn a_profile_file_holds_the_whole_profile() {
    let app = TestApp::new("profile-files-2");
    night(&app).await;
    let file = app.get("/api/profiles/Night/export").await;
    assert_eq!((&file["kind"], &file["format"]), (&json!("candela-profile"), &json!(2)));
    assert_eq!(
        file["holds"],
        json!([
            "lighting: 1 layer",
            "fan settings for 1 channel",
            "1 shared fan curve those channels follow",
            "a GPU preset for 1 graphics card",
            "1 auto-profile rule that switches to it",
        ])
    );
    assert_eq!(file["fans"]["virtual:hub"]["port2"], json!({ "mode": "curve", "curve": "c1" }));
    assert_eq!(file["fan_curves"].as_array().map(Vec::len), Some(1));
    assert_eq!(file["fan_curves"][0]["name"], "Quiet");
    assert_eq!(file["gpu"], json!({ "demo:gpu0": "default" }));
    assert_eq!(file["auto_profiles"][0]["process"], "game.exe");
    assert!(file["names"]["devices"]["virtual:hub"].is_string(), "{}", file["names"]);

    // Here the curve changed since: the file's comes in under a new id. A channel
    // and a GPU this PC doesn't have are named in the answer.
    let (status, v) = app.send("PUT", "/api/fans/curves/c1", json!({ "combine": "average" })).await;
    assert_eq!(status, OK, "{v}");
    let mut copy = file.clone();
    copy["name"] = json!("Copy");
    copy["fans"]["corsair:gone"] = json!({ "fan1": { "mode": "fixed", "duty": 50 } });
    copy["names"]["devices"]["corsair:gone"] = json!("Commander Pro");
    copy["gpu"]["demo:gpu9"] = json!("oc");
    let (status, v) = app.send("POST", "/api/profiles/import", copy.clone()).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(
        v["took"],
        json!({ "lighting": true, "fan_channels": 2, "fan_curves": 1, "gpu": 1, "auto_rules": 1, "fans_unkept": true })
    );
    // The curve differs from this PC's, and the other channel is new: neither was kept here.
    assert!(["virtual:hub/port2", "corsair:gone/fan1"].iter().all(|c| {
        let (device, channel) = c.split_once('/').unwrap();
        lock(&app.state.config).fans[device][channel].unkept
    }));
    assert_eq!(
        v["absent"],
        json!([
            { "kind": "fan_channel", "id": "corsair:gone/fan1", "name": "Commander Pro" },
            { "kind": "gpu_preset", "id": "demo:gpu9", "name": "oc" },
        ])
    );
    assert_eq!(v["skipped"], json!([]));
    {
        let cfg = lock(&app.state.config);
        assert!(cfg.profiles["Copy"].layers[0].accent);
        assert_eq!(cfg.profiles["Copy"], cfg.profiles["Night"]);
        let s = &cfg.profile_settings["Copy"];
        assert_eq!(s.fans["virtual:hub"]["port2"]["curve"], "c2", "the file's curve, under a new id");
        assert!(s.fans["corsair:gone"].contains_key("fan1"), "kept for when it's there, like the scene's devices");
        assert_eq!(s.gpu.len(), 1);
        assert_eq!(cfg.fan_curves.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["c1", "c2"]);
        let rules: Vec<_> = cfg.games.auto_profiles.iter().map(|r| r.profile.as_str()).collect();
        assert_eq!(rules, ["Night", "Copy"], "the rule switches to the new profile");
    }
    // Again: the curve and the rule are there already, nothing is doubled.
    copy["replace"] = json!(true);
    let (status, v) = app.send("POST", "/api/profiles/import", copy).await;
    assert_eq!((status, &v["took"]["fan_curves"], &v["took"]["auto_rules"]), (OK, &json!(0), &json!(0)), "{v}");
    assert_eq!(lock(&app.state.config).fan_curves.len(), 2);

    // A channel this PC has that the file's settings don't fit: left out, with why.
    let mut bad = file.clone();
    bad["name"] = json!("Odd");
    bad["fans"]["virtual:hub"]["port2"] = json!({ "mode": "preset", "preset": "nope" });
    let (status, v) = app.send("POST", "/api/profiles/import", bad).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["skipped"][0]["id"], "virtual:hub/port2", "{v}");
    assert!(v["skipped"][0]["why"].as_str().unwrap().contains("nope"), "{v}");

    // From a paired computer only the lighting comes in.
    let mut lan = file.clone();
    lan["name"] = json!("Lan");
    let (status, v) = app.lan_call("POST", "/api/profiles/import", Some(lan)).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!((&v["took"]["fan_channels"], &v["skipped"][0]["what"]), (&json!(0), &json!("fans")), "{v}");
    assert!(!lock(&app.state.config).profile_settings.contains_key("Lan"));

    // A format 1 file leaves the profile's other settings as they are.
    let old = json!({ "kind": "candela-profile", "format": 1, "name": "Night", "replace": true,
        "scene": { "layers": [] } });
    let (status, v) = app.send("POST", "/api/profiles/import", old).await;
    assert_eq!(status, OK, "{v}");
    assert!(lock(&app.state.config).profile_settings.contains_key("Night"));

    // A malformed part refuses the file.
    for (key, value, says) in [
        ("fans", json!({ "virtual:hub": { "port2": { "mode": "curve", "label": "x" } } }), "a profile sets"),
        ("fans", json!({ "virtual:hub": { "port2": { "duty": 50 } } }), "mode is missing"),
        ("fan_curves", json!([{ "id": "c1", "name": "x", "sensors": [], "points": [] }]), "fan_curves"),
        ("auto_profiles", json!([{ "process": "", "profile": "x" }]), "auto_profiles"),
    ] {
        let mut f: Value = file.clone();
        f["name"] = json!("Broken");
        f[key] = value;
        let (status, v) = app.send("POST", "/api/profiles/import", f).await;
        assert_eq!(status, BAD, "{key}: {v}");
        assert!(v["error"].as_str().unwrap().contains(says), "{says} in {v}");
    }
    assert!(!lock(&app.state.config).profiles.contains_key("Broken"));
}

#[tokio::test]
async fn rules_older_versions_cannot_follow_are_apart_in_the_file() {
    let app = TestApp::new("profile-files-newer-rules");
    night(&app).await;
    let game = json!({ "enabled": true, "process": "", "profile": "Night", "pause_devices": [], "fullscreen_game": true });
    let stick = json!({ "enabled": true, "process": "game.exe", "profile": "Night", "pause_devices": [],
        "device": { "usb": "044f:0402", "name": "Joystick" } });
    let rule = |v: &Value| serde_json::from_value::<candela_games::AutoProfileRule>(v.clone()).unwrap();
    lock(&app.state.config).games.auto_profiles.extend([rule(&game), rule(&stick)]);

    let file = app.get("/api/profiles/Night/export").await;
    // An older version reads its own list, and doesn't look at the other.
    assert_eq!(file["auto_profiles"].as_array().map(Vec::len), Some(1), "{file}");
    assert_eq!(file["auto_profiles"][0]["process"], "game.exe");
    assert_eq!(file["newer_auto_profiles"], json!([game, stick]));
    assert!(file["holds"].as_array().unwrap().contains(&json!("3 auto-profile rules that switch to it")), "{file}");

    let mut copy = file.clone();
    copy["name"] = json!("Copy");
    let (status, v) = app.send("POST", "/api/profiles/import", copy).await;
    assert_eq!((status, &v["took"]["auto_rules"]), (OK, &json!(3)), "{v}");
    let rules = lock(&app.state.config).games.auto_profiles.clone();
    assert_eq!(rules.iter().filter(|r| r.profile == "Copy").count(), 3);
    assert_eq!(rules[5].device.as_ref().map(|d| d.usb.as_str()), Some("044f:0402"));
    // A device that isn't one refuses the file, like any malformed part.
    let mut bad = file;
    bad["name"] = json!("Bad");
    bad["newer_auto_profiles"][1]["device"]["usb"] = json!("joystick");
    let (status, v) = app.send("POST", "/api/profiles/import", bad).await;
    assert_eq!(status, BAD, "{v}");
    assert!(v["error"].as_str().unwrap().contains("device.usb"), "{v}");
}

/// A channel on several curves: the file brings them all, each under an id of this PC.
#[tokio::test]
async fn a_profile_files_channel_brings_every_curve_it_follows() {
    let app = TestApp::new("profile-files-several");
    night(&app).await;
    let gpu = json!({ "name": "Card", "sensors": ["gpu.temp"], "points": [[40, 20], [80, 90]] });
    assert_eq!(app.send("POST", "/api/fans/curves", gpu).await.0, OK);
    let settings = json!({ "fans": { "virtual:hub": { "port2": { "mode": "curve", "curve": "c1", "curves": ["c2"] } } } });
    let (status, v) = app.send("PUT", "/api/profiles/Night/settings", settings).await;
    assert_eq!(status, OK, "{v}");
    let mut file = app.get("/api/profiles/Night/export").await;
    assert_eq!(file["holds"][2], "2 shared fan curves those channels follow");
    // Both changed here since.
    for id in ["c1", "c2"] {
        assert_eq!(app.send("PUT", &format!("/api/fans/curves/{id}"), json!({ "combine": "average" })).await.0, OK);
    }
    file["name"] = json!("Copy");
    let (status, v) = app.send("POST", "/api/profiles/import", file.clone()).await;
    assert_eq!((status, &v["took"]["fan_curves"]), (OK, &json!(2)), "{v}");
    let fields = lock(&app.state.config).profile_settings["Copy"].fans["virtual:hub"]["port2"].clone();
    assert_eq!(json!(fields), json!({ "mode": "curve", "curve": "c3", "curves": ["c4"] }));
    // One that isn't in the file nor here: the channel is left out, with why.
    file["name"] = json!("Odd");
    file["fans"]["virtual:hub"]["port2"]["curves"] = json!(["c9"]);
    let (status, v) = app.send("POST", "/api/profiles/import", file).await;
    assert_eq!(status, OK, "{v}");
    assert!(v["skipped"][0]["why"].as_str().unwrap().contains("no curve \"c9\""), "{v}");
}

/// A profile file names a USB device without its serial number, and comes back
/// in on this PC under the device's own id.
#[tokio::test]
async fn a_profile_file_holds_no_serial_number() {
    let app = TestApp::new("profile-files-serial");
    let id = "corsair_commander_pro:1b1c:0c10:SER0123456";
    let scene = json!({ "layers": [ { "name": "Warm", "effect": { "type": "solid", "color": "#ff8800" }, "devices": [id] } ] });
    assert_eq!(app.send("PUT", "/api/profiles/Night", scene).await.0, OK);
    lock(&app.state.config).devices.entry(id.into()).or_default().name = Some("Front".into());
    let file = app.get("/api/profiles/Night/export").await;
    assert!(!file.to_string().contains("SER0123456"), "{file}");
    assert!(file["scene"]["layers"][0]["devices"][0].as_str().unwrap().contains(":#"), "{file}");
    let mut copy = file.clone();
    copy["name"] = json!("Copy");
    let (status, v) = app.send("POST", "/api/profiles/import", copy).await;
    assert_eq!(status, OK, "{v}");
    let layers = &lock(&app.state.config).profiles["Copy"].layers;
    assert_eq!(layers[0].devices.as_deref(), Some(&[id.to_string()][..]));
}
