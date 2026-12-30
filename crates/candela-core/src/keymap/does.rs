//! What a key number means (section 4.8 of `docs/protocols/via-keymaps.md`): keys by
//! their place on the keyboard, layer keys, and everything else by a name the website has
//! words for. A number without a meaning here is [`Does::Unknown`]: it is shown, and
//! never given to a key ([`super::rules`]).

use super::boards::Own;
use serde::Serialize;

/// Which numbers a board uses; its protocol version says it (4.8.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Numbers {
    /// Protocol 11: macros, the board's own keys and the two combined Fn keys lie elsewhere.
    Eleven,
    /// Protocol 12 and 13.
    Twelve,
}

impl Numbers {
    /// Of a protocol version; `None` for one whose numbers Candela doesn't use.
    pub fn of(protocol: u16) -> Option<Self> {
        match protocol {
            11 => Some(Self::Eleven),
            12 | 13 => Some(Self::Twelve),
            _ => None,
        }
    }

    /// The board's own key 0.
    pub fn own_keys(self) -> u16 {
        match self {
            Self::Eleven => 0x7F00,
            Self::Twelve => 0x7E00,
        }
    }

    /// The first and last key that plays a macro.
    fn macros(self) -> (u16, u16) {
        match self {
            Self::Eleven => (0x7702, 0x7711),
            Self::Twelve => (0x7700, 0x777F),
        }
    }

    /// The first of the two combined Fn keys.
    fn fn_pair(self) -> u16 {
        match self {
            Self::Eleven => 0x7700,
            Self::Twelve => 0x7C77,
        }
    }
}

/// The dead key.
pub const NOTHING: u16 = 0x0000;
/// "As on the layer below".
pub const BELOW: u16 = 0x0001;
/// Layer 0 while held; the numbers after it are the higher layers'.
pub const HELD_LAYER: u16 = 0x5220;
/// Layer 0 on and off.
pub const TOGGLED_LAYER: u16 = 0x5260;
/// Layer 0 for the next key only.
pub const NEXT_KEY_LAYER: u16 = 0x5280;
/// The layers each range of layer keys has room for.
pub const LAYERS_MAX: u8 = 32;

/// Modifiers pressed along with a key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(into = "Vec<&'static str>")]
pub struct With(u8);

/// The five bits of 4.8.3, in the order Candela names modifiers.
const MODIFIERS: [(u8, &str); 4] = [(1, "Ctrl"), (4, "Alt"), (2, "Shift"), (8, "Win")];
/// All of them are the right-hand ones.
const RIGHT: u8 = 0x10;

impl With {
    /// Of modifier names ("Ctrl", "Shift"); `None` for one that isn't a modifier.
    pub fn named(names: &[String]) -> Option<Self> {
        let bit = |name: &String| MODIFIERS.iter().find(|(_, n)| n == name).map(|(bit, _)| *bit);
        names.iter().try_fold(0, |bits, name| Some(bits | bit(name)?)).map(Self)
    }

    pub fn is_empty(&self) -> bool {
        self.0 & !RIGHT == 0
    }
}

impl From<With> for Vec<&'static str> {
    fn from(with: With) -> Self {
        MODIFIERS.iter().filter(|(bit, _)| with.0 & bit != 0).map(|(_, name)| *name).collect()
    }
}

/// How a layer key leads to its layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    /// While the key is held.
    Held,
    /// On, and off again with the next press.
    Toggle,
    /// To this layer, all others off.
    Switch,
    /// The layer below all others, until the keyboard loses power, or for good.
    Default,
    DefaultKept,
    /// For the next key only.
    NextKey,
    /// While held, or for good after several taps.
    TapToggle,
}

/// The layer keys: how, and the number of layer 0 (each range has room for 32).
const LAYER_KEYS: [(How, u16); 7] = [
    (How::Held, HELD_LAYER),
    (How::Toggle, TOGGLED_LAYER),
    (How::Switch, 0x5200),
    (How::Default, 0x5240),
    (How::DefaultKept, 0x52E0),
    (How::NextKey, NEXT_KEY_LAYER),
    (How::TapToggle, 0x52C0),
];

/// What a key does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum Does {
    /// Nothing: the key is dead on this layer.
    Nothing,
    /// What the next lower layer in use says.
    Below,
    /// Sends a key, named by its place as browsers name it (`KeyboardEvent.code`): what it
    /// types is up to the computer's keyboard layout. `with`: modifiers sent along.
    Key {
        code: &'static str,
        #[serde(skip_serializing_if = "With::is_empty")]
        with: With,
    },
    /// Tapped a key, held modifiers.
    TapWith { code: &'static str, with: With },
    /// Tapped a key, held a layer.
    TapLayer { code: &'static str, layer: u8 },
    /// Modifiers for the next key only.
    NextWith { with: With },
    /// Leads to a layer; `with`: modifiers held meanwhile.
    Layer {
        how: How,
        layer: u8,
        #[serde(skip_serializing_if = "With::is_empty")]
        with: With,
    },
    /// One of two Fn keys that lead to layers 1 and 2, and together to layer 3.
    FnPair { layer: u8 },
    /// Plays the keyboard's macro `n`.
    Macro { n: u16 },
    /// Something with a name.
    Named { name: &'static str },
    /// Something Candela doesn't know.
    Unknown,
}

/// Places by USB usage of the keyboard page (USB's HID Usage Tables): the keys whose
/// number in the map is their usage. Letters, digits, F keys and the number pad's digits
/// are counted out in [`place`].
const PLACES: &[(u16, &str)] = &[
    (0x28, "Enter"), (0x29, "Escape"), (0x2A, "Backspace"), (0x2B, "Tab"), (0x2C, "Space"),
    (0x2D, "Minus"), (0x2E, "Equal"), (0x2F, "BracketLeft"), (0x30, "BracketRight"), (0x31, "Backslash"),
    // The European key left of Enter: Windows sees the same key as 31.
    (0x32, "Backslash"),
    (0x33, "Semicolon"), (0x34, "Quote"), (0x35, "Backquote"), (0x36, "Comma"), (0x37, "Period"), (0x38, "Slash"),
    (0x39, "CapsLock"), (0x46, "PrintScreen"), (0x47, "ScrollLock"), (0x48, "Pause"), (0x49, "Insert"),
    (0x4A, "Home"), (0x4B, "PageUp"), (0x4C, "Delete"), (0x4D, "End"), (0x4E, "PageDown"),
    (0x4F, "ArrowRight"), (0x50, "ArrowLeft"), (0x51, "ArrowDown"), (0x52, "ArrowUp"),
    (0x53, "NumLock"), (0x54, "NumpadDivide"), (0x55, "NumpadMultiply"), (0x56, "NumpadSubtract"),
    (0x57, "NumpadAdd"), (0x58, "NumpadEnter"), (0x63, "NumpadDecimal"), (0x64, "IntlBackslash"), (0x65, "ContextMenu"),
    (0x67, "NumpadEqual"), (0x85, "NumpadComma"), (0x87, "IntlRo"), (0x88, "KanaMode"), (0x89, "IntlYen"),
    (0x8A, "Convert"), (0x8B, "NonConvert"), (0x90, "Lang1"), (0x91, "Lang2"),
    // The firmware's own numbers for keys that have a place too.
    (0xA8, "AudioVolumeMute"), (0xA9, "AudioVolumeUp"), (0xAA, "AudioVolumeDown"),
    (0xAB, "MediaTrackNext"), (0xAC, "MediaTrackPrevious"), (0xAD, "MediaStop"), (0xAE, "MediaPlayPause"),
    (0xE0, "ControlLeft"), (0xE1, "ShiftLeft"), (0xE2, "AltLeft"), (0xE3, "MetaLeft"),
    (0xE4, "ControlRight"), (0xE5, "ShiftRight"), (0xE6, "AltRight"), (0xE7, "MetaRight"),
];

/// The place of a plain key number, as browsers name it.
fn place(n: u16) -> Option<&'static str> {
    use crate::keys::{DIGITS, F_KEYS, LETTERS, NUMPAD};
    let i = |first: u16| usize::from(n - first);
    Some(match n {
        0x04..=0x1D => LETTERS[i(0x04)],
        // 1 to 9, then 0.
        0x1E..=0x27 => DIGITS[(i(0x1E) + 1) % 10],
        0x3A..=0x45 => F_KEYS[i(0x3A)],
        0x68..=0x73 => F_KEYS[12 + i(0x68)],
        0x59..=0x62 => NUMPAD[(i(0x59) + 1) % 10],
        _ => PLACES.iter().find(|(m, _)| *m == n)?.1,
    })
}

/// The plain key number of a place; the first of two.
pub fn number_of(code: &str) -> Option<u16> {
    (0x04..=0xE7).find(|n| place(*n) == Some(code))
}

/// What has a name, by its number, the same from protocol 11 on.
const NAMED: &[(u16, &str)] = &[
    (0xA5, "power"), (0xA6, "sleep"), (0xA7, "wake"), (0xAF, "media_player"), (0xB0, "eject"), (0xB1, "mail"),
    (0xB2, "calculator"), (0xB3, "computer"), (0xB4, "browser_search"), (0xB5, "browser_home"), (0xB6, "browser_back"),
    (0xB7, "browser_forward"), (0xB8, "browser_stop"), (0xB9, "browser_refresh"), (0xBA, "browser_favourites"),
    (0xBB, "fast_forward"), (0xBC, "rewind"), (0xBD, "screen_brighter"), (0xBE, "screen_darker"),
    (0xBF, "control_panel"), (0xC0, "assistant"), (0xC1, "mission_control"), (0xC2, "launchpad"),
    (0xCD, "mouse_up"), (0xCE, "mouse_down"), (0xCF, "mouse_left"), (0xD0, "mouse_right"),
    (0xD1, "mouse_1"), (0xD2, "mouse_2"), (0xD3, "mouse_3"), (0xD4, "mouse_4"), (0xD5, "mouse_5"), (0xD6, "mouse_6"),
    (0xD7, "mouse_7"), (0xD8, "mouse_8"), (0xD9, "wheel_up"), (0xDA, "wheel_down"), (0xDB, "wheel_left"), (0xDC, "wheel_right"),
    (0xDD, "mouse_speed_1"), (0xDE, "mouse_speed_2"), (0xDF, "mouse_speed_3"),
    // The lighting, on boards with one colour.
    (0x7800, "light_on"), (0x7801, "light_off"), (0x7802, "light_toggle"), (0x7803, "light_darker"), (0x7804, "light_brighter"),
    (0x7805, "light_next"), (0x7806, "light_breathing"),
    // One colour under each key.
    (0x7810, "light_on"), (0x7811, "light_off"), (0x7812, "light_toggle"), (0x7813, "light_next"), (0x7814, "light_previous"),
    (0x7815, "light_brighter"), (0x7816, "light_darker"), (0x7817, "light_faster"), (0x7818, "light_slower"),
    // Boards with all colours, by the light strip's numbers, which Keychron's firmware passes on.
    (0x7820, "light_toggle"), (0x7821, "light_next"), (0x7822, "light_previous"), (0x7823, "light_hue_up"), (0x7824, "light_hue_down"),
    (0x7825, "light_more_colour"), (0x7826, "light_less_colour"), (0x7827, "light_brighter"), (0x7828, "light_darker"),
    (0x7829, "light_faster"), (0x782A, "light_slower"),
    // All colours, under each key.
    (0x7840, "light_on"), (0x7841, "light_off"), (0x7842, "light_toggle"), (0x7843, "light_next"), (0x7844, "light_previous"),
    (0x7845, "light_hue_up"), (0x7846, "light_hue_down"), (0x7847, "light_more_colour"), (0x7848, "light_less_colour"),
    (0x7849, "light_brighter"), (0x784A, "light_darker"), (0x784B, "light_faster"), (0x784C, "light_slower"),
    // Settings the keyboard keeps.
    (0x7011, "rollover_on"), (0x7012, "rollover_off"), (0x7013, "rollover_toggle"),
    (0x7009, "win_key_on"), (0x700A, "win_key_off"), (0x700B, "win_key_toggle"),
    (0x7C00, "bootloader"), (0x7C01, "restart"), (0x7C02, "debug"), (0x7C03, "wipe"),
    (0x7C16, "esc_or_backtick"),
    (0x7C18, "bracket_ctrl_left"), (0x7C19, "bracket_ctrl_right"), (0x7C1A, "bracket_shift_left"), (0x7C1B, "bracket_shift_right"),
    (0x7C1C, "bracket_alt_left"), (0x7C1D, "bracket_alt_right"), (0x7C1E, "enter_shift"),
    (0x7C73, "caps_word"), (0x7C79, "repeat"), (0x7C7B, "layer_lock"),
];

/// What number `n` means on a board with these numbers and own keys (`own`: in order;
/// empty when their order isn't known).
pub fn does(n: u16, numbers: Numbers, own: &[Own]) -> Does {
    let plain = |n: u16| place(n & 0xFF);
    let with = |bits: u16| With((bits & 0x1F) as u8);
    let own_keys = numbers.own_keys();
    let (first_macro, last_macro) = numbers.macros();
    let pair = numbers.fn_pair();
    let found = match n {
        NOTHING => Some(Does::Nothing),
        BELOW => Some(Does::Below),
        0x0004..=0x00FF => place(n).map(|code| Does::Key { code, with: With::default() }),
        0x0100..=0x1FFF => plain(n).map(|code| Does::Key { code, with: with(n >> 8) }).filter(|_| !with(n >> 8).is_empty()),
        0x2000..=0x3FFF => plain(n).map(|code| Does::TapWith { code, with: with(n >> 8) }).filter(|_| !with(n >> 8).is_empty()),
        0x4000..=0x4FFF => plain(n).map(|code| Does::TapLayer { code, layer: ((n >> 8) & 0xF) as u8 }),
        0x5000..=0x51FF => Some(Does::Layer { how: How::Held, layer: ((n >> 5) & 0xF) as u8, with: with(n) }),
        0x52A0..=0x52BF => (!with(n).is_empty()).then(|| Does::NextWith { with: with(n) }),
        0x5200..=0x52FF => LAYER_KEYS
            .iter()
            .find(|(_, first)| (*first..first + u16::from(LAYERS_MAX)).contains(&n))
            .map(|(how, first)| Does::Layer { how: *how, layer: (n - first) as u8, with: With::default() }),
        _ if n == pair || n == pair + 1 => Some(Does::FnPair { layer: (n - pair + 1) as u8 }),
        _ if (first_macro..=last_macro).contains(&n) => Some(Does::Macro { n: n - first_macro }),
        _ if (own_keys..own_keys + 0x40).contains(&n) => {
            own.get(usize::from(n - own_keys)).and_then(|o| o.name()).map(|name| Does::Named { name })
        }
        _ => None,
    };
    found
        .or_else(|| NAMED.iter().find(|(m, _)| *m == n).map(|(_, name)| Does::Named { name }))
        // Two that came with protocol 12.
        .filter(|_| numbers != Numbers::Eleven || !matches!(n, 0xC1 | 0xC2))
        .unwrap_or(Does::Unknown)
}

/// The number that sends `key` (a plain key's number) with modifiers; `None` when `key`
/// isn't a plain key.
pub fn with_modifiers(key: u16, with: With, right: bool) -> Option<u16> {
    place(key)?;
    if with.is_empty() {
        return Some(key);
    }
    Some(key | u16::from(with.0 | if right { RIGHT } else { 0 }) << 8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn read(n: u16) -> Value {
        serde_json::to_value(does(n, Numbers::Twelve, &[Own(1), Own(2), Own(0), Own(7)])).unwrap()
    }

    #[test]
    fn numbers_mean_what_the_description_says() {
        for (n, want) in [
            (0x0000, json!({ "is": "nothing" })),
            (0x0001, json!({ "is": "below" })),
            // 4.8.2: 0004 is A, 001E is 1, 0028 Enter, 0029 Esc, 0039 Caps Lock, F1, F12, F13, F24.
            (0x0004, json!({ "is": "key", "code": "KeyA" })),
            (0x001C, json!({ "is": "key", "code": "KeyY" })),
            (0x001D, json!({ "is": "key", "code": "KeyZ" })),
            (0x001E, json!({ "is": "key", "code": "Digit1" })),
            (0x0027, json!({ "is": "key", "code": "Digit0" })),
            (0x0028, json!({ "is": "key", "code": "Enter" })),
            (0x0029, json!({ "is": "key", "code": "Escape" })),
            (0x002C, json!({ "is": "key", "code": "Space" })),
            (0x0039, json!({ "is": "key", "code": "CapsLock" })),
            (0x003A, json!({ "is": "key", "code": "F1" })),
            (0x0045, json!({ "is": "key", "code": "F12" })),
            (0x0059, json!({ "is": "key", "code": "Numpad1" })),
            (0x0062, json!({ "is": "key", "code": "Numpad0" })),
            (0x0068, json!({ "is": "key", "code": "F13" })),
            (0x0073, json!({ "is": "key", "code": "F24" })),
            (0x00A9, json!({ "is": "key", "code": "AudioVolumeUp" })),
            (0x00AC, json!({ "is": "key", "code": "MediaTrackPrevious" })),
            (0x00E3, json!({ "is": "key", "code": "MetaLeft" })),
            (0x00B2, json!({ "is": "named", "name": "calculator" })),
            (0x00D9, json!({ "is": "named", "name": "wheel_up" })),
            // 4.8.3: Ctrl+C, Shift+Windows+S, Caps Lock as Esc when tapped and Ctrl when held.
            (0x0106, json!({ "is": "key", "code": "KeyC", "with": ["Ctrl"] })),
            (0x0A16, json!({ "is": "key", "code": "KeyS", "with": ["Shift", "Win"] })),
            (0x2129, json!({ "is": "tap_with", "code": "Escape", "with": ["Ctrl"] })),
            (0x52A2, json!({ "is": "next_with", "with": ["Shift"] })),
            // 4.8.4.
            (0x5221, json!({ "is": "layer", "how": "held", "layer": 1 })),
            (0x5263, json!({ "is": "layer", "how": "toggle", "layer": 3 })),
            (0x5202, json!({ "is": "layer", "how": "switch", "layer": 2 })),
            (0x5242, json!({ "is": "layer", "how": "default", "layer": 2 })),
            (0x52E1, json!({ "is": "layer", "how": "default_kept", "layer": 1 })),
            (0x5281, json!({ "is": "layer", "how": "next_key", "layer": 1 })),
            (0x52C1, json!({ "is": "layer", "how": "tap_toggle", "layer": 1 })),
            (0x4129, json!({ "is": "tap_layer", "code": "Escape", "layer": 1 })),
            (0x5022, json!({ "is": "layer", "how": "held", "layer": 1, "with": ["Shift"] })),
            (0x7C78, json!({ "is": "fn_pair", "layer": 2 })),
            (0x7821, json!({ "is": "named", "name": "light_next" })),
            (0x7703, json!({ "is": "macro", "n": 3 })),
            (0x7013, json!({ "is": "named", "name": "rollover_toggle" })),
            // The board's own keys: its list has four, the third of them unknown.
            (0x7E00, json!({ "is": "named", "name": "option_left" })),
            (0x7E03, json!({ "is": "named", "name": "task_view" })),
            (0x7E02, json!({ "is": "unknown" })),
            (0x7E04, json!({ "is": "unknown" })),
            (0x00A4, json!({ "is": "unknown" })),
            (0x7785, json!({ "is": "unknown" })),
            (0xFFFF, json!({ "is": "unknown" })),
        ] {
            assert_eq!(read(n), want, "{n:04X}");
        }
    }

    #[test]
    fn protocol_11_has_macros_own_keys_and_the_combined_fn_keys_elsewhere() {
        let read = |n| does(n, Numbers::Eleven, &[Own(1)]);
        assert_eq!(read(0x7700), Does::FnPair { layer: 1 });
        assert_eq!(read(0x7702), Does::Macro { n: 0 });
        assert_eq!(read(0x7712), Does::Unknown);
        assert_eq!(read(0x7F00), Does::Named { name: "option_left" });
        assert_eq!(read(0x7E00), Does::Unknown);
        assert_eq!(read(0x7C77), Does::Unknown);
        assert_eq!(read(0xC1), Does::Unknown);
        assert_eq!(Numbers::of(12), Some(Numbers::Twelve));
        assert_eq!(Numbers::of(13), Some(Numbers::Twelve));
        assert_eq!((Numbers::of(9), Numbers::of(10), Numbers::of(14)), (None, None, None));
    }

    #[test]
    fn a_place_leads_to_its_number_and_a_shortcut_adds_its_modifiers() {
        assert_eq!(number_of("KeyZ"), Some(0x1D));
        assert_eq!(number_of("Digit0"), Some(0x27));
        assert_eq!(number_of("Backslash"), Some(0x31));
        assert_eq!(number_of("MetaRight"), Some(0xE7));
        assert_eq!(number_of("Banana"), None);
        for code in crate::keys::places() {
            assert!(number_of(code).is_some(), "{code}");
        }
        let with = |names: &[&str]| With::named(&names.iter().map(|n| n.to_string()).collect::<Vec<_>>()).unwrap();
        assert_eq!(with_modifiers(0x06, with(&["Ctrl"]), false), Some(0x0106));
        assert_eq!(with_modifiers(0x16, with(&["Win", "Shift"]), false), Some(0x0A16));
        assert_eq!(with_modifiers(0x04, with(&["Alt"]), true), Some(0x1404));
        assert_eq!(with_modifiers(0x04, with(&[]), true), Some(0x04), "no modifier, no side");
        assert_eq!(with_modifiers(0x5221, with(&["Ctrl"]), false), None, "a layer key takes none");
        assert_eq!(With::named(&["Hyper".to_string()]), None);
    }

    #[test]
    fn every_name_stands_for_one_thing_on_a_board() {
        let mut numbers: Vec<u16> = NAMED.iter().map(|(n, _)| *n).chain(PLACES.iter().map(|(n, _)| *n)).collect();
        let n = numbers.len();
        numbers.sort_unstable();
        numbers.dedup();
        assert_eq!(numbers.len(), n);
    }
}
