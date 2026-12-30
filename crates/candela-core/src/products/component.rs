//! Components: the LED layouts of parts that attach to a controller Candela already
//! speaks to (a fan of a Lian Li wireless cluster, ...), as JSON files users can
//! make, share and import (`candela.component/1`).
//!
//! A component is a box (`size_mm`) with groups of LEDs in wire order: each group
//! is a ring, an arc, a line or a list of points, in millimetres from the box's
//! top-left corner. The first LED of the first group is the first LED on the wire.
//! Angles are degrees clockwise from 12 o'clock. `fits` says where it can be used
//! ([`Fit`]); a controller asks the [`registry`] for the component of a slot, so a
//! new fan on a known controller needs a component, not a new version of Candela.
//!
//! ```json
//! { "format": "candela.component/1", "id": "user.my_fan",
//!   "name": "My fan", "vendor": "Lian Li", "kind": "fan",
//!   "size_mm": [120, 120],
//!   "groups": [
//!     { "name": "Hub ring", "shape": "ring", "count": 8, "center": [60, 60], "radius": 20 },
//!     { "name": "Frame", "shape": "ring", "count": 24, "center": [60, 60], "radius": 56,
//!       "start_deg": 180, "clockwise": false }
//!   ],
//!   "fits": ["lianli_wireless:200"] }
//! ```
//!
//! `fits` entries: `lianli_wireless:<fan type code>`, `corsair_icue_link:<device
//! type>[:<model>]`, `corsair_rgb` (Corsair's older RGB channels and ports) and
//! `argb`: a plain addressable part, offered on every port that only sends colours
//! down a wire (motherboard ARGB headers, Lighting Node and Commander PRO channels,
//! OpenRGB zones that take an LED count, ...; see [`super::channels`]). A part that
//! fits `corsair_rgb` is offered there too. Add `argb` to a file's `fits` to offer
//! a fan made for one controller on all of them.

use super::drawing::{LedSpec, ModelBuilder, PathRole, ZoneSpec, mm_json};
use super::svg::Path;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, OnceLock, RwLock};

/// The format name every component file carries.
pub const FORMAT: &str = "candela.component/1";
/// Most LEDs one component may have (a wireless upload takes at most 255).
pub const MAX_LEDS: usize = 255;
/// Most groups per component.
pub const MAX_GROUPS: usize = 16;
/// The largest box side, in millimetres.
pub const MAX_SIZE_MM: f32 = 2000.0;
/// Most `fits` entries.
const MAX_FITS: usize = 32;

fn d_format() -> String {
    FORMAT.to_string()
}
fn d_true() -> bool {
    true
}
fn d_led_mm() -> f32 {
    4.0
}
fn d_version() -> u32 {
    1
}

/// What a component is, which decides the drawing it gets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComponentKind {
    /// A fan: a frame with a round opening, blades and a hub.
    #[default]
    Fan,
    /// A round cap: a pump head, a water block.
    Round,
    /// A strip or bar: a rounded bar.
    Strip,
    /// Anything else: a rounded box.
    Other,
}

/// Where a group's LEDs sit, in millimetres in the component's box.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "shape", rename_all = "snake_case")]
pub enum Shape {
    /// `count` LEDs evenly around a circle, the first at `start_deg`.
    Ring {
        count: u16,
        #[serde(serialize_with = "mm_json::pair")]
        center: [f32; 2],
        #[serde(serialize_with = "mm_json::one")]
        radius: f32,
        #[serde(default, serialize_with = "mm_json::one")]
        start_deg: f32,
        #[serde(default = "d_true")]
        clockwise: bool,
    },
    /// `count` LEDs evenly from `start_deg` to `end_deg` (both ends included),
    /// clockwise when `end_deg` is larger.
    Arc {
        count: u16,
        #[serde(serialize_with = "mm_json::pair")]
        center: [f32; 2],
        #[serde(serialize_with = "mm_json::one")]
        radius: f32,
        #[serde(serialize_with = "mm_json::one")]
        start_deg: f32,
        #[serde(serialize_with = "mm_json::one")]
        end_deg: f32,
    },
    /// `count` LEDs evenly from `from` to `to` (both ends included).
    Line {
        count: u16,
        #[serde(serialize_with = "mm_json::pair")]
        from: [f32; 2],
        #[serde(serialize_with = "mm_json::pair")]
        to: [f32; 2],
    },
    /// LEDs at these points, in order.
    Points {
        #[serde(serialize_with = "mm_json::points")]
        points: Vec<[f32; 2]>,
    },
}

impl Shape {
    pub fn count(&self) -> usize {
        match self {
            Shape::Ring { count, .. } | Shape::Arc { count, .. } | Shape::Line { count, .. } => *count as usize,
            Shape::Points { points } => points.len(),
        }
    }

    /// The LED positions, in order.
    pub fn positions(&self) -> Vec<[f32; 2]> {
        let on_circle = |center: [f32; 2], radius: f32, deg: f32| {
            let a = deg.to_radians();
            [center[0] + radius * a.sin(), center[1] - radius * a.cos()]
        };
        match self {
            Shape::Ring { count, center, radius, start_deg, clockwise } => {
                let step = 360.0 / f32::from((*count).max(1)) * if *clockwise { 1.0 } else { -1.0 };
                (0..*count).map(|i| on_circle(*center, *radius, start_deg + step * f32::from(i))).collect()
            }
            Shape::Arc { count, center, radius, start_deg, end_deg } => {
                let n = (*count).max(1);
                let step = if n > 1 { (end_deg - start_deg) / f32::from(n - 1) } else { 0.0 };
                (0..n).map(|i| on_circle(*center, *radius, start_deg + step * f32::from(i))).collect()
            }
            Shape::Line { count, from, to } => {
                let n = (*count).max(1);
                (0..n)
                    .map(|i| {
                        let t = if n > 1 { f32::from(i) / f32::from(n - 1) } else { 0.5 };
                        [from[0] + (to[0] - from[0]) * t, from[1] + (to[1] - from[1]) * t]
                    })
                    .collect()
            }
            Shape::Points { points } => points.clone(),
        }
    }
}

/// A run of LEDs in wire order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LedGroup {
    /// Shown in LED names ("Hub ring 3").
    pub name: String,
    #[serde(flatten)]
    pub shape: Shape,
    /// The wire runs the other way round this group.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reverse: bool,
    /// Size of a drawn LED, millimetres.
    #[serde(default = "d_led_mm", serialize_with = "mm_json::one")]
    pub led_mm: f32,
}

impl LedGroup {
    /// The LED positions in wire order.
    pub fn positions(&self) -> Vec<[f32; 2]> {
        let mut p = self.shape.positions();
        if self.reverse {
            p.reverse();
        }
        p
    }
}

/// A place a component can be used, as `fits` writes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fit {
    /// A fan of the given type code on Lian Li's L-Wireless controller
    /// (`lianli_wireless:42`); the controller reports the code of every fan.
    LianLiWireless(u8),
    /// A device on a Corsair iCUE LINK hub, which reports the type and model of
    /// every device on its chains: `corsair_icue_link:1` fits every model of type 1,
    /// `corsair_icue_link:1:0` only model 0. Numbers are decimal.
    CorsairLink { kind: u8, model: Option<u8> },
    /// A fan, strip or block on one of Corsair's older RGB channels and ports
    /// (`corsair_rgb`): picked by hand on a Lighting Node or Commander PRO channel,
    /// which can't tell what is attached, and matched by its LED count on a
    /// Commander CORE's fan ports, which report only that.
    CorsairRgb,
    /// A plain addressable part (`argb`): it works on any port that just sends
    /// colours down a wire (an ARGB header on a motherboard, a channel of a
    /// Lighting Node or Commander PRO, an OpenRGB zone that takes an LED count). A
    /// part that fits [`Fit::CorsairRgb`] fits here too: Corsair's RGB plug carries
    /// the same signal behind another connector. The reverse isn't assumed (a
    /// Commander CORE's ports want a type code too), nor does a Lian Li wireless or
    /// iCUE LINK part fit here unless its file says so.
    Argb,
}

impl Fit {
    pub fn parse(s: &str) -> Result<Self, String> {
        let s = s.trim();
        if let Some(code) = s.strip_prefix("lianli_wireless:") {
            return code
                .trim()
                .parse::<u8>()
                .map(Fit::LianLiWireless)
                .map_err(|_| format!("fit {s:?}: the fan type code is a number from 0 to 255"));
        }
        if let Some(rest) = s.strip_prefix("corsair_icue_link:") {
            let bad = || format!("fit {s:?}: corsair_icue_link:<device type> or corsair_icue_link:<device type>:<model>, numbers from 0 to 255");
            let mut parts = rest.split(':').map(str::trim);
            let kind = parts.next().and_then(|p| p.parse::<u8>().ok()).ok_or_else(bad)?;
            let model = match parts.next() {
                None => None,
                Some(p) => Some(p.parse::<u8>().map_err(|_| bad())?),
            };
            if parts.next().is_some() {
                return Err(bad());
            }
            return Ok(Fit::CorsairLink { kind, model });
        }
        if s == "corsair_rgb" {
            return Ok(Fit::CorsairRgb);
        }
        if s == "argb" {
            return Ok(Fit::Argb);
        }
        Err(format!(
            "fit {s:?}: unknown; known: lianli_wireless:<fan type code>, corsair_icue_link:<device type>[:<model>], corsair_rgb, argb"
        ))
    }

    pub fn text(self) -> String {
        match self {
            Fit::LianLiWireless(code) => format!("lianli_wireless:{code}"),
            Fit::CorsairLink { kind, model: None } => format!("corsair_icue_link:{kind}"),
            Fit::CorsairLink { kind, model: Some(m) } => format!("corsair_icue_link:{kind}:{m}"),
            Fit::CorsairRgb => "corsair_rgb".to_string(),
            Fit::Argb => "argb".to_string(),
        }
    }
}

/// A component, as its JSON file has it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ComponentDef {
    #[serde(default = "d_format")]
    pub format: String,
    /// Unique: lower case letters, digits, `.`, `_` and `-` (`user.my_fan`).
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub vendor: String,
    #[serde(default)]
    pub kind: ComponentKind,
    /// The box, `[width, height]` in millimetres.
    #[serde(serialize_with = "mm_json::pair")]
    pub size_mm: [f32; 2],
    /// The LEDs in wire order, group after group.
    pub groups: Vec<LedGroup>,
    /// Where it can be used (see [`Fit`]).
    #[serde(default)]
    pub fits: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub author: String,
    /// Bumped by its author with every change, so copies can be told apart.
    #[serde(default = "d_version")]
    pub version: u32,
    /// Where it sits on another product: `"cpu"` for a pump head or CPU block,
    /// which the layout puts on a motherboard's CPU socket (see
    /// [`super::DrawingZone::mount`]). Left out for anything else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mount: Option<String>,
    /// LEDs that light up in a second place too (a strip along the bottom that
    /// repeats the top one). They take no address of their own: the colour is the
    /// one at the LED's place in `groups`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub copies: Vec<LedCopy>,
    /// A strip standing on end ([`ComponentDef::turned`]), so its LEDs are drawn
    /// upright. Never in a file.
    #[serde(skip)]
    pub upright: bool,
}

/// A second place where an LED shows ([`ComponentDef::copies`]).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LedCopy {
    /// The LED, by its place on the wire, from 0.
    pub led: u16,
    /// Where it shows too, in millimetres in the box.
    #[serde(serialize_with = "mm_json::pair")]
    pub at: [f32; 2],
}

/// Most [`ComponentDef::copies`].
pub const MAX_COPIES: usize = 512;

/// The kinds of [`ComponentDef::mount`] there are.
pub const MOUNTS: &[&str] = &["cpu"];

fn check_id(id: &str) -> Result<(), String> {
    let ok = (3..=64).contains(&id.len())
        && id.bytes().next().is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b));
    if ok {
        Ok(())
    } else {
        Err(format!(
            "id {id:?}: 3 to 64 lower-case letters, digits, '.', '_' or '-', starting with a letter or digit"
        ))
    }
}

fn check_text(what: &str, s: &str, max: usize, required: bool) -> Result<(), String> {
    if required && s.trim().is_empty() {
        return Err(format!("{what} is empty"));
    }
    if s.chars().count() > max {
        return Err(format!("{what} is longer than {max} characters"));
    }
    if s.chars().any(char::is_control) {
        return Err(format!("{what} contains control characters"));
    }
    Ok(())
}

impl ComponentDef {
    /// Parses and checks a component file.
    pub fn parse(json: &str) -> Result<Self, String> {
        let def: ComponentDef = serde_json::from_str(json).map_err(|e| format!("not a component: {e}"))?;
        def.validate()?;
        Ok(def)
    }

    /// Checks everything a component file can get wrong, with a message naming it.
    pub fn validate(&self) -> Result<(), String> {
        if self.format != FORMAT {
            return Err(format!("format {:?}: this version of Candela reads {FORMAT}", self.format));
        }
        check_id(&self.id)?;
        check_text("name", &self.name, 80, true)?;
        check_text("vendor", &self.vendor, 60, false)?;
        check_text("description", &self.description, 600, false)?;
        check_text("author", &self.author, 80, false)?;
        if let Some(m) = &self.mount
            && !MOUNTS.contains(&m.as_str())
        {
            return Err(format!("mount {m:?}: one of {}, or left out", MOUNTS.join(", ")));
        }
        let [w, h] = self.size_mm;
        if !(w.is_finite() && h.is_finite() && (5.0..=MAX_SIZE_MM).contains(&w) && (5.0..=MAX_SIZE_MM).contains(&h)) {
            return Err(format!("size_mm: each side from 5 to {MAX_SIZE_MM} mm"));
        }
        if self.groups.is_empty() || self.groups.len() > MAX_GROUPS {
            return Err(format!("groups: 1 to {MAX_GROUPS}"));
        }
        let mut total = 0;
        for (i, g) in self.groups.iter().enumerate() {
            let what = format!("group {} ({})", i + 1, g.name);
            check_text(&what, &g.name, 40, true)?;
            if !(1.0..=30.0).contains(&g.led_mm) {
                return Err(format!("{what}: led_mm from 1 to 30"));
            }
            let n = g.shape.count();
            if n == 0 {
                return Err(format!("{what}: no LEDs"));
            }
            total += n;
            match &g.shape {
                Shape::Ring { radius, .. } | Shape::Arc { radius, .. } if !(radius.is_finite() && *radius > 0.0) => {
                    return Err(format!("{what}: the radius must be above 0"));
                }
                Shape::Ring { start_deg, .. } if !start_deg.is_finite() => {
                    return Err(format!("{what}: start_deg is not a number"));
                }
                Shape::Arc { start_deg, end_deg, .. } if !(start_deg.is_finite() && end_deg.is_finite()) => {
                    return Err(format!("{what}: start_deg and end_deg must be numbers"));
                }
                _ => {}
            }
            // Inside the box, give or take a little (LEDs at the very edge).
            let slack = 0.1 * w.max(h);
            for p in g.shape.positions() {
                let inside = p.iter().all(|v| v.is_finite())
                    && (-slack..=w + slack).contains(&p[0])
                    && (-slack..=h + slack).contains(&p[1]);
                if !inside {
                    return Err(format!("{what}: an LED at ({:.1}, {:.1}) mm is outside the {w} × {h} mm box", p[0], p[1]));
                }
            }
        }
        if total > MAX_LEDS {
            return Err(format!("{total} LEDs: at most {MAX_LEDS}"));
        }
        if self.copies.len() > MAX_COPIES {
            return Err(format!("copies: at most {MAX_COPIES}"));
        }
        for c in &self.copies {
            if usize::from(c.led) >= total {
                return Err(format!("copies: there is no LED {} (the first is 0)", c.led));
            }
            if !((0.0..=w).contains(&c.at[0]) && (0.0..=h).contains(&c.at[1])) {
                return Err(format!("copies: a copy of LED {} is outside the {w} × {h} mm box", c.led));
            }
        }
        if self.fits.len() > MAX_FITS {
            return Err(format!("fits: at most {MAX_FITS}"));
        }
        for f in &self.fits {
            Fit::parse(f)?;
        }
        Ok(())
    }

    /// Every LED, in wire order.
    pub fn led_count(&self) -> usize {
        self.groups.iter().map(|g| g.shape.count()).sum()
    }

    /// The LED positions in wire order, in millimetres in the box; `mirrored` flips
    /// the component left to right (x → width − x).
    pub fn positions(&self, mirrored: bool) -> Vec<[f32; 2]> {
        let w = self.size_mm[0];
        self.groups
            .iter()
            .flat_map(LedGroup::positions)
            .map(|[x, y]| if mirrored { [w - x, y] } else { [x, y] })
            .collect()
    }

    /// The part mounted another way: mirrored left to right first when `mirror`,
    /// then turned clockwise by `turn` degrees (0, 90, 180 or 270; anything else
    /// is taken as the quarter turn below it). Only where its LEDs sit changes:
    /// their order on the wire, their names and its id stay.
    pub fn turned(&self, turn: u16, mirror: bool) -> ComponentDef {
        let quarters = (turn / 90) % 4;
        let mut out = self.clone();
        if quarters == 0 && !mirror {
            return out;
        }
        let [w, h] = self.size_mm;
        let at = |[x, y]: [f32; 2]| {
            let x = if mirror { w - x } else { x };
            match quarters {
                1 => [h - y, x],
                2 => [w - x, h - y],
                3 => [y, w - x],
                _ => [x, y],
            }
        };
        let deg = |d: f32| (if mirror { -d } else { d }) + 90.0 * f32::from(quarters);
        for g in &mut out.groups {
            match &mut g.shape {
                Shape::Ring { center, start_deg, clockwise, .. } => {
                    *center = at(*center);
                    *start_deg = deg(*start_deg).rem_euclid(360.0);
                    *clockwise ^= mirror;
                }
                Shape::Arc { center, start_deg, end_deg, .. } => {
                    *center = at(*center);
                    *start_deg = deg(*start_deg);
                    *end_deg = deg(*end_deg);
                }
                Shape::Line { from, to, .. } => {
                    *from = at(*from);
                    *to = at(*to);
                }
                Shape::Points { points } => points.iter_mut().for_each(|p| *p = at(*p)),
            }
        }
        out.copies.iter_mut().for_each(|c| c.at = at(c.at));
        if quarters % 2 == 1 {
            out.size_mm = [h, w];
            out.upright = !self.upright;
        }
        out
    }

    /// "Hub ring 1", "Hub ring 2", ...: each LED's group and number in it.
    pub fn led_names(&self) -> Vec<String> {
        self.groups
            .iter()
            .flat_map(|g| (1..=g.shape.count()).map(move |i| format!("{} {i}", g.name)))
            .collect()
    }

    /// The places it fits (the valid entries of `fits`).
    pub fn fit_list(&self) -> Vec<Fit> {
        self.fits.iter().filter_map(|f| Fit::parse(f).ok()).collect()
    }

    /// Whether it fits `fit`; one that fits [`Fit::CorsairRgb`] fits [`Fit::Argb`]
    /// too, except the pump heads of Corsair's coolers, which only plug into a
    /// Commander CORE ([`super::corsair_rgb::only_on_a_commander_core`]).
    pub fn fits(&self, fit: Fit) -> bool {
        let list = self.fit_list();
        list.contains(&fit)
            || (fit == Fit::Argb && list.contains(&Fit::CorsairRgb) && !super::corsair_rgb::only_on_a_commander_core(&self.id))
    }

    /// One placed copy of the component as a zone, its box's top-left corner at
    /// `(x0, y0)` mm.
    pub fn zone(&self, name: impl Into<String>, x0: f32, y0: f32, mirrored: bool) -> ZoneSpec {
        let sizes: Vec<f32> = self.groups.iter().flat_map(|g| std::iter::repeat_n(g.led_mm, g.shape.count())).collect();
        let mut leds: Vec<LedSpec> = self
            .positions(mirrored)
            .into_iter()
            .zip(sizes)
            .map(|([x, y], d)| match self.kind {
                ComponentKind::Strip if self.upright => LedSpec::rect(x0 + x, y0 + y, d * 0.8, d * 1.6),
                ComponentKind::Strip => LedSpec::rect(x0 + x, y0 + y, d * 1.6, d * 0.8),
                _ => LedSpec::dot(x0 + x, y0 + y, d),
            })
            .collect();
        let [w, h] = self.size_mm;
        for c in &self.copies {
            let x = if mirrored { w - c.at[0] } else { c.at[0] };
            if let Some(led) = leds.get_mut(usize::from(c.led)) {
                led.copies.push([x0 + x, y0 + c.at[1]]);
            }
        }
        ZoneSpec::new(name, [x0, y0, w, h], leds)
            .product(&self.id)
            .names(self.led_names())
            .mount(self.mount.as_deref())
    }

    /// Draws one placed copy as part of zone `zone`: the body for its kind (a fan
    /// frame with an opening, blades and hub), and a diffuser along each group.
    pub fn draw(&self, b: &mut ModelBuilder, x0: f32, y0: f32, zone: usize, mirrored: bool) {
        let [w, h] = self.size_mm;
        match self.kind {
            ComponentKind::Fan => {
                let s = w.min(h);
                super::lianli::fan_frame_of(b, Some(zone), [x0, y0, w, h], 0.475 * s, 0.183 * s, 9);
            }
            ComponentKind::Strip => {
                b.zone_path(zone, PathRole::Body, 1, Path::new().round_rect(x0, y0, w, h, (w.min(h) / 2.0).min(4.0)).build());
            }
            ComponentKind::Other => {
                b.zone_path(zone, PathRole::Body, 1, Path::new().round_rect(x0, y0, w, h, (w.min(h) / 8.0).min(6.0)).build());
            }
            ComponentKind::Round => {
                // A circle in a square box, a pill in a longer one.
                b.zone_path(zone, PathRole::Body, 1, Path::new().round_rect(x0, y0, w, h, w.min(h) / 2.0).build());
            }
        }
        let flip = |x: f32| if mirrored { w - x } else { x };
        for g in &self.groups {
            let half = (g.led_mm * 0.65).max(1.5);
            let d = match &g.shape {
                Shape::Ring { center, radius, .. } => Some(
                    Path::new()
                        .ring(x0 + flip(center[0]), y0 + center[1], radius + half, (radius - half).max(0.5))
                        .build(),
                ),
                Shape::Line { from, to, .. } => {
                    let pts = [[x0 + flip(from[0]), y0 + from[1]], [x0 + flip(to[0]), y0 + to[1]]];
                    let outline = super::svg::thick_polyline(&pts, half * 2.0);
                    (!outline.is_empty()).then(|| Path::new().polygon(&outline).build())
                }
                // Arcs and free points: the LEDs alone show where they are.
                Shape::Arc { .. } | Shape::Points { .. } => None,
            };
            if let Some(d) = d {
                b.zone_path(zone, PathRole::Diffuser, 1, d);
            }
        }
    }
}

/// Where a component came from, which decides which one a slot gets when several
/// fit: the user's own first, then Candela's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComponentSource {
    BuiltIn,
    User,
}

/// One known component.
#[derive(Clone, Debug)]
pub struct Registered {
    pub def: Arc<ComponentDef>,
    pub source: ComponentSource,
}

/// Every known component.
#[derive(Clone, Debug, Default)]
pub struct ComponentSet {
    items: Vec<Registered>,
}

impl ComponentSet {
    /// Candela's own components.
    pub fn with_builtins() -> Self {
        let mut set = Self::default();
        for def in builtins() {
            set.add(def, ComponentSource::BuiltIn);
        }
        set
    }

    /// Adds a component; one with the same id from the same or a lower source is
    /// replaced, one from a higher source keeps its place.
    pub fn add(&mut self, def: ComponentDef, source: ComponentSource) {
        if let Some(i) = self.items.iter().position(|r| r.def.id == def.id) {
            if self.items[i].source > source {
                return;
            }
            self.items.remove(i);
        }
        self.items.push(Registered { def: Arc::new(def), source });
    }

    pub fn get(&self, id: &str) -> Option<&Registered> {
        self.items.iter().find(|r| r.def.id == id)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Registered> {
        self.items.iter()
    }

    /// The component a slot gets: of those that fit, the user's own, else
    /// Candela's (the last added among equals).
    pub fn for_fit(&self, fit: Fit) -> Option<Arc<ComponentDef>> {
        self.items
            .iter()
            .enumerate()
            .filter(|(_, r)| r.def.fits(fit))
            .max_by_key(|(i, r)| (r.source, *i))
            .map(|(_, r)| Arc::clone(&r.def))
    }

    /// The component a device on an iCUE LINK hub gets by default: the first of
    /// [`ComponentSet::all_for_corsair_link`].
    pub fn for_corsair_link(&self, kind: u8, model: u8) -> Option<Arc<ComponentDef>> {
        self.all_for_corsair_link(kind, model).into_iter().next()
    }

    /// Every component that fits a device on an iCUE LINK hub (its type, for every
    /// model or its own), best first: the user's own, then Candela's;
    /// within each, those made for its model before those for every
    /// model, then in the order they were added (Candela's: the 120 mm fan before
    /// the 140 mm one).
    pub fn all_for_corsair_link(&self, kind: u8, model: u8) -> Vec<Arc<ComponentDef>> {
        let exact = Fit::CorsairLink { kind, model: Some(model) };
        let any = Fit::CorsairLink { kind, model: None };
        let mut found: Vec<(ComponentSource, u8, usize, &Registered)> = self
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, r)| {
                let fits = r.def.fit_list();
                let rank = if fits.contains(&exact) {
                    1
                } else if fits.contains(&any) {
                    0
                } else {
                    return None;
                };
                Some((r.source, rank, i, r))
            })
            .collect();
        found.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1)).then(a.2.cmp(&b.2)));
        found.into_iter().map(|(.., r)| Arc::clone(&r.def)).collect()
    }
}

impl ComponentSet {
    /// Every component for Corsair's older RGB channels and ports ([`Fit::CorsairRgb`]),
    /// with `leds` LEDs when given, best first: the user's own, then
    /// Candela's, each in the order they were added (Candela's: the 120 mm fan
    /// before the 140 mm one).
    pub fn all_for_corsair_rgb(&self, leds: Option<usize>) -> Vec<Arc<ComponentDef>> {
        let mut found: Vec<(ComponentSource, usize, &Registered)> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, r)| r.def.fits(Fit::CorsairRgb) && leds.is_none_or(|n| r.def.led_count() == n))
            .map(|(i, r)| (r.source, i, r))
            .collect();
        found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        found.into_iter().map(|(.., r)| Arc::clone(&r.def)).collect()
    }
}

impl ComponentSet {
    /// Every plain addressable part ([`Fit::Argb`], which takes in `corsair_rgb`),
    /// with `leds` LEDs when given, best first: the user's own, then
    /// Candela's, each in the order they were added.
    pub fn all_for_argb(&self, leds: Option<usize>) -> Vec<Arc<ComponentDef>> {
        let mut found: Vec<(ComponentSource, usize, &Registered)> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, r)| r.def.fits(Fit::Argb) && leds.is_none_or(|n| r.def.led_count() == n))
            .map(|(i, r)| (r.source, i, r))
            .collect();
        found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        found.into_iter().map(|(.., r)| Arc::clone(&r.def)).collect()
    }
}

static REGISTRY: RwLock<Option<Arc<ComponentSet>>> = RwLock::new(None);

/// The components in use: Candela's own until the service sets the full list.
pub fn registry() -> Arc<ComponentSet> {
    if let Some(set) = REGISTRY.read().unwrap_or_else(|e| e.into_inner()).as_ref() {
        return Arc::clone(set);
    }
    Arc::new(ComponentSet::with_builtins())
}

/// Replaces the components in use (the service, after loading or changing them).
/// Controllers read them when they are next opened.
pub fn set_registry(set: ComponentSet) {
    *REGISTRY.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(set));
}

/// The id of Candela's UNI FAN SL-INF Wireless component.
pub const SL_INF_WIRELESS_ID: &str = super::catalog::SL_INF_WIRELESS_120;

/// Candela's own components: the UNI FAN SL-INF Wireless (fan types 36 to 39),
/// with the geometry of [`super::lianli::sl_inf_wireless`], Lian Li's other wireless
/// fans ([`lianli_wireless_layouts`]), then the iCUE LINK devices
/// ([`super::icue_link::components`]) and the devices on Corsair's older RGB
/// channels ([`super::corsair_rgb::components`]), and the generic ARGB fans that
/// fit any plain port ([`super::channels::generic_parts`]), and last the other
/// makers' ARGB fans and strips ([`super::parts::components`]).
pub fn builtins() -> Vec<ComponentDef> {
    let mut all = vec![sl_inf_wireless()];
    all.extend(lianli_wireless_layouts().iter().map(|d| (**d).clone()));
    all.extend(super::icue_link::components());
    all.extend(super::corsair_rgb::components());
    all.extend(super::channels::generic_parts());
    all.extend(super::parts::components());
    all
}

/// The layouts of Lian Li's other wireless fans, as component files. Their LED
/// order is lian-li-linux's (see THIRD-PARTY-NOTICES.md); the positions are
/// guesses, as each one says.
const LIANLI_WIRELESS: [&str; 8] = [
    include_str!("lianli_wireless/lianli.sl_v3_wireless.json"),
    include_str!("lianli_wireless/lianli.sl_v4_wireless.json"),
    include_str!("lianli_wireless/lianli.sl_inf_v3_wireless.json"),
    include_str!("lianli_wireless/lianli.tl_wireless.json"),
    include_str!("lianli_wireless/lianli.tl_v3_wireless.json"),
    include_str!("lianli_wireless/lianli.cl_wireless.json"),
    include_str!("lianli_wireless/lianli.cl_v2_wireless.json"),
    include_str!("lianli_wireless/lianli.p28_v2_wireless.json"),
];

/// Candela's components for Lian Li's wireless fans besides the SL-INF Wireless.
/// A file of the user's may have the id of one of them and takes its place: until
/// 0.1.19 these were files to install, so such files exist.
pub fn lianli_wireless_layouts() -> &'static [Arc<ComponentDef>] {
    static LAYOUTS: OnceLock<Vec<Arc<ComponentDef>>> = OnceLock::new();
    LAYOUTS.get_or_init(|| LIANLI_WIRELESS.iter().filter_map(|json| ComponentDef::parse(json).ok()).map(Arc::new).collect())
}

/// Whether `id` is one of [`lianli_wireless_layouts`] or of the parts that came
/// later ([`super::parts::added`]), which a file may replace: a user's own file
/// may have had the id before Candela did.
pub fn replaceable(id: &str) -> bool {
    lianli_wireless_layouts().iter().any(|d| d.id == id) || super::parts::added(id)
}

/// Whether `id` is a component of Candela's own that no file can replace.
pub fn reserved(id: &str) -> bool {
    id == super::channels::UNIVERSAL_ID || (!replaceable(id) && builtins().iter().any(|d| d.id == id))
}

/// The UNI FAN SL-INF Wireless.
fn sl_inf_wireless() -> ComponentDef {
    use super::lianli::sl_inf_wireless as w;
    let s = w::HEIGHT;
    let ox = (w::WIDTH - w::HEIGHT) / 2.0;
    let line = |name: &str, n: u16, v: f32| LedGroup {
        name: name.into(),
        shape: Shape::Line { count: n, from: [ox + 0.10 * s, v * s], to: [ox + 0.90 * s, v * s] },
        reverse: false,
        led_mm: 3.5,
    };
    ComponentDef {
        format: d_format(),
        id: SL_INF_WIRELESS_ID.to_string(),
        name: "UNI FAN SL-INF 120 Wireless".into(),
        vendor: "Lian Li".into(),
        kind: ComponentKind::Fan,
        size_mm: [w::WIDTH, w::HEIGHT],
        groups: vec![
            LedGroup {
                name: "Hub ring".into(),
                shape: Shape::Ring { count: 8, center: [ox + 0.5 * s, 0.5 * s], radius: 0.17 * s, start_deg: 0.0, clockwise: true },
                reverse: false,
                led_mm: 3.5,
            },
            line("Top inner edge", 10, 0.16),
            line("Top outer edge", 8, 0.06),
            line("Bottom inner edge", 10, 0.84),
            line("Bottom outer edge", 8, 0.94),
        ],
        fits: (36..=39).map(|c| Fit::LianLiWireless(c).text()).collect(),
        description: "44 addresses per fan, from lian-li-linux's layout.".into(),
        author: "Candela".into(),
        version: 1,
        mount: None,
        copies: Vec::new(),
        upright: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turned_or_mirrored_part_moves_its_leds_and_keeps_their_order() {
        let mut j = sample();
        j["size_mm"] = serde_json::json!([200, 120]);
        j["groups"] = serde_json::json!([
            { "name": "Ring", "shape": "ring", "count": 5, "center": [70, 50], "radius": 30, "start_deg": 20 },
            { "name": "Arc", "shape": "arc", "count": 4, "center": [100, 60], "radius": 40, "start_deg": -30, "end_deg": 60 },
            { "name": "Line", "shape": "line", "count": 3, "from": [10, 110], "to": [150, 100], "reverse": true },
            { "name": "Dots", "shape": "points", "points": [[1, 2], [3, 4]] }
        ]);
        j["copies"] = serde_json::json!([{ "led": 2, "at": [10, 20] }]);
        let c = fan(j).unwrap();
        assert_eq!(c.turned(0, false), c);
        for mirror in [false, true] {
            for turn in [0, 90, 180, 270] {
                let t = c.turned(turn, mirror);
                t.validate().unwrap();
                assert_eq!(t.size_mm, if turn % 180 == 0 { [200.0, 120.0] } else { [120.0, 200.0] });
                assert_eq!((t.led_names(), &t.id), (c.led_names(), &c.id));
                let at = |[x, y]: [f32; 2]| {
                    let x = if mirror { 200.0 - x } else { x };
                    match turn {
                        90 => [120.0 - y, x],
                        180 => [200.0 - x, 120.0 - y],
                        270 => [y, 200.0 - x],
                        _ => [x, y],
                    }
                };
                for (a, b) in t.positions(false).iter().zip(c.positions(false)) {
                    let b = at(b);
                    assert!((a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01, "{turn} {mirror}: {a:?} {b:?}");
                }
                assert_eq!(t.copies[0].at, at([10.0, 20.0]));
                assert_eq!(t.zone("z", 5.0, 5.0, false).leds[2].copies, [[t.copies[0].at[0] + 5.0, t.copies[0].at[1] + 5.0]]);
            }
        }
        // Four quarter turns are none.
        assert_eq!(c.turned(90, false).turned(270, false).size_mm, c.size_mm);
        assert!(!c.turned(90, false).turned(90, false).upright);
    }

    #[test]
    fn copies_are_checked() {
        for (copy, needle) in [
            (serde_json::json!({ "led": 15, "at": [1, 1] }), "no LED 15"),
            (serde_json::json!({ "led": 0, "at": [500, 1] }), "outside"),
        ] {
            let mut j = sample();
            j["copies"] = serde_json::json!([copy]);
            let e = fan(j).unwrap_err();
            assert!(e.contains(needle), "{e}");
        }
        let mut j = sample();
        j["copies"] = serde_json::json!(vec![serde_json::json!({ "led": 0, "at": [1, 1] }); MAX_COPIES + 1]);
        assert!(fan(j).unwrap_err().contains("copies"));
    }

    fn fan(json: serde_json::Value) -> Result<ComponentDef, String> {
        ComponentDef::parse(&json.to_string())
    }

    fn sample() -> serde_json::Value {
        serde_json::json!({
            "id": "test.fan_120", "name": "Test fan", "vendor": "Test", "size_mm": [120, 120],
            "groups": [
                { "name": "Hub ring", "shape": "ring", "count": 4, "center": [60, 60], "radius": 20 },
                { "name": "Frame", "shape": "ring", "count": 8, "center": [60, 60], "radius": 55,
                  "start_deg": 180, "clockwise": false },
                { "name": "Bar", "shape": "line", "count": 3, "from": [10, 110], "to": [110, 110], "reverse": true }
            ],
            "fits": ["lianli_wireless:42"]
        })
    }

    #[test]
    fn a_component_reads_and_places_its_leds() {
        let c = fan(sample()).unwrap();
        assert_eq!(c.format, FORMAT);
        assert_eq!(c.kind, ComponentKind::Fan);
        assert_eq!(c.led_count(), 15);
        let p = c.positions(false);
        let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01;
        assert!(near(p[0], [60.0, 40.0]), "12 o'clock: {:?}", p[0]);
        assert!(near(p[1], [80.0, 60.0]), "clockwise, so 3 o'clock next: {:?}", p[1]);
        assert!(near(p[4], [60.0, 115.0]), "the frame starts at 6 o'clock: {:?}", p[4]);
        assert!(near(p[5], [60.0 + 38.891, 60.0 + 38.891]), "anticlockwise from 6 o'clock heads for 3: {:?}", p[5]);
        assert!(near(p[12], [110.0, 110.0]) && near(p[14], [10.0, 110.0]), "reversed line");
        let m = c.positions(true);
        assert!(near(m[1], [40.0, 60.0]), "mirrored: {:?}", m[1]);
        assert_eq!(c.led_names()[4], "Frame 1");
        assert_eq!(c.led_names().len(), 15);
        assert!(c.fits(Fit::LianLiWireless(42)) && !c.fits(Fit::LianLiWireless(36)));
        // Round trip.
        let again = ComponentDef::parse(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(again, c);
    }

    #[test]
    fn arcs_and_points() {
        let mut j = sample();
        j["groups"] = serde_json::json!([
            { "name": "Arc", "shape": "arc", "count": 3, "center": [60, 60], "radius": 50, "start_deg": -90, "end_deg": 90 },
            { "name": "Dots", "shape": "points", "points": [[1, 2], [3, 4]] }
        ]);
        let c = fan(j).unwrap();
        let p = c.positions(false);
        assert!((p[0][0] - 10.0).abs() < 0.01 && (p[1][1] - 10.0).abs() < 0.01 && (p[2][0] - 110.0).abs() < 0.01, "{p:?}");
        assert_eq!(p[3], [1.0, 2.0]);
        assert_eq!(c.led_count(), 5);
    }

    /// Candela's layouts of Lian Li's wireless fans: all eight parse, each fan type
    /// has one layout only, and a file with the id of one takes its place.
    #[test]
    fn lian_lis_wireless_fans_have_their_layouts_built_in() {
        assert_eq!(lianli_wireless_layouts().len(), LIANLI_WIRELESS.len(), "every file parses");
        let set = ComponentSet::with_builtins();
        for (codes, id, leds) in [
            (20..=26, "lianli.sl_v3_wireless", 40),
            (27..=35, "lianli.tl_wireless", 26),
            (36..=39, SL_INF_WIRELESS_ID, 44),
            (40..=42, "lianli.cl_wireless", 24),
            (43..=50, "lianli.sl_inf_v3_wireless", 44),
            (51..=58, "lianli.tl_v3_wireless", 26),
            (59..=62, "lianli.sl_v4_wireless", 26),
            (63..=63, "lianli.p28_v2_wireless", 9),
            (126..=127, "lianli.cl_v2_wireless", 24),
        ] {
            for code in codes {
                let fit = Fit::LianLiWireless(code);
                let def = set.for_fit(fit).unwrap_or_else(|| panic!("type {code}"));
                assert_eq!((def.id.as_str(), def.led_count()), (id, leds), "type {code}");
                assert_eq!(set.iter().filter(|r| r.def.fits(fit)).count(), 1, "type {code}");
            }
        }
        let mut ids: Vec<String> = builtins().into_iter().map(|d| d.id).collect();
        let count = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), count, "no id twice");
        // Only these can be replaced by a file.
        assert!(replaceable("lianli.tl_wireless") && !reserved("lianli.tl_wireless"));
        assert!(reserved(SL_INF_WIRELESS_ID) && !replaceable(SL_INF_WIRELESS_ID));
        assert!(!reserved("test.fan_120") && !replaceable("test.fan_120"));
    }

    #[test]
    fn mistakes_are_named() {
        let bad = |edit: &dyn Fn(&mut serde_json::Value), needle: &str| {
            let mut j = sample();
            edit(&mut j);
            let e = fan(j).unwrap_err();
            assert!(e.contains(needle), "{e:?} should mention {needle:?}");
        };
        bad(&|j| j["id"] = "Bad Id".into(), "id");
        bad(&|j| j["format"] = "candela.component/9".into(), "format");
        bad(&|j| j["name"] = "".into(), "name is empty");
        bad(&|j| j["size_mm"] = serde_json::json!([1, 120]), "size_mm");
        bad(&|j| j["groups"] = serde_json::json!([]), "groups");
        bad(&|j| j["groups"][0]["radius"] = 0.into(), "radius");
        bad(&|j| j["groups"][0]["count"] = 0.into(), "no LEDs");
        bad(&|j| j["groups"][0]["center"] = serde_json::json!([500, 60]), "outside");
        bad(&|j| j["groups"][0]["count"] = 300.into(), "at most 255");
        bad(&|j| j["fits"] = serde_json::json!(["corsair:ll120"]), "unknown");
        bad(&|j| j["fits"] = serde_json::json!(["lianli_wireless:999"]), "0 to 255");
        bad(&|j| j["groups"][0]["name"] = "a\u{7}".into(), "control");
        assert!(fan(serde_json::json!({ "id": "x" })).unwrap_err().contains("not a component"));
    }

    #[test]
    fn the_builtin_matches_the_wireless_geometry() {
        let set = ComponentSet::with_builtins();
        let def = set.for_fit(Fit::LianLiWireless(37)).expect("SL-INF Wireless");
        assert_eq!(def.id, SL_INF_WIRELESS_ID);
        assert_eq!(def.led_count(), super::super::lianli::sl_inf_wireless::LEDS);
        def.validate().unwrap();
        use super::super::lianli::sl_inf_wireless as w;
        let ox = (w::WIDTH - w::HEIGHT) / 2.0;
        for mirrored in [false, true] {
            let want: Vec<[f32; 2]> = w::unit_points(mirrored)
                .into_iter()
                .map(|[u, v]| [ox + u * w::HEIGHT, v * w::HEIGHT])
                .collect();
            let got = def.positions(mirrored);
            assert_eq!(got.len(), want.len());
            for (a, b) in got.iter().zip(&want) {
                assert!((a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01, "{a:?} vs {b:?} (mirrored {mirrored})");
            }
        }
    }

    #[test]
    fn the_users_component_wins_a_slot() {
        let mut set = ComponentSet::with_builtins();
        let mut mine = ComponentDef::parse(&sample().to_string()).unwrap();
        mine.fits = vec!["lianli_wireless:37".into()];
        set.add(mine.clone(), ComponentSource::User);
        assert_eq!(set.for_fit(Fit::LianLiWireless(37)).unwrap().id, "test.fan_120");
        assert_eq!(set.for_fit(Fit::LianLiWireless(36)).unwrap().id, SL_INF_WIRELESS_ID);
        // The same id from a lower source doesn't replace it.
        let mut older = mine.clone();
        older.name = "Older".into();
        set.add(older, ComponentSource::BuiltIn);
        assert_eq!(set.get("test.fan_120").unwrap().def.name, "Test fan");
        let mut user = mine;
        user.name = "Mine".into();
        set.add(user, ComponentSource::User);
        assert_eq!(set.get("test.fan_120").unwrap().source, ComponentSource::User);
        assert_eq!(set.iter().count(), builtins().len() + 1);
        assert!(set.for_fit(Fit::LianLiWireless(1)).is_none());
    }

    #[test]
    fn candelas_link_layouts_offer_both_sizes_with_120_mm_first() {
        let set = ComponentSet::with_builtins();
        let qx: Vec<String> = set.all_for_corsair_link(1, 0).iter().map(|c| c.name.clone()).collect();
        assert_eq!(qx, ["QX120 RGB", "QX140 RGB"]);
        assert_eq!(set.for_corsair_link(1, 0).unwrap().name, "QX120 RGB");
        // The case lighting behind an adapter is per model; the adapter itself has none.
        assert_eq!(set.for_corsair_link(5, 1).unwrap().led_count(), 22);
        assert!(set.for_corsair_link(5, 0).is_none());
        // A component of the user's for every QX comes first, Candela's follow.
        let mut set = set;
        let mut mine = ComponentDef::parse(&sample().to_string()).unwrap();
        mine.fits = vec!["corsair_icue_link:1".into()];
        set.add(mine, ComponentSource::User);
        let qx: Vec<String> = set.all_for_corsair_link(1, 0).iter().map(|c| c.id.clone()).collect();
        assert_eq!(qx, ["test.fan_120", "corsair.icue_link.qx120_rgb", "corsair.icue_link.qx140_rgb"]);
    }

    #[test]
    fn corsair_link_fits_name_a_type_and_maybe_a_model() {
        assert_eq!(Fit::parse("corsair_icue_link:1"), Ok(Fit::CorsairLink { kind: 1, model: None }));
        assert_eq!(Fit::parse(" corsair_icue_link:7:2 "), Ok(Fit::CorsairLink { kind: 7, model: Some(2) }));
        for bad in ["corsair_icue_link:", "corsair_icue_link:x", "corsair_icue_link:1:", "corsair_icue_link:256", "corsair_icue_link:1:2:3"] {
            assert!(Fit::parse(bad).is_err(), "{bad}");
        }
        for f in [Fit::CorsairLink { kind: 3, model: None }, Fit::CorsairLink { kind: 3, model: Some(1) }] {
            assert_eq!(Fit::parse(&f.text()), Ok(f));
        }
        // Lookup: the more specific fit wins among equals, the user's own wins overall.
        let with = |id: &str, fits: &[&str]| {
            let mut c = ComponentDef::parse(&sample().to_string()).unwrap();
            c.id = id.into();
            c.fits = fits.iter().map(|f| f.to_string()).collect();
            c
        };
        // (Made-up models: real hubs report every QX as model 0.)
        let mut set = ComponentSet::default();
        set.add(with("own.every_model", &["corsair_icue_link:1"]), ComponentSource::BuiltIn);
        set.add(with("own.model_1", &["corsair_icue_link:1:1"]), ComponentSource::BuiltIn);
        assert_eq!(set.for_corsair_link(1, 1).unwrap().id, "own.model_1");
        assert_eq!(set.for_corsair_link(1, 0).unwrap().id, "own.every_model");
        assert!(set.for_corsair_link(2, 0).is_none());
        set.add(with("user.mine", &["corsair_icue_link:1"]), ComponentSource::User);
        assert_eq!(set.for_corsair_link(1, 1).unwrap().id, "user.mine");
        // A Lian Li fit never answers for a LINK device, nor the other way round.
        set.add(with("own.wireless", &["lianli_wireless:5"]), ComponentSource::User);
        assert!(set.for_corsair_link(5, 0).is_none());
        assert!(set.for_fit(Fit::LianLiWireless(1)).is_none());
    }

    #[test]
    fn corsair_rgb_components_are_found_by_their_led_count() {
        assert_eq!(Fit::parse(" corsair_rgb "), Ok(Fit::CorsairRgb));
        assert_eq!(Fit::parse(&Fit::CorsairRgb.text()), Ok(Fit::CorsairRgb));
        assert!(Fit::parse("corsair_rgb:3").is_err());
        let with = |id: &str, fits: &[&str], leds: u16| {
            let mut c = ComponentDef::parse(&sample().to_string()).unwrap();
            c.id = id.into();
            c.groups.truncate(1);
            if let Shape::Ring { count, .. } = &mut c.groups[0].shape {
                *count = leds;
            }
            c.fits = fits.iter().map(|f| f.to_string()).collect();
            c
        };
        let mut set = ComponentSet::default();
        set.add(with("builtin.ql120", &["corsair_rgb"], 34), ComponentSource::BuiltIn);
        set.add(with("builtin.ql140", &["corsair_rgb"], 34), ComponentSource::BuiltIn);
        set.add(with("builtin.ll120", &["corsair_rgb"], 16), ComponentSource::BuiltIn);
        set.add(with("own.link_only", &["corsair_icue_link:1"], 34), ComponentSource::BuiltIn);
        let ids = |v: Vec<Arc<ComponentDef>>| v.iter().map(|c| c.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(set.all_for_corsair_rgb(Some(34))), ["builtin.ql120", "builtin.ql140"]);
        assert_eq!(ids(set.all_for_corsair_rgb(None)), ["builtin.ql120", "builtin.ql140", "builtin.ll120"]);
        assert!(set.all_for_corsair_rgb(Some(7)).is_empty());
        set.add(with("user.my_ql", &["corsair_rgb"], 34), ComponentSource::User);
        assert_eq!(ids(set.all_for_corsair_rgb(Some(34)))[0], "user.my_ql", "the user's own first");
    }

    #[test]
    fn argb_is_a_fit_and_corsair_rgb_parts_fit_it_but_not_the_reverse() {
        assert_eq!(Fit::parse(" argb "), Ok(Fit::Argb));
        assert_eq!(Fit::Argb.text(), "argb");
        assert_eq!(Fit::parse(&Fit::Argb.text()), Ok(Fit::Argb));
        assert!(Fit::parse("argb:3").is_err());
        let with = |fits: &[&str]| {
            let mut c = ComponentDef::parse(&sample().to_string()).unwrap();
            c.fits = fits.iter().map(|f| f.to_string()).collect();
            c
        };
        let corsair = with(&["corsair_rgb"]);
        assert!(corsair.fits(Fit::Argb) && corsair.fits(Fit::CorsairRgb));
        let plain = with(&["argb"]);
        assert!(plain.fits(Fit::Argb) && !plain.fits(Fit::CorsairRgb));
        for other in [with(&["lianli_wireless:42"]), with(&["corsair_icue_link:1"]), with(&[])] {
            assert!(!other.fits(Fit::Argb), "{:?}", other.fits);
        }
        let mut set = ComponentSet::default();
        let mut a = with(&["argb"]);
        a.id = "user.plain".into();
        set.add(a, ComponentSource::User);
        set.add(corsair, ComponentSource::BuiltIn);
        set.add(with(&["lianli_wireless:3"]).tap_id("user.wl"), ComponentSource::User);
        let ids: Vec<String> = set.all_for_argb(None).iter().map(|c| c.id.clone()).collect();
        assert_eq!(ids, ["user.plain", "test.fan_120"]);
        assert_eq!(set.all_for_argb(Some(15)).len(), 2);
        assert!(set.all_for_argb(Some(3)).is_empty());
    }

    trait TapId {
        fn tap_id(self, id: &str) -> Self;
    }
    impl TapId for ComponentDef {
        fn tap_id(mut self, id: &str) -> Self {
            self.id = id.into();
            self
        }
    }

    #[test]
    fn zones_and_drawings_come_out_placed() {
        let c = fan(sample()).unwrap();
        let z = c.zone("Fan 1", 10.0, 20.0, false);
        assert_eq!(z.leds.len(), 15);
        assert_eq!(z.product.as_deref(), Some("test.fan_120"));
        assert!((z.leds[0].x - 70.0).abs() < 0.01 && (z.leds[0].y - 60.0).abs() < 0.01);
        assert_eq!(z.names[0], "Hub ring 1");
        let mut b = ModelBuilder::new("test.fan_120", [140.0, 140.0]);
        let zone = b.zone(c.zone("Fan 1", 10.0, 20.0, false));
        c.draw(&mut b, 10.0, 20.0, zone, false);
        let model = b.build();
        assert_eq!(model.zones.len(), 1);
        assert_eq!(model.zones[0].led_count, 15);
        assert!(model.drawing.paths.iter().any(|p| p.role == PathRole::Diffuser && p.zone == Some(0)));
    }

    /// The page about components (`docs/develop/devices/`): its examples load, and it
    /// has a word on every field.
    #[test]
    fn the_documentation_has_every_field_and_its_examples_load() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/develop/devices/device-rules-and-components.md");
        let page = std::fs::read_to_string(path).unwrap();
        let examples: Vec<ComponentDef> = page
            .split("```json component\n")
            .skip(1)
            .map(|rest| ComponentDef::parse(rest.split("```").next().unwrap()).unwrap())
            .collect();
        assert_eq!(examples.len(), 2);
        let shapes: std::collections::BTreeSet<_> =
            examples.iter().flat_map(|c| &c.groups).map(|g| std::mem::discriminant(&g.shape)).map(|d| format!("{d:?}")).collect();
        assert_eq!(shapes.len(), 4, "one example of each shape");

        let mut whole = fan(sample()).unwrap();
        whole.groups = examples.iter().flat_map(|c| c.groups.clone()).collect();
        whole.groups[0].reverse = true;
        (whole.description, whole.author) = ("d".into(), "a".into());
        whole.mount = Some("cpu".into());
        whole.copies = vec![LedCopy { led: 0, at: [1.0, 1.0] }];
        let whole = serde_json::to_value(whole).unwrap();
        let mut keys: Vec<&String> = whole.as_object().unwrap().keys().collect();
        keys.extend(whole["groups"].as_array().unwrap().iter().flat_map(|g| g.as_object().unwrap().keys()));
        for key in keys {
            assert!(page.contains(&format!("`{key}`")) || page.contains(&format!("`{key}: ")), "no word on `{key}`");
        }
        for kind in ["fan", "round", "strip", "other"] {
            assert!(serde_json::from_value::<ComponentKind>(kind.into()).is_ok() && page.contains(&format!("`{kind}`")));
        }
    }
}
