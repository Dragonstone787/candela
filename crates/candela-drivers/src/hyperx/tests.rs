//! Section 13's golden packets byte for byte; a test for each row of section
//! 11's table and for its first paragraph, variant by variant; the exact USB ids
//! of section 2; the layouts of section 9; the timing of sections 7.4 and 8; and
//! the open, frame, sleep, mute and stop sequences of section 7 on a mock device.

use super::gate::Gate;
use super::layout::{Board, EXTRA_BLOCK, PLANE_KEYS};
use super::models::{HP, IDS, KINGSTON, NEVER_OPEN};
use super::variant_r::{Ack, Lengths};
use super::*;
use crate::hid_util::{self, HidIo};
use candela_core::ZoneLayout;
use std::collections::VecDeque;

// --- Section 13, as printed there --------------------------------------------

const G1: &str = "
000: 00 04 F2 00 00 00 00 00 00 01 00 00 00 00 00 00
016: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
032: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
048: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
064: 00
";

const G2: &str = "
000: 00 81 12 34 56 81 65 43 21 00 00 00 00 00 00 00
016: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
032: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
048: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
064: 00
";

const G3: &str = "
000: 81 12 34 56 81 65 43 21 00 00 00 00 00 00 00 00
016: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
032: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
048: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
";

const G4: &str = "
000: 00 81 79 00 00 81 F2 00 00 00 00 00 00 00 00 00
016: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
032: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
048: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
064: 00
";

const G5: &str = "
000: 00 04 F2 00 00 00 00 00 00 05 00 00 00 00 00 00
016: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
032: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
048: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
064: 00
";

const G6: &str = "
000: 00 81 00 00 00 81 11 22 33 81 00 00 00 81 00 00
016: 00 81 00 00 00 81 00 00 00 81 00 00 00 81 00 00
032: 00 81 00 00 00 81 00 00 00 81 00 00 00 81 00 00
048: 00 81 00 00 00 81 00 00 00 81 00 00 00 81 00 00
064: 00
";

const G7: &str = "
000: 00 81 00 00 00 81 00 00 00 81 00 00 00 81 00 00
016: 00 81 00 00 00 81 00 00 00 81 44 55 66 00 00 00
032: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
048: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
064: 00
";

const G8: &str = "
000: 00 81 10 20 30 81 00 00 00 81 00 00 00 81 00 00
016: 00 81 00 00 00 81 00 00 00 81 00 00 00 81 00 00
032: 00 81 00 00 00 81 00 00 00 81 00 00 00 81 00 00
048: 00 81 40 50 60 81 00 00 00 81 00 00 00 81 00 00
064: 00
";

const G9: &str = "
000: 00 81 00 00 00 81 00 00 00 81 10 11 12 81 00 00
016: 00 81 00 00 00 81 00 00 00 81 00 00 00 81 00 00
032: 00 81 00 00 00 81 00 00 00 81 00 00 00 81 00 00
048: 00 81 00 00 00 81 00 00 00 81 20 21 22 81 00 00
064: 00
";

const G10: &str = "
000: 44 01 06 00 00 00 00 00 00 00 00 00 00 00 00 00
016: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
032: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
048: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
";

const G11: &str = "
000: 44 02 00 00 10 20 30 00 00 00 00 00 00 00 00 00
016: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
032: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
048: 00 00 00 00 00 00 00 00 00 00 00 00 00 40 50 60
";

const G12: &str = "
000: 44 02 05 00 01 02 03 00 00 00 00 00 00 00 00 00
016: 00 00 00 00 00 00 00 00 00 70 80 90 00 00 00 00
032: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
048: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
";

const G13: &str = "
000: FF 01 00 00 00 00 00 00 00 00 00 00 00 00 44 02
016: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
032: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
048: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
";

const G14: &str = "
000: 10 01 00 00 00 00 00 00 00 00 00 00 00 00 00 00
016: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
032: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
048: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
";

const G15_START: &str = "
000: 44 01 01 00 00 00 00 00 00 00 00 00 00 00 00 00
016: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
032: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
048: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
";

const G15_CHUNK: &str = "
000: 44 02 00 00 12 34 56 00 00 00 00 00 00 00 00 00
016: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
032: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
048: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
";

const G16: &str = "
000: 07 16 01 A0 00 00 00 00 50 00 00 00 00 00 00 00
016: 00 00 00 00 00 00 00 00 60 00 00 00 00 00 00 00
032: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
048: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
064: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
080: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
096: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
112: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
128: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
144: 00 00 00 00 00 70 00 00 00 00 00 00 00 00 00 00
160: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
176: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
192: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
208: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
224: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
240: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
256: 00 00 00 00 00 00 00 00
";

const G17: &str = "
000: 07 16 04 A0 00 00 00 00 11 00 00 00 00 00 00 00
016: 00 00 44 00 00 00 00 00 00 00 00 00 00 00 00 00
032: 00 00 55 00 00 00 00 00 00 22 00 00 00 00 00 00
048: 00 00 66 00 00 00 00 00 00 33 00 00 00 00 00 00
064: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
080: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
096: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
112: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
128: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
144: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
160: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
176: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
192: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
208: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
224: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
240: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
256: 00 00 00 00 00 00 00 00
";

const G18: &str = "
000: 07 14 00 A0 00 00 00 00 00 10 00 00 00 00 00 00
016: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
032: 00 00 00 00 00 00 00 00 00 20 00 00 00 00 00 00
048: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
064: 00 00 00 00 00 00 00 00 00 30 00 00 00 00 00 00
080: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
096: 00 00 00 00 00 00 00 00 00 00 00 00 40 50 60 00
112: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
128: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
144: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
160: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
176: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
192: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
208: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
224: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
240: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
256: 00 00 00 00 00 00 00 00
";

const G19: &str = "
000: 07 0A 12 34 56 00 00 00 A0 00 00 00 00 00 00 00
016: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
032: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
048: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
064: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
080: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
096: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
112: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
128: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
144: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
160: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
176: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
192: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
208: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
224: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
240: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
256: 00 00 00 00 00 00 00 00
";

const G20: &str = "
000: 07 0A 11 22 33 44 55 66 A0 00 00 00 00 00 00 00
016: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
032: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
048: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
064: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
080: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
096: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
112: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
128: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
144: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
160: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
176: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
192: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
208: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
224: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
240: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
256: 00 00 00 00 00 00 00 00
";

const G21: &str = "
000: 00 D2 10 00 08 12 34 56 12 34 56 64 00 00 00 00
016: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
032: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
048: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
064: 00
";

const G22: &str = "
000: 00 10 00 00 00 00 00 00 00 00 00 00 00 00 00 00
016: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
032: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
048: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
064: 00
";

const G23: &str = "
000: 00 A2 00 00 3C 22 55 00 00 00 00 00 00 00 00 00
016: 00 00 00 00 00 11 44 00 00 00 00 00 00 00 00 00
032: 00 00 00 00 00 33 66 00 00 00 00 00 00 00 00 00
048: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
064: 00
";

/// Shown short, as OR writes it; Candela pads it to 65 bytes (section 3.5).
const G24: &str = "
000: 00 A2 06 00 14 00 00 70 00 00 00 00 00 00 00 00
016: 00 00 00 00 00 00 00 90 00
";

const G25: &str = "
000: 00 04 F2 00 00 00 00 00 00 02 00 00 00 00 00 00
016: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
032: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
048: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
064: 00
";

const G26: &str = "
000: 00 81 12 34 56 81 65 43 21 00 00 00 00 00 00 00
016: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
032: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
048: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
064: 00
";

const G27: &str = "
000: 77 06 01 00 00 00 00 00 00 00 00 00 00 00 00 00
016: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
032: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
048: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
";

/// A dump of section 13 ("000: 00 04 F2 …") as bytes.
fn dump(text: &str) -> Vec<u8> {
    text.lines()
        .filter_map(|line| line.split_once(':'))
        .flat_map(|(_, bytes)| bytes.split_whitespace())
        .map(|b| u8::from_str_radix(b, 16).expect("a hex byte"))
        .collect()
}

fn padded(mut bytes: Vec<u8>, len: usize) -> Vec<u8> {
    bytes.resize(len, 0);
    bytes
}

// --- Helpers ---------------------------------------------------------------------

const QUICK: Timing = Timing {
    stream_gap: Duration::ZERO,
    elite_gap: Duration::ZERO,
    plane_gap: Duration::ZERO,
    zone_gap: Duration::ZERO,
    ack_mouse: Duration::from_millis(100),
    ack_other: Duration::from_millis(100),
    probe: Duration::from_secs(3),
    pause: Duration::from_secs(5),
    battery: Duration::from_secs(60),
};

fn rgb(r: u8, g: u8, b: u8) -> Rgb {
    Rgb::new(r, g, b)
}

fn manual_clock() -> Clock {
    Clock(Some(Arc::new(Mutex::new(Instant::now()))))
}

fn advance(clock: &Clock, by: Duration) {
    if let Some(t) = &clock.0 {
        *t.lock().unwrap() += by;
    }
}

fn row(vid: u16, pid: u16) -> &'static Id {
    models::find(vid, pid).expect("a listed id")
}

fn meta() -> Meta {
    Meta {
        id: "hyperx:test".into(),
        location: "test".into(),
        serial: None,
        release: 0x0105,
    }
}

/// The scripted device, where a look at the queue (a read that doesn't wait) finds
/// what is there already: `late` acknowledgements and events, not those queued for
/// the frame that is still to go out.
#[derive(Clone, Default)]
struct MockIo {
    io: hid_util::MockIo,
    late: Arc<Mutex<Vec<Vec<u8>>>>,
}

impl MockIo {
    fn new() -> Self {
        Self::default()
    }
}

impl std::ops::Deref for MockIo {
    type Target = hid_util::MockIo;
    fn deref(&self) -> &hid_util::MockIo {
        &self.io
    }
}

impl HidIo for MockIo {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        self.io.write(data)
    }
    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        if let Some(r) = self.late.lock().unwrap().pop() {
            buf[..r.len()].copy_from_slice(&r);
            return Ok(r.len());
        }
        let acknowledges = |r: &Vec<u8>| r.len() == 64 && r[..2] == [0xFF, 0x01] && r[14] == 0x44;
        if timeout_ms == 0 && self.io.replies.lock().unwrap().front().is_some_and(acknowledges) {
            return Err(DeviceError::Timeout);
        }
        self.io.read_timeout(buf, timeout_ms)
    }
    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        self.io.send_feature_report(data)
    }
    fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        self.io.get_feature_report(buf)
    }
}

type Opening = Result<(HyperX<MockIo>, Vec<String>), String>;

/// Opens the product with these ids on `io`, whose replies the test queued.
fn open_with(vid: u16, pid: u16, io: &MockIo, clock: &Clock, mute: Option<mute::Mute>) -> Opening {
    let row = row(vid, pid);
    let lengths = Lengths::DEFAULT;
    let port = Port::new(io.clone(), Gate::new(vid, pid, row.product, lengths));
    HyperX::connect(port, row, meta(), lengths, QUICK, clock.clone(), mute)
}

fn open_on(vid: u16, pid: u16, io: &MockIo, clock: &Clock) -> Opening {
    open_with(vid, pid, io, clock, None)
}

fn device(vid: u16, pid: u16, io: &MockIo) -> HyperX<MockIo> {
    open_on(vid, pid, io, &manual_clock()).expect("it opens").0
}

/// The name of each LED of the frame, in frame order.
fn names(d: &dyn Device) -> Vec<String> {
    d.zones()
        .iter()
        .flat_map(|z| {
            (0..z.led_count).map(move |i| {
                z.led_names
                    .get(i)
                    .cloned()
                    .unwrap_or_else(|| format!("{} {i}", z.name))
            })
        })
        .collect()
}

/// A frame for `d`, black but for the LEDs named.
fn frame(d: &dyn Device, lit: &[(&str, Rgb)]) -> Vec<Rgb> {
    let names = names(d);
    let mut f = vec![Rgb::BLACK; d.total_leds()];
    for &(name, c) in lit {
        let i = names
            .iter()
            .position(|n| n == name)
            .unwrap_or_else(|| panic!("{} has no LED {name:?}", d.info().name));
        f[i] = c;
    }
    f
}

/// Variant R's identity reply `11 01` (section 4.3), firmware 13 61.
fn identity(vid: u16, pid: u16, leds: u8) -> Vec<u8> {
    let mut r = vec![0u8; 64];
    r[..2].copy_from_slice(&[0x11, 0x01]);
    r[35..37].copy_from_slice(&vid.to_le_bytes());
    r[41..43].copy_from_slice(&pid.to_le_bytes());
    r[43..45].copy_from_slice(&[0x13, 0x61]);
    r[54] = leds;
    r
}

/// Variant R's acknowledgement of a request starting `head`.
fn ack(head: [u8; 2], result: u8) -> Vec<u8> {
    let mut r = vec![0u8; 64];
    r[..2].copy_from_slice(&[0xFF, 0x01]);
    r[14..17].copy_from_slice(&[head[0], head[1], result]);
    r
}

/// The acknowledgements of one frame of `chunks` chunks, all accepted.
fn acks(io: &MockIo, chunks: u8) {
    io.push_reply(ack([0x44, 0x01], 0));
    for _ in 0..chunks {
        io.push_reply(ack([0x44, 0x02], 0));
    }
}

/// An `FB` report: a key press or a DPI change (section 3.2).
fn fb() -> Vec<u8> {
    padded(vec![0xFB, 0x03, 0x01], 64)
}

/// The Origins Core's identity reply (section 4.6).
fn core_identity(layout: u8) -> Vec<u8> {
    let mut r = vec![0u8; 64];
    r[4] = 0x40;
    r[5..7].copy_from_slice(&[0x01, 0x05]);
    let name = b"Alloy Origins Core";
    r[9..9 + name.len()].copy_from_slice(name);
    r[56] = layout;
    r
}

/// A variant F, D or C message (no report id) as hidapi takes it.
fn unnumbered(pipe: Pipe, message: &[u8]) -> Report {
    let mut bytes = vec![0u8];
    bytes.extend_from_slice(message);
    Report {
        pipe,
        bytes: padded(bytes, 65),
    }
}

fn feature(message: &[u8]) -> Report {
    unnumbered(Pipe::Feature, message)
}

fn output(message: &[u8]) -> Report {
    unnumbered(Pipe::Output, message)
}

/// A variant R report: report id first, 64 bytes.
fn numbered(message: &[u8]) -> Report {
    Report {
        pipe: Pipe::Output,
        bytes: padded(message.to_vec(), 64),
    }
}

/// A variant P report: report id 07 first, 264 bytes.
fn report7(message: &[u8]) -> Report {
    Report {
        pipe: Pipe::Feature,
        bytes: padded(message.to_vec(), variant_p::LEN),
    }
}

/// A 64-byte message with these bytes set.
fn message(set: &[(usize, u8)]) -> Vec<u8> {
    let mut m = vec![0u8; 64];
    for &(at, v) in set {
        m[at] = v;
    }
    m
}

fn gate(vid: u16, pid: u16) -> Gate {
    Gate::new(vid, pid, row(vid, pid).product, Lengths::DEFAULT)
}

#[track_caller]
fn refused(g: &mut Gate, r: &Report) {
    assert!(
        g.check(r).is_err(),
        "the allow-list let through {:02X?}",
        &r.bytes[..r.bytes.len().min(12)]
    );
}

#[track_caller]
fn allowed(g: &mut Gate, r: &Report) {
    if let Err(e) = g.check(r) {
        panic!("refused {:02X?}: {e}", &r.bytes[..r.bytes.len().min(12)]);
    }
}

fn ids_of(variant: fn(&Variant) -> bool) -> Vec<(u16, u16)> {
    IDS.iter()
        .filter(|i| variant(&i.product.variant))
        .map(|i| (i.vid, i.pid))
        .collect()
}

fn stream(product: &Product) -> models::Stream {
    match product.variant {
        Variant::F(s) => s,
        _ => panic!("{} is not variant F", product.name),
    }
}

/// An audio device's reports for the mute reader.
#[derive(Clone, Default)]
struct Audio(Arc<Mutex<VecDeque<Vec<u8>>>>);

impl Audio {
    fn push(&self, report: Vec<u8>) {
        self.0.lock().unwrap().push_back(report);
    }
}

impl mute::InputOnly for Audio {
    fn read_timeout(&mut self, buf: &mut [u8], _timeout_ms: i32) -> DeviceResult<usize> {
        match self.0.lock().unwrap().pop_front() {
            Some(r) => {
                let n = r.len().min(buf.len());
                buf[..n].copy_from_slice(&r[..n]);
                Ok(n)
            }
            None => Err(DeviceError::Timeout),
        }
    }
}

// --- Golden packets (section 13) -------------------------------------------------

#[test]
fn g1_g2_quadcast_s_frame() {
    for pid in [0x0F8B, 0x068C, 0x0294, 0x028C, 0x048C, 0x0D8B] {
        let io = MockIo::new();
        let mut d = device(HP, pid, &io);
        let f = frame(
            &d,
            &[
                ("Upper half", rgb(0x12, 0x34, 0x56)),
                ("Lower half", rgb(0x65, 0x43, 0x21)),
            ],
        );
        d.write_frame(&f).unwrap();
        assert_eq!(io.features(), vec![dump(G1), dump(G2)]);
        assert!(io.writes().is_empty());
    }
    let io = MockIo::new();
    let mut d = device(KINGSTON, 0x171F, &io);
    d.write_frame(&[rgb(0x12, 0x34, 0x56), rgb(0x65, 0x43, 0x21)])
        .unwrap();
    assert_eq!(io.features(), vec![dump(G1), dump(G2)]);
}

#[test]
fn g1_duocast_and_quadcast_2_start_the_same_way() {
    for (pid, upper) in [(0x098C, "Upper ring"), (0x09AF, "Upper part")] {
        let io = MockIo::new();
        let mut d = device(HP, pid, &io);
        let f = frame(&d, &[(upper, rgb(1, 2, 3))]);
        d.write_frame(&f).unwrap();
        assert_eq!(io.features()[0], dump(G1));
        assert_eq!(io.features().len(), 2);
    }
}

#[test]
fn g3_control_transfer() {
    let req = usb::SetReport::feature(0, &dump(G2)).unwrap();
    assert_eq!(
        req.setup(),
        [0x21, 0x09, 0x00, 0x03, 0x00, 0x00, 0x40, 0x00]
    );
    assert_eq!(req.data, dump(G3));
    assert_eq!(usb::CONTROL_TIMEOUT, Duration::from_secs(1));
}

#[test]
fn g4_quadcast_2_brightness() {
    let io = MockIo::new();
    let mut d = device(HP, 0x09AF, &io);
    let f = frame(
        &d,
        &[
            ("Upper part", rgb(0xFF, 0xFF, 0xFF)),
            ("Lower part", rgb(0x80, 0x80, 0x80)),
        ],
    );
    d.write_frame(&f).unwrap();
    assert_eq!(io.features()[1], dump(G4));
    // The largest component counts: a full blue is full brightness.
    assert_eq!(variant_f::brightness(rgb(0, 0, 0xFF)), rgb(0xF2, 0, 0));
    assert_eq!(variant_f::brightness(Rgb::BLACK), Rgb::BLACK);
}

#[test]
fn g5_g6_g7_origins_60() {
    for (vid, pid) in [(KINGSTON, 0x1734), (HP, 0x0C8E)] {
        let io = MockIo::new();
        let mut d = device(vid, pid, &io);
        let f = frame(
            &d,
            &[
                ("Esc", rgb(0x11, 0x22, 0x33)),
                ("Fn", rgb(0x44, 0x55, 0x66)),
            ],
        );
        d.write_frame(&f).unwrap();
        let sent = io.features();
        assert_eq!(sent.len(), 6);
        assert_eq!(sent[0], dump(G5));
        assert_eq!(sent[1], dump(G6));
        assert_eq!(sent[5], dump(G7));
    }
}

#[test]
fn g8_origins_and_its_ninth_message() {
    for (vid, pid) in [(KINGSTON, 0x16E5), (HP, 0x0591)] {
        let io = MockIo::new();
        let mut d = device(vid, pid, &io);
        let f = frame(
            &d,
            &[
                ("Esc", rgb(0x10, 0x20, 0x30)),
                ("F1", rgb(0x40, 0x50, 0x60)),
            ],
        );
        d.write_frame(&f).unwrap();
        let sent = io.features();
        assert_eq!(sent.len(), 10);
        assert_eq!(sent[0][9], 0x09);
        assert_eq!(sent[1], dump(G8));
        // OR's ninth message: one black slot, then 00 (section 4.2).
        assert_eq!(sent[9], padded(vec![0x00, 0x81], 65));
    }
}

#[test]
fn g9_elite_2_media_and_light_bar() {
    for (vid, pid) in [(KINGSTON, 0x1711), (HP, 0x058F)] {
        let io = MockIo::new();
        let mut d = device(vid, pid, &io);
        let f = frame(
            &d,
            &[
                ("Mute", rgb(0x10, 0x11, 0x12)),
                ("Light bar 1", rgb(0x20, 0x21, 0x22)),
            ],
        );
        d.write_frame(&f).unwrap();
        let sent = io.features();
        assert_eq!(sent.len(), 10);
        assert_eq!(sent[0][9], 0x09);
        assert_eq!(sent[8], dump(G9));
    }
}

#[test]
fn g10_to_g14_quadcast_2_s() {
    let io = MockIo::new();
    io.push_reply(identity(HP, 0x02B5, 108));
    let mut d = device(HP, 0x02B5, &io);
    assert_eq!(io.writes(), vec![dump(G14)]);
    assert_eq!(d.info().firmware.as_deref(), Some("6113"));
    io.clear();
    acks(&io, 6);
    let mut f = vec![Rgb::BLACK; 108];
    f[0] = rgb(0x10, 0x20, 0x30);
    f[19] = rgb(0x40, 0x50, 0x60);
    f[100] = rgb(0x01, 0x02, 0x03);
    f[107] = rgb(0x70, 0x80, 0x90);
    d.write_frame(&f).unwrap();
    let sent = io.writes();
    assert_eq!(sent.len(), 7);
    assert_eq!(sent[0], dump(G10));
    assert_eq!(sent[1], dump(G11));
    assert_eq!(sent[6], dump(G12));
    assert!(io.features().is_empty());
}

#[test]
fn g13_acknowledgement() {
    let g13 = dump(G13);
    assert_eq!(variant_r::ack(&g13, &[0x44, 0x02]), Some(Ack::Accepted));
    assert_eq!(variant_r::ack(&g13, &[0x44, 0x01]), None);
    assert_eq!(variant_r::ack(&g13, &[0x10, 0x01]), None);
    let mut refused = g13.clone();
    refused[16] = 0x01;
    assert_eq!(
        variant_r::ack(&refused, &[0x44, 0x02]),
        Some(Ack::Refused(0x01))
    );
    // Neither an identity reply nor an FB report is an acknowledgement.
    assert_eq!(
        variant_r::ack(&identity(HP, 0x02B5, 108), &[0x44, 0x02]),
        None
    );
    assert_eq!(variant_r::ack(&fb(), &[0x44, 0x02]), None);
}

#[test]
fn g14_identity_request() {
    assert_eq!(variant_r::identity(&Lengths::DEFAULT).bytes, dump(G14));
    let reply = variant_r::identity_reply(&identity(HP, 0x02B5, 108)).unwrap();
    assert_eq!((reply.vid, reply.pid, reply.leds), (HP, 0x02B5, 108));
    assert_eq!(reply.firmware_text(), "6113");
    assert_eq!(variant_r::identity_reply(&dump(G13)), None);
    assert_eq!(
        variant_r::identity_reply(&identity(HP, 0x02B5, 108)[..54]),
        None
    );
}

#[test]
fn g15_haste_2() {
    for pid in [0x0B97, 0x0D97, 0x0F98] {
        let io = MockIo::new();
        io.push_reply(identity(HP, pid, 1));
        let mut d = device(HP, pid, &io);
        io.clear();
        acks(&io, 1);
        d.write_frame(&[rgb(0x12, 0x34, 0x56)]).unwrap();
        assert_eq!(io.writes(), vec![dump(G15_START), dump(G15_CHUNK)]);
    }
}

#[test]
fn g16_g17_alloy_elite_rgb() {
    let io = MockIo::new();
    let mut d = device(KINGSTON, 0x16BE, &io);
    let f = frame(
        &d,
        &[
            ("Esc", rgb(0x50, 0, 0)),
            ("F1", rgb(0x60, 0, 0)),
            ("KP .", rgb(0x70, 0, 0)),
            ("Light bar 1", rgb(0x11, 0x22, 0x33)),
            ("Mute", rgb(0x44, 0x55, 0x66)),
        ],
    );
    d.write_frame(&f).unwrap();
    let sent = io.features();
    assert_eq!(sent.len(), 4);
    assert_eq!(sent[0], dump(G16));
    assert_eq!(sent[1], padded(vec![0x07, 0x16, 0x02, 0xA0], 264));
    assert_eq!(sent[2], padded(vec![0x07, 0x16, 0x03, 0xA0], 264));
    assert_eq!(sent[3], dump(G17));
}

#[test]
fn alloy_fps_rgb_sends_three_planes() {
    let io = MockIo::new();
    let mut d = device(KINGSTON, 0x16DC, &io);
    let f = frame(&d, &[("Esc", rgb(0x50, 0x51, 0x52))]);
    d.write_frame(&f).unwrap();
    let sent = io.features();
    assert_eq!(sent.len(), 3);
    for (n, plane) in sent.iter().enumerate() {
        assert_eq!(plane[..4], [0x07, 0x16, n as u8 + 1, 0xA0]);
        assert_eq!(plane[0x08], 0x50 + n as u8);
    }
}

#[test]
fn g18_pulsefire_surge() {
    for (vid, pid) in [(KINGSTON, 0x16D3), (HP, 0x0490)] {
        let io = MockIo::new();
        let mut d = device(vid, pid, &io);
        let f = frame(
            &d,
            &[
                ("Ring 1", rgb(0x10, 0x20, 0x30)),
                ("Logo", rgb(0x40, 0x50, 0x60)),
            ],
        );
        d.write_frame(&f).unwrap();
        assert_eq!(io.features(), vec![dump(G18)]);
    }
}

#[test]
fn g19_pulsefire_core_and_fps_pro() {
    for (vid, pid, zone) in [
        (KINGSTON, 0x16DE, "Logo"),
        (HP, 0x0D8F, "Logo"),
        (KINGSTON, 0x16D7, "Wheel and logo"),
    ] {
        let io = MockIo::new();
        let mut d = device(vid, pid, &io);
        let f = frame(&d, &[(zone, rgb(0x12, 0x34, 0x56))]);
        d.write_frame(&f).unwrap();
        assert_eq!(io.features(), vec![dump(G19)]);
    }
}

#[test]
fn g20_pulsefire_raid() {
    let io = MockIo::new();
    let mut d = device(KINGSTON, 0x16E4, &io);
    let f = frame(
        &d,
        &[
            ("Scroll wheel", rgb(0x11, 0x22, 0x33)),
            ("Logo", rgb(0x44, 0x55, 0x66)),
        ],
    );
    d.write_frame(&f).unwrap();
    assert_eq!(io.features(), vec![dump(G20)]);
}

#[test]
fn g21_pulsefire_dart() {
    for (vid, pid) in [
        (KINGSTON, 0x16E2),
        (HP, 0x088E),
        (KINGSTON, 0x16E1),
        (HP, 0x068E),
    ] {
        let io = MockIo::new();
        let mut d = device(vid, pid, &io);
        // At open: the battery read (section 10.3), nothing else.
        assert_eq!(io.writes(), vec![output(&[0x51]).bytes]);
        io.clear();
        let f = frame(
            &d,
            &[
                ("Scroll wheel", rgb(0x12, 0x34, 0x56)),
                ("Logo", rgb(1, 2, 3)),
            ],
        );
        d.write_frame(&f).unwrap();
        let sent = io.writes();
        // Wheel, then logo (section 7.3).
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0], dump(G21));
        assert_eq!(
            sent[1],
            output(&[0xD2, 0x00, 0x00, 0x08, 1, 2, 3, 1, 2, 3, 0x64]).bytes
        );
        // Both zones alike: one message for zone 20.
        io.clear();
        d.write_frame(&[rgb(9, 8, 7), rgb(9, 8, 7)]).unwrap();
        assert_eq!(
            io.writes(),
            vec![output(&[0xD2, 0x20, 0x00, 0x08, 9, 8, 7, 9, 8, 7, 0x64]).bytes]
        );
    }
}

#[test]
fn haste_wireless_one_zone() {
    for pid in [0x048E, 0x028E] {
        let io = MockIo::new();
        let mut d = device(HP, pid, &io);
        assert!(io.writes().is_empty(), "nothing is read at open");
        d.write_frame(&[rgb(0x12, 0x34, 0x56)]).unwrap();
        // SR's form: the second colour 00 (section 4.5).
        assert_eq!(
            io.writes(),
            vec![output(&[0xD2, 0x20, 0x00, 0x08, 0x12, 0x34, 0x56, 0, 0, 0, 0x64]).bytes]
        );
        let mut g = gate(HP, pid);
        refused(&mut g, &variant_d::zone(0x20, rgb(1, 2, 3), true));
        refused(&mut g, &variant_d::zone(0x10, rgb(1, 2, 3), false));
        refused(&mut g, &variant_d::read(0x52));
    }
}

#[test]
fn g22_g23_g24_origins_core() {
    for (vid, pid) in [(KINGSTON, 0x16E6), (HP, 0x098F)] {
        let io = MockIo::new();
        io.push_reply(core_identity(variant_c::ANSI));
        let mut d = device(vid, pid, &io);
        assert_eq!(io.writes(), vec![dump(G22)]);
        assert_eq!(d.info().firmware.as_deref(), Some("01.05"));
        io.clear();
        let f = frame(
            &d,
            &[
                ("Esc", rgb(0x11, 0x22, 0x33)),
                ("F1", rgb(0x44, 0x55, 0x66)),
                ("Right", rgb(0x70, 0x80, 0x90)),
            ],
        );
        d.write_frame(&f).unwrap();
        let sent = io.writes();
        assert_eq!(sent.len(), 7);
        assert_eq!(sent[0], dump(G23));
        assert_eq!(sent[6], padded(dump(G24), 65));
        // The right arrow's green sits at offset 46 of chunk 5 (section 13).
        assert_eq!(sent[5][1..5], [0xA2, 0x05, 0x00, 0x3C]);
        assert_eq!(sent[5][1 + 4 + 46], 0x80);
    }
}

#[test]
fn g25_fury_ultra() {
    let io = MockIo::new();
    let mut d = device(KINGSTON, 0x1705, &io);
    let f = frame(&d, &[("Edge 19", rgb(1, 2, 3))]);
    d.write_frame(&f).unwrap();
    let sent = io.features();
    assert_eq!(sent.len(), 3);
    assert_eq!(sent[0], dump(G25));
    // Slots 16 to 19 in the second message, 00 after them.
    assert_eq!(
        sent[2][1..17],
        [0x81, 0, 0, 0, 0x81, 0, 0, 0, 0x81, 0, 0, 0, 0x81, 1, 2, 3]
    );
    assert!(sent[2][17..].iter().all(|&b| b == 0));
}

#[test]
fn g26_pulsefire_mats() {
    for (vid, pid) in [(HP, 0x0F8D), (KINGSTON, 0x1741)] {
        let io = MockIo::new();
        let mut d = device(vid, pid, &io);
        let f = frame(
            &d,
            &[
                ("Bottom left", rgb(0x12, 0x34, 0x56)),
                ("Top right", rgb(0x65, 0x43, 0x21)),
            ],
        );
        d.write_frame(&f).unwrap();
        // One colour message, announced as one (open question 29).
        assert_eq!(io.features(), vec![dump(G1), dump(G26)]);
    }
}

#[test]
fn g27_mute_report() {
    let muted = dump(G27);
    assert_eq!(mute::parse(&muted), Some(true));
    let mut unmuted = muted.clone();
    unmuted[2] = 0x00;
    assert_eq!(mute::parse(&unmuted), Some(false));
    assert_eq!(mute::parse(&[0x77, 0x05, 0x01]), None);
    assert_eq!(mute::parse(&[0x76, 0x06, 0x01]), None);
    assert_eq!(mute::parse(&[0x77]), None);
}

#[test]
fn haste_uses_srs_form() {
    for (vid, pid) in [(KINGSTON, 0x1727), (HP, 0x0F8F)] {
        let io = MockIo::new();
        let mut d = device(vid, pid, &io);
        d.write_frame(&[rgb(0x12, 0x34, 0x56)]).unwrap();
        let sent = io.features();
        // Open question 1: 02 in byte 8 of the start and of the colour message.
        assert_eq!(sent.len(), 2);
        assert_eq!(
            sent[0],
            padded(vec![0x00, 0x04, 0xF2, 0, 0, 0, 0, 0, 0, 0x02], 65)
        );
        assert_eq!(
            sent[1],
            padded(vec![0x00, 0x81, 0x12, 0x34, 0x56, 0, 0, 0, 0, 0x02], 65)
        );
    }
}

// --- Section 11: what never goes out ----------------------------------------------

#[test]
fn forbidden_microphone_store_animation() {
    for (vid, pid) in [(KINGSTON, 0x171F), (HP, 0x0F8B), (HP, 0x098C)] {
        let mut g = gate(vid, pid);
        // 04 53 with the number of colour messages in byte 7 …
        refused(
            &mut g,
            &feature(&message(&[(0, 0x04), (1, 0x53), (7, 0x02)])),
        );
        // … its colour messages, eight pairs 81 R G B 81 R G B …
        let pairs: Vec<u8> = (0..16).flat_map(|_| [0x81, 0x10, 0x20, 0x30]).collect();
        refused(&mut g, &feature(&pairs));
        // … 04 02, 04 23 with 01 in byte 7, the end message, 04 02 again.
        refused(&mut g, &feature(&[0x04, 0x02]));
        refused(
            &mut g,
            &feature(&message(&[(0, 0x04), (1, 0x23), (7, 0x01)])),
        );
        let end = message(&[(0, 0x08), (59, 0x28), (60, 0x08), (62, 0xAA), (63, 0x55)]);
        refused(&mut g, &feature(&end));
        refused(&mut g, &feature(&[0x04, 0x02]));
        // Even right after a start message the store's colour message doesn't pass.
        allowed(&mut g, &variant_f::start(&stream(row(vid, pid).product)));
        refused(&mut g, &feature(&pairs));
    }
}

#[test]
fn forbidden_04_02_and_04_05_on_every_variant_f_device() {
    for (vid, pid) in ids_of(|v| matches!(v, Variant::F(_))) {
        let mut g = gate(vid, pid);
        refused(&mut g, &feature(&[0x04, 0x02]));
        refused(
            &mut g,
            &feature(&message(&[(0, 0x04), (1, 0x05), (8, 0x01)])),
        );
        refused(
            &mut g,
            &feature(&message(&[(0, 0x04), (1, 0x02), (62, 0xAA), (63, 0x55)])),
        );
    }
}

#[test]
fn forbidden_haste_dpi_message() {
    for (vid, pid) in [(KINGSTON, 0x1727), (HP, 0x0F8F)] {
        let mut g = gate(vid, pid);
        refused(
            &mut g,
            &feature(&message(&[(0, 0x03), (62, 0xAA), (63, 0x55)])),
        );
        refused(
            &mut g,
            &feature(&message(&[
                (0, 0x03),
                (1, 0x01),
                (2, 0x08),
                (62, 0xAA),
                (63, 0x55),
            ])),
        );
    }
}

#[test]
fn forbidden_quadcast_2_stored_brightness() {
    let mut g = gate(HP, 0x09AF);
    refused(&mut g, &feature(&message(&[(12, 0x80)])));
    refused(&mut g, &feature(&[0x04, 0xFD]));
    // Its colour messages carry a brightness 00 to F2 in the red byte only.
    allowed(&mut g, &variant_f::start(&stream(&models::QUADCAST_2)));
    refused(&mut g, &feature(&[0x81, 0xF3, 0, 0, 0x81, 0, 0, 0]));
    refused(&mut g, &feature(&[0x81, 0x10, 0x10, 0, 0x81, 0, 0, 0]));
    allowed(&mut g, &feature(&[0x81, 0xF2, 0, 0, 0x81, 0x79, 0, 0]));
}

#[test]
fn forbidden_quadcast_2_s_store_animation() {
    let mut g = gate(HP, 0x02B5);
    refused(&mut g, &numbered(&[0x44, 0x03, 0x01, 0x06, 0x00]));
    for i in 0..6 {
        let mut chunk = vec![0x44, 0x04, i, 0x00];
        chunk.extend((0..20).flat_map(|_| [0x10, 0x20, 0x30]));
        refused(&mut g, &numbered(&chunk));
    }
    refused(
        &mut g,
        &numbered(&[0x42, 0x02, 0x00, 0x00, 0x00, 0xE8, 0x03]),
    );
    refused(&mut g, &numbered(&[0x40, 0x01, 0x00, 0x00, 0xFF]));
}

#[test]
fn forbidden_hardware_brightness_on_every_variant_r_device() {
    for (vid, pid) in ids_of(|v| matches!(v, Variant::R(_))) {
        let mut g = gate(vid, pid);
        refused(&mut g, &numbered(&[0x40, 0x01, 0x00, 0x00, 0x80]));
        refused(&mut g, &numbered(&[0x40, 0x01, 0x00, 0x00, 0xFF]));
        // Its read isn't Candela's either (section 6).
        refused(&mut g, &numbered(&[0x40, 0x02]));
    }
}

#[test]
fn forbidden_store_parts_on_every_variant_r_device() {
    for (vid, pid) in ids_of(|v| matches!(v, Variant::R(_))) {
        let mut g = gate(vid, pid);
        for second in [0x00, 0x01, 0x02, 0x03] {
            refused(&mut g, &numbered(&[0x42, second]));
        }
        refused(
            &mut g,
            &numbered(&[0x42, 0x02, 0x00, 0x00, 0x00, 0xE8, 0x03]),
        );
        refused(&mut g, &numbered(&[0x44, 0x03, 0x01, 0x06, 0x00]));
        refused(&mut g, &numbered(&[0x44, 0x04, 0x00, 0x00, 0x10]));
    }
}

#[test]
fn forbidden_haste_2_dpi_write() {
    for (vid, pid) in [
        (HP, 0x0B97),
        (HP, 0x0D97),
        (HP, 0x0F98),
        (HP, 0x0DA0),
        (HP, 0x0BA0),
    ] {
        let mut g = gate(vid, pid);
        refused(
            &mut g,
            &numbered(&[0x32, 0x01, 0x01, 0x00, 0x08, 0x1F, 0x04]),
        );
        refused(
            &mut g,
            &numbered(&[0x32, 0x01, 0x00, 0x00, 0x08, 0x1F, 0x04]),
        );
        refused(&mut g, &numbered(&[0x32, 0x02]));
    }
}

#[test]
fn forbidden_elite_rgb_profiles() {
    let mut g = gate(KINGSTON, 0x16BE);
    for profile in 0..3 {
        refused(
            &mut g,
            &report7(&[0x07, 0x01, profile, 0x00, 0x00, 0x00, 0x03, 0x01]),
        );
        refused(&mut g, &report7(&[0x07, 0x02, profile, 0x01, 0x00, 0x05]));
        refused(&mut g, &report7(&[0x07, 0x06, profile, 0x01, 0xFF, 0x00]));
    }
}

#[test]
fn forbidden_surge_profiles() {
    for (vid, pid) in [(KINGSTON, 0x16D3), (HP, 0x0490)] {
        let mut g = gate(vid, pid);
        refused(&mut g, &report7(&[0x07, 0x01, 0x00, 0x01]));
        refused(
            &mut g,
            &report7(&[0x07, 0x03, 0x00, 0x01, 0x01, 0x01, 0x64]),
        );
        refused(&mut g, &report7(&[0x07, 0x07, 0x01]));
    }
}

#[test]
fn forbidden_origins_core_brightness() {
    for (vid, pid) in [(KINGSTON, 0x16E6), (HP, 0x098F)] {
        let mut g = gate(vid, pid);
        refused(&mut g, &output(&[0xA7, 0x00, 0x00, 0x01, 0x64]));
    }
}

#[test]
fn forbidden_what_sr_sends_the_origins_core_at_open() {
    let mut g = gate(KINGSTON, 0x16E6);
    let mut messages: Vec<Vec<u8>> = vec![
        vec![0x15],
        vec![0x13, 0x10, 0x00, 0x32],
        vec![0x13, 0x20, 0x00, 0x32],
        vec![0x13, 0x30, 0x00, 0x20],
        vec![0x14, 0x01],
        vec![0x95, 0x00, 0x00, 0x01, 0x01],
        vec![0x20, 0x01],
        vec![0x94, 0x01, 0x00, 0x05],
    ];
    messages.extend((0x01..=0x0D).map(|n| vec![0xB0, 0x01, n, 0x3C]));
    for m in &messages {
        refused(&mut g, &output(m));
    }
}

#[test]
fn forbidden_what_sr_sends_the_haste_wireless_at_open() {
    for (vid, pid) in [(HP, 0x048E), (HP, 0x028E)] {
        let mut g = gate(vid, pid);
        refused(&mut g, &output(&[0x57, 0x12, 0x01]));
        // The reads SR sends with it: Candela sends this mouse none.
        for read in [0x46, 0x50, 0x51] {
            refused(&mut g, &variant_d::read(read));
        }
        // What Candela sends passes.
        allowed(&mut g, &variant_d::zone(0x20, rgb(1, 2, 3), false));
    }
}

const DART_IDS: [(u16, u16); 4] = [
    (KINGSTON, 0x16E2),
    (HP, 0x088E),
    (KINGSTON, 0x16E1),
    (HP, 0x068E),
];

#[test]
fn forbidden_dart_save() {
    for (vid, pid) in DART_IDS {
        let mut g = gate(vid, pid);
        refused(&mut g, &output(&[0xDE, 0xFF]));
        refused(&mut g, &output(&[0xDE]));
    }
}

#[test]
fn forbidden_dart_read_stored_lighting() {
    for (vid, pid) in DART_IDS {
        let mut g = gate(vid, pid);
        refused(&mut g, &output(&[0x52]));
        refused(&mut g, &variant_d::read(0x52));
    }
}

#[test]
fn forbidden_dart_settings() {
    for (vid, pid) in DART_IDS {
        let mut g = gate(vid, pid);
        for setting in [0xD0, 0xD1, 0xD3, 0xD4, 0xD5, 0xD6] {
            refused(&mut g, &output(&[setting]));
            refused(&mut g, &output(&[setting, 0x00, 0x00, 0x01, 0x01]));
        }
    }
}

#[test]
fn the_dart_takes_only_the_steady_zone_colour_and_the_reads() {
    for (vid, pid) in DART_IDS {
        let mut g = gate(vid, pid);
        // The second form of 0951:1729, and the effects other than steady.
        refused(
            &mut g,
            &output(&[0xD8, 0x00, 0x00, 0x06, 1, 2, 3, 4, 5, 6, 0x64]),
        );
        for effect in [0x10, 0x12, 0x20, 0x30] {
            refused(
                &mut g,
                &output(&[0xD2, 0x10, effect, 0x08, 1, 2, 3, 1, 2, 3, 0x64]),
            );
        }
        // What Candela sends passes.
        allowed(&mut g, &variant_d::zone(0x10, rgb(1, 2, 3), true));
        // Not the Haste Wireless's form.
        refused(&mut g, &variant_d::zone(0x10, rgb(1, 2, 3), false));
        allowed(&mut g, &variant_d::read(0x51));
    }
}

#[test]
fn forbidden_0951_1729_is_never_opened() {
    assert!(models::admit(KINGSTON, 0x1729).is_err());
    let mut g = Gate::new(KINGSTON, 0x1729, &models::PULSEFIRE_DART, Lengths::DEFAULT);
    refused(
        &mut g,
        &output(&[0xD8, 0x00, 0x00, 0x06, 1, 2, 3, 4, 5, 6, 0x64]),
    );
    refused(&mut g, &variant_d::zone(0x10, rgb(1, 2, 3), true));
}

/// Section 11's last row (firmware updates and the bootloader, which no source
/// describes) and its first paragraph: per variant, nothing but the messages of
/// section 6 gets through.
#[test]
fn only_section_6_messages_pass() {
    for id in IDS {
        let mut g = gate(id.vid, id.pid);
        match id.product.variant {
            Variant::F(_) => {
                for b in (0..=255u8).filter(|&b| b != 0x04 && b != 0x81) {
                    refused(&mut g, &feature(&[b]));
                }
                for b in (0..=255u8).filter(|&b| b != 0xF2) {
                    refused(&mut g, &feature(&[0x04, b]));
                }
                // The start message as an output report, or with a report id.
                g.reset();
                let start = variant_f::start(&stream(id.product));
                refused(
                    &mut g,
                    &Report {
                        pipe: Pipe::Output,
                        bytes: start.bytes.clone(),
                    },
                );
                let mut numbered_start = start.bytes.clone();
                numbered_start[0] = 0x01;
                refused(
                    &mut g,
                    &Report {
                        pipe: Pipe::Feature,
                        bytes: numbered_start,
                    },
                );
            }
            Variant::R(_) => {
                for a in 0..=255u8 {
                    for b in [0x00, 0x01, 0x02, 0x03, 0x04, 0xFF] {
                        if matches!((a, b), (0x10, 0x01) | (0x44, 0x01) | (0x44, 0x02)) {
                            continue;
                        }
                        refused(&mut g, &numbered(&[a, b]));
                    }
                }
                let start = variant_r::start(
                    &match id.product.variant {
                        Variant::R(a) => a,
                        _ => unreachable!(),
                    },
                    &Lengths::DEFAULT,
                );
                refused(
                    &mut g,
                    &Report {
                        pipe: Pipe::Feature,
                        bytes: start.bytes,
                    },
                );
            }
            Variant::P(_) => {
                for b in 0..=255u8 {
                    for c in [0x00, 0x01, 0x02, 0x03, 0x04, 0x05] {
                        let ours = matches!(
                            (id.product.variant, b, c),
                            (Variant::P(Planes::Keys { .. }), 0x16, 0x01..=0x03)
                                | (Variant::P(Planes::Keys { extra: true }), 0x16, 0x04)
                                | (Variant::P(Planes::Ring), 0x14, 0x00)
                                | (Variant::P(Planes::Colour { .. }), 0x0A, _)
                        );
                        if !ours {
                            refused(&mut g, &report7(&[0x07, b, c, 0xA0]));
                        }
                    }
                }
                for id_byte in (0..=255u8).filter(|&b| b != 0x07) {
                    refused(&mut g, &report7(&[id_byte, 0x16, 0x01, 0xA0]));
                }
            }
            Variant::D(_) => {
                for b in (0..=255u8).filter(|b| ![0xD2, 0x46, 0x50, 0x51].contains(b)) {
                    refused(&mut g, &output(&[b]));
                }
                refused(&mut g, &feature(&[0x51]));
            }
            Variant::C => {
                for b in (0..=255u8).filter(|&b| b != 0x10 && b != 0xA2) {
                    refused(&mut g, &output(&[b]));
                }
                refused(&mut g, &output(&[0x10, 0x01]));
                refused(&mut g, &output(&[0xA2, 0x07, 0x00, 0x3C]));
                refused(&mut g, &output(&[0xA2, 0x06, 0x00, 0x18]));
                refused(&mut g, &feature(&[0x10]));
            }
        }
    }
}

#[test]
fn every_message_candela_builds_passes() {
    for id in IDS {
        let mut g = gate(id.vid, id.pid);
        let colours = vec![rgb(0x12, 0x34, 0x56); 0x200];
        let product = id.product;
        let colours: Vec<Rgb> = if product.brightness_only {
            colours.iter().map(|&c| variant_f::brightness(c)).collect()
        } else {
            colours
        };
        let reports: Vec<Report> = match product.variant {
            Variant::F(s) => std::iter::once(variant_f::start(&s))
                .chain((0..s.messages).map(|n| variant_f::colours(&s, n, &colours)))
                .collect(),
            Variant::R(a) => std::iter::once(variant_r::identity(&Lengths::DEFAULT))
                .chain(std::iter::once(variant_r::start(&a, &Lengths::DEFAULT)))
                .chain((0..a.chunks).map(|i| variant_r::chunk(&a, i, &colours, &Lengths::DEFAULT)))
                .collect(),
            Variant::P(p) => variant_p::frame(&p, &colours),
            Variant::D(z) => {
                let mut r = variant_d::frame(&z, &colours);
                if z.battery {
                    r.push(variant_d::read(variant_d::BATTERY));
                }
                r
            }
            Variant::C => std::iter::once(variant_c::identity())
                .chain(variant_c::chunks(&variant_c::buffer(&colours)))
                .collect(),
        };
        for r in &reports {
            allowed(&mut g, r);
        }
    }
}

#[test]
fn variant_f_messages_go_in_order() {
    let mut g = gate(KINGSTON, 0x1734);
    let s = stream(&models::ALLOY_ORIGINS_60);
    let colours = vec![rgb(1, 2, 3); 80];
    // No colour message before the start message.
    refused(&mut g, &variant_f::colours(&s, 0, &colours));
    // A start message announcing another count.
    refused(
        &mut g,
        &feature(&message(&[(0, 0x04), (1, 0xF2), (8, 0x09)])),
    );
    allowed(&mut g, &variant_f::start(&s));
    for n in 0..5 {
        allowed(&mut g, &variant_f::colours(&s, n, &colours));
    }
    // One more than announced.
    refused(&mut g, &variant_f::colours(&s, 0, &colours));
    // Past the last slot (70) nothing but 00.
    allowed(&mut g, &variant_f::start(&s));
    for n in 0..4 {
        allowed(&mut g, &variant_f::colours(&s, n, &colours));
    }
    let mut past = variant_f::colours(&s, 4, &colours);
    past.bytes[1 + 4 * 7..1 + 4 * 8].copy_from_slice(&[0x81, 1, 2, 3]);
    refused(&mut g, &past);
}

#[test]
fn the_audio_devices_are_never_written() {
    let mic = feature(&[0x81, 0xF2, 0, 0, 0x81, 0xF2, 0, 0]);
    for (vid, pid, product) in [
        (HP, 0x07B4, &models::QUADCAST_2),
        (HP, 0x0D84, &models::QUADCAST_2_S),
        (KINGSTON, 0x171D, &models::QUADCAST_S),
    ] {
        let mut g = Gate::new(vid, pid, product, Lengths::DEFAULT);
        refused(&mut g, &variant_f::start(&stream(&models::QUADCAST_S)));
        refused(&mut g, &mic);
        refused(&mut g, &variant_r::identity(&Lengths::DEFAULT));
        refused(&mut g, &numbered(&[0x44, 0x01, 0x06, 0x00]));
        // Through a port: nothing reaches the device.
        let io = MockIo::new();
        let mut port = Port::new(io.clone(), Gate::new(vid, pid, product, Lengths::DEFAULT));
        assert!(matches!(
            port.send(&variant_r::identity(&Lengths::DEFAULT)),
            Err(DeviceError::Protocol(_))
        ));
        assert!(matches!(
            port.send(&variant_f::start(&stream(&models::QUADCAST_S))),
            Err(DeviceError::Protocol(_))
        ));
        assert!(io.sequence().is_empty());
    }
}

#[test]
fn a_port_refuses_another_products_messages() {
    // The QuadCast S's ids with the Origins' messages, and the reverse.
    let mut g = Gate::new(KINGSTON, 0x171F, &models::ALLOY_ORIGINS, Lengths::DEFAULT);
    refused(&mut g, &variant_f::start(&stream(&models::ALLOY_ORIGINS)));
    let mut g = Gate::new(KINGSTON, 0x16E5, &models::QUADCAST_S, Lengths::DEFAULT);
    refused(&mut g, &variant_f::start(&stream(&models::QUADCAST_S)));
    // A refused message never reaches the device.
    let io = MockIo::new();
    let mut port = Port::new(io.clone(), gate(KINGSTON, 0x171F));
    assert!(port.send(&feature(&[0x04, 0x53])).is_err());
    assert!(io.sequence().is_empty());
}

// --- Section 2: exact ids --------------------------------------------------------

#[test]
fn only_exact_ids_are_listed() {
    let mut seen = HashSet::new();
    for id in IDS {
        assert!(
            seen.insert((id.vid, id.pid)),
            "{:04x}:{:04x} twice",
            id.vid,
            id.pid
        );
        assert!(id.vid == HP || id.vid == KINGSTON);
    }
    assert_eq!(SUPPORTED.len(), IDS.len());
    for e in SUPPORTED {
        assert_eq!(e.driver, DRIVER);
        assert_eq!(e.vendor, "HyperX");
        assert!(e.experimental);
        let pid = e.pid.expect("an exact product id");
        assert!(models::admit(e.vid, pid).is_ok());
        assert!(!e.any_vendor());
    }
    // Every other product of the two vendor ids is refused.
    for vid in [HP, KINGSTON] {
        for pid in 0..=0xFFFFu16 {
            if models::find(vid, pid).is_none() {
                assert!(models::admit(vid, pid).is_err(), "{vid:04x}:{pid:04x}");
            }
        }
    }
    assert!(
        models::admit(0x1532, 0x16E5).is_err(),
        "the vendor id counts too"
    );
}

#[test]
fn never_opened_ids() {
    let never = [
        (HP, 0x02C8),
        (HP, 0x09C0),
        (HP, 0x0BC1),
        (HP, 0x06C1),
        (KINGSTON, 0x1729),
        (KINGSTON, 0x16C4),
        (KINGSTON, 0x1723),
        (KINGSTON, 0x171D),
        (HP, 0x0EB8),
        (HP, 0x01B9),
        (HP, 0x07B4),
        (HP, 0x0D84),
    ];
    assert_eq!(NEVER_OPEN.len(), never.len());
    for (vid, pid) in never {
        assert!(SUPPORTED.iter().all(|e| (e.vid, e.pid) != (vid, Some(pid))));
        assert!(models::find(vid, pid).is_none());
        let why = models::admit(vid, pid).unwrap_err();
        assert!(why.contains("never opens"), "{why}");
    }
}

#[test]
fn entries_name_section_2s_interfaces() {
    let linux = cfg!(target_os = "linux");
    for (id, e) in IDS.iter().zip(SUPPORTED) {
        assert_eq!((e.vid, e.pid), (id.vid, Some(id.pid)));
        match id.reach {
            Reach::Interface {
                number,
                page,
                usage,
            } => {
                assert_eq!(
                    (e.interface, e.usage_page, e.usage),
                    (Some(number), page, usage)
                );
            }
            Reach::Collection(page, usage) => {
                assert_eq!(
                    (e.interface, e.usage_page, e.usage),
                    (None, Some(page), Some(usage))
                );
            }
            // On Linux `open` picks the node (or the control link) itself.
            Reach::Microphone | Reach::VendorFirst { .. } if linux => {
                assert_eq!((e.interface, e.usage_page, e.usage), (None, None, None));
            }
            Reach::Microphone => assert_eq!(e.interface, Some(0)),
            Reach::VendorFirst { number, page, .. } => {
                assert_eq!((e.interface, e.usage_page), (Some(number), page));
            }
        }
    }
    // Spot checks against section 2's tables.
    let reach = |vid, pid| row(vid, pid).reach;
    assert_eq!(
        reach(HP, 0x02B5),
        Reach::Interface {
            number: 1,
            page: Some(0xFF13),
            usage: Some(0xFF00)
        }
    );
    assert_eq!(
        reach(KINGSTON, 0x16E2),
        Reach::Interface {
            number: 1,
            page: Some(0xFF13),
            usage: None
        }
    );
    assert_eq!(
        reach(KINGSTON, 0x16E1),
        Reach::Interface {
            number: 2,
            page: Some(0xFF00),
            usage: None
        }
    );
    assert_eq!(
        reach(HP, 0x0DA0),
        Reach::Interface {
            number: 2,
            page: Some(0xFF90),
            usage: Some(0xFF00)
        }
    );
    assert_eq!(
        reach(KINGSTON, 0x1705),
        Reach::Interface {
            number: 0,
            page: None,
            usage: None
        }
    );
}

// --- Section 9: layouts ------------------------------------------------------------

/// Section 9's LED counts.
#[test]
fn layouts_have_section_9s_leds() {
    let count = |board, abnt2| layout::lamps(board, abnt2).addresses.len();
    assert_eq!(count(Board::QuadCastS, false), 2);
    assert_eq!(count(Board::DuoCast, false), 2);
    assert_eq!(count(Board::QuadCast2, false), 2);
    assert_eq!(count(Board::Columns, false), 108);
    assert_eq!(count(Board::Origins, false), 107);
    assert_eq!(count(Board::Elite2, false), 106 + 4 + 18);
    assert_eq!(count(Board::Origins60, false), 65);
    assert_eq!(count(Board::Origins65, false), 69);
    assert_eq!(count(Board::OriginsCore, false), 89);
    assert_eq!(count(Board::OriginsCore, true), 90);
    // 76 slots, two of them (Yen and Ro) with another key's colour.
    assert_eq!(count(Board::Origins2_65, false), 74);
    assert_eq!(count(Board::Origins2Pro65, false), 74);
    assert_eq!(count(Board::Origins2_1800, false), 104);
    assert_eq!(count(Board::Rise75, false), 101);
    // 133 slots, five of them with another key's colour.
    assert_eq!(count(Board::Rise, false), 128);
    assert_eq!(count(Board::TenZones, false), 10);
    assert_eq!(count(Board::Saga, false), 5);
    assert_eq!(count(Board::FlatRing, false), 15);
    assert_eq!(count(Board::FlipRow, false), 13);
    assert_eq!(count(Board::EarCups, false), 4);
    assert_eq!(count(Board::EliteRgb, false), 106 + 18 + 4);
    assert_eq!(count(Board::FpsRgb, false), 106);
    assert_eq!(count(Board::Surge, false), 31 + 1);
    assert_eq!(count(Board::One("Logo"), false), 1);
    assert_eq!(count(Board::WheelAndLogo, false), 2);
    assert_eq!(count(Board::FuryUltra, false), 20);
    assert_eq!(count(Board::Corners, false), 2);
}

#[test]
fn every_product_fits_its_messages() {
    for id in IDS {
        let p = id.product;
        for abnt2 in [false, true] {
            let lamps = layout::lamps(p.board, abnt2);
            let total: usize = lamps.zones.iter().map(|z| z.led_count).sum();
            assert_eq!(total, lamps.addresses.len(), "{}", p.name);
            for z in &lamps.zones {
                assert!(
                    z.led_names.is_empty() || z.led_names.len() == z.led_count,
                    "{}: {}",
                    p.name,
                    z.name
                );
            }
            let mut unique = lamps.addresses.clone();
            unique.sort_unstable();
            unique.dedup();
            assert_eq!(
                unique.len(),
                lamps.addresses.len(),
                "{}: an address twice",
                p.name
            );
            for &a in &lamps.addresses {
                let fits = match p.variant {
                    Variant::F(s) => a < s.slots && a < 16 * u16::from(s.messages),
                    Variant::R(r) => a < r.slots && a < variant_r::PER_CHUNK * u16::from(r.chunks),
                    Variant::P(Planes::Keys { extra }) => {
                        PLANE_KEYS.iter().any(|&(o, _)| o == a)
                            || (extra && (layout::EXTRA..layout::EXTRA + 22).contains(&a))
                    }
                    Variant::P(Planes::Ring) => a < layout::SURGE_LOGO + 1,
                    Variant::P(Planes::Colour { two }) => a < 1 + u16::from(two),
                    Variant::D(z) => usize::from(a) < z.zones.len(),
                    Variant::C => a < 94 && ![44, 46, 47, 93].contains(&a),
                };
                assert!(fits, "{}: address {a} has no place in its messages", p.name);
            }
        }
    }
}

#[test]
fn keys_sit_in_cells_of_their_own() {
    for board in [
        Board::Origins,
        Board::Elite2,
        Board::Origins60,
        Board::Origins65,
        Board::OriginsCore,
        Board::Origins2_65,
        Board::Origins2Pro65,
        Board::Origins2_1800,
        Board::Rise75,
        Board::Rise,
        Board::EliteRgb,
        Board::FpsRgb,
    ] {
        let lamps = layout::lamps(board, true);
        let keys = &lamps.zones[0];
        assert_eq!(keys.name, "Keys");
        let mut cells = HashSet::new();
        for name in &keys.led_names {
            let cell = layout::cell(board, name)
                .unwrap_or_else(|| panic!("{board:?}: {name} has no cell"));
            assert!(cells.insert(cell), "{board:?}: {name} shares cell {cell:?}");
        }
        let ZoneLayout::Matrix { width, height, map } = &keys.layout else {
            panic!("{board:?}: keys as a matrix");
        };
        assert_eq!(map.len(), usize::from(*width) * usize::from(*height));
        let mut placed: Vec<u16> = map.iter().flatten().copied().collect();
        placed.sort_unstable();
        assert_eq!(
            placed,
            (0..keys.led_count as u16).collect::<Vec<_>>(),
            "{board:?}"
        );
    }
}

#[test]
fn origins_slots_follow_section_9_3() {
    let slots: Vec<(u16, &str)> = layout::origins_slots().collect();
    let name = |slot| slots.iter().find(|&&(s, _)| s == slot).map(|&(_, n)| n);
    assert_eq!(name(0), Some("Esc"));
    assert_eq!(name(12), Some("F1"));
    assert_eq!(name(65), Some("Fn"));
    assert_eq!(name(76), Some("/ (ABNT2)"));
    assert_eq!(name(77), Some("Menu"));
    assert_eq!(name(125), Some("KP Enter"));
    for none in [
        23, 29, 41, 47, 59, 70, 71, 87, 88, 93, 99, 100, 102, 108, 113, 114, 120, 123, 124,
    ] {
        assert_eq!(name(none), None, "slot {none} has no LED");
    }
    assert!(slots.iter().all(|&(s, _)| s < 126));
}

#[test]
fn elite_2_differs_from_the_origins_where_section_9_4_says() {
    let lamps = layout::lamps(Board::Elite2, false);
    let at = |slot: u16| {
        let i = lamps.addresses.iter().position(|&a| a == slot)?;
        Some(names_of(&lamps)[i].clone())
    };
    assert_eq!(at(59).as_deref(), Some("Menu"));
    assert_eq!(at(76), None);
    assert_eq!(at(77), None);
    assert_eq!(at(114).as_deref(), Some("Mute"));
    assert_eq!(at(120).as_deref(), Some("Previous track"));
    assert_eq!(at(123).as_deref(), Some("Play/Pause"));
    assert_eq!(at(124).as_deref(), Some("Next track"));
    assert_eq!(at(126).as_deref(), Some("Light bar 1"));
    assert_eq!(at(143).as_deref(), Some("Light bar 18"));
}

fn names_of(lamps: &layout::Lamps) -> Vec<String> {
    lamps
        .zones
        .iter()
        .flat_map(|z| {
            (0..z.led_count).map(move |i| {
                z.led_names
                    .get(i)
                    .cloned()
                    .unwrap_or_else(|| format!("{} {i}", z.name))
            })
        })
        .collect()
}

#[test]
fn quadcast_2_s_columns_zigzag() {
    let lamps = layout::lamps(Board::Columns, false);
    assert_eq!(lamps.addresses, (0..108).collect::<Vec<u16>>());
    let ZoneLayout::Matrix { width, height, map } = &lamps.zones[0].layout else {
        panic!("a matrix");
    };
    assert_eq!((*width, *height), (12, 9));
    let at = |row: usize, col: usize| map[row * 12 + col];
    // Column 0: LED 0 at the bottom, rising; column 1: LED 9 at the top.
    assert_eq!(at(8, 0), Some(0));
    assert_eq!(at(0, 0), Some(8));
    assert_eq!(at(0, 1), Some(9));
    assert_eq!(at(8, 1), Some(17));
    assert_eq!(at(8, 11), Some(107));
}

#[test]
fn origins_core_leds() {
    let ansi = layout::lamps(Board::OriginsCore, false);
    let abnt2 = layout::lamps(Board::OriginsCore, true);
    assert!(!ansi.addresses.contains(&83));
    assert!(abnt2.addresses.contains(&83));
    for unused in [44, 46, 47, 93] {
        assert!(!abnt2.addresses.contains(&unused));
    }
    // Section 4.6's buffer: twelve LEDs to a 48-byte group.
    assert_eq!(variant_c::green_at(0), 0);
    assert_eq!(variant_c::green_at(5), 5);
    assert_eq!(variant_c::green_at(6), 8);
    assert_eq!(variant_c::green_at(12), 48);
    assert_eq!(variant_c::green_at(92), 346);
    let mut cells = HashSet::new();
    for c in 0..94u16 {
        let g = variant_c::green_at(c);
        for at in [g, g + 16, g + 32] {
            assert!(at < variant_c::BUFFER);
            assert!(cells.insert(at), "LED {c} shares byte {at}");
        }
    }
}

#[test]
fn rise_75_side_bars_and_gaps() {
    let lamps = layout::lamps(Board::Rise75, false);
    let names: Vec<&str> = lamps.zones.iter().map(|z| z.name.as_str()).collect();
    assert_eq!(names, ["Keys", "Left side bar", "Right side bar"]);
    let left: Vec<u16> = (0..7).map(|i| 89 + 2 * i).collect();
    let right: Vec<u16> = (0..7).map(|i| 90 + 2 * i).collect();
    assert_eq!(lamps.addresses[87..94], left[..]);
    assert_eq!(lamps.addresses[94..101], right[..]);
}

/// Section 16.3: every slot of these boards is a key of its own or shows
/// another's colour, none twice, and the marks the maps give.
#[test]
fn the_boards_of_section_16_use_every_slot() {
    for (product, spots) in [
        (
            &models::ORIGINS_2_65,
            &[(28, "\\"), (64, "Muhenkan"), (68, "Henkan"), (74, "Kana")][..],
        ),
        (
            &models::ORIGINS_2_PRO_65,
            &[
                (14, "Backspace"),
                (30, "Home"),
                (47, "\\ (ISO)"),
                (75, "Right"),
            ],
        ),
        (
            &models::ORIGINS_2_1800,
            &[
                (13, "F12"),
                (17, "PgDn"),
                (70, "KP +"),
                (85, "Up"),
                (105, "KP Enter"),
            ],
        ),
        (
            &models::ALLOY_RISE_75,
            &[
                (57, "#"),
                (61, "\\ (ISO)"),
                (78, "Muhenkan"),
                (82, "Henkan"),
                (83, "Kana"),
            ],
        ),
        (
            &models::ALLOY_RISE,
            &[
                (17, "Play/Pause"),
                (61, "KP +"),
                (97, "KP Enter"),
                (109, "Menu"),
                (115, "KP ."),
            ],
        ),
    ] {
        let Variant::R(a) = product.variant else {
            unreachable!()
        };
        let lamps = layout::lamps(product.board, false);
        let mut slots: Vec<u16> = lamps.addresses.clone();
        slots.extend(lamps.follow.iter().map(|&(s, _)| s));
        slots.sort_unstable();
        assert_eq!(slots, (0..a.slots).collect::<Vec<_>>(), "{}", product.name);
        let names = names_of(&lamps);
        for &(slot, name) in spots {
            let i = lamps.addresses.iter().position(|&s| s == slot).unwrap();
            assert_eq!(names[i], name, "{} slot {slot}", product.name);
        }
        for &(_, from) in &lamps.follow {
            assert!(lamps.addresses.contains(&from));
        }
    }
    let rise = layout::lamps(Board::Rise, false);
    let bar = |z: usize| {
        let before: usize = rise.zones[..z].iter().map(|z| z.led_count).sum();
        rise.addresses[before..before + 7].to_vec()
    };
    assert_eq!(bar(1), [116, 118, 120, 122, 124, 126, 128]);
    assert_eq!(bar(2), [117, 119, 121, 123, 125, 127, 129]);
}

/// Every product of section 16.2: its frame is the start message with its chunk
/// count and its chunks (section 4.3), each triplet at its slot, and no more.
#[test]
fn section_16_2_frames() {
    for (pid, count, chunks) in [
        (0x0AC2, 106, 6),
        (0x08C5, 76, 4),
        (0x0CC2, 76, 4),
        (0x08C2, 10, 1),
        (0x0FA0, 133, 7),
        (0x0BB8, 1, 1),
        (0x0AB8, 1, 1),
        (0x0ABD, 1, 1),
        (0x0CBD, 1, 1),
        (0x0EBE, 5, 1),
        (0x04BF, 1, 1),
        (0x06BF, 1, 1),
        (0x0F97, 1, 1),
        (0x0299, 1, 1),
        (0x01C8, 15, 1),
        (0x0BC0, 13, 1),
        (0x0AC1, 4, 1),
        (0x0CC1, 4, 1),
    ] {
        let io = MockIo::new();
        io.push_reply(identity(HP, pid, count));
        let mut d = device(HP, pid, &io);
        assert_eq!(io.writes(), vec![dump(G14)], "{pid:04x}");
        io.clear();
        acks(&io, chunks);
        let colours: Vec<Rgb> = (0..d.total_leds())
            .map(|i| rgb(i as u8 + 1, 0x40, 0x80))
            .collect();
        d.write_frame(&colours).unwrap();
        let sent = io.writes();
        assert_eq!(sent.len(), 1 + usize::from(chunks), "{pid:04x}");
        assert_eq!(sent[0], padded(vec![0x44, 0x01, chunks, 0x00], 64));
        let mut slots = Vec::new();
        for (i, chunk) in sent[1..].iter().enumerate() {
            assert_eq!(chunk[..4], [0x44, 0x02, i as u8, 0x00]);
            assert_eq!(chunk.len(), 64);
            slots.extend(chunk[4..].chunks(3).map(<[u8]>::to_vec));
        }
        // Every slot lit, nothing after the last.
        let count = usize::from(count);
        assert!(slots[..count].iter().all(|s| s[1] == 0x40), "{pid:04x}");
        assert!(slots[count..].iter().all(|s| *s == [0, 0, 0]), "{pid:04x}");
        for (i, &a) in d.addresses.iter().enumerate() {
            assert_eq!(slots[usize::from(a)][0], i as u8 + 1, "{pid:04x} slot {a}");
        }
        for &(a, from) in &d.follow {
            assert_eq!(slots[usize::from(a)], slots[usize::from(from)]);
        }
    }
}

/// Section 16.1 of `hyperx-headsets.md`: `44 01 01 00`, then `44 02 00 00` and
/// four triplets, lower before upper, the left cup first; never `44 03` or
/// `44 04`; the headset's own id is taken as its receiver's answer.
#[test]
fn the_cloud_flight_2s_lights() {
    for (receiver, says) in [(0x0AC1, 0x0AC1), (0x0AC1, 0x0BC1), (0x0CC1, 0x06C1)] {
        let io = MockIo::new();
        io.push_reply(identity(HP, says, 4));
        let mut d = device(HP, receiver, &io);
        assert_eq!(d.info().kind, DeviceKind::Headset);
        io.clear();
        acks(&io, 1);
        let f = frame(
            &d,
            &[
                ("Left lower", rgb(1, 2, 3)),
                ("Left upper", rgb(4, 5, 6)),
                ("Right lower", rgb(7, 8, 9)),
                ("Right upper", rgb(10, 11, 12)),
            ],
        );
        d.write_frame(&f).unwrap();
        let mut colours = vec![0x44, 0x02, 0x00, 0x00];
        colours.extend(1..=12);
        assert_eq!(
            io.writes(),
            vec![
                padded(vec![0x44, 0x01, 0x01, 0x00], 64),
                padded(colours, 64)
            ]
        );
        assert!(d.capabilities().notes.iter().any(|n| n == NOTE_HEADSET));
        io.clear();
        d.stop().unwrap();
        assert!(io.writes().is_empty());
        for part in [0x03, 0x04] {
            refused(&mut gate(HP, receiver), &numbered(&[0x44, part, 0x01]));
        }
    }
    // Switched off: no colour goes out, and it is asked every 3 seconds.
    let io = MockIo::new();
    let mut d = device(HP, 0x0AC1, &io);
    d.write_frame(&[rgb(1, 1, 1); 4]).unwrap();
    assert!(io.writes().iter().all(|w| w[0] == 0x10));
}

/// Section 16.3 c: an Origins 2 65 that reports 74 LEDs is driven too, its last
/// two slots left 00; another count isn't.
#[test]
fn an_origins_2_65_with_74_leds_is_taken() {
    let io = MockIo::new();
    io.push_reply(identity(HP, 0x0CC2, 74));
    let mut d = device(HP, 0x0CC2, &io);
    io.clear();
    acks(&io, 4);
    let n = d.total_leds();
    d.write_frame(&vec![rgb(1, 2, 3); n]).unwrap();
    let last = io.writes().pop().unwrap();
    // Chunk 3 holds slots 60 to 79; 13 is slot 73.
    assert_eq!(last[4 + 3 * 13..7 + 3 * 13], [1, 2, 3]);
    assert!(last[4 + 3 * 14..].iter().all(|&b| b == 0));
    for count in [73, 75, 77] {
        let io = MockIo::new();
        io.push_reply(identity(HP, 0x0CC2, count));
        assert!(open_on(HP, 0x0CC2, &io, &manual_clock()).is_err());
    }
}

#[test]
fn plane_offsets_and_extra_block_are_their_own() {
    assert_eq!(PLANE_KEYS.len(), 106);
    let mut offsets = HashSet::new();
    for &(o, name) in PLANE_KEYS {
        assert!((0x08..=0x95).contains(&o), "{name} at {o:02X}");
        assert!(offsets.insert(o), "{o:02X} twice");
    }
    let mut extra = HashSet::new();
    for offsets in EXTRA_BLOCK {
        for o in offsets {
            assert!((0x08..0xA8).contains(&o));
            assert!(extra.insert(o), "{o:02X} twice in the extra block");
        }
    }
    assert_eq!(EXTRA_BLOCK[0], [0x08, 0x29, 0x39]);
    assert_eq!(EXTRA_BLOCK[21], [0x12, 0x22, 0x32]);
}

#[test]
fn surge_leaves_slot_0_dark() {
    let lamps = layout::lamps(Board::Surge, false);
    assert!(!lamps.addresses.contains(&0));
    assert_eq!(lamps.addresses.first(), Some(&1));
    assert_eq!(lamps.addresses.last(), Some(&layout::SURGE_LOGO));
}

// --- Sections 7.4 and 8: timing -------------------------------------------------------

#[test]
fn resend_and_limits_follow_sections_7_4_and_8() {
    let ms = Duration::from_millis;
    let expect: &[(&Product, Option<Duration>)] = &[
        (&models::QUADCAST_S, Some(ms(55))),
        (&models::DUOCAST, Some(ms(55))),
        (&models::QUADCAST_2, Some(ms(55))),
        (&models::QUADCAST_2_S, Some(ms(1000))),
        (&models::ALLOY_ELITE_RGB, Some(ms(50))),
        (&models::ALLOY_FPS_RGB, Some(ms(50))),
        (&models::ALLOY_ELITE_2, Some(ms(1000))),
        (&models::ALLOY_ORIGINS, Some(ms(50))),
        (&models::ALLOY_ORIGINS_60, Some(ms(50))),
        (&models::ALLOY_ORIGINS_65, Some(ms(50))),
        (&models::ALLOY_ORIGINS_CORE, Some(ms(50))),
        (&models::ORIGINS_2_65, Some(ms(50))),
        (&models::ALLOY_RISE_75, Some(ms(50))),
        (&models::ORIGINS_2_PRO_65, Some(ms(50))),
        (&models::ORIGINS_2_1800, Some(ms(50))),
        (&models::EVE_1800, Some(ms(50))),
        (&models::ALLOY_RISE, Some(ms(50))),
        (&models::HASTE_2_S, Some(ms(50))),
        (&models::HASTE_2_PRO, Some(ms(50))),
        (&models::SAGA, Some(ms(50))),
        (&models::SAGA_PRO, Some(ms(50))),
        (&models::SOLOCAST_2_PRO, Some(ms(1000))),
        (&models::FLIPCAST, Some(ms(1000))),
        (&models::CLOUD_FLIGHT_2, Some(ms(50))),
        (&models::PULSEFIRE_SURGE, Some(ms(50))),
        (&models::PULSEFIRE_FPS_PRO, Some(ms(50))),
        (&models::PULSEFIRE_CORE, Some(ms(50))),
        (&models::PULSEFIRE_RAID, Some(ms(1000))),
        (&models::PULSEFIRE_DART, None),
        (&models::PULSEFIRE_HASTE, Some(ms(50))),
        (&models::HASTE_WIRELESS, None),
        (&models::HASTE_2, Some(ms(50))),
        (&models::HASTE_2_MINI, Some(ms(50))),
        (&models::HASTE_2_CORE, Some(ms(50))),
        (&models::FURY_ULTRA, Some(ms(50))),
        (&models::PULSEFIRE_MAT, Some(ms(50))),
        (&models::PULSEFIRE_MAT_RGB, Some(ms(50))),
    ];
    for &(p, resend) in expect {
        assert_eq!(p.resend, resend, "{}", p.name);
        // The keepalive runs at least as often as the frame must go out again.
        if let Some(resend) = resend {
            assert!(p.tick.is_some_and(|t| t <= resend), "{}", p.name);
        }
        assert!(p.keeps_colour == resend.is_none(), "{}", p.name);
    }
    for id in IDS {
        assert!(
            expect.iter().any(|(p, _)| p.name == id.product.name),
            "{} has no row",
            id.product.name
        );
    }
    // Section 8: the microphones a frame every 55 ms, the QuadCast 2 S at most
    // about 30 a second, variant R 20 a second.
    for p in [&models::QUADCAST_S, &models::DUOCAST, &models::QUADCAST_2] {
        assert!(1.0 / p.max_fps >= 0.055);
    }
    const { assert!(models::QUADCAST_2_S.max_fps <= 30.0) };
    for p in [
        &models::ORIGINS_2_65,
        &models::ALLOY_RISE_75,
        &models::HASTE_2,
        &models::HASTE_2_MINI,
        &models::HASTE_2_CORE,
    ] {
        assert!(p.max_fps <= 20.0, "{}", p.name);
    }
    // Acknowledgements: 250 ms for mice, 600 ms otherwise; pauses of section 7.3.
    assert_eq!(Timing::REAL.ack_mouse, ms(250));
    assert_eq!(Timing::REAL.ack_other, ms(600));
    assert_eq!(Timing::REAL.elite_gap, ms(5));
    assert_eq!(Timing::REAL.plane_gap, ms(10));
    assert!((ms(1)..=ms(2)).contains(&Timing::REAL.zone_gap));
    assert_eq!(Timing::REAL.probe, ms(3000));
    assert_eq!(Timing::REAL.pause, ms(5000));
    assert_eq!(FAILURE_WINDOW, ms(10_000));
    assert_eq!((FAILURES_DRAIN, FAILURES_PAUSE), (5, 10));
}

#[test]
fn the_service_calls_the_keepalive_at_the_products_tick() {
    let io = MockIo::new();
    let d = device(KINGSTON, 0x171F, &io);
    // The service calls it at half the keepalive it is given.
    assert_eq!(d.capabilities().keepalive_ms, Some(110));
    let d = device(KINGSTON, 0x1711, &io);
    assert_eq!(d.capabilities().keepalive_ms, Some(2000));
    let d = device(HP, 0x048E, &io);
    assert_eq!(d.capabilities().keepalive_ms, None);
    assert!(d.capabilities().notes.iter().any(|n| n == NOTE_KEEPS));
    assert_eq!(d.resend().every, None);
}

#[test]
fn frames_go_out_again_when_due() {
    let io = MockIo::new();
    let clock = manual_clock();
    let (mut d, _) = open_on(KINGSTON, 0x171F, &io, &clock).unwrap();
    d.keepalive().unwrap();
    assert!(io.features().is_empty(), "nothing before the first frame");
    d.write_frame(&[rgb(1, 2, 3), rgb(4, 5, 6)]).unwrap();
    io.clear();
    advance(&clock, Duration::from_millis(54));
    d.keepalive().unwrap();
    assert!(io.features().is_empty());
    advance(&clock, Duration::from_millis(1));
    d.keepalive().unwrap();
    assert_eq!(io.features().len(), 2);
    assert_eq!(io.features()[1][1..9], [0x81, 1, 2, 3, 0x81, 4, 5, 6]);

    // The Elite 2: a second.
    let io = MockIo::new();
    let (mut d, _) = open_on(KINGSTON, 0x1711, &io, &clock).unwrap();
    d.write_frame(&vec![rgb(1, 1, 1); d.total_leds()]).unwrap();
    io.clear();
    advance(&clock, Duration::from_millis(999));
    d.keepalive().unwrap();
    assert!(io.features().is_empty());
    advance(&clock, Duration::from_millis(1));
    d.keepalive().unwrap();
    assert_eq!(io.features().len(), 10);
}

#[test]
fn a_wireless_mouse_hears_an_unchanged_frame_less_often() {
    let io = MockIo::new();
    let clock = manual_clock();
    io.push_reply(identity(HP, 0x0D97, 1));
    let (mut d, _) = open_on(HP, 0x0D97, &io, &clock).unwrap();
    let frame = |d: &mut HyperX<MockIo>, c| {
        acks(&io, 1);
        d.write_frame(&[c]).unwrap();
        io.replies.lock().unwrap().clear();
        !io.writes().is_empty()
    };
    let sent_in = |d: &mut HyperX<MockIo>, millis: u64| {
        let mut n = 0;
        for _ in 0..millis / 50 {
            io.clear();
            advance(&clock, Duration::from_millis(50));
            acks(&io, 1);
            d.keepalive().unwrap();
            io.replies.lock().unwrap().clear();
            n += usize::from(!io.writes().is_empty());
        }
        n
    };
    assert!(frame(&mut d, rgb(1, 2, 3)));
    assert!(sent_in(&mut d, 4_900) > 90, "as before while it changes");
    sent_in(&mut d, 1_000);
    assert_eq!(sent_in(&mut d, 10_000), 10, "once a second when it stands still");
    io.clear();
    assert!(frame(&mut d, rgb(3, 2, 1)));
    assert!(sent_in(&mut d, 1_000) > 15);
}

#[test]
fn a_late_acknowledgement_is_not_the_next_frames() {
    let io = MockIo::new();
    io.push_reply(identity(HP, 0x02B5, 108));
    let mut d = device(HP, 0x02B5, &io);
    *io.late.lock().unwrap() = vec![ack([0x44, 0x01], 0), ack([0x44, 0x02], 0)];
    // Nothing answers this frame itself.
    assert!(matches!(d.write_frame(&vec![rgb(1, 2, 3); 108]), Err(DeviceError::Timeout)));
}

#[test]
fn an_unchanged_frame_waits_for_its_resend_time() {
    // The QuadCast 2 S's keepalive looks every 250 ms, but an unchanged frame goes
    // out again only after a second (section 7.4), however often it is offered.
    let io = MockIo::new();
    io.push_reply(identity(HP, 0x02B5, 108));
    let clock = manual_clock();
    let (mut d, _) = open_on(HP, 0x02B5, &io, &clock).unwrap();
    let f = vec![rgb(1, 2, 3); 108];
    io.clear();
    acks(&io, 6);
    d.write_frame(&f).unwrap();
    assert_eq!(io.writes().len(), 7);
    io.clear();
    advance(&clock, Duration::from_millis(250));
    d.write_frame(&f).unwrap();
    d.keepalive().unwrap();
    advance(&clock, Duration::from_millis(749));
    d.write_frame(&f).unwrap();
    assert!(io.writes().is_empty());
    advance(&clock, Duration::from_millis(1));
    acks(&io, 6);
    d.write_frame(&f).unwrap();
    assert_eq!(io.writes().len(), 7);
    // A new frame, or the service's own resend, goes out at once.
    io.clear();
    acks(&io, 6);
    d.write_frame(&vec![rgb(4, 5, 6); 108]).unwrap();
    assert_eq!(io.writes().len(), 7);
    io.clear();
    d.forget_shown();
    acks(&io, 6);
    d.write_frame(&vec![rgb(4, 5, 6); 108]).unwrap();
    assert_eq!(io.writes().len(), 7);
}

// --- Section 7: sequences ------------------------------------------------------------

#[test]
fn start_and_stop_send_nothing() {
    for (vid, pid, setup) in [
        (KINGSTON, 0x171F, None),
        (HP, 0x02B5, Some(identity(HP, 0x02B5, 108))),
        (KINGSTON, 0x16BE, None),
        (KINGSTON, 0x16E2, None),
        (KINGSTON, 0x16E6, Some(core_identity(variant_c::ANSI))),
        (KINGSTON, 0x1741, None),
    ] {
        let io = MockIo::new();
        if let Some(reply) = setup {
            io.push_reply(reply);
        }
        let mut d = device(vid, pid, &io);
        io.clear();
        d.start().unwrap();
        assert!(io.sequence().is_empty(), "{}: start", d.info().name);
        if let Variant::R(a) = row(vid, pid).product.variant {
            acks(&io, a.chunks);
        }
        d.write_frame(&vec![rgb(9, 9, 9); d.total_leds()]).unwrap();
        assert!(!io.sequence().is_empty());
        io.clear();
        // Section 7.5: no release command, no black.
        d.stop().unwrap();
        assert!(io.sequence().is_empty(), "{}: stop", d.info().name);
    }
}

#[test]
fn a_frame_of_the_wrong_size_is_refused() {
    let io = MockIo::new();
    let mut d = device(KINGSTON, 0x171F, &io);
    assert!(d.write_frame(&[Rgb::BLACK; 3]).is_err());
    assert!(io.sequence().is_empty());
}

#[test]
fn identity_is_checked_before_any_colour() {
    // A QuadCast 2 S reporting another LED count, product or vendor isn't driven.
    for reply in [
        identity(HP, 0x02B5, 107),
        identity(HP, 0x02A1, 108),
        identity(KINGSTON, 0x02B5, 108),
    ] {
        let io = MockIo::new();
        io.push_reply(reply);
        let err = open_on(HP, 0x02B5, &io, &manual_clock()).err().unwrap();
        assert!(err.contains("doesn't drive it"), "{err}");
        assert_eq!(io.writes(), vec![dump(G14)]);
    }
    // No reply: a keyboard or microphone isn't driven either.
    for (pid, setup) in [(0x02B5, 108), (0x02A1, 103), (0x0CC2, 76), (0x0FA0, 133)] {
        let io = MockIo::new();
        let err = open_on(HP, pid, &io, &manual_clock()).err().unwrap();
        assert!(err.contains("didn't answer"), "{err}");
        assert_eq!(io.writes().len(), 1);
        // With the right reply it opens.
        let io = MockIo::new();
        io.push_reply(identity(HP, pid, setup));
        assert!(open_on(HP, pid, &io, &manual_clock()).is_ok());
    }
    // Haste 2 Core: one LED.
    let io = MockIo::new();
    io.push_reply(identity(HP, 0x0AB5, 2));
    assert!(open_on(HP, 0x0AB5, &io, &manual_clock()).is_err());
}

#[test]
fn replies_skip_fb_reports_and_acknowledgements() {
    let io = MockIo::new();
    io.push_reply(fb());
    io.push_reply(ack([0x10, 0x01], 0));
    io.push_reply(padded(vec![0x41, 0x02, 0x50], 64));
    io.push_reply(identity(HP, 0x02A1, 103));
    let mut d = device(HP, 0x02A1, &io);
    io.clear();
    io.push_reply(fb());
    io.push_reply(ack([0x44, 0x01], 0));
    for _ in 0..6 {
        io.push_reply(fb());
        io.push_reply(ack([0x10, 0x01], 0));
        io.push_reply(ack([0x44, 0x02], 0));
    }
    d.write_frame(&vec![rgb(1, 2, 3); d.total_leds()]).unwrap();
    assert_eq!(io.writes().len(), 7);
}

#[test]
fn a_refused_frame_stops_and_goes_out_whole_later() {
    let io = MockIo::new();
    io.push_reply(identity(HP, 0x02B5, 108));
    let mut d = device(HP, 0x02B5, &io);
    io.clear();
    io.push_reply(ack([0x44, 0x01], 0));
    io.push_reply(ack([0x44, 0x02], 0x05));
    let f = vec![rgb(1, 2, 3); 108];
    assert!(matches!(d.write_frame(&f), Err(DeviceError::Protocol(_))));
    // The start message and chunk 0; nothing after the refusal.
    assert_eq!(io.writes().len(), 2);
    io.clear();
    acks(&io, 6);
    d.write_frame(&f).unwrap();
    let sent = io.writes();
    assert_eq!(sent.len(), 7);
    assert_eq!(sent[0], dump(G10));
}

#[test]
fn unacknowledged_frames_back_off() {
    let io = MockIo::new();
    io.push_reply(identity(HP, 0x02A1, 103));
    let clock = manual_clock();
    let (mut d, _) = open_on(HP, 0x02A1, &io, &clock).unwrap();
    let f = vec![rgb(1, 2, 3); d.total_leds()];
    io.clear();
    for _ in 0..10 {
        assert!(matches!(d.write_frame(&f), Err(DeviceError::Timeout)));
    }
    // Ten failures within 10 s: frames pause for 5 s (section 5).
    assert_eq!(io.writes().len(), 10);
    io.clear();
    d.write_frame(&f).unwrap();
    assert!(io.writes().is_empty());
    advance(&clock, Duration::from_secs(5));
    acks(&io, 6);
    d.write_frame(&f).unwrap();
    assert_eq!(io.writes().len(), 7);
}

#[test]
fn a_sleeping_mouse_is_asked_every_few_seconds() {
    let io = MockIo::new();
    let clock = manual_clock();
    // No identity reply at open: it sleeps (section 7.6).
    let (mut d, _) = open_on(HP, 0x0D97, &io, &clock).unwrap();
    assert_eq!(io.writes(), vec![dump(G14)]);
    assert!(d.capabilities().notes.iter().any(|n| n == NOTE_SLEEP));
    io.clear();
    // The first frame asks again, and sends no colour before the identity.
    d.write_frame(&[rgb(1, 2, 3)]).unwrap();
    assert_eq!(io.writes(), vec![dump(G14)]);
    io.clear();
    d.write_frame(&[rgb(1, 2, 3)]).unwrap();
    d.keepalive().unwrap();
    advance(&clock, Duration::from_millis(2999));
    d.keepalive().unwrap();
    assert!(io.writes().is_empty());
    // Three seconds on it answers: the identity, then the frame.
    advance(&clock, Duration::from_millis(1));
    io.push_reply(identity(HP, 0x0D97, 1));
    acks(&io, 1);
    d.keepalive().unwrap();
    let sent = io.writes();
    assert_eq!(sent.len(), 3);
    assert_eq!(sent[0], dump(G14));
    assert_eq!(sent[1][..4], [0x44, 0x01, 0x01, 0x00]);
    assert_eq!(sent[2][..7], [0x44, 0x02, 0x00, 0x00, 1, 2, 3]);
    // Awake: frames go out at once.
    io.clear();
    acks(&io, 1);
    d.write_frame(&[rgb(4, 5, 6)]).unwrap();
    assert_eq!(io.writes().len(), 2);
    // It stops answering: asleep again, without an error.
    io.clear();
    d.write_frame(&[rgb(7, 8, 9)]).unwrap();
    assert_eq!(io.writes().len(), 1);
    io.clear();
    d.write_frame(&[rgb(7, 8, 9)]).unwrap();
    assert!(io.writes().is_empty());
    advance(&clock, Duration::from_secs(3));
    acks(&io, 1);
    d.write_frame(&[rgb(7, 8, 9)]).unwrap();
    assert_eq!(io.writes().len(), 2, "no identity needed once known");
}

#[test]
fn a_mouse_that_wakes_with_another_identity_is_refused_for_good() {
    let io = MockIo::new();
    let clock = manual_clock();
    let (mut d, _) = open_on(HP, 0x0D97, &io, &clock).unwrap();
    io.clear();
    // It wakes with a LED count that isn't the Haste 2 Wireless's: no colour.
    io.push_reply(identity(HP, 0x0D97, 2));
    assert!(matches!(
        d.write_frame(&[rgb(1, 2, 3)]),
        Err(DeviceError::Unsupported(_))
    ));
    assert_eq!(io.writes(), vec![dump(G14)]);
    // Nothing more goes out, not even another identity request.
    io.clear();
    advance(&clock, Duration::from_secs(10));
    io.push_reply(identity(HP, 0x0D97, 1));
    assert!(d.write_frame(&[rgb(1, 2, 3)]).is_err());
    assert!(d.keepalive().is_err());
    assert!(io.writes().is_empty());
}

#[test]
fn a_receiver_may_report_another_id_of_its_mouse() {
    let io = MockIo::new();
    io.push_reply(identity(HP, 0x0B97, 1));
    assert!(open_on(HP, 0x0D97, &io, &manual_clock()).is_ok());
    let io = MockIo::new();
    io.push_reply(identity(HP, 0x0DA0, 1));
    assert!(open_on(HP, 0x0D97, &io, &manual_clock()).is_err());
}

#[test]
fn origins_core_layouts() {
    let io = MockIo::new();
    io.push_reply(core_identity(variant_c::ABNT2));
    let mut d = device(KINGSTON, 0x16E6, &io);
    assert_eq!(d.total_leds(), 90);
    io.clear();
    let f = frame(&d, &[("/ (ABNT2)", rgb(0x10, 0x20, 0x30))]);
    d.write_frame(&f).unwrap();
    let g = variant_c::green_at(83);
    let byte = |at: usize| io.writes()[at / 60][1 + 4 + at % 60];
    assert_eq!((byte(g), byte(g + 16), byte(g + 32)), (0x20, 0x10, 0x30));

    // Another layout byte: lit as a US board, with a note.
    let io = MockIo::new();
    io.push_reply(core_identity(0x21));
    let (d, notes) = open_on(KINGSTON, 0x16E6, &io, &manual_clock()).unwrap();
    assert_eq!(d.total_leds(), 89);
    assert!(notes.iter().any(|n| n.contains("21")), "{notes:?}");

    // Other reports before the reply are skipped; no reply: not driven.
    let io = MockIo::new();
    io.push_reply(vec![0u8; 64]);
    io.push_reply(core_identity(variant_c::ANSI));
    assert!(open_on(HP, 0x098F, &io, &manual_clock()).is_ok());
    let io = MockIo::new();
    let err = open_on(HP, 0x098F, &io, &manual_clock()).err().unwrap();
    assert!(err.contains("didn't answer"), "{err}");
    assert_eq!(io.writes(), vec![dump(G22)]);
}

#[test]
fn the_dart_keeps_its_colour_reads_its_battery_and_wakes() {
    let io = MockIo::new();
    io.push_reply(padded(vec![0x51, 0x00, 0x00, 0x03, 0x57, 0x01], 64));
    let clock = manual_clock();
    let (mut d, _) = open_on(KINGSTON, 0x16E1, &io, &clock).unwrap();
    assert_eq!(
        d.battery(),
        Some(Battery {
            percent: 0x57,
            charging: true
        })
    );
    io.clear();
    let f = vec![rgb(1, 2, 3), rgb(1, 2, 3)];
    d.write_frame(&f).unwrap();
    assert_eq!(io.writes().len(), 1);
    // Unchanged: not sent again, as it keeps the colour.
    io.clear();
    d.write_frame(&f).unwrap();
    d.keepalive().unwrap();
    assert!(io.writes().is_empty());
    // The service asks for it again once: it goes out.
    d.forget_shown();
    d.write_frame(&f).unwrap();
    assert_eq!(io.writes().len(), 1);
    // It wakes: the colours go out again.
    io.clear();
    io.push_reply(padded(vec![0xFF, 0x03, 0x01, 0x00, 0x00, 0x00], 64));
    io.push_reply(padded(vec![0xFF, 0x03, 0x01, 0x00, 0x01, 0x00], 64));
    d.keepalive().unwrap();
    assert_eq!(
        io.writes(),
        vec![variant_d::zone(0x20, rgb(1, 2, 3), true).bytes]
    );
    // Every minute a battery read; its reply is picked up next time.
    io.clear();
    advance(&clock, Duration::from_secs(60));
    d.keepalive().unwrap();
    assert_eq!(io.writes(), vec![output(&[0x51]).bytes]);
    io.push_reply(padded(vec![0x51, 0x00, 0x00, 0x03, 0x20, 0x00], 64));
    d.keepalive().unwrap();
    assert_eq!(
        d.battery(),
        Some(Battery {
            percent: 0x20,
            charging: false
        })
    );
    assert!(d.capabilities().notes.iter().any(|n| n == NOTE_KEEPS));
}

#[test]
fn the_darts_level_is_gone_while_it_sleeps_or_is_off() {
    let io = MockIo::new();
    io.push_reply(padded(vec![0x51, 0x00, 0x00, 0x03, 0x14, 0x00], 64));
    let clock = manual_clock();
    let (mut d, _) = open_on(KINGSTON, 0x16E1, &io, &clock).unwrap();
    d.write_frame(&[rgb(1, 2, 3), rgb(1, 2, 3)]).unwrap();
    assert_eq!(d.battery().map(|b| b.percent), Some(20), "level read");
    // Switched off: a read goes unanswered, and the next one finds that.
    advance(&clock, Duration::from_secs(60));
    d.keepalive().unwrap();
    assert_eq!(d.battery().map(|b| b.percent), Some(20), "one read may still be on its way");
    advance(&clock, Duration::from_secs(60));
    d.keepalive().unwrap();
    assert_eq!(d.battery(), None, "device gone, no level");
    // Back: its reply brings the level again; going to sleep takes it away.
    io.push_reply(padded(vec![0x51, 0x00, 0x00, 0x03, 0x13, 0x00], 64));
    d.keepalive().unwrap();
    assert_eq!(d.battery().map(|b| b.percent), Some(19));
    io.push_reply(padded(vec![0xFF, 0x03, 0x01, 0x00, 0x00, 0x00], 64));
    d.keepalive().unwrap();
    assert_eq!(d.battery(), None, "asleep");
}

#[test]
fn battery_and_event_replies() {
    assert_eq!(
        variant_d::battery_reply(&[0x51, 0x00, 0x00, 0x03, 0x64, 0x00]),
        Some(Battery {
            percent: 100,
            charging: false
        })
    );
    assert_eq!(
        variant_d::battery_reply(&[0x51, 0x00, 0x00, 0x03, 0x65, 0x00]),
        None
    );
    assert_eq!(
        variant_d::battery_reply(&[0x50, 0x00, 0x00, 0x1D, 0x10, 0x00]),
        None
    );
    assert_eq!(
        variant_d::event(&[0xFF, 0x03, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00]),
        Some(variant_d::Event::Sleeps)
    );
    assert_eq!(
        variant_d::event(&[0xFF, 0x03, 0x01, 0x01, 0x01, 0x00, 0x04, 0x00]),
        Some(variant_d::Event::Wakes)
    );
    assert_eq!(variant_d::event(&[0xFF, 0x01, 0, 0, 1, 0, 0, 0]), None);
}

#[test]
fn a_muted_microphone_goes_dark() {
    let io = MockIo::new();
    let audio = Audio::default();
    let clock = manual_clock();
    let mute = mute::Mute::new(Box::new(audio.clone()));
    let (mut d, _) = open_with(HP, 0x09AF, &io, &clock, Some(mute)).unwrap();
    assert!(d.capabilities().notes.iter().any(|n| n == NOTE_MUTE));
    let white = [rgb(0xFF, 0xFF, 0xFF); 2];
    d.write_frame(&white).unwrap();
    assert_eq!(io.features()[1][1..9], [0x81, 0xF2, 0, 0, 0x81, 0xF2, 0, 0]);
    // Muted: the keepalive sees it and the lights go dark at once.
    io.clear();
    audio.push(dump(G27));
    d.keepalive().unwrap();
    assert_eq!(io.features().len(), 2);
    assert_eq!(io.features()[1][1..9], [0x81, 0, 0, 0, 0x81, 0, 0, 0]);
    // They stay dark while muted, whatever the colours.
    io.clear();
    d.write_frame(&[rgb(0xFF, 0, 0); 2]).unwrap();
    assert_eq!(io.features()[1][1..9], [0x81, 0, 0, 0, 0x81, 0, 0, 0]);
    // Unmuted: the colours come back.
    io.clear();
    let mut unmuted = dump(G27);
    unmuted[2] = 0;
    audio.push(unmuted);
    d.keepalive().unwrap();
    assert_eq!(io.features()[1][1..9], [0x81, 0xF2, 0, 0, 0x81, 0xF2, 0, 0]);
}

#[test]
fn a_muted_quadcast_2_s_goes_dark() {
    let io = MockIo::new();
    io.push_reply(identity(HP, 0x02B5, 108));
    let audio = Audio::default();
    let mute = mute::Mute::new(Box::new(audio.clone()));
    let (mut d, _) = open_with(HP, 0x02B5, &io, &manual_clock(), Some(mute)).unwrap();
    io.clear();
    audio.push(dump(G27));
    acks(&io, 6);
    d.write_frame(&vec![rgb(0x10, 0x20, 0x30); 108]).unwrap();
    let sent = io.writes();
    assert_eq!(sent.len(), 7);
    assert!(
        sent[1..]
            .iter()
            .all(|chunk| chunk[4..].iter().all(|&b| b == 0))
    );
}

#[test]
fn a_failing_mute_reader_is_dropped() {
    struct Gone;
    impl mute::InputOnly for Gone {
        fn read_timeout(&mut self, _buf: &mut [u8], _timeout_ms: i32) -> DeviceResult<usize> {
            Err(DeviceError::Disconnected)
        }
    }
    let mut m = mute::Mute::new(Box::new(Gone));
    assert!(!m.look());
    assert!(!m.muted());
    assert!(!m.look());
}

#[test]
fn no_mute_reader_says_so() {
    let io = MockIo::new();
    let d = device(HP, 0x09AF, &io);
    let notes = d.capabilities().notes;
    assert!(notes.iter().any(|n| n == NOTE_NO_MUTE));
    assert!(notes.iter().any(|n| n == NOTE_BRIGHTNESS));
    assert!(notes.iter().any(|n| n == NOTE_NGENUITY));
    let d = device(KINGSTON, 0x171F, &io);
    assert!(!d.capabilities().notes.iter().any(|n| n == NOTE_NO_MUTE));
}

// --- Opening: interfaces, LampArray, descriptors ---------------------------------------

fn node(interface: i32, usage_page: u16, usage: u16) -> Node {
    Node {
        interface,
        usage_page,
        usage,
    }
}

#[test]
fn a_device_with_a_lamparray_is_left_alone() {
    assert!(has_lamp_array(&[
        node(0, 0x0001, 0x0006),
        node(2, 0x0059, 0x0001)
    ]));
    assert!(!has_lamp_array(&[
        node(0, 0x0001, 0x0006),
        node(2, 0xFF13, 0xFF00)
    ]));
}

#[test]
fn linux_prefers_the_vendor_collection() {
    let elite_2 = row(KINGSTON, 0x1711).reach;
    let both = [node(0, 0x0001, 0x0006), node(3, 0xFF90, 0x0001)];
    assert_eq!(way(elite_2, &both, true, None), Ok(Way::Nodes(vec![1])));
    let no_vendor = [node(0, 0x0001, 0x0006), node(1, 0x000C, 0x0001)];
    assert_eq!(
        way(elite_2, &no_vendor, true, None),
        Ok(Way::Nodes(vec![0]))
    );
    // The Kingston Haste falls back to its mouse collection.
    let haste = row(KINGSTON, 0x1727).reach;
    let nodes = [node(0, 0x0001, 0x0001), node(0, 0x0001, 0x0002)];
    assert_eq!(way(haste, &nodes, true, None), Ok(Way::Nodes(vec![1])));
    // The Kingston mat falls back to interface 0.
    let mat = row(KINGSTON, 0x1741).reach;
    let nodes = [node(0, 0x000C, 0x0001), node(1, 0x0001, 0x0002)];
    assert_eq!(way(mat, &nodes, true, None), Ok(Way::Nodes(vec![0])));
    // Windows: the vendor collection only.
    assert_eq!(way(elite_2, &both, false, None), Ok(Way::Nodes(vec![1])));
    assert!(way(elite_2, &no_vendor, false, None).is_err());
}

#[test]
fn microphones_use_control_transfers_without_an_interrupt_in_endpoint() {
    let mic = Reach::Microphone;
    let with0 = [node(0, 0xFF00, 0x0001), node(1, 0x000C, 0x0001)];
    let without0 = [node(1, 0x000C, 0x0001)];
    assert_eq!(way(mic, &with0, true, Some(false)), Ok(Way::Control));
    assert_eq!(way(mic, &without0, true, Some(false)), Ok(Way::Control));
    assert_eq!(way(mic, &with0, true, Some(true)), Ok(Way::Nodes(vec![0])));
    assert!(way(mic, &without0, true, Some(true)).is_err());
    assert_eq!(way(mic, &with0, true, None), Ok(Way::Nodes(vec![0])));
    assert_eq!(way(mic, &without0, true, None), Ok(Way::Control));
    // Windows: every collection of interface 0, told apart by its descriptor.
    let two = [
        node(0, 0xFF00, 0x0001),
        node(0, 0x000C, 0x0001),
        node(1, 0x0001, 0x0006),
    ];
    assert_eq!(way(mic, &two, false, None), Ok(Way::Nodes(vec![0, 1])));
    assert!(way(mic, &without0, false, None).is_err());
    // The endpoints, as sysfs writes them.
    assert!(usb::interrupt_in([
        ("Interrupt\n", "in\n"),
        ("Interrupt\n", "out\n")
    ]));
    assert!(!usb::interrupt_in([
        ("Interrupt\n", "out\n"),
        ("Bulk\n", "in\n")
    ]));
    assert!(!usb::interrupt_in([]));
}

#[test]
fn interfaces_with_a_collection_are_matched_on_it() {
    let qc2s = row(HP, 0x02B5).reach;
    let nodes = [
        node(0, 0x000C, 0x0001),
        node(1, 0xFF13, 0xFF01),
        node(1, 0xFF13, 0xFF00),
    ];
    assert_eq!(way(qc2s, &nodes, false, None), Ok(Way::Nodes(vec![2])));
    assert_eq!(way(qc2s, &nodes, true, None), Ok(Way::Nodes(vec![2])));
    // Section 16.2's products on any interface, never in update mode.
    let rise = row(HP, 0x0FA0).reach;
    let nodes = [
        node(0, 0x0001, 0x0006),
        node(4, 0xFF90, 0xFF01),
        node(4, 0xFF90, 0xFF00),
    ];
    assert_eq!(way(rise, &nodes, false, None), Ok(Way::Nodes(vec![2])));
    assert_eq!(way(rise, &nodes, true, None), Ok(Way::Nodes(vec![2])));
    assert!(way(rise, &[node(0, 0x000C, 0x0001)], false, None).is_err());
    let core = row(KINGSTON, 0x16E6).reach;
    let nodes = [
        node(2, 0x0001, 0x0006),
        node(2, 0xFF00, 0x0001),
        node(1, 0x0001, 0x0002),
    ];
    assert_eq!(way(core, &nodes, false, None), Ok(Way::Nodes(vec![0, 1])));
    assert_eq!(way(core, &nodes, true, None), Ok(Way::Nodes(vec![0])));
}

/// A report descriptor: vendor collection with output reports 0x44 and 0x10,
/// 63 bytes after the id each (64 in all).
const R_DESCRIPTOR: &[u8] = &[
    0x06, 0x13, 0xFF, // usage page FF13
    0x0A, 0x00, 0xFF, // usage FF00
    0xA1, 0x01, // collection (application)
    0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, // logical 0–255, 8 bits
    0x85, 0x44, 0x09, 0x01, 0x95, 0x3F, 0x91, 0x02, // report 44: 63 bytes out
    0x85, 0x10, 0x09, 0x02, 0x95, 0x3F, 0x91, 0x02, // report 10: 63 bytes out
    0x85, 0xFF, 0x09, 0x03, 0x95, 0x3F, 0x81, 0x02, // report FF: 63 bytes in
    0xC0,
];

/// A vendor collection with a 64-byte feature report without an id.
const F_DESCRIPTOR: &[u8] = &[
    0x06, 0x90, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, 0x40,
    0x09, 0x01, 0xB1, 0x02, 0xC0,
];

#[test]
fn descriptors_tell_the_collection_and_the_lengths() {
    let r = Declared::from_descriptor(R_DESCRIPTOR);
    assert!(r.known());
    assert!(r.declares(want(&models::ALLOY_RISE_75.variant)));
    assert!(!r.declares(want(&models::ALLOY_ORIGINS.variant)));
    assert_eq!(r.acked(), Lengths::DEFAULT);
    let f = Declared::from_descriptor(F_DESCRIPTOR);
    assert!(f.declares(want(&models::ALLOY_ORIGINS.variant)));
    assert!(!f.declares(want(&models::ALLOY_RISE_75.variant)));
    assert!(!f.declares(want(&models::ALLOY_ELITE_RGB.variant)));
    // 65-byte reports (OR's Origins 2 65): taken as declared.
    let mut long = R_DESCRIPTOR.to_vec();
    long[20] = 0x40;
    assert_eq!(Declared::from_descriptor(&long).acked().frame, 65);
    // Nothing readable: nothing known, the defaults.
    let none = Declared::from_descriptor(&[]);
    assert!(!none.known());
    assert_eq!(none.acked(), Lengths::DEFAULT);
    // The collection to drive among an interface's.
    let rise = want(&models::ALLOY_RISE_75.variant);
    assert_eq!(pick(rise, &[&f]), Some(0), "the only one");
    assert_eq!(pick(rise, &[&f, &r]), Some(1));
    assert_eq!(pick(rise, &[&f, &none, &r]), Some(2));
    assert_eq!(pick(rise, &[&f, &none]), Some(1));
    assert_eq!(pick(rise, &[&f, &f]), None);
}
