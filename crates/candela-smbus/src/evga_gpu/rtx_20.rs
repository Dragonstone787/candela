//! E3: EVGA's GeForce RTX 20 cards (wave 2, item 86), one colour for the whole card.
//!
//! One-byte registers at 0x49 on the card's I²C port 1 (`docs/protocols/gpu-lighting.md`,
//! section 4): `60` the mode (`00` off, `01` static, `0F` rainbow, `22` breathing), `6C`
//! to `6E` colour A, `6F` its brightness (`01` to `64`), `70` to `72` colour B and `73`
//! its brightness.
//!
//! Every group of writes goes between an unlock (`0E: E5, E9, F5, F9`) and a lock
//! (`08: 01`, `0E: F0, E0`), as one sequence: under the port's lock from the first
//! transfer to the last. When a transfer of a group fails after its first one went
//! through, the lock goes out once more in the same hold, so that the chip isn't left
//! open (the lead's decision for item 86; [`Checked`], the group's tail). When nothing
//! of the group reached the chip (the allow-list refused it, the port's lock or the
//! shared mutex couldn't be had, the first write got no acknowledge) nothing more goes
//! out: a lock by itself is a sequence no public driver sends.
//! The first colour after a start is section 6's "static colour" (the mode
//! with colour A at full brightness); every change after it is its "colour change"
//! (colour A, and colour B black, both at full brightness).
//!
//! The save writes registers `1F` and `23`, which [`allowed`] never lets out; nor
//! does it let out anything but those two groups, the lock and the reads. The public
//! driver checks nothing but the PCI ids and the port. Whether the card keeps what it
//! is told isn't known, so it gets still colours. The four cards named Black are
//! listed and get nothing ([`drives`]): a sister card of theirs has no LEDs.

use super::{EVGA, NVIDIA};
use crate::bus::{Checked, Op, SharedBus, Step};
use crate::card_light::{
    Card, CardLight, Identified, Lighting, Link, STILL, register_reads, register_writes,
    unidentified,
};
use crate::conflicts;
use candela_core::{DeviceResult, Rgb, ZoneInfo, ZoneLayout};
use std::time::Duration;

const ADDRESS: u8 = 0x49;
const HANDSHAKE: u8 = 0x0E;
const MODE: u8 = 0x60;
const COLOUR_A: [u8; 3] = [0x6C, 0x6D, 0x6E];
const BRIGHTNESS_A: u8 = 0x6F;
const COLOUR_B: [u8; 3] = [0x70, 0x71, 0x72];
const BRIGHTNESS_B: u8 = 0x73;
const STATIC: u8 = 0x01;
/// Full brightness, the default.
const FULL: u8 = 0x64;
/// What the mode reads when the sources ask once more.
const UNSURE: u8 = 0xFF;

const UNLOCK: [(u8, u8); 4] = [
    (HANDSHAKE, 0xE5),
    (HANDSHAKE, 0xE9),
    (HANDSHAKE, 0xF5),
    (HANDSHAKE, 0xF9),
];
const LOCK: [(u8, u8); 3] = [(0x08, 0x01), (HANDSHAKE, 0xF0), (HANDSHAKE, 0xE0)];

/// Colour A and its brightness: read at open after the mode.
const COLOUR_STATE: [u8; 4] = [COLOUR_A[0], COLOUR_A[1], COLOUR_A[2], BRIGHTNESS_A];

/// The subsystem ids of the cards named Black, which get nothing (item 86).
const BLACK: [u16; 4] = [0x2281, 0x2081, 0x2082, 0x2071];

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

/// The cards of E3 (section 2), the four Black ones among them.
#[rustfmt::skip]
pub const CARDS: &[Card] = &[
    card(0x1E04, 0x2281, "EVGA GeForce RTX 2080 Ti"),
    card(0x1E04, 0x2389, "EVGA GeForce RTX 2080 Ti"),
    card(0x1E07, 0x2383, "EVGA GeForce RTX 2080 Ti"),
    card(0x1E07, 0x2384, "EVGA GeForce RTX 2080 Ti"),
    card(0x1E07, 0x2487, "EVGA GeForce RTX 2080 Ti"),
    card(0x1E07, 0x2489, "EVGA GeForce RTX 2080 Ti"),
    card(0x1E81, 0x3182, "EVGA GeForce RTX 2080 SUPER"),
    card(0x1E81, 0x3183, "EVGA GeForce RTX 2080 SUPER"),
    card(0x1E81, 0x3188, "EVGA GeForce RTX 2080 SUPER"),
    card(0x1E81, 0x3287, "EVGA GeForce RTX 2080 SUPER"),
    card(0x1E81, 0x3288, "EVGA GeForce RTX 2080 SUPER"),
    card(0x1E81, 0x3289, "EVGA GeForce RTX 2080 SUPER"),
    card(0x1E82, 0x2081, "EVGA GeForce RTX 2080"),
    card(0x1E84, 0x3172, "EVGA GeForce RTX 2070 SUPER"),
    card(0x1E84, 0x3173, "EVGA GeForce RTX 2070 SUPER"),
    card(0x1E84, 0x3175, "EVGA GeForce RTX 2070 SUPER"),
    card(0x1E84, 0x3277, "EVGA GeForce RTX 2070 SUPER"),
    card(0x1E84, 0x3377, "EVGA GeForce RTX 2070 SUPER"),
    card(0x1E87, 0x2082, "EVGA GeForce RTX 2080"),
    card(0x1E87, 0x2182, "EVGA GeForce RTX 2080"),
    card(0x1E87, 0x2183, "EVGA GeForce RTX 2080"),
    card(0x1E87, 0x2184, "EVGA GeForce RTX 2080"),
    card(0x1F02, 0x2071, "EVGA GeForce RTX 2070"),
    card(0x1F07, 0x2172, "EVGA GeForce RTX 2070"),
    card(0x1F07, 0x2173, "EVGA GeForce RTX 2070"),
    card(0x1F07, 0x2277, "EVGA GeForce RTX 2070"),
];

/// Whether Candela lights a card of [`CARDS`]: all but the four named Black.
pub(super) fn drives(card: &Card) -> bool {
    !BLACK.contains(&card.subsystem)
}

/// `writes` between the unlock and the lock.
fn group(addr: u8, writes: &[(u8, u8)]) -> Vec<Op> {
    register_writes(addr, &[&UNLOCK[..], writes, &LOCK[..]].concat())
}

/// Section 6's "static colour": the mode, and colour A at full brightness.
fn static_colour(addr: u8, c: Rgb) -> Vec<Op> {
    let [r, g, b] = COLOUR_A;
    group(
        addr,
        &[(MODE, STATIC), (r, c.r), (g, c.g), (b, c.b), (BRIGHTNESS_A, FULL)],
    )
}

/// Section 6's "colour change": colour A, and colour B black, both at full
/// brightness.
fn colour_change(addr: u8, c: Rgb) -> Vec<Op> {
    let ([r, g, b], [r2, g2, b2]) = (COLOUR_A, COLOUR_B);
    group(
        addr,
        &[
            (r, c.r),
            (g, c.g),
            (b, c.b),
            (BRIGHTNESS_A, FULL),
            (r2, 0x00),
            (g2, 0x00),
            (b2, 0x00),
            (BRIGHTNESS_B, FULL),
        ],
    )
}

fn lock(addr: u8) -> Vec<Op> {
    register_writes(addr, &LOCK)
}

/// The allow-list, at 0x49 only: the two reads of the open, the two groups of
/// section 6 with any colour, and the lock by itself, each as one whole sequence.
fn allowed(addr: u8, ops: &[Op]) -> bool {
    let value = |at: usize| match ops.get(at) {
        Some(&Op::WriteByteData { value, .. }) => value,
        _ => 0,
    };
    let colour = |at: usize| Rgb::new(value(at), value(at + 1), value(at + 2));
    addr == ADDRESS
        && [
            register_reads(addr, &[MODE]),
            register_reads(addr, &COLOUR_STATE),
            static_colour(addr, colour(UNLOCK.len() + 1)),
            colour_change(addr, colour(UNLOCK.len())),
            lock(addr),
        ]
        .iter()
        .any(|command| command[..] == *ops)
}

struct OneColour {
    addr: u8,
}

impl Lighting for OneColour {
    /// With `shown` not known the mode goes with the colour; else the colour alone.
    fn show(&self, colours: &[Rgb], shown: Option<&[Rgb]>) -> Vec<Vec<Op>> {
        let Some(&c) = colours.first() else {
            return Vec::new();
        };
        match shown {
            None => vec![static_colour(self.addr, c)],
            Some(_) => vec![colour_change(self.addr, c)],
        }
    }

    /// A group goes out with the lock as its tail: when a transfer of it fails after
    /// the first went through, the lock follows in the same hold.
    fn send(&self, link: &Link, ops: &[Op]) -> DeviceResult<()> {
        let is_group = ops.len() > LOCK.len() && ops.ends_with(&lock(self.addr));
        if !is_group {
            return link.run(ops.to_vec()).map(|_| ());
        }
        let group = Checked {
            steps: ops.iter().cloned().map(Step::plain).collect(),
            tail: lock(self.addr),
        };
        link.run_checked(group).map(|_| ())
    }
}

/// Reads what the card shows and builds the device. `Err` is a note for the user: a
/// Black card gets nothing, and a card that doesn't answer the reads nothing more.
/// Nothing is written.
pub(super) fn open(
    bus: &SharedBus,
    card: &'static Card,
    key: &str,
    location: &str,
) -> Result<CardLight, String> {
    if !drives(card) {
        return Err(format!(
            "{}: Candela doesn't light EVGA's Black cards, as a sister card of theirs has no \
             LEDs; nothing sent, left alone",
            card.name
        ));
    }
    let addr = card.address;
    let link = Link::new(bus, addr, allowed, Duration::ZERO);
    let read = |registers: &[u8]| {
        link.read(register_reads(addr, registers))
            .map_err(|e| unidentified(card.name, Some(&e)))
    };
    let mut mode = read(&[MODE])?;
    // The sources ask once more when the first answer is 0xFF.
    if mode == [UNSURE] {
        mode = read(&[MODE])?;
    }
    let colour = read(&COLOUR_STATE)?;
    tracing::info!("{} ({location}): mode {mode:02X?}, colour {colour:02X?}", card.name);
    let identified = Identified {
        driver: super::DRIVER,
        maker: "EVGA",
        name: card.name,
        key,
        location,
        firmware: None,
        zones: vec![ZoneInfo::new("Card", 1, ZoneLayout::Single)],
        output: STILL,
        clash: conflicts::evga_gpu_clash,
    };
    let light = CardLight::new(identified, link, Box::new(OneColour { addr }));
    Ok(match (&mode[..], &colour[..]) {
        (&[STATIC], &[r, g, b, FULL]) => light.found_showing(vec![Rgb::new(r, g, b)]),
        _ => light,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::Reply;
    use crate::card_light::testing::{BLUE, RED, Registers};
    use crate::mock::MockBus;
    use candela_core::{Device, DeviceError, StillWear};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// The first card that isn't Black.
    fn lit() -> &'static Card {
        CARDS.iter().find(|c| drives(c)).unwrap()
    }

    fn rig(regs: &Registers) -> (MockBus, Result<CardLight, String>) {
        let mock = MockBus::new("port");
        mock.attach(0x49, regs.clone());
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x49]).unwrap();
        let dev = open(&bus, lit(), "pci-01:00.0", "port");
        (mock, dev)
    }

    fn w(cmd: u8, value: u8) -> Op {
        Op::WriteByteData { addr: 0x49, cmd, value }
    }

    /// Golden packet 14, then golden packet 68, each in one hold of the port.
    #[test]
    fn golden_packets() {
        let (mock, dev) = rig(&Registers::default());
        let mut dev = dev.unwrap();
        assert_eq!(
            mock.take_log(),
            register_reads(0x49, &[0x60, 0x6C, 0x6D, 0x6E, 0x6F]),
            "opening reads"
        );
        assert_eq!(dev.capabilities().output, STILL);
        assert_eq!(dev.still_wear(), StillWear::MAY_STORE);
        dev.start().unwrap();
        assert_eq!(mock.take_log(), []);
        dev.write_frame(&[RED]).unwrap();
        let unlock = [w(0x0E, 0xE5), w(0x0E, 0xE9), w(0x0E, 0xF5), w(0x0E, 0xF9)];
        let lock = [w(0x08, 0x01), w(0x0E, 0xF0), w(0x0E, 0xE0)];
        let mut golden_14 = unlock.to_vec();
        golden_14.extend([w(0x60, 0x01), w(0x6C, 0xFF), w(0x6D, 0x00), w(0x6E, 0x00), w(0x6F, 0x64)]);
        golden_14.extend(lock.clone());
        assert_eq!(mock.holds(), [golden_14]);
        mock.take_log();
        dev.write_frame(&[RED]).unwrap();
        assert_eq!(mock.take_log(), []);
        dev.write_frame(&[RED]).unwrap();
        let mut golden_68 = unlock.to_vec();
        golden_68.extend([
            w(0x6C, 0xFF),
            w(0x6D, 0x00),
            w(0x6E, 0x00),
            w(0x6F, 0x64),
            w(0x70, 0x00),
            w(0x71, 0x00),
            w(0x72, 0x00),
            w(0x73, 0x64),
        ]);
        golden_68.extend(lock);
        assert_eq!(colour_change(0x49, RED), golden_68);
        dev.write_frame(&[BLUE]).unwrap();
        assert_eq!(mock.holds(), [colour_change(0x49, BLUE)]);
        mock.take_log();
        // A card that may keep each colour gets nothing at stop.
        dev.stop().unwrap();
        assert_eq!(mock.take_log(), []);
    }

    /// The mode is asked once more after 0xFF; a card found static at full brightness
    /// isn't told its own colour again, and its mode not at all.
    #[test]
    fn what_the_card_shows_is_read_first() {
        let regs_with = |values: &[(u8, u8)]| {
            let regs = Registers::default();
            for &(reg, value) in values {
                regs.set(reg, &[value]);
            }
            regs
        };
        let (mock, _) = rig(&regs_with(&[(0x60, 0xFF)]));
        assert_eq!(
            mock.take_log(),
            register_reads(0x49, &[0x60, 0x60, 0x6C, 0x6D, 0x6E, 0x6F])
        );

        let found = [(0x60, 0x01), (0x6C, 1), (0x6D, 2), (0x6E, 3), (0x6F, 0x64)];
        let (mock, dev) = rig(&regs_with(&found));
        let mut dev = dev.unwrap();
        mock.take_log();
        dev.start().unwrap();
        dev.write_frame(&[Rgb::new(1, 2, 3)]).unwrap();
        assert_eq!(mock.take_log(), []);
        dev.write_frame(&[RED]).unwrap();
        assert_eq!(mock.take_log(), colour_change(0x49, RED));

        // Not static, or dimmed: the mode goes out with the first colour.
        for (reg, value) in [(0x60, 0x22), (0x6F, 0x32)] {
            let mut values = found.to_vec();
            values.push((reg, value));
            let (mock, dev) = rig(&regs_with(&values));
            let mut dev = dev.unwrap();
            dev.start().unwrap();
            mock.take_log();
            dev.write_frame(&[Rgb::new(1, 2, 3)]).unwrap();
            assert_eq!(mock.take_log(), static_colour(0x49, Rgb::new(1, 2, 3)));
        }
    }

    /// Item 86: a group that fails after its first write went through is followed by
    /// the lock in the same hold; the next colour is the whole static one again.
    #[test]
    fn the_lock_goes_out_after_a_failed_group() {
        // 0x0E: the first write of the unlock fails, see below.
        let failing = [0x6D, 0x73, 0x08];
        for cmd in failing {
            let (mock, dev) = rig(&Registers::default());
            let mut dev = dev.unwrap();
            dev.start().unwrap();
            dev.write_frame(&[RED]).unwrap();
            mock.take_log();
            let once = Arc::new(AtomicBool::new(true));
            let fail = Arc::clone(&once);
            mock.set_hook(move |op| match *op {
                Op::WriteByteData { cmd: c, .. } if c == cmd && fail.swap(false, Ordering::AcqRel) => {
                    Some(Err(DeviceError::Io("no acknowledge".into())))
                }
                _ => None,
            });
            assert!(dev.write_frame(&[BLUE]).is_err());
            // One hold: the group up to the failed write, then the lock.
            let group = colour_change(0x49, BLUE);
            let failed_at = group.iter().position(|op| matches!(*op, Op::WriteByteData { cmd: c, .. } if c == cmd)).unwrap();
            let mut reached = group[..=failed_at].to_vec();
            reached.extend(lock(0x49));
            assert_eq!(mock.log(), reached, "{cmd:02X}");
            assert_eq!(mock.holds(), [reached], "{cmd:02X}");
            mock.take_log();
            dev.write_frame(&[BLUE]).unwrap();
            assert_eq!(mock.holds(), [static_colour(0x49, BLUE)], "{cmd:02X}");
        }

        // When the first write of the unlock fails (no acknowledge; so too when the
        // port's lock or the shared mutex can't be had), nothing of the group reached
        // the chip: no lock goes out, as a lock by itself is a sequence no public
        // driver sends (the lead, after the review of item 86). The next colour is
        // the whole static one.
        let (mock, dev) = rig(&Registers::default());
        let mut dev = dev.unwrap();
        dev.start().unwrap();
        dev.write_frame(&[RED]).unwrap();
        mock.take_log();
        let once = Arc::new(AtomicBool::new(true));
        mock.set_hook(move |op| match *op {
            Op::WriteByteData { cmd: 0x0E, .. } if once.swap(false, Ordering::AcqRel) => {
                Some(Err(DeviceError::Io("no acknowledge".into())))
            }
            _ => None,
        });
        assert!(dev.write_frame(&[BLUE]).is_err());
        assert_eq!(mock.holds(), [vec![w(0x0E, 0xE5)]]);
        assert_eq!(mock.log(), [w(0x0E, 0xE5)]);
        mock.take_log();
        dev.write_frame(&[BLUE]).unwrap();
        assert_eq!(mock.holds(), [static_colour(0x49, BLUE)]);

        // When the lock fails as well, the tail stops there.
        let (mock, dev) = rig(&Registers::default());
        let mut dev = dev.unwrap();
        dev.start().unwrap();
        mock.take_log();
        mock.set_hook(|op| match *op {
            Op::WriteByteData { cmd: 0x6C | 0x08, .. } => Some(Err(DeviceError::Io("no acknowledge".into()))),
            _ => None,
        });
        assert!(dev.write_frame(&[RED]).is_err());
        let mut reached = static_colour(0x49, RED)[..=UNLOCK.len() + 1].to_vec();
        reached.push(w(0x08, 0x01));
        assert_eq!(mock.holds(), [reached]);
    }

    /// The four Black cards get nothing, not even a read.
    #[test]
    fn the_black_cards_are_left_alone() {
        let black: Vec<&'static Card> = CARDS.iter().filter(|c| !drives(c)).collect();
        let named: Vec<(u16, &str)> = black.iter().map(|c| (c.subsystem, c.name)).collect();
        assert_eq!(
            named,
            [
                (0x2281, "EVGA GeForce RTX 2080 Ti"),
                (0x2081, "EVGA GeForce RTX 2080"),
                (0x2082, "EVGA GeForce RTX 2080"),
                (0x2071, "EVGA GeForce RTX 2070"),
            ]
        );
        for card in black {
            let mock = MockBus::new("port");
            mock.attach(0x49, Registers::default());
            let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x49]).unwrap();
            let note = open(&bus, card, "pci-01:00.0", "port").err().unwrap();
            assert!(note.contains("nothing sent"), "{note}");
            assert_eq!(mock.log(), []);
        }
    }

    /// Only the reads, the two groups with any colour and the lock alone pass: not a
    /// write by itself, not another brightness, not the save's registers anywhere.
    #[test]
    fn nothing_outside_the_allow_list_goes_out() {
        for c in [RED, BLUE, Rgb::BLACK, Rgb::new(1, 2, 3)] {
            assert!(allowed(0x49, &static_colour(0x49, c)));
            assert!(allowed(0x49, &colour_change(0x49, c)));
            assert!(!allowed(0x4A, &static_colour(0x4A, c)), "another address");
            for group in [static_colour(0x49, c), colour_change(0x49, c)] {
                for at in 0..=group.len() {
                    for save in [w(0x1F, 0xE5), w(0x23, 0xE5)] {
                        let mut with = group.clone();
                        with.insert(at, save);
                        assert!(!allowed(0x49, &with), "{at}");
                    }
                }
                for cut in 0..group.len() {
                    let mut without = group.clone();
                    without.remove(cut);
                    assert!(!allowed(0x49, &without), "without {cut}");
                }
            }
            // Another mode, another brightness, colour B other than black.
            let (first, change) = (static_colour(0x49, c), colour_change(0x49, c));
            for (group, at, value) in [
                (&first, 4, 0x22),
                (&first, 8, 0x32),
                (&change, 7, 0x32),
                (&change, 8, 0x01),
                (&change, 11, 0x32),
            ] {
                let mut other = group.clone();
                let Op::WriteByteData { cmd, .. } = other[at] else {
                    panic!("{at}: not a write");
                };
                other[at] = w(cmd, value);
                assert!(!allowed(0x49, &other), "{other:02X?}");
            }
        }
        // The save as the sources send it.
        let save = register_writes(
            0x49,
            &[(0x0E, 0xE5), (0x0E, 0xE9), (0x0E, 0xF0), (0x1F, 0xE5), (0x23, 0xE5), (0x0E, 0xE0), (0x0E, 0xE0)],
        );
        assert!(!allowed(0x49, &save));
        for cmd in 0..=0xFF {
            for value in [0x00, 0x01, 0xE5, 0xFF] {
                assert!(!allowed(0x49, &[w(cmd, value)]), "{cmd:02X} = {value:02X}");
            }
            let read = register_reads(0x49, &[cmd]);
            assert_eq!(allowed(0x49, &read), cmd == 0x60, "read {cmd:02X}");
        }
        assert!(allowed(0x49, &lock(0x49)));
        assert!(allowed(0x49, &register_reads(0x49, &[0x6C, 0x6D, 0x6E, 0x6F])));
        assert!(!allowed(0x49, &register_reads(0x49, &[0x60, 0x6C, 0x6D, 0x6E, 0x6F])));
        // And through the link, before the bus.
        let mock = MockBus::new("card");
        mock.attach(0x49, |_: &Op| Ok(Reply::Done));
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x49]).unwrap();
        let link = Link::new(&bus, 0x49, allowed, Duration::ZERO);
        assert!(matches!(link.run(save), Err(DeviceError::Protocol(_))));
        assert!(mock.log().is_empty());
    }

    #[test]
    fn the_list_is_the_descriptions() {
        assert_eq!(CARDS.len(), 26);
        assert_eq!(CARDS.iter().filter(|c| drives(c)).count(), 22);
        for (i, c) in CARDS.iter().enumerate() {
            assert!(CARDS[..i].iter().all(|o| (o.device, o.subsystem) != (c.device, c.subsystem)));
            assert_eq!((c.vendor, c.subsystem_vendor, c.address), (0x10DE, 0x3842, 0x49));
        }
    }
}
