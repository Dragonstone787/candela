use super::*;
use crate::animation::{Animation, Cell, Light, Lights, Motion, Place, Placed, Track};
use crate::device::DeviceKind;
use serde_json::json;

fn pattern(value: serde_json::Value) -> Pattern {
    serde_json::from_value(value).unwrap()
}

/// An animation of one pattern track, with `more` fields of the track.
fn animation(duration_ms: u32, frames: serde_json::Value, more: serde_json::Value) -> Animation {
    let mut track = json!({ "motion": "pattern", "colors": ["#ff0000", "#0000ff"], "pattern": { "frames": frames } });
    for (k, v) in more.as_object().unwrap() {
        if ["order", "fade", "move", "repeat"].contains(&k.as_str()) {
            track["pattern"][k] = v.clone();
        } else {
            track[k] = v.clone();
        }
    }
    let a: Animation = serde_json::from_value(json!({ "duration_ms": duration_ms, "tracks": [track] })).unwrap();
    a.validate().unwrap();
    a
}

fn keys(w: usize, h: usize) -> Vec<Light<'static>> {
    (0..w * h)
        .map(|i| {
            let at = [(i % w) as f32, (i / w) as f32];
            Light { at, canvas: at, place: Place::Keys, seed: i as u32, device: "kb", kind: Some(DeviceKind::Keyboard), key: None, led: i as u32 }
        })
        .collect()
}

fn few(device: &'static str, at: &[[f32; 2]]) -> Vec<Light<'static>> {
    at.iter()
        .enumerate()
        .map(|(i, at)| Light { at: *at, canvas: *at, place: Place::Few, seed: i as u32, device, kind: Some(DeviceKind::Mouse), key: None, led: i as u32 })
        .collect()
}

/// Which lights are lit (cover above a half) at `ms`.
fn lit(a: &Animation, lights: &[Light], ms: f64) -> Vec<bool> {
    a.draw(&Lights::new(lights), ms, true).iter().map(|(_, cover)| *cover > 0.5).collect()
}

fn as_rows(lit: &[bool], w: usize) -> Vec<String> {
    lit.chunks(w).map(|row| row.iter().map(|l| if *l { '1' } else { '.' }).collect()).collect()
}

#[test]
fn a_pattern_reads_and_writes_the_same_json_and_leaves_its_defaults_out() {
    let full = json!({ "motion": "pattern", "colors": ["#ff2a6d", "#ffe9d0"], "runs": 2.0,
        "pattern": { "frames": [["..11..", ".1221.", "..11.."], ["......", "..11..", "......"]],
                     "order": "back", "fade": 0.3, "move": "slide", "repeat": true } });
    let track: Track = serde_json::from_value(full.clone()).unwrap();
    let back: serde_json::Value = serde_json::from_str(&serde_json::to_string(&track).unwrap()).unwrap();
    assert_eq!(back, full);
    let plain = json!({ "motion": "pattern", "pattern": { "frames": [["1"]] } });
    let track: Track = serde_json::from_value(plain.clone()).unwrap();
    assert_eq!(serde_json::to_value(&track).unwrap(), plain);
    assert!(serde_json::to_value(Track::new(Motion::Wave)).unwrap().get("pattern").is_none());
}

#[test]
fn a_clone_shares_the_frames() {
    let p = pattern(json!({ "frames": [["1.1", ".2."]] }));
    let q = p.clone();
    assert!(Arc::ptr_eq(&p.frames.0, &q.frames.0));
    assert_eq!(p.frames.size(), (3, 2));
    assert_eq!((p.frames.cell(0, 0, 0), p.frames.cell(0, 1, 0), p.frames.cell(0, 1, 1)), (1, 0, 2));
}

#[test]
fn what_cant_be_drawn_is_refused_in_words() {
    let bad = |frames: serde_json::Value| pattern(json!({ "frames": frames })).validate().unwrap_err();
    assert!(bad(json!([])).contains("1 to 32 frames"));
    assert!(bad(json!([["11", "11"], ["11"]])).contains("frame 2 has 1 rows, the first 2"));
    assert!(bad(json!([["111", "11"]])).contains("frame 1, row 2 has 2 columns, the first 3"));
    assert!(bad(json!([["1x"]])).contains("'x'"));
    assert!(bad(json!([["9"]])).contains("'9'"));
    assert!(bad(json!([[".".repeat(49)]])).contains("1 to 48 columns"));
    assert!(bad(json!([vec!["1"; 25]])).contains("1 to 24 rows"));
    assert!(bad(json!(vec![vec!["1"; 1]; 33])).contains("1 to 32 frames"));
    let big = vec![vec![".".repeat(48); 24]; 11];
    assert!(bad(json!(big)).contains("12672 cells together, at most 12288"));
    let fade = pattern(json!({ "frames": [["1"]], "fade": 1.5 })).validate().unwrap_err();
    assert!(fade.contains("fade"));

    let mut a = animation(1000, json!([["1"]]), json!({}));
    a.tracks[0].pattern = None;
    assert!(a.validate().unwrap_err().contains("needs its pattern"));
    let mut a = animation(1000, json!([["1"]]), json!({}));
    a.tracks[0].motion = Motion::Wave;
    assert!(a.validate().unwrap_err().contains("only a track of the motion pattern"));
    // The largest there may be passes.
    pattern(json!({ "frames": vec![vec!["8".repeat(48); 24]; 10] })).validate().unwrap();
}

#[test]
fn the_frames_come_in_turn_each_for_the_same_time() {
    // One lit cell of twelve doesn't flash: nothing holds the frames back.
    let frames = json!([["1..........."], ["....1......."], ["........1..."]]);
    let a = animation(900, frames.clone(), json!({}));
    let lights = keys(12, 1);
    let on = |a: &Animation, ms: f64| lit(a, &lights, ms).iter().position(|l| *l);
    assert_eq!(a.plans()[0].shortest_run_ms, 0.0);
    assert_eq!((on(&a, 100.0), on(&a, 400.0), on(&a, 700.0)), (Some(0), Some(4), Some(8)));
    // And on into the next round.
    assert_eq!(on(&a, 1000.0), Some(0));
    let mut back = frames;
    back.as_array_mut().unwrap().push(json!(["...........1"]));
    let back = animation(1200, back, json!({ "order": "back" }));
    let seen: Vec<usize> = (0..8).map(|k| on(&back, 150.0 + 300.0 * f64::from(k)).unwrap()).collect();
    assert_eq!(seen, [0, 4, 8, 11, 8, 4, 0, 4]);
}

#[test]
fn a_crossfade_mixes_colours_and_cover_at_the_end_of_a_frame() {
    let a = animation(1000, json!([["1"], ["."]]), json!({ "fade": 0.5 }));
    let lights = keys(1, 1);
    let at = |ms: f64| a.draw(&Lights::new(&lights), ms, true)[0];
    assert_eq!(at(100.0), (Rgb::new(255, 0, 0), 1.0));
    let half = at(375.0);
    assert!((half.1 - 0.5).abs() < 0.02 && half.0 == Rgb::new(255, 0, 0), "{half:?}");
    assert_eq!(at(700.0).1, 0.0);
    let two = animation(1000, json!([["1"], ["2"]]), json!({ "fade": 1.0 }));
    let (color, cover) = two.draw(&Lights::new(&lights), 250.0, true)[0];
    assert!(cover == 1.0 && color.r > 100 && color.b > 100, "{color:?}");
}

#[test]
fn a_sliding_picture_comes_in_from_one_side_and_leaves_on_the_other() {
    let a = animation(1000, json!([["1......."]]), json!({ "move": "slide" }));
    let lights = keys(8, 1);
    let on = |a: &Animation, lights: &[Light], ms: f64| lit(a, lights, ms).iter().position(|l| *l);
    assert_eq!(on(&a, &lights, 10.0), None, "out of sight at first");
    assert_eq!(on(&a, &lights, 500.0), Some(0), "as drawn half way");
    assert_eq!(on(&a, &lights, 700.0), Some(3));
    assert_eq!(on(&a, &lights, 990.0), None, "gone");
    let down = animation(1000, json!([["1", ".", ".", ".", ".", ".", ".", "."]]), json!({ "move": "slide", "angle": 90 }));
    assert_eq!(on(&down, &keys(1, 8), 570.0), Some(1));
}

#[test]
fn a_repeated_picture_slides_round_without_a_jump() {
    let a = animation(1000, json!([["1......."]]), json!({ "move": "slide", "repeat": true }));
    let lights = keys(8, 1);
    let on = |ms: f64| lit(&a, &lights, ms).iter().position(|l| *l);
    assert_eq!((on(10.0), on(260.0), on(800.0), on(1010.0)), (Some(0), Some(2), Some(6), Some(0)));
    // Slanted, it goes on beside itself smoothly from one run into the next.
    let slanted = animation(1000, json!([["12..", "..21"]]), json!({ "move": "slide", "repeat": true, "angle": 30, "softness": 1 }));
    let p = slanted.tracks[0].pattern.as_ref().unwrap();
    let shape = slanted.tracks[0].shape();
    let colors = [Rgb::new(255, 0, 0), Rgb::new(0, 0, 255)];
    let colors = Colors(&colors);
    let (before, after) = (p.moment(0.9999, &shape), p.moment(1.0001, &shape));
    for (x, y) in [(0.1, 0.2), (0.6, 0.7), (0.9, 0.4)] {
        let (c1, a1) = p.at(&before, &colors, &shape, x, y);
        let (c2, a2) = p.at(&after, &colors, &shape, x, y);
        assert!((a1 - a2).abs() < 0.05 && c1.r.abs_diff(c2.r) < 8 && c1.b.abs_diff(c2.b) < 8, "{x} {y}");
    }
}

#[test]
fn turning_counts_in_cells_so_a_bar_turns_round_on_a_wide_picture() {
    // A bar across the middle of 9 × 3, turned a quarter, stands up in the middle column.
    let a = animation(1000, json!([[".........", ".1111111.", "........."]]), json!({ "move": "turn", "runs": 0.25 }));
    let lights = keys(9, 3);
    let quarter = as_rows(&lit(&a, &lights, 999.0), 9);
    assert_eq!(quarter, ["....1....", "....1....", "....1...."]);
    assert_eq!(as_rows(&lit(&a, &lights, 1.0), 9), [".........", ".1111111.", "........."]);
}

#[test]
fn growing_starts_from_nothing_each_run_and_beating_stays_near_its_size() {
    let a = animation(1000, json!([["111", "111", "111"]]), json!({ "move": "grow" }));
    let lights = keys(3, 3);
    assert_eq!(lit(&a, &lights, 10.0).iter().filter(|l| **l).count(), 1, "only the middle at first");
    assert_eq!(lit(&a, &lights, 990.0).iter().filter(|l| **l).count(), 9);
    assert!(!a.tracks[0].goes_on(), "it begins again with each round");
    let shrink = animation(1000, json!([["111", "111", "111"]]), json!({ "move": "shrink" }));
    assert_eq!(lit(&shrink, &lights, 10.0).iter().filter(|l| **l).count(), 9);
    let beat = animation(1000, json!([["111", "111", "111"]]), json!({ "move": "beat" }));
    assert!(beat.tracks[0].goes_on());
    assert!((0..10).all(|k| lit(&beat, &lights, f64::from(k) * 100.0 + 5.0).iter().filter(|l| **l).count() >= 5));
}

#[test]
fn breathing_changes_the_strength_only() {
    let a = animation(1000, json!([["1"]]), json!({ "move": "breathe" }));
    let lights = keys(1, 1);
    let at = |ms: f64| a.draw(&Lights::new(&lights), ms, true)[0];
    assert!(at(10.0).1 < 0.01);
    assert!((at(500.0).1 - 1.0).abs() < 0.01 && at(500.0).0 == Rgb::new(255, 0, 0));
}

#[test]
fn size_shrinks_the_picture_round_the_origin_and_repeat_fills_the_rest() {
    let lights = keys(4, 4);
    let small = animation(1000, json!([["1"]]), json!({ "size": 0.5 }));
    assert_eq!(as_rows(&lit(&small, &lights, 10.0), 4), ["....", ".11.", ".11.", "...."]);
    let corner = animation(1000, json!([["1"]]), json!({ "size": 0.5, "origin": [0, 0] }));
    assert_eq!(as_rows(&lit(&corner, &lights, 10.0), 4), ["11..", "11..", "....", "...."]);
    let tiled = animation(1000, json!([["1.", ".."]]), json!({ "size": 0.5, "origin": [0, 0], "repeat": true }));
    assert_eq!(as_rows(&lit(&tiled, &lights, 10.0), 4), ["1.1.", "....", "1.1.", "...."]);
}

#[test]
fn softness_mixes_between_the_middles_of_neighbouring_cells() {
    let lights = keys(8, 2);
    let hard = animation(1000, json!([["11..", "11.."]]), json!({}));
    let soft = animation(1000, json!([["11..", "11.."]]), json!({ "softness": 1 }));
    let cover = |a: &Animation| a.draw(&Lights::new(&lights), 10.0, true)[..8].iter().map(|(_, c)| (c * 100.0).round() / 100.0).collect::<Vec<_>>();
    assert_eq!(cover(&hard), [1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0]);
    let s = cover(&soft);
    assert!(s[3] < 1.0 && s[4] > 0.0 && s[3] > s[4], "{s:?}");
    assert_eq!(s[1], 1.0);
}

#[test]
fn a_strip_shows_what_each_column_has_and_a_mouse_its_share() {
    // A dot in the third row of column 5 of 8: the strip's light there shows it.
    let frames = json!([["........", "........", ".....1..", "........"]]);
    let a = animation(1000, frames, json!({}));
    let strip = few("strip", &(0..8).map(|i| [i as f32, 0.0]).collect::<Vec<_>>());
    assert_eq!(lit(&a, &strip, 10.0), [false, false, false, false, false, true, false, false]);
    // Two lights, one above the other: the right half of the picture lights the second.
    let mouse = few("mouse", &[[0.0, 0.0], [0.0, 1.0]]);
    assert_eq!(lit(&a, &mouse, 10.0), [false, true]);
    let heart = animation(1000, json!([["..11..", ".1221.", "..11.."]]), json!({}));
    assert_eq!(lit(&heart, &mouse, 10.0), [true, true], "a heart in the middle lights both");
    // Three lights in no line: each its nearest part.
    let three = few("mouse", &[[0.0, 0.0], [1.0, 0.0], [0.5, 1.0]]);
    let corner = animation(1000, json!([["1..", "...", "..."]]), json!({}));
    assert_eq!(lit(&corner, &three, 10.0), [true, false, false]);
    // A fan's ring shows the picture where its lights are: left and right of a bar across.
    let ring: Vec<[f32; 2]> = (0..8).map(|i| { let a = i as f32 * std::f32::consts::TAU / 8.0; [a.cos(), a.sin()] }).collect();
    let fan = few("fan", &ring);
    let bar = animation(1000, json!([["...", "111", "..."]]), json!({}));
    let on = lit(&bar, &fan, 10.0);
    assert!(on[0] && on[4] && !on[2] && !on[6], "{on:?}");
}

#[test]
fn a_share_mixes_the_lit_cells_and_keeps_the_fullest_cover() {
    let a = animation(1000, json!([["1.", "2."]]), json!({}));
    let one = few("mouse", &[[0.0, 0.0]]);
    let (color, cover) = a.draw(&Lights::new(&one), 10.0, true)[0];
    assert_eq!(cover, 1.0);
    assert!(color.r.abs_diff(128) <= 1 && color.b.abs_diff(128) <= 1, "{color:?}");
}

#[test]
fn a_flashing_pattern_is_held_to_three_flashes_a_second() {
    let on_off = animation(1000, json!([["1111"], ["...."]]), json!({ "runs": 20 }));
    let track = &on_off.tracks[0];
    assert_eq!(track.plan().shortest_run_ms, FLASH_MS);
    let lights = keys(4, 1);
    let mut rises = 0;
    let mut was = false;
    for ms in (0..3000).step_by(5) {
        let on = lit(&on_off, &lights, f64::from(ms))[0];
        rises += usize::from(on && !was);
        was = on;
    }
    assert!(rises <= 9 + 1, "{rises} in three seconds");
    // Dim colours, a slide and one still frame don't flash.
    let dim = animation(1000, json!([["1111"], ["...."]]), json!({ "colors": ["#100000"] }));
    assert_eq!(dim.tracks[0].plan().shortest_run_ms, 0.0);
    let slide = animation(1000, json!([["1..........."]]), json!({ "move": "slide", "repeat": true, "runs": 20 }));
    assert_eq!(slide.tracks[0].plan().shortest_run_ms, 0.0);
    let still = animation(1000, json!([["1"]]), json!({}));
    assert_eq!(still.tracks[0].plan(), Default::default());
    assert_eq!(still.still_from(), Some(0.0));
    // Breathing in and out is a flash each run; so is growing from nothing again.
    let breathe = animation(1000, json!([["11"]]), json!({ "move": "breathe" }));
    assert_eq!(breathe.tracks[0].plan().shortest_run_ms, FLASH_MS);
    let grow = animation(1000, json!([["11"]]), json!({ "move": "grow" }));
    assert_eq!(grow.tracks[0].plan().shortest_run_ms, FLASH_MS);
    // A chequer sliding by one cell at a time flashes again and again.
    let checker = animation(1000, json!([["1.1.1.1."]]), json!({ "move": "slide", "repeat": true }));
    assert!(checker.tracks[0].plan().shortest_run_ms >= 3.0 * FLASH_MS, "{:?}", checker.tracks[0].plan());
}

#[test]
fn laid_over_lights_it_draws_as_light_by_light() {
    // The fast way for many lights and the way over bare cells agree on devices with keys.
    let a = animation(1200, json!([["..11..", ".1221.", "..11.."], ["......", "..11..", "......"]]),
        json!({ "fade": 0.3, "move": "sway", "angle": 20, "softness": 0.4 }));
    let lights = keys(6, 3);
    let laid = Lights::new(&lights);
    let cells: Vec<Cell> = laid.fitted().to_vec();
    for ms in [0.0, 130.0, 450.0, 777.0, 1100.0] {
        assert_eq!(a.draw(&laid, ms, true), a.draw_cells(&cells, ms, true), "{ms}");
    }
    let placed = Placed::new(&a, &laid, |_| true);
    assert_eq!(placed.plans(), a.plans().as_slice());
}

/// Eight pattern tracks of 32 frames (24 × 16, the most cells there may be) over 1000
/// lights, per picture, beside eight waves:
/// `cargo test -p candela-core --release -- --ignored --nocapture what_a_pattern_costs`.
#[test]
#[ignore = "a measurement"]
fn what_a_pattern_costs() {
    let frame = |k: usize| -> Vec<String> {
        (0..16).map(|r| (0..24).map(|c| if (c + r + k) % 5 < 2 { char::from(b'1' + ((c / 6 + k) % 8) as u8) } else { '.' }).collect()).collect()
    };
    let frames: Vec<Vec<String>> = (0..8).map(frame).collect();
    let mut lights = keys(25, 36);
    lights.extend(few("strip", &(0..60).map(|i| [i as f32, 0.0]).collect::<Vec<_>>()));
    lights.extend(few("fan", &(0..40).map(|i| { let a = i as f32 * std::f32::consts::TAU / 40.0; [a.cos(), a.sin()] }).collect::<Vec<_>>()));
    assert_eq!(lights.len(), 1000);
    let moves = ["none", "slide", "sway", "turn", "grow", "beat", "breathe", "slide"];
    let patterns: Vec<serde_json::Value> = moves
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let frames: Vec<Vec<String>> = (0..32).map(|k| frames[(k + i) % 8].clone()).collect();
            json!({ "motion": "pattern", "colors": ["#ff0000", "#00ff00", "#0000ff", "#ffffff", "#ff00ff", "#00ffff", "#ffff00", "#808080"],
                    "softness": if i % 2 == 0 { 0.0 } else { 0.5 }, "angle": 30 * i, "opacity": 0.8,
                    "pattern": { "frames": frames, "move": m, "fade": 0.3, "repeat": i % 3 == 0 } })
        })
        .collect();
    let pats: Animation = serde_json::from_value(json!({ "duration_ms": 4000, "tracks": patterns })).unwrap();
    pats.validate().unwrap();
    let waves: Vec<serde_json::Value> = (0..8).map(|i| json!({ "motion": "wave", "angle": 30 * i, "opacity": 0.8 })).collect();
    let waves: Animation = serde_json::from_value(json!({ "duration_ms": 4000, "tracks": waves })).unwrap();
    let laid = Lights::new(&lights);
    for (name, a) in [("patterns", &pats), ("waves", &waves)] {
        let started = std::time::Instant::now();
        let placed = Placed::new(a, &laid, |_| true);
        let laying = started.elapsed();
        let started = std::time::Instant::now();
        let mut sum = 0.0f32;
        let pictures = 600;
        for k in 0..pictures {
            a.draw_placed(&placed, f64::from(k) * 16.7, true, |_, _, cover| sum += cover);
        }
        let each = started.elapsed() / pictures;
        println!("{name}: laid in {laying:?}, {each:?} a picture ({sum:.0})");
    }
}

