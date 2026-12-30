//! Where each LED sits in a device's matrix (section 9 of
//! `docs/protocols/razer.md` and of `docs/protocols/razer-2.md`), and the zones
//! Candela shows for them.

use super::keymaps::KeyMap;
use super::protocol::{ARGB_CHANNELS, ARGB_MAX_LEDS, KeyStandard, MAX_ROW_LEDS};
use candela_core::{Rgb, ZoneInfo, ZoneLayout};

/// A cell of a device's matrix: row, column.
pub(super) type Cell = (u8, u8);

/// How a device's LEDs are laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Layout {
    /// A keyboard on Razer's Chroma grid, or one drawn from it, with key names
    /// (sections 9.1 to 9.3).
    Board(Board),
    /// A keyboard or keypad with a key table of its own (section 16.3).
    Keys(&'static KeyMap),
    /// A keyboard whose key positions are open: a plain matrix without key names,
    /// coloured cell by cell (section 9.4). `alt`: the size the other source gives
    /// (†).
    Plain {
        rows: u8,
        cols: u8,
        alt: Option<(u8, u8)>,
    },
    /// One row of LEDs in column order: mice, mousemats, stands, docks and the
    /// Ornata V3's zones (sections 9.4 and 9.5). `alt`: the other source's row (†).
    Row {
        parts: &'static [Part],
        shape: Shape,
        alt: Option<&'static [Part]>,
    },
    /// The ARGB controller's six channels, one row each, as long as the controller
    /// says (section 9.6).
    Channels,
    /// A Blade or Book laptop's keyboard with key names (razer-2.md 9.1 to 9.3).
    Laptop(Laptop),
    /// Rows of equal length, one linear zone each (razer-2.md 9.6: speakers, LED
    /// channels).
    Rows {
        names: &'static [&'static str],
        cols: u8,
    },
    /// One line of LEDs through every row, from the right end to the left (section
    /// 16.7: the monitor stands).
    RightToLeft {
        name: &'static str,
        rows: u8,
        cols: u8,
    },
    /// One LED per part, each filling the part's columns of the one row (razer-2.md
    /// 16.1: the Nommo V2's speakers).
    Whole(&'static [Part]),
    /// The Seiren Emote's 8 × 8 picture in a 4 × 16 frame (razer-2.md 9.6).
    Picture,
}

impl Layout {
    /// The matrix size the other source gives, where the two disagree (†).
    pub(super) fn alt_size(self) -> Option<(u8, u8)> {
        match self {
            Layout::Board(b) => b.alt_size(),
            Layout::Plain { alt, .. } => alt,
            Layout::Row { alt, .. } => alt.map(|p| (1, count(p))),
            Layout::Channels
            | Layout::Keys(_)
            | Layout::Laptop(_)
            | Layout::Rows { .. }
            | Layout::RightToLeft { .. }
            | Layout::Whole(_)
            | Layout::Picture => None,
        }
    }

    /// Whether the keyboard layout read (`00 86`) names its keys.
    pub(super) fn has_keys(self) -> bool {
        matches!(
            self,
            Layout::Board(_) | Layout::Keys(_) | Layout::Laptop(_)
        )
    }

    /// The matrix size used unless the device's region list names the other one.
    #[cfg(test)]
    pub(super) fn size(self) -> (u8, u8) {
        match self {
            Layout::Board(b) => b.size(),
            Layout::Keys(k) => (k.rows, k.cols),
            Layout::RightToLeft { rows, cols, .. } => (rows, cols),
            Layout::Whole(parts) => (1, count(parts)),
            Layout::Plain { rows, cols, .. } => (rows, cols),
            Layout::Row { parts, .. } => (1, count(parts)),
            Layout::Channels => (ARGB_CHANNELS as u8, ARGB_MAX_LEDS as u8),
            Layout::Laptop(l) => l.size(),
            Layout::Rows { names, cols } => (names.len() as u8, cols),
            Layout::Picture => (PICTURE_ROWS, PICTURE_COLS),
        }
    }
}

/// The laptops' keyboards: razer-2.md 9.1 with each model's changes (9.2), and the
/// Blade Pro (2017) of 9.3.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Laptop {
    /// 9.1 unchanged: (0,14) and (0,15) unnamed.
    Blade,
    /// (0,14) Delete, (0,15) power key: Blade 14 (2021), Book 13 (2020).
    Blade14,
    /// As [`Laptop::Blade14`], with the space bar at (5,7): Blade 14 (2022, 2023).
    Blade14Space,
    /// (0,14) Insert, (0,15) Delete, right Fn (5,10): Blade 17 Pro (Mid 2021).
    Blade17Pro2021,
    /// Insert, Delete, right Fn, space (5,8), backslash and Enter in column 14,
    /// right Shift on two cells: Blade 15 Advanced (Mid 2021).
    Blade15Advanced2021,
    /// Delete, power key, right Fn, right Shift on two cells: Blade 15 Advanced
    /// (Early 2022).
    Blade15Advanced2022,
    /// Polychromatic's drawing of the Blade 15 (2018): Insert, Delete, the arrows
    /// in an inverted T, right Fn at (5,15).
    Blade15Of2018,
    /// Polychromatic's drawing of the Blade Pro (2019): Insert, Delete, the arrows
    /// in an inverted T, left Alt at (5,4), right Fn (5,10).
    BladePro2019,
    /// Polychromatic's drawing of the Blade 16 (2023): Delete, an unlabelled key
    /// (the power key, a guess), right Fn (5,10).
    Blade16,
    /// The Blade 16 with id 02B7 (razer.md 16.5): Delete, the power key, the space
    /// bar at (5,6), a special key at (5,10), and on ISO boards Enter at (2,14).
    Blade16Second,
    /// 6 × 25 with media keys and the touchpad's frame (9.3).
    BladePro2017,
}

impl Laptop {
    fn size(self) -> (u8, u8) {
        match self {
            Laptop::BladePro2017 => (6, 25),
            _ => (6, 16),
        }
    }
}

/// The Seiren Emote's frame: 4 rows of 16, holding an 8 × 8 picture.
const PICTURE_ROWS: u8 = 4;
const PICTURE_COLS: u8 = 16;
const PICTURE_SIDE: u8 = 8;

/// The keyboards whose keys have names: the Chroma grid with each board's changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Board {
    /// Space at (5,6), right Alt at (5,10), logo at (5,11) (section 9.2).
    BlackWidowV3,
    /// The BlackWidow V3's bottom row, plus media keys.
    BlackWidowElite,
    /// M1 to M5 in column 0, logo at (0,20).
    BlackWidowChromaV2,
    /// 8 × 23: the grid one column right, macro keys in column 1, media keys at
    /// (0,19) to (0,22), side underglow in row 6.
    BlackWidowV4,
    /// As the BlackWidow V4, with the command dial at (0,1), the wrist rest in row
    /// 7 and five more LEDs at row 6, columns 18 to 22.
    BlackWidowV4Pro,
    /// The grid with M6 at (0,0) down to M1 at (5,0).
    BlackWidowV4X,
    /// Columns 0 to 17 of the grid, unchanged (BlackWidow V3 Tenkeyless).
    Tenkeyless,
    /// Columns 0 to 17, the space bar on two cells.
    HuntsmanTe,
    /// The grid one column left; one light under the three media keys (section
    /// 16.8).
    HuntsmanV2,
    /// 6 × 17: the grid's columns 1 to 17, one column left.
    HuntsmanV2Tkl,
    /// 6 × 22: the grid's columns 1 to 17 with two groups of media keys and the
    /// dial instead of Print Screen, Scroll Lock and Pause (16.3 a).
    HuntsmanV3ProTkl,
    /// 6 × 18: the grid's columns, the number row one column left but Backspace.
    HuntsmanV3HeTkl,
    /// The grid, nothing else.
    Huntsman,
    /// The grid plus media keys, the light bar in row 6 and the wrist rest in row 7.
    HuntsmanV2Analog,
    /// Keypad 0 and decimal one column left, a media key at (0,18), the volume
    /// dial at (5,20) and (0,20).
    HuntsmanV3Pro,
    /// 9 × 22: the grid plus media keys, underglow in rows 6 and 7, the wrist rest
    /// in row 8.
    HuntsmanElite,
    /// 5 × 15: grid rows 1 to 5 one row up, Esc in grave's place.
    HuntsmanMini,
    /// The grid plus media keys.
    OrnataV2,
    /// M1 to M5 in column 0, logo at (0,20) (section 16.4, as the next ones).
    OrnataChroma,
    /// The BlackWidow V3's bottom row and logo.
    BlackWidow2019,
    /// M1 to M5 in column 0, logo at (0,20).
    BlackWidowChroma,
    /// The grid without keypad, the space bar at (5,6), logo at (0,20).
    BlackWidowTeChroma,
    /// The grid with the logo at (0,20).
    BlackWidowOverwatch,
    /// The same; on the Japanese board the keys right of Yen are one column later.
    BlackWidowXChroma,
    /// The grid without keypad.
    BlackWidowXTe,
    /// 7 × 23: the grid, the logo and an underglow round it.
    CynosaChromaPro,
    /// 6 × 22, one column left: media keys at (0,17) to (0,20), logo at (3,14)
    /// (section 16.8).
    BlackWidowV3Pro,
    /// 6 × 18, one column left (section 16.8): BlackWidow V4 Tenkeyless and its
    /// low-profile twin.
    BlackWidowV4Tkl,
    /// The grid plus media and volume keys.
    CynosaV2,
    /// The grid with the logo at (0,20).
    CynosaChroma,
    /// The grid one column left; Backspace, Insert, Home, Page Up and the keypad's
    /// top row stay (section 16.8).
    DeathStalkerV2,
    /// 6 × 17: the DeathStalker V2 without keypad, Print Screen, Scroll Lock and
    /// Pause.
    DeathStalkerV2ProTkl,
}

impl Board {
    fn size(self) -> (u8, u8) {
        match self {
            Board::BlackWidowV4 | Board::BlackWidowV4Pro => (8, 23),
            Board::Tenkeyless
            | Board::HuntsmanTe
            | Board::HuntsmanV3HeTkl
            | Board::BlackWidowV4Tkl => (6, 18),
            Board::HuntsmanV2Tkl => (6, 17),
            Board::CynosaChromaPro => (7, 23),
            // OpenRazer and Polychromatic; OpenRGB says 9 × 22 (alt_size).
            Board::HuntsmanV2Analog => (8, 22),
            Board::HuntsmanElite => (9, 22),
            Board::HuntsmanMini => (5, 15),
            Board::DeathStalkerV2ProTkl => (6, 17),
            _ => (6, 22),
        }
    }

    fn alt_size(self) -> Option<(u8, u8)> {
        (self == Board::HuntsmanV2Analog).then_some((9, 22))
    }

    /// The keys of its Japanese version, where section 16 gives them.
    fn japanese(self) -> Option<Vec<Key>> {
        let yen = match self {
            Board::OrnataChroma => (0, 21),
            Board::BlackWidowXChroma => (1, 14),
            Board::HuntsmanV3ProTkl
            | Board::Huntsman
            | Board::BlackWidow2019
            | Board::BlackWidowChroma
            | Board::BlackWidowTeChroma
            | Board::BlackWidowOverwatch
            | Board::BlackWidowXTe
            | Board::CynosaChromaPro => (3, 16),
            _ => return None,
        };
        let mut keys = vec![Key::at("Yen", yen.0, yen.1)];
        keys.extend(
            JAPANESE_KEYS
                .iter()
                .map(|&(name, row, col)| Key::at(name, row, col)),
        );
        Some(keys)
    }
}

/// A run of LEDs with one name, in column order. Without a name: columns that have
/// no LED, sent black.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Part {
    pub(super) name: &'static str,
    pub(super) count: u8,
}

pub(super) const fn part(name: &'static str, count: u8) -> Part {
    Part { name, count }
}

/// Columns without an LED.
pub(super) const fn dark(count: u8) -> Part {
    part("", count)
}

fn count(parts: &[Part]) -> u8 {
    parts.iter().map(|p| p.count).sum()
}

/// How a row of LEDs is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Shape {
    /// A zone per part: one LED alone, several in a line.
    Parts,
    /// One ring, LED 0 at the top and the rest clockwise (the Base Station V2's,
    /// section 9.5; the order of the other rings isn't described).
    Ring,
    /// The Base Station Chroma's U, seen from the front.
    BaseStation,
}

/// A device's LEDs: its matrix, its zones and the cells each LED lights.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Map {
    pub(super) rows: u8,
    pub(super) cols: u8,
    pub(super) zones: Vec<ZoneInfo>,
    /// The cells of each LED, in the order of the zones' LEDs: one, or two for a key
    /// the sources draw on two cells.
    pub(super) cells: Vec<Vec<Cell>>,
}

impl Map {
    pub(super) fn led_count(&self) -> usize {
        self.cells.len()
    }

    /// The matrix rows of a frame: each LED's colour in its cells, black in cells
    /// without an LED (which "does no harm", section 9.1).
    pub(super) fn rows_of(&self, colors: &[Rgb]) -> Vec<Vec<Rgb>> {
        let mut rows = vec![vec![Rgb::BLACK; self.cols as usize]; self.rows as usize];
        for (led, cells) in self.cells.iter().enumerate() {
            let color = colors.get(led).copied().unwrap_or(Rgb::BLACK);
            for &(r, c) in cells {
                if let Some(cell) = rows
                    .get_mut(r as usize)
                    .and_then(|row| row.get_mut(c as usize))
                {
                    *cell = color;
                }
            }
        }
        rows
    }

    /// Messages per frame: every row in pieces of at most 25 LEDs, then the
    /// show-frame command.
    pub(super) fn messages(&self) -> usize {
        self.rows as usize * (self.cols as usize).div_ceil(MAX_ROW_LEDS) + 1
    }
}

/// The map of `layout`. `keys` says which of the cells ANSI and ISO boards light
/// differently are there, `alt` picks the other source's size (†) and `channels`
/// are the ARGB controller's LED counts.
pub(super) fn build(
    layout: Layout,
    keys: KeyStandard,
    alt: bool,
    channels: &[u8; ARGB_CHANNELS],
) -> Map {
    match layout {
        Layout::Board(b) => {
            let mut map = board(b, keys);
            if let Some((rows, cols)) = b.alt_size().filter(|_| alt) {
                map.rows = rows;
                map.cols = cols;
            }
            map
        }
        Layout::Plain {
            rows,
            cols,
            alt: other,
        } => {
            let (rows, cols) = other.filter(|_| alt).unwrap_or((rows, cols));
            plain(rows, cols)
        }
        Layout::Row {
            parts,
            shape,
            alt: other,
        } => row(other.filter(|_| alt).unwrap_or(parts), shape),
        Layout::Channels => argb_channels(channels),
        Layout::Laptop(l) => laptop(l, keys),
        Layout::Rows { names, cols } => named_rows(names, cols),
        Layout::Keys(k) => key_map(k, keys),
        Layout::RightToLeft { name, rows, cols } => right_to_left(name, rows, cols),
        Layout::Whole(parts) => whole(parts),
        Layout::Picture => picture(),
    }
}

/// Razer's 6 × 22 keyboard grid as these boards use it (section 9.1), without the
/// macro column, the media keys, the logo and the cells ANSI and ISO boards light
/// differently. The names are those `candela_core::chroma::razer_key` places on
/// the same cells, so games' Chroma lighting lands on the right keys.
const GRID: &[(&str, u8, u8)] = &[
    ("Esc", 0, 1),
    ("F1", 0, 3),
    ("F2", 0, 4),
    ("F3", 0, 5),
    ("F4", 0, 6),
    ("F5", 0, 7),
    ("F6", 0, 8),
    ("F7", 0, 9),
    ("F8", 0, 10),
    ("F9", 0, 11),
    ("F10", 0, 12),
    ("F11", 0, 13),
    ("F12", 0, 14),
    ("Print Screen", 0, 15),
    ("Scroll Lock", 0, 16),
    ("Pause", 0, 17),
    ("`", 1, 1),
    ("1", 1, 2),
    ("2", 1, 3),
    ("3", 1, 4),
    ("4", 1, 5),
    ("5", 1, 6),
    ("6", 1, 7),
    ("7", 1, 8),
    ("8", 1, 9),
    ("9", 1, 10),
    ("0", 1, 11),
    ("-", 1, 12),
    ("=", 1, 13),
    ("Backspace", 1, 14),
    ("Insert", 1, 15),
    ("Home", 1, 16),
    ("Page Up", 1, 17),
    ("Num Lock", 1, 18),
    ("KP /", 1, 19),
    ("KP *", 1, 20),
    ("KP -", 1, 21),
    ("Tab", 2, 1),
    ("Q", 2, 2),
    ("W", 2, 3),
    ("E", 2, 4),
    ("R", 2, 5),
    ("T", 2, 6),
    ("Y", 2, 7),
    ("U", 2, 8),
    ("I", 2, 9),
    ("O", 2, 10),
    ("P", 2, 11),
    ("[", 2, 12),
    ("]", 2, 13),
    ("Delete", 2, 15),
    ("End", 2, 16),
    ("Page Down", 2, 17),
    ("KP 7", 2, 18),
    ("KP 8", 2, 19),
    ("KP 9", 2, 20),
    ("KP +", 2, 21),
    ("Caps Lock", 3, 1),
    ("A", 3, 2),
    ("S", 3, 3),
    ("D", 3, 4),
    ("F", 3, 5),
    ("G", 3, 6),
    ("H", 3, 7),
    ("J", 3, 8),
    ("K", 3, 9),
    ("L", 3, 10),
    (";", 3, 11),
    ("'", 3, 12),
    ("Enter", 3, 14),
    ("KP 4", 3, 18),
    ("KP 5", 3, 19),
    ("KP 6", 3, 20),
    ("Left Shift", 4, 1),
    ("Z", 4, 3),
    ("X", 4, 4),
    ("C", 4, 5),
    ("V", 4, 6),
    ("B", 4, 7),
    ("N", 4, 8),
    ("M", 4, 9),
    (",", 4, 10),
    (".", 4, 11),
    ("/", 4, 12),
    ("Right Shift", 4, 14),
    ("Up", 4, 16),
    ("KP 1", 4, 18),
    ("KP 2", 4, 19),
    ("KP 3", 4, 20),
    ("KP Enter", 4, 21),
    ("Left Ctrl", 5, 1),
    ("Left Win", 5, 2),
    ("Left Alt", 5, 3),
    ("Space", 5, 7),
    ("Right Alt", 5, 11),
    ("Fn", 5, 12),
    ("Menu", 5, 13),
    ("Right Ctrl", 5, 14),
    ("Left", 5, 15),
    ("Down", 5, 16),
    ("Right", 5, 17),
    ("KP 0", 5, 19),
    ("KP .", 5, 20),
];

/// ANSI boards: backslash above Enter.
const ANSI_KEYS: &[(&str, u8, u8)] = &[("\\", 2, 14)];
/// ISO boards: # left of Enter and the extra backslash right of left Shift; no LED
/// at (2,14).
const ISO_KEYS: &[(&str, u8, u8)] = &[("#", 3, 13), ("\\ (ISO)", 4, 2)];
/// Japanese boards on the grid (section 16.4), but for Yen, which moves.
const JAPANESE_KEYS: &[(&str, u8, u8)] = &[
    ("#", 3, 13),
    ("Ro", 4, 13),
    ("Muhenkan", 5, 4),
    ("Henkan", 5, 9),
    ("Kana", 5, 10),
];
/// Media keys, left to right (section 9.2).
const MEDIA_KEYS: [&str; 4] = ["Previous", "Play/Pause", "Next", "Mute"];

/// A named LED of a keyboard and the cells it lights.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Key {
    name: &'static str,
    cells: Vec<Cell>,
}

impl Key {
    fn at(name: &'static str, row: u8, col: u8) -> Self {
        Self {
            name,
            cells: vec![(row, col)],
        }
    }
}

/// A light strip of a keyboard: a zone of its own, in LED order.
struct Strip {
    name: &'static str,
    cells: Vec<Cell>,
}

fn strip(name: &'static str, row: u8, cols: std::ops::RangeInclusive<u8>) -> Strip {
    Strip {
        name,
        cells: cols.map(|c| (row, c)).collect(),
    }
}

/// The grid's keys for `keys`: ANSI gets (2,14), ISO (3,13) and (4,2), a board of
/// unknown shape all three.
fn grid(keys: KeyStandard) -> Vec<Key> {
    let ansi = if keys == KeyStandard::Iso {
        &[][..]
    } else {
        ANSI_KEYS
    };
    let iso = if keys == KeyStandard::Ansi {
        &[][..]
    } else {
        ISO_KEYS
    };
    GRID.iter()
        .chain(ansi)
        .chain(iso)
        .map(|&(name, row, col)| Key::at(name, row, col))
        .collect()
}

/// Puts the key called `name` on `cells`.
fn place(keys: &mut [Key], name: &str, cells: &[Cell]) {
    if let Some(k) = keys.iter_mut().find(|k| k.name == name) {
        k.cells = cells.to_vec();
    }
}

/// Moves every key by `rows` and `cols`, dropping keys that leave the matrix.
fn shift(keys: Vec<Key>, rows: i8, cols: i8) -> Vec<Key> {
    keys.into_iter()
        .filter_map(|mut k| {
            k.cells = k
                .cells
                .iter()
                .filter_map(|&(r, c)| {
                    let r = u8::try_from(r as i8 + rows).ok()?;
                    let c = u8::try_from(c as i8 + cols).ok()?;
                    Some((r, c))
                })
                .collect();
            (!k.cells.is_empty()).then_some(k)
        })
        .collect()
}

/// The keys with every cell in `inside`.
fn keep(keys: Vec<Key>, inside: impl Fn(Cell) -> bool) -> Vec<Key> {
    keys.into_iter()
        .filter(|k| k.cells.iter().all(|&c| inside(c)))
        .collect()
}

fn media(keys: &mut Vec<Key>, row: u8, first: u8) {
    keys.extend(
        MEDIA_KEYS
            .iter()
            .zip(first..)
            .map(|(&name, col)| Key::at(name, row, col)),
    );
}

/// Macro keys in column `col`, `names` from the top row down.
fn macros(keys: &mut Vec<Key>, col: u8, first_row: u8, names: &[&'static str]) {
    keys.extend(
        names
            .iter()
            .zip(first_row..)
            .map(|(&name, row)| Key::at(name, row, col)),
    );
}

/// Gives `key` its cells, before whatever was there or had its name.
fn put(keys: &mut Vec<Key>, key: Key) {
    keys.retain_mut(|k| {
        k.cells.retain(|c| !key.cells.contains(c));
        k.name != key.name && !k.cells.is_empty()
    });
    keys.push(key);
}

fn board(b: Board, standard: KeyStandard) -> Map {
    let japanese = b.japanese().filter(|_| standard == KeyStandard::Japanese);
    let mut keys = grid(standard);
    if japanese.is_some() {
        keys.retain(|k| !matches!(k.name, "\\" | "\\ (ISO)"));
    }
    let mut strips = Vec::new();
    match b {
        Board::BlackWidowV3 | Board::BlackWidow2019 | Board::BlackWidowElite => {
            place(&mut keys, "Space", &[(5, 6)]);
            place(&mut keys, "Right Alt", &[(5, 10)]);
            if b != Board::BlackWidowElite {
                // OpenRGB's logo LED; on the Elite the cell is drawn but unnamed, so
                // nothing is placed there.
                keys.push(Key::at("Logo", 5, 11));
            } else {
                media(&mut keys, 0, 18);
            }
        }
        Board::BlackWidowChromaV2 | Board::OrnataChroma | Board::BlackWidowChroma => {
            macros(&mut keys, 0, 1, &["M1", "M2", "M3", "M4", "M5"]);
            keys.push(Key::at("Logo", 0, 20));
        }
        Board::BlackWidowV4 | Board::BlackWidowV4Pro => {
            keys = shift(keys, 0, 1);
            let top = if b == Board::BlackWidowV4 {
                "M6"
            } else {
                "Command dial"
            };
            keys.push(Key::at(top, 0, 1));
            macros(&mut keys, 1, 1, &["M5", "M4", "M3", "M2", "M1"]);
            media(&mut keys, 0, 19);
            // Down the left side from the top, then up the right side from the bottom.
            strips.push(strip("Left underglow", 6, 0..=8));
            strips.push(strip("Right underglow", 6, 9..=17));
            if b == Board::BlackWidowV4Pro {
                strips.push(strip("Wrist rest", 7, 0..=19));
                // OpenRGB lists them without saying where they are; lighting a cell
                // without an LED does no harm. (1,0), which Polychromatic draws
                // unnamed, is left out.
                strips.push(strip("Other LEDs", 6, 18..=22));
            }
        }
        Board::BlackWidowV4X => macros(&mut keys, 0, 0, &["M6", "M5", "M4", "M3", "M2", "M1"]),
        Board::Tenkeyless => keys = keep(keys, |(_, c)| c <= 17),
        Board::HuntsmanTe => {
            keys = keep(keys, |(_, c)| c <= 17);
            place(&mut keys, "Space", &[(5, 7), (5, 6)]);
        }
        Board::OrnataV2 => media(&mut keys, 0, 18),
        Board::Huntsman => {}
        Board::HuntsmanV2 => {
            keys = shift(keys, 0, -1);
            keys.push(Key {
                name: "Media",
                cells: vec![(0, 17), (0, 18), (0, 19)],
            });
            keys.push(Key::at("Volume dial", 0, 20));
        }
        Board::HuntsmanV2Tkl => keys = shift(keep(keys, |(_, c)| c <= 17), 0, -1),
        Board::HuntsmanV3ProTkl => {
            keys = keep(keys, |(_, c)| c <= 17);
            // Which of the two is the dial isn't described.
            for (name, cells) in [
                ("Media 1", &[(0, 15), (0, 16), (0, 17)][..]),
                ("Media 2", &[(0, 18), (0, 19)]),
            ] {
                put(
                    &mut keys,
                    Key {
                        name,
                        cells: cells.to_vec(),
                    },
                );
            }
        }
        Board::HuntsmanV3HeTkl => {
            keys = keep(keys, |(_, c)| c <= 17);
            shift_where(&mut keys, -1, |(r, c)| r == 1 && c <= 13);
        }
        Board::BlackWidowTeChroma | Board::BlackWidowXTe => {
            keys = keep(keys, |(_, c)| c <= 17);
            if b == Board::BlackWidowTeChroma {
                place(&mut keys, "Space", &[(5, 6)]);
                keys.push(Key::at("Logo", 0, 20));
            }
        }
        Board::BlackWidowXChroma => {
            if japanese.is_some() {
                // The last key of the row leaves the matrix described.
                shift_where(&mut keys, 1, |(r, c)| r == 1 && c >= 14);
                keys = keep(keys, |(_, c)| c <= 21);
            }
            keys.push(Key::at("Logo", 0, 20));
        }
        Board::CynosaChromaPro => {
            keys.push(Key::at("Logo", 0, 20));
            let side = |name, col| Strip {
                name,
                cells: [0, 1, 2, 4, 5].map(|r| (r, col)).to_vec(),
            };
            strips.push(side("Left underglow", 0));
            strips.push(Strip {
                name: "Front underglow",
                cells: [3, 5, 6, 8, 9, 11, 12, 14, 15, 16, 17, 18]
                    .map(|c| (6, c))
                    .to_vec(),
            });
            strips.push(side("Right underglow", 22));
        }
        Board::BlackWidowV3Pro => {
            keys = shift(keys, 0, -1);
            media(&mut keys, 0, 17);
            keys.push(Key::at("Logo", 3, 14));
        }
        Board::BlackWidowV4Tkl => {
            keys = shift(keep(keys, |(_, c)| c <= 17), 0, -1);
            // Back where the grid has them.
            shift_where(&mut keys, 1, |(r, c)| match r {
                0 => (10..=13).contains(&c),
                1 | 2 => c >= 14,
                3 => (1..=11).contains(&c),
                4 => c == 15,
                _ => c >= 10,
            });
            keys.retain(|k| !matches!(k.name, "Print Screen" | "Scroll Lock" | "Pause"));
            for (name, col) in [("Media 1", 15), ("Media 2", 16), ("Media 3", 17)] {
                keys.push(Key::at(name, 0, col));
            }
            // The section names no cell for Backspace and the ANSI Enter; the boards
            // like it have them in column 13 or 14.
            place(&mut keys, "Backspace", &[(1, 13), (1, 14)]);
            let enter: &[Cell] = match standard {
                KeyStandard::Ansi => &[(3, 13), (3, 14)],
                KeyStandard::Iso => &[(2, 13), (3, 14)],
                // (2,13) and (3,13) belong to the ANSI and ISO boards' other keys.
                _ => &[(3, 14)],
            };
            place(&mut keys, "Enter", enter);
            place(&mut keys, "#", &[(3, 13)]);
        }
        Board::HuntsmanV2Analog => {
            media(&mut keys, 0, 18);
            // Polychromatic's order round the case, which looks irregular.
            strips.push(strip("Light bar", 6, 0..=21));
            strips.push(strip("Wrist rest", 7, 0..=19));
        }
        Board::HuntsmanV3Pro => {
            place(&mut keys, "KP 0", &[(5, 18)]);
            place(&mut keys, "KP .", &[(5, 19)]);
            keys.push(Key::at("Media", 0, 18));
            // Polychromatic puts the dial's LED at (5,20), OpenRGB at (0,20): both get
            // its colour (section 14, question 5).
            keys.push(Key {
                name: "Volume dial",
                cells: vec![(5, 20), (0, 20)],
            });
        }
        Board::HuntsmanElite => {
            media(&mut keys, 0, 18);
            strips.push(strip("Underglow, top and right", 6, 0..=18));
            strips.push(strip("Underglow, left and front", 7, 0..=18));
            strips.push(strip("Wrist rest", 8, 0..=19));
        }
        Board::HuntsmanMini => {
            keys = shift(keep(keys, |(r, c)| r >= 1 && (1..=14).contains(&c)), -1, 0);
            if let Some(k) = keys.iter_mut().find(|k| k.name == "`") {
                k.name = "Esc";
            }
        }
        Board::CynosaV2 => {
            media(&mut keys, 0, 18);
            keys.push(Key::at("Volume Up", 4, 15));
            keys.push(Key::at("Volume Down", 4, 17));
        }
        Board::CynosaChroma | Board::BlackWidowOverwatch => keys.push(Key::at("Logo", 0, 20)),
        Board::DeathStalkerV2 => {
            keys = shift(keys, 0, -1);
            shift_where(&mut keys, 1, |(r, c)| r == 1 && c >= 13);
            keys.push(Key::at("Media 1", 0, 18));
            keys.push(Key::at("Media 2", 0, 20));
        }
        Board::DeathStalkerV2ProTkl => {
            keys = keep(keys, |(_, c)| c <= 17);
            keys.retain(|k| !matches!(k.name, "Print Screen" | "Scroll Lock" | "Pause"));
            keys = shift(keys, 0, -1);
        }
    }
    for key in japanese.into_iter().flatten() {
        put(&mut keys, key);
    }
    let (rows, cols) = b.size();
    assemble(rows, cols, keys, strips)
}

/// Moves the keys whose first cell is in `inside` by `cols` columns.
fn shift_where(keys: &mut [Key], cols: i8, inside: impl Fn(Cell) -> bool) {
    for k in keys.iter_mut().filter(|k| inside(k.cells[0])) {
        for c in &mut k.cells {
            c.1 = c.1.saturating_add_signed(cols);
        }
    }
}

/// A board with a key table (section 16.3), as its ANSI, ISO or Japanese version;
/// where that isn't known, both of the first two, ANSI first.
fn key_map(map: &KeyMap, standard: KeyStandard) -> Map {
    let key = |&(name, cells): &(&'static str, &[Cell])| Key {
        name,
        cells: cells.to_vec(),
    };
    let mut keys: Vec<Key> = map
        .runs
        .iter()
        .flat_map(|&(row, first, names)| {
            names
                .iter()
                .zip(first..)
                .map(move |(&name, col)| Key::at(name, row, col))
        })
        .chain(map.wide.iter().map(key))
        .collect();
    let (version, other) = match (standard, map.japanese) {
        (KeyStandard::Ansi, _) => (map.ansi, &[][..]),
        (KeyStandard::Iso, _) => (map.iso, &[][..]),
        (KeyStandard::Japanese, Some(japanese)) => (japanese, &[][..]),
        _ => (map.ansi, map.iso),
    };
    for k in version.iter().map(key) {
        put(&mut keys, k);
    }
    for mut k in other.iter().map(key) {
        k.cells.retain(|c| !keys.iter().any(|k| k.cells.contains(c)));
        if !k.cells.is_empty() && !keys.iter().any(|o| o.name == k.name) {
            keys.push(k);
        }
    }
    let strips = map
        .strip
        .iter()
        .map(|&(name, row, n)| strip(name, row, 0..=n - 1))
        .collect();
    assemble(map.rows, map.cols, keys, strips)
}

/// A keyboard's map: the keys as one matrix zone (each LED drawn at its first
/// cell), then its strips.
fn assemble(rows: u8, cols: u8, mut keys: Vec<Key>, strips: Vec<Strip>) -> Map {
    keys.sort_by_key(|k| k.cells[0]);
    let key_rows = keys.iter().map(|k| k.cells[0].0 + 1).max().unwrap_or(0);
    let width = cols as usize;
    let mut cells_map = vec![None; key_rows as usize * width];
    for (i, k) in keys.iter().enumerate() {
        let (r, c) = k.cells[0];
        cells_map[r as usize * width + c as usize] = Some(i as u16);
    }
    let mut zone = ZoneInfo::new(
        "Keys",
        keys.len(),
        ZoneLayout::Matrix {
            width: u16::from(cols),
            height: u16::from(key_rows),
            map: cells_map,
        },
    );
    zone.led_names = keys.iter().map(|k| k.name.to_string()).collect();
    let mut zones = vec![zone];
    let mut cells: Vec<Vec<Cell>> = keys.into_iter().map(|k| k.cells).collect();
    for s in strips {
        zones.push(ZoneInfo::new(s.name, s.cells.len(), ZoneLayout::Linear));
        cells.extend(s.cells.into_iter().map(|c| vec![c]));
    }
    Map {
        rows,
        cols,
        zones,
        cells,
    }
}

/// A plain matrix: every cell an LED, row by row, without names.
fn plain(rows: u8, cols: u8) -> Map {
    let n = rows as usize * cols as usize;
    let zone = ZoneInfo::new(
        "Keys",
        n,
        ZoneLayout::Matrix {
            width: u16::from(cols),
            height: u16::from(rows),
            map: (0..n).map(|i| Some(i as u16)).collect(),
        },
    );
    let cells = (0..rows)
        .flat_map(|r| (0..cols).map(move |c| vec![(r, c)]))
        .collect();
    Map {
        rows,
        cols,
        zones: vec![zone],
        cells,
    }
}

/// One row of parts in column order.
fn row(parts: &[Part], shape: Shape) -> Map {
    let total = count(parts);
    // The columns of parts without a name have no LED.
    let mut cells = Vec::new();
    let mut col = 0;
    for p in parts {
        if !p.name.is_empty() {
            cells.extend((col..col + p.count).map(|c| vec![(0, c)]));
        }
        col += p.count;
    }
    let zones = match shape {
        Shape::Parts => parts
            .iter()
            .filter(|p| !p.name.is_empty())
            .map(|p| {
                if p.count == 1 {
                    let mut z = ZoneInfo::new(p.name, 1, ZoneLayout::Single);
                    z.led_names = vec![p.name.to_string()];
                    z
                } else {
                    ZoneInfo::new(p.name, p.count as usize, ZoneLayout::Linear)
                }
            })
            .collect(),
        Shape::Ring => vec![ZoneInfo::new(
            parts[0].name,
            total as usize,
            ZoneLayout::Ring,
        )],
        Shape::BaseStation => vec![ZoneInfo::new(
            parts[0].name,
            total as usize,
            ZoneLayout::Points {
                points: base_station_points(),
            },
        )],
    };
    Map {
        rows: 1,
        cols: total,
        zones,
        cells,
    }
}

/// The Base Station Chroma's 15 LEDs as Polychromatic draws them from the front
/// (section 9.5): 0 to 5 down the left, 6 to 9 along the bottom from left to right,
/// 10 to 14 up the right.
fn base_station_points() -> Vec<[f32; 2]> {
    let left = (0..6).map(|i| [0.0, i as f32 / 5.0]);
    let bottom = (0..4).map(|i| [(i + 1) as f32 / 5.0, 1.0]);
    let right = (0..5).map(|i| [1.0, 1.0 - i as f32 / 4.0]);
    left.chain(bottom).chain(right).collect()
}

/// The ARGB controller: a zone per channel that has LEDs, channel `n` in row `n`.
fn argb_channels(sizes: &[u8; ARGB_CHANNELS]) -> Map {
    let mut zones = Vec::new();
    let mut cells = Vec::new();
    for (ch, &n) in sizes.iter().enumerate().filter(|(_, n)| **n > 0) {
        zones.push(ZoneInfo::new(
            format!("Channel {}", ch + 1),
            n as usize,
            ZoneLayout::Linear,
        ));
        cells.extend((0..n).map(|i| vec![(ch as u8, i)]));
    }
    Map {
        rows: ARGB_CHANNELS as u8,
        cols: ARGB_MAX_LEDS as u8,
        zones,
        cells,
    }
}

/// The laptops' 6 × 16 keyboard (razer-2.md 9.1): the keys every model shares.
/// The names are the desktop grid's, so the same key gets the same colour.
fn laptop_keys(standard: KeyStandard) -> Vec<Key> {
    let mut keys = vec![Key::at("Esc", 0, 1)];
    let f_keys = [
        "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12",
    ];
    keys.extend(f_keys.iter().zip(2..).map(|(&n, c)| Key::at(n, 0, c)));
    let digits = ["`", "1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "-", "="];
    keys.extend(digits.iter().zip(1..).map(|(&n, c)| Key::at(n, 1, c)));
    keys.push(Key::at("Backspace", 1, 15));
    let top = ["Tab", "Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P", "[", "]"];
    keys.extend(top.iter().zip(1..).map(|(&n, c)| Key::at(n, 2, c)));
    let home = ["Caps Lock", "A", "S", "D", "F", "G", "H", "J", "K", "L", ";", "'"];
    keys.extend(home.iter().zip(1..).map(|(&n, c)| Key::at(n, 3, c)));
    keys.push(Key::at("Enter", 3, 15));
    keys.push(Key::at("Left Shift", 4, 1));
    let bottom = ["Z", "X", "C", "V", "B", "N", "M", ",", ".", "/"];
    keys.extend(bottom.iter().zip(3..).map(|(&n, c)| Key::at(n, 4, c)));
    keys.push(Key::at("Right Shift", 4, 15));
    for (name, col) in [
        ("Left Ctrl", 1),
        ("Fn", 2),
        ("Left Win", 3),
        ("Left Alt", 5),
        ("Right Alt", 9),
        ("Right Ctrl", 11),
        ("Left", 12),
        ("Up", 13),
        ("Right", 14),
        ("Down", 15),
    ] {
        keys.push(Key::at(name, 5, col));
    }
    // ANSI: backslash above Enter. ISO: the key left of Enter and the one right of
    // left Shift, nothing at (2,15). Unknown: all three, as on the desktop boards.
    if standard != KeyStandard::Iso {
        keys.push(Key::at("\\", 2, 15));
    }
    if standard != KeyStandard::Ansi {
        keys.push(Key::at("#", 3, 13));
        keys.push(Key::at("\\ (ISO)", 4, 2));
    }
    keys
}

fn laptop(l: Laptop, standard: KeyStandard) -> Map {
    if l == Laptop::BladePro2017 {
        return blade_pro_2017();
    }
    let mut keys = laptop_keys(standard);
    let mut top = |a: &'static str, b: &'static str| {
        keys.push(Key::at(a, 0, 14));
        keys.push(Key::at(b, 0, 15));
    };
    match l {
        Laptop::Blade14
        | Laptop::Blade14Space
        | Laptop::Blade15Advanced2022
        | Laptop::Blade16
        | Laptop::Blade16Second => top("Delete", "Power"),
        Laptop::Blade17Pro2021
        | Laptop::Blade15Advanced2021
        | Laptop::Blade15Of2018
        | Laptop::BladePro2019 => top("Insert", "Delete"),
        Laptop::Blade | Laptop::BladePro2017 => {}
    }
    let right_fn = |keys: &mut Vec<Key>, col: u8| keys.push(Key::at("Right Fn", 5, col));
    match l {
        Laptop::Blade14Space => keys.push(Key::at("Space", 5, 7)),
        Laptop::Blade17Pro2021 | Laptop::Blade16 => right_fn(&mut keys, 10),
        Laptop::Blade15Advanced2021 => {
            right_fn(&mut keys, 10);
            keys.push(Key::at("Space", 5, 8));
            place(&mut keys, "\\", &[(2, 14)]);
            place(&mut keys, "Enter", &[(3, 14)]);
            place(&mut keys, "Right Shift", &[(4, 14), (4, 15)]);
        }
        Laptop::Blade15Advanced2022 => {
            right_fn(&mut keys, 10);
            place(&mut keys, "Right Shift", &[(4, 14), (4, 15)]);
        }
        Laptop::Blade15Of2018 => {
            place(&mut keys, "Up", &[(4, 13)]);
            place(&mut keys, "Down", &[(5, 13)]);
            place(&mut keys, "Right", &[(5, 14)]);
            right_fn(&mut keys, 15);
        }
        Laptop::BladePro2019 => {
            place(&mut keys, "Up", &[(4, 13)]);
            place(&mut keys, "Down", &[(5, 14)]);
            place(&mut keys, "Right", &[(5, 15)]);
            place(&mut keys, "Left Alt", &[(5, 4)]);
            right_fn(&mut keys, 10);
        }
        Laptop::Blade16Second => {
            keys.push(Key::at("Space", 5, 6));
            keys.push(Key::at("Special", 5, 10));
            if standard == KeyStandard::Iso {
                place(&mut keys, "Enter", &[(2, 14)]);
            } else if standard != KeyStandard::Ansi {
                place(&mut keys, "Enter", &[(3, 15), (2, 14)]);
            }
        }
        Laptop::Blade | Laptop::Blade14 | Laptop::BladePro2017 => {}
    }
    let (rows, cols) = l.size();
    assemble(rows, cols, keys, Vec::new())
}

/// The Blade Pro (2017), 6 × 25 (razer-2.md 9.3): its keys and media keys, and the
/// touchpad's lit frame right of them, a strip of its own from the top left
/// clockwise. Only the US layout is described.
fn blade_pro_2017() -> Map {
    let mut keys = vec![Key::at("Esc", 0, 2)];
    let f_keys = [
        "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12",
    ];
    keys.extend(f_keys.iter().zip(3..).map(|(&n, c)| Key::at(n, 0, c)));
    for (name, col) in [
        ("Insert", 15),
        ("Delete", 17),
        ("Previous", 19),
        ("Next", 20),
        ("Volume", 21),
        ("Play/Pause", 23),
        ("Mute", 24),
    ] {
        keys.push(Key::at(name, 0, col));
    }
    let digits = ["`", "1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "-", "="];
    keys.extend(digits.iter().zip(2..).map(|(&n, c)| Key::at(n, 1, c)));
    keys.push(Key::at("Backspace", 1, 15));
    keys.push(Key::at("Tab", 2, 2));
    let top = ["Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P", "[", "]"];
    keys.extend(top.iter().zip(4..).map(|(&n, c)| Key::at(n, 2, c)));
    keys.push(Key::at("\\", 2, 17));
    keys.push(Key::at("Caps Lock", 3, 1));
    let home = ["A", "S", "D", "F", "G", "H", "J", "K", "L", ";", "'"];
    keys.extend(home.iter().zip(4..).map(|(&n, c)| Key::at(n, 3, c)));
    keys.push(Key::at("Enter", 3, 18));
    keys.push(Key::at("Left Shift", 4, 0));
    let bottom = ["Z", "X", "C", "V", "B", "N", "M", ",", ".", "/", "Up"];
    keys.extend(bottom.iter().zip(4..).map(|(&n, c)| Key::at(n, 4, c)));
    keys.push(Key::at("Right Shift", 4, 18));
    for (name, col) in [
        ("Left Ctrl", 0),
        ("Fn", 2),
        ("Left Win", 3),
        ("Left Alt", 5),
        ("Space", 7),
        ("Right Alt", 10),
        ("Right Ctrl", 12),
        ("Left", 13),
        ("Down", 14),
        ("Right", 15),
        ("Right Fn", 16),
    ] {
        keys.push(Key::at(name, 5, col));
    }
    let mut frame: Vec<Cell> = (19..=24).map(|c| (1, c)).collect();
    frame.extend((2..=4).map(|r| (r, 24)));
    frame.extend((19..=24).rev().map(|c| (5, c)));
    frame.extend((2..=4).rev().map(|r| (r, 19)));
    let strips = vec![Strip {
        name: "Touchpad",
        cells: frame,
    }];
    assemble(6, 25, keys, strips)
}

/// Rows of equal length, one linear zone per row, named in row order.
fn named_rows(names: &[&'static str], cols: u8) -> Map {
    let zones = names
        .iter()
        .map(|&n| ZoneInfo::new(n, cols as usize, ZoneLayout::Linear))
        .collect();
    let cells = (0..names.len() as u8)
        .flat_map(|r| (0..cols).map(move |c| vec![(r, c)]))
        .collect();
    Map {
        rows: names.len() as u8,
        cols,
        zones,
        cells,
    }
}

/// One row whose parts are lit as one LED each.
fn whole(parts: &[Part]) -> Map {
    let mut first = 0;
    let cells = parts
        .iter()
        .map(|p| {
            let cols = first..first + p.count;
            first = cols.end;
            cols.map(|c| (0, c)).collect()
        })
        .collect();
    let zones = parts
        .iter()
        .map(|p| ZoneInfo::new(p.name, 1, ZoneLayout::Single))
        .collect();
    Map {
        rows: 1,
        cols: count(parts),
        zones,
        cells,
    }
}

/// One line through every row, shown from left to right: the last cell first.
fn right_to_left(name: &'static str, rows: u8, cols: u8) -> Map {
    let mut cells: Vec<Vec<Cell>> = (0..rows)
        .flat_map(|r| (0..cols).map(move |c| vec![(r, c)]))
        .collect();
    cells.reverse();
    Map {
        rows,
        cols,
        zones: vec![ZoneInfo::new(name, cells.len(), ZoneLayout::Linear)],
        cells,
    }
}

/// The Seiren Emote (razer-2.md 9.6): the 64 colours of its 4 × 16 frame are one
/// 8 × 8 picture in reading order, so picture row p, column q is frame row p / 2,
/// column (p mod 2) × 8 + q. Which corner is the top left on the microphone isn't
/// described (question 15): the picture is drawn as the frame reads.
fn picture() -> Map {
    let side = PICTURE_SIDE;
    let n = side as usize * side as usize;
    let zone = ZoneInfo::new(
        "Picture",
        n,
        ZoneLayout::Matrix {
            width: u16::from(side),
            height: u16::from(side),
            map: (0..n).map(|i| Some(i as u16)).collect(),
        },
    );
    let cells = (0..side)
        .flat_map(|p| (0..side).map(move |q| vec![(p / 2, (p % 2) * side + q)]))
        .collect();
    Map {
        rows: PICTURE_ROWS,
        cols: PICTURE_COLS,
        zones: vec![zone],
        cells,
    }
}
