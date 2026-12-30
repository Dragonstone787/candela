//! Which key was pressed. A browser says where a key sits (`KeyboardEvent.code`), Windows
//! registers a hotkey by what the key is, and the keyboard layout in use says which key
//! sits where: the key beside T types Z on a German keyboard and Y on an American one.
//!
//! The layout also says what stands on a key whose sign differs from country to country,
//! and what a key types together with AltGr, which is Ctrl+Alt to Windows: with
//! Ctrl+Alt+Q as a hotkey, nobody types an `@` on a German keyboard any more.

use candela_osd::Hotkey;
use candela_osd::hotkey::{code_of_place, known};
use serde::Serialize;

/// What a key types with one of the user's keyboard layouts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Typed {
    pub text: String,
    /// The layout's language (`de-DE`).
    pub language: String,
}

/// The keyboard layouts of this PC. A key goes by its virtual-key code.
pub(crate) trait Keyboards {
    /// The key at a scan code in the layout in use.
    fn key_at(&self, scan: u8) -> Option<u32>;
    /// What stands on a key in the layout in use.
    fn label(&self, vk: u32) -> Option<String>;
    /// What a key types with AltGr, in each of the user's layouts where it does.
    fn with_altgr(&self, vk: u32, shift: bool) -> Vec<Typed>;
    /// Whether no other program has the key as a hotkey of its own.
    fn is_free(&self, key: &Hotkey) -> bool;
}

/// The key at the place a browser calls `code`; `None`: Candela knows none there.
pub(crate) fn key_of(code: &str, keyboards: &dyn Keyboards) -> Option<u32> {
    let at_place = || keyboards.key_at(candela_kbd::places::by_code(code)?.scan);
    code_of_place(code).or_else(at_place).filter(|vk| known(*vk))
}

/// What stands on the key, where Candela's name for it doesn't say.
pub(crate) fn sign(key: &Hotkey, keyboards: &dyn Keyboards) -> Option<String> {
    if key.has_sign() { keyboards.label(key.vk) } else { None }
}

/// What can no longer be typed once `key` is a hotkey.
pub(crate) fn types(key: &Hotkey, keyboards: &dyn Keyboards) -> Vec<Typed> {
    if key.is_altgr() { keyboards.with_altgr(key.vk, key.shift) } else { Vec::new() }
}

/// An American keyboard, where Candela can't ask for the layouts: elsewhere than on
/// Windows, and in tests.
#[cfg(any(test, not(windows)))]
pub(crate) struct American;

/// Its keys with a sign: the place, the virtual-key code and the sign.
#[cfg(any(test, not(windows)))]
const SIGNS: &[(&str, u32, &str)] = &[
    ("Backquote", 0xC0, "`"),
    ("Minus", 0xBD, "-"),
    ("Equal", 0xBB, "="),
    ("BracketLeft", 0xDB, "["),
    ("BracketRight", 0xDD, "]"),
    ("Backslash", 0xDC, "\\"),
    ("IntlBackslash", 0xE2, "\\"),
    ("Semicolon", 0xBA, ";"),
    ("Quote", 0xDE, "'"),
    ("Comma", 0xBC, ","),
    ("Period", 0xBE, "."),
    ("Slash", 0xBF, "/"),
];

#[cfg(any(test, not(windows)))]
impl Keyboards for American {
    fn key_at(&self, scan: u8) -> Option<u32> {
        let code = candela_kbd::places::by_scan(scan)?.code;
        // Letters and digits are their own codes.
        let own = code.strip_prefix("Key").or_else(|| code.strip_prefix("Digit")).and_then(|k| k.bytes().next());
        own.map(u32::from).or_else(|| SIGNS.iter().find(|(place, ..)| *place == code).map(|(_, vk, _)| *vk))
    }

    fn label(&self, vk: u32) -> Option<String> {
        SIGNS.iter().find(|(_, key, _)| *key == vk).map(|(.., sign)| sign.to_string())
    }

    fn with_altgr(&self, _: u32, _: bool) -> Vec<Typed> {
        Vec::new()
    }

    fn is_free(&self, _: &Hotkey) -> bool {
        true
    }
}

/// This PC's.
#[cfg(not(any(test, not(windows))))]
pub(crate) fn of_this_pc() -> Box<dyn Keyboards> {
    Box::new(super::win::Layouts)
}

#[cfg(any(test, not(windows)))]
pub(crate) fn of_this_pc() -> Box<dyn Keyboards> {
    Box::new(American)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A German keyboard in use, an American one beside it, and another program with
    /// Ctrl+Alt+K.
    pub(crate) struct German;

    impl Keyboards for German {
        fn key_at(&self, scan: u8) -> Option<u32> {
            match candela_kbd::places::by_scan(scan)?.code {
                "KeyY" => Some(0x5A),
                "KeyZ" => Some(0x59),
                "Semicolon" => Some(0xC0),
                "BracketRight" => Some(0xBB),
                _ => American.key_at(scan),
            }
        }
        fn label(&self, vk: u32) -> Option<String> {
            match vk {
                0xC0 => Some("Ö".into()),
                0xBB => Some("+".into()),
                _ => American.label(vk),
            }
        }
        fn with_altgr(&self, vk: u32, shift: bool) -> Vec<Typed> {
            let text = match vk {
                0x51 if !shift => "@",
                0x45 if !shift => "€",
                _ => return Vec::new(),
            };
            vec![Typed { text: text.into(), language: "de-DE".into() }]
        }
        fn is_free(&self, key: &Hotkey) -> bool {
            key.to_string() != "Ctrl+Alt+K"
        }
    }

    fn key(text: &str) -> Hotkey {
        Hotkey::parse(text).unwrap().unwrap()
    }

    #[test]
    fn the_layout_in_use_says_which_key_was_pressed() {
        // The key beside T, and the one left of X.
        assert_eq!((key_of("KeyY", &German), key_of("KeyZ", &German)), (Some(0x5A), Some(0x59)));
        assert_eq!((key_of("KeyY", &American), key_of("KeyZ", &American)), (Some(0x59), Some(0x5A)));
        assert_eq!((key_of("Digit7", &German), key_of("Slash", &American)), (Some(0x37), Some(0xBF)));
        // The same with every layout.
        assert_eq!((key_of("F13", &German), key_of("AudioVolumeUp", &German)), (Some(0x7C), Some(0xAF)));
        for nothing in ["Fn", "", "ControlLeft", "Unidentified"] {
            assert_eq!(key_of(nothing, &German), None, "{nothing}");
        }
    }

    #[test]
    fn a_sign_is_named_as_it_stands_on_the_key() {
        assert_eq!(sign(&key("Ctrl+Alt+Oem3"), &German).as_deref(), Some("Ö"));
        assert_eq!(sign(&key("Ctrl+Alt+Oem3"), &American).as_deref(), Some("`"));
        assert_eq!(sign(&key("Ctrl+Alt+Q"), &German), None);
    }

    #[test]
    fn altgr_keys_say_what_they_would_have_typed() {
        assert_eq!(types(&key("Ctrl+Alt+Q"), &German), [Typed { text: "@".into(), language: "de-DE".into() }]);
        for free in ["Ctrl+Alt+Shift+Q", "Ctrl+Q", "Ctrl+Alt+Win+Q", "Ctrl+Alt+F5"] {
            assert!(types(&key(free), &German).is_empty(), "{free}");
        }
    }

    #[test]
    fn an_american_keyboard_has_a_key_at_every_place() {
        for place in candela_kbd::places::PLACES {
            // Japanese and Brazilian keyboards alone have these.
            if !matches!(place.code, "IntlYen" | "IntlRo") {
                assert!(American.key_at(place.scan).is_some_and(known), "{}", place.code);
            }
        }
    }
}
