//! Variant R (sections 3.2, 4.3 and 5): output reports with a report id, each
//! answered by an acknowledgement `FF 01`. Identity `10 01` (reply `11 01`),
//! start `44 01 NN 00`, chunks `44 02 II 00` with 20 colours each.

use super::models::Acked;
use super::{Pipe, Report};
use candela_core::Rgb;

/// The report length when the descriptor declares none (section 3.2: 64 bytes
/// for the QuadCast 2 S, the Rise 75 and the Haste 2 Core receiver).
pub(super) const DEFAULT_LEN: usize = 64;
pub(super) const IDENTITY: u8 = 0x10;
pub(super) const FRAME: u8 = 0x44;
/// The colours one chunk carries.
pub(super) const PER_CHUNK: u16 = 20;

/// The report lengths of the collection (section 3.2: what it declares).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Lengths {
    pub identity: usize,
    pub frame: usize,
}

impl Lengths {
    pub const DEFAULT: Lengths = Lengths {
        identity: DEFAULT_LEN,
        frame: DEFAULT_LEN,
    };
}

fn report(len: usize, head: &[u8]) -> Report {
    let mut bytes = vec![0u8; len.max(head.len())];
    bytes[..head.len()].copy_from_slice(head);
    Report {
        pipe: Pipe::Output,
        bytes,
    }
}

/// The identity request `10 01`.
pub(super) fn identity(len: &Lengths) -> Report {
    report(len.identity, &[IDENTITY, 0x01])
}

/// The start message: `44 01`, the number of chunks, `00`.
pub(super) fn start(a: &Acked, len: &Lengths) -> Report {
    report(len.frame, &[FRAME, 0x01, a.chunks, 0x00])
}

/// Chunk `i`: `44 02 II 00`, then slots 20·i to 20·i + 19 as red, green, blue;
/// the places after the device's last slot stay 00.
pub(super) fn chunk(a: &Acked, i: u8, colours: &[Rgb], len: &Lengths) -> Report {
    let mut r = report(len.frame, &[FRAME, 0x02, i, 0x00]);
    for j in 0..PER_CHUNK {
        let slot = PER_CHUNK * u16::from(i) + j;
        if slot >= a.slots {
            break;
        }
        let c = colours
            .get(usize::from(slot))
            .copied()
            .unwrap_or(Rgb::BLACK);
        let at = 4 + 3 * usize::from(j);
        r.bytes[at..at + 3].copy_from_slice(&[c.r, c.g, c.b]);
    }
    r
}

/// What an acknowledgement says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ack {
    Accepted,
    /// Anything but 00: stop the frame and send it whole later (section 5).
    Refused(u8),
}

/// The acknowledgement of `request` in `report`, if it is one: `FF 01`, the
/// request's report id at 14 and its second byte at 15, the result at 16.
pub(super) fn ack(report: &[u8], request: &[u8]) -> Option<Ack> {
    if report.len() < 17 || report[..2] != [0xFF, 0x01] || request.len() < 2 {
        return None;
    }
    if report[14] != request[0] || report[15] != request[1] {
        return None;
    }
    Some(match report[16] {
        0 => Ack::Accepted,
        code => Ack::Refused(code),
    })
}

/// The identity block (sections 4.3 and 10.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Identity {
    pub vid: u16,
    pub pid: u16,
    /// Written as four hex digits: 13 61 is 6113.
    pub firmware: u16,
    pub layout: u8,
    pub leds: u8,
}

impl Identity {
    pub fn firmware_text(&self) -> String {
        format!("{:04X}", self.firmware)
    }
}

/// The identity reply `11 01` in `report`, if it is one.
pub(super) fn identity_reply(report: &[u8]) -> Option<Identity> {
    if report.len() < 55 || report[..2] != [0x11, 0x01] {
        return None;
    }
    let word = |at: usize| u16::from_le_bytes([report[at], report[at + 1]]);
    Some(Identity {
        vid: word(35),
        pid: word(41),
        firmware: word(43),
        layout: report[52],
        leds: report[54],
    })
}

/// Section 11 for variant R: only `10 01`, `44 01` with the device's chunk
/// count and its chunks `44 02`, at the declared lengths, zero-padded.
pub(super) fn check(a: &Acked, len: &Lengths, r: &Report) -> Result<(), String> {
    if r.pipe != Pipe::Output {
        return Err("variant R sends output reports only".into());
    }
    let b = &r.bytes;
    let zero_from = |from: usize| b.get(from..).is_some_and(|t| t.iter().all(|&x| x == 0));
    match (b.first().copied(), b.get(1).copied()) {
        (Some(IDENTITY), Some(0x01)) => {
            if b.len() != len.identity || !zero_from(2) {
                return Err("the identity request is 10 01 and nothing else".into());
            }
            Ok(())
        }
        (Some(FRAME), Some(0x01)) => {
            if b.len() != len.frame || b[2] != a.chunks || !zero_from(3) {
                return Err(format!(
                    "the start message is 44 01 {:02X} 00 for this device",
                    a.chunks
                ));
            }
            Ok(())
        }
        (Some(FRAME), Some(0x02)) => {
            if b.len() != len.frame || b.len() < 64 {
                return Err("a chunk has the declared report length".into());
            }
            let i = b[2];
            if i >= a.chunks || b[3] != 0 {
                return Err(format!("chunk {i:02X} is not one of this device's"));
            }
            for j in 0..PER_CHUNK {
                let slot = PER_CHUNK * u16::from(i) + j;
                let at = 4 + 3 * usize::from(j);
                if slot >= a.slots && b[at..at + 3].iter().any(|&x| x != 0) {
                    return Err(format!(
                        "slot {slot} is not one of this device's {} slots",
                        a.slots
                    ));
                }
            }
            if !zero_from(4 + 3 * usize::from(PER_CHUNK)) {
                return Err("a chunk carries 20 colours and nothing after them".into());
            }
            Ok(())
        }
        (Some(id), second) => Err(format!(
            "{id:02X} {:02X}: variant R sends only 10 01, 44 01 and 44 02 (40, 42, 44 03, 44 04 \
             and 32 belong to stored settings, brightness and DPI)",
            second.unwrap_or(0)
        )),
        (None, _) => Err("an empty report".into()),
    }
}
