//! Centurion reports (sections 3 and 4.1): one message in 64-byte reports of at
//! most 60 payload bytes each, and the pieces of a long one joined again.

use crate::logitech_interface::{CENTURION_A, CENTURION_B, CENTURION_LEN};

/// Variant B's address byte, the only one Candela ever sends (section 11: no
/// address scanning).
pub(super) const ADDRESS: u8 = 0x23;
/// The most payload bytes one report carries (length byte 0x3D).
pub(super) const PIECE: usize = 60;

/// One report as written or read, the report id included.
pub(super) type Report = [u8; CENTURION_LEN];

/// How a model frames its messages (section 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Variant {
    /// Report 0x51, no address byte: the PRO X 2 LIGHTSPEED.
    A,
    /// Report 0x50 followed by the address 0x23: every later model.
    B,
}

impl Variant {
    pub(super) fn report_id(self) -> u8 {
        match self {
            Variant::A => CENTURION_A,
            Variant::B => CENTURION_B,
        }
    }

    /// Where the length byte is: after the report id, and the address on B.
    fn length_at(self) -> usize {
        match self {
            Variant::A => 1,
            Variant::B => 2,
        }
    }
}

/// The reports that carry `message`, to be sent back to back: pieces of 60
/// bytes, the last one shorter; piece n has the flags 2n + 1 while more follow
/// and 2n for the last, so a message of one report has 0x00.
pub(super) fn split(variant: Variant, message: &[u8]) -> Vec<Report> {
    let pieces: Vec<&[u8]> = if message.is_empty() {
        vec![message]
    } else {
        message.chunks(PIECE).collect()
    };
    let last = pieces.len() - 1;
    let at = variant.length_at();
    pieces
        .iter()
        .enumerate()
        .map(|(n, piece)| {
            let mut r = [0u8; CENTURION_LEN];
            r[0] = variant.report_id();
            if variant == Variant::B {
                r[1] = ADDRESS;
            }
            // The length counts the flags byte too.
            r[at] = (piece.len() + 1) as u8;
            r[at + 1] = (2 * n + usize::from(n < last)) as u8;
            r[at + 2..at + 2 + piece.len()].copy_from_slice(piece);
            r
        })
        .collect()
}

/// One report read: which piece of its message it is, whether more follow, and
/// its payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Piece<'a> {
    pub(super) n: u8,
    pub(super) more: bool,
    pub(super) payload: &'a [u8],
}

/// `report` as a piece of a message, if it is one of this variant's: its report
/// id (and address), and a length that fits.
pub(super) fn piece(variant: Variant, report: &[u8]) -> Option<Piece<'_>> {
    if report.first() != Some(&variant.report_id()) {
        return None;
    }
    if variant == Variant::B && report.get(1) != Some(&ADDRESS) {
        return None;
    }
    let at = variant.length_at();
    let len = usize::from(*report.get(at)?);
    if !(1..=PIECE + 1).contains(&len) {
        return None;
    }
    let flags = *report.get(at + 1)?;
    Some(Piece {
        n: flags / 2,
        more: flags % 2 == 1,
        payload: report.get(at + 2..at + 1 + len)?,
    })
}

/// The message `reports` carry, if they are exactly what [`split`] makes of it:
/// the gate's view of what is about to be written.
pub(super) fn message_of(variant: Variant, reports: &[Report]) -> Option<Vec<u8>> {
    let mut message = Vec::new();
    for r in reports {
        message.extend_from_slice(piece(variant, r)?.payload);
    }
    (!reports.is_empty() && split(variant, &message) == reports).then_some(message)
}

/// Joins the pieces of messages as they are read (replies can be cut like
/// requests: the feature table, long equaliser reads).
#[derive(Debug, Default)]
pub(super) struct Joiner {
    /// The piece expected next, and the payload so far.
    next: u8,
    joined: Vec<u8>,
}

impl Joiner {
    /// Adds one piece: the whole message once its last piece came. A piece out of
    /// order drops what was joined so far.
    pub(super) fn push(&mut self, piece: Piece<'_>) -> Option<Vec<u8>> {
        if piece.n == 0 {
            self.joined.clear();
        } else if piece.n != self.next {
            self.next = 0;
            self.joined.clear();
            return None;
        }
        self.joined.extend_from_slice(piece.payload);
        if piece.more {
            self.next = piece.n + 1;
            None
        } else {
            self.next = 0;
            Some(std::mem::take(&mut self.joined))
        }
    }
}
