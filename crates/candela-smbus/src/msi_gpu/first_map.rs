//! MSI's first register map (M1): GeForce GTX 10 to RTX 30 and Radeon RX 5000 to
//! RX 7000 cards, one colour each, live (item 82 of `docs/protocols/gpu-lighting.md`).
//!
//! # Protocol
//!
//! One-byte registers at 0x68, on NVIDIA's I²C port 1 or AMD's OEM line: `36` the
//! brightness (six steps of 0x14, 0x00 to 0x64), `22` the mode (`13` static), `26`
//! written 0x00 before every colour, `30` to `32` red, green and blue. The brightness
//! and the static mode go out once, at the start, and again whenever the service forgets
//! what the card shows (after a wake) or a write failed; each colour is then `26: 00`
//! and the three colour registers (golden packet 1).
//!
//! The card keeps none of this but by register `3F`, which saves and is never written;
//! two owners found theirs back at its own lighting after a restart. So it gets live
//! colours: never sooner than [`GAP`] after the last, the public driver's limit, and no
//! more than Candela sends any graphics card (ten a second).
//!
//! # Which card it is
//!
//! The PCI ids and the bus, as the public driver finds these cards: nothing is asked
//! before the first write. Opening reads the mode, the speed, the brightness and the
//! colour, as the public driver does. The answer refuses nothing, not even when nothing
//! answers. A card that was static then gets its colour back when Candela stops, one
//! that was off gets black in static mode, whatever else it read; one that played an
//! effect of its own keeps Candela's last colour, and so does one whose state didn't
//! read whole and plausible (a mode, speed and brightness the description names).
//!
//! # What never goes out
//!
//! [`allowed`] takes only the reads above and two sequences, each whole: the brightness
//! with the static mode, and a colour after `26: 00`. So never `3F`, nor `5B` and `EF`
//! (the firmware's update); `26` only with 0x00; the mode only static. The public
//! driver's own "off" never reaches these cards (section 2), so black stands for off. No
//! effect, no speed, no second or third colour, and nothing to any other address, MSI's
//! second chip at 0x38 among them (item 84).

use super::DRIVER;
use crate::bus::{Op, SharedBus};
use crate::card_light::{
    Card, CardLight, Identified, LIVE, Lighting, Link, register_reads, register_writes,
};
use crate::conflicts;
use candela_core::{Rgb, ZoneInfo, ZoneLayout};
use std::time::Duration;

const MODE: u8 = 0x22;
const STATIC: u8 = 0x13;
/// Found in [`MODE`], the card was off. Never written.
const OFF: u8 = 0x01;
/// Written 0x00 before every colour; what it means, nobody knows.
const BEFORE: (u8, u8) = (0x26, 0x00);
/// Red, green, blue.
const COLOUR: [u8; 3] = [0x30, 0x31, 0x32];
const BRIGHTNESS: u8 = 0x36;
/// The brightness has six steps, 0 to 5, of this much each.
const STEP: u8 = 0x14;
const FULL: u8 = 5 * STEP;
/// Read at open, as the public driver does; never written.
const SPEED: u8 = 0x38;
/// What [`SPEED`] holds: slow, medium, fast.
const SPEEDS: [u8; 3] = [0x04, 0x02, 0x01];

/// What opening reads, in this order (item 82).
const STATE: [u8; 6] = [MODE, SPEED, BRIGHTNESS, COLOUR[0], COLOUR[1], COLOUR[2]];

/// The public driver drops a colour that comes sooner after the last (section 8).
const GAP: Duration = Duration::from_millis(33);

/// Whether `level` is one of the brightness's six steps.
fn is_level(level: u8) -> bool {
    level.is_multiple_of(STEP) && level <= FULL
}

/// The allow-list: whole sequences only, each as item 82 has it. The reads of
/// [`STATE`]; the brightness, then the static mode; `26: 00`, then the colour.
fn allowed(addr: u8, ops: &[Op]) -> bool {
    if *ops == register_reads(addr, &STATE)[..] {
        return true;
    }
    let writes: Option<Vec<(u8, u8)>> = ops
        .iter()
        .map(|op| match *op {
            Op::WriteByteData {
                addr: to,
                cmd,
                value,
            } if to == addr => Some((cmd, value)),
            _ => None,
        })
        .collect();
    match writes.as_deref() {
        Some(&[(BRIGHTNESS, level), (MODE, STATIC)]) => is_level(level),
        Some(&[BEFORE, (r, _), (g, _), (b, _)]) => [r, g, b] == COLOUR,
        _ => false,
    }
}

/// The brightness, then the static mode.
fn static_mode(addr: u8, level: u8) -> Vec<Op> {
    register_writes(addr, &[(BRIGHTNESS, level), (MODE, STATIC)])
}

/// `26: 00`, then the colour.
fn colour(addr: u8, c: Rgb) -> Vec<Op> {
    let [r, g, b] = COLOUR;
    register_writes(addr, &[BEFORE, (r, c.r), (g, c.g), (b, c.b)])
}

/// What gives a card back the [`STATE`] it was opened with: its colour at its
/// brightness where it was static, and where it was off, black at the lowest brightness
/// whatever the rest read. Nothing for an effect of its own, nor where the state isn't
/// whole or isn't plausible: a speed or a brightness that the description doesn't name,
/// as the 0xFF of a bus where nothing answers.
fn put_back(addr: u8, state: &[u8]) -> Vec<Vec<Op>> {
    let plausible = |speed, level| SPEEDS.contains(&speed) && is_level(level);
    let (level, c) = match *state {
        [STATIC, speed, level, r, g, b] if plausible(speed, level) => {
            (level, Rgb::new(r, g, b))
        }
        [OFF, _, _, _, _, _] => (0x00, Rgb::BLACK),
        _ => return Vec::new(),
    };
    vec![static_mode(addr, level), colour(addr, c)]
}

struct FirstMap {
    addr: u8,
    /// What puts back what the card showed when it was opened; nothing where that isn't
    /// a still colour.
    before: Vec<Vec<Op>>,
}

impl Lighting for FirstMap {
    fn begin(&self) -> Vec<Vec<Op>> {
        vec![static_mode(self.addr, FULL)]
    }

    fn show(&self, colours: &[Rgb], _shown: Option<&[Rgb]>) -> Vec<Vec<Op>> {
        colours.iter().map(|&c| colour(self.addr, c)).collect()
    }

    fn end(&self) -> Vec<Vec<Op>> {
        self.before.clone()
    }
}

/// Builds the device on the card's PCI ids and bus alone: what the reads of its state
/// give refuses nothing.
pub(super) fn open(bus: &SharedBus, card: &'static Card, key: &str, location: &str) -> CardLight {
    let addr = card.address;
    let link = Link::new(bus, addr, allowed, GAP);
    let before = match link.read(register_reads(addr, &STATE)) {
        Ok(state) => {
            tracing::info!("{} ({location}): registers {state:02X?}", card.name);
            put_back(addr, &state)
        }
        Err(e) => {
            tracing::info!("{} ({location}): its registers didn't read ({e})", card.name);
            Vec::new()
        }
    };
    let identified = Identified {
        driver: DRIVER,
        maker: "MSI",
        name: card.name,
        key,
        location,
        firmware: None,
        zones: vec![ZoneInfo::new("Card", 1, ZoneLayout::Single)],
        output: LIVE,
        clash: conflicts::msi_gpu_clash,
    };
    CardLight::new(identified, link, Box::new(FirstMap { addr, before }))
}

#[cfg(test)]
mod tests {
    use super::super::{Map, SUPPORTED, map};
    use super::*;
    use crate::bus::Reply;
    use crate::card_light::testing::{BLUE, RED, Registers, Rig, Shows, StandIn, check_random_runs};
    use crate::mock::MockBus;
    use candela_core::noise::Rng;
    use candela_core::{Device, DeviceError};
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};
    use std::time::Instant;

    const ADDR: u8 = 0x68;

    /// A Radeon card of the first map, and a GeForce one.
    fn cards() -> [&'static Card; 2] {
        let first = |vendor: u16| {
            let mut all = SUPPORTED.iter().filter(|c| map(c) == Some(Map::First));
            all.find(|c| c.vendor == vendor).unwrap()
        };
        [first(0x1002), first(0x10DE)]
    }

    fn rw(cmd: u8, value: u8) -> Op {
        Op::WriteByteData {
            addr: ADDR,
            cmd,
            value,
        }
    }

    fn reads() -> Vec<Op> {
        register_reads(ADDR, &STATE)
    }

    /// A card whose registers read `state`: mode, speed, brightness, red, green, blue.
    fn rig(card: &'static Card, state: [u8; 6]) -> (MockBus, CardLight) {
        let mock = MockBus::new("port");
        let regs = Registers::default();
        for (register, value) in STATE.into_iter().zip(state) {
            regs.set(register, &[value]);
        }
        mock.attach(ADDR, regs);
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[ADDR]).unwrap();
        let dev = open(&bus, card, "pci-01:00.0", "port");
        (mock, dev)
    }

    /// The reads at open, then golden packet 1 for the first colour; then only colours.
    #[test]
    fn golden_packet() {
        for card in cards() {
            // Found playing an effect of its own.
            let (mock, mut dev) = rig(card, [0x1F, 0x01, 0x64, 1, 2, 3]);
            assert_eq!(mock.take_log(), reads(), "{}", card.name);
            assert_eq!(dev.capabilities().output, LIVE);
            assert!(dev.own_effects().is_empty());
            dev.start().unwrap();
            dev.write_frame(&[RED]).unwrap();
            assert_eq!(
                mock.take_log(),
                [
                    rw(0x36, 0x64),
                    rw(0x22, 0x13),
                    rw(0x26, 0x00),
                    rw(0x30, 0xFF),
                    rw(0x31, 0x00),
                    rw(0x32, 0x00)
                ]
            );
            dev.write_frame(&[RED]).unwrap();
            assert_eq!(mock.take_log(), [], "the same colour isn't sent again");
            dev.write_frame(&[BLUE]).unwrap();
            assert_eq!(
                mock.take_log(),
                [rw(0x26, 0x00), rw(0x30, 0x00), rw(0x31, 0x00), rw(0x32, 0xFF)]
            );
            // Off is black in static mode, never the mode "off".
            dev.write_frame(&[Rgb::BLACK]).unwrap();
            assert_eq!(
                mock.take_log(),
                [rw(0x26, 0x00), rw(0x30, 0x00), rw(0x31, 0x00), rw(0x32, 0x00)]
            );
            // An effect isn't put back.
            dev.stop().unwrap();
            assert_eq!(mock.take_log(), []);
            let notes = dev.capabilities().notes;
            assert!(notes.iter().any(|n| n.contains("Keeps the last colour")), "{notes:?}");
            assert!(notes.iter().any(|n| n.contains("Nothing is saved")), "{notes:?}");
        }
    }

    /// What the card showed at open goes back at stop where it was a still colour or off,
    /// in the same messages, at the brightness it had.
    #[test]
    fn a_still_colour_it_was_found_with_comes_back_at_stop() {
        let card = cards()[1];
        let (mock, mut dev) = rig(card, [0x13, 0x04, 0x28, 1, 2, 3]);
        let notes = dev.capabilities().notes;
        assert!(notes.iter().any(|n| n.contains("earlier lighting")), "{notes:?}");
        dev.start().unwrap();
        dev.write_frame(&[RED]).unwrap();
        mock.take_log();
        dev.stop().unwrap();
        assert_eq!(
            mock.take_log(),
            [
                rw(0x36, 0x28),
                rw(0x22, 0x13),
                rw(0x26, 0x00),
                rw(0x30, 1),
                rw(0x31, 2),
                rw(0x32, 3)
            ]
        );
        // Off: black at the lowest brightness, in static mode, whatever else it read.
        for state in [
            [0x01, 0x04, 0x00, 1, 2, 3],
            [0x01, 0x04, 0x64, 1, 2, 3],
            [0x01, 0x01, 0x0A, 1, 2, 3],
            [0x01, 0xFF, 0x00, 1, 2, 3],
            [0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF],
        ] {
            let (mock, mut dev) = rig(card, state);
            dev.start().unwrap();
            mock.take_log();
            dev.stop().unwrap();
            assert_eq!(
                mock.take_log(),
                [
                    rw(0x36, 0x00),
                    rw(0x22, 0x13),
                    rw(0x26, 0x00),
                    rw(0x30, 0),
                    rw(0x31, 0),
                    rw(0x32, 0)
                ],
                "{state:02X?}"
            );
        }
        // An effect, a brightness between the steps or above them, a speed nobody names,
        // a mode nobody names, the 0xFF of a bus where nothing answers: nothing.
        for state in [
            [0x14, 1, 0x64, 1, 2, 3],
            [0x13, 1, 0x65, 1, 2, 3],
            [0x13, 1, 0x78, 1, 2, 3],
            [0x13, 0x00, 0x64, 1, 2, 3],
            [0x13, 0x03, 0x64, 1, 2, 3],
            [0x13, 0xFF, 0x64, 1, 2, 3],
            [0x13, 0x02, 0xFF, 1, 2, 3],
            [0xFF; 6],
            [0x00; 6],
        ] {
            let (mock, mut dev) = rig(card, state);
            dev.start().unwrap();
            mock.take_log();
            dev.stop().unwrap();
            assert_eq!(mock.take_log(), [], "{state:02X?}");
        }
    }

    /// Whatever the reads at open give, or if nothing answers them, the card is opened:
    /// its PCI ids and its bus are its whole identity (item 82). A state that didn't
    /// read whole isn't put back, not even the part that did.
    #[test]
    fn the_reads_at_open_refuse_nothing() {
        let failing: [fn(&Op) -> bool; 2] = [
            |op| !op.is_write(),
            |op| *op == Op::ReadByteData { addr: ADDR, cmd: 0x36 },
        ];
        for fails in failing {
            let mock = MockBus::new("port");
            let regs = Registers::default();
            for (register, value) in STATE.into_iter().zip([0x13, 0x02, 0x64, 1, 2, 3]) {
                regs.set(register, &[value]);
            }
            mock.attach(ADDR, regs);
            mock.set_hook(move |op| {
                fails(op).then(|| Err(DeviceError::Io("no acknowledge".into())))
            });
            let bus = SharedBus::spawn(Box::new(mock.clone()), &[ADDR]).unwrap();
            let mut dev = open(&bus, cards()[0], "k", "port");
            assert!(mock.take_log().iter().all(|op| !op.is_write()));
            let notes = dev.capabilities().notes;
            assert!(notes.iter().any(|n| n.contains("Keeps the last colour")), "{notes:?}");
            dev.start().unwrap();
            dev.write_frame(&[RED]).unwrap();
            assert_eq!(
                mock.take_log(),
                [static_mode(ADDR, 0x64), colour(ADDR, RED)].concat()
            );
            dev.stop().unwrap();
            assert_eq!(mock.take_log(), [], "nothing known to put back");
        }
    }

    /// The brightness and the static mode go out at the start, and again once the card
    /// may have lost them: not with every colour.
    #[test]
    fn the_static_mode_goes_out_at_the_start_and_after_a_wake() {
        let (mock, mut dev) = rig(cards()[1], [0x13, 1, 0x64, 0, 0, 0]);
        mock.take_log();
        dev.start().unwrap();
        assert_eq!(mock.take_log(), static_mode(ADDR, 0x64));
        dev.write_frame(&[RED]).unwrap();
        dev.write_frame(&[BLUE]).unwrap();
        assert_eq!(
            mock.take_log(),
            [colour(ADDR, RED), colour(ADDR, BLUE)].concat()
        );
        // The service forgets what the card shows, as after a wake.
        dev.forget_shown();
        dev.write_frame(&[BLUE]).unwrap();
        assert_eq!(
            mock.take_log(),
            [static_mode(ADDR, 0x64), colour(ADDR, BLUE)].concat()
        );
        // A write that failed.
        mock.set_hook(|op| {
            (*op == rw(0x31, 0x00)).then(|| Err(DeviceError::Io("no acknowledge".into())))
        });
        assert!(dev.write_frame(&[RED]).is_err());
        mock.clear_hook();
        mock.take_log();
        dev.write_frame(&[RED]).unwrap();
        assert_eq!(
            mock.take_log(),
            [static_mode(ADDR, 0x64), colour(ADDR, RED)].concat()
        );
    }

    /// No sequence goes out sooner than 33 ms after the one before, the public driver's
    /// limit (section 8).
    #[test]
    fn colours_come_33_ms_apart_at_least() {
        let mock = MockBus::new("card");
        let times: Arc<Mutex<Vec<Instant>>> = Arc::default();
        let log = Arc::clone(&times);
        mock.attach(ADDR, move |op: &Op| {
            log.lock().unwrap().push(Instant::now());
            Ok(match op {
                Op::ReadByteData { .. } => Reply::Byte(0),
                _ => Reply::Done,
            })
        });
        let bus = SharedBus::spawn(Box::new(mock), &[ADDR]).unwrap();
        let mut dev = open(&bus, cards()[0], "k", "port");
        dev.start().unwrap();
        for c in [RED, BLUE, RED, Rgb::BLACK] {
            dev.write_frame(&[c]).unwrap();
        }
        let times = times.lock().unwrap();
        // Six reads, the static mode's two writes, four colours of four writes each.
        assert_eq!(times.len(), 6 + 2 + 4 * 4);
        for first in [6, 8, 12, 16, 20] {
            let pause = times[first] - times[first - 1];
            assert!(pause >= Duration::from_millis(33), "{first}: {pause:?}");
        }
    }

    /// Ops of `ops` sent to another address.
    fn to(addr: u8, ops: &[Op]) -> Vec<Op> {
        ops.iter()
            .map(|op| match *op {
                Op::WriteByteData { cmd, value, .. } => Op::WriteByteData { addr, cmd, value },
                Op::ReadByteData { cmd, .. } => Op::ReadByteData { addr, cmd },
                ref other => other.clone(),
            })
            .collect()
    }

    /// Every write, alone and in the place of each write of a sequence that passes: only
    /// the right register with a value it takes passes. So never the save `3F`, nor `5B`
    /// and `EF`, `26` with anything but 0x00, the mode "off" or an effect, the speed, or
    /// the second and third colours (section 11).
    #[test]
    fn nothing_outside_the_allow_list_goes_out() {
        let begin = static_mode(ADDR, FULL);
        let red = colour(ADDR, RED);
        assert!(allowed(ADDR, &begin) && allowed(ADDR, &red) && allowed(ADDR, &reads()));
        let levels = [0x00, 0x14, 0x28, 0x3C, 0x50, 0x64];
        let places = [
            (&begin, 0),
            (&begin, 1),
            (&red, 0),
            (&red, 1),
            (&red, 2),
            (&red, 3),
        ];
        for cmd in 0..=0xFF {
            for value in 0..=0xFF {
                assert!(!allowed(ADDR, &[rw(cmd, value)]), "{cmd:02X} = {value:02X}");
                for (whole, at) in places {
                    let mut ops = whole.clone();
                    ops[at] = rw(cmd, value);
                    let known = match (whole.len(), at) {
                        (2, 0) => cmd == 0x36 && levels.contains(&value),
                        (2, _) => (cmd, value) == (0x22, 0x13),
                        (_, 0) => (cmd, value) == (0x26, 0x00),
                        (_, n) => cmd == [0x30, 0x31, 0x32][n - 1],
                    };
                    let step = format!("{cmd:02X} = {value:02X} at {at}");
                    assert_eq!(allowed(ADDR, &ops), known, "{step}");
                }
            }
        }
        // The reads: only those of the state, all of them, in their order.
        for at in 0..STATE.len() {
            for cmd in 0..=0xFF {
                let mut ops = reads();
                ops[at] = Op::ReadByteData { addr: ADDR, cmd };
                assert_eq!(allowed(ADDR, &ops), cmd == STATE[at], "{cmd:02X} at {at}");
            }
        }
        // Longer, shorter, both in one, or elsewhere: MSI's second chip at 0x38 (item 84).
        let both = [begin.clone(), red.clone()].concat();
        let reads = reads();
        for ops in [&both[..], &red[..3], &red[1..], &begin[..1], &reads[..5], &reads[1..]] {
            assert!(!allowed(ADDR, ops), "{ops:02X?}");
        }
        for addr in [0x38, 0x69, 0x00] {
            for whole in [&begin, &red, &reads] {
                assert!(!allowed(ADDR, &to(addr, whole)), "{addr:02X}");
            }
        }
        // Other kinds of transfer, the save among them, and the identity of the second map.
        for op in [
            Op::I2cWrite {
                addr: ADDR,
                data: vec![0x30, 1, 2, 3],
            },
            Op::I2cWrite {
                addr: ADDR,
                data: vec![0x3F, 0x01],
            },
            Op::WriteBlockData {
                addr: ADDR,
                cmd: 0x3F,
                data: vec![1],
            },
            Op::WriteWordData {
                addr: ADDR,
                cmd: 0x3E,
                value: 0x0100,
            },
            Op::ReadI2cBlock {
                addr: ADDR,
                cmd: 0xEC,
                len: 4,
            },
            Op::ReadByte { addr: ADDR },
            Op::I2cRead { addr: ADDR, len: 1 },
        ] {
            assert!(!allowed(ADDR, &[op]));
        }
    }

    /// A card of the first map by the description: it takes the registers of item 82 and
    /// shows what they hold in static mode.
    #[derive(Default)]
    struct FirstCard {
        registers: BTreeMap<u8, u8>,
        changes: usize,
    }

    impl StandIn for FirstCard {
        fn take(&mut self, op: &Op) -> Result<Reply, String> {
            match *op {
                Op::ReadByteData { cmd, .. } if STATE.contains(&cmd) => {
                    let value = self.registers.get(&cmd).copied().unwrap_or(0);
                    return Ok(Reply::Byte(value));
                }
                Op::WriteByteData { cmd, value, .. }
                    if match cmd {
                        0x26 => value == 0x00,
                        0x22 => value == 0x13,
                        0x30..=0x32 => true,
                        0x36 => value.is_multiple_of(0x14) && value <= 0x64,
                        _ => false,
                    } =>
                {
                    self.registers.insert(cmd, value);
                }
                _ => return Err("not the public driver's".into()),
            }
            self.changes += 1;
            Ok(Reply::Done)
        }

        fn shows(&self) -> Option<Shows> {
            let is = |register| self.registers.get(&register).copied();
            if is(MODE)? != STATIC {
                return None;
            }
            Some(Shows {
                own: None,
                colours: vec![Rgb::new(is(0x30)?, is(0x31)?, is(0x32)?)],
                how: vec![is(BRIGHTNESS)?],
            })
        }

        fn changes(&self) -> usize {
            self.changes
        }

        fn spoil(&mut self, random: &mut Rng) {
            for register in STATE {
                self.registers.insert(register, random.next_u64() as u8);
            }
        }
    }

    fn opened(
        bus: &SharedBus,
        card: &'static Card,
        key: &str,
        location: &str,
    ) -> Result<CardLight, String> {
        Ok(open(bus, card, key, location))
    }

    /// Colours, failed writes, other programs, restarts: such a card shows what it was
    /// told last. Some cards of the first map; they all take the same.
    #[test]
    fn a_card_shows_what_it_was_told_last() {
        let first = SUPPORTED.iter().filter(|c| map(c) == Some(Map::First));
        check_random_runs(first.step_by(10), |card| {
            Rig::new(card, FirstCard::default(), opened)
        });
    }
}
