//! The demo's keyboard, which keeps its keys in memory: a Keychron Q6 HE 8K with the map
//! its manual shows (section 4.9 of `docs/protocols/via-keymaps.md`).

use super::boards::Board;
use super::does::{BELOW, Numbers, number_of};
use super::own::order;
use super::rules::may_write;
use super::{Cell, Change, KeepsKeys, Keys, Map, NotWritten, Saved, Spot, Turn};
use crate::device::DeviceResult;
use crate::keys::place_of;
use crate::products::keychron;

const VID: u16 = 0x3434;
/// The layers: Mac, its Fn, Windows, its Fn.
const LAYERS: u8 = 4;

/// The first cell of a run in one row, and what the Mac's and Windows' layers have there.
type Run = (Cell, &'static [u16], &'static [u16]);

const fn cell(row: u8, col: u8) -> Cell {
    Cell { row, col }
}

/// Where the base layers don't have what is printed on the key.
const BASE: [Run; 6] = [
    (cell(0, 1), &[0xBE, 0xBD, 0x7E04, 0x7E05, 0x7828, 0x7827, 0xAC, 0xAE, 0xAB, 0xA8, 0xAA, 0xA9], &[]),
    (cell(0, 13), &[0xA8], &[0xA8]),
    (cell(0, 14), &[0x7E08, 0x7E0A, 0x7821], &[0x46, 0x7E09, 0x7821]),
    (cell(5, 1), &[0x7E00, 0x7E02], &[]),
    (cell(5, 10), &[0x7E03, 0x7E01], &[]),
    (cell(5, 12), &[0x5221], &[0x5223]),
];
/// Where the Fn layers have something of their own.
const HELD: [Run; 6] = [
    (
        cell(0, 1),
        &[0x3A, 0x3B, 0x3C, 0x3D, 0x3E, 0x3F, 0x40, 0x41, 0x42, 0x43, 0x44, 0x45],
        &[0xBE, 0xBD, 0x7E06, 0x7E07, 0x7828, 0x7827, 0xAC, 0xAE, 0xAB, 0xA8, 0xAA, 0xA9],
    ),
    (cell(0, 13), &[0x7820], &[0x7820]),
    (cell(0, 16), &[0x7820], &[0x7820]),
    (cell(2, 0), &[0x7820, 0x7821, 0x7827, 0x7823, 0x7825, 0x7829], &[0x7820, 0x7821, 0x7827, 0x7823, 0x7825, 0x7829]),
    (cell(3, 1), &[0x7822, 0x7828, 0x7824, 0x7826, 0x782A], &[0x7822, 0x7828, 0x7824, 0x7826, 0x782A]),
    (cell(4, 7), &[0x7013], &[0x7013]),
];

/// A Q6 HE 8K's map as delivered. What turning the knob does is a guess from the wireless Q6 HE.
pub fn q6_he_8k_map(board: &Board) -> Map {
    let mut map = Map::empty(LAYERS, board.rows, board.cols, 1);
    let mut put = |layer: u8, cell: Cell, n: u16| map.set(Spot::Key { layer, cell }, n);
    for key in keychron::keys(keychron::Layout::Ansi) {
        let cell = cell(key.row, key.col);
        let printed = place_of(key.name).and_then(number_of).unwrap_or(0);
        for (base, held) in [(0, 1), (2, 3)] {
            put(base, cell, printed);
            put(held, cell, BELOW);
        }
    }
    for (runs, mac, windows) in [(BASE, 0, 2), (HELD, 1, 3)] {
        for (first, on_mac, on_windows) in runs {
            for (layer, numbers) in [(mac, on_mac), (windows, on_windows)] {
                numbers.iter().zip(first.col..).for_each(|(n, col)| put(layer, Cell { col, ..first }, *n));
            }
        }
    }
    for layer in 0..LAYERS {
        let [left, right] = if layer % 2 == 0 { [0xAA, 0xA9] } else { [0x7828, 0x7827] };
        map.set(Spot::Knob { layer, knob: 0, turn: Turn::Left }, left);
        map.set(Spot::Knob { layer, knob: 0, turn: Turn::Right }, right);
    }
    map
}

/// The demo's keyboard.
pub struct DemoKeys {
    ids: (u16, u16),
    board: Board,
    keys: Keys,
}

impl DemoKeys {
    /// An American Q6 HE 8K as delivered, its switch at Windows.
    pub fn q6_he_8k() -> Self {
        let ids = (VID, keychron::ANSI_PID);
        let board = Board::of(ids.0, ids.1).expect("the table has the Q6 HE 8K");
        let keys = Keys { protocol: 12, map: q6_he_8k_map(&board), macros: 16, base: Some(2) };
        Self { ids, board, keys }
    }
}

impl KeepsKeys for DemoKeys {
    fn ids(&self) -> (u16, u16) {
        self.ids
    }

    fn board(&self) -> &Board {
        &self.board
    }

    fn read_keys(&mut self) -> DeviceResult<Keys> {
        Ok(self.keys.clone())
    }

    fn write_key(&mut self, change: &Change, saved: &Saved) -> Result<(), NotWritten> {
        let own = order(&self.board, Numbers::Twelve, &saved.map);
        may_write(change, self.ids, &self.board, &self.keys, &own, saved).map_err(NotWritten::Refused)?;
        match self.keys.map.get(change.at) {
            Some(now) if now == change.was || now == change.to => {
                self.keys.map.set(change.at, change.to);
                Ok(())
            }
            now => Err(NotWritten::Changed(now.unwrap_or(0))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap::does::{Does, does};

    #[test]
    fn every_key_does_something_as_delivered() {
        let mut kb = DemoKeys::q6_he_8k();
        let map = kb.read_keys().unwrap().map;
        let own = order(kb.board(), Numbers::Twelve, &map);
        for spot in map.spots(kb.board()) {
            let n = map.get(spot).unwrap();
            assert!(!matches!(does(n, Numbers::Twelve, &own), Does::Unknown | Does::Nothing), "{spot}: {n:04X}");
        }
        assert_eq!(map.spots(kb.board()).len(), 4 * (109 + 2));
        // The first block of section 13.2: Esc, the screen, Mission Control, … , mute on the knob.
        let row: Vec<u16> = (0..14).map(|col| map.key(0, cell(0, col)).unwrap()).collect();
        assert_eq!(row, [0x29, 0xBE, 0xBD, 0x7E04, 0x7E05, 0x7828, 0x7827, 0xAC, 0xAE, 0xAB, 0xA8, 0xAA, 0xA9, 0xA8]);
        // And the 20th: F2 to F12, the knob, Print Screen, Cortana.
        let row: Vec<u16> = (2..16).map(|col| map.key(2, cell(0, col)).unwrap()).collect();
        assert_eq!(row, [0x3B, 0x3C, 0x3D, 0x3E, 0x3F, 0x40, 0x41, 0x42, 0x43, 0x44, 0x45, 0xA8, 0x46, 0x7E09]);
        assert_eq!((map.key(3, cell(5, 18)), map.key(3, cell(5, 19))), (Some(BELOW), Some(0)));
    }

    #[test]
    fn a_change_needs_what_it_was_made_for() {
        let mut kb = DemoKeys::q6_he_8k();
        let saved = Saved { vid: VID, pid: keychron::ANSI_PID, protocol: 12, at: 0, map: kb.keys.map.clone() };
        let at = Spot::Key { layer: 2, cell: cell(2, 6) };
        let change = Change { at, was: 0x1C, to: 0x1D };
        assert!(matches!(kb.write_key(&Change { was: 0x05, ..change }, &saved), Err(NotWritten::Changed(0x1C))));
        kb.write_key(&change, &saved).unwrap();
        kb.write_key(&change, &saved).unwrap();
        assert_eq!(kb.keys.map.get(at), Some(0x1D));
        assert!(matches!(kb.write_key(&Change { was: 0x1D, to: 0x7C00, ..change }, &saved), Err(NotWritten::Refused(_))));
    }
}
