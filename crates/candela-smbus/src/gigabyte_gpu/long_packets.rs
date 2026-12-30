//! The protocol called G3 in `docs/protocols/gpu-lighting.md`: GeForce RTX 50 and
//! Radeon RX 9000 cards, whose controller at 0x75 takes 64-byte packets.
//!
//! - `10 01` and 62 zeros asks who is there; the answer is `01`, `01` or `02`, `01`
//!   and a fourth byte that doesn't matter.
//! - `12 01 01 00 0A R G B 00 zone n` makes a hardware zone static at full
//!   brightness. `n` is 0 for one colour, or 8 with eight colours after it on an
//!   Aorus Master's fans; no other card's allow-list lets eight colours out.
//!
//! Every change sends every hardware zone of the card's layout, in rising order, as
//! the sources do: owners saw cards flicker when one zone changed alone. The
//! controller takes at most about nine of these packets a second, so they go out
//! [`GAP`] apart and a card with six hardware zones changes slowly. Its faster
//! packet type isn't used: some cards don't keep the colours sent that way.

use super::one_length;
use crate::bus::Op;
use crate::card_light::Lighting;
use candela_core::{Rgb, ZoneInfo, ZoneLayout};
use std::time::Duration;

/// Where the controller is.
pub(super) const ADDRESS: u8 = 0x75;
/// The least time between two packets: nine a second.
pub(super) const GAP: Duration = Duration::from_millis(112);

/// The length of every packet, the question included.
pub(super) const PACKET: usize = 64;
/// LEDs on each fan of an Aorus Master.
const FAN_LEDS: usize = 8;
/// Where a fan's colours start in the packet on the Aorus Master layout.
const TRIPLETS: usize = 11;

/// A part of a card: its name, its LEDs, and the hardware zones that light it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    name: &'static str,
    leds: usize,
    hardware: &'static [u8],
}

const fn part(name: &'static str, leds: usize, hardware: &'static [u8]) -> Part {
    Part {
        name,
        leds,
        hardware,
    }
}

/// Which hardware zones a card has (section 9).
pub type Layout = [Part];

pub(super) const ONE_ZONE: &Layout = &[part("Card", 1, &[0])];
pub(super) const GAMING: &Layout = &[
    part("Right fan", 1, &[0]),
    part("Left fan", 1, &[1]),
    part("Centre fan", 1, &[2]),
    part("Side", 1, &[3, 4, 5]),
];
/// Hardware zone 2 gets the backplate's colour again, as the sources send it.
pub(super) const WATERFORCE: &Layout = &[
    part("Water block", 1, &[0]),
    part("Backplate", 1, &[1, 2]),
];
/// Hardware zone 0 doesn't exist here.
pub(super) const AORUS_WATERFORCE: &Layout = &[
    part("Bottom logo", 1, &[1]),
    part("Radiator fans", 1, &[2]),
    part("Top logo", 1, &[3]),
    part("Side logo", 1, &[4]),
];
pub(super) const AORUS_MASTER: &Layout = &[
    part("Fan 1", FAN_LEDS, &[0]),
    part("Fan 2", FAN_LEDS, &[1]),
    part("Fan 3", FAN_LEDS, &[2]),
    part("Side logo", 1, &[3]),
    part("Top logo", 1, &[4, 5]),
];
/// The AORUS RTX 5090 D V2 Master ICE: one colour for each fan, never eight.
pub(super) const MASTER_ICE: &Layout = &[
    part("Right fan", 1, &[0]),
    part("Left fan", 1, &[1]),
    part("Middle fan", 1, &[2]),
    part("Backplate", 1, &[3]),
    part("Side logo", 1, &[4, 5]),
];

pub(super) fn zones(layout: &Layout) -> Vec<ZoneInfo> {
    layout
        .iter()
        .map(|p| {
            let shape = if p.leds == 1 {
                ZoneLayout::Single
            } else {
                ZoneLayout::Linear
            };
            ZoneInfo::new(p.name, p.leds, shape)
        })
        .collect()
}

/// Full changes a second, at one packet per hardware zone.
pub(super) fn max_fps(layout: &Layout) -> f32 {
    let packets: usize = layout.iter().map(|p| p.hardware.len()).sum();
    1.0 / (GAP.as_secs_f32() * packets as f32)
}

fn write(addr: u8, start: &[u8]) -> Op {
    let mut data = start.to_vec();
    data.resize(PACKET, 0);
    Op::I2cWrite { addr, data }
}

pub(super) fn question(addr: u8) -> Vec<Op> {
    vec![write(addr, &[0x10, 0x01]), Op::I2cRead { addr, len: 4 }]
}

/// Whether `answer` is such a controller's identity.
pub(super) fn is_identity(answer: &[u8]) -> bool {
    matches!(answer, [0x01, 0x01 | 0x02, 0x01, _])
}

/// The packet that makes a hardware zone static in `colours`: one for the whole
/// zone, or one for each of a fan's LEDs.
fn static_zone(addr: u8, zone: u8, colours: &[Rgb]) -> Op {
    let first = colours.first().copied().unwrap_or(Rgb::BLACK);
    let mut start = vec![
        0x12, 0x01, 0x01, 0x00, 0x0A, first.r, first.g, first.b, 0x00, zone,
    ];
    if colours.iter().any(|&c| c != first) {
        start.push(colours.len() as u8);
        debug_assert_eq!(start.len(), TRIPLETS);
        start.extend(colours.iter().flat_map(|c| [c.r, c.g, c.b]));
    }
    write(addr, &start)
}

/// Whether a card of this layout is ever sent a fan's eight colours.
fn has_fans(layout: &Layout) -> bool {
    layout.iter().any(|p| p.leds > 1)
}

/// The allow-list for `layout`: [`allowed_with_fans`] where a part has more than one
/// LED, else [`allowed`].
pub(super) fn gate(layout: &Layout) -> fn(u8, &[Op]) -> bool {
    if has_fans(layout) {
        allowed_with_fans
    } else {
        allowed
    }
}

/// The allow-list: the question, or one static packet of one colour (the count at
/// offset 10 is 0x00) for one of the hardware zones 0 to 5. Nothing else, so no save
/// (type 0x13) and no other type or mode.
pub(super) fn allowed(addr: u8, ops: &[Op]) -> bool {
    allowed_for(addr, ops, false)
}

/// [`allowed`], and eight colours for one of the fans, hardware zones 0 to 2: the
/// Aorus Master layout.
pub(super) fn allowed_with_fans(addr: u8, ops: &[Op]) -> bool {
    allowed_for(addr, ops, true)
}

fn allowed_for(addr: u8, ops: &[Op], fans: bool) -> bool {
    if !one_length(ops, PACKET) {
        return false;
    }
    if ops == question(addr) {
        return true;
    }
    let [Op::I2cWrite { data, .. }] = ops else {
        return false;
    };
    let colour = |at: usize| Rgb::new(data[at], data[at + 1], data[at + 2]);
    let zone = data[9];
    let one = zone <= 5 && ops == [static_zone(addr, zone, &[colour(5)])];
    let fan: Vec<Rgb> = (0..FAN_LEDS).map(|i| colour(TRIPLETS + 3 * i)).collect();
    one || (fans && zone <= 2 && ops == [static_zone(addr, zone, &fan)])
}

/// The hardware zones of a card.
pub(super) struct LongPackets {
    pub addr: u8,
    pub layout: &'static Layout,
}

impl Lighting for LongPackets {
    /// Every hardware zone of the layout, whatever changed, in rising order.
    fn show(&self, colours: &[Rgb], _shown: Option<&[Rgb]>) -> Vec<Vec<Op>> {
        let leds: usize = self.layout.iter().map(|p| p.leds).sum();
        if colours.len() != leds {
            return Vec::new();
        }
        let mut zones = Vec::new();
        let mut at = 0;
        for part in self.layout {
            let now = &colours[at..at + part.leds];
            at += part.leds;
            zones.extend(part.hardware.iter().map(|&zone| (zone, now)));
        }
        zones.sort_by_key(|&(zone, _)| zone);
        // Each packet by itself, so the bus is free in the pause between them.
        zones
            .into_iter()
            .map(|(zone, now)| vec![static_zone(self.addr, zone, now)])
            .collect()
    }
}
