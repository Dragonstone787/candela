//! What a board has: the zones a frame carries and their LED counts, from the three
//! tables (4.6, 7.1 step 4) or, for the five boards of SignalRGB's table, from the
//! description (2.2); what each zone is called (4.1); and the products this driver
//! never opens (2.3).

use super::messages::{Tables, ZONES};

/// A count of 0x1E (30) in table 02 marks a zone the board doesn't have (4.6).
pub(crate) const NO_ZONE: u8 = 0x1E;

/// ARGB headers 1 and 2 (4.1).
const ARGB: [usize; 2] = [2, 3];
/// Zone 07: the audio cover's LEDs on older boards, a third ARGB header on newer
/// ones (4.1).
const ZONE_07: usize = 7;

/// A board whose zones and counts the description gives (2.2: SignalRGB's table),
/// matched by its exact DMI board name.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct KnownBoard {
    pub name: &'static str,
    /// Zones 00 to 07; 0 means no such zone.
    pub counts: [u8; ZONES],
}

/// The five boards of SignalRGB's table (2.2). Their ARGB counts of 80 assume the
/// user stored 80 LEDs per header in ASRock's app.
///
/// The names are written as the description writes them; whether each is the
/// baseboard product string byte for byte is open question 14. A name that doesn't
/// match only means the board's own tables are used, as on any other board. When
/// the board stores another count for an ARGB header than the table, the frame still
/// follows the table, as 7.1 step 4 says, although 7.3 asks for the stored counts;
/// which of the two the controller goes by is open question 15. The device's notes
/// name each such header and ask for the table's count to be stored.
pub(crate) const KNOWN: [KnownBoard; 5] = [
    KnownBoard {
        name: "X570 Taichi Razer Edition",
        counts: [1, 1, 80, 80, 30, 7, 12, 0],
    },
    KnownBoard {
        name: "B550M Steel Legend",
        counts: [1, 1, 80, 80, 5, 7, 8, 0],
    },
    KnownBoard {
        name: "B650M Pro RS WiFi",
        counts: [1, 0, 80, 80, 0, 0, 3, 80],
    },
    KnownBoard {
        name: "X870E Nova WiFi",
        counts: [1, 0, 80, 80, 0, 15, 10, 80],
    },
    KnownBoard {
        name: "X870 Steel Legend WiFi",
        counts: [1, 0, 80, 80, 6, 0, 0, 80],
    },
];

/// The board of [`KNOWN`] with exactly this DMI board name (spaces around it
/// aside), if any.
pub(crate) fn known(board: Option<&str>) -> Option<&'static KnownBoard> {
    let board = board?.trim();
    KNOWN.iter().find(|k| k.name == board)
}

/// Each zone's LED count in a frame, 0 for the zones the board doesn't have (7.1
/// step 4): a zone is there when its mask bit is set and its count is neither 0x1E
/// nor 00; a board of [`KNOWN`] takes its counts from there instead.
pub(crate) fn frame_counts(tables: &Tables, known: Option<&KnownBoard>) -> [u8; ZONES] {
    if let Some(k) = known {
        return k.counts;
    }
    let mut out = [0u8; ZONES];
    for (zone, out) in out.iter_mut().enumerate() {
        let count = tables.counts[zone];
        if tables.mask & (1 << zone) != 0 && count != NO_ZONE && count != 0 {
            *out = count;
        }
    }
    out
}

/// The ARGB headers whose count stored on the board differs from a known board's
/// table: `(zone, stored)`. The frame follows the table (7.1 step 4), so their
/// colours may land on the wrong LEDs until the user stores the table's count in
/// ASRock's app.
pub(crate) fn known_mismatches(tables: &Tables, known: &KnownBoard) -> Vec<(usize, u8)> {
    ARGB.into_iter()
        .chain([ZONE_07])
        .filter(|&z| known.counts[z] > 0 && tables.counts[z] != known.counts[z])
        .map(|z| (z, tables.counts[z]))
        .collect()
}

/// What a zone is called (4.1). `third_argb`: zone 07 is known to be a third ARGB
/// header (a board of [`KNOWN`] that has it); otherwise it may be the audio LEDs:
/// the tables don't tell the two apart (open question 19), so the name says both and
/// the zone takes a user's count like an ARGB header, up to its stored count.
pub(crate) fn zone_name(zone: usize, third_argb: bool) -> &'static str {
    match zone {
        0 => "12 V RGB header 1",
        1 => "12 V RGB header 2",
        2 => "ARGB header 1",
        3 => "ARGB header 2",
        4 => "Chipset",
        5 => "I/O cover",
        6 => "Board strip",
        _ if third_argb => "ARGB header 3",
        _ => "ARGB header 3 or audio LEDs",
    }
}

/// Whether a zone takes the user's LED count, up to the count stored on the board:
/// the ARGB headers, and zone 07, which is one on newer boards (4.1).
pub(crate) fn addressable(zone: usize) -> bool {
    ARGB.contains(&zone) || zone == ZONE_07
}

/// Whether a zone shows one colour: the 12 V headers (4.1, 9).
pub(crate) fn one_colour(zone: usize) -> bool {
    zone < 2
}

/// The default order of a zone's colours (4.8): its swap bit set, red, green, blue
/// (`true`); clear, green, red, blue.
pub(crate) fn red_first(swap: u8, zone: usize) -> bool {
    swap & (1 << zone) != 0
}

/// Ids this driver never opens (2.3), with what they are. None of them is in
/// [`super::SUPPORTED`], so detection never matches them; [`super::identify`] refuses
/// them as well, for a device rule that would name one.
pub(crate) const NEVER_OPENED: [(u16, u16, &str); 3] = [
    (
        0x26CE,
        0x01A4,
        "ASRock's LED dongle: another protocol, and it saves every write",
    ),
    (
        0x26CE,
        0x01C4,
        "ASRock's monitor with lighting: another protocol",
    ),
    (
        0x0416,
        0x3F00,
        "a controller in Nuvoton's boot loader: firmware programming only",
    ),
];
