//! Programs that start with a game, over HTTP: the rules' checks, that saving them
//! reloads no integration, and that other computers don't see them.

use super::{BAD, OK, TestApp};
use crate::state::lock;
use serde_json::{Value, json};

fn rule(program: &str) -> Value {
    json!({ "when": ["aces.exe", "StarCitizen.exe"], "program": program, "close": true })
}

#[tokio::test]
async fn rules_are_saved_whole_and_checked() {
    let app = TestApp::new("companions");
    assert_eq!(app.get("/api/settings").await["games"]["companions"], json!([]));
    let path = r"C:\Program Files (x86)\TrackIR5\TrackIR5.exe";
    let patch = json!({ "games": { "companions": [rule(&format!(" {path} "))] } });
    assert_eq!(app.send("PATCH", "/api/settings", patch).await.0, OK);
    let saved = app.get("/api/settings").await["games"]["companions"].clone();
    assert_eq!(
        saved,
        json!([{ "enabled": true, "name": "", "games": [], "when": ["aces.exe", "StarCitizen.exe"], "program": path, "args": "", "close": true }])
    );
    for (bad, why) in [
        (json!([rule("TrackIR5.exe")]), "games.companions: rule 1: program must be a full path"),
        (json!([rule(r"\\server\share\a.exe")]), "program must be a full path"),
        (json!([rule(r"C:\x\a.bat")]), "must be an .exe or a shortcut"),
        (json!([rule(r"C:\x\a.exe"), rule(r"c:\X\a.exe")]), "rule 2 starts the same program as rule 1"),
        (json!([{ "when": [], "program": r"C:\x\a.exe" }]), "name no program"),
        (json!([{ "when": [r"C:\games\aces.exe"], "program": r"C:\x\a.exe" }]), "file names, not paths"),
        (json!([{ "games": [r"C:\games\aces.exe"], "program": r"C:\x\a.exe" }]), "games takes file names, not paths"),
        (json!([{ "program": r"C:\x\a.exe" }]), "when"),
        (json!(vec![rule(r"C:\x\a.exe"); 65]), "at most 64 rules"),
    ] {
        let (status, v) = app.send("PATCH", "/api/settings", json!({ "games": { "companions": bad } })).await;
        assert_eq!(status, BAD, "{v}");
        assert!(v["error"].as_str().unwrap().contains(why), "{why}: {v}");
        assert_eq!(app.get("/api/settings").await["games"]["companions"], saved, "nothing changed");
    }
    // A rule of a game of the library alone, with the spaces around its name gone.
    let of_game = json!({ "games": { "companions": [{ "games": [" SpaceEngineers2.exe "], "program": path }] } });
    assert_eq!(app.send("PATCH", "/api/settings", of_game).await.0, OK);
    let now = app.get("/api/settings").await["games"]["companions"].clone();
    assert_eq!((&now[0]["games"], &now[0]["when"]), (&json!(["SpaceEngineers2.exe"]), &json!([])));
    // What became of it.
    let v = app.get("/api/games/companions").await;
    assert_eq!(v, json!({ "rules": [{ "program": path, "args": "", "state": "waiting" }] }));
    // The shortcuts to choose from (none outside Windows).
    let menu = app.get("/api/programs/start-menu").await;
    assert!(menu["programs"].is_array());
    if !cfg!(windows) {
        assert_eq!(menu["programs"], json!([]));
    }
}

#[tokio::test]
async fn other_computers_do_not_see_the_rules() {
    let app = TestApp::new("companions-lan");
    let patch = json!({ "games": { "companions": [rule(r"C:\Users\Jo\TrackIR5.exe")] } });
    assert_eq!(app.send("PATCH", "/api/settings", patch.clone()).await.0, OK);
    let (status, v) = app.lan_call("GET", "/api/settings", None).await;
    assert_eq!(status, OK);
    assert!(v["games"]["auto_profiles"].is_array(), "the rest is there");
    assert!(v["games"].get("companions").is_none());
    assert!(!v.to_string().contains("TrackIR5"));
    assert_eq!(app.lan_call("PATCH", "/api/settings", Some(patch)).await.0, super::FORBIDDEN);
}

#[test]
fn a_change_to_the_rules_reloads_no_integration() {
    let mut cfg = crate::config::Config::default();
    let patch = serde_json::from_value(json!({ "games": { "companions": [rule(r"C:\x\a.exe")] } })).unwrap();
    let Ok(fx) = super::super::apply_settings(&mut cfg, patch) else { panic!("refused") };
    assert_eq!(fx, super::super::SettingsEffects::default());
    assert_eq!(cfg.games.companions.len(), 1);
}

#[tokio::test]
async fn a_profile_file_neither_carries_nor_brings_rules() {
    let app = TestApp::new("companions-profile");
    lock(&app.state.config).games.companions = serde_json::from_value(json!([rule(r"C:\x\mine.exe")])).unwrap();
    let mut file = app.get("/api/profiles/Default/export").await;
    assert!(!file.to_string().contains("mine.exe"));
    file["companions"] = json!([rule(r"C:\x\evil.exe")]);
    file["games"] = json!({ "companions": [rule(r"C:\x\evil.exe")] });
    file["name"] = json!("Brought");
    let _ = app.send("POST", "/api/profiles/import", file).await;
    let rules = lock(&app.state.config).games.companions.clone();
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].program, r"C:\x\mine.exe");
}
