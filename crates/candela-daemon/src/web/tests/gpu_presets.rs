//! GPU presets, and what a profile sets besides its lighting (fans and GPU presets),
//! over HTTP with the demo GPUs and fans: no test here touches a real card.

use super::*;

const GPU0: &str = "/api/gpu/demo%3Agpu0";
const GPU1: &str = "/api/gpu/demo%3Agpu1";
const PORT1: &str = "/api/fans/virtual%3Ahub/port1";
/// A body `deny_unknown_fields` refuses: axum's status for JSON that doesn't fit.
const UNFIT: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;

fn solid(color: &str) -> Value {
    json!({ "layers": [ { "name": "Solid", "effect": { "type": "solid", "color": color } } ], "reactions": [] })
}

/// The presets `GET /api/gpu` lists for the card `gpu`.
async fn presets(app: &TestApp, gpu: &str) -> Vec<Value> {
    app.get("/api/gpu").await["presets"][gpu]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

/// The demo NVIDIA card's power limit and core offset now.
async fn values(app: &TestApp) -> (f64, f64) {
    let all = app.get("/api/gpu").await;
    let g = all["gpus"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["id"] == "demo:gpu0")
        .unwrap()
        .clone();
    (
        g["power_limit"]["current"].as_f64().unwrap(),
        g["core_offset"]["current"].as_f64().unwrap(),
    )
}

/// A channel as `GET /api/fans` lists it.
async fn fan(app: &TestApp, device: &str, channel: &str) -> Value {
    let all = app.get("/api/fans").await;
    all["channels"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["device"] == device && c["channel"] == channel)
        .cloned()
        .unwrap_or_else(|| panic!("no channel {device} {channel}"))
}

/// Runs profile `name` and lets fan control take a look.
async fn activate(app: &TestApp, name: &str) {
    let (status, v) = app
        .send("POST", &format!("/api/profiles/{name}/activate"), json!({}))
        .await;
    assert_eq!(status, OK, "{v}");
    crate::fans::tick(&app.state);
}

#[tokio::test]
async fn presets_save_the_cards_values_and_apply_them_like_a_change() {
    let app = TestApp::new("gpu-presets");
    // "Default" is there before the user saves any.
    let list = presets(&app, "demo:gpu0").await;
    assert_eq!(list.len(), 1);
    assert_eq!(
        (&list[0]["id"], &list[0]["name"], &list[0]["builtin"]),
        (&json!("default"), &json!("Default"), &json!(true))
    );
    // The card's values now become the preset.
    let (status, v) = app
        .send(
            "PUT",
            GPU0,
            json!({"power_limit_w": 500, "core_offset_mhz": 100}),
        )
        .await;
    assert_eq!(status, OK, "{v}");
    let (status, v) = app
        .send(
            "POST",
            &format!("{GPU0}/presets"),
            json!({"name": " Quiet "}),
        )
        .await;
    assert_eq!(status, OK, "{v}");
    let quiet = &v["preset"];
    assert_eq!(
        (&quiet["id"], &quiet["name"]),
        (&json!("quiet"), &json!("Quiet"))
    );
    assert_eq!(
        (
            &quiet["values"]["power_limit_w"],
            &quiet["values"]["core_offset_mhz"],
            &quiet["values"]["mem_offset_mhz"]
        ),
        (&json!(500.0), &json!(100.0), &json!(0.0))
    );
    assert_eq!(quiet["used_by"], json!([]));
    assert_eq!(v["presets"].as_array().unwrap().len(), 2);
    let saved = Config::load(&app.state.config_path).unwrap();
    assert_eq!(saved.gpu.presets["demo:gpu0"][0].name, "Quiet");

    // Back at the defaults, the preset goes on trial like any change.
    let (status, _) = app.send("POST", &format!("{GPU0}/reset"), json!({})).await;
    assert_eq!(status, OK);
    assert_eq!(values(&app).await, (575.0, 0.0));
    let (status, v) = app
        .send(
            "POST",
            &format!("{GPU0}/presets/quiet/apply"),
            json!({"confirm_s": 15}),
        )
        .await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["preset"], "quiet");
    assert_eq!(v["trial"]["seconds_left"], 15.0);
    assert_eq!(v["gpu"]["power_limit"]["current"], 500.0);
    // Saved for "Apply at start" only once kept.
    assert!(lock(&app.state.config).gpu.saved.is_empty());
    let (status, v) = app.send("POST", &format!("{GPU0}/keep"), json!({})).await;
    assert_eq!(status, OK, "{v}");
    let kept = lock(&app.state.config).gpu.saved["demo:gpu0"].clone();
    assert_eq!(
        (kept.power_limit_w, kept.core_offset_mhz),
        (Some(500.0), Some(100.0))
    );

    // "Default" is Reset: the card's defaults, and nothing is left to apply at start.
    let (status, v) = app
        .call("POST", &format!("{GPU0}/presets/default/apply"), None, &[])
        .await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(
        (&v["preset"], &v["trial"]),
        (&json!("default"), &Value::Null)
    );
    assert_eq!(values(&app).await, (575.0, 0.0));
    assert!(lock(&app.state.config).gpu.saved.is_empty());
    // Without a trial a preset is saved at once, like a change.
    let (status, v) = app
        .call("POST", &format!("{GPU0}/presets/quiet/apply"), None, &[])
        .await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["trial"], Value::Null);
    assert_eq!(values(&app).await, (500.0, 100.0));
    assert_eq!(
        lock(&app.state.config).gpu.saved["demo:gpu0"].core_offset_mhz,
        Some(100.0)
    );
    // While a change waits to be kept, only a trial may join it.
    let (status, _) = app
        .send("PUT", GPU0, json!({"core_offset_mhz": 50, "confirm_s": 30}))
        .await;
    assert_eq!(status, OK);
    let (status, v) = app
        .call("POST", &format!("{GPU0}/presets/quiet/apply"), None, &[])
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{v}");
}

#[tokio::test]
async fn preset_names_values_and_the_built_in_default_are_checked() {
    let app = TestApp::new("gpu-presets-checks");
    let uri = format!("{GPU0}/presets");
    let (status, v) = app.send("POST", &uri, json!({"name": "Gaming"})).await;
    assert_eq!(status, OK, "{v}");
    for (body, why) in [
        (json!({"name": "gaming"}), "named \"gaming\" already"),
        (json!({"name": "default"}), "the card's own defaults"),
        (json!({"name": "  "}), "1 to 40 characters"),
        (json!({"name": "x".repeat(41)}), "1 to 40 characters"),
        // NVIDIA's driver has no voltage setting.
        (
            json!({"name": "Volts", "values": {"voltage_mv": 900}}),
            "no core voltage",
        ),
        (
            json!({"name": "Fast", "values": {"core_offset_mhz": 5000}}),
            "maximum",
        ),
        (
            json!({"name": "Fast", "values": {"fan_speed": 3}}),
            "unknown field \"fan_speed\"",
        ),
        (json!({"name": "Fast", "values": {}}), "at least one value"),
    ] {
        let (status, v) = app.send("POST", &uri, body.clone()).await;
        assert_eq!(status, BAD, "{body}: {v}");
        let error = v["error"].as_str().unwrap();
        assert!(error.contains(why), "{body}: {error}");
    }
    let (status, v) = app
        .send("POST", &uri, json!({"name": "Fast", "loud": true}))
        .await;
    assert_eq!(status, UNFIT, "{v}");

    // Given values are checked, then saved as they are.
    let body = json!({"name": "Fast", "values": {"core_offset_mhz": 150, "mem_offset_mhz": 500}});
    let (status, v) = app.send("POST", &uri, body).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["preset"]["id"], "fast");
    assert_eq!(
        v["preset"]["values"],
        json!({"core_offset_mhz": 150.0, "mem_offset_mhz": 500.0})
    );
    // Renamed, with other values; the id stays.
    let (status, v) = app
        .send(
            "PUT",
            &format!("{uri}/fast"),
            json!({"name": "Faster", "values": {"core_offset_mhz": 200}}),
        )
        .await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(
        (
            &v["preset"]["id"],
            &v["preset"]["name"],
            &v["preset"]["values"]
        ),
        (
            &json!("fast"),
            &json!("Faster"),
            &json!({"core_offset_mhz": 200.0})
        )
    );
    // Its own name again is no clash; another preset's is.
    let (status, _) = app
        .send("PUT", &format!("{uri}/fast"), json!({"name": "FASTER"}))
        .await;
    assert_eq!(status, OK);
    let (status, _) = app
        .send("PUT", &format!("{uri}/fast"), json!({"name": "Gaming"}))
        .await;
    assert_eq!(status, BAD);
    // The card's values now replace the preset's.
    let (status, v) = app
        .send("PUT", &format!("{uri}/fast"), json!({"current": true}))
        .await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["preset"]["values"]["core_offset_mhz"], 0.0);
    let (status, _) = app
        .send(
            "PUT",
            &format!("{uri}/fast"),
            json!({"current": true, "values": {"core_offset_mhz": 1}}),
        )
        .await;
    assert_eq!(status, BAD);

    // "Default" can't be changed or deleted.
    let (status, v) = app
        .send("PUT", &format!("{uri}/default"), json!({"name": "Mine"}))
        .await;
    assert_eq!(status, BAD, "{v}");
    let (status, _) = app
        .call("DELETE", &format!("{uri}/default"), None, &[])
        .await;
    assert_eq!(status, BAD);
    // Unknown presets and cards.
    for (method, path) in [
        ("PUT", format!("{uri}/nope")),
        ("DELETE", format!("{uri}/nope")),
        ("POST", format!("{uri}/nope/apply")),
    ] {
        let body = (method == "PUT").then(|| json!({"name": "X"}));
        let (status, v) = app.call(method, &path, body, &[]).await;
        assert_eq!(status, NOT_FOUND, "{method} {path}: {v}");
    }
    let (status, _) = app
        .send("POST", "/api/gpu/demo%3Agpu9/presets", json!({"name": "X"}))
        .await;
    assert_eq!(status, NOT_FOUND);
    let (status, v) = app
        .send(
            "POST",
            &format!("{uri}/gaming/apply"),
            json!({"confirm_s": 15, "now": true}),
        )
        .await;
    assert_eq!(status, BAD, "{v}");

    // Only this PC changes GPU presets.
    let (status, _) = app
        .lan_call("POST", &uri, Some(json!({"name": "LAN"})))
        .await;
    assert_eq!(status, FORBIDDEN);
    let (status, _) = app
        .lan_call("POST", &format!("{uri}/gaming/apply"), None)
        .await;
    assert_eq!(status, FORBIDDEN);
    let (status, _) = app.lan_call("DELETE", &format!("{uri}/gaming"), None).await;
    assert_eq!(status, FORBIDDEN);

    // An AMD card's values may be saved; applying them needs experimental drivers.
    let (status, v) = app
        .send(
            "POST",
            &format!("{GPU1}/presets"),
            json!({"name": "Undervolt"}),
        )
        .await;
    assert_eq!(status, OK, "{v}");
    assert!(v["preset"]["values"]["voltage_mv"].is_number(), "{v}");
    let (status, v) = app
        .call(
            "POST",
            &format!("{GPU1}/presets/undervolt/apply"),
            None,
            &[],
        )
        .await;
    assert_eq!(status, BAD, "{v}");
    assert!(v["error"].as_str().unwrap().contains("experimental"), "{v}");
}

#[tokio::test]
async fn deleting_a_preset_unlinks_the_profiles_that_apply_it() {
    let app = TestApp::new("gpu-presets-delete");
    let (status, _) = app
        .send(
            "POST",
            &format!("{GPU0}/presets"),
            json!({"name": "OC", "values": {"core_offset_mhz": 100}}),
        )
        .await;
    assert_eq!(status, OK);
    let (status, v) = app
        .send("PUT", "/api/profiles/Evening", solid("#ff8800"))
        .await;
    assert_eq!(status, OK, "{v}");
    let (status, v) = app
        .send(
            "PUT",
            "/api/profiles/Evening/settings",
            json!({"gpu": {"demo:gpu0": "oc"}}),
        )
        .await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(
        (&v["gpu"], &v["active"]),
        (&json!({"demo:gpu0": "oc"}), &json!(false))
    );
    let list = presets(&app, "demo:gpu0").await;
    assert_eq!(list[1]["used_by"], json!(["Evening"]));
    assert_eq!(list[0]["used_by"], json!([]));

    let (status, v) = app
        .call("DELETE", &format!("{GPU0}/presets/oc"), None, &[])
        .await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["unlinked"], json!(["Evening"]));
    assert_eq!(v["presets"].as_array().unwrap().len(), 1);
    // The profile had nothing else: its settings are gone.
    let v = app.get("/api/profiles/Evening/settings").await;
    assert_eq!((&v["gpu"], &v["fans"]), (&json!({}), &json!({})));
    let saved = Config::load(&app.state.config_path).unwrap();
    assert!(saved.gpu.presets.is_empty() && saved.profile_settings.is_empty());
}

#[tokio::test]
async fn a_profile_runs_its_fans_over_their_own_settings() {
    let app = TestApp::new("profile-fans");
    // Its own settings: 40 %, changing speed at once (a profile's speeds change at
    // the channel's own pace).
    let (status, _) = app
        .send(
            "PUT",
            PORT1,
            json!({"mode": "fixed", "duty": 40, "response_s": 0}),
        )
        .await;
    assert_eq!(status, OK);
    let (status, v) = app
        .send("PUT", "/api/profiles/Quiet", solid("#203040"))
        .await;
    assert_eq!(status, OK, "{v}");
    // The running profile ("Default") sets 70 %: at once, over the channel's 40 %.
    let body = json!({"fans": {"virtual:hub": {"port1": {"mode": "fixed", "duty": 70}}}});
    let (status, v) = app
        .send("PUT", "/api/profiles/Default/settings", body)
        .await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["active"], true);
    assert_eq!(
        v["fans"]["virtual:hub"]["port1"],
        json!({"mode": "fixed", "duty": 70})
    );
    let port1 = fan(&app, "virtual:hub", "port1").await;
    assert_eq!(port1["duty"], 70.0);
    assert_eq!(port1["config"]["duty"], 40.0, "its own settings stay");
    assert_eq!(
        (
            &port1["profile"]["name"],
            &port1["profile"]["config"]["duty"],
            &port1["profile"]["lost"]
        ),
        (&json!("Default"), &json!(70.0), &json!(false))
    );
    assert!(fan(&app, "virtual:hub", "port2").await["profile"].is_null());
    // A profile that doesn't set the channel: its own settings come back.
    activate(&app, "Quiet").await;
    let port1 = fan(&app, "virtual:hub", "port1").await;
    assert_eq!(port1["duty"], 40.0);
    assert!(port1["profile"].is_null());
    activate(&app, "Default").await;
    assert_eq!(fan(&app, "virtual:hub", "port1").await["duty"], 70.0);
    let saved = Config::load(&app.state.config_path).unwrap();
    assert_eq!(
        saved.profile_settings["Default"].fans["virtual:hub"]["port1"]["duty"],
        70
    );

    // A profile that sets a graphics card's fan takes it; one that doesn't hands it
    // back to the card.
    let body = json!({"fans": {"demo:gpu0": {"fan1": {"mode": "fixed", "duty": 50}}}});
    let (status, v) = app.send("PUT", "/api/profiles/Quiet/settings", body).await;
    assert_eq!(status, OK, "{v}");
    assert!(app.state.gpu.held_fans().is_empty(), "not before it runs");
    activate(&app, "Quiet").await;
    assert_eq!(app.state.gpu.held_fans(), [("demo:gpu0".to_string(), 0)]);
    assert_eq!(
        fan(&app, "demo:gpu0", "fan1").await["profile"]["name"],
        "Quiet"
    );
    activate(&app, "Default").await;
    assert!(app.state.gpu.held_fans().is_empty());

    // A profile following a shared curve that was deleted: the channel's own
    // settings run, and the page says why.
    let (status, v) = app
        .send(
            "POST",
            "/api/fans/curves",
            json!({"name": "Case", "sensors": ["cpu.temp"], "points": [[40, 30], [80, 100]]}),
        )
        .await;
    assert_eq!(status, OK, "{v}");
    let curve = v["id"].as_str().unwrap().to_string();
    let body = json!({"fans": {"virtual:hub": {"port1": {"mode": "curve", "curve": curve}}}});
    let (status, v) = app
        .send("PUT", "/api/profiles/Default/settings", body)
        .await;
    assert_eq!(status, OK, "{v}");
    let (status, v) = app
        .call("DELETE", &format!("/api/fans/curves/{curve}"), None, &[])
        .await;
    assert_eq!(status, OK, "only the profile follows it: {v}");
    crate::fans::tick(&app.state);
    let port1 = fan(&app, "virtual:hub", "port1").await;
    assert_eq!(
        (&port1["duty"], &port1["profile"]["lost"]),
        (&json!(40.0), &json!(true))
    );
}

#[tokio::test]
async fn profile_settings_are_checked() {
    let app = TestApp::new("profile-settings-checks");
    let uri = "/api/profiles/Default/settings";
    for (fans, want, why) in [
        (
            json!({"virtual:hub": {"port1": {"duty": 50}}}),
            BAD,
            "mode is missing",
        ),
        (
            json!({"virtual:hub": {"port1": {"mode": "fixed", "duty": 50, "label": "Front"}}}),
            BAD,
            "not \"label\"",
        ),
        (
            json!({"virtual:hub": {"port1": {"mode": "loud"}}}),
            BAD,
            "virtual:hub/port1",
        ),
        (
            json!({"virtual:hub": {"port1": {"mode": "fixed", "duty": 150}}}),
            BAD,
            "virtual:hub/port1",
        ),
        (
            json!({"virtual:hub": {"port1": {"mode": "curve", "curve": "nope"}}}),
            BAD,
            "no curve",
        ),
        (
            json!({"virtual:hub": {"port9": {"mode": "fixed", "duty": 50}}}),
            NOT_FOUND,
            "no fan channel",
        ),
    ] {
        let (status, v) = app.send("PUT", uri, json!({ "fans": fans })).await;
        assert_eq!(status, want, "{fans}: {v}");
        let error = v["error"].as_str().unwrap();
        assert!(error.contains(why), "{fans}: {error}");
    }
    let (status, v) = app
        .send("PUT", uri, json!({"gpu": {"demo:gpu0": "turbo"}}))
        .await;
    assert_eq!(status, BAD, "{v}");
    assert!(v["error"].as_str().unwrap().contains("no preset \"turbo\""));
    let (status, _) = app.send("PUT", uri, json!({"lights": {}})).await;
    assert_eq!(status, UNFIT);
    let (status, _) = app
        .send("PUT", "/api/profiles/Nope/settings", json!({"fans": {}}))
        .await;
    assert_eq!(status, NOT_FOUND);
    let (status, _) = app
        .call("GET", "/api/profiles/Nope/settings", None, &[])
        .await;
    assert_eq!(status, NOT_FOUND);
    assert!(lock(&app.state.config).profile_settings.is_empty());

    // Only this PC changes them, as on the Fan control and GPU pages.
    let fans = json!({"fans": {"virtual:hub": {"port2": {"mode": "preset", "preset": "quiet"}}}});
    let (status, _) = app.lan_call("PUT", uri, Some(fans.clone())).await;
    assert_eq!(status, FORBIDDEN);
    let (status, _) = app
        .lan_call("PUT", uri, Some(json!({"gpu": {"demo:gpu0": "default"}})))
        .await;
    assert_eq!(status, FORBIDDEN);
    assert!(lock(&app.state.config).profile_settings.is_empty());
    let (status, v) = app.send("PUT", uri, fans).await;
    assert_eq!(status, OK, "{v}");
    let (status, v) = app
        .send("PUT", uri, json!({"gpu": {"demo:gpu0": "default"}}))
        .await;
    assert_eq!(status, OK, "{v}");
    // Each part given replaces the profile's part; the other stays.
    assert_eq!(v["fans"]["virtual:hub"]["port2"]["preset"], "quiet");
    let (status, v) = app.send("PUT", uri, json!({"fans": {}})).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(
        (&v["fans"], &v["gpu"]),
        (&json!({}), &json!({"demo:gpu0": "default"}))
    );

    // A profile's settings go with it.
    let (status, _) = app
        .send("PUT", "/api/profiles/Evening", solid("#ff8800"))
        .await;
    assert_eq!(status, OK);
    let (status, _) = app
        .send(
            "PUT",
            "/api/profiles/Evening/settings",
            json!({"gpu": {"demo:gpu0": "default"}}),
        )
        .await;
    assert_eq!(status, OK);
    let (status, _) = app.call("DELETE", "/api/profiles/Evening", None, &[]).await;
    assert_eq!(status, OK);
    assert!(
        !lock(&app.state.config)
            .profile_settings
            .contains_key("Evening")
    );
}

#[tokio::test]
async fn a_paired_computer_makes_no_switch_that_changes_fans_or_cards() {
    let app = TestApp::new("profile-switch-lan");
    for name in ["Evening", "Movie", "Gaming"] {
        let (status, v) = app
            .send("PUT", &format!("/api/profiles/{name}"), solid("#ff8800"))
            .await;
        assert_eq!(status, OK, "{v}");
    }
    let switch = |name: &str| format!("/api/profiles/{name}/activate");
    // Profiles that set only lighting switch from a paired computer as before.
    let (status, v) = app.lan_call("POST", &switch("Evening"), None).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(app.state.active_profile(), "Evening");

    // "Gaming" sets a fan: switching to it, and away from it, stays with this PC.
    let quiet = json!({"fans": {"virtual:hub": {"port2": {"mode": "preset", "preset": "quiet"}}}});
    let (status, v) = app
        .send("PUT", "/api/profiles/Gaming/settings", quiet.clone())
        .await;
    assert_eq!(status, OK, "{v}");
    let (status, v) = app.lan_call("POST", &switch("Gaming"), None).await;
    assert_eq!(status, FORBIDDEN);
    let error = v["error"].as_str().unwrap();
    assert!(error.contains("changes fans, graphics cards, monitors or a mouse's settings"), "{error}");
    assert_eq!(app.state.active_profile(), "Evening");
    // Nor through quick control, by name or as the next one (Default, Evening, Gaming,
    // Movie), nor through Home Assistant while it may only change the lighting.
    let gaming = json!({"action": "profile", "name": "Gaming"});
    for body in [gaming.clone(), json!({"action": "profile_next"})] {
        let (status, v) = app.lan_call("POST", "/api/quick", Some(body)).await;
        assert_eq!(status, FORBIDDEN, "{v}");
        assert_eq!(v["error"], error);
    }
    assert_eq!(app.state.active_profile(), "Evening");
    let asked: crate::quick::Action = serde_json::from_value(gaming).unwrap();
    let mut control = crate::mqtt::Control::default();
    let refused = crate::mqtt::bridge::carry_out(&app.state, &control, &asked).unwrap_err();
    assert!(refused.contains("may only change the lighting"), "{refused}");
    assert_eq!(app.state.active_profile(), "Evening");
    control.cooling = true;
    crate::mqtt::bridge::carry_out(&app.state, &control, &asked).unwrap();
    assert_eq!(app.state.active_profile(), "Gaming");
    activate(&app, "Evening").await;
    activate(&app, "Gaming").await;
    assert_eq!(
        fan(&app, "virtual:hub", "port2").await["profile"]["name"],
        "Gaming"
    );
    let (status, _) = app.lan_call("POST", &switch("Evening"), None).await;
    assert_eq!(status, FORBIDDEN);
    assert_eq!(app.state.active_profile(), "Gaming");

    // A profile that sets the same is a switch of the lighting alone.
    let (status, v) = app.send("PUT", "/api/profiles/Movie/settings", quiet).await;
    assert_eq!(status, OK, "{v}");
    let (status, v) = app.lan_call("POST", &switch("Movie"), None).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(app.state.active_profile(), "Movie");

    // While a game's profile runs, a switch also replaces the one that comes back after
    // the game: "Movie" sets the fan as "Gaming" does, but "Evening" comes back.
    activate(&app, "Evening").await;
    app.state.run_profile(&mut lock(&app.state.profile), "Gaming").unwrap();
    let (status, _) = app.lan_call("POST", &switch("Movie"), None).await;
    assert_eq!(status, FORBIDDEN);
    assert_eq!(app.state.active_profile(), "Gaming");
    assert_eq!(lock(&app.state.config).active_profile, "Evening");
}

/// A profile's monitors: listed, checked, kept with the profile, and set while it
/// runs (the demo's two monitors).
#[tokio::test]
async fn a_profile_sets_monitors() {
    let app = TestApp::new("profile-displays");
    let v = app.get("/api/displays").await;
    if v["displays"][0]["id"] != "demo-display-1" {
        // This PC's own monitors: nothing here to pretend with.
        return;
    }
    assert_eq!((v["supported"].clone(), v["displays"][0]["hdr"].clone(), v["displays"][1]["hdr"].clone()), (json!(true), json!(false), Value::Null), "{v}");
    crate::displays::spawn(&app.state);

    let path = "/api/profiles/Default/settings";
    for bad in [json!({"displays": {"demo-display-1": {"refresh": 1}}}), json!({"displays": {"": {"hdr": true}}}), json!({"displays": {"demo-display-1": {"brightness": 101}}})] {
        assert_eq!(app.send("PUT", path, bad.clone()).await.0, BAD, "{bad}");
    }
    assert_eq!(app.send("PUT", path, json!({"displays": {"demo-display-1": {"contrast": 1}}})).await.0, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(app.lan_call("PUT", path, Some(json!({"displays": {}}))).await.0, FORBIDDEN);

    let (status, v) = app.send("PUT", path, json!({"displays": {"demo-display-1": {"hdr": true, "refresh": 120, "name": "Ultrawide"}, "demo-display-2": {}}})).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["displays"], json!({"demo-display-1": {"hdr": true, "refresh": 120, "name": "Ultrawide"}}), "one it sets nothing on isn't kept");
    assert_eq!(app.get("/api/profiles").await["summary"]["Default"]["displays"], 1);
    let is = async |hdr: bool, refresh: u32| {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            let one = app.get("/api/displays").await["displays"][0].clone();
            if one["hdr"] == hdr && one["refresh"] == refresh {
                return;
            }
            assert!(std::time::Instant::now() < until, "{one}");
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    };
    is(true, 120).await;
    assert_eq!(app.get(path).await["display_status"]["demo-display-1"]["state"], "applied");
    // Taken out of the profile: the monitor gets back what it had.
    assert_eq!(app.send("PUT", path, json!({"displays": {}})).await.0, OK);
    is(false, 165).await;
    app.state.displays.end(false);
}

/// A profile's mouse settings: checked, kept with the profile, set on the demo's mouse
/// while it runs and never saved on it; a change on the Mouse page is the mouse's own.
#[tokio::test]
async fn a_profile_sets_a_mouse_for_now() {
    let app = TestApp::new("profile-mouse");
    let mouse = "virtual:mouse";
    let path = "/api/profiles/Default/settings";
    let value = |d: &Value, key: &str| d["options"].as_array().unwrap().iter().find(|o| o["key"] == key).unwrap()["value"].clone();
    for (bad, status) in [
        (json!({ mouse: { "lift_off": "High" } }), BAD),
        (json!({ mouse: { "polling_rate": "300 Hz" } }), BAD),
        (json!({ mouse: { "dpi_1": [1] } }), BAD),
        (json!({ mouse: { "dpi_9": 800 } }), BAD),
        (json!({ "virtual:nobody": { "dpi_1": 800 } }), StatusCode::NOT_FOUND),
    ] {
        assert_eq!(app.send("PUT", path, json!({ "devices": bad.clone() })).await.0, status, "{bad}");
    }
    assert_eq!(app.lan_call("PUT", path, Some(json!({ "devices": {} }))).await.0, FORBIDDEN);

    let wish = json!({ mouse: { "dpi_2": 1600.4, "polling_rate": "8000 Hz" } });
    let (status, v) = app.send("PUT", path, json!({ "devices": wish })).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["devices"], json!({ mouse: { "dpi_2": 1600, "polling_rate": "8000 Hz" } }));
    assert_eq!(v["device_status"][mouse]["state"], "waiting", "{v}");
    assert_eq!(app.get("/api/profiles").await["summary"]["Default"]["devices"], 1);
    let becomes = async |state: &str| {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            let v = app.get(path).await;
            if v["device_status"][mouse]["state"] == state || (state.is_empty() && app.device(mouse).await["own_options"] == json!({})) {
                return;
            }
            assert!(std::time::Instant::now() < until, "{v}");
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    };
    becomes("applied").await;
    let (status, d) = app.send("POST", &format!("/api/devices/{mouse}/refresh"), json!({})).await;
    assert_eq!(status, OK, "{d}");
    assert_eq!((value(&d, "dpi_2"), value(&d, "motion_sync")), (json!(1600), json!(false)));
    assert_eq!(d["own_options"], json!({ "dpi_2": 800, "polling_rate": "1000 Hz", "motion_sync": true }));

    // Changed on its own page: the user's value counts now, and is the mouse's own.
    let (status, d) = app.send("PATCH", &format!("/api/devices/{mouse}"), json!({ "options": { "dpi_2": 900 } })).await;
    assert_eq!(status, OK, "{d}");
    assert_eq!((value(&d, "dpi_2"), value(&d, "polling_rate")), (json!(900), json!("8000 Hz")));
    assert_eq!(d["own_options"], json!({ "polling_rate": "1000 Hz", "motion_sync": true }));
    becomes("changed").await;

    // Whoever may only change the lighting can't switch to or from it.
    let (status, v) = app.send("PUT", "/api/profiles/Evening", app.get("/api/profiles/Default").await).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(app.lan_call("POST", "/api/profiles/Evening/activate", None).await.0, FORBIDDEN);

    // Taken out of the profile: its own values are back, the changed one among them.
    assert_eq!(app.send("PUT", path, json!({ "devices": {} })).await.0, OK);
    becomes("").await;
    let (_, d) = app.send("POST", &format!("/api/devices/{mouse}/refresh"), json!({})).await;
    assert_eq!((value(&d, "dpi_2"), value(&d, "polling_rate"), value(&d, "motion_sync")), (json!(900), json!("1000 Hz"), json!(true)));
}
