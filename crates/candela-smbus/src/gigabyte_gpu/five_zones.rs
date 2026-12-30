//! The protocol called G2 in `docs/protocols/gpu-lighting.md`: five zones of one
//! colour each, commands of eight bytes in one write.
//!
//! - `AB` and seven zeros asks who is there; the answer is four bytes: `AB`, the
//!   firmware's version (`12` is 1.2) and two that don't matter, but not `AB` four
//!   times (an echo). At 0x50 and 0x51, where other cards may have a memory chip, the
//!   version must be 1.0 or later, as Gigabyte's own software asks.
//! - `88 01 00 63 00 zone+1 00 00` makes a zone static at full brightness.
//! - The colour of zones 0 and 1 goes out together (`B0 01 R G B R G B`), zone 2's as
//!   `B1 01 R G B 00 00 00`, zone 3's and 4's as `40 R G B zone+1 00 00 00`. In the
//!   first, zone 0's blue at offset 4 is never 0xAA but 0xAB (not visible): should a
//!   chip of the one-colour kind read offsets 4 to 7 as a command of its own, 0xAA
//!   there would be its save (question 78).
//!
//! Which zone lights which part of a card isn't known, nor what a card does with
//! zones it lacks, so every card has all five, by number, but the RTX 4090 Gaming
//! OC: its LEDs blink when the fifth is written, so it has four (question 71).

use super::{Protocol, one_length};
use crate::bus::Op;
use crate::card_light::Lighting;
use candela_core::Rgb;

/// The most zones a card has.
pub(super) const ZONES: usize = 5;

/// First byte of the identity question, and of the answer.
const IDENTITY: u8 = 0xAB;
/// The static mode.
const STATIC: u8 = 0x01;
/// The first byte of a one-colour chip's save.
const SAVE: u8 = 0xAA;

fn write(addr: u8, data: [u8; 8]) -> Op {
    Op::I2cWrite {
        addr,
        data: data.to_vec(),
    }
}

pub(super) fn question(addr: u8) -> Vec<Op> {
    vec![
        write(addr, [IDENTITY, 0, 0, 0, 0, 0, 0, 0]),
        Op::I2cRead { addr, len: 4 },
    ]
}

/// Whether `answer` is the identity of such a controller at `addr`.
pub(super) fn is_identity(addr: u8, answer: &[u8]) -> bool {
    let &[IDENTITY, version, a, b] = answer else {
        return false;
    };
    let echo = [version, a, b] == [IDENTITY; 3];
    !echo && (version >= 0x10 || !matches!(addr, 0x50 | 0x51))
}

/// What makes `zone` static in its colour: its mode, then the packet its colour is
/// in.
fn zone_ops(addr: u8, zone: usize, colours: &[Rgb; ZONES]) -> [Op; 2] {
    let number = zone as u8 + 1;
    let [a, b] = [colours[0], colours[1]];
    let c = colours[zone];
    // Offset 4 is never the save's first byte.
    let blue = if a.b == SAVE { SAVE + 1 } else { a.b };
    let colour = match zone {
        0 | 1 => [0xB0, STATIC, a.r, a.g, blue, b.r, b.g, b.b],
        2 => [0xB1, STATIC, c.r, c.g, c.b, 0, 0, 0],
        _ => [0x40, c.r, c.g, c.b, number, 0, 0, 0],
    };
    [
        write(addr, [0x88, STATIC, 0x00, 0x63, 0x00, number, 0, 0]),
        write(addr, colour),
    ]
}

/// The allow-list of a card with five zones: the question, or one zone's static
/// mode with the colour it is in. Nothing else, so no save (first byte 0xAA), no
/// 0xAA at offset 4 and no other mode.
pub(super) fn allowed(addr: u8, ops: &[Op]) -> bool {
    allowed_up_to(addr, ops, ZONES)
}

/// [`allowed`] for a card with four zones: nothing for the fifth.
pub(super) fn allowed_four(addr: u8, ops: &[Op]) -> bool {
    allowed_up_to(addr, ops, ZONES - 1)
}

/// The allow-list for a card with this many zones.
pub(super) fn gate(zones: usize) -> fn(u8, &[Op]) -> bool {
    if zones == ZONES {
        allowed
    } else {
        allowed_four
    }
}

fn allowed_up_to(addr: u8, ops: &[Op], zones: usize) -> bool {
    if !one_length(ops, Protocol::FiveZones.write_len(addr)) {
        return false;
    }
    if ops == question(addr) {
        return true;
    }
    let [_, Op::I2cWrite { data, .. }] = ops else {
        return false;
    };
    let &[b0, b1, b2, b3, b4, b5, b6, b7] = data.as_slice() else {
        return false;
    };
    // The colours read back out of the packet; it must then be exactly the one
    // built from them.
    let mut colours = [Rgb::BLACK; ZONES];
    match b0 {
        0xB0 => {
            colours[0] = Rgb::new(b2, b3, b4);
            colours[1] = Rgb::new(b5, b6, b7);
        }
        0xB1 => colours[2] = Rgb::new(b2, b3, b4),
        _ => {
            colours[3] = Rgb::new(b1, b2, b3);
            colours[4] = colours[3];
        }
    }
    (0..zones.min(ZONES)).any(|zone| ops == zone_ops(addr, zone, &colours))
}

/// The five zones of a card, or its first four.
pub(super) struct FiveZones {
    pub addr: u8,
    pub zones: usize,
}

impl Lighting for FiveZones {
    /// The mode goes out with every colour, as the description's sources send it.
    fn show(&self, colours: &[Rgb], shown: Option<&[Rgb]>) -> Vec<Vec<Op>> {
        if colours.len() != self.zones || self.zones > ZONES {
            return Vec::new();
        }
        let mut all = [Rgb::BLACK; ZONES];
        all[..self.zones].copy_from_slice(colours);
        (0..self.zones)
            .filter(|&z| shown.is_none_or(|s| s.get(z) != Some(&colours[z])))
            .map(|z| zone_ops(self.addr, z, &all).to_vec())
            .collect()
    }
}
