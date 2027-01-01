//! The setting, and the lights the render loop takes for the screens that want them.

use super::*;
use candela_core::{Calibration, DeviceKind, EngineDevice, OutputMode, Placement, SceneSpec, ZoneInfo, ZoneLayout};
use serde_json::json;

fn device(id: &str, leds: usize) -> EngineDevice {
    EngineDevice {
        id: id.into(),
        kind: DeviceKind::LedStrip,
        zones: vec![ZoneInfo::new("z", leds, ZoneLayout::Linear)],
        placement: Placement::default(),
        parts: Vec::new(),
        output: OutputMode::Live { max_fps: 60.0 },
        calibration: Calibration::default(),
        reactions: true,
    }
}

fn scene(effect: serde_json::Value) -> SceneSpec {
    serde_json::from_value(json!({ "layers": [{ "effect": effect }] })).unwrap()
}

/// An engine with two devices, "cooler" (8 LEDs) and "strip" (30), lit by `effect`,
/// drawn once.
fn engine(effect: serde_json::Value) -> Engine {
    let mut e = Engine::new();
    e.set_devices(vec![device("cooler", 8), device("strip", 30)]);
    e.set_scene(scene(effect)).unwrap();
    e.render(0.0, 0.0, &Default::default());
    e
}

fn red() -> serde_json::Value {
    json!({ "type": "solid", "color": "#ff0000" })
}

const NONE: &dyn Fn(usize) -> Option<Rgb> = &|_| None;

/// A tap whose screen "lcd" belongs to the device "cooler".
fn tap() -> LightingTap {
    let tap = LightingTap::default();
    tap.set_owners([("lcd".to_string(), "cooler".to_string())]);
    tap
}

#[test]
fn the_setting_takes_own_all_or_a_device_and_refuses_the_rest() {
    assert_eq!(parse(&json!(null)), Ok(None));
    assert_eq!(parse(&json!({})), Ok(Some(LcdLighting::default())));
    assert_eq!(
        parse(&json!({ "from": "all", "background": true })),
        Ok(Some(LcdLighting { from: "all".into(), background: true }))
    );
    assert_eq!(parse(&json!({ "from": " strip " })).unwrap().unwrap().from, "strip");
    for bad in [json!(3), json!({ "from": "" }), json!({ "from": 4 }), json!({ "background": "yes" }), json!({ "colour": "red" })] {
        assert!(parse(&bad).is_err(), "{bad}");
    }
    assert!(parse(&json!({ "from": "x".repeat(MAX_FROM + 1) })).is_err());
    // Saved without what is the default.
    assert_eq!(serde_json::to_value(LcdLighting::default()).unwrap(), json!({ "from": "own" }));
}

#[test]
fn nothing_is_taken_while_no_screen_wants_it() {
    let tap = tap();
    let now = Instant::now();
    assert!(!tap.due(now));
    let e = engine(red());
    tap.take(&e, NONE, &[], now);
    assert!(lock(&tap.taken).is_empty());
}

#[test]
fn a_screen_gets_its_own_devices_lights_before_brightness() {
    let tap = tap();
    let now = Instant::now();
    assert!(tap.want("lcd", "own", now).is_none(), "nothing taken yet");
    let mut e = engine(red());
    e.set_master_brightness(0.3);
    e.render(0.1, 0.1, &Default::default());
    assert!(tap.due(now));
    tap.take(&e, NONE, &[], now);
    let lights = tap.want("lcd", "own", now).unwrap();
    assert_eq!(lights.source, Source::Device("cooler".into()));
    assert_eq!(lights.lights.len(), 8);
    assert!(!lights.dark);
    // Red at full strength, whatever the brightness.
    assert!(lights.lights.iter().all(|l| l.rgb[0] > 0.99 && l.rgb[1] < 0.01));
}

#[test]
fn an_unknown_device_counts_as_own_and_no_own_device_as_all() {
    let tap = tap();
    let now = Instant::now();
    let e = engine(red());
    tap.want("lcd", "a-device-of-another-pc", now);
    tap.want("other", "own", now);
    tap.want("third", "strip", now);
    tap.take(&e, NONE, &[], now);
    assert_eq!(tap.want("lcd", "a-device-of-another-pc", now).unwrap().source, Source::Device("cooler".into()));
    let all = tap.want("other", "own", now).unwrap();
    assert_eq!(all.source, Source::All);
    assert_eq!(all.lights.len(), 38);
    assert_eq!(tap.want("third", "strip", now).unwrap().source, Source::Device("strip".into()));
}

#[test]
fn still_lights_are_handed_on_as_they_were_and_moving_ones_anew() {
    let tap = tap();
    let mut now = Instant::now();
    let mut e = engine(red());
    tap.want("lcd", "all", now);
    tap.take(&e, NONE, &[], now);
    let first = tap.want("lcd", "all", now).unwrap();
    now += EVERY;
    e.render(0.1, 0.1, &Default::default());
    tap.take(&e, NONE, &[], now);
    assert_eq!(tap.want("lcd", "all", now).unwrap().seq, first.seq, "the same lights: nothing new");
    e.set_scene(scene(json!({ "type": "rainbow_wave" }))).unwrap();
    let mut seqs = vec![first.seq];
    for i in 1..5 {
        now += EVERY;
        e.render(0.1 + f64::from(i) * 0.066, 0.066, &Default::default());
        tap.take(&e, NONE, &[], now);
        seqs.push(tap.want("lcd", "all", now).unwrap().seq);
    }
    seqs.dedup();
    assert_eq!(seqs.len(), 5, "a moving rainbow is new every time: {seqs:?}");
}

#[test]
fn at_most_fifteen_times_a_second() {
    let tap = tap();
    let now = Instant::now();
    tap.want("lcd", "own", now);
    // The first ask is taken at once.
    assert!(tap.due(now));
    assert!(!tap.due(now + Duration::from_millis(30)));
    assert!(tap.due(now + EVERY));
}

#[test]
fn lights_off_are_dark_and_so_is_a_device_at_zero() {
    let tap = tap();
    let now = Instant::now();
    let mut e = engine(red());
    e.set_master_brightness(0.0);
    e.render(0.1, 0.1, &Default::default());
    tap.want("lcd", "own", now);
    tap.take(&e, NONE, &[], now);
    assert!(tap.want("lcd", "own", now).unwrap().dark);
    let mut e = Engine::new();
    let mut cooler = device("cooler", 8);
    cooler.calibration.brightness = 0.0;
    e.set_devices(vec![cooler, device("strip", 30)]);
    e.set_scene(scene(red())).unwrap();
    e.render(0.0, 0.0, &Default::default());
    tap.take(&e, NONE, &[], now + EVERY);
    assert!(tap.want("lcd", "own", now).unwrap().dark);
}

#[test]
fn a_device_with_one_colour_of_its_own_gives_that_colour() {
    let tap = tap();
    let now = Instant::now();
    let e = engine(red());
    tap.want("lcd", "own", now);
    tap.take(&e, &|i| (i == 0).then_some(Rgb::new(0, 0, 255)), &[], now);
    let lights = tap.want("lcd", "own", now).unwrap();
    assert!(lights.lights.iter().all(|l| l.rgb == [0.0, 0.0, 1.0]));
}

#[test]
fn a_held_device_keeps_the_lights_it_had() {
    let tap = tap();
    let mut now = Instant::now();
    let mut e = engine(red());
    tap.want("lcd", "own", now);
    tap.take(&e, NONE, &[], now);
    let before = tap.want("lcd", "own", now).unwrap();
    e.set_scene(scene(json!({ "type": "solid", "color": "#00ff00" }))).unwrap();
    e.render(0.2, 0.1, &Default::default());
    now += EVERY;
    tap.take(&e, NONE, &["cooler".to_string()], now);
    assert_eq!(tap.want("lcd", "own", now).unwrap().seq, before.seq, "held: as it was");
    now += EVERY;
    tap.take(&e, NONE, &[], now);
    assert_ne!(tap.want("lcd", "own", now).unwrap().seq, before.seq, "the game is over: green");
}

#[test]
fn a_screen_that_stops_asking_is_forgotten() {
    let tap = tap();
    let now = Instant::now();
    let e = engine(red());
    tap.want("lcd", "own", now);
    tap.take(&e, NONE, &[], now);
    tap.take(&e, NONE, &[], now + WANT_FOR + Duration::from_millis(1));
    assert!(!tap.any.load(Ordering::Acquire));
    assert!(lock(&tap.taken).is_empty());
    assert!(!tap.due(now + WANT_FOR * 2));
    tap.want("lcd", "own", now);
    tap.unwant("lcd");
    assert!(lock(&tap.wants).is_empty());
}

#[test]
fn a_new_ask_wakes_the_resting_render_loop() {
    let tap = tap();
    let wake = Arc::new(crate::render::Wake::default());
    let _ = tap.wake.set(Arc::clone(&wake));
    wake.clear();
    let now = Instant::now();
    tap.want("lcd", "own", now);
    assert!(wake.wait(Duration::from_millis(10)), "woken");
    wake.clear();
    tap.want("lcd", "own", now);
    assert!(!wake.wait(Duration::from_millis(10)), "the same ask again doesn't");
    tap.want("lcd", "all", now);
    assert!(wake.wait(Duration::from_millis(10)), "another one does");
}

#[test]
fn many_lights_are_thinned_out_evenly() {
    let mut e = Engine::new();
    e.set_devices(vec![device("a", 600), device("b", 400)]);
    e.set_scene(scene(red())).unwrap();
    e.render(0.0, 0.0, &Default::default());
    let (lights, dark) = lights_of(&e, &Source::All, NONE);
    assert!(!dark);
    assert!(lights.len() <= MAX_LIGHTS && lights.len() > MAX_LIGHTS / 2, "{}", lights.len());
}

/// `engine` with a layer over `strip` that copies the monitor, which is white.
fn copying(mut e: Engine) -> Engine {
    let mut s = scene(red());
    s.layers.push(serde_json::from_value(json!({ "devices": ["strip"], "effect": { "type": "screen_ambience", "smoothing_ms": 0, "unmapped": "canvas" } })).unwrap());
    e.set_scene(s).unwrap();
    let white = candela_core::screen::ScreenFrame::new(0, 1, 4, 4, vec![[1.0; 3]; 16]);
    e.set_screen_frame(Some(Arc::new(white)));
    e.render(0.1, 0.016, &Default::default());
    e
}

#[test]
fn lights_that_copy_the_monitor_are_marked() {
    let mut e = copying(engine(red()));
    let tap = tap();
    let now = Instant::now();
    tap.want("lcd", "strip", now);
    tap.want("other", "cooler", now);
    tap.want("third", "all", now);
    tap.take(&e, NONE, &[], now);
    let of_screen = |screen: &str, from: &str| tap.want(screen, from, now).unwrap().of_screen;
    assert!(of_screen("lcd", "strip") && of_screen("third", "all"));
    assert!(!of_screen("other", "cooler"), "its lights show none of it");
    // The same lights from a layer of its own: nothing but the mark changes.
    let seq = tap.want("lcd", "strip", now).unwrap().seq;
    let white = scene(json!({ "type": "solid", "color": "#ffffff" }));
    e.set_scene(white).unwrap();
    e.render(0.2, 0.016, &Default::default());
    tap.take(&e, NONE, &[], now);
    let after = tap.want("lcd", "strip", now).unwrap();
    assert!(!after.of_screen && after.seq != seq);
}

#[test]
fn a_screen_shows_the_monitors_colours_a_moment_after_the_lights_changed() {
    let env = crate::lcd::testing::env();
    let setting = LcdLighting { from: "strip".into(), background: true };
    let (now, size) = (Instant::now(), (480, 480));
    let mut lit = ScreenLighting::default();
    let at = |lit: &mut ScreenLighting, ms: u64| lit.at(&env, "lcd", Some(&setting), size, now, Duration::from_millis(ms));
    assert!(at(&mut lit, 0).is_none() && !lit.of_screen(), "no lights yet");
    let mut e = copying(engine(red()));
    env.lighting.take(&e, NONE, &[], now);
    assert!(at(&mut lit, 100).is_some() && lit.of_screen());
    assert!(at(&mut lit, 5000).is_some() && lit.of_screen(), "as long as they do");
    e.set_scene(scene(red())).unwrap();
    e.render(0.3, 0.016, &Default::default());
    env.lighting.take(&e, NONE, &[], now);
    assert!(at(&mut lit, 5100).is_some() && lit.of_screen(), "the glide still has them");
    assert!(at(&mut lit, 6200).is_some() && !lit.of_screen(), "gone");
    // Dark while it copies the monitor: the background is kept, and so is the mark.
    env.lighting.take(&copying(engine(red())), NONE, &[], now);
    assert!(at(&mut lit, 6300).is_some() && lit.of_screen());
    lit.at(&env, "lcd", None, size, now, Duration::from_millis(6400));
    assert!(!lit.of_screen(), "its own colours");
}
