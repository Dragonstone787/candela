//! What an Elgato Wave reports as changed on the device itself replaces the saved value.

use super::{OK, TestApp};
use crate::config::DeviceSettings;
use crate::devices::testing::Headset;
use crate::state::lock;
use serde_json::{Value, json};
use std::sync::Arc;

/// Sets the sidetone to 40 in Candela, then to 10 on the device, reads the device and
/// returns what is saved.
async fn saved_after_a_change_on_the_device(name: &str, driver: &str, wave_link: bool) -> Value {
    let app = TestApp::new(name);
    let device = Headset::with_light("wave", driver, "Elgato");
    let turned = Arc::clone(&device.turned);
    app.state.devices.adopt(Box::new(device), &DeviceSettings::default());
    let (status, v) = app.send("PATCH", "/api/devices/wave", json!({ "options": { "sidetone": 40 } })).await;
    assert_eq!(status, OK, "{v}");
    // Whether or not Wave Link runs on this PC.
    app.state.devices.set_managed_by(Arc::new(move |_| wave_link.then_some("Elgato Wave Link")));
    *turned.lock().unwrap() = Some(10.0);
    let (status, v) = app.send("POST", "/api/devices/wave/refresh", json!({})).await;
    assert_eq!(status, OK, "{v}");
    let saved = lock(&app.state.config).device("wave").options;
    assert!(!saved.contains_key("light"), "only what was saved is replaced");
    saved["sidetone"].clone()
}

#[tokio::test]
async fn a_value_changed_on_a_wave_replaces_the_saved_one() {
    let wave = candela_drivers::elgato_wave::DRIVER;
    assert_eq!(saved_after_a_change_on_the_device("wave-turned", wave, false).await.as_f64(), Some(10.0));
    // Wave Link's values aren't the user's choice in Candela, and other headsets don't
    // report their own changes.
    assert_eq!(saved_after_a_change_on_the_device("wave-link", wave, true).await.as_f64(), Some(40.0));
    assert_eq!(saved_after_a_change_on_the_device("wave-other", "test_headset", false).await.as_f64(), Some(40.0));
}
