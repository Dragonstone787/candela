//! Elgato Wave Link over HTTP: the Wave Link module (Modules → Audio),
//! the card's status, its switches, its button and its setting, quick control's
//! re-arm and the hotkey action. First without the module, when nothing of it runs
//! or shows; then installed, against a fake Wave Link on 127.0.0.1 that the test
//! serves itself. The client looks only where the test says
//! (`AppState::wavelink_place`): the fake's port, in a port file in the test's own
//! folder, or no Wave Link at all; never this PC's. The fake answers in the shapes
//! of wavelink-ts's `PROTOCOL.md` (see `candela_audio::wavelink` for the source and
//! its licence).

use super::{BAD, FORBIDDEN, NOT_FOUND, OK, TestApp};
use crate::config::Config;
use crate::state::lock;
use crate::wavelink::NOT_INSTALLED;
use axum::Router;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::http::StatusCode;
use axum::routing::get;
use candela_audio::wavelink::{Discovery, MAX_EXCLUDED, Owner, PACKAGE, Timing};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const CONFLICT: StatusCode = StatusCode::CONFLICT;
const UNPROCESSABLE: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;

/// The requests that reach Wave Link (or would): the card's setting, button and
/// switches, and quick control's re-arm.
fn requests() -> [(&'static str, &'static str, Value); 4] {
    [
        ("PATCH", "/api/wavelink", json!({"auto_rearm": false})),
        ("POST", "/api/wavelink/rearm", json!({})),
        ("PUT", "/api/wavelink/effect", json!({"channel": "mic", "effect": "vf", "on": true})),
        ("POST", "/api/quick", json!({"action": "wavelink_rearm"})),
    ]
}

/// Short waits for the client, with this pause between switching an effect off
/// and on.
fn timing(gap: Duration) -> Timing {
    Timing {
        settle: Duration::from_millis(100),
        gap,
        retries: vec![Duration::from_millis(50); 3],
        search_first: Duration::from_millis(20),
        search_max: Duration::from_millis(100),
        not_installed: Duration::from_millis(200),
        tick: Duration::from_millis(10),
        ..Timing::default()
    }
}

/// Wave Link's port file in the test's own folder, naming `port`, and the client
/// told to look only there (no fallback ports). Returns the file.
fn look_at(app: &TestApp, port: u16, gap: Duration) -> PathBuf {
    let local = app.dir.join("Packages").join(PACKAGE).join("LocalState");
    std::fs::create_dir_all(&local).unwrap();
    let file = local.join("ws-info.json");
    std::fs::write(&file, format!(r#"{{"port": {port}}}"#)).unwrap();
    let discovery = Discovery { packages: Some(app.dir.join("Packages")), fallback: Vec::new() };
    *lock(&app.state.wavelink_place) = Some((discovery, timing(gap)));
    file
}

/// The Wave Link module as the Modules page lists it.
async fn module(app: &TestApp) -> Value {
    let v = app.get("/api/modules").await;
    v["modules"].as_array().unwrap().iter().find(|m| m["id"] == "wavelink").cloned().expect("the Wave Link module")
}

/// Installs or removes the module as the Modules page does.
async fn install(app: &TestApp, on: bool) {
    let (status, v) = app.send("PUT", "/api/modules/wavelink", json!({"installed": on})).await;
    assert_eq!((status, v["module"]["installed"].clone(), v["notes"].clone()), (OK, json!(on), json!([])), "{v}");
}

/// Whether a hotkey can be for it.
async fn hotkey_offered(app: &TestApp) -> bool {
    let list = app.get("/api/quick/actions").await;
    list["actions"].as_array().unwrap().iter().any(|a| a["id"] == "wavelink_rearm" && a["name"] == "Wave Link: re-arm effects")
}

/// A new hotkey for it, on Ctrl+Alt+W.
async fn set_hotkey(app: &TestApp) -> (axum::http::StatusCode, serde_json::Value) {
    app.send("POST", "/api/hotkeys", json!({"key": "Ctrl+Alt+W", "do": {"action": "wavelink_rearm"}})).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_the_module_nothing_of_wave_link_runs_or_shows() {
    let app = TestApp::new("wavelink-off");
    // Wave Link "on this PC": a fake and its port file, which nothing may look at
    // or connect to while the module isn't installed.
    let fake = Arc::new(Mutex::new(fake()));
    let port = serve(Arc::clone(&fake)).await;
    let file = look_at(&app, port, Duration::from_millis(5));
    crate::wavelink::start(&app.state);
    crate::wavelink::sync(&app.state);
    assert!(!app.state.wavelink.running());
    let v = app.get("/api/wavelink").await;
    assert_eq!((v["installed"].clone(), v["state"].clone()), (json!(false), json!("off")), "{v}");
    assert_eq!(v["supported"], cfg!(windows));
    assert_eq!((v["channels"].clone(), v["inputs"].clone()), (json!([]), json!([])));
    // Every request that would reach Wave Link: 404, as the module isn't installed.
    for (method, uri, body) in requests() {
        let (status, v) = app.send(method, uri, body).await;
        assert_eq!((status, v["error"].as_str()), (NOT_FOUND, Some(NOT_INSTALLED)), "{method} {uri}: {v}");
    }
    assert_eq!(lock(&app.state.config).wavelink, candela_audio::wavelink::Settings::default(), "nothing saved");
    // Other computers may look, not change: refused first, as with the module.
    let (status, v) = app.lan_call("GET", "/api/wavelink", None).await;
    assert_eq!((status, v["installed"].clone()), (OK, json!(false)));
    for (method, uri, body) in requests() {
        let (status, v) = app.lan_call(method, uri, Some(body)).await;
        assert_eq!(status, FORBIDDEN, "{method} {uri}: {v}");
    }
    // No hotkey action, and no hotkey can be set for it.
    assert!(!hotkey_offered(&app).await);
    let (status, v) = set_hotkey(&app).await;
    assert_eq!((status, v["error"].as_str()), (NOT_FOUND, Some(NOT_INSTALLED)), "{v}");
    // One set while the module was installed stays in the settings, but doesn't keep its
    // key from another action.
    let kept = json!({"id": "k1", "key": "Ctrl+Alt+W", "do": {"action": "wavelink_rearm"}});
    lock(&app.state.config).hotkeys.push(serde_json::from_value(kept).unwrap());
    let v = app.get("/api/hotkeys").await;
    assert_eq!(v["hotkeys"][0]["state"], "gone", "{v}");
    let (status, v) = app.send("POST", "/api/hotkeys", json!({"key": "Ctrl+Alt+W", "do": {"action": "lighting_toggle"}})).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["hotkeys"].as_array().unwrap().len(), 2, "{v}");
    // The Modules page: under Audio, not installed, pointed out while Wave
    // Link's port file is there.
    let m = module(&app).await;
    assert_eq!((m["name"].clone(), m["vendor"].clone(), m["kind"].clone()), (json!("Wave Link"), json!("Elgato"), json!("mic_effect")));
    assert_eq!((m["category"].clone(), m["installed"].clone(), m["found"].clone()), (json!("Audio"), json!(false), json!(1)), "{m}");
    for key in ["devices", "connected", "adds", "rules"] {
        assert_eq!(m[key], json!([]), "{key}");
    }
    std::fs::remove_file(&file).unwrap();
    assert_eq!(module(&app).await["found"], 0);
    // Not among the optional modules installed, and nothing looked for Wave Link.
    let status = app.get("/api/status").await;
    assert!(!status["optional_modules"].as_array().unwrap().contains(&json!("wavelink")), "{status}");
    crate::wavelink::sync(&app.state);
    app.state.wavelink.trigger(candela_audio::wavelink::Trigger::Wake);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(fake.lock().unwrap().opened, 0, "no connection to Wave Link");
    // A configuration from before Wave Link: its defaults, which don't install it.
    let old: Config = serde_json::from_str("{}").unwrap();
    assert_eq!(old.wavelink, candela_audio::wavelink::Settings::default());
    assert!(old.wavelink.auto_rearm && !old.wavelink.seen && old.wavelink.effects.is_empty());
    assert!(!crate::wavelink::enabled(&old));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn installed_the_client_starts_at_once_and_waits_for_wave_link() {
    let app = TestApp::new("wavelink-installed");
    // No Wave Link where the client looks (and never this PC's).
    let nowhere = Discovery { packages: None, fallback: Vec::new() };
    *lock(&app.state.wavelink_place) = Some((nowhere, timing(Duration::from_millis(5))));
    install(&app, true).await;
    assert!(app.state.wavelink.running(), "started by installing, without a restart");
    let v = wait_for(&app, "looking", |v| v["state"] == "absent").await;
    assert_eq!(v["installed"], true);
    assert_eq!(module(&app).await["found"], 0, "not on this PC");
    // The requests reach the client now: 409 while Wave Link isn't running.
    let absent = "Wave Link isn't running.";
    for (method, uri, body) in requests().into_iter().skip(1) {
        let (status, v) = app.send(method, uri, body).await;
        assert_eq!((status, v["error"].as_str()), (CONFLICT, Some(absent)), "{method} {uri}: {v}");
    }
    // An effect is named by its channel, or its device and input.
    for bad in [json!({"effect": "vf", "on": true}), json!({"channel": "mic", "effect": "vf"}), json!({"channel": "mic", "device": "d", "input": "i", "effect": "vf", "on": true})] {
        let (status, v) = app.send("PUT", "/api/wavelink/effect", bad.clone()).await;
        assert_eq!(status, UNPROCESSABLE, "{bad}: {v}");
    }
    // The setting goes through the client, which saves it.
    let (status, v) = app.send("PATCH", "/api/wavelink", json!({"auto_rearm": false})).await;
    assert_eq!((status, v["auto_rearm"].clone()), (OK, json!(false)), "{v}");
    until("saved", || !lock(&app.state.config).wavelink.auto_rearm).await;
    for bad in [json!({"auto_rearm": "no"}), json!({"effects": []})] {
        let (status, v) = app.send("PATCH", "/api/wavelink", bad.clone()).await;
        assert_eq!(status, BAD, "{bad}: {v}");
    }
    // The hotkey action is offered, and a hotkey can be set for it.
    assert!(hotkey_offered(&app).await);
    let (status, v) = set_hotkey(&app).await;
    assert_eq!(status, OK, "{v}");
    let status = app.get("/api/status").await;
    assert!(status["optional_modules"].as_array().unwrap().contains(&json!("wavelink")), "{status}");
    // Removed: the client stops and the routes refuse again. The hotkey and the
    // setting stay, for when it is installed again.
    install(&app, false).await;
    assert!(!app.state.wavelink.running());
    let v = app.get("/api/wavelink").await;
    assert_eq!((v["installed"].clone(), v["state"].clone(), v["auto_rearm"].clone()), (json!(false), json!("off"), json!(false)), "{v}");
    let (status, _) = app.send("POST", "/api/wavelink/rearm", json!({})).await;
    assert_eq!(status, NOT_FOUND);
    assert!(!hotkey_offered(&app).await);
    let saved = Config::load(&app.dir.join("config.json")).unwrap();
    assert!(saved.hotkeys.len() == 1 && !saved.wavelink.auto_rearm);
    assert!(!saved.modules.unwrap().iter().any(|m| m == "wavelink"));
}

/// What the fake Wave Link holds and has heard.
struct Fake {
    channels: Value,
    devices: Value,
    /// Every effect switched, `(effect, on)`, in order.
    switches: Vec<(String, bool)>,
    /// Connections taken, and those that ended.
    opened: usize,
    closed: usize,
}

/// A fake Wave Link 3.2.5: a "Microphone" channel with "Voice Focus" on and "EQ"
/// off, and a Wave:3 whose input has "Noise removal" on.
fn fake() -> Fake {
    Fake {
        channels: json!([{"id": "mic", "name": "Microphone", "type": "Hardware", "isMuted": false, "level": 1.0, "mixes": [],
                          "effects": [{"id": "vf", "name": "Voice Focus", "isEnabled": true, "isSupported": true},
                                      {"id": "eq", "name": "EQ", "isEnabled": false}]}]),
        devices: json!([{"id": "wave3", "name": "Wave:3", "deviceType": "commonWave", "inputs": [
                         {"id": "in1", "name": "Wave:3", "isMuted": false, "gain": {"value": 0.5},
                          "effects": [{"id": "nr", "name": "Noise removal", "isEnabled": true}]}]}]),
        switches: Vec::new(),
        opened: 0,
        closed: 0,
    }
}

/// Serves the fake on a port of 127.0.0.1 the system picks.
async fn serve(fake: Arc<Mutex<Fake>>) -> u16 {
    let app = Router::new().route(
        "/",
        get(move |ws: WebSocketUpgrade| {
            let fake = Arc::clone(&fake);
            async move { ws.on_upgrade(move |socket| session(socket, fake)) }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    port
}

async fn session(mut socket: WebSocket, fake: Arc<Mutex<Fake>>) {
    fake.lock().unwrap().opened += 1;
    while let Some(Ok(message)) = socket.recv().await {
        let Message::Text(text) = message else { continue };
        let replies = answer(&fake, text.as_str());
        for reply in replies {
            if socket.send(Message::Text(reply.into())).await.is_err() {
                fake.lock().unwrap().closed += 1;
                return;
            }
        }
    }
    fake.lock().unwrap().closed += 1;
}

/// The answer to a request, and the notification a switch brings.
fn answer(fake: &Mutex<Fake>, text: &str) -> Vec<String> {
    let request: Value = serde_json::from_str(text).unwrap_or(Value::Null);
    let id = request["id"].clone();
    let params = &request["params"];
    let mut f = fake.lock().unwrap();
    let mut out = Vec::new();
    let result = match request["method"].as_str().unwrap_or_default() {
        "getApplicationInfo" => json!({"appID": "EWL", "operatingSystem": "windows", "name": "Elgato Wave Link", "version": "3.2.5.3731", "build": 3731, "interfaceRevision": 1}),
        "getInputDevices" => json!({"inputDevices": f.devices}),
        "getChannels" => json!({"channels": f.channels}),
        "getMixes" => json!({"mixes": [{"id": "stream_mix", "name": "Stream Mix", "level": 1.0, "isMuted": false}]}),
        "setChannel" => {
            let change = params["effects"][0].clone();
            flip(&mut f.channels[0]["effects"], &change);
            f.switches.push((change["id"].as_str().unwrap_or_default().to_owned(), change["isEnabled"] == true));
            out.push(json!({"jsonrpc": "2.0", "method": "channelChanged", "params": {"id": "mic", "effects": f.channels[0]["effects"]}}));
            json!({})
        }
        "setInputDevice" => {
            let change = params["inputs"][0]["effects"][0].clone();
            flip(&mut f.devices[0]["inputs"][0]["effects"], &change);
            f.switches.push((change["id"].as_str().unwrap_or_default().to_owned(), change["isEnabled"] == true));
            out.push(json!({"jsonrpc": "2.0", "method": "inputDeviceChanged", "params": {"id": "wave3", "inputs": f.devices[0]["inputs"]}}));
            json!({})
        }
        _ => return vec![json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "Method not found"}}).to_string()],
    };
    out.insert(0, json!({"jsonrpc": "2.0", "id": id, "result": result}));
    out.iter().map(Value::to_string).collect()
}

fn flip(effects: &mut Value, change: &Value) {
    if let Some(effect) = effects.as_array_mut().and_then(|l| l.iter_mut().find(|e| e["id"] == change["id"])) {
        effect["isEnabled"] = change["isEnabled"].clone();
    }
}

/// Asks `GET /api/wavelink` until `f` holds.
async fn wait_for(app: &TestApp, what: &str, f: impl Fn(&Value) -> bool) -> Value {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        let v = app.get("/api/wavelink").await;
        if f(&v) {
            return v;
        }
        assert!(Instant::now() < end, "timed out waiting: {what}: {v}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Waits until `f` holds.
async fn until(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !f() {
        assert!(Instant::now() < end, "timed out waiting: {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_card_follows_wave_link_and_removing_the_module_closes_the_connection() {
    let app = TestApp::new("wavelink-fake");
    let fake = Arc::new(Mutex::new(fake()));
    let port = serve(Arc::clone(&fake)).await;
    // A pause between off and on long enough to remove the module in it.
    look_at(&app, port, Duration::from_millis(150));
    install(&app, true).await;

    // Connected: the card's lists, and Wave Link remembered as seen.
    let v = wait_for(&app, "connected", |v| v["state"] == "connected").await;
    assert_eq!((v["version"].clone(), v["seen"].clone(), v["installed"].clone()), (json!("3.2.5.3731"), json!(true), json!(true)));
    assert_eq!(v["channels"][0]["name"], "Microphone");
    assert_eq!(v["channels"][0]["effects"][0], json!({"channel": "mic", "effect": "vf", "name": "Voice Focus", "on": true, "wanted": true, "supported": true}));
    assert_eq!(v["inputs"][0]["effects"][0], json!({"device": "wave3", "input": "in1", "effect": "nr", "name": "Noise removal", "on": true, "wanted": true, "supported": true}));
    assert_eq!((v["inputs"][0]["device_name"].clone(), v["inputs"][0]["wave"].clone()), (json!("Wave:3"), json!(true)));
    assert_eq!(v["mixes"], json!([{"id": "stream_mix", "name": "Stream Mix"}]));
    // Installed mid-session: no window, nothing switched.
    assert!(v["window"].is_null() && v["last"].is_null(), "{v}");
    assert!(lock(&app.state.config).wavelink.seen);
    // Once the lists settle, the effects are remembered as they are.
    until("remembered", || lock(&app.state.config).wavelink.effects.len() == 3).await;
    assert!(fake.lock().unwrap().switches.is_empty());
    assert!(hotkey_offered(&app).await);
    assert_eq!(module(&app).await["found"], 1, "Wave Link's port file is there");

    // The card's switch: Wave Link's, and what Candela remembers; the answer shows it.
    let (status, v) = app.send("PUT", "/api/wavelink/effect", json!({"channel": "mic", "effect": "eq", "on": true})).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!((v["channels"][0]["effects"][1]["on"].clone(), v["channels"][0]["effects"][1]["wanted"].clone()), (json!(true), json!(true)), "{v}");
    assert_eq!(fake.lock().unwrap().switches, [("eq".to_owned(), true)]);
    let eq = lock(&app.state.config).wavelink.effects.iter().find(|w| w.key.effect == "eq").map(|w| w.on);
    assert_eq!(eq, Some(true));
    // Effects Wave Link doesn't list can't be switched.
    let (status, v) = app.send("PUT", "/api/wavelink/effect", json!({"device": "wave3", "input": "in1", "effect": "clipguard", "on": false})).await;
    assert_eq!(status, NOT_FOUND, "{v}");
    assert_eq!(fake.lock().unwrap().switches.len(), 1);

    // The button: busy at once, then done: each effect that should be on, off and on.
    let (status, v) = app.send("POST", "/api/wavelink/rearm", json!({})).await;
    assert_eq!((status, v["busy"].clone()), (OK, json!("rearming")), "{v}");
    let v = wait_for(&app, "re-armed", |v| v["last"]["cause"] == "request" && v["busy"].is_null()).await;
    assert_eq!((v["last"]["outcome"].clone(), v["last"]["rearmed"].clone()), (json!("done"), json!(3)), "{v}");
    let on_off = |id: &str| [(id.to_owned(), false), (id.to_owned(), true)];
    let expected: Vec<(String, bool)> = [("eq".to_owned(), true)].into_iter().chain(on_off("vf")).chain(on_off("eq")).chain(on_off("nr")).collect();
    assert_eq!(fake.lock().unwrap().switches, expected);
    // Quick control's re-arm (the Stream Deck plugin's, and the hotkey's) does the same.
    let (status, v) = app.send("POST", "/api/quick", json!({"action": "wavelink_rearm"})).await;
    assert_eq!(status, OK, "{v}");
    until("re-armed again", || fake.lock().unwrap().switches.len() == 13).await;
    let v = wait_for(&app, "idle again", |v| v["busy"].is_null()).await;
    assert_eq!(v["last"]["outcome"], "done", "{v}");

    // The setting goes through the client, which saves it.
    let (status, v) = app.send("PATCH", "/api/wavelink", json!({"auto_rearm": false})).await;
    assert_eq!((status, v["auto_rearm"].clone()), (OK, json!(false)), "{v}");
    until("saved", || !lock(&app.state.config).wavelink.auto_rearm).await;
    let (status, _) = app.lan_call("POST", "/api/wavelink/rearm", Some(json!({}))).await;
    assert_eq!(status, FORBIDDEN);

    // Removed in the middle of a re-arm: the effect between off and on is switched
    // back on, then the connection closes.
    let before = fake.lock().unwrap().switches.len();
    let (status, _) = app.send("POST", "/api/wavelink/rearm", json!({})).await;
    assert_eq!(status, OK);
    until("switching", || fake.lock().unwrap().switches.len() > before).await;
    install(&app, false).await;
    assert!(!app.state.wavelink.running());
    let switched: Vec<(String, bool)> = fake.lock().unwrap().switches[before..].to_vec();
    assert!(switched.len().is_multiple_of(2) && switched.chunks(2).all(|p| p[0].0 == p[1].0 && !p[0].1 && p[1].1), "{switched:?}");
    until("closed", || fake.lock().unwrap().closed == 1).await;
    // The card says so and lists nothing; the routes refuse; what was remembered stays.
    let v = app.get("/api/wavelink").await;
    assert_eq!((v["installed"].clone(), v["state"].clone(), v["channels"].clone()), (json!(false), json!("off"), json!([])), "{v}");
    for (method, uri, body) in requests() {
        let (status, v) = app.send(method, uri, body).await;
        assert_eq!((status, v["error"].as_str()), (NOT_FOUND, Some(NOT_INSTALLED)), "{method} {uri}: {v}");
    }
    assert!(!hotkey_offered(&app).await);
    let saved = Config::load(&app.dir.join("config.json")).unwrap();
    assert!(saved.wavelink.seen && !saved.wavelink.auto_rearm && saved.wavelink.effects.len() == 3);
    // Nothing more reaches Wave Link.
    let heard = fake.lock().unwrap().switches.len();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let (opened, switched) = {
        let f = fake.lock().unwrap();
        (f.opened, f.switches.len())
    };
    assert_eq!((opened, switched), (1, heard));

    // Installed again: connected afresh, with what was remembered.
    install(&app, true).await;
    let v = wait_for(&app, "connected again", |v| v["state"] == "connected").await;
    assert_eq!(fake.lock().unwrap().opened, 2);
    assert_eq!((v["auto_rearm"].clone(), v["channels"][0]["effects"][1]["wanted"].clone()), (json!(false), json!(true)), "{v}");
    assert!(hotkey_offered(&app).await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn inputs_and_channels_left_out_are_not_re_armed_and_the_choice_is_kept() {
    let app = TestApp::new("wavelink-excluded");
    let fake = Arc::new(Mutex::new(fake()));
    let port = serve(Arc::clone(&fake)).await;
    look_at(&app, port, Duration::from_millis(5));
    install(&app, true).await;
    let v = wait_for(&app, "connected", |v| v["state"] == "connected").await;
    // Nothing left out at first: every channel and input is re-armed.
    assert_eq!(v["excluded"], json!([]));
    assert_eq!((v["channels"][0]["rearm"].clone(), v["inputs"][0]["rearm"].clone()), (json!(true), json!(true)), "{v}");
    until("remembered", || lock(&app.state.config).wavelink.effects.len() == 3).await;

    // The Wave:3's input left out: the answer shows it, the client saves it.
    let (status, v) = app.send("PATCH", "/api/wavelink", json!({"excluded": [{"device": "wave3", "input": "in1"}]})).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["excluded"], json!([{"device": "wave3", "input": "in1"}]));
    assert_eq!((v["channels"][0]["rearm"].clone(), v["inputs"][0]["rearm"].clone()), (json!(true), json!(false)), "{v}");
    until("saved", || lock(&app.state.config).wavelink.excluded == [Owner::input("wave3", "in1")]).await;
    // Quick control's re-arm (the hotkey's and the Stream Deck's) leaves it out.
    let (status, v) = app.send("POST", "/api/quick", json!({"action": "wavelink_rearm"})).await;
    assert_eq!(status, OK, "{v}");
    let v = wait_for(&app, "re-armed", |v| v["last"]["cause"] == "request" && v["busy"].is_null()).await;
    assert_eq!((v["last"]["rearmed"].clone(), v["last"]["message"].clone()), (json!(1), json!("Re-armed 1 effect (1 left out).")), "{v}");
    let pair = |id: &str| vec![(id.to_owned(), false), (id.to_owned(), true)];
    assert_eq!(fake.lock().unwrap().switches, pair("vf"));
    // Its effect is still switched by hand, off and on again.
    for on in [false, true] {
        let (status, v) = app.send("PUT", "/api/wavelink/effect", json!({"device": "wave3", "input": "in1", "effect": "nr", "on": on})).await;
        assert_eq!((status, v["inputs"][0]["effects"][0]["on"].clone()), (OK, json!(on)), "{v}");
    }
    assert_eq!(fake.lock().unwrap().switches[2..], pair("nr"));

    // The channel left out instead, with one Wave Link doesn't list now (kept),
    // repeats counting once, and the setting in the same request: the button
    // re-arms the input only.
    let body = json!({"auto_rearm": false, "excluded": [{"channel": "mic"}, {"channel": "gone"}, {"channel": "mic"}]});
    let (status, v) = app.send("PATCH", "/api/wavelink", body).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!((v["excluded"].clone(), v["auto_rearm"].clone()), (json!([{"channel": "mic"}, {"channel": "gone"}]), json!(false)), "{v}");
    assert_eq!((v["channels"][0]["rearm"].clone(), v["inputs"][0]["rearm"].clone()), (json!(false), json!(true)), "{v}");
    until("saved", || lock(&app.state.config).wavelink.excluded == [Owner::channel("mic"), Owner::channel("gone")]).await;
    let (status, _) = app.send("POST", "/api/wavelink/rearm", json!({})).await;
    assert_eq!(status, OK);
    until("re-armed the input", || fake.lock().unwrap().switches.len() == 6).await;
    let v = wait_for(&app, "idle", |v| v["busy"].is_null()).await;
    assert_eq!(v["last"]["message"], "Re-armed 1 effect (1 left out).", "{v}");
    assert_eq!(fake.lock().unwrap().switches[4..], pair("nr"));

    // Wrong values: 400, and nothing changes (not even the other setting).
    let many: Vec<Value> = (0..=MAX_EXCLUDED).map(|n| json!({"channel": format!("c{n}")})).collect();
    for bad in [
        json!({"excluded": {"channel": "mic"}}),
        json!({"excluded": ["mic"]}),
        json!({"excluded": [{"channel": ""}]}),
        json!({"excluded": [{"device": "wave3"}]}),
        json!({"excluded": [{"channel": "mic", "device": "wave3", "input": "in1"}]}),
        json!({"excluded": [{"channel": "mic", "effect": "vf"}]}),
        json!({"auto_rearm": true, "excluded": [7]}),
        json!({"excluded": many}),
    ] {
        let (status, v) = app.send("PATCH", "/api/wavelink", bad.clone()).await;
        assert_eq!(status, BAD, "{bad}: {v}");
    }
    let v = app.get("/api/wavelink").await;
    assert_eq!((v["excluded"].clone(), v["auto_rearm"].clone()), (json!([{"channel": "mic"}, {"channel": "gone"}]), json!(false)), "{v}");
    // Other computers may look, not change.
    let (status, _) = app.lan_call("PATCH", "/api/wavelink", Some(json!({"excluded": []}))).await;
    assert_eq!(status, FORBIDDEN);

    // While the client doesn't run, the choice goes straight into the
    // configuration, and the card shows it from there.
    app.state.wavelink.shutdown();
    let (status, v) = app.send("PATCH", "/api/wavelink", json!({"excluded": [{"device": "wave3", "input": "in1"}]})).await;
    assert_eq!((status, v["state"].clone(), v["excluded"].clone()), (OK, json!("off"), json!([{"device": "wave3", "input": "in1"}])), "{v}");
    assert_eq!(lock(&app.state.config).wavelink.excluded, [Owner::input("wave3", "in1")]);
    // Without the module: 404, and the choice stays in the configuration.
    install(&app, false).await;
    let (status, v) = app.send("PATCH", "/api/wavelink", json!({"excluded": []})).await;
    assert_eq!((status, v["error"].as_str()), (NOT_FOUND, Some(NOT_INSTALLED)), "{v}");
    let v = app.get("/api/wavelink").await;
    assert_eq!((v["installed"].clone(), v["excluded"].clone()), (json!(false), json!([{"device": "wave3", "input": "in1"}])), "{v}");
    let saved = Config::load(&app.dir.join("config.json")).unwrap();
    assert_eq!(saved.wavelink.excluded, [Owner::input("wave3", "in1")]);
    // A configuration from before the choice loads with nothing left out.
    let old: Config = serde_json::from_value(json!({"wavelink": {"seen": true, "auto_rearm": true, "effects": [{"channel": "mic", "effect": "vf", "on": true}]}})).unwrap();
    assert!(old.wavelink.excluded.is_empty() && old.wavelink.effects.len() == 1);
}
