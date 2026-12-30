//! Built-in LED layouts and drawings of the wireless devices that aren't fan
//! clusters. The fans' layouts are Candela's components
//! ([`component::lianli_wireless_layouts`]).
//!
//! The LED counts and their order are lian-li-linux's
//! (<https://github.com/sgtaziz/lian-li-linux>, commit 09b7ffecc8, Copyright (c)
//! 2026 sgtaziz, MIT licence, see the module docs of [`super`]):
//! - `crates/lianli-devices/src/wireless/fan_type.rs` (`rgb_render_profile`,
//!   `total_led_count_override`): the pump head's 24 LEDs before a water block's
//!   fans, 24 each; the Strimer's, the cases' and the screen ring's counts;
//! - `crates/lianli-media/src/rgb/strimer/engine.rs` (`geometry`): a Strimer's
//!   lines (4 or 6, of 22 or 29 LEDs), one after another;
//! - `crates/lianli-media/src/rgb/case_fans/mod.rs` (`Layout`) with
//!   `lancool217/engine.rs` and `lancool_v150/engine.rs`: a case's front LEDs
//!   (80 on the Lancool 217, 72 on the V150), then 16 at the rear;
//! - `crates/lianli-media/src/rgb/preview.rs`: the pump head's ring (`ring`:
//!   clockwise from 12 o'clock, at 0.42 of the head) before its fans drawn as CL
//!   fans, LEDs evenly round a 4:1 screen's edge from the top-left corner,
//!   clockwise (`screen_edge`), a Strimer's lines as rows (`strip_rows`).
//!
//! Sizes, and every position
//! lian-li-linux's previews don't give, are guesses, so these drawings are
//! generic. lian-li-linux has no order for the Universal Screen's 88 LEDs (its
//! preview places the 60 of the wired screen's ring), so that ring is the most
//! uncertain.

use super::kinds::{Kind, WATER_BLOCK_LEDS, WaterBlock};
use candela_core::products::component::{self, ComponentDef, Fit};
use candela_core::products::svg::Path;
use candela_core::products::{Model, ModelBuilder, PathRole, ZoneSpec};
use serde_json::{Value, json};
use std::sync::Arc;

/// Candela's own layout for the fan type `code`, whatever files the user has.
/// `None` for SL-INF fans (always in the component list) and unknown types.
pub fn fan_component(code: u8) -> Option<Arc<ComponentDef>> {
    component::lianli_wireless_layouts()
        .iter()
        .find(|d| d.fits(Fit::LianLiWireless(code)))
        .cloned()
}

/// The type code of the CL Wireless fans, which a water block's are drawn as.
const CL_CODE: u8 = 41;

/// A built-in device's look: what it is, its drawing with its zones, and what
/// its capabilities say about them.
pub struct Look {
    /// The id its drawing goes by (`"lianli.strimer_plus_wireless"`).
    pub product: String,
    pub name: String,
    pub model: Model,
    pub note: String,
}

/// A part of a drawing as a component: `groups` in its box.
fn part(
    id: &str,
    name: &str,
    kind: &str,
    size_mm: [f32; 2],
    groups: Value,
) -> Option<ComponentDef> {
    let json = json!({
        "id": id, "name": name, "vendor": "Lian Li", "kind": kind,
        "size_mm": size_mm, "groups": groups,
    });
    ComponentDef::parse(&json.to_string()).ok()
}

/// One placed copy of a part as a zone: no product of its own (a part is no
/// component of the catalogue).
fn placed(part: &ComponentDef, name: impl Into<String>, x: f32, y: f32) -> ZoneSpec {
    let mut zone = part.zone(name, x, y, false);
    zone.product = None;
    zone
}

/// A row of `count` LEDs `pitch` mm apart at height `y`, the first at
/// `x0 + pitch / 2` mm.
fn row(name: &str, count: usize, pitch: f32, x0: f32, y: f32) -> Value {
    let from = x0 + pitch / 2.0;
    let to = from + (count as f32 - 1.0) * pitch;
    json!({ "name": name, "shape": "line", "count": count, "from": [from, y], "to": [to, y], "led_mm": 3.5 })
}

/// The width of a box holding [`row`]s of `count` LEDs from 2 mm in.
fn row_width(count: usize, pitch: f32) -> f32 {
    count as f32 * pitch + 4.0
}

const STRIMER_ID: &str = "lianli.strimer_plus_wireless";
/// Millimetres between LEDs of a Strimer line, and between its lines.
const STRIMER_PITCH: f32 = 6.0;
const STRIMER_LINE: f32 = 9.0;

/// A Strimer Plus Wireless of device type `dt` (1-4; lian-li-linux knows no LEDs
/// for 5-9): a zone per line, each line's LEDs one after another.
pub fn strimer(dt: u8) -> Option<Look> {
    let (lines, per_line) = match dt {
        1 => (4, 29),
        2 => (6, 22),
        3 => (6, 29),
        4 => (4, 22),
        _ => return None,
    };
    let name = Kind::Strimer(dt).name();
    let width = row_width(per_line, STRIMER_PITCH);
    let height = STRIMER_LINE - 2.0;
    let line = part(
        &format!("{STRIMER_ID}.line_{per_line}"),
        "Strimer line",
        "strip",
        [width, height],
        json!([row("LED", per_line, STRIMER_PITCH, 2.0, height / 2.0)]),
    )?;
    let mut b = ModelBuilder::generic(STRIMER_ID, name, [width, lines as f32 * STRIMER_LINE]);
    b.variant(format!("{lines} lines of {per_line} LEDs"));
    for k in 0..lines {
        let y = k as f32 * STRIMER_LINE + 1.0;
        let z = b.zone(placed(&line, format!("Segment {}", k + 1), 0.0, y));
        line.draw(&mut b, 0.0, y, z, false);
    }
    Some(Look {
        product: STRIMER_ID.into(),
        name: name.into(),
        model: b.build(),
        note: format!(
            "LED layout: lian-li-linux's, {lines} lines of {per_line} LEDs one after another, a zone each \
             (where each line runs is a guess)."
        ),
    })
}

/// LEDs at a case's rear (lian-li-linux `case_fans::Layout`).
const CASE_REAR_LEDS: usize = 16;
const CASE_PITCH: f32 = 4.0;
const CASE_ROW: f32 = 8.0;

/// A case's fans: the front's LEDs in two rows, then the rear's in one (`v150`:
/// the Vector V150 INF, 72 at the front; otherwise the LANCOOL 217 INF, 80).
pub fn case(v150: bool) -> Option<Look> {
    let (kind, id, front) = if v150 {
        (Kind::LancoolV150, "lianli.lancool_v150_wireless", 72)
    } else {
        (Kind::Lancool217, "lianli.lancool_217_wireless", 80)
    };
    let half = front / 2;
    let width = row_width(half, CASE_PITCH);
    let front_part = part(
        &format!("{id}.front"),
        "Front",
        "strip",
        [width, 2.0 * CASE_ROW],
        json!([
            row("Upper", half, CASE_PITCH, 2.0, CASE_ROW / 2.0),
            row("Lower", half, CASE_PITCH, 2.0, 1.5 * CASE_ROW),
        ]),
    )?;
    let rear_width = row_width(CASE_REAR_LEDS, CASE_PITCH);
    let rear_part = part(
        &format!("{id}.rear"),
        "Rear",
        "strip",
        [rear_width, CASE_ROW],
        json!([row("Rear", CASE_REAR_LEDS, CASE_PITCH, 2.0, CASE_ROW / 2.0)]),
    )?;
    let mut b = ModelBuilder::generic(id, kind.name(), [width, 3.0 * CASE_ROW + 4.0]);
    let z = b.zone(placed(&front_part, "Front", 0.0, 0.0));
    front_part.draw(&mut b, 0.0, 0.0, z, false);
    let (x, y) = ((width - rear_width) / 2.0, 2.0 * CASE_ROW + 4.0);
    let z = b.zone(placed(&rear_part, "Rear", x, y));
    rear_part.draw(&mut b, x, y, z, false);
    Some(Look {
        product: id.into(),
        name: kind.name().into(),
        model: b.build(),
        note: format!(
            "LED layout: lian-li-linux's, {front} LEDs at the front, then {CASE_REAR_LEDS} at the rear \
             (where each sits is a guess)."
        ),
    })
}

const SCREEN_ID: &str = "lianli.universal_screen_88_wireless";
/// The ring's LEDs (lian-li-linux `total_led_count_override`).
const SCREEN_LEDS: usize = 88;
/// The screen, 8.8″ across at 4:1, and the ring's inset round it, mm.
const SCREEN_MM: [f32; 2] = [217.0, 54.0];
const SCREEN_RING_INSET: f32 = 4.0;

/// The Universal Screen 8.8″ Wireless's LED ring: 88 LEDs evenly round the
/// screen's edge from its top-left corner, clockwise (lian-li-linux
/// `screen_edge`).
pub fn screen_ring() -> Option<Look> {
    let [sw, sh] = SCREEN_MM;
    let (w, h) = (sw + 2.0 * SCREEN_RING_INSET, sh + 2.0 * SCREEN_RING_INSET);
    let perimeter = 2.0 * (sw + sh);
    let points: Vec<[f32; 2]> = (0..SCREEN_LEDS)
        .map(|i| {
            let d = perimeter * (i as f32 + 0.5) / SCREEN_LEDS as f32;
            let (x, y) = if d < sw {
                (d, 0.0)
            } else if d < sw + sh {
                (sw, d - sw)
            } else if d < 2.0 * sw + sh {
                (2.0 * sw + sh - d, sh)
            } else {
                (0.0, perimeter - d)
            };
            [x + SCREEN_RING_INSET, y + SCREEN_RING_INSET]
        })
        .collect();
    let ring = part(
        &format!("{SCREEN_ID}.ring"),
        "Screen ring",
        "other",
        [w, h],
        json!([{ "name": "LED", "shape": "points", "points": points, "led_mm": 3.0 }]),
    )?;
    let name = Kind::ScreenRing.name();
    let mut b = ModelBuilder::generic(SCREEN_ID, name, [w, h]);
    let z = b.zone(placed(&ring, "Screen Ring", 0.0, 0.0));
    ring.draw(&mut b, 0.0, 0.0, z, false);
    let inset = SCREEN_RING_INSET + 2.5;
    b.path(
        PathRole::Screen,
        1,
        Path::new()
            .round_rect(inset, inset, w - 2.0 * inset, h - 2.0 * inset, 2.0)
            .build(),
    );
    Some(Look {
        product: SCREEN_ID.into(),
        name: name.into(),
        model: b.build(),
        note: format!(
            "LED layout: {SCREEN_LEDS} LEDs, drawn evenly round the screen from its top-left corner, \
             clockwise: a guess, since lian-li-linux has no order for them yet. The screen itself needs \
             its USB cable and isn't driven here."
        ),
    })
}

/// The pump head's size, mm.
const PUMP_HEAD_MM: f32 = 72.0;
/// The gap between the pump head and the first fan, mm.
const PUMP_GAP: f32 = 12.0;

/// A HydroShift II wireless with `fans` fans (at most four): the pump head's
/// ring (24 LEDs, clockwise from 12 o'clock), then each fan as a CL Wireless fan
/// (24 LEDs).
pub fn water_block(wb: WaterBlock, fans: u8) -> Option<Look> {
    if fans > 4 {
        return None;
    }
    let id = match wb {
        WaterBlock::Circle => "lianli.hydroshift2_lcd_c_wireless",
        WaterBlock::Square => "lianli.hydroshift2_lcd_s_wireless",
    };
    let s = PUMP_HEAD_MM;
    let mut head = part(
        "lianli.hydroshift2_wireless.pump",
        "Pump head",
        "round",
        [s, s],
        json!([{ "name": "Ring", "shape": "ring", "count": WATER_BLOCK_LEDS,
                 "center": [s / 2.0, s / 2.0], "radius": 0.42 * s, "led_mm": 3.5 }]),
    )?;
    // Over the CPU on the layout, as other coolers' pump heads.
    head.mount = Some("cpu".into());
    let fan = fan_component(CL_CODE)?;
    let n = usize::from(fans);
    let [fw, fh] = fan.size_mm;
    let height = if n > 0 { fh.max(s) } else { s };
    let width = if n > 0 {
        s + PUMP_GAP + n as f32 * fw
    } else {
        s
    };
    let mut b = ModelBuilder::generic(id, wb.name(), [width, height]);
    b.variant(match n {
        0 => "no fans".to_string(),
        1 => "1 fan".to_string(),
        n => format!("{n} fans"),
    });
    let y = (height - s) / 2.0;
    let z = b.zone(placed(&head, "Pump Head", 0.0, y));
    head.draw(&mut b, 0.0, y, z, false);
    for k in 0..n {
        let (x, y) = (s + PUMP_GAP + k as f32 * fw, (height - fh) / 2.0);
        let z = b.zone(fan.zone(format!("Fan {}", k + 1), x, y, false));
        fan.draw(&mut b, x, y, z, false);
    }
    Some(Look {
        product: id.into(),
        name: wb.name().into(),
        model: b.build(),
        note: format!(
            "LED layout: lian-li-linux's, the pump head's ring of {WATER_BLOCK_LEDS} LEDs, then \
             {WATER_BLOCK_LEDS} per fan, drawn as CL Wireless fans (where each LED sits is a guess)."
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lianli_wireless::kinds::Family;

    fn leds(look: &Look) -> Vec<usize> {
        look.model.zones.iter().map(|z| z.led_count).collect()
    }

    fn names(look: &Look) -> Vec<&str> {
        look.model.zones.iter().map(|z| z.name.as_str()).collect()
    }

    #[test]
    fn the_fan_layouts_have_the_drivers_led_counts() {
        for code in (20..=35).chain(40..=63).chain(126..=127) {
            let def = fan_component(code).unwrap();
            assert_eq!(
                Some(def.led_count()),
                Family::of(code).leds_per_fan(),
                "type {code}"
            );
        }
        for (code, id, leds) in [
            (45, "lianli.sl_inf_v3_wireless", 44),
            (51, "lianli.tl_v3_wireless", 26),
            (59, "lianli.sl_v4_wireless", 26),
            (126, "lianli.cl_v2_wireless", 24),
            (63, "lianli.p28_v2_wireless", 9),
        ] {
            let def = fan_component(code).unwrap();
            assert_eq!((def.id.as_str(), def.led_count()), (id, leds), "type {code}");
        }
        assert!(fan_component(36).is_none() && fan_component(200).is_none());
    }

    #[test]
    fn strimers_are_lines_of_lian_li_linuxs_lengths() {
        for (dt, lines, per_line) in [(1, 4, 29), (2, 6, 22), (3, 6, 29), (4, 4, 22)] {
            let look = strimer(dt).unwrap();
            assert_eq!(leds(&look), vec![per_line; lines], "type {dt}");
            assert_eq!(Some(lines * per_line), Kind::Strimer(dt).leds(0));
            let names = names(&look);
            assert_eq!(
                (names[0], names[lines - 1]),
                ("Segment 1", format!("Segment {lines}").as_str())
            );
            assert!(look.model.zones.iter().all(|z| z.product.is_none()));
            // Each line left to right, the lines top to bottom, in wire order.
            let d = &look.model.drawing.leds;
            assert_eq!(d.len(), lines * per_line);
            assert!(d[1].x > d[0].x && d[per_line].y > d[0].y);
            assert!(!look.model.drawing.exact);
        }
        assert!((5..=9).all(|dt| strimer(dt).is_none()));
    }

    #[test]
    fn cases_have_their_front_then_the_rear() {
        for (v150, front, kind) in [(false, 80, Kind::Lancool217), (true, 72, Kind::LancoolV150)] {
            let look = case(v150).unwrap();
            assert_eq!(leds(&look), [front, 16]);
            assert_eq!(Some(front + 16), kind.leds(3));
            assert_eq!(names(&look), ["Front", "Rear"]);
            assert_eq!(look.name, kind.name());
            // The front's upper row left to right, then its lower one.
            let d = &look.model.drawing.leds;
            assert!(d[1].x > d[0].x && d[front / 2].y > d[0].y);
        }
    }

    #[test]
    fn the_screen_ring_goes_round_clockwise_from_the_top_left() {
        let look = screen_ring().unwrap();
        assert_eq!(leds(&look), [88]);
        assert_eq!(Kind::ScreenRing.leds(0), Some(88));
        assert_eq!(names(&look), ["Screen Ring"]);
        let d = &look.model.drawing.leds;
        // Along the top to the right, down the right side, back along the bottom.
        assert!(d[1].x > d[0].x && (d[1].y - d[0].y).abs() < 0.01);
        assert!(d[40].y > d[0].y + 20.0 && d[50].x < d[40].x);
        let screens = look
            .model
            .drawing
            .paths
            .iter()
            .filter(|p| p.role == PathRole::Screen)
            .count();
        assert_eq!(screens, 1);
    }

    #[test]
    fn water_blocks_are_their_pump_head_then_cl_fans() {
        let look = water_block(WaterBlock::Square, 3).unwrap();
        assert_eq!(leds(&look), [24, 24, 24, 24]);
        assert_eq!(Kind::WaterBlock(WaterBlock::Square).leds(3), Some(96));
        assert_eq!(names(&look), ["Pump Head", "Fan 1", "Fan 2", "Fan 3"]);
        assert_eq!(look.model.zones[0].product, None);
        assert_eq!(
            look.model.zones[1].product.as_deref(),
            Some("lianli.cl_wireless")
        );
        assert_eq!(look.model.drawing.zones[0].mount.as_deref(), Some("cpu"));
        assert_eq!(
            look.model.drawing.product.variant.as_deref(),
            Some("3 fans")
        );
        // The ring starts at 12 o'clock and runs clockwise.
        let d = &look.model.drawing.leds;
        let c = PUMP_HEAD_MM / 2.0;
        assert!((d[0].x - c).abs() < 0.1 && d[0].y < d[6].y && d[6].x > c);
        let alone = water_block(WaterBlock::Circle, 0).unwrap();
        assert_eq!(leds(&alone), [24]);
        assert_eq!(alone.name, "HydroShift II LCD-C Wireless");
        assert!(water_block(WaterBlock::Circle, 5).is_none());
    }
}
