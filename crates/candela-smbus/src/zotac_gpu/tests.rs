use super::*;
use crate::bus::{Op, Reply};
use crate::card_light::testing::{
    Ask, BLUE, RED, Rig, Shows, StandIn, check_a_session, check_own_effects, check_random_runs,
    usual,
};
use crate::mock::MockBus;
use candela_core::noise::Rng;
use candela_core::{Device, OwnEffect, OwnKind, Rgb};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const GREEN: Rgb = Rgb::new(0, 0xFF, 0);
const MOVES: [OwnKind; 2] = [OwnKind::RainbowWave, OwnKind::Chase];

fn find(device: u16, subsystem_device: u16) -> &'static Card {
    let ids = PciIds {
        vendor: 0x10DE,
        device,
        subsystem_vendor: 0x19DA,
        subsystem_device,
    };
    SUPPORTED.iter().find(|card| card.is(&ids)).unwrap()
}

fn pw(data: &[u8]) -> Op {
    Op::I2cWrite {
        addr: 0x49,
        data: data.to_vec(),
    }
}

/// A plain read of 32 bytes.
const READ: Op = Op::I2cRead {
    addr: 0x49,
    len: 32,
};
/// A register block read of the 32 bytes at A0: the RTX 30 and 40 cards' answer, and
/// what the RTX 20 cards were read with before the third check.
const STATE: Op = Op::ReadI2cBlock {
    addr: 0x49,
    cmd: 0xA0,
    len: 32,
};

fn padded(text: &str, with: u8) -> Vec<u8> {
    let mut bytes = text.as_bytes().to_vec();
    bytes.resize(32, with);
    bytes
}

fn any(random: &mut Rng, n: usize) -> usize {
    (random.next_u64() >> 33) as usize % n
}

/// Opens `card`, whose controller answers like this. What went to it, and the outcome.
fn opened(
    card: &'static Card,
    answer: impl Fn(&Op) -> Reply + Send + 'static,
) -> (Vec<Op>, Result<CardLight, String>) {
    let mock = MockBus::new("port");
    mock.attach(card.address, move |op: &Op| Ok(answer(op)));
    let bus = SharedBus::spawn(Box::new(mock.clone()), &[card.address]).unwrap();
    let dev = open(&bus, card, "pci-01:00.0", "port");
    (mock.log(), dev)
}

fn left_alone(card: &'static Card, answer: impl Fn(&Op) -> Reply + Send + 'static) -> Vec<Op> {
    let (log, dev) = opened(card, answer);
    let note = dev.err().expect("left alone");
    assert!(note.ends_with("left alone"), "{note}");
    log
}

fn effect(rig: &Rig, kind: OwnKind) -> Ask {
    let effects = rig.dev.own_effects();
    let effect: &OwnEffect = effects.iter().find(|e| e.kind == kind).unwrap();
    Ask::Own(usual(effect))
}

/// What goes out for one thing after the other, on a card that was found lit otherwise.
fn told(rig: &mut Rig, asks: &[Ask]) -> Vec<Op> {
    rig.mock.take_log();
    for ask in asks {
        rig.ask(ask).unwrap();
    }
    rig.mock.take_log()
}

// RTX 20 (Z1)

/// A card by the description's tables, read and told as OpenRGB does (the third check,
/// item 61).
struct Rtx20 {
    state: [u8; 32],
    /// A packet came, and the read that has to follow didn't yet.
    owed: bool,
    hangs: bool,
    changes: usize,
}

impl Rtx20 {
    /// The kind with the letters takes a brightness.
    fn new(lettered: bool) -> Self {
        let mut state = [0; 32];
        (state[0], state[5], state[12]) = (0x04, 0x04, 0x01);
        if lettered {
            state[20..25].copy_from_slice(&[0x4E, 0x36, 0x30, 0x30, 0x45]);
        } else {
            state[28] = 0x01;
        }
        Self {
            state,
            owed: false,
            hangs: false,
            changes: 0,
        }
    }
}

impl StandIn for Rtx20 {
    fn take(&mut self, op: &Op) -> Result<Reply, String> {
        if *op == READ {
            self.owed = false;
            return Ok(Reply::Block(self.state.to_vec()));
        }
        // The read with register A0 among them: FireStorm's, not OpenRGB's.
        let Op::I2cWrite { data, .. } = op else {
            return Err("not OpenRGB's".into());
        };
        // OpenRGB's seventh byte is 0x00; FireStorm's 0x64 is no longer sent.
        let &[0xA0, 0x00, mode, r, g, b, 0x00, speed @ 0x00..=0x09] = data.as_slice() else {
            return Err("not OpenRGB's".into());
        };
        if ![0x00, 0x02, 0x03].contains(&mode) || (mode == 0x02 && [r, g, b] != [0; 3]) {
            return Err("not one of Candela's".into());
        }
        self.hangs |= std::mem::replace(&mut self.owed, true);
        self.state[..4].copy_from_slice(&[mode, r, g, b]);
        if self.state[20] != 0x00 {
            self.state[4] = 0x00;
        }
        self.state[5] = speed;
        self.changes += 1;
        Ok(Reply::Done)
    }

    fn shows(&self) -> Option<Shows> {
        let c = Rgb::new(self.state[1], self.state[2], self.state[3]);
        let (own, colours, how) = match self.state[0] {
            0x00 => (None, vec![c], vec![]),
            0x02 => (Some(OwnKind::RainbowWave), vec![], vec![self.state[5]]),
            0x03 => (Some(OwnKind::Breathing), vec![c], vec![self.state[5]]),
            _ => return None,
        };
        (!self.hangs && !self.owed).then_some(Shows { own, colours, how })
    }

    fn changes(&self) -> usize {
        self.changes
    }

    fn spoil(&mut self, random: &mut Rng) {
        self.state[0] = any(random, 5) as u8;
        self.state[1] = random.next_u64() as u8;
        self.state[4] = any(random, 0x65) as u8;
        self.state[5] = any(random, 10) as u8;
    }
}

fn rtx_2080(lettered: bool) -> Rig {
    Rig::new(find(0x1E87, 0x3500), Rtx20::new(lettered), open)
}

/// Golden packets 43 and 44, as item 61 of the third check changed them: the state is
/// OpenRGB's plain read of 32 bytes, the seventh byte 0x00, and mode 0x02 a rainbow wave.
#[test]
fn golden_packets_rtx_20() {
    for lettered in [true, false] {
        let mut rig = rtx_2080(lettered);
        assert_eq!(rig.mock.take_log(), [READ], "nothing written");
        assert_eq!(rig.dev.capabilities().output, STILL);
        // It keeps every change, one packet each: the service's slower pace.
        assert_eq!(rig.dev.still_wear(), candela_core::StillWear::STORES);
        assert_eq!(
            rig.dev.info().firmware.as_deref(),
            lettered.then_some("N600E")
        );
        rig.dev.start().unwrap();
        assert_eq!(rig.mock.take_log(), [READ]);
        let kinds: Vec<OwnKind> = rig.dev.own_effects().iter().map(|e| e.kind).collect();
        assert_eq!(kinds, [OwnKind::Breathing, OwnKind::RainbowWave]);
        let asks = [
            rig.still(RED),
            effect(&rig, OwnKind::Breathing),
            effect(&rig, OwnKind::RainbowWave),
        ];
        assert_eq!(
            told(&mut rig, &asks),
            [
                READ,
                pw(&[0xA0, 0x00, 0x00, 0xFF, 0x00, 0x00, 0x00, 0x04]),
                READ,
                READ,
                pw(&[0xA0, 0x00, 0x03, 0xFF, 0x00, 0x00, 0x00, 0x04]),
                READ,
                READ,
                pw(&[0xA0, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x04]),
                READ,
            ]
        );
        rig.assert_clean();
    }
}

#[test]
fn an_rtx_20_card_has_to_look_like_one() {
    let card = find(0x1E07, 0x1503);
    let marked = |at: usize, value: u8| {
        let mut state = Rtx20::new(false).state;
        state[at] = value;
        state.to_vec()
    };
    for wrong in [
        vec![0x00; 32],
        vec![0xFF; 32],
        // The weak mark without a mode or a speed that fits, or by itself.
        marked(0, 0x05),
        marked(5, 0x0A),
        marked(28, 0x02),
        marked(0, 0xFF),
        Rtx20::new(true).state[..31].to_vec(),
    ] {
        let state = wrong.clone();
        let log = left_alone(card, move |_| Reply::Block(state.clone()));
        assert_eq!(log, [READ], "{wrong:02X?}");
    }
    // The letters will do whatever the first bytes are.
    let mut state = Rtx20::new(true).state;
    (state[0], state[5]) = (0x09, 0x64);
    let (_, dev) = opened(card, move |_| Reply::Block(state.to_vec()));
    assert!(dev.is_ok());
}

// RTX 30 and 40: the settings of their zones

/// How a zone is lit, with the modes of the RTX 30 and 40.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Lit {
    mode: u8,
    colour: [u8; 3],
    speed: u8,
    bright: u8,
    way: u8,
    circuit: u8,
}

impl Lit {
    /// Whether it is one that Candela may give, as the golden packets have them.
    fn is_candelas(&self) -> bool {
        let Self {
            mode,
            colour,
            speed,
            bright,
            way,
            circuit,
        } = *self;
        let own_colours = colour == [0; 3] && bright == 0x64;
        speed <= 0x64
            && (1..=0x64).contains(&bright)
            && match mode {
                0x00 | 0x01 | 0x06 => (way, circuit) == (0, 0),
                0x02 => (way, circuit) == (0, 0) && own_colours,
                0x07 => way <= 1 && circuit == 0,
                0x08 => way <= 1 && circuit == 1 && own_colours,
                _ => false,
            }
    }
}

/// What the RTX 30 and 40 controllers keep.
struct Kept {
    /// On the card itself, and whether a strip comes after them.
    zones: u8,
    strip: bool,
    /// By set and zone, the numbers for several zones together among them.
    lit: BTreeMap<(u8, u8), Lit>,
    sync: [u8; 2],
    /// Zones that go together tell their setting under the number for all of them;
    /// else each does.
    tells_together: bool,
}

impl Kept {
    fn new(zones: u8, strip: bool) -> Self {
        let mut kept = Self {
            zones,
            strip,
            lit: BTreeMap::new(),
            sync: [0; 2],
            tells_together: true,
        };
        kept.spoil(&mut Rng::new(5));
        kept
    }

    fn count(&self) -> u8 {
        self.zones + u8::from(self.strip)
    }

    /// The number that goes with a sync.
    fn together(&self, sync: u8) -> Option<u8> {
        match sync {
            1 => Some(self.count()),
            2 if self.strip => Some(self.count() + 1),
            _ => None,
        }
    }

    fn keep(&mut self, set: u8, zone: u8, sync: u8, lit: Lit) -> Result<(), String> {
        if set > 1 || (zone >= self.count() && self.together(sync) != Some(zone)) {
            return Err("no such zone".into());
        }
        self.sync[usize::from(set)] = sync;
        // The strip goes with the second number only.
        let zones = if sync == 2 { self.count() } else { self.zones };
        match sync {
            0 if zone < self.count() => _ = self.lit.insert((set, zone), lit),
            0 => {}
            _ if self.tells_together => _ = self.lit.insert((set, zone), lit),
            _ => (0..zones).for_each(|zone| _ = self.lit.insert((set, zone), lit)),
        }
        Ok(())
    }

    fn tells(&self, set: u8, zone: u8) -> Option<Lit> {
        let together = zone >= self.count() && !self.tells_together;
        self.lit.get(&(set, zone)).filter(|_| !together).copied()
    }

    /// What the zones on the card show. The strip doesn't count: since the third check
    /// Candela gives it nothing (item 62).
    fn set_shows(&self, set: u8) -> Option<Vec<Lit>> {
        let sync = self.sync[usize::from(set)];
        let all = self.together(sync).filter(|_| self.tells_together);
        let zones = 0..self.zones;
        zones
            .map(|z| self.lit.get(&(set, all.unwrap_or(z))).copied())
            .collect()
    }

    fn shows(&self) -> Option<Shows> {
        let zones = self.set_shows(0)?;
        // Nothing says which of the two sets shows.
        if self.set_shows(1)? != zones || !zones.iter().all(Lit::is_candelas) {
            return None;
        }
        let colour = |lit: &Lit| Rgb::new(lit.colour[0], lit.colour[1], lit.colour[2]);
        if zones.iter().all(|lit| lit.mode == 0x00) {
            return Some(Shows {
                own: None,
                colours: zones.iter().map(colour).collect(),
                how: zones.iter().map(|lit| lit.bright).collect(),
            });
        }
        let lit = zones[0];
        let (own, takes_one) = match lit.mode {
            0x01 => (OwnKind::Breathing, true),
            0x02 => (OwnKind::Cycle, false),
            0x06 => (OwnKind::Twinkle, true),
            0x07 => (OwnKind::Chase, true),
            _ => (OwnKind::RainbowWave, false),
        };
        zones.iter().all(|zone| *zone == lit).then(|| Shows {
            own: Some(own),
            colours: if takes_one {
                vec![colour(&lit)]
            } else {
                vec![]
            },
            how: vec![lit.speed, lit.bright, lit.way],
        })
    }

    fn spoil(&mut self, random: &mut Rng) {
        for set in [0, 1] {
            self.sync[usize::from(set)] = any(random, 2 + usize::from(self.strip)) as u8;
            for zone in 0..self.count() + 2 {
                let modes = [0, 1, 2, 3, 6, 7, 8, 9, 0x0A, 0x17, 0x18];
                let lit = Lit {
                    mode: modes[any(random, modes.len())],
                    colour: [0; 3].map(|_| random.next_u64() as u8),
                    speed: any(random, 0x65) as u8,
                    bright: any(random, 0x65) as u8,
                    way: any(random, 2) as u8,
                    circuit: any(random, 2) as u8,
                };
                self.lit.insert((set, zone), lit);
            }
        }
    }
}

/// The versions that OpenRGB knows, by their whole text, with their zones on the card
/// and whether a strip follows (section 9, as corrected in the third check).
const RTX_40_VERSIONS: [(&str, u8, bool); 12] = [
    ("N653E-1013", 2, false),
    ("N653A-1013", 1, false),
    ("N612E-1011", 2, false),
    ("N612A-1012", 2, false),
    ("N617E-1011", 3, false),
    ("N618E-1013", 4, true),
    ("N618A-1015", 4, true),
    ("N696E-1040", 1, false),
    ("N675E-1019", 1, true),
    ("N675E-1062", 1, true),
    ("N675A-1019", 5, true),
    ("N675A-1062", 5, true),
];

// RTX 30 and 40 (Z2)

/// A card by the description's tables, that takes only what OpenRGB sends (the third
/// check, item 62).
struct Rtx40 {
    version: &'static str,
    on: bool,
    kept: Kept,
    /// No packet takes, as on the card of OpenRGB's issue 5045.
    deaf: bool,
    /// What the next read gives.
    answer: Vec<u8>,
    changes: usize,
}

impl Rtx40 {
    fn new((version, zones, strip): (&'static str, u8, bool)) -> Self {
        Self {
            version,
            on: true,
            kept: Kept::new(zones, strip),
            deaf: false,
            answer: Vec::new(),
            changes: 0,
        }
    }

    /// A packet from its second byte on.
    fn told(&mut self, packet: &[u8]) -> Result<(), String> {
        let &[
            1,
            0,
            0,
            0,
            set,
            zone,
            mode,
            r,
            g,
            b,
            speed,
            bright,
            way,
            0,
            sync,
            circuit,
            0,
            0,
            0,
            0,
        ] = packet
        else {
            return Err("not described".into());
        };
        let lit = Lit {
            mode,
            colour: [r, g, b],
            speed,
            bright,
            way,
            circuit,
        };
        if !lit.is_candelas() {
            return Err("not one of Candela's".into());
        }
        // OpenRGB tells the card's zones together, and nothing by itself.
        if sync != 0x01 || zone != self.kept.count() {
            return Err("not OpenRGB's".into());
        }
        self.changes += 1;
        // While it is off, a packet only switches it on.
        if !std::mem::replace(&mut self.on, true) || self.deaf {
            return Ok(());
        }
        self.kept.keep(set, zone, sync, lit)
    }

    fn tells(&self, set: u8, zone: u8) -> Vec<u8> {
        let mut state = vec![u8::from(self.on)];
        state.resize(32, 0);
        if let Some(lit) = self.kept.tells(set, zone) {
            state[6] = lit.mode;
            state[7..10].copy_from_slice(&lit.colour);
            state[10..13].copy_from_slice(&[lit.speed, lit.bright, lit.way]);
            state[15] = lit.circuit;
        }
        state[14] = self.kept.sync[usize::from(set)];
        state
    }
}

impl StandIn for Rtx40 {
    fn take(&mut self, op: &Op) -> Result<Reply, String> {
        match op {
            _ if *op == READ => return Ok(Reply::Block(vec![0xFF; 32])),
            _ if *op == STATE => return Ok(Reply::Block(self.answer.clone())),
            Op::I2cWrite { data, .. } => match data[..] {
                [0xA0, 0xF1, 0, 0, 0, 0, 0, 0] => self.answer = padded(self.version, 0),
                [0xA0, 0xF0, 0, 0, 0, set @ 0..=1, zone, 0] => self.answer = self.tells(set, zone),
                [0xA0, ref packet @ ..] if packet.len() == 20 => self.told(packet)?,
                // FireStorm's checked form among them.
                _ => return Err("not OpenRGB's".into()),
            },
            // And the register that asks whether a checked packet arrived.
            _ => return Err("not OpenRGB's".into()),
        }
        Ok(Reply::Done)
    }

    fn shows(&self) -> Option<Shows> {
        self.kept.shows().filter(|_| self.on)
    }

    fn changes(&self) -> usize {
        self.changes
    }

    fn spoil(&mut self, random: &mut Rng) {
        self.on = any(random, 4) > 0;
        self.kept.spoil(random);
    }
}

fn rtx_40(version: &str) -> Rtx40 {
    let mut versions = RTX_40_VERSIONS.into_iter();
    Rtx40::new(versions.find(|v| v.0.starts_with(version)).unwrap())
}

fn rig(card: Rtx40) -> Rig {
    let mut rig = Rig::new(find(0x2206, 0x1612), card, open);
    rig.dev.start().unwrap();
    rig
}

/// The packets among what went out, without the questions.
fn packets(log: &[Op]) -> Vec<Vec<u8>> {
    let packet = |op: &Op| match op {
        Op::I2cWrite { data, .. } if data.len() > 8 => Some(data.clone()),
        _ => None,
    };
    log.iter().filter_map(packet).collect()
}

/// The same for the other set.
fn for_load(packet: &[u8; 21]) -> [u8; 21] {
    let mut packet = *packet;
    packet[5] = 0x01;
    packet
}

/// Golden packets 45, 47 and 49: a whole card with two zones, and 50.
#[test]
fn golden_packets_rtx_30() {
    let mut rig = Rig::new(find(0x2206, 0x1612), rtx_40("N612E"), open);
    assert_eq!(
        rig.mock.take_log(),
        [READ, pw(&[0xA0, 0xF1, 0, 0, 0, 0, 0, 0]), STATE]
    );
    assert_eq!(rig.dev.info().firmware.as_deref(), Some("N612E-1011"));
    assert_eq!(rig.dev.capabilities().output, STILL);
    // Up to three packets a change, each kept.
    assert_eq!(rig.dev.still_wear(), candela_core::StillWear::STORES.costing(3));
    // The zones all get the same, so the user sees one.
    let names: Vec<&str> = rig.dev.zones().iter().map(|z| z.name.as_str()).collect();
    assert_eq!(names, ["Card"]);
    rig.dev.start().unwrap();
    let read = rig.mock.take_log();
    assert!(packets(&read).is_empty());

    let red = [
        0xA0, 0x01, 0, 0, 0, 0x00, 0x02, 0x00, 0xFF, 0, 0, 0x14, 0x64, 0, 0, 0x01, 0, 0, 0, 0, 0,
    ];
    let asks = [rig.still(RED)];
    let log = told(&mut rig, &asks);
    let change = log.len() - 6;
    assert!(packets(&log[..change]).is_empty(), "a look before it");
    assert_eq!(
        log[change..],
        [
            pw(&red),
            pw(&[0xA0, 0xF0, 0, 0, 0, 0x00, 0x02, 0]),
            STATE,
            pw(&for_load(&red)),
            pw(&[0xA0, 0xF0, 0, 0, 0, 0x01, 0x02, 0]),
            STATE
        ]
    );
    for (kind, packet) in [
        (
            OwnKind::Breathing,
            [
                0xA0, 0x01, 0, 0, 0, 0x00, 0x02, 0x01, 0xFF, 0, 0, 0x14, 0x64, 0, 0, 0x01, 0, 0, 0,
                0, 0,
            ],
        ),
        (
            OwnKind::Cycle,
            [
                0xA0, 0x01, 0, 0, 0, 0x00, 0x02, 0x02, 0, 0, 0, 0x14, 0x64, 0, 0, 0x01, 0, 0, 0, 0,
                0,
            ],
        ),
        (
            OwnKind::RainbowWave,
            [
                0xA0, 0x01, 0, 0, 0, 0x00, 0x02, 0x08, 0, 0, 0, 0x14, 0x64, 0, 0, 0x01, 0x01, 0, 0,
                0, 0,
            ],
        ),
    ] {
        let asks = [effect(&rig, kind)];
        let log = told(&mut rig, &asks);
        assert_eq!(packets(&log), [packet, for_load(&packet)], "{kind:?}");
    }
    rig.assert_clean();
    // The question of golden packet 50 is the one for the load set of a card with one
    // zone, whose zones together have the number 1.
    let mut one = Rig::new(find(0x2206, 0x1612), rtx_40("N653A"), open);
    one.dev.start().unwrap();
    let asks = [one.still(RED)];
    let log = told(&mut one, &asks);
    let question = pw(&[0xA0, 0xF0, 0, 0, 0, 0x01, 0x01, 0]);
    assert!(log.windows(2).any(|ops| ops == [question.clone(), STATE]));
}

/// Golden packet 48 as item 62 of the third check changed it: a card with four zones and
/// a strip gets the number for its zones together (5) with sync 0x01, not the one for all
/// with the strip (6, sync 0x02), and the strip gets nothing. No zone is told by itself
/// (golden packet 46): every version gets one packet for each set, N653A as one zone and
/// N675A as five and a strip.
#[test]
fn every_card_gets_its_zones_together() {
    let mut strip = rig(rtx_40("N618E"));
    assert_eq!(strip.dev.zones().len(), 1);
    let asks = [strip.still(RED)];
    let log = told(&mut strip, &asks);
    let red = [
        0xA0, 0x01, 0, 0, 0, 0x00, 0x05, 0x00, 0xFF, 0, 0, 0x14, 0x64, 0, 0, 0x01, 0, 0, 0, 0, 0,
    ];
    assert_eq!(packets(&log), [red, for_load(&red)]);
    for version in RTX_40_VERSIONS {
        let mut rig = rig(Rtx40::new(version));
        let asks = [rig.still(BLUE)];
        let all = packets(&told(&mut rig, &asks));
        let places: Vec<(u8, u8, u8)> = all.iter().map(|p| (p[5], p[6], p[15])).collect();
        let together = version.1 + u8::from(version.2);
        assert_eq!(places, [(0, together, 1), (1, together, 1)], "{}", version.0);
        rig.assert_clean();
    }
}

/// The whole version text counts, as for OpenRGB (the third check, item 62): the three
/// versions that only FireStorm knows, and OpenRGB's with another number or none, are
/// left alone after the question.
#[test]
fn a_version_candela_doesnt_know_is_left_alone() {
    let card = find(0x2684, 0x3675);
    let asked = [READ, pw(&[0xA0, 0xF1, 0, 0, 0, 0, 0, 0]), STATE];
    let known =
        |text: &'static str, with: u8| opened(card, move |_| Reply::Block(padded(text, with)));
    for with in [0x00, 0xFF, 0x20] {
        for (text, ..) in RTX_40_VERSIONS {
            let (log, dev) = known(text, with);
            assert_eq!(dev.unwrap().info().firmware.as_deref(), Some(text));
            assert_eq!(log, asked, "{text}");
        }
    }
    // Zotac's others, Manli's, one whose last letter is a small one, FireStorm's three,
    // and OpenRGB's ones by their first five letters or with another number.
    for text in [
        "N707E", "N764E", "N675M-1001", "N675a-1062", "n675E-1019", "N675", "",
        "N513E-1001", "N666E-1001", "N696A-1001", "N513E", "N666E", "N696A",
        "N612E", "N612E-1012", "N653A-1001", "N675A-10620", "N675A-1062A",
    ] {
        for with in [0x00, 0xFF, 0x20] {
            let log = left_alone(card, move |_| Reply::Block(padded(text, with)));
            assert_eq!(log, asked, "{text}");
        }
    }
    // Nobody there: nothing is written.
    let mock = MockBus::new("port");
    let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x49]).unwrap();
    let note = open(&bus, card, "k", "port").err().unwrap();
    assert!(note.ends_with("left alone"), "{note}");
    assert_eq!(mock.take_log(), [READ]);
}

/// Item 62 of the third check: the card `10DE:2203` / `19DA:4666`, from SignalRGB's list
/// alone, is no longer one of Zotac's.
#[test]
fn the_rtx_3090_ti_amp_extreme_holo_is_no_longer_listed() {
    let ids = PciIds {
        vendor: 0x10DE,
        device: 0x2203,
        subsystem_vendor: 0x19DA,
        subsystem_device: 0x4666,
    };
    assert!(!SUPPORTED.iter().any(|card| card.is(&ids)));
    assert!(is_zotac_card(&ids), "named in the note for unlisted cards");
    assert_eq!(SUPPORTED.len(), 24);
}

/// A lighting that doesn't show in the state is an error, and isn't told again: as on the
/// card of OpenRGB's issue 5045, where no change takes.
#[test]
fn a_card_that_doesnt_take_a_packet_isnt_told_it_again() {
    let mut card = rtx_40("N612A");
    card.deaf = true;
    let mut rig = rig(card);
    let (red, blue) = (rig.still(RED), rig.still(BLUE));
    let failed = rig.ask(&red).unwrap_err().to_string();
    assert!(failed.contains("didn't take"), "{failed}");
    assert_eq!(rig.changes(), 1);
    for _ in 0..3 {
        assert!(rig.ask(&red).is_err());
    }
    rig.dev.stop().unwrap();
    rig.dev.start().unwrap();
    assert!(rig.ask(&red).is_err());
    assert_eq!(rig.changes(), 1, "only looked at again");
    assert!(rig.ask(&blue).is_err());
    assert_eq!(rig.changes(), 2);
    rig.assert_clean();
}

/// Item 62 of the third check: FireStorm's checked form (golden packet 51) and the
/// register that asks whether it arrived no longer go out, not even to the two versions
/// that know it when a packet didn't take.
#[test]
fn the_checked_form_is_never_sent() {
    for version in ["N612E", "N653E"] {
        let mut card = rtx_40(version);
        card.deaf = true;
        let mut rig = rig(card);
        let red = rig.still(RED);
        rig.mock.take_log();
        assert!(rig.ask(&red).is_err());
        let log = rig.mock.take_log();
        assert_eq!(packets(&log).len(), 1);
        assert!(packets(&log).iter().all(|packet| packet.len() == 21));
        let receipt = |op: &Op| {
            matches!(op, Op::WriteByteData { .. } | Op::ReadI2cBlock { len: 10, .. })
        };
        assert!(!log.iter().any(receipt), "{log:02X?}");
        rig.assert_clean();
    }
}

/// While the lighting is off a packet only switches it on: the first goes out twice,
/// where OpenRGB sends a packet that only switches on. That comes to the same.
#[test]
fn a_card_that_was_switched_off_gets_the_first_packet_twice() {
    let mut card = rtx_40("N617E");
    card.on = false;
    let mut rig = rig(card);
    assert_eq!(rig.changes(), 0, "it stays off until a colour comes");
    let red = rig.still(RED);
    let log = packets(&told(&mut rig, &[red]));
    assert_eq!(log.len(), 3);
    assert_eq!(log[0], log[1]);
    assert_eq!((log[1][5], log[2][5]), (0x00, 0x01));
    assert_eq!(rig.shows().unwrap().colours, [RED; 3]);
    let blue = rig.still(BLUE);
    assert_eq!(packets(&told(&mut rig, &[blue])).len(), 2);
}

/// Only what differs goes out.
#[test]
fn only_what_differs_goes_out() {
    let mut rig = rig(rtx_40("N617E"));
    let zones = |log: Vec<Op>| -> Vec<(u8, u8, u8)> {
        let packets = packets(&log).into_iter();
        packets.map(|p| (p[5], p[6], p[15])).collect()
    };
    let mut ask = |colour: Rgb| zones(told(&mut rig, &[Ask::Still(vec![colour])]));
    assert_eq!(ask(RED), [(0, 3, 1), (1, 3, 1)]);
    assert_eq!(ask(RED), []);
    assert_eq!(ask(GREEN), [(0, 3, 1), (1, 3, 1)]);
}

/// FireStorm can give each zone its own setting. When all are the same colour they look
/// like Candela's, but they aren't told together: so they get OpenRGB's form once.
#[test]
fn zones_lit_one_by_one_get_openrgbs_form_once() {
    let mut card = rtx_40("N618A");
    let red = Lit {
        mode: 0x00,
        colour: [0xFF, 0, 0],
        speed: 0x14,
        bright: 0x64,
        way: 0,
        circuit: 0,
    };
    for (set, zone) in (0..2).flat_map(|set| (0..5).map(move |zone| (set, zone))) {
        card.kept.lit.insert((set, zone), red);
    }
    card.kept.sync = [0, 0];
    let mut rig = rig(card);
    let still = rig.still(RED);
    assert_eq!(packets(&told(&mut rig, std::slice::from_ref(&still))).len(), 2);
    assert_eq!(packets(&told(&mut rig, &[still])).len(), 0);
    let blue = rig.still(BLUE);
    assert_eq!(packets(&told(&mut rig, &[blue])).len(), 2);
    rig.assert_clean();
}

#[test]
fn an_rtx_40_cards_own_effects() {
    let run = |version: (&'static str, u8, bool), change: fn(&mut Rtx40)| {
        let mut card = Rtx40::new(version);
        change(&mut card);
        let rig = rig(card);
        let kinds: Vec<OwnKind> = rig.dev.own_effects().iter().map(|e| e.kind).collect();
        let still = [OwnKind::Breathing, OwnKind::Cycle, OwnKind::Twinkle];
        // Nothing that moves on one zone.
        let moves = if version.1 > 1 { &MOVES[..] } else { &[] };
        assert_eq!(kinds, [&still[..], moves].concat(), "{}", version.0);
        check_own_effects(rig, moves, &[]);
    };
    std::thread::scope(|threads| {
        for version in RTX_40_VERSIONS {
            threads.spawn(move || run(version, |_| {}));
        }
        // Told as a whole, each zone tells it, and not the number for all of them.
        for version in [RTX_40_VERSIONS[0], RTX_40_VERSIONS[5]] {
            threads.spawn(move || run(version, |card| card.kept.tells_together = false));
        }
    });
}

// RTX 50 (Z3)

/// Item 63 of the third check: the RTX 50 cards are found and named, and get nothing at
/// all, not even a read, whatever answers at 0x4B. They aren't among the cards that the
/// module lists as driven either.
#[test]
fn an_rtx_50_card_gets_nothing() {
    let rtx_50: Vec<&'static Card> = SUPPORTED.iter().filter(|c| c.address == 0x4B).collect();
    assert_eq!(rtx_50.len(), 3);
    for card in rtx_50 {
        assert!(!drives(card), "{}", card.name);
        let (log, dev) = opened(card, |op| match op {
            Op::ReadByteData { .. } => Reply::Byte(0x01),
            _ => Reply::Block(padded("N762E-1010", 0xFF)),
        });
        let note = dev.err().expect("left alone");
        assert!(note.starts_with(card.name), "{note}");
        assert!(note.ends_with("nothing sent, left alone"), "{note}");
        assert_eq!(log, [], "{}", card.name);
    }
    let driven = SUPPORTED.iter().filter(|c| c.address != 0x4B);
    assert!(driven.clone().all(drives));
    let listed: Vec<&str> = crate::GpuDriver::Zotac.cards().iter().map(|c| c.name).collect();
    let mut names: Vec<&str> = driven.map(|c| c.name).collect();
    names.dedup();
    assert_eq!(listed, names);
}

// All of them

/// 100 ms between a question and its answer, and between any two transfers, on the RTX 30
/// and 40.
#[test]
fn the_controller_gets_its_pauses() {
    let card = find(0x2782, 0x5696);
    let mut stand_in = rtx_40("N696E");
    let mock = MockBus::new("port");
    let times: Arc<Mutex<Vec<Instant>>> = Arc::default();
    let log = Arc::clone(&times);
    mock.attach(card.address, move |op: &Op| {
        log.lock().unwrap().push(Instant::now());
        Ok(stand_in.take(op).unwrap())
    });
    let bus = SharedBus::spawn(Box::new(mock), &[card.address]).unwrap();
    let mut dev = open(&bus, card, "k", "port").unwrap();
    dev.start().unwrap();
    dev.write_frame(&vec![RED; dev.total_leds()]).unwrap();
    let times = times.lock().unwrap();
    assert!(times.len() > 10);
    for pair in times.windows(2) {
        assert!(pair[1] - pair[0] >= Duration::from_millis(100));
    }
}

fn register(addr: u8, cmd: u8, value: u8) -> Op {
    Op::WriteByteData { addr, cmd, value }
}

/// Every packet with each of its bytes changed to every other value: what still goes is
/// another lighting of Candela's. So neither the way back to the maker's lighting nor the
/// switch passes, nor, since the third check (item 61), FireStorm's 0x64 as the seventh
/// byte or the read with register A0.
#[test]
fn nothing_outside_the_allow_list_goes_to_an_rtx_20() {
    let goes = |data: &[u8]| one_colour::allowed(0x49, &[pw(data), READ]);
    let good = [0xA0, 0x00, 0x00, 1, 2, 3, 0x00, 0x04];
    assert!(goes(&good) && one_colour::allowed(0x49, &[READ]));
    assert!(!goes(&[0xA0, 0x00, 0x00, 1, 2, 3, 0x64, 0x04]), "FireStorm's");
    assert!(!one_colour::allowed(0x49, &[STATE]), "FireStorm's");
    for start in [
        good,
        [0xA0, 0, 0x03, 1, 2, 3, 0x00, 0x04],
        [0xA0, 0, 0x02, 0, 0, 0, 0x00, 4],
    ] {
        for at in 0..8 {
            for value in 0..=0xFF {
                let mut data = start;
                data[at] = value;
                let known = matches!(
                    data,
                    [0xA0, 0x00, 0x00, _, _, _, 0x00, 0x04]
                        | [0xA0, 0x00, 0x03, _, _, _, 0x00, 0x00..=0x09]
                        | [0xA0, 0x00, 0x02, 0, 0, 0, 0x00, 0x00..=0x09]
                );
                assert_eq!(goes(&data), known, "{data:02X?}");
            }
        }
    }
    for forbidden in [
        [0xA0, 0xFA, 0, 0, 0, 0, 0, 0],
        [0xA0, 0xFC, 0x01, 0, 0, 0, 0, 0],
        [0xA0, 0xFC, 0x00, 0, 0, 0, 0, 0],
        [0xA0, 0xF1, 0x01, 0, 0, 0, 0, 0],
    ] {
        assert!(!goes(&forbidden));
        assert!(!one_colour::allowed(0x49, &[pw(&forbidden)]));
    }
    for ops in [
        vec![pw(&good)],
        vec![pw(&good), pw(&good), READ],
        vec![pw(&good), STATE],
        vec![pw(&good[..7]), READ],
        vec![pw(&[&good[..], &[0]].concat()), READ],
        vec![READ, pw(&good), READ],
        vec![STATE],
        vec![READ, READ],
        vec![],
    ] {
        assert!(!one_colour::allowed(0x49, &ops), "{ops:02X?}");
    }
    assert!(!one_colour::allowed(0x4A, &[pw(&good), READ]), "elsewhere");
    for (cmd, value) in (0..=0xFF).flat_map(|cmd| [0x00, 0x01, 0xA4].map(|v| (cmd, v))) {
        assert!(!one_colour::allowed(0x49, &[register(0x49, cmd, value)]));
    }
}

/// Settings that Candela gives, one for each mode.
fn settings() -> [Lit; 6] {
    let lit = |mode, colour, way, circuit| Lit {
        mode,
        colour,
        speed: 0x14,
        bright: 0x64,
        way,
        circuit,
    };
    let some = [1, 2, 3];
    [
        lit(0x00, some, 0, 0),
        lit(0x01, some, 0, 0),
        lit(0x02, [0; 3], 0, 0),
        lit(0x06, some, 0, 0),
        lit(0x07, some, 1, 0),
        lit(0x08, [0; 3], 1, 1),
    ]
}

/// As for the RTX 20: neither "off" nor the maker's lighting is a packet that passes. Since
/// the third check (item 62) neither does a zone by itself (sync 0x00), the number for all
/// with the strip (sync 0x02), FireStorm's checked form, or the register that asks whether
/// it arrived.
#[test]
fn nothing_outside_the_allow_list_goes_to_an_rtx_40() {
    let goes = |op: Op| packets::allowed(0x49, &[op]);
    let checked = |packet: &[u8; 21]| {
        let mut data = packet.to_vec();
        data.extend([0, 0, 0, 0, 0x00, 0x00, 0x01, 0xFE]);
        let sum: u16 = data.iter().map(|&b| u16::from(b)).sum();
        data.extend(sum.to_be_bytes());
        data
    };
    for lit in settings() {
        let [r, g, b] = lit.colour;
        let mut good = [0; 21];
        good[..2].copy_from_slice(&[0xA0, 0x01]);
        good[5..14].copy_from_slice(&[0, 2, lit.mode, r, g, b, lit.speed, lit.bright, lit.way]);
        good[15..17].copy_from_slice(&[0x01, lit.circuit]);
        assert!(goes(pw(&good)));
        for at in 0..21 {
            for value in 0..=0xFF {
                let mut data = good;
                data[at] = value;
                let &[
                    0xA0,
                    1,
                    0,
                    0,
                    0,
                    set,
                    zone,
                    mode,
                    r,
                    g,
                    b,
                    speed,
                    bright,
                    way,
                    0,
                    sync,
                    circuit,
                    0,
                    0,
                    0,
                    0,
                ] = &data
                else {
                    assert!(!goes(pw(&data)) && !goes(pw(&checked(&data))));
                    continue;
                };
                let lit = Lit {
                    mode,
                    colour: [r, g, b],
                    speed,
                    bright,
                    way,
                    circuit,
                };
                let usual_speed = mode != 0x00 || speed == 0x14;
                let places = set <= 1 && zone <= 6 && sync == 0x01;
                let known = lit.is_candelas() && usual_speed && places;
                assert_eq!(goes(pw(&data)), known, "{data:02X?}");
                assert!(!goes(pw(&checked(&data))), "{data:02X?}");
            }
        }
        // The other form of the same, also with one byte changed.
        let whole = checked(&good);
        assert!(!goes(pw(&whole)));
        for at in 21..31 {
            let mut data = whole.clone();
            data[at] ^= 0x01;
            assert!(!goes(pw(&data)), "{data:02X?}");
        }
        for len in 0..31 {
            assert!(!goes(pw(&whole[..len])) || len == 21, "{len}");
        }
    }
    for set in 0..=0xFF {
        for zone in 0..=0xFF {
            let question = pw(&[0xA0, 0xF0, 0, 0, 0, set, zone, 0]);
            assert_eq!(goes(question), set <= 1 && zone <= 6);
        }
        // FireStorm's notices about the load and the sound among them, and 0x00 ← 0xA4.
        for value in 0..=0xFF {
            assert!(!goes(register(0x49, set, value)));
        }
    }
    let forbidden = [
        pw(&[0xA0, 0xF1, 0x01, 0, 0, 0, 0, 0]),
        pw(&[0xA0, 0xFA, 0, 0, 0, 0, 0, 0]),
        pw(&[0xA0, 0xFC, 0, 0, 0, 0, 0, 0]),
        Op::I2cRead {
            addr: 0x49,
            len: 31,
        },
        Op::I2cRead {
            addr: 0x4A,
            len: 32,
        },
        Op::ReadByteData {
            addr: 0x49,
            cmd: 0xA0,
        },
        Op::ReadI2cBlock {
            addr: 0x49,
            cmd: 0xA0,
            len: 10,
        },
        Op::I2cWrite {
            addr: 0x4B,
            data: vec![0x20, 0, 0, 1, 0xFF, 0, 0, 0, 0, 0, 0x64, 0x14, 0, 0, 0, 0, 0],
        },
    ];
    for op in forbidden {
        assert!(!goes(op));
    }
    assert!(!packets::allowed(0x49, &[READ, STATE]), "with the pause");
}

#[test]
fn an_rtx_20_cards_own_effects() {
    for lettered in [true, false] {
        check_own_effects(rtx_2080(lettered), &[], &[]);
    }
}

/// The RTX 20 has a switch that Candela leaves as it is: also when it was switched off
/// only later.
#[test]
fn a_card_that_is_switched_off_is_left_alone() {
    let mut off = Rtx20::new(true).state;
    off[12] = 0x00;
    let rtx_2080 = find(0x1E87, 0x3500);
    let log = left_alone(rtx_2080, move |_| Reply::Block(off.to_vec()));
    assert_eq!(log, [READ]);

    let mut older = Rtx20::new(false);
    let switch = Arc::new(Mutex::new(true));
    let first = Arc::clone(&switch);
    let mock = MockBus::new("port");
    mock.attach(0x49, move |op: &Op| {
        older.state[12] = u8::from(*first.lock().unwrap());
        Ok(older.take(op).unwrap())
    });
    let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x49]).unwrap();
    let mut dev = open(&bus, rtx_2080, "k", "port").unwrap();
    *switch.lock().unwrap() = false;
    let error = dev.start().unwrap_err().to_string();
    assert!(error.contains("switched off"), "{error}");
    *switch.lock().unwrap() = true;
    dev.start().unwrap();
    *switch.lock().unwrap() = false;
    // Something else went wrong, so it is looked at again.
    dev.forget_shown();
    mock.take_log();
    assert!(dev.write_frame(&vec![RED; dev.total_leds()]).is_err());
    assert!(packets(&mock.log()).is_empty());
}

/// Opened with the wanted lighting, stopped and started: nothing. A change: its packets,
/// once.
#[test]
fn a_card_is_told_a_change_once() {
    std::thread::scope(|threads| {
        for lettered in [true, false] {
            threads.spawn(move || {
                let rig = rtx_2080(lettered);
                let kinds = [OwnKind::Breathing, OwnKind::RainbowWave];
                let [breathing, rainbow] = kinds.map(|kind| effect(&rig, kind));
                let (blue, red) = (rig.still(BLUE), rig.still(RED));
                let asks = [blue, breathing, red, rainbow].map(|ask| (ask, 1));
                check_a_session(rig, &asks);
            });
        }
        // A packet for each set.
        let sets = |rig: Rig| {
            let effects = rig.dev.own_effects();
            let mut asks: Vec<(Ask, usize)> =
                effects.iter().map(|e| (Ask::Own(usual(e)), 2)).collect();
            asks.push((rig.still(BLUE), 2));
            asks.push((rig.still(GREEN), 2));
            check_a_session(rig, &asks);
        };
        for version in RTX_40_VERSIONS {
            for tells_together in [true, false] {
                threads.spawn(move || {
                    let mut card = Rtx40::new(version);
                    card.kept.tells_together = tells_together;
                    sets(rig(card));
                });
            }
        }
    });
}

/// Every card of the list that Candela drives, the versions one after the other.
#[test]
fn any_card_shows_what_it_was_told_last() {
    let cards = SUPPORTED.iter().filter(|card| drives(card));
    check_random_runs(cards.enumerate(), |(n, card)| match card.device >> 8 {
        0x1E => Rig::new(card, Rtx20::new(n % 2 == 0), open),
        _ => {
            let mut stand_in = Rtx40::new(RTX_40_VERSIONS[n % RTX_40_VERSIONS.len()]);
            stand_in.kept.tells_together = n % 4 != 0;
            Rig::new(card, stand_in, open)
        }
    });
}
