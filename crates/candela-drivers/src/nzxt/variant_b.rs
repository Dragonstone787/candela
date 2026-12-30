//! Variant B, the Krakens from the X53 on (section 4.2): 64-byte messages whose
//! first byte is the command. The firmware and accessory reads and the per-LED
//! frames are D's ([`super::variant_de`]); this module holds what only the Krakens
//! send and answer: the start messages, the status, the duty table and the screen
//! information.

use super::models::Variant;

/// Every message is 64 bytes.
pub(crate) const LEN: usize = 64;

/// The two start messages, in this order (golden packets 3 and 4): status every
/// 0.5 s (interval 01, as LC and LT use), then `70 01`.
pub(crate) fn start() -> [[u8; LEN]; 2] {
    let mut first = [0u8; LEN];
    first[..5].copy_from_slice(&[0x70, 0x02, 0x01, 0xB8, 0x01]);
    let mut second = [0u8; LEN];
    second[..2].copy_from_slice(&[0x70, 0x01]);
    [first, second]
}

/// Asks a BZ or BN cooler for its status (golden packet 5).
pub(crate) fn status_request() -> [u8; LEN] {
    head([0x74, 0x01])
}

/// Asks a BZ or BN cooler about its screen (golden packet 28).
pub(crate) fn screen_request() -> [u8; LEN] {
    head([0x30, 0x01])
}

fn head(bytes: [u8; 2]) -> [u8; LEN] {
    let mut m = [0u8; LEN];
    m[..2].copy_from_slice(&bytes);
    m
}

/// Command byte of a duty table.
pub(crate) const TABLE: u8 = 0x72;
/// A table's channel byte.
pub(crate) const PUMP: u8 = 0x01;
pub(crate) const FAN: u8 = 0x02;
/// A table holds the duty for every degree from 20 to 59 °C.
pub(crate) const POINTS: usize = 40;
/// Where the duties start in a table message.
pub(crate) const DUTIES: usize = 4;

/// The two flag bytes after a table's channel: 00 00 on the X and Z, and on the
/// newer coolers 01 00 for the pump and 01 01 for the fan (4.2).
pub(crate) fn flags(variant: Variant, channel: u8) -> [u8; 2] {
    match (variant, channel) {
        (Variant::Bn, FAN) => [0x01, 0x01],
        (Variant::Bn, _) => [0x01, 0x00],
        _ => [0x00, 0x00],
    }
}

/// A duty table for `channel` on a cooler of `variant` (golden packets 8 to 10).
pub(crate) fn table(variant: Variant, channel: u8, duties: &[u8; POINTS]) -> [u8; LEN] {
    let mut m = [0u8; LEN];
    m[0] = TABLE;
    m[1] = channel;
    m[2..4].copy_from_slice(&flags(variant, channel));
    m[DUTIES..DUTIES + POINTS].copy_from_slice(duties);
    m
}

/// The liquid temperature in a status report.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Liquid {
    Celsius(f32),
    /// Bytes 15 and 16 both FF: the sensor failed (section 5).
    Fault,
}

/// A status report (`75 01` or `75 02`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Status {
    pub liquid: Liquid,
    pub pump_rpm: u16,
    pub pump_duty: u8,
    /// The fan's speed and duty, on the coolers with a fan channel.
    pub fan: Option<(u16, u8)>,
}

/// The first bytes of a status report.
pub(crate) fn is_status(msg: &[u8]) -> bool {
    msg.len() >= 2 && msg[0] == 0x75 && matches!(msg[1], 0x01 | 0x02)
}

/// Reads a status report; `fan`: the cooler has a fan channel (BZ, BN). Reports
/// shorter than 20 bytes are ignored, as LT ignores them.
pub(crate) fn parse_status(msg: &[u8], fan: bool) -> Option<Status> {
    if !is_status(msg) || msg.len() < 20 {
        return None;
    }
    let liquid = if msg[15] == 0xFF && msg[16] == 0xFF {
        Liquid::Fault
    } else {
        let tenths = if msg[16] <= 9 { msg[16] } else { 0 };
        Liquid::Celsius(f32::from(msg[15]) + f32::from(tenths) / 10.0)
    };
    Some(Status {
        liquid,
        pump_rpm: u16::from_le_bytes([msg[17], msg[18]]),
        pump_duty: msg[19],
        fan: (fan && msg.len() >= 26).then(|| (u16::from_le_bytes([msg[23], msg[24]]), msg[25])),
    })
}

/// The screen as the `31 01` reply describes it (section 10).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Screen {
    pub width: u16,
    pub height: u16,
    /// Shown only, never set.
    pub brightness: u8,
    /// In steps of 90°.
    pub rotation: u8,
}

/// Reads a `31 01` reply.
pub(crate) fn parse_screen(msg: &[u8]) -> Option<Screen> {
    if msg.len() < 27 || msg[..2] != [0x31, 0x01] {
        return None;
    }
    Some(Screen {
        width: u16::from_le_bytes([msg[20], msg[21]]),
        height: u16::from_le_bytes([msg[22], msg[23]]),
        brightness: msg[24],
        rotation: msg[26],
    })
}
