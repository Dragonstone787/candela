//! Section 9: which cell of the 6 × 21 frame grid each key and LED is, per board
//! and layout; the G1 LED numbers (9.6); and the zone Candela shows.
//!
//! Keys are named as Candela's other keyboards name them, so that game lighting
//! finds them by name.

use super::models::Form;
use candela_core::{ZoneInfo, ZoneLayout};

/// The frame grid (section 4.3): 6 rows of 21 cells, whatever the board.
pub(super) const ROWS: usize = 6;
pub(super) const COLS: usize = 21;
pub(super) const CELLS: usize = ROWS * COLS;

/// A cell's index in a frame: row × 21 + column (sections 4.3 and 9.0).
pub(super) const fn cell(row: u8, col: u8) -> usize {
    row as usize * COLS + col as usize
}

/// The space bar's cell, and the cells beside it that the full-size boards don't
/// light (open question 10): Candela gives them the space bar's colour, the
/// description's guess, which does no harm where nothing is fitted.
pub(super) const SPACE: usize = cell(5, 6);
pub(super) const SPACE_SIDES: [usize; 4] = [cell(5, 4), cell(5, 5), cell(5, 7), cell(5, 8)];

/// A physical layout: what the configuration block reports (section 7), or what
/// the user chooses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Layout {
    Ansi,
    Iso,
    Jis,
    /// ANSI with a split space bar (60HE v2).
    AnsiSplit,
    /// ISO with a split space bar (60HE v2).
    IsoSplit,
}

impl Layout {
    /// From the layout code (section 7); `None` for any other value: unknown.
    pub fn from_code(code: u8) -> Option<Layout> {
        Some(match code {
            0 => Layout::Ansi,
            1 => Layout::Iso,
            2 => Layout::Jis,
            3 => Layout::AnsiSplit,
            4 => Layout::IsoSplit,
            _ => return None,
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            Layout::Ansi => "ANSI",
            Layout::Iso => "ISO",
            Layout::Jis => "JIS",
            Layout::AnsiSplit => "ANSI, split space bar",
            Layout::IsoSplit => "ISO, split space bar",
        }
    }

    /// The layouts a board can be set to.
    pub fn choices(split_space: bool) -> &'static [Layout] {
        const PLAIN: &[Layout] = &[Layout::Ansi, Layout::Iso, Layout::Jis];
        const ALL: &[Layout] = &[
            Layout::Ansi,
            Layout::Iso,
            Layout::Jis,
            Layout::AnsiSplit,
            Layout::IsoSplit,
        ];
        if split_space { ALL } else { PLAIN }
    }

    fn split(self) -> bool {
        matches!(self, Layout::AnsiSplit | Layout::IsoSplit)
    }
}

/// On which layouts a key is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum On {
    All,
    /// The backslash above Enter on full-size, tenkeyless and 60 % boards:
    /// presumably unused on ISO (open question 9), and unknown on JIS (11).
    Ansi,
    /// The ISO hash and backslash keys.
    Iso,
    /// The 80HE's four JIS keys.
    Jis,
}

/// A key or LED: its cell and Candela's name for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Key {
    pub row: u8,
    pub col: u8,
    pub name: &'static str,
    pub on: On,
}

impl Key {
    pub fn cell(&self) -> usize {
        cell(self.row, self.col)
    }
}

const F_KEYS: [&str; 12] = [
    "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12",
];
const DIGITS: [&str; 10] = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"];
const TOP_LETTERS: [&str; 10] = ["Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P"];
const HOME_LETTERS: [&str; 9] = ["A", "S", "D", "F", "G", "H", "J", "K", "L"];
const BOTTOM_LETTERS: [&str; 7] = ["Z", "X", "C", "V", "B", "N", "M"];

/// Builds a board's key list.
struct Board(Vec<Key>);

impl Board {
    fn key(&mut self, row: u8, col: u8, name: &'static str) {
        self.only(row, col, name, On::All);
    }

    fn only(&mut self, row: u8, col: u8, name: &'static str, on: On) {
        self.0.push(Key { row, col, name, on });
    }

    /// `names` in a row from column `col` on.
    fn run(&mut self, row: u8, col: u8, names: &[&'static str]) {
        for (i, name) in names.iter().enumerate() {
            self.key(row, col + i as u8, name);
        }
    }

    /// Columns 0 to 12 of the main block's rows 1 to 4, which every keyboard has
    /// in the same cells (sections 9.1, 9.3 and 9.4), apart from the 60 % boards'
    /// Esc in place of the grave key.
    fn main_block(&mut self, grave: &'static str) {
        self.key(1, 0, grave);
        self.run(1, 1, &DIGITS);
        self.run(1, 11, &["-", "="]);
        self.key(2, 0, "Tab");
        self.run(2, 1, &TOP_LETTERS);
        self.run(2, 11, &["[", "]"]);
        self.key(3, 0, "Caps Lock");
        self.run(3, 1, &HOME_LETTERS);
        self.run(3, 10, &[";", "'"]);
        self.only(3, 12, "#", On::Iso);
        self.key(4, 0, "Left Shift");
        self.only(4, 1, "\\ (ISO)", On::Iso);
        self.run(4, 2, &BOTTOM_LETTERS);
        self.run(4, 9, &[",", ".", "/"]);
    }
}

/// Every key and LED of a board, whatever its layout (section 9).
pub(super) fn board(form: Form) -> Vec<Key> {
    let mut b = Board(Vec::new());
    match form {
        Form::Full | Form::Tenkeyless => {
            // 9.1; the One (9.2) is its columns 0 to 16, with its Mode key where
            // the Two has Scroll Lock.
            b.key(0, 0, "Esc");
            b.run(0, 2, &F_KEYS);
            b.run(0, 14, &["Print", "Pause"]);
            b.main_block("`");
            b.key(1, 13, "Backspace");
            b.run(1, 14, &["Ins", "Home", "PgUp"]);
            b.only(2, 13, "\\", On::Ansi);
            b.run(2, 14, &["Del", "End", "PgDn"]);
            b.key(3, 13, "Enter");
            b.key(4, 13, "Right Shift");
            b.key(4, 15, "Up");
            b.run(5, 0, &["Left Ctrl", "Left Win", "Left Alt"]);
            b.key(5, 6, "Space");
            b.run(
                5,
                10,
                &[
                    "Right Alt",
                    "Right Win",
                    "Fn",
                    "Right Ctrl",
                    "Left",
                    "Down",
                    "Right",
                ],
            );
            if form == Form::Tenkeyless {
                b.key(0, 16, "Mode");
            } else {
                // Wooting's three extra keys and Mode, above the keypad.
                b.run(0, 16, &["Scroll Lock", "A1", "A2", "A3", "Mode"]);
                b.run(1, 17, &["NumLock", "KP /", "KP *", "KP -"]);
                b.run(2, 17, &["KP 7", "KP 8", "KP 9", "KP +"]);
                b.run(3, 17, &["KP 4", "KP 5", "KP 6"]);
                b.run(4, 17, &["KP 1", "KP 2", "KP 3", "KP Enter"]);
                b.run(5, 18, &["KP 0", "KP ."]);
            }
        }
        Form::Sixty => {
            // 9.3: frame rows 1 to 5; row 0 is unused.
            b.main_block("Esc");
            b.key(1, 13, "Backspace");
            b.only(2, 13, "\\", On::Ansi);
            b.key(3, 13, "Enter");
            b.key(4, 13, "Right Shift");
            b.run(5, 0, &["Left Ctrl", "Left Win", "Left Alt"]);
            // The four LEDs under the space bar: lamps of the space bar, named
            // the way Candela names a key's further lamps.
            b.run(5, 4, &["Space 2", "Space 3", "Space", "Space 4", "Space 5"]);
            b.run(5, 10, &["Right Alt", "Menu", "Right Ctrl", "Fn"]);
        }
        Form::Eighty => {
            // 9.4 (names from one source only; open questions 8 and 12).
            b.key(0, 0, "Esc");
            b.run(0, 1, &F_KEYS[..8]);
            b.run(0, 10, &F_KEYS[8..]);
            b.run(0, 14, &["Mode", "Print", "Pause"]);
            b.main_block("`");
            b.run(1, 14, &["Backspace", "Ins", "Home"]);
            // Not marked ANSI-only, unlike 9.1's and 9.3's: on every layout
            // (open question 21).
            b.run(2, 14, &["\\", "Del", "End"]);
            b.key(3, 14, "Enter");
            b.run(4, 14, &["Right Shift", "Up"]);
            b.run(5, 0, &["Left Ctrl", "Left Win", "Left Alt"]);
            b.run(5, 4, &["Space 2", "Space 3", "Space", "Space 4", "Space 5"]);
            b.run(5, 10, &["Right Alt", "Right Win", "Fn"]);
            b.run(5, 14, &["Left", "Down", "Right"]);
            // The JIS-only cells, named by where a JIS board has its keys: the
            // description's reading, not its sources'.
            b.only(1, 13, "Yen", On::Jis);
            b.only(4, 13, "Ro", On::Jis);
            b.only(5, 3, "Muhenkan", On::Jis);
            b.only(5, 9, "Henkan", On::Jis);
        }
        Form::Keypad => {
            // 9.5: the three keys, then the light bar around them (Candela's own
            // names; the sources number the bar differently, only the cells count).
            b.key(0, 0, "Top 1");
            b.key(0, 2, "Top 2");
            b.key(0, 4, "Top 3");
            b.key(0, 6, "Top 4");
            b.key(1, 0, "Left 1");
            b.key(2, 0, "Left 2");
            b.key(3, 0, "Left 3");
            b.key(1, 6, "Right 1");
            b.key(2, 6, "Right 2");
            b.key(3, 6, "Right 3");
            b.key(2, 1, "Key 1");
            b.key(2, 3, "Key 2");
            b.key(2, 5, "Key 3");
            b.run(4, 1, &["Bottom 1", "Bottom 2"]);
            b.run(4, 4, &["Bottom 3", "Bottom 4"]);
        }
    }
    let mut keys = b.0;
    keys.sort_by_key(Key::cell);
    keys
}

/// The keys and LEDs a board with this layout has, in frame order.
///
/// Cells the description leaves open stay dark: on a split space bar, the bottom
/// row between the Alt keys (open question 11); on JIS, the full-size, tenkeyless
/// and 60 % boards' cells that ANSI and ISO don't share, and their JIS keys
/// (question 11); on ISO, the backslash cell above Enter (question 9).
pub(super) fn keys(form: Form, layout: Layout) -> Vec<Key> {
    board(form)
        .into_iter()
        .filter(|k| form == Form::Keypad || shows(layout, k))
        .collect()
}

fn shows(layout: Layout, k: &Key) -> bool {
    if layout.split() && k.row == 5 && (3..=9).contains(&k.col) {
        return false;
    }
    match k.on {
        On::All => true,
        On::Ansi => matches!(layout, Layout::Ansi | Layout::AnsiSplit),
        On::Iso => matches!(layout, Layout::Iso | Layout::IsoSplit),
        On::Jis => layout == Layout::Jis,
    }
}

/// Every cell a board may light, whatever its layout, as bits by cell index: the
/// allow-list's limit for G2 and G3 frames. The full-size boards' cells beside
/// the space bar are among them (open question 10's guess).
pub(super) fn lit_cells(form: Form) -> u128 {
    let mut bits = board(form)
        .iter()
        .fold(0u128, |bits, k| bits | 1 << k.cell());
    if form == Form::Full {
        for c in SPACE_SIDES {
            bits |= 1 << c;
        }
    }
    bits
}

/// The part of the frame grid a board's zone shows: first row, rows, columns.
fn area(form: Form) -> (u8, u8, u8) {
    match form {
        Form::Full => (0, 6, 21),
        Form::Tenkeyless | Form::Eighty => (0, 6, 17),
        Form::Sixty => (1, 5, 14),
        Form::Keypad => (0, 5, 7),
    }
}

/// The zone: a matrix over the board's part of the grid, its LEDs in frame order.
pub(super) fn zone(form: Form, keys: &[Key]) -> ZoneInfo {
    let (top, height, width) = area(form);
    let mut map = vec![None; usize::from(width) * usize::from(height)];
    for (i, k) in keys.iter().enumerate() {
        let at = usize::from(k.row - top) * usize::from(width) + usize::from(k.col);
        map[at] = Some(i as u16);
    }
    let name = if form == Form::Keypad {
        "Lighting"
    } else {
        "Keys"
    };
    let mut zone = ZoneInfo::new(
        name,
        keys.len(),
        ZoneLayout::Matrix {
            width: u16::from(width),
            height: u16::from(height),
            map,
        },
    );
    zone.led_names = keys.iter().map(|k| k.name.to_string()).collect();
    zone
}

/// No LED in this cell (section 9.6's "–").
const NO: u8 = 0xFF;

/// Section 9.6: the G1 LED number of every cell, row by row.
#[rustfmt::skip]
pub(super) const G1_LEDS: [[u8; COLS]; ROWS] = [
    [0, NO, 11, 12, 23, 24, 36, 47, 85, 84, 49, 48, 59, 61, 73, 81, 80, 113, 114, 115, 116],
    [2, 1, 14, 13, 26, 25, 35, 38, 37, 87, 86, 95, 51, 63, 75, 72, 74, 96, 97, 98, 99],
    [3, 4, 15, 16, 27, 28, 39, 42, 40, 88, 89, 52, 53, 71, 76, 83, 77, 102, 103, 104, 100],
    [5, 6, 17, 18, 29, 30, 41, 46, 44, 90, 93, 54, 57, 65, NO, NO, NO, 105, 106, 107, NO],
    [9, 8, 19, 20, 31, 34, 32, 45, 43, 91, 92, 55, NO, 66, NO, 78, NO, 108, 109, 110, 101],
    [10, 22, 21, NO, NO, NO, 33, NO, NO, NO, 94, 58, 67, 68, 70, 79, 82, NO, 111, 112, NO],
];

/// The G1 LED number of a cell, if it has one.
pub(super) fn g1_led(cell: usize) -> Option<u8> {
    let n = G1_LEDS[cell / COLS][cell % COLS];
    (n != NO).then_some(n)
}

/// The two G1 LEDs without a cell, and the cell whose colour each gets (9.6, as
/// the SDK does it, so both layouts light up): 62, the ISO Enter, gets Enter's;
/// 7, the ISO left Shift, gets left Shift's.
pub(super) const G1_COPIES: [(u8, usize); 2] = [(62, cell(3, 13)), (7, cell(4, 0))];

/// The number of G1 LED numbers there are (0 to 116).
pub(super) const G1_LED_COUNT: usize = 117;

/// Every G1 LED number a board may light, as bits: its cells' numbers and the two
/// copies. The allow-list's limit for G1 parts.
pub(super) fn lit_g1_leds(form: Form) -> u128 {
    let cells = lit_cells(form);
    let mut bits = (0..CELLS)
        .filter(|&c| cells & 1 << c != 0)
        .filter_map(g1_led)
        .fold(0u128, |bits, n| bits | 1 << n);
    for (n, from) in G1_COPIES {
        if cells & 1 << from != 0 {
            bits |= 1 << n;
        }
    }
    bits
}
