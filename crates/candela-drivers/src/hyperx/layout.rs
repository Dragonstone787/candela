//! Where each LED sits (section 9 of `docs/protocols/hyperx.md`), and where its
//! colour goes in the messages: its address.
//!
//! An address is a slot for variants F and R, an LED index for variant C, and for
//! variant P a key's byte offset in the three planes ([`EXTRA`] and up: the Elite
//! RGB's extra block), a ring slot of the Surge ([`SURGE_LOGO`]: its logo) or a
//! colour of the one-message mice; for variant D it is the zone's place in the
//! product's zone list.
//!
//! Key names follow Candela's own (as the LampArray driver names keys), so the
//! Chroma layer places them; the cells come from the same grid, with the moves
//! the compact boards need. Every board's keys are those section 9 lists, ISO and
//! ABNT2 extras included: a slot without an LED on the board in hand is harmless.

use candela_core::chroma::razer_key;
use candela_core::{ZoneInfo, ZoneLayout};

/// The Elite RGB's extra-block LEDs (section 9.7) are addressed from here on;
/// the key offsets of variant P stay below it.
pub(super) const EXTRA: u16 = 0x100;
/// The Surge's logo, after its 32 ring slots (section 4.4).
pub(super) const SURGE_LOGO: u16 = 32;

/// The keys section 9's tables name with words of their own.
const ISO_LEFT: &str = "\\ (ISO)";
const ISO_HASH: &str = "#";
const ABNT_SLASH: &str = "/ (ABNT2)";
const SPACE_LEFT: &str = "Space left";
const SPACE_RIGHT: &str = "Space right";
const MUHENKAN: &str = "Muhenkan";
const HENKAN: &str = "Henkan";
const KANA: &str = "Kana";

/// The LED arrangements of section 9, one per product family.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Board {
    /// Two halves: slot 0 upper, slot 1 lower (section 9.1).
    QuadCastS,
    /// Two rings: slot 0 upper, slot 1 lower.
    DuoCast,
    /// Two parts: slot 0 lower, slot 1 upper (castlight's order).
    QuadCast2,
    /// The QuadCast 2 S: 12 columns of 9 in a zigzag (section 9.2).
    Columns,
    /// Section 9.3.
    Origins,
    /// Section 9.4.
    Elite2,
    /// Section 9.5.
    Origins60,
    Origins65,
    /// Section 9.6.
    OriginsCore,
    /// Section 9.8.
    Origins2_65,
    /// Section 16.3 b.
    Origins2Pro65,
    /// Section 16.3 a.
    Origins2_1800,
    /// Section 9.9, and 16.3 e.
    Rise75,
    /// Section 16.3 d: the full-size Alloy Rise.
    Rise,
    /// The Eve 1800's ten zones, left to right (section 16.2).
    TenZones,
    /// The Pulsefire Saga: the wheel, and four at the rear from left to right
    /// (section 16.2).
    Saga,
    /// The SoloCast 2 Pro's ring, drawn flat in slot order (section 16.2).
    FlatRing,
    /// The FlipCast's row (section 16.2).
    FlipRow,
    /// The Cloud Flight 2: two zones on each cup.
    EarCups,
    /// Section 9.7: the key planes, the light bar and the media keys.
    EliteRgb,
    /// Section 9.7: the key planes.
    FpsRgb,
    /// Section 9.10: the ring and the logo.
    Surge,
    /// One zone of one LED, so named.
    One(&'static str),
    /// The scroll wheel (address 0) and the logo (address 1).
    WheelAndLogo,
    /// Section 9.11: 20 LEDs around the edge.
    FuryUltra,
    /// Section 9.11: the bottom-left and top-right corner.
    Corners,
}

/// A device's zones, and the address of each LED of the frame (the zones' LEDs
/// one after the other, in zone order).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Lamps {
    pub zones: Vec<ZoneInfo>,
    pub addresses: Vec<u16>,
    /// Addresses that are no LED of their own in Candela, each with the address
    /// whose colour it shows. A Japanese board's Yen and Ro sit where the other
    /// boards have the left end of Backspace and of right Shift, and Candela's
    /// grid has no cell between them; and the Alloy Rise's map names three keys
    /// twice (section 16.3 d).
    pub follow: Vec<(u16, u16)>,
}

impl Lamps {
    fn push(&mut self, zone: ZoneInfo, addresses: impl IntoIterator<Item = u16>) {
        self.addresses.extend(addresses);
        self.zones.push(zone);
    }

    /// One more than the highest address: the length of the colour list the
    /// messages are built from.
    pub fn space(&self) -> usize {
        self.addresses
            .iter()
            .chain(self.follow.iter().map(|(a, _)| a))
            .max()
            .map_or(0, |&a| usize::from(a) + 1)
    }
}

/// The zones and addresses of `board`. `abnt2`: the Origins Core said it is a
/// Brazilian board, whose extra key (index 83) is lit (section 9.6).
pub(super) fn lamps(board: Board, abnt2: bool) -> Lamps {
    let mut out = Lamps {
        zones: Vec::new(),
        addresses: Vec::new(),
        follow: Vec::new(),
    };
    match board {
        Board::QuadCastS => mic(&mut out, ["Upper half", "Lower half"], [0, 1]),
        Board::DuoCast => mic(&mut out, ["Upper ring", "Lower ring"], [0, 1]),
        Board::QuadCast2 => mic(&mut out, ["Upper part", "Lower part"], [1, 0]),
        Board::Columns => columns(&mut out),
        Board::Origins => keys(&mut out, board, ORIGINS.iter().copied()),
        Board::Elite2 => {
            let keys_ = ORIGINS
                .iter()
                .copied()
                .filter(|&(slot, _)| slot != 76 && slot != 77)
                .chain([(59, "Menu")]);
            keys(&mut out, board, keys_);
            strip(&mut out, "Media keys", &ELITE_2_MEDIA);
            let bar: Vec<(u16, String)> = (0..18u16)
                .map(|n| (126 + n, format!("Light bar {}", n + 1)))
                .collect();
            strip_owned(&mut out, "Light bar", bar);
        }
        Board::Origins60 => keys(
            &mut out,
            board,
            ORIGINS_60_65
                .iter()
                .copied()
                .chain(ORIGINS_60_END.iter().copied()),
        ),
        Board::Origins65 => keys(
            &mut out,
            board,
            ORIGINS_60_65
                .iter()
                .copied()
                // The 65's ISO slots aren't described (section 9.5, open
                // question 32): dark.
                .filter(|&(slot, _)| slot != 42 && slot != 45)
                .chain(ORIGINS_65_END.iter().copied()),
        ),
        Board::OriginsCore => keys(
            &mut out,
            board,
            ORIGINS_CORE
                .iter()
                .copied()
                .filter(|&(index, _)| index != 83 || abnt2),
        ),
        Board::Origins2_65 => {
            keys(&mut out, board, ORIGINS_2_65.iter().copied());
            out.follow = vec![(58, 13), (75, 56)];
        }
        Board::Origins2Pro65 => {
            keys(&mut out, board, ORIGINS_2_PRO_65.iter().copied());
            out.follow = vec![(13, 14), (58, 59)];
        }
        Board::Origins2_1800 => {
            keys(&mut out, board, ORIGINS_2_1800.iter().copied());
            out.follow = vec![(12, 31), (83, 84)];
        }
        Board::TenZones => {
            let zones: Vec<(u16, String)> =
                (0..10u16).map(|n| (n, format!("Zone {}", n + 1))).collect();
            strip_owned(&mut out, "Keyboard", zones);
        }
        Board::Saga => {
            out.push(single("Scroll wheel"), [0]);
            let rear: Vec<(u16, String)> = (1..5u16).map(|n| (n, format!("Rear {n}"))).collect();
            strip_owned(&mut out, "Rear", rear);
        }
        Board::FlatRing => out.push(ZoneInfo::new("Ring", 15, ZoneLayout::Linear), 0..15),
        Board::FlipRow => {
            let order = [11, 12, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
            out.push(
                ZoneInfo::new("Lights", order.len(), ZoneLayout::Linear),
                order,
            );
        }
        Board::EarCups => {
            let mut zone = ZoneInfo::new(
                "Lights",
                4,
                ZoneLayout::Points {
                    points: vec![[0.0, 1.0], [0.0, 0.0], [1.0, 1.0], [1.0, 0.0]],
                },
            );
            zone.led_names = ["Left lower", "Left upper", "Right lower", "Right upper"]
                .map(String::from)
                .to_vec();
            out.push(zone, 0..4);
        }
        Board::Rise75 | Board::Rise => {
            // Top to bottom: on the Rise 75 the left bar on the odd slots from 89,
            // the right on the even ones from 90; on the full-size Rise the left on
            // the even ones from 116, the right on the odd ones from 117.
            let (left, right) = if board == Board::Rise {
                keys(&mut out, board, ALLOY_RISE.iter().copied());
                out.follow = vec![(32, 33), (91, 92), (130, 101), (131, 105), (132, 106)];
                (116, 117)
            } else {
                keys(&mut out, board, RISE_75.iter().copied());
                out.follow = vec![(27, 28), (72, 73)];
                (89, 90)
            };
            let bar = |out: &mut Lamps, name: &str, first: u16, x: f32| {
                let mut zone = ZoneInfo::new(
                    name,
                    7,
                    ZoneLayout::Points {
                        points: (0..7).map(|i| [0.5, i as f32 / 6.0]).collect(),
                    },
                );
                zone.led_names = (1..=7).map(|i| format!("{name} {i}")).collect();
                out.push(
                    zone.with_rect([x, 0.0, 0.03, 1.0]),
                    (0..7).map(|i| first + 2 * i),
                );
            };
            out.zones[0].rect = Some([0.05, 0.0, 0.9, 1.0]);
            bar(&mut out, "Left side bar", left, 0.0);
            bar(&mut out, "Right side bar", right, 0.97);
        }
        Board::EliteRgb | Board::FpsRgb => {
            keys(&mut out, board, PLANE_KEYS.iter().copied());
            if board == Board::EliteRgb {
                let bar: Vec<(u16, String)> = (0..18u16)
                    .map(|n| (EXTRA + n, format!("Light bar {}", n + 1)))
                    .collect();
                strip_owned(&mut out, "Light bar", bar);
                strip(&mut out, "Media keys", &ELITE_RGB_MEDIA);
            }
        }
        Board::Surge => {
            let mut ring = ZoneInfo::new(
                "Ring",
                31,
                ZoneLayout::Points {
                    points: (1..32).map(surge_point).collect(),
                },
            );
            ring.led_names = (1..32).map(|k| format!("Ring {k}")).collect();
            // SR lights slots 1 to 31 and places them; slot 0 has no place in the
            // description and stays dark (open question 31).
            out.push(ring, 1..32);
            out.push(single("Logo"), [SURGE_LOGO]);
        }
        Board::One(name) => out.push(single(name), [0]),
        Board::WheelAndLogo => {
            out.push(single("Scroll wheel"), [0]);
            out.push(single("Logo"), [1]);
        }
        Board::FuryUltra => {
            let zone = ZoneInfo::new(
                "Edge",
                20,
                ZoneLayout::Points {
                    points: (0..20).map(fury_point).collect(),
                },
            );
            out.push(zone, 0..20);
        }
        Board::Corners => {
            let mut zone = ZoneInfo::new(
                "Corners",
                2,
                ZoneLayout::Points {
                    points: vec![[0.0, 1.0], [1.0, 0.0]],
                },
            );
            zone.led_names = vec!["Bottom left".into(), "Top right".into()];
            out.push(zone, [0, 1]);
        }
    }
    out
}

fn single(name: &str) -> ZoneInfo {
    let mut zone = ZoneInfo::new(name, 1, ZoneLayout::Single);
    zone.led_names = vec![name.to_string()];
    zone
}

/// A microphone's two lights, upper first; `slots`: where each goes.
fn mic(out: &mut Lamps, names: [&str; 2], slots: [u16; 2]) {
    let mut zone = ZoneInfo::new(
        "Lights",
        2,
        ZoneLayout::Points {
            points: vec![[0.5, 0.25], [0.5, 0.75]],
        },
    );
    zone.led_names = names.iter().map(|n| n.to_string()).collect();
    out.push(zone, slots);
}

/// The QuadCast 2 S's capsule as a 12 × 9 grid: column k holds LEDs 9k to 9k + 8,
/// from the bottom up in even columns and from the top down in odd ones.
fn columns(out: &mut Lamps) {
    let (width, height) = (12u16, 9u16);
    let mut map = vec![None; usize::from(width * height)];
    for col in 0..width {
        for row in 0..height {
            let led = if col % 2 == 0 {
                9 * col + (height - 1 - row)
            } else {
                9 * col + row
            };
            map[usize::from(row * width + col)] = Some(led);
        }
    }
    let zone = ZoneInfo::new("Capsule", 108, ZoneLayout::Matrix { width, height, map });
    out.push(zone, 0..108);
}

/// A row of LEDs (a light bar, media keys), in the order given.
fn strip(out: &mut Lamps, name: &str, leds: &[(u16, &str)]) {
    strip_owned(
        out,
        name,
        leds.iter().map(|&(a, n)| (a, n.to_string())).collect(),
    );
}

fn strip_owned(out: &mut Lamps, name: &str, leds: Vec<(u16, String)>) {
    let mut zone = ZoneInfo::new(name, leds.len(), ZoneLayout::Linear);
    zone.led_names = leds.iter().map(|(_, n)| n.clone()).collect();
    out.push(zone, leds.into_iter().map(|(a, _)| a));
}

/// A keyboard's keys as one matrix: each key in its cell, the empty rows and
/// columns left out, the LEDs in reading order.
fn keys<'a>(out: &mut Lamps, board: Board, keys: impl Iterator<Item = (u16, &'a str)>) {
    let mut placed: Vec<(u8, u8, u16, &str)> = keys
        .map(|(address, name)| {
            let (row, col) = cell(board, name).unwrap_or((6, 0));
            (row, col, address, name)
        })
        .collect();
    placed.sort_by_key(|&(row, col, address, _)| (row, col, address));
    let mut rows: Vec<u8> = placed.iter().map(|k| k.0).collect();
    let mut cols: Vec<u8> = placed.iter().map(|k| k.1).collect();
    rows.sort_unstable();
    rows.dedup();
    cols.sort_unstable();
    cols.dedup();
    let width = cols.len().max(1);
    let height = rows.len().max(1);
    let mut map = vec![None; width * height];
    for (i, &(row, col, _, _)) in placed.iter().enumerate() {
        let r = rows.iter().position(|&x| x == row).unwrap_or(0);
        let c = cols.iter().position(|&x| x == col).unwrap_or(0);
        map[r * width + c] = Some(i as u16);
    }
    let mut zone = ZoneInfo::new(
        "Keys",
        placed.len(),
        ZoneLayout::Matrix {
            width: width as u16,
            height: height as u16,
            map,
        },
    );
    zone.led_names = placed.iter().map(|k| k.3.to_string()).collect();
    out.push(zone, placed.iter().map(|k| k.2));
}

/// The cell of a key on Candela's 6 × 22 keyboard grid: where the Chroma layer
/// has it, moved where a compact board has it elsewhere (sections 9.5, 9.8 and
/// 9.9 say what sits next to what).
pub(super) fn cell(board: Board, name: &str) -> Option<(u8, u8)> {
    use Board::{
        Origins2_65 as O2, Origins2_1800 as O1800, Origins2Pro65 as P65, Origins60 as O60,
        Origins65 as O65, Rise, Rise75 as R75,
    };
    let moved = match (board, name) {
        // The space row in each table's slot order, the Japanese keys included.
        (P65, HENKAN) => (5, 8),
        (P65, KANA) => (5, 9),
        (P65, SPACE_RIGHT) => (5, 10),
        (O2 | O1800 | R75 | Rise, SPACE_RIGHT) => (5, 8),
        (_, HENKAN) => (5, 9),
        (_, KANA) => (5, 10),
        (P65 | O1800, MUHENKAN) => (5, 6),
        (_, MUHENKAN) => (5, 4),
        // Above the number pad.
        (O1800, "Del") => (0, 18),
        (O1800, "Print") => (0, 19),
        (O1800, "PgUp") => (0, 20),
        (O1800, "PgDn") => (0, 21),
        (_, SPACE_LEFT) => (5, 5),
        (_, SPACE_RIGHT) => (5, 9),
        (_, ABNT_SLASH) => (4, 13),
        // No function row: Esc starts the number row.
        (O60 | O65 | O2 | P65, "Esc") => (1, 1),
        // The 60's right end of the space row: Menu, right Ctrl, then Fn.
        (O60, "Menu") => (5, 12),
        (O60, "Right Ctrl") => (5, 13),
        (O60, "Fn") => (5, 14),
        // A column of keys right of the main block.
        (O65 | R75, "Home") => (1, 15),
        (O65, "Del") => (2, 15),
        (O65, "PgUp") => (3, 15),
        (O2 | P65, "Del") => (1, 15),
        (O2 | P65, "Home") => (2, 15),
        (O2 | P65, "PgUp") => (3, 15),
        (R75, "PgUp") => (2, 15),
        (R75, "PgDn") => (3, 15),
        (R75, "F13") => (0, 15),
        (Rise, "Previous track") => (0, 18),
        (Rise, "Play/Pause") => (0, 19),
        (Rise, "Next track") => (0, 20),
        // A short right Shift, the up arrow right of it.
        (O65 | O2 | P65 | R75, "Right Shift") => (4, 13),
        (O65 | O2 | P65 | R75, "Up") => (4, 14),
        (O65 | O2 | P65, "PgDn") => (4, 15),
        (O65 | O2 | P65 | R75, "Left") => (5, 13),
        (O65 | O2 | P65 | R75, "Down") => (5, 14),
        (O65 | O2 | P65 | R75, "Right") => (5, 15),
        _ => return razer_key(name),
    };
    Some(moved)
}

/// Where Surge ring slot `k` (1 to 31) sits, buttons at the top (section 9.10):
/// 1–4 along the front edge to the front-left corner, 5–14 down the left side,
/// 15–17 across the back, 18–27 up the right side, 28–31 along the front edge
/// from the front-right corner back to the middle.
fn surge_point(k: u16) -> [f32; 2] {
    let k = f32::from(k);
    match k as u16 {
        1..=4 => [0.42 - (k - 1.0) * 0.14, 0.0],
        5..=14 => [0.0, 0.1 + (k - 5.0) * 0.8 / 9.0],
        15..=17 => [0.25 + (k - 15.0) * 0.25, 1.0],
        18..=27 => [1.0, 0.9 - (k - 18.0) * 0.8 / 9.0],
        _ => [1.0 - (k - 28.0) * 0.14, 0.0],
    }
}

/// Where Fury Ultra slot `k` sits (section 9.11): 0 near the top-right corner,
/// 1 that corner, 2–4 down the right edge, 5 the bottom-right corner, 6–8 along
/// the bottom from right to left, 9 the bottom-left corner, 10–12 up the left
/// edge, 13 the top-left corner, 14–19 along the top from left to right.
fn fury_point(k: u16) -> [f32; 2] {
    let k = f32::from(k);
    match k as u16 {
        0 => [0.875, 0.0],
        1 => [1.0, 0.0],
        2..=4 => [1.0, (k - 1.0) * 0.25],
        5 => [1.0, 1.0],
        6..=8 => [1.0 - (k - 5.0) * 0.25, 1.0],
        9 => [0.0, 1.0],
        10..=12 => [0.0, 1.0 - (k - 9.0) * 0.25],
        13 => [0.0, 0.0],
        _ => [(k - 13.0) * 0.125, 0.0],
    }
}

/// Section 9.3: the Alloy Origins' slots, column by column ("none" left out).
/// Slot 65 is Fn; 76 and 77 are OR's ABNT2 key and Menu (open question 5).
const ORIGINS: &[(u16, &str)] = &[
    (0, "Esc"),
    (1, "`"),
    (2, "Tab"),
    (3, "Caps Lock"),
    (4, "Left Shift"),
    (5, "Left Ctrl"),
    (6, ISO_LEFT),
    (7, "1"),
    (8, "Q"),
    (9, "A"),
    (10, "Z"),
    (11, "Left Win"),
    (12, "F1"),
    (13, "2"),
    (14, "W"),
    (15, "S"),
    (16, "X"),
    (17, "Left Alt"),
    (18, "F2"),
    (19, "3"),
    (20, "E"),
    (21, "D"),
    (22, "C"),
    (24, "F3"),
    (25, "4"),
    (26, "R"),
    (27, "F"),
    (28, "V"),
    (30, "F4"),
    (31, "5"),
    (32, "T"),
    (33, "G"),
    (34, "B"),
    (35, "Space"),
    (36, "F5"),
    (37, "6"),
    (38, "Y"),
    (39, "H"),
    (40, "N"),
    (42, "F6"),
    (43, "7"),
    (44, "U"),
    (45, "J"),
    (46, "M"),
    (48, "F7"),
    (49, "8"),
    (50, "I"),
    (51, "K"),
    (52, ","),
    (53, "Right Alt"),
    (54, "F8"),
    (55, "9"),
    (56, "O"),
    (57, "L"),
    (58, "."),
    (60, "F9"),
    (61, "0"),
    (62, "P"),
    (63, ";"),
    (64, "/"),
    (65, "Fn"),
    (66, "F10"),
    (67, "-"),
    (68, "["),
    (69, "'"),
    (72, "F11"),
    (73, "="),
    (74, "]"),
    (75, ISO_HASH),
    (76, ABNT_SLASH),
    (77, "Menu"),
    (78, "F12"),
    (79, "Backspace"),
    (80, "\\"),
    (81, "Enter"),
    (82, "Right Shift"),
    (83, "Right Ctrl"),
    (84, "Print"),
    (85, "Ins"),
    (86, "Del"),
    (89, "Left"),
    (90, "Scroll Lock"),
    (91, "Home"),
    (92, "End"),
    (94, "Up"),
    (95, "Down"),
    (96, "Pause"),
    (97, "PgUp"),
    (98, "PgDn"),
    (101, "Right"),
    (103, "NumLock"),
    (104, "KP 7"),
    (105, "KP 4"),
    (106, "KP 1"),
    (107, "KP 0"),
    (109, "KP /"),
    (110, "KP 8"),
    (111, "KP 5"),
    (112, "KP 2"),
    (115, "KP *"),
    (116, "KP 9"),
    (117, "KP 6"),
    (118, "KP 3"),
    (119, "KP ."),
    (121, "KP -"),
    (122, "KP +"),
    (125, "KP Enter"),
];

/// Section 9.4: the Elite 2's media keys, in the order the section lists them.
const ELITE_2_MEDIA: [(u16, &str); 4] = [
    (114, "Mute"),
    (120, "Previous track"),
    (123, "Play/Pause"),
    (124, "Next track"),
];

/// Section 9.5: the slots the Origins 60 and 65 share, row by row.
const ORIGINS_60_65: &[(u16, &str)] = &[
    (1, "Esc"),
    (2, "1"),
    (3, "2"),
    (4, "3"),
    (5, "4"),
    (6, "5"),
    (7, "6"),
    (8, "7"),
    (9, "8"),
    (10, "9"),
    (11, "0"),
    (12, "-"),
    (13, "="),
    (15, "Backspace"),
    (16, "Tab"),
    (17, "Q"),
    (18, "W"),
    (19, "E"),
    (20, "R"),
    (21, "T"),
    (22, "Y"),
    (23, "U"),
    (24, "I"),
    (25, "O"),
    (26, "P"),
    (27, "["),
    (28, "]"),
    (29, "\\"),
    (30, "Caps Lock"),
    (31, "A"),
    (32, "S"),
    (33, "D"),
    (34, "F"),
    (35, "G"),
    (36, "H"),
    (37, "J"),
    (38, "K"),
    (39, "L"),
    (40, ";"),
    (41, "'"),
    (42, ISO_HASH),
    (43, "Enter"),
    (44, "Left Shift"),
    (45, ISO_LEFT),
    (46, "Z"),
    (47, "X"),
    (48, "C"),
    (49, "V"),
    (50, "B"),
    (51, "N"),
    (52, "M"),
    (53, ","),
    (54, "."),
    (55, "/"),
    (57, "Right Shift"),
    (58, "Left Ctrl"),
    (59, "Left Win"),
    (60, "Left Alt"),
    (61, SPACE_LEFT),
    (62, "Space"),
    (63, SPACE_RIGHT),
    (64, "Right Alt"),
];

/// The Origins 60's last slots.
const ORIGINS_60_END: &[(u16, &str)] = &[(65, "Menu"), (66, "Right Ctrl"), (70, "Fn")];

/// The Origins 65's last slots.
const ORIGINS_65_END: &[(u16, &str)] = &[
    (68, "Fn"),
    (69, "Home"),
    (70, "Del"),
    (71, "PgUp"),
    (72, "PgDn"),
    (73, "Up"),
    (74, "Left"),
    (75, "Down"),
    (76, "Right"),
];

/// Section 9.6: the Origins Core's LED indexes (44, 46, 47 and 93 are unused;
/// 83, the ABNT2 key, is lit only on boards that say they are ABNT2).
const ORIGINS_CORE: &[(u16, &str)] = &[
    (0, "Esc"),
    (1, "F1"),
    (2, "F2"),
    (3, "F3"),
    (4, "F4"),
    (5, "F5"),
    (6, "F6"),
    (7, "F7"),
    (48, "F8"),
    (49, "F9"),
    (50, "F10"),
    (51, "F11"),
    (52, "F12"),
    (53, "Print"),
    (54, "Scroll Lock"),
    (55, "Pause"),
    (8, "`"),
    (9, "1"),
    (10, "2"),
    (11, "3"),
    (12, "4"),
    (13, "5"),
    (14, "6"),
    (15, "7"),
    (16, "8"),
    (56, "9"),
    (57, "0"),
    (58, "-"),
    (59, "="),
    (60, "Backspace"),
    (61, "Ins"),
    (62, "Home"),
    (63, "PgUp"),
    (17, "Tab"),
    (18, "Q"),
    (19, "W"),
    (20, "E"),
    (21, "R"),
    (22, "T"),
    (23, "Y"),
    (24, "U"),
    (64, "I"),
    (65, "O"),
    (66, "P"),
    (67, "["),
    (68, "]"),
    (69, "\\"),
    (70, "Del"),
    (71, "End"),
    (72, "PgDn"),
    (25, "Caps Lock"),
    (26, "A"),
    (27, "S"),
    (28, "D"),
    (29, "F"),
    (30, "G"),
    (31, "H"),
    (32, "J"),
    (73, "K"),
    (74, "L"),
    (75, ";"),
    (76, "'"),
    (77, ISO_HASH),
    (78, "Enter"),
    (33, "Left Shift"),
    (34, ISO_LEFT),
    (35, "Z"),
    (36, "X"),
    (37, "C"),
    (38, "V"),
    (39, "B"),
    (40, "N"),
    (79, "M"),
    (80, ","),
    (81, "."),
    (82, "/"),
    (83, ABNT_SLASH),
    (84, "Right Shift"),
    (85, "Up"),
    (41, "Left Ctrl"),
    (42, "Left Win"),
    (43, "Left Alt"),
    (45, "Space"),
    (86, "Right Alt"),
    (87, "Fn"),
    (88, "Menu"),
    (89, "Right Ctrl"),
    (90, "Left"),
    (91, "Down"),
    (92, "Right"),
];

/// Sections 9.8 and 16.3 c: the Origins 2 65's slots (58 is Yen, 75 Ro: see
/// [`Lamps::follow`]).
const ORIGINS_2_65: &[(u16, &str)] = &[
    (0, "Esc"),
    (1, "1"),
    (2, "2"),
    (3, "3"),
    (4, "4"),
    (5, "5"),
    (6, "6"),
    (7, "7"),
    (8, "8"),
    (9, "9"),
    (10, "0"),
    (11, "-"),
    (12, "="),
    (13, "Backspace"),
    (14, "Del"),
    (15, "Tab"),
    (16, "Q"),
    (17, "W"),
    (18, "E"),
    (19, "R"),
    (20, "T"),
    (21, "Y"),
    (22, "U"),
    (23, "I"),
    (24, "O"),
    (25, "P"),
    (26, "["),
    (27, "]"),
    (28, "\\"),
    (29, "Home"),
    (30, "Caps Lock"),
    (31, "A"),
    (32, "S"),
    (33, "D"),
    (34, "F"),
    (35, "G"),
    (36, "H"),
    (37, "J"),
    (38, "K"),
    (39, "L"),
    (40, ";"),
    (41, "'"),
    (42, ISO_HASH),
    (43, "Enter"),
    (44, "PgUp"),
    (45, "Left Shift"),
    (61, ISO_LEFT),
    (46, "Z"),
    (47, "X"),
    (48, "C"),
    (49, "V"),
    (50, "B"),
    (51, "N"),
    (52, "M"),
    (53, ","),
    (54, "."),
    (55, "/"),
    (56, "Right Shift"),
    (57, "Up"),
    (59, "PgDn"),
    (60, "Left Ctrl"),
    (62, "Left Win"),
    (63, "Left Alt"),
    (64, MUHENKAN),
    (65, SPACE_LEFT),
    (66, "Space"),
    (67, SPACE_RIGHT),
    (68, HENKAN),
    (74, KANA),
    (69, "Right Alt"),
    (70, "Fn"),
    (71, "Left"),
    (72, "Down"),
    (73, "Right"),
];

/// Section 16.3 b: the Origins 2 Pro 65's slots (13 Yen, 58 Ro).
const ORIGINS_2_PRO_65: &[(u16, &str)] = &[
    (0, "Esc"),
    (1, "1"),
    (2, "2"),
    (3, "3"),
    (4, "4"),
    (5, "5"),
    (6, "6"),
    (7, "7"),
    (8, "8"),
    (9, "9"),
    (10, "0"),
    (11, "-"),
    (12, "="),
    (14, "Backspace"),
    (15, "Del"),
    (16, "Tab"),
    (17, "Q"),
    (18, "W"),
    (19, "E"),
    (20, "R"),
    (21, "T"),
    (22, "Y"),
    (23, "U"),
    (24, "I"),
    (25, "O"),
    (26, "P"),
    (27, "["),
    (28, "]"),
    (29, "\\"),
    (30, "Home"),
    (31, "Caps Lock"),
    (32, "A"),
    (33, "S"),
    (34, "D"),
    (35, "F"),
    (36, "G"),
    (37, "H"),
    (38, "J"),
    (39, "K"),
    (40, "L"),
    (41, ";"),
    (42, "'"),
    (43, ISO_HASH),
    (44, "Enter"),
    (45, "PgUp"),
    (46, "Left Shift"),
    (47, ISO_LEFT),
    (48, "Z"),
    (49, "X"),
    (50, "C"),
    (51, "V"),
    (52, "B"),
    (53, "N"),
    (54, "M"),
    (55, ","),
    (56, "."),
    (57, "/"),
    (59, "Right Shift"),
    (60, "Up"),
    (61, "PgDn"),
    (62, "Left Ctrl"),
    (63, "Left Win"),
    (64, "Left Alt"),
    (65, SPACE_LEFT),
    (66, MUHENKAN),
    (67, "Space"),
    (68, HENKAN),
    (69, KANA),
    (70, SPACE_RIGHT),
    (71, "Right Alt"),
    (72, "Fn"),
    (73, "Left"),
    (74, "Down"),
    (75, "Right"),
];

/// Section 16.3 a: the Origins 2 1800's slots (12 Yen, 83 Ro).
const ORIGINS_2_1800: &[(u16, &str)] = &[
    (0, "Esc"),
    (1, "F1"),
    (2, "F2"),
    (3, "F3"),
    (4, "F4"),
    (5, "F5"),
    (6, "F6"),
    (7, "F7"),
    (8, "F8"),
    (9, "F9"),
    (10, "F10"),
    (11, "F11"),
    (13, "F12"),
    (14, "Del"),
    (15, "Print"),
    (16, "PgUp"),
    (17, "PgDn"),
    (18, "`"),
    (19, "1"),
    (20, "2"),
    (21, "3"),
    (22, "4"),
    (23, "5"),
    (24, "6"),
    (25, "7"),
    (26, "8"),
    (27, "9"),
    (28, "0"),
    (29, "-"),
    (30, "="),
    (31, "Backspace"),
    (32, "NumLock"),
    (33, "KP /"),
    (34, "KP *"),
    (35, "KP -"),
    (36, "Tab"),
    (37, "Q"),
    (38, "W"),
    (39, "E"),
    (40, "R"),
    (41, "T"),
    (42, "Y"),
    (43, "U"),
    (44, "I"),
    (45, "O"),
    (46, "P"),
    (47, "["),
    (48, "]"),
    (49, "\\"),
    (50, "KP 7"),
    (51, "KP 8"),
    (52, "KP 9"),
    (53, "Caps Lock"),
    (54, "A"),
    (55, "S"),
    (56, "D"),
    (57, "F"),
    (58, "G"),
    (59, "H"),
    (60, "J"),
    (61, "K"),
    (62, "L"),
    (63, ";"),
    (64, "'"),
    (65, ISO_HASH),
    (66, "Enter"),
    (67, "KP 4"),
    (68, "KP 5"),
    (69, "KP 6"),
    (70, "KP +"),
    (71, "Left Shift"),
    (72, ISO_LEFT),
    (73, "Z"),
    (74, "X"),
    (75, "C"),
    (76, "V"),
    (77, "B"),
    (78, "N"),
    (79, "M"),
    (80, ","),
    (81, "."),
    (82, "/"),
    (84, "Right Shift"),
    (85, "Up"),
    (86, "KP 1"),
    (87, "KP 2"),
    (88, "KP 3"),
    (89, "Left Ctrl"),
    (90, "Left Win"),
    (91, "Left Alt"),
    (92, SPACE_LEFT),
    (93, MUHENKAN),
    (94, "Space"),
    (95, SPACE_RIGHT),
    (96, HENKAN),
    (97, KANA),
    (98, "Right Alt"),
    (99, "Fn"),
    (100, "Left"),
    (101, "Down"),
    (102, "Right"),
    (103, "KP 0"),
    (104, "KP ."),
    (105, "KP Enter"),
];

/// Section 16.3 d: the full-size Alloy Rise's keys (32 Yen, 91 Ro, 130 to 132
/// Muhenkan, Henkan and Kana again; its side bars are zones of their own).
const ALLOY_RISE: &[(u16, &str)] = &[
    (0, "Esc"),
    (1, "F1"),
    (2, "F2"),
    (3, "F3"),
    (4, "F4"),
    (5, "F5"),
    (6, "F6"),
    (7, "F7"),
    (8, "F8"),
    (9, "F9"),
    (10, "F10"),
    (11, "F11"),
    (12, "F12"),
    (13, "Print"),
    (14, "Scroll Lock"),
    (15, "Pause"),
    (16, "Previous track"),
    (17, "Play/Pause"),
    (18, "Next track"),
    (19, "`"),
    (20, "1"),
    (21, "2"),
    (22, "3"),
    (23, "4"),
    (24, "5"),
    (25, "6"),
    (26, "7"),
    (27, "8"),
    (28, "9"),
    (29, "0"),
    (30, "-"),
    (31, "="),
    (33, "Backspace"),
    (34, "Ins"),
    (35, "Home"),
    (36, "PgUp"),
    (37, "NumLock"),
    (38, "KP /"),
    (39, "KP *"),
    (40, "KP -"),
    (41, "Tab"),
    (42, "Q"),
    (43, "W"),
    (44, "E"),
    (45, "R"),
    (46, "T"),
    (47, "Y"),
    (48, "U"),
    (49, "I"),
    (50, "O"),
    (51, "P"),
    (52, "["),
    (53, "]"),
    (54, "\\"),
    (55, "Del"),
    (56, "End"),
    (57, "PgDn"),
    (58, "KP 7"),
    (59, "KP 8"),
    (60, "KP 9"),
    (61, "KP +"),
    (62, "Caps Lock"),
    (63, "A"),
    (64, "S"),
    (65, "D"),
    (66, "F"),
    (67, "G"),
    (68, "H"),
    (69, "J"),
    (70, "K"),
    (71, "L"),
    (72, ";"),
    (73, "'"),
    (74, ISO_HASH),
    (75, "Enter"),
    (76, "KP 4"),
    (77, "KP 5"),
    (78, "KP 6"),
    (79, "Left Shift"),
    (80, ISO_LEFT),
    (81, "Z"),
    (82, "X"),
    (83, "C"),
    (84, "V"),
    (85, "B"),
    (86, "N"),
    (87, "M"),
    (88, ","),
    (89, "."),
    (90, "/"),
    (92, "Right Shift"),
    (93, "Up"),
    (94, "KP 1"),
    (95, "KP 2"),
    (96, "KP 3"),
    (97, "KP Enter"),
    (98, "Left Ctrl"),
    (99, "Left Win"),
    (100, "Left Alt"),
    (101, MUHENKAN),
    (102, SPACE_LEFT),
    (103, "Space"),
    (104, SPACE_RIGHT),
    (105, HENKAN),
    (106, KANA),
    (107, "Right Alt"),
    (108, "Fn"),
    (109, "Menu"),
    (110, "Right Ctrl"),
    (111, "Left"),
    (112, "Down"),
    (113, "Right"),
    (114, "KP 0"),
    (115, "KP ."),
];

/// Sections 9.9 and 16.3 e: the Rise 75's keys (27 Yen, 72 Ro; its side bars are
/// zones of their own).
const RISE_75: &[(u16, &str)] = &[
    (0, "Esc"),
    (1, "F1"),
    (2, "F2"),
    (3, "F3"),
    (4, "F4"),
    (5, "F5"),
    (6, "F6"),
    (7, "F7"),
    (8, "F8"),
    (9, "F9"),
    (10, "F10"),
    (11, "F11"),
    (12, "F12"),
    (13, "F13"),
    (14, "`"),
    (15, "1"),
    (16, "2"),
    (17, "3"),
    (18, "4"),
    (19, "5"),
    (20, "6"),
    (21, "7"),
    (22, "8"),
    (23, "9"),
    (24, "0"),
    (25, "-"),
    (26, "="),
    (28, "Backspace"),
    (29, "Home"),
    (30, "Tab"),
    (31, "Q"),
    (32, "W"),
    (33, "E"),
    (34, "R"),
    (35, "T"),
    (36, "Y"),
    (37, "U"),
    (38, "I"),
    (39, "O"),
    (40, "P"),
    (41, "["),
    (42, "]"),
    (43, "\\"),
    (44, "PgUp"),
    (45, "Caps Lock"),
    (46, "A"),
    (47, "S"),
    (48, "D"),
    (49, "F"),
    (50, "G"),
    (51, "H"),
    (52, "J"),
    (53, "K"),
    (54, "L"),
    (55, ";"),
    (56, "'"),
    (57, ISO_HASH),
    (58, "Enter"),
    (59, "PgDn"),
    (60, "Left Shift"),
    (61, ISO_LEFT),
    (62, "Z"),
    (63, "X"),
    (64, "C"),
    (65, "V"),
    (66, "B"),
    (67, "N"),
    (68, "M"),
    (69, ","),
    (70, "."),
    (71, "/"),
    (73, "Right Shift"),
    (74, "Up"),
    (75, "Left Ctrl"),
    (76, "Left Win"),
    (77, "Left Alt"),
    (78, MUHENKAN),
    (79, SPACE_LEFT),
    (80, "Space"),
    (81, SPACE_RIGHT),
    (82, HENKAN),
    (83, KANA),
    (84, "Right Alt"),
    (85, "Fn"),
    (86, "Left"),
    (87, "Down"),
    (88, "Right"),
];

/// Section 9.7: each key's byte offset in the Elite RGB's and FPS RGB's planes.
/// 0x8D is the key right of right Alt (OR: right Windows, SR: Fn).
pub(super) const PLANE_KEYS: &[(u16, &str)] = &[
    (0x08, "Esc"),
    (0x09, "`"),
    (0x0A, "Tab"),
    (0x0B, "Caps Lock"),
    (0x0C, "Left Shift"),
    (0x0D, "Left Ctrl"),
    (0x0E, "F12"),
    (0x0F, "="),
    (0x10, "F9"),
    (0x11, "9"),
    (0x12, "O"),
    (0x13, "L"),
    (0x14, ","),
    (0x15, "Menu"),
    (0x16, ISO_HASH),
    (0x17, "Left"),
    (0x18, "F1"),
    (0x19, "1"),
    (0x1A, "Q"),
    (0x1B, "A"),
    (0x1C, ISO_LEFT),
    (0x1D, "Left Win"),
    (0x1E, "Print"),
    (0x20, "F10"),
    (0x21, "0"),
    (0x22, "P"),
    (0x23, ";"),
    (0x24, "."),
    (0x26, "Enter"),
    (0x27, "Down"),
    (0x28, "F2"),
    (0x29, "2"),
    (0x2A, "W"),
    (0x2B, "S"),
    (0x2C, "Z"),
    (0x2D, "Left Alt"),
    (0x2E, "Scroll Lock"),
    (0x2F, "Backspace"),
    (0x30, "F11"),
    (0x31, "-"),
    (0x32, "["),
    (0x33, "'"),
    (0x34, "/"),
    (0x37, "Right"),
    (0x38, "F3"),
    (0x39, "3"),
    (0x3A, "E"),
    (0x3B, "D"),
    (0x3C, "X"),
    (0x3E, "Pause"),
    (0x3F, "Del"),
    (0x41, "KP 7"),
    (0x44, "NumLock"),
    (0x45, "KP 6"),
    (0x48, "F4"),
    (0x49, "4"),
    (0x4A, "R"),
    (0x4B, "F"),
    (0x4C, "C"),
    (0x4D, "Space"),
    (0x4E, "Ins"),
    (0x4F, "End"),
    (0x51, "KP 8"),
    (0x54, "KP /"),
    (0x55, "KP 1"),
    (0x58, "F5"),
    (0x59, "5"),
    (0x5A, "T"),
    (0x5B, "G"),
    (0x5C, "V"),
    (0x5E, "Home"),
    (0x5F, "PgDn"),
    (0x61, "KP 9"),
    (0x64, "KP *"),
    (0x65, "KP 2"),
    (0x68, "F6"),
    (0x69, "6"),
    (0x6A, "Y"),
    (0x6B, "H"),
    (0x6C, "B"),
    (0x6E, "PgUp"),
    (0x6F, "Right Shift"),
    (0x74, "KP -"),
    (0x75, "KP 3"),
    (0x78, "F7"),
    (0x79, "7"),
    (0x7A, "U"),
    (0x7B, "J"),
    (0x7C, "N"),
    (0x7D, "Right Alt"),
    (0x7E, "]"),
    (0x7F, "Right Ctrl"),
    (0x81, "KP 4"),
    (0x84, "KP +"),
    (0x85, "KP 0"),
    (0x88, "F8"),
    (0x89, "8"),
    (0x8A, "I"),
    (0x8B, "K"),
    (0x8C, "M"),
    (0x8D, "Fn"),
    (0x8E, "\\"),
    (0x8F, "Up"),
    (0x91, "KP 5"),
    (0x94, "KP Enter"),
    (0x95, "KP ."),
];

/// Section 9.7: the red, green and blue offsets of the Elite RGB's light bar
/// (LEDs 1 to 18, left to right) and media keys in its extra block. Entry n is
/// address [`EXTRA`] + n.
pub(super) const EXTRA_BLOCK: [[u8; 3]; 22] = [
    [0x08, 0x29, 0x39],
    [0x48, 0x28, 0x38],
    [0x88, 0x78, 0x68],
    [0x09, 0x19, 0x3A],
    [0x89, 0x79, 0x69],
    [0x0A, 0x1A, 0x2A],
    [0x8A, 0x7A, 0x6A],
    [0x0B, 0x1B, 0x2B],
    [0x8B, 0x7B, 0x6B],
    [0x0C, 0x1C, 0x2C],
    [0x8C, 0x7C, 0x6C],
    [0x0D, 0x1D, 0x2D],
    [0x8D, 0x7D, 0x6D],
    [0x0E, 0x1E, 0x2E],
    [0x8F, 0x6E, 0x5E],
    [0x8E, 0x7E, 0x5D],
    [0x0F, 0x1F, 0x2F],
    [0x4F, 0x6F, 0x5F],
    // Previous track, play/pause, next track, mute.
    [0x92, 0x82, 0x72],
    [0x13, 0x23, 0x33],
    [0x93, 0x83, 0x73],
    [0x12, 0x22, 0x32],
];

/// The Elite RGB's media keys in the extra block.
const ELITE_RGB_MEDIA: [(u16, &str); 4] = [
    (EXTRA + 18, "Previous track"),
    (EXTRA + 19, "Play/Pause"),
    (EXTRA + 20, "Next track"),
    (EXTRA + 21, "Mute"),
];

/// The Origins Core's indexes in use (section 9.6).
pub(super) fn core_indexes() -> impl Iterator<Item = u16> {
    ORIGINS_CORE.iter().map(|&(index, _)| index)
}

/// The addresses of section 9.3's table, for the tests.
#[cfg(test)]
pub(super) fn origins_slots() -> impl Iterator<Item = (u16, &'static str)> {
    ORIGINS.iter().copied()
}
