//! A screen that is a USB device of its own beside its device (an ELITE LCD cap and
//! its COMMANDER CORE), over HTTP: paired by the rules of `lcd/pairing.rs`, picked by
//! the user (remembered by both serial numbers), shown in the device's drawing, and
//! off while its device is.

use super::{BAD, FORBIDDEN, NOT_FOUND, OK, TestApp};
use crate::config::{DeviceSettings, LcdSettings};
use crate::lcd::pairing::ScreenPick;
use crate::lcd::testing::FakeLcd;
use crate::state::lock;
use candela_core::products::{Drawing, ScreenSpot, generic};
use candela_core::virtual_device::VirtualDevice;
use candela_core::{Capabilities, Device, DeviceInfo, DeviceKind, DeviceResult, Rgb, ZoneInfo, ZoneLayout};
use serde_json::{Value, json};

const CAP: &str = "corsair_lcd:1b1c:0c33:1234567890123";
const CAP_SERIAL: &str = "1234567890123";

/// A cooler whose drawing has a screen to pair, as the COMMANDER CORE's driver draws
/// one with a cooler on its pump port and an LCD module listed.
struct Cooler {
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    drawing: Drawing,
}

impl Cooler {
    fn new(id: &str, serial: &str) -> Self {
        let mut info = VirtualDevice::fan("cooler", "Cooler").info().clone();
        info.id = id.into();
        info.name = "iCUE H150i ELITE LCD".into();
        info.kind = DeviceKind::Cooler;
        info.serial = Some(serial.into());
        let zones = vec![ZoneInfo::new("Pump · H150i ELITE LCD pump head", 24, ZoneLayout::Ring)];
        let mut drawing = generic::drawing(DeviceKind::Cooler, &zones);
        drawing.screen = Some(ScreenSpot {
            lcd: None,
            rect_mm: [10.0, 10.0, 50.0, 50.0],
            lcd_match: None,
            pairs_with: vec!["corsair_lcd:1b1c:0c33:".into(), "corsair_lcd:1b1c:0c39:".into()],
        });
        Self { info, zones, drawing }
    }
}

impl Device for Cooler {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }
    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }
    fn drawing(&self) -> Option<Drawing> {
        Some(self.drawing.clone())
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities::live(30.0)
    }
    fn start(&mut self) -> DeviceResult<()> {
        Ok(())
    }
    fn write_frame(&mut self, _colors: &[Rgb]) -> DeviceResult<()> {
        Ok(())
    }
    fn stop(&mut self) -> DeviceResult<()> {
        Ok(())
    }
}

fn cap(app: &TestApp) {
    let lcd = FakeLcd::aio(CAP).round().with_serial(CAP_SERIAL);
    app.state.lcds.adopt_for_test(Box::new(lcd), &LcdSettings::default(), &app.state.lcd_env());
}

async fn cooler(app: &TestApp, id: &str, serial: &str) {
    app.state.devices.adopt(Box::new(Cooler::new(id, serial)), &DeviceSettings::default());
    app.wait_state(id, "running").await;
}

async fn put(app: &TestApp, id: &str, screen: Value) -> (axum::http::StatusCode, Value) {
    app.send("PUT", &format!("/api/devices/{id}/screen"), json!({ "screen": screen })).await
}

#[tokio::test]
async fn the_only_cap_goes_with_the_only_cooler_and_shows_in_its_drawing() {
    let app = TestApp::new("screen-pick-only");
    cooler(&app, "test:core_a", "A1").await;
    cap(&app);
    let d = app.device("test:core_a").await;
    assert_eq!(d["screen_pairing"]["screen"], CAP);
    assert_eq!(d["screen_pairing"]["how"], "only");
    assert_eq!(d["screen_pairing"]["pick"], Value::Null);
    assert_eq!(d["screen_pairing"]["choices"], json!([{ "id": CAP, "name": format!("Fake {CAP}"), "serial": CAP_SERIAL }]));
    // Devices without one to pair say nothing.
    assert_eq!(app.device("virtual:hub").await["screen_pairing"], Value::Null);
    let drawing = app.get("/api/devices/test:core_a/drawing").await;
    assert_eq!(drawing["screen"]["lcd"], CAP);
    assert_eq!(drawing["screen"]["round"], true);
    // The screen knows its cooler.
    let lcd = app.get(&format!("/api/lcds/{CAP}")).await;
    assert_eq!(lcd["device"], json!({ "id": "test:core_a", "name": "iCUE H150i ELITE LCD", "enabled": true }));
    // Handed back, the two go together.
    let plan = app.get("/api/devices/test:core_a/hand_back").await;
    let together: Vec<&str> = plan["together"].as_array().unwrap().iter().filter_map(|m| m["id"].as_str()).collect();
    assert_eq!(together, ["test:core_a", CAP], "{plan}");
    // Turned off, the cooler takes its screen with it (asked of the state: a rescan
    // would drop this fake screen, as no scan finds it).
    let mut cfg = lock(&app.state.config).clone();
    cfg.devices.entry("test:core_a".into()).or_default().enabled = false;
    assert!(app.state.screens_off(&cfg).holds(CAP, &[CAP.into()]));
    let cfg = lock(&app.state.config).clone();
    assert!(!app.state.screens_off(&cfg).holds(CAP, &[CAP.into()]));
}

#[tokio::test]
async fn with_two_coolers_the_user_picks_and_it_is_remembered_by_serial_numbers() {
    let app = TestApp::new("screen-pick-two");
    cooler(&app, "test:core_a", "A1").await;
    cooler(&app, "test:core_b", "B2").await;
    cap(&app);
    // Two coolers, one cap, no hub to go by: neither has it yet.
    for id in ["test:core_a", "test:core_b"] {
        assert_eq!(app.device(id).await["screen_pairing"]["screen"], Value::Null, "{id}");
    }
    let (code, v) = put(&app, "test:core_b", json!(CAP)).await;
    assert_eq!(code, OK, "{v}");
    assert_eq!((v["screen_pairing"]["screen"].clone(), v["screen_pairing"]["how"].clone()), (json!(CAP), json!("picked")));
    assert_eq!(v["screen_pairing"]["pick"], CAP);
    assert_eq!(
        lock(&app.state.config).screen_picks,
        [ScreenPick { device: "B2".into(), screen: Some(CAP_SERIAL.into()) }]
    );
    assert_eq!(app.get("/api/devices/test:core_b/drawing").await["screen"]["lcd"], CAP);
    assert_eq!(app.get("/api/devices/test:core_a/drawing").await["screen"]["lcd"], Value::Null);
    // The other cooler takes it over: one cap, one cooler.
    let (code, _) = put(&app, "test:core_a", json!(CAP)).await;
    assert_eq!(code, OK);
    assert_eq!(
        lock(&app.state.config).screen_picks,
        [ScreenPick { device: "A1".into(), screen: Some(CAP_SERIAL.into()) }]
    );
    assert_eq!(app.device("test:core_b").await["screen_pairing"]["screen"], Value::Null);
    // No screen at all, then back to Candela's rules.
    let (code, v) = put(&app, "test:core_a", json!("none")).await;
    assert_eq!((code, v["screen_pairing"]["pick"].clone(), v["screen_pairing"]["screen"].clone()), (OK, json!("none"), Value::Null));
    let (code, v) = put(&app, "test:core_a", json!("auto")).await;
    assert_eq!((code, v["screen_pairing"]["pick"].clone()), (OK, Value::Null));
    assert!(lock(&app.state.config).screen_picks.is_empty());
    // Saved with the settings, left out while empty.
    put(&app, "test:core_a", json!("none")).await;
    let saved = serde_json::to_value(&*lock(&app.state.config)).unwrap();
    assert_eq!(saved["screen_picks"], json!([{ "device": "A1", "screen": null }]));
    put(&app, "test:core_a", json!("auto")).await;
    let saved = serde_json::to_value(&*lock(&app.state.config)).unwrap();
    assert!(saved.get("screen_picks").is_none());
}

#[tokio::test]
async fn picks_are_checked() {
    let app = TestApp::new("screen-pick-checks");
    cooler(&app, "test:core_a", "A1").await;
    cap(&app);
    for bad in [json!("virtual_lcd:aio"), json!("corsair_lcd:1b1c:0c33:nobody"), json!(7)] {
        let (code, v) = put(&app, "test:core_a", bad.clone()).await;
        assert_eq!(code, BAD, "{bad}: {v}");
    }
    let (code, _) = app.send("PUT", "/api/devices/test:core_a/screen", json!({})).await;
    assert_eq!(code, BAD);
    let (code, v) = put(&app, "virtual:hub", json!("none")).await;
    assert_eq!(code, BAD, "no screen to pick: {v}");
    let (code, _) = put(&app, "test:nobody", json!("none")).await;
    assert_eq!(code, NOT_FOUND);
    let (code, _) = app.lan_call("PUT", "/api/devices/test:core_a/screen", Some(json!({ "screen": "none" }))).await;
    assert_eq!(code, FORBIDDEN);
    // A cooler without a serial number can't have a pick remembered.
    let mut nameless = Cooler::new("test:core_c", "x");
    nameless.info.serial = None;
    app.state.devices.adopt(Box::new(nameless), &DeviceSettings::default());
    app.wait_state("test:core_c", "running").await;
    let (code, v) = put(&app, "test:core_c", json!("none")).await;
    assert_eq!(code, BAD, "{v}");
    assert!(lock(&app.state.config).screen_picks.is_empty());
}
