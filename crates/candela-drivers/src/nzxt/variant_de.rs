//! Variants D and E, the HUE 2 family and the H1 V2 (section 4.4): 64-byte
//! messages like B's. The firmware and accessory reads and the per-LED frames are
//! the same on the Krakens from the X53 on (4.2), which use them from here.

use super::models::Variant;
use candela_core::Rgb;

/// Every message is 64 bytes.
pub(crate) const LEN: usize = 64;

fn head(bytes: &[u8]) -> [u8; LEN] {
    let mut m = [0u8; LEN];
    m[..bytes.len()].copy_from_slice(bytes);
    m
}

/// Asks for the firmware version (golden packet 1); B, D and E.
pub(crate) fn firmware_request() -> [u8; LEN] {
    head(&[0x10, 0x01])
}

/// The firmware version in a `11 01` reply: bytes 17, 18 and 19 (golden packet 2).
pub(crate) fn parse_firmware(msg: &[u8]) -> Option<[u8; 3]> {
    (msg.len() >= 20 && msg[..2] == [0x11, 0x01]).then(|| [msg[17], msg[18], msg[19]])
}

/// Asks what lighting accessories hang on each channel; BX, BZ and D.
pub(crate) fn accessories_request() -> [u8; LEN] {
    head(&[0x20, 0x03])
}

/// Accessory slots per channel in a `21 03` reply.
pub(crate) const SLOTS: usize = 6;
/// The most channels a reply can describe in its 64 bytes.
const MAX_CHANNELS: usize = (LEN - 15) / SLOTS;

/// The accessories of a `21 03` reply (golden packets 11 and 13): per channel, the
/// ids of its six slots in chain order, 00 for an empty slot.
pub(crate) fn parse_accessories(msg: &[u8]) -> Option<Vec<[u8; SLOTS]>> {
    if msg.len() < LEN || msg[..2] != [0x21, 0x03] {
        return None;
    }
    let channels = usize::from(msg[14]).min(MAX_CHANNELS);
    Some(
        (0..channels)
            .map(|c| {
                let at = 15 + SLOTS * c;
                let mut ids = [0u8; SLOTS];
                ids.copy_from_slice(&msg[at..at + SLOTS]);
                ids
            })
            .collect(),
    )
}

/// The update interval for the devices with fans: 1 s, code 03 on D (golden packet
/// 15), code 01 on the H1 V2 (E), as LC, its only public driver, sends it (question
/// 30).
pub(crate) fn interval(variant: Variant) -> [u8; LEN] {
    let code = if variant == Variant::E { 0x01 } else { 0x03 };
    head(&[0x60, 0x02, 0x01, 0xE8, code, 0x01, 0xE8, code])
}

/// Fan detection (golden packet 16). It resets the duties.
pub(crate) fn detection() -> [u8; LEN] {
    head(&[0x60, 0x03])
}

/// The fan type of channels 1–8 in a `61 03` reply (golden packet 17): 0 none,
/// 1 DC, 2 PWM.
pub(crate) fn parse_detection(msg: &[u8]) -> Option<[u8; 8]> {
    if msg.len() < 24 || msg[..2] != [0x61, 0x03] {
        return None;
    }
    let mut types = [0u8; 8];
    types.copy_from_slice(&msg[16..24]);
    Some(types)
}

/// The bit of channel `channel` (from 0) in a channel mask.
pub(crate) const fn mask(channel: usize) -> u8 {
    1 << channel
}

/// Fan channel `channel` (from 0) at `duty` %: its bit in the mask, its duty in
/// its slot, zero in the others (golden packet 18).
pub(crate) fn duty(channel: usize, duty: u8) -> [u8; LEN] {
    let mut m = head(&[0x62, 0x01, mask(channel)]);
    m[3 + channel] = duty;
    m
}

/// LEDs a channel takes, and how many a colour message carries.
pub(crate) const MAX_LEDS: usize = 40;
pub(crate) const LEDS_PER_MESSAGE: usize = 20;

/// Command bytes of the per-LED messages.
pub(crate) const FIRST_COLOURS: [u8; 2] = [0x22, 0x10];
pub(crate) const SECOND_COLOURS: [u8; 2] = [0x22, 0x11];
pub(crate) const APPLY: [u8; 2] = [0x22, 0xA0];

/// The apply message for the channels in `mask`: static per-LED colours (mode
/// 01), with bytes 7 and 10 as one source sends them on every device (28 and
/// 80). The other source's 00/64 or 08/80 are the fallback if a device shows
/// only part of a channel with these (question 4); Candela doesn't switch by
/// itself.
pub(crate) fn apply(mask: u8) -> [u8; LEN] {
    head(&[
        APPLY[0], APPLY[1], mask, 0x00, 0x01, 0x00, 0x00, 0x28, 0x00, 0x00, 0x80, 0x00, 0x32, 0x00,
        0x00, 0x01,
    ])
}

/// One channel's frame (golden packets 12 and 14): its first 20 LEDs, the next
/// 20 only when it has more, both in green-red-blue order, then the apply
/// message. At most 40 LEDs.
pub(crate) fn frame(mask: u8, colors: &[Rgb]) -> Vec<[u8; LEN]> {
    let colors = &colors[..colors.len().min(MAX_LEDS)];
    let mut out = Vec::with_capacity(3);
    for (part, command) in [FIRST_COLOURS, SECOND_COLOURS].into_iter().enumerate() {
        let start = part * LEDS_PER_MESSAGE;
        if part > 0 && colors.len() <= start {
            break;
        }
        let mut m = head(&[command[0], command[1], mask, 0x00]);
        for (i, c) in colors.iter().skip(start).take(LEDS_PER_MESSAGE).enumerate() {
            m[4 + 3 * i..7 + 3 * i].copy_from_slice(&[c.g, c.r, c.b]);
        }
        out.push(m);
    }
    out.push(apply(mask));
    out
}

/// A `67 02` status: each channel's fan type, speed and duty (golden packet 19).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Speeds {
    pub types: [u8; 8],
    pub rpm: [u16; 8],
    pub duty: [u8; 8],
}

pub(crate) fn parse_speeds(msg: &[u8]) -> Option<Speeds> {
    if msg.len() < 48 || msg[..2] != [0x67, 0x02] {
        return None;
    }
    let mut s = Speeds {
        types: [0; 8],
        rpm: [0; 8],
        duty: [0; 8],
    };
    s.types.copy_from_slice(&msg[16..24]);
    for n in 0..8 {
        s.rpm[n] = u16::from_le_bytes([msg[24 + 2 * n], msg[25 + 2 * n]]);
    }
    s.duty.copy_from_slice(&msg[40..48]);
    Some(s)
}

/// A `67 04` status: each channel's voltage and current.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Electrical {
    pub millivolts: [u16; 8],
    pub milliamps: [u16; 8],
}

pub(crate) fn parse_electrical(msg: &[u8]) -> Option<Electrical> {
    if msg.len() < 56 || msg[..2] != [0x67, 0x04] {
        return None;
    }
    let mut e = Electrical {
        millivolts: [0; 8],
        milliamps: [0; 8],
    };
    for n in 0..8 {
        e.millivolts[n] = u16::from_le_bytes([msg[24 + 2 * n], msg[25 + 2 * n]]);
        e.milliamps[n] = u16::from_le_bytes([msg[40 + 2 * n], msg[41 + 2 * n]]);
    }
    Some(e)
}

/// The H1 V2's `75 02` status (golden packet 20).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CaseStatus {
    pub pump_rpm: u16,
    /// Control mode of fans 1 and 2: 0 none, 1 DC, 2 PWM.
    pub modes: [u8; 2],
    pub rpm: [u16; 2],
    pub duty: [u8; 2],
}

pub(crate) fn parse_case_status(msg: &[u8]) -> Option<CaseStatus> {
    if msg.len() < 31 || msg[..2] != [0x75, 0x02] {
        return None;
    }
    Some(CaseStatus {
        pump_rpm: u16::from_le_bytes([msg[17], msg[18]]),
        modes: [msg[21], msg[22]],
        rpm: [
            u16::from_le_bytes([msg[23], msg[24]]),
            u16::from_le_bytes([msg[28], msg[29]]),
        ],
        duty: [msg[25], msg[30]],
    })
}
