//! Where each key's LED is (section 9): its row and column on the controller, and
//! the key's name as Candela's keyboards name keys. The keyboards are drawn as the
//! controller's grid: every LED in its column, the top row first.

use super::messages::{COLUMNS_829X, COLUMNS_8291, ROWS, key_id};
use candela_core::{DeviceOption, OPTION_GROUP_LAYOUT, ZoneInfo, ZoneLayout};

/// One key: its row and column on the controller, and its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Key {
    pub row: u8,
    pub col: u8,
    pub name: &'static str,
}

const DIGITS: [&str; 10] = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"];
const F_KEYS: [&str; 12] = [
    "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12",
];
const Q_TO_P: [&str; 10] = ["Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P"];
const A_TO_L: [&str; 9] = ["A", "S", "D", "F", "G", "H", "J", "K", "L"];
const Z_TO_DOT: [&str; 9] = ["Z", "X", "C", "V", "B", "N", "M", ",", "."];

/// Keys side by side in `row`, from column `first` on.
fn run(out: &mut Vec<Key>, row: u8, first: u8, names: &[&'static str]) {
    for (i, &name) in names.iter().enumerate() {
        out.push(Key {
            row,
            col: first + i as u8,
            name,
        });
    }
}

/// Keys of `row` at the columns given.
fn at(out: &mut Vec<Key>, row: u8, keys: &[(u8, &'static str)]) {
    for &(col, name) in keys {
        out.push(Key { row, col, name });
    }
}

/// How an 8291 keyboard's board wires a few keys (9.1). The USB ids don't tell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Wiring {
    /// Row 3 column 14 the ISO backslash key, Left Shift at row 1 column 0.
    Usual,
    /// Row 3 column 14 the upper part of the ISO Enter, Left Shift at row 1
    /// column 1, the ISO backslash key at row 1 column 2.
    Other,
    /// The other wiring, with the top row's end of the Tuxedo Stellaris 16 Gen 7
    /// (AMD): Home, End, Page Up, Page Down.
    Stellaris,
}

pub(super) const OPTION_WIRING: &str = "key_wiring";
const WIRINGS: [(&str, Wiring); 3] = [
    ("Usual", Wiring::Usual),
    ("Other", Wiring::Other),
    ("Stellaris 16 Gen 7 (AMD)", Wiring::Stellaris),
];

/// The choice of wiring.
pub(super) fn wiring_option(now: Wiring) -> DeviceOption {
    let names = WIRINGS.map(|w| w.0);
    let value = WIRINGS.iter().find(|w| w.1 == now).map_or(names[0], |w| w.0);
    DeviceOption::choice(
        OPTION_WIRING,
        "Key wiring",
        "Boards wire the ISO backslash, Enter and Left Shift keys differently. If they light wrong, pick the other wiring.",
        &names,
        value,
        names[0],
    )
    .in_group(OPTION_GROUP_LAYOUT)
}

/// The wiring a value of [`wiring_option`] names.
pub(super) fn wiring_named(name: &str) -> Option<Wiring> {
    WIRINGS.iter().find(|w| w.0 == name).map(|w| w.1)
}

/// The 8291's keys (9.1): row 0 is the bottom row, row 5 the function keys.
pub(super) fn ite8291(wiring: Wiring) -> Vec<Key> {
    let mut k = Vec::new();
    // The top row.
    run(&mut k, 5, 0, &["Esc"]);
    run(&mut k, 5, 1, &F_KEYS);
    run(&mut k, 5, 13, &["Print", "Ins", "Del", "Home"]);
    match wiring {
        Wiring::Stellaris => run(&mut k, 5, 17, &["End", "PgUp", "PgDn"]),
        Wiring::Usual | Wiring::Other => run(&mut k, 5, 17, &["PgUp", "PgDn", "End"]),
    }
    run(&mut k, 4, 0, &["`"]);
    run(&mut k, 4, 1, &DIGITS);
    run(&mut k, 4, 11, &["-", "="]);
    run(&mut k, 4, 14, &["Backspace", "NumLock", "KP /", "KP *", "KP -"]);
    run(&mut k, 3, 0, &["Tab"]);
    run(&mut k, 3, 2, &Q_TO_P);
    run(&mut k, 3, 12, &["[", "]"]);
    let upper = match wiring {
        Wiring::Usual => "\\ (ISO)",
        Wiring::Other | Wiring::Stellaris => "Enter 2",
    };
    run(&mut k, 3, 14, &[upper, "KP 7", "KP 8", "KP 9", "KP +"]);
    run(&mut k, 2, 0, &["Caps Lock"]);
    run(&mut k, 2, 2, &A_TO_L);
    run(&mut k, 2, 11, &[";", "'", "#", "Enter", "KP 4", "KP 5", "KP 6"]);
    match wiring {
        Wiring::Usual => run(&mut k, 1, 0, &["Left Shift"]),
        Wiring::Other | Wiring::Stellaris => run(&mut k, 1, 1, &["Left Shift", "\\ (ISO)"]),
    }
    run(&mut k, 1, 3, &Z_TO_DOT);
    run(&mut k, 1, 12, &["/"]);
    run(&mut k, 1, 14, &["Right Shift", "KP 1", "KP 2", "KP 3", "KP Enter"]);
    at(
        &mut k,
        0,
        &[
            (0, "Left Ctrl"),
            (2, "Fn"),
            (3, "Left Win"),
            (4, "Left Alt"),
            (7, "Space"),
            (10, "Right Alt"),
            (12, "Right Ctrl"),
            (13, "Left"),
            (14, "Up"),
            (15, "Right"),
            (16, "KP 0"),
            (17, "KP ."),
            (18, "Down"),
        ],
    );
    k
}

/// The 829x's keys (9.2): row 0 is the top row.
pub(super) fn ite829x() -> Vec<Key> {
    let mut k = Vec::new();
    run(&mut k, 0, 0, &["Esc"]);
    run(&mut k, 0, 1, &F_KEYS);
    run(&mut k, 0, 0x0D, &["Print", "Ins", "Del", "Home", "End", "PgUp", "PgDn"]);
    run(&mut k, 1, 0, &["`"]);
    run(&mut k, 1, 1, &DIGITS);
    at(&mut k, 1, &[(0x0B, "-"), (0x0D, "="), (0x0E, "Backspace")]);
    run(&mut k, 1, 0x10, &["NumLock", "KP /", "KP *", "KP -"]);
    run(&mut k, 2, 0, &["Tab"]);
    run(&mut k, 2, 2, &Q_TO_P);
    run(&mut k, 2, 0x0C, &["[", "]", "\\"]);
    run(&mut k, 2, 0x10, &["KP 7", "KP 8", "KP 9", "KP +"]);
    run(&mut k, 3, 0, &["Caps Lock"]);
    run(&mut k, 3, 2, &A_TO_L);
    at(&mut k, 3, &[(0x0B, ";"), (0x0C, "'"), (0x0E, "Enter")]);
    run(&mut k, 3, 0x10, &["KP 4", "KP 5", "KP 6"]);
    run(&mut k, 4, 0, &["Left Shift"]);
    run(&mut k, 4, 3, &Z_TO_DOT);
    at(&mut k, 4, &[(0x0C, "/"), (0x0D, "Right Shift"), (0x0F, "Up")]);
    run(&mut k, 4, 0x10, &["KP 1", "KP 2", "KP 3", "KP Enter"]);
    at(
        &mut k,
        5,
        &[
            (0x00, "Left Ctrl"),
            (0x02, "Fn"),
            (0x03, "Left Win"),
            (0x04, "Left Alt"),
            (0x05, "Space"),
            (0x0A, "Right Alt"),
            (0x0B, "Menu"),
            (0x0C, "Right Ctrl"),
            (0x0E, "Left"),
            (0x0F, "Down"),
            (0x10, "Right"),
            (0x11, "KP 0"),
            (0x12, "KP ."),
        ],
    );
    k
}

/// The 829x's LED id of each key, in LED order.
pub(super) fn ids(keys: &[Key]) -> Vec<u8> {
    keys.iter().map(|k| key_id(k.row, k.col)).collect()
}

/// The keyboard's one zone: its keys on the controller's grid, the top row first.
/// `bottom_first`: the controller counts its rows from the bottom (the 8291).
pub(super) fn zone(keys: &[Key], bottom_first: bool) -> ZoneInfo {
    let width = if bottom_first { COLUMNS_8291 } else { COLUMNS_829X };
    let mut map = vec![None; usize::from(width) * usize::from(ROWS)];
    for (i, k) in keys.iter().enumerate() {
        let line = if bottom_first { ROWS - 1 - k.row } else { k.row };
        map[usize::from(line) * usize::from(width) + usize::from(k.col)] = Some(i as u16);
    }
    let mut zone = ZoneInfo::new(
        "Keys",
        keys.len(),
        ZoneLayout::Matrix {
            width: u16::from(width),
            height: u16::from(ROWS),
            map,
        },
    );
    zone.led_names = keys.iter().map(|k| k.name.to_string()).collect();
    zone
}
