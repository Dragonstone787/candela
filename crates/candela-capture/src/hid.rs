//! HID report descriptors, read as far as the capture needs (HID class
//! specification 1.11, section 6.2.2): the top-level collections with their usage
//! pages and usages, and which report ids each one's input reports use. That tells
//! keyboards and mice apart from vendor-defined collections, and which input
//! reports of a mixed interface may be kept.

use crate::format::Collection;

/// What a report descriptor declares.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReportInfo {
    pub collections: Vec<Collection>,
    /// Whether any report id is declared (then every report starts with its id).
    pub numbered: bool,
}

/// Most top-level collections kept.
const MAX_COLLECTIONS: usize = 64;
/// Most report ids kept per collection.
const MAX_IDS: usize = 256;
/// Deepest `Push` nesting followed.
const MAX_PUSH: usize = 16;

/// Reads a report descriptor. Never fails: what doesn't parse ends the walk, and
/// what was read until then is returned.
pub fn parse(desc: &[u8]) -> ReportInfo {
    let mut info = ReportInfo::default();
    let mut page: u32 = 0;
    let mut report_id: u8 = 0;
    let mut stack: Vec<(u32, u8)> = Vec::new();
    let mut usages: Vec<u32> = Vec::new();
    let mut depth: usize = 0;
    // The top-level collection being read, as an index into `info.collections`.
    let mut top: Option<usize> = None;
    let mut at = 0;
    while at < desc.len() {
        let prefix = desc[at];
        if prefix == 0xFE {
            // A long item: size, tag, data. None are defined; skip it.
            let Some(&size) = desc.get(at + 1) else { break };
            at += 3 + usize::from(size);
            continue;
        }
        let size = match prefix & 0x03 {
            3 => 4,
            n => usize::from(n),
        };
        let Some(data) = desc.get(at + 1..at + 1 + size) else {
            break;
        };
        at += 1 + size;
        let mut value: u32 = 0;
        for (i, b) in data.iter().enumerate() {
            value |= u32::from(*b) << (8 * i);
        }
        let (kind, tag) = ((prefix >> 2) & 0x03, prefix >> 4);
        match (kind, tag) {
            // Main items.
            (0, 0xA) => {
                // Collection: at depth 0 it is a top-level one, whatever its type
                // (applications in practice).
                if depth == 0 && info.collections.len() < MAX_COLLECTIONS {
                    let usage = usages.first().copied().unwrap_or(0);
                    let (p, u) = full_usage(usage, page);
                    info.collections.push(Collection {
                        page: p,
                        usage: u,
                        input_ids: Vec::new(),
                    });
                    top = Some(info.collections.len() - 1);
                }
                depth += 1;
                usages.clear();
            }
            (0, 0xC) => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    top = None;
                }
                usages.clear();
            }
            (0, 0x8) => {
                if let Some(c) = top.and_then(|i| info.collections.get_mut(i))
                    && !c.input_ids.contains(&report_id)
                    && c.input_ids.len() < MAX_IDS
                {
                    c.input_ids.push(report_id);
                }
                usages.clear();
            }
            (0, _) => usages.clear(),
            // Global items.
            (1, 0x0) => page = value,
            (1, 0x8) => {
                report_id = value as u8;
                info.numbered = true;
            }
            (1, 0xA) if stack.len() < MAX_PUSH => stack.push((page, report_id)),
            (1, 0xB) => {
                if let Some((p, r)) = stack.pop() {
                    page = p;
                    report_id = r;
                }
            }
            // Local items: usages (an extended usage carries its page).
            (2, 0x0) if usages.len() < 64 => {
                usages.push(if size == 4 { value } else { value & 0xFFFF })
            }
            _ => {}
        }
    }
    // Without numbered reports the input reports carry no id: keep the lists empty.
    if !info.numbered {
        for c in &mut info.collections {
            c.input_ids.clear();
        }
    }
    info
}

/// A usage as (page, usage): a 4-byte usage carries its page in the high half.
fn full_usage(usage: u32, page: u32) -> (u16, u16) {
    if usage > 0xFFFF {
        ((usage >> 16) as u16, usage as u16)
    } else {
        (page as u16, usage as u16)
    }
}

/// Usage pages from 0xFF00 up are vendor-defined: what lighting and fan
/// controllers talk on.
pub fn is_vendor_page(page: u16) -> bool {
    page >= 0xFF00
}

/// A collection whose input is what a person types or how they move a pointer:
/// Generic Desktop pointer, mouse, keyboard or keypad, and anything on the
/// Digitizer page (pens, touch screens, touch pads); or what a card reader, a bar
/// code scanner or a security key reads ([`is_reader`]).
pub fn is_private(c: &Collection) -> bool {
    match c.page {
        0x01 => matches!(c.usage, 0x01 | 0x02 | 0x06 | 0x07),
        0x0D => true,
        _ => is_reader(c),
    }
}

/// A card reader (page 8E), a bar code scanner (8C) or a security key (F1D0): the pages
/// no device rule and no package opens ([`candela_drivers::PRIVATE_PAGES`]).
pub fn is_reader(c: &Collection) -> bool {
    candela_drivers::PRIVATE_PAGES.contains(&c.page)
}

/// A human name for a collection: `"keyboard"`, `"vendor FF00"`.
pub fn collection_name(c: &Collection) -> String {
    match (c.page, c.usage) {
        (0x01, 0x01) => "pointer".into(),
        (0x01, 0x02) => "mouse".into(),
        (0x01, 0x04) => "joystick".into(),
        (0x01, 0x05) => "gamepad".into(),
        (0x01, 0x06) => "keyboard".into(),
        (0x01, 0x07) => "keypad".into(),
        (0x01, 0x80) => "system control".into(),
        (0x0C, _) => "consumer control".into(),
        (0x0D, _) => "digitizer".into(),
        (0x08, _) => "LEDs".into(),
        (0x59, _) => "lighting".into(),
        (p, _) if is_vendor_page(p) => format!("vendor {p:04X}"),
        (p, u) => format!("page {p:04X} usage {u:04X}"),
    }
}

/// Report descriptors for tests: the boot keyboard's from the HID specification's
/// appendix (shortened to its collection and input item), and a vendor-defined one.
#[cfg(test)]
pub(crate) mod samples {
    /// Generic Desktop / Keyboard, one input item, no report ids.
    pub const KEYBOARD: &[u8] = &[
        0x05, 0x01, 0x09, 0x06, 0xA1, 0x01, 0x05, 0x07, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0x00, 0x25,
        0x01, 0x75, 0x01, 0x95, 0x08, 0x81, 0x02, 0xC0,
    ];
    /// Vendor page 0xFF00, one input and one output report, no report ids.
    pub const VENDOR: &[u8] = &[
        0x06, 0x00, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95,
        0x40, 0x09, 0x01, 0x81, 0x02, 0x09, 0x01, 0x91, 0x02, 0xC0,
    ];
    /// One interface, numbered reports: keyboard (id 1), consumer control (id 2) and
    /// a vendor collection (id 6), as gaming keyboards often have.
    pub const MIXED: &[u8] = &[
        0x05, 0x01, 0x09, 0x06, 0xA1, 0x01, 0x85, 0x01, 0x05, 0x07, 0x75, 0x01, 0x95, 0x08, 0x81,
        0x02, 0xC0, //
        0x05, 0x0C, 0x09, 0x01, 0xA1, 0x01, 0x85, 0x02, 0x75, 0x10, 0x95, 0x01, 0x81, 0x00,
        0xC0, //
        0x06, 0x00, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x85, 0x06, 0x75, 0x08, 0x95, 0x3F, 0x09, 0x01,
        0x81, 0x02, 0x09, 0x01, 0x91, 0x02, 0xC0,
    ];
}

#[cfg(test)]
mod tests {
    use super::samples::*;
    use super::*;

    #[test]
    fn keyboards_and_vendor_collections() {
        let kb = parse(KEYBOARD);
        assert!(!kb.numbered);
        assert_eq!(
            kb.collections,
            [Collection {
                page: 1,
                usage: 6,
                input_ids: vec![]
            }]
        );
        assert!(is_private(&kb.collections[0]));
        assert_eq!(collection_name(&kb.collections[0]), "keyboard");

        let v = parse(VENDOR);
        assert_eq!(
            v.collections,
            [Collection {
                page: 0xFF00,
                usage: 1,
                input_ids: vec![]
            }]
        );
        assert!(!is_private(&v.collections[0]) && is_vendor_page(v.collections[0].page));
        assert_eq!(collection_name(&v.collections[0]), "vendor FF00");
    }

    #[test]
    fn numbered_reports_map_to_their_collections() {
        let m = parse(MIXED);
        assert!(m.numbered);
        let pairs: Vec<(u16, u16, Vec<u8>)> = m
            .collections
            .iter()
            .map(|c| (c.page, c.usage, c.input_ids.clone()))
            .collect();
        assert_eq!(
            pairs,
            [(1, 6, vec![1]), (0x0C, 1, vec![2]), (0xFF00, 1, vec![6])]
        );
    }

    #[test]
    fn extended_usages_push_pop_and_long_items() {
        // Usage given as page:usage in 4 bytes, a Push/Pop around a report id, and a
        // long item to skip.
        let desc = [
            0xFE, 0x01, 0x10, 0xAA, // long item
            0x0B, 0x02, 0x00, 0x01, 0x00, // Usage (Generic Desktop, Mouse), extended
            0xA1, 0x01, 0xA4, 0x85, 0x09, 0xB4, 0x81, 0x02, 0xC0,
        ];
        let info = parse(&desc);
        assert_eq!(
            info.collections,
            [Collection {
                page: 1,
                usage: 2,
                input_ids: vec![0]
            }]
        );
        assert!(info.numbered, "a report id was declared, even if popped");
    }

    #[test]
    fn garbage_never_panics() {
        let mut seed: u32 = 12345;
        for len in 0..200 {
            let bytes: Vec<u8> = (0..len)
                .map(|_| {
                    seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                    (seed >> 16) as u8
                })
                .collect();
            let info = parse(&bytes);
            assert!(info.collections.len() <= MAX_COLLECTIONS);
        }
        for n in 0..MIXED.len() {
            let _ = parse(&MIXED[..n]);
        }
        // Endless collections are capped.
        let many: Vec<u8> = std::iter::repeat_n([0xA1u8, 0x01, 0xC0], 200)
            .flatten()
            .collect();
        assert_eq!(parse(&many).collections.len(), MAX_COLLECTIONS);
    }
}
