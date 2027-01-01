//! A key that works from any program: `"Ctrl+Shift+O"` parsed into the modifiers and
//! virtual-key code `RegisterHotKey` takes, and written back the same way.
//!
//! A key goes by what Windows calls it, so a letter is the letter on the key,
//! wherever the layout in use has it. Keys whose sign differs from country to
//! country are written neutrally (`Oem3` is `Ö` on a German keyboard, `` ` `` on an
//! American one).
//!
//! `RegisterHotKey` takes the combination from every other program while it is
//! registered, so what types needs Ctrl, Alt or Win with it (Shift alone would take
//! the key from typing), and F1-F12, the editing and the media keys need at least one
//! modifier. F13-F24, Pause, Scroll Lock and the keys that open a program, which
//! hardly anything else uses, may stand alone.
//!
//! Keys that only a keyboard itself tells of (`G1`, `Ctrl+DialLeft`; see
//! [`candela_core::heard`]) are written the same way. Windows knows nothing of them, so
//! they take nothing from any program and may stand alone, too. The numbered buttons among
//! them have their device behind them: `Button5@3344-0194` is button 5 of the stick with
//! those USB ids ([`DeviceTag`]).
//!
//! Three buttons of the mouse are written like keys, with Windows' own codes:
//! `MouseMiddle` (the wheel's press), `MouseBack` and `MouseForward`, alone or with
//! modifiers (`Ctrl+MouseBack`). `RegisterHotKey` doesn't take them: the service looks
//! whether one is down ([`Hotkey::is_mouse`]). They take nothing from any program either,
//! as the program in front gets the click too. The left and right buttons are never
//! hotkeys: every program needs them.

use candela_core::heard::{DeviceTag, HeardKey};
use serde::Serialize;
use std::fmt;

/// A key with its modifiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    /// Windows virtual-key code (`VK_*`), or a number above all of those for a key that
    /// only a keyboard itself tells of ([`Hotkey::heard`]).
    pub vk: u32,
    /// The device a numbered button is on; none for every other key.
    pub on: Option<DeviceTag>,
}

/// Where the numbers of the keys begin that Windows has no code for.
const HEARD: u32 = 0x1_0000;

/// Why a key can't be a hotkey.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Problem {
    /// It types something: it needs Ctrl, Alt or Win.
    Types,
    /// It does something everywhere by itself: it needs Ctrl, Alt, Shift or Win.
    Alone,
    /// F12, which Windows keeps for debuggers.
    Debugger,
    /// Windows' own, such as Alt+Tab and Ctrl+Alt+Delete.
    Windows,
    /// Pause or Scroll Lock with Ctrl: the keyboard sends Break instead, so the key never comes.
    Break,
}

/// Keys with names, besides letters, digits and F1-F24: the name, the virtual-key
/// code, and what a browser calls the key (`KeyboardEvent.code`) where that is
/// another name.
const NAMED: &[(&str, u32, &str)] = &[
    ("Space", 0x20, ""),
    ("Tab", 0x09, ""),
    ("Enter", 0x0D, "NumpadEnter"),
    ("Backspace", 0x08, ""),
    ("PageUp", 0x21, ""),
    ("PageDown", 0x22, ""),
    ("End", 0x23, ""),
    ("Home", 0x24, ""),
    ("Insert", 0x2D, ""),
    ("Delete", 0x2E, ""),
    ("PrintScreen", 0x2C, ""),
    ("Pause", 0x13, ""),
    ("ScrollLock", 0x91, ""),
    ("Menu", 0x5D, "ContextMenu"),
    ("Left", 0x25, "ArrowLeft"),
    ("Up", 0x26, "ArrowUp"),
    ("Right", 0x27, "ArrowRight"),
    ("Down", 0x28, "ArrowDown"),
    ("NumpadPlus", 0x6B, "NumpadAdd"),
    ("NumpadMinus", 0x6D, "NumpadSubtract"),
    ("NumpadMultiply", 0x6A, ""),
    ("NumpadDivide", 0x6F, ""),
    ("NumpadDecimal", 0x6E, ""),
    ("VolumeMute", 0xAD, "AudioVolumeMute"),
    ("VolumeDown", 0xAE, "AudioVolumeDown"),
    ("VolumeUp", 0xAF, "AudioVolumeUp"),
    ("MediaNext", 0xB0, "MediaTrackNext"),
    ("MediaPrevious", 0xB1, "MediaTrackPrevious"),
    ("MediaStop", 0xB2, ""),
    ("MediaPlay", 0xB3, "MediaPlayPause"),
    ("LaunchMail", 0xB4, ""),
    ("LaunchMedia", 0xB5, "MediaSelect"),
    ("LaunchApp1", 0xB6, ""),
    ("LaunchApp2", 0xB7, ""),
    ("BrowserBack", 0xA6, ""),
    ("BrowserForward", 0xA7, ""),
    ("BrowserRefresh", 0xA8, ""),
    ("BrowserStop", 0xA9, ""),
    ("BrowserSearch", 0xAA, ""),
    ("BrowserFavorites", 0xAB, ""),
    ("BrowserHome", 0xAC, ""),
];

/// Keys with a sign that a browser only knows by their place: these four have the same
/// sign in every country, the rest another one in each.
const SIGNS: &[(&str, u32)] = &[
    ("Plus", 0xBB),
    ("Comma", 0xBC),
    ("Minus", 0xBD),
    ("Period", 0xBE),
    ("Oem1", 0xBA),
    ("Oem2", 0xBF),
    ("Oem3", 0xC0),
    ("Oem4", 0xDB),
    ("Oem5", 0xDC),
    ("Oem6", 0xDD),
    ("Oem7", 0xDE),
    ("Oem8", 0xDF),
    ("Oem102", 0xE2),
    // Beside the right Shift and on the numeric pad of Brazilian keyboards.
    ("AbntC1", 0xC1),
    ("AbntC2", 0xC2),
];

/// The mouse's buttons that can be hotkeys, by Windows' codes: `VK_MBUTTON`, `VK_XBUTTON1`
/// (back, the rear side button) and `VK_XBUTTON2` (forward, the front one).
const MOUSE: &[(&str, u32)] = &[("MouseMiddle", 0x04), ("MouseBack", 0x05), ("MouseForward", 0x06)];

/// Keys that are never hotkeys, but that one can press ([`Hotkey::read_to_press`]), by what
/// a browser calls them.
const TO_PRESS: &[(&str, u32)] = &[
    ("Escape", 0x1B),
    ("CapsLock", 0x14),
    ("NumLock", 0x90),
    ("ShiftLeft", 0xA0),
    ("ShiftRight", 0xA1),
    ("ControlLeft", 0xA2),
    ("ControlRight", 0xA3),
    ("AltLeft", 0xA4),
    ("AltRight", 0xA5),
    ("MetaLeft", 0x5B),
    ("MetaRight", 0x5C),
];

/// What people call the left and right buttons, which are never hotkeys.
const MOUSE_NEVER: &[&str] = &["mouseleft", "mouseright", "mouse1", "mouse2", "lbutton", "rbutton", "leftbutton", "rightbutton"];

/// Other spellings people write.
const ALIASES: &[(&str, &str)] = &[
    ("mouse3", "MouseMiddle"),
    ("mouse4", "MouseBack"),
    ("mouse5", "MouseForward"),
    ("pgup", "PageUp"),
    ("pgdn", "PageDown"),
    ("pagedn", "PageDown"),
    ("ins", "Insert"),
    ("del", "Delete"),
    ("return", "Enter"),
    ("prtsc", "PrintScreen"),
    ("break", "Pause"),
    ("scroll", "ScrollLock"),
    ("scrlk", "ScrollLock"),
];

const VK_F1: u32 = 0x70;
const VK_F4: u32 = 0x73;
const VK_F12: u32 = 0x7B;
const VK_NUMPAD0: u32 = 0x60;
const VK_TAB: u32 = 0x09;
const VK_DELETE: u32 = 0x2E;

/// The virtual-key code of a key name (any case), or `None`.
fn key_code(name: &str) -> Option<u32> {
    let lower = name.to_ascii_lowercase();
    let canonical = ALIASES
        .iter()
        .find(|(alias, _)| *alias == lower)
        .map_or(lower.as_str(), |(_, to)| to);
    if let Some((_, vk, _)) = NAMED
        .iter()
        .find(|(n, _, code)| [n, code].iter().any(|x| x.eq_ignore_ascii_case(canonical)))
    {
        return Some(*vk);
    }
    if let Some((_, vk)) = SIGNS.iter().chain(MOUSE).find(|(n, _)| n.eq_ignore_ascii_case(canonical)) {
        return Some(*vk);
    }
    if let Some(key) = HeardKey::read(canonical) {
        return Some(HEARD + key.number());
    }
    let bytes = canonical.as_bytes();
    match bytes {
        // Letters and digits are their ASCII capitals.
        [c] if c.is_ascii_alphanumeric() => Some(u32::from(c.to_ascii_uppercase())),
        [b'f', rest @ ..] if !rest.is_empty() => {
            let n: u32 = std::str::from_utf8(rest).ok()?.parse().ok()?;
            (1..=24).contains(&n).then(|| VK_F1 + n - 1)
        }
        _ => {
            let digit = canonical
                .strip_prefix("numpad")
                .or_else(|| canonical.strip_prefix("num"))?;
            let n: u32 = digit.parse().ok()?;
            (n <= 9 && digit.len() == 1).then(|| VK_NUMPAD0 + n)
        }
    }
}

/// The virtual-key code of the key a browser calls `code` (`KeyboardEvent.code`), for the
/// keys that have the same one with every layout. The others go by their place, and the
/// layout says which key it is.
pub fn code_of_place(code: &str) -> Option<u32> {
    let by_place = SIGNS.iter().any(|(n, _)| *n == code) || code.starts_with("Key") || code.starts_with("Digit");
    // One letter or digit is no place, and neither is another spelling.
    let known = code.len() > 1 && !by_place && !ALIASES.iter().any(|(alias, _)| alias.eq_ignore_ascii_case(code));
    // A browser never sees a key that only the keyboard tells of, and a button of the
    // mouse is no place on a keyboard.
    if known { key_code(code).filter(|vk| *vk < HEARD && !is_mouse(*vk)) } else { None }
}

/// The same for the keys that a hotkey can only press.
pub fn code_to_press(code: &str) -> Option<u32> {
    TO_PRESS.iter().find(|(name, _)| name.eq_ignore_ascii_case(code)).map(|(_, vk)| *vk)
}

/// Whether a virtual-key code is one of the mouse's buttons that can be hotkeys.
fn is_mouse(vk: u32) -> bool {
    MOUSE.iter().any(|(_, code)| *code == vk)
}

fn heard_key(vk: u32) -> Option<HeardKey> {
    vk.checked_sub(HEARD).and_then(HeardKey::of_number)
}

/// The name of a virtual-key code, as [`Hotkey`]'s `Display` writes it.
fn key_name(vk: u32) -> String {
    if let Some(key) = heard_key(vk) {
        return key.name().to_string();
    }
    let named = NAMED.iter().map(|(name, code, _)| (*name, *code));
    if let Some((name, _)) = named.chain([SIGNS, MOUSE, TO_PRESS].concat()).find(|(_, code)| *code == vk) {
        return name.to_string();
    }
    match vk {
        0x30..=0x39 | 0x41..=0x5A => char::from_u32(vk).map(String::from).unwrap_or_default(),
        v if (VK_F1..VK_F1 + 24).contains(&v) => format!("F{}", v - VK_F1 + 1),
        v if (VK_NUMPAD0..VK_NUMPAD0 + 10).contains(&v) => format!("Numpad{}", v - VK_NUMPAD0),
        v => format!("0x{v:02X}"),
    }
}

/// Whether a virtual-key code is a key that can be one of a hotkey: Candela has a name for
/// it.
pub fn known(vk: u32) -> bool {
    !key_name(vk).starts_with("0x") && !TO_PRESS.iter().any(|(_, code)| *code == vk)
}

impl Hotkey {
    /// No key, without modifiers.
    pub const NONE: Hotkey = Hotkey { ctrl: false, alt: false, shift: false, win: false, vk: 0, on: None };

    /// `key` alone, without modifiers; `on` the device it is on, for a numbered button.
    pub fn of_heard(key: HeardKey, on: Option<DeviceTag>) -> Hotkey {
        Hotkey { vk: HEARD + key.number(), on: on.filter(|_| key.is_numbered()), ..Hotkey::NONE }
    }

    /// The same key without its modifiers.
    pub fn alone(&self) -> Hotkey {
        Hotkey { vk: self.vk, on: self.on, ..Hotkey::NONE }
    }

    /// The key, if it is one that only a keyboard itself tells of: Windows can't register
    /// it, Candela listens to the keyboard.
    pub fn heard(&self) -> Option<HeardKey> {
        heard_key(self.vk)
    }

    /// Whether the key is a button of the mouse (`MouseMiddle`, `MouseBack`,
    /// `MouseForward`): Windows can't register it, Candela looks whether it is down. The
    /// program in front gets the click as well.
    pub fn is_mouse(&self) -> bool {
        is_mouse(self.vk)
    }

    /// Parses `"Ctrl+Shift+O"`: modifiers (`Ctrl`, `Alt`, `Shift`, `Win`) and one
    /// key, joined by `+`, in any case. An empty text means no key (`Ok(None)`). A key
    /// that can't be a hotkey is refused.
    pub fn parse(text: &str) -> Result<Option<Hotkey>, String> {
        let key = Hotkey::read(text)?;
        match key.and_then(|k| k.problem().map(|p| k.refused(p))) {
            Some(refused) => Err(refused),
            None => Ok(key),
        }
    }

    /// Like [`Hotkey::parse`], with any key Candela knows: [`Hotkey::problem`] says
    /// whether it can be a hotkey.
    pub fn read(text: &str) -> Result<Option<Hotkey>, String> {
        Hotkey::read_with(text, key_code)
    }

    /// Like [`Hotkey::read`], for a key that a hotkey is to press: Escape and Shift alone
    /// will do as well.
    pub fn read_to_press(text: &str) -> Result<Option<Hotkey>, String> {
        Hotkey::read_with(text, |name| key_code(name).or_else(|| code_to_press(name)))
    }

    fn read_with(text: &str, code_of: impl Fn(&str) -> Option<u32>) -> Result<Option<Hotkey>, String> {
        let text = text.trim();
        if text.is_empty() {
            return Ok(None);
        }
        let mut key = Hotkey::NONE;
        let mut vk = None;
        let (text, device) = match text.split_once('@') {
            Some((keys, device)) => (keys.trim_end(), Some(device.trim())),
            None => (text, None),
        };
        for part in text.split('+').map(str::trim) {
            let flag = match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => &mut key.ctrl,
                "alt" => &mut key.alt,
                "shift" => &mut key.shift,
                "win" | "windows" | "super" => &mut key.win,
                "" => {
                    return Err(format!(
                        "{text:?}: write the keys joined by +, like Ctrl+Shift+O"
                    ));
                }
                lower if MOUSE_NEVER.contains(&lower) => {
                    return Err(format!(
                        "{text:?}: the left and right mouse buttons can't be hotkeys, as every program needs them; \
                         the wheel's press and the side buttons can"
                    ));
                }
                _ => {
                    let code = code_of(part)
                        .ok_or_else(|| format!("{text:?}: {part:?} is not a key Candela knows"))?;
                    if vk.replace(code).is_some() {
                        return Err(format!(
                            "{text:?}: only one key besides Ctrl, Alt, Shift and Win"
                        ));
                    }
                    continue;
                }
            };
            *flag = true;
        }
        key.vk = vk.ok_or_else(|| {
            format!("{text:?}: a key is missing (Ctrl, Alt, Shift and Win only modify one)")
        })?;
        key.on = match (heard_key(key.vk).is_some_and(HeardKey::is_numbered), device) {
            (true, Some(device)) => Some(DeviceTag::read(device).ok_or_else(|| {
                format!("{device:?}: a device is written with its USB ids, like Button5@3344-0194")
            })?),
            (true, None) => {
                return Err(format!("{text:?}: a numbered button needs its device behind it, like Button5@3344-0194"));
            }
            (false, Some(_)) => return Err(format!("{text:?}: only a numbered button has a device behind it")),
            (false, None) => None,
        };
        Ok(Some(key))
    }

    /// Why it can't be used at all: it would take a key other programs need.
    pub fn problem(&self) -> Option<Problem> {
        let strong = self.ctrl || self.alt || self.win;
        // F13-F24, Pause, Scroll Lock, search, favourites and home in a browser, the keys
        // that open a program, those no other program sees, and the mouse's buttons, which
        // the program in front gets as well.
        let lone_ok = (VK_F1 + 12..VK_F1 + 24).contains(&self.vk)
            || matches!(self.vk, 0x13 | 0x91 | 0xAA..=0xAC | 0xB4..=0xB7)
            || self.heard().is_some()
            || self.is_mouse();
        if self.types() && !strong {
            Some(Problem::Types)
        } else if !strong && !self.shift && !lone_ok {
            Some(Problem::Alone)
        } else {
            None
        }
    }

    /// Why it can't be set now, though one set earlier goes on working.
    pub fn problem_when_new(&self) -> Option<Problem> {
        let windows = match self.vk {
            VK_DELETE => self.ctrl && self.alt,
            VK_TAB => self.alt || self.win,
            VK_F4 => self.alt,
            // Win+L locks the PC.
            0x4C => self.win && !self.ctrl && !self.alt && !self.shift,
            // F13-F24 with Win open Narrator, Copilot, the projector menu and more.
            0x7C..=0x87 => self.win,
            _ => false,
        };
        self.problem()
            .or((self.vk == VK_F12).then_some(Problem::Debugger))
            .or(windows.then_some(Problem::Windows))
            .or((self.ctrl && matches!(self.vk, 0x13 | 0x91)).then_some(Problem::Break))
    }

    /// A digit of the number pad: the key it sends with Num Lock off (Numpad1 is End,
    /// Numpad2 Down …), with the same modifiers, to be registered too. `None` for others.
    pub fn numpad_twin(&self) -> Option<Hotkey> {
        const OFF: [u32; 10] = [0x2D, 0x23, 0x28, 0x22, 0x25, 0x0C, 0x27, 0x24, 0x26, 0x21];
        let digit = self.vk.checked_sub(VK_NUMPAD0).filter(|d| *d < 10)?;
        Some(Hotkey { vk: OFF[digit as usize], ..*self })
    }

    /// `problem` in words.
    pub fn refused(&self, problem: Problem) -> String {
        match problem {
            Problem::Types => format!("{self}: keys that type something need Ctrl, Alt or Win with them"),
            Problem::Alone => format!("{self}: this key needs Ctrl, Alt, Shift or Win with it"),
            Problem::Debugger => format!("{self}: Windows keeps F12 for debuggers"),
            Problem::Windows => format!("{self} belongs to Windows"),
            Problem::Break => format!("{self}: with Ctrl the keyboard sends Break instead, so the key never comes"),
        }
    }

    /// Whether the key types something on its own.
    fn types(&self) -> bool {
        matches!(self.vk, 0x08 | VK_TAB | 0x0D | 0x20 | 0x30..=0x39 | 0x41..=0x5A | 0x60..=0x6F | 0xBA..=0xC2 | 0xDB..=0xE2)
    }

    /// Whether Windows takes it for AltGr, which types a character on many keyboards.
    pub fn is_altgr(&self) -> bool {
        self.ctrl && self.alt && !self.win && self.types()
    }

    /// Whether most programs do something with it themselves (Ctrl+C), which they no
    /// longer can while it is a hotkey.
    pub fn is_common(&self) -> bool {
        let edits = self.types() || matches!(self.vk, 0x21..=0x28 | 0x2D | VK_DELETE);
        self.ctrl && !self.alt && !self.win && !self.shift && edits
    }

    /// Whether what stands on the key depends on the keyboard, or its name is a sign
    /// written out: then the layout in use says what to show.
    pub fn has_sign(&self) -> bool {
        SIGNS.iter().any(|(_, vk)| *vk == self.vk)
    }

    /// The modifier flags for `RegisterHotKey` (`MOD_ALT` 1, `MOD_CONTROL` 2,
    /// `MOD_SHIFT` 4, `MOD_WIN` 8), without `MOD_NOREPEAT`.
    pub fn modifiers(&self) -> u32 {
        u32::from(self.alt)
            | u32::from(self.ctrl) << 1
            | u32::from(self.shift) << 2
            | u32::from(self.win) << 3
    }
}

impl fmt::Display for Hotkey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (on, name) in [
            (self.ctrl, "Ctrl+"),
            (self.alt, "Alt+"),
            (self.shift, "Shift+"),
            (self.win, "Win+"),
        ] {
            if on {
                f.write_str(name)?;
            }
        }
        f.write_str(&key_name(self.vk))?;
        match self.on {
            Some(device) => write!(f, "@{device}"),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Hotkey {
        Hotkey::parse(text).unwrap().unwrap()
    }

    #[test]
    fn parses_modifiers_and_one_key_in_any_case() {
        let k = parse("Ctrl+Shift+O");
        assert!(k.ctrl && k.shift && !k.alt && !k.win);
        assert_eq!(k.vk, 0x4F);
        assert_eq!(k.modifiers(), 2 | 4);
        assert_eq!(parse(" control + shift + o "), k);
        assert_eq!(parse("alt+F10").vk, 0x79);
        assert_eq!(parse("Win+Alt+7").vk, 0x37);
        assert_eq!(parse("Ctrl+Alt+PgUp").vk, 0x21);
        assert_eq!(parse("Ctrl+Numpad5").vk, 0x65);
        assert_eq!(parse("Alt+Shift+Win+Ctrl+Z").modifiers(), 15);
    }

    #[test]
    fn writes_the_canonical_form_back() {
        for (input, out) in [
            ("shift+ctrl+o", "Ctrl+Shift+O"),
            ("ALT+f12", "Alt+F12"),
            ("win+del", "Win+Delete"),
            ("f13", "F13"),
            ("Pause", "Pause"),
            ("ctrl+num0", "Ctrl+Numpad0"),
            ("ctrl+alt+arrowup", "Ctrl+Alt+Up"),
            ("ctrl+numpadadd", "Ctrl+NumpadPlus"),
            ("ctrl+alt+oem3", "Ctrl+Alt+Oem3"),
            ("ctrl+alt+comma", "Ctrl+Alt+Comma"),
            ("ctrl+AudioVolumeUp", "Ctrl+VolumeUp"),
            ("mediaselect", "LaunchMedia"),
            ("ctrl+numpadenter", "Ctrl+Enter"),
        ] {
            let k = parse(input);
            assert_eq!(k.to_string(), out);
            assert_eq!(parse(&k.to_string()), k, "{out} parses back");
        }
    }

    #[test]
    fn empty_means_no_key() {
        assert_eq!(Hotkey::parse(""), Ok(None));
        assert_eq!(Hotkey::parse("   "), Ok(None));
    }

    #[test]
    fn refuses_what_would_take_keys_from_other_programs() {
        for bad in [
            "O",
            "Shift+O",
            "Shift+5",
            "Space",
            "F5",
            "Home",
            "Shift+Space",
            "Up",
            "NumpadMinus",
            "Oem3",
            "Shift+Comma",
            "Shift+Tab",
            "Enter",
            "VolumeUp",
            "BrowserBack",
        ] {
            assert!(Hotkey::parse(bad).is_err(), "{bad} must be refused");
        }
        // Any of them can be asked about.
        assert_eq!(Hotkey::read("Shift+O").unwrap().unwrap().problem(), Some(Problem::Types));
        assert_eq!(Hotkey::read("Home").unwrap().unwrap().problem(), Some(Problem::Alone));
        // F13-F24, Pause and Scroll Lock are nobody's; F-keys with Shift are fine.
        for ok in [
            "F13", "F24", "Pause", "ScrollLock", "Shift+F5", "Ctrl+Home", "Ctrl+Alt+Down", "Alt+NumpadMinus",
            "LaunchApp2", "BrowserHome", "Shift+VolumeUp", "Ctrl+Alt+Oem3", "Alt+F12",
        ] {
            assert!(Hotkey::parse(ok).is_ok(), "{ok} must be accepted");
        }
    }

    #[test]
    fn explains_what_is_wrong() {
        let e = Hotkey::parse("Ctrl+Shift").unwrap_err();
        assert!(e.contains("missing"), "{e}");
        let e = Hotkey::parse("Ctrl+O+P").unwrap_err();
        assert!(e.contains("only one key"), "{e}");
        let e = Hotkey::parse("Ctrl+Banana").unwrap_err();
        assert!(e.contains("Banana"), "{e}");
        let e = Hotkey::parse("Ctrl++O").unwrap_err();
        assert!(e.contains("joined by +"), "{e}");
        assert!(Hotkey::parse("Ctrl+F25").is_err());
        assert!(Hotkey::parse("Ctrl+F0").is_err());
        assert!(Hotkey::parse("Ctrl+Numpad10").is_err());
    }

    #[test]
    fn new_keys_are_checked_for_more() {
        for (text, problem) in [
            ("Ctrl+F12", Problem::Debugger),
            ("Alt+Tab", Problem::Windows),
            ("Ctrl+Alt+Delete", Problem::Windows),
            ("Alt+F4", Problem::Windows),
            ("Win+L", Problem::Windows),
            ("Win+F13", Problem::Windows),
            ("Ctrl+Win+F24", Problem::Windows),
            ("Ctrl+Pause", Problem::Break),
            ("Ctrl+Shift+ScrollLock", Problem::Break),
        ] {
            assert_eq!(parse(text).problem_when_new(), Some(problem), "{text}");
        }
        for ok in ["Ctrl+Alt+L", "Ctrl+Delete", "Ctrl+Tab", "Ctrl+F4", "Win+Shift+L", "F13", "Ctrl+Alt+Shift+F24", "Win+F5", "Pause", "Alt+ScrollLock"] {
            assert_eq!(parse(ok).problem_when_new(), None, "{ok}");
        }
        assert_eq!(serde_json::to_value(Problem::Types).unwrap(), "types");
    }

    #[test]
    fn a_number_pads_digit_has_the_key_it_sends_with_num_lock_off_as_its_twin() {
        for (text, twin) in [("Ctrl+Numpad1", "Ctrl+End"), ("Alt+Numpad2", "Alt+Down"), ("Ctrl+Shift+Numpad0", "Ctrl+Shift+Insert"), ("Ctrl+Numpad9", "Ctrl+PageUp")] {
            assert_eq!(parse(text).numpad_twin().map(|k| k.to_string()).as_deref(), Some(twin), "{text}");
        }
        assert_eq!(parse("Ctrl+End").numpad_twin(), None);
        assert_eq!(parse("Ctrl+NumpadAdd").numpad_twin(), None);
    }

    #[test]
    fn altgr_and_what_programs_use_are_known() {
        assert!(parse("Ctrl+Alt+Q").is_altgr() && parse("Ctrl+Alt+Shift+Oem7").is_altgr());
        // Nothing is typed with an F key, nor with Win held.
        assert!(!parse("Ctrl+Alt+F5").is_altgr() && !parse("Ctrl+Alt+Win+Q").is_altgr() && !parse("Ctrl+Q").is_altgr());
        assert!(parse("Ctrl+C").is_common() && parse("Ctrl+Left").is_common());
        assert!(!parse("Ctrl+Shift+C").is_common() && !parse("Ctrl+F5").is_common() && !parse("Alt+C").is_common());
    }

    #[test]
    fn a_browsers_name_gives_a_key_only_where_every_layout_agrees() {
        for (code, vk) in [("F13", 0x7C), ("ArrowUp", 0x26), ("Numpad5", 0x65), ("NumpadAdd", 0x6B), ("AudioVolumeMute", 0xAD), ("Space", 0x20)] {
            assert_eq!(code_of_place(code), Some(vk), "{code}");
        }
        // Letters, digits and signs go by their place; and these are no keys.
        for code in ["KeyZ", "Digit1", "Comma", "Minus", "Oem3", "Semicolon", "z", "5", "del", "Fn", ""] {
            assert_eq!(code_of_place(code), None, "{code}");
        }
        assert!(known(0xC0) && known(0x41) && !known(0x07));
    }

    #[test]
    fn escape_and_shift_alone_can_be_pressed_but_are_no_hotkeys() {
        for (text, out) in [("escape", "Escape"), ("shift+escape", "Shift+Escape"), ("shiftleft", "ShiftLeft"), ("ctrl+ALTRIGHT", "Ctrl+AltRight"), ("K", "K")] {
            assert_eq!(Hotkey::read_to_press(text).unwrap().unwrap().to_string(), out);
        }
        assert!(Hotkey::read_to_press("Shift").is_err(), "which Shift?");
        for (name, vk) in TO_PRESS {
            assert!(Hotkey::read(&format!("Ctrl+Alt+{name}")).is_err(), "{name}");
            assert!(!known(*vk) && code_of_place(name).is_none(), "{name}");
        }
    }

    #[test]
    fn a_numbered_button_goes_with_its_device() {
        for (text, out) in [
            ("button5@3344-0194", "Button5@3344-0194"),
            ("Ctrl + hat1up @ 3344-0194-1A2B3C4D", "Ctrl+Hat1Up@3344-0194-1a2b3c4d"),
            ("dial2left@0fd9-0084", "Dial2Left@0fd9-0084"),
        ] {
            let key = parse(text);
            assert_eq!(key.to_string(), out);
            assert_eq!(parse(out), key);
            assert!(key.heard().is_some() && key.on.is_some() && key.problem_when_new().is_none() && !key.is_mouse());
            assert_eq!(key.alone(), Hotkey::of_heard(key.heard().unwrap(), key.on));
        }
        // The same button of another device is another key.
        assert_ne!(parse("Button5@3344-0194"), parse("Button5@3344-0195"));
        for bad in ["Button5", "Button129@3344-0194", "Button5@", "Button5@stick", "G1@3344-0194", "Ctrl+O@3344-0194", "@3344-0194"] {
            assert!(Hotkey::read(bad).is_err(), "{bad}");
        }
        // Any other key has none, whoever says so.
        let tag = DeviceTag::read("3344-0194");
        assert_eq!(Hotkey::of_heard(HeardKey::named("G1"), tag).to_string(), "G1");
        assert_eq!(code_of_place("Button5"), None);
    }

    #[test]
    fn keys_only_a_keyboard_tells_of_are_written_like_the_others() {
        for (text, out) in [
            ("g1", "G1"),
            ("ctrl+shift+G18", "Ctrl+Shift+G18"),
            ("DialLeft", "DialLeft"),
            ("alt+winlock", "Alt+WinLock"),
            ("KeyboardVolumeUp", "KeyboardVolumeUp"),
        ] {
            let key = parse(text);
            assert_eq!(key.to_string(), out);
            assert_eq!(key.heard().map(HeardKey::name), out.rsplit('+').next());
            assert_eq!(parse(out), key);
            // They take nothing from anybody.
            assert_eq!(key.problem_when_new(), None, "{text}");
            assert!(!key.is_altgr() && !key.is_common() && !key.has_sign(), "{text}");
            assert!(known(key.vk));
        }
        assert_eq!(Hotkey::of_heard(HeardKey::named("M2"), None), parse("M2"));
        // Windows' own keys aren't among them, whatever they look like.
        for text in ["Ctrl+G", "Ctrl+M", "F1+Ctrl", "Ctrl+VolumeUp"] {
            assert_eq!(parse(text).heard(), None, "{text}");
        }
        assert!(Hotkey::read("G19").is_err() && Hotkey::read("M4").is_err());
        assert_eq!(code_of_place("G1"), None);
        assert_eq!(code_of_place("Profile"), None);
    }

    #[test]
    fn three_buttons_of_the_mouse_are_written_like_keys() {
        for (text, out, vk) in [
            ("MouseMiddle", "MouseMiddle", 0x04),
            ("mouseback", "MouseBack", 0x05),
            ("ctrl+MouseForward", "Ctrl+MouseForward", 0x06),
            ("Mouse3", "MouseMiddle", 0x04),
            ("shift+mouse4", "Shift+MouseBack", 0x05),
            ("Win+Alt+Mouse5", "Alt+Win+MouseForward", 0x06),
            ("Ctrl+Alt+Shift+Win+MouseBack", "Ctrl+Alt+Shift+Win+MouseBack", 0x05),
        ] {
            let key = parse(text);
            assert_eq!((key.to_string().as_str(), key.vk), (out, vk), "{text}");
            assert_eq!(parse(out), key, "{out} reads back");
            assert!(key.is_mouse() && key.heard().is_none() && known(key.vk), "{text}");
            // They take nothing from any program: the one in front gets the click too.
            assert_eq!((key.problem(), key.problem_when_new()), (None, None), "{text}");
            assert!(!key.is_altgr() && !key.is_common() && !key.has_sign(), "{text}");
        }
        for not in ["Ctrl+M", "F13", "G1", "Ctrl+Alt+Delete"] {
            assert!(!parse(not).is_mouse(), "{not}");
        }
        // The left and right buttons, however they are written, alone or not.
        for never in ["MouseLeft", "mouseright", "Mouse1", "Ctrl+Mouse2", "Alt+LButton", "Shift+RButton", "Ctrl+Alt+MouseLeft"] {
            let e = Hotkey::read(never).unwrap_err();
            assert!(e.contains("left and right mouse buttons"), "{never}: {e}");
        }
        assert!(Hotkey::read("Mouse6").is_err() && Hotkey::read("MouseWheel").is_err());
        // Not their codes either: nobody can write them.
        assert!(!known(0x01) && !known(0x02));
        // A browser sees no mouse button as a place on a keyboard.
        for code in ["MouseBack", "MouseMiddle", "Mouse4"] {
            assert_eq!(code_of_place(code), None, "{code}");
        }
    }

    #[test]
    fn every_name_is_written_once_and_reads_back() {
        let names: Vec<(&str, u32)> =
            NAMED.iter().map(|(n, vk, _)| (*n, *vk)).chain(SIGNS.iter().copied()).chain(MOUSE.iter().copied()).collect();
        for (i, (name, vk)) in names.iter().enumerate() {
            assert_eq!((key_code(name), key_name(*vk).as_str()), (Some(*vk), *name));
            assert!(!names[..i].iter().any(|(n, v)| n == name || v == vk), "{name} twice");
        }
    }
}
