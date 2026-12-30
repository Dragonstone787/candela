//! A USB headset's standard controls over HTTP (`devices/sound.rs`): its options
//! are its hardware's own settings, set from this PC only.

use super::{FORBIDDEN, OK, TestApp};
use crate::config::DeviceSettings;
use candela_audio::controls::testing::{Fake, container, sidetone_headset};
use candela_audio::controls::{Reading, UsbHeadset};
use candela_core::Device;
use serde_json::json;

#[tokio::test]
async fn its_settings_are_changed_from_this_pc_only() {
    let app = TestApp::new("usb-headset-options");
    let fake = Fake::new(vec![sidetone_headset(container('a'))]);
    let f = fake.state().functions[0].clone();
    let headset = UsbHeadset::new(&f, fake.boxed()).expect("a headset with controls");
    let id = headset.info().id.clone();
    app.state.devices.adopt(Box::new(headset), &DeviceSettings::default());
    app.wait_state(&id, "running").await;
    let uri = format!("/api/devices/{}", id.replace(':', "%3A"));
    let body = json!({ "options": { "uac_mic_agc": false } });
    let (status, v) = app.lan_call("PATCH", &uri, Some(body.clone())).await;
    assert_eq!(status, FORBIDDEN, "{v}");
    assert!(fake.writes().is_empty());
    // Reading it is fine from anywhere, and names it a headset with its options.
    let (status, all) = app.lan_call("GET", "/api/devices", None).await;
    assert_eq!(status, OK, "{all}");
    let v = all.as_array().unwrap().iter().find(|d| d["id"] == id).unwrap();
    assert_eq!(v["info"]["kind"], "headset");
    assert!(v["options"].as_array().unwrap().iter().any(|o| o["key"] == "uac_mic_agc" && o["group"] == "audio"), "{v}");
    let (status, v) = app.call("PATCH", &uri, Some(body), &[]).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(fake.writes(), vec![("mic-agc".to_string(), Reading::On(false))]);
    app.state.devices.stop_all();
}
