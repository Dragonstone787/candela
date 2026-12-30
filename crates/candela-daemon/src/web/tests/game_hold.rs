//! Graphics card and RAM lighting holding still during games, over HTTP: the
//! setting, each device's `held` and the status.

use super::*;
use std::collections::BTreeSet;

#[tokio::test]
async fn the_setting_is_off_by_default_and_can_be_turned_on() {
    let app = TestApp::new("game-hold-setting");
    assert_eq!(app.get("/api/settings").await["hold_in_games"], false);
    let (status, v) = app.send("PATCH", "/api/settings", json!({ "hold_in_games": true })).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(app.get("/api/settings").await["hold_in_games"], true);
    let saved: Value = serde_json::from_slice(&std::fs::read(app.dir.join("config.json")).unwrap()).unwrap();
    assert_eq!(saved["hold_in_games"], true);
    let (status, _) = app.send("PATCH", "/api/settings", json!({ "hold_in_games": "yes" })).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn devices_and_the_status_say_what_holds() {
    let app = TestApp::new("game-hold-devices");
    let hold = app.get("/api/status").await["game_hold"].clone();
    assert_eq!(hold["holding"], false, "{hold}");
    assert_eq!(app.device("virtual:gpu").await["held"], false);

    let gpu = BTreeSet::from(["virtual:gpu".to_string()]);
    app.state.devices.light_up(&gpu);
    app.state.devices.set_held(&gpu);
    assert_eq!(app.device("virtual:gpu").await["held"], true);
    assert_eq!(app.device("virtual:ram1").await["held"], false);
    app.state.devices.set_held(&BTreeSet::new());
    assert_eq!(app.device("virtual:gpu").await["held"], false);
}

/// The reason can name a program that runs: other computers don't get it.
#[tokio::test]
async fn only_this_pc_is_told_which_program_it_holds_for() {
    let app = TestApp::new("game-hold-private");
    let gpu = BTreeSet::from(["virtual:gpu".to_string()]);
    app.state.devices.light_up(&gpu);
    app.state.devices.set_held(&gpu);
    *lock(&app.state.game_hold) = crate::game_hold::HoldStatus {
        devices: vec!["virtual:gpu".into()],
        holding: true,
        reason: Some("game.exe fills the screen".into()),
    };
    assert_eq!(app.get("/api/status").await["game_hold"]["reason"], "game.exe fills the screen");
    let (status, v) = app.lan_call("GET", "/api/status", None).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["game_hold"], json!({ "devices": ["virtual:gpu"], "holding": true, "reason": null }));
}
