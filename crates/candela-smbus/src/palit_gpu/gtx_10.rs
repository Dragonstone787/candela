//! P1: Palit's and Gainward's GeForce GTX 10 cards (wave 2, item 88), one colour for
//! the whole card.
//!
//! One-byte registers at 0x08 on the card's I²C port 1 (`docs/protocols/gpu-lighting.md`,
//! section 4): `03` to `05` red, green and blue, then `06: FF` after every colour,
//! which is all that register ever gets. Registers `07` to `0B` hold the text PALIT: a
//! card whose registers give other bytes is left alone after those five reads until
//! the service starts again, not even asked again (as K1's card is); one that doesn't
//! answer them is asked again at the next search. Nothing ever probes it with a quick
//! write.
//!
//! The colour goes out as four single writes, as the public driver sends it, not as
//! the maker's block. Whether the card keeps it isn't known, so it gets still colours.
//! Five of the seven ids are the GPU's own, twice: there the text alone says whose
//! controller it is.

use super::{GAINWARD, NVIDIA};
use crate::bus::{Op, SharedBus};
use crate::card_light::{
    Card, CardLight, Identified, Lighting, Link, STILL, register_reads, register_writes,
    unidentified,
};
use crate::conflicts;
use candela_core::{Rgb, ZoneInfo, ZoneLayout};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

const ADDRESS: u8 = 0x08;
const COLOUR: [u8; 3] = [0x03, 0x04, 0x05];
const CONTROL: u8 = 0x06;
/// What the public driver writes to [`CONTROL`] after the colour; Gainward's own
/// program puts other values there to hand the lights to another program.
const CONTROL_VALUE: u8 = 0xFF;
/// Where the text is.
const TEXT: [u8; 5] = [0x07, 0x08, 0x09, 0x0A, 0x0B];

/// The text of golden packet 66.
const PALIT: &[u8] = b"PALIT";

/// A card of the list; the subsystem is the GPU's own id on all of them.
const fn card(device: u16, subsystem_vendor: u16, name: &'static str) -> Card {
    Card {
        name,
        vendor: NVIDIA,
        device,
        subsystem_vendor,
        subsystem: device,
        address: ADDRESS,
    }
}

/// The cards of P1 (section 2).
#[rustfmt::skip]
pub const CARDS: &[Card] = &[
    card(0x1B06, GAINWARD, "Gainward GeForce GTX 1080 Ti"),
    card(0x1B80, GAINWARD, "Gainward GeForce GTX 1080"),
    card(0x1B06, NVIDIA, "GeForce GTX 1080 Ti (Palit)"),
    card(0x1B80, NVIDIA, "GeForce GTX 1080 (Palit)"),
    card(0x1B81, NVIDIA, "GeForce GTX 1070 (Palit)"),
    card(0x1B82, NVIDIA, "GeForce GTX 1070 Ti (Palit)"),
    card(0x1C03, NVIDIA, "GeForce GTX 1060 6GB (Palit)"),
];

/// One colour, as golden packet 67 has it.
fn colour(addr: u8, c: Rgb) -> Vec<Op> {
    let [r, g, b] = COLOUR;
    register_writes(addr, &[(r, c.r), (g, c.g), (b, c.b), (CONTROL, CONTROL_VALUE)])
}

/// The allow-list, at 0x08 only: the reads of the text and of the colour, and the
/// colour with any value, each as one whole sequence.
fn allowed(addr: u8, ops: &[Op]) -> bool {
    let value = |at: usize| match ops.get(at) {
        Some(&Op::WriteByteData { value, .. }) => value,
        _ => 0,
    };
    addr == ADDRESS
        && [
            register_reads(addr, &TEXT),
            register_reads(addr, &COLOUR),
            colour(addr, Rgb::new(value(0), value(1), value(2))),
        ]
        .iter()
        .any(|command| command[..] == *ops)
}

struct OneColour {
    addr: u8,
}

impl Lighting for OneColour {
    fn show(&self, colours: &[Rgb], _shown: Option<&[Rgb]>) -> Vec<Vec<Op>> {
        colours.iter().map(|&c| colour(self.addr, c)).collect()
    }
}

/// The places (`pci-01:00.0`) of the cards whose registers `07` to `0B` gave bytes
/// that aren't PALIT: none of them is asked again until the service starts again.
static LEFT_ALONE: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn left_alone() -> MutexGuard<'static, Vec<String>> {
    LEFT_ALONE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The note for such a card.
fn not_palit(name: &str) -> String {
    format!(
        "{name}: its lighting controller didn't identify itself; Candela leaves the card alone \
         until the service starts again"
    )
}

/// Reads the text and the colour, and builds the device. `Err` is a note for the
/// user. Nothing is written.
pub(super) fn open(
    bus: &SharedBus,
    card: &'static Card,
    key: &str,
    location: &str,
) -> Result<CardLight, String> {
    if left_alone().iter().any(|place| place == key) {
        return Err(not_palit(card.name));
    }
    let addr = card.address;
    let link = Link::new(bus, addr, allowed, Duration::ZERO);
    let text = link
        .read(register_reads(addr, &TEXT))
        .map_err(|e| unidentified(card.name, Some(&e)))?;
    tracing::info!("{} ({location}): text {text:02X?}", card.name);
    if text != PALIT {
        left_alone().push(key.to_string());
        return Err(not_palit(card.name));
    }
    // Only for the log: what the card plays isn't known from them, so the first
    // colour goes out whatever they hold.
    let shown = link.read(register_reads(addr, &COLOUR)).map_err(|e| {
        format!(
            "{}: its lighting can't be read ({e}); left alone",
            card.name
        )
    })?;
    tracing::info!("{} ({location}): colour {shown:02X?}", card.name);
    let identified = Identified {
        driver: super::DRIVER,
        maker: if card.subsystem_vendor == GAINWARD { "Gainward" } else { "Palit" },
        name: card.name,
        key,
        location,
        firmware: None,
        zones: vec![ZoneInfo::new("Card", 1, ZoneLayout::Single)],
        output: STILL,
        clash: conflicts::palit_gpu_clash,
    };
    Ok(CardLight::new(identified, link, Box::new(OneColour { addr })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::Reply;
    use crate::card_light::testing::{BLUE, RED, Registers};
    use crate::mock::MockBus;
    use crate::pci::PciIds;
    use candela_core::{Device, DeviceError, StillWear};

    fn registers(text: &[u8]) -> Registers {
        let regs = Registers::default();
        for (&reg, &letter) in TEXT.iter().zip(text) {
            regs.set(reg, &[letter]);
        }
        // Both public dumps: 2.1 after the text.
        for (reg, value) in [(0x0C, 0x32), (0x0D, 0x2E), (0x0E, 0x31), (0x06, 0xFF)] {
            regs.set(reg, &[value]);
        }
        regs
    }

    fn rig(card: &'static Card, regs: &Registers) -> (MockBus, Result<CardLight, String>) {
        let mock = MockBus::new("port");
        mock.attach(0x08, regs.clone());
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x08]).unwrap();
        let dev = open(&bus, card, "pci-01:00.0", "port");
        (mock, dev)
    }

    /// Golden packets 66 and 67.
    #[test]
    fn golden_packets() {
        for card in CARDS {
            let (mock, dev) = rig(card, &registers(b"PALIT"));
            let mut dev = dev.unwrap();
            assert_eq!(
                mock.take_log(),
                register_reads(0x08, &[0x07, 0x08, 0x09, 0x0A, 0x0B, 0x03, 0x04, 0x05]),
                "opening reads"
            );
            assert_eq!(dev.info().id, "palit_gpu:pci-01:00.0");
            assert_eq!(dev.capabilities().output, STILL);
            assert_eq!(dev.still_wear(), StillWear::MAY_STORE);
            dev.start().unwrap();
            assert_eq!(mock.take_log(), []);
            dev.write_frame(&[RED]).unwrap();
            assert_eq!(
                mock.holds(),
                [register_writes(0x08, &[(0x03, 0xFF), (0x04, 0x00), (0x05, 0x00), (0x06, 0xFF)])]
            );
            mock.take_log();
            dev.write_frame(&[RED]).unwrap();
            assert_eq!(mock.take_log(), []);
            dev.write_frame(&[BLUE]).unwrap();
            assert_eq!(mock.take_log(), colour(0x08, BLUE));
            dev.stop().unwrap();
            assert_eq!(mock.take_log(), []);
        }
    }

    /// Item 88: without the whole text the card gets nothing but the five reads, and
    /// at a later search for devices nothing at all, not even the reads (as K1's card).
    /// One that didn't answer is asked again.
    #[test]
    fn a_card_without_the_text_is_left_alone() {
        let texts = [&b"PALIX"[..], b"palit", b"\0\0\0\0\0", b"\xFF\xFF\xFF\xFF\xFF", b"PALI"];
        for (n, text) in texts.into_iter().enumerate() {
            let key = format!("pci-p1:0{n}.0");
            let mock = MockBus::new("port");
            mock.attach(0x08, registers(text));
            let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x08]).unwrap();
            let note = open(&bus, &CARDS[3], &key, "port").err().unwrap();
            assert_eq!(note, not_palit(CARDS[3].name));
            assert_eq!(mock.take_log(), register_reads(0x08, &TEXT), "{text:02X?}");
            // Even with the text there now.
            mock.attach(0x08, registers(b"PALIT"));
            assert_eq!(open(&bus, &CARDS[3], &key, "port").err(), Some(not_palit(CARDS[3].name)));
            assert_eq!(mock.log(), [], "{text:02X?}");
        }
        // Nothing there at all: asked again, and lit once it answers.
        let mock = MockBus::new("port");
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x08]).unwrap();
        let key = "pci-p1:09.0";
        assert!(open(&bus, &CARDS[0], key, "port").is_err());
        assert!(mock.log().iter().all(|op| !op.is_write()));
        mock.attach(0x08, registers(b"PALIT"));
        assert!(open(&bus, &CARDS[0], key, "port").is_ok());
    }

    /// Only the reads and the four writes of golden packet 67 with any colour pass:
    /// not one of them alone, 0x06 with no other value, not the maker's block, no
    /// quick write.
    #[test]
    fn nothing_outside_the_allow_list_goes_out() {
        for c in [RED, BLUE, Rgb::BLACK, Rgb::new(1, 2, 3)] {
            assert!(allowed(0x08, &colour(0x08, c)));
            assert!(!allowed(0x49, &colour(0x49, c)), "another address");
        }
        for cmd in 0..=0xFF {
            for value in 0..=0xFF {
                let one = register_writes(0x08, &[(cmd, value)]);
                assert!(!allowed(0x08, &one), "{cmd:02X} = {value:02X}");
            }
            assert!(!allowed(0x08, &register_reads(0x08, &[cmd])), "read {cmd:02X} alone");
        }
        for control in (0..=0xFF).filter(|&v| v != 0xFF) {
            let other = register_writes(0x08, &[(0x03, 0xFF), (0x04, 0), (0x05, 0), (0x06, control)]);
            assert!(!allowed(0x08, &other), "06 = {control:02X}");
        }
        for fourth in [0xFF, 0xFD] {
            let block = Op::WriteBlockData { addr: 0x08, cmd: 0x03, data: vec![0xFF, 0, 0, fourth] };
            assert!(!allowed(0x08, &[block]));
            let plain = Op::I2cWrite { addr: 0x08, data: vec![0x03, 0xFF, 0, 0, fourth] };
            assert!(!allowed(0x08, &[plain]));
        }
        assert!(!allowed(0x08, &[Op::I2cWrite { addr: 0x08, data: vec![] }]), "a quick write");
        assert!(!allowed(0x08, &[Op::ReadByte { addr: 0x08 }]));
        assert!(allowed(0x08, &register_reads(0x08, &TEXT)));
        assert!(allowed(0x08, &register_reads(0x08, &COLOUR)));
        // And through the link, before the bus.
        let mock = MockBus::new("card");
        mock.attach(0x08, |_: &Op| Ok(Reply::Done));
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x08]).unwrap();
        let link = Link::new(&bus, 0x08, allowed, Duration::ZERO);
        let other = register_writes(0x08, &[(0x03, 0xFF), (0x04, 0), (0x05, 0), (0x06, 0xFD)]);
        assert!(matches!(link.run(other), Err(DeviceError::Protocol(_))));
        assert!(mock.log().is_empty());
    }

    #[test]
    fn the_list_is_the_descriptions() {
        let rows: Vec<_> = CARDS.iter().map(|c| (c.device, c.subsystem_vendor, c.subsystem)).collect();
        assert_eq!(
            rows,
            [
                (0x1B06, 0x10B0, 0x1B06),
                (0x1B80, 0x10B0, 0x1B80),
                (0x1B06, 0x10DE, 0x1B06),
                (0x1B80, 0x10DE, 0x1B80),
                (0x1B81, 0x10DE, 0x1B81),
                (0x1B82, 0x10DE, 0x1B82),
                (0x1C03, 0x10DE, 0x1C03),
            ]
        );
        assert!(CARDS.iter().all(|c| (c.vendor, c.address) == (0x10DE, 0x08)));
        let gainward = PciIds {
            vendor: 0x10DE,
            device: 0x1B80,
            subsystem_vendor: 0x10B0,
            subsystem_device: 0x1B80,
        };
        assert_eq!(CARDS.iter().find(|c| c.is(&gainward)).map(|c| c.name), Some("Gainward GeForce GTX 1080"));
    }
}
