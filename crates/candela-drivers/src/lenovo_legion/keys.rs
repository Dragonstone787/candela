//! The keys of Lenovo's per-key keyboards (section 9 of
//! `docs/protocols/lenovo-legion.md`): their names by code, and where the LEDs of
//! the 2020 and 2021 keyboards sit. The positions are Candela's own, in key
//! widths, as the description gives only the order of the LEDs.

use candela_core::{DeviceError, DeviceOption, DeviceResult, OPTION_GROUP_LAYOUT};
use candela_core::{ZoneInfo, ZoneLayout};

/// Which keys a keyboard has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Keys {
    Ansi,
    Iso,
    Jis,
}

pub(super) const OPTION_KEYS: &str = "key_layout";
const DETECTED: &str = "Detected";
const CHOICES: [(&str, Keys); 3] = [("ANSI", Keys::Ansi), ("ISO", Keys::Iso), ("JIS", Keys::Jis)];

/// The layout option: detection has been wrong on real ISO keyboards.
pub(super) fn option(picked: Option<Keys>) -> DeviceOption {
    let names: Vec<&str> = std::iter::once(DETECTED)
        .chain(CHOICES.iter().map(|c| c.0))
        .collect();
    let value = CHOICES
        .iter()
        .find(|c| Some(c.1) == picked)
        .map_or(DETECTED, |c| c.0);
    DeviceOption::choice(
        OPTION_KEYS,
        "Keyboard layout",
        "Which keys the keyboard has, if it was detected wrong.",
        &names,
        value,
        DETECTED,
    )
    .in_group(OPTION_GROUP_LAYOUT)
}

/// The layout a value of [`option`] stands for; `None`: the detected one.
pub(super) fn picked(key: &str, value: &serde_json::Value) -> DeviceResult<Option<Keys>> {
    if key != OPTION_KEYS {
        return Err(DeviceError::Unsupported(format!("no option {key}")));
    }
    let value = option(None).check(value)?;
    Ok(CHOICES
        .iter()
        .find(|c| Some(c.0) == value.as_str())
        .map(|c| c.1))
}

/// The keys that every layout has, by code.
const NAMES: &[(u8, &[&str])] = &[
    (
        0x01,
        &[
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
            "Insert",
            "Print Screen",
            "Delete",
            "Home",
            "End",
            "Page Up",
            "Page Down",
        ],
    ),
    (
        0x16,
        &[
            "`", "1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "-", "=",
        ],
    ),
    (0x26, &["Num Lock", "KP /", "KP *", "KP -"]),
    (0x38, &["Backspace"]),
    (0x40, &["Tab"]),
    (
        0x42,
        &[
            "Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P", "[", "]", "\\", "KP 7", "KP 8",
            "KP 9",
        ],
    ),
    (0x55, &["Caps Lock"]),
    (0x58, &["D", "F", "G", "K", "L", ";"]),
    (0x5F, &["'"]),
    (0x68, &["KP +"]),
    (0x6A, &["Left Shift"]),
    (
        0x6D,
        &["A", "S", "C", "V", "H", "J", "M", ",", ".", "/", "Enter"],
    ),
    (0x79, &["KP 4"]),
    (0x7B, &["KP 5", "KP 6"]),
    (0x7F, &["Left Ctrl", "Fn"]),
    (0x82, &["Z", "X"]),
    (0x87, &["B", "N"]),
    (0x8D, &["Right Shift", "KP 1"]),
    (0x90, &["KP 2"]),
    (0x92, &["KP 3"]),
    (0x96, &["Left Win", "Left Alt", "Space"]),
    (0x9A, &["Right Alt", "Right Ctrl", "Left", "Up"]),
    (0x9F, &["Down"]),
    (0xA1, &["Right"]),
    (0xA3, &["KP 0"]),
    (0xA5, &["KP ."]),
    (0xA7, &["KP Enter"]),
];

/// A Spectrum key's name by its code (bank 00).
pub(super) fn name(code: u8, keys: Keys) -> String {
    let own = match (keys, code) {
        (Keys::Iso | Keys::Jis, 0x4E) => Some("\\ (ISO)"),
        (Keys::Iso, 0xA8) => Some("# (ISO)"),
        (Keys::Jis, 0xA8) => Some("Yen"),
        (Keys::Jis, 0x60) => Some("@"),
        (Keys::Jis, 0xA9) => Some("Muhenkan"),
        (Keys::Jis, 0xAA) => Some("Henkan"),
        (Keys::Jis, 0xAB) => Some("Kana"),
        _ => None,
    };
    own.or_else(|| {
        NAMES
            .iter()
            .find_map(|(first, names)| names.get(usize::from(code.checked_sub(*first)?)).copied())
    })
    .map_or_else(|| format!("Key {code:02X}"), str::to_string)
}

/// Which layout a Spectrum keyboard's key codes tell.
pub(super) fn from_codes(codes: &[u16]) -> Keys {
    if codes.contains(&0xA9) {
        Keys::Jis
    } else if codes.contains(&0xA8) {
        Keys::Iso
    } else {
        Keys::Ansi
    }
}

// --- The 2020 and 2021 keyboards -------------------------------------------------

/// One LED of a keyboard, at the middle of what it lights.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Led {
    pub number: u8,
    pub name: String,
    pub at: (f32, f32),
}

#[derive(Default)]
struct Board(Vec<Led>);

impl Board {
    fn put(&mut self, number: u8, name: &str, x: f32, y: f32) {
        self.0.push(Led {
            number,
            name: name.to_string(),
            at: (x, y),
        });
    }

    /// Keys next to each other whose LEDs count up from `first`.
    fn row(&mut self, first: u8, names: &[&str], x: f32, y: f32) {
        for (i, name) in names.iter().enumerate() {
            self.put(first + i as u8, name, x + i as f32, y);
        }
    }

    /// The same for keys with two symbols, which have an LED under each.
    fn pairs(&mut self, upper: u8, lower: u8, names: &[&str], x: f32, y: f32) {
        for (i, name) in names.iter().enumerate() {
            let (i, x) = (i as u8, x + i as f32);
            self.pair(upper + i, lower + i, name, x, y);
        }
    }

    fn pair(&mut self, upper: u8, lower: u8, name: &str, x: f32, y: f32) {
        self.put(upper, name, x, y - 0.2);
        self.put(lower, &format!("{name} (lower)"), x, y + 0.2);
    }

    fn remove(&mut self, numbers: &[u8]) {
        self.0.retain(|l| !numbers.contains(&l.number));
    }

    /// Gives LEDs another key's name and place.
    fn move_to(&mut self, number: u8, name: &str, x: f32, y: f32) {
        self.remove(&[number]);
        self.put(number, name, x, y);
    }
}

/// The LEDs of a 2020 or 2021 per-key keyboard, by row from the top. ISO and JIS
/// follow the lists of section 9.2, which give one LED fewer than its totals
/// (section 14, question 14).
pub(super) fn board(keys: Keys) -> Vec<Led> {
    let mut b = Board::default();
    b.row(0x01, NAMES[0].1, 0.0, 0.0);

    b.pairs(0x16, 0x2B, NAMES[1].1, 0.0, 1.0);
    b.put(0x38, "Backspace", 13.0, 1.0);
    b.put(0x39, "Backspace (middle)", 13.5, 1.0);
    b.put(0x3A, "Backspace (right)", 14.0, 1.0);
    b.pair(0x26, 0x3B, "Num Lock", 16.0, 1.0);
    b.row(0x27, &["KP /", "KP *", "KP -"], 17.0, 1.0);

    b.put(0x40, "Tab", 0.2, 2.0);
    b.row(
        0x42,
        &["Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P"],
        1.5,
        2.0,
    );
    b.pairs(0x4C, 0x61, &["[", "]", "\\"], 11.5, 2.0);
    b.pairs(0x4F, 0x64, &["KP 7", "KP 8", "KP 9"], 16.0, 2.0);
    b.put(0x67, "KP +", 19.0, 2.0);
    b.put(0x68, "KP + (lower)", 19.0, 3.0);

    b.put(0x55, "Caps Lock", 0.0, 3.0);
    b.put(0x56, "Caps Lock (middle)", 0.4, 3.0);
    b.put(0x57, "Caps Lock (right)", 0.8, 3.0);
    let home = [
        (0x6D, "A"),
        (0x6E, "S"),
        (0x58, "D"),
        (0x59, "F"),
        (0x5A, "G"),
        (0x71, "H"),
        (0x72, "J"),
        (0x5B, "K"),
        (0x5C, "L"),
    ];
    for (i, (n, name)) in home.into_iter().enumerate() {
        b.put(n, name, 1.75 + i as f32, 3.0);
    }
    b.pair(0x5D, 0x5E, ";", 10.75, 3.0);
    b.pair(0x5F, 0x60, "'", 11.75, 3.0);
    b.put(0x77, "Enter", 13.0, 3.0);
    b.put(0x78, "Enter (right)", 14.0, 3.0);
    b.pair(0x79, 0x7D, "KP 4", 16.0, 3.0);
    b.put(0x7B, "KP 5", 17.0, 3.0);
    b.pair(0x7C, 0x7A, "KP 6", 18.0, 3.0);

    b.put(0x6A, "Left Shift", 0.0, 4.0);
    b.put(0x6B, "Left Shift (right)", 1.0, 4.0);
    let bottom = [
        (0x82, "Z"),
        (0x83, "X"),
        (0x6F, "C"),
        (0x70, "V"),
        (0x87, "B"),
        (0x88, "N"),
        (0x73, "M"),
    ];
    for (i, (n, name)) in bottom.into_iter().enumerate() {
        b.put(n, name, 2.25 + i as f32, 4.0);
    }
    b.pairs(0x74, 0x89, &[",", ".", "/"], 9.25, 4.0);
    b.put(0x8D, "Right Shift", 13.0, 4.0);
    b.put(0xA2, "Right Shift (right)", 14.0, 4.0);
    b.pair(0x8E, 0x8F, "KP 1", 16.0, 4.0);
    b.pair(0x90, 0x91, "KP 2", 17.0, 4.0);
    b.pair(0x92, 0x93, "KP 3", 18.0, 4.0);
    b.put(0xA7, "KP Enter", 19.0, 4.0);
    b.put(0xA8, "KP Enter (lower)", 19.0, 5.0);

    b.put(0x7F, "Left Ctrl", 0.0, 5.0);
    b.put(0x80, "Fn", 1.1, 5.0);
    b.put(0x96, "Left Win", 2.2, 5.0);
    b.put(0x97, "Left Alt", 3.3, 5.0);
    b.put(0x98, "Space", 5.2, 5.0);
    b.put(0x99, "Space (right)", 7.2, 5.0);
    b.put(0x9A, "Right Alt", 9.3, 5.0);
    b.put(0x9B, "Right Ctrl", 10.4, 5.0);
    // Where the brightness keys sit in the arrow cluster isn't known (section 14,
    // question 21): above Left and Right here.
    b.put(0x9E, "Brightness up", 12.5, 4.9);
    b.put(0x9D, "Up", 13.5, 4.9);
    b.put(0xA0, "Brightness down", 14.5, 4.9);
    b.put(0x9C, "Left", 12.5, 5.4);
    b.put(0x9F, "Down", 13.5, 5.4);
    b.put(0xA1, "Right", 14.5, 5.4);
    b.pair(0xA3, 0xA4, "KP 0", 16.5, 5.0);
    b.pair(0xA5, 0xA6, "KP .", 18.0, 5.0);

    match keys {
        Keys::Ansi => {}
        Keys::Iso => {
            b.remove(&[0x18, 0x38, 0x39, 0x63, 0x6B]);
            b.move_to(0x3A, "Backspace", 13.5, 1.0);
            b.move_to(0x4E, "Enter", 14.0, 2.0);
            b.move_to(0x77, "# (ISO)", 12.75, 2.8);
            b.move_to(0x78, "# (ISO) (lower)", 12.75, 3.2);
            b.pair(0x6C, 0x81, "\\ (ISO)", 1.25, 4.0);
        }
        Keys::Jis => {
            b.remove(&[0x18, 0x39]);
            b.move_to(0x23, "Yen", 13.0, 0.8);
            b.move_to(0x38, "Yen (lower)", 13.0, 1.2);
            b.put(0x25, "Backspace", 14.0, 1.0);
            b.move_to(0x3A, "Backspace (right)", 14.4, 1.0);
            b.move_to(0x4C, "@", 11.5, 1.8);
            b.move_to(0x61, "@ (lower)", 11.5, 2.2);
            b.move_to(0x4D, "[", 12.5, 1.8);
            b.move_to(0x62, "[ (lower)", 12.5, 2.2);
            b.move_to(0x4E, "Enter", 14.0, 2.0);
            b.move_to(0x63, "Enter (lower)", 14.0, 3.0);
            b.move_to(0x77, "]", 12.75, 2.8);
            b.move_to(0x78, "] (lower)", 12.75, 3.2);
            b.put(0x8C, "\\ (JIS)", 12.25, 4.0);
            b.move_to(0x98, "Muhenkan", 4.4, 5.0);
            b.put(0x85, "Space", 5.5, 5.0);
            b.put(0x86, "Space (right)", 6.5, 5.0);
            b.move_to(0x99, "Henkan", 7.6, 5.0);
            b.move_to(0x9A, "Kana", 8.7, 5.0);
        }
    }
    let mut leds = b.0;
    leds.sort_by(|a, b| {
        let row = |l: &Led| l.at.1.round();
        row(a)
            .total_cmp(&row(b))
            .then(a.at.0.total_cmp(&b.at.0))
            .then(a.at.1.total_cmp(&b.at.1))
    });
    leds
}

/// The zone of a keyboard with these LEDs.
pub(super) fn zone(leds: &[Led]) -> ZoneInfo {
    let far = |axis: fn(&Led) -> f32| leds.iter().map(axis).fold(1.0, f32::max);
    let (width, height) = (far(|l| l.at.0), far(|l| l.at.1));
    let points = leds
        .iter()
        .map(|l| [l.at.0 / width, l.at.1 / height])
        .collect();
    let mut zone = ZoneInfo::new("Keys", leds.len(), ZoneLayout::Points { points });
    zone.led_names = leds.iter().map(|l| l.name.clone()).collect();
    zone
}
