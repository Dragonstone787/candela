use super::*;
use serde_json::json;

fn cell(x: f32, y: f32) -> Cell {
    Cell { x, y, edge: false, place: Place::Keys, seed: 7 }
}

fn one(motion: Motion, duration_ms: u32) -> Animation {
    Animation::of(duration_ms, Track::new(motion))
}

fn light(device: &str, at: [f32; 2]) -> Light<'_> {
    Light { at, canvas: at, place: Place::Keys, seed: 0, device, kind: Some(DeviceKind::Keyboard), key: None, led: 0 }
}

#[test]
fn what_is_left_at_its_default_is_left_out_of_the_json() {
    let a = one(Motion::Still, 1000);
    assert_eq!(serde_json::to_value(&a).unwrap(), json!({ "duration_ms": 1000, "tracks": [{ "motion": "still" }] }));
    let full = json!({ "duration_ms": 1200, "pause_ms": 300, "tracks": [{
        "motion": "wave", "colors": ["#ff2200", "#ffaa00"], "area": [{ "keys": ["KeyW"] }, {}], "fit": "canvas",
        "start_ms": 100, "length_ms": 900, "runs": 2.0, "fade_in_ms": 50, "fade_out_ms": 60, "angle": 90.0,
        "size": 0.4, "softness": 0.2, "origin": [0.1, 0.9], "opacity": 0.5, "blend": "add" }] });
    let a: Animation = serde_json::from_value(full.clone()).unwrap();
    assert_eq!(a.tracks[0].area.as_ref().unwrap()[1], AreaPart::default());
    a.validate().unwrap();
    let back: serde_json::Value = serde_json::from_str(&serde_json::to_string(&a).unwrap()).unwrap();
    assert_eq!(back, full);
}

#[test]
fn the_contracts_area_reads() {
    let area: Area = serde_json::from_value(json!([
        { "keys": ["KeyW", "KeyA", "KeyS", "KeyD"] }, { "kinds": ["fan", "cooler"] },
        { "devices": ["asus-mouse:0b05:1"], "leds": [[0, 3]] }, { "kinds": ["keyboard"], "box": [0, 0, 0.5, 1] }
    ]))
    .unwrap();
    area::validate(&area).unwrap();
    assert_eq!(area[3].bounds, Some([0.0, 0.0, 0.5, 1.0]));
    assert!(serde_json::from_value::<Area>(json!([{ "kinds": ["toaster"] }])).is_err());
}

#[test]
fn what_is_out_of_bounds_is_refused_in_words() {
    let bad = |f: &dyn Fn(&mut Animation)| {
        let mut a = one(Motion::Ring, 1000);
        f(&mut a);
        a.validate().unwrap_err()
    };
    assert!(bad(&|a| a.duration_ms = 50).contains("100 to 20000"));
    assert!(bad(&|a| a.pause_ms = 10_001).contains("pause"));
    assert!(bad(&|a| a.tracks.clear()).contains("1 to 8 tracks"));
    assert!(bad(&|a| a.tracks = vec![Track::new(Motion::Ring); 9]).contains("1 to 8 tracks"));
    assert!(bad(&|a| a.tracks[0].colors = vec![Rgb::WHITE; 9]).contains("9 colours"));
    assert!(bad(&|a| a.tracks[0].runs = 60.0).contains("runs"));
    assert!(bad(&|a| a.tracks[0].size = Some(0.0)).contains("size"));
    assert!(bad(&|a| a.tracks[0].softness = Some(1.5)).contains("softness"));
    assert!(bad(&|a| a.tracks[0].opacity = f32::NAN).contains("opacity"));
    assert!(bad(&|a| a.tracks[0].start_ms = 1000).contains("after the round"));
    assert!(bad(&|a| a.tracks[0].area = Some(vec![])).contains("1 to 16 parts"));
    let leds = AreaPart { leds: Some(vec![[0, 3]]), ..AreaPart::default() };
    assert!(bad(&|a| a.tracks[0].area = Some(vec![leds.clone()])).contains("exactly one device"));
    let outside = AreaPart { bounds: Some([0.5, 0.0, 0.2, 1.0]), ..AreaPart::default() };
    assert!(bad(&|a| a.tracks[0].area = Some(vec![outside.clone()])).contains("box"));
    assert!(bad(&|a| a.tracks[0].area = Some(vec![leds.clone(); 17])).contains("1 to 16 parts"));
}

#[test]
fn once_it_is_over_it_shows_nothing_unless_held() {
    let a = Animation { pause_ms: 500, ..one(Motion::Still, 1000) };
    assert!(a.round_at(999.0, false).is_some());
    assert_eq!(a.round_at(1000.0, false), None);
    assert_eq!(a.round_at(-1.0, true), None);
    assert_eq!(a.round_at(1200.0, true), None, "the pause");
    assert_eq!(a.round_at(1600.0, true), Some((1.0, 100.0)));
    let lit = |ms| a.draw_cells(&[cell(0.5, 0.5)], ms, true)[0].1;
    assert_eq!((lit(100.0), lit(1200.0), lit(1600.0)), (1.0, 0.0, 1.0));
}

#[test]
fn a_track_shows_in_its_time_with_its_fades() {
    let mut a = one(Motion::Still, 1000);
    a.tracks[0] = Track { start_ms: 200, length_ms: Some(400), fade_in_ms: 100, fade_out_ms: 200, opacity: 0.8, ..a.tracks[0].clone() };
    let alpha = |a: &Animation, ms| a.times(&[], ms, false)[0].map_or(0.0, |t| t.alpha);
    assert_eq!(alpha(&a, 100.0), 0.0);
    assert!((alpha(&a, 250.0) - 0.4).abs() < 1e-5);
    assert!((alpha(&a, 400.0) - 0.8).abs() < 1e-5);
    assert!((alpha(&a, 500.0) - 0.4).abs() < 1e-5);
    assert_eq!(alpha(&a, 600.0), 0.0);
    // A length past the end of the round stops with the round.
    a.tracks[0].length_ms = Some(5000);
    assert!(alpha(&a, 999.0) > 0.0 && a.times(&[], 999.0, false)[0].is_some());
}

#[test]
fn a_motion_that_happens_once_starts_again_for_each_run_and_round() {
    let mut a = Animation { pause_ms: 200, ..one(Motion::Ring, 1000) };
    a.tracks[0].runs = 2.0;
    let u = |ms| a.times(&[], ms, true)[0].unwrap().u;
    assert!((u(250.0) - 0.5).abs() < 1e-5 && (u(750.0) - 0.5).abs() < 1e-5);
    assert!((u(1200.0 + 250.0) - 0.5).abs() < 1e-5, "the next round as the first");
    let t = a.times(&[], 250.0, true)[0].unwrap().t;
    assert!((t - 0.5 * Motion::Ring.info().seconds).abs() < 1e-5);
}

#[test]
fn a_motion_that_goes_on_carries_on_from_round_to_round() {
    let mut a = Animation { pause_ms: 700, ..one(Motion::Grain, 1500) };
    a.tracks[0] = Track { start_ms: 100, length_ms: Some(1000), ..a.tracks[0].clone() };
    let t = |a: &Animation, ms| a.times(&[], ms, true)[0].unwrap().t;
    let speed = Motion::Grain.info().seconds;
    assert!((t(&a, 1099.999) - speed).abs() < 1e-3);
    // The next round begins at 2200 ms and its track 100 ms later, where it left off.
    assert!((t(&a, 2300.0) - speed).abs() < 1e-3);
    a.tracks[0].runs = 1.25;
    assert!((t(&a, 2300.0) - 1.25 * speed).abs() < 1e-3, "more runs, faster");
    a.tracks[0].runs = 50.0;
    assert!((t(&a, 2300.0) - FASTEST as f32).abs() < 1e-3, "but no faster than four times its pace");
}

#[test]
fn nothing_flashes_more_than_three_times_a_second() {
    // Fifty flashes in a second are three.
    let mut a = one(Motion::Flash, 1000);
    a.tracks[0].runs = 50.0;
    let starts = (0..1000).filter(|ms| a.times(&[], f64::from(*ms), false)[0].unwrap().u < 0.002).count();
    assert_eq!(starts, 3);
    // An alarm that goes on runs no faster than one flash every 334 ms.
    let mut alarm = one(Motion::Alarm, 1000);
    alarm.tracks[0].runs = 50.0;
    let t = alarm.times(&[], 1000.0 - 1e-6, false)[0].unwrap().t;
    assert!(t <= 0.8 / 0.334 + 1e-3, "{t}");
    for m in Motion::ALL {
        let mut fast = one(*m, 100);
        fast.tracks[0].runs = 50.0;
        let lights: Vec<Cell> = (0..48).map(|i| Cell { seed: i, ..cell((i % 12) as f32 / 11.0, (i / 12) as f32 / 3.0) }).collect();
        let mean = |ms: f64| {
            let all = fast.draw_cells(&lights, ms, true);
            all.iter().map(|(c, a)| (f32::from(c.r) + f32::from(c.g) + f32::from(c.b)) * a).sum::<f32>() / 144.0
        };
        // Turns from dark to light by a tenth of full white, in five seconds held.
        let (mut low, mut high, mut flashes) = (mean(0.0), None::<f32>, 0);
        for i in 0..2500 {
            let now = mean(f64::from(i) * 2.0);
            match high {
                None if now > low + 25.5 => (flashes, high) = (flashes + 1, Some(now)),
                None => low = low.min(now),
                Some(top) if now < top - 25.5 => (low, high) = (now, None),
                Some(top) => high = Some(top.max(now)),
            }
        }
        assert!(flashes <= 15, "{m:?}: {flashes} in 5 s");
    }
}

#[test]
fn a_grid_is_fitted_to_its_cells_and_a_strip_along_itself() {
    let grid: Vec<Light> = (0..12).map(|i| light("kb", [(i % 4) as f32 * 3.0, (i / 4) as f32 * 2.0 + 10.0])).collect();
    let lights = Lights::new(&grid);
    let c = lights.fitted();
    assert!((c[0].x - 0.125).abs() < 1e-5 && (c[0].y - 1.0 / 6.0).abs() < 1e-5, "{:?}", c[0]);
    assert!((c[11].x - 0.875).abs() < 1e-5 && (c[11].y - 5.0 / 6.0).abs() < 1e-5, "{:?}", c[11]);
    assert!(c[0].edge && c[3].edge && c[8].edge);
    let strip: Vec<Light> = (0..5).map(|i| light("strip", [i as f32, 0.0])).collect();
    let lights = Lights::new(&strip);
    let s = lights.fitted();
    assert!(s.iter().all(|c| c.edge && c.x == c.y));
    assert!((s[4].x - 0.9).abs() < 1e-5);
    let single = [light("mouse", [3.0, 3.0])];
    assert_eq!((Lights::new(&single).fitted()[0].x, Lights::new(&single).fitted()[0].y), (0.5, 0.5));
}

#[test]
fn an_area_takes_the_lights_in_any_of_its_parts() {
    let mut all: Vec<Light> = (0..8).map(|i| Light { led: i, ..light("kb", [i as f32, 0.0]) }).collect();
    all[1].key = Some("KeyW");
    all.extend((0..4).map(|i| Light { kind: Some(DeviceKind::Fan), led: i, ..light("fan", [i as f32, 1.0]) }));
    let lights = Lights::new(&all);
    let parts = |json: serde_json::Value| serde_json::from_value::<Area>(json).unwrap();
    let ids = |area: &Area, fit| lights.place(fit, Some(area)).iter().map(|(i, _)| *i).collect::<Vec<_>>();
    assert_eq!(ids(&parts(json!([{ "keys": ["KeyW"] }])), Fit::Device), [1]);
    assert_eq!(ids(&parts(json!([{ "kinds": ["fan"] }, { "devices": ["kb"], "leds": [[6, 7]] }])), Fit::Device), [6, 7, 8, 9, 10, 11]);
    assert_eq!(ids(&parts(json!([{ "kinds": ["keyboard"], "box": [0, 0, 0.5, 1] }])), Fit::Device), [0, 1, 2, 3]);
    assert_eq!(ids(&parts(json!([{}])), Fit::Device).len(), 12);
    // Stretched over the area: the two LEDs are its whole picture.
    let two = lights.place(Fit::Area, Some(&parts(json!([{ "devices": ["kb"], "leds": [[6, 7]] }]))));
    assert!((two[0].1.x - 0.25).abs() < 1e-5 && (two[1].1.x - 0.75).abs() < 1e-5, "{two:?}");
    let desk = lights.place(Fit::Canvas, None);
    assert_eq!((desk[9].1.x, desk[9].1.y, desk[9].1.place), (1.0, 1.0, Place::Keys));
}

#[test]
fn tracks_lie_over_each_other_in_their_blend() {
    let mut a = one(Motion::Still, 1000);
    a.tracks[0].colors = vec![Rgb::new(200, 0, 0)];
    let mut top = Track { colors: vec![Rgb::new(0, 0, 200)], opacity: 0.5, ..Track::new(Motion::Still) };
    a.tracks.push(top.clone());
    let at = |a: &Animation| a.draw_cells(&[cell(0.5, 0.5)], 10.0, false)[0];
    assert_eq!(at(&a), (Rgb::new(100, 0, 100), 1.0));
    top.blend = BlendMode::Add;
    top.opacity = 1.0;
    a.tracks[1] = top.clone();
    assert_eq!(at(&a), (Rgb::new(200, 0, 200), 1.0));
    // Over nothing a track shows as it is, whatever its blend.
    a.tracks.remove(0);
    a.tracks[0].opacity = 0.25;
    assert_eq!(at(&a), (Rgb::new(0, 0, 200), 0.25));
}

/// Twelve lights for the website's drawing to be checked against: a keyboard of two
/// rows of four keys, and a fan of four lights.
fn fixture_lights() -> Vec<Light<'static>> {
    const KEYS: [&str; 8] = ["KeyQ", "KeyW", "KeyE", "KeyR", "KeyA", "KeyS", "KeyD", "KeyF"];
    let mut lights: Vec<Light> = (0..8u32)
        .map(|i| {
            let (row, col) = (i / 4, i % 4);
            let canvas = [0.1 + col as f32 * 0.1, 0.6 + row as f32 * 0.1];
            Light { at: [col as f32, row as f32], canvas, place: Place::Keys, seed: row * 97 + col, device: "kb", kind: Some(DeviceKind::Keyboard), key: Some(KEYS[i as usize]), led: i }
        })
        .collect();
    lights.extend((0..4u32).map(|i| {
        let a = i as f32 * std::f32::consts::FRAC_PI_2;
        let canvas = [0.8 + 0.05 * a.cos(), 0.2 + 0.05 * a.sin()];
        Light { at: [a.cos(), a.sin()], canvas, place: Place::Few, seed: i, device: "fan", kind: Some(DeviceKind::Fan), key: None, led: i }
    }));
    lights
}

/// The tracks with their fields set that the fixture draws besides every motion as it
/// comes, with the times they are drawn at and whether held.
fn fixture_cases() -> Vec<(String, serde_json::Value, bool)> {
    let one = |name: &str, duration: u32, track: serde_json::Value, held: bool| {
        (name.to_string(), json!({ "duration_ms": duration, "tracks": [track] }), held)
    };
    let mut cases = vec![
        one("wave turned", 1200, json!({ "motion": "wave", "angle": 45, "size": 0.5, "softness": 0.3, "colors": ["#ff0000", "#00ff00", "#0000ff"] }), false),
        one("chase down, more runs", 2000, json!({ "motion": "chase", "angle": 90, "runs": 2.5, "size": 0.4 }), true),
        one("ring off the middle", 1000, json!({ "motion": "ring", "origin": [0.2, 0.7], "size": 0.3, "softness": 0.4, "colors": ["#ff0000", "#0000ff"] }), false),
        one("pulse soft", 2000, json!({ "motion": "pulse", "origin": [0.7, 0.3], "softness": 0.8 }), false),
        one("rainbow back", 3000, json!({ "motion": "rainbow", "size": 0.5, "angle": 180, "colors": ["#ff0000", "#ff8000", "#ffff00", "#00ff00", "#00ffff", "#0000ff", "#8000ff", "#ff00ff"] }), true),
        one("stripes hard", 2000, json!({ "motion": "stripes", "softness": 0, "size": 0.5, "angle": 30 }), true),
        one("scanner wide", 2000, json!({ "motion": "scanner", "size": 0.6, "softness": 0.2, "colors": ["#ffffff", "#ff0000"] }), true),
        one("checker big", 2000, json!({ "motion": "checker", "size": 0.5, "softness": 0.6 }), true),
        one("wheel of three", 2000, json!({ "motion": "wheel", "angle": 30, "origin": [0.3, 0.3], "colors": ["#ff0000", "#00ff00", "#0000ff"], "size": 0.5 }), true),
        one("beam", 2000, json!({ "motion": "beam", "size": 0.4, "softness": 0.8, "origin": [0.3, 0.6] }), true),
        one("in its time", 1000, json!({ "motion": "still", "start_ms": 200, "length_ms": 500, "fade_in_ms": 100, "fade_out_ms": 150, "opacity": 0.7 }), false),
        one("two keys", 1500, json!({ "motion": "up", "area": [{ "keys": ["KeyW", "KeyS"] }], "fit": "area" }), false),
        one("the fans", 1500, json!({ "motion": "ring", "area": [{ "kinds": ["fan"] }] }), false),
        one("left half", 1500, json!({ "motion": "right", "area": [{ "kinds": ["keyboard"], "box": [0, 0, 0.5, 1] }] }), false),
        one("some LEDs", 1500, json!({ "motion": "wipe", "area": [{ "devices": ["kb"], "leds": [[2, 5]] }], "fit": "area" }), false),
        one("over the desk", 3000, json!({ "motion": "gradient", "fit": "canvas", "colors": ["#000000", "#ffffff"] }), true),
        one("the desk, turned", 1500, json!({ "motion": "wave", "fit": "canvas", "angle": 90, "size": 0.3 }), false),
        one("many flashes", 1000, json!({ "motion": "flash", "runs": 50 }), false),
        one("a fast alarm", 1000, json!({ "motion": "alarm", "runs": 20 }), true),
        one("snow with a sky", 4000, json!({ "motion": "snow", "colors": ["#ffffff", "#001030"], "size": 0.6 }), true),
        one("water turned", 4000, json!({ "motion": "water", "angle": 60, "size": 0.3 }), true),
        one("aurora small", 6000, json!({ "motion": "aurora", "size": 0.3 }), true),
        one("matrix sideways", 2000, json!({ "motion": "matrix", "angle": 270, "size": 0.8 }), true),
        one("confetti thick", 2000, json!({ "motion": "confetti", "size": 0.6 }), true),
        one("breathe in three", 3000, json!({ "motion": "breathe", "colors": ["#ff0000", "#00ff00", "#0000ff"] }), true),
        one("blink hard", 1000, json!({ "motion": "blink", "softness": 0 }), true),
        one("wipe up", 1000, json!({ "motion": "wipe", "angle": 270, "softness": 0.8 }), false),
        one("drain", 1000, json!({ "motion": "drain", "angle": 180 }), false),
        one("ring in", 1000, json!({ "motion": "ring_in", "origin": [0.6, 0.4], "size": 0.25, "softness": 0.5 }), false),
        one("turns down", 2000, json!({ "motion": "turns", "angle": 90 }), true),
        one("up turned", 1200, json!({ "motion": "up", "angle": 45, "colors": ["#ff00ff", "#00ffff"] }), false),
        one("sky turned", 3000, json!({ "motion": "sky", "angle": 90 }), true),
        one("flames from above", 2000, json!({ "motion": "flames", "angle": 180 }), true),
        one("rain slanted", 3000, json!({ "motion": "fall", "angle": 45 }), true),
        one("lightning wide", 2000, json!({ "motion": "lightning", "size": 0.5 }), false),
        one("slash wide", 2700, json!({ "motion": "slash", "size": 0.3 }), false),
        one("band wide", 2000, json!({ "motion": "band", "size": 0.8, "angle": 90 }), true),
        one("sparkle in one", 1800, json!({ "motion": "sparkle", "colors": ["#00ff80"] }), true),
    ];
    let two = |name: &str, blend: &str| {
        (name.to_string(), json!({ "duration_ms": 2000, "tracks": [
            { "motion": "grain" }, { "motion": "sparkle", "blend": blend, "opacity": 0.6 }] }), true)
    };
    cases.extend(["add", "multiply", "screen", "lighten", "darken"].map(|b| two(&format!("sparkle {b}"), b)));
    cases.push(("rests between rounds".into(), json!({ "duration_ms": 600, "pause_ms": 400, "tracks": [
        { "motion": "blink" }, { "motion": "ring", "blend": "add", "colors": ["#00ff00"] }] }), true));
    cases.push(("four tracks".into(), json!({ "duration_ms": 2400, "tracks": [
        { "motion": "aurora" }, { "motion": "stripes", "opacity": 0.3, "blend": "screen" },
        { "motion": "ring", "start_ms": 600, "runs": 2, "area": [{ "kinds": ["keyboard"] }] },
        { "motion": "heartbeat", "area": [{ "kinds": ["fan"] }], "fade_in_ms": 300 }] }), true));
    cases
}

/// Lights for the patterns: a keyboard of three rows of eight keys, a strip of ten, a
/// fan's ring of eight and a mouse with two lights, one above the other.
fn pattern_lights() -> Vec<Light<'static>> {
    let mut lights: Vec<Light> = (0..24u32)
        .map(|i| {
            let (row, col) = (i / 8, i % 8);
            let canvas = [0.05 + col as f32 * 0.06, 0.55 + row as f32 * 0.08];
            Light { at: [col as f32, row as f32], canvas, place: Place::Keys, seed: i, device: "kb", kind: Some(DeviceKind::Keyboard), key: None, led: i }
        })
        .collect();
    lights.extend((0..10u32).map(|i| {
        let canvas = [0.05 + i as f32 * 0.05, 0.95];
        Light { at: [i as f32, 0.0], canvas, place: Place::Few, seed: 100 + i, device: "strip", kind: Some(DeviceKind::LedStrip), key: None, led: i }
    }));
    lights.extend((0..8u32).map(|i| {
        let a = i as f32 * std::f32::consts::FRAC_PI_4;
        let canvas = [0.8 + 0.08 * a.cos(), 0.25 + 0.08 * a.sin()];
        Light { at: [a.cos(), a.sin()], canvas, place: Place::Few, seed: 200 + i, device: "ring", kind: Some(DeviceKind::Fan), key: None, led: i }
    }));
    lights.extend((0..2u32).map(|i| {
        let canvas = [0.75, 0.7 + i as f32 * 0.1];
        Light { at: [0.0, i as f32], canvas, place: Place::Few, seed: 300 + i, device: "mouse", kind: Some(DeviceKind::Mouse), key: None, led: i }
    }));
    lights
}

/// A shape as a new track has it: a circle of one key at the left that becomes one of
/// three at the right, and back.
fn example_shape() -> serde_json::Value {
    json!({ "keyframes": [{ "at": 0.0, "form": "circle", "x": 0.15, "y": 0.5, "w": 1.0, "h": 1.0 },
        { "at": 1.0, "form": "circle", "x": 0.85, "y": 0.5, "w": 3.0, "h": 3.0 }], "end": "back" })
}

/// The contract's own example of a pattern.
fn example_pattern() -> serde_json::Value {
    json!({ "frames": [["..11..", ".1221.", "..11.."], ["......", "..11..", "......"]] })
}

/// Patterns with their fields set, drawn on [`pattern_lights`]: every movement, both
/// orders, a crossfade, repeat, size and edge, an area, the desk, and one held back for
/// flashing. Seven columns and five rows, so that no light lies on a border of cells.
fn pattern_cases() -> Vec<(String, serde_json::Value, bool)> {
    let heart = json!([".11.11.", "1233321", "1233321", ".12321.", "...1..."]);
    let small = json!([".......", "..121..", "..232..", "...1...", "......."]);
    let arrow = json!(["...1...", "..121..", ".12321.", "...2...", "...2..."]);
    let one = |name: &str, duration: u32, track: serde_json::Value, held: bool| {
        (name.to_string(), json!({ "duration_ms": duration, "tracks": [track] }), held)
    };
    let colors = json!(["#ff2a6d", "#ffae00", "#2b7bff"]);
    let p = |frames: serde_json::Value, more: serde_json::Value| {
        let mut p = json!({ "frames": frames });
        for (k, v) in more.as_object().unwrap() {
            p[k] = v.clone();
        }
        p
    };
    vec![
        one("pattern still", 1000, json!({ "motion": "pattern", "colors": colors, "pattern": p(json!([heart]), json!({})) }), true),
        one("pattern in turn, faded", 1500, json!({ "motion": "pattern", "colors": colors,
            "pattern": p(json!([heart, small, arrow]), json!({ "fade": 0.4 })) }), true),
        one("pattern and back", 1800, json!({ "motion": "pattern", "colors": colors, "runs": 1.5,
            "pattern": p(json!([heart, small, arrow]), json!({ "order": "back" })) }), true),
        one("pattern slides in and out", 2000, json!({ "motion": "pattern", "colors": colors, "pattern": p(json!([arrow]), json!({ "move": "slide" })) }), false),
        one("pattern slides round, slanted", 2000, json!({ "motion": "pattern", "colors": colors, "angle": 30, "softness": 0.5,
            "pattern": p(json!([arrow, heart]), json!({ "move": "slide", "repeat": true, "fade": 0.2 })) }), true),
        one("pattern sways down", 1600, json!({ "motion": "pattern", "colors": colors, "angle": 90,
            "pattern": p(json!([heart]), json!({ "move": "sway" })) }), true),
        one("pattern turns", 2000, json!({ "motion": "pattern", "colors": colors, "origin": [0.4, 0.6], "softness": 0.3,
            "pattern": p(json!([arrow]), json!({ "move": "turn" })) }), true),
        one("pattern grows", 1200, json!({ "motion": "pattern", "colors": colors, "pattern": p(json!([heart]), json!({ "move": "grow" })) }), true),
        one("pattern shrinks, small", 1200, json!({ "motion": "pattern", "colors": colors, "size": 0.6,
            "pattern": p(json!([heart]), json!({ "move": "shrink" })) }), false),
        one("pattern beats, soft", 1000, json!({ "motion": "pattern", "colors": colors, "softness": 1,
            "pattern": p(json!([heart]), json!({ "move": "beat" })) }), true),
        one("pattern breathes", 2000, json!({ "motion": "pattern", "colors": colors, "pattern": p(json!([heart, small]), json!({ "move": "breathe" })) }), true),
        one("pattern small, repeated", 1000, json!({ "motion": "pattern", "colors": colors, "size": 0.5, "origin": [0.2, 0.3],
            "pattern": p(json!([small]), json!({ "repeat": true })) }), true),
        one("pattern flashing, held back", 1000, json!({ "motion": "pattern", "colors": ["#ffffff"], "runs": 20,
            "pattern": p(json!([vec!["1111111"; 5], vec!["......."; 5]]), json!({})) }), true),
        one("pattern over the desk", 1500, json!({ "motion": "pattern", "colors": colors, "fit": "canvas",
            "pattern": p(json!([heart]), json!({ "move": "slide", "repeat": true })) }), true),
        one("pattern on the keyboard's area", 1500, json!({ "motion": "pattern", "colors": colors, "fit": "area",
            "area": [{ "kinds": ["keyboard"], "box": [0, 0, 0.6, 1] }, { "kinds": ["led_strip"] }], "pattern": p(json!([heart, arrow]), json!({})) }), true),
        one("pattern with colours it hasn't", 1000, json!({ "motion": "pattern", "colors": ["#00ff80"],
            "pattern": p(json!([["5.6.7.8", ".5.6.7.", "8.5.6.7", ".1.2.3.", "4.1.2.3"]]), json!({})) }), true),
        ("pattern over a wave".into(), json!({ "duration_ms": 1500, "tracks": [
            { "motion": "wave", "size": 0.6 },
            { "motion": "pattern", "colors": colors, "blend": "screen", "opacity": 0.7, "pattern": p(json!([heart, small]), json!({ "fade": 1 })) }] }), false),
    ]
}

/// Every motion as it comes and the tracks above drawn on twelve lights at six times,
/// and the patterns on their own lights, for the website's drawing
/// (`web/test/animation.test.js`). `UPDATE_GOLDEN=1` writes it again.
#[test]
fn the_websites_drawing_has_its_worked_examples() {
    let lights = fixture_lights();
    let placed = Lights::new(&lights);
    let patterned = pattern_lights();
    let patterned_placed = Lights::new(&patterned);
    let mut cases: Vec<(String, serde_json::Value, bool)> = Motion::ALL
        .iter()
        .map(|m| {
            let info = m.info();
            let ms = ((info.seconds * 1000.0).round() as u32).clamp(MIN_DURATION_MS, MAX_DURATION_MS);
            let mut track = json!({ "motion": m.id() });
            if *m == Motion::Pattern {
                track["pattern"] = example_pattern();
            }
            if *m == Motion::Shape {
                track["shape"] = example_shape();
            }
            (m.id().to_string(), json!({ "duration_ms": ms, "tracks": [track] }), info.goes_on)
        })
        .collect();
    cases.extend(fixture_cases());
    let first_pattern = cases.len();
    cases.extend(pattern_cases());
    let mut lines = Vec::new();
    for (n, (name, animation, held)) in cases.into_iter().enumerate() {
        let on_patterns = n >= first_pattern;
        let placed = if on_patterns { &patterned_placed } else { &placed };
        let a: Animation = serde_json::from_value(animation.clone()).unwrap();
        a.validate().unwrap_or_else(|e| panic!("{name}: {e}"));
        // Into the second and third rounds when it repeats.
        let span = if held { a.period_ms() * 2.5 } else { a.round_ms() };
        let times: Vec<f64> = (0..6).map(|i| (span * f64::from(i) / 6.0 + 7.0).round()).collect();
        let out: Vec<Vec<serde_json::Value>> = times
            .iter()
            .map(|ms| {
                a.draw(placed, *ms, held)
                    .into_iter()
                    .map(|(c, cover)| json!([c.r, c.g, c.b, (f64::from(cover) * 1e4).round() / 1e4]))
                    .collect()
            })
            .collect();
        let mut case = json!({ "name": name, "animation": animation, "held": held, "ms": times, "out": out });
        if on_patterns {
            case["lights"] = json!("patterns");
        }
        lines.push(serde_json::to_string(&case).unwrap());
    }
    let light_json = |lights: &[Light]| -> Vec<serde_json::Value> {
        lights
            .iter()
            .map(|l| {
                json!({ "x": l.at[0], "y": l.at[1], "cx": l.canvas[0], "cy": l.canvas[1], "few": l.place == Place::Few,
                        "seed": l.seed, "device": l.device, "kind": l.kind, "key": l.key, "led": l.led })
            })
            .collect()
    };
    let motions: Vec<serde_json::Value> = Motion::ALL
        .iter()
        .map(|m| {
            let i = m.info();
            json!({ "id": m.id(), "group": i.group, "uses": i.uses, "colors": i.colors, "size": i.size, "softness": i.softness,
                    "seconds": i.seconds, "goes_on": i.goes_on, "flashes": i.flashes, "settles": i.settles,
                    "once": m.happens_once(), "fills": m.fills() })
        })
        .collect();
    let text = format!(
        "{{\n\"lights\": {},\n\"pattern_lights\": {},\n\"motions\": [\n{}\n],\n\"cases\": [\n{}\n]\n}}\n",
        serde_json::to_string(&light_json(&lights)).unwrap(),
        serde_json::to_string(&light_json(&patterned)).unwrap(),
        motions.iter().map(|m| serde_json::to_string(m).unwrap()).collect::<Vec<_>>().join(",\n"),
        lines.join(",\n")
    );
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/test/fixtures/animation.json");
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::write(&path, &text).unwrap();
    }
    assert_eq!(std::fs::read_to_string(&path).unwrap_or_default(), text, "UPDATE_GOLDEN=1 writes it again");
}
