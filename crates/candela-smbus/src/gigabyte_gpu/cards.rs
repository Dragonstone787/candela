//! Gigabyte's graphics cards (`docs/protocols/gpu-lighting.md`, section 2: G1, G2
//! and G3), by all four PCI ids, each with its protocol and the only addresses
//! Candela may touch on its I²C port. Left out, as the description asks: the cards
//! at 0x48, which give no identity there, and 10DE:2489 / 1458:405A, whose protocol
//! isn't known for sure, and the three Radeon RX 7600 cards at 0x55, whose command
//! length isn't known.
//!
//! Fifteen more are named but get nothing at all, not even the identity question
//! ([`LEFT_ALONE`]): the RTX 4070 SUPER Aero OC, whose lighting chip hangs (section
//! 11), and the fourteen cards that the public sources put into two families
//! (question 80). A command of the wrong length can hang a Gigabyte chip, so every
//! address of a card takes one length only ([`Protocol::write_len`]).

use super::five_zones::ZONES;
use super::long_packets::{
    ADDRESS as LONG_PACKETS, AORUS_MASTER, AORUS_WATERFORCE, GAMING, Layout, MASTER_ICE, ONE_ZONE,
    WATERFORCE,
};
use crate::ene::{AMD, NVIDIA};
use crate::pci::PciIds;

/// Gigabyte's PCI subsystem vendor id.
pub const GIGABYTE: u16 = 0x1458;

/// What a card's controller understands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    /// G1: one colour ([`super`]).
    OneColour,
    /// G2: five zones ([`super::five_zones`]).
    FiveZones,
    /// G3: 64-byte packets ([`super::long_packets`]).
    LongPackets(&'static Layout),
}

impl Protocol {
    /// The one length of every write to `addr` (section 11: a write of the wrong
    /// length can hang the chip). G1 takes its four bytes as one 8-byte write at
    /// [`super::ONE_WRITE`] and one byte at a time everywhere else; G2 takes 8 bytes,
    /// G3 64.
    pub fn write_len(self, addr: u8) -> usize {
        match self {
            Protocol::OneColour if addr == super::ONE_WRITE => 8,
            Protocol::OneColour => 1,
            Protocol::FiveZones => 8,
            Protocol::LongPackets(_) => super::long_packets::PACKET,
        }
    }
}

/// A Gigabyte graphics card Candela knows: with a known lighting controller, or one
/// it leaves alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GigabyteCard {
    pub name: &'static str,
    /// PCI vendor id of the GPU: NVIDIA's or AMD's.
    pub vendor: u16,
    /// PCI device id of the GPU.
    pub device: u16,
    /// PCI subsystem device id (its vendor is [`GIGABYTE`]).
    pub subsystem: u16,
    /// Where the controller is: one address, or the ones to ask in turn.
    pub addresses: &'static [u8],
    pub protocol: Protocol,
    /// Where a five-zone controller may be instead. The sources list these cards
    /// under both protocols: whichever controller identifies itself is used, never
    /// both, and this one is asked last.
    pub five_zones_at: Option<u8>,
    /// How many of a five-zone controller's zones Candela writes: all five, or the
    /// first four on the card whose LEDs blink when the fifth is written (question
    /// 71).
    pub five_zones_lit: usize,
    /// Why Candela names the card but sends it nothing at all ([`LEFT_ALONE`]).
    pub left_alone: Option<&'static str>,
}

impl GigabyteCard {
    /// The controllers to ask, in turn; none on a card that is left alone. The
    /// 64-byte packets are longer than AMD's Windows driver takes
    /// ([`crate::adl::MAX_WRITE`]), so a Radeon card's isn't asked there.
    pub fn controllers(&self, windows: bool) -> Vec<(u8, Protocol)> {
        if self.left_alone.is_some() {
            return Vec::new();
        }
        let too_long =
            windows && self.vendor == AMD && matches!(self.protocol, Protocol::LongPackets(_));
        self.addresses
            .iter()
            .filter(|_| !too_long)
            .map(|&addr| (addr, self.protocol))
            .chain(self.five_zones_at.map(|addr| (addr, Protocol::FiveZones)))
            .collect()
    }
}

const fn card(
    device: u16,
    subsystem: u16,
    addresses: &'static [u8],
    name: &'static str,
) -> GigabyteCard {
    GigabyteCard {
        name,
        vendor: NVIDIA,
        device,
        subsystem,
        addresses,
        protocol: Protocol::OneColour,
        five_zones_at: None,
        five_zones_lit: ZONES,
        left_alone: None,
    }
}

const fn five(
    vendor: u16,
    device: u16,
    subsystem: u16,
    address: u8,
    name: &'static str,
) -> GigabyteCard {
    GigabyteCard {
        name,
        vendor,
        device,
        subsystem,
        addresses: &[],
        protocol: Protocol::FiveZones,
        five_zones_at: Some(address),
        five_zones_lit: ZONES,
        left_alone: None,
    }
}

/// A five-zone card whose fifth zone isn't written (question 71).
const fn four(device: u16, subsystem: u16, address: u8, name: &'static str) -> GigabyteCard {
    GigabyteCard {
        five_zones_lit: ZONES - 1,
        ..five(NVIDIA, device, subsystem, address, name)
    }
}

const fn packets(
    vendor: u16,
    device: u16,
    subsystem: u16,
    layout: &'static Layout,
    five_zones_at: Option<u8>,
    name: &'static str,
) -> GigabyteCard {
    GigabyteCard {
        name,
        vendor,
        device,
        subsystem,
        addresses: &[LONG_PACKETS],
        protocol: Protocol::LongPackets(layout),
        five_zones_at,
        five_zones_lit: ZONES,
        left_alone: None,
    }
}

/// A card that is named but gets nothing; `why` ends the note that says so.
const fn left_alone(
    device: u16,
    subsystem: u16,
    why: &'static str,
    name: &'static str,
) -> GigabyteCard {
    GigabyteCard {
        name,
        vendor: NVIDIA,
        device,
        subsystem,
        addresses: &[],
        protocol: Protocol::FiveZones,
        five_zones_at: None,
        five_zones_lit: ZONES,
        left_alone: Some(why),
    }
}

/// Why the RTX 4070 SUPER Aero OC is left alone (section 11).
const HANGS: &str =
    "its lighting chip stopped answering for an owner until the PC was cut from the mains";
/// Why the cards of question 80 are left alone.
const DISPUTED: &str = "the public sources disagree about which lighting controller it has";

/// The cards Candela drives.
#[rustfmt::skip]
pub const SUPPORTED: &[GigabyteCard] = &[
    // One colour.
    card(0x1B06, 0x374C, &[0x47], "Gigabyte GeForce GTX 1080 Ti"),
    card(0x1B06, 0x374E, &[0x47], "Gigabyte GeForce GTX 1080 Ti"),
    card(0x1B06, 0x3751, &[0x47], "Gigabyte GeForce GTX 1080 Ti"),
    card(0x1B06, 0x3752, &[0x47], "Gigabyte GeForce GTX 1080 Ti"),
    card(0x1B06, 0x3761, &[0x47], "Gigabyte GeForce GTX 1080 Ti"),
    card(0x1B06, 0x3762, &[0x47], "Gigabyte GeForce GTX 1080 Ti"),
    card(0x1B06, 0x377A, &[0x47], "Gigabyte GeForce GTX 1080 Ti"),
    card(0x1B81, 0x3772, &[0x47], "Gigabyte GeForce GTX 1070"),
    card(0x1B81, 0x3778, &[0x47], "Gigabyte GeForce GTX 1070"),
    card(0x1B81, 0x3779, &[0x47], "Gigabyte GeForce GTX 1070"),
    card(0x1B82, 0x3794, &[0x47], "Gigabyte GeForce GTX 1070 Ti"),
    card(0x1C03, 0x3739, &[0x47], "Gigabyte GeForce GTX 1060 6GB"),
    card(0x1C03, 0x3757, &[0x47], "Gigabyte GeForce GTX 1060 6GB"),
    card(0x1C03, 0x3758, &[0x47], "Gigabyte GeForce GTX 1060 6GB"),
    card(0x1C03, 0x3776, &[0x47], "Gigabyte GeForce GTX 1060 6GB"),
    card(0x1C03, 0x3777, &[0x47], "Gigabyte GeForce GTX 1060 6GB"),
    card(0x1C81, 0x372B, &[0x47], "Gigabyte GeForce GTX 1050"),
    card(0x1C82, 0x372A, &[0x47], "Gigabyte GeForce GTX 1050 Ti"),
    card(0x1E07, 0x37A9, &[0x47], "Gigabyte GeForce RTX 2080 Ti"),
    card(0x1E81, 0x3FE9, &[0x47], "Gigabyte GeForce RTX 2080 SUPER"),
    card(0x1E82, 0x37C1, &[0x47], "Gigabyte GeForce RTX 2080"),
    card(0x1E82, 0x37D6, &[0x47], "Gigabyte GeForce RTX 2080"),
    card(0x1E84, 0x3FEB, &[0x47], "Gigabyte GeForce RTX 2070 SUPER"),
    card(0x1E84, 0x4008, &[0x47, 0x55], "Gigabyte GeForce RTX 2070 SUPER"),
    card(0x1E84, 0x400D, &[0x47], "Gigabyte GeForce RTX 2070 SUPER"),
    card(0x1E87, 0x37A7, &[0x47], "Gigabyte GeForce RTX 2080"),
    card(0x1E89, 0x3FC9, &[0x47], "Gigabyte GeForce RTX 2060"),
    card(0x1F02, 0x37AD, &[0x47], "Gigabyte GeForce RTX 2070"),
    card(0x1F02, 0x37C2, &[0x47], "Gigabyte GeForce RTX 2070"),
    card(0x1F02, 0x37C8, &[0x47], "Gigabyte GeForce RTX 2070"),
    card(0x1F06, 0x3FED, &[0x47], "Gigabyte GeForce RTX 2060 SUPER"),
    card(0x1F06, 0x3FFE, &[0x47], "Gigabyte GeForce RTX 2060 SUPER"),
    card(0x1F06, 0x4009, &[0x47], "Gigabyte GeForce RTX 2060 SUPER"),
    card(0x1F06, 0x404A, &[0x47], "Gigabyte GeForce RTX 2060 SUPER"),
    card(0x1F07, 0x37AD, &[0x47], "Gigabyte GeForce RTX 2070"),
    card(0x1F08, 0x37CE, &[0x47], "Gigabyte GeForce RTX 2060"),
    card(0x1F08, 0x3FC2, &[0x47], "Gigabyte GeForce RTX 2060"),
    card(0x1F08, 0x3FC9, &[0x47], "Gigabyte GeForce RTX 2060"),
    card(0x1F08, 0x3FD0, &[0x47], "Gigabyte GeForce RTX 2060"),
    card(0x1F82, 0x3FE4, &[0x55], "Gigabyte GeForce GTX 1650"),
    card(0x2182, 0x3FC5, &[0x47], "Gigabyte GeForce GTX 1660 Ti"),
    card(0x2184, 0x3FC7, &[0x47], "Gigabyte GeForce GTX 1660"),
    card(0x21C4, 0x4014, &[0x47], "Gigabyte GeForce GTX 1660 SUPER"),
    card(0x2204, 0x4043, &[0x62], "Gigabyte GeForce RTX 3090"),
    card(0x2206, 0x403F, &[0x62], "Gigabyte GeForce RTX 3080"),
    card(0x2206, 0x4040, &[0x63], "Gigabyte GeForce RTX 3080"),
    card(0x2206, 0x404B, &[0x63], "Gigabyte GeForce RTX 3080"),
    card(0x2208, 0x4085, &[0x63], "Gigabyte GeForce RTX 3080 Ti"),
    card(0x2208, 0x4086, &[0x63], "Gigabyte GeForce RTX 3080 Ti"),
    card(0x2208, 0x4088, &[0x62], "Gigabyte GeForce RTX 3080 Ti"),
    card(0x220A, 0x40A2, &[0x62], "Gigabyte GeForce RTX 3080 12GB"),
    card(0x2216, 0x403F, &[0x62], "Gigabyte GeForce RTX 3080"),
    card(0x2216, 0x404B, &[0x63], "Gigabyte GeForce RTX 3080"),
    card(0x2482, 0x408C, &[0x63], "Gigabyte GeForce RTX 3070 Ti"),
    card(0x2482, 0x408F, &[0x62], "Gigabyte GeForce RTX 3070 Ti"),
    card(0x2482, 0x4090, &[0x63], "Gigabyte GeForce RTX 3070 Ti"),
    card(0x2484, 0x404C, &[0x62], "Gigabyte GeForce RTX 3070"),
    card(0x2484, 0x404D, &[0x63], "Gigabyte GeForce RTX 3070"),
    card(0x2484, 0x404E, &[0x63], "Gigabyte GeForce RTX 3070"),
    card(0x2486, 0x405B, &[0x63], "Gigabyte GeForce RTX 3060 Ti"),
    card(0x2487, 0x4072, &[0x63], "Gigabyte GeForce RTX 3060"),
    card(0x2487, 0x4073, &[0x63], "Gigabyte GeForce RTX 3060"),
    card(0x2487, 0x4074, &[0x62], "Gigabyte GeForce RTX 3060"),
    card(0x2488, 0x404C, &[0x62], "Gigabyte GeForce RTX 3070"),
    card(0x2488, 0x404D, &[0x63], "Gigabyte GeForce RTX 3070"),
    card(0x2488, 0x404E, &[0x63], "Gigabyte GeForce RTX 3070"),
    card(0x2489, 0x405B, &[0x63], "Gigabyte GeForce RTX 3060 Ti"),
    card(0x2489, 0x4060, &[0x63], "Gigabyte GeForce RTX 3060 Ti"),
    card(0x2489, 0x4077, &[0x63], "Gigabyte GeForce RTX 3060 Ti"),
    card(0x2503, 0x4072, &[0x63], "Gigabyte GeForce RTX 3060"),
    card(0x2503, 0x4073, &[0x63], "Gigabyte GeForce RTX 3060"),
    card(0x2503, 0x4074, &[0x62], "Gigabyte GeForce RTX 3060"),
    card(0x2504, 0x4071, &[0x63], "Gigabyte GeForce RTX 3060"),
    card(0x2504, 0x4072, &[0x63], "Gigabyte GeForce RTX 3060"),
    card(0x2504, 0x4073, &[0x63], "Gigabyte GeForce RTX 3060"),
    card(0x2504, 0x4074, &[0x62], "Gigabyte GeForce RTX 3060"),
    card(0x2507, 0x40AA, &[0x62], "Gigabyte GeForce RTX 3050"),
    card(0x2705, 0x413E, &[0x71], "Gigabyte GeForce RTX 4070 Ti SUPER"),
    card(0x2705, 0x413F, &[0x71], "Gigabyte GeForce RTX 4070 Ti SUPER"),
    card(0x2803, 0x40F8, &[0x71], "Gigabyte GeForce RTX 4060 Ti"),
    card(0x2803, 0x4113, &[0x71], "Gigabyte GeForce RTX 4060 Ti"),
    card(0x2805, 0x4112, &[0x71], "Gigabyte GeForce RTX 4060 Ti 16GB"),
    card(0x2882, 0x4109, &[0x55], "Gigabyte GeForce RTX 4060"),
    // Five zones.
    five(AMD, 0x73AF, 0x2332, 0x70, "Gigabyte Radeon RX 6900 XT"),
    five(AMD, 0x73AF, 0x2333, 0x70, "Gigabyte Radeon RX 6900 XT"),
    five(AMD, 0x73BF, 0x2327, 0x62, "Gigabyte Radeon RX 6800"),
    five(AMD, 0x73BF, 0x2328, 0x62, "Gigabyte Radeon RX 6800 XT"),
    five(AMD, 0x73BF, 0x232C, 0x62, "Gigabyte Radeon RX 6900 XT"),
    five(AMD, 0x73DF, 0x232D, 0x62, "Gigabyte Radeon RX 6700 XT"),
    five(AMD, 0x73DF, 0x2331, 0x63, "Gigabyte Radeon RX 6700 XT"),
    five(AMD, 0x73DF, 0x2407, 0x70, "Gigabyte Radeon RX 6750 XT"),
    five(AMD, 0x73DF, 0x2408, 0x62, "Gigabyte Radeon RX 6750 XT"),
    five(AMD, 0x744C, 0x240C, 0x62, "Gigabyte Radeon RX 7900 XT"),
    five(AMD, 0x744C, 0x240D, 0x71, "Gigabyte Radeon RX 7900 XTX"),
    five(AMD, 0x744C, 0x240E, 0x62, "Gigabyte Radeon RX 7900 XTX"),
    five(AMD, 0x744C, 0x2410, 0x62, "Gigabyte Radeon RX 7900 GRE"),
    five(AMD, 0x747E, 0x2413, 0x62, "Gigabyte Radeon RX 7800 XT"),
    five(AMD, 0x747E, 0x2414, 0x62, "Gigabyte Radeon RX 7700 XT"),
    five(NVIDIA, 0x1E07, 0x37BC, 0x50, "Gigabyte GeForce RTX 2080 Ti"),
    five(NVIDIA, 0x1E07, 0x37BD, 0x50, "Gigabyte GeForce RTX 2080 Ti"),
    five(NVIDIA, 0x1E07, 0x37BF, 0x50, "Gigabyte GeForce RTX 2080 Ti"),
    five(NVIDIA, 0x1E81, 0x3FF3, 0x50, "Gigabyte GeForce RTX 2080 SUPER"),
    five(NVIDIA, 0x1E81, 0x3FF4, 0x50, "Gigabyte GeForce RTX 2080 SUPER"),
    five(NVIDIA, 0x1E81, 0x4002, 0x51, "Gigabyte GeForce RTX 2080 SUPER"),
    five(NVIDIA, 0x1E81, 0x4003, 0x51, "Gigabyte GeForce RTX 2080 SUPER"),
    five(NVIDIA, 0x1E81, 0x4004, 0x08, "Gigabyte GeForce RTX 2080 SUPER"),
    five(NVIDIA, 0x1E81, 0x4005, 0x08, "Gigabyte GeForce RTX 2080 SUPER"),
    five(NVIDIA, 0x1E84, 0x3FF5, 0x50, "Gigabyte GeForce RTX 2070 SUPER"),
    five(NVIDIA, 0x1E87, 0x37A2, 0x50, "Gigabyte GeForce RTX 2080"),
    five(NVIDIA, 0x1E87, 0x37B1, 0x50, "Gigabyte GeForce RTX 2080"),
    five(NVIDIA, 0x1E87, 0x37B2, 0x50, "Gigabyte GeForce RTX 2080"),
    five(NVIDIA, 0x1E87, 0x37B3, 0x50, "Gigabyte GeForce RTX 2080"),
    five(NVIDIA, 0x1F06, 0x3FF7, 0x50, "Gigabyte GeForce RTX 2060 SUPER"),
    five(NVIDIA, 0x1F06, 0x3FF8, 0x50, "Gigabyte GeForce RTX 2060 SUPER"),
    five(NVIDIA, 0x1F07, 0x37B4, 0x50, "Gigabyte GeForce RTX 2070"),
    five(NVIDIA, 0x1F07, 0x37B5, 0x50, "Gigabyte GeForce RTX 2070"),
    five(NVIDIA, 0x1F07, 0x37B7, 0x50, "Gigabyte GeForce RTX 2070"),
    five(NVIDIA, 0x2204, 0x4039, 0x65, "Gigabyte GeForce RTX 3090"),
    five(NVIDIA, 0x2204, 0x403A, 0x64, "Gigabyte GeForce RTX 3090"),
    five(NVIDIA, 0x2206, 0x4038, 0x64, "Gigabyte GeForce RTX 3080"),
    five(NVIDIA, 0x2208, 0x4082, 0x64, "Gigabyte GeForce RTX 3080 Ti"),
    five(NVIDIA, 0x2208, 0x4083, 0x65, "Gigabyte GeForce RTX 3080 Ti"),
    five(NVIDIA, 0x220A, 0x40A3, 0x64, "Gigabyte GeForce RTX 3080 12GB"),
    five(NVIDIA, 0x2216, 0x4037, 0x65, "Gigabyte GeForce RTX 3080"),
    five(NVIDIA, 0x2216, 0x4038, 0x64, "Gigabyte GeForce RTX 3080"),
    five(NVIDIA, 0x2482, 0x408E, 0x70, "Gigabyte GeForce RTX 3070 Ti"),
    five(NVIDIA, 0x2484, 0x4069, 0x66, "Gigabyte GeForce RTX 3070"),
    five(NVIDIA, 0x2486, 0x405A, 0x62, "Gigabyte GeForce RTX 3060 Ti"),
    five(NVIDIA, 0x2487, 0x407B, 0x70, "Gigabyte GeForce RTX 3060"),
    five(NVIDIA, 0x2488, 0x4069, 0x66, "Gigabyte GeForce RTX 3070"),
    five(NVIDIA, 0x2489, 0x4076, 0x70, "Gigabyte GeForce RTX 3060 Ti"),
    five(NVIDIA, 0x24C9, 0x40CD, 0x62, "Gigabyte GeForce RTX 3060 Ti"),
    five(NVIDIA, 0x2503, 0x407B, 0x70, "Gigabyte GeForce RTX 3060"),
    five(NVIDIA, 0x2504, 0x407B, 0x70, "Gigabyte GeForce RTX 3060"),
    four(0x2684, 0x40BF, 0x71, "Gigabyte GeForce RTX 4090"),
    five(NVIDIA, 0x2684, 0x40C0, 0x71, "Gigabyte GeForce RTX 4090"),
    five(NVIDIA, 0x2702, 0x4140, 0x72, "Gigabyte GeForce RTX 4080 SUPER"),
    five(NVIDIA, 0x2702, 0x4141, 0x72, "Gigabyte GeForce RTX 4080 SUPER"),
    five(NVIDIA, 0x2704, 0x40BC, 0x71, "Gigabyte GeForce RTX 4080"),
    five(NVIDIA, 0x2704, 0x40BD, 0x71, "Gigabyte GeForce RTX 4080"),
    five(NVIDIA, 0x2705, 0x4136, 0x71, "Gigabyte GeForce RTX 4070 Ti SUPER"),
    five(NVIDIA, 0x2705, 0x413C, 0x71, "Gigabyte GeForce RTX 4070 Ti SUPER"),
    five(NVIDIA, 0x2705, 0x414E, 0x71, "Gigabyte GeForce RTX 4070 Ti SUPER"),
    five(NVIDIA, 0x2709, 0x412B, 0x71, "Gigabyte GeForce RTX 4070"),
    five(NVIDIA, 0x2782, 0x40C6, 0x71, "Gigabyte GeForce RTX 4070 Ti"),
    five(NVIDIA, 0x2782, 0x40C9, 0x71, "Gigabyte GeForce RTX 4070 Ti"),
    five(NVIDIA, 0x2782, 0x40DF, 0x71, "Gigabyte GeForce RTX 4070 Ti"),
    five(NVIDIA, 0x2782, 0x4100, 0x71, "Gigabyte GeForce RTX 4070 Ti"),
    five(NVIDIA, 0x2783, 0x4138, 0x71, "Gigabyte GeForce RTX 4070 SUPER"),
    five(NVIDIA, 0x2783, 0x413A, 0x71, "Gigabyte GeForce RTX 4070 SUPER"),
    five(NVIDIA, 0x2783, 0x4148, 0x71, "Gigabyte GeForce RTX 4070 SUPER"),
    five(NVIDIA, 0x2786, 0x40C6, 0x71, "Gigabyte GeForce RTX 4070"),
    five(NVIDIA, 0x2786, 0x412B, 0x71, "Gigabyte GeForce RTX 4070"),
    five(NVIDIA, 0x2B87, 0x416F, 0x71, "Gigabyte GeForce RTX 5090 D"),
    five(NVIDIA, 0x2B87, 0x4188, 0x71, "Gigabyte GeForce RTX 5090 D"),
    // 64-byte packets.
    packets(AMD, 0x7550, 0x2424, GAMING, Some(0x73), "Gigabyte Radeon RX 9070 XT"),
    packets(AMD, 0x7550, 0x2425, GAMING, Some(0x73), "Gigabyte Radeon RX 9070"),
    packets(AMD, 0x7550, 0x2426, GAMING, Some(0x73), "Gigabyte Radeon RX 9070 XT"),
    packets(AMD, 0x7550, 0x242E, GAMING, Some(0x73), "Gigabyte Radeon RX 9070 GRE"),
    packets(AMD, 0x7550, 0x2431, GAMING, None, "Gigabyte Radeon RX 9070 XT"),
    packets(AMD, 0x7550, 0x2437, GAMING, Some(0x73), "Gigabyte Radeon RX 9070 XT"),
    packets(AMD, 0x7590, 0x2429, GAMING, None, "Gigabyte Radeon RX 9060 XT"),
    packets(AMD, 0x7590, 0x2430, GAMING, Some(0x73), "Gigabyte Radeon RX 9060 XT"),
    packets(AMD, 0x7590, 0x2434, GAMING, None, "Gigabyte Radeon RX 9060 XT"),
    packets(AMD, 0x7590, 0x2438, GAMING, Some(0x73), "Gigabyte Radeon RX 9060 XT"),
    packets(NVIDIA, 0x2B85, 0x416E, GAMING, Some(0x71), "Gigabyte GeForce RTX 5090"),
    packets(NVIDIA, 0x2B85, 0x416F, GAMING, None, "Gigabyte GeForce RTX 5090"),
    packets(NVIDIA, 0x2B85, 0x4171, GAMING, None, "Gigabyte GeForce RTX 5090"),
    packets(NVIDIA, 0x2B85, 0x4172, WATERFORCE, None, "Gigabyte GeForce RTX 5090"),
    packets(NVIDIA, 0x2B85, 0x4199, GAMING, Some(0x71), "Gigabyte GeForce RTX 5090"),
    packets(NVIDIA, 0x2B8C, 0x41CA, MASTER_ICE, None, "Gigabyte GeForce RTX 5090 D V2"),
    packets(NVIDIA, 0x2C02, 0x4176, GAMING, Some(0x71), "Gigabyte GeForce RTX 5080"),
    packets(NVIDIA, 0x2C02, 0x4178, AORUS_MASTER, Some(0x71), "Gigabyte GeForce RTX 5080"),
    packets(NVIDIA, 0x2C02, 0x4179, ONE_ZONE, None, "Gigabyte GeForce RTX 5080"),
    packets(NVIDIA, 0x2C02, 0x418A, AORUS_WATERFORCE, None, "Gigabyte GeForce RTX 5080"),
    packets(NVIDIA, 0x2C02, 0x418B, WATERFORCE, None, "Gigabyte GeForce RTX 5080"),
    packets(NVIDIA, 0x2C02, 0x418C, AORUS_MASTER, Some(0x71), "Gigabyte GeForce RTX 5080"),
    packets(NVIDIA, 0x2C05, 0x417F, ONE_ZONE, None, "Gigabyte GeForce RTX 5070 Ti"),
    packets(NVIDIA, 0x2C05, 0x4180, ONE_ZONE, None, "Gigabyte GeForce RTX 5070 Ti"),
    packets(NVIDIA, 0x2C05, 0x4181, GAMING, None, "Gigabyte GeForce RTX 5070 Ti"),
    packets(NVIDIA, 0x2C05, 0x4182, ONE_ZONE, None, "Gigabyte GeForce RTX 5070 Ti"),
    packets(NVIDIA, 0x2D04, 0x4191, ONE_ZONE, None, "Gigabyte GeForce RTX 5060 Ti"),
    packets(NVIDIA, 0x2D04, 0x4192, ONE_ZONE, None, "Gigabyte GeForce RTX 5060 Ti"),
    packets(NVIDIA, 0x2F04, 0x4174, GAMING, None, "Gigabyte GeForce RTX 5070"),
    packets(NVIDIA, 0x2F04, 0x417D, ONE_ZONE, None, "Gigabyte GeForce RTX 5070"),
    packets(NVIDIA, 0x2F04, 0x4184, ONE_ZONE, None, "Gigabyte GeForce RTX 5070"),
    packets(NVIDIA, 0x2F04, 0x4185, ONE_ZONE, None, "Gigabyte GeForce RTX 5070"),
];

/// The cards Candela names when it finds them, and sends nothing: no identity
/// question, no colour. The comment gives the address the sources write to.
#[rustfmt::skip]
pub const LEFT_ALONE: &[GigabyteCard] = &[
    // G2 at 0x71 in one source, a chip that hangs (section 11).
    left_alone(0x2783, 0x4139, HANGS, "Gigabyte GeForce RTX 4070 SUPER"),
    // G2 in one source, G1 in the other (question 80). At 0x71:
    left_alone(0x2684, 0x40E4, DISPUTED, "Gigabyte GeForce RTX 4090"),
    left_alone(0x2704, 0x40BE, DISPUTED, "Gigabyte GeForce RTX 4080"),
    left_alone(0x2704, 0x40C5, DISPUTED, "Gigabyte GeForce RTX 4080"),
    left_alone(0x2782, 0x40BB, DISPUTED, "Gigabyte GeForce RTX 4070 Ti"),
    left_alone(0x2782, 0x40CA, DISPUTED, "Gigabyte GeForce RTX 4070 Ti"),
    left_alone(0x2782, 0x40D2, DISPUTED, "Gigabyte GeForce RTX 4070 Ti"),
    left_alone(0x2782, 0x40EC, DISPUTED, "Gigabyte GeForce RTX 4070 Ti"),
    left_alone(0x2786, 0x40E6, DISPUTED, "Gigabyte GeForce RTX 4070"),
    left_alone(0x2786, 0x40ED, DISPUTED, "Gigabyte GeForce RTX 4070"),
    // At 0x63:
    left_alone(0x2204, 0x4044, DISPUTED, "Gigabyte GeForce RTX 3090"),
    left_alone(0x2208, 0x4087, DISPUTED, "Gigabyte GeForce RTX 3080 Ti"),
    // At 0x62:
    left_alone(0x2486, 0x405E, DISPUTED, "Gigabyte GeForce RTX 3060 Ti"),
    left_alone(0x2489, 0x405E, DISPUTED, "Gigabyte GeForce RTX 3060 Ti"),
    // G2 at 0x50 in one source, G1 at 0x47 in the other:
    left_alone(0x1E84, 0x3FF6, DISPUTED, "Gigabyte GeForce RTX 2070 SUPER"),
];

/// The card with these PCI ids, if Candela drives it or leaves it alone
/// ([`LEFT_ALONE`]). All four must match.
pub fn find_card(ids: &PciIds) -> Option<&'static GigabyteCard> {
    if ids.subsystem_vendor != GIGABYTE {
        return None;
    }
    SUPPORTED.iter().chain(LEFT_ALONE).find(|c| {
        c.vendor == ids.vendor && c.device == ids.device && c.subsystem == ids.subsystem_device
    })
}

/// Whether `ids` is a Gigabyte card with an NVIDIA or AMD GPU, for the note naming cards
/// that aren't in [`SUPPORTED`].
pub fn is_gigabyte_card(ids: &PciIds) -> bool {
    ids.subsystem_vendor == GIGABYTE && (ids.vendor == NVIDIA || ids.vendor == AMD)
}
