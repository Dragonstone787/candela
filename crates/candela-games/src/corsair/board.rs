//! The devices Candela reports to a game, their LEDs in Corsair's numbering, and the
//! cells of the service's grids those LEDs light.
//!
//! A keyboard, a mouse and a mouse mat: what games written for this SDK light. The mat
//! also gives the colour of everything else (fans, RAM, strips). A lighting controller
//! would fit those better, but how its channels are described to a game is unknown.

use candela_core::{ChromaDevice, ChromaFrame, ChromaGrid, Rgb};
use candela_core::chroma::razer_key;
use std::collections::HashMap;
use std::sync::LazyLock;

/// A device Candela reports; its number in the list is its place in [`Device::ALL`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Device {
    Keyboard,
    Mouse,
    MouseMat,
}

/// An LED's rectangle in millimetres, from the top left corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub top: u16,
    pub left: u16,
    pub height: u16,
    pub width: u16,
}

/// Corsair's ids of the mouse's LEDs, zones 1 to 4.
const MOUSE_LEDS: std::ops::RangeInclusive<u16> = 148..=151;
/// Corsair's ids of the mat's LEDs, zones 1 to 15.
const MAT_LEDS: std::ops::RangeInclusive<u16> = 155..=169;
/// Side of a zone of the mouse and the mat, which lie in a row.
const ZONE_MM: u16 = 10;
/// From one key to the next.
const KEY_MM: u16 = 19;

const KEY_ROWS: usize = 6;
const KEY_COLS: usize = 22;
const MOUSE_ROWS: usize = 9;
const MOUSE_COLS: usize = 7;

/// The keyboard: Corsair's id of each key, its name as `razer_key` takes it, its left
/// and top edge and its width in quarters of a key. One board with the keys of American
/// and of European ones, so that whichever the user has gets all its colours. The media
/// keys light the cells above the number pad, where Corsair's keyboards have them. Right
/// Win comes before Menu, which wins the cell they share.
const KEYS: &[(u16, &str, u16, u16, u16)] = &[
    (1, "Esc", 6, 0, 4),
    (2, "F1", 14, 0, 4),
    (3, "F2", 18, 0, 4),
    (4, "F3", 22, 0, 4),
    (5, "F4", 26, 0, 4),
    (6, "F5", 32, 0, 4),
    (7, "F6", 36, 0, 4),
    (8, "F7", 40, 0, 4),
    (9, "F8", 44, 0, 4),
    (10, "F9", 50, 0, 4),
    (11, "F10", 54, 0, 4),
    (12, "F11", 58, 0, 4),
    (73, "F12", 62, 0, 4),
    (74, "Print Screen", 67, 0, 4),
    (75, "Scroll Lock", 71, 0, 4),
    (76, "Pause", 75, 0, 4),
    (99, "F13", 80, 0, 4),
    (100, "F14", 84, 0, 4),
    (101, "F15", 88, 0, 4),
    (102, "F16", 92, 0, 4),
    (121, "G1", 0, 6, 4),
    (13, "`", 6, 6, 4),
    (14, "1", 10, 6, 4),
    (15, "2", 14, 6, 4),
    (16, "3", 18, 6, 4),
    (17, "4", 22, 6, 4),
    (18, "5", 26, 6, 4),
    (19, "6", 30, 6, 4),
    (20, "7", 34, 6, 4),
    (21, "8", 38, 6, 4),
    (22, "9", 42, 6, 4),
    (23, "0", 46, 6, 4),
    (24, "-", 50, 6, 4),
    (85, "=", 54, 6, 4),
    (87, "Backspace", 58, 6, 8),
    (77, "Insert", 67, 6, 4),
    (78, "Home", 71, 6, 4),
    (79, "Page Up", 75, 6, 4),
    (103, "Num Lock", 80, 6, 4),
    (104, "KP /", 84, 6, 4),
    (105, "KP *", 88, 6, 4),
    (106, "KP -", 92, 6, 4),
    (122, "G2", 0, 10, 4),
    (25, "Tab", 6, 10, 6),
    (26, "Q", 12, 10, 4),
    (27, "W", 16, 10, 4),
    (28, "E", 20, 10, 4),
    (29, "R", 24, 10, 4),
    (30, "T", 28, 10, 4),
    (31, "Y", 32, 10, 4),
    (32, "U", 36, 10, 4),
    (33, "I", 40, 10, 4),
    (34, "O", 44, 10, 4),
    (35, "P", 48, 10, 4),
    (36, "[", 52, 10, 4),
    (80, "]", 56, 10, 4),
    (81, "\\", 60, 10, 6),
    (88, "Delete", 67, 10, 4),
    (89, "End", 71, 10, 4),
    (90, "Page Down", 75, 10, 4),
    (109, "KP 7", 80, 10, 4),
    (110, "KP 8", 84, 10, 4),
    (111, "KP 9", 88, 10, 4),
    (107, "KP +", 92, 10, 4),
    (123, "G3", 0, 14, 4),
    (37, "Caps Lock", 6, 14, 7),
    (38, "A", 13, 14, 4),
    (39, "S", 17, 14, 4),
    (40, "D", 21, 14, 4),
    (41, "F", 25, 14, 4),
    (42, "G", 29, 14, 4),
    (43, "H", 33, 14, 4),
    (44, "J", 37, 14, 4),
    (45, "K", 41, 14, 4),
    (46, "L", 45, 14, 4),
    (47, ";", 49, 14, 4),
    (48, "'", 53, 14, 4),
    (82, "# (ISO)", 57, 14, 4),
    (83, "Enter", 61, 14, 5),
    (113, "KP 4", 80, 14, 4),
    (114, "KP 5", 84, 14, 4),
    (115, "KP 6", 88, 14, 4),
    (124, "G4", 0, 18, 4),
    (49, "Left Shift", 6, 18, 5),
    (50, "\\ (ISO)", 11, 18, 4),
    (51, "Z", 15, 18, 4),
    (52, "X", 19, 18, 4),
    (53, "C", 23, 18, 4),
    (54, "V", 27, 18, 4),
    (55, "B", 31, 18, 4),
    (56, "N", 35, 18, 4),
    (57, "M", 39, 18, 4),
    (58, ",", 43, 18, 4),
    (59, ".", 47, 18, 4),
    (60, "/", 51, 18, 4),
    (91, "Right Shift", 55, 18, 11),
    (93, "Up", 71, 18, 4),
    (116, "KP 1", 80, 18, 4),
    (117, "KP 2", 84, 18, 4),
    (118, "KP 3", 88, 18, 4),
    (108, "KP Enter", 92, 18, 4),
    (125, "G5", 0, 22, 4),
    (61, "Left Ctrl", 6, 22, 5),
    (62, "Left Win", 11, 22, 5),
    (63, "Left Alt", 16, 22, 5),
    (65, "Space", 21, 22, 25),
    (68, "Right Alt", 46, 22, 4),
    (147, "Fn", 50, 22, 4),
    (69, "Right Win", 54, 22, 4),
    (70, "Menu", 58, 22, 4),
    (92, "Right Ctrl", 62, 22, 4),
    (94, "Left", 67, 22, 4),
    (95, "Down", 71, 22, 4),
    (96, "Right", 75, 22, 4),
    (119, "KP 0", 80, 22, 8),
    (120, "KP .", 88, 22, 4),
];

struct Key {
    id: u16,
    place: Place,
    /// Its cell on the keyboard grid, row by row.
    cell: usize,
}

static BOARD: LazyLock<Vec<Key>> = LazyLock::new(|| {
    let mm = |quarters: u16| quarters * KEY_MM / 4;
    let key = |&(id, name, x, y, w): &(u16, &str, u16, u16, u16)| {
        let (row, col) = razer_key(name).or_else(|| macro_key(name))?;
        let place = Place { top: mm(y), left: mm(x), height: KEY_MM - 1, width: mm(w) - 1 };
        Some(Key { id, place, cell: usize::from(row) * KEY_COLS + usize::from(col) })
    };
    KEYS.iter().filter_map(key).collect()
});

/// G1 to G5 light the grid's macro column.
fn macro_key(name: &str) -> Option<(u8, u8)> {
    Some((name.strip_prefix('G')?.parse().ok()?, 0))
}

impl Device {
    pub const ALL: [Device; 3] = [Device::Keyboard, Device::Mouse, Device::MouseMat];

    /// The device at `index` of the list a game is told.
    pub fn at(index: usize) -> Option<Self> {
        Self::ALL.get(index).copied()
    }

    /// The device that has LED `id`.
    pub fn with_led(id: u16) -> Option<Self> {
        if MOUSE_LEDS.contains(&id) {
            return Some(Device::Mouse);
        }
        if MAT_LEDS.contains(&id) {
            return Some(Device::MouseMat);
        }
        BOARD.iter().any(|k| k.id == id).then_some(Device::Keyboard)
    }

    /// Its LEDs: id and place.
    pub fn leds(self) -> Vec<(u16, Place)> {
        let row = |ids: std::ops::RangeInclusive<u16>| -> Vec<(u16, Place)> {
            let place = |i: u16| Place { top: 0, left: i * ZONE_MM, height: ZONE_MM, width: ZONE_MM };
            ids.zip(0..).map(|(id, i)| (id, place(i))).collect()
        };
        match self {
            Device::Keyboard => BOARD.iter().map(|k| (k.id, k.place)).collect(),
            Device::Mouse => row(MOUSE_LEDS),
            Device::MouseMat => row(MAT_LEDS),
        }
    }

    /// Corsair's number for the kind of device (as in versions 1 to 3 of the SDK;
    /// version 4 swaps the first two).
    pub(super) fn type_number(self) -> u8 {
        match self {
            Device::Keyboard => 2,
            Device::Mouse => 1,
            Device::MouseMat => 4,
        }
    }

    pub(super) fn model(self) -> &'static str {
        match self {
            Device::Keyboard => "Candela Keyboard",
            Device::Mouse => "Candela Mouse",
            Device::MouseMat => "Candela Mouse Mat",
        }
    }

    pub(super) fn id(self) -> &'static str {
        match self {
            Device::Keyboard => "candela-keyboard-0",
            Device::Mouse => "candela-mouse-0",
            Device::MouseMat => "candela-mousemat-0",
        }
    }

    /// Its physical and logical layout numbers. A mouse's say how many zones it has.
    pub(super) fn layouts(self, keyboard: &KeyboardLayout) -> (u8, u8) {
        match self {
            Device::Keyboard => (keyboard.physical, keyboard.logical),
            Device::Mouse => (5 + MOUSE_LEDS.count() as u8, 0),
            Device::MouseMat => (0, 0),
        }
    }

    /// The grids that show this device's colours; `None` for a grid without any.
    pub(super) fn grids(self, colors: &HashMap<u16, Rgb>) -> Vec<(ChromaDevice, Option<ChromaGrid>)> {
        match self {
            Device::Keyboard => vec![(ChromaDevice::Keyboard, keyboard_grid(colors))],
            Device::Mouse => vec![(ChromaDevice::Mouse, mouse_grid(colors))],
            Device::MouseMat => {
                let mat = mat_grid(colors);
                let link = mat.as_ref().map(link_grid);
                vec![(ChromaDevice::Mousepad, mat), (ChromaDevice::ChromaLink, link)]
            }
        }
    }
}

/// Keys the game hasn't set are black.
fn keyboard_grid(colors: &HashMap<u16, Rgb>) -> Option<ChromaGrid> {
    let mut cells = [Rgb::BLACK; KEY_ROWS * KEY_COLS];
    let mut is_key = [false; KEY_ROWS * KEY_COLS];
    let mut any = false;
    for key in BOARD.iter() {
        is_key[key.cell] = true;
        if let Some(c) = colors.get(&key.id) {
            cells[key.cell] = *c;
            any = true;
        }
    }
    // The service gives cells without a key to LEDs it finds by position (beside a
    // space bar's middle, say): they show the key on their left. The first column is
    // for macro keys only.
    for i in 0..cells.len() {
        if !is_key[i] && i % KEY_COLS > 1 {
            cells[i] = cells[i - 1];
        }
    }
    any.then(|| ChromaGrid::new(KEY_ROWS as u8, KEY_COLS as u8, cells.to_vec()))
}

/// Which of the mouse's zones (0 to 3) lights a cell of the mouse grid: the logo, the
/// wheel, the middle, the two sides. Unverified: Corsair's documentation doesn't say
/// where a mouse has which zone.
fn mouse_zone(row: usize, col: usize) -> u16 {
    match (row, col) {
        (_, 0 | 6) => 3,
        (0..=3, _) => 1,
        (4..=5, _) => 2,
        _ => 0,
    }
}

/// Zones the game hasn't set show the first one it has.
fn mouse_grid(colors: &HashMap<u16, Rgb>) -> Option<ChromaGrid> {
    let first = MOUSE_LEDS.into_iter().find_map(|id| colors.get(&id))?;
    let cell = |i: usize| {
        let id = MOUSE_LEDS.start() + mouse_zone(i / MOUSE_COLS, i % MOUSE_COLS);
        *colors.get(&id).unwrap_or(first)
    };
    let cells = (0..MOUSE_ROWS * MOUSE_COLS).map(cell).collect();
    Some(ChromaGrid::new(MOUSE_ROWS as u8, MOUSE_COLS as u8, cells))
}

/// The mat's zones in order. That zone 1 is at the same end as on Razer's mats is
/// unverified.
fn mat_grid(colors: &HashMap<u16, Rgb>) -> Option<ChromaGrid> {
    let zones: Vec<_> = MAT_LEDS.map(|id| colors.get(&id).copied()).collect();
    zones.iter().any(Option::is_some).then(|| {
        let cells = zones.into_iter().map(Option::unwrap_or_default).collect();
        ChromaGrid::new(1, MAT_LEDS.count() as u8, cells)
    })
}

/// The colours for everything else: the mat's main colour, then those of its quarters.
fn link_grid(mat: &ChromaGrid) -> ChromaGrid {
    let cells = mat.cells();
    let quarter = cells.len().div_ceil(4);
    let link = std::iter::once(cells).chain(cells.chunks(quarter)).map(main_color).collect();
    ChromaGrid::new(1, 5, link)
}

/// The colour the engine would take from these LEDs for a device of no kind.
fn main_color(cells: &[Rgb]) -> Rgb {
    let mut frame = ChromaFrame::default();
    frame.set(ChromaDevice::Mousepad, Some(ChromaGrid::new(1, cells.len() as u8, cells.to_vec())));
    frame.ambient().unwrap_or_default()
}

/// The user's keyboard as a game hears of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyboardLayout {
    /// Corsair's number for its shape.
    physical: u8,
    /// Corsair's number for its language.
    logical: u8,
    /// The LED of the key that types each letter, A to Z.
    letters: [u16; 26],
}

/// The keyboard's shapes in Corsair's numbers.
const US: u8 = 1;
const UK: u8 = 2;
const BR: u8 = 3;
const JP: u8 = 4;
const KR: u8 = 5;

impl Default for KeyboardLayout {
    /// An American keyboard.
    fn default() -> Self {
        let id = |letter: u8| {
            let name = char::from(letter).to_string();
            KEYS.iter().find(|k| k.1 == name).map_or(0, |k| k.0)
        };
        Self { physical: US, logical: 2, letters: std::array::from_fn(|i| id(b'A' + i as u8)) }
    }
}

impl KeyboardLayout {
    /// The usual keyboard of a Windows input language (a `LANGID`). The letters are
    /// where an American one has them until [`KeyboardLayout::set_letter`].
    pub fn of_language(language: u16) -> Self {
        let (physical, logical) = match (language & 0x3FF, language) {
            (_, 0x0809 | 0x1809) => (UK, 4),
            (0x09, _) | (_, 0x0C0C) => (US, 2),
            (_, 0x0813 | 0x080C) => (UK, 5),
            (_, 0x0807 | 0x100C | 0x0810) => (UK, 7),
            (_, 0x0416) => (BR, 6),
            (_, 0x0404 | 0x0C04) => (US, 17),
            (_, 0x040A | 0x0C0A) => (UK, 10),
            (0x0A, _) => (UK, 18),
            (0x04, _) => (US, 8),
            (0x07, _) => (UK, 9),
            (0x0C, _) => (UK, 11),
            (0x10, _) => (UK, 12),
            (0x06 | 0x0B | 0x14 | 0x1D, _) => (UK, 13),
            (0x13, _) => (US, 1),
            (0x19, _) => (US, 14),
            (0x11, _) => (JP, 15),
            (0x12, _) => (KR, 16),
            _ => (UK, 3),
        };
        Self { physical, logical, ..Self::default() }
    }

    /// Which key types `letter` (`A` to `Z`), by its scan code. Anything else, and keys
    /// outside the letter block, change nothing.
    pub fn set_letter(&mut self, letter: char, scan_code: u32) {
        let id = match scan_code {
            0x10..=0x19 => 26 + scan_code - 0x10,
            0x1E..=0x28 => 38 + scan_code - 0x1E,
            0x2C..=0x32 => 51 + scan_code - 0x2C,
            0x33..=0x35 => 58 + scan_code - 0x33,
            _ => return,
        };
        if let Some(slot) = letter_index(letter).and_then(|i| self.letters.get_mut(i)) {
            *slot = id as u16;
        }
    }

    /// The LED of the key that types `letter`, 0 for none.
    pub(super) fn letter(&self, letter: char) -> u16 {
        letter_index(letter).and_then(|i| self.letters.get(i)).copied().unwrap_or(0)
    }
}

fn letter_index(letter: char) -> Option<usize> {
    let letter = letter.to_ascii_uppercase();
    letter.is_ascii_uppercase().then(|| letter as usize - 'A' as usize)
}
