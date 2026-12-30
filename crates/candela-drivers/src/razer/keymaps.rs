//! The keyboards and keypads whose keys don't sit on Razer's 6 × 22 grid: which
//! matrix cell each key has, from section 16.3 of `docs/protocols/razer.md` (the
//! letters are its headings) and section 16.8. The boards that follow the grid are
//! in [`super::layout`].
//!
//! Where the description leaves a cell open, the key gets every cell it could be
//! ("a cell without a key is simply not lit", section 9.1).

use super::layout::Cell;

/// A run of keys in one row: row, column of the first, names.
pub(super) type Run = (u8, u8, &'static [&'static str]);
/// One key and its cells.
pub(super) type Place = (&'static str, &'static [Cell]);

/// The keys of one board.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct KeyMap {
    pub(super) rows: u8,
    pub(super) cols: u8,
    /// Keys every version of the board has.
    pub(super) runs: &'static [Run],
    /// Keys with more than one cell.
    pub(super) wide: &'static [Place],
    /// What the ANSI, ISO and Japanese versions add or move: a key named here
    /// takes the place of the one above with its name, and of any on its cells.
    pub(super) ansi: &'static [Place],
    pub(super) iso: &'static [Place],
    /// `None`: not described.
    pub(super) japanese: Option<&'static [Place]>,
    /// A light strip in a row of its own: its name, row and number of LEDs.
    pub(super) strip: Option<(&'static str, u8, u8)>,
}

const DIGITS: &[&str] = &["1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "-", "="];
const TOP: &[&str] = &["Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P", "[", "]"];
const HOME: &[&str] = &["A", "S", "D", "F", "G", "H", "J", "K", "L", ";", "'"];
const LOWER: &[&str] = &["Z", "X", "C", "V", "B", "N", "M", ",", ".", "/"];
const F1_TO_F8: &[&str] = &["F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8"];
const F9_TO_F12: &[&str] = &["F9", "F10", "F11", "F12"];
const LOCKS: &[&str] = &["Print Screen", "Scroll Lock", "Pause"];
const INSERT_ROW: &[&str] = &["Insert", "Home", "Page Up"];
const DELETE_ROW: &[&str] = &["Delete", "End", "Page Down"];
const ARROWS: &[&str] = &["Left", "Down", "Right"];
const LEFT_KEYS: &[&str] = &["Left Ctrl", "Left Win", "Left Alt"];

/// b: Huntsman V3 Pro Mini 8KHz. Its bottom row differs on the Japanese board.
pub(super) static HUNTSMAN_V3_PRO_MINI_8K: KeyMap = KeyMap {
    rows: 5,
    cols: 15,
    runs: &[
        (0, 0, &["Esc"]),
        (0, 1, DIGITS),
        (0, 14, &["Backspace"]),
        (1, 0, &["Tab"]),
        (1, 1, TOP),
        (2, 0, &["Caps Lock"]),
        (2, 1, HOME),
        (2, 14, &["Enter"]),
        (3, 0, &["Left Shift"]),
        (3, 2, LOWER),
        (3, 13, &["Right Shift"]),
        (4, 0, &["Left Ctrl", "Left Win"]),
        (4, 3, &["Left Alt"]),
        (4, 6, &["Space"]),
        (4, 14, &["Right Ctrl"]),
    ],
    wide: &[],
    ansi: &[
        ("\\", &[(1, 14)]),
        ("Fn", &[(4, 10)]),
        ("Right Alt", &[(4, 12)]),
        ("Menu", &[(4, 13)]),
    ],
    iso: &[
        ("#", &[(2, 13)]),
        ("\\ (ISO)", &[(3, 1)]),
        ("Fn", &[(4, 10)]),
        ("Right Alt", &[(4, 12)]),
        ("Menu", &[(4, 13)]),
    ],
    japanese: Some(&[
        ("Yen", &[(0, 13)]),
        ("#", &[(2, 13)]),
        ("Ro", &[(3, 12)]),
        ("Muhenkan", &[(4, 3)]),
        ("Henkan", &[(4, 8)]),
        ("Kana", &[(4, 9)]),
        ("Right Alt", &[(4, 10)]),
        ("Fn", &[(4, 12)]),
    ]),
    strip: None,
};

/// c: Huntsman V3 HE Magnetic Mini 65% 8KHz. (4,7) is unnamed, probably the space
/// bar; the # key's cell is doubtful on ISO boards, so it gets both candidates.
pub(super) static HUNTSMAN_V3_HE_MINI: KeyMap = KeyMap {
    rows: 5,
    cols: 16,
    runs: &[
        (0, 0, &["Esc"]),
        (0, 1, DIGITS),
        (0, 14, &["Backspace", "Insert"]),
        (1, 0, &["Tab"]),
        (1, 1, TOP),
        (1, 15, &["Delete"]),
        (2, 0, &["Caps Lock"]),
        (2, 1, HOME),
        (2, 13, &["Enter"]),
        (2, 15, &["Page Up"]),
        (3, 0, &["Left Shift"]),
        (3, 2, LOWER),
        (3, 13, &["Right Shift", "Up", "Page Down"]),
        (4, 0, LEFT_KEYS),
        (4, 10, &["Right Alt", "Fn", "Right Ctrl"]),
        (4, 13, ARROWS),
    ],
    wide: &[("Space", &[(4, 6), (4, 7)])],
    ansi: &[("\\", &[(1, 13)])],
    iso: &[("#", &[(1, 13), (2, 12)]), ("\\ (ISO)", &[(3, 1)])],
    japanese: Some(&[
        ("Yen", &[(0, 13)]),
        ("#", &[(2, 12)]),
        ("Ro", &[(3, 12)]),
        ("Muhenkan", &[(4, 3)]),
        ("Henkan", &[(4, 8)]),
        ("Kana", &[(4, 9)]),
    ]),
    strip: None,
};

/// d: Huntsman V3 Pro Low-Profile Tenkeyless 8KHz.
pub(super) static HUNTSMAN_V3_PRO_LP_TKL: KeyMap = KeyMap {
    rows: 6,
    cols: 22,
    runs: &[
        (0, 0, &["Esc"]),
        (0, 2, F1_TO_F8),
        (0, 11, F9_TO_F12),
        (0, 16, &["Media 1", "Media 2"]),
        (1, 0, &["`"]),
        (1, 1, DIGITS),
        (1, 14, &["Backspace"]),
        (1, 15, INSERT_ROW),
        (2, 0, &["Tab"]),
        (2, 1, TOP),
        (2, 13, &["\\"]),
        (2, 15, DELETE_ROW),
        (3, 0, &["Caps Lock"]),
        (3, 1, HOME),
        (3, 13, &["Enter"]),
        (4, 0, &["Left Shift"]),
        (4, 2, LOWER),
        (4, 13, &["Right Shift"]),
        (4, 16, &["Up"]),
        (5, 0, LEFT_KEYS),
        (5, 6, &["Space"]),
        (5, 10, &["Right Alt", "Fn", "Menu"]),
        (5, 14, &["Right Ctrl"]),
        (5, 15, ARROWS),
    ],
    wide: &[],
    ansi: &[],
    iso: &[("#", &[(3, 12)]), ("\\ (ISO)", &[(4, 1)])],
    japanese: None,
    strip: None,
};

/// e: Huntsman V3 Tenkeyless 8KHz. The tables of its ISO and Japanese versions
/// contradict each other, so every version is lit with the ANSI one.
pub(super) static HUNTSMAN_V3_TKL: KeyMap = KeyMap {
    rows: 6,
    cols: 22,
    runs: &[
        (0, 0, &["Esc"]),
        (0, 2, F1_TO_F8),
        (0, 11, F9_TO_F12),
        (0, 15, LOCKS),
        (1, 0, &["`"]),
        (1, 1, DIGITS),
        (1, 14, &["Backspace"]),
        (1, 15, INSERT_ROW),
        (2, 0, &["Tab"]),
        (2, 1, TOP),
        (2, 13, &["\\"]),
        (2, 15, DELETE_ROW),
        (3, 0, &["Caps Lock"]),
        (3, 1, HOME),
        (3, 13, &["Enter"]),
        (4, 0, &["Left Shift"]),
        (4, 2, LOWER),
        (4, 13, &["Right Shift"]),
        (4, 16, &["Up"]),
        (5, 0, LEFT_KEYS),
        (5, 6, &["Space"]),
        (5, 9, &["Right Alt"]),
        (5, 11, &["Fn", "Menu"]),
        (5, 14, &["Right Ctrl"]),
        (5, 15, ARROWS),
    ],
    wide: &[],
    ansi: &[],
    iso: &[],
    japanese: None,
    strip: None,
};

/// f: Huntsman V3 X Tenkeyless.
pub(super) static HUNTSMAN_V3_X_TKL: KeyMap = KeyMap {
    rows: 6,
    cols: 18,
    runs: &[
        (0, 0, &["Esc"]),
        (0, 2, F1_TO_F8),
        (0, 11, F9_TO_F12),
        (0, 15, LOCKS),
        (1, 0, &["`"]),
        (1, 1, DIGITS),
        (1, 14, &["Backspace"]),
        (1, 15, INSERT_ROW),
        (2, 0, &["Tab"]),
        (2, 1, TOP),
        (2, 15, DELETE_ROW),
        (3, 0, &["Caps Lock"]),
        (3, 2, HOME),
        (3, 14, &["Enter"]),
        (4, 0, &["Left Shift"]),
        (4, 2, LOWER),
        (4, 13, &["Right Shift"]),
        (4, 16, &["Up"]),
        (5, 0, LEFT_KEYS),
        (5, 6, &["Space"]),
        (5, 10, &["Right Alt", "Fn", "Menu", "Right Ctrl"]),
        (5, 14, ARROWS),
    ],
    wide: &[],
    ansi: &[("\\", &[(2, 13)])],
    iso: &[("#", &[(3, 13)]), ("\\ (ISO)", &[(4, 1)])],
    japanese: None,
    strip: None,
};

/// g: BlackWidow V4 Low-Profile HyperSpeed, one row down under its macro keys.
pub(super) static BLACKWIDOW_V4_LP: KeyMap = KeyMap {
    rows: 7,
    cols: 22,
    runs: &[
        (0, 2, &["M1", "M2", "M3", "M4"]),
        (0, 15, &["Media 1", "Media 2", "Media 3"]),
        (1, 1, &["Esc"]),
        (1, 2, F1_TO_F8),
        (1, 11, F9_TO_F12),
        (1, 15, LOCKS),
        (1, 18, &["Extra 1", "Extra 2", "Extra 3", "Extra 4"]),
        (2, 0, &["`"]),
        (2, 1, DIGITS),
        (2, 14, &["Backspace"]),
        (2, 15, INSERT_ROW),
        (2, 18, &["Num Lock", "KP /", "KP *", "KP -"]),
        (3, 0, &["Tab"]),
        (3, 1, TOP),
        (3, 13, &["\\"]),
        (3, 15, DELETE_ROW),
        (3, 18, &["KP 7", "KP 8", "KP 9", "KP +"]),
        (4, 0, &["Caps Lock"]),
        (4, 2, HOME),
        (4, 14, &["Enter"]),
        (4, 18, &["KP 4", "KP 5", "KP 6"]),
        (5, 0, &["Left Shift"]),
        (5, 2, LOWER),
        (5, 13, &["Right Shift"]),
        (5, 16, &["Up"]),
        (5, 18, &["KP 1", "KP 2", "KP 3", "KP Enter"]),
        (6, 0, LEFT_KEYS),
        (6, 6, &["Space"]),
        (6, 10, &["Right Alt", "Fn", "Special", "Right Ctrl"]),
        (6, 14, ARROWS),
        (6, 18, &["KP 0"]),
        (6, 20, &["KP ."]),
    ],
    wide: &[],
    ansi: &[],
    iso: &[("#", &[(4, 13)]), ("\\ (ISO)", &[(5, 1)])],
    japanese: Some(&[
        ("Yen", &[(2, 13)]),
        ("#", &[(4, 13)]),
        ("Ro", &[(5, 12)]),
        ("Muhenkan", &[(6, 3)]),
        ("Henkan", &[(6, 8)]),
        ("Kana", &[(6, 9)]),
    ]),
    strip: None,
};

/// h: BlackWidow V4 75%, the Xbox anniversary edition too, with its underglow.
pub(super) static BLACKWIDOW_V4_75: KeyMap = KeyMap {
    rows: 7,
    cols: 18,
    runs: &[
        (0, 0, &["Esc"]),
        (0, 1, F1_TO_F8),
        (0, 9, F9_TO_F12),
        (0, 13, &["Media 1", "Media 2"]),
        (1, 0, &["`"]),
        (1, 1, DIGITS),
        (1, 14, &["Backspace", "Delete"]),
        (2, 0, &["Tab"]),
        (2, 1, TOP),
        (2, 13, &["\\", "Page Up"]),
        (3, 0, &["Caps Lock"]),
        (3, 1, HOME),
        (3, 13, &["Enter", "Page Down"]),
        (4, 0, &["Left Shift"]),
        (4, 2, LOWER),
        (4, 13, &["Right Shift", "Up", "Insert"]),
        (5, 0, LEFT_KEYS),
        (5, 4, &["Space"]),
        (5, 7, &["Right Alt", "Fn"]),
        (5, 10, &["Right Ctrl"]),
        (5, 11, ARROWS),
    ],
    wide: &[],
    ansi: &[],
    iso: &[("#", &[(3, 12)]), ("\\ (ISO)", &[(4, 1)])],
    japanese: Some(&[
        ("Yen", &[(1, 13)]),
        ("#", &[(3, 12)]),
        ("Ro", &[(4, 12)]),
        ("Muhenkan", &[(5, 3)]),
        ("Henkan", &[(5, 5)]),
        ("Kana", &[(5, 6)]),
    ]),
    strip: Some(("Underglow", 6, 18)),
};

const RECLUSA_KEYS: &[Run] = &[
    (0, 0, &["Esc"]),
    (0, 1, DIGITS),
    (0, 14, &["Backspace", "Delete"]),
    (1, 0, &["Tab"]),
    (1, 1, TOP),
    (1, 15, &["Page Up"]),
    (2, 0, &["Caps Lock"]),
    (2, 2, HOME),
    (2, 14, &["Enter", "Page Down"]),
    (3, 0, &["Left Shift"]),
    (3, 2, LOWER),
    (3, 13, &["Right Shift", "Up", "Insert"]),
    (4, 0, LEFT_KEYS),
    (4, 10, &["Right Alt", "Fn", "Right Ctrl"]),
    (4, 13, ARROWS),
];

/// i: Reclusa X Mini 65%.
pub(super) static RECLUSA_X_MINI: KeyMap = KeyMap {
    rows: 5,
    cols: 16,
    runs: RECLUSA_KEYS,
    wide: &[("Space", &[(4, 6)])],
    ansi: &[("\\", &[(1, 13)])],
    iso: &[
        ("#", &[(2, 13)]),
        ("\\ (ISO)", &[(3, 1)]),
        ("Space", &[(4, 6), (4, 7)]),
    ],
    japanese: Some(&[
        ("Yen", &[(0, 13)]),
        ("#", &[(2, 13)]),
        ("Ro", &[(3, 12)]),
        ("Muhenkan", &[(4, 3)]),
        ("Space", &[(4, 6), (4, 7)]),
        ("Henkan", &[(4, 8)]),
        ("Kana", &[(4, 9)]),
    ]),
    strip: None,
};

/// BlackWidow V4 Mini HyperSpeed (section 16.8): c with the home row and the right
/// column of i, and the unnamed cell (4,7).
pub(super) static BLACKWIDOW_V4_MINI: KeyMap = KeyMap {
    rows: 5,
    cols: 16,
    runs: RECLUSA_KEYS,
    wide: &[("Space", &[(4, 6), (4, 7)])],
    ansi: &[("\\", &[(1, 13)])],
    iso: &[("#", &[(1, 13), (2, 13)]), ("\\ (ISO)", &[(3, 1)])],
    japanese: Some(&[
        ("Yen", &[(0, 13)]),
        ("#", &[(2, 13)]),
        ("Ro", &[(3, 12)]),
        ("Muhenkan", &[(4, 3)]),
        ("Henkan", &[(4, 8)]),
        ("Kana", &[(4, 9)]),
    ]),
    strip: None,
};

/// j: Tartarus V2 Pro, named by the keys' factory assignments.
pub(super) static TARTARUS_V2_PRO: KeyMap = KeyMap {
    rows: 5,
    cols: 6,
    runs: &[
        (0, 0, &["`", "1", "2", "3", "4", "5"]),
        (1, 0, &["Tab", "Q", "W", "E", "R", "T"]),
        (2, 0, &["Caps Lock", "A", "S", "D", "F", "G"]),
        (3, 0, &["Left Shift", "Z", "X", "C", "V"]),
        (4, 0, &["Extra 1", "Extra 2", "Extra 3", "Space"]),
    ],
    wide: &[],
    ansi: &[],
    iso: &[],
    japanese: None,
    strip: None,
};

/// k: Tartarus V2.
pub(super) static TARTARUS_V2: KeyMap = KeyMap {
    rows: 4,
    cols: 6,
    runs: &[
        (0, 0, &["1", "2", "3", "4", "5"]),
        (1, 0, &["Tab", "Q", "W", "E", "R"]),
        (2, 0, &["Caps Lock", "A", "S", "D", "F"]),
        (
            3,
            0,
            &["Left Shift", "Z", "X", "C", "Scroll wheel", "Space"],
        ),
    ],
    wide: &[],
    ansi: &[],
    iso: &[],
    japanese: None,
    strip: None,
};

/// l: Huntsman Mini, the Japanese board only. (4,5) is doubtful, probably part of
/// the space bar.
pub(super) static HUNTSMAN_MINI_JAPANESE: KeyMap = KeyMap {
    rows: 5,
    cols: 15,
    runs: &[
        (0, 2, DIGITS),
        (0, 14, &["Backspace"]),
        (1, 1, &["Tab"]),
        (1, 2, TOP),
        (2, 1, &["Caps Lock"]),
        (2, 2, HOME),
        (2, 13, &["#", "Enter"]),
        (3, 1, &["Left Shift"]),
        (3, 3, LOWER),
        (3, 13, &["Ro", "Right Shift"]),
        (4, 1, LEFT_KEYS),
        (4, 4, &["Muhenkan"]),
        (4, 9, &["Henkan", "Kana", "Right Alt", "Fn"]),
        (4, 14, &["Right Ctrl"]),
    ],
    wide: &[("`", &[(0, 0), (0, 1)]), ("Space", &[(4, 7), (4, 5)])],
    ansi: &[],
    iso: &[],
    japanese: None,
    strip: None,
};

/// Orbweaver Chroma (section 16.12): its 20 keys in rows 1 to 4. The matrix's own
/// size isn't given, so no row or column past the last key is sent.
pub(super) static ORBWEAVER: KeyMap = KeyMap {
    rows: 5,
    cols: 7,
    runs: &[
        (1, 1, &["Key 1", "Key 2", "Key 3", "Key 4", "Key 5"]),
        (2, 1, &["Key 6", "Key 7", "Key 8", "Key 9", "Key 10"]),
        (3, 1, &["Key 11", "Key 12", "Key 13", "Key 14", "Key 15"]),
        (4, 1, &["Key 16"]),
        (4, 3, &["Key 17", "Key 18", "Key 19", "Key 20"]),
    ],
    wide: &[],
    ansi: &[],
    iso: &[],
    japanese: None,
    strip: None,
};
