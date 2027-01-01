//! Tests against a scripted device, built from the golden packets of section 13
//! and the rules of sections 5 to 11 of `docs/protocols/logitech-hidpp.md`.
//!
//! Every scripted conversation also checks each report Candela wrote against two
//! readings of the description written here, apart from the driver: it must be a
//! request of section 6 that saves nothing, and none of the requests of section 11.
//! A headset's conversation may also use the requests of section 6 of
//! `docs/protocols/logitech-headsets.md`, read the same way in [`headset`].

mod headset;

use super::bus::{BUSY_FRAME_ENDS, Bus, Clock, Fail, OFFLINE_AFTER, WINDOW_MAX, WINDOW_MIN};
use super::lighting::{self, Control, KeyWrite, Variant, plan};
use super::protocol::{self, Connection, Gate, Incoming, Pairing, feature};
use super::{DRIVER, Features, Link, Logitech, Meta, SUPPORTED, keys, read_battery};
use crate::hid_util::{HidIo, MockIo};
use candela_core::device::Battery;
use candela_core::{Device, DeviceError, DeviceKind, DeviceResult, OutputMode, Rgb, ZoneLayout};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const BLACK: Rgb = Rgb::BLACK;
const RED: Rgb = Rgb::new(0xFF, 0, 0);
const GREEN: Rgb = Rgb::new(0, 0xFF, 0);
const BLUE: Rgb = Rgb::new(0, 0, 0xFF);

/// What Candela looks up, in its order: section 7, step 5, without 0x0001.
const ASKED: [u16; 13] = [
    0x0003, 0x0005, 0x1D4B, 0x1000, 0x1001, 0x1004, 0x1F20, 0x8070, 0x8071, 0x8081, 0x8080, 0x8040,
    0x8100,
];

/// A report from hex bytes; short (0x10) and long (0x11) reports are padded with
/// zeros to their length.
fn h(s: &str) -> Vec<u8> {
    let mut m: Vec<u8> = s
        .split_whitespace()
        .map(|b| u8::from_str_radix(b, 16).unwrap_or_else(|_| panic!("bad hex {b:?} in {s:?}")))
        .collect();
    let len = match m.first() {
        Some(0x10) => 7,
        Some(0x11) => 20,
        _ => m.len(),
    };
    if m.len() < len {
        m.resize(len, 0);
    }
    m
}

/// Hex as the description writes it.
fn hx(m: &[u8]) -> String {
    m.iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn rgb(c: Rgb) -> String {
    format!("{:02X} {:02X} {:02X}", c.r, c.g, c.b)
}

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// Reports in the order they crossed: `(true, report)` written, `(false, report)`
/// read.
type Wire = Vec<(bool, Vec<u8>)>;

/// A [`MockIo`] whose script can leave a read empty (an empty queued reply times
/// out), that logs reads besides writes, and that can be unplugged.
#[derive(Clone, Default)]
struct Scripted {
    mock: MockIo,
    wire: Arc<Mutex<Wire>>,
    unplugged: Arc<Mutex<bool>>,
}

impl Scripted {
    fn unplug(&self) {
        *self.unplugged.lock().unwrap() = true;
    }

    fn is_unplugged(&self) -> bool {
        *self.unplugged.lock().unwrap()
    }
}

impl HidIo for Scripted {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        if self.is_unplugged() {
            return Err(DeviceError::Disconnected);
        }
        self.wire.lock().unwrap().push((true, data.to_vec()));
        self.mock.write(data)
    }

    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        if self.is_unplugged() {
            return Err(DeviceError::Disconnected);
        }
        match self.mock.read_timeout(buf, timeout_ms)? {
            0 => Err(DeviceError::Timeout),
            n => {
                self.wire.lock().unwrap().push((false, buf[..n].to_vec()));
                Ok(n)
            }
        }
    }

    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        self.mock.send_feature_report(data)
    }

    fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        self.mock.get_feature_report(buf)
    }
}

/// A conversation scripted from both ends: what the device answers, queued in
/// order, and the requests Candela must send, compared byte for byte.
#[derive(Default)]
struct Talk {
    io: Scripted,
    want: Vec<String>,
    /// The feature at each (device index, feature index), as the scripted lookups
    /// answered.
    at: HashMap<(u8, u8), u16>,
    /// And its version.
    versions: HashMap<(u8, u8), u8>,
    /// A headset: the requests of `logitech-headsets.md` count as well.
    headset: bool,
}

impl Talk {
    /// Candela sends `req`; the device answers `reply`.
    fn ask(&mut self, req: &str, reply: &str) {
        self.want.push(hx(&h(req)));
        self.io.mock.push_reply(h(reply));
    }

    /// Candela sends `req`; the device answers with the same bytes.
    fn echo(&mut self, req: &str) {
        self.ask(req, req);
    }

    /// Candela sends `req`; nothing comes back before the timeout.
    fn unanswered(&mut self, req: &str) {
        self.want.push(hx(&h(req)));
        self.io.mock.push_reply(Vec::new());
    }

    /// Candela sends `req` and isn't told what comes back (written by hand).
    fn sends(&mut self, req: &str) {
        self.want.push(hx(&h(req)));
    }

    /// The device sends `msg` unasked.
    fn arrives(&mut self, msg: &str) {
        self.io.mock.push_reply(h(msg));
    }

    /// Nothing more is waiting.
    fn quiet(&mut self) {
        self.io.mock.push_reply(Vec::new());
    }

    fn bus(&self, gate: Gate) -> Bus<Scripted> {
        Bus::new(self.io.clone(), None, gate, Clock::manual())
    }

    /// Root lookups of every feature Candela asks for, answered from `found`
    /// (feature, index, version); the rest are absent.
    fn lookups(&mut self, dev: u8, found: &[(u16, u8, u8)]) {
        for number in ASKED {
            let (index, version) = found
                .iter()
                .find(|f| f.0 == number)
                .map_or((0, 0), |f| (f.1, f.2));
            self.ask(
                &format!(
                    "11 {dev:02X} 00 0C {:02X} {:02X}",
                    number >> 8,
                    number & 0xFF
                ),
                &format!("11 {dev:02X} 00 0C {index:02X} 00 {version:02X}"),
            );
            if index != 0 {
                self.at.insert((dev, index), number);
                self.versions.insert((dev, index), version);
            }
        }
    }

    /// The reports written so far, also as `(written, report)` with the reads.
    fn wire(&self) -> Wire {
        self.io.wire.lock().unwrap().clone()
    }

    /// Candela wrote exactly the scripted requests, each a request of section 6
    /// that saves nothing and none of section 11, and read everything scripted.
    #[track_caller]
    fn check(&mut self) {
        let sent = self.io.mock.writes();
        for w in &sent {
            assert!(
                in_section_6(w, &self.at)
                    || self.headset && headset::in_section_6(w, &self.at, &self.versions),
                "{} isn't a request of section 6 that saves nothing",
                hx(w)
            );
            assert!(
                !in_section_11(w, &self.at) && !headset::in_section_11(w, &self.at, &self.versions),
                "{} is forbidden by section 11",
                hx(w)
            );
        }
        let sent: Vec<String> = sent.iter().map(|w| hx(w)).collect();
        assert_eq!(sent, self.want);
        let left = self.io.mock.replies.lock().unwrap().len();
        assert_eq!(left, 0, "the script had more for Candela to read");
        self.io.mock.clear();
        self.io.wire.lock().unwrap().clear();
        self.want.clear();
    }
}

/// Section 6, read on its own: whether `m` is one of its requests whose "saved on
/// the device?" column says no. `at` names the feature at each (device, index).
fn in_section_6(m: &[u8], at: &HashMap<(u8, u8), u16>) -> bool {
    let zero = |from: usize| m[from..].iter().all(|&b| b == 0);
    match m.first() {
        Some(0x10) if m.len() == 7 => {
            m[1] == 0xFF
                && match (m[2], m[3]) {
                    (0x81, 0x00 | 0x02) => zero(4),
                    (0x83, 0xB5) => {
                        matches!(m[4], 0x20..=0x26 | 0x30..=0x36 | 0x40..=0x46) && zero(5)
                    }
                    _ => false,
                }
        }
        Some(0x11) if m.len() == 20 && m[3] & 0x0F == 0x0C => {
            let function = m[3] >> 4;
            if m[2] == 0x00 {
                return match function {
                    0 => zero(6),
                    1 => m[4] == 0 && m[5] == 0 && m[6] != 0 && zero(7),
                    _ => false,
                };
            }
            let Some(&number) = at.get(&(m[1], m[2])) else {
                return false;
            };
            match (number, function) {
                (0x0001, 0) | (0x0003 | 0x0005, 0 | 2) => zero(4),
                (0x0001 | 0x0003 | 0x0005, 1) => zero(5),
                (0x8070, 0 | 7) => zero(4),
                (0x8070, 1) => zero(5),
                (0x8070, 2) => zero(6),
                (0x8070, 14) => m[5] == 0 && zero(6),
                (0x8070, 8) => matches!(m[4..6], [1, 1] | [0, 0]) && zero(6),
                (0x8070, 3) => m[9] == 0x02 && zero(10),
                // `FF FF 00`, `zz FF 00` or `zz ee 00`.
                (0x8071, 0) => m[6] == 0 && (m[4] != 0xFF || m[5] == 0xFF) && zero(7),
                (0x8071, 5) => matches!(m[4..7], [0, 0, 0] | [1, 1, 0] | [1, 0, 0]) && zero(7),
                // A steady colour, or "off" (and a steady black) without parameters.
                (0x8071, 1) => {
                    (m[9] == 0x02 || m[6..10] == [0, 0, 0, 0])
                        && m[10..16].iter().all(|&b| b == 0)
                        && m[16] == 0x01
                        && zero(17)
                }
                (0x8081, 0) => m[4] == 0 && m[5] <= 2 && zero(6),
                (0x8081, 1 | 2 | 6) => true,
                (0x8081, 7) => zero(4),
                (0x1000 | 0x1001 | 0x1F20, 0) | (0x1004, 1) => zero(4),
                (0x8040, 0 | 1) | (0x8100, 2) => zero(4),
                _ => false,
            }
        }
        _ => false,
    }
}

/// Section 11, read on its own: whether `m` is one of its forbidden requests.
fn in_section_11(m: &[u8], at: &HashMap<(u8, u8), u16>) -> bool {
    match m.first() {
        // Register writes: pairing lock and unpairing, pairing records,
        // notification flags, fake arrival.
        Some(0x10) => m.len() > 2 && matches!(m[2], 0x80 | 0x82),
        Some(0x11) if m.len() == 20 => {
            let Some(&number) = at.get(&(m[1], m[2])) else {
                return false;
            };
            match (number, m[3] >> 4) {
                (0x8070, 3) => m[16] != 0,
                (0x8070, 4 | 5 | 6 | 10 | 11 | 13 | 15) => true,
                (0x8071, 1) => m[16] & 0x02 != 0,
                (0x8071, 3 | 4 | 7) => m[4] == 1,
                (0x8071, 2 | 6 | 8 | 9) => true,
                (0x8081, 7) => m[4] != 0,
                (0x8081, 3..=5) | (0x8080, 4) | (0x8040, 2 | 4) => true,
                (0x8100, 1 | 3 | 6 | 7 | 8) | (0x8101, 6 | 8 | 12) | (0x4522, 1..=3) => true,
                (0x00C0..=0x00C3 | 0x00D0 | 0x1802 | 0x1E00 | 0x1806 | 0x1800 | 0x1805, _) => true,
                (0x1814 | 0x1815 | 0x1500 | 0x1816 | 0x0020, _) => true,
                _ => false,
            }
        }
        _ => false,
    }
}

fn meta(pid: u16, name: &'static str) -> Meta {
    Meta {
        id: format!("{DRIVER}:test:{pid:04x}"),
        location: "/dev/hidraw-test".into(),
        serial: None,
        pid,
        name,
        headset: false,
        settings: true,
    }
}

/// Lets the device's clock run on to `t`.
fn until<I: HidIo>(d: &Logitech<I>, t: Instant) {
    let now = d.bus.clock.now();
    if t > now {
        d.bus.clock.sleep(t - now);
    }
}

fn wait<I: HidIo>(d: &Logitech<I>, n: u64) {
    d.bus.clock.sleep(ms(n));
}

fn fps<I: HidIo>(d: &Logitech<I>) -> f32 {
    match d.capabilities().output {
        OutputMode::Live { max_fps } => max_fps,
        _ => panic!("not live"),
    }
}

fn control<I: HidIo>(d: &Logitech<I>, member: usize) -> Control {
    d.members[member]
        .painter
        .as_ref()
        .map(|p| p.control.clone())
        .unwrap()
}

fn noted<I: HidIo>(d: &Logitech<I>, text: &str) -> bool {
    d.capabilities().notes.iter().any(|n| n.contains(text))
}

/// The ping that answers as golden packet 1 does.
fn ping(t: &mut Talk, dev: u8, ping: u8) {
    t.ask(
        &format!("11 {dev:02X} 00 1C 00 00 {ping:02X}"),
        &format!("11 {dev:02X} 00 1C 04 02 {ping:02X}"),
    );
}

/// Registers 0x02 and 0x00 of a receiver; `notifications` is bit 0 of d1.
fn registers(t: &mut Talk, notifications: bool) {
    t.ask("10 FF 81 02 00 00 00", "10 FF 81 02 00 01 00");
    let flag = u8::from(notifications);
    t.ask(
        "10 FF 81 00 00 00 00",
        &format!("10 FF 81 00 00 {flag:02X} 00"),
    );
}

/// The pairing record of `slot`: a device with this wireless id and kind, or an
/// empty slot (HID++ 1.0 error 3).
fn record(t: &mut Talk, slot: u8, paired: Option<(u16, u8)>) {
    let sub = 0x1F + slot;
    let req = format!("10 FF 83 B5 {sub:02X} 00 00");
    match paired {
        Some((id, kind)) => t.ask(
            &req,
            &format!(
                "11 FF 83 B5 {sub:02X} 01 08 {:02X} {:02X} 00 00 {kind:02X}",
                id >> 8,
                id & 0xFF
            ),
        ),
        None => t.ask(&req, "10 FF 8F 83 B5 03 00"),
    }
}

/// 0x0005 at `index`: its name (up to 16 characters here), and kind `kind` when
/// given.
fn name(t: &mut Talk, dev: u8, index: u8, name: &str, kind: Option<u8>) {
    let (d, i) = (dev, index);
    t.ask(
        &format!("11 {d:02X} {i:02X} 0C"),
        &format!("11 {d:02X} {i:02X} 0C {:02X}", name.len()),
    );
    let text: Vec<String> = name.bytes().map(|b| format!("{b:02X}")).collect();
    t.ask(
        &format!("11 {d:02X} {i:02X} 1C 00"),
        &format!("11 {d:02X} {i:02X} 1C {}", text.join(" ")),
    );
    if let Some(k) = kind {
        t.ask(
            &format!("11 {d:02X} {i:02X} 2C"),
            &format!("11 {d:02X} {i:02X} 2C {k:02X}"),
        );
    }
}

/// One 0x8070 zone with location `location`, its steady colour at effect 0.
fn steady_zone(t: &mut Talk, dev: u8, index: u8, zone: u8, location: u8) {
    let (d, i, z) = (dev, index, zone);
    t.ask(
        &format!("11 {d:02X} {i:02X} 1C {z:02X}"),
        &format!("11 {d:02X} {i:02X} 1C {z:02X} 00 {location:02X} 01"),
    );
    t.ask(
        &format!("11 {d:02X} {i:02X} 2C {z:02X} 00"),
        &format!("11 {d:02X} {i:02X} 2C {z:02X} 00 00 01"),
    );
}

/// The G915's keys: page 0 of golden packet 5, the lighting button, the media
/// keys, G1 to G5 and the logo.
fn g915_keys() -> Vec<u8> {
    (1..=98)
        .chain(104..=111)
        .chain([153, 155, 156, 157, 158, 180, 181, 182, 183, 184, 210])
        .collect()
}

fn at(ids: &[u8], id: u8) -> usize {
    ids.iter().position(|&k| k == id).unwrap()
}

/// The G915's lighting: one cluster ("off" at effect 0) on 0x8071 at `clusters`,
/// and [`g915_keys`] on 0x8081 at `keys`.
fn g915_lighting(t: &mut Talk, dev: u8, clusters: u8, keys: u8) {
    let (d, c, k) = (dev, clusters, keys);
    t.ask(
        &format!("11 {d:02X} {c:02X} 0C FF FF 00"),
        &format!("11 {d:02X} {c:02X} 0C FF FF 01"),
    );
    t.ask(
        &format!("11 {d:02X} {c:02X} 0C 00 FF 00"),
        &format!("11 {d:02X} {c:02X} 0C 00 FF 00 01 02"),
    );
    t.ask(
        &format!("11 {d:02X} {c:02X} 0C 00 00 00"),
        &format!("11 {d:02X} {c:02X} 0C 00 00 00 00"),
    );
    // Golden packet 5: page 0.
    t.ask(
        &format!("11 {d:02X} {k:02X} 0C 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00"),
        &format!("11 {d:02X} {k:02X} 0C 00 00 FF FF FF FF FF FF FF FF FF FF FF FF 07 FF"),
    );
    t.ask(
        &format!("11 {d:02X} {k:02X} 0C 00 01"),
        &format!("11 {d:02X} {k:02X} 0C 00 01 00 00 00 00 00 7A 00 00 F0 01 00 00 04 00"),
    );
    // Page 2: only the id 255 every device reports.
    t.ask(
        &format!("11 {d:02X} {k:02X} 0C 00 02"),
        &format!("11 {d:02X} {k:02X} 0C 00 02 00 00 00 80"),
    );
}

/// The cluster claim of a per-key keyboard, read back, then cluster 0 "off".
fn g915_claim(t: &mut Talk, dev: u8, clusters: u8) {
    let (d, c) = (dev, clusters);
    t.ask(
        &format!("11 {d:02X} {c:02X} 5C"),
        &format!("11 {d:02X} {c:02X} 5C 00 00 00"),
    );
    t.echo(&format!("11 {d:02X} {c:02X} 5C 01 01 00"));
    t.ask(
        &format!("11 {d:02X} {c:02X} 5C"),
        &format!("11 {d:02X} {c:02X} 5C 00 01 00"),
    );
    t.echo(&format!(
        "11 {d:02X} {c:02X} 1C 00 00 00 00 00 00 00 00 00 00 00 00 01"
    ));
}

/// A full frame of colour `c` on every key of `ids` (a multiple of 13): function 6,
/// 13 keys a message, then the frame end.
fn full_frame(t: &mut Talk, dev: u8, keys: u8, ids: &[u8], c: Rgb) {
    assert_eq!(ids.len() % 13, 0);
    for chunk in ids.chunks(13) {
        let list: Vec<String> = chunk.iter().map(|id| format!("{id:02X}")).collect();
        t.ask(
            &format!("11 {dev:02X} {keys:02X} 6C {} {}", rgb(c), list.join(" ")),
            &format!("11 {dev:02X} {keys:02X} 6C {} {:02X}", rgb(c), chunk[0]),
        );
    }
    t.echo(&format!("11 {dev:02X} {keys:02X} 7C"));
}

/// A G915 on its cable (golden packets 1, 3, 5 and 7).
fn g915_cable(t: &mut Talk) -> Logitech<Scripted> {
    // Golden packet 1.
    t.ask(
        "11 FF 00 1C 00 00 5A 00 00 00 00 00 00 00 00 00 00 00 00 00",
        "11 FF 00 1C 04 02 5A 00 00 00 00 00 00 00 00 00 00 00 00 00",
    );
    // Golden packet 3 among them: 0x8071 at 9, 0x8081 at 10, no 0x8070.
    t.lookups(
        0xFF,
        &[
            (0x0005, 3, 2),
            (0x1001, 6, 3),
            (0x8071, 9, 0),
            (0x8081, 10, 2),
            (0x8040, 13, 1),
            (0x8100, 17, 0),
        ],
    );
    name(t, 0xFF, 3, "G915", Some(0));
    g915_lighting(t, 0xFF, 9, 10);
    // Golden packet 7: 0x1001.
    t.ask(
        "11 FF 06 0C 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
        "11 FF 06 0C 0F 7D 80 00 00 00 00 00 00 00 00 00 00 00 00 00",
    );
    // Onboard mode; brightness 80 of 100.
    t.ask("11 FF 11 2C", "11 FF 11 2C 01");
    t.ask("11 FF 0D 0C", "11 FF 0D 0C 00 64 05 00 00 01");
    t.ask("11 FF 0D 1C", "11 FF 0D 1C 00 50");
    let d = Logitech::corded(t.bus(Gate::corded()), meta(0xC33E, "G915 (cable)")).unwrap();
    t.check();
    d
}

const G915_SLOT: [(u16, u8, u8); 5] = [
    (0x0005, 3, 2),
    (0x1D4B, 4, 0),
    (0x1001, 7, 3),
    (0x8071, 10, 0),
    (0x8081, 11, 2),
];

/// A G915 in slot 1 of its receiver (golden packets 2, 3 and 8).
fn g915_receiver(t: &mut Talk) -> Logitech<Scripted> {
    registers(t, true);
    // Golden packet 8.
    t.ask(
        "10 FF 83 B5 20 00 00",
        "11 FF 83 B5 20 01 08 40 7C 00 00 01 00 00 00 00 00 00 00 00",
    );
    for slot in 2..=6 {
        record(t, slot, None);
    }
    // Golden packet 2, awake.
    t.ask(
        "11 01 00 1C 00 00 5A 00 00 00 00 00 00 00 00 00 00 00 00 00",
        "11 01 00 1C 04 02 5A 00 00 00 00 00 00 00 00 00 00 00 00 00",
    );
    t.lookups(1, &G915_SLOT);
    name(t, 1, 3, "G915", Some(0));
    g915_lighting(t, 1, 10, 11);
    t.ask("11 01 07 0C", "11 01 07 0C 0E 74 00");
    let d = Logitech::receiver(
        t.bus(Gate::receiver(6)),
        meta(0xC547, "LIGHTSPEED receiver"),
        6,
    )
    .unwrap();
    t.check();
    d
}

/// A G903 HERO on its cable: two clusters on 0x8071 (variant B), main area and
/// logo, "off" at effect 0 and steady at 1; battery 0x1001.
fn g903(t: &mut Talk) -> Logitech<Scripted> {
    ping(t, 0xFF, 0x5A);
    t.lookups(0xFF, &[(0x1001, 6, 2), (0x8071, 9, 0)]);
    t.ask("11 FF 09 0C FF FF 00", "11 FF 09 0C FF FF 02");
    t.ask("11 FF 09 0C 00 FF 00", "11 FF 09 0C 00 FF 00 01 03");
    t.ask("11 FF 09 0C 00 00 00", "11 FF 09 0C 00 00 00 00");
    t.ask("11 FF 09 0C 00 01 00", "11 FF 09 0C 00 01 00 01");
    t.ask("11 FF 09 0C 01 FF 00", "11 FF 09 0C 01 FF 00 02 03");
    t.ask("11 FF 09 0C 01 00 00", "11 FF 09 0C 01 00 00 00");
    t.ask("11 FF 09 0C 01 01 00", "11 FF 09 0C 01 01 00 01");
    t.ask("11 FF 06 0C", "11 FF 06 0C 10 04 00");
    let d = Logitech::corded(t.bus(Gate::corded()), meta(0xC091, "G903 HERO (cable)")).unwrap();
    t.check();
    d
}

fn g903_claim(t: &mut Talk) {
    t.ask("11 FF 09 5C", "11 FF 09 5C 00 00 00");
    t.echo("11 FF 09 5C 01 01 00");
    t.ask("11 FF 09 5C", "11 FF 09 5C 00 01 00");
}

fn g903_started(t: &mut Talk) -> Logitech<Scripted> {
    let mut d = g903(t);
    g903_claim(t);
    d.start().unwrap();
    t.check();
    d
}

/// One colour on both G903 clusters: one write to cluster 0xFF.
fn g903_both(t: &mut Talk, c: Rgb) {
    t.echo(&format!(
        "11 FF 09 1C FF 01 {} 02 00 00 00 00 00 00 01",
        rgb(c)
    ));
}

/// A G203 LIGHTSYNC (variant C) as `pid`: 0x8071 at 8, 0x8081 at 9, keys 1 to 3;
/// its cluster has steady at effect 0 and "off" at 1.
fn g203_as(t: &mut Talk, pid: u16, product: &'static str) -> Logitech<Scripted> {
    ping(t, 0xFF, 0x5A);
    t.lookups(0xFF, &[(0x8071, 8, 2), (0x8081, 9, 2)]);
    t.ask("11 FF 08 0C FF FF 00", "11 FF 08 0C FF FF 01");
    t.ask("11 FF 08 0C 00 FF 00", "11 FF 08 0C 00 FF 00 01 02");
    t.ask("11 FF 08 0C 00 00 00", "11 FF 08 0C 00 00 00 01");
    t.ask("11 FF 08 0C 00 01 00", "11 FF 08 0C 00 01 00 00");
    // Ids 1 to 3, besides the ids 0 and 255 every device reports.
    t.ask("11 FF 09 0C 00 00", "11 FF 09 0C 00 00 0F");
    t.ask("11 FF 09 0C 00 01", "11 FF 09 0C 00 01");
    t.ask("11 FF 09 0C 00 02", "11 FF 09 0C 00 02 00 00 00 80");
    let d = Logitech::corded(t.bus(Gate::corded()), meta(pid, product)).unwrap();
    t.check();
    d
}

fn g203(t: &mut Talk) -> Logitech<Scripted> {
    g203_as(t, 0xC092, "G102 / G203 LIGHTSYNC")
}

fn g203_claim(t: &mut Talk) {
    t.ask("11 FF 08 5C", "11 FF 08 5C 00 00 00");
    t.echo("11 FF 08 5C 01 01 00");
    t.ask("11 FF 08 5C", "11 FF 08 5C 00 01 00");
    // Its cluster's "off" is effect 1.
    t.echo("11 FF 08 1C 00 01 00 00 00 00 00 00 00 00 00 00 01");
}

/// A G203 frame: its three LEDs in one function 1, then the frame end.
fn g203_frame(t: &mut Talk, cs: [Rgb; 3]) {
    t.ask(
        &format!(
            "11 FF 09 1C 01 {} 02 {} 03 {}",
            rgb(cs[0]),
            rgb(cs[1]),
            rgb(cs[2])
        ),
        "11 FF 09 1C 01 02 03 00",
    );
    t.echo("11 FF 09 7C");
}

/// A started G203 after its first frame (black) went out twice.
fn g203_started(t: &mut Talk) -> Logitech<Scripted> {
    let mut d = g203(t);
    g203_claim(t);
    d.start().unwrap();
    g203_frame(t, [BLACK; 3]);
    g203_frame(t, [BLACK; 3]);
    d.write_frame(&[BLACK; 3]).unwrap();
    d.write_frame(&[BLACK; 3]).unwrap();
    t.check();
    d
}

/// A one-zone mouse on its cable whose 0x0003 (at 1) reports unit id `unit`.
fn with_unit(t: &mut Talk, unit: u32) -> Logitech<Scripted> {
    ping(t, 0xFF, 0x5A);
    t.lookups(0xFF, &[(0x0003, 1, 2), (0x8070, 7, 4)]);
    let u = unit.to_be_bytes();
    t.ask(
        "11 FF 01 0C",
        &format!(
            "11 FF 01 0C 02 {:02X} {:02X} {:02X} {:02X} 00 0C 40 86 C0 90 00 00 00 01",
            u[0], u[1], u[2], u[3]
        ),
    );
    t.ask("11 FF 01 1C 00", "11 FF 01 1C 00 4D 50 4D 10 02 00 2A");
    t.ask(
        "11 FF 01 2C",
        "11 FF 01 2C 31 32 33 34 35 36 37 38 39 30 41 42",
    );
    t.ask("11 FF 07 0C", "11 FF 07 0C 01");
    steady_zone(t, 0xFF, 7, 0, 2);
    let d = Logitech::corded(t.bus(Gate::corded()), meta(0xC090, "G703 HERO (cable)")).unwrap();
    t.check();
    d
}

/// Every feature at a known index, as the gate would learn them; the last ones are
/// features Candela never looks up, as if it had learned them anyway.
const INDEXES: [(u16, u8); 22] = [
    (0x0003, 2),
    (0x0005, 3),
    (0x1D4B, 4),
    (0x1000, 5),
    (0x1001, 6),
    (0x8070, 7),
    (0x1004, 8),
    (0x8071, 9),
    (0x8081, 10),
    (0x1F20, 11),
    (0x8040, 13),
    (0x8080, 14),
    (0x8100, 17),
    (0x0001, 1),
    (0x8101, 18),
    (0x4522, 19),
    (0x1802, 20),
    (0x00C2, 21),
    (0x1E00, 22),
    (0x1814, 23),
    (0x0020, 24),
    (0x8060, 25),
];

fn learn_all(gate: &mut Gate, dev: u8, at: &mut HashMap<(u8, u8), u16>) {
    for (number, index) in INDEXES {
        gate.learn(dev, index, number);
        at.insert((dev, index), number);
    }
}

/// A small fixed generator (xorshift), so the fuzzing needs no crate.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn byte(&mut self) -> u8 {
        self.next() as u8
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.below(from.len() as u64) as usize]
    }
}

/// Requests Candela sends, at the indexes of [`INDEXES`]. The fuzzing changes a
/// byte or two of them, to probe the edges of what the gate lets out.
const TEMPLATES: [&str; 40] = [
    "11 FF 00 0C 80 71",
    "11 FF 00 0C 00 05",
    "11 FF 00 1C 00 00 5A",
    "11 FF 02 0C",
    "11 FF 02 1C 01",
    "11 FF 02 2C",
    "11 FF 03 0C",
    "11 FF 03 1C 04",
    "11 FF 03 2C",
    "11 FF 05 0C",
    "11 FF 06 0C",
    "11 FF 08 1C",
    "11 FF 0B 0C",
    "11 FF 07 0C",
    "11 FF 07 1C 01",
    "11 FF 07 2C 01 02",
    "11 FF 07 7C",
    "11 FF 07 8C 01 01",
    "11 FF 07 8C",
    "11 FF 07 3C 00 01 FF 40 00 02",
    "11 FF 09 0C FF FF",
    "11 FF 09 0C 00 FF",
    "11 FF 09 0C 00 01",
    "11 FF 09 5C",
    "11 FF 09 5C 01 01",
    "11 FF 09 5C 01",
    "11 FF 09 1C 00 01 FF 00 00 02 00 00 00 00 00 00 01",
    "11 FF 09 1C FF 00 00 00 00 00 00 00 00 00 00 00 01",
    "11 FF 0A 0C 00 01",
    "11 FF 0A 1C 01 FF 00 00 02 00 FF 00",
    "11 FF 0A 2C 1B FF 00 00 FF 80 00 FF FF 00 00 FF 00 00 00 FF",
    "11 FF 0A 6C 00 00 FF 26 37 38",
    "11 FF 0A 7C",
    "11 FF 0D 0C",
    "11 FF 0D 1C",
    "11 FF 11 2C",
    "10 FF 81 02 00 00 00",
    "10 FF 81 00 00 00 00",
    "10 FF 83 B5 20 00 00",
    "10 FF 83 B5 26 00 00",
];

/// A report shaped like the ones Candela could send, often valid, often not.
fn candidate(d: &mut Dice) -> Vec<u8> {
    let indexes: Vec<u8> = INDEXES.iter().map(|i| i.1).collect();
    let r = d.byte();
    match d.below(10) {
        0..=3 => {
            let mut m = h(d.pick(&TEMPLATES));
            if m[0] == 0x11 && d.below(2) == 0 {
                m[1] = d.pick(&[0x01, 0x01, 0x02, 0x07, 0x00, r]);
            }
            for _ in 0..d.below(3) {
                let at = d.below(m.len() as u64) as usize;
                let near = m[at];
                m[at] = d.pick(&[
                    0,
                    1,
                    2,
                    0xFF,
                    near.wrapping_add(1),
                    near.wrapping_sub(1),
                    near ^ 0x10,
                    r,
                ]);
            }
            m
        }
        4 => {
            let (a, b, c) = (d.byte(), d.byte(), d.byte());
            let mut m = vec![
                0x10,
                d.pick(&[0xFF, 0xFF, 0xFF, 0x01, a]),
                d.pick(&[0x80, 0x81, 0x82, 0x83, 0x00, b]),
                d.pick(&[0x00, 0x02, 0xB2, 0xB5, 0x1C, c]),
                d.pick(&[0x00, 0x00, 0x20, 0x21, 0x26, 0x27, 0x30, 0x40, 0x50, r]),
                0,
                0,
            ];
            if d.below(4) == 0 {
                m[5] = d.byte();
            }
            if d.below(4) == 0 {
                m[6] = d.byte();
            }
            if d.below(20) == 0 {
                let n = d.below(8) as usize;
                m.resize(n, 0);
            }
            m
        }
        5 => {
            let mut m: Vec<u8> = (0..64).map(|_| d.byte()).collect();
            m[0] = d.pick(&[0x12, 0x12, 0x00, 0x20, r]);
            m
        }
        _ => {
            let mut m = vec![0u8; 20];
            m[0] = 0x11;
            m[1] = d.pick(&[0xFF, 0xFF, 0x01, 0x02, 0x07, 0x00, r]);
            let random_index = d.byte();
            let index = d.pick(&indexes);
            m[2] = match d.below(6) {
                0 => 0,
                1 => random_index,
                _ => index,
            };
            let function = d.below(16) as u8;
            let sw = if d.below(6) == 0 {
                d.byte() & 0x0F
            } else {
                0x0C
            };
            m[3] = (function << 4) | sw;
            match d.below(5) {
                0 => {}
                1 => {
                    let n = d.below(17) as usize;
                    for b in &mut m[4..4 + n] {
                        *b = d.byte();
                    }
                }
                2 => {
                    for b in &mut m[4..] {
                        *b = d.byte();
                    }
                }
                _ => {
                    let (x, y, z) = (d.byte(), d.byte(), d.byte());
                    m[4] = d.pick(&[0, 1, 1, 0xFF, x]);
                    m[5] = d.pick(&[0, 1, 2, 0xFF, y]);
                    m[6] = d.byte();
                    m[7] = d.byte();
                    m[8] = d.byte();
                    m[9] = d.pick(&[0, 1, 2, 2, z]);
                    let s = d.byte();
                    m[16] = d.pick(&[0, 1, 1, 2, 3, 4, s]);
                    if d.below(3) == 0 {
                        m[6..9].fill(0);
                    }
                }
            }
            if d.below(30) == 0 {
                let n = d.below(20) as usize;
                m.resize(n, 0);
            }
            m
        }
    }
}

// ---------------------------------------------------------------- golden packets

#[test]
fn golden_1_protocol_version_on_a_cable() {
    let mut t = Talk::default();
    t.ask(
        "11 FF 00 1C 00 00 5A 00 00 00 00 00 00 00 00 00 00 00 00 00",
        "11 FF 00 1C 04 02 5A 00 00 00 00 00 00 00 00 00 00 00 00 00",
    );
    let mut bus = t.bus(Gate::corded());
    assert_eq!(bus.ping(0xFF).unwrap(), (4, 2));
    t.check();
}

#[test]
fn golden_2_a_keyboard_asleep_behind_its_receiver() {
    let mut t = Talk::default();
    t.ask(
        "11 01 00 1C 00 00 5A 00 00 00 00 00 00 00 00 00 00 00 00 00",
        "10 01 8F 00 1C 09 00",
    );
    let mut bus = t.bus(Gate::receiver(6));
    assert!(matches!(bus.ping(1), Err(Fail::Error1(9))));
    t.check();
    // Awake, the same ping gets the protocol version.
    t.ask(
        "11 01 00 1C 00 00 5A 00 00 00 00 00 00 00 00 00 00 00 00 00",
        "11 01 00 1C 04 02 5A 00 00 00 00 00 00 00 00 00 00 00 00 00",
    );
    let mut bus = t.bus(Gate::receiver(6));
    assert_eq!(bus.ping(1).unwrap(), (4, 2));
    t.check();
    // Candela never sends the short form of the ping.
    assert!(bus.gate.check(&h("10 01 00 1C 00 00 5A")).is_err());
}

#[test]
fn golden_3_feature_indexes_on_the_cable_and_behind_the_receiver() {
    let mut t = Talk::default();
    t.ask(
        "11 FF 00 0C 80 71 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
        "11 FF 00 0C 09 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
    );
    t.ask(
        "11 FF 00 0C 80 81 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
        "11 FF 00 0C 0A 00 02 00 00 00 00 00 00 00 00 00 00 00 00 00",
    );
    t.ask(
        "11 FF 00 0C 80 70 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
        "11 FF 00 0C 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
    );
    let mut bus = t.bus(Gate::corded());
    assert_eq!(bus.find(0xFF, feature::CLUSTERS).unwrap(), Some((9, 0)));
    assert_eq!(bus.find(0xFF, feature::PER_KEY).unwrap(), Some((10, 2)));
    assert_eq!(bus.find(0xFF, feature::ZONES).unwrap(), None);
    t.check();
    // What the device answered is what the gate lets out.
    assert!(
        bus.gate
            .check(&protocol::cluster_control(0xFF, 9, None))
            .is_ok()
    );
    assert!(
        bus.gate
            .check(&protocol::cluster_control(0xFF, 10, None))
            .is_err()
    );

    t.ask(
        "11 01 00 0C 80 71 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
        "11 01 00 0C 0A 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
    );
    t.ask(
        "11 01 00 0C 80 81 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
        "11 01 00 0C 0B 00 02 00 00 00 00 00 00 00 00 00 00 00 00 00",
    );
    let mut bus = t.bus(Gate::receiver(6));
    assert_eq!(bus.find(1, feature::CLUSTERS).unwrap(), Some((10, 0)));
    assert_eq!(bus.find(1, feature::PER_KEY).unwrap(), Some((11, 2)));
    t.check();
    assert!(
        bus.gate
            .check(&protocol::cluster_control(1, 10, None))
            .is_ok()
    );
    assert!(
        bus.gate
            .check(&protocol::cluster_control(1, 9, None))
            .is_err()
    );
}

#[test]
fn golden_4_zone_colour_without_saving_behind_a_receiver() {
    let mut t = Talk::default();
    registers(&mut t, false);
    record(&mut t, 1, Some((0x407F, 2)));
    for slot in 2..=6 {
        record(&mut t, slot, None);
    }
    ping(&mut t, 1, 0x5A);
    // 0x8070 at 7, version 4 (golden).
    t.lookups(1, &[(0x1001, 6, 2), (0x8070, 7, 4)]);
    t.ask("11 01 07 0C", "11 01 07 0C 02 00 00 00 00");
    t.ask("11 01 07 1C 00", "11 01 07 1C 00 00 01 02");
    t.ask("11 01 07 2C 00 00", "11 01 07 2C 00 00 00 00");
    // Effect 1 of zone 0 is the steady colour (golden).
    t.ask(
        "11 01 07 2C 00 01 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
        "11 01 07 2C 00 01 00 01 00 00 00 00 00 00 00 00 00 00 00 00",
    );
    t.ask("11 01 07 1C 01", "11 01 07 1C 01 00 02 02");
    t.ask("11 01 07 2C 01 00", "11 01 07 2C 01 00 00 00");
    t.ask("11 01 07 2C 01 01", "11 01 07 2C 01 01 00 01");
    t.ask("11 01 06 0C", "11 01 06 0C 0F 3C 00");
    let mut d = Logitech::receiver(
        t.bus(Gate::receiver(6)),
        meta(0xC539, "LIGHTSPEED receiver"),
        6,
    )
    .unwrap();
    t.check();
    assert_eq!(d.zones().len(), 1);
    assert_eq!(d.zones()[0].name, "Lighting");
    assert_eq!(d.zones()[0].led_names, ["Main", "Logo"]);
    assert_eq!(d.info().kind, DeviceKind::Mouse);
    assert_eq!(d.info().name, "Logitech device 407f");
    assert_eq!(
        d.battery(),
        Some(Battery {
            percent: 67,
            charging: false
        })
    );
    assert_eq!(fps(&d), 15.0, "through a receiver");

    // Take software control, sync events on, as Logitech's app does.
    t.ask("11 01 07 7C", "11 01 07 7C 00 00");
    t.echo("11 01 07 8C 01 01 00 00 00 00 00 00 00 00 00 00 00 00 00 00");
    d.start().unwrap();
    t.check();
    // Zone 0 orange, change at once, persistence 00 at offset 16 (RAM only).
    t.echo("11 01 07 3C 00 01 FF 40 00 02 00 00 00 00 00 00 00 00 00 00");
    t.echo("11 01 07 3C 01 01 00 00 00 02 00 00 00 00 00 00 00 00 00 00");
    d.write_frame(&[Rgb::new(0xFF, 0x40, 0), BLACK]).unwrap();
    t.check();
    // Only the zone that changed.
    t.echo("11 01 07 3C 01 01 00 00 FF 02");
    d.write_frame(&[Rgb::new(0xFF, 0x40, 0), BLUE]).unwrap();
    t.check();
    // Every 5 s function 7 tells whether software still holds the lighting.
    wait(&d, 4999);
    t.quiet();
    d.keepalive().unwrap();
    t.check();
    wait(&d, 1);
    t.ask("11 01 07 7C", "11 01 07 7C 01 01");
    t.quiet();
    d.keepalive().unwrap();
    t.check();
    // Give control back.
    t.echo("11 01 07 8C 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00");
    d.stop().unwrap();
    t.check();
    // Without the claim no zone colour can go out.
    assert!(
        d.bus
            .gate
            .check(&h("11 01 07 3C 00 01 FF 40 00 02"))
            .is_err()
    );
}

#[test]
fn golden_5_cluster_claim_and_per_key_frames_on_the_g915_cable() {
    let mut t = Talk::default();
    let mut d = g915_cable(&mut t);
    let ids = g915_keys();
    assert_eq!(d.info().name, "G915");
    assert_eq!(d.info().kind, DeviceKind::Keyboard);
    assert_eq!(d.zones()[0].name, "Keys");
    assert_eq!(d.zones()[0].led_count, ids.len());
    assert_eq!(
        d.battery(),
        Some(Battery {
            percent: 74,
            charging: true
        })
    );
    assert_eq!(fps(&d), 20.0);
    assert_eq!(d.capabilities().keepalive_ms, Some(1000));
    assert!(noted(&d, "onboard profiles"));
    assert!(noted(&d, "brightness 80 of 100"));

    // Take control (option A), read it back, cluster 0 "off".
    t.ask(
        "11 FF 09 5C 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
        "11 FF 09 5C 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
    );
    t.echo("11 FF 09 5C 01 01 00 00 00 00 00 00 00 00 00 00 00 00 00 00");
    t.ask(
        "11 FF 09 5C 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
        "11 FF 09 5C 00 01 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
    );
    t.echo("11 FF 09 1C 00 00 00 00 00 00 00 00 00 00 00 00 01 00 00 00");
    d.start().unwrap();
    t.check();

    // The first frame goes out in full, twice.
    let mut frame = vec![BLACK; ids.len()];
    full_frame(&mut t, 0xFF, 0x0A, &ids, BLACK);
    full_frame(&mut t, 0xFF, 0x0A, &ids, BLACK);
    d.write_frame(&frame).unwrap();
    d.write_frame(&frame).unwrap();
    t.check();

    // Esc and F1 to F12 blue: one colour for 13 keys, then the four keys sent
    // least recently, then the frame end.
    for id in [0x26].into_iter().chain(0x37..=0x42) {
        frame[at(&ids, id)] = BLUE;
    }
    t.ask(
        "11 FF 0A 6C 00 00 FF 26 37 38 39 3A 3B 3C 3D 3E 3F 40 41 42",
        "11 FF 0A 6C 00 00 FF 26 00 00 00 00 00 00 00 00 00 00 00 00",
    );
    t.ask(
        "11 FF 0A 1C 01 00 00 00 02 00 00 00 03 00 00 00 04 00 00 00",
        "11 FF 0A 1C 01 02 03 04",
    );
    t.ask(
        "11 FF 0A 7C 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
        "11 FF 0A 7C 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
    );
    d.write_frame(&frame).unwrap();
    t.check();

    // Keys 1 to 5 of the digit row red, orange, yellow, green and blue: a run.
    let digits = [
        RED,
        Rgb::new(0xFF, 0x80, 0),
        Rgb::new(0xFF, 0xFF, 0),
        GREEN,
        BLUE,
    ];
    for (k, c) in (0x1B..).zip(digits) {
        frame[at(&ids, k)] = c;
    }
    t.ask(
        "11 FF 0A 2C 1B FF 00 00 FF 80 00 FF FF 00 00 FF 00 00 00 FF",
        "11 FF 0A 2C 1B 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
    );
    t.ask(
        "11 FF 0A 1C 05 00 00 00 06 00 00 00 07 00 00 00 08 00 00 00",
        "11 FF 0A 1C 05 06 07 08",
    );
    t.echo("11 FF 0A 7C");
    d.write_frame(&frame).unwrap();
    t.check();

    // Nothing changed: nothing is sent.
    d.write_frame(&frame).unwrap();
    t.check();

    // W red. The frame end answers busy (golden) and is asked again 10 ms later,
    // after the 25 ms of quiet that follow the frame before.
    frame[at(&ids, 0x17)] = RED;
    t.ask(
        "11 FF 0A 1C 17 FF 00 00 09 00 00 00 0A 00 00 00 0B 00 00 00",
        "11 FF 0A 1C 17 09 0A 0B",
    );
    t.ask(
        "11 FF 0A 7C",
        "11 FF FF 0A 7C 08 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
    );
    t.echo("11 FF 0A 7C");
    let before = d.bus.clock.now();
    d.write_frame(&frame).unwrap();
    assert_eq!(d.bus.clock.now() - before, ms(25 + 10));
    t.check();

    // A user-activity event of 0x8071 (golden 10) needs nothing.
    t.arrives("11 FF 09 10 01 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00");
    t.quiet();
    d.keepalive().unwrap();
    t.check();

    // Release.
    t.echo("11 FF 09 5C 01 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00");
    d.stop().unwrap();
    t.check();
}

#[test]
fn golden_5_messages_byte_for_byte() {
    let wasd = [(0x17, RED), (0x01, RED), (0x13, RED), (0x04, RED)];
    let four = protocol::four_keys(0xFF, 0x0A, &wasd);
    assert_eq!(
        hx(&four),
        "11 FF 0A 1C 17 FF 00 00 01 FF 00 00 13 FF 00 00 04 FF 00 00"
    );
    let reply = h("11 FF 0A 1C 17 01 13 04 00 00 00 00 00 00 00 00 00 00 00 00");
    assert_eq!(protocol::classify(&four, &reply), Incoming::Reply);
    assert!(protocol::echoes(&four, &reply));
    // A rejected key comes back as 0xFF; another write's ids don't match.
    assert!(protocol::echoes(&four, &h("11 FF 0A 1C 17 FF 13 04")));
    assert!(!protocol::echoes(&four, &h("11 FF 0A 1C 18 01 13 04")));
    // Through the receiver only bytes 1 and 2 change.
    assert_eq!(
        hx(&protocol::four_keys(0x01, 0x0B, &wasd)),
        "11 01 0B 1C 17 FF 00 00 01 FF 00 00 13 FF 00 00 04 FF 00 00"
    );
    // On the wire, with the golden replies: on the cable...
    let (mut t, mut bus) = keys_bus();
    t.ask(
        "11 FF 0A 1C 17 FF 00 00 01 FF 00 00 13 FF 00 00 04 FF 00 00",
        "11 FF 0A 1C 17 01 13 04 00 00 00 00 00 00 00 00 00 00 00 00",
    );
    assert_eq!(
        bus.burst(std::slice::from_ref(&four), WINDOW_MAX)
            .unwrap()
            .done,
        [true]
    );
    t.check();
    // ...and through the receiver.
    let mut t = Talk::default();
    let mut gate = Gate::receiver(6);
    gate.learn(1, 0x0B, feature::PER_KEY);
    gate.claimed(1, feature::CLUSTERS);
    t.at.insert((1, 0x0B), feature::PER_KEY);
    let mut bus = t.bus(gate);
    t.ask(
        "11 01 0B 1C 17 FF 00 00 01 FF 00 00 13 FF 00 00 04 FF 00 00",
        "11 01 0B 1C 17 01 13 04 00 00 00 00 00 00 00 00 00 00 00 00",
    );
    assert_eq!(
        bus.burst(&[protocol::four_keys(0x01, 0x0B, &wasd)], WINDOW_MAX)
            .unwrap()
            .done,
        [true]
    );
    t.check();

    let fkeys: Vec<u8> = [0x26].into_iter().chain(0x37..=0x42).collect();
    let same = protocol::same_colour(0xFF, 0x0A, BLUE, &fkeys);
    assert_eq!(
        hx(&same),
        "11 FF 0A 6C 00 00 FF 26 37 38 39 3A 3B 3C 3D 3E 3F 40 41 42"
    );
    assert!(protocol::echoes(
        &same,
        &h("11 FF 0A 6C 00 00 FF 26 00 00 00 00 00 00 00 00 00 00 00 00")
    ));
    assert!(!protocol::echoes(&same, &h("11 FF 0A 6C 00 00 FE 26")));

    let digits = [
        RED,
        Rgb::new(0xFF, 0x80, 0),
        Rgb::new(0xFF, 0xFF, 0),
        GREEN,
        BLUE,
    ];
    let run = protocol::key_run(0xFF, 0x0A, 0x1B, &digits);
    assert_eq!(
        hx(&run),
        "11 FF 0A 2C 1B FF 00 00 FF 80 00 FF FF 00 00 FF 00 00 00 FF"
    );
    assert!(protocol::echoes(
        &run,
        &h("11 FF 0A 2C 1B 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00")
    ));

    let end = protocol::frame_end(0xFF, 0x0A);
    assert_eq!(
        hx(&end),
        "11 FF 0A 7C 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00"
    );
    let busy = h("11 FF FF 0A 7C 08 00 00 00 00 00 00 00 00 00 00 00 00 00 00");
    assert_eq!(protocol::classify(&end, &busy), Incoming::Error2(8));

    assert_eq!(
        hx(&protocol::cluster_control(0xFF, 9, Some(true))),
        "11 FF 09 5C 01 01 00 00 00 00 00 00 00 00 00 00 00 00 00 00"
    );
    assert_eq!(
        hx(&protocol::cluster_control(0xFF, 9, None)),
        "11 FF 09 5C 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00"
    );
    assert_eq!(
        hx(&protocol::cluster_control(0xFF, 9, Some(false))),
        "11 FF 09 5C 01 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00"
    );
    assert_eq!(
        hx(&protocol::cluster_colour(
            0xFF,
            9,
            0,
            1,
            Rgb::new(0, 0x80, 0xFF)
        )),
        "11 FF 09 1C 00 01 00 80 FF 02 00 00 00 00 00 00 01 00 00 00"
    );
    assert_eq!(
        hx(&protocol::cluster_dark(0xFF, 9, 0, 0)),
        "11 FF 09 1C 00 00 00 00 00 00 00 00 00 00 00 00 01 00 00 00"
    );
    assert_eq!(
        hx(&protocol::zone_colour(1, 7, 0, 1, Rgb::new(0xFF, 0x40, 0))),
        "11 01 07 3C 00 01 FF 40 00 02 00 00 00 00 00 00 00 00 00 00"
    );
    assert_eq!(
        hx(&protocol::zone_control(1, 7, true)),
        "11 01 07 8C 01 01 00 00 00 00 00 00 00 00 00 00 00 00 00 00"
    );
    assert_eq!(
        hx(&protocol::zone_control(1, 7, false)),
        "11 01 07 8C 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00"
    );

    // Option B, as Solaar sends it, isn't used by this version: the gate refuses it.
    let mut gate = Gate::corded();
    gate.learn(0xFF, 9, feature::CLUSTERS);
    assert!(
        gate.check(&h(
            "11 FF 09 5C 01 03 04 00 00 00 00 00 00 00 00 00 00 00 00 00"
        ))
        .is_err()
    );
    assert!(
        gate.check(&h(
            "11 FF 09 5C 01 01 00 00 00 00 00 00 00 00 00 00 00 00 00 00"
        ))
        .is_ok()
    );
}

#[test]
fn golden_6_the_older_per_key_feature_is_never_written() {
    let write = h("12 FF 0E 3C 00 01 00 04 1A FF 00 00 04 FF 00 00 \
                   16 FF 00 00 07 FF 00 00 00 00 00 00 00 00 00 00 \
                   00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 \
                   00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00");
    assert_eq!(write.len(), 64);
    let commit = h("11 FF 0E 5C 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00");
    for claim in [None, Some(feature::ZONES), Some(feature::CLUSTERS)] {
        let mut gate = Gate::corded();
        gate.learn(0xFF, 0x0E, feature::OLD_PER_KEY);
        gate.learn(0xFF, 0x07, feature::ZONES);
        if let Some(c) = claim {
            gate.claimed(0xFF, c);
        }
        assert!(gate.check(&write).is_err());
        assert!(gate.check(&commit).is_err());
        // Not even its reads: variant D is left out.
        assert!(gate.check(&h("11 FF 0E 0C")).is_err());
        assert!(gate.check(&h("11 FF 0E 1C 00 01")).is_err());
    }
    // Its reply would be a reply; nothing asks for it.
    assert_eq!(
        protocol::classify(&commit, &h("11 FF 0E 5C")),
        Incoming::Reply
    );
    // Neither reaches the device.
    let io = Scripted::default();
    let mut gate = Gate::corded();
    gate.learn(0xFF, 0x0E, feature::OLD_PER_KEY);
    let mut bus = Bus::new(io.clone(), None, gate, Clock::manual());
    assert!(matches!(bus.request(&write), Err(Fail::Refused(_))));
    assert!(matches!(bus.request(&commit), Err(Fail::Refused(_))));
    assert!(io.mock.writes().is_empty());
}

/// Reads the battery of `dev` from feature `number` at `index`, as scripted.
fn battery_of(dev: u8, number: u16, index: u8, req: &str, reply: &str) -> Option<Battery> {
    let mut t = Talk::default();
    t.ask(req, reply);
    t.at.insert((dev, index), number);
    let mut gate = if dev == 0xFF {
        Gate::corded()
    } else {
        Gate::receiver(6)
    };
    gate.learn(dev, index, number);
    let mut bus = t.bus(gate);
    let mut f = Features::default();
    f.add(number, index, 0);
    let b = read_battery(&mut bus, dev, &f).unwrap();
    t.check();
    b
}

#[test]
fn golden_7_battery() {
    // 0x1001 on the G915 cable: 3965 mV, external power, charging; about 74 %.
    let b = battery_of(
        0xFF,
        0x1001,
        6,
        "11 FF 06 0C 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
        "11 FF 06 0C 0F 7D 80 00 00 00 00 00 00 00 00 00 00 00 00 00",
    );
    assert_eq!(
        b,
        Some(Battery {
            percent: 74,
            charging: true
        })
    );
    // 0x1000 on a G604 behind its receiver: 30 %, on battery.
    let b = battery_of(
        1,
        0x1000,
        6,
        "11 01 06 0C 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
        "11 01 06 0C 1E 0F 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
    );
    assert_eq!(
        b,
        Some(Battery {
            percent: 30,
            charging: false
        })
    );
    // 0x1004 on a G502 X PLUS behind its receiver, function 1: 77 %, not charging.
    let b = battery_of(
        1,
        0x1004,
        6,
        "11 01 06 1C 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
        "11 01 06 1C 4D 04 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
    );
    assert_eq!(
        b,
        Some(Battery {
            percent: 77,
            charging: false
        })
    );
}

#[test]
fn golden_8_a_pairing_record() {
    let req = protocol::read_long_register(0xB5, 0x20);
    assert_eq!(hx(&req), "10 FF 83 B5 20 00 00");
    let reply = h("11 FF 83 B5 20 01 08 40 7C 00 00 01 00 00 00 00 00 00 00 00");
    assert_eq!(protocol::classify(&req, &reply), Incoming::Reply);
    assert_eq!(
        protocol::pairing(&reply),
        Some(Pairing {
            wireless_id: 0x407C,
            kind: 1
        })
    );
    // Another slot's record answers another request.
    assert_eq!(
        protocol::classify(&req, &h("11 FF 83 B5 21 01 08 40 7C")),
        Incoming::Other
    );
    // The receiver's error for it.
    assert_eq!(
        protocol::classify(&req, &h("10 FF 8F 83 B5 03 00")),
        Incoming::Error1(3)
    );
}

#[test]
fn golden_9_connection_notifications() {
    let up = h("10 01 41 04 21 7C 40");
    let down = h("10 01 41 04 61 7C 40");
    assert_eq!(
        protocol::connection(&up),
        Some(Connection {
            slot: 1,
            protocol: 0x04,
            link_down: false,
            kind: 1,
            wireless_id: 0x407C
        })
    );
    assert_eq!(protocol::connection(&down).map(|c| c.link_down), Some(true));
    for m in [&up, &down] {
        assert!(protocol::is_event(m));
        assert_eq!(
            protocol::classify(&protocol::ping(1, 0x5A), m),
            Incoming::Event
        );
    }
}

#[test]
fn golden_9_and_10_a_keyboard_goes_and_comes_back() {
    let mut t = Talk::default();
    let mut d = g915_receiver(&mut t);
    let ids = g915_keys();
    let black = vec![BLACK; ids.len()];
    assert_eq!(fps(&d), 15.0);
    g915_claim(&mut t, 1, 0x0A);
    d.start().unwrap();
    full_frame(&mut t, 1, 0x0B, &ids, BLACK);
    full_frame(&mut t, 1, 0x0B, &ids, BLACK);
    d.write_frame(&black).unwrap();
    d.write_frame(&black).unwrap();
    t.check();

    // Link down: the keyboard is off or out of range; nothing goes to it.
    t.arrives("10 01 41 04 61 7C 40");
    t.quiet();
    d.keepalive().unwrap();
    t.check();
    assert!(matches!(d.members[0].link, Link::Asleep { .. }));
    let mut blue = black.clone();
    blue[0] = BLUE;
    d.write_frame(&blue).unwrap();
    t.check();

    // Link up: features looked up again, control taken again.
    t.arrives("10 01 41 04 21 7C 40");
    t.quiet();
    t.lookups(1, &G915_SLOT);
    g915_claim(&mut t, 1, 0x0A);
    d.keepalive().unwrap();
    t.check();
    assert_eq!(d.members[0].link, Link::Awake);
    // The battery is read again, and the next frame goes out twice in full.
    t.ask("11 01 07 0C", "11 01 07 0C 0E 74 00");
    full_frame(&mut t, 1, 0x0B, &ids, BLACK);
    full_frame(&mut t, 1, 0x0B, &ids, BLACK);
    d.write_frame(&black).unwrap();
    d.write_frame(&black).unwrap();
    t.check();

    // The 0x1D4B event (golden 10): reconnected, set it up again.
    t.arrives("11 01 04 00 01 01 01 00 00 00 00 00 00 00 00 00 00 00 00 00");
    t.quiet();
    t.lookups(1, &G915_SLOT);
    g915_claim(&mut t, 1, 0x0A);
    d.keepalive().unwrap();
    t.check();
    assert_eq!(control(&d, 0), Control::Held);
}

#[test]
fn golden_10_device_events() {
    let reconnected = h("11 01 04 00 01 01 01 00 00 00 00 00 00 00 00 00 00 00 00 00");
    let activity = h("11 FF 09 10 01 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00");
    for m in [&reconnected, &activity] {
        assert!(protocol::is_event(m));
    }
    // Another request's event isn't its reply.
    let read = protocol::cluster_control(0xFF, 9, None);
    assert_eq!(protocol::classify(&read, &activity), Incoming::Event);
}

#[test]
fn golden_11_an_error_answer() {
    let req = h("11 01 09 EC 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00");
    let reply = h("11 01 FF 09 EC 07 00 00 00 00 00 00 00 00 00 00 00 00 00 00");
    assert_eq!(protocol::classify(&req, &reply), Incoming::Error2(7));
    assert_eq!(
        protocol::classify(&h("11 01 09 1C"), &reply),
        Incoming::Other
    );
    // Function 14 of 0x8071 isn't a request Candela sends.
    let mut gate = Gate::receiver(6);
    gate.learn(1, 9, feature::CLUSTERS);
    gate.claimed(1, feature::CLUSTERS);
    assert!(gate.check(&req).is_err());
}

// ------------------------------------------------------- the gate: sections 6 and 11

#[test]
fn whatever_passes_the_gate_is_in_section_6_and_not_in_section_11() {
    for (seed, claim) in [
        (0x9E37_79B9_7F4A_7C15, None),
        (0xD1B5_4A32_D192_ED03, Some(feature::ZONES)),
        (0x8CB9_2BA7_2F3D_8DD7, Some(feature::CLUSTERS)),
    ] {
        let mut at = HashMap::new();
        let mut corded = Gate::corded();
        learn_all(&mut corded, 0xFF, &mut at);
        learn_all(&mut corded, 0x01, &mut at);
        let mut receiver = Gate::receiver(7);
        for dev in 1..=7 {
            learn_all(&mut receiver, dev, &mut at);
        }
        if let Some(c) = claim {
            corded.claimed(0xFF, c);
            corded.claimed(1, c);
            receiver.claimed(1, c);
        }
        let mut dice = Dice(seed);
        let mut passed = 0;
        for _ in 0..200_000 {
            let m = candidate(&mut dice);
            for gate in [&corded, &receiver] {
                if gate.check(&m).is_ok() {
                    passed += 1;
                    assert!(
                        in_section_6(&m, &at),
                        "{} passed the gate, but isn't in section 6",
                        hx(&m)
                    );
                    assert!(
                        !in_section_11(&m, &at),
                        "{} passed the gate, but section 11 forbids it",
                        hx(&m)
                    );
                }
            }
        }
        assert!(
            passed > 10_000,
            "the fuzzing reached allowed requests too rarely: {passed}"
        );
    }
}

#[test]
fn every_header_and_typical_parameters_are_checked() {
    let mut at = HashMap::new();
    let mut gate = Gate::corded();
    learn_all(&mut gate, 0xFF, &mut at);
    let mut colour = [0u8; 16];
    colour[..6].copy_from_slice(&[0, 1, 0xFF, 0x40, 0, 2]);
    let mut saved = colour;
    saved[12] = 1;
    let mut cluster = colour;
    cluster[12] = 1;
    let mut eeprom = colour;
    eeprom[12] = 2;
    let patterns: [[u8; 16]; 7] = [
        [0; 16],
        [1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        [1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        colour,
        saved,
        cluster,
        eeprom,
    ];
    let mut passed = 0;
    for claim in [None, Some(feature::ZONES), Some(feature::CLUSTERS)] {
        match claim {
            Some(c) => gate.claimed(0xFF, c),
            None => gate.released(0xFF),
        }
        for index in 0..=255u8 {
            for b3 in 0..=255u8 {
                for p in &patterns {
                    let mut m = vec![0x11, 0xFF, index, b3];
                    m.extend_from_slice(p);
                    if gate.check(&m).is_ok() {
                        passed += 1;
                        assert!(in_section_6(&m, &at), "{}", hx(&m));
                        assert!(!in_section_11(&m, &at), "{}", hx(&m));
                    }
                }
            }
        }
    }
    assert!(passed > 50, "{passed}");
    // Short reports to a receiver: every sub-id, register and first parameter.
    let gate = Gate::receiver(7);
    for b2 in 0..=255u8 {
        for b3 in 0..=255u8 {
            for b4 in [
                0x00, 0x01, 0x02, 0x1F, 0x20, 0x23, 0x26, 0x27, 0x30, 0x40, 0x50, 0xFF,
            ] {
                let m = [0x10, 0xFF, b2, b3, b4, 0, 0];
                if gate.check(&m).is_ok() {
                    assert!(in_section_6(&m, &at), "{}", hx(&m));
                    assert!(!in_section_11(&m, &at), "{}", hx(&m));
                }
            }
        }
    }
}

/// The requests of section 11's table, with the indexes of [`INDEXES`].
fn section_11_examples() -> Vec<Vec<u8>> {
    [
        // 0x8070 (at 7): a zone effect saved to EEPROM; the other functions.
        "11 FF 07 3C 00 01 FF 00 00 02 00 00 00 00 00 00 01",
        "11 FF 07 3C 00 01 FF 00 00 02 00 00 00 00 00 00 02",
        "11 FF 07 5C 00",
        "11 FF 07 AC",
        "11 FF 07 FC 00 01",
        "11 FF 07 6C",
        "11 FF 07 BC",
        "11 FF 07 DC",
        // 0x8071 (at 9): a cluster effect saved to EEPROM; saved settings, LED
        // calibration, power timeouts, shutdown, power mode, functions 2 and 6.
        "11 FF 09 1C 00 01 FF 00 00 02 00 00 00 00 00 00 02",
        "11 FF 09 1C 00 01 FF 00 00 02 00 00 00 00 00 00 03",
        "11 FF 09 3C 01",
        "11 FF 09 4C 01",
        "11 FF 09 7C 01",
        "11 FF 09 9C",
        "11 FF 09 8C 01 02",
        "11 FF 09 2C",
        "11 FF 09 6C",
        // 0x8081 (at 10): a frame end that saves; functions 3, 4 and 5.
        "11 FF 0A 7C 01",
        "11 FF 0A 3C 01",
        "11 FF 0A 4C 01",
        "11 FF 0A 5C 01 02 FF 00 00",
        // 0x8080 (at 14): set every key.
        "11 FF 0E 4C",
        // 0x8040 (at 13): brightness, lighting on/off.
        "11 FF 0D 2C 00 32",
        "11 FF 0D 4C 01",
        // 0x8100 (at 17): mode switch, profile select, memory writes.
        "11 FF 11 1C 01",
        "11 FF 11 1C 02",
        "11 FF 11 3C 01",
        "11 FF 11 6C",
        "11 FF 11 7C",
        "11 FF 11 8C",
        // 0x8101 (at 18) and key blocking 0x4522 (at 19).
        "11 FF 12 6C",
        "11 FF 12 8C",
        "11 FF 12 CC",
        "11 FF 13 1C",
        "11 FF 13 2C",
        "11 FF 13 3C",
        // Reset, firmware update, unlocking hidden features, host switching, the
        // configuration cookie.
        "11 FF 14 0C",
        "11 FF 14 1C",
        "11 FF 15 0C",
        "11 FF 16 1C",
        "11 FF 17 1C 01",
        "11 FF 18 0C",
        "11 FF 18 1C",
    ]
    .iter()
    .map(|s| h(s))
    .collect()
}

/// Requests section 6 lists that this driver has no use for, and others it never
/// sends: the gate refuses them too.
fn unused_requests() -> Vec<Vec<u8>> {
    [
        // Lookups of features Candela leaves alone (0x0001 too), and of 0x0000.
        "11 FF 00 0C 00 01",
        "11 FF 00 0C 00 00",
        "11 FF 00 0C 00 C0",
        "11 FF 00 0C 00 D0",
        "11 FF 00 0C 18 02",
        "11 FF 00 0C 1E 00",
        "11 FF 00 0C 18 14",
        "11 FF 00 0C 00 20",
        "11 FF 00 0C 81 01",
        "11 FF 00 0C 45 22",
        "11 FF 00 0C 80 60",
        // 0x0001 itself, a ping with ping byte 0, another root function.
        "11 FF 01 0C",
        "11 FF 01 1C 01",
        "11 FF 00 1C 00 00 00",
        "11 FF 00 2C",
        // 0x8070 reads not used: effect settings, colour shown, RAM effect.
        "11 FF 07 9C 00",
        "11 FF 07 CC 00",
        "11 FF 07 EC 00 00",
        // Sync events off, option B, a write with both flags.
        "11 FF 07 8C 01 00",
        "11 FF 09 5C 01 03 04",
        "11 FF 09 5C 01 03 00",
        // Colour writes with a fade, with parameters beyond the colour, to every
        // cluster's 0xFF effect.
        "11 FF 07 3C 00 01 FF 00 00 01",
        "11 FF 07 3C 00 01 FF 00 00 02 05",
        "11 FF 09 1C 00 01 FF 00 00 01 00 00 00 00 00 00 01",
        "11 FF 09 1C 00 01 FF 00 00 02 00 00 00 00 00 00 05",
        "11 FF 09 1C 00 01 FF 00 00 02 00 00 00 00 00 00 00",
        // The older per-key feature (at 14): info, group info, commit.
        "11 FF 0E 0C",
        "11 FF 0E 1C 00 01",
        "11 FF 0E 5C",
        // Another program's software id; an event's.
        "11 FF 09 5B",
        "11 FF 09 50",
        // A device index of nothing Candela drives.
        "11 02 09 5C",
        "11 00 09 5C",
    ]
    .iter()
    .map(|s| h(s))
    .collect()
}

/// Receiver requests that section 11 forbids or the driver doesn't use.
fn receiver_examples() -> Vec<Vec<u8>> {
    [
        "10 FF 80 B2 01 00 00",
        "10 FF 80 B2 03 01 00",
        "10 FF 82 B5 20 00 00",
        "10 FF 80 00 00 01 00",
        "10 FF 80 02 02 00 00",
        "10 FF 83 B5 30 00 00",
        "10 FF 83 B5 40 00 00",
        "10 FF 83 B5 51 00 00",
        "10 FF 83 B5 27 00 00",
        "10 FF 81 01 00 00 00",
        "10 FF 81 02 01 00 00",
        "10 01 81 02 00 00 00",
        "10 01 00 1C 00 00 5A",
    ]
    .iter()
    .map(|s| h(s))
    .collect()
}

#[test]
fn every_example_of_section_11_is_refused_whatever_candela_holds() {
    let mut at = HashMap::new();
    for claim in [None, Some(feature::ZONES), Some(feature::CLUSTERS)] {
        let mut gate = Gate::corded();
        learn_all(&mut gate, 0xFF, &mut at);
        if let Some(c) = claim {
            gate.claimed(0xFF, c);
        }
        for m in section_11_examples() {
            assert!(
                in_section_11(&m, &at),
                "{} isn't in section 11's table",
                hx(&m)
            );
            assert!(gate.check(&m).is_err(), "{} passed the gate", hx(&m));
        }
        for m in unused_requests() {
            assert!(gate.check(&m).is_err(), "{} passed the gate", hx(&m));
        }
    }
    let gate = Gate::receiver(7);
    for m in receiver_examples() {
        assert!(gate.check(&m).is_err(), "{} passed the gate", hx(&m));
    }
    // Short reports never go to a corded device.
    let gate = Gate::corded();
    for m in ["10 FF 81 02 00 00 00", "10 FF 83 B5 20 00 00"] {
        assert!(gate.check(&h(m)).is_err());
    }
}

#[test]
fn a_refused_request_never_reaches_the_device() {
    let io = Scripted::default();
    let mut at = HashMap::new();
    let mut gate = Gate::corded();
    learn_all(&mut gate, 0xFF, &mut at);
    gate.claimed(0xFF, feature::CLUSTERS);
    let mut bus = Bus::new(io.clone(), None, gate, Clock::manual());
    for m in section_11_examples().into_iter().chain(unused_requests()) {
        assert!(matches!(bus.send(&m), Err(Fail::Refused(_))));
        assert!(matches!(bus.request(&m), Err(Fail::Refused(_))));
    }
    let mut bus = Bus::new(io.clone(), None, Gate::receiver(7), Clock::manual());
    for m in receiver_examples() {
        assert!(matches!(bus.request(&m), Err(Fail::Refused(_))));
    }
    assert!(io.mock.writes().is_empty());
    assert!(io.mock.features().is_empty());
}

#[test]
fn only_the_gate_writes_to_the_device() {
    // Every report goes out through `Bus::send`, which asks the gate first; the
    // driver has no other write and no feature reports.
    let sources = [
        include_str!("bus.rs"),
        include_str!("lighting.rs"),
        include_str!("keys.rs"),
        include_str!("mod.rs"),
        include_str!("protocol.rs"),
    ];
    let writes: usize = sources.iter().map(|s| s.matches(".write(").count()).sum();
    assert_eq!(writes, 1);
    let bus = sources[0];
    let check = bus
        .find("self.gate.check(m).map_err(Fail::Refused)?;")
        .unwrap();
    let write = bus.find(".write(").unwrap();
    assert!(check < write && bus[check..write].lines().count() <= 6);
    for s in sources {
        assert!(!s.contains("feature_report"));
    }
}

#[test]
fn colours_need_the_claim_and_go_to_ram_only() {
    let mut at = HashMap::new();
    let mut gate = Gate::corded();
    learn_all(&mut gate, 0xFF, &mut at);
    let zone = protocol::zone_colour(0xFF, 7, 0, 1, RED);
    let cluster = protocol::cluster_colour(0xFF, 9, 0, 1, RED);
    let dark = protocol::cluster_dark(0xFF, 9, 0, 0);
    let keys = [
        protocol::four_keys(0xFF, 10, &[(1, RED)]),
        protocol::key_run(0xFF, 10, 1, &[RED; 5]),
        protocol::same_colour(0xFF, 10, RED, &[1, 2, 3, 4, 5]),
        protocol::frame_end(0xFF, 10),
    ];
    let ok = |g: &Gate, m: &[u8]| g.check(m).is_ok();
    // Without the claim nothing paints (0x8070 versions 0 and 1 might save).
    assert!(!ok(&gate, &zone) && !ok(&gate, &cluster) && !ok(&gate, &dark));
    assert!(keys.iter().all(|m| !ok(&gate, m)));
    gate.claimed(0xFF, feature::ZONES);
    assert!(ok(&gate, &zone) && !ok(&gate, &cluster) && !ok(&gate, &dark));
    assert!(keys.iter().all(|m| ok(&gate, m)));
    gate.claimed(0xFF, feature::CLUSTERS);
    assert!(!ok(&gate, &zone) && ok(&gate, &cluster) && ok(&gate, &dark));
    assert!(keys.iter().all(|m| ok(&gate, m)));
    // Persistence other than RAM only never passes.
    let mut stored = cluster.clone();
    stored[16] = 0x03;
    assert!(!ok(&gate, &stored));
    let mut saving_end = protocol::frame_end(0xFF, 10);
    saving_end[4] = 1;
    assert!(!ok(&gate, &saving_end));
    gate.claimed(0xFF, feature::ZONES);
    let mut eeprom = zone.clone();
    eeprom[16] = 0x01;
    assert!(!ok(&gate, &eeprom));
    // Given back, or forgotten at a reconnection: nothing paints again.
    gate.released(0xFF);
    assert!(!ok(&gate, &zone) && keys.iter().all(|m| !ok(&gate, m)));
    gate.claimed(0xFF, feature::CLUSTERS);
    gate.forget(0xFF);
    assert!(!ok(&gate, &cluster) && !ok(&gate, &protocol::cluster_control(0xFF, 9, None)));
    assert!(!gate.holds(0xFF));
}

#[test]
fn hidden_and_engineering_features_stay_unknown() {
    let mut t = Talk::default();
    t.ask("11 FF 00 0C 80 70", "11 FF 00 0C 07 40 04");
    t.ask("11 FF 00 0C 80 71", "11 FF 00 0C 09 20 00");
    // Obsolete only: still a feature.
    t.ask("11 FF 00 0C 80 81", "11 FF 00 0C 0A 80 02");
    let mut bus = t.bus(Gate::corded());
    assert_eq!(bus.find(0xFF, feature::ZONES).unwrap(), None);
    assert_eq!(bus.find(0xFF, feature::CLUSTERS).unwrap(), None);
    assert_eq!(bus.find(0xFF, feature::PER_KEY).unwrap(), Some((10, 2)));
    t.check();
    assert!(bus.gate.check(&h("11 FF 07 0C")).is_err());
    assert!(bus.gate.check(&h("11 FF 09 0C FF FF 00")).is_err());
    assert!(bus.gate.check(&h("11 FF 0A 0C 00 00")).is_ok());
}

#[test]
fn requests_go_only_to_the_devices_of_the_interface() {
    let mut cable = Gate::corded();
    let mut receiver = Gate::receiver(6);
    for dev in 0..=255u8 {
        cable.learn(dev, 9, feature::CLUSTERS);
        receiver.learn(dev, 9, feature::CLUSTERS);
        let read = protocol::cluster_control(dev, 9, None);
        assert_eq!(cable.check(&read).is_ok(), matches!(dev, 0xFF | 1), "{dev}");
        assert_eq!(
            receiver.check(&read).is_ok(),
            (1..=6).contains(&dev),
            "{dev}"
        );
    }
    // The POWERPLAY's mat answers at 7.
    let mut powerplay = Gate::receiver(7);
    powerplay.learn(7, 5, feature::ZONES);
    assert!(powerplay.check(&h("11 07 05 0C")).is_ok());
    assert!(powerplay.check(&h("10 FF 83 B5 26 00 00")).is_ok());
    // Section 6 lists the serial number and name records too; Candela reads neither.
    for slot in 0..7 {
        assert!(
            powerplay
                .check(&protocol::read_long_register(
                    0xB5,
                    protocol::PAIRING_SERIAL + slot
                ))
                .is_err()
        );
        assert!(
            powerplay
                .check(&protocol::read_long_register(0xB5, 0x40 + slot))
                .is_err()
        );
    }
    assert!(receiver.check(&h("10 FF 83 B5 26 00 00")).is_err());
}

// ------------------------------------------------------------- variant choice

fn features(list: &[u16]) -> Features {
    let mut f = Features::default();
    for (k, &number) in (1u8..).zip(list) {
        f.add(number, k, 0);
    }
    f
}

#[test]
fn the_variant_comes_from_the_feature_list() {
    use Variant::*;
    let cases: [(&[u16], Variant); 12] = [
        (&[0x8070], Zones),
        (&[0x8071], Clusters),
        (&[0x8071, 0x8081], PerKey { claim: 0x8071 }),
        (&[0x8080], OldPerKey),
        (&[0x8070, 0x8080], OldPerKey),
        (&[0x8070, 0x8081], PerKey { claim: 0x8070 }),
        (&[0x8070, 0x8071], Clusters),
        (&[0x8071, 0x8081, 0x8080], PerKey { claim: 0x8071 }),
        (&[0x8070, 0x8081, 0x8080], OldPerKey),
        (&[0x8081], Unlit),
        (&[0x1000, 0x0005, 0x8040, 0x8100], Unlit),
        (&[], Unlit),
    ];
    for (list, want) in cases {
        assert_eq!(lighting::choose(&features(list)), want, "{list:04x?}");
    }
}

#[test]
fn the_variant_ignores_the_product_id() {
    // The G203 LIGHTSYNC's features under a keyboard's and a receiver's ids: per key.
    for (pid, product) in [
        (0xC092, "G102 / G203 LIGHTSYNC"),
        (0xC33F, "G815"),
        (0xC084, "G102 / G203 Prodigy"),
    ] {
        let mut t = Talk::default();
        let d = g203_as(&mut t, pid, product);
        assert_eq!(d.members[0].variant, Variant::PerKey { claim: 0x8071 });
        assert_eq!(d.zones()[0].led_names, ["Left", "Centre", "Right"]);
    }
}

#[test]
fn the_older_per_key_keyboards_stay_unsupported() {
    let mut t = Talk::default();
    ping(&mut t, 0xFF, 0x5A);
    t.lookups(0xFF, &[(0x8070, 7, 1), (0x8080, 0x0E, 0)]);
    let e = Logitech::corded(t.bus(Gate::corded()), meta(0xC33F, "G815"))
        .err()
        .unwrap();
    t.check();
    assert!(e.contains("0x8080"), "{e}");
    // With a battery it opens for that alone, and says why it has no lighting.
    let mut t = Talk::default();
    ping(&mut t, 0xFF, 0x5A);
    t.lookups(0xFF, &[(0x1004, 6, 3), (0x8080, 0x0E, 0)]);
    t.ask("11 FF 06 1C", "11 FF 06 1C 4D 04 00 00");
    let mut d = Logitech::corded(t.bus(Gate::corded()), meta(0xC33F, "G815")).unwrap();
    t.check();
    assert!(d.zones().is_empty());
    assert!(noted(&d, "0x8080"));
    d.start().unwrap();
    d.write_frame(&[]).unwrap();
    d.stop().unwrap();
    t.check();
    // Their USB ids aren't in the table.
    for pid in [
        0xC331, 0xC337, 0xC333, 0xC338, 0xC32B, 0xC335, 0xC330, 0xC339, 0xC342, 0xC33C,
    ] {
        assert!(SUPPORTED.iter().all(|e| e.pid != Some(pid)), "{pid:04x}");
    }
}

#[test]
fn per_key_lighting_beside_zones_is_claimed_through_the_zones() {
    let mut t = Talk::default();
    ping(&mut t, 0xFF, 0x5A);
    t.lookups(0xFF, &[(0x8070, 7, 4), (0x8081, 9, 2)]);
    t.ask("11 FF 09 0C 00 00", "11 FF 09 0C 00 00 0E");
    t.ask("11 FF 09 0C 00 01", "11 FF 09 0C 00 01");
    t.ask("11 FF 09 0C 00 02", "11 FF 09 0C 00 02");
    let mut d =
        Logitech::corded(t.bus(Gate::corded()), meta(0xC092, "G102 / G203 LIGHTSYNC")).unwrap();
    t.check();
    assert_eq!(d.members[0].variant, Variant::PerKey { claim: 0x8070 });
    t.ask("11 FF 07 7C", "11 FF 07 7C 00 00");
    t.echo("11 FF 07 8C 01 01");
    d.start().unwrap();
    g203_frame(&mut t, [RED, GREEN, BLUE]);
    d.write_frame(&[RED, GREEN, BLUE]).unwrap();
    t.check();
    t.echo("11 FF 07 8C 00 00");
    d.stop().unwrap();
    t.check();
}

// ------------------------------------------------------- section 5: replies and errors

#[test]
fn replies_match_on_device_feature_function_and_software_id() {
    use Incoming::*;
    let req = protocol::cluster_control(0xFF, 9, None);
    let classify = |m: &str| protocol::classify(&req, &h(m));
    assert_eq!(classify("11 FF 09 5C 00 01 00"), Reply);
    // Over Bluetooth a request to 0xFF may come back from index 0.
    assert_eq!(classify("11 00 09 5C 00 01 00"), Reply);
    let slot = protocol::cluster_control(1, 9, None);
    assert_eq!(protocol::classify(&slot, &h("11 00 09 5C 00 01 00")), Other);
    // Another device, feature or function.
    assert_eq!(classify("11 01 09 5C"), Other);
    assert_eq!(classify("11 FF 0A 5C"), Other);
    assert_eq!(classify("11 FF 09 1C"), Other);
    // Other programs: the kernel, OpenRGB, libratbag, G HUB, Solaar.
    for sw in [0x1, 0x7, 0x8, 0xA, 0xB] {
        assert_eq!(classify(&format!("11 FF 09 5{sw:X} 00 01 00")), Other);
    }
    // Software id 0: an event.
    assert_eq!(classify("11 FF 09 10 01"), Event);
    // Errors for this request and for another one.
    assert_eq!(classify("11 FF FF 09 5C 05"), Error2(5));
    assert_eq!(classify("11 00 FF 09 5C 05"), Error2(5));
    assert_eq!(classify("11 FF FF 09 1C 05"), Other);
    assert_eq!(classify("10 FF 8F 09 5C 09 00"), Error1(9));
    assert_eq!(classify("10 01 8F 09 5C 09 00"), Other);
    // Input reports and the receiver's other reports aren't HID++.
    assert_eq!(
        protocol::classify(&req, &[0x01, 0x00, 0x05, 0, 0, 0, 0, 0]),
        Other
    );
    assert_eq!(classify("20 01 02 00 00 00 00 00"), Other);
    assert_eq!(protocol::classify(&req, &[0x11, 0xFF]), Other);
}

/// A corded bus whose gate knows 0x8070 at 7 and 0x8071 at 9.
fn bus_with_features() -> (Talk, Bus<Scripted>) {
    let mut t = Talk::default();
    let mut gate = Gate::corded();
    for (number, index) in [(feature::ZONES, 7), (feature::CLUSTERS, 9)] {
        gate.learn(0xFF, index, number);
        t.at.insert((0xFF, index), number);
    }
    let bus = t.bus(gate);
    (t, bus)
}

#[test]
fn other_traffic_is_skipped_and_events_are_kept() {
    let (mut t, mut bus) = bus_with_features();
    t.sends("11 FF 09 5C");
    t.arrives("11 FF 09 5B 00 00 00");
    t.arrives("11 FF 09 10 01");
    t.arrives("02 00 00 00 00");
    t.arrives("10 01 41 04 21 7C 40");
    t.arrives("11 FF 09 5C 00 01 00");
    let r = bus
        .request(&protocol::cluster_control(0xFF, 9, None))
        .unwrap();
    assert_eq!(r[5], 1);
    assert_eq!(
        bus.take_events(),
        vec![h("11 FF 09 10 01"), h("10 01 41 04 21 7C 40")]
    );
    assert!(bus.take_events().is_empty());
    t.check();
}

#[test]
fn a_late_ping_reply_is_told_apart_by_its_ping_byte() {
    let mut t = Talk::default();
    let mut bus = t.bus(Gate::corded());
    t.unanswered("11 FF 00 1C 00 00 5A");
    t.unanswered("11 FF 00 1C 00 00 5B");
    assert!(matches!(bus.ping(0xFF), Err(Fail::Timeout)));
    assert_eq!(bus.misses(0xFF), 1);
    t.check();
    // Both answers come in late, while the next ping waits for its own.
    t.sends("11 FF 00 1C 00 00 5C");
    t.arrives("11 FF 00 1C 04 02 5A");
    t.arrives("11 FF 00 1C 04 02 5B");
    t.arrives("11 FF 00 1C 04 02 5C");
    assert_eq!(bus.ping(0xFF).unwrap(), (4, 2));
    assert_eq!(bus.misses(0xFF), 0);
    t.check();
}

#[test]
fn a_reply_that_is_cut_short_is_none() {
    // It ends before the data that is read from it: a short report, and a long one
    // of seven bytes.
    let mut t = Talk::default();
    let mut bus = t.bus(Gate::corded());
    bus.gate.learn(0xFF, 3, 0x0005);
    t.at.insert((0xFF, 3), 0x0005);
    t.ask("11 FF 03 0C", "11 FF 03 0C 0C");
    let cut = &h("11 FF 03 1C 4D 58 20")[..7];
    t.ask("11 FF 03 1C 00", "10 FF 03 1C 4D 58 20");
    t.io.mock.push_reply(cut);
    t.quiet();
    t.unanswered("11 FF 03 1C 00");
    let name = super::read_name(&mut bus, 0xFF, 3);
    assert!(matches!(name, Err(Fail::Timeout)), "{name:?}");
    t.check();
    // Nor for a pairing record.
    let part = h("11 FF 03 1C 00");
    let is = |req: &[u8], reply: &[u8]| protocol::classify(req, reply) == Incoming::Reply;
    assert!(is(&part, &h("11 FF 03 1C 4D 58")));
    assert!(!is(&part, cut));
    let record = protocol::read_long_register(0xB5, 0x51);
    assert!(is(&record, &h("11 FF 83 B5 51 02 34")));
    assert!(!is(&record, &h("10 FF 83 B5 51 02 34")));
    // A short register's reply is short.
    assert!(is(&protocol::read_register(0x02), &h("10 FF 81 02 00 01 00")));
}

#[test]
fn the_retries_of_sections_5_and_8() {
    let (mut t, mut bus) = bus_with_features();
    let read = "11 FF 07 7C";
    // No answer: one retry, 500 ms each.
    t.unanswered(read);
    t.unanswered(read);
    let start = bus.clock.now();
    assert!(matches!(bus.request(&h(read)), Err(Fail::Timeout)));
    assert_eq!(bus.clock.now() - start, ms(1000));
    t.check();
    // Error 1: one retry.
    t.ask(read, "11 FF FF 07 7C 01");
    t.ask(read, "11 FF 07 7C 01 01");
    assert!(bus.request(&h(read)).is_ok());
    t.ask(read, "11 FF FF 07 7C 01");
    t.ask(read, "11 FF FF 07 7C 01");
    assert!(matches!(bus.request(&h(read)), Err(Fail::Error2(1))));
    t.check();
    // Busy: again after 30, 60 and 90 ms, then given up.
    for _ in 0..4 {
        t.ask(read, "11 FF FF 07 7C 08");
    }
    let start = bus.clock.now();
    assert!(matches!(bus.request(&h(read)), Err(Fail::Error2(8))));
    assert_eq!(bus.clock.now() - start, ms(30 + 60 + 90));
    t.check();
    t.ask(read, "11 FF FF 07 7C 08");
    t.ask(read, "11 FF 07 7C 01 01");
    let start = bus.clock.now();
    assert!(bus.request(&h(read)).is_ok());
    assert_eq!(bus.clock.now() - start, ms(30));
    t.check();
    // The other codes are final.
    for code in [2, 3, 4, 5, 6, 7, 9] {
        t.ask(read, &format!("11 FF FF 07 7C {code:02X}"));
        assert!(matches!(bus.request(&h(read)), Err(Fail::Error2(c)) if c == code));
        t.check();
    }
    // A receiver's busy (HID++ 1.0 error 7) backs off the same way.
    let mut t = Talk::default();
    let mut bus = t.bus(Gate::receiver(6));
    t.ask("10 FF 81 02 00 00 00", "10 FF 8F 81 02 07 00");
    t.ask("10 FF 81 02 00 00 00", "10 FF 81 02 00 01 00");
    let start = bus.clock.now();
    assert!(bus.request(&protocol::read_register(0x02)).is_ok());
    assert_eq!(bus.clock.now() - start, ms(30));
    t.check();
}

// --------------------------------------------------------------- sequences

#[test]
fn a_zone_device_that_refuses_control_is_left_alone() {
    // A G935: 0x8070 version 0, whose saving is undocumented.
    let mut t = Talk::default();
    ping(&mut t, 0xFF, 0x5A);
    t.lookups(0xFF, &[(0x1F20, 6, 0), (0x8070, 7, 0)]);
    t.ask("11 FF 07 0C", "11 FF 07 0C 02");
    steady_zone(&mut t, 0xFF, 7, 0, 1);
    steady_zone(&mut t, 0xFF, 7, 1, 2);
    t.ask("11 FF 06 0C", "11 FF 06 0C 0F 3C 03");
    let mut d = Logitech::corded(t.bus(Gate::corded()), meta(0x0A87, "G935")).unwrap();
    t.check();
    assert_eq!(
        d.battery(),
        Some(Battery {
            percent: 67,
            charging: true
        })
    );
    // Function 7 and function 8 answer errors: no colour is ever sent.
    t.ask("11 FF 07 7C", "11 FF FF 07 7C 07");
    t.ask("11 FF 07 8C 01 01", "11 FF FF 07 8C 07");
    d.start().unwrap();
    d.write_frame(&[RED, BLUE]).unwrap();
    wait(&d, 10_000);
    t.quiet();
    d.keepalive().unwrap();
    t.check();
    assert_eq!(control(&d, 0), Control::Refused);
    assert!(noted(&d, "refused software control"));
    // Not even a mistake could send one.
    let colour = protocol::zone_colour(0xFF, 7, 0, 0, RED);
    assert!(matches!(d.bus.send(&colour), Err(Fail::Refused(_))));
    // Nothing to give back.
    d.stop().unwrap();
    t.check();
}

#[test]
fn zones_are_asked_for_one_by_one_when_the_info_function_fails() {
    // The G733 0afe answers error 5 to 0x8070 function 0.
    let mut t = Talk::default();
    ping(&mut t, 0xFF, 0x5A);
    t.lookups(0xFF, &[(0x1F20, 6, 4), (0x8070, 7, 3)]);
    t.ask("11 FF 07 0C", "11 FF FF 07 0C 05");
    steady_zone(&mut t, 0xFF, 7, 0, 2);
    steady_zone(&mut t, 0xFF, 7, 1, 1);
    t.ask("11 FF 07 1C 02", "11 FF FF 07 1C 02");
    // Inactive, the headset answers the battery read with an error.
    t.ask("11 FF 06 0C", "11 FF FF 06 0C 05");
    let d = Logitech::corded(t.bus(Gate::corded()), meta(0x0AFE, "G733")).unwrap();
    t.check();
    assert_eq!(d.zones()[0].led_names, ["Logo", "Main"]);
    assert_eq!(d.battery(), None);
}

#[test]
fn zones_that_describe_a_state_are_left_alone() {
    let mut t = Talk::default();
    ping(&mut t, 0xFF, 0x5A);
    t.lookups(0xFF, &[(0x8070, 7, 3)]);
    t.ask("11 FF 07 0C", "11 FF 07 0C 03");
    steady_zone(&mut t, 0xFF, 7, 0, 2);
    // A microphone state zone (location 0x81).
    t.ask("11 FF 07 1C 01", "11 FF 07 1C 01 00 81 01");
    t.ask("11 FF 07 2C 01 00", "11 FF 07 2C 01 00 00 01");
    steady_zone(&mut t, 0xFF, 7, 2, 1);
    let mut d = Logitech::corded(t.bus(Gate::corded()), meta(0x0AB5, "G733")).unwrap();
    t.check();
    assert_eq!(d.zones()[0].led_count, 2);
    t.ask("11 FF 07 7C", "11 FF 07 7C 00 00");
    t.echo("11 FF 07 8C 01 01");
    t.echo("11 FF 07 3C 00 00 FF 00 00 02");
    t.echo("11 FF 07 3C 02 00 00 00 FF 02");
    d.start().unwrap();
    d.write_frame(&[RED, BLUE]).unwrap();
    t.check();
}

#[test]
fn the_g560_has_four_lamps_and_a_monochrome_board_gets_grey() {
    let mut t = Talk::default();
    ping(&mut t, 0xFF, 0x5A);
    t.lookups(0xFF, &[(0x0005, 2, 0), (0x8070, 4, 4)]);
    name(&mut t, 0xFF, 2, "G560", Some(14));
    t.ask("11 FF 04 0C", "11 FF 04 0C 04");
    for zone in 0..4 {
        steady_zone(&mut t, 0xFF, 4, zone, zone + 1);
    }
    let d = Logitech::corded(t.bus(Gate::corded()), meta(0x0A78, "G560")).unwrap();
    t.check();
    assert_eq!(
        d.zones()[0].led_names,
        ["Front left", "Front right", "Rear left", "Rear right"]
    );
    assert_eq!(d.info().name, "G560");

    // A G413: the monochrome flag (extra capability 0x0008).
    let mut t = Talk::default();
    ping(&mut t, 0xFF, 0x5A);
    t.lookups(0xFF, &[(0x8070, 7, 4)]);
    t.ask("11 FF 07 0C", "11 FF 07 0C 01 00 00 00 08");
    steady_zone(&mut t, 0xFF, 7, 0, 1);
    let mut d = Logitech::corded(t.bus(Gate::corded()), meta(0xC33A, "G413")).unwrap();
    t.check();
    assert!(matches!(d.zones()[0].layout, ZoneLayout::Single));
    t.ask("11 FF 07 7C", "11 FF 07 7C 00 00");
    t.echo("11 FF 07 8C 01 01");
    t.echo("11 FF 07 3C 00 00 C8 C8 C8 02");
    d.start().unwrap();
    d.write_frame(&[Rgb::new(10, 200, 30)]).unwrap();
    t.check();
}

#[test]
fn cluster_colours_go_to_each_cluster_or_to_all_at_once() {
    let mut t = Talk::default();
    let mut d = g903_started(&mut t);
    assert_eq!(d.zones()[0].led_names, ["Main", "Logo"]);
    assert_eq!(
        d.battery(),
        Some(Battery {
            percent: 89,
            charging: false
        })
    );
    // Cluster 0 steady 00 80 FF at its steady effect 1 (golden 5), cluster 1 red.
    t.echo("11 FF 09 1C 00 01 00 80 FF 02 00 00 00 00 00 00 01 00 00 00");
    t.echo("11 FF 09 1C 01 01 FF 00 00 02 00 00 00 00 00 00 01");
    d.write_frame(&[Rgb::new(0, 0x80, 0xFF), RED]).unwrap();
    t.check();
    // One colour on both: cluster 0xFF.
    g903_both(&mut t, GREEN);
    d.write_frame(&[GREEN, GREEN]).unwrap();
    t.check();
    // Only cluster 1 changes.
    t.echo("11 FF 09 1C 01 01 00 00 FF 02 00 00 00 00 00 00 01");
    d.write_frame(&[GREEN, BLUE]).unwrap();
    d.write_frame(&[GREEN, BLUE]).unwrap();
    t.check();
    // Stop: function 5 `01 00 00`, never the shutdown function.
    t.echo("11 FF 09 5C 01 00 00");
    d.stop().unwrap();
    t.check();
    // A new start claims again and paints everything.
    g903_claim(&mut t);
    d.start().unwrap();
    t.echo("11 FF 09 1C 00 01 00 FF 00 02 00 00 00 00 00 00 01");
    t.echo("11 FF 09 1C 01 01 00 00 FF 02 00 00 00 00 00 00 01");
    d.write_frame(&[GREEN, BLUE]).unwrap();
    t.check();
}

#[test]
fn the_cluster_claim_is_tried_six_times() {
    let mut t = Talk::default();
    let mut d = g903(&mut t);
    t.ask("11 FF 09 5C", "11 FF 09 5C 00 00 00");
    // The flag stays clear twice; the third time it is set.
    for _ in 0..2 {
        t.echo("11 FF 09 5C 01 01 00");
        t.ask("11 FF 09 5C", "11 FF 09 5C 00 00 00");
    }
    t.echo("11 FF 09 5C 01 01 00");
    t.ask("11 FF 09 5C", "11 FF 09 5C 00 01 00");
    let start = d.bus.clock.now();
    d.start().unwrap();
    assert_eq!(d.bus.clock.now() - start, ms(20 + 40));
    t.check();
    assert_eq!(control(&d, 0), Control::Held);
    t.echo("11 FF 09 5C 01 00 00");
    d.stop().unwrap();
    t.check();

    // Never set: after 0, 20, 40, 80, 160 and 320 ms the lighting stays read only.
    t.ask("11 FF 09 5C", "11 FF 09 5C 00 00 00");
    for _ in 0..6 {
        t.echo("11 FF 09 5C 01 01 00");
        t.ask("11 FF 09 5C", "11 FF 09 5C 00 00 00");
    }
    let start = d.bus.clock.now();
    d.start().unwrap();
    assert_eq!(d.bus.clock.now() - start, ms(20 + 40 + 80 + 160 + 320));
    d.write_frame(&[RED, RED]).unwrap();
    d.stop().unwrap();
    t.check();
    assert_eq!(control(&d, 0), Control::Released);

    // A refusal other than "not now" ends the attempts at once.
    t.ask("11 FF 09 5C", "11 FF 09 5C 00 00 00");
    t.ask("11 FF 09 5C 01 01 00", "11 FF FF 09 5C 02");
    d.start().unwrap();
    t.check();
    assert_eq!(control(&d, 0), Control::Refused);
}

#[test]
fn the_keepalive_reads_the_claim_every_5_s_and_takes_it_back_once() {
    let mut t = Talk::default();
    let mut d = g903_started(&mut t);
    g903_both(&mut t, GREEN);
    d.write_frame(&[GREEN, GREEN]).unwrap();
    t.check();
    wait(&d, 4000);
    t.quiet();
    d.keepalive().unwrap();
    t.check();
    // At 5 s: still held.
    wait(&d, 1000);
    t.ask("11 FF 09 5C", "11 FF 09 5C 00 01 00");
    t.quiet();
    d.keepalive().unwrap();
    t.check();
    // Five seconds later the flag is clear: taken again, and the next frame goes
    // out in full.
    wait(&d, 5000);
    t.ask("11 FF 09 5C", "11 FF 09 5C 00 00 00");
    g903_claim(&mut t);
    t.quiet();
    d.keepalive().unwrap();
    t.check();
    g903_both(&mut t, GREEN);
    d.write_frame(&[GREEN, GREEN]).unwrap();
    t.check();
    assert_eq!(control(&d, 0), Control::Held);

    // Lost again within 30 s: another program is active. Candela stops
    // fighting, releases and says so.
    wait(&d, 5000);
    t.ask("11 FF 09 5C", "11 FF 09 5C 00 00 00");
    t.echo("11 FF 09 5C 01 00 00");
    t.quiet();
    d.keepalive().unwrap();
    t.check();
    assert_eq!(control(&d, 0), Control::GaveUp);
    assert!(noted(&d, "another program"));
    // From then on nothing is painted, read or given back.
    d.write_frame(&[RED, RED]).unwrap();
    wait(&d, 5000);
    t.quiet();
    d.keepalive().unwrap();
    d.stop().unwrap();
    t.check();
}

#[test]
fn takeovers_30_s_apart_are_each_taken_back() {
    let mut t = Talk::default();
    let mut d = g903_started(&mut t);
    wait(&d, 5000);
    t.ask("11 FF 09 5C", "11 FF 09 5C 00 00 00");
    g903_claim(&mut t);
    t.quiet();
    d.keepalive().unwrap();
    t.check();
    wait(&d, 30_000);
    t.ask("11 FF 09 5C", "11 FF 09 5C 00 00 00");
    g903_claim(&mut t);
    t.quiet();
    d.keepalive().unwrap();
    t.check();
    assert_eq!(control(&d, 0), Control::Held);
}

#[test]
fn error_5_on_a_colour_takes_the_claim_again() {
    let mut t = Talk::default();
    let mut d = g903_started(&mut t);
    t.ask(
        "11 FF 09 1C FF 01 FF 00 00 02 00 00 00 00 00 00 01",
        "11 FF FF 09 1C 05",
    );
    g903_claim(&mut t);
    d.write_frame(&[RED, RED]).unwrap();
    t.check();
    // The colours didn't show: the next frame sends them in full.
    g903_both(&mut t, RED);
    d.write_frame(&[RED, RED]).unwrap();
    t.check();
    assert_eq!(control(&d, 0), Control::Held);
}

#[test]
fn a_rejected_colour_ends_the_lighting_for_the_session() {
    let mut t = Talk::default();
    let mut d = g903_started(&mut t);
    // Error 7, as in golden packet 11: given back, and nothing more.
    t.ask(
        "11 FF 09 1C FF 01 FF 00 00 02 00 00 00 00 00 00 01",
        "11 FF FF 09 1C 07",
    );
    t.echo("11 FF 09 5C 01 00 00");
    d.write_frame(&[RED, RED]).unwrap();
    t.check();
    assert!(matches!(control(&d, 0), Control::Failed(_)));
    assert!(noted(&d, "lighting stopped"));
    d.write_frame(&[GREEN, GREEN]).unwrap();
    wait(&d, 5000);
    t.quiet();
    d.keepalive().unwrap();
    d.stop().unwrap();
    t.check();
}

#[test]
fn a_stale_index_looks_the_features_up_again() {
    let mut t = Talk::default();
    let mut d = g903_started(&mut t);
    t.ask(
        "11 FF 09 1C FF 01 FF 00 00 02 00 00 00 00 00 00 01",
        "11 FF FF 09 1C 06",
    );
    t.lookups(0xFF, &[(0x1001, 6, 2), (0x8071, 9, 0)]);
    g903_claim(&mut t);
    d.write_frame(&[RED, RED]).unwrap();
    t.check();
    // The battery is read again, the frame sent in full.
    t.ask("11 FF 06 0C", "11 FF 06 0C 10 04 00");
    g903_both(&mut t, RED);
    d.write_frame(&[RED, RED]).unwrap();
    t.check();
}

#[test]
fn after_a_reconnection_the_frame_goes_out_in_full_again_and_again() {
    let mut t = Talk::default();
    let mut d = g203_started(&mut t);
    let frame = [RED, BLACK, BLACK];
    g203_frame(&mut t, frame);
    d.write_frame(&frame).unwrap();
    t.check();
    // The device came back: features looked up again, control taken again.
    t.lookups(0xFF, &[(0x8071, 8, 2), (0x8081, 9, 2)]);
    g203_claim(&mut t);
    d.wake(0).unwrap();
    t.check();
    let woke = d.bus.clock.now();
    // The next frame twice in full...
    g203_frame(&mut t, frame);
    g203_frame(&mut t, frame);
    d.write_frame(&frame).unwrap();
    d.write_frame(&frame).unwrap();
    t.check();
    // ...then nothing while nothing changes, but at 50, 100, 200, 400 and 800 ms.
    for (when, sends) in [
        (50, true),
        (90, false),
        (100, true),
        (199, false),
        (200, true),
        (400, true),
        (800, true),
        (1600, false),
    ] {
        until(&d, woke + ms(when));
        if sends {
            g203_frame(&mut t, frame);
        }
        d.write_frame(&frame).unwrap();
        t.check();
    }
}

#[test]
fn an_unplugged_device_ends_the_session_and_stops_quietly() {
    let mut t = Talk::default();
    let mut d = g903_started(&mut t);
    t.io.unplug();
    assert!(matches!(
        d.write_frame(&[RED, RED]),
        Err(DeviceError::Disconnected)
    ));
    assert!(matches!(
        d.keepalive(),
        Ok(()) | Err(DeviceError::Disconnected)
    ));
    assert!(d.stop().is_ok());
    assert!(t.io.mock.writes().is_empty());
}

// -------------------------------------------------------- section 8: limits and timing

/// The most per-key colour writes that waited for their replies at once.
fn in_flight(wire: &[(bool, Vec<u8>)]) -> usize {
    let colour = |m: &[u8]| m.len() == 20 && m[0] == 0x11 && matches!(m[3], 0x1C | 0x2C | 0x6C);
    let (mut now, mut most) = (0usize, 0usize);
    for (out, m) in wire {
        if !colour(m) {
            continue;
        }
        if *out {
            now += 1;
            most = most.max(now);
        } else {
            now = now.saturating_sub(1);
        }
    }
    most
}

/// A corded bus with 0x8081 at 10 and the claim held.
fn keys_bus() -> (Talk, Bus<Scripted>) {
    let mut t = Talk::default();
    let mut gate = Gate::corded();
    gate.learn(0xFF, 10, feature::PER_KEY);
    gate.claimed(0xFF, feature::CLUSTERS);
    t.at.insert((0xFF, 10), feature::PER_KEY);
    let bus = t.bus(gate);
    (t, bus)
}

#[test]
fn the_window_holds_2_to_8_writes() {
    let ids = g915_keys();
    let msgs: Vec<Vec<u8>> = ids
        .chunks(13)
        .map(|c| protocol::same_colour(0xFF, 10, RED, c))
        .collect();
    for (window, want) in [(8, 8), (4, 4), (2, 2), (WINDOW_MAX, 8), (WINDOW_MIN, 2)] {
        let (mut t, mut bus) = keys_bus();
        for (m, chunk) in msgs.iter().zip(ids.chunks(13)) {
            t.ask(&hx(m), &format!("11 FF 0A 6C FF 00 00 {:02X}", chunk[0]));
        }
        let burst = bus.burst(&msgs, window).unwrap();
        assert!(burst.done.iter().all(|d| *d));
        assert_eq!(burst.lost, 0);
        assert_eq!(in_flight(&t.wire()), want);
        t.check();
    }
    // A full G915 frame keeps 8 waiting.
    let mut t = Talk::default();
    let mut d = g915_cable(&mut t);
    g915_claim(&mut t, 0xFF, 9);
    d.start().unwrap();
    t.check();
    full_frame(&mut t, 0xFF, 0x0A, &ids, BLACK);
    d.write_frame(&vec![BLACK; ids.len()]).unwrap();
    assert_eq!(in_flight(&t.wire()), 8);
    t.check();
}

#[test]
fn a_lost_reply_halves_the_window_and_16_clean_frames_grow_it_again() {
    let mut t = Talk::default();
    let mut d = g203_started(&mut t);
    let window = |d: &Logitech<Scripted>| d.members[0].painter.as_ref().unwrap().window();
    assert_eq!(window(&d), WINDOW_MAX);
    // The reply to the colour write goes missing: the write goes out once more.
    t.unanswered("11 FF 09 1C 01 FF 00 00 02 00 00 00 03 00 00 00");
    g203_frame(&mut t, [RED, BLACK, BLACK]);
    d.write_frame(&[RED, BLACK, BLACK]).unwrap();
    t.check();
    assert_eq!(window(&d), 4);
    let mut c = RED;
    for k in 1..=16 {
        c = if c == RED { BLUE } else { RED };
        g203_frame(&mut t, [c, BLACK, BLACK]);
        d.write_frame(&[c, BLACK, BLACK]).unwrap();
        t.check();
        assert_eq!(
            window(&d),
            if k < 16 { 4 } else { 8 },
            "after {k} clean frames"
        );
    }
    // Never below 2.
    for want in [4, 2, 2] {
        c = if c == RED { BLUE } else { RED };
        t.unanswered(&format!(
            "11 FF 09 1C 01 {} 02 00 00 00 03 00 00 00",
            rgb(c)
        ));
        g203_frame(&mut t, [c, BLACK, BLACK]);
        d.write_frame(&[c, BLACK, BLACK]).unwrap();
        t.check();
        assert_eq!(window(&d), want);
    }
}

#[test]
fn a_write_lost_twice_is_given_up_and_sent_with_the_next_frame() {
    let mut t = Talk::default();
    let mut d = g203_started(&mut t);
    let write = "11 FF 09 1C 01 FF 00 00 02 00 00 00 03 00 00 00";
    t.unanswered(write);
    t.unanswered(write);
    t.echo("11 FF 09 7C");
    d.write_frame(&[RED, BLACK, BLACK]).unwrap();
    t.check();
    // Unconfirmed, the keys go out again with the next frame.
    g203_frame(&mut t, [RED, BLACK, BLACK]);
    d.write_frame(&[RED, BLACK, BLACK]).unwrap();
    t.check();
}

#[test]
fn a_busy_colour_write_is_sent_again_after_the_back_off() {
    let (mut t, mut bus) = keys_bus();
    let one = protocol::four_keys(0xFF, 10, &[(1, RED)]);
    let two = protocol::four_keys(0xFF, 10, &[(2, RED)]);
    t.ask(&hx(&one), "11 FF FF 0A 1C 08");
    t.ask(&hx(&two), "11 FF 0A 1C 02");
    t.ask(&hx(&one), "11 FF 0A 1C 01");
    let start = bus.clock.now();
    let burst = bus.burst(&[one, two], 8).unwrap();
    assert_eq!(burst.done, [true, true]);
    assert_eq!(burst.lost, 0);
    assert_eq!(bus.clock.now() - start, ms(30));
    t.check();
}

#[test]
fn a_busy_frame_end_is_asked_again_every_10_ms_and_every_3_ms_near_the_deadline() {
    let (mut t, mut bus) = keys_bus();
    let end = protocol::frame_end(0xFF, 10);
    let busy = "11 FF FF 0A 7C 08";
    let mut in_row = 0;
    t.ask(&hx(&end), busy);
    t.ask(&hx(&end), busy);
    t.echo(&hx(&end));
    let start = bus.clock.now();
    bus.frame_end(&end, start + ms(50), &mut in_row).unwrap();
    assert_eq!(bus.clock.now() - start, ms(20));
    assert_eq!(in_row, 0);
    t.check();
    t.ask(&hx(&end), busy);
    t.ask(&hx(&end), busy);
    t.echo(&hx(&end));
    let start = bus.clock.now();
    bus.frame_end(&end, start + ms(5), &mut in_row).unwrap();
    assert_eq!(bus.clock.now() - start, ms(6));
    t.check();
    // Busy answers count across frames until one ends well.
    t.ask(&hx(&end), busy);
    t.ask(&hx(&end), busy);
    t.unanswered(&hx(&end));
    t.unanswered(&hx(&end));
    assert!(matches!(
        bus.frame_end(&end, start, &mut in_row),
        Err(Fail::Timeout)
    ));
    assert_eq!(in_row, 2);
    for _ in 2..BUSY_FRAME_ENDS {
        t.ask(&hx(&end), busy);
    }
    assert!(matches!(
        bus.frame_end(&end, start, &mut in_row),
        Err(Fail::Asleep)
    ));
    t.check();
}

#[test]
fn five_busy_frame_ends_in_a_row_put_the_device_to_sleep() {
    let mut t = Talk::default();
    let mut d = g203_started(&mut t);
    t.ask(
        "11 FF 09 1C 01 FF 00 00 02 00 00 00 03 00 00 00",
        "11 FF 09 1C 01 02 03 00",
    );
    for _ in 0..5 {
        t.ask("11 FF 09 7C", "11 FF FF 09 7C 08");
    }
    d.write_frame(&[RED, BLACK, BLACK]).unwrap();
    t.check();
    assert!(matches!(d.members[0].link, Link::Asleep { .. }));
    d.write_frame(&[BLUE, BLACK, BLACK]).unwrap();
    t.check();
    // Pinged 3 s later; it answers and is set up again.
    wait(&d, 2999);
    t.quiet();
    d.keepalive().unwrap();
    t.check();
    wait(&d, 1);
    ping(&mut t, 0xFF, 0x5B);
    t.lookups(0xFF, &[(0x8071, 8, 2), (0x8081, 9, 2)]);
    g203_claim(&mut t);
    t.quiet();
    d.keepalive().unwrap();
    t.check();
    assert_eq!(d.members[0].link, Link::Awake);
    g203_frame(&mut t, [BLUE, BLACK, BLACK]);
    d.write_frame(&[BLUE, BLACK, BLACK]).unwrap();
    t.check();
}

#[test]
fn a_device_counts_as_offline_after_5_requests_in_a_row_go_unanswered() {
    let mut t = Talk::default();
    let mut d = g903_started(&mut t);
    let level = d.battery();
    assert!(level.is_some(), "level read");
    for k in 1..=OFFLINE_AFTER {
        wait(&d, 5000);
        t.unanswered("11 FF 09 5C");
        t.unanswered("11 FF 09 5C");
        t.quiet();
        d.keepalive().unwrap();
        t.check();
        assert_eq!(
            matches!(d.members[0].link, Link::Asleep { .. }),
            k == OFFLINE_AFTER,
            "after {k}"
        );
    }
    // A mouse that sleeps or is off shows no old level.
    assert_eq!(d.members[0].battery, level, "its level is kept for when it wakes");
    assert_eq!(d.battery(), None);
    // Asleep: pinged every 3 s, and nothing else.
    for ping_byte in [0x5B, 0x5D] {
        wait(&d, 3000);
        t.unanswered(&format!("11 FF 00 1C 00 00 {ping_byte:02X}"));
        t.unanswered(&format!("11 FF 00 1C 00 00 {:02X}", ping_byte + 1));
        t.quiet();
        d.keepalive().unwrap();
        t.check();
    }
}

#[test]
fn frame_rates_follow_section_8() {
    let mut t = Talk::default();
    assert_eq!(fps(&g903(&mut t)), 30.0);
    assert_eq!(fps(&g203(&mut t)), 20.0);
    assert_eq!(fps(&g915_receiver(&mut t)), 15.0);
    // A mouse and a mat with zones, through their receiver.
    let mut t = Talk::default();
    assert_eq!(fps(&powerplay(&mut t, true).unwrap()), 15.0);
}

#[test]
fn its_own_lighting_for_the_sleep_is_the_stop_sequence() {
    let mut t = Talk::default();
    let mut d = g203_started(&mut t);
    assert_eq!(d.sleep_lighting().effects[0].id, "own");
    d.show_sleep(&candela_core::SleepShow::Effect("own")).unwrap();
    assert!(!d.started);
    assert!(d.members.iter().all(|m| m.painter.as_ref().is_none_or(|p| p.control == Control::Released)));
}

#[test]
fn per_key_frames_keep_25_ms_of_quiet() {
    let mut t = Talk::default();
    let mut d = g203_started(&mut t);
    g203_frame(&mut t, [RED, BLACK, BLACK]);
    d.write_frame(&[RED, BLACK, BLACK]).unwrap();
    let ended = d.bus.clock.now();
    wait(&d, 10);
    g203_frame(&mut t, [BLUE, BLACK, BLACK]);
    d.write_frame(&[BLUE, BLACK, BLACK]).unwrap();
    assert_eq!(d.bus.clock.now() - ended, ms(25));
    t.check();
    // Long after, no wait.
    wait(&d, 100);
    let before = d.bus.clock.now();
    g203_frame(&mut t, [RED, BLACK, BLACK]);
    d.write_frame(&[RED, BLACK, BLACK]).unwrap();
    assert_eq!(d.bus.clock.now(), before);
    t.check();
}

// ------------------------------------------------------------------ receivers

/// A POWERPLAY receiver: a G703 in slot 1 (awake or asleep) and the mat in slot 7.
fn powerplay(t: &mut Talk, mouse_awake: bool) -> Result<Logitech<Scripted>, String> {
    registers(t, true);
    record(t, 1, Some((0x4070, 2)));
    for slot in 2..=6 {
        record(t, slot, None);
    }
    record(t, 7, Some((0x405F, 0)));
    if mouse_awake {
        ping(t, 1, 0x5A);
        t.lookups(1, &[(0x0005, 3, 2), (0x1001, 6, 2), (0x8070, 7, 4)]);
        name(t, 1, 3, "G703", Some(3));
        t.ask("11 01 07 0C", "11 01 07 0C 01");
        steady_zone(t, 1, 7, 0, 2);
        t.ask("11 01 06 0C", "11 01 06 0C 0F A0 00");
    } else {
        // Golden packet 2: asleep.
        t.ask(
            "11 01 00 1C 00 00 5A 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "10 01 8F 00 1C 09 00",
        );
    }
    ping(t, 7, 0x5B);
    t.lookups(7, &[(0x8070, 5, 4)]);
    t.ask("11 07 05 0C", "11 07 05 0C 01");
    steady_zone(t, 7, 5, 0, 2);
    Logitech::receiver(
        t.bus(Gate::receiver(7)),
        meta(0xC53A, "POWERPLAY receiver"),
        7,
    )
}

#[test]
fn a_receiver_drives_every_awake_device_as_a_zone() {
    let mut t = Talk::default();
    let mut d = powerplay(&mut t, true).unwrap();
    t.check();
    assert_eq!(d.info().name, "POWERPLAY receiver (G703, POWERPLAY)");
    assert_eq!(d.info().kind, DeviceKind::Mouse);
    let names: Vec<&str> = d.zones().iter().map(|z| z.name.as_str()).collect();
    assert_eq!(names, ["G703", "POWERPLAY"]);
    assert_eq!(d.zones()[0].rect, Some([0.0, 0.0, 0.5, 1.0]));
    assert_eq!(d.zones()[1].rect, Some([0.5, 0.0, 0.5, 1.0]));
    assert_eq!(d.members[1].kind, DeviceKind::Mousepad);
    // 4000 mV.
    assert_eq!(
        d.battery(),
        Some(Battery {
            percent: 78,
            charging: false
        })
    );
    t.ask("11 01 07 7C", "11 01 07 7C 00 00");
    t.echo("11 01 07 8C 01 01");
    t.ask("11 07 05 7C", "11 07 05 7C 00 00");
    t.echo("11 07 05 8C 01 01");
    d.start().unwrap();
    t.echo("11 01 07 3C 00 00 FF 00 00 02");
    t.echo("11 07 05 3C 00 00 00 00 FF 02");
    d.write_frame(&[RED, BLUE]).unwrap();
    t.echo("11 07 05 3C 00 00 00 FF 00 02");
    d.write_frame(&[RED, GREEN]).unwrap();
    t.check();
    t.echo("11 01 07 8C 00 00");
    t.echo("11 07 05 8C 00 00");
    d.stop().unwrap();
    t.check();
}

#[test]
fn a_device_asleep_at_open_is_pinged_and_named_but_gets_no_zone() {
    let mut t = Talk::default();
    let mut d = powerplay(&mut t, false).unwrap();
    t.check();
    assert_eq!(d.info().name, "POWERPLAY");
    assert_eq!(d.info().kind, DeviceKind::Mousepad);
    assert_eq!(d.zones().len(), 1);
    assert_eq!(d.zones()[0].name, "Lighting");
    assert!(noted(&d, "(slot 1) was asleep or off"));
    t.ask("11 07 05 7C", "11 07 05 7C 00 00");
    t.echo("11 07 05 8C 01 01");
    d.start().unwrap();
    t.check();
    // Before 3 s nothing is asked; then the ping (still asleep), again 3 s later.
    wait(&d, 2000);
    t.quiet();
    d.keepalive().unwrap();
    t.check();
    wait(&d, 1000);
    t.ask("11 01 00 1C 00 00 5C", "10 01 8F 00 1C 09 00");
    t.quiet();
    d.keepalive().unwrap();
    t.check();
    wait(&d, 3000);
    ping(&mut t, 1, 0x5D);
    t.lookups(1, &[(0x0005, 3, 2), (0x1001, 6, 2), (0x8070, 7, 4)]);
    name(&mut t, 1, 3, "G703", None);
    // The mat's control check, 5 s after its claim.
    t.ask("11 07 05 7C", "11 07 05 7C 01 01");
    t.quiet();
    d.keepalive().unwrap();
    t.check();
    assert_eq!(d.members[0].link, Link::Awake);
    assert!(noted(&d, "G703 (slot 1) was asleep or off"));
    // Its battery is read; the mat's lighting goes on as before.
    t.ask("11 01 06 0C", "11 01 06 0C 0F A0 00");
    t.echo("11 07 05 3C 00 00 FF 00 00 02");
    d.write_frame(&[RED]).unwrap();
    t.check();
    assert_eq!(
        d.battery(),
        Some(Battery {
            percent: 78,
            charging: false
        })
    );
}

#[test]
fn a_receiver_whose_devices_all_sleep_or_speak_hid_pp_1_does_not_open() {
    let mut t = Talk::default();
    registers(&mut t, true);
    record(&mut t, 1, Some((0x407C, 1)));
    for slot in 2..=6 {
        record(&mut t, slot, None);
    }
    t.ask("11 01 00 1C 00 00 5A", "10 01 8F 00 1C 09 00");
    let e = Logitech::receiver(
        t.bus(Gate::receiver(6)),
        meta(0xC547, "LIGHTSPEED receiver"),
        6,
    )
    .err()
    .unwrap();
    t.check();
    assert!(e.contains("asleep or off"), "{e}");

    let mut t = Talk::default();
    registers(&mut t, false);
    record(&mut t, 1, Some((0x1024, 2)));
    for slot in 2..=6 {
        record(&mut t, slot, None);
    }
    t.ask("11 01 00 1C 00 00 5A", "10 01 8F 00 1C 01 00");
    let e = Logitech::receiver(
        t.bus(Gate::receiver(6)),
        meta(0xC52B, "Unifying receiver"),
        6,
    )
    .err()
    .unwrap();
    t.check();
    assert!(e.contains("no HID++ 2.0 device"), "{e}");

    // Nothing answers the registers: not a receiver Candela can use.
    let mut t = Talk::default();
    t.ask("10 FF 81 02 00 00 00", "10 FF 8F 81 02 02 00");
    t.ask("10 FF 81 00 00 00 00", "10 FF 8F 81 00 02 00");
    assert!(
        Logitech::receiver(
            t.bus(Gate::receiver(6)),
            meta(0xC52B, "Unifying receiver"),
            6
        )
        .is_err()
    );
    t.check();
}

#[test]
fn a_hid_pp_1_device_beside_others_is_noted_and_left_alone() {
    let mut t = Talk::default();
    registers(&mut t, true);
    record(&mut t, 1, Some((0x1024, 2)));
    for slot in 2..=6 {
        record(&mut t, slot, None);
    }
    record(&mut t, 7, Some((0x405F, 0)));
    t.ask("11 01 00 1C 00 00 5A", "10 01 8F 00 1C 01 00");
    ping(&mut t, 7, 0x5B);
    t.lookups(7, &[(0x8070, 5, 4)]);
    t.ask("11 07 05 0C", "11 07 05 0C 01");
    steady_zone(&mut t, 7, 5, 0, 2);
    let d = Logitech::receiver(
        t.bus(Gate::receiver(7)),
        meta(0xC53A, "POWERPLAY receiver"),
        7,
    )
    .unwrap();
    t.check();
    assert_eq!(d.members.len(), 1);
    assert!(d.open_notes.iter().any(|n| n.contains("HID++ 1.0")));
}

#[test]
fn an_unpaired_slot_is_checked_and_forgotten() {
    let mut t = Talk::default();
    let mut d = g915_receiver(&mut t);
    g915_claim(&mut t, 1, 0x0A);
    d.start().unwrap();
    t.check();
    t.arrives("10 01 40 02 00 00 00");
    t.quiet();
    d.keepalive().unwrap();
    t.check();
    // The next tick pings the slot: nothing is paired there any more.
    t.ask("11 01 00 1C 00 00 5B", "10 01 8F 00 1C 08 00");
    t.quiet();
    d.keepalive().unwrap();
    t.check();
    assert_eq!(d.members[0].link, Link::Gone);
    // Its features and its claim are forgotten.
    assert!(
        d.bus
            .gate
            .check(&protocol::cluster_control(1, 0x0A, None))
            .is_err()
    );
    d.write_frame(&vec![RED; g915_keys().len()]).unwrap();
    wait(&d, 10_000);
    t.quiet();
    d.keepalive().unwrap();
    d.stop().unwrap();
    t.check();
}

#[test]
fn a_receiver_with_two_collections_reads_both() {
    // Windows: the short and the long collection are separate handles.
    let (long, short) = (Scripted::default(), Scripted::default());
    let mut bus = Bus::new(
        long.clone(),
        Some(short.clone()),
        Gate::receiver(6),
        Clock::manual(),
    );
    short.mock.push_reply(h("10 FF 81 02 00 01 00"));
    assert_eq!(
        bus.request(&protocol::read_register(0x02)).unwrap(),
        h("10 FF 81 02 00 01 00")
    );
    // A long register's reply comes back long.
    long.mock
        .push_reply(h("11 FF 83 B5 20 01 08 40 7C 00 00 01"));
    let r = bus
        .request(&protocol::read_long_register(0xB5, 0x20))
        .unwrap();
    assert_eq!(protocol::pairing(&r).map(|p| p.wireless_id), Some(0x407C));
    assert_eq!(
        short.mock.writes(),
        [h("10 FF 81 02 00 00 00"), h("10 FF 83 B5 20 00 00")]
    );
    // HID++ 2.0 goes out long; the receiver's HID++ 1.0 error comes back short.
    short.mock.push_reply(h("10 01 8F 00 1C 09 00"));
    assert!(matches!(bus.ping(1), Err(Fail::Error1(9))));
    assert_eq!(long.mock.writes(), [h("11 01 00 1C 00 00 5A")]);
}

#[test]
fn drain_drops_up_to_64_waiting_reports() {
    let io = Scripted::default();
    for k in 0..70u8 {
        io.mock.push_reply(h(&format!("11 01 00 1C 04 02 {k:02X}")));
    }
    let mut bus = Bus::new(io.clone(), None, Gate::corded(), Clock::manual());
    bus.drain();
    assert_eq!(io.mock.replies.lock().unwrap().len(), 70 - 64);
    assert!(io.mock.writes().is_empty());
}

// ------------------------------------------------------------- corded devices

#[test]
fn a_corded_device_silent_at_0xff_is_asked_at_index_1() {
    let mut t = Talk::default();
    t.unanswered("11 FF 00 1C 00 00 5A");
    t.unanswered("11 FF 00 1C 00 00 5B");
    ping(&mut t, 1, 0x5C);
    t.lookups(1, &[(0x1004, 6, 3)]);
    t.ask("11 01 06 1C", "11 01 06 1C 4D 04 00 00");
    let d = Logitech::corded(
        t.bus(Gate::corded()),
        meta(0xC094, "PRO X SUPERLIGHT (cable)"),
    )
    .unwrap();
    t.check();
    assert_eq!(d.members[0].dev, 1);
    assert!(d.zones().is_empty());
    assert_eq!(
        d.battery(),
        Some(Battery {
            percent: 77,
            charging: false
        })
    );

    let mut t = Talk::default();
    for ping in [0x5A, 0x5B] {
        t.unanswered(&format!("11 FF 00 1C 00 00 {ping:02X}"));
    }
    for ping in [0x5C, 0x5D] {
        t.unanswered(&format!("11 01 00 1C 00 00 {ping:02X}"));
    }
    let e = Logitech::corded(
        t.bus(Gate::corded()),
        meta(0xC094, "PRO X SUPERLIGHT (cable)"),
    )
    .err()
    .unwrap();
    t.check();
    assert!(e.contains("0xFF or 1"), "{e}");

    let mut t = Talk::default();
    t.ask("11 FF 00 1C 00 00 5A", "10 FF 8F 00 1C 01 00");
    let e = Logitech::corded(t.bus(Gate::corded()), meta(0xC085, "G PRO"))
        .err()
        .unwrap();
    t.check();
    assert!(e.contains("HID++ 1.0"), "{e}");

    // Answers, but has nothing Candela uses.
    let mut t = Talk::default();
    ping(&mut t, 0xFF, 0x5A);
    t.lookups(0xFF, &[]);
    assert!(Logitech::corded(t.bus(Gate::corded()), meta(0xC085, "G PRO")).is_err());
    t.check();
}

#[test]
fn identity_gives_firmware_serial_and_unit() {
    let mut t = Talk::default();
    let d = with_unit(&mut t, 0x7E57_0001);
    assert_eq!(d.info().firmware.as_deref(), Some("MPM 10.02.B002A"));
    assert_eq!(d.info().serial.as_deref(), Some("1234567890AB"));
    assert_eq!(d.members[0].unit, Some(0x7E57_0001));
    assert_eq!(d.info().driver, DRIVER);
}

#[test]
fn a_device_on_its_cable_and_its_receiver_is_driven_once() {
    let (mut ta, mut tb) = (Talk::default(), Talk::default());
    let mut a = with_unit(&mut ta, 0x7E57_0002);
    let mut b = with_unit(&mut tb, 0x7E57_0002);
    ta.ask("11 FF 07 7C", "11 FF 07 7C 00 00");
    ta.echo("11 FF 07 8C 01 01");
    a.start().unwrap();
    ta.check();
    // The same unit, opened a second time, leaves the lighting to the first.
    b.start().unwrap();
    b.write_frame(&[RED]).unwrap();
    tb.check();
    assert!(b.members[0].elsewhere);
    assert!(noted(&b, "other connection"));
    // The first lets go: the second takes over at its next frame.
    ta.echo("11 FF 07 8C 00 00");
    a.stop().unwrap();
    ta.check();
    tb.ask("11 FF 07 7C", "11 FF 07 7C 00 00");
    tb.echo("11 FF 07 8C 01 01");
    tb.echo("11 FF 07 3C 00 00 FF 00 00 02");
    b.write_frame(&[RED]).unwrap();
    tb.check();
    assert!(!b.members[0].elsewhere);
    tb.echo("11 FF 07 8C 00 00");
    b.stop().unwrap();
    tb.check();
}

// -------------------------------------------------------------- section 10: battery

#[test]
fn battery_readings_from_each_feature() {
    use protocol::{
        battery_level, battery_unified, battery_voltage, headset_battery, percent_from_millivolts,
    };
    let b = |percent, charging| Battery { percent, charging };
    assert_eq!(battery_unified(&h("11 01 06 1C 4D 04 00 00")), b(77, false));
    assert_eq!(battery_unified(&h("11 01 06 1C 64 08 02 01")), b(100, true));
    assert_eq!(
        battery_unified(&h("11 01 06 1C FF 08 00 00")),
        b(100, false)
    );
    assert_eq!(battery_level(&h("11 01 06 0C 00 00 01")), None);
    for (status, charging) in [
        (0, false),
        (1, true),
        (2, true),
        (3, false),
        (4, true),
        (5, false),
    ] {
        assert_eq!(
            battery_level(&h(&format!("11 01 06 0C 1E 0F {status:02X}"))),
            Some(b(30, charging))
        );
    }
    for (flags, charging) in [
        (0x80, true),
        (0x81, false),
        (0x82, false),
        (0x00, false),
        (0x88, true),
        (0x20, false),
    ] {
        assert_eq!(
            battery_voltage(&h(&format!("11 FF 06 0C 0E A6 {flags:02X}"))),
            b(50, charging)
        );
    }
    assert_eq!(headset_battery(&h("11 FF 06 0C 0F 3C 00")), None);
    assert_eq!(
        headset_battery(&h("11 FF 06 0C 0F 3C 01")),
        Some(b(67, false))
    );
    assert_eq!(
        headset_battery(&h("11 FF 06 0C 10 68 03")),
        Some(b(100, true))
    );
    // The rough curve: 3.50 V 0 %, 3.75 V 50 %, 4.20 V 100 %, linear between.
    for (mv, p) in [
        (3000, 0),
        (3500, 0),
        (3625, 25),
        (3750, 50),
        (3965, 74),
        (3975, 75),
        (4200, 100),
        (4400, 100),
    ] {
        assert_eq!(percent_from_millivolts(mv), p, "{mv} mV");
    }
}

#[test]
fn the_first_battery_feature_present_is_read() {
    let first = |list: &[u16]| features(list).battery().map(|b| b.0);
    assert_eq!(first(&[0x1F20, 0x1001, 0x1000, 0x1004]), Some(0x1004));
    assert_eq!(first(&[0x1F20, 0x1001, 0x1000]), Some(0x1000));
    assert_eq!(first(&[0x1F20, 0x1001]), Some(0x1001));
    assert_eq!(first(&[0x1F20]), Some(0x1F20));
    assert_eq!(first(&[0x8070, 0x0005]), None);
}

#[test]
fn battery_events_and_the_60_s_reads() {
    // A battery-only mouse with 0x1000.
    let mut t = Talk::default();
    ping(&mut t, 0xFF, 0x5A);
    t.lookups(0xFF, &[(0x1000, 6, 1)]);
    t.ask("11 FF 06 0C", "11 FF 06 0C 1E 0F 00");
    let mut d = Logitech::corded(
        t.bus(Gate::corded()),
        meta(0xC094, "PRO X SUPERLIGHT (cable)"),
    )
    .unwrap();
    t.check();
    assert_eq!(
        d.battery(),
        Some(Battery {
            percent: 30,
            charging: false
        })
    );
    d.start().unwrap();
    // Its event carries the level: nothing is asked.
    t.arrives("11 FF 06 00 32 1E 01");
    t.quiet();
    d.keepalive().unwrap();
    t.check();
    assert_eq!(
        d.battery(),
        Some(Battery {
            percent: 50,
            charging: true
        })
    );
    // Every 60 s it is read anyway.
    wait(&d, 60_000);
    t.ask("11 FF 06 0C", "11 FF 06 0C 33 1E 01");
    t.quiet();
    d.keepalive().unwrap();
    t.check();
    assert_eq!(
        d.battery(),
        Some(Battery {
            percent: 51,
            charging: true
        })
    );
    // `refresh` reads it at once.
    t.ask("11 FF 06 0C", "11 FF 06 0C 34 1E 03");
    d.refresh().unwrap();
    t.check();
    assert_eq!(
        d.battery(),
        Some(Battery {
            percent: 52,
            charging: false
        })
    );

    // 0x1004: its event says "read again".
    let mut t = Talk::default();
    ping(&mut t, 0xFF, 0x5A);
    t.lookups(0xFF, &[(0x1004, 6, 3)]);
    t.ask("11 FF 06 1C", "11 FF 06 1C 4D 04 00 00");
    let mut d = Logitech::corded(
        t.bus(Gate::corded()),
        meta(0xC09B, "PRO X SUPERLIGHT 2 (cable)"),
    )
    .unwrap();
    t.check();
    t.arrives("11 FF 06 00");
    t.quiet();
    d.keepalive().unwrap();
    t.check();
    t.ask("11 FF 06 1C", "11 FF 06 1C 4C 04 01 01");
    t.quiet();
    d.keepalive().unwrap();
    t.check();
    assert_eq!(
        d.battery(),
        Some(Battery {
            percent: 76,
            charging: true
        })
    );
}

// ------------------------------------------------------------ section 9: keys

#[test]
fn key_ids_follow_the_hid_keyboard_usages() {
    let worked: [(u8, u8); 58] = [
        (0x04, 1),
        (0x1D, 26),
        (0x1E, 27),
        (0x26, 35),
        (0x27, 36),
        (0x28, 37),
        (0x29, 38),
        (0x2A, 39),
        (0x2B, 40),
        (0x2C, 41),
        (0x2D, 42),
        (0x2E, 43),
        (0x2F, 44),
        (0x30, 45),
        (0x31, 46),
        (0x32, 47),
        (0x33, 48),
        (0x34, 49),
        (0x35, 50),
        (0x36, 51),
        (0x37, 52),
        (0x38, 53),
        (0x39, 54),
        (0x47, 68),
        (0x53, 80),
        (0x3A, 55),
        (0x45, 66),
        (0x46, 67),
        (0x48, 69),
        (0x4B, 72),
        (0x4E, 75),
        (0x4A, 71),
        (0x4D, 74),
        (0x49, 70),
        (0x4C, 73),
        (0x4F, 76),
        (0x50, 77),
        (0x51, 78),
        (0x52, 79),
        (0x54, 81),
        (0x55, 82),
        (0x56, 83),
        (0x57, 84),
        (0x58, 85),
        (0x59, 86),
        (0x61, 94),
        (0x62, 95),
        (0x63, 96),
        (0x64, 97),
        (0x65, 98),
        (0xE0, 104),
        (0xE4, 108),
        (0xE1, 105),
        (0xE5, 109),
        (0xE2, 106),
        (0xE6, 110),
        (0xE3, 107),
        (0xE7, 111),
    ];
    for (usage, id) in worked {
        assert_eq!(keys::id_of_usage(usage), Some(id), "usage {usage:#04x}");
    }
    for usage in [0x00, 0x03, 0x66, 0xDF, 0xE8] {
        assert_eq!(keys::id_of_usage(usage), None);
    }
}

#[test]
fn key_names_follow_section_9() {
    let names = [
        (1, "A"),
        (26, "Z"),
        (27, "1"),
        (35, "9"),
        (36, "0"),
        (37, "Enter"),
        (38, "Esc"),
        (39, "Backspace"),
        (40, "Tab"),
        (41, "Space"),
        (46, "\\"),
        (47, "#"),
        (54, "Caps Lock"),
        (55, "F1"),
        (66, "F12"),
        (67, "Print Screen"),
        (68, "Scroll Lock"),
        (69, "Pause"),
        (76, "Right"),
        (79, "Up"),
        (80, "NumLock"),
        (85, "KP Enter"),
        (86, "KP 1"),
        (94, "KP 9"),
        (95, "KP 0"),
        (96, "KP ."),
        (97, "\\ (ISO)"),
        (98, "Menu"),
        (104, "Left Ctrl"),
        (107, "Left Win"),
        (108, "Right Ctrl"),
        (111, "Right Win"),
        (153, "Lighting"),
        (155, "Play/Pause"),
        (156, "Mute"),
        (157, "Next track"),
        (158, "Previous track"),
        (180, "G1"),
        (184, "G5"),
        (210, "Logo"),
        (100, "Kana"),
        (254, "LED 254"),
    ];
    for (id, name) in names {
        assert_eq!(keys::name(id), name, "id {id}");
    }
}

#[test]
fn the_presence_bitmap() {
    // Golden packet 5's page 0: ids 1 to 98 and 104 to 111; id 0 is skipped.
    let reply = h("11 FF 0A 0C 00 00 FF FF FF FF FF FF FF FF FF FF FF FF 07 FF");
    let want: Vec<u8> = (1..=98).chain(104..=111).collect();
    assert_eq!(keys::present(0, &reply[6..20]), want);
    // Page 1 starts at id 112, low bit first.
    let mut bitmap = [0u8; 14];
    bitmap[0] = 0x01;
    bitmap[5] = 0x02;
    bitmap[13] = 0x80;
    assert_eq!(keys::present(1, &bitmap), [112, 153, 223]);
    // Page 2 starts at 224; 255 is never a key.
    let mut bitmap = [0u8; 14];
    bitmap[0] = 0x01;
    bitmap[3] = 0xC0;
    assert_eq!(keys::present(2, &bitmap), [224, 254]);
}

#[test]
fn keyboards_are_drawn_on_the_standard_layout() {
    // An ANSI full-size board with the G915's extras.
    let ids: Vec<u8> = g915_keys()
        .into_iter()
        .filter(|id| !matches!(id, 47 | 97))
        .collect();
    let (names, points) = keys::keyboard(&ids);
    assert_eq!(names.len(), ids.len());
    assert!(
        points
            .iter()
            .all(|p| (0.0..=1.0).contains(&p[0]) && (0.0..=1.0).contains(&p[1]))
    );
    let p = |id| points[at(&ids, id)];
    let (esc, enter, space, kp_enter) = (p(38), p(37), p(41), p(85));
    assert!(esc[0] < enter[0] && enter[0] < kp_enter[0]);
    assert!(esc[1] < space[1]);
    // G1 to G5 in a column left of the main block, top to bottom.
    assert!((180..=184).all(|g| p(g)[0] < esc[0]));
    assert!((180..184).all(|g| p(g)[1] < p(g + 1)[1]));
    // The logo above the left edge; the lighting button and media keys above the
    // keypad, in a row.
    assert!(p(210)[1] < esc[1] && p(210)[0] < p(55)[0]);
    assert!(
        [153, 155, 156, 157, 158]
            .iter()
            .all(|&m| p(m)[1] < esc[1] && p(m)[0] > p(80)[0] - 0.05)
    );
    // Every key has a place of its own.
    for (i, a) in points.iter().enumerate() {
        for b in &points[i + 1..] {
            assert!((a[0] - b[0]).abs() > 1e-4 || (a[1] - b[1]).abs() > 1e-4);
        }
    }
    // ISO when the key beside left Shift is there; ids without a known place
    // along the bottom edge.
    let iso: Vec<u8> = (1..=98).filter(|id| *id != 46).chain([100, 101]).collect();
    let (_, points) = keys::keyboard(&iso);
    let p = |id| points[at(&iso, id)];
    assert!(p(97)[0] < p(26)[0] && (p(97)[1] - p(26)[1]).abs() < 1e-4);
    assert_eq!(p(100)[1], 1.0);
    assert_eq!(p(101)[1], 1.0);
    // Tenkeyless: the media keys at the top right.
    let tkl: Vec<u8> = (1..=79).chain(104..=111).chain([153, 155, 210]).collect();
    let (_, points) = keys::keyboard(&tkl);
    let p = |id| points[at(&tkl, id)];
    assert!(p(153)[0] > p(66)[0] && p(153)[1] < p(38)[1]);
}

#[test]
fn per_key_mice_and_zones_are_placed() {
    let (names, places) = keys::mouse(&[1, 2, 3]);
    assert_eq!(names, ["Left", "Centre", "Right"]);
    assert!(places[0][0] < places[1][0] && places[1][0] < places[2][0]);
    // The G502 X PLUS: id 3 top left, 2 top right, 1 lower right; 4, 8, 7, 6 and 5
    // across the middle.
    let (_, p) = keys::mouse(&[1, 2, 3, 4, 5, 6, 7, 8]);
    let at_id = |id: usize| p[id - 1];
    assert!(at_id(3)[0] < 0.5 && at_id(3)[1] < 0.5);
    assert!(at_id(2)[0] > 0.5 && at_id(2)[1] < 0.5);
    assert!(at_id(1)[0] > 0.5 && at_id(1)[1] > 0.5);
    let middle: Vec<f32> = [4, 8, 7, 6, 5].iter().map(|&id| at_id(id)[0]).collect();
    assert!(middle.windows(2).all(|w| w[0] < w[1]));
    assert!([4, 8, 7, 6, 5].iter().all(|&id| at_id(id)[1] == 0.5));
    let (names, _) = keys::mouse(&[1, 2, 3, 4, 5]);
    assert_eq!(names[4], "LED 5");

    let (names, places) = keys::spots(&[1, 2], false);
    assert_eq!(names, ["Main", "Logo"]);
    assert!(places[0][1] < places[1][1]);
    let (names, _) = keys::spots(&[1, 2, 3, 4], true);
    assert_eq!(
        names,
        ["Front left", "Front right", "Rear left", "Rear right"]
    );
    // Five zones of one code (the G213 may report them so): in a row, in zone order.
    let (names, places) = keys::spots(&[1, 1, 1, 1, 1], false);
    assert_eq!(names[0], "Main 1");
    assert_eq!(names[4], "Main 5");
    assert!(places.windows(2).all(|w| w[0][0] < w[1][0]));
    // Parts 1 to 5 of the main area: left to right.
    let (names, places) = keys::spots(&[6, 7, 8, 9, 10], false);
    assert_eq!(names[0], "Part 1");
    assert!(places.windows(2).all(|w| w[0][0] < w[1][0]));
}

// ------------------------------------------------------- section 7: grouping a frame

#[test]
fn a_frame_is_grouped_as_section_7_says() {
    let fkeys: Vec<(u8, Rgb)> = [0x26]
        .into_iter()
        .chain(0x37..=0x42)
        .map(|id| (id, BLUE))
        .collect();
    assert_eq!(
        plan(&fkeys, &[]),
        [KeyWrite::Same(BLUE, fkeys.iter().map(|k| k.0).collect())]
    );
    // A 14th key of the colour goes on its own.
    let mut more = fkeys.clone();
    more.push((0x50, BLUE));
    assert_eq!(
        plan(&more, &[]),
        [
            KeyWrite::Same(BLUE, fkeys.iter().map(|k| k.0).collect()),
            KeyWrite::Each(vec![(0x50, BLUE)])
        ]
    );
    // Five neighbours of different colours: a run.
    let colours = [
        RED,
        Rgb::new(0xFF, 0x80, 0),
        Rgb::new(0xFF, 0xFF, 0),
        GREEN,
        BLUE,
    ];
    let digits: Vec<(u8, Rgb)> = (0x1B..).zip(colours).collect();
    assert_eq!(plan(&digits, &[]), [KeyWrite::Run(0x1B, colours)]);
    // W, A, S and D red: too few for one colour, not neighbours.
    let wasd = vec![(0x01, RED), (0x04, RED), (0x13, RED), (0x17, RED)];
    assert_eq!(plan(&wasd, &[]), [KeyWrite::Each(wasd.clone())]);
    assert_eq!(
        hx(&KeyWrite::Each(wasd.clone()).encode(0xFF, 0x0A)),
        "11 FF 0A 1C 01 FF 00 00 04 FF 00 00 13 FF 00 00 17 FF 00 00"
    );
    // The keys sent least recently fill the last function 1, or get their own.
    let old = vec![(9, BLACK), (10, BLACK), (11, BLACK), (12, BLACK)];
    let two = vec![(1, RED), (5, BLUE)];
    assert_eq!(
        plan(&two, &old),
        [KeyWrite::Each(vec![
            (1, RED),
            (5, BLUE),
            (9, BLACK),
            (10, BLACK)
        ])]
    );
    assert_eq!(
        plan(&wasd, &old),
        [KeyWrite::Each(wasd.clone()), KeyWrite::Each(old.clone())]
    );
    assert_eq!(
        plan(&digits, &old),
        [KeyWrite::Run(0x1B, colours), KeyWrite::Each(old.clone())]
    );
    assert!(plan(&[], &[]).is_empty());
}

#[test]
fn every_changed_key_goes_out_once_within_the_limits_of_section_8() {
    let ids = g915_keys();
    let palette = [BLACK, RED, BLUE, GREEN, Rgb::new(9, 9, 9)];
    let mut dice = Dice(0x2545_F491_4F6C_DD1D);
    for _ in 0..500 {
        let mut changes = Vec::new();
        for &id in &ids {
            if dice.below(3) != 0 {
                changes.push((id, dice.pick(&palette)));
            }
        }
        let n = dice.below(5) as usize;
        let rest: Vec<(u8, Rgb)> = ids
            .iter()
            .filter(|id| !changes.iter().any(|c| c.0 == **id))
            .take(n)
            .map(|&id| (id, BLACK))
            .collect();
        let writes = plan(&changes, &rest);
        let mut sent: Vec<(u8, Rgb)> = Vec::new();
        let mut kinds = Vec::new();
        for w in &writes {
            let m = w.encode(0xFF, 0x0A);
            assert_eq!(m.len(), 20);
            match w {
                KeyWrite::Same(_, list) => {
                    assert!((5..=13).contains(&list.len()));
                    kinds.push(0);
                }
                KeyWrite::Run(..) => kinds.push(1),
                KeyWrite::Each(list) => {
                    assert!((1..=4).contains(&list.len()));
                    kinds.push(2);
                }
            }
            sent.extend(w.keys());
        }
        assert!(
            kinds.windows(2).all(|k| k[0] <= k[1]),
            "functions 6, then 2, then 1"
        );
        for change in &changes {
            assert_eq!(sent.iter().filter(|s| s.0 == change.0).count(), 1);
            assert!(sent.contains(change));
        }
        for s in &sent {
            assert!(changes.contains(s) || rest.contains(s));
        }
    }
}

/// The ids of an ANSI tenkeyless board (section 16.4: no 47, 80 to 97, 99 to 103).
fn tenkeyless_ids() -> Vec<u8> {
    (1..=111u8)
        .filter(|id| !matches!(id, 47 | 80..=97 | 99..=103))
        .collect()
}

#[test]
fn section_16_4_media_buttons_three_ids_lower() {
    let mut ids = tenkeyless_ids();
    assert_eq!(ids.len(), 87);
    ids.extend([150, 152, 153, 154, 155]);
    let (names, at) = keys::keyboard(&ids);
    assert_eq!(
        names[87..],
        ["Lighting", "Play/Pause", "Mute", "Next track", "Previous track"]
    );
    // Left to right: 155 previous, 152 play, 154 next, 153 mute.
    let x = |id: u8| at[ids.iter().position(|&i| i == id).unwrap()][0];
    assert!(x(155) < x(152) && x(152) < x(154) && x(154) < x(153));
    // The G915's own ids keep their names.
    let (names, _) = keys::keyboard(&[153, 155, 156, 157, 158]);
    assert_eq!(
        names,
        ["Lighting", "Play/Pause", "Mute", "Next track", "Previous track"]
    );
}

#[test]
fn section_16_4_strips_are_told_apart_by_the_ids_present() {
    let with = |extra: Vec<u8>| {
        let mut ids = tenkeyless_ids();
        ids.extend(&extra);
        let (names, at) = keys::keyboard(&ids);
        for [x, y] in &at {
            assert!((0.0..=1.0).contains(x) && (0.0..=1.0).contains(y));
        }
        (names[87..].to_vec(), at)
    };
    // G713, G715: 160 top left, 164 lower left, 172 lower right, 176 top right.
    let (names, at) = with((160..=176).collect());
    assert_eq!((names[0].as_str(), names[16].as_str()), ("Edge light 1", "Edge light 17"));
    let edge = &at[87..];
    assert!(edge[0][0] < 0.1 && edge[0][1] < 0.2);
    assert!(edge[4][0] < 0.1 && edge[4][1] > 0.9);
    assert!(edge[12][0] > 0.9 && edge[12][1] > 0.9);
    assert!(edge[16][0] > 0.9 && edge[16][1] < 0.2);
    assert!(edge[5..=11].windows(2).all(|w| w[0][0] < w[1][0]));
    // G512 X 75 and 98: along the front, left to right, 180 to 188 included.
    for last in [192, 198] {
        let (names, at) = with((160..=last).collect());
        assert_eq!(names.len(), usize::from(last) - 159);
        assert!(names.iter().all(|n| n.starts_with("Light bar ")));
        assert!(at[87..].windows(2).all(|w| w[0][0] < w[1][0]));
        assert!(at[87..].iter().all(|p| p[1] > 0.9));
    }
    // G316 X: above the keys, 160 to 179 then 212 to 221.
    let (names, at) = with((160..=179).chain(212..=221).collect());
    assert_eq!((names[20].as_str(), names[29].as_str()), ("Light bar 21", "Light bar 30"));
    assert!(at[87..].windows(2).all(|w| w[0][0] < w[1][0]));
    assert!(at[87..].iter().all(|p| p[1] < 0.1));
    // G915 X: without 160, 180 to 188 are G1 to G9, the last four in a row.
    let (names, at) = with((180..=188).collect());
    assert_eq!((names[0].as_str(), names[8].as_str()), ("G1", "G9"));
    assert!(at[87..92].windows(2).all(|w| w[0][1] < w[1][1]));
    assert!(at[92..].windows(2).all(|w| w[0][0] < w[1][0] && w[0][1] == w[1][1]));
    // The G512 X 75's right-hand column, from the top down.
    let mut ids: Vec<u8> = vec![38, 41, 73, 67, 72, 75];
    ids.extend(160..=192);
    let (_, at) = keys::keyboard(&ids);
    assert!(at[2..6].windows(2).all(|w| w[0][0] == w[1][0] && w[0][1] < w[1][1]));
}

#[test]
fn section_16_4_japanese_keys() {
    let names: Vec<String> = (99..=103).map(keys::name).collect();
    assert_eq!(names, ["Ro", "Kana", "Yen", "Henkan", "Muhenkan"]);
}

/// A new keyboard is lit only through what it reports: with 0x8080 alone, or with
/// no lighting feature at all, nothing is claimed.
#[test]
fn section_16_devices_prove_their_variant_first() {
    for (pid, name) in [(0xC35F, "G512 X 75"), (0xC366, "G316"), (0xC07E, "G402")] {
        for features in [&[(0x8080, 0x0E, 0)][..], &[]] {
            let mut t = Talk::default();
            ping(&mut t, 0xFF, 0x5A);
            t.lookups(0xFF, features);
            let d = Logitech::corded(t.bus(Gate::corded()), meta(pid, name));
            assert!(d.is_err(), "{name}");
            t.check();
        }
    }
}

// ------------------------------------------------------------------ the table

#[test]
fn section_16_ids_follow_their_rules() {
    let rules = |pid: u16| -> Vec<(i32, u16)> {
        SUPPORTED
            .iter()
            .filter(|e| e.pid == Some(pid))
            .map(|e| (e.interface.unwrap(), e.usage_page.unwrap()))
            .collect()
    };
    for pid in [
        0xC358, 0xC363, 0xC35F, 0xC360, 0xC361, 0xC36B, 0xC366, 0xC348, 0xC32D,
    ] {
        assert_eq!(rules(pid), [(1, 0xFF43)], "{pid:04x}");
    }
    for pid in [0xC351, 0xC352, 0xC356, 0xC357, 0xC347] {
        assert_eq!(rules(pid), [(1, 0xFF43), (2, 0xFF00)], "{pid:04x}");
    }
    for pid in [0xC09E, 0xC09A, 0xC0A4, 0xC07E, 0xC07F, 0xC07D] {
        assert_eq!(rules(pid), [(1, 0xFF00)], "{pid:04x}");
    }
    assert_eq!(rules(0xC543), [(2, 0xFF00)]);
    assert!(crate::logitech_hidpp::RECEIVERS.contains(&(0xC543, 6)));
    // No light, or a protocol that isn't known: the MX518, the Litra Beam LX and the
    // microphones.
    for pid in [
        0xC08E, 0xC903, 0x0AFC, 0x0AFB, 0x0AD5, 0x0AAF, 0x0AD1, 0x0AC6, 0x0AD2,
    ] {
        assert!(rules(pid).is_empty(), "{pid:04x}");
    }
    // Every receiver in the table has its slots.
    let hidpp = |e: &&crate::SupportedDevice| {
        e.name.ends_with("receiver") && e.pid != Some(crate::logitech_hidpp::bolt::PID)
    };
    for e in SUPPORTED.iter().filter(hidpp) {
        assert!(
            crate::logitech_hidpp::RECEIVERS
                .iter()
                .any(|r| Some(r.0) == e.pid),
            "{}",
            e.name
        );
    }
}

#[test]
fn the_device_table() {
    for e in SUPPORTED {
        assert_eq!(e.vid, 0x046D);
        assert_eq!(e.driver, DRIVER);
        assert!(e.experimental, "{}", e.name);
        assert!(matches!(e.usage_page, Some(0xFF00 | 0xFF43)));
        assert!(e.pid.is_some());
    }
    let mut keys: Vec<(Option<u16>, Option<i32>)> =
        SUPPORTED.iter().map(|e| (e.pid, e.interface)).collect();
    keys.sort();
    keys.dedup();
    assert_eq!(keys.len(), SUPPORTED.len());
    // Left out: the Bolt receiver in update mode, what section 2 puts out of scope, and the
    // headsets `logitech-headsets.md` puts out of scope or leaves to Centurion.
    for pid in [
        0xAB07, 0xC24A, 0x0B18, 0x0B19, 0x0AF7, 0x0A1F, 0x0ACB, 0x0B1C, 0xC531, 0xC537,
    ] {
        assert!(SUPPORTED.iter().all(|e| e.pid != Some(pid)), "{pid:04x}");
    }
    // The interface rules of section 2.
    let rule = |pid: u16| {
        SUPPORTED
            .iter()
            .find(|e| e.pid == Some(pid))
            .map(|e| (e.interface, e.usage_page))
    };
    assert_eq!(rule(0xC539), Some((Some(2), Some(0xFF00))));
    assert_eq!(rule(0xC548), Some((Some(2), Some(0xFF00))));
    assert_eq!(rule(0xC52F), Some((Some(1), Some(0xFF00))));
    assert_eq!(rule(0xC33F), Some((Some(1), Some(0xFF43))));
    assert_eq!(rule(0xC33E), Some((Some(2), Some(0xFF00))));
    assert_eq!(rule(0x0AB5), Some((Some(3), Some(0xFF43))));
    assert_eq!(rule(0xC092), Some((Some(1), Some(0xFF00))));
    assert_eq!(rule(0xC091), Some((Some(2), Some(0xFF00))));
    assert_eq!(rule(0x0A78), Some((None, Some(0xFF43))));
}

#[test]
fn the_lookups_follow_section_7() {
    assert_eq!(feature::LOOKUP, ASKED);
    assert_eq!(feature::BATTERIES, [0x1004, 0x1000, 0x1001, 0x1F20]);
}
