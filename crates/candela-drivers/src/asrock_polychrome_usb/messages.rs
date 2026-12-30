//! The messages of sections 4 and 6, byte for byte, and the replies Candela reads.
//!
//! Offsets in this file are those of the 64 bytes on USB, as the description gives
//! them. A [`Report`] is hidapi's buffer for a write, one byte longer, with the
//! report id 00 in front (section 3): message byte `i` is report byte `i + 1`.
//! Reads give the 64 bytes without an id byte.

/// Bytes of a message on USB, and of a reply.
pub(crate) const MESSAGE_LEN: usize = 64;
/// hidapi's buffer for a write: the report id 00, then the 64 bytes (section 3).
pub(crate) const REPORT_LEN: usize = MESSAGE_LEN + 1;

/// An output report as it goes to hidapi.
pub(crate) type Report = [u8; REPORT_LEN];
/// An input report: the 64 bytes of a reply.
pub(crate) type Reply = [u8; MESSAGE_LEN];

/// First byte 0x10: a zone setting, and with the target and mode bytes below the two
/// live streams (4.2 to 4.4). Only the streams go out.
pub(crate) const SET: u8 = 0x10;
/// First byte 0x11: read a zone's setting (4.5).
pub(crate) const READ_ZONE: u8 = 0x11;
/// First byte 0x14: read a table (4.6).
pub(crate) const READ_TABLE: u8 = 0x14;

/// Byte 2 of the per-LED stream: the whole board (4.3).
pub(crate) const WHOLE_BOARD: u8 = 0xFF;
/// Byte 2 of the zone stream (4.4).
pub(crate) const EVERY_ZONE: u8 = 0x07;
/// Byte 3: one colour per zone (4.4).
pub(crate) const ZONE_STREAM: u8 = 0xE2;
/// Byte 3: the first packet of a per-LED frame (4.3).
pub(crate) const FIRST: u8 = 0xE3;
/// Byte 3: a continuation packet of a per-LED frame (4.3).
pub(crate) const NEXT: u8 = 0xE4;

/// Table 01: the zones present, one bit per zone (4.6).
pub(crate) const ZONE_MASK: u8 = 0x01;
/// Table 02: the LED count of each zone (4.6).
pub(crate) const LED_COUNTS: u8 = 0x02;
/// Table 03: the red/green swap bits, one bit per zone (4.6).
pub(crate) const SWAP_BITS: u8 = 0x03;
/// The only tables Candela reads, in the order it reads them (7.1 step 3).
pub(crate) const TABLES: [u8; 3] = [ZONE_MASK, LED_COUNTS, SWAP_BITS];

/// Zones 00 to 07 (4.1).
pub(crate) const ZONES: usize = 8;
/// The last zone a read may name (11: zones above 07 are not described).
pub(crate) const LAST_ZONE: u8 = 0x07;

/// Packets in every per-LED frame: always 16 (4.3, Candela's form).
pub(crate) const PACKETS: usize = 16;
/// LEDs in the first packet.
pub(crate) const FIRST_LEDS: usize = 18;
/// LEDs in each continuation packet.
pub(crate) const NEXT_LEDS: usize = 19;
/// LEDs a frame holds: 18 + 15 × 19 = 303.
pub(crate) const FRAME_LEDS: usize = FIRST_LEDS + (PACKETS - 1) * NEXT_LEDS;
/// Bytes 4 to 7 of the first packet: 00 00, then 303 low byte first (4.3).
pub(crate) const FIRST_HEAD: [u8; 4] = [0x00, 0x00, 0x2F, 0x01];
/// Where the LEDs start in the first packet.
pub(crate) const FIRST_AT: usize = 8;
/// Where the LEDs start in a continuation packet.
pub(crate) const NEXT_AT: usize = 4;
/// Where the zone stream's eight colours start (4.4).
pub(crate) const COLOURS_AT: usize = 4;
/// Where they end: bytes 28 to 63 are 00.
pub(crate) const COLOURS_END: usize = COLOURS_AT + 3 * ZONES;

/// Byte 3 of a reply: the zone or table a read's reply answers (section 5).
pub(crate) const ANSWERS: usize = 3;

/// A report whose message starts with `head`, 00 after it.
fn report(head: &[u8]) -> Report {
    let mut r = [0u8; REPORT_LEN];
    r[1..=head.len()].copy_from_slice(head);
    r
}

/// `14 00 tt`: read table `tt` (4.6, 13 G1 to G3).
pub(crate) fn read_table(table: u8) -> Report {
    report(&[READ_TABLE, 0x00, table])
}

/// `11 00 zz`: read zone `zz`'s stored setting (4.5, 13 G4).
pub(crate) fn read_zone(zone: u8) -> Report {
    report(&[READ_ZONE, 0x00, zone])
}

/// Where LED `n` of a per-LED frame sits (4.3): its packet, 0 being the first, and
/// its offset in that packet's 64 bytes.
pub(crate) fn led_at(n: usize) -> (usize, usize) {
    if n < FIRST_LEDS {
        (0, FIRST_AT + 3 * n)
    } else {
        let k = n - FIRST_LEDS;
        (1 + k / NEXT_LEDS, NEXT_AT + 3 * (k % NEXT_LEDS))
    }
}

/// The 16 packets of a per-LED frame (4.3, 13 G5 to G7): `leds` are the frame's
/// LEDs in order, three bytes each as they go out (4.8). The slots after them stay
/// 00; a frame holds at most 303, and LEDs past that are left out.
pub(crate) fn frame(leds: &[[u8; 3]]) -> [Report; PACKETS] {
    let mut packets = [report(&[SET, 0x00, WHOLE_BOARD, NEXT]); PACKETS];
    let first = &mut packets[0];
    first[1..5].copy_from_slice(&[SET, 0x00, WHOLE_BOARD, FIRST]);
    first[5..9].copy_from_slice(&FIRST_HEAD);
    for (n, led) in leds.iter().take(FRAME_LEDS).enumerate() {
        let (packet, at) = led_at(n);
        packets[packet][1 + at..4 + at].copy_from_slice(led);
    }
    packets
}

/// The zone stream (4.4, 13 G8): one colour for each of zones 00 to 07, three bytes
/// each as they go out (4.8).
pub(crate) fn zone_colours(colours: &[[u8; 3]; ZONES]) -> Report {
    let mut r = report(&[SET, 0x00, EVERY_ZONE, ZONE_STREAM]);
    for (zone, colour) in colours.iter().enumerate() {
        let at = 1 + COLOURS_AT + 3 * zone;
        r[at..at + 3].copy_from_slice(colour);
    }
    r
}

/// Whether `reply` answers a read of zone or table `target`: its byte 3 (section 5).
pub(crate) fn answers(reply: &[u8], target: u8) -> bool {
    reply.get(ANSWERS) == Some(&target)
}

/// The three tables as the board stores them (4.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Tables {
    /// Table 01, byte 4: the zones present, bit n for zone n.
    pub mask: u8,
    /// Table 02, bytes 4 to 11: the LED count of zones 00 to 07; 0x1E marks a zone
    /// the board doesn't have.
    pub counts: [u8; ZONES],
    /// Table 03, byte 4: the red/green swap bits, bit n for zone n.
    pub swap: u8,
}

impl Tables {
    /// The tables from the replies to `14 00 01`, `14 00 02` and `14 00 03`.
    pub(crate) fn from_replies(mask: &Reply, counts: &Reply, swap: &Reply) -> Tables {
        let mut c = [0u8; ZONES];
        c.copy_from_slice(&counts[4..4 + ZONES]);
        Tables {
            mask: mask[4],
            counts: c,
            swap: swap[4],
        }
    }
}

/// A zone's stored effect, from the reply to `11 00 zz`: byte 4 (4.5).
pub(crate) fn stored_effect(reply: &Reply) -> u8 {
    reply[4]
}

/// The name of a stored effect (4.2); `None` for values outside the list, which a
/// reply may carry (4.5).
pub(crate) fn effect_name(effect: u8) -> Option<&'static str> {
    Some(match effect {
        0x00 => "off",
        0x01 => "static",
        0x02 => "breathing",
        0x03 => "strobe",
        0x04 => "colour cycle",
        0x05 => "random",
        0x06 => "music",
        0x07 => "wave",
        0x08 => "spring",
        0x09 => "stack",
        0x0A => "cram",
        0x0B => "scan",
        0x0C => "neon",
        0x0D => "water",
        0x0E => "rainbow",
        _ => return None,
    })
}

/// Whether a zone's effect shows a program streaming to it: E2 or E3 (4.5).
pub(crate) fn streaming(effect: u8) -> bool {
    matches!(effect, ZONE_STREAM | FIRST)
}
