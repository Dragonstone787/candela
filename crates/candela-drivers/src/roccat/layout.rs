//! Where the LEDs are (section 9 of `docs/protocols/roccat.md`): the Magma's five
//! zones, and the per-key boards' keys with their LED numbers and their cells on
//! the grid the description places them on (24 columns for full-size boards, 19
//! for tenkeyless ones, 15 for the Mini). Rows are written as section 9 counts
//! them, from 1, and kept from 0.
//!
//! Keys are named as Candela's keyboards name them (the LampArray names, "Left
//! Shift", "KP 7"); a second LED under a key is the key's name with " 2", as
//! LampArray devices name theirs.

use super::models::{Board, Family, Lighting, Model};
use candela_core::{ZoneInfo, ZoneLayout};

/// One key: its name, the LED number of section 4 (the n of a frame) and its cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Key {
    pub name: &'static str,
    pub led: u16,
    pub row: u8,
    pub col: u8,
}

/// A key at section 9's row (from 1) and column (from 0).
const fn k(name: &'static str, led: u16, row: u8, col: u8) -> Key {
    Key {
        name,
        led,
        row: row - 1,
        col,
    }
}

/// The Pyro and the Vulcan Pro, ISO (105 keys). The Vulcan II has the same
/// numbers and three media keys more.
const PYRO_ISO: &[Key] = &[
    k("Esc", 0x02, 1, 0), k("F1", 0x0D, 1, 2), k("F2", 0x14, 1, 3), k("F3", 0x19, 1, 4), k("F4", 0x1E, 1, 5),
    k("F5", 0x28, 1, 7), k("F6", 0x2F, 1, 8), k("F7", 0x35, 1, 9), k("F8", 0x3B, 1, 10), k("F9", 0x41, 1, 11),
    k("F10", 0x47, 1, 12), k("F11", 0x4D, 1, 13), k("F12", 0x4F, 1, 14), k("Print", 0x53, 1, 16),
    k("Scroll Lock", 0x57, 1, 17), k("Pause", 0x5C, 1, 18),
    k("`", 0x03, 2, 0), k("1", 0x08, 2, 1), k("2", 0x0E, 2, 2), k("3", 0x15, 2, 3), k("4", 0x1A, 2, 4),
    k("5", 0x1F, 2, 5), k("6", 0x24, 2, 6), k("7", 0x29, 2, 7), k("8", 0x30, 2, 8), k("9", 0x36, 2, 9),
    k("0", 0x3C, 2, 10), k("-", 0x42, 2, 11), k("=", 0x48, 2, 12), k("Backspace", 0x50, 2, 13),
    k("Ins", 0x54, 2, 16), k("Home", 0x58, 2, 17), k("PgUp", 0x5D, 2, 18), k("NumLock", 0x61, 2, 20),
    k("KP /", 0x67, 2, 21), k("KP *", 0x6C, 2, 22), k("KP -", 0x72, 2, 23),
    k("Tab", 0x04, 3, 0), k("Q", 0x09, 3, 2), k("W", 0x0F, 3, 3), k("E", 0x16, 3, 4), k("R", 0x1B, 3, 5),
    k("T", 0x20, 3, 6), k("Y", 0x25, 3, 7), k("U", 0x2A, 3, 8), k("I", 0x31, 3, 9), k("O", 0x37, 3, 10),
    k("P", 0x3D, 3, 11), k("[", 0x43, 3, 12), k("]", 0x49, 3, 13), k("Del", 0x55, 3, 16), k("End", 0x59, 3, 17),
    k("PgDn", 0x5E, 3, 18), k("KP 7", 0x62, 3, 20), k("KP 8", 0x68, 3, 21), k("KP 9", 0x6D, 3, 22),
    k("KP +", 0x73, 3, 23),
    k("Caps Lock", 0x05, 4, 0), k("A", 0x0A, 4, 2), k("S", 0x10, 4, 3), k("D", 0x17, 4, 4), k("F", 0x1C, 4, 5),
    k("G", 0x21, 4, 6), k("H", 0x26, 4, 7), k("J", 0x2B, 4, 8), k("K", 0x32, 4, 9), k("L", 0x38, 4, 10),
    k(";", 0x3E, 4, 11), k("'", 0x44, 4, 12), k("#", 0x4A, 4, 13), k("Enter", 0x52, 4, 14),
    k("KP 4", 0x63, 4, 20), k("KP 5", 0x69, 4, 21), k("KP 6", 0x6E, 4, 22),
    k("Left Shift", 0x00, 5, 0), k("\\ (ISO)", 0x06, 5, 1), k("Z", 0x0B, 5, 2), k("X", 0x11, 5, 3),
    k("C", 0x18, 5, 4), k("V", 0x1D, 5, 5), k("B", 0x22, 5, 6), k("N", 0x27, 5, 7), k("M", 0x2C, 5, 8),
    k(",", 0x33, 5, 9), k(".", 0x39, 5, 10), k("/", 0x3F, 5, 11), k("Right Shift", 0x4B, 5, 13),
    k("Up", 0x5A, 5, 17), k("KP 1", 0x64, 5, 20), k("KP 2", 0x6A, 5, 21), k("KP 3", 0x6F, 5, 22),
    k("KP Enter", 0x75, 5, 23),
    k("Left Ctrl", 0x01, 6, 0), k("Left Win", 0x07, 6, 1), k("Left Alt", 0x0C, 6, 2), k("Space", 0x23, 6, 6),
    k("Right Alt", 0x3A, 6, 10), k("Fn", 0x40, 6, 11), k("Menu", 0x46, 6, 12), k("Right Ctrl", 0x4C, 6, 14),
    k("Left", 0x56, 6, 16), k("Down", 0x5B, 6, 17), k("Right", 0x5F, 6, 18), k("KP 0", 0x65, 6, 20),
    k("KP .", 0x70, 6, 22),
];

/// The Vulcan 100, 120, 121 and 122 (generation 1), ISO (105 keys), with numbers of
/// their own.
const VULCAN_100_ISO: &[Key] = &[
    k("Esc", 0x00, 1, 0), k("F1", 0x0B, 1, 2), k("F2", 0x11, 1, 3), k("F3", 0x17, 1, 4), k("F4", 0x1C, 1, 5),
    k("F5", 0x30, 1, 7), k("F6", 0x35, 1, 8), k("F7", 0x3B, 1, 9), k("F8", 0x41, 1, 10), k("F9", 0x4E, 1, 11),
    k("F10", 0x54, 1, 12), k("F11", 0x55, 1, 13), k("F12", 0x56, 1, 14), k("Print", 0x63, 1, 16),
    k("Scroll Lock", 0x67, 1, 17), k("Pause", 0x6C, 1, 18),
    k("`", 0x01, 2, 0), k("1", 0x06, 2, 1), k("2", 0x0C, 2, 2), k("3", 0x12, 2, 3), k("4", 0x18, 2, 4),
    k("5", 0x1D, 2, 5), k("6", 0x21, 2, 6), k("7", 0x31, 2, 7), k("8", 0x36, 2, 8), k("9", 0x3C, 2, 9),
    k("0", 0x42, 2, 10), k("-", 0x48, 2, 11), k("=", 0x4F, 2, 12), k("Backspace", 0x57, 2, 13),
    k("Ins", 0x64, 2, 16), k("Home", 0x68, 2, 17), k("PgUp", 0x6D, 2, 18), k("NumLock", 0x71, 2, 20),
    k("KP /", 0x77, 2, 21), k("KP *", 0x7C, 2, 22), k("KP -", 0x81, 2, 23),
    k("Tab", 0x02, 3, 0), k("Q", 0x07, 3, 2), k("W", 0x0D, 3, 3), k("E", 0x13, 3, 4), k("R", 0x19, 3, 5),
    k("T", 0x1E, 3, 6), k("Y", 0x22, 3, 7), k("U", 0x32, 3, 8), k("I", 0x37, 3, 9), k("O", 0x3D, 3, 10),
    k("P", 0x43, 3, 11), k("[", 0x49, 3, 12), k("]", 0x50, 3, 13), k("Del", 0x65, 3, 16), k("End", 0x69, 3, 17),
    k("PgDn", 0x6E, 3, 18), k("KP 7", 0x72, 3, 20), k("KP 8", 0x78, 3, 21), k("KP 9", 0x7D, 3, 22),
    k("KP +", 0x82, 3, 23),
    k("Caps Lock", 0x03, 4, 0), k("A", 0x08, 4, 2), k("S", 0x0E, 4, 3), k("D", 0x14, 4, 4), k("F", 0x1A, 4, 5),
    k("G", 0x1F, 4, 6), k("H", 0x23, 4, 7), k("J", 0x33, 4, 8), k("K", 0x38, 4, 9), k("L", 0x3E, 4, 10),
    k(";", 0x44, 4, 11), k("'", 0x4A, 4, 12), k("#", 0x60, 4, 13), k("Enter", 0x58, 4, 14),
    k("KP 4", 0x73, 4, 20), k("KP 5", 0x79, 4, 21), k("KP 6", 0x7E, 4, 22),
    k("Left Shift", 0x04, 5, 0), k("\\ (ISO)", 0x09, 5, 1), k("Z", 0x0F, 5, 2), k("X", 0x15, 5, 3),
    k("C", 0x1B, 5, 4), k("V", 0x20, 5, 5), k("B", 0x24, 5, 6), k("N", 0x34, 5, 7), k("M", 0x39, 5, 8),
    k(",", 0x3F, 5, 9), k(".", 0x45, 5, 10), k("/", 0x4B, 5, 11), k("Right Shift", 0x52, 5, 13),
    k("Up", 0x6A, 5, 17), k("KP 1", 0x74, 5, 20), k("KP 2", 0x7A, 5, 21), k("KP 3", 0x7F, 5, 22),
    k("KP Enter", 0x83, 5, 23),
    k("Left Ctrl", 0x05, 6, 0), k("Left Win", 0x0A, 6, 1), k("Left Alt", 0x10, 6, 2), k("Space", 0x25, 6, 6),
    k("Right Alt", 0x46, 6, 10), k("Fn", 0x4C, 6, 11), k("Menu", 0x53, 6, 12), k("Right Ctrl", 0x59, 6, 14),
    k("Left", 0x66, 6, 16), k("Down", 0x6B, 6, 17), k("Right", 0x6F, 6, 18), k("KP 0", 0x75, 6, 20),
    k("KP .", 0x80, 6, 22),
];

/// The Vulcan II's media keys, in row 1 above the number pad.
const VULCAN_II_MEDIA: &[Key] = &[k("Previous", 0x76, 1, 20), k("Play/Pause", 0x78, 1, 21), k("Next", 0x79, 1, 22)];

/// The Vulcan TKL and TKL Pro, ISO (86 keys).
const TKL_ISO: &[Key] = &[
    k("Esc", 0x02, 1, 0), k("F1", 0x0D, 1, 2), k("F2", 0x14, 1, 3), k("F3", 0x19, 1, 4), k("F4", 0x1E, 1, 5),
    k("F5", 0x28, 1, 7), k("F6", 0x2F, 1, 8), k("F7", 0x35, 1, 9), k("F8", 0x3B, 1, 10), k("F9", 0x41, 1, 11),
    k("F10", 0x47, 1, 12), k("F11", 0x4D, 1, 13), k("F12", 0x4F, 1, 14), k("Mute", 0x5C, 1, 16),
    k("`", 0x03, 2, 0), k("1", 0x08, 2, 1), k("2", 0x0E, 2, 2), k("3", 0x15, 2, 3), k("4", 0x1A, 2, 4),
    k("5", 0x1F, 2, 5), k("6", 0x24, 2, 6), k("7", 0x29, 2, 7), k("8", 0x30, 2, 8), k("9", 0x36, 2, 9),
    k("0", 0x3C, 2, 10), k("-", 0x42, 2, 11), k("=", 0x48, 2, 12), k("Backspace", 0x50, 2, 13),
    k("Ins", 0x54, 2, 16), k("Home", 0x58, 2, 17), k("PgUp", 0x5D, 2, 18),
    k("Tab", 0x04, 3, 0), k("Q", 0x09, 3, 2), k("W", 0x0F, 3, 3), k("E", 0x16, 3, 4), k("R", 0x1B, 3, 5),
    k("T", 0x20, 3, 6), k("Y", 0x25, 3, 7), k("U", 0x2A, 3, 8), k("I", 0x31, 3, 9), k("O", 0x37, 3, 10),
    k("P", 0x3D, 3, 11), k("[", 0x43, 3, 12), k("]", 0x49, 3, 13), k("Del", 0x55, 3, 16), k("End", 0x59, 3, 17),
    k("PgDn", 0x5E, 3, 18),
    k("Caps Lock", 0x05, 4, 0), k("A", 0x0A, 4, 2), k("S", 0x10, 4, 3), k("D", 0x17, 4, 4), k("F", 0x1C, 4, 5),
    k("G", 0x21, 4, 6), k("H", 0x26, 4, 7), k("J", 0x2B, 4, 8), k("K", 0x32, 4, 9), k("L", 0x38, 4, 10),
    k(";", 0x3E, 4, 11), k("'", 0x44, 4, 12), k("#", 0x4A, 4, 13), k("Enter", 0x52, 4, 14),
    k("Left Shift", 0x00, 5, 0), k("\\ (ISO)", 0x06, 5, 1), k("Z", 0x0B, 5, 2), k("X", 0x11, 5, 3),
    k("C", 0x18, 5, 4), k("V", 0x1D, 5, 5), k("B", 0x22, 5, 6), k("N", 0x27, 5, 7), k("M", 0x2C, 5, 8),
    k(",", 0x33, 5, 9), k(".", 0x39, 5, 10), k("/", 0x3F, 5, 11), k("Right Shift", 0x4B, 5, 13),
    k("Up", 0x5A, 5, 17),
    k("Left Ctrl", 0x01, 6, 0), k("Left Win", 0x07, 6, 1), k("Left Alt", 0x0C, 6, 2), k("Space", 0x23, 6, 6),
    k("Right Alt", 0x3A, 6, 10), k("Fn", 0x40, 6, 11), k("Menu", 0x46, 6, 12), k("Right Ctrl", 0x4C, 6, 14),
    k("Left", 0x56, 6, 16), k("Down", 0x5B, 6, 17), k("Right", 0x5F, 6, 18),
];

/// What the ANSI boards of the Pyro, the Vulcan Pro, the Vulcan 100 and 120-series,
/// the Vulcan TKL and TKL Pro and the Vulcan II change: no ISO# and no ISO\, and
/// backslash at row 3, column 14.
const ISO_ONLY: &[&str] = &["#", "\\ (ISO)"];
const ANSI_BACKSLASH: Key = k("\\", 0x51, 3, 14);

/// What an ISO Vulcan II Max changes (section 16.2: LED 06 is its ISO key, and it
/// has none at 51); Enter gives ISO# its place.
const MAX_ISO_ADDS: &[Key] = &[k("\\ (ISO)", 0x06, 5, 1), k("#", 0x4A, 4, 13)];
const MAX_ISO_ENTER: Key = k("Enter", 0x52, 4, 14);

/// The Vulcan II Max, ANSI (107 keys; with the second LEDs and the palm rest, 147
/// LEDs).
const MAX_ANSI: &[Key] = &[
    k("Esc", 0x02, 1, 0), k("F1", 0x0D, 1, 2), k("F2", 0x14, 1, 3), k("F3", 0x19, 1, 4), k("F4", 0x1F, 1, 5),
    k("F5", 0x23, 1, 7), k("F6", 0x2F, 1, 8), k("F7", 0x35, 1, 9), k("F8", 0x3B, 1, 10), k("F9", 0x41, 1, 11),
    k("F10", 0x47, 1, 12), k("F11", 0x4D, 1, 13), k("F12", 0x4F, 1, 14), k("Print", 0x53, 1, 16),
    k("Scroll Lock", 0x57, 1, 17), k("Pause", 0x5C, 1, 18), k("Previous", 0x72, 1, 20),
    k("Play/Pause", 0x73, 1, 21), k("Next", 0x74, 1, 22),
    k("`", 0x03, 2, 0), k("1", 0x08, 2, 1), k("2", 0x0E, 2, 2), k("3", 0x15, 2, 3), k("4", 0x1A, 2, 4),
    k("5", 0x1E, 2, 5), k("6", 0x24, 2, 6), k("7", 0x29, 2, 7), k("8", 0x30, 2, 8), k("9", 0x36, 2, 9),
    k("0", 0x3C, 2, 10), k("-", 0x42, 2, 11), k("=", 0x48, 2, 12), k("Backspace", 0x50, 2, 13),
    k("Ins", 0x54, 2, 16), k("Home", 0x58, 2, 17), k("PgUp", 0x5D, 2, 18), k("NumLock", 0x60, 2, 20),
    k("KP /", 0x65, 2, 21), k("KP *", 0x69, 2, 22), k("KP -", 0x6E, 2, 23),
    k("Tab", 0x04, 3, 0), k("Q", 0x09, 3, 2), k("W", 0x0F, 3, 3), k("E", 0x16, 3, 4), k("R", 0x1B, 3, 5),
    k("T", 0x20, 3, 6), k("Y", 0x25, 3, 7), k("U", 0x3D, 3, 8), k("I", 0x31, 3, 9), k("O", 0x37, 3, 10),
    k("P", 0x2A, 3, 11), k("[", 0x43, 3, 12), k("]", 0x49, 3, 13), k("\\", 0x51, 3, 14), k("Del", 0x55, 3, 16),
    k("End", 0x59, 3, 17), k("PgDn", 0x5E, 3, 18), k("KP 7", 0x61, 3, 20), k("KP 8", 0x66, 3, 21),
    k("KP 9", 0x6A, 3, 22), k("KP +", 0x6F, 3, 23),
    k("Caps Lock", 0x05, 4, 0), k("A", 0x0A, 4, 2), k("S", 0x10, 4, 3), k("D", 0x17, 4, 4), k("F", 0x1C, 4, 5),
    k("G", 0x1D, 4, 6), k("H", 0x26, 4, 7), k("J", 0x2B, 4, 8), k("K", 0x32, 4, 9), k("L", 0x38, 4, 10),
    k(";", 0x3E, 4, 11), k("'", 0x44, 4, 12), k("Enter", 0x52, 4, 13), k("KP 4", 0x62, 4, 20),
    k("KP 5", 0x67, 4, 21), k("KP 6", 0x6B, 4, 22),
    k("Left Shift", 0x00, 5, 0), k("Z", 0x0B, 5, 2), k("X", 0x11, 5, 3), k("C", 0x18, 5, 4), k("V", 0x21, 5, 5),
    k("B", 0x22, 5, 6), k("N", 0x27, 5, 7), k("M", 0x2C, 5, 8), k(",", 0x33, 5, 9), k(".", 0x39, 5, 10),
    k("/", 0x3F, 5, 11), k("Right Shift", 0x4B, 5, 12), k("Up", 0x5A, 5, 17), k("KP 1", 0x6C, 5, 20),
    k("KP 2", 0x68, 5, 21), k("KP 3", 0x63, 5, 22), k("KP Enter", 0x71, 5, 23),
    k("Left Ctrl", 0x01, 6, 0), k("Left Win", 0x07, 6, 1), k("Left Alt", 0x0C, 6, 2), k("Space", 0x28, 6, 6),
    k("Right Alt", 0x3A, 6, 10), k("Fn", 0x40, 6, 11), k("Menu", 0x46, 6, 12), k("Right Ctrl", 0x4C, 6, 13),
    k("Left", 0x56, 6, 16), k("Down", 0x5B, 6, 17), k("Right", 0x5F, 6, 18), k("KP 0", 0x64, 6, 20),
    k("KP .", 0x6D, 6, 22),
];

/// The Vulcan II Max's second LEDs, under these keys.
const MAX_SECOND: &[(&str, u16)] = &[
    ("F1", 0x89), ("F2", 0x7B), ("F3", 0x81), ("F4", 0x87), ("F5", 0x8D), ("F6", 0x76), ("F7", 0x7C),
    ("F8", 0x82), ("F9", 0x88), ("F10", 0x8E), ("F11", 0x7A), ("F12", 0x80), ("Print", 0x86),
    ("Scroll Lock", 0x8C), ("Pause", 0x92), ("Ins", 0x75), ("Home", 0x7E), ("PgUp", 0x84), ("Del", 0x78),
    ("End", 0x90), ("PgDn", 0x8A), ("NumLock", 0x8B), ("Caps Lock", 0x7D), ("Left Win", 0x83),
];

/// The Vulcan II Max's palm rest, LEDs 1 to 16 in OpenRGB's order, which its
/// author marks as not verified (section 9).
const MAX_PALM_REST: &[u16] = &[
    0x96, 0xAD, 0xA7, 0xA1, 0x9B, 0x95, 0xAC, 0xA6, 0xA0, 0x9A, 0x94, 0xAB, 0xA5, 0x9F, 0x99, 0x93,
];

/// What the Japanese Vulcan II Max changes (section 9): keys it doesn't have, keys
/// it adds, and keys that move (name, LED number, row, column).
const MAX_JIS_WITHOUT: &[&str] = &["`", "=", "'", "Right Alt"];
const MAX_JIS_ADDS: &[Key] = &[
    k("Hankaku", 0x03, 2, 0), k("^", 0x48, 2, 12), k("Yen", 0x4E, 2, 13), k("@", 0x43, 3, 12),
    k(":", 0x44, 4, 12), k("Muhenkan", 0x12, 6, 4), k("Henkan", 0x2D, 6, 9), k("Kana", 0x34, 6, 10),
];
const MAX_JIS_MOVES: &[Key] = &[
    k("Backspace", 0x50, 2, 14), k("[", 0x49, 3, 13), k("]", 0x4A, 4, 13), k("Enter", 0x52, 3, 14),
    k("\\", 0x45, 5, 12), k("Right Shift", 0x4B, 5, 14), k("Left Win", 0x07, 6, 2), k("Left Alt", 0x0C, 6, 3),
    k("Right Ctrl", 0x4C, 6, 14),
];

/// What the Japanese boards of the Pyro, Vulcan Pro, Vulcan TKL Pro and Vulcan II
/// change (section 16.2): their LED numbers are the ISO board's with the Japanese
/// Max's for the keys only a Japanese board has, in the Max's places. Section 9
/// lists no right Alt on the Japanese Max; whether these boards have one isn't
/// known, so it keeps its cell and Henkan and Kana sit one to the left.
const JIS_WITHOUT: &[&str] = &["`", "=", "'", "#", "\\ (ISO)"];
const JIS_LEFT_OF_ALT: &[Key] = &[k("Henkan", 0x2D, 6, 8), k("Kana", 0x34, 6, 9)];

/// What the ANSI Vulcan II Mini changes (section 16.2): no ISO keys, and
/// backslash (43) where the ISO board has the top of Enter.
const MINI_ANSI_BACKSLASH: Key = k("\\", 0x43, 2, 13);
const MINI_ANSI_ENTER: Key = k("Enter", 0x44, 3, 12);

/// The Vulcan II Mini, ISO (69 keys), on its 107-number frame.
const MINI: &[Key] = &[
    k("Esc", 0x00, 1, 0), k("1", 0x06, 1, 1), k("2", 0x0C, 1, 2), k("3", 0x0D, 1, 3), k("4", 0x12, 1, 4),
    k("5", 0x18, 1, 5), k("6", 0x1E, 1, 6), k("7", 0x1F, 1, 7), k("8", 0x24, 1, 8), k("9", 0x2A, 1, 9),
    k("0", 0x30, 1, 10), k("-", 0x36, 1, 11), k("=", 0x3C, 1, 12), k("Backspace", 0x42, 1, 13),
    k("Del", 0x48, 1, 14),
    k("Tab", 0x01, 2, 0), k("Q", 0x07, 2, 1), k("W", 0x0E, 2, 2), k("E", 0x13, 2, 3), k("R", 0x14, 2, 4),
    k("T", 0x19, 2, 5), k("Y", 0x20, 2, 6), k("U", 0x26, 2, 7), k("I", 0x25, 2, 8), k("O", 0x2B, 2, 9),
    k("P", 0x31, 2, 10), k("[", 0x37, 2, 11), k("]", 0x3D, 2, 12), k("Enter", 0x44, 2, 13),
    k("Home", 0x49, 2, 14),
    k("Caps Lock", 0x02, 3, 0), k("A", 0x08, 3, 1), k("S", 0x0F, 3, 2), k("D", 0x15, 3, 3), k("F", 0x1A, 3, 4),
    k("G", 0x1B, 3, 5), k("H", 0x21, 3, 6), k("J", 0x27, 3, 7), k("K", 0x2D, 3, 8), k("L", 0x32, 3, 9),
    k(";", 0x33, 3, 10), k("'", 0x38, 3, 11), k("#", 0x3E, 3, 12), k("PgUp", 0x4A, 3, 14),
    k("Left Shift", 0x03, 4, 0), k("\\ (ISO)", 0x05, 4, 1), k("Z", 0x09, 4, 2), k("X", 0x10, 4, 3),
    k("C", 0x17, 4, 4), k("V", 0x1C, 4, 5), k("B", 0x1D, 4, 6), k("N", 0x22, 4, 7), k("M", 0x28, 4, 8),
    k(",", 0x2E, 4, 9), k(".", 0x34, 4, 10), k("/", 0x39, 4, 11), k("Right Shift", 0x40, 4, 12),
    k("Up", 0x46, 4, 13), k("PgDn", 0x4B, 4, 14),
    k("Left Ctrl", 0x04, 5, 0), k("Left Win", 0x0A, 5, 1), k("Left Alt", 0x0B, 5, 2), k("Space", 0x23, 5, 5),
    k("Right Alt", 0x35, 5, 9), k("Fn", 0x3A, 5, 10), k("Right Ctrl", 0x3B, 5, 11), k("Left", 0x41, 5, 12),
    k("Down", 0x47, 5, 13), k("Right", 0x4C, 5, 14),
];

/// The Turtle Beach Vulcan II TKL Pro (`10f5:5001`), ISO (85 keys), on colour
/// planes of 91. OpenRGB names the key at 3A "Y", as on a German board; it sits
/// where Z is on an English one.
const TB_TKL_PRO: &[Key] = &[
    k("Esc", 0x00, 1, 0), k("F1", 0x01, 1, 2), k("F2", 0x02, 1, 3), k("F3", 0x03, 1, 4), k("F4", 0x04, 1, 5),
    k("F5", 0x05, 1, 7), k("F6", 0x06, 1, 8), k("F7", 0x07, 1, 9), k("F8", 0x08, 1, 10), k("F9", 0x09, 1, 11),
    k("F10", 0x0A, 1, 12), k("F11", 0x0B, 1, 13), k("F12", 0x0C, 1, 14),
    k("`", 0x0D, 2, 0), k("1", 0x0E, 2, 1), k("2", 0x0F, 2, 2), k("3", 0x10, 2, 3), k("4", 0x11, 2, 4),
    k("5", 0x12, 2, 5), k("6", 0x13, 2, 6), k("7", 0x14, 2, 7), k("8", 0x15, 2, 8), k("9", 0x16, 2, 9),
    k("0", 0x17, 2, 10), k("-", 0x18, 2, 11), k("=", 0x19, 2, 12), k("Backspace", 0x1B, 2, 13),
    k("Ins", 0x5A, 2, 16), k("Home", 0x59, 2, 17), k("PgUp", 0x58, 2, 18),
    k("Tab", 0x1C, 3, 0), k("Q", 0x1D, 3, 2), k("W", 0x1E, 3, 3), k("E", 0x1F, 3, 4), k("R", 0x20, 3, 5),
    k("T", 0x21, 3, 6), k("Y", 0x22, 3, 7), k("U", 0x23, 3, 8), k("I", 0x24, 3, 9), k("O", 0x25, 3, 10),
    k("P", 0x26, 3, 11), k("[", 0x27, 3, 12), k("]", 0x28, 3, 13), k("Del", 0x55, 3, 16), k("End", 0x56, 3, 17),
    k("PgDn", 0x57, 3, 18),
    k("Caps Lock", 0x2A, 4, 0), k("A", 0x2B, 4, 2), k("S", 0x2C, 4, 3), k("D", 0x2D, 4, 4), k("F", 0x2E, 4, 5),
    k("G", 0x2F, 4, 6), k("H", 0x30, 4, 7), k("J", 0x31, 4, 8), k("K", 0x32, 4, 9), k("L", 0x33, 4, 10),
    k(";", 0x34, 4, 11), k("'", 0x35, 4, 12), k("#", 0x36, 4, 13), k("Enter", 0x37, 4, 14),
    k("Left Shift", 0x38, 5, 0), k("\\ (ISO)", 0x39, 5, 1), k("Z", 0x3A, 5, 2), k("X", 0x3B, 5, 3),
    k("C", 0x3C, 5, 4), k("V", 0x3D, 5, 5), k("B", 0x3E, 5, 6), k("N", 0x3F, 5, 7), k("M", 0x40, 5, 8),
    k(",", 0x41, 5, 9), k(".", 0x42, 5, 10), k("/", 0x43, 5, 11), k("Right Shift", 0x45, 5, 13),
    k("Up", 0x51, 5, 17),
    k("Left Ctrl", 0x46, 6, 0), k("Left Win", 0x47, 6, 1), k("Left Alt", 0x48, 6, 2), k("Space", 0x4A, 6, 6),
    k("Right Alt", 0x4D, 6, 11), k("Fn", 0x4E, 6, 12), k("Menu", 0x4F, 6, 13), k("Right Ctrl", 0x50, 6, 14),
    k("Left", 0x52, 6, 16), k("Down", 0x53, 6, 17), k("Right", 0x54, 6, 18),
];

impl Board {
    /// The grid section 9 places the board's keys on: (columns, rows).
    pub fn grid(self) -> (u8, u8) {
        match self {
            Board::Pyro | Board::Vulcan100 | Board::VulcanII | Board::VulcanIIMax => (24, 6),
            Board::VulcanTkl | Board::VulcanTklJis | Board::VulcanIITklPro => (19, 6),
            Board::VulcanIIMini => (15, 5),
        }
    }
}

/// A board's keys in the arrangement `family`, row by row as section 9 lists them.
/// A family the board has no table for gives its first one.
pub(super) fn keys(board: Board, family: Family) -> Vec<Key> {
    let family = if board.families().contains(&family) {
        family
    } else {
        board.families()[0]
    };
    let mut keys = match board {
        Board::Pyro => PYRO_ISO.to_vec(),
        Board::Vulcan100 => VULCAN_100_ISO.to_vec(),
        Board::VulcanTkl | Board::VulcanTklJis => TKL_ISO.to_vec(),
        Board::VulcanII => {
            // The media keys come after Pause in row 1.
            let mut keys = PYRO_ISO.to_vec();
            let after = keys.iter().position(|k| k.name == "Pause").map_or(0, |i| i + 1);
            keys.splice(after..after, VULCAN_II_MEDIA.iter().copied());
            keys
        }
        Board::VulcanIIMax => MAX_ANSI.to_vec(),
        Board::VulcanIIMini => MINI.to_vec(),
        Board::VulcanIITklPro => TB_TKL_PRO.to_vec(),
    };
    match (board, family) {
        (Board::Pyro | Board::Vulcan100 | Board::VulcanTkl | Board::VulcanII, Family::Ansi) => {
            keys.retain(|k| !ISO_ONLY.contains(&k.name));
            insert_in_row(&mut keys, ANSI_BACKSLASH);
        }
        (Board::VulcanIIMini, Family::Ansi) => {
            keys.retain(|k| !ISO_ONLY.contains(&k.name));
            put(&mut keys, MINI_ANSI_ENTER);
            put(&mut keys, MINI_ANSI_BACKSLASH);
        }
        (Board::VulcanIIMax, Family::Iso) => {
            keys.retain(|k| k.name != "\\");
            put(&mut keys, MAX_ISO_ENTER);
            for &added in MAX_ISO_ADDS {
                put(&mut keys, added);
            }
        }
        (Board::VulcanIIMax, Family::Jis) => {
            keys.retain(|k| !MAX_JIS_WITHOUT.contains(&k.name));
            for &key in MAX_JIS_MOVES.iter().chain(MAX_JIS_ADDS) {
                put(&mut keys, key);
            }
        }
        (Board::Pyro | Board::VulcanTkl | Board::VulcanTklJis | Board::VulcanII, Family::Jis) => {
            keys.retain(|k| !JIS_WITHOUT.contains(&k.name));
            for &key in MAX_JIS_MOVES
                .iter()
                .chain(MAX_JIS_ADDS)
                .chain(JIS_LEFT_OF_ALT)
            {
                put(&mut keys, key);
            }
        }
        _ => {}
    }
    keys
}

/// Puts `key` where it belongs, in place of the key of its name if there is one.
fn put(keys: &mut Vec<Key>, key: Key) {
    keys.retain(|k| k.name != key.name);
    insert_in_row(keys, key);
}

/// Puts `key` into its row, before the first key to its right.
fn insert_in_row(keys: &mut Vec<Key>, key: Key) {
    let at = keys
        .iter()
        .position(|k| (k.row, k.col) > (key.row, key.col))
        .unwrap_or(keys.len());
    keys.insert(at, key);
}

/// Candela's zones for a model and, for every LED in their order, the LED number
/// of section 4 it is in the frame.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Map {
    pub zones: Vec<ZoneInfo>,
    pub leds: Vec<u16>,
}

/// The zones of `model` with the keys of `family` (ignored by the Magma family,
/// whose zones don't depend on the layout).
pub(super) fn map(model: &Model, family: Family) -> Map {
    match model.lighting {
        Lighting::Zones { .. } => {
            // Zone 0 at the left edge; LED n of the frame is zone n (section 9).
            let mut zone = ZoneInfo::new("Keyboard", 5, ZoneLayout::Linear);
            zone.led_names = (1..=5).map(|i| format!("Zone {i}")).collect();
            Map {
                zones: vec![zone],
                leds: (0..5).collect(),
            }
        }
        Lighting::Keys(board) => {
            let keys = keys(board, family);
            let (width, height) = board.grid();
            let mut zones = vec![grid_zone("Keys", width, height, &keys, |k| k.name.to_string())];
            let mut leds: Vec<u16> = keys.iter().map(|k| k.led).collect();
            if board == Board::VulcanIIMax {
                // Second LEDs at their keys' cells, which follow the layout.
                let second: Vec<Key> = MAX_SECOND
                    .iter()
                    .filter_map(|&(name, led)| keys.iter().find(|k| k.name == name).map(|k| Key { led, ..*k }))
                    .collect();
                zones.push(grid_zone("Second LEDs", width, height, &second, |k| format!("{} 2", k.name)));
                leds.extend(second.iter().map(|k| k.led));
                let mut palm = ZoneInfo::new("Palm rest", MAX_PALM_REST.len(), ZoneLayout::Linear);
                palm.led_names = (1..=MAX_PALM_REST.len()).map(|i| format!("Palm rest {i}")).collect();
                zones.push(palm);
                leds.extend_from_slice(MAX_PALM_REST);
            }
            Map { zones, leds }
        }
    }
}

/// A matrix zone with `keys` at their cells.
pub(super) fn grid_zone(name: &str, width: u8, height: u8, keys: &[Key], label: impl Fn(&Key) -> String) -> ZoneInfo {
    let mut map = vec![None; usize::from(width) * usize::from(height)];
    for (i, key) in keys.iter().enumerate() {
        map[usize::from(key.row) * usize::from(width) + usize::from(key.col)] = Some(i as u16);
    }
    let mut zone = ZoneInfo::new(
        name,
        keys.len(),
        ZoneLayout::Matrix {
            width: u16::from(width),
            height: u16::from(height),
            map,
        },
    );
    zone.led_names = keys.iter().map(label).collect();
    zone
}

/// Every LED number section 9 names for `model`, in any of its layouts: what a
/// frame may light (the gate's list).
pub(super) fn all_leds(model: &Model) -> Vec<u16> {
    let mut leds: Vec<u16> = match model.lighting {
        Lighting::Zones { .. } => (0..5).collect(),
        Lighting::Keys(board) => board
            .families()
            .iter()
            .flat_map(|&family| map(model, family).leds)
            .collect(),
    };
    leds.sort_unstable();
    leds.dedup();
    leds
}

/// Which keys each of the Magma's zones covers, roughly (section 9 calls its table
/// an estimate from the geometry): for the capabilities' notes.
pub(super) const MAGMA_ZONES: &str = "Its five zones, from left to right, cover roughly: \
    1, Esc to F3, ` to 3, Tab to E, Caps Lock to D, left Shift to X and the left Ctrl, Win and Alt; \
    2, F4 to F7, 5 to 8, R to U, F to J, C to M and most of the space bar; \
    3, F8 to F11, 9 to =, O to ], K to ', comma to slash, right Alt, Fn and Menu; \
    4, F12 to Pause, Backspace, Insert to Page Down, backslash, Enter, right Ctrl and the arrows; \
    5, the number pad. Each zone is lit by two LEDs under a diffuser, so neighbours blend.";

/// The Magma Mini's: five equal strips from left to right (section 9).
pub(super) const MAGMA_MINI_ZONES: &str = "Its five zones are five equal strips from left to right; \
    each is lit by two LEDs under a diffuser, so neighbours blend.";
