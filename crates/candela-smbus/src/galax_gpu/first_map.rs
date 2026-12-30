//! K1: Galax's and KFA2's GeForce RTX 20 and 30 cards of the first register map
//! (wave 2, item 89), one colour for the whole card.
//!
//! One-byte registers at 0x23 on the card's I²C port 1 (`docs/protocols/gpu-lighting.md`,
//! section 4): `02` to `04` red, green and blue, `05` and `06` together the mode
//! (`00 01` static). Register `00` must read `27` or `30`, the public detector's whole
//! test: a card that reads anything else, `26` too, is left alone until the service
//! starts again. Register `08`, which Galax's program writes after a colour, isn't in
//! [`allowed`], nor is any address but 0x23 (not 0x32, nor the chip at 0x56).
//!
//! Whether the card keeps what it is told isn't known, so it gets still colours.

use super::card;
use crate::bus::{Op, SharedBus};
use crate::card_light::{
    Card, CardLight, ColourRegisters, Identified, Link, STILL, register_reads, unidentified,
};
use crate::conflicts;
use candela_core::{Rgb, ZoneInfo, ZoneLayout};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

const ADDRESS: u8 = 0x23;
const IDENTITY: u8 = 0x00;
/// What register `00` reads on the cards the public driver takes (section 10).
const IDS: [u8; 2] = [0x27, 0x30];
const COLOUR: [u8; 3] = [0x02, 0x03, 0x04];
/// Together the mode; `00 01` is static.
const MODE: [u8; 2] = [0x05, 0x06];
const STATIC: [u8; 2] = [0x00, 0x01];

/// What is read at open after the identity, in this order: the colour, then the mode.
const STATE: [u8; 5] = [COLOUR[0], COLOUR[1], COLOUR[2], MODE[0], MODE[1]];

/// The cards of K1 (section 2), with NVIDIA's own subsystem vendor.
#[rustfmt::skip]
pub const CARDS: &[Card] = &[
    card(0x1E84, 0x139F, ADDRESS, "Galax GeForce RTX 2070 SUPER"),
    card(0x2206, 0x1455, ADDRESS, "Galax GeForce RTX 3080"),
    card(0x2484, 0x146B, ADDRESS, "Galax GeForce RTX 3070"),
    card(0x1E04, 0x1323, ADDRESS, "KFA2 GeForce RTX 2080 Ti"),
    card(0x1E81, 0x13A1, ADDRESS, "KFA2 GeForce RTX 2080 SUPER"),
    card(0x1E82, 0x12B0, ADDRESS, "KFA2 GeForce RTX 2080"),
    card(0x1F02, 0x12FE, ADDRESS, "KFA2 GeForce RTX 2070"),
    card(0x1F07, 0x12FF, ADDRESS, "KFA2 GeForce RTX 2070"),
];

/// The allow-list. Every transfer is a command by itself: a read of the identity or
/// of a register of [`STATE`], a colour of any value, or the static mode.
fn allowed(addr: u8, ops: &[Op]) -> bool {
    addr == ADDRESS
        && ops.iter().all(|op| {
            op.addr() == addr
                && match *op {
                    Op::ReadByteData { cmd, .. } => cmd == IDENTITY || STATE.contains(&cmd),
                    Op::WriteByteData { cmd, value, .. } => match cmd {
                        0x02..=0x04 => true,
                        0x05 => value == STATIC[0],
                        0x06 => value == STATIC[1],
                        _ => false,
                    },
                    _ => false,
                }
        })
}

/// The places (`pci-01:00.0`) of the cards whose register `00` read something else:
/// none of them is asked again until the service starts again.
static LEFT_ALONE: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn left_alone() -> MutexGuard<'static, Vec<String>> {
    LEFT_ALONE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The note for such a card.
fn not_galax(name: &str) -> String {
    format!(
        "{name}: its lighting controller didn't identify itself; Candela leaves the card alone \
         until the service starts again"
    )
}

/// Reads the identity and what the card shows, and builds the device. `Err` is a
/// note for the user. Nothing is written.
pub(super) fn open(
    bus: &SharedBus,
    card: &'static Card,
    key: &str,
    location: &str,
) -> Result<CardLight, String> {
    if left_alone().iter().any(|place| place == key) {
        return Err(not_galax(card.name));
    }
    let addr = card.address;
    let link = Link::new(bus, addr, allowed, Duration::ZERO);
    let identity = link
        .read(register_reads(addr, &[IDENTITY]))
        .map_err(|e| unidentified(card.name, Some(&e)))?;
    tracing::info!("{} ({location}): register 00 {identity:02X?}", card.name);
    if !matches!(identity[..], [id] if IDS.contains(&id)) {
        left_alone().push(key.to_string());
        return Err(not_galax(card.name));
    }
    let state = link.read(register_reads(addr, &STATE)).map_err(|e| {
        format!(
            "{}: its lighting can't be read ({e}); left alone",
            card.name
        )
    })?;
    tracing::info!("{} ({location}): registers {state:02X?}", card.name);
    let identified = Identified {
        driver: super::DRIVER,
        maker: "Galax",
        name: card.name,
        key,
        location,
        firmware: None,
        zones: vec![ZoneInfo::new("Card", 1, ZoneLayout::Single)],
        output: STILL,
        clash: conflicts::galax_gpu_clash,
    };
    let lighting = ColourRegisters {
        addr,
        colour: COLOUR,
        mode: vec![(MODE[0], STATIC[0]), (MODE[1], STATIC[1])],
        before: Vec::new(),
    };
    let light = CardLight::new(identified, link, Box::new(lighting));
    Ok(match state[..] {
        [r, g, b, 0x00, 0x01] => light.found_showing(vec![Rgb::new(r, g, b)]),
        _ => light,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::Reply;
    use crate::card_light::register_writes;
    use crate::card_light::testing::{BLUE, RED, Registers};
    use crate::mock::MockBus;
    use candela_core::{Device, DeviceError, StillWear};

    fn registers(id: u8) -> Registers {
        let regs = Registers::default();
        // Breathing in a colour (0x04, 0x00).
        for (reg, value) in [(0x00, id), (0x01, 0x10), (0x02, 1), (0x03, 2), (0x04, 3), (0x05, 0x04), (0x06, 0x00)] {
            regs.set(reg, &[value]);
        }
        regs
    }

    fn rig(regs: &Registers, key: &str) -> (MockBus, Result<CardLight, String>) {
        let mock = MockBus::new("port");
        mock.attach(0x23, regs.clone());
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x23]).unwrap();
        let dev = open(&bus, &CARDS[2], key, "port");
        (mock, dev)
    }

    /// Golden packets 69 and 19.
    #[test]
    fn golden_packets() {
        for id in [0x27, 0x30] {
            let (mock, dev) = rig(&registers(id), "pci-k1:00.0");
            let mut dev = dev.unwrap();
            assert_eq!(
                mock.take_log(),
                register_reads(0x23, &[0x00, 0x02, 0x03, 0x04, 0x05, 0x06]),
                "opening reads"
            );
            assert_eq!(dev.info().id, "galax_gpu:pci-k1:00.0");
            assert_eq!(dev.capabilities().output, STILL);
            assert_eq!(dev.still_wear(), StillWear::MAY_STORE);
            dev.start().unwrap();
            assert_eq!(mock.take_log(), []);
            dev.write_frame(&[RED]).unwrap();
            assert_eq!(
                mock.take_log(),
                register_writes(0x23, &[(0x05, 0x00), (0x06, 0x01), (0x02, 0xFF), (0x03, 0x00), (0x04, 0x00)])
            );
            dev.write_frame(&[BLUE]).unwrap();
            assert_eq!(mock.take_log(), register_writes(0x23, &[(0x02, 0), (0x03, 0), (0x04, 0xFF)]));
            dev.stop().unwrap();
            assert_eq!(mock.take_log(), []);
        }
    }

    /// A card found in the static mode isn't told its own colour again.
    #[test]
    fn a_static_card_isnt_told_its_colour_again() {
        let regs = registers(0x30);
        regs.set(0x05, &[0x00]);
        regs.set(0x06, &[0x01]);
        let (mock, dev) = rig(&regs, "pci-k1:01.0");
        let mut dev = dev.unwrap();
        mock.take_log();
        dev.start().unwrap();
        dev.write_frame(&[Rgb::new(1, 2, 3)]).unwrap();
        assert_eq!(mock.take_log(), []);
        dev.write_frame(&[RED]).unwrap();
        assert_eq!(mock.take_log(), register_writes(0x23, &[(0x02, 0xFF), (0x03, 0), (0x04, 0)]));
    }

    /// Item 89: anything else in register 0x00, the old cards' 0x26 too, and the card
    /// is left alone, also when it is opened again; one read alone, never of 0x01.
    #[test]
    fn a_card_that_isnt_one_is_left_alone() {
        for (n, id) in [0x26, 0x00, 0xFF, 0x10, 0x28].into_iter().enumerate() {
            let key = format!("pci-k1:1{n}.0");
            let regs = registers(id);
            let (mock, dev) = rig(&regs, &key);
            assert_eq!(dev.err(), Some(not_galax(CARDS[2].name)), "{id:02X}");
            assert_eq!(mock.take_log(), register_reads(0x23, &[0x00]), "{id:02X}");
            // Even when it reads right now.
            regs.set(0x00, &[0x27]);
            let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x23]).unwrap();
            assert_eq!(open(&bus, &CARDS[2], &key, "port").err(), Some(not_galax(CARDS[2].name)));
            assert_eq!(mock.take_log(), []);
        }
        // A card that didn't answer is asked again next time.
        let mock = MockBus::new("port");
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x23]).unwrap();
        assert!(open(&bus, &CARDS[0], "pci-k1:20.0", "port").err().unwrap().ends_with("left alone"));
        mock.attach(0x23, registers(0x27));
        assert!(open(&bus, &CARDS[0], "pci-k1:20.0", "port").is_ok());
        // Another place is opened as before.
        assert!(rig(&registers(0x27), "pci-k1:21.0").1.is_ok());
    }

    /// Every register with every value: the colour, and the mode static only. Never
    /// 0x08, never another address.
    #[test]
    fn nothing_outside_the_allow_list_goes_out() {
        for cmd in 0..=0xFF {
            for value in 0..=0xFF {
                let op = register_writes(0x23, &[(cmd, value)]);
                let expected = match cmd {
                    0x02..=0x04 => true,
                    0x05 => value == 0x00,
                    0x06 => value == 0x01,
                    // 0x08 among them.
                    _ => false,
                };
                assert_eq!(allowed(0x23, &op), expected, "{cmd:02X} = {value:02X}");
            }
            let read = register_reads(0x23, &[cmd]);
            assert_eq!(allowed(0x23, &read), [0x00, 0x02, 0x03, 0x04, 0x05, 0x06].contains(&cmd), "read {cmd:02X}");
        }
        for addr in [0x32, 0x56, 0x50, 0x51, 0x49] {
            assert!(!allowed(addr, &register_reads(addr, &[0x00])), "{addr:02X}");
            assert!(!allowed(addr, &register_writes(addr, &[(0x02, 1)])), "{addr:02X}");
            assert!(!allowed(0x23, &register_writes(addr, &[(0x02, 1)])), "{addr:02X}");
        }
        for op in [
            Op::I2cWrite { addr: 0x23, data: vec![0x02, 1] },
            Op::WriteBlockData { addr: 0x23, cmd: 0x02, data: vec![1, 2, 3] },
            Op::WriteWordData { addr: 0x23, cmd: 0x05, value: 0x0100 },
            Op::ReadByte { addr: 0x23 },
        ] {
            assert!(!allowed(0x23, &[op]));
        }
        // And through the link, before the bus.
        let mock = MockBus::new("card");
        mock.attach(0x23, |_: &Op| Ok(Reply::Done));
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x23]).unwrap();
        let link = Link::new(&bus, 0x23, allowed, Duration::ZERO);
        let after_colour = register_writes(0x23, &[(0x02, 1), (0x03, 2), (0x04, 3), (0x08, 0x5A)]);
        assert!(matches!(link.run(after_colour), Err(DeviceError::Protocol(_))));
        assert!(mock.log().is_empty());
    }

    #[test]
    fn the_list_is_the_descriptions() {
        let rows: Vec<_> = CARDS.iter().map(|c| (c.device, c.subsystem)).collect();
        assert_eq!(
            rows,
            [
                (0x1E84, 0x139F),
                (0x2206, 0x1455),
                (0x2484, 0x146B),
                (0x1E04, 0x1323),
                (0x1E81, 0x13A1),
                (0x1E82, 0x12B0),
                (0x1F02, 0x12FE),
                (0x1F07, 0x12FF),
            ]
        );
        assert!(CARDS.iter().all(|c| (c.vendor, c.subsystem_vendor, c.address) == (0x10DE, 0x10DE, 0x23)));
    }
}
