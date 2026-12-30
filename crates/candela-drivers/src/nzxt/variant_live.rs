//! The Kraken 2024 Plus's live per-LED message (part 2, section 4.5): `26 14 <mask>
//! <mask>`, then each LED's green, red and blue from byte 4, shown at once with no
//! apply message, and acknowledged with `FF 01`. The effect and fixed-colour
//! messages (`26 04`, `26 06`, `2A 04`) are never built (part 2, section 11).

use super::variant_de::LEN;
use candela_core::Rgb;

/// Its command bytes.
pub(crate) const COMMAND: [u8; 2] = [0x26, 0x14];
/// Where the colours start.
pub(crate) const COLOURS: usize = 4;
/// LEDs a channel takes (part 2, sections 4.5 and 9).
pub(crate) const MAX_LEDS: usize = 40;
/// The longest `26 14`: its head and 40 LEDs.
pub(crate) const MAX_LEN: usize = COLOURS + 3 * MAX_LEDS;

/// The channel of `mask` showing `colors` (golden packet 10), at most 40 LEDs: 4
/// bytes and 3 per LED, and 64 bytes at least. [`super::Port`] fills it with zeros to
/// the 512-byte report on every system (part 2, question 32).
pub(crate) fn frame(mask: u8, colors: &[Rgb]) -> Vec<u8> {
    let colors = &colors[..colors.len().min(MAX_LEDS)];
    let mut m = vec![0u8; (COLOURS + 3 * colors.len()).max(LEN)];
    m[..COLOURS].copy_from_slice(&[COMMAND[0], COMMAND[1], mask, mask]);
    for (i, c) in colors.iter().enumerate() {
        let at = COLOURS + 3 * i;
        m[at..at + 3].copy_from_slice(&[c.g, c.r, c.b]);
    }
    m
}

/// The cooler's `FF 01` to a `26 14`: the request's bytes at 14 and 15 (part 2,
/// sections 3 and 4.5).
pub(crate) fn acknowledges(msg: &[u8]) -> bool {
    msg.len() >= 16 && msg[..2] == [0xFF, 0x01] && msg[14..16] == COMMAND
}
