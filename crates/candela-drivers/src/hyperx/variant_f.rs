//! Variant F (sections 3.1, 4.1 and 4.2): a start message `04 F2 … NN`, then NN
//! colour messages of sixteen slots `81 R G B`, all feature reports without a
//! report id. Nothing comes back.

use super::models::Stream;
use super::{Pipe, Report};
use candela_core::Rgb;

/// Bytes of a message; hidapi's buffer is one longer, its byte 0 the report id 00.
pub(super) const LEN: usize = 64;
/// A slot's marker.
const MARK: u8 = 0x81;
/// The QuadCast 2's full brightness, in the red byte (section 9.1).
pub(super) const FULL: u8 = 0xF2;

fn report(message: impl FnOnce(&mut [u8])) -> Report {
    let mut bytes = vec![0u8; LEN + 1];
    message(&mut bytes[1..]);
    Report {
        pipe: Pipe::Feature,
        bytes,
    }
}

/// The start message: `04 F2`, the number of colour messages in byte 8.
pub(super) fn start(s: &Stream) -> Report {
    report(|m| {
        m[0] = 0x04;
        m[1] = 0xF2;
        m[8] = s.count;
    })
}

/// Colour message `n` (from 0): slots 16n to 16n + 15, each `81 R G B` while
/// it is one of the device's, `colours` by slot. A message past the device's
/// last slot is one black slot (OR's form, section 4.2).
pub(super) fn colours(s: &Stream, n: u8, colours: &[Rgb]) -> Report {
    report(|m| {
        let first = 16 * u16::from(n);
        if first >= s.slots {
            m[0] = MARK;
        }
        for k in 0..16u16 {
            let slot = first + k;
            if slot >= s.slots {
                break;
            }
            let c = colours
                .get(usize::from(slot))
                .copied()
                .unwrap_or(Rgb::BLACK);
            let at = 4 * usize::from(k);
            m[at..at + 4].copy_from_slice(&[MARK, c.r, c.g, c.b]);
        }
        if s.count_in_colour {
            m[8] = s.count;
        }
    })
}

/// The QuadCast 2's light for a colour: its brightness (the largest component)
/// scaled to 00–F2 in the red byte, green and blue 00 (section 9.1).
pub(super) fn brightness(c: Rgb) -> Rgb {
    let v = u16::from(c.r.max(c.g).max(c.b));
    Rgb::new(((v * u16::from(FULL) + 127) / 255) as u8, 0, 0)
}

/// Section 11 for variant F: only the start message and the colour messages it
/// announced, in order, each in the device's own shape. `next`: the colour
/// message expected next (`None`: a start message is). Returns what is expected
/// after `r`.
pub(super) fn check(
    s: &Stream,
    brightness_only: bool,
    next: Option<u8>,
    r: &Report,
) -> Result<Option<u8>, String> {
    if r.pipe != Pipe::Feature || r.bytes.len() != LEN + 1 || r.bytes[0] != 0 {
        return Err("variant F sends 64-byte feature reports without a report id only".into());
    }
    let m = &r.bytes[1..];
    match m[0] {
        0x04 => {
            if m[1] != 0xF2 {
                return Err(format!(
                    "04 {:02X} is not the start message 04 F2 (04 02, 04 05, 04 23, 04 53 and \
                     04 FD belong to stored settings)",
                    m[1]
                ));
            }
            if m[2..8].iter().any(|&b| b != 0) || m[9..].iter().any(|&b| b != 0) {
                return Err("the start message 04 F2 has nothing but its count".into());
            }
            if m[8] != s.count {
                return Err(format!(
                    "the start message announces {:02X} colour messages, this device takes {:02X}",
                    m[8], s.count
                ));
            }
            Ok(Some(0))
        }
        MARK => {
            let n = next.ok_or("a colour message goes out only after a start message")?;
            if n >= s.messages {
                return Err("more colour messages than the start message announced".into());
            }
            check_colours(s, brightness_only, n, m)?;
            Ok(Some(n + 1))
        }
        b => Err(format!(
            "{b:02X}: variant F sends only the start message 04 F2 and colour messages"
        )),
    }
}

fn check_colours(s: &Stream, brightness_only: bool, n: u8, m: &[u8]) -> Result<(), String> {
    let first = 16 * u16::from(n);
    for k in 0..16u16 {
        let slot = first + k;
        let at = 4 * usize::from(k);
        let bytes = &m[at..at + 4];
        let empty = if first >= s.slots && k == 0 {
            // OR's one black slot of a message past the last slot.
            bytes == [MARK, 0, 0, 0]
        } else if s.count_in_colour && at == 8 {
            bytes == [s.count, 0, 0, 0]
        } else {
            bytes == [0, 0, 0, 0]
        };
        if slot >= s.slots {
            if !empty {
                return Err(format!(
                    "slot {slot} is not one of this device's {} slots",
                    s.slots
                ));
            }
        } else if bytes[0] != MARK {
            return Err(format!("slot {slot} lacks its marker 81"));
        } else if brightness_only && (bytes[1] > FULL || bytes[2] != 0 || bytes[3] != 0) {
            return Err(format!(
                "slot {slot}: the QuadCast 2 takes a brightness 00 to F2 in the red byte only"
            ));
        }
    }
    Ok(())
}
