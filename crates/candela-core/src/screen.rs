//! Screen ambience: LEDs behind a monitor take their colour from the picture at the
//! screen edge in front of them, like an ambient-light TV.
//!
//! Capture lives in the `candela-screen` crate. It hands the engine a small,
//! downscaled picture of one monitor, a [`ScreenFrame`], through
//! [`Engine::set_screen_frame`](crate::Engine::set_screen_frame). The effect maps LED
//! ranges onto the monitor edges ([`EdgeMapEntry`]), precomputes every LED's sample
//! rectangle when the layout changes, and per new picture only averages those
//! rectangles, in constant time each, through a summed-area table built on the
//! capture thread.
//!
//! Flicker rules: a picture that goes all black (protected video captures as black)
//! or no picture at all (capture lost or stopped) never flashes the LEDs to black.
//! The last colours are held for `hold_ms`, then the layer fades out over `fade_ms`,
//! so whatever is below it (or black) shows through. While a game runs
//! ([`RenderContext::in_game`]) a black picture is the game's own (a loading
//! screen, a fade to black) and the LEDs follow it at once; only a lost capture
//! holds then.
//!
//! A layer follows one monitor ([`ScreenTarget`]): the one with its stable id
//! (`screen_id`) while that monitor is connected, else the one at its capture
//! index (`screen`). Capture indexes change when monitors are plugged in or out;
//! the id doesn't, so plugging in another monitor doesn't switch the picture.

use crate::color::{Color, srgb_to_linear};
use crate::effects::{Effect, EffectSpec, RenderContext};
use crate::layout::LedPoint;
use crate::param::Param;
use crate::scene::{LayerSpec, SceneSpec};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::sync::Arc;

/// A picture whose brightest cell stays below this level (linear light) counts as
/// black. Protected video and blank screens capture as exactly 0.
pub const BLACK_LEVEL: f32 = 0.0005;

/// A rectangle of grid cells: columns `x0..x1` and rows `y0..y1`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct CellRect {
    pub x0: u16,
    pub y0: u16,
    pub x1: u16,
    pub y1: u16,
}

impl CellRect {
    pub const fn new(x0: u16, y0: u16, x1: u16, y1: u16) -> Self {
        Self { x0, y0, x1, y1 }
    }

    pub fn width(&self) -> u16 {
        self.x1.saturating_sub(self.x0)
    }

    pub fn height(&self) -> u16 {
        self.y1.saturating_sub(self.y0)
    }

    pub fn is_empty(&self) -> bool {
        self.width() == 0 || self.height() == 0
    }
}

/// Which monitor a screen-ambience layer follows.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ScreenTarget {
    /// Capture index (as listed by `GET /api/screens`): used when `id` is `None`
    /// or no connected monitor has that id.
    pub index: u32,
    /// The monitor's stable id (`id` in `GET /api/screens`).
    pub id: Option<String>,
}

impl ScreenTarget {
    /// The capture index this target means while the monitors with `ids` (in
    /// capture index order) are connected: the one with its id, else its index.
    pub fn resolve(&self, ids: &[String]) -> u32 {
        self.id
            .as_deref()
            .and_then(|id| ids.iter().position(|m| m == id))
            .and_then(|i| u32::try_from(i).ok())
            .unwrap_or(self.index)
    }
}

impl From<u32> for ScreenTarget {
    fn from(index: u32) -> Self {
        Self { index, id: None }
    }
}

/// A small screen picture (for example 64 x 36 cells) in linear light, SDR white
/// = 1.0, with HDR already tone mapped. Built on the capture thread; effects only
/// read it.
#[derive(Clone)]
pub struct ScreenFrame {
    screen: u32,
    /// The ids of the monitors connected when it was captured, in capture index
    /// order, so layers can tell whether it shows their monitor.
    monitors: Option<Arc<[String]>>,
    seq: u64,
    width: u16,
    height: u16,
    pixels: Vec<[f32; 3]>,
    content: CellRect,
    peak: f32,
    /// Summed-area table: entry `(y, x)` of the `(width + 1) x (height + 1)` grid
    /// holds the sum of all cells above and left of grid corner `(x, y)`.
    integral: Vec<[f64; 3]>,
}

impl fmt::Debug for ScreenFrame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ScreenFrame")
            .field("screen", &self.screen)
            .field("monitors", &self.monitors)
            .field("seq", &self.seq)
            .field("size", &(self.width, self.height))
            .field("content", &self.content)
            .field("peak", &self.peak)
            .finish()
    }
}

impl ScreenFrame {
    /// A picture of monitor `screen`. `seq` must change with every new picture.
    /// `pixels` are `width * height` row-major linear RGB values; they are clamped
    /// to 0..=1, and a short vector is padded with black.
    pub fn new(screen: u32, seq: u64, width: u16, height: u16, mut pixels: Vec<[f32; 3]>) -> Self {
        let (width, height) = (width.max(1), height.max(1));
        let (w, h) = (width as usize, height as usize);
        pixels.resize(w * h, [0.0; 3]);
        let mut peak = 0.0f32;
        for p in &mut pixels {
            for c in p.iter_mut() {
                *c = if c.is_finite() {
                    c.clamp(0.0, 1.0)
                } else {
                    0.0
                };
                peak = peak.max(*c);
            }
        }
        let stride = w + 1;
        let mut integral = vec![[0.0f64; 3]; stride * (h + 1)];
        for y in 0..h {
            let mut row = [0.0f64; 3];
            for x in 0..w {
                let p = pixels[y * w + x];
                let above = integral[y * stride + x + 1];
                for c in 0..3 {
                    row[c] += f64::from(p[c]);
                }
                integral[(y + 1) * stride + x + 1] =
                    [above[0] + row[0], above[1] + row[1], above[2] + row[2]];
            }
        }
        Self {
            screen,
            monitors: None,
            seq,
            width,
            height,
            pixels,
            content: CellRect::new(0, 0, width, height),
            peak,
            integral,
        }
    }

    /// Sets the picture area without letterbox or pillarbox bars. An empty
    /// rectangle means the whole grid.
    pub fn with_content(mut self, content: CellRect) -> Self {
        let c = CellRect::new(
            content.x0.min(self.width),
            content.y0.min(self.height),
            content.x1.min(self.width),
            content.y1.min(self.height),
        );
        self.content = if c.is_empty() { self.full() } else { c };
        self
    }

    /// Records which monitors were connected (their ids in capture index order)
    /// when the picture was taken.
    pub fn with_monitors(mut self, ids: Arc<[String]>) -> Self {
        self.monitors = Some(ids);
        self
    }

    /// The capture index of the monitor shown.
    pub fn screen(&self) -> u32 {
        self.screen
    }

    /// The ids of the monitors connected when the picture was taken, if known.
    pub fn monitors(&self) -> Option<&[String]> {
        self.monitors.as_deref()
    }

    /// The stable id of the monitor shown, if known.
    pub fn monitor_id(&self) -> Option<&str> {
        self.monitors()?
            .get(self.screen as usize)
            .map(String::as_str)
    }

    /// Whether this is a picture of the monitor `target` follows. Without the
    /// monitor list, only the index can tell.
    pub fn shows(&self, target: &ScreenTarget) -> bool {
        match self.monitors() {
            Some(ids) => target.resolve(ids) == self.screen,
            None => target.index == self.screen,
        }
    }

    pub fn seq(&self) -> u64 {
        self.seq
    }

    pub fn width(&self) -> u16 {
        self.width
    }

    pub fn height(&self) -> u16 {
        self.height
    }

    /// Row-major linear RGB cells.
    pub fn pixels(&self) -> &[[f32; 3]] {
        &self.pixels
    }

    pub fn pixel(&self, x: u16, y: u16) -> [f32; 3] {
        let (x, y) = (
            x.min(self.width - 1) as usize,
            y.min(self.height - 1) as usize,
        );
        self.pixels[y * self.width as usize + x]
    }

    /// The picture area without black bars (the whole grid when there are none).
    pub fn content(&self) -> CellRect {
        self.content
    }

    /// The whole grid.
    pub fn full(&self) -> CellRect {
        CellRect::new(0, 0, self.width, self.height)
    }

    /// The brightest channel value of any cell.
    pub fn peak(&self) -> f32 {
        self.peak
    }

    /// The whole picture is black: protected video, a blank screen, a mode switch.
    pub fn is_black(&self) -> bool {
        self.peak < BLACK_LEVEL
    }

    /// Average colour of the rectangle `x0..x1` x `y0..y1` in cell units. Bounds may
    /// be fractional: partly covered cells count by their covered area.
    pub fn mean(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> [f32; 3] {
        self.lookup(&RectLookup::new(x0, y0, x1, y1, self.width, self.height))
    }

    /// Integral of the picture from the origin to corner `(x, y)`, bilinear between
    /// grid corners (exact for a picture that is constant within each cell).
    #[inline]
    fn integral_at(&self, (xi, xf): (u32, f32), (yi, yf): (u32, f32)) -> [f64; 3] {
        let stride = self.width as usize + 1;
        let i = yi as usize * stride + xi as usize;
        let s = &self.integral;
        let (a, b, c, d) = (s[i], s[i + 1], s[i + stride], s[i + stride + 1]);
        let (xf, yf) = (f64::from(xf), f64::from(yf));
        let (w00, w01) = ((1.0 - xf) * (1.0 - yf), xf * (1.0 - yf));
        let (w10, w11) = ((1.0 - xf) * yf, xf * yf);
        [0, 1, 2].map(|k| a[k] * w00 + b[k] * w01 + c[k] * w10 + d[k] * w11)
    }

    #[inline]
    fn lookup(&self, l: &RectLookup) -> [f32; 3] {
        if l.inv_area <= 0.0 {
            return self.pixel(l.x[0].0 as u16, l.y[0].0 as u16);
        }
        let p11 = self.integral_at(l.x[1], l.y[1]);
        let p01 = self.integral_at(l.x[0], l.y[1]);
        let p10 = self.integral_at(l.x[1], l.y[0]);
        let p00 = self.integral_at(l.x[0], l.y[0]);
        let k = f64::from(l.inv_area);
        [0, 1, 2].map(|c| ((p11[c] - p01[c] - p10[c] + p00[c]) * k).max(0.0) as f32)
    }
}

/// A rectangle resolved against one grid size: integer cell plus fraction for each
/// bound, so a lookup is four bilinear reads of the summed-area table.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct RectLookup {
    x: [(u32, f32); 2],
    y: [(u32, f32); 2],
    inv_area: f32,
}

impl RectLookup {
    fn new(x0: f32, y0: f32, x1: f32, y1: f32, w: u16, h: u16) -> Self {
        let (wf, hf) = (f32::from(w), f32::from(h));
        let fix = |v: f32, max: f32| {
            if v.is_finite() {
                v.clamp(0.0, max)
            } else {
                0.0
            }
        };
        let (x0, y0) = (fix(x0, wf), fix(y0, hf));
        let (x1, y1) = (fix(x1, wf).max(x0), fix(y1, hf).max(y0));
        let split = |v: f32, n: u16| {
            let i = (v.floor() as u32).min(u32::from(n) - 1);
            (i, v - i as f32)
        };
        let area = (x1 - x0) * (y1 - y0);
        Self {
            x: [split(x0, w), split(x1, w)],
            y: [split(y0, h), split(y1, h)],
            inv_area: if area > 1e-6 { 1.0 / area } else { 0.0 },
        }
    }
}

/// A monitor edge, as seen from in front of the monitor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Edge {
    Top,
    Right,
    Bottom,
    Left,
}

fn d_end() -> f32 {
    1.0
}

/// One entry of the `edge_map` parameter: a range of LEDs along one monitor edge.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EdgeMapEntry {
    /// Device id.
    pub device: String,
    /// Zone index within the device.
    #[serde(default)]
    pub zone: u32,
    /// First LED of the range within the zone.
    #[serde(default)]
    pub first: u32,
    /// Number of LEDs; `None` (JSON `null`) means to the end of the zone.
    #[serde(default)]
    pub count: Option<u32>,
    pub edge: Edge,
    /// Where the first LED of the range sits along the edge, 0..=1: left to right
    /// for `top` and `bottom`, top to bottom for `left` and `right`.
    #[serde(default)]
    pub start: f32,
    /// Where the last LED sits. `start > end` means the strip runs the other way.
    #[serde(default = "d_end")]
    pub end: f32,
}

/// What the effect does with LEDs that no `map` entry covers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unmapped {
    /// Sample the screen at the LED's canvas position.
    #[default]
    Canvas,
    /// Leave the LED transparent, so the layers below show through.
    Off,
}

fn d_depth() -> f32 {
    0.12
}
fn d_smoothing_ms() -> f32 {
    150.0
}
fn d_saturation() -> f32 {
    1.0
}
fn d_true() -> bool {
    true
}
fn d_hold_ms() -> f32 {
    500.0
}
fn d_fade_ms() -> f32 {
    1000.0
}

/// Settings of the `screen_ambience` effect.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScreenAmbienceSpec {
    /// Monitor index, as listed by `GET /api/screens`. Used while no connected
    /// monitor has `screen_id`.
    #[serde(default)]
    pub screen: u32,
    /// The monitor's stable id from `GET /api/screens`: the layer follows that
    /// monitor wherever it is in the list. `None` follows `screen`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen_id: Option<String>,
    /// LED ranges along the monitor edges.
    #[serde(default)]
    pub map: Vec<EdgeMapEntry>,
    /// What LEDs that no `map` entry covers do.
    #[serde(default)]
    pub unmapped: Unmapped,
    /// How far into the picture each edge LED looks, as a fraction of the picture
    /// (also the size of the patch `canvas` LEDs sample).
    #[serde(default = "d_depth")]
    pub depth: f32,
    /// Time constant of the temporal smoothing in milliseconds (0 = none). Frame-rate
    /// independent.
    #[serde(default = "d_smoothing_ms")]
    pub smoothing_ms: f32,
    /// 0 = grey, 1 = as on screen, 2 = twice as saturated.
    #[serde(default = "d_saturation")]
    pub saturation: f32,
    /// Ignore letterbox and pillarbox bars.
    #[serde(default = "d_true")]
    pub letterbox: bool,
    /// When the picture goes black (outside games) or capture stops, keep the last
    /// colours this long...
    #[serde(default = "d_hold_ms")]
    pub hold_ms: f32,
    /// ...then fade out over this long.
    #[serde(default = "d_fade_ms")]
    pub fade_ms: f32,
}

impl Default for ScreenAmbienceSpec {
    fn default() -> Self {
        Self {
            screen: 0,
            screen_id: None,
            map: Vec::new(),
            unmapped: Unmapped::Canvas,
            depth: d_depth(),
            smoothing_ms: d_smoothing_ms(),
            saturation: d_saturation(),
            letterbox: true,
            hold_ms: d_hold_ms(),
            fade_ms: d_fade_ms(),
        }
    }
}

impl ScreenAmbienceSpec {
    /// The monitor this layer follows.
    pub fn target(&self) -> ScreenTarget {
        ScreenTarget {
            index: self.screen,
            id: self.screen_id.clone().filter(|id| !id.is_empty()),
        }
    }
}

impl SceneSpec {
    /// The monitor this scene needs captured: the one the first enabled
    /// screen-ambience layer follows (a constant opacity of 0 counts as unused),
    /// linked layers first, then the device scenes (a monitor backlight with effects
    /// of its own). `None` means no capture is needed.
    pub fn screen_request(&self) -> Option<ScreenTarget> {
        self.screen_request_for(|_| true)
    }

    /// Like [`SceneSpec::screen_request`], counting only the device scenes of
    /// devices for which `present` is true: the scene of a device that isn't
    /// connected draws nothing, so it needn't keep capture running.
    pub fn screen_request_for(&self, present: impl Fn(&str) -> bool) -> Option<ScreenTarget> {
        let device_layers = self
            .devices
            .iter()
            .filter(|(id, _)| present(id))
            .flat_map(|(_, d)| d.all_layers());
        let group_layers = self.groups.values().flat_map(|g| g.all_layers());
        self.layers
            .iter()
            .chain(device_layers)
            .chain(group_layers)
            .find_map(layer_screen)
    }
}

/// The monitor a layer follows, if it is an enabled, visible screen-ambience layer.
fn layer_screen(l: &LayerSpec) -> Option<ScreenTarget> {
    if !l.enabled || matches!(l.opacity, Param::Const(o) if o <= 0.0) {
        return None;
    }
    match &l.effect {
        EffectSpec::ScreenAmbience(s) => Some(s.target()),
        _ => None,
    }
}

/// Where one LED samples, in 0..=1 coordinates of the picture area.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Region {
    u0: f32,
    v0: f32,
    u1: f32,
    v1: f32,
}

impl Region {
    /// The cell rectangle for a grid of `w` x `h` cells whose picture area is
    /// `content`; at least one cell in each direction.
    fn resolve(&self, content: CellRect, w: u16, h: u16) -> RectLookup {
        let (cx, cy) = (f32::from(content.x0), f32::from(content.y0));
        let (cw, ch) = (f32::from(content.width()), f32::from(content.height()));
        let (x0, x1) = at_least_one_cell(cx + self.u0 * cw, cx + self.u1 * cw, cx, cx + cw);
        let (y0, y1) = at_least_one_cell(cy + self.v0 * ch, cy + self.v1 * ch, cy, cy + ch);
        RectLookup::new(x0, y0, x1, y1, w, h)
    }
}

/// Widens `a..b` to at least one cell around its centre, inside `lo..hi` if it fits.
fn at_least_one_cell(a: f32, b: f32, lo: f32, hi: f32) -> (f32, f32) {
    if b - a >= 1.0 {
        return (a, b);
    }
    let c = (a + b) / 2.0;
    let (mut a, mut b) = (c - 0.5, c + 0.5);
    if a < lo {
        b += lo - a;
        a = lo;
    }
    if b > hi {
        a -= b - hi;
        b = hi;
    }
    (a.max(lo), b)
}

fn unit(v: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        fallback
    }
}

fn edge_region(e: &EdgeMapEntry, k: u32, count: u32, depth: f32) -> Region {
    let (start, end) = (unit(e.start, 0.0), unit(e.end, 1.0));
    // LED `k` sits at `pos` and covers its share of the range around it.
    let (pos, half) = if count <= 1 {
        ((start + end) / 2.0, (end - start).abs() / 2.0)
    } else {
        let step = (end - start) / (count - 1) as f32;
        (start + step * k as f32, step.abs() / 2.0)
    };
    let (a0, a1) = ((pos - half).max(0.0), (pos + half).min(1.0));
    match e.edge {
        Edge::Top => Region {
            u0: a0,
            v0: 0.0,
            u1: a1,
            v1: depth,
        },
        Edge::Bottom => Region {
            u0: a0,
            v0: 1.0 - depth,
            u1: a1,
            v1: 1.0,
        },
        Edge::Left => Region {
            u0: 0.0,
            v0: a0,
            u1: depth,
            v1: a1,
        },
        Edge::Right => Region {
            u0: 1.0 - depth,
            v0: a0,
            u1: 1.0,
            v1: a1,
        },
    }
}

fn canvas_region(led: &LedPoint, depth: f32) -> Region {
    let half = depth / 2.0;
    let x = led.x.clamp(half, 1.0 - half);
    let y = led.y.clamp(half, 1.0 - half);
    Region {
        u0: x - half,
        v0: y - half,
        u1: x + half,
        v1: y + half,
    }
}

/// Every LED's sample region (`None` = transparent).
fn led_regions(
    spec: &ScreenAmbienceSpec,
    depth: f32,
    leds: &[LedPoint],
    device_ids: &[String],
) -> Vec<Option<Region>> {
    // Resolve device ids once; entries for devices that aren't present never match.
    let entries: Vec<(u16, &EdgeMapEntry)> = spec
        .map
        .iter()
        .filter_map(|e| {
            let d = device_ids.iter().position(|id| *id == e.device)?;
            Some((u16::try_from(d).ok()?, e))
        })
        .collect();
    leds.iter()
        .map(|led| {
            let mapped = entries.iter().find_map(|&(device, e)| {
                if led.device != device || u32::from(led.zone) != e.zone {
                    return None;
                }
                let count = e
                    .count
                    .unwrap_or_else(|| u32::from(led.zone_len).saturating_sub(e.first));
                let k = u32::from(led.index).checked_sub(e.first)?;
                (k < count).then(|| edge_region(e, k, count, depth))
            });
            mapped.or_else(|| match spec.unmapped {
                Unmapped::Canvas => Some(canvas_region(led, depth)),
                Unmapped::Off => None,
            })
        })
        .collect()
}

/// Scales chroma around the luminance in linear light; keeps the result in gamut.
fn saturate(c: [f32; 3], s: f32) -> [f32; 3] {
    if (s - 1.0).abs() < 1e-4 {
        return c;
    }
    let l = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let o = c.map(|v| (l + (v - l) * s).max(0.0));
    let m = o[0].max(o[1]).max(o[2]);
    if m > 1.0 { o.map(|v| v / m) } else { o }
}

fn finite_or(v: f32, fallback: f32) -> f32 {
    if v.is_finite() { v } else { fallback }
}

/// The running `screen_ambience` effect.
pub(crate) struct ScreenAmbience {
    spec: ScreenAmbienceSpec,
    /// The monitor it follows.
    monitor: ScreenTarget,
    depth: f32,
    /// Smoothing time constant, hold and fade, in seconds.
    tau: f32,
    hold: f32,
    fade: f32,
    saturation: f32,
    /// `(layout_gen, LED count)` the regions were computed for.
    layout: Option<(u64, usize)>,
    regions: Vec<Option<Region>>,
    /// Grid size and picture area the lookups were resolved for.
    geometry: Option<(u16, u16, CellRect)>,
    lookups: Vec<RectLookup>,
    /// Sequence number of the last sampled picture.
    seq: Option<u64>,
    target: Vec<[f32; 3]>,
    current: Vec<[f32; 3]>,
    /// `target` holds colours from a real picture.
    have_picture: bool,
    /// Smoothed layer alpha: 1 while there is a picture, fading out without one.
    presence: f32,
    /// Seconds without a usable picture.
    dark_for: f32,
}

impl ScreenAmbience {
    pub(crate) fn new(spec: ScreenAmbienceSpec) -> Self {
        Self {
            depth: finite_or(spec.depth, d_depth()).clamp(0.01, 1.0),
            tau: finite_or(spec.smoothing_ms, d_smoothing_ms()).max(0.0) / 1000.0,
            hold: finite_or(spec.hold_ms, d_hold_ms()).max(0.0) / 1000.0,
            fade: finite_or(spec.fade_ms, d_fade_ms()).max(0.0) / 1000.0,
            saturation: finite_or(spec.saturation, 1.0).clamp(0.0, 4.0),
            monitor: spec.target(),
            spec,
            layout: None,
            regions: Vec::new(),
            geometry: None,
            lookups: Vec::new(),
            seq: None,
            target: Vec::new(),
            current: Vec::new(),
            have_picture: false,
            presence: 0.0,
            dark_for: 0.0,
        }
    }

    /// Recomputes the per-LED regions when the layout changed.
    fn ensure_layout(&mut self, ctx: &RenderContext<'_>) {
        let key = (ctx.layout_gen, ctx.leds.len());
        if self.layout == Some(key) {
            return;
        }
        self.layout = Some(key);
        self.regions = led_regions(&self.spec, self.depth, ctx.leds, ctx.device_ids);
        let n = ctx.leds.len();
        self.lookups = vec![RectLookup::default(); n];
        self.target = vec![[0.0; 3]; n];
        self.current = vec![[0.0; 3]; n];
        self.geometry = None;
        self.seq = None;
        // Colours of the old layout can't be carried over; without a picture the
        // layer fades out (smoothly, from its current alpha).
        self.have_picture = false;
    }

    /// Samples a new picture into `target`.
    fn take_picture(&mut self, frame: &ScreenFrame) {
        let content = if self.spec.letterbox {
            frame.content()
        } else {
            frame.full()
        };
        let geometry = (frame.width(), frame.height(), content);
        if self.geometry != Some(geometry) {
            for (lookup, region) in self.lookups.iter_mut().zip(&self.regions) {
                if let Some(r) = region {
                    *lookup = r.resolve(content, frame.width(), frame.height());
                }
            }
            self.geometry = Some(geometry);
        }
        let s = self.saturation;
        for ((t, lookup), region) in self.target.iter_mut().zip(&self.lookups).zip(&self.regions) {
            if region.is_some() {
                *t = saturate(frame.lookup(lookup), s);
            }
        }
        if !self.have_picture || self.presence < 0.02 {
            // Nothing (visible) to blend from: start at the new colours.
            self.current.copy_from_slice(&self.target);
        }
        self.have_picture = true;
        self.seq = Some(frame.seq());
    }

    /// Alpha while there is no picture: hold, then a perceptually even fade.
    fn fade_level(&self) -> f32 {
        if self.dark_for <= self.hold {
            1.0
        } else if self.fade <= 0.0 {
            0.0
        } else {
            let t = ((self.dark_for - self.hold) / self.fade).clamp(0.0, 1.0);
            srgb_to_linear(1.0 - t)
        }
    }
}

impl Effect for ScreenAmbience {
    fn render(&mut self, ctx: &RenderContext<'_>, out: &mut [Color]) {
        // A new instance (the scene was just edited, for example by a slider) that
        // finds a picture showing carries on at full strength instead of fading in.
        let fresh = self.layout.is_none();
        self.ensure_layout(ctx);
        let dt = ctx.dt.max(0.0);
        // Black counts as no picture, except in a game, where it is real content.
        let picture = ctx
            .screen
            .filter(|f| f.shows(&self.monitor) && (ctx.in_game || !f.is_black()));
        let goal = match picture {
            Some(frame) => {
                if self.seq != Some(frame.seq()) {
                    self.take_picture(frame);
                }
                if fresh {
                    self.presence = 1.0;
                }
                self.dark_for = 0.0;
                1.0
            }
            None => {
                self.dark_for = (self.dark_for + dt).min(self.hold + self.fade + 1.0);
                if self.have_picture {
                    self.fade_level()
                } else {
                    0.0
                }
            }
        };
        let k = if self.tau > 0.0 {
            1.0 - (-dt / self.tau).exp()
        } else {
            1.0
        };
        self.presence += (goal - self.presence) * k;
        let alpha = self.presence.clamp(0.0, 1.0);
        let lanes = self
            .regions
            .iter()
            .zip(self.current.iter_mut())
            .zip(&self.target);
        for (o, ((region, cur), tgt)) in out.iter_mut().zip(lanes) {
            *o = if region.is_some() {
                for c in 0..3 {
                    cur[c] += (tgt[c] - cur[c]) * k;
                }
                Color::rgba(cur[0], cur[1], cur[2], alpha)
            } else {
                Color::TRANSPARENT
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::Rgb;
    use crate::device::{OutputMode, ZoneInfo, ZoneLayout};
    use crate::engine::{Calibration, Engine, EngineDevice};
    use crate::layout::Placement;
    use crate::scene::LayerSpec;
    use crate::signals::SignalBus;

    const RED: [f32; 3] = [1.0, 0.0, 0.0];
    const GREEN: [f32; 3] = [0.0, 1.0, 0.0];
    const BLUE: [f32; 3] = [0.0, 0.0, 1.0];
    const YELLOW: [f32; 3] = [1.0, 1.0, 0.0];

    /// A 64 x 36 picture from a function of the cell centre in 0..1 coordinates.
    fn picture(seq: u64, f: impl Fn(f32, f32) -> [f32; 3]) -> ScreenFrame {
        sized(seq, 64, 36, f)
    }

    fn sized(seq: u64, w: u16, h: u16, f: impl Fn(f32, f32) -> [f32; 3]) -> ScreenFrame {
        let mut px = Vec::new();
        for y in 0..h {
            for x in 0..w {
                px.push(f(
                    (f32::from(x) + 0.5) / f32::from(w),
                    (f32::from(y) + 0.5) / f32::from(h),
                ));
            }
        }
        ScreenFrame::new(0, seq, w, h, px)
    }

    /// Top red, right green, bottom blue, left yellow (split along the diagonals).
    fn edges(u: f32, v: f32) -> [f32; 3] {
        let d = [v, 1.0 - u, 1.0 - v, u];
        let i = (0..4).min_by(|&a, &b| d[a].total_cmp(&d[b])).unwrap();
        [RED, GREEN, BLUE, YELLOW][i]
    }

    fn strip(device: u16, zone: u16, n: usize) -> Vec<LedPoint> {
        (0..n)
            .map(|i| LedPoint {
                x: (i as f32 + 0.5) / n as f32,
                y: 0.5,
                device,
                zone,
                index: i as u16,
                zone_len: n as u16,
            })
            .collect()
    }

    fn entry(first: u32, count: Option<u32>, edge: Edge, start: f32, end: f32) -> EdgeMapEntry {
        EdgeMapEntry {
            device: "strip".into(),
            zone: 0,
            first,
            count,
            edge,
            start,
            end,
        }
    }

    fn spec(map: Vec<EdgeMapEntry>) -> ScreenAmbienceSpec {
        ScreenAmbienceSpec {
            map,
            unmapped: Unmapped::Off,
            smoothing_ms: 0.0,
            ..Default::default()
        }
    }

    /// One effect instance with its LEDs, rendered with explicit frames and times.
    struct Rig {
        effect: ScreenAmbience,
        leds: Vec<LedPoint>,
        ids: Vec<String>,
        bus: SignalBus,
        out: Vec<Color>,
        layout_gen: u64,
        in_game: bool,
    }

    impl Rig {
        fn new(spec: ScreenAmbienceSpec, leds: Vec<LedPoint>) -> Self {
            let n = leds.len();
            Self {
                effect: ScreenAmbience::new(spec),
                leds,
                ids: vec!["other".into(), "strip".into()],
                bus: SignalBus::new(),
                out: vec![Color::TRANSPARENT; n],
                layout_gen: 1,
                in_game: false,
            }
        }

        fn step(&mut self, frame: Option<&ScreenFrame>, dt: f32) -> &[Color] {
            let ctx = RenderContext {
                time: 0.0,
                dt,
                signals: &self.bus,
                leds: &self.leds,
                device_ids: &self.ids,
                layout_gen: self.layout_gen,
                screen: frame,
                in_game: self.in_game,
                mask: None,
                shown: None,
                hold_clock: false,
                aspect: 1.0,
            };
            self.effect.render(&ctx, &mut self.out);
            &self.out
        }

        /// Renders `seconds` at `fps` with the same frame; returns the last output.
        fn run(&mut self, frame: Option<&ScreenFrame>, seconds: f32, fps: f32) -> Vec<Color> {
            let steps = (seconds * fps).round() as usize;
            for _ in 0..steps {
                self.step(frame, 1.0 / fps);
            }
            self.out.clone()
        }
    }

    fn rgb(c: Color) -> [f32; 3] {
        [c.r, c.g, c.b]
    }

    fn close(a: [f32; 3], b: [f32; 3], tol: f32) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() <= tol)
    }

    #[test]
    fn mean_matches_a_direct_area_average() {
        let f = sized(1, 7, 5, |u, v| [u, v * v, (u * 13.0 + v * 7.0).sin().abs()]);
        // Brute force: split every cell into 20 x 20 sub-samples.
        let brute = |x0: f32, y0: f32, x1: f32, y1: f32| {
            let (mut sum, mut n) = ([0.0f64; 3], 0.0f64);
            for sy in 0..(5 * 20) {
                for sx in 0..(7 * 20) {
                    let (x, y) = ((sx as f32 + 0.5) / 20.0, (sy as f32 + 0.5) / 20.0);
                    if x >= x0 && x < x1 && y >= y0 && y < y1 {
                        let p = f.pixel(x as u16, y as u16);
                        for c in 0..3 {
                            sum[c] += f64::from(p[c]);
                        }
                        n += 1.0;
                    }
                }
            }
            sum.map(|s| (s / n) as f32)
        };
        for (x0, y0, x1, y1) in [
            (0.0, 0.0, 7.0, 5.0),
            (1.0, 1.0, 3.0, 2.0),
            (0.25, 0.5, 2.75, 4.5),
            (6.5, 0.0, 7.0, 0.5),
        ] {
            let got = f.mean(x0, y0, x1, y1);
            let want = brute(x0, y0, x1, y1);
            assert!(
                close(got, want, 2e-3),
                "{x0},{y0}..{x1},{y1}: {got:?} vs {want:?}"
            );
        }
        assert_eq!(f.mean(2.0, 3.0, 3.0, 4.0), f.pixel(2, 3));
    }

    #[test]
    fn frame_detects_black_and_clamps() {
        let black = picture(1, |_, _| [0.0, 0.0, 0.0]);
        assert!(black.is_black());
        let dim = picture(2, |u, _| if u > 0.9 { [0.01, 0.0, 0.0] } else { [0.0; 3] });
        assert!(!dim.is_black());
        let wild = ScreenFrame::new(0, 3, 2, 1, vec![[f32::NAN, 2.0, -1.0]]);
        assert_eq!(wild.pixel(0, 0), [0.0, 1.0, 0.0]);
        assert_eq!(wild.pixel(1, 0), [0.0; 3], "missing pixels are black");
        let c = picture(4, edges).with_content(CellRect::new(0, 4, 64, 32));
        assert_eq!(c.content(), CellRect::new(0, 4, 64, 32));
        assert_eq!(
            c.clone().with_content(CellRect::default()).content(),
            c.full()
        );
    }

    #[test]
    fn top_edge_left_to_right() {
        let mut rig = Rig::new(
            spec(vec![entry(0, Some(8), Edge::Top, 0.0, 1.0)]),
            strip(1, 0, 8),
        );
        let f = picture(1, |u, _| [u, 0.0, 1.0 - u]);
        let out = rig.step(Some(&f), 0.016).to_vec();
        for w in out.windows(2) {
            assert!(
                w[1].r > w[0].r && w[1].b < w[0].b,
                "red grows to the right: {out:?}"
            );
        }
        assert!(out[0].r < 0.15 && out[7].r > 0.85);
        assert!(
            out.iter().all(|c| c.a > 0.99),
            "a picture shows at once without smoothing"
        );
    }

    #[test]
    fn reversed_range_runs_the_other_way() {
        let mut fwd = Rig::new(
            spec(vec![entry(0, None, Edge::Left, 0.0, 1.0)]),
            strip(1, 0, 6),
        );
        let mut rev = Rig::new(
            spec(vec![entry(0, None, Edge::Left, 1.0, 0.0)]),
            strip(1, 0, 6),
        );
        let f = picture(1, |_, v| [v, 0.0, 0.0]);
        let a = fwd.step(Some(&f), 0.016).to_vec();
        let b = rev.step(Some(&f), 0.016).to_vec();
        assert!(a[0].r < a[5].r, "LED 0 at the top: {a:?}");
        for i in 0..6 {
            assert!((a[i].r - b[5 - i].r).abs() < 1e-4, "mirror image");
        }
    }

    #[test]
    fn partial_ranges_and_unmapped_leds() {
        let map = vec![entry(2, Some(4), Edge::Bottom, 0.0, 1.0)];
        let f = picture(1, edges);
        let mut off = Rig::new(spec(map.clone()), strip(1, 0, 10));
        let out = off.step(Some(&f), 0.016).to_vec();
        for (i, c) in out.iter().enumerate() {
            if (2..6).contains(&i) {
                assert!(
                    c.b > 0.6 && c.a > 0.99,
                    "LED {i} samples the bottom edge: {c:?}"
                );
            } else {
                assert_eq!(*c, Color::TRANSPARENT, "LED {i} is unmapped");
            }
        }
        // `canvas`: unmapped LEDs sample at their canvas position (x across, y = 0.5).
        let mut canvas = Rig::new(
            ScreenAmbienceSpec {
                unmapped: Unmapped::Canvas,
                ..spec(map)
            },
            strip(1, 0, 10),
        );
        let out = canvas.step(Some(&f), 0.016).to_vec();
        assert!(
            close(rgb(out[0]), YELLOW, 0.05),
            "left of the canvas: {:?}",
            out[0]
        );
        assert!(
            close(rgb(out[9]), GREEN, 0.05),
            "right of the canvas: {:?}",
            out[9]
        );
        assert!(out[3].b > 0.6, "still mapped to the bottom edge");
    }

    #[test]
    fn chained_strips_on_one_zone() {
        // One zone of 30 LEDs runs up the left edge, across the top and down the right.
        let map = vec![
            entry(0, Some(10), Edge::Left, 1.0, 0.0),
            entry(10, Some(10), Edge::Top, 0.0, 1.0),
            entry(20, None, Edge::Right, 0.0, 1.0),
        ];
        let mut rig = Rig::new(spec(map.clone()), strip(1, 0, 30));
        let out = rig.step(Some(&picture(1, edges)), 0.016).to_vec();
        for (i, want) in [
            (4, YELLOW),
            (5, YELLOW),
            (14, RED),
            (15, RED),
            (24, GREEN),
            (25, GREEN),
        ] {
            assert!(close(rgb(out[i]), want, 0.05), "LED {i}: {:?}", out[i]);
        }
        // Directions: brightness grows downwards; the left strip starts at the bottom.
        let mut rig = Rig::new(spec(map), strip(1, 0, 30));
        let out = rig
            .step(Some(&picture(1, |u, v| [v, u, 0.0])), 0.016)
            .to_vec();
        assert!(out[0].r > out[9].r, "left strip runs bottom to top");
        assert!(out[10].g < out[19].g, "top strip runs left to right");
        assert!(out[20].r < out[29].r, "right strip runs top to bottom");
    }

    #[test]
    fn entries_for_other_devices_and_zones_are_ignored() {
        let mut map = vec![entry(0, None, Edge::Top, 0.0, 1.0)];
        map[0].device = "missing".into();
        map.push(EdgeMapEntry {
            zone: 1,
            ..entry(0, None, Edge::Top, 0.0, 1.0)
        });
        let mut rig = Rig::new(spec(map), strip(1, 0, 4));
        let out = rig.step(Some(&picture(1, edges)), 0.016);
        assert!(out.iter().all(|c| *c == Color::TRANSPARENT));
    }

    #[test]
    fn letterbox_bars_are_skipped() {
        // 2.39:1 content inside black bars; the content's top rows are red.
        let bars = |_: f32, v: f32| {
            if !(0.125..0.875).contains(&v) {
                [0.0; 3]
            } else if v < 0.3 {
                RED
            } else {
                [0.1; 3]
            }
        };
        let f = picture(1, bars).with_content(CellRect::new(0, 5, 64, 31));
        let map = vec![entry(0, None, Edge::Top, 0.0, 1.0)];
        let mut on = Rig::new(spec(map.clone()), strip(1, 0, 5));
        assert!(on.step(Some(&f), 0.016).iter().all(|c| c.r > 0.9));
        let mut off = Rig::new(
            ScreenAmbienceSpec {
                letterbox: false,
                ..spec(map)
            },
            strip(1, 0, 5),
        );
        assert!(
            off.step(Some(&f), 0.016).iter().all(|c| c.r < 0.6),
            "bars darken it"
        );
    }

    #[test]
    fn black_picture_holds_then_fades_slowly() {
        let s = ScreenAmbienceSpec {
            hold_ms: 1000.0,
            fade_ms: 2000.0,
            smoothing_ms: 100.0,
            ..spec(vec![entry(0, None, Edge::Top, 0.0, 1.0)])
        };
        // A black picture outside a game, and a lost capture in and out of one.
        for (lost, in_game) in [(false, false), (true, false), (true, true)] {
            let mut rig = Rig::new(s.clone(), strip(1, 0, 4));
            rig.in_game = in_game;
            let good = picture(1, |_, _| [0.2, 0.6, 0.9]);
            let before = rig.run(Some(&good), 1.0, 60.0)[0];
            assert!(before.a > 0.99 && close(rgb(before), [0.2, 0.6, 0.9], 1e-3));
            let black = picture(2, |_, _| [0.0; 3]);
            let dark = if lost { None } else { Some(&black) };
            let mut prev = before.a;
            for step in 1..=(5 * 60) {
                let c = rig.step(dark, 1.0 / 60.0)[0];
                let t = step as f32 / 60.0;
                assert!(
                    prev - c.a < 0.02,
                    "no sudden drop at {t:.2}s: {prev} -> {}",
                    c.a
                );
                prev = c.a;
                assert!(
                    close(rgb(c), rgb(before), 1e-4),
                    "colours are held, only alpha fades"
                );
                if t <= 1.0 {
                    assert!(c.a > 0.999, "held at {t:.2}s: {c:?}");
                }
                if (t - 2.0).abs() < 1e-3 {
                    // Half way: sRGB-even fade, alpha ~ srgb_to_linear(0.5) = 0.21 plus lag.
                    assert!((0.18..0.33).contains(&c.a), "half faded at 2s: {}", c.a);
                }
            }
            assert!(prev < 0.01, "faded out after hold + fade: {prev}");
            // The picture comes back: a smooth fade in at the new colours.
            let back = picture(3, |_, _| [0.9, 0.1, 0.1]);
            let c = rig.step(Some(&back), 1.0 / 60.0)[0];
            assert!(c.a < 0.2 && close(rgb(c), [0.9, 0.1, 0.1], 1e-3), "{c:?}");
            assert!(rig.run(Some(&back), 1.0, 60.0)[0].a > 0.99);
        }
    }

    #[test]
    fn short_black_gaps_never_dim() {
        let s = ScreenAmbienceSpec {
            smoothing_ms: 200.0,
            ..spec(vec![entry(0, None, Edge::Top, 0.0, 1.0)])
        };
        let mut rig = Rig::new(s, strip(1, 0, 3));
        let good = picture(1, |_, _| [0.5; 3]);
        let black = picture(2, |_, _| [0.0; 3]);
        rig.run(Some(&good), 2.0, 60.0);
        for _ in 0..10 {
            // Black for 0.4 s (within the hold), then the picture again: the LEDs
            // don't move at all.
            for c in
                rig.run(Some(&black), 0.4, 60.0)
                    .iter()
                    .chain(&rig.run(Some(&good), 0.25, 60.0))
            {
                assert!(c.a > 0.999 && (c.r - 0.5).abs() < 1e-4, "{c:?}");
            }
        }
    }

    #[test]
    fn in_a_game_a_black_picture_is_followed_at_once() {
        let s = ScreenAmbienceSpec {
            smoothing_ms: 100.0,
            ..spec(vec![entry(0, None, Edge::Top, 0.0, 1.0)])
        };
        let mut rig = Rig::new(s, strip(1, 0, 4));
        rig.in_game = true;
        let good = picture(1, |_, _| [0.2, 0.6, 0.9]);
        rig.run(Some(&good), 1.0, 60.0);
        // A loading screen: dark within a few smoothing time constants, and the
        // layer stays opaque, so black shows rather than the layers below.
        let black = picture(2, |_, _| [0.0; 3]);
        let mut seen = Vec::new();
        for _ in 0..30 {
            let c = rig.step(Some(&black), 1.0 / 60.0)[0];
            assert!(c.a > 0.999, "no fade: {c:?}");
            seen.push(c.g);
        }
        assert!(seen.windows(2).all(|w| w[1] < w[0]), "smoothed, not a jump: {seen:?}");
        assert!(seen[0] > 0.5, "the first frame only starts down: {}", seen[0]);
        assert!(seen[29] < 0.6 * 0.01, "dark after 5 time constants: {}", seen[29]);
        // The game shows a picture again: back as fast.
        let c = rig.run(Some(&good), 0.5, 60.0)[0];
        assert!(c.a > 0.999 && close(rgb(c), [0.2, 0.6, 0.9], 0.01), "{c:?}");
        // The game ends while the screen is black: held as protected video.
        rig.in_game = false;
        let c = rig.run(Some(&picture(3, |_, _| [0.0; 3])), 0.4, 60.0)[0];
        assert!(c.a > 0.999 && close(rgb(c), [0.2, 0.6, 0.9], 0.01), "{c:?}");
    }

    #[test]
    fn starts_transparent_and_fades_in() {
        let mut rig = Rig::new(
            spec(vec![entry(0, None, Edge::Top, 0.0, 1.0)]),
            strip(1, 0, 3),
        );
        assert!(
            rig.run(None, 1.0, 60.0).iter().all(|c| c.a == 0.0),
            "no picture yet"
        );
        let s = ScreenAmbienceSpec {
            smoothing_ms: 150.0,
            ..spec(vec![entry(0, None, Edge::Top, 0.0, 1.0)])
        };
        let mut rig = Rig::new(s.clone(), strip(1, 0, 3));
        rig.step(None, 1.0 / 60.0);
        let f = picture(1, |_, _| [0.3, 0.3, 0.3]);
        let first = rig.step(Some(&f), 1.0 / 60.0)[0];
        assert!(
            first.a > 0.0 && first.a < 0.2 && (first.r - 0.3).abs() < 1e-4,
            "the first picture fades in: {first:?}"
        );
        // An instance built while a picture is showing (a scene edit) doesn't dip.
        let mut rebuilt = Rig::new(s, strip(1, 0, 3));
        let c = rebuilt.step(Some(&f), 1.0 / 60.0)[0];
        assert!(c.a > 0.999 && (c.r - 0.3).abs() < 1e-4, "{c:?}");
    }

    #[test]
    fn smoothing_is_frame_rate_independent() {
        let s = ScreenAmbienceSpec {
            smoothing_ms: 200.0,
            ..spec(vec![entry(0, None, Edge::Top, 0.0, 1.0)])
        };
        let dim = picture(1, |_, _| [0.1; 3]);
        let bright = picture(2, |_, _| [0.9; 3]);
        let mut results = Vec::new();
        for fps in [24.0, 60.0, 144.0, 240.0] {
            let mut rig = Rig::new(s.clone(), strip(1, 0, 2));
            rig.run(Some(&dim), 2.0, fps);
            results.push(rig.run(Some(&bright), 0.25, fps)[0].r);
        }
        let expected = 0.9 - 0.8 * (-0.25f32 / 0.2).exp();
        for r in &results {
            assert!((r - expected).abs() < 0.005, "{results:?} vs {expected}");
        }
    }

    #[test]
    fn saturation_scales_chroma() {
        assert_eq!(saturate([0.4; 3], 2.0), [0.4; 3], "grey stays grey");
        let c = [0.6, 0.3, 0.2];
        let grey = saturate(c, 0.0);
        assert!((grey[0] - grey[1]).abs() < 1e-6 && (grey[1] - grey[2]).abs() < 1e-6);
        let more = saturate(c, 1.5);
        assert!(more[0] > c[0] && more[2] < c[2], "{more:?}");
        let vivid = saturate([1.0, 0.5, 0.5], 2.0);
        assert!(
            vivid.iter().all(|v| (0.0..=1.0).contains(v)),
            "stays in gamut: {vivid:?}"
        );
        assert!(
            vivid[1] < 0.5 && (vivid[1] - vivid[2]).abs() < 1e-6,
            "same hue: {vivid:?}"
        );
        let s = ScreenAmbienceSpec {
            saturation: 0.0,
            ..spec(vec![entry(0, None, Edge::Top, 0.0, 1.0)])
        };
        let mut rig = Rig::new(s, strip(1, 0, 2));
        let c = rig.step(Some(&picture(1, edges)), 0.016)[0];
        assert!(
            (c.r - c.g).abs() < 1e-5 && (c.g - c.b).abs() < 1e-5,
            "{c:?}"
        );
    }

    #[test]
    fn pictures_of_another_screen_count_as_none() {
        let mut rig = Rig::new(
            ScreenAmbienceSpec {
                screen: 1,
                ..spec(vec![entry(0, None, Edge::Top, 0.0, 1.0)])
            },
            strip(1, 0, 2),
        );
        assert!(
            rig.run(Some(&picture(1, edges)), 0.5, 60.0)
                .iter()
                .all(|c| c.a == 0.0)
        );
    }

    #[test]
    fn layout_changes_recompute_regions() {
        let mut rig = Rig::new(
            spec(vec![entry(0, None, Edge::Top, 0.0, 1.0)]),
            strip(1, 0, 4),
        );
        let f = picture(1, |u, _| [u, 0.0, 0.0]);
        let before = rig.step(Some(&f), 0.016)[3].r;
        rig.leds = strip(1, 0, 8);
        rig.out = vec![Color::TRANSPARENT; 8];
        rig.layout_gen += 1;
        let out = rig.step(Some(&f), 0.016).to_vec();
        assert!(out[7].r > before, "8 LEDs: the last one sits further right");
        // The same picture is re-sampled at once for the new layout.
        assert!(out.iter().all(|c| c.a > 0.0 && c.r > 0.0));
    }

    #[test]
    fn spec_json_round_trips_with_defaults() {
        let s: EffectSpec = serde_json::from_str(
            r#"{"type":"screen_ambience","map":[{"device":"corsair:1","edge":"left","count":null,"start":1.0,"end":0.0}]}"#,
        )
        .unwrap();
        let EffectSpec::ScreenAmbience(a) = &s else {
            panic!("{s:?}")
        };
        assert_eq!(a.screen, 0);
        assert_eq!(a.screen_id, None);
        assert_eq!((a.hold_ms, a.fade_ms), (500.0, 1000.0));
        assert!(
            !serde_json::to_value(a)
                .unwrap()
                .as_object()
                .unwrap()
                .contains_key("screen_id"),
            "no id: saved as before"
        );
        let named: ScreenAmbienceSpec =
            serde_json::from_str(r#"{"screen": 1, "screen_id": "\\\\?\\DISPLAY#DELA0F8#1"}"#)
                .unwrap();
        assert_eq!(named.screen_id.as_deref(), Some(r"\\?\DISPLAY#DELA0F8#1"));
        assert_eq!(
            serde_json::from_value::<ScreenAmbienceSpec>(serde_json::to_value(&named).unwrap())
                .unwrap(),
            named
        );
        assert_eq!(a.map[0].zone, 0);
        assert_eq!(a.map[0].first, 0);
        assert_eq!(a.map[0].count, None);
        assert!(a.letterbox && a.unmapped == Unmapped::Canvas);
        let json = serde_json::to_value(&s).unwrap();
        assert_eq!(json["map"][0]["count"], serde_json::Value::Null);
        assert_eq!(json["map"][0]["edge"], "left");
        assert_eq!(serde_json::from_value::<EffectSpec>(json).unwrap(), s);
    }

    #[test]
    fn catalog_lists_the_new_parameter_kinds() {
        let info = crate::effects::catalog()
            .into_iter()
            .find(|e| e.kind == "screen_ambience")
            .unwrap();
        let json = serde_json::to_value(&info).unwrap();
        let kind = |key: &str| {
            json["params"]
                .as_array()
                .unwrap()
                .iter()
                .find(|p| p["key"] == key)
                .map(|p| p["kind"].as_str().unwrap().to_string())
        };
        assert_eq!(kind("screen").as_deref(), Some("monitor"));
        assert_eq!(kind("map").as_deref(), Some("edge_map"));
        assert_eq!(kind("letterbox").as_deref(), Some("bool"));
        assert_eq!(kind("unmapped").as_deref(), Some("choice"));
        // Every parameter is a field of the example, and vice versa.
        let example = json["example"].as_object().unwrap();
        for p in json["params"].as_array().unwrap() {
            assert!(example.contains_key(p["key"].as_str().unwrap()), "{p}");
        }
        assert_eq!(
            example.len(),
            json["params"].as_array().unwrap().len() + 1,
            "plus `type`"
        );
    }

    #[test]
    fn screen_request_follows_enabled_layers() {
        let ambience = |screen| {
            EffectSpec::ScreenAmbience(ScreenAmbienceSpec {
                screen,
                ..Default::default()
            })
        };
        let mut scene = SceneSpec {
            layers: vec![LayerSpec::new(
                "base",
                EffectSpec::Solid { color: Rgb::WHITE },
            )],
            ..Default::default()
        };
        assert_eq!(scene.screen_request(), None);
        scene.layers.push(LayerSpec::new("tv", ambience(2)));
        scene.layers.push(LayerSpec::new("tv2", ambience(3)));
        assert_eq!(scene.screen_request(), Some(2.into()), "the first one wins");
        scene.layers[1].enabled = false;
        assert_eq!(scene.screen_request(), Some(3.into()));
        scene.layers[2].opacity = Param::Const(0.0);
        assert_eq!(
            scene.screen_request(),
            None,
            "invisible layers don't need capture"
        );
        // A layer that names its monitor asks for it by id, with the index to fall
        // back on; an empty id counts as none.
        let mut named = ScreenAmbienceSpec {
            screen: 1,
            screen_id: Some("dell".into()),
            ..Default::default()
        };
        let scene = SceneSpec {
            layers: vec![LayerSpec::new(
                "tv",
                EffectSpec::ScreenAmbience(named.clone()),
            )],
            ..Default::default()
        };
        let want = ScreenTarget {
            index: 1,
            id: Some("dell".into()),
        };
        assert_eq!(scene.screen_request(), Some(want));
        named.screen_id = Some(String::new());
        assert_eq!(named.target(), ScreenTarget::from(1));
    }

    #[test]
    fn targets_resolve_by_id_then_by_index() {
        let ids: Vec<String> = ["lg", "dell", "tv"].map(String::from).to_vec();
        let by_id = ScreenTarget {
            index: 0,
            id: Some("tv".into()),
        };
        assert_eq!(
            by_id.resolve(&ids),
            2,
            "the monitor with the id, wherever it is"
        );
        let gone = ScreenTarget {
            index: 1,
            id: Some("benq".into()),
        };
        assert_eq!(gone.resolve(&ids), 1, "not connected: the index");
        assert_eq!(ScreenTarget::from(1).resolve(&ids), 1);
        assert_eq!(ScreenTarget::from(1).resolve(&[]), 1);
    }

    #[test]
    fn frames_say_which_monitor_they_show() {
        let ids: Arc<[String]> = ["lg", "dell"].map(String::from).to_vec().into();
        let dell = picture(1, |_, _| [0.5; 3]);
        let dell = ScreenFrame::new(1, 1, dell.width(), dell.height(), dell.pixels().to_vec())
            .with_monitors(Arc::clone(&ids));
        assert_eq!(dell.monitor_id(), Some("dell"));
        assert!(dell.shows(&ScreenTarget::from(1)));
        assert!(!dell.shows(&ScreenTarget::from(0)));
        let by_id = |index, id: &str| ScreenTarget {
            index,
            id: Some(id.into()),
        };
        assert!(
            dell.shows(&by_id(0, "dell")),
            "the id wins over a stale index"
        );
        assert!(
            !dell.shows(&by_id(1, "lg")),
            "the index points at another monitor now"
        );
        assert!(
            dell.shows(&by_id(1, "benq")),
            "a monitor that's gone falls back to the index"
        );
        // Without a monitor list (a test pattern, say) only the index can tell.
        let plain = picture(1, |_, _| [0.5; 3]);
        assert_eq!(plain.monitor_id(), None);
        assert!(plain.shows(&by_id(0, "anything")) && !plain.shows(&ScreenTarget::from(1)));
    }

    #[test]
    fn a_layer_keeps_its_monitor_when_another_is_plugged_in() {
        // The layer was set up on the Dell, then capture index 0; a new monitor
        // plugged in takes index 0 and the Dell moves to 1.
        let s = ScreenAmbienceSpec {
            screen: 0,
            screen_id: Some("dell".into()),
            ..spec(vec![entry(0, None, Edge::Top, 0.0, 1.0)])
        };
        let mut rig = Rig::new(s, strip(1, 0, 3));
        let ids: Arc<[String]> = ["new", "dell"].map(String::from).to_vec().into();
        let frame = |screen: u32, colour: [f32; 3]| {
            let p = picture(1, move |_, _| colour);
            ScreenFrame::new(screen, 1, p.width(), p.height(), p.pixels().to_vec())
                .with_monitors(Arc::clone(&ids))
        };
        let new = frame(0, [1.0, 0.0, 0.0]);
        assert!(
            rig.run(Some(&new), 0.5, 60.0).iter().all(|c| c.a == 0.0),
            "the new monitor's picture isn't taken"
        );
        let dell = frame(1, [0.0, 0.0, 1.0]);
        let out = rig.step(Some(&dell), 0.016).to_vec();
        assert!(out.iter().all(|c| c.b > 0.99 && c.a > 0.99), "{out:?}");
    }

    #[test]
    fn engine_hands_frames_and_device_ids_to_the_effect() {
        let dev = |id: &str| EngineDevice {
            id: id.into(),
            kind: crate::device::DeviceKind::LedStrip,
            zones: vec![ZoneInfo::new("z", 6, ZoneLayout::Linear)],
            placement: Placement::default(),
            parts: Vec::new(),
            output: OutputMode::Live { max_fps: 60.0 },
            calibration: Calibration::default(),
            reactions: true,
        };
        let mut e = Engine::new();
        e.set_devices(vec![dev("other"), dev("strip")]);
        let mut scene = SceneSpec::default();
        scene.layers.push(LayerSpec::new(
            "base",
            EffectSpec::Solid {
                color: Rgb::new(0, 0, 40),
            },
        ));
        scene.layers.push(LayerSpec::new(
            "tv",
            EffectSpec::ScreenAmbience(spec(vec![entry(0, None, Edge::Top, 0.0, 1.0)])),
        ));
        e.set_scene(scene).unwrap();
        assert_eq!(e.screen_request(), Some(&ScreenTarget::from(0)));
        let bus = SignalBus::new();
        e.render(0.0, 0.016, &bus);
        let mut out = Vec::new();
        e.device_frame(1, &mut out);
        assert_eq!(
            out[0],
            Rgb::new(0, 0, 40),
            "no picture yet: the base layer shows"
        );
        e.set_screen_frame(Some(Arc::new(picture(1, |_, _| [1.0, 0.0, 0.0]))));
        e.render(0.016, 0.016, &bus);
        e.device_frame(1, &mut out);
        assert!(out.iter().all(|c| *c == Rgb::new(255, 0, 0)), "{out:?}");
        e.device_frame(0, &mut out);
        assert!(
            out.iter().all(|c| *c == Rgb::new(0, 0, 40)),
            "unmapped: off"
        );
        // A black picture is held outside a game and followed in one.
        e.set_screen_frame(Some(Arc::new(picture(2, |_, _| [0.0; 3]))));
        e.render(0.032, 0.016, &bus);
        e.device_frame(1, &mut out);
        assert!(out.iter().all(|c| *c == Rgb::new(255, 0, 0)), "held: {out:?}");
        e.set_in_game(true);
        e.render(0.048, 0.016, &bus);
        e.device_frame(1, &mut out);
        assert!(out.iter().all(|c| *c == Rgb::new(0, 0, 0)), "in a game: {out:?}");
    }

    /// The monitor-backlight use case: screen ambience as a device's own effect.
    /// Its LEDs keep their engine device index in device space, so the edge map
    /// still finds them by device id.
    #[test]
    fn device_scene_ambience_finds_its_leds_by_id() {
        let dev = |id: &str| EngineDevice {
            id: id.into(),
            kind: crate::device::DeviceKind::LedStrip,
            zones: vec![ZoneInfo::new("z", 6, ZoneLayout::Linear)],
            placement: Placement::default(),
            parts: Vec::new(),
            output: OutputMode::Live { max_fps: 60.0 },
            calibration: Calibration::default(),
            reactions: true,
        };
        let mut e = Engine::new();
        e.set_devices(vec![dev("other"), dev("strip")]);
        let mut scene = SceneSpec::default();
        scene.layers.push(LayerSpec::new(
            "base",
            EffectSpec::Solid {
                color: Rgb::new(0, 0, 40),
            },
        ));
        let tv = EffectSpec::ScreenAmbience(spec(vec![entry(0, None, Edge::Top, 0.0, 1.0)]));
        scene.devices.insert(
            "strip".into(),
            crate::scene::DeviceScene::own(vec![LayerSpec::new("tv", tv)], true),
        );
        e.set_scene(scene).unwrap();
        assert_eq!(e.screen_request(), Some(&ScreenTarget::from(0)));
        e.set_screen_frame(Some(Arc::new(picture(1, |_, _| [1.0, 0.0, 0.0]))));
        let bus = SignalBus::new();
        e.render(0.0, 0.016, &bus);
        let mut out = Vec::new();
        e.device_frame(1, &mut out);
        assert!(out.iter().all(|c| *c == Rgb::new(255, 0, 0)), "{out:?}");
        e.device_frame(0, &mut out);
        assert!(
            out.iter().all(|c| *c == Rgb::new(0, 0, 40)),
            "linked device: {out:?}"
        );
    }

    #[test]
    fn render_cost_is_small() {
        // 300 LEDs on one zone, 75 per edge; a new picture every frame (the worst case).
        let map = vec![
            entry(0, Some(75), Edge::Top, 0.0, 1.0),
            entry(75, Some(75), Edge::Right, 0.0, 1.0),
            entry(150, Some(75), Edge::Bottom, 1.0, 0.0),
            entry(225, Some(75), Edge::Left, 1.0, 0.0),
        ];
        let s = ScreenAmbienceSpec {
            smoothing_ms: 150.0,
            ..spec(map)
        };
        let mut rig = Rig::new(s, strip(1, 0, 300));
        let frames: Vec<ScreenFrame> = (0..2)
            .map(|i| picture(i, move |u, v| [u, v, i as f32 * 0.5]))
            .collect();
        for i in 0..50 {
            rig.step(Some(&frames[i % 2]), 1.0 / 60.0);
        }
        let n = 2000;
        let t = std::time::Instant::now();
        for i in 0..n {
            rig.step(Some(&frames[i % 2]), 1.0 / 60.0);
        }
        let new_picture = t.elapsed().as_secs_f64() * 1e6 / n as f64;
        let t = std::time::Instant::now();
        for _ in 0..n {
            rig.step(Some(&frames[0]), 1.0 / 60.0);
        }
        let same_picture = t.elapsed().as_secs_f64() * 1e6 / n as f64;
        eprintln!("300 LEDs: {new_picture:.2} us with a new picture, {same_picture:.2} us without");
        let budget = if cfg!(debug_assertions) { 1500.0 } else { 25.0 };
        assert!(new_picture < budget && same_picture < budget);
    }
}
