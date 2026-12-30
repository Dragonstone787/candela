//! The Stream Decks this driver opens and where their keys are (sections 2, 4.7 and 9
//! of the description). Positions are in pixels of the upright screen.

/// A rectangle of the upright screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

const fn area(x: u32, y: u32, w: u32, h: u32) -> Area {
    Area { x, y, w, h }
}

/// The generations of the protocol.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Generation {
    /// The first Stream Deck, of 2017: BMP pictures in two long reports, the keys
    /// numbered from the right (part 4.7).
    Original,
    /// The 6-key family: BMP pictures.
    One,
    /// Every other deck: JPEG pictures.
    Two,
}

/// How a piece of the picture is turned before it is sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    Upright,
    Half,
    /// A quarter turn counter-clockwise.
    QuarterLeft,
}

impl Turn {
    /// In degrees clockwise, as [`crate::Frame::rotated`] takes it.
    pub fn degrees(self) -> u16 {
        match self {
            Turn::Upright => 0,
            Turn::Half => 180,
            Turn::QuarterLeft => 270,
        }
    }
}

/// What a deck shows besides its keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Extra {
    Nothing,
    /// The touch strip, and the width and height its picture's header names.
    Strip {
        area: Area,
        named: (u16, u16),
    },
    /// The Neo's info bar, and its two touch points, which take one colour each.
    InfoBar {
        area: Area,
        points: [Area; 2],
    },
}

/// One family of decks.
#[derive(Debug, PartialEq, Eq)]
pub struct Model {
    pub generation: Generation,
    pub panel: (u32, u32),
    /// The side of a key's square picture.
    pub key: u32,
    /// Where the columns and rows of keys start.
    pub columns: &'static [u32],
    pub rows: &'static [u32],
    pub turn: Turn,
    pub extra: Extra,
}

impl Model {
    pub fn keys(&self) -> usize {
        self.columns.len() * self.rows.len()
    }

    /// The number key `index` (row by row from the top left) has in pictures: the
    /// same, but on the first model, which counts each row from the right (part 4.7).
    pub fn wire_key(&self, index: usize) -> usize {
        let n = self.columns.len();
        match self.generation {
            Generation::Original => index / n * n + (n - 1 - index % n),
            Generation::One | Generation::Two => index,
        }
    }

    /// Where key `index` is: row by row from the top left.
    pub fn key_area(&self, index: usize) -> Area {
        let n = self.columns.len();
        area(
            self.columns[index % n],
            self.rows[index / n],
            self.key,
            self.key,
        )
    }
}

static FIFTEEN: Model = Model {
    generation: Generation::Two,
    panel: (480, 272),
    key: 72,
    columns: &[11, 108, 205, 302, 399],
    rows: &[5, 102, 199],
    turn: Turn::Half,
    extra: Extra::Nothing,
};

/// The first model of 2017: its keys' positions aren't in the description; those of
/// the 15-key decks after it, of the same size, are taken (open question 17).
static ORIGINAL: Model = Model {
    generation: Generation::Original,
    panel: (480, 272),
    key: 72,
    columns: &[11, 108, 205, 302, 399],
    rows: &[5, 102, 199],
    // The BMP's own pixel order turns the picture (`messages::original_bmp`).
    turn: Turn::Upright,
    extra: Extra::Nothing,
};

static THIRTY_TWO: Model = Model {
    generation: Generation::Two,
    panel: (1024, 600),
    key: 96,
    columns: &[14, 142, 270, 399, 527, 655, 784, 912],
    rows: &[47, 182, 317, 452],
    turn: Turn::Half,
    extra: Extra::Nothing,
};

static SIX: Model = Model {
    generation: Generation::One,
    panel: (320, 240),
    key: 80,
    columns: &[14, 122, 229],
    rows: &[26, 134],
    // The BMP's own pixel order turns the picture (`messages::bmp`).
    turn: Turn::Upright,
    extra: Extra::Nothing,
};

static NEO: Model = Model {
    generation: Generation::Two,
    panel: (480, 320),
    key: 96,
    columns: &[3, 129, 255, 381],
    rows: &[9, 135],
    turn: Turn::Half,
    extra: Extra::InfoBar {
        area: area(116, 262, 248, 58),
        points: [area(3, 283, 96, 16), area(381, 283, 96, 16)],
    },
};

static PLUS: Model = Model {
    generation: Generation::Two,
    panel: (800, 480),
    key: 120,
    columns: &[13, 232, 451, 670],
    rows: &[12, 172],
    turn: Turn::Upright,
    extra: Extra::Strip {
        area: area(0, 380, 800, 100),
        named: (800, 100),
    },
};

static PLUS_XL: Model = Model {
    generation: Generation::Two,
    panel: (1280, 800),
    key: 112,
    columns: &[11, 154, 298, 441, 585, 728, 872, 1015, 1159],
    rows: &[32, 176, 318, 462],
    turn: Turn::QuarterLeft,
    extra: Extra::Strip {
        area: area(40, 674, 1200, 100),
        // Elgato's order, the upright strip's; other programs name (100, 1200).
        // Open question 1: to be checked on hardware, and changed only here.
        named: (1200, 100),
    },
};

/// The family of the deck with this product id, if this driver opens it.
pub fn model(pid: u16) -> Option<&'static Model> {
    Some(match pid {
        0x0060 => &ORIGINAL,
        0x006D | 0x0080 | 0x00A5 | 0x00B9 | 0x00E4 => &FIFTEEN,
        0x006C | 0x008F | 0x00BA => &THIRTY_TWO,
        0x0063 | 0x0090 | 0x00B3 | 0x00B8 => &SIX,
        0x009A => &NEO,
        0x0084 => &PLUS,
        0x00C6 => &PLUS_XL,
        _ => return None,
    })
}
