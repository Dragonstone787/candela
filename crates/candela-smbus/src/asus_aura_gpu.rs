//! Older ASUS cards, mostly ROG Strix, whose whole lighting is one colour: GeForce GTX 10
//! and 16 and RTX 20, Radeon RX 400 to 5700 and Vega. The newer ones carry another
//! controller ([`crate::ene`]).
//!
//! **Experimental and untested.** Built in Candela's clean-room process from the
//! protocol called U1 in `docs/protocols/gpu-lighting.md` alone.
//!
//! # Protocol
//!
//! One-byte registers at 0x29 or 0x2A, by card, on a GeForce card's I²C port 1 or a
//! Radeon card's OEM line: `04` to `06` red, green and blue, `07` the mode (`01`
//! static). Registers `20` and `21` must read `15 89` before anything is written.
//!
//! Register `0E` applies the settings and, on most cards at least, saves them, so
//! it can't be written ([`allowed`]). Some cards may need it to show a colour at
//! all; on those Candela's colours do nothing. At stop the mode and colour read when
//! the card was opened go back.

use crate::bus::{Op, SharedBus};
use crate::card_light::{
    Card, CardLight, ColourRegisters, Identified, LIVE, Link, register_reads, unidentified,
};
use crate::conflicts;
use crate::ene::{AMD, NVIDIA};
use candela_core::{ZoneInfo, ZoneLayout};
use std::time::Duration;

/// Driver name, used in device ids and `disabled_drivers`.
pub const DRIVER: &str = "asus_aura_gpu";

const COLOUR: [u8; 3] = [0x04, 0x05, 0x06];
const MODE: u8 = 0x07;
const IDENTITY: [u8; 2] = [0x20, 0x21];
/// Static, breathing, flashing, spectrum cycle.
const MODES: std::ops::RangeInclusive<u8> = 0x01..=0x04;

const fn card(vendor: u16, device: u16, subsystem: u16, address: u8, name: &'static str) -> Card {
    Card {
        name,
        vendor,
        device,
        subsystem_vendor: crate::ene::ASUS,
        subsystem,
        address,
    }
}

/// The cards Candela drives (section 2).
#[rustfmt::skip]
pub const SUPPORTED: &[Card] = &[
    card(AMD, 0x67DF, 0x04B0, 0x29, "ASUS Radeon RX 470"),
    card(AMD, 0x67DF, 0x04C2, 0x29, "ASUS Radeon RX 570"),
    card(AMD, 0x67DF, 0x04FB, 0x29, "ASUS Radeon RX 480"),
    card(AMD, 0x67DF, 0x04FD, 0x29, "ASUS Radeon RX 480"),
    card(AMD, 0x67DF, 0x0517, 0x29, "ASUS Radeon RX 580"),
    card(AMD, 0x67DF, 0x0519, 0x29, "ASUS Radeon RX 580"),
    card(AMD, 0x67DF, 0x056A, 0x29, "ASUS Radeon RX 590"),
    card(AMD, 0x67DF, 0x0588, 0x29, "ASUS Radeon RX 570"),
    card(AMD, 0x67FF, 0x04BC, 0x29, "ASUS Radeon RX 560"),
    card(AMD, 0x67FF, 0x04BE, 0x29, "ASUS Radeon RX 560"),
    card(AMD, 0x687F, 0x04C4, 0x29, "ASUS Radeon RX Vega 64"),
    card(AMD, 0x687F, 0x0555, 0x29, "ASUS Radeon RX Vega 56"),
    card(AMD, 0x731F, 0x04E2, 0x2A, "ASUS Radeon RX 5700 XT"),
    card(AMD, 0x731F, 0x04E4, 0x2A, "ASUS Radeon RX 5700"),
    card(AMD, 0x731F, 0x04EC, 0x2A, "ASUS Radeon RX 5600 XT"),
    card(AMD, 0x731F, 0x05C1, 0x2A, "ASUS Radeon RX 5700 XT"),
    card(AMD, 0x731F, 0x05C3, 0x2A, "ASUS Radeon RX 5700 XT"),
    card(NVIDIA, 0x1B06, 0x85E4, 0x29, "ASUS GeForce GTX 1080 Ti"),
    card(NVIDIA, 0x1B06, 0x85EA, 0x29, "ASUS GeForce GTX 1080 Ti"),
    card(NVIDIA, 0x1B06, 0x85EB, 0x29, "ASUS GeForce GTX 1080 Ti"),
    card(NVIDIA, 0x1B06, 0x85EC, 0x29, "ASUS GeForce GTX 1080 Ti"),
    card(NVIDIA, 0x1B06, 0x85F1, 0x29, "ASUS GeForce GTX 1080 Ti"),
    card(NVIDIA, 0x1B80, 0x8592, 0x29, "ASUS GeForce GTX 1080"),
    card(NVIDIA, 0x1B80, 0x85AA, 0x29, "ASUS GeForce GTX 1080"),
    card(NVIDIA, 0x1B80, 0x85E8, 0x29, "ASUS GeForce GTX 1080"),
    card(NVIDIA, 0x1B80, 0x85F9, 0x29, "ASUS GeForce GTX 1080"),
    card(NVIDIA, 0x1B81, 0x8598, 0x29, "ASUS GeForce GTX 1070"),
    card(NVIDIA, 0x1B81, 0x8599, 0x29, "ASUS GeForce GTX 1070"),
    card(NVIDIA, 0x1B81, 0x85A2, 0x29, "ASUS GeForce GTX 1070"),
    card(NVIDIA, 0x1B82, 0x861D, 0x29, "ASUS GeForce GTX 1070 Ti"),
    card(NVIDIA, 0x1B82, 0x861E, 0x29, "ASUS GeForce GTX 1070 Ti"),
    card(NVIDIA, 0x1C03, 0x85A4, 0x29, "ASUS GeForce GTX 1060 6GB"),
    card(NVIDIA, 0x1C03, 0x85AC, 0x29, "ASUS GeForce GTX 1060 6GB"),
    card(NVIDIA, 0x1C03, 0x865B, 0x29, "ASUS GeForce GTX 1060 6GB"),
    card(NVIDIA, 0x1C81, 0x85D8, 0x29, "ASUS GeForce GTX 1050"),
    card(NVIDIA, 0x1C82, 0x85CD, 0x29, "ASUS GeForce GTX 1050 Ti"),
    card(NVIDIA, 0x1C82, 0x85D1, 0x29, "ASUS GeForce GTX 1050 Ti"),
    card(NVIDIA, 0x1C82, 0x8611, 0x29, "ASUS GeForce GTX 1050 Ti"),
    card(NVIDIA, 0x1E04, 0x8687, 0x2A, "ASUS GeForce RTX 2080 Ti"),
    card(NVIDIA, 0x1E07, 0x866A, 0x2A, "ASUS GeForce RTX 2080 Ti"),
    card(NVIDIA, 0x1E07, 0x866B, 0x2A, "ASUS GeForce RTX 2080 Ti"),
    card(NVIDIA, 0x1E07, 0x866C, 0x2A, "ASUS GeForce RTX 2080 Ti"),
    card(NVIDIA, 0x1E81, 0x8711, 0x2A, "ASUS GeForce RTX 2080 SUPER"),
    card(NVIDIA, 0x1E81, 0x8712, 0x2A, "ASUS GeForce RTX 2080 SUPER"),
    card(NVIDIA, 0x1E81, 0x876B, 0x2A, "ASUS GeForce RTX 2080 SUPER"),
    card(NVIDIA, 0x1E82, 0x867F, 0x2A, "ASUS GeForce RTX 2080"),
    card(NVIDIA, 0x1E84, 0x8706, 0x2A, "ASUS GeForce RTX 2070 SUPER"),
    card(NVIDIA, 0x1E84, 0x8707, 0x2A, "ASUS GeForce RTX 2070 SUPER"),
    card(NVIDIA, 0x1E84, 0x8727, 0x2A, "ASUS GeForce RTX 2070 SUPER"),
    card(NVIDIA, 0x1E84, 0x8728, 0x2A, "ASUS GeForce RTX 2070 SUPER"),
    card(NVIDIA, 0x1E84, 0x8729, 0x2A, "ASUS GeForce RTX 2070 SUPER"),
    card(NVIDIA, 0x1E87, 0x865F, 0x2A, "ASUS GeForce RTX 2080"),
    card(NVIDIA, 0x1E87, 0x8660, 0x2A, "ASUS GeForce RTX 2080"),
    card(NVIDIA, 0x1E87, 0x8661, 0x2A, "ASUS GeForce RTX 2080"),
    card(NVIDIA, 0x1E89, 0x8775, 0x2A, "ASUS GeForce RTX 2060"),
    card(NVIDIA, 0x1EC7, 0x86FF, 0x2A, "ASUS GeForce RTX 2070 SUPER"),
    card(NVIDIA, 0x1F02, 0x8796, 0x2A, "ASUS GeForce RTX 2070"),
    card(NVIDIA, 0x1F06, 0x86FB, 0x2A, "ASUS GeForce RTX 2060 SUPER"),
    card(NVIDIA, 0x1F06, 0x86FC, 0x2A, "ASUS GeForce RTX 2060 SUPER"),
    card(NVIDIA, 0x1F06, 0x86FD, 0x2A, "ASUS GeForce RTX 2060 SUPER"),
    card(NVIDIA, 0x1F06, 0x8730, 0x2A, "ASUS GeForce RTX 2060 SUPER"),
    card(NVIDIA, 0x1F07, 0x8670, 0x2A, "ASUS GeForce RTX 2070"),
    card(NVIDIA, 0x1F07, 0x8671, 0x2A, "ASUS GeForce RTX 2070"),
    card(NVIDIA, 0x1F08, 0x868E, 0x2A, "ASUS GeForce RTX 2060"),
    card(NVIDIA, 0x1F08, 0x8690, 0x2A, "ASUS GeForce RTX 2060"),
    card(NVIDIA, 0x1F08, 0x86D2, 0x2A, "ASUS GeForce RTX 2060"),
    card(NVIDIA, 0x1F08, 0x86D3, 0x2A, "ASUS GeForce RTX 2060"),
    card(NVIDIA, 0x1F08, 0x880B, 0x2A, "ASUS GeForce RTX 2060"),
    card(NVIDIA, 0x1F47, 0x8702, 0x2A, "ASUS GeForce RTX 2060 SUPER"),
    card(NVIDIA, 0x1F47, 0x8703, 0x2A, "ASUS GeForce RTX 2060 SUPER"),
    card(NVIDIA, 0x2182, 0x86A5, 0x2A, "ASUS GeForce GTX 1660 Ti"),
    card(NVIDIA, 0x2187, 0x874F, 0x2A, "ASUS GeForce GTX 1650 SUPER"),
    card(NVIDIA, 0x2187, 0x8750, 0x2A, "ASUS GeForce GTX 1650 SUPER"),
    card(NVIDIA, 0x21C4, 0x8752, 0x2A, "ASUS GeForce GTX 1660 SUPER"),
    card(NVIDIA, 0x21C4, 0x8754, 0x2A, "ASUS GeForce GTX 1660 SUPER"),
    card(NVIDIA, 0x2489, 0x87C6, 0x2A, "ASUS GeForce RTX 3060 Ti"),
];

/// The allow-list. Every transfer is a command by itself: a read of the identity, the
/// mode or the colour, or a write of a colour or of a mode that exists.
fn allowed(addr: u8, ops: &[Op]) -> bool {
    ops.iter().all(|op| {
        op.addr() == addr
            && match *op {
                Op::ReadByteData { cmd, .. } => {
                    cmd == MODE || COLOUR.contains(&cmd) || IDENTITY.contains(&cmd)
                }
                Op::WriteByteData { cmd, value, .. } => {
                    COLOUR.contains(&cmd) || (cmd == MODE && MODES.contains(&value))
                }
                _ => false,
            }
    })
}

/// Reads the controller's identity and builds the device. `Err` is a note for the
/// user. Nothing is written.
pub(crate) fn open(
    bus: &SharedBus,
    card: &'static Card,
    key: &str,
    location: &str,
) -> Result<CardLight, String> {
    let addr = card.address;
    let link = Link::new(bus, addr, allowed, Duration::ZERO);
    let identity = link
        .read(register_reads(addr, &IDENTITY))
        .map_err(|e| unidentified(card.name, Some(&e)))?;
    tracing::info!("{} ({location}): identity {identity:02X?}", card.name);
    if identity != [0x15, 0x89] {
        return Err(unidentified(card.name, None));
    }
    let state = link.read(register_reads(
        addr,
        &[MODE, COLOUR[0], COLOUR[1], COLOUR[2]],
    ));
    let before = match state.as_deref() {
        Ok(&[mode, r, g, b]) if MODES.contains(&mode) => {
            vec![(MODE, mode), (COLOUR[0], r), (COLOUR[1], g), (COLOUR[2], b)]
        }
        _ => Vec::new(),
    };
    let identified = Identified {
        driver: DRIVER,
        maker: "ASUS",
        name: card.name,
        key,
        location,
        firmware: None,
        zones: vec![ZoneInfo::new("Card", 1, ZoneLayout::Single)],
        output: LIVE,
        clash: conflicts::asus_gpu_clash,
    };
    let lighting = ColourRegisters {
        addr,
        colour: COLOUR,
        mode: vec![(MODE, 0x01)],
        before,
    };
    Ok(CardLight::new(identified, link, Box::new(lighting)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::card_light::register_writes;
    use crate::card_light::testing::Registers;
    use crate::ene;
    use crate::mock::MockBus;
    use crate::pci::PciIds;
    use candela_core::{Device, Rgb};

    fn registers() -> Registers {
        let regs = Registers::default();
        for (reg, value) in [(0x20, 0x15), (0x21, 0x89), (7, 4), (4, 1), (5, 2), (6, 3)] {
            regs.set(reg, &[value]);
        }
        regs
    }

    fn rig(regs: &Registers) -> (MockBus, Result<CardLight, String>) {
        let card = SUPPORTED.iter().find(|c| c.address == 0x29).unwrap();
        let mock = MockBus::new("port");
        mock.attach(0x29, regs.clone());
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x29]).unwrap();
        (mock.clone(), open(&bus, card, "pci-01:00.0", "port"))
    }

    /// Golden packet 30.
    #[test]
    fn golden_packets() {
        let (mock, dev) = rig(&registers());
        let mut dev = dev.unwrap();
        let mut reads = register_reads(0x29, &[0x20, 0x21]);
        reads.extend(register_reads(0x29, &[7, 4, 5, 6]));
        assert_eq!(mock.take_log(), reads);
        dev.start().unwrap();
        dev.write_frame(&[Rgb::new(0xFF, 0, 0)]).unwrap();
        assert_eq!(
            mock.take_log(),
            register_writes(
                0x29,
                &[(0x07, 0x01), (0x04, 0xFF), (0x05, 0x00), (0x06, 0x00)]
            )
        );
        dev.stop().unwrap();
        assert_eq!(
            mock.take_log(),
            register_writes(0x29, &[(7, 4), (4, 1), (5, 2), (6, 3)]),
            "what the card showed before"
        );
    }

    #[test]
    fn a_wrong_identity_leaves_the_card_alone() {
        for (reg, value) in [(0x20, 0x14), (0x21, 0x15), (0x20, 0xFF), (0x21, 0)] {
            let regs = registers();
            regs.set(reg, &[value]);
            let (mock, dev) = rig(&regs);
            assert!(dev.err().unwrap().ends_with("left alone"));
            assert_eq!(mock.log(), register_reads(0x29, &[0x20, 0x21]));
        }
        // An unknown mode: driven, but nothing is put back.
        let regs = registers();
        regs.set(7, &[0]);
        let (mock, dev) = rig(&regs);
        let mut dev = dev.unwrap();
        dev.start().unwrap();
        mock.take_log();
        dev.stop().unwrap();
        assert!(mock.log().is_empty());
    }

    #[test]
    fn nothing_outside_the_allow_list_goes_out() {
        for cmd in 0..=0xFF {
            for value in 0..=0xFF {
                // 0x0E, which saves, and 0x0C among the refused.
                let expected = matches!((cmd, value), (4..=6, _) | (7, 1..=4));
                let op = register_writes(0x29, &[(cmd, value)]);
                assert_eq!(allowed(0x29, &op), expected, "{cmd:02X} = {value:02X}");
            }
        }
        assert!(
            !allowed(0x29, &register_writes(0x2A, &[(4, 1)])),
            "another address"
        );
        for op in [
            Op::I2cWrite {
                addr: 0x29,
                data: vec![4, 1],
            },
            Op::WriteBlockData {
                addr: 0x29,
                cmd: 4,
                data: vec![1],
            },
            Op::ReadByte { addr: 0x29 },
        ] {
            assert!(!allowed(0x29, &[op]));
        }
    }

    fn find_card(ids: &PciIds) -> Option<&'static Card> {
        SUPPORTED.iter().find(|c| c.is(ids))
    }

    #[test]
    fn the_list_is_the_descriptions() {
        assert_eq!(SUPPORTED.len(), 76);
        for (i, c) in SUPPORTED.iter().enumerate() {
            assert!([0x29, 0x2A].contains(&c.address) && [NVIDIA, AMD].contains(&c.vendor));
            let ids = PciIds {
                vendor: c.vendor,
                device: c.device,
                subsystem_vendor: 0x1043,
                subsystem_device: c.subsystem,
            };
            assert_eq!(find_card(&ids), Some(&SUPPORTED[i]), "{} twice", c.name);
            assert_eq!(ene::find_gpu(&ids), None, "{} has one controller", c.name);
        }
    }
}
