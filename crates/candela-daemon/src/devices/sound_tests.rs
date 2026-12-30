//! USB headsets through the system's sound devices (`devices/sound.rs`), against a
//! stand-in sound system (`candela_audio::controls::testing`): never this PC's.

use super::sound::{self, Sound};
use super::testing::{FAST, FakeUsb};
use super::*;
use candela_audio::controls::testing::{Fake, sidetone_headset};
use candela_audio::controls::{Function, Link, Reading};
use serde_json::json;
use std::path::PathBuf;

const PLACE: &str = "usb:1209:0002:3-1";
const ID: &str = "usb_audio:1209:0002:sn-HS0001";

fn wait_until(what: &str, mut ok: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !ok() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The made-up headset of the fake USB devices on Linux: its serial number's key,
/// on port 3-`port`, its controls' ids starting with `prefix`.
fn headset(serial: &str, port: u8, prefix: &str) -> Function {
    let dir = format!("3-{port}");
    let mut f = sidetone_headset(Link::Usb(PathBuf::from(format!("/sys/bus/usb/devices/{dir}"))));
    f.key = format!("sn-{serial}");
    f.serial = Some(serial.into());
    f.place = format!("usb:1209:0002:{dir}");
    for c in &mut f.controls {
        c.id = format!("{prefix}{}", c.id);
    }
    f
}

/// A manager whose sound system is `fake`, answering within `wait`, and whose USB
/// devices are `usb`'s (none when `None`).
fn manager(fake: &Fake, usb: Option<&FakeUsb>, wait: Duration) -> DeviceManager {
    let base = match usb {
        Some(usb) => usb.manager(FAST),
        None => DeviceManager {
            usb: false,
            smbus_detect: Arc::new(|_| candela_smbus::Detected::default()),
            ..DeviceManager::with_timing(FAST)
        },
    };
    let fake = fake.clone();
    DeviceManager { sound: Arc::new(Sound::new(Arc::new(move || Some(fake.boxed())), wait)), ..base }
}

/// Settings with experimental drivers on and the module "USB headsets" installed.
fn settings() -> (Config, Overrides) {
    let cfg = Config {
        experimental_drivers: true,
        modules: Some(vec![sound::DRIVER.into()]),
        ..Default::default()
    };
    (cfg, Overrides::default())
}

/// Its worker runs and its device has started.
fn running(m: &DeviceManager, id: &str) -> bool {
    m.snapshot().iter().any(|d| d.info.id == id && d.status.state == WorkerState::Running)
}

fn option(m: &DeviceManager, id: &str, key: &str) -> Option<Value> {
    let d = m.snapshot().into_iter().find(|d| d.info.id == id)?;
    d.options.into_iter().find(|o| o.key == key).map(|o| o.value)
}

#[test]
fn a_usb_headset_is_a_device_with_its_module_and_experimental_drivers_only() {
    let fake = Fake::new(vec![headset("HS0001", 1, "")]);
    let m = manager(&fake, None, sound::WAIT);
    let (mut cfg, ov) = settings();
    let lists = || fake.state().lists;
    cfg.modules = Some(Vec::new());
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    assert!(m.snapshot().is_empty());
    assert_eq!(lists(), 0, "without its module the sound system isn't asked");
    let (mut cfg, ov) = settings();
    cfg.experimental_drivers = false;
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    assert!(m.snapshot().is_empty());
    assert_eq!(lists(), 0, "nor with experimental drivers off");
    cfg.experimental_drivers = true;
    m.scan(&cfg, &ov, &[], &ScanKind::Auto { new: BTreeSet::new() });
    assert_eq!(lists(), 0, "nor in an automatic scan for something else");

    assert!(m.scan(&cfg, &ov, &[], &ScanKind::User).changed);
    assert_eq!(lists(), 1);
    wait_until("it runs", || running(&m, ID));
    let d = m.snapshot().into_iter().find(|d| d.info.id == ID).unwrap();
    assert_eq!(d.info.kind, candela_core::DeviceKind::Headset);
    assert_eq!(d.info.location, PLACE);
    assert_eq!(d.info.serial.as_deref(), Some("HS0001"));
    assert!(d.zones.is_empty());
    let keys: Vec<&str> = d.options.iter().map(|o| o.key.as_str()).collect();
    assert!(keys.contains(&"uac_sidetone") && keys.contains(&"uac_mic_agc"), "{keys:?}");
    assert!(format!("{:?}", m.rescue_place(ID)).contains(PLACE), "{:?}", m.rescue_place(ID));
    // Found, opened, looked for again, read again: nothing written.
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    m.refresh(ID).unwrap();
    assert_eq!(m.len(), 1, "one device, looked for again");
    assert!(fake.writes().is_empty(), "{:?}", fake.writes());

    // Its module removed: stopped and dropped, writing nothing.
    cfg.modules = Some(Vec::new());
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    assert!(m.snapshot().is_empty());
    // Experimental drivers off: the same.
    let (mut cfg, ov) = settings();
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    wait_until("it runs again", || running(&m, ID));
    cfg.experimental_drivers = false;
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    assert!(m.snapshot().is_empty());
    assert!(fake.writes().is_empty());
    m.stop_all();
}

#[test]
fn what_the_user_set_goes_to_the_headset_and_nothing_else() {
    let fake = Fake::new(vec![headset("HS0001", 1, "")]);
    let m = manager(&fake, None, sound::WAIT);
    let (mut cfg, ov) = settings();
    // Saved: a sidetone level, and automatic gain on, which it has already.
    let saved = &mut cfg.devices.entry(ID.into()).or_default().options;
    saved.insert("uac_sidetone_level".into(), json!(-3.0));
    saved.insert("uac_mic_agc".into(), json!(true));
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    wait_until("it runs", || running(&m, ID));
    assert_eq!(fake.writes(), vec![("sidetone-vol".to_string(), Reading::Level(-3.0))]);
    assert_eq!(option(&m, ID, "uac_sidetone_level"), Some(json!(-3.0)));
    // The user turns the sidetone on: its mute goes off.
    m.set_option(ID, "uac_sidetone", Some(json!(true)), false).unwrap();
    assert_eq!(fake.writes()[1], ("sidetone-mute".to_string(), Reading::On(false)));
    // Read again: nothing more is written.
    m.refresh(ID).unwrap();
    assert_eq!(fake.writes().len(), 2);
    m.stop_all();
    assert_eq!(fake.writes().len(), 2, "closing it writes nothing");
}

#[test]
fn an_unplugged_headset_gets_back_what_the_user_set_only_if_it_has_something_else() {
    let fake = Fake::new(vec![headset("HS0001", 1, "")]);
    let m = manager(&fake, None, sound::WAIT);
    let (mut cfg, ov) = settings();
    cfg.devices.entry(ID.into()).or_default().options.insert("uac_sidetone_level".into(), json!(-3.0));
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    wait_until("it runs", || running(&m, ID));
    assert_eq!(fake.writes().len(), 1);
    // Unplugged: the presence check misses its place twice and its device ends.
    let unplug = || {
        fake.state().functions.clear();
        for _ in 0..2 {
            m.mark_vanished(&HashSet::new());
        }
        wait_until("it ended", || !m.lock().iter().any(|d| d.info.id == ID && d.running()));
    };
    unplug();
    assert!(m.snapshot().iter().any(|d| d.info.id == ID), "it stays listed while it is away");
    // Plugged in again with its own first values: the presence check sees it, and an
    // automatic scan opens it and sets the level again.
    let plug = |f: Function| {
        fake.state().functions = vec![f];
        m.sound.saw(HashSet::from([PLACE.to_string()]));
        m.scan(&cfg, &ov, &[], &ScanKind::Auto { new: BTreeSet::from([PLACE.to_string()]) });
        wait_until("it runs again", || running(&m, ID));
        // The presence check's next look sees it there.
        m.mark_vanished(&HashSet::from([PLACE.to_string()]));
    };
    plug(headset("HS0001", 1, ""));
    assert_eq!(fake.writes().len(), 2);
    assert_eq!(fake.writes()[1], ("sidetone-vol".to_string(), Reading::Level(-3.0)));
    // Back with the level it had: nothing is written.
    unplug();
    let mut kept = headset("HS0001", 1, "");
    kept.controls.iter_mut().filter(|c| c.id == "sidetone-vol").for_each(|c| c.value = Some(Reading::Level(-3.0)));
    plug(kept);
    assert_eq!(fake.writes().len(), 2, "{:?}", fake.writes());
    // On another port it is the same headset, by its serial number.
    unplug();
    let moved = headset("HS0001", 4, "");
    let place = moved.place.clone();
    fake.state().functions = vec![moved];
    m.sound.saw(HashSet::from([place.clone()]));
    m.scan(&cfg, &ov, &[], &ScanKind::Auto { new: BTreeSet::from([place.clone()]) });
    wait_until("it runs on the other port", || running(&m, ID));
    assert_eq!(m.snapshot().into_iter().find(|d| d.info.id == ID).unwrap().info.location, place);
    assert_eq!(fake.writes().len(), 3, "its first level again, set to the user's");
    m.stop_all();
}

#[test]
fn two_headsets_of_one_model_are_two_devices() {
    let fake = Fake::new(vec![headset("HS0001", 1, ""), headset("HS0002", 2, "b-")]);
    let m = manager(&fake, None, sound::WAIT);
    let (cfg, ov) = settings();
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    const OTHER: &str = "usb_audio:1209:0002:sn-HS0002";
    wait_until("both run", || running(&m, ID) && running(&m, OTHER));
    m.set_option(OTHER, "uac_sidetone_level", Some(json!(-6.0)), false).unwrap();
    assert_eq!(fake.writes(), vec![("b-sidetone-vol".to_string(), Reading::Level(-6.0))]);
    assert_eq!(option(&m, ID, "uac_sidetone_level"), Some(json!(-12.0)), "the other one keeps its own");
    m.stop_all();
}

/// A sound driver that hangs holds up neither the scan nor the other devices: the
/// scan says so and goes on, and the next one doesn't ask again while it hangs.
#[test]
fn a_sound_system_that_hangs_holds_up_nothing() {
    let fake = Fake::new(vec![headset("HS0001", 1, "")]);
    let usb = FakeUsb::new(&[("hid-cooler", "test:cooler", "roccat")]);
    let m = manager(&fake, Some(&usb), Duration::from_millis(300));
    let (cfg, ov) = settings();
    fake.hang();
    let at = Instant::now();
    let scanned = m.scan(&cfg, &ov, &[], &ScanKind::User);
    assert!(at.elapsed() < Duration::from_secs(2), "{:?}", at.elapsed());
    assert!(scanned.notes.iter().any(|n| n.contains("USB headsets: the sound system didn't answer")), "{:?}", scanned.notes);
    wait_until("the other device runs", || running(&m, "test:cooler"));
    let scanned = m.scan(&cfg, &ov, &[], &ScanKind::User);
    assert!(scanned.notes.iter().any(|n| n.contains("still hasn't answered")), "{:?}", scanned.notes);
    // It answers again: the next scan finds the headset.
    fake.answer();
    wait_until("the look ended", || {
        m.scan(&cfg, &ov, &[], &ScanKind::User);
        running(&m, ID)
    });
    m.stop_all();
}

/// A headset a driver knows: no second device, and the controls its driver has no
/// setting for join its own; while its maker's program runs they are locked as its
/// own settings are.
#[test]
fn a_brand_headset_gets_the_controls_its_driver_lacks() {
    let driver = candela_drivers::hyperx_headset::DRIVER;
    let entry = candela_drivers::descriptor(driver).unwrap().devices[0];
    let usb = FakeUsb::new(&[("hid-headset", "hyperx_headset:test", driver)]);
    usb.change("hid-headset", |d| d.headset = true);
    let mut f = headset("HS0001", 1, "");
    f.ids = Some((entry.vid, entry.pid.unwrap()));
    let fake = Fake::new(vec![f.clone()]);
    fake.state().hid.insert("hid-headset".into(), f.link.clone());
    let m = manager(&fake, Some(&usb), sound::WAIT);
    let (mut cfg, ov) = settings();
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    wait_until("it runs", || running(&m, "hyperx_headset:test"));
    assert_eq!(m.len(), 1, "no second device for its sound");
    let d = &m.snapshot()[0];
    let keys: Vec<&str> = d.options.iter().map(|o| o.key.as_str()).collect();
    assert!(keys.contains(&"sidetone") && keys.contains(&"auto_off"), "its own stay: {keys:?}");
    assert!(keys.contains(&"uac_mic_agc"), "{keys:?}");
    assert!(!keys.contains(&"uac_sidetone") && !keys.contains(&"uac_sidetone_level"), "its own sidetone covers them: {keys:?}");
    // Its maker's program runs: they are its, as the driver's own are.
    m.set_managed_by(Arc::new(|vendor: &str| (vendor == "Maker").then_some("Maker App")));
    let e = m.set_option("hyperx_headset:test", "uac_mic_agc", Some(json!(false)), false).unwrap_err();
    assert!(e.contains("Maker App keeps"), "{e}");
    m.set_managed_by(Arc::new(|_: &str| None));
    m.set_option("hyperx_headset:test", "uac_mic_agc", Some(json!(false)), false).unwrap();
    assert_eq!(fake.writes(), vec![("mic-agc".to_string(), Reading::On(false))]);
    m.stop_all();
    // Without the module: the driver's own options only, and the sound system isn't asked.
    let lists = fake.state().lists;
    cfg.modules = Some(vec![driver.into()]);
    let m = manager(&fake, Some(&usb), sound::WAIT);
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    wait_until("it runs", || running(&m, "hyperx_headset:test"));
    assert!(!m.snapshot()[0].options.iter().any(|o| o.key.starts_with("uac_")));
    assert_eq!(fake.state().lists, lists);
    m.stop_all();
}

#[test]
fn the_found_note_names_headsets_no_driver_knows() {
    let mut known = headset("HS0002", 2, "b-");
    let entry = candela_drivers::descriptor(candela_drivers::hyperx_headset::DRIVER).unwrap().devices[0];
    known.ids = Some((entry.vid, entry.pid.unwrap()));
    let mut webcam = headset("CAM1", 3, "c-");
    webcam.headset = false;
    let functions = [headset("HS0001", 1, ""), headset("HS0003", 4, "d-"), known, webcam];
    let found = sound::found_hw(&functions, &[], &[]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!((found[0].module, found[0].count, found[0].vid.as_str()), (sound::DRIVER, 2, "1209"));
}
