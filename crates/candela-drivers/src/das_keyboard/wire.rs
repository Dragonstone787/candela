//! The keyboard's messages (sections 4 and 6), their checksum, the two ways they go
//! out and how an answer comes back (section 3), and the allow-list.

use candela_core::Rgb;

/// The feature report everything goes in, both ways.
pub(super) const REPORT: u8 = 0x01;
/// A piece of a message sent "in pieces", and of an answer: the report id and 7 bytes.
pub(super) const PIECE: usize = 8;
/// Opens the keyboard and asks for its version text.
pub(super) const OPEN: &[u8] = &[0xEA, 0x02, 0xB0];
/// Shows the colours sent since the last one.
pub(super) const SHOW: &[u8] = &[0xEA, 0x03, 0x78, 0x0A];
/// The key message's mode for a still colour, the only one Candela sends.
const STILL: u8 = 0x01;
/// The Q button's number: it has a message of its own.
pub(super) const Q_BUTTON: u8 = 130;
/// The most answer pieces read for one answer: a length byte can't call for more.
pub(super) const ANSWER_PIECES: usize = 40;
/// Where an answer piece's data starts in what a read of it gives: the piece as read,
/// its first byte included (question 5).
pub(super) const ANSWER_DATA: usize = 0;
/// The longest message with its checksum: a key's colour, 9 bytes and the checksum.
/// The "whole" way needs a report 01 at least this long after its id.
pub(super) const WHOLE_LONGEST: usize = 10;

/// One key's colour.
pub(super) fn key(number: u8, c: Rgb) -> Vec<u8> {
    vec![0xEA, 0x08, 0x78, 0x08, number, STILL, c.r, c.g, c.b]
}

/// The Q button's colour.
pub(super) fn q_button(c: Rgb) -> Vec<u8> {
    vec![0xEA, 0x06, 0x78, 0x06, c.r, c.g, c.b]
}

/// The exclusive-or of all bytes (section 5).
pub(super) fn checksum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |a, b| a ^ b)
}

/// How messages go out (section 3): the keyboard answers only to the way it knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Way {
    /// One feature report: the id, the message, its checksum.
    Whole,
    /// Feature reports of 8 bytes: the id, then 7 bytes of the message and its
    /// checksum, the last one filled with 00.
    Pieces,
}

/// The ways a report 01 of `room` bytes after its id can carry every message,
/// in the order they are tried (section 3: "whole" first). Windows fits every
/// feature report to one length: a shorter report 01 would cut a key's message
/// in the "whole" way, so then only "in pieces" is tried (question 8).
pub(super) fn ways(room: usize) -> &'static [Way] {
    if room >= WHOLE_LONGEST {
        &[Way::Whole, Way::Pieces]
    } else if room >= PIECE - 1 {
        &[Way::Pieces]
    } else {
        &[]
    }
}

/// The feature reports that carry message `m` the given way.
pub(super) fn reports(way: Way, m: &[u8]) -> Vec<Vec<u8>> {
    let mut stream = m.to_vec();
    stream.push(checksum(m));
    match way {
        Way::Whole => vec![[&[REPORT][..], &stream].concat()],
        Way::Pieces => stream
            .chunks(PIECE - 1)
            .map(|part| {
                let mut r = vec![0u8; PIECE];
                r[0] = REPORT;
                r[1..1 + part.len()].copy_from_slice(part);
                r
            })
            .collect(),
    }
}

/// The allow-list, asked right before the reports of a message are made and sent:
/// the opening message, "show", a still colour for a key of the table, and the Q
/// button's colour. Everything else is refused: the keyboard's own modes (1F, 08,
/// 14) and every other message starting `EA` (section 11).
pub(super) fn allowed(m: &[u8], is_key: impl Fn(u8) -> bool) -> bool {
    m == OPEN
        || m == SHOW
        || (m.len() == 9
            && m[..4] == [0xEA, 0x08, 0x78, 0x08]
            && m[4] != Q_BUTTON
            && is_key(m[4])
            && m[5] == STILL)
        || (m.len() == 7 && m[..4] == [0xEA, 0x06, 0x78, 0x06])
}

/// What an answer says (section 3; question 5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Heard {
    /// No answer: no piece came, or its length byte is 0.
    Nothing,
    /// Pieces that don't check out, or don't end.
    Garbled,
    /// The content: the L − 1 bytes from stream byte 2.
    Content(Vec<u8>),
}

/// What the pieces of an answer carry, the pieces as read up to the one whose first
/// byte is 00, as one stream. Stream byte 1 is a length L; the stream must hold at
/// least L + 2 bytes, and the exclusive-or of all of them must be 00.
pub(super) fn heard(pieces: &[Vec<u8>]) -> Heard {
    let stream: Vec<u8> = pieces.concat();
    let len = match stream.get(1) {
        None | Some(0) => return Heard::Nothing,
        Some(&l) => usize::from(l),
    };
    if checksum(&stream) == 0 && stream.len() >= len + 2 {
        Heard::Content(stream[2..len + 1].to_vec())
    } else {
        Heard::Garbled
    }
}

/// The version text in an answer's content: from content byte 2 (stream byte 4) to
/// the first 00, printable text of at least 17 characters (section 6), else `None`.
pub(super) fn version_text(content: &[u8]) -> Option<String> {
    let text: String = content
        .get(2..)?
        .iter()
        .take_while(|b| b.is_ascii_graphic() || **b == b' ')
        .map(|&b| char::from(b))
        .collect();
    (text.len() >= 17).then_some(text)
}

/// The board's layout from the version text: characters 3 and 4 are "16" or "63"
/// on a US board.
pub(super) fn us_board(text: &str) -> bool {
    matches!(text.get(3..5), Some("16" | "63"))
}

/// The firmware version from the version text: "V", characters 6 and 7, ".",
/// characters 15 and 16, ".0".
pub(super) fn firmware(text: &str) -> Option<String> {
    Some(format!("V{}.{}.0", text.get(6..8)?, text.get(15..17)?))
}
