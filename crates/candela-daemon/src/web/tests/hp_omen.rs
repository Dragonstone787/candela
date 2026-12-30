//! The four places where the user asks for an HP OMEN laptop's keyboard again after its
//! driver ended its use (a call failed or didn't answer): the "look for devices"
//! button, the keyboard turned on again, its Reconnect, its module installed again.
//! Each clears the driver's mark (through `DeviceManager::omen_look_again`, a stand-in
//! here); the tests only ever set it.

use super::{OK, TestApp};
use crate::config::DeviceSettings;
use crate::devices::testing::FakeOmen;
use crate::state::lock;
use serde_json::json;

const ID: &str = FakeOmen::ID;
const URI: &str = "/api/devices/hp_omen_laptop%3Akeyboard";
const WHY: &str = "the BIOS answered hpqbiosint4 to query 0x01 with return code 3 (command not available)";

/// The service with the stand-in's look and mark, and its keyboard listed (as a scan
/// lists it) when `listed`; then a call of its driver fails.
fn app(name: &str, listed: bool) -> (TestApp, FakeOmen) {
    let omen = FakeOmen::default();
    let fake = omen.clone();
    let app = TestApp::made(name, move |state| fake.put_in(&mut state.devices));
    if listed {
        app.state.devices.adopt(omen.keyboard(), &DeviceSettings::default());
    }
    omen.end(WHY);
    (app, omen)
}

#[tokio::test]
async fn the_look_for_devices_button_asks_for_it_again() {
    let (app, omen) = app("omen-rescan", false);
    let (status, v) = app.call("POST", "/api/devices/rescan", None, &[]).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(omen.ended(), None);
}

#[tokio::test]
async fn turning_it_on_again_asks_for_it_again() {
    let (app, omen) = app("omen-on", true);
    lock(&app.state.config).devices.entry(ID.into()).or_default().enabled = false;
    let (status, v) = app.call("PATCH", URI, Some(json!({ "enabled": true })), &[]).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(omen.ended(), None);
}

#[tokio::test]
async fn its_reconnect_asks_for_it_again() {
    let (app, omen) = app("omen-reconnect", true);
    let (status, v) = app.call("POST", &format!("{URI}/reconnect"), None, &[]).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(omen.ended(), None);
}

#[tokio::test]
async fn installing_its_module_again_asks_for_it_again() {
    let (app, omen) = app("omen-module", false);
    let module = format!("/api/modules/{}", candela_drivers::hp_omen_laptop::DRIVER);
    let (status, v) = app.call("PUT", &module, Some(json!({ "installed": false })), &[]).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(omen.ended().as_deref(), Some(WHY), "removing it asks nothing");
    let (status, v) = app.call("PUT", &module, Some(json!({ "installed": true })), &[]).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(omen.ended(), None);
}

/// Other changes ask nothing: turning another device on, reconnecting another, another
/// module.
#[tokio::test]
async fn nothing_else_asks_for_it_again() {
    let (app, omen) = app("omen-others", true);
    lock(&app.state.config).devices.entry("virtual:hub".into()).or_default().enabled = false;
    let (status, v) = app.call("PATCH", "/api/devices/virtual%3Ahub", Some(json!({ "enabled": true })), &[]).await;
    assert_eq!(status, OK, "{v}");
    app.wait_state("virtual:hub", "running").await;
    let (status, v) = app.call("POST", "/api/devices/virtual%3Ahub/reconnect", None, &[]).await;
    assert_eq!(status, OK, "{v}");
    let (status, v) = app.call("PUT", "/api/modules/keychron_qmk", Some(json!({ "installed": true })), &[]).await;
    assert_eq!(status, OK, "{v}");
    let (status, v) = app.call("PATCH", URI, Some(json!({ "enabled": false })), &[]).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(omen.ended().as_deref(), Some(WHY));
}
