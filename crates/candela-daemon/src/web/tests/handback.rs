//! Handing devices back over HTTP: what goes together (the demo AIO and its
//! screen), staying closed through a rescan, taking back, what the fans are left at
//! (a channel in "hand back" mode on its own control) and the confirmation a fan
//! that nothing takes over needs, the fans following its sensors, a screen off with
//! its AIO, and this-PC-only.

use super::{BAD, FORBIDDEN, NOT_FOUND, OK, TestApp};
use crate::fans::{FanConfig, FanMode, OnExit};
use crate::state::lock;
use axum::http::StatusCode;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const BUSY: StatusCode = StatusCode::CONFLICT;
const AIO: &str = "/api/devices/virtual%3Aaio";
const AIO_SCREEN: &str = "/api/lcds/virtual_lcd%3Aaio";
const WIRELESS: &str = "/api/devices/virtual%3Awireless";

/// Waits until the answer to `GET uri` passes `ok`, and returns it.
async fn wait_for(app: &TestApp, uri: &str, ok: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let v = app.get(uri).await;
        if ok(&v) {
            return v;
        }
        assert!(Instant::now() < deadline, "{uri} never got there: {v}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn ids(list: &Value) -> Vec<&str> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].as_str().unwrap())
        .collect()
}

async fn post(app: &TestApp, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    app.call("POST", uri, body, &[]).await
}

#[tokio::test]
async fn the_aio_and_its_screen_are_handed_back_together_and_taken_back() {
    let app = TestApp::new("handback-aio");
    app.wait_state("virtual:aio", "running").await;
    let running = |v: &Value| v["status"]["state"] == "running";
    wait_for(&app, AIO_SCREEN, running).await;
    assert_eq!(app.device("virtual:aio").await["in_engine"], true);

    let plan = app.get(&format!("{AIO}/hand_back")).await;
    assert_eq!(ids(&plan["together"]), ["virtual:aio", "virtual_lcd:aio"]);
    // The Galahad II LCD's fans can't be handed back since the third check: nothing
    // else would set them, so handing back needs a confirmation. The pump isn't
    // managed: nothing changes for it.
    assert_eq!(
        (plan["confirm"].clone(), plan["handed_back"].clone()),
        (json!(true), Value::Null)
    );
    let fans = plan["fans"].as_array().unwrap();
    assert_eq!(fans.len(), 1, "{fans:?}");
    assert_eq!(
        (fans[0]["channel"].clone(), fans[0]["after"].clone()),
        (json!("fans"), json!("as_is"))
    );
    let (status, _) = post(&app, &format!("{AIO}/hand_back"), None).await;
    assert_eq!(status, BUSY, "not without the confirmation");

    let (status, v) = post(&app, &format!("{AIO}/hand_back"), Some(json!({"confirm": true}))).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["handed_back"]["by"], "user");
    assert_eq!(ids(&v["handed_back"]["with"]), ["virtual_lcd:aio"]);
    let since = v["handed_back"]["since"].clone();
    assert!(since.as_str().unwrap().ends_with('Z'), "{since}");
    let closed = |d: &Value| {
        d["status"]["state"] == "stopped"
            && d["status"]["health"] == "off"
            && !d["handed_back"].is_null()
    };
    let d = app.device("virtual:aio").await;
    assert!(closed(&d), "{d}");
    assert_eq!(d["in_engine"], false, "no frames for it");
    let l = wait_for(&app, AIO_SCREEN, |l| l["status"]["state"] == "stopped").await;
    assert_eq!(ids(&l["handed_back"]["with"]), ["virtual:aio"]);
    // The fans of a device handed back say so on the Cooling page.
    crate::fans::tick(&app.state);

    // A rescan keeps both closed; handing back again changes nothing.
    let (status, _) = post(&app, "/api/devices/rescan", None).await;
    assert_eq!(status, OK);
    assert!(closed(&app.device("virtual:aio").await));
    assert_eq!(app.get(AIO_SCREEN).await["status"]["state"], "stopped");
    let (status, v) = post(&app, &format!("{AIO}/hand_back"), Some(json!({}))).await;
    assert_eq!((status, v["handed_back"]["since"].clone()), (OK, since));

    // Taken back from the screen: both run again.
    let (status, v) = post(&app, &format!("{AIO_SCREEN}/take_back"), None).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(ids(&v["taken_back"]), ["virtual:aio", "virtual_lcd:aio"]);
    app.wait_state("virtual:aio", "running").await;
    wait_for(&app, AIO_SCREEN, running).await;
    let d = app.device("virtual:aio").await;
    assert_eq!(
        (d["handed_back"].clone(), d["in_engine"].clone()),
        (Value::Null, json!(true))
    );
    let (status, _) = post(&app, &format!("{AIO}/take_back"), None).await;
    assert_eq!(status, BUSY, "nothing to take back");
}

#[tokio::test]
async fn a_fan_that_nothing_takes_over_needs_a_confirmation() {
    let app = TestApp::new("handback-fans");
    app.wait_state("virtual:wireless", "running").await;
    // Not managed: it stays as it is, and nothing else would set it.
    let plan = app.get(&format!("{WIRELESS}/hand_back")).await;
    assert_eq!(plan["confirm"], true);
    let fan = &plan["fans"][0];
    assert_eq!(
        (fan["can_hand_back"].clone(), fan["after"].clone()),
        (json!(false), json!("as_is"))
    );
    assert!(
        fan["text"]
            .as_str()
            .unwrap()
            .ends_with("Nothing else sets its speed."),
        "{fan}"
    );
    // Managed and kept at its last speed on exit: the plan says which.
    let (status, v) = app
        .send(
            "PUT",
            "/api/fans/virtual%3Awireless/fans",
            json!({"mode": "fixed", "duty": 40, "on_exit": "keep", "response_s": 0}),
        )
        .await;
    assert_eq!(status, OK, "{v}");
    crate::fans::tick(&app.state);
    let plan = app.get(&format!("{WIRELESS}/hand_back")).await;
    let fan = &plan["fans"][0];
    assert_eq!(
        (fan["after"].clone(), fan["duty"].clone()),
        (json!("last_speed"), json!(40.0))
    );
    assert!(
        fan["text"]
            .as_str()
            .unwrap()
            .contains("stays at its last speed (40 %) until you take the device back"),
        "{fan}"
    );

    // Without the confirmation: nothing happens, and the answer is the plan.
    let (status, v) = post(&app, &format!("{WIRELESS}/hand_back"), None).await;
    assert_eq!(
        (status, v["needs_confirm"].clone()),
        (BUSY, json!(true)),
        "{v}"
    );
    assert_eq!(v["fans"], plan["fans"]);
    assert_eq!(
        app.device("virtual:wireless").await["status"]["state"],
        "running"
    );
    let (status, v) = post(
        &app,
        &format!("{WIRELESS}/hand_back"),
        Some(json!({"confirm": true})),
    )
    .await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["fans"], plan["fans"]);
    assert_eq!(
        app.device("virtual:wireless").await["status"]["health"],
        "off"
    );
    // Its fan on the Cooling page: not driven, and why.
    crate::fans::tick(&app.state);
    let all = app.get("/api/fans").await;
    let ch = all["channels"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["device"] == "virtual:wireless")
        .unwrap();
    assert_eq!(
        (ch["state"].clone(), ch["error"].clone()),
        (json!("error"), json!("the device is handed back"))
    );
}

#[tokio::test]
async fn a_pump_is_never_left_below_its_floor() {
    let app = TestApp::new("handback-floor");
    app.wait_state("virtual:aio", "running").await;
    // Settings from elsewhere that would leave the pump (floor 50 %) at 10 %.
    let mut pump = std::collections::BTreeMap::new();
    pump.insert(
        "pump".to_string(),
        FanConfig {
            mode: FanMode::Fixed,
            duty: Some(70.0),
            on_exit: Some(OnExit::Duty),
            exit_duty: Some(10.0),
            ..Default::default()
        },
    );
    lock(&app.state.config)
        .fans
        .insert("virtual:aio".into(), pump);
    let plan = app.get(&format!("{AIO}/hand_back")).await;
    let fan = &plan["fans"][0];
    assert_eq!(
        (fan["after"].clone(), fan["duty"].clone()),
        (json!("duty"), json!(50.0)),
        "{fan}"
    );
    // The pump needs no confirmation; the fans do, which can't be handed back since
    // the third check.
    assert_eq!(
        (plan["fans"][1]["channel"].clone(), plan["fans"][1]["after"].clone()),
        (json!("fans"), json!("as_is"))
    );
    assert_eq!(plan["fans"].as_array().unwrap().len(), 2);
    assert_eq!(plan["confirm"], true, "for the fans, not the pump");
}

#[tokio::test]
async fn a_channel_in_hand_back_mode_goes_back_to_its_own_control() {
    let app = TestApp::new("handback-own-control");
    app.wait_state("virtual:aio", "running").await;
    // "Hand back" mode, kept as it is on exit: on its own control already, not at
    // a speed Candela set.
    let mut pump = std::collections::BTreeMap::new();
    pump.insert(
        "pump".to_string(),
        FanConfig {
            mode: FanMode::Hardware,
            on_exit: Some(OnExit::Keep),
            ..Default::default()
        },
    );
    lock(&app.state.config)
        .fans
        .insert("virtual:aio".into(), pump);
    let plan = app.get(&format!("{AIO}/hand_back")).await;
    let fan = &plan["fans"][0];
    assert_eq!(
        (fan["after"].clone(), fan["duty"].clone()),
        (json!("hardware"), Value::Null),
        "{fan}"
    );
    assert!(
        fan["text"]
            .as_str()
            .unwrap()
            .ends_with(": goes back to its own control (the motherboard or the device)."),
        "{fan}"
    );
    // Only the fans, which can't be handed back since the third check, ask for one.
    assert_eq!(plan["fans"][1]["after"], "as_is");
    assert_eq!(plan["confirm"], true);
}

#[tokio::test]
async fn the_plan_lists_the_fans_that_follow_its_sensors() {
    let app = TestApp::new("handback-following");
    app.wait_state("virtual:aio", "running").await;
    app.wait_state("virtual:hub", "running").await;
    let curve = |sensor: &str, others: &[&str]| FanConfig {
        mode: FanMode::Curve,
        sensor: Some(sensor.into()),
        sensors: Some(others.iter().map(|s| s.to_string()).collect()),
        fallback_duty: Some(80.0),
        ..Default::default()
    };
    let coolant = "sensor:virtual:aio/coolant";
    let mut hub = std::collections::BTreeMap::new();
    hub.insert("port1".to_string(), curve(coolant, &[]));
    hub.insert("port2".to_string(), curve(coolant, &["cpu.temp"]));
    hub.insert("port3".to_string(), curve("cpu.temp", &[]));
    lock(&app.state.config)
        .fans
        .insert("virtual:hub".into(), hub);
    let plan = app.get(&format!("{AIO}/hand_back")).await;
    let following = plan["following"].as_array().unwrap();
    let channels: Vec<&str> = following
        .iter()
        .map(|f| f["channel"].as_str().unwrap())
        .collect();
    assert_eq!(channels, ["port1", "port2"], "port3 follows the CPU only");
    // With no other sensor: its speed for a lost sensor.
    let only = &following[0];
    assert_eq!(
        (only["after"].clone(), only["duty"].clone()),
        (json!("fallback"), json!(80.0))
    );
    assert_eq!(
        only["text"],
        "Port 1 on UNI HUB SL-INF follows Galahad II LCD's coolant: it runs at 80 % (its speed \
         for a lost sensor) until you take Galahad II LCD back."
    );
    assert_eq!(
        (following[1]["after"].clone(), following[1]["duty"].clone()),
        (json!("others"), Value::Null)
    );
    // Their curves still drive them; the confirmation is for the AIO's own fans, which
    // can't be handed back since the third check.
    assert_eq!(plan["fans"].as_array().unwrap().len(), 1);
    assert_eq!(plan["fans"][0]["channel"], "fans");
    assert_eq!(plan["confirm"], true);
}

#[tokio::test]
async fn the_screen_of_an_aio_turned_off_is_off_with_it() {
    let app = TestApp::new("handback-off");
    app.wait_state("virtual:aio", "running").await;
    wait_for(&app, AIO_SCREEN, |l| l["status"]["state"] == "running").await;
    let off = |app: &TestApp| -> Vec<String> {
        let (seats, _) = crate::handback::seats(&app.state);
        seats
            .into_iter()
            .filter(|s| s.off)
            .map(|s| s.member.id)
            .collect()
    };
    assert!(off(&app).is_empty(), "{:?}", off(&app));
    lock(&app.state.config).devices.insert(
        "virtual:aio".into(),
        crate::config::DeviceSettings {
            enabled: false,
            ..Default::default()
        },
    );
    // Not open for a capture to watch: Candela doesn't drive either.
    assert_eq!(off(&app), ["virtual:aio", "virtual_lcd:aio"]);
}

#[tokio::test]
async fn handing_back_is_for_this_pc_and_for_devices_listed() {
    let app = TestApp::new("handback-checks");
    for uri in [
        "/api/devices/virtual%3Ahub/hand_back",
        "/api/devices/virtual%3Ahub/take_back",
    ] {
        let (status, _) = app.lan_call("POST", uri, None).await;
        assert_eq!(status, FORBIDDEN, "{uri}");
    }
    let (status, _) = app
        .lan_call("GET", "/api/devices/virtual%3Ahub/hand_back", None)
        .await;
    assert_eq!(status, OK, "the plan can be read");
    let (status, _) = post(&app, "/api/devices/nothing/hand_back", None).await;
    assert_eq!(status, NOT_FOUND);
    let (status, _) = post(&app, "/api/lcds/nothing/hand_back", None).await;
    assert_eq!(status, NOT_FOUND);
    let (status, _) = post(
        &app,
        "/api/devices/virtual%3Ahub/hand_back",
        Some(json!({"confirm": 1})),
    )
    .await;
    assert_eq!(status, BAD);
    let (status, _) = post(&app, "/api/devices/virtual%3Ahub/take_back", None).await;
    assert_eq!(status, BUSY, "not handed back");
    assert_eq!(app.device("virtual:hub").await["handed_back"], Value::Null);
}

#[tokio::test]
async fn handing_back_always_turns_it_off_and_taking_back_turns_it_on() {
    let app = TestApp::new("handback-always");
    app.wait_state("virtual:aio", "running").await;
    wait_for(&app, AIO_SCREEN, |l| l["status"]["state"] == "running").await;
    // (The confirmation: the AIO's fans can't be handed back since the third check.)
    let (status, v) =
        post(&app, &format!("{AIO}/hand_back"), Some(json!({"always": true, "confirm": true}))).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["handed_back"]["by"], "user");
    let enabled = |app: &TestApp| {
        let cfg = lock(&app.state.config);
        (cfg.device("virtual:aio").enabled, cfg.lcds.get("virtual_lcd:aio").map(|l| l.enabled))
    };
    assert_eq!(enabled(&app), (false, Some(false)), "saved: both stay with the other program");
    let d = app.device("virtual:aio").await;
    assert_eq!(d["enabled"], false);

    let (status, v) = post(&app, &format!("{AIO}/take_back"), None).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(ids(&v["taken_back"]), ["virtual:aio", "virtual_lcd:aio"]);
    assert_eq!(enabled(&app), (true, Some(true)));
    app.wait_state("virtual:aio", "running").await;
    wait_for(&app, AIO_SCREEN, |l| l["status"]["state"] == "running").await;
}

#[tokio::test]
async fn a_device_turned_off_is_taken_back_by_turning_it_on() {
    let app = TestApp::new("handback-off-take");
    app.wait_state("virtual:keyboard", "running").await;
    let kb = "/api/devices/virtual%3Akeyboard";
    let (status, v) = app.send("PATCH", kb, json!({"enabled": false})).await;
    assert_eq!(status, OK, "{v}");
    let (status, v) = post(&app, &format!("{kb}/take_back"), None).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(ids(&v["taken_back"]), ["virtual:keyboard"]);
    assert!(lock(&app.state.config).device("virtual:keyboard").enabled);
    app.wait_state("virtual:keyboard", "running").await;
}

#[tokio::test]
async fn a_program_hands_back_take_back_by_hand_holds_while_it_runs() {
    let app = TestApp::new("handback-app");
    app.wait_state("virtual:keyboard", "running").await;
    let st = std::sync::Arc::clone(&app.state);
    let o = tokio::task::spawn_blocking(move || crate::handback::hand_back_to_app(&st, "virtual:keyboard", "SignalRGB", false))
        .await
        .unwrap()
        .unwrap();
    assert!(o.ticket.is_some());
    let d = app.device("virtual:keyboard").await;
    assert_eq!(
        (d["handed_back"]["by"].clone(), d["handed_back"]["app"].clone()),
        (json!("app"), json!("SignalRGB"))
    );
    // Taken back by hand: not handed to SignalRGB again while it runs.
    let kb = "/api/devices/virtual%3Akeyboard";
    let (status, v) = post(&app, &format!("{kb}/take_back"), None).await;
    assert_eq!(status, OK, "{v}");
    let declined = app.state.handoff.declined();
    assert_eq!(declined.get("virtual:keyboard").map(String::as_str), Some("SignalRGB"));
    app.wait_state("virtual:keyboard", "running").await;
    // The user handing back what a program has makes it theirs.
    let st = std::sync::Arc::clone(&app.state);
    tokio::task::spawn_blocking(move || crate::handback::hand_back_to_app(&st, "virtual:keyboard", "SignalRGB", false))
        .await
        .unwrap()
        .unwrap();
    let (status, v) = post(&app, &format!("{kb}/hand_back"), None).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!((v["handed_back"]["by"].clone(), v["handed_back"]["app"].clone()), (json!("user"), Value::Null));
}

#[tokio::test]
async fn the_choice_to_hand_a_device_to_a_program_is_checked_and_saved() {
    let app = TestApp::new("handback-hand-to");
    app.wait_state("virtual:wireless", "running").await;
    let uri = format!("{WIRELESS}/hand_to");
    let d = app.device("virtual:wireless").await;
    assert_eq!(d["hand_to"], Value::Null, "Candela keeps it");
    let apps = d["hand_to_apps"].as_array().unwrap().clone();
    assert!(apps.contains(&json!("SignalRGB")), "{apps:?}");
    assert_eq!(d["left_to_app"], json!([]));

    let (status, _) = app.lan_call("PUT", &uri, Some(json!({"app": "SignalRGB"}))).await;
    assert_eq!(status, FORBIDDEN);
    let (status, v) = app.send("PUT", &uri, json!({"app": "Nothing"})).await;
    assert_eq!(status, BAD, "{v}");
    let (status, v) = app.send("PUT", &uri, json!({"app": "SignalRGB", "parts": ["s19"]})).await;
    assert_eq!(status, BAD, "no such part: {v}");
    let (status, _) = app.send("PUT", "/api/devices/nothing/hand_to", json!({"app": null})).await;
    assert_eq!(status, NOT_FOUND);
    // Its fan would stay at a speed: the user confirms first.
    let (status, v) = app.send("PUT", &uri, json!({"app": "SignalRGB"})).await;
    assert_eq!((status, v["needs_confirm"].clone()), (BUSY, json!(true)), "{v}");
    assert_eq!(lock(&app.state.config).device("virtual:wireless").hand_to, None);
    let (status, v) = app.send("PUT", &uri, json!({"app": "SignalRGB", "confirm": true})).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["hand_to"], json!({"app": "SignalRGB", "confirmed": true}));
    assert_eq!(
        lock(&app.state.config).device("virtual:wireless").hand_to.map(|h| h.app),
        Some("SignalRGB".to_string())
    );
    // Not running here: Candela keeps it meanwhile.
    assert_eq!(v["handed_back"], Value::Null);
    let (status, v) = app.send("PUT", &uri, json!({"app": null})).await;
    assert_eq!((status, v["hand_to"].clone()), (OK, Value::Null));
}
