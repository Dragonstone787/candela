//! EVGA's GeForce RTX 30 cards: up to four zones of one colour each. Also, since
//! wave 2, the older cards: GTX 10 ([`GTX_10`], E1), the high end GTX 10 ones with up
//! to three chips ([`GTX_10_HIGH_END`], E2) and RTX 20 ([`RTX_20`], E3).
//!
//! **Experimental and untested.** Built in Candela's clean-room process from the
//! protocols called E1 to E4 in `docs/protocols/gpu-lighting.md` alone.
//!
//! # Protocol
//!
//! The controller sits at 0x2D on the card's I²C port 1. Its registers take SMBus
//! blocks (register, count, data):
//!
//! - `B1` reads six bytes, the last two the firmware's version. That all six come
//!   back is the sources' identity, and the first thing asked.
//! - `C0` reads nine bytes after their count: the four zones' modes, their LED
//!   counts and a sync byte. The count and the LED counts are Candela's identity on
//!   top.
//! - `B2: C6 EB EA 15` lets lighting writes through; until the card has seen it,
//!   also after standby, it ignores them.
//! - `C1` to `C4: FF R G B` is a zone's static colour at full brightness.
//! - `C0: 01 01 01 01 FF FF FF FF 01` makes the zones static.
//!
//! A colour change is the changed zones' colours and nothing else, as the sources
//! send it. The first colours after the card was opened or started again (also after
//! standby), and after a failed write, are every zone's, the enable block and the
//! modes, in one sequence. At stop the modes and colours read when the card was
//! opened go back.
//!
//! The save (register `90`) and the write that changes the ARGB header's LED count
//! (`C0` with a count that isn't `FF`) don't exist here ([`allowed`]).
//!
//! # The older cards
//!
//! Each family is driven as its public driver drives it, and nothing more: E1 gets
//! live colours, as it loses them with its power; E2 and E3 get still colours, as
//! whether they keep them isn't known. E1 and E3 give no identity, so their PCI ids
//! and port 1 are all that is checked, and on Linux an E1 card's driver must be
//! NVIDIA's own too ([`needs_nvidias_driver`]). The four RTX 20 cards named Black are
//! listed and get nothing ([`drives`]).

use crate::bus::{Op, SharedBus};
use crate::card_light::{Card, CardLight, Identified, LIVE, Lighting, Link, unidentified};
use crate::conflicts;
use crate::pci::PciIds;
use candela_core::{Rgb, ZoneInfo, ZoneLayout};
use std::time::Duration;

mod gtx_10;
mod gtx_10_high_end;
mod rtx_20;

pub use gtx_10::CARDS as GTX_10;
pub use gtx_10_high_end::CARDS as GTX_10_HIGH_END;
pub use rtx_20::CARDS as RTX_20;

/// The lists of the older families, next to [`SUPPORTED`].
pub const OLDER: &[&[Card]] = &[GTX_10, GTX_10_HIGH_END, RTX_20];

/// Driver name, used in device ids and `disabled_drivers`.
pub const DRIVER: &str = "evga_gpu";

const NVIDIA: u16 = 0x10DE;
/// EVGA's PCI subsystem vendor id.
const EVGA: u16 = 0x3842;
const ADDRESS: u8 = 0x2D;

const MODES: u8 = 0xC0;
/// The first zone's static colour; the others' follow.
const COLOURS: u8 = 0xC1;
const ENABLE: u8 = 0xB2;
const VERSION: u8 = 0xB1;
const ENABLE_DATA: [u8; 4] = [0xC6, 0xEB, 0xEA, 0x15];

const ZONES: usize = 4;
const ZONE_NAMES: [&str; ZONES] = ["Front logo", "End plate logo", "Back logo", "ARGB header"];
const STATIC: u8 = 0x01;
/// The highest effect mode.
const LAST_MODE: u8 = 0x08;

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

/// The cards Candela drives (section 2).
#[rustfmt::skip]
pub const SUPPORTED: &[Card] = &[
    card(0x2203, 0x4981, "EVGA GeForce RTX 3090 Ti"),
    card(0x2203, 0x4983, "EVGA GeForce RTX 3090 Ti"),
    card(0x2203, 0x4985, "EVGA GeForce RTX 3090 Ti"),
    card(0x2203, 0x4988, "EVGA GeForce RTX 3090 Ti"),
    card(0x2204, 0x3387, "EVGA GeForce RTX 3090"),
    card(0x2204, 0x3971, "EVGA GeForce RTX 3090"),
    card(0x2204, 0x3973, "EVGA GeForce RTX 3090"),
    card(0x2204, 0x3975, "EVGA GeForce RTX 3090"),
    card(0x2204, 0x3978, "EVGA GeForce RTX 3090"),
    card(0x2204, 0x3979, "EVGA GeForce RTX 3090"),
    card(0x2204, 0x3982, "EVGA GeForce RTX 3090"),
    card(0x2204, 0x3987, "EVGA GeForce RTX 3090"),
    card(0x2204, 0x3988, "EVGA GeForce RTX 3090"),
    card(0x2204, 0x3989, "EVGA GeForce RTX 3090"),
    card(0x2204, 0x3998, "EVGA GeForce RTX 3090"),
    card(0x2204, 0x3999, "EVGA GeForce RTX 3090"),
    card(0x2206, 0x3881, "EVGA GeForce RTX 3080"),
    card(0x2206, 0x3883, "EVGA GeForce RTX 3080"),
    card(0x2206, 0x3885, "EVGA GeForce RTX 3080"),
    card(0x2206, 0x3888, "EVGA GeForce RTX 3080"),
    card(0x2206, 0x3889, "EVGA GeForce RTX 3080"),
    card(0x2206, 0x3895, "EVGA GeForce RTX 3080"),
    card(0x2206, 0x3897, "EVGA GeForce RTX 3080"),
    card(0x2206, 0x3898, "EVGA GeForce RTX 3080"),
    card(0x2206, 0x3899, "EVGA GeForce RTX 3080"),
    card(0x2208, 0x3953, "EVGA GeForce RTX 3080 Ti"),
    card(0x2208, 0x3955, "EVGA GeForce RTX 3080 Ti"),
    card(0x2208, 0x3958, "EVGA GeForce RTX 3080 Ti"),
    card(0x2208, 0x3959, "EVGA GeForce RTX 3080 Ti"),
    card(0x2208, 0x3967, "EVGA GeForce RTX 3080 Ti"),
    card(0x2208, 0x3968, "EVGA GeForce RTX 3080 Ti"),
    card(0x2208, 0x3969, "EVGA GeForce RTX 3080 Ti"),
    card(0x220A, 0x4865, "EVGA GeForce RTX 3080 12GB"),
    card(0x220A, 0x4877, "EVGA GeForce RTX 3080 12GB"),
    card(0x220A, 0x4878, "EVGA GeForce RTX 3080 12GB"),
    card(0x220A, 0x4879, "EVGA GeForce RTX 3080 12GB"),
    card(0x2216, 0x4297, "EVGA GeForce RTX 3080"),
    card(0x2216, 0x4881, "EVGA GeForce RTX 3080"),
    card(0x2216, 0x4883, "EVGA GeForce RTX 3080"),
    card(0x2216, 0x4885, "EVGA GeForce RTX 3080"),
    card(0x2216, 0x4888, "EVGA GeForce RTX 3080"),
    card(0x2216, 0x4897, "EVGA GeForce RTX 3080"),
    card(0x2216, 0x4898, "EVGA GeForce RTX 3080"),
    card(0x2482, 0x3485, "EVGA GeForce RTX 3070 Ti"),
    card(0x2482, 0x3497, "EVGA GeForce RTX 3070 Ti"),
    card(0x2482, 0x3783, "EVGA GeForce RTX 3070 Ti"),
    card(0x2482, 0x3785, "EVGA GeForce RTX 3070 Ti"),
    card(0x2482, 0x3797, "EVGA GeForce RTX 3070 Ti"),
    card(0x2484, 0x3751, "EVGA GeForce RTX 3070"),
    card(0x2484, 0x3753, "EVGA GeForce RTX 3070"),
    card(0x2484, 0x3755, "EVGA GeForce RTX 3070"),
    card(0x2484, 0x3767, "EVGA GeForce RTX 3070"),
    card(0x2486, 0x3665, "EVGA GeForce RTX 3060 Ti"),
    card(0x2486, 0x3667, "EVGA GeForce RTX 3060 Ti"),
    card(0x2488, 0x4455, "EVGA GeForce RTX 3070"),
    card(0x2488, 0x4467, "EVGA GeForce RTX 3070"),
    card(0x2488, 0x4755, "EVGA GeForce RTX 3070"),
    card(0x2488, 0x4767, "EVGA GeForce RTX 3070"),
    card(0x2489, 0x4567, "EVGA GeForce RTX 3060 Ti"),
    card(0x2489, 0x4667, "EVGA GeForce RTX 3060 Ti"),
];

/// Whether `ids` is an EVGA card, for the note naming cards that aren't in
/// [`SUPPORTED`] or [`OLDER`].
pub fn is_evga_card(ids: &PciIds) -> bool {
    ids.vendor == NVIDIA && ids.subsystem_vendor == EVGA
}

/// Whether Candela lights a card of its lists: all but the RTX 20 cards named Black.
pub fn drives(card: &Card) -> bool {
    !RTX_20.contains(card) || rtx_20::drives(card)
}

/// The only addresses on the card's port that its driver may reach: the three of an
/// E2 card, none on a card that gets nothing, else the card's own.
pub fn addresses(card: &Card) -> Vec<u8> {
    if GTX_10_HIGH_END.contains(card) {
        gtx_10_high_end::ADDRESSES.to_vec()
    } else if drives(card) {
        vec![card.address]
    } else {
        Vec::new()
    }
}

/// Whether the card is opened on Linux only while NVIDIA's own driver has it: the
/// GTX 10 cards of E1 (item 85).
pub fn needs_nvidias_driver(card: &Card) -> bool {
    gtx_10::needs_nvidias_driver(card)
}

fn read(addr: u8, cmd: u8, len: usize) -> Vec<Op> {
    vec![Op::ReadI2cBlock { addr, cmd, len }]
}

fn write(addr: u8, cmd: u8, data: &[u8]) -> Op {
    Op::WriteBlockData {
        addr,
        cmd,
        data: data.to_vec(),
    }
}

fn enable(addr: u8) -> Op {
    write(addr, ENABLE, &ENABLE_DATA)
}

fn colour(addr: u8, zone: usize, brightness: u8, c: Rgb) -> Op {
    write(addr, COLOURS + zone as u8, &[brightness, c.r, c.g, c.b])
}

/// Sets the zones' modes and leaves their LED counts as they are.
fn modes(addr: u8, [a, b, c, d]: [u8; ZONES], sync: u8) -> Op {
    write(addr, MODES, &[a, b, c, d, 0xFF, 0xFF, 0xFF, 0xFF, sync])
}

/// The allow-list. Every transfer is a command by itself; each must be a zone's
/// static colour, the enable block, the modes with no LED count, or one of the
/// three reads.
fn allowed(addr: u8, ops: &[Op]) -> bool {
    ops.iter().all(|op| {
        op.addr() == addr
            && match op {
                Op::ReadI2cBlock { cmd, len, .. } => match *cmd {
                    MODES => *len == 10,
                    VERSION => *len == 6,
                    cmd => (COLOURS..COLOURS + ZONES as u8).contains(&cmd) && *len == 5,
                },
                Op::WriteBlockData { cmd, data, .. } => match (*cmd, data.as_slice()) {
                    (ENABLE, data) => data == ENABLE_DATA,
                    (MODES, &[a, b, c, d, 0xFF, 0xFF, 0xFF, 0xFF, sync]) => {
                        sync <= 1 && [a, b, c, d].iter().all(|&m| m <= LAST_MODE)
                    }
                    (cmd, data) => {
                        (COLOURS..COLOURS + ZONES as u8).contains(&cmd) && data.len() == 4
                    }
                },
                _ => false,
            }
    })
}

/// What register `C0` answered: each zone's mode and whether it has LEDs, and the
/// sync byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct State {
    modes: [u8; ZONES],
    lit: [bool; ZONES],
    sync: u8,
}

impl State {
    /// `None` if this isn't such a controller's answer: ten bytes, the count of nine
    /// first, and LEDs in at least one zone.
    fn parse(answer: &[u8]) -> Option<Self> {
        let &[9, m0, m1, m2, m3, n0, n1, n2, n3, sync] = answer else {
            return None;
        };
        let counts = [n0, n1, n2, n3];
        let lit = counts.map(|n| n > 0);
        // 0xFF only means "leave as is" in a write.
        (lit.contains(&true) && !counts.contains(&0xFF)).then_some(Self {
            modes: [m0, m1, m2, m3],
            lit,
            sync,
        })
    }
}

struct Zones {
    addr: u8,
    /// The zones that have LEDs.
    zones: Vec<usize>,
    /// What puts back the lighting the card had when it was opened.
    before: Vec<Op>,
}

impl Lighting for Zones {
    fn begin(&self) -> Vec<Vec<Op>> {
        vec![vec![enable(self.addr)]]
    }

    /// With `shown` known only the changed zones' colours; else every zone's, the
    /// enable block and the modes, which make the zones static.
    fn show(&self, colours: &[Rgb], shown: Option<&[Rgb]>) -> Vec<Vec<Op>> {
        let mut ops: Vec<Op> = self
            .zones
            .iter()
            .zip(colours)
            .enumerate()
            .filter(|(led, (_, c))| shown.is_none_or(|s| s.get(*led) != Some(*c)))
            .map(|(_, (&zone, &c))| colour(self.addr, zone, 0xFF, c))
            .collect();
        if shown.is_none() {
            ops.push(enable(self.addr));
            ops.push(modes(self.addr, [STATIC; ZONES], 1));
        }
        if ops.is_empty() {
            return Vec::new();
        }
        vec![ops]
    }

    fn end(&self) -> Vec<Vec<Op>> {
        (!self.before.is_empty())
            .then(|| self.before.clone())
            .into_iter()
            .collect()
    }
}

/// The writes that put back what the card shows now; none if any of it can't be
/// read or isn't what the description says it can be.
fn read_before(link: &Link, state: State, zones: &[usize]) -> Vec<Op> {
    if state.modes.iter().any(|&m| m > LAST_MODE) || state.sync > 1 {
        return Vec::new();
    }
    let addr = link.addr;
    let mut ops = Vec::new();
    for &zone in zones {
        match link.read(read(addr, COLOURS + zone as u8, 5)).as_deref() {
            Ok(&[4, brightness, r, g, b]) => {
                ops.push(colour(addr, zone, brightness, Rgb::new(r, g, b)));
            }
            _ => return Vec::new(),
        }
    }
    ops.push(enable(addr));
    ops.push(modes(addr, state.modes, state.sync));
    ops
}

/// Reads the firmware's version and which zones the card has, and builds the
/// device. `Err` is a note for the user. Nothing is written; nothing more is read
/// unless all six bytes of the version came back. The older cards go to their own
/// families' code.
pub(crate) fn open(
    bus: &SharedBus,
    card: &'static Card,
    key: &str,
    location: &str,
) -> Result<CardLight, String> {
    if GTX_10.contains(card) {
        return gtx_10::open(bus, card, key, location);
    }
    if GTX_10_HIGH_END.contains(card) {
        return gtx_10_high_end::open(bus, card, key, location);
    }
    if RTX_20.contains(card) {
        return rtx_20::open(bus, card, key, location);
    }
    let addr = card.address;
    let link = Link::new(bus, addr, allowed, Duration::ZERO);
    let version = link
        .read(read(addr, VERSION, 6))
        .map_err(|e| unidentified(card.name, Some(&e)))?;
    let &[_, _, _, _, major, minor] = version.as_slice() else {
        tracing::info!("{} ({location}): version {version:02X?}, not six bytes", card.name);
        return Err(unidentified(card.name, None));
    };
    let firmware = Some(format!("1.{major}.{minor}"));
    let answer = link
        .read(read(addr, MODES, 10))
        .map_err(|e| unidentified(card.name, Some(&e)))?;
    tracing::info!("{} ({location}): zones {answer:02X?}", card.name);
    let state = State::parse(&answer).ok_or_else(|| unidentified(card.name, None))?;
    let zones: Vec<usize> = (0..ZONES).filter(|&z| state.lit[z]).collect();
    let before = read_before(&link, state, &zones);
    let identified = Identified {
        driver: DRIVER,
        maker: "EVGA",
        name: card.name,
        key,
        location,
        firmware,
        zones: zones
            .iter()
            .map(|&z| ZoneInfo::new(ZONE_NAMES[z], 1, ZoneLayout::Single))
            .collect(),
        output: LIVE,
        clash: conflicts::evga_gpu_clash,
    };
    let lighting = Zones {
        addr,
        zones,
        before,
    };
    Ok(CardLight::new(identified, link, Box::new(lighting)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::Reply;
    use crate::card_light::testing::Registers;
    use crate::mock::MockBus;
    use candela_core::{Device, DeviceError};

    const RED: Rgb = Rgb::new(0xFF, 0, 0);
    const BLUE: Rgb = Rgb::new(0, 0, 0xFF);

    /// Zones 0 and 1 with one LED each, breathing in step; a colour in each.
    fn registers() -> Registers {
        let regs = Registers::default();
        regs.set(0xC0, &[9, 2, 2, 2, 2, 1, 1, 0, 0, 1]);
        regs.set(0xB1, &[5, 0, 0, 0, 3, 17]);
        regs.set(0xC1, &[4, 0x80, 1, 2, 3]);
        regs.set(0xC2, &[4, 0x40, 4, 5, 6]);
        regs
    }

    fn rig(regs: &Registers) -> (MockBus, Result<CardLight, String>) {
        let mock = MockBus::new("port");
        mock.attach(0x2D, regs.clone());
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x2D]).unwrap();
        let dev = open(&bus, &SUPPORTED[0], "pci-01:00.0", "port");
        (mock, dev)
    }

    fn block(cmd: u8, data: &[u8]) -> Op {
        write(0x2D, cmd, data)
    }

    /// The bytes on the wire after the address: the description's blocks carry their
    /// count, which the bus adds.
    fn wire(op: &Op) -> Vec<u8> {
        let request = crate::nvapi::request(op).unwrap();
        assert!(!request.read);
        request.register.into_iter().chain(request.data).collect()
    }

    /// Golden packet 15.
    #[test]
    fn golden_packets() {
        let (mock, dev) = rig(&registers());
        let mut dev = dev.unwrap();
        assert!(mock.log().iter().all(|op| !op.is_write()), "opening reads");
        assert_eq!(dev.info().id, "evga_gpu:pci-01:00.0");
        assert_eq!(dev.info().firmware.as_deref(), Some("1.3.17"));
        let names: Vec<&str> = dev.zones().iter().map(|z| z.name.as_str()).collect();
        assert_eq!(names, ["Front logo", "End plate logo"]);
        mock.take_log();

        dev.start().unwrap();
        let enable = [0xB2, 0x04, 0xC6, 0xEB, 0xEA, 0x15];
        assert_eq!(
            mock.take_log().iter().map(wire).collect::<Vec<_>>(),
            [enable]
        );

        dev.write_frame(&[RED, RED]).unwrap();
        let modes = [0xC0, 0x09, 1, 1, 1, 1, 0xFF, 0xFF, 0xFF, 0xFF, 0x01];
        let sent: Vec<Vec<u8>> = mock.log().iter().map(wire).collect();
        assert_eq!(
            sent,
            [
                vec![0xC1, 0x04, 0xFF, 0xFF, 0x00, 0x00],
                vec![0xC2, 0x04, 0xFF, 0xFF, 0x00, 0x00],
                enable.to_vec(),
                modes.to_vec(),
            ]
        );
        assert_eq!(mock.holds().len(), 1, "one unbroken sequence");
        mock.take_log();

        // Only the changed zone's colour: since the third check (question 76) without
        // the enable block and the modes, which were the second and third block here.
        dev.write_frame(&[RED, BLUE]).unwrap();
        let sent: Vec<Vec<u8>> = mock.take_log().iter().map(wire).collect();
        assert_eq!(sent[0], [0xC2, 0x04, 0xFF, 0x00, 0x00, 0xFF]);
        assert_eq!(sent.len(), 1);
        dev.write_frame(&[RED, BLUE]).unwrap();
        assert!(mock.log().is_empty());

        // What the card showed before comes back.
        dev.stop().unwrap();
        assert_eq!(
            mock.take_log(),
            [
                block(0xC1, &[0x80, 1, 2, 3]),
                block(0xC2, &[0x40, 4, 5, 6]),
                block(0xB2, &ENABLE_DATA),
                block(0xC0, &[2, 2, 2, 2, 0xFF, 0xFF, 0xFF, 0xFF, 1]),
            ]
        );
        dev.stop().unwrap();
        assert!(mock.log().is_empty(), "once");
    }

    #[test]
    fn a_wrong_identity_leaves_the_card_alone() {
        for answer in [
            [0; 10],
            [0xFF; 10],
            // No LEDs anywhere, another count.
            [9, 1, 1, 1, 1, 0, 0, 0, 0, 1],
            [8, 1, 1, 1, 1, 1, 1, 0, 0, 1],
        ] {
            let regs = registers();
            regs.set(0xC0, &answer);
            let (mock, dev) = rig(&regs);
            let note = dev.err().unwrap();
            assert!(note.ends_with("left alone"), "{note}");
            // Since the third check (question 72) the version comes first.
            assert_eq!(
                mock.log(),
                [read(0x2D, 0xB1, 6), read(0x2D, 0xC0, 10)].concat()
            );
        }
        assert_eq!(State::parse(&[9, 1, 1]), None, "a short answer");
    }

    /// Question 72: unless all six bytes of 0xB1 come back, nothing more is read and
    /// nothing is written.
    #[test]
    fn nothing_goes_out_without_the_whole_version() {
        for answer in [None, Some(vec![]), Some(vec![5, 0, 0, 0, 3]), Some(vec![0; 7])] {
            let regs = registers();
            let mock = MockBus::new("port");
            mock.attach(0x2D, regs.clone());
            mock.set_hook(move |op| match op {
                Op::ReadI2cBlock { cmd: 0xB1, .. } => Some(match &answer {
                    Some(bytes) => Ok(Reply::Block(bytes.clone())),
                    None => Err(DeviceError::Io("no acknowledge".into())),
                }),
                _ => None,
            });
            let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x2D]).unwrap();
            let note = open(&bus, &SUPPORTED[0], "pci-01:00.0", "port").err().unwrap();
            assert!(note.contains("left alone"), "{note}");
            assert_eq!(mock.log(), read(0x2D, 0xB1, 6));
        }
        // Whole, it opens: the content isn't checked.
        let regs = registers();
        regs.set(0xB1, &[0; 6]);
        let (mock, dev) = rig(&regs);
        assert_eq!(dev.unwrap().info().firmware.as_deref(), Some("1.0.0"));
        assert_eq!(
            mock.log()[..2].to_vec(),
            [read(0x2D, 0xB1, 6), read(0x2D, 0xC0, 10)].concat()
        );
        assert!(mock.log().iter().all(|op| !op.is_write()));
    }

    /// Question 76: a colour change is the changed colours alone; the enable block and
    /// the modes go with the first colours after a start, when the zones become
    /// static.
    #[test]
    fn the_enable_block_and_the_modes_go_with_a_change_of_mode_only() {
        let (mock, dev) = rig(&registers());
        let mut dev = dev.unwrap();
        let modes = block(0xC0, &[1, 1, 1, 1, 0xFF, 0xFF, 0xFF, 0xFF, 1]);
        let colours = |a: Rgb, b: Rgb| {
            vec![
                block(0xC1, &[0xFF, a.r, a.g, a.b]),
                block(0xC2, &[0xFF, b.r, b.g, b.b]),
            ]
        };
        for _ in 0..2 {
            mock.take_log();
            dev.start().unwrap();
            assert_eq!(mock.take_log(), [enable(0x2D)], "once after the card was opened");
            dev.write_frame(&[RED, RED]).unwrap();
            let mut first = colours(RED, RED);
            first.extend([enable(0x2D), modes.clone()]);
            assert_eq!(mock.take_log(), first, "static from here");
            dev.write_frame(&[BLUE, BLUE]).unwrap();
            assert_eq!(mock.take_log(), colours(BLUE, BLUE));
            dev.write_frame(&[BLUE, RED]).unwrap();
            assert_eq!(mock.take_log(), [block(0xC2, &[0xFF, 0xFF, 0, 0])]);
            // Back to the card's own modes, and static again at the next start.
            dev.stop().unwrap();
            let own = block(0xC0, &[2, 2, 2, 2, 0xFF, 0xFF, 0xFF, 0xFF, 1]);
            assert!(mock.log().contains(&own));
        }
    }

    /// Without a readable state nothing is made up for the stop.
    #[test]
    fn an_unknown_state_isnt_put_back() {
        for (reg, value) in [
            (0xC0, vec![9, 9, 1, 1, 1, 1, 1, 0, 0, 1]),
            (0xC0, vec![9, 1, 1, 1, 1, 1, 1, 0, 0, 7]),
            (0xC2, vec![0; 5]),
        ] {
            let regs = registers();
            regs.set(reg, &value);
            let (mock, dev) = rig(&regs);
            let mut dev = dev.unwrap();
            dev.start().unwrap();
            dev.write_frame(&[RED; 2]).unwrap();
            mock.take_log();
            dev.stop().unwrap();
            assert!(mock.log().is_empty());
            assert!(dev.capabilities().notes[1].starts_with("Keeps"));
        }
    }

    /// After a failed write the enable block and every zone go out again.
    #[test]
    fn a_failed_write_is_followed_by_the_whole_state() {
        let (mock, dev) = rig(&registers());
        let mut dev = dev.unwrap();
        dev.start().unwrap();
        dev.write_frame(&[RED, RED]).unwrap();
        mock.set_hook(|_| Some(Err(DeviceError::Io("no acknowledge".into()))));
        assert!(dev.write_frame(&[RED, BLUE]).is_err());
        mock.clear_hook();
        mock.take_log();
        dev.write_frame(&[RED, BLUE]).unwrap();
        let log = mock.take_log();
        assert_eq!(log[0], enable(0x2D));
        assert_eq!(log.len(), 5);
    }

    #[test]
    fn nothing_outside_the_allow_list_goes_out() {
        let mock = MockBus::new("card");
        mock.attach(0x2D, |_: &Op| Ok(Reply::Done));
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x2D]).unwrap();
        let link = Link::new(&bus, 0x2D, allowed, Duration::ZERO);
        let refused = |op: Op| {
            assert!(link.run(vec![op.clone()]).is_err(), "{op:02X?}");
            // Nor after a good one.
            assert!(link.run(vec![enable(0x2D), op.clone()]).is_err());
            assert!(mock.log().is_empty(), "{op:02X?} reached the bus");
        };
        // The save, and the header's LED count.
        refused(block(0x90, &[0x9E, 0xEB, 0x00, 0x90]));
        for n in 0..0xFF {
            let ff = 0xFF;
            refused(block(0xC0, &[ff, ff, ff, ff, ff, ff, ff, n, ff]));
            refused(block(0xC0, &[1, 1, 1, 1, ff, ff, ff, n, 1]));
        }
        // Every other register, and the effect settings past the static colours.
        for cmd in (0..=0xFF).filter(|c| !(0xC1..=0xC4).contains(c)) {
            refused(block(cmd, &[0xFF, 1, 2, 3]));
            refused(block(cmd, &[0; 9]));
        }
        refused(block(0xC0, &[9, 1, 1, 1, 0xFF, 0xFF, 0xFF, 0xFF, 1]));
        refused(block(0xC1, &[0xFF, 1, 2, 3, 4]));
        refused(Op::WriteByteData {
            addr: 0x2D,
            cmd: 0xC1,
            value: 1,
        });
        refused(Op::I2cWrite {
            addr: 0x2D,
            data: vec![0xB2, 0x04, 0xC6, 0xEB, 0xEA, 0x15],
        });
        refused(Op::ReadByte { addr: 0x2D });
        refused(Op::WriteBlockData {
            addr: 0x2C,
            cmd: 0xB2,
            data: ENABLE_DATA.to_vec(),
        });
    }

    fn find_card(ids: &PciIds) -> Option<&'static Card> {
        SUPPORTED.iter().find(|c| c.is(ids))
    }

    #[test]
    fn the_list_is_the_descriptions() {
        assert_eq!(SUPPORTED.len(), 60);
        for (i, c) in SUPPORTED.iter().enumerate() {
            assert!(
                SUPPORTED[..i]
                    .iter()
                    .all(|o| (o.device, o.subsystem) != (c.device, c.subsystem))
            );
        }
        let ids = PciIds {
            vendor: 0x10DE,
            device: 0x2204,
            subsystem_vendor: 0x3842,
            subsystem_device: 0x3987,
        };
        assert_eq!(
            find_card(&ids).unwrap().name,
            "EVGA GeForce RTX 3090"
        );
        for other in [
            PciIds {
                vendor: 0x1002,
                ..ids
            },
            PciIds {
                subsystem_vendor: 0x1458,
                ..ids
            },
            PciIds {
                device: 0x2206,
                ..ids
            },
            PciIds {
                subsystem_device: 0x3986,
                ..ids
            },
        ] {
            assert_eq!(find_card(&other), None);
        }
    }
}
