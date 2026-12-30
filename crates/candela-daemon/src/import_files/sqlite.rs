//! A small read-only reader of SQLite files, for the databases other programs
//! keep their settings in: G HUB's `settings.db` (lighting-profile-import.md
//! 3.3 and 10) and SteelSeries Sonar's `database.db` (device-settings-import.md
//! 3.4): the rows of one table from the bytes of the database and of its
//! write-ahead log, both read into memory beforehand.
//!
//! Nothing here opens a file, so the programs' live databases are never opened
//! with SQLite (both descriptions' section 11): the daemon reads the database
//! and its `-wal` file with full sharing into private memory (the "private
//! copy" of the descriptions, without a copy on disk to delete), and this
//! reader works on those bytes alone. Nothing is ever written back, so no
//! checkpoint can happen.
//!
//! What it reads: the 100-byte header, table B-trees (interior and leaf
//! pages), records with their overflow pages, the schema table on page 1
//! for a table's root page and column names, and the write-ahead log's
//! committed frames (salts and checksums checked; the newest committed copy
//! of each page wins). Indexes, free pages and anything else are not needed.
//! Every length is checked against the bytes there are; a page reached twice
//! (a loop) is an error.

use std::collections::{BTreeMap, HashSet};

/// What a cell holds.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Value {
    Null,
    Int(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

/// One row: its rowid and its columns in table order.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Row {
    pub rowid: i64,
    pub values: Vec<Value>,
}

/// Whether `bytes` start like an SQLite database (3.3: "SQLite format 3" and a
/// zero byte).
pub(crate) fn is_sqlite(bytes: &[u8]) -> bool {
    bytes.starts_with(b"SQLite format 3\0")
}

/// A database's pages, with the write-ahead log's committed pages over them.
pub(crate) struct Db<'a> {
    main: &'a [u8],
    page_size: usize,
    usable: usize,
    pages: u32,
    wal: BTreeMap<u32, &'a [u8]>,
}

fn be16(b: &[u8], at: usize) -> Result<u16, String> {
    b.get(at..at + 2).map(|s| u16::from_be_bytes([s[0], s[1]])).ok_or_else(cut)
}

fn be32(b: &[u8], at: usize) -> Result<u32, String> {
    b.get(at..at + 4).map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]])).ok_or_else(cut)
}

fn cut() -> String {
    "the database is cut short or damaged".into()
}

/// Reads a varint at `at`: its value and length.
fn varint(b: &[u8], at: usize) -> Result<(u64, usize), String> {
    let mut v: u64 = 0;
    for i in 0..9 {
        let byte = *b.get(at + i).ok_or_else(cut)?;
        if i == 8 {
            return Ok(((v << 8) | u64::from(byte), 9));
        }
        v = (v << 7) | u64::from(byte & 0x7f);
        if byte & 0x80 == 0 {
            return Ok((v, i + 1));
        }
    }
    unreachable!("a varint has at most 9 bytes")
}

impl<'a> Db<'a> {
    /// The database in `main`, with the log `wal` (empty: none).
    pub fn open(main: &'a [u8], wal: &'a [u8]) -> Result<Self, String> {
        if !is_sqlite(main) {
            return Err("not an SQLite database".into());
        }
        let raw = be16(main, 16)?;
        let page_size = if raw == 1 { 65536 } else { usize::from(raw) };
        if page_size < 512 || !page_size.is_power_of_two() {
            return Err("the database’s page size isn’t valid".into());
        }
        let reserved = usize::from(main[20]);
        let usable = page_size.checked_sub(reserved).filter(|u| *u >= 480).ok_or("the database’s page size isn’t valid")?;
        let in_file = u32::try_from(main.len() / page_size).unwrap_or(u32::MAX);
        // The size in the header counts only while the change counter agrees.
        let stated = be32(main, 28)?;
        let pages = if stated != 0 && be32(main, 24)? == be32(main, 92)? { stated.min(in_file) } else { in_file };
        let mut db = Db { main, page_size, usable, pages, wal: BTreeMap::new() };
        if !wal.is_empty() {
            db.apply_wal(wal)?;
        }
        Ok(db)
    }

    /// The log's committed frames (3.3: the newest settings may be there only).
    fn apply_wal(&mut self, wal: &'a [u8]) -> Result<(), String> {
        if wal.len() < 32 {
            return Ok(());
        }
        let magic = be32(wal, 0)?;
        let big = match magic {
            0x377f_0683 => true,
            0x377f_0682 => false,
            _ => return Err("the -wal file isn’t SQLite’s log".into()),
        };
        if be32(wal, 8)? as usize != self.page_size {
            // A log left from a database of another page size: not this one's.
            return Ok(());
        }
        let salt = (be32(wal, 16)?, be32(wal, 20)?);
        let word = |b: &[u8], at: usize| -> u32 {
            let s = [b[at], b[at + 1], b[at + 2], b[at + 3]];
            if big { u32::from_be_bytes(s) } else { u32::from_le_bytes(s) }
        };
        let sum = |mut s: (u32, u32), data: &[u8]| -> (u32, u32) {
            for at in (0..data.len()).step_by(8) {
                s.0 = s.0.wrapping_add(word(data, at)).wrapping_add(s.1);
                s.1 = s.1.wrapping_add(word(data, at + 4)).wrapping_add(s.0);
            }
            s
        };
        let mut check = sum((0, 0), &wal[..24]);
        if check != (be32(wal, 24)?, be32(wal, 28)?) {
            return Ok(());
        }
        let frame = 24 + self.page_size;
        let mut pending: Vec<(u32, &'a [u8])> = Vec::new();
        let mut at = 32;
        while at + frame <= wal.len() {
            let head = &wal[at..at + 24];
            let page = be32(head, 0)?;
            let commit = be32(head, 4)?;
            if (be32(head, 8)?, be32(head, 12)?) != salt || page == 0 {
                break;
            }
            let data = &wal[at + 24..at + frame];
            check = sum(sum(check, &head[..8]), data);
            if check != (be32(head, 16)?, be32(head, 20)?) {
                break;
            }
            pending.push((page, data));
            if commit != 0 {
                for (p, d) in pending.drain(..) {
                    self.wal.insert(p, d);
                }
                self.pages = commit;
            }
            at += frame;
        }
        Ok(())
    }

    /// Page `n` (from 1).
    fn page(&self, n: u32) -> Result<&'a [u8], String> {
        if n == 0 || n > self.pages {
            return Err(format!("the database points at page {n}, which it doesn’t have"));
        }
        if let Some(p) = self.wal.get(&n) {
            return Ok(p);
        }
        let start = (n as usize - 1) * self.page_size;
        self.main.get(start..start + self.page_size).ok_or_else(cut)
    }

    /// Every row of the table at root page `root`, in rowid order.
    fn rows(&self, root: u32) -> Result<Vec<(i64, Vec<u8>)>, String> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let mut stack = vec![root];
        // Children are pushed right to left, so rows come out in order.
        while let Some(n) = stack.pop() {
            if !seen.insert(n) {
                return Err("the database’s pages form a loop".into());
            }
            let page = self.page(n)?;
            let head = if n == 1 { 100 } else { 0 };
            let kind = *page.get(head).ok_or_else(cut)?;
            let cells = usize::from(be16(page, head + 3)?);
            match kind {
                0x0d => {
                    for i in 0..cells {
                        let at = usize::from(be16(page, head + 8 + 2 * i)?);
                        out.push(self.leaf_cell(page, at)?);
                    }
                }
                0x05 => {
                    let mut children = Vec::with_capacity(cells + 1);
                    for i in 0..cells {
                        let at = usize::from(be16(page, head + 12 + 2 * i)?);
                        children.push(be32(page, at)?);
                    }
                    children.push(be32(page, head + 8)?);
                    stack.extend(children.into_iter().rev());
                }
                _ => return Err(format!("page {n} isn’t a table page")),
            }
        }
        Ok(out)
    }

    /// A table leaf cell at `at`: rowid and the whole payload.
    fn leaf_cell(&self, page: &[u8], at: usize) -> Result<(i64, Vec<u8>), String> {
        let (size, a) = varint(page, at)?;
        let (rowid, b) = varint(page, at + a)?;
        let size = usize::try_from(size).map_err(|_| cut())?;
        if size > 256 * 1024 * 1024 {
            return Err("a row is too large".into());
        }
        let start = at + a + b;
        let u = self.usable;
        let x = u - 35;
        if size <= x {
            return Ok((rowid as i64, page.get(start..start + size).ok_or_else(cut)?.to_vec()));
        }
        let m = ((u - 12) * 32 / 255) - 23;
        let k = m + ((size - m) % (u - 4));
        let local = if k <= x { k } else { m };
        let mut payload = Vec::with_capacity(size);
        payload.extend_from_slice(page.get(start..start + local).ok_or_else(cut)?);
        let mut next = be32(page, start + local)?;
        let mut seen = HashSet::new();
        while payload.len() < size {
            if !seen.insert(next) {
                return Err("the database’s overflow pages form a loop".into());
            }
            let p = self.page(next)?;
            let take = (size - payload.len()).min(u - 4);
            payload.extend_from_slice(p.get(4..4 + take).ok_or_else(cut)?);
            next = be32(p, 0)?;
        }
        Ok((rowid as i64, payload))
    }

    /// The rows of table `name` (case-insensitive) with its column names.
    pub fn table(&self, name: &str) -> Result<(Vec<String>, Vec<Row>), String> {
        let schema = self.rows(1)?;
        for (_, payload) in schema {
            let v = record(&payload)?;
            let text = |i: usize| match v.get(i) {
                Some(Value::Text(t)) => t.as_str(),
                _ => "",
            };
            if text(0) != "table" || !text(1).eq_ignore_ascii_case(name) {
                continue;
            }
            let root = match v.get(3) {
                Some(Value::Int(r)) => u32::try_from(*r).map_err(|_| cut())?,
                _ => return Err(format!("the table {name} has no root page")),
            };
            let columns = columns(text(4));
            let rows = self
                .rows(root)?
                .into_iter()
                .map(|(rowid, p)| record(&p).map(|values| Row { rowid, values }))
                .collect::<Result<Vec<_>, _>>()?;
            return Ok((columns, rows));
        }
        Err(format!("the database has no table {name}"))
    }
}

/// A record's values.
fn record(p: &[u8]) -> Result<Vec<Value>, String> {
    let (head, mut at) = varint(p, 0)?;
    let head = usize::try_from(head).map_err(|_| cut())?;
    if head > p.len() {
        return Err(cut());
    }
    let mut types = Vec::new();
    while at < head {
        let (t, n) = varint(p, at)?;
        types.push(t);
        at += n;
    }
    let mut body = head;
    let mut out = Vec::with_capacity(types.len());
    for t in types {
        let int = |len: usize, body: usize| -> Result<i64, String> {
            let b = p.get(body..body + len).ok_or_else(cut)?;
            let mut v: i64 = if b[0] & 0x80 != 0 { -1 } else { 0 };
            for x in b {
                v = (v << 8) | i64::from(*x);
            }
            Ok(v)
        };
        let (v, len) = match t {
            0 => (Value::Null, 0),
            1..=4 => (Value::Int(int(t as usize, body)?), t as usize),
            5 => (Value::Int(int(6, body)?), 6),
            6 => (Value::Int(int(8, body)?), 8),
            7 => (Value::Real(f64::from_bits(int(8, body)? as u64)), 8),
            8 => (Value::Int(0), 0),
            9 => (Value::Int(1), 0),
            10 | 11 => return Err("a record uses a reserved type".into()),
            n => {
                let len = usize::try_from((n - 12) / 2).map_err(|_| cut())?;
                let b = p.get(body..body + len).ok_or_else(cut)?;
                if n % 2 == 0 {
                    (Value::Blob(b.to_vec()), len)
                } else {
                    (Value::Text(String::from_utf8_lossy(b).into_owned()), len)
                }
            }
        };
        out.push(v);
        body += len;
    }
    Ok(out)
}

/// The column names in a `CREATE TABLE` statement, in order.
fn columns(sql: &str) -> Vec<String> {
    let (Some(open), Some(close)) = (sql.find('('), sql.rfind(')')) else {
        return Vec::new();
    };
    let inner = sql.get(open + 1..close).unwrap_or_default();
    let mut parts = Vec::new();
    let (mut depth, mut start) = (0i32, 0usize);
    for (i, c) in inner.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(&inner[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&inner[start..]);
    parts
        .into_iter()
        .filter_map(|p| {
            let word = p.split(|c: char| c.is_whitespace() || c == '(').find(|w| !w.is_empty())?;
            let name = word.trim_matches(|c| matches!(c, '"' | '`' | '[' | ']' | '\''));
            let upper = name.to_ascii_uppercase();
            (!["PRIMARY", "UNIQUE", "CHECK", "FOREIGN", "CONSTRAINT"].contains(&upper.as_str())).then(|| name.to_string())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn varints_and_columns() {
        assert_eq!(varint(&[0x05], 0).unwrap(), (5, 1));
        assert_eq!(varint(&[0x81, 0x00], 0).unwrap(), (128, 2));
        assert_eq!(varint(&[0xff; 9], 0).unwrap().1, 9);
        assert!(varint(&[0x81], 0).is_err());
        assert_eq!(
            columns("CREATE TABLE data (_id INTEGER PRIMARY KEY, \"_date_created\" DATETIME DEFAULT (datetime('now')), file BLOB, UNIQUE(_id))"),
            ["_id", "_date_created", "file"]
        );
    }

    #[test]
    fn records_decode_every_type() {
        // Header: size 6, types NULL, int8, text(2), blob(1), 1.
        let p = [6u8, 0, 1, 17, 14, 9, 0xff, b'h', b'i', 7];
        assert_eq!(record(&p).unwrap(), vec![Value::Null, Value::Int(-1), Value::Text("hi".into()), Value::Blob(vec![7]), Value::Int(1)]);
        assert!(record(&[6u8, 0, 1, 17, 14, 9, 0xff, b'h']).is_err(), "cut short");
    }

    #[test]
    fn refuses_what_isnt_a_database() {
        assert!(Db::open(b"hello", b"").is_err());
        let mut h = vec![0u8; 512];
        h[..16].copy_from_slice(b"SQLite format 3\0");
        h[16..18].copy_from_slice(&300u16.to_be_bytes());
        assert!(Db::open(&h, b"").is_err(), "page size not a power of two");
    }
}
