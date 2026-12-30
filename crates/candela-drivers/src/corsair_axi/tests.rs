//! Tests from the description: its golden packets (section 13), its allow-list
//! (sections 6 and 11), its sequences (7) and timing (8), and the ways in and the
//! device search (sections 2, 3 and 10), against a pretend power supply on
//! [`MockSerial`], a serial port with a clock of its own.

use super::bridge::{Bridge, Family, Feeds, Link, Miss, Model, Page, Read, Said, Shared, allowed, said};
use super::*;
use crate::read_only::testing::value;
use crate::serial_port::mock::MockSerial;
use crate::Control;
use candela_core::Device;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

/// Section 13, the bytes on the wire.
const G1: &str = "54 56 56 59 55 65 69 55 55 55 55 55 55 55 55 00";
const G3: &str = "54 55 55 00";
const G3_ANSWER: &str = "A8 55 55 59 56 00";
const G4: &str = "54 5A 56 5A 55 69 55 56 55 6A 55 6A 55 99 96 00";
const G4_FETCH: &str = "54 95 55 6A 55 6A 55 00";
const G4_ANSWER: &str = "A8 56 65 95 66 56 5A 59 5A 55 5A 55 5A 96 69 00";
const G5: &str = "54 5A 56 5A 55 69 55 56 55 6A 55 59 55 6A 96 00";
const G5_FETCH: &str = "54 95 55 6A 55 59 55 00";
const G5_ANSWER: &str = "A8 95 96 5A AA 00";
const G6: &str = "54 5A 56 5A 55 69 55 56 55 6A 55 59 55 9A 95 00";
const G6_ANSWER: &str = "A8 99 55 5A A6 00";
const G7: &str = "54 5A 56 56 55 65 55 59 55 55 55 56 55 00";
const G7_BACK: &str = "54 5A 56 56 55 65 55 59 55 55 55 55 55 00";
const G8: &str = "54 5A 56 56 55 65 55 59 55 6A A9 59 55 00";
const G9: &str = "54 5A 56 5A 55 69 55 56 55 6A 55 5A 55 9A 96 00";
const G9_FETCH: &str = "54 95 55 6A 55 5A 55 00";
const G10: &str = "54 59 56 00";
/// Captured on the AX1600i and the AX1500i (wave 3).
const G13_ANSWER: &str = "A8 56 65 95 66 56 5A 69 5A 55 5A 55 5A 96 69 00";
const G13_FIRMWARE: &str = "A8 56 55 56 55 55 55 00";
const G14_ANSWER: &str = "A8 56 65 95 66 56 5A 66 5A 55 5A 55 5A 96 69 00";
const G15_PAGE_3: &str = "54 5A 56 56 55 65 55 59 55 55 55 5A 55 00";
const G15_PAGE_4: &str = "54 5A 56 56 55 65 55 59 55 55 55 65 55 00";
const G15_CHANNEL_12: &str = "54 5A 56 56 55 65 55 59 55 6A A9 A5 55 00";
const G15_MINUS_12: &str = "A8 A9 6A A9 A6 00";
const G15_INPUT_POWER: &str = "A8 96 5A 56 55 00";
/// The page register read back (sections 5 and 7): `13 03 06 01 07 01 00`. Built
/// from section 4.1's coding, not a golden packet of the description.
const PAGE_BACK: &str = "54 5A 56 5A 55 69 55 56 55 6A 55 56 55 55 55 00";
/// The channel register E7 read back (section 7, step 2): `13 03 06 01 07 01 E7`.
/// Built from section 4.1's coding, not a golden packet of the description.
const CHANNEL_BACK: &str = "54 5A 56 5A 55 69 55 56 55 6A 55 56 55 6A A9 00";
/// The fetch of one byte: `08 07 01`. Built from section 4.1's coding, not a golden
/// packet of the description.
const ONE_BYTE_FETCH: &str = "54 95 55 6A 55 56 55 00";

/// G5's and G6's answers: 230.0 W and 12.15625 V.
const INPUT_POWER: [u8; 2] = [0x98, 0xF3];
const VOLTS_12: [u8; 2] = [0x0A, 0xD3];

fn hex(s: &str) -> Vec<u8> {
    s.split_whitespace()
        .map(|b| u8::from_str_radix(b, 16).unwrap())
        .collect()
}

fn hexes(list: &[&str]) -> Vec<Vec<u8>> {
    list.iter().map(|s| hex(s)).collect()
}

/// An answer on the wire with these data bytes.
fn frame(data: &[u8]) -> Vec<u8> {
    let mut f = wire::encode(data);
    f[0] = wire::FROM_BRIDGE;
    f
}

/// The data bytes of a message Candela sent.
fn sent(raw: &[u8]) -> Vec<u8> {
    assert_eq!(raw[0], wire::TO_BRIDGE, "{raw:02X?}");
    let mut f = raw.to_vec();
    f[0] = wire::FROM_BRIDGE;
    wire::decode(&f).expect("what Candela sends is coded")
}

/// LINEAR11 of `v`, for the values these tests use.
fn lin(v: f64) -> [u8; 2] {
    for e in [-8i32, -6, -4, -2, 0, 1, 2] {
        let m = v / 2f64.powi(e);
        if m.fract() == 0.0 && (-1024.0..1024.0).contains(&m) {
            let word = ((e as i16 as u16 & 0x1F) << 11) | (m as i16 as u16 & 0x07FF);
            return word.to_le_bytes();
        }
    }
    panic!("{v} has no LINEAR11 form here");
}

/// A pretend power supply behind its bridge, by sections 4 and 6.
struct Psu {
    text: Vec<u8>,
    page: u8,
    channel: u8,
    memory: Vec<u8>,
    /// Registers whose transaction fails (status 01).
    failing: HashSet<u8>,
    /// Selections that don't take: register and value.
    stuck: HashSet<(u8, u8)>,
    /// Values other than the usual, by page and register.
    values: HashMap<(u8, u8), [u8; 2]>,
    /// Status questions answered "busy" after each transaction (newer family).
    busy: u32,
    busy_left: u32,
    /// Acknowledgements as the status byte 00, not empty.
    status_byte: bool,
    /// Answers nothing at all.
    silent: bool,
    /// Registers whose transaction gets no answer at all.
    mute: HashSet<u8>,
    /// Set-up messages that get no answer.
    deaf: u32,
    /// The selections it got: register and value.
    selected: Vec<(u8, u8)>,
    /// Another program selects this page once, right before the first read of the
    /// page register after the selection with this number (counted from 1 in
    /// `selected`).
    other_program: Option<(usize, u8)>,
    /// Every message's data bytes, and when it came.
    log: Vec<(Vec<u8>, Instant)>,
}

impl Psu {
    fn new(text: &[u8]) -> Self {
        Self {
            text: text.to_vec(),
            page: 0,
            channel: 0,
            memory: Vec::new(),
            failing: HashSet::new(),
            stuck: HashSet::new(),
            values: HashMap::new(),
            busy: 0,
            busy_left: 0,
            status_byte: false,
            silent: false,
            mute: HashSet::new(),
            deaf: 0,
            selected: Vec::new(),
            other_program: None,
            log: Vec::new(),
        }
    }

    fn value(&self, register: u8, n: u8) -> Vec<u8> {
        let w = |v: f64| lin(v).to_vec();
        let channel = f64::from(self.channel);
        let mut v = match (self.page, register) {
            (_, 0x00) => vec![self.page],
            (_, 0xE7) => vec![self.channel],
            (_, 0x9A) => self.text.clone(),
            (_, 0x9B) => vec![1, 2, 3],
            // What doesn't depend on the page (section 6.2).
            (_, 0x88) => w(230.0),
            (_, 0x89) => w(1.5),
            (_, 0x97) => INPUT_POWER.to_vec(),
            (_, 0x8D) => w(40.0),
            (_, 0x8E) => w(45.5),
            (_, 0x90) => w(600.0),
            (0, 0x8B) => VOLTS_12.to_vec(),
            (0, 0x8C) => w(15.0),
            (0, 0x96) => w(180.0),
            (0, 0xE8) => w(channel),
            (0, 0xE9) => w(12.0 * channel),
            (1, 0x8B) => w(5.0),
            (1, 0x8C) => w(3.0),
            (1, 0x96) => w(15.0),
            (2, 0x8B) => w(3.3125),
            (2, 0x8C) => w(2.0),
            (2, 0x96) => w(6.625),
            (3, 0x8B) => w(-12.0),
            (3, 0x8C) => w(0.5),
            (3, 0x96) => w(6.0),
            // The captures' 5 V standby rail: current and power read 0.
            (4, 0x8B) => w(5.0),
            (4, 0x8C) => w(0.0),
            (4, 0x96) => w(0.0),
            _ => vec![0xFF; 2],
        };
        if let Some(x) = self.values.get(&(self.page, register)) {
            v = x.to_vec();
        }
        v.resize(usize::from(n), 0);
        v
    }

    fn ack(&self) -> Vec<u8> {
        frame(if self.status_byte { &[0x00] } else { &[] })
    }

    fn answer(&mut self, raw: &[u8], now: Instant) -> Vec<Vec<u8>> {
        let data = sent(raw);
        self.log.push((data.clone(), now));
        if self.silent {
            return Vec::new();
        }
        match data[..] {
            [0x11, ..] if self.deaf > 0 => {
                self.deaf -= 1;
                Vec::new()
            }
            [0x11, ..] => vec![self.ack()],
            [0x00] => vec![hex(G3_ANSWER)],
            [0x13, 0x03, 0x06, 0x01, 0x07, n, r] => {
                if r == 0x00
                    && let Some((after, page)) = self.other_program
                    && self.selected.len() == after
                {
                    self.page = page;
                    self.other_program = None;
                }
                if self.mute.contains(&r) {
                    return Vec::new();
                }
                if self.failing.contains(&r) {
                    self.memory.clear();
                    return vec![frame(&[0x01])];
                }
                self.memory = self.value(r, n);
                self.busy_left = self.busy;
                vec![self.ack()]
            }
            [0x13, 0x01, 0x04, 0x02, r, v] => {
                self.selected.push((r, v));
                self.busy_left = self.busy;
                if !self.stuck.contains(&(r, v)) {
                    match r {
                        0x00 => self.page = v,
                        0xE7 => self.channel = v,
                        _ => {}
                    }
                }
                vec![self.ack()]
            }
            [0x08, 0x07, n] => vec![frame(&self.memory[..usize::from(n).min(self.memory.len())])],
            [0x12] if self.busy_left > 0 => {
                self.busy_left -= 1;
                vec![frame(&[0x80])]
            }
            [0x12] => vec![self.ack()],
            _ => panic!("the power supply got a message section 6 doesn't have: {data:02X?}"),
        }
    }
}

/// A lock that is always granted.
fn no_lock() -> Box<dyn Shared> {
    Box::new(Guard::none())
}

/// A pretend power supply on a pretend port, and what the driver's opening of the port
/// does: counted, and refused when the test says so.
struct Rig {
    psu: Arc<Mutex<Psu>>,
    mock: MockSerial,
    opens: Arc<Mutex<u32>>,
    /// The port doesn't open, for this reason.
    refuse: Arc<Mutex<Option<String>>>,
    app: Arc<Mutex<MakersApp>>,
}

impl Rig {
    fn new(text: &[u8]) -> Self {
        let psu = Arc::new(Mutex::new(Psu::new(text)));
        let answers = Arc::clone(&psu);
        let mock = MockSerial::new(move |raw, now| answers.lock().unwrap().answer(raw, now));
        Self { psu, ..Self::over(mock) }
    }

    /// On a port that answers as `mock` does.
    fn over(mock: MockSerial) -> Self {
        Self {
            psu: Arc::new(Mutex::new(Psu::new(b""))),
            mock,
            opens: Arc::new(Mutex::new(0)),
            refuse: Arc::new(Mutex::new(None)),
            app: Arc::new(Mutex::new(MakersApp::NoneRuns)),
        }
    }

    fn psu(&self) -> std::sync::MutexGuard<'_, Psu> {
        self.psu.lock().unwrap()
    }

    fn link(&self) -> Serial {
        Serial(Box::new(self.mock.clone()))
    }

    fn bridge(&self, pid: u16) -> Bridge<Serial> {
        let b = Bridge::start(self.link(), pid, no_lock());
        b.unwrap_or_else(|e| panic!("{e}"))
    }

    fn supply(&self, pid: u16) -> Supply<Serial> {
        let (mock, opens, refuse) = (self.mock.clone(), Arc::clone(&self.opens), Arc::clone(&self.refuse));
        let connect: Connect<Serial> = Box::new(move || {
            *opens.lock().unwrap() += 1;
            match refuse.lock().unwrap().clone() {
                Some(why) => Err(DeviceError::Io(why)),
                None => Ok(Serial(Box::new(mock.clone()))),
            }
        });
        self.supply_on(pid, connect)
    }

    /// A supply whose link `connect` opens, on this rig's clock.
    fn supply_on<L: Link>(&self, pid: u16, connect: Connect<L>) -> Supply<L> {
        let entry = SUPPORTED.iter().find(|e| e.pid == Some(pid)).unwrap();
        let info = DeviceInfo {
            id: format!("{DRIVER}:test"),
            name: format!("Corsair {}", entry.name),
            vendor: VENDOR.into(),
            kind: DeviceKind::PowerSupply,
            driver: DRIVER.into(),
            location: "usb:1b1c:1c00:1-2".into(),
            serial: None,
            firmware: None,
            product: None,
        };
        let app = Arc::clone(&self.app);
        let mut s = Supply::new(info, pid, connect, Box::new(move || *app.lock().unwrap()));
        s.guard = no_lock;
        let clock = self.mock.clone();
        s.clock = Box::new(move || SerialIo::now(&clock));
        s
    }

    /// A supply opened as the device search opens it.
    fn opened(&self, pid: u16) -> Supply<Serial> {
        let mut s = self.supply(pid);
        s.begin().unwrap_or_else(|e| panic!("{e}"));
        s
    }

    /// The data bytes of every message since the last call.
    fn messages(&self) -> Vec<Vec<u8>> {
        self.mock.take().iter().map(|m| sent(m)).collect()
    }

    fn set_app(&self, app: MakersApp) {
        *self.app.lock().unwrap() = app;
    }
}

fn keys(s: &Supply<Serial>) -> Vec<String> {
    s.values.iter().map(|(k, ..)| k.clone()).collect()
}

/// The registers read, in their order, from a pretend power supply's log.
fn registers_read(psu: &Psu) -> Vec<u8> {
    psu.log.iter().filter(|(m, _)| m.starts_with(&[0x13, 0x03])).map(|(m, _)| m[6]).collect()
}

fn label(r: &[SensorReading], key: &str) -> Option<String> {
    r.iter().find(|x| x.id.ends_with(&format!("/{key}"))).map(|x| x.label.clone())
}

#[test]
fn every_byte_on_the_wire_is_one_of_section_4_1() {
    let symbols = hex("55 56 59 5A 65 66 69 6A 95 96 99 9A A5 A6 A9 AA");
    for (v, s) in (0..16).zip(&symbols) {
        assert_eq!(wire::symbol(v), *s, "{v:X}");
    }
    let headers = hex("54 58 64 68 94 98 A4 A8");
    for (h, x) in (0..8).zip(&headers) {
        assert_eq!(wire::header(h), *x, "{h}");
    }
    assert_eq!((wire::TO_BRIDGE, wire::FROM_BRIDGE, wire::END), (0x54, 0xA8, 0x00));
    // The example of section 4.1: 64 goes out as 65 69.
    assert_eq!(wire::encode(&[0x64]), hex("54 65 69 00"));
    // Every data byte, both ways; n bytes are 2n + 2 on the wire.
    let all: Vec<u8> = (0..=255).collect();
    for chunk in all.chunks(16) {
        let f = frame(chunk);
        assert_eq!(f.len(), 2 * chunk.len() + 2);
        assert_eq!(wire::decode(&f), Some(chunk.to_vec()));
        assert!(f[1..f.len() - 1].iter().all(|b| symbols.contains(b)));
    }
}

#[test]
fn the_requests_are_the_golden_packets() {
    let rig = Rig::new(b"AX1200i");
    let mut b = rig.bridge(DONGLE);
    assert_eq!(rig.mock.take(), hexes(&[G1]), "G1");
    assert_eq!(b.version().unwrap(), Ok((1, 2)));
    assert_eq!(rig.mock.take(), hexes(&[G3]), "G3");
    assert_eq!(b.model(), None);
    assert_eq!(b.identify(DONGLE).unwrap(), Ok(Said::Model(Model::Ax1200i)));
    assert_eq!(b.model(), Some(Model::Ax1200i));
    assert_eq!(rig.mock.take(), hexes(&[G4, G4_FETCH]), "G4");
    assert_eq!(b.firmware().unwrap(), Ok("1.2.3".to_string()));
    assert_eq!(rig.mock.take(), hexes(&[G9, G9_FETCH]), "G9");
    assert_eq!(b.read(Read::INPUT_POWER).unwrap(), Ok(INPUT_POWER.to_vec()));
    assert_eq!(rig.mock.take(), hexes(&[G5, G5_FETCH]), "G5");
    assert_eq!(b.read(Read::VOLTAGE).unwrap(), Ok(VOLTS_12.to_vec()));
    assert_eq!(rig.mock.take(), hexes(&[G6, G5_FETCH]), "G6");
    assert_eq!(b.select_page(Page::V5).unwrap(), Ok(()));
    assert_eq!(rig.mock.take(), hexes(&[G7, PAGE_BACK, ONE_BYTE_FETCH]), "G7");
    assert_eq!(b.select_page(Page::V12).unwrap(), Ok(()));
    assert_eq!(rig.mock.take(), hexes(&[G7_BACK, PAGE_BACK, ONE_BYTE_FETCH]), "G7, back to page 0");
    // G8: channel 2, counted from 1 (section 6.3), read back; the page first, which
    // must be page 0: a channel's readings are page 0's.
    let channel_2 = Model::Ax1200i.channels()[1];
    assert_eq!(channel_2.number(), 2);
    assert_eq!(b.select_channel(channel_2).unwrap(), Ok(()));
    let want = hexes(&[PAGE_BACK, ONE_BYTE_FETCH, G8, CHANNEL_BACK, ONE_BYTE_FETCH]);
    assert_eq!(rig.mock.take(), want, "G8");
    assert_eq!(rig.psu().selected, [(0x00, 1), (0x00, 0), (0xE7, 2)]);
    // G10: the newer family's status question, between the transaction and the fetch.
    let rig = Rig::new(b"");
    let mut b = rig.bridge(AX1600I);
    rig.mock.take();
    assert_eq!(b.firmware().unwrap(), Ok("1.2.3".to_string()));
    assert_eq!(rig.mock.take(), hexes(&[G9, G10, G9_FETCH]), "G10");
}

#[test]
fn the_answers_read_as_section_13_says() {
    // G2: the acknowledgements, empty, done and busy.
    assert_eq!(wire::decode(&hex("A8 00")), Some(vec![]));
    assert_eq!(wire::decode(&hex("A8 55 55 00")), Some(vec![0x00]));
    assert_eq!(wire::decode(&hex("A8 55 95 00")), Some(vec![0x80]));
    // G3: version 1.2.
    assert_eq!(wire::decode(&hex(G3_ANSWER)), Some(vec![0x00, 0x12]));
    // G4: "AX1200i", one of the dongle's three.
    let text = wire::decode(&hex(G4_ANSWER)).unwrap();
    assert_eq!(text, b"AX1200i");
    assert_eq!(said(DONGLE, &text), Some(Said::Model(Model::Ax1200i)));
    // G5 and G6: 230.0 W, 12.15625 V.
    let p = wire::decode(&hex(G5_ANSWER)).unwrap();
    assert_eq!(p, INPUT_POWER);
    assert_eq!(linear11(p[0], p[1]), 230.0);
    let v = wire::decode(&hex(G6_ANSWER)).unwrap();
    assert_eq!(v, VOLTS_12);
    assert_eq!(linear11(v[0], v[1]), 12.15625);
    // G13 and G14: "AX1600i" and "AX1500i", each a model on its own id only.
    let text = wire::decode(&hex(G13_ANSWER)).unwrap();
    assert_eq!(text, b"AX1600i");
    assert_eq!(said(AX1600I, &text), Some(Said::Model(Model::Ax1600i)));
    assert_eq!(said(AX1500I, &text), Some(Said::Other("AX1600i".into())));
    assert_eq!(wire::decode(&hex(G13_FIRMWARE)), Some(vec![0x01, 0x01, 0x00]));
    let text = wire::decode(&hex(G14_ANSWER)).unwrap();
    assert_eq!(text, b"AX1500i");
    assert_eq!(said(AX1500I, &text), Some(Said::Model(Model::Ax1500i)));
    assert_eq!(said(AX1600I, &text), Some(Said::Other("AX1500i".into())));
    // G15: -12.06 V (exponent -5, mantissa -386) and 313 W.
    let v = wire::decode(&hex(G15_MINUS_12)).unwrap();
    assert_eq!(v, [0x7E, 0xDE]);
    assert_eq!(linear11(v[0], v[1]), -12.0625);
    let p = wire::decode(&hex(G15_INPUT_POWER)).unwrap();
    assert_eq!(p, [0x39, 0x01]);
    assert_eq!(linear11(p[0], p[1]), 313.0);
}

/// G13: on `1C11` the model goes out as G4's bytes with the status question before the
/// fetch, and the firmware as G9's; no version question.
#[test]
fn golden_13_the_ax1600i_says_what_it_is() {
    let mock = MockSerial::new(|raw, _| {
        let data = sent(raw);
        let answer = match data[..] {
            [0x11, ..] | [0x13, ..] => "A8 00",
            [0x12] => "A8 55 55 00",
            [0x08, 0x07, 0x07] => G13_ANSWER,
            [0x08, 0x07, 0x03] => G13_FIRMWARE,
            _ => panic!("not a message of G13: {data:02X?}"),
        };
        vec![hex(answer)]
    });
    let rig = Rig::over(mock);
    let s = rig.opened(AX1600I);
    assert_eq!(rig.mock.take(), hexes(&[G1, G4, G10, G4_FETCH, G9, G10, G9_FETCH]));
    assert_eq!(s.knows, Knows::Model(Model::Ax1600i));
    assert_eq!(s.info.name, "Corsair AX1600i");
    assert_eq!(s.info.firmware.as_deref(), Some("1.1.0"));
}

/// G15: pages 3 and 4 and channel 12, each read back, on the AX1600i with the
/// status question after every transaction, and on the AX1500i without it; page 0
/// again before the channel, whose group reads the page back first.
#[test]
fn golden_15_pages_3_and_4_and_channel_12() {
    let twelve = Model::Ax1600i.channels()[11];
    assert_eq!((twelve.number(), twelve.feeds), (12, Feeds::SataPata));
    for (pid, model) in [(AX1600I, Model::Ax1600i), (AX1500I, Model::Ax1500i)] {
        let rig = Rig::new(b"");
        let mut b = rig.bridge(pid);
        b.set_model(Some(model));
        rig.mock.take();
        assert_eq!(b.select_page(Page::Minus12).unwrap(), Ok(()));
        assert_eq!(b.select_page(Page::Standby5).unwrap(), Ok(()));
        assert_eq!(b.select_page(Page::V12).unwrap(), Ok(()));
        assert_eq!(b.select_channel(model.channels()[11]).unwrap(), Ok(()));
        let newer = pid == AX1600I;
        let each = |select: &str, back: &str| match newer {
            true => hexes(&[select, G10, back, G10, ONE_BYTE_FETCH]),
            false => hexes(&[select, back, ONE_BYTE_FETCH]),
        };
        let page = match newer {
            true => hexes(&[PAGE_BACK, G10, ONE_BYTE_FETCH]),
            false => hexes(&[PAGE_BACK, ONE_BYTE_FETCH]),
        };
        let want = [
            each(G15_PAGE_3, PAGE_BACK),
            each(G15_PAGE_4, PAGE_BACK),
            each(G7_BACK, PAGE_BACK),
            page,
            each(G15_CHANNEL_12, CHANNEL_BACK),
        ];
        assert_eq!(rig.mock.take(), want.concat(), "{pid:04X}");
        assert_eq!(rig.psu().selected, [(0x00, 3), (0x00, 4), (0x00, 0), (0xE7, 12)]);
    }
}

/// The second fix round, point 3: in a channel's group the page is read back first,
/// under the same hold, and must be main page 0; on another page no channel is
/// written, and the round goes on as for a selection that didn't read back.
#[test]
fn no_channel_is_written_on_another_page() {
    for (pid, model) in [(DONGLE, Model::Ax1200i), (AX1500I, Model::Ax1500i), (AX1600I, Model::Ax1600i)] {
        let rig = Rig::new(b"");
        let mut b = rig.bridge(pid);
        b.set_model(Some(model));
        let other = *model.pages().iter().find(|&&p| p != Page::V12).unwrap();
        assert_eq!(b.select_page(other).unwrap(), Ok(()));
        rig.mock.take();
        rig.psu().selected.clear();
        assert_eq!(b.select_channel(model.channels()[1]).unwrap(), Err(Miss::Failed), "{pid:04X}");
        assert_eq!(rig.psu().selected, [], "{pid:04X}: no channel written");
        let page = match pid {
            AX1600I => hexes(&[PAGE_BACK, G10, ONE_BYTE_FETCH]),
            _ => hexes(&[PAGE_BACK, ONE_BYTE_FETCH]),
        };
        assert_eq!(rig.mock.take(), page, "{pid:04X}: the page read alone");
        assert_ne!(rig.psu().page, 0, "{pid:04X}: still on the other page");
    }
    // In a round: another program selects page 2 after the third channel's group.
    // The channels after it aren't written and aren't shown; the other pages are.
    let rig = Rig::new(b"AX1200i");
    let mut s = rig.opened(DONGLE);
    rig.psu().selected.clear();
    rig.psu().other_program = Some((1 + 3, 2));
    s.read().unwrap();
    let channels = Model::Ax1200i.channels();
    let mut want = vec![(0x00, 0)];
    want.extend(channels[..3].iter().map(|c| (0xE7, c.number())));
    want.extend([(0x00, 1), (0x00, 2), (0x00, 0)]);
    assert_eq!(rig.psu().selected, want);
    let r = s.sensors();
    for c in channels {
        let shown = value(&r, &format!("channel{}_current", c.number())).is_some();
        assert_eq!(shown, c.number() <= 3, "channel {}", c.number());
    }
    assert_eq!(value(&r, "5v_voltage"), Some(5.0));
    assert_eq!(value(&r, "3v3_voltage"), Some(3.3125));
    assert_eq!(value(&r, "12v_voltage"), Some(12.15625));
}

/// A link that fails under a call while `broken` is set (a library call given up):
/// an I/O error, as Silicon Labs' library way says it.
struct Breaking(Serial, Arc<std::sync::atomic::AtomicBool>);

impl Breaking {
    fn check(&self) -> DeviceResult<()> {
        match self.1.load(std::sync::atomic::Ordering::SeqCst) {
            true => Err(DeviceError::Io("an earlier call was given up".into())),
            false => Ok(()),
        }
    }
}

impl Link for Breaking {
    fn write(&mut self, bytes: &[u8]) -> DeviceResult<()> {
        self.check()?;
        self.0.write(bytes)
    }
    fn read(&mut self, buf: &mut [u8], timeout: Duration) -> DeviceResult<usize> {
        self.check()?;
        self.0.read(buf, timeout)
    }
    fn flush(&mut self) -> DeviceResult<()> {
        self.check()?;
        self.0.flush()
    }
    fn now(&self) -> Instant {
        self.0.now()
    }
    fn pause(&mut self, d: Duration) {
        self.0.pause(d);
    }
}

/// The second fix round, point 4: a link that fails under a call is closed and
/// nothing is shown; the reopen is an opening, once it is due: the link opened
/// again, the set-up, the version, the model and the firmware (section 7), then the
/// rounds.
#[test]
fn a_reopen_after_a_broken_link_runs_the_whole_opening_order() {
    let rig = Rig::new(b"AX1200i");
    let broken = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let opens = Arc::new(Mutex::new(0));
    let connect: Connect<Breaking> = {
        let (mock, broken, opens) = (rig.mock.clone(), Arc::clone(&broken), Arc::clone(&opens));
        Box::new(move || {
            *opens.lock().unwrap() += 1;
            Ok(Breaking(Serial(Box::new(mock.clone())), Arc::clone(&broken)))
        })
    };
    let mut s = rig.supply_on(DONGLE, connect);
    s.begin().unwrap();
    s.read().unwrap();
    assert!(!s.sensors().is_empty());
    broken.store(true, std::sync::atomic::Ordering::SeqCst);
    s.read().unwrap();
    assert!(s.sensors().is_empty(), "nothing shown from a broken link");
    assert!(s.bridge.is_none(), "closed");
    assert_eq!(s.knows, Knows::Nothing(None));
    broken.store(false, std::sync::atomic::Ordering::SeqCst);
    rig.mock.take();
    // Not before it is due: nothing opened, nothing sent.
    rig.mock.advance(AGAIN - Duration::from_secs(1));
    s.read().unwrap();
    assert_eq!(*opens.lock().unwrap(), 1);
    assert_eq!(rig.mock.take(), Vec::<Vec<u8>>::new());
    // Then the whole opening order, and a round after it.
    rig.mock.advance(Duration::from_secs(1));
    s.read().unwrap();
    assert_eq!(*opens.lock().unwrap(), 2);
    let sent = rig.mock.take();
    assert_eq!(sent[..6], hexes(&[G1, G3, G4, G4_FETCH, G9, G9_FETCH]), "{sent:02X?}");
    assert_eq!(s.knows, Knows::Model(Model::Ax1200i));
    assert!(!s.sensors().is_empty());
}

#[test]
fn the_model_texts_of_section_2_and_no_others() {
    for (pid, text, want) in [
        (DONGLE, &b"AX760i\0"[..], Some(Said::Model(Model::Ax760i))),
        (DONGLE, b"AX860i\0", Some(Said::Model(Model::Ax860i))),
        (DONGLE, b"AX1200i", Some(Said::Model(Model::Ax1200i))),
        (AX1500I, b"AX1500i", Some(Said::Model(Model::Ax1500i))),
        (AX1600I, b"AX1600i", Some(Said::Model(Model::Ax1600i))),
        // Not one of the five: an unknown model, not an AX760i.
        (DONGLE, b"AX960i\0", Some(Said::Other("AX960i".into()))),
        (DONGLE, b"HX1200i", Some(Said::Other("HX1200i".into()))),
        // A model of another product id is no model of the table either (section 7,
        // step 4).
        (DONGLE, b"AX1500i", Some(Said::Other("AX1500i".into()))),
        (DONGLE, b"AX1600i", Some(Said::Other("AX1600i".into()))),
        (AX1500I, b"AX1200i", Some(Said::Other("AX1200i".into()))),
        (AX1600I, b"AX1200i", Some(Said::Other("AX1200i".into()))),
        // Not text: nothing said.
        (DONGLE, b"\xFF\xFF\xFF\xFF\xFF\xFF\xFF", None),
        (DONGLE, b"\0\0\0\0\0\0\0", None),
        (DONGLE, b"   \0\0\0\0", None),
    ] {
        assert_eq!(said(pid, text), want, "{text:?}");
    }
}

#[test]
fn a_damaged_answer_is_dropped_and_what_waits_after_it_too() {
    for bad in [
        "54 55 55 00",    // the host's header
        "A4 55 55 00",    // another header
        "A8 55 57 00",    // 57 is no symbol
        "A8 55 00",       // an odd number of symbols
        "A8 55 55",       // no end
        "A8 55 A8 55 00", // a header inside
        "00",
        "",
    ] {
        assert_eq!(wire::decode(&hex(bad)), None, "{bad}");
    }
    assert_eq!(wire::decode(&frame(&[0; 17])), None, "longer than any answer");
    let mock = MockSerial::new(|raw, _| match sent(raw)[0] {
        0x11 => vec![frame(&[])],
        _ => vec![hex("A8 55 57 00"), frame(&[])],
    });
    let mut b = Bridge::start(Serial(Box::new(mock.clone())), DONGLE, no_lock()).unwrap();
    assert_eq!(b.read(Read::FAN).unwrap(), Err(Miss::Failed));
    // The transaction went out, no fetch; the good answer behind the bad one is gone.
    assert_eq!(mock.take().len(), 2);
    let mut left = mock.clone();
    assert_eq!(SerialIo::read(&mut left, &mut [0; 8], Duration::from_millis(1)).unwrap(), 0);
    // Half an answer and nothing more: a failed reading after 200 ms.
    let mock = MockSerial::new(|raw, _| match sent(raw)[0] {
        0x11 => vec![frame(&[])],
        _ => vec![hex("A8 55")],
    });
    let mut b = Bridge::start(Serial(Box::new(mock.clone())), DONGLE, no_lock()).unwrap();
    let at = SerialIo::now(&mock);
    assert_eq!(b.read(Read::FAN).unwrap(), Err(Miss::Failed));
    assert_eq!(SerialIo::now(&mock) - at, Duration::from_millis(200));
}

/// What section 6 lets out, written down here from the description as it is after
/// wave 3 and the fix round: the bridge's set-up, version (dongle family) and status
/// (newer family), each product id's reads (section 6.2: 8D on `1C00` only, E9 on the
/// dongle family only), and to a model of section 6.3 whose own id it is, its main
/// pages and its channels, counted from 1; nine of the AX1200i's ten. Nothing to an
/// id Candela doesn't open.
fn described(pid: u16, model: Option<Model>, data: &[u8]) -> bool {
    const ALL_READS: [(u8, u8); 15] = [
        (0x00, 1),
        (0xE7, 1),
        (0x9A, 7),
        (0x9B, 3),
        (0x88, 2),
        (0x89, 2),
        (0x97, 2),
        (0x8B, 2),
        (0x8C, 2),
        (0x96, 2),
        (0x8D, 2),
        (0x8E, 2),
        (0x90, 2),
        (0xE8, 2),
        (0xE9, 2),
    ];
    let dongle = [DONGLE, AX1500I].contains(&pid);
    if !dongle && pid != AX1600I {
        return false;
    }
    // Section 6.2 and 6.4: 8D on `1C00` alone, E9 not on `1C11`.
    let reads: Vec<(u8, u8)> = ALL_READS
        .into_iter()
        .filter(|&(r, _)| r != 0x8D || pid == DONGLE)
        .filter(|&(r, _)| r != 0xE9 || dongle)
        .collect();
    let own_id = |m: Model| match m {
        Model::Ax760i | Model::Ax860i | Model::Ax1200i => DONGLE,
        Model::Ax1500i => AX1500I,
        Model::Ax1600i => AX1600I,
    };
    let own = model.filter(|&m| own_id(m) == pid);
    let (pages, last_channel) = match own {
        Some(Model::Ax760i | Model::Ax860i) => (2, 0),
        Some(Model::Ax1200i) => (2, 9),
        Some(Model::Ax1500i | Model::Ax1600i) => (4, 12),
        None => (0, 0),
    };
    match *data {
        [0x11, 0x02, 0x64, 0x00, 0x00, 0x00, 0x00] => true,
        [0x00] => dongle,
        [0x12] => !dongle,
        [0x13, 0x03, 0x06, 0x01, 0x07, n, r] => reads.contains(&(r, n)),
        [0x08, 0x07, n] => reads.iter().any(|&(_, len)| len == n),
        [0x13, 0x01, 0x04, 0x02, 0x00, page] => own.is_some() && page <= pages,
        [0x13, 0x01, 0x04, 0x02, 0xE7, channel] => (1..=last_channel).contains(&channel),
        _ => false,
    }
}

/// Each id Candela opens with each thing its power supply may have said, and ids it
/// doesn't open.
fn states() -> Vec<(u16, Option<Model>)> {
    let models = [None].into_iter().chain(Model::ALL.map(Some));
    let mut all: Vec<(u16, Option<Model>)> =
        [DONGLE, AX1500I, AX1600I].into_iter().flat_map(|pid| models.clone().map(move |m| (pid, m))).collect();
    all.extend([(0x1C01, Some(Model::Ax1200i)), (0x1C0E, None), (0x1C10, Some(Model::Ax1600i)), (0x1234, None)]);
    all
}

/// Every byte of every form, of every length the bridge's messages have, and each
/// allowed message a byte longer and shorter: the gate lets out exactly what
/// section 6 lists. On `1C11` that is exactly the AX1600i's own selections.
#[test]
fn only_the_messages_of_section_6_can_go_out() {
    for (pid, model) in states() {
        let check = |m: &[u8]| {
            let want = described(pid, model, m);
            assert_eq!(allowed(pid, model, m).is_ok(), want, "{pid:04X} {model:?} {m:02X?}");
            want
        };
        let mut good = Vec::new();
        let mut keep = |m: Vec<u8>| {
            if check(&m) {
                good.push(m);
            }
        };
        keep(Vec::new());
        for a in 0..=255u8 {
            keep(vec![a]);
            for b in 0..=255u8 {
                keep(vec![a, b]);
                keep(vec![0x08, a, b]);
                keep(vec![0x13, 0x01, 0x04, 0x02, a, b]);
                keep(vec![0x13, 0x03, 0x06, 0x01, 0x07, a, b]);
            }
            for at in 1..7 {
                let mut m = vec![0x11, 0x02, 0x64, 0x00, 0x00, 0x00, 0x00];
                m[at] = a;
                keep(m);
            }
            for at in 1..4 {
                let mut m = vec![0x13, 0x01, 0x04, 0x02, 0x00, 0x00];
                m[at] = a;
                keep(m);
            }
            for at in 1..5 {
                let mut m = vec![0x13, 0x03, 0x06, 0x01, 0x07, 0x02, 0x8E];
                m[at] = a;
                keep(m);
            }
            keep(vec![a, 0x07, 0x02]);
            keep(vec![a, 0x01, 0x04, 0x02, 0x00, 0x00]);
            keep(vec![a, 0x03, 0x06, 0x01, 0x07, 0x02, 0x8E]);
        }
        assert_eq!(good.is_empty(), family_of(pid).is_none(), "{pid:04X}");
        for m in &good {
            let mut longer = m.clone();
            longer.push(0x00);
            check(&longer);
            check(&m[..m.len() - 1]);
        }
    }
}

/// Every kind of write section 11 forbids, Corsair's own software's among them by
/// their bytes, sent through the one way out with the model of each family that lets
/// most through: refused, and the port sees not a byte.
#[test]
fn every_write_section_11_forbids_is_refused_before_the_port_sees_it() {
    let write = |r: u8, v: u8| vec![0x13, 0x01, 0x04, 0x02, r, v];
    let word = |r: u8, w: u16| {
        let [lo, hi] = w.to_le_bytes();
        vec![0x13, 0x01, 0x04, 0x03, r, lo, hi]
    };
    let mut forbidden: Vec<(&str, Vec<u8>)> = vec![
        // Section 6.4: what Corsair's own software writes besides the selections.
        ("Corsair's over-current limit, 40 A", word(0xEA, 0x0028)),
        ("Corsair's EC 01", write(0xEC, 0x01)),
        ("Corsair's over-current mode D8 02", write(0xD8, 0x02)),
        ("Corsair's fan mode F0 00", write(0xF0, 0x00)),
        // PMBus "clear faults" (03), which the 2026 report suggests.
        ("clear faults", vec![0x13, 0x01, 0x04, 0x01, 0x03]),
        ("clear faults", write(0x03, 0x00)),
        // The bridge's name (section 4.2, which Candela doesn't need).
        ("the bridge's name", vec![0x02]),
    ];
    // The description doesn't give EA's 40 A in bytes: every word, and every byte.
    for w in 0..=u16::MAX {
        forbidden.push(("an over-current limit", word(0xEA, w)));
    }
    for v in 0..=255u8 {
        forbidden.push(("fan mode", write(0xF0, v)));
        forbidden.push(("fan duty", write(0x3B, v)));
        for r in [0xEA, 0xEB, 0xEC] {
            forbidden.push(("12 V over-current limit", write(r, v)));
        }
        forbidden.push(("over-current mode", write(0xD8, v)));
        // The PMBus commands that clear faults or store settings, among every other.
        for r in (0..=255u8).filter(|r| ![0x00, 0xE7].contains(r)) {
            forbidden.push(("another register", write(r, v)));
        }
        if v > 4 {
            forbidden.push(("a page no model has", write(0x00, v)));
        }
        if v == 0 || v > 12 {
            forbidden.push(("a channel no model has", write(0xE7, v)));
        }
        // The same writes in other forms: two bytes after the register, another
        // memory place, a write-then-read carrying a value.
        forbidden.push(("a longer write", vec![0x13, 0x01, 0x04, 0x03, 0xF0, v, 0x00]));
        forbidden.push(("a write from another place", vec![0x13, 0x01, 0x05, 0x02, 0x00, v]));
        forbidden.push(("a read that writes", vec![0x13, 0x03, 0x04, 0x02, 0x07, 0x02, 0xF0, v]));
        if ![0x00, 0x08, 0x11, 0x12, 0x13].contains(&v) {
            forbidden.push(("another bridge command", vec![v]));
            forbidden.push(("another bridge command", vec![v, 0x00, 0x00]));
        }
        if v != 0x02 {
            forbidden.push(("another set-up", vec![0x11, v, 0x64, 0x00, 0x00, 0x00, 0x00]));
        }
        if v != 0x64 {
            forbidden.push(("another set-up", vec![0x11, 0x02, v, 0x00, 0x00, 0x00, 0x00]));
        }
        if v != 0x00 {
            forbidden.push(("another set-up", vec![0x11, 0x02, 0x64, v, 0x00, 0x00, 0x00]));
            forbidden.push(("another set-up", vec![0x11, 0x02, 0x64, 0x00, 0x00, 0x00, v]));
        }
    }
    for (pid, model) in [(DONGLE, Model::Ax1200i), (AX1500I, Model::Ax1500i), (AX1600I, Model::Ax1600i)] {
        let rig = Rig::new(b"");
        let mut b = rig.bridge(pid);
        b.set_model(Some(model));
        rig.mock.take();
        rig.psu().log.clear();
        for (what, m) in &forbidden {
            let r = b.send_raw(m);
            assert!(matches!(r, Err(DeviceError::Protocol(_))), "{what}: {m:02X?} {r:?}");
        }
        let read = |r: u8| vec![0x13, 0x03, 0x06, 0x01, 0x07, 0x02, r];
        // Section 6.2: 8D on `1C00` only; never EE or 8F.
        for r in [0xEE, 0x8F] {
            assert!(b.send_raw(&read(r)).is_err(), "{pid:04X} {r:02X}");
        }
        if pid != DONGLE {
            assert!(b.send_raw(&read(0x8D)).is_err(), "{pid:04X}");
        }
        if pid == AX1600I {
            // Section 11: no version question to `1C11`, and no E9.
            assert!(b.send_raw(&[0x00]).is_err());
            assert!(b.send_raw(&read(0xE9)).is_err());
        }
        assert!(rig.mock.take().is_empty(), "{pid:04X}");
        assert!(rig.psu().log.is_empty());
        assert!(rig.psu().selected.is_empty());
    }
    // The selections go out only to a model of section 6.3 whose own id it is, and
    // only its own pages and channels.
    let rig = Rig::new(b"");
    let mut b = rig.bridge(DONGLE);
    assert!(b.send_raw(&write(0x00, 0)).is_err(), "before it said what it is");
    assert!(b.select_page(Page::V12).is_err());
    b.set_model(Some(Model::Ax760i));
    assert!(b.select_channel(Model::Ax1200i.channels()[0]).is_err(), "the AX760i: no channel");
    assert!(b.select_page(Page::Minus12).is_err(), "nor page 3");
    b.set_model(Some(Model::Ax1200i));
    assert!(b.select_channel(Model::Ax1500i.channels()[10]).is_err(), "channel 11");
    assert!(b.select_channel(Model::Ax1500i.channels()[9]).is_err(), "channel 10");
    assert!(b.select_page(Page::Standby5).is_err(), "page 4");
    assert_eq!(b.select_channel(Model::Ax1200i.channels()[8]).unwrap(), Ok(()), "channel 9");
    b.set_model(Some(Model::Ax1600i));
    assert!(b.select_page(Page::V12).is_err(), "the AX1600i's selections are its own id's");
    b.set_model(Some(Model::Ax1500i));
    assert!(b.select_page(Page::V12).is_err(), "and the AX1500i's");
    assert_eq!(rig.psu().selected, [(0xE7, 9)]);
    // The AX1500i's own selections don't go to `1C00` either, nor the dongle's to it.
    let rig = Rig::new(b"");
    let mut b = rig.bridge(AX1500I);
    b.set_model(Some(Model::Ax1200i));
    assert!(b.select_page(Page::V12).is_err(), "an AX1200i on 1C02");
    b.set_model(Some(Model::Ax1500i));
    assert_eq!(b.select_page(Page::Standby5).unwrap(), Ok(()));
    assert_eq!(rig.psu().selected, [(0x00, 4)]);
}

#[test]
fn the_tables_of_section_6_3() {
    let names = |m: Model| -> Vec<String> { m.channels().iter().map(|&c| channel_name(c)).collect() };
    let mut ax1600i: Vec<String> = (1..=10).map(|n| format!("GPU/CPU {n}")).collect();
    ax1600i.extend(["24-pin".to_string(), "SATA/PATA".to_string()]);
    assert_eq!(names(Model::Ax1600i), ax1600i);
    let numbered = |n: u8| -> Vec<String> { (1..=n).map(|i| format!("12 V channel {i}")).collect() };
    assert_eq!(names(Model::Ax1500i), numbered(12));
    // Nine of the AX1200i's ten (the tenth's only source has no licence).
    assert_eq!(names(Model::Ax1200i), numbered(9));
    assert!(names(Model::Ax760i).is_empty() && names(Model::Ax860i).is_empty());
    assert_eq!(Model::ALL.map(|m| m.pages().len()), [3, 3, 3, 5, 5]);
    // The values register E7 gets, by the selections a pretend power supply sees.
    for (m, pid, want) in [
        (Model::Ax1200i, DONGLE, (1..=9).collect::<Vec<u8>>()),
        (Model::Ax1500i, AX1500I, (1..=12).collect()),
        (Model::Ax1600i, AX1600I, (1..=12).collect()),
    ] {
        let rig = Rig::new(b"");
        let mut b = rig.bridge(pid);
        b.set_model(Some(m));
        for c in m.channels() {
            assert_eq!(b.select_channel(*c).unwrap(), Ok(()));
        }
        let got: Vec<u8> = rig.psu().selected.iter().map(|&(_, v)| v).collect();
        assert_eq!(got, want, "{m:?}");
    }
}

fn bridge_model(name: &str) -> Model {
    Model::ALL.into_iter().find(|m| m.name() == name).unwrap()
}

/// Section 7's round on the dongle family, for each model: every reading of section
/// 6.2, page 0 selected once before the channels, pages 3 and 4 on the AX1500i, and
/// main page 0 again at the end; never EE or 8F, and 8D on the dongle's three only.
#[test]
fn a_round_reads_every_rail_and_channel_of_each_model() {
    for (pid, text, name, channels, pages) in [
        (DONGLE, &b"AX760i\0"[..], "AX760i", 0u8, 2u8),
        (DONGLE, b"AX860i\0", "AX860i", 0, 2),
        (DONGLE, b"AX1200i", "AX1200i", 9, 2),
        (AX1500I, b"AX1500i", "AX1500i", 12, 4),
    ] {
        for status_byte in [false, true] {
            let rig = Rig::new(text);
            rig.psu().status_byte = status_byte;
            let mut s = rig.opened(pid);
            assert_eq!(s.info.name, format!("Corsair {name}"));
            assert_eq!(s.info.firmware.as_deref(), Some("1.2.3 (bridge 1.2)"));
            assert_eq!(s.knows, Knows::Model(bridge_model(name)));
            rig.psu().selected.clear();
            rig.psu().log.clear();
            s.read().unwrap();
            let mut want = vec![(0x00, 0)];
            want.extend((1..=channels).map(|c| (0xE7, c)));
            want.extend((1..=pages).map(|p| (0x00, p)));
            want.push((0x00, 0));
            assert_eq!(rig.psu().selected, want, "{name}");
            let psu = rig.psu();
            assert_eq!((psu.page, psu.channel), (0, channels));
            drop(psu);
            let read = registers_read(&rig.psu());
            assert!(!read.contains(&0xEE) && !read.contains(&0x8F), "{name}: {read:02X?}");
            assert_eq!(read.contains(&0x8D), pid == DONGLE, "{name}");
            let r = s.sensors();
            let unselected = if pid == DONGLE { 3 } else { 2 };
            let count = 3 + 3 + unselected + 3 * usize::from(channels) + 3 * usize::from(pages);
            assert_eq!(r.len(), count, "{name}: {:?}", keys(&s));
            for (key, v) in [
                ("input_voltage", 230.0),
                ("input_current", 1.5),
                ("input_power", 230.0),
                ("output_power", 180.0),
                ("12v_voltage", 12.15625),
                ("12v_current", 15.0),
                ("temperature2", 45.5),
                ("fan", 600.0),
                ("5v_voltage", 5.0),
                ("5v_current", 3.0),
                ("5v_power", 15.0),
                ("3v3_voltage", 3.3125),
                ("3v3_current", 2.0),
                ("3v3_power", 6.625),
            ] {
                assert_eq!(value(&r, key), Some(v), "{name}: {key}");
            }
            assert_eq!(value(&r, "temperature1"), (pid == DONGLE).then_some(40.0), "{name}");
            assert_eq!(value(&r, "12v_power"), None, "the output power is page 0's 96");
            for c in 1..=channels {
                let n = f64::from(c);
                assert_eq!(value(&r, &format!("channel{c}_voltage")), Some(12.15625), "{name} {c}");
                assert_eq!(value(&r, &format!("channel{c}_current")), Some(n), "{name} {c}");
                assert_eq!(value(&r, &format!("channel{c}_power")), Some(12.0 * n), "{name} {c}");
            }
            assert_eq!(value(&r, "channel0_current"), None, "counted from 1");
            let five = pages == 4;
            assert_eq!(value(&r, "minus12v_voltage"), five.then_some(-12.0), "{name}");
            assert_eq!(value(&r, "minus12v_current"), five.then_some(0.5), "{name}");
            assert_eq!(value(&r, "5vsb_voltage"), five.then_some(5.0), "{name}");
            assert_eq!(value(&r, "5vsb_power"), five.then_some(0.0), "{name}: a 0 is shown as 0");
            assert_eq!(label(&r, "output_power").as_deref(), Some("Output power"));
            assert_eq!(label(&r, "3v3_power").as_deref(), Some("3.3 V rail power"));
            assert_eq!(label(&r, "temperature2").as_deref(), Some("Temperature 2"));
            assert_eq!(label(&r, "12v_voltage").as_deref(), Some("12 V rail voltage"));
            if channels > 0 {
                assert_eq!(label(&r, "channel1_current").as_deref(), Some("12 V channel 1 current"));
            }
            if five {
                assert_eq!(label(&r, "minus12v_voltage").as_deref(), Some("-12 V rail voltage"));
                assert_eq!(label(&r, "5vsb_current").as_deref(), Some("5 V standby current"));
            }
        }
    }
}

/// Section 6.4 and the lead's decision 1: the AX1600i's round. Page 0 first, read
/// back, with its rail (the fix round), then the five that need no selection, then
/// channels 1 to 12 (E8 only) and pages 1 to 4, each selection read back, `12` after
/// every `13` (reads and writes alike), and never 8D, 8F, E9, EE or the version
/// question.
#[test]
fn the_ax1600is_round_reads_its_pages_and_channels_with_12_after_every_13() {
    let rig = Rig::new(b"AX1600i");
    rig.psu().busy = 1;
    // G15's -12.06 V and 313 W.
    rig.psu().values.insert((3, 0x8B), [0x7E, 0xDE]);
    rig.psu().values.insert((0, 0x97), [0x39, 0x01]);
    let mut s = rig.opened(AX1600I);
    assert_eq!(s.knows, Knows::Model(Model::Ax1600i));
    assert_eq!(s.info.name, "Corsair AX1600i");
    assert_eq!(s.info.firmware.as_deref(), Some("1.2.3"), "no bridge version");
    rig.psu().selected.clear();
    rig.psu().log.clear();
    s.read().unwrap();
    let mut want = vec![(0x00, 0)];
    want.extend((1..=12).map(|c| (0xE7, c)));
    want.extend((1..=4).map(|p| (0x00, p)));
    want.push((0x00, 0));
    assert_eq!(rig.psu().selected, want);
    let log: Vec<Vec<u8>> = rig.psu().log.iter().map(|(m, _)| m.clone()).collect();
    for (i, m) in log.iter().enumerate().filter(|(_, m)| m[0] == 0x13) {
        // Busy once, then done.
        assert_eq!(log[i + 1..i + 3], [vec![0x12], vec![0x12]], "after {i}: {m:02X?}");
    }
    assert!(log.iter().all(|m| m[..] != [0x00]), "no version question");
    let read = registers_read(&rig.psu());
    assert_eq!(log[0], [0x13, 0x01, 0x04, 0x02, 0x00, 0x00], "page 0 before any reading");
    assert_eq!(read[..9], [0x00, 0x8B, 0x8C, 0x96, 0x88, 0x89, 0x97, 0x8E, 0x90]);
    assert!(read.iter().all(|r| ![0x8D, 0x8F, 0xE9, 0xEE].contains(r)), "{read:02X?}");
    let mut want: Vec<String> =
        ["input_voltage", "input_current", "input_power", "temperature2", "fan", "12v_voltage", "12v_current", "output_power"]
            .map(String::from)
            .to_vec();
    want.extend((1..=12).map(|c| format!("channel{c}_current")));
    for rail in ["5v", "3v3", "minus12v", "5vsb"] {
        for what in ["voltage", "current", "power"] {
            want.push(format!("{rail}_{what}"));
        }
    }
    assert_eq!(keys(&s), want);
    let r = s.sensors();
    for (key, v) in [
        ("input_power", 313.0),
        ("output_power", 180.0),
        ("minus12v_voltage", -12.0625),
        ("channel1_current", 1.0),
        ("channel12_current", 12.0),
        ("5vsb_current", 0.0),
    ] {
        assert_eq!(value(&r, key), Some(v), "{key}");
    }
    for (key, name) in [
        ("channel1_current", "GPU/CPU 1 current"),
        ("channel10_current", "GPU/CPU 10 current"),
        ("channel11_current", "24-pin current"),
        ("channel12_current", "SATA/PATA current"),
    ] {
        assert_eq!(label(&r, key).as_deref(), Some(name));
    }
    assert!(!s.said_unchecked);
}

/// The lead's decision 1: on the AX1600i the round's page and channel readings count
/// only when every selection of the round read back as sent; otherwise only what
/// needs no selection is shown, and the log says so once.
#[test]
fn the_ax1600is_page_and_channel_readings_count_only_when_every_selection_read_back() {
    const UNSELECTED: [&str; 5] = ["input_voltage", "input_current", "input_power", "temperature2", "fan"];
    for stuck in [(0x00, 3), (0xE7, 5), (0x00, 1), (0xE7, 1)] {
        let rig = Rig::new(b"AX1600i");
        let mut s = rig.opened(AX1600I);
        rig.psu().stuck.insert(stuck);
        rig.psu().selected.clear();
        s.read().unwrap();
        assert_eq!(keys(&s), UNSELECTED, "{stuck:02X?}");
        assert!(s.said_unchecked);
        // Nothing is selected after the one that didn't take, but page 0 again.
        let selected = rig.psu().selected.clone();
        assert_eq!(selected[selected.len() - 2..], [stuck, (0x00, 0)], "{stuck:02X?}");
        // The next round leaves them out too; once it reads back, they count again.
        s.read().unwrap();
        assert_eq!(keys(&s), UNSELECTED);
        rig.psu().stuck.clear();
        s.read().unwrap();
        assert_eq!(s.values.len(), 5 + 3 + 12 + 4 * 3, "{stuck:02X?}");
    }
    // Page 0 at the end of the round doesn't take: the round's readings are left out,
    // and the next round's first selection doesn't read back either.
    let rig = Rig::new(b"AX1600i");
    let mut s = rig.opened(AX1600I);
    rig.psu().stuck.insert((0x00, 0));
    s.read().unwrap();
    assert_eq!(keys(&s), UNSELECTED);
    assert_eq!(rig.psu().page, 4);
    rig.psu().selected.clear();
    s.read().unwrap();
    assert_eq!(rig.psu().selected, [(0x00, 0), (0x00, 0)]);
    assert_eq!(keys(&s), UNSELECTED);
}

/// Section 5 on the dongle family: a page or channel selection that doesn't read
/// back isn't trusted for that round; the others are.
#[test]
fn a_page_or_channel_that_does_not_read_back_is_not_read() {
    let rig = Rig::new(b"AX1200i");
    let mut s = rig.opened(DONGLE);
    rig.psu().stuck.extend([(0x00, 1), (0xE7, 3)]);
    s.read().unwrap();
    let r = s.sensors();
    assert_eq!(value(&r, "5v_voltage"), None);
    assert_eq!(value(&r, "5v_power"), None);
    assert_eq!(value(&r, "3v3_voltage"), Some(3.3125));
    assert_eq!(value(&r, "12v_voltage"), Some(12.15625));
    assert_eq!(value(&r, "channel3_current"), None);
    assert_eq!(value(&r, "channel2_current"), Some(2.0));
    assert_eq!(value(&r, "channel4_current"), Some(4.0));
    assert!(!s.said_unchecked, "the AX1600i's rule only");
    // Page 0 doesn't come back: nothing of page 0 nor of a channel, but what every page
    // shows and the other rails.
    let rig = Rig::new(b"AX1200i");
    let mut s = rig.opened(DONGLE);
    rig.psu().page = 2;
    rig.psu().stuck.insert((0x00, 0));
    s.read().unwrap();
    assert_eq!(
        keys(&s),
        [
            "temperature2",
            "fan",
            "temperature1",
            "5v_voltage",
            "5v_current",
            "5v_power",
            "3v3_voltage",
            "3v3_current",
            "3v3_power"
        ]
    );
    assert!(rig.psu().selected.iter().all(|&(r, _)| r == 0x00), "no channel selected");
}

/// Section 6.2: where register 96 reads 0 (one AX1500i firmware), the output power is
/// page 0's 8B × 8C, marked as worked out; a 0 without both is shown as 0.
#[test]
fn the_output_power_is_worked_out_where_96_reads_0() {
    let rig = Rig::new(b"AX1500i");
    let mut s = rig.opened(AX1500I);
    rig.psu().values.insert((0, 0x96), lin(0.0));
    s.read().unwrap();
    let r = s.sensors();
    assert_eq!(value(&r, "output_power"), Some(12.15625 * 15.0));
    assert_eq!(label(&r, "output_power").as_deref(), Some("Output power (worked out)"));
    rig.psu().failing.insert(0x8C);
    s.read().unwrap();
    let r = s.sensors();
    assert_eq!(value(&r, "output_power"), Some(0.0));
    assert_eq!(label(&r, "output_power").as_deref(), Some("Output power"));
}

/// Section 7's open: the set-up, the version, the model, the firmware, in that order,
/// and no selection before the model answered.
#[test]
fn opening_sets_the_bridge_up_then_asks_what_it_is() {
    let rig = Rig::new(b"AX1200i");
    let s = rig.opened(DONGLE);
    assert_eq!(rig.mock.take(), hexes(&[G1, G3, G4, G4_FETCH, G9, G9_FETCH]));
    assert_eq!(s.info.name, "Corsair AX1200i");
    assert_eq!(s.info.firmware.as_deref(), Some("1.2.3 (bridge 1.2)"));
    assert_eq!(*rig.opens.lock().unwrap(), 1);
}

#[test]
fn an_unknown_model_gets_its_temperatures_and_fan_and_nothing_is_selected() {
    const WITH_8D: &[&str] = &["temperature2", "fan", "temperature1"];
    for (pid, text, name, want) in [
        (DONGLE, &b"AX960i\0"[..], "Corsair AX960i", WITH_8D),
        (DONGLE, b"AX1500i", "Corsair AX1500i", WITH_8D),
        (AX1500I, b"AX1200i", "Corsair AX1200i", &WITH_8D[..2]),
        (AX1500I, b"AX1600i", "Corsair AX1600i", &WITH_8D[..2]),
        (AX1600I, b"AX1500i", "Corsair AX1500i", &WITH_8D[..2]),
    ] {
        let rig = Rig::new(text);
        let mut s = rig.opened(pid);
        assert_eq!(s.knows, Knows::Other);
        assert_eq!(s.info.name, name);
        s.read().unwrap();
        s.read().unwrap();
        assert_eq!(keys(&s), want, "{text:?}");
        assert!(rig.psu().selected.is_empty(), "{text:?}");
        assert!(rig.messages().iter().all(|m| !m.starts_with(&[0x13, 0x01])));
    }
}

/// Section 10: no answer to the model is a power supply that is off. Nothing is read
/// or selected, and the model is asked again every 10 s.
#[test]
fn a_power_supply_that_is_off_is_asked_again_every_10_s() {
    let rig = Rig::new(b"AX860i\0");
    rig.psu().failing.extend(0..=255);
    let mut s = rig.opened(DONGLE);
    assert_eq!(s.info.firmware.as_deref(), Some("bridge 1.2"));
    assert!(matches!(s.knows, Knows::Nothing(Some(_))));
    let asked = |rig: &Rig| rig.messages().iter().filter(|m| m[..] == [0x13, 0x03, 0x06, 0x01, 0x07, 0x07, 0x9A]).count();
    assert_eq!(asked(&rig), 1);
    s.read().unwrap();
    rig.mock.advance(Duration::from_secs(9));
    s.read().unwrap();
    assert_eq!(asked(&rig), 0, "not before 10 s");
    assert!(s.sensors().is_empty());
    rig.mock.advance(Duration::from_secs(1));
    s.read().unwrap();
    assert_eq!(asked(&rig), 1);
    // Switched on: the model, the firmware, the round.
    rig.psu().failing.clear();
    rig.mock.advance(Duration::from_secs(10));
    s.read().unwrap();
    assert_eq!(s.info.name, "Corsair AX860i");
    assert_eq!(s.info.firmware.as_deref(), Some("1.2.3 (bridge 1.2)"));
    assert_eq!(value(&s.sensors(), "fan"), Some(600.0));
    assert_eq!(*rig.opens.lock().unwrap(), 1);
}

/// Section 10 and the fix round: no answer at all to the model is the same as a
/// failed one: nothing known, nothing read or selected, the link kept, and the model
/// asked again after 10 s.
#[test]
fn a_power_supply_that_does_not_answer_its_model_is_asked_again_after_10_s() {
    let rig = Rig::new(b"AX1500i");
    rig.psu().mute.insert(0x9A);
    let mut s = rig.opened(AX1500I);
    assert!(matches!(s.knows, Knows::Nothing(Some(_))));
    let asked = |rig: &Rig| rig.messages().iter().filter(|m| m[..] == [0x13, 0x03, 0x06, 0x01, 0x07, 0x07, 0x9A]).count();
    assert_eq!(asked(&rig), 1);
    s.read().unwrap();
    rig.mock.advance(Duration::from_secs(9));
    s.read().unwrap();
    assert_eq!(asked(&rig), 0, "not before 10 s");
    assert!(s.sensors().is_empty());
    rig.mock.advance(Duration::from_secs(1));
    s.read().unwrap();
    assert_eq!(asked(&rig), 1);
    assert!(rig.psu().selected.is_empty());
    // It answers: the model, the firmware, the round, on the same link.
    rig.psu().mute.clear();
    rig.mock.advance(Duration::from_secs(10));
    s.read().unwrap();
    assert_eq!(s.knows, Knows::Model(Model::Ax1500i));
    assert_eq!(value(&s.sensors(), "fan"), Some(600.0));
    assert_eq!(*rig.opens.lock().unwrap(), 1);
}

/// A stand-in for the lock Corsair programs share: always granted, and it notes for
/// each hold which of the power supply's messages went out while it was held.
struct Counting {
    psu: Arc<Mutex<Psu>>,
    holds: Arc<Mutex<Vec<(usize, usize)>>>,
}

struct CountedHold {
    psu: Arc<Mutex<Psu>>,
    holds: Arc<Mutex<Vec<(usize, usize)>>>,
    from: usize,
}

impl Drop for CountedHold {
    fn drop(&mut self) {
        let to = self.psu.lock().unwrap().log.len();
        self.holds.lock().unwrap().push((self.from, to));
    }
}

impl Shared for Counting {
    fn hold(&self, _: u32) -> Option<Box<dyn std::any::Any>> {
        let from = self.psu.lock().unwrap().log.len();
        let (psu, holds) = (Arc::clone(&self.psu), Arc::clone(&self.holds));
        Some(Box::new(CountedHold { psu, holds, from }))
    }
}

/// Section 8 and the fix round: the shared lock is held from a selection through its
/// read-back and that page's or channel's reads, then let go: one group at a time,
/// never a whole round. Every message of a round goes out under a hold.
#[test]
fn the_shared_lock_is_held_for_one_selection_and_its_reads_at_a_time() {
    for (pid, model) in [(DONGLE, Model::Ax1200i), (AX1500I, Model::Ax1500i), (AX1600I, Model::Ax1600i)] {
        let rig = Rig::new(model.name().as_bytes());
        let holds = Arc::new(Mutex::new(Vec::new()));
        let lock = Counting { psu: Arc::clone(&rig.psu), holds: Arc::clone(&holds) };
        let mut b = Bridge::start(rig.link(), pid, Box::new(lock)).unwrap();
        b.set_model(Some(model));
        rig.psu().log.clear();
        holds.lock().unwrap().clear();
        let mut out = Vec::new();
        if pid == AX1600I {
            assert!(newer_round(&mut b, model, &mut out).unwrap());
        } else {
            dongle_round(&mut b, model, pid, &mut out).unwrap();
        }
        let log: Vec<Vec<u8>> = rig.psu().log.iter().map(|(m, _)| m.clone()).collect();
        let holds = holds.lock().unwrap().clone();
        let groups: Vec<Vec<Vec<u8>>> = holds.iter().map(|&(from, to)| log[from..to].to_vec()).collect();
        assert_eq!(groups.concat(), log, "{pid:04X}: every message under one hold, none under two");
        let selection = |m: &Vec<u8>| m.starts_with(&[0x13, 0x01]);
        let reads = |g: &[Vec<u8>]| -> Vec<u8> { g.iter().filter(|m| m.starts_with(&[0x13, 0x03])).map(|m| m[6]).collect() };
        let mut selected = 0;
        for g in &groups {
            match g.iter().filter(|m| selection(m)).count() {
                0 => assert!(reads(g).len() == 1, "{pid:04X}: a read alone: {g:02X?}"),
                1 => {
                    selected += 1;
                    let at = g.iter().position(selection).unwrap();
                    let (register, before, read) = (g[at][4], reads(&g[..at]), reads(&g[at..]));
                    // A page's selection opens its group; a channel's group opens with
                    // the page read back, and its selection comes after.
                    let first: &[u8] = if register == 0x00 { &[] } else { &[0x00] };
                    assert_eq!(before, first, "{pid:04X}: {g:02X?}");
                    assert_eq!(read[0], register, "{pid:04X}: read back first");
                    let want: &[u8] = match (register, pid) {
                        // The last selection of the round: page 0 again, read back.
                        _ if std::ptr::eq(g, groups.last().unwrap()) => &[0x00],
                        (0x00, _) if g[at][5] == 0 && pid == AX1600I => &[0x00, 0x8B, 0x8C, 0x96],
                        (0x00, _) if g[at][5] == 0 => &[0x00, 0x88, 0x89, 0x97, 0x8B, 0x8C, 0x96],
                        (0x00, _) => &[0x00, 0x8B, 0x8C, 0x96],
                        (_, AX1600I) => &[0xE7, 0xE8],
                        _ => &[0xE7, 0x8B, 0xE8, 0xE9],
                    };
                    assert_eq!(read, want, "{pid:04X} {:02X?}", g[at]);
                }
                n => panic!("{pid:04X}: {n} selections under one hold"),
            }
        }
        let rounds_selections = rig.psu().selected.len();
        assert_eq!(selected, rounds_selections, "{pid:04X}");
        assert_eq!(rounds_selections, 1 + model.channels().len() + model.pages().len() - 1 + 1, "{pid:04X}");
    }
}

/// The AX1200i's note: nine of its ten channels, numbering never checked.
#[test]
fn the_ax1200i_says_nine_of_its_ten_channels_are_read() {
    let rig = Rig::new(b"AX1200i");
    let s = rig.opened(DONGLE);
    assert_eq!(s.notes(), [NOTE, AX1200I_NOTE]);
    assert_eq!(AX1200I_NOTE, "Nine of its ten 12 V channels are read; their numbering was never checked on an AX1200i.");
    for (pid, text) in [(DONGLE, &b"AX860i\0"[..]), (AX1500I, b"AX1500i"), (AX1600I, b"AX1600i")] {
        assert_eq!(Rig::new(text).opened(pid).notes(), [NOTE], "{text:?}");
    }
}

/// Section 6.4: on the newer family each read asks again while the bridge is busy,
/// with the pauses of section 8.
#[test]
fn the_newer_family_asks_again_while_busy_with_the_pauses_of_section_8() {
    let rig = Rig::new(b"AX1600i");
    rig.psu().busy = 2;
    let s = rig.opened(AX1600I);
    assert_eq!(s.knows, Knows::Model(Model::Ax1600i));
    let log: Vec<(Vec<u8>, Instant)> = std::mem::take(&mut rig.psu().log);
    let data: Vec<&[u8]> = log.iter().map(|(d, _)| &d[..]).collect();
    assert_eq!(
        data,
        [
            &[0x11, 0x02, 0x64, 0x00, 0x00, 0x00, 0x00][..],
            &[0x13, 0x03, 0x06, 0x01, 0x07, 0x07, 0x9A],
            &[0x12],
            &[0x12],
            &[0x12],
            &[0x08, 0x07, 0x07],
            &[0x13, 0x03, 0x06, 0x01, 0x07, 0x03, 0x9B],
            &[0x12],
            &[0x12],
            &[0x12],
            &[0x08, 0x07, 0x03],
        ]
    );
    let ms = |i: usize| (log[i].1 - log[1].1).as_millis();
    assert_eq!((ms(2), ms(3), ms(4), ms(5), ms(6)), (1, 2, 3, 4, 5));
}

#[test]
fn a_bridge_that_stays_busy_gives_the_reading_up() {
    let rig = Rig::new(b"");
    let mut b = rig.bridge(AX1600I);
    rig.psu().busy = u32::MAX;
    assert_eq!(b.read(Read::FAN).unwrap(), Err(Miss::Failed));
    // Once a millisecond for 200 ms.
    let asks = rig.psu().log.iter().filter(|(m, _)| m[..] == [0x12]).count();
    assert_eq!(asks, 200);
    // A selection too, and it isn't read back then.
    b.set_model(Some(Model::Ax1600i));
    rig.psu().log.clear();
    assert_eq!(b.select_page(Page::V5).unwrap(), Err(Miss::Failed));
    assert!(registers_read(&rig.psu()).is_empty(), "not read back");
    // "Busy" is the newer family's: on the dongle family the reading is skipped.
    let mock = MockSerial::new(|raw, _| match sent(raw)[0] {
        0x11 => vec![frame(&[])],
        _ => vec![frame(&[0x80])],
    });
    let mut b = Bridge::start(Serial(Box::new(mock.clone())), DONGLE, no_lock()).unwrap();
    assert_eq!(b.read(Read::FAN).unwrap(), Err(Miss::Failed));
    assert_eq!(mock.take().len(), 2, "the set-up and the transaction: no status, no fetch");
}

/// Section 7, step 2: the set-up up to three times, 7 ms apart, each waiting 2 s.
#[test]
fn the_set_up_goes_out_three_times_then_the_bridge_is_given_up() {
    let rig = Rig::new(b"AX1200i");
    rig.psu().silent = true;
    let r = Bridge::start(rig.link(), DONGLE, no_lock());
    assert!(matches!(r, Err(DeviceError::Timeout)));
    let log = rig.psu().log.clone();
    assert_eq!(log.len(), 3);
    assert!(log.iter().all(|(m, _)| *m == [0x11, 0x02, 0x64, 0x00, 0x00, 0x00, 0x00]));
    assert_eq!((log[1].1 - log[0].1).as_millis(), 2007);
    assert_eq!((log[2].1 - log[1].1).as_millis(), 2007);
    // An answer to the second: on it goes.
    let rig = Rig::new(b"AX1200i");
    rig.psu().deaf = 1;
    let _ = rig.bridge(DONGLE);
    assert_eq!(rig.mock.take(), hexes(&[G1, G1]));
    // The device search's opening says why.
    let rig = Rig::new(b"AX1200i");
    rig.psu().silent = true;
    assert!(matches!(rig.supply(DONGLE).begin(), Err(DeviceError::Timeout)));
}

/// A reading a model doesn't answer is absent, not zero; what can't be true is
/// dropped.
#[test]
fn a_reading_it_does_not_answer_or_that_cannot_be_true_is_absent() {
    let rig = Rig::new(b"AX760i\0");
    let mut s = rig.opened(DONGLE);
    rig.psu().failing.extend([0x8D, 0x89]);
    rig.psu().values.insert((0, 0x8E), lin(-1.0));
    rig.psu().values.insert((1, 0x8B), lin(12.0));
    rig.psu().values.insert((0, 0x88), lin(0.0));
    s.read().unwrap();
    let r = s.sensors();
    for key in ["temperature1", "input_current", "temperature2", "5v_voltage", "input_voltage"] {
        assert_eq!(value(&r, key), None, "{key}");
    }
    assert_eq!(value(&r, "fan"), Some(600.0));
    assert_eq!(value(&r, "5v_current"), Some(3.0));
    assert!(!plausible(SensorKind::Voltage, Some(3.3), 5.0));
    assert!(plausible(SensorKind::Voltage, None, 115.0));
    assert!(!plausible(SensorKind::Power, None, f64::NAN));
    assert!(!plausible(SensorKind::Temperature, None, 0.0));
    assert!(!plausible(SensorKind::Current, None, -0.5));
    // The -12 V rail: negative, within a quarter.
    assert!(plausible(SensorKind::Voltage, Some(-12.0), -12.0625));
    assert!(!plausible(SensorKind::Voltage, Some(-12.0), 12.0));
    assert!(!plausible(SensorKind::Voltage, Some(-12.0), -16.0));
}

/// A way in to Silicon Labs' parts carries the bridge's messages as the serial port
/// does, and what is left over is dropped before each one.
#[test]
fn a_pipe_carries_the_same_messages() {
    struct OnPipe {
        mock: MockSerial,
        discards: Arc<Mutex<u32>>,
    }
    impl Pipe for OnPipe {
        fn write(&mut self, bytes: &[u8], limit: Duration) -> DeviceResult<()> {
            assert_eq!(limit, WRITE);
            self.mock.write_message(bytes)
        }
        fn read(&mut self, buf: &mut [u8], limit: Duration) -> DeviceResult<usize> {
            SerialIo::read(&mut self.mock, buf, limit)
        }
        fn discard(&mut self) -> DeviceResult<()> {
            *self.discards.lock().unwrap() += 1;
            self.mock.clear_input()
        }
        fn empty(&mut self) -> DeviceResult<()> {
            panic!("the AXi driver never empties the part's buffers")
        }
    }
    let rig = Rig::new(b"AX1600i");
    let discards = Arc::new(Mutex::new(0));
    let pipe = OnPipe { mock: rig.mock.clone(), discards: Arc::clone(&discards) };
    let mut b = Bridge::start(PipeLink(Box::new(pipe)), AX1600I, no_lock()).unwrap();
    assert_eq!(b.identify(AX1600I).unwrap(), Ok(Said::Model(Model::Ax1600i)));
    assert_eq!(rig.mock.take(), hexes(&[G1, G4, G10, G4_FETCH]));
    assert_eq!(*discards.lock().unwrap(), 1 + 4, "at the start and before each message");
}

/// No answer at all ends the round at once; the last round's readings stay until
/// they go stale.
#[test]
fn a_silent_power_supply_ends_the_round_at_once() {
    let rig = Rig::new(b"AX1200i");
    let mut s = rig.opened(DONGLE);
    s.read().unwrap();
    let before = s.sensors();
    rig.mock.take();
    rig.psu().silent = true;
    assert!(matches!(s.read(), Err(DeviceError::Timeout)));
    assert_eq!(rig.mock.take(), hexes(&[G7_BACK]), "the first selection, nothing after it");
    assert_eq!(s.sensors(), before);
}

/// Section 12: while one of Corsair's programs runs, or before the service knows,
/// the port is closed and nothing goes out; afterwards it is opened and set up again.
#[test]
fn the_port_is_left_to_open_link_hub_while_it_runs() {
    let rig = Rig::new(b"AX1200i");
    rig.set_app(MakersApp::NotKnown);
    let mut s = rig.opened(DONGLE);
    s.read().unwrap();
    assert_eq!(*rig.opens.lock().unwrap(), 0, "not even opened");
    assert!(rig.mock.take().is_empty());
    assert_eq!(s.warning(), None);
    rig.set_app(MakersApp::NoneRuns);
    s.read().unwrap();
    assert_eq!(*rig.opens.lock().unwrap(), 1);
    assert_eq!(rig.mock.take()[..4], hexes(&[G1, G3, G4, G4_FETCH]));
    assert_eq!(value(&s.sensors(), "fan"), Some(600.0));
    rig.set_app(MakersApp::Runs("Open Link Hub"));
    s.read().unwrap();
    assert!(s.bridge.is_none(), "the port is closed");
    assert!(rig.mock.take().is_empty());
    assert!(s.sensors().is_empty());
    assert_eq!(
        s.warning().as_deref(),
        Some("Open Link Hub is running, so Candela leaves the power supply to it until it stops.")
    );
    // iCUE's name stands for its service too, which runs on after its window closes.
    rig.set_app(MakersApp::Runs("iCUE"));
    s.read().unwrap();
    assert_eq!(
        s.warning().as_deref(),
        Some("iCUE or its Corsair service is running, so Candela leaves the power supply to them until both are stopped.")
    );
    rig.set_app(MakersApp::NoneRuns);
    s.read().unwrap();
    assert_eq!(*rig.opens.lock().unwrap(), 2);
    // Set up again, and asked again what it is before anything is selected.
    let again = rig.messages();
    assert_eq!(again[..3], [vec![0x11, 0x02, 0x64, 0, 0, 0, 0], vec![0x00], vec![0x13, 0x03, 0x06, 0x01, 0x07, 0x07, 0x9A]]);
    assert_eq!(s.warning(), None);
    // Opened while it runs: nothing goes out.
    let rig = Rig::new(b"AX1200i");
    rig.set_app(MakersApp::Runs("Open Link Hub"));
    let s = rig.opened(DONGLE);
    assert!(s.bridge.is_none() && rig.mock.take().is_empty());
}

/// A port that doesn't open again (another program has it, or no permission) says why
/// and is tried again every 10 s; a port that is gone ends the device.
#[test]
fn a_port_that_does_not_open_again_is_tried_every_10_s() {
    let rig = Rig::new(b"AX1200i");
    let mut s = rig.opened(DONGLE);
    s.stop().unwrap();
    let held = "/dev/ttyUSB0 is in use by another program: close Open Link Hub or cpsumon, then search for devices again";
    *rig.refuse.lock().unwrap() = Some(held.into());
    s.read().unwrap();
    assert_eq!(s.warning().as_deref(), Some(held));
    assert_eq!(*rig.opens.lock().unwrap(), 2);
    rig.mock.advance(Duration::from_secs(9));
    s.read().unwrap();
    assert_eq!(*rig.opens.lock().unwrap(), 2, "not before 10 s");
    *rig.refuse.lock().unwrap() = None;
    rig.mock.advance(Duration::from_secs(1));
    s.read().unwrap();
    assert_eq!(*rig.opens.lock().unwrap(), 3);
    assert_eq!(s.warning(), None);
    assert_eq!(value(&s.sensors(), "fan"), Some(600.0));
    // At the device search, the reason is the note.
    let rig = Rig::new(b"AX1200i");
    *rig.refuse.lock().unwrap() = Some(held.into());
    assert!(matches!(rig.supply(DONGLE).begin(), Err(DeviceError::Io(why)) if why == held));
}

/// Section 7: stopping closes the port; the next start sets the bridge up again (it
/// may have lost power in a sleep) and asks what it is.
#[test]
fn a_stop_closes_the_port_and_the_next_start_sets_the_bridge_up_again() {
    let rig = Rig::new(b"AX1200i");
    let s = rig.opened(DONGLE);
    let mut d = ReadOnly::new(s);
    d.start().unwrap();
    assert!(!d.sensor_readings().is_empty());
    rig.mock.take();
    d.stop().unwrap();
    assert!(d.source.bridge.is_none());
    assert!(rig.mock.take().is_empty(), "nothing to give back");
    assert!(d.sensor_readings().is_empty());
    d.start().unwrap();
    assert_eq!(rig.mock.take()[..4], hexes(&[G1, G3, G4, G4_FETCH]));
    assert_eq!(*rig.opens.lock().unwrap(), 2);
    assert_eq!(d.source.every(), Duration::from_secs(1));
}

/// Section 8: with another program holding the lock Corsair programs share
/// (Windows), a reading is skipped and nothing goes out.
#[test]
fn nothing_goes_out_while_another_program_holds_the_corsair_lock() {
    use crate::corsair_guard::TAKEN;
    let rig = Rig::new(b"AX1200i");
    let mut s = rig.opened(DONGLE);
    rig.mock.take();
    TAKEN.set(true);
    let r = s.read();
    TAKEN.set(false);
    r.unwrap();
    assert!(rig.mock.take().is_empty());
    assert!(s.sensors().is_empty());
    s.read().unwrap();
    assert_eq!(value(&s.sensors(), "fan"), Some(600.0));
}

/// A power supply as the system lists it, at `usb:1b1c:<pid>:<at>`.
fn seen(pid: u16, at: &str, tty: Option<&str>, driver: Option<&str>) -> Seen {
    Seen {
        pid,
        place: format!("usb:1b1c:{pid:04x}:{at}"),
        serial: None,
        tty: tty.map(str::to_string),
        driver: driver.map(str::to_string),
        instance: String::new(),
    }
}

fn way(system: System, pid: u16, tty: Option<&str>, driver: Option<&str>) -> Way {
    way_in(system, &seen(pid, "1-1", tty, driver))
}

/// Section 3: the way in by system, id and what the system says of the device;
/// nothing is detached or bound.
#[test]
fn the_way_in_goes_by_system_id_and_driver() {
    use System::{Linux, Other, Windows};
    let held = |d: &str| Way::LeftAlone(format!("a driver of the system ({d}) holds it, so Candela leaves it alone"));
    // Linux: the serial port where Linux's driver made one (preferred), else raw USB
    // for the AX1500i and the AX1600i while no driver holds them.
    for pid in [DONGLE, AX1500I] {
        assert_eq!(way(Linux, pid, Some("/dev/ttyUSB1"), Some("cp210x")), Way::SerialPort);
        assert_eq!(way(Linux, pid, None, Some("cp210x")), held("cp210x"));
        assert_eq!(way(Linux, pid, None, Some("usbfs")), held("usbfs"));
    }
    assert_eq!(way(Linux, DONGLE, None, None), Way::LeftAlone(NO_PORT.into()));
    assert_eq!(way(Linux, AX1500I, None, None), Way::RawUsb);
    assert_eq!(way(Linux, AX1600I, None, None), Way::RawUsb);
    assert_eq!(way(Linux, AX1600I, Some("/dev/ttyUSB0"), Some("cp210x")), held("cp210x"), "no port for the AX1600i");
    // Windows: Corsair's driver, or WinUSB the user put on it.
    for pid in [DONGLE, AX1500I, AX1600I] {
        assert_eq!(way(Windows, pid, None, Some("SIUSBXP")), Way::Library);
        assert_eq!(way(Windows, pid, None, Some("siusbxp")), Way::Library);
        assert_eq!(way(Windows, pid, None, Some("WinUSB")), Way::RawUsb);
        assert_eq!(way(Windows, pid, None, None), Way::LeftAlone(NEEDS_DRIVER.into()));
        assert_eq!(
            way(Windows, pid, None, Some("silabser")),
            Way::LeftAlone("its driver (silabser) is neither Corsair's nor WinUSB; the System page says what to do".into())
        );
        assert_eq!(way(Other, pid, None, None), Way::LeftAlone(ELSEWHERE.into()));
    }
    // The ids known by name only, and another's: never a way in.
    for pid in LEFT_OUT.into_iter().chain([0x1C05]) {
        for system in [Linux, Windows] {
            assert_eq!(way(system, pid, Some("/dev/ttyUSB0"), None), Way::LeftAlone(NOT_SUPPORTED.into()));
            assert_eq!(way(system, pid, None, Some("SIUSBXP")), Way::LeftAlone(NOT_SUPPORTED.into()));
        }
        assert_eq!(family_of(pid), None);
    }
    assert_eq!(family_of(DONGLE), Some(Family::Dongle));
    assert_eq!(family_of(AX1500I), Some(Family::Dongle));
    assert_eq!(family_of(AX1600I), Some(Family::Newer));
    // Sections 2 and 3.1: the parts and their endpoints.
    assert_eq!(kind_of(Family::Dongle), Kind { chip: Chip::SerialBridge, out: 0x01, inn: 0x81 });
    assert_eq!(kind_of(Family::Newer), Kind { chip: Chip::Firmware, out: 0x02, inn: 0x82 });
}

/// What the device search's opener was given: the id, the way, and whether it got
/// Silicon Labs' library.
type Given = Mutex<Vec<(u16, Way, bool)>>;

/// What the opener gives back.
type Opened = Result<Box<dyn Device>, String>;

fn opener(given: &Given) -> impl Fn(&Seen, &Way, Option<Arc<Runner>>, &[Seen]) -> Opened + '_ {
    move |s, way, runner, _| {
        given.lock().unwrap().push((s.pid, way.clone(), runner.is_some()));
        match way {
            Way::RawUsb if s.pid == AX1600I => Err("it can't be opened: test".into()),
            _ => Ok(Box::new(ReadOnly::new(Rig::new(b"").supply(DONGLE)))),
        }
    }
}

/// The device search: an id known by name only is a note and never opened, one left
/// alone says why, and Silicon Labs' library is looked for only for one on Corsair's
/// driver.
#[test]
fn the_device_search_opens_each_by_its_way_and_says_why_not() {
    let all = |_: &str, _: (u16, u16)| true;
    // Linux.
    let list = [
        seen(DONGLE, "1-1", Some("/dev/ttyUSB0"), Some("cp210x")),
        seen(0x1C0E, "1-2", None, None),
        seen(AX1500I, "1-3", None, None),
        seen(AX1600I, "1-4", None, Some("usbfs")),
        seen(DONGLE, "1-5", None, None),
    ];
    let asked = Mutex::new(0);
    let library = || {
        *asked.lock().unwrap() += 1;
        Loaded::Missing
    };
    let given = Given::default();
    let d = detect_among(&list, System::Linux, &all, &library, &opener(&given));
    let places = |picks: &[usize]| -> Vec<String> { picks.iter().map(|&i| list[i].place.clone()).collect() };
    assert_eq!(d.devices.iter().map(|f| f.path.clone()).collect::<Vec<_>>(), places(&[0, 2]));
    assert_eq!(d.devices[1].ids, (VID, AX1500I));
    assert_eq!(
        *given.lock().unwrap(),
        [(DONGLE, Way::SerialPort, false), (AX1500I, Way::RawUsb, false)]
    );
    assert_eq!(d.present, places(&[0, 2, 3, 4]));
    assert_eq!(
        d.notes,
        [
            "Corsair AX850i: not supported: no public source describes it",
            "Corsair AX1600i: a driver of the system (usbfs) holds it, so Candela leaves it alone",
            "Corsair AX760i, AX860i or AX1200i: Linux's serial driver for it (cp210x) made no port for it",
        ]
    );
    assert_eq!(*asked.lock().unwrap(), 0);
    // Windows, without the library.
    let list = [
        seen(AX1500I, "2-1", None, Some("SIUSBXP")),
        seen(AX1600I, "2-2", None, Some("SIUSBXP")),
        seen(AX1600I, "2-3", None, Some("WINUSB")),
        seen(DONGLE, "2-4", None, None),
        seen(0x1C01, "2-5", None, Some("SIUSBXP")),
    ];
    let given = Given::default();
    let d = detect_among(&list, System::Windows, &all, &library, &opener(&given));
    assert!(d.devices.is_empty());
    assert_eq!(*given.lock().unwrap(), [(AX1600I, Way::RawUsb, false)]);
    assert_eq!(
        d.notes,
        [
            "Corsair AX1500i: Silicon Labs' library isn't in iCUE's folders; the System page says what to do",
            "Corsair AX1600i: Silicon Labs' library isn't in iCUE's folders; the System page says what to do",
            "Corsair AX1600i: it can't be opened: test",
            "Corsair AX760i, AX860i or AX1200i: needs Corsair's driver (iCUE installs it) or WinUSB; the System page says how",
            "Corsair Link USB dongle (1C01): not supported: no public source describes it",
        ]
    );
    assert_eq!(*asked.lock().unwrap(), 2, "once for each on Corsair's driver");
    // With the library, and the first one not wanted.
    let (runner, _) = Runner::start(Box::new(crate::usbxpress::tests::Fake::default()), Duration::from_secs(5)).unwrap();
    let asked = Mutex::new(0);
    let library = || {
        *asked.lock().unwrap() += 1;
        Loaded::Ready(Arc::clone(&runner))
    };
    let not_first = |place: &str, _: (u16, u16)| place != list[0].place;
    let given = Given::default();
    let d = detect_among(&list, System::Windows, &not_first, &library, &opener(&given));
    assert_eq!(*given.lock().unwrap(), [(AX1600I, Way::Library, true), (AX1600I, Way::RawUsb, false)]);
    assert_eq!(d.devices.len(), 1);
    assert_eq!(d.present, places_of(&list[..4]));
    assert_eq!(*asked.lock().unwrap(), 1);
    // Elsewhere: none.
    let given = Given::default();
    let d = detect_among(&list[..1], System::Other, &all, &library, &opener(&given));
    assert!(given.lock().unwrap().is_empty());
    assert_eq!(d.notes, ["Corsair AX1500i: Candela reads the AXi power supplies on Linux and Windows only"]);
}

fn places_of(list: &[Seen]) -> Vec<String> {
    list.iter().map(|s| s.place.clone()).collect()
}

/// Section 10: the USB serial number is the id, unless another power supply with the
/// same ids shows the same one (the AX1500i's may be a placeholder): then the place.
#[test]
fn the_id_is_the_serial_unless_another_with_its_ids_shows_the_same() {
    let with = |pid, at, serial: Option<&str>| Seen { serial: serial.map(str::to_string), ..seen(pid, at, None, None) };
    let a = with(AX1500I, "1-1", Some("A1"));
    let b = with(AX1500I, "1-2", Some("A1"));
    let c = with(AX1600I, "1-3", Some("A1"));
    let d = with(DONGLE, "1-4", None);
    let all = [a.clone(), b.clone(), c.clone(), d.clone()];
    assert_eq!(id_of(&a, &all), "corsair_axi:1b1c:1c02:usb:1b1c:1c02:1-1");
    assert_eq!(id_of(&b, &all), "corsair_axi:1b1c:1c02:usb:1b1c:1c02:1-2");
    assert_eq!(id_of(&c, &all), "corsair_axi:1b1c:1c11:A1");
    assert_eq!(id_of(&d, &all), "corsair_axi:1b1c:1c00:usb:1b1c:1c00:1-4");
    assert_eq!(id_of(&a, &all[..1]), "corsair_axi:1b1c:1c02:A1");
}

/// Linux: the port and the driver of interface 0 are read from sysfs, and nothing
/// else is looked at.
#[cfg(target_os = "linux")]
#[test]
fn the_port_and_the_driver_of_interface_0_come_from_sysfs() {
    let root = std::env::temp_dir().join(format!("candela-axi-sysfs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let device = root.join("1-4");
    let (zero, one) = (device.join("1-4:1.0"), device.join("1-4:1.1"));
    std::fs::create_dir_all(zero.join("ttyUSB3")).unwrap();
    std::fs::create_dir_all(one.join("ttyUSB0")).unwrap();
    std::fs::write(zero.join("bInterfaceNumber"), "00\n").unwrap();
    std::fs::write(one.join("bInterfaceNumber"), "01\n").unwrap();
    std::os::unix::fs::symlink("../../../../bus/usb-serial/drivers/cp210x", zero.join("driver")).unwrap();
    let seen = |d: &Path| interface_zero(d).map(|z| (z.path, z.tty, z.driver));
    assert_eq!(seen(&device), Some((zero.clone(), Some("ttyUSB3".into()), Some("cp210x".into()))));
    std::fs::remove_dir(zero.join("ttyUSB3")).unwrap();
    std::fs::remove_file(zero.join("driver")).unwrap();
    assert_eq!(seen(&device), Some((zero.clone(), None, None)));
    std::fs::write(zero.join("bInterfaceNumber"), "02\n").unwrap();
    std::fs::create_dir_all(zero.join("ttyUSB3")).unwrap();
    assert_eq!(seen(&device), None, "no interface 0");
    assert_eq!(seen(&root.join("2-1")), None);
    std::fs::remove_dir_all(&root).unwrap();
}

/// A pretend sysfs in a temporary folder: USB devices under `devices`, the system's
/// list of serial ports under `class/tty`, and the power supplies' places.
#[cfg(target_os = "linux")]
struct FakeSys {
    root: PathBuf,
    places: Arc<Mutex<HashMap<String, PathBuf>>>,
}

#[cfg(target_os = "linux")]
impl FakeSys {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("candela-axi-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["devices", "class/tty", "dev"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        Self { root, places: Arc::default() }
    }

    /// A USB device in bus folder `at` whose interface 0 has `driver` and the port
    /// `tty`, listed in `class/tty`.
    fn device(&self, at: &str, driver: &str, tty: &str) {
        let device = self.root.join("devices").join(at);
        let _ = std::fs::remove_dir_all(&device);
        let zero = device.join(format!("{at}:1.0"));
        std::fs::create_dir_all(zero.join(tty)).unwrap();
        std::fs::write(zero.join("bInterfaceNumber"), "00\n").unwrap();
        std::os::unix::fs::symlink(format!("../../../bus/drivers/{driver}"), zero.join("driver")).unwrap();
        self.tty(tty, at);
        self.number(at, tty, number_of(tty));
    }

    /// The device number the system's list gives for `tty` below the device in `at`.
    fn number(&self, at: &str, tty: &str, (major, minor): (u32, u32)) {
        let file = self.root.join("devices").join(at).join(format!("{at}:1.0")).join(tty).join("dev");
        std::fs::write(file, format!("{major}:{minor}\n")).unwrap();
    }

    /// `class/tty/<tty>`, pointing below interface 0 of the device in `at`.
    fn tty(&self, tty: &str, at: &str) {
        let link = self.root.join("class/tty").join(tty);
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(format!("../../devices/{at}/{at}:1.0/{tty}"), link).unwrap();
    }

    /// The power supply at `place` is the device in `at`; `None`: none is there.
    fn place(&self, place: &str, at: Option<&str>) {
        let mut places = self.places.lock().unwrap();
        match at {
            Some(at) => places.insert(place.into(), self.root.join("devices").join(at)),
            None => places.remove(place),
        };
    }

    fn ports(&self) -> Ports {
        let places = Arc::clone(&self.places);
        Ports {
            at: Box::new(move |p| places.lock().unwrap().get(p).cloned()),
            ttys: self.root.join("class/tty"),
            dev: self.root.join("dev"),
        }
    }

    fn dev(&self, tty: &str) -> String {
        self.root.join("dev").join(tty).to_string_lossy().into_owned()
    }
}

#[cfg(target_os = "linux")]
impl Drop for FakeSys {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// The device number of `ttyUSB<n>`, as Linux gives it: 188, n.
#[cfg(target_os = "linux")]
fn number_of(tty: &str) -> (u32, u32) {
    (188, tty.trim_start_matches("ttyUSB").parse().unwrap())
}

/// The rig's port, opened as the device with this number.
#[cfg(target_os = "linux")]
struct Numbered(MockSerial, (u32, u32));

#[cfg(target_os = "linux")]
impl SerialIo for Numbered {
    fn write_message(&mut self, data: &[u8]) -> DeviceResult<()> {
        SerialIo::write_message(&mut self.0, data)
    }
    fn read(&mut self, buf: &mut [u8], timeout: Duration) -> DeviceResult<usize> {
        SerialIo::read(&mut self.0, buf, timeout)
    }
    fn clear_input(&mut self) -> DeviceResult<()> {
        SerialIo::clear_input(&mut self.0)
    }
    fn now(&self) -> Instant {
        SerialIo::now(&self.0)
    }
    fn pause(&mut self, d: Duration) {
        SerialIo::pause(&mut self.0, d);
    }
    fn device_number(&self) -> Option<(u32, u32)> {
        Some(self.1)
    }
}

/// An opener that notes each port it is asked to open and gives the rig's port as the
/// device of that path's number, after doing `meanwhile` (what changes while the port
/// opens).
#[cfg(target_os = "linux")]
fn noting(opened: &Arc<Mutex<Vec<String>>>, rig: &Rig, meanwhile: impl Fn() + Send + 'static) -> PortOpener {
    let (opened, mock) = (Arc::clone(opened), rig.mock.clone());
    Box::new(move |p: &UsbPort| {
        assert_eq!((p.vid, p.pid, p.interface), (VID, DONGLE, Some(0)));
        opened.lock().unwrap().push(p.path.clone());
        meanwhile();
        let tty = Path::new(&p.path).file_name().unwrap().to_string_lossy().into_owned();
        Ok(Box::new(Numbered(mock.clone(), number_of(&tty))) as Box<dyn SerialIo>)
    })
}

/// The review's dangerous finding: a port's path from the listing is never opened.
/// At every open the port is found again from the power supply's place on USB, and
/// opened only while it is interface 0's of the device there with Linux's serial
/// driver bound; after the open it is looked at once more.
#[cfg(target_os = "linux")]
#[test]
fn the_serial_port_is_found_again_from_the_place_at_every_open() {
    let rig = Rig::new(b"AX1200i");
    let axi = seen(DONGLE, "1-4", Some("/dev/ttyUSB0"), Some("cp210x"));
    // The ports' numbers swapped since the listing: the power supply's is ttyUSB1 now,
    // and ttyUSB0 is another device's (not a power supply, so at no place of one).
    let sys = FakeSys::new("swap");
    sys.device("1-4", "cp210x", "ttyUSB1");
    sys.device("1-5", "cp210x", "ttyUSB0");
    sys.place(&axi.place, Some("1-4"));
    let opened = Arc::new(Mutex::new(Vec::new()));
    let connect = serial_connector(&axi, sys.ports(), noting(&opened, &rig, || {}));
    let mut s = rig.supply_on(DONGLE, connect);
    s.begin().unwrap();
    assert_eq!(*opened.lock().unwrap(), [sys.dev("ttyUSB1")], "the power supply's new port, never ttyUSB0");
    assert_eq!(s.knows, Knows::Model(Model::Ax1200i));
    // Gone from its place: nothing is opened and it ends gone.
    sys.place(&axi.place, None);
    s.let_go();
    assert!(matches!(s.read(), Err(DeviceError::Disconnected)));
    assert_eq!(opened.lock().unwrap().len(), 1);
    // Another driver at interface 0: nothing is opened, and it says why.
    sys.place(&axi.place, Some("1-4"));
    sys.device("1-4", "usbfs", "ttyUSB1");
    let connect_once = |meanwhile: Box<dyn Fn() + Send>| {
        let mut c = serial_connector(&axi, sys.ports(), noting(&opened, &rig, meanwhile));
        format!("{:?}", c().map(|_| ()))
    };
    let failed = |e: DeviceError| format!("{:?}", Err::<(), _>(e));
    let held = "a driver of the system (usbfs) holds it, so Candela leaves it alone".to_string();
    assert_eq!(connect_once(Box::new(|| {})), failed(DeviceError::Io(held)));
    // A port the system's list doesn't put below that interface.
    sys.device("1-4", "cp210x", "ttyUSB1");
    sys.tty("ttyUSB1", "1-5");
    assert_eq!(connect_once(Box::new(|| {})), failed(DeviceError::Io(MOVED.into())));
    // No port, or no driver at all.
    sys.device("1-4", "cp210x", "ttyUSB1");
    std::fs::remove_dir_all(sys.root.join("devices/1-4/1-4:1.0/ttyUSB1")).unwrap();
    assert_eq!(connect_once(Box::new(|| {})), failed(DeviceError::Io(NO_PORT.into())));
    std::fs::remove_file(sys.root.join("devices/1-4/1-4:1.0/driver")).unwrap();
    assert_eq!(connect_once(Box::new(|| {})), failed(DeviceError::Io(NO_PORT.into())));
    assert_eq!(opened.lock().unwrap().len(), 1, "none of these was opened");
    // What changes while the port opens: the port is closed unused.
    sys.device("1-4", "cp210x", "ttyUSB1");
    let root = sys.root.clone();
    let swap = move || {
        let zero = root.join("devices/1-4/1-4:1.0");
        std::fs::rename(zero.join("ttyUSB1"), zero.join("ttyUSB2")).unwrap();
        std::os::unix::fs::symlink("../../devices/1-4/1-4:1.0/ttyUSB2", root.join("class/tty/ttyUSB2")).unwrap();
    };
    assert_eq!(connect_once(Box::new(swap)), failed(DeviceError::Io(MOVED.into())));
    sys.device("1-4", "cp210x", "ttyUSB1");
    let (places, place) = (Arc::clone(&sys.places), axi.place.clone());
    let unplug = move || drop(places.lock().unwrap().remove(&place));
    assert_eq!(connect_once(Box::new(unplug)), failed(DeviceError::Disconnected));
    assert_eq!(opened.lock().unwrap()[1..], [sys.dev("ttyUSB1"), sys.dev("ttyUSB1")]);
    // The node opened isn't the device the system's list gives for that tty: closed
    // unused.
    sys.place(&axi.place, Some("1-4"));
    sys.number("1-4", "ttyUSB1", (188, 7));
    assert_eq!(connect_once(Box::new(|| {})), failed(DeviceError::Io(MOVED.into())));
    assert_eq!(opened.lock().unwrap().len(), 4);
    // A tty the list gives no number for isn't opened.
    std::fs::remove_file(sys.root.join("devices/1-4/1-4:1.0/ttyUSB1/dev")).unwrap();
    assert_eq!(connect_once(Box::new(|| {})), failed(DeviceError::Io(NO_PORT.into())));
    assert_eq!(opened.lock().unwrap().len(), 4);
    // And back as it was: opened.
    sys.number("1-4", "ttyUSB1", (188, 1));
    assert_eq!(connect_once(Box::new(|| {})), "Ok(())");
}

/// Section 2: three ids driven, four known by name only and listed as not driven; no
/// device rule can take any of them.
#[test]
fn its_ids_are_kept_from_device_rules_and_those_known_by_name_are_not_driven() {
    use crate::rules::{UsbId, known_hid, may_take};
    let ids: Vec<u16> = SUPPORTED.iter().filter_map(|e| e.pid).collect();
    assert_eq!(ids, [0x1C00, 0x1C02, 0x1C11, 0x1C0E, 0x1C0F, 0x1C10, 0x1C01]);
    assert!(SUPPORTED.iter().all(|e| e.experimental && e.driver == DRIVER && e.vid == VID));
    for pid in ids {
        let by_name = LEFT_OUT.contains(&pid);
        assert_eq!(driven(pid) == Driven::Not, by_name, "{pid:04x}");
        assert_eq!(family_of(pid).is_some(), !by_name, "{pid:04x}");
        let id = UsbId { vid: VID, pid };
        assert!(known_hid(id).is_none(), "{id}: no rule can be like it");
        assert!(may_take(id).is_err(), "{id}");
    }
    let d = crate::descriptor(DRIVER).unwrap();
    for c in [Control::Power, Control::Readings, Control::Temperatures] {
        assert!(d.has(c), "{c:?}");
    }
    assert!(!d.has(Control::Fans) && !d.has(Control::Lighting) && !d.has(Control::Pump));
    assert!(matches!(d.open, crate::Open::Usb) && d.experimental);
}
