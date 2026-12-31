//! ASUS' keys: their names and numbers (the keyboard's scan codes) as its guide lists
//! them, and which of Candela's cells each is.

use crate::chroma::canvas::Spot;

/// Name, number, and the name [`Spot::key`] knows it by.
const KEYS: &[(&str, u16, &str)] = &[
    ("ESCAPE", 0x01, "esc"),
    ("1", 0x02, "1"),
    ("2", 0x03, "2"),
    ("3", 0x04, "3"),
    ("4", 0x05, "4"),
    ("5", 0x06, "5"),
    ("6", 0x07, "6"),
    ("7", 0x08, "7"),
    ("8", 0x09, "8"),
    ("9", 0x0a, "9"),
    ("0", 0x0b, "0"),
    ("MINUS", 0x0c, "-"),
    ("EQUALS", 0x0d, "="),
    ("BACK", 0x0e, "backspace"),
    ("TAB", 0x0f, "tab"),
    ("Q", 0x10, "q"),
    ("W", 0x11, "w"),
    ("E", 0x12, "e"),
    ("R", 0x13, "r"),
    ("T", 0x14, "t"),
    ("Y", 0x15, "y"),
    ("U", 0x16, "u"),
    ("I", 0x17, "i"),
    ("O", 0x18, "o"),
    ("P", 0x19, "p"),
    ("LBRACKET", 0x1a, "["),
    ("RBRACKET", 0x1b, "]"),
    ("RETURN", 0x1c, "enter"),
    ("LCONTROL", 0x1d, "lctrl"),
    ("A", 0x1e, "a"),
    ("S", 0x1f, "s"),
    ("D", 0x20, "d"),
    ("F", 0x21, "f"),
    ("G", 0x22, "g"),
    ("H", 0x23, "h"),
    ("J", 0x24, "j"),
    ("K", 0x25, "k"),
    ("L", 0x26, "l"),
    ("SEMICOLON", 0x27, ";"),
    ("APOSTROPHE", 0x28, "'"),
    ("GRAVE", 0x29, "`"),
    ("LSHIFT", 0x2a, "lshift"),
    ("BACKSLASH", 0x2b, "\\"),
    ("Z", 0x2c, "z"),
    ("X", 0x2d, "x"),
    ("C", 0x2e, "c"),
    ("V", 0x2f, "v"),
    ("B", 0x30, "b"),
    ("N", 0x31, "n"),
    ("M", 0x32, "m"),
    ("COMMA", 0x33, ","),
    ("PERIOD", 0x34, "."),
    ("SLASH", 0x35, "/"),
    ("RSHIFT", 0x36, "rshift"),
    ("MULTIPLY", 0x37, "kp*"),
    ("LMENU", 0x38, "lalt"),
    ("SPACE", 0x39, "space"),
    ("CAPITAL", 0x3a, "caps"),
    ("F1", 0x3b, "f1"),
    ("F2", 0x3c, "f2"),
    ("F3", 0x3d, "f3"),
    ("F4", 0x3e, "f4"),
    ("F5", 0x3f, "f5"),
    ("F6", 0x40, "f6"),
    ("F7", 0x41, "f7"),
    ("F8", 0x42, "f8"),
    ("F9", 0x43, "f9"),
    ("F10", 0x44, "f10"),
    ("NUMLOCK", 0x45, "numlock"),
    ("SCROLL", 0x46, "scroll"),
    ("NUMPAD7", 0x47, "kp7"),
    ("NUMPAD8", 0x48, "kp8"),
    ("NUMPAD9", 0x49, "kp9"),
    ("SUBTRACT", 0x4a, "kp-"),
    ("NUMPAD4", 0x4b, "kp4"),
    ("NUMPAD5", 0x4c, "kp5"),
    ("NUMPAD6", 0x4d, "kp6"),
    ("ADD", 0x4e, "kp+"),
    ("NUMPAD1", 0x4f, "kp1"),
    ("NUMPAD2", 0x50, "kp2"),
    ("NUMPAD3", 0x51, "kp3"),
    ("NUMPAD0", 0x52, "kp0"),
    ("DECIMAL", 0x53, "kp."),
    ("F11", 0x57, "f11"),
    ("F12", 0x58, "f12"),
    ("NUMPADENTER", 0x9c, "kpenter"),
    ("RCONTROL", 0x9d, "rctrl"),
    ("DIVIDE", 0xb5, "kp/"),
    ("SYSRQ", 0xb7, "print"),
    ("RMENU", 0xb8, "ralt"),
    ("PAUSE", 0xc5, "pause"),
    ("HOME", 0xc7, "home"),
    ("UP", 0xc8, "up"),
    ("PRIOR", 0xc9, "pageup"),
    ("LEFT", 0xcb, "left"),
    ("RIGHT", 0xcd, "right"),
    ("END", 0xcf, "end"),
    ("DOWN", 0xd0, "down"),
    ("NEXT", 0xd1, "pagedown"),
    ("INSERT", 0xd2, "insert"),
    ("DELETE", 0xd3, "delete"),
    ("LWIN", 0xdb, "lwin"),
    ("APPS", 0xdd, "menu"),
    ("FN", 0x100, "fn"),
];

/// The key with this number.
pub fn key(code: u16) -> Option<Spot> {
    KEYS.iter().find(|(_, c, _)| *c == code).and_then(|(.., ours)| Spot::key(ours))
}

/// Every key by the name games know it by.
pub fn all() -> impl Iterator<Item = (String, Spot)> {
    KEYS.iter().filter_map(|(name, _, ours)| Some((format!("ROG_KEY_{name}"), Spot::key(ours)?)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_key_has_a_number_and_a_cell() {
        assert_eq!(all().count(), KEYS.len());
        assert_eq!(KEYS.iter().map(|k| k.1).collect::<HashSet<_>>().len(), KEYS.len());
        assert_eq!(KEYS.iter().map(|k| k.0).collect::<HashSet<_>>().len(), KEYS.len());
        // J, K and L, as ASUS' guide numbers them.
        assert_eq!([36, 37, 38].map(key), ["j", "k", "l"].map(Spot::key));
        assert_eq!(key(59), Spot::key("F1"));
        assert_eq!((key(0), key(0x54), key(u16::MAX)), (None, None, None));
    }
}
