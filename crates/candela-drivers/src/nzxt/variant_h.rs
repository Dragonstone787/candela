//! Variant H, the Control Hub (part 2, section 4.6): part 1's D fan duty, with a
//! start line, a firmware read and a status of its own. Its lighting messages aren't
//! here: none that a public driver sends is known not to be stored (part 2,
//! question 30).

use super::variant_de::LEN;

/// Fan channels in a hub's status.
pub(crate) const FANS: usize = 5;

fn head(bytes: &[u8]) -> [u8; LEN] {
    let mut m = [0u8; LEN];
    m[..bytes.len()].copy_from_slice(bytes);
    m
}

/// The start line: the status interval, as part 1's D start (part 2, section 6).
/// No reply.
pub(crate) fn start() -> [u8; LEN] {
    head(&[0x60, 0x02, 0x01, 0xE8, 0x01, 0x01, 0xE8, 0x01])
}

/// Asks for the firmware version: `10 02`, not D's `10 01`.
pub(crate) fn firmware_request() -> [u8; LEN] {
    head(&[0x10, 0x02])
}

/// The firmware version in an `11 02` reply: bytes 17, 18 and 19 (golden packet
/// 12).
pub(crate) fn parse_firmware(msg: &[u8]) -> Option<[u8; 3]> {
    (msg.len() >= 20 && msg[..2] == [0x11, 0x02]).then(|| [msg[17], msg[18], msg[19]])
}

/// The first bytes of a hub's status: `67 02` as LC reads it, or `67 01` as the
/// one published capture shows it; both are read alike (†, section 4.6).
pub(crate) fn is_status(msg: &[u8]) -> bool {
    msg.len() >= 2 && msg[0] == 0x67 && matches!(msg[1], 0x01 | 0x02)
}

/// A hub's status (golden packet 12).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Status {
    /// Each fan's control mode: 0 nothing connected, 1 DC, 2 PWM.
    pub modes: [u8; FANS],
    pub rpm: [u16; FANS],
    /// The duty the hub reports, in %.
    pub duty: [u8; FANS],
    /// Noise in dB.
    pub noise: u8,
}

/// Reads a status: modes at bytes 16–20, speeds at 24–33 (low byte first), duties
/// at 40–44 and the noise at 56.
pub(crate) fn parse_status(msg: &[u8]) -> Option<Status> {
    if !is_status(msg) || msg.len() < 57 {
        return None;
    }
    let mut s = Status {
        modes: [0; FANS],
        rpm: [0; FANS],
        duty: [0; FANS],
        noise: msg[56],
    };
    s.modes.copy_from_slice(&msg[16..16 + FANS]);
    for n in 0..FANS {
        s.rpm[n] = u16::from_le_bytes([msg[24 + 2 * n], msg[25 + 2 * n]]);
    }
    s.duty.copy_from_slice(&msg[40..40 + FANS]);
    Some(s)
}
