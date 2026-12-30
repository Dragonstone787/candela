//! Variant C (sections 3.5 and 4.6): the Origins Core. An identity request `10`
//! whose reply carries the layout, then the 380-byte colour buffer in seven
//! chunks `A2 SS 00 LL`. Output reports without a report id.

use super::layout::core_indexes;
use super::{Pipe, Report};
use candela_core::Rgb;

/// Bytes of a message; hidapi's buffer is one longer, its byte 0 the report id 00.
pub(super) const LEN: usize = 64;
/// The colour buffer.
pub(super) const BUFFER: usize = 380;
const IDENTITY: u8 = 0x10;
const CHUNK: u8 = 0xA2;
/// Buffer bytes per chunk: 3C for chunks 0 to 5, 14 for chunk 6 (OR).
const PIECE: usize = 0x3C;
const CHUNKS: u8 = 7;
/// The layout byte's values (section 4.6).
pub(super) const ANSI: u8 = 0x09;
pub(super) const ABNT2: u8 = 0x10;

fn report(head: &[u8]) -> Report {
    let mut bytes = vec![0u8; LEN + 1];
    bytes[1..=head.len()].copy_from_slice(head);
    Report {
        pipe: Pipe::Output,
        bytes,
    }
}

/// The identity request.
pub(super) fn identity() -> Report {
    report(&[IDENTITY])
}

/// Where LED `c`'s green byte sits in the buffer; red is 16 further on, blue 32.
pub(super) fn green_at(c: u16) -> usize {
    let c = usize::from(c);
    48 * (c / 12) + 8 * ((c / 6) % 2) + c % 6
}

/// The colour buffer for `colours` by LED index; bytes no LED uses stay 00.
pub(super) fn buffer(colours: &[Rgb]) -> [u8; BUFFER] {
    let mut buf = [0u8; BUFFER];
    for c in core_indexes() {
        let Some(rgb) = colours.get(usize::from(c)) else {
            continue;
        };
        let g = green_at(c);
        buf[g] = rgb.g;
        buf[g + 16] = rgb.r;
        buf[g + 32] = rgb.b;
    }
    buf
}

/// The length of chunk `n`'s piece.
fn piece(n: u8) -> usize {
    if n + 1 < CHUNKS {
        PIECE
    } else {
        BUFFER - PIECE * usize::from(CHUNKS - 1)
    }
}

/// Chunks 0 to 6 of `buf`, each padded to the full report (section 3.5).
pub(super) fn chunks(buf: &[u8; BUFFER]) -> Vec<Report> {
    (0..CHUNKS)
        .map(|n| {
            let from = PIECE * usize::from(n);
            let len = piece(n);
            let mut r = report(&[CHUNK, n, 0x00, len as u8]);
            r.bytes[5..5 + len].copy_from_slice(&buf[from..from + len]);
            r
        })
        .collect()
}

/// What the identity reply tells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Identity {
    pub name: String,
    pub layout: u8,
}

/// The identity reply, if `report` is one. No byte of it echoes the request:
/// it is told by its 64 bytes and the product name as text at 9–33 (open
/// question 26).
pub(super) fn identity_reply(report: &[u8]) -> Option<Identity> {
    if report.len() < LEN {
        return None;
    }
    let text = &report[9..34];
    let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
    let printable = text[..end].iter().all(|b| (0x20..0x7F).contains(b));
    if end < 3 || !printable || text[end..].iter().any(|&b| b != 0) {
        return None;
    }
    Some(Identity {
        name: String::from_utf8_lossy(&text[..end]).trim().to_string(),
        layout: report[56],
    })
}

/// Section 11 for variant C: only `10` and the chunks `A2`, each with the
/// length OR gives it and values only where an LED's colour goes.
pub(super) fn check(r: &Report) -> Result<(), String> {
    if r.pipe != Pipe::Output || r.bytes.len() != LEN + 1 || r.bytes[0] != 0 {
        return Err("variant C sends 64-byte output reports without a report id only".into());
    }
    let m = &r.bytes[1..];
    match m[0] {
        IDENTITY if m[1..].iter().all(|&b| b == 0) => Ok(()),
        IDENTITY => Err("the identity request is 10 and nothing else".into()),
        CHUNK => {
            let n = m[1];
            if n >= CHUNKS || m[2] != 0 || usize::from(m[3]) != piece(n) {
                return Err(format!(
                    "A2 {n:02X} 00 {:02X} is not one of the seven chunks",
                    m[3]
                ));
            }
            let len = piece(n);
            let from = PIECE * usize::from(n);
            let used: Vec<usize> = core_indexes()
                .flat_map(|c| {
                    let g = green_at(c);
                    [g, g + 16, g + 32]
                })
                .collect();
            for (i, &b) in m[4..4 + len].iter().enumerate() {
                if b != 0 && !used.contains(&(from + i)) {
                    return Err(format!("buffer byte {} belongs to no LED", from + i));
                }
            }
            if m[4 + len..].iter().any(|&b| b != 0) {
                return Err("a chunk carries its piece of the buffer and nothing after it".into());
            }
            Ok(())
        }
        b => Err(format!(
            "{b:02X}: variant C sends only 10 and A2 (A7 is brightness; 13, 14, 15, 20, 94, \
             95 and B0 are unexplained)"
        )),
    }
}
