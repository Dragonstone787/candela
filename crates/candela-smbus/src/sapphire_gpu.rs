//! Sapphire's Nitro+ cards, Radeon RX 400, RX 500 and Vega: one colour for the whole
//! card.
//!
//! **Experimental and untested.** Built in Candela's clean-room process from the
//! protocols called S1 and S2 in `docs/protocols/gpu-lighting.md` alone (wave 2, items
//! 90 and 91).
//!
//! # Protocol
//!
//! One-byte registers at 0x55 on the card's OEM I²C line (ADL's on Windows, amdgpu's
//! OEM bus on Linux; the card's other buses are never reached): `00` the mode (`04`
//! the colour it is told), `01` the brightness (`00` the brightest), `03` to `05` red,
//! green and blue. The colour goes out at full brightness, after the mode and the
//! brightness the first time. At open those registers are read, as the sources read
//! them (section 10): a card that already shows a colour in that mode at full
//! brightness isn't told it again; a state that doesn't read whole changes nothing.
//!
//! # Which card it is
//!
//! Its four PCI ids, and one byte received at 0x55, whatever it is: the public
//! driver's test, which the lead accepted. Whether the card keeps what it is told
//! isn't known, so it gets still colours.
//!
//! # Left out
//!
//! The RX 5000 to RX 9000 cards (S2) are listed and get nothing ([`drives`]): owners
//! report cards whose lighting couldn't be reached any more after a write (section
//! 11). Their chip's address, 0x28, is in no allow-list and on no card's way to the
//! bus ([`addresses`]).

use crate::bus::{Op, SharedBus};
use crate::card_light::{
    Card, CardLight, ColourRegisters, Identified, Link, STILL, register_reads, unidentified,
};
use crate::conflicts;
use crate::pci::PciIds;
use candela_core::{Rgb, ZoneInfo, ZoneLayout};
use std::time::Duration;

/// Driver name, used in device ids and `disabled_drivers`.
pub const DRIVER: &str = "sapphire_gpu";

const AMD: u16 = 0x1002;
/// Sapphire's PCI subsystem vendor id.
const SAPPHIRE: u16 = 0x1DA2;
/// The subsystem vendor of the first RX 470/480 Nitro+ in the description.
const FIRST_NITRO: u16 = 0x174B;

/// S1's chip.
const ADDRESS: u8 = 0x55;
/// S2's chip, which gets nothing.
const NEWER_ADDRESS: u8 = 0x28;

const MODE: u8 = 0x00;
const BRIGHTNESS: u8 = 0x01;
const COLOUR: [u8; 3] = [0x03, 0x04, 0x05];
/// The colour the card is told.
const CUSTOM: u8 = 0x04;
const BRIGHTEST: u8 = 0x00;
/// What is read at open: the mode, the brightness and the colour.
const STATE: [u8; 5] = [MODE, BRIGHTNESS, COLOUR[0], COLOUR[1], COLOUR[2]];

const fn card(device: u16, subsystem_vendor: u16, subsystem: u16, address: u8, name: &'static str) -> Card {
    Card {
        name,
        vendor: AMD,
        device,
        subsystem_vendor,
        subsystem,
        address,
    }
}

/// S2's cards: listed, and nothing is sent to them.
const fn newer(device: u16, subsystem: u16, name: &'static str) -> Card {
    card(device, SAPPHIRE, subsystem, NEWER_ADDRESS, name)
}

/// The cards of S1 and S2 (section 2).
#[rustfmt::skip]
pub const SUPPORTED: &[Card] = &[
    card(0x67DF, FIRST_NITRO, 0xE347, ADDRESS, "Sapphire Radeon RX 470/480"),
    card(0x67DF, SAPPHIRE, 0xE366, ADDRESS, "Sapphire Radeon RX 570/580/590"),
    card(0x67DF, SAPPHIRE, 0xE399, ADDRESS, "Sapphire Radeon RX 570/580/590"),
    card(0x687F, SAPPHIRE, 0xE37F, ADDRESS, "Sapphire Radeon RX Vega 56/64"),
    card(0x6FDF, SAPPHIRE, 0xE366, ADDRESS, "Sapphire Radeon RX 580 2048SP"),
    newer(0x731F, 0x426E, "Sapphire Radeon RX 5700 XT"),
    newer(0x731F, 0xE409, "Sapphire Radeon RX 5700 XT"),
    newer(0x731F, 0xE410, "Sapphire Radeon RX 5700 XT"),
    newer(0x7340, 0xE423, "Sapphire Radeon RX 5500 XT"),
    newer(0x73A5, 0x440D, "Sapphire Radeon RX 6950 XT"),
    newer(0x73A5, 0x441D, "Sapphire Radeon RX 6950 XT"),
    newer(0x73A5, 0xD440, "Sapphire Radeon RX 6950 XT"),
    newer(0x73AF, 0xF440, "Sapphire Radeon RX 6900 XT"),
    newer(0x73BF, 0x438E, "Sapphire Radeon RX 6800 XT"),
    newer(0x73BF, 0x440E, "Sapphire Radeon RX 6900 XT"),
    newer(0x73BF, 0x440F, "Sapphire Radeon RX 6900 XT"),
    newer(0x73BF, 0xE438, "Sapphire Radeon RX 6800 XT/6900 XT"),
    newer(0x73BF, 0xE439, "Sapphire Radeon RX 6800"),
    newer(0x73BF, 0xF441, "Sapphire Radeon RX 6900 XT"),
    newer(0x73DF, 0xE445, "Sapphire Radeon RX 6700 XT"),
    newer(0x73DF, 0xE465, "Sapphire Radeon RX 6750 XT"),
    newer(0x73EF, 0xE448, "Sapphire Radeon RX 6650 XT"),
    newer(0x73FF, 0xE448, "Sapphire Radeon RX 6600 XT"),
    newer(0x744C, 0xE471, "Sapphire Radeon RX 7900 XTX"),
    newer(0x744C, 0xE475, "Sapphire Radeon RX 7900 GRE"),
    newer(0x747E, 0xC475, "Sapphire Radeon RX 7700 XT"),
    newer(0x747E, 0xD475, "Sapphire Radeon RX 7800 XT"),
    newer(0x747E, 0xF475, "Sapphire Radeon RX 7700 XT"),
    newer(0x7550, 0x3490, "Sapphire Radeon RX 9070 XT"),
    newer(0x7550, 0x4499, "Sapphire Radeon RX 9070"),
    newer(0x7550, 0x4892, "Sapphire Radeon RX 9070 XT"),
    newer(0x7550, 0xE489, "Sapphire Radeon RX 9070 XT"),
    newer(0x7590, 0x493E, "Sapphire Radeon RX 9060 XT"),
    newer(0x7590, 0xE493, "Sapphire Radeon RX 9060 XT"),
];

/// Whether Candela lights a card of [`SUPPORTED`]: the RX 400, RX 500 and Vega
/// cards, not the newer ones.
pub fn drives(card: &Card) -> bool {
    card.address == ADDRESS
}

/// The only addresses on the card's line that its driver may reach: none on a card
/// that gets nothing.
pub fn addresses(card: &Card) -> Vec<u8> {
    if drives(card) { vec![ADDRESS] } else { Vec::new() }
}

/// Whether `ids` is a Sapphire card, for the note naming cards that aren't in
/// [`SUPPORTED`].
pub fn is_sapphire_card(ids: &PciIds) -> bool {
    ids.vendor == AMD && ids.subsystem_vendor == SAPPHIRE
}

/// The allow-list, at 0x55 alone. Every transfer is a command by itself: the receive
/// byte that asks whether the chip is there, a read of a register of [`STATE`], the
/// mode the colour is told in, the brightest brightness, a colour of any value.
fn allowed(addr: u8, ops: &[Op]) -> bool {
    addr == ADDRESS
        && ops.iter().all(|op| {
            op.addr() == addr
                && match *op {
                    Op::ReadByte { .. } => ops.len() == 1,
                    Op::ReadByteData { cmd, .. } => STATE.contains(&cmd),
                    Op::WriteByteData { cmd, value, .. } => match cmd {
                        MODE => value == CUSTOM,
                        BRIGHTNESS => value == BRIGHTEST,
                        cmd => COLOUR.contains(&cmd),
                    },
                    _ => false,
                }
        })
}

/// Asks whether the chip is there, reads what it shows and builds the device. `Err` is
/// a note for the user, for a newer card before anything goes out. Nothing is written.
pub(crate) fn open(
    bus: &SharedBus,
    card: &'static Card,
    key: &str,
    location: &str,
) -> Result<CardLight, String> {
    if !drives(card) {
        return Err(format!(
            "{}: Candela doesn't light Sapphire's RX 5000 to RX 9000 cards, as owners report \
             cards whose lighting couldn't be changed any more after a write; nothing sent, \
             left alone",
            card.name
        ));
    }
    let addr = card.address;
    let link = Link::new(bus, addr, allowed, Duration::ZERO);
    let answer = link
        .run(vec![Op::ReadByte { addr }])
        .map_err(|e| unidentified(card.name, Some(&e)))?;
    tracing::info!("{} ({location}): 0x{addr:02X} answered {answer:02X?}", card.name);
    let state = link.read(register_reads(addr, &STATE));
    tracing::info!("{} ({location}): registers {state:02X?}", card.name);
    let identified = Identified {
        driver: DRIVER,
        maker: "Sapphire",
        name: card.name,
        key,
        location,
        firmware: None,
        zones: vec![ZoneInfo::new("Card", 1, ZoneLayout::Single)],
        output: STILL,
        clash: conflicts::sapphire_gpu_clash,
    };
    let lighting = ColourRegisters {
        addr,
        colour: COLOUR,
        mode: vec![(MODE, CUSTOM), (BRIGHTNESS, BRIGHTEST)],
        before: Vec::new(),
    };
    let light = CardLight::new(identified, link, Box::new(lighting));
    Ok(match state.as_deref() {
        Ok(&[CUSTOM, BRIGHTEST, r, g, b]) => light.found_showing(vec![Rgb::new(r, g, b)]),
        _ => light,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::Reply;
    use crate::card_light::testing::{BLUE, RED};
    use crate::card_light::register_writes;
    use crate::card_light::testing::Registers;
    use crate::mock::MockBus;
    use candela_core::{Device, DeviceError, StillWear};

    fn rig(card: &'static Card) -> (MockBus, Result<CardLight, String>) {
        let mock = MockBus::new("oem");
        mock.attach(0x55, |op: &Op| {
            Ok(match op {
                Op::ReadByte { .. } => Reply::Byte(0x04),
                _ => Reply::Done,
            })
        });
        mock.attach(0x28, |_: &Op| Ok(Reply::Done));
        let bus = SharedBus::spawn(Box::new(mock.clone()), &addresses(card)).unwrap();
        let dev = open(&bus, card, "pci-03:00.0", "oem");
        (mock, dev)
    }

    /// Golden packet 26.
    #[test]
    fn golden_packets() {
        for card in SUPPORTED.iter().filter(|c| drives(c)) {
            let (mock, dev) = rig(card);
            let mut dev = dev.unwrap();
            let open = [vec![Op::ReadByte { addr: 0x55 }], register_reads(0x55, &STATE)].concat();
            assert_eq!(mock.take_log(), open, "presence, then what it shows");
            assert_eq!(dev.info().id, "sapphire_gpu:pci-03:00.0");
            assert_eq!(dev.info().vendor, "Sapphire");
            assert_eq!(dev.capabilities().output, STILL);
            assert_eq!(dev.still_wear(), StillWear::MAY_STORE);
            dev.start().unwrap();
            assert_eq!(mock.take_log(), []);
            dev.write_frame(&[RED]).unwrap();
            assert_eq!(
                mock.take_log(),
                register_writes(0x55, &[(0x00, 0x04), (0x01, 0x00), (0x03, 0xFF), (0x04, 0x00), (0x05, 0x00)])
            );
            dev.write_frame(&[BLUE]).unwrap();
            assert_eq!(mock.take_log(), register_writes(0x55, &[(0x03, 0), (0x04, 0), (0x05, 0xFF)]));
            dev.stop().unwrap();
            assert_eq!(mock.take_log(), []);
        }
    }

    /// Item 5 of the review: a card that shows a colour in Candela's mode at full
    /// brightness isn't told it again; any other state, or one that doesn't read
    /// whole, changes nothing.
    #[test]
    fn a_card_that_shows_the_colour_already_isnt_told_it() {
        let rig_with = |state: &[u8]| {
            let mock = MockBus::new("oem");
            let regs = Registers::default();
            for (&reg, &value) in STATE.iter().zip(state) {
                regs.set(reg, &[value]);
            }
            mock.attach(0x55, regs);
            let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x55]).unwrap();
            let mut dev = open(&bus, &SUPPORTED[0], "pci-03:00.0", "oem").unwrap();
            dev.start().unwrap();
            mock.take_log();
            (mock, dev)
        };
        let (mock, mut dev) = rig_with(&[0x04, 0x00, 0xFF, 0x00, 0x00]);
        dev.write_frame(&[RED]).unwrap();
        assert_eq!(mock.take_log(), []);
        dev.write_frame(&[BLUE]).unwrap();
        assert_eq!(mock.take_log(), register_writes(0x55, &[(0x03, 0), (0x04, 0), (0x05, 0xFF)]));
        let whole = register_writes(0x55, &[(0x00, 0x04), (0x01, 0x00), (0x03, 0xFF), (0x04, 0x00), (0x05, 0x00)]);
        for state in [[0x00, 0x00, 0xFF, 0x00, 0x00], [0x04, 0x01, 0xFF, 0x00, 0x00], [0x05, 0x00, 0xFF, 0x00, 0x00]] {
            let (mock, mut dev) = rig_with(&state);
            dev.write_frame(&[RED]).unwrap();
            assert_eq!(mock.take_log(), whole, "{state:02X?}");
        }
        // The state didn't read: the receive byte answered, the reads not.
        let mock = MockBus::new("oem");
        mock.attach(0x55, |op: &Op| match op {
            Op::ReadByte { .. } => Ok(Reply::Byte(0x04)),
            Op::ReadByteData { .. } => Err(DeviceError::Io("no acknowledge".into())),
            _ => Ok(Reply::Done),
        });
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x55]).unwrap();
        let mut dev = open(&bus, &SUPPORTED[0], "pci-03:00.0", "oem").unwrap();
        dev.start().unwrap();
        mock.take_log();
        dev.write_frame(&[RED]).unwrap();
        assert_eq!(mock.take_log(), whole);
    }

    /// No answer to the receive byte: nothing else goes out.
    #[test]
    fn a_card_without_the_chip_is_left_alone() {
        let mock = MockBus::new("oem");
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x55]).unwrap();
        let note = open(&bus, &SUPPORTED[0], "pci-03:00.0", "oem").err().unwrap();
        assert!(note.ends_with("left alone"), "{note}");
        assert_eq!(mock.log(), [Op::ReadByte { addr: 0x55 }]);
    }

    /// Item 91: the RX 5000 to RX 9000 cards are named, and get nothing at all, not
    /// even the question; their way to the bus has no address.
    #[test]
    fn the_newer_cards_get_nothing() {
        let newer: Vec<&'static Card> = SUPPORTED.iter().filter(|c| !drives(c)).collect();
        assert_eq!(newer.len(), 29);
        for card in newer {
            assert_eq!(addresses(card), [0u8; 0]);
            let (mock, dev) = rig(card);
            let note = dev.err().unwrap();
            assert!(note.contains("nothing sent"), "{note}");
            assert_eq!(mock.log(), []);
        }
        for (cmd, value) in [(0x0F, 0x00), (0x10, 0x06), (0x1A, 0xFF), (0x0F, 0x01)] {
            assert!(!allowed(0x28, &register_writes(0x28, &[(cmd, value)])));
        }
        assert!(!allowed(0x28, &[Op::ReadByte { addr: 0x28 }]));
    }

    /// Every register with every value at 0x55: the mode 04, the brightness 00 and the
    /// colour. Off isn't sent (black is), nor any other address, the receive byte
    /// included.
    #[test]
    fn nothing_outside_the_allow_list_goes_out() {
        for cmd in 0..=0xFF {
            for value in 0..=0xFF {
                let op = register_writes(0x55, &[(cmd, value)]);
                let expected = match cmd {
                    0x00 => value == 0x04,
                    0x01 => value == 0x00,
                    0x03..=0x05 => true,
                    _ => false,
                };
                assert_eq!(allowed(0x55, &op), expected, "{cmd:02X} = {value:02X}");
            }
            let state = [0x00, 0x01, 0x03, 0x04, 0x05].contains(&cmd);
            assert_eq!(allowed(0x55, &register_reads(0x55, &[cmd])), state, "read {cmd:02X}");
        }
        assert!(allowed(0x55, &[Op::ReadByte { addr: 0x55 }]));
        assert!(!allowed(0x55, &[Op::ReadByte { addr: 0x55 }, Op::ReadByte { addr: 0x55 }]));
        for addr in (0..=0x7F).filter(|&a| a != 0x55) {
            assert!(!allowed(addr, &[Op::ReadByte { addr }]), "{addr:02X}");
            assert!(!allowed(addr, &register_writes(addr, &[(0x03, 1)])), "{addr:02X}");
        }
        for op in [
            Op::I2cWrite { addr: 0x55, data: vec![0x03, 1] },
            Op::I2cWrite { addr: 0x55, data: vec![] },
            Op::WriteBlockData { addr: 0x55, cmd: 0x03, data: vec![1, 2, 3] },
            Op::WriteWordData { addr: 0x55, cmd: 0x00, value: 0x0004 },
        ] {
            assert!(!allowed(0x55, &[op]));
        }
        // And through the link, before the bus.
        let mock = MockBus::new("oem");
        mock.attach(0x55, |_: &Op| Ok(Reply::Done));
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x55]).unwrap();
        let link = Link::new(&bus, 0x55, allowed, Duration::ZERO);
        assert!(matches!(link.run(register_writes(0x55, &[(0x00, 0x05)])), Err(DeviceError::Protocol(_))));
        assert!(mock.log().is_empty());
    }

    #[test]
    fn the_list_is_the_descriptions() {
        assert_eq!(SUPPORTED.len(), 34);
        for (i, c) in SUPPORTED.iter().enumerate() {
            assert!(
                SUPPORTED[..i].iter().all(|o| (o.device, o.subsystem_vendor, o.subsystem) != (c.device, c.subsystem_vendor, c.subsystem)),
                "{} twice",
                c.name
            );
            assert_eq!(c.vendor, 0x1002);
        }
        let s1: Vec<_> = SUPPORTED.iter().filter(|c| drives(c)).map(|c| (c.device, c.subsystem_vendor, c.subsystem)).collect();
        assert_eq!(
            s1,
            [
                (0x67DF, 0x174B, 0xE347),
                (0x67DF, 0x1DA2, 0xE366),
                (0x67DF, 0x1DA2, 0xE399),
                (0x687F, 0x1DA2, 0xE37F),
                (0x6FDF, 0x1DA2, 0xE366),
            ]
        );
        let ids = PciIds {
            vendor: 0x1002,
            device: 0x744C,
            subsystem_vendor: 0x1DA2,
            subsystem_device: 0xE471,
        };
        assert!(is_sapphire_card(&ids));
        assert!(!is_sapphire_card(&PciIds { vendor: 0x10DE, ..ids }));
    }
}
