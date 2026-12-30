//! What devices show while the PC sleeps or is off, over HTTP.

use super::{BAD, FORBIDDEN, NOT_FOUND, OK, TestApp};
use crate::config::DeviceSettings;
use crate::sleep_lighting::SleepLook;
use crate::state::lock;
use axum::http::StatusCode;
use candela_core::virtual_device::VirtualDevice;
use candela_core::{
    Capabilities, Device, DeviceInfo, DeviceResult, Rgb, SleepLighting, ZoneInfo, ZoneLayout,
};
use serde_json::json;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A device with an effect it keeps in its flash memory, counting the writes.
struct Keeper {
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    writes: Arc<AtomicUsize>,
}

impl Device for Keeper {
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
    fn sleep_lighting(&self) -> SleepLighting {
        SleepLighting::off_and_dim().with_stored_effect("stars", "Stars")
    }
    fn store_sleep_effect(&mut self, _id: &str) -> DeviceResult<()> {
        self.writes.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

#[tokio::test]
async fn devices_list_their_choices_and_the_users_look() {
    let app = TestApp::new("sleep-view");
    let hub = app.device("virtual:hub").await;
    let sleep = &hub["sleep"];
    assert_eq!(sleep["look"], json!({ "look": "keep" }), "as it is, by default");
    assert_eq!(sleep["choices"]["off_and_dim"], true);
    assert_eq!(sleep["choices"]["effects"][0], json!({ "id": "rainbow", "label": "Rainbow", "stored": false }));
    assert_eq!(sleep["supported"], cfg!(windows));
    let aio = app.device("virtual:aio").await;
    assert_eq!(aio["sleep"]["choices"]["off_and_dim"], false);
    assert!(aio["sleep"]["choices"]["note"].as_str().unwrap().contains("flash"));

    let (code, v) = app.send("PUT", "/api/devices/virtual:hub/sleep", json!({ "look": "dim", "level": 20 })).await;
    assert_eq!(code, OK, "{v}");
    assert_eq!(v["sleep"]["look"], json!({ "look": "dim", "level": 20 }));
    assert_eq!(lock(&app.state.config).device("virtual:hub").sleep, SleepLook::Dim { level: 20 });
    let fx = json!({ "look": "effect", "effect": "breathing-rainbow" });
    let (code, v) = app.send("PUT", "/api/devices/virtual:hub/sleep", fx.clone()).await;
    assert_eq!((code, &v["sleep"]["look"]), (OK, &fx));

    for (id, bad) in [
        ("virtual:hub", json!({ "look": "dim", "level": 0 })),
        ("virtual:hub", json!({ "look": "effect", "effect": "disco" })),
        ("virtual:hub", json!({ "look": "glow" })),
        ("virtual:aio", json!({ "look": "off" })),
    ] {
        let (code, v) = app.send("PUT", &format!("/api/devices/{id}/sleep"), bad.clone()).await;
        assert_eq!(code, BAD, "{bad}: {v}");
    }
    let (code, _) = app.send("PUT", "/api/devices/virtual:nobody/sleep", json!({ "look": "off" })).await;
    assert_eq!(code, NOT_FOUND);
    // The hardware's own settings: from this PC only.
    let (code, _) = app.lan_call("PUT", "/api/devices/virtual:hub/sleep", Some(json!({ "look": "off" }))).await;
    assert_eq!(code, FORBIDDEN);
    let kept = lock(&app.state.config).device("virtual:hub").sleep;
    assert_eq!(kept, SleepLook::Effect { effect: "breathing-rainbow".into() });

    // Back to as it is: left out of the configuration file.
    let (code, _) = app.send("PUT", "/api/devices/virtual:hub/sleep", json!({ "look": "keep" })).await;
    assert_eq!(code, OK);
    let saved = serde_json::to_value(&*lock(&app.state.config)).unwrap();
    assert!(saved["devices"]["virtual:hub"].get("sleep").is_none(), "{}", saved["devices"]["virtual:hub"]);
}

#[tokio::test]
async fn an_effect_kept_in_flash_is_written_when_chosen_not_again() {
    let app = TestApp::new("sleep-flash");
    let writes = Arc::new(AtomicUsize::new(0));
    let mut info = VirtualDevice::fan("keeper", "Keeper").info().clone();
    info.id = "test:keeper".into();
    let keeper = Keeper {
        info,
        zones: vec![ZoneInfo::new("Ring", 8, ZoneLayout::Ring)],
        writes: Arc::clone(&writes),
    };
    app.state.devices.adopt(Box::new(keeper), &DeviceSettings::default());
    app.wait_state("test:keeper", "running").await;
    let stars = json!({ "look": "effect", "effect": "stars" });
    let uri = "/api/devices/test:keeper/sleep";
    assert_eq!(app.device("test:keeper").await["sleep"]["choices"]["effects"][0]["stored"], true);

    let (code, v) = app.send("PUT", uri, stars.clone()).await;
    assert_eq!(code, OK, "{v}");
    assert_eq!(writes.load(Ordering::SeqCst), 1, "written when chosen");
    let (code, _) = app.send("PUT", uri, stars.clone()).await;
    assert_eq!(code, OK);
    assert_eq!(writes.load(Ordering::SeqCst), 1, "not again for the same choice");
    // Sleeping and waking only switch to it.
    for _ in 0..2 {
        crate::session_events::suspending(&app.state);
        crate::session_events::resumed(&app.state);
        app.wait_state("test:keeper", "running").await;
    }
    assert_eq!(writes.load(Ordering::SeqCst), 1);
    // Another choice, then this one again: the user changed it, so it is written.
    app.send("PUT", uri, json!({ "look": "off" })).await;
    app.send("PUT", uri, stars.clone()).await;
    assert_eq!(writes.load(Ordering::SeqCst), 2);

    // Turned off, the device can't take it: refused, the choice unchanged.
    app.send("PUT", uri, json!({ "look": "keep" })).await;
    let (code, _) = app.send("PATCH", "/api/devices/test:keeper", json!({ "enabled": false })).await;
    assert_eq!(code, OK);
    let (code, v) = app.send("PUT", uri, stars).await;
    assert_eq!(code, StatusCode::BAD_GATEWAY, "{v}");
    assert!(v["error"].as_str().unwrap().contains("turn it on"), "{v}");
    assert_eq!(lock(&app.state.config).device("test:keeper").sleep, SleepLook::Keep);
    assert_eq!(writes.load(Ordering::SeqCst), 2);
}
