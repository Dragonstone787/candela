//! Corsair iCUE LINK: the devices on a System Hub's chains, each drawn and lit from
//! its component ([`super::component`]), Candela's own for the LINK devices it
//! knows or one of the user's.
//!
//! The hub reports every device on its chains with its type and model, so nothing
//! is set up by hand: [`chain`] lays the devices out in chain order, a row per run
//! of identical devices (a radiator's fans), each row a zone group that starts
//! placed on its own on the canvas.
//!
//! # Candela's own layouts ([`components`])
//!
//! Facts from the research note `corsair-icue-link.md` (§4): the LED counts agree
//! across OpenLinkHub, OpenRGB and FanControl (and Corsair's pages where they give
//! one); sizes are Corsair's. The order of the LEDs inside a device comes from one
//! source only, OpenLinkHub's zone names (QX: front outer ring 12, back outer ring
//! 12, front hub ring 6, back hub ring 4; LX: outer ring 12, hub ring 6; a pump
//! head's 20: 16 round the cap, then 4 in the middle). Where each ring starts and
//! which way it runs, and where the LEDs of the pumps, blocks and case lighting sit,
//! nobody publishes: every ring here starts at 12 o'clock and runs clockwise seen
//! from the front [guess]. A layout that is wrong on real hardware is fixed by
//! copying it on the Modules page and editing the copy, which then wins.
//!
//! The hub reports a QX120 and a QX140 alike (type 1, model 0), and very likely
//! the LX and RX sizes too, so both sizes fit the same type and the device's LED
//! layout offers the choice; the 120 mm one comes first.

use super::catalog::ICUE_LINK_HUB;
use super::chain::{Chain, Naming};
use super::component::{ComponentDef, ComponentKind, FORMAT, Fit, LedGroup, Shape};

pub use super::chain::ChainDevice;

/// The lit devices of one hub in chain order, drawn as the hub: a row per run of
/// identical devices on one port ([`Chain`]).
pub fn chain(devices: Vec<ChainDevice>) -> Chain {
    Chain::new(ICUE_LINK_HUB, Naming::Chain, devices)
}

/// Device types as the hub reports them (record byte 2), for the types Candela has
/// layouts for. Fits write them in decimal (`corsair_icue_link:15` is `0x0F`).
pub mod types {
    pub const QX_RGB: u8 = 0x01;
    pub const LX_RGB: u8 = 0x02;
    pub const RX_RGB_MAX: u8 = 0x03;
    /// The iCUE LINK adapter (model 0, strips behind it) and the case lighting
    /// behind one (model 1 the 9000D, model 2 the 5000T).
    pub const ADAPTER: u8 = 0x05;
    pub const LCD_MODULE: u8 = 0x06;
    pub const AIO: u8 = 0x07;
    pub const XC7: u8 = 0x09;
    pub const XD5: u8 = 0x0C;
    pub const XG7: u8 = 0x0D;
    pub const RX_RGB: u8 = 0x0F;
    pub const TITAN: u8 = 0x11;
    pub const XD6: u8 = 0x19;
    /// The HX1000i SHIFT CRYSTAL power supply (model 0): 8 LEDs on its fan.
    pub const CRYSTAL: u8 = 0x1D;
    /// The COMMANDER DUO in LINK mode (model 0): two ARGB ports.
    pub const COMMANDER_DUO: u8 = 0x1B;
    /// Newer devices that describe themselves (RX II fans, TITAN II pumps).
    pub const SELF_DESCRIBED: u8 = 0x1A;
}

/// Where Candela's own LINK layouts start their ids.
const ID_PREFIX: &str = "corsair.icue_link.";

/// Millimetres to 0.01 mm, so the layouts read cleanly in the editor.
fn mm(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
}

/// A ring starting at `start_deg` (12 o'clock is 0), clockwise.
fn ring_from(name: &str, count: u16, center: [f32; 2], radius: f32, start_deg: f32, led_mm: f32) -> LedGroup {
    LedGroup {
        name: name.into(),
        shape: Shape::Ring {
            count,
            center: center.map(mm),
            radius: mm(radius),
            start_deg,
            clockwise: true,
        },
        reverse: false,
        led_mm,
    }
}

fn ring(name: &str, count: u16, center: [f32; 2], radius: f32, led_mm: f32) -> LedGroup {
    ring_from(name, count, center, radius, 0.0, led_mm)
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

fn layout(
    id: &str,
    name: &str,
    kind: ComponentKind,
    size_mm: [f32; 2],
    groups: Vec<LedGroup>,
    fits: &[Fit],
    description: &str,
) -> ComponentDef {
    ComponentDef {
        format: FORMAT.to_string(),
        id: format!("{ID_PREFIX}{id}"),
        name: name.into(),
        vendor: "Corsair".into(),
        kind,
        size_mm,
        groups,
        fits: fits.iter().map(|f| f.text()).collect(),
        description: description.into(),
        author: "Candela".into(),
        version: 1,
        mount: None,
        copies: Vec::new(),
        upright: false,
    }
}

fn fit(kind: u8) -> Fit {
    Fit::CorsairLink { kind, model: None }
}

const GUESS: &str = "Where each ring starts and which way it runs is a guess: walk the LEDs, and fix the order in a copy if it is wrong.";

/// QX120 or QX140 RGB: 34 LEDs, a ring at the front and back of the frame and of
/// the hub. The back rings are drawn just inside the front ones.
fn qx(size: f32) -> ComponentDef {
    let (c, mm) = ([size / 2.0; 2], size as u32);
    layout(
        &format!("qx{mm}_rgb"),
        &format!("QX{mm} RGB"),
        ComponentKind::Fan,
        [size, size],
        vec![
            ring("Front ring", 12, c, 0.455 * size, 4.0),
            ring_from("Back ring", 12, c, 0.405 * size, 15.0, 3.5),
            ring("Front hub", 6, c, 0.15 * size, 3.5),
            ring_from("Back hub", 4, c, 0.095 * size, 45.0, 3.0),
        ],
        &[fit(types::QX_RGB)],
        &format!("34 LEDs: the front ring, the back ring, then the front and back of the hub (OpenLinkHub's order). The hub reports a QX120 and a QX140 alike: choose the size in the hub's LED layout. {GUESS}"),
    )
}

/// LX120 or LX140 RGB: 18 LEDs, the frame's ring then the hub's.
fn lx(size: f32) -> ComponentDef {
    let (c, mm) = ([size / 2.0; 2], size as u32);
    layout(
        &format!("lx{mm}_rgb"),
        &format!("LX{mm} RGB"),
        ComponentKind::Fan,
        [size, size],
        vec![ring("Outer ring", 12, c, 0.455 * size, 4.0), ring("Hub ring", 6, c, 0.16 * size, 3.5)],
        &[fit(types::LX_RGB)],
        &format!("18 LEDs: the outer ring, then the hub (OpenLinkHub's order). The hub can't tell the sizes apart: choose it in the hub's LED layout. {GUESS}"),
    )
}

/// RX120 or RX140 RGB (or RGB MAX): 8 LEDs in the hub.
fn rx(size: f32, max: bool) -> ComponentDef {
    let (c, mm) = ([size / 2.0; 2], size as u32);
    let (id, name, kind) = if max {
        (format!("rx{mm}_rgb_max"), format!("RX{mm} RGB MAX"), types::RX_RGB_MAX)
    } else {
        (format!("rx{mm}_rgb"), format!("RX{mm} RGB"), types::RX_RGB)
    };
    layout(
        &id,
        &name,
        ComponentKind::Fan,
        [size, size],
        vec![ring("Hub ring", 8, c, 0.15 * size, 3.5)],
        &[fit(kind)],
        &format!("8 LEDs, drawn round the hub. The hub can't tell the sizes apart: choose it in the hub's LED layout. {GUESS}"),
    )
}

/// A round cap of `size` mm with `outer` LEDs round its edge and `inner` in the
/// middle (a pump head).
fn cap(id: &str, name: &str, size: f32, outer: u16, inner: u16, kind: u8, description: &str) -> ComponentDef {
    let c = [size / 2.0; 2];
    let mut groups = vec![ring("Cap ring", outer, c, 0.42 * size, 3.0)];
    if inner > 0 {
        groups.push(ring_from("Centre", inner, c, 0.13 * size, 45.0, 3.0));
    }
    layout(id, name, ComponentKind::Round, [size, size], groups, &[fit(kind)], description)
}

/// `def`, which sits on the CPU socket (a pump head, a CPU block).
fn cpu(mut def: ComponentDef) -> ComponentDef {
    def.mount = Some("cpu".into());
    def
}

/// Candela's own layouts for the LINK devices it knows, in the order the hub's LED
/// layout offers them (the first that fits a device is its default).
pub fn components() -> Vec<ComponentDef> {
    let pump = format!("20 LEDs: 16 round the cap, then 4 in the middle, which an LCD screen module covers (OpenLinkHub's order). {GUESS}");
    vec![
        qx(120.0),
        qx(140.0),
        lx(120.0),
        lx(140.0),
        rx(120.0, false),
        rx(140.0, false),
        rx(120.0, true),
        rx(140.0, true),
        {
            // OpenLinkHub and OpenRGB share an LED map for this cap: its ring starts
            // at about 108° and runs clockwise (research note `corsair-rgb-devices.md`).
            let mut c = cap(
                "aio_pump",
                "iCUE LINK AIO pump head",
                68.0,
                16,
                4,
                types::AIO,
                "20 LEDs: 16 round the cap from about 4 o'clock clockwise (OpenLinkHub's and OpenRGB's map), then 4 in the middle, which an LCD screen module covers. Where the middle 4 sit is a guess: walk the LEDs, and fix the order in a copy if it is wrong.",
            );
            if let Shape::Ring { start_deg, .. } = &mut c.groups[0].shape {
                *start_deg = 108.0;
            }
            cpu(c)
        },
        cpu(cap("titan_pump", "iCUE LINK TITAN pump head", 70.0, 16, 4, types::TITAN, &pump)),
        cap(
            "lcd_module",
            "iCUE LINK AIO LCD screen module",
            70.0,
            24,
            0,
            types::LCD_MODULE,
            &format!("24 LEDs round the screen, which sits on a LINK AIO's pump head; its picture goes over its own USB cable. {GUESS}"),
        ),
        cpu(cap("xc7_rgb_elite", "XC7 RGB ELITE CPU block", 80.0, 24, 0, types::XC7, &format!("24 LEDs round the top of the block. {GUESS}"))),
        cap(
            "xd5_rgb_elite",
            "XD5 RGB ELITE pump and reservoir",
            80.0,
            22,
            0,
            types::XD5,
            &format!("22 LEDs, drawn as a ring seen from above. {GUESS}"),
        ),
        cap(
            "xd6_rgb_elite",
            "XD6 RGB ELITE pump and reservoir",
            80.0,
            22,
            0,
            types::XD6,
            &format!("22 LEDs, drawn as a ring seen from above. {GUESS}"),
        ),
        layout(
            "hx1000i_shift_crystal",
            "HX1000i SHIFT CRYSTAL",
            ComponentKind::Fan,
            [140.0, 140.0],
            vec![ring("Hub ring", 8, [70.0, 70.0], 0.15 * 140.0, 3.5)],
            &[Fit::CorsairLink { kind: types::CRYSTAL, model: Some(0) }],
            &format!("The power supply's 8 LEDs round its fan, drawn as an RX RGB fan's (iCUE's own layout). {GUESS}"),
        ),
        layout(
            "xg7_rgb",
            "XG7 RGB GPU block",
            ComponentKind::Strip,
            [200.0, 16.0],
            vec![line("Light bar", 16, [8.0, 8.0], [192.0, 8.0], 4.0)],
            &[fit(types::XG7)],
            "16 LEDs through the iCUE LINK GPU RGB adapter, drawn as one bar; which end is LED 1 is a guess.",
        ),
        layout(
            "case_9000d",
            "9000D RGB AIRFLOW lighting",
            ComponentKind::Other,
            [200.0, 60.0],
            vec![
                line("Logo", 4, [85.0, 14.0], [115.0, 14.0], 3.5),
                line("I/O panel", 18, [12.0, 46.0], [188.0, 46.0], 3.5),
            ],
            &[Fit::CorsairLink { kind: types::ADAPTER, model: Some(1) }],
            "22 LEDs behind a LINK adapter: the logo's 4, then the I/O panel's 18 (OpenLinkHub's preset). Where they sit is a guess.",
        ),
        layout(
            "case_5000t",
            "5000T RGB lighting",
            ComponentKind::Other,
            [300.0, 200.0],
            [32u16, 38, 32, 32, 38, 32]
                .iter()
                .enumerate()
                .map(|(i, &n)| {
                    let x = 25.0 + 50.0 * i as f32;
                    line(&format!("Strip {}", i + 1), n, [x, 10.0], [x, 190.0], 3.0)
                })
                .collect(),
            &[Fit::CorsairLink { kind: types::ADAPTER, model: Some(2) }],
            "204 LEDs behind a LINK adapter in six strips of 32, 38, 32, 32, 38 and 32 (OpenLinkHub's preset), drawn side by side: where they run in the case is a guess.",
        ),
    ]
}

/// The layout of a device that describes itself (type `0x1A`: RX II fans, TITAN II
/// pumps, the 5″ LCD module): `leds` LEDs in a ring, drawn as a fan (model 0), a
/// round cap (models 1 and 8) or a box. Not registered: the driver makes one for
/// each such device it finds, named as the device names itself.
pub fn self_described(model: u8, name: &str, leds: u16) -> ComponentDef {
    let (kind, size, radius) = match model {
        0 => (ComponentKind::Fan, 120.0, 0.3),
        1 | 8 => (ComponentKind::Round, 70.0, 0.42),
        _ => (ComponentKind::Other, 100.0, 0.4),
    };
    let c = [size / 2.0; 2];
    let name = if name.trim().is_empty() { "iCUE LINK device" } else { name.trim() };
    let def = layout(
        &format!("self_described_{model}_{leds}"),
        name,
        kind,
        [size, size],
        vec![ring("LEDs", leds.max(1), c, radius * size, 3.5)],
        &[],
        "The LED count the device reports itself; where they sit isn't known, so they are drawn as one ring.",
    );
    // A pump (a TITAN II's head) sits on the CPU socket.
    if name.to_lowercase().contains("pump") { cpu(def) } else { def }
}

/// Distance between two LEDs of an LS350 Aurora strip: 350 mm / 40 LEDs.
pub const ADAPTER_PITCH_MM: f32 = 8.75;
/// Most LEDs behind one LINK adapter (iCUE's limit).
pub const ADAPTER_MAX_LEDS: u16 = 204;

/// The LEDs behind a LINK adapter (strips, as many as the hub's LED layout says),
/// drawn as one straight run at the LS350 Aurora's pitch.
pub fn adapter(leds: u16) -> ComponentDef {
    let n = leds.clamp(1, ADAPTER_MAX_LEDS);
    let w = f32::from(n) * ADAPTER_PITCH_MM;
    layout(
        &format!("adapter_{n}"),
        "iCUE LINK adapter strips",
        ComponentKind::Strip,
        [w, 12.0],
        vec![line("Strips", n, [ADAPTER_PITCH_MM / 2.0, 6.0], [w - ADAPTER_PITCH_MM / 2.0, 6.0], 4.0)],
        &[],
        "The strips behind a LINK adapter, as one run.",
    )
}

/// Most LEDs on one port of a COMMANDER DUO (iCUE's limit).
const DUO_PORT_MAX_LEDS: u16 = 50;

/// The strip on one of a COMMANDER DUO's ARGB ports, with the LEDs it counted there.
pub fn duo_port(leds: u16) -> ComponentDef {
    let n = leds.clamp(1, DUO_PORT_MAX_LEDS);
    let pitch = super::chain::PLAIN_PITCH_MM;
    let w = f32::from(n) * pitch;
    layout(
        &format!("duo_port_{n}"),
        "COMMANDER DUO port",
        ComponentKind::Strip,
        [mm(w), 12.0],
        vec![line("LED", n, [pitch / 2.0, 6.0], [w - pitch / 2.0, 6.0], 4.0)],
        &[],
        "What hangs on an ARGB port of a COMMANDER DUO, as one run.",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candelas_layouts_are_valid_and_counted_as_the_sources_agree() {
        let all = components();
        for c in &all {
            c.validate().unwrap_or_else(|e| panic!("{}: {e}", c.id));
            assert!(c.id.starts_with(ID_PREFIX), "{}", c.id);
        }
        let leds = |id: &str| all.iter().find(|c| c.id == format!("{ID_PREFIX}{id}")).unwrap().led_count();
        assert_eq!((leds("qx120_rgb"), leds("qx140_rgb")), (34, 34));
        assert_eq!((leds("lx120_rgb"), leds("lx140_rgb")), (18, 18));
        assert_eq!((leds("rx120_rgb"), leds("rx140_rgb_max")), (8, 8));
        assert_eq!((leds("aio_pump"), leds("titan_pump"), leds("lcd_module")), (20, 20, 24));
        assert_eq!((leds("xc7_rgb_elite"), leds("xd5_rgb_elite"), leds("xd6_rgb_elite"), leds("xg7_rgb")), (24, 22, 22, 16));
        assert_eq!((leds("case_9000d"), leds("case_5000t")), (22, 204));
        assert_eq!(leds("hx1000i_shift_crystal"), 8);
        // Ids are unique.
        for (i, c) in all.iter().enumerate() {
            assert!(all[..i].iter().all(|o| o.id != c.id), "duplicate {}", c.id);
        }
    }

    #[test]
    fn candelas_layouts_are_in_round_millimetres() {
        let round = |v: f32| (v * 100.0 - (v * 100.0).round()).abs() < 1e-3;
        for c in components() {
            for g in &c.groups {
                let nums: Vec<f32> = match &g.shape {
                    Shape::Ring { center, radius, .. } => vec![center[0], center[1], *radius],
                    Shape::Line { from, to, .. } => vec![from[0], from[1], to[0], to[1]],
                    _ => Vec::new(),
                };
                assert!(nums.iter().all(|&v| round(v)), "{} {}: {nums:?}", c.id, g.name);
            }
            // Served as JSON values too (f32 widened to f64): no 28.559999465942383.
            let json = serde_json::to_value(&c).unwrap().to_string();
            assert!(!json.contains("0000") && !json.contains("9999"), "{}: {json}", c.id);
        }
    }

    #[test]
    fn made_up_layouts_hold_the_counted_leds() {
        for model in [0, 1, 8, 9] {
            let c = self_described(model, " RX120 RGB II ", 12);
            c.validate().unwrap();
            assert_eq!(c.led_count(), 12);
            assert!(c.fits.is_empty());
        }
        assert_eq!(self_described(0, "", 8).name, "iCUE LINK device");
        for n in [1, 40, 80, 204, 300] {
            let a = adapter(n);
            a.validate().unwrap();
            assert_eq!(a.led_count(), usize::from(n.min(ADAPTER_MAX_LEDS)));
            let d = duo_port(n);
            d.validate().unwrap();
            assert_eq!(d.led_count(), usize::from(n.min(DUO_PORT_MAX_LEDS)));
        }
    }
}
