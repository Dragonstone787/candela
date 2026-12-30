//! HID report descriptors (HID 1.11 §6.2.2), read as far as finding the values of
//! a report needs: for every Input, Output and Feature item its report, where its
//! values sit (bit offset, size, count), their usages and logical range, and the
//! collections around it.
//!
//! Written from the HID specification. It reads what Windows rebuilds from a
//! device's preparsed data (hidapi's `get_report_descriptor` there) as well as
//! what devices send: usage ranges, extended (32-bit) usages, Push and Pop, and
//! long items, which it skips.

use std::collections::HashMap;

/// Which kind of report a field belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Input,
    Output,
    Feature,
}

/// A collection around a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Collection {
    /// Its number, in the order collections open in the descriptor.
    pub index: u32,
    /// 0 physical, 1 application, 2 logical, ...
    pub kind: u8,
    /// Its usage, page in the high 16 bits (0 without one).
    pub usage: u32,
}

/// The collection type of an application collection (a top-level one).
pub const APPLICATION: u8 = 1;

/// One main item: `count` values of `size` bits from bit `offset` of the report
/// with id `report`, counted from the first byte after the report id.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub kind: Kind,
    pub report: u8,
    pub offset: u32,
    pub size: u32,
    pub count: u32,
    /// The usage of each value, page in the high 16 bits; empty for padding. A
    /// list shorter than `count` gives its last usage to the values after it.
    pub usages: Vec<u32>,
    pub logical_min: i64,
    pub logical_max: i64,
    /// A Variable item (one value per usage), not an Array (a list of usages).
    pub variable: bool,
    /// The collections around it, outermost first.
    pub collections: Vec<Collection>,
}

impl Field {
    /// The usage of value `i`, if it has one.
    pub fn usage(&self, i: u32) -> Option<u32> {
        let last = self.usages.len().checked_sub(1)?;
        Some(self.usages[(i as usize).min(last)])
    }

    /// Bits from the start of its report to its end.
    pub fn end(&self) -> u32 {
        self.offset + self.size * self.count
    }
}

/// The global items in effect.
#[derive(Clone, Copy, Debug, Default)]
struct Globals {
    page: u32,
    logical_min: i64,
    logical_max: i64,
    /// The logical maximum's bytes read unsigned.
    logical_max_raw: u32,
    size: u32,
    count: u32,
    report: u8,
}

/// A local usage item: a usage, or one end of a range, with its data size (a
/// 4-byte usage carries its own page).
#[derive(Clone, Copy, Debug)]
enum Local {
    Usage(u32, usize),
    Min(u32, usize),
    Max(u32, usize),
}

/// Usages a single item may expand to: a field never needs more than its count.
const MAX_USAGES: usize = 4096;
/// Bits a report may hold (an 8 KiB report).
const MAX_REPORT_BITS: u32 = 8 * 8192;

/// A usage with its page: 4-byte usages carry their page, shorter ones take the
/// usage page in effect.
fn full(value: u32, size: usize, page: u32) -> u32 {
    if size == 4 {
        value
    } else {
        (page << 16) | (value & 0xFFFF)
    }
}

/// The usages of the local items, ranges expanded, at most `limit`.
fn usages(locals: &[Local], page: u32, limit: usize) -> Vec<u32> {
    let mut out = Vec::new();
    let mut min = None;
    for l in locals {
        match *l {
            Local::Usage(v, size) => out.push(full(v, size, page)),
            Local::Min(v, size) => min = Some(full(v, size, page)),
            Local::Max(v, size) => {
                if let Some(lo) = min.take() {
                    let hi = full(v, size, lo >> 16);
                    let room = limit.saturating_sub(out.len()) as u32;
                    let hi = hi.min(lo.saturating_add(room.saturating_sub(1)));
                    out.extend(lo..=hi);
                }
            }
        }
        if out.len() >= limit {
            out.truncate(limit);
            break;
        }
    }
    out
}

/// Every Input, Output and Feature item of `desc`, in descriptor order.
pub fn parse(desc: &[u8]) -> Result<Vec<Field>, String> {
    parse_with_ids(desc).map(|(fields, _)| fields)
}

/// [`parse`], and the value of every Report ID item, in descriptor order: empty
/// when the descriptor holds no Report ID item at all, so its reports go without
/// one.
pub fn parse_with_ids(desc: &[u8]) -> Result<(Vec<Field>, Vec<u8>), String> {
    let mut g = Globals::default();
    let mut ids: Vec<u8> = Vec::new();
    let mut pushed: Vec<Globals> = Vec::new();
    let mut locals: Vec<Local> = Vec::new();
    let mut open: Vec<Collection> = Vec::new();
    let mut opened = 0u32;
    let mut bits: HashMap<(Kind, u8), u32> = HashMap::new();
    let mut fields = Vec::new();
    let mut at = 0;
    while at < desc.len() {
        let prefix = desc[at];
        if prefix == 0xFE {
            // A long item: its size, its tag, its data. None are defined; skip it.
            let len = *desc.get(at + 1).ok_or("a long item is cut off")? as usize;
            at += 3 + len;
            if at > desc.len() {
                return Err("a long item is cut off".into());
            }
            continue;
        }
        let size = [0, 1, 2, 4][usize::from(prefix & 3)];
        let data = desc
            .get(at + 1..at + 1 + size)
            .ok_or_else(|| format!("the item at byte {at} is cut off"))?;
        at += 1 + size;
        let value = data
            .iter()
            .rev()
            .fold(0u32, |v, &b| (v << 8) | u32::from(b));
        let signed = match size {
            1 => i64::from(value as u8 as i8),
            2 => i64::from(value as u16 as i16),
            4 => i64::from(value as i32),
            _ => 0,
        };
        match prefix & 0xFC {
            // Main items.
            tag @ (0x80 | 0x90 | 0xB0) => {
                let kind = match tag {
                    0x80 => Kind::Input,
                    0x90 => Kind::Output,
                    _ => Kind::Feature,
                };
                let offset = bits.entry((kind, g.report)).or_insert(0);
                let start = *offset;
                let total = g
                    .size
                    .checked_mul(g.count)
                    .filter(|&t| {
                        start
                            .checked_add(t)
                            .is_some_and(|end| end <= MAX_REPORT_BITS)
                    })
                    .ok_or_else(|| format!("report {} is too long", g.report))?;
                *offset += total;
                if total > 0 {
                    // A logical maximum below a minimum of 0 was meant unsigned
                    // (`25 FF` for 255), as much firmware writes it.
                    let logical_max = if g.logical_min >= 0 && g.logical_max < 0 {
                        i64::from(g.logical_max_raw)
                    } else {
                        g.logical_max
                    };
                    fields.push(Field {
                        kind,
                        report: g.report,
                        offset: start,
                        size: g.size,
                        count: g.count,
                        usages: usages(&locals, g.page, (g.count as usize).min(MAX_USAGES)),
                        logical_min: g.logical_min,
                        logical_max,
                        variable: value & 2 != 0,
                        collections: open.clone(),
                    });
                }
                locals.clear();
            }
            0xA0 => {
                let usage = usages(&locals, g.page, 1).first().copied().unwrap_or(0);
                open.push(Collection {
                    index: opened,
                    kind: value as u8,
                    usage,
                });
                opened += 1;
                locals.clear();
            }
            0xC0 => {
                open.pop().ok_or("an End Collection closes nothing")?;
                locals.clear();
            }
            // Global items.
            0x04 => g.page = value & 0xFFFF,
            0x14 => g.logical_min = signed,
            0x24 => (g.logical_max, g.logical_max_raw) = (signed, value),
            0x74 => g.size = value,
            0x84 => {
                g.report = u8::try_from(value)
                    .ok()
                    .filter(|&id| id != 0)
                    .ok_or_else(|| format!("report id {value} is out of range"))?;
                ids.push(g.report);
            }
            0x94 => g.count = value,
            0xA4 => pushed.push(g),
            0xB4 => g = pushed.pop().ok_or("a Pop without a Push")?,
            // Local items: usages; designators, strings and delimiters don't matter here.
            0x08 => locals.push(Local::Usage(value, size)),
            0x18 => locals.push(Local::Min(value, size)),
            0x28 => locals.push(Local::Max(value, size)),
            _ => {}
        }
    }
    if !open.is_empty() {
        return Err("a collection is never closed".into());
    }
    Ok((fields, ids))
}

/// Puts `value` into `size` bits from bit `offset` of `payload`, little-endian.
pub fn put(payload: &mut [u8], offset: u32, size: u32, value: u64) {
    for bit in 0..size.min(64) {
        let at = (offset + bit) as usize;
        let Some(byte) = payload.get_mut(at / 8) else {
            return;
        };
        let mask = 1u8 << (at % 8);
        if value >> bit & 1 == 1 {
            *byte |= mask;
        } else {
            *byte &= !mask;
        }
    }
}

/// Reads `size` bits from bit `offset` of `payload`, little-endian, sign-extended
/// when `signed`; `None` past its end.
pub fn get(payload: &[u8], offset: u32, size: u32, signed: bool) -> Option<i64> {
    let size = size.min(63);
    let mut v = 0u64;
    for bit in 0..size {
        let at = (offset + bit) as usize;
        let byte = payload.get(at / 8)?;
        v |= u64::from(byte >> (at % 8) & 1) << bit;
    }
    if signed && size > 0 && v >> (size - 1) & 1 == 1 {
        Some(v as i64 - (1i64 << size))
    } else {
        Some(v as i64)
    }
}

/// A boot keyboard as HID 1.11 Appendix B.1 describes it, with report id 1.
#[cfg(test)]
pub(super) const KEYBOARD: &[u8] = &[
    0x05, 0x01, 0x09, 0x06, 0xA1, 0x01, 0x85, 0x01, // Generic Desktop, Keyboard
    0x05, 0x07, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x08, 0x81,
    0x02, // modifiers: 8 bits
    0x95, 0x01, 0x75, 0x08, 0x81, 0x01, // reserved byte
    0x05, 0x08, 0x19, 0x01, 0x29, 0x05, 0x95, 0x05, 0x75, 0x01, 0x91, 0x02, // LEDs
    0x95, 0x01, 0x75, 0x03, 0x91, 0x01, // LED padding
    0x05, 0x07, 0x19, 0x00, 0x2A, 0xFF, 0x00, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x95, 0x06, 0x75, 0x08,
    0x81, 0x00, // six key codes (an array)
    0xC0,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_keyboard_reads_as_its_fields() {
        let f = parse(KEYBOARD).unwrap();
        assert_eq!(f.len(), 5);
        // Modifiers: a variable item, one usage per bit, from the range.
        assert_eq!(
            (f[0].kind, f[0].report, f[0].offset, f[0].size, f[0].count),
            (Kind::Input, 1, 0, 1, 8)
        );
        assert_eq!(f[0].usage(0), Some(0x0007_00E0));
        assert_eq!(f[0].usage(7), Some(0x0007_00E7));
        assert!(f[0].variable);
        // The reserved byte is padding: constant, no usage.
        assert_eq!((f[1].offset, f[1].usage(0)), (8, None));
        // Output reports count their bits apart from input reports.
        assert_eq!((f[2].kind, f[2].offset, f[2].count), (Kind::Output, 0, 5));
        assert_eq!(f[2].usage(4), Some(0x0008_0005));
        assert_eq!((f[3].offset, f[3].end()), (5, 8));
        // The key codes: an array whose maximum of 255 was written in two bytes.
        assert_eq!(
            (f[4].offset, f[4].size, f[4].count, f[4].variable),
            (16, 8, 6, false)
        );
        assert_eq!((f[4].logical_min, f[4].logical_max), (0, 255));
        let top = f[4].collections[0];
        assert_eq!(
            (top.index, top.kind, top.usage),
            (0, APPLICATION, 0x0001_0006)
        );
    }

    #[test]
    fn globals_push_pop_and_unsigned_maximums() {
        let desc = [
            0x06, 0x00, 0xFF, // usage page 0xFF00
            0x09, 0x01, 0xA1, 0x01, // application collection
            0x15, 0x00, 0x25, 0xFF, // 0..255 written as -1
            0x75, 0x08, 0x95, 0x02, 0xA4, // push size 8, count 2
            0x75, 0x10, 0x95, 0x01, 0x09, 0x02, 0xB1, 0x02, // a 16-bit feature value
            0xB4, // pop: 8 bits, 2 values again
            0x0B, 0x03, 0x00, 0x59, 0x00, // an extended usage: page 0x59, usage 3
            0xB1, 0x02, 0xC0,
        ];
        let f = parse(&desc).unwrap();
        assert_eq!((f[0].size, f[0].count, f[0].logical_max), (16, 1, 255));
        assert_eq!(f[0].usage(0), Some(0xFF00_0002));
        assert_eq!((f[1].offset, f[1].size, f[1].count), (16, 8, 2));
        assert_eq!(f[1].usage(1), Some(0x0059_0003));
        assert_eq!(f[0].collections[0].usage, 0xFF00_0001);
    }

    #[test]
    fn broken_descriptors_are_refused() {
        assert!(parse(&[0x05]).is_err(), "cut off");
        assert!(parse(&[0xC0]).is_err(), "closes nothing");
        assert!(parse(&[0x09, 0x01, 0xA1, 0x01]).is_err(), "never closed");
        assert!(parse(&[0xB4]).is_err(), "pop without push");
        assert!(parse(&[0x85, 0x00]).is_err(), "report id 0");
        assert!(
            parse(&[0xFE, 0x05, 0x00, 0x01]).is_err(),
            "long item cut off"
        );
        // A long item is skipped.
        let long = [
            0xFE, 0x02, 0x10, 0xAA, 0xBB, 0x75, 0x08, 0x95, 0x01, 0xB1, 0x02,
        ];
        assert_eq!(parse(&long).unwrap().len(), 1);
        // A report longer than any device sends.
        assert!(parse(&[0x75, 0x20, 0x96, 0xFF, 0xFF, 0xB1, 0x02]).is_err());
    }

    #[test]
    fn values_go_in_and_out_bit_by_bit() {
        let mut p = [0u8; 4];
        put(&mut p, 4, 12, 0xABC);
        assert_eq!(p, [0xC0, 0xAB, 0, 0]);
        assert_eq!(get(&p, 4, 12, false), Some(0xABC));
        put(&mut p, 16, 16, 0xFFFE);
        assert_eq!(get(&p, 16, 16, true), Some(-2));
        assert_eq!(get(&p, 16, 16, false), Some(0xFFFE));
        assert_eq!(get(&p, 24, 16, false), None, "past the end");
        put(&mut p, 30, 8, 0xFF); // writes what fits
        assert_eq!(p[3], 0xFF);
    }
}
