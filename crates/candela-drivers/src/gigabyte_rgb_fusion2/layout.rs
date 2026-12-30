//! What the controllers are made of (sections 2, 8 and 9): the five products and
//! their variants, the slots and addressable outputs of each variant, the LED-count
//! ranges and limits, the IT5711's built-in strips and the generic layouts Candela
//! uses for every board.

/// ITE's vendor id, shared with laptop keyboards, embedded controllers and other
/// makers' lighting (section 2): only the four product ids below are Gigabyte's.
pub(crate) const ITE: u16 = 0x048D;
/// Gigabyte's own vendor id, under which the GC-USB module appears.
pub(super) const GIGABYTE: u16 = 0x0414;

/// The collection Candela opens (section 2): vendor page 0xFF89, usage 0xCC.
pub(super) const PAGE_VENDOR: u16 = 0xFF89;
pub(super) const USAGE_LIGHTING: u16 = 0x00CC;

/// ITE's update mode (section 2, "never open"), seen in place of `048d:5711`.
pub(crate) const UPDATE_MODE: u16 = 0x57DB;

/// The products of section 2's first table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Chip {
    /// `048d:8297`: ITE IT8297, revisions AX and BX.
    It8297,
    /// `048d:5702`: ITE IT5702 or IT5701; the identification block's name says which.
    It5702,
    /// `048d:5711`: ITE IT5711.
    It5711,
    /// `048d:8950`: ITE IT82950.
    It82950,
    /// `0414:a100`: the GC-USB module, IT5702 silicon under Gigabyte's id.
    GcUsb,
}

/// The upper 16 bits of the chip ids section 4.2 publishes: 0x82970100,
/// 0x57020100 and 0x5711C000.
const KNOWN_CHIP_IDS: [u16; 3] = [0x8297, 0x5702, 0x5711];

/// What the chip id in bytes 56–59 says about the product (section 7.1, step 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ChipCheck {
    /// It names the chip the product id stands for.
    Confirmed,
    /// No published value to compare with (IT82950, IT5701, the GC-USB module, an
    /// unknown revision).
    Unknown,
    /// It names another known chip.
    Contradicts,
}

impl Chip {
    /// The product with these USB ids, if it is one of section 2's first table.
    pub(super) fn of(vid: u16, pid: u16) -> Option<Self> {
        match (vid, pid) {
            (ITE, 0x8297) => Some(Chip::It8297),
            (ITE, 0x5702) => Some(Chip::It5702),
            (ITE, 0x5711) => Some(Chip::It5711),
            (ITE, 0x8950) => Some(Chip::It82950),
            (GIGABYTE, 0xA100) => Some(Chip::GcUsb),
            _ => None,
        }
    }

    pub(super) fn variant(self) -> Variant {
        match self {
            Chip::It8297 | Chip::It5702 => Variant::A,
            Chip::It5711 => Variant::B,
            Chip::It82950 => Variant::C,
            Chip::GcUsb => Variant::D,
        }
    }

    /// Its name, for the device's name when the board's isn't known.
    pub(super) fn label(self) -> &'static str {
        match self {
            Chip::It8297 => "IT8297",
            Chip::It5702 => "IT5702",
            Chip::It5711 => "IT5711",
            Chip::It82950 => "IT82950",
            Chip::GcUsb => "GC-USB",
        }
    }

    /// Whether the chip id of an identification block fits this product. The
    /// GC-USB module carries IT5702 silicon, so 0x5702 fits it as well.
    pub(super) fn check_id(self, chip_id: u32) -> ChipCheck {
        let named = (chip_id >> 16) as u16;
        let own: &[u16] = match self {
            Chip::It8297 => &[0x8297],
            Chip::It5702 | Chip::GcUsb => &[0x5702],
            Chip::It5711 => &[0x5711],
            Chip::It82950 => &[],
        };
        if own.contains(&named) && self != Chip::GcUsb {
            ChipCheck::Confirmed
        } else if own.contains(&named) || !KNOWN_CHIP_IDS.contains(&named) {
            ChipCheck::Unknown
        } else {
            ChipCheck::Contradicts
        }
    }

    /// The most LEDs one addressable header may get (section 8): 1000 on headers
    /// labelled D_LED (IT8297, the GC-USB module), the most Gigabyte's manuals allow
    /// (5 A at 5 V) though the controller counts to 1024; 256 on those labelled ARGB_V2
    /// (IT5711, IT82950). Most IT5702 boards have D_LED headers, but 26 have
    /// ARGB_V2 ones, and without a board list Candela can't tell which: 256 there
    /// too, so it never goes past OR's limit for those (question 23).
    pub(super) fn header_cap(self) -> u16 {
        match self {
            Chip::It8297 | Chip::GcUsb => 1000,
            Chip::It5702 | Chip::It5711 | Chip::It82950 => 256,
        }
    }
}

/// Section 2's variants: A = eight slots, up to two addressable outputs; B = the
/// IT5711, eleven slots, up to four headers and two built-in strips; C = the
/// IT82950, two headers on slots 2 and 3; D = the GC-USB module, one connector on
/// slot 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Variant {
    A,
    B,
    C,
    D,
}

impl Variant {
    /// How many slots it has (section 9.1): 0–7, or 0–10 on the IT5711.
    pub(super) fn slot_count(self) -> u8 {
        match self {
            Variant::B => 11,
            Variant::A | Variant::C | Variant::D => 8,
        }
    }

    /// The bits of every slot: `FF 00 00 00`, or `FF 07 00 00` on the IT5711.
    pub(super) fn all_slots(self) -> u32 {
        (1u32 << self.slot_count()) - 1
    }

    /// The code of `slot` (byte 1, section 9.1): 0x20 + slot for 0–7, 0x90 + (slot
    /// − 8) for 8–10.
    pub(super) fn code(self, slot: u8) -> Option<u8> {
        match slot {
            0..=7 => Some(0x20 + slot),
            8..=10 if self == Variant::B => Some(0x90 + slot - 8),
            _ => None,
        }
    }

    /// The slot a code stands for, on this variant.
    pub(super) fn slot_of(self, code: u8) -> Option<u8> {
        (0..self.slot_count()).find(|&s| self.code(s) == Some(code))
    }

    /// Its addressable outputs (section 9.2).
    pub(super) fn outputs(self) -> &'static [Output] {
        match self {
            Variant::A | Variant::C => &[Output::Header1, Output::Header2],
            Variant::B => &Output::ALL,
            Variant::D => &[Output::Header1],
        }
    }
}

/// An addressable output, by its byte in per-LED data (section 9.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Output {
    /// 0x58: the first header (D_LED1, ARGB_V2_1), the GC-USB's connector.
    Header1,
    /// 0x59: the second header.
    Header2,
    /// 0x62: the IT5711's third header.
    Header3,
    /// 0x63: the IT5711's fourth header, where a board has one.
    Header4,
    /// 0x64: the IT5711's first built-in strip (section 9.7).
    Strip1,
    /// 0x65: the IT5711's second built-in strip.
    Strip2,
}

impl Output {
    pub(super) const ALL: [Output; 6] = [
        Output::Header1,
        Output::Header2,
        Output::Header3,
        Output::Header4,
        Output::Strip1,
        Output::Strip2,
    ];

    /// Byte 1 of its per-LED data.
    pub(super) fn byte(self) -> u8 {
        match self {
            Output::Header1 => 0x58,
            Output::Header2 => 0x59,
            Output::Header3 => 0x62,
            Output::Header4 => 0x63,
            Output::Strip1 => 0x64,
            Output::Strip2 => 0x65,
        }
    }

    pub(super) fn from_byte(byte: u8) -> Option<Self> {
        Output::ALL.into_iter().find(|o| o.byte() == byte)
    }

    /// Its bit in the per-LED switch (4.6). Bit 2 (0x04) is unknown and always left
    /// clear.
    pub(super) fn switch_bit(self) -> u8 {
        match self {
            Output::Header1 => 0x01,
            Output::Header2 => 0x02,
            Output::Header3 => 0x08,
            Output::Header4 => 0x10,
            Output::Strip1 => 0x20,
            Output::Strip2 => 0x40,
        }
    }

    /// Its place in [`Output::ALL`].
    pub(super) fn index(self) -> usize {
        Output::ALL.iter().position(|&o| o == self).unwrap_or(0)
    }

    pub(super) fn is_strip(self) -> bool {
        matches!(self, Output::Strip1 | Output::Strip2)
    }
}

/// The LEDs a range code addresses one by one (section 9.6). A code the
/// description doesn't list counts as the smallest range, 32 (question 19).
pub(super) fn range_leds(code: u8) -> u16 {
    match code {
        1 => 64,
        2 => 256,
        3 => 512,
        4 => 1024,
        _ => 32,
    }
}

/// The board values of section 9.7's table (Gigabyte's board information).
const BOARD_VALUES: [u32; 7] = [
    0x0130_01DF,
    0x0150_01DF,
    0x0160_01DF,
    0x0170_01DF,
    0x0260_01DF,
    0x0280_01DF,
    0x3110_01DF,
];

/// The lengths of the IT5711's built-in strips on outputs 0x64 and 0x65, from the
/// firmware series (identification byte 7), its revision (byte 6) and the board
/// value, as section 9.7's table gives them. `None`: unknown, so slot messages
/// only; a 0: that output has no strip. `board` is `None` for a board whose value
/// Candela doesn't know, which takes the "other" rows: that is every board for now
/// (question 24). Where the list under the table says a board has one strip only,
/// the table's lengths are kept (question 24 too).
pub(super) fn strip_lengths(series: u8, revision: u8, board: Option<u32>) -> Option<[u16; 2]> {
    const A: Option<u32> = Some(0x0130_01DF);
    const B: Option<u32> = Some(0x0150_01DF);
    const C: Option<u32> = Some(0x0160_01DF);
    const D: Option<u32> = Some(0x0170_01DF);
    const E: Option<u32> = Some(0x0260_01DF);
    const F: Option<u32> = Some(0x0280_01DF);
    const G: Option<u32> = Some(0x3110_01DF);
    let lengths = match (series, revision, board) {
        (0x00, _, _) => [27, 2],
        (0x02, 0x20, A) => [13, 6],
        (0x02, 0x20, B) => [6, 6],
        (0x02, 0x20, E) => [14, 6],
        (0x02, 0x20, _) => return None,
        (0x02, _, A) => [4, 6],
        (0x02, _, B) => [6, 6],
        (0x02, _, _) => [14, 6],
        (0x03 | 0x08, _, _) => [13, 0],
        (0x05, _, D) => [16, 4],
        (0x05, _, F) => [26, 18],
        (0x05, _, _) => [8, 4],
        (0x06, 0x19 | 0x1D | 0x24, A | G) => [12, 9],
        (0x06, _, _) => [12, 0],
        (0x09, 0x19 | 0x1A, A | G) => [12, 9],
        (0x09, _, _) => [12, 0],
        (0x0B, 0x05, _) => [26, 18],
        (0x0C, 0x06 | 0x08, D) => [16, 4],
        (0x0C, 0x06 | 0x08, F) => [26, 18],
        (0x0C, 0x06, _) => [8, 4],
        (0x0C, 0x08, _) => [10, 4],
        (0x0C, 0x09, C) => [10, 4],
        (0x0C, 0x09, D) => [16, 4],
        (0x0C, 0x09, F) => [26, 18],
        (0x0D, 0x05, C) => [8, 4],
        (0x0D, 0x05, D) => [16, 4],
        (0x0D, 0x05, F) => [26, 18],
        (0x17, 0x01, C) => [9, 5],
        _ => return None,
    };
    Some(lengths)
}

/// The longest each strip is on any board with this firmware series and revision
/// (section 9.7): how long Candela lets the user make a built-in strip whose
/// board it doesn't know, so a board with a longer strip than the "other" row's
/// default can still be set right (built-in strips have fixed lengths, section 8).
pub(super) fn strip_max(series: u8, revision: u8) -> [u16; 2] {
    std::iter::once(None)
        .chain(BOARD_VALUES.map(Some))
        .filter_map(|board| strip_lengths(series, revision, board))
        .fold([0, 0], |max, l| [max[0].max(l[0]), max[1].max(l[1])])
}

/// One zone of a layout: per-LED data on an output, or one static colour through
/// a slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Lane {
    Output(Output),
    Slot(u8),
}

/// Section 9.3: the generic layout of a variant and controller number, in
/// Candela's zone order (addressable outputs first, then the single-colour
/// slots). Section 9.3 knows controllers 0 and 1 only; any other number gets the
/// second controller's layout, slot messages only (question 20).
pub(super) fn generic(variant: Variant, controller: u8) -> Vec<Lane> {
    use Output::*;
    let outputs = |list: &[Output]| list.iter().map(|&o| Lane::Output(o)).collect::<Vec<_>>();
    let slots = |list: &[u8]| list.iter().map(|&s| Lane::Slot(s)).collect::<Vec<_>>();
    match (variant, controller) {
        (Variant::A, 0) => [outputs(&[Header1, Header2]), slots(&[0, 1, 2, 3, 4, 7])].concat(),
        (Variant::A, _) => slots(&[0, 1, 2, 3, 4, 5, 6, 7]),
        (Variant::B, 0) => [
            outputs(&[Header1, Header2, Header3, Header4]),
            slots(&[0, 1, 2, 3, 4, 8, 9, 10]),
        ]
        .concat(),
        (Variant::B, _) => slots(&[0, 1, 2, 3, 4, 8, 9, 10]),
        (Variant::C, _) => outputs(&[Header1, Header2]),
        (Variant::D, _) => outputs(&[Header1]),
    }
}

/// A zone's neutral name (section 9.3), which the user can change.
pub(super) fn lane_name(variant: Variant, lane: Lane) -> String {
    match lane {
        Lane::Output(Output::Header1) if variant == Variant::D => "Addressable connector".into(),
        Lane::Output(Output::Header1) => "Addressable header 1".into(),
        Lane::Output(Output::Header2) => "Addressable header 2".into(),
        Lane::Output(Output::Header3) => "Addressable header 3".into(),
        Lane::Output(Output::Header4) => "Addressable header 4".into(),
        Lane::Output(Output::Strip1) => "Built-in strip 1".into(),
        Lane::Output(Output::Strip2) => "Built-in strip 2".into(),
        Lane::Slot(slot) => format!("Light on slot {slot}"),
    }
}

/// A stable key for a zone's options: the output's byte, or the slot.
pub(super) fn lane_key(lane: Lane) -> String {
    match lane {
        Lane::Output(o) => format!("{:02x}", o.byte()),
        Lane::Slot(slot) => format!("slot{slot}"),
    }
}
