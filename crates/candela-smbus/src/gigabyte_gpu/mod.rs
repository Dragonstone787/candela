//! Gigabyte and AORUS graphics cards, by the three protocols of their lighting
//! controllers ([`cards`]):
//!
//! - one colour for the whole card (G1): GeForce GTX 10 and 16, RTX 20, and some RTX
//!   30 and 40 cards, such as the RTX 3090 Gaming OC. In this file;
//! - five zones of one colour (G2): AORUS RTX 20, most RTX 30 and 40 cards and
//!   Radeon RX 6000 and 7000 ([`five_zones`]); four on one card;
//! - 64-byte packets (G3): RTX 50 and Radeon RX 9000 ([`long_packets`]). A few of
//!   these are listed for G2 too; the controller that identifies itself decides. On
//!   Windows the packets are too long for AMD's driver, so Radeon cards there are
//!   only asked for G2.
//!
//! Fifteen cards are named when found and get nothing at all, not even the identity
//! question ([`cards::LEFT_ALONE`]): one whose chip hangs, and fourteen that the
//! public sources put into two families.
//!
//! **Experimental.** Built in Candela's clean-room process from
//! `docs/protocols/gpu-lighting.md` alone; G2 and G3 have never run on a card.
//!
//! # The one-colour protocol
//!
//! The controller sits on the card's I²C port 1, at the one address (or the two)
//! the card's PCI ids give. A command is four bytes:
//!
//! - `AB 00 00 00` asks who is there. The answer is four bytes: `AB`, the version
//!   (10, 11, 12 or 14), and two that don't matter.
//! - `88 01 00 63` is the static colour at full brightness.
//! - `40 R G B` sets the colour.
//!
//! At 0x62 a command goes out as one write, filled up with zeros to eight bytes,
//! and the identity comes back in one read. At every other address each byte is a
//! transfer of its own, and the whole command is one sequence on the bus.
//!
//! A write of the wrong length can hang a Gigabyte chip (section 11), so each
//! address of a card takes one length only, and every protocol's allow-list refuses
//! any other first ([`one_length`], [`Protocol::write_len`]). No address is asked
//! twice in two lengths.
//!
//! # What Candela sends
//!
//! Finding a card sends the identity question only. Starting sends the static mode
//! once (G1; the others have it in every colour command); after that only colours go
//! out, when they change, at most [`MAX_FPS`] a second: on G1 and G2 the changed
//! ones, on G3 every hardware zone. After a failed write the mode goes out again before the
//! next colour. When Candela stops it sends nothing: the protocol has no way to
//! hand the card back, and what the card showed before can't be read, so it keeps
//! the last colour until it loses power.
//!
//! The controllers have a save command and moving effects. Neither exists here:
//! [`Link::run`], the only way to the bus, lets nothing out but the protocol's
//! identity question and static colours, exactly as written (each protocol's
//! `allowed`).
//!
//! # Other programs
//!
//! Gigabyte's own software and OpenRGB write to the same controller
//! ([`crate::conflicts::gigabyte_gpu_clash`]). While one runs the card isn't opened;
//! when one starts later, Candela sends nothing until it is gone.

pub mod cards;
pub mod five_zones;
pub mod long_packets;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod zone_tests;

use crate::bus::{Op, SharedBus};
use crate::card_light::{
    CardLight, Identified, Lighting, Link, MAX_FPS, too_long_on_windows, unidentified,
};
use crate::conflicts;
use candela_core::{DeviceError, OutputMode, Rgb, ZoneInfo, ZoneLayout};
pub use cards::{GigabyteCard, Protocol, SUPPORTED, find_card, is_gigabyte_card};
use five_zones::FiveZones;
use long_packets::LongPackets;
use std::time::Duration;

/// Driver name, used in device ids and `disabled_drivers`.
pub const DRIVER: &str = "gigabyte_gpu";

/// The address where a command is one 8-byte write instead of single bytes.
pub(crate) const ONE_WRITE: u8 = 0x62;

/// First byte of the identity question, and of the answer.
const IDENTITY: u8 = 0xAB;
const MODE: u8 = 0x88;
const COLOUR: u8 = 0x40;
/// First byte of the command that saves to the card. Never sent; here so that a
/// colour byte with this value can be kept off the bus too ([`Command::bytes`]).
const SAVE: u8 = 0xAA;
/// Versions the identity may give.
const VERSIONS: [u8; 4] = [0x10, 0x11, 0x12, 0x14];

/// Everything this driver can say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Command {
    Identify,
    /// Static, speed 0, full brightness (0x63).
    StaticMode,
    Colour(Rgb),
}

impl Command {
    /// The command's four bytes. Where they go out one by one, a colour byte is
    /// never [`SAVE`] but one step brighter (not visible): should the controller
    /// lose count of a command's bytes, no byte of a colour can start a save.
    fn bytes(self, one_by_one: bool) -> [u8; 4] {
        let c = |v: u8| if one_by_one && v == SAVE { SAVE + 1 } else { v };
        match self {
            Command::Identify => [IDENTITY, 0, 0, 0],
            Command::StaticMode => [MODE, 0x01, 0x00, 0x63],
            Command::Colour(rgb) => [COLOUR, c(rgb.r), c(rgb.g), c(rgb.b)],
        }
    }

    /// The transfers of the command at `addr`, with the identity's answer.
    fn ops(self, addr: u8) -> Vec<Op> {
        let whole = addr == ONE_WRITE;
        let bytes = self.bytes(!whole);
        let mut ops = if whole {
            let mut data = bytes.to_vec();
            data.resize(8, 0);
            vec![Op::I2cWrite { addr, data }]
        } else {
            bytes
                .map(|b| Op::I2cWrite {
                    addr,
                    data: vec![b],
                })
                .to_vec()
        };
        if self == Command::Identify {
            if whole {
                ops.push(Op::I2cRead { addr, len: 4 });
            } else {
                ops.extend((0..4).map(|_| Op::ReadByte { addr }));
            }
        }
        ops
    }
}

/// Whether every write of `ops` is `len` bytes long, and nothing in them is but a
/// plain write or read: a Gigabyte chip takes one length at each address.
fn one_length(ops: &[Op], len: usize) -> bool {
    ops.iter().all(|op| match op {
        Op::I2cWrite { data, .. } => data.len() == len,
        Op::I2cRead { .. } | Op::ReadByte { .. } => true,
        _ => false,
    })
}

/// The allow-list: whether `ops` are, transfer by transfer, one of the three
/// commands at `addr`.
fn allowed(addr: u8, ops: &[Op]) -> bool {
    if !one_length(ops, Protocol::OneColour.write_len(addr)) {
        return false;
    }
    if [Command::Identify, Command::StaticMode]
        .iter()
        .any(|c| ops == c.ops(addr))
    {
        return true;
    }
    let sent: Vec<u8> = ops
        .iter()
        .flat_map(|op| match op {
            Op::I2cWrite { data, .. } => data.as_slice(),
            _ => &[],
        })
        .copied()
        .collect();
    let [COLOUR, r, g, b, ..] = sent[..] else {
        return false;
    };
    ops == Command::Colour(Rgb::new(r, g, b)).ops(addr)
}

/// Whether `answer` is a G1 controller's identity.
fn is_identity(answer: &[u8]) -> bool {
    matches!(answer, [IDENTITY, version, _, _] if VERSIONS.contains(version))
}

/// `five` is how many zones a card has on G2 ([`GigabyteCard::five_zones_lit`]).
impl Protocol {
    fn link(self, bus: &SharedBus, addr: u8, five: usize) -> Link {
        match self {
            Protocol::OneColour => Link::new(bus, addr, allowed, Duration::ZERO),
            Protocol::FiveZones => Link::new(bus, addr, five_zones::gate(five), Duration::ZERO),
            Protocol::LongPackets(layout) => {
                Link::new(bus, addr, long_packets::gate(layout), long_packets::GAP)
            }
        }
    }

    /// The identity question, with its answer.
    fn question(self, addr: u8) -> Vec<Op> {
        match self {
            Protocol::OneColour => Command::Identify.ops(addr),
            Protocol::FiveZones => five_zones::question(addr),
            Protocol::LongPackets(_) => long_packets::question(addr),
        }
    }

    fn is_identity(self, addr: u8, answer: &[u8]) -> bool {
        match self {
            Protocol::OneColour => is_identity(answer),
            Protocol::FiveZones => five_zones::is_identity(addr, answer),
            Protocol::LongPackets(_) => long_packets::is_identity(answer),
        }
    }

    fn zones(self, five: usize) -> Vec<ZoneInfo> {
        match self {
            Protocol::OneColour => vec![ZoneInfo::new("Card", 1, ZoneLayout::Single)],
            Protocol::FiveZones => (1..=five)
                .map(|n| ZoneInfo::new(format!("Zone {n}"), 1, ZoneLayout::Single))
                .collect(),
            Protocol::LongPackets(layout) => long_packets::zones(layout),
        }
    }

    fn max_fps(self) -> f32 {
        match self {
            Protocol::LongPackets(layout) => long_packets::max_fps(layout),
            _ => MAX_FPS,
        }
    }

    fn lighting(self, addr: u8, five: usize) -> Box<dyn Lighting> {
        match self {
            Protocol::OneColour => Box::new(OneColour { addr }),
            Protocol::FiveZones => Box::new(FiveZones { addr, zones: five }),
            Protocol::LongPackets(layout) => Box::new(LongPackets { addr, layout }),
        }
    }
}

/// Asks the controller on `card` who it is and builds the device. `key` is the
/// stable part of the device id (`pci-01:00.0`), `location` where the port is.
/// `Err` is a note for the user; the card then got nothing but the question, and a
/// card that is left alone not even that.
pub(crate) fn open(
    bus: &SharedBus,
    card: &'static GigabyteCard,
    key: &str,
    location: &str,
) -> Result<CardLight, String> {
    open_on(bus, card, key, location, cfg!(windows))
}

fn open_on(
    bus: &SharedBus,
    card: &'static GigabyteCard,
    key: &str,
    location: &str,
    windows: bool,
) -> Result<CardLight, String> {
    if let Some(why) = card.left_alone {
        return Err(left_alone(card.name, why));
    }
    let controllers = card.controllers(windows);
    if controllers.is_empty() {
        return Err(too_long_on_windows(card.name));
    }
    let five = card.five_zones_lit;
    let mut failed = None;
    for (addr, protocol) in controllers {
        let link = protocol.link(bus, addr, five);
        match link.read(protocol.question(addr)) {
            Ok(answer) if protocol.is_identity(addr, &answer) => {
                tracing::info!(
                    "{} ({location}): lighting controller {answer:02X?} at 0x{addr:02X}",
                    card.name
                );
                // The second byte is the version on G1 and G2; on G3 nothing says so.
                let firmware = (!matches!(protocol, Protocol::LongPackets(_)))
                    .then(|| answer.get(1).map(|v| format!("0x{v:02X}")))
                    .flatten();
                let identified = Identified {
                    driver: DRIVER,
                    maker: "Gigabyte",
                    name: card.name,
                    key,
                    location,
                    firmware,
                    zones: protocol.zones(five),
                    output: OutputMode::Live {
                        max_fps: protocol.max_fps(),
                    },
                    clash: conflicts::gigabyte_gpu_clash,
                };
                return Ok(CardLight::new(identified, link, protocol.lighting(addr, five)));
            }
            Ok(answer) => tracing::info!(
                "{} ({location}): 0x{addr:02X} answered {answer:02X?}, not a known identity",
                card.name
            ),
            Err(e) => {
                tracing::info!("{} ({location}): asking 0x{addr:02X}: {e}", card.name);
                let lost = matches!(e, DeviceError::Disconnected | DeviceError::Timeout);
                failed = Some(e);
                if lost {
                    break;
                }
            }
        }
    }
    Err(unidentified(card.name, failed.as_ref()))
}

/// The note for a card that Candela names and sends nothing.
fn left_alone(name: &str, why: &str) -> String {
    format!("{name}: {why}; Candela sends this card nothing")
}

/// The one colour of a card.
struct OneColour {
    addr: u8,
}

impl Lighting for OneColour {
    fn begin(&self) -> Vec<Vec<Op>> {
        vec![Command::StaticMode.ops(self.addr)]
    }

    fn show(&self, colours: &[Rgb], _shown: Option<&[Rgb]>) -> Vec<Vec<Op>> {
        colours
            .iter()
            .map(|&c| Command::Colour(c).ops(self.addr))
            .collect()
    }
}
