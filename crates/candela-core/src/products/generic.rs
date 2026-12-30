//! Generic drawings for products Candela has no drawing of, made from their zones
//! (`exact: false`): a plain shape for the device's kind, one outline per zone and
//! every LED exactly where the engine places it (its device-space position times
//! the drawing's size).

use super::drawing::{DrawPath, Drawing, DrawingZone, LedShape, LedSpot, PathRole, ProductRef, ZoneGroup};
use super::svg::Path;
use crate::device::{DeviceKind, ZoneInfo, ZoneLayout};
use crate::layout::device_space_points;

/// Where the CPU socket of an ATX board (244 × 305 mm, upright) usually is,
/// `[x, y, w, h]` mm, seen through the side panel with the I/O panel at the top
/// left: a generic motherboard drawing has it there, so the layout can put an
/// AIO's pump head on it. Typical, not measured from any one board.
pub const ATX_SOCKET_MM: [f32; 4] = [82.0, 50.0, 52.0, 58.0];
/// The socket's name on a board Candela knows nothing about.
pub const SOCKET_NAME: &str = "CPU";

/// LEDs per metre of a generic strip.
const STRIP_LEDS_PER_M: f32 = 60.0;
/// The longest a generic strip is drawn (about the canvas width at 16 mm per unit).
const MAX_STRIP_MM: f32 = 1500.0;

/// Zones that share the device box as horizontal bands (those without a rect).
fn bands(zones: &[ZoneInfo]) -> f32 {
    zones.iter().filter(|z| z.rect.is_none()).count().max(1) as f32
}

/// The size a generic drawing of this kind gets, in millimetres: typical sizes of
/// such products, so devices start out at roughly true relative size.
pub fn size_mm(kind: DeviceKind, zones: &[ZoneInfo]) -> [f32; 2] {
    use DeviceKind as K;
    let bands = bands(zones);
    match kind {
        // A 120 mm fan per band, so ring zones stay round.
        K::Fan | K::Cooler => [120.0, 120.0 * bands],
        K::LedStrip => {
            let longest = zones.iter().map(|z| z.led_count).max().unwrap_or(0).max(6);
            [(longest as f32 * 1000.0 / STRIP_LEDS_PER_M).clamp(100.0, MAX_STRIP_MM), 12.0 * bands]
        }
        K::Keyboard => [440.0, 140.0],
        K::Mouse => [64.0, 126.0],
        K::Mousepad => [450.0, 400.0],
        K::Headset => [180.0, 200.0],
        K::Motherboard => super::asus::board::GENERIC_SIZE,
        K::Gpu => [320.0, 70.0],
        K::Memory => [133.0, 40.0],
        K::Display => [600.0, 340.0],
        // An ATX power supply's side.
        K::PowerSupply => [150.0, 86.0],
        K::Controller | K::Virtual | K::Other => [80.0, 60.0],
    }
}

/// The label of a generic drawing ("Generic fan").
fn kind_name(kind: DeviceKind) -> (&'static str, &'static str) {
    use DeviceKind as K;
    match kind {
        K::Motherboard => ("motherboard", "Generic motherboard"),
        K::Gpu => ("gpu", "Generic graphics card"),
        K::Memory => ("memory", "Generic memory module"),
        K::Fan => ("fan", "Generic fan"),
        K::Cooler => ("cooler", "Generic cooler"),
        K::LedStrip => ("led_strip", "Generic LED strip"),
        K::Keyboard => ("keyboard", "Generic keyboard"),
        K::Mouse => ("mouse", "Generic mouse"),
        K::Mousepad => ("mousepad", "Generic mousepad"),
        K::Headset => ("headset", "Generic headset"),
        K::Display => ("display", "Generic display"),
        K::Controller => ("controller", "Generic controller"),
        K::PowerSupply => ("power_supply", "Generic power supply"),
        K::Virtual => ("virtual", "Generic device"),
        K::Other => ("other", "Generic device"),
    }
}

/// A motherboard's zones placed in its drawing: its addressable headers (the zones
/// that take an LED count) as chains hanging below the board, as Aura boards have
/// them, and its own LEDs in the bands they always had on the board. Zones the
/// driver placed stay.
pub fn board_zones(zones: &[ZoneInfo]) -> Vec<ZoneInfo> {
    use super::asus::board::{GENERIC_SIZE, rail_mm};
    let [w, h] = GENERIC_SIZE;
    let count = bands(zones);
    let (mut band, mut rail) = (0.0, 0);
    zones
        .iter()
        .map(|z| {
            if z.rect.is_some() {
                return z.clone();
            }
            band += 1.0;
            if z.resizable.is_none() {
                return z.clone().with_rect([0.0, (band - 1.0) / count, 1.0, 1.0 / count]);
            }
            rail += 1;
            let [x, y, zw, zh] = rail_mm(GENERIC_SIZE, rail - 1);
            z.clone().with_rect([x / w, y / h, zw / w, zh / h])
        })
        .collect()
}

/// The generic drawing of a `kind` device with these zones (a motherboard's as
/// [`board_zones`] places them).
pub fn drawing(kind: DeviceKind, zones: &[ZoneInfo]) -> Drawing {
    let placed;
    let zones = if kind == DeviceKind::Motherboard {
        placed = board_zones(zones);
        &placed
    } else {
        zones
    };
    let [w, h] = size_mm(kind, zones);
    let (slug, name) = kind_name(kind);
    let total: usize = zones.iter().map(|z| z.led_count).sum();
    let mut paths = vec![DrawPath {
        role: PathRole::Body,
        d: body(kind, w, h),
        lod: 1,
        zone: None,
    }];
    // Each zone's area: its rect, or its band.
    let band_count = bands(zones);
    let mut band = 0.0;
    let mut dzones = Vec::with_capacity(zones.len());
    let mut headers = Vec::new();
    let mut start = 0;
    for (zi, z) in zones.iter().enumerate() {
        let [rx, ry, rw, rh] = match z.rect {
            Some([x, y, rw, rh]) => [x * w, y * h, rw * w, rh * h],
            None => {
                let r = [0.0, band * h / band_count, w, h / band_count];
                band += 1.0;
                r
            }
        };
        let hangs = kind == DeviceKind::Motherboard && ry >= h;
        let inset = 1.0f32.min(rw / 4.0).min(rh / 4.0);
        let fan_like = matches!(kind, DeviceKind::Fan | DeviceKind::Cooler) && z.layout == ZoneLayout::Ring;
        let d = if hangs {
            // A header without LEDs shows nothing.
            if z.led_count > 0 { super::asus::board::rail_outline([rx, ry, rw, rh]) } else { String::new() }
        } else if fan_like {
            let r = rw.min(rh) * 0.45;
            Path::new().circle(rx + rw / 2.0, ry + rh / 2.0, r).build()
        } else {
            Path::new()
                .round_rect(rx + inset, ry + inset, rw - 2.0 * inset, rh - 2.0 * inset, 2.0)
                .build()
        };
        if !d.is_empty() {
            paths.push(DrawPath {
                role: PathRole::Outline,
                d,
                lod: if hangs { 1 } else { 2 },
                zone: Some(zi as u16),
            });
        }
        if hangs && z.led_count > 0 {
            headers.push(super::asus::board::plain_header(&z.name, zi));
        }
        dzones.push(DrawingZone {
            name: z.name.clone(),
            start,
            count: z.led_count,
            product: z.product.clone(),
            rect_mm: [rx, ry, rw, rh],
            mount: None,
        });
        start += z.led_count;
    }
    // A motherboard is drawn as an ATX board, with its CPU socket, memory and PCIe
    // slots where ATX boards have them (the user can describe it: see
    // `asus::board::dress`).
    let mut slots = Vec::new();
    if kind == DeviceKind::Motherboard {
        let (art, art_slots, _) = super::asus::board::art(&super::asus::board::BoardShape::default());
        paths = art.into_iter().chain(paths.into_iter().skip(1)).collect();
        slots = art_slots;
    }
    let mut out = Drawing {
        size_mm: [w, h],
        full_mm: None,
        product: ProductRef {
            id: format!("generic.{slug}"),
            name: name.to_string(),
            vendor: None,
            variant: Some(format!("{total} LED{}", if total == 1 { "" } else { "s" })),
        },
        exact: false,
        picture: None,
        paths,
        leds: Vec::with_capacity(total),
        zones: dzones,
        screen: None,
        groups: Vec::new(),
        headers,
        old_mm: None,
        slots,
    };
    out.measure();
    // Device space is the box round everything, also what hangs below a board.
    let [fw, fh] = out.whole_mm();
    let points = device_space_points(0, zones);
    let mut offset = 0;
    for (zi, z) in zones.iter().enumerate() {
        let [_, _, rw, rh] = out.zones[zi].rect_mm;
        let n = z.led_count.max(1) as f32;
        let (shape, lw, lh) = match &z.layout {
            ZoneLayout::Matrix { width, height, .. } => {
                let (cw, ch) = (rw / f32::from((*width).max(1)), rh / f32::from((*height).max(1)));
                (LedShape::Key, cw * 0.8, ch * 0.8)
            }
            _ => {
                let mut d = (0.6 * (rw * rh / n).sqrt()).clamp(2.0, 8.0);
                if out.hangs(zi) {
                    d = (0.7 * rw / n).clamp(1.5, 5.0);
                }
                (LedShape::Dot, d, d)
            }
        };
        for p in &points[offset..offset + z.led_count] {
            out.leds.push(LedSpot {
                x: p.x * fw,
                y: p.y * fh,
                w: lw,
                h: lh,
                shape,
                zone: zi as u16,
                copies: Vec::new(),
            });
        }
        offset += z.led_count;
    }
    out
}

/// The product id of a fan hub drawn by [`fan_rows`].
pub const FAN_ROWS_ID: &str = "generic.fan_rows";
/// The size a fan is drawn in [`fan_rows`]: a 120 mm fan.
const FAN_MM: f32 = 120.0;

/// Whether a zone's name says it is a fan ("Port 1 · Fan 2", "Aer RGB fan 3").
fn names_a_fan(name: &str) -> bool {
    name.split(|c: char| !c.is_alphanumeric()).any(|w| w.eq_ignore_ascii_case("fan") || w.eq_ignore_ascii_case("fans"))
}

/// The row a fan zone is in: its name before the last " · " ("Port 1" of
/// "Port 1 · Fan 2"), or `""` when it names no port or channel.
fn row_key(name: &str) -> &str {
    name.rsplit_once(" · ").map_or("", |(row, _)| row)
}

/// A fan hub Candela has no drawing of, drawn as its fans: each fan zone a 120 mm
/// fan, the fans of one port (the zone names' part before the last " · ", as in
/// "Port 1 · Fan 2") side by side in a row, the rows one under the other, as hubs
/// with drawings of their own are drawn ([`super::chain`]). With more than one row
/// each row is a zone group, which starts placed on its own on the layout.
///
/// Returns the zones placed in their fans' squares ([`ZoneInfo::rect`], their
/// layouts kept) with the drawing made from them, so the engine puts every LED
/// where the drawing shows it. `None` unless the device is a fan device (or a
/// controller or cooler whose zones are all named as fans) with two zones or more,
/// none of them placed by the driver already, and none a key matrix.
pub fn fan_rows(kind: DeviceKind, zones: &[ZoneInfo]) -> Option<(Vec<ZoneInfo>, Drawing)> {
    let fans = match kind {
        DeviceKind::Fan => true,
        DeviceKind::Controller | DeviceKind::Cooler => zones.iter().all(|z| names_a_fan(&z.name)),
        _ => false,
    };
    if !fans || zones.len() < 2 || zones.iter().any(|z| z.rect.is_some() || matches!(z.layout, ZoneLayout::Matrix { .. })) {
        return None;
    }
    // Runs of neighbouring zones with the same key make the rows.
    let mut rows: Vec<std::ops::Range<usize>> = Vec::new();
    for (i, z) in zones.iter().enumerate() {
        match rows.last_mut() {
            Some(r) if row_key(&zones[r.start].name) == row_key(&z.name) => r.end = i + 1,
            _ => rows.push(i..i + 1),
        }
    }
    let gap = super::chain::ROW_GAP;
    let w = rows.iter().map(|r| r.len()).max().unwrap_or(1) as f32 * FAN_MM;
    let h = rows.len() as f32 * FAN_MM + (rows.len() - 1) as f32 * gap;
    let mut placed = zones.to_vec();
    let mut paths = Vec::with_capacity(3 * zones.len());
    let mut dzones = Vec::with_capacity(zones.len());
    let mut groups = Vec::new();
    let mut start = 0;
    for (ri, row) in rows.iter().enumerate() {
        let y = ri as f32 * (FAN_MM + gap);
        for (col, zi) in row.clone().enumerate() {
            let x = col as f32 * FAN_MM;
            let (cx, cy) = (x + FAN_MM / 2.0, y + FAN_MM / 2.0);
            placed[zi].rect = Some([x / w, y / h, FAN_MM / w, FAN_MM / h]);
            paths.push(DrawPath {
                role: PathRole::Body,
                d: Path::new().round_rect(x + 1.0, y + 1.0, FAN_MM - 2.0, FAN_MM - 2.0, 6.0).build(),
                lod: 1,
                zone: None,
            });
            paths.push(DrawPath {
                role: PathRole::Outline,
                d: Path::new().circle(cx, cy, FAN_MM * 0.45).build(),
                lod: 2,
                zone: Some(zi as u16),
            });
            paths.push(DrawPath {
                role: PathRole::Detail,
                d: Path::new().circle(cx, cy, FAN_MM * 0.15).build(),
                lod: 3,
                zone: None,
            });
            let z = &zones[zi];
            dzones.push(DrawingZone {
                name: z.name.clone(),
                start,
                count: z.led_count,
                product: z.product.clone(),
                rect_mm: [x, y, FAN_MM, FAN_MM],
                mount: None,
            });
            start += z.led_count;
        }
        if rows.len() > 1 {
            let key = row_key(&zones[row.start].name);
            groups.push(ZoneGroup {
                name: if key.is_empty() { format!("Row {}", ri + 1) } else { key.to_string() },
                zone: row.start as u16,
                zones: row.len() as u16,
            });
        }
    }
    let leds = device_space_points(0, &placed)
        .into_iter()
        .map(|p| {
            let z = &zones[usize::from(p.zone)];
            let n = z.led_count.max(1) as f32;
            let mut d = (0.6 * (FAN_MM * FAN_MM / n).sqrt()).clamp(2.0, 8.0);
            if z.layout == ZoneLayout::Linear {
                d = d.min(0.8 * FAN_MM / n);
            }
            LedSpot {
                x: p.x * w,
                y: p.y * h,
                w: d,
                h: d,
                shape: LedShape::Dot,
                zone: p.zone,
                copies: Vec::new(),
            }
        })
        .collect();
    let fans = zones.len();
    let drawing = Drawing {
        size_mm: [w, h],
        full_mm: None,
        product: ProductRef {
            id: FAN_ROWS_ID.to_string(),
            name: "Fan hub".to_string(),
            vendor: None,
            variant: Some(match rows.len() {
                1 => format!("{fans} fans"),
                n => format!("{fans} fans in {n} rows"),
            }),
        },
        exact: false,
        picture: None,
        paths,
        leds,
        zones: dzones,
        screen: None,
        groups,
        headers: Vec::new(),
        old_mm: None,
        slots: Vec::new(),
    };
    Some((placed, drawing))
}

/// The plain silhouette of a kind.
fn body(kind: DeviceKind, w: f32, h: f32) -> String {
    use DeviceKind as K;
    match kind {
        K::Mouse => {
            // A symmetric egg shape, nose at the top.
            let (cx, r) = (w / 2.0, w / 2.0);
            Path::new()
                .m(cx, 0.0)
                .c([cx + r * 0.9, 0.0], [w, h * 0.25], w, h * 0.55)
                .c([w, h * 0.85], [cx + r * 0.6, h], cx, h)
                .c([cx - r * 0.6, h], [0.0, h * 0.85], 0.0, h * 0.55)
                .c([0.0, h * 0.25], [cx - r * 0.9, 0.0], cx, 0.0)
                .z()
                .build()
        }
        K::Fan | K::Cooler => Path::new().round_rect(0.0, 0.0, w, h, 6.0).build(),
        K::LedStrip => Path::new().round_rect(0.0, 0.0, w, h, 2.0).build(),
        _ => Path::new().round_rect(0.0, 0.0, w, h, 4.0).build(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generic_leds_sit_where_the_engine_puts_them() {
        let zones = vec![
            ZoneInfo::new("Ring", 12, ZoneLayout::Ring),
            ZoneInfo::new("Strip", 5, ZoneLayout::Linear).with_rect([0.0, 0.8, 1.0, 0.2]),
        ];
        let d = drawing(DeviceKind::Fan, &zones);
        assert!(!d.exact);
        assert_eq!(d.product.id, "generic.fan");
        assert_eq!(d.product.name, "Generic fan");
        assert_eq!(d.product.variant.as_deref(), Some("17 LEDs"));
        assert_eq!(d.size_mm, [120.0, 120.0]);
        assert_eq!(d.leds.len(), 17);
        let local = device_space_points(0, &zones);
        for (l, p) in d.leds.iter().zip(&local) {
            assert!((l.x / 120.0 - p.x).abs() < 1e-5 && (l.y / 120.0 - p.y).abs() < 1e-5);
        }
        assert_eq!(d.zones[1].rect_mm, [0.0, 96.0, 120.0, 24.0]);
        assert_eq!(d.zones[1].start, 12);
        assert_eq!(d.paths.iter().filter(|p| p.zone.is_some()).count(), 2);
    }

    #[test]
    fn sizes_follow_the_kind() {
        let strip = vec![ZoneInfo::new("Strip", 60, ZoneLayout::Linear)];
        assert_eq!(size_mm(DeviceKind::LedStrip, &strip), [1000.0, 12.0]);
        let long = vec![ZoneInfo::new("Strip", 300, ZoneLayout::Linear)];
        assert_eq!(size_mm(DeviceKind::LedStrip, &long)[0], MAX_STRIP_MM);
        assert_eq!(size_mm(DeviceKind::Keyboard, &[]), [440.0, 140.0]);
        let two = vec![ZoneInfo::new("a", 8, ZoneLayout::Ring), ZoneInfo::new("b", 8, ZoneLayout::Ring)];
        assert_eq!(size_mm(DeviceKind::Fan, &two), [120.0, 240.0]);
        let kb = vec![ZoneInfo::new(
            "Keys",
            2,
            ZoneLayout::Matrix { width: 2, height: 1, map: vec![Some(0), Some(1)] },
        )];
        let d = drawing(DeviceKind::Keyboard, &kb);
        assert_eq!(d.leds[0].shape, LedShape::Key);
        assert_eq!(drawing(DeviceKind::Mouse, &[]).leds.len(), 0);
    }

    /// A generic motherboard has a CPU socket, where the layout puts a pump head,
    /// memory slots and PCIe x16 slots (for a graphics card); nothing else has
    /// slots.
    #[test]
    fn a_generic_motherboard_has_a_cpu_socket_and_slots() {
        let zones = vec![ZoneInfo::new("Onboard", 4, ZoneLayout::Linear)];
        let d = drawing(DeviceKind::Motherboard, &zones);
        let kinds: Vec<&str> = d.slots.iter().map(|s| s.kind.as_str()).collect();
        assert_eq!(kinds, ["cpu", "memory", "memory", "memory", "memory", "gpu", "gpu"]);
        assert_eq!((d.slots[0].kind.as_str(), d.slots[0].name.as_str()), ("cpu", "CPU"));
        assert_eq!(d.slots[0].rect_mm, ATX_SOCKET_MM);
        for s in &d.slots {
            let [x, y, w, h] = s.rect_mm;
            assert!(x >= 0.0 && y >= 0.0 && x + w <= d.size_mm[0] && y + h <= d.size_mm[1]);
        }
        assert!(drawing(DeviceKind::Fan, &zones).slots.is_empty());
    }

    /// A hub without a drawing of its own: a fan per zone, a row per port, every LED
    /// where the engine puts it, the rows as groups.
    #[test]
    fn a_fan_hub_is_drawn_as_its_fans_in_rows() {
        let zones: Vec<ZoneInfo> = [(1, 1), (1, 2), (1, 3), (2, 1), (2, 2), (4, 1)]
            .iter()
            .map(|(p, f)| ZoneInfo::new(format!("Port {p} · Fan {f}"), 16, ZoneLayout::Ring))
            .collect();
        let (placed, d) = fan_rows(DeviceKind::Fan, &zones).expect("a hub");
        let gap = super::super::chain::ROW_GAP;
        assert_eq!(d.size_mm, [360.0, 3.0 * 120.0 + 2.0 * gap]);
        assert_eq!(d.product.id, FAN_ROWS_ID);
        assert_eq!(d.product.variant.as_deref(), Some("6 fans in 3 rows"));
        let groups: Vec<(&str, u16, u16)> = d.groups.iter().map(|g| (g.name.as_str(), g.zone, g.zones)).collect();
        assert_eq!(groups, [("Port 1", 0, 3), ("Port 2", 3, 2), ("Port 4", 5, 1)]);
        assert_eq!(d.zones[4].rect_mm, [120.0, 120.0 + gap, 120.0, 120.0]);
        assert_eq!(d.paths.iter().filter(|p| p.role == PathRole::Body).count(), 6, "a frame per fan, none round them all");
        // The zones keep their names, counts and layouts; only their places are new.
        for (a, b) in placed.iter().zip(&zones) {
            assert_eq!((&a.name, a.led_count, &a.layout), (&b.name, b.led_count, &b.layout));
            assert!(a.rect.is_some());
        }
        let local = device_space_points(0, &placed);
        assert_eq!(d.leds.len(), 6 * 16);
        for (l, p) in d.leds.iter().zip(&local) {
            assert!((l.x / d.size_mm[0] - p.x).abs() < 1e-5 && (l.y / d.size_mm[1] - p.y).abs() < 1e-5);
        }
        for (z, dz) in placed.iter().zip(&d.zones) {
            let [x, y, w, h] = z.rect.unwrap();
            let [mx, my, mw, mh] = dz.rect_mm;
            assert!((x * d.size_mm[0] - mx).abs() < 1e-3 && (y * d.size_mm[1] - my).abs() < 1e-3);
            assert!((w * d.size_mm[0] - mw).abs() < 1e-3 && (h * d.size_mm[1] - mh).abs() < 1e-3);
        }
    }

    #[test]
    fn fans_without_ports_make_one_row_and_other_devices_keep_their_drawing() {
        let fans: Vec<ZoneInfo> = (1..=3).map(|k| ZoneInfo::new(format!("Aer RGB fan {k}"), 8, ZoneLayout::Linear)).collect();
        let (_, d) = fan_rows(DeviceKind::Controller, &fans).expect("a controller of fans");
        assert_eq!(d.size_mm, [360.0, 120.0]);
        assert!(d.groups.is_empty(), "one row needs no splitting");
        assert_eq!(d.product.variant.as_deref(), Some("3 fans"));
        // One fan, a strip on a controller, a driver that placed its zones, an LED strip.
        assert!(fan_rows(DeviceKind::Fan, &fans[..1]).is_none());
        let mixed = vec![fans[0].clone(), ZoneInfo::new("Strip", 10, ZoneLayout::Linear)];
        assert!(fan_rows(DeviceKind::Controller, &mixed).is_none());
        assert!(fan_rows(DeviceKind::Fan, &mixed).is_some(), "every zone of a fan device is a fan");
        let placed = vec![fans[0].clone(), fans[1].clone().with_rect([0.0, 0.5, 1.0, 0.5])];
        assert!(fan_rows(DeviceKind::Fan, &placed).is_none());
        assert!(fan_rows(DeviceKind::LedStrip, &fans).is_none());
        assert!(names_a_fan("Port 1 · Fan 2") && names_a_fan("Fans") && !names_a_fan("Fanless strip"));
    }
}
