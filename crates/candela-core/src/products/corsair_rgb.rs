//! Corsair's older RGB channels and ports, and what plugs into them: the fans,
//! strips and water-cooling parts a Lighting Node PRO or CORE, a Commander PRO or a
//! Commander CORE drives over a plain ARGB data line.
//!
//! None of these controllers knows what is attached (a Commander CORE knows only how
//! many LEDs hang on each port), so Candela's layouts for them are components
//! ([`super::component`]) that fit `corsair_rgb`: picked by hand on a channel, as in
//! iCUE's Lighting Setup ([`super::channels`], where they fit as plain ARGB parts
//! on every other controller's plain ports too), or matched by their LED count on
//! a Commander CORE's ports.
//!
//! # Candela's own layouts ([`components`])
//!
//! Facts from the research note `corsair-rgb-devices.md`: the LED counts agree
//! across two to four sources each; where each ring starts and which way it runs
//! (seen from the front, the intake side; pump heads and blocks from above) rests
//! on one or two sources, and where they disagree the note's suggested value is
//! used (ML PRO, the QL's front hub, the CAPELLIX cross). Diameters come from
//! product photos, the 140 mm fans' are scaled from the 120 mm ones, and the
//! positions on the Hydro X parts are guesses. iCUE itself lets the user turn each
//! fan in 90° steps, so a fan mounted another way round needs its part rotated on
//! the canvas, or a copy of the layout with another start. No controller can tell a
//! 120 mm fan from its 140 mm sibling: the 120 mm one comes first.

use super::component::{ComponentDef, ComponentKind, FORMAT, Fit, LedGroup, Shape};

/// Where Candela's own layouts for these channels start their ids.
pub const ID_PREFIX: &str = "corsair.rgb.";

/// Millimetres to 0.01 mm, so the layouts read cleanly in the editor.
fn mm(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
}

/// A ring of `count` LEDs starting at `start_deg` (12 o'clock is 0).
fn ring(name: &str, count: u16, center: [f32; 2], radius: f32, start_deg: f32, clockwise: bool, led_mm: f32) -> LedGroup {
    LedGroup {
        name: name.into(),
        shape: Shape::Ring {
            count,
            center: center.map(mm),
            radius: mm(radius),
            start_deg,
            clockwise,
        },
        reverse: false,
        led_mm,
    }
}

fn line(name: &str, count: u16, from: [f32; 2], to: [f32; 2], led_mm: f32) -> LedGroup {
    LedGroup {
        name: name.into(),
        shape: Shape::Line {
            count,
            from: from.map(mm),
            to: to.map(mm),
        },
        reverse: false,
        led_mm,
    }
}

fn points(name: &str, points: Vec<[f32; 2]>, led_mm: f32) -> LedGroup {
    LedGroup {
        name: name.into(),
        shape: Shape::Points {
            points: points.into_iter().map(|p| p.map(mm)).collect(),
        },
        reverse: false,
        led_mm,
    }
}

fn layout(id: &str, name: &str, kind: ComponentKind, size_mm: [f32; 2], groups: Vec<LedGroup>, description: &str) -> ComponentDef {
    ComponentDef {
        format: FORMAT.to_string(),
        id: format!("{ID_PREFIX}{id}"),
        name: name.into(),
        vendor: "Corsair".into(),
        kind,
        size_mm: size_mm.map(mm),
        groups,
        fits: vec![Fit::CorsairRgb.text()],
        description: description.into(),
        author: "Candela".into(),
        version: 1,
        // A pump head and a CPU block (XC5, XC7) sit on the CPU socket.
        mount: (id.ends_with("_pump") || id.starts_with("xc")).then(|| "cpu".to_string()),
        copies: Vec::new(),
        upright: false,
    }
}

const TURN: &str = "Where the first LED sits depends on how the fan is mounted: turn its part on the canvas, or copy this layout and change where the rings start.";

/// A fan of `size` mm (120 or 140) with `groups` made for a 120 mm frame, scaled.
fn fan(id: &str, name: &str, size: f32, groups: impl Fn(f32, [f32; 2]) -> Vec<LedGroup>, description: &str) -> ComponentDef {
    let s = size / 120.0;
    let c = [size / 2.0; 2];
    layout(
        &format!("{id}{}", size as u32),
        &name.replace("{size}", &format!("{}", size as u32)),
        ComponentKind::Fan,
        [size, size],
        groups(s, c),
        description,
    )
}

/// A strip of `count` LEDs `length` mm long, LED 1 at the input end (left).
fn strip(id: &str, name: &str, count: u16, length: f32, description: &str) -> ComponentDef {
    let pitch = length / f32::from(count);
    let h = 12.0;
    layout(
        id,
        name,
        ComponentKind::Strip,
        [length, h],
        vec![line("LED", count, [pitch / 2.0, h / 2.0], [length - pitch / 2.0, h / 2.0], 4.0)],
        description,
    )
}

/// The ELITE CAPELLIX pump head's 29 LEDs on its 7 × 7 grid, seen from above, in
/// data order (research §3.15): the inner corners, the inner cross, the centre, the
/// middle ring and the outer ring, each counter-clockwise.
fn capellix() -> ComponentDef {
    let size = 64.0;
    let cell = 9.0;
    let at = |col: u8, row: u8| [5.0 + f32::from(col) * cell, 5.0 + f32::from(row) * cell];
    let inner = [(2, 2), (2, 4), (4, 4), (4, 2)];
    let cross = [(2, 3), (3, 4), (4, 3), (3, 2)];
    let middle = [(1, 3), (1, 5), (3, 5), (5, 5), (5, 3), (5, 1), (3, 1), (1, 1)];
    let outer = [(0, 2), (0, 4), (0, 6), (2, 6), (4, 6), (6, 6), (6, 4), (6, 2), (6, 0), (4, 0), (2, 0), (0, 0)];
    let pts = |cells: &[(u8, u8)]| cells.iter().map(|&(c, r)| at(c, r)).collect::<Vec<_>>();
    layout(
        "elite_capellix_pump",
        "ELITE CAPELLIX pump head",
        ComponentKind::Other,
        [size, size],
        vec![
            points("Inner corner", pts(&inner), 3.0),
            points("Inner cross", pts(&cross), 3.0),
            points("Centre", vec![at(3, 3)], 3.0),
            points("Middle ring", pts(&middle), 3.0),
            points("Outer ring", pts(&outer), 3.0),
        ],
        "The pump head of the ELITE CAPELLIX and CAPELLIX XT coolers on a COMMANDER CORE: 29 LEDs on a 7 × 7 grid seen from above (Corsair advertises 33 LEDs; the controller addresses 29). OpenRGB and OpenLinkHub agree on the order; for the inner cross SignalRGB runs the other way, which is used here as every other part runs counter-clockwise. Which edge of the cap is at the top is not known.",
    )
}

/// Which controllers a device of Candela's own layouts plugs into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plugs {
    /// A fan: a Commander CORE's RGB port, or a Lighting Node's or Commander PRO's
    /// channel (on an RGB Fan LED Hub).
    Both,
    /// A pump head: only a Commander CORE's AIO port.
    CommanderCore,
    /// A strip, a triangle or a Hydro X part: only a Lighting Node's or Commander
    /// PRO's channel (or the CORE XT's 3-pin port, which iCUE sets up).
    Channels,
}

/// Whether `id` is one of Candela's pump heads: a cooler's own part, which plugs into
/// a Commander CORE and nothing else. They aren't offered on plain ports; a setup
/// saved with one still loads.
pub fn only_on_a_commander_core(id: &str) -> bool {
    id.strip_prefix(ID_PREFIX).is_some_and(|rest| rest.ends_with("_pump"))
}

/// Where the device of one of Candela's own layouts plugs in.
pub fn plugs(def: &ComponentDef) -> Plugs {
    match (def.kind, def.id.ends_with("_pump")) {
        (_, true) => Plugs::CommanderCore,
        (ComponentKind::Fan, _) => Plugs::Both,
        _ => Plugs::Channels,
    }
}

/// Candela's own layouts for Corsair's older RGB channels and ports, in the order
/// a Commander CORE's port offers them (the first with a port's LED count is its
/// default).
pub fn components() -> Vec<ComponentDef> {
    let mut out = Vec::new();
    for size in [120.0, 140.0] {
        out.push(fan(
            "ql",
            "QL{size} RGB",
            size,
            |s, c| {
                vec![
                    ring("Front hub", 4, c, 18.0 * s, 0.0, true, 3.5),
                    ring("Back hub", 6, c, 15.0 * s, 30.0, true, 3.0),
                    ring("Front ring", 12, c, 56.0 * s, 345.0, true, 4.0),
                    ring("Back ring", 12, c, 51.0 * s, 330.0, true, 3.5),
                ]
            },
            &format!("34 LEDs: the hub's front 4 and back 6, then the frame's front 12 and back 12 (the back rings drawn just inside the front ones). The front hub's direction is disputed. {TURN}"),
        ));
    }
    for size in [120.0, 140.0] {
        out.push(fan(
            "ll",
            "LL{size} RGB",
            size,
            |s, c| vec![ring("Hub", 4, c, 18.0 * s, 0.0, false, 3.5), ring("Ring", 12, c, 54.0 * s, 300.0, false, 4.0)],
            &format!("16 LEDs: 4 round the hub, then 12 round the frame, both counter-clockwise. A COMMANDER CORE reports an RGB ELITE pump head, an XC7 block, an XD3 or an XG7 alike. {TURN}"),
        ));
    }
    for size in [120.0, 140.0] {
        out.push(fan(
            "hd",
            "HD{size} RGB",
            size,
            |s, c| vec![ring("Ring", 12, c, 55.0 * s, 45.0, false, 4.0)],
            &format!("12 LEDs in the clear frame round the blades, the first beside the cable, counter-clockwise (one hardware test). {TURN}"),
        ));
    }
    for size in [120.0, 140.0] {
        out.push(fan(
            "elite_8led_",
            "RGB ELITE fan {size} (8 LEDs)",
            size,
            |s, c| vec![ring("Hub", 8, c, 19.0 * s, 67.5, true, 3.5)],
            &format!("iCUE's \"8-LED series\": SP RGB ELITE, SP RGB PRO, ML RGB ELITE, AF RGB ELITE and AR120 fans, 8 LEDs round the hub. A COMMANDER CORE reports an XC5 or XC8 block alike. {TURN}"),
        ));
    }
    // The 8-LED fans that come in the coolers' boxes, so a cooler's ports can start
    // with them (`docs/protocols/corsair-commander-core-lcd.md`, sections 9.2 and 10):
    // drawn as the 8-LED fan above, as the controller can't tell them apart.
    for (id, family, cooler) in [
        ("ml_elite", "ML", "ELITE LCD coolers (and the ML RGB fans of ELITE CAPELLIX coolers)"),
        ("af_elite", "AF", "ELITE LCD XT coolers"),
    ] {
        for size in [120.0, 140.0] {
            out.push(fan(
                id,
                &format!("{family}{{size}} RGB ELITE"),
                size,
                |s, c| vec![ring("Hub", 8, c, 19.0 * s, 67.5, true, 3.5)],
                &format!("The {family} RGB ELITE fan, in the box with the {cooler}: 8 LEDs round the hub, drawn as the other 8-LED fans (the controller reports every one of them alike). {TURN}"),
            ));
        }
    }
    for size in [120.0, 140.0] {
        out.push(fan(
            "ml_pro",
            "ML{size} PRO RGB",
            size,
            |s, c| vec![ring("Hub", 4, c, 20.0 * s, 0.0, false, 4.0)],
            &format!("4 LEDs round the hub (iCUE's \"4-LED\" fans); the sources disagree on the direction. {TURN}"),
        ));
    }
    out.push(strip(
        "rgb_led_strip",
        "RGB LED strip (410 mm)",
        10,
        410.0,
        "The strip of the Lighting Node PRO and the Lighting PRO Expansion Kit: 10 LEDs over 410 mm, LED 1 at the end with the cable.",
    ));
    for (length, leds) in [(250.0, 15), (350.0, 21), (450.0, 27), (1400.0, 84)] {
        out.push(strip(
            &format!("ls100_{}", length as u32),
            &format!("LS100 strip {} mm", length as u32),
            leds,
            length,
            "An iCUE LS100 smart lighting strip on a Lighting Node PRO or Commander PRO channel: 60 LEDs a metre, LED 1 at the end with the cable.",
        ));
    }
    // An LC100 triangle, apex up: 3 LEDs on each edge (its size isn't published).
    let (w, h) = (70.0, 62.0);
    let (apex, left, right) = ([w / 2.0, 4.0], [4.0, h - 4.0], [w - 4.0, h - 4.0]);
    let along = |a: [f32; 2], b: [f32; 2]| -> Vec<[f32; 2]> {
        [1.0 / 6.0, 0.5, 5.0 / 6.0].iter().map(|t| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]).collect()
    };
    let mut tri = along(right, apex);
    tri.extend(along(apex, left));
    tri.extend(along(left, right));
    out.push(layout(
        "lc100_triangle",
        "LC100 triangle",
        ComponentKind::Other,
        [w, h],
        vec![points("LED", tri, 4.0)],
        "One LC100 accent triangle, apex up: 9 LEDs, from the lower LED of the right edge up to the apex, down the left edge, then along the base (SignalRGB's order). Add one per triangle, the master first. Its size isn't published.",
    ));
    out.push(layout(
        "xc7_block",
        "XC7 / XC9 RGB block",
        ComponentKind::Round,
        [80.0, 80.0],
        vec![ring("Ring", 16, [40.0, 40.0], 28.0, 0.0, true, 3.5)],
        "Hydro X XC7 RGB, XC7 RGB PRO and XC9 RGB CPU blocks: 16 LEDs on a round board, the first at the cable. Where the cable sits and which way they run are guesses.",
    ));
    out.push(layout(
        "xc5_block",
        "XC5 / XC8 RGB PRO block",
        ComponentKind::Round,
        [75.0, 75.0],
        vec![ring("Ring", 8, [37.5, 37.5], 26.0, 0.0, true, 4.0)],
        "Hydro X XC5 RGB, XC5 RGB PRO and XC8 RGB PRO CPU blocks: 16 LEDs in pairs, 8 addresses. Their positions are a guess.",
    ));
    out.push(layout(
        "xd5",
        "XD5 RGB pump/res",
        ComponentKind::Round,
        [70.0, 70.0],
        vec![ring("Ring", 10, [35.0, 35.0], 25.0, 315.0, true, 4.0)],
        "Hydro X XD5 RGB: 10 LEDs on top of the pump, under the reservoir tube, seen from above (SignalRGB starts at the top left, clockwise).",
    ));
    out.push(layout(
        "xd3",
        "XD3 RGB pump/res",
        ComponentKind::Round,
        [90.0, 90.0],
        vec![ring("Ring", 16, [45.0, 45.0], 36.0, 0.0, true, 4.0)],
        "Hydro X XD3 RGB: 16 LEDs round the pump head. Their order is a guess.",
    ));
    out.push(layout(
        "xg7_block",
        "XG7 / XG5 RGB GPU block",
        ComponentKind::Strip,
        [220.0, 12.0],
        vec![line("LED", 16, [6.875, 6.0], [213.125, 6.0], 4.0)],
        "Hydro X XG7 and XG5 RGB GPU blocks: a light bar of 16 LEDs along the block. Which end is first isn't known.",
    ));
    out.push(capellix());
    out.push(layout(
        "elite_lcd_pump",
        "ELITE LCD pump head",
        ComponentKind::Round,
        [70.0, 70.0],
        vec![ring("Ring", 24, [35.0, 35.0], 30.0, 270.0, true, 3.0)],
        "The ELITE LCD and LCD XT pump heads (and a CAPELLIX with the LCD upgrade kit) on a COMMANDER CORE: 24 LEDs round the screen, from 9 o'clock clockwise, seen from above.",
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::products::component::ComponentSet;

    #[test]
    fn candelas_layouts_are_valid_and_counted_as_the_sources_agree() {
        let all = components();
        for c in &all {
            c.validate().unwrap_or_else(|e| panic!("{}: {e}", c.id));
            assert!(c.id.starts_with(ID_PREFIX) && c.fits(Fit::CorsairRgb), "{}", c.id);
        }
        for (i, c) in all.iter().enumerate() {
            assert!(all[..i].iter().all(|o| o.id != c.id), "duplicate {}", c.id);
        }
        let leds = |id: &str| all.iter().find(|c| c.id == format!("{ID_PREFIX}{id}")).unwrap().led_count();
        assert_eq!((leds("ql120"), leds("ql140")), (34, 34));
        assert_eq!((leds("ll120"), leds("hd120"), leds("ml_pro120"), leds("elite_8led_120")), (16, 12, 4, 8));
        assert_eq!((leds("ml_elite120"), leds("ml_elite140"), leds("af_elite120"), leds("af_elite140")), (8, 8, 8, 8));
        let name = |id: &str| all.iter().find(|c| c.id == format!("{ID_PREFIX}{id}")).unwrap().name.clone();
        assert_eq!((name("ml_elite140"), name("af_elite120")), ("ML140 RGB ELITE".to_string(), "AF120 RGB ELITE".to_string()));
        assert_eq!((leds("rgb_led_strip"), leds("ls100_450"), leds("ls100_1400"), leds("lc100_triangle")), (10, 27, 84, 9));
        assert_eq!((leds("xc7_block"), leds("xc5_block"), leds("xd5"), leds("xd3"), leds("xg7_block")), (16, 8, 10, 16, 16));
        assert_eq!((leds("elite_capellix_pump"), leds("elite_lcd_pump")), (29, 24));
        let by = |id: &str| plugs(all.iter().find(|c| c.id == format!("{ID_PREFIX}{id}")).unwrap());
        assert_eq!((by("ql120"), by("elite_lcd_pump"), by("xd5"), by("ls100_250")), (Plugs::Both, Plugs::CommanderCore, Plugs::Channels, Plugs::Channels));
    }

    #[test]
    fn a_commander_port_gets_the_120_mm_fan_first_and_the_capellix_grid_is_whole() {
        let mut set = ComponentSet::default();
        for c in components() {
            set.add(c, crate::products::component::ComponentSource::BuiltIn);
        }
        let names = |n| set.all_for_corsair_rgb(Some(n)).iter().map(|c| c.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(34), ["QL120 RGB", "QL140 RGB"]);
        assert_eq!(&names(16)[..2], ["LL120 RGB", "LL140 RGB"]);
        assert_eq!(names(29), ["ELITE CAPELLIX pump head"]);
        // An 8-LED port still starts with the fan that names them all; the coolers'
        // own fans come after it.
        assert_eq!(
            &names(8)[..6],
            ["RGB ELITE fan 120 (8 LEDs)", "RGB ELITE fan 140 (8 LEDs)", "ML120 RGB ELITE", "ML140 RGB ELITE", "AF120 RGB ELITE", "AF140 RGB ELITE"]
        );
        // 29 different cells of a 7 × 7 grid.
        let cap = capellix();
        let mut cells: Vec<(i32, i32)> = cap.positions(false).iter().map(|p| (p[0] as i32, p[1] as i32)).collect();
        cells.sort_unstable();
        cells.dedup();
        assert_eq!(cells.len(), 29);
        // Seen from the front, the LL's ring starts at 10 o'clock and runs anticlockwise.
        let ll = set.get("corsair.rgb.ll120").unwrap().def.positions(false);
        let (first, second) = (ll[4], ll[5]);
        assert!(first[0] < 60.0 && first[1] < 60.0, "{first:?}");
        assert!(second[0] < first[0], "anticlockwise from 10 o'clock heads left: {second:?}");
    }
}

