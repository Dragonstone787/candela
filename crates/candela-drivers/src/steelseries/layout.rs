//! Where the LEDs are (section 9): the keys of the per-key Apex boards on
//! Candela's 6 × 22 keyboard grid, the zones of the other keyboards, and the
//! mice's LEDs with the ids their colour messages address.

use super::models::{Family, Form, Line};
use crate::hid_lamparray::key_name;
use candela_core::chroma::razer_key;
use candela_core::{ZoneInfo, ZoneLayout};

/// One key of a per-key board: its Keyboard-page usage, which is the key byte of
/// a frame entry (section 9.3), and its cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Key {
    pub usage: u8,
    pub row: u8,
    pub col: u8,
}

/// The 104 keys of a US full-size board (section 9.3), row by row. Right Windows,
/// the SteelSeries key (F0) where other boards have Menu, then right Ctrl end
/// the bottom row; there is no Menu key.
const US_FULL: &[u8] = &[
    // Esc, F1–F12, Print Screen, Scroll Lock, Pause.
    0x29, 0x3A, 0x3B, 0x3C, 0x3D, 0x3E, 0x3F, 0x40, 0x41, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48,
    // `, 1–0, -, =, Backspace, Insert, Home, Page Up, Num Lock, keypad / * -.
    0x35, 0x1E, 0x1F, 0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x2D, 0x2E, 0x2A, 0x49, 0x4A,
    0x4B, 0x53, 0x54, 0x55, 0x56,
    // Tab, Q–P, [, ], \, Delete, End, Page Down, keypad 7–9, keypad +.
    0x2B, 0x14, 0x1A, 0x08, 0x15, 0x17, 0x1C, 0x18, 0x0C, 0x12, 0x13, 0x2F, 0x30, 0x31, 0x4C, 0x4D,
    0x4E, 0x5F, 0x60, 0x61, 0x57, // Caps Lock, A–L, ;, ', Enter, keypad 4–6.
    0x39, 0x04, 0x16, 0x07, 0x09, 0x0A, 0x0B, 0x0D, 0x0E, 0x0F, 0x33, 0x34, 0x28, 0x5C, 0x5D, 0x5E,
    // Left Shift, Z–M, comma, period, slash, Right Shift, Up, keypad 1–3, keypad Enter.
    0xE1, 0x1D, 0x1B, 0x06, 0x19, 0x05, 0x11, 0x10, 0x36, 0x37, 0x38, 0xE5, 0x52, 0x59, 0x5A, 0x5B,
    0x58,
    // Left Ctrl, Left Windows, Left Alt, space, Right Alt, Right Windows, the
    // SteelSeries key, Right Ctrl, Left, Down, Right, keypad 0 and decimal.
    0xE0, 0xE3, 0xE2, 0x2C, 0xE6, 0xE7, 0xF0, 0xE4, 0x50, 0x51, 0x4F, 0x62, 0x63,
];

/// The SteelSeries key, a vendor code (section 9.3).
const STEELSERIES_KEY: u8 = 0xF0;
/// The tenkeyless boards' media key, a vendor code.
const MEDIA_KEY: u8 = 0xFB;
const RIGHT_WIN: u8 = 0xE7;

/// A key's name as Candela's keyboards name keys; the Japanese keys and the two
/// vendor codes by what they are.
pub(super) fn key_label(usage: u8) -> String {
    let name = match usage {
        0x87 => "Ro",
        0x88 => "Kana",
        0x89 => "Yen",
        0x8A => "Henkan",
        0x8B => "Muhenkan",
        STEELSERIES_KEY => "SteelSeries",
        MEDIA_KEY => "Media",
        u => return key_name(u32::from(u)).unwrap_or_else(|| format!("Key {u:02X}")),
    };
    name.to_string()
}

/// A US key's cell: the grid's own, except at the right of the bottom row, where
/// right Windows takes the Fn cell and the SteelSeries key the Menu cell.
fn us_cell(usage: u8) -> Option<(u8, u8)> {
    match usage {
        RIGHT_WIN => Some((5, 12)),
        STEELSERIES_KEY => Some((5, 13)),
        u => razer_key(&key_label(u)),
    }
}

fn key(usage: u8, row: u8, col: u8) -> Key {
    Key { usage, row, col }
}

fn move_to(keys: &mut [Key], usage: u8, row: u8, col: u8) {
    if let Some(k) = keys.iter_mut().find(|k| k.usage == usage) {
        (k.row, k.col) = (row, col);
    }
}

/// The keys of a board of this form with this layout, in frame order (row by
/// row, left to right). Section 9.3 gives the differences from the US board; the
/// cells are Candela's: the JIS number row moves one cell left so that Yen fits
/// between = and Backspace.
pub(super) fn keys(form: Form, family: Family) -> Vec<Key> {
    let mut keys: Vec<Key> = US_FULL
        .iter()
        .filter_map(|&u| us_cell(u).map(|(row, col)| key(u, row, col)))
        .collect();
    match family {
        Family::Ansi => {}
        Family::Iso => {
            // No US backslash; Enter takes its place at the end of the Q row (as the
            // source places it), 32 left of it on the home row, 64 left of Z.
            keys.retain(|k| k.usage != 0x31);
            move_to(&mut keys, 0x28, 2, 14);
            keys.push(key(0x32, 3, 13));
            keys.push(key(0x64, 4, 2));
        }
        Family::Jis => {
            keys.retain(|k| k.usage != 0x31 && k.usage != RIGHT_WIN);
            move_to(&mut keys, 0x28, 2, 14);
            keys.push(key(0x32, 3, 13));
            for k in keys.iter_mut().filter(|k| k.row == 1 && k.col <= 13) {
                k.col -= 1;
            }
            keys.push(key(0x89, 1, 13)); // Yen, between = and Backspace
            keys.push(key(0x87, 4, 13)); // Ro, between / and right Shift
            keys.push(key(0x8B, 5, 4)); // Muhenkan, right of left Alt
            keys.push(key(0x8A, 5, 9)); // Henkan, right of the space bar
            keys.push(key(0x88, 5, 10)); // Kana, before right Alt
        }
    }
    match form {
        Form::Full => {}
        Form::Tenkeyless => {
            // No keypad; Print Screen and Scroll Lock dark, the media key where
            // Pause would be.
            keys.retain(|k| !matches!(k.usage, 0x46..=0x48 | 0x53..=0x63));
            keys.push(key(MEDIA_KEY, 0, 17));
        }
        Form::Sixty => {
            // No function row, navigation block, arrows or keypad; Esc where the
            // grave key would be. Everything moves up a row.
            let (row, col) = keys
                .iter()
                .find(|k| k.usage == 0x35)
                .map_or((1, 1), |k| (k.row, k.col));
            keys.retain(|k| k.row != 0 && !matches!(k.usage, 0x35 | 0x49..=0x63));
            keys.push(key(0x29, row, col));
            for k in &mut keys {
                k.row -= 1;
            }
        }
    }
    keys.sort_by_key(|k| (k.row, k.col));
    keys
}

/// The keys as one matrix zone, named after their keys.
pub(super) fn key_zone(keys: &[Key]) -> ZoneInfo {
    let width = keys.iter().map(|k| k.col + 1).max().unwrap_or(1);
    let height = keys.iter().map(|k| k.row + 1).max().unwrap_or(1);
    let mut map = vec![None; usize::from(width) * usize::from(height)];
    for (i, k) in keys.iter().enumerate() {
        map[usize::from(k.row) * usize::from(width) + usize::from(k.col)] = Some(i as u16);
    }
    let mut zone = ZoneInfo::new(
        "Keys",
        keys.len(),
        ZoneLayout::Matrix {
            width: u16::from(width),
            height: u16::from(height),
            map,
        },
    );
    zone.led_names = keys.iter().map(|k| key_label(k.usage)).collect();
    zone
}

/// The zones of a keyboard lit by zone (section 9.2), in message order.
pub(super) fn keyboard_zones(line: Line) -> Vec<ZoneInfo> {
    let row = |count: usize| {
        let mut z = ZoneInfo::new("Keyboard", count, ZoneLayout::Linear);
        // Their positions aren't described; left to right is a guess (open
        // question 10).
        z.led_names = (1..=count).map(|i| format!("Zone {i}")).collect();
        z
    };
    match line {
        Line::K5 => vec![row(10)],
        Line::K6 => vec![row(8)],
        Line::K8 => ["Main keys", "Keypad", "Function keys", "Macro keys", "Logo"]
            .into_iter()
            .map(|n| ZoneInfo::new(n, 1, ZoneLayout::Single))
            .collect(),
        _ => Vec::new(),
    }
}

/// The LEDs of a mouse (section 9.4): its zones, and for every LED in frame
/// order the id its colour message addresses.
pub(super) fn mouse(line: Line) -> (Vec<ZoneInfo>, Vec<u8>) {
    let single = |name: &str| ZoneInfo::new(name, 1, ZoneLayout::Single);
    let strip = |name: &str, names: &[&str]| {
        let mut z = ZoneInfo::new(name, names.len(), ZoneLayout::Linear);
        z.led_names = names.iter().map(|n| n.to_string()).collect();
        z
    };
    match line {
        Line::M1 => (vec![single("Lights")], vec![0]),
        Line::M2 => (
            vec![single("Logo"), single("Scroll wheel")],
            vec![0x01, 0x02],
        ),
        Line::M3 => (
            vec![single("Logo"), single("Scroll wheel")],
            vec![0x00, 0x01],
        ),
        Line::M4 => (
            vec![
                single("Scroll wheel"),
                single("Logo"),
                strip("Left side", &["Top", "Middle", "Bottom"]),
                strip("Right side", &["Top", "Middle", "Bottom"]),
            ],
            vec![0x00, 0x01, 0x02, 0x04, 0x06, 0x03, 0x05, 0x07],
        ),
        Line::M5 => (
            vec![strip("Strip", &["Top", "Middle", "Bottom"]), single("Logo")],
            vec![0x01, 0x02, 0x03, 0x04],
        ),
        // Zone 1 is the front, or the top of the strip (section 9.4; on the Aerox
        // mice a guess).
        Line::M6 { one_zone: false }
        | Line::M7 {
            one_zone: false, ..
        } => (
            vec![strip("Lights", &["Front", "Middle", "Rear"])],
            vec![0, 1, 2],
        ),
        Line::M6 { one_zone: true } | Line::M7 { one_zone: true, .. } => {
            (vec![single("Lights")], vec![0])
        }
        Line::M9 | Line::M10 => (vec![single("Scroll wheel")], vec![0x01]),
        _ => (Vec::new(), Vec::new()),
    }
}
