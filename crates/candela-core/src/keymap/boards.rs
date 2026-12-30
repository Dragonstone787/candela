//! The keyboards whose keys Candela can change: Keychron's and Lemokey's, from the table
//! in `boards.txt`, whose first lines explain its records. It says where each key sits and which cell of
//! the keyboard's matrix it is; the keyboard itself can't be asked for either.

use super::Cell;
use serde::Serialize;
use std::str::FromStr;

const TABLE: &str = include_str!("boards.txt");

/// Product numbers that stand for two different keyboards (section 9): a number pad and a
/// macro pad, the American and the European version of one model.
const TWO_BOARDS: [(u16, u16); 2] = [(0x3434, 0x0480), (0x362D, 0x0230)];

/// A key: its cell and its place in key units (1 is a letter key), from the top left.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Key {
    pub cell: Cell,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// How far the upper half of a tall Enter reaches to the left of it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<f32>,
    /// Degrees clockwise it is turned about its own centre.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turn: Option<f32>,
}

/// A knob: its place, and the cell it presses.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Knob {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cell: Option<Cell>,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// What a layer is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Mac,
    MacFn,
    Windows,
    WindowsFn,
    /// The one base layer of a board that doesn't tell Mac from Windows.
    Base,
    /// A further Fn layer.
    Fn,
    Empty,
}

impl Role {
    fn of(letter: char) -> Option<Self> {
        Some(match letter {
            'M' => Self::Mac,
            'm' => Self::MacFn,
            'W' => Self::Windows,
            'w' => Self::WindowsFn,
            'B' => Self::Base,
            'f' => Self::Fn,
            'e' => Self::Empty,
            _ => return None,
        })
    }

    /// Whether keys work on it without a layer key held.
    pub fn is_base(self) -> bool {
        matches!(self, Self::Mac | Self::Windows | Self::Base)
    }
}

/// One of a board's own keys, by the table's number for what it does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Own(pub u8);

impl Own {
    pub const OPTION_LEFT: Self = Self(1);
    pub const OPTION_RIGHT: Self = Self(2);
    pub const COMMAND_LEFT: Self = Self(3);
    pub const COMMAND_RIGHT: Self = Self(4);
    pub const MISSION_CONTROL: Self = Self(5);
    pub const LAUNCHPAD: Self = Self(6);
    pub const TASK_VIEW: Self = Self(7);
    pub const FILE_EXPLORER: Self = Self(8);
    pub const SCREENSHOT: Self = Self(9);
    pub const CORTANA: Self = Self(10);
    pub const SIRI: Self = Self(11);
    pub const BLUETOOTH_1: Self = Self(12);
    pub const BLUETOOTH_2: Self = Self(13);
    pub const BLUETOOTH_3: Self = Self(14);
    pub const RECEIVER: Self = Self(15);
    pub const BATTERY: Self = Self(16);

    /// The name the website has words for; `None` for one nobody knows.
    pub fn name(self) -> Option<&'static str> {
        const NAMES: [&str; 37] = [
            "option_left", "option_right", "command_left", "command_right", "mission_control", "launchpad", "task_view",
            "file_explorer", "screenshot", "cortana", "siri", "bluetooth_1", "bluetooth_2", "bluetooth_3", "receiver",
            "battery", "profile_1", "profile_2", "profile_3", "mac_or_windows", "to_windows", "to_mac", "lock_windows",
            "lock_mac", "light_faster", "light_slower", "globe", "focus", "voice_input", "launcher_mac", "launcher_windows",
            "side_light_next", "side_light_colour", "side_light_brighter", "side_light_darker", "side_light_faster",
            "side_light_slower",
        ];
        NAMES.get(usize::from(self.0).checked_sub(1)?).copied()
    }

    /// Whether it changes how the keyboard is connected.
    pub fn connects(self) -> bool {
        (Self::BLUETOOTH_1.0..=Self::RECEIVER.0).contains(&self.0)
    }

    /// Whether it changes between the Mac's and Windows' layers.
    pub fn changes_system(self) -> bool {
        (20..=22).contains(&self.0)
    }

    /// Whether it chooses one of a magnetic board's three profiles.
    pub fn is_profile(self) -> bool {
        (17..=19).contains(&self.0)
    }
}

/// What is known of the order of a board's own keys: the board can't be asked.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OwnKeys {
    /// The orders its published files give; more than one where they contradict each other.
    pub lists: Vec<Vec<Own>>,
    /// A layout file and the firmware's source give the same order.
    pub confirmed: bool,
}

/// A keyboard of the table.
#[derive(Clone, Debug, PartialEq)]
pub struct Board {
    pub name: String,
    pub rows: u8,
    pub cols: u8,
    pub width: f32,
    pub height: f32,
    /// Every key but the knobs, row by row.
    pub keys: Vec<Key>,
    pub knobs: Vec<Knob>,
    /// What each layer is for, from layer 0; empty where nobody knows.
    pub roles: Vec<Role>,
    pub own: OwnKeys,
}

impl Board {
    /// The keyboard with these USB numbers, if the table has it.
    pub fn of(vid: u16, pid: u16) -> Option<Self> {
        if TWO_BOARDS.contains(&(vid, pid)) {
            return None;
        }
        let ids = format!("B {vid:04x}:{pid:04x} ");
        Self::parse(TABLE.lines().find(|l| l.starts_with(&ids))?)
    }

    /// A board's record, with the shape and the lists it names.
    fn parse(line: &str) -> Option<Self> {
        let mut words = line.splitn(9, ' ').skip(2);
        let (shape, _variant, layers, own, knobs, _sources, name) =
            (words.next()?, words.next()?, words.next()?, words.next()?, words.next()?, words.next()?, words.next()?);
        let mut shape = Shape::of(shape)?;
        let mut keys = std::mem::take(&mut shape.keys);
        let mut found = Vec::new();
        for knob in knobs.split(',').filter(|k| *k != "-") {
            found.push(match Cell::from_str(knob) {
                Ok(cell) => {
                    let Key { x, y, w, h, .. } = keys.remove(keys.iter().position(|k| k.cell == cell)?);
                    Knob { cell: Some(cell), x, y, w, h }
                }
                Err(_) => shape.knob.clone()?,
            });
        }
        // Behind a ~ stands what a sister model has.
        let roles = layers.trim_start_matches('~').chars().map(Role::of).collect::<Option<Vec<_>>>().unwrap_or_default();
        Some(Self {
            name: name.to_string(),
            rows: shape.rows,
            cols: shape.cols,
            width: shape.width,
            height: shape.height,
            keys,
            knobs: found,
            roles,
            own: OwnKeys::parse(own)?,
        })
    }

    /// Whether a key or a knob's press is at `cell`.
    pub fn has(&self, cell: Cell) -> bool {
        self.cells().any(|c| c == cell)
    }

    /// The cells with something to press.
    pub fn cells(&self) -> impl Iterator<Item = Cell> + '_ {
        self.keys.iter().map(|k| k.cell).chain(self.knobs.iter().filter_map(|k| k.cell))
    }
}

impl OwnKeys {
    /// The names of lists, `k01`, `k01?` or `k01/k02`; `-` for none.
    fn parse(names: &str) -> Option<Self> {
        let list = |name: &str| {
            let start = format!("F {} ", name.trim_end_matches('?'));
            let functions = TABLE.lines().find_map(|l| l.strip_prefix(&start))?.split(' ').skip(1);
            functions.map(|f| f.parse().ok().map(Own)).collect::<Option<Vec<_>>>()
        };
        if names == "-" {
            return Some(Self::default());
        }
        let lists = names.split('/').map(list).collect::<Option<Vec<_>>>()?;
        Some(Self { confirmed: lists.len() == 1 && !names.ends_with('?'), lists })
    }
}

/// A shape several boards may share.
struct Shape {
    rows: u8,
    cols: u8,
    width: f32,
    height: f32,
    keys: Vec<Key>,
    /// A knob that presses no cell.
    knob: Option<Knob>,
}

impl Shape {
    fn of(name: &str) -> Option<Self> {
        let start = format!("G {name} ");
        let mut lines = TABLE.lines().skip_while(|l| !l.starts_with(&start));
        // "G g240 6x18 18.25 x 6.25 92"
        let head: Vec<&str> = lines.next()?.split(' ').collect();
        let (rows, cols) = head.get(2)?.split_once('x')?;
        let mut shape = Self {
            rows: rows.parse().ok()?,
            cols: cols.parse().ok()?,
            width: head.get(3)?.parse().ok()?,
            height: head.get(5)?.parse().ok()?,
            keys: Vec::new(),
            knob: None,
        };
        for line in lines.take_while(|l| !l.starts_with("G ")) {
            let (first, rest) = line.split_once(' ')?;
            match first {
                "O" => {
                    let [x, y, w, h] = numbers(rest, ' ')?[..] else { return None };
                    shape.knob = Some(Knob { cell: None, x, y, w, h });
                }
                "T" => {
                    let (angle, keys) = rest.split_once(' ')?;
                    let turn = Some(angle.parse().ok()?);
                    for key in keys.split(' ') {
                        let (cell, place) = key.split_once('@')?;
                        let (x, rest) = place.split_once(':')?;
                        let rest = numbers(rest, ',')?;
                        let [y, w, h] = [rest.first().copied()?, rest.get(1).copied().unwrap_or(1.0), rest.get(2).copied().unwrap_or(1.0)];
                        shape.keys.push(Key { cell: cell.parse().ok()?, x: x.parse().ok()?, y, w, h, step: None, turn });
                    }
                }
                y => {
                    let y = y.parse().ok()?;
                    for key in rest.split(' ') {
                        let (cell, place) = key.split_once('@')?;
                        let (place, step) = match place.split_once(",E") {
                            Some((place, step)) => (place, Some(step.parse().ok()?)),
                            None => (place, None),
                        };
                        let place = numbers(place, ',')?;
                        let [x, w, h] = [place.first().copied()?, place.get(1).copied().unwrap_or(1.0), place.get(2).copied().unwrap_or(1.0)];
                        shape.keys.push(Key { cell: cell.parse().ok()?, x, y, w, h, step, turn: None });
                    }
                }
            }
        }
        Some(shape)
    }
}

fn numbers(text: &str, between: char) -> Option<Vec<f32>> {
    text.split(between).map(|n| n.parse().ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::products::keychron::{self, Layout};

    fn board_lines() -> impl Iterator<Item = &'static str> {
        TABLE.lines().filter(|l| l.starts_with("B "))
    }

    #[test]
    fn every_board_of_the_table_can_be_read() {
        assert_eq!(board_lines().count(), 511);
        for line in board_lines() {
            let board = Board::parse(line).unwrap_or_else(|| panic!("{line}"));
            let mut cells: Vec<Cell> = board.cells().collect();
            assert!(cells.iter().all(|c| c.row < board.rows && c.col < board.cols), "{line}");
            let n = cells.len();
            cells.sort_unstable();
            cells.dedup();
            assert_eq!(cells.len(), n, "a cell twice: {line}");
            assert!(n >= 9 && board.keys.iter().all(|k| k.w >= 1.0 && k.h > 0.0 && k.x + k.w <= board.width + 0.3), "{line}");
            assert!(board.roles.len() <= 6 && board.roles.first().is_none_or(|r| r.is_base()), "{line}");
            assert!(board.own.lists.iter().flatten().all(|o| o.0 == 0 || o.name().is_some()), "{line}");
        }
    }

    #[test]
    fn the_q6_he_8k_is_the_one_candela_draws() {
        for (pid, layout) in [(keychron::ANSI_PID, Layout::Ansi), (keychron::ISO_PID, Layout::Iso)] {
            let board = Board::of(0x3434, pid).unwrap();
            assert!(board.name.starts_with("Keychron Q6 HE 8K"), "{}", board.name);
            assert_eq!((board.rows, board.cols, board.width, board.height), (6, 22, 22.5, 6.25));
            assert_eq!(board.roles, [Role::Mac, Role::MacFn, Role::Windows, Role::WindowsFn]);
            assert_eq!((board.own.confirmed, board.own.lists.len()), (false, 1));
            let drawn = keychron::keys(layout);
            assert_eq!(board.cells().count(), drawn.len());
            for key in drawn {
                let cell = Cell { row: key.row, col: key.col };
                let place = if (key.row, key.col) == keychron::KNOB {
                    let k = &board.knobs[0];
                    assert_eq!(k.cell, Some(cell));
                    [k.x, k.y, k.w, k.h]
                } else {
                    let k = board.keys.iter().find(|k| k.cell == cell).unwrap_or_else(|| panic!("{}", key.name));
                    [k.x, k.y, k.w, k.h]
                };
                assert_eq!(place, [key.x, key.y, key.w, key.h], "{}", key.name);
            }
        }
        let ansi = &Board::of(0x3434, 0x1060).unwrap().own.lists[0];
        assert_eq!((ansi.len(), ansi[4], ansi[6], ansi[10]), (14, Own::MISSION_CONTROL, Own::TASK_VIEW, Own::SIRI));
        assert!(Board::of(0x3434, 0x1062).unwrap().keys.iter().any(|k| k.step.is_some()), "the Japanese Enter");
    }

    #[test]
    fn unusual_boards_keep_what_is_unusual_about_them() {
        // Two orders of its own keys, turned keys, a knob without a cell, two knobs.
        assert_eq!(Board::of(0x3434, 0x0101).unwrap().own.lists.len(), 2);
        let turned = board_lines().filter_map(Board::parse).filter(|b| b.keys.iter().any(|k| k.turn.is_some())).count();
        assert!(turned > 20, "{turned}");
        let loose: Vec<_> = board_lines().filter_map(Board::parse).filter(|b| b.knobs.iter().any(|k| k.cell.is_none())).collect();
        assert!(loose.iter().all(|b| b.name.starts_with("Lemokey L1 HE")) && !loose.is_empty());
        assert!(board_lines().filter_map(Board::parse).any(|b| b.knobs.len() == 2 && b.name.contains("Q11")));
    }

    #[test]
    fn a_number_two_keyboards_share_is_left_alone() {
        assert_eq!(Board::of(0x3434, 0x0480), None);
        assert_eq!(Board::of(0x362D, 0x0230), None);
        assert_eq!(Board::of(0x3434, 0xFFFF), None);
        assert_eq!(Board::of(0x046D, 0x1060), None);
    }
}
