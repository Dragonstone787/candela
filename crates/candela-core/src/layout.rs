//! Placing every LED on a shared 2D canvas so effects can be spatial.
//!
//! Devices are placed on a 100 x 100 canvas (units are arbitrary, think "case
//! percent"). Inside its rectangle a device stacks its zones as horizontal bands
//! (or puts a zone where its [`ZoneInfo::rect`] says), and each zone lays out its
//! LEDs according to its [`ZoneLayout`]. Pieces of a device can be placed on their
//! own as [`Part`]s (one fan of a hub, one strip of a daisy chain). Effects see LED
//! positions normalised to 0..=1.

use crate::device::{ZoneInfo, ZoneLayout};
use serde::{Deserialize, Serialize};
use std::ops::Range;

pub mod sockets;

pub const CANVAS_W: f32 = 100.0;
/// The smallest width or height of a placement (4 mm at true size): a RAM stick's
/// top edge is 7.7 mm.
pub const MIN_SIZE: f32 = 0.25;
pub const CANVAS_H: f32 = 100.0;

/// Where a device (or a [`Part`] of one) sits on the canvas.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Placement {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Degrees, clockwise, around the rectangle's centre.
    #[serde(default)]
    pub rotation: f32,
    /// Mirror left-right in the rectangle's own frame (before rotation), e.g. a fan
    /// mounted the other way round.
    #[serde(default)]
    pub mirror: bool,
}

/// The top-left corner (`x`, `y`) that keeps a `w` × `h` rectangle turned by
/// `rotation` degrees on the canvas as drawn: its turned outline, not the
/// unturned rectangle, stays inside. A fan column turned on its side may so reach
/// right up to the canvas edge, and its unturned rectangle may stick out. An
/// outline larger than the canvas is centred on it.
pub fn keep_on_canvas(x: f32, y: f32, w: f32, h: f32, rotation: f32) -> (f32, f32) {
    let a = rotation.to_radians();
    let (sin, cos) = (a.sin().abs(), a.cos().abs());
    // Half the turned outline's width and height.
    let ex = (w * cos + h * sin) / 2.0;
    let ey = (w * sin + h * cos) / 2.0;
    // The corner, moved only as far as needed (one already inside stays exactly
    // where it is, without rounding).
    let fit = |at: f32, half: f32, e: f32, size: f32| {
        let c = at + half;
        let to = if 2.0 * e >= size {
            size / 2.0
        } else {
            c.clamp(e, size - e)
        };
        if to == c { at } else { to - half }
    };
    (fit(x, w / 2.0, ex, CANVAS_W), fit(y, h / 2.0, ey, CANVAS_H))
}

impl Default for Placement {
    fn default() -> Self {
        Self {
            x: 40.0,
            y: 45.0,
            w: 20.0,
            h: 10.0,
            rotation: 0.0,
            mirror: false,
        }
    }
}

/// A piece of a device placed on its own: a whole zone (one fan of a hub), several
/// whole zones (a hub port's row of fans) or a run of LEDs of a zone (one strip of a
/// daisy chain). Parts only move LEDs on the canvas; the LEDs keep their order in
/// the device's frames.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Part {
    /// Zone index within the device (the first, for several).
    pub zone: u16,
    /// Covers this many whole zones from `zone` (2 or more), laid out as they sit in
    /// the device; `start` and `count` are then unused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zones: Option<u16>,
    /// First LED of the run within the zone.
    #[serde(default)]
    pub start: u16,
    /// Number of LEDs; `None` = to the end of the zone.
    #[serde(default)]
    pub count: Option<u16>,
    /// Optional label, e.g. "Left strip" (max 64 chars).
    #[serde(default)]
    pub name: String,
    /// The device's zone group this part holds (see
    /// [`crate::products::Drawing::groups`], e.g. "Port 2" of a hub): its zones are
    /// looked up by this name, so the part follows the row when fan counts change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// A motherboard's header (or one row of what is plugged into it) this part
    /// holds, by its name in [`crate::products::Drawing::headers`]: an item of its
    /// own on the layout, whose zones are looked up by this name. While the header
    /// has no LEDs the part is kept but not shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header: Option<String>,
    /// The part is a closed ring, such as a fan on an ARGB header's chain: its LEDs
    /// sit evenly round its rectangle, the first at the top, clockwise, instead of
    /// where the zone's layout puts them; and effects that go round a zone (a
    /// chase, a gauge filling along its zone) go round this ring (see
    /// [`round_rings`]). For a part of one zone, a whole zone or a run of it;
    /// ignored for a part of several zones.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ring: bool,
    /// Parts and devices with the same link move together on the layout, like
    /// linked devices (a pump head on a motherboard's CPU socket moves with the
    /// board; see [`sockets`]). A linked part stays where it is when the device it
    /// belongs to moves. Only the layout editor uses it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(flatten)]
    pub placement: Placement,
}

impl Part {
    /// A part holding whole zones `zones` (a row of fans), placed at `placement`.
    pub fn of_zones(zones: Range<usize>, name: impl Into<String>, placement: Placement) -> Self {
        let n = u16::try_from(zones.len()).unwrap_or(u16::MAX);
        Self {
            zone: u16::try_from(zones.start).unwrap_or(u16::MAX),
            zones: (n > 1).then_some(n),
            start: 0,
            count: None,
            name: name.into(),
            group: None,
            header: None,
            ring: false,
            link: None,
            placement,
        }
    }

    /// The part with its zones taken from its group (by name) among `groups`, as
    /// the device has them now. A part whose group is gone (a port set to no fans)
    /// points at no zone, so it is ignored until the group comes back.
    pub fn resolved(&self, groups: &[crate::products::ZoneGroup]) -> Part {
        let Some(name) = &self.group else {
            return self.clone();
        };
        let (zone, zones) = groups
            .iter()
            .find(|g| g.name == *name)
            .map_or((u16::MAX, None), |g| (g.zone, (g.zones > 1).then_some(g.zones)));
        Part {
            zone,
            zones,
            start: 0,
            count: None,
            ..self.clone()
        }
    }

    /// The part of a header ([`Part::header`]) with its zones as the board has them
    /// now; one whose header has no LEDs points at no zone. Other parts as they are.
    pub fn on_header(&self, headers: &[crate::products::HeaderItem]) -> Part {
        let Some(name) = &self.header else {
            return self.clone();
        };
        let (zone, zones) = headers
            .iter()
            .find(|g| g.name == *name)
            .map_or((u16::MAX, None), |g| (g.zone, (g.zones > 1).then_some(g.zones)));
        Part {
            zone,
            zones,
            start: 0,
            count: None,
            ..self.clone()
        }
    }

    /// Whether the part holds several whole zones.
    pub fn is_multi_zone(&self) -> bool {
        self.zones.is_some_and(|n| n > 1)
    }

    /// The LEDs of its zone the part lays out as a ring (see [`Part::ring`]), when
    /// it is one and fits the device's zones.
    pub fn ring_leds(&self, zones: &[ZoneInfo]) -> Option<Range<usize>> {
        (self.ring && !self.is_multi_zone()).then(|| self.leds(zones)).flatten()
    }

    /// The zones the part touches.
    pub fn zone_range(&self) -> Range<usize> {
        let z = usize::from(self.zone);
        z..z + usize::from(self.zones.unwrap_or(1).max(1))
    }

    /// The part's LEDs within its zone, or `None` when the zone or the range doesn't
    /// fit the device's current zones. Such a part is ignored for layout but kept in
    /// the configuration, since zones can shrink and grow again. A part of several
    /// zones gives the whole of its first zone here; see [`Part::covers`].
    pub fn leds(&self, zones: &[ZoneInfo]) -> Option<Range<usize>> {
        if self.is_multi_zone() {
            return self.covers(zones).map(|c| c[0].1.clone());
        }
        let len = zones.get(usize::from(self.zone))?.led_count;
        let start = usize::from(self.start);
        let end = self.count.map_or(len, |n| start + usize::from(n));
        (start < end && end <= len).then_some(start..end)
    }

    /// Every zone the part holds LEDs of, with those LEDs; `None` when the device
    /// doesn't have them (now).
    pub fn covers(&self, zones: &[ZoneInfo]) -> Option<Vec<(usize, Range<usize>)>> {
        if !self.is_multi_zone() {
            return self.leds(zones).map(|r| vec![(usize::from(self.zone), r)]);
        }
        let range = self.zone_range();
        if range.end > zones.len() {
            return None;
        }
        Some(range.map(|z| (z, 0..zones[z].led_count)).collect())
    }
}

/// The rectangles of `zones` in the device's unit box: their own [`ZoneInfo::rect`],
/// or for zones without one their band (the zones without a rect share the box as
/// horizontal bands).
fn unit_rects(zones: &[ZoneInfo]) -> Vec<[f32; 4]> {
    let bands = zones.iter().filter(|z| z.rect.is_none()).count().max(1) as f32;
    let mut band = 0.0;
    zones
        .iter()
        .map(|z| {
            z.rect.unwrap_or_else(|| {
                band += 1.0;
                [0.0, (band - 1.0) / bands, 1.0, 1.0 / bands]
            })
        })
        .collect()
}

/// The box around rectangles `rects`, `[x, y, w, h]`.
fn union(rects: &[[f32; 4]]) -> [f32; 4] {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
    for r in rects {
        x0 = x0.min(r[0]);
        y0 = y0.min(r[1]);
        x1 = x1.max(r[0] + r[2]);
        y1 = y1.max(r[1] + r[3]);
    }
    if x0 > x1 {
        return [0.0, 0.0, 1.0, 1.0];
    }
    [x0, y0, x1 - x0, y1 - y0]
}

/// `p` resized to `w` × `h` (each at least [`MIN_SIZE`] and at most the canvas): the top-left
/// corner stays where it is, or the centre for a rotated rectangle; kept on the
/// canvas.
fn resized(p: &Placement, w: f32, h: f32) -> Placement {
    let (w, h) = (w.clamp(MIN_SIZE, CANVAS_W), h.clamp(MIN_SIZE, CANVAS_H));
    let (x, y) = if p.rotation.rem_euclid(360.0) == 0.0 {
        (p.x, p.y)
    } else {
        (p.x + (p.w - w) / 2.0, p.y + (p.h - h) / 2.0)
    };
    let (x, y) = keep_on_canvas(x, y, w, h, p.rotation);
    Placement { x, y, w, h, ..*p }
}

/// `p`, made for a drawing `old_mm` big, refitted to the drawing's size now, `mm`
/// (a hub whose ports got more fans is taller now, an AIO without its fan row
/// narrower), so the drawing isn't stretched. Each axis keeps its scale (canvas
/// units per millimetre), so a size the user chose stays. With `old_mm` unknown (a
/// placement saved before sizes were kept), only proportions off by more than 2 %
/// are refitted, at one scale for both axes: that of the axis nearer the true size
/// (see [`crate::products::MM_PER_CANVAS_UNIT`]). `None`: nothing to change.
pub fn refit(p: &Placement, mm: [f32; 2], old_mm: Option<[f32; 2]>) -> Option<Placement> {
    let [mw, mh] = mm;
    if !(mw > 0.0 && mh > 0.0 && p.w > 0.0 && p.h > 0.0) {
        return None;
    }
    let (w, h) = match old_mm {
        Some([ow, oh]) if (ow - mw).abs() < 0.5 && (oh - mh).abs() < 0.5 => return None,
        Some([ow, oh]) if ow > 0.0 && oh > 0.0 => (mw * p.w / ow, mh * p.h / oh),
        _ => {
            let (sx, sy) = (p.w / mw, p.h / mh);
            if (sx / sy).ln().abs() <= 1.02f32.ln() {
                return None;
            }
            let truth = 1.0 / crate::products::MM_PER_CANVAS_UNIT;
            let s = if (sx / truth).ln().abs() <= (sy / truth).ln().abs() { sx } else { sy };
            (mw * s, mh * s)
        }
    };
    let next = resized(p, w, h);
    ((next.w - p.w).abs() > 1e-3 || (next.h - p.h).abs() > 1e-3).then_some(next)
}

/// Where zones `range` of a device sit on the canvas now, as a rectangle of their
/// own: a part made with it shows those zones exactly where they were, so splitting
/// a device into parts moves nothing.
pub fn zones_placement(zones: &[ZoneInfo], range: Range<usize>, device: &Placement) -> Placement {
    let rects = unit_rects(zones);
    let r = union(rects.get(range).unwrap_or(&[]));
    let [bx, by, bw, bh] = r;
    // The box's centre in the device's frame, mirrored and rotated like the device.
    let lx = bx + bw / 2.0;
    let lx = if device.mirror { 1.0 - lx } else { lx };
    let ly = by + bh / 2.0;
    let (sin, cos) = device.rotation.to_radians().sin_cos();
    let (dx, dy) = ((lx - 0.5) * device.w, (ly - 0.5) * device.h);
    let cx = device.x + device.w / 2.0 + dx * cos - dy * sin;
    let cy = device.y + device.h / 2.0 + dx * sin + dy * cos;
    let (w, h) = ((bw * device.w).max(MIN_SIZE), (bh * device.h).max(MIN_SIZE));
    Placement {
        x: cx - w / 2.0,
        y: cy - h / 2.0,
        w,
        h,
        rotation: device.rotation,
        mirror: device.mirror,
    }
}

/// Where LED `k` of `n` sits on a ring in a 0..=1 box: evenly round a circle,
/// the first at the top, clockwise.
fn ring_point(k: usize, n: usize) -> [f32; 2] {
    let a = std::f32::consts::TAU * k as f32 / n.max(1) as f32;
    [0.5 + 0.45 * a.sin(), 0.5 - 0.45 * a.cos()]
}

/// One LED as effects see it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct LedPoint {
    /// Canvas position, 0..=1.
    pub x: f32,
    pub y: f32,
    /// Index of the device in the engine's device list.
    pub device: u16,
    /// Zone index within the device.
    pub zone: u16,
    /// LED index within the zone.
    pub index: u16,
    /// Number of LEDs in the zone.
    pub zone_len: u16,
}

impl LedPoint {
    /// Position along the zone, 0 at the first LED and 1 at the last.
    pub fn u(&self) -> f32 {
        if self.zone_len <= 1 {
            0.0
        } else {
            self.index as f32 / (self.zone_len - 1) as f32
        }
    }

    /// Position around the zone taken as a loop: `index / zone_len`, 0 at the first
    /// LED and one step short of 1 at the last, so going from the last LED back to
    /// the first is a step like any other. For effects that lap a zone, such as a
    /// chase round a fan: with [`LedPoint::u`] the first and last LED would share a
    /// place and light up together. Every zone counts as a loop here, as a zone
    /// can't always tell: fan rings from product drawings are point lists, like
    /// any other shape.
    pub fn lap(&self) -> f32 {
        if self.zone_len <= 1 {
            0.0
        } else {
            f32::from(self.index) / f32::from(self.zone_len)
        }
    }
}

/// LED positions of a zone in local 0..=1 coordinates.
pub fn zone_points(zone: &ZoneInfo) -> Vec<[f32; 2]> {
    let n = zone.led_count;
    let linear = |n: usize| -> Vec<[f32; 2]> {
        (0..n)
            .map(|i| {
                let x = if n <= 1 { 0.5 } else { (i as f32 + 0.5) / n as f32 };
                [x, 0.5]
            })
            .collect()
    };
    match &zone.layout {
        ZoneLayout::Single => vec![[0.5, 0.5]; n],
        ZoneLayout::Linear => linear(n),
        ZoneLayout::Ring => (0..n).map(|i| ring_point(i, n)).collect(),
        ZoneLayout::Matrix { width, height, map } => {
            let (w, h) = ((*width).max(1) as usize, (*height).max(1) as usize);
            let mut pts: Vec<Option<[f32; 2]>> = vec![None; n];
            for (cell, led) in map.iter().enumerate() {
                if let Some(led) = led {
                    let led = *led as usize;
                    if led < n && pts[led].is_none() {
                        let (col, row) = (cell % w, cell / w);
                        pts[led] = Some([(col as f32 + 0.5) / w as f32, (row as f32 + 0.5) / h as f32]);
                    }
                }
            }
            // LEDs missing from the map (side lights, logos) go along the bottom edge.
            let missing = pts.iter().filter(|p| p.is_none()).count();
            let mut k = 0;
            pts.into_iter()
                .map(|p| {
                    p.unwrap_or_else(|| {
                        k += 1;
                        [k as f32 / (missing + 1) as f32, 1.0]
                    })
                })
                .collect()
        }
        ZoneLayout::Points { points } => {
            let mut v: Vec<[f32; 2]> = points
                .iter()
                .map(|p| [p[0].clamp(0.0, 1.0), p[1].clamp(0.0, 1.0)])
                .collect();
            v.resize(n, [0.5, 0.5]);
            v
        }
    }
}

/// Where a zone-local point lands in its device's unit box: inside the zone's `rect`
/// when it has one, otherwise in band `band` of `bands` (the zones without a rect
/// share the box as horizontal bands). A zone that starts below the box (what hangs on
/// a motherboard's header, see [`hangs`]) keeps its place out there.
fn in_device_box(rect: Option<[f32; 4]>, band: f32, bands: f32, [lx, ly]: [f32; 2]) -> [f32; 2] {
    let [x, y] = match rect {
        Some([x, y, w, h]) => [x + lx * w, y + ly * h],
        None => [lx, (band + ly) / bands],
    };
    let [right, bottom] = rect.filter(hangs).map_or([1.0, 1.0], |[x, y, w, h]| [(x + w).max(1.0), y + h]);
    [x.clamp(0.0, right), y.clamp(0.0, bottom)]
}

/// Whether a zone at `rect` (in its device's unit box) hangs below the device: a
/// strip or fans on a motherboard's header (see [`crate::products::Drawing::headers`]).
fn hangs(rect: &[f32; 4]) -> bool {
    rect[1] >= 1.0
}

/// How far a device's lit zones reach, in its unit box: `[1, 1]` unless something
/// hangs below it (see [`in_device_box`]).
fn unit_extent(zones: &[ZoneInfo]) -> [f32; 2] {
    zones
        .iter()
        .filter(|z| z.led_count > 0)
        .filter_map(|z| z.rect.filter(hangs))
        .fold([1.0, 1.0], |[w, h], [x, y, rw, rh]| [w.max(x + rw), h.max(y + rh)])
}

/// A rectangle's mapping from its own 0..=1 frame onto the canvas.
struct Frame {
    p: Placement,
    sin: f32,
    cos: f32,
}

impl Frame {
    fn new(p: &Placement) -> Self {
        let (sin, cos) = p.rotation.to_radians().sin_cos();
        Self { p: *p, sin, cos }
    }

    /// Canvas position (normalised to 0..=1) of a point in the rectangle's frame:
    /// mirrored left-right first, then rotated around the rectangle's centre.
    fn place(&self, [lx, ly]: [f32; 2]) -> [f32; 2] {
        let p = &self.p;
        let lx = if p.mirror { 1.0 - lx } else { lx };
        let (cx, cy) = (p.x + p.w / 2.0, p.y + p.h / 2.0);
        let (dx, dy) = (p.x + lx * p.w - cx, p.y + ly * p.h - cy);
        let rx = cx + dx * self.cos - dy * self.sin;
        let ry = cy + dx * self.sin + dy * self.cos;
        [(rx / CANVAS_W).clamp(0.0, 1.0), (ry / CANVAS_H).clamp(0.0, 1.0)]
    }
}

/// How a part maps zone-layout positions into its rectangle.
#[derive(Clone, Copy)]
enum PartMap {
    /// The whole zone, laid out with the zone's own layout.
    Zone,
    /// A run: its bounding box stretched to fill the rectangle on each axis that has
    /// extent (`span` > 0); an axis without extent stays centred.
    Run { min: [f32; 2], span: [f32; 2] },
    /// Several whole zones: each in its rectangle of the device's unit box, the box
    /// around them (`min`, `span`) filling the part.
    Zones { min: [f32; 2], span: [f32; 2] },
    /// A ring (see [`Part::ring`]) of the zone's LEDs `start .. start + len`.
    Ring { start: usize, len: usize },
}

impl PartMap {
    fn new(leds: Range<usize>, points: &[[f32; 2]]) -> Self {
        if leds.start == 0 && leds.end == points.len() {
            return PartMap::Zone;
        }
        let run = &points[leds];
        let (mut min, mut max) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
        for p in run {
            for axis in 0..2 {
                min[axis] = min[axis].min(p[axis]);
                max[axis] = max[axis].max(p[axis]);
            }
        }
        PartMap::Run {
            min,
            span: [max[0] - min[0], max[1] - min[1]],
        }
    }

    /// For a part of several zones.
    fn zones(rects: &[[f32; 4]], range: Range<usize>) -> Self {
        let [x, y, w, h] = union(&rects[range]);
        PartMap::Zones {
            min: [x, y],
            span: [w, h],
        }
    }

    /// Where LED `led` of its zone, at zone-local point `p`, lands in the part's
    /// 0..=1 frame; `rect` is the zone's rectangle in the device's unit box (for
    /// [`PartMap::Zones`]).
    fn apply(&self, led: usize, p: [f32; 2], rect: [f32; 4]) -> [f32; 2] {
        let stretch = |p: [f32; 2], min: [f32; 2], span: [f32; 2]| {
            [0, 1].map(|a| if span[a] > 1e-6 { (p[a] - min[a]) / span[a] } else { 0.5 })
        };
        match *self {
            PartMap::Zone => p,
            PartMap::Run { min, span } => stretch(p, min, span),
            PartMap::Zones { min, span } => {
                let at = [rect[0] + p[0] * rect[2], rect[1] + p[1] * rect[3]];
                stretch(at, min, span)
            }
            PartMap::Ring { start, len } => ring_point(led.saturating_sub(start), len),
        }
    }
}

/// Which part holds each LED, zone by zone. Parts claim LEDs in list order; an LED
/// already claimed by an earlier part stays with it.
fn claim(zones: &[ZoneInfo], parts: &[Part]) -> Vec<Vec<Option<u16>>> {
    let mut owners: Vec<Vec<Option<u16>>> =
        zones.iter().map(|z| vec![None; z.led_count]).collect();
    for (pi, part) in parts.iter().enumerate() {
        let (Some(covered), Ok(pi)) = (part.covers(zones), u16::try_from(pi)) else {
            continue;
        };
        for (zone, leds) in covered {
            for owner in &mut owners[zone][leds] {
                owner.get_or_insert(pi);
            }
        }
    }
    owners
}

/// All LEDs of one device placed on the canvas.
pub fn device_points(device: u16, zones: &[ZoneInfo], placement: &Placement) -> Vec<LedPoint> {
    place_device(device, zones, placement, &[]).0
}

/// All LEDs of one device placed on the canvas, with its parts placed on their own.
///
/// Returns the LEDs in device order (zone by zone, whatever the parts) and, for
/// each, the index of the part holding it (`None`: it is in the device rectangle).
/// A part covering its whole zone lays the zone out with the zone's own layout; a
/// part covering a run stretches the run to fill the part rectangle. Each part's
/// mirror and rotation apply around its own centre. In the device rectangle a zone
/// with a [`ZoneInfo::rect`] sits in that rectangle; the other zones share it as
/// bands, except zones that parts cover completely, which give up their band.
pub fn place_device(
    device: u16,
    zones: &[ZoneInfo],
    placement: &Placement,
    parts: &[Part],
) -> (Vec<LedPoint>, Vec<Option<u16>>) {
    let local: Vec<Vec<[f32; 2]>> = zones.iter().map(zone_points).collect();
    let owners = claim(zones, parts);
    let covered: Vec<bool> = owners
        .iter()
        .map(|o| !o.is_empty() && o.iter().all(Option::is_some))
        .collect();
    let banded: Vec<bool> = zones
        .iter()
        .zip(&covered)
        .map(|(z, covered)| z.rect.is_none() && !covered)
        .collect();
    let bands = banded.iter().filter(|b| **b).count().max(1) as f32;
    let rects = unit_rects(zones);
    let part_frames: Vec<Option<(Frame, PartMap)>> = parts
        .iter()
        .map(|p| {
            let map = if p.is_multi_zone() {
                p.covers(zones)?;
                PartMap::zones(&rects, p.zone_range())
            } else if p.ring {
                let leds = p.leds(zones)?;
                PartMap::Ring { start: leds.start, len: leds.len() }
            } else {
                PartMap::new(p.leds(zones)?, &local[usize::from(p.zone)])
            };
            Some((Frame::new(&p.placement), map))
        })
        .collect();
    let frame = Frame::new(placement);
    let (mut points, mut held) = (Vec::new(), Vec::new());
    let mut band = 0.0;
    for (zi, zone) in zones.iter().enumerate() {
        let len = zone.led_count.min(u16::MAX as usize) as u16;
        for (i, &[lx, ly]) in local[zi].iter().enumerate() {
            let owner = owners[zi][i];
            let part = owner.and_then(|pi| part_frames[usize::from(pi)].as_ref());
            let [x, y] = match part {
                Some((f, map)) => f.place(map.apply(i, [lx, ly], rects[zi])),
                // In the device rectangle: in the zone's rect, or in its band.
                None => frame.place(in_device_box(zone.rect, band, bands, [lx, ly])),
            };
            points.push(LedPoint {
                x,
                y,
                device,
                zone: zi as u16,
                index: i as u16,
                zone_len: len,
            });
            held.push(owner);
        }
        if banded[zi] {
            band += 1.0;
        }
    }
    (points, held)
}

/// A device's LEDs as effects that go round a zone see them (a chase; see
/// [`LedPoint::lap`]): `points` (as [`place_device`] or [`device_space_points`] gives
/// them) with the LEDs of its ring parts (see [`Part::ring`]) counted round their
/// ring, `index` from the ring's first LED and `zone_len` the ring's length.
/// `None` when the device has no ring part.
pub fn round_rings(points: &[LedPoint], zones: &[ZoneInfo], parts: &[Part]) -> Option<Vec<LedPoint>> {
    if !parts.iter().any(|p| p.ring_leds(zones).is_some()) {
        return None;
    }
    let owners = claim(zones, parts);
    let mut out = points.to_vec();
    for l in &mut out {
        let (zone, i) = (usize::from(l.zone), usize::from(l.index));
        let ring = owners
            .get(zone)
            .and_then(|o| o.get(i).copied().flatten())
            .and_then(|pi| parts[usize::from(pi)].ring_leds(zones));
        if let Some(r) = ring {
            l.index = u16::try_from(i - r.start).unwrap_or(u16::MAX);
            l.zone_len = u16::try_from(r.len()).unwrap_or(u16::MAX);
        }
    }
    Some(out)
}

/// LED positions in the device's own space, for per-device effects: the zones in
/// the unit square (in their [`ZoneInfo::rect`], or stacked as bands), as
/// [`device_points`] lays them out in a full-canvas rectangle, ignoring the device's
/// placement, rotation, mirror and parts. So a per-device effect crosses the device
/// once wherever it sits. With something hanging below the device (on a motherboard's
/// headers), the unit square is the box round all of it.
pub fn device_space_points(device: u16, zones: &[ZoneInfo]) -> Vec<LedPoint> {
    let bands = zones.iter().filter(|z| z.rect.is_none()).count().max(1) as f32;
    let [ew, eh] = unit_extent(zones);
    let mut band = 0.0;
    let mut out = Vec::new();
    for (zi, zone) in zones.iter().enumerate() {
        let len = zone.led_count.min(u16::MAX as usize) as u16;
        for (i, p) in zone_points(zone).into_iter().enumerate() {
            let [x, y] = in_device_box(zone.rect, band, bands, p);
            out.push(LedPoint {
                x: x / ew,
                y: y / eh,
                device,
                zone: zi as u16,
                index: i as u16,
                zone_len: len,
            });
        }
        if zone.rect.is_none() {
            band += 1.0;
        }
    }
    out
}

/// The width of a device's own space ([`device_space_points`]) over its height, as
/// it really is: from its placement, which keeps its drawing's proportions on the
/// square canvas, with what hangs below it. 1 for a placement without a size.
pub fn device_aspect(zones: &[ZoneInfo], p: &Placement) -> f32 {
    let [ew, eh] = unit_extent(zones);
    let a = (p.w * ew) / (p.h * eh);
    if a.is_finite() && a > 0.0 { a.clamp(0.05, 20.0) } else { 1.0 }
}

/// A sensible first placement for the `nth` device of a kind, roughly where it sits
/// in a PC (fans along the top, RAM upright, keyboard below the case). Users can
/// move devices afterwards.
pub fn default_placement(kind: crate::device::DeviceKind, nth: usize) -> Placement {
    use crate::device::DeviceKind as K;
    let n = nth as f32;
    let rect = |x: f32, y: f32, w: f32, h: f32, rotation: f32| Placement {
        x: x.clamp(0.0, CANVAS_W - w.min(CANVAS_W)),
        y: y.clamp(0.0, CANVAS_H - h.min(CANVAS_H)),
        w,
        h,
        rotation,
        mirror: false,
    };
    match kind {
        K::Fan => {
            let (col, row) = (nth % 4, nth / 4);
            rect(6.0 + col as f32 * 22.0, 4.0 + row as f32 * 20.0, 16.0, 16.0, 0.0)
        }
        K::Cooler => rect(38.0 + n * 18.0, 30.0, 14.0, 14.0, 0.0),
        K::Memory => rect(52.0 + n * 5.0, 38.0, 22.0, 3.0, 90.0),
        K::Motherboard => rect(8.0, 26.0, 30.0, 26.0, 0.0),
        K::Gpu => rect(8.0, 58.0 + n * 8.0, 60.0, 5.0, 0.0),
        K::LedStrip => rect(4.0, 92.0 - n * 4.0, 92.0, 3.0, 0.0),
        K::Keyboard => rect(10.0, 76.0, 58.0, 14.0, 0.0),
        K::Mouse => rect(74.0 + n * 8.0, 78.0, 6.0, 10.0, 0.0),
        K::Mousepad => rect(72.0, 74.0, 24.0, 18.0, 0.0),
        K::Headset => rect(88.0, 60.0, 8.0, 10.0, 0.0),
        K::Display => rect(20.0 + n * 10.0, 4.0, 60.0, 4.0, 0.0),
        K::Controller | K::PowerSupply | K::Virtual | K::Other => {
            let (col, row) = (nth % 5, nth / 5);
            rect(70.0 + col as f32 * 6.0, 26.0 + row as f32 * 8.0, 5.0, 6.0, 0.0)
        }
    }
}

/// The first placement of the `nth` device of a kind whose drawing is `size_mm`:
/// true relative size at [`crate::products::MM_PER_CANVAS_UNIT`] mm per canvas unit
/// (the canvas is 1.6 m square), at the kind's usual spot (a case on the left, the
/// desk below), kept on the canvas. Memory stands upright, like in a PC.
pub fn default_placement_sized(
    kind: crate::device::DeviceKind,
    nth: usize,
    size_mm: [f32; 2],
) -> Placement {
    use crate::device::DeviceKind as K;
    let unit = crate::products::MM_PER_CANVAS_UNIT;
    let w = (size_mm[0] / unit).clamp(MIN_SIZE, CANVAS_W);
    let h = (size_mm[1] / unit).clamp(MIN_SIZE, CANVAS_H);
    let n = nth as f32;
    let (col, row) = ((nth % 3) as f32, (nth / 3) as f32);
    let (x, y, rotation) = match kind {
        // Down the left side: the AIO (a cooler) takes the spot right of the first.
        K::Fan => (3.0, 3.0 + n * 30.0, 0.0),
        K::Cooler => (30.0 + n * 26.0, 3.0, 0.0),
        K::Motherboard => (30.0, 20.0 + n * 24.0, 0.0),
        // A drawing lying down (one stick's top edge) is turned to stand up; a
        // memory kit is drawn upright already.
        K::Memory => (50.0 + n * 4.0, 24.0, if size_mm[0] > size_mm[1] { 90.0 } else { 0.0 }),
        K::Gpu => (30.0, 44.0 + n * 6.0, 0.0),
        K::LedStrip => (25.0, 52.0 + n * 4.0, 0.0),
        K::Display => (60.0 + n * 4.0, 3.0 + n * 4.0, 0.0),
        K::Keyboard => (36.0, 80.0 + n * 4.0, 0.0),
        K::Mouse => (70.0 + n * 6.0, 80.0, 0.0),
        K::Mousepad => (66.0, 74.0, 0.0),
        K::Headset => (84.0, 56.0, 0.0),
        K::Controller | K::PowerSupply | K::Virtual | K::Other => {
            (80.0 + col * 6.0, 20.0 + row * 6.0, 0.0)
        }
    };
    Placement {
        x: x.clamp(0.0, CANVAS_W - w),
        y: y.clamp(0.0, CANVAS_H - h),
        w,
        h,
        rotation,
        mirror: false,
    }
}

/// A default arrangement for `n` devices: a grid filling the canvas.
pub fn auto_placements(n: usize) -> Vec<Placement> {
    if n == 0 {
        return Vec::new();
    }
    let cols = (n as f32).sqrt().ceil() as usize;
    let rows = n.div_ceil(cols);
    let (cw, ch) = (CANVAS_W / cols as f32, CANVAS_H / rows as f32);
    (0..n)
        .map(|i| {
            let (c, r) = (i % cols, i / cols);
            Placement {
                x: c as f32 * cw + cw * 0.1,
                y: r as f32 * ch + ch * 0.1,
                w: cw * 0.8,
                h: ch * 0.8,
                rotation: 0.0,
                mirror: false,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_devices_own_space_has_its_true_proportions() {
        let p = |w: f32, h: f32| Placement { x: 0.0, y: 0.0, w, h, rotation: 0.0, mirror: false };
        let strip = [ZoneInfo::new("Keys", 10, ZoneLayout::Linear)];
        assert!((device_aspect(&strip, &p(30.0, 10.0)) - 3.0).abs() < 1e-6);
        assert!((device_aspect(&strip, &p(4.0, 8.0)) - 0.5).abs() < 1e-6);
        assert_eq!(device_aspect(&strip, &p(0.0, 0.0)), 1.0);
    }

    /// A tall column turned on its side reaches the canvas edges its outline
    /// touches, not those of its unturned rectangle, and can't be pushed past them.
    #[test]
    fn a_turned_rectangle_is_kept_on_the_canvas_as_drawn() {
        let close = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3;
        // 10 × 40, turned 90°: drawn 40 wide and 10 high, centred where it was.
        // Pushed far right and down, its outline stops at the edges: centre (80, 95).
        assert!(close(keep_on_canvas(500.0, 500.0, 10.0, 40.0, 90.0), (75.0, 75.0)));
        // At the top: the unturned rectangle sticks out (y < 0), the outline doesn't.
        assert!(close(keep_on_canvas(50.0, -100.0, 10.0, 40.0, 90.0), (50.0, -15.0)));
        // Unturned, it is the plain rectangle.
        assert!(close(keep_on_canvas(500.0, -3.0, 10.0, 40.0, 0.0), (90.0, 0.0)));
        // Turned 45°, a 20 × 20 square is drawn about 28.3 wide.
        let (x, _) = keep_on_canvas(-50.0, 40.0, 20.0, 20.0, 45.0);
        assert!((x + 10.0 - 200f32.sqrt()).abs() < 1e-3);
        // An outline larger than the canvas is centred on it.
        assert!(close(keep_on_canvas(0.0, 0.0, 30.0, 100.0, 90.0), (35.0, 0.0)));
    }

    /// A placement covering the whole canvas, so canvas and local positions agree.
    fn full() -> Placement {
        rect(0.0, 0.0, 100.0, 100.0)
    }

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Placement {
        Placement {
            x,
            y,
            w,
            h,
            rotation: 0.0,
            mirror: false,
        }
    }

    #[test]
    fn linear_zone_spans_device() {
        let z = ZoneInfo::new("strip", 4, ZoneLayout::Linear);
        let p = full();
        let pts = device_points(0, &[z], &p);
        assert_eq!(pts.len(), 4);
        assert!((pts[0].x - 0.125).abs() < 1e-5 && (pts[3].x - 0.875).abs() < 1e-5);
        assert!(pts.iter().all(|l| (l.y - 0.5).abs() < 1e-5));
        assert_eq!(pts[3].u(), 1.0);
    }

    #[test]
    fn zones_stack_vertically() {
        let zones = [
            ZoneInfo::new("a", 1, ZoneLayout::Single),
            ZoneInfo::new("b", 1, ZoneLayout::Single),
        ];
        let p = full();
        let pts = device_points(3, &zones, &p);
        assert!(pts[0].y < pts[1].y);
        assert_eq!((pts[1].device, pts[1].zone), (3, 1));
    }

    #[test]
    fn matrix_places_mapped_and_unmapped_leds() {
        let z = ZoneInfo::new(
            "keys",
            3,
            ZoneLayout::Matrix {
                width: 2,
                height: 1,
                map: vec![Some(1), Some(0)],
            },
        );
        let pts = zone_points(&z);
        assert_eq!(pts[0], [0.75, 0.5]);
        assert_eq!(pts[1], [0.25, 0.5]);
        assert_eq!(pts[2][1], 1.0, "unmapped LED goes to the bottom edge");
    }

    #[test]
    fn sized_placements_are_true_to_scale_and_on_the_canvas() {
        use crate::device::DeviceKind as K;
        let fan = default_placement_sized(K::Fan, 0, [120.0, 120.0]);
        assert_eq!((fan.w, fan.h), (7.5, 7.5));
        // A RAM stick's top edge: thin, but true to scale.
        let ram = default_placement_sized(K::Memory, 1, [135.9, 7.7]);
        assert_eq!(ram.rotation, 90.0);
        assert!((ram.w - 8.494).abs() < 1e-3 && (ram.h - 0.481).abs() < 1e-3, "{ram:?}");
        let kit = default_placement_sized(K::Memory, 0, [36.2, 135.9]);
        assert_eq!(kit.rotation, 0.0, "a kit is drawn upright");
        let huge = default_placement_sized(K::LedStrip, 9, [5000.0, 3.0]);
        assert_eq!((huge.x, huge.w, huge.h), (0.0, 100.0, MIN_SIZE));
        for kind in [K::Fan, K::Keyboard, K::Mouse, K::Other, K::Motherboard] {
            for nth in 0..12 {
                let p = default_placement_sized(kind, nth, [446.0, 137.0]);
                assert!(p.x >= 0.0 && p.y >= 0.0 && p.x + p.w <= CANVAS_W + 1e-3 && p.y + p.h <= CANVAS_H + 1e-3);
            }
        }
    }

    #[test]
    fn auto_layout_stays_on_canvas() {
        for n in 1..20 {
            for p in auto_placements(n) {
                assert!(p.x >= 0.0 && p.y >= 0.0);
                assert!(p.x + p.w <= CANVAS_W + 1e-3 && p.y + p.h <= CANVAS_H + 1e-3);
            }
        }
    }

    fn part(zone: u16, start: u16, count: Option<u16>, placement: Placement) -> Part {
        Part {
            zone,
            zones: None,
            start,
            count,
            name: String::new(),
            group: None,
            header: None,
            ring: false,
            link: None,
            placement,
        }
    }

    fn xy(l: &LedPoint) -> [f32; 2] {
        [l.x, l.y]
    }

    fn close(a: [f32; 2], b: [f32; 2]) -> bool {
        (a[0] - b[0]).abs() < 1e-4 && (a[1] - b[1]).abs() < 1e-4
    }

    fn strip(n: usize) -> ZoneInfo {
        ZoneInfo::new("strip", n, ZoneLayout::Linear)
    }

    #[test]
    fn mirror_flips_before_rotation() {
        let zones = [strip(4)];
        let mut p = full();
        p.mirror = true;
        let pts = device_points(0, &zones, &p);
        assert!(close(xy(&pts[0]), [0.875, 0.5]), "first LED on the right");
        assert!(close(xy(&pts[3]), [0.125, 0.5]));
        // Mirrored in the rectangle's own frame, then turned clockwise: the first LED
        // ends up at the bottom instead of the top.
        p.rotation = 90.0;
        let pts = device_points(0, &zones, &p);
        assert!(close(xy(&pts[0]), [0.5, 0.875]), "{:?}", xy(&pts[0]));
        p.mirror = false;
        let pts = device_points(0, &zones, &p);
        assert!(close(xy(&pts[0]), [0.5, 0.125]), "{:?}", xy(&pts[0]));
    }

    #[test]
    fn whole_zone_part_uses_the_zone_layout() {
        let zones = [
            ZoneInfo::new("fan", 8, ZoneLayout::Ring),
            ZoneInfo::new("strip", 4, ZoneLayout::Linear),
        ];
        let parts = [part(0, 0, None, rect(60.0, 60.0, 20.0, 20.0))];
        let (pts, held) = place_device(2, &zones, &full(), &parts);
        assert_eq!(pts.len(), 12, "LED order and count never change");
        assert_eq!(held, [vec![Some(0); 8], vec![None; 4]].concat());
        // The ring sits in the part rectangle: LED 0 at the top, LED 2 on the right.
        assert!(close(xy(&pts[0]), [0.70, 0.61]), "{:?}", xy(&pts[0]));
        assert!(close(xy(&pts[2]), [0.79, 0.70]), "{:?}", xy(&pts[2]));
        // The fan's zone gave up its band: the strip has the whole rectangle.
        assert!(close(xy(&pts[8]), [0.125, 0.5]), "{:?}", xy(&pts[8]));
        assert_eq!((pts[8].device, pts[8].zone, pts[8].index), (2, 1, 0));
        // `start: 0` with the zone's full count is the whole zone too.
        let same = [part(0, 0, Some(8), rect(60.0, 60.0, 20.0, 20.0))];
        assert_eq!(place_device(2, &zones, &full(), &same).0, pts);
    }

    #[test]
    fn run_part_stretches_to_fill_its_rectangle() {
        let zones = [strip(10)];
        let parts = [part(0, 2, Some(4), rect(10.0, 20.0, 40.0, 2.0))];
        let (pts, held) = place_device(0, &zones, &full(), &parts);
        let plain = device_points(0, &zones, &full());
        for i in [0, 1, 6, 9] {
            assert_eq!(held[i], None);
            assert_eq!(pts[i], plain[i], "LEDs outside the part stay put");
        }
        // The run's bounding box spans the part's width; the run has no height, so
        // it stays centred vertically.
        let xs = [0.10, 0.10 + 0.40 / 3.0, 0.10 + 0.80 / 3.0, 0.50];
        for (k, x) in xs.into_iter().enumerate() {
            assert_eq!(held[2 + k], Some(0));
            assert!(close(xy(&pts[2 + k]), [x, 0.21]), "{k}: {:?}", xy(&pts[2 + k]));
        }
        // One LED has no extent at all: the centre of the rectangle.
        let one = [part(0, 9, Some(1), rect(10.0, 20.0, 40.0, 2.0))];
        let (pts, _) = place_device(0, &zones, &full(), &one);
        assert!(close(xy(&pts[9]), [0.30, 0.21]));
    }

    #[test]
    fn parts_claim_leds_in_list_order() {
        let zones = [strip(10)];
        let a = rect(0.0, 0.0, 10.0, 10.0);
        let b = rect(50.0, 50.0, 40.0, 10.0);
        let parts = [part(0, 0, Some(6), a), part(0, 0, None, b)];
        let (pts, held) = place_device(0, &zones, &rect(0.0, 90.0, 100.0, 10.0), &parts);
        assert_eq!(held, [vec![Some(0); 6], vec![Some(1); 4]].concat());
        // The second part covers the whole zone, so its LEDs keep their place in
        // the zone's layout inside its rectangle; the claimed ones are simply missing.
        assert!(close(xy(&pts[6]), [0.5 + 0.4 * 0.65, 0.55]), "{:?}", xy(&pts[6]));
        assert!(pts[..6].iter().all(|l| l.x <= 0.1 && l.y <= 0.1));
    }

    #[test]
    fn parts_that_do_not_fit_are_ignored() {
        let zones = [strip(10)];
        let r = rect(50.0, 50.0, 10.0, 10.0);
        let parts = [
            part(1, 0, None, r), // no such zone
            part(0, 8, Some(5), r), // runs past the end
            part(0, 10, None, r), // starts at the end
            part(0, 3, Some(0), r), // empty
        ];
        let (pts, held) = place_device(0, &zones, &full(), &parts);
        assert_eq!(pts, device_points(0, &zones, &full()));
        assert!(held.iter().all(Option::is_none));
        // Once the zone grows back, the part that ran past the end applies again.
        let (_, held) = place_device(0, &[strip(13)], &full(), &parts);
        assert_eq!(held[8..13], [Some(1); 5]);
    }

    #[test]
    fn covered_zones_give_up_their_band() {
        let zones = [
            ZoneInfo::new("a", 1, ZoneLayout::Single),
            ZoneInfo::new("b", 2, ZoneLayout::Linear),
            ZoneInfo::new("c", 1, ZoneLayout::Single),
        ];
        let plain = device_points(0, &zones, &full());
        assert!((plain[0].y - 1.0 / 6.0).abs() < 1e-5 && (plain[3].y - 5.0 / 6.0).abs() < 1e-5);
        // Two parts covering zone b between them: a and c share the rectangle.
        let r = rect(80.0, 80.0, 10.0, 10.0);
        let parts = [part(1, 0, Some(1), r), part(1, 1, None, r)];
        let (pts, _) = place_device(0, &zones, &full(), &parts);
        assert!((pts[0].y - 0.25).abs() < 1e-5, "{}", pts[0].y);
        assert!((pts[3].y - 0.75).abs() < 1e-5, "{}", pts[3].y);
        // A zone only partly in parts keeps its band.
        let (pts, _) = place_device(0, &zones, &full(), &parts[..1]);
        assert!((pts[2].y - 0.5).abs() < 1e-5 && (pts[3].y - 5.0 / 6.0).abs() < 1e-5);
    }

    #[test]
    fn a_device_entirely_in_parts_has_an_empty_rectangle() {
        let zones = [strip(4), ZoneInfo::new("fan", 6, ZoneLayout::Ring)];
        let parts = [
            part(0, 0, None, rect(70.0, 0.0, 30.0, 4.0)),
            part(1, 0, None, rect(70.0, 50.0, 20.0, 20.0)),
        ];
        let (pts, held) = place_device(0, &zones, &rect(0.0, 0.0, 20.0, 20.0), &parts);
        assert!(held.iter().all(Option::is_some));
        assert!(pts.iter().all(|l| l.x >= 0.7), "nothing left in the device rectangle");
    }

    #[test]
    fn part_mirror_and_rotation_turn_around_the_part_centre() {
        let zones = [strip(4)];
        let mut r = rect(20.0, 40.0, 40.0, 20.0);
        r.mirror = true;
        let parts = [part(0, 0, None, r)];
        let (pts, _) = place_device(0, &zones, &rect(0.0, 0.0, 5.0, 5.0), &parts);
        assert!(close(xy(&pts[0]), [0.55, 0.50]), "{:?}", xy(&pts[0]));
        r.mirror = false;
        r.rotation = 180.0;
        let parts = [part(0, 0, None, r)];
        let (rotated, _) = place_device(0, &zones, &rect(0.0, 0.0, 5.0, 5.0), &parts);
        assert!(close(xy(&rotated[0]), [0.55, 0.50]), "{:?}", xy(&rotated[0]));
    }

    #[test]
    fn device_space_ignores_placement_mirror_and_parts() {
        let zones = [strip(4), ZoneInfo::new("fan", 8, ZoneLayout::Ring)];
        let local = device_space_points(5, &zones);
        let canvas = device_points(5, &zones, &full());
        assert_eq!(local.len(), canvas.len());
        for (l, c) in local.iter().zip(&canvas) {
            assert!(close(xy(l), xy(c)), "as laid out in a full-canvas rectangle");
            let ids = |p: &LedPoint| (p.device, p.zone, p.index, p.zone_len);
            assert_eq!(ids(l), ids(c));
        }
        assert!(close(xy(&local[0]), [0.125, 0.25]) && close(xy(&local[3]), [0.875, 0.25]));
    }

    #[test]
    fn zone_rects_place_zones_and_the_others_share_bands() {
        let zones = [
            ZoneInfo::new("a", 2, ZoneLayout::Linear),
            ZoneInfo::new("logo", 1, ZoneLayout::Single).with_rect([0.6, 0.1, 0.2, 0.4]),
            ZoneInfo::new("c", 1, ZoneLayout::Single),
        ];
        let pts = device_points(0, &zones, &full());
        // The logo sits at the centre of its rect; a and c share the box as two bands.
        assert!(close(xy(&pts[2]), [0.7, 0.3]), "{:?}", xy(&pts[2]));
        assert!(close(xy(&pts[0]), [0.25, 0.25]) && close(xy(&pts[1]), [0.75, 0.25]));
        assert!(close(xy(&pts[3]), [0.5, 0.75]), "{:?}", xy(&pts[3]));
        // Device space agrees, and so does a device rectangle anywhere else.
        let local = device_space_points(0, &zones);
        for (l, c) in local.iter().zip(&pts) {
            assert!(close(xy(l), xy(c)));
        }
        let moved = device_points(0, &zones, &rect(10.0, 20.0, 40.0, 20.0));
        assert!(close(xy(&moved[2]), [0.10 + 0.7 * 0.40, 0.20 + 0.3 * 0.20]), "{:?}", xy(&moved[2]));
        // Only zones with rects: no bands at all; points stay in the box.
        let only = [
            ZoneInfo::new("top", 2, ZoneLayout::Linear).with_rect([0.0, 0.0, 1.0, 0.5]),
            ZoneInfo::new("odd", 1, ZoneLayout::Single).with_rect([0.9, 0.9, 0.5, 0.5]),
        ];
        let local = device_space_points(0, &only);
        assert!(close(xy(&local[0]), [0.25, 0.25]) && close(xy(&local[1]), [0.75, 0.25]));
        assert!(close(xy(&local[2]), [1.0, 1.0]), "clamped into the box: {:?}", xy(&local[2]));
    }

    #[test]
    fn a_zone_below_its_device_stays_there() {
        // A board 10 × 10 at (20, 20) with a strip hanging below it.
        let zones = [
            ZoneInfo::new("board", 1, ZoneLayout::Single).with_rect([0.0, 0.0, 1.0, 1.0]),
            ZoneInfo::new("strip", 2, ZoneLayout::Linear).with_rect([0.0, 1.2, 1.0, 0.8]),
            ZoneInfo::new("empty", 0, ZoneLayout::Linear).with_rect([0.0, 3.0, 1.0, 0.5]),
        ];
        let device = rect(20.0, 20.0, 10.0, 10.0);
        let pts = device_points(0, &zones, &device);
        assert!(close(xy(&pts[0]), [0.25, 0.25]) && close(xy(&pts[1]), [0.225, 0.36]), "{:?}", xy(&pts[1]));
        // In its own space the box round both is the unit square: effects cross all of it.
        let local = device_space_points(0, &zones);
        assert!(close(xy(&local[0]), [0.5, 0.25]) && close(xy(&local[1]), [0.25, 0.8]), "{:?}", xy(&local[1]));
        // A part of it made where it hangs shows it exactly there.
        let at = zones_placement(&zones, 1..2, &device);
        assert!((at.y - 32.0).abs() < 1e-4 && (at.h - 8.0).abs() < 1e-4, "{at:?}");
        let (on_own, held) = place_device(0, &zones, &device, &[Part::of_zones(1..2, "", at)]);
        assert_eq!(held, [None, Some(0), Some(0)]);
        for (a, b) in on_own.iter().zip(&pts) {
            assert!(close(xy(a), xy(b)));
        }
    }

    #[test]
    fn parts_ignore_zone_rects() {
        let zones = [
            ZoneInfo::new("fan", 4, ZoneLayout::Ring).with_rect([0.0, 0.0, 0.5, 0.5]),
            ZoneInfo::new("strip", 2, ZoneLayout::Linear),
        ];
        // A whole-zone part lays the zone out in the part rectangle, as without a rect.
        let parts = [part(0, 0, None, rect(60.0, 60.0, 20.0, 20.0))];
        let (pts, held) = place_device(0, &zones, &full(), &parts);
        let plain = [ZoneInfo::new("fan", 4, ZoneLayout::Ring), zones[1].clone()];
        let (expected, _) = place_device(0, &plain, &full(), &parts);
        assert_eq!(pts[..4], expected[..4]);
        assert_eq!(held[..4], [Some(0); 4]);
        // The strip, the only zone without a rect, has the whole box.
        assert!(close(xy(&pts[4]), [0.25, 0.5]) && close(xy(&pts[5]), [0.75, 0.5]));
        // A run part stretches the run's zone-layout positions, whatever the rect.
        let run = [part(0, 1, Some(2), rect(0.0, 90.0, 100.0, 10.0))];
        let (with_rect, _) = place_device(0, &zones, &full(), &run);
        let (without, _) = place_device(0, &plain, &full(), &run);
        assert_eq!(with_rect[1..3], without[1..3]);
    }

    /// Two rows of two fans, like a hub with fans on two ports: zones in rects.
    fn two_rows() -> Vec<ZoneInfo> {
        let fan = |x: f32, y: f32| ZoneInfo::new("fan", 4, ZoneLayout::Ring).with_rect([x, y, 0.5, 0.4]);
        vec![fan(0.0, 0.0), fan(0.5, 0.0), fan(0.0, 0.6), fan(0.5, 0.6)]
    }

    #[test]
    fn a_part_of_several_zones_keeps_them_as_they_sit() {
        let zones = two_rows();
        let device = rect(0.0, 0.0, 100.0, 100.0);
        // The bottom row on its own, in a rectangle just as wide and half as high.
        let row = Part::of_zones(2..4, "Port 2", rect(0.0, 0.0, 100.0, 40.0));
        assert_eq!((row.zone, row.zones, row.zone_range()), (2, Some(2), 2..4));
        let (pts, held) = place_device(0, &zones, &device, std::slice::from_ref(&row));
        assert_eq!(held, [vec![None; 8], vec![Some(0); 8]].concat());
        let plain = device_points(0, &zones, &device);
        // The row moved up by 60 % of the canvas; nothing else changed.
        for i in 8..16 {
            assert!(close(xy(&pts[i]), [plain[i].x, plain[i].y - 0.6]), "{i}: {:?} vs {:?}", xy(&pts[i]), xy(&plain[i]));
        }
        assert_eq!(pts[..8], plain[..8]);
        // A zone the device doesn't have (now) makes the whole part wait.
        let (_, held) = place_device(0, &zones[..3], &device, &[row]);
        assert!(held.iter().all(Option::is_none));
    }

    #[test]
    fn splitting_into_rows_moves_nothing() {
        let zones = two_rows();
        for device in [
            rect(10.0, 20.0, 40.0, 30.0),
            Placement { rotation: 90.0, ..rect(30.0, 30.0, 40.0, 20.0) },
            Placement { mirror: true, rotation: 30.0, ..rect(20.0, 10.0, 50.0, 40.0) },
        ] {
            let parts = [
                Part::of_zones(0..2, "Top", zones_placement(&zones, 0..2, &device)),
                Part::of_zones(2..4, "Bottom", zones_placement(&zones, 2..4, &device)),
            ];
            let (split, held) = place_device(0, &zones, &device, &parts);
            assert!(held.iter().all(Option::is_some));
            let whole = device_points(0, &zones, &device);
            for (a, b) in split.iter().zip(&whole) {
                assert!(close(xy(a), xy(b)), "{device:?}: {:?} vs {:?}", xy(a), xy(b));
            }
        }
    }

    #[test]
    fn group_parts_follow_their_group() {
        use crate::products::ZoneGroup;
        let g = |name: &str, zone, zones| ZoneGroup { name: name.into(), zone, zones };
        let mut row = Part::of_zones(0..3, "Port 2", rect(0.0, 0.0, 30.0, 10.0));
        row.group = Some("Port 2".into());
        // Port 1 grew from 3 to 4 fans: port 2's row starts one zone later now.
        let r = row.resolved(&[g("Port 1", 0, 4), g("Port 2", 4, 3)]);
        assert_eq!((r.zone, r.zones), (4, Some(3)));
        assert_eq!(r.placement, row.placement);
        // Down to one fan: a part of that one zone.
        let r = row.resolved(&[g("Port 1", 0, 4), g("Port 2", 4, 1)]);
        assert_eq!((r.zone, r.zones), (4, None));
        // Gone: no zone, so the layout ignores it, but it is kept.
        let r = row.resolved(&[g("Port 1", 0, 4)]);
        assert!(r.covers(&[strip(4)]).is_none());
        // Parts without a group stay as they are.
        let plain = part(1, 2, Some(3), full());
        assert_eq!(plain.resolved(&[g("Port 1", 0, 4)]), plain);
    }

    #[test]
    fn placements_follow_their_drawing_without_stretching() {
        // A hub placed with one row of three fans (366 × 120 mm at true size) that
        // got a second row: 366 × 264 mm. The width keeps its scale; it grows down.
        let one_row = rect(10.0, 20.0, 366.0 / 16.0, 120.0 / 16.0);
        let two_rows = refit(&one_row, [366.0, 264.0], Some([366.0, 120.0])).unwrap();
        assert!((two_rows.h - 264.0 / 16.0).abs() < 1e-4 && two_rows.w == one_row.w);
        assert_eq!((two_rows.x, two_rows.y), (10.0, 20.0), "the top-left corner stays");
        // Its size unchanged: nothing to do, whatever the user made of it.
        let squashed = rect(10.0, 20.0, 40.0, 3.0);
        assert_eq!(refit(&squashed, [366.0, 264.0], Some([366.0, 264.0])), None);
        // A size the user chose (twice as big) is kept on each axis.
        let big = rect(0.0, 0.0, 2.0 * 366.0 / 16.0, 2.0 * 120.0 / 16.0);
        let r = refit(&big, [366.0, 264.0], Some([366.0, 120.0])).unwrap();
        assert!((r.h - 2.0 * 264.0 / 16.0).abs() < 1e-4);
        // Saved before sizes were kept: a hub stretched to one row's height is
        // refitted at its width's scale (the one near true size)...
        let r = refit(&one_row, [366.0, 552.0], None).unwrap();
        assert!((r.w - one_row.w).abs() < 1e-4 && (r.h - 552.0 / 16.0).abs() < 1e-4);
        // ... an AIO that lost its fan row, at its height's scale ...
        let wide = rect(5.0, 5.0, 366.0 / 16.0, 200.0 / 16.0);
        let r = refit(&wide, [120.0, 200.0], None).unwrap();
        assert!((r.w - 120.0 / 16.0).abs() < 1e-4 && (r.h - wide.h).abs() < 1e-4);
        // ... and right proportions are left alone.
        assert_eq!(refit(&rect(1.0, 1.0, 30.0, 10.0), [300.0, 100.0], None), None);
        // A rotated device keeps its centre.
        let ram = Placement { rotation: 90.0, ..rect(50.0, 40.0, 10.0, 4.0) };
        let r = refit(&ram, [160.0, 32.0], None).unwrap();
        assert!(((r.x + r.w / 2.0) - 55.0).abs() < 1e-4 && ((r.y + r.h / 2.0) - 42.0).abs() < 1e-4);
    }

    #[test]
    fn parts_of_several_zones_read_and_write_json() {
        let p: Part = serde_json::from_str(r#"{"zone": 2, "zones": 2, "x": 1, "y": 2, "w": 3, "h": 4}"#).unwrap();
        assert!(p.is_multi_zone());
        assert_eq!(serde_json::to_value(&p).unwrap()["zones"], 2);
        let one: Part = serde_json::from_str(r#"{"zone": 2, "x": 1, "y": 2, "w": 3, "h": 4}"#).unwrap();
        assert!(serde_json::to_value(&one).unwrap().get("zones").is_none(), "left out for one zone");
        assert_eq!(Part::of_zones(3..4, "", one.placement).zones, None, "one zone is a plain part");
    }

    #[test]
    fn zone_rects_are_optional_in_json() {
        let z = ZoneInfo::new("a", 1, ZoneLayout::Single);
        let v = serde_json::to_value(&z).unwrap();
        assert!(v.get("rect").is_none(), "left out when unset: {v}");
        let back: ZoneInfo = serde_json::from_value(v).unwrap();
        assert_eq!(back.rect, None);
        let z = z.with_rect([0.0, 0.5, 1.0, 0.5]);
        let v = serde_json::to_value(&z).unwrap();
        assert_eq!(v["rect"], serde_json::json!([0.0, 0.5, 1.0, 0.5]));
        assert_eq!(serde_json::from_value::<ZoneInfo>(v).unwrap(), z);
    }

    #[test]
    fn runs_of_an_argb_chain_can_be_rings() {
        // Two fans of 8 LEDs chained on one header (a plain row of 16 LEDs), each
        // placed as a ring of its own; then 4 LEDs of a strip.
        let zones = [strip(20)];
        let fan = |start: u16, x: f32| Part { ring: true, ..part(0, start, Some(8), rect(x, 10.0, 20.0, 20.0)) };
        let parts = [fan(0, 10.0), fan(8, 50.0)];
        let (pts, held) = place_device(0, &zones, &full(), &parts);
        assert_eq!(held, [vec![Some(0); 8], vec![Some(1); 8], vec![None; 4]].concat());
        // Round each rectangle: the first LED at the top, the third on the right.
        assert!(close(xy(&pts[0]), [0.20, 0.11]), "{:?}", xy(&pts[0]));
        assert!(close(xy(&pts[2]), [0.29, 0.20]), "{:?}", xy(&pts[2]));
        assert!(close(xy(&pts[8]), [0.60, 0.11]), "{:?}", xy(&pts[8]));
        assert!(close(xy(&pts[12]), [0.60, 0.29]), "the fifth at the bottom: {:?}", xy(&pts[12]));
        // Effects that go round a zone go round each fan instead.
        let round = round_rings(&pts, &zones, &parts).unwrap();
        let laps = |r: std::ops::Range<usize>| round[r].iter().map(|l| (l.index, l.zone_len)).collect::<Vec<_>>();
        assert_eq!(laps(0..8), (0..8).map(|i| (i, 8)).collect::<Vec<_>>());
        assert_eq!(laps(8..16), (0..8).map(|i| (i, 8)).collect::<Vec<_>>());
        assert_eq!(laps(16..20), (16..20).map(|i| (i, 20)).collect::<Vec<_>>(), "the strip is the zone");
        assert_eq!(round_rings(&pts, &zones, &[part(0, 0, Some(8), full())]), None, "no ring part");
        // Saved only when set.
        assert_eq!(serde_json::to_value(&parts[0]).unwrap()["ring"], true);
        assert!(serde_json::to_value(part(0, 0, None, full())).unwrap().get("ring").is_none());
        let back: Part = serde_json::from_value(serde_json::to_value(&parts[1]).unwrap()).unwrap();
        assert_eq!(back, parts[1]);
        // A whole zone can be a ring too; a part of several zones can't.
        let whole = [Part { ring: true, ..part(0, 0, None, rect(0.0, 0.0, 10.0, 10.0)) }];
        let (pts, _) = place_device(0, &[strip(4)], &full(), &whole);
        assert!(close(xy(&pts[1]), [0.095, 0.05]), "{:?}", xy(&pts[1]));
        let rows = Part { ring: true, ..Part::of_zones(0..2, "Row", full()) };
        assert_eq!(rows.ring_leds(&two_rows()), None);
    }

    #[test]
    fn placements_and_parts_read_old_and_flat_json() {
        let old: Placement = serde_json::from_str(r#"{"x": 1, "y": 2, "w": 3, "h": 4}"#).unwrap();
        assert_eq!((old.rotation, old.mirror), (0.0, false));
        let p: Part = serde_json::from_str(
            r#"{"zone": 1, "x": 10, "y": 20, "w": 30, "h": 4, "mirror": true}"#,
        )
        .unwrap();
        assert_eq!((p.zone, p.start, p.count, p.name.as_str()), (1, 0, None, ""));
        assert!(p.placement.mirror && p.placement.w == 30.0);
        let json = serde_json::to_value(&p).unwrap();
        assert_eq!(json["x"], 10.0, "the placement is flattened into the part");
        assert_eq!(json["count"], serde_json::Value::Null);
        assert_eq!(serde_json::from_value::<Part>(json).unwrap(), p);
    }
}
