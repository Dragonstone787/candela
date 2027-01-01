//! HTTP tests against the router, in-process: demo devices only (USB HID is never
//! opened) and a configuration folder of their own.

use super::{SettingsPatch, apply_settings, live_request, merge_patch, router};
use crate::config::{Config, DeviceSettings, Overrides};
use crate::devices::testing::Hub;
use crate::state::{AppState, lock};
use crate::{games, profiles};
use axum::body::Body;
use candela_core::virtual_device::VirtualDevice;
use candela_core::{DeviceKind, ZoneInfo, ZoneLayout};
use axum::http::{Request, StatusCode};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use tower::ServiceExt;

/// The service with demo devices, and the folder holding its configuration.
pub(crate) struct TestApp {
    pub(crate) state: Arc<AppState>,
    dir: PathBuf,
}

impl TestApp {
    fn new(name: &str) -> Self {
        Self::made(name, |_| {})
    }

    /// Like [`TestApp::new`], without the demo's pretended audio plugin
    /// (`micfx_host::demo`): the service as on a PC where Candela's audio plugin
    /// isn't available, with the demo's sound devices.
    fn without_demo_plugin(name: &str) -> Self {
        Self::made(name, |state| state.micfx_demo = None)
    }

    pub(crate) fn made(name: &str, change: impl FnOnce(&mut AppState)) -> Self {
        let dir = std::env::temp_dir().join(format!("candela-web-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut cfg = Config::default();
        cfg.ensure_profiles();
        let overrides = Overrides {
            demo: true,
            no_hid: true,
            ..Default::default()
        };
        let mut state = AppState::new(cfg, dir.join("config.json"), overrides);
        change(Arc::get_mut(&mut state).expect("nothing else has the state yet"));
        state.rescan();
        Self { state, dir }
    }

    /// Sends a request (with `Host: 127.0.0.1:7733` unless `headers` has one) and
    /// returns the status and the JSON body (`null` if it is not JSON).
    pub(crate) async fn call(
        &self,
        method: &str,
        uri: &str,
        body: Option<Value>,
        headers: &[(&str, &str)],
    ) -> (StatusCode, Value) {
        let mut all = headers.to_vec();
        if body.is_some() {
            all.push(("content-type", "application/json"));
        }
        let body = body.map(|b| b.to_string()).unwrap_or_default();
        self.raw(method, uri, body, &all).await
    }

    /// Like [`TestApp::call`], with a body sent as it is, from this PC.
    async fn raw(
        &self,
        method: &str,
        uri: &str,
        body: String,
        headers: &[(&str, &str)],
    ) -> (StatusCode, Value) {
        self.raw_from(LOOPBACK, method, uri, body, headers).await
    }

    /// Like [`TestApp::raw`], from the computer at `from`.
    async fn raw_from(
        &self,
        from: [u8; 4],
        method: &str,
        uri: &str,
        body: String,
        headers: &[(&str, &str)],
    ) -> (StatusCode, Value) {
        let mut req = Request::builder().method(method).uri(uri);
        if !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("host")) {
            req = req.header("host", "127.0.0.1:7733");
        }
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let mut req = req.body(Body::from(body)).unwrap();
        peer(&mut req, from);
        let resp = router(Arc::clone(&self.state)).oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = axum::body::to_bytes(resp.into_body(), 1 << 22)
            .await
            .unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    /// Sends a request from another computer that is paired, so only the checks
    /// for this PC can refuse it.
    pub(crate) async fn lan_call(&self, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        let auth = format!("Bearer {}", self.pairing_code());
        let mut headers = vec![("host", "192.168.1.20:7733"), ("authorization", auth.as_str())];
        if body.is_some() {
            headers.push(("content-type", "application/json"));
        }
        let body = body.map(|b| b.to_string()).unwrap_or_default();
        self.raw_from(LAN, method, uri, body, &headers).await
    }

    /// The pairing code, made as Settings would.
    fn pairing_code(&self) -> String {
        lock(&self.state.config)
            .pairing_code
            .get_or_insert_with(|| "TESTCODE0123456789AB".into())
            .clone()
    }

    async fn get(&self, uri: &str) -> Value {
        let (status, v) = self.call("GET", uri, None, &[]).await;
        assert_eq!(status, StatusCode::OK, "GET {uri}: {v}");
        v
    }

    async fn send(&self, method: &str, uri: &str, body: Value) -> (StatusCode, Value) {
        self.call(method, uri, Some(body), &[]).await
    }

    pub(crate) async fn device(&self, id: &str) -> Value {
        let all = self.get("/api/devices").await;
        all.as_array()
            .unwrap()
            .iter()
            .find(|d| d["id"] == id)
            .cloned()
            .unwrap_or_else(|| panic!("no device {id}"))
    }

    /// Waits until the device's worker reports `state`.
    async fn wait_state(&self, id: &str, state: &str) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while self.device(id).await["status"]["state"] != state {
            assert!(Instant::now() < deadline, "{id} never became {state}");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

impl Drop for TestApp {
    fn drop(&mut self) {
        self.state.shutdown.store(true, Ordering::SeqCst);
        games::stop_all(&self.state);
        self.state.lcds.stop_all(Duration::from_secs(2));
        self.state.devices.stop_all();
        self.state.wavelink.shutdown();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

mod engine;
mod agents;
mod animations;
mod alerts;
mod calculated;
mod capture;
mod dashboards;
mod diagnostics;
mod fans;
mod fan_import;
mod lighting_import;
mod audio_import;
mod gpu_presets;
mod gpu_bench;
mod gpu_test;
mod gpu_tune;
mod handback;
mod sessions;
mod history;
mod keyboard;
mod keyboards;
mod lcd;
mod licences;
mod lcd_windows;
mod same_moment;
mod packs;
mod pictures;
mod products;
mod quick;
mod quick_lighting;
mod reconnect;
mod hp_omen;
mod usb_headsets;
mod report;
mod mqtt;
mod signals;
mod sounds;
mod modules;
mod settings;
mod profile_files;
mod profile_rename;
mod setup;
mod security;
mod page_key;
mod triggers;
mod session;
mod system;
mod updates;
mod usb_power;
mod game_catalog;
mod tailscale;
mod website;
mod scene_limits;
mod game_hold;
mod companions;
mod game_lighting;
mod maker_games;
mod sleep;
mod still_shows;
mod screen_pick;
mod wavelink;
mod wave_values;
mod micfx;
mod virtual_cable;
mod audio_apps;
mod themes;
mod boards;
mod headers;
mod scene_tags;
mod sensor_parts;

/// This PC, and another computer on the network.
const LOOPBACK: [u8; 4] = [127, 0, 0, 1];
const LAN: [u8; 4] = [192, 168, 1, 50];

/// Gives an in-process request the address the server records for a connection.
fn peer(req: &mut Request<Body>, from: [u8; 4]) {
    req.extensions_mut()
        .insert(axum::extract::ConnectInfo(std::net::SocketAddr::from((from, 50_000))));
}

const FORBIDDEN: StatusCode = StatusCode::FORBIDDEN;
const OK: StatusCode = StatusCode::OK;
const BAD: StatusCode = StatusCode::BAD_REQUEST;
const NOT_FOUND: StatusCode = StatusCode::NOT_FOUND;

#[tokio::test]
async fn other_web_pages_cannot_elevate_or_stop_programs() {
    let app = TestApp::new("checks-admin");
    for (uri, body) in [
        ("/api/admin", json!({})),
        ("/api/conflicts/stop", json!({ "app": "L-Connect", "processes": ["l-connect 3"] })),
        ("/api/conflicts/keep-stopped", json!({ "app": "L-Connect", "keep_stopped": true })),
        ("/api/shutdown", json!({})),
    ] {
        // A cross-site form post or fetch carries its page's origin.
        let (status, _) = app
            .call("POST", uri, Some(body.clone()), &[("origin", "https://evil.example")])
            .await;
        assert_eq!(status, FORBIDDEN, "{uri} from another site");
        // A DNS-rebinding page reaches the service under its own host name.
        let (status, _) = app
            .call("POST", uri, Some(body), &[("host", "rebind.example:7733")])
            .await;
        assert_eq!(status, FORBIDDEN, "{uri} through DNS rebinding");
    }
    // Another computer can't, even paired while the service listens on the network.
    for uri in ["/api/admin", "/api/conflicts/stop"] {
        let body = json!({ "app": "L-Connect", "processes": [] });
        let (status, _) = app.lan_call("POST", uri, Some(body)).await;
        assert_eq!(status, FORBIDDEN, "{uri} from another computer");
    }
    let body = json!({ "app": "L-Connect", "keep_stopped": true });
    let (status, _) = app.lan_call("POST", "/api/conflicts/keep-stopped", Some(body)).await;
    assert_eq!(status, FORBIDDEN, "keep-stopped from another computer");
    assert!(lock(&app.state.config).vendor_autostart.is_empty(), "nothing saved");
    // The website itself may (on Linux the elevation just says it's for Windows).
    let (status, v) = app
        .call("POST", "/api/admin", Some(json!({})), &[("origin", "http://127.0.0.1:7733")])
        .await;
    // (On Windows the demo refuses it: it would change this PC. Tests that run as
    // administrator, as at GitHub, hear before that that there is nothing to do.)
    #[cfg(windows)]
    let want = if crate::winctl::is_admin() == Some(true) { BAD } else { StatusCode::CONFLICT };
    #[cfg(not(windows))]
    let want = BAD;
    assert_eq!(status, want, "{v}");
    assert!(!app.state.shutdown.load(Ordering::SeqCst));
}

/// Whoever stops the service learns that a screen's memory is being written: the
/// stop waits for it, and ending the process meanwhile would cut it off.
#[tokio::test]
async fn stopping_says_when_a_screens_memory_is_being_written() {
    let app = TestApp::new("shutdown-flash");
    app.state.lcds.firmware.pretend(crate::lcd::firmware::JobState::Running);
    let (_, firmware) = app.call("GET", "/api/lcd/firmware", None, &[]).await;
    assert_eq!(firmware["flash_busy"], true, "{firmware}");
    let (status, v) = app.call("POST", "/api/shutdown", Some(json!({})), &[]).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v, json!({ "ok": true, "flash_busy": true, "flash_wait_s": crate::lcd::FLASH_WAIT.as_secs(), "firmware_busy": false }));
    assert!(app.state.shutdown.load(Ordering::SeqCst));
    // Nothing written: nothing to wait for.
    let app = TestApp::new("shutdown-plain");
    let (_, v) = app.call("POST", "/api/shutdown", Some(json!({})), &[]).await;
    assert_eq!(v, json!({ "ok": true, "flash_busy": false, "flash_wait_s": 0, "firmware_busy": false }));
}

/// A manufacturer's device that gets new firmware: the stop waits as long as its package
/// says an update may take, and says that it is a package's firmware, which Setup and the
/// uninstaller refuse to cut off.
#[tokio::test]
async fn stopping_says_when_a_packages_firmware_is_being_written_and_how_long_it_may_take() {
    let app = TestApp::new("shutdown-package-firmware");
    let most = Duration::from_secs(33 * 60);
    app.state.makers.pretend_firmware(most);
    let (_, firmware) = app.call("GET", "/api/lcd/firmware", None, &[]).await;
    assert_eq!((&firmware["flash_busy"], &firmware["firmware_busy"]), (&json!(true), &json!(true)), "{firmware}");
    let (status, v) = app.call("POST", "/api/shutdown", Some(json!({})), &[]).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v, json!({ "ok": true, "flash_busy": true, "flash_wait_s": most.as_secs(), "firmware_busy": true }));
    // With a screen's memory too: the longer of the two.
    app.state.lcds.firmware.pretend(crate::lcd::firmware::JobState::Running);
    assert_eq!(app.state.flash_wait(), most.max(crate::lcd::FLASH_WAIT));
}

#[tokio::test]
async fn components_are_saved_and_deleted_from_this_pc_only() {
    let app = TestApp::new("components-local");
    let fan = json!({
        "id": "user.test_fan", "name": "Test fan", "size_mm": [120, 120],
        "groups": [ { "name": "Ring", "shape": "ring", "count": 12, "center": [60, 60], "radius": 50 } ],
        "fits": ["lianli_wireless:44"]
    });
    let uri = "/api/components/user.test_fan";
    assert_eq!(app.lan_call("PUT", uri, Some(fan.clone())).await.0, FORBIDDEN, "another computer can't save");
    let (status, v) = app.call("PUT", "/api/components/user.test_fan", Some(fan.clone()), &[]).await;
    assert_eq!(status, OK, "{v}");
    let (_, list) = app.call("GET", "/api/components", None, &[]).await;
    assert!(list["components"].as_array().unwrap().iter().any(|c| c["id"] == "user.test_fan" && c["source"] == "user"), "{list}");
    let (status, v) = app.call("PUT", "/api/components/user.other", Some(fan), &[]).await;
    assert_eq!(status, BAD, "the id must match: {v}");
    assert_eq!(app.lan_call("DELETE", uri, None).await.0, FORBIDDEN, "another computer can't delete");
    let (status, v) = app.call("DELETE", "/api/components/user.test_fan", None, &[]).await;
    assert_eq!(status, OK, "{v}");
    let (status, _) = app.call("GET", "/api/components/user.test_fan", None, &[]).await;
    assert_eq!(status.as_u16(), 404);
}

#[tokio::test]
async fn the_icon_is_served_for_the_tab_and_the_logo() {
    let app = TestApp::new("icon");
    let req = Request::builder()
        .uri("/icon.svg")
        .header("host", "127.0.0.1:7733")
        .body(Body::empty())
        .unwrap();
    let resp = router(Arc::clone(&app.state)).oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.headers()[axum::http::header::CONTENT_TYPE], "image/svg+xml");
    let body = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap();
    assert!(body.starts_with(b"<svg "), "an SVG image");
    assert!(super::INDEX_HTML.contains(r#"<link rel="icon" href="/icon.svg""#));
    // The logo in the shell's navigation and phone top bar: the same file,
    // relative to the shell's module, so it loads from the build's address.
    let shell = super::assets::ASSETS
        .iter()
        .find(|a| a.path == "js/shell/app.js")
        .expect("the shell is served");
    assert!(
        shell
            .text
            .contains("new URL('../../icon.svg', import.meta.url)")
    );
    assert!(
        shell
            .text
            .contains(r#"class="shell-brand-mark" src=${BRAND}"#)
    );
}

#[tokio::test]
async fn the_status_names_this_runs_instance() {
    // The id the instance file has, so the tray app knows the service is its own.
    let app = TestApp::new("instance");
    let v = app.get("/api/status").await;
    assert_eq!(v["instance"], crate::instance::id());
    assert_eq!(v["instance"].as_str().unwrap().len(), 32);
    assert!(v.get("proof").is_none(), "no nonce, no proof");
}

#[tokio::test]
async fn the_status_proves_the_instance_files_secret_without_giving_it_away() {
    let app = TestApp::new("proof");
    let secret = crate::instance::secret().unwrap();
    let nonce = crate::instance_file::nonce();
    let (status, v) = app.call("GET", &format!("/api/status?nonce={nonce}"), None, &[]).await;
    assert_eq!(status, OK);
    assert_eq!(v["proof"], crate::instance_file::proof(secret, &nonce));
    // For whoever asks, paired computers too: it shows nothing but the proof.
    let (status, lan) = app.lan_call("GET", &format!("/api/status?nonce={nonce}"), None).await;
    assert_eq!(status, OK);
    assert_eq!(lan["proof"], v["proof"]);
    for answer in [&v, &lan] {
        assert!(!answer.to_string().contains(secret), "never the secret");
    }
    // Each nonce has its own proof.
    let other = app.get(&format!("/api/status?nonce={}", "ab".repeat(8))).await;
    assert_ne!(other["proof"], v["proof"]);
    // A nonce that isn't 16 to 128 hex digits.
    for bad in ["0123", "zzzzzzzzzzzzzzzzzz", &"f".repeat(129)] {
        let (status, v) = app.call("GET", &format!("/api/status?nonce={bad}"), None, &[]).await;
        assert_eq!(status, BAD, "{bad}");
        assert!(v["error"].as_str().unwrap().contains("nonce"));
    }
}

#[tokio::test]
async fn foreign_hosts_and_origins_get_403() {
    let app = TestApp::new("checks");
    let (status, v) = app
        .call("GET", "/api/status", None, &[("host", "evil.example:7733")])
        .await;
    assert_eq!(status, FORBIDDEN);
    assert!(v["error"].as_str().unwrap().contains("Host"));
    let (status, _) = app
        .call("GET", "/", None, &[("host", "rebind.example")])
        .await;
    assert_eq!(status, FORBIDDEN, "the website itself is protected too");
    let (status, _) = app
        .call("GET", "/api/status", None, &[("host", "localhost:7733")])
        .await;
    assert_eq!(status, OK);

    let event = json!({ "name": "test.event" });
    let evil = [("origin", "http://evil.example")];
    let (status, _) = app
        .call("POST", "/api/events", Some(event.clone()), &evil)
        .await;
    assert_eq!(status, FORBIDDEN);
    let ours = [("origin", "http://127.0.0.1:7733")];
    let (status, _) = app
        .call("POST", "/api/events", Some(event.clone()), &ours)
        .await;
    assert_eq!(status, OK);
    let (status, _) = app.call("POST", "/api/events", Some(event), &[]).await;
    assert_eq!(status, OK, "tools without an Origin are allowed");

    // A web page must not be able to create a script adapter.
    let script = json!({ "type": "script", "command": ["sh", "-c", "touch /tmp/pwned"] });
    let (status, _) = app
        .call("PUT", "/api/adapters/evil", Some(script), &evil)
        .await;
    assert_eq!(status, FORBIDDEN);
    assert!(!app.dir.join("adapters").join("evil.json").exists());

    let upgrade = [
        ("origin", "http://evil.example"),
        ("connection", "upgrade"),
        ("upgrade", "websocket"),
        ("sec-websocket-version", "13"),
        ("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ=="),
    ];
    let (status, _) = app.call("GET", "/api/live", None, &upgrade).await;
    assert_eq!(status, FORBIDDEN, "cross-site WebSocket");
}

#[tokio::test]
async fn signals_can_be_pushed() {
    let app = TestApp::new("signals");
    let (status, v) = app
        .send(
            "POST",
            "/api/signals",
            json!({ "stream.viewers": 12, "obs.recording": 1 }),
        )
        .await;
    assert_eq!((status, v), (OK, json!({ "ok": true, "set": 2 })));
    let signals = app.get("/api/signals").await;
    assert_eq!(signals["signals"]["stream.viewers"], 12.0);
    assert_eq!(signals["signals"]["obs.recording"], 1.0);

    for bad in [
        json!({ "x": "12" }),
        json!({ "x": true }),
        json!({ "x": null }),
        json!({ "": 1 }),
        json!({ "x": 1e39 }),
    ] {
        let (status, v) = app.send("POST", "/api/signals", bad.clone()).await;
        assert_eq!(status, BAD, "{bad}: {v}");
    }
    let (status, _) = app.send("POST", "/api/signals", json!([1])).await;
    assert!(status.is_client_error());
    let too_many: serde_json::Map<String, Value> =
        (0..300).map(|i| (format!("s{i}"), json!(i))).collect();
    let (status, _) = app
        .send("POST", "/api/signals", Value::Object(too_many))
        .await;
    assert_eq!(status, BAD);
    assert!(
        lock(&app.state.signals).get("s1").is_none(),
        "nothing set from a refused request"
    );
}

#[tokio::test]
async fn sensor_signals_are_described_for_pickers() {
    use candela_core::{SensorKind, SensorReading};
    let app = TestApp::new("sensor-signals");
    {
        let mut table = lock(&app.state.sensors);
        for r in [
            SensorReading::new("nvml/gpu0/hotspot", "NVIDIA GeForce RTX 5090", SensorKind::Temperature, "Hot spot", 71.0),
            SensorReading::new("hwinfo/cpu/tctl", "AMD Ryzen 9 9950X3D", SensorKind::Temperature, "Tctl/Tdie", 64.0),
        ] {
            let e = crate::state::SensorEntry::new(r);
            table.entries.insert(e.reading.id.clone(), (e, 0));
        }
    }
    let signals = app.get("/api/signals").await;
    let sensors = signals["sensors"].as_array().unwrap();
    assert_eq!(sensors.len(), 2);
    assert_eq!(
        sensors[0],
        json!({ "name": "sensor:hwinfo/cpu/tctl", "hardware": "AMD Ryzen 9 9950X3D", "part": "AMD Ryzen 9 9950X3D", "part_key": "cpu",
                "label": "Tctl/Tdie", "kind": "temperature", "unit": "°C", "min": 64.0, "max": 64.0 }),
        "sorted by hardware, with its part and the lowest and highest seen"
    );
    assert_eq!(sensors[1]["label"], "Hot spot");
}

#[tokio::test]
async fn device_options_are_checked_and_shown() {
    let app = TestApp::new("options");
    // The worker thread starts the device asynchronously after a rescan.
    let mut fan = app.device("virtual:keyboard").await;
    for _ in 0..1500 {
        if fan["status"]["state"] == "running" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        fan = app.device("virtual:keyboard").await;
    }
    assert_eq!(fan["options"], json!([]));
    assert_eq!(fan["paused"], false);
    assert_eq!(fan["status"]["state"], "running");

    let (status, v) = app
        .send(
            "PATCH",
            "/api/devices/virtual:keyboard",
            json!({ "options": { "power_limit": 0.5 } }),
        )
        .await;
    assert_eq!(status, BAD, "{v}");
    assert!(v["error"].as_str().unwrap().contains("power_limit"), "{v}");
    let (status, _) = app
        .send(
            "PATCH",
            "/api/devices/virtual:keyboard",
            json!({ "name": "Renamed", "options": { "power_limit": null } }),
        )
        .await;
    assert_eq!(status, BAD);
    let saved = lock(&app.state.config).device("virtual:keyboard");
    assert!(saved.options.is_empty(), "a rejected value is not saved");
    assert_eq!(saved.name, None, "nothing else in the request was applied");

    let (status, v) = app
        .send(
            "PATCH",
            "/api/devices/virtual:keyboard",
            json!({ "name": "Front fan", "options": {} }),
        )
        .await;
    assert_eq!(status, OK);
    assert_eq!(v["name"], "Front fan");
    let (status, _) = app
        .send(
            "PATCH",
            "/api/devices/virtual:none",
            json!({ "options": { "x": 1 } }),
        )
        .await;
    assert_eq!(status, NOT_FOUND);
}

#[tokio::test]
async fn game_reactions_can_be_turned_off_per_device() {
    let app = TestApp::new("reactions");
    assert_eq!(app.device("virtual:keyboard").await["reactions"], true);
    let (status, v) = app
        .send("PATCH", "/api/devices/virtual:keyboard", json!({ "reactions": false }))
        .await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["reactions"], false);
    assert!(!lock(&app.state.config).device("virtual:keyboard").reactions, "saved");
    let engine = lock(&app.state.engine);
    let kb = engine.devices().iter().find(|d| d.id == "virtual:keyboard").unwrap();
    assert!(!kb.reactions, "the engine skips it");
    assert!(
        engine.devices().iter().filter(|d| d.id != "virtual:keyboard").all(|d| d.reactions),
        "the others still react"
    );
}

#[tokio::test]
async fn device_options_are_applied_saved_and_reset() {
    let app = TestApp::new("hub");
    let s = &app.state;
    s.devices
        .adopt(Box::new(Hub::new()), &DeviceSettings::default());
    s.rebuild_engine();
    let hub = app.device("virtual:test_hub").await;
    assert_eq!(hub["options"][0]["key"], "fans");
    assert_eq!(hub["options"][0]["value"], 1.0);
    let generation = app.get("/api/status").await["layout_gen"].as_u64().unwrap();

    // Applied on the device's thread; the zones change, so the layout does too.
    let uri = "/api/devices/virtual:test_hub";
    let (status, v) = app
        .send("PATCH", uri, json!({ "options": { "fans": 3 } }))
        .await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["options"][0]["value"], 3.0);
    assert_eq!(v["zones"].as_array().unwrap().len(), 3);
    let after = app.get("/api/status").await["layout_gen"].as_u64().unwrap();
    assert!(after > generation, "layout generation bumped");
    let layout = app.get("/api/layout").await;
    let in_layout = layout["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["id"] == "virtual:test_hub")
        .unwrap()
        .clone();
    assert_eq!(in_layout["led_count"], 24);
    assert_eq!(
        lock(&s.config).device("virtual:test_hub").options["fans"],
        json!(3.0)
    );
    let saved = Config::load(&app.dir.join("config.json")).unwrap();
    assert_eq!(
        saved.device("virtual:test_hub").options["fans"],
        json!(3.0),
        "saved to disk"
    );

    // Normalised by the driver; rejected values are not saved.
    let (_, v) = app
        .send("PATCH", uri, json!({ "options": { "fans": 9 } }))
        .await;
    assert_eq!(v["options"][0]["value"], 4.0);
    let (status, _) = app
        .send("PATCH", uri, json!({ "options": { "fans": "many" } }))
        .await;
    assert_eq!(status, BAD);
    assert_eq!(
        lock(&s.config).device("virtual:test_hub").options["fans"],
        json!(4.0)
    );

    // `null` goes back to the default and forgets the saved value.
    let (status, v) = app
        .send("PATCH", uri, json!({ "options": { "fans": null } }))
        .await;
    assert_eq!(status, OK);
    assert_eq!(v["options"][0]["value"], 1.0);
    assert!(lock(&s.config).device("virtual:test_hub").options.is_empty());
}

#[tokio::test]
async fn options_of_a_disabled_device_are_only_saved() {
    let app = TestApp::new("hub-off");
    let off = DeviceSettings {
        enabled: false,
        ..Default::default()
    };
    lock(&app.state.config)
        .devices
        .insert("virtual:test_hub".into(), off.clone());
    app.state.devices.adopt(Box::new(Hub::new()), &off);
    let (status, v) = app
        .send(
            "PATCH",
            "/api/devices/virtual:test_hub",
            json!({ "options": { "fans": 9 } }),
        )
        .await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["enabled"], false);
    assert_eq!(v["options"][0]["value"], 4.0, "checked and clamped");
    assert_eq!(
        v["zones"].as_array().unwrap().len(),
        1,
        "not applied to the device"
    );
    assert_eq!(
        lock(&app.state.config).device("virtual:test_hub").options["fans"],
        json!(4.0)
    );
}

#[tokio::test]
async fn auto_profiles_switch_pause_and_come_back() {
    let app = TestApp::new("profiles");
    let s = &app.state;
    let (status, _) = app
        .send("PUT", "/api/profiles/Game", json!({ "layers": [] }))
        .await;
    assert_eq!(status, OK);
    // Set directly: changing them through the API starts the real rules thread.
    lock(&s.config).games.auto_profiles = serde_json::from_value(json!([
        { "process": "game.exe", "profile": "Game", "pause_devices": ["virtual:ram1"] }
    ]))
    .unwrap();
    let mut failed = None;
    let game_runs = |p: &str| p.eq_ignore_ascii_case("game.exe");

    profiles::check(s, game_runs, &mut failed);
    let p = app.get("/api/profiles").await;
    assert_eq!(p["active"], "Game");
    assert_eq!(p["selected"], "Default");
    assert_eq!(p["auto"]["process"], "game.exe");
    assert_eq!(p["auto"]["profile"], "Game");
    assert_eq!(app.get("/api/status").await["active_profile"], "Game");
    assert_eq!(app.device("virtual:ram1").await["paused"], true);
    app.wait_state("virtual:ram1", "paused").await;
    assert_eq!(app.device("virtual:gpu").await["paused"], false);

    // Scene edits go to the profile that runs.
    let scene = json!({ "layers": [ { "name": "Edited", "effect": { "type": "rainbow_wave", "speed": 0.5 } } ] });
    assert_eq!(app.send("PUT", "/api/scene", scene).await.0, OK);
    assert_eq!(lock(&s.config).profiles["Game"].layers[0].name, "Edited");
    assert!(
        lock(&s.config).profiles["Default"]
            .layers
            .iter()
            .all(|l| l.name != "Edited")
    );
    assert_eq!(
        app.call("DELETE", "/api/profiles/Game", None, &[]).await.0,
        BAD,
        "active"
    );
    assert_eq!(
        app.call("DELETE", "/api/profiles/Default", None, &[])
            .await
            .0,
        BAD,
        "selected"
    );

    // A manual choice wins while the game runs; the device stays paused.
    let (status, _) = app
        .call("POST", "/api/profiles/Default/activate", None, &[])
        .await;
    assert_eq!(status, OK);
    profiles::check(s, game_runs, &mut failed);
    let p = app.get("/api/profiles").await;
    assert_eq!(
        (&p["active"], &p["selected"]),
        (&json!("Default"), &json!("Default"))
    );
    assert_eq!(p["auto"]["profile"], "Game");
    assert_eq!(app.device("virtual:ram1").await["paused"], true);

    // The game exits: the selected profile stays, the device is resumed.
    profiles::check(s, |_| false, &mut failed);
    let p = app.get("/api/profiles").await;
    assert_eq!(p["active"], "Default");
    assert_eq!(p["auto"], Value::Null);
    assert_eq!(app.device("virtual:ram1").await["paused"], false);
    app.wait_state("virtual:ram1", "running").await;

    // Next time the game starts, the rule applies again, and goes away again.
    profiles::check(s, game_runs, &mut failed);
    assert_eq!(app.get("/api/profiles").await["active"], "Game");
    profiles::check(s, |_| false, &mut failed);
    assert_eq!(app.get("/api/profiles").await["active"], "Default");

    // Automatic switches are never saved.
    let saved = Config::load(&app.dir.join("config.json")).unwrap();
    assert_eq!(saved.active_profile, "Default");
    assert_eq!(saved.profiles["Game"].layers[0].name, "Edited");
}

#[tokio::test]
async fn adapter_files_are_checked_written_and_deleted() {
    let app = TestApp::new("adapters");
    let list = app.get("/api/adapters").await;
    let dir = app.dir.join("adapters");
    assert_eq!(list["dir"], dir.display().to_string());
    assert_eq!(list["enabled"], true);
    assert!(list["adapters"].is_array());
    assert!(app.get("/api/adapters/templates").await["templates"].is_array());

    // Ids are checked before any path is used.
    let def = json!({ "name": "Test", "type": "http_push" });
    for id in ["BAD", "a.b", "..%2F..%2Fconfig", &"x".repeat(65)] {
        let uri = format!("/api/adapters/{id}");
        assert_eq!(app.call("GET", &uri, None, &[]).await.0, BAD, "{id}");
        assert_eq!(app.send("PUT", &uri, def.clone()).await.0, BAD, "{id}");
        assert_eq!(app.call("DELETE", &uri, None, &[]).await.0, BAD, "{id}");
    }
    assert!(!app.dir.join("config.json.json").exists() && !dir.exists());
    assert_eq!(
        app.call("GET", "/api/adapters/nope", None, &[]).await.0,
        NOT_FOUND
    );
    assert_eq!(
        app.call("DELETE", "/api/adapters/nope", None, &[]).await.0,
        NOT_FOUND
    );
    let (status, _) = app
        .send(
            "PUT",
            "/api/adapters/x",
            json!({ "id": "y", "type": "http_push" }),
        )
        .await;
    assert_eq!(status, BAD, "the definition's id must be the path id");
    assert_eq!(app.send("PUT", "/api/adapters/x", json!([1])).await.0, BAD);
    let (status, _) = app
        .send("POST", "/api/adapters/nope/push", json!({ "a": 1 }))
        .await;
    assert_eq!(status, NOT_FOUND);

    // A valid definition is written (creating the folder) and read back.
    let def = json!({
        "name": "Test push", "type": "http_push",
        "signals": [ { "name": "health", "path": "/health", "scale": 0.01 } ]
    });
    let (status, v) = app.send("PUT", "/api/adapters/test_push", def).await;
    assert_eq!(status, OK, "{v}");
    let file = dir.join("test_push.json");
    let written: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(written["id"], "test_push");
    let back = app.get("/api/adapters/test_push").await;
    assert_eq!(back["definition"]["name"], "Test push");
    assert_eq!(back["file"], file.display().to_string());

    // A broken file is listed with its text, so it can be fixed.
    std::fs::write(dir.join("broken.json"), "{ not json").unwrap();
    let broken = app.get("/api/adapters/broken").await;
    assert_eq!(broken["definition"], Value::Null);
    assert_eq!(broken["text"], "{ not json");
    assert!(broken["error"].is_string());

    let (status, v) = app.call("POST", "/api/adapters/reload", None, &[]).await;
    assert_eq!(status, OK, "{v}");
    assert!(v["adapters"].is_u64() && v["errors"].is_array());

    // Home says which can't be used. One called as Candela's own signals are (0.2.0
    // took `battery`) is told what to change; one switched off is nobody's trouble.
    let named = |id: &str, enabled: bool| json!({ "id": id, "name": "Wheel", "type": "http_push", "enabled": enabled }).to_string();
    std::fs::write(dir.join("battery.json"), named("battery", true)).unwrap();
    std::fs::write(dir.join("disk.json"), named("disk", false)).unwrap();
    assert_eq!(app.call("POST", "/api/adapters/reload", None, &[]).await.0, OK);
    let failed = app.get("/api/status").await["data_sources_failed"].clone();
    assert_eq!(failed, json!([{ "id": "battery", "name": "Wheel" }, { "id": "broken", "name": "broken" }]));
    let error = app.get("/api/adapters/battery").await["error"].to_string();
    assert!(error.contains("change `id` in the file to another name, such as `my_battery`"), "{error}");
    std::fs::write(dir.join("battery.json"), named("my_battery", true)).unwrap();
    std::fs::remove_file(dir.join("broken.json")).unwrap();
    assert_eq!(app.call("POST", "/api/adapters/reload", None, &[]).await.0, OK);
    assert_eq!(app.get("/api/status").await["data_sources_failed"], json!([]));

    assert_eq!(
        app.call("DELETE", "/api/adapters/test_push", None, &[])
            .await
            .0,
        OK
    );
    assert!(!file.exists());
    assert_eq!(
        app.call("GET", "/api/adapters/test_push", None, &[])
            .await
            .0,
        NOT_FOUND
    );
}

/// A demo changes nothing on this PC, so it installs no update either, neither when
/// asked to nor by itself (`update::tests`).
#[tokio::test]
async fn a_demo_installs_no_update() {
    let app = TestApp::new("demo-update");
    for uri in ["/api/update/install", "/api/update/install_admin"] {
        let (status, body) = app.call("POST", uri, None, &[]).await;
        assert_eq!(status, StatusCode::CONFLICT, "{uri}: {body}");
        assert!(body.to_string().contains("demo mode"), "{uri}: {body}");
    }
}

#[tokio::test]
async fn update_settings_keep_the_source_and_take_no_token() {
    let app = TestApp::new("updates");
    let repo = crate::update::DEFAULT_REPO;
    let settings = app.get("/api/settings").await;
    assert_eq!(settings["updates"]["repo"], repo);
    assert!(!settings["updates"].to_string().contains("token"), "{}", settings["updates"]);

    // The website can't point the updater somewhere else.
    for body in [json!({ "repo": "evil/candela" }), json!({ "repo": null })] {
        let (status, v) = app.send("PATCH", "/api/settings", json!({ "updates": body })).await;
        assert_eq!(status, BAD, "{v}");
        assert!(v["error"].as_str().unwrap().contains("configuration file"), "{v}");
    }
    assert_eq!(lock(&app.state.config).updates.repo, repo);

    // A token from a website of an older version is let pass and kept nowhere.
    let (status, _) = app
        .send("PATCH", "/api/settings", json!({ "updates": { "token": " github_pat_x ", "channel": "beta" } }))
        .await;
    assert_eq!(status, OK);
    assert_eq!(lock(&app.state.config).updates.channel, crate::update::Channel::Beta);
    assert!(!serde_json::to_string(&*lock(&app.state.config)).unwrap().contains("github_pat_x"));
    assert!(!app.get("/api/settings").await.to_string().contains("github_pat_x"));

    let st = app.get("/api/update").await;
    assert_eq!(st["current"], env!("CARGO_PKG_VERSION"));
    assert_eq!(st["state"], "idle");
    // No USB in tests: nothing found that waits for experimental drivers.
    assert_eq!(app.get("/api/status").await["experimental_found"], json!([]));
}

#[tokio::test]
async fn settings_are_merged_and_screens_are_listed() {
    let app = TestApp::new("settings");
    let screens = app.get("/api/screens").await;
    if candela_screen::native_supported() {
        assert!(screens["screens"].is_array());
    } else {
        // Demo mode without a capture backend offers the moving test pattern.
        assert_eq!(screens["screens"].as_array().map(Vec::len), Some(1));
        assert_eq!(screens["screens"][0]["index"], 0);
    }
    assert_eq!(screens["capture"]["state"], "idle", "no layer uses the screen");

    let settings = app.get("/api/settings").await;
    assert_eq!(
        settings["screen"],
        json!({ "enabled": true, "max_fps": 30 })
    );
    assert_eq!(settings["games"]["adapters"], true);
    assert_eq!(settings["games"]["auto_profiles"], json!([]));

    let (status, _) = app
        .send(
            "PATCH",
            "/api/settings",
            json!({ "screen": { "max_fps": 500 } }),
        )
        .await;
    assert_eq!(status, OK);
    let (status, _) = app
        .send(
            "PATCH",
            "/api/settings",
            json!({ "games": { "war_thunder": { "player_name": "me" } } }),
        )
        .await;
    assert_eq!(status, OK);
    let settings = app.get("/api/settings").await;
    assert_eq!(
        settings["screen"],
        json!({ "enabled": true, "max_fps": 60 })
    );
    assert_eq!(settings["games"]["war_thunder"]["player_name"], "me");
    assert_eq!(
        settings["games"]["war_thunder"]["url"],
        "http://127.0.0.1:8111"
    );

    let bad_rule =
        json!({ "games": { "auto_profiles": [ { "process": " ", "profile": "Default" } ] } });
    assert_eq!(app.send("PATCH", "/api/settings", bad_rule).await.0, BAD);
    // The overspeed warning starts from 50 % to 100 % of the speed limit.
    let (status, body) = app
        .send(
            "PATCH",
            "/api/settings",
            json!({ "games": { "war_thunder": { "overspeed_warning": 1.5 } } }),
        )
        .await;
    assert_eq!(status, BAD);
    assert!(
        body.to_string().contains("games.war_thunder.overspeed_warning"),
        "{body}"
    );
    assert_eq!(
        app.get("/api/settings").await["games"]["war_thunder"]["overspeed_warning"],
        0.95
    );
    let (status, _) = app
        .send(
            "PATCH",
            "/api/settings",
            json!({ "games": { "war_thunder": { "overspeed_warning": 0.9 } } }),
        )
        .await;
    assert_eq!(status, OK);
    assert_eq!(
        app.get("/api/settings").await["games"]["war_thunder"]["overspeed_warning"],
        0.9
    );
    // The over-G warning likewise, 90 % unless set.
    assert_eq!(app.get("/api/settings").await["games"]["war_thunder"]["overg_warning"], 0.9);
    let (status, body) = app
        .send("PATCH", "/api/settings", json!({ "games": { "war_thunder": { "overg_warning": 0.2 } } }))
        .await;
    assert_eq!(status, BAD);
    assert!(body.to_string().contains("games.war_thunder.overg_warning"), "{body}");
    let (status, _) = app
        .send("PATCH", "/api/settings", json!({ "games": { "war_thunder": { "overg_warning": 0.8 } } }))
        .await;
    assert_eq!(status, OK);
    assert_eq!(app.get("/api/settings").await["games"]["war_thunder"]["overg_warning"], 0.8);
    let bad_mix = json!({ "fps": 30, "screen": { "max_fps": "fast" } });
    assert_eq!(app.send("PATCH", "/api/settings", bad_mix).await.0, BAD);
    assert_eq!(
        lock(&app.state.config).fps,
        60.0,
        "a refused patch changes nothing"
    );
}

#[tokio::test]
async fn unreadable_bodies_get_json_errors() {
    let app = TestApp::new("bodies");
    let json = [("content-type", "application/json")];
    let cases = [
        ("{ nope", &json[..], BAD),
        (
            r#"{"name": 5}"#,
            &json[..],
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            r#"{"name": "x"}"#,
            &[][..],
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
        ),
    ];
    for (body, headers, expected) in cases {
        let (status, v) = app.raw("POST", "/api/events", body.into(), headers).await;
        assert_eq!(status, expected, "{body}");
        assert!(v["error"].is_string(), "{body}: {v}");
    }
    // Pushes take JSON whatever the content type says.
    let text = [("content-type", "text/plain")];
    let push = "/api/adapters/nope/push?token=x";
    let (status, _) = app.raw("POST", push, r#"{"a": 1}"#.into(), &text).await;
    assert_eq!(status, NOT_FOUND);
    let (status, v) = app.raw("POST", push, "not json".into(), &[]).await;
    assert_eq!(status, BAD);
    assert!(v["error"].is_string());
}

#[tokio::test]
async fn processes_are_listed() {
    let app = TestApp::new("processes");
    assert!(app.get("/api/processes").await["running"].is_array());
}

#[tokio::test]
async fn device_scenes_are_set_read_and_removed() {
    let app = TestApp::new("device-scene");
    let s = &app.state;
    let base = json!({ "layers": [ { "name": "Base", "effect": { "type": "rainbow_wave" } } ] });
    assert_eq!(app.send("PUT", "/api/scene", base).await.0, OK);
    let uri = "/api/devices/virtual:keyboard/scene";
    assert_eq!(app.get(uri).await, json!({ "linked": true, "scene": null }));
    assert_eq!(app.device("virtual:keyboard").await["linked"], true);
    assert_eq!(app.get("/api/scene").await["devices"], json!({}));

    let own = json!({ "layers": [ { "name": "Red", "zones": [0],
        "effect": { "type": "solid", "color": "#ff0000" } } ] });
    let (status, v) = app.send("PUT", uri, own.clone()).await;
    assert_eq!((status, v), (OK, json!({ "ok": true })));
    let got = app.get(uri).await;
    assert_eq!(got["linked"], false);
    assert_eq!(got["scene"]["layers"][0]["name"], "Red");
    assert_eq!(got["scene"]["layers"][0]["zones"], json!([0]));
    assert_eq!(got["scene"]["over_linked"], false);
    assert_eq!(app.device("virtual:keyboard").await["linked"], false);
    assert_eq!(app.device("virtual:mouse").await["linked"], true);
    let scene = app.get("/api/scene").await;
    assert_eq!(scene["devices"]["virtual:keyboard"], got["scene"]);
    assert_eq!(scene["layers"][0]["name"], "Base", "linked layers untouched");
    assert_eq!(
        lock(&s.config).profiles["Default"].devices["virtual:keyboard"].layers[0].name,
        "Red",
        "saved into the active profile"
    );
    let saved = Config::load(&app.dir.join("config.json")).unwrap();
    assert!(saved.profiles["Default"].devices.contains_key("virtual:keyboard"));

    // A layer that doesn't build: 400 naming the device; the old effects stay.
    let bad = json!({ "layers": [
        { "name": "Fire", "effect": { "type": "fire", "palette": "nope" } } ] });
    let (status, v) = app.send("PUT", uri, bad).await;
    assert_eq!(status, BAD);
    let error = v["error"].as_str().unwrap();
    assert!(error.contains("device virtual:keyboard layer 1 (Fire)"), "{v}");
    assert_eq!(app.get(uri).await["scene"]["layers"][0]["name"], "Red");

    // PUT needs a device that exists; GET and DELETE take any id.
    let (status, v) = app
        .send("PUT", "/api/devices/virtual:none/scene", own)
        .await;
    assert_eq!(status, NOT_FOUND, "{v}");
    assert_eq!(
        app.get("/api/devices/virtual:none/scene").await,
        json!({ "linked": true, "scene": null })
    );
    for _ in 0..2 {
        let (status, v) = app.call("DELETE", uri, None, &[]).await;
        assert_eq!((status, v), (OK, json!({ "ok": true })), "also when already linked");
    }
    assert_eq!(app.get(uri).await, json!({ "linked": true, "scene": null }));
    assert_eq!(app.device("virtual:keyboard").await["linked"], true);
    assert!(lock(&s.config).profiles["Default"].devices.is_empty());
}

/// Lights off on one device or the memory sticks: a mark in the running profile's
/// scene, their effects kept for when they come back on, wherever that is pressed.
#[tokio::test]
async fn lights_off_keep_the_effects_in_the_profile_that_runs() {
    let app = TestApp::new("lights-off");
    let uri = "/api/devices/virtual:keyboard/scene";
    let own = json!({ "layers": [ { "name": "Coolant", "effect": { "type": "solid", "color": "#00ffff" } } ], "over_linked": false });
    assert_eq!(app.send("PUT", uri, own).await.0, OK);
    let (status, v) = app.send("PATCH", uri, json!({ "off": true })).await;
    assert_eq!((status, v), (OK, json!({ "ok": true })));
    let scene = app.get(uri).await["scene"].clone();
    assert_eq!((&scene["off"], &scene["layers"][0]["name"]), (&json!(true), &json!("Coolant")));
    assert!(Config::load(&app.dir.join("config.json")).unwrap().profiles["Default"].devices["virtual:keyboard"].off, "saved");
    assert_eq!(app.send("PATCH", uri, json!({ "off": false })).await.0, OK);
    let scene = app.get(uri).await["scene"].clone();
    assert_eq!((scene.get("off"), &scene["layers"][0]["name"]), (None, &json!("Coolant")), "back as it was");

    // A linked device: its linked lighting off, then linked again.
    let mouse = "/api/devices/virtual:mouse/scene";
    assert_eq!(app.send("PATCH", mouse, json!({ "off": true })).await.0, OK);
    assert_eq!(app.get(mouse).await["scene"], json!({ "layers": [], "over_linked": true, "off": true }));
    assert_eq!(app.device("virtual:mouse").await["linked"], false);
    assert_eq!(app.send("PATCH", mouse, json!({ "off": false })).await.0, OK);
    assert_eq!(app.get(mouse).await, json!({ "linked": true, "scene": null }));

    // The memory sticks' shared effects.
    let group = "/api/groups/memory/scene";
    let shared = json!({ "layers": [ { "name": "Sparks", "effect": { "type": "solid", "color": "#ff0000" } } ], "over_linked": false });
    assert_eq!(app.send("PUT", group, shared).await.0, OK);
    assert_eq!(app.send("PATCH", group, json!({ "off": true })).await.0, OK);
    let scene = app.get(group).await["scene"].clone();
    assert_eq!((&scene["off"], &scene["layers"][0]["name"]), (&json!(true), &json!("Sparks")));
    assert_eq!(app.send("PATCH", group, json!({ "off": false })).await.0, OK);
    assert_eq!(app.get(group).await["scene"]["layers"][0]["name"], "Sparks");

    // Another profile runs now: the switch acts on it, the other keeps its state.
    assert_eq!(app.send("PUT", "/api/profiles/Night", json!({ "layers": [] })).await.0, OK);
    assert_eq!(app.call("POST", "/api/profiles/Night/activate", None, &[]).await.0, OK);
    assert_eq!(app.send("PATCH", uri, json!({ "off": true })).await.0, OK);
    let profiles = lock(&app.state.config).profiles.clone();
    assert!(profiles["Night"].devices["virtual:keyboard"].off);
    assert!(!profiles["Default"].devices["virtual:keyboard"].off);

    // Off needs the device; on takes any id; nothing else is taken.
    let gone = "/api/devices/virtual:none/scene";
    assert_eq!(app.send("PATCH", gone, json!({ "off": true })).await.0, NOT_FOUND);
    assert_eq!(app.send("PATCH", gone, json!({ "off": false })).await.0, OK);
    assert_eq!(app.send("PATCH", uri, json!({ "off": true, "layers": [] })).await.0, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(app.send("PATCH", "/api/groups/fans/scene", json!({ "off": true })).await.0, NOT_FOUND);
}

/// A device's stack around the linked lighting: layers below it, its blend and
/// opacity, saved and read back; a body without them (an older website) still works.
#[tokio::test]
async fn device_scenes_keep_layers_below_the_linked_lighting() {
    let app = TestApp::new("device-scene-below");
    let uri = "/api/devices/virtual:keyboard/scene";
    let stack = json!({ "over_linked": true,
        "layers": [ { "name": "Above", "effect": { "type": "solid", "color": "#00ff00" }, "blend": "add" } ],
        "below": [ { "name": "Heat", "effect": { "type": "gauge", "mode": "color",
            "value": { "signal": "cpu.temp", "input": [30, 90], "output": [0, 1] } } } ],
        "linked_blend": "screen", "linked_opacity": 0.6 });
    let (status, v) = app.send("PUT", uri, stack).await;
    assert_eq!((status, v), (OK, json!({ "ok": true })));
    let got = app.get(uri).await["scene"].clone();
    assert_eq!(got["below"][0]["name"], "Heat");
    assert_eq!(got["layers"][0]["name"], "Above");
    assert_eq!(got["linked_blend"], "screen");
    assert!((got["linked_opacity"].as_f64().unwrap() - 0.6).abs() < 1e-6);
    let saved = Config::load(&app.dir.join("config.json")).unwrap();
    let own = &saved.profiles["Default"].devices["virtual:keyboard"];
    assert_eq!((own.below.len(), own.layers.len()), (1, 1), "saved into the profile");
    assert_eq!(app.device("virtual:keyboard").await["linked"], false);

    // A layer below that doesn't build: 400 naming it, the stack stays.
    let bad = json!({ "over_linked": true, "layers": [],
        "below": [ { "name": "Fire", "effect": { "type": "fire", "palette": "nope" } } ] });
    let (status, v) = app.send("PUT", uri, bad).await;
    assert_eq!(status, BAD);
    assert!(v["error"].as_str().unwrap().contains("device virtual:keyboard below layer 1 (Fire)"), "{v}");
    assert_eq!(app.get(uri).await["scene"]["below"][0]["name"], "Heat");

    // An older website's body (no `below`): plain layers on top, nothing else saved.
    let old = json!({ "over_linked": true, "layers": [ { "effect": { "type": "solid", "color": "#ff0000" } } ] });
    assert_eq!(app.send("PUT", uri, old).await.0, OK);
    let got = app.get(uri).await["scene"].clone();
    assert!(got.get("below").is_none() && got.get("linked_blend").is_none() && got.get("linked_opacity").is_none(), "{got}");
}

#[tokio::test]
async fn putting_the_scene_without_devices_keeps_device_scenes() {
    let app = TestApp::new("scene-devices");
    let own = json!({ "layers": [ { "effect": { "type": "solid", "color": "#ff0000" } } ],
        "over_linked": true });
    assert_eq!(app.send("PUT", "/api/devices/virtual:gpu/scene", own).await.0, OK);
    let linked =
        json!({ "layers": [ { "name": "Edited", "effect": { "type": "rainbow_wave" } } ] });
    assert_eq!(app.send("PUT", "/api/scene", linked).await.0, OK);
    let scene = app.get("/api/scene").await;
    assert_eq!(scene["layers"][0]["name"], "Edited");
    assert_eq!(scene["devices"]["virtual:gpu"]["over_linked"], true, "kept");
    assert!(lock(&app.state.config).profiles["Default"].devices.contains_key("virtual:gpu"));

    // With a `devices` field they are replaced, even by entries for absent devices.
    let replaced = json!({ "layers": [], "devices": {
        "virtual:ram1": { "layers": [] }, "gone:device": { "layers": [] } } });
    assert_eq!(app.send("PUT", "/api/scene", replaced).await.0, OK);
    let devices = app.get("/api/scene").await["devices"].clone();
    assert_eq!(devices["virtual:ram1"], json!({ "layers": [], "over_linked": false }));
    assert!(devices["gone:device"].is_object() && devices.get("virtual:gpu").is_none());
    assert_eq!(app.device("virtual:ram1").await["linked"], false);
    assert_eq!(app.device("virtual:gpu").await["linked"], true);

    // A device layer that doesn't build rejects the whole scene.
    let bad = json!({ "layers": [], "devices": { "virtual:gpu": { "layers": [
        { "effect": { "type": "plasma", "palette": "nope" } } ] } } });
    let (status, v) = app.send("PUT", "/api/scene", bad).await;
    assert_eq!(status, BAD);
    let error = v["error"].as_str().unwrap();
    assert!(error.starts_with("device virtual:gpu layer 1 (unnamed): "), "{v}");
    assert!(app.get("/api/scene").await["devices"]["virtual:ram1"].is_object());

    // Bodies of the wrong shape get 422, as everywhere else.
    for body in [json!({ "layers": 5 }), json!({ "devices": [] }), json!([1])] {
        let (status, v) = app.send("PUT", "/api/scene", body.clone()).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert!(v["error"].is_string(), "{body}: {v}");
    }
}

#[tokio::test]
async fn device_scenes_belong_to_the_profile_that_runs() {
    let app = TestApp::new("device-scene-profiles");
    let s = &app.state;
    assert_eq!(app.send("PUT", "/api/profiles/Game", json!({ "layers": [] })).await.0, OK);
    lock(&s.config).games.auto_profiles =
        serde_json::from_value(json!([ { "process": "game.exe", "profile": "Game" } ])).unwrap();
    let mut failed = None;
    profiles::check(s, |p| p.eq_ignore_ascii_case("game.exe"), &mut failed);
    assert_eq!(app.get("/api/profiles").await["active"], "Game");

    let own = json!({ "layers": [ { "effect": { "type": "solid", "color": "#00ff00" } } ] });
    assert_eq!(app.send("PUT", "/api/devices/virtual:mouse/scene", own).await.0, OK);
    {
        let cfg = lock(&s.config);
        assert!(cfg.profiles["Game"].devices.contains_key("virtual:mouse"));
        assert!(cfg.profiles["Default"].devices.is_empty());
    }
    assert!(app.get("/api/profiles/Game").await["devices"]["virtual:mouse"].is_object());

    // Back on the selected profile, the device follows the linked effects again.
    profiles::check(s, |_| false, &mut failed);
    assert_eq!(app.get("/api/profiles").await["active"], "Default");
    assert_eq!(app.device("virtual:mouse").await["linked"], true);
    profiles::check(s, |p| p.eq_ignore_ascii_case("game.exe"), &mut failed);
    assert_eq!(app.device("virtual:mouse").await["linked"], false);
}

#[tokio::test]
async fn parts_are_sanitised_saved_and_laid_out() {
    let app = TestApp::new("parts");
    // A plain 40-LED strip, laid out as one line.
    let strip = VirtualDevice::new(
        "strip",
        "Strip",
        DeviceKind::LedStrip,
        vec![ZoneInfo::new("Strip", 40, ZoneLayout::Linear).resizable(1, 300)],
    );
    app.state.devices.adopt(Box::new(strip), &DeviceSettings::default());
    app.state.rebuild_engine();
    let uri = "/api/devices/virtual:strip";
    let strip = app.device("virtual:strip").await;
    assert_eq!(strip["parts"], json!([]));
    assert_eq!(strip["placement"]["mirror"], false);
    let generation = app.get("/api/status").await["layout_gen"].as_u64().unwrap();

    let parts = json!([
        { "zone": 0, "count": 0, "name": format!("  {}  ", "x".repeat(80)),
          "x": -5, "y": 99, "w": 0.1, "h": 300, "rotation": -90, "mirror": true },
        { "zone": 0, "start": 30, "name": " Right ", "x": 80, "y": 10, "w": 10, "h": 2 },
        { "zone": 3, "x": 1, "y": 1, "w": 1, "h": 1 }
    ]);
    let (status, v) = app.send("PATCH", uri, json!({ "parts": parts })).await;
    assert_eq!(status, OK, "{v}");
    let first = &v["parts"][0];
    assert_eq!((first["start"].clone(), first["count"].clone()), (json!(0), json!(1)));
    assert_eq!(first["name"], "x".repeat(64));
    assert_eq!(
        [&first["x"], &first["y"], &first["w"], &first["h"]],
        // Turned 270°, the 0.25 × 100 part is drawn 100 wide: centred across.
        [&json!(49.875), &json!(49.875), &json!(0.25), &json!(100.0)],
        "clamped into the canvas, at least 0.25 (4 mm) in size"
    );
    assert_eq!((first["rotation"].clone(), first["mirror"].clone()), (json!(270.0), json!(true)));
    assert_eq!(v["parts"][1]["name"], "Right");
    assert_eq!(v["parts"][1]["count"], Value::Null);
    assert_eq!(v["parts"][2]["zone"], 3, "kept although the device has no zone 3");
    let after = app.get("/api/status").await["layout_gen"].as_u64().unwrap();
    assert!(after > generation, "layout generation bumped");
    let saved = Config::load(&app.dir.join("config.json")).unwrap();
    assert_eq!(saved.device("virtual:strip").parts.len(), 3, "saved per device");

    // The layout: parts per device, and `[x, y, deviceIndex, part, lx, ly]` per LED.
    let layout = app.get("/api/layout").await;
    let devices = layout["devices"].as_array().unwrap();
    let index = devices.iter().position(|d| d["id"] == "virtual:strip").unwrap();
    assert_eq!(devices[index]["parts"], v["parts"]);
    let leds = layout["leds"].as_array().unwrap();
    assert!(leds.iter().all(|l| l.as_array().unwrap().len() == 6));
    let start = devices[index]["led_start"].as_u64().unwrap() as usize;
    let led = |i: usize| leds[start + i].as_array().unwrap().clone();
    assert_eq!(led(0)[2], index);
    let parts_of: Vec<i64> = (0..40).map(|i| led(i)[3].as_i64().unwrap()).collect();
    assert_eq!(parts_of[0], 0);
    assert!(parts_of[1..30].iter().all(|p| *p == -1), "{parts_of:?}");
    assert!(parts_of[30..].iter().all(|p| *p == 1), "{parts_of:?}");
    assert_eq!(led(0)[4..], [json!(0.0125), json!(0.5)], "device space");
    // The part (0.25 × 100, turned 270° and mirrored) lies across the canvas, so
    // its one LED sits halfway across, at the bottom edge.
    assert_eq!(led(0)[..2], [json!(0.5), json!(0.9987)], "in its part, at the canvas edge");

    // More than 64 parts: 400, and nothing in the request is applied.
    let many: Vec<Value> = (0..65)
        .map(|_| json!({ "zone": 0, "x": 1, "y": 1, "w": 1, "h": 1 }))
        .collect();
    let (status, v) = app
        .send("PATCH", uri, json!({ "parts": many, "name": "Nope" }))
        .await;
    assert_eq!(status, BAD);
    assert!(v["error"].as_str().unwrap().contains("64"), "{v}");
    let kept = lock(&app.state.config).device("virtual:strip");
    assert_eq!((kept.parts.len(), kept.name), (3, None));
    let exactly: Vec<Value> = (0..64)
        .map(|i| json!({ "zone": 0, "start": i % 40, "count": 1, "x": 1, "y": 1, "w": 1, "h": 1 }))
        .collect();
    assert_eq!(app.send("PATCH", uri, json!({ "parts": exactly })).await.0, OK);

    // `[]` removes them all; placements can be mirrored.
    let body =
        json!({ "parts": [], "placement": { "x": 1, "y": 2, "w": 30, "h": 3, "mirror": true } });
    let (status, v) = app.send("PATCH", uri, body).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["parts"], json!([]));
    assert_eq!(v["placement"]["mirror"], true);
    let layout = app.get("/api/layout").await;
    let leds = layout["leds"].as_array().unwrap();
    let me = layout["devices"].as_array().unwrap().iter().find(|d| d["id"] == "virtual:strip").unwrap().clone();
    let start = me["led_start"].as_u64().unwrap() as usize;
    let n = me["led_count"].as_u64().unwrap() as usize;
    assert!(leds[start..start + n].iter().all(|l| l[3] == -1), "no LED in a part any more");
}

#[tokio::test]
async fn hubs_are_placed_as_their_rows() {
    let app = TestApp::new("rows");
    // The demo hub has fans on ports 1, 2 and 3: a row each, placed on its own.
    let hub = app.device("virtual:hub").await;
    assert_eq!(hub["rows"], json!(["Port 1", "Port 2", "Port 3"]));
    let parts = hub["parts"].as_array().unwrap();
    let rows: Vec<(&str, u64, Option<u64>)> = parts
        .iter()
        .map(|p| (p["group"].as_str().unwrap(), p["zone"].as_u64().unwrap(), p["zones"].as_u64()))
        .collect();
    assert_eq!(rows, [("Port 1", 0, Some(3)), ("Port 2", 3, Some(3)), ("Port 3", 6, None)]);
    assert!(parts.iter().all(|p| p.get("link").is_none()), "no row is linked with another: {parts:?}");
    let saved = lock(&app.state.config).device("virtual:hub");
    assert!(saved.placement.is_some() && saved.parts.len() == 3, "saved, so it stays split");
    // Every hub LED is in a row, and the rows sit where they were in the hub.
    let layout = app.get("/api/layout").await;
    let me = layout["devices"].as_array().unwrap().iter().find(|d| d["id"] == "virtual:hub").unwrap().clone();
    let (start, n) = (me["led_start"].as_u64().unwrap() as usize, me["led_count"].as_u64().unwrap() as usize);
    let leds = layout["leds"].as_array().unwrap();
    assert!(leds[start..start + n].iter().all(|l| l[3] != -1));

    // Rows can't be put back into the hub: they come back where they were.
    let uri = "/api/devices/virtual:hub";
    let (status, v) = app.send("PATCH", uri, json!({ "parts": [] })).await;
    assert_eq!((status, v["parts"].clone()), (OK, hub["parts"].clone()));
    // Older pages' "Split into rows" changes nothing now.
    let (status, v) = app.call("POST", "/api/devices/virtual:hub/split_rows", None, &[]).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["parts"], hub["parts"]);
    // A device without rows says so.
    let (status, v) = app.call("POST", "/api/devices/virtual:aio/split_rows", None, &[]).await;
    assert_eq!(status, BAD);
    assert!(v["error"].as_str().unwrap().contains("no rows"), "{v}");
    // Two more fans on port 1: port 2's row follows its fans to zones 5 to 7.
    let (status, v) = app.send("PATCH", uri, json!({ "options": { "fans_1": 4 } })).await;
    assert_eq!(status, OK, "{v}");
    let port2 = v["parts"].as_array().unwrap().iter().find(|p| p["group"] == "Port 2").unwrap().clone();
    assert_eq!((port2["zone"].clone(), port2["zones"].clone()), (json!(4), json!(3)));
}

#[tokio::test]
async fn a_hub_saved_in_one_piece_is_placed_as_its_rows_at_start() {
    use candela_core::Placement;
    use candela_core::layout::Part;
    let at = Placement { x: 10.0, y: 20.0, w: 22.5, h: 20.0, rotation: 0.0, mirror: false };
    // A run of a fan placed by hand, linked with nothing: kept as it is.
    let run = Part {
        start: 0,
        count: Some(4),
        ..Part::of_zones(1..2, "Front run", Placement { x: 60.0, y: 60.0, w: 5.0, h: 1.0, rotation: 0.0, mirror: false })
    };
    let app = TestApp::made("rows-migrate", |state| {
        let mut cfg = lock(&state.config);
        let e = cfg.devices.entry("virtual:hub".into()).or_default();
        e.placement = Some(at);
        e.parts = vec![run.clone()];
    });
    let saved = lock(&app.state.config).device("virtual:hub");
    let groups: Vec<Option<&str>> = saved.parts.iter().map(|p| p.group.as_deref()).collect();
    assert_eq!(groups, [None, Some("Port 1"), Some("Port 2"), Some("Port 3")], "the run first, then a part per row");
    assert_eq!(saved.parts[0], run, "the run is left as it was");
    assert!(saved.parts.iter().all(|p| p.link.is_none()));
    // Each row exactly where it sat in the hub: inside its rectangle, the rows
    // one under the other, as wide as their fans.
    let snap = app.state.devices.snapshot().into_iter().find(|d| d.info.id == "virtual:hub").unwrap();
    let placement = saved.placement.unwrap();
    assert_eq!(saved.parts[1..], AppState::row_parts(&snap, &placement)[..], "rows from the hub's own rectangle");
    for p in &saved.parts[1..] {
        let q = p.placement;
        assert!(q.x >= placement.x - 1e-3 && q.x + q.w <= placement.x + placement.w + 1e-3, "{q:?} in {placement:?}");
        assert!(q.y >= placement.y - 1e-3 && q.y + q.h <= placement.y + placement.h + 1e-3, "{q:?} in {placement:?}");
    }
    assert!(saved.parts[1].placement.y < saved.parts[2].placement.y && saved.parts[2].placement.y < saved.parts[3].placement.y);
    // Every LED of the hub is in a part, so the hub's own rectangle holds none.
    let layout = app.get("/api/layout").await;
    let me = layout["devices"].as_array().unwrap().iter().find(|d| d["id"] == "virtual:hub").unwrap().clone();
    let (start, n) = (me["led_start"].as_u64().unwrap() as usize, me["led_count"].as_u64().unwrap() as usize);
    assert!(layout["leds"].as_array().unwrap()[start..start + n].iter().all(|l| l[3] != -1));
}

#[tokio::test]
async fn a_hubs_rows_follow_its_ports_by_name() {
    use candela_core::Placement;
    let app = TestApp::new("rows-ports");
    let uri = "/api/devices/virtual:hub";
    let saved = || lock(&app.state.config).device("virtual:hub");
    let row = |name: &str| saved().parts.into_iter().find(|p| p.group.as_deref() == Some(name));
    // Port 2's row dragged away and turned, linked by an older page with port 3's.
    let moved = Placement { x: 70.0, y: 70.0, w: 22.5, h: 7.5, rotation: 90.0, mirror: false };
    {
        let mut cfg = lock(&app.state.config);
        let e = cfg.devices.get_mut("virtual:hub").unwrap();
        for p in &mut e.parts {
            if p.group.as_deref() == Some("Port 2") {
                p.placement = moved;
            }
            if p.group.as_deref() != Some("Port 1") {
                p.link = Some("rows".into());
            }
        }
    }
    app.state.rebuild_engine();
    assert!(saved().parts.iter().all(|p| p.link.is_none()), "rows don't move each other");
    let port1 = row("Port 1").unwrap();
    // Port 3 set to no fans: its row goes; the others stay where they are.
    let (status, v) = app.send("PATCH", uri, json!({ "options": { "fans_3": 0 } })).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["rows"], json!(["Port 1", "Port 2"]));
    assert!(row("Port 3").is_none());
    assert_eq!(row("Port 2").unwrap().placement.rotation, 90.0);
    let p2 = row("Port 2").unwrap().placement;
    assert!((p2.x + p2.w / 2.0 - (moved.x + moved.w / 2.0)).abs() < 1e-3, "{p2:?}");
    let (a, b) = (row("Port 1").unwrap().placement, port1.placement);
    assert!((a.x - b.x).abs() < 1e-3 && (a.y - b.y).abs() < 1e-3 && (a.w - b.w).abs() < 1e-3 && (a.h - b.h).abs() < 1e-3, "{a:?} vs {b:?}");
    // Fans on port 4: a row of its own, where it sits in the hub; the others stay.
    let (status, v) = app.send("PATCH", uri, json!({ "options": { "fans_4": 2 } })).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["rows"], json!(["Port 1", "Port 2", "Port 4"]));
    let port4 = row("Port 4").expect("a row for port 4");
    assert_eq!((port4.zone, port4.zones, port4.link), (6, Some(2), None));
    assert_eq!(row("Port 2").unwrap().placement.rotation, 90.0);
    // Down to one port: the hub is one piece again, where that row was.
    let before = row("Port 1").unwrap().placement;
    for key in ["fans_2", "fans_4"] {
        let (status, v) = app.send("PATCH", uri, json!({ "options": { key: 0 } })).await;
        assert_eq!(status, OK, "{v}");
    }
    let one = saved();
    assert!(one.parts.is_empty(), "{:?}", one.parts);
    let p = one.placement.unwrap();
    assert!((p.x - before.x).abs() < 1e-3 && (p.y - before.y).abs() < 1e-3, "{p:?} vs {before:?}");
    // Back to two ports: rows again, the new one where it sits in the hub.
    let (status, v) = app.send("PATCH", uri, json!({ "options": { "fans_2": 3 } })).await;
    assert_eq!(status, OK, "{v}");
    let groups: Vec<Option<String>> = saved().parts.into_iter().map(|p| p.group).collect();
    assert_eq!(groups, [Some("Port 1".into()), Some("Port 2".into())]);
}

#[test]
fn merge_patch_follows_rfc_7386() {
    let mut v = json!({ "a": 1, "b": { "c": 2, "d": 3 }, "e": [1, 2], "f": 4 });
    merge_patch(
        &mut v,
        &json!({ "a": null, "b": { "c": 5 }, "e": [3], "f": { "g": 1 } }),
    );
    assert_eq!(
        v,
        json!({ "b": { "c": 5, "d": 3 }, "e": [3], "f": { "g": 1 } })
    );
}

#[test]
fn settings_refuse_an_openrgb_server_listed_twice() {
    let mut cfg = Config::default();
    let patch = |v: Value| -> SettingsPatch { serde_json::from_value(v).unwrap() };
    let twice = json!({ "openrgb": [ { "host": "127.0.0.1", "port": 6742 }, { "host": "10.0.0.2" }, { "host": "127.0.0.1" } ] });
    let Err(e) = apply_settings(&mut cfg, patch(twice)) else {
        panic!("a server listed twice is refused");
    };
    assert_eq!((e.0, e.1.as_str()), (StatusCode::BAD_REQUEST, "the OpenRGB server 127.0.0.1:6742 is listed twice"));
    assert!(cfg.openrgb.is_empty(), "nothing changed");
    let fine = json!({ "openrgb": [ { "host": "127.0.0.1" }, { "host": "127.0.0.1", "port": 6743 } ] });
    assert!(apply_settings(&mut cfg, patch(fine)).is_ok());
    assert_eq!(cfg.openrgb.len(), 2);
}

#[test]
fn rule_changes_alone_do_not_reload_the_integrations() {
    let mut cfg = Config::default();
    let patch = |v: Value| -> SettingsPatch { serde_json::from_value(v).unwrap() };
    let rules =
        json!({ "games": { "auto_profiles": [ { "process": "aces.exe", "profile": "Game" } ] } });
    let fx = apply_settings(&mut cfg, patch(rules)).unwrap();
    assert!(fx.rules && !fx.games);
    assert_eq!(cfg.games.auto_profiles[0].process, "aces.exe");
    assert!(
        cfg.games.auto_profiles[0].enabled && cfg.games.auto_profiles[0].pause_devices.is_empty()
    );
    let fx = apply_settings(&mut cfg, patch(json!({ "games": { "adapters": false } }))).unwrap();
    assert!(fx.games && !fx.rules);
    assert_eq!(cfg.games.auto_profiles.len(), 1, "other fields are kept");
}

#[test]
fn chroma_changes_alone_do_not_reload_the_integrations() {
    let mut cfg = Config::default();
    assert!(!cfg.games.chroma.enabled, "off until the user turns it on");
    let patch = |v: Value| -> SettingsPatch { serde_json::from_value(v).unwrap() };
    let fx = apply_settings(&mut cfg, patch(json!({ "games": { "chroma": { "enabled": true } } }))).unwrap();
    assert!(fx.chroma && !fx.games && !fx.rules);
    assert!(cfg.games.chroma.enabled);
    let fx = apply_settings(&mut cfg, patch(json!({ "games": { "chroma": { "blocked": ["wallpaper64.exe"] } } }))).unwrap();
    assert!(fx.chroma && !fx.games);
    assert!(cfg.games.chroma.enabled && cfg.games.chroma.is_blocked("Wallpaper64.exe"));
    let fx = apply_settings(&mut cfg, patch(json!({ "games": { "adapters": false } }))).unwrap();
    assert!(fx.games && !fx.chroma);
}

#[tokio::test]
async fn placements_follow_their_drawing_instead_of_stretching_it() {
    use candela_core::Placement;
    let app = TestApp::new("fit-drawings");
    let size = |id: &str| -> [f32; 2] {
        let snap = app.state.devices.snapshot().into_iter().find(|d| d.info.id == id).unwrap();
        snap.drawing.as_ref().unwrap().size_mm
    };
    let saved = |id: &str| lock(&app.state.config).device(id);
    // The demo hub starts split into rows, its drawing size kept with its place.
    let before = saved("virtual:hub");
    assert_eq!(before.drawing_mm, Some(size("virtual:hub")));
    let (p0, row0) = (before.placement.unwrap(), before.parts[0].placement);

    // A fourth fan on port 1: the hub and its first row get wider, not squashed.
    let (status, v) = app.send("PATCH", "/api/devices/virtual:hub", json!({ "options": { "fans_1": 4 } })).await;
    assert_eq!(status, OK, "{v}");
    let after = saved("virtual:hub");
    let mm = size("virtual:hub");
    let p1 = after.placement.unwrap();
    assert!((p1.w / p1.h - mm[0] / mm[1]).abs() < 0.01, "the hub keeps its proportions: {p1:?} for {mm:?}");
    assert!(p1.w > p0.w && (p1.h - p0.h).abs() < 1e-3 && (p1.x, p1.y) == (p0.x, p0.y));
    let row1 = after.parts[0].placement;
    assert!((row1.w / row0.w - 4.0 / 3.0).abs() < 0.01 && (row1.h - row0.h).abs() < 1e-3, "{row0:?} → {row1:?}");
    assert_eq!(after.drawing_mm, Some(mm));

    // A place saved before drawing sizes were kept, stretched to twice the AIO's
    // width: fitted back to its proportions once, at the height's scale.
    let aio = size("virtual:aio");
    {
        let mut cfg = lock(&app.state.config);
        let e = cfg.devices.entry("virtual:aio".into()).or_default();
        e.placement = Some(Placement { x: 5.0, y: 5.0, w: 2.0 * aio[0] / 16.0, h: aio[1] / 16.0, rotation: 0.0, mirror: false });
        e.drawing_mm = None;
    }
    app.state.rebuild_engine();
    let fixed = saved("virtual:aio");
    let p = fixed.placement.unwrap();
    assert!((p.w - aio[0] / 16.0).abs() < 1e-3 && (p.h - aio[1] / 16.0).abs() < 1e-3, "{p:?}");
    assert_eq!(fixed.drawing_mm, Some(aio));
    // Product drawings are real sizes: a stretched shape sent later is fitted back
    // to the drawing's proportions straight away, whatever was saved before.
    let (status, v) = app
        .send("PATCH", "/api/devices/virtual:aio", json!({ "placement": { "x": 5, "y": 5, "w": 30, "h": 5 } }))
        .await;
    assert_eq!(status, OK, "{v}");
    let (w, h) = (v["placement"]["w"].as_f64().unwrap() as f32, v["placement"]["h"].as_f64().unwrap() as f32);
    assert!((w / h - aio[0] / aio[1]).abs() < 0.01, "the answer has the fitted place: {w} × {h}");
    let p = saved("virtual:aio").placement.unwrap();
    assert!((p.w / p.h - aio[0] / aio[1]).abs() < 0.01, "{p:?}");
    // Scaled evenly, it stays as it is.
    let (status, _) = app
        .send("PATCH", "/api/devices/virtual:aio", json!({ "placement": { "x": 5, "y": 5, "w": aio[0] / 8.0, "h": aio[1] / 8.0 } }))
        .await;
    assert_eq!(status, OK);
    let p = saved("virtual:aio").placement.unwrap();
    assert!((p.w - aio[0] / 8.0).abs() < 1e-3 && (p.h - aio[1] / 8.0).abs() < 1e-3, "{p:?}");
}

#[tokio::test]
async fn a_ram_stick_split_from_its_light_bar_is_one_piece_again() {
    use candela_core::Placement;
    use candela_core::layout::Part;
    let app = TestApp::new("whole-part");
    // One stick on its own (the demo's RAM is one device of two sticks).
    app.state.devices.adopt(Box::new(VirtualDevice::ram("stick", "Dominator Titanium DDR5")), &DeviceSettings::default());
    let saved = || lock(&app.state.config).device("virtual:stick");
    // As an older version could save it: the light bar placed on its own over the
    // board, the stick's body left where it was.
    let bar = Placement { x: 40.0, y: 22.0, w: 8.49375, h: 0.48125, rotation: 90.0, mirror: false };
    {
        let mut cfg = lock(&app.state.config);
        let e = cfg.devices.entry("virtual:stick".into()).or_default();
        e.placement = Some(Placement { x: 60.0, y: 30.0, w: 8.49375, h: 0.48125, rotation: 90.0, mirror: false });
        e.parts = vec![Part::of_zones(0..1, "", bar)];
    }
    app.state.rebuild_engine();
    let fixed = saved();
    assert!(fixed.parts.is_empty(), "{:?}", fixed.parts);
    let p = fixed.placement.unwrap();
    assert!((p.x - bar.x).abs() < 1e-3 && (p.y - bar.y).abs() < 1e-3 && p.rotation == 90.0, "{p:?}");
    // A device with zones of its own keeps its parts: the hub's rows stay.
    assert!(!lock(&app.state.config).device("virtual:hub").parts.is_empty());
}

#[tokio::test]
async fn rows_split_off_a_squashed_hub_are_laid_out_again_with_it() {
    use candela_core::Placement;
    let app = TestApp::new("fit-rows");
    let hub = || lock(&app.state.config).device("virtual:hub");
    let mm = app
        .state
        .devices
        .snapshot()
        .into_iter()
        .find(|d| d.info.id == "virtual:hub")
        .unwrap()
        .drawing
        .as_ref()
        .unwrap()
        .size_mm;
    // As saved by an older version: the hub squashed to a third of its height, and
    // its rows split off from that squashed rectangle (never moved since).
    let good = hub();
    let squash = |p: Placement, top: f32| Placement { y: top + (p.y - top) / 3.0, h: p.h / 3.0, ..p };
    let top = good.placement.unwrap().y;
    {
        let mut cfg = lock(&app.state.config);
        let e = cfg.devices.get_mut("virtual:hub").unwrap();
        e.placement = Some(squash(good.placement.unwrap(), top));
        for part in &mut e.parts {
            part.placement = squash(part.placement, top);
        }
        e.drawing_mm = None;
    }
    app.state.rebuild_engine();
    let fixed = hub();
    let close = |a: &Placement, b: &Placement| {
        (a.x - b.x).abs() < 1e-3 && (a.y - b.y).abs() < 1e-3 && (a.w - b.w).abs() < 1e-3 && (a.h - b.h).abs() < 1e-3
    };
    assert!(close(&fixed.placement.unwrap(), &good.placement.unwrap()), "{:?}", fixed.placement);
    for (now, was) in fixed.parts.iter().zip(&good.parts) {
        assert!(close(&now.placement, &was.placement), "{} {:?} vs {:?}", now.name, now.placement, was.placement);
    }
    assert_eq!(fixed.drawing_mm, Some(mm));
}

#[tokio::test]
async fn devices_can_be_linked_on_the_layout() {
    let app = TestApp::new("links");
    for id in ["virtual:ram1", "virtual:motherboard"] {
        let (status, v) = app.send("PATCH", &format!("/api/devices/{id}"), json!({ "link": "  ram + board  " })).await;
        assert_eq!(status, OK, "{v}");
        assert_eq!(v["link"], "ram + board", "trimmed");
    }
    let (_, layout) = app.send("GET", "/api/layout", Value::Null).await;
    let link_of = |id: &str| layout["devices"].as_array().unwrap().iter().find(|d| d["id"] == id).unwrap()["link"].clone();
    assert_eq!(link_of("virtual:ram1"), "ram + board");
    assert_eq!(link_of("virtual:hub"), Value::Null);
    // "" unlinks; a link change leaves the rest of the device alone.
    let before = lock(&app.state.config).device("virtual:motherboard");
    let (status, v) = app.send("PATCH", "/api/devices/virtual:motherboard", json!({ "link": "" })).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["link"], Value::Null);
    let after = lock(&app.state.config).device("virtual:motherboard");
    assert_eq!((after.link, after.placement), (None, before.placement));
    // Long names are cut to 64 characters.
    let (_, v) = app.send("PATCH", "/api/devices/virtual:ram1", json!({ "link": "x".repeat(100) })).await;
    assert_eq!(v["link"].as_str().unwrap().len(), 64);
}

#[tokio::test]
async fn the_memory_sticks_share_effects_as_a_group() {
    let app = TestApp::new("groups");
    let groups = app.get("/api/groups").await;
    let memory = groups.as_array().unwrap().iter().find(|g| g["id"] == "memory").unwrap().clone();
    let members: Vec<&str> = memory["members"].as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap()).collect();
    // The demo's sticks are one device (as the RAM driver makes them): its only member.
    assert_eq!(members, ["virtual:ram1"]);
    assert_eq!(memory["linked"], true);
    // Shared effects: saved in the profile, running, and the sticks leave the linked layers.
    let shared = json!({ "layers": [ { "name": "Level", "effect": { "type": "solid", "color": "#ff0000" } } ], "over_linked": false });
    let (status, v) = app.send("PUT", "/api/groups/memory/scene", shared).await;
    assert_eq!(status, OK, "{v}");
    let v = app.get("/api/groups/memory/scene").await;
    assert_eq!((v["linked"].clone(), v["scene"]["layers"][0]["name"].clone()), (json!(false), json!("Level")));
    // The linked editor sends its scene without groups: they stay.
    let mut scene = app.get("/api/scene").await;
    scene.as_object_mut().unwrap().remove("groups");
    scene.as_object_mut().unwrap().remove("devices");
    let (status, _) = app.send("PUT", "/api/scene", scene).await;
    assert_eq!(status, OK);
    assert_eq!(app.get("/api/groups/memory/scene").await["linked"], false);
    let active = app.get("/api/profiles").await["active"].as_str().unwrap().to_string();
    assert!(lock(&app.state.config).profiles[&active].groups.contains_key("memory"));
    // Linked again; unknown groups are refused.
    let (status, _) = app.send("DELETE", "/api/groups/memory/scene", Value::Null).await;
    assert_eq!(status, OK);
    assert_eq!(app.get("/api/groups/memory/scene").await["linked"], true);
    let (status, _) = app.send("PUT", "/api/groups/fans/scene", json!({ "layers": [] })).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[test]
fn live_clients_ask_for_the_canvas_picture_and_the_leds() {
    use super::LiveRequest::{Canvas, Leds, NoCanvas};
    assert_eq!(live_request(r#"{"type":"canvas","on":true}"#), Some(Canvas(None)));
    assert_eq!(
        live_request(r#"{"type":"canvas","on":true,"view":[0.1,0.2,0.6,0.7]}"#),
        Some(Canvas(Some([0.1, 0.2, 0.6, 0.7])))
    );
    assert_eq!(live_request(r#"{"type":"canvas","on":false}"#), Some(NoCanvas));
    assert_eq!(live_request(r#"{"type":"leds","on":false}"#), Some(Leds(false)));
    assert_eq!(live_request(r#"{"type":"leds","on":true}"#), Some(Leds(true)));
    assert_eq!(live_request(r#"{"type":"other","on":true}"#), None);
    assert_eq!(live_request(r#"{"type":"canvas"}"#), None);
    assert_eq!(live_request("nonsense"), None);
}

/// The demo's Galahad II LCD gets its pump head put on the X870E board's CPU
/// socket by itself: when both first appear, and once for a layout saved before
/// (whose pump head was never placed on its own); a pump head placed by hand is
/// left where it is; the button puts it back.
#[tokio::test]
async fn the_aio_pump_head_goes_on_the_cpu_socket_by_itself_once() {
    use candela_core::Placement;
    use candela_core::layout::Part;
    use candela_core::layout::sockets::{self, Board};
    let app = TestApp::new("pump-socket");
    let saved = |id: &str| lock(&app.state.config).device(id);
    let snap = |id: &str| app.state.devices.snapshot().into_iter().find(|d| d.info.id == id).unwrap();
    let socket = || {
        let (board, dr) = (saved("virtual:motherboard"), snap("virtual:motherboard").drawing.unwrap());
        sockets::sockets(&[Board { placement: board.placement.unwrap(), drawing: &dr }]).remove(0)
    };
    let centre = |p: &Placement| [p.x + p.w / 2.0, p.y + p.h / 2.0];
    let on_socket = |p: &Placement| {
        let (c, s) = (centre(p), socket());
        (c[0] - s.centre[0]).hypot(c[1] - s.centre[1]) < 1e-3
    };
    let pump_mm = snap("virtual:aio").drawing.unwrap().zones[0].rect_mm;
    let check_seated = |what: &str| {
        let (aio, board) = (saved("virtual:aio"), saved("virtual:motherboard"));
        assert!(aio.pump_placed, "{what}");
        assert_eq!(aio.parts.len(), 1, "{what}: {:?}", aio.parts);
        let pump = &aio.parts[0];
        assert_eq!((pump.zone, pump.zones, pump.count), (0, None, None), "{what}: the whole pump head");
        assert!(on_socket(&pump.placement), "{what}: {:?} on {:?}", pump.placement, socket());
        // Its real size at the board's scale (the board is at true size, 16 mm a unit).
        assert!((pump.placement.w * 16.0 - pump_mm[2]).abs() < 0.05 && (pump.placement.h * 16.0 - pump_mm[3]).abs() < 0.05, "{what}");
        assert!(board.link.is_some() && pump.link == board.link, "{what}: linked with the board");
    };

    // First appearance: both are new, so both get their first places saved.
    check_seated("first appearance");
    let fans_at = saved("virtual:aio").placement.unwrap();
    // The layout serves the part with its link.
    let (_, layout) = app.send("GET", "/api/layout", Value::Null).await;
    let aio = layout["devices"].as_array().unwrap().iter().find(|d| d["id"] == "virtual:aio").unwrap().clone();
    assert_eq!(aio["parts"][0]["link"], layout["devices"].as_array().unwrap().iter().find(|d| d["id"] == "virtual:motherboard").unwrap()["link"]);

    // Once only: the user puts the pump back into the AIO, and it stays there.
    let (status, v) = app.send("PATCH", "/api/devices/virtual:aio", json!({ "parts": [] })).await;
    assert_eq!(status, OK, "{v}");
    app.state.rebuild_engine();
    assert!(saved("virtual:aio").parts.is_empty());

    // A layout saved before: the AIO placed, its pump never placed on its own.
    {
        let mut cfg = lock(&app.state.config);
        cfg.devices.get_mut("virtual:motherboard").unwrap().link = None;
        cfg.devices.get_mut("virtual:aio").unwrap().pump_placed = false;
    }
    app.state.rebuild_engine();
    check_seated("existing layout");
    assert_eq!(saved("virtual:aio").placement, Some(fans_at), "the radiator and fans stay where they are");

    // Placed by hand (before this version): left where it is, never moved again.
    let by_hand = Placement { x: 80.0, y: 80.0, w: 4.5, h: 4.5, rotation: 0.0, mirror: false };
    {
        let mut cfg = lock(&app.state.config);
        let e = cfg.devices.get_mut("virtual:aio").unwrap();
        e.parts = vec![Part::of_zones(0..1, "My pump", by_hand)];
        e.pump_placed = false;
    }
    app.state.rebuild_engine();
    let aio = saved("virtual:aio");
    assert!(aio.pump_placed);
    assert_eq!((aio.parts.len(), aio.parts[0].placement, aio.parts[0].link.clone()), (1, by_hand, None));

    // The button: on the socket again, linked, keeping its name.
    let (status, v) = app.send("POST", "/api/devices/virtual:aio/pump_on_socket", json!({})).await;
    assert_eq!(status, OK, "{v}");
    check_seated("by hand");
    assert_eq!(saved("virtual:aio").parts[0].name, "My pump");
    // On a socket by name; one the board doesn't have, or a device without a pump, is refused.
    let (status, _) = app
        .send("POST", "/api/devices/virtual:aio/pump_on_socket", json!({ "board": "virtual:motherboard", "socket": "AM5" }))
        .await;
    assert_eq!(status, OK);
    let (status, v) = app
        .send("POST", "/api/devices/virtual:aio/pump_on_socket", json!({ "board": "virtual:motherboard", "socket": "LGA1700" }))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    let (status, v) = app.send("POST", "/api/devices/virtual:hub/pump_on_socket", json!({})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    assert!(v["error"].as_str().unwrap_or_default().contains("no pump head"), "{v}");

    // Unlinked and moved by hand afterwards: it stays.
    let mut part = saved("virtual:aio").parts[0].clone();
    part.link = None;
    part.placement = by_hand;
    let (status, _) = app.send("PATCH", "/api/devices/virtual:aio", json!({ "parts": [part] })).await;
    assert_eq!(status, OK);
    app.state.rebuild_engine();
    assert_eq!(saved("virtual:aio").parts[0].placement, by_hand);
}
