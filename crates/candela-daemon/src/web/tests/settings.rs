//! Profiles and settings over HTTP: numbers a setting can't hold are refused by
//! name, profiles go to files and come back, and settings patches keep the shape
//! of their sections.

use super::{BAD, OK, TestApp};
use crate::config::Config;
use crate::state::lock;
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[tokio::test]
async fn numbers_a_setting_cannot_hold_are_refused_by_name() {
    let app = TestApp::new("finite");
    let big = json!({ "layers": [ { "name": "Wave", "effect": { "type": "rainbow_wave", "angle": 1e39 } } ] });
    for uri in [
        "/api/scene",
        "/api/profiles/Big",
        "/api/devices/virtual:keyboard/scene",
        "/api/groups/memory/scene",
    ] {
        let (status, v) = app.send("PUT", uri, big.clone()).await;
        assert_eq!(status, BAD, "{uri}: {v}");
        assert_eq!(
            v["error"], "layers[0].effect.angle: 1e+39 is out of range",
            "{uri}"
        );
    }
    assert!(!lock(&app.state.config).profiles.contains_key("Big"));
    let fine = json!({ "layers": [ { "effect": { "type": "rainbow_wave", "angle": 3.4e38 } } ] });
    assert_eq!(app.send("PUT", "/api/profiles/Fine", fine).await.0, OK);
    for body in [json!({ "fps": 1e39 }), json!({ "brightness": -1e39 })] {
        let (status, v) = app.send("PATCH", "/api/settings", body.clone()).await;
        assert_eq!(status, BAD, "{body}: {v}");
        assert!(v["error"].as_str().unwrap().contains("out of range"), "{v}");
    }
    // What was saved reads back whole.
    assert!(
        Config::load(&app.dir.join("config.json"))
            .unwrap()
            .unreadable
            .is_empty()
    );
}

#[test]
fn settings_sections_refuse_numbers_they_cannot_hold() {
    #[derive(Default, Serialize, Deserialize)]
    struct Section {
        #[serde(default)]
        level: f32,
    }
    let ok: Section =
        super::super::merged(&Section::default(), &json!({ "level": 0.5 }), "test").unwrap();
    assert_eq!(ok.level, 0.5);
    let Err(e) = super::super::merged(&Section::default(), &json!({ "level": 1e39 }), "test")
    else {
        panic!("taken")
    };
    assert_eq!(e.1, "test.level: 1e+39 is out of range");
}

#[tokio::test]
async fn settings_sections_must_be_objects_and_keep_the_update_source() {
    let app = TestApp::new("settings-shape");
    let repo = crate::update::DEFAULT_REPO;
    // A section sent as anything but an object would replace it whole, past the
    // checks on its fields.
    for body in [
        json!({ "updates": ["evil/candela"] }),
        json!({ "updates": "evil/candela" }),
        json!({ "updates": 1 }),
        json!({ "games": [] }),
        json!({ "sensors": true }),
    ] {
        let (status, v) = app.send("PATCH", "/api/settings", body.clone()).await;
        assert_eq!(status, BAD, "{body}: {v}");
        assert!(
            v["error"].as_str().unwrap().contains("must be an object"),
            "{v}"
        );
    }
    assert_eq!(lock(&app.state.config).updates.repo, repo);
    // The repository may be sent back as it is (spaces aside), never changed.
    let (status, v) = app
        .send(
            "PATCH",
            "/api/settings",
            json!({ "updates": { "repo": format!(" {repo} "), "prerelease": true } }),
        )
        .await;
    assert_eq!(status, OK, "{v}");
    let updates = lock(&app.state.config).updates.clone();
    // `prerelease` (what older websites send) picks the beta channel.
    assert_eq!((updates.repo.as_str(), updates.channel), (repo, crate::update::Channel::Beta));
    for body in [
        json!({ "updates": { "repo": "evil/candela" } }),
        json!({ "updates": { "repo": null } }),
    ] {
        assert_eq!(app.send("PATCH", "/api/settings", body).await.0, BAD);
    }
    assert_eq!(lock(&app.state.config).updates.repo, repo);
}

#[tokio::test]
async fn profiles_are_exported_to_files_and_imported_back() {
    let app = TestApp::new("profile-files");
    let scene = json!({ "layers": [ { "name": "Warm", "effect": { "type": "solid", "color": "#ff8800" } } ] });
    assert_eq!(app.send("PUT", "/api/profiles/Night", scene).await.0, OK);

    // Exported: a file of its own, to download.
    let (status, file) = app
        .call("GET", "/api/profiles/Night/export", None, &[])
        .await;
    assert_eq!(status, OK, "{file}");
    assert_eq!(
        (&file["kind"], &file["format"], &file["name"]),
        (&json!("candela-profile"), &json!(2), &json!("Night"))
    );
    // What it holds, in words, for a person reading the file.
    assert_eq!(file["holds"], json!(["lighting: 1 layer"]));
    assert_eq!(file["scene"]["layers"][0]["name"], "Warm");
    assert!(
        file["exported_by"]
            .as_str()
            .unwrap()
            .starts_with("Candela ")
    );
    assert_eq!(
        app.call("GET", "/api/profiles/Nope/export", None, &[])
            .await
            .0,
        StatusCode::NOT_FOUND
    );

    // The same name again: refused unless replacing.
    let (status, v) = app.send("POST", "/api/profiles/import", file.clone()).await;
    assert_eq!(status, StatusCode::CONFLICT, "{v}");
    assert!(
        v["error"].as_str().unwrap().contains("\"replace\": true"),
        "{v}"
    );
    let mut changed = file.clone();
    changed["scene"]["layers"][0]["name"] = json!("Cool");
    changed["replace"] = json!(true);
    let (status, v) = app.send("POST", "/api/profiles/import", changed).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!((&v["name"], &v["replaced"], &v["format"]), (&json!("Night"), &json!(true), &json!(2)));
    assert_eq!(
        v["took"],
        json!({ "lighting": true, "fan_channels": 0, "fan_curves": 0, "gpu": 0, "auto_rules": 0 })
    );
    assert_eq!((&v["absent"], &v["skipped"]), (&json!([]), &json!([])));
    assert_eq!(
        lock(&app.state.config).profiles["Night"].layers[0].name,
        "Cool"
    );

    // Under another name, as a new profile; the running one takes it at once.
    let mut copy = file.clone();
    copy["name"] = json!("  Default  ");
    copy["replace"] = json!(true);
    let (status, v) = app.send("POST", "/api/profiles/import", copy).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(
        app.get("/api/scene").await["layers"][0]["name"],
        "Warm",
        "the active profile runs the import"
    );
    let mut new = file.clone();
    new["name"] = json!("Morning");
    let (status, v) = app.send("POST", "/api/profiles/import", new).await;
    assert_eq!((status, v["replaced"].clone()), (OK, json!(false)));
    let saved = Config::load(&app.dir.join("config.json")).unwrap();
    assert!(saved.profiles.contains_key("Morning"), "saved");

    // Checked like a profile saved from the website.
    let mut cases: Vec<(Value, StatusCode, &str)> = Vec::new();
    let with = |key: &str, value: Value| {
        let mut f = file.clone();
        f["replace"] = json!(true);
        f[key] = value;
        f
    };
    cases.push((
        with("kind", json!("candela-scene")),
        BAD,
        "not a Candela profile file",
    ));
    cases.push((with("format", json!(3)), BAD, "newer version"));
    cases.push((with("name", json!("")), BAD, "1 to 64 characters"));
    cases.push((with("replace", json!("yes")), BAD, "replace must be"));
    cases.push((
        with("scene", json!({ "layers": 5 })),
        StatusCode::UNPROCESSABLE_ENTITY,
        "scene: layers",
    ));
    let big = json!({ "layers": [ { "effect": { "type": "rainbow_wave", "scale": 1e39 } } ] });
    cases.push((
        with("scene", big),
        BAD,
        "scene: layers[0].effect.scale: 1e+39 is out of range",
    ));
    let unbuilt = json!({ "layers": [ { "effect": { "type": "fire", "palette": "nope" } } ] });
    cases.push((with("scene", unbuilt), BAD, "scene: "));
    let mut no_scene = file.clone();
    no_scene.as_object_mut().unwrap().remove("scene");
    cases.push((no_scene, BAD, "no scene"));
    for (body, expected, says) in cases {
        let (status, v) = app.send("POST", "/api/profiles/import", body.clone()).await;
        assert_eq!(status, expected, "{body}: {v}");
        assert!(v["error"].as_str().unwrap().contains(says), "{says} in {v}");
    }
    // A big file is refused before it is read.
    let huge = json!({ "kind": "candela-profile", "format": 1, "name": "Huge", "scene": { "layers": [] },
        "padding": "x".repeat(super::super::profile_files::IMPORT_LIMIT) });
    assert_eq!(
        app.send("POST", "/api/profiles/import", huge).await.0,
        StatusCode::PAYLOAD_TOO_LARGE
    );
    // A profile named "import" is still a profile like any other.
    assert_eq!(
        app.send("PUT", "/api/profiles/import", json!({ "layers": [] }))
            .await
            .0,
        OK
    );
    assert!(app.get("/api/profiles/import").await["layers"].is_array());
    assert_eq!(
        app.send("POST", "/api/profiles/Night", json!({})).await.0,
        StatusCode::METHOD_NOT_ALLOWED
    );
}

#[tokio::test]
async fn the_status_tells_how_the_configuration_is() {
    let app = TestApp::new("config-status");
    let status = app.get("/api/status").await;
    assert_eq!(
        status["config"],
        json!({ "recovered": null, "unreadable": 0, "save_error": null })
    );
}
