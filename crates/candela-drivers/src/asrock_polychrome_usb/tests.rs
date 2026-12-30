//! Tests from the description's golden packets (section 13) and forbidden list
//! (section 11), against [`MockIo`] and a scripted controller built on it. Nothing
//! here opens a real device.

use super::gate::{Gate, Shape};
use super::layout;
use super::messages::{self, PACKETS, REPORT_LEN, ZONES};
use super::tables::{self, KNOWN, NEVER_OPENED, NO_ZONE};
use super::*;
use crate::Interface;
use crate::hid_util::MockIo;
use candela_core::{OptionKind, ZoneLayout};
use serde_json::json;
use std::collections::VecDeque;
use std::iter::repeat_n;
use std::sync::{Arc, Mutex};

// ---------------------------------------------------------------------------
// The description's dumps

/// A message as the description prints it (section 13): `offset: bytes` lines of
/// 16 bytes, and `a–b: all 00` for lines of zeros.
fn golden(dump: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for line in dump.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let (at, rest) = line
            .split_once(':')
            .unwrap_or_else(|| panic!("no offset: {line}"));
        let rest = rest.trim();
        if let Some((from, to)) = at.split_once('–') {
            let (from, to): (usize, usize) =
                (from.trim().parse().unwrap(), to.trim().parse().unwrap());
            assert_eq!(rest, "all 00", "{line}");
            assert_eq!(out.len(), from, "{line}");
            out.resize(to + 1, 0);
            continue;
        }
        assert_eq!(out.len(), at.trim().parse::<usize>().unwrap(), "{line}");
        out.extend(
            rest.split(' ')
                .map(|b| u8::from_str_radix(b, 16).unwrap_or_else(|_| panic!("{b} in {line}"))),
        );
    }
    assert_eq!(out.len(), 64, "a message is 64 bytes");
    out
}

/// A golden message as hidapi's write takes it: the report id 00 in front.
fn report(dump: &str) -> Vec<u8> {
    let mut r = vec![0u8];
    r.extend(golden(dump));
    r
}

/// A message starting with `head`, 00 after it, as hidapi's write takes it.
fn out(head: &[u8]) -> Vec<u8> {
    let mut r = vec![0u8; REPORT_LEN];
    r[1..=head.len()].copy_from_slice(head);
    r
}

const G1_REQUEST: &str = "
  0: 14 00 01 00 00 00 00 00 00 00 00 00 00 00 00 00
 16–63: all 00
";
const G1_REPLY: &str = "
  0: 00 00 00 01 0C 00 00 00 00 00 00 00 00 00 00 00
 16–63: all 00
";
const G2_REQUEST: &str = "
  0: 14 00 02 00 00 00 00 00 00 00 00 00 00 00 00 00
 16–63: all 00
";
const G2_REPLY: &str = "
  0: 00 00 00 02 01 01 50 50 1E 1E 05 50 00 00 00 00
 16–63: all 00
";
const G3_REQUEST: &str = "
  0: 14 00 03 00 00 00 00 00 00 00 00 00 00 00 00 00
 16–63: all 00
";
const G3_REPLY: &str = "
  0: 00 00 00 03 00 00 00 00 00 00 00 00 00 00 00 00
 16–63: all 00
";
const G4_REQUEST: &str = "
  0: 11 00 02 00 00 00 00 00 00 00 00 00 00 00 00 00
 16–63: all 00
";
const G4_REPLY: &str = "
  0: 00 00 00 02 00 00 00 00 00 FF 00 00 00 00 00 00
 16–63: all 00
";

const G5_0: &str = "
  0: 10 00 FF E3 00 00 2F 01 02 01 03 50 40 60 50 40
 16: 60 50 40 60 50 40 60 50 40 60 50 40 60 50 40 60
 32: 50 40 60 50 40 60 50 40 60 50 40 60 50 40 60 50
 48: 40 60 50 40 60 50 40 60 50 40 60 50 40 60 00 00
";
const G5_1_TO_3: &str = "
  0: 10 00 FF E4 50 40 60 50 40 60 50 40 60 50 40 60
 16: 50 40 60 50 40 60 50 40 60 50 40 60 50 40 60 50
 32: 40 60 50 40 60 50 40 60 50 40 60 50 40 60 50 40
 48: 60 50 40 60 50 40 60 50 40 60 50 40 60 00 00 00
";
const G5_4: &str = "
  0: 10 00 FF E4 50 40 60 50 40 60 50 40 60 50 40 60
 16: 08 07 09 05 04 06 51 41 61 51 41 61 51 41 61 51
 32: 41 61 51 41 61 51 41 61 51 41 61 51 41 61 51 41
 48: 61 51 41 61 51 41 61 51 41 61 51 41 61 00 00 00
";
const G5_5_TO_7: &str = "
  0: 10 00 FF E4 51 41 61 51 41 61 51 41 61 51 41 61
 16: 51 41 61 51 41 61 51 41 61 51 41 61 51 41 61 51
 32: 41 61 51 41 61 51 41 61 51 41 61 51 41 61 51 41
 48: 61 51 41 61 51 41 61 51 41 61 51 41 61 00 00 00
";
const G5_8: &str = "
  0: 10 00 FF E4 51 41 61 51 41 61 51 41 61 51 41 61
 16: 51 41 61 51 41 61 51 41 61 51 41 61 98 97 99 00
 32–63: all 00
";
const G5_9_TO_15: &str = "
  0: 10 00 FF E4 00 00 00 00 00 00 00 00 00 00 00 00
 16–63: all 00
";

const G6_0: &str = "
  0: 10 00 FF E3 00 00 2F 01 20 10 30 21 11 31 50 40
 16: 60 50 40 60 50 40 60 50 40 60 50 40 60 50 40 60
 32: 50 40 60 50 40 60 50 40 60 50 40 60 50 40 60 50
 48: 40 60 50 40 60 50 40 60 50 40 60 50 40 60 00 00
";
const G6_4: &str = "
  0: 10 00 FF E4 50 40 60 50 40 60 50 40 60 50 40 60
 16: 50 40 60 50 40 60 50 40 60 51 41 61 51 41 61 51
 32: 41 61 51 41 61 51 41 61 51 41 61 51 41 61 51 41
 48: 61 51 41 61 51 41 61 51 41 61 51 41 61 00 00 00
";
const G6_8: &str = "
  0: 10 00 FF E4 51 41 61 51 41 61 51 41 61 51 41 61
 16: 51 41 61 51 41 61 51 41 61 51 41 61 51 41 61 51
 32: 41 61 51 41 61 80 70 90 80 70 90 80 70 90 80 70
 48: 90 80 70 90 81 71 91 81 71 91 81 71 91 00 00 00
";
const G6_9: &str = "
  0: 10 00 FF E4 81 71 91 81 71 91 81 71 91 81 71 91
 16: 72 82 92 72 82 92 72 82 92 72 82 92 72 82 92 72
 32: 82 92 72 82 92 72 82 92 00 00 00 00 00 00 00 00
 48–63: all 00
";

const G7_0: &str = "
  0: 10 00 FF E3 00 00 2F 01 00 00 00 00 00 00 00 00
 16–63: all 00
";
const G7_1_TO_15: &str = "
  0: 10 00 FF E4 00 00 00 00 00 00 00 00 00 00 00 00
 16–63: all 00
";

const G8: &str = "
  0: 10 00 07 E2 00 00 00 00 00 00 50 40 60 51 41 61
 16–63: all 00
";

/// 13 G5: the B650I's per-LED frame.
fn g5() -> Vec<Vec<u8>> {
    let mut p = vec![report(G5_0)];
    p.extend(repeat_n(report(G5_1_TO_3), 3));
    p.push(report(G5_4));
    p.extend(repeat_n(report(G5_5_TO_7), 3));
    p.push(report(G5_8));
    p.extend(repeat_n(report(G5_9_TO_15), 7));
    assert_eq!(p.len(), PACKETS);
    p
}

/// 13 G6: every kind of zone, the B550M Steel Legend's layout.
fn g6() -> Vec<Vec<u8>> {
    let mut p = vec![report(G6_0)];
    p.extend(repeat_n(report(G5_1_TO_3), 3));
    p.push(report(G6_4));
    p.extend(repeat_n(report(G5_5_TO_7), 3));
    p.push(report(G6_8));
    p.push(report(G6_9));
    p.extend(repeat_n(report(G5_9_TO_15), 6));
    assert_eq!(p.len(), PACKETS);
    p
}

/// 13 G7: a black frame.
fn g7() -> Vec<Vec<u8>> {
    let mut p = vec![report(G7_0)];
    p.extend(repeat_n(report(G7_1_TO_15), 15));
    p
}

/// G5's colours: ARGB 1 and ARGB 2, 80 LEDs each.
fn g5_colours() -> Vec<Rgb> {
    let mut c = vec![Rgb::new(0x01, 0x02, 0x03)];
    c.extend(repeat_n(Rgb::new(0x40, 0x50, 0x60), 78));
    c.push(Rgb::new(0x07, 0x08, 0x09));
    c.push(Rgb::new(0x04, 0x05, 0x06));
    c.extend(repeat_n(Rgb::new(0x41, 0x51, 0x61), 78));
    c.push(Rgb::new(0x97, 0x98, 0x99));
    c
}

/// G6's colours, zone by zone.
fn g6_colours() -> Vec<Rgb> {
    let mut c = vec![Rgb::new(0x10, 0x20, 0x30), Rgb::new(0x11, 0x21, 0x31)];
    c.extend(repeat_n(Rgb::new(0x40, 0x50, 0x60), 80));
    c.extend(repeat_n(Rgb::new(0x41, 0x51, 0x61), 80));
    c.extend(repeat_n(Rgb::new(0x70, 0x80, 0x90), 5));
    c.extend(repeat_n(Rgb::new(0x71, 0x81, 0x91), 7));
    c.extend(repeat_n(Rgb::new(0x72, 0x82, 0x92), 8));
    c
}

// ---------------------------------------------------------------------------
// A scripted controller

/// A controller as the description gives it (sections 3 to 5): each message gets
/// one input report after it. A table or zone read gets its reply; every other
/// message a reply whose byte 3 repeats the last read's target. A [`MockIo`]
/// underneath records every write that went out.
#[derive(Clone)]
struct Controller {
    mock: MockIo,
    script: Arc<Mutex<Script>>,
}

#[derive(Default)]
struct Script {
    /// Replies to `14 00 tt`, by table.
    tables: HashMap<u8, Vec<u8>>,
    /// Replies to `11 00 zz`, by zone.
    zones: HashMap<u8, Vec<u8>>,
    last_read: u8,
    /// Input reports waiting to be read.
    waiting: VecDeque<Vec<u8>>,
    /// Answers nothing at all.
    silent: bool,
    /// Answers reads, not stream packets.
    quiet_streams: bool,
    /// The next this many messages get no reply.
    skip: usize,
    /// Another program's reply comes before each of its own.
    noise: bool,
    /// Writes fail: the controller went away.
    gone: bool,
    /// The wait given to every read, in milliseconds.
    waits: Vec<i32>,
}

impl Script {
    fn answer(&mut self, m: &[u8]) -> Option<Vec<u8>> {
        if self.silent {
            return None;
        }
        if self.skip > 0 {
            self.skip -= 1;
            return None;
        }
        match m[0] {
            0x14 => {
                let r = self.tables.get(&m[2])?.clone();
                self.last_read = m[2];
                Some(r)
            }
            0x11 => {
                let r = self.zones.get(&m[2])?.clone();
                self.last_read = m[2];
                Some(r)
            }
            _ if self.quiet_streams => None,
            _ => {
                let mut r = vec![0u8; 64];
                r[3] = self.last_read;
                Some(r)
            }
        }
    }
}

/// A table's reply: byte 3 the table, its data from byte 4 (4.6).
fn table_reply(table: u8, data: &[u8]) -> Vec<u8> {
    let mut r = vec![0u8; 64];
    r[3] = table;
    r[4..4 + data.len()].copy_from_slice(data);
    r
}

/// A zone's reply (4.5): byte 3 the zone, byte 4 its effect, FF at 9.
fn zone_reply(zone: u8, effect: u8) -> Vec<u8> {
    let mut r = vec![0u8; 64];
    r[3] = zone;
    r[4] = effect;
    r[5..9].copy_from_slice(&[0x10, 0x20, 0x30, 0xE0]);
    r[9] = 0xFF;
    r
}

impl Controller {
    fn new(script: Script) -> Self {
        Controller {
            mock: MockIo::new(),
            script: Arc::new(Mutex::new(script)),
        }
    }

    /// A board with these tables; every zone shows the static effect.
    fn with_tables(mask: u8, counts: [u8; ZONES], swap: u8) -> Self {
        let mut s = Script::default();
        s.tables.insert(1, table_reply(1, &[mask]));
        s.tables.insert(2, table_reply(2, &counts));
        s.tables.insert(3, table_reply(3, &[swap]));
        for z in 0..8u8 {
            s.zones.insert(z, zone_reply(z, 0x01));
        }
        Controller::new(s)
    }

    /// The B650I Lightning WiFi of the capture: the replies of G1 to G4.
    fn b650i() -> Self {
        let mut s = Script::default();
        s.tables.insert(1, golden(G1_REPLY));
        s.tables.insert(2, golden(G2_REPLY));
        s.tables.insert(3, golden(G3_REPLY));
        let zone2 = golden(G4_REPLY);
        let mut zone3 = zone2.clone();
        zone3[3] = 0x03;
        s.zones.insert(2, zone2);
        s.zones.insert(3, zone3);
        Controller::new(s)
    }

    /// The B550M Steel Legend of G6: its own tables, the board strip's swap bit set.
    fn b550m() -> Self {
        Controller::with_tables(0x7F, [1, 1, 80, 80, 5, 7, 8, NO_ZONE], 0x40)
    }

    fn set(&self, f: impl FnOnce(&mut Script)) {
        f(&mut self.script.lock().unwrap());
    }

    fn writes(&self) -> Vec<Vec<u8>> {
        self.mock.writes()
    }

    fn clear(&self) {
        self.mock.clear();
    }

    fn waits(&self) -> Vec<i32> {
        self.script.lock().unwrap().waits.clone()
    }

    /// An input report already waiting.
    fn push(&self, r: Vec<u8>) {
        self.script.lock().unwrap().waiting.push_back(r);
    }
}

impl HidIo for Controller {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        let mut s = self.script.lock().unwrap();
        if s.gone {
            return Err(DeviceError::Disconnected);
        }
        self.mock.write(data)?;
        if let Some(reply) = s.answer(&data[1..]) {
            if s.noise {
                let mut other = vec![0u8; 64];
                other[3] = 0x5A;
                s.waiting.push_back(other);
            }
            s.waiting.push_back(reply);
        }
        Ok(data.len())
    }

    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        let mut s = self.script.lock().unwrap();
        s.waits.push(timeout_ms);
        match s.waiting.pop_front() {
            Some(r) => {
                let n = r.len().min(buf.len());
                buf[..n].copy_from_slice(&r[..n]);
                Ok(n)
            }
            None => Err(DeviceError::Timeout),
        }
    }

    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        self.mock.send_feature_report(data)
    }

    fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        self.mock.get_feature_report(buf)
    }
}

/// What `connect` gets for a board called `board`, under device id `id`.
fn meta(id: &str, board: Option<&str>) -> Meta {
    Meta {
        id: format!("{DRIVER}:test:{id}"),
        name: format!("ASRock {}", board.unwrap_or("motherboard")),
        pid: BOARD_CONTROLLER,
        board: board.map(String::from),
        location: "test".into(),
    }
}

fn b650i_device(id: &str) -> (Polychrome<Controller>, Controller) {
    let c = Controller::b650i();
    let dev = connect(c.clone(), meta(id, Some("B650I Lightning WiFi"))).unwrap();
    (dev, c)
}

/// The LEDs a per-LED frame's 16 packets carry, three bytes each (4.3).
fn frame_leds(packets: &[Vec<u8>]) -> Vec<[u8; 3]> {
    assert_eq!(packets.len(), PACKETS);
    (0..messages::FRAME_LEDS)
        .map(|n| {
            let (p, at) = messages::led_at(n);
            let b = &packets[p][1 + at..4 + at];
            [b[0], b[1], b[2]]
        })
        .collect()
}

/// Every write passes a fresh gate for a board of `counts`, in order: what the
/// tests made the driver send is what the allow-list lets out.
fn assert_allowed(writes: &[Vec<u8>], counts: [u8; ZONES]) {
    let mut g = Gate::new();
    g.set_shape(Shape { counts });
    for w in writes {
        g.check(w)
            .unwrap_or_else(|e| panic!("sent but not allowed: {e}"));
    }
}

fn gate_for(counts: [u8; ZONES]) -> Gate {
    let mut g = Gate::new();
    g.set_shape(Shape { counts });
    g
}

const B650I: [u8; ZONES] = [0, 0, 80, 80, 0, 0, 0, 0];
const B550M: [u8; ZONES] = [1, 1, 80, 80, 5, 7, 8, 0];
const TOO_MANY: [u8; ZONES] = [1, 1, 200, 200, 0, 0, 0, 0];

// ---------------------------------------------------------------------------
// Never open (7.1 step 1, 2.3)

#[test]
fn only_the_two_controller_ids_are_listed_exactly() {
    assert_eq!(SUPPORTED.len(), 2);
    let ids: Vec<(u16, Option<u16>)> = SUPPORTED.iter().map(|e| (e.vid, e.pid)).collect();
    assert_eq!(ids, [(0x26CE, Some(0x01A2)), (0x26CE, Some(0x01A6))]);
    for e in SUPPORTED {
        assert_eq!(e.driver, DRIVER);
        assert_eq!(e.interface, Some(0));
        assert_eq!((e.usage_page, e.usage), (Some(0x0001), Some(0x0000)));
        assert!(e.experimental, "nothing here was tested on hardware");
    }
}

#[test]
fn other_products_and_protocols_are_never_opened() {
    let pages = [
        (0x0001, 0x0000),
        (0x0001, 0x0001),
        (0xFF00, 0x0001),
        (0x0059, 0x0001),
        (0, 0),
    ];
    for (vid, pid, what) in NEVER_OPENED {
        for e in SUPPORTED {
            for number in -1..4 {
                for (page, usage) in pages {
                    let i = Interface::new(vid, pid, number, page, usage, "/dev/hidraw0");
                    assert!(
                        !e.matches_interface(&i),
                        "{vid:04x}:{pid:04x} ({what}) matches {}",
                        e.name
                    );
                }
            }
            // Not even when a device rule hands it over as one of ours.
            let found = Found {
                vid,
                pid,
                interface: 0,
                id: "never",
            };
            let err = identify(&found, e).unwrap_err();
            assert!(err.contains("never opens"), "{err}");
        }
        // No other maker's driver lists them either.
        assert!(
            crate::supported_devices()
                .iter()
                .filter(|e| !e.any_vendor())
                .all(|e| !(e.vid == vid && e.pid.is_none_or(|p| p == pid))),
            "{vid:04x}:{pid:04x} is listed by a driver"
        );
    }
    // The neighbours of the controller's id, and the boot loader's, are different ids.
    let listed: Vec<u16> = SUPPORTED.iter().filter_map(|e| e.pid).collect();
    assert!(!listed.contains(&0x01A4) && !listed.contains(&0x01C4));
}

#[test]
fn devices_a_rule_names_and_other_interfaces_are_refused() {
    let board = &SUPPORTED[0];
    // Another id handed over with the board's entry, as a device rule would.
    let rule = Found {
        vid: 0x26CE,
        pid: 0x01A3,
        interface: 0,
        id: "rule",
    };
    assert!(
        identify(&rule, board)
            .unwrap_err()
            .contains("Candela's own list")
    );
    // The DeskMini's id with the board's entry: still not its own entry.
    let swapped = Found {
        vid: 0x26CE,
        pid: 0x01A6,
        interface: 0,
        id: "swapped",
    };
    assert!(identify(&swapped, board).is_err());
    // Another interface.
    let other = Found {
        vid: 0x26CE,
        pid: 0x01A2,
        interface: 1,
        id: "iface",
    };
    assert!(identify(&other, board).unwrap_err().contains("interface 1"));
    // The real thing.
    let real = Found {
        vid: 0x26CE,
        pid: 0x01A2,
        interface: 0,
        id: "real",
    };
    identify(&real, board).unwrap();
    let deskmini = Found {
        vid: 0x26CE,
        pid: 0x01A6,
        interface: 0,
        id: "deskmini",
    };
    identify(&deskmini, &SUPPORTED[1]).unwrap();
}

/// The report descriptor of section 3, built from its words (usage page 0x01,
/// usage 0x00, one application collection, one input and one output report of 64
/// fields of 8 bits, values and usages 0 to 255, no report ids): 27 bytes, as the
/// capture's. The capture's own bytes aren't in the description (open question 18).
const DESCRIPTOR: [u8; 27] = [
    0x05, 0x01, // usage page: generic desktop
    0x09, 0x00, // usage 0x00
    0xA1, 0x01, // collection: application
    0x15, 0x00, // logical minimum 0
    0x25, 0xFF, // logical maximum 255
    0x19, 0x00, // usage minimum 0
    0x29, 0xFF, // usage maximum 255
    0x75, 0x08, // report size 8
    0x95, 0x40, // report count 64
    0x81, 0x00, // input
    0x19, 0x00, // usage minimum 0
    0x29, 0xFF, // usage maximum 255
    0x91, 0x00, // output
    0xC0, // end collection
];

#[test]
fn the_report_descriptor_must_be_the_controllers() {
    check_reports(&DESCRIPTOR).unwrap();
    let with = |at: usize, cut: usize, add: &[u8]| {
        let mut d = DESCRIPTOR.to_vec();
        d.splice(at..at + cut, add.iter().copied());
        d
    };
    // A report id.
    let err = check_reports(&with(6, 0, &[0x85, 0x01])).unwrap_err();
    assert!(err.contains("numbers its reports"), "{err}");
    // 32-byte reports.
    assert!(
        check_reports(&with(16, 2, &[0x95, 0x20]))
            .unwrap_err()
            .contains("bits")
    );
    // A feature report.
    assert!(
        check_reports(&with(26, 0, &[0xB1, 0x00]))
            .unwrap_err()
            .contains("feature")
    );
    // A vendor-defined collection.
    let vendor = with(0, 2, &[0x06, 0x00, 0xFF]);
    assert!(check_reports(&vendor).unwrap_err().contains("collection"));
    // The output report in a second collection.
    let split = with(20, 0, &[0xC0, 0x09, 0x00, 0xA1, 0x01]);
    assert!(
        check_reports(&split)
            .unwrap_err()
            .contains("one application collection")
    );
    // Nothing at all, or something unreadable.
    assert!(check_reports(&[]).is_err());
    assert!(check_reports(&[0xA1, 0x01]).is_err());
}

#[test]
fn the_device_id_comes_from_the_board_never_the_serial() {
    assert_eq!(
        device_id(0x26CE, 0x01A2, Some(" B650I Lightning WiFi ")).as_deref(),
        Some("asrock_polychrome_usb:26ce:01a2:B650I_Lightning_WiFi")
    );
    assert_eq!(device_id(0x26CE, 0x01A2, Some("  ")), None);
    assert_eq!(device_id(0x26CE, 0x01A2, None), None);
    let (dev, _) = b650i_device("serial");
    assert_eq!(
        dev.info().serial,
        None,
        "every controller reports A02019100900"
    );
    assert_eq!(dev.info().vendor, "ASRock");
    assert_eq!(dev.info().kind, DeviceKind::Motherboard);
}

// ---------------------------------------------------------------------------
// The gate (section 11)

#[test]
fn the_gate_lets_out_the_forms_of_section_6() {
    let mut g = Gate::new();
    for request in [G1_REQUEST, G2_REQUEST, G3_REQUEST, G4_REQUEST] {
        g.check(&report(request)).unwrap();
    }
    for zone in 0..=7 {
        g.check(&messages::read_zone(zone)).unwrap();
    }
    // No stream before the tables are read.
    assert!(
        g.check(&report(G7_0))
            .unwrap_err()
            .contains("before the tables")
    );
    assert!(g.check(&report(G8)).is_err());
    let mut g = gate_for(B650I);
    for p in g5().iter().chain(&g7()) {
        g.check(p).unwrap();
    }
    g.check(&report(G8)).unwrap();
    let mut g = gate_for(B550M);
    for p in g6().iter().chain(&g7()) {
        g.check(p).unwrap();
    }
}

/// A message no shape of board may send.
fn refused_everywhere(row: &str, message: &[u8]) {
    for counts in [B650I, B550M, TOO_MANY] {
        let mut fresh = gate_for(counts);
        assert!(
            fresh.check(message).is_err(),
            "{row}: {:02X?} went out",
            &message[1..12]
        );
        // Nor in the middle of a frame.
        let mut mid = gate_for(B650I);
        mid.check(&report(G7_0)).unwrap();
        assert!(
            mid.check(message).is_err(),
            "{row}: {:02X?} went out mid-frame",
            &message[1..12]
        );
    }
}

#[test]
fn every_row_of_section_11_is_refused() {
    refused_everywhere("end of session", &out(&[0x12]));
    // Zone settings, every zone and effect, with a colour, a speed and FF at 8. The
    // zone stream `10 00 07 E2` is the one form of the row that goes out: see
    // `the_zone_effect_row_meets_the_zone_stream`.
    for zone in 0..=7u8 {
        for effect in 0..=255u8 {
            if (zone, effect) == (0x07, 0xE2) {
                continue;
            }
            let m = out(&[0x10, 0x00, zone, effect, 0x12, 0x34, 0x56, 0xE0, 0xFF]);
            refused_everywhere("zone setting", &m);
        }
        for effect in 0..=0x0F {
            // The all-zones forms: byte 9 (asrrgb) or byte 15 (OpenRGB) = 01.
            let mut m = out(&[0x10, 0x00, zone, effect, 0x12, 0x34, 0x56, 0xE0, 0xFF, 0x01]);
            refused_everywhere("all zones, byte 9", &m);
            m[1 + 9] = 0x00;
            m[1 + 15] = 0x01;
            refused_everywhere("all zones, byte 15", &m);
        }
        for level in [0x00, 0x40, 0xFF] {
            let m = out(&[
                0x10, 0x00, zone, 0x06, 0x12, 0x34, 0x56, 0x00, 0xFF, 0x00, level,
            ]);
            refused_everywhere("music", &m);
        }
        refused_everywhere("OpenRGB's set-up", &out(&[0x10, 0x00, zone, 0x0F]));
    }
    let signalrgb = out(&[0x10, 0x00, 0x02, 0x0E, 0xFF, 0xF2, 0x00, 0x6D, 0xFF]);
    refused_everywhere("SignalRGB's zone-mode set-up", &signalrgb);
    for table in 0..=255u8 {
        let counts = [0x01, 0x01, 0x50, 0x50, 0x1E, 0x1E, 0x05, 0x50];
        let mut openrgb = vec![0x15, 0x00, table];
        openrgb.extend(counts);
        refused_everywhere("table write (OpenRGB's layout)", &out(&openrgb));
        let mut asrrgb = vec![0x15, 0x00, 0x00, table];
        asrrgb.extend(counts);
        refused_everywhere("table write (asrrgb's layout)", &out(&asrrgb));
        if !(1..=3).contains(&table) {
            refused_everywhere("other table read", &out(&[0x14, 0x00, table]));
        }
        if table > 7 {
            refused_everywhere("zone read above 07", &out(&[0x11, 0x00, table]));
        }
    }
    for mode in 0..=255u8 {
        if mode != 0xE3 && mode != 0xE4 {
            refused_everywhere("target FF, other mode", &out(&[0x10, 0x00, 0xFF, mode]));
        }
        if mode != 0xE2 {
            refused_everywhere("target 07, other mode", &out(&[0x10, 0x00, 0x07, mode]));
        }
    }
    for mode in 0xE0..=0xEFu8 {
        for target in 0..=255u8 {
            let allowed = [(0xFF, 0xE3), (0xFF, 0xE4), (0x07, 0xE2)];
            if !allowed.contains(&(target, mode)) {
                refused_everywhere("other E-value", &out(&[0x10, 0x00, target, mode]));
            }
        }
    }
    let firmware = [
        0xA0, 0xA1, 0xA2, 0xA3, 0xA4, 0xA6, 0xAB, 0xAC, 0xAD, 0xAE, 0xB1, 0xC3, 0xC9, 0xCA, 0xD0,
        0xD1, 0xE0, 0xE1, 0xFF,
    ];
    for code in firmware {
        refused_everywhere("firmware channel", &out(&[code]));
        // A 32-bit code, a packet number 1 and data, as Nuvoton's packets go.
        refused_everywhere("firmware channel", &out(&[code, 0, 0, 0, 1, 0, 0, 0, 1]));
    }
    // ASRock's app opens its sessions with A4, packet number 1 and value 1.
    refused_everywhere(
        "ASRock's opening",
        &out(&[0xA4, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0]),
    );
    // A packet starting 00 00 00 00 continues a rewrite.
    refused_everywhere(
        "rewrite",
        &out(&[0x00, 0x00, 0x00, 0x00, 0x02, 0, 0, 0, 0x12, 0x34]),
    );
    for first in 0..=255u8 {
        if ![0x10, 0x11, 0x14].contains(&first) {
            refused_everywhere("other first byte", &out(&[first]));
            refused_everywhere("other first byte", &out(&[first, 0x00, 0x01]));
        }
    }
}

/// Section 11's row "`10 00 zz ee` with zz = 00 to 07, ee = any" also covers
/// `10 00 07 E2`, the zone stream of 4.4 and section 6 (open question 16). The gate
/// lets that out only as the zone stream: colours just for the zones the board has.
#[test]
fn the_zone_effect_row_meets_the_zone_stream() {
    let m = out(&[0x10, 0x00, 0x07, 0xE2, 0x12, 0x34, 0x56, 0xE0, 0xFF]);
    // The B650I has no zones 00 and 01, where those bytes sit.
    assert!(gate_for(B650I).check(&m).is_err());
    // The B550M has both: the same bytes are a zone stream, colours for zones 00 and 01.
    gate_for(B550M).check(&m).unwrap();
}

#[test]
fn only_10_11_and_14_get_through_and_only_in_their_forms() {
    let bodies: [&[u8]; 7] = [
        &[],
        &[0x00, 0x01],
        &[0x00, 0x02],
        &[0x00, 0x08],
        &[0x00, 0xFF, 0xE3, 0x00, 0x00, 0x2F, 0x01],
        &[0x00, 0x07, 0xE2],
        &[0x01, 0x01],
    ];
    let mut passed = Vec::new();
    for first in 0..=255u8 {
        for (i, body) in bodies.iter().enumerate() {
            let mut m = vec![first];
            m.extend_from_slice(body);
            if gate_for(B650I).check(&out(&m)).is_ok() {
                passed.push((first, i));
            }
        }
    }
    assert_eq!(
        passed,
        [
            (0x10, 4), // the first packet of a black frame
            (0x10, 5), // the zone stream, every colour 00
            (0x11, 0), // zone 00
            (0x11, 1), // zone 01
            (0x11, 2), // zone 02
            (0x14, 1), // table 01
            (0x14, 2), // table 02
        ]
    );
}

#[test]
fn reports_are_65_bytes_with_report_id_00() {
    let read = messages::read_table(1);
    let mut g = Gate::new();
    g.check(&read).unwrap();
    assert!(g.check(&read[1..]).unwrap_err().contains("65 bytes"));
    let mut long = read.to_vec();
    long.push(0);
    assert!(g.check(&long).is_err());
    let mut numbered = read;
    numbered[0] = 0x01;
    assert!(g.check(&numbered).unwrap_err().contains("report id"));
}

#[test]
fn continuation_packets_follow_their_first_packet_in_order() {
    let f = g7();
    let mut g = gate_for(B650I);
    assert!(g.check(&f[1]).unwrap_err().contains("right after"));
    g.check(&f[0]).unwrap();
    for p in &f[1..] {
        g.check(p).unwrap();
    }
    // A 17th packet.
    assert!(g.check(&f[1]).is_err());
    // A read ends the frame; so does a refused packet.
    g.check(&f[0]).unwrap();
    g.check(&messages::read_table(1)).unwrap();
    assert!(g.check(&f[1]).is_err());
    g.check(&f[0]).unwrap();
    assert!(g.check(&out(&[0x12])).is_err());
    assert!(g.check(&f[1]).is_err());
}

#[test]
fn colour_after_the_last_led_and_other_bytes_are_refused() {
    // The B650I has 160 LEDs: LED 160 is the 10th slot of packet 8, at offset 31.
    let mut frame = g5();
    frame[8][1 + 31] = 0x01;
    let mut g = gate_for(B650I);
    for p in &frame[..8] {
        g.check(p).unwrap();
    }
    assert!(g.check(&frame[8]).unwrap_err().contains("last LED"));
    // A board whose LEDs all fit in the first packet: a 12 V header and the
    // chipset's 5 LEDs, 6 in all. Slot 5 is the last one lit, slot 6 stays dark.
    let small = [1, 0, 0, 0, 5, 0, 0, 0];
    let mut first = report(G7_0);
    first[1 + messages::FIRST_AT + 3 * 5] = 0x01;
    gate_for(small).check(&first).unwrap();
    first[1 + messages::FIRST_AT + 3 * 6 + 2] = 0x01;
    assert!(
        gate_for(small)
            .check(&first)
            .unwrap_err()
            .contains("last LED")
    );
    // OpenRGB's bytes 6, 7 and 63, and byte 62.
    for (at, value) in [(6, 0xFF), (7, 0x00), (62, 0x01), (63, 0x65)] {
        let mut first = report(G7_0);
        first[1 + at] = value;
        assert!(
            gate_for(B650I).check(&first).is_err(),
            "byte {at} = {value:02X}"
        );
    }
    let mut next = gate_for(B650I);
    next.check(&report(G7_0)).unwrap();
    let mut second = report(G7_1_TO_15);
    second[1 + 63] = 0x65;
    assert!(next.check(&second).is_err());
    // The zone stream: no colour for zones the board lacks, nothing after byte 27.
    let mut zone0 = report(G8);
    zone0[1 + 4] = 0x01;
    assert!(
        gate_for(B650I)
            .check(&zone0)
            .unwrap_err()
            .contains("zone 00")
    );
    let mut tail = report(G8);
    tail[1 + 28] = 0x01;
    assert!(gate_for(B650I).check(&tail).is_err());
    // Reads carry nothing after their table or zone.
    let mut read = messages::read_table(1);
    read[1 + 3] = 0x01;
    assert!(Gate::new().check(&read).is_err());
}

#[test]
fn per_led_frames_carry_at_most_303_leds() {
    let mut g = gate_for(TOO_MANY);
    assert!(g.check(&report(G7_0)).unwrap_err().contains("303"));
    // Colours for zones 04 to 07, which this board doesn't have.
    assert!(
        g.check(&messages::zone_colours(&[[1, 2, 3]; ZONES]))
            .is_err()
    );
    let mut colours = [[0u8; 3]; ZONES];
    for c in colours.iter_mut().take(4) {
        *c = [1, 2, 3];
    }
    g.check(&messages::zone_colours(&colours)).unwrap();
    // Exactly 303 still fits.
    gate_for([1, 2, 100, 100, 100, 0, 0, 0])
        .check(&report(G7_0))
        .unwrap();
}

#[test]
fn a_closed_gate_lets_nothing_out() {
    let mut g = gate_for(B650I);
    g.close("test");
    assert!(
        g.check(&messages::read_table(1))
            .unwrap_err()
            .contains("test")
    );
    assert!(g.check(&report(G7_0)).is_err());
}

// ---------------------------------------------------------------------------
// Opening: reads (7.1, section 5)

#[test]
fn the_b650i_opens_with_the_golden_reads() {
    let (dev, c) = b650i_device("golden-reads");
    let mut zone3 = report(G4_REQUEST);
    zone3[1 + 2] = 0x03;
    let expected = vec![
        report(G1_REQUEST),
        report(G2_REQUEST),
        report(G3_REQUEST),
        report(G4_REQUEST),
        zone3,
    ];
    assert_eq!(c.writes(), expected);
    assert!(c.mock.features().is_empty());
    let zones: Vec<(&str, usize, Option<[usize; 2]>)> = dev
        .zones()
        .iter()
        .map(|z| (z.name.as_str(), z.led_count, z.resizable))
        .collect();
    assert_eq!(
        zones,
        [
            ("ARGB header 1", 80, Some([0, 80])),
            ("ARGB header 2", 80, Some([0, 80]))
        ]
    );
    assert_eq!(dev.tables.mask, 0x0C);
    assert_eq!(dev.tables.counts, [1, 1, 80, 80, 30, 30, 5, 80]);
}

#[test]
fn reports_waiting_are_dropped_before_each_read() {
    let c = Controller::b650i();
    // A stale reply to a table 01 read, which would say every zone is there.
    c.push(table_reply(1, &[0xFF]));
    c.push(table_reply(2, &[80; 8]));
    let dev = connect(c.clone(), meta("stale", None)).unwrap();
    assert_eq!(dev.tables.mask, 0x0C);
    assert_eq!(dev.zones().len(), 2);
}

#[test]
fn replies_are_matched_by_byte_3() {
    let c = Controller::b650i();
    c.set(|s| s.noise = true);
    let dev = connect(c.clone(), meta("noise", None)).unwrap();
    assert_eq!(dev.tables.counts, [1, 1, 80, 80, 30, 30, 5, 80]);
    // Short reports aren't replies either.
    assert!(!messages::answers(&[0, 0, 0], 0x01));
}

#[test]
fn a_read_is_tried_three_times_then_nothing_more_goes_out() {
    let c = Controller::b650i();
    c.set(|s| s.silent = true);
    let id = "silent";
    let err = connect(c.clone(), meta(id, None)).err().unwrap();
    assert!(err.contains("no reply in three tries"), "{err}");
    assert_eq!(c.writes(), vec![report(G1_REQUEST); 3]);
    // A later opening reads again, and drives the board once it answers.
    let found = Found {
        vid: 0x26CE,
        pid: 0x01A2,
        interface: 0,
        id: &meta(id, None).id,
    };
    identify(&found, &SUPPORTED[0]).unwrap();
    connect(Controller::b650i(), meta(id, None)).unwrap();
    // Every wait had a limit: 100 ms at most.
    assert!(
        c.waits().iter().all(|&w| (0..=100).contains(&w)),
        "{:?}",
        c.waits()
    );
}

#[test]
fn a_second_try_can_answer() {
    let c = Controller::b650i();
    c.set(|s| s.skip = 1);
    let dev = connect(c.clone(), meta("second-try", None)).unwrap();
    assert_eq!(
        c.writes()[..3],
        [report(G1_REQUEST), report(G1_REQUEST), report(G2_REQUEST)]
    );
    assert_eq!(dev.zones().len(), 2);
}

#[test]
fn an_unanswered_zone_read_ends_it_too() {
    let c = Controller::b650i();
    c.set(|s| s.zones.clear());
    let err = connect(c.clone(), meta("zones", None)).err().unwrap();
    assert!(err.contains("ARGB header 1"), "{err}");
    let w = c.writes();
    assert_eq!(w.len(), 3 + 3);
    assert_eq!(
        w[3..],
        [report(G4_REQUEST), report(G4_REQUEST), report(G4_REQUEST)]
    );
}

#[test]
fn a_board_without_zones_is_sent_nothing_more() {
    let c = Controller::with_tables(0x00, [1, 1, 80, 80, 5, 7, 8, 80], 0x00);
    let err = connect(c.clone(), meta("no-zones", None)).err().unwrap();
    assert!(err.contains("no lighting zones"), "{err}");
    assert_eq!(c.writes().len(), 3);
}

// ---------------------------------------------------------------------------
// Zones and layout (4.1, 4.3, 7.1 step 4, 2.2)

#[test]
fn a_zone_needs_its_mask_bit_and_a_real_count() {
    let t = messages::Tables {
        mask: 0b1011_1111,
        counts: [1, 0, 80, NO_ZONE, 5, 7, 8, 80],
        swap: 0,
    };
    // Zone 01: count 00; zone 03: 0x1E; zone 06: bit clear.
    assert_eq!(tables::frame_counts(&t, None), [1, 0, 80, 0, 5, 7, 0, 80]);
}

#[test]
fn the_five_known_boards_take_the_descriptions_counts_by_exact_name() {
    let t = messages::Tables {
        mask: 0x7F,
        counts: [1, 1, 80, 80, NO_ZONE, 7, 12, NO_ZONE],
        swap: 0,
    };
    // The X570 Taichi Razer Edition's chipset really has 30 LEDs.
    let k = tables::known(Some("X570 Taichi Razer Edition")).unwrap();
    assert_eq!(
        tables::frame_counts(&t, Some(k)),
        [1, 1, 80, 80, 30, 7, 12, 0]
    );
    assert_eq!(tables::frame_counts(&t, None), [1, 1, 80, 80, 0, 7, 12, 0]);
    let names: Vec<&str> = KNOWN.iter().map(|k| k.name).collect();
    assert_eq!(
        names,
        [
            "X570 Taichi Razer Edition",
            "B550M Steel Legend",
            "B650M Pro RS WiFi",
            "X870E Nova WiFi",
            "X870 Steel Legend WiFi"
        ]
    );
    assert!(tables::known(Some(" X870E Nova WiFi\n")).is_some());
    for near in [
        "x870e nova wifi",
        "X870E Nova WiFi (MS-1234)",
        "B550 Steel Legend",
        "",
    ] {
        assert!(tables::known(Some(near)).is_none(), "{near}");
    }
    assert!(tables::known(None).is_none());
}

#[test]
fn zones_are_named_and_sized_as_section_4_1_says() {
    let c = Controller::with_tables(0xFF, [1, 1, 60, 40, 5, 7, 8, 20], 0x00);
    let dev = connect(c, meta("names", None)).unwrap();
    let zones: Vec<(&str, usize, Option<[usize; 2]>, bool)> = dev
        .zones()
        .iter()
        .map(|z| {
            (
                z.name.as_str(),
                z.led_count,
                z.resizable,
                z.layout == ZoneLayout::Single,
            )
        })
        .collect();
    assert_eq!(
        zones,
        [
            ("12 V RGB header 1", 1, None, true),
            ("12 V RGB header 2", 1, None, true),
            ("ARGB header 1", 60, Some([0, 60]), false),
            ("ARGB header 2", 40, Some([0, 40]), false),
            ("Chipset", 5, None, false),
            ("I/O cover", 7, None, false),
            ("Board strip", 8, None, false),
            ("ARGB header 3 or audio LEDs", 20, Some([0, 20]), false),
        ]
    );
    let nova = Controller::with_tables(0xED, [1, 0, 80, 80, 0, 15, 10, 80], 0x00);
    let dev = connect(nova, meta("nova", Some("X870E Nova WiFi"))).unwrap();
    assert_eq!(dev.zones().last().unwrap().name, "ARGB header 3");
}

#[test]
fn leds_sit_where_section_4_3_puts_them() {
    assert_eq!(messages::led_at(0), (0, 8));
    assert_eq!(messages::led_at(17), (0, 59));
    assert_eq!(messages::led_at(18), (1, 4));
    assert_eq!(messages::led_at(36), (1, 58));
    assert_eq!(messages::led_at(37), (2, 4));
    assert_eq!(messages::led_at(79), (4, 16));
    assert_eq!(messages::led_at(80), (4, 19));
    assert_eq!(messages::led_at(302), (15, 58));
    assert_eq!(messages::FRAME_LEDS, 303);
}

// ---------------------------------------------------------------------------
// Frames (13 G5 to G8, 7.3)

#[test]
fn g5_a_per_led_frame_on_the_b650i() {
    let (mut dev, c) = b650i_device("g5");
    dev.start().unwrap();
    assert_eq!(c.writes().len(), 5, "start sends nothing");
    c.clear();
    dev.write_frame(&g5_colours()).unwrap();
    assert_eq!(c.writes(), g5());
    assert_allowed(&c.writes(), B650I);
    assert_eq!(dev.capabilities().output, OutputMode::Live { max_fps: FPS });
}

#[test]
fn g6_every_kind_of_zone() {
    let c = Controller::b550m();
    let mut dev = connect(c.clone(), meta("g6", Some("B550M Steel Legend"))).unwrap();
    // Zones 00 to 06 were read; zone 07 isn't on this board.
    let reads: Vec<u8> = c.writes()[3..].iter().map(|w| w[1 + 2]).collect();
    assert_eq!(reads, [0, 1, 2, 3, 4, 5, 6]);
    dev.start().unwrap();
    c.clear();
    dev.write_frame(&g6_colours()).unwrap();
    assert_eq!(c.writes(), g6());
    assert_allowed(&c.writes(), B550M);
}

#[test]
fn g7_a_black_frame_when_stopping_with_off() {
    let (mut dev, c) = b650i_device("g7");
    dev.start().unwrap();
    dev.write_frame(&g5_colours()).unwrap();
    c.clear();
    // By default nothing goes out: the last frame stays (7.5).
    dev.stop().unwrap();
    assert!(c.writes().is_empty());
    dev.set_option(OPTION_ON_EXIT, &json!("Off")).unwrap();
    dev.start().unwrap();
    c.clear();
    dev.stop().unwrap();
    assert_eq!(c.writes(), g7());
}

#[test]
fn g8_one_colour_per_zone() {
    let (mut dev, c) = b650i_device("g8");
    dev.set_option(OPTION_ZONE_STREAM, &json!(true)).unwrap();
    assert_eq!(
        dev.capabilities().output,
        OutputMode::ZoneColors { max_fps: FPS }
    );
    dev.start().unwrap();
    c.clear();
    let mut colors = vec![Rgb::new(0x40, 0x50, 0x60); 80];
    colors.extend(repeat_n(Rgb::new(0x41, 0x51, 0x61), 80));
    dev.write_frame(&colors).unwrap();
    assert_eq!(c.writes(), vec![report(G8)]);
    // Stopping with "off" sends the zone stream with every colour 00.
    dev.set_option(OPTION_ON_EXIT, &json!("Off")).unwrap();
    c.clear();
    dev.stop().unwrap();
    assert_eq!(c.writes(), vec![out(&[0x10, 0x00, 0x07, 0xE2])]);
    // Back to per LED: the next frame is a per-LED one.
    dev.set_option(OPTION_ZONE_STREAM, &json!(false)).unwrap();
    dev.start().unwrap();
    c.clear();
    dev.write_frame(&g5_colours()).unwrap();
    assert_eq!(c.writes(), g5());
}

#[test]
fn a_zone_streams_colour_is_its_leds_averaged() {
    let mut zones = layout::zones(&B550M, 0x00, false);
    // The chipset, I/O cover and board strip set to no LEDs.
    for z in &mut zones[4..] {
        z.info.led_count = 0;
    }
    let colors = [
        vec![Rgb::new(10, 20, 30), Rgb::new(0, 0, 0)],
        vec![Rgb::new(100, 0, 0); 40],
        vec![Rgb::new(0, 0, 0); 40],
        vec![Rgb::new(0, 0, 200); 80],
    ]
    .concat();
    let c = layout::zone_colours(&zones, &colors);
    // Each zone's LEDs averaged, green first: RGB 1, RGB 2, ARGB 1 half lit, ARGB 2.
    assert_eq!(c[..4], [[20, 10, 30], [0, 0, 0], [0, 50, 0], [0, 0, 200]]);
    // Zones without LEDs, and zone 07, which the board lacks: black.
    assert_eq!(c[4..], [[0, 0, 0]; 4]);
}

#[test]
fn fewer_leds_than_stored_get_black_and_more_are_refused() {
    let (mut dev, c) = b650i_device("fewer");
    dev.set_zone_size(0, 10).unwrap();
    assert_eq!(dev.total_leds(), 90);
    dev.start().unwrap();
    c.clear();
    let mut colors = vec![Rgb::new(1, 2, 3); 10];
    colors.extend(repeat_n(Rgb::new(4, 5, 6), 80));
    dev.write_frame(&colors).unwrap();
    let leds = frame_leds(&c.writes());
    assert_eq!(leds[..10], [[2, 1, 3]; 10]);
    assert_eq!(leds[10..80], [[0, 0, 0]; 70]);
    assert_eq!(leds[80..160], [[5, 4, 6]; 80]);
    assert_eq!(leds[160..], [[0, 0, 0]; 143]);
    assert_allowed(&c.writes(), B650I);
    // No more than stored: the user raises it in ASRock's app.
    let err = dev.set_zone_size(1, 81).unwrap_err().to_string();
    assert!(
        err.contains("80 LEDs stored") && err.contains("ASRock"),
        "{err}"
    );
    assert!(dev.set_zone_size(2, 1).is_err());
    // Fixed zones and 12 V headers keep their counts.
    let mut b550m = connect(
        Controller::b550m(),
        meta("fixed", Some("B550M Steel Legend")),
    )
    .unwrap();
    for fixed in [0, 1, 4, 5, 6] {
        assert!(b550m.set_zone_size(fixed, 1).is_err(), "zone {fixed}");
    }
    b550m.set_zone_size(2, 0).unwrap();
}

#[test]
fn more_than_303_leds_get_the_zone_stream_only() {
    let c = Controller::with_tables(
        0x0F,
        [1, 1, 200, 200, NO_ZONE, NO_ZONE, NO_ZONE, NO_ZONE],
        0,
    );
    let mut dev = connect(c.clone(), meta("too-many", None)).unwrap();
    let caps = dev.capabilities();
    assert!(matches!(caps.output, OutputMode::ZoneColors { .. }));
    assert!(
        caps.notes.iter().any(|n| n.contains("402 LEDs")),
        "{:?}",
        caps.notes
    );
    assert!(dev.options().iter().all(|o| o.key != OPTION_ZONE_STREAM));
    // Turning the setting off changes nothing.
    dev.set_option(OPTION_ZONE_STREAM, &json!(false)).unwrap();
    dev.start().unwrap();
    c.clear();
    dev.write_frame(&vec![Rgb::new(9, 8, 7); dev.total_leds()])
        .unwrap();
    let w = c.writes();
    assert_eq!(w.len(), 1);
    assert_eq!(w[0][1..5], [0x10, 0x00, 0x07, 0xE2]);
    assert_eq!(w[0][5..17], [8, 9, 7, 8, 9, 7, 8, 9, 7, 8, 9, 7]);
    assert_allowed(&w, TOO_MANY);
}

#[test]
fn swap_bits_set_the_default_order_and_are_never_written() {
    let c = Controller::b550m();
    let mut dev = connect(c.clone(), meta("swap", Some("B550M Steel Legend"))).unwrap();
    let swaps: Vec<(String, serde_json::Value, Option<String>)> = dev
        .options()
        .into_iter()
        .filter(|o| o.key.starts_with(OPTION_SWAP))
        .map(|o| (o.key, o.default, o.group))
        .collect();
    let keys: Vec<&str> = swaps.iter().map(|s| s.0.as_str()).collect();
    assert_eq!(
        keys,
        [
            "swap_red_green_0",
            "swap_red_green_1",
            "swap_red_green_2",
            "swap_red_green_3",
            "swap_red_green_4",
            "swap_red_green_5",
            "swap_red_green_6"
        ]
    );
    // Only the board strip's bit (0x40) is set.
    let defaults: Vec<bool> = swaps.iter().map(|s| s.1 == json!(true)).collect();
    assert_eq!(defaults, [false, false, false, false, false, false, true]);
    assert!(
        swaps
            .iter()
            .all(|s| s.2.as_deref() == Some(OPTION_GROUP_LAYOUT))
    );
    // Flipping ARGB header 1 sends its colours red first.
    dev.set_option("swap_red_green_2", &json!(true)).unwrap();
    dev.start().unwrap();
    c.clear();
    dev.write_frame(&g6_colours()).unwrap();
    let leds = frame_leds(&c.writes());
    assert_eq!(leds[2..82], [[0x40, 0x50, 0x60]; 80]);
    assert_eq!(leds[82..162], [[0x51, 0x41, 0x61]; 80]);
    assert!(
        dev.set_option("swap_red_green_7", &json!(true)).is_err(),
        "no zone 07"
    );
    assert!(dev.set_option("swap_red_green_2", &json!("yes")).is_err());
    assert!(
        c.writes().iter().all(|w| w[1] != 0x15),
        "a table write went out"
    );
}

#[test]
fn only_changes_go_out() {
    let (mut dev, c) = b650i_device("changes");
    dev.start().unwrap();
    let frame = g5_colours();
    dev.write_frame(&frame).unwrap();
    c.clear();
    dev.write_frame(&frame).unwrap();
    assert!(c.writes().is_empty());
    assert_eq!(dev.resend(), Resend::NEVER);
    dev.forget_shown();
    dev.write_frame(&frame).unwrap();
    assert_eq!(c.writes().len(), PACKETS);
    assert!(
        dev.write_frame(&frame[1..]).is_err(),
        "a frame of the wrong size"
    );
}

#[test]
fn each_packet_waits_for_a_reply_of_at_most_50_ms() {
    let (mut dev, c) = b650i_device("waits");
    dev.start().unwrap();
    c.set(|s| s.waits.clear());
    dev.write_frame(&g5_colours()).unwrap();
    let waits = c.waits();
    // The drain reads without waiting, then one wait of 50 ms after each packet.
    let packet_waits: Vec<i32> = waits.iter().copied().filter(|&w| w > 0).collect();
    assert_eq!(packet_waits, vec![50; PACKETS]);
    assert!(waits.iter().all(|&w| (0..=50).contains(&w)));
}

// ---------------------------------------------------------------------------
// Errors: reopen once, then give up (section 8)

#[test]
fn three_frames_without_replies_reopen_once_then_give_up() {
    let id = "give-up";
    let (mut dev, c) = {
        let c = Controller::b650i();
        (connect(c.clone(), meta(id, None)).unwrap(), c)
    };
    dev.start().unwrap();
    c.set(|s| s.quiet_streams = true);
    let frame = |v: u8| vec![Rgb::new(v, v, v); 160];
    dev.write_frame(&frame(1)).unwrap();
    dev.write_frame(&frame(2)).unwrap();
    // Every packet still went out: a missing reply doesn't stop a frame.
    assert_eq!(c.writes().len(), 5 + 2 * PACKETS);
    assert!(matches!(
        dev.write_frame(&frame(3)),
        Err(DeviceError::Disconnected)
    ));
    let found = Found {
        vid: 0x26CE,
        pid: 0x01A2,
        interface: 0,
        id: &meta(id, None).id,
    };
    identify(&found, &SUPPORTED[0]).unwrap();
    // Nothing more goes out on this handle, not even at stop.
    dev.set_option(OPTION_ON_EXIT, &json!("Off")).unwrap();
    c.clear();
    assert!(matches!(
        dev.write_frame(&frame(4)),
        Err(DeviceError::Disconnected)
    ));
    dev.stop().unwrap();
    assert!(c.writes().is_empty());
    // Opened again: the tables are read again; it fails again, and is given up.
    let c2 = Controller::b650i();
    let mut dev2 = connect(c2.clone(), meta(id, None)).unwrap();
    assert_eq!(
        c2.writes()[..3],
        [report(G1_REQUEST), report(G2_REQUEST), report(G3_REQUEST)]
    );
    dev2.start().unwrap();
    c2.set(|s| s.quiet_streams = true);
    for v in 1..=2 {
        dev2.write_frame(&frame(v)).unwrap();
    }
    assert!(matches!(
        dev2.write_frame(&frame(3)),
        Err(DeviceError::Disconnected)
    ));
    let err = identify(&found, &SUPPORTED[0]).unwrap_err();
    assert!(err.contains("stopped driving the board"), "{err}");
}

#[test]
fn a_good_frame_after_reopening_ends_the_retry() {
    let id = "retry";
    let c = Controller::b650i();
    let mut dev = connect(c.clone(), meta(id, None)).unwrap();
    dev.start().unwrap();
    // A write fails: the controller went away.
    c.set(|s| s.gone = true);
    assert!(matches!(
        dev.write_frame(&g5_colours()),
        Err(DeviceError::Disconnected)
    ));
    assert!(remember(&meta(id, None).id, |r| r.failed_once));
    let c2 = Controller::b650i();
    let mut dev2 = connect(c2.clone(), meta(id, None)).unwrap();
    dev2.start().unwrap();
    dev2.write_frame(&g5_colours()).unwrap();
    assert!(!remember(&meta(id, None).id, |r| r.failed_once));
    // A missed reply here and there doesn't count once replies come again.
    c2.set(|s| s.quiet_streams = true);
    dev2.write_frame(&vec![Rgb::new(1, 1, 1); 160]).unwrap();
    dev2.write_frame(&vec![Rgb::new(2, 2, 2); 160]).unwrap();
    c2.set(|s| s.quiet_streams = false);
    dev2.write_frame(&vec![Rgb::new(3, 3, 3); 160]).unwrap();
    c2.set(|s| s.quiet_streams = true);
    dev2.write_frame(&vec![Rgb::new(4, 4, 4); 160]).unwrap();
    dev2.write_frame(&vec![Rgb::new(5, 5, 5); 160]).unwrap();
}

#[test]
fn after_a_stop_the_tables_are_read_again() {
    let (mut dev, c) = b650i_device("again");
    dev.start().unwrap();
    dev.stop().unwrap();
    c.clear();
    dev.start().unwrap();
    assert_eq!(
        c.writes(),
        [report(G1_REQUEST), report(G2_REQUEST), report(G3_REQUEST)]
    );
    dev.write_frame(&g5_colours()).unwrap();
    // Other counts stored meanwhile: opened afresh, not counted as a failure.
    dev.stop().unwrap();
    c.set(|s| {
        s.tables
            .insert(2, table_reply(2, &[1, 1, 60, 80, 30, 30, 5, 80]));
    });
    c.clear();
    assert!(matches!(dev.start(), Err(DeviceError::Disconnected)));
    assert_eq!(c.writes().len(), 3);
    assert!(!remember(&dev.info.id, |r| r.failed_once));
    dev.stop().unwrap();
    assert!(matches!(
        dev.write_frame(&g5_colours()),
        Err(DeviceError::Disconnected)
    ));
    assert_eq!(c.writes().len(), 3);
}

#[test]
fn unanswered_reads_after_a_stop_reopen_and_dont_count_as_a_failure() {
    let (mut dev, c) = b650i_device("reread");
    dev.start().unwrap();
    dev.stop().unwrap();
    c.set(|s| s.silent = true);
    c.clear();
    assert!(matches!(dev.start(), Err(DeviceError::Disconnected)));
    assert_eq!(c.writes(), vec![report(G1_REQUEST); 3]);
    // Nothing more on that handle.
    assert!(matches!(dev.start(), Err(DeviceError::Disconnected)));
    assert_eq!(c.writes().len(), 3);
    assert!(!remember(&dev.info.id, |r| r.failed_once));
}

// ---------------------------------------------------------------------------
// Sleep (7.6)

#[test]
fn before_a_sleep_off_is_a_black_frame_and_nothing_else_goes_out() {
    let (mut dev, c) = b650i_device("sleep");
    let choices = dev.sleep_lighting();
    assert!(choices.off_and_dim && choices.effects.is_empty());
    assert!(choices.note.unwrap().contains("no dimmed look"));
    dev.start().unwrap();
    dev.write_frame(&g5_colours()).unwrap();
    c.clear();
    let last = g5_colours();
    assert!(
        dev.show_sleep(&SleepShow::Dim {
            level: 0.3,
            last: &last
        })
        .is_err()
    );
    assert!(dev.show_sleep(&SleepShow::Effect("rainbow")).is_err());
    assert!(c.writes().is_empty());
    dev.show_sleep(&SleepShow::Off).unwrap();
    assert_eq!(c.writes(), g7());
}

// ---------------------------------------------------------------------------
// Options and notes

#[test]
fn options_and_their_defaults() {
    let (mut dev, _) = b650i_device("options");
    let options = dev.options();
    let keys: Vec<&str> = options.iter().map(|o| o.key.as_str()).collect();
    assert_eq!(
        keys,
        [
            OPTION_ON_EXIT,
            OPTION_ZONE_STREAM,
            "swap_red_green_2",
            "swap_red_green_3"
        ]
    );
    let on_exit = &options[0];
    assert_eq!(on_exit.default, json!("Keep the last colours"));
    assert!(
        matches!(&on_exit.kind, OptionKind::Choice { options } if options == &["Keep the last colours", "Off"])
    );
    assert_eq!(options[1].default, json!(false));
    assert_eq!(options[1].group.as_deref(), Some(OPTION_GROUP_OUTPUT));
    assert!(dev.set_option(OPTION_ON_EXIT, &json!("Rainbow")).is_err());
    assert!(dev.set_option("argb_gen1", &json!(true)).is_err());
    dev.set_option(OPTION_ON_EXIT, &json!("Off")).unwrap();
    assert_eq!(dev.options()[0].value, json!("Off"));
}

#[test]
fn the_notes_say_what_was_found_and_what_to_avoid() {
    let (dev, _) = b650i_device("notes");
    let notes = dev.capabilities().notes;
    let all = notes.join("\n");
    assert!(
        all.contains("ARGB header 1 off, ARGB header 2 off"),
        "{all}"
    );
    assert!(all.contains("Polychrome RGB must not run"), "{all}");
    assert!(all.contains("power cut"), "{all}");
    assert!(all.contains("LED counts come from the board"), "{all}");
    // A program already streaming: E3 in the zone reads.
    let c = Controller::b650i();
    c.set(|s| {
        s.zones.insert(2, zone_reply(2, 0xE3));
    });
    let dev = connect(c, meta("streaming", None)).unwrap();
    assert!(
        dev.capabilities()
            .notes
            .iter()
            .any(|n| n.contains("already sending live colours"))
    );
    // An effect outside the list.
    let c = Controller::b650i();
    c.set(|s| {
        s.zones.insert(3, zone_reply(3, 0x3A));
    });
    let dev = connect(c, meta("odd-effect", None)).unwrap();
    assert!(
        dev.capabilities()
            .notes
            .iter()
            .any(|n| n.contains("ARGB header 2 effect 3A"))
    );
    // A known board whose stored ARGB count isn't the table's.
    let c = Controller::with_tables(0xED, [1, 0, 60, 80, 0, 15, 10, 80], 0x00);
    let dev = connect(c, meta("mismatch", Some("X870E Nova WiFi"))).unwrap();
    let all = dev.capabilities().notes.join("\n");
    assert!(all.contains("stores 60 LEDs for ARGB header 1"), "{all}");
    assert!(!all.contains("for ARGB header 2"), "{all}");
    assert_eq!(dev.zones()[1].led_count, 80, "the frame follows the table");
    // The DeskMini.
    let mut m = meta("deskmini", None);
    m.pid = DESKMINI;
    let dev = connect(Controller::b650i(), m).unwrap();
    assert!(
        dev.capabilities()
            .notes
            .iter()
            .any(|n| n.contains("DeskMini X300"))
    );
}

#[test]
fn detection_shows_the_stored_counts_and_reads_nothing_new() {
    use candela_core::Detection;
    let (mut dev, c) = b650i_device("detect");
    c.clear();
    assert_eq!(dev.detection(), Detection::BOTH, "ARGB headers are resizable");
    let found = dev.detect_attached().unwrap();
    assert!(c.writes().is_empty(), "nothing is sent");
    let stored: Vec<Option<usize>> = found.channels.iter().map(|ch| ch.leds).collect();
    let zones: Vec<Option<usize>> = dev.zones().iter().map(|z| Some(z.led_count)).collect();
    assert_eq!(stored, zones, "the counts stored on the board");
    assert!(found.channels.iter().all(|ch| ch.devices.is_empty() && !ch.unknown));
    assert!(found.notes[0].contains("stored on the board"));
}

#[test]
fn parts_fit_within_the_count_stored_on_the_board_and_send_what_it_sent() {
    use candela_core::with_parts::{Ports, WithParts};
    let colours = |n: usize| (0..n).map(|i| Rgb::new(i as u8, 1, 2)).collect::<Vec<_>>();
    let (mut plain, pc) = b650i_device("parts-plain");
    plain.set_zone_size(0, 32).unwrap();
    plain.start().unwrap();
    pc.clear();
    plain.write_frame(&colours(plain.total_leds())).unwrap();
    let want = pc.writes();

    let (dev, c) = b650i_device("parts");
    let mut dev = WithParts::new(Box::new(dev), Ports::resizable());
    let limits = dev.setup().unwrap().limits;
    let stored = limits["limits"][0]["max_leds"].as_u64().unwrap();
    assert_eq!(stored, 80, "the count stored on the board is the most");
    c.clear();
    // The second header keeps its 80 LEDs (a channel left out is empty).
    dev.set_setup(&serde_json::json!({ "channels": [
        { "devices": [{ "component": "corsair.rgb.ll120", "count": 2 }] }, { "devices": [{ "leds": 80 }] } ] }))
    .unwrap();
    assert!(c.writes().is_empty(), "choosing parts sends nothing");
    dev.start().unwrap();
    c.clear();
    dev.write_frame(&colours(dev.total_leds())).unwrap();
    assert_eq!(c.writes(), want, "the same packets as 32 LEDs set by hand");
    // Never above what is stored: 6 × 16 is 16 over.
    let e = dev
        .set_setup(&serde_json::json!({ "channels": [{ "devices": [{ "component": "corsair.rgb.ll120", "count": 6 }] }] }))
        .unwrap_err()
        .to_string();
    assert!(e.contains("96 LEDs: 16 over the 80"), "{e}");
}
