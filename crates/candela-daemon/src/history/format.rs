//! The history files' format: segment files of checked records.
//!
//! A segment starts with an 8-byte header: `CDLHST`, the format's version and the
//! tier's letter (`S` seconds, `M` minutes, `E` events). Records follow one after
//! the other, each a fixed 30-byte header and its payload (little-endian):
//!
//! ```text
//! 0xA5  kind:u8  len:u32  first_ms:i64  last_ms:i64  payload_crc:u32  header_crc:u32  payload[len]
//! ```
//!
//! `first_ms` and `last_ms` are the record's first and last time, milliseconds
//! since 1970 in UTC. The header's own CRC-32 covers the 26 bytes before it; the
//! payload's covers the payload. A record whose header doesn't check out ends the
//! file for the reader (a write cut short leaves one at the end); one whose
//! payload doesn't is skipped.
//!
//! Kinds:
//!
//! - `N` names: the columns the next records use, `count`, then per column its
//!   index, name, label and unit (each as a length and UTF-8) and the decimal
//!   scale its values are kept at.
//! - `R` rows of per-second values; `M` rows of per-minute summaries. Both are
//!   `rows`, the first time in seconds, the gaps to the next ones, `columns`, then
//!   per column its index, its data's length and the data: one cell per row.
//!   A cell is 0 for "no value", else the value's change from the column's last
//!   one, zigzagged, plus 1. A minute cell then holds the minute's minimum and
//!   maximum as distances below and above its average, and how many seconds it
//!   sums up.
//! - `E` events: `count`, then each event's time (ms) and JSON (a length and UTF-8).
//!
//! Numbers are LEB128 varints; signed ones are zigzagged first. Values are kept
//! as whole numbers: the reading times 10 to the power of its column's scale.

/// The start of every segment file.
pub const MAGIC: &[u8; 6] = b"CDLHST";
/// The format's version.
pub const VERSION: u8 = 1;
/// Bytes before the first record.
pub const FILE_HEADER: usize = 8;
/// Bytes of a record's header.
pub const RECORD_HEADER: usize = 30;
/// The first byte of every record.
const MARKER: u8 = 0xA5;
/// The largest payload a reader accepts.
pub const MAX_PAYLOAD: u32 = 16 << 20;
/// Values are kept only within this (exact as `f64`).
const MAX_QUANT: f64 = 9_007_199_254_740_992.0;

/// Record kinds.
pub const NAMES: u8 = b'N';
pub const ROWS: u8 = b'R';
pub const MINUTES: u8 = b'M';
pub const EVENTS: u8 = b'E';

/// A segment's tier: what its records hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tier {
    /// A value per reading and second.
    Seconds,
    /// Minimum, average and maximum per reading and minute.
    Minutes,
    /// Events.
    Events,
}

impl Tier {
    pub const ALL: [Tier; 3] = [Tier::Seconds, Tier::Minutes, Tier::Events];

    pub fn letter(self) -> u8 {
        match self {
            Tier::Seconds => b'S',
            Tier::Minutes => b'M',
            Tier::Events => b'E',
        }
    }

    /// The start of its files' names: `sec-00000001.hist`.
    pub fn prefix(self) -> &'static str {
        match self {
            Tier::Seconds => "sec",
            Tier::Minutes => "min",
            Tier::Events => "evt",
        }
    }

    pub fn index(self) -> usize {
        match self {
            Tier::Seconds => 0,
            Tier::Minutes => 1,
            Tier::Events => 2,
        }
    }

    pub fn from_letter(b: u8) -> Option<Self> {
        Tier::ALL.into_iter().find(|t| t.letter() == b)
    }
}

/// A segment file's header.
pub fn file_header(tier: Tier) -> [u8; FILE_HEADER] {
    let mut h = [0u8; FILE_HEADER];
    h[..6].copy_from_slice(MAGIC);
    h[6] = VERSION;
    h[7] = tier.letter();
    h
}

/// The tier a segment file's header names, if it is one this version reads.
pub fn parse_file_header(h: &[u8]) -> Option<Tier> {
    if h.len() < FILE_HEADER || &h[..6] != MAGIC || h[6] != VERSION {
        return None;
    }
    Tier::from_letter(h[7])
}

/// A record's header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecordHeader {
    pub kind: u8,
    pub len: u32,
    pub first_ms: i64,
    pub last_ms: i64,
    pub crc: u32,
}

impl RecordHeader {
    /// The record's whole length, header included.
    pub fn total(&self) -> u64 {
        RECORD_HEADER as u64 + u64::from(self.len)
    }

    /// Whether `payload` is the one this header was written with.
    pub fn checks(&self, payload: &[u8]) -> bool {
        payload.len() == self.len as usize && crc32fast::hash(payload) == self.crc
    }
}

/// A whole record: header and payload.
pub fn record(kind: u8, first_ms: i64, last_ms: i64, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(RECORD_HEADER + payload.len());
    out.push(MARKER);
    out.push(kind);
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(&first_ms.to_le_bytes());
    out.extend_from_slice(&last_ms.to_le_bytes());
    out.extend_from_slice(&crc32fast::hash(payload).to_le_bytes());
    let head = crc32fast::hash(&out);
    out.extend_from_slice(&head.to_le_bytes());
    out.extend_from_slice(payload);
    out
}

/// A record's header, if `b` is a whole one that checks out.
pub fn parse_header(b: &[u8]) -> Option<RecordHeader> {
    if b.len() < RECORD_HEADER || b[0] != MARKER {
        return None;
    }
    let u32_at = |i: usize| u32::from_le_bytes(b[i..i + 4].try_into().expect("4 bytes"));
    let i64_at = |i: usize| i64::from_le_bytes(b[i..i + 8].try_into().expect("8 bytes"));
    if crc32fast::hash(&b[..26]) != u32_at(26) {
        return None;
    }
    let h = RecordHeader {
        kind: b[1],
        len: u32_at(2),
        first_ms: i64_at(6),
        last_ms: i64_at(14),
        crc: u32_at(22),
    };
    (h.len <= MAX_PAYLOAD && h.first_ms <= h.last_ms).then_some(h)
}

/// Walks the records in `buf` (whole records, as a segment holds them), giving
/// each header and payload; stops at the first header that doesn't check out or
/// runs past the end. Payloads are not checked.
pub fn records(buf: &[u8]) -> impl Iterator<Item = (usize, RecordHeader, &[u8])> {
    let mut at = 0usize;
    std::iter::from_fn(move || {
        let h = parse_header(buf.get(at..)?)?;
        let start = at + RECORD_HEADER;
        let payload = buf.get(start..start + h.len as usize)?;
        let here = at;
        at = start + h.len as usize;
        Some((here, h, payload))
    })
}

// --- Numbers ---

pub fn put_u(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push((v as u8) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

pub fn zigzag(v: i64) -> u64 {
    ((v << 1) ^ (v >> 63)) as u64
}

pub fn unzigzag(v: u64) -> i64 {
    ((v >> 1) as i64) ^ -((v & 1) as i64)
}

pub fn put_i(out: &mut Vec<u8>, v: i64) {
    put_u(out, zigzag(v));
}

fn put_str(out: &mut Vec<u8>, s: &str) {
    put_u(out, s.len() as u64);
    out.extend_from_slice(s.as_bytes());
}

/// Reads numbers and strings from a payload; `None` once it runs out or a
/// number doesn't fit.
pub struct Reader<'a> {
    buf: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        Self { buf, at: 0 }
    }

    pub fn u(&mut self) -> Option<u64> {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let b = *self.buf.get(self.at)?;
            self.at += 1;
            v |= u64::from(b & 0x7f) << shift;
            if b < 0x80 {
                return Some(v);
            }
        }
        None
    }

    pub fn i(&mut self) -> Option<i64> {
        self.u().map(unzigzag)
    }

    pub fn byte(&mut self) -> Option<u8> {
        let b = *self.buf.get(self.at)?;
        self.at += 1;
        Some(b)
    }

    pub fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let b = self.buf.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(b)
    }

    fn str(&mut self) -> Option<String> {
        let n = usize::try_from(self.u()?).ok()?;
        String::from_utf8(self.bytes(n)?.to_vec()).ok()
    }
}

// --- Values ---

/// The decimal places a unit's values are kept at: hundredths of a degree, tenths
/// of a percent, a watt or a frame, whole RPM and MHz, thousandths of a volt.
pub fn scale_for(unit: &str) -> u8 {
    match unit {
        "°C" | "°F" | "C" | "A" => 2,
        "%" | "W" | "fps" => 1,
        "RPM" | "rpm" | "MHz" => 0,
        "V" => 3,
        _ => 2,
    }
}

/// `v` as kept at `scale`; `None` for values that aren't finite or are too big.
pub fn quantize(v: f64, scale: u8) -> Option<i64> {
    let q = (v * 10f64.powi(i32::from(scale))).round();
    (q.is_finite() && q.abs() < MAX_QUANT).then_some(q as i64)
}

pub fn unquantize(q: i64, scale: u8) -> f64 {
    q as f64 / 10f64.powi(i32::from(scale))
}

// --- Columns ---

/// A column: a reading, named and described as when its segment began keeping it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Column {
    pub name: String,
    pub label: String,
    pub unit: String,
    pub scale: u8,
}

/// A names record's payload: `columns`, with their indexes in the segment.
pub fn names_payload(columns: &[(u32, &Column)]) -> Vec<u8> {
    let mut out = Vec::new();
    put_u(&mut out, columns.len() as u64);
    for (index, c) in columns {
        put_u(&mut out, u64::from(*index));
        put_str(&mut out, &c.name);
        put_str(&mut out, &c.label);
        put_str(&mut out, &c.unit);
        out.push(c.scale);
    }
    out
}

/// The columns in a names record's payload, with their indexes.
pub fn parse_names(payload: &[u8]) -> Option<Vec<(u32, Column)>> {
    let mut r = Reader::new(payload);
    let n = r.u()?;
    let mut out = Vec::new();
    for _ in 0..n.min(1 << 16) {
        let index = u32::try_from(r.u()?).ok()?;
        let name = r.str()?;
        let label = r.str()?;
        let unit = r.str()?;
        let scale = r.byte()?;
        out.push((index, Column { name, label, unit, scale: scale.min(9) }));
    }
    Some(out)
}

// --- Rows ---

/// A minute's summary of a reading.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Summary {
    /// Seconds with a value.
    pub n: u32,
    pub min: f64,
    pub avg: f64,
    pub max: f64,
}

/// A minute's summary as kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QSummary {
    pub n: u32,
    pub min: i64,
    pub avg: i64,
    pub max: i64,
}

impl Summary {
    pub fn quantize(&self, scale: u8) -> Option<QSummary> {
        let avg = quantize(self.avg, scale)?;
        // Rounding keeps the order, but a sum's rounding may not quite.
        let min = quantize(self.min, scale)?.min(avg);
        let max = quantize(self.max, scale)?.max(avg);
        Some(QSummary { n: self.n.max(1), min, avg, max })
    }
}

/// Writes the times of a rows record: how many, the first, the gaps (each at
/// least 1: times only ever rise within a record).
fn put_times(out: &mut Vec<u8>, times: &[i64]) {
    put_u(out, times.len() as u64);
    if let Some(first) = times.first() {
        put_i(out, *first);
        for w in times.windows(2) {
            put_u(out, (w[1] - w[0]).max(1) as u64);
        }
    }
}

/// A rows record's payload (kind `R`): `times` (seconds, rising) and per column
/// its index and its value per row.
pub fn rows_payload(times: &[i64], columns: &[(u32, Vec<Option<i64>>)]) -> Vec<u8> {
    let mut out = Vec::new();
    put_times(&mut out, times);
    put_u(&mut out, columns.len() as u64);
    let mut data = Vec::new();
    for (index, cells) in columns {
        data.clear();
        let mut last = 0i64;
        for c in cells.iter().take(times.len()) {
            match c {
                Some(q) => {
                    put_u(&mut data, zigzag(q.wrapping_sub(last)) + 1);
                    last = *q;
                }
                None => data.push(0),
            }
        }
        put_u(&mut out, u64::from(*index));
        put_u(&mut out, data.len() as u64);
        out.extend_from_slice(&data);
    }
    out
}

/// A minutes record's payload (kind `M`), like [`rows_payload`] with a summary
/// per cell.
pub fn minutes_payload(times: &[i64], columns: &[(u32, Vec<Option<QSummary>>)]) -> Vec<u8> {
    let mut out = Vec::new();
    put_times(&mut out, times);
    put_u(&mut out, columns.len() as u64);
    let mut data = Vec::new();
    for (index, cells) in columns {
        data.clear();
        let mut last = 0i64;
        for c in cells.iter().take(times.len()) {
            match c {
                Some(s) => {
                    put_u(&mut data, zigzag(s.avg.wrapping_sub(last)) + 1);
                    put_u(&mut data, s.avg.saturating_sub(s.min).max(0) as u64);
                    put_u(&mut data, s.max.saturating_sub(s.avg).max(0) as u64);
                    put_u(&mut data, u64::from(s.n));
                    last = s.avg;
                }
                None => data.push(0),
            }
        }
        put_u(&mut out, u64::from(*index));
        put_u(&mut out, data.len() as u64);
        out.extend_from_slice(&data);
    }
    out
}

/// A rows or minutes record's payload, read up to its columns' data.
pub struct Rows<'a> {
    pub times: Vec<i64>,
    /// Each column's index and its cells, still encoded.
    pub columns: Vec<(u32, &'a [u8])>,
}

pub fn parse_rows(payload: &[u8]) -> Option<Rows<'_>> {
    let mut r = Reader::new(payload);
    let n = usize::try_from(r.u()?).ok()?;
    // Every row takes at least a byte: a count beyond that is damage.
    if n > payload.len() {
        return None;
    }
    let mut times = Vec::with_capacity(n);
    if n > 0 {
        let mut t = r.i()?;
        times.push(t);
        for _ in 1..n {
            t = t.checked_add(i64::try_from(r.u()?).ok()?)?;
            times.push(t);
        }
    }
    let cols = r.u()?;
    let mut columns = Vec::new();
    for _ in 0..cols.min(1 << 16) {
        let index = u32::try_from(r.u()?).ok()?;
        let len = usize::try_from(r.u()?).ok()?;
        columns.push((index, r.bytes(len)?));
    }
    Some(Rows { times, columns })
}

/// A rows record's cells: a value or nothing per row (`rows` of them).
pub fn raw_cells(data: &[u8], rows: usize) -> Option<Vec<Option<i64>>> {
    let mut r = Reader::new(data);
    let mut out = Vec::with_capacity(rows);
    let mut last = 0i64;
    for _ in 0..rows {
        match r.u()? {
            0 => out.push(None),
            c => {
                last = last.wrapping_add(unzigzag(c - 1));
                out.push(Some(last));
            }
        }
    }
    Some(out)
}

/// A minutes record's cells.
pub fn minute_cells(data: &[u8], rows: usize) -> Option<Vec<Option<QSummary>>> {
    let mut r = Reader::new(data);
    let mut out = Vec::with_capacity(rows);
    let mut last = 0i64;
    for _ in 0..rows {
        match r.u()? {
            0 => out.push(None),
            c => {
                let avg = last.wrapping_add(unzigzag(c - 1));
                let below = i64::try_from(r.u()?).ok()?;
                let above = i64::try_from(r.u()?).ok()?;
                let n = u32::try_from(r.u()?).ok()?;
                last = avg;
                out.push(Some(QSummary {
                    n,
                    min: avg.saturating_sub(below),
                    avg,
                    max: avg.saturating_add(above),
                }));
            }
        }
    }
    Some(out)
}

// --- Events ---

/// An events record's payload: each event's time (ms since 1970) and JSON.
pub fn events_payload(events: &[(i64, String)]) -> Vec<u8> {
    let mut out = Vec::new();
    put_u(&mut out, events.len() as u64);
    for (t, json) in events {
        put_i(&mut out, *t);
        put_str(&mut out, json);
    }
    out
}

pub fn parse_events(payload: &[u8]) -> Option<Vec<(i64, &str)>> {
    let mut r = Reader::new(payload);
    let n = r.u()?;
    let mut out = Vec::new();
    for _ in 0..n.min(1 << 20) {
        let t = r.i()?;
        let len = usize::try_from(r.u()?).ok()?;
        out.push((t, std::str::from_utf8(r.bytes(len)?).ok()?));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_round_trip() {
        for v in [0u64, 1, 127, 128, 300, 1 << 35, u64::MAX] {
            let mut out = Vec::new();
            put_u(&mut out, v);
            assert_eq!(Reader::new(&out).u(), Some(v));
        }
        for v in [0i64, -1, 1, -64, 63, -65, i64::MIN, i64::MAX] {
            assert_eq!(unzigzag(zigzag(v)), v);
        }
        // Small changes take a byte.
        let mut out = Vec::new();
        put_u(&mut out, zigzag(-63) + 1);
        assert_eq!(out.len(), 1);
        // A varint cut short is no number.
        assert_eq!(Reader::new(&[0x80]).u(), None);
        assert_eq!(Reader::new(&[0xff; 11]).u(), None);
    }

    #[test]
    fn values_are_kept_at_their_units_scale() {
        assert_eq!(quantize(45.375, scale_for("°C")), Some(4538));
        assert_eq!(quantize(1234.6, scale_for("RPM")), Some(1235));
        assert_eq!(quantize(12.3456, scale_for("V")), Some(12346));
        assert_eq!(unquantize(4538, 2), 45.38);
        assert_eq!(quantize(f64::NAN, 2), None);
        assert_eq!(quantize(1e300, 2), None);
    }

    #[test]
    fn a_record_checks_its_header_and_payload() {
        let rec = record(ROWS, 1000, 2000, b"hello");
        let h = parse_header(&rec).expect("header");
        assert_eq!((h.kind, h.len, h.first_ms, h.last_ms), (ROWS, 5, 1000, 2000));
        assert!(h.checks(&rec[RECORD_HEADER..]));
        assert!(!h.checks(b"hellp"));
        for i in 0..RECORD_HEADER {
            let mut bad = rec.clone();
            bad[i] ^= 0x10;
            assert_eq!(parse_header(&bad), None, "byte {i} changed");
        }
        // Cut short: the header alone, or part of the payload.
        assert_eq!(records(&rec[..RECORD_HEADER + 2]).count(), 0);
        let two = [rec.clone(), rec.clone()].concat();
        assert_eq!(records(&two).count(), 2);
        assert_eq!(records(&two[..two.len() - 1]).count(), 1);
    }

    #[test]
    fn rows_round_trip() {
        let times = vec![100, 101, 102, 105];
        let a = vec![Some(4500), Some(4512), None, Some(4400)];
        let b = vec![None, None, Some(-7), Some(i64::MAX / 4)];
        let payload = rows_payload(&times, &[(0, a.clone()), (3, b.clone())]);
        let rows = parse_rows(&payload).expect("rows");
        assert_eq!(rows.times, times);
        assert_eq!(rows.columns.len(), 2);
        assert_eq!(rows.columns[0].0, 0);
        assert_eq!(raw_cells(rows.columns[0].1, 4), Some(a));
        assert_eq!(rows.columns[1].0, 3);
        assert_eq!(raw_cells(rows.columns[1].1, 4), Some(b));
    }

    #[test]
    fn minutes_round_trip() {
        let times = vec![60, 120, 240];
        let s = |n, min, avg, max| Some(QSummary { n, min, avg, max });
        let cells = vec![s(60, 4400, 4510, 4700), None, s(12, -5, -5, 3)];
        let payload = minutes_payload(&times, &[(2, cells.clone())]);
        let rows = parse_rows(&payload).expect("rows");
        assert_eq!(rows.times, times);
        assert_eq!(minute_cells(rows.columns[0].1, 3), Some(cells));
    }

    #[test]
    fn summaries_keep_min_avg_max_in_order() {
        let s = Summary { n: 3, min: 1.004, avg: 1.0049, max: 1.006 };
        let q = s.quantize(2).expect("fits");
        assert!(q.min <= q.avg && q.avg <= q.max);
    }

    #[test]
    fn names_and_events_round_trip() {
        let c = Column { name: "cpu.temp".into(), label: "CPU".into(), unit: "°C".into(), scale: 2 };
        let payload = names_payload(&[(7, &c)]);
        assert_eq!(parse_names(&payload), Some(vec![(7, c)]));
        let events = vec![(5, r#"{"kind":"service"}"#.to_string()), (-3, "{}".to_string())];
        let payload = events_payload(&events);
        assert_eq!(parse_events(&payload), Some(vec![(5, events[0].1.as_str()), (-3, "{}")]));
    }

    #[test]
    fn damaged_payloads_read_as_nothing() {
        let payload = rows_payload(&[1, 2], &[(0, vec![Some(1), Some(2)])]);
        for cut in 0..payload.len() {
            if let Some(rows) = parse_rows(&payload[..cut]) {
                for (_, data) in rows.columns {
                    let _ = raw_cells(data, rows.times.len());
                }
            }
        }
        // A row count beyond the payload's size.
        let mut huge = Vec::new();
        put_u(&mut huge, 1 << 40);
        assert!(parse_rows(&huge).is_none());
    }
}
