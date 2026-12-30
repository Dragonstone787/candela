//! Reading a layout file. Everything it points to is checked against the file, so a
//! damaged one gives a [`Problem`] and nothing else.
//!
//! The tables start with fifteen fields (`KBDTABLES` in Microsoft's `kbd.h`):
//!
//! | at | what | in the [`Layout`] |
//! |---|---|---|
//! | 0 | the modifiers | `modifiers`, `columns` |
//! | 8 | what the keys type | `characters` |
//! | 16 | accent and letter together | `accents` |
//! | 24, 32, 40 | names of keys, of extended keys, of accents | `names` … |
//! | 48, 56 | the key at each place, and how many places | `keys` |
//! | 64, 72 | the same for scan codes after `E0` and `E1` | `extended_e0`, `extended_e1` |
//! | 80 | flags: AltGr, how Caps Lock is released | `flags` |
//! | 84, 85, 88 | keys that type several characters | `ligatures` |
//! | 96, 100 | the kind of keyboard | `kind`, `subkind` |

use crate::layout::{Accent, CharRow, CharTable, KeyName, Layout, Ligature, Ligatures};
use crate::pe::Image;
use std::fmt;

/// Bytes of the tables' first part.
pub(crate) const TABLES_LEN: usize = 104;

/// Why a layout file can't be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// It is damaged, or something else than a layout.
    Broken(&'static str),
    /// It is for another processor (Windows' number for it) than a 64-bit PC's.
    Machine(u16),
    /// It has code of its own (Japanese and Korean keyboards), so its tables alone don't
    /// say what the keys do.
    OwnCode,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Problem::Broken(what) => write!(f, "this layout file can't be read: {what}"),
            Problem::Machine(_) => write!(f, "this layout file is for another processor than a 64-bit PC's"),
            Problem::OwnCode => write!(f, "this layout works with a program of its own, which Candela can't change"),
        }
    }
}

impl std::error::Error for Problem {}

/// Reads a layout file, 64-bit or 32-bit.
pub fn read(file: &[u8]) -> Result<Layout, Problem> {
    let image = Image::parse(file)?;
    let tables = image.tables()?;
    // All of it is there, so what is added to `tables` below stays in range.
    image.bytes(tables, TABLES_LEN)?;
    let r = Reader { image };
    let must = |at: u32| r.image.pointer(tables + at)?.ok_or(Problem::Broken("a table is missing"));

    let (modifiers, columns) = r.modifiers(must(0)?)?;
    let count = r.image.u8(tables + 56)?;
    let keys = must(48)?;
    let keys = (0..u32::from(count)).map(|i| r.image.u16(step(keys, 2 * i)?)).collect::<Result<_, _>>()?;
    let optional = |at: u32| r.image.pointer(tables + at);
    Ok(Layout {
        modifiers,
        columns,
        characters: r.characters(must(8)?)?,
        accents: optional(16)?.map(|at| r.accents(at)).transpose()?,
        names: optional(24)?.map(|at| r.names(at)).transpose()?,
        extended_names: optional(32)?.map(|at| r.names(at)).transpose()?,
        accent_names: optional(40)?.map(|at| r.accent_names(at)).transpose()?,
        keys,
        extended_e0: optional(64)?.map_or(Ok(Vec::new()), |at| r.extended(at))?,
        extended_e1: optional(72)?.map_or(Ok(Vec::new()), |at| r.extended(at))?,
        flags: r.image.u32(tables + 80)?,
        ligatures: match optional(88)? {
            Some(at) => Some(r.ligatures(at, r.image.u8(tables + 84)?, r.image.u8(tables + 85)?)?),
            None => None,
        },
        kind: r.image.u32(tables + 96)?,
        subkind: r.image.u32(tables + 100)?,
    })
}

/// An address further on. The end of the address range is an error like any other.
fn step(address: u32, by: u32) -> Result<u32, Problem> {
    address.checked_add(by).ok_or(Problem::Broken("a pointer leads out of the file"))
}

struct Reader<'a> {
    image: Image<'a>,
}

/// The modifier keys, each with its bit.
type Modifiers = Vec<(u8, u8)>;

impl Reader<'_> {
    /// The modifier keys, and which column each sum of their bits types from.
    fn modifiers(&self, at: u32) -> Result<(Modifiers, Vec<u8>), Problem> {
        let mut pair = self.image.pointer(at)?.ok_or(Problem::Broken("a table is missing"))?;
        let mut modifiers = Vec::new();
        loop {
            let key = self.image.u8(pair)?;
            if key == 0 {
                break;
            }
            modifiers.push((key, self.image.u8(step(pair, 1)?)?));
            pair = step(pair, 2)?;
        }
        let last = self.image.u16(step(at, 8)?)?;
        let columns = self.image.bytes(step(at, 10)?, usize::from(last) + 1)?.to_vec();
        Ok((modifiers, columns))
    }

    fn characters(&self, mut at: u32) -> Result<Vec<CharTable>, Problem> {
        let mut out = Vec::new();
        while let Some(mut row) = self.image.pointer(at)? {
            let columns = self.image.u8(step(at, 8)?)?;
            let row_size = self.image.u8(step(at, 9)?)?;
            if columns == 0 || usize::from(row_size) < 2 + 2 * usize::from(columns) {
                return Err(Problem::Broken("a character table has no room for its characters"));
            }
            let mut rows = Vec::new();
            loop {
                let key = self.image.u8(row)?;
                if key == 0 {
                    break;
                }
                let bytes = self.image.bytes(row, usize::from(row_size))?;
                let characters = bytes[2..].chunks_exact(2).take(usize::from(columns));
                let characters = characters.map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                rows.push(CharRow { key, attributes: bytes[1], characters });
                row = step(row, u32::from(row_size))?;
            }
            out.push(CharTable { columns, row_size, rows });
            // No real layout has a dozen; a damaged one could have thousands that all lead
            // to the same place.
            if out.len() > 64 {
                return Err(Problem::Broken("it has too many character tables"));
            }
            at = step(at, 16)?;
        }
        Ok(out)
    }

    fn accents(&self, mut at: u32) -> Result<Vec<Accent>, Problem> {
        let mut out = Vec::new();
        loop {
            let both = self.image.u32(at)?;
            if both == 0 {
                return Ok(out);
            }
            out.push(Accent { both, made: self.image.u16(step(at, 4)?)?, flags: self.image.u16(step(at, 6)?)? });
            at = step(at, 8)?;
        }
    }

    fn names(&self, mut at: u32) -> Result<Vec<KeyName>, Problem> {
        let mut out = Vec::new();
        loop {
            let scan = self.image.u8(at)?;
            if scan == 0 {
                return Ok(out);
            }
            let name = self.image.pointer(step(at, 8)?)?.ok_or(Problem::Broken("a key has no name"))?;
            out.push(KeyName { scan, name: self.text(name)? });
            at = step(at, 16)?;
        }
    }

    fn accent_names(&self, mut at: u32) -> Result<Vec<Vec<u16>>, Problem> {
        let mut out = Vec::new();
        while let Some(name) = self.image.pointer(at)? {
            out.push(self.text(name)?);
            at = step(at, 8)?;
        }
        Ok(out)
    }

    fn extended(&self, mut at: u32) -> Result<Vec<(u8, u16)>, Problem> {
        let mut out = Vec::new();
        loop {
            let scan = self.image.u8(at)?;
            if scan == 0 {
                return Ok(out);
            }
            out.push((scan, self.image.u16(step(at, 2)?)?));
            at = step(at, 4)?;
        }
    }

    fn ligatures(&self, mut at: u32, most: u8, row_size: u8) -> Result<Ligatures, Problem> {
        if most == 0 || usize::from(row_size) < 4 + 2 * usize::from(most) {
            return Err(Problem::Broken("a character table has no room for its characters"));
        }
        let mut rows = Vec::new();
        loop {
            let key = self.image.u8(at)?;
            if key == 0 {
                return Ok(Ligatures { most, row_size, rows });
            }
            let bytes = self.image.bytes(at, usize::from(row_size))?;
            let characters = bytes[4..].chunks_exact(2).take(usize::from(most));
            rows.push(Ligature {
                key,
                column: u16::from_le_bytes([bytes[2], bytes[3]]),
                characters: characters.map(|c| u16::from_le_bytes([c[0], c[1]])).collect(),
            });
            at = step(at, u32::from(row_size))?;
        }
    }

    fn text(&self, mut at: u32) -> Result<Vec<u16>, Problem> {
        let mut out = Vec::new();
        loop {
            let unit = self.image.u16(at)?;
            if unit == 0 {
                return Ok(out);
            }
            out.push(unit);
            at = step(at, 2)?;
        }
    }
}
