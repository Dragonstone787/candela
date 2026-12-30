//! The keyboard's two reports and its four key regions.
//!
//! Ported from msi-perkeyrgb (<https://github.com/Askannz/msi-perkeyrgb>, commit
//! e185a29e86, MIT, Copyright (c) 2018 Askannz; the licence is in the module docs
//! of [`super`]): the reports from `msi_perkeyrgb/msiprotocol.py`
//! (`make_key_colors_packet`, `make_refresh_packet`, `REGION_ID_CODES`, `NB_KEYS`),
//! the regions' keys from `msi_perkeyrgb/protocol_data/keycodes.py`
//! (`REGION_KEYCODES`, without the zeros that pad its lists to 42), and how keys
//! are sorted into regions from `MSI_Keyboard.set_colors` in
//! `msi_perkeyrgb/msi_keyboard.py`. The fields of an entry are named after the
//! write-up in `documentation/0b_packet_information/msi-kb-effectdoc` (TauAkiou,
//! same repository); of them Candela only ever fills the steady colour.

use candela_core::Rgb;

/// The key colours, a feature report.
pub(crate) const COLOURS: u8 = 0x0E;
/// The colours report's length, report id included: 4 header bytes, 42 entries of
/// 12 bytes and 16 closing bytes.
pub(crate) const COLOURS_LEN: usize = 524;
/// The refresh, an output report: the keyboard shows the colours sent since the
/// last one.
pub(crate) const REFRESH: u8 = 0x09;
/// The refresh's length, report id included.
pub(crate) const REFRESH_LEN: usize = 64;

/// Entries in one colours report (`NB_KEYS`).
pub(crate) const ENTRIES: usize = 42;
/// One entry: steady colour (3), reactive colour (3), reactive duration (2),
/// effect id, mode, a zero byte, the key's code.
pub(crate) const ENTRY_LEN: usize = 12;
/// Where the first entry starts.
pub(crate) const ENTRIES_AT: usize = 4;
/// Where the closing bytes start: 14 zeros, then [`TAIL`].
pub(crate) const CLOSING_AT: usize = ENTRIES_AT + ENTRIES * ENTRY_LEN;
/// The report's last two bytes, always these.
pub(crate) const TAIL: [u8; 2] = [0x08, 0x39];
/// An entry's mode byte (its 10th): the key shows its steady colour. The others
/// (0 and 2: an effect, 8: reactive) belong to the effects protocol, which
/// msi-perkeyrgb took out again (its issue 24) and Candela never sends.
pub(crate) const STEADY: u8 = 0x01;
/// Within an entry: where the mode byte and the key's code are.
pub(crate) const MODE_AT: usize = 9;
pub(crate) const CODE_AT: usize = 11;

/// One of the keyboard's four regions: a colours report carries the keys of one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Region {
    /// Byte 2 of its colours reports.
    pub id: u8,
    /// The codes of its keys (Keyboard-page usages, 0xF0 for Fn), as
    /// `REGION_KEYCODES` lists them.
    pub codes: &'static [u8],
}

/// The regions, in `REGION_KEYCODES`' order: `alphanum`, `enter`, `modifiers`
/// and `numpad`. Each region's id is also the number of its keys.
pub(crate) static REGIONS: [Region; 4] = [
    Region {
        id: 0x2A,
        codes: &[
            4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26,
            27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 58, 59, 60, 61, 62, 63,
        ],
    },
    Region {
        id: 0x0B,
        codes: &[40, 49, 50, 100, 135, 136, 137, 138, 139, 144, 145],
    },
    Region {
        id: 0x18,
        codes: &[
            41, 42, 43, 44, 45, 46, 47, 48, 51, 52, 53, 54, 55, 56, 57, 101, 224, 225, 226, 227,
            228, 229, 230, 240,
        ],
    },
    Region {
        id: 0x24,
        codes: &[
            64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 77, 78, 79, 80, 81, 82, 83, 84, 85,
            86, 87, 88, 89, 90, 91, 92, 93, 94, 95, 96, 97, 98, 99,
        ],
    },
];

/// The region a key code belongs to.
pub(crate) fn region_of(code: u8) -> Option<&'static Region> {
    REGIONS.iter().find(|r| r.codes.contains(&code))
}

/// Sorts keys (their codes, in the order they are given) into one report per
/// region, as `set_colors` does: the regions in the order their first key comes,
/// each with its keys in the order given. Codes in no region are left out, as
/// there.
pub(crate) fn by_region(codes: impl IntoIterator<Item = u8>) -> Vec<(u8, Vec<u8>)> {
    let mut out: Vec<(u8, Vec<u8>)> = Vec::new();
    for code in codes {
        let Some(region) = region_of(code) else {
            continue;
        };
        match out.iter_mut().find(|(id, _)| *id == region.id) {
            Some((_, keys)) => keys.push(code),
            None => out.push((region.id, vec![code])),
        }
    }
    out
}

/// The colours report of one region: an entry with its steady colour for each of
/// `keys` (code and colour, at most 42), in that order; then empty entries.
pub(crate) fn colours(region: u8, keys: &[(u8, Rgb)]) -> [u8; COLOURS_LEN] {
    debug_assert!(keys.len() <= ENTRIES, "{} keys in one report", keys.len());
    let mut report = [0u8; COLOURS_LEN];
    report[..ENTRIES_AT].copy_from_slice(&[COLOURS, 0x00, region, 0x00]);
    for (i, (code, c)) in keys.iter().take(ENTRIES).enumerate() {
        let at = ENTRIES_AT + i * ENTRY_LEN;
        let entry = &mut report[at..at + ENTRY_LEN];
        entry[..3].copy_from_slice(&[c.r, c.g, c.b]);
        entry[MODE_AT] = STEADY;
        entry[CODE_AT] = *code;
    }
    report[COLOURS_LEN - TAIL.len()..].copy_from_slice(&TAIL);
    report
}

/// The refresh: report id 0x09 and 63 zeros.
pub(crate) fn refresh() -> [u8; REFRESH_LEN] {
    let mut report = [0u8; REFRESH_LEN];
    report[0] = REFRESH;
    report
}
