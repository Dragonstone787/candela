//! The keys of the MasterKeys keyboards by LED number (sections 9 and 16.5), named
//! as Candela's keyboards name them, and their places on Candela's keyboard grid.

use candela_core::chroma::razer_key;
use candela_core::{ZoneInfo, ZoneLayout};

/// The later boards' two keys between the right Alt and the right Ctrl, named by
/// their place: the sources call them Fn and Menu, or right Win and Fn (question
/// 14). The Pro S and Pro L keep the names they had.
const RIGHT_OF_ALT: &str = "Right of Right Alt";
const LEFT_OF_CTRL: &str = "Left of Right Ctrl";

/// Keys added to a board Candela drove before: they come after its other keys, so
/// that each of those keeps its place in the zone (a layer's chosen keys are kept by
/// place).
const ADDED: [&str; 4] = ["Profile 1", "Profile 2", "Profile 3", "Profile 4"];

#[rustfmt::skip]
const PRO_S: &[(u8, &str)] = &[
    (0, "`"), (1, "1"), (2, "Tab"), (3, "Q"), (4, "Caps Lock"), (5, "A"), (6, "Left Shift"), (7, "Z"),
    (8, "2"), (9, "3"), (10, "W"), (11, "E"), (12, "S"), (13, "D"), (14, "X"), (15, "C"),
    (16, "4"), (17, "5"), (18, "R"), (19, "T"), (20, "F"), (21, "G"), (22, "V"), (23, "B"),
    (24, "6"), (25, "7"), (26, "Y"), (27, "U"), (28, "H"), (29, "J"), (30, "N"), (31, "M"),
    (32, "8"), (33, "9"), (34, "I"), (35, "O"), (36, "K"), (37, "L"), (38, ","), (39, "."),
    (40, "0"), (41, "-"), (42, "P"), (43, "["), (44, ";"), (45, "'"), (46, "/"), (47, "Right Shift"),
    (48, "="), (49, "Backspace"), (50, "]"), (51, "\\"), (52, "Enter"), (54, "Right Ctrl"),
    (56, "Ins"), (57, "Home"), (58, "Del"), (59, "End"), (60, "Fn"), (61, "Up"), (62, "Down"), (63, "Left"),
    (64, "PgUp"), (66, "PgDn"), (67, "F10"), (68, "F11"), (69, "F12"), (70, "Right"),
    (89, "#"), (90, "Left Win"), (91, "Left Ctrl"), (92, "Left Alt"), (93, "Space"), (94, "Right Alt"), (95, "Menu"),
    (96, "Esc"), (97, "F1"), (98, "F2"), (99, "F3"), (100, "\\ (ISO)"), (102, "Print"), (103, "Scroll Lock"),
    (104, "F4"), (105, "F5"), (106, "F6"), (107, "Pause"),
    (112, "F7"), (113, "F8"), (114, "F9"),
];

/// With the four keys above the number block, left to right (16.6), which come last
/// ([`ADDED`]).
#[rustfmt::skip]
const PRO_L: &[(u8, &str)] = &[
    (0, "Pause"), (1, "Home"), (2, "PgUp"), (3, "Ins"), (4, "Right Ctrl"), (5, "Right"), (6, "Left Ctrl"), (7, "F5"),
    (8, "Q"), (9, "Tab"), (10, "A"), (11, "Esc"), (12, "Z"), (14, "`"), (15, "1"),
    (16, "W"), (17, "Caps Lock"), (18, "S"), (19, "\\ (ISO)"), (20, "X"), (22, "F1"), (23, "2"),
    (24, "E"), (25, "F3"), (26, "D"), (27, "F4"), (28, "C"), (30, "F2"), (31, "3"),
    (32, "R"), (33, "T"), (34, "F"), (35, "G"), (36, "V"), (37, "B"), (38, "5"), (39, "4"),
    (40, "U"), (41, "Y"), (42, "J"), (43, "H"), (44, "M"), (45, "N"), (46, "6"), (47, "7"),
    (48, "I"), (49, "]"), (50, "K"), (51, "F6"), (52, ","), (54, "="), (55, "8"),
    (56, "O"), (57, "F7"), (58, "L"), (60, "."), (61, "Menu"), (62, "F8"), (63, "9"),
    (64, "P"), (65, "["), (66, ";"), (67, "'"), (68, "#"), (69, "/"), (70, "-"), (71, "0"),
    (72, "Scroll Lock"), (73, "Left Shift"), (74, "Right Shift"), (75, "Left Alt"), (77, "Right Alt"), (78, "Fn"),
    (79, "Print"),
    (80, "Up"), (81, "Backspace"), (82, "\\"), (83, "F11"), (84, "Enter"), (85, "F12"), (86, "F9"), (87, "F10"),
    (88, "PgDn"), (90, "Left Win"), (91, "Space"), (92, "End"), (93, "Down"), (94, "Del"), (95, "Left"),
    (96, "KP 7"), (97, "KP 4"), (98, "KP 1"), (100, "NumLock"), (101, "Profile 1"),
    (104, "KP 8"), (105, "KP 5"), (106, "KP 2"), (107, "KP 0"), (108, "KP /"), (109, "Profile 2"), (110, "KP +"),
    (111, "KP Enter"),
    (112, "KP 9"), (113, "KP 6"), (114, "KP 3"), (115, "KP ."), (116, "KP *"), (117, "Profile 3"), (118, "KP -"),
    (119, "Profile 4"),
];

/// The European MK750 (16.5), without its light bar ([`MK750_BAR`]).
#[rustfmt::skip]
const MK750: &[(u8, &str)] = &[
    (0, "`"), (1, "1"), (2, "Tab"), (3, "Q"), (4, "Caps Lock"), (5, "A"), (6, "Left Shift"), (7, "Z"),
    (8, "2"), (9, "3"), (10, "W"), (11, "E"), (12, "S"), (13, "D"), (14, "X"), (15, "C"),
    (16, "4"), (17, "5"), (18, "R"), (19, "T"), (20, "F"), (21, "G"), (22, "V"), (23, "B"),
    (24, "6"), (25, "7"), (26, "Y"), (27, "U"), (28, "H"), (29, "J"), (30, "N"), (31, "M"),
    (32, "8"), (33, "9"), (34, "I"), (35, "O"), (36, "K"), (37, "L"), (38, ","), (39, "."),
    (40, "0"), (41, "-"), (42, "P"), (43, "["), (44, ";"), (45, "'"), (46, "/"), (47, "Right Shift"),
    (48, "="), (49, "Backspace"), (50, "]"), (52, "Enter"), (53, "Right Alt"), (54, "Right Ctrl"),
    (56, "Ins"), (57, "Home"), (58, "Del"), (59, "End"), (60, LEFT_OF_CTRL), (61, "Up"), (62, "Down"), (63, "Left"),
    (64, "PgUp"), (66, "PgDn"), (67, "F10"), (68, "F11"), (69, "F12"), (70, "Right"), (71, "KP 0"),
    (72, "NumLock"), (73, "KP /"), (74, "KP 7"), (75, "KP 8"), (76, "KP 4"), (77, "KP 5"), (78, "KP 1"), (79, "KP 2"),
    (80, "KP *"), (81, "KP -"), (82, "KP 9"), (83, "KP +"), (84, "KP 6"), (85, "KP Enter"), (86, "KP 3"), (87, "KP ."),
    (90, "Left Win"), (91, "Left Ctrl"), (92, "Left Alt"), (93, "Space"), (95, RIGHT_OF_ALT),
    (96, "Esc"), (97, "F1"), (98, "F2"), (99, "F3"), (102, "Print"), (103, "Scroll Lock"),
    (104, "F4"), (105, "F5"), (106, "F6"), (107, "Pause"),
    (108, "Previous track"), (109, "Next track"), (110, "Play"), (111, "Mute"),
    (112, "F7"), (113, "F8"), (114, "F9"), (118, "\\ (ISO)"), (119, "#"),
];

/// The MK750's light bar, its places from the left (16.5): 5 and 16 have no LED.
const MK750_BAR: [u8; 18] = [
    128, 140, 126, 141, 142, 125, 143, 151, 124, 123, 122, 150, 121, 120, 137, 135, 136, 138,
];

/// The European SK630, and the SK650 with [`SK650_NUMBERS`] (16.5).
#[rustfmt::skip]
const SK630: &[(u8, &str)] = &[
    (9, "Esc"), (10, "`"), (11, "Tab"), (12, "Caps Lock"), (13, "Left Shift"), (14, "Left Ctrl"),
    (21, "\\ (ISO)"), (22, "Left Win"), (26, "1"), (27, "Q"), (28, "A"), (29, "Z"), (30, "Left Alt"),
    (33, "F1"), (34, "2"), (35, "W"), (36, "S"), (37, "X"), (41, "F2"), (42, "3"), (43, "E"), (44, "D"), (45, "C"),
    (49, "F3"), (50, "4"), (51, "R"), (52, "F"), (53, "V"),
    (57, "F4"), (58, "5"), (59, "T"), (60, "G"), (61, "B"), (62, "Space"),
    (66, "6"), (67, "Y"), (68, "H"), (69, "N"), (73, "F5"), (74, "7"), (75, "U"), (76, "J"), (77, "M"),
    (81, "F6"), (82, "8"), (83, "I"), (84, "K"), (85, ","),
    (89, "F7"), (90, "9"), (91, "O"), (92, "L"), (93, "."), (94, "Right Alt"),
    (97, "F8"), (98, "0"), (99, "P"), (100, ";"), (101, "/"), (102, RIGHT_OF_ALT),
    (105, "F9"), (106, "-"), (107, "["), (108, "'"), (110, LEFT_OF_CTRL),
    (113, "F10"), (114, "="), (115, "]"), (121, "F11"), (124, "#"),
    (129, "F12"), (130, "Backspace"), (132, "Enter"), (133, "Right Shift"), (134, "Right Ctrl"),
    (137, "Print"), (138, "Ins"), (139, "Del"), (142, "Left"),
    (145, "Scroll Lock"), (146, "Home"), (147, "End"), (149, "Up"), (150, "Down"),
    (153, "Pause"), (154, "PgUp"), (155, "PgDn"), (158, "Right"),
];

#[rustfmt::skip]
const SK650_NUMBERS: &[(u8, &str)] = &[
    (162, "NumLock"), (163, "KP 7"), (164, "KP 4"), (165, "KP 1"),
    (170, "KP /"), (171, "KP 8"), (172, "KP 5"), (173, "KP 2"), (174, "KP 0"),
    (178, "KP *"), (179, "KP 9"), (180, "KP 6"), (181, "KP 3"), (182, "KP ."),
    (186, "KP -"), (187, "KP +"), (189, "KP Enter"),
];

/// The two keys that an ANSI board doesn't have.
const ISO_ONLY: [&str; 2] = ["#", "\\ (ISO)"];

/// The keyboards with a table of their keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Board {
    ProS,
    /// The Pro L and the Pro L White.
    ProL,
    Mk750,
    Sk630,
    Sk650,
}

/// Where a key sits on Candela's grid: the grid's place for its name, and places of
/// their own for the keys the grid has no name for.
fn place(name: &str) -> Option<(u8, u8)> {
    Some(match name {
        RIGHT_OF_ALT => (5, 12),
        LEFT_OF_CTRL => (5, 13),
        // Above the number block: row 0's last four cells, where the grid puts such
        // keys. The MK750's media keys in the order of their numbers, as the
        // description doesn't give their places.
        "Profile 1" | "Previous track" => (0, 18),
        "Profile 2" | "Next track" => (0, 19),
        "Profile 3" | "Play" => (0, 20),
        "Profile 4" | "Mute" => (0, 21),
        _ => return razer_key(name),
    })
}

/// A board's keys and their LED numbers.
fn table(board: Board) -> Vec<(u8, &'static str)> {
    match board {
        Board::ProS => PRO_S.to_vec(),
        Board::ProL => PRO_L.to_vec(),
        Board::Mk750 => MK750.to_vec(),
        Board::Sk630 => SK630.to_vec(),
        Board::Sk650 => [SK630, SK650_NUMBERS].concat(),
    }
}

/// Every LED number of a board: its keys', and the MK750's light bar's.
pub(crate) fn numbers(board: Board) -> impl Iterator<Item = u8> {
    let bar: &'static [u8] = if board == Board::Mk750 { &MK750_BAR } else { &[] };
    table(board).into_iter().map(|(led, _)| led).chain(bar.iter().copied())
}

/// A keyboard's zones, and the LED number of each of their LEDs, zone after zone.
/// `ansi`: the board says that it has the ANSI arrangement; any other keeps every
/// key of the table.
pub(crate) fn zones(board: Board, ansi: bool) -> (Vec<ZoneInfo>, Vec<u8>) {
    let (zone, mut leds) = matrix(&table(board), ansi);
    let mut zones = vec![zone];
    if board == Board::Mk750 {
        zones.push(ZoneInfo::new("Light bar", MK750_BAR.len(), ZoneLayout::Linear));
        leds.extend(MK750_BAR);
    }
    (zones, leds)
}

/// The zone of the keys of `table`, and the LED number of each.
fn matrix(table: &[(u8, &str)], ansi: bool) -> (ZoneInfo, Vec<u8>) {
    let mut keys: Vec<(u8, u8, u8, &str)> = table
        .iter()
        .filter(|(_, name)| !(ansi && ISO_ONLY.contains(name)))
        .filter_map(|&(led, name)| place(name).map(|(row, col)| (row, col, led, name)))
        .collect();
    keys.sort_unstable_by_key(|&(row, col, _, name)| (ADDED.contains(&name), row, col));
    let width = keys.iter().map(|k| usize::from(k.1) + 1).max().unwrap_or(1);
    let height = keys.iter().map(|k| usize::from(k.0) + 1).max().unwrap_or(1);
    let mut map = vec![None; width * height];
    for (i, k) in keys.iter().enumerate() {
        map[usize::from(k.0) * width + usize::from(k.1)] = Some(i as u16);
    }
    let layout = ZoneLayout::Matrix {
        width: width as u16,
        height: height as u16,
        map,
    };
    let mut zone = ZoneInfo::new("Keys", keys.len(), layout);
    zone.led_names = keys.iter().map(|k| k.3.to_string()).collect();
    (zone, keys.iter().map(|k| k.2).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    const BOARDS: [Board; 5] = [Board::ProS, Board::ProL, Board::Mk750, Board::Sk630, Board::Sk650];

    /// The LED number of the key called `name`, and its cell.
    fn key(board: Board, name: &str) -> (u8, (u8, u8)) {
        let (zones, leds) = zones(board, false);
        let i = zones[0].led_names.iter().position(|n| n == name).unwrap();
        let ZoneLayout::Matrix { width, map, .. } = &zones[0].layout else {
            panic!("a keyboard is a matrix");
        };
        let cell = map.iter().position(|&m| m == Some(i as u16)).unwrap();
        let width = usize::from(*width);
        (leds[i], ((cell / width) as u8, (cell % width) as u8))
    }

    /// Now for the later boards too, whose tables hold names the grid lacks: a key
    /// without a place would be left out unseen.
    #[test]
    fn every_key_has_a_place_and_a_number_of_its_own() {
        for board in BOARDS {
            let count = table(board).len();
            let later = !matches!(board, Board::ProS | Board::ProL);
            // The later boards are only ever drawn with their European tables.
            for ansi in if later { vec![false] } else { vec![false, true] } {
                let (zones, leds) = zones(board, ansi);
                let zone = &zones[0];
                let want = count - if ansi { 2 } else { 0 };
                assert_eq!(zone.led_count, want, "{board:?}");
                let ZoneLayout::Matrix { map, .. } = &zone.layout else {
                    panic!("a keyboard is a matrix");
                };
                // Two keys on one cell would hide one of them.
                assert_eq!(map.iter().flatten().count(), want);
                assert_eq!(zone.led_names.iter().collect::<BTreeSet<_>>().len(), want);
                let all = zones.iter().map(|z| z.led_count).sum::<usize>();
                assert_eq!(leds.len(), all);
                assert_eq!(leds.iter().collect::<BTreeSet<_>>().len(), all);
                if !ansi {
                    let known: BTreeSet<u8> = numbers(board).collect();
                    assert_eq!(leds.iter().copied().collect::<BTreeSet<u8>>(), known);
                }
                // The frame reaches 0 to 127; the later boards' others go one by one,
                // up to the highest number of 16.5.
                let top = match board {
                    Board::ProS | Board::ProL => 127,
                    Board::Mk750 => 151,
                    Board::Sk630 => 158,
                    Board::Sk650 => 189,
                };
                assert!(leds.iter().all(|&l| l <= top), "{board:?}");
                assert_eq!(leds.contains(&top), later, "{board:?}");
            }
        }
    }

    #[test]
    fn the_keys_are_section_9s() {
        let at = |board, name: &str| key(board, name).0;
        assert_eq!(
            [at(Board::ProS, "`"), at(Board::ProS, "Esc"), at(Board::ProS, "F9")],
            [0, 96, 114]
        );
        assert_eq!(
            [at(Board::ProL, "Esc"), at(Board::ProL, "KP -"), at(Board::ProL, "`")],
            [11, 118, 14]
        );
    }

    /// Keys' names and their places in the zone.
    type Places = &'static [(&'static str, usize)];

    /// Some keys' places in the zone and names at 8825ba58, before 16.6: the board,
    /// whether ANSI, and the keys.
    #[rustfmt::skip]
    const BEFORE: [(Board, bool, Places); 3] = [
        (Board::ProL, false, &[("Esc", 0), ("`", 16), ("Tab", 37), ("Space", 96), ("Fn", 98), ("Menu", 99),
            ("KP .", 105)]),
        (Board::ProL, true, &[("Esc", 0), ("`", 16), ("Tab", 37), ("Space", 94), ("Fn", 96), ("Menu", 97),
            ("KP .", 103)]),
        (Board::ProS, false, &[("Esc", 0), ("`", 16), ("Tab", 33), ("Space", 81), ("Fn", 83), ("Menu", 84)]),
    ];

    /// A layer's chosen keys are kept by their place in the zone: the Pro S's and
    /// Pro L's keys stay where they were.
    #[test]
    fn the_pro_s_and_pro_l_keep_the_places_of_their_keys() {
        for (board, ansi, places) in BEFORE {
            let (zones, _) = zones(board, ansi);
            for &(name, at) in places {
                assert_eq!(zones[0].led_names[at], name, "{board:?} {ansi}");
            }
        }
    }

    #[test]
    fn the_pro_ls_four_keys_above_the_number_block_are_16_6s() {
        let names = ["Profile 1", "Profile 2", "Profile 3", "Profile 4"];
        assert_eq!(
            names.map(|n| key(Board::ProL, n)),
            [(101, (0, 18)), (109, (0, 19)), (117, (0, 20)), (119, (0, 21))]
        );
        // After the keys it had before.
        for (ansi, first) in [(false, 106), (true, 104)] {
            let (zones, _) = zones(Board::ProL, ansi);
            assert_eq!(zones[0].led_names[first..], names);
        }
    }

    /// Question 14: on the later boards which of the two is Fn isn't known, so
    /// neither is called that. The Pro S and Pro L keep their names.
    #[test]
    fn the_two_keys_right_of_right_alt_are_named_by_their_place_on_the_later_boards() {
        for (board, first, second) in [
            (Board::Mk750, 95, 60),
            (Board::Sk630, 102, 110),
            (Board::Sk650, 102, 110),
        ] {
            assert_eq!(key(board, "Right Alt").1, (5, 11));
            assert_eq!(key(board, RIGHT_OF_ALT), (first, (5, 12)), "{board:?}");
            assert_eq!(key(board, LEFT_OF_CTRL), (second, (5, 13)), "{board:?}");
            assert_eq!(key(board, "Right Ctrl").1, (5, 14));
            let (zones, _) = zones(board, false);
            let named = |n: &String| ["Fn", "Menu", "Right Win"].contains(&n.as_str());
            assert!(!zones[0].led_names.iter().any(named));
        }
        for (board, fn_key, menu) in [(Board::ProS, 60, 95), (Board::ProL, 78, 61)] {
            assert_eq!(key(board, "Fn"), (fn_key, (5, 12)));
            assert_eq!(key(board, "Menu"), (menu, (5, 13)));
            let (zones, _) = zones(board, false);
            assert!(!zones[0].led_names.iter().any(|n| n.as_str() == RIGHT_OF_ALT));
        }
    }

    #[test]
    fn the_later_boards_are_16_5s() {
        let at = |board, name: &str| key(board, name).0;
        let mk750 = ["`", "KP 0", "#", "Mute"].map(|n| at(Board::Mk750, n));
        assert_eq!(mk750, [0, 71, 119, 111]);
        assert_eq!(
            [at(Board::Sk630, "Esc"), at(Board::Sk630, "Backspace"), at(Board::Sk630, "Right")],
            [9, 130, 158]
        );
        // The SK650 is the SK630 with a number block.
        let (sk630, _) = zones(Board::Sk630, false);
        let (sk650, _) = zones(Board::Sk650, false);
        assert_eq!(sk650[0].led_count, sk630[0].led_count + 17);
        assert_eq!([at(Board::Sk650, "Backspace"), at(Board::Sk650, "KP Enter")], [130, 189]);
        // The MK750's light bar, from the left: places 1 and 20, and none for 5 and 16.
        let (mk750, leds) = zones(Board::Mk750, false);
        assert_eq!(mk750.len(), 2);
        assert_eq!((mk750[1].name.as_str(), mk750[1].led_count), ("Light bar", 18));
        let bar = &leds[mk750[0].led_count..];
        assert_eq!((bar[0], bar[3], bar[4], bar[17]), (128, 141, 142, 138));
        for board in [Board::ProS, Board::ProL, Board::Sk630, Board::Sk650] {
            assert_eq!(zones(board, false).0.len(), 1);
        }
    }
}
