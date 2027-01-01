//! The dashboard renderer: draws a [`Layout`] with live values into a [`Frame`] for
//! a live-capable LCD. Pure Rust: `tiny-skia` for shapes, `ttf-parser` outlines for text.
//!
//! The background and any static elements before the first live one are drawn once
//! and reused; each frame copies them and draws only what depends on values. On round
//! screens everything outside the visible circle is blacked out (anti-aliased), which
//! also makes the JPEG smaller.
//!
//! A gauge glides to a new reading over a bounded time ([`Glide`]) and then stands
//! exactly at it. What each element shows is kept ([`Look`]: a number as printed, a
//! gauge to the pixel), so the caller can leave out a picture that would look the same
//! ([`Renderer::looks_unchanged`]): readings that wobble below what shows, and the
//! last steps of a glide nobody can see, draw nothing.

pub mod defaults;
mod fallback;
pub mod layout;
pub mod lighting;
pub mod text;
pub mod time;

pub use layout::{
    Background, Bar, CircleShape, ClockHands, Color, Corners, Element, Group, ImageElement, LabelPos,
    Layout, LitColours, Particles, Place, Plate, RectShape, Rgba8, Ring, Role, Shadow, Sparkline, Stop, Text, Theme,
    Threshold, ValueText, When, color_at, threshold_color,
};
pub use lighting::Lighting;
pub use text::{Align, FontStyle};
pub use time::LocalTime;

use crate::device::LcdShape;
use crate::frame::{Fit, Frame};
use crate::picture::Picture;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};
use text::Font;
use tiny_skia::{
    FillRule, FilterQuality, GradientStop, LineCap, LineJoin, LinearGradient, Mask, Paint,
    Path, PathBuilder, Pattern, Pixmap, PixmapPaint, Point, RadialGradient, Rect, Shader, SpreadMode, Stroke,
    SweepGradient, Transform,
};

/// Where the renderer gets values from: any `name → value` map, or a closure.
pub trait Values {
    fn value(&self, name: &str) -> Option<f64>;

    /// Words for a `{name}` field, for values that are text rather than a number
    /// (the song playing, `media.title`). `None`, the default, shows the number.
    fn text(&self, name: &str) -> Option<&str> {
        let _ = name;
        None
    }

    /// The local date and time, for `{time}` and `{date}` fields, clock values
    /// (`time.second`) and clock hands (see [`time`]). `None`, the default, shows
    /// dashes and no hands.
    fn local_time(&self) -> Option<LocalTime> {
        None
    }
}

impl<S: std::hash::BuildHasher> Values for HashMap<String, f32, S> {
    fn value(&self, name: &str) -> Option<f64> {
        self.get(name).map(|v| *v as f64)
    }
}

impl<S: std::hash::BuildHasher> Values for HashMap<String, f64, S> {
    fn value(&self, name: &str) -> Option<f64> {
        self.get(name).copied()
    }
}

impl Values for BTreeMap<String, f32> {
    fn value(&self, name: &str) -> Option<f64> {
        self.get(name).map(|v| *v as f64)
    }
}

impl Values for BTreeMap<String, f64> {
    fn value(&self, name: &str) -> Option<f64> {
        self.get(name).copied()
    }
}

impl<F: Fn(&str) -> Option<f64>> Values for F {
    fn value(&self, name: &str) -> Option<f64> {
        self(name)
    }
}

/// Formats a number with `decimals` places, or `"--"` when there is no value.
pub fn format_number(v: Option<f64>, decimals: u8) -> String {
    match v.filter(|v| v.is_finite()) {
        Some(v) => {
            let s = format!("{:.*}", decimals as usize, v);
            // Avoid "-0".
            if s.trim_start_matches('-').chars().all(|c| c == '0' || c == '.') {
                s.trim_start_matches('-').to_string()
            } else {
                s
            }
        }
        None => "--".into(),
    }
}

/// The size of a value's unit and the gap before it, for digits `size` pixels tall: a
/// degree sign rides high and a little closer, other units sit smaller on the baseline.
/// `gap` (a fraction of `size`) sets the gap instead.
pub(crate) fn unit_size(unit: &str, size: f32, gap: Option<f32>) -> (f32, f32) {
    let (u, g) = if unit.starts_with('\u{b0}') { (0.5, 0.03) } else { (0.42, 0.05) };
    (size * u, size * gap.filter(|g| g.is_finite()).unwrap_or(g))
}

/// A piece of a template: literal text, or a `{name}` / `{name:option}` field.
enum Part {
    Text(String),
    /// The option is what follows the first `:`: decimals for a number, or what a
    /// date or time field takes (`{time:24}`, `{date.month:3}`).
    Field { name: String, option: String },
}

/// A field's name and what follows its `:`. An exact sensor's name has colons of its
/// own (`sensor:nzxt_kraken:1e71/coolant`): there only a number after the last `/` is an
/// option.
fn split_field(field: &str) -> (&str, &str) {
    let field = field.trim();
    let Some(id) = field.strip_prefix("sensor:") else {
        return field.split_once(':').unwrap_or((field, ""));
    };
    let last = field.len() - id.len() + id.rfind('/').map_or(0, |i| i + 1);
    match field[last..].rsplit_once(':') {
        Some((name, option)) if !name.is_empty() && option.trim().parse::<u8>().is_ok() => (&field[..last + name.len()], option),
        _ => (field, ""),
    }
}

/// `t` with every field `name` reading `to(name)` instead, where that gives one; `None`
/// when that changes nothing.
pub fn rebind_template(t: &str, to: impl Fn(&str) -> Option<String>) -> Option<String> {
    let mut changed = false;
    let mut out = String::new();
    for part in parse_template(t) {
        match part {
            Part::Text(s) => out.push_str(&s.replace('{', "{{").replace('}', "}}")),
            Part::Field { name, option } => {
                let name = to(&name).inspect(|_| changed = true).unwrap_or(name);
                out.push('{');
                out.push_str(&name);
                if !option.is_empty() {
                    out.push(':');
                    out.push_str(&option);
                }
                out.push('}');
            }
        }
    }
    changed.then_some(out)
}

/// Splits a template into literal text and fields.
fn parse_template(t: &str) -> Vec<Part> {
    let mut out = Vec::new();
    let mut lit = String::new();
    let mut chars = t.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' if chars.peek() == Some(&'{') => {
                chars.next();
                lit.push('{');
            }
            '}' if chars.peek() == Some(&'}') => {
                chars.next();
                lit.push('}');
            }
            '{' => {
                let mut field = String::new();
                let mut closed = false;
                for f in chars.by_ref() {
                    if f == '}' {
                        closed = true;
                        break;
                    }
                    field.push(f);
                }
                if !closed {
                    lit.push('{');
                    lit.push_str(&field);
                    continue;
                }
                if !lit.is_empty() {
                    out.push(Part::Text(std::mem::take(&mut lit)));
                }
                let (name, option) = split_field(&field);
                out.push(Part::Field {
                    name: name.trim().to_string(),
                    option: option.trim().to_string(),
                });
            }
            c => lit.push(c),
        }
    }
    if !lit.is_empty() {
        out.push(Part::Text(lit));
    }
    out
}

/// The signal names used by a template (date and time fields are not signals).
pub fn template_bindings(t: &str) -> Vec<String> {
    parse_template(t)
        .into_iter()
        .filter_map(|p| match p {
            Part::Field { name, .. } if !time::is_time_name(&name) => Some(name),
            _ => None,
        })
        .collect()
}

/// Whether a text's template shows words from outside (`{media.title}`) that `values` has now.
fn template_has_words(t: &str, values: &dyn Values) -> bool {
    template_bindings(t).iter().any(|b| values.text(b).is_some())
}

/// Whether a text's digits take equal widths, so its numbers don't jump as they
/// change: when it shows a reading or the time. A date, a song's title and other
/// words keep the font's own digits.
fn template_is_tabular(t: &str, values: &dyn Values) -> bool {
    parse_template(t).iter().any(|p| match p {
        Part::Field { name, .. } if time::is_time_name(name) => !name.starts_with("date"),
        Part::Field { name, .. } => values.text(name).is_none(),
        Part::Text(_) => false,
    })
}

/// Whether any field of a template has something to show (a template without
/// fields always has).
pub fn template_has_value(t: &str, values: &dyn Values) -> bool {
    let parts = parse_template(t);
    let mut fields = parts
        .iter()
        .filter_map(|p| match p {
            Part::Field { name, .. } => Some(name.as_str()),
            Part::Text(_) => None,
        })
        .peekable();
    if fields.peek().is_none() {
        return true;
    }
    fields.any(|name| {
        if time::is_time_name(name) {
            values.local_time().is_some()
        } else {
            values.text(name).is_some() || values.value(name).is_some_and(f64::is_finite)
        }
    })
}

/// Whether a template shows the date or time.
pub fn template_uses_time(t: &str) -> bool {
    parse_template(t)
        .iter()
        .any(|p| matches!(p, Part::Field { name, .. } if time::is_time_name(name)))
}

/// Fills a template such as `"GPU {gpu.temp:1}°C"` (`{{` and `}}` for braces).
/// Fields with a text value (see [`Values::text`]) show the text as it is; date
/// and time fields (`{time}`, see [`time`]) the local time.
/// Also useful for the label/value strings of a built-in hardware monitor.
pub fn format_template(t: &str, values: &dyn Values) -> String {
    let mut now: Option<Option<LocalTime>> = None;
    parse_template(t)
        .into_iter()
        .map(|p| match p {
            Part::Text(s) => s,
            Part::Field { name, option } => {
                if time::is_time_name(&name) {
                    let t = now.get_or_insert_with(|| values.local_time());
                    time::field_text(&name, &option, t.as_ref()).unwrap_or_default()
                } else if let Some(text) = values.text(&name) {
                    text.to_string()
                } else {
                    let decimals = option.parse::<u8>().unwrap_or(0).min(6);
                    format_number(values.value(&name), decimals)
                }
            }
        })
        .collect()
}

/// The number for a ring, bar, value or sparkline bound to `name`: a signal's,
/// or a clock value's (`time.second`, see [`time::field_value`]).
/// The colour of a value element's number for `value`.
fn value_color(v: &ValueText, value: Option<f64>) -> Rgba8 {
    if let Some(c) = threshold_color(&v.thresholds, value) {
        c.rgba()
    } else if v.colors.is_empty() {
        v.color.rgba()
    } else {
        let span = (v.max - v.min).max(f32::EPSILON);
        let f = value.map_or(0.0, |x| ((x as f32 - v.min) / span).clamp(0.0, 1.0));
        color_at(&v.colors, f, v.color.rgba())
    }
}

/// `cells` (opaque) stretched smooth over `width` × `height`, in two passes of a cubic
/// B-spline, which softens a little as it goes: the cells of the lights' picture don't
/// show. Done by hand, as a pattern fill of the whole screen costs several times more.
fn stretch(cells: &Pixmap, width: u32, height: u32) -> Option<Pixmap> {
    let (cw, ch) = (cells.width() as usize, cells.height() as usize);
    let (w, h) = (width as usize, height as usize);
    // For each place along a side, the four cells around it and how much each counts.
    let taps = |out: usize, cells: usize| -> Vec<([usize; 4], [f32; 4])> {
        (0..out)
            .map(|o| {
                let x = (o as f32 + 0.5) * cells as f32 / out as f32 - 0.5;
                let (i, t) = (x.floor(), x - x.floor());
                let at = [-1.0, 0.0, 1.0, 2.0].map(|d: f32| (i + d).clamp(0.0, cells as f32 - 1.0) as usize);
                let weights = [
                    (1.0 - t).powi(3) / 6.0,
                    (3.0 * t.powi(3) - 6.0 * t * t + 4.0) / 6.0,
                    (-3.0 * t.powi(3) + 3.0 * t * t + 3.0 * t + 1.0) / 6.0,
                    t.powi(3) / 6.0,
                ];
                (at, weights)
            })
            .collect()
    };
    let (across, down) = (taps(w, cw), taps(h, ch));
    let src = cells.data();
    // Each row of cells stretched across first.
    let mut rows = vec![0f32; ch * w * 3];
    for r in 0..ch {
        for (x, (at, k)) in across.iter().enumerate() {
            for c in 0..3 {
                rows[(r * w + x) * 3 + c] = (0..4).map(|i| f32::from(src[(r * cw + at[i]) * 4 + c]) * k[i]).sum();
            }
        }
    }
    let mut out = Pixmap::new(width, height)?;
    let data = out.data_mut();
    for (y, (at, k)) in down.iter().enumerate() {
        for x in 0..w {
            let px = &mut data[(y * w + x) * 4..(y * w + x) * 4 + 4];
            for c in 0..3 {
                let v: f32 = (0..4).map(|i| rows[(at[i] * w + x) * 3 + c] * k[i]).sum();
                px[c] = v.round().clamp(0.0, 255.0) as u8;
            }
            px[3] = 255;
        }
    }
    Some(out)
}

fn read_value(values: &dyn Values, name: &str) -> Option<f64> {
    match time::field_value(name, None) {
        Some(_) => time::field_value(name, values.local_time().as_ref()).flatten(),
        None => values.value(name),
    }
}

fn skia_stops(stops: &[Stop]) -> Vec<GradientStop> {
    stops
        .iter()
        .map(|s| GradientStop::new(s.pos.clamp(0.0, 1.0), s.color.to_skia()))
        .collect()
}

/// A linear gradient across the rectangle `(x, y, w, h)` along `angle` (as in CSS:
/// 0 towards the top, 90 towards the right), from corner to corner as CSS does.
fn linear_across(x: f32, y: f32, w: f32, h: f32, angle: f32, stops: &[Stop]) -> Option<Shader<'static>> {
    let a = angle.to_radians();
    let (dx, dy) = (a.sin(), -a.cos());
    let len = (w * dx).abs() + (h * dy).abs();
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    LinearGradient::new(
        Point::from_xy(cx - dx * len / 2.0, cy - dy * len / 2.0),
        Point::from_xy(cx + dx * len / 2.0, cy + dy * len / 2.0),
        skia_stops(stops),
        SpreadMode::Pad,
        Transform::identity(),
    )
}

fn solid(c: Rgba8) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(c.to_skia());
    p.anti_alias = true;
    p
}

fn with_shader(shader: Option<Shader<'_>>, fallback: Rgba8) -> Paint<'_> {
    match shader {
        Some(s) => Paint {
            shader: s,
            anti_alias: true,
            ..Default::default()
        },
        None => solid(fallback),
    }
}

/// A number in 0..1 for property `k` of particle `i`, the same in every frame
/// (splitmix64).
fn particle_hash(i: u32, k: u32) -> f32 {
    let mut x = ((u64::from(i) << 8) | u64::from(k)).wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^= x >> 31;
    (x >> 40) as f32 / (1u64 << 24) as f32
}

/// An arc of radius `r` around `(cx, cy)`, from `start` degrees (clockwise from 12
/// o'clock) over `sweep` degrees, as cubic Béziers of at most 90° each.
fn arc_path(cx: f32, cy: f32, r: f32, start: f32, sweep: f32) -> Option<Path> {
    let sweep = sweep.clamp(-360.0, 360.0);
    let segs = (sweep.abs() / 90.0).ceil().max(1.0) as usize;
    let step = sweep.to_radians() / segs as f32;
    let k = 4.0 / 3.0 * (step / 4.0).tan() * r;
    let at = |a: f32| (cx + r * a.sin(), cy - r * a.cos());
    let a0 = start.to_radians();
    let mut pb = PathBuilder::new();
    let (x0, y0) = at(a0);
    pb.move_to(x0, y0);
    for i in 0..segs {
        let a = a0 + step * i as f32;
        let b = a + step;
        let (ax, ay) = at(a);
        let (bx, by) = at(b);
        pb.cubic_to(
            ax + k * a.cos(),
            ay + k * a.sin(),
            bx - k * b.cos(),
            by - k * b.sin(),
            bx,
            by,
        );
    }
    if sweep.abs() >= 360.0 {
        pb.close();
    }
    pb.finish()
}

fn rounded_rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    let r = r.clamp(0.0, w.min(h) / 2.0);
    if r < 0.5 {
        return Rect::from_xywh(x, y, w, h).map(PathBuilder::from_rect);
    }
    let k = r * 0.552_284_8;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

/// Maps an image of `iw`×`ih` into the rectangle `(x, y, w, h)` with `fit`.
fn fit_transform(iw: f32, ih: f32, x: f32, y: f32, w: f32, h: f32, fit: Fit) -> Transform {
    let (sx, sy) = match fit {
        Fit::Stretch => (w / iw, h / ih),
        Fit::Cover => {
            let s = (w / iw).max(h / ih);
            (s, s)
        }
        Fit::Contain => {
            let s = (w / iw).min(h / ih);
            (s, s)
        }
    };
    let tx = x + (w - iw * sx) / 2.0;
    let ty = y + (h - ih * sy) / 2.0;
    Transform::from_row(sx, 0.0, 0.0, sy, tx, ty)
}

#[derive(Default)]
struct History {
    samples: VecDeque<f32>,
    last: Option<Duration>,
    /// Samples taken in all (the graph changes with each).
    taken: u64,
    /// The range the graph shows: it widens at once to show every sample and
    /// narrows a little with each new one, so it never jumps in.
    range: Option<(f32, f32)>,
}

/// After this long without a look (or three of the graph's intervals, if that is
/// longer) a graph shows a gap.
const GAP_AFTER: Duration = Duration::from_secs(3);

/// How much of the way to a narrower range the graph goes with each sample.
const NARROWING: f32 = 0.1;

/// The least span of a graph's automatic range: its own, else 5 for a temperature,
/// 10 for a percentage and a tenth of the value otherwise.
fn least_span(s: &Sparkline, latest: f32) -> f32 {
    if let Some(span) = s.min_span.filter(|m| m.is_finite()) {
        return span.max(0.0);
    }
    let name = s.value.as_str();
    if name.ends_with("temp") || name.ends_with("hotspot") {
        5.0
    } else if name.ends_with("load") || name.ends_with(".fan") {
        10.0
    } else {
        latest.abs() / 10.0
    }
}

/// The range that shows `samples`: the graph's fixed ends, the lowest and highest
/// sample for the others, at least [`least_span`] apart.
fn wanted_range(s: &Sparkline, samples: &VecDeque<f32>) -> Option<(f32, f32)> {
    let (low, high) = samples
        .iter()
        .filter(|v| v.is_finite())
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &v| (lo.min(v), hi.max(v)));
    if low > high {
        return None;
    }
    let (mut lo, mut hi) = (s.min.unwrap_or(low), s.max.unwrap_or(high));
    let latest = samples.iter().rev().copied().find(|v| v.is_finite()).unwrap_or(0.0);
    let span = least_span(s, latest);
    if hi - lo < span {
        match (s.min, s.max) {
            (None, None) => {
                let mid = (low + high) / 2.0;
                (lo, hi) = (mid - span / 2.0, mid + span / 2.0);
            }
            (Some(_), None) => hi = lo + span,
            (None, Some(_)) => lo = hi - span,
            (Some(_), Some(_)) => {}
        }
    }
    if (hi - lo).abs() < 1e-6 {
        lo -= 1.0;
        hi += 1.0;
    }
    Some((lo, hi))
}

impl History {
    /// Whether [`History::take`] takes something at time `t`: the graph's interval
    /// is over, and there is a value or a graph to leave a gap in.
    fn due(&self, s: &Sparkline, v: Option<f64>, t: Duration) -> bool {
        let interval = Duration::from_millis(s.interval_ms as u64);
        match self.last {
            Some(last) => t.saturating_sub(last) >= interval,
            None => v.is_some(),
        }
    }

    /// Takes the value at time `t` in, if the graph's interval is over: a gap (NaN)
    /// without one, and one for each interval of a long time without a look (the PC
    /// asleep, see [`GAP_AFTER`]), so the time across the graph stays true. Shorter
    /// ones, as on a screen drawn less often than the graph takes readings, are
    /// filled along the straight line from the reading before.
    fn take(&mut self, s: &Sparkline, v: Option<f64>, t: Duration) {
        if !self.due(s, v, t) {
            return;
        }
        let now = v.map_or(f32::NAN, |v| v as f32);
        if let Some(last) = self.last {
            let interval = Duration::from_millis(u64::from(s.interval_ms.max(1)));
            let passed = t.saturating_sub(last);
            let missed = (passed.as_millis() / interval.as_millis()).saturating_sub(1).min(u128::from(s.samples)) as u32;
            let before = self.samples.back().copied().filter(|_| passed <= GAP_AFTER.max(interval * 3)).unwrap_or(f32::NAN);
            for i in 1..=missed {
                // A gap on either side stays a gap.
                self.samples.push_back(before + (now - before) * i as f32 / (missed + 1) as f32);
            }
        }
        self.samples.push_back(now);
        while self.samples.len() > s.samples as usize {
            self.samples.pop_front();
        }
        self.last = Some(t);
        self.taken += 1;
        let Some((lo, hi)) = wanted_range(s, &self.samples) else {
            self.range = None;
            return;
        };
        self.range = Some(match self.range {
            Some((was_lo, was_hi)) => (
                if s.min.is_some() || lo < was_lo { lo } else { was_lo + (lo - was_lo) * NARROWING },
                if s.max.is_some() || hi > was_hi { hi } else { was_hi + (hi - was_hi) * NARROWING },
            ),
            None => (lo, hi),
        });
    }
}

/// The shape of a gauge's glide to a new reading, which takes the layout's
/// `smoothing_ms` ("eases ... over about this many milliseconds"): fast at first and
/// slower towards the end, as `1 - e^(-3x)`, stretched by 5 % so that it arrives at the
/// end and stays (the easing before never arrived, so a dashboard never stood still).
const GLIDE_SHAPE: f32 = 3.0;

/// How a value shown by gauges glides from one reading to the next ([`GLIDE_SHAPE`]).
#[derive(Clone, Copy, Debug)]
struct Glide {
    from: f32,
    to: f32,
    start: Duration,
    /// The last picture drawn showed a value between two readings: once the glide is
    /// over, one more shows the reading exactly.
    drawn_between: bool,
}

impl Glide {
    fn standing(at: f32, t: Duration) -> Self {
        Self { from: at, to: at, start: t, drawn_between: false }
    }

    fn span(tau_ms: u32) -> f32 {
        tau_ms as f32 / 1000.0
    }

    /// Turns to a new reading from where it is at time `t`; the same reading again
    /// changes nothing.
    fn turn_to(&mut self, to: f32, t: Duration, tau_ms: u32) {
        if to != self.to {
            *self = Self { from: self.at(t, tau_ms), to, start: t, drawn_between: self.drawn_between };
        }
    }

    /// Whether it has arrived at time `t`.
    fn over(&self, t: Duration, tau_ms: u32) -> bool {
        t.saturating_sub(self.start).as_secs_f32() >= Self::span(tau_ms)
    }

    /// The value at time `t`: exactly `to` once it is over.
    fn at(&self, t: Duration, tau_ms: u32) -> f32 {
        if self.over(t, tau_ms) {
            return self.to;
        }
        let x = t.saturating_sub(self.start).as_secs_f32() / Self::span(tau_ms);
        let f = (1.0 - (-GLIDE_SHAPE * x).exp()) / (1.0 - (-GLIDE_SHAPE).exp());
        self.from + (self.to - self.from) * f
    }
}

/// What an element shows, as far as it changes with values and time: two pictures
/// whose elements all look the same are the same picture.
#[derive(Clone, Debug, PartialEq)]
enum Look {
    /// Nothing that changes (a shape; a picture's frames are told by
    /// [`Renderer::pictures_change_at`]).
    Fixed,
    /// A ring or bar: how far it is filled, in whole pixels along its outer edge
    /// (`None` without a value), its colour where that follows the value, and whether
    /// a glide is over that the last picture showed half-way.
    Gauge { pixels: Option<i64>, color: Option<Rgba8>, settle: bool },
    /// Words as drawn, and their colour where that follows the value.
    Words(String, Option<Rgba8>),
    /// A graph: how many samples it has taken by now.
    Graph(u64),
    /// A clock's time.
    Time(Option<LocalTime>),
    /// Moves at every frame (particles).
    Moving(Duration),
}

/// A ring or bar as far as its value shows: its binding, its range, the length of its
/// outer edge in pixels, and what gives it its colour.
struct Gauge<'a> {
    name: &'a str,
    range: (f32, f32),
    length: f32,
    thresholds: &'a [Threshold],
    gradient: bool,
    colors: &'a [Stop],
}

impl Gauge<'_> {
    /// What it shows at the value `v`: how far it is filled, in whole pixels along its
    /// length, and its colour for that many pixels (a colour by value moves with the
    /// fill; a threshold's colour goes by the value; none where the colours run along
    /// the gauge).
    fn shows(&self, v: f32) -> (i64, Option<Rgba8>) {
        let (min, max) = self.range;
        let span = max - min;
        let frac = if span.abs() < f32::EPSILON { 0.0 } else { ((v - min) / span).clamp(0.0, 1.0) };
        // Drawn from a thousandth on (`draw_ring`, `draw_bar`).
        let pixels = if frac <= 0.001 { -1 } else { (frac * self.length).round() as i64 };
        let filled = if self.length > 0.0 { (pixels.max(0) as f32 / self.length).clamp(0.0, 1.0) } else { frac };
        let color = match threshold_color(self.thresholds, Some(f64::from(v))) {
            Some(c) => Some(c.rgba()),
            None if self.gradient && self.colors.len() >= 2 => None,
            None => Some(color_at(self.colors, filled, Rgba8::rgb(0x2f, 0xd1, 0xff))),
        };
        (pixels, color)
    }
}

/// The parts of the frame outside the visible circle of a round screen: byte spans
/// to clear, and anti-aliased edge pixels with their coverage.
#[derive(Default)]
struct RoundMask {
    spans: Vec<(usize, usize)>,
    edge: Vec<(usize, u8)>,
}

/// A picture for `image` backgrounds and elements, with the frame to draw ready.
struct Slot {
    picture: Arc<Picture>,
    /// Frame `shown`, premultiplied as tiny-skia draws it.
    pixmap: Pixmap,
    shown: usize,
}

impl Slot {
    fn new(picture: Arc<Picture>) -> Option<Self> {
        let mut pixmap = Pixmap::new(picture.width(), picture.height())?;
        picture.write_premultiplied(0, pixmap.data_mut());
        Some(Self { picture, pixmap, shown: 0 })
    }

    /// Whether the frame for time `t` is another than the one ready.
    fn moves(&self, t: Duration) -> bool {
        self.picture.is_animated() && self.picture.frame_at(t) != self.shown
    }

    /// Gets the frame for time `t` ready.
    fn show(&mut self, t: Duration) {
        if self.moves(t) {
            self.shown = self.picture.frame_at(t);
            self.picture.write_premultiplied(self.shown, self.pixmap.data_mut());
        }
    }
}

/// Renders one layout for one screen.
pub struct Renderer {
    width: u32,
    height: u32,
    shape: LcdShape,
    /// The layout as given, and as drawn ([`Layout::resolved`], or
    /// [`Layout::resolved_lit`] in the lighting's colours).
    source: Layout,
    layout: Layout,
    /// The lighting's colours, as last set ([`Renderer::set_lighting`]), and the lights
    /// as the background, ready to draw, with how much of them shows.
    lighting: Option<Lighting>,
    backdrop: Option<(Pixmap, f32)>,
    /// That background stretched over the screen, by the cells it was made of: made once
    /// for each new picture of the lights, as stretching it at every frame costs a lot.
    backdrop_full: Option<(Vec<u8>, Pixmap)>,
    font: Font,
    images: HashMap<String, Slot>,
    /// The time of the frame being drawn (animated pictures show its frame).
    clock: Duration,
    pixmap: Pixmap,
    base: Option<Pixmap>,
    base_elements: usize,
    round_mask: RoundMask,
    /// The last picture [`Renderer::render_changed_at`] handed out. It trades
    /// places with `pixmap` instead of being copied.
    previous: Option<Pixmap>,
    /// Each binding's glide, as gauges show it ([`Glide`]).
    glides: HashMap<String, Glide>,
    /// What each element showed in the last picture drawn ([`Look`]).
    drawn: Option<Vec<Look>>,
    history: HashMap<usize, History>,
    /// How far each particles element has turned (degrees, before each dot's own
    /// pace) and when it was last drawn.
    orbits: HashMap<usize, (f64, Duration)>,
    started: Instant,
}

impl Renderer {
    /// A renderer for a `width`×`height` screen. Fails if the layout is invalid.
    /// It draws the layout [`Layout::resolved`], in its theme.
    pub fn new(width: u32, height: u32, shape: LcdShape, layout: Layout) -> Result<Self, String> {
        layout.validate()?;
        let pixmap = Pixmap::new(width, height).ok_or("invalid screen size")?;
        let mut font = Font::embedded();
        font.set_style(layout.theme.as_ref().map(|t| t.font).unwrap_or_default());
        let mut r = Self {
            width,
            height,
            shape,
            layout: layout.resolved(),
            source: layout,
            lighting: None,
            backdrop: None,
            backdrop_full: None,
            font,
            images: HashMap::new(),
            clock: Duration::ZERO,
            pixmap,
            base: None,
            base_elements: 0,
            round_mask: RoundMask::default(),
            previous: None,
            glides: HashMap::new(),
            drawn: None,
            history: HashMap::new(),
            orbits: HashMap::new(),
            started: Instant::now(),
        };
        r.round_mask = r.build_round_mask();
        Ok(r)
    }

    /// The layout drawn, [`Layout::resolved`].
    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// Replaces the layout (keeps images; resets smoothing and history).
    pub fn set_layout(&mut self, layout: Layout) -> Result<(), String> {
        layout.validate()?;
        self.font.set_style(layout.theme.as_ref().map(|t| t.font).unwrap_or_default());
        self.source = layout;
        self.apply_lighting();
        self.base = None;
        self.previous = None;
        self.drawn = None;
        self.glides.clear();
        self.history.clear();
        self.orbits.clear();
        Ok(())
    }

    /// Draws the layout in the colours of the lighting from now on (`None`: in its
    /// own). Whether that changes the picture: lighting that looks the same as before
    /// ([`Lighting::looks_like`]) changes nothing, so nothing needs drawing. Gauges
    /// keep gliding and graphs their history.
    pub fn set_lighting(&mut self, lighting: Option<Lighting>) -> bool {
        let same = match (&self.lighting, &lighting) {
            (None, None) => true,
            (Some(a), Some(b)) => a.looks_like(b),
            _ => false,
        };
        if same {
            return false;
        }
        self.lighting = lighting;
        self.apply_lighting();
        self.base = None;
        self.drawn = None;
        true
    }

    /// The lighting's colours drawn now, readable on the layout's background, if any.
    pub fn lit_colours(&self) -> Option<LitColours> {
        let l = self.lighting.as_ref()?;
        Some(lighting::lit_colours(&self.source, l, self.backdrop.as_ref().map(|(p, _)| p.data())))
    }

    /// Resolves the layout in the lighting's colours (see [`Renderer::set_lighting`])
    /// and gets its background ready.
    fn apply_lighting(&mut self) {
        let Some(l) = &self.lighting else {
            self.layout = self.source.resolved();
            self.backdrop = None;
            return;
        };
        // A picture the layout has as its background stays.
        let pictured = matches!(self.source.background, Background::Image { .. });
        self.backdrop = match &l.backdrop {
            Some(b) if !pictured && l.amount > 0.0 => {
                let rgb = lighting::backdrop_for(&self.source, &b.rgb);
                Pixmap::new(b.cols, b.rows).map(|mut p| {
                    for (px, c) in p.data_mut().chunks_exact_mut(4).zip(rgb.chunks_exact(3)) {
                        px.copy_from_slice(&[c[0], c[1], c[2], 255]);
                    }
                    (p, l.amount)
                })
            }
            _ => None,
        };
        self.backdrop_full = match (&self.backdrop, self.backdrop_full.take()) {
            (Some((cells, _)), Some((made_of, full))) if made_of == cells.data() => Some((made_of, full)),
            (Some((cells, _)), _) => stretch(cells, self.width, self.height).map(|full| (cells.data().to_vec(), full)),
            (None, _) => None,
        };
        let lit = lighting::lit_colours(&self.source, l, self.backdrop.as_ref().map(|(p, _)| p.data()));
        self.layout = self.source.resolved_lit(Some(lit));
    }

    /// Whether the layout has a graph, which needs its values also while it isn't shown.
    pub fn has_graphs(&self) -> bool {
        self.layout.elements.iter().any(|e| matches!(e, Element::Sparkline(_)))
    }

    /// Lets go of the pictures and what was drawn, for a layout that isn't shown now:
    /// its graphs keep their history, and go on with [`Renderer::sample`].
    pub fn rest(&mut self) {
        self.images.clear();
        self.base = None;
        self.previous = None;
        self.drawn = None;
    }

    /// Takes the values at time `t` into the graphs without drawing.
    pub fn sample(&mut self, values: &dyn Values, t: Duration) {
        for (index, e) in self.layout.elements.iter().enumerate() {
            if let Element::Sparkline(s) = e {
                let v = read_value(values, &s.value).filter(|v| v.is_finite());
                self.history.entry(index).or_default().take(s, v, t);
            }
        }
    }

    /// Whether the picture changes from frame to frame even with the same values
    /// (particles move), so every frame has to be drawn.
    pub fn animates(&self) -> bool {
        self.layout.moves()
    }

    /// Changes the screen shape (some drivers let the user correct it).
    pub fn set_shape(&mut self, shape: LcdShape) {
        if shape != self.shape {
            self.shape = shape;
            self.round_mask = self.build_round_mask();
        }
    }

    /// Supplies a picture for `"image"` backgrounds and elements.
    pub fn insert_image(&mut self, name: impl Into<String>, image: &Frame) {
        self.insert_picture(name, Arc::new(Picture::from_frame(image)));
    }

    /// Supplies a picture, still or animated, for `"image"` backgrounds and
    /// elements named `name`. Animations play at their own timing (the time given
    /// to [`Renderer::render_at`]), looping. A picture much larger than the layout
    /// draws it is scaled down first: that looks better than shrinking it while
    /// drawing and takes less memory. So insert pictures after
    /// [`Renderer::set_layout`].
    pub fn insert_picture(&mut self, name: impl Into<String>, picture: Arc<Picture>) {
        let name = name.into();
        let picture = match self.draw_scale(&name, &picture) {
            // Animations only when that at least halves them: their frames are
            // then kept as RGBA, which takes no more than the palette form.
            Some(s) if s < 0.95 && (!picture.is_animated() || s <= 0.5) => {
                let side = |v: u32| ((v as f32 * s).ceil() as u32).max(1);
                Arc::new(picture.resized(side(picture.width()), side(picture.height())))
            }
            _ => picture,
        };
        if let Some(slot) = Slot::new(picture) {
            self.images.insert(name, slot);
            self.base = None;
        }
    }

    /// Takes picture `name` away: what showed it shows nothing.
    pub fn remove_image(&mut self, name: &str) {
        if self.images.remove(name).is_some() {
            self.base = None;
        }
    }

    /// Whether an animated picture the layout draws shows another frame at `t` than
    /// in the last frame drawn: then a frame drawn at `t` differs even with the
    /// same values.
    pub fn pictures_change_at(&self, t: Duration) -> bool {
        let used = self.layout.image_names();
        self.images
            .iter()
            .any(|(name, slot)| slot.moves(t) && used.contains(&name.as_str()))
    }

    /// When after `t` an animated picture the layout draws shows its next frame.
    pub fn next_picture_change(&self, t: Duration) -> Option<Duration> {
        let used = self.layout.image_names();
        self.images
            .iter()
            .filter(|(name, _)| used.contains(&name.as_str()))
            .filter_map(|(_, slot)| slot.picture.next_change(t))
            .min()
    }

    /// The largest scale the layout draws picture `name` at, if it draws it.
    fn draw_scale(&self, name: &str, picture: &Picture) -> Option<f32> {
        let (iw, ih) = (picture.width() as f32, picture.height() as f32);
        let scale = |w: f32, h: f32, fit: Fit| match fit {
            Fit::Cover | Fit::Stretch => (w / iw).max(h / ih),
            Fit::Contain => (w / iw).min(h / ih),
        };
        let mut uses = Vec::new();
        if let Background::Image { image, fit, .. } = &self.layout.background
            && image == name
        {
            uses.push(scale(self.width as f32, self.height as f32, *fit));
        }
        for e in &self.layout.elements {
            if let Element::Image(im) = e
                && im.image == name
            {
                let (_, _, w, h) = self.rect(im.rect);
                uses.push(scale(w, h, im.fit));
            }
        }
        uses.into_iter().reduce(f32::max)
    }

    /// Whether an animated picture drawn into the base shows another frame at `t`.
    fn base_moves(&self, t: Duration) -> bool {
        let background = match &self.layout.background {
            Background::Image { image, .. } => Some(image),
            _ => None,
        };
        let elements = self.layout.elements[..self.base_elements.min(self.layout.elements.len())]
            .iter()
            .filter_map(|e| match e {
                Element::Image(im) => Some(&im.image),
                _ => None,
            });
        background
            .into_iter()
            .chain(elements)
            .any(|name| self.images.get(name).is_some_and(|s| s.moves(t)))
    }

    /// Draws a frame with the current values.
    pub fn render(&mut self, values: &dyn Values) -> Frame {
        let t = self.started.elapsed();
        self.render_at(values, t)
    }

    /// Draws a frame at time `t` (for smoothing and sparkline sampling).
    pub fn render_at(&mut self, values: &dyn Values, t: Duration) -> Frame {
        self.draw(values, t);
        Frame::from_rgba(self.width, self.height, self.pixmap.data().to_vec())
            .expect("pixmap size matches")
    }

    /// Draws the picture into `pixmap`, every pixel of it (the base or black first).
    fn draw(&mut self, values: &dyn Values, t: Duration) {
        self.clock = t;
        if self.base.is_some() && self.base_moves(t) {
            self.base = None;
        }
        if self.base.is_none() {
            self.build_base(values, t);
        }
        if let Some(base) = &self.base {
            self.pixmap.data_mut().copy_from_slice(base.data());
        }
        for i in self.base_elements..self.layout.elements.len() {
            let e = self.layout.elements[i].clone();
            self.draw_element(i, &e, values, t);
        }
        if self.shape == LcdShape::Round && self.layout.mask_round {
            let data = self.pixmap.data_mut();
            for &(start, len) in &self.round_mask.spans {
                data[start..start + len].fill(0);
            }
            for &(o, cov) in &self.round_mask.edge {
                for c in &mut data[o..o + 4] {
                    *c = ((*c as u32 * cov as u32 + 127) / 255) as u8;
                }
            }
        }
        self.drawn = Some(self.looks(values, t));
    }

    /// Whether a picture drawn with `values` at time `t` would look the same as the
    /// last one drawn: every element shows the same ([`Look`]) and no animated
    /// picture shows another frame. Then it needn't be drawn.
    ///
    /// A gauge's new reading that would show starts its glide here, as drawing it
    /// would: the picture of this moment is the same (the glide starts where the gauge
    /// stands), and the next ones show it on its way. Left to the next picture drawn,
    /// a ring or bar with nothing beside it that changes would wait for one that
    /// never comes.
    pub fn looks_unchanged(&mut self, values: &dyn Values, t: Duration) -> bool {
        self.hear(values, t);
        self.drawn.as_ref().is_some_and(|drawn| *drawn == self.looks(values, t)) && !self.pictures_change_at(t)
    }

    /// Turns each ring's and bar's glide to its latest reading where that would show:
    /// another pixel of the gauge, or another colour (see
    /// [`Renderer::looks_unchanged`]). A reading that wobbles below that leaves the glide
    /// where it is, so nothing is drawn for it. A gauge that was never drawn has no glide
    /// yet: its first picture starts it. Particles are drawn at every frame.
    fn hear(&mut self, values: &dyn Values, t: Duration) {
        let tau = self.layout.smoothing_ms;
        if tau == 0 || self.glides.is_empty() {
            return;
        }
        // Which glides turn (the gauges are read from the whole renderer), then they do.
        let mut turns: Vec<(usize, f32)> = Vec::new();
        for (i, e) in self.layout.elements.iter().enumerate() {
            let Some(gauge) = self.gauge(e) else { continue };
            let Some(raw) = read_value(values, gauge.name).filter(|v| v.is_finite()) else {
                continue;
            };
            let raw = raw as f32;
            if self.glides.get(gauge.name).is_some_and(|g| raw != g.to && gauge.shows(raw) != gauge.shows(g.to)) {
                turns.push((i, raw));
            }
        }
        for (i, raw) in turns {
            let name = match &self.layout.elements[i] {
                Element::Ring(r) => &r.value,
                Element::Bar(b) => &b.value,
                _ => continue,
            };
            if let Some(g) = self.glides.get_mut(name.as_str()) {
                g.turn_to(raw, t, tau);
            }
        }
    }

    /// What each element would show with `values` at time `t`.
    fn looks(&self, values: &dyn Values, t: Duration) -> Vec<Look> {
        self.layout.elements.iter().enumerate().map(|(i, e)| self.look(i, e, values, t)).collect()
    }

    fn look(&self, index: usize, e: &Element, values: &dyn Values, t: Duration) -> Look {
        match e {
            Element::Ring(_) | Element::Bar(_) => self.gauge(e).map_or(Look::Fixed, |g| self.gauge_look(&g, values, t)),
            Element::Value(v) => {
                let value = read_value(values, &v.value).map(|x| x * v.scale as f64);
                let number = format!("{}{}{}", v.prefix, format_number(value, v.decimals), v.suffix);
                // Its colour as of the number printed: a colour by value moves with it.
                let step = 10f64.powi(i32::from(v.decimals.min(9)));
                let printed = value.map(|x| (x * step).round() / step);
                Look::Words(number, Some(value_color(v, printed)))
            }
            Element::Text(tx) => match &tx.fallback {
                Some(f) if !template_has_value(&tx.text, values) => Look::Words(f.clone(), None),
                _ => Look::Words(format_template(&tx.text, values), None),
            },
            Element::Sparkline(s) => {
                let v = read_value(values, &s.value).filter(|v| v.is_finite());
                let h = self.history.get(&index);
                let taken = h.map_or(0, |h| h.taken);
                let due = h.map_or(v.is_some(), |h| h.due(s, v, t));
                Look::Graph(taken + u64::from(due))
            }
            Element::Clock(_) => Look::Time(values.local_time()),
            Element::Particles(_) => Look::Moving(t),
            Element::Circle(_) | Element::Rect(_) | Element::Image(_) => Look::Fixed,
        }
    }

    /// A ring or bar as far as its value shows.
    fn gauge<'a>(&self, e: &'a Element) -> Option<Gauge<'a>> {
        match e {
            Element::Ring(r) => Some(Gauge {
                name: &r.value,
                range: (r.min, r.max),
                length: (self.unit(r.radius) + self.unit(r.thickness) / 2.0) * r.sweep.abs().min(360.0).to_radians(),
                thresholds: &r.thresholds,
                gradient: r.gradient,
                colors: &r.colors,
            }),
            Element::Bar(b) => {
                let (_, _, w, h) = self.rect(b.rect);
                Some(Gauge {
                    name: &b.value,
                    range: (b.min, b.max),
                    length: if b.vertical { h } else { w },
                    thresholds: &b.thresholds,
                    gradient: b.gradient,
                    colors: &b.colors,
                })
            }
            _ => None,
        }
    }

    /// A gauge's [`Look`]: what it shows of its value as it glides ([`Gauge::shows`]).
    fn gauge_look(&self, gauge: &Gauge, values: &dyn Values, t: Duration) -> Look {
        let Some((v, settle)) = self.eased(gauge.name, read_value(values, gauge.name), t) else {
            return Look::Gauge { pixels: None, color: None, settle: false };
        };
        let (pixels, color) = gauge.shows(v);
        Look::Gauge { pixels: Some(pixels), color, settle }
    }

    /// Like [`Renderer::render`], but `None` when the picture is the same as the last
    /// one this returned, so the caller can skip encoding and USB traffic.
    pub fn render_changed(&mut self, values: &dyn Values) -> Option<Frame> {
        let t = self.started.elapsed();
        self.render_changed_at(values, t)
    }

    /// [`Renderer::render_changed`] at time `t`. An unchanged picture costs no copy;
    /// a changed one is kept by trading buffers, so only the frame handed out is one.
    pub fn render_changed_at(&mut self, values: &dyn Values, t: Duration) -> Option<Frame> {
        self.draw(values, t);
        if self.previous.as_ref().is_some_and(|p| p.data() == self.pixmap.data()) {
            return None;
        }
        // `pixmap` is drawn afresh in full every time, so it can take the old picture.
        let spare = match self.previous.take() {
            Some(old) => old,
            None => Pixmap::new(self.width, self.height).expect("size checked in new"),
        };
        let shown = std::mem::replace(&mut self.pixmap, spare);
        let frame = Frame::from_rgba(self.width, self.height, shown.data().to_vec())
            .expect("pixmap size matches");
        self.previous = Some(shown);
        Some(frame)
    }

    /// Forgets the last frame, so the next [`Renderer::render_changed`] returns one
    /// (after the device was reconnected, for example).
    pub fn invalidate(&mut self) {
        self.previous = None;
        self.drawn = None;
    }

    /// The pixels not fully inside the inscribed circle.
    fn build_round_mask(&self) -> RoundMask {
        let mut out = RoundMask::default();
        if self.shape != LcdShape::Round {
            return out;
        }
        let (w, h) = (self.width as f32, self.height as f32);
        let Some(mut mask) = Mask::new(self.width, self.height) else {
            return out;
        };
        if let Some(c) = PathBuilder::from_circle(w / 2.0, h / 2.0, w.min(h) / 2.0) {
            mask.fill_path(&c, FillRule::Winding, true, Transform::identity());
        }
        let mut run: Option<usize> = None;
        for (i, &c) in mask.data().iter().enumerate() {
            if c == 0 {
                run.get_or_insert(i);
                continue;
            }
            if let Some(start) = run.take() {
                out.spans.push((start * 4, (i - start) * 4));
            }
            if c < 255 {
                out.edge.push((i * 4, c));
            }
        }
        if let Some(start) = run {
            out.spans.push((start * 4, (mask.data().len() - start) * 4));
        }
        out
    }

    fn build_base(&mut self, values: &dyn Values, t: Duration) {
        self.pixmap.fill(tiny_skia::Color::BLACK);
        self.draw_background();
        let n = self
            .layout
            .elements
            .iter()
            .take_while(|e| e.is_static())
            .count();
        for i in 0..n {
            let e = self.layout.elements[i].clone();
            self.draw_element(i, &e, values, t);
        }
        self.base_elements = n;
        self.base = Some(self.pixmap.clone());
    }

    fn px(&self, x: f32) -> f32 {
        x * self.width as f32
    }

    fn py(&self, y: f32) -> f32 {
        y * self.height as f32
    }

    fn unit(&self, s: f32) -> f32 {
        s * self.width.min(self.height) as f32
    }

    fn rect(&self, r: [f32; 4]) -> (f32, f32, f32, f32) {
        (self.px(r[0]), self.py(r[1]), self.px(r[2]), self.py(r[3]))
    }

    fn draw_background(&mut self) {
        let (w, h) = (self.width as f32, self.height as f32);
        let full = Rect::from_xywh(0.0, 0.0, w, h).expect("non-empty");
        match self.layout.background.clone() {
            Background::Solid { color } => self.pixmap.fill(color.to_skia()),
            Background::LinearGradient { stops, angle } => {
                let shader = linear_across(0.0, 0.0, w, h, angle, &stops);
                let fallback = stops.first().map_or(Rgba8::rgb(0, 0, 0), |s| s.color.rgba());
                let paint = with_shader(shader, fallback);
                self.pixmap.fill_rect(full, &paint, Transform::identity(), None);
            }
            Background::RadialGradient {
                stops,
                center,
                radius,
            } => {
                let c = Point::from_xy(self.px(center[0]), self.py(center[1]));
                let shader = RadialGradient::new(
                    c,
                    0.0,
                    c,
                    self.unit(radius),
                    skia_stops(&stops),
                    SpreadMode::Pad,
                    Transform::identity(),
                );
                let fallback = stops.first().map_or(Rgba8::rgb(0, 0, 0), |s| s.color.rgba());
                let paint = with_shader(shader, fallback);
                self.pixmap.fill_rect(full, &paint, Transform::identity(), None);
            }
            Background::Image { image, fit, dim } => {
                self.draw_image(&image, (0.0, 0.0, w, h), fit, 1.0);
                if dim > 0.0 {
                    let shade = Rgba8 {
                        r: 0,
                        g: 0,
                        b: 0,
                        a: (dim.clamp(0.0, 1.0) * 255.0) as u8,
                    };
                    self.pixmap
                        .fill_rect(full, &solid(shade), Transform::identity(), None);
                }
            }
        }
        // The lights over the layout's own background, as far as they show.
        if let (Some((_, amount)), Some((_, lights))) = (&self.backdrop, &self.backdrop_full) {
            let paint = PixmapPaint { opacity: amount.clamp(0.0, 1.0), ..Default::default() };
            self.pixmap.draw_pixmap(0, 0, lights.as_ref(), &paint, Transform::identity(), None);
        }
    }

    fn draw_image(&mut self, name: &str, (x, y, w, h): (f32, f32, f32, f32), fit: Fit, opacity: f32) {
        let Some(slot) = self.images.get_mut(name) else {
            return;
        };
        slot.show(self.clock);
        let img = &slot.pixmap;
        let Some(dest) = Rect::from_xywh(x, y, w, h) else {
            return;
        };
        let t = fit_transform(img.width() as f32, img.height() as f32, x, y, w, h, fit);
        let shader = Pattern::new(
            img.as_ref(),
            SpreadMode::Pad,
            FilterQuality::Bilinear,
            opacity.clamp(0.0, 1.0),
            t,
        );
        let paint = Paint {
            shader,
            anti_alias: false,
            ..Default::default()
        };
        // Clip "contain" to the picture itself so no padding colour shows.
        let clip = if fit == Fit::Contain {
            let (iw, ih) = (img.width() as f32 * t.sx, img.height() as f32 * t.sy);
            Rect::from_xywh(t.tx, t.ty, iw, ih).unwrap_or(dest)
        } else {
            dest
        };
        // `img` borrows self.images; draw into a field that is not borrowed.
        let pixmap = &mut self.pixmap;
        pixmap.fill_rect(clip, &paint, Transform::identity(), None);
    }

    /// The value of a binding as drawn now: on its way to the latest reading
    /// ([`Glide`]). A new reading starts a new glide from where it is.
    fn smoothed(&mut self, name: &str, raw: Option<f64>, t: Duration) -> Option<f32> {
        let raw = raw.filter(|v| v.is_finite())? as f32;
        let tau = self.layout.smoothing_ms;
        if tau == 0 {
            return Some(raw);
        }
        let g = self.glides.entry(name.to_string()).or_insert_with(|| Glide::standing(raw, t));
        g.turn_to(raw, t, tau);
        let v = g.at(t, tau);
        g.drawn_between = v != g.to;
        Some(v)
    }

    /// The value a gauge stands at now on its glide, and whether a glide is over that
    /// the last picture showed half-way. A picture drawn turns the glide to the reading
    /// ([`Renderer::smoothed`]), and so does [`Renderer::hear`] before one is left out,
    /// for a reading that would show; one that wouldn't leaves the gauge where it is.
    fn eased(&self, name: &str, raw: Option<f64>, t: Duration) -> Option<(f32, bool)> {
        let raw = raw.filter(|v| v.is_finite())? as f32;
        let tau = self.layout.smoothing_ms;
        match self.glides.get(name).filter(|_| tau > 0) {
            None => Some((raw, false)),
            Some(g) => Some((g.at(t, tau), g.over(t, tau) && g.drawn_between)),
        }
    }

    fn draw_element(&mut self, index: usize, e: &Element, values: &dyn Values, t: Duration) {
        match e {
            Element::Ring(r) => {
                let v = self.smoothed(&r.value, read_value(values, &r.value), t);
                self.draw_ring(r, v);
            }
            Element::Bar(b) => {
                let v = self.smoothed(&b.value, read_value(values, &b.value), t);
                self.draw_bar(b, v);
            }
            Element::Value(v) => {
                let raw = read_value(values, &v.value).map(|x| x * v.scale as f64);
                self.draw_value(v, raw);
            }
            Element::Text(tx) => match &tx.fallback {
                Some(f) if !template_has_value(&tx.text, values) => self.draw_text(tx, f, false, false),
                _ => {
                    let s = format_template(&tx.text, values);
                    let tabular = template_is_tabular(&tx.text, values);
                    self.draw_text(tx, &s, tabular, template_has_words(&tx.text, values));
                }
            },
            Element::Sparkline(s) => {
                let v = read_value(values, &s.value).filter(|v| v.is_finite());
                self.draw_sparkline(index, s, v, t);
            }
            Element::Clock(c) => self.draw_clock(c, values.local_time()),
            Element::Particles(p) => {
                let v = match &p.value {
                    Some(name) => self.smoothed(name, read_value(values, name), t),
                    None => None,
                };
                self.draw_particles(index, p, v, t);
            }
            Element::Circle(c) => {
                let (cx, cy, r) = (self.px(c.center[0]), self.py(c.center[1]), self.unit(c.radius));
                if let Some(path) = PathBuilder::from_circle(cx, cy, r) {
                    self.fill_and_stroke(&path, c.fill, c.stroke, c.stroke_width);
                }
            }
            Element::Rect(r) => {
                let (x, y, w, h) = self.rect(r.rect);
                if let Some(path) = rounded_rect(x, y, w, h, self.unit(r.corner)) {
                    if !r.stops.is_empty() {
                        let shader = linear_across(x, y, w, h, r.angle, &r.stops);
                        let paint = with_shader(shader, r.stops[0].color.rgba());
                        self.pixmap
                            .fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
                    }
                    self.fill_and_stroke(&path, r.fill.filter(|_| r.stops.is_empty()), r.stroke, r.stroke_width);
                }
            }
            Element::Image(im) => {
                let rect = im.shaped(self.rect(im.rect));
                self.draw_image(&im.image, rect, im.fit, im.opacity);
            }
        }
    }

    /// An analog clock: marks for the minutes and hours, and the hands at `now`
    /// (none without a time). The hour hand is about half the face's radius, the
    /// minute hand reaches into the minute marks and the second hand, with a short
    /// tail, almost to the edge.
    fn draw_clock(&mut self, c: &ClockHands, now: Option<LocalTime>) {
        let (cx, cy) = (self.px(c.center[0]), self.py(c.center[1]));
        let (r, w) = (self.unit(c.radius), self.unit(c.width));
        // A straight stroke along the angle `deg` (clockwise from 12 o'clock) from
        // `from` to `to` (fractions of the radius; negative is behind the centre).
        let line = |pixmap: &mut Pixmap, deg: f32, from: f32, to: f32, width: f32, color: Rgba8| {
            let (s, cs) = deg.to_radians().sin_cos();
            let mut pb = PathBuilder::new();
            pb.move_to(cx + s * r * from, cy - cs * r * from);
            pb.line_to(cx + s * r * to, cy - cs * r * to);
            let stroke = Stroke {
                width,
                line_cap: LineCap::Round,
                ..Default::default()
            };
            if let Some(path) = pb.finish() {
                pixmap.stroke_path(&path, &solid(color), &stroke, Transform::identity(), None);
            }
        };
        if let Some(ticks) = c.ticks.map(Color::rgba) {
            for i in 0..60 {
                let (from, width) = match i {
                    _ if i % 15 == 0 => (0.84, w * 0.85),
                    _ if i % 5 == 0 => (0.89, w * 0.6),
                    _ => (0.95, w * 0.28),
                };
                let color = if i % 5 == 0 { ticks } else { Rgba8 { a: (ticks.a as u32 * 3 / 5) as u8, ..ticks } };
                line(&mut self.pixmap, i as f32 * 6.0, from, 0.995 - width / r / 2.0, width, color);
            }
        }
        let Some(now) = now else { return };
        let second = now.second.min(59) as f32;
        let minute = now.minute.min(59) as f32 + second / 60.0;
        let hour = (now.hour % 12) as f32 + minute / 60.0;
        let color = c.color.rgba();
        line(&mut self.pixmap, hour * 30.0, 0.0, 0.52, w * 1.4, color);
        line(&mut self.pixmap, minute * 6.0, 0.0, 0.8, w, color);
        let (cap, cap_color) = match c.second_color.map(Color::rgba) {
            Some(sc) => {
                line(&mut self.pixmap, second * 6.0, -0.16, 0.9, (w * 0.36).max(1.0), sc);
                (w * 0.95, sc)
            }
            None => (w * 1.1, color),
        };
        if let Some(dot) = PathBuilder::from_circle(cx, cy, cap) {
            self.pixmap
                .fill_path(&dot, &solid(cap_color), FillRule::Winding, Transform::identity(), None);
        }
    }

    /// The particles at time `t`: each dot keeps its own place in the band, pace,
    /// size and twinkle (from its number), and the whole swarm turns by the speed
    /// of each frame, so a change of speed never makes them jump.
    fn draw_particles(&mut self, index: usize, p: &Particles, v: Option<f32>, t: Duration) {
        let frac = v.map(|v| {
            let span = p.max - p.min;
            if span.abs() < f32::EPSILON { 0.0 } else { ((v - p.min) / span).clamp(0.0, 1.0) }
        });
        let speed = p.speed * frac.map_or(1.0, |f| 0.2 + 0.8 * f);
        let turn = self.orbits.entry(index).or_insert((0.0, t));
        // A long pause (the screen was off) doesn't make them leap.
        let dt = t.saturating_sub(turn.1).as_secs_f64().min(1.0);
        turn.0 += f64::from(speed) * dt;
        turn.1 = t;
        let turned = turn.0;
        let (cx, cy) = (self.px(p.center[0]), self.py(p.center[1]));
        let (radius, spread, size) = (self.unit(p.radius), self.unit(p.spread), self.unit(p.size));
        let accent = Rgba8::rgb(0x2f, 0xd1, 0xff);
        let shared = frac.map(|f| color_at(&p.colors, f, accent));
        let secs = t.as_secs_f32();
        for i in 0..p.count {
            let u = |k: u32| particle_hash(i, k);
            let pace = 0.55 + 0.9 * f64::from(u(1));
            let angle = (f64::from(u(0)) * 360.0 + turned * pace).rem_euclid(360.0) as f32;
            // Most stay near the middle of the band.
            let r = radius + (u(2) + u(3) - 1.0) * spread;
            let dot = size * (0.3 + 0.7 * u(4) * u(4));
            let twinkle = 0.5 + 0.5 * (secs * (0.8 + 2.2 * u(5)) + u(6) * std::f32::consts::TAU).sin();
            let alpha = 0.3 + 0.7 * twinkle;
            let color = shared.unwrap_or_else(|| color_at(&p.colors, u(7), accent));
            let fade = |a: f32| Rgba8 { a: (color.a as f32 * a).round().clamp(0.0, 255.0) as u8, ..color };
            let (sin, cos) = angle.to_radians().sin_cos();
            let at = Point::from_xy(cx + sin * r, cy - cos * r);
            if p.glow
                && let Some(halo) = PathBuilder::from_circle(at.x, at.y, dot * layout::GLOW)
            {
                let shader = RadialGradient::new(
                    at,
                    0.0,
                    at,
                    dot * layout::GLOW,
                    vec![
                        GradientStop::new(0.0, fade(alpha * 0.45).to_skia()),
                        GradientStop::new(1.0, fade(0.0).to_skia()),
                    ],
                    SpreadMode::Pad,
                    Transform::identity(),
                );
                let paint = with_shader(shader, fade(alpha * 0.2));
                self.pixmap
                    .fill_path(&halo, &paint, FillRule::Winding, Transform::identity(), None);
            }
            if let Some(core) = PathBuilder::from_circle(at.x, at.y, dot) {
                self.pixmap
                    .fill_path(&core, &solid(fade(alpha)), FillRule::Winding, Transform::identity(), None);
            }
        }
    }

    fn fill_and_stroke(&mut self, path: &Path, fill: Option<Color>, stroke: Option<Color>, width: f32) {
        if let Some(f) = fill {
            self.pixmap
                .fill_path(path, &solid(f.rgba()), FillRule::Winding, Transform::identity(), None);
        }
        if let Some(s) = stroke {
            let st = Stroke {
                width: self.unit(width),
                ..Default::default()
            };
            self.pixmap
                .stroke_path(path, &solid(s.rgba()), &st, Transform::identity(), None);
        }
    }

    fn draw_ring(&mut self, r: &Ring, v: Option<f32>) {
        let (cx, cy) = (self.px(r.center[0]), self.py(r.center[1]));
        let (radius, width) = (self.unit(r.radius), self.unit(r.thickness));
        let stroke = Stroke {
            width,
            line_cap: if r.round_caps { LineCap::Round } else { LineCap::Butt },
            ..Default::default()
        };
        let track = r.track.rgba();
        if track.a > 0
            && let Some(path) = arc_path(cx, cy, radius, r.start_angle, r.sweep)
        {
            self.pixmap
                .stroke_path(&path, &solid(track), &stroke, Transform::identity(), None);
        }
        let Some(v) = v else { return };
        let span = r.max - r.min;
        let frac = if span.abs() < f32::EPSILON {
            0.0
        } else {
            ((v - r.min) / span).clamp(0.0, 1.0)
        };
        if frac <= 0.001 {
            return;
        }
        let Some(arc) = arc_path(cx, cy, radius, r.start_angle, r.sweep * frac) else {
            return;
        };
        let accent = Rgba8::rgb(0x2f, 0xd1, 0xff);
        let paint = if let Some(c) = threshold_color(&r.thresholds, Some(f64::from(v))) {
            solid(c.rgba())
        } else if r.gradient && r.colors.len() >= 2 {
            // Colours spread along the whole arc; the sweep gradient's 0° is 3 o'clock.
            // The gradient's own zero sits in the middle of the arc's gap, so the round
            // cap before the start keeps the first colour and the one after the end the
            // last. A full circle has no gap: its colours end a cap short of the start,
            // or the start's cap would take the last colour. tiny-skia ignores the angle
            // range when it starts at exactly 0°, so the start is never below a hair
            // above zero.
            let sweep = r.sweep.min(360.0);
            let cap = if r.round_caps { (width / 2.0 / radius.max(1.0)).to_degrees().min(45.0) } else { 0.0 };
            let gap = (360.0 - sweep).max(2.0 * cap);
            let lead = (gap / 2.0).max(0.01);
            let shader = SweepGradient::new(
                Point::from_xy(0.0, 0.0),
                lead,
                lead + (360.0 - gap).min(sweep).max(0.01),
                skia_stops(&r.colors),
                SpreadMode::Pad,
                Transform::from_rotate(r.start_angle - 90.0 - lead).post_translate(cx, cy),
            );
            with_shader(shader, color_at(&r.colors, frac, accent))
        } else {
            solid(color_at(&r.colors, frac, accent))
        };
        self.pixmap
            .stroke_path(&arc, &paint, &stroke, Transform::identity(), None);
    }

    fn draw_bar(&mut self, b: &Bar, v: Option<f32>) {
        let (x, y, w, h) = self.rect(b.rect);
        let radius = b.rounding.clamp(0.0, 1.0) * w.min(h) / 2.0;
        let track = b.track.rgba();
        if track.a > 0
            && let Some(p) = rounded_rect(x, y, w, h, radius)
        {
            self.pixmap
                .fill_path(&p, &solid(track), FillRule::Winding, Transform::identity(), None);
        }
        let Some(v) = v else { return };
        let span = b.max - b.min;
        let frac = if span.abs() < f32::EPSILON {
            0.0
        } else {
            ((v - b.min) / span).clamp(0.0, 1.0)
        };
        if frac <= 0.001 {
            return;
        }
        // The fill keeps the track's round end: at least a full cap long, so a small
        // value does not poke a square sliver out of it.
        let (fx, fy, fw, fh) = if b.vertical {
            let fh = (h * frac).max(2.0 * radius).min(h);
            (x, y + h - fh, w, fh)
        } else {
            (x, y, (w * frac).max(2.0 * radius).min(w), h)
        };
        let Some(p) = rounded_rect(fx, fy, fw, fh, radius) else {
            return;
        };
        let accent = Rgba8::rgb(0x2f, 0xd1, 0xff);
        let paint = if let Some(c) = threshold_color(&b.thresholds, Some(f64::from(v))) {
            solid(c.rgba())
        } else if b.gradient && b.colors.len() >= 2 {
            let (p0, p1) = if b.vertical {
                (Point::from_xy(x, y + h), Point::from_xy(x, y))
            } else {
                (Point::from_xy(x, y), Point::from_xy(x + w, y))
            };
            let shader = LinearGradient::new(p0, p1, skia_stops(&b.colors), SpreadMode::Pad, Transform::identity());
            with_shader(shader, color_at(&b.colors, frac, accent))
        } else {
            solid(color_at(&b.colors, frac, accent))
        };
        self.pixmap
            .fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
    }

    fn draw_value(&mut self, v: &ValueText, value: Option<f64>) {
        let theme_style = self.font.style();
        if let Some(f) = v.font {
            self.font.set_style(f);
        }
        let number = format!("{}{}{}", v.prefix, format_number(value, v.decimals), v.suffix);
        let mut size = self.unit(v.size);
        if let Some(mw) = v.max_width {
            let max = self.px(mw);
            let w = self.value_width(v, &number, size);
            if w > max && w > 0.0 {
                size *= max / w;
            }
        }
        let (x, yc) = (self.px(v.pos[0]), self.py(v.pos[1]));
        let cap = self.font.cap_height(size);
        let baseline = yc + cap / 2.0;
        let color = value_color(v, value);
        // A degree sign sits up by the top of the digits; other units on the baseline.
        let superscript = v.unit.starts_with('\u{b0}');
        let (unit_size, gap) = unit_size(&v.unit, size, v.unit_gap);
        let unit_baseline = if superscript {
            baseline - cap + self.font.cap_height(unit_size)
        } else {
            baseline
        };
        let num_w = self.font.measure(&number, size, true);
        let unit_w = if v.unit.is_empty() {
            0.0
        } else {
            gap + self.font.measure(&v.unit, unit_size, false)
        };
        let total = num_w + unit_w;
        let left = match v.align {
            Align::Left => x,
            Align::Center => x - total / 2.0,
            Align::Right => x - total,
        };
        // Its ink meets the edge it is aligned to: the number's first digit, or the
        // unit's (or number's) last letter.
        let ink = match v.align {
            Align::Left => -self.font.bearings(&number, size, true).0,
            Align::Center => 0.0,
            Align::Right if v.unit.is_empty() => self.font.bearings(&number, size, true).1,
            Align::Right => self.font.bearings(&v.unit, unit_size, false).1,
        };
        let label_size = size * 0.3;
        let label_cap = self.font.cap_height(label_size);
        let ly = match v.label_pos {
            LabelPos::Above => yc - cap / 2.0 - size * 0.16,
            LabelPos::Below => yc + cap / 2.0 + size * 0.16 + label_cap,
        };
        let lx = match v.align {
            Align::Left => left,
            Align::Center => left + total / 2.0,
            Align::Right => left + total,
        };
        if let Some(plate) = &v.plate {
            let label_w = if v.label.is_empty() { 0.0 } else { self.font.measure(&v.label, label_size, false) };
            let (x0, x1) = match v.align {
                Align::Left => (left, left + total.max(label_w)),
                Align::Center => (lx - total.max(label_w) / 2.0, lx + total.max(label_w) / 2.0),
                Align::Right => (lx - total.max(label_w), lx),
            };
            let (mut y0, mut y1) = (yc - cap / 2.0, yc + cap / 2.0);
            if !v.label.is_empty() {
                match v.label_pos {
                    LabelPos::Above => y0 = ly - label_cap,
                    LabelPos::Below => y1 = ly,
                }
            }
            self.draw_plate(plate, x0, y0, x1, y1);
        }
        let lc = if v.label.is_empty() {
            None
        } else {
            Some(v.label_color.map_or(Rgba8 { a: 160, ..v.color.rgba() }, Color::rgba))
        };
        let passes: Vec<(f32, f32, Rgba8, Option<Rgba8>)> = match &v.shadow {
            Some(sh) => {
                let c = sh.color.rgba();
                vec![(self.unit(sh.offset[0]), self.unit(sh.offset[1]), c, lc.map(|_| c)), (0.0, 0.0, color, lc)]
            }
            None => vec![(0.0, 0.0, color, lc)],
        };
        let pm = &mut self.pixmap;
        for (dx, dy, color, lc) in passes {
            let paint = solid(color);
            self.font
                .draw(pm, &number, left + ink + dx, baseline + dy, size, Align::Left, true, &paint);
            if !v.unit.is_empty() {
                self.font.draw(
                    pm,
                    &v.unit,
                    left + ink + num_w + gap + dx,
                    unit_baseline + dy,
                    unit_size,
                    Align::Left,
                    false,
                    &paint,
                );
            }
            if let Some(lc) = lc {
                let lx = lx + ink_shift(&self.font, &v.label, label_size, false, v.align);
                self.font
                    .draw(pm, &v.label, lx + dx, ly + dy, label_size, v.align, false, &solid(lc));
            }
        }
        self.font.set_style(theme_style);
    }

    /// A plate behind words reaching from `x0, y0` to `x1, y1` (pixels).
    fn draw_plate(&mut self, p: &Plate, x0: f32, y0: f32, x1: f32, y1: f32) {
        let pad = self.unit(p.padding.max(0.0));
        let (x, y, w, h) = (x0 - pad, y0 - pad, x1 - x0 + 2.0 * pad, y1 - y0 + 2.0 * pad);
        let r = self.unit(p.corner.max(0.0)).min(w.min(h) / 2.0);
        if let Some(path) = rounded_rect(x, y, w, h, r) {
            self.fill_and_stroke(&path, Some(p.color), p.border, p.border_width);
        }
    }

    /// How wide a value's number, unit and label are drawn at `size` pixels.
    fn value_width(&self, v: &ValueText, number: &str, size: f32) -> f32 {
        let mut w = self.font.measure(number, size, true);
        if !v.unit.is_empty() {
            let (unit_size, gap) = unit_size(&v.unit, size, v.unit_gap);
            w += gap + self.font.measure(&v.unit, unit_size, false);
        }
        w.max(self.font.measure(&v.label, size * 0.3, false))
    }

    /// `words`: it shows words from outside (a song's title), which may be of any length.
    fn draw_text(&mut self, t: &Text, s: &str, tabular: bool, words: bool) {
        let theme_style = self.font.style();
        if let Some(f) = t.font {
            self.font.set_style(f);
        }
        let mut size = self.unit(t.size);
        let mut lines: Vec<std::borrow::Cow<'_, str>> = vec![s.into()];
        let mut w = self.font.measure(s, size, tabular);
        if let Some(mw) = t.max_width {
            let max = self.px(mw);
            if w > max && w > 0.0 {
                if words {
                    (size, lines) = fit_text(&self.font, s, size, tabular, max);
                } else {
                    // A clock, a reading or the user's own words: all of it, however small.
                    size *= max / w;
                }
                w = lines.iter().map(|l| self.font.measure(l, size, tabular)).fold(0.0, f32::max);
            }
        }
        let cap = self.font.cap_height(size);
        let yc = self.py(t.pos[1]);
        // A second line goes where the one line was, the first above it: what is
        // below a title (its artist) stays clear.
        let above = (lines.len() - 1) as f32 * size * TEXT_LINE_PITCH;
        let x = self.px(t.pos[0]);
        if let Some(plate) = &t.plate {
            let x0 = match t.align {
                Align::Left => x,
                Align::Center => x - w / 2.0,
                Align::Right => x - w,
            };
            self.draw_plate(plate, x0, yc - above - cap / 2.0, x0 + w, yc + cap / 2.0);
        }
        for (i, line) in lines.iter().enumerate() {
            let baseline = yc + cap / 2.0 - (lines.len() - 1 - i) as f32 * size * TEXT_LINE_PITCH;
            let x = x + ink_shift(&self.font, line, size, tabular, t.align);
            if let Some(sh) = &t.shadow {
                let (dx, dy) = (self.unit(sh.offset[0]), self.unit(sh.offset[1]));
                self.font
                    .draw(&mut self.pixmap, line, x + dx, baseline + dy, size, t.align, tabular, &solid(sh.color.rgba()));
            }
            self.font.draw(&mut self.pixmap, line, x, baseline, size, t.align, tabular, &solid(t.color.rgba()));
        }
        self.font.set_style(theme_style);
    }

    fn draw_sparkline(&mut self, index: usize, s: &Sparkline, v: Option<f64>, t: Duration) {
        let h = self.history.entry(index).or_default();
        h.take(s, v, t);
        if h.samples.len() < 2 {
            return;
        }
        let pts: Vec<f32> = h.samples.iter().copied().collect();
        let Some((lo, hi)) = h.range.or_else(|| wanted_range(s, &h.samples)) else {
            return;
        };
        let (x, y, w, hgt) = self.rect(s.rect);
        let step = w / (s.samples.max(2) - 1) as f32;
        let n = pts.len();
        let lw = self.unit(s.line_width);
        let inner = (hgt - lw).max(1.0);
        let point = |i: usize| {
            let px = x + w - (n - 1 - i) as f32 * step;
            let f = ((pts[i] - lo) / (hi - lo)).clamp(0.0, 1.0);
            (px, y + lw / 2.0 + inner * (1.0 - f))
        };
        // Runs of readings between gaps: the pen lifts where there was none.
        let mut runs: Vec<(usize, usize)> = Vec::new();
        for i in (0..n).filter(|&i| pts[i].is_finite()) {
            match runs.last_mut() {
                Some(run) if run.1 + 1 == i => run.1 = i,
                _ => runs.push((i, i)),
            }
        }
        let mut line = PathBuilder::new();
        for &(a, b) in runs.iter().filter(|r| r.1 > r.0) {
            let (x0, y0) = point(a);
            line.move_to(x0, y0);
            for i in a + 1..=b {
                let (px, py) = point(i);
                line.line_to(px, py);
            }
        }
        let Some(line) = line.finish() else { return };
        if let Some(fill) = s.fill.map(Color::rgba) {
            let mut area = PathBuilder::new();
            for &(a, b) in runs.iter().filter(|r| r.1 > r.0) {
                area.move_to(point(a).0, y + hgt);
                for i in a..=b {
                    let (px, py) = point(i);
                    area.line_to(px, py);
                }
                area.line_to(point(b).0, y + hgt);
                area.close();
            }
            if let Some(area) = area.finish() {
                let shader = LinearGradient::new(
                    Point::from_xy(x, y),
                    Point::from_xy(x, y + hgt),
                    vec![
                        GradientStop::new(0.0, fill.to_skia()),
                        GradientStop::new(1.0, Rgba8 { a: 0, ..fill }.to_skia()),
                    ],
                    SpreadMode::Pad,
                    Transform::identity(),
                );
                let paint = with_shader(shader, fill);
                self.pixmap
                    .fill_path(&area, &paint, FillRule::Winding, Transform::identity(), None);
            }
        }
        let stroke = Stroke {
            width: lw,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        };
        let latest = pts.last().filter(|v| v.is_finite()).map(|&v| f64::from(v));
        let color = threshold_color(&s.thresholds, latest).unwrap_or(s.color).rgba();
        self.pixmap
            .stroke_path(&line, &solid(color), &stroke, Transform::identity(), None);
    }
}

/// How far apart the lines of a text broken in two are, of its size.
const TEXT_LINE_PITCH: f32 = 1.0;

/// How far `s` moves so its ink, not its cell, meets the edge it is aligned to
/// (pixels): a letter's own margin would leave left-aligned text further in than
/// the edge of what is above or below it.
fn ink_shift(font: &text::Font, s: &str, size: f32, tabular: bool, align: Align) -> f32 {
    match align {
        Align::Left => -font.bearings(s, size, tabular).0,
        Align::Center => 0.0,
        Align::Right => font.bearings(s, size, tabular).1,
    }
}

/// Words from outside too wide for `max` pixels at `size`: their size and lines.
/// They shrink to fit, but not below half their size: then they break into two
/// lines (between words, or between Chinese, Japanese or Korean letters), the size
/// at most three quarters of its own. What is too long for that fills the first
/// line and ends in "…" on the second.
fn fit_text<'a>(font: &text::Font, s: &'a str, size: f32, tabular: bool, max: f32) -> (f32, Vec<std::borrow::Cow<'a, str>>) {
    let w = font.measure(s, size, tabular);
    let fit = size * max / w;
    let half = size / 2.0;
    if fit >= half {
        return (fit, vec![s.into()]);
    }
    let places = line_breaks(font, s, size, tabular);
    let even = places.iter().min_by(|x, y| x.widest().total_cmp(&y.widest()));
    let Some(even) = even else {
        return (half, vec![text::ellipsized(font, s, half, tabular, max)]);
    };
    // (Measured at the full size, so twice the room at half of it.)
    let full = places.iter().rev().find(|p| p.first_w <= max * 2.0);
    let LineBreak { first: a, second: b, .. } = full.filter(|_| even.widest() > max * 2.0).unwrap_or(even);
    let size = (size * max / even.widest()).clamp(half, size * 0.75);
    (size, vec![text::ellipsized(font, a, size, tabular, max), text::ellipsized(font, b, size, tabular, max)])
}

/// A place where a text can break into two lines, and how wide they are.
struct LineBreak<'a> {
    first: &'a str,
    second: &'a str,
    first_w: f32,
    second_w: f32,
}

impl LineBreak<'_> {
    fn widest(&self) -> f32 {
        self.first_w.max(self.second_w)
    }
}

/// Every place where `s` can break: at a space, or between letters of scripts
/// written without spaces.
fn line_breaks<'a>(font: &text::Font, s: &'a str, size: f32, tabular: bool) -> Vec<LineBreak<'a>> {
    let wide = |c: char| matches!(c as u32, 0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x20000..=0x3FFFF);
    let letter = |c: char| font.measure(c.encode_utf8(&mut [0; 4]), size, tabular);
    // Each letter measured once: the width up to each place.
    let total: f32 = s.chars().map(letter).sum();
    let mut places = Vec::new();
    let mut upto = 0.0;
    let mut prev: Option<char> = None;
    for (i, c) in s.char_indices() {
        let w = letter(c);
        let place = if c.is_whitespace() {
            Some((s[..i].trim_end(), s[i..].trim_start(), total - upto - w))
        } else if prev.is_some_and(|p| !p.is_whitespace() && (wide(p) || wide(c))) {
            Some((&s[..i], &s[i..], total - upto))
        } else {
            None
        };
        if let Some((first, second, second_w)) = place.filter(|(a, b, _)| !a.is_empty() && !b.is_empty()) {
            places.push(LineBreak { first, second, first_w: upto, second_w });
        }
        upto += w;
        prev = Some(c);
    }
    places
}

#[cfg(test)]
mod tests;
