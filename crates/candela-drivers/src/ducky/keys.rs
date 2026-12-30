//! The keys of both variants by LED number (section 9), named as Candela's
//! keyboards name them, and their places on Candela's keyboard grid.

use crate::key_grid::matrix;
use candela_core::ZoneInfo;
use candela_core::chroma::razer_key;

/// The One 2 and Shine 7; the TKL has the numbers below [`ONE2_TKL_END`].
#[rustfmt::skip]
pub(super) const ONE2: &[(u8, &str)] = &[
    (0, "Esc"), (1, "`"), (2, "Tab"), (3, "Caps Lock"), (4, "Left Shift"), (5, "Left Ctrl"), (7, "1"),
    (8, "Q"), (9, "A"), (10, "\\ (ISO)"), (11, "Left Win"), (12, "F1"), (13, "2"), (14, "W"), (15, "S"),
    (16, "Z"), (17, "Left Alt"), (18, "F2"), (19, "3"), (20, "E"), (21, "D"), (22, "X"), (24, "F3"),
    (25, "4"), (26, "R"), (27, "F"), (28, "C"), (30, "F4"), (31, "5"),
    (32, "T"), (33, "G"), (34, "V"), (37, "6"), (38, "Y"), (39, "H"), (40, "B"), (41, "Space"),
    (42, "F5"), (43, "7"), (44, "U"), (45, "J"), (46, "N"),
    (48, "F6"), (49, "8"), (50, "I"), (51, "K"), (52, "M"), (54, "F7"), (55, "9"), (56, "O"),
    (57, "L"), (58, ","), (60, "F8"), (61, "0"), (62, "P"), (63, ";"),
    (64, "."), (65, "Right Alt"), (66, "F9"), (67, "-"), (68, "["), (69, "'"), (70, "/"), (72, "F10"),
    (73, "="), (74, "]"), (75, "#"), (77, "Right Win"), (78, "F11"),
    (82, "Right Shift"), (83, "Fn"), (84, "F12"), (85, "Backspace"), (86, "\\"), (87, "Enter"),
    (89, "Right Ctrl"), (90, "Print"), (91, "Ins"), (92, "Del"), (95, "Left"),
    (96, "Scroll Lock"), (97, "Home"), (98, "End"), (100, "Up"), (101, "Down"), (102, "Pause"),
    (103, "PgUp"), (104, "PgDn"), (107, "Right"), (108, "Calculator"), (109, "Num Lock"), (110, "KP 7"),
    (111, "KP 4"),
    (112, "KP 1"), (113, "KP 0"), (114, "Mute"), (115, "KP /"), (116, "KP 8"), (117, "KP 5"), (118, "KP 2"),
    (120, "Volume Down"), (121, "KP *"), (122, "KP 9"), (123, "KP 6"), (124, "KP 3"), (125, "KP ."),
    (126, "Volume Up"), (127, "KP -"),
    (128, "KP +"), (131, "KP Enter"),
];

/// The TKL lights the numbers below this.
pub(super) const ONE2_TKL_END: u8 = 108;

/// The One Series, both boards: [`SERIES_ANSI_ONLY`] and [`SERIES_ISO_ONLY`] are on
/// one of them only.
#[rustfmt::skip]
pub(super) const SERIES: &[(u8, &str)] = &[
    (0, "`"), (1, "1"), (2, "Tab"), (3, "Q"), (4, "Caps Lock"), (5, "A"), (6, "Left Shift"), (7, "Z"),
    (8, "2"), (9, "3"), (10, "W"), (11, "E"), (12, "S"), (13, "D"), (14, "X"), (15, "C"),
    (16, "4"), (17, "5"), (18, "R"), (19, "T"), (20, "F"), (21, "G"), (22, "V"), (23, "B"),
    (24, "6"), (25, "7"), (26, "Y"), (27, "U"), (28, "H"), (29, "J"), (30, "N"), (31, "M"),
    (32, "8"), (33, "9"), (34, "I"), (35, "O"), (36, "K"), (37, "L"), (38, ","), (39, "."),
    (40, "0"), (41, "-"), (42, "P"), (43, "["), (44, ";"), (45, "'"), (46, "/"), (47, "Right Shift"),
    (48, "="), (49, "Backspace"), (50, "]"), (51, "\\"), (52, "Enter"), (54, "Right Ctrl"),
    (56, "Ins"), (57, "Home"), (58, "Del"), (59, "End"), (60, "Menu"), (61, "Up"), (62, "Down"), (63, "Left"),
    (64, "PgUp"), (66, "PgDn"), (67, "F10"), (68, "F11"), (69, "F12"), (70, "Right"), (71, "KP 0"),
    (72, "Num Lock"), (73, "KP /"), (74, "KP 7"), (75, "KP 8"), (76, "KP 4"), (77, "KP 5"), (78, "KP 1"),
    (79, "KP 2"),
    (80, "KP *"), (81, "KP -"), (82, "KP 9"), (83, "KP +"), (84, "KP 6"), (85, "KP Enter"), (86, "KP 3"),
    (87, "KP ."), (90, "Left Win"), (91, "Left Ctrl"), (92, "Left Alt"), (93, "Space"), (94, "Right Alt"),
    (95, "Right Win"),
    (96, "Esc"), (97, "F1"), (98, "F2"), (99, "F3"), (102, "Print"), (103, "Scroll Lock"), (104, "F4"),
    (105, "F5"), (106, "F6"), (107, "Pause"), (108, "P4"), (109, "P3"), (110, "P1"), (111, "P2"),
    (112, "F7"), (113, "F8"), (114, "F9"), (118, "\\ (ISO)"), (119, "#"),
];

/// The US board's key that the European one hasn't.
pub(super) const SERIES_ANSI_ONLY: [u8; 1] = [51];
/// The European board's keys that the US one hasn't.
pub(super) const SERIES_ISO_ONLY: [u8; 2] = [118, 119];

/// The place of a key on Candela's 6 × 22 grid. Keys that grid hasn't: the four
/// above the number block take the top row's last four places, left to right
/// (section 9); the right Windows key goes where a board without a Fn LED has room.
fn cell(name: &str, right_win: Option<(u8, u8)>) -> Option<(u8, u8)> {
    let top = ["Calculator", "Mute", "Volume Down", "Volume Up"];
    let macros = ["P1", "P2", "P3", "P4"];
    if let Some(i) = top.iter().chain(&macros).position(|&k| k == name) {
        return Some((0, 18 + (i % 4) as u8));
    }
    match name {
        "Right Win" => right_win.or_else(|| razer_key(name)),
        _ => razer_key(name),
    }
}

/// The keyboard's zone from `keys`, and the LED number of each of its LEDs; a key
/// without a place is left out (the tests show there is none).
pub(super) fn zone<'a>(
    keys: impl Iterator<Item = &'a (u8, &'static str)>,
    right_win: Option<(u8, u8)>,
) -> (ZoneInfo, Vec<u8>) {
    matrix(
        keys.filter_map(|&(led, name)| cell(name, right_win).map(|(r, c)| (r, c, led, name)))
            .collect(),
    )
}

/// The right Windows key of the One Series: in the Fn key's place, as the board has
/// a Menu key and no Fn LED.
pub(super) const SERIES_RIGHT_WIN: (u8, u8) = (5, 12);
