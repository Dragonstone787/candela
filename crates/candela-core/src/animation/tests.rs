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
    let alpha = |a: &Animation, ms| a.times(ms, false)[0].map_or(0.0, |t| t.alpha);
    assert_eq!(alpha(&a, 100.0), 0.0);
    assert!((alpha(&a, 250.0) - 0.4).abs() < 1e-5);
    assert!((alpha(&a, 400.0) - 0.8).abs() < 1e-5);
    assert!((alpha(&a, 500.0) - 0.4).abs() < 1e-5);
    assert_eq!(alpha(&a, 600.0), 0.0);
    // A length past the end of the round stops with the round.
    a.tracks[0].length_ms = Some(5000);
    assert!(alpha(&a, 999.0) > 0.0 && a.times(999.0, false)[0].is_some());
}

#[test]
fn a_motion_that_happens_once_starts_again_for_each_run_and_round() {
    let mut a = Animation { pause_ms: 200, ..one(Motion::Ring, 1000) };
    a.tracks[0].runs = 2.0;
    let u = |ms| a.times(ms, true)[0].unwrap().u;
    assert!((u(250.0) - 0.5).abs() < 1e-5 && (u(750.0) - 0.5).abs() < 1e-5);
    assert!((u(1200.0 + 250.0) - 0.5).abs() < 1e-5, "the next round as the first");
    let t = a.times(250.0, true)[0].unwrap().t;
    assert!((t - 0.5 * Motion::Ring.info().seconds).abs() < 1e-5);
}

#[test]
fn a_motion_that_goes_on_carries_on_from_round_to_round() {
    let mut a = Animation { pause_ms: 700, ..one(Motion::Grain, 1500) };
    a.tracks[0] = Track { start_ms: 100, length_ms: Some(1000), ..a.tracks[0].clone() };
    let t = |a: &Animation, ms| a.times(ms, true)[0].unwrap().t;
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
    let starts = (0..1000).filter(|ms| a.times(f64::from(*ms), false)[0].unwrap().u < 0.002).count();
    assert_eq!(starts, 3);
    // An alarm that goes on runs no faster than one flash every 334 ms.
    let mut alarm = one(Motion::Alarm, 1000);
    alarm.tracks[0].runs = 50.0;
    let t = alarm.times(1000.0 - 1e-6, false)[0].unwrap().t;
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
