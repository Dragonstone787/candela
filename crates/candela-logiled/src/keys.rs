//! Logitech's ways of naming a key, and the cell of the same key on the 6 × 22
//! keyboard grid the service takes (Razer's; `razer_key` in candela-core has its
//! keys, which a test here compares).

use crate::wire::{KEYBOARD_COLS, KEYBOARD_ROWS};

/// Cells of the service's keyboard grid.
pub(crate) const CELLS: usize = KEYBOARD_ROWS * KEYBOARD_COLS;
/// Logitech's bitmap: 6 rows of 21 cells, 4 bytes each.
pub(crate) const BITMAP_COLS: usize = 21;
pub(crate) const BITMAP_CELLS: usize = 6 * BITMAP_COLS;

/// A key without a cell in the bitmap.
const NO_CELL: u8 = 0xFF;

pub(crate) struct Key {
    /// Logitech's key name number (0: it has none).
    pub name: i32,
    /// Its usage on the USB HID keyboard page (0: it has none).
    pub hid: u8,
    /// Its cell in the bitmap.
    pub bitmap: u8,
    /// Its cell on the keyboard grid, row by row.
    pub cell: u8,
}

const fn key(name: i32, hid: u8, bitmap: u8, row: u8, col: u8) -> Key {
    Key { name, hid, bitmap, cell: row * KEYBOARD_COLS as u8 + col }
}

/// Every key. The macro keys G1 to G5 light the grid's macro column; G6 to G9 and the
/// badge have no counterpart and aren't here.
pub(crate) const KEYS: [Key; 112] = [
    key(0x01, 0x29, 0, 0, 1), // Esc
    key(0x3B, 0x3A, 1, 0, 3), // F1
    key(0x3C, 0x3B, 2, 0, 4), // F2
    key(0x3D, 0x3C, 3, 0, 5), // F3
    key(0x3E, 0x3D, 4, 0, 6), // F4
    key(0x3F, 0x3E, 5, 0, 7), // F5
    key(0x40, 0x3F, 6, 0, 8), // F6
    key(0x41, 0x40, 7, 0, 9), // F7
    key(0x42, 0x41, 8, 0, 10), // F8
    key(0x43, 0x42, 9, 0, 11), // F9
    key(0x44, 0x43, 10, 0, 12), // F10
    key(0x57, 0x44, 11, 0, 13), // F11
    key(0x58, 0x45, 12, 0, 14), // F12
    key(0x137, 0x46, 13, 0, 15), // Print Screen
    key(0x46, 0x47, 14, 0, 16), // Scroll Lock
    key(0x145, 0x48, 15, 0, 17), // Pause
    key(0x29, 0x35, 21, 1, 1), // `
    key(0x02, 0x1E, 22, 1, 2), // 1
    key(0x03, 0x1F, 23, 1, 3), // 2
    key(0x04, 0x20, 24, 1, 4), // 3
    key(0x05, 0x21, 25, 1, 5), // 4
    key(0x06, 0x22, 26, 1, 6), // 5
    key(0x07, 0x23, 27, 1, 7), // 6
    key(0x08, 0x24, 28, 1, 8), // 7
    key(0x09, 0x25, 29, 1, 9), // 8
    key(0x0A, 0x26, 30, 1, 10), // 9
    key(0x0B, 0x27, 31, 1, 11), // 0
    key(0x0C, 0x2D, 32, 1, 12), // -
    key(0x0D, 0x2E, 33, 1, 13), // =
    key(0x0E, 0x2A, 34, 1, 14), // Backspace
    key(0x152, 0x49, 35, 1, 15), // Insert
    key(0x147, 0x4A, 36, 1, 16), // Home
    key(0x149, 0x4B, 37, 1, 17), // Page Up
    key(0x45, 0x53, 38, 1, 18), // Num Lock
    key(0x135, 0x54, 39, 1, 19), // KP /
    key(0x37, 0x55, 40, 1, 20), // KP *
    key(0x4A, 0x56, 41, 1, 21), // KP -
    key(0x0F, 0x2B, 42, 2, 1), // Tab
    key(0x10, 0x14, 43, 2, 2), // Q
    key(0x11, 0x1A, 44, 2, 3), // W
    key(0x12, 0x08, 45, 2, 4), // E
    key(0x13, 0x15, 46, 2, 5), // R
    key(0x14, 0x17, 47, 2, 6), // T
    key(0x15, 0x1C, 48, 2, 7), // Y
    key(0x16, 0x18, 49, 2, 8), // U
    key(0x17, 0x0C, 50, 2, 9), // I
    key(0x18, 0x12, 51, 2, 10), // O
    key(0x19, 0x13, 52, 2, 11), // P
    key(0x1A, 0x2F, 53, 2, 12), // [
    key(0x1B, 0x30, 54, 2, 13), // ]
    key(0x2B, 0x31, 55, 2, 14), // \
    key(0x153, 0x4C, 56, 2, 15), // Delete
    key(0x14F, 0x4D, 57, 2, 16), // End
    key(0x151, 0x4E, 58, 2, 17), // Page Down
    key(0x47, 0x5F, 59, 2, 18), // KP 7
    key(0x48, 0x60, 60, 2, 19), // KP 8
    key(0x49, 0x61, 61, 2, 20), // KP 9
    key(0x4E, 0x57, 62, 2, 21), // KP +
    key(0x3A, 0x39, 63, 3, 1), // Caps Lock
    key(0x1E, 0x04, 64, 3, 2), // A
    key(0x1F, 0x16, 65, 3, 3), // S
    key(0x20, 0x07, 66, 3, 4), // D
    key(0x21, 0x09, 67, 3, 5), // F
    key(0x22, 0x0A, 68, 3, 6), // G
    key(0x23, 0x0B, 69, 3, 7), // H
    key(0x24, 0x0D, 70, 3, 8), // J
    key(0x25, 0x0E, 71, 3, 9), // K
    key(0x26, 0x0F, 72, 3, 10), // L
    key(0x27, 0x33, 73, 3, 11), // ;
    key(0x28, 0x34, 74, 3, 12), // '
    key(0x00, 0x32, 75, 3, 13), // # (ISO)
    key(0x1C, 0x28, 76, 3, 14), // Enter
    key(0x4B, 0x5C, 80, 3, 18), // KP 4
    key(0x4C, 0x5D, 81, 3, 19), // KP 5
    key(0x4D, 0x5E, 82, 3, 20), // KP 6
    key(0x2A, 0xE1, 84, 4, 1), // Left Shift
    key(0x00, 0x64, 85, 4, 2), // \ (ISO)
    key(0x2C, 0x1D, 86, 4, 3), // Z
    key(0x2D, 0x1B, 87, 4, 4), // X
    key(0x2E, 0x06, 88, 4, 5), // C
    key(0x2F, 0x19, 89, 4, 6), // V
    key(0x30, 0x05, 90, 4, 7), // B
    key(0x31, 0x11, 91, 4, 8), // N
    key(0x32, 0x10, 92, 4, 9), // M
    key(0x33, 0x36, 93, 4, 10), // ,
    key(0x34, 0x37, 94, 4, 11), // .
    key(0x35, 0x38, 95, 4, 12), // /
    key(0x36, 0xE5, 97, 4, 14), // Right Shift
    key(0x148, 0x52, 99, 4, 16), // Up
    key(0x4F, 0x59, 101, 4, 18), // KP 1
    key(0x50, 0x5A, 102, 4, 19), // KP 2
    key(0x51, 0x5B, 103, 4, 20), // KP 3
    key(0x11C, 0x58, 104, 4, 21), // KP Enter
    key(0x1D, 0xE0, 105, 5, 1), // Left Ctrl
    key(0x15B, 0xE3, 106, 5, 2), // Left Win
    key(0x38, 0xE2, 107, 5, 3), // Left Alt
    key(0x39, 0x2C, 110, 5, 7), // Space
    key(0x138, 0xE6, 116, 5, 11), // Right Alt
    key(0x15D, 0x65, 118, 5, 13), // Menu
    key(0x15C, 0xE7, 117, 5, 13), // Right Win
    key(0x11D, 0xE4, 119, 5, 14), // Right Ctrl
    key(0x14B, 0x50, 120, 5, 15), // Left
    key(0x150, 0x51, 121, 5, 16), // Down
    key(0x14D, 0x4F, 122, 5, 17), // Right
    key(0x52, 0x62, 123, 5, 19), // KP 0
    key(0x53, 0x63, 124, 5, 20), // KP .
    key(0xFFF1, 0x00, NO_CELL, 1, 0), // G1
    key(0xFFF2, 0x00, NO_CELL, 2, 0), // G2
    key(0xFFF3, 0x00, NO_CELL, 3, 0), // G3
    key(0xFFF4, 0x00, NO_CELL, 4, 0), // G4
    key(0xFFF5, 0x00, NO_CELL, 5, 0), // G5
    key(0xFFFF1, 0x00, NO_CELL, 0, 20), // Logo
];

/// The grid cell of a key name number.
pub(crate) fn by_name(name: i32) -> Option<usize> {
    find(|k| k.name != 0 && k.name == name)
}

/// The grid cell of a scan code. Takes both forms games may use (which they do is
/// unverified): a key name number, and DirectInput's code, which marks the extended
/// keys with 0x80 instead of 0x100.
pub(crate) fn by_scan_code(code: i32) -> Option<usize> {
    by_name(match code {
        0x80..=0xFF => code - 0x80 + 0x100,
        1..=0x1FF => code,
        _ => return None,
    })
}

/// The grid cell of a USB HID keyboard usage.
pub(crate) fn by_hid_code(code: i32) -> Option<usize> {
    find(|k| k.hid != 0 && i32::from(k.hid) == code)
}

fn find(is: impl Fn(&Key) -> bool) -> Option<usize> {
    KEYS.iter().find(|k| is(k)).map(|k| k.cell as usize)
}

/// The bitmap cell each cell of the keyboard grid shows, `NO_CELL` for none.
///
/// A key takes its own cell. The grid has a macro column on the left that the bitmap
/// lacks, so most keys sit one column further right than in the bitmap; the function
/// keys and the right half of the bottom row don't quite. Cells without a key, which
/// the service gives to LEDs it finds by position, take the cell one column to the
/// left, and the macro column none.
static FROM_BITMAP: [u8; CELLS] = {
    let mut out = [NO_CELL; CELLS];
    let mut cell = 0;
    while cell < CELLS {
        if cell % KEYBOARD_COLS > 0 {
            out[cell] = (cell / KEYBOARD_COLS * BITMAP_COLS + cell % KEYBOARD_COLS - 1) as u8;
        }
        // The first key of the table wins where two share a grid cell (Menu and the
        // right Windows key).
        let mut i = 0;
        while i < KEYS.len() {
            if KEYS[i].cell as usize == cell && KEYS[i].bitmap != NO_CELL {
                out[cell] = KEYS[i].bitmap;
                break;
            }
            i += 1;
        }
        cell += 1;
    }
    out
};

/// The bitmap cell that cell `cell` of the keyboard grid shows.
pub(crate) fn bitmap_cell(cell: usize) -> Option<usize> {
    let b = FROM_BITMAP[cell];
    (b != NO_CELL).then_some(b as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each key's label, for the engine's table.
    const LABELS: [&str; KEYS.len()] = [
        "Esc",
        "F1",
        "F2",
        "F3",
        "F4",
        "F5",
        "F6",
        "F7",
        "F8",
        "F9",
        "F10",
        "F11",
        "F12",
        "Print Screen",
        "Scroll Lock",
        "Pause",
        "`",
        "1",
        "2",
        "3",
        "4",
        "5",
        "6",
        "7",
        "8",
        "9",
        "0",
        "-",
        "=",
        "Backspace",
        "Insert",
        "Home",
        "Page Up",
        "Num Lock",
        "KP /",
        "KP *",
        "KP -",
        "Tab",
        "Q",
        "W",
        "E",
        "R",
        "T",
        "Y",
        "U",
        "I",
        "O",
        "P",
        "[",
        "]",
        "\\",
        "Delete",
        "End",
        "Page Down",
        "KP 7",
        "KP 8",
        "KP 9",
        "KP +",
        "Caps Lock",
        "A",
        "S",
        "D",
        "F",
        "G",
        "H",
        "J",
        "K",
        "L",
        ";",
        "'",
        "# (ISO)",
        "Enter",
        "KP 4",
        "KP 5",
        "KP 6",
        "Left Shift",
        "\\ (ISO)",
        "Z",
        "X",
        "C",
        "V",
        "B",
        "N",
        "M",
        ",",
        ".",
        "/",
        "Right Shift",
        "Up",
        "KP 1",
        "KP 2",
        "KP 3",
        "KP Enter",
        "Left Ctrl",
        "Left Win",
        "Left Alt",
        "Space",
        "Right Alt",
        "Menu",
        "Right Win",
        "Right Ctrl",
        "Left",
        "Down",
        "Right",
        "KP 0",
        "KP .",
        "G1",
        "G2",
        "G3",
        "G4",
        "G5",
        "Logo",
    ];

    #[test]
    fn keys_sit_where_the_engine_has_them() {
        for (key, label) in KEYS.iter().zip(LABELS) {
            let cell = (key.cell / KEYBOARD_COLS as u8, key.cell % KEYBOARD_COLS as u8);
            if (0xFFF1..=0xFFF9).contains(&key.name) {
                assert_eq!(cell.1, 0, "{label}: the macro column");
            } else {
                assert_eq!(candela_core::chroma::razer_key(label), Some(cell), "{label}");
            }
        }
    }

    #[test]
    fn numbers_name_the_right_keys() {
        let cell = |row: usize, col: usize| Some(row * KEYBOARD_COLS + col);
        // The header's numbers, not the manual's list.
        assert_eq!(by_name(0x145), cell(0, 17), "Pause");
        assert_eq!(by_name(0x45), cell(1, 18), "Num Lock");
        assert_eq!(by_name(0x11), cell(2, 3), "W");
        for none in [0, -1, 0x54, 0xFFF6, 0xFFFF2, i32::MAX, i32::MIN] {
            assert_eq!(by_name(none), None, "{none:#x}");
        }
        assert_eq!(by_scan_code(0x1F), cell(3, 3), "S");
        assert_eq!(by_scan_code(0xC5), cell(0, 17), "Pause");
        assert_eq!(by_scan_code(0x9C), by_name(0x11C), "keypad Enter");
        assert_eq!(by_scan_code(0x11C), by_name(0x11C), "the other form");
        assert_eq!(by_scan_code(0xFFF1), None);
        assert_eq!(by_scan_code(0), None);
        assert_eq!(by_hid_code(0x04), cell(3, 2), "A");
        assert_eq!(by_hid_code(0xE0), cell(5, 1), "left Control");
        assert_eq!(by_hid_code(0x64), cell(4, 2), "the ISO key");
        assert_eq!(by_hid_code(0), None);
        assert_eq!(by_hid_code(0x104), None);
    }

    #[test]
    fn every_number_is_one_key() {
        for (i, a) in KEYS.iter().enumerate() {
            for b in &KEYS[..i] {
                assert!(a.name == 0 || a.name != b.name);
                assert!(a.hid == 0 || a.hid != b.hid);
                assert!(a.bitmap == NO_CELL || a.bitmap != b.bitmap);
            }
        }
        assert_eq!(KEYS.iter().filter(|k| k.bitmap != NO_CELL).count(), 104 + 2, "a US keyboard and the ISO keys");
    }

    #[test]
    fn the_bitmap_lands_on_the_keys() {
        for (at, cell) in [(0, 1), (1, 3), (21, 23), (42, 45), (76, 80), (84, 89), (99, 104), (110, 117), (124, 130)] {
            assert_eq!(bitmap_cell(cell), Some(at));
        }
        assert!((0..6).all(|row| bitmap_cell(row * KEYBOARD_COLS).is_none()), "no macro column");
        assert_eq!(bitmap_cell(5 * KEYBOARD_COLS + 6), Some(110), "beside the space bar's middle");
        assert!((0..CELLS).filter_map(bitmap_cell).all(|b| b < BITMAP_CELLS));
    }
}
