//! Renderer checks: pixel probes on known layouts, and end-to-end JPEG output.

use super::*;
use crate::encode::{Subsampling, encode_jpeg, jpeg_info};
use crate::picture::Picture;
use std::collections::HashMap;
use std::sync::Arc;

fn layout(json: &str) -> Layout {
    serde_json::from_str(json).unwrap()
}

fn values(pairs: &[(&str, f64)]) -> HashMap<String, f64> {
    pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
}

fn near(a: [u8; 3], b: [u8; 3], tol: i32) -> bool {
    a.iter()
        .zip(b.iter())
        .all(|(x, y)| (*x as i32 - *y as i32).abs() <= tol)
}

/// A point on a circle, angle clockwise from 12 o'clock.
fn polar(cx: f32, cy: f32, r: f32, deg: f32) -> (u32, u32) {
    let a = deg.to_radians();
    ((cx + r * a.sin()).round() as u32, (cy - r * a.cos()).round() as u32)
}

const NO_SMOOTHING_RING: &str = r##"{ "smoothing_ms": 0,
  "background": { "type": "solid", "color": "#102030" },
  "elements": [ { "type": "ring", "value": "v", "min": 0, "max": 100,
    "center": [0.5, 0.5], "radius": 0.4, "thickness": 0.08, "start_angle": 0, "sweep": 360,
    "round_caps": false, "track": "#404040", "colors": [ { "pos": 0, "color": "#ff0000" } ] } ] }"##;

#[test]
fn ring_fills_clockwise_from_its_start() {
    let mut r = Renderer::new(200, 200, LcdShape::Rectangle, layout(NO_SMOOTHING_RING)).unwrap();
    let f = r.render(&values(&[("v", 50.0)]));
    let (cx, cy, rad) = (100.0, 100.0, 80.0);
    // Filled from 12 o'clock clockwise to 6 o'clock: the right side is red.
    for deg in [20.0, 90.0, 160.0] {
        let (x, y) = polar(cx, cy, rad, deg);
        assert!(near(f.pixel(x, y).unwrap(), [255, 0, 0], 2), "{deg}°: {:?}", f.pixel(x, y));
    }
    // The left side shows the track.
    for deg in [200.0, 270.0, 340.0] {
        let (x, y) = polar(cx, cy, rad, deg);
        assert!(near(f.pixel(x, y).unwrap(), [0x40, 0x40, 0x40], 2), "{deg}°");
    }
    // Background in the middle and the corners.
    assert_eq!(f.pixel(100, 100), Some([0x10, 0x20, 0x30]));
    assert_eq!(f.pixel(2, 2), Some([0x10, 0x20, 0x30]));
    // No value: track only.
    let f = r.render(&values(&[]));
    let (x, y) = polar(cx, cy, rad, 90.0);
    assert!(near(f.pixel(x, y).unwrap(), [0x40, 0x40, 0x40], 2));
    // Out of range clamps.
    let f = r.render(&values(&[("v", 500.0)]));
    let (x, y) = polar(cx, cy, rad, 300.0);
    assert!(near(f.pixel(x, y).unwrap(), [255, 0, 0], 2));
}

#[test]
fn ring_gradient_runs_along_the_arc() {
    let json = NO_SMOOTHING_RING.replace(
        r##""colors": [ { "pos": 0, "color": "#ff0000" } ]"##,
        r##""gradient": true, "colors": [ { "pos": 0, "color": "#ff0000" }, { "pos": 1, "color": "#0000ff" } ]"##,
    );
    let mut r = Renderer::new(200, 200, LcdShape::Rectangle, layout(&json)).unwrap();
    let f = r.render(&values(&[("v", 100.0)]));
    let probe = |deg: f32| {
        let (x, y) = polar(100.0, 100.0, 80.0, deg);
        f.pixel(x, y).unwrap()
    };
    let start = probe(10.0);
    let mid = probe(180.0);
    let end = probe(350.0);
    assert!(start[0] > 220 && start[2] < 40, "start {start:?}");
    assert!(end[2] > 220 && end[0] < 40, "end {end:?}");
    assert!((90..170).contains(&mid[0]) && (90..170).contains(&mid[2]), "mid {mid:?}");
    // A 270° arc from -135° keeps the gradient on the arc: the first colour at its
    // start, the last at its end.
    let json = json
        .replace(r#""start_angle": 0, "sweep": 360"#, r#""start_angle": -135, "sweep": 270"#);
    let mut r = Renderer::new(200, 200, LcdShape::Rectangle, layout(&json)).unwrap();
    let f = r.render(&values(&[("v", 100.0)]));
    let (x, y) = polar(100.0, 100.0, 80.0, -125.0);
    let p = f.pixel(x, y).unwrap();
    assert!(p[0] > 200 && p[2] < 60, "{p:?}");
    let (x, y) = polar(100.0, 100.0, 80.0, 125.0);
    let p = f.pixel(x, y).unwrap();
    assert!(p[2] > 200 && p[0] < 60, "{p:?}");
}

#[test]
fn bars_fill_from_the_start() {
    let json = r##"{ "smoothing_ms": 0, "background": { "type": "solid", "color": "#000000" },
      "elements": [
        { "type": "bar", "value": "a", "rect": [0.1, 0.1, 0.8, 0.2], "rounding": 0,
          "track": "#202020", "colors": [ { "pos": 0, "color": "#00ff00" } ] },
        { "type": "bar", "value": "b", "rect": [0.1, 0.5, 0.2, 0.4], "rounding": 0, "vertical": true,
          "track": "#202020", "colors": [ { "pos": 0, "color": "#0000ff" }, { "pos": 1, "color": "#ff0000" } ] } ] }"##;
    let mut r = Renderer::new(100, 100, LcdShape::Rectangle, layout(json)).unwrap();
    let f = r.render(&values(&[("a", 25.0), ("b", 100.0)]));
    assert_eq!(f.pixel(15, 20), Some([0, 255, 0]));
    assert_eq!(f.pixel(28, 20), Some([0, 255, 0]));
    assert_eq!(f.pixel(32, 20), Some([0x20, 0x20, 0x20]));
    assert_eq!(f.pixel(85, 20), Some([0x20, 0x20, 0x20]));
    // Vertical bar at 100 % takes the colour at the top of its range.
    assert_eq!(f.pixel(20, 55), Some([255, 0, 0]));
    assert_eq!(f.pixel(20, 85), Some([255, 0, 0]));
    let f = r.render(&values(&[("a", 25.0), ("b", 50.0)]));
    assert_eq!(f.pixel(20, 55), Some([0x20, 0x20, 0x20]));
    assert_eq!(f.pixel(20, 85), Some([128, 0, 128]));
}

#[test]
fn values_and_text_draw_ink_and_dashes() {
    let json = r##"{ "background": { "type": "solid", "color": "#000000" },
      "elements": [
        { "type": "value", "value": "t", "pos": [0.5, 0.4], "size": 0.3, "unit": "°C", "label": "CPU" },
        { "type": "text", "text": "GPU {g:1}", "pos": [0.5, 0.85], "size": 0.08, "color": "#00ff00" } ] }"##;
    let mut r = Renderer::new(240, 240, LcdShape::Rectangle, layout(json)).unwrap();
    let ink = |f: &Frame, y0: u32, y1: u32, ch: usize| {
        (0..240)
            .flat_map(|x| (y0..y1).map(move |y| (x, y)))
            .filter(|&(x, y)| f.pixel(x, y).unwrap()[ch] > 128)
            .count()
    };
    let f = r.render(&values(&[("t", 42.0), ("g", 61.25)]));
    let digits = ink(&f, 70, 125, 0);
    assert!(digits > 600, "number ink {digits}");
    assert!(ink(&f, 25, 60, 0) > 40, "label ink");
    assert!(ink(&f, 190, 220, 1) > 100, "text ink");
    // Missing values show "--", which has much less ink than "42".
    let f = r.render(&values(&[]));
    let dashes = ink(&f, 70, 125, 0);
    assert!(dashes > 0 && dashes < digits / 2, "dashes {dashes} vs digits {digits}");
}

#[test]
fn templates() {
    let v = values(&[("cpu.temp", 45.67), ("neg", -0.2)]);
    assert_eq!(format_template("CPU {cpu.temp}°", &v), "CPU 46°");
    assert_eq!(format_template("{cpu.temp:2} / {missing:1}", &v), "45.67 / --");
    assert_eq!(format_template("{{literal}} {neg}", &v), "{literal} 0");
    assert_eq!(format_template("open {brace", &v), "open {brace");
    assert_eq!(template_bindings("A {x} B {y:2} {{z}}"), vec!["x", "y"]);
    assert_eq!(format_number(Some(f64::NAN), 1), "--");
    assert_eq!(format_number(Some(-3.0), 0), "-3");
    let closure = |n: &str| (n == "a").then_some(1.5);
    assert_eq!(format_template("{a:1}", &closure), "1.5");
}

/// An exact sensor's name has colons and slashes of its own: a text shows it, with or
/// without decimals, and every field can be given another name.
#[test]
fn a_text_shows_an_exact_sensor_and_can_be_bound_to_another() {
    let (pin, coolant) = ("sensor:wireview/20A1B2C3D4E5/pin1_current", "sensor:nzxt_kraken:1e71:200e:ABC123/coolant");
    let v = values(&[(pin, 8.31), (coolant, 31.4), ("sensor:loose", 2.0), ("gpu.temp", 55.0)]);
    let t = format!("{{{pin}:1}} A · {{{coolant}}} · {{sensor:loose:1}} · {{{{gpu.temp}}}} {{gpu.temp}}");
    assert_eq!(format_template(&t, &v), "8.3 A · 31 · 2.0 · {gpu.temp} 55");
    assert_eq!(template_bindings(&t), [pin, coolant, "sensor:loose", "gpu.temp"]);
    let own = |n: &str| n.starts_with("sensor:").then(|| format!("sensor:own/{}", n.rsplit('/').next().unwrap()));
    assert_eq!(rebind_template(&t, own).unwrap(), "{sensor:own/pin1_current:1} A · {sensor:own/coolant} · {sensor:own/sensor:loose:1} · {{gpu.temp}} {gpu.temp}");
    assert_eq!(rebind_template("{gpu.temp:1} {time:24} open {brace", own), None);
}

/// Numbers and words: the song playing shows as text, whatever the decimals.
struct WithText(HashMap<String, f64>, HashMap<String, String>);

impl Values for WithText {
    fn value(&self, name: &str) -> Option<f64> {
        self.0.get(name).copied()
    }

    fn text(&self, name: &str) -> Option<&str> {
        self.1.get(name).map(String::as_str)
    }
}

#[test]
fn text_values_fill_text_fields() {
    let words = [("media.title", "Paranoid Android"), ("media.artist", "")]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    let v = WithText(values(&[("cpu.temp", 45.0)]), words);
    assert_eq!(format_template("♪ {media.title} · {media.artist:1}", &v), "♪ Paranoid Android · ");
    assert_eq!(format_template("{cpu.temp} {media.album}", &v), "45 --");
    // A text element measures and draws the words.
    let json = r##"{ "smoothing_ms": 0, "background": { "type": "solid", "color": "#000000" },
      "elements": [ { "type": "text", "text": "{media.title}", "pos": [0.5, 0.5], "size": 0.12 } ] }"##;
    let mut r = Renderer::new(200, 200, LcdShape::Rectangle, layout(json)).unwrap();
    let lit = |f: &crate::frame::Frame| (0..200).flat_map(|y| (0..200).map(move |x| (x, y))).filter(|&(x, y)| f.pixel(x, y).is_some_and(|p| p[0] > 128)).count();
    let words = lit(&r.render(&v));
    let dashes = lit(&r.render(&values(&[])));
    assert!(words > 3 * dashes && dashes > 0, "{words} vs {dashes}");
}

#[test]
fn round_screens_are_masked() {
    let json = r##"{ "background": { "type": "solid", "color": "#ffffff" }, "elements": [] }"##;
    let mut round = Renderer::new(100, 100, LcdShape::Round, layout(json)).unwrap();
    let f = round.render(&values(&[]));
    assert_eq!(f.pixel(0, 0), Some([0, 0, 0]));
    assert_eq!(f.pixel(99, 99), Some([0, 0, 0]));
    assert_eq!(f.pixel(50, 50), Some([255, 255, 255]));
    assert_eq!(f.pixel(50, 1), Some([255, 255, 255]));
    // The edge is anti-aliased: some pixel on the diagonal is partly covered.
    assert!((0..50).any(|i| (1..255).contains(&f.pixel(i, i).unwrap()[0])));
    let mut rect = Renderer::new(100, 100, LcdShape::Rectangle, layout(json)).unwrap();
    assert_eq!(rect.render(&values(&[])).pixel(0, 0), Some([255, 255, 255]));
    let mut off = layout(json);
    off.mask_round = false;
    let mut unmasked = Renderer::new(100, 100, LcdShape::Round, off).unwrap();
    assert_eq!(unmasked.render(&values(&[])).pixel(0, 0), Some([255, 255, 255]));
}

#[test]
fn unchanged_pictures_are_skipped() {
    let mut r = Renderer::new(200, 200, LcdShape::Round, layout(NO_SMOOTHING_RING)).unwrap();
    let v = values(&[("v", 30.0)]);
    assert!(r.render_changed_at(&v, Duration::ZERO).is_some());
    assert!(r.render_changed_at(&v, Duration::from_millis(100)).is_none());
    assert!(r.render_changed_at(&values(&[("v", 31.0)]), Duration::from_millis(200)).is_some());
    r.invalidate();
    assert!(r.render_changed_at(&values(&[("v", 31.0)]), Duration::from_millis(300)).is_some());
}

#[test]
fn smoothing_eases_towards_new_values() {
    let json = NO_SMOOTHING_RING.replace(r#""smoothing_ms": 0"#, r#""smoothing_ms": 500"#);
    let mut r = Renderer::new(200, 200, LcdShape::Rectangle, layout(&json)).unwrap();
    let probe = |f: &Frame, deg: f32| {
        let (x, y) = polar(100.0, 100.0, 80.0, deg);
        f.pixel(x, y).unwrap()[0] > 200
    };
    r.render_at(&values(&[("v", 0.0)]), Duration::ZERO);
    // The glide starts with the frame that sees the new reading; 100 ms later the
    // gauge is only part of the way to 100 %.
    let f = r.render_at(&values(&[("v", 100.0)]), Duration::from_millis(100));
    assert!(!probe(&f, 20.0));
    let f = r.render_at(&values(&[("v", 100.0)]), Duration::from_millis(150));
    assert!(probe(&f, 20.0) && !probe(&f, 180.0));
    // After `smoothing_ms` it has arrived, exactly.
    let f = r.render_at(&values(&[("v", 100.0)]), Duration::from_millis(600));
    assert!(probe(&f, 340.0));
}

#[test]
fn sparkline_samples_at_its_interval() {
    let json = r##"{ "background": { "type": "solid", "color": "#000000" },
      "elements": [ { "type": "sparkline", "value": "p", "rect": [0.0, 0.0, 1.0, 1.0],
        "min": 0, "max": 100, "samples": 5, "interval_ms": 1000, "color": "#ffffff", "line_width": 0.04 } ] }"##;
    let mut r = Renderer::new(100, 100, LcdShape::Rectangle, layout(json)).unwrap();
    let lit = |f: &Frame| (0..100 * 100).filter(|i| f.pixel(i % 100, i / 100).unwrap()[0] > 128).count();
    let f = r.render_at(&values(&[("p", 50.0)]), Duration::ZERO);
    assert_eq!(lit(&f), 0, "one sample is not a line");
    // A second frame within the interval adds no sample.
    let f = r.render_at(&values(&[("p", 50.0)]), Duration::from_millis(500));
    assert_eq!(lit(&f), 0);
    let f = r.render_at(&values(&[("p", 100.0)]), Duration::from_millis(1000));
    assert!(lit(&f) > 50);
    // Newest sample at the right edge, at the top (100 of 0..100).
    assert!(f.pixel(98, 3).unwrap()[0] > 128, "{:?}", f.pixel(98, 3));
    for i in 2..10u64 {
        r.render_at(&values(&[("p", 0.0)]), Duration::from_secs(i));
    }
    assert_eq!(r.history[&0].samples.len(), 5);
}

#[test]
fn a_graph_goes_on_while_its_layout_rests() {
    let json = r##"{ "smoothing_ms": 0, "elements": [
        { "type": "text", "text": "x", "pos": [0.5, 0.5], "size": 0.1 },
        { "type": "sparkline", "value": "p", "rect": [0, 0, 1, 1],
          "min": 0, "max": 100, "samples": 5, "interval_ms": 1000, "color": "#ffffff", "line_width": 0.04 } ] }"##;
    let new = || Renderer::new(100, 100, LcdShape::Rectangle, layout(json)).unwrap();
    let (mut shown, mut rested) = (new(), new());
    assert!(rested.has_graphs());
    assert!(!Renderer::new(100, 100, LcdShape::Rectangle, layout(r#"{ "elements": [] }"#)).unwrap().has_graphs());
    let at = |i: u64| (values(&[("p", (i * 20 % 100) as f64)]), Duration::from_millis(i * 500));
    for i in 0..12 {
        let (v, t) = at(i);
        shown.render_at(&v, t);
        // From the third frame on it isn't shown.
        if i == 3 {
            rested.rest();
        }
        if i < 3 { rested.render_at(&v, t); } else { rested.sample(&v, t); }
    }
    let (v, t) = at(12);
    assert_eq!(rested.render_at(&v, t), shown.render_at(&v, t), "as if it had been shown all along");
}

#[test]
fn static_elements_are_drawn_once_into_the_base() {
    let json = r##"{ "smoothing_ms": 0, "background": { "type": "linear_gradient", "angle": 180,
        "stops": [ { "pos": 0, "color": "#000000" }, { "pos": 1, "color": "#0000ff" } ] },
      "elements": [
        { "type": "rect", "rect": [0.0, 0.0, 0.5, 0.5], "fill": "#ff0000" },
        { "type": "bar", "value": "v", "rect": [0.5, 0.5, 0.5, 0.5], "rounding": 0,
          "colors": [ { "pos": 0, "color": "#00ff00" } ] },
        { "type": "text", "text": "STATIC", "pos": [0.5, 0.5], "size": 0.1 } ] }"##;
    let mut r = Renderer::new(100, 100, LcdShape::Rectangle, layout(json)).unwrap();
    let a = r.render(&values(&[("v", 100.0)]));
    assert_eq!(r.base_elements, 1, "only the leading static rect is baked");
    assert_eq!(a.pixel(10, 10), Some([255, 0, 0]));
    assert_eq!(a.pixel(90, 90), Some([0, 255, 0]));
    // Vertical gradient background: darker at the top than at the bottom.
    assert!(a.pixel(90, 5).unwrap()[2] < a.pixel(5, 95).unwrap()[2]);
    let b = r.render(&values(&[("v", 0.0)]));
    assert_ne!(b.pixel(90, 90), Some([0, 255, 0]));
    assert_eq!(b.pixel(10, 10), Some([255, 0, 0]));
}

#[test]
fn image_backgrounds_cover_and_dim() {
    let json = r##"{ "background": { "type": "image", "image": "bg", "fit": "cover", "dim": 0.5 },
      "elements": [ { "type": "image", "image": "logo", "rect": [0.4, 0.4, 0.2, 0.2], "fit": "stretch" } ] }"##;
    let mut r = Renderer::new(100, 50, LcdShape::Rectangle, layout(json)).unwrap();
    // Left half red, right half green, 200×200: cover into 100×50 crops top and bottom.
    let mut rgba = Vec::new();
    for _y in 0..200 {
        for x in 0..200 {
            let c = if x < 100 { [255, 0, 0, 255] } else { [0, 255, 0, 255] };
            rgba.extend_from_slice(&c);
        }
    }
    r.insert_image("bg", &Frame::from_rgba(200, 200, rgba).unwrap());
    r.insert_image("logo", &Frame::solid(4, 4, [0, 0, 255]));
    let f = r.render(&values(&[]));
    assert!(near(f.pixel(10, 25).unwrap(), [128, 0, 0], 3), "{:?}", f.pixel(10, 25));
    assert!(near(f.pixel(90, 25).unwrap(), [0, 128, 0], 3), "{:?}", f.pixel(90, 25));
    assert!(near(f.pixel(50, 25).unwrap(), [0, 0, 255], 3), "{:?}", f.pixel(50, 25));
    // A missing image leaves the background.
    let mut r2 = Renderer::new(100, 50, LcdShape::Rectangle, layout(json)).unwrap();
    assert_eq!(r2.render(&values(&[])).pixel(50, 25), Some([0, 0, 0]));
}

fn ms(v: u64) -> Duration {
    Duration::from_millis(v)
}

/// Two frames, red then green, 100 ms each.
/// Values with the local time.
struct AtTime(HashMap<String, f64>, Option<LocalTime>);

impl Values for AtTime {
    fn value(&self, name: &str) -> Option<f64> {
        self.0.get(name).copied()
    }

    fn local_time(&self) -> Option<LocalTime> {
        self.1
    }
}

/// Wednesday 16 December 2026, 21:30:15, written as on a 24-hour, day-first PC.
const HALF_PAST_NINE: LocalTime = LocalTime {
    year: 2026,
    month: 12,
    day: 16,
    weekday: 2,
    hour: 21,
    minute: 30,
    second: 15,
    twelve_hour: false,
    month_first: false,
};

const BLACK: &str = r##""smoothing_ms": 0, "background": { "type": "solid", "color": "#000000" }"##;

#[test]
fn time_fields_fill_templates_without_being_signals() {
    let v = AtTime(values(&[("cpu.temp", 45.0)]), Some(HALF_PAST_NINE));
    assert_eq!(format_template("{time} {date} {cpu.temp}°", &v), "21:30 Wed 16 Dec 45°");
    assert_eq!(format_template("{time:12} {time.ampm:12}", &v), "9:30 PM");
    assert_eq!(format_template("{time}", &values(&[])), "--:--");
    assert_eq!(template_bindings("{time} {cpu.temp} {date.day} {time.second}"), vec!["cpu.temp"]);
    assert!(template_uses_time("at {time:12}"));
    assert!(!template_uses_time("{cpu.temp} {{time}}"));
    // Whether a text has anything to show, for its fallback.
    assert!(template_has_value("{time}", &v));
    assert!(!template_has_value("{time}", &values(&[])));
    assert!(template_has_value("PUMP", &values(&[])));
    assert!(!template_has_value("{media.title}", &v));
    assert!(template_has_value("{cpu.temp} {media.title}", &v));
    let l = layout(r#"{ "elements": [ { "type": "text", "text": "{time} {gpu.temp}", "pos": [0.5, 0.5], "size": 0.1 } ] }"#);
    assert_eq!(l.bindings(), vec!["gpu.temp"]);
    assert!(l.uses_time() && !l.elements[0].is_static());
}

#[test]
fn clock_values_drive_gauges() {
    let json = format!(
        r##"{{ {BLACK}, "elements": [ {{ "type": "bar", "value": "time.minute", "min": 0, "max": 60,
          "rect": [0, 0, 1, 1], "rounding": 0, "track": "#000000",
          "colors": [ {{ "pos": 0, "color": "#00ff00" }} ] }} ] }}"##
    );
    let l = layout(&json);
    assert!(l.bindings().is_empty() && l.uses_time());
    let mut r = Renderer::new(100, 10, LcdShape::Rectangle, l).unwrap();
    // Half past: half full.
    let f = r.render(&AtTime(values(&[]), Some(HALF_PAST_NINE)));
    assert_eq!(f.pixel(45, 5), Some([0, 255, 0]));
    assert_eq!(f.pixel(55, 5), Some([0, 0, 0]));
    // No time, no value; a signal of the same name doesn't stand in.
    let f = r.render(&values(&[("time.minute", 59.0)]));
    assert_eq!(f.pixel(5, 5), Some([0, 0, 0]));
}

#[test]
fn clock_hands_point_at_the_time() {
    let json = format!(
        r##"{{ {BLACK}, "elements": [ {{ "type": "clock", "center": [0.5, 0.5], "radius": 0.45,
          "width": 0.05, "color": "#ffffff", "second_color": "#ff0000" }} ] }}"##
    );
    let l = layout(&json);
    assert!(l.uses_time() && l.bindings().is_empty() && !l.elements[0].is_static());
    let mut r = Renderer::new(200, 200, LcdShape::Rectangle, l).unwrap();
    let probe = |f: &Frame, deg: f32, frac: f32| {
        let (x, y) = polar(100.0, 100.0, 90.0 * frac, deg);
        f.pixel(x, y).unwrap()
    };
    // 21:30:15: the hour hand halfway from 9 to 10, the minute hand just past the 6,
    // the second hand at the 3, nothing at 12 (no marks without a colour).
    let f = r.render(&AtTime(values(&[]), Some(HALF_PAST_NINE)));
    assert!(near(probe(&f, 285.1, 0.35), [255, 255, 255], 30), "hour {:?}", probe(&f, 285.1, 0.35));
    assert!(near(probe(&f, 181.5, 0.6), [255, 255, 255], 30), "minute {:?}", probe(&f, 181.5, 0.6));
    assert!(near(probe(&f, 90.0, 0.7), [255, 0, 0], 30), "second {:?}", probe(&f, 90.0, 0.7));
    assert_eq!(probe(&f, 0.0, 0.6), [0, 0, 0]);
    // Without a time there are no hands.
    let f = r.render(&values(&[]));
    assert_eq!(probe(&f, 285.1, 0.35), [0, 0, 0]);
    assert_eq!(probe(&f, 90.0, 0.7), [0, 0, 0]);
}

#[test]
fn particles_circle_faster_as_their_value_rises() {
    let json = format!(
        r##"{{ {BLACK}, "elements": [ {{ "type": "particles", "center": [0.5, 0.5], "radius": 0.35,
          "spread": 0, "count": 24, "size": 0.02, "speed": 90, "value": "v", "min": 0, "max": 100,
          "glow": false, "colors": [ {{ "pos": 0, "color": "#ffffff" }} ] }} ] }}"##
    );
    let l = layout(&json);
    l.validate().unwrap();
    assert!(l.moves() && !l.elements[0].is_static());
    let mut r = Renderer::new(200, 200, LcdShape::Rectangle, l).unwrap();
    assert!(r.animates());
    let lit = |f: &Frame| -> Vec<(u32, u32)> {
        (0..200u32)
            .flat_map(|y| (0..200u32).map(move |x| (x, y)))
            .filter(|&(x, y)| f.pixel(x, y).unwrap()[0] > 60)
            .collect()
    };
    let full = values(&[("v", 100.0)]);
    let dots = lit(&r.render_at(&full, Duration::ZERO));
    assert!(!dots.is_empty());
    // All on the circle, 70 px out, give or take a dot.
    for &(x, y) in &dots {
        let d = ((x as f32 - 100.0).powi(2) + (y as f32 - 100.0).powi(2)).sqrt();
        assert!((d - 70.0).abs() < 6.0, "({x}, {y}) {d} px out");
    }
    assert_ne!(lit(&r.render_at(&full, Duration::from_millis(500))), dots, "they move");
    // At the top of the range they turn at the whole speed, at the bottom a fifth.
    let turned = r.orbits[&0].0;
    assert!((turned - 45.0).abs() < 0.01, "{turned}");
    r.render_at(&values(&[("v", 0.0)]), Duration::from_millis(1500));
    assert!((r.orbits[&0].0 - turned - 18.0).abs() < 0.01);
    // After a long pause (the screen was off) they don't leap: a second's turn at most.
    r.render_at(&full, Duration::from_secs(60));
    assert!((r.orbits[&0].0 - turned - 18.0 - 90.0).abs() < 0.01);
    // Limits.
    let bad = |from: &str, to: &str| layout(&json.replace(from, to)).validate().is_err();
    assert!(bad(r#""count": 24"#, r#""count": 0"#));
    assert!(bad(r#""count": 24"#, r#""count": 201"#));
    assert!(bad(r#""speed": 90"#, r#""speed": 4000"#));
    assert!(bad(r#""spread": 0,"#, r#""spread": -0.1,"#));
    assert!(bad(r#""radius": 0.35"#, r#""radius": 0"#));
}

#[test]
fn a_full_gradient_ring_keeps_its_first_colour_at_the_start() {
    let json = NO_SMOOTHING_RING.replace(r#""round_caps": false"#, r#""round_caps": true"#).replace(
        r##""colors": [ { "pos": 0, "color": "#ff0000" } ]"##,
        r##""gradient": true, "colors": [ { "pos": 0, "color": "#ff0000" }, { "pos": 1, "color": "#0000ff" } ]"##,
    );
    let mut r = Renderer::new(200, 200, LcdShape::Rectangle, layout(&json)).unwrap();
    let f = r.render(&values(&[("v", 50.0)]));
    // The round cap reaches back past 12 o'clock: red as the start, not blue as the end.
    let (x, y) = polar(100.0, 100.0, 80.0, -3.0);
    let p = f.pixel(x, y).unwrap();
    assert!(p[0] > 200 && p[2] < 60, "{p:?}");
}

#[test]
fn rect_gradients_shade_across_the_rectangle() {
    let json = format!(
        r##"{{ {BLACK}, "elements": [
          {{ "type": "rect", "rect": [0, 0, 1, 0.5], "fill": "#00ff00",
            "stops": [ {{ "pos": 0, "color": "#000000" }}, {{ "pos": 1, "color": "#ffffff" }} ] }},
          {{ "type": "rect", "rect": [0, 0.5, 1, 0.5], "angle": 90,
            "stops": [ {{ "pos": 0, "color": "#000000" }}, {{ "pos": 1, "color": "#ffffff" }} ] }} ] }}"##
    );
    let mut r = Renderer::new(100, 100, LcdShape::Rectangle, layout(&json)).unwrap();
    let f = r.render(&values(&[]));
    // Top: downwards, the stops taking the place of the fill. Bottom: left to right.
    let (top, bottom) = (f.pixel(50, 2).unwrap(), f.pixel(50, 47).unwrap());
    assert!(top[0] < 40 && bottom[0] > 215 && top[1] == top[0], "{top:?} {bottom:?}");
    let (left, right) = (f.pixel(2, 75).unwrap(), f.pixel(97, 75).unwrap());
    assert!(left[0] < 40 && right[0] > 215, "{left:?} {right:?}");
}

#[test]
fn text_falls_back_when_none_of_its_fields_has_a_value() {
    let json = format!(
        r##"{{ {BLACK}, "elements": [ {{ "type": "text", "text": "{{media.title}}",
          "fallback": "Nothing playing", "pos": [0.5, 0.5], "size": 0.1 }} ] }}"##
    );
    let lit = |f: &Frame| (0..200 * 100).filter(|i| f.pixel(i % 200, i / 200).unwrap()[0] > 128).count();
    let draw = |json: &str, v: &dyn Values| lit(&Renderer::new(200, 100, LcdShape::Rectangle, layout(json)).unwrap().render(v));
    let fallback = draw(&json, &values(&[]));
    let dashes = draw(&json.replace(r#""fallback": "Nothing playing","#, ""), &values(&[]));
    assert!(fallback > 3 * dashes && dashes > 0, "{fallback} vs {dashes}");
    assert_eq!(draw(&json.replace("Nothing playing", ""), &values(&[])), 0, "an empty fallback shows nothing");
    let title = [("media.title".to_string(), "Hi".to_string())].into_iter().collect();
    let hi = draw(&json, &WithText(values(&[]), title));
    assert!(hi > 0 && hi < fallback, "{hi} vs {fallback}");
}

#[test]
fn values_shrink_to_their_widest() {
    let json = format!(
        r##"{{ {BLACK}, "elements": [ {{ "type": "value", "value": "v", "pos": [0.05, 0.5], "size": 0.8,
          "unit": "%", "align": "left", "max_width": 0.3 }} ] }}"##
    );
    let right_edge = |json: &str| {
        let mut r = Renderer::new(400, 100, LcdShape::Rectangle, layout(json)).unwrap();
        let f = r.render(&values(&[("v", 100.0)]));
        (0..400).filter(|&x| (0..100).any(|y| f.pixel(x, y).unwrap()[0] > 128)).max().unwrap()
    };
    // "100%" 80 px tall is wider than 120 px: it shrinks to fit from x = 20.
    assert!(right_edge(&json) <= 20 + 120 + 2, "{}", right_edge(&json));
    assert!(right_edge(&json.replace(r#", "max_width": 0.3"#, "")) > 20 + 150);
}

#[test]
fn new_elements_round_trip_and_leave_out_their_defaults() {
    let json = r##"{ "elements": [
        { "type": "clock", "center": [0.5, 0.5], "radius": 0.4, "ticks": "#c0c0c0" },
        { "type": "particles", "center": [0.5, 0.5], "radius": 0.4, "value": "cpu.load" },
        { "type": "rect", "rect": [0, 0, 1, 0.3],
          "stops": [ { "pos": 0, "color": "#00000080" }, { "pos": 1, "color": "#00000000" } ] },
        { "type": "rect", "rect": [0, 0, 1, 0.3], "fill": "#ff0000" },
        { "type": "text", "text": "{media.title}", "pos": [0.5, 0.5], "size": 0.1, "fallback": "Nothing playing" },
        { "type": "value", "value": "cpu.temp", "pos": [0.5, 0.5], "size": 0.2, "max_width": 0.4 },
        { "type": "text", "text": "A", "pos": [0.5, 0.5], "size": 0.1 },
        { "type": "value", "value": "v", "pos": [0.5, 0.5], "size": 0.1 } ] }"##;
    let l = layout(json);
    l.validate().unwrap();
    let out = serde_json::to_value(&l).unwrap();
    assert_eq!(serde_json::from_value::<Layout>(out.clone()).unwrap(), l);
    let e = &out["elements"];
    assert!(e[0].get("second_color").is_none() && e[0]["ticks"].is_string() && e[0]["width"].is_number());
    assert!(e[1]["value"] == "cpu.load" && e[1]["count"] == 48 && e[1]["glow"] == true);
    assert!(e[2].get("angle").is_none() && e[2]["stops"].as_array().unwrap().len() == 2);
    assert!(e[3].get("stops").is_none() && e[3].get("angle").is_none());
    assert!(e[4]["fallback"] == "Nothing playing" && e[5]["max_width"].is_number());
    // Texts and values without them keep the shape they always had.
    assert!(e[6].get("fallback").is_none() && e[7].get("max_width").is_none());
    // A clock needs a size, as everything else.
    let mut bad = l.clone();
    if let Element::Clock(c) = &mut bad.elements[0] {
        c.radius = 0.0;
    }
    assert!(bad.validate().is_err());
}

#[test]
fn round_screens_cut_bands_without_a_warning() {
    let l = layout(
        r##"{ "elements": [
        { "type": "rect", "rect": [0, 0.6, 1, 0.4], "fill": "#00000080" },
        { "type": "rect", "rect": [0, 0.6, 0.5, 0.4], "fill": "#00000080" },
        { "type": "rect", "rect": [0, 0.6, 1, 0.4], "fill": "#00000080", "stroke": "#ffffff" },
        { "type": "rect", "rect": [0.2, 0, 0.1, 1], "fill": "#00000080" } ] }"##,
    );
    assert_eq!(
        l.lint(480, 480, LcdShape::Round),
        vec!["element 1 may be cut off by the round screen", "element 2 may be cut off by the round screen"]
    );
    // Clock speeds and fan speeds are measured with four digits, other numbers three.
    let font = crate::render::text::Font::embedded();
    let width = |text: &str| {
        let l = layout(&format!(r#"{{ "elements": [ {{ "type": "text", "text": "{text}", "pos": [0.5, 0.5], "size": 0.1 }} ] }}"#));
        let b = l.elements[0].bounds(1.0, 1.0, &font);
        b[2] - b[0]
    };
    assert!(width("{cpu.clock}") > width("{cpu.temp}") * 1.25);
    assert!(width("{aio.pump_rpm}") > width("{aio.coolant_temp}") * 1.25);
}

fn red_green() -> Arc<Picture> {
    let frame = |c: [u8; 4]| (c.repeat(16), ms(100));
    Arc::new(Picture::animation(4, 4, vec![frame([255, 0, 0, 255]), frame([0, 255, 0, 255])]).unwrap())
}

#[test]
fn animated_pictures_play_at_their_timing() {
    let json = r##"{ "background": { "type": "image", "image": "anim", "fit": "stretch" },
      "elements": [ { "type": "value", "value": "v", "pos": [0.5, 0.9], "size": 0.1 } ] }"##;
    let mut r = Renderer::new(40, 40, LcdShape::Rectangle, layout(json)).unwrap();
    r.insert_picture("anim", red_green());
    let v = values(&[("v", 1.0)]);
    let f = r.render_changed_at(&v, ms(0)).unwrap();
    assert_eq!(f.pixel(5, 5), Some([255, 0, 0]));
    // Same frame, same values: nothing new to send.
    assert!(!r.pictures_change_at(ms(50)));
    assert!(r.render_changed_at(&v, ms(50)).is_none());
    assert_eq!(r.next_picture_change(ms(50)), Some(ms(100)));
    // The next frame redraws the background under the live value.
    assert!(r.pictures_change_at(ms(100)));
    let f = r.render_changed_at(&v, ms(120)).unwrap();
    assert_eq!(f.pixel(5, 5), Some([0, 255, 0]));
    assert_eq!(r.next_picture_change(ms(120)), Some(ms(200)));
    // It loops.
    assert_eq!(r.render_changed_at(&v, ms(205)).unwrap().pixel(5, 5), Some([255, 0, 0]));
    // Without the picture there is nothing to wait for.
    r.remove_image("anim");
    assert_eq!(r.next_picture_change(ms(300)), None);
    assert_eq!(r.render_at(&v, ms(300)).pixel(5, 5), Some([0, 0, 0]));
}

#[test]
fn pictures_the_layout_does_not_draw_change_nothing() {
    let json = r##"{ "background": { "type": "solid", "color": "#000000" }, "elements": [] }"##;
    let mut r = Renderer::new(20, 20, LcdShape::Rectangle, layout(json)).unwrap();
    r.insert_picture("anim", red_green());
    r.render_at(&values(&[]), ms(0));
    assert!(!r.pictures_change_at(ms(150)));
    assert_eq!(r.next_picture_change(ms(0)), None);
}

#[test]
fn clear_parts_of_pictures_show_what_is_behind() {
    let json = r##"{ "background": { "type": "solid", "color": "#0000ff" },
      "elements": [ { "type": "image", "image": "half", "rect": [0, 0, 1, 1], "fit": "stretch" } ] }"##;
    let mut r = Renderer::new(40, 20, LcdShape::Rectangle, layout(json)).unwrap();
    let half = Picture::still(2, 1, vec![255, 0, 0, 255, 0, 0, 0, 0]).unwrap();
    r.insert_picture("half", Arc::new(half));
    let f = r.render(&values(&[]));
    assert_eq!(f.pixel(2, 10), Some([255, 0, 0]));
    assert_eq!(f.pixel(37, 10), Some([0, 0, 255]));
}

#[test]
fn big_pictures_are_scaled_to_how_they_are_drawn() {
    let json = r##"{ "elements": [
      { "type": "image", "image": "big", "rect": [0.1, 0.1, 0.4, 0.4], "fit": "cover" },
      { "type": "image", "image": "anim", "rect": [0.5, 0.5, 0.5, 0.5], "fit": "contain" } ] }"##;
    let mut r = Renderer::new(100, 100, LcdShape::Rectangle, layout(json)).unwrap();
    let big = Picture::still(400, 200, [10, 20, 30, 255].repeat(400 * 200)).unwrap();
    r.insert_picture("big", Arc::new(big));
    // Covers 40×40: 80×40 is enough.
    assert_eq!((r.images["big"].pixmap.width(), r.images["big"].pixmap.height()), (80, 40));
    // An animation drawn at a fifth of its size is scaled; at three quarters it isn't.
    let anim = |side: u32| {
        let frame = |v: u8| ([v, v, v, 255].repeat((side * side) as usize), ms(100));
        Arc::new(Picture::animation(side, side, vec![frame(0), frame(255)]).unwrap())
    };
    r.insert_picture("anim", anim(250));
    assert_eq!(r.images["anim"].pixmap.width(), 50);
    r.insert_picture("anim", anim(66));
    assert_eq!(r.images["anim"].pixmap.width(), 66);
    let f = r.render_at(&values(&[]), ms(0));
    assert_eq!(f.pixel(30, 30), Some([10, 20, 30]));
    assert_eq!(r.render_at(&values(&[]), ms(100)).pixel(75, 75), Some([255, 255, 255]));
}

#[test]
fn rendered_presets_encode_to_valid_jpegs() {
    let v = values(&[
        ("cpu.temp", 67.0),
        ("cpu.load", 34.0),
        ("gpu.temp", 58.0),
        ("gpu.load", 92.0),
        ("gpu.power", 412.0),
        ("mem.load", 48.0),
    ]);
    for (w, h, shape) in [
        (480, 480, LcdShape::Round),
        (480, 480, LcdShape::Rectangle),
        (720, 1280, LcdShape::Rectangle),
        (1920, 480, LcdShape::Rectangle),
    ] {
        let mut r = Renderer::new(w, h, shape, defaults::default_layout(w, h, shape)).unwrap();
        let f = r.render(&v);
        assert_eq!((f.width(), f.height()), (w, h));
        let jpeg = encode_jpeg(&f, 85, Subsampling::S420, true).unwrap();
        let info = jpeg_info(&jpeg).unwrap();
        assert_eq!((info.width as u32, info.height as u32), (w, h));
        let mut d = jpeg_decoder::Decoder::new(&jpeg[..]);
        let px = d.decode().unwrap();
        assert_eq!(px.len(), (w * h * 3) as usize);
        // Not a blank frame: plenty of bright pixels from gauges and text.
        let bright = px.chunks(3).filter(|p| p.iter().any(|c| *c > 150)).count();
        assert!(bright > (w * h / 100) as usize, "{w}x{h} {shape:?}: {bright}");
        if shape == LcdShape::Round {
            assert!(px[..3].iter().all(|c| *c < 8), "corner masked");
        }
    }
}

/// Measures render + encode cost. Run with
/// `cargo test -p candela-lcd --release -- --ignored --nocapture render_cost`
/// (debug builds are many times slower).
#[test]
#[ignore]
fn render_cost() {
    let frames = 30u32;
    for (w, h, shape) in [
        (480, 480, LcdShape::Round),
        (480, 480, LcdShape::Rectangle),
        (720, 1280, LcdShape::Rectangle),
        (1080, 2288, LcdShape::Rectangle),
        (1920, 480, LcdShape::Rectangle),
    ] {
        let mut r = Renderer::new(w, h, shape, defaults::default_layout(w, h, shape)).unwrap();
        let (mut render, mut encode, mut bytes) = (Duration::ZERO, Duration::ZERO, 0usize);
        for i in 0..frames {
            let v = values(&[
                ("cpu.temp", 40.0 + i as f64),
                ("cpu.load", (i * 3) as f64),
                ("gpu.temp", 50.0 + i as f64 / 2.0),
                ("gpu.load", 90.0),
                ("gpu.power", 300.0 + (i * 7) as f64),
                ("mem.load", 48.0),
            ]);
            let t0 = Instant::now();
            let f = r.render_at(&v, Duration::from_millis(i as u64 * 100));
            let t1 = Instant::now();
            let out = if w == 1080 {
                crate::encode::encode_png_rgba(&f, 1)
            } else {
                encode_jpeg(&f, 85, Subsampling::S420, true).unwrap()
            };
            encode += t1.elapsed();
            render += t1 - t0;
            bytes += out.len();
        }
        let per = |d: Duration| d.as_secs_f64() * 1000.0 / frames as f64;
        println!(
            "{w}x{h} {shape:?}: render {:.2} ms, encode {:.2} ms, {} KB/frame; at 10 fps {:.1} % of one core",
            per(render),
            per(encode),
            bytes / frames as usize / 1024,
            (per(render) + per(encode)) * 10.0 / 10.0
        );
    }
}

/// Sample values for previews: a busy PC, a song with its cover and spectrum, and
/// the clock at 14:07:33 on Wednesday 16 December 2026.
#[derive(Clone)]
struct Sample {
    numbers: HashMap<String, f64>,
    texts: HashMap<String, String>,
    time: Option<LocalTime>,
}

impl Values for Sample {
    fn value(&self, name: &str) -> Option<f64> {
        self.numbers.get(name).copied()
    }

    fn text(&self, name: &str) -> Option<&str> {
        self.texts.get(name).map(String::as_str)
    }

    fn local_time(&self) -> Option<LocalTime> {
        self.time
    }
}

const SAMPLE_TIME: LocalTime = LocalTime {
    year: 2026,
    month: 12,
    day: 16,
    weekday: 2,
    hour: 14,
    minute: 7,
    second: 33,
    twelve_hour: false,
    month_first: false,
};

/// The sample values, wobbling with `i` (for the graphs' history) or as they are.
fn sample(i: Option<u64>) -> Sample {
    // Wobbles that die away at frame 90, where the history ends and the last values
    // take over, so the charts run smoothly into them.
    let (w, v) = i.map_or((0.0, 0.0), |i| {
        let k = i as f64 - 90.0;
        ((k / 7.0).sin(), (k / 13.0).sin())
    });
    let mut numbers = values(&[
        ("cpu.temp", 64.0 + 6.0 * w),
        ("cpu.load", 23.0 + 15.0 * v.abs()),
        ("cpu.clock", 4875.0 + 150.0 * w),
        ("cpu.power", 88.0 + 25.0 * v),
        ("gpu.temp", 71.0 + 4.0 * w),
        ("gpu.hotspot", 84.0 + 5.0 * w),
        ("gpu.vram_temp", 76.0 + 2.0 * v),
        ("gpu.load", 97.0 - 8.0 * v.abs()),
        ("gpu.clock", 2715.0 + 45.0 * w),
        ("gpu.power", 312.0 + 60.0 * w),
        ("gpu.fan", 58.0 + 4.0 * v),
        ("gpu.vram_load", 63.0),
        ("gpu.power_load", 85.0),
        ("mem.load", 41.0 + 3.0 * v),
        ("aio.coolant_temp", 31.4 + 0.8 * v),
        ("aio.pump_rpm", 2650.0),
        ("aio.fan_rpm", 1180.0),
        ("audio.level", 0.62 + 0.2 * w),
        ("media.playing", 1.0),
    ]);
    let bands = [0.82, 0.9, 0.74, 0.66, 0.71, 0.58, 0.5, 0.55, 0.47, 0.4, 0.44, 0.36, 0.3, 0.27, 0.22, 0.16];
    for (k, b) in bands.iter().enumerate() {
        numbers.insert(format!("audio.band.{k}"), b + 0.08 * (w + k as f64).sin());
    }
    let texts = [("media.title", "Midnight Circuit"), ("media.artist", "The Lumen Quartet")]
        .iter()
        .map(|(k, t)| (k.to_string(), t.to_string()))
        .collect();
    Sample {
        numbers,
        texts,
        time: Some(SAMPLE_TIME),
    }
}

/// How long every preset takes to draw at its kind's usual size, with sample
/// values (no encoding; run it in a release build):
/// `cargo test -p candela-lcd --release -- --ignored preset_render_cost --nocapture`.
#[test]
#[ignore]
fn preset_render_cost() {
    let last = sample(None);
    let frames = 30u32;
    for p in defaults::presets() {
        let (w, h) = defaults::sizes(p.suits)[0];
        let mut r = Renderer::new(w, h, defaults::shape(p.suits), p.layout.clone()).unwrap();
        let t0 = Instant::now();
        for i in 0..frames {
            r.render_at(&last, Duration::from_millis(u64::from(i) * 100));
        }
        let ms = t0.elapsed().as_secs_f64() * 1000.0 / f64::from(frames);
        println!("{:<20} {w}x{h}: {ms:.2} ms a frame", p.id);
    }
}

/// A made-up album cover: a dusk sky with a low sun and rings.
fn sample_cover() -> Picture {
    let n = 600u32;
    let mut rgba = Vec::with_capacity((n * n * 4) as usize);
    for y in 0..n {
        for x in 0..n {
            let (fx, fy) = (x as f32 / n as f32, y as f32 / n as f32);
            let mix = |a: [f32; 3], b: [f32; 3], t: f32| [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t.clamp(0.0, 1.0));
            let sky = if fy < 0.55 {
                mix([38.0, 22.0, 92.0], [214.0, 70.0, 128.0], fy / 0.55)
            } else {
                mix([214.0, 70.0, 128.0], [255.0, 168.0, 82.0], (fy - 0.55) / 0.45)
            };
            let d = ((fx - 0.5).powi(2) + (fy - 0.6).powi(2)).sqrt();
            let ring = ((d * 46.0).sin() * 0.5 + 0.5) * (0.5 - d).max(0.0) * 0.5;
            let sun = (1.0 - ((d - 0.16) / 0.012).clamp(0.0, 1.0)) * (fy < 0.72) as u8 as f32;
            let c = mix(mix(sky, [255.0, 236.0, 170.0], ring), [255.0, 214.0, 120.0], sun);
            rgba.extend(c.map(|v| v.round() as u8));
            rgba.push(255);
        }
    }
    Picture::still(n, n, rgba).unwrap()
}

/// A made-up bright photo, the hardest picture to read text on: a pale sky with
/// a white cloud over green hills.
fn sample_photo() -> Picture {
    let (w, h) = (1600u32, 1000u32);
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
            let mix = |a: [f32; 3], b: [f32; 3], t: f32| [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t.clamp(0.0, 1.0));
            let ridge = 0.62 + 0.06 * (fx * 7.0).sin() + 0.03 * (fx * 17.0 + 1.0).sin();
            let c = if fy > ridge {
                mix([118.0, 184.0, 92.0], [52.0, 110.0, 46.0], (fy - ridge) / (1.0 - ridge))
            } else {
                let sky = mix([120.0, 182.0, 255.0], [238.0, 246.0, 255.0], fy / ridge);
                let cloud = ((fx - 0.35) / 0.22).powi(2) + ((fy - 0.33) / 0.1).powi(2);
                mix(sky, [255.0, 255.0, 255.0], 1.0 - cloud)
            };
            rgba.extend(c.map(|v| v.round() as u8));
            rgba.push(255);
        }
    }
    Picture::still(w, h, rgba).unwrap()
}

/// Draws `layout` as the previews show it: after a minute and a half of history
/// for the graphs, with the sample values (or `last`) in the last frame.
fn preview(layout: &Layout, (w, h): (u32, u32), shape: LcdShape, last: &Sample, pictures: &[(&str, &Arc<Picture>)]) -> Frame {
    let mut r = Renderer::new(w, h, shape, layout.clone()).unwrap();
    for (name, p) in pictures {
        r.insert_picture(*name, Arc::clone(p));
    }
    let step = layout
        .elements
        .iter()
        .filter_map(|e| match e {
            Element::Sparkline(s) => Some(u64::from(s.interval_ms)),
            _ => None,
        })
        .max();
    let mut t = 0u64;
    if let Some(step) = step {
        for i in 0..90 {
            let mut s = sample(Some(i));
            s.texts = last.texts.clone();
            s.time = last.time;
            s.numbers.retain(|k, _| last.numbers.contains_key(k));
            r.render_at(&s, Duration::from_millis(t));
            t += step;
        }
    }
    // A few frames a tenth of a second apart, so the particles have moved.
    for _ in 0..12 {
        r.render_at(last, Duration::from_millis(t));
        t += 100;
    }
    r.render_at(last, Duration::from_millis(t + 5000))
}

/// Writes every preset as a PNG for a visual check, with sample values:
/// `<id>.png` at its kind's usual size and `<id>@<w>x<h>.png` at the others, and at
/// the usual size `<id>+12h.png` (a 12-hour clock, the month first),
/// `<id>+no-coolant.png` (no AIO readings), `<id>+silent.png` (no song playing),
/// `<id>+fps.png` (the frame rate measured: only then is it shown) and, for the
/// picture layouts, `<id>+picture.png` (over a bright photo). Into
/// `target/layout-previews`, or `$CANDELA_LCD_PREVIEW_DIR`:
/// `cargo test -p candela-lcd -- --ignored preset_previews`.
#[test]
#[ignore]
fn preset_previews() {
    let dir = std::env::var_os("CANDELA_LCD_PREVIEW_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/layout-previews"));
    std::fs::create_dir_all(&dir).unwrap();
    let only = std::env::var("CANDELA_LCD_PREVIEW_ONLY").ok();
    let cover = Arc::new(sample_cover());
    let photo = Arc::new(sample_photo());
    let full = sample(None);
    let save = |name: &str, f: &Frame| {
        std::fs::write(dir.join(format!("{name}.png")), crate::encode::encode_png_rgba(f, 6)).unwrap();
    };
    for p in defaults::presets() {
        if only.as_ref().is_some_and(|o| !o.split(',').any(|o| p.id.starts_with(o))) {
            continue;
        }
        let shape = defaults::shape(p.suits);
        let sizes = defaults::sizes(p.suits);
        let art = [(crate::picture::ALBUM_ART, &cover)];
        for (k, &(w, h)) in sizes.iter().enumerate() {
            let name = if k == 0 { p.id.to_string() } else { format!("{}@{w}x{h}", p.id) };
            save(&name, &preview(&p.layout, (w, h), shape, &full, &art));
        }
        let usual = sizes[0];
        if p.layout.uses_time() {
            let mut s = full.clone();
            s.time = Some(LocalTime { twelve_hour: true, month_first: true, ..SAMPLE_TIME });
            save(&format!("{}+12h", p.id), &preview(&p.layout, usual, shape, &s, &art));
        }
        if p.layout.bindings().iter().any(|b| b.starts_with("aio.")) {
            let mut s = full.clone();
            s.numbers.retain(|k, _| !k.starts_with("aio."));
            save(&format!("{}+no-coolant", p.id), &preview(&p.layout, usual, shape, &s, &art));
        }
        let media = p.layout.bindings().iter().any(|b| b.starts_with("media.") || b.starts_with("audio."));
        if media || p.layout.image_names().contains(&crate::picture::ALBUM_ART) {
            let mut s = full.clone();
            s.texts.clear();
            s.numbers.retain(|k, _| !k.starts_with("media.") && !k.starts_with("audio."));
            save(&format!("{}+silent", p.id), &preview(&p.layout, usual, shape, &s, &[]));
        }
        if p.layout.bindings().iter().any(|b| b == "game.fps") {
            let mut s = full.clone();
            s.numbers.insert("game.fps".into(), 144.0);
            save(&format!("{}+fps", p.id), &preview(&p.layout, usual, shape, &s, &art));
        }
        if p.id.ends_with("_picture") {
            let mut l = p.layout.clone();
            l.background = Background::Image {
                image: "photo".into(),
                fit: Fit::Cover,
                dim: 0.0,
            };
            save(&format!("{}+picture", p.id), &preview(&l, usual, shape, &full, &[("photo", &photo)]));
        }
    }
}

#[test]
fn thresholds_colour_by_value_with_theme_colours_too() {
    let json = r##"{ "smoothing_ms": 0, "background": { "type": "solid", "color": "#000000" },
      "elements": [
        { "type": "bar", "value": "a", "rect": [0.1, 0.1, 0.8, 0.2], "rounding": 0, "track": "#202020",
          "colors": [ { "pos": 0, "color": "#00ff00" } ],
          "thresholds": [ { "above": 80, "color": "critical" }, { "above": 60, "color": "#0000ff" } ] },
        { "type": "value", "value": "a", "pos": [0.5, 0.7], "size": 0.3, "color": "#ffffff",
          "thresholds": [ { "above": 60, "color": "#ff0000" } ] } ] }"##;
    let mut r = Renderer::new(100, 100, LcdShape::Rectangle, layout(json)).unwrap();
    // Below every threshold: its own colour.
    assert_eq!(r.render(&values(&[("a", 50.0)])).pixel(15, 20), Some([0, 255, 0]));
    // Above 60 but not 80: the 60 one's, whatever the order they are listed in.
    assert_eq!(r.render(&values(&[("a", 70.0)])).pixel(15, 20), Some([0, 0, 255]));
    // Above 80: the theme's critical colour (the default theme's without one).
    let f = r.render(&values(&[("a", 90.0)]));
    assert_eq!(f.pixel(15, 20), Some([0xff, 0x3b, 0x6b]));
    let red = (0..100 * 100).filter(|i| f.pixel(i % 100, i / 100).is_some_and(|p| p == [255, 0, 0])).count();
    assert!(red > 50, "the number turns red: {red}");
    // In a theme, the critical colour is the theme's.
    let mut l = layout(json);
    l.theme = Some(Theme { critical: Rgba8::rgb(1, 2, 3), ..Theme::default() });
    let mut r = Renderer::new(100, 100, LcdShape::Rectangle, l.resolved()).unwrap();
    assert_eq!(r.render(&values(&[("a", 90.0)])).pixel(15, 20), Some([1, 2, 3]));
    assert_eq!(threshold_color(&[], Some(1.0)), None);
    assert_eq!(threshold_color(&[Threshold { above: 0.0, color: Color::Theme(Role::Warn) }], None), None);
}

#[test]
fn plates_shadows_and_number_words() {
    let plain = r##"{ "background": { "type": "solid", "color": "#000000" },
      "elements": [ { "type": "text", "text": "HI", "pos": [0.5, 0.5], "size": 0.2, "color": "#ffffff" } ] }"##;
    let plated = plain.replace(
        r##""color": "#ffffff" }"##,
        r##""color": "#ffffff", "plate": { "color": "#0000ff", "padding": 0.1, "corner": 0.02 },
             "shadow": { "color": "#ff0000", "offset": [0.03, 0.03] } }"##,
    );
    let count = |json: &str, want: [u8; 3]| {
        let mut r = Renderer::new(100, 100, LcdShape::Rectangle, layout(json)).unwrap();
        let f = r.render(&values(&[]));
        (0..100 * 100).filter(|i| f.pixel(i % 100, i / 100) == Some(want)).count()
    };
    assert_eq!(count(plain, [0, 0, 255]), 0);
    let blue = count(&plated, [0, 0, 255]);
    assert!(blue > 400, "a plate behind the words: {blue}");
    assert!(count(&plated, [255, 0, 0]) > 10, "the shadow shows below and right");
    assert!(count(&plated, [255, 255, 255]) > 30, "the words on top");
    // A plate grows the element's box by its padding.
    let font = crate::render::text::Font::embedded();
    let (a, b) = (layout(plain), layout(&plated));
    let (ba, bb) = (a.elements[0].bounds(1.0, 1.0, &font), b.elements[0].bounds(1.0, 1.0, &font));
    assert!((ba[0] - bb[0] - 0.1).abs() < 1e-4 && (bb[3] - ba[3] - 0.1).abs() < 1e-4);

    // Prefix, suffix and an own font widen a number; a wider unit gap too.
    let width = |extra: &str| {
        let l = layout(&format!(r#"{{ "elements": [ {{ "type": "value", "value": "v", "pos": [0.5, 0.5], "size": 0.1, "unit": "W"{extra} }} ] }}"#));
        l.validate().unwrap();
        let b = l.elements[0].bounds(1.0, 1.0, &font);
        b[2] - b[0]
    };
    let base = width("");
    assert!(width(r#", "prefix": "x", "suffix": "!""#) > base);
    assert!(width(r#", "unit_gap": 0.4"#) > base + 0.03);
    assert!(width(r#", "font": "condensed""#) < base);
    // Values out of range are refused.
    for bad in [r#", "unit_gap": 9"#, r#", "plate": { "padding": -1 }"#, r#", "shadow": { "offset": [5, 0] }"#] {
        let l = layout(&format!(r#"{{ "elements": [ {{ "type": "value", "value": "v", "pos": [0.5, 0.5], "size": 0.1{bad} }} ] }}"#));
        assert!(l.validate().is_err(), "{bad}");
    }
    let many: Vec<String> = (0..=layout::MAX_THRESHOLDS).map(|i| format!(r##"{{ "above": {i}, "color": "warn" }}"##)).collect();
    let l = layout(&format!(r#"{{ "elements": [ {{ "type": "ring", "value": "v", "center": [0.5, 0.5], "radius": 0.3, "thickness": 0.05, "thresholds": [{}] }} ] }}"#, many.join(",")));
    assert!(l.validate().is_err(), "too many thresholds");
}

#[test]
fn new_styling_round_trips_and_is_left_out_unset() {
    let json = r##"{ "theme": { "warn": "#123456" }, "elements": [
        { "type": "value", "value": "v", "pos": [0.5, 0.5], "size": 0.1, "prefix": "~", "suffix": "x", "unit_gap": 0.1,
          "font": "bold", "plate": { "color": "accent/20", "border": "label" }, "shadow": {},
          "thresholds": [ { "above": 50, "color": "warn" } ] },
        { "type": "text", "text": "A", "pos": [0.5, 0.5], "size": 0.1, "plate": {} },
        { "type": "sparkline", "value": "v", "rect": [0, 0, 1, 1], "thresholds": [ { "above": 1, "color": "critical/50" } ] },
        { "type": "value", "value": "v", "pos": [0.5, 0.5], "size": 0.1 } ] }"##;
    let l = layout(json);
    l.validate().unwrap();
    let out = serde_json::to_value(&l).unwrap();
    assert_eq!(serde_json::from_value::<Layout>(out.clone()).unwrap(), l);
    let e = &out["elements"];
    assert_eq!(e[0]["plate"]["color"], "accent/20");
    assert!(e[0]["shadow"]["offset"][0].as_f64().is_some_and(|o| (o - 0.006).abs() < 1e-6));
    assert_eq!(e[1]["plate"]["color"], "text/8");
    assert_eq!(e[2]["thresholds"][0]["color"], "critical/50");
    for k in ["prefix", "suffix", "unit_gap", "font", "plate", "shadow", "thresholds"] {
        assert!(e[3].get(k).is_none(), "{k} left out");
    }
    // Resolved, every new colour is the theme's.
    let r = l.resolved();
    let Element::Value(v) = &r.elements[0] else { panic!() };
    assert_eq!(v.thresholds[0].color, Color::Fixed(Rgba8::from_hex("#123456").unwrap()));
    assert_eq!(v.plate.unwrap().border, Some(Color::Fixed(Theme::default().label)));
    assert_eq!(out["theme"]["good"], "#2ee6a6", "unset theme colours are the default's");
    // Zoomed, a plate's padding grows with the text.
    let z = l.scaled(2.0, 1.0);
    let Element::Text(t) = &z.elements[1] else { panic!() };
    assert!((t.plate.unwrap().padding - 0.04).abs() < 1e-6);
}

/// A cooler-screen dashboard like the "Two gauges" one: a ring and a bar, each with
/// its number, eased over 250 ms.
const GAUGES: &str = r##"{ "background": { "type": "solid", "color": "#000000" },
  "elements": [
    { "type": "ring", "value": "cpu", "min": 0, "max": 100, "center": [0.5, 0.45], "radius": 0.36, "thickness": 0.06,
      "colors": [ { "pos": 0, "color": "#2fd1ff" }, { "pos": 1, "color": "#ff3060" } ] },
    { "type": "value", "value": "cpu", "pos": [0.5, 0.45], "size": 0.16, "decimals": 0, "unit": "°C" },
    { "type": "bar", "value": "gpu", "min": 0, "max": 100, "rect": [0.2, 0.85, 0.6, 0.04], "gradient": true,
      "colors": [ { "pos": 0, "color": "#2fd1ff" }, { "pos": 1, "color": "#ff3060" } ] },
    { "type": "value", "value": "gpu", "pos": [0.5, 0.75], "size": 0.08, "decimals": 0, "unit": "%" } ] }"##;

/// Runs a screen at 10 pictures a second from `from` for `secs` seconds the way the
/// screen's worker does: it draws only what would look different and sends only a
/// changed picture. The pictures sent, with their times.
fn shown(r: &mut Renderer, at: impl Fn(Duration) -> HashMap<String, f64>, from: Duration, secs: u64) -> Vec<(Duration, Frame)> {
    let mut out = Vec::new();
    for i in 0..secs * 10 {
        let t = from + Duration::from_millis(i * 100);
        let v = at(t);
        if r.looks_unchanged(&v, t) {
            continue;
        }
        if let Some(f) = r.render_changed_at(&v, t) {
            out.push((t, f));
        }
    }
    out
}

/// A reading that changes once a second, as sensors do.
fn each_second(f: impl Fn(u64) -> (f64, f64)) -> impl Fn(Duration) -> HashMap<String, f64> {
    move |t: Duration| {
        let (cpu, gpu) = f(t.as_secs());
        values(&[("cpu", cpu), ("gpu", gpu)])
    }
}

#[test]
fn readings_that_wobble_below_what_shows_give_no_pictures() {
    for smoothing in [250, 0] {
        let json = GAUGES.replacen('{', &format!(r#"{{ "smoothing_ms": {smoothing},"#), 1);
        let mut r = Renderer::new(480, 480, LcdShape::Round, layout(&json)).unwrap();
        let start = shown(&mut r, each_second(|_| (50.0, 40.0)), Duration::ZERO, 1);
        assert_eq!(start.len(), 1, "the first picture");
        // The ring's outer edge is ~970 px long for 0..100: a hundredth is a tenth of a
        // pixel; the bar's 288 px: a tenth is a third of one. Numbers have no decimals.
        let wobble = each_second(|s| if s % 2 == 0 { (50.02, 40.1) } else { (49.99, 39.9) });
        let sent = shown(&mut r, wobble, Duration::from_secs(1), 20);
        assert!(sent.is_empty(), "smoothing {smoothing}: {} pictures for nothing to see", sent.len());
    }
}

#[test]
fn a_real_change_glides_and_then_rests() {
    let mut r = Renderer::new(480, 480, LcdShape::Round, layout(GAUGES)).unwrap();
    shown(&mut r, each_second(|_| (50.0, 40.0)), Duration::ZERO, 1);
    // 50 -> 70 °C at 1 s, then steady.
    let sent = shown(&mut r, each_second(|s| if s >= 1 { (70.0, 40.0) } else { (50.0, 40.0) }), Duration::from_secs(1), 5);
    let times: Vec<u64> = sent.iter().map(|(t, _)| t.as_millis() as u64).collect();
    // It glides for 250 ms at 10 pictures a second, then stands: no picture after.
    assert!((2..=4).contains(&sent.len()), "{times:?}");
    assert!(times.iter().all(|&t| (1000..=1300).contains(&t)), "{times:?}");
    // A reading that moves visibly every second glides every second, and stands
    // before the next one: no picture in the last tenth of a second.
    let mut r = Renderer::new(480, 480, LcdShape::Round, layout(GAUGES)).unwrap();
    let climbing = each_second(|s| (40.0 + s as f64 * 3.0, 40.0 + s as f64));
    let sent = shown(&mut r, climbing, Duration::ZERO, 10);
    assert!(sent.iter().all(|(t, _)| t.subsec_millis() <= 300), "{:?}", sent.iter().map(|(t, _)| t.as_millis()).collect::<Vec<_>>());
    assert!(sent.len() <= 40, "at most 4 a second: {}", sent.len());
}

/// A ring and a bar without a number beside them, and gauges whose numbers stay the
/// same as printed: a new reading starts its glide when it comes and shows from the
/// next picture on. It doesn't wait until something else is drawn.
#[test]
fn a_gauge_follows_a_new_reading_with_nothing_else_to_draw() {
    let alone = r##"{ "background": { "type": "solid", "color": "#000000" },
      "elements": [
        { "type": "ring", "value": "cpu", "min": 0, "max": 100, "center": [0.5, 0.45], "radius": 0.36, "thickness": 0.06,
          "colors": [ { "pos": 0, "color": "#2fd1ff" }, { "pos": 1, "color": "#ff3060" } ] },
        { "type": "bar", "value": "gpu", "min": 0, "max": 100, "rect": [0.2, 0.85, 0.6, 0.04], "gradient": true,
          "colors": [ { "pos": 0, "color": "#2fd1ff" }, { "pos": 1, "color": "#ff3060" } ] } ] }"##;
    // With their numbers: 50.4 and 40.4 print as 50 and 40, the ring moves by four
    // pixels and the bar by one.
    for (json, to) in [(alone, (70.0, 60.0)), (GAUGES, (50.4, 40.4))] {
        let mut r = Renderer::new(480, 480, LcdShape::Round, layout(json)).unwrap();
        shown(&mut r, each_second(|_| (50.0, 40.0)), Duration::ZERO, 1);
        let sent = shown(&mut r, each_second(move |s| if s >= 1 { to } else { (50.0, 40.0) }), Duration::from_secs(1), 5);
        let times: Vec<u64> = sent.iter().map(|(t, _)| t.as_millis() as u64).collect();
        assert!(!sent.is_empty(), "{to:?}: the gauges move");
        assert!(times.iter().all(|&t| (1000..=1300).contains(&t)), "{to:?}: within the glide's 250 ms: {times:?}");
        // The last picture stands exactly at the reading.
        let plain_json = json.replacen('{', r#"{ "smoothing_ms": 0,"#, 1);
        let mut plain = Renderer::new(480, 480, LcdShape::Round, layout(&plain_json)).unwrap();
        let still = plain.render_at(&values(&[("cpu", to.0), ("gpu", to.1)]), Duration::ZERO);
        assert!(sent.last().is_some_and(|(_, last)| last.rgba() == still.rgba()), "{to:?}: it ends at the reading");
    }
}

#[test]
fn the_last_picture_of_a_glide_is_the_picture_without_easing() {
    let eased_json = GAUGES.replacen('{', r#"{ "smoothing_ms": 250,"#, 1);
    let plain_json = GAUGES.replacen('{', r#"{ "smoothing_ms": 0,"#, 1);
    let mut plain = Renderer::new(480, 480, LcdShape::Round, layout(&plain_json)).unwrap();
    let mut glided = 0;
    for (from, to) in [((50.0, 40.0), (71.3, 12.0)), ((71.3, 12.0), (71.36, 12.3)), ((71.3, 12.0), (20.0, 99.0))] {
        let mut eased = Renderer::new(480, 480, LcdShape::Round, layout(&eased_json)).unwrap();
        shown(&mut eased, each_second(move |_| from), Duration::ZERO, 2);
        let sent = shown(&mut eased, each_second(move |_| to), Duration::from_secs(2), 3);
        let still = plain.render_at(&values(&[("cpu", to.0), ("gpu", to.1)]), Duration::ZERO);
        // (A change too small to show sends nothing: the picture stays.)
        if let Some((_, last)) = sent.last() {
            assert!(last.rgba() == still.rgba(), "{from:?} -> {to:?}");
            glided += 1;
        }
    }
    assert!(glided >= 2);
}

#[test]
fn a_long_title_breaks_into_two_lines_or_ends_in_an_ellipsis_rather_than_shrinking_below_half() {
    let font = text::Font::embedded();
    let (size, max) = (40.0, 300.0);
    // Shrinks to fit while that keeps half its size.
    let (s, lines) = fit_text(&font, "Paranoid Android (Remastered)", size, false, max);
    assert_eq!(lines.len(), 1);
    assert!(s >= size / 2.0 && font.measure(&lines[0], s, false) <= max + 0.01);
    // Longer: two lines, broken between words, each fitting, never below half.
    let title = "The Less I Know the Better (Live in Paris)";
    let (s, lines) = fit_text(&font, title, size, false, max);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(s >= size / 2.0 - 0.01, "size {s}");
    assert!(lines.iter().all(|l| font.measure(l, s, false) <= max + 0.01), "{lines:?}");
    assert!(title.starts_with(lines[0].as_ref()), "{lines:?} at {s}");
    // Far too long for two lines: the second ends in "…".
    let three = title.repeat(3);
    let (s, lines) = fit_text(&font, &three, size, false, max);
    assert_eq!((lines.len(), s), (2, size / 2.0));
    assert!(lines[1].ends_with('…') && lines.iter().all(|l| font.measure(l, s, false) <= max + 0.01));
    // … and goes on where the first, filled with whole words, stopped.
    let read = lines.join(" ");
    assert!(three.starts_with(read.trim_end_matches('…')), "{lines:?}");
    let next = three[lines[0].len()..].split_whitespace().next().unwrap();
    assert!(font.measure(&format!("{} {next}", lines[0]), s, false) > max, "{lines:?}");
    // One word with nowhere to break: one line at half size, cut.
    let word = "Supercalifragilistic".repeat(4);
    let (s, lines) = fit_text(&font, &word, size, false, max);
    assert_eq!((lines.len(), s), (1, size / 2.0));
    assert!(lines[0].ends_with('…') && font.measure(&lines[0], s, false) <= max + 0.01);
    // Chinese and Japanese have no spaces: broken between letters.
    let cjk = "東京事変".repeat(12);
    let (_, lines) = fit_text(&font, &cjk, size, false, max);
    assert_eq!(lines.len(), 2, "{lines:?}");
}

#[test]
fn a_clock_and_a_reading_shrink_whole_and_are_never_cut() {
    let font = text::Font::embedded();
    let v = Sample { texts: HashMap::new(), ..sample(None) };
    for (template, shown) in [("{time}", "14:07"), ("CPU {cpu.temp}\u{b0}  GPU {gpu.temp}\u{b0}", ""), ("My own words, more than fit here", "")] {
        let one = |size: f32, max: &str| {
            let json = format!(
                r##"{{ "smoothing_ms": 0, "background": {{ "type": "solid", "color": "#000000" }},
                  "elements": [ {{ "type": "text", "text": "{template}", "pos": [0.5, 0.5], "size": {size}{max} }} ] }}"##
            );
            Renderer::new(400, 400, LcdShape::Rectangle, layout(&json)).unwrap().render(&v)
        };
        let words = format_template(template, &v);
        assert!(shown.is_empty() || words == shown, "{words}");
        // Room for a quarter of it: as if it had been written at a quarter of the size.
        let max = font.measure(&words, 80.0, template.contains('{')) / 4.0;
        let fitted = one(0.2, &format!(r#", "max_width": {}"#, max / 400.0));
        let small = one(0.05, "");
        let lit = |f: &Frame| (0..400 * 400).filter(|i| f.pixel(i % 400, i / 400).is_some_and(|p| p[0] > 64)).count();
        assert!(lit(&small) > 20 && lit(&fitted).abs_diff(lit(&small)) <= lit(&small) / 10, "{template}: {} and {}", lit(&fitted), lit(&small));
    }
}

#[test]
fn a_two_line_title_is_drawn_on_two_lines() {
    let words = [("media.title", "The Less I Know the Better (Live at Some Very Long Festival Name 2019)")]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    let v = WithText(values(&[]), words);
    let json = r##"{ "smoothing_ms": 0, "background": { "type": "solid", "color": "#000000" },
      "elements": [ { "type": "text", "text": "{media.title}", "pos": [0.5, 0.5], "size": 0.1, "max_width": 0.9 } ] }"##;
    let mut r = Renderer::new(400, 400, LcdShape::Rectangle, layout(json)).unwrap();
    let f = r.render(&v);
    let lit_rows: Vec<u32> = (0..400).filter(|&y| (0..400).any(|x| f.pixel(x, y).is_some_and(|p| p[0] > 128))).collect();
    // Two bands of ink with a gap between them, around the middle.
    let gaps = lit_rows.windows(2).filter(|w| w[1] > w[0] + 1).count();
    assert!(gaps >= 1, "rows {lit_rows:?}");
    assert!(lit_rows.first().is_some_and(|&y| y < 200) && lit_rows.last().is_some_and(|&y| y > 200));
}

#[test]
fn the_lights_behind_are_stretched_smooth_and_opaque() {
    // Two cells, red and blue, over a whole screen: red at the left, blue at the
    // right, and no step anywhere between.
    let mut cells = Pixmap::new(2, 1).unwrap();
    cells.data_mut().copy_from_slice(&[120, 0, 0, 255, 0, 0, 120, 255]);
    let full = stretch(&cells, 480, 240).unwrap();
    let at = |x: usize, y: usize| {
        let i = (y * 480 + x) * 4;
        full.data()[i..i + 4].to_vec()
    };
    assert!(at(2, 120)[0] > 100 && at(2, 120)[2] < 20, "{:?}", at(2, 120));
    assert!(at(477, 120)[2] > 100 && at(477, 120)[0] < 20, "{:?}", at(477, 120));
    assert!(full.data().chunks_exact(4).all(|p| p[3] == 255));
    for x in 1..480 {
        let (a, b) = (at(x - 1, 100), at(x, 100));
        assert!(a[0].abs_diff(b[0]) <= 2 && a[2].abs_diff(b[2]) <= 2, "a step at {x}: {a:?} {b:?}");
    }
}

#[test]
fn only_readings_and_the_time_space_their_digits_evenly() {
    let v = sample(None);
    for t in ["{time}", "{time.second}", "LOAD {gpu.load}%", "{cpu.temp}\u{b0}C {date}"] {
        assert!(template_is_tabular(t, &v), "{t}");
    }
    // A date reads as one group of words ("Thu 31 Dec"), a title as its words.
    for t in ["{date}", "{date.day} {date.month}", "{media.title}", "Track 11"] {
        assert!(!template_is_tabular(t, &v), "{t}");
    }
}

#[test]
fn a_picture_with_a_shape_keeps_it_on_any_screen() {
    let square = |place: &str| {
        let json = format!(
            r##"{{ "background": {{ "type": "solid", "color": "#000000" }},
              "elements": [ {{ "type": "image", "image": "art", "rect": [0, 0, 1, 1], "fit": "cover", "aspect": 1{place} }} ] }}"##
        );
        let mut r = Renderer::new(100, 200, LcdShape::Rectangle, layout(&json)).unwrap();
        r.insert_image("art", &Frame::solid(8, 8, [255, 0, 0]));
        let f = r.render(&values(&[]));
        let rows: Vec<u32> = (0..200).filter(|&y| f.pixel(50, y) == Some([255, 0, 0])).collect();
        (rows[0], rows.len(), (0..100).all(|x| f.pixel(x, rows[0]) == Some([255, 0, 0])))
    };
    // The whole width, as tall as wide: in the middle, at the top or at the bottom.
    assert_eq!(square(""), (50, 100, true));
    assert_eq!(square(r#", "place": "top""#), (0, 100, true));
    assert_eq!(square(r#", "place": "bottom""#), (100, 100, true));
    // On a wide screen, a square in the middle across.
    let im = ImageElement { aspect: Some(1.0), ..serde_json::from_str(r#"{ "image": "a", "rect": [0, 0, 1, 1] }"#).unwrap() };
    assert_eq!(im.shaped((0.0, 0.0, 300.0, 100.0)), (100.0, 0.0, 100.0, 100.0));
    assert!(layout(r#"{ "elements": [ { "type": "image", "image": "a", "rect": [0, 0, 1, 1], "aspect": 0 } ] }"#).validate().is_err());
}

#[test]
fn a_steady_reading_draws_a_steady_line() {
    let json = r##"{ "smoothing_ms": 0, "background": { "type": "solid", "color": "#000000" },
      "elements": [ { "type": "sparkline", "value": "aio.coolant_temp", "rect": [0, 0, 1, 1], "samples": 20,
        "interval_ms": 100, "color": "#ffffff", "line_width": 0.01 } ] }"##;
    let mut r = Renderer::new(100, 100, LcdShape::Rectangle, layout(json)).unwrap();
    let mut f = r.render(&values(&[]));
    for i in 0..20u64 {
        let v = if i % 2 == 0 { 30.0 } else { 30.1 };
        f = r.render_at(&values(&[("aio.coolant_temp", v)]), Duration::from_millis(i * 100));
    }
    // A wobble of a tenth of a degree in a range of at least five: a few pixels, not
    // a zigzag over the whole height.
    let rows: Vec<u32> = (0..100).filter(|&y| (0..100).any(|x| f.pixel(x, y).is_some_and(|p| p[0] > 128))).collect();
    assert!(rows.len() <= 6, "{rows:?}");
}

#[test]
fn an_automatic_range_widens_at_once_and_narrows_slowly() {
    let s: Sparkline = serde_json::from_str(r#"{ "value": "gpu.power", "rect": [0, 0, 1, 1], "samples": 5, "interval_ms": 10 }"#).unwrap();
    let mut h = History::default();
    let feed = |h: &mut History, v: f64, i: u64| h.take(&s, Some(v), Duration::from_millis(i * 10));
    for i in 0..5 {
        feed(&mut h, 100.0, i);
    }
    // A tenth of the value for a power: 95 to 105.
    assert_eq!(h.range, Some((95.0, 105.0)));
    feed(&mut h, 300.0, 5);
    assert_eq!(h.range.unwrap().1, 300.0, "widens at once to show the peak");
    for i in 6..11 {
        feed(&mut h, 100.0, i);
    }
    // The peak has left the graph: the top comes down a tenth of the way a sample.
    let top = h.range.unwrap().1;
    assert!(top > 200.0 && top < 300.0, "{top}");
    // Its own least span.
    let own = Sparkline { min_span: Some(50.0), ..s.clone() };
    let mut h = History::default();
    h.take(&own, Some(100.0), Duration::ZERO);
    assert_eq!(h.range, Some((75.0, 125.0)));
}

#[test]
fn a_graph_leaves_gaps_where_there_was_no_reading() {
    let s: Sparkline = serde_json::from_str(r#"{ "value": "v", "rect": [0, 0, 1, 1], "samples": 10, "interval_ms": 1000 }"#).unwrap();
    let mut h = History::default();
    let at = |ms: u64| Duration::from_millis(ms);
    let shown = |h: &History| h.samples.iter().map(|v| if v.is_nan() { "-".into() } else { v.to_string() }).collect::<Vec<String>>();
    h.take(&s, None, at(0));
    assert!(h.samples.is_empty(), "nothing before the first reading");
    h.take(&s, Some(1.0), at(0));
    h.take(&s, None, at(1000));
    h.take(&s, Some(2.0), at(2000));
    // Asleep for five seconds: the four readings it missed are gaps too.
    h.take(&s, Some(3.0), at(7000));
    assert_eq!(shown(&h), ["1", "-", "2", "-", "-", "-", "-", "3"]);
    // One picture came late: no gap, the reading between lies on the line.
    h.take(&s, Some(5.0), at(9100));
    assert_eq!(shown(&h)[7..], ["3", "4", "5"]);
    // Drawn, the line is not joined across a gap.
    let json = r##"{ "smoothing_ms": 0, "background": { "type": "solid", "color": "#000000" },
      "elements": [ { "type": "sparkline", "value": "v", "rect": [0, 0, 1, 1], "samples": 10, "min": 0, "max": 10,
        "interval_ms": 100, "color": "#ffffff", "line_width": 0.02 } ] }"##;
    let mut r = Renderer::new(100, 100, LcdShape::Rectangle, layout(json)).unwrap();
    let mut f = r.render(&values(&[]));
    for (i, v) in [Some(5.0), Some(5.0), Some(5.0), None, None, None, Some(5.0), Some(5.0), Some(5.0), Some(5.0)].into_iter().enumerate() {
        let vals = v.map_or_else(|| values(&[]), |v| values(&[("v", v)]));
        f = r.render_at(&vals, at(i as u64 * 100));
    }
    let lit = |x: u32| (0..100).any(|y| f.pixel(x, y).is_some_and(|p| p[0] > 128));
    assert!(lit(5) && lit(90), "the line before and after");
    assert!(!lit(50), "the gap");
}

#[test]
fn aligned_text_meets_its_edge_with_its_ink() {
    // A big number under its small label, both from x = 40, and a right-aligned
    // word ending at x = 360: their ink starts (or ends) there, not a letter's own
    // margin further in.
    let json = format!(
        r##"{{ {BLACK}, "elements": [
          {{ "type": "value", "value": "v", "pos": [0.1, 0.6], "size": 0.5, "align": "left", "label": "LOAD", "color": "#ffffff", "label_color": "#ffffff" }},
          {{ "type": "text", "text": "Hello", "pos": [0.9, 0.15], "size": 0.1, "align": "right", "color": "#ffffff" }} ] }}"##
    );
    let mut r = Renderer::new(400, 200, LcdShape::Rectangle, layout(&json)).unwrap();
    let f = r.render(&values(&[("v", 87.0)]));
    let lit = |x: u32, y0: u32, y1: u32| (y0..y1).any(|y| f.pixel(x, y).unwrap()[0] > 100);
    let first = |y0: u32, y1: u32| (0..400).find(|&x| lit(x, y0, y1)).unwrap();
    let last = |y0: u32, y1: u32| (0..400).rev().find(|&x| lit(x, y0, y1)).unwrap();
    // The label is above the number, the word at the top.
    let (label, number) = (first(45, 75), first(85, 150));
    assert!(label.abs_diff(40) <= 1 && number.abs_diff(40) <= 1, "label from {label}, number from {number}");
    let word = last(5, 40);
    assert!(word.abs_diff(359) <= 1, "word to {word}");
}

#[test]
fn a_small_value_stays_inside_the_round_end_of_its_bar() {
    // A track 200 × 20 px from (20, 40), round at its ends, at 1.4 percent.
    let json = format!(
        r##"{{ {BLACK}, "elements": [ {{ "type": "bar", "value": "v", "rect": [0.1, 0.4, 0.8, 0.2], "rounding": 1,
          "track": "#00000000", "colors": [ {{ "pos": 0, "color": "#ffffff" }} ] }} ] }}"##
    );
    for vertical in [false, true] {
        let json = if vertical { json.replace(r#""rect": [0.1, 0.4, 0.8, 0.2]"#, r#""rect": [0.4, 0.1, 0.2, 0.8], "vertical": true"#) } else { json.clone() };
        let mut r = Renderer::new(240, 100, LcdShape::Rectangle, layout(&json)).unwrap();
        let (sx, sy) = (240.0_f32, 100.0_f32);
        let f = r.render(&values(&[("v", 1.4)]));
        let (x0, y0, w, h) = if vertical { (0.4 * sx, 0.1 * sy, 0.2 * sx, 0.8 * sy) } else { (0.1 * sx, 0.4 * sy, 0.8 * sx, 0.2 * sy) };
        let radius = w.min(h) / 2.0;
        // Ink outside the track's rounded shape (a pixel's centre more than half a pixel out).
        let outside = |px: f32, py: f32| {
            let cx = px.clamp(x0 + radius, x0 + w - radius);
            let cy = py.clamp(y0 + radius, y0 + h - radius);
            ((px - cx).powi(2) + (py - cy).powi(2)).sqrt() > radius + 0.5
        };
        let mut lit = 0;
        for y in 0..100 {
            for x in 0..240 {
                let p = f.pixel(x, y).unwrap();
                if p[0] > 40 {
                    lit += 1;
                    assert!(!outside(x as f32 + 0.5, y as f32 + 0.5), "vertical {vertical}: ink at {x}, {y} outside the track");
                }
            }
        }
        // A full round end shows, not a sliver.
        let cap = std::f32::consts::PI * radius * radius;
        assert!(lit as f32 > cap * 0.8, "vertical {vertical}: {lit} px lit");
    }
}

#[test]
fn the_clock_hands_pass_under_the_readings_and_the_date() {
    let p = defaults::presets().into_iter().find(|p| p.id == "round_clock").unwrap();
    let l = p.layout.resolved();
    let at = |hour: u8, minute: u8| {
        let mut s = sample(None);
        s.time = Some(LocalTime { hour, minute, ..SAMPLE_TIME });
        preview(&l, (480, 480), defaults::shape(p.suits), &s, &[])
    };
    // At a quarter past nine the hands lie across both gauges, at half past six
    // they point down, away from them and from the date.
    let (across, away) = (at(9, 15), at(6, 30));
    let boxes = [(0.3, 0.52, 0.085), (0.7, 0.52, 0.085), (0.5, 0.3, 0.03), (0.3, 0.64, 0.02), (0.7, 0.64, 0.02)];
    for (cx, cy, r) in boxes {
        let (cx, cy, r) = (cx * 480.0, cy * 480.0, r * 480.0);
        let mut differ = 0;
        for y in (cy - r) as u32..(cy + r) as u32 {
            for x in (cx - r) as u32..(cx + r) as u32 {
                if (x as f32 - cx).hypot(y as f32 - cy) <= r && across.pixel(x, y) != away.pixel(x, y) {
                    differ += 1;
                }
            }
        }
        assert_eq!(differ, 0, "around {cx}, {cy}: the hands show");
    }
}

#[test]
fn a_graph_on_a_screen_drawn_less_often_than_its_interval_has_no_gaps() {
    // Two pictures a second, ten readings a second wanted.
    let json = r##"{ "smoothing_ms": 0, "background": { "type": "solid", "color": "#000000" },
      "elements": [ { "type": "sparkline", "value": "v", "rect": [0, 0, 1, 1], "samples": 20, "min": 0, "max": 10,
        "interval_ms": 100, "color": "#ffffff", "line_width": 0.02 } ] }"##;
    let mut r = Renderer::new(100, 100, LcdShape::Rectangle, layout(json)).unwrap();
    let mut f = r.render(&values(&[]));
    for i in 0..6u64 {
        f = r.render_at(&values(&[("v", 5.0)]), Duration::from_millis(i * 500));
    }
    for x in (5..95).step_by(5) {
        assert!((0..100).any(|y| f.pixel(x, y).is_some_and(|p| p[0] > 128)), "no line at {x}");
    }
}

#[test]
fn a_number_stays_in_its_place_when_its_first_digit_changes() {
    // Of 18 and 28, and of 81 and 82 at a right edge, the digit they share is at the same place.
    for (align, x, pair, from, to) in [("left", 0.1, [18.0, 28.0], 110, 400), ("right", 0.9, [81.0, 82.0], 0, 290)] {
        let json = format!(
            r##"{{ {BLACK}, "elements": [ {{ "type": "value", "value": "v", "pos": [{x}, 0.5], "size": 0.5, "align": "{align}", "color": "#ffffff" }} ] }}"##
        );
        let shared: Vec<Vec<u8>> = pair
            .iter()
            .map(|&v| {
                let mut r = Renderer::new(400, 200, LcdShape::Rectangle, layout(&json)).unwrap();
                let f = r.render(&values(&[("v", v)]));
                (0..200).flat_map(|y| (from..to).map(move |x| (x, y))).map(|(x, y)| f.pixel(x, y).unwrap()[0]).collect()
            })
            .collect();
        assert!(shared[0].iter().any(|&p| p > 200), "{align}: the digit is there");
        assert!(shared[0] == shared[1], "{align}: it moved");
    }
}
