//! The worker's logic, driven step by step with chosen times (no thread), against a
//! recording fake and against the real ASUS driver over the crate's mock bus.

use super::super::testing::{Call, FakeLcd, env, env_running};
use super::super::{LcdEnv, LcdState, PreviewStore, Shared, View};
use super::*;
use crate::config::{LcdModeName, LcdSettings};
use candela_lcd::drivers::asus_rog_lcd::{self, AsusRogLcd};
use candela_lcd::transport::mock::{Event, MockBus, Reply};
use candela_lcd::transport::BulkIo;
use serde_json::json;
use std::sync::Mutex;

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

struct Rig {
    w: Worker,
    shared: Arc<Shared>,
    env: LcdEnv,
    t0: Instant,
}

impl Rig {
    fn new(dev: Box<dyn LcdDevice>, settings: LcdSettings) -> Self {
        Self::with_options(dev, settings, BTreeMap::new())
    }

    fn with_options(dev: Box<dyn LcdDevice>, settings: LcdSettings, applied: BTreeMap<String, Value>) -> Self {
        Self::with_env(dev, settings, applied, env())
    }

    fn with_env(dev: Box<dyn LcdDevice>, settings: LcdSettings, applied: BTreeMap<String, Value>, env: LcdEnv) -> Self {
        Self::with_tries(dev, settings, applied, env, None)
    }

    /// With the ASUS panel's tries, as the service gives its worker.
    fn with_tries(
        dev: Box<dyn LcdDevice>,
        settings: LcdSettings,
        applied: BTreeMap<String, Value>,
        env: LcdEnv,
        tries: Option<Arc<PanelTries>>,
    ) -> Self {
        let view = View {
            info: dev.info().clone(),
            caps: dev.capabilities(),
            options: dev.options(),
            oled: dev.oled(),
        };
        let shared = Arc::new(Shared::new(view, Arc::new(PreviewStore::default()), settings, tries, Arc::default()));
        let mut w = Worker::new(dev, Arc::clone(&shared), env.clone(), false, applied);
        // As the thread does: a screen left alone isn't started yet.
        if !w.waits_for_a_mode() {
            assert!(w.start());
        }
        let t0 = Instant::now();
        let (version, s) = shared.settings();
        w.set_settings(version, s, t0);
        Self { w, shared, env, t0 }
    }

    fn tick(&mut self, at: u64) {
        assert!(self.w.tick(self.t0 + ms(at)), "the worker ended at {at} ms");
    }

    fn settings(&mut self, at: u64, f: impl FnOnce(&mut LcdSettings)) {
        let mut s = (*self.w.settings).clone();
        f(&mut s);
        self.shared.set_settings(&s);
        let (version, s) = self.shared.settings();
        self.w.set_settings(version, s, self.t0 + ms(at));
    }

    fn signal(&self, name: &str, v: f32) {
        lock(&self.env.signals).set(name, v);
    }

    fn status(&self) -> super::super::LcdStatus {
        lock(&self.shared.status).clone()
    }
}

#[test]
fn dashboards_send_only_changed_pictures() {
    let dev = FakeLcd::aio("a");
    let h = dev.handle.clone();
    // A layout with a CPU-temperature gauge, which eases.
    let tiles = LcdSettings {
        layout: Some(json!("square_tiles")),
        ..Default::default()
    };
    let mut r = Rig::new(Box::new(dev), tiles);
    r.signal("cpu.temp", 50.0);
    r.tick(0);
    assert_eq!(h.frames(), 1, "the first picture goes out at once");
    assert!(r.shared.preview.frame().is_some(), "and becomes the preview");
    assert!(!h.calls().iter().any(|c| matches!(c, Call::Mode(_))), "already live after start");
    r.tick(100);
    r.tick(200);
    r.tick(300);
    assert_eq!(h.frames(), 1, "same values, same picture: nothing sent");
    r.signal("cpu.temp", 80.0);
    for t in (400..=2400).step_by(100) {
        r.tick(t);
    }
    let eased = h.frames();
    assert!(eased >= 3, "the gauge eases towards the new value over several frames ({eased})");
    for t in (2500..=4000).step_by(100) {
        r.tick(t);
    }
    assert_eq!(h.frames(), eased, "settled again: it stands exactly at the reading");
    assert_eq!(r.status().mode, Some(LcdModeName::Dashboard));
}

/// While nobody is there the screen follows the lights: its pictures darkened (its
/// stored brightness isn't written for it), then off with its own Off, nothing drawn
/// meanwhile, and back with a whole picture at once.
#[test]
fn a_screen_dims_and_turns_off_while_nobody_is_there() {
    let dev = FakeLcd::aio("a");
    let h = dev.handle.clone();
    let tiles = LcdSettings {
        layout: Some(json!("square_tiles")),
        brightness: Some(80),
        ..Default::default()
    };
    let mut r = Rig::new(Box::new(dev), tiles);
    r.signal("cpu.temp", 50.0);
    r.tick(0);
    let bright = h.shown().unwrap();
    h.clear();
    r.shared.away.set(Some(30));
    r.tick(100);
    assert_eq!(h.io(), vec![Call::Frame]);
    assert_eq!(h.shown(), Some(bright.dimmed(30)));
    assert_eq!(r.shared.preview.frame().as_deref(), Some(&bright), "the preview stays as it is");
    h.clear();
    r.shared.away.set(Some(0));
    for t in (200..=3000).step_by(100) {
        r.tick(t);
    }
    assert_eq!(h.io(), vec![Call::Mode(LcdMode::Off)]);
    h.clear();
    r.shared.away.set(None);
    r.tick(3100);
    assert_eq!(h.io(), vec![Call::Mode(LcdMode::Live), Call::Frame]);
    assert_eq!(h.shown(), Some(bright));
}

/// One without an Off of its own gets a black picture, again only as often as its
/// driver wants a keepalive, and its dashboard back at once.
#[test]
fn a_screen_without_an_off_is_black_while_nobody_is_there() {
    let dev = FakeLcd::aio("a").without_off();
    let h = dev.handle.clone();
    let tiles = LcdSettings {
        layout: Some(json!("square_tiles")),
        ..Default::default()
    };
    let mut r = Rig::new(Box::new(dev), tiles);
    r.signal("cpu.temp", 50.0);
    r.tick(0);
    let bright = h.shown().unwrap();
    h.clear();
    r.shared.away.set(Some(0));
    for t in (100..=1000).step_by(100) {
        r.tick(t);
    }
    assert_eq!(h.io(), vec![Call::Frame, Call::Frame], "at 100 and 600 ms, the keepalive's pace");
    assert_eq!(h.shown(), Some(Frame::solid(64, 64, [0, 0, 0])));
    h.clear();
    r.shared.away.set(None);
    r.tick(1100);
    assert_eq!(h.io(), vec![Call::Frame]);
    assert_eq!(h.shown(), Some(bright));
}

/// Readings that change every second below what the screen shows (a number as
/// printed, a gauge to the pixel) draw and send nothing; one that moves visibly
/// glides and then stands, before the next reading.
#[test]
fn a_dashboard_sends_a_picture_only_when_it_looks_different() {
    let dev = FakeLcd::aio("a");
    let h = dev.handle.clone();
    let tiles = LcdSettings {
        layout: Some(json!("square_tiles")),
        ..Default::default()
    };
    let mut r = Rig::new(Box::new(dev), tiles);
    r.signal("cpu.temp", 50.0);
    r.tick(0);
    assert_eq!(h.frames(), 1);
    for second in 1..=20u64 {
        // A hundredth of a degree: far below a pixel of any gauge.
        r.signal("cpu.temp", if second % 2 == 0 { 50.0 } else { 50.01 });
        for tenth in 0..10 {
            r.tick(second * 1000 + tenth * 100);
        }
    }
    assert_eq!(h.frames(), 1, "nothing to see: nothing sent");
    r.signal("cpu.temp", 60.0);
    let before = h.frames();
    for t in (21_000..22_000).step_by(100) {
        r.tick(t);
        if t == 21_800 {
            assert!(h.frames() > before + 1, "it glides");
        }
    }
    let glided = h.frames();
    for t in (22_000..32_000).step_by(100) {
        r.tick(t);
    }
    assert_eq!(h.frames(), glided, "and then stands");
}

/// After a sleep a screen gets everything again: its start, the mode even if the
/// driver thinks it is in it, the brightness and a whole picture, without being
/// stopped first and without a flash write.
#[test]
fn a_screen_gets_everything_again_after_a_sleep() {
    let dev = FakeLcd::aio("a");
    let h = dev.handle.clone();
    let settings = LcdSettings {
        brightness: Some(40),
        ..Default::default()
    };
    let mut r = Rig::new(Box::new(dev), settings);
    r.tick(0);
    h.clear();
    r.tick(100);
    assert_eq!(h.calls(), vec![], "nothing changed");
    assert!(r.w.woke(r.t0 + ms(200)));
    r.tick(200);
    assert_eq!(h.calls(), vec![Call::Start, Call::Mode(LcdMode::Live), Call::Brightness(40), Call::Frame]);
    assert_eq!(r.status().state, LcdState::Running);
    h.clear();
    r.tick(300);
    assert_eq!(h.calls(), vec![], "once");

    // A panel showing its hardware monitor: the mode with its values.
    let dev = FakeLcd::panel("p");
    let h = dev.handle.clone();
    let mut r = Rig::new(Box::new(dev), LcdSettings::default());
    r.tick(0);
    h.clear();
    assert!(r.w.woke(r.t0 + ms(100)));
    r.tick(100);
    let calls = h.calls();
    assert!(matches!(calls[..], [Call::Start, Call::Slots(_), Call::Mode(LcdMode::HardwareMonitor { .. }), ..]), "{calls:?}");
    assert!(!calls.iter().any(|c| matches!(c, Call::FlashWrite(_) | Call::FlashErase(_) | Call::Stop)));

    // A screen left alone stays alone.
    let dev = FakeLcd::usb("u");
    let h = dev.handle.clone();
    let mut r = Rig::new(Box::new(dev), LcdSettings::default());
    assert!(r.w.woke(r.t0));
    r.tick(0);
    assert_eq!(h.calls(), vec![]);
}

/// The ASUS panel may keep its brightness in its memory: a wake doesn't write it
/// again.
#[test]
fn a_wake_does_not_write_the_asus_panels_brightness_again() {
    let bus = MockBus::new();
    let mut r = Rig::new(
        Box::new(live_asus(&bus)),
        LcdSettings {
            mode: Some(LcdModeName::Wallpaper),
            brightness: Some(40),
            ..Default::default()
        },
    );
    r.tick(0);
    let sent = |bus: &MockBus| -> Vec<Vec<u8>> {
        bus.events()
            .into_iter()
            .filter_map(|e| if let Event::HidWrite(w) = e { Some(w) } else { None })
            .collect()
    };
    let before = sent(&bus);
    let brightness = |l: &[Vec<u8>]| l.iter().filter(|w| w[..2] == [0xEC, 0x5C]).count();
    assert_eq!(brightness(&before), 1);
    bus.clear_events();
    assert!(r.w.woke(r.t0 + ms(5000)));
    r.tick(5000);
    let after = sent(&bus);
    assert!(!after.is_empty(), "started, and its wallpaper again");
    assert_eq!(brightness(&after), 0);
}

#[test]
fn zoom_and_text_size_redraw_the_dashboard() {
    let dev = FakeLcd::aio("a");
    let h = dev.handle.clone();
    let mut r = Rig::new(Box::new(dev), LcdSettings::default());
    r.signal("cpu.temp", 50.0);
    r.tick(0);
    let before = r.shared.preview.frame().unwrap();
    r.tick(100);
    assert_eq!(h.frames(), 1);
    r.settings(150, |s| {
        s.zoom = Some(130);
        s.text_size = Some(160);
    });
    r.tick(200);
    assert_eq!(h.frames(), 2, "a new zoom sends a new picture straight away");
    let after = r.shared.preview.frame().unwrap();
    assert_ne!(before, after);
    let d = r.w.dash.as_ref().unwrap();
    assert_eq!(d.scale, (1.3, 1.6));
    assert_eq!(d.layout, *r.w.eff.layout.as_ref().unwrap(), "the chosen layout itself is kept as it is");
}

#[test]
fn programs_running_choose_the_layout_and_its_groups() {
    let dev = FakeLcd::aio("a");
    let h = dev.handle.clone();
    let running = Arc::new(Mutex::new(Vec::<String>::new()));
    let mine = json!({
        "name": "Mine",
        "groups": [ { "name": "game", "when": "only", "programs": ["cs2.exe"] } ],
        "elements": [
            { "type": "text", "text": "always", "pos": [0.5, 0.3], "size": 0.08 },
            { "type": "text", "text": "in cs2", "pos": [0.5, 0.6], "size": 0.08, "group": "game" } ]
    });
    let settings = LcdSettings {
        layout: Some(mine),
        rules: vec![crate::config::LayoutRule { programs: vec!["aces.exe".into()], layout: json!("square_big_number") }],
        ..Default::default()
    };
    let mut r = Rig::with_env(Box::new(dev), settings, BTreeMap::new(), env_running(Arc::clone(&running)));
    let texts = |r: &Rig| -> Vec<String> {
        r.w.dash
            .as_ref()
            .unwrap()
            .layout
            .elements
            .iter()
            .filter_map(|e| match e {
                candela_lcd::render::Element::Text(t) => Some(t.text.clone()),
                _ => None,
            })
            .collect()
    };
    r.tick(0);
    assert_eq!(texts(&r), ["always"], "the game's group shows only while it runs");
    assert_eq!(r.w.dash.as_ref().unwrap().layout.name, "Mine");
    let first = h.frames();
    lock(&running).push("CS2".into());
    r.tick(500);
    assert_eq!(texts(&r), ["always"], "programs are looked at once a second");
    r.tick(1000);
    assert_eq!(texts(&r), ["always", "in cs2"], "case and .exe don't matter");
    assert!(h.frames() > first, "the new picture went out");
    lock(&running).push("aces".into());
    r.tick(2000);
    let rule = r.w.dash.as_ref().unwrap();
    assert_eq!(rule.layout, *super::super::presets().iter().find(|p| p.id == "square_big_number").map(|p| &p.layout).unwrap(), "a rule's layout while its program runs");
    lock(&running).clear();
    r.tick(3000);
    assert_eq!(texts(&r), ["always"], "back to the screen's own when it ends");
}

#[test]
fn layouts_take_turns_and_a_graph_goes_on_meanwhile() {
    let dev = FakeLcd::aio("a");
    let h = dev.handle.clone();
    let running = Arc::new(Mutex::new(Vec::<String>::new()));
    let text = |name: &str| json!({ "name": name, "elements": [ { "type": "text", "text": name, "pos": [0.5, 0.5], "size": 0.1 } ] });
    let graph = json!({ "name": "Graph", "elements": [ { "type": "sparkline", "value": "cpu.temp", "rect": [0, 0, 1, 1], "samples": 60, "interval_ms": 1000 } ] });
    let settings = LcdSettings {
        layout: Some(graph),
        turn: Some(crate::config::LayoutTurn { every_s: 10, layouts: vec![text("One"), text("Two")] }),
        rules: vec![crate::config::LayoutRule { programs: vec!["aces.exe".into()], layout: json!("square_big_number") }],
        ..Default::default()
    };
    let mut r = Rig::with_env(Box::new(dev), settings, BTreeMap::new(), env_running(Arc::clone(&running)));
    let name = |r: &Rig| r.w.dash.as_ref().unwrap().layout.name.clone();
    let mut t = 0;
    let mut until = |r: &mut Rig, end: u64| {
        while t <= end {
            r.signal("cpu.temp", 40.0 + (t / 1000) as f32);
            r.tick(t);
            t += 100;
        }
    };
    until(&mut r, 9_900);
    assert_eq!(name(&r), "Graph", "its own first");
    let before = h.frames();
    until(&mut r, 10_200);
    assert_eq!(name(&r), "One");
    assert!(h.frames() > before, "the next one went out");
    assert_eq!(r.w.resting.len(), 1, "the one with a graph is kept");
    until(&mut r, 20_300);
    assert_eq!(name(&r), "Two");
    // A game's layout comes first; the turns go on behind it.
    lock(&running).push("aces.exe".into());
    until(&mut r, 22_000);
    assert_eq!(name(&r), "Big number");
    lock(&running).clear();
    until(&mut r, 30_500);
    assert_eq!(name(&r), "Graph", "round again");
    let resting: Vec<&str> = r.w.resting.iter().map(|(d, _)| d.layout.name.as_str()).collect();
    assert_eq!(resting, ["Big number"], "taken back out; the game's layout has a graph too");

    // The screen's own is changed: it stays for a minute, so one sees what one does.
    r.settings(30_600, |s| s.layout = Some(json!("square_clock")));
    until(&mut r, 90_000);
    assert_eq!(name(&r), "Clock");
    until(&mut r, 91_000);
    assert_eq!(name(&r), "One");
    // Without the others there are no turns.
    r.settings(91_100, |s| s.turn = None);
    until(&mut r, 130_000);
    assert_eq!(name(&r), "Clock");
}

#[test]
fn a_dashboard_without_rules_asks_about_no_program() {
    let dev = FakeLcd::aio("a");
    let asked = Arc::new(Mutex::new(0u32));
    let counter = Arc::clone(&asked);
    let env = LcdEnv {
        running: Arc::new(move |_: &str| {
            *lock(&counter) += 1;
            false
        }),
        ..env()
    };
    let mut r = Rig::with_env(Box::new(dev), LcdSettings::default(), BTreeMap::new(), env);
    for t in (0..=3000).step_by(100) {
        r.tick(t);
    }
    assert_eq!(*lock(&asked), 0);
}

#[test]
fn frame_rate_follows_the_setting() {
    let dev = FakeLcd::aio("a");
    let h = dev.handle.clone();
    let mut r = Rig::new(Box::new(dev), LcdSettings::default());
    assert_eq!(r.w.eff.fps, Some(10.0), "the driver's default, at most 10");
    r.settings(0, |s| s.fps = Some(2.0));
    assert_eq!(r.w.eff.fps, Some(2.0));
    // A picture that changes every time: only 2 per second may go out.
    let mut v = 0.0;
    for t in (0..1000).step_by(50) {
        v += 7.0;
        r.signal("cpu.temp", v);
        r.tick(t);
    }
    assert!(h.frames() <= 3, "{} frames in 1 s at 2 fps", h.frames());
}

#[test]
fn screens_that_cant_go_back_are_left_alone_until_a_dashboard_is_assigned() {
    let dev = FakeLcd::usb("u");
    let h = dev.handle.clone();
    let mut r = Rig::new(Box::new(dev), LcdSettings::default());
    assert_eq!(r.w.eff.mode, LcdModeName::Idle);
    r.settings(0, |s| s.brightness = Some(40));
    for t in (0..1000).step_by(100) {
        r.tick(t);
    }
    assert_eq!(h.calls(), vec![], "not even started: no I/O at all");
    r.settings(1000, |s| s.mode = Some(LcdModeName::Dashboard));
    r.tick(1000);
    assert_eq!(h.calls(), vec![Call::Start, Call::Brightness(40), Call::Frame], "started once it has a dashboard");
    r.w.finish();
    assert_eq!(h.calls().last(), Some(&Call::Stop));
}

#[test]
fn hardware_monitor_slots_are_filled_before_the_switch_and_every_second() {
    let dev = FakeLcd::panel("p");
    let h = dev.handle.clone();
    let mut r = Rig::new(Box::new(dev), LcdSettings::default());
    r.signal("cpu.temp", 64.3);
    r.tick(0);
    let calls = h.calls();
    let Call::Slots(slots) = &calls[1] else { panic!("{calls:?}") };
    assert_eq!(slots[0], HwSlot::new("CPU TEMP", "64.3 °C"));
    assert_eq!(slots[1], HwSlot::new("GPU TEMP", "-- °C"), "missing values show as --");
    assert_eq!(calls[2], Call::Mode(LcdMode::HardwareMonitor { layout: "triple".into(), theme: 1 }));
    // The status shows the strings as the panel gets them, cut to its limits.
    assert_eq!(r.status().slots[0], HwSlot::new("CPU TEMP", "64.3 °C"));
    assert_eq!(r.status().slots[2].label, "GPU POWE");
    h.clear();
    r.tick(500);
    assert!(!h.calls().iter().any(|c| matches!(c, Call::Slots(_))));
    r.signal("cpu.temp", 70.0);
    r.tick(1000);
    let sent: Vec<Vec<HwSlot>> = h
        .calls()
        .into_iter()
        .filter_map(|c| if let Call::Slots(s) = c { Some(s) } else { None })
        .collect();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0][0].value, "70.0 °C");
    // Custom templates, a theme and another layout.
    r.settings(1100, |s| {
        s.hw_monitor.layout = Some("single".into());
        s.hw_monitor.theme = Some(4);
        s.hw_monitor.slots = Some(vec![crate::config::SlotTemplate {
            label: "Pump".into(),
            value: "{aio.pump_rpm} rpm {{x}}".into(),
        }]);
    });
    r.signal("aio.pump_rpm", 2480.4);
    h.clear();
    r.tick(1100);
    assert_eq!(
        h.calls()[..2],
        [
            Call::Slots(vec![HwSlot::new("Pump", "2480 rpm {x}")]),
            Call::Mode(LcdMode::HardwareMonitor { layout: "single".into(), theme: 4 }),
        ]
    );
}

#[test]
fn modes_and_brightness_follow_the_settings() {
    let dev = FakeLcd::panel("p");
    let h = dev.handle.clone();
    let mut r = Rig::new(Box::new(dev), LcdSettings::default());
    r.tick(0);
    type Change = fn(&mut LcdSettings);
    let steps: [(Change, LcdMode); 4] = [
        (|s| { s.mode = Some(LcdModeName::Wallpaper); s.wallpaper = 2; }, LcdMode::BuiltinWallpaper { index: 2 }),
        (|s| { s.mode = Some(LcdModeName::Animation); s.animation = 1; }, LcdMode::BuiltinAnimation { index: 1 }),
        (|s| { s.mode = Some(LcdModeName::FlashImage); s.flash_slot = 3; }, LcdMode::FlashImage { slot: 3 }),
        (|s| s.mode = Some(LcdModeName::Off), LcdMode::Off),
    ];
    for (i, (change, mode)) in steps.into_iter().enumerate() {
        let at = 100 * (i as u64 + 1);
        r.settings(at, change);
        h.clear();
        r.tick(at);
        assert_eq!(h.io(), vec![Call::Mode(mode)]);
    }
    // Brightness: only the newest of several quick changes reaches the device.
    for b in [10, 20, 30] {
        r.settings(600, |s| s.brightness = Some(b));
    }
    h.clear();
    r.tick(600);
    r.tick(700);
    assert_eq!(h.io(), vec![Call::Brightness(30)]);
    // An unset brightness is never sent.
    r.settings(800, |s| s.brightness = None);
    h.clear();
    r.tick(800);
    assert!(h.io().is_empty());
}

#[test]
fn a_brightness_the_screen_did_not_take_is_sent_again() {
    let dev = FakeLcd::panel("p");
    let h = dev.handle.clone();
    let sent = || -> Vec<u8> {
        h.calls()
            .into_iter()
            .filter_map(|c| match c {
                Call::Brightness(b) => Some(b),
                _ => None,
            })
            .collect()
    };
    let mut r = Rig::new(Box::new(dev), LcdSettings::default());
    r.tick(0);
    h.brightness_failures.store(1, std::sync::atomic::Ordering::SeqCst);
    r.settings(100, |s| s.brightness = Some(30));
    r.tick(100);
    assert_eq!(sent(), [30]);
    assert!(r.status().error.unwrap().contains("brightness"));
    // Not every tick: after a pause.
    r.tick(1000);
    r.tick(2000);
    assert_eq!(sent(), [30]);
    r.tick(3200);
    assert_eq!(sent(), [30, 30]);
    // It went through: not sent again.
    r.tick(6500);
    r.tick(10000);
    assert_eq!(sent(), [30, 30]);
    // A new value goes out at once, even right after a failure.
    h.brightness_failures.store(1, std::sync::atomic::Ordering::SeqCst);
    r.settings(10100, |s| s.brightness = Some(50));
    r.tick(10100);
    r.settings(10200, |s| s.brightness = Some(60));
    r.tick(10200);
    assert_eq!(sent(), [30, 30, 50, 60]);
}

#[test]
fn device_mode_hands_the_screen_back() {
    let dev = FakeLcd::aio("a");
    let h = dev.handle.clone();
    let settings = LcdSettings {
        mode: Some(LcdModeName::Device),
        ..Default::default()
    };
    let mut r = Rig::new(Box::new(dev), settings);
    r.tick(0);
    r.tick(100);
    assert!(h.calls().contains(&Call::Mode(LcdMode::Device)));
    assert_eq!(h.frames(), 0);
    assert!(r.shared.preview.frame().is_none(), "no preview of the AIO's own screen");
    r.w.finish();
    assert_eq!(h.calls().last(), Some(&Call::Stop));
    assert_eq!(r.status().state, LcdState::Stopped);
}

#[test]
fn options_saved_while_starting_are_applied_after_start() {
    let dev = FakeLcd::aio("a");
    let h = dev.handle.clone();
    let mut settings = LcdSettings::default();
    settings.options.insert("on_stop".into(), json!("Screen off"));
    // The rescan applied nothing (the value was saved while the worker was starting).
    let mut r = Rig::with_options(Box::new(dev), settings, BTreeMap::new());
    assert!(h.calls().contains(&Call::Option("on_stop".into(), json!("Screen off"))));
    // Reset to the default while starting: the default is applied.
    h.clear();
    r.settings(0, |s| {
        s.options.remove("on_stop");
    });
    assert_eq!(h.calls(), vec![Call::Option("on_stop".into(), json!("AIO's own screen"))]);
    // Unchanged options are not applied again.
    h.clear();
    r.settings(0, |s| s.brightness = Some(40));
    assert!(!h.calls().iter().any(|c| matches!(c, Call::Option(..))));
}

#[test]
fn option_commands_reply_and_follow_the_shape() {
    let dev = FakeLcd::aio("a");
    let mut r = Rig::new(Box::new(dev), LcdSettings::default());
    r.tick(0);
    assert_eq!(r.w.eff.preset.as_deref(), Some("square_gauges"));
    let (tx, rx) = mpsc::channel();
    r.w.handle(Command::SetOption { key: "shape".into(), value: json!("Round"), reset: false, reply: tx });
    let options = rx.recv().unwrap().unwrap();
    assert_eq!(options.iter().find(|o| o.key == "shape").unwrap().value, json!("Round"));
    assert_eq!(lock(&r.shared.view).info.shape, LcdShape::Round, "the API sees the new shape");
    assert_eq!(r.w.eff.preset.as_deref(), Some("round_twin_rings"), "the default layout follows");
    assert_eq!(r.w.applied_options.get("shape"), Some(&json!("Round")));
    r.tick(5000);
    let f = r.shared.preview.frame().unwrap();
    assert_eq!(f.pixel(0, 0), Some([0, 0, 0]), "round screens are masked");
    let (tx, rx) = mpsc::channel();
    r.w.handle(Command::SetOption { key: "shape".into(), value: json!("Hexagon"), reset: false, reply: tx });
    assert!(rx.recv().unwrap().is_err());
}

#[test]
fn flash_commands_reach_the_driver_and_keep_the_mode_in_step() {
    let dev = FakeLcd::panel("p");
    let h = dev.handle.clone();
    let mut r = Rig::new(Box::new(dev), LcdSettings::default());
    r.tick(0);
    let (tx, rx) = mpsc::channel();
    let image = Frame::solid(72, 128, [9, 9, 9]);
    r.w.handle(Command::FlashWrite { slot: 1, image, consent: FlashWriteConsent::from_user_action(), reply: tx });
    rx.recv().unwrap().unwrap();
    assert_eq!(r.status().mode, Some(LcdModeName::FlashImage));
    assert!(!r.status().flashing);
    // The worker adopted the driver's switch: the desired settings name the slot, so
    // nothing switches back to the hardware monitor.
    let (_, desired) = r.shared.settings();
    assert_eq!((desired.mode, desired.flash_slot), (Some(LcdModeName::FlashImage), 1));
    h.clear();
    r.tick(100);
    assert!(h.io().is_empty(), "{:?}", h.calls());
    // The handler saves the same settings: still nothing to do.
    r.settings(150, |s| {
        s.mode = Some(LcdModeName::FlashImage);
        s.flash_slot = 1;
    });
    r.tick(150);
    assert!(h.io().is_empty(), "{:?}", h.calls());
    // Erasing the slot shown: the driver falls back to wallpaper 0, which becomes the
    // choice.
    let (tx, rx) = mpsc::channel();
    r.w.handle(Command::FlashErase { slot: 1, consent: FlashWriteConsent::from_user_action(), reply: tx });
    rx.recv().unwrap().unwrap();
    let (_, desired) = r.shared.settings();
    assert_eq!((desired.mode, desired.wallpaper), (Some(LcdModeName::Wallpaper), 0));
    h.clear();
    r.tick(200);
    assert!(h.io().is_empty(), "{:?}", h.calls());
    assert!(r.w.next_wake(r.t0 + ms(200)) > Duration::ZERO, "no busy loop");
    // Erasing another slot while the hardware monitor runs: back to the monitor.
    r.settings(300, |s| s.mode = Some(LcdModeName::HardwareMonitor));
    r.tick(300);
    let (tx, rx) = mpsc::channel();
    r.w.handle(Command::FlashErase { slot: 2, consent: FlashWriteConsent::from_user_action(), reply: tx });
    rx.recv().unwrap().unwrap();
    h.clear();
    r.tick(400);
    assert!(h.calls().contains(&Call::Mode(LcdMode::HardwareMonitor { layout: "triple".into(), theme: 1 })));
}

#[test]
fn a_slot_whose_writing_stopped_half_way_is_never_shown_until_it_is_written_again() {
    let mut dev = FakeLcd::panel("p");
    let h = dev.handle.clone();
    let env = env();
    let shows_slot = LcdSettings { mode: Some(LcdModeName::FlashImage), flash_slot: 1, ..Default::default() };
    let mut r = Rig::with_env(Box::new(dev), shows_slot.clone(), BTreeMap::new(), env.clone());
    r.tick(0);
    assert!(h.calls().contains(&Call::Mode(LcdMode::FlashImage { slot: 1 })));
    h.flash_fails.store(true, std::sync::atomic::Ordering::SeqCst);
    let image = || Frame::solid(72, 128, [9, 9, 9]);
    let (tx, rx) = mpsc::channel();
    r.w.handle(Command::FlashWrite { slot: 1, image: image(), consent: FlashWriteConsent::from_user_action(), reply: tx });
    assert!(rx.recv().unwrap().is_err());
    let slot_shown = |h: &super::super::testing::Handle| h.calls().contains(&Call::Mode(LcdMode::FlashImage { slot: 1 }));
    h.clear();
    for t in [100, 2000, 10_000] {
        r.tick(t);
    }
    assert!(!slot_shown(&h), "{:?}", h.calls());
    // Said as it is: the built-in wallpaper, and which slot holds what nobody knows.
    let st = r.status();
    assert_eq!((st.mode, st.unsure_slots), (Some(LcdModeName::Wallpaper), vec![1]));
    // After sleep, and when the screen is opened again (it left USB, the PC lost power).
    assert!(r.w.woke(r.t0 + ms(11_000)));
    r.tick(11_000);
    assert!(!slot_shown(&h), "{:?}", h.calls());
    dev = FakeLcd::panel("p");
    let h = dev.handle.clone();
    let mut r = Rig::with_env(Box::new(dev), shows_slot, BTreeMap::new(), env);
    r.tick(0);
    assert!(!slot_shown(&h) && h.calls().contains(&Call::Mode(LcdMode::BuiltinWallpaper { index: 0 })), "{:?}", h.calls());
    assert_eq!(r.status().unsure_slots, vec![1]);
    // Stored again: shown, and nothing is unsure any more.
    let (tx, rx) = mpsc::channel();
    r.w.handle(Command::FlashWrite { slot: 1, image: image(), consent: FlashWriteConsent::from_user_action(), reply: tx });
    rx.recv().unwrap().unwrap();
    let st = r.status();
    assert_eq!((st.mode, st.unsure_slots), (Some(LcdModeName::FlashImage), vec![]));
    // An erase that stops half-way leaves the slot unsure as well.
    h.flash_fails.store(true, std::sync::atomic::Ordering::SeqCst);
    let (tx, rx) = mpsc::channel();
    r.w.handle(Command::FlashErase { slot: 1, consent: FlashWriteConsent::from_user_action(), reply: tx });
    assert!(rx.recv().unwrap().is_err());
    h.clear();
    r.tick(100);
    assert!(!slot_shown(&h) && r.status().unsure_slots == vec![1], "{:?}", h.calls());
}

#[test]
fn a_failed_flash_write_during_live_pictures_goes_back_to_them_at_once() {
    let dev = FakeLcd::live_panel("p");
    let h = dev.handle.clone();
    let dashboard = LcdSettings { mode: Some(LcdModeName::Dashboard), ..Default::default() };
    let mut r = Rig::new(Box::new(dev), dashboard);
    r.tick(0);
    assert_eq!(h.frames(), 1, "live");
    h.flash_fails.store(true, std::sync::atomic::Ordering::SeqCst);
    let (tx, rx) = mpsc::channel();
    r.w.handle(Command::FlashWrite { slot: 0, image: Frame::solid(72, 128, [9, 9, 9]), consent: FlashWriteConsent::from_user_action(), reply: tx });
    assert!(rx.recv().unwrap().is_err());
    h.clear();
    r.signal("cpu.temp", 61.0);
    r.tick(100);
    assert!(h.calls().contains(&Call::Mode(LcdMode::Live)), "{:?}", h.calls());
    let st = r.status();
    assert!(!st.live_stopped && st.error.is_none(), "{st:?}");
}

#[test]
fn a_disconnect_ends_the_worker() {
    let dev = FakeLcd::aio("a");
    let h = dev.handle.clone();
    let mut r = Rig::new(Box::new(dev), LcdSettings::default());
    r.tick(0);
    h.unplugged.store(true, std::sync::atomic::Ordering::SeqCst);
    r.signal("cpu.temp", 99.0);
    assert!(!r.w.tick(r.t0 + ms(1500)), "Disconnected is fatal");
    let st = r.status();
    assert_eq!(st.state, LcdState::Error);
    assert!(st.error.unwrap().contains("disconnected"));
}

#[test]
fn readings_are_published_and_taken_back() {
    let dev = FakeLcd::aio("a");
    let mut r = Rig::new(Box::new(dev), LcdSettings::default());
    r.tick(0);
    assert_eq!(lock(&r.env.signals).get("aio.coolant_temp"), Some(30.5));
    assert_eq!(lock(&r.shared.readings).len(), 2);
    r.w.finish();
    let bus = lock(&r.env.signals);
    assert_eq!(bus.get("aio.coolant_temp"), None);
    assert_eq!(bus.get("aio.pump_rpm"), None);
}

/// The real ASUS driver over the crate's scripted bus: the worker's slots arrive as
/// the panel's packets, and a flash write runs the whole upload.
#[test]
fn asus_driver_gets_filled_templates_and_flash_writes() {
    let bus = MockBus::new();
    bus.respond(|e| match e {
        Event::HidWrite(p) if p[1] == 0x71 => vec![Reply::Hid(vec![0xEE, 0x12])],
        Event::HidWrite(p) if p[1] == 0x73 && p[2] == 0x01 => vec![Reply::Hid(vec![0xEE, 0x13, 0x00, 0x01])],
        Event::HidWrite(p) if p[1] == 0x73 && p[2] == 0xFF => vec![Reply::Hid(vec![0xEE, 0x13, 0x00, 0xFF])],
        Event::BulkWrite { .. } => vec![Reply::Hid(vec![0xEE, 0x14])],
        _ => vec![],
    });
    let info = LcdInfo {
        id: "asus_rog_lcd:0b05:1c83:TEST".into(),
        name: "ROG Crosshair X870E Extreme LCD".into(),
        vendor: "ASUS".into(),
        driver: asus_rog_lcd::DRIVER.into(),
        location: "mock".into(),
        serial: None,
        firmware: None,
        width: asus_rog_lcd::WIDTH,
        height: asus_rog_lcd::HEIGHT,
        shape: LcdShape::Rectangle,
    };
    let b = bus.clone();
    let lcd = AsusRogLcd::new(
        info,
        Box::new(bus.hid()),
        Box::new(move || Ok(Box::new(b.bulk()) as Box<dyn BulkIo>)),
        bus.clock(),
    );
    let mut r = Rig::new(Box::new(lcd), LcdSettings::default());
    r.signal("cpu.temp", 64.3);
    r.signal("gpu.temp", 51.0);
    r.tick(0);
    let writes = bus.hid_writes();
    let slot0 = asus_rog_lcd::packets::hw_slot(0, "CPU TEMP", "64.3 °C").to_vec();
    let slot1 = asus_rog_lcd::packets::hw_slot(1, "GPU TEMP", "51.0 °C").to_vec();
    let layout = asus_rog_lcd::packets::hw_layout(asus_rog_lcd::HwLayout::Triple, 1).to_vec();
    let at = |p: &Vec<u8>| writes.iter().position(|w| w == p);
    assert!(at(&layout).unwrap() < at(&slot0).unwrap(), "layout, then the slot strings");
    assert!(at(&slot1).is_some());
    assert_eq!(r.status().slots[0], HwSlot::new("CPU TEMP", "64.3 °C"));
    // A changed value a second later: only that slot is sent again.
    bus.clear_events();
    bus.clock().sleep(Duration::from_secs(1));
    r.signal("cpu.temp", 66.0);
    r.tick(1000);
    let writes = bus.hid_writes();
    assert!(writes.contains(&asus_rog_lcd::packets::hw_slot(0, "CPU TEMP", "66.0 °C").to_vec()));
    assert!(!writes.contains(&slot1), "unchanged slots are not re-sent");
    // A flash write through the worker.
    bus.clear_events();
    let (tx, rx) = mpsc::channel();
    let image = Frame::solid(720, 1280, [30, 60, 90]);
    r.w.handle(Command::FlashWrite { slot: 2, image, consent: FlashWriteConsent::from_user_action(), reply: tx });
    rx.recv().unwrap().unwrap();
    assert!(!bus.bulk_writes().is_empty(), "the JPEG went over the bulk endpoint");
    assert!(bus.hid_writes().iter().any(|w| w[..4] == [0xEC, 0x72, 0x01, 0x01] && w[4] == 2), "flash slot 2 enabled");
    assert_eq!(r.status().mode, Some(LcdModeName::FlashImage));
}

/// Runs `f` with this thread's warnings written to a string.
fn warnings<T>(f: impl FnOnce() -> T) -> (T, String) {
    #[derive(Clone)]
    struct Sink(Arc<Mutex<Vec<u8>>>);
    impl std::io::Write for Sink {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let buf = Arc::new(Mutex::new(Vec::new()));
    let sink = Sink(Arc::clone(&buf));
    let sub = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::WARN)
        .with_ansi(false)
        .with_writer(move || sink.clone())
        .finish();
    let out = tracing::subscriber::with_default(sub, f);
    let text = String::from_utf8_lossy(&buf.lock().unwrap()).into_owned();
    (out, text)
}

/// The X870E Extreme's panel, recorded as patched, over the crate's mock bus: it
/// answers every frame announcement.
fn live_asus(bus: &MockBus) -> AsusRogLcd {
    bus.respond(|e| match e {
        Event::HidWrite(p) if p[1] == 0x7F && p[2] == 0x03 => vec![Reply::Hid(vec![0xEC, 0x7F, 0x00])],
        _ => vec![],
    });
    let info = LcdInfo {
        id: "asus_rog_lcd:0b05:1c83:LIVE".into(),
        name: "ROG Crosshair X870E Extreme LCD".into(),
        vendor: "ASUS".into(),
        driver: asus_rog_lcd::DRIVER.into(),
        location: "mock".into(),
        serial: None,
        firmware: None,
        width: asus_rog_lcd::WIDTH,
        height: asus_rog_lcd::HEIGHT,
        shape: LcdShape::Rectangle,
    };
    let b = bus.clone();
    AsusRogLcd::new(
        info,
        Box::new(bus.hid()),
        Box::new(move || Ok(Box::new(b.bulk()) as Box<dyn BulkIo>)),
        bus.clock(),
    )
    .with_patched_firmware(true)
}

/// A failed live picture: one warning, the status says so, no frames and nothing
/// else sent until the pause is over, then the live mode again with the same two
/// commands; failures in a row make the pauses grow, pictures that went well for a
/// while start them afresh.
#[test]
fn live_pictures_come_back_after_growing_pauses() {
    let bus = MockBus::new();
    let dashboard = LcdSettings {
        mode: Some(LcdModeName::Dashboard),
        layout: Some(json!("square_tiles")),
        ..Default::default()
    };
    let mut r = Rig::new(Box::new(live_asus(&bus)), dashboard);
    bus.clear_events(); // The start's sync.
    let enter = [asus_rog_lcd::packets::sync().to_vec(), {
        let mut p = vec![0u8; 65];
        p[..3].copy_from_slice(&[0xEC, 0x51, 0x20]);
        p
    }];
    // Both clocks move together: the worker's (chosen times) and the driver's.
    let mut at = 0u64;
    let mut step = |r: &mut Rig, to: u64| {
        bus.clock().sleep(ms(to - at));
        at = to;
        r.signal("cpu.temp", (to % 97) as f32);
        r.tick(to);
    };
    step(&mut r, 0);
    // (The driver keeps the brightness it sent by screen id for the whole process, and
    // tests share this one's: it goes out first only where no other test sent it.)
    let first: Vec<_> = bus.hid_writes().into_iter().filter(|p| p[1] != 0x5C).collect();
    assert_eq!(&first[..2], &enter, "live at once");
    assert_eq!(bus.bulk_writes().len(), 1, "the first picture");
    bus.clear_events();
    // The next picture's data times out: the driver leaves the live mode.
    bus.fail_bulk_writes(1, candela_lcd::transport::mock::Fail::Timeout);
    let ((), log) = warnings(|| {
        step(&mut r, 1000);
        // No frames are sent or even drawn for the screen until the pause is over.
        for t in (2000..31000).step_by(1000) {
            step(&mut r, t);
        }
    });
    assert_eq!(log.matches("live pictures stopped after an error").count(), 1, "{log}");
    assert!(!log.contains("not in the live mode"), "{log}");
    let st = r.status();
    let why = st.error.clone().unwrap_or_default();
    assert!(why.contains("live pictures stopped after an error") && why.contains("trying again in 30 s"), "{why}");
    assert_ne!(st.state, LcdState::Error, "the screen still runs");
    assert!(st.live_stopped, "the page offers to reconnect it");
    assert_eq!(st.mode, Some(LcdModeName::Dashboard), "and still shows the dashboard choice");
    let sent = bus.hid_writes();
    assert_eq!(sent[2][..5], [0xEC, 0x51, 0x11, 0x00, 0x00], "back to the built-in wallpaper");
    let live_traffic = |w: &[Vec<u8>]| w.iter().filter(|p| p[1] == 0x7F || (p[1] == 0x51 && p[2] == 0x20)).count();
    assert_eq!(live_traffic(&sent), 1, "the failed picture's announcement only: {sent:02x?}");
    assert_eq!(bus.bulk_writes().len(), 1, "only the failed picture");
    assert!(r.w.next_wake(r.t0 + ms(30_000)) <= ms(1000), "the worker wakes for the retry");
    // 30 s after the failure: the live mode again, and pictures.
    bus.clear_events();
    step(&mut r, 31000);
    assert_eq!(&bus.hid_writes()[..2], &enter);
    assert_eq!(bus.bulk_writes().len(), 1, "pictures again");
    assert_eq!(r.status().error, None);
    assert!(!r.status().live_stopped);
    // Failing again soon after: 2 min; the entry failing too: 10 min.
    bus.fail_bulk_writes(1, candela_lcd::transport::mock::Fail::Timeout);
    step(&mut r, 32000);
    let why = r.status().error.unwrap_or_default();
    assert!(why.contains("trying again in 2 min"), "{why}");
    bus.clear_events();
    step(&mut r, 32000 + 119_000);
    assert_eq!(live_traffic(&bus.hid_writes()), 0, "still in the pause");
    assert!(bus.bulk_writes().is_empty());
    bus.fail_hid_writes(1, candela_lcd::transport::mock::Fail::Timeout);
    step(&mut r, 32000 + 120_000);
    let why = r.status().error.unwrap_or_default();
    assert!(why.contains("trying again in 10 min"), "{why}");
    bus.clear_events();
    let back = 152_000 + 600_000;
    step(&mut r, back - 1000);
    assert_eq!(live_traffic(&bus.hid_writes()), 0, "still in the pause");
    assert!(bus.bulk_writes().is_empty());
    step(&mut r, back);
    assert_eq!(&bus.hid_writes()[..2], &enter);
    // Pictures that go well for a while start the pauses afresh.
    for t in (back + 1000..=back + 301_000).step_by(10_000) {
        step(&mut r, t);
    }
    assert_eq!(r.w.live_failures, 0);
    bus.fail_bulk_writes(1, candela_lcd::transport::mock::Fail::Timeout);
    step(&mut r, back + 302_000);
    let why = r.status().error.unwrap_or_default();
    assert!(why.contains("trying again in 30 s"), "{why}");
    // Everything sent passed the driver's safety net: sync, mode, announcements.
}

fn enters(bus: &MockBus) -> usize {
    bus.hid_writes().iter().filter(|p| p[1] == 0x51 && p[2] == 0x20).count()
}

/// A panel of the service's: `dev` with the ASUS panel's tries, opened by a rescan.
fn panel_rig(dev: AsusRogLcd, settings: LcdSettings) -> (Rig, Arc<PanelTries>) {
    let tries = Arc::new(PanelTries::default());
    tries.begin(Instant::now());
    let r = Rig::with_tries(Box::new(dev), settings, BTreeMap::new(), env(), Some(Arc::clone(&tries)));
    (r, tries)
}

/// The panel's clock and the worker's, together.
struct Clocks {
    bus: MockBus,
    at: u64,
}

impl Clocks {
    /// Looks every second for `secs`; when the live mode was entered, in seconds.
    fn run(&mut self, r: &mut Rig, secs: u64) -> Vec<u64> {
        let mut entered = Vec::new();
        for _ in 0..secs {
            let before = enters(&self.bus);
            r.tick(self.at * 1000);
            if enters(&self.bus) > before {
                entered.push(self.at);
            }
            self.bus.clock().sleep(ms(1000));
            self.at += 1;
        }
        entered
    }
}

/// Pictures fail each time: ten tries, never closer than the driver's floor, then not
/// a byte, also for a brightness that waits; each way of starting over brings ten more.
#[test]
fn the_asus_panel_is_sent_nothing_after_ten_tries() {
    let bus = MockBus::new();
    let (mut r, tries) = panel_rig(live_asus(&bus), LcdSettings { brightness: Some(40), ..still_dashboard() });
    bus.respond(|_| vec![]); // No picture is ever accepted.
    let mut c = Clocks { bus: bus.clone(), at: 0 };
    let entered = c.run(&mut r, 1000);
    assert_eq!(entered.len(), 10, "{entered:?}");
    assert!(entered.windows(2).all(|w| w[1] - w[0] >= 20) && entered[9] <= 900, "{entered:?}");
    assert!(tries.view().unwrap().stopped);
    assert!(r.status().live_stopped && r.shared.preview.seq().is_none());
    bus.clear_events();
    assert!(c.run(&mut r, 4000).is_empty());
    assert!(bus.hid_writes().is_empty() && bus.bulk_writes().is_empty(), "{:02x?}", bus.hid_writes());

    let now = |c: &Clocks, r: &Rig| r.t0 + ms(c.at * 1000);
    for way in ["asked", "woke", "Armoury Crate ended", "plugged in"] {
        let from = c.at;
        let at = now(&c, &r);
        match way {
            "asked" => tries.again(at),
            "woke" => {
                tries.again(at);
                assert!(r.w.woke(at));
            }
            "plugged in" => assert!(tries.plugged(at)),
            _ => {
                tries.armoury(true, at);
                tries.armoury(false, at);
            }
        }
        let entered = c.run(&mut r, 1000);
        assert_eq!((entered.len(), entered[0]), (10, from), "{way}: {entered:?}");
        bus.clear_events();
        assert!(c.run(&mut r, 1000).is_empty() && bus.hid_writes().is_empty(), "{way}");
    }
}

/// The user asks right after a failure, or the PC wakes then: the least pause holds,
/// for everything sent. A picture that runs well ends the count.
#[test]
fn the_asus_panel_is_never_tried_too_soon() {
    let bus = MockBus::new();
    let (mut r, tries) = panel_rig(live_asus(&bus), still_dashboard());
    let mut c = Clocks { bus: bus.clone(), at: 0 };
    assert_eq!(c.run(&mut r, 1), [0]);
    assert_eq!(tries.view(), None);
    // 100 s of the same picture, then it fails.
    c.run(&mut r, 100);
    bus.respond(|_| vec![]);
    let failed = loop {
        c.run(&mut r, 1);
        if tries.in_trouble() {
            break c.at - 1;
        }
    };
    assert_eq!(tries.view().unwrap().count, 1, "it had run well: none so far");
    bus.clear_events();
    let at = r.t0 + ms((failed + 5) * 1000);
    tries.again(at);
    assert!(r.w.woke(at));
    c.run(&mut r, 19);
    assert!(bus.hid_writes().is_empty(), "{:02x?}", bus.hid_writes());
    let entered = c.run(&mut r, 3);
    assert_eq!(entered, [failed + 20]);
    assert_eq!(bus.hid_writes()[0][1], 0xDC, "started afresh first");
}

/// Another mode chosen meanwhile is tried anew, and works.
#[test]
fn another_mode_chosen_for_a_stopped_asus_panel_is_shown() {
    let bus = MockBus::new();
    let (mut r, tries) = panel_rig(live_asus(&bus), still_dashboard());
    bus.respond(|_| vec![]);
    let mut c = Clocks { bus: bus.clone(), at: 0 };
    c.run(&mut r, 1000);
    assert!(tries.view().unwrap().stopped);
    r.settings(c.at * 1000, |s| s.mode = Some(LcdModeName::Wallpaper));
    c.run(&mut r, 70);
    let st = r.status();
    assert_eq!((st.error, st.live_stopped, st.mode), (None, false, Some(LcdModeName::Wallpaper)));
    assert_eq!((tries.view(), tries.next()), (None, None));
}

/// A panel the record doesn't name never gets a live command, however often it is
/// tried, with the dashboard chosen.
#[test]
fn an_unrecorded_asus_panel_never_gets_a_live_command() {
    let bus = MockBus::new();
    let (mut r, tries) = panel_rig(live_asus(&bus).with_patched_firmware(false), still_dashboard());
    let mut c = Clocks { bus: bus.clone(), at: 0 };
    for _ in 0..3 {
        bus.fail_hid_writes(1, candela_lcd::transport::mock::Fail::Timeout);
        r.w.applied = None;
        c.run(&mut r, 1);
        assert!(tries.in_trouble());
        c.run(&mut r, 300);
        tries.again(r.t0 + ms(c.at * 1000));
    }
    assert!(!bus.hid_writes().is_empty() && bus.bulk_writes().is_empty());
    assert!(!bus.hid_writes().iter().any(|p| p[1] == 0x7F || (p[1] == 0x51 && p[2] == 0x20)));
}

/// The dashboard is chosen, and the record doesn't have the panel: it shows its own
/// hardware monitor, but the status says why and the log has it once. The live mode is
/// not sent.
#[test]
fn a_dashboard_the_panel_cannot_show_is_said_once() {
    let bus = MockBus::new();
    let dashboard = LcdSettings { mode: Some(LcdModeName::Dashboard), ..Default::default() };
    let (mut r, log) = warnings(|| {
        let mut r = Rig::new(Box::new(live_asus(&bus).with_patched_firmware(false)), dashboard);
        for t in (0..5000).step_by(500) {
            r.tick(t);
        }
        r.settings(5000, |s| s.brightness = Some(50));
        r.tick(5000);
        r
    });
    assert_eq!(log.matches("no record of the streaming firmware").count(), 1, "{log}");
    assert!(log.contains("shows hardware_monitor instead"), "{log}");
    let st = r.status();
    assert!(st.error.unwrap_or_default().contains("no record of the streaming firmware"));
    assert_eq!(st.mode, Some(LcdModeName::HardwareMonitor));
    assert!(!bus.hid_writes().iter().any(|p| p[1] == 0x7F || (p[1] == 0x51 && p[2] == 0x20)));
    // After a sleep it still stands; another choice ends it.
    assert!(r.w.woke(r.t0 + ms(6000)));
    r.tick(6000);
    assert!(r.status().error.is_some());
    r.settings(7000, |s| s.mode = Some(LcdModeName::Wallpaper));
    r.tick(7000);
    assert_eq!(r.status().error, None);
}

/// The driver believes it is live through a sleep, but the panel may have restarted:
/// the live mode is entered again and the whole picture goes out.
#[test]
fn after_a_sleep_the_asus_panel_is_put_in_the_live_mode_again() {
    let bus = MockBus::new();
    let mut r = Rig::new(Box::new(live_asus(&bus)), still_dashboard());
    r.tick(0);
    assert_eq!(bus.bulk_writes().len(), 1);
    bus.clear_events();
    assert!(r.w.woke(r.t0 + ms(5000)));
    r.tick(5000);
    let entered = bus.hid_writes().iter().filter(|p| p[..3] == [0xEC, 0x51, 0x20]).count();
    assert_eq!((entered, bus.bulk_writes().len()), (1, 1));
}

/// A dashboard on which nothing ever changes.
fn still_dashboard() -> LcdSettings {
    LcdSettings {
        mode: Some(LcdModeName::Dashboard),
        layout: Some(json!({ "background": { "type": "solid", "color": "#102030" }, "elements": [] })),
        ..Default::default()
    }
}

/// On an OLED panel a still dashboard moves on by a pixel every few minutes and
/// dims after half an hour unchanged; somebody at the PC or another layout ends
/// the dimming at once. Other screens get it only when it is turned on.
#[test]
fn a_still_dashboard_on_an_oled_moves_and_dims_against_burn_in() {
    let min = |m: u64| m * 60_000;
    let fake = FakeLcd::aio("a").oled();
    let h = fake.handle.clone();
    let mut r = Rig::new(Box::new(fake), still_dashboard());
    let plain = FakeLcd::aio("b");
    let hp = plain.handle.clone();
    let mut other = Rig::new(Box::new(plain), still_dashboard());
    r.tick(0);
    other.tick(0);
    // The preview is the picture as drawn; the screen has it moved.
    let drawn = r.shared.preview.frame().unwrap();
    let first = h.shown().unwrap();
    assert!(first == drawn.moved(NUDGES[0].0, NUDGES[0].1));
    let px = |f: &Frame| f.pixel(10, 10).unwrap();
    // One picture until the first step, then one more for each step.
    for t in (1000..=min(3) - 1000).step_by(1000) {
        r.tick(t);
    }
    assert_eq!(h.frames(), 1);
    for t in (min(3)..=min(10)).step_by(1000) {
        r.tick(t);
        other.tick(t);
    }
    assert_eq!(h.frames(), 4, "at 3, 6 and 9 minutes");
    assert_eq!(hp.frames(), 1, "a screen that isn't an OLED stays as it is");
    let at_9 = h.shown().unwrap();
    assert!(at_9 == drawn.moved(NUDGES[3].0, NUDGES[3].1), "moved on, the same size");
    assert_eq!(px(&at_9), px(&first), "not dimmed yet");
    // Half an hour unchanged: dimmed, and moved on.
    for t in (min(10)..=min(31)).step_by(10_000) {
        r.tick(t);
    }
    let dim = h.shown().unwrap();
    assert!(px(&dim)[2] < px(&first)[2], "dimmed: {:?} after {:?}", px(&dim), px(&first));
    // Somebody comes to the PC: bright again at once.
    super::super::touched();
    r.tick(min(31) + 1000);
    assert_eq!(px(&h.shown().unwrap()), px(&first));
    // Turned off: the picture as drawn.
    r.settings(min(32), |s| s.burn_in = Some(false));
    r.tick(min(32) + 1000);
    assert!(h.shown().unwrap() == *drawn);
    // Turned on for a screen that isn't an OLED (a dashboard window, say).
    other.settings(min(32), |s| s.burn_in = Some(true));
    other.tick(min(33));
    assert!(hp.shown().unwrap() == drawn.moved(NUDGES[11].0, NUDGES[11].1));
}

#[test]
fn the_care_against_burn_in_loops_within_two_pixels_and_dims_after_half_an_hour() {
    let at = |m: u64, unchanged: u64| Care::at(Duration::from_secs(m * 60), Duration::from_secs(unchanged * 60));
    assert_eq!(at(0, 0), Care { nudge: (0, -2), dim: false });
    assert_eq!(at(3, 0).nudge, (1, -2));
    assert_eq!(at(48, 0).nudge, (0, -2), "round the loop in 48 minutes");
    assert!(NUDGES.iter().all(|&(x, y)| x.abs() <= 2 && y.abs() <= 2));
    // Each step is a pixel from the one before.
    for i in 0..NUDGES.len() {
        let (a, b) = (NUDGES[i], NUDGES[(i + 1) % NUDGES.len()]);
        assert_eq!((a.0 - b.0).abs() + (a.1 - b.1).abs(), 1, "{a:?} to {b:?}");
    }
    assert!(!at(60, 29).dim && at(60, 30).dim);
}

/// A still picture follows a new brightness and a new rotation at once: the
/// picture again (on the ASUS panel it carries the brightness; Lian Li's screens
/// only remember a rotation), at the screen's pace, not one more per change.
#[test]
fn a_still_picture_follows_a_new_brightness_and_rotation_at_once() {
    let fake = FakeLcd::aio("a");
    let h = fake.handle.clone();
    let mut r = Rig::new(Box::new(fake), LcdSettings { brightness: Some(80), ..still_dashboard() });
    for t in (0..=3000).step_by(100) {
        r.tick(t);
    }
    assert_eq!(h.frames(), 1);
    r.settings(3100, |s| s.brightness = Some(40));
    for t in (3100..=6000).step_by(100) {
        r.tick(t);
    }
    assert_eq!(h.frames(), 2, "once after the new brightness");
    let (tx, rx) = mpsc::channel();
    r.w.handle(Command::SetOption { key: "rotation".into(), value: json!("90"), reset: false, reply: tx });
    rx.recv().unwrap().unwrap();
    for t in (6100..=9000).step_by(100) {
        r.tick(t);
    }
    assert_eq!(h.frames(), 3, "once after the new rotation");
}

/// A picture that stands is sent to the ASUS panel again now and then, so one that
/// left the live mode by itself is noticed; to other screens it isn't.
#[test]
fn an_unchanged_picture_goes_to_the_asus_panel_again_now_and_then() {
    let bus = MockBus::new();
    let mut r = Rig::new(Box::new(live_asus(&bus)), still_dashboard());
    let fake = FakeLcd::aio("a");
    let h = fake.handle.clone();
    let mut other = Rig::new(Box::new(fake), still_dashboard());
    for t in (0..=29_000).step_by(1000) {
        r.tick(t);
        other.tick(t);
    }
    assert_eq!(bus.bulk_writes().len(), 1, "once until then");
    for t in (30_000..=61_000).step_by(1000) {
        r.tick(t);
        other.tick(t);
    }
    assert_eq!(bus.bulk_writes().len(), 3, "after 30 s and 60 s");
    assert_eq!(h.frames(), 1);
    // The panel has left the live mode and answers nothing: noticed.
    bus.respond(|_| vec![]);
    r.tick(90_000);
    assert!(r.status().live_stopped);
}

/// A live mode that can't be entered at all stands in the status between the tries.
#[test]
fn a_switch_that_fails_stands_in_the_status_until_it_works() {
    let bus = MockBus::new();
    let mut r = Rig::new(Box::new(live_asus(&bus)), still_dashboard());
    bus.fail_hid_writes(1, candela_lcd::transport::mock::Fail::Timeout);
    r.tick(0);
    r.tick(1000);
    assert!(r.status().error.is_some(), "also while nothing is tried");
    assert!(bus.bulk_writes().is_empty());
    r.tick(4000);
    assert_eq!(r.status().error, None);
    assert_eq!(bus.bulk_writes().len(), 1);
}

/// The same warning again and again is logged once, then as a reminder only.
#[test]
fn a_repeated_error_is_logged_once() {
    let dev = FakeLcd::aio("a");
    let h = dev.handle.clone();
    let mut r = Rig::new(Box::new(dev), LcdSettings::default());
    r.tick(0);
    let ((), log) = warnings(|| {
        for t in 1..=4u64 {
            h.brightness_failures.store(1, std::sync::atomic::Ordering::SeqCst);
            r.settings(t * 4000, |s| s.brightness = Some(10 + t as u8));
            r.tick(t * 4000);
            r.tick(t * 4000 + 1000);
        }
    });
    assert_eq!(log.matches("brightness write failed").count(), 1, "{log}");
    assert!(r.w.warned.is_some());
}

/* ───────────── The lighting's colours ───────────── */

/// An engine with one device of 8 LEDs, lit by `effect`.
fn lit_engine(effect: serde_json::Value) -> candela_core::Engine {
    use candela_core::{Calibration, DeviceKind, EngineDevice, OutputMode, Placement, ZoneInfo, ZoneLayout};
    let mut e = candela_core::Engine::new();
    e.set_devices(vec![EngineDevice {
        id: "cooler".into(),
        kind: DeviceKind::Cooler,
        zones: vec![ZoneInfo::new("Ring", 8, ZoneLayout::Linear)],
        placement: Placement::default(),
        parts: Vec::new(),
        output: OutputMode::Live { max_fps: 60.0 },
        calibration: Calibration::default(),
        reactions: true,
    }]);
    e.set_scene(serde_json::from_value(json!({ "layers": [{ "effect": effect }] })).unwrap()).unwrap();
    e
}

/// The render loop's part at `at` ms: a frame of `e`, and the lights taken for the
/// screens that want them, if due. (The worker's clock starts a moment after the
/// rig's, so the tests tick in the middle of a frame: 150 ms for the one due at 100.)
fn lights_at(r: &Rig, e: &mut candela_core::Engine, at: u64) {
    e.render(at as f64 / 1000.0, 0.01, &Default::default());
    let now = r.t0 + ms(at);
    if r.env.lighting.due(now) {
        r.env.lighting.take(e, &|_| None, &[], now);
    }
}

/// A bar filled all the way, in the accent, over the whole middle of the screen.
fn lit_bar(from: &str) -> LcdSettings {
    LcdSettings {
        mode: Some(LcdModeName::Dashboard),
        layout: Some(json!({ "smoothing_ms": 0, "background": { "type": "solid", "color": "#0b0f17" },
            "elements": [ { "type": "bar", "value": "v", "rect": [0, 0.3, 1, 0.4], "rounding": 0 } ] })),
        lighting: Some(super::super::lighting::LcdLighting { from: from.into(), background: false }),
        ..Default::default()
    }
}

fn middle(r: &Rig) -> [u8; 3] {
    r.shared.preview.frame().unwrap().pixel(32, 32).unwrap()
}

#[test]
fn a_dashboard_takes_its_colours_from_its_devices_lights() {
    let dev = FakeLcd::aio("a");
    let mut r = Rig::new(Box::new(dev), lit_bar("own"));
    r.env.lighting.set_owners([(r.w.info.id.clone(), "cooler".to_string())]);
    r.signal("v", 100.0);
    let mut e = lit_engine(json!({ "type": "solid", "color": "#ff0000" }));
    r.tick(0);
    let own = middle(&r);
    assert!(own[2] > own[0], "the layout's own accent before the lights came: {own:?}");
    lights_at(&r, &mut e, 10);
    r.tick(150);
    let red = middle(&r);
    assert!(red[0] > 200 && red[1] < 120 && red[2] < 120, "red: {red:?}");
    let status = r.status().lighting.expect("the status says it");
    assert_eq!(status.from, "cooler");
    assert_eq!(status.amount, 1.0);
    // A sudden change of colour shows at the next picture.
    e.set_scene(serde_json::from_value(json!({ "layers": [{ "effect": { "type": "solid", "color": "#0000ff" } }] })).unwrap()).unwrap();
    lights_at(&r, &mut e, 200);
    r.tick(250);
    let blue = middle(&r);
    assert!(blue[2] > blue[0] + 80, "blue: {blue:?}");
}

#[test]
fn still_lights_draw_nothing_more_and_moving_ones_no_faster_than_the_screen() {
    let dev = FakeLcd::aio("a");
    let h = dev.handle.clone();
    let mut r = Rig::new(Box::new(dev), LcdSettings { fps: Some(10.0), ..lit_bar("all") });
    r.signal("v", 100.0);
    let mut e = lit_engine(json!({ "type": "solid", "color": "#00ff00" }));
    for at in (0..=1000).step_by(10) {
        lights_at(&r, &mut e, at);
        r.tick(at);
    }
    let still = h.frames();
    for at in (1010..=3000).step_by(10) {
        lights_at(&r, &mut e, at);
        r.tick(at);
    }
    assert_eq!(h.frames(), still, "still lights: nothing drawn");
    e.set_scene(serde_json::from_value(json!({ "layers": [{ "effect": { "type": "rainbow_wave" } }] })).unwrap()).unwrap();
    for at in (3010..=5000).step_by(10) {
        lights_at(&r, &mut e, at);
        r.tick(at);
    }
    let moving = h.frames() - still;
    assert!(moving >= 10, "a rainbow moves the colours: {moving} pictures in 2 s");
    assert!(moving <= 21, "at most the screen's 10 a second: {moving} in 2 s");
}

#[test]
fn a_fast_screen_takes_new_colours_at_most_every_second_picture() {
    let dev = FakeLcd::aio("a");
    let h = dev.handle.clone();
    let mut r = Rig::new(Box::new(dev), LcdSettings { fps: Some(30.0), ..lit_bar("all") });
    r.signal("v", 100.0);
    let mut e = lit_engine(json!({ "type": "rainbow_wave" }));
    for at in (0..=1000).step_by(5) {
        lights_at(&r, &mut e, at);
        r.tick(at);
    }
    let before = h.frames();
    for at in (1005..=3000).step_by(5) {
        lights_at(&r, &mut e, at);
        r.tick(at);
    }
    let moving = h.frames() - before;
    assert!((20..=33).contains(&moving), "{moving} pictures in 2 s, for colours alone");
}

#[test]
fn without_the_setting_no_lights_are_asked_for() {
    let dev = FakeLcd::aio("a");
    let mut r = Rig::new(Box::new(dev), LcdSettings { lighting: None, ..lit_bar("all") });
    r.signal("v", 100.0);
    let mut e = lit_engine(json!({ "type": "solid", "color": "#00ff00" }));
    for at in (0..=500).step_by(50) {
        lights_at(&r, &mut e, at);
        r.tick(at);
    }
    assert!(!r.env.lighting.due(r.t0 + ms(600)), "nobody wants them");
    assert!(r.status().lighting.is_none());
}

#[test]
fn turning_it_off_brings_the_layouts_colours_back_and_stops_asking() {
    let dev = FakeLcd::aio("a");
    let mut r = Rig::new(Box::new(dev), lit_bar("all"));
    r.signal("v", 100.0);
    r.tick(0);
    let own = middle(&r);
    let mut e = lit_engine(json!({ "type": "solid", "color": "#ff8000" }));
    lights_at(&r, &mut e, 10);
    r.tick(150);
    assert_ne!(middle(&r), own);
    r.settings(160, |s| s.lighting = None);
    r.tick(260);
    assert_eq!(middle(&r), own);
    assert_eq!(r.env.lighting.asking(), 0);
}

#[test]
fn the_lights_can_be_the_background() {
    let dev = FakeLcd::aio("a");
    let settings = LcdSettings {
        lighting: Some(super::super::lighting::LcdLighting { from: "all".into(), background: true }),
        ..lit_bar("all")
    };
    let mut r = Rig::new(Box::new(dev), settings);
    r.signal("v", 100.0);
    let mut e = lit_engine(json!({ "type": "solid", "color": "#ff0000" }));
    r.tick(0);
    lights_at(&r, &mut e, 10);
    r.tick(150);
    let corner = r.shared.preview.frame().unwrap().pixel(2, 2).unwrap();
    assert!(corner[0] > corner[2] + 15, "a dim red behind: {corner:?}");
    assert!(r.status().lighting.unwrap().backdrop.is_some());
}

#[test]
fn still_lights_become_the_background_when_it_is_turned_on() {
    let dev = FakeLcd::aio("a");
    let mut r = Rig::new(Box::new(dev), lit_bar("all"));
    r.signal("v", 100.0);
    let mut e = lit_engine(json!({ "type": "solid", "color": "#ff0000" }));
    r.tick(0);
    lights_at(&r, &mut e, 10);
    r.tick(150);
    assert!(r.status().lighting.unwrap().backdrop.is_none());
    r.settings(160, |s| s.lighting.as_mut().unwrap().background = true);
    lights_at(&r, &mut e, 200);
    r.tick(260);
    let corner = r.shared.preview.frame().unwrap().pixel(2, 2).unwrap();
    assert!(corner[0] > corner[2] + 15, "a dim red behind: {corner:?}");
    r.settings(300, |s| s.lighting.as_mut().unwrap().background = false);
    r.tick(460);
    assert!(r.status().lighting.unwrap().backdrop.is_none());
}
