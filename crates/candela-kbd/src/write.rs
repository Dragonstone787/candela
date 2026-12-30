//! Writing a layout file. Windows wants two: a 64-bit one in `System32`, and a 32-bit one
//! in `SysWOW64` for 32-bit programs that load a layout themselves. Both hold the same
//! tables (see [`crate::read`] for what is where).
//!
//! The same layout and [`About`] always give the same file, byte for byte.

use crate::layout::{KeyName, Layout};
use crate::pe::{self, Data};
use crate::read::TABLES_LEN;

/// Which of the two files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    X64,
    X86,
}

/// What a layout file says about itself, in its properties in Explorer.
#[derive(Clone, Copy, Debug)]
pub struct About<'a> {
    /// The file's own name (`cdl2f9kq.dll`).
    pub file: &'a str,
    /// The layout's name.
    pub title: &'a str,
    /// The version of Candela that made it.
    pub version: [u16; 4],
}

/// The layout as a file.
pub fn write(layout: &Layout, about: &About, target: Target) -> Vec<u8> {
    let mut data = Data::default();
    let tables = data.reserve(TABLES_LEN, 8);

    let at = modifiers(&mut data, layout);
    data.point(tables, at);
    let at = characters(&mut data, layout);
    data.point(tables + 8, at);
    if let Some(accents) = &layout.accents {
        let at = data.reserve(8 * (accents.len() + 1), 4);
        for (i, a) in accents.iter().enumerate() {
            data.put(at + 8 * i, &a.both.to_le_bytes());
            data.put_words(at + 8 * i + 4, &[a.made, a.flags]);
        }
        data.point(tables + 16, at);
    }
    for (field, names) in [(24, &layout.names), (32, &layout.extended_names)] {
        if let Some(list) = names {
            let at = key_names(&mut data, list);
            data.point(tables + field, at);
        }
    }
    if let Some(list) = &layout.accent_names {
        let at = data.reserve(8 * (list.len() + 1), 8);
        for (i, name) in list.iter().enumerate() {
            let text = data.text(name);
            data.point(at + 8 * i, text);
        }
        data.point(tables + 40, at);
    }

    let at = data.reserve(2 * layout.keys.len(), 2);
    data.put_words(at, &layout.keys);
    data.point(tables + 48, at);
    data.put(tables + 56, &[layout.keys.len() as u8]);
    for (field, keys) in [(64, &layout.extended_e0), (72, &layout.extended_e1)] {
        let at = data.reserve(4 * (keys.len() + 1), 2);
        for (i, (scan, key)) in keys.iter().enumerate() {
            data.put(at + 4 * i, &[*scan]);
            data.put_words(at + 4 * i + 2, &[*key]);
        }
        data.point(tables + field, at);
    }

    data.put(tables + 80, &layout.flags.to_le_bytes());
    if let Some(l) = &layout.ligatures {
        let size = usize::from(l.row_size);
        let at = data.reserve(size * (l.rows.len() + 1), 2);
        for (i, row) in l.rows.iter().enumerate() {
            data.put(at + size * i, &[row.key]);
            data.put_words(at + size * i + 2, &[row.column]);
            data.put_words(at + size * i + 4, &row.characters);
        }
        data.put(tables + 84, &[l.most, l.row_size]);
        data.point(tables + 88, at);
    }
    data.put(tables + 96, &layout.kind.to_le_bytes());
    data.put(tables + 100, &layout.subkind.to_le_bytes());

    pe::build(data, about, target)
}

fn modifiers(data: &mut Data, layout: &Layout) -> usize {
    let at = data.reserve(10 + layout.columns.len(), 8);
    let pairs = data.reserve(2 * (layout.modifiers.len() + 1), 2);
    for (i, (key, bits)) in layout.modifiers.iter().enumerate() {
        data.put(pairs + 2 * i, &[*key, *bits]);
    }
    data.point(at, pairs);
    // The highest sum of modifiers there is a column for: one less than their number.
    data.put_words(at + 8, &[layout.columns.len().saturating_sub(1) as u16]);
    data.put(at + 10, &layout.columns);
    at
}

fn characters(data: &mut Data, layout: &Layout) -> usize {
    let at = data.reserve(16 * (layout.characters.len() + 1), 8);
    for (i, table) in layout.characters.iter().enumerate() {
        let size = usize::from(table.row_size);
        let rows = data.reserve(size * (table.rows.len() + 1), 2);
        for (j, row) in table.rows.iter().enumerate() {
            data.put(rows + size * j, &[row.key, row.attributes]);
            data.put_words(rows + size * j + 2, &row.characters);
        }
        data.point(at + 16 * i, rows);
        data.put(at + 16 * i + 8, &[table.columns, table.row_size]);
    }
    at
}

fn key_names(data: &mut Data, names: &[KeyName]) -> usize {
    let at = data.reserve(16 * (names.len() + 1), 8);
    for (i, n) in names.iter().enumerate() {
        let text = data.text(&n.name);
        data.put(at + 16 * i, &[n.scan]);
        data.point(at + 16 * i + 8, text);
    }
    at
}
