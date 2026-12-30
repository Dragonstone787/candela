//! Three Galax and KFA2 cards, GeForce RTX 40 and 50, whose whole lighting is one
//! colour; since wave 2 also eight RTX 20 and 30 cards of the first register map
//! ([`FIRST_MAP`], K1, at 0x23), with still colours.
//!
//! **Experimental and untested.** Built in Candela's clean-room process from the
//! protocols called K2 and K1 in `docs/protocols/gpu-lighting.md` alone.
//!
//! # Protocol
//!
//! One-byte registers at 0x51 or 0x50 on the card's I²C port 1: `02` to `04` red,
//! green and blue, `27` the sync source (`00`: the card itself), `30` the mode (`01`
//! static), `21` and `22` the speed, `2D` the brightness (1 to 3). Register `40`
//! saves; it isn't in [`allowed`], nor is the outside sync source.
//!
//! # Which card it is
//!
//! These cards carry NVIDIA's own PCI subsystem vendor, and their addresses are
//! where memory chips can sit, so the description's identity bytes (register `00`,
//! at 0x50 also `01`) aren't enough here: the sync, mode and brightness registers
//! must hold values that exist too. Identifying a card only reads.
//!
//! At stop what those registers and the colour held when the card was opened goes
//! back, unless the card followed an outside source then.

use crate::bus::{Op, SharedBus};
use crate::card_light::{
    Card, CardLight, ColourRegisters, Identified, LIVE, Link, register_reads, unidentified,
};
use crate::conflicts;
use candela_core::{ZoneInfo, ZoneLayout};
use std::time::Duration;

mod first_map;

pub use first_map::CARDS as FIRST_MAP;

/// The lists of the older families, next to [`SUPPORTED`].
pub const OLDER: &[&[Card]] = &[FIRST_MAP];

/// Driver name, used in device ids and `disabled_drivers`.
pub const DRIVER: &str = "galax_gpu";

/// The PCI vendor of the GPUs, and the subsystem vendor these cards carry.
const NVIDIA: u16 = 0x10DE;

const COLOUR: [u8; 3] = [0x02, 0x03, 0x04];
const SPEED: [u8; 2] = [0x21, 0x22];
const SYNC: u8 = 0x27;
const BRIGHTNESS: u8 = 0x2D;
const MODE: u8 = 0x30;

/// Static, breathing, rainbow, off.
const MODES: [u8; 4] = [0x01, 0x02, 0x16, 0x19];

/// The registers read at open, in this order.
const STATE: [u8; 9] = [
    0x00, 0x01, SYNC, MODE, SPEED[0], BRIGHTNESS, COLOUR[0], COLOUR[1], COLOUR[2],
];

const fn card(device: u16, subsystem: u16, address: u8, name: &'static str) -> Card {
    Card {
        name,
        vendor: NVIDIA,
        device,
        subsystem_vendor: NVIDIA,
        subsystem,
        address,
    }
}

/// The cards Candela drives (section 2).
#[rustfmt::skip]
pub const SUPPORTED: &[Card] = &[
    card(0x2C02, 0x2096, 0x51, "Galax GeForce RTX 5080"),
    card(0x2C05, 0x205C, 0x51, "Galax GeForce RTX 5070 Ti"),
    card(0x2704, 0x1795, 0x50, "KFA2 GeForce RTX 4080"),
];

/// The allow-list. Every transfer is a command by itself: a read of a register of
/// [`STATE`], or a write of a value that exists to one of the lighting registers.
fn allowed(addr: u8, ops: &[Op]) -> bool {
    ops.iter().all(|op| {
        op.addr() == addr
            && match *op {
                Op::ReadByteData { cmd, .. } => STATE.contains(&cmd),
                Op::WriteByteData { cmd, value, .. } => match cmd {
                    0x02..=0x04 => true,
                    0x21 | 0x22 => value <= 9,
                    // 0x01 hands the lights to an outside source.
                    SYNC => value == 0x00,
                    BRIGHTNESS => (1..=3).contains(&value),
                    MODE => MODES.contains(&value),
                    _ => false,
                },
                _ => false,
            }
    })
}

/// Whether the [`STATE`] registers at `addr` are such a controller's.
fn is_controller(addr: u8, state: &[u8]) -> bool {
    let &[id0, id1, sync, mode, _, brightness, _, _, _] = state else {
        return false;
    };
    let identity = match addr {
        0x50 => (id0, id1) == (0x01, 0x08),
        0x51 => id0 == 0x80,
        _ => false,
    };
    identity && sync <= 1 && MODES.contains(&mode) && (1..=3).contains(&brightness)
}

/// The writes that put `state` back; none if the card followed an outside source.
fn put_back(state: &[u8]) -> Vec<(u8, u8)> {
    match *state {
        [_, _, 0x00, mode, speed, brightness, r, g, b] if speed <= 9 => vec![
            (SYNC, 0x00),
            (MODE, mode),
            (SPEED[0], speed),
            (SPEED[1], speed),
            (BRIGHTNESS, brightness),
            (COLOUR[0], r),
            (COLOUR[1], g),
            (COLOUR[2], b),
        ],
        _ => Vec::new(),
    }
}

/// Reads the controller's registers and builds the device. `Err` is a note for the
/// user. Nothing is written. The cards of the first map go to their own family's
/// code.
pub(crate) fn open(
    bus: &SharedBus,
    card: &'static Card,
    key: &str,
    location: &str,
) -> Result<CardLight, String> {
    if FIRST_MAP.contains(card) {
        return first_map::open(bus, card, key, location);
    }
    let addr = card.address;
    let link = Link::new(bus, addr, allowed, Duration::ZERO);
    let state = link
        .read(register_reads(addr, &STATE))
        .map_err(|e| unidentified(card.name, Some(&e)))?;
    tracing::info!("{} ({location}): registers {state:02X?}", card.name);
    if !is_controller(addr, &state) {
        return Err(unidentified(card.name, None));
    }
    let identified = Identified {
        driver: DRIVER,
        maker: "Galax",
        name: card.name,
        key,
        location,
        firmware: None,
        zones: vec![ZoneInfo::new("Card", 1, ZoneLayout::Single)],
        output: LIVE,
        clash: conflicts::galax_gpu_clash,
    };
    let lighting = ColourRegisters {
        addr,
        colour: COLOUR,
        mode: vec![
            (SYNC, 0x00),
            (MODE, 0x01),
            (SPEED[0], 0x00),
            (SPEED[1], 0x00),
            (BRIGHTNESS, 0x03),
        ],
        before: put_back(&state),
    };
    Ok(CardLight::new(identified, link, Box::new(lighting)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::card_light::register_writes;
    use crate::card_light::testing::Registers;
    use crate::mock::MockBus;
    use crate::pci::PciIds;
    use candela_core::{Device, Rgb};

    const RED: Rgb = Rgb::new(0xFF, 0, 0);

    /// A card at 0x51 breathing in a colour.
    fn registers(id: &[(u8, u8)]) -> Registers {
        let regs = Registers::default();
        let rest = [
            (0x27, 0),
            (0x30, 2),
            (0x21, 5),
            (0x22, 5),
            (0x2D, 2),
            (2, 1),
            (3, 2),
            (4, 3),
        ];
        for &(reg, value) in id.iter().chain(&rest) {
            regs.set(reg, &[value]);
        }
        regs
    }

    fn rig(card: &'static Card, regs: &Registers) -> (MockBus, Result<CardLight, String>) {
        let mock = MockBus::new("port");
        mock.attach(card.address, regs.clone());
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[card.address]).unwrap();
        (mock.clone(), open(&bus, card, "pci-01:00.0", "port"))
    }

    /// Golden packet 20.
    #[test]
    fn golden_packets() {
        let (mock, dev) = rig(&SUPPORTED[0], &registers(&[(0, 0x80), (1, 0)]));
        let mut dev = dev.unwrap();
        assert_eq!(
            mock.take_log(),
            register_reads(0x51, &STATE),
            "opening reads"
        );
        dev.start().unwrap();
        dev.write_frame(&[RED]).unwrap();
        assert_eq!(
            mock.take_log(),
            register_writes(
                0x51,
                &[
                    (0x27, 0x00),
                    (0x30, 0x01),
                    (0x21, 0x00),
                    (0x22, 0x00),
                    (0x2D, 0x03),
                    (0x02, 0xFF),
                    (0x03, 0x00),
                    (0x04, 0x00)
                ]
            )
        );
        // Then only colours, and at stop what was there before.
        dev.write_frame(&[Rgb::new(1, 2, 3)]).unwrap();
        assert_eq!(
            mock.take_log(),
            register_writes(0x51, &[(2, 1), (3, 2), (4, 3)])
        );
        dev.stop().unwrap();
        assert_eq!(
            mock.take_log(),
            register_writes(
                0x51,
                &[
                    (0x27, 0),
                    (0x30, 2),
                    (0x21, 5),
                    (0x22, 5),
                    (0x2D, 2),
                    (2, 1),
                    (3, 2),
                    (4, 3)
                ]
            )
        );
    }

    #[test]
    fn only_a_controller_whose_registers_make_sense_is_driven() {
        let kfa2 = SUPPORTED.iter().find(|c| c.address == 0x50).unwrap();
        assert!(rig(kfa2, &registers(&[(0, 1), (1, 8)])).1.is_ok());
        for id in [
            [(0, 1), (1, 7)],
            [(0, 0x80), (1, 8)],
            [(0, 0xFF), (1, 0xFF)],
        ] {
            let (mock, dev) = rig(kfa2, &registers(&id));
            assert!(dev.err().unwrap().ends_with("left alone"));
            assert_eq!(mock.log(), register_reads(0x50, &STATE));
        }
        // The identity of an address isn't the other's, nor is it enough alone: a
        // memory chip may start with it.
        let good = [(0, 0x80), (1, 0)];
        assert!(rig(&SUPPORTED[0], &registers(&[(0, 1), (1, 8)])).1.is_err());
        for (reg, value) in [
            (0x27, 0x02),
            (0x30, 0x00),
            (0x30, 0xFF),
            (0x2D, 0),
            (0x2D, 4),
        ] {
            let regs = registers(&good);
            regs.set(reg, &[value]);
            let (mock, dev) = rig(&SUPPORTED[0], &regs);
            assert!(dev.is_err(), "{reg:02X} = {value:02X}");
            assert!(mock.log().iter().all(|op| !op.is_write()));
        }
    }

    /// A card that followed an outside source: that setting is never written, so
    /// nothing goes back.
    #[test]
    fn an_outside_source_isnt_put_back() {
        let regs = registers(&[(0, 0x80), (1, 0)]);
        regs.set(0x27, &[1]);
        let (mock, dev) = rig(&SUPPORTED[0], &regs);
        let mut dev = dev.unwrap();
        dev.start().unwrap();
        mock.take_log();
        dev.stop().unwrap();
        assert!(mock.log().is_empty());
    }

    /// Every register with every value: only the lighting registers' own pass.
    #[test]
    fn nothing_outside_the_allow_list_goes_out() {
        for cmd in 0..=0xFF {
            for value in 0..=0xFF {
                let op = register_writes(0x51, &[(cmd, value)]);
                let expected = match cmd {
                    2..=4 => true,
                    0x21 | 0x22 => value <= 9,
                    0x27 => value == 0,
                    0x2D => [1, 2, 3].contains(&value),
                    0x30 => [1, 2, 0x16, 0x19].contains(&value),
                    // 0x40, the save, among them.
                    _ => false,
                };
                assert_eq!(allowed(0x51, &op), expected, "{cmd:02X} = {value:02X}");
            }
        }
        assert!(
            !allowed(0x51, &register_writes(0x50, &[(2, 1)])),
            "another address"
        );
        for op in [
            Op::I2cWrite {
                addr: 0x51,
                data: vec![2, 1],
            },
            Op::WriteBlockData {
                addr: 0x51,
                cmd: 2,
                data: vec![1],
            },
            Op::WriteWordData {
                addr: 0x51,
                cmd: 2,
                value: 1,
            },
            Op::ReadByte { addr: 0x51 },
        ] {
            assert!(!allowed(0x51, &[op]));
        }
    }

    fn find_card(ids: &PciIds) -> Option<&'static Card> {
        SUPPORTED.iter().find(|c| c.is(ids))
    }

    #[test]
    fn the_list_is_the_descriptions() {
        let rows: Vec<_> = SUPPORTED
            .iter()
            .map(|c| (c.device, c.subsystem, c.address))
            .collect();
        assert_eq!(
            rows,
            [
                (0x2C02, 0x2096, 0x51),
                (0x2C05, 0x205C, 0x51),
                (0x2704, 0x1795, 0x50)
            ]
        );
        // NVIDIA's own RTX 5080, which differs only in the subsystem id.
        let founders = PciIds {
            vendor: 0x10DE,
            device: 0x2C02,
            subsystem_vendor: 0x10DE,
            subsystem_device: 0x2095,
        };
        assert_eq!(find_card(&founders), None);
    }
}
