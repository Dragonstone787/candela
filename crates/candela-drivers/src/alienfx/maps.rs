//! Which light sits where, from section 9 of `docs/protocols/alienfx.md`: zone ids
//! of the AW-ELC controller by platform id or by model, and the light bits of the
//! older controllers. Laptops' power buttons and status lights are left out, as
//! the firmware drives them.

use candela_core::{DeviceKind, ZoneInfo, ZoneLayout};

/// How the lights of a part sit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    Row,
    /// One colour for all of them (a diffuser in front of several LEDs).
    One,
    /// A circle, clockwise from the top.
    Ring,
    /// A tall loop of two columns: up the right one, then down the left one.
    Loop,
}

/// A part of the case with its lights: zone ids, or bit numbers on the older
/// controllers.
#[derive(Clone, Copy, Debug)]
struct Part {
    name: &'static str,
    shape: Shape,
    lights: &'static [u8],
    /// Each light's name; empty where there are none.
    names: &'static [&'static str],
}

const fn shaped(name: &'static str, shape: Shape, lights: &'static [u8]) -> Part {
    Part {
        name,
        shape,
        lights,
        names: &[],
    }
}

const fn row(name: &'static str, lights: &'static [u8]) -> Part {
    shaped(name, Shape::Row, lights)
}

const fn named(name: &'static str, lights: &'static [u8], names: &'static [&'static str]) -> Part {
    Part {
        name,
        shape: Shape::Row,
        lights,
        names,
    }
}

/// The lights of one model.
#[derive(Clone, Copy, Debug)]
pub(super) struct Model {
    pub name: &'static str,
    pub kind: DeviceKind,
    parts: &'static [Part],
}

const fn laptop(name: &'static str, parts: &'static [Part]) -> Model {
    Model {
        name,
        kind: DeviceKind::Keyboard,
        parts,
    }
}

const fn desktop(name: &'static str, parts: &'static [Part]) -> Model {
    Model {
        name,
        kind: DeviceKind::Controller,
        parts,
    }
}

const FOUR: &[&str] = &["Left", "Centre left", "Centre right", "Right"];
const WITH_NUMPAD: &[&str] = &["Left", "Middle", "Right", "Number pad"];
const SIDES: &[&str] = &["Left", "Right"];

const KEYS_WITH_NUMPAD: &[Part] = &[named("Keyboard", &[0, 1, 2, 3], WITH_NUMPAD)];
const KEYS_10_TO_13: &[Part] = &[row("Keyboard", &[0x10, 0x11, 0x12, 0x13])];

/// The front ring of the Aurora desktops: 60 LEDs in two columns of 30, from the
/// bottom of the right one round to the bottom of the left one.
const AURORA_RING: &[u8] = &[
    5, 4, 3, 2, 1, 0, 11, 10, 9, 8, 7, 6, 23, 22, 21, 20, 19, 18, 35, 34, 33, 32, 31, 30, 47, 46,
    45, 44, 43, 42, 59, 58, 57, 56, 55, 54, 53, 52, 51, 50, 49, 48, 41, 40, 39, 38, 37, 36, 29, 28,
    27, 26, 25, 24, 17, 16, 15, 14, 13, 12,
];

/// The front ring of the 2025 Area-51, 88 LEDs clockwise from the top centre: the
/// description's order (counter-clockwise) backwards. Another report disagrees
/// with it (section 14, question 14).
const AREA51_RING: &[u8] = &[
    0x2A, 0x2B, 0x2C, 0x2D, 0x2E, 0x2F, 0x1E, 0x1F, 0x20, 0x21, 0x22, 0x23, 0x12, 0x13, 0x14, 0x15,
    0x16, 0x17, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x5A, 0x5B, 0x5C, 0x5D, 0x5E, 0x4E, 0x4F, 0x50,
    0x51, 0x52, 0x42, 0x43, 0x44, 0x45, 0x46, 0x36, 0x37, 0x38, 0x39, 0x3A, 0x30, 0x31, 0x32, 0x33,
    0x34, 0x3C, 0x3D, 0x3E, 0x3F, 0x40, 0x48, 0x49, 0x4A, 0x4B, 0x4C, 0x54, 0x55, 0x56, 0x57, 0x58,
    0x29, 0x28, 0x27, 0x26, 0x25, 0x24, 0x1D, 0x1C, 0x1B, 0x1A, 0x19, 0x18, 0x11, 0x10, 0x0F, 0x0E,
    0x0D, 0x0C, 0x05, 0x04, 0x03, 0x02, 0x01, 0x00,
];

/// The AW-ELC models told apart by the platform id the controller reports.
pub(super) const PLATFORMS: &[(u16, Model)] = &[
    (
        0x0104,
        laptop(
            "Alienware 15 R4",
            &[
                named("Keyboard", &[7, 6, 5, 4], FOUR),
                row("Macro keys", &[0x0C]),
                row("Touchpad", &[2]),
                row("Alien head", &[0]),
                row("Word mark", &[1]),
                named("Chassis strips", &[8, 9], SIDES),
                named("Lid strips", &[0x0A, 0x0B], SIDES),
            ],
        ),
    ),
    (0x0C01, laptop("Dell G5 15 SE 5505", KEYS_WITH_NUMPAD)),
    // Sixteen zones, whatever count it reports; which is which isn't known.
    (
        0x0A01,
        laptop(
            "Dell G7 7500",
            &[row(
                "Lights",
                &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
            )],
        ),
    ),
    (
        0x0E03,
        laptop("Dell G15 5511", &[row("Keyboard", &[0, 1, 2, 3])]),
    ),
    (0x0E07, laptop("Dell G15 5520", KEYS_10_TO_13)),
    (0x0E0A, laptop("Dell G15 5530", KEYS_10_TO_13)),
    (
        0x1201,
        laptop(
            "Alienware m18 R1",
            &[row("Rear ring", &[0, 1]), row("Logo", &[2])],
        ),
    ),
    (
        0x0811,
        desktop(
            "Alienware Aurora ACT1250",
            &[
                shaped("Front ring", Shape::Loop, AURORA_RING),
                shaped("Alien head", Shape::One, &[63, 64, 65]),
                row("Rear fan", &[68]),
                row("CPU cooler", &[69]),
            ],
        ),
    ),
    (
        0x0812,
        desktop(
            "Alienware Area-51 (2025)",
            &[
                shaped("Front ring", Shape::Ring, AREA51_RING),
                row(
                    "Power button",
                    &[0x35, 0x3B, 0x41, 0x47, 0x4D, 0x53, 0x59, 0x5F],
                ),
                row("Logo", &[0x60]),
                row("Interior", &[0x61]),
                row("Front fans", &[0x62]),
                row("Power supply fans", &[0x63]),
                row("CPU cooler", &[0x64]),
            ],
        ),
    ),
];

/// The AW-ELC models whose platform id nobody has recorded: the user picks one.
pub(super) const MODELS: &[Model] = &[
    laptop(
        "Alienware 17 R5",
        &[
            named(
                "Keyboard",
                &[7, 6, 5, 4],
                &["Left", "Centre", "Right", "Number pad"],
            ),
            row("Macro keys", &[0x0C]),
            row("Touchpad", &[2]),
            row("Alien head", &[0]),
            row("Logo", &[1]),
            named("Chassis strips", &[8, 9], SIDES),
            named("Lid strips", &[0x0A, 0x0B], SIDES),
        ],
    ),
    laptop(
        "Alienware m15 R1",
        &[
            named("Keyboard", &[2, 3, 4, 5], FOUR),
            row("Alien head", &[0]),
        ],
    ),
    laptop(
        "Alienware m15 R2",
        &[row(
            "Rear strip and lid",
            &[0, 1, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
        )],
    ),
    laptop(
        "Alienware m15 R3/R4",
        &[row("Rear ring", &[0, 1]), row("Logo", &[3])],
    ),
    laptop(
        "Alienware m15 R6 (4 zones)",
        &[
            named("Keyboard", &[4, 5, 6, 7], FOUR),
            named("Rear", &[1, 0], SIDES),
            row("Alien head", &[3]),
        ],
    ),
    laptop(
        "Alienware m16 R1",
        &[
            named("Rear ring", &[1, 0], &["Top", "Bottom"]),
            row("Logo", &[2]),
        ],
    ),
    laptop(
        "Alienware m16 R2",
        &[row("Haptic", &[0]), row("Rear", &[2])],
    ),
    laptop(
        "Alienware m17 R3/R4, Area-51m R2",
        &[
            named("Rear ring", &[3, 4], &["Top", "Bottom"]),
            row("Alien head", &[0]),
            row("Touchpad", &[1]),
        ],
    ),
    laptop(
        "Alienware m17 R5",
        &[named("Rear ring", &[0, 1], SIDES), row("Alien head", &[3])],
    ),
    laptop(
        "Alienware m18",
        &[row("Rear vents", &[0, 1]), row("Logo", &[2])],
    ),
    laptop(
        "Alienware m18 R2",
        &[row("Exhaust", &[0, 1]), row("Lid", &[2])],
    ),
    laptop(
        "Alienware x17 R1",
        &[
            row("Rear ring", &[10, 11, 12, 13, 14, 15, 16, 17, 18, 19]),
            row("Touchpad", &[2, 3, 4, 5, 6, 7, 8, 9]),
            row("Alien head", &[1]),
        ],
    ),
    laptop(
        "Alienware Area-51m R1",
        &[
            row("Rear vents", &[3, 4]),
            row("Logo", &[0]),
            row("Touchpad", &[1]),
        ],
    ),
    desktop(
        "Alienware Aurora R9",
        &[
            row("Front ring", &[1]),
            row("Power button", &[0]),
            row("Logo", &[2]),
        ],
    ),
    desktop(
        "Alienware Aurora R11",
        &[
            row("Front ring", &[1]),
            row("Power button", &[0]),
            row("Rear", &[2]),
            row("Logo", &[3]),
        ],
    ),
    desktop(
        "Alienware Aurora R12",
        &[row("Front ring", &[0]), row("Alien head", &[1])],
    ),
    desktop(
        "Alienware Aurora R16",
        &[
            shaped("Front ring", Shape::Loop, AURORA_RING),
            shaped("Alien head", Shape::One, &[63, 64, 65]),
            row("Lights", &[68, 69, 70]),
        ],
    ),
    laptop(
        "Dell G5 5500",
        &[
            named("Keyboard", &[0, 1, 2, 3], WITH_NUMPAD),
            row("Light bar", &[15, 14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4]),
        ],
    ),
    laptop("Dell G5 5515", &[named("Keyboard", &[8, 9, 10, 11], FOUR)]),
    laptop("Dell G7 7590", KEYS_WITH_NUMPAD),
    laptop(
        "Dell G7 7700",
        &[row(
            "Lights",
            &[1, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
        )],
    ),
    laptop(
        "Dell G15 SE 5521",
        &[row(
            "Lights",
            &[
                0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x0E, 0x0F, 0x10, 0x11,
                0x12, 0x13,
            ],
        )],
    ),
];

const OLD_KEYS: Part = named("Keyboard", &[3, 2, 1, 0], FOUR);

/// The older controllers whose light bits are known (section 9.4), by product id.
pub(super) const OLDER: &[(u16, Model)] = &[
    (
        0x0526,
        desktop(
            "Alienware Area-51 R2/R4",
            &[
                named("Left panel", &[5, 7, 6], &["Top", "Front", "Rear"]),
                named("Right panel", &[0, 1, 2], &["Top", "Front", "Rear"]),
                named("Front panel", &[11, 12], SIDES),
            ],
        ),
    ),
    (
        0x0527,
        laptop(
            "Alienware 13",
            &[OLD_KEYS, row("Front logo", &[5]), row("Screen logo", &[6])],
        ),
    ),
    (
        0x0528,
        laptop(
            "Alienware 17 R3",
            &[
                OLD_KEYS,
                row("Macro keys", &[13]),
                row("Alien head", &[5]),
                row("Logo", &[6]),
                named("Speakers", &[11, 12], SIDES),
            ],
        ),
    ),
    (
        0x0529,
        laptop(
            "Alienware 13 R3",
            &[
                OLD_KEYS,
                row("Alien head", &[5]),
                row("Logo", &[6]),
                row("Touchpad", &[7]),
            ],
        ),
    ),
    (
        0x0530,
        laptop(
            "Alienware 17 R4",
            &[
                OLD_KEYS,
                row("Macro keys", &[14]),
                row("Alien head", &[5]),
                row("Logo", &[6]),
                row("Touchpad", &[7]),
                named("Chassis bars", &[10, 11], SIDES),
                named("Display bars", &[12, 13], SIDES),
            ],
        ),
    ),
];

/// A device's lights as Candela sees them: its zones, and each LED's lights.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Map {
    pub zones: Vec<ZoneInfo>,
    pub leds: Vec<Vec<u8>>,
}

impl Map {
    /// The lights of `model` whose number is below `count`: a zone id at or above
    /// the controller's count makes it refuse a whole frame.
    pub(super) fn of(model: &Model, count: Option<u8>) -> Self {
        let mut map = Map {
            zones: Vec::new(),
            leds: Vec::new(),
        };
        for part in model.parts {
            let kept: Vec<(usize, u8)> = part
                .lights
                .iter()
                .copied()
                .enumerate()
                .filter(|&(_, l)| count.is_none_or(|n| l < n))
                .collect();
            if kept.is_empty() {
                continue;
            }
            let lights: Vec<u8> = kept.iter().map(|k| k.1).collect();
            let leds = if part.shape == Shape::One {
                1
            } else {
                lights.len()
            };
            let layout = match part.shape {
                _ if leds == 1 => ZoneLayout::Single,
                Shape::Row | Shape::One => ZoneLayout::Linear,
                Shape::Ring => ZoneLayout::Ring,
                Shape::Loop => two_columns(leds),
            };
            let mut zone = ZoneInfo::new(part.name, leds, layout);
            if !part.names.is_empty() {
                zone.led_names = kept.iter().map(|k| part.names[k.0].to_string()).collect();
            }
            map.zones.push(zone);
            if part.shape == Shape::One {
                map.leds.push(lights);
            } else {
                map.leds.extend(lights.into_iter().map(|l| vec![l]));
            }
        }
        map
    }

    /// Zone ids 0 to `count` − 1, which nobody has named.
    pub(super) fn numbered(count: u8) -> Self {
        let mut zone = ZoneInfo::new("Lights", usize::from(count), ZoneLayout::Linear);
        zone.led_names = (0..count).map(|i| format!("Zone {i}")).collect();
        Self {
            zones: vec![zone],
            leds: (0..count).map(|i| vec![i]).collect(),
        }
    }

    /// Every light it names.
    pub(super) fn lights(&self) -> Vec<u8> {
        self.leds.iter().flatten().copied().collect()
    }
}

/// `n` LEDs up the right side and down the left one.
fn two_columns(n: usize) -> ZoneLayout {
    let half = n.div_ceil(2);
    let step = 1.0 / (half.max(2) - 1) as f32;
    let points = (0..n)
        .map(|i| {
            if i < half {
                [1.0, 1.0 - i as f32 * step]
            } else {
                [0.0, (i - half) as f32 * step]
            }
        })
        .collect();
    ZoneLayout::Points { points }
}

fn find(table: &'static [(u16, Model)], id: u16) -> Option<&'static Model> {
    table.iter().find(|p| p.0 == id).map(|p| &p.1)
}

/// The model of a platform id.
pub(super) fn platform(id: u16) -> Option<&'static Model> {
    find(PLATFORMS, id)
}

/// The older controller of a product id.
pub(super) fn older(pid: u16) -> Option<&'static Model> {
    find(OLDER, pid)
}
