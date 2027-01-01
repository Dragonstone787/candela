//! Renaming a profile (`POST /api/profiles/{name}/rename`) with everything that
//! names it, and what `GET /api/profiles` says of every profile at once
//! (`summary`) and of the rule in effect (`auto_index`).

use super::{BAD, NOT_FOUND, OK, TestApp};
use crate::config::Config;
use crate::profiles;
use crate::state::lock;
use axum::http::StatusCode;
use serde_json::{Value, json};

/// "Night": one layer, a fan channel and a graphics card; two rules, an alert and a
/// hotkey switch to it, and it is selected.
async fn night(app: &TestApp) {
    let scene = json!({ "layers": [ { "name": "Warm", "effect": { "type": "solid", "color": "#ff8800" } } ], "reactions": [] });
    assert_eq!(app.send("PUT", "/api/profiles/Night", scene).await.0, OK);
    let settings = json!({
        "fans": { "virtual:hub": { "port2": { "mode": "fixed", "duty": 40 } } },
        "gpu": { "demo:gpu0": "default" },
    });
    let (status, v) = app.send("PUT", "/api/profiles/Night/settings", settings).await;
    assert_eq!(status, OK, "{v}");
    let mut cfg = lock(&app.state.config);
    // Set directly: changing them through the API starts the real rules thread.
    cfg.games.auto_profiles = serde_json::from_value(json!([
        { "process": "game.exe", "profile": "Night" },
        { "process": "other.exe", "profile": "Default" },
        { "process": "", "profile": "Night", "enabled": false, "time": { "from": "22:00", "to": "07:00" } },
    ]))
    .unwrap();
    let alert: crate::alerts::AlertRule = serde_json::from_value(json!({
        "id": "a9", "name": "Warm", "when": "above", "signal": "cpu.temp", "limit": 500, "profile": "Night",
    }))
    .unwrap();
    cfg.alerts.push(alert);
    cfg.hotkeys = serde_json::from_value(json!([
        { "id": "k1", "key": "Ctrl+Alt+N", "do": { "action": "profile", "name": "Night" } },
        { "id": "k2", "key": "Ctrl+Alt+D", "do": { "action": "profile", "name": "Default" } },
        { "id": "k3", "key": "Ctrl+Alt+L", "do": { "action": "look", "name": "Night" } },
    ]))
    .unwrap();
}

async fn rename(app: &TestApp, from: &str, to: Value) -> (StatusCode, Value) {
    app.send("POST", &format!("/api/profiles/{from}/rename"), json!({ "to": to })).await
}

#[tokio::test]
async fn a_renamed_profile_takes_everything_that_names_it_along() {
    let app = TestApp::new("profile-rename");
    night(&app).await;
    assert_eq!(app.call("POST", "/api/profiles/Night/activate", None, &[]).await.0, OK);
    // Its rule applies: it runs, chosen by rule 1 (the first in the list).
    let mut failed = None;
    let game_runs = |p: &str| p.eq_ignore_ascii_case("game.exe");
    profiles::check(&app.state, game_runs, &mut failed);
    let p = app.get("/api/profiles").await;
    assert_eq!((&p["active"], &p["auto"]["profile"], &p["auto_index"]), (&json!("Night"), &json!("Night"), &json!(0)));

    let (status, v) = rename(&app, "Night", json!("  Late night ")).await;
    assert_eq!((status, &v["name"]), (OK, &json!("Late night")), "{v}");

    let p = app.get("/api/profiles").await;
    assert_eq!(p["profiles"], json!(["Default", "Late night"]));
    assert_eq!((&p["active"], &p["selected"]), (&json!("Late night"), &json!("Late night")));
    assert_eq!((&p["auto"]["profile"], &p["auto_index"]), (&json!("Late night"), &json!(0)));
    assert_eq!(app.get("/api/profiles/Late%20night").await["layers"][0]["name"], "Warm");
    assert_eq!(app.call("GET", "/api/profiles/Night", None, &[]).await.0, NOT_FOUND);
    let s = app.get("/api/profiles/Late%20night/settings").await;
    assert_eq!(s["fans"]["virtual:hub"]["port2"]["duty"], 40);
    assert_eq!(s["gpu"], json!({ "demo:gpu0": "default" }));
    assert_eq!(s["active"], true);
    assert_eq!(app.call("GET", "/api/profiles/Night/settings", None, &[]).await.0, NOT_FOUND);

    // Saved: the rules, the alert and the hotkey switch to the new name.
    let saved = Config::load(&app.dir.join("config.json")).unwrap();
    assert_eq!(saved.active_profile, "Late night");
    assert!(saved.profiles.contains_key("Late night") && !saved.profiles.contains_key("Night"));
    assert!(saved.profile_settings.contains_key("Late night") && !saved.profile_settings.contains_key("Night"));
    let rules: Vec<&str> = saved.games.auto_profiles.iter().map(|r| r.profile.as_str()).collect();
    assert_eq!(rules, ["Late night", "Default", "Late night"]);
    assert_eq!(saved.alerts.iter().find(|a| a.id == "a9").and_then(|a| a.profile.as_deref()), Some("Late night"));

    let hotkeys: Vec<String> = saved.hotkeys.iter().map(|h| crate::quick::catalog::describe(&saved, &h.action)).collect();
    assert_eq!(hotkeys, ["Profile: Late night", "Profile: Default", "Look: Night"], "a look isn't a profile");
    assert_eq!(app.get("/api/hotkeys").await["hotkeys"][0]["what"], "Late night");

    // The rule goes on applying as the same rule: the next check changes nothing.
    profiles::check(&app.state, game_runs, &mut failed);
    let p = app.get("/api/profiles").await;
    assert_eq!((&p["active"], &p["auto_index"]), (&json!("Late night"), &json!(0)));
    profiles::check(&app.state, |_| false, &mut failed);
    let p = app.get("/api/profiles").await;
    assert_eq!((&p["active"], &p["auto"], &p["auto_index"]), (&json!("Late night"), &Value::Null, &Value::Null));
}

#[tokio::test]
async fn a_rename_is_refused_for_a_taken_or_bad_name_and_an_unknown_profile() {
    let app = TestApp::new("profile-rename-refused");
    night(&app).await;
    let (status, v) = rename(&app, "Night", json!("Default")).await;
    assert_eq!(status, StatusCode::CONFLICT, "{v}");
    assert_eq!(v["error"], "a profile named \"Default\" exists already");
    for bad in [json!(""), json!("   "), json!("x".repeat(65))] {
        let (status, v) = rename(&app, "Night", bad.clone()).await;
        assert_eq!(status, BAD, "{bad}: {v}");
        assert_eq!(v["error"], "profile names must be 1 to 64 characters");
    }
    assert_eq!(rename(&app, "Nope", json!("Other")).await.0, NOT_FOUND);
    assert_eq!(rename(&app, "Nope", json!("Nope")).await.0, NOT_FOUND);
    // Another field, or none.
    let (status, _) = app.send("POST", "/api/profiles/Night/rename", json!({ "to": "A", "x": 1 })).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    // Its own name: nothing to do. Another case is another name.
    assert_eq!(rename(&app, "Night", json!("Night")).await.0, OK);
    assert_eq!(rename(&app, "Night", json!("night")).await.0, OK);
    let p = app.get("/api/profiles").await;
    assert_eq!(p["profiles"], json!(["Default", "night"]));
    // Nothing else changed with the refusals.
    let saved = Config::load(&app.dir.join("config.json")).unwrap();
    assert_eq!(saved.games.auto_profiles[0].profile, "night");
    assert_eq!(saved.active_profile, "Default");
}

#[tokio::test]
async fn the_list_says_what_each_profile_sets() {
    let app = TestApp::new("profile-summary");
    night(&app).await;
    let scene = json!({
        "layers": [
            { "name": "Base", "effect": { "type": "solid", "color": "#112233" } },
            { "name": "Off", "enabled": false, "effect": { "type": "solid", "color": "#000000" } },
        ],
        "reactions": [ { "event": "game.kill", "effect": { "type": "flash", "color": "#ffffff" } } ],
        "devices": { "virtual:hub": { "layers": [ { "name": "Own", "effect": { "type": "solid", "color": "#00ff00" } } ] } },
    });
    let (status, v) = app.send("PUT", "/api/profiles/Mixed", scene).await;
    assert_eq!(status, OK, "{v}");
    let p = app.get("/api/profiles").await;
    let night = &p["summary"]["Night"];
    assert_eq!(night["layers"], json!([{ "name": "Warm", "effect": { "type": "solid", "color": "#ff8800" } }]));
    assert_eq!((&night["fans"], &night["gpu"], &night["reactions"], &night["own_devices"]), (&json!(1), &json!(1), &json!(0), &json!(0)));
    let mixed = &p["summary"]["Mixed"];
    assert_eq!(mixed["layers"].as_array().map(Vec::len), Some(1), "only the layers that are on: {mixed}");
    assert_eq!(mixed["own_layers"][0]["name"], "Own");
    assert_eq!((&mixed["own_devices"], &mixed["reactions"], &mixed["fans"], &mixed["gpu"]), (&json!(1), &json!(1), &json!(0), &json!(0)));
    assert_eq!(p["summary"].as_object().map(|m| m.len()), Some(3));
    assert_eq!(p["auto_index"], Value::Null);
}

#[tokio::test]
async fn a_copy_keeps_the_settings_of_devices_that_are_not_plugged_in() {
    let app = TestApp::new("profile-duplicate");
    night(&app).await;
    {
        // A mouse that isn't plugged in now: setting it anew is refused.
        let mut cfg = lock(&app.state.config);
        let night = cfg.profile_settings.get_mut("Night").unwrap();
        night.devices = serde_json::from_value(json!({ "gone:mouse": { "dpi": 1600 } })).unwrap();
    }
    let (status, v) = app.send("POST", "/api/profiles/Night/duplicate", json!({ "to": " Night 2 " })).await;
    assert_eq!((status, &v["name"]), (OK, &json!("Night 2")), "{v}");
    assert_eq!(app.get("/api/profiles/Night%202").await["layers"][0]["name"], "Warm");
    let s = app.get("/api/profiles/Night%202/settings").await;
    assert_eq!(s["fans"]["virtual:hub"]["port2"]["duty"], 40);
    assert_eq!(s["gpu"], json!({ "demo:gpu0": "default" }));
    assert_eq!(s["devices"]["gone:mouse"]["dpi"], 1600);
    // The original is as it was, and what switches to it still does.
    assert_eq!(app.get("/api/profiles/Night/settings").await["devices"]["gone:mouse"]["dpi"], 1600);
    let saved = Config::load(&app.dir.join("config.json")).unwrap();
    assert!(saved.profiles.contains_key("Night 2") && saved.profile_settings.contains_key("Night 2"));
    assert!(saved.games.auto_profiles.iter().all(|r| r.profile != "Night 2"));
    // A taken name, an unknown profile, a bad name.
    let (status, _) = app.send("POST", "/api/profiles/Night/duplicate", json!({ "to": "Default" })).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(app.send("POST", "/api/profiles/Nope/duplicate", json!({ "to": "X" })).await.0, NOT_FOUND);
    assert_eq!(app.send("POST", "/api/profiles/Night/duplicate", json!({ "to": "" })).await.0, BAD);
}
