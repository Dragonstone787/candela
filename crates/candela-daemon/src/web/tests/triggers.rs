//! Automatic profile rules that wait for more than a program and a time, over HTTP.

use super::{BAD, OK, TestApp};
use crate::history::HistorySettings;
use crate::profiles;
use crate::state::{Live, lock};
use crate::triggers::Triggers;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

#[tokio::test]
async fn a_rule_follows_a_game_a_device_and_the_microphone_and_says_why() {
    let app = TestApp::new("triggers");
    let s = &app.state;
    for name in ["Game", "Fly", "Call"] {
        assert_eq!(app.send("PUT", &format!("/api/profiles/{name}"), json!({ "layers": [] })).await.0, OK);
    }
    // Set directly: changing them through the API starts the real rules thread.
    let rules = json!([
        { "profile": "Fly", "device": { "usb": "044f:0402", "name": "Joystick" }, "fullscreen_game": true },
        { "profile": "Game", "fullscreen_game": true },
        { "profile": "Call", "microphone": true, "pause_devices": ["virtual:ram1"] },
    ]);
    lock(&s.config).games.auto_profiles = serde_json::from_value(rules).unwrap();
    let mut failed = None;
    let mut run = |now: Triggers| {
        *lock(&s.triggers) = now;
        profiles::check(s, |_| false, &mut failed);
    };

    run(Triggers::with(true, false, &[]));
    let p = app.get("/api/profiles").await;
    assert_eq!((&p["active"], &p["selected"], &p["auto_index"]), (&json!("Game"), &json!("Default"), &json!(1)));
    assert_eq!(p["auto"]["fullscreen_game"], true);
    // The stick as well: its rule is above.
    run(Triggers::with(true, true, &["044f:0402"]));
    let p = app.get("/api/profiles").await;
    assert_eq!((&p["active"], &p["auto_index"], &p["paused"]), (&json!("Fly"), &json!(0), &json!(["virtual:ram1"])));
    assert_eq!(p["auto"]["device"], json!({ "usb": "044f:0402", "name": "Joystick" }));
    // Only the microphone, then nothing.
    run(Triggers::with(false, true, &["044f:0402"]));
    let p = app.get("/api/profiles").await;
    assert_eq!((&p["active"], &p["auto"]["microphone"]), (&json!("Call"), &json!(true)));
    let t = app.get("/api/triggers").await;
    assert_eq!(t["now"], json!({ "fullscreen_game": false, "microphone": true, "devices": ["044f:0402"] }));
    assert!(t.get("devices").is_none(), "only when asked for: {t}");
    // The demo's devices are made up: none of this computer's shows.
    let names: Vec<Value> = app.get("/api/triggers?devices=true").await["devices"].as_array().unwrap().iter().map(|d| d["name"].clone()).collect();
    assert_eq!(names, ["Joystick", "Webcam", "Wireless headset"]);
    run(Triggers::default());
    let p = app.get("/api/profiles").await;
    assert_eq!((&p["active"], &p["auto"]), (&json!("Default"), &json!(null)));
}

#[tokio::test]
async fn the_settings_take_and_show_the_new_conditions() {
    let app = TestApp::new("triggers-settings");
    let rule = json!({ "enabled": false, "process": "", "profile": "Default", "pause_devices": [],
        "fullscreen_game": true, "microphone": true, "device": { "usb": "044f:0402", "name": "Joystick" } });
    let (status, v) = app.send("PATCH", "/api/settings", json!({ "games": { "auto_profiles": [rule] } })).await;
    assert_eq!(status, OK, "{v}");
    // The API says `profile`, whatever the file calls it.
    assert_eq!(app.get("/api/settings").await["games"]["auto_profiles"], json!([rule]));
    // An unset condition isn't shown, so a rule of before looks as before.
    let plain = json!({ "enabled": false, "process": "a.exe", "profile": "Default", "pause_devices": [] });
    let mut with_nulls = plain.clone();
    with_nulls["fullscreen_game"] = json!(false);
    with_nulls["device"] = json!(null);
    let (status, v) = app.send("PATCH", "/api/settings", json!({ "games": { "auto_profiles": [with_nulls] } })).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(app.get("/api/settings").await["games"]["auto_profiles"], json!([plain]));

    for (bad, says) in [
        (json!({ "profile": "Default", "fullscreen_game": false }), "give a process, a time or another condition"),
        (json!({ "profile": "Default", "device": { "usb": "44F:402" } }), "device.usb must be"),
    ] {
        let (status, v) = app.send("PATCH", "/api/settings", json!({ "games": { "auto_profiles": [bad] } })).await;
        assert_eq!(status, BAD, "{v}");
        assert!(v["error"].as_str().unwrap().contains(says), "{v}");
    }
}

/// What no answer to another computer may say of the rules below; the last ones only
/// where nothing else is about microphones and plugs.
const PRIVATE: [&str; 6] = ["fullscreen_game", "044f", "Joystick", "microphone is in use", "microphone", "is plugged in"];

fn says_nothing_private(from: &str, v: &Value, words: &[&str]) {
    let text = v.to_string();
    for p in words {
        assert!(!text.contains(p), "{from} says {p}: {text}");
    }
}

/// A paired phone sees which profile runs, but not that it is because the microphone is
/// in use: not now, not in the settings, not in the history, not in a profile's file.
#[tokio::test(flavor = "multi_thread")]
async fn other_computers_do_not_learn_what_a_rule_waits_for() {
    let app = TestApp::new("triggers-elsewhere");
    let s = &app.state;
    assert!(s.history.open(&app.dir.join("history"), &HistorySettings::default()));
    assert_eq!(app.send("PUT", "/api/profiles/Call", json!({ "layers": [] })).await.0, OK);
    let rules = json!([
        { "profile": "Call", "microphone": true, "device": { "usb": "044f:0402", "name": "Joystick" }, "fullscreen_game": true },
        { "profile": "Call", "process": "teams.exe" },
    ]);
    lock(&s.config).games.auto_profiles = serde_json::from_value(rules).unwrap();
    *lock(&s.triggers) = Triggers::with(true, true, &["044f:0402"]);
    profiles::check(s, |_| false, &mut None);

    // This PC keeps everything.
    let p = app.get("/api/profiles").await;
    assert_eq!((&p["active"], &p["auto"]["microphone"], &p["auto"].get("private")), (&json!("Call"), &json!(true), &None));
    let e = app.get("/api/history/events").await;
    assert!(e.to_string().contains("Joystick is plugged in") && e.to_string().contains("the microphone is in use"), "{e}");
    assert!(!e.to_string().contains("elsewhere"), "{e}");
    let g = app.get("/api/settings").await;
    assert_eq!(g["games"]["auto_profiles"][0]["device"]["name"], "Joystick");

    // Another computer: that a rule runs it, and that there is more to it.
    let lan = async |uri: &str| {
        let (status, v) = app.lan_call("GET", uri, None).await;
        assert_eq!(status, OK, "{uri}: {v}");
        let rules = ["/api/profiles", "/api/history", "/api/settings"].iter().any(|u| uri.starts_with(u));
        // (The settings have the microphone lighting listens to.)
        says_nothing_private(uri, &v, if rules && uri != "/api/settings" { &PRIVATE } else { &PRIVATE[..4] });
        v
    };
    let p = lan("/api/profiles").await;
    assert_eq!((&p["active"], &p["auto_index"], &p["auto"]["private"]), (&json!("Call"), &json!(0), &json!(true)));
    let e = lan("/api/history/events").await;
    assert!(e.to_string().contains("Profile Call: an automatic rule applies"), "{e}");
    let g = lan("/api/settings").await;
    let rules = &g["games"]["auto_profiles"];
    says_nothing_private("the rules", rules, &PRIVATE);
    assert_eq!((&rules[0]["profile"], &rules[0]["private"]), (&json!("Call"), &json!(true)));
    assert_eq!((&rules[1]["process"], rules[1].get("private")), (&json!("teams.exe"), None), "a rule of before is as before");
    let file = lan("/api/profiles/Call/export").await;
    assert_eq!(file["auto_profiles"].as_array().map(Vec::len), Some(1), "{file}");
    assert!(file["holds"].to_string().contains("without 1 auto-profile rule: only an export on the PC itself has them"), "{file}");
    for uri in ["/api/status", "/api/signals", "/api/devices", "/api/alerts", "/api/quick"] {
        lan(uri).await;
    }
    assert_eq!(app.lan_call("GET", "/api/triggers", None).await.0, super::FORBIDDEN);

    // The status the pages get by themselves is one for this PC and one for the others.
    let mut heard = s.live.subscribe();
    s.live_clients.fetch_add(1, Ordering::SeqCst);
    let render = crate::render::spawn(Arc::clone(s)).unwrap();
    let (mut mine, mut theirs) = (Value::Null, Value::Null);
    while mine.is_null() || theirs.is_null() {
        match tokio::time::timeout(Duration::from_secs(20), heard.recv()).await.expect("a status") {
            Ok(Live::TextFor { here: true, text }) => mine = serde_json::from_str(&text).unwrap(),
            Ok(Live::TextFor { here: false, text }) => {
                theirs = serde_json::from_str(&text).unwrap();
                says_nothing_private("live, for others", &theirs, &PRIVATE[..4]);
                says_nothing_private("live, for others", &theirs["profile"], &PRIVATE);
            }
            Ok(Live::Text(text)) => says_nothing_private("live, for everybody", &serde_json::from_str(&text).unwrap(), &PRIVATE[..4]),
            _ => {}
        }
    }
    assert_eq!((&mine["type"], &mine["profile"]["auto"]["microphone"]), (&json!("status"), &json!(true)));
    assert_eq!((&theirs["type"], &theirs["profile"]["active"], &theirs["profile"]["auto"]["private"]), (&json!("status"), &json!("Call"), &json!(true)));
    s.shutdown.store(true, Ordering::SeqCst);
    render.join().unwrap();
}

/// A game that starts itself anew keeps its profile, its paused devices and its
/// monitors, which a rule for a program sets without waiting; a rule changed while the
/// game is gone ends at once.
#[tokio::test]
async fn a_game_that_restarts_keeps_its_profile_and_a_changed_rule_ends_it_at_once() {
    let app = TestApp::new("triggers-restart");
    let s = &app.state;
    assert_eq!(app.send("PUT", "/api/profiles/Game", json!({ "layers": [] })).await.0, OK);
    let rules = json!([{ "process": "game.exe", "profile": "Game", "pause_devices": ["virtual:ram1"] }]);
    lock(&s.config).games.auto_profiles = serde_json::from_value(rules).unwrap();
    let t0 = std::time::Instant::now();
    let mut failed = None;
    let mut look = |at: u64, running: &[&str]| {
        let rules = lock(&s.config).games.auto_profiles.clone();
        lock(&s.triggers).see_programs(t0 + Duration::from_secs(at), &rules, running);
        profiles::check(s, |p| running.iter().any(|r| p.eq_ignore_ascii_case(&format!("{r}.exe"))), &mut failed);
        lock(&s.profile).clone()
    };
    let p = look(0, &["game"]);
    assert_eq!((p.active.as_str(), p.paused.len()), ("Game", 1));
    assert!(s.started_by_a_program(), "its monitors are set without waiting");
    // Gone for 6 s while it starts again.
    for at in [2, 4, 6] {
        let p = look(at, &[]);
        assert_eq!((p.active.as_str(), p.paused.len()), ("Game", 1), "at {at} s");
    }
    assert_eq!(look(8, &["game"]).active, "Game");
    // Quit: back 10 s after it was first missed.
    assert_eq!(look(10, &[]).active, "Game");
    assert_eq!(look(18, &[]).active, "Game");
    let p = look(20, &[]);
    assert_eq!((p.active.as_str(), p.paused.len()), ("Default", 0));
    // Quit again, and the rule changed meanwhile: it ends at once.
    assert_eq!(look(22, &["game"]).active, "Game");
    assert_eq!(look(24, &[]).active, "Game");
    lock(&s.config).games.auto_profiles[0].pause_devices.clear();
    assert_eq!(look(25, &[]).active, "Default");
    // A profile chosen by hand counts at once, and its monitors wait as before.
    assert_eq!(look(26, &["game"]).active, "Game");
    assert_eq!(app.call("POST", "/api/profiles/Default/activate", None, &[]).await.0, OK);
    assert_eq!(s.active_profile(), "Default");
    assert!(!s.started_by_a_program());
}
