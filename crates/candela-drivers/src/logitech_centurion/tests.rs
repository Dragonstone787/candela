//! Tests of the Centurion driver: the golden packets of section 13 byte for byte,
//! the allow-list against sections 6 and 11 (an oracle of each, written from the
//! description's tables, apart from the gate), reply matching, events, the LED
//! layout, the limits of section 8 and the sequences of section 7.

use super::*;
use crate::logitech_interface::{self, Interface, fixtures};
use candela_core::DeviceError;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

// ---------------------------------------------------------------------------
// The wire

/// A scripted collection: input reports in order (an empty one is a read that
/// times out), and the reports written.
#[derive(Clone, Default)]
struct Wire {
    input: Arc<Mutex<VecDeque<Vec<u8>>>>,
    written: Arc<Mutex<Vec<Vec<u8>>>>,
}

impl Wire {
    fn push(&self, r: Vec<u8>) {
        self.input.lock().unwrap().push_back(r);
    }

    fn take(&self) -> Vec<Vec<u8>> {
        std::mem::take(&mut *self.written.lock().unwrap())
    }

    fn left(&self) -> usize {
        self.input.lock().unwrap().len()
    }
}

impl HidIo for Wire {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        assert_eq!(
            data.len(),
            64,
            "every report is 64 bytes: {}",
            gate::hex(data)
        );
        self.written.lock().unwrap().push(data.to_vec());
        Ok(data.len())
    }

    fn read_timeout(&mut self, buf: &mut [u8], _timeout_ms: i32) -> DeviceResult<usize> {
        match self.input.lock().unwrap().pop_front() {
            Some(r) if !r.is_empty() => {
                let n = r.len().min(buf.len());
                buf[..n].copy_from_slice(&r[..n]);
                Ok(n)
            }
            _ => Err(DeviceError::Timeout),
        }
    }

    fn send_feature_report(&mut self, _data: &[u8]) -> DeviceResult<()> {
        panic!("Centurion has no feature reports");
    }

    fn get_feature_report(&mut self, _buf: &mut [u8]) -> DeviceResult<usize> {
        panic!("Centurion has no feature reports");
    }
}

/// A report from hex, zero-padded to 64 bytes.
fn h(hex: &str) -> Vec<u8> {
    let mut v: Vec<u8> = hex
        .split_whitespace()
        .map(|b| u8::from_str_radix(b, 16).unwrap())
        .collect();
    assert!(v.len() <= 64, "{hex}");
    v.resize(64, 0);
    v
}

fn hexes(reports: &[Vec<u8>]) -> Vec<String> {
    reports
        .iter()
        .map(|r| {
            let end = r.iter().rposition(|b| *b != 0).map_or(0, |i| i + 1);
            gate::hex(&r[..end])
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Builders, tied to the golden packets in `the_builders_make_the_goldens`

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum V {
    A,
    B,
}

const BRIDGE: u8 = 0x03;

/// One report carrying `payload` with `flags`.
fn report(v: V, flags: u8, payload: &[u8]) -> Vec<u8> {
    let mut r = match v {
        V::A => vec![0x51],
        V::B => vec![0x50, 0x23],
    };
    r.push(payload.len() as u8 + 1);
    r.push(flags);
    r.extend_from_slice(payload);
    r.resize(64, 0);
    r
}

/// A message through the bridge with its 16-bit length word.
fn bridged(head: [u8; 2], inner: &[u8]) -> Vec<u8> {
    [&head[..], &(inner.len() as u16).to_be_bytes(), inner].concat()
}

/// Candela's request to the headset's feature at `index`.
fn ask(v: V, index: u8, function: u8, params: &[u8]) -> Vec<u8> {
    let inner = [&[0x00, index, (function << 4) | 0x0C][..], params].concat();
    report(v, 0, &bridged([BRIDGE, 0x1C], &inner))
}

/// The headset's answer to it.
fn answer(v: V, index: u8, function: u8, data: &[u8]) -> Vec<u8> {
    let inner = [&[0x00, index, (function << 4) | 0x0C][..], data].concat();
    report(v, 0, &bridged([BRIDGE, 0x10], &inner))
}

/// The headset's error for it.
fn refusal(v: V, index: u8, function: u8, code: u8) -> Vec<u8> {
    let inner = [0x00, 0xFF, index, (function << 4) | 0x0C, code];
    report(v, 0, &bridged([BRIDGE, 0x10], &inner))
}

/// The receiver's acknowledgement.
fn ack(v: V) -> Vec<u8> {
    report(v, 0, &[BRIDGE, 0x1C])
}

/// An event of the headset's feature at `index`.
fn event(v: V, index: u8, function: u8, data: &[u8]) -> Vec<u8> {
    let inner = [&[0x00, index, function << 4][..], data].concat();
    report(v, 0, &bridged([BRIDGE, 0x10], &inner))
}

fn connection(v: V, on: bool) -> Vec<u8> {
    report(v, 0, &[BRIDGE, 0x00, 0x00, u8::from(on)])
}

fn status_request(v: V) -> Vec<u8> {
    report(v, 0, &[BRIDGE, 0x0C])
}

fn status_answer(v: V, on: bool) -> Vec<u8> {
    report(v, 0, &[BRIDGE, 0x0C, 0x03, 0xE8, 0x00, u8::from(on), 0x01])
}

/// The reports Candela writes, joined into messages again (the flags of section
/// 3), apart from the driver's own code.
fn messages(v: V, reports: &[Vec<u8>]) -> Vec<Vec<u8>> {
    let at = if v == V::A { 1 } else { 2 };
    let mut out = Vec::new();
    let mut joined = Vec::new();
    for r in reports {
        let len = usize::from(r[at]);
        joined.extend_from_slice(&r[at + 2..at + 1 + len]);
        if r[at + 1] % 2 == 0 {
            out.push(std::mem::take(&mut joined));
        }
    }
    assert!(joined.is_empty(), "a message cut short");
    out
}

// ---------------------------------------------------------------------------
// The headsets of the tests: feature id, index, version

use feature::{BATTERY, EQUALISER, INFO, LIGHTING, MUTE, PROMPTS, PROTECTION, SIDETONE, SLEEP};

/// The G522 of section 13's packets (the information feature's index is made
/// up). The last rows are features the driver never looks up, at indexes the
/// oracle of section 11 knows.
const G522: &[(u16, u8, u8)] = &[
    (BATTERY, 0x05, 3),
    (INFO, 0x02, 6),
    (SIDETONE, 0x0D, 2),
    (SLEEP, 0x14, 4),
    (MUTE, 0x15, 2),
    (PROMPTS, 0x1A, 2),
    (PROTECTION, 0x19, 1),
    (LIGHTING, 0x11, 1),
];
/// The PRO X 2 of section 13's packets.
const PRO_X_2: &[(u16, u8, u8)] = &[
    (BATTERY, 0x04, 2),
    (INFO, 0x02, 5),
    (SIDETONE, 0x07, 1),
    (SLEEP, 0x06, 1),
    (EQUALISER, 0x09, 1),
];
/// Features of section 11 at indexes of their own, for the oracle and the gate
/// tests: the G522/G325 equaliser, stored effects, start-up effects, profiles,
/// host identity and configuration, microphone processing and others.
const FORBIDDEN: &[(u16, u8)] = &[
    (0x020D, 0x0F),
    (0x0621, 0x12),
    (0x0622, 0x13),
    (0x0634, 0x16),
    (0x010A, 0x17),
    (0x0305, 0x18),
    (0x0309, 0x1B),
    (0x0005, 0x1C),
    (0x0004, 0x1D),
    (0x0900, 0x1E),
    (0x0904, 0x1F),
    (0x0908, 0x20),
    (0x020E, 0x21),
    (0x0617, 0x22),
    (0x0623, 0x23),
    (0x060D, 0x24),
    (0x0103, 0x25),
    (0x0110, 0x26),
    (0x0115, 0x27),
    (0x0611, 0x28),
    (0x0602, 0x29),
    (0x060E, 0x2A),
    (0x0609, 0x2B),
    (0x0631, 0x2C),
];

fn index_of(map: &[(u16, u8, u8)], id: u16) -> u8 {
    map.iter().find(|f| f.0 == id).expect("in the map").1
}

fn id_of(map: &[(u16, u8, u8)], index: u8) -> Option<(u16, u8)> {
    map.iter()
        .find(|f| f.1 == index)
        .map(|f| (f.0, f.2))
        .or_else(|| FORBIDDEN.iter().find(|f| f.1 == index).map(|f| (f.0, 0)))
}

// ---------------------------------------------------------------------------
// The oracles

/// Section 6, row by row: whether `m` (a whole message as written) is one of its
/// requests. `map` names the headset's indexes; the receiver's are those of
/// section 4.3.
fn in_section_6(bridged: bool, map: &[(u16, u8, u8)], m: &[u8]) -> bool {
    // Direct: a root lookup, the bridge's status.
    match m {
        [0x00, 0x0C, _, _] => return true,
        [BRIDGE, 0x0C] if bridged => return true,
        _ => {}
    }
    let inner = if bridged {
        match m {
            [BRIDGE, 0x1C, high, low, 0x00, inner @ ..]
                if high & 0xF0 == 0
                    && usize::from(u16::from_be_bytes([*high, *low])) == inner.len() + 1 =>
            {
                inner
            }
            _ => return false,
        }
    } else {
        m
    };
    match inner {
        [0x00, 0x0C, _, _] | [0x00, 0x1C, _, 0x00, 0x00] => return true,
        _ => {}
    }
    let [index, f, p @ ..] = inner else {
        return false;
    };
    let Some((id, version)) = id_of(map, *index) else {
        return false;
    };
    match (id, *f, p) {
        (INFO, 0x0C | 0x1C | 0x2C, []) => true,
        (BATTERY, 0x0C, []) => true,
        (SIDETONE, 0x0C, []) => true,
        (SIDETONE, 0x2C, []) => version == 2,
        (SIDETONE, 0x1C, [0x01, l]) => version == 1 && *l <= 0x64,
        (SIDETONE, 0x1C, [0x01, 0xFF, _]) => version == 2,
        (SLEEP, 0x0C, []) => true,
        (SLEEP, 0x1C, [_]) => version <= 2,
        (SLEEP, 0x1C, [_, _, _]) => version == 4,
        (MUTE, 0x0C | 0x3C, []) => true,
        (MUTE, 0x2C, [0x00 | 0x01]) => true,
        (PROMPTS, 0x4C, []) => true,
        (PROMPTS, 0x5C, [0x00, _]) => true,
        (PROTECTION, 0x0C, []) => true,
        (PROTECTION, 0x1C, [0x00 | 0x01]) => true,
        (EQUALISER, 0x0C, []) => true,
        (EQUALISER, 0x1C, [0x00 | 0x80]) => true,
        (EQUALISER, 0x2C, [0x00, 0x05, ..]) => inner.len() + 1 == 256,
        (LIGHTING, 0x7C | 0x1C, []) => true,
        (LIGHTING, 0x8C, [0x00 | 0x01]) => true,
        (LIGHTING, 0x4C, [n, ranges @ ..]) => ranges.len() == 5 * usize::from(*n),
        (LIGHTING, 0x6C, [0x01, 0x00, 0x00, 0x00]) => true,
        _ => false,
    }
}

/// Section 11, row by row: whether `m` is one of its forbidden requests.
fn in_section_11(bridged: bool, map: &[(u16, u8, u8)], m: &[u8]) -> bool {
    // The receiver's firmware update and pairing features (indexes 4 and 5 in
    // section 4.3's example), every function.
    if bridged && matches!(m.first(), Some(0x04 | 0x05)) {
        return true;
    }
    let inner = if bridged {
        match m {
            [BRIDGE, 0x1C, _, _, 0x00, inner @ ..] => inner,
            _ => return false,
        }
    } else {
        m
    };
    let [index, f, p @ ..] = inner else {
        return false;
    };
    let Some((id, _)) = id_of(map, *index) else {
        return false;
    };
    let function = f >> 4;
    match id {
        EQUALISER => function == 2 && p.first() == Some(&0x80),
        LIGHTING => function == 6 && p.first() == Some(&0x02),
        0x020D => matches!(function, 2 | 4 | 7 | 9),
        0x0611 => function == 2,
        0x0602 => function == 1,
        0x0621 | 0x0622 | 0x0634 | 0x010A | 0x0309 | 0x0305 | 0x0005 | 0x0004 | 0x020E | 0x0617
        | 0x0623 | 0x060D | 0x0103 | 0x0110 | 0x0115 | 0x060E | 0x0609 | 0x0631 => true,
        0x0900..=0x0908 => true,
        _ => false,
    }
}

// ---------------------------------------------------------------------------
// Scripts

/// What Candela must write, and what the device answers, in order.
struct Script {
    v: V,
    map: &'static [(u16, u8, u8)],
    bridged: bool,
    wire: Wire,
    clock: Clock,
    expect: Vec<Vec<u8>>,
}

impl Script {
    fn new(v: V, map: &'static [(u16, u8, u8)]) -> Self {
        Self {
            v,
            map,
            bridged: true,
            wire: Wire::default(),
            clock: Clock::manual(),
            expect: Vec::new(),
        }
    }

    /// A read finds nothing: the drain at open, a poll.
    fn quiet(&mut self) {
        self.wire.push(Vec::new());
    }

    /// The device says `r` on its own.
    fn arrives(&mut self, r: Vec<u8>) {
        self.wire.push(r);
    }

    /// Candela writes `req`; `replies` come back in order.
    fn sends(&mut self, req: Vec<u8>, replies: Vec<Vec<u8>>) {
        self.expect.push(req);
        for r in replies {
            self.wire.push(r);
        }
    }

    /// Candela writes `req` and nothing answers.
    fn unanswered(&mut self, req: Vec<u8>) {
        self.expect.push(req);
        self.quiet();
    }

    /// A request to the headset's feature `id`, acknowledged and answered.
    fn asks(&mut self, id: u16, function: u8, params: &[u8], data: &[u8]) {
        let (v, i) = (self.v, index_of(self.map, id));
        self.sends(
            ask(v, i, function, params),
            vec![ack(v), answer(v, i, function, data)],
        );
    }

    /// The lookups of the headset's features.
    fn lookups(&mut self) {
        let v = self.v;
        for &(id, index, version) in self.map {
            self.sends(
                ask(v, 0, 0, &id.to_be_bytes()),
                vec![ack(v), answer(v, 0, 0, &[index, 0x00, version])],
            );
        }
    }

    fn open(&self, pid: u16) -> Result<Centurion<Wire>, String> {
        let model = MODELS.iter().find(|m| m.pid == pid).unwrap();
        let info = DeviceInfo {
            id: format!("{DRIVER}:test"),
            name: model.name.into(),
            vendor: "Logitech".into(),
            kind: DeviceKind::Headset,
            driver: DRIVER.into(),
            location: "test".into(),
            serial: None,
            firmware: None,
            product: None,
        };
        Centurion::open(self.wire.clone(), model, info, self.clock.clone())
    }

    /// The writes were exactly those expected, every reply was read, and every
    /// message is in section 6 and none in section 11.
    fn check(&mut self) {
        let written = self.wire.take();
        assert_eq!(hexes(&written), hexes(&self.expect));
        assert_eq!(self.wire.left(), 0, "replies left unread");
        for m in messages(self.v, &written) {
            assert!(
                in_section_6(self.bridged, self.map, &m),
                "not in section 6: {}",
                gate::hex(&m)
            );
            assert!(
                !in_section_11(self.bridged, self.map, &m),
                "in section 11: {}",
                gate::hex(&m)
            );
        }
        self.expect.clear();
    }

    fn pass(&self, ms: u64) {
        self.clock.passed(Duration::from_millis(ms));
    }
}

/// The G522's headset as it comes back, with section 13's packets.
fn g522_comes_back(s: &mut Script) {
    g522_comes_back_reading(s, &[0x01, 0x8B]);
}

/// [`g522_comes_back`], with battery protection reading `protection`.
fn g522_comes_back_reading(s: &mut Script, protection: &[u8]) {
    let v = V::B;
    // Its battery's lookup is the golden one; the others are built alike.
    for &(id, index, version) in G522 {
        if id == BATTERY {
            s.sends(
                h("50 23 0A 00 03 1C 00 05 00 00 0C 01 04"),
                vec![
                    h("50 23 03 00 03 1C"),
                    h("50 23 0B 00 03 10 00 06 00 00 0C 05 00 03"),
                ],
            );
        } else {
            s.sends(
                ask(v, 0, 0, &id.to_be_bytes()),
                vec![ack(v), answer(v, 0, 0, &[index, 0x00, version])],
            );
        }
    }
    s.asks(INFO, 0, &[], &[0x33, 0x01, 0x05, 0x09]);
    s.asks(INFO, 1, &[], &[0x01, 0x04, 0x08, 0x89]);
    s.sends(
        h("50 23 08 00 03 1C 00 03 00 05 0C"),
        vec![
            h("50 23 03 00 03 1C"),
            h("50 23 0B 00 03 10 00 06 00 05 0C 51 50 00"),
        ],
    );
    s.sends(
        h("50 23 08 00 03 1C 00 03 00 0D 2C"),
        vec![ack(v), answer(v, 0x0D, 2, &[0xE8, 0x09, 0x0A])],
    );
    s.sends(
        h("50 23 08 00 03 1C 00 03 00 0D 0C"),
        vec![ack(v), answer(v, 0x0D, 0, &[0x01, 0x01, 0x00, 0x00])],
    );
    s.sends(
        h("50 23 08 00 03 1C 00 03 00 14 0C"),
        vec![ack(v), h("50 23 0B 00 03 10 00 06 00 14 0C 1E 01 10")],
    );
    s.sends(
        h("50 23 08 00 03 1C 00 03 00 15 3C"),
        vec![ack(v), answer(v, 0x15, 3, &[0x01])],
    );
    s.sends(
        h("50 23 08 00 03 1C 00 03 00 1A 4C"),
        vec![ack(v), answer(v, 0x1A, 4, &[0x00, 0x01])],
    );
    s.sends(
        h("50 23 08 00 03 1C 00 03 00 19 0C"),
        vec![ack(v), answer(v, 0x19, 0, protection)],
    );
    s.sends(
        h("50 23 08 00 03 1C 00 03 00 15 0C"),
        vec![ack(v), answer(v, 0x15, 0, &[0x01])],
    );
}

/// The G522's open with its headset on (section 13's discovery packets).
fn g522_open(s: &mut Script) -> Centurion<Wire> {
    s.quiet();
    s.sends(
        h("50 23 05 00 00 0C 00 03"),
        vec![h("50 23 06 00 00 0C 03 00 01")],
    );
    s.sends(
        h("50 23 03 00 03 0C"),
        vec![h("50 23 08 00 03 0C 03 E8 00 01 01")],
    );
    g522_comes_back(s);
    let d = s.open(0x0B18).expect("open");
    s.check();
    d
}

/// The G522 takes its lighting (section 13's packets).
fn g522_takes_lighting(s: &mut Script) {
    s.sends(
        h("50 23 08 00 03 1C 00 03 00 11 7C"),
        vec![ack(V::B), answer(V::B, 0x11, 7, &[0x00])],
    );
    s.sends(
        h("50 23 09 00 03 1C 00 04 00 11 8C 01"),
        vec![
            ack(V::B),
            h("50 23 08 00 03 10 00 03 00 11 8C"),
            event(V::B, 0x11, 0, &[0x01]),
        ],
    );
    s.sends(
        h("50 23 08 00 03 1C 00 03 00 11 1C"),
        vec![
            ack(V::B),
            h("50 23 11 00 03 10 00 0C 00 11 1C 08 01 02 03 04 05 06 07 08"),
        ],
    );
}

/// The G522 opened and started: the lighting taken.
fn g522_started(s: &mut Script) -> Centurion<Wire> {
    let mut d = g522_open(s);
    s.quiet();
    s.sends(status_request(V::B), vec![status_answer(V::B, true)]);
    g522_takes_lighting(s);
    d.start().unwrap();
    s.check();
    d
}

/// The working slot as read, flat.
const FLAT_READ: [u8; 22] = [
    0x00, 0x05, 0x00, 0x50, 0x00, 0x02, 0x00, 0xF0, 0x00, 0x02, 0x02, 0xEE, 0x00, 0x02, 0x08, 0x98,
    0x00, 0x02, 0x19, 0xC8, 0x00, 0x02,
];

/// The PRO X 2's headset as it comes back.
fn pro_x_2_comes_back(s: &mut Script) {
    s.lookups();
    s.asks(INFO, 0, &[], &[0x1A, 0xFF, 0x05, 0x08]);
    s.asks(INFO, 1, &[], &[0x01, 0x02, 0x00, 0x02]);
    s.sends(
        h("51 08 00 03 1C 00 03 00 04 0C"),
        vec![
            h("51 03 00 03 1C"),
            h("51 0B 00 03 10 00 06 00 04 0C 34 34 00"),
        ],
    );
    s.sends(
        h("51 08 00 03 1C 00 03 00 07 0C"),
        vec![ack(V::A), h("51 0B 00 03 10 00 06 00 07 0C 01 01 64")],
    );
    s.sends(
        h("51 08 00 03 1C 00 03 00 06 0C"),
        vec![ack(V::A), answer(V::A, 0x06, 0, &[0x1E])],
    );
    s.sends(
        h("51 08 00 03 1C 00 03 00 09 0C"),
        vec![
            ack(V::A),
            answer(V::A, 0x09, 0, &[0x80, 0x18, 0xF4, 0x0C, 0x05]),
        ],
    );
    s.sends(
        h("51 09 00 03 1C 00 04 00 09 1C 00"),
        vec![ack(V::A), answer(V::A, 0x09, 1, &FLAT_READ)],
    );
}

fn pro_x_2_open(s: &mut Script) -> Centurion<Wire> {
    s.quiet();
    s.sends(
        h("51 05 00 00 0C 00 03"),
        vec![h("51 06 00 00 0C 03 00 01")],
    );
    s.sends(
        h("51 03 00 03 0C"),
        vec![h("51 08 00 03 0C 03 7A 00 01 01")],
    );
    pro_x_2_comes_back(s);
    let d = s.open(0x0AF7).expect("open");
    s.check();
    d
}

fn pro_x_2_started(s: &mut Script) -> Centurion<Wire> {
    let mut d = pro_x_2_open(s);
    s.quiet();
    s.sends(
        h("51 03 00 03 0C"),
        vec![h("51 08 00 03 0C 03 7A 00 01 01")],
    );
    d.start().unwrap();
    s.check();
    d
}

/// Every option's value by key.
fn values(d: &dyn Device) -> Vec<(String, Value)> {
    d.options().into_iter().map(|o| (o.key, o.value)).collect()
}

fn value(d: &dyn Device, key: &str) -> Value {
    d.options()
        .into_iter()
        .find(|o| o.key == key)
        .unwrap_or_else(|| panic!("no option {key}"))
        .value
}

// ---------------------------------------------------------------------------
// The golden packets of section 13

/// Write the working slot, Flat: captured, all five frames.
const FLAT: [&str; 5] = [
    "51 3D 01 03 1C 01 00 00 09 2C 00 05 00 50 00 02 00 F0 00 02 02 EE 00 02 08 98 00 02 19 C8 00 02 05 5A E3 00 03 0E 00 02 00 00 00 01 00 35 00 05 00 90 6B 00 22 BF 94 00 E4 F3 6A 00 A8 5F 80",
    "51 3D 03 00 3A 45 7F 00 CA FF 7F 00 FF 28 81 00 AF D4 7D 00 9E 28 81 00 AF D4 7D 00 9E FF 7F 00 FF 09 84 00 10 59 79 00 F8 09 84 00 10 59 79 00 F8 FF 7F 00 FF F3 8E 00 74 AD 6D 00 B8 F3 8E",
    "51 3D 05 00 74 AD 6D 00 B8 FF 7F 00 FF 38 C1 00 59 FD 54 00 32 38 C1 00 59 FD 54 00 32 C2 04 00 8F 02 00 35 00 05 00 90 6B 00 22 B9 94 00 45 00 6B 00 56 57 80 00 5A 54 7F 00 E1 FF 7F 00 FF",
    "51 3D 07 0F 81 00 5B 01 7E 00 60 0F 81 00 5B 01 7E 00 60 FF 7F 00 FF A9 83 00 C4 E0 79 00 7F A9 83 00 C4 E0 79 00 7F FF 7F 00 FF 68 8D 00 57 07 6F 00 31 68 8D 00 57 07 6F 00 31 FF 7F 00 FF",
    "51 15 08 26 BA 00 3C 1B 57 00 93 26 BA 00 3C 1B 57 00 93 C2 04 00 8F",
];

/// Write the working slot, Team Chat (−1, 2, 1, 3, 3): captured.
const TEAM_CHAT: [&str; 5] = [
    "51 3D 01 03 1C 01 00 00 09 2C 00 05 00 50 FF 02 00 F0 02 02 02 EE 01 02 08 98 03 02 19 C8 03 02 05 5A E3 00 03 0E 00 02 00 00 00 01 00 35 00 05 00 90 6B 00 22 43 A2 00 F0 82 59 00 1C A7 8D",
    "51 3D 03 00 2D 68 70 00 4F FF 7F 00 FF 25 C3 00 B8 73 4E 00 5D 80 BF 00 5B D1 5A 00 EE FF 7F 00 FF 4A 81 00 3A 91 7D 00 7F 0A 81 00 BB 10 7E 00 8F FF 7F 00 FF 39 84 00 D3 F7 78 00 E3 DA 83",
    "51 3D 05 00 E4 B6 79 00 D7 FF 7F 00 FF 5A 80 00 09 50 7F 00 2D 64 80 00 BA 3A 7F 00 CA 32 05 00 27 02 00 35 00 05 00 90 6B 00 22 E4 A0 00 75 D2 5A 00 5A 30 8C 00 99 91 71 00 73 FF 7F 00 FF",
    "51 3D 07 30 BC 00 ED D1 50 00 ED 55 B8 00 6E B2 5C 00 F7 FF 7F 00 FF 2E 81 00 38 C3 7D 00 9D F3 80 00 CC 38 7E 00 85 FF 7F 00 FF D6 83 00 D0 85 79 00 F8 7F 83 00 1F 36 7A 00 33 FF 7F 00 FF",
    "51 15 08 52 80 00 94 5E 7F 00 6D 5C 80 00 69 4A 7F 00 C4 2B 05 00 72",
];

/// The five frames of a working-slot write on the PRO X 2's equaliser (index 9),
/// built from the band gains alone.
fn equaliser_frames(gains: [i8; 5]) -> Vec<Vec<u8>> {
    let inner = [&[0x00, 0x09, 0x2C][..], &equaliser::slot_write(gains)].concat();
    let m = bridged([BRIDGE, 0x1C], &inner);
    frame::split(Variant::A, &m)
        .into_iter()
        .map(|r| r.to_vec())
        .collect()
}

#[test]
fn golden_both_captured_equaliser_writes_are_rebuilt_from_their_bands() {
    let flat: Vec<Vec<u8>> = FLAT.iter().map(|f| h(f)).collect();
    assert_eq!(hexes(&equaliser_frames([0, 0, 0, 0, 0])), hexes(&flat));
    let team: Vec<Vec<u8>> = TEAM_CHAT.iter().map(|f| h(f)).collect();
    assert_eq!(hexes(&equaliser_frames([-1, 2, 1, 3, 3])), hexes(&team));
}

#[test]
fn golden_the_other_presets_are_built_by_the_same_rules() {
    for (preset, gains) in [
        (equaliser::Preset::BassBoost, [4, 2, 0, 0, 0]),
        (equaliser::Preset::Shooter, [-1, -1, 4, 3, 2]),
        (equaliser::Preset::Moba, [0, 1, 1, 2, 4]),
    ] {
        assert_eq!(preset.gains(), Some(gains));
        let w = equaliser::slot_write(gains);
        assert_eq!(w.len() + 3, 256);
        assert!(equaliser::is_slot_write(&w));
        // The bands as sent, then the constant, then both sections' headers.
        for (i, (&hz, &g)) in equaliser::FREQUENCIES.iter().zip(&gains).enumerate() {
            assert_eq!(
                w[2 + 4 * i..6 + 4 * i],
                [(hz >> 8) as u8, hz as u8, g as u8, 2]
            );
        }
        assert_eq!(
            w[22..33],
            [
                0x05, 0x5A, 0xE3, 0x00, 0x03, 0x0E, 0x00, 0x02, 0x00, 0x00, 0x00
            ]
        );
        assert_eq!(w[33..39], [0x01, 0x00, 0x35, 0x00, 0x05, 0x00]);
        assert_eq!(w[143..149], [0x02, 0x00, 0x35, 0x00, 0x05, 0x00]);
        // Five frames: four of 60 bytes, one of 20.
        let frames = equaliser_frames(gains);
        assert_eq!(frames.len(), 5);
        assert_eq!(
            frames.iter().map(|f| f[2]).collect::<Vec<_>>(),
            [1, 3, 5, 7, 8]
        );
        assert_eq!(frames[4][1], 0x15);
    }
    // Every preset differs from every other.
    let all: Vec<Vec<u8>> = equaliser::Preset::ALL
        .iter()
        .filter_map(|p| p.gains())
        .map(equaliser::slot_write)
        .collect();
    for (i, a) in all.iter().enumerate() {
        assert!(all[i + 1..].iter().all(|b| a != b));
    }
}

#[test]
fn golden_the_builders_make_the_goldens() {
    let b = V::B;
    assert_eq!(
        ask(b, 0, 0, &[0x01, 0x04]),
        h("50 23 0A 00 03 1C 00 05 00 00 0C 01 04")
    );
    assert_eq!(ack(b), h("50 23 03 00 03 1C"));
    assert_eq!(
        answer(b, 0, 0, &[0x05, 0x00, 0x03]),
        h("50 23 0B 00 03 10 00 06 00 00 0C 05 00 03")
    );
    assert_eq!(ask(b, 0x05, 0, &[]), h("50 23 08 00 03 1C 00 03 00 05 0C"));
    assert_eq!(status_request(b), h("50 23 03 00 03 0C"));
    assert_eq!(
        status_answer(b, true),
        h("50 23 08 00 03 0C 03 E8 00 01 01")
    );
    assert_eq!(
        status_answer(b, false),
        h("50 23 08 00 03 0C 03 E8 00 00 01")
    );
    assert_eq!(connection(b, true), h("50 23 05 00 03 00 00 01"));
    assert_eq!(connection(b, false), h("50 23 05 00 03 00 00 00"));
    assert_eq!(
        event(b, 0x05, 0, &[0x51, 0x50, 0x01]),
        h("50 23 0B 00 03 10 00 06 00 05 00 51 50 01")
    );
    assert_eq!(
        event(b, 0x15, 0, &[0x01]),
        h("50 23 09 00 03 10 00 04 00 15 00 01")
    );
    assert_eq!(
        answer(b, 0x14, 1, &[]),
        h("50 23 08 00 03 10 00 03 00 14 1C")
    );
    let a = V::A;
    assert_eq!(ask(a, 0x04, 0, &[]), h("51 08 00 03 1C 00 03 00 04 0C"));
    assert_eq!(
        answer(a, 0x04, 0, &[0x34, 0x34, 0x00]),
        h("51 0B 00 03 10 00 06 00 04 0C 34 34 00")
    );
    assert_eq!(ack(a), h("51 03 00 03 1C"));
    assert_eq!(connection(a, true), h("51 05 00 03 00 00 01"));
    assert_eq!(
        event(a, 0x07, 0, &[0x01, 0x00, 0x32]),
        h("51 0B 00 03 10 00 06 00 07 00 01 00 32")
    );
}

#[test]
fn golden_g522_discovery_battery_and_settings_at_open() {
    let mut s = Script::new(V::B, G522);
    let mut d = g522_open(&mut s);
    // 81 %, shown 80 %, on battery.
    assert_eq!(
        d.battery(),
        Some(Battery {
            percent: 81,
            charging: false
        })
    );
    assert_eq!(d.info().firmware.as_deref(), Some("8.137"));
    assert_eq!(
        values(&d),
        [
            ("sidetone".to_string(), json!(0)),
            ("auto_sleep".to_string(), json!("30 minutes")),
            ("mute_light".to_string(), json!(true)),
            ("voice_prompts".to_string(), json!("Voice prompts")),
            ("battery_protection".to_string(), json!(true)),
        ]
    );
    for o in d.options() {
        assert!(o.on_device, "{}", o.key);
        assert_eq!(o.group.as_deref(), Some(candela_core::OPTION_GROUP_AUDIO));
    }
    // Sidetone version 2: 0 to the top its range reports (9), no unit.
    let sidetone = d.options().into_iter().next().unwrap();
    assert_eq!(
        sidetone.kind,
        candela_core::OptionKind::Number {
            min: 0.0,
            max: 9.0,
            step: 1.0,
            unit: String::new()
        }
    );
    // The microphone is muted (answer data `01`).
    let r = d.sensor_readings();
    assert_eq!(r.len(), 1);
    assert_eq!(r[0].id, format!("{DRIVER}:test/mic_muted"));
    assert_eq!(r[0].label, "Microphone muted");
    assert_eq!(r[0].value, 1.0);
    assert_eq!(r[0].unit, "");
    assert_eq!(r[0].hardware, "G522 LIGHTSPEED");
    // Battery protection's help says the headset restarts.
    let help = d
        .options()
        .into_iter()
        .find(|o| o.key == "battery_protection")
        .unwrap()
        .help;
    assert!(help.contains("restarts"), "{help}");
    assert_eq!(d.zones().len(), 2);
}

#[test]
fn golden_pro_x_2_discovery_battery_sidetone_sleep_and_equaliser_at_open() {
    let mut s = Script::new(V::A, PRO_X_2);
    let d = pro_x_2_open(&mut s);
    assert_eq!(
        d.battery(),
        Some(Battery {
            percent: 52,
            charging: false
        })
    );
    assert_eq!(d.info().firmware.as_deref(), Some("0.02"));
    assert_eq!(value(&d, "sidetone"), json!(100));
    assert_eq!(value(&d, "auto_sleep"), json!("30 minutes"));
    // Version 1: 0 to 100 %.
    let sidetone = d.options().into_iter().next().unwrap();
    assert_eq!(
        sidetone.kind,
        candela_core::OptionKind::Number {
            min: 0.0,
            max: 100.0,
            step: 1.0,
            unit: "%".into()
        }
    );
    // The equaliser's preset is a plain option: no bands until "Custom".
    let eq = d
        .options()
        .into_iter()
        .find(|o| o.key == "equaliser")
        .unwrap();
    assert!(!eq.on_device);
    assert_eq!(eq.value, json!("Flat"));
    assert!(d.options().iter().all(|o| !o.key.starts_with("equaliser_")));
    assert!(
        d.capabilities()
            .notes
            .iter()
            .any(|n| n.contains("+0, +0, +0, +0, +0 dB"))
    );
    assert!(d.zones().is_empty());
    // No mute feature: no sensor.
    let mut d = d;
    assert!(d.sensor_readings().is_empty());
}

#[test]
fn golden_pro_x_2_sidetone_set_with_its_ack_event_and_echo() {
    let mut s = Script::new(V::A, PRO_X_2);
    let mut d = pro_x_2_started(&mut s);
    d.set_option("sidetone", &json!(50)).unwrap();
    // Not before it has stood half a second.
    s.pass(499);
    s.quiet();
    d.keepalive().unwrap();
    s.check();
    s.pass(1);
    s.quiet();
    s.sends(
        h("51 0A 00 03 1C 00 05 00 07 1C 01 32"),
        vec![
            h("51 03 00 03 1C"),
            h("51 0B 00 03 10 00 06 00 07 00 01 00 32"),
            h("51 08 00 03 10 00 03 00 07 1C"),
        ],
    );
    d.keepalive().unwrap();
    s.check();
    assert_eq!(value(&d, "sidetone"), json!(50));
}

#[test]
fn golden_pro_x_2_equaliser_presets_go_out_as_captured() {
    let mut s = Script::new(V::A, PRO_X_2);
    let mut d = pro_x_2_started(&mut s);
    let flat: Vec<Vec<u8>> = FLAT.iter().map(|f| h(f)).collect();
    s.expect.extend(flat);
    s.arrives(h("51 03 00 03 1C"));
    s.arrives(h("51 08 00 03 10 00 03 00 09 2C"));
    d.set_option("equaliser", &json!("Flat")).unwrap();
    s.check();
    // The same again: already on the headset.
    d.set_option("equaliser", &json!("Flat")).unwrap();
    s.check();
    // Team Chat, 200 ms later.
    s.pass(200);
    s.expect.extend(TEAM_CHAT.iter().map(|f| h(f)));
    s.arrives(h("51 03 00 03 1C"));
    s.arrives(h("51 08 00 03 10 00 03 00 09 2C"));
    d.set_option("equaliser", &json!("Team Chat")).unwrap();
    s.check();
    assert_eq!(value(&d, "equaliser"), json!("Team Chat"));
}

#[test]
fn golden_g522_settings_writes() {
    let mut s = Script::new(V::B, G522);
    let mut d = g522_started(&mut s);
    let v = V::B;
    // Sidetone 5 (version 2).
    d.set_option("sidetone", &json!(5)).unwrap();
    s.pass(500);
    s.quiet();
    s.sends(
        h("50 23 0B 00 03 1C 00 06 00 0D 1C 01 FF 05"),
        vec![ack(v), answer(v, 0x0D, 1, &[])],
    );
    d.keepalive().unwrap();
    s.check();
    // Auto sleep never: read again first, the timers written back as read.
    d.set_option("auto_sleep", &json!("Never")).unwrap();
    s.pass(500);
    s.quiet();
    s.sends(
        h("50 23 08 00 03 1C 00 03 00 14 0C"),
        vec![ack(v), h("50 23 0B 00 03 10 00 06 00 14 0C 1E 01 10")],
    );
    s.sends(
        h("50 23 0B 00 03 1C 00 06 00 14 1C 00 01 10"),
        vec![
            h("50 23 03 00 03 1C"),
            h("50 23 08 00 03 10 00 03 00 14 1C"),
            h("50 23 0B 00 03 10 00 06 00 14 00 00 01 10"),
            h("50 23 09 00 03 10 00 04 00 14 10 00"),
        ],
    );
    d.keepalive().unwrap();
    // The two events after the echo come with the next poll.
    d.keepalive().unwrap();
    s.check();
    assert_eq!(value(&d, "auto_sleep"), json!("Never"));
    // And 30 minutes again.
    d.set_option("auto_sleep", &json!("30 minutes")).unwrap();
    s.pass(500);
    s.quiet();
    s.sends(
        h("50 23 08 00 03 1C 00 03 00 14 0C"),
        vec![ack(v), answer(v, 0x14, 0, &[0x00, 0x01, 0x10])],
    );
    s.sends(
        h("50 23 0B 00 03 1C 00 06 00 14 1C 1E 01 10"),
        vec![ack(v), h("50 23 08 00 03 10 00 03 00 14 1C")],
    );
    d.keepalive().unwrap();
    s.check();
    // Mute light off, then on.
    for (on, golden) in [
        (false, "50 23 09 00 03 1C 00 04 00 15 2C 00"),
        (true, "50 23 09 00 03 1C 00 04 00 15 2C 01"),
    ] {
        d.set_option("mute_light", &json!(on)).unwrap();
        s.pass(500);
        s.quiet();
        s.sends(
            h(golden),
            vec![
                ack(v),
                h("50 23 08 00 03 10 00 03 00 15 2C"),
                event(v, 0x15, 1, &[u8::from(on)]),
            ],
        );
        d.keepalive().unwrap();
        d.keepalive().unwrap();
        s.check();
        assert_eq!(value(&d, "mute_light"), json!(on));
    }
    // Tones, then voice prompts.
    for (mode, golden) in [
        ("Tones", "50 23 0A 00 03 1C 00 05 00 1A 5C 00 00"),
        ("Voice prompts", "50 23 0A 00 03 1C 00 05 00 1A 5C 00 01"),
    ] {
        d.set_option("voice_prompts", &json!(mode)).unwrap();
        s.pass(500);
        s.quiet();
        s.sends(h(golden), vec![ack(v), answer(v, 0x1A, 5, &[])]);
        d.keepalive().unwrap();
        s.check();
        assert_eq!(value(&d, "voice_prompts"), json!(mode));
    }
}

#[test]
fn golden_g522_lighting_frames() {
    let mut s = Script::new(V::B, G522);
    let mut d = g522_started(&mut s);
    let v = V::B;
    let frame_of = |zone_color: &dyn Fn(u8) -> Rgb| -> Vec<Rgb> {
        lighting::LEDS.iter().map(|&z| zone_color(z)).collect()
    };
    let show = |s: &mut Script, colours: &str| {
        s.quiet();
        s.sends(
            h(colours),
            vec![ack(v), h("50 23 08 00 03 10 00 03 00 11 4C")],
        );
        s.sends(
            h("50 23 0C 00 03 1C 00 07 00 11 6C 01 00 00 00"),
            vec![ack(v), h("50 23 08 00 03 10 00 03 00 11 6C")],
        );
    };
    // All zones red.
    let red = frame_of(&|_| Rgb::new(0xFF, 0, 0));
    show(&mut s, "50 23 0E 00 03 1C 00 09 00 11 4C 01 01 08 FF 00 00");
    d.write_frame(&red).unwrap();
    s.check();
    // Zones 1-4 purple, 5-8 green.
    let two = frame_of(&|z| {
        if z <= 4 {
            Rgb::new(0x80, 0x00, 0xFF)
        } else {
            Rgb::new(0x00, 0xFF, 0x00)
        }
    });
    show(
        &mut s,
        "50 23 13 00 03 1C 00 0E 00 11 4C 02 01 04 80 00 FF 05 08 00 FF 00",
    );
    d.write_frame(&two).unwrap();
    s.check();
    // Eight zones, eight colours: zone z gets red 0x10·z, blue 0xFF − 0x10·z.
    let eight = frame_of(&|z| Rgb::new(0x10 * z, 0, 0xFF - 0x10 * z));
    show(
        &mut s,
        "50 23 31 00 03 1C 00 2C 00 11 4C 08 01 01 10 00 EF 02 02 20 00 DF 03 03 30 00 CF 04 04 40 00 BF 05 05 50 00 AF 06 06 60 00 9F 07 07 70 00 8F 08 08 80 00 7F",
    );
    d.write_frame(&eight).unwrap();
    s.check();
    // Stop: the lighting goes back to the headset.
    s.sends(
        h("50 23 09 00 03 1C 00 04 00 11 8C 00"),
        vec![ack(v), h("50 23 08 00 03 10 00 03 00 11 8C")],
    );
    d.stop().unwrap();
    s.check();
}

#[test]
fn golden_events_from_the_receiver_and_the_headset() {
    let mut s = Script::new(V::B, G522);
    let mut d = g522_started(&mut s);
    // Battery: cable in, a second later, cable out.
    for (golden, charging) in [
        ("50 23 0B 00 03 10 00 06 00 05 00 51 50 01", true),
        ("50 23 0B 00 03 10 00 06 00 05 00 51 50 02", true),
        ("50 23 0B 00 03 10 00 06 00 05 00 51 50 00", false),
    ] {
        s.arrives(h(golden));
        d.keepalive().unwrap();
        s.check();
        assert_eq!(
            d.battery(),
            Some(Battery {
                percent: 81,
                charging
            })
        );
    }
    // The mute button: muted, then not.
    s.arrives(h("50 23 09 00 03 10 00 04 00 15 00 00"));
    d.keepalive().unwrap();
    assert_eq!(d.sensor_readings()[0].value, 0.0);
    s.arrives(h("50 23 09 00 03 10 00 04 00 15 00 01"));
    d.keepalive().unwrap();
    assert_eq!(d.sensor_readings()[0].value, 1.0);
    // The radio link events change nothing.
    s.arrives(h("50 23 04 00 05 10 00"));
    s.arrives(h("50 23 04 00 05 10 01"));
    d.keepalive().unwrap();
    s.check();
    assert!(d.battery().is_some());
    // The headset goes: unknown battery and settings, no sensor.
    s.arrives(h("50 23 05 00 03 00 00 00"));
    d.keepalive().unwrap();
    s.check();
    assert_eq!(d.battery(), None);
    assert!(d.sensor_readings().is_empty());
    assert!(values(&d).iter().all(|(_, v)| v.is_null()));
    // Nothing goes to it while it is off, however long.
    for _ in 0..10 {
        s.pass(60_000);
        d.keepalive().unwrap();
    }
    s.check();
    // It comes back: looked up and read again, the lighting taken again.
    s.arrives(h("50 23 05 00 03 00 00 01"));
    s.quiet();
    g522_comes_back(&mut s);
    g522_takes_lighting(&mut s);
    d.keepalive().unwrap();
    s.check();
    assert_eq!(value(&d, "auto_sleep"), json!("30 minutes"));
    assert_eq!(d.sensor_readings().len(), 1);
}

#[test]
fn golden_pro_x_2_events_and_the_receivers_refusal() {
    let mut s = Script::new(V::A, PRO_X_2);
    let mut d = pro_x_2_started(&mut s);
    // Gone and back.
    s.arrives(h("51 05 00 03 00 00 00"));
    d.keepalive().unwrap();
    s.check();
    assert_eq!(d.battery(), None);
    s.arrives(h("51 05 00 03 00 00 01"));
    s.quiet();
    pro_x_2_comes_back(&mut s);
    d.keepalive().unwrap();
    s.check();
    assert!(d.battery().is_some());
    // The receiver refuses a request at once: no headset, as its status says.
    s.quiet();
    s.sends(
        h("51 08 00 03 1C 00 03 00 04 0C"),
        vec![h("51 05 00 FF 03 1C 0B")],
    );
    s.sends(
        h("51 03 00 03 0C"),
        vec![report(V::A, 0, &[0x03, 0x0C, 0x00, 0x00, 0x00, 0x00, 0x01])],
    );
    d.refresh().unwrap();
    s.check();
    assert_eq!(d.battery(), None);
    assert!(
        d.capabilities()
            .notes
            .iter()
            .any(|n| n.contains("off or out of range"))
    );
}

#[test]
fn golden_packets_the_driver_never_sends_are_refused() {
    let g = g522_gate();
    for golden in [
        // Ping, feature list: not used.
        "50 23 0B 00 03 1C 00 06 00 00 1C 5A 00 00",
        "50 23 0A 00 03 1C 00 05 00 00 0C 00 01",
        "50 23 08 00 03 1C 00 03 00 01 0C",
        "50 23 09 00 03 1C 00 04 00 01 1C 02",
        // The G522 equaliser (index 0x0F): left out in this version.
        "50 23 08 00 03 1C 00 03 00 0F 0C",
        "50 23 0A 00 03 1C 00 05 00 0F 1C 00 00",
        "50 23 0A 00 03 1C 00 05 00 0F 6C 00 00",
        "50 23 3D 00 03 1C 00 38 00 0F 2C 00 00 00 00 14 16 00 78 00 32 16 00 78 00 7D 16 00 78 01 90 16 00 64 03 20 16 00 64 04 E2 40 00 C3 09 C4 20 00 D2 13 88 16 00 9B 27 10 16 00 96 4A 38 16 00 96",
        "50 23 3D 00 03 1C 00 38 00 0F 2C 00 00 00 00 14 16 00 78 00 32 16 00 78 00 7D 16 00 78 00 FA 16 00 78 01 F4 16 00 78 03 E8 16 00 78 09 C4 16 00 78 13 88 16 00 78 27 10 16 00 78 4E 20 16 00 78",
    ] {
        let r: frame::Report = h(golden).try_into().unwrap();
        assert!(g.check(&[r]).is_err(), "{golden}");
    }
    // A lookup of the G522/G325 equaliser.
    assert!(!lets_out(&g, Variant::B, &lookup_message(0x020D)));
}

// ---------------------------------------------------------------------------
// The gate, row by row

fn lookup_message(id: u16) -> Vec<u8> {
    let [high, low] = id.to_be_bytes();
    bridged([BRIDGE, 0x1C], &[0x00, 0x00, 0x0C, high, low])
}

/// A message to the headset's feature at `index`.
fn to_headset(index: u8, function: u8, params: &[u8]) -> Vec<u8> {
    bridged(
        [BRIDGE, 0x1C],
        &[&[0x00, index, (function << 4) | 0x0C][..], params].concat(),
    )
}

/// A gate that found the bridge and `map`'s features, as the port teaches it.
fn taught(model: u16, variant: Variant, map: &[(u16, u8, u8)]) -> Gate {
    let m = MODELS.iter().find(|m| m.pid == model).unwrap();
    let mut g = Gate::new(variant, true, m.features);
    g.observe(&[0x00, 0x0C, 0x00, 0x03], &[BRIDGE, 0x00, 0x01]);
    for &(id, index, version) in map {
        g.observe(&lookup_message(id), &[index, 0x00, version]);
    }
    // Even taught, the features of section 11 aren't learned.
    for &(id, index) in FORBIDDEN {
        g.observe(&lookup_message(id), &[index, 0x00, 0x01]);
    }
    g
}

fn g522_gate() -> Gate {
    let mut g = taught(0x0B18, Variant::B, G522);
    // What the reads would have taught it.
    g.observe(&to_headset(0x0D, 2, &[]), &[0xE8, 0x09, 0x0A]);
    g.observe(&to_headset(0x14, 0, &[]), &[0x1E, 0x01, 0x10]);
    g.observe(&to_headset(0x19, 0, &[]), &[0x01, 0x8B]);
    g
}

fn pro_x_2_gate() -> Gate {
    let mut g = taught(0x0AF7, Variant::A, PRO_X_2);
    g.observe(&to_headset(0x06, 0, &[]), &[0x1E]);
    g
}

fn lets_out(g: &Gate, variant: Variant, m: &[u8]) -> bool {
    g.check(&frame::split(variant, m)).is_ok()
}

#[test]
fn gate_lets_out_the_requests_of_section_6_this_driver_uses() {
    let g = g522_gate();
    let ok = |m: &[u8]| assert!(lets_out(&g, Variant::B, m), "{}", gate::hex(m));
    ok(&[0x00, 0x0C, 0x00, 0x03]);
    ok(&[BRIDGE, 0x0C]);
    for id in [
        BATTERY, INFO, SIDETONE, SLEEP, MUTE, PROMPTS, PROTECTION, LIGHTING,
    ] {
        ok(&lookup_message(id));
    }
    ok(&to_headset(0x02, 0, &[]));
    ok(&to_headset(0x02, 1, &[]));
    ok(&to_headset(0x05, 0, &[]));
    ok(&to_headset(0x0D, 0, &[]));
    ok(&to_headset(0x0D, 2, &[]));
    ok(&to_headset(0x0D, 1, &[0x01, 0xFF, 0x09]));
    ok(&to_headset(0x14, 0, &[]));
    ok(&to_headset(0x14, 1, &[0x3C, 0x01, 0x10]));
    ok(&to_headset(0x15, 0, &[]));
    ok(&to_headset(0x15, 3, &[]));
    ok(&to_headset(0x15, 2, &[0x00]));
    ok(&to_headset(0x1A, 4, &[]));
    ok(&to_headset(0x1A, 5, &[0x00, 0x00]));
    ok(&to_headset(0x19, 0, &[]));
    ok(&to_headset(0x19, 1, &[0x00]));
    ok(&to_headset(0x11, 7, &[]));
    ok(&to_headset(0x11, 8, &[0x01]));
    ok(&to_headset(0x11, 1, &[]));
    let p = pro_x_2_gate();
    let ok = |m: &[u8]| assert!(lets_out(&p, Variant::A, m), "{}", gate::hex(m));
    ok(&to_headset(0x07, 1, &[0x01, 0x64]));
    ok(&to_headset(0x06, 1, &[0x0F]));
    ok(&to_headset(0x09, 0, &[]));
    ok(&to_headset(0x09, 1, &[0x00]));
    ok(&to_headset(
        0x09,
        2,
        &equaliser::slot_write([3, -2, 0, 12, -12]),
    ));
}

#[test]
fn gate_section_11_the_pro_x_2s_stored_equaliser_slot() {
    let g = pro_x_2_gate();
    let mut w = equaliser::slot_write([0, 0, 0, 0, 0]);
    assert!(lets_out(&g, Variant::A, &to_headset(0x09, 2, &w)));
    w[0] = 0x80;
    assert!(!lets_out(&g, Variant::A, &to_headset(0x09, 2, &w)));
    // Nor any other slot, nor a write whose coefficients aren't the recipe's.
    for slot in [0x01, 0x7F, 0x81, 0xFF] {
        w[0] = slot;
        assert!(!lets_out(&g, Variant::A, &to_headset(0x09, 2, &w)));
    }
    let mut w = equaliser::slot_write([0, 0, 0, 0, 0]);
    w[100] ^= 1;
    assert!(!lets_out(&g, Variant::A, &to_headset(0x09, 2, &w)));
    // Gains beyond ±12 dB.
    let mut w = equaliser::slot_write([0, 0, 0, 0, 0]);
    w[4] = 13;
    assert!(!lets_out(&g, Variant::A, &to_headset(0x09, 2, &w)));
    // Reading the stored slot isn't used either.
    assert!(!lets_out(&g, Variant::A, &to_headset(0x09, 1, &[0x80])));
}

/// Every function of the feature at `index`, with a few parameters each.
fn every_request(index: u8) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    for function in 0..16 {
        for params in [
            &[][..],
            &[0x00],
            &[0x01],
            &[0x05, 0x00],
            &[0x00, 0x00, 0x00],
        ] {
            out.push(to_headset(index, function, params));
        }
    }
    out
}

fn refuses_feature(id: u16) {
    for (g, variant) in [(g522_gate(), Variant::B), (pro_x_2_gate(), Variant::A)] {
        assert!(
            !lets_out(&g, variant, &lookup_message(id)),
            "lookup of {id:#06x}"
        );
        let index = FORBIDDEN.iter().find(|f| f.0 == id).unwrap().1;
        for m in every_request(index) {
            assert!(!lets_out(&g, variant, &m), "{id:#06x}: {}", gate::hex(&m));
        }
    }
}

#[test]
fn gate_section_11_the_stored_lighting_effect_and_its_custom_effect() {
    refuses_feature(0x0621);
}

#[test]
fn gate_section_11_start_up_shut_down_and_idle_effects() {
    refuses_feature(0x0622);
}

#[test]
fn gate_section_11_the_saved_lighting_frame() {
    let mut g = g522_gate();
    g.observe(&to_headset(0x11, 8, &[0x01]), &[]);
    assert!(lets_out(
        &g,
        Variant::B,
        &to_headset(0x11, 6, &[0x01, 0x00, 0x00, 0x00])
    ));
    for t in [0x00, 0x02, 0x03, 0xFF] {
        assert!(!lets_out(
            &g,
            Variant::B,
            &to_headset(0x11, 6, &[t, 0x00, 0x00, 0x00])
        ));
    }
    assert!(!lets_out(
        &g,
        Variant::B,
        &to_headset(0x11, 6, &[0x01, 0x00, 0x00])
    ));
}

#[test]
fn gate_section_11_the_g522_and_g325_equaliser_name_id_slot_and_bands() {
    refuses_feature(0x020D);
}

#[test]
fn gate_section_11_onboard_profiles() {
    refuses_feature(0x0634);
}

#[test]
fn gate_section_11_firmware_update_on_the_receiver_and_the_headset() {
    refuses_feature(0x010A);
    // The receiver's own firmware feature (index 4), every function.
    let g = g522_gate();
    for function in 0..16 {
        for params in [&[][..], &[0x00], &[0x00, 0x00, 0x00]] {
            let m = [&[0x04, (function << 4) | 0x0C][..], params].concat();
            assert!(!lets_out(&g, Variant::B, &m), "{}", gate::hex(&m));
        }
    }
    assert!(!lets_out(&g, Variant::B, &[0x00, 0x0C, 0x01, 0x0A]));
}

#[test]
fn gate_section_11_pairing_and_bluetooth_host_information() {
    refuses_feature(0x0309);
    refuses_feature(0x0305);
    // The receiver's pairing feature (index 5), every function.
    let g = g522_gate();
    for function in 0..16 {
        let m = [0x05, (function << 4) | 0x0C, 0x00];
        assert!(!lets_out(&g, Variant::B, &m));
    }
    assert!(!lets_out(&g, Variant::B, &[0x00, 0x0C, 0x03, 0x09]));
}

#[test]
fn gate_section_11_host_identity_and_configuration() {
    refuses_feature(0x0005);
    refuses_feature(0x0004);
}

#[test]
fn gate_section_11_microphone_processing() {
    for id in [0x0900, 0x0904, 0x0908, 0x020E] {
        refuses_feature(id);
    }
}

#[test]
fn gate_section_11_usage_tracking_battery_saver_and_others() {
    for id in [0x0617, 0x0623, 0x060D, 0x0103, 0x0110, 0x0115] {
        refuses_feature(id);
    }
}

#[test]
fn gate_section_11_microphone_gain_noise_reduction_mix_and_do_not_disturb() {
    for id in [0x0611, 0x0602, 0x060E, 0x0609, 0x0631] {
        refuses_feature(id);
    }
}

#[test]
fn gate_section_11_factory_reset_calibration_and_anything_not_listed() {
    let g = g522_gate();
    // Root functions other than the lookup (the ping, and whatever else).
    for function in 1..16 {
        let m = to_headset(0x00, function, &[0x5A, 0x00, 0x00]);
        assert!(!lets_out(&g, Variant::B, &m));
    }
    // Functions of used features that section 6 doesn't list.
    for (index, function) in [
        (0x02, 2), // the serial number
        (0x05, 1),
        (0x0D, 3),
        (0x14, 2),
        (0x15, 1),
        (0x1A, 0),
        (0x1A, 3),
        (0x19, 2),
        (0x11, 5),
        (0x11, 0),
    ] {
        for params in [&[][..], &[0x00], &[0x01, 0x00]] {
            let m = to_headset(index, function, params);
            assert!(!lets_out(&g, Variant::B, &m), "{}", gate::hex(&m));
        }
    }
    // Parameters section 6 doesn't give.
    for m in [
        to_headset(0x0D, 1, &[0x01, 0xFF, 0x0A]), // above the top read
        to_headset(0x0D, 1, &[0x01, 0x05]),       // version 1's layout
        to_headset(0x14, 1, &[0x1E]),             // version 1's layout on version 4
        to_headset(0x14, 1, &[0x1E, 0x00, 0x00]), // timers not as read
        to_headset(0x14, 1, &[0x5A, 0x01, 0x10]), // minutes not offered
        to_headset(0x15, 2, &[0x02]),
        to_headset(0x1A, 5, &[0x00, 0x02]),
        to_headset(0x1A, 5, &[0x01, 0x01]),
        to_headset(0x19, 1, &[0x01]), // the value it has
        to_headset(0x19, 1, &[0x02]),
        to_headset(0x11, 8, &[0x02]),
        to_headset(0x05, 0, &[0x00]),
    ] {
        assert!(!lets_out(&g, Variant::B, &m), "{}", gate::hex(&m));
    }
    let p = pro_x_2_gate();
    assert!(!lets_out(
        &p,
        Variant::A,
        &to_headset(0x07, 1, &[0x01, 0x65])
    ));
    assert!(!lets_out(
        &p,
        Variant::A,
        &to_headset(0x07, 1, &[0x01, 0xFF, 0x05])
    ));
    assert!(!lets_out(&p, Variant::A, &to_headset(0x06, 1, &[0x5A])));
    assert!(lets_out(&p, Variant::A, &to_headset(0x06, 1, &[0x1E])));
}

#[test]
fn gate_section_11_address_scanning() {
    let g = g522_gate();
    let m = [BRIDGE, 0x0C];
    let good = frame::split(Variant::B, &m)[0];
    assert!(g.check(&[good]).is_ok());
    for address in 0..=255u8 {
        if address == frame::ADDRESS {
            continue;
        }
        let mut r = good;
        r[1] = address;
        assert!(g.check(&[r]).is_err(), "address {address:#04x}");
    }
}

#[test]
fn gate_section_11_hidpp_or_another_collection_on_the_centurion_one() {
    let g = g522_gate();
    let p = pro_x_2_gate();
    // A HID++ long report, a HID++ short one, and a report id of neither variant
    // (the description doesn't give the 0xFF13 collection's ids: whatever they
    // are, the gate lets out the variant's report only).
    for golden in [
        "11 FF 00 0C 00 03",
        "10 FF 81 00 00 00",
        "02 23 03 00 03 0C",
    ] {
        let r: frame::Report = h(golden).try_into().unwrap();
        assert!(g.check(&[r]).is_err());
        assert!(p.check(&[r]).is_err());
    }
    // Each variant's report on the other's collection.
    let b = frame::split(Variant::B, &[BRIDGE, 0x0C]);
    let a = frame::split(Variant::A, &[BRIDGE, 0x0C]);
    assert!(g.check(&b).is_ok() && g.check(&a).is_err());
    assert!(p.check(&a).is_ok() && p.check(&b).is_err());
}

#[test]
fn gate_colours_only_while_candela_has_the_lighting() {
    let mut g = g522_gate();
    let colours = to_headset(0x11, 4, &[0x01, 0x01, 0x08, 0xFF, 0x00, 0x00]);
    let show = to_headset(0x11, 6, &protocol::FRAME_END);
    assert!(!lets_out(&g, Variant::B, &colours));
    assert!(!lets_out(&g, Variant::B, &show));
    g.observe(&to_headset(0x11, 8, &[0x01]), &[]);
    assert!(lets_out(&g, Variant::B, &colours));
    assert!(lets_out(&g, Variant::B, &show));
    // Ranges beyond the eight zones, backwards, or too many.
    for p in [
        vec![0x01, 0x00, 0x08, 0xFF, 0x00, 0x00],
        vec![0x01, 0x01, 0x09, 0xFF, 0x00, 0x00],
        vec![0x01, 0x05, 0x04, 0xFF, 0x00, 0x00],
        vec![0x02, 0x01, 0x08, 0xFF, 0x00, 0x00],
        vec![0x00],
        [vec![11], [0x01, 0x01, 0, 0, 0].repeat(11)].concat(),
    ] {
        assert!(!lets_out(&g, Variant::B, &to_headset(0x11, 4, &p)));
    }
    // Given back, or the headset gone: no more colours.
    g.observe(&to_headset(0x11, 8, &[0x00]), &[]);
    assert!(!lets_out(&g, Variant::B, &colours));
    g.observe(&to_headset(0x11, 8, &[0x01]), &[]);
    g.forget_headset();
    assert!(!lets_out(&g, Variant::B, &to_headset(0x11, 7, &[])));
}

#[test]
fn gate_the_bridge_header_and_the_software_id() {
    let g = g522_gate();
    let good = to_headset(0x05, 0, &[]);
    assert!(lets_out(&g, Variant::B, &good));
    // Another bridge index, the bridge's other functions, another length word, the
    // top bits of the word set, an inner message without its 0x00.
    for m in [
        [&[0x02][..], &good[1..]].concat(),
        [&[BRIDGE, 0x2C][..], &good[2..]].concat(),
        [&[BRIDGE, 0x1C, 0x00, 0x04][..], &good[4..]].concat(),
        [&[BRIDGE, 0x1C, 0x10, 0x03][..], &good[4..]].concat(),
        bridged([BRIDGE, 0x1C], &[0x01, 0x05, 0x0C]),
        bridged([BRIDGE, 0x1C], &[0x00, 0x05, 0x0D]),
        bridged([BRIDGE, 0x1C], &[0x00, 0x05, 0x00]),
        vec![BRIDGE, 0x0D],
        vec![BRIDGE, 0x0C, 0x00],
    ] {
        assert!(!lets_out(&g, Variant::B, &m), "{}", gate::hex(&m));
    }
    // Before the bridge is found: its lookup only.
    let fresh = Gate::new(Variant::B, true, MODELS[1].features);
    assert!(lets_out(&fresh, Variant::B, &[0x00, 0x0C, 0x00, 0x03]));
    assert!(!lets_out(&fresh, Variant::B, &[BRIDGE, 0x0C]));
    assert!(!lets_out(&fresh, Variant::B, &lookup_message(BATTERY)));
    // Reports not as section 3 frames them: a wrong length, flags, padding.
    let r = frame::split(Variant::B, &good)[0];
    for (at, value) in [(2, 0x0A), (3, 0x01), (20, 0x01), (63, 0x01)] {
        let mut bad = r;
        bad[at] = value;
        assert!(g.check(&[bad]).is_err(), "byte {at}");
    }
    assert!(g.check(&[]).is_err());
}

/// A small generator, so the random check repeats.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[(self.next() % from.len() as u64) as usize]
    }
}

#[test]
fn gate_whatever_it_lets_out_is_in_section_6_and_not_in_section_11() {
    let mut dice = Dice(0x2545_F491_4F6C_DD1D);
    let mut g522 = g522_gate();
    g522.observe(&to_headset(0x11, 8, &[0x01]), &[]);
    let p = pro_x_2_gate();
    let indexes: Vec<u8> = G522
        .iter()
        .chain(PRO_X_2)
        .map(|f| f.1)
        .chain(FORBIDDEN.iter().map(|f| f.1))
        .chain([0x00, 0x01, 0x04, 0x05, 0x30])
        .collect();
    let bytes = [
        0x00, 0x01, 0x02, 0x05, 0x09, 0x0F, 0x10, 0x1E, 0x3C, 0x64, 0x80, 0xFF,
    ];
    let mut allowed = 0;
    for _ in 0..200_000 {
        let index = dice.pick(&indexes);
        let function = (dice.next() % 16) as u8;
        let n = (dice.next() % 6) as usize;
        let params: Vec<u8> = (0..n).map(|_| dice.pick(&bytes)).collect();
        let m = match dice.next() % 4 {
            0 => [
                &[
                    index,
                    (function << 4) | dice.pick(&[0x0C, 0x0C, 0x0D, 0x00]),
                ][..],
                &params,
            ]
            .concat(),
            _ => to_headset(index, function, &params),
        };
        for (g, variant, map) in [(&g522, Variant::B, G522), (&p, Variant::A, PRO_X_2)] {
            if lets_out(g, variant, &m) {
                allowed += 1;
                assert!(in_section_6(true, map, &m), "{}", gate::hex(&m));
                assert!(!in_section_11(true, map, &m), "{}", gate::hex(&m));
            }
        }
    }
    assert!(
        allowed > 100,
        "the check let too little out to mean much: {allowed}"
    );
}

// ---------------------------------------------------------------------------
// Reading answers

#[test]
fn answers_of_other_programs_and_events_are_told_apart() {
    let mut s = Script::new(V::B, G522);
    let mut d = g522_started(&mut s);
    let v = V::B;
    s.quiet();
    s.sends(
        ask(v, 0x05, 0, &[]),
        vec![
            // Another program's answer (software id 0xD) and acknowledgement.
            report(
                v,
                0,
                &bridged([BRIDGE, 0x10], &[0x00, 0x05, 0x0D, 0x10, 0x10, 0x00]),
            ),
            report(v, 0, &[BRIDGE, 0x1D]),
            // An event in between.
            h("50 23 0B 00 03 10 00 06 00 05 00 51 50 01"),
            // Candela's answer before its acknowledgement.
            answer(v, 0x05, 0, &[0x40, 0x40, 0x00]),
            ack(v),
        ],
    );
    s.pass(300_000);
    d.keepalive().unwrap();
    // The acknowledgement is read by the next poll.
    d.keepalive().unwrap();
    s.check();
    // The answer wins over the event read before it.
    assert_eq!(
        d.battery(),
        Some(Battery {
            percent: 64,
            charging: false
        })
    );
}

#[test]
fn an_answer_in_two_pieces_is_joined() {
    let mut s = Script::new(V::B, G522);
    let mut d = g522_open(&mut s);
    let v = V::B;
    s.quiet();
    s.sends(status_request(v), vec![status_answer(v, true)]);
    s.sends(
        ask(v, 0x11, 7, &[]),
        vec![ack(v), answer(v, 0x11, 7, &[0x00])],
    );
    s.sends(
        ask(v, 0x11, 8, &[0x01]),
        vec![ack(v), answer(v, 0x11, 8, &[])],
    );
    // The zone list's answer, cut in two: flags 0x01, then 0x02.
    let whole = bridged(
        [BRIDGE, 0x10],
        &[0x00, 0x11, 0x1C, 0x08, 1, 2, 3, 4, 5, 6, 7, 8],
    );
    s.sends(
        ask(v, 0x11, 1, &[]),
        vec![
            ack(v),
            report(v, 0x01, &whole[..10]),
            report(v, 0x02, &whole[10..]),
        ],
    );
    d.start().unwrap();
    s.check();
    assert!(d.lighting.as_ref().unwrap().taken);
    // A piece out of order is dropped with what came before it.
    let mut j = frame::Joiner::default();
    let first = report(v, 0x01, &whole[..10]);
    let third = report(v, 0x04, &whole[10..]);
    assert_eq!(j.push(frame::piece(Variant::B, &first).unwrap()), None);
    assert_eq!(j.push(frame::piece(Variant::B, &third).unwrap()), None);
    let single = report(v, 0x00, &whole);
    assert_eq!(
        j.push(frame::piece(Variant::B, &single).unwrap()),
        Some(whole.clone())
    );
}

#[test]
fn split_follows_section_3() {
    let m: Vec<u8> = (0..=255).collect();
    let r = frame::split(Variant::B, &m[..130]);
    assert_eq!(r.len(), 3);
    assert_eq!([r[0][2], r[0][3]], [0x3D, 0x01]);
    assert_eq!([r[1][2], r[1][3]], [0x3D, 0x03]);
    assert_eq!([r[2][2], r[2][3]], [0x0B, 0x04]);
    assert_eq!(frame::message_of(Variant::B, &r), Some(m[..130].to_vec()));
    let one = frame::split(Variant::A, &m[..60]);
    assert_eq!(one.len(), 1);
    assert_eq!([one[0][1], one[0][2]], [0x3D, 0x00]);
}

// ---------------------------------------------------------------------------
// Sequences of section 7

#[test]
fn settings_wait_half_a_second_and_only_the_last_goes_out() {
    let mut s = Script::new(V::B, G522);
    let mut d = g522_started(&mut s);
    d.set_option("sidetone", &json!(3)).unwrap();
    s.pass(200);
    d.set_option("sidetone", &json!(5)).unwrap();
    assert_eq!(value(&d, "sidetone"), json!(5));
    s.pass(300);
    s.quiet();
    d.keepalive().unwrap();
    s.check();
    s.pass(200);
    s.quiet();
    s.sends(
        h("50 23 0B 00 03 1C 00 06 00 0D 1C 01 FF 05"),
        vec![ack(V::B), answer(V::B, 0x0D, 1, &[])],
    );
    d.keepalive().unwrap();
    s.check();
    // Beyond the top: kept at the top.
    d.set_option("sidetone", &json!(40)).unwrap();
    assert_eq!(value(&d, "sidetone"), json!(9));
}

#[test]
fn settings_go_out_at_least_200_ms_apart() {
    let mut s = Script::new(V::B, G522);
    let mut d = g522_started(&mut s);
    d.set_option("mute_light", &json!(false)).unwrap();
    d.set_option("voice_prompts", &json!("Tones")).unwrap();
    s.pass(500);
    s.quiet();
    s.sends(
        h("50 23 09 00 03 1C 00 04 00 15 2C 00"),
        vec![ack(V::B), answer(V::B, 0x15, 2, &[])],
    );
    d.keepalive().unwrap();
    s.check();
    s.pass(199);
    s.quiet();
    d.keepalive().unwrap();
    s.check();
    s.pass(1);
    s.quiet();
    s.sends(
        h("50 23 0A 00 03 1C 00 05 00 1A 5C 00 00"),
        vec![ack(V::B), answer(V::B, 0x1A, 5, &[])],
    );
    d.keepalive().unwrap();
    s.check();
}

#[test]
fn a_value_the_headset_has_is_not_written() {
    let mut s = Script::new(V::B, G522);
    let mut d = g522_started(&mut s);
    // Battery protection is on: setting it on sends nothing (error 0x0B).
    d.set_option("battery_protection", &json!(true)).unwrap();
    d.set_option("mute_light", &json!(true)).unwrap();
    s.pass(500);
    for _ in 0..6 {
        s.quiet();
        d.keepalive().unwrap();
        s.pass(250);
    }
    s.check();
}

#[test]
fn a_refused_change_is_dropped_and_the_value_read_stays() {
    let mut s = Script::new(V::B, G522);
    let mut d = g522_started(&mut s);
    let v = V::B;
    d.set_option("voice_prompts", &json!("Tones")).unwrap();
    s.pass(500);
    s.quiet();
    s.sends(
        h("50 23 0A 00 03 1C 00 05 00 1A 5C 00 00"),
        vec![ack(v), refusal(v, 0x1A, 5, 0x0B)],
    );
    d.keepalive().unwrap();
    // Not sent again.
    s.pass(1_000);
    s.quiet();
    d.keepalive().unwrap();
    s.check();
    assert_eq!(value(&d, "voice_prompts"), json!("Voice prompts"));
}

#[test]
fn battery_protection_restarts_the_headset() {
    let mut s = Script::new(V::B, G522);
    let mut d = g522_started(&mut s);
    let v = V::B;
    d.set_option("battery_protection", &json!(false)).unwrap();
    s.pass(500);
    s.quiet();
    s.sends(
        h("50 23 09 00 03 1C 00 04 00 19 1C 00"),
        vec![ack(v), answer(v, 0x19, 1, &[])],
    );
    d.keepalive().unwrap();
    s.check();
    assert_eq!(value(&d, "battery_protection"), json!(false));
    // About 0.6 s later it disconnects, and is back 1.35 s after that.
    s.pass(600);
    s.arrives(h("50 23 05 00 03 00 00 00"));
    d.keepalive().unwrap();
    s.check();
    assert!(value(&d, "battery_protection").is_null());
    // Set again while it restarts: kept for when it is back.
    let e = d
        .set_option("battery_protection", &json!(true))
        .unwrap_err();
    assert!(e.to_string().contains("off or out of range"), "{e}");
    s.pass(1350);
    s.arrives(h("50 23 05 00 03 00 00 01"));
    s.quiet();
    // It reads back off: protection on goes out (the golden packet).
    g522_comes_back_reading(&mut s, &[0x00, 0x8C]);
    g522_takes_lighting(&mut s);
    s.sends(
        h("50 23 09 00 03 1C 00 04 00 19 1C 01"),
        vec![ack(v), answer(v, 0x19, 1, &[])],
    );
    d.keepalive().unwrap();
    s.check();
    assert_eq!(value(&d, "battery_protection"), json!(true));
}

#[test]
fn a_change_waits_while_paused_and_goes_out_when_started() {
    let mut s = Script::new(V::B, G522);
    let mut d = g522_open(&mut s);
    let e = d.set_option("mute_light", &json!(false)).unwrap_err();
    assert!(e.to_string().contains("paused"), "{e}");
    assert_eq!(value(&d, "mute_light"), json!(false));
    s.quiet();
    s.sends(status_request(V::B), vec![status_answer(V::B, true)]);
    g522_takes_lighting(&mut s);
    d.start().unwrap();
    s.check();
    s.pass(500);
    s.quiet();
    s.sends(
        h("50 23 09 00 03 1C 00 04 00 15 2C 00"),
        vec![ack(V::B), answer(V::B, 0x15, 2, &[])],
    );
    d.keepalive().unwrap();
    s.check();
    // Paused again: the lighting goes back, and nothing more is sent.
    s.sends(
        h("50 23 09 00 03 1C 00 04 00 11 8C 00"),
        vec![ack(V::B), answer(V::B, 0x11, 8, &[])],
    );
    d.stop().unwrap();
    s.check();
}

#[test]
fn the_equaliser_waits_for_the_headset_and_goes_out_when_it_is_back() {
    let mut s = Script::new(V::A, PRO_X_2);
    let mut d = pro_x_2_started(&mut s);
    s.arrives(h("51 05 00 03 00 00 00"));
    d.keepalive().unwrap();
    s.check();
    // Away: kept, and the user is told.
    let e = d.set_option("equaliser", &json!("Team Chat")).unwrap_err();
    assert!(e.to_string().contains("off or out of range"), "{e}");
    assert_eq!(value(&d, "equaliser"), json!("Team Chat"));
    // Back: read again, then the curve the user chose.
    s.arrives(h("51 05 00 03 00 00 01"));
    s.quiet();
    pro_x_2_comes_back(&mut s);
    s.expect.extend(TEAM_CHAT.iter().map(|f| h(f)));
    s.arrives(ack(V::A));
    s.arrives(answer(V::A, 0x09, 2, &[]));
    d.keepalive().unwrap();
    s.check();
    // Gone and back again: sent again.
    s.pass(5_000);
    s.arrives(h("51 05 00 03 00 00 00"));
    d.keepalive().unwrap();
    s.pass(5_000);
    s.arrives(h("51 05 00 03 00 00 01"));
    s.quiet();
    pro_x_2_comes_back(&mut s);
    s.expect.extend(TEAM_CHAT.iter().map(|f| h(f)));
    s.arrives(ack(V::A));
    s.arrives(answer(V::A, 0x09, 2, &[]));
    d.keepalive().unwrap();
    s.check();
}

#[test]
fn equaliser_writes_go_out_at_least_200_ms_apart() {
    let mut s = Script::new(V::A, PRO_X_2);
    let mut d = pro_x_2_started(&mut s);
    s.expect.extend(FLAT.iter().map(|f| h(f)));
    s.arrives(ack(V::A));
    s.arrives(answer(V::A, 0x09, 2, &[]));
    d.set_option("equaliser", &json!("Flat")).unwrap();
    s.check();
    // At once after: kept, sent with the next call after 200 ms.
    s.pass(50);
    d.set_option("equaliser", &json!("Team Chat")).unwrap();
    s.check();
    s.pass(100);
    s.quiet();
    d.keepalive().unwrap();
    s.check();
    s.pass(50);
    s.quiet();
    s.expect.extend(TEAM_CHAT.iter().map(|f| h(f)));
    s.arrives(ack(V::A));
    s.arrives(answer(V::A, 0x09, 2, &[]));
    d.keepalive().unwrap();
    s.check();
}

#[test]
fn custom_bands_are_kept_whatever_order_they_come_in() {
    let mut s = Script::new(V::A, PRO_X_2);
    let mut d = pro_x_2_open(&mut s);
    // Saved settings come back key by key before the start: bands first here.
    d.set_option("equaliser_80hz", &json!(-1)).unwrap();
    d.set_option("equaliser_240hz", &json!(2)).unwrap();
    d.set_option("equaliser_750hz", &json!(1)).unwrap();
    d.set_option("equaliser_2200hz", &json!(3)).unwrap();
    d.set_option("equaliser_6600hz", &json!(3.4)).unwrap();
    // No preset chosen: nothing to send, bands hidden.
    assert!(d.options().iter().all(|o| !o.key.starts_with("equaliser_")));
    d.set_option("equaliser", &json!("Custom")).unwrap();
    assert_eq!(value(&d, "equaliser_6600hz"), json!(3.0));
    s.check();
    // Started: the curve goes out, the same as Team Chat's.
    s.quiet();
    s.sends(
        h("51 03 00 03 0C"),
        vec![h("51 08 00 03 0C 03 7A 00 01 01")],
    );
    s.expect.extend(TEAM_CHAT.iter().map(|f| h(f)));
    s.arrives(ack(V::A));
    s.arrives(answer(V::A, 0x09, 2, &[]));
    d.start().unwrap();
    s.check();
    // A band beyond ±12 dB is kept at the limit, and goes out at once.
    s.pass(200);
    s.arrives(ack(V::A));
    s.arrives(answer(V::A, 0x09, 2, &[]));
    d.set_option("equaliser_80hz", &json!(20)).unwrap();
    assert_eq!(value(&d, "equaliser_80hz"), json!(12.0));
    let w = s.wire.take();
    let m = messages(V::A, &w);
    assert_eq!(m.len(), 1);
    // `bb 1C LH LL`, `00 09 2C`, the slot, five bands, then 80 Hz's gain.
    assert_eq!(m[0][9..13], [0x00, 0x50, 12, 0x02]);
    assert_eq!(s.wire.left(), 0);
    // A preset not offered is refused.
    assert!(d.set_option("equaliser", &json!("Loud")).is_err());
}

#[test]
fn the_lighting_keeps_to_20_frames_a_second_and_skips_what_is_shown() {
    let mut s = Script::new(V::B, G522);
    let mut d = g522_started(&mut s);
    let v = V::B;
    let red: Vec<Rgb> = vec![Rgb::new(0xFF, 0, 0); 8];
    let blue: Vec<Rgb> = vec![Rgb::new(0, 0, 0xFF); 8];
    let one = |s: &mut Script, c: &Rgb| {
        s.quiet();
        s.sends(
            ask(v, 0x11, 4, &[0x01, 0x01, 0x08, c.r, c.g, c.b]),
            vec![ack(v), answer(v, 0x11, 4, &[])],
        );
        s.sends(
            ask(v, 0x11, 6, &[0x01, 0x00, 0x00, 0x00]),
            vec![ack(v), answer(v, 0x11, 6, &[])],
        );
    };
    one(&mut s, &red[0]);
    d.write_frame(&red).unwrap();
    s.check();
    let t = s.clock.now();
    one(&mut s, &blue[0]);
    d.write_frame(&blue).unwrap();
    s.check();
    assert!(s.clock.now() - t >= lighting::FRAME_GAP);
    // The same frame again: nothing.
    s.quiet();
    d.write_frame(&blue).unwrap();
    s.check();
    // Unless the service asks for it again.
    d.forget_shown();
    one(&mut s, &blue[0]);
    d.write_frame(&blue).unwrap();
    s.check();
    // While the headset is away nothing goes out, and its last frame is shown
    // again when it is back.
    s.arrives(h("50 23 05 00 03 00 00 00"));
    d.write_frame(&red).unwrap();
    s.check();
    s.arrives(h("50 23 05 00 03 00 00 01"));
    s.quiet();
    g522_comes_back(&mut s);
    g522_takes_lighting(&mut s);
    s.sends(
        ask(v, 0x11, 4, &[0x01, 0x01, 0x08, 0xFF, 0x00, 0x00]),
        vec![ack(v), answer(v, 0x11, 4, &[])],
    );
    s.sends(
        ask(v, 0x11, 6, &[0x01, 0x00, 0x00, 0x00]),
        vec![ack(v), answer(v, 0x11, 6, &[])],
    );
    d.keepalive().unwrap();
    s.check();
}

#[test]
fn a_zone_list_other_than_section_9s_leaves_the_lighting_alone() {
    let mut s = Script::new(V::B, G522);
    let mut d = g522_open(&mut s);
    let v = V::B;
    s.quiet();
    s.sends(status_request(v), vec![status_answer(v, true)]);
    s.sends(
        ask(v, 0x11, 7, &[]),
        vec![ack(v), answer(v, 0x11, 7, &[0x01])],
    );
    s.sends(
        ask(v, 0x11, 8, &[0x01]),
        vec![ack(v), answer(v, 0x11, 8, &[])],
    );
    s.sends(
        ask(v, 0x11, 1, &[]),
        vec![ack(v), answer(v, 0x11, 1, &[0x00])],
    );
    s.sends(
        ask(v, 0x11, 8, &[0x00]),
        vec![ack(v), answer(v, 0x11, 8, &[])],
    );
    d.start().unwrap();
    s.check();
    // Frames go nowhere.
    s.quiet();
    d.write_frame(&[Rgb::new(1, 2, 3); 8]).unwrap();
    s.check();
    assert!(
        d.capabilities()
            .notes
            .iter()
            .any(|n| n.contains("leaves it to the headset"))
    );
}

#[test]
fn a_zone_list_that_cant_be_read_leaves_the_lighting_alone() {
    let mut s = Script::new(V::B, G522);
    let mut d = g522_open(&mut s);
    let v = V::B;
    s.quiet();
    s.sends(status_request(v), vec![status_answer(v, true)]);
    s.sends(
        ask(v, 0x11, 7, &[]),
        vec![ack(v), answer(v, 0x11, 7, &[0x00])],
    );
    s.sends(
        ask(v, 0x11, 8, &[0x01]),
        vec![ack(v), answer(v, 0x11, 8, &[])],
    );
    s.sends(
        ask(v, 0x11, 1, &[]),
        vec![ack(v), refusal(v, 0x11, 1, 0x0A)],
    );
    s.sends(
        ask(v, 0x11, 8, &[0x00]),
        vec![ack(v), answer(v, 0x11, 8, &[])],
    );
    d.start().unwrap();
    s.check();
    s.quiet();
    d.write_frame(&[Rgb::new(1, 2, 3); 8]).unwrap();
    s.check();
}

#[test]
fn auto_sleep_isnt_written_when_the_read_before_fails() {
    let mut s = Script::new(V::B, G522);
    let mut d = g522_started(&mut s);
    let v = V::B;
    d.set_option("auto_sleep", &json!("Never")).unwrap();
    s.pass(500);
    s.quiet();
    s.sends(
        ask(v, 0x14, 0, &[]),
        vec![ack(v), refusal(v, 0x14, 0, 0x05)],
    );
    d.keepalive().unwrap();
    // Dropped: not asked again.
    s.pass(1_000);
    s.quiet();
    d.keepalive().unwrap();
    s.check();
    assert_eq!(value(&d, "auto_sleep"), json!("30 minutes"));
}

#[test]
fn the_g522_sidetone_event_is_read_again() {
    let mut s = Script::new(V::B, G522);
    let mut d = g522_started(&mut s);
    let v = V::B;
    // Another program set it: version 2's event layout isn't described, so the
    // level is read again.
    s.arrives(event(v, 0x0D, 0, &[0x01, 0x00, 0x00, 0x07]));
    s.quiet();
    s.sends(
        ask(v, 0x0D, 2, &[]),
        vec![ack(v), answer(v, 0x0D, 2, &[0xE8, 0x09, 0x0A])],
    );
    s.sends(
        ask(v, 0x0D, 0, &[]),
        vec![ack(v), answer(v, 0x0D, 0, &[0x01, 0x01, 0x00, 0x07])],
    );
    d.keepalive().unwrap();
    s.check();
    assert_eq!(value(&d, "sidetone"), json!(7));
    // Auto sleep's and the mute light's events carry their values.
    s.arrives(event(v, 0x14, 0, &[0x3C, 0x01, 0x10]));
    s.arrives(event(v, 0x15, 1, &[0x00]));
    d.keepalive().unwrap();
    s.check();
    assert_eq!(value(&d, "auto_sleep"), json!("60 minutes"));
    assert_eq!(value(&d, "mute_light"), json!(false));
}

#[test]
fn an_odd_auto_sleep_value_is_offered_too() {
    let mut s = Script::new(V::A, PRO_X_2);
    let mut d = pro_x_2_started(&mut s);
    s.arrives(event(V::A, 0x06, 0, &[0x2D]));
    d.keepalive().unwrap();
    s.check();
    let o = d
        .options()
        .into_iter()
        .find(|o| o.key == "auto_sleep")
        .unwrap();
    assert_eq!(o.value, json!("45 minutes"));
    assert_eq!(
        o.kind,
        candela_core::OptionKind::Choice {
            options: [
                "Never",
                "15 minutes",
                "30 minutes",
                "45 minutes",
                "60 minutes"
            ]
            .map(String::from)
            .to_vec()
        }
    );
    // 15 minutes (the golden packet of version 1).
    d.set_option("auto_sleep", &json!("15 minutes")).unwrap();
    s.pass(500);
    s.quiet();
    s.sends(
        h("51 09 00 03 1C 00 04 00 06 1C 0F"),
        vec![ack(V::A), answer(V::A, 0x06, 1, &[])],
    );
    d.keepalive().unwrap();
    s.check();
}

#[test]
fn a_headset_off_at_open_shows_nothing_until_it_is_back() {
    let mut s = Script::new(V::B, G522);
    s.quiet();
    s.sends(
        h("50 23 05 00 00 0C 00 03"),
        vec![h("50 23 06 00 00 0C 03 00 01")],
    );
    s.sends(
        h("50 23 03 00 03 0C"),
        vec![h("50 23 08 00 03 0C 03 E8 00 00 01")],
    );
    let mut d = s.open(0x0B18).unwrap();
    s.check();
    assert_eq!(d.battery(), None);
    assert!(d.options().is_empty());
    assert!(d.sensor_readings().is_empty());
    assert_eq!(d.zones().len(), 2);
    assert!(!d.open_notes.is_empty());
    // Started: its status, and nothing else.
    s.quiet();
    s.sends(status_request(V::B), vec![status_answer(V::B, false)]);
    d.start().unwrap();
    s.check();
    // Frames and calls send nothing while it is off.
    for _ in 0..5 {
        s.quiet();
        d.write_frame(&[Rgb::new(1, 2, 3); 8]).unwrap();
        s.pass(1000);
    }
    s.check();
    // The user opens the settings: nothing is asked of an off headset.
    s.quiet();
    d.refresh().unwrap();
    s.check();
    // Switched on.
    s.arrives(connection(V::B, true));
    s.quiet();
    g522_comes_back(&mut s);
    g522_takes_lighting(&mut s);
    s.sends(
        ask(V::B, 0x11, 4, &[0x01, 0x01, 0x08, 0x01, 0x02, 0x03]),
        vec![ack(V::B), answer(V::B, 0x11, 4, &[])],
    );
    s.sends(
        ask(V::B, 0x11, 6, &[0x01, 0x00, 0x00, 0x00]),
        vec![ack(V::B), answer(V::B, 0x11, 6, &[])],
    );
    d.keepalive().unwrap();
    s.check();
    assert_eq!(d.options().len(), 5);
}

#[test]
fn the_pro_x_2_off_at_open_keeps_the_equaliser_for_later() {
    let mut s = Script::new(V::A, PRO_X_2);
    s.quiet();
    s.sends(
        h("51 05 00 00 0C 00 03"),
        vec![h("51 06 00 00 0C 03 00 01")],
    );
    s.sends(
        h("51 03 00 03 0C"),
        vec![report(V::A, 0, &[0x03, 0x0C, 0, 0, 0, 0, 1])],
    );
    let mut d = s.open(0x0AF7).unwrap();
    s.check();
    // Restored before the start: kept, and the user is told why it waits.
    assert!(d.set_option("equaliser", &json!("MOBA")).is_err());
    assert_eq!(value(&d, "equaliser"), json!("MOBA"));
    assert!(d.set_option("sidetone", &json!(50)).is_err());
}

#[test]
fn nothing_more_goes_out_when_the_first_request_gets_no_answer() {
    let mut s = Script::new(V::B, G522);
    s.quiet();
    s.unanswered(h("50 23 05 00 00 0C 00 03"));
    s.unanswered(h("50 23 05 00 00 0C 00 03"));
    let e = s.open(0x0B18).err().unwrap();
    assert!(e.contains("no answer"), "{e}");
    s.check();
}

#[test]
fn a_headset_that_stops_answering_has_gone() {
    let mut s = Script::new(V::B, G522);
    let mut d = g522_started(&mut s);
    let v = V::B;
    // No answer; the bridge still counts it; asked again; no answer: gone.
    s.quiet();
    s.unanswered(ask(v, 0x05, 0, &[]));
    s.sends(status_request(v), vec![status_answer(v, true)]);
    s.unanswered(ask(v, 0x05, 0, &[]));
    s.pass(300_000);
    d.keepalive().unwrap();
    s.check();
    assert_eq!(d.battery(), None);
    // No answer, and the bridge counts none: gone at once.
    let mut s = Script::new(V::B, G522);
    let mut d = g522_started(&mut s);
    s.quiet();
    s.unanswered(ask(v, 0x05, 0, &[]));
    s.sends(status_request(v), vec![status_answer(v, false)]);
    s.pass(300_000);
    d.keepalive().unwrap();
    s.check();
    assert_eq!(d.battery(), None);
}

#[test]
fn the_a20_x_cable_speaks_directly() {
    let mut s = Script::new(V::B, &[(BATTERY, 0x06, 3), (INFO, 0x02, 6)]);
    s.bridged = false;
    s.quiet();
    // No bridge: error 0x05.
    s.sends(
        h("50 23 05 00 00 0C 00 03"),
        vec![h("50 23 05 00 FF 00 0C 05")],
    );
    s.sends(
        h("50 23 05 00 00 0C 01 04"),
        vec![h("50 23 06 00 00 0C 06 00 03")],
    );
    s.sends(
        h("50 23 05 00 00 0C 01 00"),
        vec![h("50 23 06 00 00 0C 02 00 06")],
    );
    s.sends(
        h("50 23 03 00 02 0C"),
        vec![h("50 23 07 00 02 0C 40 01 0B 2E")],
    );
    s.sends(
        h("50 23 03 00 02 1C"),
        vec![h("50 23 07 00 02 1C 01 00 01 05")],
    );
    s.sends(
        h("50 23 03 00 06 0C"),
        vec![h("50 23 06 00 06 0C 4B 50 00")],
    );
    let mut d = s.open(0x0B2E).unwrap();
    s.check();
    assert_eq!(d.info().firmware.as_deref(), Some("1.05"));
    assert_eq!(
        d.battery(),
        Some(Battery {
            percent: 75,
            charging: false
        })
    );
    assert!(d.options().is_empty());
    // Started: no bridge, no status.
    s.quiet();
    d.start().unwrap();
    s.check();
    // Its battery's event comes directly too.
    s.arrives(h("50 23 06 00 06 00 4A 4A 01"));
    d.keepalive().unwrap();
    s.check();
    assert_eq!(
        d.battery(),
        Some(Battery {
            percent: 74,
            charging: true
        })
    );
    // A cable that reports a bridge isn't what the description shows.
    let mut s = Script::new(V::B, &[]);
    s.quiet();
    s.sends(
        h("50 23 05 00 00 0C 00 03"),
        vec![h("50 23 06 00 00 0C 03 00 01")],
    );
    assert!(s.open(0x0B2E).is_err());
    s.check();
}

#[test]
fn the_battery_is_read_every_five_minutes_while_the_headset_is_on() {
    let mut s = Script::new(V::B, G522);
    let mut d = g522_started(&mut s);
    s.pass(299_000);
    s.quiet();
    d.keepalive().unwrap();
    s.check();
    s.pass(1_000);
    s.quiet();
    s.sends(
        h("50 23 08 00 03 1C 00 03 00 05 0C"),
        vec![ack(V::B), answer(V::B, 0x05, 0, &[0x50, 0x50, 0x00])],
    );
    d.keepalive().unwrap();
    s.check();
    assert_eq!(d.battery().unwrap().percent, 80);
}

// ---------------------------------------------------------------------------
// Devices

#[test]
fn the_device_table() {
    assert_eq!(SUPPORTED.len(), MODELS.len());
    for (e, m) in SUPPORTED.iter().zip(MODELS) {
        assert_eq!(e.driver, DRIVER);
        assert_eq!(e.vid, 0x046D);
        assert_eq!(e.pid, Some(m.pid));
        assert_eq!(e.name, m.name);
        assert_eq!(e.interface, Some(m.interface));
        assert_eq!((e.usage_page, e.usage), (Some(0xFFA0), Some(0x0001)));
        assert!(e.experimental);
        assert!(model_of(0x046D, m.pid, e).is_ok());
        // Only the PRO X 2 is variant A.
        assert_eq!(m.variant == Variant::A, m.pid == 0x0AF7);
    }
    // Section 2's ids that are never opened.
    for &(pid, _) in NEVER {
        assert!(SUPPORTED.iter().all(|e| e.pid != Some(pid)), "{pid:04x}");
        let like = &SUPPORTED[1];
        assert!(model_of(0x046D, pid, like).is_err());
    }
    // A device rule opening another id like a listed one, another vendor.
    assert!(model_of(0x046D, 0x0B99, &SUPPORTED[1]).is_err());
    assert!(model_of(0x046D, 0x0B21, &SUPPORTED[1]).is_err());
    assert!(model_of(0x1234, 0x0B18, &SUPPORTED[1]).is_err());
    // Only the interfaces of section 2: 3, and 5 on the A20 X's transmitter.
    assert_eq!(MODELS.iter().filter(|m| m.interface == 5).count(), 1);
    assert_eq!(
        MODELS.iter().find(|m| m.interface == 5).unwrap().pid,
        0x0B35
    );
    // The cable alone is direct.
    for m in MODELS {
        assert_eq!(m.link == Link::Direct, m.pid == 0x0B2E);
    }
}

#[test]
fn neither_driver_lists_the_others_headsets() {
    for e in crate::logitech_hidpp::SUPPORTED {
        assert!(
            SUPPORTED.iter().all(|c| c.pid != e.pid),
            "{:?} in both drivers",
            e.pid
        );
    }
    for &(pid, _) in NEVER {
        assert!(
            crate::logitech_hidpp::SUPPORTED
                .iter()
                .all(|e| e.pid != Some(pid)),
            "{pid:04x}"
        );
    }
}

#[test]
fn section_2_the_interface_decides_before_anything_is_sent() {
    for m in MODELS {
        let id = m.variant.report_id();
        let ours = Interface::read(&fixtures::centurion_interface(id), &[]).unwrap();
        assert!(logitech_interface::centurion_headset(&ours, id).is_ok());
        assert!(logitech_interface::hidpp_headset(&ours).is_err());
        // The other variant's report, a HID++ interface, or both: nothing.
        let other = if id == 0x50 { 0x51 } else { 0x50 };
        assert!(logitech_interface::centurion_headset(&ours, other).is_err());
        let hidpp = Interface::read(&fixtures::hidpp_interface(), &[]).unwrap();
        assert!(logitech_interface::centurion_headset(&hidpp, id).is_err());
        let both = [fixtures::centurion_interface(id), fixtures::hidpp()].concat();
        let both = Interface::read(&both, &[]).unwrap();
        assert!(logitech_interface::centurion_headset(&both, id).is_err());
        assert!(logitech_interface::hidpp_headset(&both).is_err());
    }
}

#[test]
fn the_firmware_and_battery_layouts_of_section_4() {
    assert_eq!(
        firmware(&[0x01, 0x04, 0x08, 0x89]).as_deref(),
        Some("8.137")
    );
    assert_eq!(firmware(&[0x01, 0x02, 0x00, 0x02]).as_deref(), Some("0.02"));
    assert_eq!(firmware(&[0x01, 0x02, 0x00]), None);
    for (state, charging) in [(0, false), (1, true), (2, true), (3, false)] {
        assert_eq!(
            battery(&[0x51, 0x50, state]),
            Some(Battery {
                percent: 0x51,
                charging
            })
        );
    }
    assert_eq!(battery(&[101, 100, 0]), None);
    assert_eq!(battery(&[50, 50]), None);
}
