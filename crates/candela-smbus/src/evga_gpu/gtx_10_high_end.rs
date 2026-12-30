//! E2: EVGA's high end GeForce GTX 10 cards (wave 2, item 87), with up to three
//! lighting chips of one colour each.
//!
//! One-byte registers on the card's I²C port 1 (`docs/protocols/gpu-lighting.md`,
//! section 4), each chip at an address of its own ([`PARTS`]):
//!
//! | Address | Part | Colour | Ready | Done |
//! |---|---|---|---|---|
//! | 0x4A | nameplate | `09` to `0B` | `03` | `00` |
//! | 0x2A | backplate | `30` to `32` | `E9` | `E0` |
//! | 0x4F | backplate | `30` to `32` | `03` | `00` |
//!
//! `0C` is the mode (`01` static), written once before the first colour. A colour is
//! section 7's exchange: `0E: E5, E9`, then `0E` read, which must be the chip's ready
//! value; the colour, `0E: E0`, then `0E` read, which must be its done value. It goes
//! out in one hold of the port as a [`Checked`] sequence, which stops at an answer it
//! doesn't expect: after a wrong ready value the colour doesn't go out. A chip that
//! gives another answer is given up until the service starts again (the lead's
//! decision); the card's other chips go on, and the device's notes name the chip.
//!
//! Before anything else register `04` is read at each address, up to three times, as
//! the public detector does (item 87): only a chip that reads `1F` or `91` there is
//! used. One that answered all three times with another value is left alone until the
//! service starts again, as K1's card is: not even asked again. Registers `21` and
//! `22`, which a source tried as a save, aren't in [`allowed`]. Whether a card keeps
//! what it is told isn't known, so it gets still colours. Its state isn't read at open:
//! section 10 lists the registers, but doesn't name them as reads of the public driver.

use super::{EVGA, NVIDIA};
use crate::bus::{Checked, CheckedReplies, Op, Reply, SharedBus, Step};
use crate::card_light::{
    Card, CardLight, Identified, Lighting, Link, STILL, register_reads, register_writes,
    unidentified,
};
use crate::conflicts;
use candela_core::{DeviceError, DeviceResult, Rgb, ZoneInfo, ZoneLayout};
use std::cell::Cell;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// Where the chips are: every card of [`CARDS`] may reach these, and nothing else.
pub(super) const ADDRESSES: [u8; 3] = [0x4A, 0x2A, 0x4F];

/// A lighting chip of the card.
#[derive(Debug)]
struct Part {
    addr: u8,
    name: &'static str,
    colour: [u8; 3],
    ready: u8,
    done: u8,
}

/// The three chips such a card may have, in the order they are asked (section 4).
static PARTS: [Part; 3] = [
    Part {
        addr: ADDRESSES[0],
        name: "Nameplate",
        colour: [0x09, 0x0A, 0x0B],
        ready: 0x03,
        done: 0x00,
    },
    Part {
        addr: ADDRESSES[1],
        name: "Backplate",
        colour: [0x30, 0x31, 0x32],
        ready: 0xE9,
        done: 0xE0,
    },
    Part {
        addr: ADDRESSES[2],
        name: "Backplate",
        colour: [0x30, 0x31, 0x32],
        ready: 0x03,
        done: 0x00,
    },
];

const IDENTITY: u8 = 0x04;
/// What register `04` of such a chip reads.
const IDS: [u8; 2] = [0x1F, 0x91];
/// How often it is asked at most.
const TRIES: usize = 3;
const MODE: u8 = 0x0C;
const STATIC: u8 = 0x01;
const HANDSHAKE: u8 = 0x0E;

const fn card(device: u16, subsystem: u16, name: &'static str) -> Card {
    Card {
        name,
        vendor: NVIDIA,
        device,
        subsystem_vendor: EVGA,
        subsystem,
        address: ADDRESSES[0],
    }
}

/// The cards of E2 (section 2). The address is the nameplate's; every card is asked
/// at all three.
#[rustfmt::skip]
pub const CARDS: &[Card] = &[
    card(0x1B06, 0x6593, "EVGA GeForce GTX 1080 Ti"),
    card(0x1B06, 0x6696, "EVGA GeForce GTX 1080 Ti"),
    card(0x1B06, 0x6698, "EVGA GeForce GTX 1080 Ti"),
    card(0x1B06, 0x6798, "EVGA GeForce GTX 1080 Ti"),
    card(0x1B80, 0x6684, "EVGA GeForce GTX 1080"),
    card(0x1B80, 0x6686, "EVGA GeForce GTX 1080"),
    card(0x1B80, 0x6687, "EVGA GeForce GTX 1080"),
    card(0x1B81, 0x6676, "EVGA GeForce GTX 1070"),
];

fn part(addr: u8) -> Option<&'static Part> {
    PARTS.iter().find(|p| p.addr == addr)
}

fn identity(addr: u8) -> Vec<Op> {
    register_reads(addr, &[IDENTITY])
}

fn mode(addr: u8) -> Vec<Op> {
    register_writes(addr, &[(MODE, STATIC)])
}

/// The exchange's first half: what makes the chip ready, and the question whether
/// it is.
fn ready(addr: u8) -> Vec<Op> {
    let mut ops = register_writes(addr, &[(HANDSHAKE, 0xE5), (HANDSHAKE, 0xE9)]);
    ops.extend(register_reads(addr, &[HANDSHAKE]));
    ops
}

/// Its second half: the colour, the end, and the question whether the chip took it.
fn colour(part: &Part, c: Rgb) -> Vec<Op> {
    let [r, g, b] = part.colour;
    let mut ops = register_writes(part.addr, &[(r, c.r), (g, c.g), (b, c.b), (HANDSHAKE, 0xE0)]);
    ops.extend(register_reads(part.addr, &[HANDSHAKE]));
    ops
}

/// The whole exchange for a colour (section 7, golden packet 13).
fn exchange(part: &Part, c: Rgb) -> Vec<Op> {
    [ready(part.addr), colour(part, c)].concat()
}

/// The exchange as it goes out: the ready value expected after its first half, the
/// done value at its end.
fn checked(part: &Part, ops: &[Op]) -> Checked {
    let answers = [(ready(part.addr).len() - 1, part.ready), (ops.len() - 1, part.done)];
    let steps = ops
        .iter()
        .enumerate()
        .map(|(n, op)| match answers.iter().find(|&&(at, _)| at == n) {
            Some(&(_, value)) => Step::expecting(op.clone(), vec![Reply::Byte(value)]),
            None => Step::plain(op.clone()),
        })
        .collect();
    Checked { steps, tail: Vec::new() }
}

/// The allow-list: at one of the three addresses, the identity read, the mode, or
/// the whole exchange with any colour, each as one whole sequence.
fn allowed(addr: u8, ops: &[Op]) -> bool {
    let Some(part) = part(addr) else {
        return false;
    };
    let value = |at: usize| match ops.get(at) {
        Some(&Op::WriteByteData { value, .. }) => value,
        _ => 0,
    };
    let at = ready(addr).len();
    [
        identity(addr),
        mode(addr),
        exchange(part, Rgb::new(value(at), value(at + 1), value(at + 2))),
    ]
    .iter()
    .any(|command| command[..] == *ops)
}

/// The chips (`key@address`) that gave a wrong answer, to the identity read or in
/// the exchange: none of them gets anything until the service starts again.
static GIVEN_UP: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn given_up() -> MutexGuard<'static, Vec<String>> {
    GIVEN_UP.lock().unwrap_or_else(PoisonError::into_inner)
}

fn place(key: &str, addr: u8) -> String {
    format!("{key}@{addr:02X}")
}

/// The note for a card whose chips are all given up.
fn not_answering(name: &str) -> String {
    format!(
        "{name}: a lighting chip of the card didn't answer as it should; Candela leaves it \
         alone until the service starts again"
    )
}

/// The error of the frame that gives up one chip of several.
fn chip_not_answering(name: &str, zone: &str) -> String {
    format!(
        "{name}: the lighting chip of the zone {zone} didn't answer as it should; Candela \
         leaves it alone until the service starts again and lights the others"
    )
}

/// The device's note for a chip given up.
fn chip_note(zone: &str) -> String {
    format!("{zone}: its lighting chip didn't answer as it should; Candela leaves it alone until the service starts again.")
}

/// One of the card's chips, with the way to it.
struct Chip {
    part: &'static Part,
    /// Its zone's name.
    zone: String,
    link: Link,
    /// It gave a wrong answer: given up.
    gone: Cell<bool>,
}

struct Chips {
    name: &'static str,
    key: String,
    /// In the order of the zones.
    chips: Vec<Chip>,
    /// The parts given up before the card was opened, which aren't zones.
    left_out: Vec<&'static str>,
}

impl Chips {
    /// The chips that get something: those not given up, or all when every one is,
    /// so that what goes to them is refused with the note.
    fn taking(&self) -> impl Iterator<Item = (usize, &Chip)> {
        let all_gone = self.chips.iter().all(|chip| chip.gone.get());
        self.chips
            .iter()
            .enumerate()
            .filter(move |(_, chip)| all_gone || !chip.gone.get())
    }

    /// Gives `chip` up. While another chip is left the frame fails with a plain error
    /// that names it, and the next frame goes to the others; with none left the card
    /// doesn't answer any more.
    fn give_up(&self, chip: &Chip, answer: Option<u8>) -> DeviceError {
        tracing::warn!(
            "{}: the chip at 0x{:02X} answered {answer:02X?}; given up",
            self.name,
            chip.part.addr
        );
        chip.gone.set(true);
        given_up().push(place(&self.key, chip.part.addr));
        if self.chips.iter().any(|other| !other.gone.get()) {
            DeviceError::Io(chip_not_answering(self.name, &chip.zone))
        } else {
            DeviceError::NotAnswering(not_answering(self.name))
        }
    }
}

impl Lighting for Chips {
    fn begin(&self) -> Vec<Vec<Op>> {
        self.taking().map(|(_, chip)| mode(chip.part.addr)).collect()
    }

    /// The exchange for each chip whose colour changed.
    fn show(&self, colours: &[Rgb], shown: Option<&[Rgb]>) -> Vec<Vec<Op>> {
        self.taking()
            .filter_map(|(n, chip)| Some((chip, *colours.get(n)?, n)))
            .filter(|&(_, c, n)| shown.is_none_or(|s| s.get(n) != Some(&c)))
            .map(|(chip, c, _)| exchange(chip.part, c))
            .collect()
    }

    /// The mode as it is; an exchange as one checked sequence, each answer checked
    /// before what follows it goes out.
    fn send(&self, _: &Link, ops: &[Op]) -> DeviceResult<()> {
        let addr = ops.first().map(Op::addr);
        let Some(chip) = self.chips.iter().find(|chip| Some(chip.part.addr) == addr) else {
            return Err(DeviceError::Protocol(
                "not sent: not a command Candela uses on this card".into(),
            ));
        };
        if chip.gone.get() {
            return Err(DeviceError::NotAnswering(not_answering(self.name)));
        }
        let first = ready(chip.part.addr);
        if ops.len() <= first.len() || !ops.starts_with(&first) {
            return chip.link.run(ops.to_vec()).map(|_| ());
        }
        match chip.link.run_checked(checked(chip.part, ops))? {
            CheckedReplies::Done(_) => Ok(()),
            CheckedReplies::Unexpected { reply, .. } => Err(self.give_up(chip, reply.into_byte().ok())),
        }
    }

    fn notes(&self) -> Vec<String> {
        let gone = self.chips.iter().filter(|chip| chip.gone.get()).map(|chip| chip_note(&chip.zone));
        self.left_out.iter().map(|name| chip_note(name)).chain(gone).collect()
    }
}

/// Asks each of the three addresses whether such a chip is there, and builds the
/// device from those that are. `Err` is a note for the user. Nothing is written.
pub(super) fn open(
    bus: &SharedBus,
    card: &'static Card,
    key: &str,
    location: &str,
) -> Result<CardLight, String> {
    let mut found = Vec::new();
    let mut left_out = Vec::new();
    for part in &PARTS {
        if given_up().contains(&place(key, part.addr)) {
            left_out.push(part.name);
            continue;
        }
        let link = Link::new(bus, part.addr, allowed, Duration::ZERO);
        let mut answer = None;
        let mut wrong = 0;
        for _ in 0..TRIES {
            match link.read(identity(part.addr)).as_deref() {
                Ok(&[id]) if IDS.contains(&id) => {
                    answer = Some(id);
                    break;
                }
                Ok(_) => wrong += 1,
                // No answer: perhaps no chip there; asked again at the next search.
                Err(_) => {}
            }
        }
        tracing::info!("{} ({location}): 0x{:02X}: identity {answer:02X?}", card.name, part.addr);
        if answer.is_some() {
            found.push((part, link));
        } else if wrong == TRIES {
            given_up().push(place(key, part.addr));
            left_out.push(part.name);
        }
    }
    if found.is_empty() {
        return Err(if left_out.is_empty() {
            unidentified(card.name, None)
        } else {
            not_answering(card.name)
        });
    }
    let link = Link::new(bus, found[0].0.addr, allowed, Duration::ZERO);
    let mut chips: Vec<Chip> = Vec::new();
    for (part, chip_link) in found {
        let alike = chips.iter().filter(|chip| chip.part.name == part.name).count();
        let zone = match alike {
            0 => part.name.to_string(),
            n => format!("{} {}", part.name, n + 1),
        };
        chips.push(Chip {
            part,
            zone,
            link: chip_link,
            gone: Cell::new(false),
        });
    }
    let zones = chips.iter().map(|chip| ZoneInfo::new(chip.zone.clone(), 1, ZoneLayout::Single)).collect();
    let identified = Identified {
        driver: super::DRIVER,
        maker: "EVGA",
        name: card.name,
        key,
        location,
        firmware: None,
        zones,
        output: STILL,
        clash: conflicts::evga_gpu_clash,
    };
    let lighting = Chips {
        name: card.name,
        key: key.to_string(),
        chips,
        left_out,
    };
    Ok(CardLight::new(identified, link, Box::new(lighting)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::card_light::testing::{BLUE, RED};
    use crate::mock::MockBus;
    use candela_core::Device;

    /// A chip as the description has it: `1F` at `04`, its ready value after `0E: E9`
    /// and `answer` after `0E: E0`.
    fn chip(part: &'static Part, done: u8) -> impl FnMut(&Op) -> DeviceResult<Reply> + Send {
        let mut last = 0;
        move |op: &Op| {
            Ok(match *op {
                Op::WriteByteData { cmd: HANDSHAKE, value, .. } => {
                    last = value;
                    Reply::Done
                }
                Op::ReadByteData { cmd: HANDSHAKE, .. } => Reply::Byte(match last {
                    0xE9 => part.ready,
                    0xE0 => done,
                    _ => 0x55,
                }),
                Op::ReadByteData { cmd: IDENTITY, .. } => Reply::Byte(0x1F),
                Op::ReadByteData { .. } => Reply::Byte(0x00),
                _ => Reply::Done,
            })
        }
    }

    /// A card with chips at `at`, each a good one; opened at the place `key`, which
    /// is a test's own (chips given up stay so).
    fn rig_with(chips: Vec<(u8, u8)>, key: &str) -> (MockBus, Result<CardLight, String>) {
        let mock = MockBus::new("port");
        for (addr, done) in chips {
            mock.attach(addr, chip(part(addr).unwrap(), done));
        }
        let bus = SharedBus::spawn(Box::new(mock.clone()), &ADDRESSES).unwrap();
        let dev = open(&bus, &CARDS[1], key, "port");
        (mock, dev)
    }

    fn rig(at: &[u8], key: &str) -> (MockBus, Result<CardLight, String>) {
        let good = at.iter().map(|&addr| (addr, part(addr).unwrap().done)).collect();
        rig_with(good, key)
    }

    fn w(addr: u8, cmd: u8, value: u8) -> Op {
        Op::WriteByteData { addr, cmd, value }
    }

    fn r(addr: u8, cmd: u8) -> Op {
        Op::ReadByteData { addr, cmd }
    }

    /// Golden packet 13, after the mode, in one hold; nothing else, and nothing at
    /// stop.
    #[test]
    fn golden_packets() {
        let (mock, dev) = rig(&[0x4A], "pci-e2:00.0");
        let mut dev = dev.unwrap();
        // Three tries where nothing answers, one where the chip does.
        assert_eq!(
            mock.take_log(),
            [identity(0x4A), identity(0x2A), identity(0x2A), identity(0x2A), identity(0x4F), identity(0x4F), identity(0x4F)].concat()
        );
        let names: Vec<&str> = dev.zones().iter().map(|z| z.name.as_str()).collect();
        assert_eq!(names, ["Nameplate"]);
        assert_eq!(dev.capabilities().output, STILL);
        assert_eq!(dev.info().location, "port, address 0x4A");
        dev.start().unwrap();
        assert_eq!(mock.take_log(), []);
        dev.write_frame(&[RED]).unwrap();
        let a = 0x4A;
        assert_eq!(
            mock.holds(),
            [
                vec![w(a, 0x0C, 0x01)],
                vec![
                    w(a, 0x0E, 0xE5),
                    w(a, 0x0E, 0xE9),
                    r(a, 0x0E),
                    w(a, 0x09, 0xFF),
                    w(a, 0x0A, 0x00),
                    w(a, 0x0B, 0x00),
                    w(a, 0x0E, 0xE0),
                    r(a, 0x0E)
                ],
            ]
        );
        mock.take_log();
        dev.write_frame(&[RED]).unwrap();
        assert_eq!(mock.take_log(), []);
        dev.write_frame(&[BLUE]).unwrap();
        assert_eq!(mock.take_log(), exchange(&PARTS[0], BLUE));
        dev.stop().unwrap();
        assert_eq!(mock.take_log(), []);
    }

    /// The FTW3's nameplate and backplate: a zone each, and a change goes to the chip
    /// whose colour changed alone.
    #[test]
    fn each_chip_is_a_zone() {
        let (mock, dev) = rig(&[0x4A, 0x4F], "pci-e2:01.0");
        let mut dev = dev.unwrap();
        let names: Vec<&str> = dev.zones().iter().map(|z| z.name.as_str()).collect();
        assert_eq!(names, ["Nameplate", "Backplate"]);
        dev.start().unwrap();
        mock.take_log();
        dev.write_frame(&[RED, BLUE]).unwrap();
        assert_eq!(
            mock.take_log(),
            [mode(0x4A), mode(0x4F), exchange(&PARTS[0], RED), exchange(&PARTS[2], BLUE)].concat()
        );
        dev.write_frame(&[RED, RED]).unwrap();
        assert_eq!(mock.take_log(), exchange(&PARTS[2], RED));
        // The K|NGP|N's chip at 0x2A has its own values.
        let (mock, dev) = rig(&[0x4A, 0x2A], "pci-e2:02.0");
        let mut dev = dev.unwrap();
        dev.start().unwrap();
        mock.take_log();
        dev.write_frame(&[RED, BLUE]).unwrap();
        let a = 0x2A;
        assert!(mock.holds().contains(&[ready(a), vec![w(a, 0x30, 0x00), w(a, 0x31, 0x00), w(a, 0x32, 0xFF), w(a, 0x0E, 0xE0), r(a, 0x0E)]].concat()));
        // Both backplates, which no source names: two zones of their own.
        let (_, dev) = rig(&[0x2A, 0x4F], "pci-e2:03.0");
        let names: Vec<String> = dev.unwrap().zones().iter().map(|z| z.name.clone()).collect();
        assert_eq!(names, ["Backplate", "Backplate 2"]);
    }

    /// Up to three tries at each address; only `1F` and `91` count. A chip that
    /// answered all three times with another value is left alone at the next search
    /// for devices, not even asked (as K1's card is); one that didn't answer is asked
    /// again.
    #[test]
    fn only_a_chip_that_names_itself_is_used() {
        for (n, (answers, used)) in [
            (vec![0x1F], true),
            (vec![0x91], true),
            (vec![0x00, 0xFF, 0x91], true),
            (vec![0x00, 0x00, 0x00], false),
            (vec![0x1E, 0x90, 0x26], false),
        ]
        .into_iter()
        .enumerate()
        {
            let mock = MockBus::new("port");
            let mut left = answers.clone();
            mock.attach(0x4A, move |op: &Op| match *op {
                Op::ReadByteData { cmd: IDENTITY, .. } if !left.is_empty() => Ok(Reply::Byte(left.remove(0))),
                Op::ReadByteData { cmd: IDENTITY, .. } => Ok(Reply::Byte(0x1F)),
                _ => Ok(Reply::Done),
            });
            let bus = SharedBus::spawn(Box::new(mock.clone()), &ADDRESSES).unwrap();
            let key = format!("pci-e2:04.{n}");
            let opened = open(&bus, &CARDS[0], &key, "port");
            assert_eq!(opened.is_ok(), used, "{answers:02X?}");
            let at_4a: Vec<Op> = mock.take_log().into_iter().filter(|op| op.addr() == 0x4A).collect();
            assert_eq!(at_4a.len(), answers.len(), "{answers:02X?}");
            assert!(at_4a.iter().all(|op| *op == identity(0x4A)[0]), "reads alone");
            if !used {
                assert_eq!(opened.err(), Some(not_answering(CARDS[0].name)));
                // The chip now names itself, but isn't asked.
                assert_eq!(open(&bus, &CARDS[0], &key, "port").err(), Some(not_answering(CARDS[0].name)));
                assert!(mock.take_log().iter().all(|op| op.addr() != 0x4A), "{answers:02X?}");
            }
        }
        // No answer at all: asked again next time, and used once it names itself.
        let mock = MockBus::new("port");
        let bus = SharedBus::spawn(Box::new(mock.clone()), &ADDRESSES).unwrap();
        let key = "pci-e2:04.9";
        assert_eq!(open(&bus, &CARDS[0], key, "port").err(), Some(unidentified(CARDS[0].name, None)));
        mock.attach(0x4A, chip(&PARTS[0], PARTS[0].done));
        mock.take_log();
        assert!(open(&bus, &CARDS[0], key, "port").is_ok());
        assert_eq!(mock.log()[0], identity(0x4A)[0]);
    }

    /// The lead's decisions for item 87: a chip that answers the handshake wrongly is
    /// given up, also when the card is opened again, and the others go on. What the
    /// service sees: the frame that gives the chip up fails once with a plain error
    /// that names its zone; the next ones go to the other chips, the zone gets nothing,
    /// and the device's notes say so.
    #[test]
    fn a_chip_with_a_wrong_answer_is_given_up() {
        for (done_value, key) in [(0x55, "pci-e2:05.0"), (0xE0, "pci-e2:06.0")] {
            // At 0x4F the done value is 0x00: 0xE0 is the other chip's.
            let (mock, dev) = rig_with(vec![(0x4A, 0x00), (0x4F, done_value)], key);
            let mut dev = dev.unwrap();
            dev.start().unwrap();
            mock.take_log();
            let first = dev.write_frame(&[RED, BLUE]);
            let Err(DeviceError::Io(error)) = first else {
                panic!("not a plain error: {first:?}");
            };
            assert_eq!(error, chip_not_answering(CARDS[1].name, "Backplate"));
            let note = chip_note("Backplate");
            assert!(dev.capabilities().notes.contains(&note));
            assert_eq!(dev.zones().len(), 2, "the zone stays, and gets nothing");
            mock.take_log();
            dev.write_frame(&[RED, BLUE]).unwrap();
            assert_eq!(mock.take_log(), [mode(0x4A), exchange(&PARTS[0], RED)].concat());
            dev.write_frame(&[BLUE, RED]).unwrap();
            assert_eq!(mock.take_log(), exchange(&PARTS[0], BLUE));
            // Opened again: the chip isn't even asked, and the notes still name it.
            let bus = SharedBus::spawn(Box::new(mock.clone()), &ADDRESSES).unwrap();
            let again = open(&bus, &CARDS[1], key, "port").unwrap();
            assert_eq!(again.zones().len(), 1);
            assert!(again.capabilities().notes.contains(&note));
            assert!(mock.take_log().iter().all(|op| op.addr() != 0x4F));
        }

        // A wrong ready value: the colour doesn't go out at all.
        let mock = MockBus::new("port");
        mock.attach(0x4A, move |op: &Op| match *op {
            Op::ReadByteData { cmd: IDENTITY, .. } => Ok(Reply::Byte(0x91)),
            Op::ReadByteData { .. } => Ok(Reply::Byte(0x00)),
            _ => Ok(Reply::Done),
        });
        let bus = SharedBus::spawn(Box::new(mock.clone()), &ADDRESSES).unwrap();
        let key = "pci-e2:07.0";
        let mut dev = open(&bus, &CARDS[0], key, "port").unwrap();
        dev.start().unwrap();
        mock.take_log();
        assert!(matches!(dev.write_frame(&[RED]), Err(DeviceError::NotAnswering(_))));
        assert_eq!(mock.take_log(), [mode(0x4A), ready(0x4A)].concat());
        assert_eq!(dev.capabilities().notes.last(), Some(&chip_note("Nameplate")));
        // Its only chip is gone: nothing more, now or when opened again.
        assert!(matches!(dev.write_frame(&[RED]), Err(DeviceError::NotAnswering(_))));
        assert_eq!(mock.take_log(), []);
        assert_eq!(open(&bus, &CARDS[0], key, "port").err(), Some(not_answering(CARDS[0].name)));
        assert!(mock.take_log().iter().all(|op| op.addr() != 0x4A), "the others are asked");
    }

    /// A failed transfer isn't a wrong answer: everything goes out again.
    #[test]
    fn a_failed_transfer_is_followed_by_the_whole_state() {
        let (mock, dev) = rig(&[0x4A], "pci-e2:08.0");
        let mut dev = dev.unwrap();
        dev.start().unwrap();
        dev.write_frame(&[RED]).unwrap();
        mock.set_hook(|_| Some(Err(DeviceError::Io("no acknowledge".into()))));
        assert!(matches!(dev.write_frame(&[BLUE]), Err(DeviceError::Io(_))));
        mock.clear_hook();
        mock.take_log();
        dev.write_frame(&[BLUE]).unwrap();
        assert_eq!(mock.take_log(), [mode(0x4A), exchange(&PARTS[0], BLUE)].concat());
    }

    /// Each address with every register and value: the mode static alone, the whole
    /// exchange with any colour, the identity read. Never 0x21 or 0x22, never another
    /// address, never half an exchange (since the review of item 87 it goes out
    /// whole, in one hold).
    #[test]
    fn nothing_outside_the_allow_list_goes_out() {
        for part in &PARTS {
            let a = part.addr;
            for cmd in 0..=0xFF {
                for value in 0..=0xFF {
                    let op = register_writes(a, &[(cmd, value)]);
                    assert_eq!(allowed(a, &op), (cmd, value) == (0x0C, 0x01), "{a:02X}: {cmd:02X} = {value:02X}");
                }
                assert_eq!(allowed(a, &register_reads(a, &[cmd])), cmd == 0x04, "{a:02X}: read {cmd:02X}");
            }
            for c in [RED, BLUE, Rgb::BLACK] {
                assert!(allowed(a, &exchange(part, c)));
                assert!(!allowed(a, &ready(a)), "half");
                assert!(!allowed(a, &colour(part, c)), "half");
                let whole = exchange(part, c);
                for at in 0..=whole.len() {
                    for save in [(0x21, 0xE5), (0x22, 0xE7)] {
                        let mut with = whole.clone();
                        with.insert(at, register_writes(a, &[save]).remove(0));
                        assert!(!allowed(a, &with), "{a:02X}: {with:02X?}");
                    }
                }
                for cut in 0..whole.len() {
                    let mut without = whole.clone();
                    without.remove(cut);
                    assert!(!allowed(a, &without), "{a:02X}: without {cut}");
                }
            }
        }
        // One chip's colour registers at another's address.
        let at_4a = exchange(&PARTS[1], RED).into_iter().map(|op| match op {
            Op::WriteByteData { cmd, value, .. } => w(0x4A, cmd, value),
            Op::ReadByteData { cmd, .. } => r(0x4A, cmd),
            other => other,
        });
        assert!(!allowed(0x4A, &at_4a.collect::<Vec<_>>()));
        for addr in (0..=0x7F).filter(|a| !ADDRESSES.contains(a)) {
            assert!(!allowed(addr, &identity(addr)), "{addr:02X}");
            assert!(!allowed(addr, &mode(addr)), "{addr:02X}");
        }
        assert!(!allowed(0x4A, &mode(0x4F)), "the address of the link");
    }

    #[test]
    fn the_list_is_the_descriptions() {
        let rows: Vec<_> = CARDS.iter().map(|c| (c.device, c.subsystem)).collect();
        assert_eq!(
            rows,
            [
                (0x1B06, 0x6593),
                (0x1B06, 0x6696),
                (0x1B06, 0x6698),
                (0x1B06, 0x6798),
                (0x1B80, 0x6684),
                (0x1B80, 0x6686),
                (0x1B80, 0x6687),
                (0x1B81, 0x6676),
            ]
        );
        assert!(CARDS.iter().all(|c| (c.vendor, c.subsystem_vendor, c.address) == (0x10DE, 0x3842, 0x4A)));
        assert_eq!(ADDRESSES, [0x4A, 0x2A, 0x4F]);
    }
}
