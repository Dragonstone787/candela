//! Keys that only the device itself tells of. A keyboard's macro keys, its dial, the
//! buttons for its own light and lock: while Candela has the keyboard's lighting they do
//! nothing of their own and the system never hears of them; the keyboard reports them to
//! the program that listens ([`HearsKeys`]), and Candela can give them something to do.
//! And the numbered buttons of a joystick, a gamepad, a button box or a Stream Deck, which
//! are never keys to the system at all.
//!
//! Listening is all there is to it: no key is changed, held back or sent on, and what is
//! typed on the other keys is neither passed on nor kept.
//!
//! "G1" is the same key on every keyboard. "Button 5" is nothing without its device, so a
//! numbered button goes with the [`DeviceTag`] of the one it is on.

use crate::DeviceResult;
use std::fmt;
use std::sync::LazyLock;
use std::sync::atomic::AtomicBool;

/// The names of these keys, as hotkeys are written with them. The ones that begin with
/// `Keyboard` stand for media keys as the keyboard reports them; a media key the system
/// hears of is a key like any other.
const NAMES: [&str; 39] = [
    "G1", "G2", "G3", "G4", "G5", "G6", "G7", "G8", "G9", "G10", "G11", "G12", "G13", "G14", "G15", "G16", "G17", "G18",
    "M1", "M2", "M3",
    "MacroRecord", "Profile", "Brightness", "WinLock", "GameMode", "StreamDeck", "Copilot", "Logo",
    "DialLeft", "DialPress", "DialRight",
    "KeyboardMute", "KeyboardVolumeDown", "KeyboardVolumeUp",
    "KeyboardPrevious", "KeyboardPlay", "KeyboardNext", "KeyboardStop",
];

/// Most buttons of one device that have a number: what the HID game controllers' own
/// panel in Windows can show.
pub const BUTTONS: u8 = 128;
/// Most hats (eight-way switches) of one device.
pub const HATS: u8 = 4;
/// Most dials of one device (a Stream Deck + XL has six).
pub const DIALS: u8 = 6;

/// The ways a hat can be pushed, in the order of their numbers: clockwise from the front.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Up,
    Right,
    Down,
    Left,
}

/// What can be done with a dial, in the order of their numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dial {
    Left,
    Press,
    Right,
}

const WAYS: [&str; 4] = ["Up", "Right", "Down", "Left"];
const TURNS: [&str; 3] = ["Left", "Press", "Right"];
/// The number of `Button1`: the numbered ones come after [`NAMES`].
const FIRST_BUTTON: u8 = NAMES.len() as u8;
const FIRST_HAT: u8 = FIRST_BUTTON + BUTTONS;
const FIRST_DIAL: u8 = FIRST_HAT + HATS * WAYS.len() as u8;
const END: u8 = FIRST_DIAL + DIALS * TURNS.len() as u8;

/// The names of the numbered ones, from [`FIRST_BUTTON`] on: `Button1`, `Hat1Up`, `Dial1Left`.
static NUMBERED: LazyLock<Vec<String>> = LazyLock::new(|| {
    let buttons = (1..=BUTTONS).map(|n| format!("Button{n}"));
    let hats = (1..=HATS).flat_map(|n| WAYS.iter().map(move |way| format!("Hat{n}{way}")));
    let dials = (1..=DIALS).flat_map(|n| TURNS.iter().map(move |turn| format!("Dial{n}{turn}")));
    buttons.chain(hats).chain(dials).collect()
});

/// One of these keys, or a turn of the dial by one notch.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HeardKey(u8);

impl HeardKey {
    /// The key called `name`, for tables: it doesn't compile with a name there isn't.
    pub const fn named(name: &str) -> HeardKey {
        let mut i = 0;
        while i < NAMES.len() {
            if same(NAMES[i].as_bytes(), name.as_bytes()) {
                return HeardKey(i as u8);
            }
            i += 1;
        }
        panic!("no such key");
    }

    /// The key a user wrote, in any case.
    pub fn read(name: &str) -> Option<HeardKey> {
        let all = NAMES.iter().copied().chain(NUMBERED.iter().map(String::as_str));
        all.zip(0..END).find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, i)| HeardKey(i))
    }

    /// Button `n` of a device, from 1 on, as far as they are numbered.
    pub fn button(n: u32) -> Option<HeardKey> {
        let n = u8::try_from(n).ok().filter(|n| (1..=BUTTONS).contains(n))?;
        Some(HeardKey(FIRST_BUTTON + n - 1))
    }

    /// Hat `n` of a device, from 1 on, pushed one way.
    pub fn hat(n: u32, way: Way) -> Option<HeardKey> {
        let n = u8::try_from(n).ok().filter(|n| (1..=HATS).contains(n))?;
        Some(HeardKey(FIRST_HAT + (n - 1) * WAYS.len() as u8 + way as u8))
    }

    /// Dial `n` of a device, from 1 on, turned by one notch or pressed.
    pub fn dial(n: u32, what: Dial) -> Option<HeardKey> {
        let n = u8::try_from(n).ok().filter(|n| (1..=DIALS).contains(n))?;
        Some(HeardKey(FIRST_DIAL + (n - 1) * TURNS.len() as u8 + what as u8))
    }

    /// Whether it is a numbered button, hat or dial, which is nothing without its device
    /// ([`DeviceTag`]).
    pub fn is_numbered(self) -> bool {
        self.0 >= FIRST_BUTTON
    }

    pub fn name(self) -> &'static str {
        match self.0.checked_sub(FIRST_BUTTON) {
            Some(i) => &NUMBERED[usize::from(i)],
            None => NAMES[usize::from(self.0)],
        }
    }

    /// Its number among them, and the other way round.
    pub fn number(self) -> u32 {
        u32::from(self.0)
    }

    pub fn of_number(number: u32) -> Option<HeardKey> {
        u8::try_from(number).ok().filter(|n| *n < END).map(HeardKey)
    }

    /// Whether it is one of the numbered macro keys.
    pub fn is_macro(self) -> bool {
        self.name().strip_prefix('G').is_some_and(|n| n.parse::<u8>().is_ok())
    }

    /// Whether it is a turn of a dial, which has no way of being held.
    pub fn is_turn(self) -> bool {
        let name = self.name();
        name.starts_with("Dial") && !name.ends_with("Press")
    }

    /// Whether the system may hear of the key as well: a media key.
    pub fn is_media(self) -> bool {
        self.name().starts_with("Keyboard")
    }

    /// The key that a light of this name (see [`crate::keys`]) sits under.
    pub fn of_light(name: &str) -> Option<HeardKey> {
        let plain: String = name.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        let name = match plain.to_ascii_lowercase().as_str() {
            "mr" => "MacroRecord",
            "mode" => "GameMode",
            "knob" | "dial" => "DialPress",
            "mute" => "KeyboardMute",
            "volumeup" => "KeyboardVolumeUp",
            "volumedown" => "KeyboardVolumeDown",
            "previous" | "previoustrack" => "KeyboardPrevious",
            "play" | "playpause" => "KeyboardPlay",
            "next" | "nexttrack" => "KeyboardNext",
            "stop" => "KeyboardStop",
            // "KeyboardMute" is no light's name.
            other if other.starts_with("keyboard") => return None,
            // A light may be called "Button 5"; which button that is, only its device knows.
            _ => return HeardKey::read(&plain).filter(|key| !key.is_numbered()),
        };
        HeardKey::read(name)
    }
}

/// Which device a numbered button is on: its USB vendor and product, and for telling two
/// of a kind apart a number made from its serial number. That one is only a check sum:
/// the settings, and whoever gets to see them, don't learn the serial number.
///
/// Written `3344-0194` or `3344-0194-1a2b3c4d`, behind the key: `Button5@3344-0194`.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DeviceTag {
    pub vid: u16,
    pub pid: u16,
    /// 0 for a device without a serial number.
    pub unit: u32,
}

impl DeviceTag {
    /// `part`: which of the device's game controllers it is, from 0 on; some sticks are two
    /// or three to the system.
    pub fn new(vid: u16, pid: u16, serial: Option<&str>, part: usize) -> DeviceTag {
        let serial = serial.unwrap_or("").trim();
        let named = match part {
            0 => serial.to_string(),
            _ => format!("{serial}#{part}"),
        };
        // FNV-1a.
        let sum = |text: &str| text.bytes().fold(0x811C_9DC5_u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193));
        DeviceTag { vid, pid, unit: if named.is_empty() { 0 } else { sum(&named).max(1) } }
    }

    /// The device a user or a page wrote.
    pub fn read(text: &str) -> Option<DeviceTag> {
        let hex = |s: &str, len: usize| (s.len() == len && s.bytes().all(|b| b.is_ascii_hexdigit())).then(|| u32::from_str_radix(s, 16).ok())?;
        let mut parts = text.split('-');
        let vid = u16::try_from(hex(parts.next()?, 4)?).ok()?;
        let pid = u16::try_from(hex(parts.next()?, 4)?).ok()?;
        let unit = match parts.next() {
            Some(unit) => hex(unit, 8)?,
            None => 0,
        };
        parts.next().is_none().then_some(DeviceTag { vid, pid, unit })
    }
}

impl fmt::Display for DeviceTag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04x}-{:04x}", self.vid, self.pid)?;
        if self.unit != 0 {
            write!(f, "-{:08x}", self.unit)?;
        }
        Ok(())
    }
}

impl fmt::Debug for DeviceTag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

const fn same(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

impl serde::Serialize for HeardKey {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.name())
    }
}

impl fmt::Debug for HeardKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// A device that tells of such keys: a keyboard while Candela has its lighting, a stick, a
/// Stream Deck. It is no part of the [`crate::Device`], which is busy with the lighting,
/// but read on a thread of its own; nothing is ever sent to the device here.
pub trait HearsKeys: fmt::Debug + Send + Sync {
    /// The keys it can tell of, in the order they are on it.
    fn keys(&self) -> &[HeardKey];

    /// Whether it may have media keys it doesn't tell of, as they go to the system alone.
    fn leaves_media(&self) -> bool {
        false
    }

    /// Opens it to be read; what comes back closes it again when it is dropped.
    fn open(&self) -> DeviceResult<Box<dyn Hearing + '_>>;
}

/// Such a keyboard while it is open.
pub trait Hearing {
    /// Tells `heard` of every press (`true`) and release until `stop` is set, which it
    /// notices within half a second, or the keyboard can't be read any more. Keys that are
    /// down at the end are told as released. Blocking.
    fn listen(&mut self, stop: &AtomicBool, heard: &mut dyn FnMut(HeardKey, bool)) -> DeviceResult<()>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_has_one_name_and_number() {
        for (i, name) in NAMES.iter().enumerate() {
            let key = HeardKey::named(name);
            assert_eq!((key.name(), key.number()), (*name, i as u32));
            assert_eq!(HeardKey::of_number(key.number()), Some(key));
            assert_eq!(HeardKey::read(&name.to_uppercase()), Some(key));
            assert_eq!(NAMES.iter().filter(|n| n.eq_ignore_ascii_case(name)).count(), 1, "{name}");
        }
        assert_eq!(HeardKey::read("G19"), None);
        assert!(HeardKey::named("DialLeft").is_turn() && !HeardKey::named("DialPress").is_turn());
        assert!(HeardKey::named("KeyboardPlay").is_media() && !HeardKey::named("Logo").is_media());
        assert!(HeardKey::named("G18").is_macro() && !HeardKey::named("GameMode").is_macro());
    }

    #[test]
    fn numbered_ones_have_names_and_numbers_too() {
        let all: Vec<HeardKey> = (0..u32::from(END)).map(|n| HeardKey::of_number(n).unwrap()).collect();
        assert_eq!(all.len(), 39 + 128 + 16 + 18);
        assert_eq!(HeardKey::of_number(u32::from(END)), None);
        for (i, key) in all.iter().enumerate() {
            assert_eq!((key.number(), HeardKey::read(&key.name().to_lowercase())), (i as u32, Some(*key)));
            assert_eq!(key.is_numbered(), i >= NAMES.len(), "{key:?}");
        }
        let name = |key: Option<HeardKey>| key.map(HeardKey::name);
        assert_eq!((name(HeardKey::button(1)), name(HeardKey::button(128))), (Some("Button1"), Some("Button128")));
        assert_eq!((HeardKey::button(0), HeardKey::button(129)), (None, None));
        assert_eq!((name(HeardKey::hat(1, Way::Up)), name(HeardKey::hat(4, Way::Left))), (Some("Hat1Up"), Some("Hat4Left")));
        assert_eq!((HeardKey::hat(0, Way::Up), HeardKey::hat(5, Way::Up)), (None, None));
        assert_eq!((name(HeardKey::dial(1, Dial::Left)), name(HeardKey::dial(6, Dial::Right))), (Some("Dial1Left"), Some("Dial6Right")));
        assert_eq!(HeardKey::dial(7, Dial::Press), None);
        // A turn has no way of being held, a press of the same dial has.
        let turns = |name: &str| HeardKey::read(name).unwrap().is_turn();
        assert!(turns("Dial2Left") && turns("Dial2Right") && !turns("Dial2Press") && !turns("Button2") && !turns("Hat1Left"));
        assert!(!HeardKey::named("DialLeft").is_numbered(), "a keyboard's own dial needs no device");
    }

    #[test]
    fn a_device_is_told_by_its_ids_and_a_number_that_doesnt_give_its_serial_away() {
        let plain = DeviceTag::new(0x3344, 0x0194, None, 0);
        assert_eq!(plain.to_string(), "3344-0194");
        assert_eq!(DeviceTag::new(0x3344, 0x0194, Some("  "), 0), plain);
        let left = DeviceTag::new(0x3344, 0x0194, Some("FF004D3E"), 0);
        let right = DeviceTag::new(0x3344, 0x0194, Some("FF004D3F"), 0);
        assert!(left != right && left != plain && !left.to_string().contains("FF004D3E"));
        // The second controller of one stick is another one.
        assert!(DeviceTag::new(0x3344, 0x0194, None, 1) != plain && DeviceTag::new(0x3344, 0x0194, Some("FF004D3E"), 1) != left);
        for tag in [plain, left, right] {
            assert_eq!(DeviceTag::read(&tag.to_string()), Some(tag));
            assert_eq!(DeviceTag::read(&tag.to_string().to_uppercase()), Some(tag));
        }
        for bad in ["", "3344", "3344-", "3344-019", "3344-0194-", "3344-0194-12", "3344-0194-1a2b3c4d-0", "+344-0194", "gggg-0194"] {
            assert_eq!(DeviceTag::read(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_light_belongs_to_the_key_above_it() {
        for (light, key) in [
            ("G1", "G1"),
            ("G18", "G18"),
            ("MR", "MacroRecord"),
            ("M3", "M3"),
            ("Win lock", "WinLock"),
            ("Profile", "Profile"),
            ("Volume up", "KeyboardVolumeUp"),
            ("Play/Pause", "KeyboardPlay"),
            ("Mute", "KeyboardMute"),
        ] {
            assert_eq!(HeardKey::of_light(light), Some(HeardKey::named(key)), "{light}");
        }
        for light in ["A", "Esc", "G", "M", "Light bar 3", "Keyboard mute", "Dial 1", "Button 5", "Hat 1 up", "", "F13"] {
            assert_eq!(HeardKey::of_light(light), None, "{light}");
        }
    }
}
