//! E1: EVGA's GeForce GTX 10 cards (wave 2, item 85), one colour for the whole card.
//!
//! One-byte registers at 0x49 on the card's I²C port 1 (`docs/protocols/gpu-lighting.md`,
//! section 4): `09` to `0B` red, green and blue, `0C` the mode (`00` off, `01` static,
//! `02` rainbow, `05` breathing). Register `23` is the save; it isn't in [`allowed`],
//! and the mode only ever gets static or off.
//!
//! The public drivers check nothing but the PCI ids and the port. On Linux one of them
//! also wants NVIDIA's own driver for the card ([`needs_nvidias_driver`]), and so
//! does Candela. The card loses these settings with its power, so it gets live colours,
//! and at stop what it showed when it was opened: its static colour, or off. After an
//! effect of its own it keeps Candela's last colour.

use super::{EVGA, NVIDIA};
use crate::bus::{Op, SharedBus};
use crate::card_light::{
    Card, CardLight, ColourRegisters, Identified, LIVE, Link, register_reads, unidentified,
};
use crate::conflicts;
use candela_core::{ZoneInfo, ZoneLayout};
use std::time::Duration;

const ADDRESS: u8 = 0x49;
const COLOUR: [u8; 3] = [0x09, 0x0A, 0x0B];
const MODE: u8 = 0x0C;
const OFF: u8 = 0x00;
const STATIC: u8 = 0x01;

/// What is read at open, in this order: the mode, then the colour.
const STATE: [u8; 4] = [MODE, COLOUR[0], COLOUR[1], COLOUR[2]];

const fn card(device: u16, subsystem: u16, name: &'static str) -> Card {
    Card {
        name,
        vendor: NVIDIA,
        device,
        subsystem_vendor: EVGA,
        subsystem,
        address: ADDRESS,
    }
}

/// The cards of E1 (section 2).
#[rustfmt::skip]
pub const CARDS: &[Card] = &[
    card(0x1B80, 0x6286, "EVGA GeForce GTX 1080"),
    card(0x1B81, 0x6274, "EVGA GeForce GTX 1070"),
    card(0x1B81, 0x6276, "EVGA GeForce GTX 1070"),
    card(0x1B81, 0x6278, "EVGA GeForce GTX 1070"),
    card(0x1B82, 0x6775, "EVGA GeForce GTX 1070 Ti"),
];

/// Whether the card is opened on Linux only while NVIDIA's own driver has it, as
/// liquidctl asks (item 85): the cards of this family.
pub(super) fn needs_nvidias_driver(card: &Card) -> bool {
    CARDS.contains(card)
}

/// The allow-list, at 0x49 only. Every transfer is a command by itself: a read of a register of
/// [`STATE`], a colour of any value, or the mode static or off.
fn allowed(addr: u8, ops: &[Op]) -> bool {
    addr == ADDRESS
        && ops.iter().all(|op| {
            op.addr() == addr
                && match *op {
                    Op::ReadByteData { cmd, .. } => STATE.contains(&cmd),
                    Op::WriteByteData { cmd, value, .. } => match cmd {
                        MODE => value == OFF || value == STATIC,
                        cmd => COLOUR.contains(&cmd),
                    },
                    _ => false,
                }
        })
}

/// The writes that put `state` back: the static colour, or off; none for an effect
/// of the card's own or a mode the description doesn't name.
fn put_back(state: &[u8]) -> Vec<(u8, u8)> {
    match *state {
        [OFF, ..] => vec![(MODE, OFF)],
        [STATIC, r, g, b] => vec![
            (MODE, STATIC),
            (COLOUR[0], r),
            (COLOUR[1], g),
            (COLOUR[2], b),
        ],
        _ => Vec::new(),
    }
}

/// Reads what the card shows and builds the device. `Err` is a note for the user: a
/// card that doesn't answer these reads gets nothing. Nothing is written.
pub(super) fn open(
    bus: &SharedBus,
    card: &'static Card,
    key: &str,
    location: &str,
) -> Result<CardLight, String> {
    let addr = card.address;
    let link = Link::new(bus, addr, allowed, Duration::ZERO);
    let state = link
        .read(register_reads(addr, &STATE))
        .map_err(|e| unidentified(card.name, Some(&e)))?;
    tracing::info!("{} ({location}): registers {state:02X?}", card.name);
    let identified = Identified {
        driver: super::DRIVER,
        maker: "EVGA",
        name: card.name,
        key,
        location,
        firmware: None,
        zones: vec![ZoneInfo::new("Card", 1, ZoneLayout::Single)],
        output: LIVE,
        clash: conflicts::evga_gpu_clash,
    };
    let lighting = ColourRegisters {
        addr,
        colour: COLOUR,
        mode: vec![(MODE, STATIC)],
        before: put_back(&state),
    };
    Ok(CardLight::new(identified, link, Box::new(lighting)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::Reply;
    use crate::card_light::register_writes;
    use crate::card_light::testing::{BLUE, RED, Registers};
    use crate::mock::MockBus;
    use crate::pci::PciIds;
    use candela_core::{Device, DeviceError};

    fn rig(regs: &Registers) -> (MockBus, Result<CardLight, String>) {
        let mock = MockBus::new("port");
        mock.attach(0x49, regs.clone());
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x49]).unwrap();
        let dev = open(&bus, &CARDS[0], "pci-01:00.0", "port");
        (mock, dev)
    }

    /// Golden packets 12 and 71: the mode at start, then the colour; the card was
    /// off when it was opened, and is off again at stop.
    #[test]
    fn golden_packets() {
        let (mock, dev) = rig(&Registers::default());
        let mut dev = dev.unwrap();
        assert_eq!(
            mock.take_log(),
            register_reads(0x49, &[0x0C, 0x09, 0x0A, 0x0B]),
            "opening reads"
        );
        assert_eq!(dev.info().id, "evga_gpu:pci-01:00.0");
        assert_eq!(dev.capabilities().output, LIVE);
        dev.start().unwrap();
        dev.write_frame(&[RED]).unwrap();
        assert_eq!(
            mock.take_log(),
            register_writes(0x49, &[(0x0C, 0x01), (0x09, 0xFF), (0x0A, 0x00), (0x0B, 0x00)])
        );
        dev.write_frame(&[RED]).unwrap();
        assert_eq!(mock.take_log(), []);
        dev.write_frame(&[BLUE]).unwrap();
        assert_eq!(
            mock.take_log(),
            register_writes(0x49, &[(0x09, 0x00), (0x0A, 0x00), (0x0B, 0xFF)])
        );
        dev.stop().unwrap();
        assert_eq!(mock.take_log(), register_writes(0x49, &[(0x0C, 0x00)]));
    }

    /// A static colour goes back as it was; an effect of the card's own, or a mode
    /// nobody names, isn't made up.
    #[test]
    fn what_the_card_showed_goes_back_where_it_can() {
        for (mode, back) in [
            (0x01, register_writes(0x49, &[(0x0C, 0x01), (0x09, 1), (0x0A, 2), (0x0B, 3)])),
            (0x02, Vec::new()),
            (0x05, Vec::new()),
            (0x07, Vec::new()),
            (0xFF, Vec::new()),
        ] {
            let regs = Registers::default();
            for (reg, value) in [(0x0C, mode), (0x09, 1), (0x0A, 2), (0x0B, 3)] {
                regs.set(reg, &[value]);
            }
            let (mock, dev) = rig(&regs);
            let mut dev = dev.unwrap();
            dev.start().unwrap();
            dev.write_frame(&[RED]).unwrap();
            mock.take_log();
            dev.stop().unwrap();
            assert_eq!(mock.take_log(), back, "mode {mode:02X}");
        }
    }

    /// No identity: a card that doesn't answer the reads gets nothing else.
    #[test]
    fn a_card_that_doesnt_answer_is_left_alone() {
        let mock = MockBus::new("port");
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x49]).unwrap();
        let note = open(&bus, &CARDS[0], "pci-01:00.0", "port").err().unwrap();
        assert!(note.ends_with("left alone"), "{note}");
        assert!(mock.log().iter().all(|op| !op.is_write()));
        assert_eq!(mock.log(), register_reads(0x49, &[0x0C]), "the first read failed");
    }

    /// Every register with every value: only the colour, and the mode static or off.
    /// The save (0x23) among the rest.
    #[test]
    fn nothing_outside_the_allow_list_goes_out() {
        for cmd in 0..=0xFF {
            for value in 0..=0xFF {
                let op = register_writes(0x49, &[(cmd, value)]);
                let expected = match cmd {
                    0x09..=0x0B => true,
                    0x0C => value <= 0x01,
                    _ => false,
                };
                assert_eq!(allowed(0x49, &op), expected, "{cmd:02X} = {value:02X}");
            }
            let read = register_reads(0x49, &[cmd]);
            assert_eq!(allowed(0x49, &read), (0x09..=0x0C).contains(&cmd), "read {cmd:02X}");
        }
        assert!(!allowed(0x49, &register_writes(0x49, &[(0x0C, 1), (0x23, 0xE5)])));
        assert!(!allowed(0x49, &register_writes(0x4A, &[(0x09, 1)])), "another address");
        assert!(!allowed(0x4A, &register_writes(0x4A, &[(0x09, 1)])), "a link at another address");
        for op in [
            Op::I2cWrite { addr: 0x49, data: vec![0x09, 1] },
            Op::I2cWrite { addr: 0x49, data: vec![] },
            Op::WriteBlockData { addr: 0x49, cmd: 0x09, data: vec![1, 2, 3] },
            Op::WriteWordData { addr: 0x49, cmd: 0x09, value: 1 },
            Op::ReadByte { addr: 0x49 },
        ] {
            assert!(!allowed(0x49, &[op]));
        }
        // And through the link, before the bus.
        let mock = MockBus::new("card");
        mock.attach(0x49, |_: &Op| Ok(Reply::Done));
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x49]).unwrap();
        let link = Link::new(&bus, 0x49, allowed, Duration::ZERO);
        let save = register_writes(0x49, &[(0x23, 0xE5)]);
        assert!(matches!(link.run(save), Err(DeviceError::Protocol(_))));
        assert!(mock.log().is_empty());
    }

    #[test]
    fn the_list_is_the_descriptions() {
        let rows: Vec<_> = CARDS.iter().map(|c| (c.device, c.subsystem)).collect();
        assert_eq!(
            rows,
            [(0x1B80, 0x6286), (0x1B81, 0x6274), (0x1B81, 0x6276), (0x1B81, 0x6278), (0x1B82, 0x6775)]
        );
        assert!(CARDS.iter().all(|c| (c.vendor, c.subsystem_vendor, c.address) == (0x10DE, 0x3842, 0x49)));
        assert!(CARDS.iter().all(needs_nvidias_driver));
        let ids = PciIds {
            vendor: 0x10DE,
            device: 0x1B80,
            subsystem_vendor: 0x3842,
            subsystem_device: 0x6286,
        };
        assert!(CARDS.iter().any(|c| c.is(&ids)));
        assert!(!needs_nvidias_driver(&super::super::SUPPORTED[0]));
    }
}
