//! The extra keys of Corsair's keyboards: G keys, the dial, macro recording, profile,
//! brightness, Win-lock and others, after `docs/protocols/corsair-keyboard-keys.md`
//! (section numbers below are that file's). While Candela has the lighting they do
//! nothing by themselves; the keyboard reports them on a collection of its own.
//!
//! This module only reads that collection, on a handle of its own that has no way to
//! write ([`ReadOnly`]), so nothing here can change what a key does (section 11).
//!
//! - The newer boards report every key there, what is typed too (4.5), and on Linux
//!   the older boards' collection shares its node with the standard reports (3.1).
//!   Only the bits of the keys in the tables below are looked at; nothing else is
//!   passed on, and no report is logged or kept.
//! - The older boards send these reports only after `07 04 02`. Candela sends that to
//!   the +S boards alone (7.3), so the other older boards have no keys here.
//! - A media key of a newer board may reach the system as well (question 4), so it is
//!   told as the keyboard's own ([`HeardKey::is_media`]). The older boards' media keys
//!   go to the system alone.
//! - The Fn layer and its functions (2.7) aren't told.

use crate::hid_util::{self, HidIo};
use candela_core::heard::{HeardKey, Hearing, HearsKeys};
use candela_core::{DeviceError, DeviceResult};
use hidapi::HidApi;
use std::ffi::{CStr, CString};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// The collections with the key events (2.1): older and newer boards.
pub(super) const EVENTS_OLDER: (u16, u16) = (0xFFC0, 0x0002);
pub(super) const EVENTS_NEWER: (u16, u16) = (0xFF42, 0x0002);

/// How long one read waits, and so how long the end may take.
const WAIT_MS: i32 = 250;
/// Bytes with a bit for each key that every report has (4.1, 4.5).
const KEY_BYTES: usize = 19;
/// More notches than anyone turns between two reports.
const MAX_NOTCHES: u32 = 24;

/// Kinds of a newer board's event (4.5).
const CHANGED: u8 = 0x01;
const KEYS: u8 = 0x02;
const TURNED: u8 = 0x05;
/// The dial's property (4.7) and a receiver's connected slots (4.8), after the kind.
const DIAL: [u8; 2] = [0x60, 0x00];
const SLOTS: [u8; 2] = [0x36, 0x00];

const LEFT: HeardKey = HeardKey::named("DialLeft");
const RIGHT: HeardKey = HeardKey::named("DialRight");

/// A key's number in the reports, and the key.
type Key = (u8, HeardKey);

const fn key(number: u8, name: &str) -> Key {
    (number, HeardKey::named(name))
}

/// The extra keys of a board.
#[derive(Debug, PartialEq)]
pub(super) struct Board {
    keys: &'static [Key],
    /// A dial or wheel whose turns it reports.
    dial: bool,
}

const fn board(keys: &'static [Key]) -> Board {
    Board { keys, dial: false }
}

const fn with_dial(keys: &'static [Key]) -> Board {
    Board { keys, dial: true }
}

// ---- Older +S boards (2.3, 4.3) ----

const K68: Board = board(&[key(71, "Brightness"), key(96, "WinLock")]);
const K70_MK2: Board = board(&[
    key(70, "Profile"),
    key(71, "Brightness"),
    key(96, "WinLock"),
]);
const K55: Board = board(&[
    key(120, "G1"),
    key(121, "G2"),
    key(122, "G3"),
    key(123, "G4"),
    key(124, "G5"),
    key(125, "G6"),
    key(132, "MacroRecord"),
    key(71, "Brightness"),
    key(96, "WinLock"),
]);
const K95_PLATINUM: Board = board(&[
    key(120, "G1"),
    key(121, "G2"),
    key(122, "G3"),
    key(123, "G4"),
    key(124, "G5"),
    key(125, "G6"),
    key(70, "Profile"),
    key(71, "Brightness"),
    key(96, "WinLock"),
]);

// ---- Newer boards (2.4, 2.5, 4.6) ----

const K55_PRO: Board = board(&[
    key(131, "G1"),
    key(132, "G2"),
    key(133, "G3"),
    key(134, "G4"),
    key(135, "G5"),
    key(136, "G6"),
    key(127, "MacroRecord"),
    key(113, "Brightness"),
    key(114, "WinLock"),
    key(126, "KeyboardPrevious"),
    key(124, "KeyboardPlay"),
    key(125, "KeyboardNext"),
    key(123, "KeyboardStop"),
    key(102, "KeyboardMute"),
    key(104, "KeyboardVolumeDown"),
    key(103, "KeyboardVolumeUp"),
]);
const K70_PRO: Board = board(&[
    key(128, "Profile"),
    key(113, "Brightness"),
    key(114, "WinLock"),
    key(126, "KeyboardPrevious"),
    key(124, "KeyboardPlay"),
    key(125, "KeyboardNext"),
    key(123, "KeyboardStop"),
    key(102, "KeyboardMute"),
    key(104, "KeyboardVolumeDown"),
    key(103, "KeyboardVolumeUp"),
]);
/// Its profile key is 128 or 127: the sources disagree, and the board has no macro
/// recording key (question 7).
const K95_XT: Board = board(&[
    key(131, "G1"),
    key(132, "G2"),
    key(133, "G3"),
    key(134, "G4"),
    key(135, "G5"),
    key(136, "G6"),
    key(128, "Profile"),
    key(127, "Profile"),
    key(113, "Brightness"),
    key(114, "WinLock"),
    key(126, "KeyboardPrevious"),
    key(124, "KeyboardPlay"),
    key(125, "KeyboardNext"),
    key(123, "KeyboardStop"),
    key(102, "KeyboardMute"),
    key(104, "KeyboardVolumeDown"),
    key(103, "KeyboardVolumeUp"),
]);
const K100: Board = with_dial(&[
    key(131, "G1"),
    key(132, "G2"),
    key(133, "G3"),
    key(134, "G4"),
    key(135, "G5"),
    key(136, "G6"),
    key(128, "Profile"),
    key(114, "WinLock"),
    key(137, "DialPress"),
    key(126, "KeyboardPrevious"),
    key(124, "KeyboardPlay"),
    key(125, "KeyboardNext"),
    key(123, "KeyboardStop"),
    key(102, "KeyboardMute"),
    key(104, "KeyboardVolumeDown"),
    key(103, "KeyboardVolumeUp"),
]);
const K100_AIR: Board = board(&[
    key(131, "G1"),
    key(132, "G2"),
    key(133, "G3"),
    key(134, "G4"),
    key(128, "Profile"),
    key(113, "Brightness"),
    key(114, "WinLock"),
    key(126, "KeyboardPrevious"),
    key(124, "KeyboardPlay"),
    key(125, "KeyboardNext"),
    key(102, "KeyboardMute"),
    key(104, "KeyboardVolumeDown"),
    key(103, "KeyboardVolumeUp"),
]);
/// The dial's press is known from the K70 CORE only; on its TKL boards 129 is a guess
/// (question 6).
const K70_CORE: Board = with_dial(&[key(129, "DialPress"), key(124, "KeyboardPlay")]);
const K70_PRO_TKL: Board = with_dial(&[
    key(129, "DialPress"),
    key(124, "KeyboardPlay"),
    key(130, "GameMode"),
]);
const K65_PLUS: Board = with_dial(&[key(137, "DialPress")]);
const K65_PRO_MINI: Board = board(&[key(129, "Logo")]);
const VANGUARD: Board = with_dial(&[
    key(131, "G1"),
    key(132, "G2"),
    key(133, "G3"),
    key(134, "G4"),
    key(135, "G5"),
    key(130, "GameMode"),
    key(136, "StreamDeck"),
    key(129, "DialPress"),
]);
const MAKR: Board = with_dial(&[key(139, "DialPress")]);
const GALLEON: Board = board(&[key(129, "Copilot")]);

/// The extra keys of the keyboard with product id `pid`; `None` for one that reports
/// none.
fn board_of(pid: u16) -> Option<&'static Board> {
    Some(match pid {
        0x1B3D => &K55,
        0x1B4F | 0x1B38 => &K68,
        0x1B49 | 0x1B6B | 0x1B55 | 0x1B48 => &K70_MK2,
        0x1B2D => &K95_PLATINUM,
        0x1BA4 | 0x1BA1 | 0x1B6E => &K55_PRO,
        0x1B73 | 0x1BB9 | 0x1BC4 | 0x1BC6 | 0x1BB3 | 0x1BD4 | 0x1BC0 => &K70_PRO,
        0x1B89 => &K95_XT,
        0x1B7C | 0x1BC5 | 0x1B7D => &K100,
        0x1BAB => &K100_AIR,
        0x1BFD | 0x1BFF | 0x2B0A | 0x2B01 => &K70_CORE,
        0x2B14 | 0x2B02 => &K70_PRO_TKL,
        0x2B10 | 0x2B11 | 0x2B23 => &K65_PLUS,
        0x1BD7 => &K65_PRO_MINI,
        0x2B0D | 0x2B0E | 0x2B54 => &VANGUARD,
        0x2B04 | 0x2B1A | 0x2B5B => &MAKR,
        0x2B0C => &GALLEON,
        _ => return None,
    })
}

/// How a board's reports are laid out (4.1, 4.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Layout {
    /// The older boards': report 03.
    Older,
    /// The newer boards' short and long head.
    Short,
    Long,
}

/// The keyboards whose events one collection brings: the device itself, or those behind
/// a receiver.
#[derive(Debug)]
pub(super) struct Listener {
    path: CString,
    layout: Layout,
    /// The address in their reports (00, or the slot; 4.5), and what they have.
    boards: Vec<(u8, &'static Board)>,
    keys: Vec<HeardKey>,
}

/// The extra keys of the `boards` (address and product id) on the collection at `path`;
/// `None` when there is no such collection, or none of them has any (2.1: the lighting
/// goes on without them).
pub(super) fn listener(
    path: Option<&CStr>,
    layout: Layout,
    boards: impl Iterator<Item = (u8, u16)>,
) -> Option<Arc<Listener>> {
    let boards: Vec<_> = boards
        .filter_map(|(address, pid)| Some((address, board_of(pid)?)))
        .collect();
    let mut keys: Vec<HeardKey> = Vec::new();
    for (_, b) in &boards {
        let turns = if b.dial { &[LEFT, RIGHT][..] } else { &[] };
        for key in b.keys.iter().map(|&(_, key)| key).chain(turns.iter().copied()) {
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
    }
    if keys.is_empty() {
        return None;
    }
    Some(Arc::new(Listener {
        path: path?.to_owned(),
        layout,
        boards,
        keys,
    }))
}

/// A handle that can only read (section 11: nothing is ever written to the events'
/// collection).
pub(super) struct ReadOnly<I: HidIo>(pub(super) I);

impl<I: HidIo> ReadOnly<I> {
    fn read(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        self.0.read_timeout(buf, WAIT_MS)
    }
}

/// Which of a board's keys are down, by their place in its table.
#[derive(Clone, Copy, Default)]
struct Down(u32);

impl Down {
    /// Notes that key `i` is down or not; whether that is new.
    fn note(&mut self, i: usize, down: bool) -> bool {
        let bit = 1u32 << i;
        let changed = (self.0 & bit != 0) != down;
        if down {
            self.0 |= bit;
        } else {
            self.0 &= !bit;
        }
        changed
    }
}

type Heard<'a> = &'a mut dyn FnMut(HeardKey, bool);

impl Listener {
    /// Reads until `stop` is set or the keyboard is gone. Keys that are down then are
    /// told as released (7.7, 7.8).
    pub(super) fn read<I: HidIo>(
        &self,
        io: &mut ReadOnly<I>,
        stop: &AtomicBool,
        heard: Heard<'_>,
    ) -> DeviceResult<()> {
        let mut down = vec![Down::default(); self.boards.len()];
        let mut buf = [0u8; 65];
        let ended = loop {
            if stop.load(Ordering::Relaxed) {
                break Ok(());
            }
            match io.read(&mut buf) {
                Ok(n) => self.take(&buf[..n], &mut down, heard),
                Err(DeviceError::Timeout) => {}
                Err(e) => break Err(e),
            }
        };
        for ((_, board), down) in self.boards.iter().zip(&mut down) {
            release(board, down, heard);
        }
        ended
    }

    /// Takes in one report: what of it concerns the tables' keys goes to `heard`.
    /// Anything else, a report that is too short among it, is passed over (section 5).
    fn take(&self, report: &[u8], down: &mut [Down], heard: Heard<'_>) {
        let (address, kind, data) = match (self.layout, report) {
            // On Linux the node brings the standard reports as well (3.1).
            (Layout::Older, [0x03, data @ ..]) => (0x00, KEYS, data),
            (Layout::Short, [address, kind, data @ ..]) => (*address, *kind, data),
            // No source looks at the two bytes between (4.5).
            (Layout::Long, [address, _, _, kind, data @ ..]) => (*address, *kind, data),
            _ => return,
        };
        let from = self.boards.iter().position(|&(a, _)| a == address);
        match (kind, from) {
            (KEYS, Some(at)) if data.len() >= KEY_BYTES => {
                // The whole state every time (4.1, 4.5): what changed is told.
                for (i, &(number, key)) in self.boards[at].1.keys.iter().enumerate() {
                    let now = data[usize::from(number / 8)] & (1 << (number % 8)) != 0;
                    if down[at].note(i, now) {
                        heard(key, now);
                    }
                }
            }
            (TURNED, Some(at)) if self.boards[at].1.dial && data.starts_with(&DIAL) => {
                let steps = data.get(2..6).and_then(|b| b.try_into().ok());
                let steps = steps.map_or(0, i32::from_le_bytes);
                let turn = if steps < 0 { LEFT } else { RIGHT };
                for _ in 0..steps.unsigned_abs().min(MAX_NOTCHES) {
                    heard(turn, true);
                    heard(turn, false);
                }
            }
            // A receiver says which slots are connected (4.8): the keys of a keyboard
            // that is gone are up (7.8).
            (CHANGED, _) if address == 0x00 && data.starts_with(&SLOTS) && data.len() > 2 => {
                for (&(slot, board), down) in self.boards.iter().zip(down) {
                    if (1..=7).contains(&slot) && data[2] & (1 << slot) == 0 {
                        release(board, down, heard);
                    }
                }
            }
            _ => {}
        }
    }
}

/// Tells the board's keys that are down as released.
fn release(board: &Board, down: &mut Down, heard: Heard<'_>) {
    for (i, &(_, key)) in board.keys.iter().enumerate() {
        if down.note(i, false) {
            heard(key, false);
        }
    }
}

impl HearsKeys for Listener {
    fn keys(&self) -> &[HeardKey] {
        &self.keys
    }

    /// The older boards' (2.3).
    fn leaves_media(&self) -> bool {
        self.layout == Layout::Older
    }

    fn open(&self) -> DeviceResult<Box<dyn Hearing + '_>> {
        let api = HidApi::new().map_err(hid_util::hid_err)?;
        let io = hid_util::open_path(&api, &self.path).map_err(DeviceError::Io)?;
        Ok(Box::new(Open {
            listener: self,
            io: ReadOnly(io),
        }))
    }
}

/// The collection while it is open.
struct Open<'a, I: HidIo> {
    listener: &'a Listener,
    io: ReadOnly<I>,
}

impl<I: HidIo> Hearing for Open<'_, I> {
    fn listen(&mut self, stop: &AtomicBool, heard: Heard<'_>) -> DeviceResult<()> {
        self.listener.read(&mut self.io, stop, heard)
    }
}
