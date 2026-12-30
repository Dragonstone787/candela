//! MSI's graphics cards, one colour each: GeForce RTX 50 and RTX 40 cards (the second
//! register map, M2), and GeForce GTX 10 to RTX 30 and Radeon RX 5000 to RX 7000
//! cards (the first, M1, in [`first_map`]).
//!
//! **Experimental and untested.** Built in Candela's clean-room process from the
//! protocols called M1 and M2 in `docs/protocols/gpu-lighting.md` alone, the way
//! OpenRGB drives these cards (the third check, item 56; wave 2, items 82 to 84).
//!
//! Which map a card has goes by its GPU ([`map`]). Every card is at 0x68, on NVIDIA's
//! I²C port 1 or AMD's OEM line. MSI's second chip at 0x38, which owners have seen on
//! some cards, has no public driver: nothing goes there (item 84).
//!
//! # RTX 40 cards
//!
//! The RTX 50's still colour below, and nothing of their own: still colours only,
//! once for each lasting change, as each colour passes through the card's own show
//! (item 83). The identity of register `EC` is read and logged, and refuses nothing:
//! what these cards hold there is in no source, and the public driver goes by the ids
//! and the port alone. [`allowed_still`] takes only what the still colour writes.
//!
//! # Protocol
//!
//! One-byte registers at 0x68 on the card's I²C port 1, the static colour as
//! `2E: 00`, `22: 1C`, `30: R`, `31: G`, `32: B`, `36: 64`, `22: 13`: the card's own
//! show first, then the colour, full brightness and the static mode. The whole
//! sequence goes out for every colour.
//!
//! An effect of the card's own starts the same way, `2E: 00` and `22: 1C` (the wave's
//! after `46`, which way it moves and whether it takes the colours; the hue cycle's
//! before it). Then its colours: a breathing's in the blocks `27` and `28` (B G R), a
//! wave's in all three blocks to `29`, a meteor's in `30` to `32`. Then `36` the
//! brightness in five steps, `38` the speed in three, and its mode in `22` last.
//!
//! Each write is followed by a pause of 20 ms ([`GAP`]). Register `3F` saves, `5B` and
//! `EF` belong to the firmware's update: none of them is in [`allowed`], and the only
//! blocks there end long before them. MSI's program can also stream colours to these
//! cards, which speaks against their being saved, but nobody has shown it: they get
//! still colours and their own effects only. Until the third check Candela wrote them
//! as MSI's program does (`06: 01`, the colour as a block to `27`): no public driver
//! sends that.
//!
//! # Which card it is
//!
//! The four bytes of register `EC`: the kind of lighting, the card code, the firmware's
//! version. An RTX 50 card has the code `50 00` or the kind `81`. What MSI's older cards
//! hold there is in no source, so on an RTX 40 it is only logged. The read is MSI's
//! program's; no public driver has an identity for these cards, only the ids. It writes
//! nothing, and stays as one more check on the RTX 50.
//!
//! MSI may offer Windows' Dynamic Lighting for some of these cards (questions 1 and 2).
//! Candela can't tell such a card, which Windows then writes to as well.

use crate::bus::{Op, SharedBus};
use crate::card_light::{
    Card, CardLight, Identified, Lighting, Link, STILL, own, pace, unidentified,
};
use crate::conflicts;
use crate::pci::PciIds;
use candela_core::{OwnEffect, OwnKind, OwnPlay, Rgb, ZoneInfo, ZoneLayout};
use std::time::Duration;

mod first_map;

/// Driver name, used in device ids and `disabled_drivers`.
pub const DRIVER: &str = "msi_gpu";

const NVIDIA: u16 = 0x10DE;
const AMD: u16 = 0x1002;
/// MSI's PCI subsystem vendor id.
const MSI: u16 = 0x1462;
const ADDRESS: u8 = 0x68;

/// The GPUs of the RTX 50 series (section 4, M2), and those of the RTX 40 cards in
/// the second map's table.
const RTX_50_GPUS: [u16; 8] = [0x2B85, 0x2B87, 0x2B8C, 0x2C02, 0x2C05, 0x2D04, 0x2D05, 0x2F04];
const RTX_40_GPUS: [u16; 10] = [
    0x2684, 0x2702, 0x2704, 0x2705, 0x2782, 0x2783, 0x2786, 0x2803, 0x2805, 0x2882,
];
/// The GPUs of the first map's table, NVIDIA's and AMD's.
const FIRST_MAP_GEFORCES: [u16; 30] = [
    0x1B81, 0x1E07, 0x1E81, 0x1E82, 0x1E84, 0x1E87, 0x1E89, 0x1F02, 0x1F06, 0x1F07,
    0x1F08, 0x2182, 0x2184, 0x21C4, 0x2203, 0x2204, 0x2206, 0x2208, 0x220A, 0x2216,
    0x2482, 0x2484, 0x2486, 0x2487, 0x2488, 0x2489, 0x24C9, 0x2503, 0x2504, 0x2507,
];
const FIRST_MAP_RADEONS: [u16; 8] = [0x731F, 0x73A5, 0x73AF, 0x73BF, 0x73DF, 0x73EF, 0x73FF, 0x744C];

/// Which of the two register maps a card's controller has (section 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Map {
    /// M1: GeForce GTX 10 to RTX 30, Radeon RX 5000 to RX 7000. Live colours.
    First,
    /// M2 on an RTX 40: still colours only.
    Rtx40,
    /// M2 on an RTX 50: still colours and effects of its own.
    Rtx50,
}

/// The map of a card of [`SUPPORTED`], by its GPU, as the description's tables go.
/// `None` for a GPU in none of them: such a card gets nothing.
fn map(card: &Card) -> Option<Map> {
    let among = |gpus: &[u16]| gpus.contains(&card.device);
    match card.vendor {
        NVIDIA if among(&RTX_50_GPUS) => Some(Map::Rtx50),
        NVIDIA if among(&RTX_40_GPUS) => Some(Map::Rtx40),
        NVIDIA if among(&FIRST_MAP_GEFORCES) => Some(Map::First),
        AMD if among(&FIRST_MAP_RADEONS) => Some(Map::First),
        _ => None,
    }
}

const IDENTITY: u8 = 0xEC;
/// Written 0x00 before every change; what it means, nobody knows.
const BEFORE: (u8, u8) = (0x2E, 0x00);
const MODE: u8 = 0x22;
/// The card's own show, which comes before every change.
const IDLE: (u8, u8) = (MODE, 0x1C);
const STATIC: (u8, u8) = (MODE, 0x13);
/// The static colour, and a meteor's: red, green, blue.
const RGB: [u8; 3] = [0x30, 0x31, 0x32];
/// The blocks of an effect's colours, B G R each.
const COLOURS: [u8; 3] = [0x27, 0x28, 0x29];
const BRIGHTNESS: u8 = 0x36;
const FULL_BRIGHTNESS: (u8, u8) = (BRIGHTNESS, 5 * BRIGHTNESS_STEP);
/// The brightness has five steps.
const BRIGHTNESS_STEP: u8 = 0x14;
const SPEED: u8 = 0x38;
/// Of the hue cycle and the wave: the second direction, and whether they take the
/// three colours.
const MOVES: u8 = 0x46;
const OTHER_WAY: u8 = 0x02;
const IN_COLOURS: u8 = 0x01;

/// The effects' modes.
const BREATHING: u8 = 0x04;
const CYCLE: u8 = 0x07;
const WAVE: u8 = 0x08;
const METEOR: u8 = 0x16;

/// OpenRGB waits 20 ms after each write.
const GAP: Duration = Duration::from_millis(20);

const fn card(device: u16, subsystem: u16, name: &'static str) -> Card {
    Card {
        name,
        vendor: NVIDIA,
        device,
        subsystem_vendor: MSI,
        subsystem,
        address: ADDRESS,
    }
}

const fn radeon(device: u16, subsystem: u16, name: &'static str) -> Card {
    Card {
        vendor: AMD,
        ..card(device, subsystem, name)
    }
}

/// The cards Candela drives (section 2): the RTX 50, the RTX 40 and the first map's.
#[rustfmt::skip]
pub const SUPPORTED: &[Card] = &[
    card(0x2B85, 0x5300, "MSI GeForce RTX 5090"),
    card(0x2B85, 0x5301, "MSI GeForce RTX 5090"),
    card(0x2B85, 0x5302, "MSI GeForce RTX 5090"),
    card(0x2B85, 0x5303, "MSI GeForce RTX 5090"),
    card(0x2C02, 0x5312, "MSI GeForce RTX 5080"),
    card(0x2C02, 0x5313, "MSI GeForce RTX 5080"),
    card(0x2C02, 0x5314, "MSI GeForce RTX 5080"),
    card(0x2C02, 0x5315, "MSI GeForce RTX 5080"),
    card(0x2C05, 0x5314, "MSI GeForce RTX 5070 Ti"),
    card(0x2C05, 0x5315, "MSI GeForce RTX 5070 Ti"),
    card(0x2D04, 0x5353, "MSI GeForce RTX 5060 Ti"),
    card(0x2D04, 0x5354, "MSI GeForce RTX 5060 Ti"),
    card(0x2D04, 0x5360, "MSI GeForce RTX 5060 Ti"),
    card(0x2D05, 0x5372, "MSI GeForce RTX 5060"),
    card(0x2F04, 0x5322, "MSI GeForce RTX 5070"),
    // RTX 40, the second map too (item 83).
    card(0x2684, 0x5102, "MSI GeForce RTX 4090"),
    card(0x2684, 0x5103, "MSI GeForce RTX 4090"),
    card(0x2684, 0x5104, "MSI GeForce RTX 4090"),
    card(0x2684, 0x5105, "MSI GeForce RTX 4090"),
    card(0x2684, 0x510B, "MSI GeForce RTX 4090"),
    card(0x2702, 0x5110, "MSI GeForce RTX 4080 SUPER"),
    card(0x2702, 0x5111, "MSI GeForce RTX 4080 SUPER"),
    card(0x2702, 0x5117, "MSI GeForce RTX 4080 SUPER"),
    card(0x2702, 0x511A, "MSI GeForce RTX 4080 SUPER"),
    card(0x2704, 0x5110, "MSI GeForce RTX 4080"),
    card(0x2704, 0x5111, "MSI GeForce RTX 4080"),
    card(0x2704, 0x5115, "MSI GeForce RTX 4080"),
    card(0x2704, 0x511A, "MSI GeForce RTX 4080"),
    card(0x2705, 0x5139, "MSI GeForce RTX 4070 Ti SUPER"),
    card(0x2705, 0xE130, "MSI GeForce RTX 4070 Ti SUPER"),
    card(0x2705, 0xE132, "MSI GeForce RTX 4070 Ti SUPER"),
    card(0x2705, 0xE13D, "MSI GeForce RTX 4070 Ti SUPER"),
    card(0x2705, 0xE13E, "MSI GeForce RTX 4070 Ti SUPER"),
    card(0x2782, 0x5132, "MSI GeForce RTX 4070 Ti"),
    card(0x2782, 0x5133, "MSI GeForce RTX 4070 Ti"),
    card(0x2782, 0x5139, "MSI GeForce RTX 4070 Ti"),
    card(0x2782, 0xE132, "MSI GeForce RTX 4070 Ti"),
    card(0x2783, 0x513F, "MSI GeForce RTX 4070 SUPER"),
    card(0x2783, 0xE131, "MSI GeForce RTX 4070 SUPER"),
    card(0x2783, 0xE134, "MSI GeForce RTX 4070 SUPER"),
    card(0x2786, 0x5136, "MSI GeForce RTX 4070"),
    card(0x2786, 0x513F, "MSI GeForce RTX 4070"),
    card(0x2786, 0xE131, "MSI GeForce RTX 4070"),
    card(0x2803, 0x5152, "MSI GeForce RTX 4060 Ti"),
    // The next row is from OpenRGB's list, not the description's table (item 83).
    card(0x2805, 0x5170, "MSI GeForce RTX 4060 Ti 16GB"),
    card(0x2805, 0x5171, "MSI GeForce RTX 4060 Ti 16GB"),
    card(0x2805, 0x5172, "MSI GeForce RTX 4060 Ti 16GB"),
    card(0x2882, 0x5160, "MSI GeForce RTX 4060"),
    card(0x2882, 0x5164, "MSI GeForce RTX 4060"),
    // The first map (item 82).
    radeon(0x731F, 0xC810, "MSI Radeon RX 5600 XT"),
    radeon(0x73A5, 0x3955, "MSI Radeon RX 6950 XT"),
    radeon(0x73AF, 0x3955, "MSI Radeon RX 6900 XT"),
    radeon(0x73BF, 0x3951, "MSI Radeon RX 6800 XT"),
    radeon(0x73BF, 0x3952, "MSI Radeon RX 6900 XT"),
    radeon(0x73BF, 0x3953, "MSI Radeon RX 6800 XT"),
    radeon(0x73BF, 0x3955, "MSI Radeon RX 6950 XT"),
    radeon(0x73BF, 0x3956, "MSI Radeon RX 6800"),
    radeon(0x73BF, 0x3961, "MSI Radeon RX 6800"),
    radeon(0x73DF, 0x3981, "MSI Radeon RX 6700 XT"),
    radeon(0x73DF, 0x3990, "MSI Radeon RX 6750 XT"),
    radeon(0x73EF, 0x5026, "MSI Radeon RX 6650 XT"),
    radeon(0x73FF, 0x5020, "MSI Radeon RX 6600 XT"),
    radeon(0x744C, 0x5200, "MSI Radeon RX 7900 XTX"),
    radeon(0x744C, 0x5201, "MSI Radeon RX 7900 XT"),
    card(0x1B81, 0x3306, "MSI GeForce GTX 1070"),
    card(0x1E07, 0x3715, "MSI GeForce RTX 2080 Ti"),
    card(0x1E07, 0x3716, "MSI GeForce RTX 2080 Ti"),
    card(0x1E07, 0x3717, "MSI GeForce RTX 2080 Ti"),
    card(0x1E07, 0x371E, "MSI GeForce RTX 2080 Ti"),
    card(0x1E81, 0xC724, "MSI GeForce RTX 2080 SUPER"),
    card(0x1E82, 0x372E, "MSI GeForce RTX 2080"),
    card(0x1E84, 0x373E, "MSI GeForce RTX 2070 SUPER"),
    card(0x1E84, 0x373F, "MSI GeForce RTX 2070 SUPER"),
    card(0x1E84, 0x37B6, "MSI GeForce RTX 2070 SUPER"),
    card(0x1E84, 0xC726, "MSI GeForce RTX 2070 SUPER"),
    card(0x1E84, 0xC727, "MSI GeForce RTX 2070 SUPER"),
    card(0x1E84, 0xC730, "MSI GeForce RTX 2070 SUPER"),
    card(0x1E87, 0x3721, "MSI GeForce RTX 2080"),
    card(0x1E87, 0x3726, "MSI GeForce RTX 2080"),
    card(0x1E87, 0x3727, "MSI GeForce RTX 2080"),
    card(0x1E87, 0x3728, "MSI GeForce RTX 2080"),
    card(0x1E89, 0x3752, "MSI GeForce RTX 2060"),
    card(0x1F02, 0x3733, "MSI GeForce RTX 2070"),
    card(0x1F02, 0x3734, "MSI GeForce RTX 2070"),
    card(0x1F06, 0xC752, "MSI GeForce RTX 2060 SUPER"),
    card(0x1F06, 0xC754, "MSI GeForce RTX 2060 SUPER"),
    card(0x1F07, 0x3732, "MSI GeForce RTX 2070"),
    card(0x1F07, 0x3734, "MSI GeForce RTX 2070"),
    card(0x1F08, 0x3752, "MSI GeForce RTX 2060"),
    card(0x1F08, 0x3754, "MSI GeForce RTX 2060"),
    card(0x2182, 0x375A, "MSI GeForce GTX 1660 Ti"),
    card(0x2182, 0x375C, "MSI GeForce GTX 1660 Ti"),
    card(0x2184, 0x3790, "MSI GeForce GTX 1660"),
    card(0x21C4, 0xC758, "MSI GeForce GTX 1660 SUPER"),
    card(0x21C4, 0xC759, "MSI GeForce GTX 1660 SUPER"),
    card(0x2203, 0x5090, "MSI GeForce RTX 3090 Ti"),
    card(0x2203, 0x5091, "MSI GeForce RTX 3090 Ti"),
    card(0x2204, 0x3882, "MSI GeForce RTX 3090"),
    card(0x2204, 0x3883, "MSI GeForce RTX 3090"),
    card(0x2204, 0x3884, "MSI GeForce RTX 3090"),
    card(0x2206, 0x3892, "MSI GeForce RTX 3080"),
    card(0x2206, 0x3897, "MSI GeForce RTX 3080"),
    card(0x2206, 0x389B, "MSI GeForce RTX 3080"),
    card(0x2208, 0x3897, "MSI GeForce RTX 3080 Ti"),
    card(0x2208, 0x389B, "MSI GeForce RTX 3080 Ti"),
    card(0x220A, 0x3897, "MSI GeForce RTX 3080 12GB"),
    card(0x220A, 0x389B, "MSI GeForce RTX 3080 12GB"),
    card(0x2216, 0x3897, "MSI GeForce RTX 3080"),
    card(0x2216, 0x389B, "MSI GeForce RTX 3080"),
    card(0x2482, 0x5051, "MSI GeForce RTX 3070 Ti"),
    card(0x2482, 0x5052, "MSI GeForce RTX 3070 Ti"),
    card(0x2484, 0x3901, "MSI GeForce RTX 3070"),
    card(0x2484, 0x3903, "MSI GeForce RTX 3070"),
    card(0x2484, 0x3904, "MSI GeForce RTX 3070"),
    card(0x2484, 0x390C, "MSI GeForce RTX 3070"),
    card(0x2486, 0x3903, "MSI GeForce RTX 3060 Ti"),
    card(0x2486, 0x3973, "MSI GeForce RTX 3060 Ti"),
    card(0x2487, 0x3903, "MSI GeForce RTX 3060"),
    card(0x2487, 0x3976, "MSI GeForce RTX 3060"),
    card(0x2488, 0x3901, "MSI GeForce RTX 3070"),
    card(0x2488, 0x3902, "MSI GeForce RTX 3070"),
    card(0x2488, 0x3904, "MSI GeForce RTX 3070"),
    card(0x2488, 0x390C, "MSI GeForce RTX 3070"),
    card(0x2489, 0x3903, "MSI GeForce RTX 3060 Ti"),
    card(0x2489, 0x3973, "MSI GeForce RTX 3060 Ti"),
    card(0x24C9, 0x5058, "MSI GeForce RTX 3060 Ti"),
    card(0x24C9, 0x505A, "MSI GeForce RTX 3060 Ti"),
    card(0x2503, 0x3903, "MSI GeForce RTX 3060"),
    card(0x2503, 0x3976, "MSI GeForce RTX 3060"),
    card(0x2504, 0x3903, "MSI GeForce RTX 3060"),
    card(0x2504, 0x3976, "MSI GeForce RTX 3060"),
    card(0x2507, 0xC979, "MSI GeForce RTX 3050"),
];

/// Whether `ids` is an MSI card with an NVIDIA or, since wave 2, an AMD GPU, for the
/// note naming cards that aren't in [`SUPPORTED`].
pub fn is_msi_card(ids: &PciIds) -> bool {
    [NVIDIA, AMD].contains(&ids.vendor) && ids.subsystem_vendor == MSI
}

fn identity(addr: u8) -> Op {
    Op::ReadI2cBlock {
        addr,
        cmd: IDENTITY,
        len: 4,
    }
}

fn write(addr: u8, (cmd, value): (u8, u8)) -> Op {
    Op::WriteByteData { addr, cmd, value }
}

fn colour(addr: u8, register: u8, c: Rgb) -> Op {
    Op::I2cWrite {
        addr,
        data: vec![register, c.b, c.g, c.r],
    }
}

/// A colour in the three registers of the static one.
fn rgb(addr: u8, c: Rgb) -> [Op; 3] {
    let [r, g, b] = RGB;
    [(r, c.r), (g, c.g), (b, c.b)].map(|value| write(addr, value))
}

/// The allow-list. One transfer at a time, so that none goes out without the pause:
/// the identity, a colour block, or a register with a value it takes. `06`, which
/// only MSI's program writes, is not among them.
fn allowed(addr: u8, ops: &[Op]) -> bool {
    let [op] = ops else {
        return false;
    };
    match *op {
        Op::I2cWrite { addr: to, ref data } => {
            to == addr && matches!(data[..], [register, _, _, _] if COLOURS.contains(&register))
        }
        Op::WriteByteData {
            addr: to,
            cmd,
            value,
        } => {
            to == addr
                && match (cmd, value) {
                    BEFORE | IDLE | STATIC => true,
                    (MODE, BREATHING | CYCLE | WAVE | METEOR) => true,
                    (0x30..=0x32, _) => true,
                    (BRIGHTNESS, _) => (1..=5).any(|step| value == step * BRIGHTNESS_STEP),
                    (SPEED, 0x01 | 0x02 | 0x04) => true,
                    (MOVES, _) => value <= OTHER_WAY | IN_COLOURS,
                    _ => false,
                }
        }
        _ => *op == identity(addr),
    }
}

/// The allow-list of an RTX 40 card, which gets still colours only: of [`allowed`],
/// the identity and what the still colour writes, nothing of the effects.
fn allowed_still(addr: u8, ops: &[Op]) -> bool {
    allowed(addr, ops)
        && match ops {
            [Op::WriteByteData { cmd, value, .. }] => matches!(
                (*cmd, *value),
                BEFORE | IDLE | STATIC | FULL_BRIGHTNESS | (0x30..=0x32, _)
            ),
            _ => ops == [identity(addr)],
        }
}

struct OneColour {
    addr: u8,
    /// Two kinds of lighting take the wave's two directions the other way round.
    swapped: bool,
}

impl Lighting for OneColour {
    fn show(&self, colours: &[Rgb], _shown: Option<&[Rgb]>) -> Vec<Vec<Op>> {
        let addr = self.addr;
        colours
            .iter()
            .flat_map(|&c| {
                let mut ops = vec![write(addr, BEFORE), write(addr, IDLE)];
                ops.extend(rgb(addr, c));
                ops.extend([write(addr, FULL_BRIGHTNESS), write(addr, STATIC)]);
                ops
            })
            .map(|op| vec![op])
            .collect()
    }

    fn own_effects(&self) -> Vec<OwnEffect> {
        vec![
            own(OwnKind::Breathing, 2),
            own(OwnKind::Cycle, 0),
            own(OwnKind::RainbowWave, 0),
            own(OwnKind::Wave, 3),
            own(OwnKind::Chase, 1),
        ]
    }

    fn play(&self, kind: OwnKind, play: &OwnPlay) -> Vec<Vec<Op>> {
        let addr = self.addr;
        let way = if play.reverse != self.swapped {
            OTHER_WAY
        } else {
            0x00
        };
        let first = play.colours.first().copied().unwrap_or(Rgb::WHITE);
        // The blocks of the first `n` colours, from the first again where too few came.
        let blocks = |n| {
            let colours = COLOURS.iter().zip(play.colours.iter().cycle()).take(n);
            colours.map(|(&register, &c)| colour(addr, register, c))
        };
        let mut ops = Vec::new();
        // The wave says which way it moves before the start, the hue cycle after it.
        match kind {
            OwnKind::RainbowWave => ops.push(write(addr, (MOVES, way))),
            OwnKind::Wave => ops.push(write(addr, (MOVES, way | IN_COLOURS))),
            _ => {}
        }
        ops.extend([write(addr, BEFORE), write(addr, IDLE)]);
        let mode = match kind {
            OwnKind::Breathing => {
                // Two of the same for one colour that breathes.
                ops.extend(blocks(2));
                BREATHING
            }
            OwnKind::Cycle => {
                ops.push(write(addr, (MOVES, 0x00)));
                CYCLE
            }
            OwnKind::RainbowWave => WAVE,
            OwnKind::Wave => {
                ops.extend(blocks(3));
                WAVE
            }
            OwnKind::Chase => {
                ops.extend(rgb(addr, first));
                METEOR
            }
            OwnKind::Flashing | OwnKind::Twinkle | OwnKind::Fire => return Vec::new(),
        };
        // Three steps for all speeds, the middle one round the usual pace.
        let speed = match pace(kind, play.round) {
            fast if fast < 0.6 => 0x01,
            slow if slow > 1.7 => 0x04,
            _ => 0x02,
        };
        let steps = (play.brightness * 5.0).round().clamp(1.0, 5.0) as u8;
        ops.extend([
            write(addr, (BRIGHTNESS, steps * BRIGHTNESS_STEP)),
            write(addr, (SPEED, speed)),
            write(addr, (MODE, mode)),
        ]);
        ops.into_iter().map(|op| vec![op]).collect()
    }
}

/// An RTX 40 card's lighting: the RTX 50's still colour, and nothing of its own.
struct StillColour(OneColour);

impl Lighting for StillColour {
    fn show(&self, colours: &[Rgb], shown: Option<&[Rgb]>) -> Vec<Vec<Op>> {
        self.0.show(colours, shown)
    }
}

/// Opens an RTX 40 card (item 83). The identity is read for the log, and refuses
/// nothing, not even when nothing answers.
fn open_rtx_40(bus: &SharedBus, card: &'static Card, key: &str, location: &str) -> CardLight {
    let addr = card.address;
    let link = Link::new(bus, addr, allowed_still, GAP);
    match link.read(vec![identity(addr)]) {
        Ok(answer) => tracing::info!("{} ({location}): identity {answer:02X?}", card.name),
        Err(e) => tracing::info!("{} ({location}): no identity read ({e})", card.name),
    }
    let identified = Identified {
        driver: DRIVER,
        maker: "MSI",
        name: card.name,
        key,
        location,
        firmware: None,
        zones: vec![ZoneInfo::new("Card", 1, ZoneLayout::Single)],
        output: STILL,
        clash: conflicts::msi_gpu_clash,
    };
    let lighting = StillColour(OneColour {
        addr,
        swapped: false,
    });
    CardLight::new(identified, link, Box::new(lighting))
}

/// The firmware's version, if the identity is an RTX 50 card's.
fn rtx_50(identity: &[u8]) -> Option<u8> {
    match *identity {
        [0x81, _, _, version] | [_, 0x50, 0x00, version] => Some(version),
        _ => None,
    }
}

/// Reads the controller's identity and builds the device. `Err` is a note for the
/// user. Nothing is written. On an RTX 40 the identity refuses nothing, and a card of
/// the first map has none: its state is read for the stop ([`first_map::open`]). A
/// card of no known map is left alone without a transfer.
pub(crate) fn open(
    bus: &SharedBus,
    card: &'static Card,
    key: &str,
    location: &str,
) -> Result<CardLight, String> {
    match map(card) {
        Some(Map::First) => return Ok(first_map::open(bus, card, key, location)),
        Some(Map::Rtx40) => return Ok(open_rtx_40(bus, card, key, location)),
        Some(Map::Rtx50) => {}
        None => {
            let why = "which register map it has isn't known";
            return Err(format!("{}: {why}; left alone", card.name));
        }
    }
    let addr = card.address;
    let link = Link::new(bus, addr, allowed, GAP);
    let answer = link
        .read(vec![identity(addr)])
        .map_err(|e| unidentified(card.name, Some(&e)))?;
    tracing::info!("{} ({location}): identity {answer:02X?}", card.name);
    let version = rtx_50(&answer).ok_or_else(|| unidentified(card.name, None))?;
    let identified = Identified {
        driver: DRIVER,
        maker: "MSI",
        name: card.name,
        key,
        location,
        firmware: Some(format!("{version:02X}")),
        zones: vec![ZoneInfo::new("Card", 1, ZoneLayout::Single)],
        output: STILL,
        clash: conflicts::msi_gpu_clash,
    };
    let lighting = OneColour {
        addr,
        swapped: [0xC1, 0xD1].contains(&answer[0]),
    };
    Ok(CardLight::new(identified, link, Box::new(lighting)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::Reply;
    use crate::card_light::testing::{
        BLUE, RED, Registers, Rig, Shows, StandIn, check_own_effects, check_random_runs,
        usual,
    };
    use crate::mock::MockBus;
    use candela_core::noise::Rng;
    use candela_core::{Device, DeviceError};
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};
    use std::time::Instant;

    const RTX_50: [u8; 4] = [0x81, 0x50, 0x00, 0x1A];

    fn rig(identity: &[u8]) -> (MockBus, Result<CardLight, String>) {
        let mock = MockBus::new("port");
        let regs = Registers::default();
        regs.set(0xEC, identity);
        mock.attach(0x68, regs);
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x68]).unwrap();
        (mock, open(&bus, &SUPPORTED[0], "pci-01:00.0", "port"))
    }

    fn rw(cmd: u8, value: u8) -> Op {
        write(0x68, (cmd, value))
    }

    /// A register block write: the register, then its bytes.
    fn bw(register: u8, bytes: &[u8]) -> Op {
        Op::I2cWrite {
            addr: 0x68,
            data: [&[register], bytes].concat(),
        }
    }

    /// The static colour of OpenRGB's, as golden packet 2 (item 56), after the identity
    /// of golden packet 38. Golden packet 39, MSI's program's static colour with
    /// `06: 01` and the block at 0x27, no longer goes out.
    fn still(c: Rgb) -> [Op; 7] {
        [
            rw(0x2E, 0x00),
            rw(0x22, 0x1C),
            rw(0x30, c.r),
            rw(0x31, c.g),
            rw(0x32, c.b),
            rw(0x36, 0x64),
            rw(0x22, 0x13),
        ]
    }

    /// Golden packets 38 and 2.
    #[test]
    fn golden_packets() {
        let (mock, dev) = rig(&RTX_50);
        let mut dev = dev.unwrap();
        assert_eq!(
            mock.take_log(),
            [Op::ReadI2cBlock {
                addr: 0x68,
                cmd: 0xEC,
                len: 4
            }]
        );
        assert_eq!(dev.info().firmware.as_deref(), Some("1A"));
        assert_eq!(dev.capabilities().output, STILL);
        dev.start().unwrap();
        assert!(mock.log().is_empty(), "nothing at start");
        dev.write_frame(&[RED]).unwrap();
        assert_eq!(
            mock.take_log(),
            [
                rw(0x2E, 0x00),
                rw(0x22, 0x1C),
                rw(0x30, 0xFF),
                rw(0x31, 0x00),
                rw(0x32, 0x00),
                rw(0x36, 0x64),
                rw(0x22, 0x13)
            ]
        );
        // The same colour isn't sent again, another one with the whole sequence.
        dev.write_frame(&[RED]).unwrap();
        dev.write_frame(&[Rgb::new(1, 2, 3)]).unwrap();
        assert_eq!(mock.take_log(), still(Rgb::new(1, 2, 3)));
        dev.stop().unwrap();
        assert!(mock.log().is_empty(), "nothing at stop");
    }

    #[test]
    fn only_an_rtx_50s_identity_will_do() {
        // Either half of it is enough.
        for good in [[0x00, 0x50, 0x00, 1], [0x81, 0x12, 0x34, 1]] {
            assert!(rig(&good).1.is_ok(), "{good:02X?}");
        }
        for wrong in [
            [0x00; 4],
            [0xFF; 4],
            [0x00, 0x40, 0x00, 1],
            [0x80, 0x00, 0x50, 1],
            [0x00, 0x50, 0x01, 0x81],
        ] {
            let (mock, dev) = rig(&wrong);
            assert!(dev.err().unwrap().ends_with("left alone"), "{wrong:02X?}");
            assert_eq!(mock.log(), [identity(0x68)]);
        }
        assert_eq!(rtx_50(&RTX_50[..3]), None);
        // No answer at all.
        let mock = MockBus::new("port");
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x68]).unwrap();
        assert!(open(&bus, &SUPPORTED[0], "k", "port").is_err());
        assert_eq!(mock.log(), [identity(0x68)]);
    }

    /// A card by the description's tables, as OpenRGB drives it. It takes the registers
    /// over with the mode, after `2E: 00` and `22: 1C`.
    struct Msi {
        identity: [u8; 4],
        registers: BTreeMap<u8, u8>,
        banks: BTreeMap<u8, Rgb>,
        /// It got `2E: 00` and `22: 1C` since its last mode.
        idle: bool,
        shows: Option<Shows>,
        changes: usize,
    }

    impl Msi {
        fn new(identity: [u8; 4]) -> Self {
            Self {
                identity,
                registers: BTreeMap::new(),
                banks: BTreeMap::new(),
                idle: false,
                shows: None,
                changes: 0,
            }
        }

        fn lit(&self) -> Option<Shows> {
            let is = |register| self.registers.get(&register).copied();
            let banks = |many| -> Option<Vec<Rgb>> {
                let all = [0x27, 0x28, 0x29].into_iter().take(many);
                all.map(|bank| self.banks.get(&bank).copied()).collect()
            };
            let rgb = || Some(vec![Rgb::new(is(0x30)?, is(0x31)?, is(0x32)?)]);
            let (bright, speed, moves) = (is(0x36)?, is(0x38), is(0x46));
            let (own, colours, how) = match is(0x22)? {
                0x13 => (None, rgb()?, vec![]),
                0x04 => (Some(OwnKind::Breathing), banks(2)?, vec![speed?]),
                0x07 if moves? == 0x00 => (Some(OwnKind::Cycle), vec![], vec![speed?]),
                0x08 if moves? & 0x01 == 0 => {
                    (Some(OwnKind::RainbowWave), vec![], vec![speed?, moves?])
                }
                0x08 => (Some(OwnKind::Wave), banks(3)?, vec![speed?, moves?]),
                0x16 => (Some(OwnKind::Chase), rgb()?, vec![speed?]),
                _ => return None,
            };
            (self.idle && is(0x2E)? == 0x00).then_some(Shows {
                own,
                colours,
                how: [how, vec![bright]].concat(),
            })
        }
    }

    impl StandIn for Msi {
        fn take(&mut self, op: &Op) -> Result<Reply, String> {
            match *op {
                Op::ReadI2cBlock {
                    cmd: 0xEC, len: 4, ..
                } => return Ok(Reply::Block(self.identity.to_vec())),
                Op::WriteByteData { cmd, value, .. }
                    if match cmd {
                        0x2E => value == 0x00,
                        0x22 => [0x1C, 0x13, 0x04, 0x07, 0x08, 0x16].contains(&value),
                        0x30..=0x32 => true,
                        0x36 => [0x14, 0x28, 0x3C, 0x50, 0x64].contains(&value),
                        0x38 => [0x01, 0x02, 0x04].contains(&value),
                        0x46 => value <= 0x03,
                        _ => false,
                    } =>
                {
                    self.registers.insert(cmd, value);
                    match (cmd, value) {
                        (0x22, 0x1C) => {
                            self.idle = self.registers.get(&0x2E) == Some(&0x00);
                            self.shows = None;
                        }
                        (0x22, _) => {
                            self.shows = self.lit();
                            self.idle = false;
                        }
                        _ => {}
                    }
                }
                Op::I2cWrite { ref data, .. } => match data[..] {
                    [bank @ 0x27..=0x29, b, g, r] => {
                        self.banks.insert(bank, Rgb::new(r, g, b));
                    }
                    _ => return Err("not described".into()),
                },
                _ => return Err("not OpenRGB's".into()),
            }
            self.changes += 1;
            Ok(Reply::Done)
        }

        fn shows(&self) -> Option<Shows> {
            self.shows.clone()
        }

        fn changes(&self) -> usize {
            self.changes
        }

        fn spoil(&mut self, random: &mut Rng) {
            for register in [0x22, 0x2E, 0x30, 0x31, 0x32, 0x36, 0x38, 0x46] {
                self.registers.insert(register, random.next_u64() as u8);
            }
            self.banks.clear();
            self.idle = false;
            self.shows = None;
        }
    }

    fn stand_in(card: &'static Card, identity: [u8; 4]) -> Rig {
        Rig::new(card, Msi::new(identity), open)
    }

    const REVERSES: [OwnKind; 2] = [OwnKind::RainbowWave, OwnKind::Wave];

    #[test]
    fn its_own_effects() {
        for identity in [RTX_50, [0xC1, 0x50, 0x00, 0x1A]] {
            check_own_effects(stand_in(&SUPPORTED[0], identity), &REVERSES, &[]);
        }
    }

    /// The RTX 50 cards, as before wave 2: the RTX 40 cards have a test of their own
    /// below, the first map's are in [`first_map`].
    #[test]
    fn any_card_shows_what_it_was_told_last() {
        let rtx_50 = SUPPORTED.iter().filter(|c| map(c) == Some(Map::Rtx50));
        check_random_runs(rtx_50, |card| stand_in(card, RTX_50));
    }

    /// An RTX 40 card as the description's: what it holds at `EC` is in no source.
    #[test]
    fn an_rtx_40_shows_what_it_was_told_last() {
        let rtx_40 = SUPPORTED.iter().filter(|c| map(c) == Some(Map::Rtx40));
        check_random_runs(rtx_40, |card| stand_in(card, [0x00, 0x40, 0x00, 0x01]));
    }

    fn rtx_40() -> &'static Card {
        SUPPORTED.iter().find(|c| map(c) == Some(Map::Rtx40)).unwrap()
    }

    /// Golden packet 2 on an RTX 40 card (item 83), whatever the identity says, also when
    /// nothing answers it: still colours only, nothing of its own, nothing at the start
    /// or the stop.
    #[test]
    fn an_rtx_40_gets_still_colours_whatever_its_identity() {
        for answer in [Some(RTX_50), Some([0x00; 4]), Some([0xFF; 4]), None] {
            let mock = MockBus::new("port");
            match answer {
                Some(answer) => {
                    let regs = Registers::default();
                    regs.set(0xEC, &answer);
                    mock.attach(0x68, regs);
                }
                None => mock.attach(0x68, |op: &Op| match op {
                    Op::ReadI2cBlock { .. } => Err(DeviceError::Io("no acknowledge".into())),
                    _ => Ok(Reply::Done),
                }),
            }
            let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x68]).unwrap();
            let mut dev = open(&bus, rtx_40(), "k", "port").unwrap();
            assert_eq!(mock.take_log(), [identity(0x68)], "{answer:02X?}");
            assert_eq!(dev.info().firmware, None);
            assert_eq!(dev.capabilities().output, STILL);
            assert!(dev.own_effects().is_empty());
            dev.start().unwrap();
            assert_eq!(mock.take_log(), [], "nothing at start");
            dev.write_frame(&[RED]).unwrap();
            assert_eq!(mock.take_log(), still(RED));
            dev.write_frame(&[RED]).unwrap();
            dev.write_frame(&[Rgb::BLACK]).unwrap();
            assert_eq!(mock.take_log(), still(Rgb::BLACK));
            let cycle = usual(&own(OwnKind::Cycle, 0));
            assert!(matches!(dev.play_own(&cycle), Err(DeviceError::Unsupported(_))));
            dev.stop().unwrap();
            assert_eq!(mock.take_log(), [], "nothing at stop");
        }
    }

    /// Of an RTX 50's allow-list, an RTX 40 card takes the identity and what the still
    /// colour writes; nothing of the effects (item 83).
    #[test]
    fn an_rtx_40_gets_nothing_but_the_still_colour() {
        for cmd in 0..=0xFF {
            for value in 0..=0xFF {
                let known = match cmd {
                    0x2E => value == 0x00,
                    0x22 => [0x1C, 0x13].contains(&value),
                    0x30..=0x32 => true,
                    0x36 => value == 0x64,
                    _ => false,
                };
                let step = format!("{cmd:02X} = {value:02X}");
                assert_eq!(allowed_still(0x68, &[rw(cmd, value)]), known, "{step}");
            }
            for len in 0..=32 {
                assert!(!allowed_still(0x68, &[bw(cmd, &vec![1; len])]));
            }
        }
        assert!(allowed_still(0x68, &[identity(0x68)]));
        let others = [
            identity(0x38),
            Op::ReadI2cBlock {
                addr: 0x68,
                cmd: 0xED,
                len: 2,
            },
            rw(0x3F, 0x01),
            rw(0x06, 0x01),
        ];
        for op in others {
            assert!(!allowed_still(0x68, &[op]));
        }
        let two = [rw(0x2E, 0x00), rw(0x22, 0x1C)];
        assert!(!allowed_still(0x68, &two), "two without the pause between them");
    }

    /// A card of the map `which` whose chip answers as an RTX 50's, and was static when
    /// opened.
    fn any_card(which: Map) -> (MockBus, CardLight) {
        let card = SUPPORTED.iter().find(|c| map(c) == Some(which)).unwrap();
        let mock = MockBus::new("port");
        let regs = Registers::default();
        regs.set(0xEC, &RTX_50);
        regs.set(0x22, &[0x13]);
        regs.set(0x38, &[0x02]);
        mock.attach(0x68, regs);
        // A chip at 0x38 too, which would answer.
        mock.attach(0x38, Registers::default());
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x68, 0x38]).unwrap();
        let dev = open(&bus, card, "k", "port").unwrap();
        (mock, dev)
    }

    const MAPS: [Map; 3] = [Map::First, Map::Rtx40, Map::Rtx50];

    /// Nothing goes to MSI's second chip at 0x38 (item 84), not even on a bus that would
    /// take it: a card of any map is opened, started, lit, woken and stopped at 0x68.
    #[test]
    fn nothing_goes_to_the_second_chip() {
        assert!(SUPPORTED.iter().all(|c| c.address == 0x68));
        for m in MAPS {
            let (mock, mut dev) = any_card(m);
            dev.start().unwrap();
            for c in [RED, Rgb::BLACK, BLUE] {
                dev.write_frame(&[c]).unwrap();
            }
            dev.forget_shown();
            dev.write_frame(&[RED]).unwrap();
            dev.stop().unwrap();
            let log = mock.log();
            assert!(log.iter().any(|op| op.is_write()), "{m:?}");
            assert!(log.iter().all(|op| op.addr() == 0x68), "{m:?}");
        }
    }

    /// While MSI's Mystic Light runs (item 92), a card of any map gets nothing, not even
    /// its earlier lighting at the stop.
    #[test]
    fn nothing_goes_out_while_mystic_light_runs() {
        for m in MAPS {
            let (mock, mut dev) = any_card(m);
            dev.start().unwrap();
            dev.write_frame(&[RED]).unwrap();
            mock.take_log();
            dev.running = Box::new(|| vec!["LEDKeeper2.exe".to_string()]);
            dev.looked = None;
            let Err(DeviceError::Io(why)) = dev.write_frame(&[BLUE]) else {
                panic!("{m:?}: sent");
            };
            assert!(why.contains("MSI Mystic Light"), "{why}");
            dev.stop().unwrap();
            assert!(dev.start().is_err());
            assert_eq!(mock.take_log(), [], "{m:?}");
        }
    }

    /// The rows of a card table of the description: the GPU's ids, the card's subsystem
    /// id and its name there. Each is MSI's, at 0x68.
    fn table(page: &str, heading: &str) -> Vec<(u16, u16, u16, String)> {
        let part = page.split(heading).nth(1).unwrap();
        let rows = part.lines().skip_while(|l| !l.starts_with('|'));
        let ids = |cell: &str| {
            let (vendor, device) = cell.trim_matches('`').split_once(':').unwrap();
            let hex = |id| u16::from_str_radix(id, 16).unwrap();
            (hex(vendor), hex(device))
        };
        // The heading and the line under it first.
        let rows = rows.take_while(|l| l.starts_with('|')).skip(2);
        rows.map(|row| {
            let cells: Vec<&str> = row.split('|').map(str::trim).collect();
            let ((vendor, device), (maker, subsystem)) = (ids(cells[3]), ids(cells[4]));
            assert_eq!((cells[1], maker, cells[5]), ("MSI", MSI, "0x68"), "{row}");
            (vendor, device, subsystem, cells[2].to_string())
        })
        .collect()
    }

    /// Each row is one of the description's tables (section 2), but for OpenRGB's one
    /// more, and gets that table's map: the first, or the second on an RTX 40 or 50. A
    /// card of no table has none.
    #[test]
    fn every_card_has_the_map_of_its_table() {
        let page = include_str!("testdata/msi-gpu-cards.md");
        let first = table(page, "\n#### M1: MSI, first register map");
        let second = table(page, "\n#### M2: MSI, second register map");
        assert_eq!((first.len(), second.len()), (83, 48));
        let openrgbs = (NVIDIA, 0x2805, 0x5170, "RTX 4060 Ti 16GB".to_string());
        let mut rows: Vec<_> = first.iter().map(|row| (row, Map::First)).collect();
        for row in &second {
            let name = &row.3;
            let rtx_50 = name.starts_with("RTX 50");
            assert!(rtx_50 || name.starts_with("RTX 40"), "{name}");
            rows.push((row, if rtx_50 { Map::Rtx50 } else { Map::Rtx40 }));
        }
        rows.push((&openrgbs, Map::Rtx40));
        assert_eq!(rows.len(), SUPPORTED.len());
        for ((vendor, device, subsystem, name), wanted) in rows {
            let ids = PciIds {
                vendor: *vendor,
                device: *device,
                subsystem_vendor: MSI,
                subsystem_device: *subsystem,
            };
            let mut found = SUPPORTED.iter().filter(|c| c.is(&ids));
            let c = found.next().unwrap_or_else(|| panic!("{name}"));
            assert!(found.next().is_none(), "{name} twice");
            let maker = if *vendor == AMD { "Radeon" } else { "GeForce" };
            assert_eq!(c.name, format!("MSI {maker} {name}"));
            assert_eq!(map(c), Some(wanted), "{name}");
            assert_eq!(c.address, 0x68);
        }
        // A GPU of no table, NVIDIA's or AMD's, under MSI's ids.
        for vendor in [NVIDIA, AMD] {
            let other = Card {
                vendor,
                device: 0x1C03,
                ..SUPPORTED[0]
            };
            assert_eq!(map(&other), None);
        }
    }

    /// A card of no known map isn't opened and gets nothing, not even a read: say a later
    /// row of another register map.
    #[test]
    fn a_card_of_no_known_map_is_left_alone() {
        static GEFORCE: Card = card(0x1C03, 0x0001, "A GeForce of no known map");
        static RADEON: Card = radeon(0x7550, 0x0001, "A Radeon of no known map");
        for other in [&GEFORCE, &RADEON] {
            let mock = MockBus::new("port");
            mock.attach(0x68, Registers::default());
            let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x68]).unwrap();
            let why = open(&bus, other, "k", "port").err().unwrap();
            assert!(why.ends_with("left alone"), "{why}");
            assert_eq!(mock.log(), [], "{why}");
        }
    }

    fn play(kind: OwnKind, colours: &[Rgb], change: fn(&mut OwnPlay)) -> Vec<Op> {
        let mut play = OwnPlay {
            id: own(kind, 0).id,
            colours: colours.to_vec(),
            round: if kind == OwnKind::Cycle { 10.0 } else { 4.0 },
            reverse: false,
            brightness: 1.0,
        };
        change(&mut play);
        let (mock, dev) = rig(&RTX_50);
        let mut dev = dev.unwrap();
        dev.start().unwrap();
        dev.write_frame(&[RED]).unwrap();
        mock.take_log();
        dev.play_own(&play).unwrap();
        mock.take_log()
    }

    /// OpenRGB's sequences (item 56): `2E: 00` and `22: 1C` first, the wave's after `46`,
    /// the hue cycle's before it; the meteor's colour in 0x30 to 0x32. Golden packets 59
    /// and 60, MSI's program's, no longer go out: they began with `06: 01`.
    #[test]
    fn golden_packets_of_its_own_effects() {
        let red = [0x00, 0x00, 0xFF];
        assert_eq!(
            play(OwnKind::Breathing, &[RED], |_| {}),
            [
                rw(0x2E, 0x00),
                rw(0x22, 0x1C),
                bw(0x27, &red),
                bw(0x28, &red),
                rw(0x36, 0x64),
                rw(0x38, 0x02),
                rw(0x22, 0x04)
            ]
        );
        assert_eq!(
            play(OwnKind::Cycle, &[], |_| {}),
            [
                rw(0x2E, 0x00),
                rw(0x22, 0x1C),
                rw(0x46, 0x00),
                rw(0x36, 0x64),
                rw(0x38, 0x02),
                rw(0x22, 0x07)
            ]
        );
        assert_eq!(
            play(OwnKind::RainbowWave, &[], |_| {}),
            [
                rw(0x46, 0x00),
                rw(0x2E, 0x00),
                rw(0x22, 0x1C),
                rw(0x36, 0x64),
                rw(0x38, 0x02),
                rw(0x22, 0x08)
            ]
        );
        // Three colours, the other way round, slower and darker.
        let colours = [RED, Rgb::new(1, 2, 3)];
        assert_eq!(
            play(OwnKind::Wave, &colours, |play| {
                play.reverse = true;
                play.round = 7.0;
                play.brightness = 0.5;
            }),
            [
                rw(0x46, 0x03),
                rw(0x2E, 0x00),
                rw(0x22, 0x1C),
                bw(0x27, &red),
                bw(0x28, &[3, 2, 1]),
                bw(0x29, &red),
                rw(0x36, 0x3C),
                rw(0x38, 0x04),
                rw(0x22, 0x08)
            ]
        );
        assert_eq!(
            play(OwnKind::Chase, &[RED], |play| play.round = 2.0),
            [
                rw(0x2E, 0x00),
                rw(0x22, 0x1C),
                rw(0x30, 0xFF),
                rw(0x31, 0x00),
                rw(0x32, 0x00),
                rw(0x36, 0x64),
                rw(0x38, 0x01),
                rw(0x22, 0x16)
            ]
        );
        // And back to a still colour: its whole sequence.
        let (mock, dev) = rig(&RTX_50);
        let mut dev = dev.unwrap();
        dev.start().unwrap();
        dev.play_own(&usual(&own(OwnKind::Cycle, 0))).unwrap();
        mock.take_log();
        dev.write_frame(&[RED]).unwrap();
        assert_eq!(mock.take_log(), still(RED));
    }

    /// Lighting types C1 and D1 take the two directions the other way round.
    #[test]
    fn two_lighting_types_have_the_directions_swapped() {
        for (kind, way) in [(0x81, 0x00), (0xC1, 0x02), (0xD1, 0x02)] {
            let (mock, dev) = rig(&[kind, 0x50, 0x00, 1]);
            let mut dev = dev.unwrap();
            dev.start().unwrap();
            let id = own(OwnKind::RainbowWave, 0).id;
            for (reverse, way) in [(false, way), (true, 0x02 - way)] {
                mock.take_log();
                dev.play_own(&OwnPlay {
                    id: id.clone(),
                    colours: Vec::new(),
                    round: 4.0,
                    reverse,
                    brightness: 1.0,
                })
                .unwrap();
                assert!(mock.log().contains(&rw(0x46, way)), "{kind:02X}");
            }
        }
    }

    /// 20 ms after each write, as from OpenRGB (item 56). Until the third check 10 ms,
    /// MSI's program's, and the still colour was four writes.
    #[test]
    fn the_controller_gets_its_pauses() {
        let mock = MockBus::new("card");
        let times: Arc<Mutex<Vec<Instant>>> = Arc::default();
        let log = Arc::clone(&times);
        mock.attach(0x68, move |op: &Op| {
            log.lock().unwrap().push(Instant::now());
            Ok(match op {
                Op::ReadI2cBlock { .. } => Reply::Block(RTX_50.to_vec()),
                _ => Reply::Done,
            })
        });
        let bus = SharedBus::spawn(Box::new(mock), &[0x68]).unwrap();
        let mut dev = open(&bus, &SUPPORTED[0], "k", "port").unwrap();
        dev.start().unwrap();
        dev.write_frame(&[RED]).unwrap();
        dev.write_frame(&[Rgb::BLACK]).unwrap();
        let times = times.lock().unwrap();
        assert_eq!(times.len(), 1 + 7 + 7);
        for pair in times.windows(2) {
            assert!(pair[1] - pair[0] >= Duration::from_millis(20));
        }
    }

    #[test]
    fn a_failed_write_is_followed_by_the_whole_state() {
        let (mock, dev) = rig(&RTX_50);
        let mut dev = dev.unwrap();
        dev.start().unwrap();
        mock.take_log();
        dev.write_frame(&[RED]).unwrap();
        let whole = mock.take_log();
        mock.set_hook(|op| {
            (*op == rw(0x36, 0x64)).then(|| Err(DeviceError::Io("no acknowledge".into())))
        });
        assert!(dev.write_frame(&[Rgb::BLACK]).is_err());
        mock.clear_hook();
        mock.take_log();
        dev.write_frame(&[RED]).unwrap();
        assert_eq!(mock.take_log(), whole);
    }

    /// The save and the two registers of the firmware's update, written alone or as
    /// part of a longer write that starts before them.
    #[test]
    fn the_save_and_update_registers_cannot_be_written() {
        for forbidden in [0x3F, 0x5B, 0xEF] {
            for start in 0..=forbidden {
                let reach = usize::from(forbidden - start) + 1;
                for len in reach..=reach.max(121) {
                    let bytes = vec![0x01; len];
                    assert!(!allowed(0x68, &[bw(start, &bytes)]), "{start:02X} + {len}");
                    let block = Op::WriteBlockData {
                        addr: 0x68,
                        cmd: start,
                        data: bytes,
                    };
                    assert!(!allowed(0x68, &[block]));
                }
            }
            for value in 0..=0xFF {
                assert!(!allowed(0x68, &[rw(forbidden, value)]));
                for cmd in [forbidden - 1, forbidden] {
                    let value = u16::from_le_bytes([value, 0]);
                    let word = Op::WriteWordData {
                        addr: 0x68,
                        cmd,
                        value,
                    };
                    assert!(!allowed(0x68, &[word]));
                }
            }
        }
    }

    /// `06: 01`, MSI's program's, is refused since the third check (item 56); `2E: 00`,
    /// `22: 1C` and the colour in 0x30 to 0x32, OpenRGB's, go out instead.
    #[test]
    fn nothing_outside_the_allow_list_goes_out() {
        for cmd in 0..=0xFF {
            for value in 0..=0xFF {
                let known = match cmd {
                    0x2E => value == 0x00,
                    // The card's own show, still, breathing, hue cycle, wave and meteor:
                    // no "off".
                    0x22 => [0x1C, 0x13, 0x04, 0x07, 0x08, 0x16].contains(&value),
                    0x30..=0x32 => true,
                    0x36 => [0x14, 0x28, 0x3C, 0x50, 0x64].contains(&value),
                    0x38 => [0x01, 0x02, 0x04].contains(&value),
                    0x46 => value <= 0x03,
                    _ => false,
                };
                assert_eq!(
                    allowed(0x68, &[rw(cmd, value)]),
                    known,
                    "{cmd:02X} = {value:02X}"
                );
            }
            // Only the colours' own blocks, only whole.
            for len in 0..=32 {
                let known = (0x27..=0x29).contains(&cmd) && len == 3;
                assert_eq!(allowed(0x68, &[bw(cmd, &vec![1; len])]), known);
            }
        }
        for op in [
            Op::I2cWrite {
                addr: 0x69,
                data: vec![0x27, 1, 2, 3],
            },
            Op::ReadI2cBlock {
                addr: 0x68,
                cmd: 0xED,
                len: 2,
            },
            Op::ReadI2cBlock {
                addr: 0x68,
                cmd: 0xEC,
                len: 5,
            },
            Op::ReadByteData {
                addr: 0x68,
                cmd: 0xEC,
            },
            rw(0x06, 0x01),
            rw(0x06, 0x00),
        ] {
            assert!(!allowed(0x68, &[op]));
        }
        assert!(
            !allowed(0x68, &[rw(0x36, 0x64), rw(0x22, 0x13)]),
            "two without the pause between them"
        );
    }

    #[test]
    fn the_list_is_the_descriptions() {
        // The RTX 50 rows; since wave 2 the 33 RTX 40 rows of the second map's table and
        // OpenRGB's one more (item 83), and the first map's 83, 15 of them AMD's (item 82).
        let count = |of: Map| SUPPORTED.iter().filter(|c| map(c) == Some(of)).count();
        assert_eq!([Map::Rtx50, Map::Rtx40, Map::First].map(count), [15, 34, 83]);
        assert_eq!(SUPPORTED.iter().filter(|c| c.vendor == AMD).count(), 15);
        assert_eq!(SUPPORTED.len(), 132);
        let find = |vendor, device, subsystem_device| {
            let ids = PciIds {
                vendor,
                device,
                subsystem_vendor: 0x1462,
                subsystem_device,
            };
            assert!(is_msi_card(&ids));
            SUPPORTED.iter().find(|c| c.is(&ids)).map(|c| c.name)
        };
        let geforce = |device, subsystem_device| find(0x10DE, device, subsystem_device);
        assert_eq!(
            geforce(0x2C02, 0x5315),
            Some("MSI GeForce RTX 5080")
        );
        // The same subsystem id on another GPU is another card.
        assert_eq!(
            geforce(0x2C05, 0x5315),
            Some("MSI GeForce RTX 5070 Ti")
        );
        assert_eq!(geforce(0x2B85, 0x5315), None);
        // An RTX 4090 Suprim X, since wave 2, and the card of OpenRGB's list.
        assert_eq!(geforce(0x2684, 0x5102), Some("MSI GeForce RTX 4090"));
        assert_eq!(
            geforce(0x2805, 0x5170),
            Some("MSI GeForce RTX 4060 Ti 16GB")
        );
        // The first map, and its GPU ids under the other GPU maker's id.
        assert_eq!(
            geforce(0x2204, 0x3884),
            Some("MSI GeForce RTX 3090")
        );
        assert_eq!(
            find(0x1002, 0x73BF, 0x3951),
            Some("MSI Radeon RX 6800 XT")
        );
        assert_eq!(geforce(0x73BF, 0x3951), None);
        assert_eq!(find(0x1002, 0x2204, 0x3884), None);
        // Another maker's card, and an MSI card with another GPU maker's.
        for (vendor, subsystem_vendor) in [(0x10DE, 0x1043), (0x1002, 0x1043), (0x8086, 0x1462)] {
            let ids = PciIds {
                vendor,
                device: 0x2204,
                subsystem_vendor,
                subsystem_device: 0x3884,
            };
            assert!(!is_msi_card(&ids));
        }
    }
}
