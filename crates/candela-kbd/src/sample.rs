//! A few layouts written down here, as far as their character keys go, for the demo and
//! the tests: Windows' own files aren't in this repository. They read, move and write
//! like real ones. Nobody is meant to install them.

use crate::layout::{ACCENT_ROW, Accent, CharRow, CharTable, DEAD, FLAG_ALTGR, KeyName, Layout, NO_COLUMN, NO_KEY, NOTHING};

const VK_SHIFT: u8 = 0x10;
const VK_CONTROL: u8 = 0x11;
const VK_MENU: u8 = 0x12;

/// A key: its virtual-key code, and what it types alone, with Shift and with AltGr.
type Key = (u8, char, char, Option<char>);

const fn key(vk: u8, plain: char, shift: char) -> Key {
    (vk, plain, shift, None)
}

const fn altgr(vk: u8, plain: char, shift: char, altgr: char) -> Key {
    (vk, plain, shift, Some(altgr))
}

/// The signs of a US keyboard.
const US_SIGNS: &[(u8, Key)] = &[
    (0x29, key(0xC0, '`', '~')),
    (0x02, key(b'1', '1', '!')),
    (0x03, key(b'2', '2', '@')),
    (0x04, key(b'3', '3', '#')),
    (0x05, key(b'4', '4', '$')),
    (0x06, key(b'5', '5', '%')),
    (0x07, key(b'6', '6', '^')),
    (0x08, key(b'7', '7', '&')),
    (0x09, key(b'8', '8', '*')),
    (0x0A, key(b'9', '9', '(')),
    (0x0B, key(b'0', '0', ')')),
    (0x0C, key(0xBD, '-', '_')),
    (0x0D, key(0xBB, '=', '+')),
    (0x1A, key(0xDB, '[', '{')),
    (0x1B, key(0xDD, ']', '}')),
    (0x27, key(0xBA, ';', ':')),
    (0x28, key(0xDE, '\'', '"')),
    (0x2B, key(0xDC, '\\', '|')),
    (0x56, key(0xE2, '\\', '|')),
    (0x33, key(0xBC, ',', '<')),
    (0x34, key(0xBE, '.', '>')),
    (0x35, key(0xBF, '/', '?')),
];

/// A US keyboard.
pub fn us() -> Layout {
    build(US_SIGNS, "qwertyuiopasdfghjklzxcvbnm", &[], "")
}

/// A US keyboard with more letters on AltGr, whose quotes are accents.
pub fn us_international() -> Layout {
    let more = [('q', 'ä'), ('e', 'é'), ('y', 'ü'), ('p', 'ö'), ('s', 'ß'), ('n', 'ñ')];
    build(US_SIGNS, "qwertyuiopasdfghjklzxcvbnm", &more, "`~^'\"")
}

/// A US keyboard with its letters in Colemak's order.
pub fn colemak() -> Layout {
    let mut signs = US_SIGNS.to_vec();
    signs.push((0x19, key(0xBA, ';', ':')));
    letters_in(&mut signs, "qwfpgjluy", 0x10);
    letters_in(&mut signs, "arstdhneio", 0x1E);
    letters_in(&mut signs, "zxcvbkm", 0x2C);
    build(&signs, "", &[], "")
}

/// A US keyboard with its letters in Dvorak's order; the signs they push away go to their
/// places.
pub fn dvorak() -> Layout {
    let mut signs = US_SIGNS.to_vec();
    letters_in(&mut signs, "pyfgcrl", 0x13);
    letters_in(&mut signs, "aoeuidhtns", 0x1E);
    letters_in(&mut signs, "qjkxbmwvz", 0x2D);
    for (scan, sign) in [(0x10, key(0xDE, '\'', '"')), (0x11, key(0xBC, ',', '<')), (0x12, key(0xBE, '.', '>')), (0x28, key(0xBD, '-', '_')), (0x2C, key(0xBA, ';', ':')), (0x0C, key(0xDB, '[', '{')), (0x0D, key(0xDD, ']', '}')), (0x1A, key(0xBF, '/', '?')), (0x1B, key(0xBB, '=', '+'))] {
        put(&mut signs, scan, sign);
    }
    build(&signs, "", &[], "")
}

/// Letters on a row, from a place on.
fn letters_in(keys: &mut Vec<(u8, Key)>, letters: &str, from: u8) {
    for (scan, letter) in (from..).zip(letters.chars()) {
        put(keys, scan, key(letter.to_ascii_uppercase() as u8, letter, letter.to_ascii_uppercase()));
    }
}

fn put(keys: &mut Vec<(u8, Key)>, scan: u8, key: Key) {
    keys.retain(|(at, _)| *at != scan);
    keys.push((scan, key));
}

/// A German keyboard.
pub fn german() -> Layout {
    build(
        &[
            (0x29, key(0xDC, '^', '°')),
            (0x02, key(b'1', '1', '!')),
            (0x03, altgr(b'2', '2', '"', '²')),
            (0x04, altgr(b'3', '3', '§', '³')),
            (0x05, key(b'4', '4', '$')),
            (0x06, key(b'5', '5', '%')),
            (0x07, key(b'6', '6', '&')),
            (0x08, altgr(b'7', '7', '/', '{')),
            (0x09, altgr(b'8', '8', '(', '[')),
            (0x0A, altgr(b'9', '9', ')', ']')),
            (0x0B, altgr(b'0', '0', '=', '}')),
            (0x0C, altgr(0xDB, 'ß', '?', '\\')),
            (0x0D, key(0xDD, '´', '`')),
            (0x1A, key(0xBA, 'ü', 'Ü')),
            (0x1B, altgr(0xBB, '+', '*', '~')),
            (0x27, key(0xC0, 'ö', 'Ö')),
            (0x28, key(0xDE, 'ä', 'Ä')),
            (0x2B, key(0xBF, '#', '\'')),
            (0x56, altgr(0xE2, '<', '>', '|')),
            (0x33, key(0xBC, ',', ';')),
            (0x34, key(0xBE, '.', ':')),
            (0x35, key(0xBD, '-', '_')),
        ],
        "qwertzuiopasdfghjklyxcvbnm",
        &[('q', '@'), ('e', '€'), ('m', 'µ')],
        "^´`",
    )
}

/// The places of the letters, from the top left.
const LETTER_ROWS: [std::ops::RangeInclusive<u8>; 3] = [0x10..=0x19, 0x1E..=0x26, 0x2C..=0x32];

/// `letters`: what the letter keys type, from the top left; `more`: what some of them type
/// with AltGr; `accents`: the signs that wait for the next letter.
fn build(signs: &[(u8, Key)], letters: &str, more: &[(char, char)], accents: &str) -> Layout {
    let mut all = signs.to_vec();
    for (scan, letter) in LETTER_ROWS.into_iter().flatten().zip(letters.chars()) {
        let extra = more.iter().find(|(l, _)| *l == letter).map(|(_, typed)| *typed);
        all.push((scan, (letter.to_ascii_uppercase() as u8, letter, letter.to_ascii_uppercase(), extra)));
    }

    // Shift, Ctrl, Alt, Backspace, Tab, Enter, Caps Lock and the space bar, so that it is
    // a whole keyboard.
    let mut keys = vec![u16::from(NO_KEY); 0x7F];
    for (scan, key) in [(0x01, 0x1B), (0x0E, 0x08), (0x0F, 0x09), (0x1C, 0x0D), (0x1D, 0xA2), (0x2A, 0xA0), (0x36, 0x01A1), (0x38, 0xA4), (0x39, 0x20), (0x3A, 0x14)] {
        keys[scan] = key;
    }
    for (scan, (vk, ..)) in &all {
        keys[usize::from(*scan)] = u16::from(*vk);
    }

    let has_altgr = all.iter().any(|(_, (.., altgr))| altgr.is_some());
    let mut rows = Vec::new();
    for (_, (vk, plain, shift, altgr)) in &all {
        let typed = [Some(*plain), Some(*shift), *altgr];
        let is_accent = |c: char| accents.contains(c);
        let characters = typed.map(|c| c.map_or(NOTHING, |c| if is_accent(c) { DEAD } else { c as u16 }));
        // Caps Lock acts on letters like Shift.
        let attributes = u8::from(plain.is_alphabetic() && *plain != 'ß');
        rows.push(CharRow { key: *vk, attributes, characters: characters.to_vec() });
        if typed.iter().flatten().any(|c| is_accent(*c)) {
            let characters = typed.map(|c| c.filter(|c| is_accent(*c)).map_or(NOTHING, |c| c as u16));
            rows.push(CharRow { key: ACCENT_ROW, attributes: 0, characters: characters.to_vec() });
        }
    }
    rows.push(CharRow { key: 0x20, attributes: 0, characters: vec![u16::from(b' '); 3] });

    let accent = |accent: char, letter: char, made: char| Accent { both: (accent as u32) << 16 | letter as u32, made: made as u16, flags: 0 };
    let text = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
    Layout {
        modifiers: vec![(VK_SHIFT, 1), (VK_CONTROL, 2), (VK_MENU, 4)],
        // Alone, Shift, Ctrl, Ctrl+Shift, Alt, Alt+Shift, and AltGr where there is one.
        columns: if has_altgr { vec![0, 1, NO_COLUMN, NO_COLUMN, NO_COLUMN, NO_COLUMN, 2] } else { vec![0, 1] },
        characters: vec![CharTable { columns: 3, row_size: 8, rows }],
        accents: (!accents.is_empty()).then(|| vec![accent('^', 'e', 'ê'), accent('´', 'e', 'é'), accent('`', 'e', 'è')]),
        names: Some(vec![KeyName { scan: 0x2A, name: text("Shift") }, KeyName { scan: 0x39, name: text("Space") }]),
        extended_names: Some(vec![KeyName { scan: 0x1C, name: text("Num Enter") }]),
        accent_names: (!accents.is_empty()).then(|| ["^CIRCUMFLEX", "´ACUTE", "`GRAVE"].map(text).to_vec()),
        keys,
        extended_e0: vec![(0x48, 0x0126), (0x4B, 0x0125), (0x4D, 0x0127), (0x50, 0x0128)],
        extended_e1: vec![(0x1D, 0x13)],
        flags: 0x0001_0000 | if has_altgr { FLAG_ALTGR } else { 0 },
        ligatures: None,
        kind: 0,
        subkind: 0,
    }
}
