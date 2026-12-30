//! A deck's keys, its dials and the Neo's touch points as buttons for Candela's hotkeys
//! (sections 4.1, 4.6 and 4.7 of the description), and the three pedals of the Stream Deck
//! Pedal, which has no screen (section 4.9). Only read, through a handle of its own: the
//! driver that shows the pictures goes on without it, and nothing is ever sent here.
//!
//! The keys are numbered as one reads them, row by row from the top left; the Neo's touch
//! points come after its keys. The touch strip of the + isn't one of them.

use super::models::{Extra, Generation, model};
use candela_core::DeviceResult;
use candela_core::heard::{DeviceTag, Dial, HeardKey, Hearing, HearsKeys};
use candela_drivers::controllers::{self, Reports, Said};
use hidapi::HidApi;
use std::ffi::CString;
use std::sync::Arc;

pub const ELGATO: u16 = 0x0FD9;
const PEDAL: u16 = 0x0086;
/// Where the keys' states begin in a report of the first generation.
const KEYS_AT_ONE: usize = 1;
/// The kinds of report of the second generation.
const KEYS: u8 = 0x00;
const DIALS: u8 = 0x03;
/// What a report of the dials is about.
const PUSHED: u8 = 0x00;
const TURNED: u8 = 0x01;

/// How a deck reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum How {
    /// The kind of report, then one byte per key from byte 4 on.
    Second,
    /// One byte per key from byte 1 on.
    First,
    /// The same, with each row of so many keys numbered from the right.
    Mirrored(usize),
}

/// What a deck has to press.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Pressed {
    how: How,
    /// Its keys side by side.
    columns: usize,
    buttons: usize,
    dials: usize,
    keys: Vec<HeardKey>,
}

impl Pressed {
    fn of(pid: u16) -> Option<Pressed> {
        if pid == PEDAL {
            return Some(Pressed::new(How::Second, 3, 3, 0));
        }
        let m = model(pid)?;
        let how = match m.generation {
            Generation::Two => How::Second,
            Generation::One => How::First,
            Generation::Original => How::Mirrored(m.columns.len()),
        };
        let points = if matches!(m.extra, Extra::InfoBar { .. }) { 2 } else { 0 };
        // The + has a dial below each column; the + XL six for its nine.
        let dials = if matches!(m.extra, Extra::Strip { .. }) { m.columns.len().min(6) } else { 0 };
        Some(Pressed::new(how, m.columns.len(), m.keys() + points, dials))
    }

    fn new(how: How, columns: usize, buttons: usize, dials: usize) -> Pressed {
        let dial = |n| [Dial::Left, Dial::Press, Dial::Right].map(|what| HeardKey::dial(n, what));
        let keys = (1..=buttons as u32).map(HeardKey::button).chain((1..=dials as u32).flat_map(dial)).flatten().collect();
        Pressed { how, columns, buttons, dials, keys }
    }

    /// The states of the keys, from the first on, as they are in the report.
    fn buttons(&self, states: &[u8], said: &mut dyn FnMut(Said)) {
        for (i, state) in states.iter().take(self.buttons).enumerate() {
            let i = match self.how {
                How::Mirrored(row) => i / row * row + (row - 1 - i % row),
                How::First | How::Second => i,
            };
            if let Some(key) = HeardKey::button(i as u32 + 1) {
                said(Said::Down(key, *state != 0));
            }
        }
    }

    fn dials(&self, about: u8, each: &[u8], said: &mut dyn FnMut(Said)) {
        for (n, value) in (1..).zip(each.iter().take(self.dials)) {
            let notches = i8::from_ne_bytes([*value]);
            let what = match about {
                PUSHED => Dial::Press,
                TURNED if notches > 0 => Dial::Right,
                TURNED if notches < 0 => Dial::Left,
                _ => continue,
            };
            let Some(key) = HeardKey::dial(n, what) else { return };
            said(if about == PUSHED { Said::Down(key, *value != 0) } else { Said::Turned(key, notches.unsigned_abs()) });
        }
    }
}

impl Reports for Pressed {
    fn read(&self, report: &[u8], said: &mut dyn FnMut(Said)) {
        if report.first() != Some(&0x01) {
            return;
        }
        match self.how {
            How::Second => match report.get(1..).unwrap_or_default() {
                [KEYS, _, _, states @ ..] => self.buttons(states, said),
                [DIALS, _, _, about, each @ ..] => self.dials(*about, each, said),
                _ => {}
            },
            How::First | How::Mirrored(_) => self.buttons(&report[KEYS_AT_ONE..], said),
        }
    }

    /// "Sent whenever any key changes" (4.1).
    fn tells_how_it_stands(&self) -> bool {
        false
    }
}

/// A deck that is plugged in.
#[derive(Debug)]
pub struct DeckKeys {
    pub tag: DeviceTag,
    pid: u16,
    pub name: String,
    path: CString,
    pressed: Pressed,
}

impl DeckKeys {
    /// Whether it has no screen, so that nothing else of Candela's is about it: the Pedal.
    pub fn is_pedal(&self) -> bool {
        self.pid == PEDAL
    }

    /// How many of its keys stand side by side.
    pub fn columns(&self) -> usize {
        self.pressed.columns
    }

    /// Its HID path.
    pub fn path(&self) -> std::borrow::Cow<'_, str> {
        self.path.to_string_lossy()
    }

    fn new(pid: u16, serial: Option<&str>, path: CString) -> Option<DeckKeys> {
        let pressed = Pressed::of(pid)?;
        let name = super::SUPPORTED.iter().find(|e| e.pid == pid).map_or("Stream Deck Pedal", |e| e.name);
        let tag = DeviceTag::new(ELGATO, pid, serial, 0);
        Some(DeckKeys { tag, pid, name: name.into(), path, pressed })
    }
}

/// The decks in the system's list, `had` among them as they were.
pub fn list(api: &HidApi, had: &[Arc<DeckKeys>]) -> Vec<Arc<DeckKeys>> {
    let mut out: Vec<Arc<DeckKeys>> = Vec::new();
    for info in api.device_list().filter(|i| i.vendor_id() == ELGATO) {
        // Its only HID interface may be listed once for each of its collections.
        if out.iter().any(|d| d.path.as_c_str() == info.path()) {
            continue;
        }
        let Some(deck) = DeckKeys::new(info.product_id(), info.serial_number(), info.path().to_owned()) else { continue };
        let before = had.iter().find(|d| d.tag == deck.tag && d.path == deck.path);
        out.push(before.cloned().unwrap_or_else(|| Arc::new(deck)));
    }
    out
}

impl HearsKeys for DeckKeys {
    fn keys(&self) -> &[HeardKey] {
        &self.pressed.keys
    }

    fn open(&self) -> DeviceResult<Box<dyn Hearing + '_>> {
        controllers::listen_to(&self.path, &self.pressed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a report of the deck with this product id says, by name.
    fn said(pid: u16, report: &[u8]) -> Vec<String> {
        let mut out = Vec::new();
        Pressed::of(pid).unwrap().read(report, &mut |s| match s {
            Said::Down(key, true) => out.push(key.name().to_string()),
            Said::Down(_, false) => {}
            Said::Turned(key, notches) => out.push(format!("{} x{notches}", key.name())),
        });
        out
    }

    fn report(start: &[u8], states: &[u8]) -> Vec<u8> {
        let mut r = [start, states].concat();
        r.resize(512, 0);
        r
    }

    #[test]
    fn every_deck_has_its_keys() {
        let count = |pid| Pressed::of(pid).unwrap().keys.len();
        // 15, 32 and 6 keys; the Neo's 8 and two points; the + 8 and four dials three ways.
        assert_eq!([0x0080, 0x006C, 0x0063, 0x0060].map(count), [15, 32, 6, 15]);
        assert_eq!((count(0x009A), count(0x0084), count(0x00C6), count(PEDAL)), (10, 8 + 12, 36 + 18, 3));
        for deck in super::super::SUPPORTED {
            assert!(Pressed::of(deck.pid).is_some(), "{}", deck.name);
        }
        assert!(Pressed::of(0x00AA).is_none(), "the Studio isn't built");
    }

    #[test]
    fn keys_are_numbered_as_one_reads_them() {
        let keys = |n: u8| [0x01, 0x00, n, 0x00];
        assert_eq!(said(0x0080, &report(&keys(15), &[1, 0, 0, 0, 0, 1])), ["Button1", "Button6"]);
        // The Neo's touch points are bytes 12 and 13.
        assert_eq!(said(0x009A, &report(&keys(10), &[0, 0, 0, 0, 0, 0, 0, 1, 1, 0])), ["Button8", "Button9"]);
        assert_eq!(said(PEDAL, &report(&keys(3), &[0, 1, 0, 1])), ["Button2"], "a fourth byte is none of its pedals");
        // The 6-key decks have the first key at byte 1.
        assert_eq!(said(0x0063, &report(&[0x01], &[0, 0, 0, 1])), ["Button4"]);
        // The first model counts each row from the right.
        assert_eq!(said(0x0060, &report(&[0x01], &[1, 0, 0, 0, 0, 0, 0, 0, 0, 1])), ["Button5", "Button6"]);
        // Nothing for another report, or one cut short.
        assert!(said(0x0080, &report(&[0x02, 0x00, 0, 0], &[1])).is_empty());
        assert!(said(0x0080, &[0x01]).is_empty() && said(0x0080, &[]).is_empty() && said(0x0063, &[0x01]).is_empty());
    }

    #[test]
    fn dials_turn_and_are_pressed() {
        let dials = |about: u8| [0x01, 0x03, 0x05, 0x00, about];
        assert_eq!(said(0x0084, &report(&dials(0), &[0, 1, 0, 0])), ["Dial2Press"]);
        // Two notches to the right on the first, one to the left on the last.
        assert_eq!(said(0x0084, &report(&dials(1), &[2, 0, 0, 0xFF])), ["Dial1Right x2", "Dial4Left x1"]);
        // A touch on the strip is no button, and neither is a dial of a deck without any.
        assert!(said(0x0084, &report(&[0x01, 0x02, 0x0A, 0x00], &[1, 0, 9, 0])).is_empty());
        assert!(said(0x0080, &report(&dials(0), &[1])).is_empty());
    }

    #[test]
    fn a_deck_is_told_by_its_ids_and_serial_number() {
        let deck = |pid, serial| DeckKeys::new(pid, serial, CString::new("x").unwrap()).unwrap();
        assert_eq!(deck(0x0080, Some("AL1")).name, "Stream Deck MK.2");
        assert!(deck(PEDAL, None).is_pedal() && !deck(0x0080, None).is_pedal());
        assert_ne!(deck(0x0080, Some("AL1")).tag, deck(0x0080, Some("AL2")).tag);
    }
}
