//! Key maps of the keyboards (section 9) and where each key or light sits.
//!
//! Keys are drawn on Candela's keyboard geometry (the full-size board of
//! [`keychron`], ANSI or ISO), by name. The places of keys and lights outside that
//! board (G and M keys, media keys, logos, light bars, the control wheel) are this
//! driver's own choice, not a measurement: the description gives indices, not
//! places. Keys without a place (the JIS keys, Fn) go along the bottom edge.

use candela_core::products::keychron::{self, Layout};

/// A keyboard's physical layout: byte 23 of the identification (4.2) or
/// property 41 (4.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Region {
    Ansi,
    Iso,
    Abnt,
    Jis,
    Korean,
}

impl Region {
    /// From byte 23 of the older identification reply.
    pub fn older(byte: u8) -> Option<Self> {
        match byte {
            0 => Some(Region::Ansi),
            1 => Some(Region::Iso),
            2 => Some(Region::Abnt),
            3 => Some(Region::Jis),
            4 => Some(Region::Korean),
            _ => None,
        }
    }

    /// From property 41 of a newer keyboard.
    pub fn newer(value: u32) -> Option<Self> {
        match value {
            1 => Some(Region::Ansi),
            2 => Some(Region::Iso),
            3 => Some(Region::Abnt),
            4 => Some(Region::Jis),
            // 2.12.
            5 => Some(Region::Korean),
            _ => None,
        }
    }

    /// Enter is the tall ISO one, with a key left of it.
    fn iso_enter(self) -> bool {
        matches!(self, Region::Iso | Region::Abnt | Region::Jis)
    }

    fn geometry(self) -> Layout {
        if self.iso_enter() {
            Layout::Iso
        } else {
            Layout::Ansi
        }
    }
}

/// G and M keys of an older board (9.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum GKeys {
    None,
    /// The K95 RGB: G1 to G18, MR, M1 to M3.
    K95,
    /// The K95 RGB Platinum: G1 to G6.
    Platinum,
}

/// What an older board has besides the keys every board has (9.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Board {
    pub keypad: bool,
    /// Mute, Stop, Previous, Play and Next. Without them (the K65 and K63 boards)
    /// Stop and Previous are volume up and down.
    pub media: bool,
    pub g_keys: GKeys,
    /// Two logo LEDs, 2F and 3B (the K70 MK.2 boards).
    pub logos: bool,
    /// The profile key, 7D.
    pub profile: bool,
    /// The K95 Platinum's 19-LED light bar.
    pub bar: bool,
    /// The Strafe RGB: Fn at Right Win's index, the logo at the profile key's.
    pub strafe: bool,
}

/// A newer board's shape, for the keys it can't have. Section 2.5 doesn't say
/// which keys each board has (question 14); the shape follows the sizes and the Fn
/// layers of corsair-keyboard-keys.md 2.4 and 2.7: a key that sits on the Fn layer
/// has no place, and so no light, of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Shape {
    Full,
    /// Tenkeyless: no keypad.
    Tkl,
    /// 75 %: tenkeyless without Print Screen, Scroll Lock, Pause, Insert and End.
    Compact,
    /// 65 %: no keypad, no F keys, and of the keys between only Delete, Page Up, Page
    /// Down and the arrows.
    Arrows,
    /// 60 %: no keypad, no F keys, no Print Screen to Page Down and no arrow keys.
    Mini,
}

/// The key sets the description gives board by board (2.12): the VANGUARD 96
/// boards, the MAKR 75 boards, the GALLEON 100 SD and the CLIPPER PRO MINI 60.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Map {
    V96,
    M75,
    G100,
    C60,
}

/// One key or light: its index in the device's frame, its name and where it sits
/// (0..=1 in the board's box).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Key {
    pub index: u16,
    pub name: String,
    pub place: [f32; 2],
}

// ---- Section 9.1: the older boards ----

/// The keys every older board has, by LED index (12 × column + slot).
const OLDER_COMMON: &[(u8, &str)] = &[
    (0x00, "Esc"),
    (0x0C, "F1"),
    (0x18, "F2"),
    (0x24, "F3"),
    (0x30, "F4"),
    (0x3C, "F5"),
    (0x48, "F6"),
    (0x54, "F7"),
    (0x60, "F8"),
    (0x6C, "F9"),
    (0x78, "F10"),
    (0x84, "F11"),
    (0x06, "F12"),
    (0x12, "Print Screen"),
    (0x1E, "Scroll Lock"),
    (0x2A, "Pause"),
    (0x01, "`"),
    (0x0D, "1"),
    (0x19, "2"),
    (0x25, "3"),
    (0x31, "4"),
    (0x3D, "5"),
    (0x49, "6"),
    (0x55, "7"),
    (0x61, "8"),
    (0x6D, "9"),
    (0x79, "0"),
    (0x85, "-"),
    (0x07, "="),
    (0x1F, "Backspace"),
    (0x36, "Ins"),
    (0x42, "Home"),
    (0x4E, "PgUp"),
    (0x02, "Tab"),
    (0x0E, "Q"),
    (0x1A, "W"),
    (0x26, "E"),
    (0x32, "R"),
    (0x3E, "T"),
    (0x4A, "Y"),
    (0x56, "U"),
    (0x62, "I"),
    (0x6E, "O"),
    (0x7A, "P"),
    (0x86, "["),
    (0x5A, "]"),
    (0x2B, "Del"),
    (0x37, "End"),
    (0x43, "PgDn"),
    (0x03, "Caps Lock"),
    (0x0F, "A"),
    (0x1B, "S"),
    (0x27, "D"),
    (0x33, "F"),
    (0x3F, "G"),
    (0x4B, "H"),
    (0x57, "J"),
    (0x63, "K"),
    (0x6F, "L"),
    (0x7B, ";"),
    (0x87, "'"),
    (0x7E, "Enter"),
    (0x04, "Left Shift"),
    (0x1C, "Z"),
    (0x28, "X"),
    (0x34, "C"),
    (0x40, "V"),
    (0x4C, "B"),
    (0x58, "N"),
    (0x64, "M"),
    (0x70, ","),
    (0x7C, "."),
    (0x88, "/"),
    (0x4F, "Right Shift"),
    (0x67, "Up"),
    (0x05, "Left Ctrl"),
    (0x11, "Left Win"),
    (0x1D, "Left Alt"),
    (0x35, "Space"),
    (0x59, "Right Alt"),
    (0x71, "Menu"),
    (0x5B, "Right Ctrl"),
    (0x73, "Left"),
    (0x7F, "Down"),
    (0x8B, "Right"),
    (0x08, "Win lock"),
    (0x89, "Brightness"),
];

const OLDER_KEYPAD: &[(u8, &str)] = &[
    (0x50, "NumLock"),
    (0x5C, "KP /"),
    (0x68, "KP *"),
    (0x74, "KP -"),
    (0x09, "KP 7"),
    (0x15, "KP 8"),
    (0x21, "KP 9"),
    (0x80, "KP +"),
    (0x39, "KP 4"),
    (0x45, "KP 5"),
    (0x51, "KP 6"),
    (0x5D, "KP 1"),
    (0x69, "KP 2"),
    (0x75, "KP 3"),
    (0x8C, "KP Enter"),
    (0x81, "KP 0"),
    (0x8D, "KP ."),
];

const OLDER_MEDIA: &[(u8, &str)] = &[
    (0x14, "Mute"),
    (0x20, "Stop"),
    (0x2C, "Previous"),
    (0x38, "Play"),
    (0x44, "Next"),
];

/// The K65 and K63: their two volume keys sit at Stop and Previous.
const OLDER_VOLUME: &[(u8, &str)] = &[(0x20, "Volume up"), (0x2C, "Volume down")];

const OLDER_JIS: &[(u8, &str)] = &[
    (0x29, "Muhenkan"),
    (0x41, "Henkan"),
    (0x4D, "Kana"),
    (0x13, "Yen"),
    (0x8A, "Ro"),
];

const OLDER_K95: &[(u8, &str)] = &[
    (0x0B, "MR"),
    (0x17, "M1"),
    (0x23, "M2"),
    (0x2F, "M3"),
    (0x0A, "G1"),
    (0x16, "G2"),
    (0x22, "G3"),
    (0x2E, "G4"),
    (0x3A, "G5"),
    (0x46, "G6"),
    (0x52, "G7"),
    (0x5E, "G8"),
    (0x6A, "G9"),
    (0x76, "G10"),
    (0x3B, "G11"),
    (0x47, "G12"),
    (0x53, "G13"),
    (0x5F, "G14"),
    (0x6B, "G15"),
    (0x77, "G16"),
    (0x83, "G17"),
    (0x8F, "G18"),
];

/// The K95 Platinum's G keys: the first six of slot 10.
const OLDER_PLATINUM_G: &[(u8, &str)] = &[
    (0x0A, "G1"),
    (0x16, "G2"),
    (0x22, "G3"),
    (0x2E, "G4"),
    (0x3A, "G5"),
    (0x46, "G6"),
];

const OLDER_LOGOS: &[(u8, &str)] = &[(0x2F, "Logo left"), (0x3B, "Logo right")];

/// The K95 Platinum's light bar, positions 1 to 19 (9.1). Which end is position 1
/// isn't known (question 6); they are drawn left to right.
const OLDER_BAR: [u8; 19] = [
    0x90, 0x91, 0x92, 0x9E, 0xA0, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9A, 0x9B, 0x9F, 0xA2,
    0xA1, 0x9C, 0x9D,
];

/// The keys and lights of an older board with layout `region`, in the order the
/// zone lists them.
pub(super) fn older(board: Board, region: Region) -> Vec<Key> {
    let mut named: Vec<(u16, String)> = Vec::new();
    let mut add = |list: &[(u8, &str)]| {
        named.extend(list.iter().map(|&(i, n)| (u16::from(i), n.to_string())));
    };
    add(OLDER_COMMON);
    add(&[(0x65, if board.strafe { "Fn" } else { "Right Win" })]);
    if region.iso_enter() {
        add(&[(0x72, "#")]);
        if region != Region::Jis {
            add(&[(0x10, "\\ (ISO)")]);
        }
    } else {
        add(&[(0x66, "\\")]);
    }
    if region == Region::Jis {
        add(OLDER_JIS);
    }
    if board.keypad {
        add(OLDER_KEYPAD);
    }
    add(if board.media {
        OLDER_MEDIA
    } else {
        OLDER_VOLUME
    });
    match board.g_keys {
        GKeys::None => {}
        GKeys::K95 => add(OLDER_K95),
        GKeys::Platinum => add(OLDER_PLATINUM_G),
    }
    if board.logos {
        add(OLDER_LOGOS);
    }
    if board.profile {
        add(&[(0x7D, "Profile")]);
    } else if board.strafe {
        add(&[(0x7D, "Logo")]);
    }
    if board.bar {
        for (k, &i) in OLDER_BAR.iter().enumerate() {
            named.push((u16::from(i), format!("Light bar {}", k + 1)));
        }
    }
    placed(named, region)
}

// ---- Section 9.2: the newer boards ----

/// The name of the key with HID keyboard usage `usage` (04 to 65), which is its
/// index on the newer boards.
fn usage_name(usage: u8) -> String {
    let fixed = match usage {
        0x04..=0x1D => return char::from(b'A' + usage - 0x04).to_string(),
        0x1E..=0x26 => return char::from(b'1' + usage - 0x1E).to_string(),
        0x3A..=0x45 => return format!("F{}", usage - 0x39),
        0x59..=0x61 => return format!("KP {}", usage - 0x58),
        0x27 => "0",
        0x28 => "Enter",
        0x29 => "Esc",
        0x2A => "Backspace",
        0x2B => "Tab",
        0x2C => "Space",
        0x2D => "-",
        0x2E => "=",
        0x2F => "[",
        0x30 => "]",
        0x31 => "\\",
        0x32 => "#",
        0x33 => ";",
        0x34 => "'",
        0x35 => "`",
        0x36 => ",",
        0x37 => ".",
        0x38 => "/",
        0x39 => "Caps Lock",
        0x46 => "Print Screen",
        0x47 => "Scroll Lock",
        0x48 => "Pause",
        0x49 => "Ins",
        0x4A => "Home",
        0x4B => "PgUp",
        0x4C => "Del",
        0x4D => "End",
        0x4E => "PgDn",
        0x4F => "Right",
        0x50 => "Left",
        0x51 => "Down",
        0x52 => "Up",
        0x53 => "NumLock",
        0x54 => "KP /",
        0x55 => "KP *",
        0x56 => "KP -",
        0x57 => "KP +",
        0x58 => "KP Enter",
        0x62 => "KP 0",
        0x63 => "KP .",
        0x64 => "\\ (ISO)",
        0x65 => "Menu",
        _ => return format!("Key {usage:02X}"),
    };
    fixed.to_string()
}

/// The newer boards' keys and lights besides usages 04 to 65 (9.2).
fn newer_extras(region: Region) -> Vec<(u16, String)> {
    let mut out: Vec<(u16, String)> = vec![
        (1, "Win lock".into()),
        (102, "Mute".into()),
        (103, "Volume up".into()),
        (104, "Volume down".into()),
    ];
    let modifiers = [
        "Left Ctrl",
        "Left Shift",
        "Left Alt",
        "Left Win",
        "Right Ctrl",
        "Right Shift",
        "Right Alt",
        "Right Win",
    ];
    out.extend((105..).zip(modifiers.map(String::from)));
    out.push((113, "Brightness".into()));
    // The international keys of 2.12.
    let slash = if region == Region::Abnt {
        "/ (ABNT)"
    } else {
        "Ro"
    };
    out.push((115, slash.into()));
    out.extend((116..).zip(["Kana", "Yen", "Henkan", "Muhenkan"].map(String::from)));
    out.push((122, "Fn".into()));
    out.extend((123..).zip(["Stop", "Play", "Next", "Previous"].map(String::from)));
    out.push((128, "Profile".into()));
    out.extend((131..=136).map(|i| (i, format!("G{}", i - 130))));
    out.push((137, "Wheel".into()));
    out.extend((138..=159).map(|i| (i, format!("Top bar {}", i - 137))));
    out.extend((160..=170).map(|i| (i, format!("Left bar {}", i - 159))));
    out.extend((171..=181).map(|i| (i, format!("Right bar {}", i - 170))));
    // CK calls 189 position 1 (top right) and counts 182 onwards as 2 to 8.
    out.push((189, "Ring 1".into()));
    out.extend((182..=188).map(|i| (i, format!("Ring {}", i - 180))));
    out.extend((190..).zip(["Logo left", "Logo", "Logo right"].map(String::from)));
    out
}

/// The index after the last key every newer keyboard is given when its slot
/// count isn't known (9.2: "the highest index the key map needs plus one"): the
/// standard keys, Win-lock, the volume keys, the modifiers, brightness and Fn.
/// Whether a board takes a frame of another length isn't known (question 5).
pub(super) const NEWER_BASE_SLOTS: u16 = 123;

/// Whether a newer board with layout `region` and shape `shape` has the key at
/// `index`.
fn newer_has(index: u16, region: Region, shape: Shape) -> bool {
    let keypad = (0x53..=0x63).contains(&index);
    // F1 to F12, Print Screen to Page Down, the arrows.
    let compact = keypad || (0x3A..=0x52).contains(&index);
    let layout = match index {
        0x31 => !region.iso_enter(),
        0x32 | 0x64 => region.iso_enter(),
        115 => matches!(region, Region::Jis | Region::Abnt),
        116..=119 => region == Region::Jis,
        _ => true,
    };
    layout
        && match shape {
            Shape::Full => true,
            Shape::Tkl => !keypad,
            Shape::Compact => !keypad && !matches!(index, 0x46..=0x49 | 0x4D),
            Shape::Arrows => !compact || matches!(index, 0x4B | 0x4C | 0x4E..=0x52),
            Shape::Mini => !compact,
        }
}

/// The keys and lights of a newer board with `slots` LED slots: every index the
/// key map names below `slots` that the board's layout and shape allow, as which
/// of them a board has isn't given (question 14).
pub(super) fn newer(shape: Shape, region: Region, slots: u16) -> Vec<Key> {
    let mut named: Vec<(u16, String)> = (0x04..=0x65)
        .map(|u: u8| (u16::from(u), usage_name(u)))
        .collect();
    named.extend(newer_extras(region));
    named.retain(|&(i, _)| i < slots && newer_has(i, region, shape));
    placed(named, region)
}

/// What index `index` is on `map`, where that differs from the other newer boards
/// (2.12).
fn mapped_name(map: Map, index: u16) -> Option<String> {
    let name = match (map, index) {
        (Map::M75, 0) => "Win lock",
        (Map::G100, 129) => "Copilot",
        (Map::V96, 130) => "Game mode",
        (Map::V96, 136) => "Stream Deck",
        (Map::M75, 140..=145) => return Some(format!("Dial {}", index - 139)),
        (Map::G100, 139..=145) => return Some(format!("Top light {}", index - 138)),
        _ => return None,
    };
    Some(name.to_string())
}

/// The keys and lights of a board whose key set 2.12 gives. The MAKR's dial is a
/// module that can be left out; the board doesn't say whether it is there, so its
/// lights are always listed. Which of 49, 50 and 100 the Japanese and Brazilian
/// boards have isn't said either: they are taken as on the other newer boards
/// (question 25).
pub(super) fn mapped(map: Map, region: Region) -> Vec<Key> {
    // ANSI, both ends included.
    let ranges: &[(u16, u16)] = match map {
        Map::V96 => &[
            (4, 49),
            (51, 70),
            (76, 76),
            (79, 99),
            (105, 111),
            (122, 122),
            (130, 136),
        ],
        Map::M75 => &[
            (0, 0),
            (4, 49),
            (51, 69),
            (74, 82),
            (105, 108),
            (110, 111),
            (122, 122),
            (140, 145),
        ],
        Map::G100 => &[
            (4, 49),
            (51, 82),
            (101, 101),
            (105, 108),
            (110, 111),
            (122, 122),
            (129, 129),
            (139, 145),
        ],
        Map::C60 => &[
            (4, 49),
            (51, 52),
            (54, 57),
            (101, 101),
            (105, 111),
            (122, 122),
        ],
    };
    let mut index: Vec<u16> = ranges.iter().flat_map(|&(a, b)| a..=b).collect();
    if region.iso_enter() {
        index.retain(|&i| i != 49);
        index.extend([50, 100]);
    }
    match region {
        Region::Abnt => index.push(115),
        Region::Jis => {
            index.extend(115..=119);
            index.retain(|&i| map != Map::V96 || i != 136);
        }
        _ => {}
    }
    index.sort_unstable();
    let extras = newer_extras(region);
    let named = index
        .into_iter()
        .map(|i| {
            let name = mapped_name(map, i)
                .or_else(|| extras.iter().find(|e| e.0 == i).map(|e| e.1.clone()))
                .unwrap_or_else(|| usage_name(i as u8));
            (i, name)
        })
        .collect();
    placed(named, region)
}

// ---- Places ----

/// The top-left corner and size, in key units of the keychron board (Esc at
/// 0, 0), of a key or light outside that board.
fn extra(name: &str) -> Option<[f32; 4]> {
    let unit = |x: f32, y: f32| Some([x, y, 1.0, 1.0]);
    let number = |prefix: &str| {
        name.strip_prefix(prefix)
            .and_then(|n| n.parse::<f32>().ok())
    };
    // Rows of the board: G keys sit beside them.
    const ROWS: [f32; 6] = [0.0, 1.25, 2.25, 3.25, 4.25, 5.25];
    match name {
        "Profile" => unit(11.75, -1.25),
        "Brightness" => unit(12.75, -1.25),
        "Win lock" => unit(13.75, -1.25),
        "Volume down" => unit(15.25, -1.25),
        "Volume up" => unit(16.25, -1.25),
        "Mute" => unit(17.25, -1.25),
        "Stop" => unit(18.5, -1.25),
        "Previous" => unit(19.5, -1.25),
        "Play" => unit(20.5, -1.25),
        "Next" => unit(21.5, -1.25),
        "Logo left" => unit(7.5, -1.25),
        "Logo" => unit(8.5, -1.25),
        "Logo right" => unit(9.5, -1.25),
        "MR" => unit(-5.25, -1.25),
        "M1" => unit(-4.0, -1.25),
        "M2" => unit(-2.75, -1.25),
        "M3" => unit(-1.5, -1.25),
        "Wheel" => unit(-1.5, -3.0),
        "Game mode" => unit(14.0, -1.25),
        "Stream Deck" => unit(-1.5, ROWS[5]),
        _ => {
            if let Some(g) = number("G") {
                let k = g as usize - 1;
                return unit(-1.5 - 1.25 * (k / 6) as f32, ROWS[k % 6]);
            }
            if let Some(k) = number("Light bar ") {
                return unit((k - 1.0) * 21.5 / 18.0, -2.5);
            }
            if let Some(k) = number("Dial ") {
                // Round the dial at the top right of a 75 % board.
                let a = (60.0 * (k - 1.0)).to_radians();
                return unit(16.5 + 0.9 * a.sin(), -1.75 - 0.9 * a.cos());
            }
            if let Some(k) = number("Top light ") {
                return unit((k - 1.0) * 17.25 / 6.0, -2.5);
            }
            if let Some(k) = number("Top bar ") {
                return unit((k - 1.0) * 21.5 / 21.0, -2.5);
            }
            if let Some(k) = number("Left bar ") {
                return unit(-4.0, (k - 1.0) * 5.25 / 10.0);
            }
            if let Some(k) = number("Right bar ") {
                return unit(22.75, (k - 1.0) * 5.25 / 10.0);
            }
            if let Some(p) = number("Ring ") {
                // Position 1 at the top right, clockwise, round the wheel.
                let a = (45.0 * p).to_radians();
                return unit(-1.5 + 0.9 * a.sin(), -3.0 - 0.9 * a.cos());
            }
            None
        }
    }
}

/// `named` keys with their places on the keychron board for `region`.
fn placed(named: Vec<(u16, String)>, region: Region) -> Vec<Key> {
    let table = keychron::keys(region.geometry());
    let right_win = named.iter().any(|(_, n)| n == "Right Win");
    let rects: Vec<Option<[f32; 4]>> = named
        .iter()
        .map(|(_, name)| {
            let cell = match name.as_str() {
                "Print Screen" => "Print",
                "Scroll Lock" => "Cortana",
                "Pause" => "RGB Mod+",
                "Menu" => "Fn (MO)",
                // The Strafe's Fn sits where other boards have Right Win.
                "Fn" if !right_win => "Right Win",
                // The GALLEON has no Right Ctrl (2.12).
                "Copilot" => "Right Ctrl",
                n => n,
            };
            table
                .iter()
                .find(|k| k.name == cell && k.name != "Knob")
                .map(|k| [k.x, k.y, k.w, k.h])
                .or_else(|| extra(name))
        })
        .collect();
    let places = normalise(&rects);
    named
        .into_iter()
        .zip(places)
        .map(|((index, name), place)| Key { index, name, place })
        .collect()
}

/// Centres of `rects` (key units) in their bounding box, 0..=1; the ones without a
/// place along the bottom edge.
pub(super) fn normalise(rects: &[Option<[f32; 4]>]) -> Vec<[f32; 2]> {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for [x, y, w, h] in rects.iter().flatten() {
        x0 = x0.min(*x);
        y0 = y0.min(*y);
        x1 = x1.max(x + w);
        y1 = y1.max(y + h);
    }
    let (w, h) = ((x1 - x0).max(1.0), (y1 - y0).max(1.0));
    let missing = rects.iter().filter(|r| r.is_none()).count();
    let mut k = 0;
    rects
        .iter()
        .map(|r| match r {
            Some([x, y, rw, rh]) => [(x + rw / 2.0 - x0) / w, (y + rh / 2.0 - y0) / h],
            None => {
                k += 1;
                [k as f32 / (missing + 1) as f32, 1.0]
            }
        })
        .collect()
}
