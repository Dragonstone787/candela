//! Palit and Gainward cards, GeForce GTX 16 to RTX 50, and PNY's GeForce RTX 20 and
//! 30 cards with the same controller: one colour for the whole card.
//!
//! **Experimental and untested.** Built in Candela's clean-room process from the
//! protocol called P2 in `docs/protocols/gpu-lighting.md` alone, and since wave 2 the
//! GeForce GTX 10 cards from the one called P1 ([`GTX_10`], at 0x08): still colours,
//! after the text PALIT in their registers.
//!
//! # Protocol
//!
//! One-byte registers at 0x49 on the card's I²C port 1: `60` what the card shows
//! (`00` nothing, `01` the colour it is told, `22` the breathing), `E0` an effect on top
//! of it (`00` none, `01` the hue cycle), `6C` to `6E` red, green and blue, and `6F`
//! the brightness, up to `64`.
//!
//! Register `FB` takes commands, the save and the factory reset among them, and a
//! block that starts below it reaches it too. So nothing but single registers is
//! ever written ([`allowed`]).
//!
//! The card's own effects go out as OpenRGB writes them, and nothing more (the third
//! check, item 57): the breathing as its fade times in `62` to `65`, its two colours
//! from `6C` and from `70`, then `E0: 00`, `60: 22` and `E2: 02`; the hue cycle as
//! `E0: 01`, `60: 01`, the speed in `E2` and the direction in `E1`. The makers' program
//! writes more registers for the breathing, stops what runs first, and has twinkle and
//! two waves besides: none of that goes out.
//!
//! # Which card it is
//!
//! The sixteen bytes from register `F0` hold the text PALIT and the firmware's
//! version, and register `00` reads `00` and `E0` less than `05`, which is OpenRGB's
//! test: a card that fails either gets nothing but these reads. Six of the listed ids
//! are the GPU's own, twice, which other makers' cards carry too: there the text
//! alone says whose controller it is, and NVIDIA's lighting zones stay with a card
//! that lacks it ([`crate::nvidia_illumination`]).
//!
//! Versions 180 and 250 keep a colour in their working memory only. Those cards get live lighting, and what they showed before goes back
//! at stop, as far as a public driver writes such values ([`writable`]); a register
//! that held another one is left as Candela left it. Any other version only gets
//! lighting that stands still, or one of its own effects: which it has goes by the
//! chip's type, also in the identity, and the version ([`own_effects`]).
//!
//! # Left out
//!
//! - Colours for each LED: how many a card has, and where, isn't known.
//! - A card that its maker's driver hands to Windows' Dynamic Lighting is left to
//!   Windows. That driver shows as a HID device ([`lit_by_windows`]), which the
//!   service looks for.

use crate::bus::{Op, SharedBus};
use crate::card_light::{
    Card, CardLight, Identified, LIVE, Lighting, Link, STILL, own, register_reads,
    register_writes, speed, unidentified,
};
use crate::conflicts;
use crate::pci::PciIds;
use candela_core::{OwnEffect, OwnKind, OwnPlay, Rgb, ZoneInfo, ZoneLayout};
use std::time::Duration;

mod gtx_10;

pub use gtx_10::CARDS as GTX_10;

/// The lists of the older families, next to [`SUPPORTED`].
pub const OLDER: &[&[Card]] = &[GTX_10];

/// Driver name, used in device ids and `disabled_drivers`.
pub const DRIVER: &str = "palit_gpu";

const NVIDIA: u16 = 0x10DE;
/// The card makers' PCI subsystem vendor ids.
const PALIT: u16 = 0x1569;
const GAINWARD: u16 = 0x10B0;
const PNY: u16 = 0x196E;

const ADDRESS: u8 = 0x49;

const EFFECT: u8 = 0xE0;
const DIRECTION: u8 = 0xE1;
const EFFECT_SPEED: u8 = 0xE2;
const CONTROL: u8 = 0x60;
const RED: u8 = 0x6C;
const GREEN: u8 = 0x6D;
const BLUE: u8 = 0x6E;
const BRIGHTNESS: u8 = 0x6F;
/// Full brightness.
const FULL: u8 = 0x64;
/// The breathing's two fade times, low byte first: the low bytes, then the high ones.
const FADE: [u8; 4] = [0x62, 0x64, 0x63, 0x65];
/// The breathing's second colour, red, green and blue.
const SECOND: [u8; 3] = [0x70, 0x71, 0x72];

/// Where the identity starts, and its length.
const IDENTITY: u8 = 0xF0;
const IDENTITY_LEN: usize = 16;
/// OpenRGB's test of the chip: this register reads 0x00, and [`EFFECT`] less than
/// [`FIRST_UNKNOWN`].
const ZERO: u8 = 0x00;
const FIRST_UNKNOWN: u8 = 0x05;

/// The value of [`CONTROL`] for the breathing.
const BREATHES: u8 = 0x22;
/// The seconds of one round of the breathing are two of its fades and two holds of
/// 100 ms: worked out, not measured (section 4). The fades it takes, in ms.
const FADES: std::ops::RangeInclusive<u16> = 0x000A..=0x1324;
/// The effects' numbers in [`EFFECT`]: the hue cycle, and the strobe, which a public
/// driver writes too and which a card may be given back.
const CYCLE: u8 = 0x01;
const STROBE: u8 = 0x02;

/// The registers that say what the card shows, in the order they are written.
const STATE: [u8; 6] = [EFFECT, CONTROL, RED, BLUE, GREEN, BRIGHTNESS];

/// The firmware versions known not to save the colours they are told.
const UNSAVED: [&str; 2] = ["180", "250"];

const fn card(device: u16, subsystem_vendor: u16, subsystem: u16, name: &'static str) -> Card {
    Card {
        name,
        vendor: NVIDIA,
        device,
        subsystem_vendor,
        subsystem,
        address: ADDRESS,
    }
}

/// The cards Candela drives (section 2).
#[rustfmt::skip]
pub const SUPPORTED: &[Card] = &[
    card(0x2203, PALIT, 0xF294, "Palit GeForce RTX 3090 Ti"),
    card(0x2204, PALIT, 0x2204, "Palit GeForce RTX 3090"),
    card(0x2204, PALIT, 0xF278, "Palit GeForce RTX 3090"),
    card(0x2206, PALIT, 0x2206, "Palit GeForce RTX 3080"),
    card(0x2206, PALIT, 0xF278, "Palit GeForce RTX 3080"),
    card(0x2208, PALIT, 0x2208, "Palit GeForce RTX 3080 Ti"),
    card(0x2208, PALIT, 0xF278, "Palit GeForce RTX 3080 Ti"),
    card(0x220A, PALIT, 0x220A, "Palit GeForce RTX 3080 12GB"),
    card(0x2216, PALIT, 0x2216, "Palit GeForce RTX 3080"),
    card(0x2216, PALIT, 0xF278, "Palit GeForce RTX 3080"),
    card(0x2482, PALIT, 0x2482, "Palit GeForce RTX 3070 Ti"),
    card(0x2482, PALIT, 0xF278, "Palit GeForce RTX 3070 Ti"),
    card(0x2484, PALIT, 0x2484, "Palit GeForce RTX 3070"),
    card(0x2486, PALIT, 0x2486, "Palit GeForce RTX 3060 Ti"),
    card(0x2488, PALIT, 0x2488, "Palit GeForce RTX 3070"),
    card(0x2488, PALIT, 0xF278, "Palit GeForce RTX 3070"),
    card(0x2489, PALIT, 0x2489, "Palit GeForce RTX 3060 Ti"),
    card(0x2503, PALIT, 0x2503, "Palit GeForce RTX 3060"),
    card(0x2504, PALIT, 0x2504, "Palit GeForce RTX 3060"),
    card(0x2684, PALIT, 0xF296, "Palit GeForce RTX 4090"),
    card(0x2702, PALIT, 0xF298, "Palit GeForce RTX 4080 SUPER"),
    card(0x2704, PALIT, 0xF298, "Palit GeForce RTX 4080"),
    card(0x2705, PALIT, 0xF298, "Palit GeForce RTX 4070 Ti SUPER"),
    card(0x2782, PALIT, 0xF294, "Palit GeForce RTX 4070 Ti"),
    card(0x2782, PALIT, 0xF296, "Palit GeForce RTX 4070 Ti"),
    card(0x2B85, PALIT, 0xF318, "Palit GeForce RTX 5090"),
    card(0x2C02, PALIT, 0xF320, "Palit GeForce RTX 5080"),
    card(0x2C02, PALIT, 0xF322, "Palit GeForce RTX 5080"),
    card(0x2C05, PALIT, 0xF320, "Palit GeForce RTX 5070 Ti"),
    card(0x2C05, PALIT, 0xF322, "Palit GeForce RTX 5070 Ti"),
    card(0x2C05, PALIT, 0xF332, "Palit GeForce RTX 5070 Ti"),
    card(0x2D04, PALIT, 0xF330, "Palit GeForce RTX 5060 Ti"),
    card(0x2F04, PALIT, 0xF324, "Palit GeForce RTX 5070"),
    card(0x1E82, GAINWARD, 0x1E87, "Gainward GeForce RTX 2080"),
    card(0x1E84, GAINWARD, 0x1E84, "Gainward GeForce RTX 2070 SUPER"),
    card(0x2203, GAINWARD, 0xF295, "Gainward GeForce RTX 3090 Ti"),
    card(0x2204, GAINWARD, 0x2204, "Gainward GeForce RTX 3090"),
    card(0x2206, GAINWARD, 0x2206, "Gainward GeForce RTX 3080"),
    card(0x2208, GAINWARD, 0x2208, "Gainward GeForce RTX 3080 Ti"),
    card(0x2482, GAINWARD, 0x2482, "Gainward GeForce RTX 3070 Ti"),
    card(0x2484, GAINWARD, 0x2484, "Gainward GeForce RTX 3070"),
    card(0x2484, GAINWARD, 0xF279, "Gainward GeForce RTX 3070"),
    card(0x2684, GAINWARD, 0xF297, "Gainward GeForce RTX 4090"),
    card(0x2704, GAINWARD, 0xF297, "Gainward GeForce RTX 4080"),
    card(0x2C02, GAINWARD, 0xF323, "Gainward GeForce RTX 5080"),
    card(0x2C05, GAINWARD, 0xF323, "Gainward GeForce RTX 5070 Ti"),
    card(0x2C05, GAINWARD, 0xF333, "Gainward GeForce RTX 5070 Ti"),
    card(0x1E89, PNY, 0x1363, "PNY GeForce RTX 2060"),
    card(0x2204, PNY, 0x136A, "PNY GeForce RTX 3090"),
    card(0x2206, PNY, 0x136B, "PNY GeForce RTX 3080"),
    card(0x2208, PNY, 0x1385, "PNY GeForce RTX 3080 Ti"),
    card(0x2482, PNY, 0x138C, "PNY GeForce RTX 3070 Ti"),
    card(0x2484, PNY, 0x136E, "PNY GeForce RTX 3070"),
    card(0x2488, PNY, 0x138A, "PNY GeForce RTX 3070"),
    card(0x2503, PNY, 0x138E, "PNY GeForce RTX 3060"),
    // The GPU's own ids: the description's sources know Palit's RTX 2070 SUPER
    // JetStream and RTX 3060 Ti Dual by them, Gainward's GTX 1660 SUPER Ghost and
    // RTX 3060 Pegasus, and two cards without a maker.
    card(0x1E81, NVIDIA, 0x1E81, "GeForce RTX 2080 SUPER (Palit or Gainward)"),
    card(0x1E84, NVIDIA, 0x1E84, "GeForce RTX 2070 SUPER (Palit or Gainward)"),
    card(0x1F08, NVIDIA, 0x1F08, "GeForce RTX 2060 (Palit or Gainward)"),
    card(0x21C4, NVIDIA, 0x21C4, "GeForce GTX 1660 SUPER (Palit or Gainward)"),
    card(0x2486, NVIDIA, 0x2486, "GeForce RTX 3060 Ti (Palit or Gainward)"),
    card(0x2503, NVIDIA, 0x2503, "GeForce RTX 3060 (Palit or Gainward)"),
];

/// Whether `ids` is a Palit or Gainward card, for the note naming cards that aren't in
/// [`SUPPORTED`]. Not their RTX 4060, 4070 and 4070 SUPER, which NVIDIA's lighting
/// zones light instead ([`crate::nvidia_illumination`]).
pub fn is_palit_card(ids: &PciIds) -> bool {
    ids.vendor == NVIDIA
        && [PALIT, GAINWARD].contains(&ids.subsystem_vendor)
        && ![0x2882, 0x2786, 0x2783].contains(&ids.device)
}

/// Whether a HID device of this product name is the makers' virtual lighting device,
/// through which Windows' Dynamic Lighting lights a card: Candela then leaves the
/// cards alone. The name is the one Windows shows (section 1); whether the device
/// gives the same one is an open question (section 14).
pub fn lit_by_windows(product: &str) -> bool {
    product
        .trim()
        .eq_ignore_ascii_case("High Performance Graphics Card Device")
}

/// Who made the card, as far as its PCI ids tell.
fn maker(card: &Card) -> &'static str {
    match card.subsystem_vendor {
        PALIT => "Palit",
        GAINWARD => "Gainward",
        PNY => "PNY",
        _ => "Palit, Gainward",
    }
}

/// Whether Candela may write `value` to `register` by itself: the values that a public
/// driver writes there too (item 57).
fn writable(register: u8, value: u8) -> bool {
    match register {
        // None, the hue cycle and the strobe.
        EFFECT => value <= STROBE,
        // Off, the colour it is told, the breathing.
        CONTROL => matches!(value, 0x00 | 0x01 | BREATHES),
        RED | GREEN | BLUE => true,
        BRIGHTNESS => value <= FULL,
        _ => false,
    }
}

/// Whether these are all the registers of the breathing, or of the hue cycle, as
/// [`OneColour::play`] writes them: OpenRGB's, in its order. 0x61, 0x66 to 0x6B and
/// 0x73 to 0x75 are in none, nor are the registers from 0xB0, which only the makers'
/// program writes.
fn starts_an_effect(written: &[(u8, u8)]) -> bool {
    match *written {
        [
            (0x62, a),
            (0x64, b),
            (0x63, c),
            (0x65, d),
            (RED, _),
            (GREEN, _),
            (BLUE, _),
            (0x70, _),
            (0x71, _),
            (0x72, _),
            (EFFECT, 0x00),
            (CONTROL, BREATHES),
            (EFFECT_SPEED, 0x02),
        ] => (a, c) == (b, d) && FADES.contains(&u16::from_le_bytes([a, c])),
        [
            (EFFECT, CYCLE),
            (CONTROL, 0x01),
            (EFFECT_SPEED, speed),
            (DIRECTION, 0x00),
        ] => speed <= 0x0F,
        _ => false,
    }
}

/// The allow-list: the identity's read, reads of OpenRGB's test and of the registers
/// of [`STATE`], these written with values they can have, or a whole effect. No block
/// is written, so none can run into the command register, 0xFB.
fn allowed(addr: u8, ops: &[Op]) -> bool {
    let mut written = Vec::new();
    for op in ops {
        let known = match *op {
            Op::ReadI2cBlock { cmd, len, .. } => (cmd, len) == (IDENTITY, IDENTITY_LEN),
            Op::ReadByteData { cmd, .. } => cmd == ZERO || STATE.contains(&cmd),
            Op::WriteByteData { cmd, value, .. } => {
                written.push((cmd, value));
                true
            }
            _ => false,
        };
        if op.addr() != addr || !known {
            return false;
        }
    }
    written.iter().all(|&(cmd, value)| writable(cmd, value)) || starts_an_effect(&written)
}

/// The firmware's version, three digits, if `identity` is such a controller's.
fn version(identity: &[u8]) -> Option<&str> {
    let version = identity.get(12..15)?;
    let known = identity[6..11] == *b"PALIT" && version.iter().all(u8::is_ascii_digit);
    known.then(|| std::str::from_utf8(version).ok())?
}

/// The effects that a card with this identity has (section 4), of those that some
/// lighting of Candela's stands for and that a public driver writes: no twinkle and no
/// waves since the third check (item 57).
fn own_effects(chip: u8, version: &str) -> Vec<OwnEffect> {
    let version: u16 = version.parse().unwrap_or(0);
    let from_e0 = match chip {
        0 | 1 => false,
        2 if version >= 120 => true,
        3 | 7 if version >= 200 => true,
        6 if version >= 240 => true,
        _ => return Vec::new(),
    };
    let mut effects = vec![own(OwnKind::Breathing, 2)];
    if from_e0 {
        effects.push(own(OwnKind::Cycle, 0).always_bright());
    }
    effects
}

/// The one colour of a card.
struct OneColour {
    addr: u8,
    /// What puts back what the card showed when it was opened, as far as the driver
    /// writes such values.
    before: Vec<(u8, u8)>,
    /// `None` for a card with live lighting.
    effects: Option<Vec<OwnEffect>>,
}

impl Lighting for OneColour {
    fn begin(&self) -> Vec<Vec<Op>> {
        vec![register_writes(
            self.addr,
            &[(EFFECT, 0x00), (CONTROL, 0x01)],
        )]
    }

    /// The brightness goes with the first colour only: it stays.
    fn show(&self, colours: &[Rgb], shown: Option<&[Rgb]>) -> Vec<Vec<Op>> {
        colours
            .iter()
            .map(|c| {
                let mut values = vec![(RED, c.r), (BLUE, c.b), (GREEN, c.g)];
                if shown.is_none() {
                    values.push((BRIGHTNESS, FULL));
                }
                register_writes(self.addr, &values)
            })
            .collect()
    }

    fn end(&self) -> Vec<Vec<Op>> {
        if self.before.is_empty() {
            return Vec::new();
        }
        vec![register_writes(self.addr, &self.before)]
    }

    fn own_effects(&self) -> Vec<OwnEffect> {
        self.effects.clone().unwrap_or_default()
    }

    /// Nothing is stopped first, and nothing waits, as from OpenRGB.
    fn play(&self, kind: OwnKind, play: &OwnPlay) -> Vec<Vec<Op>> {
        let values = match kind {
            OwnKind::Breathing => {
                // One colour goes from and to black, and two into each other: that is
                // a breath for each.
                let many = play.colours.len();
                let breaths = many.max(1) as f32;
                let fade = (play.round * breaths * 1000.0 - 200.0) / 2.0;
                let fade = (fade.max(0.0).round() as u16).clamp(*FADES.start(), *FADES.end());
                let [low, high] = fade.to_le_bytes();
                let fades = FADE.into_iter().zip([low, low, high, high]);
                let mut values: Vec<(u8, u8)> = fades.collect();
                // No brightness of their own goes out: the colours are dimmed.
                let nth = |n: usize| play.colours.get(n).copied().unwrap_or(Rgb::BLACK);
                for (registers, c) in [([RED, GREEN, BLUE], nth(0)), (SECOND, nth(1))] {
                    let c = c.scaled(play.brightness);
                    values.extend(registers.into_iter().zip([c.r, c.g, c.b]));
                }
                values.extend([(EFFECT, 0x00), (CONTROL, BREATHES), (EFFECT_SPEED, 0x02)]);
                values
            }
            OwnKind::Cycle => {
                let speed = speed(kind, play.round, [0x0F, 0x04, 0x00]);
                vec![(EFFECT, CYCLE), (CONTROL, 0x01), (EFFECT_SPEED, speed), (DIRECTION, 0x00)]
            }
            _ => return Vec::new(),
        };
        vec![register_writes(self.addr, &values)]
    }
}

/// Reads who the controller is and what it shows, and builds the device. `Err` is a
/// note for the user. Nothing is written. The GeForce GTX 10 cards go to their own
/// family's code.
pub(crate) fn open(
    bus: &SharedBus,
    card: &'static Card,
    key: &str,
    location: &str,
) -> Result<CardLight, String> {
    if GTX_10.contains(card) {
        return gtx_10::open(bus, card, key, location);
    }
    let addr = card.address;
    let link = Link::new(bus, addr, allowed, Duration::ZERO);
    let question = Op::ReadI2cBlock {
        addr,
        cmd: IDENTITY,
        len: IDENTITY_LEN,
    };
    let identity = link
        .read(vec![question])
        .map_err(|e| unidentified(card.name, Some(&e)))?;
    tracing::info!("{} ({location}): identity {identity:02X?}", card.name);
    let Some(version) = version(&identity) else {
        return Err(unidentified(card.name, None));
    };
    let reads = [&[ZERO][..], &STATE].concat();
    let state = link.read(register_reads(addr, &reads)).map_err(|e| {
        format!(
            "{}: its lighting can't be read ({e}); left alone",
            card.name
        )
    })?;
    tracing::info!("{} ({location}): registers {state:02X?}", card.name);
    // OpenRGB's test too, so that nothing goes where OpenRGB wouldn't write.
    let [0x00, state @ ..] = &state[..] else {
        return Err(unidentified(card.name, None));
    };
    if state[0] >= FIRST_UNKNOWN {
        return Err(unidentified(card.name, None));
    }
    let before: Vec<(u8, u8)> = STATE
        .into_iter()
        .zip(state.iter().copied())
        .filter(|&(reg, value)| writable(reg, value))
        .collect();
    let (output, effects) = if UNSAVED.contains(&version) {
        (LIVE, None)
    } else {
        (STILL, Some(own_effects(identity[5] & 0x1F, version)))
    };
    let identified = Identified {
        driver: DRIVER,
        maker: maker(card),
        name: card.name,
        key,
        location,
        firmware: Some(version.into()),
        zones: vec![ZoneInfo::new("Card", 1, ZoneLayout::Single)],
        output,
        clash: conflicts::palit_gpu_clash,
    };
    let lighting = OneColour {
        addr,
        before,
        effects,
    };
    let light = CardLight::new(identified, link, Box::new(lighting));
    Ok(match state[..] {
        [0x00, 0x01, r, b, g, FULL] => light.found_showing(vec![Rgb::new(r, g, b)]),
        _ => light,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::Reply;
    use crate::card_light::testing::{
        RED as RED_ONLY, Registers, Rig, Shows, StandIn, check_own_effects, check_random_runs,
        usual,
    };
    use crate::mock::MockBus;
    use candela_core::noise::Rng;
    use candela_core::{Device, DeviceError};
    use std::collections::BTreeMap;

    /// The identity of golden packet 31: six bytes, the text, the resting command
    /// register and the version.
    fn identity(version: &[u8; 3]) -> [u8; 16] {
        let mut bytes = [0; 16];
        bytes[6..11].copy_from_slice(&[0x50, 0x41, 0x4C, 0x49, 0x54]);
        bytes[11] = 0x20;
        bytes[12..15].copy_from_slice(version);
        bytes
    }

    /// A card that shows its own effect.
    fn registers(identity: &[u8]) -> Registers {
        let regs = Registers::default();
        regs.set(0xF0, identity);
        for (reg, value) in [
            (0xE0, 1),
            (0x60, 1),
            (0x6C, 1),
            (0x6D, 2),
            (0x6E, 3),
            (0x6F, 0x32),
        ] {
            regs.set(reg, &[value]);
        }
        regs
    }

    fn rig(regs: &Registers) -> (MockBus, Result<CardLight, String>) {
        let mock = MockBus::new("port");
        mock.attach(ADDRESS, regs.clone());
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[ADDRESS]).unwrap();
        let dev = open(&bus, &SUPPORTED[0], "pci-01:00.0", "port");
        (mock, dev)
    }

    fn read_identity() -> Op {
        Op::ReadI2cBlock {
            addr: 0x49,
            cmd: 0xF0,
            len: 16,
        }
    }

    /// The reads of a card that identified itself: register 0x00 for OpenRGB's test
    /// since the third check (item 57), then what it shows.
    fn reads() -> Vec<Op> {
        let state = [0x00, 0xE0, 0x60, 0x6C, 0x6E, 0x6D, 0x6F];
        [vec![read_identity()], register_reads(0x49, &state)].concat()
    }

    fn writes(values: &[(u8, u8)]) -> Vec<Op> {
        register_writes(0x49, values)
    }

    /// Golden packet 16.
    fn static_red() -> Vec<Op> {
        writes(&[
            (0xE0, 0x00),
            (0x60, 0x01),
            (0x6C, 0xFF),
            (0x6E, 0x00),
            (0x6D, 0x00),
            (0x6F, 0x64),
        ])
    }

    /// The identity of a chip of another type.
    fn chip(kind: u8, version: &[u8; 3]) -> [u8; 16] {
        let mut bytes = identity(version);
        // The upper bits don't count.
        bytes[5] = 0x40 | kind;
        bytes
    }

    /// A card by the description's tables, as OpenRGB drives it: whatever only the
    /// makers' program writes is refused.
    struct Palit {
        identity: [u8; 16],
        registers: BTreeMap<u8, u8>,
        changes: usize,
    }

    impl Palit {
        fn new(identity: [u8; 16]) -> Self {
            let shows = [(0xE0, 0x01), (0x60, 0x01), (0x6F, 0x32)];
            Self {
                identity,
                registers: shows.into(),
                changes: 0,
            }
        }

        fn is(&self, register: u8) -> u8 {
            self.registers.get(&register).copied().unwrap_or(0)
        }

        fn colour(&self, first: u8) -> Rgb {
            Rgb::new(self.is(first), self.is(first + 1), self.is(first + 2))
        }

        /// Whether the makers' tool offers the hue cycle for such a chip.
        fn cycles(&self) -> bool {
            let version = &self.identity[12..15];
            let since = match self.identity[5] & 0x1F {
                2 => b"120",
                3 | 7 => b"200",
                6 => b"240",
                _ => b"999",
            };
            version >= since.as_slice()
        }
    }

    impl StandIn for Palit {
        fn take(&mut self, op: &Op) -> Result<Reply, String> {
            let (cmd, value) = match *op {
                Op::ReadI2cBlock {
                    cmd: 0xF0, len: 16, ..
                } => return Ok(Reply::Block(self.identity.to_vec())),
                Op::ReadByteData { cmd, .. } => return Ok(Reply::Byte(self.is(cmd))),
                Op::WriteByteData { cmd, value, .. } => (cmd, value),
                _ => return Err("only single registers".into()),
            };
            let live = [*b"180", *b"250"].iter().any(|v| self.identity[12..15] == *v);
            let openrgbs = match (cmd, value) {
                // A live card gets its earlier lighting back.
                (0xE0, 0x00..=0x02) if live => true,
                (0xE0, 0x00) => true,
                (0xE0, 0x01) => self.cycles(),
                (0x60, 0x00 | 0x01 | 0x22) => true,
                (0x62..=0x65 | 0x6C..=0x6F | 0x70..=0x72 | 0xE2, _) => true,
                (0xE1, 0x00 | 0x01) => true,
                _ => false,
            };
            if !openrgbs {
                return Err("not OpenRGB's".into());
            }
            self.registers.insert(cmd, value);
            self.changes += 1;
            Ok(Reply::Done)
        }

        fn shows(&self) -> Option<Shows> {
            let range = |from: u8, to: u8| -> Vec<u8> { (from..=to).map(|r| self.is(r)).collect() };
            let (own, colours, how) = match (self.is(0x60), self.is(0xE0)) {
                (0x01, 0x00) => (None, vec![self.colour(0x6C)], range(0x6F, 0x6F)),
                (0x22, 0x00) if self.is(0xE2) == 0x02 && range(0x62, 0x63) == range(0x64, 0x65) => {
                    let two = vec![self.colour(0x6C), self.colour(0x70)];
                    (Some(OwnKind::Breathing), two, range(0x62, 0x63))
                }
                (0x01, 0x01) if self.is(0xE1) == 0x00 => {
                    (Some(OwnKind::Cycle), vec![], range(0xE2, 0xE2))
                }
                _ => return None,
            };
            Some(Shows { own, colours, how })
        }

        fn changes(&self) -> usize {
            self.changes
        }

        fn spoil(&mut self, random: &mut Rng) {
            for register in (0x60..=0x75).chain(0xB0..=0xBF).chain(0xE0..=0xE6) {
                self.registers.insert(register, random.next_u64() as u8);
            }
            // The breathing, a strobe or the colour.
            self.registers.insert(0xE0, [0x00, 0x02][random.next_u64() as usize >> 40 & 1]);
            self.registers.insert(0x60, [0x01, 0x22][random.next_u64() as usize >> 40 & 1]);
        }
    }

    /// Chip types and versions with each set of effects. Before the third check those
    /// with 2 here had the rainbow wave, the colour wave and twinkle too (item 57).
    const CHIPS: [(u8, &[u8; 3], usize); 13] = [
        (0, b"260", 1),
        (1, b"110", 1),
        (2, b"119", 0),
        (2, b"120", 2),
        (2, b"175", 2),
        (2, b"200", 2),
        (3, b"199", 0),
        (3, b"200", 2),
        (7, b"230", 2),
        (6, b"239", 0),
        (6, b"240", 2),
        (4, b"260", 0),
        (31, b"260", 0),
    ];

    /// By the chip's type and version, and none for a card with live lighting.
    #[test]
    fn a_card_has_the_effects_of_its_chip() {
        use OwnKind::{Breathing, Cycle};
        let all = [Breathing, Cycle];
        for (kind, version, many) in CHIPS {
            let (_, dev) = rig(&registers(&chip(kind, version)));
            let effects = dev.unwrap().own_effects();
            let kinds: Vec<OwnKind> = effects.iter().map(|e| e.kind).collect();
            assert_eq!(kinds, all[..many], "{kind} {version:?}");
        }
        for version in [b"180", b"250"] {
            let (_, dev) = rig(&registers(&chip(2, version)));
            assert_eq!(dev.unwrap().own_effects(), []);
        }
    }

    #[test]
    fn its_own_effects() {
        for (kind, version) in [(0, b"260"), (2, b"120"), (2, b"175"), (6, b"240")] {
            let rig = Rig::new(&SUPPORTED[0], Palit::new(chip(kind, version)), open);
            check_own_effects(rig, &[], &[]);
        }
    }

    #[test]
    fn any_card_shows_what_it_was_told_last() {
        let chips = CHIPS.map(|(kind, version, _)| chip(kind, version));
        let chips = [&chips[..], &[chip(2, b"180"), chip(3, b"250")]].concat();
        let cards = SUPPORTED.iter().zip(chips.iter().copied().cycle());
        check_random_runs(cards, |(card, chip)| Rig::new(card, Palit::new(chip), open));
    }

    /// OpenRGB's breathing and hue cycle, register after register (item 57). Golden
    /// packets 61 and 62, the makers' program's, no longer go out: the breathing came
    /// after a stop and wrote 22 registers, the hue cycle was a block with 0x1E in 0xE3.
    #[test]
    fn golden_packets_of_its_own_effects() {
        let (mock, dev) = rig(&registers(&chip(2, b"175")));
        let mut dev = dev.unwrap();
        dev.start().unwrap();
        dev.write_frame(&[RED_ONLY]).unwrap();
        let effects = dev.own_effects();
        let mut play = |kind, change: fn(&mut OwnPlay)| {
            let effect = effects.iter().find(|e| e.kind == kind).unwrap();
            let mut play = usual(effect);
            change(&mut play);
            mock.take_log();
            dev.play_own(&play).unwrap();
            mock.take_log()
        };
        let breathing = |fade: [u8; 2], second: [u8; 3]| {
            let [low, high] = fade;
            let [r, g, b] = second;
            writes(&[
                (0x62, low),
                (0x64, low),
                (0x63, high),
                (0x65, high),
                (0x6C, 0xFF),
                (0x6D, 0x00),
                (0x6E, 0x00),
                (0x70, r),
                (0x71, g),
                (0x72, b),
                (0xE0, 0x00),
                (0x60, 0x22),
                (0xE2, 0x02),
            ])
        };
        // Red and black, T = 2800.
        assert_eq!(
            play(OwnKind::Breathing, |play| {
                play.colours.truncate(1);
                play.round = 5.8;
            }),
            breathing([0xF0, 0x0A], [0, 0, 0])
        );
        // Two colours are two breaths: red and blue, T = 1000.
        assert_eq!(
            play(OwnKind::Breathing, |play| play.round = 1.1),
            breathing([0xE8, 0x03], [0, 0, 0xFF])
        );
        // Nothing stops the breathing before the next effect.
        assert_eq!(
            play(OwnKind::Cycle, |_| {}),
            writes(&[(0xE0, 0x01), (0x60, 0x01), (0xE2, 0x04), (0xE1, 0x00)])
        );
        // The way back to the still colour is golden packet 16, from either.
        mock.take_log();
        dev.write_frame(&[RED_ONLY]).unwrap();
        assert_eq!(mock.take_log(), static_red());
        dev.play_own(&usual(&effects[0])).unwrap();
        mock.take_log();
        dev.write_frame(&[RED_ONLY]).unwrap();
        assert_eq!(mock.take_log(), static_red());
    }

    /// Until the third check the breathing came 100 ms after what ran was stopped, and
    /// so did what came after it, as from the makers' program. OpenRGB stops nothing and
    /// waits for nothing (item 57).
    #[test]
    fn nothing_is_stopped_and_nothing_waits() {
        let (mock, dev) = rig(&registers(&chip(2, b"175")));
        let mut dev = dev.unwrap();
        assert_eq!(dev.link.gap, Duration::ZERO);
        dev.start().unwrap();
        for effect in dev.own_effects() {
            dev.play_own(&usual(&effect)).unwrap();
            dev.write_frame(&[RED_ONLY]).unwrap();
        }
        let log = mock.take_log();
        assert!(!log.contains(&writes(&[(0x60, 0x00)])[0]), "{log:02X?}");
    }

    /// Golden packets 31 and 16, on both versions known not to save.
    #[test]
    fn golden_packets() {
        for version in [[0x32, 0x35, 0x30], [0x31, 0x38, 0x30]] {
            let (mock, dev) = rig(&registers(&identity(&version)));
            let mut dev = dev.unwrap();
            assert_eq!(mock.take_log(), reads(), "opening reads");
            assert_eq!(dev.info().id, "palit_gpu:pci-01:00.0");
            assert_eq!(dev.info().vendor, "Palit");
            assert_eq!(
                dev.info().firmware.as_deref().unwrap().as_bytes(),
                version.as_slice()
            );
            assert_eq!((dev.zones().len(), dev.total_leds()), (1, 1));
            assert_eq!(dev.capabilities().output, LIVE);

            dev.start().unwrap();
            dev.write_frame(&[RED_ONLY]).unwrap();
            assert_eq!(mock.take_log(), static_red());
            // Then only colours, and at stop what was there before.
            dev.write_frame(&[Rgb::new(1, 2, 3)]).unwrap();
            assert_eq!(mock.take_log(), writes(&[(0x6C, 1), (0x6E, 3), (0x6D, 2)]));
            dev.write_frame(&[Rgb::new(1, 2, 3)]).unwrap();
            assert_eq!(mock.take_log(), []);
            dev.stop().unwrap();
            assert_eq!(
                mock.take_log(),
                writes(&[
                    (0xE0, 1),
                    (0x60, 1),
                    (0x6C, 1),
                    (0x6E, 3),
                    (0x6D, 2),
                    (0x6F, 0x32)
                ])
            );
        }
    }

    /// Whether another version saves what it is told isn't known.
    #[test]
    fn another_version_is_only_told_new_colours() {
        let regs = registers(&identity(b"260"));
        let (mock, dev) = rig(&regs);
        let mut dev = dev.unwrap();
        assert_eq!(dev.capabilities().output, STILL);
        assert_eq!(mock.take_log(), reads());
        dev.start().unwrap();
        assert_eq!(mock.take_log(), []);
        dev.write_frame(&[RED_ONLY]).unwrap();
        // It may show the breathing: OpenRGB's still colour ends it without a stop
        // since the third check (item 57).
        assert_eq!(mock.take_log(), static_red());
        dev.write_frame(&[RED_ONLY]).unwrap();
        dev.stop().unwrap();
        assert_eq!(mock.take_log(), []);

        // One that kept the colour from the last time isn't told it again.
        for (reg, value) in [(0xE0, 0), (0x60, 1), (0x6F, 0x64)] {
            regs.set(reg, &[value]);
        }
        let (mock, dev) = rig(&regs);
        let mut dev = dev.unwrap();
        mock.take_log();
        dev.start().unwrap();
        dev.write_frame(&[Rgb::new(1, 2, 3)]).unwrap();
        assert_eq!(mock.take_log(), []);
        dev.write_frame(&[RED_ONLY]).unwrap();
        assert_eq!(
            mock.take_log(),
            writes(&[(0x6C, 0xFF), (0x6E, 0), (0x6D, 0)])
        );
    }

    #[test]
    fn a_card_without_the_text_gets_nothing_but_the_read() {
        let mut early = identity(b"250");
        early.rotate_left(1);
        let mut lower = identity(b"250");
        lower[6..11].copy_from_slice(b"palit");
        for bytes in [
            [0x00; 16],
            [0xFF; 16],
            early,
            lower,
            identity(b"25\0"),
            identity(b" 25"),
            identity(&[0xFF; 3]),
        ] {
            let (mock, dev) = rig(&registers(&bytes));
            let note = dev.err().unwrap();
            assert!(note.ends_with("didn't identify itself; left alone"));
            assert_eq!(mock.log(), [read_identity()], "{bytes:02X?}");
        }
        assert_eq!(version(&identity(b"250")[..14]), None, "cut short");
    }

    #[test]
    fn a_card_whose_reads_fail_is_left_alone() {
        for (fails, says) in [(0xF0, "didn't identify itself"), (0x6D, "can't be read")] {
            let mock = MockBus::new("port");
            mock.attach(ADDRESS, registers(&identity(b"250")));
            mock.set_hook(move |op| {
                let read = matches!(*op, Op::ReadI2cBlock { cmd, .. } | Op::ReadByteData { cmd, .. } if cmd == fails);
                read.then(|| Err(DeviceError::Io("no acknowledge".into())))
            });
            let bus = SharedBus::spawn(Box::new(mock.clone()), &[ADDRESS]).unwrap();
            let note = open(&bus, &SUPPORTED[0], "pci-01:00.0", "port")
                .err()
                .unwrap();
            assert!(
                note.contains(says) && note.ends_with("(I/O error: no acknowledge); left alone")
            );
            assert!(mock.log().iter().all(|op| !op.is_write()));
        }
    }

    /// A value that no public driver writes isn't put back: that register is left as
    /// Candela left it, the others go back (item 57). Until the third check nothing went
    /// back then, and an effect from 0xE0 up to 0x07 or a mode in 0x60 up to 0x22 did.
    #[test]
    fn a_state_candela_doesnt_write_isnt_put_back() {
        let all = [(0xE0, 1), (0x60, 1), (0x6C, 1), (0x6E, 3), (0x6D, 2), (0x6F, 0x32)];
        for (reg, value) in [
            (0xE0, 0x03),
            (0xE0, 0x04),
            (0x60, 0x02),
            (0x60, 0x21),
            (0x60, 0x23),
            (0x6F, 0x65),
        ] {
            let regs = registers(&identity(b"250"));
            regs.set(reg, &[value]);
            let (mock, dev) = rig(&regs);
            let mut dev = dev.unwrap();
            dev.start().unwrap();
            dev.write_frame(&[RED_ONLY]).unwrap();
            mock.take_log();
            dev.stop().unwrap();
            let back: Vec<(u8, u8)> = all.into_iter().filter(|&(r, _)| r != reg).collect();
            assert_eq!(mock.log(), writes(&back), "{reg:02X} = {value:02X}");
        }
        // What a public driver writes goes back.
        for (reg, value) in [(0xE0, 0x00), (0xE0, 0x02), (0x60, 0x00), (0x60, 0x22)] {
            let regs = registers(&identity(b"250"));
            regs.set(reg, &[value]);
            let (mock, dev) = rig(&regs);
            let mut dev = dev.unwrap();
            dev.start().unwrap();
            mock.take_log();
            dev.stop().unwrap();
            let back = all.map(|(r, v)| if r == reg { (r, value) } else { (r, v) });
            assert_eq!(mock.log(), writes(&back), "{reg:02X} = {value:02X}");
        }
    }

    /// OpenRGB's test as well as the text (item 57): register 0x00 reads 0x00 and 0xE0
    /// less than 0x05. A card that fails it gets nothing but the reads.
    #[test]
    fn a_card_that_fails_openrgbs_test_is_left_alone() {
        for (reg, value, opens) in [
            (0x00, 0x00, true),
            (0x00, 0x01, false),
            (0x00, 0xFF, false),
            (0xE0, 0x04, true),
            (0xE0, 0x05, false),
            (0xE0, 0x06, false),
            (0xE0, 0x07, false),
            (0xE0, 0x80, false),
            (0xE0, 0xC0, false),
        ] {
            for version in [b"250", b"260"] {
                let regs = registers(&identity(version));
                regs.set(reg, &[value]);
                let (mock, dev) = rig(&regs);
                assert_eq!(mock.take_log(), reads(), "{reg:02X} = {value:02X}");
                match dev {
                    Ok(mut dev) => {
                        assert!(opens, "{reg:02X} = {value:02X}");
                        dev.start().unwrap();
                        dev.write_frame(&[RED_ONLY]).unwrap();
                        assert!(!mock.log().is_empty());
                    }
                    Err(note) => {
                        assert!(!opens, "{reg:02X} = {value:02X}");
                        assert!(note.ends_with("didn't identify itself; left alone"));
                    }
                }
            }
        }
    }

    #[test]
    fn after_a_failed_write_everything_goes_out_again() {
        let (mock, dev) = rig(&registers(&identity(b"250")));
        let mut dev = dev.unwrap();
        dev.start().unwrap();
        dev.write_frame(&[Rgb::WHITE]).unwrap();
        mock.set_hook(|op| {
            op.is_write()
                .then(|| Err(DeviceError::Io("no acknowledge".into())))
        });
        assert!(dev.write_frame(&[RED_ONLY]).is_err());
        mock.clear_hook();
        mock.take_log();
        dev.write_frame(&[RED_ONLY]).unwrap();
        assert_eq!(mock.take_log(), static_red());
    }

    #[test]
    fn nothing_goes_out_while_the_makers_program_runs() {
        let (mock, dev) = rig(&registers(&identity(b"250")));
        let mut dev = dev.unwrap();
        dev.start().unwrap();
        mock.take_log();
        dev.running = Box::new(|| vec!["ThPanel.exe".into()]);
        dev.looked = None;
        assert!(dev.write_frame(&[RED_ONLY]).is_err());
        dev.stop().unwrap();
        assert_eq!(mock.log(), []);
    }

    /// Every register with every value: only the lighting registers' own pass, with
    /// the values that a public driver writes there (item 57; before, 0x60 took
    /// anything up to 0x22, 0xE0 up to 0x07).
    #[test]
    fn nothing_outside_the_allow_list_goes_out() {
        for cmd in 0..=0xFF {
            for value in 0..=0xFF {
                let expected = match cmd {
                    0x60 => [0x00, 0x01, 0x22].contains(&value),
                    0x6C..=0x6E => true,
                    0x6F => value <= 0x64,
                    0xE0 => value <= 2,
                    // 0xFB, the command register, among them.
                    _ => false,
                };
                let op = writes(&[(cmd, value)]);
                assert_eq!(allowed(0x49, &op), expected, "{cmd:02X} = {value:02X}");
            }
        }
        // Behind a good write too, and at another address.
        assert!(!allowed(0x49, &writes(&[(0x6C, 1), (0xFB, 0x53)])));
        assert!(!allowed(0x49, &register_writes(0x48, &[(0x6C, 1)])));
    }

    /// The registers that only the makers' program writes (item 57): the rest of the
    /// breathing's times and the second colour's brightness, and those of the colour
    /// blocks. Not alone, not with the breathing, not with the still colour.
    #[test]
    fn the_makers_own_registers_are_never_written() {
        let lighting = OneColour {
            addr: 0x49,
            before: Vec::new(),
            effects: Some(own_effects(2, "175")),
        };
        let breathing = &lighting.own_effects()[0];
        let start = lighting.play(breathing.kind, &usual(breathing)).pop().unwrap();
        assert!(allowed(0x49, &start));
        let refused = [0x61].into_iter().chain(0x66..=0x6B).chain(0x73..=0x75).chain(0xB0..=0xBF);
        for register in refused {
            for value in 0..=0xFF {
                let one = writes(&[(register, value)]);
                assert!(!allowed(0x49, &one), "{register:02X} = {value:02X}");
                for at in 0..=start.len() {
                    let mut more = start.clone();
                    more.insert(at, one[0].clone());
                    assert!(!allowed(0x49, &more), "{register:02X} at {at}");
                }
                let still = [static_red(), one].concat();
                assert!(!allowed(0x49, &still));
            }
        }
    }

    /// The registers of an effect go out all together, each with a value that the
    /// description has for it, or not at all.
    #[test]
    fn an_effect_goes_out_whole_or_not_at_all() {
        let lighting = OneColour {
            addr: 0x49,
            before: Vec::new(),
            effects: Some(own_effects(2, "175")),
        };
        for effect in &lighting.own_effects() {
            let start = lighting.play(effect.kind, &usual(effect)).pop().unwrap();
            assert!(allowed(0x49, &start));
            let all: Vec<(u8, u8)> = start
                .iter()
                .map(|op| match *op {
                    Op::WriteByteData { cmd, value, .. } => (cmd, value),
                    _ => unreachable!(),
                })
                .collect();
            let special = |register| !writable(register, 0x00);
            for at in 0..all.len() {
                // Without one of the registers that only an effect has, the rest of
                // them may not go out either.
                let mut less = all.clone();
                less.remove(at);
                assert!(!allowed(0x49, &writes(&less)), "{less:02X?}");
                let mut other = all.clone();
                for register in (0..=0xFF).filter(|&register| register != all[at].0) {
                    other[at].0 = register;
                    assert!(!allowed(0x49, &writes(&other)), "{other:02X?}");
                }
                for value in 0..=0xFF {
                    let mut other = all.clone();
                    other[at].1 = value;
                    let fits = match (effect.kind, all[at].0) {
                        // One byte of a fade alone doesn't match the other fade.
                        (OwnKind::Breathing, 0x62..=0x65) => value == all[at].1,
                        (OwnKind::Breathing, 0x6C..=0x72) => true,
                        (OwnKind::Cycle, 0xE2) => value <= 0x0F,
                        _ => value == all[at].1,
                    };
                    let goes = allowed(0x49, &writes(&other));
                    assert_eq!(goes, fits, "{:?}: {:02X} = {value:02X}", effect.kind, all[at].0);
                }
            }
            assert!(all.iter().any(|&(register, _)| special(register)));
            for more in [(0xFB, 0x53), (0xEF, 0x80), (0x6C, 0x01)] {
                let longer = [&all[..], &[more]].concat();
                assert!(!allowed(0x49, &writes(&longer)));
            }
        }
    }

    /// A block could reach the command register: none goes out, from any register,
    /// the maker's own colour block included. Of the reads only the driver's own.
    #[test]
    fn no_block_is_ever_written() {
        let refused = |op: Op| assert!(!allowed(0x49, std::slice::from_ref(&op)), "{op:02X?}");
        let addr = 0x49;
        for cmd in 0..=0xFF {
            for len in 0..=32 {
                refused(Op::WriteBlockData {
                    addr,
                    cmd,
                    data: vec![0x53; len],
                });
                let mut data = vec![0x53; len + 1];
                data[0] = cmd;
                refused(Op::I2cWrite { addr, data });
                if (cmd, len) != (0xF0, 16) {
                    refused(Op::ReadI2cBlock { addr, cmd, len });
                }
            }
            refused(Op::WriteWordData {
                addr,
                cmd,
                value: 0x4153,
            });
            refused(Op::ReadWordData { addr, cmd });
            refused(Op::ReadBlockData { addr, cmd });
            if ![0x00, 0xE0, 0x60, 0x6C, 0x6D, 0x6E, 0x6F].contains(&cmd) {
                refused(Op::ReadByteData { addr, cmd });
            }
        }
        refused(Op::ReadByte { addr });
        refused(Op::I2cRead { addr, len: 16 });
    }

    #[test]
    fn the_list_is_the_descriptions() {
        let of = |vendor: u16| {
            SUPPORTED
                .iter()
                .filter(|c| c.subsystem_vendor == vendor)
                .count()
        };
        assert_eq!(
            [of(0x1569), of(0x10B0), of(0x196E), of(0x10DE)],
            [33, 14, 8, 6]
        );
        assert_eq!(SUPPORTED.len(), 61);
        assert!(
            SUPPORTED
                .iter()
                .all(|c| (c.vendor, c.address) == (0x10DE, 0x49))
        );
        // The ids that say nothing of the maker are the GPU's own, twice.
        for c in SUPPORTED.iter().filter(|c| c.subsystem_vendor == 0x10DE) {
            assert_eq!(c.subsystem, c.device, "{}", c.name);
            assert_eq!(maker(c), "Palit, Gainward");
        }
        let find = |device, subsystem_vendor, subsystem_device| {
            let ids = PciIds {
                vendor: 0x10DE,
                device,
                subsystem_vendor,
                subsystem_device,
            };
            let card = SUPPORTED.iter().find(|c| c.is(&ids));
            (card.map(|c| (c.name, maker(c))), is_palit_card(&ids))
        };
        assert_eq!(
            find(0x2C02, 0x1569, 0xF320),
            (Some(("Palit GeForce RTX 5080", "Palit")), true)
        );
        assert_eq!(
            find(0x2484, 0x10B0, 0xF279),
            (
                Some(("Gainward GeForce RTX 3070", "Gainward")),
                true
            )
        );
        assert_eq!(
            find(0x2204, 0x196E, 0x136A),
            (
                Some(("PNY GeForce RTX 3090", "PNY")),
                false
            )
        );
        // A GTX 1080 (P1) isn't driven; NVIDIA's zones light the RTX 4070.
        assert_eq!(find(0x1B80, 0x10DE, 0x1B80), (None, false));
        assert_eq!(find(0x1B80, 0x1569, 0x1B80), (None, true));
        assert_eq!(find(0x2786, 0x1569, 0xF302), (None, false));
    }

    #[test]
    fn windows_virtual_device_is_known_by_its_name() {
        assert!(lit_by_windows("High Performance Graphics Card Device"));
        assert!(!lit_by_windows("Graphics Card") && !lit_by_windows(""));
    }
}
