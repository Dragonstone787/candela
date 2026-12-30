//! PNY's GeForce RTX 40 XLR8 and RTX 50 ARGB Epic-X cards, a colour for each LED.
//!
//! **Experimental and untested.** Built in Candela's clean-room process from the
//! protocols called N1 and N2 in `docs/protocols/gpu-lighting.md` alone.
//!
//! # Protocol
//!
//! The controller sits at 0x60 on the card's I²C port 1. Its registers take packets
//! of seven bytes:
//!
//! - RTX 40 (N1): `02: 06 FF led 00 R G B` colours one of three LEDs.
//! - RTX 50 (N2): `zone: 09 FF led 00 R G B` colours one LED of a zone, which is
//!   register `04` (front), `02` (arrow) or `0F` (rear logo, its one LED is number 0).
//!   LED 0 in black first puts the zone in this mode.
//! - Both: `register: mode brightness speed way R G B` starts one of the card's own
//!   effects, on RTX 50 cards in the front and the arrow each, in OpenRGB's form only:
//!   no breathing on RTX 50 cards, every wave in its first direction. The rear logo
//!   stands still beside them.
//!
//! A packet to register `03` saves the lighting. It isn't in [`allowed`], and since
//! that only knows whole packets, no longer block can run into the register either.
//! PNY's program streams colours to these cards, which speaks against their being
//! saved, but nobody has shown it: they get still colours and their own effects only.
//!
//! # Which card it is
//!
//! The PCI ids alone, as OpenRGB does ([`board`]): RTX 5080 and 5090 cards have an arrow
//! of 19 LEDs and a rear logo, the other RTX 50 cards an arrow of 17 and no rear logo.
//! Nothing is asked first. PNY's program asks for a board code at register `81`, with a
//! write that no public driver sends (section 11): [`allowed`] refuses that register.
//! A card that doesn't take the first command is left alone until the service starts
//! again ([`LEFT_ALONE`]): the owner of one listed card found no chip at all on its
//! port (issue 5834).

use crate::bus::{Op, SharedBus};
use crate::card_light::{Card, CardLight, Identified, Lighting, Link, STILL, level, own, speed};
use crate::conflicts;
use crate::pci::PciIds;
use candela_core::{
    DeviceError, DeviceResult, OwnEffect, OwnKind, OwnPlay, Rgb, ZoneInfo, ZoneLayout,
};
use std::cell::Cell;
use std::sync::Mutex;
use std::time::Duration;

/// Driver name, used in device ids and `disabled_drivers`.
pub const DRIVER: &str = "pny_gpu";

const NVIDIA: u16 = 0x10DE;
/// PNY's PCI subsystem vendor id.
const PNY: u16 = 0x196E;
const ADDRESS: u8 = 0x60;

const FRONT: u8 = 0x04;
/// The three LEDs of an RTX 40 card, the arrow of an RTX 50 card.
const BACK: u8 = 0x02;
const REAR_LOGO: u8 = 0x0F;

/// How a colour packet starts: RTX 40, RTX 50.
const STATIC: u8 = 0x06;
const PER_LED: u8 = 0x09;

/// How an effect's packet starts.
const BREATHING: u8 = 0x02;
const CYCLE: u8 = 0x03;
const WAVE_40: u8 = 0x04;
const WAVE_50: u8 = 0x0A;

/// The GPUs of the RTX 50 cards with the larger layout.
const RTX_5090: u16 = 0x2B85;
const RTX_5080: u16 = 0x2C02;
/// PNY numbers its cards one after the other: the RTX 50 ones of the list start here.
const FIRST_RTX_50: u16 = 0x1435;

const fn card(device: u16, subsystem: u16, name: &'static str) -> Card {
    Card {
        name,
        vendor: NVIDIA,
        device,
        subsystem_vendor: PNY,
        subsystem,
        address: ADDRESS,
    }
}

/// The cards Candela drives (section 2): those of OpenRGB's two lists, each by its GPU
/// and its subsystem id. Seven more subsystem ids that PNY's program takes on any GPU
/// are in no public driver; they left the list in the third check (item 53).
#[rustfmt::skip]
pub const SUPPORTED: &[Card] = &[
    card(0x2684, 0x13AE, "PNY GeForce RTX 4090"),
    card(0x2684, 0x13D8, "PNY GeForce RTX 4090"),
    card(0x2684, 0x13D9, "PNY GeForce RTX 4090"),
    card(0x2702, 0x1418, "PNY GeForce RTX 4080 SUPER"),
    card(0x2704, 0x13AF, "PNY GeForce RTX 4080"),
    card(0x2704, 0x13BB, "PNY GeForce RTX 4080"),
    card(0x2704, 0x13BC, "PNY GeForce RTX 4080"),
    card(0x2704, 0x13C2, "PNY GeForce RTX 4080"),
    card(0x2705, 0x141C, "PNY GeForce RTX 4070 Ti SUPER"),
    card(0x2782, 0x13B1, "PNY GeForce RTX 4070 Ti"),
    card(0x2782, 0x13B2, "PNY GeForce RTX 4070 Ti"),
    card(0x2782, 0x13D4, "PNY GeForce RTX 4070 Ti"),
    card(0x2782, 0x13D5, "PNY GeForce RTX 4070 Ti"),
    card(RTX_5090, 0x1446, "PNY GeForce RTX 5090"),
    card(RTX_5080, 0x1435, "PNY GeForce RTX 5080"),
    card(0x2C05, 0x143A, "PNY GeForce RTX 5070 Ti"),
    card(0x2C05, 0x143B, "PNY GeForce RTX 5070 Ti"),
    card(0x2C05, 0x144A, "PNY GeForce RTX 5070 Ti"),
    card(0x2D04, 0x143E, "PNY GeForce RTX 5060 Ti"),
    card(0x2F04, 0x1439, "PNY GeForce RTX 5070"),
];

/// Whether `ids` is a PNY card with an RTX 40 or 50 GPU (their ids start here), for the
/// note naming cards that aren't in [`SUPPORTED`]. NVIDIA's own zones light some of the
/// older ones ([`crate::nvidia_illumination`]), so they get none.
pub fn is_pny_card(ids: &PciIds) -> bool {
    ids.vendor == NVIDIA && ids.subsystem_vendor == PNY && ids.device >= 0x2600
}

/// The LEDs of one layout.
struct Board {
    /// How its colour packets start.
    mode: u8,
    /// Each zone's name, its register, and the numbers of its first and last LED there.
    zones: &'static [(&'static str, u8, u8, u8)],
}

const BOARD_40: Board = Board {
    mode: STATIC,
    zones: &[
        ("Fan", BACK, 0, 0),
        ("Right", BACK, 1, 1),
        ("Left", BACK, 2, 2),
    ],
};
/// RTX 5080 and 5090 cards.
const BOARD_50_LARGE: Board = Board {
    mode: PER_LED,
    zones: &[
        ("Front strip", FRONT, 0, 19),
        ("Front logo", FRONT, 20, 23),
        ("Arrow", BACK, 0, 18),
        ("Rear logo", REAR_LOGO, 0, 0),
    ],
};
/// The other RTX 50 cards.
const BOARD_50_SMALL: Board = Board {
    mode: PER_LED,
    zones: &[
        ("Front strip", FRONT, 0, 19),
        ("Front logo", FRONT, 20, 23),
        ("Arrow", BACK, 0, 16),
    ],
};

/// The layout of a listed card, by its GPU as OpenRGB takes it.
fn board(card: &Card) -> &'static Board {
    match card.device {
        RTX_5090 | RTX_5080 => &BOARD_50_LARGE,
        _ if card.subsystem >= FIRST_RTX_50 => &BOARD_50_SMALL,
        _ => &BOARD_40,
    }
}

/// The places (`pci-01:00.0`) of the cards that didn't take their first command: none of
/// them gets another until the service starts again.
static LEFT_ALONE: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn left_alone() -> std::sync::MutexGuard<'static, Vec<String>> {
    LEFT_ALONE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The note for such a card.
fn not_taken(name: &str) -> String {
    format!(
        "{name}: its lighting controller didn't take the first command; Candela leaves the card \
         alone until the service starts again"
    )
}

fn packet(addr: u8, register: u8, [a, b, c, d, e, f, g]: [u8; 7]) -> Op {
    Op::I2cWrite {
        addr,
        data: vec![register, a, b, c, d, e, f, g],
    }
}

fn led(addr: u8, register: u8, mode: u8, number: u8, c: Rgb) -> Op {
    packet(addr, register, [mode, 0xFF, number, 0x00, c.r, c.g, c.b])
}

/// The allow-list. Every transfer is a command by itself: the colour of an LED that
/// exists, or an effect of [`Leds::play`]. Nothing is read, and nothing goes to
/// register `81` (section 11).
fn allowed(addr: u8, ops: &[Op]) -> bool {
    ops.iter().all(|op| {
        let Op::I2cWrite { addr: to, data } = op else {
            return false;
        };
        let &[register, mode, bright, c, d, r, g, b] = data.as_slice() else {
            return false;
        };
        // An RTX 40 card's hue effects have a colour that isn't used.
        let no_colour = |red| (r, g, b) == (red, 0x00, 0x00);
        *to == addr
            && match (register, mode, bright, d) {
                (BACK, STATIC, 0xFF, 0x00) => c <= 2,
                (BACK, PER_LED, 0xFF, 0x00) => c <= 18,
                (FRONT, PER_LED, 0xFF, 0x00) => c <= 23,
                (REAR_LOGO, PER_LED, 0xFF, 0x00) => c == 0,
                (BACK, BREATHING, 0xFF, 0x01) => c <= 0x19,
                (BACK, CYCLE, 1.., 0x00) if no_colour(0xAA) => c <= 0xB2,
                (BACK, WAVE_40, 1.., 0x00) => c <= 0xBF && no_colour(0xAA),
                (FRONT | BACK, CYCLE, 1.., 0x00) => c <= 0x0F && no_colour(0x00),
                (FRONT | BACK, WAVE_50, 1.., 0x00) => c <= 0x46 && no_colour(0x00),
                _ => false,
            }
    })
}

struct Leds {
    addr: u8,
    board: &'static Board,
    name: &'static str,
    /// Where the card is: see [`LEFT_ALONE`].
    key: String,
    /// `None` until the card was sent its first command, then whether it took it.
    took_first: Cell<Option<bool>>,
}

impl Leds {
    fn registers(&self) -> Vec<u8> {
        let mut registers: Vec<u8> = self.board.zones.iter().map(|zone| zone.1).collect();
        registers.dedup();
        registers
    }

    /// Makes an RTX 50 card show the colours that a zone's LEDs are told.
    fn per_led(&self, register: u8) -> Vec<Op> {
        vec![led(self.addr, register, PER_LED, 0, Rgb::BLACK)]
    }
}

impl Lighting for Leds {
    fn begin(&self) -> Vec<Vec<Op>> {
        if self.board.mode != PER_LED {
            return Vec::new();
        }
        self.registers()
            .into_iter()
            .map(|register| self.per_led(register))
            .collect()
    }

    fn show(&self, colours: &[Rgb], shown: Option<&[Rgb]>) -> Vec<Vec<Op>> {
        let leds = self
            .board
            .zones
            .iter()
            .flat_map(|&(_, register, first, last)| (first..=last).map(move |n| (register, n)));
        let mut packets = Vec::new();
        for (at, ((register, number), &c)) in leds.zip(colours).enumerate() {
            if shown.is_some_and(|s| s.get(at) == Some(&c)) {
                continue;
            }
            packets.push(vec![led(self.addr, register, self.board.mode, number, c)]);
        }
        packets
    }

    fn own_effects(&self) -> Vec<OwnEffect> {
        let mut effects = vec![own(OwnKind::Cycle, 0), own(OwnKind::RainbowWave, 0)];
        // Only PNY's program sends an RTX 50 card a breathing (item 55).
        if self.board.mode == STATIC {
            effects.insert(0, own(OwnKind::Breathing, 1));
        }
        effects
    }

    /// The wave goes one way only: the other is PNY's program's alone (item 55).
    fn play(&self, kind: OwnKind, play: &OwnPlay) -> Vec<Vec<Op>> {
        let rtx_40 = self.board.mode == STATIC;
        let at = |speeds| speed(kind, play.round, speeds);
        let bright = level(play.brightness, 0xFF);
        // The breathing has no brightness of its own.
        let c = play.colours.first().copied().unwrap_or(Rgb::WHITE);
        let c = c.scaled(play.brightness);
        let effect = match (kind, rtx_40) {
            (OwnKind::Breathing, true) => {
                let speed = at([0x19, 0x05, 0x00]);
                [BREATHING, 0xFF, speed, 0x01, c.r, c.g, c.b]
            }
            (OwnKind::Cycle, true) => {
                let speed = at([0xB2, 0x00, 0x00]);
                [CYCLE, bright, speed, 0x00, 0xAA, 0x00, 0x00]
            }
            (OwnKind::Cycle, false) => [CYCLE, bright, at([0x0F, 0x02, 0x00]), 0, 0, 0, 0],
            (OwnKind::RainbowWave, true) => {
                let speed = at([0xBF, 0x0F, 0x00]);
                [WAVE_40, bright, speed, 0x00, 0xAA, 0x00, 0x00]
            }
            (OwnKind::RainbowWave, false) => {
                [WAVE_50, bright, at([0x46, 0x18, 0x00]), 0, 0, 0, 0]
            }
            _ => return Vec::new(),
        };
        let zones = self.registers().into_iter();
        let mut commands: Vec<Vec<Op>> = zones
            .filter(|&register| register != REAR_LOGO)
            .map(|register| vec![packet(self.addr, register, effect)])
            .collect();
        // It has no effects here: it stands still in white beside a rainbow.
        if self.board.zones.iter().any(|zone| zone.1 == REAR_LOGO) {
            commands.push(self.per_led(REAR_LOGO));
            commands.push(vec![led(self.addr, REAR_LOGO, PER_LED, 0, c)]);
        }
        commands
    }

    /// The first command that the card doesn't take is the last it gets: the card is
    /// then left alone until the service starts again.
    fn send(&self, link: &Link, ops: &[Op]) -> DeviceResult<()> {
        if self.took_first.get() == Some(false) {
            return Err(DeviceError::NotAnswering(not_taken(self.name)));
        }
        let sent = link.run(ops.to_vec()).map(|_| ());
        // A command that the allow-list refused never reached it.
        if self.took_first.get().is_none() && !ops.is_empty() && allowed(self.addr, ops) {
            self.took_first.set(Some(sent.is_ok()));
            if sent.is_err() {
                left_alone().push(self.key.clone());
                return Err(DeviceError::NotAnswering(not_taken(self.name)));
            }
        }
        sent
    }
}

/// Builds the device from the card's ids: nothing goes out. `Err` is a note for the
/// user, for a card that didn't take its first command since the service started.
pub(crate) fn open(
    bus: &SharedBus,
    card: &'static Card,
    key: &str,
    location: &str,
) -> Result<CardLight, String> {
    if left_alone().iter().any(|place| place == key) {
        return Err(not_taken(card.name));
    }
    let addr = card.address;
    let board = board(card);
    let identified = Identified {
        driver: DRIVER,
        maker: "PNY",
        name: card.name,
        key,
        location,
        firmware: None,
        zones: board
            .zones
            .iter()
            .map(|&(name, _, first, last)| match last - first {
                0 => ZoneInfo::new(name, 1, ZoneLayout::Single),
                more => ZoneInfo::new(name, usize::from(more) + 1, ZoneLayout::Linear),
            })
            .collect(),
        output: STILL,
        clash: conflicts::pny_gpu_clash,
    };
    let leds = Leds {
        addr,
        board,
        name: card.name,
        key: key.to_string(),
        took_first: Cell::new(None),
    };
    let link = Link::new(bus, addr, allowed, Duration::ZERO);
    Ok(CardLight::new(identified, link, Box::new(leds)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::Reply;
    use crate::card_light::testing::{
        Ask, BLUE, RED, Registers, Rig, Shows, StandIn, check_own_effects, check_random_runs,
        usual,
    };
    use crate::mock::MockBus;
    use candela_core::noise::Rng;
    use candela_core::{Device, DeviceError};
    use std::collections::BTreeMap;

    fn find_card(device: u16, subsystem: u16) -> Option<&'static Card> {
        let ids = PciIds {
            vendor: 0x10DE,
            device,
            subsystem_vendor: 0x196E,
            subsystem_device: subsystem,
        };
        SUPPORTED.iter().find(|c| c.is(&ids))
    }

    fn rtx_4090() -> &'static Card {
        find_card(0x2684, 0x13AE).unwrap()
    }

    fn rtx_5080() -> &'static Card {
        find_card(0x2C02, 0x1435).unwrap()
    }

    fn rtx_5070() -> &'static Card {
        find_card(0x2F04, 0x1439).unwrap()
    }

    /// The card at a place of its own, `key`: one that didn't take its first command
    /// stays alone for the whole test run.
    fn rig_at(card: &'static Card, key: &str) -> (MockBus, Result<CardLight, String>) {
        let mock = MockBus::new("port");
        mock.attach(0x60, Registers::default());
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x60]).unwrap();
        (mock.clone(), open(&bus, card, key, "port"))
    }

    fn rig(card: &'static Card) -> (MockBus, Result<CardLight, String>) {
        rig_at(card, "pci-01:00.0")
    }

    /// A register block write: the register, then its bytes.
    fn bw(register: u8, bytes: [u8; 7]) -> Op {
        packet(0x60, register, bytes)
    }

    /// What PNY's program sends before anything else: the question for the board code
    /// (section 11).
    fn question() -> [Op; 2] {
        [
            Op::I2cWrite {
                addr: 0x60,
                data: vec![0x81, 0, 0, 0, 0, 0, 0, 0],
            },
            Op::ReadI2cBlock {
                addr: 0x60,
                cmd: 0x81,
                len: 8,
            },
        ]
    }

    /// Golden packet 17. Golden packet 32, the question for the board code, no longer
    /// goes out (item 54): the card is opened without a transfer.
    #[test]
    fn golden_packets_rtx_40() {
        let (mock, dev) = rig(rtx_4090());
        let mut dev = dev.unwrap();
        assert!(mock.log().is_empty(), "nothing when it is opened");
        let zones: Vec<_> = dev
            .zones()
            .iter()
            .map(|z| (z.name.as_str(), z.led_count))
            .collect();
        assert_eq!(zones, [("Fan", 1), ("Right", 1), ("Left", 1)]);
        assert_eq!(dev.capabilities().output, STILL);
        // Whether it keeps a change isn't known: the usual pace.
        assert_eq!(dev.still_wear(), candela_core::StillWear::MAY_STORE);
        dev.start().unwrap();
        assert!(mock.log().is_empty(), "nothing at start");
        dev.write_frame(&[RED; 3]).unwrap();
        assert_eq!(
            mock.take_log(),
            [
                bw(0x02, [0x06, 0xFF, 0x00, 0x00, 0xFF, 0x00, 0x00]),
                bw(0x02, [0x06, 0xFF, 0x01, 0x00, 0xFF, 0x00, 0x00]),
                bw(0x02, [0x06, 0xFF, 0x02, 0x00, 0xFF, 0x00, 0x00]),
            ]
        );
        // Then only what changes, and nothing at stop.
        dev.write_frame(&[RED, BLUE, RED]).unwrap();
        dev.write_frame(&[RED, BLUE, RED]).unwrap();
        assert_eq!(
            mock.take_log(),
            [bw(0x02, [0x06, 0xFF, 0x01, 0x00, 0x00, 0x00, 0xFF])]
        );
        dev.stop().unwrap();
        assert!(mock.log().is_empty());
    }

    /// Golden packet 18. Golden packet 33 no longer goes out (item 54), and the rear
    /// logo gets its colour under number 0 alone, as from OpenRGB (item 55): no longer
    /// under 19 too.
    #[test]
    fn golden_packets_rtx_50() {
        let (mock, dev) = rig(rtx_5080());
        let mut dev = dev.unwrap();
        assert!(mock.log().is_empty(), "nothing when it is opened");
        dev.start().unwrap();
        assert!(mock.log().is_empty(), "nothing at start");
        let mut colours = [Rgb::BLACK; 44];
        colours[20] = RED;
        colours[43] = BLUE;
        dev.write_frame(&colours).unwrap();
        let log = mock.take_log();
        // Each zone goes into per-LED mode once, before the colours.
        assert_eq!(
            log[..3],
            [0x04, 0x02, 0x0F].map(|zone| bw(zone, [0x09, 0xFF, 0, 0, 0, 0, 0]))
        );
        assert_eq!(log.len(), 3 + 24 + 19 + 1);
        assert_eq!(
            log[3 + 20],
            bw(0x04, [0x09, 0xFF, 0x14, 0x00, 0xFF, 0x00, 0x00])
        );
        assert_eq!(
            log[3 + 24 + 19],
            bw(0x0F, [0x09, 0xFF, 0x00, 0x00, 0x00, 0x00, 0xFF])
        );
        colours[24] = RED;
        dev.write_frame(&colours).unwrap();
        assert_eq!(
            mock.take_log(),
            [bw(0x02, [0x09, 0xFF, 0x00, 0x00, 0xFF, 0x00, 0x00])],
            "only the LED that changed"
        );
        dev.stop().unwrap();
        assert!(mock.log().is_empty());
    }

    /// What a register's LEDs do.
    enum Zone {
        /// Each shows the colour it was told, if it was told one.
        Leds(Vec<Option<Rgb>>),
        Plays([u8; 7]),
    }

    /// A card by the description's tables, as OpenRGB drives it: an RTX 50 card has
    /// the layout of its GPU (section 4, corrected), and whatever only PNY's program
    /// sends is refused.
    struct Pny {
        rtx_40: bool,
        /// An RTX 5080 or 5090.
        large: bool,
        zones: BTreeMap<u8, Zone>,
        changes: usize,
    }

    impl Pny {
        fn new(card: &Card) -> Self {
            let mut stand_in = Self {
                rtx_40: card.name.contains("RTX 40"),
                large: card.name.contains("RTX 5080") || card.name.contains("RTX 5090"),
                zones: BTreeMap::new(),
                changes: 0,
            };
            stand_in.spoil(&mut Rng::new(1));
            stand_in
        }

        /// How many LEDs a register has.
        fn leds(&self) -> &'static [(u8, usize)] {
            match (self.rtx_40, self.large) {
                (true, _) => &[(0x02, 3)],
                (false, true) => &[(0x04, 24), (0x02, 19), (0x0F, 1)],
                (false, false) => &[(0x04, 24), (0x02, 17)],
            }
        }

        fn told(&mut self, register: u8, block: [u8; 7]) -> Result<(), String> {
            let rtx_40 = self.rtx_40;
            let [mode, bright, speed, sub, r, g, b] = block;
            let leds = self.leds().iter().find(|leds| leds.0 == register);
            let &(_, leds) = leds.ok_or("no such zone")?;
            let zone = self.zones.get_mut(&register).unwrap();
            if mode == if rtx_40 { 0x06 } else { 0x09 } {
                if (bright, sub) != (0xFF, 0x00) {
                    return Err("not a still colour".into());
                }
                // An RTX 50 card has to be told to show its LEDs' own colours first.
                let enters = rtx_40 || block[2..] == [0; 5];
                if enters && matches!(zone, Zone::Plays(_)) {
                    *zone = Zone::Leds(vec![None; leds]);
                }
                let Zone::Leds(shown) = zone else {
                    return Err("not in per-LED mode".into());
                };
                let at = usize::from(speed);
                *shown.get_mut(at).ok_or("no such LED")? = Some(Rgb::new(r, g, b));
                return Ok(());
            }
            let colour = [r, g, b];
            let fits = match (rtx_40, mode) {
                (true, 0x02) => speed <= 0x19 && (bright, sub) == (0xFF, 0x01),
                (true, 0x03) => speed <= 0xB2 && sub == 0x00 && colour == [0xAA, 0, 0],
                (true, 0x04) => speed <= 0xBF && sub == 0x00 && colour == [0xAA, 0, 0],
                (false, 0x03) => speed <= 0x0F && sub == 0x00 && colour == [0; 3],
                (false, 0x0A) => speed <= 0x46 && sub == 0x00 && colour == [0; 3],
                _ => false,
            };
            if !fits || register == 0x0F {
                return Err("not OpenRGB's".into());
            }
            *zone = Zone::Plays(block);
            Ok(())
        }
    }

    impl StandIn for Pny {
        fn take(&mut self, op: &Op) -> Result<Reply, String> {
            let Op::I2cWrite { data, .. } = op else {
                return Err("nothing is read".into());
            };
            let block = data[1..].try_into().map_err(|_| "not seven bytes")?;
            self.told(data[0], block)?;
            self.changes += 1;
            Ok(Reply::Done)
        }

        fn shows(&self) -> Option<Shows> {
            let mut plays = Vec::new();
            let mut colours = Vec::new();
            for &(register, _) in self.leds() {
                match &self.zones[&register] {
                    Zone::Plays(block) => plays.push(*block),
                    Zone::Leds(leds) => {
                        let leds: Vec<Rgb> = leds.iter().copied().collect::<Option<_>>()?;
                        colours.extend(leds);
                    }
                }
            }
            let Some(&block) = plays.first() else {
                return Some(Shows {
                    own: None,
                    colours,
                    how: Vec::new(),
                });
            };
            // Every zone plays it, but for the rear logo.
            let zones = if self.rtx_40 { 1 } else { 2 };
            if plays != vec![block; zones] {
                return None;
            }
            let [mode, bright, speed, sub, r, g, b] = block;
            let (own, played) = match mode {
                0x02 => (OwnKind::Breathing, vec![Rgb::new(r, g, b)]),
                0x03 => (OwnKind::Cycle, Vec::new()),
                0x04 | 0x0A => (OwnKind::RainbowWave, Vec::new()),
                _ => return None,
            };
            let logo = colours.iter().flat_map(|c| [c.r, c.g, c.b]);
            Some(Shows {
                own: Some(own),
                colours: played,
                how: [bright, speed, sub].into_iter().chain(logo).collect(),
            })
        }

        fn changes(&self) -> usize {
            self.changes
        }

        fn spoil(&mut self, random: &mut Rng) {
            for &(register, _) in self.leds() {
                // "Flash", or the burst of an RTX 50 card.
                let speed = random.next_u64() as u8;
                let plays = [0x05, 0xFF, speed, 0x01, 1, 2, 3];
                self.zones.insert(register, Zone::Plays(plays));
            }
        }
    }

    /// A card that took its first command already, as every card of these checks does:
    /// one that doesn't is left alone (see the test after these).
    fn started_rig(card: &'static Card) -> Rig {
        let mut rig = Rig::new(card, Pny::new(card), open);
        rig.dev.start().unwrap();
        rig.ask(&rig.still(RED)).unwrap();
        rig
    }

    /// The wave goes one way only: the other is no longer sent (item 55).
    #[test]
    fn its_own_effects() {
        for card in [rtx_4090(), rtx_5080(), rtx_5070()] {
            check_own_effects(started_rig(card), &[], &[]);
        }
    }

    /// Only PNY's program sends an RTX 50 card a breathing (item 55).
    #[test]
    fn an_rtx_50_card_has_no_breathing() {
        let effects = |card| {
            let (_, dev) = rig(card);
            let effects = dev.unwrap().own_effects();
            effects.iter().map(|e| e.kind).collect::<Vec<_>>()
        };
        let all = [OwnKind::Breathing, OwnKind::Cycle, OwnKind::RainbowWave];
        assert_eq!(effects(rtx_4090()), all);
        for card in SUPPORTED.iter().filter(|c| c.name.contains("RTX 50")) {
            assert_eq!(effects(card), all[1..], "{}", card.name);
        }
    }

    #[test]
    fn any_card_shows_what_it_was_told_last() {
        check_random_runs(SUPPORTED, started_rig);
    }

    /// Golden packets 63 and 64, but for the breathing of 64, which no longer goes out
    /// (item 55).
    #[test]
    fn golden_packets_of_its_own_effects() {
        let play = |card, kind, round: f32| {
            let (mock, dev) = rig(card);
            let mut dev = dev.unwrap();
            dev.start().unwrap();
            mock.take_log();
            dev.play_own(&OwnPlay {
                id: own(kind, 0).id,
                colours: vec![RED; usize::from(kind == OwnKind::Breathing)],
                round,
                // Not sent any more: the wave goes the first way regardless.
                reverse: true,
                brightness: 1.0,
            })
            .unwrap();
            mock.take_log()
        };
        for (kind, round, block) in [
            (OwnKind::Breathing, 4.0, [2, 0xFF, 5, 1, 0xFF, 0, 0]),
            // OpenRGB's speeds, which are slower than Candela's usual round.
            (OwnKind::Cycle, 13.76, [3, 0xFF, 0x29, 0, 0xAA, 0, 0]),
            (OwnKind::RainbowWave, 7.51, [4, 0xFF, 0x5F, 0, 0xAA, 0, 0]),
        ] {
            let log = play(rtx_4090(), kind, round);
            assert_eq!(log, [bw(0x02, block)]);
        }
        for (kind, round, block) in [
            (OwnKind::Cycle, 10.0, [3, 0xFF, 2, 0, 0, 0, 0]),
            (OwnKind::RainbowWave, 4.0, [0x0A, 0xFF, 0x18, 0, 0, 0, 0]),
        ] {
            let log = play(rtx_5080(), kind, round);
            assert_eq!(log[..2], [bw(0x04, block), bw(0x02, block)]);
            // The rear logo has no effects here: white, under number 0 alone.
            assert_eq!(
                log[2..],
                [
                    bw(0x0F, [9, 0xFF, 0, 0, 0, 0, 0]),
                    bw(0x0F, [9, 0xFF, 0, 0, 0xFF, 0xFF, 0xFF]),
                ]
            );
            // A card without a rear logo.
            let log = play(rtx_5070(), kind, round);
            assert_eq!(log, [bw(0x04, block), bw(0x02, block)]);
        }
    }

    /// As OpenRGB takes it (item 54): RTX 5080 and 5090 cards have an arrow of 19 LEDs
    /// and a rear logo, the other RTX 50 cards an arrow of 17 and no rear logo. Before,
    /// the board code said it.
    #[test]
    fn the_ids_say_which_leds_a_card_has() {
        let zones = |card: &'static Card| -> Vec<(String, usize)> {
            let (mock, dev) = rig(card);
            assert!(mock.log().is_empty());
            dev.unwrap()
                .zones()
                .iter()
                .map(|z| (z.name.clone(), z.led_count))
                .collect()
        };
        let rtx_50 = |arrow: usize, logo: bool| {
            let mut zones = vec![("Front strip", 20), ("Front logo", 4), ("Arrow", arrow)];
            zones.extend(logo.then_some(("Rear logo", 1)));
            zones
                .into_iter()
                .map(|(name, leds)| (name.to_string(), leds))
                .collect::<Vec<_>>()
        };
        let mut large = 0;
        for card in SUPPORTED {
            let zones = zones(card);
            if card.name.contains("RTX 40") {
                assert_eq!(zones.len(), 3, "{}", card.name);
            } else if [0x2B85, 0x2C02].contains(&card.device) {
                assert_eq!(zones, rtx_50(19, true), "{}", card.name);
                large += 1;
            } else {
                assert_eq!(zones, rtx_50(17, false), "{}", card.name);
            }
        }
        assert_eq!(large, 2);
    }

    /// Nothing is asked when a card is opened, and nothing ever goes to register 0x81,
    /// the board code's: the question there is PNY's program's alone (item 54).
    #[test]
    fn no_card_is_asked_anything() {
        for card in SUPPORTED {
            let mut rig = started_rig(card);
            for effect in rig.dev.own_effects() {
                rig.ask(&Ask::Own(usual(&effect))).unwrap();
            }
            rig.dev.stop().unwrap();
            let log = rig.mock.take_log();
            assert!(!log.is_empty());
            for op in log {
                let Op::I2cWrite { data, .. } = &op else {
                    panic!("{op:02X?}: no write");
                };
                assert_ne!(data[0], 0x81, "{op:02X?}");
            }
            rig.assert_clean();
        }
        assert!(!allowed(0x60, &question()[..1]));
        assert!(!allowed(0x60, &question()[1..]));
        assert!(!allowed(0x60, &question()));
    }

    /// Issue 5834: the owner of such a card found no chip on its port. Its first
    /// command is the last it gets until the service starts again, also when the card is
    /// opened afresh (as after a lost bus or a scan).
    #[test]
    fn a_card_that_doesnt_take_its_first_command_is_left_alone() {
        for (card, key) in [(rtx_4090(), "pci-0a:00.0"), (rtx_5080(), "pci-0b:00.0")] {
            let (mock, dev) = rig_at(card, key);
            let mut dev = dev.unwrap();
            mock.set_hook(|_| Some(Err(DeviceError::Io("no acknowledge".into()))));
            dev.start().unwrap();
            let leds = dev.total_leds();
            let first = dev.write_frame(&vec![RED; leds]);
            let Err(DeviceError::NotAnswering(note)) = first else {
                panic!("not left alone: {first:?}");
            };
            assert_eq!(note, not_taken(card.name));
            assert_eq!(mock.take_log().len(), 1, "the first command alone");
            mock.clear_hook();
            assert!(dev.write_frame(&vec![BLUE; leds]).is_err());
            dev.stop().unwrap();
            dev.start().unwrap();
            assert!(dev.write_frame(&vec![BLUE; leds]).is_err());
            let effect = &dev.own_effects()[0];
            assert!(dev.play_own(&usual(effect)).is_err());
            assert_eq!(mock.take_log(), [], "nothing more");
            // Opened again: the same note, without a transfer.
            let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x60]).unwrap();
            assert_eq!(open(&bus, card, key, "port").err(), Some(note));
            assert_eq!(mock.take_log(), []);
        }
        // A card elsewhere is opened as before.
        let (_, dev) = rig_at(rtx_4090(), "pci-0c:00.0");
        assert!(dev.is_ok());
    }

    /// A card that took its first command keeps on as before after a failed write.
    #[test]
    fn a_failed_write_is_followed_by_the_whole_state() {
        let (mock, dev) = rig(rtx_5070());
        let mut dev = dev.unwrap();
        dev.start().unwrap();
        mock.take_log();
        dev.write_frame(&[RED; 41]).unwrap();
        let whole = mock.take_log();
        mock.set_hook(|op| {
            let Op::I2cWrite { data, .. } = op else {
                return None;
            };
            (data[0] == 0x02).then(|| Err(DeviceError::Io("no acknowledge".into())))
        });
        assert!(dev.write_frame(&[BLUE; 41]).is_err());
        mock.clear_hook();
        mock.take_log();
        dev.write_frame(&[RED; 41]).unwrap();
        assert_eq!(mock.take_log(), whole);
    }

    /// Register 3 saves. It can't be written alone, as part of a longer write that
    /// starts before it, nor in any other way.
    #[test]
    fn the_save_register_cannot_be_written() {
        let save = bw(0x03, [0x11, 0x33, 0x55, 0x77, 0xAA, 0xCC, 0xEE]);
        assert!(!allowed(0x60, &[save]));
        let good = [0x06, 0xFF, 0x00, 0x00, 1, 2, 3];
        for register in 0..=3 {
            for len in 0..=32 {
                let mut data = vec![register];
                data.extend(good.iter().cycle().take(len));
                let whole_packet = register == 0x02 && len == 7;
                let write = Op::I2cWrite {
                    addr: 0x60,
                    data: data.clone(),
                };
                assert_eq!(allowed(0x60, &[write]), whole_packet, "{data:02X?}");
                assert!(!allowed(
                    0x60,
                    &[Op::WriteBlockData {
                        addr: 0x60,
                        cmd: register,
                        data: data[1..].to_vec(),
                    }]
                ));
            }
            for value in 0..=0xFF {
                assert!(!allowed(
                    0x60,
                    &[
                        Op::WriteByteData {
                            addr: 0x60,
                            cmd: register,
                            value,
                        },
                        Op::WriteWordData {
                            addr: 0x60,
                            cmd: register,
                            value: u16::from(value),
                        },
                    ]
                ));
            }
        }
    }

    /// The third check took out: the rear logo under 17 and 19, N2's breathing, the
    /// waves' second direction, and register 0x81 (items 54 and 55).
    #[test]
    fn nothing_outside_the_allow_list_goes_out() {
        // Every register with every LED number, in each mode the sources name and two
        // they don't; then every mode.
        let known = |register: u8, mode: u8, number: u8| match (register, mode) {
            (0x02, 0x06) => number < 3,
            (0x02, 0x09) => number < 19,
            (0x04, 0x09) => number < 24,
            (0x0F, 0x09) => number == 0,
            _ => false,
        };
        let goes = |register: u8, mode: u8, number: u8| {
            allowed(0x60, &[bw(register, [mode, 0xFF, number, 0x00, 1, 2, 3])])
        };
        for register in 0..=0xFF {
            for value in 0..=0xFF {
                for mode in (0x00..=0x0A).chain([0x11, 0xFF]) {
                    assert_eq!(
                        goes(register, mode, value),
                        known(register, mode, value),
                        "{register:02X} {mode:02X} {value}"
                    );
                }
                assert_eq!(goes(register, value, 0), known(register, value, 0));
            }
        }
        // The effects, at both sides of each limit.
        let speeds = [
            0x00, 0x0F, 0x10, 0x19, 0x1A, 0x1D, 0x1E, 0x46, 0x47, 0xB2, 0xB3, 0xBF, 0xC0, 0xFF,
        ];
        for register in [0x02, 0x03, 0x04, 0x05, 0x0F, 0x81] {
            for mode in [0x01, 0x02, 0x03, 0x04, 0x05, 0x07, 0x08, 0x0A, 0x0B, 0xFF] {
                for bright in [0x00, 0x01, 0xFF] {
                    for speed in speeds {
                        for sub in [0x00, 0x01, 0x02, 0x03, 0x04, 0x80] {
                            for colour in [[0, 0, 0], [0xAA, 0, 0], [1, 2, 3]] {
                                let [r, g, b] = colour;
                                let zone = register == 0x02 || register == 0x04;
                                let rtx_40 = register == 0x02 && colour == [0xAA, 0, 0];
                                let rtx_50 = zone && colour == [0; 3];
                                let known = match (mode, bright, sub) {
                                    (0x02, 0xFF, 0x01) => register == 0x02 && speed <= 0x19,
                                    (0x03, 1.., 0x00) => {
                                        rtx_40 && speed <= 0xB2 || rtx_50 && speed <= 0x0F
                                    }
                                    (0x04, 1.., 0x00) => rtx_40 && speed <= 0xBF,
                                    (0x0A, 1.., 0x00) => rtx_50 && speed <= 0x46,
                                    _ => false,
                                };
                                let op = bw(register, [mode, bright, speed, sub, r, g, b]);
                                let goes = allowed(0x60, std::slice::from_ref(&op));
                                assert_eq!(goes, known, "{op:02X?}");
                            }
                        }
                    }
                }
            }
        }
        for op in [
            // "Off" isn't used, nor another brightness, nor an effect's direction.
            bw(0x02, [0; 7]),
            bw(0x02, [0x06, 0x80, 0, 0, 1, 2, 3]),
            bw(0x04, [0x09, 0xFF, 0, 1, 1, 2, 3]),
            // N2's breathing, the waves the other way, the rear logo under 17 and 19.
            bw(0x04, [0x02, 0x00, 0x05, 0x03, 0xFF, 0, 0]),
            bw(0x02, [0x02, 0x00, 0x05, 0x03, 0xFF, 0, 0]),
            bw(0x02, [0x04, 0xFF, 0x5F, 0x01, 0xAA, 0, 0]),
            bw(0x04, [0x0A, 0xFF, 0x18, 0x01, 0, 0, 0]),
            bw(0x0F, [0x09, 0xFF, 17, 0, 1, 2, 3]),
            bw(0x0F, [0x09, 0xFF, 19, 0, 1, 2, 3]),
            // The question for the board code, and anything else at 0x81.
            question()[0].clone(),
            question()[1].clone(),
            bw(0x81, [0, 0, 0, 0, 0, 0, 1]),
            Op::I2cWrite {
                addr: 0x61,
                data: vec![0x02, 0x06, 0xFF, 0, 0, 1, 2, 3],
            },
            Op::ReadI2cBlock {
                addr: 0x60,
                cmd: 0x82,
                len: 8,
            },
            Op::ReadByte { addr: 0x60 },
        ] {
            assert!(!allowed(0x60, std::slice::from_ref(&op)), "{op:02X?}");
            let good = bw(0x02, [0x06, 0xFF, 0, 0, 1, 2, 3]);
            assert!(!allowed(0x60, &[good, op]));
        }
    }

    /// OpenRGB's two lists, the same 20 cards (item 53): the seven subsystem ids that
    /// only PNY's program takes, on any GPU, left it.
    #[test]
    fn the_list_is_the_descriptions() {
        assert_eq!(SUPPORTED.len(), 13 + 7);
        // The series by its ids is the one in its name.
        for card in SUPPORTED {
            let rtx_50 = card.name.contains("RTX 50");
            assert!(rtx_50 || card.name.contains("RTX 40"), "{}", card.name);
            assert_eq!(card.subsystem >= FIRST_RTX_50, rtx_50, "{}", card.name);
            let gpu = if rtx_50 {
                0x2B85..=0x2F04
            } else {
                0x2684..=0x2782
            };
            assert!(gpu.contains(&card.device), "{}", card.name);
        }
        for subsystem in [0x13AD, 0x13B0, 0x1419, 0x141D, 0x142F, 0x1434, 0x144B] {
            for gpu in [0x0000, 0x2684, 0x2704, 0x2782, 0x2B85, 0x2C02, 0x2C05, 0x2F04] {
                assert_eq!(find_card(gpu, subsystem), None, "{subsystem:04X}");
            }
        }
        assert_eq!(find_card(0x2704, 0x13AE), None, "a named card's GPU counts");
        // An RTX 30 card, some of which NVIDIA's own zones light: no note for it.
        let old = PciIds {
            vendor: 0x10DE,
            device: 0x2504,
            subsystem_vendor: 0x196E,
            subsystem_device: 0x138E,
        };
        assert!(!is_pny_card(&old));
        assert!(is_pny_card(&PciIds {
            device: 0x2D05,
            ..old
        }));
    }
}
