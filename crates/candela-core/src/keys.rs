//! The keys of a keyboard, by the names its lighting gives them ([`ZoneInfo::led_names`]):
//! which place on a keyboard each is, as browsers name it (`KeyboardEvent.code`), and
//! which size of keyboard has such keys, with what it has besides them. A keyboard that
//! tells of keys of its own ([`crate::heard`]) knows better than its lights which ones
//! those are.

use crate::chroma::normalize;
use crate::device::ZoneInfo;
use crate::heard::{HeardKey, HearsKeys};
use crate::layout::zone_points;
use serde::Serialize;

/// Key names ([`normalize`]d) and the place each stands for, apart from letters, digits,
/// F keys and the numeric pad's digits.
const PLACES: &[(&[&str], &str)] = &[
    (&["esc", "escape"], "Escape"),
    (&["print", "printscreen", "prtsc", "prtscn", "prtscr"], "PrintScreen"),
    (&["scrolllock", "scroll", "scrlk"], "ScrollLock"),
    (&["pause", "pause/break", "break"], "Pause"),
    (&["`", "~", "grave", "backtick", "tilde"], "Backquote"),
    (&["-", "minus"], "Minus"),
    (&["=", "equals", "equal"], "Equal"),
    (&["backspace", "bksp"], "Backspace"),
    (&["insert", "ins"], "Insert"),
    (&["home"], "Home"),
    (&["pageup", "pgup"], "PageUp"),
    (&["tab"], "Tab"),
    (&["[", "leftbracket"], "BracketLeft"),
    (&["]", "rightbracket"], "BracketRight"),
    // Above Enter on American keyboards, left of it on European ones: one place.
    (&["\\", "\\(ansi)", "backslash", "#", "#(iso)", "iso#"], "Backslash"),
    (&["delete", "del"], "Delete"),
    (&["end"], "End"),
    (&["pagedown", "pgdn"], "PageDown"),
    (&["capslock", "caps"], "CapsLock"),
    (&[";", "semicolon"], "Semicolon"),
    (&["'", "quote", "apostrophe"], "Quote"),
    (&["enter", "return", "enter(iso)"], "Enter"),
    (&["leftshift", "lshift", "shift"], "ShiftLeft"),
    (&["\\(iso)", "iso\\"], "IntlBackslash"),
    (&[",", "comma"], "Comma"),
    (&[".", "period", "dot"], "Period"),
    (&["/", "slash"], "Slash"),
    (&["ro", "/(abnt2)"], "IntlRo"),
    (&["yen"], "IntlYen"),
    (&["muhenkan"], "NonConvert"),
    (&["henkan"], "Convert"),
    (&["kana"], "KanaMode"),
    (&["rightshift", "rshift"], "ShiftRight"),
    (&["up", "uparrow"], "ArrowUp"),
    (&["left", "leftarrow"], "ArrowLeft"),
    (&["down", "downarrow"], "ArrowDown"),
    (&["right", "rightarrow"], "ArrowRight"),
    (&["leftctrl", "lctrl", "leftcontrol", "ctrl", "control"], "ControlLeft"),
    (&["leftwin", "lwin", "leftwindows", "win", "windows", "leftsuper", "super"], "MetaLeft"),
    (&["leftalt", "lalt", "alt"], "AltLeft"),
    (&["space", "spacebar"], "Space"),
    (&["rightalt", "ralt", "altgr"], "AltRight"),
    (&["rightwin", "rwin", "rightwindows"], "MetaRight"),
    (&["menu", "rightmenu", "application", "app"], "ContextMenu"),
    (&["rightctrl", "rctrl", "rightcontrol"], "ControlRight"),
    (&["numlock", "numlk"], "NumLock"),
    (&["kp/", "kpdivide", "kpslash"], "NumpadDivide"),
    (&["kp*", "kpmultiply", "kpasterisk"], "NumpadMultiply"),
    (&["kp-", "kpminus", "kpsubtract"], "NumpadSubtract"),
    (&["kp+", "kpplus", "kpadd"], "NumpadAdd"),
    (&["kpenter"], "NumpadEnter"),
    (&["kp.", "kpdecimal", "kpdel", "kpperiod"], "NumpadDecimal"),
    (&["mute"], "AudioVolumeMute"),
    (&["volumeup", "vol+"], "AudioVolumeUp"),
    (&["volumedown", "vol-"], "AudioVolumeDown"),
    (&["next", "nexttrack"], "MediaTrackNext"),
    (&["previous", "previoustrack"], "MediaTrackPrevious"),
    (&["stop"], "MediaStop"),
    (&["play", "play/pause", "playpause"], "MediaPlayPause"),
];

/// Letters, digits, F keys and the numeric pad's digits, in the order of their names.
pub(crate) const LETTERS: [&str; 26] = [
    "KeyA", "KeyB", "KeyC", "KeyD", "KeyE", "KeyF", "KeyG", "KeyH", "KeyI", "KeyJ", "KeyK", "KeyL", "KeyM", "KeyN",
    "KeyO", "KeyP", "KeyQ", "KeyR", "KeyS", "KeyT", "KeyU", "KeyV", "KeyW", "KeyX", "KeyY", "KeyZ",
];
pub(crate) const DIGITS: [&str; 10] =
    ["Digit0", "Digit1", "Digit2", "Digit3", "Digit4", "Digit5", "Digit6", "Digit7", "Digit8", "Digit9"];
pub(crate) const NUMPAD: [&str; 10] =
    ["Numpad0", "Numpad1", "Numpad2", "Numpad3", "Numpad4", "Numpad5", "Numpad6", "Numpad7", "Numpad8", "Numpad9"];
pub(crate) const F_KEYS: [&str; 24] = [
    "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12", "F13", "F14", "F15", "F16", "F17",
    "F18", "F19", "F20", "F21", "F22", "F23", "F24",
];

/// The place of a key, from its name ("Left Shift", "KP 7", "Key: Number Pad 7");
/// `None` for a light that is no key and for a key no other keyboard has.
pub fn place_of(name: &str) -> Option<&'static str> {
    let name = normalize(name);
    if let Some((_, code)) = PLACES.iter().find(|(names, _)| names.contains(&name.as_str())) {
        return Some(code);
    }
    let numbered = |prefix: &str| name.strip_prefix(prefix).filter(|d| !d.starts_with(['0', '+'])).and_then(|d| d.parse::<usize>().ok());
    if let [c] = name.as_bytes() {
        return match c {
            b'a'..=b'z' => Some(LETTERS[usize::from(c - b'a')]),
            b'0'..=b'9' => Some(DIGITS[usize::from(c - b'0')]),
            _ => None,
        };
    }
    if name == "kp0" {
        return Some(NUMPAD[0]);
    }
    numbered("kp").and_then(|n| NUMPAD.get(n)).or_else(|| F_KEYS.get(numbered("f")?.checked_sub(1)?)).copied()
}

/// Every place a key can have.
pub fn places() -> impl Iterator<Item = &'static str> {
    let numbered = LETTERS.iter().chain(&DIGITS).chain(&F_KEYS).chain(&NUMPAD);
    numbered.copied().chain(PLACES.iter().map(|(_, code)| *code))
}

/// How much of a full-size keyboard one has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Size {
    /// With the number pad and every key between it and the letters.
    #[serde(rename = "100")]
    Full,
    /// The number pad close by, with a few of the keys between.
    #[serde(rename = "96")]
    NinetySix,
    /// No number pad.
    #[serde(rename = "80")]
    Tenkeyless,
    /// The F keys and the arrows, and a few of the keys above those.
    #[serde(rename = "75")]
    SeventyFive,
    /// No F keys.
    #[serde(rename = "65")]
    SixtyFive,
    /// No arrow keys either.
    #[serde(rename = "60")]
    Sixty,
}

/// Where a key sits that keyboards of the size don't all have.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// Left of the others, as macro keys often do.
    Left,
    /// Above the others, on the left or on the right.
    TopLeft,
    TopRight,
}

/// Such a key.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Extra {
    pub name: String,
    /// What Windows sees when it is pressed, where that is known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<&'static str>,
    pub side: Side,
    /// The key as the keyboard itself tells of it; of a dial, that it is pressed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<HeardKey>,
    /// A dial that tells of being turned: left, right.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turns: Option<[HeardKey; 2]>,
}

/// A keyboard as far as its lights and its own keys tell.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Board {
    pub size: Size,
    /// The European shape: a key beside the left Shift, and a high Enter. `None`: the
    /// lights don't tell.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub iso: Option<bool>,
    /// An Fn key stands where others have the right Windows key.
    pub has_fn: bool,
    pub extras: Vec<Extra>,
}

/// Fewer keys with a known name than this, and it is no keyboard with a light under each.
const KEYS_AT_LEAST: usize = 40;

/// The keyboard a device with these zones is, or `None` when the lights don't say. `heard`:
/// the keys of its own, if it tells of some.
pub fn board_of(zones: &[ZoneInfo], heard: Option<&dyn HearsKeys>) -> Option<Board> {
    let known = |z: &ZoneInfo| z.led_names.iter().filter(|n| place_of(n).is_some()).count();
    let Some(zone) = zones.iter().max_by_key(|z| known(z)).filter(|z| known(z) >= KEYS_AT_LEAST) else {
        // Lit in a few parts. The ones with keys of their own (Corsair's K55) are full-size.
        return Some(Board { size: Size::Full, iso: None, has_fn: false, extras: with_heard(Vec::new(), heard?) });
    };
    let codes: Vec<Option<&str>> = zone.led_names.iter().map(|n| place_of(n)).collect();
    let has = |code: &str| codes.contains(&Some(code));
    // The nine keys between the letters and the number pad.
    let between = ["PrintScreen", "ScrollLock", "Pause", "Insert", "Home", "PageUp", "Delete", "End", "PageDown"];
    // Two may be missing: a wheel in their place, or no light under them.
    let all_between = between.iter().filter(|c| has(c)).count() + 2 >= between.len();
    let size = match (has("Numpad5"), has("F5"), has("ArrowUp")) {
        (true, ..) => if all_between { Size::Full } else { Size::NinetySix },
        (_, true, _) => if all_between { Size::Tenkeyless } else { Size::SeventyFive },
        (_, _, true) => Size::SixtyFive,
        _ => Size::Sixty,
    };
    let is_fn = |name: &str| matches!(normalize(name).as_str(), "fn" | "fn(mo)" | "rightfn");
    let lit = extras(zone);
    Some(Board {
        size,
        iso: Some(has("IntlBackslash")),
        has_fn: !has("MetaRight") && zone.led_names.iter().any(|n| is_fn(n)),
        extras: match heard {
            Some(heard) => with_heard(lit, heard),
            None => lit,
        },
    })
}

/// The extra keys by their lights, put right by those the keyboard tells of: keyboards of
/// one maker may have the same list of lights, whichever keys they have. The keys it tells
/// of come first, in the order it has them.
fn with_heard(lit: Vec<Extra>, heard: &dyn HearsKeys) -> Vec<Extra> {
    const LEFT: HeardKey = HeardKey::named("DialLeft");
    const RIGHT: HeardKey = HeardKey::named("DialRight");
    const PRESS: HeardKey = HeardKey::named("DialPress");
    let keys = heard.keys();
    let turns = (keys.contains(&LEFT) && keys.contains(&RIGHT)).then_some([LEFT, RIGHT]);
    let one = |&key: &HeardKey| {
        let light = lit.iter().find(|e| HeardKey::of_light(&e.name) == Some(key));
        let name = if key == PRESS { "Dial" } else { key.name() };
        let side = if key.is_macro() { Side::Left } else { Side::TopRight };
        Extra {
            name: light.map_or(name.to_string(), |e| e.name.clone()),
            // The system may hear of a media key as well.
            code: key.name().strip_prefix("Keyboard").and_then(place_of),
            side: light.map_or(side, |e| e.side),
            key: Some(key),
            turns: turns.filter(|_| key == PRESS),
        }
    };
    let mut all: Vec<Extra> = keys.iter().filter(|k| !k.is_turn()).map(one).collect();
    all.extend(lit.into_iter().filter(|e| HeardKey::of_light(&e.name).is_none_or(|key| key.is_media() && heard.leaves_media())));
    all.sort_by_key(|e| e.side as u8);
    all
}

/// The keys of `zone` that its size doesn't account for, from left to right and from the
/// top down.
fn extras(zone: &ZoneInfo) -> Vec<Extra> {
    let points = zone_points(zone);
    let at = |i: usize| points.get(i).copied().unwrap_or([0.5, 0.0]);
    let esc = zone.led_names.iter().position(|n| place_of(n) == Some("Escape")).map_or(0.0, |i| at(i)[0]);
    let mut found: Vec<(Side, [f32; 2], Extra)> = Vec::new();
    for (i, name) in zone.led_names.iter().enumerate() {
        let code = place_of(name).filter(|c| ["Audio", "Media"].iter().any(|p| c.starts_with(p)) || is_high_f(c));
        if code.is_none() && !is_extra(name) {
            continue;
        }
        let [x, y] = at(i);
        let side = if x < esc - 0.01 && y > 0.05 {
            Side::Left
        } else if x < 0.5 {
            Side::TopLeft
        } else {
            Side::TopRight
        };
        if !found.iter().any(|(.., e)| e.name == *name) {
            found.push((side, [x, y], Extra { name: name.clone(), code, side, key: None, turns: None }));
        }
    }
    // A column of keys reads from the top down, a row from the left.
    found.sort_by(|(a, p, _), (b, q, _)| {
        let along = |side: Side, [x, y]: [f32; 2]| if side == Side::Left { [y, x] } else { [x, y] };
        (*a as u8).cmp(&(*b as u8)).then(along(*a, *p).partial_cmp(&along(*b, *q)).unwrap_or(std::cmp::Ordering::Equal))
    });
    found.into_iter().map(|(.., e)| e).collect()
}

/// F13 and above.
fn is_high_f(code: &str) -> bool {
    F_KEYS[12..].contains(&code)
}

/// Whether a light without a known place belongs to a key: macro keys, a wheel, the
/// buttons for the keyboard itself.
fn is_extra(name: &str) -> bool {
    let name = normalize(name);
    let numbered = |letter: char| name.strip_prefix(letter).is_some_and(|n| n.parse::<u8>().is_ok_and(|n| (1..=24).contains(&n)));
    numbered('g') || numbered('m')
        || matches!(
            name.as_str(),
            "mr" | "profile" | "brightness" | "winlock" | "mode" | "knob" | "dial" | "steelseries" | "media" | "copilot"
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::ZoneLayout;
    use crate::products::keychron::{self, Layout};

    fn zone(names: &[(&str, [f32; 2])]) -> ZoneInfo {
        let points = names.iter().map(|(_, p)| *p).collect();
        let mut zone = ZoneInfo::new("Keys", names.len(), ZoneLayout::Points { points });
        zone.led_names = names.iter().map(|(n, _)| n.to_string()).collect();
        zone
    }

    /// The keys of a full-size keyboard as its lights name them, in its box.
    fn full(layout: Layout) -> Vec<(&'static str, [f32; 2])> {
        let names = |n: &'static str| match n {
            "Cortana" => "Scroll Lock",
            "RGB Mod+" => "Pause",
            other => other,
        };
        let above = ["Knob", "F13", "F14", "F15", "F16"];
        let keys = keychron::keys(layout).into_iter().filter(|k| !above.contains(&k.name));
        keys.map(|k| (names(k.name), [(k.x + 1.5) / 24.0, (k.y + 1.5) / 8.0])).collect()
    }

    fn without<'a>(keys: &[(&'a str, [f32; 2])], gone: impl Fn(&str) -> bool) -> Vec<(&'a str, [f32; 2])> {
        keys.iter().filter(|(n, _)| !gone(place_of(n).unwrap_or(""))).copied().collect()
    }

    #[test]
    fn every_name_the_keyboards_use_has_its_place() {
        for (name, code) in [
            ("Esc", "Escape"),
            ("A", "KeyA"),
            ("Z", "KeyZ"),
            ("0", "Digit0"),
            ("F1", "F1"),
            ("F24", "F24"),
            ("KP 0", "Numpad0"),
            ("KP 9", "Numpad9"),
            ("Key: Number Pad 7", "Numpad7"),
            ("KP Enter", "NumpadEnter"),
            ("\\", "Backslash"),
            ("#", "Backslash"),
            ("\\ (ISO)", "IntlBackslash"),
            ("Left Shift", "ShiftLeft"),
            ("Right Alt", "AltRight"),
            ("Volume up", "AudioVolumeUp"),
            ("Previous track", "MediaTrackPrevious"),
            ("Play/Pause", "MediaPlayPause"),
        ] {
            assert_eq!(place_of(name), Some(code), "{name}");
        }
        for name in ["Logo", "Knob", "G1", "F25", "F0", "F01", "KP 10", "", "Light bar 3", "Fn"] {
            assert_eq!(place_of(name), None, "{name}");
        }
    }

    #[test]
    fn every_place_is_there_once() {
        let mut all: Vec<_> = places().collect();
        let n = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!((n, all.len()), (129, 129));
    }

    #[test]
    fn the_size_follows_from_the_keys_there_are() {
        let keys = full(Layout::Ansi);
        let size = |gone: &dyn Fn(&str) -> bool| board_of(&[zone(&without(&keys, gone))], None).unwrap();
        let pad = |c: &str| c.starts_with("Num");
        let some = |c: &str| matches!(c, "Insert" | "ScrollLock" | "Pause" | "End");
        let f = |c: &str| c.starts_with('F');
        let arrows = |c: &str| c.starts_with("Arrow");
        assert_eq!(size(&|_| false).size, Size::Full);
        assert_eq!(size(&|c| some(c)).size, Size::NinetySix);
        assert_eq!(size(&|c| pad(c)).size, Size::Tenkeyless);
        assert_eq!(size(&|c| pad(c) || some(c)).size, Size::SeventyFive);
        assert_eq!(size(&|c| pad(c) || some(c) || f(c)).size, Size::SixtyFive);
        assert_eq!(size(&|c| pad(c) || some(c) || f(c) || arrows(c)).size, Size::Sixty);
        assert_eq!(size(&|_| false).iso, Some(false));
        assert_eq!(board_of(&[zone(&full(Layout::Iso))], None).unwrap().iso, Some(true));
    }

    #[test]
    fn a_strip_or_a_board_of_zones_is_no_keyboard_to_draw() {
        assert_eq!(board_of(&[], None), None);
        assert_eq!(board_of(&[ZoneInfo::new("Zone 1", 8, ZoneLayout::Linear)], None), None);
        assert_eq!(board_of(&[zone(&full(Layout::Ansi)[..12])], None), None);
    }

    #[test]
    fn keys_other_keyboards_lack_come_in_their_order() {
        let mut keys = full(Layout::Ansi);
        keys.extend([
            ("G2", [0.01, 0.5]),
            ("G1", [0.01, 0.35]),
            ("Next", [0.9, 0.0]),
            ("Play", [0.85, 0.0]),
            ("Profile", [0.05, 0.0]),
            ("Logo left", [0.45, 0.0]),
            ("Light bar 3", [0.2, 0.0]),
            ("F13", [0.8, 0.0]),
        ]);
        // The Fn key in place of the right Windows key.
        let keys = without(&keys, |c| c == "MetaRight");
        let board = board_of(&[ZoneInfo::new("Logo", 1, ZoneLayout::Single), zone(&keys)], None).unwrap();
        assert!(board.has_fn);
        let extras: Vec<_> = board.extras.iter().map(|e| (e.name.as_str(), e.side, e.code)).collect();
        assert_eq!(
            extras,
            [
                ("G1", Side::Left, None),
                ("G2", Side::Left, None),
                ("Profile", Side::TopLeft, None),
                ("F13", Side::TopRight, Some("F13")),
                ("Play", Side::TopRight, Some("MediaPlayPause")),
                ("Next", Side::TopRight, Some("MediaTrackNext")),
            ]
        );
    }

    /// A keyboard that tells of these keys.
    #[derive(Debug)]
    struct Tells(Vec<HeardKey>, bool);

    impl HearsKeys for Tells {
        fn keys(&self) -> &[HeardKey] {
            &self.0
        }
        fn leaves_media(&self) -> bool {
            self.1
        }
        fn open(&self) -> crate::DeviceResult<Box<dyn crate::heard::Hearing + '_>> {
            unreachable!("only asked for its keys")
        }
    }

    fn tells(keys: &str, leaves_media: bool) -> Tells {
        Tells(keys.split(' ').map(|k| HeardKey::read(k).unwrap()).collect(), leaves_media)
    }

    #[test]
    fn the_keys_a_keyboard_tells_of_say_which_of_its_lights_are_keys() {
        // The lights a maker gives all its keyboards.
        let mut keys = full(Layout::Ansi);
        keys.extend([("G1", [0.01, 0.35]), ("G2", [0.01, 0.5]), ("Brightness", [0.7, 0.0]), ("Volume up", [0.9, 0.0]), ("Mute", [0.95, 0.0]), ("F13", [0.8, 0.0])]);
        let zones = [zone(&keys)];
        let extras = |heard: &Tells| {
            let board = board_of(&zones, Some(heard)).unwrap();
            assert_eq!((board.size, board.iso), (Size::Full, Some(false)));
            board.extras.iter().map(|e| serde_json::to_value(e).unwrap()).collect::<Vec<_>>()
        };
        use serde_json::json;
        // One with G keys, media keys and a dial.
        assert_eq!(
            extras(&tells("G1 G2 Profile DialPress KeyboardMute DialLeft DialRight", false)),
            [
                json!({ "name": "G1", "side": "left", "key": "G1" }),
                json!({ "name": "G2", "side": "left", "key": "G2" }),
                json!({ "name": "Profile", "side": "top_right", "key": "Profile" }),
                json!({ "name": "Dial", "side": "top_right", "key": "DialPress", "turns": ["DialLeft", "DialRight"] }),
                json!({ "name": "Mute", "side": "top_right", "key": "KeyboardMute", "code": "AudioVolumeMute" }),
                json!({ "name": "F13", "side": "top_right", "code": "F13" }),
            ]
        );
        // One whose media keys go to the system alone, and without G keys.
        assert_eq!(
            extras(&tells("Brightness WinLock", true)),
            [
                json!({ "name": "Brightness", "side": "top_right", "key": "Brightness" }),
                json!({ "name": "WinLock", "side": "top_right", "key": "WinLock" }),
                json!({ "name": "F13", "side": "top_right", "code": "F13" }),
                json!({ "name": "Volume up", "side": "top_right", "code": "AudioVolumeUp" }),
                json!({ "name": "Mute", "side": "top_right", "code": "AudioVolumeMute" }),
            ]
        );
    }

    #[test]
    fn one_lit_in_a_few_parts_is_drawn_when_it_tells_of_its_keys() {
        let zones = [ZoneInfo::new("Left", 1, ZoneLayout::Single), ZoneInfo::new("Right", 1, ZoneLayout::Single)];
        let board = board_of(&zones, Some(&tells("G1 MacroRecord", false))).unwrap();
        assert_eq!((board.size, board.iso), (Size::Full, None));
        let extras: Vec<_> = board.extras.iter().map(|e| (e.name.as_str(), e.side)).collect();
        assert_eq!(extras, [("G1", Side::Left), ("MacroRecord", Side::TopRight)]);
        assert!(!serde_json::to_string(&board).unwrap().contains("iso"), "the lights don't tell");
    }
}
