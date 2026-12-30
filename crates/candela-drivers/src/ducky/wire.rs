//! The messages of both variants (sections 4 and 6), 64 bytes without the leading
//! 00, and the allow-list: nothing but these leaves the driver.

use candela_core::Rgb;

/// A message as the description writes it.
pub(super) type Message = [u8; 64];

/// Which of the two command sets a keyboard speaks (section 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Variant {
    /// The One 2 family: a frame of ten messages, nothing answered.
    One2,
    /// The One Series: single LEDs painted, every message answered.
    OneSeries,
}

/// `head`, filled with zeros.
pub(super) fn message(head: &[u8]) -> Message {
    let mut m = [0u8; 64];
    m[..head.len()].copy_from_slice(head);
    m
}

// --- The One 2 family ---

/// Its switch to live colours.
pub(super) const ONE2_START: &[u8] = &[0x41, 0x01];
const ONE2_HEADER: &[u8] = &[
    0x56, 0x81, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x08, 0x00, 0x00, 0x00, 0xAA, 0xAA, 0xAA, 0xAA,
];
/// What packet 0 has before its colours.
const ONE2_FIRST: &[u8] = &[
    0x56, 0x83, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x80, 0x01, 0x00, 0xC1, 0x00, 0x00, 0x00, 0x00,
    0xFF, 0xFF, 0xFF, 0xFF, 0x00, 0x00, 0x00, 0x00,
];
/// The frame's last message.
const ONE2_END: &[u8] = &[0x51, 0x28, 0x00, 0x00, 0xFF];
/// LED numbers of the family's table (section 2).
pub(super) const ONE2_LEDS: usize = 132;
/// Colour packets of a frame.
const ONE2_PACKETS: usize = 8;
/// Colour bytes in packet 0 and in each of the others.
const ONE2_FIRST_ROOM: usize = 64 - 24;
const ONE2_ROOM: usize = 64 - 4;

/// One frame: the header, eight colour packets and the end, always all ten
/// (section 4). `leds[n]` is LED number n's colour.
pub(super) fn one2_frame(leds: &[Rgb; ONE2_LEDS]) -> [Message; 10] {
    let stream: Vec<u8> = leds.iter().flat_map(|c| [c.r, c.g, c.b]).collect();
    let mut out = [[0u8; 64]; 10];
    out[0] = message(ONE2_HEADER);
    out[1] = message(ONE2_FIRST);
    out[1][24..].copy_from_slice(&stream[..ONE2_FIRST_ROOM]);
    for (k, packet) in out[2..2 + ONE2_PACKETS - 1].iter_mut().enumerate() {
        packet[..4].copy_from_slice(&[0x56, 0x83, k as u8 + 1, 0x00]);
        let from = ONE2_FIRST_ROOM + k * ONE2_ROOM;
        let part = stream.get(from..).unwrap_or(&[]);
        let n = part.len().min(ONE2_ROOM);
        packet[4..4 + n].copy_from_slice(&part[..n]);
    }
    out[9] = message(ONE2_END);
    out
}

/// Whether colour packet `k` (1 to 7) carries only bytes of LED numbers the table
/// has: the rest of the stream is 00.
fn one2_packet(m: &Message) -> bool {
    let k = usize::from(m[2]);
    if m[..2] != [0x56, 0x83] || m[3] != 0 || !(1..ONE2_PACKETS).contains(&k) {
        return false;
    }
    let from = ONE2_FIRST_ROOM + (k - 1) * ONE2_ROOM;
    let used = (3 * ONE2_LEDS).saturating_sub(from).min(ONE2_ROOM);
    m[4 + used..].iter().all(|&b| b == 0)
}

// --- The One Series ---

/// Asks for the firmware version.
pub(super) const SERIES_FIRMWARE: &[u8] = &[0x12, 0x20];
/// The open sequence of section 7, step 1, as it is.
pub(super) const SERIES_OPEN: [&[u8]; 7] = [
    &[0x42, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x01, 0x01, 0x00, 0x00, 0x00],
    &[0x40, 0x63],
    &[0x41, 0x01],
    &[0x52, 0x00],
    &[0x52, 0x01, 0x01],
    &[0x52, 0x29, 0x01],
    &[0x52, 0x28],
];
/// Stops the running effect, in two messages.
pub(super) const SERIES_STOP_EFFECT: [&[u8]; 2] = [&[0x41, 0x01], &[0x51, 0x28, 0x00, 0x00, 0xFE]];
/// Paint mode on; it blanks the board.
pub(super) const SERIES_PAINT: &[u8] = &[0x41, 0x02];
/// Paint changes show at once.
pub(super) const SERIES_AT_ONCE: &[u8] = &[0xC0, 0xF0, 0x00, 0x00, 0x01];
/// Leaves paint mode: the profile's own effect shows again.
pub(super) const SERIES_GIVE_BACK: &[u8] = &[0x41, 0x00];
/// LED numbers 0 to 119.
pub(super) const SERIES_LEDS: usize = 120;
/// The most LEDs in one paint message.
pub(super) const SERIES_EACH: usize = 15;

/// One colour for the whole board.
pub(super) fn series_fill(c: Rgb) -> Message {
    message(&[0xC0, 0x00, 0x00, 0x00, c.r, c.g, c.b])
}

/// Up to 15 LEDs, each by its number.
pub(super) fn series_leds(leds: &[(u8, Rgb)]) -> Message {
    let mut m = message(&[0xC0, 0x01, leds.len() as u8, 0x00]);
    for (i, &(n, c)) in leds.iter().take(SERIES_EACH).enumerate() {
        m[4 + 4 * i..8 + 4 * i].copy_from_slice(&[n, c.r, c.g, c.b]);
    }
    m
}

/// Whether `m` is a paint message for single LEDs: 1 to 15 of them, each a number
/// the table has, and nothing after them.
fn series_paint(m: &Message) -> bool {
    let count = usize::from(m[2]);
    m[..2] == [0xC0, 0x01]
        && m[3] == 0
        && (1..=SERIES_EACH).contains(&count)
        && m[4..4 + 4 * count]
            .chunks_exact(4)
            .all(|led| usize::from(led[0]) < SERIES_LEDS)
        && m[4 + 4 * count..].iter().all(|&b| b == 0)
}

/// The allow-list, asked right before the only write: for each variant exactly the
/// messages of its sections 4 and 6, with only the colours free. Everything else is
/// refused, section 11's saves, effects and profile changes with it.
pub(super) fn allowed(variant: Variant, m: &Message) -> bool {
    let fixed = |list: &[&[u8]]| list.iter().any(|head| *m == message(head));
    match variant {
        Variant::One2 => {
            fixed(&[ONE2_START, ONE2_HEADER, ONE2_END])
                || m[..24] == *ONE2_FIRST
                || one2_packet(m)
        }
        Variant::OneSeries => {
            fixed(&SERIES_OPEN)
                || fixed(&SERIES_STOP_EFFECT)
                || fixed(&[SERIES_FIRMWARE, SERIES_PAINT, SERIES_AT_ONCE, SERIES_GIVE_BACK])
                || (m[..4] == [0xC0, 0x00, 0x00, 0x00] && m[7..].iter().all(|&b| b == 0))
                || series_paint(m)
        }
    }
}

/// An answer the keyboard refused (section 5).
pub(super) fn refused(answer: &[u8]) -> bool {
    answer.starts_with(&[0xFF, 0xAA])
}

/// The firmware version in an answer to [`SERIES_FIRMWARE`]: text from byte 8, two
/// bytes a character, low byte first, up to `00 00`. `None` unless it is printable
/// text of at least one character.
pub(super) fn firmware_text(answer: &[u8]) -> Option<String> {
    let units: Vec<u16> = answer
        .get(8..)?
        .chunks_exact(2)
        .map(|p| u16::from_le_bytes([p[0], p[1]]))
        .take_while(|&u| u != 0)
        .collect();
    let text = String::from_utf16(&units).ok()?;
    let printable = text.chars().all(|c| c == ' ' || c.is_ascii_graphic());
    (!text.is_empty() && printable).then_some(text)
}
