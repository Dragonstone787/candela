//! A product's drawing: `drawings/<name>.json`, named in `maker.json`. It says where on the
//! product every LED sits, so that Candela shows the light where it is, and effects run
//! across the product as it is built.
//!
//! ```json
//! { "size_mm": [120, 60],
//!   "picture": "pictures/hub.webp",
//!   "paths": [{ "role": "body", "d": "M0 0H120V60H0Z" }],
//!   "zones": [{ "along": [[10, 50], [110, 50]] }, { "ring": [60, 25, 15] }] }
//! ```

use crate::manifest::check_text;
use candela_core::layout::zone_points;
use candela_core::products::{LedShape, LedSpec, Model, ModelBuilder, PathRole, ProductRef, ScreenSpot, ZoneSpec};
use candela_core::ZoneInfo;
use serde::Deserialize;

const MAX_PATHS: usize = 200;
/// Characters of all paths together.
const MAX_PATH_TEXT: usize = 256 << 10;
const MAX_MM: f32 = 3000.0;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DrawingFile {
    /// Width and height of the product.
    size_mm: [f32; 2],
    /// A photo from the front that shows just the product, edge to edge.
    #[serde(default)]
    pub picture: Option<String>,
    #[serde(default)]
    paths: Vec<Line>,
    /// Where the LEDs of each zone are, in the zones' order.
    #[serde(default)]
    zones: Vec<Place>,
    /// Where the picture of its screen goes: left, top, width, height.
    #[serde(default)]
    screen: Option<[f32; 4]>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Line {
    role: PathRole,
    /// Path data as in SVG, in millimetres.
    d: String,
    /// 1 shows always, 3 only on a large drawing.
    #[serde(default = "one")]
    detail: u8,
    #[serde(default)]
    zone: Option<u16>,
}

fn one() -> u8 {
    1
}

/// The LEDs of a zone: one of `leds`, `along`, `ring` and `within`.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Place {
    /// The middle of each one.
    leds: Option<Vec<[f32; 2]>>,
    /// Evenly along a line through these points, however many there are.
    along: Option<Vec<[f32; 2]>>,
    /// On a circle (middle, radius), the first one at the top, clockwise.
    ring: Option<[f32; 3]>,
    /// In a rectangle, as the zone's own layout has them.
    within: Option<[f32; 4]>,
    /// The size of one LED.
    size: Option<[f32; 2]>,
    shape: Option<LedShape>,
}

impl Place {
    fn check(&self, size: [f32; 2]) -> Result<(), String> {
        let ways = [self.leds.is_some(), self.along.is_some(), self.ring.is_some(), self.within.is_some()];
        if ways.iter().filter(|w| **w).count() != 1 {
            return Err("one of leds, along, ring and within".into());
        }
        let on = |p: &[f32; 2]| (0.0..=size[0]).contains(&p[0]) && (0.0..=size[1]).contains(&p[1]);
        let fits = match self {
            Self { leds: Some(points), .. } => points.iter().all(on),
            Self { along: Some(points), .. } => (2..=500).contains(&points.len()) && points.iter().all(on),
            Self { ring: Some([x, y, r]), .. } => *r > 0.0 && on(&[x - r, y - r]) && on(&[x + r, y + r]),
            Self { within: Some([x, y, w, h]), .. } => *w > 0.0 && *h > 0.0 && on(&[*x, *y]) && on(&[x + w, y + h]),
            _ => false,
        };
        let sized = self.size.is_none_or(|s| s.iter().all(|v| (0.2..=500.0).contains(v)));
        if fits && sized { Ok(()) } else { Err("its LEDs have to be on the product (size_mm)".into()) }
    }

    /// The middle of each of the zone's LEDs.
    fn points(&self, zone: &ZoneInfo) -> Vec<[f32; 2]> {
        let n = zone.led_count;
        if let Some(points) = &self.leds {
            // (More LEDs than the drawing knows sit on the last one.)
            let mut points = points.clone();
            points.resize(n, points.last().copied().unwrap_or_default());
            return points;
        }
        if let Some(line) = &self.along {
            return spread(line, n);
        }
        let [x, y, w, h] = match (self.ring, self.within) {
            (Some([x, y, r]), _) => {
                let point = |i: usize| {
                    let (sin, cos) = (i as f32 / n as f32 * std::f32::consts::TAU).sin_cos();
                    [x + r * sin, y - r * cos]
                };
                return (0..n).map(point).collect();
            }
            (None, within) => within.unwrap_or_default(),
        };
        zone_points(zone).into_iter().map(|[u, v]| [x + u * w, y + v * h]).collect()
    }
}

/// `n` points evenly along the line through `line`, half a step from its ends.
fn spread(line: &[[f32; 2]], n: usize) -> Vec<[f32; 2]> {
    let long = |a: [f32; 2], b: [f32; 2]| (b[0] - a[0]).hypot(b[1] - a[1]);
    let total: f32 = line.windows(2).map(|w| long(w[0], w[1])).sum();
    let mut out = Vec::with_capacity(n);
    let (mut piece, mut before) = (0, 0.0);
    for i in 0..n {
        let at = (i as f32 + 0.5) / n as f32 * total;
        while piece + 2 < line.len() && before + long(line[piece], line[piece + 1]) < at {
            before += long(line[piece], line[piece + 1]);
            piece += 1;
        }
        let (a, b) = (line[piece], line[piece + 1]);
        let k = ((at - before) / long(a, b).max(1e-3)).clamp(0.0, 1.0);
        out.push([a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k]);
    }
    out
}

/// The size of LEDs that has none: a little less than the distance between two of them.
fn usual(points: &[[f32; 2]]) -> f32 {
    let nearest = points.windows(2).map(|w| (w[0][0] - w[1][0]).hypot(w[0][1] - w[1][1])).filter(|d| *d > 0.01);
    (nearest.fold(f32::INFINITY, f32::min) * 0.6).clamp(1.5, 8.0)
}

impl DrawingFile {
    pub fn read(json: &[u8]) -> Result<Self, String> {
        let d: Self = serde_json::from_slice(json).map_err(|e| e.to_string())?;
        d.check()?;
        Ok(d)
    }

    fn check(&self) -> Result<(), String> {
        if !self.size_mm.iter().all(|v| (1.0..=MAX_MM).contains(v)) {
            return Err(format!("size_mm: 1 to {MAX_MM} mm"));
        }
        let text: usize = self.paths.iter().map(|p| p.d.len()).sum();
        if self.paths.len() > MAX_PATHS || text > MAX_PATH_TEXT {
            return Err(format!("at most {MAX_PATHS} paths with {} KB together", MAX_PATH_TEXT >> 10));
        }
        for p in &self.paths {
            let drawn = p.d.bytes().all(|b| b.is_ascii_digit() || b"MmLlHhVvCcSsQqTtAaZz .,-+eE".contains(&b));
            if !drawn || !p.d.starts_with(['M', 'm']) || !(1..=3).contains(&p.detail) {
                let start = p.d.chars().take(20).collect::<String>();
                return Err(format!("path {start:?}: path data as in SVG, and detail from 1 to 3"));
            }
        }
        for (i, z) in self.zones.iter().enumerate() {
            z.check(self.size_mm).map_err(|e| format!("zone {}: {e}", i + 1))?;
        }
        if let Some([x, y, w, h]) = self.screen
            && !(x >= 0.0 && y >= 0.0 && w > 0.0 && h > 0.0 && x + w <= self.size_mm[0] && y + h <= self.size_mm[1])
        {
            return Err("screen: a place on the product".into());
        }
        if let Some(p) = &self.picture {
            check_text("picture", p, 80, true)?;
        }
        Ok(())
    }

    /// The zones where the drawing has them, and the drawing itself. `picture`: the address
    /// of its photo; `screen`: the beginning of the id of its screen.
    pub fn model(&self, zones: &[ZoneInfo], product: ProductRef, picture: Option<String>, screen: Option<String>) -> Model {
        let mut b = ModelBuilder::new(&product.id, self.size_mm);
        b.product_ref(product, true).picture(picture);
        for p in &self.paths {
            match p.zone {
                Some(z) => b.zone_path(z.into(), p.role, p.detail, p.d.clone()),
                None => b.path(p.role, p.detail, p.d.clone()),
            };
        }
        // Zones the drawing says nothing about lie over the whole product.
        let whole = Place { within: Some([0.0, 0.0, self.size_mm[0], self.size_mm[1]]), ..Place::default() };
        for (i, zone) in zones.iter().enumerate() {
            let place = self.zones.get(i).unwrap_or(&whole);
            let points = place.points(zone);
            let one = usual(&points);
            let [w, h] = place.size.unwrap_or([one, one]);
            let shape = place.shape.unwrap_or(LedShape::Dot);
            let leds: Vec<LedSpec> = points.iter().map(|[x, y]| LedSpec { w, h, shape, ..LedSpec::dot(*x, *y, w) }).collect();
            let edge = |at: usize, f: fn(f32, f32) -> f32, start: f32| points.iter().map(|p| p[at]).fold(start, f);
            let (x0, y0) = (edge(0, f32::min, f32::INFINITY), edge(1, f32::min, f32::INFINITY));
            let (x1, y1) = (edge(0, f32::max, 0.0), edge(1, f32::max, 0.0));
            let rect = place.within.unwrap_or(if points.is_empty() {
                [0.0; 4]
            } else {
                [(x0 - w / 2.0).max(0.0), (y0 - h / 2.0).max(0.0), x1 - x0 + w, y1 - y0 + h]
            });
            let mut spec = ZoneSpec::new(zone.name.clone(), rect, leds).names(zone.led_names.clone());
            spec.resizable = zone.resizable;
            b.zone(spec);
        }
        if let Some(rect_mm) = self.screen {
            b.screen(ScreenSpot { lcd: None, rect_mm, lcd_match: screen, pairs_with: Vec::new() });
        }
        b.build()
    }

    /// Whether the drawing fits the zones the module described: a note for its maker.
    pub fn trouble(&self, zones: &[ZoneInfo]) -> Option<String> {
        if self.zones.len() != zones.len() {
            return Some(format!("the drawing has {} zones, the module describes {}", self.zones.len(), zones.len()));
        }
        self.zones.iter().zip(zones).find_map(|(p, z)| {
            let drawn = p.leds.as_ref()?.len();
            let odd = z.led_count != drawn || z.resizable.is_some();
            odd.then(|| format!("zone {:?}: the drawing has {drawn} LEDs, the module describes {}", z.name, z.led_count))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use candela_core::ZoneLayout;
    use serde_json::{Value, json};

    fn read(v: &Value) -> Result<DrawingFile, String> {
        DrawingFile::read(v.to_string().as_bytes())
    }

    fn product() -> ProductRef {
        ProductRef { id: "maker.example.hub".into(), name: "Hub".into(), vendor: Some("Example".into()), variant: None }
    }

    #[test]
    fn leds_sit_where_the_drawing_has_them() {
        let d = read(&json!({
            "size_mm": [100, 50],
            "picture": "pictures/hub.webp",
            "paths": [{ "role": "body", "d": "M0 0H100V50H0Z" }, { "role": "diffuser", "d": "M10 40H90", "zone": 0 }],
            "zones": [{ "along": [[10, 40], [90, 40]], "shape": "rect", "size": [5, 2] }, { "ring": [50, 20, 10] },
                      { "leds": [[1, 1], [2, 1]] }, { "within": [60, 10, 20, 10] }],
            "screen": [40, 5, 20, 20]
        }))
        .unwrap();
        let zones = [
            ZoneInfo::new("Strip", 4, ZoneLayout::Linear).resizable(1, 9),
            ZoneInfo::new("Ring", 4, ZoneLayout::Ring),
            ZoneInfo::new("Two", 2, ZoneLayout::Linear),
            ZoneInfo::new("Keys", 4, ZoneLayout::Matrix { width: 2, height: 2, map: (0..4).map(Some).collect() }),
        ];
        assert_eq!(d.trouble(&zones), None);
        let m = d.model(&zones, product(), Some("/hub.webp".into()), Some("maker_example:1".into()));
        let at: Vec<[f32; 2]> = m.drawing.leds.iter().map(|l| [l.x, l.y]).collect();
        assert_eq!(at[..4], [[20.0, 40.0], [40.0, 40.0], [60.0, 40.0], [80.0, 40.0]]);
        assert_eq!(at[4..8], [[50.0, 10.0], [60.0, 20.0], [50.0, 30.0], [40.0, 20.0]]);
        assert_eq!(at[8..10], [[1.0, 1.0], [2.0, 1.0]]);
        assert_eq!(at[10..], [[65.0, 12.5], [75.0, 12.5], [65.0, 17.5], [75.0, 17.5]]);
        assert_eq!(m.zones[0].resizable, Some([1, 9]));
        assert_eq!(m.drawing.picture.as_deref(), Some("/hub.webp"));
        assert_eq!(m.drawing.paths[1].zone, Some(0));
        assert!(m.drawing.exact && m.drawing.screen.is_some());
        // Another number of LEDs keeps to the line; a zone more than the drawing has lies over all of it.
        let more = [ZoneInfo::new("Strip", 2, ZoneLayout::Linear)];
        assert_eq!(d.model(&more, product(), None, None).drawing.leds[1].x, 70.0);
        assert!(d.trouble(&more).is_some());
    }

    #[test]
    fn a_line_with_corners_is_followed() {
        let p = spread(&[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]], 4);
        assert_eq!(p, [[2.5, 0.0], [7.5, 0.0], [10.0, 2.5], [10.0, 7.5]]);
        assert_eq!(spread(&[[1.0, 1.0], [1.0, 1.0]], 2).len(), 2);
    }

    #[test]
    fn mistakes_are_said() {
        for (bad, why) in [
            (json!({ "size_mm": [0, 5] }), "size_mm"),
            (json!({ "size_mm": [50, 50], "zones": [{}] }), "zone 1"),
            (json!({ "size_mm": [50, 50], "zones": [{ "leds": [[60, 1]] }] }), "on the product"),
            (json!({ "size_mm": [50, 50], "zones": [{ "leds": [], "ring": [5, 5, 5] }] }), "one of"),
            (json!({ "size_mm": [50, 50], "paths": [{ "role": "body", "d": "url(#x)" }] }), "path"),
            (json!({ "size_mm": [50, 50], "screen": [40, 40, 20, 20] }), "screen"),
            (json!({ "size_mm": [50, 50], "script": "x" }), "script"),
        ] {
            assert!(read(&bad).unwrap_err().contains(why), "{bad}");
        }
    }
}
