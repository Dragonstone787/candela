//! Tests of the SteelSeries driver: the golden packets of section 13 byte for
//! byte, the allow-list against sections 6 and 11, reply matching (section 5),
//! the layouts (section 9), the limits (section 8) and the sequences (section 7).

use super::*;
use crate::hid_util::MockIo;
use candela_core::ZoneLayout;
use models::{Audio, Form, LEFT_OUT, MODELS, NEVER_OPEN};
use protocol::{Kind as Rk, Lengths, Report};

// ---------------------------------------------------------------------------
// Section 13, as the description prints it.

const G1: &str = "
00: 00 05 00 FF 80 00 00 00 00 00 00 00 00 00 00 00
16: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
32: 00";
const G2: &str = "
00: 00 07 00 01 00 00 00 00 00 00 00 00 00 00 00 00
16: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
32: 00";
const G3: &str = "00: 00 08 02 00 FF 00 00 00 00 00";
const G4: &str = "
00: 00 5B 00 00 E8 03 00 00 00 00 00 00 00 00 00 00
16: 00 00 00 00 01 00 00 00 00 00 00 00 01 FF FF FF
32: FF FF FF 00 00 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
64: 00";
const G5: &str = "
00: 00 92 00 00 00 00 00 00 00 00 00 00 00 00 00 00
16–64: all 00";
const G5_REPLY: &str = "
00: 92 01 0F 00 1F 00 FF 00 00 00 FF 00 00 00 00 00
16–63: all 00";
const G6: &str = "
00: 00 05 00 02 00 00 00 00 02 E8 03 00 00 00 00 00
16: 00 00 00 00 00 00 00 00 00 01 00 00 00 00 01 00
32: 00 FF 00 00 FF 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
64: 00";
const G7: &str = "00: 00 05 00 00 FF 80 00 64";
const G8: &str = "00: 00 06 00 04 00 00 00 00";
const G9: &str = "
00: 00 21 02 00 00 00 00 FF 80 00 00 00 00 00 00 00
16–64: all 00";
const G10: &str = "
00: 00 61 01 02 FF 00 FF 00 00 00 00 00 00 00 00 00
16–63: all 00";
const G11: &str = "
00: 00 D2 00 00 00 00 00 00 00 00 00 00 00 00 00 00
16–63: all 00";
const G12: &str = "
00: 00 21 FF 03 FF 00 00 00 FF 00 00 FF 00 00 FF 00
16: 00 FF 00 00 FF 00 00 FF 00 00 FF 00 00 FF 00 00
32: 00 FF 00 00 00 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00";
const G13: &str = "
00: 00 62 01 00 FF FF 00 00 00 00 00 00 00 00 00 00
16: 00 00 00 00 00 FF";
const G14: &str = "00: 00 AA 01";
const G15: &str = "
00: 00 3A 03 29 FF 00 00 1A 00 FF 00 2C 00 00 FF 00
16–642: all 00";
const G16: &str = "
00: 00 40 03 29 FF 00 00 1A 00 FF 00 2C 00 00 FF 00
16–512: all 00";
const G17: &str = "
00: 00 61 03 29 FF 00 00 1A 00 FF 00 2C 00 00 FF 00
16–642: all 00";
const G18: &str = "
00: 00 4B 00 00 00 00 00 00 00 00 00 00 00 00 00 00
16–64: all 00";
const G19: &str = "
00: 00 3B 00 00 00 00 00 00 00 00 00 00 00 00 00 00
16–64: all 00";
const G20: &str = "
00: 00 90 00 00 00 00 00 00 00 00 00 00 00 00 00 00
16–64: all 00";
const G20_REPLY: &str = "
00: 90 58 58 58 58 31 2E 31 39 2E 37 00 00 00 00 00
16–63: all 00";
const G21: &str = "
00: 00 FF 00 00 00 00 00 00 00 00 00 00 00 00 00 00
16–64: all 00";
const G21_REPLY: &str = "
00: 36 34 37 33 39 58 58 58 58 58 58 58 58 58 58 58
16: 58 58 58 00 00 00 00 00 00 00 00 00 00 00 00 00
32: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00";
const G22: &str = "
00: 00 F5 00 00 00 00 00 00 00 00 00 00 00 00 00 00
16–64: all 00";
const G23: &str = "
00: 00 0B 00 FF 00 00 00 00 00 00 00 00 00 00 00 00
16: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
32: FF";
const G24: &str = "
00: 00 21 FF FF FF FF 00 00 00 00 00 00 00 00 00 00
16–64: all 00";
const G25: &str = "
00: 00 22 FF 00 00 00 00 00 00 00 00 00 00 00 00 00
16–64: all 00";
const G26_FIRST: &str = "
00: 00 00 00 00 01 00 85 00 00 00 00 00 00 00 00 00
16–512: all 00";
const G26_SECOND: &str = "
00: 00 00 00 00 03 01 00 FF 00 00 00 00 00 00 00 00
16–512: all 00";
const G26_THIRD: &str = "
00: 00 00 00 00 01 00 85 FF 00 00 00 00 00 00 00 00
16–512: all 00";
const G27: &str = "
00: 00 00 00 01 8E 01 03 06 16 00 00 00 00 00 00 00
16–335: all 00
336: 00 00 00 FF 00 00 00 00 00 00 00 00 00 00 00 00
352–512: all 00";
const G28: &str = "
00: 00 07 00 FF FF FF 08 FF 00 00 08 00 FF 00 08 00
16: 00 FF 08 00 00 00 08 00 00 00 00 00 00 00 00 00
32: 00";
const G29_BLOCK: &str = "
00: 00 0E 00 02 00 FF 00 00 FF 32 C8 00 00 00 01 00
16: 00 00 00 FF FF 32 C8 00 00 01 01 00 01 00 00 00
32–524: all 00";
const G29_APPLY: &str = "
00: 00 0D 00 00 00 00 00 00 00 00 00 00 00 00 00 00
16–64: all 00";
const G34: &str = "
00: 06 B0 00 00 00 00 00 00 00 00 00 00 00 00 00 00
16: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00";
const G35: &str = "
00: 01 B0 00 00 00 00 00 00 00 00 00 00 00 00 00 00
16–63: all 00";

/// A section 13 dump as bytes: "n: hex…" lines from offset n, "a–b: all 00"
/// runs of zeros.
pub(super) fn golden(dump: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for line in dump.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let (at, rest) = line.split_once(':').expect("an offset");
        if let Some((from, to)) = at.split_once(['–', '-']) {
            assert_eq!(out.len(), from.parse::<usize>().unwrap(), "{line}");
            assert_eq!(rest.trim(), "all 00", "{line}");
            out.resize(to.parse::<usize>().unwrap() + 1, 0);
        } else {
            assert_eq!(out.len(), at.parse::<usize>().unwrap(), "{line}");
            out.extend(
                rest.split_whitespace()
                    .map(|h| u8::from_str_radix(h, 16).unwrap()),
            );
        }
    }
    out
}

/// A short reply with these first bytes.
pub(super) fn reply(head: &[u8], len: usize) -> Vec<u8> {
    let mut v = head.to_vec();
    v.resize(len.max(head.len()), 0);
    v
}

const RED: Rgb = Rgb::new(0xFF, 0, 0);
const GREEN: Rgb = Rgb::new(0, 0xFF, 0);
const BLUE: Rgb = Rgb::new(0, 0, 0xFF);
const BLACK: Rgb = Rgb::BLACK;
const WHITE: Rgb = Rgb::WHITE;

// ---------------------------------------------------------------------------
// The bench.

/// Every permit a product can have: its own (a headset's with its settings
/// family), and for the five boards whose firmware decides, each generation it
/// may turn out to speak.
pub(super) fn possible(model: &Model) -> Vec<Permits> {
    let mut v = vec![Permits::of_model(model)];
    if let Line::PerKey(b) = model.line
        && b.k3_from_1_19_7
    {
        for generation in [b.generation, Gen::K3] {
            v.push(Permits {
                generation: Some(generation),
                ..Permits::of_model(model)
            });
        }
    }
    v
}

/// A mock device that checks every report against the product's allow-list
/// before recording it (a second check behind the port's), answers reads from
/// its queue or with a standing reply, and can make output writes fail.
#[derive(Clone)]
pub(super) struct Bench {
    io: MockIo,
    model: &'static Model,
    fail_writes: Arc<Mutex<bool>>,
    standing: Arc<Mutex<Option<Vec<u8>>>>,
    /// Replies that come only once a request has gone out: each output write
    /// queues the next one.
    held: Arc<Mutex<std::collections::VecDeque<Vec<u8>>>>,
}

impl Bench {
    fn check(&self, kind: Rk, data: &[u8]) {
        let report = Report {
            kind,
            bytes: data.to_vec(),
        };
        assert!(
            possible(self.model)
                .into_iter()
                .any(|p| protocol::allowed(&report, p).is_ok()),
            "{report} reached the {}",
            self.model.name
        );
    }
}

impl HidIo for Bench {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        self.check(Rk::Output, data);
        if *self.fail_writes.lock().unwrap() {
            return Err(DeviceError::Io("the pipe is broken".into()));
        }
        let n = self.io.write(data)?;
        if let Some(r) = self.held.lock().unwrap().pop_front() {
            self.io.push_reply(r);
        }
        Ok(n)
    }

    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        let queued = !self.io.replies.lock().unwrap().is_empty();
        match self.standing.lock().unwrap().as_ref() {
            Some(r) if !queued => {
                let n = r.len().min(buf.len());
                buf[..n].copy_from_slice(&r[..n]);
                Ok(n)
            }
            _ => self.io.read_timeout(buf, timeout_ms),
        }
    }

    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        self.check(Rk::Feature, data);
        self.io.send_feature_report(data)
    }

    fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        self.io.get_feature_report(buf)
    }
}

/// No pauses in tests; a headset opens at once.
pub(super) const QUICK: Timing = Timing {
    gap: Duration::ZERO,
    frame_gap: Duration::ZERO,
    wireless: Duration::ZERO,
    cabled: Duration::ZERO,
    retry: Duration::ZERO,
    headset_gap: Duration::ZERO,
    deadline: Duration::ZERO,
    settle: false,
};

/// A test bench with a manual clock.
pub(super) struct Rig {
    io: MockIo,
    fail_writes: Arc<Mutex<bool>>,
    standing: Arc<Mutex<Option<Vec<u8>>>>,
    held: Arc<Mutex<std::collections::VecDeque<Vec<u8>>>>,
    clock: Arc<Mutex<Instant>>,
}

pub(super) fn new_rig() -> Rig {
    Rig {
        io: MockIo::new(),
        fail_writes: Arc::new(Mutex::new(false)),
        standing: Arc::new(Mutex::new(None)),
        held: Arc::default(),
        clock: Arc::new(Mutex::new(Instant::now())),
    }
}

impl Rig {
    /// Queues an input report.
    pub(super) fn reply(&self, r: &[u8]) {
        self.io.push_reply(r.to_vec());
    }

    /// Queues the reply to the next request: it can't be read before that
    /// request goes out (a headset's look for pushed reports doesn't take it).
    pub(super) fn answer(&self, r: &[u8]) {
        self.held.lock().unwrap().push_back(r.to_vec());
    }

    /// Answers every read that nothing is queued for with `r`.
    pub(super) fn standing(&self, r: Option<&[u8]>) {
        *self.standing.lock().unwrap() = r.map(<[u8]>::to_vec);
    }

    pub(super) fn open(&self, pid: u16) -> DeviceResult<SteelSeries<Bench>> {
        self.open_with(pid, Lengths::default())
    }

    /// Opens `pid` as if its descriptor declared `lengths`.
    pub(super) fn open_with(&self, pid: u16, lengths: Lengths) -> DeviceResult<SteelSeries<Bench>> {
        self.connect(pid, lengths, None).map(|(d, _)| d)
    }

    /// Opens a headset with its push collection: `listener` answers its reads
    /// (and would check anything written to it, which nothing is).
    pub(super) fn open_listening(
        &self,
        pid: u16,
        listener: &MockIo,
    ) -> DeviceResult<SteelSeries<Bench>> {
        self.connect(pid, Lengths::default(), Some(listener.clone()))
            .map(|(d, _)| d)
    }

    /// Opens `pid`, with its open notes.
    pub(super) fn connect(
        &self,
        pid: u16,
        lengths: Lengths,
        listener: Option<MockIo>,
    ) -> DeviceResult<(SteelSeries<Bench>, Vec<String>)> {
        self.connect_timed(pid, lengths, listener, QUICK)
    }

    /// Opens `pid` with these pauses.
    pub(super) fn connect_timed(
        &self,
        pid: u16,
        lengths: Lengths,
        listener: Option<MockIo>,
        timing: Timing,
    ) -> DeviceResult<(SteelSeries<Bench>, Vec<String>)> {
        self.connect_with(pid, lengths, listener, timing, true)
    }

    /// Opens `pid` as a device rule opens another id as it: no settings.
    pub(super) fn connect_by_rule(
        &self,
        pid: u16,
        lengths: Lengths,
        listener: Option<MockIo>,
    ) -> DeviceResult<(SteelSeries<Bench>, Vec<String>)> {
        self.connect_with(pid, lengths, listener, QUICK, false)
    }

    fn connect_with(
        &self,
        pid: u16,
        lengths: Lengths,
        listener: Option<MockIo>,
        timing: Timing,
        settings: bool,
    ) -> DeviceResult<(SteelSeries<Bench>, Vec<String>)> {
        let model = models::find(pid).expect("a product this driver opens");
        let bench = |io: MockIo| Bench {
            io,
            model,
            fail_writes: self.fail_writes.clone(),
            standing: Arc::new(Mutex::new(None)),
            held: Arc::default(),
        };
        let port = Bench {
            standing: self.standing.clone(),
            held: self.held.clone(),
            ..bench(self.io.clone())
        };
        let meta = Meta {
            pid,
            id: format!("{DRIVER}:1038:{pid:04x}:test"),
            location: "test".into(),
            serial: None,
            settings,
        };
        let clock = Clock(Some(self.clock.clone()));
        SteelSeries::connect(
            Port::new(port, lengths),
            listener.map(bench),
            model,
            meta,
            timing,
            clock,
        )
    }

    /// Everything sent so far: (feature, bytes).
    pub(super) fn sent(&self) -> Vec<(bool, Vec<u8>)> {
        self.io.sequence()
    }

    pub(super) fn clear(&self) {
        self.io.clear();
    }

    /// Makes every output write fail, or work again.
    pub(super) fn fail_writes(&self, fail: bool) {
        *self.fail_writes.lock().unwrap() = fail;
    }

    pub(super) fn advance(&self, by: Duration) {
        *self.clock.lock().unwrap() += by;
    }
}

fn out(dump: &str) -> (bool, Vec<u8>) {
    (false, golden(dump))
}

fn feat(dump: &str) -> (bool, Vec<u8>) {
    (true, golden(dump))
}

/// An output report: `head` padded to `len`.
pub(super) fn out_bytes(head: &[u8], len: usize) -> (bool, Vec<u8>) {
    (false, reply(head, len))
}

pub(super) fn level(percent: u8, charging: bool) -> Option<Battery> {
    Some(Battery { percent, charging })
}

// ---------------------------------------------------------------------------
// Golden packets (section 13).

#[test]
fn golden_dumps_have_their_stated_lengths() {
    for (dump, len) in [
        (G1, 33),
        (G3, 10),
        (G4, 65),
        (G5, 65),
        (G6, 65),
        (G7, 8),
        (G9, 65),
        (G10, 64),
        (G11, 64),
        (G12, 64),
        (G13, 22),
        (G14, 3),
        (G15, 643),
        (G16, 513),
        (G17, 643),
        (G18, 65),
        (G26_FIRST, 513),
        (G27, 513),
        (G28, 33),
        (G29_BLOCK, 525),
        (G34, 31),
        (G35, 64),
    ] {
        assert_eq!(golden(dump).len(), len, "{dump}");
    }
}

#[test]
fn g1_g2_rival_110_steady_effect_then_colour() {
    let rig = new_rig();
    let mut d = rig.open(0x1729).unwrap();
    // Opening asks for the firmware (only logged).
    assert_eq!(rig.sent(), vec![out_bytes(&[0, 0x10, 0], 33)]);
    rig.clear();
    d.start().unwrap();
    assert_eq!(rig.sent(), vec![out(G2)]);
    rig.clear();
    d.write_frame(&[Rgb::new(0xFF, 0x80, 0x00)]).unwrap();
    assert_eq!(rig.sent(), vec![out(G1)]);
    // Nothing is sent to hand it back (section 7).
    rig.clear();
    d.stop().unwrap();
    assert!(rig.sent().is_empty());
}

#[test]
fn g3_rival_300_wheel_and_start() {
    let rig = new_rig();
    let mut d = rig.open(0x1710).unwrap();
    rig.clear();
    d.start().unwrap();
    assert_eq!(
        rig.sent(),
        vec![
            out("00: 00 07 01 01 00 00 00 00 00 00"),
            out("00: 00 07 02 01 00 00 00 00 00 00"),
        ]
    );
    d.write_frame(&[BLACK, BLACK]).unwrap();
    rig.clear();
    // Logo, wheel: only the wheel changed.
    d.write_frame(&[BLACK, GREEN]).unwrap();
    assert_eq!(rig.sent(), vec![out(G3)]);
}

#[test]
fn g4_g5_rival_310_reads_its_colours_and_puts_them_back() {
    let rig = new_rig();
    rig.reply(&[0x01, 0x05]); // the firmware's two bytes
    rig.reply(&golden(G5_REPLY));
    let mut d = rig.open(0x1720).unwrap();
    assert_eq!(rig.sent(), vec![out_bytes(&[0, 0x90, 0], 65), out(G5)]);
    rig.clear();
    d.start().unwrap();
    assert!(
        rig.sent().is_empty(),
        "the gradient with hold 01 is steady by itself"
    );
    d.write_frame(&[WHITE, BLACK]).unwrap();
    let sent = rig.sent();
    assert_eq!(sent[0], out(G4));
    assert_eq!(sent.len(), 2);
    rig.clear();
    d.stop().unwrap();
    // The logo red and the wheel green, as read at open (section 7).
    let mut logo = golden(G4);
    logo[29..35].copy_from_slice(&[0xFF, 0, 0, 0xFF, 0, 0]);
    let mut wheel = golden(G4);
    wheel[3] = 0x01;
    wheel[29..35].copy_from_slice(&[0, 0xFF, 0, 0, 0xFF, 0]);
    assert_eq!(rig.sent(), vec![(false, logo), (false, wheel)]);
}

#[test]
fn rival_310_after_a_crash_gets_its_own_colours_back() {
    let rig = new_rig();
    rig.reply(&[0x01, 0x05]);
    rig.reply(&golden(G5_REPLY));
    let mut d = rig.open(0x1720).unwrap();
    d.start().unwrap();
    d.write_frame(&[WHITE, WHITE]).unwrap();
    let kept = d.kept.clone();
    drop(d); // killed: the mouse still shows white
    let rig = new_rig();
    let mut d = rig.open(0x1720).unwrap();
    d.restore = Some([WHITE, WHITE]);
    d.kept = kept;
    d.start().unwrap();
    assert_eq!(d.restore, Some([RED, GREEN]));
    d.stop().unwrap();
    assert_eq!(d.kept.kept::<[Rgb; 2]>(&d.info.id), None);
}

#[test]
fn a_late_reply_doesnt_keep_a_sleeping_aerox_awake() {
    let rig = new_rig();
    rig.standing(Some(&[0xD2, 0x15]));
    let mut d = rig.open(0x1838).unwrap();
    d.start().unwrap();
    assert!(d.awake);
    assert!(d.capabilities().notes.iter().any(|n| n == NOTE_AEROX));
    // It falls asleep; what the queue still holds came for earlier messages.
    rig.standing(None);
    rig.reply(&[0x61, 0x01]);
    rig.reply(&[0x61, 0x01]);
    d.write_frame(&[WHITE; 3]).unwrap();
    assert!(!d.awake);
}

#[test]
fn rival_310_without_its_colours_keeps_the_last_ones() {
    let rig = new_rig();
    let mut d = rig.open(0x1720).unwrap();
    d.start().unwrap();
    d.write_frame(&[WHITE, WHITE]).unwrap();
    rig.clear();
    d.stop().unwrap();
    assert!(rig.sent().is_empty());
    assert!(d.capabilities().notes.iter().any(|n| n == NOTE_KEPT));
}

#[test]
fn rival_310_skips_a_reply_that_isnt_the_settings() {
    let rig = new_rig();
    rig.reply(&[0x01, 0x05]);
    rig.reply(&reply(&[0x90, 0x01, 0x05], 64)); // a stray report
    rig.reply(&golden(G5_REPLY));
    let d = rig.open(0x1720).unwrap();
    assert_eq!(d.restore, Some([RED, GREEN]));
}

#[test]
fn rival_310_colour_falls_back_to_a_feature_report() {
    let rig = new_rig();
    let mut d = rig.open(0x1720).unwrap();
    d.start().unwrap();
    *rig.fail_writes.lock().unwrap() = true;
    rig.clear();
    d.write_frame(&[WHITE, BLACK]).unwrap();
    // Each colour as a feature report with the same bytes (section 4, M3).
    let mut wheel = golden(G4);
    wheel[3] = 0x01;
    wheel[29..35].fill(0);
    assert_eq!(rig.sent(), vec![feat(G4), (true, wheel)]);
    // From then on without trying the output report first.
    *rig.fail_writes.lock().unwrap() = false;
    rig.clear();
    d.write_frame(&[BLACK, BLACK]).unwrap();
    assert!(rig.sent().iter().all(|(feature, _)| *feature));
}

#[test]
fn g6_rival_600_left_side_top_led() {
    let rig = new_rig();
    let mut d = rig.open(0x1724).unwrap();
    assert_eq!(rig.sent(), vec![out_bytes(&[0, 0x10], 65)]);
    d.start().unwrap();
    d.write_frame(&[BLACK; 8]).unwrap();
    assert_eq!(rig.sent().len(), 1 + 8);
    rig.clear();
    // Wheel, logo, left top, middle, bottom, right top, middle, bottom.
    let mut frame = [BLACK; 8];
    frame[2] = BLUE;
    d.write_frame(&frame).unwrap();
    assert_eq!(rig.sent(), vec![feat(G6)]);
}

#[test]
fn g7_g8_rival_3_one_message_when_all_four_match() {
    let rig = new_rig();
    let mut d = rig.open(0x1824).unwrap();
    rig.clear();
    d.start().unwrap();
    assert_eq!(rig.sent(), vec![out(G8)]);
    rig.clear();
    d.write_frame(&[Rgb::new(0xFF, 0x80, 0x00); 4]).unwrap();
    assert_eq!(rig.sent(), vec![out(G7)]);
    // Different colours: one message per LED that changed, LEDs 01–04.
    rig.clear();
    d.write_frame(&[RED, Rgb::new(0xFF, 0x80, 0), Rgb::new(0xFF, 0x80, 0), BLUE])
        .unwrap();
    assert_eq!(
        rig.sent(),
        vec![
            out("00: 00 05 00 01 FF 00 00 64"),
            out("00: 00 05 00 04 00 00 FF 64"),
        ]
    );
}

#[test]
fn g9_aerox_3_middle_zone() {
    let rig = new_rig();
    let mut d = rig.open(0x1836).unwrap();
    assert!(rig.sent().is_empty(), "no firmware read on M6");
    d.start().unwrap();
    assert!(rig.sent().is_empty());
    d.write_frame(&[BLACK; 3]).unwrap();
    rig.clear();
    d.write_frame(&[BLACK, Rgb::new(0, 0xFF, 0x80), BLACK])
        .unwrap();
    assert_eq!(rig.sent(), vec![out(G9)]);
    // Zone 3: mask 04, its colour at offsets 9–11.
    rig.clear();
    d.write_frame(&[BLACK, Rgb::new(0, 0xFF, 0x80), WHITE])
        .unwrap();
    assert_eq!(
        rig.sent(),
        vec![out_bytes(
            &[0, 0x21, 0x04, 0, 0, 0, 0, 0, 0, 0xFF, 0xFF, 0xFF],
            65
        )]
    );
}

#[test]
fn prime_mini_one_zone() {
    let rig = new_rig();
    let mut d = rig.open(0x184D).unwrap();
    d.start().unwrap();
    d.write_frame(&[RED]).unwrap();
    assert_eq!(rig.sent(), vec![out_bytes(&[0, 0x21, 0, 0xFF, 0, 0], 65)]);
}

#[test]
fn g10_g11_aerox_through_its_receiver() {
    let rig = new_rig();
    rig.reply(&[0xD2, 0x90]); // charging, level code 0x10
    let mut d = rig.open(0x1852).unwrap();
    let sent = rig.sent();
    assert_eq!(sent[0], out(G11));
    // Then the firmware, as a feature report.
    assert_eq!(sent[1], (true, reply(&[0, 0x90, 0], 64)));
    assert_eq!(d.battery(), level(75, true));
    d.start().unwrap();
    rig.standing(Some(&[0x61]));
    d.write_frame(&[BLACK; 3]).unwrap();
    rig.clear();
    d.write_frame(&[BLACK, BLACK, Rgb::new(0xFF, 0, 0xFF)])
        .unwrap();
    assert_eq!(rig.sent(), vec![out(G10)]);
}

#[test]
fn g11_battery_replies() {
    for (answer, battery, awake) in [
        ([0xD2, 0x90], level(75, true), true),
        ([0xD2, 0x15], level(100, false), true),
        ([0xD2, 0x00], None, false),
    ] {
        let rig = new_rig();
        rig.reply(&answer);
        let d = rig.open(0x1838).unwrap();
        assert_eq!(d.battery(), battery, "{answer:02X?}");
        assert_eq!(d.awake, awake, "{answer:02X?}");
    }
}

#[test]
fn aerox_on_the_cable_reads_92() {
    let rig = new_rig();
    rig.reply(&[0x92, 0x15]);
    let d = rig.open(0x183A).unwrap();
    assert_eq!(rig.sent()[0], out_bytes(&[0, 0x92], 64));
    assert_eq!(d.battery(), level(100, false));
}

#[test]
fn g13_prime_wheel() {
    let rig = new_rig();
    let mut d = rig.open(0x182E).unwrap();
    d.start().unwrap();
    d.write_frame(&[Rgb::new(0, 0xFF, 0xFF)]).unwrap();
    assert_eq!(rig.sent(), vec![out(G13)]);
}

#[test]
fn g14_rival_650_wireless_battery() {
    let rig = new_rig();
    rig.reply(&[0x5A, 0x00, 0x01]);
    let d = rig.open(0x172B).unwrap();
    assert_eq!(rig.sent(), vec![out(G14)]);
    assert_eq!(d.battery(), level(90, true));
    assert!(d.zones().is_empty());
}

#[test]
fn rival_3_wireless_runs_on_cells() {
    let rig = new_rig();
    rig.reply(&[0x01, 0x02]); // firmware
    rig.reply(&[0x5A, 0x00, 0x01]);
    let mut d = rig.open(0x1830).unwrap();
    assert_eq!(
        rig.sent(),
        vec![out_bytes(&[0, 0x90, 0], 3), out_bytes(&[0, 0xAA, 0x01], 3)]
    );
    // AAA cells: the charging byte means nothing.
    assert_eq!(d.battery(), level(90, false));
    rig.clear();
    d.start().unwrap();
    d.write_frame(&[GREEN]).unwrap();
    assert_eq!(rig.sent(), vec![out_bytes(&[0, 0x13, 0x01, 0, 0xFF, 0], 6)]);
}

#[test]
fn g15_g16_g17_frames() {
    let three = [(0x29, RED), (0x1A, GREEN), (0x2C, BLUE)];
    let pad = Lengths::default();
    for (generation, short, pid, dump) in [
        (Gen::K1, false, 0x1610, G15),
        (Gen::K2, true, 0x1634, G16),
        (Gen::K4, false, 0x1630, G17),
    ] {
        let report = pad.pad(&protocol::frame(generation, short, &three));
        assert_eq!(report.kind, Rk::Feature);
        assert_eq!(report.bytes, golden(dump), "{generation:?}");
        let permits = Permits {
            generation: Some(generation),
            ..Permits::of(models::find(pid).unwrap().line)
        };
        assert_eq!(protocol::allowed(&report, permits), Ok("frame"));
    }
}

#[test]
fn g15_apex_pro_frame_lists_every_key() {
    let rig = new_rig();
    let mut d = rig.open(0x1610).unwrap();
    assert_eq!(d.permits.generation, Some(Gen::K1));
    assert_eq!(d.total_leds(), 104);
    rig.clear();
    d.start().unwrap();
    assert!(rig.sent().is_empty(), "K1 has no start command");
    let colors: Vec<Rgb> = (0..104).map(|i| Rgb::new(i as u8, 0, 0)).collect();
    d.write_frame(&colors).unwrap();
    let sent = rig.sent();
    assert_eq!(sent.len(), 1);
    let (feature, b) = &sent[0];
    assert!(*feature);
    assert_eq!(b.len(), 643);
    assert_eq!(&b[..3], &[0x00, 0x3A, 104]);
    for (i, k) in d.keys.iter().enumerate() {
        assert_eq!(&b[3 + 4 * i..7 + 4 * i], &[k.usage, i as u8, 0, 0]);
    }
    assert!(b[3 + 4 * 104..].iter().all(|&x| x == 0));
}

#[test]
fn g18_g19_start_and_release() {
    let rig = new_rig();
    let mut d = rig.open(0x1630).unwrap();
    rig.clear();
    d.start().unwrap();
    assert_eq!(rig.sent(), vec![feat(G18)]);
    rig.clear();
    d.stop().unwrap();
    let mut release = golden(G19);
    release[1] = 0x41;
    assert_eq!(rig.sent(), vec![(false, release)]);

    let rig = new_rig();
    let mut d = rig.open(0x1612).unwrap();
    d.start().unwrap();
    rig.clear();
    d.stop().unwrap();
    assert_eq!(rig.sent(), vec![out(G19)]);
}

#[test]
fn g20_apex_9_tkl_from_firmware_1_19_7_speaks_k3() {
    let rig = new_rig();
    rig.reply(&golden(G20_REPLY));
    let mut d = rig.open(0x1634).unwrap();
    assert_eq!(rig.sent(), vec![out(G20)]);
    assert_eq!(d.permits.generation, Some(Gen::K3));
    assert_eq!(d.info().firmware.as_deref(), Some("1.19.7"));
    rig.clear();
    d.start().unwrap();
    assert_eq!(rig.sent(), vec![feat(G18)]);
    rig.clear();
    let n = d.total_leds();
    d.write_frame(&vec![WHITE; n]).unwrap();
    let (feature, b) = &rig.sent()[0];
    assert!(*feature);
    // The Apex 9 keeps its 513-byte frame in either generation.
    assert_eq!((b.len(), b[1], usize::from(b[2])), (513, 0x40, n));
}

#[test]
fn apex_9_tkl_before_firmware_1_19_7_speaks_k2() {
    let rig = new_rig();
    rig.reply(&reply(
        &[0x90, b'V', b'1', b'.', b'1', b'9', b'.', b'6'],
        64,
    ));
    let mut d = rig.open(0x1634).unwrap();
    assert_eq!(d.permits.generation, Some(Gen::K2));
    rig.clear();
    d.start().unwrap();
    assert!(rig.sent().is_empty());
    let n = d.total_leds();
    d.write_frame(&vec![WHITE; n]).unwrap();
    d.stop().unwrap();
    let sent = rig.sent();
    assert_eq!((sent[0].1.len(), sent[0].1[1]), (513, 0x40));
    assert_eq!(sent[1], out(G19));
}

#[test]
fn a_board_whose_firmware_doesnt_answer_stays_dark() {
    for pid in [0x1614, 0x1634, 0x1620, 0x1628, 0x161E] {
        let rig = new_rig();
        let Err(e) = rig.open(pid) else {
            panic!("{pid:04x} opened without knowing its generation");
        };
        assert!(e.to_string().contains("leaves it dark"), "{e}");
        // Only the firmware read went out: once, and once more after no reply.
        assert_eq!(rig.sent(), vec![out(G20), out(G20)], "{pid:04x}");
    }
}

#[test]
fn a_fixed_board_opens_without_its_firmware() {
    let rig = new_rig();
    let d = rig.open(0x1660).unwrap();
    assert_eq!(d.permits.generation, Some(Gen::K3));
    assert_eq!(d.info().firmware, None);
}

/// Section 16.2: from firmware 1.19.7 on the Apex Pro TKL (2023) is released with
/// 41, and 3B, a setting there, can't go out; before it the board speaks K2.
#[test]
fn apex_pro_tkl_2023_firmware_decides_its_release() {
    let (old, new) = (
        Message::output(&[0, 0x3B], 65),
        Message::output(&[0, 0x41], 65),
    );
    let pad = |m: &Message| Lengths::default().pad(m);
    let k3 = |text: &[u8], pid: u16| {
        let rig = new_rig();
        rig.reply(&reply(text, 64));
        let mut d = rig.open(pid).unwrap();
        assert_eq!(d.permits.generation, Some(Gen::K3), "{pid:04x}");
        d.start().unwrap();
        let n = d.total_leds();
        d.write_frame(&vec![WHITE; n]).unwrap();
        d.stop().unwrap();
        let sent = rig.sent();
        assert_eq!(sent[1], feat(G18));
        assert_eq!((sent[2].0, sent[2].1[1]), (true, 0x40));
        assert_eq!(sent[3], out_bytes(&[0, 0x41], 65));
        assert!(sent.iter().all(|(_, b)| b[1] != 0x3B), "{pid:04x}");
        assert!(protocol::allowed(&pad(&old), d.permits).is_err());
        assert!(d.port.send(&old, d.permits).is_err());
        assert_eq!(rig.sent().len(), sent.len());
        sent[2].1.len()
    };
    assert_eq!(k3(b"\x90X1.19.7", 0x1628), 643);
    assert_eq!(k3(b"\x90X1.20.1", 0x1628), 643);
    assert_eq!(k3(b"\x90X1.19.7", 0x161E), 513);
    // Chosen by id, whatever its firmware's number.
    assert_eq!(k3(b"\x90X1.19.6", 0x1648), 513);

    for pid in [0x1628, 0x161E] {
        let rig = new_rig();
        rig.reply(&reply(b"\x90X1.19.6", 64));
        let mut d = rig.open(pid).unwrap();
        assert_eq!(d.permits.generation, Some(Gen::K2));
        d.start().unwrap();
        d.stop().unwrap();
        assert_eq!(rig.sent(), vec![out(G20), out(G19)]);
        assert!(protocol::allowed(&pad(&new), d.permits).is_err());
    }
}

/// A vendor collection that declares one feature report of `data` bytes and
/// 64-byte output and input reports, as every per-key board does (section 16).
fn one_feature(data: u16) -> Lengths {
    let [lo, hi] = data.to_le_bytes();
    Lengths::from_descriptor(&[
        0x06, 0xC0, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95,
        0x40, 0x09, 0x01, 0x81, 0x02, 0x09, 0x01, 0x91, 0x02, 0x96, lo, hi, 0x09, 0x01, 0xB1, 0x02,
        0xC0,
    ])
}

/// Section 16.2's table: the start and the frame both go out at the board's one
/// feature length.
#[test]
fn boards_of_section_16_pad_every_feature_report_to_their_length() {
    for (pid, data, generation) in [
        (0x161E, 512, Gen::K3),
        (0x1620, 512, Gen::K3),
        (0x1634, 512, Gen::K3),
        (0x1648, 512, Gen::K3),
        (0x1624, 641, Gen::K4),
        (0x1626, 641, Gen::K4),
        (0x1630, 641, Gen::K4),
        (0x1632, 641, Gen::K4),
        (0x1646, 641, Gen::K4),
        (0x1610, 642, Gen::K1),
        (0x1612, 642, Gen::K1),
        (0x161C, 642, Gen::K1),
        (0x1640, 642, Gen::K1),
        (0x1650, 642, Gen::K1),
        (0x1652, 642, Gen::K1),
        (0x1628, 644, Gen::K3),
        (0x1642, 644, Gen::K3),
        (0x1660, 644, Gen::K3),
        (0x1662, 644, Gen::K3),
    ] {
        let rig = new_rig();
        rig.reply(&golden(G20_REPLY));
        let mut d = rig.open_with(pid, one_feature(data)).unwrap();
        assert_eq!(d.permits.generation, Some(generation), "{pid:04x}");
        d.start().unwrap();
        let n = d.total_leds();
        d.write_frame(&vec![RED; n]).unwrap();
        d.stop().unwrap();
        let sent = rig.sent();
        let features: Vec<_> = sent.iter().filter(|(f, _)| *f).collect();
        assert_eq!(features.len(), if generation == Gen::K1 { 1 } else { 2 });
        assert!(
            features
                .iter()
                .all(|(_, b)| b.len() == usize::from(data) + 1),
            "{pid:04x}"
        );
        let (_, frame) = features.last().unwrap();
        assert_eq!(frame[1], protocol::frame_command(generation), "{pid:04x}");
        let release = if generation == Gen::K1 { 0x3B } else { 0x41 };
        assert_eq!(*sent.last().unwrap(), out_bytes(&[0, release], 65));
    }
}

#[test]
fn g21_apex_pro_tkl_first_generation_reads_its_serial() {
    let rig = new_rig();
    rig.reply(&reply(b"\x90APXTKL1.18.2", 64));
    rig.reply(&golden(G21_REPLY));
    rig.reply(&reply(b"LC 2.0.1", 64));
    let d = rig.open(0x1614).unwrap();
    assert_eq!(d.permits.generation, Some(Gen::K1));
    assert_eq!(
        rig.sent(),
        vec![out(G20), out(G21), out_bytes(&[0, 0x90, 0x01], 65)]
    );
    // 64739: an Apex Pro TKL with the UK layout.
    assert_eq!(d.layout.map(|l| l.found), Some(Family::Iso));
    assert_eq!(d.total_leds(), 86);
}

#[test]
fn apex_pro_tkl_from_firmware_1_19_7_speaks_k3_and_reads_no_serial() {
    let rig = new_rig();
    rig.reply(&reply(b"\x901.19.7", 64));
    let d = rig.open(0x1614).unwrap();
    assert_eq!(d.permits.generation, Some(Gen::K3));
    assert_eq!(rig.sent(), vec![out(G20)]);
    assert_eq!(d.layout.map(|l| l.found), Some(Family::Ansi));
}

#[test]
fn g22_apex_pro_tkl_gen_3_reads_its_region() {
    let rig = new_rig();
    rig.reply(&reply(b"\x90X1.20.0", 64));
    rig.reply(&reply(&[0xF5, 0x00, 0x03], 64));
    let d = rig.open(0x1642).unwrap();
    assert_eq!(rig.sent(), vec![out(G20), out(G22)]);
    assert_eq!(d.layout.map(|l| l.found), Some(Family::Iso));
}

#[test]
fn regions_and_product_numbers() {
    for (code, number) in [
        (0x01, 64740),
        (0x03, 64741),
        (0x04, 64743),
        (0x06, 64744),
        (0x0A, 64742),
        (0x0D, 64745),
        (0x02, 64740),
        (0xFF, 64740),
    ] {
        assert_eq!(protocol::region_number(code), number);
    }
    let Line::PerKey(gen3) = models::find(0x1642).unwrap().line else {
        unreachable!()
    };
    assert_eq!(gen3.family_of(64745), Some(Family::Jis));
    assert_eq!(gen3.family_of(64742), Some(Family::Iso));
    let Line::PerKey(apex_7) = models::find(0x1612).unwrap().line else {
        unreachable!()
    };
    assert_eq!(apex_7.us_number(), 64636);
    assert_eq!(apex_7.family_of(64644), Some(Family::Iso)); // Turkish
    assert_eq!(apex_7.family_of(64772), Some(Family::Jis));
    assert_eq!(apex_7.family_of(64642), Some(Family::Ansi)); // Russian, as listed
    let Line::PerKey(tkl_2023) = models::find(0x1628).unwrap().line else {
        unreachable!()
    };
    // Listed twice by the source; its own list says US (section 9.3, †).
    assert_eq!(tkl_2023.family_of(64856), Some(Family::Ansi));
}

#[test]
fn an_unknown_product_number_means_the_us_layout() {
    let rig = new_rig();
    rig.reply(&reply(b"1.0.0", 64));
    rig.reply(&reply(b"99999XXXXXXXXXXXXXX", 64));
    let d = rig.open(0x1612).unwrap();
    assert_eq!(d.layout.map(|l| l.found), Some(Family::Ansi));
}

#[test]
fn g23_apex_3_ten_zones() {
    let rig = new_rig();
    let mut d = rig.open(0x161A).unwrap();
    assert!(rig.sent().is_empty());
    d.start().unwrap();
    let mut zones = [BLACK; 10];
    zones[0] = RED;
    zones[9] = BLUE;
    d.write_frame(&zones).unwrap();
    d.stop().unwrap();
    // Nothing at start or stop (section 7).
    assert_eq!(rig.sent(), vec![out(G23)]);
}

#[test]
fn g24_g25_apex_3_tkl() {
    let rig = new_rig();
    let mut d = rig.open(0x1622).unwrap();
    d.start().unwrap();
    let mut zones = [BLACK; 8];
    zones[0] = WHITE;
    d.write_frame(&zones).unwrap();
    assert_eq!(rig.sent(), vec![out(G24)]);
    rig.clear();
    d.stop().unwrap();
    assert_eq!(rig.sent(), vec![out(G25)]);
}

#[test]
fn g28_apex_2013_five_zones() {
    let rig = new_rig();
    let mut d = rig.open(0x1202).unwrap();
    d.start().unwrap();
    // Main keys, keypad, function row, macro keys, logo.
    d.write_frame(&[WHITE, RED, GREEN, BLUE, BLACK]).unwrap();
    d.stop().unwrap();
    assert_eq!(rig.sent(), vec![out(G28)]);
}

#[test]
fn g30_arctis_1_battery() {
    let rig = new_rig();
    rig.reply(&[0x06, 0x12, 0x00, 0x4B, 0, 0, 0, 0]);
    let mut d = rig.open(0x12B3).unwrap();
    assert_eq!(rig.sent(), vec![out_bytes(&[0x06, 0x12], 2)]);
    assert_eq!(d.battery(), level(75, false));
    // Off: byte 2 = 01, byte 3 means nothing.
    rig.reply(&[0x06, 0x12, 0x01, 0x4B, 0, 0, 0, 0]);
    d.refresh().unwrap();
    assert_eq!(d.battery(), None);
}

#[test]
fn g31_arctis_7_connection_then_battery() {
    for (answer, battery) in [(0x64, level(100, false)), (0x6E, level(100, false))] {
        let rig = new_rig();
        rig.reply(&[0x06, 0x14, 0x03, 0, 0, 0, 0, 0]);
        rig.reply(&[0x06, 0x18, answer, 0, 0, 0, 0, 0]);
        let d = rig.open(0x1260).unwrap();
        // Then its ChatMix and microphone reads, in 31 bytes (sections 3 and 10
        // of `steelseries-headsets.md`).
        assert_eq!(
            rig.sent(),
            vec![
                out_bytes(&[0x06, 0x14], 2),
                out_bytes(&[0x06, 0x18], 2),
                out_bytes(&[0x06, 0x24], 31),
                out_bytes(&[0x06, 0x30], 31),
            ]
        );
        assert_eq!(d.battery(), battery);
    }
    // Not connected: no battery request.
    let rig = new_rig();
    rig.reply(&[0x06, 0x14, 0x01, 0, 0, 0, 0, 0]);
    let d = rig.open(0x1260).unwrap();
    assert_eq!(rig.sent(), vec![out_bytes(&[0x06, 0x14], 2)]);
    assert_eq!(d.battery(), None);
}

#[test]
fn g32_arctis_9_status() {
    let rig = new_rig();
    rig.reply(&[0xAA, 0x01, 0x00, 0x7F, 0x01]);
    let d = rig.open(0x12C2).unwrap();
    assert_eq!(rig.sent(), vec![out_bytes(&[0x00, 0x20], 2)]);
    assert_eq!(d.battery(), level(50, true));
    for off in [0x55, 0x03] {
        assert_eq!(protocol::h3(&[off, 0, 0, 0x7F, 1]), Some(Power::Off));
    }
}

#[test]
fn g33_arctis_nova_7() {
    let rig = new_rig();
    rig.reply(&[0xB0, 0x03, 0x4B, 0x01]);
    let d = rig.open(0x22A1).unwrap();
    // The second generation then reads its settings (section 7 of
    // `steelseries-headsets.md`, G5).
    assert_eq!(
        rig.sent(),
        vec![
            out_bytes(&[0x00, 0xB0], 64),
            out_bytes(&[0x00, 0x20], 65),
            out_bytes(&[0x00, 0xA0], 65),
        ]
    );
    assert_eq!(d.battery(), level(75, true));

    let rig = new_rig();
    rig.reply(&[0xB0, 0x03, 0x03, 0x00]);
    let d = rig.open(0x2202).unwrap();
    assert_eq!(rig.sent(), vec![out_bytes(&[0x00, 0xB0], 64)]);
    assert_eq!(d.battery(), level(75, false));
}

#[test]
fn g34_arctis_nova_pro_base_station() {
    let rig = new_rig();
    rig.reply(&[0x06, 0xB0, 0, 0, 0, 0, 0x06, 0, 0, 0, 0, 0, 0, 0, 0, 0x08]);
    let d = rig.open(0x12E0).unwrap();
    assert_eq!(rig.sent(), vec![out(G34)]);
    assert_eq!(d.battery(), level(75, false));
}

#[test]
fn g35_gamehub_skips_its_own_reports() {
    let rig = new_rig();
    rig.reply(&reply(&[0x07, 0x01, 0x02], 64));
    rig.reply(&[0x01, 0xB0, 0, 0, 0, 0, 0x4B, 0, 0, 0, 0, 0, 0, 0, 0, 0x02]);
    let d = rig.open(0x2290).unwrap();
    assert_eq!(rig.sent(), vec![out(G35)]);
    assert_eq!(d.battery(), level(75, true));
}

#[test]
fn golden_packets_of_products_left_out_are_refused_everywhere() {
    let refused: Vec<(Rk, Vec<u8>)> = vec![
        (Rk::Feature, golden(G12)),
        (Rk::Feature, golden(G26_FIRST)),
        (Rk::Feature, golden(G26_SECOND)),
        (Rk::Feature, golden(G26_THIRD)),
        (Rk::Feature, golden(G27)),
        (Rk::Feature, golden(G29_BLOCK)),
        (Rk::Output, golden(G29_APPLY)),
    ];
    for model in MODELS {
        for p in possible(model) {
            for (kind, bytes) in &refused {
                for kind in [*kind, other(*kind)] {
                    let r = Report {
                        kind,
                        bytes: bytes.clone(),
                    };
                    assert!(
                        protocol::allowed(&r, p).is_err(),
                        "{r} to the {}",
                        model.name
                    );
                }
            }
        }
    }
}

fn other(kind: Rk) -> Rk {
    match kind {
        Rk::Output => Rk::Feature,
        Rk::Feature => Rk::Output,
    }
}

// ---------------------------------------------------------------------------
// The allow-list.

/// Section 6, per product line, written out from the description: the report
/// type and the first bytes (report id included) of every message the line may
/// be sent. A report that passes the allow-list must start with one of these.
fn section_6(p: Permits) -> Vec<(Rk, Vec<u8>)> {
    use Rk::{Feature as F, Output as O};
    let leds = |kind: Rk, head: &[u8], ids: &[u8]| -> Vec<(Rk, Vec<u8>)> {
        ids.iter()
            .map(|&id| {
                let mut v = head.to_vec();
                v.push(id);
                (kind, v)
            })
            .collect()
    };
    let mut v: Vec<(Rk, Vec<u8>)> = Vec::new();
    match p.line {
        Line::M1 => v.extend([
            (O, vec![0, 0x05, 0]),
            (O, vec![0, 0x07, 0, 0x01]),
            (O, vec![0, 0x10, 0]),
        ]),
        Line::M2 => {
            v.extend(leds(O, &[0, 0x08], &[1, 2]));
            v.extend([(O, vec![0, 0x07, 1, 1]), (O, vec![0, 0x07, 2, 1])]);
            v.push((O, vec![0, 0x10, 0]));
        }
        Line::M3 => {
            v.extend(leds(O, &[0, 0x5B, 0], &[0, 1]));
            v.extend(leds(F, &[0, 0x5B, 0], &[0, 1]));
            v.extend([(O, vec![0, 0x92]), (O, vec![0, 0x90, 0])]);
        }
        Line::M4 => {
            v.extend(leds(F, &[0, 0x05, 0], &[0, 1, 2, 3, 4, 5, 6, 7]));
            v.push((O, vec![0, 0x10]));
        }
        Line::M5 => {
            v.extend(leds(O, &[0, 0x05, 0], &[0, 1, 2, 3, 4]));
            v.extend([(O, vec![0, 0x06, 0, 0x04]), (O, vec![0, 0x10, 0])]);
        }
        Line::M6 { one_zone: false } => v.extend(leds(O, &[0, 0x21], &[1, 2, 4])),
        Line::M6 { one_zone: true } => v.push((O, vec![0, 0x21, 0])),
        Line::M7 { one_zone, receiver } => {
            let (colour, battery) = if receiver { (0x61, 0xD2) } else { (0x21, 0x92) };
            let zones: &[u8] = if one_zone { &[0] } else { &[0, 1, 2] };
            v.extend(leds(O, &[0, colour, 0x01], zones));
            v.extend([(O, vec![0, battery]), (F, vec![0, 0x90, 0])]);
        }
        Line::M9 => v.push((O, vec![0, 0x62, 0x01])),
        Line::M10 => v.extend([
            (O, vec![0, 0x13, 0x01]),
            (O, vec![0, 0xAA, 0x01]),
            (O, vec![0, 0x90, 0]),
        ]),
        Line::M10Battery => v.push((O, vec![0, 0xAA, 0x01])),
        Line::PerKey(board) => match p.generation {
            None => v.push((O, vec![0, 0x90])),
            Some(Gen::K1) => v.extend([
                (F, vec![0, 0x3A]),
                (O, vec![0, 0x3B]),
                (O, vec![0, 0x90]),
                (O, vec![0, 0x90, 0x01]),
                (O, vec![0, 0xFF]),
            ]),
            Some(Gen::K2) => v.extend([(F, vec![0, 0x40]), (O, vec![0, 0x3B]), (O, vec![0, 0x90])]),
            Some(Gen::K3) => {
                v.extend([
                    (F, vec![0, 0x4B]),
                    (F, vec![0, 0x40]),
                    (O, vec![0, 0x41]),
                    (O, vec![0, 0x90]),
                ]);
                if board.region {
                    v.push((O, vec![0, 0xF5]));
                }
            }
            Some(Gen::K4) => v.extend([
                (F, vec![0, 0x4B]),
                (F, vec![0, 0x61]),
                (O, vec![0, 0x41]),
                (O, vec![0, 0x90]),
            ]),
        },
        Line::K5 => v.push((O, vec![0, 0x0B, 0])),
        Line::K6 => v.extend([(O, vec![0, 0x21, 0xFF]), (O, vec![0, 0x22, 0xFF])]),
        Line::K8 => v.push((O, vec![0, 0x07, 0])),
        Line::H1 => v.push((O, vec![0x06, 0x12])),
        Line::H2 => v.extend([(O, vec![0x06, 0x14]), (O, vec![0x06, 0x18])]),
        Line::H3 => v.push((O, vec![0x00, 0x20])),
        Line::H4 => v.extend([(O, vec![0x41, 0xAA]), (O, vec![0x40, 0xAA])]),
        Line::H5 { .. } | Line::H6 | Line::H7 | Line::H10 => v.push((O, vec![0x00, 0xB0])),
        Line::H8 => v.push((O, vec![0x06, 0xB0])),
        Line::H9 => v.push((O, vec![0x01, 0xB0])),
        Line::Wired => {}
    }
    if let Some(audio) = p.audio {
        v.extend(headset_section_6(audio));
    }
    // A bare request is followed by zeros only; a frame's byte 2 is its count.
    for (kind, e) in &mut v {
        let frame = *kind == F && e[0] == 0 && matches!(e[1], 0x3A | 0x40 | 0x61);
        if e.len() == 2 && !frame {
            e.push(0);
        }
    }
    v
}

/// Section 6 of `steelseries-headsets.md` per settings family, written out from
/// that description: the first three bytes of every setting with each value it
/// may take, and the reads of its sections 4.2 and 10 (two bytes, a zero
/// follows). The status reads are the lines' (above).
fn headset_section_6(audio: Audio) -> Vec<(Rk, Vec<u8>)> {
    let values = |head: [u8; 2], from: u8, to: u8| -> Vec<(Rk, Vec<u8>)> {
        (from..=to)
            .map(|b| (Rk::Output, vec![head[0], head[1], b]))
            .collect()
    };
    let these = |head: [u8; 2], bytes: &[u8]| -> Vec<(Rk, Vec<u8>)> {
        bytes
            .iter()
            .map(|&b| (Rk::Output, vec![head[0], head[1], b]))
            .collect()
    };
    let bare = |head: &[u8]| (Rk::Output, head.to_vec());
    let mut v = Vec::new();
    match audio {
        Audio::S1 | Audio::S2 => {
            // Sidetone off `06 35 00`, on `06 35 01 00` vv; microphone `06 33 00` vv.
            v.extend([bare(&[0x06, 0x35, 0x00]), bare(&[0x06, 0x35, 0x01])]);
            let auto_off = if audio == Audio::S1 { 0x53 } else { 0x51 };
            v.extend(values([0x06, auto_off], 0, 90));
            v.push(bare(&[0x06, 0x33, 0x00]));
            if audio == Audio::S2 {
                v.extend([bare(&[0x06, 0x24]), bare(&[0x06, 0x30])]);
            }
        }
        Audio::S3 { sidetone, .. } => {
            if sidetone {
                v.extend(values([0x00, 0x39], 0, 3));
            }
            v.extend(values([0x00, 0x37], 1, 7));
            v.extend(values([0x00, 0xA3], 0, 90));
            v.extend(values([0x00, 0xAE], 0, 3));
            v.extend(values([0x00, 0x33], 0, 48));
        }
        Audio::S4 => v.extend([
            bare(&[0x00, 0x06, 0x00]),
            bare(&[0x00, 0x05, 0x00]),
            bare(&[0x00, 0x04, 0x00]),
            bare(&[0x00, 0x0B, 0x00]),
        ]),
        Audio::S5 => v.extend([
            bare(&[0x00, 0x39, 0xAA]),
            bare(&[0x00, 0x3C, 0xAA]),
            bare(&[0x00, 0x3E, 0xAA]),
            bare(&[0x00, 0x27, 0xAA]),
        ]),
        Audio::S8 => {
            v.extend(values([0x06, 0x39], 0, 3));
            v.extend(values([0x06, 0x37], 1, 10));
            v.extend(values([0x06, 0xAE], 0, 3));
            v.extend(values([0x06, 0x33], 8, 32));
        }
        Audio::S9 => {
            v.extend(values([0x00, 0x39], 0, 10));
            v.extend(values([0x00, 0x37], 0, 15));
            v.extend(values([0x00, 0x27], 0, 1));
            v.extend([bare(&[0x00, 0x20]), bare(&[0x00, 0x52])]);
        }
        Audio::S10 => {
            v.extend(values([0x00, 0x39], 0, 3));
            v.extend(values([0x00, 0x37], 0, 7));
            v.extend(values([0x00, 0x3A], 0, 1));
            v.extend(values([0x00, 0xA3], 0, 255));
            v.extend(values([0x00, 0xAE], 0, 3));
            v.extend(values([0x00, 0x33], 0, 48));
        }
        Audio::S11 => {
            v.extend(values([0x00, 0x39], 0, 10));
            v.extend(values([0x00, 0x37], 0, 15));
            v.extend(values([0x00, 0x27], 0, 1));
            v.extend(values([0x00, 0xA3], 0, 255));
            v.extend(these([0x00, 0xAE], &[0x00, 0x01, 0x04, 0x0A]));
            v.extend([bare(&[0x00, 0x20]), bare(&[0x00, 0xA0])]);
        }
        Audio::S12 { p } | Audio::S13 { p } => {
            if !p {
                v.extend(values([0x00, 0x39], 0, 3));
            }
            v.extend(values([0x00, 0x37], 0, 7));
            v.extend(values([0x00, 0x3A], 0, 1));
            v.extend(values([0x00, 0xA3], 0, 255));
            v.extend(values([0x00, 0xAE], 0, 3));
            if matches!(audio, Audio::S13 { .. }) {
                v.extend([bare(&[0x00, 0x20]), bare(&[0x00, 0xA0])]);
            }
        }
        Audio::S14 | Audio::S15 => {
            v.extend(values([0x06, 0x39], 0, 3));
            v.extend(values([0x06, 0x37], 1, 10));
            v.extend(values([0x06, 0x2E], 0, 18));
            v.extend(values([0x06, 0x33], 0, 40));
            v.push(bare(&[0x06, 0x20]));
            if audio == Audio::S14 {
                v.extend(values([0x06, 0xBF], 1, 10));
                v.extend(values([0x06, 0xC1], 0, 6));
                v.extend(values([0x06, 0xBD], 0, 2));
                v.extend(values([0x06, 0xB9], 1, 10));
            }
        }
        Audio::S16 { elite } => {
            v.extend(values([0x01, 0x38], 0, 1));
            if elite {
                v.extend(values([0x01, 0x39], 0, 1));
            }
            v.extend(values([0x01, 0x37], 1, 10));
            v.extend(values([0x01, 0xBF], 1, 10));
            v.extend(values([0x01, 0xC1], 0, 6));
            v.extend(values([0x01, 0xBD], 0, 2));
            v.extend(values([0x01, 0xB8], 1, 3));
            v.extend(values([0x01, 0xB9], 1, 10));
            v.extend(values([0x01, 0x27], 0, 1));
        }
        Audio::S17 => {
            v.extend(these([0x00, 0x39], &[0x00, 0x03, 0x06, 0x0A]));
            v.extend(values([0x00, 0xBD], 0, 2));
            v.extend(values([0x00, 0xB8], 1, 3));
            v.extend(these([0x00, 0xB9], &[0x03, 0x06, 0x0A]));
            v.extend(values([0x00, 0x37], 1, 10));
            v.extend(values([0x00, 0x27], 0, 1));
            v.extend(values([0x00, 0xC1], 0, 255));
        }
    }
    v
}

/// One product of each line (with its settings family), and each generation of
/// the per-key boards.
fn representatives() -> Vec<(u16, Permits)> {
    let mut v = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for model in MODELS {
        for p in possible(model) {
            // The product numbers don't change what may be sent.
            let shape = match p.line {
                Line::PerKey(b) => format!(
                    "{:?} {} {} {:?}",
                    p.generation, b.short_frame, b.region, b.k3_from_1_19_7
                ),
                line => format!("{line:?} {:?}", p.audio),
            };
            if !seen.contains(&shape) {
                seen.push(shape);
                v.push((model.pid, p));
            }
        }
    }
    v
}

#[test]
fn only_section_6_gets_through_byte_by_byte() {
    let reps = representatives();
    assert!(reps.len() >= 30, "{}", reps.len());
    for (pid, p) in reps {
        let expected = section_6(p);
        let starts = |kind: Rk, head: &[u8]| {
            expected
                .iter()
                .any(|(k, e)| *k == kind && e.iter().take(head.len()).eq(head.iter().take(e.len())))
        };
        let mut buf = vec![0u8; 40];
        for kind in [Rk::Output, Rk::Feature] {
            for b0 in 0..=255u8 {
                for b1 in 0..=255u8 {
                    buf[0] = b0;
                    buf[1] = b1;
                    buf[2] = 0;
                    let r = Report {
                        kind,
                        bytes: buf.clone(),
                    };
                    if protocol::allowed(&r, p).is_ok() {
                        assert!(starts(kind, &buf[..3]), "{r} passed for {pid:04x}");
                    }
                    if b0 == 0 {
                        // The byte after the command: LED and zone ids, masks.
                        for b2 in 1..=255u8 {
                            buf[2] = b2;
                            let r = Report {
                                kind,
                                bytes: buf.clone(),
                            };
                            if protocol::allowed(&r, p).is_ok() {
                                assert!(starts(kind, &buf[..3]), "{r} passed for {pid:04x}");
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Section 11, as the description gives the bytes (report id first for the
/// mice and keyboards).
const FORBIDDEN: &[(Rk, &[u8])] = &[
    // Saves.
    (Rk::Output, &[0x00, 0x09, 0x00]),
    (Rk::Feature, &[0x00, 0x09, 0x00]),
    (Rk::Output, &[0x00, 0x59, 0x00]),
    (Rk::Output, &[0x00, 0x59]),
    (Rk::Output, &[0x00, 0x11, 0x00]),
    (Rk::Output, &[0x00, 0x51, 0x00]),
    (Rk::Output, &[0x00, 0x09]),
    // Lighting at power-up (`00 27 00 00` and `00 27 01 00` are a headset's
    // volume limiter too: `one_byte_two_meanings`).
    (Rk::Output, &[0x00, 0x27, 0x00, 0x01]),
    (Rk::Output, &[0x00, 0x27, 0x01, 0x01]),
    // The Rival 5's all-zero feature report.
    (Rk::Feature, &[0x00, 0x00]),
    // The Rival 600's short form, with 1C where the report id goes.
    (Rk::Output, &[0x1C, 0x27, 0x00, 0x04, 0xFF, 0x00, 0x00]),
    (Rk::Feature, &[0x1C, 0x27, 0x00, 0x04, 0xFF, 0x00, 0x00]),
    // The Rival 650's colour sequence.
    (
        Rk::Output,
        &[0x00, 0x03, 0x00, 0x00, 0x00, 0x30, 0x00, 0x10, 0x27],
    ),
    (Rk::Output, &[0x00, 0x03, 0x00, 0x30, 0x00, 0x2C]),
    (
        Rk::Output,
        &[0x00, 0x05, 0x00, 0x10, 0xFF, 0x00, 0x00, 0x00, 0x00, 0x5C],
    ),
    (Rk::Output, &[0x00, 0x1C, 0x00, 0x55, 0x00, 0x46]),
    // The Rival 700's colour (OR): the LED again at 0B, 01 at 0C.
    (
        Rk::Feature,
        &[
            0x00, 0x05, 0x00, 0x00, 0xFF, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01,
        ],
    ),
    // DPI at open, brightness on the wireless Aerox mice.
    (Rk::Feature, &[0x00, 0x2D]),
    (Rk::Output, &[0x00, 0x23, 0x64]),
    (Rk::Output, &[0x00, 0x63, 0x64]),
    // The Apex 3's save, the profile switch, the Apex 3 TKL's unknown message.
    (Rk::Output, &[0x00, 0x06, 0x00, 0x08]),
    (Rk::Output, &[0x00, 0x09, 0x00, 0x00]),
    (Rk::Output, &[0x00, 0x89, 0x01]),
    (Rk::Feature, &[0x00, 0x89, 0x01]),
    (Rk::Output, &[0x00, 0x6C, 0x00, 0x01, 0x01]),
    // Arctis 5 lighting.
    (Rk::Output, &[0x06, 0x81, 0x43, 0x01, 0x22]),
    (Rk::Output, &[0x06, 0x81, 0x43, 0x01, 0x23]),
    (
        Rk::Output,
        &[
            0x06, 0x8A, 0x42, 0x00, 0x20, 0x41, 0x00, 0xFF, 0x00, 0x00, 0xFF, 0x32, 0xC8, 0xC8,
        ],
    ),
    (
        Rk::Output,
        &[0x06, 0x8A, 0x42, 0x00, 0x20, 0x41, 0x08, 0x00, 0x01],
    ),
    (Rk::Output, &[0x06, 0x8A, 0x42, 0x00, 0x20, 0x60, 0x00]),
    (Rk::Output, &[0x06, 0x8A, 0x42, 0x00, 0x20, 0x05]),
    // Arctis Nova 3 lighting; its right side's apply is its save.
    (Rk::Output, &[0x06, 0xAA, 0x00]),
    (Rk::Output, &[0x06, 0xA5, 0x00, 0x00]),
    (Rk::Output, &[0x06, 0x09]),
    (Rk::Feature, &[0x06, 0x09]),
    (Rk::Output, &[0x06, 0xA3]),
    // Siberia 350: report 01, 00, a command, a length, its data.
    (Rk::Output, &[0x01, 0x00, 0x95, 0x02, 0x80, 0xBF]),
    (Rk::Output, &[0x01, 0x00, 0x80, 0x02, 0x52, 0x20]),
    (Rk::Output, &[0x01, 0x00, 0x83, 0x03, 0xFF, 0x00, 0x00]),
    (Rk::Output, &[0x01, 0x00, 0x93, 0x02, 0x03, 0x80]),
    // Headset saves.
    (Rk::Output, &[0x90, 0x00]),
    (Rk::Output, &[0x90, 0xAA]),
    (Rk::Output, &[0x00, 0x35, 0x01]),
    // Headset settings of section 6's list that no family may be sent: a
    // GameHub's sidetone at level 0, the base's LED behaviour (the others go to
    // their own family only: `one_byte_two_meanings`).
    (Rk::Output, &[0x01, 0x38]),
    (Rk::Output, &[0x06, 0x55, 0x01, 0x02]),
    (Rk::Output, &[0x06, 0x55, 0x01, 0x00]),
];

/// Section 6's "exists, not described yet": commands Candela doesn't send,
/// refused everywhere (those that share their bytes with another line's message
/// are in `one_byte_two_meanings`).
const NOT_SENT: &[(Rk, &[u8])] = &[
    (Rk::Output, &[0x00, 0x03, 0x01, 0x01]),
    (Rk::Output, &[0x00, 0x03, 0x02, 0x08]),
    (Rk::Output, &[0x00, 0x04, 0x00, 0x01]),
    (Rk::Output, &[0x00, 0x31, 0x00]),
    (Rk::Output, &[0x00, 0x16]),
    (Rk::Output, &[0x00, 0x07, 0x00]),
    (Rk::Output, &[0x00, 0x2D, 0x01]),
    (Rk::Output, &[0x00, 0x2B, 0x01]),
    (Rk::Output, &[0x00, 0x2A, 0x01]),
    (Rk::Output, &[0x00, 0x22]),
    (Rk::Output, &[0x00, 0x26, 0x01, 0x00, 0xFF, 0x00, 0x00]),
    (Rk::Output, &[0x00, 0x29, 0x01]),
    (Rk::Output, &[0x00, 0x22, 0xFF, 0x03]),
    (Rk::Output, &[0x00, 0x5F, 0x00, 0x01]),
    (Rk::Output, &[0x00, 0x61]),
    (Rk::Output, &[0x00, 0x5D, 0x01]),
    (Rk::Output, &[0x00, 0x5B, 0x01]),
    (Rk::Output, &[0x00, 0x17, 0x01]),
    (Rk::Output, &[0x00, 0x19, 0x01]),
    (Rk::Output, &[0x00, 0x2C, 0x01]),
    (Rk::Output, &[0x00, 0x15, 0x01, 0x04]),
    (Rk::Output, &[0x00, 0x15, 0x02, 0x04]),
    (Rk::Output, &[0x00, 0x20, 0x01, 0x02]),
    (Rk::Output, &[0x00, 0x2B, 0x01, 0x01, 0x00, 0x00, 0x00]),
    (Rk::Output, &[0x00, 0x23, 0x05]),
    (Rk::Output, &[0x00, 0x0A, 0x00, 0x64]),
];

#[test]
fn section_11_and_the_unsent_commands_are_refused_for_every_product() {
    for model in MODELS {
        for p in possible(model) {
            for (kind, bytes) in FORBIDDEN.iter().chain(NOT_SENT) {
                for len in [bytes.len(), 33, 65, 643] {
                    let r = Report {
                        kind: *kind,
                        bytes: reply(bytes, len),
                    };
                    assert!(
                        protocol::allowed(&r, p).is_err(),
                        "{r} to the {}",
                        model.name
                    );
                }
            }
        }
    }
}

/// A report (empty: G4), the products it may go to, and some it must not.
type Meanings = (Rk, &'static [u8], &'static [u16], &'static [u16]);

#[test]
fn one_byte_two_meanings() {
    // Section 2's safety notes: the same bytes, allowed only where they mean
    // what Candela wants.
    let cases: &[Meanings] = &[
        // 61: colour through an Aerox receiver; DPI on the Prime.
        (
            Rk::Output,
            &[0x00, 0x61, 0x01, 0x00, 0xFF, 0x00, 0x00],
            &[0x1838, 0x1840],
            &[0x182E, 0x182C, 0x183A],
        ),
        // 5B: the Rival 310's colour; buttons on the Prime.
        (Rk::Output, &[], &[0x1720], &[0x182E, 0x1724]),
        // 92: the Rival 310's settings, the Aerox battery on the cable.
        (
            Rk::Output,
            &[0x00, 0x92],
            &[0x1720, 0x183A],
            &[0x1838, 0x182E, 0x1824, 0x1724],
        ),
        // 07 00 01: the Rival 100's steady effect; 07 00 the Rival 3's buttons.
        (
            Rk::Output,
            &[0x00, 0x07, 0x00, 0x01],
            &[0x1702],
            &[0x1824, 0x1710],
        ),
        // 0B 00: the Apex 3's colours; DPI on the Rival 3, the Rival 100's DPI mode.
        (
            Rk::Output,
            &[0x00, 0x0B, 0x00],
            &[0x161A],
            &[0x1824, 0x1702],
        ),
        // 22 FF: the Apex 3 TKL's own lighting; the wireless Aerox rainbow.
        (
            Rk::Output,
            &[0x00, 0x22, 0xFF],
            &[0x1622],
            &[0x183A, 0x1838],
        ),
        // 00 20: the Arctis 9's status; the audio-settings read of the Nova 3
        // Wireless, Nova 5 and second-generation Nova 7; the Rival 3 Wireless's
        // DPI. Not on the first-generation Nova 7 or the Nova 4, which have no
        // such read.
        (
            Rk::Output,
            &[0x00, 0x20],
            &[0x12C2, 0x22A1, 0x2269, 0x2232],
            &[0x1830, 0x2202, 0x12F2, 0x230A, 0x22A4],
        ),
        // 00 27 00 00 and 00 27 01 00: lighting at power-up on the mice; the
        // volume limiter of the Nova 3 Wireless, Nova 5 and GameBuds (the Nova 7
        // and Nova 4 have theirs at 3A, the Arctis Pro Wireless with AA).
        (
            Rk::Output,
            &[0x00, 0x27, 0x00, 0x00],
            &[0x2269, 0x2232, 0x230A],
            &[0x1702, 0x1724, 0x1824, 0x2202, 0x12F2, 0x1290, 0x22A4],
        ),
        (
            Rk::Output,
            &[0x00, 0x27, 0x01, 0x00],
            &[0x2269, 0x2232, 0x230A],
            &[0x1702, 0x1724, 0x1824, 0x2202, 0x12F2, 0x1290, 0x22A4],
        ),
        // The headsets' settings (steelseries-headsets.md section 6) go to their
        // own families only. 06 35 00: the Arctis 1's and 7's sidetone off.
        (
            Rk::Output,
            &[0x06, 0x35],
            &[0x12B3, 0x12D5, 0x1260, 0x12AD],
            &[0x12EC, 0x12E0],
        ),
        // 00 39 00: sidetone off; not on the 7P+ and 7P, whose dial is the
        // sidetone.
        (
            Rk::Output,
            &[0x00, 0x39],
            &[0x220E, 0x2269, 0x12F2, 0x2232, 0x2202, 0x22A1, 0x230A],
            &[0x2212, 0x220A, 0x2298, 0x22A4, 0x1290, 0x12C2],
        ),
        (
            Rk::Output,
            &[0x06, 0x39],
            &[0x12EC, 0x12E0, 0x12CB],
            &[0x12B3, 0x1260, 0x2290],
        ),
        // The auto-off: 06 53 on the Arctis 1, 06 51 on the Arctis 7, 00 A3 on
        // the dongles that have it (not the Nova 3 Wireless, where it is
        // unknown), 06 C1 on the Nova Pro Wireless only.
        (Rk::Output, &[0x06, 0x53], &[0x12B3], &[0x1260, 0x12EC]),
        (Rk::Output, &[0x06, 0x51], &[0x1260], &[0x12B3, 0x12EC]),
        (
            Rk::Output,
            &[0x00, 0xA3],
            &[0x220E, 0x12F2, 0x2232, 0x2202, 0x22A1],
            &[0x2269, 0x230A, 0x12C2, 0x22A4],
        ),
        (Rk::Output, &[0x06, 0xC1], &[0x12E0], &[0x12CB, 0x2290]),
        // The Arctis 7's ChatMix read.
        (Rk::Output, &[0x06, 0x24], &[0x1260], &[0x12B3]),
        // 06 33 00: the Arctis 1's and 7's microphone level 0, and the base's
        // ten bands at their lowest; the Nova 3's six bands go no lower than 08.
        (
            Rk::Output,
            &[0x06, 0x33],
            &[0x12B3, 0x1260, 0x12E0, 0x12CB],
            &[0x12EC],
        ),
        (Rk::Output, &[0x06, 0x2E], &[0x12E0, 0x12CB], &[0x12EC, 0x2290]),
        // The mute light's brightness on the Nova Pro Wireless.
        (
            Rk::Output,
            &[0x06, 0xBF, 0x05],
            &[0x12E0],
            &[0x12CB, 0x12EC],
        ),
        // 21: colours on the Aerox (cable) and the Apex 3 TKL, in their own shapes.
        (
            Rk::Output,
            &[0x00, 0x21, 0x01, 0x00, 0xFF, 0x00, 0x00],
            &[0x183A, 0x1836],
            &[0x1622, 0x1838],
        ),
    ];
    for (kind, bytes, yes, no) in cases {
        let bytes = if bytes.is_empty() {
            golden(G4)
        } else {
            reply(bytes, 65)
        };
        let r = Report { kind: *kind, bytes };
        let permits = |pid: u16| Permits::of_model(models::find(pid).unwrap());
        for &pid in *yes {
            assert!(
                protocol::allowed(&r, permits(pid)).is_ok(),
                "{r} refused for {pid:04x}"
            );
        }
        for &pid in *no {
            assert!(
                protocol::allowed(&r, permits(pid)).is_err(),
                "{r} passed for {pid:04x}"
            );
        }
    }
}

#[test]
fn malformed_reports_are_refused() {
    let m1 = Permits::of(Line::M1);
    let ok = Report {
        kind: Rk::Output,
        bytes: golden(G1),
    };
    assert_eq!(protocol::allowed(&ok, m1), Ok("colour"));
    // Another report type.
    let r = Report {
        kind: Rk::Feature,
        bytes: golden(G1),
    };
    assert!(protocol::allowed(&r, m1).is_err());
    // A byte in the padding.
    let mut b = golden(G1);
    b[20] = 1;
    assert!(
        protocol::allowed(
            &Report {
                kind: Rk::Output,
                bytes: b
            },
            m1
        )
        .is_err()
    );
    // Another report id.
    let mut b = golden(G1);
    b[0] = 1;
    assert!(
        protocol::allowed(
            &Report {
                kind: Rk::Output,
                bytes: b
            },
            m1
        )
        .is_err()
    );
    // Too long, and too short.
    for bytes in [reply(&golden(G1), protocol::MAX_BUFFER + 1), vec![0]] {
        assert!(
            protocol::allowed(
                &Report {
                    kind: Rk::Output,
                    bytes
                },
                m1
            )
            .is_err()
        );
    }
    // A Rival 310 "steady" colour whose stop isn't the first colour is a gradient.
    let m3 = Permits::of(Line::M3);
    let mut b = golden(G4);
    b[32] = 0x00;
    assert!(
        protocol::allowed(
            &Report {
                kind: Rk::Output,
                bytes: b
            },
            m3
        )
        .is_err()
    );
    // A gradient with another cycle length, or that runs in a loop.
    for (at, value) in [(4, 0xE9), (20, 0x00), (24, 0x01), (28, 0x02)] {
        let mut b = golden(G4);
        b[at] = value;
        assert!(
            protocol::allowed(
                &Report {
                    kind: Rk::Output,
                    bytes: b
                },
                m3
            )
            .is_err()
        );
    }
    // The Rival 600's LED must be the same at both places.
    let m4 = Permits::of(Line::M4);
    let mut b = golden(G6);
    b[8] = 0x03;
    assert!(
        protocol::allowed(
            &Report {
                kind: Rk::Feature,
                bytes: b
            },
            m4
        )
        .is_err()
    );
    // A Rival 3 colour at another brightness (Candela sends 64 only).
    let mut b = golden(G7);
    b[7] = 0x32;
    let m5 = Permits::of(Line::M5);
    assert!(
        protocol::allowed(
            &Report {
                kind: Rk::Output,
                bytes: b
            },
            m5
        )
        .is_err()
    );
    // An LED a product doesn't have.
    let m2 = Permits::of(Line::M2);
    let r = Report {
        kind: Rk::Output,
        bytes: reply(&[0, 0x08, 0x03, 0xFF], 10),
    };
    assert!(protocol::allowed(&r, m2).is_err());
}

#[test]
fn frames_hold_key_codes_up_to_their_limit() {
    let short = Permits {
        generation: Some(Gen::K2),
        ..Permits::of(models::find(0x1620).unwrap().line)
    };
    let full = Permits::of(models::find(0x1610).unwrap().line);
    let frame = |cmd: u8, keys: &[u8], len: usize| {
        let mut b = vec![0, cmd, keys.len() as u8];
        for &k in keys {
            b.extend_from_slice(&[k, 1, 2, 3]);
        }
        b.resize(len, 0);
        Report {
            kind: Rk::Feature,
            bytes: b,
        }
    };
    let keys: Vec<u8> = (0..=255u8).filter(|&u| protocol::is_key_code(u)).collect();
    assert_eq!(keys.len(), 112);
    assert!(protocol::allowed(&frame(0x40, &keys, 513), short).is_ok());
    assert!(protocol::allowed(&frame(0x3A, &keys, 643), full).is_ok());
    // Past the limit: 128 entries in the short frame, 161 in the long one.
    let many: Vec<u8> = keys.iter().cycle().take(128).copied().collect();
    assert!(protocol::allowed(&frame(0x40, &many, 643), short).is_err());
    let many: Vec<u8> = keys.iter().cycle().take(161).copied().collect();
    assert!(protocol::allowed(&frame(0x3A, &many, 1025), full).is_err());
    // No entries, a key that isn't one of the 112 codes (Menu, 00), another
    // generation's command, an output report.
    assert!(protocol::allowed(&frame(0x3A, &[], 643), full).is_err());
    for bad in [0x65, 0x00, 0x03, 0x86, 0xE8, 0xFF] {
        assert!(protocol::allowed(&frame(0x3A, &[0x04, bad], 643), full).is_err());
    }
    assert!(protocol::allowed(&frame(0x40, &[0x04], 643), full).is_err());
    let mut r = frame(0x3A, &[0x04], 643);
    r.kind = Rk::Output;
    assert!(protocol::allowed(&r, full).is_err());
    // The frame builder stops at the limit.
    let entries: Vec<(u8, Rgb)> = many.iter().map(|&k| (k, RED)).collect();
    let msg = protocol::frame(Gen::K2, true, &entries);
    assert_eq!(msg.bytes[2], 127);
    let msg = protocol::frame(Gen::K1, false, &entries);
    assert_eq!(msg.bytes[2], 160);
}

#[test]
fn every_request_the_driver_builds_passes() {
    // The bench panics on anything the allow-list refuses.
    for model in MODELS {
        let firmware: &[&[u8]] = match model.line {
            Line::PerKey(b) if b.k3_from_1_19_7 => &[b"\x90X1.19.7", b"\x90X1.0.0"],
            _ => &[b"\x90X2.0.0"],
        };
        for fw in firmware {
            let rig = new_rig();
            let standing: Vec<u8> = match model.line {
                Line::M7 { receiver, .. } => vec![if receiver { 0xD2 } else { 0x92 }, 0x15],
                Line::PerKey(_) => reply(fw, 64),
                Line::H1 => reply(&[0x06, 0x12, 0x00, 0x40], 8),
                Line::H3 => reply(&[0xAA, 0x01, 0x00, 0x80, 0x00], 8),
                Line::H4 => vec![0x04],
                Line::H5 { .. } | Line::H7 => reply(&[0xB0, 0x03, 0x02, 0x01], 64),
                Line::H6 => reply(&[0xB0, 0x03, 0x00, 0x40, 0x00], 64),
                // Connected (byte 14), on battery (byte 15).
                Line::H8 => reply(&[0x06, 0xB0, 0, 0, 0, 0, 6, 4, 5, 0, 1, 5, 2, 0, 8, 8], 64),
                Line::H9 => reply(&[0x01, 0xB0, 0, 0, 0, 0, 60, 40, 5, 0, 2, 5, 2, 0, 8, 8, 2], 64),
                Line::H10 => reply(&[0xB0, 0, 0, 0x03, 0x03, 40, 50, 5, 2, 1, 0, 30], 64),
                _ => vec![0x50, 0x00, 0x00],
            };
            rig.standing(Some(&standing));
            let mut d = rig.open(model.pid).unwrap();
            d.start().unwrap();
            let n = d.total_leds();
            for frame in [
                vec![BLACK; n],
                (0..n).map(|i| Rgb::new(i as u8, 0x80, 0x10)).collect(),
            ] {
                d.write_frame(&frame).unwrap();
            }
            d.forget_shown();
            d.write_frame(&vec![WHITE; n]).unwrap();
            rig.advance(Duration::from_secs(61));
            d.keepalive().unwrap();
            d.refresh().unwrap();
            if d.layout.is_some() {
                for layout in ["ISO", "JIS", "ANSI", "Automatic"] {
                    d.set_option(OPT_LAYOUT, &serde_json::json!(layout))
                        .unwrap();
                    let n = d.total_leds();
                    d.write_frame(&vec![RED; n]).unwrap();
                }
            }
            d.stop().unwrap();
            if model.line.lit() {
                assert!(
                    rig.sent().iter().any(|(_, b)| b.len() > 2),
                    "nothing sent to the {}",
                    model.name
                );
            }
        }
    }
}

#[test]
fn the_port_refuses_before_anything_goes_out() {
    let io = MockIo::new();
    let mut port = Port::new(io.clone(), Lengths::default());
    let m1 = Permits::of(Line::M1);
    // A save, and the Aerox receiver's colour sent to a Rival 100.
    for msg in [
        protocol::mouse_colour(
            Line::M7 {
                one_zone: false,
                receiver: true,
            },
            0,
            RED,
        )
        .unwrap(),
        protocol::start(Permits::of(Line::M5))[0].clone(),
    ] {
        let e = port.send(&msg, m1).unwrap_err();
        assert!(matches!(e, DeviceError::Protocol(_)), "{e}");
    }
    assert!(io.sequence().is_empty());
    // An undecided board takes the firmware read and nothing else.
    let undecided = Permits::of(models::find(0x1614).unwrap().line);
    assert_eq!(undecided.generation, None);
    assert!(port.send(&protocol::keyboard_firmware(), undecided).is_ok());
    for msg in [
        protocol::serial_read(),
        protocol::frame(Gen::K1, false, &[(0x04, RED)]),
        protocol::frame(Gen::K3, false, &[(0x04, RED)]),
    ] {
        assert!(port.send(&msg, undecided).is_err());
    }
    assert_eq!(io.sequence(), vec![out(G20)]);
}

// ---------------------------------------------------------------------------
// Never opened, left out.

#[test]
fn the_wheel_and_the_msi_controllers_never_match_this_driver() {
    let matcher = crate::Matcher::new(&[]);
    for &(pid, _) in NEVER_OPEN {
        for number in -1..=6 {
            for (page, usage) in [
                (0x0001, 0x0002),
                (0x0001, 0x0004),
                (0x0001, 0x0006),
                (0x000C, 0x0001),
                (0xFF00, 0x0001),
                (0xFFC0, 0x0001),
                (0xFF43, 0x0202),
                (0x0000, 0x0000),
            ] {
                let iface = crate::Interface::new(VID, pid, number, page, usage, "/dev/hidraw0");
                let found = matcher.find(&iface).map(|m| m.entry.driver);
                if pid == 0x1122 {
                    // MSI's laptop keyboard controller has a driver of its own, which
                    // speaks msi-perkeyrgb's protocol, never this one's.
                    assert_eq!(found, Some(crate::msi_laptop_keyboard::DRIVER));
                } else {
                    assert_eq!(found, None, "1038:{pid:04x} matched");
                }
            }
        }
        assert!(models::find(pid).is_none());
        assert!(!SUPPORTED.iter().any(|e| e.pid == Some(pid)));
        // Also when a device rule names them: `open` checks the real USB ids first.
        assert!(never_open(VID, pid).is_some());
    }
    assert!(never_open(VID, 0x1702).is_none());
    assert!(never_open(0x1532, 0x1410).is_none());
}

#[test]
fn only_a_products_own_ids_are_its_own() {
    for e in SUPPORTED {
        let pid = e.pid.unwrap();
        assert!(own_ids(e.vid, pid, e), "{}", e.name);
        assert!(!own_ids(e.vid, pid ^ 0x0001, e), "{}", e.name);
        assert!(!own_ids(e.vid ^ 0x0001, pid, e), "{}", e.name);
    }
}

#[test]
fn products_left_out_are_not_opened() {
    let matcher = crate::Matcher::new(&[]);
    for &(pid, why) in LEFT_OUT {
        assert!(models::find(pid).is_none(), "{why}");
        for number in 0..=5 {
            let iface = crate::Interface::new(VID, pid, number, 0xFFC0, 0x0001, "/dev/hidraw0");
            assert!(matcher.find(&iface).is_none(), "{why}");
        }
    }
}

#[test]
fn supported_follows_the_models() {
    assert_eq!(SUPPORTED.len(), MODELS.len());
    for (e, m) in SUPPORTED.iter().zip(MODELS) {
        assert_eq!((e.driver, e.vid, e.pid), (DRIVER, VID, Some(m.pid)));
        assert_eq!(e.interface, Some(m.interface));
        assert!(e.experimental, "every product is experimental until tested");
        match m.collection {
            Collection::Any => assert_eq!((e.usage_page, e.usage), (None, None)),
            Collection::Usage(page, usage) => {
                assert_eq!((e.usage_page, e.usage), (Some(page), Some(usage)))
            }
            Collection::PageWithReport(page, _) => {
                assert_eq!((e.usage_page, e.usage), (Some(page), None))
            }
        }
    }
    let mut pids: Vec<u16> = MODELS.iter().map(|m| m.pid).collect();
    pids.sort_unstable();
    pids.dedup();
    assert_eq!(pids.len(), MODELS.len(), "a product id listed twice");
}

#[test]
fn windows_collection_choice() {
    let c = |usage_page: u16, outputs: &[u8]| Candidate {
        usage_page,
        outputs: outputs.to_vec(),
    };
    // The pointer, a vendor collection without output, one with: the last.
    let list = [c(0x0001, &[0]), c(0xFF00, &[]), c(0xFFC0, &[0])];
    assert_eq!(choose_collection(&list, Collection::Any), Some(2));
    // Without one that declares an output report: the first vendor-defined one.
    let list = [c(0x0001, &[0]), c(0xFF00, &[]), c(0xFF01, &[])];
    assert_eq!(choose_collection(&list, Collection::Any), Some(1));
    // Only the mouse and keyboard collections: none.
    let list = [c(0x0001, &[0]), c(0x000C, &[1])];
    assert_eq!(choose_collection(&list, Collection::Any), None);
    // The GameHub: the FFC0 collection with output report 01.
    let want = Collection::PageWithReport(0xFFC0, 0x01);
    let list = [c(0xFFC0, &[0x02]), c(0xFFC0, &[0x01]), c(0xFF00, &[0x01])];
    assert_eq!(choose_collection(&list, want), Some(1));
    assert_eq!(choose_collection(&list[..1], want), None);
}

// ---------------------------------------------------------------------------
// Reply matching (section 5).

#[test]
fn aerox_battery_reply_must_repeat_the_command() {
    let rig = new_rig();
    rig.reply(&[0x92, 0x15]); // the cable's command, not the receiver's
    rig.reply(&[0xD2, 0x0B]);
    let d = rig.open(0x1838).unwrap();
    assert_eq!(d.battery(), level(50, false));
    assert_eq!(rig.sent().len(), 2, "one battery read, then the firmware");
    // Two that don't match: the read goes out once more (section 8).
    let rig = new_rig();
    rig.reply(&[0x92, 0x15]);
    rig.reply(&[0x00, 0x15]);
    rig.reply(&[0xD2, 0x15]);
    let d = rig.open(0x1838).unwrap();
    assert_eq!(d.battery(), level(100, false));
    assert_eq!(rig.sent()[..2], [out(G11), out(G11)]);
}

#[test]
fn headset_replies_to_other_requests_are_read_past() {
    let rig = new_rig();
    rig.reply(&[0x06, 0x14, 0x03, 0, 0, 0, 0, 0]);
    rig.reply(&[0x06, 0x12, 0x00, 0x20, 0, 0, 0, 0]);
    let d = rig.open(0x12B3).unwrap();
    assert_eq!(d.battery(), level(32, false));
    // Nova 7: a push from the headset (B7) isn't the reply.
    let rig = new_rig();
    rig.reply(&[0xB7, 0x40]);
    rig.reply(&[0xB0, 0x03, 0x40, 0x00]);
    let d = rig.open(0x22A1).unwrap();
    assert_eq!(d.battery(), level(64, false));
}

#[test]
fn keyboard_firmware_reply_skips_stray_reports() {
    let rig = new_rig();
    rig.reply(&[0x01, 0x02, 0x03]);
    rig.reply(&golden(G20_REPLY));
    let d = rig.open(0x1620).unwrap();
    assert_eq!(d.permits.generation, Some(Gen::K3));
}

#[test]
fn region_reply_must_start_with_f5() {
    let rig = new_rig();
    rig.reply(&reply(b"\x901.20.0", 64));
    rig.reply(&reply(&[0xF4, 0x00, 0x03], 64));
    let d = rig.open(0x1642).unwrap();
    assert_eq!(d.layout.map(|l| l.found), Some(Family::Ansi));
}

#[test]
fn versions_in_firmware_text() {
    for (text, version) in [
        (&b"\x90XXXX1.19.7"[..], Some((1, 19, 7))),
        (b"APEX 1.20.3", Some((1, 20, 3))),
        (b"v2.0.10 build 7", Some((2, 0, 10))),
        (b"12.3.4.5", Some((12, 3, 4))),
        (b"1.19", None),
        (b"\x90", None),
        (b"1..2.3 4.5.6", Some((4, 5, 6))),
        (b"1.19\x007.7.7", None),
    ] {
        assert_eq!(protocol::keyboard_version(text), version, "{text:?}");
    }
    // 1.19.10 is later than 1.19.7.
    assert!((1, 19, 10) >= protocol::K3_FROM);
    assert!((1, 18, 99) < protocol::K3_FROM);
}

#[test]
fn serial_and_firmware_replies() {
    assert_eq!(
        protocol::serial(&golden(G21_REPLY)),
        Some((64739, "64739XXXXXXXXXXXXXX".to_string()))
    );
    assert_eq!(protocol::serial(b"6473A"), None);
    assert_eq!(protocol::serial(b"647"), None);
    assert_eq!(
        protocol::m7_firmware(&reply(b"\x900.6.1", 64)).as_deref(),
        Some("0.6.1")
    );
    assert_eq!(protocol::m7_firmware(&reply(b"\x910.6.1", 64)), None);
}

// ---------------------------------------------------------------------------
// Battery formulas (sections 4 and 10).

#[test]
fn battery_formulas() {
    let lv = |p: u8, c: bool| {
        Some(Power::Level(Battery {
            percent: p,
            charging: c,
        }))
    };
    // Aerox: (L − 1) × 5 %, bit 7 charging; outside 0–100 the mouse sleeps.
    assert_eq!(protocol::m7_power(&[0xD2, 0x90], 0xD2), lv(75, true));
    assert_eq!(protocol::m7_power(&[0xD2, 0x01], 0xD2), lv(0, false));
    assert_eq!(protocol::m7_power(&[0xD2, 0x15], 0xD2), lv(100, false));
    assert_eq!(protocol::m7_power(&[0xD2, 0x16], 0xD2), Some(Power::Off));
    assert_eq!(protocol::m7_power(&[0xD2, 0x80], 0xD2), Some(Power::Off));
    assert_eq!(protocol::m7_power(&[0x92, 0x15], 0xD2), None);
    // Rival 650 Wireless.
    assert_eq!(
        protocol::m10_power(&[0x5A, 0x00, 0x01], false),
        lv(90, true)
    );
    assert_eq!(
        protocol::m10_power(&[0x5A, 0x00, 0x00], false),
        lv(90, false)
    );
    assert_eq!(protocol::m10_power(&[0x65, 0x00, 0x00], false), None);
    // Arctis 9: 0x64–0x9A linearly, clamped.
    for (raw, p) in [(0x64, 0), (0x9A, 100), (0x7F, 50), (0x50, 0), (0xA0, 100)] {
        assert_eq!(protocol::h3(&[0xAA, 0x01, 0, raw, 0]), lv(p, false));
    }
    assert_eq!(protocol::h3(&[0xAA, 0x02, 0, 0x7F, 0]), None);
    // Arctis Pro Wireless: on, then 0–4 × 25 %.
    assert_eq!(protocol::h4_on(&[0x02]), Some(false));
    assert_eq!(protocol::h4_on(&[0x04]), Some(true));
    assert_eq!(protocol::h4_on(&[0x03]), None);
    assert_eq!(protocol::h4_level(&[0x03]), lv(75, false));
    assert_eq!(protocol::h4_level(&[0x05]), None);
    // Nova 7: quarters on some ids, a percentage on the others.
    assert_eq!(protocol::h5(&[0xB0, 0x03, 0x03, 0x00], true), lv(75, false));
    assert_eq!(protocol::h5(&[0xB0, 0x03, 0x09, 0x02], true), lv(100, true));
    assert_eq!(
        protocol::h5(&[0xB0, 0x03, 0xC8, 0x00], false),
        lv(100, false)
    );
    assert_eq!(
        protocol::h5(&[0xB0, 0x01, 0x40, 0x00], false),
        Some(Power::Off)
    );
    // Arctis 7+: only link 03 is connected (section 4.2 of
    // `steelseries-headsets.md`: 00 not paired, 01 searching, 02 paired but off).
    assert_eq!(protocol::h7(&[0xB0, 0x01, 0x04, 0x00]), Some(Power::Off));
    assert_eq!(protocol::h7(&[0xB0, 0x02, 0x03, 0x01]), Some(Power::Off));
    assert_eq!(protocol::h7(&[0xB0, 0x03, 0x03, 0x01]), lv(75, true));
    // The 7P+ capture there: connected, 50 %, on battery.
    assert_eq!(protocol::h7(&[0xB0, 0x03, 0x02, 0x03]), lv(50, false));
    // Nova 3 Wireless and Nova 5 (H6): byte 3 in percent, byte 4 = 01 charging,
    // link 02 off.
    assert_eq!(protocol::h6(&[0xB0, 0x03, 0x00, 0x40, 0x01]), lv(64, true));
    assert_eq!(protocol::h6(&[0xB0, 0x03, 0x00, 0x64, 0x03]), lv(100, false));
    assert_eq!(protocol::h6(&[0xB0, 0x02, 0x00, 0x40, 0x00]), Some(Power::Off));
    assert_eq!(protocol::h6(&[0xB7, 0x03, 0x00, 0x40, 0x00]), None);
    assert_eq!(protocol::h6(&[0xB0, 0x03, 0x00, 0x40]), None);
    // Base station: 0–8 as the vendor model's table (0, 12, 25, 37, 50, 62, 75,
    // 87, 100 %).
    let table: Vec<u32> = (0..=8).map(protocol::eighths).collect();
    assert_eq!(table, [0, 12, 25, 37, 50, 62, 75, 87, 100]);
    let station = |steps: u8, state: u8| {
        let mut r = vec![0x06, 0xB0, 0, 0, 0, 0, steps];
        r.resize(15, 0);
        r.push(state);
        protocol::h8(&r)
    };
    assert_eq!(station(8, 0x08), lv(100, false));
    assert_eq!(station(1, 0x02), lv(12, true));
    assert_eq!(station(9, 0x08), lv(100, false));
    assert_eq!(station(6, 0x01), Some(Power::Off));
    // 04: charged, on the cable.
    assert_eq!(station(6, 0x04), lv(75, true));
    assert_eq!(station(6, 0x03), None);
    // GameBuds: the lower level of the buds out of the case.
    assert_eq!(
        protocol::h10(&[0xB0, 0, 0, 0x03, 0x02, 40, 90]),
        lv(40, false)
    );
    assert_eq!(
        protocol::h10(&[0xB0, 0, 0, 0x03, 0x03, 40, 30]),
        lv(30, false)
    );
    assert_eq!(
        protocol::h10(&[0xB0, 0, 0, 0x02, 0x02, 40, 30]),
        Some(Power::Off)
    );
}

// ---------------------------------------------------------------------------
// Layouts (section 9).

#[test]
fn key_counts_by_form_and_layout() {
    for (form, family, count) in [
        (Form::Full, Family::Ansi, 104),
        (Form::Full, Family::Iso, 105),
        (Form::Full, Family::Jis, 108),
        (Form::Tenkeyless, Family::Ansi, 85),
        (Form::Tenkeyless, Family::Iso, 86),
        (Form::Tenkeyless, Family::Jis, 89),
        (Form::Sixty, Family::Ansi, 61),
        (Form::Sixty, Family::Iso, 62),
        (Form::Sixty, Family::Jis, 65),
    ] {
        let keys = layout::keys(form, family);
        assert_eq!(keys.len(), count, "{form:?} {family:?}");
        // Every key once, in a cell of its own, with a name, within the frame.
        let mut usages: Vec<u8> = keys.iter().map(|k| k.usage).collect();
        usages.sort_unstable();
        usages.dedup();
        assert_eq!(usages.len(), count);
        let mut cells: Vec<(u8, u8)> = keys.iter().map(|k| (k.row, k.col)).collect();
        cells.sort_unstable();
        cells.dedup();
        assert_eq!(
            cells.len(),
            count,
            "{form:?} {family:?}: two keys in one cell"
        );
        for k in &keys {
            assert!(protocol::is_key_code(k.usage), "{:02X}", k.usage);
            assert!(
                !layout::key_label(k.usage).starts_with("Key "),
                "{:02X}",
                k.usage
            );
            assert!(k.row < 6 && k.col < 22);
        }
        assert!(count <= protocol::MAX_ENTRIES_SHORT);
        assert!(!usages.contains(&0x65), "no Menu key on these boards");
        let zone = layout::key_zone(&keys);
        let ZoneLayout::Matrix { width, height, map } = &zone.layout else {
            panic!("not a matrix");
        };
        let (w, h) = match form {
            Form::Full => (22, 6),
            Form::Tenkeyless => (18, 6),
            Form::Sixty => (15, 5),
        };
        assert_eq!((*width, *height), (w, h), "{form:?} {family:?}");
        assert_eq!(map.iter().flatten().count(), count);
        assert_eq!(zone.led_names.len(), count);
    }
}

#[test]
fn where_the_unusual_keys_sit() {
    let at = |keys: &[layout::Key], usage: u8| {
        keys.iter()
            .find(|k| k.usage == usage)
            .map(|k| (k.row, k.col))
    };
    let us = layout::keys(Form::Full, Family::Ansi);
    // Right Alt, right Windows, the SteelSeries key, right Ctrl.
    assert_eq!(at(&us, 0xE6), Some((5, 11)));
    assert_eq!(at(&us, 0xE7), Some((5, 12)));
    assert_eq!(at(&us, 0xF0), Some((5, 13)));
    assert_eq!(at(&us, 0xE4), Some((5, 14)));
    assert_eq!(at(&us, 0x31), Some((2, 14)));
    assert_eq!(layout::key_label(0xF0), "SteelSeries");
    let iso = layout::keys(Form::Full, Family::Iso);
    assert_eq!(at(&iso, 0x64), Some((4, 2)));
    assert_eq!(at(&iso, 0x32), Some((3, 13)));
    assert_eq!(at(&iso, 0x28), Some((2, 14)));
    assert_eq!(at(&iso, 0x31), None);
    let jis = layout::keys(Form::Full, Family::Jis);
    assert_eq!(at(&jis, 0x2E), Some((1, 12))); // =
    assert_eq!(at(&jis, 0x89), Some((1, 13))); // Yen
    assert_eq!(at(&jis, 0x2A), Some((1, 14))); // Backspace
    assert_eq!(at(&jis, 0x87), Some((4, 13))); // Ro
    assert_eq!(at(&jis, 0x8B), Some((5, 4))); // Muhenkan
    assert_eq!(at(&jis, 0x8A), Some((5, 9))); // Henkan
    assert_eq!(at(&jis, 0x88), Some((5, 10))); // Kana
    assert_eq!(at(&jis, 0xE6), Some((5, 11)));
    assert_eq!((at(&jis, 0xE7), at(&jis, 0x64)), (None, None));
    let tkl = layout::keys(Form::Tenkeyless, Family::Ansi);
    assert_eq!(at(&tkl, 0xFB), Some((0, 17)));
    for gone in [0x46, 0x47, 0x48, 0x53, 0x58, 0x62] {
        assert_eq!(at(&tkl, gone), None, "{gone:02X}");
    }
    let sixty = layout::keys(Form::Sixty, Family::Ansi);
    assert_eq!(at(&sixty, 0x29), Some((0, 1))); // Esc where ` would be
    for gone in [0x35, 0x3A, 0x4F, 0x49, 0x52, 0xFB] {
        assert_eq!(at(&sixty, gone), None, "{gone:02X}");
    }
}

#[test]
fn boards_get_their_forms() {
    for (pid, form) in [
        (0x1612, Form::Full),
        (0x1618, Form::Tenkeyless),
        (0x161C, Form::Full),
        (0x1610, Form::Full),
        (0x1614, Form::Tenkeyless),
        (0x1634, Form::Tenkeyless),
        (0x1620, Form::Sixty),
        (0x1628, Form::Tenkeyless),
        (0x1630, Form::Tenkeyless),
        (0x1642, Form::Tenkeyless),
        (0x1644, Form::Tenkeyless),
        (0x1640, Form::Full),
        (0x1650, Form::Full),
        (0x1652, Form::Full),
        (0x161E, Form::Sixty),
        (0x1624, Form::Sixty),
        (0x1626, Form::Sixty),
        (0x1648, Form::Sixty),
        (0x1660, Form::Tenkeyless),
        (0x1662, Form::Tenkeyless),
    ] {
        let Line::PerKey(b) = models::find(pid).unwrap().line else {
            panic!("{pid:04x}");
        };
        assert_eq!(b.form, form, "{pid:04x}");
        assert_eq!(
            b.short_frame,
            matches!(pid, 0x1634 | 0x1620 | 0x161E | 0x1648),
            "{pid:04x}"
        );
        assert_eq!(
            b.k3_from_1_19_7,
            matches!(pid, 0x1614 | 0x1634 | 0x1620 | 0x1628 | 0x161E)
        );
        assert_eq!(b.region, pid == 0x1642);
    }
}

#[test]
fn mouse_leds_as_section_9_4_addresses_them() {
    for (line, count, ids) in [
        (Line::M1, 1, vec![0]),
        (Line::M2, 2, vec![0x01, 0x02]),
        (Line::M3, 2, vec![0x00, 0x01]),
        (Line::M4, 8, vec![0, 1, 2, 4, 6, 3, 5, 7]),
        (Line::M5, 4, vec![1, 2, 3, 4]),
        (Line::M6 { one_zone: false }, 3, vec![0, 1, 2]),
        (Line::M9, 1, vec![1]),
    ] {
        let (zones, leds) = layout::mouse(line);
        assert_eq!(zones.iter().map(|z| z.led_count).sum::<usize>(), count);
        assert_eq!(leds, ids, "{line:?}");
    }
    // The Rival 600's zones: wheel, logo, left side, right side.
    let (zones, _) = layout::mouse(Line::M4);
    let names: Vec<&str> = zones.iter().map(|z| z.name.as_str()).collect();
    assert_eq!(names, ["Scroll wheel", "Logo", "Left side", "Right side"]);
}

#[test]
fn layout_option_changes_the_keys() {
    let rig = new_rig();
    let mut d = rig.open(0x1612).unwrap();
    assert_eq!(d.total_leds(), 104);
    let o = &d.options()[0];
    assert_eq!(
        (o.key.as_str(), o.group.as_deref()),
        (OPT_LAYOUT, Some(OPTION_GROUP_LAYOUT))
    );
    d.set_option(OPT_LAYOUT, &serde_json::json!("JIS")).unwrap();
    assert_eq!(d.total_leds(), 108);
    d.set_option(OPT_LAYOUT, &serde_json::json!("Automatic"))
        .unwrap();
    assert_eq!(d.total_leds(), 104);
    assert!(
        d.set_option(OPT_LAYOUT, &serde_json::json!("Dvorak"))
            .is_err()
    );
    // Mice have no such option.
    let d = rig.open(0x1702).unwrap();
    assert!(d.options().is_empty());
}

// ---------------------------------------------------------------------------
// Limits (section 8).

#[test]
fn frame_rates() {
    let rig = new_rig();
    let fps = |pid: u16| {
        rig.standing(Some(&[0xD2, 0x15]));
        let d = rig.open(pid).unwrap();
        d.capabilities().output.max_fps()
    };
    assert_eq!(fps(0x1724), Some(12.0)); // eight messages of 10 ms
    assert_eq!(fps(0x1702), Some(20.0));
    assert_eq!(fps(0x1824), Some(20.0));
    assert_eq!(fps(0x1838), Some(10.0)); // through the receiver
    assert_eq!(fps(0x161A), Some(30.0));
    rig.standing(Some(&golden(G20_REPLY)));
    assert_eq!(
        rig.open(0x1620).unwrap().capabilities().output.max_fps(),
        Some(30.0)
    );
    // Battery only: no frames at all.
    rig.standing(None);
    assert_eq!(
        rig.open(0x12B3).unwrap().capabilities().output.max_fps(),
        None
    );
}

#[test]
fn reports_are_padded_to_the_declared_length() {
    // A vendor collection with 64-byte input, output and feature reports.
    const PLAIN: &[u8] = &[
        0x06, 0xC0, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95,
        0x40, 0x09, 0x01, 0x81, 0x02, 0x09, 0x01, 0x91, 0x02, 0x09, 0x01, 0xB1, 0x02, 0xC0,
    ];
    let lengths = Lengths::from_descriptor(PLAIN);
    assert_eq!(lengths.declared(Rk::Output, 0), Some(65));
    assert_eq!(lengths.declared(Rk::Feature, 0), Some(65));
    assert_eq!(lengths.output_ids(), vec![0]);
    let rig = new_rig();
    let mut d = rig.open_with(0x1729, lengths).unwrap();
    rig.clear();
    d.start().unwrap();
    // G2 with the zeros of a 64-byte report: only the padding changes.
    let mut g2 = golden(G2);
    g2.resize(65, 0);
    assert_eq!(rig.sent(), vec![(false, g2)]);
    // Report id 06, 30 bytes: the base station's 31-byte request.
    const NUMBERED: &[u8] = &[
        0x06, 0xC0, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x85, 0x06, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75,
        0x08, 0x95, 0x1E, 0x09, 0x01, 0x91, 0x02, 0xC0,
    ];
    let lengths = Lengths::from_descriptor(NUMBERED);
    assert_eq!(lengths.declared(Rk::Output, 0x06), Some(31));
    assert_eq!(lengths.declared(Rk::Output, 0x00), None);
    let report = lengths.pad(&protocol::headset([0x06, 0xB0], 2));
    assert_eq!(report.bytes, golden(G34));
    // Never shorter than the message.
    let short = Lengths::from_descriptor(&[
        0x06, 0xC0, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x75, 0x08, 0x95, 0x04, 0x91, 0x02, 0xC0,
    ]);
    assert_eq!(
        short
            .pad(&protocol::mouse_colour(Line::M5, 0, RED).unwrap())
            .bytes
            .len(),
        8
    );
    // Without a descriptor, the lengths of section 13.
    assert_eq!(Lengths::from_descriptor(&[]).declared(Rk::Output, 0), None);
}

// ---------------------------------------------------------------------------
// Sequences (section 7).

#[test]
fn a_sleeping_mouse_is_asked_every_30_seconds_and_woken_with_the_whole_frame() {
    let rig = new_rig();
    let mut d = rig.open(0x1838).unwrap();
    // No answer to the battery read, also not the second time: asleep.
    assert_eq!(rig.sent(), vec![out(G11), out(G11)]);
    assert!(!d.awake);
    assert!(d.capabilities().notes.iter().any(|n| n == NOTE_SLEEP));
    rig.clear();
    d.start().unwrap();
    d.write_frame(&[RED, GREEN, BLUE]).unwrap();
    d.keepalive().unwrap();
    assert!(rig.sent().is_empty(), "nothing goes to a sleeping mouse");
    rig.advance(Duration::from_secs(29));
    d.keepalive().unwrap();
    assert!(rig.sent().is_empty());
    rig.advance(Duration::from_secs(2));
    // It answers: the whole frame goes out, each message waiting for its reply.
    rig.reply(&[0xD2, 0x0B]);
    rig.standing(Some(&[0x61, 0x01]));
    d.keepalive().unwrap();
    assert!(d.awake);
    assert_eq!(d.battery(), level(50, false));
    let sent = rig.sent();
    assert_eq!(sent[0], out(G11));
    assert_eq!(
        sent[1..],
        [
            out_bytes(&[0, 0x61, 0x01, 0x00, 0xFF, 0, 0], 64),
            out_bytes(&[0, 0x61, 0x01, 0x01, 0, 0xFF, 0], 64),
            out_bytes(&[0, 0x61, 0x01, 0x02, 0, 0, 0xFF], 64),
        ]
    );
}

#[test]
fn a_mouse_that_stops_answering_falls_asleep_mid_frame() {
    let rig = new_rig();
    rig.reply(&[0xD2, 0x15]);
    let mut d = rig.open(0x1838).unwrap();
    d.start().unwrap();
    rig.clear();
    // The first message is answered, the second not even when sent again.
    rig.answer(&[0x61]);
    d.write_frame(&[RED, GREEN, BLUE]).unwrap();
    assert!(!d.awake);
    assert_eq!(d.battery(), None);
    let sent = rig.sent();
    assert_eq!(sent.len(), 3, "zone 0, zone 1 twice, nothing for zone 2");
    assert_eq!(sent[1], sent[2]);
    // Stopping sends nothing to it.
    rig.clear();
    d.stop().unwrap();
    assert!(rig.sent().is_empty());
}

#[test]
fn batteries_are_read_every_minute() {
    // The Nova 7X's 22A4, which gets no settings (section 2 of
    // `steelseries-headsets.md`).
    let rig = new_rig();
    rig.standing(Some(&reply(&[0xB0, 0x03, 0x02, 0x03], 64)));
    let mut d = rig.open(0x22A4).unwrap();
    assert_eq!(d.battery(), level(50, false));
    let caps = d.capabilities();
    assert_eq!(caps.output, OutputMode::EffectsOnly);
    assert_eq!(caps.keepalive_ms, Some(20_000));
    assert!(caps.notes.iter().any(|n| n == NOTE_BATTERY_ONLY));
    assert!(d.options().is_empty());
    assert_eq!(d.resend(), Resend::NEVER);
    assert!(d.zones().is_empty());
    assert!(!d.sleep_lighting().off_and_dim);
    rig.clear();
    d.start().unwrap();
    d.keepalive().unwrap();
    assert!(rig.sent().is_empty());
    rig.advance(Duration::from_secs(60));
    d.keepalive().unwrap();
    assert_eq!(rig.sent(), vec![out_bytes(&[0x00, 0xB0], 64)]);
    rig.clear();
    d.stop().unwrap();
    assert!(rig.sent().is_empty());
}

#[test]
fn cabled_mice_without_a_battery_get_no_keepalive() {
    let rig = new_rig();
    let mut d = rig.open(0x182E).unwrap();
    assert_eq!(d.capabilities().keepalive_ms, None);
    d.start().unwrap();
    d.write_frame(&[RED]).unwrap();
    rig.clear();
    rig.advance(Duration::from_secs(600));
    d.keepalive().unwrap();
    d.write_frame(&[RED]).unwrap();
    assert!(
        rig.sent().is_empty(),
        "an unchanged colour isn't sent again"
    );
    d.forget_shown();
    d.write_frame(&[RED]).unwrap();
    assert_eq!(rig.sent().len(), 1, "unless the service asks for it");
}

#[test]
fn per_key_boards_k1_open_sequence() {
    let rig = new_rig();
    rig.reply(&reply(b"V1.5.0", 64));
    rig.reply(&reply(b"64636ABCDEFGHIJKLMN", 64));
    rig.reply(&reply(b"LC 1.2.0", 64));
    let d = rig.open(0x1612).unwrap();
    assert_eq!(
        rig.sent(),
        vec![out(G20), out(G21), out_bytes(&[0, 0x90, 0x01], 65)]
    );
    assert_eq!(d.info().firmware.as_deref(), Some("1.5.0"));
    assert_eq!(d.info().kind, DeviceKind::Keyboard);
    assert_eq!(d.info().name, "SteelSeries Apex 7");
    let caps = d.capabilities();
    assert!(caps.notes.iter().any(|n| n == NOTE_RELEASE));
    assert!(caps.notes.iter().any(|n| n == NOTE_GG));
}
