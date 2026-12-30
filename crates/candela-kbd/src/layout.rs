//! What a layout file says, as it stands in the file. A [`Layout`] only comes from
//! [`crate::read`] or [`crate::sample`] and only changes through [`crate::moves`] and
//! [`Layout::accents_at_once`], so what was read is written back as it was, but for the
//! keys that changed.

/// A character table's value for "types nothing".
pub(crate) const NOTHING: u16 = 0xF000;
/// A character table's value for "an accent that waits for the next letter": the row after
/// this one ([`ACCENT_ROW`]) says which.
pub(crate) const DEAD: u16 = 0xF001;
/// A character table's value for "several characters", found in [`Ligatures`].
pub(crate) const LIGATURE: u16 = 0xF002;
/// The key of the row that holds the accents of the row before it.
pub(crate) const ACCENT_ROW: u8 = 0xFF;
/// [`Layout::columns`]' value for modifiers that have no column.
pub(crate) const NO_COLUMN: u8 = 0x0F;
/// The key of a place that has none.
pub(crate) const NO_KEY: u8 = 0xFF;
/// [`Layout::flags`]: the right Alt key is AltGr (Ctrl+Alt).
pub(crate) const FLAG_ALTGR: u32 = 1;

/// A keyboard layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    /// The keys that are modifiers, each with its bit: Shift 1, Ctrl 2, Alt 4, and
    /// further ones a layout has of its own.
    pub(crate) modifiers: Vec<(u8, u8)>,
    /// For each sum of modifier bits, the column of the character tables it types
    /// from, or [`NO_COLUMN`].
    pub(crate) columns: Vec<u8>,
    pub(crate) characters: Vec<CharTable>,
    /// What an accent and a letter make together.
    pub(crate) accents: Option<Vec<Accent>>,
    /// The keys' names, by scan code (`Shift`, `Num Lock`).
    pub(crate) names: Option<Vec<KeyName>>,
    pub(crate) extended_names: Option<Vec<KeyName>>,
    /// The accents' names, each starting with the accent.
    pub(crate) accent_names: Option<Vec<Vec<u16>>>,
    /// The key at each place, by scan code: the virtual-key code in the low byte, what
    /// Windows wants to know about it in the high one.
    pub(crate) keys: Vec<u16>,
    /// The keys that send `E0` or `E1` first (the arrows, Pause): scan code and key.
    pub(crate) extended_e0: Vec<(u8, u16)>,
    pub(crate) extended_e1: Vec<(u8, u16)>,
    pub(crate) flags: u32,
    pub(crate) ligatures: Option<Ligatures>,
    pub(crate) kind: u32,
    pub(crate) subkind: u32,
}

/// Rows of characters with the same number of columns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CharTable {
    pub columns: u8,
    /// Bytes per row in the file: two, and two for each column.
    pub row_size: u8,
    pub rows: Vec<CharRow>,
}

/// What one key types, a character for each column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CharRow {
    pub key: u8,
    /// How Caps Lock acts on it.
    pub attributes: u8,
    pub characters: Vec<u16>,
}

/// An accent, the letter after it, and what they become.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Accent {
    /// The accent in the high half, the letter in the low one.
    pub both: u32,
    pub made: u16,
    pub flags: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct KeyName {
    pub scan: u8,
    pub name: Vec<u16>,
}

/// Keys that type several characters at once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Ligatures {
    /// The most characters one of them types.
    pub most: u8,
    /// Bytes per row in the file.
    pub row_size: u8,
    pub rows: Vec<Ligature>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Ligature {
    pub key: u8,
    pub column: u16,
    pub characters: Vec<u16>,
}

impl Layout {
    /// The virtual-key code of the key at a place, or `None` when there is none.
    pub fn key_at(&self, scan: u8) -> Option<u8> {
        let key = (*self.keys.get(usize::from(scan))? & 0xFF) as u8;
        (key != 0 && key != NO_KEY).then_some(key)
    }

    /// Whether the right Alt key is AltGr here.
    pub fn has_altgr(&self) -> bool {
        self.flags & FLAG_ALTGR != 0
    }
}
