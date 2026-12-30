//! The parts there are for a plain ARGB port, by brand: every wired fan and strip
//! Candela knows, what the user needs to plug it in, and how sure its data is.
//!
//! The LEDs of a part are its component ([`super::component`]). Here are the other
//! makers' ones ([`components`]; Corsair's are in [`super::corsair_rgb`], the generic
//! ones in [`super::channels`]) and, for all of them, what a component file doesn't
//! say: the family a size belongs to, the plug, and whether the place of the first
//! LED and the direction are known ([`Order`]). [`list_value`] is the whole list as
//! the website gets it, with the fans that can't work on a plain port and why
//! ([`UNSUPPORTED`]).
//!
//! The counts and orders are facts from research (makers' pages, owners' reports
//! and other tools' data, each marked there as confirmed, from one source or
//! unknown). Angles are degrees clockwise from 12 o'clock, seen from the lit front.
//! Diameters are read off product photos. A part whose order isn't known is drawn
//! from 12 o'clock clockwise, and says so.
//!
//! These parts come after Candela's older ones in the registry, so a controller
//! that picks by LED count (a Commander CORE) starts with what it did before.

use super::channels::{self, GENERIC_PREFIX, MAX_COUNT, MAX_ENTRIES, UNIVERSAL_ID};
use super::component::{ComponentDef, ComponentKind, ComponentSet, ComponentSource, FORMAT, Fit, LedCopy, LedGroup, Shape};
use super::{corsair_rgb, lianli};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

/// What a part is, for the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PartKind {
    Fan,
    Strip,
    /// A water block or pump.
    Block,
}

/// The plug on a part's lighting cable, or on a port.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Plug {
    /// The standard 3-pin 5 V ARGB plug.
    #[default]
    Argb,
    /// Corsair's 4-pin RGB plug (the same 5 V signal).
    Corsair,
    /// NZXT's 4-pin RGB plug (the same 5 V signal).
    Nzxt,
    /// Lian Li's own plugs; Lian Li makes an adapter.
    Lianli,
}

impl Plug {
    const ALL: [Plug; 4] = [Plug::Argb, Plug::Corsair, Plug::Nzxt, Plug::Lianli];

    fn id(self) -> &'static str {
        match self {
            Plug::Argb => "argb",
            Plug::Corsair => "corsair",
            Plug::Nzxt => "nzxt",
            Plug::Lianli => "lianli",
        }
    }
}

/// What a part with plug `part` needs to go on a port with plug `port`; `None`: it
/// plugs straight in.
pub fn adapter(part: Plug, port: Plug) -> Option<&'static str> {
    if part == port {
        return None;
    }
    Some(match (part, port) {
        (Plug::Argb, Plug::Corsair) => "Needs an ARGB-to-Corsair adapter",
        (_, Plug::Corsair) => "Needs an adapter to Corsair's plug",
        (Plug::Argb, Plug::Nzxt) => "Needs an ARGB-to-NZXT adapter",
        (_, Plug::Nzxt) => "Needs an adapter to NZXT's plug",
        (_, Plug::Lianli) => "Needs an adapter to Lian Li's plug",
        (Plug::Corsair, _) => "Needs a Corsair RGB-to-ARGB adapter",
        (Plug::Nzxt, _) => "Needs NZXT's 5 V ARGB adapter",
        (Plug::Lianli, _) => "Needs Lian Li's ARGB adapter",
        (Plug::Argb, Plug::Argb) => return None,
    })
}

/// [`adapter`] for every plug a part may have, by the plug's name.
pub fn adapters(port: Plug) -> BTreeMap<&'static str, Option<&'static str>> {
    Plug::ALL.iter().map(|&p| (p.id(), adapter(p, port))).collect()
}

/// How well the place of a part's first LED and the direction are known.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Order {
    /// Two sources that don't depend on each other agree, or the maker says it.
    Confirmed,
    /// One source says it; angles may be off by some degrees.
    OneSource,
    /// Nobody does: it is drawn from 12 o'clock clockwise.
    Unknown,
    /// The user's own file says it.
    Own,
}

/// What the list says of a part besides its component.
#[derive(Clone, Copy, Debug)]
pub struct PartInfo {
    /// The same for every size of one product.
    pub family: &'static str,
    pub family_name: &'static str,
    /// Its nominal size in millimetres: a fan's side, a strip's length.
    pub size: u32,
    pub kind: PartKind,
    pub plug: Plug,
    pub order: Order,
    /// Whether the LED count is certain.
    pub leds_confirmed: bool,
    /// More words the search finds it by.
    pub words: &'static str,
    /// What to know about it, in a sentence; empty for nothing.
    pub note: &'static str,
}

/// One of the parts of this file.
struct Part {
    info: PartInfo,
    def: ComponentDef,
    /// The same part with another LED count ([`with_leds`]).
    others: Vec<Arc<ComponentDef>>,
}

/// A part in the making: a family, its brand and what its sizes share.
#[derive(Clone, Copy)]
struct Family {
    brand: &'static str,
    info: PartInfo,
}

fn family(brand: &'static str, family: &'static str, family_name: &'static str, order: Order) -> Family {
    Family {
        brand,
        info: PartInfo {
            family,
            family_name,
            size: 120,
            kind: PartKind::Fan,
            plug: Plug::Argb,
            order,
            leds_confirmed: true,
            words: "",
            note: "",
        },
    }
}

impl Family {
    fn plug(mut self, plug: Plug) -> Self {
        self.info.plug = plug;
        self
    }

    fn strip(mut self) -> Self {
        self.info.kind = PartKind::Strip;
        self
    }

    fn words(mut self, words: &'static str) -> Self {
        self.info.words = words;
        self
    }

    fn note(mut self, note: &'static str) -> Self {
        self.info.note = note;
        self
    }

    fn unsure_count(mut self) -> Self {
        self.info.leds_confirmed = false;
        self
    }

    /// One size of it.
    fn part(self, id: &str, name: &str, size: u32, kind: ComponentKind, size_mm: [f32; 2], groups: Vec<LedGroup>) -> Part {
        let order = match self.info.order {
            Order::Confirmed | Order::Own => "",
            Order::OneSource => "Where the first LED sits and which way they run rests on one source.",
            Order::Unknown => "Where the first LED sits and which way they run isn't known: turn or mirror the part until it matches.",
        };
        let description = [self.info.note, order].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" ");
        Part {
            info: PartInfo { size, ..self.info },
            def: ComponentDef {
                format: FORMAT.to_string(),
                id: id.to_string(),
                name: name.to_string(),
                vendor: self.brand.to_string(),
                kind,
                size_mm: size_mm.map(mm),
                groups,
                fits: vec![Fit::Argb.text()],
                description,
                author: "Candela".into(),
                version: 1,
                mount: None,
                copies: Vec::new(),
                upright: false,
            },
            others: Vec::new(),
        }
    }

    /// A square fan of `size` mm.
    fn fan(self, id: &str, name: &str, size: u32, groups: Vec<LedGroup>) -> Part {
        let s = size as f32;
        self.part(id, name, size, ComponentKind::Fan, [s, s], groups)
    }

    /// Fans of 120 and 140 mm with the same LEDs; `{}` in the id and name is the size.
    fn fans(self, id: &str, name: &str, groups: impl Fn(f32) -> Vec<LedGroup>) -> [Part; 2] {
        [120, 140].map(|size| self.fan(&at_size(id, size), &at_size(name, size), size, groups(size as f32)))
    }

    /// A strip of `leds` LEDs, `length` mm long, the first at the left.
    fn bar(self, id: &str, name: &str, length: u32, leds: u16) -> Part {
        let l = length as f32;
        let half = l / f32::from(leds) / 2.0;
        let group = LedGroup {
            name: "LED".into(),
            shape: Shape::Line { count: leds, from: [mm(half), 6.0], to: [mm(l - half), 6.0] },
            reverse: false,
            led_mm: 4.0,
        };
        self.strip().part(id, name, length, ComponentKind::Strip, [l, 12.0], vec![group])
    }
}

fn at_size(text: &str, size: u32) -> String {
    text.replace("{}", &size.to_string())
}

/// Millimetres to 0.01 mm.
fn mm(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
}

/// Radius of a hub ring and of a ring on the frame, as parts of a fan's side.
pub const HUB_RADIUS: f32 = 0.17;
pub const FRAME_RADIUS: f32 = 0.45;

fn ring(name: &str, s: f32, count: u16, radius: f32, start_deg: f32, clockwise: bool) -> LedGroup {
    LedGroup {
        name: name.into(),
        shape: Shape::Ring { count, center: [mm(s / 2.0); 2], radius: mm(radius * s), start_deg, clockwise },
        reverse: false,
        led_mm: 4.0,
    }
}

/// `count` LEDs round the hub of a fan of side `s`.
fn hub(s: f32, count: u16, start_deg: f32, clockwise: bool) -> LedGroup {
    ring("Hub ring", s, count, HUB_RADIUS, start_deg, clockwise)
}

/// `count` LEDs round the frame of a fan of side `s`.
fn frame(s: f32, count: u16, start_deg: f32, clockwise: bool) -> LedGroup {
    ring("Frame", s, count, FRAME_RADIUS, start_deg, clockwise)
}

fn points(name: &str, points: Vec<[f32; 2]>) -> LedGroup {
    LedGroup {
        name: name.into(),
        shape: Shape::Points { points: points.into_iter().map(|p| p.map(mm)).collect() },
        reverse: false,
        led_mm: 4.0,
    }
}

/// `count` LEDs evenly along a regular outline of `sides` sides round the centre of
/// a fan of side `s`, clockwise from the point at `start_deg`. The corners are
/// `radius` (of `s`) from the centre, one of them at `corner_deg`.
fn outline(s: f32, count: u16, sides: u16, radius: f32, corner_deg: f32, start_deg: f32) -> LedGroup {
    let step = 360.0 / f32::from(sides);
    let corner = |k: f32| {
        let a = (corner_deg + step * k).to_radians();
        [s / 2.0 + radius * s * a.sin(), s / 2.0 - radius * s * a.cos()]
    };
    // How far round the outline the start is, in sides.
    let turned = (start_deg - corner_deg).rem_euclid(360.0) / step;
    let half = (step / 2.0).to_radians();
    let start = turned.floor() + 0.5 + ((turned.fract() - 0.5) * 2.0 * half).tan() / (2.0 * half.tan());
    let at = (0..count).map(|i| {
        let t = (start + f32::from(sides) * f32::from(i) / f32::from(count)).rem_euclid(f32::from(sides));
        let ([ax, ay], [bx, by], f) = (corner(t.floor()), corner(t.floor() + 1.0), t.fract());
        [ax + (bx - ax) * f, ay + (by - ay) * f]
    });
    points("Frame", at.collect())
}

/// Lian Li's SL: 16 LEDs along the square frame.
fn sl(s: f32) -> Vec<LedGroup> {
    vec![outline(s, 16, 4, 0.63, 45.0, 0.0)]
}

/// The 12 frame LEDs of Lian Li's AL: three at each corner, clockwise from the top
/// left one.
fn al_corners(s: f32) -> LedGroup {
    let [a, b, c] = [0.05, 0.11, 0.2];
    let unit = [
        [a, c], [b, b], [c, a],
        [1.0 - c, a], [1.0 - b, b], [1.0 - a, c],
        [1.0 - a, 1.0 - c], [1.0 - b, 1.0 - b], [1.0 - c, 1.0 - a],
        [c, 1.0 - a], [b, 1.0 - b], [a, 1.0 - c],
    ];
    points("Frame", unit.iter().map(|p| p.map(|v| v * s)).collect())
}

/// A two-zone Lian Li fan (8 hub LEDs, then 12 on the frame) and the same fan with
/// both zones side by side on the wire: 12 addresses, the first 8 on the hub too.
/// Which of the two an adapter with one plug makes isn't documented.
fn two_zones(mut part: Part) -> Part {
    let mut twelve = part.def.clone();
    let hub = twelve.groups.remove(0);
    twelve.copies.retain(|c| usize::from(c.led) >= hub.shape.count());
    for c in &mut twelve.copies {
        c.led -= hub.shape.count() as u16;
    }
    twelve.copies.extend((0u16..).zip(hub.positions()).map(|(led, at)| LedCopy { led, at: at.map(mm) }));
    part.others.push(Arc::new(twelve));
    part
}

/// The SL-INF with the geometry its hub's driver draws ([`lianli::sl_inf`]).
fn sl_inf(f: Family, size: u32) -> Part {
    let k = size as f32 / lianli::sl_inf::HEIGHT;
    let leds = lianli::sl_inf::leds(0.0, 0.0);
    let (ring, strip) = leds.split_at(lianli::sl_inf::INNER_LEDS);
    let size_mm = [lianli::sl_inf::WIDTH * k, lianli::sl_inf::HEIGHT * k];
    let groups = vec![
        LedGroup {
            name: "Hub ring".into(),
            shape: Shape::Ring {
                count: ring.len() as u16,
                center: size_mm.map(|v| mm(v / 2.0)),
                radius: mm(lianli::sl_inf::HUB_RING * lianli::sl_inf::HEIGHT * k),
                start_deg: 0.0,
                clockwise: true,
            },
            reverse: false,
            led_mm: 4.0,
        },
        points("Frame strip", strip.iter().map(|l| [l.x * k, l.y * k]).collect()),
    ];
    let mut part = f.part(
        &format!("lianli.sl_inf_{size}"),
        &format!("UNI FAN SL-INF {size}"),
        size,
        ComponentKind::Fan,
        size_mm,
        groups,
    );
    part.def.copies = (0u16..)
        .zip(&leds)
        .flat_map(|(led, l)| l.copies.iter().map(move |c| LedCopy { led, at: c.map(|v| mm(v * k)) }))
        .collect();
    two_zones(part)
}

/// Several fans in one frame, `fans` of `size` mm side by side.
fn nzxt_frame(f: Family, id: &str, name: &str, size: u32, fans: u16, ultra: bool) -> Part {
    let s = size as f32;
    let (w, n) = (s * f32::from(fans), f32::from(fans));
    let mut groups = Vec::new();
    if ultra {
        // The outer track, as evenly as it goes round the whole frame.
        let count = 8 + 16 * fans;
        let (iw, ih) = (w - 0.1 * s, 0.9 * s);
        let round = 2.0 * (iw + ih);
        let at = |i: u16| {
            let d = round * (f32::from(i) + 0.5) / f32::from(count);
            let [x, y] = if d < iw {
                [d, 0.0]
            } else if d < iw + ih {
                [iw, d - iw]
            } else if d < 2.0 * iw + ih {
                [2.0 * iw + ih - d, ih]
            } else {
                [0.0, round - d]
            };
            [x + 0.05 * s, y + 0.05 * s]
        };
        groups.push(points("Track", (0..count).map(at).collect()));
    }
    for i in 0..fans {
        let mut g = hub(s, 8, 0.0, true);
        g.name = format!("Hub {}", i + 1);
        if let Shape::Ring { center, .. } = &mut g.shape {
            center[0] = mm((f32::from(i) + 0.5) * s);
        }
        groups.push(g);
    }
    if ultra {
        for i in 1..fans {
            let x = mm(f32::from(i) * s);
            groups.push(LedGroup {
                name: format!("Line {i}"),
                shape: Shape::Line { count: 8, from: [x, mm(0.15 * s)], to: [x, mm(0.85 * s)] },
                reverse: false,
                led_mm: 4.0,
            });
        }
    }
    f.part(id, name, (s * n) as u32, ComponentKind::Other, [w, s], groups)
}

fn build() -> Vec<Part> {
    use Order::{OneSource, Unknown};
    let mut out: Vec<Part> = Vec::new();

    // Lian Li: its own adapter, or the cable in a single pack.
    let ll = |id, name, order| family("Lian Li", id, name, order).plug(Plug::Lianli);
    const TWO: &str = "With an adapter that has one plug it isn't known whether the fan takes 20 LEDs (the hub, then the frame) or 12 (the hub repeats the frame's first 8). If the next fan on the port is off by 8 LEDs, choose 12.";
    out.extend(ll("lianli.sl", "UNI FAN SL", Unknown).fans("lianli.sl_{}", "UNI FAN SL {}", sl));
    out.extend(ll("lianli.sl_v2", "UNI FAN SL V2", Unknown).unsure_count().fans("lianli.sl_v2_{}", "UNI FAN SL V2 {}", sl));
    let al = |s: f32| vec![ring("Hub ring", s, 8, 0.2, 290.0, true), al_corners(s)];
    let al_family = ll("lianli.al", "UNI FAN AL", OneSource).unsure_count().note(TWO);
    out.extend(al_family.fans("lianli.al_{}", "UNI FAN AL {}", al).map(two_zones));
    let al_v2 = ll("lianli.al_v2", "UNI FAN AL V2", Unknown).unsure_count().note(TWO);
    out.extend(al_v2.fans("lianli.al_v2_{}", "UNI FAN AL V2 {}", al).map(two_zones));
    let inf = ll("lianli.sl_inf", "UNI FAN SL-INF", Unknown).unsure_count().words("infinity").note(TWO);
    out.extend([120, 140].map(|size| sl_inf(inf, size)));
    out.push(ll("lianli.st", "ST120", Unknown).fan("lianli.st_120", "ST120", 120, vec![frame(120.0, 12, 0.0, true)]));
    out.push(ll("lianli.bora_digital", "BORA Digital", Unknown).fan("lianli.bora_digital_120", "BORA Digital 120", 120, vec![frame(120.0, 12, 0.0, true)]));

    // NZXT, with the counts of its driver's accessory list.
    let nz = |id, name, order| family("NZXT", id, name, order).plug(Plug::Nzxt);
    const NZXT_PLUGS: &str = "Never connect its NZXT plug and an ARGB plug at the same time.";
    out.extend(
        nz("nzxt.f_rgb", "F RGB (2021)", OneSource)
            .words("f120 f140")
            .note(NZXT_PLUGS)
            .fans("nzxt.f{}_rgb", "F{} RGB (2021)", |s| vec![frame(s, 18, 90.0, true)]),
    );
    out.extend(
        nz("nzxt.f_rgb_duo", "F RGB Duo", OneSource)
            .words("f120 f140")
            .note("Which of its 20 LEDs are on the back isn't known.")
            .fans("nzxt.f{}_rgb_duo", "F{} RGB Duo", |s| vec![frame(s, 20, 82.0, true)]),
    );
    let core = nz("nzxt.f_rgb_core", "F RGB Core", Unknown).words("f120 f140 f240 f280 f360 f420").note(NZXT_PLUGS);
    out.extend(core.fans("nzxt.f{}_rgb_core", "F{} RGB Core", |s| vec![hub(s, 8, 0.0, true)]));
    out.push(nzxt_frame(core.unsure_count(), "nzxt.f240_rgb_core", "F240 RGB Core", 120, 2, false));
    out.push(nzxt_frame(core, "nzxt.f280_rgb_core", "F280 RGB Core", 140, 2, false));
    out.push(nzxt_frame(core, "nzxt.f360_rgb_core", "F360 RGB Core", 120, 3, false));
    out.push(nzxt_frame(core, "nzxt.f420_rgb_core", "F420 RGB Core", 140, 3, false));
    out.extend(
        family("NZXT", "nzxt.f_rgb_2026", "F RGB (2026)", Unknown)
            .words("f120 f140")
            .fans("nzxt.f{}_rgb_2026", "F{} RGB (2026)", |s| vec![hub(s, 9, 0.0, true)]),
    );
    let ultra = family("NZXT", "nzxt.f_ultra", "F Ultra RGB", Unknown).words("f120u f140u f240 f280 f360 f420");
    out.extend(ultra.fans("nzxt.f{}_ultra", "F{} Ultra RGB", |s| {
        let mut track = frame(s, 24, 0.0, true);
        track.name = "Track".into();
        vec![track, hub(s, 8, 0.0, true)]
    }));
    let ultra = ultra.note("Whether the frames with several fans have the standard ARGB plug isn't known.");
    out.push(nzxt_frame(ultra, "nzxt.f240_ultra", "F240 Ultra RGB", 120, 2, true));
    out.push(nzxt_frame(ultra, "nzxt.f280_ultra", "F280 Ultra RGB", 140, 2, true));
    out.push(nzxt_frame(ultra, "nzxt.f360_ultra", "F360 Ultra RGB", 120, 3, true));
    out.push(nzxt_frame(ultra, "nzxt.f420_ultra", "F420 Ultra RGB", 140, 3, true));
    out.extend(nz("nzxt.aer_rgb_2", "Aer RGB 2", OneSource).fans("nzxt.aer_rgb_2_{}", "Aer RGB 2 {}", |s| vec![frame(s, 8, 340.0, false)]));
    out.extend(nz("nzxt.aer_rgb", "Aer RGB", Unknown).fans("nzxt.aer_rgb_{}", "Aer RGB {}", |s| vec![frame(s, 8, 0.0, true)]));
    // Which end of NZXT's strips comes first is plain to see: the one with the cable.
    let hue = nz("nzxt.hue_2_strip", "HUE 2 LED strip", OneSource);
    for (length, leds) in [(200, 6), (250, 8), (300, 10)] {
        out.push(hue.bar(&format!("nzxt.hue_2_strip_{length}"), &format!("HUE 2 LED strip {length} mm"), length, leds));
    }
    out.push(nz("nzxt.hue_plus_strip", "HUE+ LED strip", OneSource).bar("nzxt.hue_plus_strip", "HUE+ LED strip", 300, 10));
    let glow = nz("nzxt.underglow", "HUE 2 Underglow", OneSource);
    for (length, leds) in [(200, 10), (300, 15)] {
        out.push(glow.bar(&format!("nzxt.underglow_{length}"), &format!("HUE 2 Underglow {length} mm"), length, leds));
    }
    out.push(nz("nzxt.cable_comb", "HUE 2 cable comb", Unknown).bar("nzxt.cable_comb", "HUE 2 cable comb", 110, 14));

    // The other makers' fans with the standard plug.
    let arctic = |id, name| family("Arctic", id, name, OneSource);
    out.extend(
        arctic("arctic.p_pst_argb", "P PWM PST A-RGB")
            .words("p12 p14 0db argb")
            .fans("arctic.p{}_pst_argb", "P{} PWM PST A-RGB", |s| vec![hub(s, 12, 300.0, true)])
            .map(arctic_name),
    );
    let [p12, mut p14] = arctic("arctic.p_pro_argb", "P Pro A-RGB")
        .words("p12 p14 pst reverse argb")
        .fans("arctic.p{}_pro_argb", "P{} Pro A-RGB", |s| vec![hub(s, 12, 285.0, true)])
        .map(arctic_name);
    p14.info.leds_confirmed = false;
    out.extend([p12, p14]);

    let bq = |id, name, order| family("be quiet!", id, name, order);
    let wings = bq("bequiet.light_wings", "Light Wings", OneSource).words("bequiet high-speed").note("Some of its LEDs are on the back; which ones isn't known.");
    out.push(wings.fan("bequiet.light_wings_120", "Light Wings 120", 120, vec![frame(120.0, 18, 27.0, true)]));
    out.push(wings.fan("bequiet.light_wings_140", "Light Wings 140", 140, vec![frame(140.0, 20, 30.0, true)]));
    out.extend(bq("bequiet.light_wings_lx", "Light Wings LX", Unknown).words("bequiet hs high-speed reverse").fans("bequiet.light_wings_lx_{}", "Light Wings LX {}", |s| {
        vec![hub(s, 16, 0.0, true)]
    }));

    let cm = |id, name| family("Cooler Master", id, name, OneSource);
    out.extend(
        cm("coolermaster.halo", "MF Halo")
            .words("masterfan mf120 mf140 halo2")
            .fans("coolermaster.mf{}_halo", "MF{} Halo", |s| vec![hub(s, 8, 70.0, true), frame(s, 16, 75.0, true)]),
    );
    out.extend(cm("coolermaster.sickleflow", "SickleFlow ARGB").words("reverse").fans("coolermaster.sickleflow_{}", "SickleFlow {} ARGB", |s| {
        vec![hub(s, 6, 330.0, false)]
    }));
    out.push(cm("coolermaster.mobius", "Mobius 120P ARGB").fan("coolermaster.mobius_120p", "Mobius 120P ARGB", 120, vec![hub(120.0, 8, 135.0, false)]));

    out.push(family("Corsair", "corsair.rs", "RS ARGB", Unknown).words("rs120").fan("corsair.rs120", "RS120 ARGB", 120, vec![hub(120.0, 8, 0.0, true)]));

    let dc = |id, name, order| family("DeepCool", id, name, order);
    out.push(
        dc("deepcool.fc", "FC120", OneSource)
            .note("Use the ARGB lead that comes with it.")
            .fan("deepcool.fc120", "FC120", 120, vec![hub(120.0, 6, 90.0, true)]),
    );
    out.push(dc("deepcool.fd", "FD12 ARGB", Unknown).fan("deepcool.fd12", "FD12 ARGB", 120, vec![hub(120.0, 6, 0.0, true)]));
    out.push(dc("deepcool.cf", "CF120", Unknown).note("The CF120 Plus is another fan.").fan("deepcool.cf120", "CF120", 120, vec![frame(120.0, 12, 0.0, true)]));

    out.push(
        family("Enermax", "enermax.hf", "HF120 ARGB", Unknown).fan("enermax.hf120", "HF120 ARGB", 120, vec![hub(120.0, 12, 0.0, true)]),
    );

    let fd = |id, name, order| family("Fractal Design", id, name, order);
    out.push(fd("fractal.aspect", "Aspect 12 RGB", OneSource).words("pwm argb").fan("fractal.aspect_12", "Aspect 12 RGB", 120, vec![hub(120.0, 6, 90.0, true)]));
    out.push(fd("fractal.prisma", "Prisma AL", Unknown).words("al-12").fan("fractal.prisma_al_12", "Prisma AL-12", 120, vec![hub(120.0, 6, 0.0, true)]));
    out.push(fd("fractal.prisma", "Prisma AL", Unknown).words("al-14").fan("fractal.prisma_al_14", "Prisma AL-14", 140, vec![hub(140.0, 6, 0.0, true)]));
    out.push(fd("fractal.prisma", "Prisma AL", OneSource).words("al-18").fan("fractal.prisma_al_18", "Prisma AL-18", 180, vec![hub(180.0, 12, 350.0, false)]));

    // A six-sided ring; a flat side at the top.
    let hexagon = |s: f32, leds, start| vec![outline(s, leds, 6, 0.47, 30.0, start)];
    let ax = family("Montech", "montech.ax", "AX ARGB", OneSource).words("pwm");
    out.push(ax.fan("montech.ax120", "AX120 ARGB", 120, hexagon(120.0, 20, 326.0)));
    out.push(ax.fan("montech.ax140", "AX140 ARGB", 140, hexagon(140.0, 24, 324.0)));
    let rx = family("Montech", "montech.rx", "RX ARGB", Unknown).words("pwm reverse");
    out.push(rx.fan("montech.rx120", "RX120 ARGB", 120, hexagon(120.0, 20, 0.0)));
    out.push(rx.fan("montech.rx140", "RX140 ARGB", 140, hexagon(140.0, 24, 0.0)));

    out.extend(family("Phanteks", "phanteks.m25", "M25 D-RGB", Unknown).words("argb").fans("phanteks.m25_{}", "M25-{} D-RGB", |s| {
        vec![hub(s, 12, 0.0, true)]
    }));

    out.push(
        family("Thermalright", "thermalright.tl_c12c", "TL-C12C-S", OneSource)
            .words("argb x3")
            .fan("thermalright.tl_c12c_s", "TL-C12C-S", 120, vec![hub(120.0, 8, 340.0, false)]),
    );

    let tt = |id, name, order| family("Thermaltake", id, name, order).words("sync tt premium");
    out.push(tt("thermaltake.swafan_ex", "SWAFAN EX ARGB Sync", OneSource).fan(
        "thermaltake.swafan_ex12",
        "SWAFAN EX12 ARGB Sync",
        120,
        vec![frame(120.0, 14, 27.0, true), hub(120.0, 6, 0.0, true)],
    ));
    out.extend(tt("thermaltake.ct", "CT ARGB Sync", Unknown).fans("thermaltake.ct{}", "CT{} ARGB Sync", |s| vec![hub(s, 9, 0.0, true)]));
    let pure = tt("thermaltake.pure", "Pure ARGB Sync", Unknown);
    for (name, size) in [("12", 120), ("14", 140), ("20", 200)] {
        let s = size as f32;
        out.push(pure.fan(&format!("thermaltake.pure_{name}"), &format!("Pure {name} ARGB Sync"), size, vec![frame(s, 9, 0.0, true)]));
    }
    out
}

/// Arctic names its fans by centimetres: P12 and P14.
fn arctic_name(mut p: Part) -> Part {
    let long = format!("P{}", p.info.size);
    p.def.name = p.def.name.replacen(&long, &format!("P{}", p.info.size / 10), 1);
    p.def.id = p.def.id.replacen(&long.to_lowercase(), &format!("p{}", p.info.size / 10), 1);
    p
}

fn all() -> &'static [Part] {
    static PARTS: OnceLock<Vec<Part>> = OnceLock::new();
    PARTS.get_or_init(build)
}

/// The parts of this file as components: they fit [`Fit::Argb`] only.
pub fn components() -> Vec<ComponentDef> {
    all().iter().map(|p| p.def.clone()).collect()
}

fn find(id: &str) -> Option<&'static Part> {
    all().iter().find(|p| p.def.id == id)
}

/// Whether `id` is one of the parts of this file.
pub fn added(id: &str) -> bool {
    find(id).is_some()
}

/// Whether `def` in `set` is one of the parts of this file (and not a file of the
/// user's in its place).
pub fn is_added(set: &ComponentSet, def: &ComponentDef) -> bool {
    added(&def.id) && set.get(&def.id).is_some_and(|r| r.source == ComponentSource::BuiltIn)
}

/// The part `id` with `leds` LEDs instead of its usual count, for a part whose count
/// can be chosen.
pub fn with_leds(id: &str, leds: u16) -> Option<Arc<ComponentDef>> {
    find(id)?.others.iter().find(|d| d.led_count() == usize::from(leds)).cloned()
}

/// What the list says of one of Candela's own parts besides its component.
pub fn info(def: &ComponentDef) -> Option<PartInfo> {
    if let Some(p) = find(&def.id) {
        return Some(p.info);
    }
    if let Some(id) = def.id.strip_prefix(GENERIC_PREFIX) {
        let size = def.size_mm[0] as u32;
        let count = id.rsplit('_').next().unwrap_or_default();
        let (family, family_name) = match count {
            "8" => ("generic.argb.fan_8", "ARGB fan, 8 LEDs"),
            "12" => ("generic.argb.fan_12", "ARGB fan, 12 LEDs"),
            "16" => ("generic.argb.fan_16", "ARGB fan, 16 LEDs"),
            _ => ("generic.argb.fan_24", "ARGB fan, 24 LEDs"),
        };
        return Some(PartInfo { size, ..self::family("", family, family_name, Order::Unknown).info });
    }
    let id = def.id.strip_prefix(corsair_rgb::ID_PREFIX)?;
    use Order::{Confirmed, OneSource, Unknown};
    use PartKind::{Block, Fan, Strip};
    let size = def.size_mm[0] as u32;
    // The size is the end of a fan's and of an LS100's id.
    let stem = id.strip_suffix(&size.to_string()).unwrap_or(id);
    let (family, family_name, kind, order, words, note) = match stem {
        "ql" => ("corsair.rgb.ql", "QL RGB", Fan, Confirmed, "", "Which way its 4 front hub LEDs run is disputed."),
        "ll" => ("corsair.rgb.ll", "LL RGB", Fan, Confirmed, "", ""),
        "hd" => ("corsair.rgb.hd", "HD RGB", Fan, OneSource, "", ""),
        "elite_8led_" => ("corsair.rgb.elite_8led", "SP RGB ELITE / PRO", Fan, Confirmed, "ar120 af slim 8-led", "The SP120 RGB of 2017 is another fan, which a plain port can't light."),
        "ml_elite" => ("corsair.rgb.ml_elite", "ML RGB ELITE", Fan, Confirmed, "", ""),
        "af_elite" => ("corsair.rgb.af_elite", "AF RGB ELITE", Fan, Confirmed, "", ""),
        "ml_pro" => ("corsair.rgb.ml_pro", "ML PRO RGB", Fan, Unknown, "", ""),
        "rgb_led_strip" => ("corsair.rgb.rgb_led_strip", "RGB LED strip", Strip, Confirmed, "lighting node pro expansion kit", ""),
        "ls100_" => ("corsair.rgb.ls100", "LS100 strip", Strip, Confirmed, "", ""),
        "lc100_triangle" => ("corsair.rgb.lc100", "LC100 triangle", Strip, OneSource, "", "One entry for each triangle."),
        "xc7_block" => ("corsair.rgb.xc7", "XC7 / XC9 RGB block", Block, Unknown, "hydro x cpu water", ""),
        "xc5_block" => ("corsair.rgb.xc5", "XC5 / XC8 RGB block", Block, Unknown, "hydro x cpu water pro", ""),
        "xd5" => ("corsair.rgb.xd5", "XD5 RGB pump/res", Block, OneSource, "hydro x reservoir water", ""),
        "xd3" => ("corsair.rgb.xd3", "XD3 RGB pump/res", Block, Unknown, "hydro x reservoir water", ""),
        "xg7_block" => ("corsair.rgb.xg7", "XG7 / XG5 RGB block", Block, Unknown, "hydro x gpu water", ""),
        _ => return None,
    };
    Some(PartInfo { family, family_name, size, kind, plug: Plug::Corsair, order, leds_confirmed: true, words, note })
}

/// A fan (or pump head) that a plain ARGB port can't light, for the search.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Unsupported {
    pub brand: &'static str,
    pub name: &'static str,
    pub kind: PartKind,
    /// Why, in a few words.
    pub reason: &'static str,
    pub words: &'static str,
}

const fn no(brand: &'static str, name: &'static str, reason: &'static str, words: &'static str) -> Unsupported {
    Unsupported { brand, name, kind: PartKind::Fan, reason, words }
}

const LINK: &str = "Only works on an iCUE LINK hub";
const RADIO: &str = "Lit by radio: it has no lighting cable";
const NINE_PIN: &str = "Thermaltake's 9-pin plug: only its own controller";
const CORE_ONLY: &str = "Only plugs into a Commander CORE";

/// What a plain port can't light, and why.
pub const UNSUPPORTED: &[Unsupported] = &[
    no("Corsair", "iCUE LINK QX RGB", LINK, "qx120 qx140"),
    no("Corsair", "iCUE LINK LX RGB", LINK, "lx120 lx140"),
    no("Corsair", "iCUE LINK RX RGB", LINK, "rx120 rx140 max"),
    no("Corsair", "SP120 RGB (2017)", "One colour for the whole fan, and only on Corsair's own hub", "sp"),
    Unsupported { kind: PartKind::Block, ..no("Corsair", "ELITE CAPELLIX pump head", CORE_ONLY, "h100i h115i h150i h170i xt") },
    Unsupported { kind: PartKind::Block, ..no("Corsair", "ELITE LCD pump head", CORE_ONLY, "h100i h115i h150i h170i xt") },
    no("Lian Li", "UNI FAN TL", "Only works on its own controller", "tl120 tl140 lcd"),
    no("Lian Li", "UNI FAN SL Wireless", RADIO, "sl v3 v4"),
    no("Lian Li", "UNI FAN SL-INF Wireless", RADIO, "infinity"),
    no("Lian Li", "UNI FAN CL Wireless", RADIO, "cl120"),
    no("Lian Li", "UNI FAN TL Wireless", RADIO, "tl120 lcd"),
    no("Lian Li", "UNI FAN FLEX", "How many LEDs its ARGB cable takes isn't known: use a universal fan and count them", "sl cl tl sl-inf"),
    no("Thermaltake", "Riing Plus", NINE_PIN, "12 14"),
    no("Thermaltake", "Riing Duo", NINE_PIN, "12 14"),
    no("Thermaltake", "Riing Trio", NINE_PIN, "12 14"),
    no("Thermaltake", "Riing Quad", NINE_PIN, "12 14"),
    no("Thermaltake", "Pure Plus", NINE_PIN, "12 14"),
];

/// `[x, y, x, y, ...]` in tenths of a millimetre's precision.
fn flat(points: impl IntoIterator<Item = [f32; 2]>) -> Vec<f64> {
    points.into_iter().flatten().map(|v| (f64::from(v) * 10.0).round() / 10.0).collect()
}

/// A layout's LEDs as the list has them.
fn leds_value(def: &ComponentDef) -> Value {
    let mut v = json!({
        "leds": def.led_count(),
        "at": flat(def.positions(false)),
    });
    if !def.copies.is_empty() {
        v["copies"] = def.copies.iter().map(|c| json!([c.led, flat([c.at])])).map(|v| json!([v[0], v[1][0], v[1][1]])).collect();
    }
    v
}

/// The whole list, for a picker: every part that fits a plain port, what doesn't
/// and why, and what the universal part takes. It holds nothing about a port, so it
/// is sent once ([`unfit`] and [`adapters`] have the port's side).
pub fn list_value(set: &ComponentSet) -> Value {
    let parts: Vec<Value> = set
        .all_for_argb(None)
        .iter()
        .map(|def| {
            let own = set.get(&def.id).is_some_and(|r| r.source == ComponentSource::User);
            let info = if own { None } else { info(def) };
            let mut v = leds_value(def);
            v["id"] = json!(def.id);
            v["title"] = json!(def.name);
            v["brand"] = json!(def.vendor);
            v["box_mm"] = json!(flat([def.size_mm]));
            v["generic"] = json!(def.id.starts_with(GENERIC_PREFIX));
            v["own"] = json!(own);
            match info {
                Some(i) => {
                    v["family"] = json!(i.family);
                    v["name"] = json!(i.family_name);
                    v["kind"] = json!(i.kind);
                    v["size_mm"] = json!(i.size);
                    v["plug"] = json!(i.plug);
                    v["order"] = json!(i.order);
                    v["order_known"] = json!(i.order != Order::Unknown);
                    v["leds_confirmed"] = json!(i.leds_confirmed);
                    v["words"] = json!(i.words);
                    v["note"] = json!(i.note);
                }
                None => {
                    v["family"] = json!(def.id);
                    v["name"] = json!(def.name);
                    v["kind"] = json!(match def.kind {
                        ComponentKind::Fan => PartKind::Fan,
                        ComponentKind::Round => PartKind::Block,
                        ComponentKind::Strip | ComponentKind::Other => PartKind::Strip,
                    });
                    v["size_mm"] = json!(def.size_mm[0].round() as u32);
                    v["plug"] = json!(if def.fits(Fit::CorsairRgb) { Plug::Corsair } else { Plug::Argb });
                    v["order"] = json!(Order::Own);
                    v["order_known"] = json!(true);
                    v["leds_confirmed"] = json!(true);
                    v["words"] = json!("");
                    v["note"] = json!("");
                }
            }
            let others: Vec<Value> = match find(&def.id) {
                Some(p) if !own => p.others.iter().map(|d| leds_value(d)).collect(),
                _ => Vec::new(),
            };
            if !others.is_empty() {
                v["other_counts"] = json!(others);
            }
            v
        })
        .collect();
    json!({
        "parts": parts,
        "unsupported": UNSUPPORTED,
        "universal": {
            "component": UNIVERSAL_ID,
            "kinds": ["fan", "strip"],
            "sizes_mm": channels::UNIVERSAL_SIZES,
            "length_mm": [channels::MIN_LENGTH_MM, channels::MAX_LENGTH_MM],
            "shapes": ["centre", "frame", "both", "sides"],
            "centre_radius": HUB_RADIUS,
            "frame_radius": FRAME_RADIUS,
            "max_name": channels::MAX_NAME,
        },
        "max_entries": MAX_ENTRIES,
        "max_count": MAX_COUNT,
    })
}

/// The parts that have too many LEDs for a port of `max_leds` even alone, by id with
/// the reason. `fixed`: the controller decides the port's size.
pub fn unfit(set: &ComponentSet, max_leds: usize, fixed: bool) -> BTreeMap<String, String> {
    set.all_for_argb(None)
        .iter()
        .filter_map(|def| {
            // The fewest LEDs it can be set to.
            let own = !is_added(set, def);
            let others = find(&def.id).filter(|_| !own).map(|p| p.others.iter().map(|d| d.led_count()).min());
            let least = others.flatten().map_or(def.led_count(), |n| n.min(def.led_count()));
            (least > max_leds).then(|| {
                let has = if fixed { "has" } else { "takes" };
                (def.id.clone(), format!("{least} LEDs: this port {has} {max_leds}"))
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_part_is_valid_known_and_of_its_own_name() {
        let set = ComponentSet::with_builtins();
        for p in all() {
            for def in std::iter::once(&p.def).chain(p.others.iter().map(|d| &**d)) {
                def.validate().unwrap_or_else(|e| panic!("{}: {e}", def.id));
                assert!(def.fits(Fit::Argb) && !def.fits(Fit::CorsairRgb), "{}", def.id);
                assert_eq!(def.id, p.def.id);
            }
        }
        let parts = set.all_for_argb(None);
        for (i, a) in parts.iter().enumerate() {
            assert!(info(a).is_some(), "{} isn't described", a.id);
            // A Commander CORE's choices are saved by name.
            let twin = parts[..i].iter().find(|b| b.name == a.name);
            assert!(twin.is_none(), "{} and {} have one name", a.id, twin.unwrap().id);
        }
        // Families: one brand, one name, a size only once.
        let mut families: BTreeMap<&str, Vec<(&str, PartInfo)>> = BTreeMap::new();
        for d in &parts {
            let i = info(d).unwrap();
            families.entry(i.family).or_default().push((&d.vendor, i));
        }
        for (f, list) in families {
            for (k, (brand, i)) in list.iter().enumerate() {
                assert_eq!((*brand, i.family_name), (list[0].0, list[0].1.family_name), "{f}");
                assert!(list[..k].iter().all(|(_, o)| o.size != i.size), "{f} has {} twice", i.size);
            }
        }
    }

    #[test]
    fn the_counts_are_the_researched_ones() {
        let set = ComponentSet::with_builtins();
        for (id, leds) in [
            ("lianli.sl_120", 16),
            ("lianli.sl_v2_140", 16),
            ("lianli.al_120", 20),
            ("lianli.al_v2_140", 20),
            ("lianli.sl_inf_120", 20),
            ("lianli.sl_inf_140", 20),
            ("nzxt.f120_rgb", 18),
            ("nzxt.f140_rgb_duo", 20),
            ("nzxt.f120_rgb_core", 8),
            ("nzxt.f360_ultra", 96),
            ("nzxt.f240_ultra", 64),
            ("arctic.p12_pst_argb", 12),
            ("arctic.p14_pro_argb", 12),
            ("bequiet.light_wings_120", 18),
            ("bequiet.light_wings_140", 20),
            ("coolermaster.mf120_halo", 24),
            ("montech.ax120", 20),
            ("montech.rx140", 24),
            ("thermaltake.swafan_ex12", 20),
            ("fractal.prisma_al_18", 12),
        ] {
            assert_eq!(set.get(id).unwrap_or_else(|| panic!("{id}")).def.led_count(), leds, "{id}");
        }
        assert_eq!(set.get("arctic.p12_pst_argb").unwrap().def.name, "P12 PWM PST A-RGB");
    }

    #[test]
    fn two_zone_fans_can_have_twelve_leds_with_the_hub_repeating_the_frame() {
        for id in ["lianli.al_120", "lianli.al_v2_140", "lianli.sl_inf_120", "lianli.sl_inf_140"] {
            let twenty = &find(id).unwrap().def;
            let twelve = with_leds(id, 12).unwrap();
            assert_eq!(twelve.positions(false), twenty.positions(false)[8..], "{id}");
            let hub: Vec<_> = twelve.copies.iter().filter(|c| twenty.positions(false)[..8].iter().any(|p| (p[0] - c.at[0]).abs() < 0.01 && (p[1] - c.at[1]).abs() < 0.01)).collect();
            assert_eq!(hub.iter().map(|c| c.led).collect::<Vec<_>>(), (0..8).collect::<Vec<_>>(), "{id}");
        }
        assert!(with_leds("lianli.al_120", 13).is_none() && with_leds("lianli.sl_120", 12).is_none());
        // The SL-INF is the driver's own drawing, its bottom strip a copy of the top.
        let d = &find("lianli.sl_inf_120").unwrap().def;
        for (l, p) in lianli::sl_inf::leds(0.0, 0.0).iter().zip(d.positions(false)) {
            assert!((l.x - p[0]).abs() < 0.02 && (l.y - p[1]).abs() < 0.02, "{l:?} {p:?}");
        }
        assert_eq!(d.copies.len(), 12);
    }

    #[test]
    fn an_outline_starts_at_its_angle_and_stays_in_the_fan() {
        for (sides, corner) in [(4, 45.0), (6, 30.0)] {
            for start in [0.0f32, 45.0, 90.0, 200.0, 326.0] {
                let p = outline(120.0, 20, sides, 0.47, corner, start).positions();
                let deg = (p[0][0] - 60.0).atan2(60.0 - p[0][1]).to_degrees().rem_euclid(360.0);
                assert!((deg - start).abs() < 0.5, "{sides} sides from {start}: {deg}");
                let next = (p[1][0] - 60.0).atan2(60.0 - p[1][1]).to_degrees().rem_euclid(360.0);
                assert!((next - start).rem_euclid(360.0) < 60.0, "clockwise");
                assert!(p.iter().flatten().all(|v| (0.0..=120.0).contains(v)));
            }
        }
    }

    #[test]
    fn the_list_says_what_is_uncertain_and_what_cant_work() {
        let mut set = ComponentSet::with_builtins();
        let v = list_value(&set);
        let list = v["parts"].as_array().unwrap().clone();
        let part = |id: &str| list.iter().find(|p| p["id"] == id).unwrap_or_else(|| panic!("{id}")).clone();
        let sl = part("lianli.sl_120");
        assert_eq!((sl["brand"].as_str(), sl["name"].as_str(), sl["title"].as_str()), (Some("Lian Li"), Some("UNI FAN SL"), Some("UNI FAN SL 120")));
        assert_eq!((sl["order_known"].clone(), sl["plug"].clone(), sl["leds"].clone()), (json!(false), json!("lianli"), json!(16)));
        assert_eq!(sl["at"].as_array().unwrap().len(), 32);
        let al = part("lianli.al_120");
        assert_eq!((al["order"].clone(), al["leds_confirmed"].clone()), (json!("one_source"), json!(false)));
        assert_eq!(al["other_counts"][0]["leds"], 12);
        assert_eq!(part("corsair.rgb.ql120")["order"], "confirmed");
        assert_eq!(part("corsair.rgb.lc100_triangle")["kind"], "strip");
        // The pump heads are only in the other list, with why.
        assert!(list.iter().all(|p| !p["id"].as_str().unwrap().ends_with("_pump")));
        let no = v["unsupported"].as_array().unwrap();
        assert!(no.iter().any(|u| u["name"] == "ELITE LCD pump head" && u["kind"] == "block"));
        assert!(no.iter().all(|u| !u["reason"].as_str().unwrap().is_empty()));
        assert_eq!(v["universal"]["component"], UNIVERSAL_ID);
        let size = v.to_string().len();
        assert!(size < 120_000, "{size} bytes");

        // A file of the user's with the id of one of them is the user's part.
        let mut mine = (*set.get("lianli.al_120").unwrap().def).clone();
        mine.name = "Mine".into();
        set.add(mine, ComponentSource::User);
        let v = list_value(&set);
        let mine = v["parts"].as_array().unwrap().iter().find(|p| p["id"] == "lianli.al_120").unwrap();
        assert_eq!((mine["own"].clone(), mine["name"].clone(), mine["order"].clone()), (json!(true), json!("Mine"), json!("own")));
        assert!(mine.get("other_counts").is_none());
    }

    #[test]
    fn a_port_says_what_it_needs_and_what_is_too_long_for_it() {
        let set = ComponentSet::with_builtins();
        assert_eq!(json!(adapters(Plug::Argb)), json!({ "argb": null, "corsair": "Needs a Corsair RGB-to-ARGB adapter", "nzxt": "Needs NZXT's 5 V ARGB adapter", "lianli": "Needs Lian Li's ARGB adapter" }));
        let small = unfit(&set, 12, false);
        assert_eq!(small["corsair.rgb.ql120"], "34 LEDs: this port takes 12");
        assert!(!small.contains_key("lianli.al_120"), "it can be set to 12");
        assert_eq!(unfit(&set, 12, true)["corsair.rgb.ql120"], "34 LEDs: this port has 12");
        assert!(unfit(&set, 204, false).is_empty());
        assert_eq!(adapters(Plug::Nzxt)["nzxt"], None);
    }
}
