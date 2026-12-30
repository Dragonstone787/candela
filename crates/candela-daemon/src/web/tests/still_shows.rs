//! What a device that only takes still colours shows, over HTTP.

use super::{BAD, LOOPBACK, NOT_FOUND, OK, TestApp, setup};
use crate::config::{DeviceSettings, StillShows};
use crate::devices::testing::Keeper;
use crate::state::lock;
use serde_json::{Value, json};
use std::time::Duration;

const LAMP: &str = "/api/devices/virtual:lamp";

/// What the lamp is saved to show, and what the render loop goes by.
fn chosen(app: &TestApp) -> (Option<StillShows>, StillShows) {
    let saved = lock(&app.state.config).device("virtual:lamp").still_shows;
    let key = app.state.devices.frame_keys()["virtual:lamp"];
    (saved, lock(&app.state.still_shows)[&key].0)
}

#[tokio::test]
async fn a_device_that_only_takes_still_colours_shows_what_is_chosen() {
    let app = TestApp::new("still-shows");
    app.wait_state("virtual:lamp", "running").await;
    let effects = ["Breathing", "Colour cycle", "Rainbow wave"];
    assert_eq!(
        app.device("virtual:lamp").await["still"],
        json!({ "shows": "effect", "effects": effects, "plays": null })
    );
    assert_eq!(app.device("virtual:keyboard").await["still"], Value::Null);
    assert_eq!(chosen(&app), (None, StillShows::Effect));

    let starts = |app: &TestApp| {
        let all = app.state.devices.snapshot();
        all.into_iter()
            .find(|d| d.info.id == "virtual:lamp")
            .unwrap()
            .status
            .starts
    };
    let started = starts(&app);
    for (shows, saved, now) in [
        ("accent", Some(StillShows::Accent), StillShows::Accent),
        ("colour", Some(StillShows::Colour), StillShows::Colour),
        ("effect", None, StillShows::Effect),
    ] {
        let revision = lock(&app.state.engine).revision();
        let (status, v) = app
            .send("PATCH", LAMP, json!({ "still_shows": shows }))
            .await;
        assert_eq!(status, OK, "{v}");
        assert_eq!(v["still"]["shows"], shows);
        assert_eq!(
            chosen(&app),
            (saved, now),
            "{shows}: the default is left out"
        );
        assert!(
            lock(&app.state.engine).revision() > revision,
            "the render loop looks again"
        );
    }
    assert_eq!(starts(&app), started, "not opened again");
}

#[tokio::test]
async fn what_a_device_cannot_show_is_refused_and_changes_nothing() {
    let app = TestApp::new("still-refused");
    let (plain, _) = Keeper::new("plain", Duration::from_millis(10), Vec::new());
    app.state
        .devices
        .adopt(Box::new(plain), &DeviceSettings::default());
    app.state.rebuild_engine();
    let still = app.device("virtual:plain").await["still"].clone();
    assert_eq!(
        still,
        json!({ "shows": "colour", "effects": [], "plays": null })
    );
    for (id, shows) in [
        ("virtual:keyboard", "accent"),
        ("virtual:plain", "effect"),
        ("virtual:lamp", "disco"),
    ] {
        let body = json!({ "still_shows": shows, "name": "Other" });
        let (status, v) = app.send("PATCH", &format!("/api/devices/{id}"), body).await;
        assert!(status.is_client_error(), "{id} {shows}: {v}");
        assert!(shows == "disco" || status == BAD, "{status}");
        assert_eq!(
            lock(&app.state.config).device(id),
            DeviceSettings::default(),
            "{id}"
        );
    }
    let (status, _) = app
        .send(
            "PATCH",
            "/api/devices/virtual:nobody",
            json!({ "still_shows": "accent" }),
        )
        .await;
    assert_eq!(status, NOT_FOUND);
    let (status, v) = app
        .send(
            "PATCH",
            "/api/devices/virtual:plain",
            json!({ "still_shows": "accent" }),
        )
        .await;
    assert_eq!((status, &v["still"]["shows"]), (OK, &json!("accent")));
}

/// The setup file and a backup bring the choice back, and the lamp goes by it at once.
#[tokio::test]
async fn an_import_and_a_backup_bring_the_choice_back() {
    let _one = setup::ONE_AT_A_TIME.lock().await;
    let app = TestApp::new("still-import");
    let accent = (Some(StillShows::Accent), StillShows::Accent);
    app.send("PATCH", LAMP, json!({ "still_shows": "accent" }))
        .await;
    let file = setup::export(&app, "/api/setup/export").await;
    let (status, v) = app.call("POST", "/api/setup/backups", None, &[]).await;
    assert_eq!(status, OK, "{v}");
    let backup = format!(
        "/api/setup/backups/{}/restore",
        v["backup"]["name"].as_str().unwrap()
    );

    app.send("PATCH", LAMP, json!({ "still_shows": "colour" }))
        .await;
    let (status, _, body) = setup::bytes(
        &app,
        LOOPBACK,
        "POST",
        "/api/setup/import?parts=devices",
        file,
    )
    .await;
    assert_eq!(status, OK, "{}", String::from_utf8_lossy(&body));
    assert_eq!(chosen(&app), accent);

    app.send("PATCH", LAMP, json!({ "still_shows": "effect" }))
        .await;
    let (status, v) = app
        .send("POST", &backup, json!({ "parts": ["devices"] }))
        .await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(chosen(&app), accent);
}
