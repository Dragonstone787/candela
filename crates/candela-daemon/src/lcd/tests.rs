//! The manager with real worker threads, and the settings logic.

use super::testing::{Call, FakeLcd, env, wait_until};
use super::*;
use crate::config::{Config, LcdModeName, Overrides};
use candela_core::{DeviceError, DeviceResult};
use candela_drivers::hid_util::HidIo;
use candela_lcd::LcdShape;
use candela_lcd::clock::SystemClock;
use candela_lcd::drivers::msi_coreliquid_lcd::{self, NumbersScreen};
use serde_json::json;
use std::sync::atomic::AtomicU32;

fn state_of(m: &LcdManager, id: &str) -> LcdState {
    m.get(id).map(|s| s.status.state).unwrap_or(LcdState::Stopped)
}

#[test]
fn a_slow_start_never_blocks_the_manager() {
    let m = LcdManager::default();
    let env = env();
    let dev = FakeLcd::aio("slow");
    let h = dev.handle.clone();
    h.hold_start();
    m.adopt_for_test(Box::new(dev), &LcdSettings::default(), &env);
    let id = "slow";
    wait_until("starting", || state_of(&m, id) == LcdState::Starting);

    // While `start` blocks, everything answers at once.
    let t = Instant::now();
    assert_eq!(m.snapshot().len(), 1);
    let change = m.set_option(id, "on_stop", Some(json!("Screen off"))).unwrap();
    assert_eq!(change.value, json!("Screen off"), "checked against the description and saved");
    assert!(m.set_option(id, "on_stop", Some(json!("Explode"))).is_err());
    assert!(m.set_option(id, "speed", Some(json!(1))).is_err());
    let flash = m.flash_erase(id, 0, FlashWriteConsent::from_user_action());
    assert!(matches!(flash, Err(FlashError::NotReady(e)) if e.contains("starting")));
    let mut settings = LcdSettings::default();
    settings.options.insert("on_stop".into(), json!("Screen off"));
    settings.brightness = Some(35);
    m.update_settings(id, &settings);
    assert!(t.elapsed() < Duration::from_millis(500), "nothing waited for start");
    assert_eq!(h.calls(), vec![], "start is still running");

    // Once started, the values saved meanwhile reach the device.
    h.release();
    wait_until("running", || state_of(&m, id) == LcdState::Running);
    wait_until("the option and brightness", || {
        let c = h.calls();
        c.contains(&Call::Option("on_stop".into(), json!("Screen off"))) && c.contains(&Call::Brightness(35))
    });
    wait_until("a frame", || h.frames() > 0);
    assert!(m.get(id).unwrap().preview.is_some());
    m.stop_all(Duration::from_secs(2));
    assert_eq!(h.calls().last(), Some(&Call::Stop));
}

/// A panic in the worker (drawing, the driver) restarts the screen after a pause;
/// after three in a row the worker gives up with an error.
#[test]
fn a_screen_whose_worker_panics_is_started_again_then_given_up() {
    let m = LcdManager::default();
    let env = env();
    let dev = FakeLcd::aio("crashy");
    let h = dev.handle.clone();
    h.panics.store(1, std::sync::atomic::Ordering::SeqCst);
    m.adopt_for_test(Box::new(dev), &LcdSettings::default(), &env);
    let id = "crashy";
    let starts = || h.calls().iter().filter(|c| **c == Call::Start).count();
    wait_until("started again", || {
        starts() == 2 && state_of(&m, id) == LcdState::Running
    });
    wait_until("a frame", || h.frames() > 0);
    assert!(
        h.calls().contains(&Call::Stop),
        "stopped before starting again"
    );
    // Keeps crashing: given up.
    h.panics
        .store(u32::MAX, std::sync::atomic::Ordering::SeqCst);
    // Pauses of 2 s, then giving up: longer than `wait_until` waits.
    let deadline = Instant::now() + Duration::from_secs(30);
    while !m.get(id).is_some_and(|s| {
        s.status.state == LcdState::Error
            && s.status
                .error
                .as_deref()
                .is_some_and(|e| e.contains("repeated crashes"))
    }) {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for the worker to give up"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    m.stop_all(Duration::from_secs(2));
}

#[test]
fn a_stop_during_start_waits_for_start_and_can_be_cancelled() {
    let m = LcdManager::default();
    let env = env();
    let dev = FakeLcd::aio("s");
    let h = dev.handle.clone();
    h.hold_start();
    m.adopt_for_test(Box::new(dev), &LcdSettings::default(), &env);
    wait_until("starting", || state_of(&m, "s") == LcdState::Starting);
    m.stop("s");
    assert_eq!(state_of(&m, "s"), LcdState::Stopping);
    assert!(m.resume("s"), "the worker hadn't acted on the stop yet");
    assert_eq!(state_of(&m, "s"), LcdState::Starting);
    m.stop("s");
    let t = Instant::now();
    assert!(!m.wait_stopped("s", Duration::from_millis(50)), "start still holds the worker");
    assert!(t.elapsed() < Duration::from_millis(500));
    h.release();
    assert!(m.wait_stopped("s", Duration::from_secs(3)));
    // Started, then handed straight back: no frames in between.
    assert_eq!(h.calls(), vec![Call::Start, Call::Stop]);
    assert_eq!(state_of(&m, "s"), LcdState::Stopped);
    assert!(!m.resume("s"), "nothing left to resume: a rescan opens it again");
}

#[test]
fn options_of_a_running_screen_are_applied_on_its_thread() {
    let m = LcdManager::default();
    let env = env();
    let dev = FakeLcd::aio("r");
    let h = dev.handle.clone();
    m.adopt_for_test(Box::new(dev), &LcdSettings::default(), &env);
    wait_until("running", || state_of(&m, "r") == LcdState::Running);
    let change = m.set_option("r", "shape", Some(json!("Round"))).unwrap();
    assert_eq!(change.value, json!("Round"));
    assert_eq!(m.get("r").unwrap().info.shape, LcdShape::Round);
    assert!(h.calls().contains(&Call::Option("shape".into(), json!("Round"))));
    assert!(m.set_option("r", "shape", Some(json!(3))).is_err(), "the driver's verdict");
    let reset = m.set_option("r", "shape", None).unwrap();
    assert_eq!(reset.value, json!("Square"));
    m.stop_all(Duration::from_secs(2));
}

#[test]
fn flash_operations_run_on_the_worker() {
    let m = LcdManager::default();
    let env = env();
    let dev = FakeLcd::panel("p");
    let h = dev.handle.clone();
    m.adopt_for_test(Box::new(dev), &LcdSettings::default(), &env);
    wait_until("running", || state_of(&m, "p") == LcdState::Running);
    m.flash_write("p", 3, Frame::solid(72, 128, [1, 2, 3]), FlashWriteConsent::from_user_action())
        .unwrap();
    assert!(h.calls().contains(&Call::FlashWrite(3)));
    assert_eq!(m.get("p").unwrap().status.mode, Some(LcdModeName::FlashImage));
    m.flash_erase("p", 3, FlashWriteConsent::from_user_action()).unwrap();
    assert!(h.calls().contains(&Call::FlashErase(3)));
    let none = m.flash_erase("nope", 0, FlashWriteConsent::from_user_action());
    assert!(matches!(none, Err(FlashError::NotReady(_))));
    m.stop_all(Duration::from_secs(2));
}

#[test]
fn readings_reach_the_signal_bus_and_the_catalog() {
    let m = LcdManager::default();
    let env = env();
    m.adopt_for_test(Box::new(FakeLcd::aio("a")), &LcdSettings::default(), &env);
    wait_until("a reading", || lock(&env.signals).get("aio.coolant_temp") == Some(30.5));
    let names: Vec<String> = m.reading_catalog().into_iter().map(|d| d.name).collect();
    assert_eq!(names, vec!["aio.coolant_temp", "aio.pump_rpm"]);
    m.stop_all(Duration::from_secs(2));
    assert_eq!(lock(&env.signals).get("aio.coolant_temp"), None, "taken back when the screen goes");
}

#[test]
fn rescans_keep_running_workers_and_follow_demo_mode() {
    let m = LcdManager::default();
    let env = env();
    let ov = Overrides {
        no_hid: true,
        ..Default::default()
    };
    let mut cfg = Config {
        demo: true,
        ..Default::default()
    };
    assert!(m.rescan(&cfg, &ov, &env).is_empty());
    let ids: Vec<String> = m.snapshot().into_iter().map(|s| s.id).collect();
    assert_eq!(ids, vec![AIO_ID, PANEL_ID]);
    wait_until("both running", || m.snapshot().iter().all(|s| s.status.state == LcdState::Running));
    let first = Arc::clone(&m.lock()[0].shared);

    // A rescan (say, after a lighting change) leaves running screens alone.
    m.rescan(&cfg, &ov, &env);
    assert!(Arc::ptr_eq(&first, &m.lock()[0].shared), "not restarted");
    assert_eq!(m.len(), 2);

    // A screen turned off is listed without a worker, and left alone: later
    // rescans keep its entry rather than opening the screen again.
    cfg.lcds.insert(AIO_ID.into(), LcdSettings { enabled: false, ..Default::default() });
    m.rescan(&cfg, &ov, &env);
    assert!(m.wait_stopped(AIO_ID, Duration::from_secs(2)));
    m.rescan(&cfg, &ov, &env);
    assert_eq!(state_of(&m, AIO_ID), LcdState::Stopped);
    let off = Arc::clone(&m.lock()[0].shared);
    m.rescan(&cfg, &ov, &env);
    assert!(Arc::ptr_eq(&off, &m.lock()[0].shared), "not opened again");
    assert_eq!(m.len(), 2);
    // Turned on again: opened and started by the next rescan.
    cfg.lcds.remove(AIO_ID);
    m.rescan(&cfg, &ov, &env);
    wait_until("running again", || state_of(&m, AIO_ID) == LcdState::Running);
    let ids: Vec<String> = m.snapshot().into_iter().map(|s| s.id).collect();
    assert_eq!(ids, vec![AIO_ID, PANEL_ID], "in a stable order");

    // Demo mode off and straight on again: the screens are back at once.
    cfg.demo = false;
    m.rescan(&cfg, &ov, &env);
    cfg.demo = true;
    m.rescan(&cfg, &ov, &env);
    assert_eq!(m.len(), 2, "back in the same rescan");

    // Demo mode off: the virtual screens disappear.
    cfg.demo = false;
    m.rescan(&cfg, &ov, &env);
    assert_eq!(m.len(), 0, "hidden at once");
    wait_until("retired workers end", || m.lock().iter().all(|x| !x.alive()));
    m.rescan(&cfg, &ov, &env);
    assert!(m.lock().is_empty());
}

#[test]
fn modes_and_defaults_follow_the_capabilities() {
    let aio = FakeLcd::aio("a");
    let usb = FakeLcd::usb("u");
    let panel = FakeLcd::panel("p");
    use LcdModeName::*;
    assert_eq!(available_modes(&aio.capabilities()), vec![Dashboard, Device, Off]);
    assert_eq!(available_modes(&usb.capabilities()), vec![Dashboard, Idle, Off]);
    assert_eq!(
        available_modes(&panel.capabilities()),
        vec![HardwareMonitor, Wallpaper, FlashImage, Animation, Off]
    );
    assert_eq!(default_mode(aio.info(), &aio.capabilities()), Dashboard);
    assert_eq!(default_mode(usb.info(), &usb.capabilities()), Idle, "HydroShift II: only once assigned");
    assert_eq!(default_mode(panel.info(), &panel.capabilities()), HardwareMonitor);

    let e = effective(&LcdSettings::default(), panel.info(), &panel.capabilities());
    assert_eq!((e.hw_layout.as_deref(), e.hw_theme), (Some("triple"), Some(1)));
    assert_eq!(e.slots, default_slots());
    assert!(e.layout.is_none() && e.fps.is_none());
    let mut s = LcdSettings::default();
    s.hw_monitor.layout = Some("multi".into());
    let e = effective(&s, panel.info(), &panel.capabilities());
    assert_eq!(e.hw_theme, Some(3), "multi only has theme 3");
    // A layout with defaults of its own starts with them; saved slots still win.
    s.hw_monitor.layout = Some("single".into());
    let e = effective(&s, panel.info(), &panel.capabilities());
    let cpu = SlotTemplate { label: "CPU".into(), value: "{cpu.temp:0} °C".into() };
    assert_eq!(e.slots, vec![cpu]);
    s.hw_monitor.slots = Some(vec![SlotTemplate { label: "GPU".into(), value: "{gpu.temp:0} °C".into() }]);
    assert_eq!(effective(&s, panel.info(), &panel.capabilities()).slots, s.hw_monitor.slots.clone().unwrap());
    s.hw_monitor = Default::default();
    // A saved mode the screen can't show falls back to its default.
    s.mode = Some(Dashboard);
    assert_eq!(effective(&s, panel.info(), &panel.capabilities()).mode, HardwareMonitor);

    let round = FakeLcd::aio("r").round();
    let e = effective(&LcdSettings::default(), round.info(), &round.capabilities());
    assert_eq!(e.preset.as_deref(), Some("round_twin_rings"));
    assert_eq!(e.fps, Some(10.0));
    let s = LcdSettings { layout: Some(json!({ "elements": [ { "type": "hologram" } ] })), fps: Some(500.0), ..Default::default() };
    let e = effective(&s, round.info(), &round.capabilities());
    assert!(e.layout_error.unwrap().contains("element 0"), "a broken saved layout is reported");
    assert_eq!(e.preset.as_deref(), Some("round_twin_rings"), "and the default is shown instead");
    assert_eq!(e.fps, Some(24.0), "clamped to the screen's limit");
}

#[test]
fn patches_merge_reset_and_explain_mistakes() {
    let cur = LcdSettings {
        brightness: Some(40),
        ..Default::default()
    };
    let patch = |v: serde_json::Value| apply_patch(&cur, v.as_object().unwrap());
    let s = patch(json!({ "mode": "wallpaper", "wallpaper": 3, "fps": 12, "brightness": 150.4 })).unwrap();
    assert_eq!(s.mode, Some(LcdModeName::Wallpaper));
    assert_eq!((s.wallpaper, s.fps, s.brightness), (3, Some(12.0), Some(100)));
    let s = patch(json!({ "brightness": null, "mode": null })).unwrap();
    assert_eq!((s.brightness, s.mode), (None, None), "null restores the default");
    let s = patch(json!({ "zoom": 120, "text_size": 149.6 })).unwrap();
    assert_eq!((s.zoom, s.text_size), (Some(120), Some(150)));
    let aio = FakeLcd::aio("z");
    let e = effective(&s, aio.info(), &aio.capabilities());
    assert!((e.zoom - 1.2).abs() < 1e-6 && (e.text_scale - 1.5).abs() < 1e-6);
    let e = effective(&cur, aio.info(), &aio.capabilities());
    assert_eq!((e.zoom, e.text_scale), (1.0, 1.0), "unset: as designed");
    let s = patch(json!({ "hw_monitor": { "theme": 2, "slots": [ { "label": "A", "value": "{x}" } ] } })).unwrap();
    assert_eq!(s.hw_monitor.theme, Some(2));
    let s2 = apply_patch(&s, json!({ "hw_monitor": { "layout": "dual" } }).as_object().unwrap()).unwrap();
    assert_eq!((s2.hw_monitor.theme, s2.hw_monitor.layout.as_deref()), (Some(2), Some("dual")), "merged");
    assert_eq!(s2.hw_monitor.slots, s.hw_monitor.slots);
    for (bad, says) in [
        (json!({ "mode": "hologram" }), "mode"),
        (json!({ "fps": "fast" }), "fps"),
        (json!({ "fps": 0 }), "above 0"),
        (json!({ "wallpaper": -1 }), "wallpaper"),
        (json!({ "layout": 5 }), "layout"),
        (json!({ "hw_monitor": { "slots": "CPU" } }), "slots"),
        (json!({ "hw_monitor": { "colour": 1 } }), "hw_monitor.colour"),
        (json!({ "enabled": "yes" }), "enabled"),
        (json!({ "zoom": 300 }), "zoom must be 50 to 200"),
        (json!({ "text_size": 20 }), "text_size must be 50 to 250"),
        (json!({ "speed": 1 }), "unknown field speed"),
    ] {
        let e = patch(bad.clone()).unwrap_err();
        assert!(e.contains(says), "{bad}: {e}");
    }
    let many: Vec<serde_json::Value> = (0..9).map(|_| json!({ "label": "x", "value": "y" })).collect();
    assert!(patch(json!({ "hw_monitor": { "slots": many } })).is_err());
}

#[test]
fn layout_rules_are_tidied_checked_and_chosen_in_order() {
    let cur = LcdSettings::default();
    let patch = |v: serde_json::Value| apply_patch(&cur, v.as_object().unwrap());
    let s = patch(json!({ "rules": [
        { "programs": [" cs2.exe ", "CS2", ""], "layout": "square_big_number" },
        { "programs": ["aces.exe"], "layout": { "name": "War", "elements": [] } },
    ] }))
    .unwrap();
    assert_eq!(s.rules.len(), 2);
    assert_eq!(s.rules[0].programs, vec!["cs2.exe"], "trimmed, blanks and repeats dropped");
    for (bad, says) in [
        (json!({ "rules": "cs2" }), "rules must be a list"),
        (json!({ "rules": [ { "programs": ["cs2.exe"], "layout": "nope" } ] }), "rules[0].layout: unknown preset"),
        (json!({ "rules": [ { "programs": ["C:\\Games\\cs2.exe"], "layout": "square_clock" } ] }), "file name"),
        (json!({ "rules": [ { "programs": [], "layout": "square_clock", "when": "only" } ] }), "unknown field rules[0].when"),
    ] {
        let e = patch(bad.clone()).unwrap_err();
        assert!(e.contains(says), "{bad}: {e}");
    }
    let nine: Vec<serde_json::Value> = (0..9).map(|_| json!({ "programs": ["x"], "layout": "square_clock" })).collect();
    assert!(patch(json!({ "rules": nine })).unwrap_err().contains("at most 8"));
    assert!(patch(json!({ "rules": null })).unwrap().rules.is_empty());

    let aio = FakeLcd::aio("a");
    let e = effective(&s, aio.info(), &aio.capabilities());
    assert_eq!(e.rules.len(), 2);
    assert_eq!(e.programs(), vec!["cs2.exe", "aces.exe"]);
    let runs = |list: &'static [&'static str]| move |p: &str| list.iter().any(|x| crate::osd::same_program(x, p));
    assert_eq!(e.layout_for(&runs(&[]), 0), e.layout, "nothing runs: the screen's own");
    assert_eq!(e.layout_for(&runs(&["aces"]), 0).unwrap().name, "War");
    assert_eq!(e.layout_for(&runs(&["aces", "cs2"]), 0).unwrap().name, "Big number", "the first rule wins");
    // A screen without live pictures takes no rules.
    let panel = FakeLcd::panel("p");
    let mut with_rules = s.clone();
    assert!(check_settings(&mut with_rules, panel.info(), &panel.capabilities()).unwrap_err().contains("dashboards"));
    // Saved without rules, the settings read as before and write none.
    let saved = serde_json::to_value(&cur).unwrap();
    assert!(saved.get("rules").is_none() && saved.get("turn").is_none());
}

#[test]
fn layouts_in_turn_are_checked_and_follow_the_screens_own() {
    let cur = LcdSettings { layout: Some(json!("square_clock")), ..Default::default() };
    let patch = |v: serde_json::Value| apply_patch(&cur, v.as_object().unwrap());
    let picture = json!({ "name": "Holiday", "elements": [], "groups": [ { "name": "g", "when": "only", "programs": ["cs2.exe"] } ] });
    let s = patch(json!({ "turn": { "every_s": 20, "layouts": ["square_big_number", picture] }, "rules": [ { "programs": ["aces.exe"], "layout": "square_tiles" } ] })).unwrap();
    for (bad, says) in [
        (json!({ "turn": [] }), "turn must be"),
        (json!({ "turn": { "every_s": 20 } }), "turn.layouts must be a list"),
        (json!({ "turn": { "every_s": 4, "layouts": ["square_clock"] } }), "turn.every_s must be 5 to 3600"),
        (json!({ "turn": { "every_s": 20.5, "layouts": ["square_clock"] } }), "turn.every_s must be"),
        (json!({ "turn": { "every_s": 70000, "layouts": ["square_clock"] } }), "turn.every_s must be"),
        (json!({ "turn": { "every_s": 20, "layouts": ["square_clock", "nope"] } }), "turn.layouts[1]: unknown preset"),
        (json!({ "turn": { "every_s": 20, "layouts": vec!["square_clock"; 9] } }), "at most 8"),
        (json!({ "turn": { "every_s": 20, "layouts": [], "order": "random" } }), "unknown field turn.order"),
    ] {
        let e = patch(bad.clone()).unwrap_err();
        assert!(e.contains(says), "{bad}: {e}");
    }
    assert_eq!(patch(json!({ "turn": { "every_s": 20, "layouts": [] } })).unwrap().turn, None, "none left: no turns");
    assert_eq!(apply_patch(&s, json!({ "turn": null }).as_object().unwrap()).unwrap().turn, None);

    let aio = FakeLcd::aio("a");
    let e = effective(&s, aio.info(), &aio.capabilities());
    assert_eq!(e.turn_every, std::time::Duration::from_secs(20));
    assert_eq!(e.programs(), vec!["aces.exe", "cs2.exe"], "the groups of a layout in turn count too");
    let name = |running: &'static [&'static str], turn| e.layout_for(&move |p: &str| running.iter().any(|x| crate::osd::same_program(x, p)), turn).unwrap().name;
    assert_eq!([name(&[], 0), name(&[], 1), name(&[], 2)], ["Clock", "Big number", "Holiday"]);
    assert_eq!(name(&[], 3), "Clock", "one that is gone: the screen's own");
    assert_eq!(name(&["aces"], 1), "Four tiles", "a game's layout comes first");
    // A hand-made file: what can't be used is left out, the time kept in range.
    let odd = LcdSettings { turn: Some(crate::config::LayoutTurn { every_s: 0, layouts: vec![json!("nope"), json!(3), json!("square_tiles")] }), ..cur.clone() };
    let e = effective(&odd, aio.info(), &aio.capabilities());
    assert_eq!((e.turn.len(), e.turn_every.as_secs()), (1, 5));
    // A screen without live pictures takes none.
    let panel = FakeLcd::panel("p");
    let mut with_turn = LcdSettings { turn: s.turn.clone(), ..Default::default() };
    assert!(check_settings(&mut with_turn, panel.info(), &panel.capabilities()).unwrap_err().contains("dashboards"));
}

#[test]
fn settings_are_checked_against_the_screen() {
    let aio = FakeLcd::aio("a");
    let panel = FakeLcd::panel("p");
    let check = |s: LcdSettings, d: &FakeLcd| {
        let mut s = s;
        check_settings(&mut s, d.info(), &d.capabilities()).map(|()| s)
    };
    let ok = check(LcdSettings { fps: Some(100.0), layout: Some(json!("round_power")), ..Default::default() }, &aio).unwrap();
    assert_eq!(ok.fps, Some(24.0));
    let errors = [
        (LcdSettings { mode: Some(LcdModeName::Wallpaper), ..Default::default() }, &aio, "can't show wallpaper"),
        (LcdSettings { layout: Some(json!("nope")), ..Default::default() }, &aio, "unknown preset"),
        (LcdSettings { layout: Some(json!({ "elements": [ { "type": "ring" } ] })), ..Default::default() }, &aio, "element 0"),
        (LcdSettings { layout: Some(json!("round_power")), ..Default::default() }, &panel, "dashboards"),
        (LcdSettings { zoom: Some(120), ..Default::default() }, &panel, "zoom"),
        (LcdSettings { wallpaper: 6, ..Default::default() }, &panel, "0 to 5"),
        (LcdSettings { flash_slot: 1, ..Default::default() }, &aio, "no flash slots"),
        (LcdSettings { hw_monitor: crate::config::HwMonitorSettings { theme: Some(9), ..Default::default() }, ..Default::default() }, &panel, "theme"),
        (LcdSettings { hw_monitor: crate::config::HwMonitorSettings { layout: Some("multi".into()), theme: Some(1), slots: None }, ..Default::default() }, &panel, "theme must be one of 3"),
        (LcdSettings { hw_monitor: crate::config::HwMonitorSettings { theme: Some(1), ..Default::default() }, ..Default::default() }, &aio, "no built-in hardware monitor"),
    ];
    for (s, d, says) in errors {
        let e = check(s, d).unwrap_err();
        assert!(e.contains(says), "{e}");
    }
    let invalid = json!({ "elements": [ { "type": "ring", "value": "x", "center": [0.5, 0.5], "radius": 0, "thickness": 0.1 } ] });
    assert!(resolve_layout(&invalid).unwrap_err().contains("element 0"));
}

#[test]
fn previews_are_encoded_once_per_picture() {
    let p = PreviewStore::default();
    assert!(p.seq().is_none() && p.jpeg(true).is_none());
    p.set(Some(Frame::solid(16, 16, [200, 0, 0])));
    let (seq, a) = p.jpeg(true).unwrap();
    assert!(p.jpeg(false).is_some(), "for other computers too");
    let (seq2, b) = p.jpeg(true).unwrap();
    assert_eq!(seq, seq2);
    assert!(Arc::ptr_eq(&a, &b), "cached");
    assert_eq!(&a[..2], &[0xFF, 0xD8]);
    p.set(None);
    assert!(p.seq().is_none());
}

#[test]
fn a_window_watched_again_holds_back_its_old_picture_until_the_worker_looks() {
    let p = PreviewStore::for_viewers();
    p.set(Some(Frame::solid(16, 16, [200, 0, 0])));
    let t0 = Instant::now();
    assert!(!p.watch(t0) && !p.stale(), "watched all along: current");
    let later = t0 + WATCH_GRACE * 2;
    assert!(p.watch(later), "back after nobody watched");
    assert!(p.stale(), "the picture from before");
    p.confirm();
    assert!(!p.stale(), "the worker found it unchanged");
    assert!(p.watch(later + WATCH_GRACE * 2) && p.stale());
    p.set(Some(Frame::solid(16, 16, [0, 200, 0])));
    assert!(!p.stale(), "a new picture is current");
    // Screens drawn whether watched or not never hold one back.
    let always = PreviewStore::default();
    always.set(Some(Frame::solid(16, 16, [0, 0, 0])));
    assert!(!always.watch(later) && !always.stale());
}

/// Opens screen `id` as a rescan would, failing at its first picture (unplugged
/// right after its start), and waits for its worker to end.
fn open_failing(m: &LcdManager, id: &str, env: &LcdEnv) {
    m.lock().retain(|x| x.id != id);
    let dev = FakeLcd::aio(id);
    dev.handle.unplugged.store(true, Ordering::SeqCst);
    m.adopt_for_test(Box::new(dev), &LcdSettings::default(), env);
    wait_until("ended", || state_of(m, id) == LcdState::Error && !m.alive(id));
}

/// Not ready when the PC starts, or another program's for a while: tried again as lights
/// are, less and less often.
#[test]
fn a_screen_that_could_not_be_opened_is_tried_again_less_and_less_often() {
    let (s, t0) = (Duration::from_secs(1), Instant::now());
    let mut unopened = HashMap::new();
    let failed = |places: &[&str]| places.iter().map(|p| p.to_string()).collect::<Vec<_>>();
    let one = failed(&["usb 1-2"]);
    unopened_now(&mut unopened, &one, true, t0);
    let mut tried = Vec::new();
    let mut on = |unopened: &mut HashMap<String, Retry>, from: u32, to: u32| {
        tried.clear();
        for n in from..to {
            if unopened_due(unopened, t0 + s * n) {
                tried.push(n);
                unopened_now(unopened, &one, false, t0 + s * n);
            }
        }
        tried.clone()
    };
    assert_eq!(on(&mut unopened, 0, 20), [10]);
    // A search for something else in between isn't one of them.
    unopened_now(&mut unopened, &one, false, t0 + s * 20);
    // Each pause three times the one before, up to an hour, for good.
    assert_eq!(on(&mut unopened, 20, 11_000), [40, 130, 400, 1210, 3640, 7240, 10_840]);
    // Another screen has pauses of its own; one that opens is forgotten.
    unopened_now(&mut unopened, &failed(&["usb 1-2", "usb 1-3"]), false, t0 + s * 11_000);
    assert!(unopened_due(&unopened, t0 + s * 11_010));
    unopened_now(&mut unopened, &one, false, t0 + s * 11_010);
    assert!(!unopened.contains_key("usb 1-3"));
    // The user looks for devices: it starts afresh.
    unopened_now(&mut unopened, &one, true, t0 + s * 11_020);
    assert!(!unopened_due(&unopened, t0 + s * 11_029) && unopened_due(&unopened, t0 + s * 11_030));

    let m = LcdManager::default();
    unopened_now(&mut lock(&m.unopened), &one, true, t0);
    assert!(!m.reopen_due(t0 + s * 9) && m.reopen_due(t0 + s * 10));
}

#[test]
fn a_screen_that_fails_each_time_it_is_opened_waits_longer_then_is_given_up() {
    let m = LcdManager::default();
    let env = env();
    let id = "unplugged";
    let dev = FakeLcd::aio(id);
    let h = dev.handle.clone();
    m.adopt_for_test(Box::new(dev), &LcdSettings::default(), &env);
    wait_until("a frame", || h.frames() > 0);
    assert!(!m.reopen_due(Instant::now()), "a running screen isn't");
    h.unplugged.store(true, Ordering::SeqCst);
    // A new picture (the zoom changed) is the next I/O, and finds it gone.
    m.update_settings(
        id,
        &LcdSettings {
            zoom: Some(120),
            ..Default::default()
        },
    );
    wait_until("ended", || state_of(&m, id) == LcdState::Error && !m.alive(id));
    // The first time: at once (until a rescan opens it or finds it gone).
    let t0 = Instant::now();
    assert!(m.reopen_due(t0));
    assert!(m.reopen_due(t0));
    // Opened again, it fails again right away: 30 s, then 60 s.
    open_failing(&m, id, &env);
    let t1 = Instant::now();
    assert!(!m.reopen_due(t1));
    assert!(!m.reopen_due(t1 + Duration::from_secs(29)));
    assert!(m.reopen_due(t1 + Duration::from_secs(30)));
    open_failing(&m, id, &env);
    let t2 = Instant::now();
    assert!(!m.reopen_due(t2));
    assert!(!m.reopen_due(t2 + Duration::from_secs(59)));
    assert!(m.reopen_due(t2 + Duration::from_secs(60)));
    assert!(!m.get(id).unwrap().status.gave_up);
    // The fourth in a row: given up, with a note.
    open_failing(&m, id, &env);
    assert!(!m.reopen_due(Instant::now() + Duration::from_secs(3600)));
    let st = m.get(id).unwrap().status;
    assert!(st.gave_up);
    let error = st.error.unwrap_or_default();
    assert!(error.contains("4 times in a row") && error.contains("disconnected"), "{error}");
    m.stop_all(Duration::from_secs(1));
}

#[test]
fn a_screen_given_up_has_one_more_try_each_time_it_comes_back_or_the_pc_wakes() {
    let m = LcdManager::default();
    let env = env();
    let id = "loose";
    let at_its_place = || m.lock().iter_mut().for_each(|x| x.location = "usb 1-4".into());
    for _ in 0..MAX_CYCLES {
        open_failing(&m, id, &env);
        m.reopen_due(Instant::now());
    }
    assert!(m.get(id).unwrap().status.gave_up);
    let later = Instant::now() + Duration::from_secs(3600);
    assert!(!m.reopen_due(later));
    // Something else is plugged in: still given up.
    at_its_place();
    m.try_again(Some(&BTreeSet::from(["usb:1b1c:0c33:1-2".to_string()])), Instant::now());
    assert!(!m.reopen_due(later));
    // It is plugged in again: one try, and its count goes on.
    m.try_again(Some(&BTreeSet::from(["usb:1b1c:0c33:1-4".to_string()])), Instant::now());
    assert!(m.reopen_due(Instant::now()));
    open_failing(&m, id, &env);
    assert!(!m.reopen_due(later));
    assert_eq!(lock(&m.retry)[id].cycles, MAX_CYCLES + 1);
    // The PC wakes: one try after the pause for waking.
    at_its_place();
    let woke = Instant::now() + WOKE_PAUSE;
    m.woke_at(woke);
    assert!(!m.reopen_due(woke - Duration::from_millis(1)) && m.reopen_due(woke));
    open_failing(&m, id, &env);
    assert!(!m.reopen_due(later));
    m.stop_all(Duration::from_secs(1));
}

/// A Coreliquid screen that is lost after each page it is sent, which it may store.
struct Lost {
    pages: Arc<AtomicU32>,
    asked: u8,
}

impl HidIo for Lost {
    fn write(&mut self, _: &[u8]) -> DeviceResult<usize> {
        unreachable!()
    }
    fn read_timeout(&mut self, _: &mut [u8], _: i32) -> DeviceResult<usize> {
        unreachable!()
    }
    fn send_feature_report(&mut self, _: &[u8]) -> DeviceResult<()> {
        unreachable!()
    }
    fn get_feature_report(&mut self, _: &mut [u8]) -> DeviceResult<usize> {
        unreachable!()
    }
    fn send_output_report(&mut self, m: &[u8]) -> DeviceResult<()> {
        if self.asked == 0x50 {
            return Err(DeviceError::Disconnected);
        }
        self.asked = m[3];
        self.pages.fetch_add(u32::from(m[3] == 0x50), Ordering::SeqCst);
        Ok(())
    }
    /// Idle, with another page on.
    fn get_input_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        let len = if self.asked == 0x14 { 16 } else { 19 };
        buf.fill(0);
        buf[..6].copy_from_slice(&[0x01, 0x6B, 0x5A, self.asked + 1, 0, len]);
        Ok(buf.len())
    }
}

#[test]
fn a_screen_that_never_shows_its_page_is_sent_no_more_until_the_user_turns_it_off_and_on() {
    let m = LcdManager::default();
    let env = env();
    let id = "msi_coreliquid_lcd:lost";
    let pages = Arc::new(AtomicU32::new(0));
    let open = || {
        m.lock().retain(|x| x.id != id);
        let mut info = FakeLcd::aio(id).info().clone();
        info.driver = msi_coreliquid_lcd::DRIVER.into();
        let pages = Arc::clone(&pages);
        let opener = move || {
            let io = Lost { pages: Arc::clone(&pages), asked: 0 };
            Ok(msi_coreliquid_lcd::Link { io: Box::new(io), answer_len: 64 })
        };
        let screen = NumbersScreen::new(info, Box::new(opener), 10, Arc::new(SystemClock));
        m.adopt_for_test(Box::new(screen), &LcdSettings::default(), &env);
        wait_until("ended", || state_of(&m, id) == LcdState::Error && !m.alive(id));
        m.reopen_due(Instant::now());
    };
    for _ in 0..6 {
        open();
    }
    assert_eq!(pages.load(Ordering::SeqCst), 3);
    let st = m.get(id).unwrap().status;
    let error = st.error.unwrap_or_default();
    assert!(st.gave_up && error.contains("turn it off and on"), "{error}");
    m.stop(id);
    open();
    assert_eq!(pages.load(Ordering::SeqCst), 4);
    m.stop_all(Duration::from_secs(1));
}

#[test]
fn a_screen_forgets_its_failures_once_it_ran_a_minute() {
    let m = LcdManager::default();
    let env = env();
    let id = "flaky";
    open_failing(&m, id, &env);
    assert!(m.reopen_due(Instant::now()));
    open_failing(&m, id, &env);
    assert!(!m.reopen_due(Instant::now()));
    // Opened again, it runs: before a minute its failures still count...
    m.lock().retain(|x| x.id != id);
    let dev = FakeLcd::aio(id);
    let h = dev.handle.clone();
    m.adopt_for_test(Box::new(dev), &LcdSettings::default(), &env);
    wait_until("running", || state_of(&m, id) == LcdState::Running && h.frames() > 0);
    let t = Instant::now();
    assert!(!m.reopen_due(t + Duration::from_secs(30)));
    assert_eq!(lock(&m.retry)[id].cycles, 2, "not forgotten as soon as it runs");
    // ...after one, they are forgotten.
    assert!(!m.reopen_due(t + Duration::from_secs(61)));
    assert!(lock(&m.retry).is_empty());
    m.stop_all(Duration::from_secs(1));
}

#[test]
fn automatic_rescans_leave_a_failing_screen_closed_and_a_users_opens_it() {
    let m = LcdManager::default();
    let env = env();
    let ov = Overrides {
        no_hid: true,
        ..Default::default()
    };
    let cfg = Config {
        demo: true,
        ..Default::default()
    };
    let auto = || m.rescan_with(&cfg, &ov, &env, &ScreensOff::default(), false);
    let current = || Arc::clone(&m.shared(AIO_ID).unwrap().0);
    // Opened as the demo AIO's screen (USB is off here).
    let fail_demo_aio = || {
        open_failing(&m, AIO_ID, &env);
        m.lock().iter_mut().for_each(|x| x.source = LcdSource::Virtual);
    };
    // The demo AIO's screen fails for the second time in a row: it waits 30 s.
    lock(&m.retry).insert(AIO_ID.into(), Retry { cycles: 1, at: Instant::now(), again: false });
    fail_demo_aio();
    let failed = current();
    auto();
    assert!(Arc::ptr_eq(&failed, &current()), "left closed, not opened again");
    assert_eq!(state_of(&m, AIO_ID), LcdState::Error);
    wait_until("the other screen runs", || state_of(&m, PANEL_ID) == LcdState::Running);
    // Its pause over: the next automatic rescan opens it.
    lock(&m.retry).get_mut(AIO_ID).unwrap().at = Instant::now();
    auto();
    assert!(!Arc::ptr_eq(&failed, &current()));
    wait_until("running again", || state_of(&m, AIO_ID) == LcdState::Running);
    // The fourth failure in a row: given up, listed, left closed by automatic
    // rescans; a user's rescan opens it and counts afresh.
    m.stop(AIO_ID);
    assert!(m.wait_stopped(AIO_ID, Duration::from_secs(2)));
    lock(&m.retry).insert(AIO_ID.into(), Retry { cycles: 3, at: Instant::now(), again: false });
    fail_demo_aio();
    let given_up = current();
    auto();
    auto();
    assert!(Arc::ptr_eq(&given_up, &current()));
    assert!(m.get(AIO_ID).unwrap().status.gave_up);
    assert!(!m.reopen_due(Instant::now() + Duration::from_secs(3600)));
    m.rescan(&cfg, &ov, &env);
    assert!(!Arc::ptr_eq(&given_up, &current()));
    wait_until("running", || state_of(&m, AIO_ID) == LcdState::Running);
    assert!(!m.get(AIO_ID).unwrap().status.gave_up);
    assert!(!lock(&m.retry).contains_key(AIO_ID));
    m.stop_all(Duration::from_secs(1));
}

#[test]
fn a_screen_found_for_a_device_that_is_off_stays_closed() {
    let m = LcdManager::default();
    let env = env();
    let ov = Overrides {
        no_hid: true,
        ..Default::default()
    };
    let cfg = Config {
        demo: true,
        ..Default::default()
    };
    // A device turned off whose screen is a USB device of its own (an ELITE LCD
    // cap's COMMANDER CORE): here the demo AIO's screen, the only one it takes, not
    // listed yet (Candela just started, or the cap was plugged in just now).
    let spot = ScreenSpot {
        lcd: None,
        rect_mm: [0.0, 0.0, 10.0, 10.0],
        lcd_match: None,
        pairs_with: vec![AIO_ID.into()],
    };
    let owners = pairing::Owners {
        owners: vec![pairing::Owner {
            id: "core".into(),
            serial: Some("C1".into()),
            location: "core".into(),
            prefixes: vec![AIO_ID.into()],
        }],
        picks: Vec::new(),
    };
    let off = ScreensOff::new(vec![("core".into(), spot)], owners, Vec::new);
    assert!(!off.holds(AIO_ID, &[AIO_ID.into()]), "nothing was listed to pair");
    m.rescan_with(&cfg, &ov, &env, &off, false);
    // Found and paired before it was opened: closed with its device, listed.
    wait_until("the other screen runs", || state_of(&m, PANEL_ID) == LcdState::Running);
    assert_eq!(state_of(&m, AIO_ID), LcdState::Stopped);
    assert!(m.lock().iter().any(|x| x.id == AIO_ID && x.thread.is_none()));
    // Listed now, the next rescan pairs it from the list and leaves it closed.
    let off = ScreensOff::new(off.spots.clone(), off.owners.clone(), || {
        m.snapshot().iter().map(|l| pairing::Screen::of(&l.info)).collect()
    });
    assert!(off.holds(AIO_ID, &[AIO_ID.into(), PANEL_ID.into()]));
    m.rescan_with(&cfg, &ov, &env, &off, false);
    assert!(m.lock().iter().any(|x| x.id == AIO_ID && x.thread.is_none()));
    // Without its device off, it opens.
    m.rescan_with(&cfg, &ov, &env, &ScreensOff::default(), true);
    wait_until("the cap runs", || state_of(&m, AIO_ID) == LcdState::Running);
    m.stop_all(Duration::from_secs(1));
}

#[test]
fn dashboard_windows_are_drawn_only_while_watched() {
    let m = LcdManager::default();
    let env = env();
    let ov = Overrides {
        no_hid: true,
        ..Default::default()
    };
    let mut cfg = Config::default();
    cfg.window_screens.push(window::WindowScreen {
        id: "window:1".into(),
        name: "Side panel".into(),
        width: 128,
        height: 64,
    });
    let layout = json!({ "background": { "type": "solid", "color": "#000000" },
        "elements": [ { "type": "value", "value": "test.v", "pos": [0.5, 0.5], "size": 0.6 } ] });
    cfg.lcds.insert("window:1".into(), LcdSettings { layout: Some(layout), ..Default::default() });
    m.rescan(&cfg, &ov, &env);
    let snap = m.get("window:1").expect("listed like any screen");
    assert_eq!((snap.source, snap.info.width, snap.info.height), (LcdSource::Window, 128, 64));
    assert_eq!(default_mode(&snap.info, &snap.caps), LcdModeName::Dashboard);
    // Drawn at first, so a window opened now has a picture at once.
    wait_until("a first picture", || m.get("window:1").unwrap().preview.is_some());
    let seq = || m.get("window:1").unwrap().preview.unwrap();

    // Watched: new values make new pictures.
    let store = m.watch("window:1").unwrap();
    let before = seq();
    lock(&env.signals).set("test.v", 41.0);
    wait_until("a new picture", || seq() > before);

    // Nobody watches: nothing is drawn, whatever the values do.
    store.forget_viewers();
    std::thread::sleep(Duration::from_millis(250));
    let resting = seq();
    for v in [42.0, 43.0, 44.0] {
        lock(&env.signals).set("test.v", v);
        std::thread::sleep(Duration::from_millis(120));
    }
    assert_eq!(seq(), resting, "not drawn while nobody watches");
    assert_eq!(m.get("window:1").unwrap().status.fps, 0.0);

    // A window asks again: the worker wakes and draws at once; until then the
    // old picture is held back (the preview route waits for the fresh one).
    let asked = Instant::now();
    m.watch("window:1").unwrap();
    // (On a busy computer the worker may have drawn before this thread looks.)
    assert!(store.stale() || seq() > resting, "the picture from before the viewer left");
    wait_until("a fresh picture", || seq() > resting);
    assert!(!store.stale());
    assert!(asked.elapsed() < Duration::from_millis(400), "woken, not waiting for its next look");
    let frame = store.frame().expect("a picture");
    assert_eq!((frame.width(), frame.height()), (128, 64));

    // Resized (the API stops it first): opened again at the new size.
    cfg.window_screens[0].width = 192;
    m.stop("window:1");
    assert!(m.wait_stopped("window:1", Duration::from_secs(2)));
    m.rescan(&cfg, &ov, &env);
    let snap = m.get("window:1").unwrap();
    assert_eq!((snap.info.width, snap.info.height), (192, 64));
    wait_until("a picture at the new size", || {
        m.watch("window:1").unwrap().frame().is_some_and(|f| f.width() == 192)
    });

    // Renamed without a stop: the old one hands over and the next rescan opens it.
    cfg.window_screens[0].name = "Case panel".into();
    m.rescan(&cfg, &ov, &env);
    assert!(m.get("window:1").is_none(), "hidden while it hands over");
    wait_until("handed over", || m.lock().iter().all(|x| !x.alive()));
    m.rescan(&cfg, &ov, &env);
    assert_eq!(m.get("window:1").unwrap().info.name, "Case panel");

    // Removed: gone.
    cfg.window_screens.clear();
    m.rescan(&cfg, &ov, &env);
    assert!(m.get("window:1").is_none());
    m.stop_all(Duration::from_secs(2));
}

/// Stopping the service doesn't cut off a panel firmware update: it waits for the
/// job (and gives up on one that hangs, after [`FLASH_WAIT`]).
#[test]
fn stopping_waits_for_a_firmware_update_to_finish() {
    use firmware::JobState;
    let m = Arc::new(LcdManager::default());
    assert!(!m.flash_busy());
    assert!(m.wait_for_flash(Duration::ZERO), "nothing to wait for");
    m.firmware.pretend(JobState::Running);
    assert!(m.flash_busy());
    let job = Arc::clone(&m);
    let finishing = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        job.firmware.pretend(JobState::Done);
    });
    let t = Instant::now();
    m.stop_all(Duration::from_secs(1));
    assert!(t.elapsed() >= Duration::from_millis(250), "stopped while the update ran");
    assert!(!m.flash_busy());
    finishing.join().unwrap();
    // One that never ends is left behind after the limit.
    m.firmware.pretend(JobState::Running);
    assert!(!m.wait_for_flash(Duration::from_millis(100)));
}

/// After a sleep every running screen's worker starts it afresh; one whose USB
/// device isn't back ends, and is due to be opened again.
#[test]
fn a_wake_starts_the_running_screens_afresh() {
    let m = LcdManager::default();
    let env = env();
    let dev = FakeLcd::aio("a");
    let h = dev.handle.clone();
    m.adopt_for_test(Box::new(dev), &LcdSettings::default(), &env);
    wait_until("a picture", || h.frames() > 0);
    h.clear();
    m.woke_at(Instant::now());
    wait_until("started again, with a picture", || h.calls().contains(&Call::Start) && h.frames() > 0);
    assert!(!h.calls().contains(&Call::Stop));
    assert_eq!(state_of(&m, "a"), LcdState::Running);
    h.gone_at_start.store(true, Ordering::SeqCst);
    m.woke_at(Instant::now());
    wait_until("it ended", || !m.alive("a"));
    assert!(m.reopen_due(Instant::now()));
    m.stop_all(Duration::from_secs(1));
}

/// The owner's case: a screen whose live pictures stopped after an error has a
/// worker that runs, and "look for devices again" skipped it as already open. A
/// user's rescan now closes it and opens it afresh (a new handle and driver); an
/// automatic one leaves it to its worker. "Reconnect" does the same for one
/// screen, whatever its state.
#[test]
fn a_users_rescan_and_reconnect_open_a_screen_in_trouble_afresh() {
    let m = LcdManager::default();
    let env = env();
    let ov = Overrides {
        no_hid: true,
        ..Default::default()
    };
    let cfg = Config {
        demo: true,
        ..Default::default()
    };
    m.rescan(&cfg, &ov, &env);
    wait_until("both running", || m.snapshot().iter().all(|s| s.status.state == LcdState::Running));
    let current = |id: &str| Arc::clone(&m.shared(id).unwrap().0);
    let (panel, aio) = (current(PANEL_ID), current(AIO_ID));
    lock(&panel.status).live_stopped = true;
    m.rescan_with(&cfg, &ov, &env, &ScreensOff::default(), false);
    assert!(Arc::ptr_eq(&panel, &current(PANEL_ID)), "an automatic rescan leaves it to its worker");

    m.rescan(&cfg, &ov, &env);
    assert!(!Arc::ptr_eq(&panel, &current(PANEL_ID)), "opened afresh");
    assert!(Arc::ptr_eq(&aio, &current(AIO_ID)), "a screen that runs well is left alone");
    wait_until("running again", || state_of(&m, PANEL_ID) == LcdState::Running);
    assert!(!m.get(PANEL_ID).unwrap().status.live_stopped);

    // A screen whose worker keeps failing is in trouble too.
    let panel = current(PANEL_ID);
    lock(&panel.status).state = LcdState::Error;
    m.rescan(&cfg, &ov, &env);
    assert!(!Arc::ptr_eq(&panel, &current(PANEL_ID)));
    wait_until("running again", || state_of(&m, PANEL_ID) == LcdState::Running);

    // "Reconnect" on a screen that runs well: closed, and the rescan that follows
    // opens it afresh; the other screen goes on.
    assert!(m.close_to_reconnect("nothing").is_err());
    assert!(m.close_to_reconnect(AIO_ID).is_ok());
    assert!(!m.alive(AIO_ID));
    m.rescan(&cfg, &ov, &env);
    assert!(!Arc::ptr_eq(&aio, &current(AIO_ID)));
    wait_until("running again", || state_of(&m, AIO_ID) == LcdState::Running);
    m.stop_all(Duration::from_secs(1));
}

/// The ASUS panel, opened as a rescan would: its worker begins with the try the rescan began.
fn open_panel(m: &LcdManager, dev: FakeLcd, now: Instant, env: &LcdEnv) {
    m.lock().clear();
    m.panel.begin(now);
    m.adopt_for_test(Box::new(dev), &LcdSettings::default(), env);
}

/// Its worker ends each time, or it isn't found, in any order: ten tries together,
/// then no search is due any more until something changes.
#[test]
fn the_asus_panel_is_tried_ten_times_whatever_fails() {
    let (m, env) = (LcdManager::default(), env());
    let s = Duration::from_secs(1);
    let t0 = Instant::now();
    let cfg = Config { lcd_patched_firmware: vec!["panel".into()], ..Default::default() };
    // One look every 2.5 s, as the presence check has it, on a clock of its own.
    let run = |from: Duration, secs: u32| {
        let mut tried = Vec::new();
        for n in 0..secs * 2 / 5 {
            let now = t0 + from + Duration::from_millis(2500) * n;
            if !m.reopen_due(now) {
                continue;
            }
            tried.push(now);
            if tried.len() % 2 == 0 {
                m.lock().clear();
                m.panel_missing(None, &|_| true, &cfg, &env, now);
                assert_eq!(m.len(), 1, "listed though it isn't there");
            } else {
                let dev = FakeLcd::extreme("X");
                dev.handle.gone_at_start.store(true, Ordering::SeqCst);
                open_panel(&m, dev, now, &env);
                wait_until("ended", || m.lock().iter().all(|x| !x.alive()));
                assert!(!m.reopen_due(now), "not at once");
            }
        }
        tried
    };
    // At boot: not found.
    m.panel_missing(None, &|_| true, &cfg, &env, t0);
    let snap = m.snapshot().remove(0);
    assert_eq!((snap.info.driver.as_str(), snap.status.state), (candela_lcd::drivers::asus_rog_lcd::DRIVER, LcdState::Error));
    let tries = snap.status.tries.unwrap();
    assert_eq!((tries.count, tries.stopped, tries.reason), (2, false, Reason::NotFound));
    let tried = run(Duration::ZERO, 20_000);
    assert_eq!(tried.len(), 9, "with the first search, ten");
    assert!(tried[0] >= t0 + s * 20 && tried.windows(2).all(|w| w[1] - w[0] >= s * 20));
    assert!(*tried.last().unwrap() <= t0 + s * 930);
    let st = m.snapshot().remove(0).status;
    assert!(st.gave_up && st.tries.as_ref().is_some_and(|t| t.stopped && t.count == 10), "{st:?}");
    let id = m.snapshot().remove(0).id;

    // Each of these starts over.
    let ways: [(&str, &dyn Fn(Instant)); 5] = [
        ("try again", &|now| {
            assert!(m.close_to_reconnect(&id).is_ok());
            m.panel.again(now);
        }),
        ("the PC woke", &|now| m.woke_at(now)),
        ("plugged in", &|now| assert!(m.panel.plugged(now))),
        ("Armoury Crate ended", &|now| {
            m.armoury(true, now);
            assert_eq!(m.snapshot()[0].status.tries.as_ref().unwrap().reason, Reason::ArmouryCrate);
            m.armoury(false, now);
        }),
        ("another mode", &|now| {
            m.update_settings(&m.snapshot()[0].id, &LcdSettings { mode: Some(LcdModeName::Off), ..Default::default() });
            m.panel.again(now);
        }),
    ];
    for (i, (what, way)) in ways.into_iter().enumerate() {
        let from = s * (20_000 * (i as u32 + 1));
        assert!(!m.reopen_due(t0 + from), "{what}");
        way(t0 + from);
        assert_eq!(run(from, 15_000).len(), 10, "{what}");
    }

    // Turned off: nothing is tried, and nothing is said.
    m.panel.again(t0 + s * 200_000);
    m.stop(&m.snapshot()[0].id);
    let st = m.snapshot().remove(0).status;
    assert!(st.tries.is_none() && st.state == LcdState::Stopped);
    assert!(!m.reopen_due(t0 + s * 300_000));
}

/// A panel nobody expects (no record, never open) isn't looked for or listed, nor is
/// one that is turned off; one that can't be opened is, and a run that went well ends
/// the count.
#[test]
fn only_an_expected_asus_panel_is_looked_for() {
    let (m, env, now) = (LcdManager::default(), env(), Instant::now());
    let none = Config::default();
    m.panel_missing(None, &|_| true, &none, &env, now);
    let recorded = Config { lcd_patched_firmware: vec!["panel".into()], ..Default::default() };
    m.panel_missing(None, &|_| false, &recorded, &env, now);
    assert_eq!(m.len(), 0);
    assert!(!m.reopen_due(now + Duration::from_secs(9999)));

    let which = || candela_lcd::drivers::asus_rog_lcd::absent(true, Some("/dev/hidraw9"));
    m.panel_missing(Some(("access denied".into(), which())), &|_| true, &none, &env, now);
    let st = m.snapshot().remove(0).status;
    assert_eq!(st.tries.unwrap().reason, Reason::NotOpened);
    assert!(st.error.unwrap().contains("access denied"));
    // The next try opens it, and it runs.
    let due = now + Duration::from_secs(20);
    assert!(m.reopen_due(due));
    open_panel(&m, FakeLcd::extreme("X"), due, &env);
    wait_until("it runs", || m.snapshot()[0].status.tries.is_none() && m.snapshot()[0].status.state == LcdState::Running);
    assert!(!m.reopen_due(due + Duration::from_secs(9999)));
    m.stop_all(Duration::from_secs(1));
}

#[test]
fn a_choice_the_screen_cannot_show_now_is_kept_with_its_settings() {
    use LcdModeName::*;
    let extreme = FakeLcd::extreme("X");
    let (info, caps) = (extreme.info(), extreme.capabilities());
    let saved = LcdSettings {
        mode: Some(Dashboard),
        layout: Some(json!("tall_panel")),
        fps: Some(4.0),
        zoom: Some(120),
        ..Default::default()
    };
    // Named as what it needs, also before it was ever chosen; the driver is still
    // told the panel's own mode.
    assert_eq!(unavailable_modes(&saved, info, &caps), vec![(Dashboard, Needs::StreamingFirmware)]);
    assert_eq!(unavailable_modes(&LcdSettings::default(), info, &caps), vec![(Dashboard, Needs::StreamingFirmware)]);
    assert_eq!(effective(&saved, info, &caps).mode, HardwareMonitor);
    assert!(effective(&saved, info, &caps).layout.is_none(), "nothing live to draw");
    // Another setting changes; the dashboard's stay, and can be edited.
    let mut next = LcdSettings { brightness: Some(40), ..saved.clone() };
    check_change(&saved, &mut next, info, &caps).unwrap();
    assert_eq!(next, LcdSettings { brightness: Some(40), ..saved.clone() });
    let mut next = LcdSettings { zoom: Some(80), fps: Some(50.0), ..saved.clone() };
    check_change(&saved, &mut next, info, &caps).unwrap();
    assert_eq!((next.mode, next.zoom, next.fps), (Some(Dashboard), Some(80), Some(4.0)));
    let mut wrong = LcdSettings { layout: Some(json!("nope")), ..saved.clone() };
    assert!(check_change(&saved, &mut wrong, info, &caps).is_err(), "what changes is still checked");
    // Chosen for the first time: kept too.
    check_change(&LcdSettings::default(), &mut saved.clone(), info, &caps).unwrap();

    // Any other screen: what was saved stays, but isn't offered anew.
    let plain = FakeLcd::panel("p");
    let (info, caps) = (plain.info(), plain.capabilities());
    assert!(unavailable_modes(&LcdSettings::default(), info, &caps).is_empty());
    assert_eq!(unavailable_modes(&saved, info, &caps), vec![(Dashboard, Needs::NotOffered)]);
    let mut next = LcdSettings { brightness: Some(40), zoom: Some(90), ..saved.clone() };
    check_change(&saved, &mut next, info, &caps).unwrap();
    assert!(check_change(&LcdSettings::default(), &mut saved.clone(), info, &caps).is_err());
    let aio = FakeLcd::aio("a");
    let wallpaper = LcdSettings { mode: Some(Wallpaper), wallpaper: 3, ..Default::default() };
    assert_eq!(unavailable_modes(&wallpaper, aio.info(), &aio.capabilities()), vec![(Wallpaper, Needs::NotOffered)]);
    let mut next = LcdSettings { zoom: Some(90), ..wallpaper.clone() };
    check_change(&wallpaper, &mut next, aio.info(), &aio.capabilities()).unwrap();
    assert_eq!((next.mode, next.wallpaper), (Some(Wallpaper), 3));
}

#[test]
fn settings_follow_the_only_extreme_panel_to_another_id() {
    const ID: &str = "asus_rog_lcd:0b05:1c83:";
    let dash = |zoom| LcdSettings { mode: Some(LcdModeName::Dashboard), zoom: Some(zoom), ..Default::default() };
    // Which settings the panel `now` takes, `saved` being there, `also` another
    // panel found and `busy` one open already.
    let from = |now: &str, saved: &[(&str, LcdSettings)], also: Option<&str>, busy: Option<&str>| {
        let lcds: BTreeMap<String, LcdSettings> = saved.iter().map(|(t, s)| (format!("{ID}{t}"), s.clone())).collect();
        let found: Vec<FakeLcd> = [Some(now), also].into_iter().flatten().map(FakeLcd::extreme).collect();
        let infos: Vec<&LcdInfo> = found.iter().map(|f| f.info()).collect();
        let busy = busy.map(|t| format!("{ID}{t}"));
        let moves = settings_moves(&lcds, &infos, &busy.iter().map(String::as_str).collect());
        moves.first().map(|(old, new)| {
            assert_eq!(*new, format!("{ID}{now}"));
            old.strip_prefix(ID).unwrap().to_string()
        })
    };
    let some = |s: &str| Some(s.to_string());
    // Once by its path, now by its serial number, and the other way round.
    assert_eq!(from("SER", &[("_path", dash(120))], None, None), some("_path"));
    assert_eq!(from("_path", &[("SER", dash(120))], None, None), some("SER"));
    // Untouched settings under the new id don't count; its own always do.
    assert_eq!(from("SER", &[("SER", LcdSettings::default()), ("_path", dash(120))], None, None), some("_path"));
    assert_eq!(from("SER", &[("SER", dash(90)), ("_path", dash(120))], None, None), None);
    // Several: the same settings, or the ones under a serial number; else unclear.
    assert!(from("SER", &[("_a", dash(120)), ("_b", dash(120))], None, None).is_some());
    assert_eq!(from("_c", &[("_a", dash(120)), ("SER", dash(90))], None, None), some("SER"));
    assert_eq!(from("SER", &[("_a", dash(120)), ("_b", dash(90))], None, None), None);
    // Another Extreme here: whose they are is open.
    assert_eq!(from("SER", &[("_path", dash(120))], Some("TWO"), None), None);
    assert_eq!(from("SER", &[("_path", dash(120))], None, Some("TWO")), None);

    let mut lcds = BTreeMap::from([(format!("{ID}_path"), dash(120))]);
    let moves = [(format!("{ID}_path"), format!("{ID}SER"))];
    assert!(move_settings(&mut lcds, &moves));
    assert_eq!(lcds, BTreeMap::from([(format!("{ID}SER"), dash(120))]));
    assert!(!move_settings(&mut lcds, &moves), "once");
}
