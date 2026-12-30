//! Tests from the description's golden packets (section 13) and forbidden list
//! (section 11), against [`MockIo`] only.

use super::boards::{BOARDS, Board, Drive, Header, Ids};
use super::gate::{Gate, Out};
use super::layout::{self, Argb, Place};
use super::reports::{self, Mode, Target, Variant};
use super::*;
use crate::hid_util::MockIo;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const ZERO: Timing = Timing {
    gap: Duration::ZERO,
    after_switch: Duration::ZERO,
    reply: Duration::ZERO,
};

/// A byte dump as the description prints it: `offset: bytes  name` lines, and
/// `a–b: all 00` for runs of zeros.
fn golden(dump: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for line in dump.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let (at, rest) = line
            .split_once(':')
            .unwrap_or_else(|| panic!("no offset: {line}"));
        let rest = rest.trim_start();
        if let Some((from, to)) = at.split_once('–') {
            let (from, to): (usize, usize) =
                (from.trim().parse().unwrap(), to.trim().parse().unwrap());
            assert_eq!(rest, "all 00", "{line}");
            assert_eq!(out.len(), from, "{line}");
            out.resize(to + 1, 0);
            continue;
        }
        assert_eq!(out.len(), at.trim().parse::<usize>().unwrap(), "{line}");
        // The bytes end where two spaces start the record's name.
        let bytes = rest.split("  ").next().unwrap();
        out.extend(
            bytes
                .split(' ')
                .map(|b| u8::from_str_radix(b, 16).unwrap_or_else(|_| panic!("{b} in {line}"))),
        );
    }
    out
}

const G1: &str = "
  0: 52                                report id
  1: 01 00 FF 00 28 00 FF 00 80 00     JRGB1
 11: 01 FF 00 00 2A FF 00 00 80 00     JPIPE1
 21: 01 FF 00 00 2A FF 00 00 80 00     JPIPE2
 31: 01 00 FF 00 28 00 FF 00 80 00 64  A1 (JRAINBOW1)
 42: 01 00 FF 00 28 00 FF 00 80 00 64  A2 (JRAINBOW2)
 53: 00 00 00 00 28 00 00 00 82 50 0A  third header
 64: 01 FF 00 00 28 00 00 00 80 00     record 7
 74: 01 FF 00 00 2A FF 00 00 81 00     onboard master
 84: 01 FF 00 00 28 00 FF 00 80 00     onboard 1
 94: 01 FF 00 00 28 00 FF 00 80 00     onboard 2
104: 01 FF 00 00 28 00 FF 00 80 00     onboard 3
114: 01 FF 00 00 28 00 FF 00 80 00     onboard 4
124: 01 FF 00 00 28 00 FF 00 80 00     onboard 5
134: 01 FF 00 00 28 00 FF 00 80 00     onboard 6
144: 01 FF 00 00 28 00 FF 00 80 00     onboard 7
154: 01 FF 00 00 28 00 FF 00 80 00     onboard 8
164: 01 FF 00 00 28 00 FF 00 80 00     onboard 9
174: 01 00 FF 00 28 00 FF 00 80 00     JRGB2
184: 00                                store byte
";

const G2: &str = "
 0: 01 B0 CC CC CC CC CC CC CC CC CC CC CC CC CC CC
16: CC CC CC CC CC CC CC CC CC CC CC CC CC CC CC CC
32: CC CC CC CC CC CC CC CC CC CC CC CC CC CC CC CC
48: CC CC CC CC CC CC CC CC CC CC CC CC CC CC CC CC
";

const G3: &str = "
  0: 52                                report id
  1: 01 00 00 00 08 00 00 00 80 00     JRGB1
 11: 01 00 00 00 2A 00 00 00 80 00     JPIPE1
 21: 01 00 00 00 2A 00 00 00 80 00     JPIPE2
 31: 01 00 00 00 29 00 00 00 80 00 28  A1 (JRAINBOW1)
 42: 01 00 00 00 29 00 00 00 80 00 28  A2 (JRAINBOW2)
 53: 01 00 00 00 29 00 00 00 82 00 78  third header
 64: 01 00 00 00 28 00 00 00 80 00     record 7
 74: 25 00 00 00 A9 00 00 00 BF 00     onboard master
 84: 01 00 00 00 28 00 00 00 80 00     onboard 1
 94: 01 00 00 00 28 00 00 00 80 00     onboard 2
104: 01 00 00 00 28 00 00 00 80 00     onboard 3
114: 01 00 00 00 28 00 00 00 80 00     onboard 4
124: 01 00 00 00 28 00 00 00 80 00     onboard 5
134: 01 00 00 00 28 00 00 00 80 00     onboard 6
144: 01 00 00 00 28 00 00 00 80 00     onboard 7
154: 01 00 00 00 28 00 00 00 80 00     onboard 8
164: 01 00 00 00 28 00 00 00 80 00     onboard 9
174: 01 00 00 00 2A 00 00 00 80 00     JRGB2
184: 00                                store byte
";

const G4: &str = "
  0: 52                                report id
  1: 01 00 00 00 08 00 00 00 80 00     JRGB1
 11: 01 00 00 00 2A 00 00 00 80 00     JPIPE1
 21: 01 00 00 00 2A 00 00 00 80 00     JPIPE2
 31: 25 00 00 00 29 00 00 00 80 00 C8  A1 (JRAINBOW1)
 42: 25 00 00 00 29 00 00 00 80 00 F0  A2 (JRAINBOW2)
 53: 25 00 00 00 29 00 00 00 82 00 F0  third header
 64: 01 00 00 00 28 00 00 00 80 00     record 7
 74: 25 00 00 00 A9 00 00 00 B1 00     onboard master
 84: 01 00 00 00 28 00 00 00 80 00     onboard 1
 94: 01 00 00 00 28 00 00 00 80 00     onboard 2
104: 01 00 00 00 28 00 00 00 80 00     onboard 3
114: 01 00 00 00 28 00 00 00 80 00     onboard 4
124: 01 00 00 00 28 00 00 00 80 00     onboard 5
134: 01 00 00 00 28 00 00 00 80 00     onboard 6
144: 01 00 00 00 28 00 00 00 80 00     onboard 7
154: 01 00 00 00 28 00 00 00 80 00     onboard 8
164: 01 00 00 00 28 00 00 00 80 00     onboard 9
174: 01 00 00 00 2A 00 00 00 80 00     JRGB2
184: 00                                store byte
";

const G5: &str = "
  0: 52                                report id
  1: 01 00 00 00 08 00 00 00 80 00     JRGB1
 11: 01 00 00 00 2A 00 00 00 80 00     JPIPE1
 21: 01 00 00 00 2A 00 00 00 80 00     JPIPE2
 31: 25 00 00 00 29 00 00 00 80 00 C8  A1 (JRAINBOW1)
 42: 25 00 00 00 29 00 00 00 80 00 F0  A2 (JRAINBOW2)
 53: 01 00 00 00 29 00 00 00 82 00 78  third header
 64: 01 00 00 00 28 00 00 00 80 00     record 7
 74: 25 00 00 00 A9 00 00 00 B1 00     onboard master
 84: 01 00 00 00 28 00 00 00 80 00     onboard 1
 94: 01 00 00 00 28 00 00 00 80 00     onboard 2
104: 01 00 00 00 28 00 00 00 80 00     onboard 3
114: 01 00 00 00 28 00 00 00 80 00     onboard 4
124: 01 00 00 00 28 00 00 00 80 00     onboard 5
134: 01 00 00 00 28 00 00 00 80 00     onboard 6
144: 01 00 00 00 28 00 00 00 80 00     onboard 7
154: 01 00 00 00 28 00 00 00 80 00     onboard 8
164: 01 00 00 00 28 00 00 00 80 00     onboard 9
174: 01 00 00 00 2A 00 00 00 80 00     JRGB2
184: 00                                store byte
";

const G6: &str = "
  0: 53 25 06 00 00 FF 00 00 00 FF 00 00 00 FF FF FF
 16: FF 10 20 30 40 50 60 FF 80 00 01 02 03 00 00 00
 32–111: all 00
112: 00 04 05 06 00 00 00 00 00 00 00 00 00 00 00 00
128: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
144: 00 00 07 08 09 00 00 00 00 00 00 00 00 00 00 00
160–191: all 00
192: 00 00 00 00 00 00 00 00 00 00 00 0A 0B 0C 00 00
208–724: all 00
";

const G7A: &str = "
  0: 53 25 04 00 00 11 22 33 11 22 33 11 22 33 11 22
 16: 33 11 22 33 11 22 33 11 22 33 11 22 33 11 22 33
 32: 11 22 33 11 22 33 11 22 33 11 22 33 11 22 33 11
 48: 22 33 11 22 33 11 22 33 11 22 33 11 22 33 11 22
 64: 33 11 22 33 11 22 33 11 22 33 11 22 33 11 22 33
 80: 11 22 33 11 22 33 11 22 33 11 22 33 11 22 33 11
 96: 22 33 11 22 33 11 22 33 11 22 33 11 22 33 11 22
112: 33 11 22 33 11 22 33 11 22 33 11 22 33 11 22 33
128: 11 22 33 11 22 33 11 22 33 11 22 33 11 22 33 11
144: 22 33 11 22 33 11 22 33 11 22 33 11 22 33 11 22
160: 33 11 22 33 11 22 33 11 22 33 11 22 33 11 22 33
176: 11 22 33 11 22 33 FF 00 00 00 00 00 00 00 00 00
192–724: all 00
";

const G7B: &str = "
  0: 53 25 04 01 00 C8 96 64 00 00 00 00 00 FF 00 00
 16–724: all 00
";

const G7C: &str = "
  0: 53 25 05 00 00 AB CD EF 01 01 01 00 00 00 00 00
 16–724: all 00
";

const G7D: &str = "
  0: 53 25 06 00 00 20 00 00 21 00 00 22 00 00 23 00
 16: 00 24 00 00 25 00 00 26 00 00 27 00 00 28 00 00
 32: 00 40 00 00 41 00 00 00 50 00 00 51 00 00 52 00
 48: 00 53 FF FF 00 00 00 00 00 00 00 00 00 00 00 00
 64–724: all 00
";

const G8: &str = "
  0: 52                                report id
  1: 01 FF 00 00 28 FF 00 00 80 00     JRGB1
 11: 01 00 00 00 28 00 00 00 80 00     JPIPE1
 21: 01 00 00 00 28 00 00 00 80 00     JPIPE2
 31: 01 00 00 FF 28 00 00 FF 80 00 64  A1 (JRAINBOW1)
 42: 01 FF FF FF 28 FF FF FF 80 00 64  A2 (JRAINBOW2)
 53: 01 00 00 00 28 00 00 00 00 00 00  third header
 64: 01 00 00 00 00 00 00 00 00 00     record 7
 74: 01 00 00 00 28 00 00 00 80 00     onboard master
 84: 01 10 00 00 28 10 00 00 80 00     onboard 1
 94: 01 20 00 00 28 20 00 00 80 00     onboard 2
104: 01 30 00 00 28 30 00 00 80 00     onboard 3
114: 01 40 00 00 28 40 00 00 80 00     onboard 4
124: 01 50 00 00 28 50 00 00 80 00     onboard 5
134: 01 60 00 00 28 60 00 00 80 00     onboard 6
144: 01 00 00 00 28 00 00 00 80 00     onboard 7
154: 01 00 00 00 28 00 00 00 80 00     onboard 8
164: 01 00 00 00 28 00 00 00 80 00     onboard 9
174: 01 00 FF 00 28 00 FF 00 80 00     JRGB2
184: 00                                store byte
";

fn rgb(r: u8, g: u8, b: u8) -> Rgb {
    Rgb::new(r, g, b)
}

fn board(model: u16) -> &'static Board {
    boards::find(model).unwrap()
}

/// A controller for the tests: a [`MockIo`] that answers the firmware command
/// once it is written, and whose transfers can be made to fail.
#[derive(Clone, Default)]
struct Controller {
    mock: MockIo,
    /// Input reports it sends after the next commands, one per command.
    answers: Arc<Mutex<VecDeque<Vec<u8>>>>,
    /// Every transfer fails (nothing is logged).
    failing: Arc<AtomicBool>,
}

impl Controller {
    fn answering(settings: &[u8], firmware: Option<u8>) -> Self {
        let c = Controller::default();
        c.mock.push_feature_reply(settings.to_vec());
        if let Some(v) = firmware {
            c.answers.lock().unwrap().push_back(firmware_answer(v));
        }
        c
    }

    fn fail(&self, on: bool) {
        self.failing.store(on, Ordering::SeqCst);
    }

    fn check(&self) -> DeviceResult<()> {
        if self.failing.load(Ordering::SeqCst) {
            Err(DeviceError::Io("Broken pipe (os error 32)".into()))
        } else {
            Ok(())
        }
    }

    fn features(&self) -> Vec<Vec<u8>> {
        self.mock.features()
    }

    fn sent(&self) -> Vec<(bool, Vec<u8>)> {
        self.mock.sequence()
    }
}

impl HidIo for Controller {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        self.check()?;
        let n = self.mock.write(data)?;
        if let Some(a) = self.answers.lock().unwrap().pop_front() {
            self.mock.push_reply(a);
        }
        Ok(n)
    }
    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        self.mock.read_timeout(buf, timeout_ms)
    }
    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        self.check()?;
        self.mock.send_feature_report(data)
    }
    fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        self.check()?;
        self.mock.get_feature_report(buf)
    }
    fn feature_report_len(&mut self) -> Option<usize> {
        self.mock.feature_report_len()
    }
}

fn firmware_answer(version: u8) -> Vec<u8> {
    let mut a = vec![0u8; 64];
    a[0] = 0x01;
    a[1] = 0x5A;
    a[2] = version;
    a
}

/// A device id of its own for every test: the registry is kept per id.
fn meta() -> Meta {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    Meta {
        id: format!("msi_mystic_light:test{n}"),
        name: "MSI test board".into(),
        location: "/dev/hidraw-test".into(),
        serial: None,
    }
}

fn connected(model: u16, settings: &[u8]) -> (MysticLight<Controller>, Controller) {
    let c = Controller::answering(settings, Some(0x14));
    let (dev, notes) = connect(c.clone(), board(model), meta(), false, ZERO).unwrap();
    assert!(notes.is_empty());
    c.mock.clear();
    (dev, c)
}

fn black_frame(target: Target) -> Vec<u8> {
    reports::frame(target, &[Rgb::BLACK; reports::SLOTS]).to_vec()
}

fn sizes(dev: &mut MysticLight<Controller>, counts: &[(&str, usize)]) {
    for (name, n) in counts {
        let zone = dev
            .zones()
            .iter()
            .position(|z| z.name == *name)
            .unwrap_or_else(|| panic!("{name}"));
        dev.set_zone_size(zone, *n).unwrap();
    }
}

/// Every zone's colours in frame order, from a function of (zone name, LED).
fn frame_of(dev: &MysticLight<Controller>, f: impl Fn(&str, usize) -> Rgb) -> Vec<Rgb> {
    dev.zones()
        .iter()
        .flat_map(|z| (0..z.led_count).map(|i| f(&z.name, i)).collect::<Vec<_>>())
        .collect()
}

// --- Golden packets ----------------------------------------------------------

#[test]
fn the_dumps_read_as_whole_reports() {
    assert_eq!(golden(G1).len(), 185);
    assert_eq!(golden(G2).len(), 64);
    for g in [G3, G4, G5, G8] {
        assert_eq!(golden(g).len(), 185);
    }
    for g in [G6, G7A, G7B, G7C, G7D] {
        assert_eq!(golden(g).len(), 725);
    }
}

#[test]
fn g1_answers_say_which_variant() {
    let g1 = golden(G1);
    assert_eq!(reports::variant(&g1, false), Some(Variant::B));
    let mut longer = g1.clone();
    longer.push(0x00);
    assert_eq!(
        reports::variant(&longer, true),
        Some(Variant::B),
        "186 on Windows"
    );
    assert_eq!(
        reports::variant(&longer, false),
        None,
        "186 elsewhere: not this protocol"
    );
    for (len, v) in [
        (162, Variant::C),
        (163, Variant::C),
        (112, Variant::D),
        (113, Variant::D),
    ] {
        let mut a = vec![0u8; len];
        a[0] = 0x52;
        assert_eq!(reports::variant(&a, false), Some(v), "{len}");
        assert_eq!(reports::variant(&a, true), Some(v), "{len}");
    }
    let mut wrong_id = g1.clone();
    wrong_id[0] = 0x53;
    for answer in [
        vec![0x52; 200],
        Vec::new(),
        wrong_id,
        vec![0x52; 761],
        vec![0x52; 290],
    ] {
        assert_eq!(
            reports::variant(&answer, true),
            None,
            "{} bytes",
            answer.len()
        );
    }
}

#[test]
fn g2_is_the_firmware_command() {
    assert_eq!(reports::firmware_command().to_vec(), golden(G2));
    assert_eq!(
        reports::firmware_version(&firmware_answer(0x14)),
        Some(0x14)
    );
    assert_eq!(reports::version_text(0x14), "1.4");
    // Byte 1 isn't looked at; another input report is no answer.
    let mut a = firmware_answer(0x06);
    a[1] = 0x00;
    assert_eq!(reports::firmware_version(&a), Some(0x06));
    assert_eq!(reports::firmware_version(&[0x02, 0x00, 0x14]), None);
    assert_eq!(reports::firmware_version(&[0x01, 0x00]), None);
}

#[test]
fn g3_is_the_sync_switch_of_every_per_led_board() {
    let g3 = golden(G3);
    for b in BOARDS.iter().filter(|b| b.drive == Drive::PerLed) {
        assert_eq!(
            reports::switch_report(Mode::Sync, b).to_vec(),
            g3,
            "{}",
            b.name
        );
    }
}

#[test]
fn g4_and_g5_are_the_separate_switches() {
    assert_eq!(
        reports::switch_report(Mode::Separate, board(0x7D69)).to_vec(),
        golden(G4)
    );
    assert_eq!(
        reports::switch_report(Mode::Separate, board(0x7C75)).to_vec(),
        golden(G5)
    );
}

#[test]
fn g6_is_a_sync_frame() {
    let (mut dev, c) = connected(0x7C75, &golden(G1));
    sizes(&mut dev, &[("JRAINBOW1", 30), ("JRAINBOW2", 20)]);
    dev.start().unwrap();
    assert_eq!(
        c.features(),
        vec![golden(G3), black_frame(Target::Board)],
        "the switch, then black"
    );
    c.mock.clear();
    let onboard = [
        rgb(255, 0, 0),
        rgb(0, 255, 0),
        rgb(0, 0, 255),
        rgb(255, 255, 255),
        rgb(0x10, 0x20, 0x30),
        rgb(0x40, 0x50, 0x60),
    ];
    let frame = frame_of(&dev, |zone, i| match (zone, i) {
        ("Onboard LEDs", i) => onboard[i],
        ("JRGB1", _) => rgb(0xFF, 0x80, 0x00),
        ("JRAINBOW1", 0) => rgb(1, 2, 3),
        ("JRAINBOW1", 29) => rgb(4, 5, 6),
        ("JRAINBOW2", 0) => rgb(7, 8, 9),
        ("JRAINBOW2", 19) => rgb(0x0A, 0x0B, 0x0C),
        _ => Rgb::BLACK,
    });
    dev.write_frame(&frame).unwrap();
    assert_eq!(c.features(), vec![golden(G6)]);
    // Unchanged: nothing goes out.
    dev.write_frame(&frame).unwrap();
    assert_eq!(c.features().len(), 1);
}

#[test]
fn g7_is_a_separate_frame_set_after_g4() {
    let (mut dev, c) = connected(0x7D69, &golden(G1));
    sizes(
        &mut dev,
        &[("JRAINBOW1", 60), ("JRAINBOW2", 3), ("JRAINBOW3", 2)],
    );
    dev.start().unwrap();
    let blacks = vec![
        golden(G4),
        black_frame(Target::A1),
        black_frame(Target::A2),
        black_frame(Target::Third),
        black_frame(Target::Board),
    ];
    assert_eq!(c.features(), blacks);
    c.mock.clear();
    let frame = frame_of(&dev, |zone, i| match (zone, i) {
        ("JRAINBOW1", 59) => rgb(0xFF, 0, 0),
        ("JRAINBOW1", _) => rgb(0x11, 0x22, 0x33),
        ("JRAINBOW2", 0) => rgb(0xC8, 0x96, 0x64),
        ("JRAINBOW2", 2) => rgb(0, 0, 0xFF),
        ("JRAINBOW3", 0) => rgb(0xAB, 0xCD, 0xEF),
        ("JRAINBOW3", 1) => rgb(1, 1, 1),
        ("Onboard LEDs", i) => rgb(0x20 + i as u8, 0, 0),
        ("JPIPE1", i) => rgb(0, 0x40 + i as u8, 0),
        ("JPIPE2", i) => rgb(0, 0, 0x50 + i as u8),
        ("JRGB1", _) => rgb(0xFF, 0xFF, 0),
        _ => Rgb::BLACK,
    });
    dev.write_frame(&frame).unwrap();
    assert_eq!(
        c.features(),
        vec![golden(G7A), golden(G7B), golden(G7C), golden(G7D)]
    );
}

#[test]
fn g8_is_a_zone_update() {
    let (mut dev, c) = connected(0x7C37, &golden(G1));
    dev.start().unwrap();
    assert!(c.sent().is_empty(), "zone boards need nothing at start");
    let frame = frame_of(&dev, |zone, i| match zone {
        "JRGB1" => rgb(0xFF, 0, 0),
        "JRGB2" => rgb(0, 0xFF, 0),
        "JRAINBOW1" => rgb(0, 0, 0xFF),
        "JRAINBOW2" => rgb(0xFF, 0xFF, 0xFF),
        "Onboard LEDs" => rgb(0x10 * (i as u8 + 1), 0, 0),
        other => panic!("zone {other}"),
    });
    dev.write_frame(&frame).unwrap();
    assert_eq!(c.features(), vec![golden(G8)]);
    // Only when a colour changed.
    dev.write_frame(&frame).unwrap();
    assert_eq!(c.features().len(), 1);
    assert_eq!(dev.resend(), Resend::NEVER);
}

#[test]
fn g9_hands_the_lighting_back_after_black_frames() {
    let (mut dev, c) = connected(0x7D69, &golden(G1));
    sizes(
        &mut dev,
        &[("JRAINBOW1", 60), ("JRAINBOW2", 3), ("JRAINBOW3", 2)],
    );
    dev.start().unwrap();
    c.mock.clear();
    dev.stop().unwrap();
    let blacks = vec![
        black_frame(Target::A1),
        black_frame(Target::A2),
        black_frame(Target::Third),
        golden(G1),
    ];
    assert_eq!(c.features(), blacks);
    // G9's black frame for A2.
    let mut a2 = vec![0x53, 0x25, 0x04, 0x01, 0x00];
    a2.resize(725, 0);
    assert_eq!(c.features()[1], a2);
    // Handed back: a second stop sends nothing.
    c.mock.clear();
    dev.stop().unwrap();
    assert!(c.sent().is_empty());
}

#[test]
fn g9_in_sync_mode_blacks_out_the_one_report() {
    let (mut dev, c) = connected(0x7C75, &golden(G1));
    sizes(&mut dev, &[("JRAINBOW1", 30)]);
    dev.start().unwrap();
    c.mock.clear();
    dev.stop().unwrap();
    assert_eq!(c.features(), vec![black_frame(Target::Board), golden(G1)]);
}

#[test]
fn g9_sends_store_byte_00_whatever_the_board_returned() {
    let mut read = golden(G1);
    read[184] = 0x01;
    let (mut dev, c) = connected(0x7C37, &read);
    dev.start().unwrap();
    dev.stop().unwrap();
    assert_eq!(c.features(), vec![golden(G1)]);
}

#[test]
fn a_zone_board_hands_back_its_own_lighting() {
    let (mut dev, c) = connected(0x7C37, &golden(G1));
    dev.start().unwrap();
    let frame = vec![rgb(1, 2, 3); dev.total_leds()];
    dev.write_frame(&frame).unwrap();
    c.mock.clear();
    dev.stop().unwrap();
    assert_eq!(
        c.features(),
        vec![golden(G1)],
        "no black frames on zone boards"
    );
}

// --- Opening -----------------------------------------------------------------

#[test]
fn opening_reads_the_settings_then_the_firmware() {
    let c = Controller::answering(&golden(G1), Some(0x14));
    // An answer to another program's command, still waiting: dropped.
    c.mock.push_reply(firmware_answer(0x99));
    let (dev, _) = connect(c.clone(), board(0x7C75), meta(), false, ZERO).unwrap();
    assert_eq!(
        c.sent(),
        vec![(false, golden(G2))],
        "the command is the only write"
    );
    assert_eq!(dev.info().firmware.as_deref(), Some("1.4"));
    assert_eq!(dev.info().kind, DeviceKind::Motherboard);
    assert_eq!(dev.info().vendor, "MSI");
}

#[test]
fn a_firmware_read_without_answer_leaves_the_version_unknown() {
    let c = Controller::answering(&golden(G1), None);
    let (dev, _) = connect(c.clone(), board(0x7C75), meta(), false, ZERO).unwrap();
    assert_eq!(dev.info().firmware, None);
}

#[test]
fn the_b550_gaming_plus_needs_firmware_06() {
    for (version, ok) in [
        (Some(0x05), false),
        (None, false),
        (Some(0x06), true),
        (Some(0x14), true),
    ] {
        let c = Controller::answering(&golden(G1), version);
        let m = meta();
        let id = m.id.clone();
        let opened = connect(c.clone(), board(0x7C56), m, false, ZERO);
        assert_eq!(opened.is_ok(), ok, "{version:?}");
        if !ok {
            assert_eq!(
                c.sent(),
                vec![(false, golden(G2))],
                "nothing but the version read"
            );
            // Not tried again in this run.
            let found = Found {
                vid: MSI,
                pid: 0x7C56,
                usage_page: 1,
                serial: None,
                id: &id,
            };
            assert!(identify(&found, &entry(MSI, 0x7C56, "x")).is_err());
        }
    }
}

#[test]
fn any_other_answer_closes_the_controller_without_another_report() {
    let g1 = golden(G1);
    let mut wrong_id = g1.clone();
    wrong_id[0] = 0x50;
    let mut d = vec![0u8; 112];
    d[0] = 0x52;
    let mut c162 = vec![0u8; 162];
    c162[0] = 0x52;
    let mut long = g1.clone();
    long.push(0);
    for (answer, windows) in [
        (Some(vec![0x52; 200]), false),
        (Some(Vec::new()), false),
        (Some(wrong_id), true),
        (Some(d), false),
        (Some(c162), true),
        (Some(long), false),
        (Some(vec![0x52; 761]), true),
    ] {
        let c = Controller::default();
        // A per-LED board's collection on Windows: the opening goes on to the read.
        c.mock.set_feature_len(Some(725));
        if let Some(a) = &answer {
            c.mock.push_feature_reply(a.clone());
        }
        let m = meta();
        let id = m.id.clone();
        let e = connect(c.clone(), board(0x7C75), m, windows, ZERO)
            .err()
            .unwrap();
        assert!(
            c.sent().is_empty(),
            "{e}: nothing at all is sent, no 50 or 51 report either"
        );
        // Later opens in this run send nothing either.
        let found = Found {
            vid: MSI,
            pid: 0x7C75,
            usage_page: 1,
            serial: None,
            id: &id,
        };
        assert_eq!(identify(&found, &entry(MSI, 0x7C75, "x")).err().unwrap(), e);
    }
}

#[test]
fn a_186_byte_answer_on_windows_is_a_185_byte_board() {
    let mut read = golden(G1);
    read.push(0xEE);
    let c = Controller::answering(&read, Some(0x14));
    // A zone board's collection: its longest feature report is the settings.
    c.mock.set_feature_len(Some(185));
    let (mut dev, _) = connect(c.clone(), board(0x7C37), meta(), true, ZERO).unwrap();
    dev.start().unwrap();
    c.mock.clear();
    dev.stop().unwrap();
    assert_eq!(
        c.features(),
        vec![golden(G1)],
        "the hand-back has 185 bytes"
    );
}

/// Open question 22: on Windows every report to the board must fit the
/// collection's longest feature report, checked once at the opening, before
/// anything (a read included) goes to the board.
#[test]
fn on_windows_a_collection_too_short_for_the_reports_gets_nothing() {
    for (model, longest, ok) in [
        (0x7C75, None, false),
        (0x7C75, Some(185), false),
        (0x7C75, Some(724), false),
        (0x7C75, Some(725), true),
        (0x7C37, None, false),
        (0x7C37, Some(184), false),
        (0x7C37, Some(185), true),
    ] {
        let c = Controller::answering(&golden(G1), Some(0x14));
        c.mock.set_feature_len(longest);
        let result = connect(c.clone(), board(model), meta(), true, ZERO);
        assert_eq!(result.is_ok(), ok, "{model:04x} {longest:?}");
        if !ok {
            assert!(result.err().unwrap().contains("sends it nothing"));
            assert!(c.sent().is_empty());
            assert_eq!(c.mock.feature_replies.lock().unwrap().len(), 1, "not even read");
        }
    }
    // Elsewhere reports go out at their own length: nothing to check.
    let c = Controller::answering(&golden(G1), Some(0x14));
    assert!(connect(c, board(0x7C75), meta(), false, ZERO).is_ok());
}

/// Section 11, added in the third check: a feature report that Candela's HID
/// layer would cut is refused, never cut (open question 22).
#[test]
fn section_11_a_report_the_hid_layer_would_cut_is_refused() {
    let b = board(0x7C75);
    let mut g = gate(0x7C75);
    g.collection(Some(185));
    let switch = reports::switch_report(Mode::Sync, b);
    assert!(feature(&mut g, &switch).is_ok());
    assert!(feature(&mut g, &black_frame(Target::Board)).is_err());
    g.collection(Some(725));
    assert!(feature(&mut g, &black_frame(Target::Board)).is_ok());
    g.collection(Some(184));
    assert!(feature(&mut g, &switch).is_err());
    assert!(feature(&mut g, &golden(G1)).is_err(), "the hand-back too");
    // Through the port: refused before anything goes out.
    let io = MockIo::new();
    io.set_feature_len(Some(185));
    let mut port = Port::new(io.clone(), gate(0x7C75), ZERO);
    assert!(port.send(Out::Feature(&switch)).is_ok());
    assert!(matches!(
        port.send(Out::Feature(&black_frame(Target::Board))),
        Err(Unsent::Refused(_))
    ));
    assert_eq!(io.features(), vec![switch.to_vec()]);
}

/// Open question 20: the MPG Z790-S WIFI is listed and sent nothing, not even
/// the settings read.
#[test]
fn the_mpg_z790_s_wifi_gets_nothing() {
    let c = Controller::answering(&golden(G1), Some(0x14));
    assert!(connect(c.clone(), board(0x7D88), meta(), false, ZERO).is_err());
    assert!(c.sent().is_empty());
    assert_eq!(c.mock.feature_replies.lock().unwrap().len(), 1, "not even read");
    let b = board(0x7D88);
    let mut g = gate(0x7D88);
    for report in [
        reports::switch_report(Mode::Sync, b).to_vec(),
        golden(G1),
        black_frame(Target::Board),
    ] {
        assert!(feature(&mut g, &report).is_err());
    }
    assert!(command(&mut g, &golden(G2)).is_err());
    assert!(g.check_read(0x52).is_err());
    assert!(layout::zones(b).is_empty());
}

fn found<'a>(vid: u16, pid: u16, serial: Option<&'a str>, id: &'a str) -> Found<'a> {
    Found {
        vid,
        pid,
        usage_page: 0x0001,
        serial,
        id,
    }
}

#[test]
fn boards_are_told_apart_without_io() {
    let id = "msi_mystic_light:identify";
    let msi = |pid| entry(MSI, pid, "x");
    assert_eq!(
        identify(&found(MSI, 0x7C75, None, id), &msi(0x7C75))
            .unwrap()
            .model,
        0x7C75
    );
    assert_eq!(
        identify(&found(MSI, 0x7C37, None, id), &msi(0x7C37))
            .unwrap()
            .drive,
        Drive::Zones
    );
    // 0DB0:0076: the serial's first four characters.
    let shared = entry(SHARED.0, SHARED.1, "x");
    let b = identify(
        &found(SHARED.0, SHARED.1, Some("7D9022120204"), id),
        &shared,
    )
    .unwrap();
    assert_eq!(b.name, "B760M BOMBER DDR4");
    assert_eq!(
        identify(
            &found(SHARED.0, SHARED.1, Some("7E2812345678"), id),
            &shared
        )
        .unwrap()
        .model,
        0x7E28
    );
    for serial in [
        None,
        Some(""),
        Some("7D9"),
        Some("XYZ012345678"),
        Some("7E4712345678"),
        Some("7E5912345678"),
        // A newer MAG B550 TOMAHAWK with the other protocol, not 1462:7C91.
        Some("7C9112345678"),
    ] {
        let e = identify(&found(SHARED.0, SHARED.1, serial, id), &shared)
            .err()
            .unwrap();
        assert!(e.contains("nothing"), "{serial:?}: {e}");
    }
    // Not driven, older reports, unknown.
    for pid in [
        0x7C59, 0x7C76, 0x7C83, 0x7C86, 0x7D88, 0x7B12, 0x1720, 0xB926, 0x3EA4, 0x905D, 0x7D04,
        0x7B16,
    ] {
        let e = identify(&found(MSI, pid, None, id), &msi(pid))
            .err()
            .unwrap();
        assert!(e.contains("sends it nothing"), "{pid:04x}: {e}");
    }
    // The MPG Z790-S WIFI says why (open question 20).
    let e = identify(&found(MSI, 0x7D88, None, id), &msi(0x7D88))
        .err()
        .unwrap();
    assert!(e.contains("MPG Z790-S WIFI") && e.contains("no open driver"), "{e}");
    // Five boards only on the shared id with their serial, never by a 1462 id,
    // not even as a device rule hands it over (open question 21).
    for model in [0x7E12, 0x7E16, 0x7E24, 0x7E26, 0x7E27] {
        let e = identify(&found(MSI, model, None, id), &msi(model))
            .err()
            .unwrap();
        assert!(e.contains("only the boards in Candela's own list"), "{model:04x}: {e}");
        let serial = format!("{model:04X}12345678");
        let b = identify(&found(SHARED.0, SHARED.1, Some(&serial), id), &shared).unwrap();
        assert_eq!((b.model, b.drive), (model, Drive::PerLed));
    }
}

#[test]
fn other_products_and_protocols_are_never_opened() {
    let id = "msi_mystic_light:never";
    for &(vid, pid) in boards::NEVER_OPENED {
        // Even as a device rule would hand them over, with the entry of a known board.
        let e = identify(
            &found(vid, pid, Some("7C75000000"), id),
            &entry(vid, pid, "x"),
        )
        .err()
        .unwrap();
        assert!(e.contains("never opened"), "{vid:04x}:{pid:04x}: {e}");
    }
    // The vendor-defined collection of 0DB0:0076.
    let other = Found {
        usage_page: 0xFF00,
        ..found(SHARED.0, SHARED.1, Some("7D9022120204"), id)
    };
    assert!(
        identify(&other, &entry(SHARED.0, SHARED.1, "x"))
            .err()
            .unwrap()
            .contains("never opened")
    );
    // A device a rule says is "like" a board: refused.
    for (vid, pid) in [
        (MSI, 0x7C74),
        (MSI, 0x7F00),
        (SHARED.0, 0x0077),
        (0x1B1C, 0x0C10),
    ] {
        let e = identify(&found(vid, pid, None, id), &entry(vid, pid, "rule"))
            .err()
            .unwrap();
        assert!(e.contains("rule"), "{e}");
    }
    let e = identify(&found(MSI, 0x7C75, None, id), &entry(MSI, 0x7C80, "x"))
        .err()
        .unwrap();
    assert!(e.contains("rule"), "{e}");
}

#[test]
fn the_dmi_name_cross_checks_the_model() {
    let b = board(0x7D90);
    assert!(cross_check(b, Some("PRO B760M-G DDR4 (MS-7D90)")).is_ok());
    assert!(cross_check(b, Some("B760M BOMBER DDR4 (MS-7d90)")).is_ok());
    assert!(cross_check(b, None).is_ok());
    assert!(
        cross_check(b, Some("Default string")).is_ok(),
        "a name that says nothing"
    );
    let e = cross_check(b, Some("MAG B650 TOMAHAWK WIFI (MS-7D75)"))
        .err()
        .unwrap();
    assert!(e.contains("MS-7D90") && e.contains("nothing"), "{e}");
    assert_eq!(boards::model_from_dmi("X (MS-7C37)"), Some(0x7C37));
    assert_eq!(boards::model_from_dmi("X (MS-7C3)"), None);
    assert_eq!(boards::model_from_dmi("X MS-7C37"), None);
    assert_eq!(boards::model_from_serial("7d90"), Some(0x7D90));
    assert_eq!(boards::model_from_serial(" 7E25ABC "), Some(0x7E25));
}

// --- The gate: section 11 --------------------------------------------------

fn gate(model: u16) -> Gate {
    let mut g = Gate::new(board(model));
    g.variant_b();
    g.own(reports::hand_back(&golden(G1)));
    g
}

fn feature(g: &mut Gate, b: &[u8]) -> Result<(), String> {
    g.check(&Out::Feature(b))
}

fn command(g: &mut Gate, b: &[u8]) -> Result<(), String> {
    g.check(&Out::Command(b))
}

/// Section 11, row by row: none of these gets through.
#[test]
fn section_11_store_byte() {
    for model in [0x7D69, 0x7C37] {
        let mut g = gate(model);
        let b = board(model);
        let mut allowed = vec![golden(G1)];
        if b.drive == Drive::PerLed {
            allowed.push(reports::switch_report(Mode::Sync, b).to_vec());
            allowed.push(reports::switch_report(Mode::Separate, b).to_vec());
        } else {
            allowed.push(reports::zone_report(b, &[(reports::JRGB1, rgb(1, 2, 3))]).to_vec());
        }
        for report in allowed {
            assert!(feature(&mut g, &report).is_ok());
            for store in 1..=255u8 {
                let mut r = report.clone();
                r[184] = store;
                assert!(feature(&mut g, &r).is_err(), "store byte {store:02X}");
            }
        }
    }
    // Own lighting with a store byte other than 00 is never kept as such.
    let mut g = Gate::new(board(0x7C37));
    g.variant_b();
    let mut own = reports::hand_back(&golden(G1)).unwrap();
    own[184] = 1;
    g.own(Some(own));
    assert!(feature(&mut g, &own).is_err());
}

#[test]
fn section_11_other_lengths_and_variants() {
    let mut g = gate(0x7D69);
    let g3 = golden(G3);
    for len in [0, 1, 112, 113, 162, 163, 184, 186, 290, 725, 761] {
        let mut r = g3.clone();
        r.resize(len, 0);
        if let Some(first) = r.first_mut() {
            *first = 0x52;
        }
        assert!(feature(&mut g, &r).is_err(), "{len} bytes");
    }
    // Before the controller answered as a 185-byte board, nothing goes out.
    let mut g = Gate::new(board(0x7D69));
    assert!(feature(&mut g, &g3).is_err());
    assert!(command(&mut g, &golden(G2)).is_err());
    g.own(reports::hand_back(&golden(G1)));
    assert!(feature(&mut g, &golden(G1)).is_err());
    // A board the table doesn't drive gets nothing, not even a read.
    let mut g = Gate::new(board(0x7C59));
    g.variant_b();
    assert!(feature(&mut g, &g3).is_err());
    assert!(command(&mut g, &golden(G2)).is_err());
    assert!(g.check_read(0x52).is_err());
}

#[test]
fn section_11_effects_and_speeds_only_as_built() {
    let records = [
        1, 11, 21, 31, 42, 53, 64, 74, 84, 94, 104, 114, 124, 134, 144, 154, 164, 174,
    ];
    for model in [0x7D69, 0x7C75] {
        let b = board(model);
        let mut g = gate(model);
        for mode in [Mode::Sync, Mode::Separate] {
            let switch = reports::switch_report(mode, b);
            for at in records {
                for value in 0..=255u8 {
                    for field in [0, 4] {
                        let mut r = switch;
                        if r[at + field] == value {
                            continue;
                        }
                        r[at + field] = value;
                        let other =
                            [Mode::Sync, Mode::Separate].map(|m| reports::switch_report(m, b));
                        if other.contains(&r) {
                            continue;
                        }
                        assert!(
                            feature(&mut g, &r).is_err(),
                            "{mode:?} record {at} +{field} = {value:02X}"
                        );
                    }
                }
            }
        }
    }
    // Zone boards: effect 01 and 28 (static, full, slow) only.
    for model in [0x7C37, 0x7E28] {
        let b = board(model);
        let mut g = gate(model);
        let zone = reports::zone_report(b, &[(reports::A1, rgb(9, 9, 9))]);
        assert!(feature(&mut g, &zone).is_ok());
        for at in records {
            for value in 0..=255u8 {
                for field in [0, 4, 8, 9] {
                    let mut r = zone;
                    if r[at + field] == value {
                        continue;
                    }
                    r[at + field] = value;
                    assert!(
                        feature(&mut g, &r).is_err(),
                        "zone record {at} +{field} = {value:02X}"
                    );
                }
            }
        }
    }
    // The one exception: the board's own lighting goes back as it was read.
    let mut own = golden(G1);
    own[74] = 0x05;
    own[78] = 0x2A;
    let mut g = Gate::new(board(0x7C75));
    g.variant_b();
    g.own(reports::hand_back(&own));
    assert!(feature(&mut g, &own).is_ok());
}

#[test]
fn section_11_variant_x_reports() {
    let mut g = gate(0x7D69);
    assert!(feature(&mut g, &reports::switch_report(Mode::Sync, board(0x7D69))).is_ok());
    // The blind probe, the configuration, frames.
    let mut probe = vec![0u8; 761];
    probe[0] = 0x51;
    assert!(feature(&mut g, &probe).is_err());
    let mut config = vec![0u8; 290];
    config[0] = 0x50;
    assert!(feature(&mut g, &config).is_err());
    for len in [727, 761] {
        let mut frame = vec![0u8; len];
        frame[..7].copy_from_slice(&[0x51, 0x09, 0x04, 0x00, 0x00, 0x00, 0xF0]);
        assert!(feature(&mut g, &frame).is_err());
    }
    // Reads: only the settings.
    for id in 0..=255u8 {
        assert_eq!(g.check_read(id).is_ok(), id == 0x52, "GET {id:02X}");
    }
}

#[test]
fn section_11_the_command_channel() {
    let mut g = gate(0x7D69);
    let cc = |b1: u8| {
        let mut c = vec![0xCC; 64];
        c[0] = 0x01;
        c[1] = b1;
        c
    };
    assert!(command(&mut g, &cc(0xB0)).is_ok());
    for b1 in (0..=255u8).filter(|b| *b != 0xB0) {
        assert!(command(&mut g, &cc(b1)).is_err(), "01 {b1:02X}");
    }
    // 01 BB 00 00 00 00 xx (the board-wide lighting switch), 01 84 with a port
    // (a header to Gen1 or Gen2), the reset and the bootloader (third check), the
    // checksum reads as report ids, other ids.
    for xx in [0x00, 0x01] {
        let mut bb = vec![0u8; 64];
        bb[..7].copy_from_slice(&[0x01, 0xBB, 0, 0, 0, 0, xx]);
        assert!(command(&mut g, &bb).is_err());
    }
    for cmd in [0x84u8, 0xD0, 0xA0] {
        for port in 0..4 {
            let mut c = vec![0u8; 64];
            c[..2].copy_from_slice(&[0x01, cmd]);
            c[6] = port;
            assert!(command(&mut g, &c).is_err(), "01 {cmd:02X}");
            assert!(feature(&mut g, &c).is_err(), "01 {cmd:02X}");
        }
    }
    for id in [0xB4u8, 0xB8] {
        let mut r = vec![0xCC; 64];
        r[0] = id;
        assert!(command(&mut g, &r).is_err());
        assert!(feature(&mut g, &r).is_err());
        let mut r = vec![0xCC; 185];
        r[0] = id;
        r[184] = 0;
        assert!(feature(&mut g, &r).is_err());
    }
    for id in (0..=255u8).filter(|i| *i != 0x01) {
        let mut c = cc(0xB0);
        c[0] = id;
        assert!(command(&mut g, &c).is_err(), "output report {id:02X}");
    }
    // The version read itself, only byte for byte.
    let mut short = cc(0xB0);
    short.pop();
    assert!(command(&mut g, &short).is_err());
    let mut long = cc(0xB0);
    long.push(0xCC);
    assert!(command(&mut g, &long).is_err());
    let mut filler = cc(0xB0);
    filler[63] = 0x00;
    assert!(command(&mut g, &filler).is_err());
    // A command is never a feature report.
    assert!(feature(&mut g, &cc(0xB0)).is_err());
}

#[test]
fn section_11_feature_ids() {
    let mut g = gate(0x7D69);
    for id in (0..=255u8).filter(|i| ![0x52, 0x53].contains(i)) {
        for len in [64, 185, 725] {
            let mut r = vec![0u8; len];
            r[0] = id;
            assert!(
                feature(&mut g, &r).is_err(),
                "feature {id:02X}, {len} bytes"
            );
        }
    }
}

#[test]
fn section_11_frame_targets() {
    let b = board(0x7D69);
    let mut g = gate(0x7D69);
    assert!(feature(&mut g, &reports::switch_report(Mode::Separate, b)).is_ok());
    let mut passed = Vec::new();
    for t in 0..=255u8 {
        for h in 0..=255u8 {
            let mut f = black_frame(Target::Board);
            f[2] = t;
            f[3] = h;
            if feature(&mut g, &f).is_ok() {
                passed.push((t, h));
            }
        }
    }
    assert_eq!(passed, vec![(4, 0), (4, 1), (5, 0), (6, 0)]);
    // Byte 1 and byte 4 are fixed too, and the length.
    let mut f = black_frame(Target::Board);
    f[1] = 0x24;
    assert!(feature(&mut g, &f).is_err());
    let mut f = black_frame(Target::Board);
    f[4] = 0x01;
    assert!(feature(&mut g, &f).is_err());
    let mut f = black_frame(Target::Board);
    f.push(0);
    assert!(feature(&mut g, &f).is_err());
}

#[test]
fn frames_go_out_only_in_the_mode_the_switch_set() {
    let b = board(0x7C75);
    let mut g = gate(0x7C75);
    let board_frame = black_frame(Target::Board);
    assert!(feature(&mut g, &board_frame).is_err(), "before the switch");
    assert!(feature(&mut g, &reports::switch_report(Mode::Sync, b)).is_ok());
    assert!(feature(&mut g, &board_frame).is_ok());
    for t in [Target::A1, Target::A2, Target::Third] {
        assert!(
            feature(&mut g, &black_frame(t)).is_err(),
            "{t:?} in sync mode"
        );
    }
    // Colours only where the mode carries LEDs: 7C75 has 7 fixed slots, A1 and A2
    // but no third header.
    let lit = |slot: usize| {
        let mut f = black_frame(Target::Board);
        f[5 + 3 * slot] = 0xFF;
        f
    };
    for slot in [0, 6, 7, 46, 47, 86] {
        assert!(feature(&mut g, &lit(slot)).is_ok(), "slot {slot}");
    }
    for slot in [87, 150, 206, 239] {
        assert!(feature(&mut g, &lit(slot)).is_err(), "slot {slot}");
    }
    assert!(feature(&mut g, &reports::switch_report(Mode::Separate, b)).is_ok());
    assert!(feature(&mut g, &black_frame(Target::A1)).is_ok());
    assert!(feature(&mut g, &black_frame(Target::A2)).is_ok());
    assert!(
        feature(&mut g, &black_frame(Target::Third)).is_err(),
        "no third header"
    );
    assert!(feature(&mut g, &lit(6)).is_ok());
    assert!(
        feature(&mut g, &lit(7)).is_err(),
        "the ARGB slots of the board report stay dark"
    );
    let mut a1 = black_frame(Target::A1);
    a1[5 + 3 * 199] = 1;
    assert!(feature(&mut g, &a1).is_ok());
    a1[5 + 3 * 200] = 1;
    assert!(feature(&mut g, &a1).is_err(), "A1 takes 200 LEDs");
    // After the hand-back, no more frames.
    assert!(feature(&mut g, &golden(G1)).is_ok());
    assert!(feature(&mut g, &board_frame).is_err());
    // Zone boards never get frames, nor switch reports.
    let mut g = gate(0x7C37);
    assert!(feature(&mut g, &reports::switch_report(Mode::Sync, board(0x7C37))).is_err());
    assert!(feature(&mut g, &board_frame).is_err());
    // Per-LED boards never get zone reports.
    let mut g = gate(0x7C75);
    assert!(feature(&mut g, &reports::zone_report(b, &[])).is_err());
}

#[test]
fn the_port_refuses_before_anything_goes_out() {
    let io = MockIo::new();
    let mut port = Port::new(io.clone(), gate(0x7C75), ZERO);
    let mut store = reports::switch_report(Mode::Sync, board(0x7C75));
    store[184] = 0x01;
    assert!(matches!(
        port.send(Out::Feature(&store)),
        Err(Unsent::Refused(_))
    ));
    let mut probe = vec![0u8; 761];
    probe[0] = 0x51;
    assert!(matches!(
        port.send(Out::Feature(&probe)),
        Err(Unsent::Refused(_))
    ));
    assert!(matches!(
        port.send(Out::Command(&[0x01, 0xB6, 0xCC])),
        Err(Unsent::Refused(_))
    ));
    assert!(io.sequence().is_empty());
    assert!(port.send(Out::Feature(&golden(G3))).is_ok());
    assert_eq!(io.features(), vec![golden(G3)]);
}

/// Changed in the third check: the first frame waited 13 ms after the switch
/// report, now 100 ms (open question 25); between frames it stays 13 ms.
#[test]
fn reports_are_13_ms_apart_and_100_ms_after_the_switch() {
    let io = MockIo::new();
    io.push_feature_reply(golden(G1));
    let mut port = Port::new(io.clone(), gate(0x7C75), Timing::REAL);
    let t = Instant::now();
    port.read_settings().unwrap();
    assert_eq!(port.gap, Duration::from_millis(13));
    port.send(Out::Feature(&golden(G3))).unwrap();
    assert_eq!(port.gap, Duration::from_millis(100), "after the switch");
    let switched = Instant::now();
    // The opening counts as a report: two gaps before the switch.
    assert!(t.elapsed() >= Duration::from_millis(26), "{:?}", t.elapsed());
    port.send(Out::Feature(&black_frame(Target::Board)))
        .unwrap();
    assert!(
        switched.elapsed() >= Duration::from_millis(100),
        "{:?}",
        switched.elapsed()
    );
    assert_eq!(port.gap, Duration::from_millis(13), "after a frame");
    let framed = Instant::now();
    port.send(Out::Feature(&black_frame(Target::Board)))
        .unwrap();
    assert!(framed.elapsed() >= Duration::from_millis(13));
    // The hand-back is no switch.
    port.send(Out::Feature(&golden(G1))).unwrap();
    assert_eq!(port.gap, Duration::from_millis(13), "after the hand-back");
}

// --- Running -------------------------------------------------------------------

#[test]
fn a_new_mode_sends_the_switch_report_again() {
    let (mut dev, c) = connected(0x7C75, &golden(G1));
    dev.start().unwrap();
    assert_eq!(c.features()[0], golden(G3));
    let fps_sync = dev.capabilities().output.max_fps().unwrap();
    c.mock.clear();
    sizes(&mut dev, &[("JRAINBOW1", 41)]);
    let frame = vec![rgb(1, 1, 1); dev.total_leds()];
    dev.write_frame(&frame).unwrap();
    let sent = c.features();
    assert_eq!(sent[0], golden(G5));
    assert_eq!(sent.len(), 4, "the switch, A1, A2, the board report");
    assert!(dev.capabilities().output.max_fps().unwrap() < fps_sync);
    c.mock.clear();
    sizes(&mut dev, &[("JRAINBOW1", 40)]);
    let frame = vec![rgb(1, 1, 1); dev.total_leds()];
    dev.write_frame(&frame).unwrap();
    assert_eq!(c.features()[0], golden(G3));
    assert_eq!(c.features().len(), 2);
}

#[test]
fn the_b450_tomahawk_max_has_no_addressable_header() {
    let (dev, _) = connected(0x7C02, &golden(G1));
    let names: Vec<&str> = dev.zones().iter().map(|z| z.name.as_str()).collect();
    assert_eq!(names, ["Onboard LEDs", "JRGB1", "JRGB2"]);
    assert!(dev.zones().iter().all(|z| z.resizable.is_none()));
    assert!(dev.capabilities().notes.is_empty());
}

#[test]
fn the_notes_give_msis_limit_for_a_header() {
    let (dev, _) = connected(0x7D69, &golden(G1));
    let notes = dev.capabilities().notes;
    assert!(
        notes
            .iter()
            .any(|n| n.contains("3 A") && n.contains("75 LEDs at full brightness"))
    );
}

#[test]
fn zone_sizes_follow_the_header_limits() {
    let (mut dev, _) = connected(0x7D69, &golden(G1));
    let zone = |dev: &MysticLight<Controller>, name: &str| {
        dev.zones().iter().position(|z| z.name == name).unwrap()
    };
    for (name, max) in [("JRAINBOW1", 200), ("JRAINBOW2", 240), ("JRAINBOW3", 240)] {
        let z = zone(&dev, name);
        assert_eq!(dev.zones()[z].resizable, Some([0, max]));
        assert!(dev.set_zone_size(z, max).is_ok());
        assert!(dev.set_zone_size(z, max + 1).is_err());
    }
    let onboard = zone(&dev, "Onboard LEDs");
    assert!(dev.set_zone_size(onboard, 3).is_err());
    assert!(dev.set_zone_size(99, 3).is_err());
    assert!(dev.write_frame(&[]).is_err());
}

#[test]
fn a_board_already_in_per_led_mode_keeps_its_last_colours() {
    let read = golden(G3);
    let (mut dev, c) = connected(0x7C75, &read);
    dev.start().unwrap();
    assert!(
        dev.capabilities()
            .notes
            .iter()
            .any(|n| n.contains("restarts"))
    );
    c.mock.clear();
    dev.stop().unwrap();
    assert!(c.sent().is_empty(), "nothing to hand back");
    assert!(dev.show_sleep(&SleepShow::Effect(OWN_LIGHTING)).is_err());
}

#[test]
fn a_zone_board_showing_candelas_colours_isnt_its_own_lighting() {
    let b = board(0x7C37);
    let read = reports::zone_report(b, &[(reports::JRGB1, rgb(5, 6, 7))]);
    let (mut dev, c) = connected(0x7C37, &read);
    dev.start().unwrap();
    dev.stop().unwrap();
    assert!(c.sent().is_empty());
}

#[test]
fn a_restart_reads_again_and_keeps_the_first_lighting() {
    let (mut dev, c) = connected(0x7C75, &golden(G1));
    dev.start().unwrap();
    dev.write_frame(&vec![rgb(1, 2, 3); dev.total_leds()])
        .unwrap();
    // The service stops and starts again (a wake): the board now reads as left by
    // another program in its per-LED mode; the first read still goes back.
    dev.stop().unwrap();
    c.mock.push_feature_reply(golden(G3));
    dev.start().unwrap();
    c.mock.clear();
    dev.stop().unwrap();
    assert!(
        c.features().is_empty(),
        "handed back already, and G3 isn't its own lighting"
    );
    // Resumed without a hand-back in between: the first lighting stays.
    let (mut dev, c) = connected(0x7C75, &golden(G1));
    dev.start().unwrap();
    c.mock.push_feature_reply(golden(G3));
    dev.fresh = None;
    dev.start().unwrap();
    c.mock.clear();
    dev.stop().unwrap();
    assert_eq!(c.features().last(), Some(&golden(G1)));
}

#[test]
fn a_restart_that_reads_another_length_stops_driving() {
    let (mut dev, c) = connected(0x7C75, &golden(G1));
    dev.start().unwrap();
    dev.stop().unwrap();
    c.mock.clear();
    c.mock.push_feature_reply(vec![0x52; 162]);
    assert!(matches!(dev.start(), Err(DeviceError::Disconnected)));
    assert!(c.sent().is_empty());
    let id = dev.info().id.clone();
    let e = identify(&found(MSI, 0x7C75, None, &id), &entry(MSI, 0x7C75, "x"))
        .err()
        .unwrap();
    assert!(e.contains("162"), "{e}");
}

#[test]
fn a_failed_read_may_be_tried_again_later() {
    let (mut dev, c) = connected(0x7C75, &golden(G1));
    let id = dev.info().id.clone();
    dev.start().unwrap();
    dev.stop().unwrap();
    // After a wake the controller doesn't answer yet, at the start and at the opens
    // that follow.
    c.mock.clear();
    c.fail(true);
    assert!(matches!(dev.start(), Err(DeviceError::Disconnected)));
    assert!(matches!(dev.start(), Err(DeviceError::Disconnected)));
    let open = |c: &Controller| {
        identify(&found(MSI, 0x7C75, None, &id), &entry(MSI, 0x7C75, "x")).unwrap();
        let meta = Meta {
            id: id.clone(),
            ..meta()
        };
        connect(c.clone(), board(0x7C75), meta, false, ZERO)
    };
    for _ in 0..3 {
        assert!(open(&c).err().unwrap().contains("read failed"));
    }
    assert!(c.sent().is_empty());
    // It answers again: driven as before.
    let c = Controller::answering(&golden(G1), Some(0x14));
    let (mut dev, _) = open(&c).unwrap();
    dev.start().unwrap();
    assert!(!remember(&id, |r| r.failed_once));
}

#[test]
fn a_failed_write_reopens_once_then_gives_up() {
    let m = meta();
    let id = m.id.clone();
    let c = Controller::answering(&golden(G1), Some(0x14));
    let (mut dev, _) = connect(c.clone(), board(0x7C75), m, false, ZERO).unwrap();
    dev.start().unwrap();
    c.fail(true);
    let frame = vec![rgb(9, 9, 9); dev.total_leds()];
    assert!(matches!(
        dev.write_frame(&frame),
        Err(DeviceError::Disconnected)
    ));
    // Nothing more on that handle; its stop sends nothing.
    c.fail(false);
    c.mock.clear();
    assert!(matches!(
        dev.write_frame(&frame),
        Err(DeviceError::Disconnected)
    ));
    assert!(dev.stop().is_ok());
    assert!(c.sent().is_empty());
    // Opened again: it reads, switches and hands back the first lighting.
    let reopen = |c: &Controller| {
        c.mock.push_feature_reply(golden(G3));
        c.answers.lock().unwrap().push_back(firmware_answer(0x14));
        let meta = Meta {
            id: id.clone(),
            ..meta()
        };
        connect(c.clone(), board(0x7C75), meta, false, ZERO)
    };
    let (mut dev, _) = reopen(&c).unwrap();
    dev.start().unwrap();
    assert!(!remember(&id, |r| r.failed_once), "the reopen worked");
    c.mock.clear();
    dev.stop().unwrap();
    assert_eq!(c.features().last(), Some(&golden(G1)));
    // Failing on the reopened controller too: given up.
    let (mut dev, _) = reopen(&c).unwrap();
    dev.start().unwrap();
    c.fail(true);
    assert!(dev.write_frame(&frame).is_err());
    c.fail(false);
    let (mut dev, _) = reopen(&c).unwrap();
    c.fail(true);
    assert!(dev.start().is_err());
    c.fail(false);
    let e = identify(&found(MSI, 0x7C75, None, &id), &entry(MSI, 0x7C75, "x"))
        .err()
        .unwrap();
    assert!(e.contains("stopped driving"), "{e}");
}

#[test]
fn sleep_offers_only_the_boards_own_lighting() {
    let (mut dev, c) = connected(0x7C75, &golden(G1));
    let choices = dev.sleep_lighting();
    assert!(!choices.off_and_dim);
    assert_eq!(choices.effects.len(), 1);
    assert!(!choices.effects[0].stored);
    dev.start().unwrap();
    assert!(dev.show_sleep(&SleepShow::Off).is_err());
    c.mock.clear();
    dev.show_sleep(&SleepShow::Effect(OWN_LIGHTING)).unwrap();
    assert_eq!(c.features().last(), Some(&golden(G1)));
    // At the wake the service stops and starts it: nothing to hand back twice.
    c.mock.clear();
    dev.stop().unwrap();
    assert!(c.sent().is_empty());
    c.mock.push_feature_reply(golden(G1));
    dev.start().unwrap();
    assert_eq!(c.features()[0], golden(G3));
}

// --- The board table -----------------------------------------------------------

#[test]
fn the_table_is_section_2_1() {
    assert_eq!(BOARDS.len(), 96);
    let mut models: Vec<u16> = BOARDS.iter().map(|b| b.model).collect();
    models.sort();
    models.dedup();
    assert_eq!(models.len(), BOARDS.len(), "one row per model");
    let with = |f: fn(&Board) -> bool| {
        BOARDS
            .iter()
            .filter(|b| f(b))
            .map(|b| b.model)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        with(|b| b.drive == Drive::Zones),
        [0x7B93, 0x7C34, 0x7C35, 0x7C36, 0x7C37, 0x7C84, 0x7E28]
    );
    // The MPG Z790-S WIFI: no open driver sends it anything (open question 20).
    assert_eq!(
        with(|b| b.drive == Drive::NotDriven),
        [0x7C59, 0x7C76, 0x7C83, 0x7C86, 0x7D88]
    );
    assert_eq!(with(|b| b.why.is_some()), [0x7D88]);
    assert_eq!(with(|b| b.min_firmware.is_some()), [0x7C56]);
    // The five that only Linux permission rules name with a 1462 id are matched
    // on the shared id alone, like 7E25 and 7E28 (open question 21).
    assert_eq!(
        with(|b| b.ids == Ids::Serial),
        [0x7E12, 0x7E16, 0x7E24, 0x7E25, 0x7E26, 0x7E27, 0x7E28]
    );
    assert_eq!(
        with(|b| b.drive == Drive::Zones && b.mixed_records()),
        [0x7E28]
    );
    for b in BOARDS {
        assert!(
            b.slots.base() + 200 <= reports::SLOTS,
            "{}: the sync slots fit",
            b.name
        );
        assert!(
            !(b.has(Header::A3) && b.has(Header::Jc)),
            "{}: one third header",
            b.name
        );
    }
}

#[test]
fn every_id_of_the_table_is_matched_and_nothing_else() {
    for b in BOARDS.iter().filter(|b| b.by_pid()) {
        assert!(
            SUPPORTED
                .iter()
                .any(|e| e.vid == MSI && e.pid == Some(b.model)),
            "{}",
            b.name
        );
    }
    for model in [0x7E12, 0x7E16, 0x7E24, 0x7E25, 0x7E26, 0x7E27, 0x7E28] {
        assert!(
            !SUPPORTED
                .iter()
                .any(|e| e.vid == MSI && e.pid == Some(model)),
            "{model:04x}"
        );
    }
    assert!(
        SUPPORTED
            .iter()
            .any(|e| (e.vid, e.pid) == (SHARED.0, Some(SHARED.1)))
    );
    for pid in boards::UNKNOWN
        .iter()
        .chain(boards::VARIANT_C.iter().map(|(p, _)| p))
    {
        assert!(
            SUPPORTED
                .iter()
                .any(|e| e.vid == MSI && e.pid == Some(*pid)),
            "{pid:04x}"
        );
    }
    assert_eq!(
        SUPPORTED.len(),
        89 + 2 + boards::UNKNOWN.len() + boards::VARIANT_C.len()
    );
    // The two protocols of 0DB0:0076, told apart by their collections.
    assert_eq!(
        SUPPORTED
            .iter()
            .filter(|e| **e == SERIES_800)
            .map(|e| (e.vid, e.pid, e.usage_page, e.usage, e.experimental))
            .collect::<Vec<_>>(),
        [(SHARED.0, Some(SHARED.1), Some(0xFF00), Some(0x0001), true)]
    );
    for e in SUPPORTED.iter().filter(|e| **e != SERIES_800) {
        assert_eq!(
            (e.interface, e.usage_page, e.usage, e.collection),
            (Some(0), Some(0x0001), Some(0x0000), None)
        );
        assert!(e.experimental, "every board is experimental");
        assert_eq!((e.driver, e.vendor), (DRIVER, "MSI"));
        assert!(
            !boards::NEVER_OPENED.contains(&(e.vid, e.pid.unwrap())),
            "{:04x}",
            e.pid.unwrap()
        );
    }
    let mut ids: Vec<(u16, Option<u16>)> = SUPPORTED.iter().map(|e| (e.vid, e.pid)).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), SUPPORTED.len() - 1);
}

/// Where each zone of every per-LED board lands in a frame, from the counts of
/// section 2.1 and the slot order of 7.3.
#[test]
fn every_per_led_board_puts_each_zone_in_its_slots() {
    for b in BOARDS.iter().filter(|b| b.drive == Drive::PerLed) {
        let zones = layout::zones(b);
        let s = b.slots;
        let mut expected = Vec::new();
        for z in &zones {
            let start = match z.info.name.as_str() {
                "Onboard LEDs" => 0,
                "JPIPE1" => s.onboard,
                "JPIPE2" => s.onboard + s.jpipe1,
                "JRGB1" => s.onboard + s.jpipe1 + s.jpipe2,
                "JRGB2" => s.onboard + s.jpipe1 + s.jpipe2 + 1,
                "JRAINBOW1" => s.base(),
                "JRAINBOW2" => s.base() + 40,
                "JRAINBOW3" | "JCORSAIR" => s.base() + 80,
                other => panic!("{}: zone {other}", b.name),
            };
            expected.push((z.info.name.clone(), start));
        }
        // Every header the list and the counts agree on shows.
        let count = |h: Header| match h {
            Header::Onboard => s.onboard,
            Header::Jpipe1 => s.jpipe1,
            Header::Jpipe2 => s.jpipe2,
            Header::Jrgb1 => s.jrgb,
            Header::Jrgb2 => s.jrgb.saturating_sub(1),
            _ => 1,
        };
        let shown = b.headers.iter().filter(|h| count(**h) > 0).count();
        assert_eq!(zones.len(), shown, "{}", b.name);
        // Light each zone with its own colour at its first and last LED.
        let mut zones = zones;
        for z in &mut zones {
            if z.info.resizable.is_some() {
                z.info.led_count = 2;
            }
        }
        let mut colors = Vec::new();
        for (i, z) in zones.iter().enumerate() {
            colors.extend((0..z.info.led_count).map(|_| rgb(i as u8 + 1, 0, 0)));
        }
        let frames = layout::frames(b, &zones, Mode::Sync, &colors);
        assert_eq!(frames.len(), 1);
        let (target, slots) = &frames[0];
        assert_eq!(*target, Target::Board);
        for (i, (name, start)) in expected.iter().enumerate() {
            let n = zones[i].info.led_count;
            for k in 0..n {
                assert_eq!(
                    slots[start + k],
                    rgb(i as u8 + 1, 0, 0),
                    "{}: {name} LED {k}",
                    b.name
                );
            }
        }
        let lit = slots.iter().filter(|c| **c != Rgb::BLACK).count();
        assert_eq!(lit, colors.len(), "{}: nothing else lit", b.name);
        // Separate mode: one report per addressable header, then the board's.
        let frames = layout::frames(b, &zones, Mode::Separate, &colors);
        let targets: Vec<Target> = frames.iter().map(|(t, _)| *t).collect();
        let mut want: Vec<Target> = Argb::ALL
            .into_iter()
            .filter(|h| h.on(b))
            .map(Argb::target)
            .collect();
        want.push(Target::Board);
        assert_eq!(targets, want, "{}", b.name);
    }
}

/// The separate switch report of every per-LED board: the records at 31, 42 and 53
/// take the per-LED values exactly when the board has that header, and the onboard
/// master at 74 lets them run; every other byte is G3's.
#[test]
fn every_per_led_board_switches_its_own_headers() {
    let g3 = golden(G3);
    for b in BOARDS.iter().filter(|b| b.drive == Drive::PerLed) {
        let r = reports::switch_report(Mode::Separate, b);
        let mut want = g3.clone();
        for (at, count, has) in [
            (31, 0xC8, b.has(Header::A1)),
            (42, 0xF0, b.has(Header::A2)),
            (53, 0xF0, b.third().is_some()),
        ] {
            if has {
                want[at] = 0x25;
                want[at + 10] = count;
            }
        }
        want[74 + 8] = 0xB1;
        assert_eq!(r.to_vec(), want, "{}", b.name);
    }
}

/// The record each zone of every zone board colours, as section 4.1 and 7.3 place
/// it.
#[test]
fn every_zone_board_colours_its_records() {
    for b in BOARDS.iter().filter(|b| b.drive == Drive::Zones) {
        let zones = layout::zones(b);
        let mut colors = Vec::new();
        let mut want: Vec<(usize, Rgb)> = Vec::new();
        for (i, z) in zones.iter().enumerate() {
            for k in 0..z.info.led_count {
                let c = rgb(i as u8 + 1, k as u8 + 1, 0x77);
                colors.push(c);
                let at = match z.info.name.as_str() {
                    "JRGB1" => 1,
                    "JRGB2" if b.model == 0x7E28 => 134,
                    "JRGB2" => 174,
                    "JPIPE1" => 11,
                    "JPIPE2" => 21,
                    "JRAINBOW1" => 31,
                    "JRAINBOW2" => 42,
                    "Onboard LEDs" if b.model == 0x7E28 && k == 5 => 64,
                    "Onboard LEDs" => 84 + 10 * k,
                    other => panic!("{}: zone {other}", b.name),
                };
                want.push((at, c));
            }
        }
        let report = reports::zone_report(b, &layout::record_colours(&zones, &colors));
        for (at, c) in &want {
            let rec = &report[*at..*at + 10];
            // Record 7 of 7E28 in OpenRGB's form (open question 19).
            let (level, flags) = if *at == 64 { (0, 0) } else { (0x28, 0x80) };
            assert_eq!(
                rec,
                &[1, c.r, c.g, c.b, level, c.r, c.g, c.b, flags, 0][..],
                "{}: record {at}",
                b.name
            );
        }
        // Nothing else is lit, the third header and the master stay dark.
        let lit: Vec<usize> = reports::colour_records(b)
            .filter(|at| report[at + 1..at + 4] != [0, 0, 0])
            .collect();
        assert_eq!(lit.len(), want.len(), "{}", b.name);
        assert_eq!(report[53..64], [1, 0, 0, 0, 0x28, 0, 0, 0, 0, 0, 0]);
        assert_eq!(report[74..84], [1, 0, 0, 0, 0x28, 0, 0, 0, 0x80, 0]);
        assert_eq!(report[184], 0);
        assert!(reports::is_zone_report(b, &report));
        // The third header and 7E28's strips (counted 0) aren't shown.
        assert!(
            !zones
                .iter()
                .any(|z| ["JRAINBOW3", "JCORSAIR"].contains(&z.info.name.as_str()))
        );
    }
    let names: Vec<String> = layout::zones(board(0x7E28))
        .into_iter()
        .map(|z| z.info.name)
        .collect();
    assert_eq!(
        names,
        ["Onboard LEDs", "JRGB1", "JRGB2", "JRAINBOW1", "JRAINBOW2"]
    );
}

/// Changed in the third check: record 7 took the form of the other records (+4 =
/// 0x28, flags 0x80), a guess no open driver sends; now OpenRGB's form, in the
/// report and in the gate (7.3, open question 19).
#[test]
fn the_7e28_record_7_takes_openrgbs_form() {
    let b = board(0x7E28);
    let report = reports::zone_report(b, &[(64, rgb(1, 2, 3))]);
    assert_eq!(report[64..74], [1, 1, 2, 3, 0, 1, 2, 3, 0, 0]);
    let mut g = gate(0x7E28);
    assert!(feature(&mut g, &report).is_ok());
    // The guessed form is refused, lit or dark.
    for c in [rgb(1, 2, 3), Rgb::BLACK] {
        let mut guess = reports::zone_report(b, &[(64, c)]);
        guess[68] = 0x28;
        guess[72] = 0x80;
        assert!(feature(&mut g, &guess).is_err(), "{c:?}");
    }
    let dark = reports::zone_report(board(0x7C37), &[]);
    assert_eq!(dark[64..74], [1, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(reports::zone_report(b, &[])[64..74], dark[64..74]);
    let place = layout::zones(b)
        .into_iter()
        .find(|z| z.info.name == "Onboard LEDs")
        .unwrap()
        .place;
    assert_eq!(place, Place::Records(vec![84, 94, 104, 114, 124, 64]));
}

#[test]
fn parts_on_a_jrainbow_header_send_what_its_led_count_sent() {
    use candela_core::with_parts::{Ports, WithParts};
    // By hand: JRAINBOW2 at 3 × 16 + 20 = 68 LEDs.
    let (mut plain, pc) = connected(0x7D69, &golden(G1));
    sizes(&mut plain, &[("JRAINBOW2", 68)]);
    plain.start().unwrap();
    pc.mock.clear();
    let colours = |n: usize| (0..n).map(|i| rgb(i as u8, 3, 4)).collect::<Vec<_>>();
    plain.write_frame(&colours(plain.total_leds())).unwrap();
    let want = pc.features();

    let (dev, c) = connected(0x7D69, &golden(G1));
    let mut dev = WithParts::new(Box::new(dev), Ports::resizable());
    let names = dev.setup().unwrap().limits["channels"].clone();
    assert_eq!(names, serde_json::json!(["JRAINBOW1", "JRAINBOW2", "JRAINBOW3"]));
    let j2 = names.as_array().unwrap().iter().position(|n| n == "JRAINBOW2").unwrap();
    let mut channels = vec![serde_json::json!({}); 3];
    channels[j2] = serde_json::json!({ "devices": [{ "component": "corsair.rgb.ll120", "count": 3 }, { "leds": 20 }] });
    dev.set_setup(&serde_json::json!({ "channels": channels })).unwrap();
    assert!(c.features().is_empty(), "choosing parts sends nothing");
    assert!(dev.zones().iter().any(|z| z.name == "JRAINBOW2 · 3 · LL120 RGB"));
    assert_eq!(dev.total_leds(), plain.total_leds());
    dev.start().unwrap();
    c.mock.clear();
    dev.write_frame(&colours(dev.total_leds())).unwrap();
    assert_eq!(c.features(), want, "the same reports");
    // JRAINBOW1 takes 200: 13 × 16 is 8 over.
    let mut over = vec![serde_json::json!({}); 3];
    over[0] = serde_json::json!({ "devices": [{ "component": "corsair.rgb.ll120", "count": 12 }, { "component": "corsair.rgb.ll120" }] });
    let e = dev.set_setup(&serde_json::json!({ "channels": over })).unwrap_err().to_string();
    assert!(e.contains("8 over the 200"), "{e}");
}
