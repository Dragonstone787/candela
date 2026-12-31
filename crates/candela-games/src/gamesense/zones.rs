//! Where GameSense's device types and zones are on Candela's grids. A game names a kind
//! of device and a zone of it ("the function keys of a keyboard with a light per key",
//! "zone two of anything with two zones"); each is a list of cells, in the order in which
//! a bar fills them.

use crate::chroma::canvas::{Spot, Surface};
use candela_core::ChromaDevice;

/// The keys of GameSense's groups, by the names [`Spot::key`] knows, in their order.
const FUNCTION_KEYS: &[&str] = &["f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8", "f9", "f10", "f11", "f12"];
const NUMBER_KEYS: &[&str] = &["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"];
const Q_ROW: &[&str] = &["q", "w", "e", "r", "t", "y", "u", "i", "o", "p"];
const A_ROW: &[&str] = &["a", "s", "d", "f", "g", "h", "j", "k", "l", ";"];
const Z_ROW: &[&str] = &["z", "x", "c", "v", "b", "n", "m", ",", ".", "/"];
const MAIN: &[&str] = &[
    "`", "1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "-", "=", "backspace", //
    "tab", "q", "w", "e", "r", "t", "y", "u", "i", "o", "p", "[", "]", "\\", //
    "caps", "a", "s", "d", "f", "g", "h", "j", "k", "l", ";", "'", "#", "enter", //
    "lshift", "iso\\", "z", "x", "c", "v", "b", "n", "m", ",", ".", "/", "rshift", //
    "lctrl", "lwin", "lalt", "space", "ralt", "fn", "menu", "rctrl",
];
const NAV: &[&str] = &["print", "scroll", "pause", "insert", "home", "pageup", "delete", "end", "pagedown"];
const ARROWS: &[&str] = &["right", "left", "down", "up"];
const PAD: &[&str] = &[
    "numlock", "kp/", "kp*", "kp-", "kp7", "kp8", "kp9", "kp+", "kp4", "kp5", "kp6", "kp1", "kp2", "kp3", "kpenter", "kp0", "kp.",
];
const PAD_NUMBERS: &[&str] = &["kp1", "kp2", "kp3", "kp4", "kp5", "kp6", "kp7", "kp8", "kp9"];

/// Single keys whose names differ from [`Spot::key`]'s.
const KEYS: &[(&str, &str)] = &[
    ("return", "enter"),
    ("dash", "-"),
    ("l-bracket", "["),
    ("r-bracket", "]"),
    ("backslash", "\\"),
    ("pound", "#"),
    ("backquote", "`"),
    ("scrolllock", "scroll"),
    ("l-ctrl", "lctrl"),
    ("l-shift", "lshift"),
    ("l-alt", "lalt"),
    ("l-win", "lwin"),
    ("r-ctrl", "rctrl"),
    ("r-shift", "rshift"),
    ("r-alt", "ralt"),
    ("r-win", "rwin"),
    ("win-menu", "menu"),
    ("ss-key", "fn"),
    ("keypad-num-lock", "numlock"),
    ("keypad-divide", "kp/"),
    ("keypad-times", "kp*"),
    ("keypad-minus", "kp-"),
    ("keypad-plus", "kp+"),
    ("keypad-enter", "kpenter"),
    ("keypad-period", "kp."),
];

/// The keys' names by USB's numbers for them, from 4 on (HID usage tables, keyboard page).
const HID: &[&str] = &[
    "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q", "r", "s", "t", "u", "v", "w", "x", "y", "z", //
    "1", "2", "3", "4", "5", "6", "7", "8", "9", "0", //
    "enter", "esc", "backspace", "tab", "space", "-", "=", "[", "]", "\\", "#", ";", "'", "`", ",", ".", "/", "caps", //
    "f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8", "f9", "f10", "f11", "f12", //
    "print", "scroll", "pause", "insert", "home", "pageup", "delete", "end", "pagedown", "right", "left", "down", "up", //
    "numlock", "kp/", "kp*", "kp-", "kp+", "kpenter", "kp1", "kp2", "kp3", "kp4", "kp5", "kp6", "kp7", "kp8", "kp9", "kp0", "kp.", //
    "iso\\", "menu",
];
/// The same from 224 on.
const HID_MODIFIERS: &[&str] = &["lctrl", "lshift", "lalt", "lwin", "rctrl", "rshift", "ralt", "rwin"];

/// A key by its USB number. SteelSeries' own numbers for its extra keys aren't known.
pub fn hid_key(code: u64) -> Option<Spot> {
    let code = usize::try_from(code).ok()?;
    let name = match code {
        224.. => HID_MODIFIERS.get(code - 224),
        4.. => HID.get(code - 4),
        _ => None,
    }?;
    Spot::key(name)
}

/// The first column of the grid holds the macro keys.
fn macro_keys(from: u8) -> Vec<Spot> {
    (from..6).map(|row| Spot { on: Surface::Device(ChromaDevice::Keyboard), row, col: 0 }).collect()
}

pub(super) fn keys(names: &[&str]) -> Vec<Spot> {
    names.iter().filter_map(|n| Spot::key(n)).collect()
}

/// A zone of a keyboard with a light per key.
fn key_zone(zone: &str) -> Option<Vec<Spot>> {
    Some(match zone {
        "function-keys" => keys(FUNCTION_KEYS),
        "number-keys" => keys(NUMBER_KEYS),
        "q-row" => keys(Q_ROW),
        "a-row" => keys(A_ROW),
        "z-row" => keys(Z_ROW),
        "main-keyboard" => keys(MAIN),
        "nav-cluster" => keys(NAV),
        "arrows" => keys(ARROWS),
        "keypad" => keys(PAD),
        "keypad-nums" => keys(PAD_NUMBERS),
        "macro-keys" => macro_keys(1),
        "all-macro-keys" => macro_keys(0),
        "all" => Surface::Device(ChromaDevice::Keyboard).cells().collect(),
        _ => {
            if let Some(n) = zone.strip_prefix('m').and_then(|n| n.parse::<u8>().ok()).filter(|n| *n < 6) {
                return Some(vec![macro_keys(0)[usize::from(n)]]);
            }
            let digit = zone.strip_prefix("keyboard-").or_else(|| zone.strip_prefix("keypad-")).filter(|d| d.len() == 1);
            let name = match (KEYS.iter().find(|(theirs, _)| *theirs == zone), digit) {
                (Some((_, ours)), _) => (*ours).to_string(),
                (None, Some(d)) if zone.starts_with("keypad-") => format!("kp{d}"),
                (None, Some(d)) => d.to_string(),
                (None, None) => zone.to_string(),
            };
            vec![Spot::key(&name)?]
        }
    })
}

/// The rows of a mouse's grid: whatever sits in its front half goes with the wheel, the
/// rest with the logo, so every light of any mouse has its part.
fn mouse_rows(rows: std::ops::Range<u8>) -> Vec<Spot> {
    Surface::Device(ChromaDevice::Mouse).cells().filter(|s| rows.contains(&s.row)).collect()
}

/// Zone `zone` (from 0) of `of` on everything that has zones in a row: strips, fans and
/// the board, a mouse from front to back, a mouse mat along its edge, the two sides of
/// a headset.
fn run(zone: u8, of: u8) -> Vec<Spot> {
    let surfaces = [
        Surface::Rest,
        Surface::Device(ChromaDevice::Mouse),
        Surface::Device(ChromaDevice::Mousepad),
        Surface::Device(ChromaDevice::Headset),
    ];
    surfaces.into_iter().flat_map(|s| s.part(zone, of)).collect()
}

const NUMBERS: [&str; 20] = [
    "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen", "fourteen",
    "fifteen", "sixteen", "seventeen", "eighteen", "nineteen", "twenty",
];
const TENS: [&str; 8] = ["twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];

/// A zone's number, from 1, by its English word: `one` to `one-hundred-three`.
pub fn number(word: &str) -> Option<u8> {
    if let Some(i) = NUMBERS.iter().position(|n| *n == word) {
        return Some(i as u8 + 1);
    }
    if let Some(rest) = word.strip_prefix("one-hundred") {
        return Some(100 + if rest.is_empty() { 0 } else { number(rest.strip_prefix('-')?).filter(|n| *n < 100)? });
    }
    let (tens, ones) = word.split_once('-').map_or((word, None), |(t, o)| (t, Some(o)));
    let tens = (TENS.iter().position(|t| *t == tens)? as u8 + 2) * 10;
    Some(tens + ones.map_or(Some(0), |o| number(o).filter(|n| *n < 10))?)
}

/// What a handler's `device-type` stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A light per key.
    Keys,
    /// A keyboard with a few zones.
    Keyboard,
    Mouse,
    Headset,
    /// This many zones; `None` for whatever has the zone.
    Zones(Option<u8>),
    Indicator,
    /// A screen or a motor: nothing to light.
    NoLight,
}

impl Kind {
    pub fn of(device_type: &str) -> Option<Kind> {
        Some(match device_type {
            "rgb-per-key-zones" => Kind::Keys,
            "keyboard" => Kind::Keyboard,
            "mouse" => Kind::Mouse,
            "headset" => Kind::Headset,
            "indicator" => Kind::Indicator,
            "rgb-zoned-device" => Kind::Zones(None),
            "tactile" => Kind::NoLight,
            t if t == "screened" || t.starts_with("screened-") => Kind::NoLight,
            t => Kind::Zones(Some(t.strip_prefix("rgb-")?.strip_suffix("-zone")?.parse().ok().filter(|n| *n > 0)?)),
        })
    }

    /// The cells of a zone; `None` for one it doesn't have. `of` is how many zones there
    /// are where the kind doesn't say.
    pub fn zone(self, zone: &str, of: u8) -> Option<Vec<Spot>> {
        match self {
            Kind::Keys => key_zone(zone),
            Kind::Keyboard => match zone {
                "function-keys" | "main-keyboard" | "keypad" | "number-keys" | "macro-keys" => key_zone(zone),
                _ => None,
            },
            Kind::Mouse => match zone {
                "wheel" => Some(mouse_rows(0..5)),
                "logo" => Some(mouse_rows(5..9)),
                // A wireless mouse's dock, which Candela's devices haven't.
                "base" => Some(Vec::new()),
                _ => None,
            },
            Kind::Headset => (zone == "earcups").then(|| Surface::Device(ChromaDevice::Headset).cells().collect()),
            Kind::Indicator => (zone == "one").then(|| Surface::Device(ChromaDevice::ChromaLink).cells().collect()),
            Kind::Zones(n) => number(zone).filter(|z| n.is_none_or(|n| *z <= n)).map(|z| run(z - 1, n.unwrap_or(of))),
            Kind::NoLight => Some(Vec::new()),
        }
    }
}

/// Which column of a game's picture of a keyboard (6 rows of 22) each cell of Candela's
/// shows. Unverified: SteelSeries never said which key gets which cell. A keyboard is 15
/// keys, three for the arrows' block and four for the number pad wide, which makes 22,
/// so here a cell is taken as the place of one key's width. Candela's grid (Razer's) has
/// a column for macro keys first and the main block's keys one after the other.
const PICTURE_COLUMN: [[u8; 15]; 6] = [
    [0, 0, 1, 2, 3, 4, 5, 7, 8, 9, 10, 11, 12, 13, 14],
    [0, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 14],
    [0, 0, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14],
    [0, 0, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 13],
    [0, 1, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13],
    [0, 0, 1, 3, 4, 5, 6, 6, 7, 8, 9, 10, 11, 13, 14],
];

/// How many colours a game's picture of a keyboard has.
pub const PICTURE: usize = 132;

/// Each cell of the keyboard with the number of the picture's colour it shows.
pub fn picture() -> impl Iterator<Item = (Spot, usize)> {
    Surface::Device(ChromaDevice::Keyboard).cells().map(|s| {
        let (row, col) = (usize::from(s.row), usize::from(s.col));
        (s, row * 22 + PICTURE_COLUMN[row].get(col).map_or(col, |c| usize::from(*c)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_has_a_cell() {
        for group in [FUNCTION_KEYS, NUMBER_KEYS, Q_ROW, A_ROW, Z_ROW, MAIN, NAV, ARROWS, PAD, PAD_NUMBERS, HID, HID_MODIFIERS] {
            for name in group {
                assert!(Spot::key(name).is_some(), "{name}");
            }
        }
        for (theirs, _) in KEYS {
            assert_eq!(key_zone(theirs).unwrap().len(), 1, "{theirs}");
        }
        for name in ["a", "z", "escape", "backspace", "tab", "spacebar", "equal", "semicolon", "quote", "comma", "period", "slash", "caps", "f1",
            "f12", "printscreen", "pause", "insert", "home", "pageup", "delete", "end", "pagedown", "rightarrow", "leftarrow", "downarrow",
            "uparrow", "keyboard-0", "keyboard-9", "keypad-0", "keypad-9", "m0", "m5", "logo"]
        {
            assert_eq!(key_zone(name).map(|z| z.len()), Some(1), "{name}");
        }
        assert_eq!((key_zone("m6"), key_zone("nonsense"), key_zone("")), (None, None, None));
        assert_eq!(key_zone("keypad-7"), Some(vec![Spot::key("kp7").unwrap()]));
        assert_eq!(key_zone("keyboard-7"), Some(vec![Spot::key("7").unwrap()]));
    }

    #[test]
    fn keys_by_their_usb_number() {
        let key = |code| hid_key(code).map(|s| (s.row, s.col));
        // W, A, S, D as SteelSeries' own example numbers them.
        assert_eq!([26, 4, 22, 7].map(key), [Some((2, 3)), Some((3, 2)), Some((3, 3)), Some((3, 4))]);
        assert_eq!([30, 39, 40, 41, 57, 58, 69].map(key), ["1", "0", "enter", "esc", "caps", "f1", "f12"].map(razer));
        assert_eq!([79, 82, 83, 88, 89, 98, 99, 101].map(key), ["right", "up", "numlock", "kpenter", "kp1", "kp0", "kp.", "menu"].map(razer));
        assert_eq!([224, 229, 231].map(key), ["lctrl", "rshift", "rwin"].map(razer));
        assert_eq!([0, 3, 102, 223, 232, u64::MAX].map(key), [None; 6]);

        fn razer(name: &str) -> Option<(u8, u8)> {
            candela_core::chroma::razer_key(name)
        }
    }

    #[test]
    fn zones_are_counted_in_words() {
        for (word, n) in [("one", 1), ("twelve", 12), ("twenty", 20), ("twenty-one", 21), ("ninety-nine", 99), ("one-hundred", 100), ("one-hundred-three", 103)] {
            assert_eq!(number(word), Some(n), "{word}");
        }
        for word in ["", "zero", "twenty-", "twenty-ten", "one-hundred-", "one-hundredone", "one-hundred-one-hundred", "ninety-nine-one"] {
            assert_eq!(number(word), None, "{word}");
        }
    }

    #[test]
    fn zones_in_a_row_share_every_device() {
        // Two zones: the wheel's half and the logo's, left and right.
        let all: Vec<Vec<Spot>> = (0..2).map(|z| run(z, 2)).collect();
        assert_eq!(all[0].len() + all[1].len(), 64 + 63 + 15 + 5);
        assert!(all[0].contains(&Spot { on: Surface::Device(ChromaDevice::Mouse), row: 2, col: 3 }));
        assert!(all[1].contains(&Spot { on: Surface::Device(ChromaDevice::Mouse), row: 7, col: 3 }));
        for of in [1u8, 2, 3, 5, 8, 12, 17, 24, 103] {
            for zone in 0..of {
                let spots = run(zone, of);
                for on in [Surface::Rest, Surface::Device(ChromaDevice::Mousepad), Surface::Device(ChromaDevice::Mouse)] {
                    assert!(spots.iter().any(|s| s.on == on), "zone {zone} of {of} on {on:?}");
                }
            }
        }
        // One that counts more zones than it was said to have.
        assert_eq!(run(3, 1), run(3, 4));
    }

    #[test]
    fn a_picture_covers_the_keyboard() {
        let cells: Vec<_> = picture().collect();
        assert_eq!(cells.len(), 132);
        let of = |name: &str| cells.iter().find(|(s, _)| Some(*s) == Spot::key(name)).unwrap().1;
        assert_eq!([of("esc"), of("f5"), of("1"), of("kp-"), of("rctrl"), of("kp.")], [0, 7, 22 + 1, 22 + 21, 110 + 14, 110 + 20]);
        assert!(cells.iter().all(|(s, i)| i / 22 == usize::from(s.row)));
    }

    #[test]
    fn device_types() {
        assert_eq!(Kind::of("rgb-24-zone"), Some(Kind::Zones(Some(24))));
        assert_eq!(Kind::of("screened-128x40"), Some(Kind::NoLight));
        for unknown in ["", "toaster", "rgb-0-zone", "rgb--zone", "rgb-x-zone"] {
            assert_eq!(Kind::of(unknown), None, "{unknown}");
        }
        assert_eq!(Kind::Zones(Some(2)).zone("three", 2), None);
        assert_eq!(Kind::Keyboard.zone("q-row", 1), None, "only with a light per key");
        assert_eq!(Kind::Mouse.zone("base", 1), Some(Vec::new()));
    }
}
