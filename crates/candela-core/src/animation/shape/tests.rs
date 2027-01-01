use super::*;
use crate::animation::{Animation, Cell, Fit, Light, Lights, Motion, Place, Track};
use crate::device::DeviceKind;
use crate::keys;
use crate::products::keychron::{self, Layout};
use serde_json::json;

const COLORS: [Rgb; 3] = [Rgb::new(255, 40, 0), Rgb::new(0, 90, 255), Rgb::new(255, 255, 255)];

fn frame(at: f64, form: Form, x: f64, y: f64, w: f64, h: f64) -> Keyframe {
    Keyframe {
        at,
        form,
        keys: None,
        cells: None,
        x,
        y,
        w,
        h,
        turn: 0.0,
        line: 0.0,
        color: 1,
        opacity: 1.0,
        ease: Ease::default(),
        bend: [0.0, 0.0],
    }
}

/// The form's own keys or cells, for the two forms that need them.
fn with_own(mut k: Keyframe) -> Keyframe {
    match k.form {
        Form::Keys => k.keys = Some(["KeyW", "KeyA", "KeyS", "KeyD"].map(String::from).to_vec()),
        Form::Drawing => k.cells = Some([".1.", "111", ".1."].map(String::from).to_vec()),
        _ => {}
    }
    k
}

/// A keyboard's lights: each in the middle of its key, in key units.
fn keyboard(keys: &[(&'static str, [f64; 4])]) -> Vec<Light<'static>> {
    keys.iter()
        .enumerate()
        .map(|(i, (name, [x, y, w, h]))| Light {
            at: [(x + w / 2.0) as f32, (y + h / 2.0) as f32],
            canvas: [0.0, 0.0],
            place: Place::Keys,
            seed: i as u32,
            device: "kb",
            kind: Some(DeviceKind::Keyboard),
            key: keys::places().find(|p| p == name).or_else(|| keys::place_of(name)),
            led: i as u32,
        })
        .collect()
}

/// A full-size keyboard of the repository's key tables, knob left out.
fn keychron_keys(layout: Layout) -> Vec<(&'static str, [f64; 4])> {
    keychron::keys(layout)
        .into_iter()
        .filter(|k| k.name != "Knob")
        .map(|k| (k.name, [f64::from(k.x), f64::from(k.y), f64::from(k.w), f64::from(k.h)]))
        .collect()
}

/// A 60 % keyboard with an ISO Enter: the standard board's middle block.
fn sixty_iso() -> Vec<(&'static str, [f64; 4])> {
    board::codes()
        .filter_map(|code| {
            let rects = board::place(code, true)?;
            let r = rects[0];
            (r[1] >= 1.25 && r[2] <= 15.0).then_some(())?;
            // The high Enter's light sits in the middle of its lower, narrower part.
            let b = if rects.len() > 1 { [rects[1][0], r[1], rects[1][2], rects[1][3]] } else { r };
            Some((code, [b[0], b[1], b[2] - b[0], b[3] - b[1]]))
        })
        .collect()
}

/// Lights laid out as a device with its stage, for drawing shapes straight onto.
struct Desk {
    lights: Vec<Light<'static>>,
}

impl Desk {
    fn new(lights: Vec<Light<'static>>) -> Desk {
        Desk { lights }
    }

    fn with<T>(&self, f: impl FnOnce(&Lights, &[(u32, Cell)], &Stage) -> T) -> T {
        let lights = Lights::new(&self.lights);
        let cells = lights.place(Fit::Device, None);
        let stage = Stage::new(&lights, &cells, Fit::Device);
        f(&lights, &cells, &stage)
    }
}

/// The lights `figure` lights `runs` runs in, with how much.
fn lit(stage: &Stage, figure: &Figure, runs: f64) -> Vec<(u32, f32)> {
    let mut out = Vec::new();
    stage.draw(figure, &Colors(&COLORS), 0.5, runs, &|_| None, 16, |j, _, v| out.push((j, v)));
    out
}

fn ids(v: &[(u32, f32)]) -> Vec<u32> {
    v.iter().map(|(j, _)| *j).collect()
}

/// Where a place given in keys of the device's own layout is in its picture.
fn picture(lights: &[Light], cells: &[(u32, Cell)], k: [f64; 2], p: [f64; 2]) -> [f64; 2] {
    let (at, c) = (lights[0].at, cells[0].1);
    [f64::from(c.x) + (p[0] - f64::from(at[0])) * k[0], f64::from(c.y) + (p[1] - f64::from(at[1])) * k[1]]
}

/// Numbers that look like chance and are the same every time.
fn chance(n: usize) -> impl Iterator<Item = f64> {
    let mut s: u64 = 0x9e37_79b9_7f4a_7c15;
    (0..n).map(move |_| {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        (s >> 11) as f64 / (1u64 << 53) as f64
    })
}

#[test]
fn a_shape_reads_and_writes_back_leaving_out_what_is_as_it_comes() {
    let given = json!({ "motion": "shape", "colors": ["#ff2800", "#0050ff"], "shape": {
        "keyframes": [
            { "at": 0.0, "form": "circle", "x": 0.1, "y": 0.5, "w": 1.0, "h": 1.0, "ease": "bounce" },
            { "at": 0.5, "form": "keys", "keys": ["KeyW", "KeyA"], "x": 0.5, "y": 0.5, "w": 3.0, "h": 2.0, "turn": 45.0,
              "line": 0.5, "color": 2, "opacity": 0.5, "ease": [0.3, -0.2, 0.7, 1.4], "bend": [0.0, -2.0] },
            { "at": 1.0, "form": "drawing", "cells": [".1.", "111"], "x": 0.9, "y": 0.5, "w": 3.0, "h": 2.0, "ease": "hold" }
        ],
        "edge": "soft", "cover": 0.4, "trail_ms": 600, "end": "back" } });
    let track: Track = serde_json::from_value(given.clone()).unwrap();
    track.validate(1000).unwrap();
    let f = track.figure.as_ref().unwrap();
    assert_eq!((f.edge, f.end, f.cover, f.trail_ms), (Edge::Soft, End::Back, 0.4, 600));
    assert_eq!(f.keyframes.given()[1].ease, Ease::Curve([0.3, -0.2, 0.7, 1.4]));
    assert_eq!(serde_json::to_value(&track).unwrap(), given);
    // What is as it comes is left out.
    let plain = json!({ "motion": "shape", "shape": { "keyframes": [{ "at": 0.0, "form": "heart", "x": 0.5, "y": 0.5, "w": 2.0, "h": 2.0 }] } });
    let track: Track = serde_json::from_value(plain.clone()).unwrap();
    let f = track.figure.as_ref().unwrap();
    assert_eq!((f.edge, f.end, f.cover, f.trail_ms, f.keyframes.given()[0].ease), (Edge::Whole, End::Again, 0.5, 0, Ease::Curve(SOFT)));
    assert_eq!(serde_json::to_value(&track).unwrap(), plain);
    // Clones share what was worked out from the keyframes.
    let copy = f.clone();
    assert!(Arc::ptr_eq(&copy.keyframes.0, &f.keyframes.0));
}

#[test]
fn mistakes_in_a_shape_are_refused_in_words() {
    let bad = |f: &dyn Fn(&mut Figure)| {
        let mut figure = Figure::new(vec![frame(0.0, Form::Circle, 0.5, 0.5, 1.0, 1.0), frame(1.0, Form::Square, 0.5, 0.5, 2.0, 2.0)]);
        f(&mut figure);
        figure.validate().unwrap_err()
    };
    fn set(i: usize, change: &dyn Fn(&mut Keyframe)) -> impl Fn(&mut Figure) + '_ {
        move |f: &mut Figure| {
            let mut given = f.keyframes.given().to_vec();
            change(&mut given[i]);
            f.keyframes = Keyframes::new(given);
        }
    }
    assert_eq!(bad(&set(1, &|k| k.at = -0.1)), "keyframe 2: its moment must be 0 to 1, not -0.1");
    let three = |f: &mut Figure| {
        f.keyframes = Keyframes::new(vec![
            frame(0.0, Form::Circle, 0.5, 0.5, 1.0, 1.0),
            frame(0.6, Form::Circle, 0.5, 0.5, 1.0, 1.0),
            frame(0.4, Form::Circle, 0.5, 0.5, 1.0, 1.0),
        ])
    };
    assert_eq!(bad(&three), "keyframe 3 comes before keyframe 2");
    assert!(bad(&|f| f.keyframes = Keyframes::new(vec![])).contains("1 to 32 keyframes, this one 0"));
    assert!(bad(&|f| f.keyframes = Keyframes::new(vec![frame(0.0, Form::Star, 0.5, 0.5, 1.0, 1.0); 33])).contains("this one 33"));
    assert!(bad(&set(0, &|k| k.x = 1.6)).contains("its place must be -0.5 to 1.5"));
    assert!(bad(&set(0, &|k| k.w = 0.2)).contains("its width in keys must be 0.25 to 40"));
    assert!(bad(&set(0, &|k| k.h = f64::NAN)).contains("its height in keys"));
    assert!(bad(&set(0, &|k| k.turn = 4000.0)).contains("its turn"));
    assert!(bad(&set(0, &|k| k.line = -1.0)).contains("its line in keys"));
    assert!(bad(&set(0, &|k| k.opacity = 1.5)).contains("its strength"));
    assert!(bad(&set(0, &|k| k.color = 9)).contains("1 to 8, not 9"));
    assert!(bad(&set(0, &|k| k.ease = Ease::Curve([1.2, 0.0, 0.5, 1.0]))).contains("its curve's x"));
    assert!(bad(&set(0, &|k| k.ease = Ease::Curve([0.2, 2.5, 0.5, 1.0]))).contains("its curve's y"));
    assert!(bad(&set(0, &|k| k.bend = [41.0, 0.0])).contains("its bend in keys"));
    assert!(bad(&set(0, &|k| k.form = Form::Keys)).contains("the form keys needs its keys"));
    assert!(bad(&set(0, &|k| k.form = Form::Drawing)).contains("the form drawing needs its cells"));
    assert!(bad(&set(0, &|k| k.keys = Some(vec!["KeyW".into()]))).contains("only the form keys has keys"));
    assert!(bad(&set(0, &|k| k.cells = Some(vec!["1".into()]))).contains("only the form drawing has cells"));
    let keys = |names: &[&str]| {
        let names: Vec<String> = names.iter().map(|s| s.to_string()).collect();
        move |k: &mut Keyframe| {
            k.form = Form::Keys;
            k.keys = Some(names.clone());
        }
    };
    assert!(bad(&set(0, &keys(&["KeyW", "Toaster"]))).contains("\"Toaster\" is no key"));
    assert!(bad(&set(0, &keys(&[]))).contains("1 to 128 keys"));
    let drawing = |rows: &[&str]| {
        let rows: Vec<String> = rows.iter().map(|s| s.to_string()).collect();
        move |k: &mut Keyframe| {
            k.form = Form::Drawing;
            k.cells = Some(rows.clone());
        }
    };
    assert!(bad(&set(0, &drawing(&["11", "1"]))).contains("row 2 of its drawing has 1 columns, the first 2"));
    assert!(bad(&set(0, &drawing(&["1x"]))).contains("a cell is . or 1"));
    assert!(bad(&set(0, &drawing(&[&"1".repeat(49)]))).contains("1 to 48 columns"));
    assert!(bad(&|f| f.cover = 0.9).contains("0.2 to 0.8"));
    assert!(bad(&|f| f.trail_ms = 3001).contains("at most 3000"));
    // The track says when a shape is missing or out of place.
    let mut t = Track::new(Motion::Shape);
    assert!(t.validate(1000).unwrap_err().contains("a shape track needs its shape"));
    t.figure = Some(Figure::new(vec![frame(0.0, Form::Circle, 0.5, 0.5, 1.0, 1.0)]));
    t.validate(1000).unwrap();
    t.motion = Motion::Wave;
    assert!(t.validate(1000).unwrap_err().contains("only a track of the motion shape has a shape"));
    let read = serde_json::from_value::<Track>(json!({ "motion": "shape", "shape": { "keyframes": [
        { "at": 0, "form": "blob", "x": 0.5, "y": 0.5, "w": 1, "h": 1 }] } }));
    assert!(read.is_err());
    let read = serde_json::from_value::<Track>(json!({ "motion": "shape", "shape": { "keyframes": [
        { "at": 0, "form": "circle", "x": 0.5, "y": 0.5, "w": 1, "h": 1, "ease": [1, 2] }] } }));
    assert!(read.unwrap_err().to_string().contains("four numbers"));
}

#[test]
fn a_form_fills_its_width_and_height_exactly() {
    // The distance is 0 on the box's edge where the form touches it, in the middle of
    // each side for the round ones and at the corners for the square.
    for form in Form::ALL.iter().filter(|f| !matches!(f, Form::Keys | Form::Drawing)) {
        let d = Distance::of(*form, None, None);
        let (a, b) = (2.5, 1.5);
        assert!(d.at(0.0, 0.0, a, b) < 0.0, "{form:?} is filled in its middle");
        // Nothing of it lies outside its box.
        for p in chance(4000).collect::<Vec<_>>().chunks(2) {
            let (u, v) = (p[0] * 8.0 - 4.0, p[1] * 6.0 - 3.0);
            if u.abs() > a + 1e-9 || v.abs() > b + 1e-9 {
                assert!(d.at(u, v, a, b) > 0.0, "{form:?} reaches out to {u} {v}");
            }
        }
        // It reaches every side of it.
        let reaches = |side: &dyn Fn(f64) -> (f64, f64)| {
            (0..=400).any(|i| {
                let (u, v) = side(f64::from(i) / 400.0);
                d.at(u, v, a, b) <= 0.01
            })
        };
        assert!(reaches(&|s| (-a + 1e-7, (s * 2.0 - 1.0) * b)), "{form:?} reaches its left side");
        assert!(reaches(&|s| (a - 1e-7, (s * 2.0 - 1.0) * b)), "{form:?} reaches its right side");
        assert!(reaches(&|s| ((s * 2.0 - 1.0) * a, -b + 1e-7)), "{form:?} reaches its top");
        assert!(reaches(&|s| ((s * 2.0 - 1.0) * a, b - 1e-7)), "{form:?} reaches its bottom");
    }
    // The keys form is the keys' rectangles; a drawing its cells.
    let keys = Distance::of(Form::Keys, Some(&["KeyQ".into(), "KeyW".into()]), None);
    assert!(keys.at(0.0, 0.0, 1.0, 0.5) < 0.0 && keys.at(0.99, 0.49, 1.0, 0.5) < 0.0 && keys.at(1.01, 0.0, 1.0, 0.5) > 0.0);
    let drawing = Distance::of(Form::Drawing, None, Some(&["1.".into(), ".1".into()]));
    assert!(drawing.at(-0.5, -0.5, 1.0, 1.0) < 0.0 && drawing.at(0.5, 0.5, 1.0, 1.0) < 0.0);
    assert!(drawing.at(0.5, -0.5, 1.0, 1.0) > 0.0 && drawing.at(-0.5, 0.5, 1.0, 1.0) > 0.0);
}

#[test]
fn a_key_measures_as_far_as_two_letters_lie_apart() {
    let desk = Desk::new(keyboard(&keychron_keys(Layout::Ansi)));
    desk.with(|_, cells, stage| {
        let cell = |name: &str| cells[desk.lights.iter().position(|l| l.key == Some(name)).unwrap()].1;
        let k = stage.measures()[0];
        assert!((k[0] - f64::from(cell("KeyW").x - cell("KeyQ").x)).abs() < 1e-6, "{k:?}");
        assert!((k[1] - f64::from(cell("KeyA").y - cell("KeyQ").y)).abs() < 1e-6, "{k:?}");
    });
    // A strip's lights are a key apart; a picture without keys is 6.25 keys high.
    let strip: Vec<Light> = (0..10u32)
        .map(|i| Light { at: [i as f32, 0.0], place: Place::Few, kind: Some(DeviceKind::LedStrip), key: None, led: i, ..desk.lights[0] })
        .collect();
    Desk::new(strip).with(|_, cells, stage| {
        let k = stage.measures()[0];
        assert!((k[0] - f64::from(cells[1].1.x - cells[0].1.x)).abs() < 1e-6 && k[0] == k[1], "{k:?}");
    });
    Desk::new(ring(8)).with(|_, _, stage| assert_eq!(stage.measures(), [[1.0 / KEYS_HIGH; 2]]));
}

/// A fan's ring of `n` lights.
fn ring(n: u32) -> Vec<Light<'static>> {
    (0..n)
        .map(|i| {
            let a = f64::from(i) / f64::from(n) * std::f64::consts::TAU;
            Light {
                at: [a.cos() as f32, a.sin() as f32],
                canvas: [0.0, 0.0],
                place: Place::Few,
                seed: i,
                device: "fan",
                kind: Some(DeviceKind::Fan),
                key: None,
                led: i,
            }
        })
        .collect()
}

#[test]
fn a_point_lights_exactly_one_key_wherever_it_is() {
    for (name, keys) in [("ANSI", keychron_keys(Layout::Ansi)), ("ISO", keychron_keys(Layout::Iso)), ("60 % ISO", sixty_iso())] {
        let desk = Desk::new(keyboard(&keys));
        assert!(desk.lights.iter().filter(|l| l.key.is_some()).count() > 60, "{name}");
        desk.with(|_, cells, stage| {
            let k = stage.measures()[0];
            let (mut x0, mut y0, mut x1, mut y1) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
            for (_, [x, y, w, h]) in &keys {
                (x0, y0, x1, y1) = (x0.min(*x), y0.min(*y), x1.max(x + w), y1.max(y + h));
            }
            let draw = |form: Form, size: f64, turn: f64, p: [f64; 2]| {
                let [x, y] = picture(&desk.lights, cells, k, p);
                let mut f = frame(0.0, form, x, y, size, size);
                f.turn = turn;
                lit(stage, &Figure::new(vec![f]), 0.0)
            };
            let places: Vec<f64> = chance(12_000).collect();
            for p in places.chunks(2) {
                // Anywhere on the keyboard and up to half a key beyond its edge.
                let at = [x0 - 0.5 + p[0] * (x1 - x0 + 1.0), y0 - 0.5 + p[1] * (y1 - y0 + 1.0)];
                for (form, size, turn) in [(Form::Circle, 1.0, 0.0), (Form::Circle, 0.5, 0.0), (Form::Square, 1.0, 30.0), (Form::Star, 1.0, 0.0)] {
                    let on = draw(form, size, turn, at);
                    assert_eq!(on.len(), 1, "{name}: a {size} {form:?} at {at:?} lights {on:?}");
                    assert_eq!(on[0].1, 1.0);
                }
            }
            // On a key's middle it lights that key.
            for (i, l) in desk.lights.iter().enumerate() {
                let on = draw(Form::Circle, 1.0, 0.0, [f64::from(l.at[0]), f64::from(l.at[1])]);
                assert_eq!(ids(&on), [i as u32], "{name}: the middle of {:?}", keys[i].0);
            }
            // Further than a key from every key it lights none.
            for at in [[x0 - 1.6, y0 + 1.0], [x1 + 1.6, y1 - 1.0], [(x0 + x1) / 2.0, y1 + 1.6], [(x0 + x1) / 2.0, y0 - 1.6]] {
                assert!(draw(Form::Circle, 1.0, 0.0, at).is_empty(), "{name}: {at:?}");
            }
        });
    }
}

/// The keys of the rows of letters, by row: the keys one key wide whose tops lie there.
fn letter_rows(keys: &[(&str, [f64; 4])]) -> Vec<Vec<usize>> {
    [2.25, 3.25, 4.25].iter().map(|top| (0..keys.len()).filter(|&i| keys[i].1[1] == *top && keys[i].1[3] == 1.0).collect()).collect()
}

#[test]
fn squares_snapped_to_keys_are_as_many_keys_wide_in_every_row_of_letters() {
    for layout in [Layout::Ansi, Layout::Iso] {
        let keys = keychron_keys(layout);
        let desk = Desk::new(keyboard(&keys));
        let rows = letter_rows(&keys);
        desk.with(|_, cells, stage| {
            let k = stage.measures()[0];
            for n in 1..=5 {
                let size = f64::from(n);
                // Odd ones in the middle of a row, even ones on the border between two.
                let middles: Vec<f64> = if n % 2 == 1 { vec![2.75, 3.75, 4.75] } else { vec![2.25, 3.25, 4.25, 5.25] };
                for y in middles {
                    // Its left edge anywhere between the ends of the rows' keys one wide,
                    // snapped to a key of one row or standing anywhere.
                    let mut left = 2.25;
                    while left + size <= 12.25 + 1e-9 {
                        let [px, py] = picture(&desk.lights, cells, k, [left + size / 2.0, y]);
                        let on = ids(&lit(stage, &Figure::new(vec![frame(0.0, Form::Square, px, py, size, size)]), 0.0));
                        for (r, row) in rows.iter().enumerate() {
                            let top = 2.25 + r as f64;
                            let covered = top >= y - size / 2.0 - 1e-9 && top + 1.0 <= y + size / 2.0 + 1e-9;
                            let outside = top + 1.0 <= y - size / 2.0 + 1e-9 || top >= y + size / 2.0 - 1e-9;
                            let count = row.iter().filter(|i| on.contains(&(**i as u32))).count();
                            if covered {
                                assert_eq!(count, n as usize, "{layout:?}: {n} at {left} {y}, row {r}: {on:?}");
                            } else if outside && n > 1 {
                                assert_eq!(count, 0, "{layout:?}: {n} at {left} {y}, row {r}: {on:?}");
                            }
                        }
                        left += 1.0 / 16.0;
                    }
                }
            }
        });
    }
}

/// An animation of one shape track, a round of `ms`.
fn animation(figure: Figure, ms: u32) -> Animation {
    let mut track = Track::new(Motion::Shape);
    track.colors = COLORS.to_vec();
    track.figure = Some(figure);
    let a = Animation::of(ms, track);
    a.validate().unwrap();
    a
}

/// A heart that moves over the keyboard, grows, turns and turns into a star.
fn travelling() -> Figure {
    let mut a = frame(0.0, Form::Heart, 0.1, 0.3, 2.0, 2.0);
    a.bend = [0.0, 2.0];
    let mut b = frame(0.5, Form::Heart, 0.8, 0.6, 4.0, 3.0);
    b.turn = 70.0;
    b.ease = Ease::Bounce;
    let mut c = frame(1.0, Form::Star, 0.4, 0.5, 3.0, 3.0);
    c.turn = -20.0;
    c.color = 2;
    Figure::new(vec![a, b, c])
}

#[test]
fn in_whole_a_light_is_on_or_off_and_never_between() {
    let lights = keyboard(&keychron_keys(Layout::Iso));
    let lights = Lights::new(&lights);
    let mut figure = travelling();
    let a = animation(figure.clone(), 2000);
    for ms in (0..2000).step_by(7) {
        for (_, cover) in a.draw(&lights, f64::from(ms), false) {
            assert!(cover == 0.0 || cover == 1.0, "{ms}: {cover}");
        }
    }
    // Only a trail lies between.
    figure.trail_ms = 400;
    let a = animation(figure, 2000);
    let between = (0..2000).step_by(7).flat_map(|ms| a.draw(&lights, f64::from(ms), false)).filter(|(_, c)| *c > 0.0 && *c < 1.0).count();
    assert!(between > 100, "{between}");
}

#[test]
fn between_two_forms_keys_go_on_and_off_one_after_another() {
    let keys = keychron_keys(Layout::Ansi);
    let desk = Desk::new(keyboard(&keys));
    desk.with(|_, cells, stage| {
        let k = stage.measures()[0];
        let [x, y] = picture(&desk.lights, cells, k, [7.3, 3.6]);
        for from in Form::ALL {
            for to in Form::ALL.iter().filter(|t| **t != from) {
                let mut a = with_own(frame(0.0, from, x, y, 6.0, 4.0));
                a.ease = Ease::Curve([0.0, 0.0, 1.0, 1.0]);
                let b = with_own(frame(1.0, *to, x, y, 6.0, 4.0));
                let figure = Figure::new(vec![a.clone(), b.clone()]);
                let alone = |k: &Keyframe| ids(&lit(stage, &Figure::new(vec![k.clone()]), 0.0));
                let steps = 300;
                let mut before = alone(&a);
                assert_eq!(ids(&lit(stage, &figure, 0.0)), before, "{from:?} to {to:?} begins as it is");
                for i in 1..=steps {
                    let now = ids(&lit(stage, &figure, f64::from(i) / f64::from(steps) * 0.999_999));
                    let changed = now.iter().filter(|j| !before.contains(j)).count() + before.iter().filter(|j| !now.contains(j)).count();
                    // Keys that lie alike about the middle may go together.
                    assert!(changed <= 4, "{from:?} to {to:?} at {i}: {changed} at once, {before:?} to {now:?}");
                    before = now;
                }
                let end = alone(&b);
                let changed = end.iter().filter(|j| !before.contains(j)).count() + before.iter().filter(|j| !end.contains(j)).count();
                assert!(changed <= 4, "{from:?} to {to:?} ends as it is: {before:?} to {end:?}");
            }
        }
    });
}

#[test]
fn round_goes_on_from_the_last_keyframe_into_the_first_without_a_jump() {
    let keys = keychron_keys(Layout::Ansi);
    let desk = Desk::new(keyboard(&keys));
    desk.with(|_, cells, stage| {
        let k = stage.measures()[0];
        let [x0, y] = picture(&desk.lights, cells, k, [3.0, 3.75]);
        let [x1, _] = picture(&desk.lights, cells, k, [12.0, 3.75]);
        let figure = |end: End| {
            let mut f = Figure::new(vec![frame(0.2, Form::Circle, x0, y, 2.0, 2.0), frame(0.7, Form::Circle, x1, y, 2.0, 2.0)]);
            f.end = end;
            f
        };
        let biggest_step = |f: &Figure| {
            let (mut most, mut before) = (0.0f64, f.pose(0.0, &Colors(&COLORS)).place(k));
            for i in 1..=4000 {
                let now = f.pose(f64::from(i) / 4000.0, &Colors(&COLORS)).place(k);
                most = most.max(((now[0] - before[0]) / k[0]).abs());
                before = now;
            }
            most
        };
        // Nine keys there in half a run and back in the other half, in 4000 steps.
        assert!(biggest_step(&figure(End::Round)) < 0.02, "{}", biggest_step(&figure(End::Round)));
        assert!(biggest_step(&figure(End::Back)) < 0.03);
        assert!(biggest_step(&figure(End::Again)) > 8.9, "again jumps back to the start");
        let round = figure(End::Round);
        let mut before = ids(&lit(stage, &round, 0.0));
        for i in 1..=2000 {
            let now = ids(&lit(stage, &round, f64::from(i) / 2000.0));
            let changed = now.iter().filter(|j| !before.contains(j)).count() + before.iter().filter(|j| !now.contains(j)).count();
            assert!(changed <= 4, "{i}: {before:?} to {now:?}");
            before = now;
        }
    });
    // There and back is at the same place a quarter of a run either side of the turn.
    let mut f = Figure::new(vec![frame(0.0, Form::Square, 0.1, 0.5, 1.0, 1.0), frame(1.0, Form::Square, 0.9, 0.5, 3.0, 1.0)]);
    f.end = End::Back;
    let (a, b) = (f.pose(0.3, &Colors(&COLORS)), f.pose(0.7, &Colors(&COLORS)));
    assert!((a.place([0.1; 2])[0] - b.place([0.1; 2])[0]).abs() < 1e-12 && a.half == b.half);
}

#[test]
fn eases_hold_bounce_and_swing_over_but_colour_does_not() {
    assert_eq!((Ease::Hold.at(0.0), Ease::Hold.at(0.999), Ease::Hold.at(1.0)), (0.0, 0.0, 1.0));
    assert_eq!((Ease::Bounce.at(0.0), Ease::Bounce.at(1.0)), (0.0, 1.0));
    assert!((Ease::Bounce.at(0.5) - 0.765_625).abs() < 1e-9);
    let straight = Ease::Curve([0.0, 0.0, 1.0, 1.0]);
    for i in 0..=20 {
        let s = f64::from(i) / 20.0;
        assert!((straight.at(s) - s).abs() < 1e-9, "{s}");
    }
    let soft = Ease::default();
    assert!(soft.at(0.25) < 0.5 && soft.at(0.75) > 0.9);
    // Overshoot: beyond the next keyframe and back, in place and size but not in colour.
    let mut a = frame(0.0, Form::Circle, 0.2, 0.5, 1.0, 1.0);
    a.ease = Ease::Curve([0.3, 0.0, 0.5, 1.6]);
    let mut b = frame(1.0, Form::Circle, 0.6, 0.5, 3.0, 3.0);
    b.color = 2;
    let f = Figure::new(vec![a, b]);
    let poses: Vec<Pose> = (0..=100).map(|i| f.pose(f64::from(i) / 100.0 * 0.999_999, &Colors(&COLORS))).collect();
    assert!(poses.iter().any(|p| p.m > 1.05 && p.place([0.1; 2])[0] > 0.6 && p.half[0] > 1.5));
    assert!(poses.iter().filter(|p| p.m >= 1.0).all(|p| p.c == 1.0 && p.color == COLORS[1] && p.opacity == 1.0));
    // Colours mix in light: half way from red to blue is brighter than the bytes' mean.
    let mid = poses.iter().find(|p| (p.c - 0.5).abs() < 0.05).unwrap().color;
    assert!(mid.r > 150 && mid.b > 150, "{mid:?}");
}

#[test]
fn a_bend_pulls_the_middle_of_the_path_aside() {
    let mut a = frame(0.0, Form::Circle, 0.2, 0.5, 1.0, 1.0);
    a.ease = Ease::Curve([0.0, 0.0, 1.0, 1.0]);
    a.bend = [0.0, -2.0];
    let f = Figure::new(vec![a, frame(1.0, Form::Circle, 0.8, 0.5, 1.0, 1.0)]);
    let k = [0.05, 0.1];
    let at = |s: f64| f.pose(s, &Colors(&COLORS)).middle(k);
    // Half way it is two keys up; the ends stay where the keyframes are.
    assert!((at(0.5)[1] - (0.5 / 0.1 - 2.0)).abs() < 1e-9, "{:?}", at(0.5));
    assert!((at(0.0)[0] - 4.0).abs() < 1e-9 && (at(0.999_999_999)[0] - 16.0).abs() < 1e-6);
}

#[test]
fn a_line_lights_the_outline_and_leaves_the_middle_dark() {
    let keys = keychron_keys(Layout::Ansi);
    let desk = Desk::new(keyboard(&keys));
    desk.with(|_, cells, stage| {
        let k = stage.measures()[0];
        let [x, y] = picture(&desk.lights, cells, k, [6.25, 3.75]);
        let mut f = frame(0.0, Form::Square, x, y, 5.0, 3.0);
        let full = ids(&lit(stage, &Figure::new(vec![f.clone()]), 0.0));
        f.line = 1.0;
        let outline = ids(&lit(stage, &Figure::new(vec![f]), 0.0));
        assert_eq!(full.len(), 15);
        // Five on top and below, one at each end of the middle row.
        assert_eq!(outline.len(), 12, "{outline:?}");
        let s = desk.lights.iter().position(|l| l.key == Some("KeyG")).unwrap() as u32;
        assert!(full.contains(&s) && !outline.contains(&s));
    });
}

#[test]
fn cover_says_how_much_of_a_key_is_enough() {
    let keys = keychron_keys(Layout::Ansi);
    let desk = Desk::new(keyboard(&keys));
    desk.with(|_, cells, stage| {
        let k = stage.measures()[0];
        // Three keys and a third of a fourth on each side.
        let [x, y] = picture(&desk.lights, cells, k, [6.25, 3.75]);
        let count = |cover: f64| {
            let mut f = Figure::new(vec![frame(0.0, Form::Square, x, y, 3.0 + 2.0 / 3.0, 1.0)]);
            f.cover = cover;
            lit(stage, &f, 0.0).len()
        };
        assert_eq!((count(0.2), count(0.5), count(0.8)), (5, 3, 3));
    });
}

#[test]
fn soft_edges_light_by_how_far_a_key_is_inside() {
    let keys = keychron_keys(Layout::Ansi);
    let desk = Desk::new(keyboard(&keys));
    desk.with(|_, cells, stage| {
        let k = stage.measures()[0];
        let [x, y] = picture(&desk.lights, cells, k, [6.25, 3.75]);
        let mut f = Figure::new(vec![frame(0.0, Form::Circle, x, y, 5.0, 5.0)]);
        f.edge = Edge::Soft;
        let on = lit(stage, &f, 0.0);
        let of = |name: &str| {
            let i = desk.lights.iter().position(|l| l.key == Some(name)).unwrap() as u32;
            on.iter().find(|(j, _)| *j == i).map_or(0.0, |(_, v)| *v)
        };
        assert_eq!(of("KeyG"), 1.0);
        assert!(of("KeyD") > 0.0 && of("KeyD") < 1.0 || of("KeyA") > 0.0 && of("KeyA") < 1.0, "{on:?}");
        assert_eq!(of("KeyQ"), 0.0);
    });
}

#[test]
fn a_strip_a_fan_and_a_mouse_show_a_point_on_one_light() {
    let base = keyboard(&keychron_keys(Layout::Ansi))[0];
    let strip: Vec<Light> = (0..10u32)
        .map(|i| Light { at: [i as f32, 0.0], place: Place::Few, kind: Some(DeviceKind::LedStrip), key: None, device: "strip", led: i, ..base })
        .collect();
    let mouse: Vec<Light> =
        [[0.3f32, 0.2], [0.7, 0.9]].iter().enumerate().map(|(i, at)| Light { at: *at, place: Place::Few, kind: Some(DeviceKind::Mouse), key: None, device: "mouse", led: i as u32, ..base }).collect();
    for (name, lights) in [("strip", strip), ("fan", ring(8)), ("mouse", mouse)] {
        let n = lights.len();
        Desk::new(lights).with(|_, _, stage| {
            for p in chance(2000).collect::<Vec<_>>().chunks(2) {
                let f = Figure::new(vec![frame(0.0, Form::Circle, p[0], p[1], 1.0, 1.0)]);
                let on = lit(stage, &f, 0.0);
                assert!(on.len() <= 1, "{name} at {p:?}: {on:?}");
                if name != "fan" {
                    assert_eq!(on.len(), 1, "{name} at {p:?}");
                }
            }
            // A shape over all of it lights all of it.
            let f = Figure::new(vec![frame(0.0, Form::Square, 0.5, 0.5, 40.0, 40.0)]);
            assert_eq!(lit(stage, &f, 0.0).len(), n, "{name}");
        });
    }
}

#[test]
fn a_trail_fades_behind_the_shape() {
    let lights = keyboard(&keychron_keys(Layout::Ansi));
    let l = Lights::new(&lights);
    let mut f = Figure::new(vec![frame(0.0, Form::Circle, 0.05, 0.6, 1.0, 1.0), frame(1.0, Form::Circle, 0.95, 0.6, 1.0, 1.0)]);
    f.trail_ms = 800;
    let a = animation(f, 2000);
    let drawn = a.draw(&l, 1000.0, false);
    let on: Vec<f32> = drawn.iter().map(|(_, c)| *c).filter(|c| *c > 0.0).collect();
    // One key in full where it is, fainter ones behind it, none ahead.
    assert_eq!(on.iter().filter(|c| **c == 1.0).count(), 1, "{on:?}");
    assert!(on.len() >= 4 && on.iter().all(|c| *c <= 1.0), "{on:?}");
    let x_of = |i: usize| lights[i].at[0];
    let (head, _) = drawn.iter().enumerate().find(|(_, (_, c))| *c == 1.0).unwrap();
    assert!(drawn.iter().enumerate().filter(|(_, (_, c))| *c > 0.0 && *c < 1.0).all(|(i, _)| x_of(i) < x_of(head)));
}

#[test]
fn a_shape_that_flashes_is_held_back_to_three_times_a_second() {
    // A square over everything, dark and bright in turn, eight times a run.
    let frames: Vec<Keyframe> = (0..16)
        .map(|i| {
            let mut k = frame(f64::from(i) / 15.0, Form::Square, 0.5, 0.5, 40.0, 40.0);
            k.opacity = f64::from(i % 2);
            k.ease = Ease::Hold;
            k
        })
        .collect();
    let f = Figure::new(frames);
    let colors = Colors(&[Rgb::WHITE]);
    let flashes = f.flashes(&colors, 0.5, 0.0);
    assert_eq!(flashes, 7);
    let a = animation(f.clone(), 500);
    let plans = a.plans();
    assert!((plans[0].shortest_run_ms - 7.0 * FLASH_MS).abs() < 1e-9);
    // Drawn for ten seconds, it goes bright no more than three times each.
    let lights = keyboard(&sixty_iso());
    let l = Lights::new(&lights);
    let mut ups = 0;
    let mut was = false;
    for ms in (0..10_000).step_by(10) {
        let now = a.draw(&l, f64::from(ms), false).iter().any(|(_, c)| *c > 0.5);
        ups += usize::from(now && !was);
        was = now;
    }
    assert!(ups <= 31, "{ups}");
    // One that only moves, and a blink without a run to itself, don't.
    assert_eq!(travelling().flashes(&Colors(&COLORS), 0.5, 0.0), 0);
    // A trail keeps what it left bright: slow enough, the same square doesn't flash.
    let mut slow = f;
    slow.trail_ms = 3000;
    assert!(slow.shortest_run_ms(&colors, 0.5, 500.0) < 7.0 * FLASH_MS);
}

#[test]
fn a_shape_of_one_keyframe_stands_still() {
    let f = Figure::new(vec![frame(0.3, Form::Diamond, 0.5, 0.5, 2.0, 2.0)]);
    assert!(f.still());
    let (a, b) = (f.pose(0.0, &Colors(&COLORS)), f.pose(0.77, &Colors(&COLORS)));
    assert_eq!(a, b);
    let mut t = Track::new(Motion::Shape);
    t.figure = Some(f);
    assert_eq!(t.settles(), Some(0.0));
}

/// How long drawing `a` over `lights` takes, in µs a picture.
fn cost(a: &Animation, lights: &Lights, pictures: u32) -> f64 {
    let placed = crate::animation::Placed::new(a, lights, |_| true);
    let mut sum = 0.0f32;
    let start = std::time::Instant::now();
    for i in 0..pictures {
        a.draw_placed(&placed, f64::from(i) * 16.7, false, |_, _, c| sum += c);
    }
    std::hint::black_box(sum);
    start.elapsed().as_secs_f64() * 1e6 / f64::from(pictures)
}

/// A thousand lights: five full keyboards side by side and some strips.
fn thousand() -> Vec<Light<'static>> {
    const DEVICES: [&str; 5] = ["kb0", "kb1", "kb2", "kb3", "kb4"];
    let mut all = Vec::new();
    for d in DEVICES {
        all.extend(keyboard(&keychron_keys(Layout::Ansi)).into_iter().map(|l| Light { device: d, ..l }));
    }
    let base = all[0];
    all.extend((all.len()..1000).map(|i| Light { at: [(i % 60) as f32, 0.0], place: Place::Few, kind: Some(DeviceKind::LedStrip), key: None, device: if i % 2 == 0 { "s0" } else { "s1" }, led: i as u32, ..base }));
    all
}

#[test]
#[ignore = "a measurement: cargo test --release -p candela-core shapes_cost -- --ignored --nocapture"]
fn shapes_cost_little_beside_waves_and_patterns() {
    let lights = thousand();
    let l = Lights::new(&lights);
    let tracks = |t: Track| {
        let mut a = Animation::of(4000, t.clone());
        a.tracks = vec![t; 8];
        a
    };
    let wave = tracks(Track::new(Motion::Wave));
    let pattern: Track = serde_json::from_value(json!({ "motion": "pattern", "pattern": { "frames": [
        ["1.1.1.", ".1.1.1", "1.1.1."], [".1.1.1", "1.1.1.", ".1.1.1"]], "move": "slide", "repeat": true } })).unwrap();
    let pattern = tracks(pattern);
    let mut shape = Track::new(Motion::Shape);
    shape.figure = Some(travelling());
    let plain = tracks(shape.clone());
    shape.figure.as_mut().unwrap().trail_ms = 800;
    let trail = tracks(shape);
    let n = 400;
    let (w, p, s, t) = (cost(&wave, &l, n), cost(&pattern, &l, n), cost(&plain, &l, n), cost(&trail, &l, n));
    println!("8 tracks over {} lights, µs a picture: wave {w:.0}, pattern {p:.0}, shape {s:.0}, shape with trail {t:.0}", lights.len());
    let keyboards: Vec<Light> = lights.iter().copied().filter(|l| l.place == Place::Keys).collect();
    let strips: Vec<Light> = lights.iter().copied().filter(|l| l.place == Place::Few).collect();
    println!("keyboards only {:.0}, strips only {:.0}", cost(&plain, &Lights::new(&keyboards), n), cost(&plain, &Lights::new(&strips), n));
    assert!(t < 10.0 * s, "a trail costs {:.1} times a shape", t / s);
}

#[test]
fn a_turn_is_as_exact_as_the_sine_and_whole_at_quarter_turns() {
    for i in -7200..=7200 {
        let degrees = f64::from(i) * 0.5 + 0.123;
        let (s, c) = turn_of(degrees);
        let (ws, wc) = (degrees * std::f64::consts::PI / 180.0).sin_cos();
        assert!((s - ws).abs() < 1e-13 && (c - wc).abs() < 1e-13, "{degrees}: {s} {c}, {ws} {wc}");
    }
    for (degrees, want) in [(0.0, (0.0, 1.0)), (90.0, (1.0, 0.0)), (-90.0, (-1.0, 0.0)), (180.0, (0.0, -1.0)), (630.0, (-1.0, 0.0))] {
        let (s, c) = turn_of(degrees);
        assert!(s == want.0 && c == want.1, "{degrees}: {s} {c}");
    }
}

/// Lights for the website's drawing of shapes to be checked against: a full-size
/// keyboard, a 60 % one with a high Enter, a strip of ten, a fan's ring of eight and a
/// mouse with two lights, each with a place on the desk.
fn fixture_lights() -> Vec<Light<'static>> {
    let on_desk = |mut l: Light<'static>, device: &'static str, at: [f32; 2], scale: [f32; 2]| {
        l.device = device;
        l.canvas = [at[0] + l.at[0] * scale[0], at[1] + l.at[1] * scale[1]];
        l
    };
    let mut all: Vec<Light> = keyboard(&keychron_keys(Layout::Ansi)).into_iter().map(|l| on_desk(l, "kb", [0.03, 0.05], [0.022, 0.05])).collect();
    all.extend(keyboard(&sixty_iso()).into_iter().map(|l| on_desk(l, "iso60", [0.03, 0.45], [0.025, 0.06])));
    all.extend((0..10u32).map(|i| Light { at: [i as f32, 0.0], canvas: [0.55 + i as f32 * 0.04, 0.96], place: Place::Few, kind: Some(DeviceKind::LedStrip), key: None, device: "strip", led: i, seed: 100 + i }));
    // Rounded: what sin and cos give near 0 differs a little between systems.
    let near = |v: f32| (v * 1e5).round() / 1e5 + 0.0;
    all.extend(ring(8).into_iter().map(|l| {
        let at = l.at.map(near);
        Light { at, canvas: [near(0.85 + at[0] * 0.06), near(0.6 + at[1] * 0.06)], seed: 200 + l.led, ..l }
    }));
    all.extend((0..2u32).map(|i| Light { at: [0.0, i as f32], canvas: [0.95, 0.15 + i as f32 * 0.05], place: Place::Few, kind: Some(DeviceKind::Mouse), key: None, device: "mouse", led: i, seed: 300 + i }));
    all
}

/// Shapes with their fields set, for the website's drawing: every form and every pair of
/// neighbouring forms once, whole and soft, cover, line, trail, hold, bounce, a curve
/// that swings over, bend, round, there and back, the desk, an area, two tracks and one
/// held back for flashing.
fn fixture_cases() -> Vec<(String, serde_json::Value, bool)> {
    let one = |name: &str, duration: u32, track: serde_json::Value, held: bool| {
        (name.to_string(), json!({ "duration_ms": duration, "tracks": [track] }), held)
    };
    let kf = |at: f64, form: &str, x: f64, y: f64, w: f64, h: f64, more: serde_json::Value| {
        let mut k = json!({ "at": at, "form": form, "x": x, "y": y, "w": w, "h": h });
        for (key, v) in more.as_object().unwrap() {
            k[key] = v.clone();
        }
        if form == "keys" {
            k["keys"] = json!(["KeyW", "KeyA", "KeyS", "KeyD"]);
        }
        if form == "drawing" {
            k["cells"] = json!(["..1..", ".111.", "11111", ".111.", ".111."]);
        }
        k
    };
    let colors = json!(["#2f7bff", "#ff2a6d", "#ffd400"]);
    let shape = |keyframes: Vec<serde_json::Value>, more: serde_json::Value| {
        let mut s = json!({ "keyframes": keyframes });
        for (key, v) in more.as_object().unwrap() {
            s[key] = v.clone();
        }
        json!({ "motion": "shape", "colors": colors, "shape": s })
    };
    let none = json!({});
    let forms = ["circle", "square", "triangle", "diamond", "star", "heart", "cross", "arrow", "keys", "drawing"];
    let mut cases = Vec::new();
    // Every form into the next, each pair with something more of its own.
    let extras = [
        (json!({}), json!({}), json!({})),
        (json!({ "turn": 30.0 }), json!({ "turn": 75.0 }), json!({})),
        (json!({ "line": 0.5 }), json!({ "line": 1.0 }), json!({})),
        (json!({}), json!({}), json!({ "edge": "soft" })),
        (json!({}), json!({}), json!({ "cover": 0.3 })),
        (json!({ "color": 1 }), json!({ "color": 2 }), json!({ "cover": 0.7 })),
        (json!({ "ease": "bounce" }), json!({}), json!({})),
        (json!({ "ease": "hold" }), json!({}), json!({})),
        (json!({ "ease": [0.3, -0.4, 0.6, 1.5] }), json!({ "opacity": 0.6 }), json!({})),
        (json!({ "bend": [0.0, -2.5] }), json!({ "color": 3 }), json!({})),
    ];
    for (i, (a, b, more)) in extras.into_iter().enumerate() {
        let (from, to) = (forms[i], forms[(i + 1) % forms.len()]);
        let y = 0.3 + 0.04 * i as f64;
        let animation = shape(vec![kf(0.1, from, 0.15, y, 2.0 + (i % 3) as f64, 2.0, a), kf(0.9, to, 0.8, 0.7 - 0.03 * i as f64, 3.0, 2.5 + (i % 2) as f64, b)], more);
        cases.push(one(&format!("{from} to {to}"), 1600, animation, i % 2 == 0));
    }
    cases.push(one("a point, round", 2000, shape(vec![kf(0.0, "circle", 0.1, 0.35, 1.0, 1.0, none.clone()), kf(0.3, "circle", 0.85, 0.5, 1.0, 1.0, none.clone()),
        kf(0.6, "square", 0.5, 0.8, 1.0, 1.0, json!({ "turn": 45.0 }))], json!({ "end": "round" })), true));
    cases.push(one("a comet's trail", 1500, shape(vec![kf(0.0, "circle", 0.05, 0.5, 1.5, 1.5, none.clone()), kf(1.0, "circle", 0.95, 0.5, 1.5, 1.5, none.clone())],
        json!({ "trail_ms": 700 })), true));
    cases.push(one("a soft trail, there and back", 2000, shape(vec![kf(0.0, "star", 0.1, 0.4, 2.0, 2.0, none.clone()),
        kf(1.0, "star", 0.9, 0.6, 3.0, 3.0, json!({ "turn": 180.0 }))], json!({ "trail_ms": 400, "edge": "soft", "end": "back" })), true));
    cases.push(one("a ring that grows", 1200, shape(vec![kf(0.0, "circle", 0.5, 0.5, 1.0, 1.0, json!({ "line": 0.6 })),
        kf(1.0, "circle", 0.5, 0.5, 12.0, 6.0, json!({ "line": 0.6, "opacity": 0.0 }))], none.clone()), false));
    cases.push(one("over the desk", 2000, json!({ "motion": "shape", "fit": "canvas", "colors": colors, "shape": {
        "keyframes": [kf(0.0, "heart", 0.1, 0.2, 2.0, 2.0, none.clone()), kf(1.0, "heart", 0.9, 0.8, 4.0, 4.0, none.clone())] } }), true));
    cases.push(one("on an area", 1500, json!({ "motion": "shape", "fit": "area", "colors": colors,
        "area": [{ "kinds": ["keyboard"], "box": [0.0, 0.0, 0.6, 1.0] }, { "kinds": ["led_strip"] }],
        "shape": { "keyframes": [kf(0.0, "square", 0.0, 0.5, 1.0, 3.0, none.clone()), kf(1.0, "square", 1.0, 0.5, 1.0, 3.0, none.clone())], "end": "back" } }), true));
    let blink: Vec<serde_json::Value> =
        (0..8).map(|i| kf(f64::from(i) / 7.0, "square", 0.5, 0.5, 40.0, 40.0, json!({ "opacity": f64::from(i % 2), "ease": "hold" }))).collect();
    cases.push(one("flashing, held back", 1000, json!({ "motion": "shape", "colors": ["#ffffff"], "runs": 10.0, "shape": { "keyframes": blink } }), true));
    let zigzag: Vec<serde_json::Value> = (0..6)
        .map(|i| kf(f64::from(i) / 5.0, if i % 2 == 0 { "diamond" } else { "arrow" }, 0.1 + 0.16 * f64::from(i), if i % 2 == 0 { 0.3 } else { 0.7 }, 2.0, 2.0,
            json!({ "turn": f64::from(i) * 20.0, "color": (1 + i % 3) })))
        .collect();
    cases.push(one("many keyframes", 3000, shape(zigzag, none.clone()), true));
    cases.push(("two shapes added".into(), json!({ "duration_ms": 1500, "tracks": [
        shape(vec![kf(0.0, "cross", 0.2, 0.5, 3.0, 3.0, none.clone()), kf(1.0, "cross", 0.8, 0.5, 3.0, 3.0, json!({ "turn": 90.0 }))], none.clone()),
        { "motion": "shape", "blend": "add", "opacity": 0.7, "colors": ["#00ff80"], "shape": { "keyframes": [
            kf(0.0, "triangle", 0.8, 0.5, 4.0, 3.0, none.clone()), kf(1.0, "triangle", 0.2, 0.5, 2.0, 2.0, none.clone())] } }] }), true));
    cases.push(one("in its time, faded", 2000, json!({ "motion": "shape", "start_ms": 300, "length_ms": 1400, "fade_in_ms": 200, "fade_out_ms": 300,
        "colors": colors, "runs": 2.0, "shape": { "keyframes": [kf(0.0, "square", 0.2, 0.3, 2.0, 1.0, none.clone()), kf(1.0, "square", 0.8, 0.7, 2.0, 1.0, none.clone())] } }), false));
    cases
}

/// The shapes above drawn on their lights at eight times, the lights each lights with
/// its colour and cover, for the website's drawing (`web/test/shape-draw.test.js`).
/// `UPDATE_GOLDEN=1` writes it again.
#[test]
fn the_websites_drawing_of_shapes_has_its_worked_examples() {
    let lights = fixture_lights();
    let placed = Lights::new(&lights);
    let mut lines = Vec::new();
    for (name, animation, held) in fixture_cases() {
        let a: Animation = serde_json::from_value(animation.clone()).unwrap();
        a.validate().unwrap_or_else(|e| panic!("{name}: {e}"));
        let span = if held { a.period_ms() * 2.5 } else { a.round_ms() };
        let times: Vec<f64> = (0..8).map(|i| (span * f64::from(i) / 8.0 + 7.0).round()).collect();
        let out: Vec<Vec<serde_json::Value>> = times
            .iter()
            .map(|ms| {
                a.draw(&placed, *ms, held)
                    .into_iter()
                    .enumerate()
                    .filter(|(_, (_, cover))| *cover > 0.0)
                    .map(|(i, (c, cover))| json!([i, c.r, c.g, c.b, (f64::from(cover) * 1e4).round() / 1e4]))
                    .collect()
            })
            .collect();
        lines.push(serde_json::to_string(&json!({ "name": name, "animation": animation, "held": held, "ms": times, "lit": out })).unwrap());
    }
    let light_json: Vec<String> = lights
        .iter()
        .map(|l| {
            serde_json::to_string(&json!({ "x": l.at[0], "y": l.at[1], "cx": l.canvas[0], "cy": l.canvas[1], "few": l.place == Place::Few,
                "seed": l.seed, "device": l.device, "kind": l.kind, "key": l.key, "led": l.led }))
            .unwrap()
        })
        .collect();
    let text = format!("{{\n\"lights\": [\n{}\n],\n\"cases\": [\n{}\n]\n}}\n", light_json.join(",\n"), lines.join(",\n"));
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/test/fixtures/shape.json");
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::write(&path, &text).unwrap();
    }
    assert_eq!(std::fs::read_to_string(&path).unwrap_or_default(), text, "UPDATE_GOLDEN=1 writes it again");
}

/// How often a shape flashes, counted place by place and moment by moment as the website
/// does it: what the quick way must come to.
fn flashes_one_by_one(f: &Figure, colors: &Colors, softness: f64, trail: f64) -> u32 {
    const ACROSS: usize = 25;
    let cells = ACROSS * ACROSS;
    let light = Sampled::new(f, colors, softness).light;
    let steps = light.len();
    let back = (trail * steps as f64).ceil().min(steps as f64) as usize;
    let lit = |j: usize, i: usize| {
        let mut most = light[j][i];
        for b in 1..=back {
            let age = b as f64 / steps as f64 / trail;
            if age >= 1.0 {
                break;
            }
            most = most.max(light[(j + steps - b) % steps][i] * ((1.0 - age) * (1.0 - age).sqrt()));
        }
        most >= 0.1
    };
    let flash: Vec<bool> = (0..steps).map(|j| (0..cells).filter(|&i| lit(j, i) && !lit((j + steps - 1) % steps, i)).count() * 4 >= cells).collect();
    let begins = (0..steps).filter(|&j| flash[j] && !flash[(j + steps - 1) % steps]).count();
    if begins == 0 && flash[0] { steps as u32 } else { begins as u32 }
}

#[test]
fn flashes_are_counted_the_quick_way_as_one_by_one() {
    let (mut some, mut many) = (0, 0);
    for (n, size, edge, end) in [(3, 6.0, "whole", "again"), (6, 9.0, "soft", "round"), (9, 12.0, "whole", "back"), (4, 30.0, "soft", "again")] {
        let kf: Vec<serde_json::Value> = (0..n)
            .map(|i| {
                let k = f64::from(i);
                json!({ "at": k / f64::from(n - 1), "form": (["star", "circle", "heart"][i as usize % 3]), "x": (k * 0.37) % 1.0, "y": (k * 0.61) % 1.0,
                    "w": size, "h": size * 0.7, "opacity": ([1.0, 0.2, 0.0][i as usize % 3]), "ease": "hold", "color": (1 + i % 3) })
            })
            .collect();
        let f: Figure = serde_json::from_value(json!({ "keyframes": kf, "edge": edge, "end": end })).unwrap();
        for trail in [0.0, 0.03, 0.2, 0.77, 1.0, 3.0] {
            let want = flashes_one_by_one(&f, &Colors(&COLORS), 0.5, trail);
            assert_eq!(f.flashes(&Colors(&COLORS), 0.5, trail), want, "{n} keyframes, trail {trail}");
            some += u32::from(want > 0);
            many = many.max(want);
        }
    }
    assert!(some > 4 && many > 1, "shapes that flash were among them: {some}, {many}");
}

#[test]
fn the_shortest_run_is_worked_out_once_for_what_it_depends_on() {
    let mut f = travelling();
    f.trail_ms = 500;
    let (a, b) = (Colors(&COLORS), Colors(&COLORS[..1]));
    let asked = [(&a, 0.5, 900.0), (&b, 0.5, 900.0), (&a, 0.2, 900.0), (&a, 0.5, 4000.0), (&a, 0.5, 700.0), (&a, 0.5, 900.0)];
    for (colors, softness, run) in asked {
        let again = Figure { keyframes: Keyframes::new(f.keyframes.given().to_vec()), ..f.clone() };
        assert_eq!(f.shortest_run_ms(colors, softness, run), again.shortest_run_ms(colors, softness, run));
    }
    assert_eq!(f.keyframes.0.runs.lock().unwrap().len(), RUNS_KEPT, "no more than that are kept");
    let clone = f.clone();
    clone.shortest_run_ms(&a, 0.5, 900.0);
    assert_eq!(f.keyframes.0.runs.lock().unwrap().len(), RUNS_KEPT, "shared with a clone, not added again");
}

#[test]
fn what_a_shape_takes_to_draw_grows_with_its_size_its_form_and_its_trail() {
    let lights = thousand();
    let l = Lights::new(&lights);
    let load = |form: &str, size: f64, trail: u32| {
        let kf = |at: f64, x: f64| json!({ "at": at, "form": form, "x": x, "y": 0.5, "w": size, "h": size });
        let t: Track = serde_json::from_value(json!({ "motion": "shape", "shape": { "keyframes": [kf(0.0, 0.1), kf(1.0, 0.9)], "trail_ms": trail } })).unwrap();
        crate::animation::Placed::new(&Animation::of(1000, t), &l, |_| true).load()
    };
    let (small, large) = (load("star", 1.0, 0), load("star", 40.0, 0));
    assert!(small.plain * 8 < large.plain, "{small:?}, {large:?}");
    assert_eq!(large, crate::animation::Load { plain: 26_049, moment: 0 }, "every light");
    assert!(load("circle", 40.0, 0).plain * 4 < large.plain);
    assert_eq!(load("star", 40.0, 700), crate::animation::Load { plain: 26_049, moment: 8683 });
}

#[test]
fn a_fine_drawing_takes_more_to_draw_than_a_plain_one() {
    let lights = thousand();
    let l = Lights::new(&lights);
    let load = |cells: Vec<String>, size: f64| {
        let kf = |at: f64, x: f64| json!({ "at": at, "form": "drawing", "cells": cells, "x": x, "y": 0.5, "w": size, "h": size });
        let t: Track = serde_json::from_value(json!({ "motion": "shape", "shape": { "keyframes": [kf(0.0, 0.1), kf(1.0, 0.9)] } })).unwrap();
        crate::animation::Placed::new(&Animation::of(1000, t), &l, |_| true).load().plain
    };
    let checker = || (0..24).map(|r| (0..48).map(|c| if (r + c) % 2 == 0 { '1' } else { '.' }).collect()).collect();
    let full = || vec!["1".repeat(48); 24];
    // An edge near every light, against edges only around it.
    assert!(load(checker(), 20.0) > 5 * load(full(), 20.0) / 2, "{} {}", load(checker(), 20.0), load(full(), 20.0));
}

#[test]
fn every_preset_takes_little_of_a_pictures_room() {
    let lights = thousand();
    let l = Lights::new(&lights);
    for p in crate::animation::presets::presets() {
        let load = crate::animation::Placed::new(&p.animation, &l, |_| true).load();
        let whole = load.plain + crate::animation::room::TRAIL as u64 * load.moment;
        assert!(whole * 7 <= crate::animation::room::MOST, "{}: {whole}", p.id);
    }
}

#[test]
fn an_animation_too_heavy_for_a_picture_goes_without_its_lowest_tracks() {
    let lights = thousand();
    let l = Lights::new(&lights);
    let kf = |at: f64, x: f64| json!({ "at": at, "form": "star", "x": x, "y": 0.5, "w": 40, "h": 40 });
    let star = |color: &str| -> Track {
        serde_json::from_value(json!({ "motion": "shape", "colors": [color], "shape": { "keyframes": [kf(0.0, 0.1), kf(1.0, 0.9)] } })).unwrap()
    };
    let mut a = Animation::of(1000, star("#ff0000"));
    a.tracks = ["#ff0000", "#00ff00", "#0000ff", "#ffff00", "#ffffff", "#00ffff"].map(star).to_vec();
    let drawn = |a: &Animation| {
        let placed = crate::animation::Placed::new(a, &l, |_| true);
        (placed.stages.iter().filter(|s| s.is_some()).count(), placed.stages.iter().rposition(Option::is_none), placed.load().plain)
    };
    // Three stars of 26,049 fit into 100,000; what it would take is still told.
    assert_eq!(drawn(&a), (3, Some(2), 6 * 26_049));
    a.tracks.truncate(3);
    assert_eq!(drawn(&a), (3, None, 3 * 26_049));
}

#[test]
fn a_shape_with_less_room_has_a_trail_of_fewer_moments() {
    let lights = keyboard(&keychron_keys(Layout::Ansi));
    let l = Lights::new(&lights);
    let mut t = Track::new(Motion::Shape);
    t.figure = Some(Figure { trail_ms: 900, ..travelling() });
    let a = Animation::of(1000, t);
    let placed = crate::animation::Placed::new(&a, &l, |_| true);
    let lit = |trail: usize| {
        let mut n = 0;
        a.draw_within(&placed, 700.0, false, trail, |_, _, _| n += 1);
        n
    };
    assert!(lit(0) < lit(4) && lit(4) <= lit(16), "{} {} {}", lit(0), lit(4), lit(16));
}

#[test]
fn what_is_prepared_isnt_worked_out_again_when_it_is_laid() {
    let lights = thousand();
    let l = Lights::new(&lights);
    let mut t = Track::new(Motion::Shape);
    t.figure = Some(Figure { trail_ms: 900, ..travelling() });
    let a = Animation::of(1000, t);
    let worked_out = || a.tracks[0].figure.as_ref().unwrap().keyframes.0.runs.lock().unwrap().len();
    assert_eq!(worked_out(), 0);
    a.prepare();
    assert_eq!(worked_out(), 1);
    // A clone, as the engine gets one of a scene's.
    crate::animation::Placed::new(&a.clone(), &l, |_| true);
    assert_eq!(worked_out(), 1);
}
