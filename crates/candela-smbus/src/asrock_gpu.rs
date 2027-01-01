//! ASRock's Radeon RX 7900 and RX 9000 cards and its Arc B580 Steel Legend: up to
//! three channels of one colour each. On Linux only.
//!
//! **Experimental and untested.** Built in Candela's clean-room process from the
//! protocol called A1 in `docs/protocols/gpu-lighting.md` alone.
//!
//! # Protocol
//!
//! The controller sits at 0x36 on a Radeon card's OEM line, or on the Intel graphics
//! driver's I²C adapter. Every command is one 12-byte write:
//!
//! - `14 00 01` and zeros asks which channels the card has; 20 ms later a read of 32
//!   bytes gives them as bits in bytes 4 and 5: 3 the ARGB header, 6 the top side, 7
//!   the fan. That is the only identity the controller has, so Candela wants at least
//!   one of these three and no other bit.
//! - `10 00 channel 01 R G B 80 FF 00 1A 00` makes a channel static; 5 ms pause.
//!
//! The save (first byte `12`), the commands that change the channel settings or
//! belong to the firmware update (`15`, `20`, `A0` and up), the read-back `11`, the
//! packet for all channels (`01` at offset 9) and every other mode are kept off the
//! bus by [`allowed`]: nothing goes out that doesn't begin `10` or `14`. What the
//! card showed before can't be read, so it keeps the last colours when Candela
//! stops. Owners see the lights flash white for an instant at each colour packet, so
//! the card gets still colours unless the user turns on its "Moving effects" option
//! (then one change a second at most).
//!
//! The read is longer than AMD's Windows driver takes, so nothing is sent there.
//! A card whose switch hands its lights to the motherboard ("ARGB Link") may ignore
//! Candela.

use crate::bus::{Op, SharedBus};
use crate::card_light::{
    Card, CardLight, Identified, LIVE, Lighting, Link, too_long_on_windows, unidentified,
};
use crate::conflicts;
use crate::ene::AMD;
use crate::pci::PciIds;
use candela_core::{Rgb, ZoneInfo, ZoneLayout};
use std::time::Duration;

/// Driver name, used in device ids and `disabled_drivers`.
pub const DRIVER: &str = "asrock_gpu";

/// Intel's PCI vendor id.
pub const INTEL: u16 = 0x8086;
/// ASRock's PCI subsystem vendor id.
const ASROCK: u16 = 0x1849;
const ADDRESS: u8 = 0x36;

const PACKET: usize = 12;
const REPORT: usize = 32;
/// Between the question and the read of its answer.
const REPORT_WAIT: Duration = Duration::from_millis(20);
/// After a channel's colour.
const GAP: Duration = Duration::from_millis(5);

/// The channels, by the bit that says a card has them.
const CHANNELS: [(u8, &str); 3] = [(3, "ARGB header"), (6, "Top side"), (7, "Fan")];

const fn card(vendor: u16, device: u16, subsystem: u16, name: &'static str) -> Card {
    Card {
        name,
        vendor,
        device,
        subsystem_vendor: ASROCK,
        subsystem,
        address: ADDRESS,
    }
}

/// The cards Candela drives (section 2).
#[rustfmt::skip]
pub const SUPPORTED: &[Card] = &[
    card(AMD, 0x744C, 0x5302, "ASRock Radeon RX 7900 XTX"),
    card(AMD, 0x744C, 0x5304, "ASRock Radeon RX 7900 XTX"),
    card(AMD, 0x744C, 0x5305, "ASRock Radeon RX 7900 XTX"),
    card(AMD, 0x744C, 0x5308, "ASRock Radeon RX 7900 XT"),
    card(AMD, 0x7550, 0x5401, "ASRock Radeon RX 9070 XT"),
    card(AMD, 0x7550, 0x5403, "ASRock Radeon RX 9070 XT"),
    card(AMD, 0x7550, 0x5414, "ASRock Radeon RX 9070 XT"),
    card(AMD, 0x7590, 0x5407, "ASRock Radeon RX 9060 XT"),
    card(INTEL, 0xE20B, 0x6020, "ASRock Arc B580"),
];

/// Whether `ids` is an ASRock Radeon card, for the note naming cards that aren't in
/// [`SUPPORTED`].
pub fn is_asrock_card(ids: &PciIds) -> bool {
    ids.vendor == AMD && ids.subsystem_vendor == ASROCK
}

fn write(addr: u8, data: [u8; PACKET]) -> Op {
    Op::I2cWrite {
        addr,
        data: data.to_vec(),
    }
}

fn question(addr: u8) -> Op {
    write(addr, [0x14, 0x00, 0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0])
}

fn answer(addr: u8) -> Op {
    Op::I2cRead { addr, len: REPORT }
}

fn colour(addr: u8, channel: u8, c: Rgb) -> Op {
    write(
        addr,
        [
            0x10, 0x00, channel, 0x01, c.r, c.g, c.b, 0x80, 0xFF, 0x00, 0x1A, 0x00,
        ],
    )
}

/// The allow-list: the question, its answer, or one known channel's static colour.
fn allowed(addr: u8, ops: &[Op]) -> bool {
    let [op] = ops else {
        return false;
    };
    if *op == question(addr) || *op == answer(addr) {
        return true;
    }
    let Op::I2cWrite { data, .. } = op else {
        return false;
    };
    let &[_, _, channel, _, r, g, b, ..] = data.as_slice() else {
        return false;
    };
    CHANNELS.iter().any(|&(known, _)| known == channel)
        && *op == colour(addr, channel, Rgb::new(r, g, b))
}

/// The channels a report names, as places in [`CHANNELS`]; `None` if there are none,
/// or any Candela doesn't know.
fn channels(report: &[u8]) -> Option<Vec<usize>> {
    if report.len() != REPORT {
        return None;
    }
    let bits = u16::from_le_bytes([report[4], report[5]]);
    let has: Vec<usize> = (0..CHANNELS.len())
        .filter(|&i| bits & 1 << CHANNELS[i].0 != 0)
        .collect();
    (bits != 0 && bits.count_ones() as usize == has.len()).then_some(has)
}

struct Channels {
    addr: u8,
    /// The channels the card has.
    channels: Vec<u8>,
}

impl Lighting for Channels {
    /// Owners see the lights flash white at each colour packet.
    fn flashes(&self) -> bool {
        true
    }

    fn show(&self, colours: &[Rgb], shown: Option<&[Rgb]>) -> Vec<Vec<Op>> {
        self.channels
            .iter()
            .zip(colours)
            .enumerate()
            .filter(|(led, (_, c))| shown.is_none_or(|s| s.get(*led) != Some(*c)))
            .map(|(_, (&channel, &c))| vec![colour(self.addr, channel, c)])
            .collect()
    }
}

/// Asks the controller which channels it has and builds the device. `Err` is a note
/// for the user; the card then got nothing but the question.
pub(crate) fn open(
    bus: &SharedBus,
    card: &'static Card,
    key: &str,
    location: &str,
) -> Result<CardLight, String> {
    open_on(bus, card, key, location, cfg!(windows))
}

fn open_on(
    bus: &SharedBus,
    card: &'static Card,
    key: &str,
    location: &str,
    windows: bool,
) -> Result<CardLight, String> {
    if windows {
        return Err(too_long_on_windows(card.name));
    }
    let addr = card.address;
    let link = Link::new(bus, addr, allowed, GAP);
    let report = link
        .run(vec![question(addr)])
        .and_then(|_| {
            std::thread::sleep(REPORT_WAIT);
            link.read(vec![answer(addr)])
        })
        .map_err(|e| unidentified(card.name, Some(&e)))?;
    tracing::info!("{} ({location}): channels {report:02X?}", card.name);
    let has = channels(&report).ok_or_else(|| unidentified(card.name, None))?;
    let identified = Identified {
        driver: DRIVER,
        maker: "ASRock",
        name: card.name,
        key,
        location,
        firmware: None,
        zones: has
            .iter()
            .map(|&i| ZoneInfo::new(CHANNELS[i].1, 1, ZoneLayout::Single))
            .collect(),
        output: LIVE,
        clash: conflicts::asrock_gpu_clash,
    };
    let lighting = Channels {
        addr,
        channels: has.iter().map(|&i| CHANNELS[i].0).collect(),
    };
    Ok(CardLight::new(identified, link, Box::new(lighting)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::Reply;
    use crate::mock::MockBus;
    use candela_core::Device;
    use std::sync::{Arc, Mutex};
    use std::time::Instant;

    const RED: Rgb = Rgb::new(0xFF, 0, 0);

    fn report(low: u8, high: u8) -> Vec<u8> {
        let mut r = vec![0; 32];
        (r[4], r[5]) = (low, high);
        r
    }

    fn rig(report: Vec<u8>, windows: bool) -> (MockBus, Result<CardLight, String>) {
        let mock = MockBus::new("AMDGPU DM i2c OEM bus");
        mock.attach(0x36, move |op: &Op| {
            Ok(match op {
                Op::I2cRead { .. } => Reply::Block(report.clone()),
                _ => Reply::Done,
            })
        });
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x36]).unwrap();
        let dev = open_on(&bus, &SUPPORTED[0], "pci-03:00.0", "port", windows);
        (mock, dev)
    }

    fn packet(data: [u8; 12]) -> Op {
        write(0x36, data)
    }

    /// Golden packets 28 and 29.
    #[test]
    fn golden_packets() {
        let (mock, dev) = rig(report(0b1000_1000, 0), false);
        let mut dev = dev.unwrap();
        assert_eq!(
            mock.take_log(),
            [
                packet([0x14, 0, 0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
                Op::I2cRead {
                    addr: 0x36,
                    len: 32
                }
            ]
        );
        let names: Vec<&str> = dev.zones().iter().map(|z| z.name.as_str()).collect();
        assert_eq!(names, ["ARGB header", "Fan"]);
        dev.start().unwrap();
        assert!(mock.log().is_empty());
        dev.write_frame(&[Rgb::BLACK, RED]).unwrap();
        assert_eq!(
            mock.take_log(),
            [
                packet([0x10, 0, 0x03, 0x01, 0, 0, 0, 0x80, 0xFF, 0, 0x1A, 0]),
                packet([0x10, 0, 0x07, 0x01, 0xFF, 0, 0, 0x80, 0xFF, 0, 0x1A, 0]),
            ],
            "only the channels the card has"
        );
        dev.write_frame(&[RED, RED]).unwrap();
        assert_eq!(
            mock.take_log(),
            [colour(0x36, 3, RED)],
            "only the changed one"
        );
        dev.stop().unwrap();
        assert!(mock.log().is_empty());
    }

    /// It flashes white at each change: still colours, unless the user asks for
    /// moving effects, and then one change a second.
    #[test]
    fn the_card_stands_still_unless_moving_effects_are_asked_for() {
        use crate::card_light::{SLOW_LIVE, STILL};
        let (_mock, dev) = rig(report(0b1000_1000, 0), false);
        let mut dev = dev.unwrap();
        assert_eq!(dev.capabilities().output, STILL);
        assert!(dev.capabilities().notes.iter().any(|n| n.contains("flashes white")));
        assert!(dev.own_effects().is_empty());
        let option = &dev.options()[0];
        assert_eq!((option.key.as_str(), &option.value), ("moving_effects", &serde_json::json!(false)));
        dev.set_option("moving_effects", &serde_json::json!(true)).unwrap();
        assert_eq!(dev.capabilities().output, SLOW_LIVE);
        assert_eq!(SLOW_LIVE.max_fps(), Some(1.0));
        dev.set_option("moving_effects", &serde_json::json!(false)).unwrap();
        assert_eq!(dev.capabilities().output, STILL);
        assert!(dev.set_option("other", &serde_json::json!(true)).is_err());
    }

    /// 20 ms before the answer is read, 5 ms between channels.
    #[test]
    fn the_controller_gets_its_pauses() {
        let mock = MockBus::new("card");
        let times: Arc<Mutex<Vec<Instant>>> = Arc::default();
        let log = Arc::clone(&times);
        mock.attach(0x36, move |op: &Op| {
            log.lock().unwrap().push(Instant::now());
            Ok(match op {
                Op::I2cRead { .. } => Reply::Block(report(0b1100_1000, 0)),
                _ => Reply::Done,
            })
        });
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x36]).unwrap();
        let mut dev = open_on(&bus, &SUPPORTED[0], "k", "port", false).unwrap();
        dev.start().unwrap();
        dev.write_frame(&[RED; 3]).unwrap();
        let t = times.lock().unwrap();
        assert_eq!(t.len(), 5);
        assert!(t[1] - t[0] >= Duration::from_millis(20));
        assert!(t[3] - t[2] >= GAP && t[4] - t[3] >= GAP);
    }

    #[test]
    fn a_wrong_report_leaves_the_card_alone() {
        for wrong in [
            report(0, 0),
            vec![0xFF; 32],
            // A channel nobody described, with and without a known one.
            report(0b0001_0000, 0),
            report(0b1000_0000, 1),
            vec![0; 6],
        ] {
            let (mock, dev) = rig(wrong, false);
            assert!(dev.err().unwrap().ends_with("left alone"));
            assert_eq!(mock.log(), [question(0x36), answer(0x36)]);
        }
    }

    #[test]
    fn nothing_is_sent_on_windows() {
        let (mock, dev) = rig(report(0b1000_1000, 0), true);
        assert!(dev.err().unwrap().contains("Linux only"));
        assert!(mock.log().is_empty());
        assert!(crate::adl::request(&answer(0x36)).is_err(), "AMD's limit");
    }

    #[test]
    fn nothing_outside_the_allow_list_goes_out() {
        let good = [0x10, 0, 0x07, 0x01, 1, 2, 3, 0x80, 0xFF, 0, 0x1A, 0];
        assert!(allowed(0x36, &[packet(good)]));
        for at in (0..12).filter(|at| !(4..7).contains(at)) {
            for value in 0..=0xFF {
                let mut data = good;
                data[at] = value;
                let known = value == good[at] || (at == 2 && [3, 6].contains(&value));
                assert_eq!(allowed(0x36, &[packet(data)]), known, "{data:02X?}");
            }
        }
        for op in [
            // The save, and the LED-count report nobody can read.
            packet([0x12, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
            packet([0x14, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
            Op::I2cWrite {
                addr: 0x36,
                data: good[..11].to_vec(),
            },
            Op::I2cWrite {
                addr: 0x37,
                data: good.to_vec(),
            },
            Op::I2cRead { addr: 0x36, len: 6 },
            Op::WriteByteData {
                addr: 0x36,
                cmd: 0x12,
                value: 0,
            },
        ] {
            assert!(!allowed(0x36, &[op]));
        }
        assert!(!allowed(0x36, &[packet(good), packet(good)]));
    }

    /// Section 11 (third check): the settings and update commands (first byte 0x15,
    /// 0x20, 0xA0 and above), the read-back 0x11 nobody sends, and the colour packet
    /// for all channels (0x01 at offset 9) never reach the bus. Nothing goes to 0x36
    /// that doesn't begin 0x10 or 0x14.
    #[test]
    fn the_settings_update_and_all_channel_commands_stay_in() {
        let mock = MockBus::new("card");
        mock.attach(0x36, |_: &Op| Ok(Reply::Done));
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x36]).unwrap();
        let link = Link::new(&bus, 0x36, allowed, Duration::ZERO);
        let refused = |data: Vec<u8>| {
            let op = Op::I2cWrite { addr: 0x36, data };
            assert!(link.run(vec![op.clone()]).is_err(), "{op:02X?}");
            assert!(mock.log().is_empty(), "{op:02X?} reached the bus");
        };
        let good = [0x10, 0, 0x07, 0x01, 1, 2, 3, 0x80, 0xFF, 0, 0x1A, 0];
        let named = [0x11, 0x15, 0x20].into_iter().chain(0xA0..=0xFF);
        for first in named {
            for shape in [good, [first, 0, 0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0], [0; 12]] {
                let mut data = shape;
                data[0] = first;
                for len in [1, 3, 12, 16, 32] {
                    let mut data = data.to_vec();
                    data.resize(len, 0);
                    refused(data);
                }
            }
        }
        for first in (0..=0xFF).filter(|b| ![0x10, 0x14].contains(b)) {
            let mut data = good;
            data[0] = first;
            refused(data.to_vec());
        }
        // For all channels, on each channel Candela knows.
        for channel in [3, 6, 7] {
            let mut data = good;
            data[2] = channel;
            data[9] = 0x01;
            refused(data.to_vec());
            data[9] = 0x00;
            link.run(vec![packet(data)]).unwrap();
            mock.take_log();
        }
    }

    fn find_card(ids: &PciIds) -> Option<&'static Card> {
        SUPPORTED.iter().find(|c| c.is(ids))
    }

    #[test]
    fn the_list_is_the_descriptions() {
        assert_eq!(SUPPORTED.len(), 9);
        let intel: Vec<_> = SUPPORTED.iter().filter(|c| c.vendor == INTEL).collect();
        assert_eq!(intel.len(), 1);
        assert_eq!((intel[0].device, intel[0].subsystem), (0xE20B, 0x6020));
        let ids = PciIds {
            vendor: AMD,
            device: 0x7550,
            subsystem_vendor: ASROCK,
            subsystem_device: 0x5403,
        };
        assert_eq!(
            find_card(&ids).unwrap().name,
            "ASRock Radeon RX 9070 XT"
        );
        assert_eq!(
            find_card(&PciIds {
                device: 0x7590,
                ..ids
            }),
            None
        );
        assert_eq!(
            find_card(&PciIds {
                vendor: INTEL,
                ..ids
            }),
            None
        );
    }
}
