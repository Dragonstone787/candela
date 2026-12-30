//! Keyboards that keep what each key does themselves, and let Candela change it: QMK
//! firmware that speaks VIA's protocol, as Keychron's and Lemokey's boards do. The
//! numbers, the rules and the shapes are those of `docs/protocols/via-keymaps.md`; the
//! requests are the driver's (`candela-drivers`, `via_keymap`).
//!
//! - [`Board`]: where the keys are, and which cell of the matrix each is ([`boards`]);
//! - [`Map`]: a number for every key and every way a knob turns, on every layer;
//! - [`Does`]: what a number means ([`does`]);
//! - [`rules`]: which numbers may be given to a key, and what to ask before;
//! - [`offer`]: what there is to choose from;
//! - [`KeepsKeys`]: such a keyboard, read and changed one key at a time.
//!
//! A change is stored in the keyboard for good and works on every computer. It never
//! goes out without a copy of the whole map from before ([`Saved`]).

pub mod boards;
pub mod demo;
pub mod does;
pub mod offer;
pub mod own;
pub mod rules;

pub use boards::{Board, Own, Role};
pub use does::{Does, Numbers, With};

use crate::device::{DeviceError, DeviceResult};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::str::FromStr;

/// A cell of a keyboard's matrix: "3.12" is row 3, column 12, counted from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Cell {
    pub row: u8,
    pub col: u8,
}

impl fmt::Display for Cell {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.row, self.col)
    }
}

impl FromStr for Cell {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let parts = s.split_once('.').and_then(|(row, col)| Some(Self { row: row.parse().ok()?, col: col.parse().ok()? }));
        parts.ok_or_else(|| format!("{s:?} is no cell of a keyboard"))
    }
}

impl Serialize for Cell {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Cell {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        String::deserialize(d)?.parse().map_err(serde::de::Error::custom)
    }
}

/// Which way a knob is turned.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Turn {
    Left,
    Right,
}

/// Something the keyboard keeps a number for: a key, or one way a knob turns, on a layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Spot {
    Key { layer: u8, cell: Cell },
    Knob { layer: u8, knob: u8, turn: Turn },
}

impl Spot {
    pub fn layer(self) -> u8 {
        match self {
            Self::Key { layer, .. } | Self::Knob { layer, .. } => layer,
        }
    }
}

impl fmt::Display for Spot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Key { layer, cell } => write!(f, "key {cell} on layer {layer}"),
            Self::Knob { layer, knob, turn: Turn::Left } => write!(f, "knob {knob} turned left on layer {layer}"),
            Self::Knob { layer, knob, turn: Turn::Right } => write!(f, "knob {knob} turned right on layer {layer}"),
        }
    }
}

/// What every key does: the numbers as the keyboard holds them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Map {
    pub layers: u8,
    pub rows: u8,
    pub cols: u8,
    /// Layer by layer, each row by row; cells without a key are there too.
    pub keys: Vec<u16>,
    /// For each layer and each knob: turned left, turned right.
    pub knobs: Vec<Vec<[u16; 2]>>,
}

impl Map {
    /// A map of dead keys.
    pub fn empty(layers: u8, rows: u8, cols: u8, knobs: usize) -> Self {
        let keys = vec![does::NOTHING; usize::from(layers) * usize::from(rows) * usize::from(cols)];
        Self { layers, rows, cols, keys, knobs: vec![vec![[does::NOTHING; 2]; knobs]; usize::from(layers)] }
    }

    fn index(&self, layer: u8, cell: Cell) -> Option<usize> {
        let inside = layer < self.layers && cell.row < self.rows && cell.col < self.cols;
        let (rows, cols) = (usize::from(self.rows), usize::from(self.cols));
        inside.then(|| (usize::from(layer) * rows + usize::from(cell.row)) * cols + usize::from(cell.col))
    }

    /// The number at `spot`; `None` for a spot the keyboard doesn't have.
    pub fn get(&self, spot: Spot) -> Option<u16> {
        match spot {
            Spot::Key { layer, cell } => self.keys.get(self.index(layer, cell)?).copied(),
            Spot::Knob { layer, knob, turn } => {
                self.knobs.get(usize::from(layer))?.get(usize::from(knob)).map(|k| k[usize::from(turn == Turn::Right)])
            }
        }
    }

    pub fn set(&mut self, spot: Spot, number: u16) {
        let held = match spot {
            Spot::Key { layer, cell } => self.index(layer, cell).and_then(|i| self.keys.get_mut(i)),
            Spot::Knob { layer, knob, turn } => self
                .knobs
                .get_mut(usize::from(layer))
                .and_then(|l| l.get_mut(usize::from(knob)))
                .map(|k| &mut k[usize::from(turn == Turn::Right)]),
        };
        if let Some(held) = held {
            *held = number;
        }
    }

    /// The number of a key.
    pub fn key(&self, layer: u8, cell: Cell) -> Option<u16> {
        self.get(Spot::Key { layer, cell })
    }

    /// Whether `other` is a map of a keyboard of the same size.
    pub fn same_shape(&self, other: &Self) -> bool {
        let shape = |m: &Self| (m.layers, m.rows, m.cols, m.keys.len(), m.knobs.iter().map(Vec::len).collect::<Vec<_>>());
        shape(self) == shape(other)
    }

    /// Everything the keyboard keeps a number for that can be pressed or turned, layer by
    /// layer: the cells `board` has, then its knobs.
    pub fn spots(&self, board: &Board) -> Vec<Spot> {
        let mut all = Vec::new();
        for layer in 0..self.layers {
            all.extend(board.cells().map(|cell| Spot::Key { layer, cell }));
            let knobs = self.knobs.get(usize::from(layer)).map_or(0, Vec::len);
            all.extend((0..knobs).flat_map(|k| [Turn::Left, Turn::Right].map(|turn| Spot::Knob { layer, knob: k as u8, turn })));
        }
        all
    }

    /// What has another number here than in `other`.
    pub fn differences(&self, other: &Self, board: &Board) -> Vec<Spot> {
        self.spots(board).into_iter().filter(|s| self.get(*s) != other.get(*s)).collect()
    }
}

/// What a keyboard answered when it was asked for everything.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keys {
    /// Its protocol version, which says what the numbers mean ([`Numbers::of`]).
    pub protocol: u16,
    pub map: Map,
    /// How many macros it has room for.
    pub macros: u8,
    /// The layer below all others now: the Mac's or Windows', as its switch stands.
    /// `None` where it can't be asked.
    pub base: Option<u8>,
}

/// A copy of a keyboard's map, from before a change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    /// The keyboard's USB numbers: an American board's map doesn't fit the European one.
    pub vid: u16,
    pub pid: u16,
    pub protocol: u16,
    /// When it was taken, in seconds since 1970.
    pub at: u64,
    pub map: Map,
}

impl Saved {
    /// Whether it is a copy of the keyboard that answered `keys`: only then may anything
    /// be written, and only then may it be put back.
    pub fn fits(&self, ids: (u16, u16), keys: &Keys) -> bool {
        (self.vid, self.pid) == ids && self.protocol == keys.protocol && self.map.same_shape(&keys.map)
    }
}

/// One change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Change {
    pub at: Spot,
    /// What the keyboard must hold there now.
    pub was: u16,
    pub to: u16,
}

/// Why a change isn't in the keyboard.
#[derive(Clone, Debug)]
pub enum NotWritten {
    /// It held this number already, not the one the change was made for: another program
    /// changed it, or the keyboard was reset.
    Changed(u16),
    /// It answered, and holds this number afterwards.
    NotTaken(u16),
    /// Candela doesn't send that, and why.
    Refused(String),
    /// It went out, but another program began to use the keyboard before Candela could
    /// read it back: whether the keyboard took it is read once that program is closed.
    Unchecked,
    Device(DeviceError),
}

impl fmt::Display for NotWritten {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Changed(now) => write!(f, "the keyboard has something else there now ({now:04X})"),
            Self::NotTaken(now) => write!(f, "the keyboard didn't take it and still has {now:04X} there"),
            Self::Refused(why) => f.write_str(why),
            Self::Unchecked => f.write_str(
                "it went out, but another program began to use the keyboard before Candela could read it back",
            ),
            Self::Device(e) => e.fmt(f),
        }
    }
}

impl From<DeviceError> for NotWritten {
    fn from(e: DeviceError) -> Self {
        Self::Device(e)
    }
}

/// A keyboard that keeps what its keys do ([`crate::Device::keeps_keys`]). Everything
/// here runs on the device's thread, between two frames of its lighting.
pub trait KeepsKeys {
    /// Its USB numbers.
    fn ids(&self) -> (u16, u16);

    /// Its shape.
    fn board(&self) -> &Board;

    /// Reads the whole map. Changes nothing.
    fn read_keys(&mut self) -> DeviceResult<Keys>;

    /// Has the keyboard keep `change.to` for good, only as the direct result of the user's
    /// click: never from a preview, a profile or a timer. It goes out only when the
    /// keyboard still holds `change.was`, `saved` is a copy of this keyboard and
    /// [`rules::may_write`] allows the number; it counts only once the keyboard, asked
    /// again, has it.
    fn write_key(&mut self, change: &Change, saved: &Saved) -> Result<(), NotWritten>;

    /// Why its keys are neither read nor changed now, in a few words: another program is
    /// talking to the keyboard. The service then refuses before it asks anything. Default:
    /// never.
    fn held_off(&self) -> Option<String> {
        None
    }
}

impl<T: KeepsKeys + ?Sized> KeepsKeys for &mut T {
    fn ids(&self) -> (u16, u16) {
        (**self).ids()
    }

    fn board(&self) -> &Board {
        (**self).board()
    }

    fn read_keys(&mut self) -> DeviceResult<Keys> {
        (**self).read_keys()
    }

    fn write_key(&mut self, change: &Change, saved: &Saved) -> Result<(), NotWritten> {
        (**self).write_key(change, saved)
    }

    fn held_off(&self) -> Option<String> {
        (**self).held_off()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_cell_and_a_spot_read_as_they_are_written() {
        let cell: Cell = "3.12".parse().unwrap();
        assert_eq!((cell.row, cell.col, cell.to_string().as_str()), (3, 12, "3.12"));
        assert!(["", "3", "3.", ".1", "3.12.1", "300.1", "a.b"].iter().all(|s| s.parse::<Cell>().is_err()));
        let key = Spot::Key { layer: 2, cell };
        assert_eq!(serde_json::to_value(key).unwrap(), json!({ "layer": 2, "cell": "3.12" }));
        let knob = Spot::Knob { layer: 0, knob: 1, turn: Turn::Right };
        assert_eq!(serde_json::to_value(knob).unwrap(), json!({ "layer": 0, "knob": 1, "turn": "right" }));
        for spot in [key, knob] {
            assert_eq!(serde_json::from_value::<Spot>(serde_json::to_value(spot).unwrap()).unwrap(), spot);
        }
        assert!(serde_json::from_value::<Spot>(json!({ "layer": 0 })).is_err());
    }

    #[test]
    fn a_map_holds_a_number_for_every_spot_it_has() {
        let mut map = Map::empty(4, 6, 22, 1);
        assert_eq!(map.keys.len(), 528, "4.1: 1056 bytes on a Q6 HE 8K");
        let key = |layer, row, col| Spot::Key { layer, cell: Cell { row, col } };
        map.set(key(2, 3, 1), 4);
        // 4.1: its place in memory is 2 × (layer × rows × columns + row × columns + column) bytes.
        assert_eq!(map.keys[(2 * 6 * 22) + 3 * 22 + 1], 4);
        assert_eq!(map.get(key(2, 3, 1)), Some(4));
        let left = Spot::Knob { layer: 1, knob: 0, turn: Turn::Left };
        map.set(left, 0xAA);
        assert_eq!((map.get(left), map.knobs[1][0]), (Some(0xAA), [0xAA, 0]));
        for beyond in [key(4, 0, 0), key(0, 6, 0), key(0, 0, 22), Spot::Knob { layer: 0, knob: 1, turn: Turn::Left }] {
            assert_eq!(map.get(beyond), None);
            map.set(beyond, 9);
        }
        assert_eq!(map.keys.iter().filter(|n| **n != 0).count(), 1);
    }

    #[test]
    fn differences_are_those_of_keys_and_knobs_the_board_has() {
        let board = Board::of(0x3434, 0x1060).unwrap();
        let old = Map::empty(4, 6, 22, 1);
        let mut new = old.clone();
        let spots = [
            Spot::Key { layer: 0, cell: Cell { row: 0, col: 13 } },
            Spot::Key { layer: 3, cell: Cell { row: 5, col: 18 } },
            Spot::Knob { layer: 3, knob: 0, turn: Turn::Right },
        ];
        spots.iter().for_each(|s| new.set(*s, 5));
        // No key is at 5.3.
        new.set(Spot::Key { layer: 0, cell: Cell { row: 5, col: 3 } }, 5);
        assert_eq!(new.differences(&old, &board), spots);
        assert!(new.differences(&new, &board).is_empty());
        assert!(!new.same_shape(&Map::empty(4, 6, 22, 0)) && !new.same_shape(&Map::empty(5, 6, 22, 1)));
    }

    #[test]
    fn a_copy_fits_only_the_keyboard_it_was_taken_from() {
        let keys = Keys { protocol: 12, map: Map::empty(4, 6, 22, 1), macros: 16, base: None };
        let copy = Saved { vid: 0x3434, pid: 0x1060, protocol: 12, at: 0, map: keys.map.clone() };
        assert!(copy.fits((0x3434, 0x1060), &keys));
        assert!(!copy.fits((0x3434, 0x1061), &keys));
        assert!(!copy.fits((0x3434, 0x1060), &Keys { protocol: 13, ..keys.clone() }));
        assert!(!copy.fits((0x3434, 0x1060), &Keys { map: Map::empty(5, 6, 22, 1), ..keys }));
    }
}
