//! Colorful's cards: GeForce RTX 30 to 50, and the RTX 2070 SUPER Advanced.
//!
//! **Experimental and untested.** Built in Candela's clean-room process from the
//! protocols called C1 and C2 in `docs/protocols/gpu-lighting.md` alone.
//!
//! # RTX 30 to 50 (C1)
//!
//! The controller at 0x61 on the card's I²C port 1 takes packets that start with
//! `AA EF` and end with the 16-bit sum of the bytes before, low byte first:
//!
//! - `81 02` asks what kind of card it is. The answer is read 50 ms later: `AA EF`, the
//!   question, two bytes and the sum. Kind `01 55` has one colour, `01 66` 38 LEDs.
//!   OpenRGB goes by the subsystem id instead: `1200` and `1301` have the LEDs, the
//!   others one colour. Since the third check (item 59) a card is driven only where the
//!   two say the same; it is left alone where they disagree, or the kind is another.
//!   Colorful's program also asks for the firmware's version (`81 01`), which no public
//!   driver does, and Candela no longer.
//! - `12 03 01 FF R G B` is the one colour, at full brightness.
//! - `01 04 88 26` and 38 colours are the LEDs'. That packet has 122 bytes, more than
//!   any other here ([`crate::bus::I2C_WRITE_MAX`]); whether NVIDIA's Linux driver
//!   passes it isn't known (question 33). Nor is it which LED is where.
//!
//! These colours stay in the controller's working memory, so the cards get moving
//! lighting.
//!
//! # RTX 2070 SUPER (C2)
//!
//! The controller at 0x50 takes packets that end with a check byte: `08 00 20 10 R G B`
//! is a still colour, `08 01 32 04 R G B` one that breathes, with OpenRGB's brightness
//! and speed: no other pace goes out, and the colour is dimmed instead (the third
//! check, item 60). The hue cycle (`05 04 32 0A`) is Colorful's program's alone and no
//! longer goes out. A card saves a packet whose first byte has the high bit set.
//! Colorful's program streams the form without it, but nobody has shown that it isn't
//! saved: the card gets still colours and its breathing only.
//!
//! Reading 27 bytes gives `03`, the number of colours, 1 to 7, the mode, the
//! brightness, the speed and the colours. Memory chips sit at this address too and
//! could hold these bytes, so only the two listed cards are asked.
//!
//! # What never goes out
//!
//! Both allow-lists ([`allowed`], [`allowed_rtx_2070`]) build the packet they were
//! given anew and compare it whole, so what saves, erases or starts an update can't
//! pass. The cards keep the last colour when Candela stops.

use crate::bus::{Op, SharedBus};
use crate::card_light::{
    Card, CardLight, Identified, LIVE, Lighting, Link, STILL, own, unidentified,
};
use crate::conflicts;
use crate::pci::PciIds;
use candela_core::{
    DeviceResult, OutputMode, OwnEffect, OwnKind, OwnPlay, Rgb, ZoneInfo, ZoneLayout,
};
use std::time::Duration;

/// Driver name, used in device ids and `disabled_drivers`.
pub const DRIVER: &str = "colorful_gpu";

const NVIDIA: u16 = 0x10DE;
/// Colorful's PCI subsystem vendor id.
const COLORFUL: u16 = 0x7377;
const ADDRESS: u8 = 0x61;
const RTX_2070_ADDRESS: u8 = 0x50;

/// The question for the kind, and the two kinds.
const KIND: u8 = 0x02;
const ONE_COLOUR: [u8; 2] = [0x01, 0x55];
const PER_LED: [u8; 2] = [0x01, 0x66];
const LEDS: usize = 38;
/// The subsystem ids of the cards that OpenRGB gives a colour for each LED.
const PER_LED_CARDS: [u16; 2] = [0x1200, 0x1301];

/// The RTX 2070 SUPER's full brightness (Colorful's program's), and the brightness and
/// speed of its breathing, OpenRGB's.
const RTX_2070_FULL: u8 = 0x20;
const RTX_2070_BREATHING: [u8; 2] = [0x32, 0x04];

const REPLY: usize = 64;
const STATE: usize = 27;
/// Between a question and the read of its answer.
const ANSWER_WAIT: Duration = Duration::from_millis(50);
/// How often the kind is asked for before the card is left alone.
const TRIES: usize = 5;
/// Between two tries. Colorful's program sends no colours faster either.
const GAP: Duration = Duration::from_millis(25);

const fn card(device: u16, subsystem: u16, name: &'static str) -> Card {
    Card {
        name,
        vendor: NVIDIA,
        device,
        subsystem_vendor: COLORFUL,
        subsystem,
        address: ADDRESS,
    }
}

const fn rtx_2070(subsystem: u16, name: &'static str) -> Card {
    Card {
        address: RTX_2070_ADDRESS,
        ..card(0x1E84, subsystem, name)
    }
}

/// The cards Candela drives (section 2).
#[rustfmt::skip]
pub const SUPPORTED: &[Card] = &[
    rtx_2070(0x1401, "Colorful GeForce RTX 2070 SUPER"),
    rtx_2070(0x140A, "Colorful GeForce RTX 2070 SUPER"),
    card(0x2206, 0x1401, "Colorful GeForce RTX 3080"),
    card(0x2208, 0x1401, "Colorful GeForce RTX 3080 Ti"),
    card(0x2216, 0x1501, "Colorful GeForce RTX 3080"),
    card(0x2216, 0x150A, "Colorful GeForce RTX 3080"),
    card(0x2482, 0x1400, "Colorful GeForce RTX 3070 Ti"),
    card(0x2482, 0x1581, "Colorful GeForce RTX 3070 Ti"),
    card(0x2484, 0x1401, "Colorful GeForce RTX 3070"),
    card(0x2484, 0x140A, "Colorful GeForce RTX 3070"),
    card(0x2484, 0x150A, "Colorful GeForce RTX 3070"),
    card(0x2488, 0x150A, "Colorful GeForce RTX 3070"),
    card(0x2489, 0x1401, "Colorful GeForce RTX 3060 Ti"),
    card(0x2489, 0x140A, "Colorful GeForce RTX 3060 Ti"),
    card(0x2489, 0x1501, "Colorful GeForce RTX 3060 Ti"),
    card(0x2489, 0x150A, "Colorful GeForce RTX 3060 Ti"),
    card(0x2503, 0x1501, "Colorful GeForce RTX 3060"),
    card(0x2503, 0x150A, "Colorful GeForce RTX 3060"),
    card(0x2504, 0x140A, "Colorful GeForce RTX 3060"),
    card(0x2504, 0x1501, "Colorful GeForce RTX 3060"),
    card(0x2504, 0x150A, "Colorful GeForce RTX 3060"),
    card(0x2684, 0x1301, "Colorful GeForce RTX 4090"),
    card(0x2684, 0x1400, "Colorful GeForce RTX 4090"),
    card(0x2684, 0x1401, "Colorful GeForce RTX 4090"),
    card(0x2689, 0x1400, "Colorful GeForce RTX 4070 Ti SUPER"),
    card(0x2704, 0x1500, "Colorful GeForce RTX 4080"),
    card(0x2704, 0x1501, "Colorful GeForce RTX 4080"),
    card(0x2705, 0x1500, "Colorful GeForce RTX 4070 Ti SUPER"),
    card(0x2705, 0x2000, "Colorful GeForce RTX 4070 Ti SUPER"),
    card(0x2782, 0x1400, "Colorful GeForce RTX 4070 Ti"),
    card(0x2783, 0x1500, "Colorful GeForce RTX 4070 SUPER"),
    card(0x2786, 0x1200, "Colorful GeForce RTX 4070"),
    card(0x2786, 0x1500, "Colorful GeForce RTX 4070"),
    card(0x2803, 0x1400, "Colorful GeForce RTX 4060 Ti"),
    card(0x2C02, 0x1501, "Colorful GeForce RTX 5080"),
    card(0x2C05, 0x1500, "Colorful GeForce RTX 5070 Ti"),
    card(0x2C05, 0x1501, "Colorful GeForce RTX 5070 Ti"),
    card(0x2D04, 0x1530, "Colorful GeForce RTX 5060 Ti"),
    card(0x2D04, 0x1531, "Colorful GeForce RTX 5060 Ti"),
    card(0x2D05, 0x1500, "Colorful GeForce RTX 5060"),
    card(0x2D05, 0x1501, "Colorful GeForce RTX 5060"),
    card(0x2D05, 0x1531, "Colorful GeForce RTX 5060"),
    card(0x2F04, 0x1500, "Colorful GeForce RTX 5070"),
    card(0x2F04, 0x1501, "Colorful GeForce RTX 5070"),
];

/// Whether `ids` is a Colorful card with an NVIDIA GPU, for the note naming cards that
/// aren't in [`SUPPORTED`].
pub fn is_colorful_card(ids: &PciIds) -> bool {
    ids.vendor == NVIDIA && ids.subsystem_vendor == COLORFUL
}

fn sum(bytes: &[u8]) -> u16 {
    bytes.iter().map(|&b| u16::from(b)).sum()
}

/// `AA EF`, `body`, and the sum of both.
fn packet(addr: u8, body: &[u8]) -> Op {
    let mut data = [&[0xAA, 0xEF], body].concat();
    data.extend(sum(&data).to_le_bytes());
    Op::I2cWrite { addr, data }
}

fn question(addr: u8, what: u8) -> Op {
    packet(addr, &[0x81, what])
}

fn answer(addr: u8) -> Op {
    Op::I2cRead { addr, len: REPLY }
}

fn one_colour(addr: u8, colours: &[Rgb]) -> Op {
    let c = colours.first().copied().unwrap_or(Rgb::BLACK);
    packet(addr, &[0x12, 0x03, 0x01, 0xFF, c.r, c.g, c.b])
}

fn led_colours(addr: u8, colours: &[Rgb]) -> Op {
    let mut body = vec![0x01, 0x04, 0x88, LEDS as u8];
    body.extend(colours.iter().flat_map(|c| [c.r, c.g, c.b]));
    packet(addr, &body)
}

fn rtx_2070_state(addr: u8) -> Op {
    Op::I2cRead { addr, len: STATE }
}

/// `body` and its check byte.
fn rtx_2070_packet(addr: u8, body: &[u8]) -> Op {
    let mut data = body.to_vec();
    data.push(!(sum(body) as u8));
    Op::I2cWrite { addr, data }
}

fn rtx_2070_colour(addr: u8, colours: &[Rgb]) -> Op {
    let c = colours.first().copied().unwrap_or(Rgb::BLACK);
    rtx_2070_packet(addr, &[0x08, 0x00, RTX_2070_FULL, 0x10, c.r, c.g, c.b])
}

fn rtx_2070_breathing(addr: u8, c: Rgb) -> Op {
    let [bright, speed] = RTX_2070_BREATHING;
    rtx_2070_packet(addr, &[0x08, 0x01, bright, speed, c.r, c.g, c.b])
}

/// The colours in a packet's bytes.
fn colours(bytes: &[u8]) -> Vec<Rgb> {
    bytes
        .chunks_exact(3)
        .map(|c| Rgb::new(c[0], c[1], c[2]))
        .collect()
}

/// The allow-list at 0x61: the question for the kind, its answer, one colour, or 38.
fn allowed(addr: u8, ops: &[Op]) -> bool {
    let [op] = ops else {
        return false;
    };
    match op {
        Op::I2cWrite { data, .. } => {
            *op == question(addr, KIND)
                || (data.len() == 11 && *op == one_colour(addr, &colours(&data[6..9])))
                || (data.len() == 122 && *op == led_colours(addr, &colours(&data[6..120])))
        }
        _ => *op == answer(addr),
    }
}

/// The allow-list at 0x50: the state, or the colour or the breathing in the form that
/// isn't saved, the breathing with OpenRGB's brightness and speed only.
fn allowed_rtx_2070(addr: u8, ops: &[Op]) -> bool {
    let [op] = ops else {
        return false;
    };
    let Op::I2cWrite { data, .. } = op else {
        return *op == rtx_2070_state(addr);
    };
    let [_, _, _, _, r, g, b, _] = data[..] else {
        return false;
    };
    let c = Rgb::new(r, g, b);
    *op == rtx_2070_colour(addr, &[c]) || *op == rtx_2070_breathing(addr, c)
}

/// The two bytes a reply gives to the question `what`, if it is whole.
fn told(reply: &[u8], what: u8) -> Option<[u8; 2]> {
    match *reply {
        [0xAA, 0xEF, 0x81, asked, a, b, low, high, ..]
            if asked == what && u16::from_le_bytes([low, high]) == sum(&reply[..6]) =>
        {
            Some([a, b])
        }
        _ => None,
    }
}

fn ask(link: &Link, name: &str, what: u8) -> DeviceResult<Option<[u8; 2]>> {
    link.run(vec![question(link.addr, what)])?;
    std::thread::sleep(ANSWER_WAIT);
    let reply = link.read(vec![answer(link.addr)])?;
    tracing::info!("{name}: asked {what:02X}, told {:02X?}", reply.get(..8));
    Ok(told(&reply, what))
}

/// Builds the packet that shows these colours.
type Packet = fn(u8, &[Rgb]) -> Op;

/// The whole card in one packet.
struct Whole {
    addr: u8,
    packet: Packet,
}

impl Lighting for Whole {
    fn show(&self, colours: &[Rgb], _shown: Option<&[Rgb]>) -> Vec<Vec<Op>> {
        vec![vec![(self.packet)(self.addr, colours)]]
    }
}

/// The RTX 2070 SUPER: one colour, or its breathing.
struct Rtx2070 {
    addr: u8,
}

impl Lighting for Rtx2070 {
    fn show(&self, colours: &[Rgb], _shown: Option<&[Rgb]>) -> Vec<Vec<Op>> {
        vec![vec![rtx_2070_colour(self.addr, colours)]]
    }

    fn own_effects(&self) -> Vec<OwnEffect> {
        vec![own(OwnKind::Breathing, 1)]
    }

    /// At OpenRGB's one pace and brightness: the colour is dimmed instead.
    fn play(&self, kind: OwnKind, play: &OwnPlay) -> Vec<Vec<Op>> {
        if kind != OwnKind::Breathing {
            return Vec::new();
        }
        let c = play.colours.first().copied().unwrap_or(Rgb::WHITE);
        vec![vec![rtx_2070_breathing(self.addr, c.scaled(play.brightness))]]
    }
}

/// What a controller said it is.
struct Kind {
    leds: usize,
    lighting: Box<dyn Lighting>,
    output: OutputMode,
    /// The colour it was found showing.
    shown: Option<Rgb>,
}

/// Asks the controller at 0x61 what kind of card it is. It is driven only where that
/// is the kind that its subsystem id says (item 59).
fn identify(link: &Link, card: &Card) -> Result<Kind, String> {
    let name = card.name;
    let mut reply = Ok(None);
    for _ in 0..TRIES {
        reply = ask(link, name, KIND);
        if matches!(reply, Ok(Some(_))) {
            break;
        }
    }
    let kind = reply.map_err(|e| unidentified(name, Some(&e)))?;
    let per_led = PER_LED_CARDS.contains(&card.subsystem);
    let (leds, packet): (usize, Packet) = match kind {
        Some(ONE_COLOUR) if !per_led => (1, one_colour),
        Some(PER_LED) if per_led => (LEDS, led_colours),
        Some([a, b]) if [ONE_COLOUR, PER_LED].contains(&[a, b]) => {
            return Err(format!(
                "{name}: its lighting controller is of kind {a:02X} {b:02X}, which isn't the one \
                 the card's ids say; left alone"
            ));
        }
        Some([a, b]) => {
            return Err(format!(
                "{name}: Candela doesn't know lighting controllers of kind {a:02X} {b:02X}; left alone"
            ));
        }
        None => return Err(unidentified(name, None)),
    };
    Ok(Kind {
        leds,
        lighting: Box::new(Whole {
            addr: link.addr,
            packet,
        }),
        output: LIVE,
        shown: None,
    })
}

/// Reads the state of the controller at 0x50. Nothing is written.
fn identify_rtx_2070(link: &Link, name: &str) -> Result<Kind, String> {
    let state = link
        .read(vec![rtx_2070_state(link.addr)])
        .map_err(|e| unidentified(name, Some(&e)))?;
    tracing::info!("{name}: state {state:02X?}");
    if state.len() != STATE || state[0] != 0x03 || !(1..=7).contains(&state[1]) {
        return Err(unidentified(name, None));
    }
    let shown = match state[1..8] {
        [1, 0x00, RTX_2070_FULL, _, r, g, b] => Some(Rgb::new(r, g, b)),
        _ => None,
    };
    Ok(Kind {
        leds: 1,
        lighting: Box::new(Rtx2070 { addr: link.addr }),
        output: STILL,
        shown,
    })
}

/// Identifies the controller and builds the device. `Err` is a note for the user; the
/// card then got nothing but the question.
pub(crate) fn open(
    bus: &SharedBus,
    card: &'static Card,
    key: &str,
    location: &str,
) -> Result<CardLight, String> {
    let addr = card.address;
    let (link, kind) = if addr == RTX_2070_ADDRESS {
        let link = Link::new(bus, addr, allowed_rtx_2070, GAP);
        let kind = identify_rtx_2070(&link, card.name)?;
        (link, kind)
    } else {
        let link = Link::new(bus, addr, allowed, GAP);
        let kind = identify(&link, card)?;
        (link, kind)
    };
    let layout = if kind.leds == 1 {
        ZoneLayout::Single
    } else {
        ZoneLayout::Linear
    };
    let identified = Identified {
        driver: DRIVER,
        maker: "Colorful",
        name: card.name,
        key,
        location,
        firmware: None,
        zones: vec![ZoneInfo::new("Card", kind.leds, layout)],
        output: kind.output,
        clash: conflicts::colorful_gpu_clash,
    };
    let light = CardLight::new(identified, link, kind.lighting);
    Ok(match kind.shown {
        Some(c) => light.found_showing(vec![c]),
        None => light,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::Reply;
    use crate::card_light::testing::{
        RED, Rig, Shows, StandIn, check_own_effects, check_random_runs, usual,
    };
    use crate::mock::MockBus;
    use candela_core::noise::Rng;
    use candela_core::{Device, DeviceError};
    use std::sync::{Arc, Mutex};
    use std::time::Instant;

    /// The colour of golden packets 22, 25 and 37.
    const SLATE: Rgb = Rgb::new(0x10, 0x20, 0x30);
    const ONE: [u8; 8] = [0xAA, 0xEF, 0x81, 0x02, 0x01, 0x55, 0x72, 0x02];
    const MANY: [u8; 8] = [0xAA, 0xEF, 0x81, 0x02, 0x01, 0x66, 0x83, 0x02];
    /// Golden packet 35: the answer to the version question, which no longer goes out.
    const B00A: [u8; 8] = [0xAA, 0xEF, 0x81, 0x01, 0x0A, 0xB0, 0xD5, 0x02];

    fn find_card(device: u16, subsystem_device: u16) -> Option<&'static Card> {
        let ids = PciIds {
            vendor: 0x10DE,
            device,
            subsystem_vendor: 0x7377,
            subsystem_device,
        };
        SUPPORTED.iter().find(|c| c.is(&ids))
    }

    fn pw(addr: u8, data: &[u8]) -> Op {
        Op::I2cWrite {
            addr,
            data: data.to_vec(),
        }
    }

    fn pr(addr: u8, len: usize) -> Op {
        Op::I2cRead { addr, len }
    }

    /// A card with one colour, by OpenRGB's list.
    fn simple() -> &'static Card {
        find_card(0x2684, 0x1400).unwrap()
    }

    /// One with a colour for each LED.
    fn per_led() -> &'static Card {
        find_card(0x2684, 0x1301).unwrap()
    }

    fn rig(kinds: &[&[u8]]) -> (MockBus, Arc<Mutex<Vec<Instant>>>, Result<CardLight, String>) {
        rig_card(simple(), kinds)
    }

    /// The controller at 0x61: answers the last question, and logs when each transfer
    /// came. `kinds` are its answers to one question for the kind after the other, the
    /// last one again and again.
    fn rig_card(
        card: &'static Card,
        kinds: &[&[u8]],
    ) -> (MockBus, Arc<Mutex<Vec<Instant>>>, Result<CardLight, String>) {
        let mock = MockBus::new("port");
        let times: Arc<Mutex<Vec<Instant>>> = Arc::default();
        let log = Arc::clone(&times);
        let mut kinds: Vec<Vec<u8>> = kinds.iter().rev().map(|k| k.to_vec()).collect();
        let mut next = Vec::new();
        mock.attach(0x61, move |op: &Op| {
            log.lock().unwrap().push(Instant::now());
            Ok(match op {
                Op::I2cWrite { data, .. } => {
                    next = match data.as_slice() {
                        [_, _, 0x81, 0x02, ..] if kinds.len() > 1 => kinds.pop().unwrap(),
                        [_, _, 0x81, 0x02, ..] => kinds[0].clone(),
                        _ => B00A.to_vec(),
                    };
                    Reply::Done
                }
                Op::I2cRead { len, .. } => {
                    let mut reply = next.clone();
                    reply.resize(*len, 0);
                    Reply::Block(reply)
                }
                _ => return Err(DeviceError::Unsupported("not at 0x61".into())),
            })
        });
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x61]).unwrap();
        let dev = open(&bus, card, "pci-01:00.0", "port");
        (mock, times, dev)
    }

    /// Golden packet 34. Golden packet 35, the question for the version, no longer goes
    /// out: no public driver sends it (item 59).
    fn identified() -> [Op; 2] {
        [
            pw(0x61, &[0xAA, 0xEF, 0x81, 0x02, 0x1C, 0x02]),
            pr(0x61, 64),
        ]
    }

    /// Golden packets 21 and 34, and 22 and 23, which aren't sent.
    #[test]
    fn golden_packets_one_colour() {
        let (mock, times, dev) = rig(&[&ONE]);
        let mut dev = dev.unwrap();
        assert_eq!(mock.take_log(), identified());
        {
            let t = times.lock().unwrap();
            assert!(t[1] - t[0] >= Duration::from_millis(50));
        }
        // Since the third check the version isn't asked for.
        assert_eq!(dev.info().firmware, None);
        assert_eq!(dev.capabilities().output, LIVE);
        assert_eq!(dev.zones().len(), 1);
        dev.start().unwrap();
        assert!(mock.log().is_empty());
        dev.write_frame(&[RED]).unwrap();
        dev.write_frame(&[RED]).unwrap();
        dev.stop().unwrap();
        let red = [
            0xAA, 0xEF, 0x12, 0x03, 0x01, 0xFF, 0xFF, 0x00, 0x00, 0xAD, 0x03,
        ];
        assert_eq!(mock.take_log(), [pw(0x61, &red)], "once");

        let dimmed = [
            0xAA, 0xEF, 0x12, 0x03, 0x01, 0x80, 0x10, 0x20, 0x30, 0x8F, 0x02,
        ];
        let body = [0x12, 0x03, 0x01, 0x80, 0x10, 0x20, 0x30];
        assert_eq!(packet(0x61, &body), pw(0x61, &dimmed));
        let off = [0xAA, 0xEF, 0x12, 0x03, 0x00, 0xAE, 0x01];
        assert_eq!(packet(0x61, &[0x12, 0x03, 0x00]), pw(0x61, &off));
        for unused in [&dimmed[..], &off] {
            assert!(!allowed(0x61, &[pw(0x61, unused)]));
        }
    }

    /// Golden packets 36 and 37: every LED in one write of 122 bytes.
    #[test]
    fn golden_packets_per_led() {
        let (mock, _, dev) = rig_card(per_led(), &[&MANY]);
        let mut dev = dev.unwrap();
        assert_eq!(mock.take_log(), identified());
        assert_eq!(dev.zones()[0].led_count, 38);
        assert_eq!(dev.capabilities().output, LIVE);
        dev.start().unwrap();
        let whole = |c: [u8; 3], sum: [u8; 2]| {
            let head = [0xAA, 0xEF, 0x01, 0x04, 0x88, 0x26];
            let data = [&head[..], &c.repeat(38), &sum].concat();
            assert_eq!(data.len(), 122);
            pw(0x61, &data)
        };
        dev.write_frame(&[RED; 38]).unwrap();
        dev.write_frame(&[SLATE; 38]).unwrap();
        assert_eq!(
            mock.take_log(),
            [
                whole([0xFF, 0x00, 0x00], [0x26, 0x28]),
                whole([0x10, 0x20, 0x30], [0x8C, 0x10])
            ]
        );
        dev.stop().unwrap();
        assert!(mock.log().is_empty());
        // The LEDs go out in the order of the frame.
        let mut frame = [Rgb::BLACK; 38];
        frame[1] = SLATE;
        let Op::I2cWrite { data, .. } = led_colours(0x61, &frame) else {
            unreachable!()
        };
        assert_eq!(data[6..15], [0, 0, 0, 0x10, 0x20, 0x30, 0, 0, 0]);
    }

    #[test]
    fn the_kind_is_asked_for_up_to_five_times() {
        let mut wrong_sum = ONE;
        wrong_sum[6] += 1;
        // Zeros, then half an answer, then a whole one.
        let (mock, times, dev) = rig(&[&[0; 8], &wrong_sum, &ONE]);
        assert!(dev.is_ok());
        assert_eq!(mock.log().len(), 3 * 2);
        let times = times.lock().unwrap();
        for next in [2, 4] {
            assert!(times[next] - times[next - 1] >= Duration::from_millis(25));
        }
        let mut other_question = ONE;
        other_question[3] = 0x01;
        for wrong in [[0x00; 8], [0xFF; 8], wrong_sum, other_question] {
            let (mock, _, dev) = rig(&[&wrong]);
            assert!(dev.err().unwrap().ends_with("left alone"), "{wrong:02X?}");
            let asked: Vec<Op> = (0..5).flat_map(|_| identified()[..2].to_vec()).collect();
            assert_eq!(mock.log(), asked, "{wrong:02X?}");
        }
    }

    #[test]
    fn a_card_of_another_kind_is_left_alone() {
        let mut other = [0xAA, 0xEF, 0x81, 0x02, 0x01, 0x77, 0, 0];
        let [low, high] = sum(&other[..6]).to_le_bytes();
        (other[6], other[7]) = (low, high);
        let (mock, _, dev) = rig(&[&other]);
        let note = dev.err().unwrap();
        assert!(
            note.contains("01 77") && note.ends_with("left alone"),
            "{note}"
        );
        assert_eq!(mock.log(), identified(), "asked once");
    }

    /// The kind that the controller tells has to be the one that OpenRGB takes the card
    /// for by its subsystem id, 1200 and 1301 with a colour for each LED (item 59).
    /// Before the third check the kind alone chose.
    #[test]
    fn the_kind_and_the_ids_have_to_agree() {
        for (card, kind, leds) in [
            (simple(), ONE, Some(1)),
            (simple(), MANY, None),
            (per_led(), MANY, Some(38)),
            (per_led(), ONE, None),
            (find_card(0x2786, 0x1200).unwrap(), MANY, Some(38)),
            (find_card(0x2786, 0x1200).unwrap(), ONE, None),
        ] {
            let (mock, _, dev) = rig_card(card, &[&kind]);
            assert_eq!(mock.take_log(), identified(), "{}", card.name);
            match (dev, leds) {
                (Ok(dev), Some(leds)) => assert_eq!(dev.total_leds(), leds),
                (Err(note), None) => {
                    assert!(note.starts_with(card.name), "{note}");
                    assert!(note.ends_with("isn't the one the card's ids say; left alone"));
                }
                (dev, _) => panic!("{}: {:?}", card.name, dev.err()),
            }
        }
        let per_led: Vec<u16> = SUPPORTED
            .iter()
            .filter(|c| PER_LED_CARDS.contains(&c.subsystem))
            .map(|c| c.device)
            .collect();
        assert_eq!(per_led, [0x2684, 0x2786], "the RTX 4090 Neptune and 4070 Vulcan");
    }

    #[test]
    fn a_card_that_doesnt_acknowledge_is_left_alone() {
        let mock = MockBus::new("port");
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x61, 0x50]).unwrap();
        let note = open(&bus, simple(), "k", "port");
        assert!(note.err().unwrap().contains("no device acknowledged"));
        assert_eq!(mock.take_log(), vec![question(0x61, KIND); 5]);
        let note = open(&bus, find_card(0x1E84, 0x1401).unwrap(), "k", "port");
        assert!(note.err().unwrap().contains("no device acknowledged"));
        assert_eq!(mock.log(), [pr(0x50, 27)]);
    }

    fn rig_rtx_2070(state: &[u8]) -> (MockBus, Result<CardLight, String>) {
        let mock = MockBus::new("port");
        let state = state.to_vec();
        mock.attach(0x50, move |op: &Op| {
            Ok(match op {
                Op::I2cRead { .. } => Reply::Block(state.clone()),
                _ => Reply::Done,
            })
        });
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x50]).unwrap();
        let card = find_card(0x1E84, 0x140A).unwrap();
        let dev = open(&bus, card, "pci-01:00.0", "port");
        (mock, dev)
    }

    fn state(first: u8, colours: u8) -> Vec<u8> {
        let mut state = vec![0; 27];
        (state[0], state[1]) = (first, colours);
        state
    }

    /// Golden packets 24, 25 and 42.
    #[test]
    fn golden_packets_rtx_2070() {
        let (mock, dev) = rig_rtx_2070(&state(0x03, 0x01));
        let mut dev = dev.unwrap();
        assert_eq!(mock.take_log(), [pr(0x50, 27)], "nothing written before");
        assert_eq!(dev.capabilities().output, STILL);
        dev.start().unwrap();
        assert!(mock.log().is_empty(), "nothing at start");
        dev.write_frame(&[RED]).unwrap();
        dev.write_frame(&[RED]).unwrap();
        dev.write_frame(&[SLATE]).unwrap();
        dev.stop().unwrap();
        assert_eq!(
            mock.take_log(),
            [
                pw(0x50, &[0x08, 0x00, 0x20, 0x10, 0xFF, 0x00, 0x00, 0xC8]),
                pw(0x50, &[0x08, 0x00, 0x20, 0x10, 0x10, 0x20, 0x30, 0x67]),
            ],
            "each colour once, nothing at stop"
        );
    }

    /// An RTX 2070 SUPER by the description's tables, as OpenRGB drives it: no hue
    /// cycle, and the breathing at one brightness and speed.
    struct Rtx2070Card {
        /// Mode, brightness, speed.
        plays: [u8; 3],
        colours: Vec<Rgb>,
        changes: usize,
    }

    impl Rtx2070Card {
        fn new() -> Self {
            Self {
                plays: [0x01, 0x32, 0x08],
                colours: vec![SLATE],
                changes: 0,
            }
        }
    }

    impl StandIn for Rtx2070Card {
        fn take(&mut self, op: &Op) -> Result<Reply, String> {
            let data = match op {
                Op::I2cRead { len: 27, .. } => {
                    let mut state = vec![0x03, self.colours.len() as u8];
                    state.extend(self.plays);
                    state.extend(self.colours.iter().flat_map(|c| [c.r, c.g, c.b]));
                    state.resize(27, 0);
                    return Ok(Reply::Block(state));
                }
                Op::I2cWrite { data, .. } => data,
                _ => return Err("not described".into()),
            };
            // One more than the sum of all bytes is a multiple of 256.
            let sum = data.iter().fold(1_u8, |sum, &b| sum.wrapping_add(b));
            match (sum, &data[..]) {
                (0, &[0x08, 0x00, 0x20, 0x10, r, g, b, _]) => {
                    self.plays = [0x00, 0x20, 0x10];
                    self.colours = vec![Rgb::new(r, g, b)];
                }
                (0, &[0x08, 0x01, 0x32, 0x04, r, g, b, _]) => {
                    self.plays = [0x01, 0x32, 0x04];
                    self.colours = vec![Rgb::new(r, g, b)];
                }
                _ => return Err("not OpenRGB's".into()),
            }
            self.changes += 1;
            Ok(Reply::Done)
        }

        fn shows(&self) -> Option<Shows> {
            let [mode, how @ ..] = self.plays;
            Some(Shows {
                own: match mode {
                    0x00 => None,
                    0x01 => Some(OwnKind::Breathing),
                    _ => Some(OwnKind::Cycle),
                },
                colours: if mode == 0x04 { Vec::new() } else { self.colours.clone() },
                how: how.to_vec(),
            })
        }

        fn changes(&self) -> usize {
            self.changes
        }

        /// A saved effect, in colours of its own.
        fn spoil(&mut self, random: &mut Rng) {
            self.plays = [0x01, 0x32, random.next_u64() as u8];
            self.colours = vec![SLATE; 1 + (random.next_u64() >> 40) as usize % 7];
        }
    }

    fn rtx_2070_cards() -> impl Iterator<Item = &'static Card> {
        SUPPORTED.iter().filter(|c| c.address == RTX_2070_ADDRESS)
    }

    /// Only the breathing, at one pace, since the third check (item 60): the hue cycle
    /// is gone.
    #[test]
    fn the_rtx_2070s_own_effects() {
        for card in rtx_2070_cards() {
            let rig = Rig::new(card, Rtx2070Card::new(), open);
            check_own_effects(rig, &[], &[OwnKind::Breathing]);
            let (_, dev) = rig_rtx_2070(&state(0x03, 0x01));
            let effects = dev.unwrap().own_effects();
            assert_eq!(effects.len(), 1);
            assert_eq!(effects[0].kind, OwnKind::Breathing);
        }
        // The other cards get live lighting.
        let (_, _, dev) = rig(&[&ONE]);
        assert_eq!(dev.unwrap().own_effects(), []);
    }

    #[test]
    fn an_rtx_2070_shows_what_it_was_told_last() {
        check_random_runs(rtx_2070_cards(), |card| {
            Rig::new(card, Rtx2070Card::new(), open)
        });
    }

    /// OpenRGB's breathing, `08 01 32 04 R G B`, at every pace, the colour dimmed for a
    /// lower brightness (item 60). Golden packet 65 no longer goes out: its breathing
    /// had Colorful's program's brightness and speed, and it had a hue cycle.
    #[test]
    fn golden_packets_of_the_rtx_2070s_own_effects() {
        let (mock, dev) = rig_rtx_2070(&state(0x03, 0x01));
        let mut dev = dev.unwrap();
        dev.start().unwrap();
        let effects = dev.own_effects();
        let mut play = |change: &dyn Fn(&mut OwnPlay)| {
            let mut play = usual(&effects[0]);
            change(&mut play);
            mock.take_log();
            dev.play_own(&play).unwrap();
            mock.take_log()
        };
        let breathing = |r, g, b| {
            let mut data = vec![0x08, 0x01, 0x32, 0x04, r, g, b];
            data.push(!(sum(&data) as u8));
            [pw(0x50, &data)]
        };
        assert_eq!(play(&|_| {}), breathing(0xFF, 0x00, 0x00));
        assert_eq!(
            play(&|play| play.colours = vec![SLATE]),
            breathing(0x10, 0x20, 0x30)
        );
        // Every pace is the same packet: it goes out once.
        for (round, sent) in [(16.0, 1), (8.0, 0), (2.0, 0), (0.5, 0)] {
            let log = play(&|play| {
                play.round = round;
                play.brightness = 0.5;
            });
            assert_eq!(log, breathing(0x80, 0x00, 0x00)[..sent], "{round}");
        }
        let cycle = pw(0x50, &[0x05, 0x04, 0x32, 0x0A, 0xBA]);
        assert!(!allowed_rtx_2070(0x50, &[cycle]));
    }

    /// The state says what the card shows, so the same isn't told again.
    #[test]
    fn an_rtx_2070_isnt_told_the_colour_it_shows() {
        for (plays, writes) in [
            ([0x00, 0x20, 0x10], 0),
            // The colour of an effect, and one that was saved darker.
            ([0x01, 0x20, 0x08], 1),
            ([0x00, 0x10, 0x02], 1),
        ] {
            let mut state = state(0x03, 0x01);
            state[2..8].copy_from_slice(&[&plays[..], &[0xFF, 0, 0]].concat());
            let (mock, dev) = rig_rtx_2070(&state);
            let mut dev = dev.unwrap();
            mock.take_log();
            dev.start().unwrap();
            dev.write_frame(&[RED]).unwrap();
            assert_eq!(mock.take_log().len(), writes, "{plays:02X?}");
        }
    }

    #[test]
    fn a_wrong_state_leaves_the_rtx_2070_alone() {
        for colours in 1..=7 {
            assert!(rig_rtx_2070(&state(0x03, colours)).1.is_ok());
        }
        for wrong in [
            state(0x00, 0x01),
            state(0xFF, 0xFF),
            state(0x03, 0x00),
            state(0x03, 0x08),
            vec![0x03, 0x01],
            Vec::new(),
        ] {
            let (mock, dev) = rig_rtx_2070(&wrong);
            assert!(dev.err().unwrap().ends_with("left alone"), "{wrong:02X?}");
            assert_eq!(mock.log(), [pr(0x50, 27)]);
        }
    }

    /// The packets that save, erase or start an update, by how they go on after their
    /// start: with a right sum, in any length, none passes.
    #[test]
    fn what_saves_or_updates_cannot_be_sent() {
        for forbidden in [[0x13, 0x03], [0x14, 0x03], [0x02, 0x04], [0x01, 0x02]] {
            for len in 0..=118 {
                let body = [&forbidden[..], &vec![0x01; len]].concat();
                assert!(!allowed(0x61, &[packet(0x61, &body)]), "{body:02X?}");
            }
        }
        // Older packets, which don't start with `AA EF`.
        for first in (0..=0xFF).filter(|&first| first != 0xAA) {
            for good in [
                question(0x61, KIND),
                one_colour(0x61, &[RED]),
                led_colours(0x61, &[RED; 38]),
            ] {
                let Op::I2cWrite { mut data, .. } = good else {
                    unreachable!()
                };
                data[0] = first;
                assert!(!allowed(0x61, &[pw(0x61, &data)]));
            }
            assert!(!allowed(0x61, &[pw(0x61, &[first])]));
        }
        // The chips' update programs answer at these addresses.
        for addr in [0x10, 0x11] {
            assert!(!allowed(0x61, &[question(addr, KIND)]));
            assert!(!allowed(0x61, &[pr(addr, 64)]));
        }
        // The RTX 2070 SUPER's saved form and its other packets, each with its right
        // check byte.
        let checked = |bytes: &[u8]| {
            let mut data = bytes.to_vec();
            data.push(!(sum(&data) as u8));
            pw(0x50, &data)
        };
        assert!(allowed_rtx_2070(
            0x50,
            &[checked(&[0x08, 0x00, 0x20, 0x10, 1, 2, 3])]
        ));
        // OpenRGB's breathing, which Candela refused before the third check; now the
        // only one that goes out (item 60).
        assert!(allowed_rtx_2070(
            0x50,
            &[checked(&[0x08, 0x01, 0x32, 0x04, 1, 2, 3])]
        ));
        for packet in [
            &[0x88, 0x02, 0x32, 0x02, 1, 2, 3][..],
            &[0x88, 0x01, 0x32, 0x02, 1, 2, 3],
            &[0x88, 0x00, 0x20, 0x10, 1, 2, 3],
            &[0x85, 0x00, 0x00, 0x0A],
            &[0x85, 0x04, 0x32, 0x02],
            // The unsaved hue cycle, and breathing at another brightness or speed:
            // Colorful's program's alone.
            &[0x05, 0x04, 0x32, 0x0A],
            &[0x08, 0x01, 0x20, 0x08, 1, 2, 3],
            &[0x08, 0x01, 0x32, 0x08, 1, 2, 3],
            &[0x08, 0x01, 0x10, 0x04, 1, 2, 3],
        ] {
            assert!(!allowed_rtx_2070(0x50, &[checked(packet)]), "{packet:02X?}");
        }
    }

    /// Every byte of every packet but its colours, changed to every other value.
    #[test]
    fn nothing_outside_the_allow_lists_goes_out() {
        type Gate = fn(u8, &[Op]) -> bool;
        let cases: [(Gate, Op, std::ops::Range<usize>); 5] = [
            (allowed, question(0x61, KIND), 0..0),
            (allowed, one_colour(0x61, &[SLATE]), 6..9),
            (allowed, led_colours(0x61, &[SLATE; 38]), 6..120),
            (allowed_rtx_2070, rtx_2070_colour(0x50, &[SLATE]), 4..7),
            (allowed_rtx_2070, rtx_2070_breathing(0x50, SLATE), 4..7),
        ];
        for (gate, good, colours) in cases {
            let addr = good.addr();
            assert!(gate(addr, std::slice::from_ref(&good)));
            assert!(!gate(addr, &[good.clone(), good.clone()]), "one at a time");
            assert!(!gate(addr + 1, std::slice::from_ref(&good)));
            let Op::I2cWrite { data, .. } = good else {
                unreachable!()
            };
            for at in 0..data.len() {
                for value in (0..=0xFF).filter(|&v| v != data[at]) {
                    let mut data = data.clone();
                    data[at] = value;
                    // The other question differs in its number and its sum.
                    assert!(!gate(addr, &[pw(addr, &data)]), "{data:02X?}");
                    if colours.contains(&at) {
                        // With the sum or check byte put right it is another colour.
                        let fixed = if addr == 0x61 {
                            packet(addr, &data[2..data.len() - 2])
                        } else {
                            rtx_2070_packet(addr, &data[..data.len() - 1])
                        };
                        assert!(gate(addr, &[fixed]));
                    }
                }
            }
            for len in 0..data.len() {
                assert!(!gate(addr, &[pw(addr, &data[..len])]), "cut to {len}");
            }
            assert!(!gate(addr, &[pw(addr, &[&data[..], &[0]].concat())]));
        }
        for op in [
            // The question for the version: no public driver sends it (item 59).
            question(0x61, 0x01),
            pr(0x61, 63),
            pr(0x61, 27),
            Op::ReadByte { addr: 0x61 },
            Op::ReadI2cBlock {
                addr: 0x61,
                cmd: 0,
                len: 32,
            },
            Op::WriteByteData {
                addr: 0x61,
                cmd: 0xAA,
                value: 0xEF,
            },
        ] {
            assert!(!allowed(0x61, &[op]));
        }
        assert!(!allowed_rtx_2070(0x50, &[pr(0x50, 64)]));
        let register = Op::WriteByteData {
            addr: 0x50,
            cmd: 0x08,
            value: 0x00,
        };
        assert!(!allowed_rtx_2070(0x50, &[register]));
    }

    #[test]
    fn the_list_is_the_descriptions() {
        let (rtx_2070, summed): (Vec<&Card>, Vec<&Card>) =
            SUPPORTED.iter().partition(|c| c.address == 0x50);
        // 43 entries of C1, one of them twice.
        assert_eq!((rtx_2070.len(), summed.len()), (2, 42));
        assert!(rtx_2070.iter().all(|c| c.device == 0x1E84));
        assert!(summed.iter().all(|c| c.address == 0x61));
        let name = |device, subsystem| find_card(device, subsystem).map(|c| c.name);
        assert_eq!(
            name(0x2786, 0x1200),
            Some("Colorful GeForce RTX 4070")
        );
        assert_eq!(
            name(0x2F04, 0x1501),
            Some("Colorful GeForce RTX 5070")
        );
        assert_eq!(name(0x1E84, 0x1500), None);
    }
}
