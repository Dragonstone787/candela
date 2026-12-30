//! A Corsair hub's USB power saving over HTTP, with a registry in memory: shown on
//! the hubs only, read once and not on every poll, turned off from this PC only,
//! directly or through the prompt for administrator rights.

use super::{FORBIDDEN, NOT_FOUND, OK, TestApp};
use crate::config::DeviceSettings;
use crate::usb_power::fake::FakeRegistry;
use crate::usb_power::{OffError, RegValue, UsbPower};
use axum::http::StatusCode;
use candela_core::{Capabilities, Device, DeviceInfo, DeviceKind, DeviceResult, Rgb, ZoneInfo, ZoneLayout};
use serde_json::{Value, json};

const NODE_ID: &str = "corsair_lighting_node:1b1c:0c0b:TESTNODE";
const NODE: &str = "/api/devices/corsair_lighting_node%3A1b1c%3A0c0b%3ATESTNODE";
const PARAMS: &str = r"VID_1B1C&PID_0C0B\6&1234&0&3\Device Parameters";

/// A hub the hubs' driver would open, without hardware.
struct Node {
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
}

impl Node {
    fn new(id: &str) -> Self {
        Self {
            info: DeviceInfo {
                id: id.into(),
                name: "Lighting Node Pro".into(),
                vendor: "Corsair".into(),
                kind: DeviceKind::Controller,
                driver: crate::usb_power::DRIVER.into(),
                location: "memory".into(),
                serial: None,
                firmware: None,
                product: None,
            },
            zones: vec![ZoneInfo::new("Channel 1", 10, ZoneLayout::Linear)],
        }
    }
}

impl Device for Node {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }
    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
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

/// The service with a hub whose power saving is on, in a registry where writing
/// needs the rights the service has (`elevated`) or the prompt gives.
fn with_node(name: &str, elevated: bool, declined: bool) -> (TestApp, FakeRegistry) {
    let reg = FakeRegistry::default();
    reg.instance(
        "VID_1B1C&PID_0C0B",
        r"6&1234&0&3",
        &[
            ("SelectiveSuspendEnabled", RegValue::Binary(vec![1, 0, 0, 0])),
            ("EnhancedPowerManagementEnabled", RegValue::Dword(1)),
        ],
    );
    reg.0.lock().unwrap().read_only = !elevated;
    let (fake, helper) = (reg.clone(), reg.clone());
    let app = TestApp::made(name, move |state| {
        state.usb_power = UsbPower::with(
            Box::new(fake),
            elevated,
            Box::new(move |hub| {
                if declined {
                    return Err(OffError::Declined);
                }
                let mut r = helper.clone();
                r.0.lock().unwrap().read_only = false;
                crate::usb_power::turn_off(&mut r, hub).map(drop).map_err(|e| OffError::Failed(format!("{e:?}")))
            }),
        );
    });
    app.state.devices.adopt(Box::new(Node::new(NODE_ID)), &DeviceSettings::default());
    (app, reg)
}

async fn off(app: &TestApp, body: Value) -> (StatusCode, Value) {
    app.call("POST", &format!("{NODE}/usb-power-saving"), Some(body), &[]).await
}

#[tokio::test]
async fn only_the_hubs_show_it_and_it_is_read_once() {
    let (app, reg) = with_node("usb-power-view", true, false);
    assert_eq!(app.device(NODE_ID).await["usb_power_saving"], json!({ "on": true }));
    // The single device's view too (a change answers it).
    let (status, d) = app.send("PATCH", NODE, json!({ "name": "Node" })).await;
    assert_eq!(status, OK, "{d}");
    assert_eq!(d["usb_power_saving"], json!({ "on": true }));
    assert_eq!(app.device("virtual:hub").await["usb_power_saving"], Value::Null);
    assert_eq!(reg.0.lock().unwrap().reads, 1, "polls use what was read");
}

#[tokio::test]
async fn with_rights_it_is_turned_off_directly() {
    let (app, reg) = with_node("usb-power-direct", true, false);
    assert_eq!(app.device(NODE_ID).await["usb_power_saving"]["on"], true);
    let (status, v) = off(&app, json!({ "off": true })).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v, json!({ "on": false, "restart_needed": true }));
    assert_eq!(reg.get(PARAMS, "SelectiveSuspendEnabled"), Some(RegValue::Dword(0)));
    assert_eq!(reg.get(PARAMS, "EnhancedPowerManagementEnabled"), Some(RegValue::Dword(0)));
    assert_eq!(app.device(NODE_ID).await["usb_power_saving"], json!({ "on": false }), "read again");
}

#[tokio::test]
async fn without_rights_the_prompt_asks_for_them() {
    let (app, reg) = with_node("usb-power-prompt", false, false);
    let (status, v) = off(&app, json!({ "off": true })).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["on"], false);
    assert_eq!(reg.get(PARAMS, "EnhancedPowerManagementEnabled"), Some(RegValue::Dword(0)));

    let (app, reg) = with_node("usb-power-declined", false, true);
    let (status, v) = off(&app, json!({ "off": true })).await;
    assert_eq!(status, FORBIDDEN, "{v}");
    assert!(v["error"].as_str().unwrap().contains("administrator rights"), "{v}");
    assert_eq!(reg.get(PARAMS, "EnhancedPowerManagementEnabled"), Some(RegValue::Dword(1)));
    assert_eq!(app.device(NODE_ID).await["usb_power_saving"]["on"], true);
}

#[tokio::test]
async fn it_is_for_this_pc_and_the_hubs_only() {
    let (app, reg) = with_node("usb-power-checks", true, false);
    let uri = format!("{NODE}/usb-power-saving");
    assert_eq!(app.lan_call("POST", &uri, Some(json!({ "off": true }))).await.0, FORBIDDEN);
    assert_eq!(off(&app, json!({})).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(off(&app, json!({ "off": false })).await.0, StatusCode::BAD_REQUEST);
    let (status, _) = app.call("POST", "/api/devices/nothing/usb-power-saving", Some(json!({ "off": true })), &[]).await;
    assert_eq!(status, NOT_FOUND);
    let (status, _) = app.call("POST", "/api/devices/virtual%3Ahub/usb-power-saving", Some(json!({ "off": true })), &[]).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(reg.0.lock().unwrap().writes.is_empty(), "nothing written");
}

/// Elsewhere than on Windows nothing applies: the field is null and the action refused.
#[cfg(not(windows))]
#[tokio::test]
async fn not_on_windows_it_does_not_apply() {
    let app = TestApp::new("usb-power-elsewhere");
    app.state.devices.adopt(Box::new(Node::new(NODE_ID)), &DeviceSettings::default());
    assert_eq!(app.device(NODE_ID).await["usb_power_saving"], Value::Null);
    assert_eq!(off(&app, json!({ "off": true })).await.0, StatusCode::CONFLICT);
}
