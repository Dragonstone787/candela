//! PowerColor's Red Devil cards, Radeon RX 5000 to RX 9000: one colour for the card, or
//! one of its own effects.
//!
//! **Experimental and untested.** Built in Candela's clean-room process from the
//! protocols called R1 and R2 in `docs/protocols/gpu-lighting.md` alone.
//!
//! # Protocol
//!
//! The controller at 0x22 on the card's I²C line has registers of three bytes, each read
//! at its own number plus 0x80 ([`Registers`]):
//!
//! - `01: mode brightness speed`;
//! - the colour in two registers, `0E` and `0F` up to RX 6000, `30` and `31` from RX
//!   7000 on. Both get the same.
//!
//! # It keeps every change
//!
//! There is no save command: what the card is told it shows again after a power cut, so
//! every block may wear out its memory. Candela reads what it has before each change and
//! sends only the blocks that differ. At stop it sends nothing. Dark is the colour black:
//! the card's own "off" is no lighting of Candela's.
//!
//! # Not Candela's to light
//!
//! A card can follow the motherboard's ARGB header. Which register says so differs: `12`
//! up to RX 6000, `04` from RX 7000 on, each a colour or nothing on the other. It is read
//! before every block, never written, and a card that follows the header is left alone.
//!
//! Which cards there are goes by their subsystem ids; more Red Devil cards have these
//! controllers, but no source knows their ids (question 44).

use crate::bus::{Op, SharedBus};
use crate::card_light::{
    Card, CardLight, Identified, Lighting, Link, STILL, level, own, speed, unidentified,
};
use crate::conflicts;
use crate::pci::PciIds;
use candela_core::{
    DeviceError, DeviceResult, OwnEffect, OwnKind, OwnPlay, Rgb, ZoneInfo, ZoneLayout,
};
use std::time::Duration;

/// Driver name, used in device ids and `disabled_drivers`.
pub const DRIVER: &str = "powercolor_gpu";

const AMD: u16 = 0x1002;
/// PowerColor's PCI subsystem vendor id.
const POWERCOLOR: u16 = 0x148C;
const ADDRESS: u8 = 0x22;

const MODE: u8 = 0x01;
/// Where a register is read, next to its own number.
const READ: u8 = 0x80;

/// The modes Candela uses.
const STATIC: u8 = 0x01;
const BREATHING: u8 = 0x02;
const RAINBOW: u8 = 0x06;
const METEOR: u8 = 0x07;
const CYCLE: u8 = 0x09;

const FULL: u8 = 0xFF;
/// The speeds, from the slowest; 0 is the fastest.
const SLOWEST: u8 = 0x64;
const USUAL: u8 = 0x14;
/// How long a breath, or a colour of the hue cycle, is for each step of the speed: from
/// the preview in PowerColor's program, and so a guess for the card.
const STEP: f32 = 0.2;
/// The colours of the hue cycle. A guess too: those of an effect like it (question 49).
const HUES: f32 = 12.0;

/// After every block, also a read one (section 8).
const GAP: Duration = Duration::from_millis(50);

const fn card(device: u16, subsystem: u16, name: &'static str) -> Card {
    Card {
        name,
        vendor: AMD,
        device,
        subsystem_vendor: POWERCOLOR,
        subsystem,
        address: ADDRESS,
    }
}

const RX_5700: u16 = 0x731F;
const RX_7900: u16 = 0x744C;
const RX_9070: u16 = 0x7550;

/// The cards Candela drives (section 2).
#[rustfmt::skip]
pub const SUPPORTED: &[Card] = &[
    card(RX_5700, 0x2398, "PowerColor Radeon RX 5700 XT"),
    card(RX_5700, 0x2399, "PowerColor Radeon RX 5700"),
    card(0x73AF, 0x2408, "PowerColor Radeon RX 6900 XT"),
    card(0x73AF, 0x2414, "PowerColor Radeon RX 6900 XT"),
    card(0x73BF, 0x2406, "PowerColor Radeon RX 6800 XT"),
    card(0x73BF, 0x2408, "PowerColor Radeon RX 6900 XT"),
    card(0x73DF, 0x2409, "PowerColor Radeon RX 6700 XT"),
    card(0x73DF, 0x2419, "PowerColor Radeon RX 6750 XT"),
    card(RX_7900, 0x2422, "PowerColor Radeon RX 7900 XTX"),
    card(RX_9070, 0x2435, "PowerColor Radeon RX 9070 XT"),
    card(RX_9070, 0x2436, "PowerColor Radeon RX 9070"),
];

/// Whether `ids` is a PowerColor card, for the note naming cards that aren't in
/// [`SUPPORTED`].
pub fn is_powercolor_card(ids: &PciIds) -> bool {
    ids.vendor == AMD && ids.subsystem_vendor == POWERCOLOR
}

/// Where a generation has what. The numbers for reading are those with 0x80 added.
struct Registers {
    /// Both take the colour of the card.
    colours: [u8; 2],
    /// Where the colours that the card shows are read: those of the two registers, or of
    /// every LED.
    shows: std::ops::RangeInclusive<u8>,
    identity: u8,
    /// What the identity can be.
    identities: &'static [[u8; 3]],
    /// Whether the card follows the motherboard's header.
    follows: u8,
    allowed: fn(u8, &[Op]) -> bool,
}

/// Radeon RX 5000 and 6000 (R1).
const FIRST: Registers = Registers {
    colours: [0x0E, 0x0F],
    shows: 0x8E..=0x8F,
    identity: 0x90,
    identities: &[[0x01, 0x05, 0x00]],
    follows: 0x92,
    allowed: |addr, ops| allowed(&FIRST, addr, ops),
};

/// Radeon RX 7000 and 9000 (R2). The colours are told in two registers and shown by 24,
/// one for each LED.
const SECOND: Registers = Registers {
    colours: [0x30, 0x31],
    shows: 0x90..=0xA7,
    identity: 0x82,
    identities: &[[0x01, 0x32, 0x00], [0x01, 0x05, 0x00]],
    follows: 0x84,
    allowed: |addr, ops| allowed(&SECOND, addr, ops),
};

fn block(addr: u8, register: u8, [a, b, c]: [u8; 3]) -> Op {
    Op::I2cWrite {
        addr,
        data: vec![register, a, b, c],
    }
}

fn question(addr: u8, cmd: u8) -> Op {
    Op::ReadI2cBlock { addr, cmd, len: 3 }
}

/// The allow-list, one block at a time: the mode with values Candela gives, a colour, or
/// the read of a register it asks for.
fn allowed(registers: &Registers, addr: u8, ops: &[Op]) -> bool {
    let [op] = ops else {
        return false;
    };
    let known = match op {
        Op::I2cWrite { data, .. } => match data[..] {
            [MODE, mode, bright, speed] => {
                [STATIC, BREATHING, RAINBOW, METEOR, CYCLE].contains(&mode)
                    && bright > 0x00
                    && speed <= SLOWEST
            }
            [register, _, _, _] => registers.colours.contains(&register),
            _ => false,
        },
        Op::ReadI2cBlock { cmd, .. } => {
            let asked = [READ + MODE, registers.identity, registers.follows];
            *op == question(addr, *cmd) && (asked.contains(cmd) || registers.shows.contains(cmd))
        }
        _ => false,
    };
    known && op.addr() == addr
}

fn read(link: &Link, register: u8) -> DeviceResult<[u8; 3]> {
    let bytes = link.read(vec![question(link.addr, register)])?;
    let whole = <[u8; 3]>::try_from(bytes);
    whole.map_err(|_| DeviceError::Protocol("a short answer".into()))
}

struct RedDevil {
    addr: u8,
    registers: &'static Registers,
    /// Whether it can follow the motherboard's header: the RX 5700 has no such setting.
    can_follow: bool,
}

impl RedDevil {
    /// Whether the motherboard has the lights.
    fn follows(&self, link: &Link) -> DeviceResult<bool> {
        Ok(self.can_follow && read(link, self.registers.follows)? != [0x00; 3])
    }

    /// Fails while the motherboard has the lights, or when that can't be read.
    fn is_candelas(&self, link: &Link) -> DeviceResult<()> {
        if self.follows(link)? {
            return Err(DeviceError::Io(format!(
                "{FOLLOWS}; Candela sends nothing while it does"
            )));
        }
        Ok(())
    }

    fn colour(&self, c: Rgb) -> Vec<Vec<Op>> {
        self.registers
            .colours
            .map(|register| vec![block(self.addr, register, [c.r, c.g, c.b])])
            .into()
    }

    /// The colour blocks it has in `mode`, as far as it tells.
    fn shown(&self, link: &Link, mode: u8) -> DeviceResult<Vec<Vec<Op>>> {
        // While an effect plays, the LEDs may tell what they show at the moment (question
        // 50): a colour of the effect's own, or the dark between two breaths.
        if ![STATIC, BREATHING, METEOR].contains(&mode) {
            return Ok(Vec::new());
        }
        let Registers { colours, shows, .. } = self.registers;
        let shown: DeviceResult<Vec<[u8; 3]>> = shows.clone().map(|r| read(link, r)).collect();
        let shown = shown?;
        // Either each register tells its own colour, or the LEDs theirs, and nothing says
        // which of the two registers one of them goes by.
        if shown.len() > colours.len() && shown.windows(2).any(|two| two[0] != two[1]) {
            return Ok(Vec::new());
        }
        let has = colours.iter().zip(shown);
        Ok(has
            .filter(|(_, c)| mode == STATIC || *c != [0x00; 3])
            .map(|(&register, c)| vec![block(self.addr, register, c)])
            .collect())
    }
}

const FOLLOWS: &str = "it follows the motherboard's ARGB header";

impl Lighting for RedDevil {
    fn show(&self, colours: &[Rgb], _shown: Option<&[Rgb]>) -> Vec<Vec<Op>> {
        let c = colours.first().copied().unwrap_or(Rgb::BLACK);
        let still = block(self.addr, MODE, [STATIC, FULL, USUAL]);
        [vec![vec![still]], self.colour(c)].concat()
    }

    fn own_effects(&self) -> Vec<OwnEffect> {
        vec![
            own(OwnKind::Breathing, 1),
            own(OwnKind::Cycle, 0),
            own(OwnKind::RainbowWave, 0),
            own(OwnKind::Chase, 1),
        ]
    }

    /// It knows no direction. An effect without a colour leaves the colour as it is.
    fn play(&self, kind: OwnKind, play: &OwnPlay) -> Vec<Vec<Op>> {
        let steps = |seconds: f32| {
            let steps = (seconds / STEP - 1.0).round();
            steps.clamp(0.0, f32::from(SLOWEST)) as u8
        };
        let guessed = speed(kind, play.round, [SLOWEST, USUAL, 0x00]);
        let (mode, speed) = match kind {
            OwnKind::Breathing => (BREATHING, steps(play.round)),
            OwnKind::Cycle => (CYCLE, steps(play.round / HUES)),
            OwnKind::RainbowWave => (RAINBOW, guessed),
            OwnKind::Chase => (METEOR, guessed),
            _ => return Vec::new(),
        };
        let bright = level(play.brightness, FULL);
        let start = vec![vec![block(self.addr, MODE, [mode, bright, speed])]];
        let colour = play.colours.first().map(|&c| self.colour(c));
        [start, colour.unwrap_or_default()].concat()
    }

    fn keeps_every_change(&self) -> bool {
        true
    }

    /// The mode and two colour blocks.
    fn stored_per_change(&self) -> u32 {
        3
    }

    fn look(&self, link: &Link) -> DeviceResult<Vec<Vec<Op>>> {
        self.is_candelas(link)?;
        let Ok([mode, bright, speed]) = read(link, READ + MODE) else {
            return Ok(Vec::new());
        };
        let mut has = self.shown(link, mode).unwrap_or_default();
        // A still colour has no speed.
        let speed = if mode == STATIC { USUAL } else { speed };
        has.push(vec![block(self.addr, MODE, [mode, bright, speed])]);
        Ok(has)
    }

    fn send(&self, link: &Link, ops: &[Op]) -> DeviceResult<()> {
        self.is_candelas(link)?;
        link.run(ops.to_vec()).map(|_| ())
    }
}

/// Reads who the controller is and whether it is Candela's to light, and builds the
/// device. `Err` is a note for the user. Nothing is written.
pub(crate) fn open(
    bus: &SharedBus,
    card: &'static Card,
    key: &str,
    location: &str,
) -> Result<CardLight, String> {
    let addr = card.address;
    let registers = match card.device {
        RX_7900 | RX_9070 => &SECOND,
        _ => &FIRST,
    };
    let link = Link::new(bus, addr, registers.allowed, GAP);
    let identity =
        read(&link, registers.identity).map_err(|e| unidentified(card.name, Some(&e)))?;
    tracing::info!("{} ({location}): identity {identity:02X?}", card.name);
    if !registers.identities.contains(&identity) {
        return Err(unidentified(card.name, None));
    }
    let lighting = RedDevil {
        addr,
        registers,
        can_follow: card.device != RX_5700,
    };
    match lighting.follows(&link) {
        Ok(false) => {}
        Ok(true) => return Err(format!("{}: {FOLLOWS}; left alone", card.name)),
        Err(e) => {
            return Err(format!(
                "{}: whether it follows the motherboard can't be read ({e}); left alone",
                card.name
            ));
        }
    }
    let identified = Identified {
        driver: DRIVER,
        maker: "PowerColor",
        name: card.name,
        key,
        location,
        firmware: None,
        zones: vec![ZoneInfo::new("Card", 1, ZoneLayout::Single)],
        output: STILL,
        clash: conflicts::powercolor_gpu_clash,
    };
    Ok(CardLight::new(identified, link, Box::new(lighting)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::Reply;
    use crate::card_light::testing::{
        Ask, BLUE, RED, Rig, Shows, StandIn, check_a_session, check_own_effects, check_random_runs,
        usual,
    };
    use crate::mock::MockBus;
    use candela_core::Device;
    use candela_core::noise::Rng;
    use std::sync::{Arc, Mutex};
    use std::time::Instant;

    fn find(device: u16, subsystem_device: u16) -> &'static Card {
        let ids = PciIds {
            vendor: 0x1002,
            device,
            subsystem_vendor: 0x148C,
            subsystem_device,
        };
        SUPPORTED.iter().find(|card| card.is(&ids)).unwrap()
    }

    fn rx_6800() -> &'static Card {
        find(0x73BF, 0x2406)
    }

    fn rx_7900() -> &'static Card {
        find(0x744C, 0x2422)
    }

    fn bw(register: u8, bytes: [u8; 3]) -> Op {
        Op::I2cWrite {
            addr: 0x22,
            data: [&[register][..], &bytes].concat(),
        }
    }

    fn br(cmd: u8) -> Op {
        Op::ReadI2cBlock {
            addr: 0x22,
            cmd,
            len: 3,
        }
    }

    /// A card by the description's tables.
    struct Card22 {
        gpu: u16,
        identity: [u8; 3],
        /// What the register for the motherboard's header reads.
        header: Arc<Mutex<[u8; 3]>>,
        mode: [u8; 3],
        colours: [[u8; 3]; 2],
        leds: Leds,
        /// How often it was asked for its mode: an effect runs on in between.
        moment: usize,
        changes: usize,
    }

    /// What becomes of the colours while an effect plays (question 50).
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Leds {
        /// They stay.
        Keep,
        /// An effect in colours of its own leaves the last of them in the registers.
        Forget,
        /// The LEDs of the newer cards tell what they show at the moment.
        Live,
    }

    impl Card22 {
        fn new(card: &Card) -> Self {
            let rx_7900 = card.device == 0x744C;
            Self {
                gpu: card.device,
                identity: [0x01, if rx_7900 { 0x32 } else { 0x05 }, 0x00],
                header: Arc::default(),
                mode: [0x08, 0xFF, 0x32],
                colours: [[1, 2, 3], [4, 5, 6]],
                leds: Leds::Keep,
                moment: 0,
                changes: 0,
            }
        }

        fn is_newer(&self) -> bool {
            [0x744C, 0x7550].contains(&self.gpu)
        }

        /// What an LED tells while its effect plays: the whole card in red, blue or
        /// black in turn, or in the shades of the effect's colour.
        fn at_the_moment(&self, colour: [u8; 3]) -> [u8; 3] {
            match (self.mode[0], self.moment % 3) {
                (0x06 | 0x09, 0) => [0xFF, 0, 0],
                (0x06 | 0x09, 1) => [0, 0, 0xFF],
                (0x06 | 0x09, _) | (0x02 | 0x07, 0) => [0; 3],
                (0x02 | 0x07, 1) => colour.map(|v| v / 3),
                _ => colour,
            }
        }

        fn reads(&mut self, register: u8) -> Option<[u8; 3]> {
            let header = || *self.header.lock().unwrap();
            Some(match (self.is_newer(), register) {
                (_, 0x81) => {
                    self.moment += 1;
                    self.mode
                }
                (false, 0x90) | (true, 0x82) => self.identity,
                (false, 0x8E) => self.colours[0],
                (false, 0x8F) => self.colours[1],
                (false, 0x92) if self.gpu != 0x731F => header(),
                (true, 0x84) => header(),
                // Which of the two colour registers is for which LEDs isn't known.
                (true, 0x90..=0xA7) => {
                    let colour = self.colours[usize::from(register >= 0x9C)];
                    match self.leds {
                        Leds::Live => self.at_the_moment(colour),
                        _ => colour,
                    }
                }
                _ => return None,
            })
        }
    }

    impl StandIn for Card22 {
        fn take(&mut self, op: &Op) -> Result<Reply, String> {
            let data = match op {
                Op::ReadI2cBlock { cmd, len: 3, .. } => {
                    let bytes = self.reads(*cmd).ok_or("no register to read")?;
                    return Ok(Reply::Block(bytes.to_vec()));
                }
                Op::I2cWrite { data, .. } => data,
                _ => return Err("not described".into()),
            };
            if *self.header.lock().unwrap() != [0; 3] {
                return Err("the motherboard has the lights".into());
            }
            let &[register, a, b, c] = data.as_slice() else {
                return Err("not three bytes".into());
            };
            match (self.is_newer(), register) {
                (_, 0x01) if [1, 2, 6, 7, 9].contains(&a) && b > 0 && c <= 0x64 => {
                    self.mode = [a, b, c];
                    if self.leds == Leds::Forget && [6, 9].contains(&a) {
                        self.colours = [[7, 7, 7]; 2];
                    }
                }
                (false, 0x0E) | (true, 0x30) => self.colours[0] = [a, b, c],
                (false, 0x0F) | (true, 0x31) => self.colours[1] = [a, b, c],
                _ => return Err("not described".into()),
            }
            self.changes += 1;
            Ok(Reply::Done)
        }

        fn shows(&self) -> Option<Shows> {
            let [mode, bright, speed] = self.mode;
            let (own, how) = match mode {
                0x01 => (None, vec![bright]),
                0x02 => (Some(OwnKind::Breathing), vec![bright, speed]),
                0x06 => (Some(OwnKind::RainbowWave), vec![bright, speed]),
                0x07 => (Some(OwnKind::Chase), vec![bright, speed]),
                0x09 => (Some(OwnKind::Cycle), vec![bright, speed]),
                _ => return None,
            };
            let [first, second] = self.colours.map(|[r, g, b]| Rgb::new(r, g, b));
            let colours = match mode {
                0x06 | 0x09 => Vec::new(),
                _ if first != second => return None,
                _ => vec![first],
            };
            Some(Shows { own, colours, how })
        }

        fn changes(&self) -> usize {
            self.changes
        }

        /// The LEDs don't tell which of the two colour blocks came. If they tell what they
        /// show at the moment, both may go out, and once more after the error.
        fn unsure(&self) -> usize {
            match (self.is_newer(), self.leds) {
                (false, _) => 0,
                (true, Leds::Live) => 4,
                (true, _) => 1,
            }
        }

        fn spoil(&mut self, random: &mut Rng) {
            let mut any = |n: u64| ((random.next_u64() >> 33) % n) as u8;
            self.mode = [any(10), any(256), any(256)];
            self.colours = [[any(2), 0, 0], [any(2), 0, 0]];
        }
    }

    fn rig(card: &'static Card, leds: Leds) -> Rig {
        let mut stand_in = Card22::new(card);
        stand_in.leds = leds;
        let mut rig = Rig::new(card, stand_in, open);
        rig.dev.start().unwrap();
        rig
    }

    fn ask(rig: &Rig, kind: OwnKind, round: f32) -> Ask {
        let effects = rig.dev.own_effects();
        let effect = effects.iter().find(|e| e.kind == kind).unwrap();
        Ask::Own(OwnPlay {
            round,
            ..usual(effect)
        })
    }

    /// What goes out for it, without what is read.
    fn told(rig: &mut Rig, ask: &Ask) -> Vec<Op> {
        rig.mock.take_log();
        rig.ask(ask).unwrap();
        let log = rig.mock.take_log().into_iter();
        log.filter(Op::is_write).collect()
    }

    /// Golden packets 55 to 58.
    #[test]
    fn golden_packets() {
        for (card, opening, colours) in [
            (rx_6800(), vec![br(0x90), br(0x92)], [0x0E, 0x0F]),
            (
                find(0x731F, 0x2398),
                // An RX 5700 has no such setting.
                vec![br(0x90)],
                [0x0E, 0x0F],
            ),
            (rx_7900(), vec![br(0x82), br(0x84)], [0x30, 0x31]),
            (find(0x7550, 0x2435), vec![br(0x82), br(0x84)], [0x30, 0x31]),
        ] {
            let mut rig = Rig::new(card, Card22::new(card), open);
            assert_eq!(rig.mock.take_log(), opening, "{}", card.name);
            assert_eq!(rig.dev.capabilities().output, STILL);
            // It keeps every change, up to three blocks each: the service's slower pace.
            assert_eq!(rig.dev.still_wear(), candela_core::StillWear::STORES.costing(3));
            rig.dev.start().unwrap();
            assert!(!rig.mock.log().iter().any(Op::is_write), "nothing at start");
            let red = colours.map(|register| bw(register, [0xFF, 0x00, 0x00]));
            let still = rig.still(RED);
            let change = [&[bw(0x01, [0x01, 0xFF, 0x14])], &red[..]].concat();
            assert_eq!(told(&mut rig, &still), change);
            // The colour is there already.
            for (kind, round, mode) in [
                (OwnKind::Breathing, 4.2, 0x02),
                (OwnKind::Chase, 4.0, 0x07),
                (OwnKind::RainbowWave, 4.0, 0x06),
                (OwnKind::Cycle, 50.4, 0x09),
            ] {
                let effect = ask(&rig, kind, round);
                let start = [bw(0x01, [mode, 0xFF, 0x14])];
                assert_eq!(told(&mut rig, &effect), start, "{kind:?}");
            }
            let dark = rig.still(Rgb::BLACK);
            let black = colours.map(|register| bw(register, [0; 3]));
            let change = [&[bw(0x01, [0x01, 0xFF, 0x14])], &black[..]].concat();
            assert_eq!(told(&mut rig, &dark), change, "not switched off");
            rig.assert_clean();
        }
    }

    /// By the preview in PowerColor's program: (speed + 1) x 0.2 s for a breath, and for
    /// each colour of the hue cycle.
    #[test]
    fn seconds_become_speeds() {
        let mut rig = rig(rx_6800(), Leds::Keep);
        for (kind, round, speed) in [
            (OwnKind::Breathing, 0.05, 0x00),
            (OwnKind::Breathing, 4.0, 19),
            (OwnKind::Breathing, 10.0, 49),
            (OwnKind::Breathing, 60.0, 0x64),
            (OwnKind::Cycle, 24.0, 9),
            (OwnKind::Cycle, 3600.0, 0x64),
            (OwnKind::Chase, 16.0, 0x64),
            (OwnKind::Chase, 1.0, 0x00),
        ] {
            let effect = ask(&rig, kind, round);
            let start = &told(&mut rig, &effect)[0];
            let Op::I2cWrite { data, .. } = start else {
                unreachable!()
            };
            assert_eq!(data[3], speed, "{kind:?} in {round} s");
        }
    }

    #[test]
    fn its_own_effects() {
        for card in [rx_6800(), rx_7900(), find(0x731F, 0x2399)] {
            for leds in [Leds::Keep, Leds::Forget, Leds::Live] {
                check_own_effects(rig(card, leds), &[], &[]);
            }
        }
    }

    /// Opened with the wanted lighting, stopped and started: nothing. A change: the blocks
    /// that differ, once.
    #[test]
    fn a_card_is_told_a_change_once() {
        std::thread::scope(|threads| {
            for card in [rx_6800(), rx_7900()] {
                for leds in [Leds::Keep, Leds::Forget] {
                    threads.spawn(move || {
                        let rig = rig(card, leds);
                        let [breathing, cycle, wave, meteor] = [
                            OwnKind::Breathing,
                            OwnKind::Cycle,
                            OwnKind::RainbowWave,
                            OwnKind::Chase,
                        ]
                        .map(|kind| ask(&rig, kind, 4.0));
                        // After an effect in colours of its own nobody knows which one
                        // the card still has.
                        let asks = [
                            (rig.still(BLUE), 2),
                            (rig.still(RED), 2),
                            (breathing, 1),
                            (rig.still(RED), 1),
                            (cycle, 1),
                            (rig.still(RED), 3),
                            (wave, 1),
                            (meteor, 3),
                        ];
                        check_a_session(rig, &asks);
                    });
                }
            }
        });
    }

    #[test]
    fn any_card_shows_what_it_was_told_last() {
        let kinds = [Leds::Keep, Leds::Forget, Leds::Live];
        let cards = SUPPORTED.iter().flat_map(|card| kinds.map(|leds| (card, leds)));
        check_random_runs(cards, |(card, leds)| rig(card, leds));
    }

    fn opened(
        card: &'static Card,
        answer: impl Fn(u8) -> [u8; 3] + Send + 'static,
    ) -> (Vec<Op>, Result<CardLight, String>) {
        let mock = MockBus::new("port");
        mock.attach(0x22, move |op: &Op| match *op {
            Op::ReadI2cBlock { cmd, .. } => Ok(Reply::Block(answer(cmd).to_vec())),
            _ => Ok(Reply::Done),
        });
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x22]).unwrap();
        let dev = open(&bus, card, "pci-01:00.0", "port");
        (mock.log(), dev)
    }

    #[test]
    fn a_card_without_the_identity_is_left_alone() {
        for (card, identity, good) in [
            (rx_6800(), 0x90, vec![[0x01, 0x05, 0x00]]),
            (
                rx_7900(),
                0x82,
                vec![[0x01, 0x05, 0x00], [0x01, 0x32, 0x00]],
            ),
        ] {
            for bytes in [
                [0x01, 0x05, 0x00],
                [0x01, 0x32, 0x00],
                [0x00; 3],
                [0xFF; 3],
                [0x01, 0x05, 0x01],
                [0x05, 0x01, 0x00],
            ] {
                let answer = move |cmd| if cmd == identity { bytes } else { [0; 3] };
                let (log, dev) = opened(card, answer);
                assert!(!log.iter().any(Op::is_write));
                assert_eq!(dev.is_ok(), good.contains(&bytes), "{bytes:02X?}");
                if let Err(note) = dev {
                    assert!(note.ends_with("left alone"), "{note}");
                    assert_eq!(log, [br(identity)]);
                }
            }
        }
        let mock = MockBus::new("port");
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x22]).unwrap();
        assert!(open(&bus, rx_6800(), "k", "port").is_err());
        assert_eq!(mock.log(), [br(0x90)]);
    }

    /// As PowerColor's program and OpenRGB set it, and anything else that isn't "no".
    #[test]
    fn a_card_that_follows_the_motherboard_is_left_alone() {
        for (card, identity, header) in [(rx_6800(), 0x90, 0x92), (rx_7900(), 0x82, 0x84)] {
            for follows in [[1, 1, 1], [1, 0, 1], [0, 0, 1], [0xFF; 3]] {
                let (log, dev) = opened(card, move |cmd| match cmd {
                    _ if cmd == identity => [0x01, 0x05, 0x00],
                    _ if cmd == header => follows,
                    _ => [0; 3],
                });
                let note = dev.err().unwrap();
                assert!(note.contains("follows the motherboard") && note.ends_with("left alone"));
                assert_eq!(log, [br(identity), br(header)]);
            }

            // It begins to later: at the start, or before any block of a change.
            let stand_in = Card22::new(card);
            let follows = Arc::clone(&stand_in.header);
            let mut rig = Rig::new(card, stand_in, open);
            let set = |on: bool| *follows.lock().unwrap() = [u8::from(on); 3];
            set(true);
            let error = rig.dev.start().unwrap_err().to_string();
            assert!(error.contains("follows the motherboard"), "{error}");
            set(false);
            rig.dev.start().unwrap();
            let (red, blue) = (rig.still(RED), rig.still(BLUE));
            rig.ask(&red).unwrap();
            set(true);
            rig.mock.take_log();
            for _ in 0..2 {
                assert!(rig.ask(&blue).is_err());
            }
            rig.dev.stop().unwrap();
            assert!(!rig.mock.take_log().iter().any(Op::is_write));
            set(false);
            rig.dev.start().unwrap();
            rig.ask(&blue).unwrap();
            assert_eq!(rig.shows().unwrap().colours, [BLUE]);
            rig.assert_clean();
        }
        // The colour of an LED sits in the other generation's register.
        assert!(!allowed(&FIRST, 0x22, &[br(0x84)]));
        assert!(!allowed(&SECOND, 0x22, &[br(0x92 + 0x20)]));
        // Not to be read before every block means a change could go to a card that isn't
        // Candela's: it is.
        let mut rig = rig(rx_6800(), Leds::Keep);
        rig.mock.take_log();
        let red = rig.still(RED);
        rig.ask(&red).unwrap();
        let log = rig.mock.take_log();
        for (at, _) in log.iter().enumerate().filter(|(_, op)| op.is_write()) {
            assert_eq!(log[at - 1], br(0x92));
        }
    }

    /// 50 ms after every block, a read one too.
    #[test]
    fn the_controller_gets_its_pauses() {
        let mock = MockBus::new("port");
        let times: Arc<Mutex<Vec<Instant>>> = Arc::default();
        let log = Arc::clone(&times);
        let mut stand_in = Card22::new(rx_6800());
        mock.attach(0x22, move |op: &Op| {
            log.lock().unwrap().push(Instant::now());
            Ok(stand_in.take(op).unwrap())
        });
        let bus = SharedBus::spawn(Box::new(mock), &[0x22]).unwrap();
        let mut dev = open(&bus, rx_6800(), "k", "port").unwrap();
        dev.start().unwrap();
        dev.write_frame(&[RED]).unwrap();
        for pair in times.lock().unwrap().windows(2) {
            assert!(pair[1] - pair[0] >= Duration::from_millis(50));
        }
    }

    /// Every register with every value: no "off", no single LED, no following, and none of
    /// the other generation's registers.
    #[test]
    fn nothing_outside_the_allow_list_goes_out() {
        for (registers, colours, reads) in [
            (&FIRST, 0x0E..=0x0F, vec![0x81, 0x8E, 0x8F, 0x90, 0x92]),
            (
                &SECOND,
                0x30..=0x31,
                [&[0x81, 0x82, 0x84][..], &(0x90..=0xA7).collect::<Vec<u8>>()].concat(),
            ),
        ] {
            let goes = |op: Op| allowed(registers, 0x22, &[op]);
            for register in 0..=0xFF {
                for value in 0..=0xFF {
                    let colour = colours.contains(&register);
                    let mode = register == 0x01 && [1, 2, 6, 7, 9].contains(&value);
                    assert_eq!(goes(bw(register, [value, 0xFF, 0x14])), mode || colour);
                    let speed = register == 0x01 && value <= 0x64;
                    assert_eq!(goes(bw(register, [0x01, 0xFF, value])), speed || colour);
                    let bright = register == 0x01 && value > 0;
                    assert_eq!(goes(bw(register, [0x02, value, 0x14])), bright || colour);
                    assert!(!goes(Op::WriteByteData {
                        addr: 0x22,
                        cmd: register,
                        value
                    }));
                }
                assert_eq!(goes(br(register)), reads.contains(&register));
                for len in (0..=32).filter(|&len| len != 3) {
                    let data = [&[register], &vec![0x01; len][..]].concat();
                    assert!(!goes(Op::I2cWrite { addr: 0x22, data }));
                    let (addr, cmd) = (0x22, register);
                    assert!(!goes(Op::ReadI2cBlock { addr, cmd, len }));
                }
            }
            let good = bw(0x01, [0x01, 0xFF, 0x14]);
            assert!(!allowed(registers, 0x23, std::slice::from_ref(&good)));
            assert!(
                !allowed(registers, 0x22, &[good.clone(), good]),
                "one by one"
            );
        }
    }
}
