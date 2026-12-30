//! The bytes: registers, addresses and request shapes of the memory sticks'
//! lighting chips, from docs/protocols/dram-lighting.md (sections 2, 4, 6 and 9),
//! as [`Op`]s. Nothing here sends anything: [`super::gate`] decides what may go
//! out, and [`super::gate::Port::send`] is the only place anything does.

use crate::bus::Op;
use crate::corsair_dram;
use crate::ene::{self, CMD_POINTER, CMD_READ, CMD_WRITE, CMD_WRITE_BLOCK, MAX_BLOCK};
use candela_core::Rgb;
use std::ops::RangeInclusive;

// ENE registers (2.3.2), reached through the chip's pointer (4.1).
/// Chip version string, 16 bytes.
pub(crate) const VERSION: u16 = ene::REG_VERSION;
/// 16 bytes that read "Micron" on Crucial sticks.
pub(crate) const MICRON: u16 = ene::REG_MICRON;
/// Byte 2 of the configuration table (0x1C00): the number of LEDs.
pub(crate) const LED_COUNT: u16 = ene::REG_CONFIG + 0x02;
/// Direct colours of first-generation chips (`DIMM_LED-0102`, `-0103`).
pub(crate) const DIRECT_GEN1: u16 = 0x8000;
/// 1: the chip shows the direct colours; 0: it runs its own effect.
pub(crate) const DIRECT_MODE: u16 = ene::REG_DIRECT;
/// Effect number (2.3.5); 1 is static.
pub(crate) const EFFECT: u16 = 0x8021;
pub(crate) const SPEED: u16 = 0x8022;
pub(crate) const DIRECTION: u16 = 0x8023;
/// Apply. Only [`APPLY`] is ever written; 0xAA would save (section 11).
pub(crate) const APPLY_REG: u16 = ene::REG_APPLY;
pub(crate) const APPLY: u8 = ene::APPLY;
/// What 0xAA at [`APPLY_REG`] does: save to the chip. Never sent; named for tests.
pub(crate) const SAVE: u8 = 0xAA;
/// The address move (2.3.3): slot index, then the new address shifted left.
pub(crate) const MOVE_SLOT: u16 = 0x80F8;
pub(crate) const MOVE_ADDRESS: u16 = 0x80F9;
/// Direct colours of second-generation chips (`AUDA0-E6K5-0101`).
pub(crate) const DIRECT_GEN2: u16 = ene::REG_COLORS;
/// Effect colours of second-generation chips: where DDR5 sticks take colours (7.2).
pub(crate) const EFFECT_COLORS_GEN2: u16 = ene::REG_EFFECT_COLORS;
/// Effect 1, static (2.3.5).
pub(crate) const STATIC: u8 = 0x01;
/// Bytes per block write (4.1).
pub(crate) const BLOCK: usize = MAX_BLOCK;

// T-Force Xtreem registers (2.6), through the same pointer.
pub(crate) const XTREEM_DIRECT: u16 = 0xE020;
pub(crate) const XTREEM_APPLY: u16 = 0xE02F;
/// Its address move: not in this version (section 11), named for the tests.
#[cfg(test)]
pub(crate) const XTREEM_MOVE_SLOT: u16 = 0xE0F8;
#[cfg(test)]
pub(crate) const XTREEM_MOVE_ADDRESS: u16 = 0xE0F9;
pub(crate) const XTREEM_COLORS: u16 = 0xE100;
pub(crate) const XTREEM_LEDS: usize = 15;

/// ENE identity (6.3 step 2): these byte-data commands answer 0x00 to 0x0F.
pub(crate) const ENE_SIGNATURE: RangeInclusive<u8> = 0xA0..=0xAF;
/// Xtreem identity (2.6): these answer 0x10 to 0x20.
pub(crate) const XTREEM_SIGNATURE: RangeInclusive<u8> = 0x90..=0xA0;

/// What an ENE signature command answers.
pub(crate) fn ene_answer(cmd: u8) -> u8 {
    cmd - 0xA0
}

/// What an Xtreem signature command answers.
pub(crate) fn xtreem_answer(cmd: u8) -> u8 {
    cmd - 0x80
}

// Addresses (2.1).
/// Where ENE DDR4 sticks (and Xtreem and Patriot sticks) wake up.
pub(crate) const POWER_ON: u8 = 0x77;
/// SPD EEPROMs (DDR4) and DDR5 hubs: 0x50 plus the slot or HID.
pub(crate) const SPD: RangeInclusive<u8> = 0x50..=0x57;
/// ENE DDR5 sticks: 0x70 plus the HID (2.2).
pub(crate) const ENE_DDR5_BASE: u8 = 0x70;
/// Kingston FURY: 0x58 plus the slot (DDR4), 0x60 plus the HID (DDR5).
pub(crate) const KINGSTON_DDR4_BASE: u8 = 0x58;
pub(crate) const KINGSTON_DDR5_BASE: u8 = 0x60;
/// The one HyperX chip for all sticks (2.5).
pub(crate) const HYPERX: u8 = 0x27;
/// Crucial's sticks before or after their move, and a board device at 0x20 on
/// some ASUS boards (2.10): never touched.
pub(crate) const CRUCIAL_MOVED: RangeInclusive<u8> = 0x20..=0x23;
/// Where other programs move Crucial's sticks too, as they move ENE sticks there
/// (2.10, section 11): on a board that names Crucial, Micron or Patriot or leaves
/// a slot's maker empty, nothing goes there.
pub(crate) const CRUCIAL_AFTER_MOVE: RangeInclusive<u8> = 0x39..=0x3C;
/// OpenRGB's ENE address list (2.3.3), in order.
pub(crate) const ENE_LIST: [u8; 16] = [
    0x70, 0x71, 0x72, 0x73, 0x74, 0x75, 0x76, 0x77, 0x4F, 0x66, 0x67, 0x39, 0x3A, 0x3B, 0x3C, 0x3D,
];
/// Never used from [`ENE_LIST`] (7.1.4, section 14 question 3).
pub(crate) const ENE_SKIPPED: [u8; 3] = [0x4F, 0x66, 0x67];
/// The Xtreem's move list (2.6) without 0x78, which Candela never touches.
pub(crate) const XTREEM_LIST: [u8; 12] = [
    0x70, 0x71, 0x72, 0x73, 0x74, 0x75, 0x76, 0x39, 0x3A, 0x3B, 0x3C, 0x3D,
];
/// Nothing at or above this address is ever touched (section 11).
pub(crate) const FIRST_FORBIDDEN: u8 = 0x78;

/// [`ENE_LIST`] without [`ENE_SKIPPED`]: where ENE DDR4 sticks are looked for, and
/// the move's list (7.1.4 steps 1 and 3).
pub(crate) fn ene_ddr4_list() -> impl Iterator<Item = u8> {
    ENE_LIST.into_iter().filter(|a| !ENE_SKIPPED.contains(a))
}

/// Where the move may put a stick: the DDR4 list without 0x77 itself.
pub(crate) fn move_targets() -> impl Iterator<Item = u8> {
    ene_ddr4_list().filter(|&a| a != POWER_ON)
}

/// The chip versions that are memory (2.3.1), with the generation they belong to.
/// Any other version is left alone.
pub(crate) const MEMORY_VERSIONS: [(&str, Generation); 3] = [
    ("DIMM_LED-0102", Generation::First),
    ("DIMM_LED-0103", Generation::First),
    ("AUDA0-E6K5-0101", Generation::Second),
];
/// The one version accepted on DDR5 boards (7.1.4).
pub(crate) const DDR5_VERSION: &str = "AUDA0-E6K5-0101";

/// The layout of an ENE memory chip's colour registers (2.3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Generation {
    /// Direct colours at 0x8000, room for 5 LEDs.
    First,
    /// Direct colours at 0x8100, effect colours at 0x8160, room for 10 LEDs.
    Second,
}

impl Generation {
    pub(crate) fn of(version: &str) -> Option<Self> {
        MEMORY_VERSIONS
            .iter()
            .find(|(v, _)| *v == version)
            .map(|(_, g)| *g)
    }

    /// Most LEDs the colour block holds (6.3 step 5).
    pub(crate) fn max_leds(self) -> usize {
        match self {
            Generation::First => 5,
            Generation::Second => 10,
        }
    }

    pub(crate) fn direct_colors(self) -> u16 {
        match self {
            Generation::First => DIRECT_GEN1,
            Generation::Second => DIRECT_GEN2,
        }
    }
}

/// The version string as the chip gives it: 16 bytes, the last forced to zero
/// (6.3 step 4), up to the first zero.
pub(crate) fn version_text(raw: &[u8]) -> String {
    let mut bytes = raw.to_vec();
    if let Some(last) = bytes.last_mut() {
        *last = 0;
    }
    ene::c_string(&bytes)
}

/// Whether 16 bytes read at [`MICRON`] say "Micron" (a Crucial stick).
pub(crate) fn says_micron(raw: &[u8]) -> bool {
    ene::c_string(raw) == "Micron"
}

// Corsair DDR4 sticks (2.9): the protocol of Corsair's DDR5 sticks
// ([`corsair_dram`]) at other addresses, with other products.

/// 0x58 plus the stick's slot.
pub(crate) const CORSAIR_DDR4_BASE: u8 = 0x58;
/// Corsair's vendor id in the information block.
pub(crate) const CORSAIR_VENDOR: u16 = 0x1B1C;
/// How often the information block is read when its CRC doesn't fit.
pub(crate) const CORSAIR_INFO_TRIES: usize = 4;

/// A Corsair DDR4 product line (2.9.1), known by the product ids in the
/// information block. Its LED count is what every frame carries.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct CorsairLine {
    pub name: &'static str,
    pub ids: [u16; 2],
    pub leds: usize,
    /// Register LED 0 is at the far end compared with the other lines.
    pub reversed: bool,
}

pub(crate) const CORSAIR_LINES: &[CorsairLine] = &[
    CorsairLine {
        name: "Corsair Vengeance RGB PRO",
        ids: [0x0100, 0x0101],
        leds: 10,
        reversed: false,
    },
    CorsairLine {
        name: "Corsair Dominator Platinum RGB DDR4",
        ids: [0x0200, 0x0201],
        leds: 12,
        reversed: true,
    },
    CorsairLine {
        name: "Corsair Vengeance RGB PRO SL",
        ids: [0x0300, 0x0301],
        leds: 10,
        reversed: false,
    },
    CorsairLine {
        name: "Corsair Vengeance RGB RS",
        ids: [0x0400, 0x0401],
        leds: 6,
        reversed: false,
    },
];

/// The line with product id `id`; an unknown one isn't driven.
pub(crate) fn corsair_line(id: u16) -> Option<&'static CorsairLine> {
    CORSAIR_LINES.iter().find(|l| l.ids.contains(&id))
}

/// The lit product a DDR4 part number names, with its LED count (2.9.1); `None`
/// for Corsair's unlit sticks (CMK, CMD, CMU, CMP) and the first, single-colour
/// Vengeance RGB (CMR), which is another chip (2.9.6).
pub(crate) fn corsair_part(part: &str) -> Option<(&'static str, usize)> {
    let start = part.trim().get(..3)?.to_ascii_uppercase();
    Some(match start.as_str() {
        "CMW" => (CORSAIR_LINES[0].name, 10),
        "CMT" => (CORSAIR_LINES[1].name, 12),
        "CMH" => (CORSAIR_LINES[2].name, 10),
        "CMG" => (CORSAIR_LINES[3].name, 6),
        "CMN" => ("Corsair Vengeance RGB RT", 10),
        _ => return None,
    })
}

/// A frame (2.9.4): `colors` along the stick, one per LED.
pub(crate) fn corsair_frame(addr: u8, colors: &[Rgb], reversed: bool) -> Vec<Op> {
    corsair_dram::frame_ops(addr, &corsair_dram::frame_packet(colors, reversed))
}

/// How many of the requests at the start of `ops` are one whole frame for `leds`
/// LEDs at `addr`; `None` when they are anything else.
pub(crate) fn corsair_frame_len(addr: u8, leds: usize, ops: &[Op]) -> Option<usize> {
    let len = 3 * leds + 2;
    let mut packet: Vec<u8> = Vec::new();
    for op in ops {
        if packet.len() >= len {
            break;
        }
        let Op::WriteBlockData { data, .. } = op else {
            return None;
        };
        packet.extend(data);
    }
    let (&crc, body) = packet.split_last()?;
    if packet.len() != len || usize::from(packet[0]) != leds || corsair_dram::crc8(body) != crc {
        return None;
    }
    let want = corsair_dram::frame_ops(addr, &packet);
    ops.starts_with(&want).then_some(want.len())
}

// Requests (4.1, 6.1).

/// ENE pointer write: the register's high byte goes on the wire first, so the
/// SMBus word (low byte first) carries it swapped.
pub(crate) fn pointer(addr: u8, reg: u16) -> Op {
    Op::WriteWordData {
        addr,
        cmd: CMD_POINTER,
        value: reg.swap_bytes(),
    }
}

/// The register a pointer write points at, if `op` is one.
pub(crate) fn pointed(op: &Op) -> Option<u16> {
    match op {
        Op::WriteWordData {
            cmd: CMD_POINTER,
            value,
            ..
        } => Some(value.swap_bytes()),
        _ => None,
    }
}

/// Reads the byte at the pointer.
pub(crate) fn read_here(addr: u8) -> Op {
    Op::ReadByteData {
        addr,
        cmd: CMD_READ,
    }
}

/// Writes one byte at the pointer.
pub(crate) fn write_here(addr: u8, value: u8) -> Op {
    Op::WriteByteData {
        addr,
        cmd: CMD_WRITE,
        value,
    }
}

/// Writes up to three bytes from the pointer on.
pub(crate) fn block_here(addr: u8, data: &[u8]) -> Op {
    Op::WriteBlockData {
        addr,
        cmd: CMD_WRITE_BLOCK,
        data: data.to_vec(),
    }
}

/// One register read: the pointer write and the read, one hold of the bus.
pub(crate) fn read_register(addr: u8, reg: u16) -> Vec<Op> {
    vec![pointer(addr, reg), read_here(addr)]
}

/// One register write: the pointer write and the byte, one hold of the bus.
pub(crate) fn write_register(addr: u8, reg: u16, value: u8) -> Vec<Op> {
    vec![pointer(addr, reg), write_here(addr, value)]
}

/// SMBus receive byte: is something there?
pub(crate) fn presence(addr: u8) -> Op {
    Op::ReadByte { addr }
}

pub(crate) fn read_command(addr: u8, cmd: u8) -> Op {
    Op::ReadByteData { addr, cmd }
}

/// Kingston's registers are read as words; the value is the high byte (4.2).
pub(crate) fn read_word(addr: u8, cmd: u8) -> Op {
    Op::ReadWordData { addr, cmd }
}

/// The three colour bytes of an LED in the chips' order: red, blue, green.
pub(crate) fn rbg(c: Rgb) -> [u8; 3] {
    [c.r, c.b, c.g]
}

/// The colour slot of the Xtreem's logical LED `k` (the strip is folded, 2.6).
pub(crate) fn xtreem_slot(k: usize) -> usize {
    if k.is_multiple_of(2) {
        k / 2
    } else {
        XTREEM_LEDS - 1 - (k - 1) / 2
    }
}

/// An ENE DDR4 (or Xtreem) frame: per LED, the pointer write and a 3-byte block
/// write, `colors` already in the chip's slot order (6.4).
pub(crate) fn block_frame(addr: u8, base: u16, colors: &[[u8; 3]]) -> Vec<Vec<Op>> {
    colors
        .iter()
        .enumerate()
        .map(|(k, c)| vec![pointer(addr, base + 3 * k as u16), block_here(addr, c)])
        .collect()
}

/// The same LED as one byte per pointer write, for adapters without block writes
/// (4.1). One hold per byte.
pub(crate) fn byte_frame(addr: u8, reg: u16, color: [u8; 3]) -> Vec<Vec<Op>> {
    color
        .iter()
        .enumerate()
        .map(|(j, &b)| write_register(addr, reg + j as u16, b))
        .collect()
}

/// Kingston FURY's identity (4.2): registers 0x01 to 0x04 spell "FURY".
pub(crate) const KINGSTON_IDENTITY: [(u8, u8); 4] =
    [(0x01, b'F'), (0x02, b'U'), (0x03, b'R'), (0x04, b'Y')];
/// Its model byte (2.4).
pub(crate) const KINGSTON_MODEL: u8 = 0x06;

/// The value of a Kingston word read: the high byte; 0xFFFF is a failed read.
pub(crate) fn kingston_value(word: u16) -> Option<u8> {
    (word != 0xFFFF).then_some((word >> 8) as u8)
}

/// What Kingston's model byte says (2.4): the product, or why it isn't supported.
pub(crate) fn kingston_model(ddr5: bool, model: u8) -> Result<&'static str, String> {
    match (ddr5, model) {
        (false, 0x23) => Ok("Kingston FURY Beast RGB DDR4"),
        (false, 0x21) => Ok("Kingston FURY Beast RGB White DDR4"),
        (true, 0x10) => Ok("Kingston FURY Beast RGB DDR5"),
        (true, 0x11) => Ok("Kingston FURY Renegade RGB DDR5"),
        (true, 0x12) => Ok("Kingston FURY Beast RGB White DDR5"),
        (true, 0x15) => Ok("Kingston FURY Beast or Renegade RGB DDR5 (later revision)"),
        (true, 0x14) => Err(
            "Kingston FURY Renegade RGB Limited Edition (another effect interface, not supported)"
                .into(),
        ),
        (true, 0x20) => Err(
            "a Kingston FURY stick with the second version of its interface (not supported)".into(),
        ),
        (_, m) => Err(format!(
            "a Kingston FURY stick with the unknown model byte 0x{m:02X}"
        )),
    }
}

/// Kingston's DDR5 shortcut (2.4): the product line the SPD's variant and model
/// bytes name, when they are a known pair. (Model 0x13 is only known from here.)
pub(crate) fn kingston_spd_pair(variant: u8, model: u8) -> Option<&'static str> {
    let (line, allowed): (&str, &[u8]) = match variant {
        0 => ("Kingston FURY Renegade RGB DDR5", &[0x11, 0x13, 0x15]),
        1 => ("Kingston FURY Beast RGB DDR5", &[0x10, 0x13, 0x15]),
        2 => ("Kingston FURY Renegade RGB White DDR5", &[0x12, 0x13, 0x15]),
        3 => ("Kingston FURY Beast RGB White DDR5", &[0x12, 0x13, 0x15]),
        _ => return None,
    };
    allowed.contains(&model).then_some(line)
}

/// The HyperX chip's register blocks, by the SPD slot of their stick (2.5).
pub(crate) const HYPERX_BLOCKS: [u8; 4] = [0x11, 0x41, 0x71, 0xA1];
/// LEDs per HyperX stick.
pub(crate) const HYPERX_LEDS: usize = 5;

/// What the register `offset` past a HyperX block's base is (2.5): a colour byte
/// of one of its LEDs (`Some(false)`: red, green and blue at 3i, 3i + 1, 3i + 2),
/// an LED's brightness (`Some(true)`: 0x10 + 3i), or neither.
pub(crate) fn hyperx_block_register(offset: u8) -> Option<bool> {
    let colors = 3 * HYPERX_LEDS as u8;
    if offset < colors {
        Some(false)
    } else if (0x10..0x10 + colors).contains(&offset) && (offset - 0x10).is_multiple_of(3) {
        Some(true)
    } else {
        None
    }
}

/// A plain register write, as Kingston's and HyperX's chips take them (4.2, 4.3).
pub(crate) fn write_plain(addr: u8, reg: u8, value: u8) -> Op {
    Op::WriteByteData { addr, cmd: reg, value }
}

/// The HyperX chip's control registers and the values the gate lets through (7.4,
/// G18).
pub(crate) const HYPERX_TRANSACTION: u8 = 0xE1;
pub(crate) const HYPERX_PER_LED: (u8, u8) = (0xE5, 0x21);
pub(crate) const HYPERX_RAINBOW: [(u8, u8); 3] = [(0xE3, 0x05), (0xD1, 0x07), (0xD2, 0xD0)];

/// Kingston's registers this driver writes or reads after the identity (4.2, 7.3).
pub(crate) const KINGSTON_BRACKET: u8 = 0x08;
pub(crate) const KINGSTON_BEGIN: u8 = 0x53;
pub(crate) const KINGSTON_END: u8 = 0x44;
pub(crate) const KINGSTON_EFFECT: u8 = 0x09;
pub(crate) const KINGSTON_LIVE: u8 = 0x10;
pub(crate) const KINGSTON_BRIGHTNESS: u8 = 0x20;
pub(crate) const KINGSTON_COLORS: u8 = 0x50;
/// Brightness goes from 0 to 100 (2.4.5); HyperX's too (2.5).
pub(crate) const MAX_BRIGHTNESS: u8 = 100;

/// The Kingston effects (4.2.1) the hand-back may write back: every one but the
/// three that can leave the stick refusing other modes until power-off (0x03,
/// 0x04, 0x13; 2.4.5) and numbers 4.2.1 doesn't name.
pub(crate) fn kingston_returnable(effect: u8) -> bool {
    matches!(effect, 0x00..=0x02 | 0x05..=0x0B | 0x10 | 0x11)
}

/// The LEDs of a Kingston stick (2.4).
pub(crate) fn kingston_leds(ddr5: bool) -> usize {
    if ddr5 { 12 } else { 10 }
}
