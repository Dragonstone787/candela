//! The coding on the wire (section 4.1), both ways: a header byte, two symbols for
//! every data byte (its low four bits, then its high four), and the end byte 00.
//!
//! A symbol is 55 plus the four bits spread out, bit k of the value on bit 2k; a
//! header is 54 plus four times its three bits spread the same way. So every byte
//! on the wire is one of a fixed set, and a byte outside it is a damaged answer:
//! there is no checksum (section 5).

/// The header of every message to the bridge (number 0).
pub(super) const TO_BRIDGE: u8 = header(0);
/// The header of a good answer from the bridge (number 7).
pub(super) const FROM_BRIDGE: u8 = header(7);
/// The last byte of every message.
pub(super) const END: u8 = 0x00;
/// Data bytes in an answer this driver takes, at most: the model text is 7.
const ANSWER_MAX: usize = 16;
/// An answer on the wire, at most.
pub(super) const FRAME_MAX: usize = 2 * ANSWER_MAX + 2;

/// Bit k of the low four bits of `v` on bit 2k.
const fn spread(v: u8) -> u8 {
    (v & 1) | (v >> 1 & 1) << 2 | (v >> 2 & 1) << 4 | (v >> 3 & 1) << 6
}

/// The symbol of four bits.
pub(super) const fn symbol(nibble: u8) -> u8 {
    0x55 + spread(nibble & 0x0F)
}

/// The header with number `h` (0 to 7).
pub(super) const fn header(h: u8) -> u8 {
    0x54 + 4 * spread(h & 0x07)
}

/// The four bits a symbol stands for, if it is one.
fn nibble(symbol_byte: u8) -> Option<u8> {
    (0..16).find(|&v| symbol(v) == symbol_byte)
}

/// A message of `data` as it goes out: 2n + 2 bytes.
pub(super) fn encode(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(2 * data.len() + 2);
    out.push(TO_BRIDGE);
    for &b in data {
        out.push(symbol(b & 0x0F));
        out.push(symbol(b >> 4));
    }
    out.push(END);
    out
}

/// The data bytes of one answer as it came in, from its header to its end byte.
/// `None` for anything but a good answer: another header, a byte that isn't a
/// symbol, an odd number of symbols, no end byte, or more than [`ANSWER_MAX`] bytes.
pub(super) fn decode(frame: &[u8]) -> Option<Vec<u8>> {
    let (&first, rest) = frame.split_first()?;
    let (&last, symbols) = rest.split_last()?;
    if first != FROM_BRIDGE || last != END || symbols.len() % 2 != 0 {
        return None;
    }
    if symbols.len() / 2 > ANSWER_MAX {
        return None;
    }
    symbols
        .chunks(2)
        .map(|pair| Some(nibble(pair[0])? | nibble(pair[1])? << 4))
        .collect()
}
