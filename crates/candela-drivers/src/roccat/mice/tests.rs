//! Tests for the mice against section 17 of `docs/protocols/roccat.md`: its golden
//! packets (17.9), what it forbids (17.7), the identity rule (17.2), the sequences
//! (17.4), the pace (17.5) and the layout (17.6), on a mock of the mouse's collection.

use super::messages::{self, Gate};
use super::*;
use crate::roccat::models::{self, NEVER_OPEN, ROCCAT, TURTLE_BEACH};
use crate::roccat::tests::collection;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

const HALF_RED: Rgb = Rgb::new(0x80, 0, 0);
const HALF_GREEN: Rgb = Rgb::new(0, 0x80, 0);
const HALF_BLUE: Rgb = Rgb::new(0, 0, 0x80);
const ORANGE: Rgb = Rgb::new(0xFF, 0x80, 0x00);

const NO_WAIT: Timing = Timing {
    frame_gap: Duration::ZERO,
    settle: Duration::ZERO,
};

/// Bytes from hex text, then zeros up to `len`.
fn padded(hex: &str, len: usize) -> Vec<u8> {
    let mut out: Vec<u8> = hex.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect();
    assert!(out.len() <= len, "{hex}");
    out.resize(len, 0);
    out
}

fn hex(s: &str) -> Vec<u8> {
    padded(s, s.split_whitespace().count())
}

const SWITCH_ON: &str = "0E 06 01 01 00 FF";
const SWITCH_OFF: &str = "0E 06 01 00 00 FF";

fn mouse(pid: u16) -> &'static Model {
    find(ROCCAT, pid).unwrap()
}

const AIMO: u16 = 0x2E27;
const AIMO_16K: u16 = 0x2E2C;
const KONE_PRO: u16 = 0x2C88;
const BURST_CORE: u16 = 0x2DE6;
const BURST_PRO: u16 = 0x2DE1;
const XTD: u16 = 0x2E22;

// ---------------------------------------------------------------------------
// The mock

/// One thing the driver did to the mouse.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Step {
    Feature(Vec<u8>),
    /// A feature report read: its id and the buffer's length.
    Read(u8, usize),
}

/// What one read answers.
#[derive(Clone, Debug)]
enum Answer {
    Bytes(&'static str),
    Fail,
    Gone,
}

#[derive(Default)]
struct Shared {
    trail: Vec<(Instant, Step)>,
    /// Answers for the next reads of a report; when none is left, `steady`.
    queued: HashMap<u8, VecDeque<Answer>>,
    steady: HashMap<u8, Answer>,
    /// Writes fail.
    refusing: bool,
    /// Anything but feature reports: output reports, input reads.
    other: usize,
}

/// The mouse's one collection: it answers reads by report id and notes everything.
#[derive(Clone, Default)]
struct Bench(Arc<Mutex<Shared>>);

impl Bench {
    /// A mouse whose status says ready.
    fn new() -> Self {
        let bench = Self::default();
        bench.0.lock().unwrap().steady.insert(0x04, Answer::Bytes("04 01 00"));
        bench
    }

    fn queue(&self, id: u8, answers: &[Answer]) {
        self.0.lock().unwrap().queued.entry(id).or_default().extend(answers.iter().cloned());
    }

    fn steady(&self, id: u8, answer: Answer) {
        self.0.lock().unwrap().steady.insert(id, answer);
    }

    fn timed(&self) -> Vec<(Instant, Step)> {
        self.0.lock().unwrap().trail.clone()
    }

    fn trail(&self) -> Vec<Step> {
        self.timed().into_iter().map(|(_, s)| s).collect()
    }

    fn clear(&self) {
        self.0.lock().unwrap().trail.clear();
    }

    fn open(&self, pid: u16, timing: Timing) -> Mouse<Bench> {
        let model = mouse(pid);
        let port = Port {
            io: self.clone(),
            gate: Gate::new(Some(model.kind)),
        };
        let info = DeviceInfo {
            id: format!("roccat:1e7d:{pid:04x}:test"),
            name: format!("ROCCAT {}", model.name),
            vendor: VENDOR.into(),
            kind: DeviceKind::Mouse,
            driver: DRIVER.into(),
            location: "test".into(),
            serial: None,
            firmware: None,
            product: None,
        };
        Mouse::new(port, model, info, timing)
    }
}

impl HidIo for Bench {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        self.0.lock().unwrap().other += 1;
        Ok(data.len())
    }

    fn read_timeout(&mut self, _buf: &mut [u8], _timeout_ms: i32) -> DeviceResult<usize> {
        self.0.lock().unwrap().other += 1;
        Err(DeviceError::Timeout)
    }

    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        let mut s = self.0.lock().unwrap();
        s.trail.push((Instant::now(), Step::Feature(data.to_vec())));
        if s.refusing {
            return Err(DeviceError::Io("Broken pipe (os error 32)".into()));
        }
        Ok(())
    }

    fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        let id = buf[0];
        let mut s = self.0.lock().unwrap();
        s.trail.push((Instant::now(), Step::Read(id, buf.len())));
        let queued = s.queued.get_mut(&id).and_then(VecDeque::pop_front);
        match queued.or_else(|| s.steady.get(&id).cloned()) {
            Some(Answer::Bytes(r)) => {
                let r = hex(r);
                let n = r.len().min(buf.len());
                buf[..n].copy_from_slice(&r[..n]);
                Ok(n)
            }
            Some(Answer::Fail) => Err(DeviceError::Io("Broken pipe (os error 32)".into())),
            Some(Answer::Gone) => Err(DeviceError::Disconnected),
            None => Err(DeviceError::Timeout),
        }
    }

    fn get_input_report(&mut self, _buf: &mut [u8]) -> DeviceResult<usize> {
        self.0.lock().unwrap().other += 1;
        Err(DeviceError::Timeout)
    }
}

/// An opened and started mouse, its trail cleared.
fn started(pid: u16) -> (Mouse<Bench>, Bench) {
    let bench = Bench::new();
    let mut m = bench.open(pid, NO_WAIT);
    m.start().unwrap();
    bench.clear();
    (m, bench)
}

/// `colour` on every LED of the mouse.
fn all(pid: u16, colour: Rgb) -> Vec<Rgb> {
    vec![colour; mouse(pid).leds()]
}

// ---------------------------------------------------------------------------
// 17.9: golden packets

#[test]
fn golden_packets_of_17_9() {
    assert_eq!(messages::switch(true), hex(SWITCH_ON));
    assert_eq!(messages::switch(false), hex(SWITCH_OFF));
    let mut wheel = vec![Rgb::BLACK; 11];
    wheel[0] = HALF_RED;
    assert_eq!(messages::frame(Kind::Aimo, &wheel), padded("0D 2E 80 00 00 00", 46));
    assert_eq!(messages::frame(Kind::Short(2), &[HALF_RED; 2]), padded("0D 0B 80 00 00 80 00 00", 11));
    assert_eq!(messages::frame(Kind::Short(1), &[HALF_GREEN]), padded("0D 0B 00 80 00", 11));
    assert_eq!(
        messages::frame(Kind::Xtd, &[HALF_BLUE; 4]),
        hex("10 10 02 01 00 00 80 00 00 80 00 00 80 00 00 80")
    );
    assert_eq!(messages::give_back(), padded("10 10 00 FF", 16));
}

#[test]
fn the_golden_packets_are_what_goes_out() {
    // The Kone AIMO: the wheel half-bright red, the rest off.
    let (mut m, bench) = started(AIMO);
    let mut wheel = all(AIMO, Rgb::BLACK);
    wheel[0] = HALF_RED;
    m.write_frame(&wheel).unwrap();
    assert_eq!(bench.trail()[0], Step::Feature(padded("0D 2E 80 00 00 00", 46)));
    // The Kone Pro: both buttons; the Burst Core: the wheel.
    let (mut m, bench) = started(KONE_PRO);
    m.write_frame(&all(KONE_PRO, HALF_RED)).unwrap();
    assert_eq!(bench.trail(), vec![Step::Feature(padded("0D 0B 80 00 00 80 00 00", 11))]);
    let (mut m, bench) = started(BURST_CORE);
    m.write_frame(&all(BURST_CORE, HALF_GREEN)).unwrap();
    assert_eq!(bench.trail(), vec![Step::Feature(padded("0D 0B 00 80 00", 11))]);
    // The Kone XTD: all four zones, then its give-back, each with its status read.
    let (mut m, bench) = started(XTD);
    m.write_frame(&all(XTD, HALF_BLUE)).unwrap();
    m.stop().unwrap();
    assert_eq!(
        bench.trail(),
        vec![
            Step::Feature(hex("10 10 02 01 00 00 80 00 00 80 00 00 80 00 00 80")),
            Step::Read(0x04, 3),
            Step::Feature(padded("10 10 00 FF", 16)),
            Step::Read(0x04, 3),
        ]
    );
}

// ---------------------------------------------------------------------------
// 17.4: sequences

#[test]
fn the_aimo_follows_the_first_source_with_its_reads() {
    for pid in [AIMO, AIMO_16K] {
        let bench = Bench::new();
        let mut m = bench.open(pid, NO_WAIT);
        assert!(bench.trail().is_empty(), "opening sends nothing");
        m.start().unwrap();
        assert_eq!(bench.trail(), vec![Step::Read(0x00, 3), Step::Feature(hex(SWITCH_ON))]);
        bench.clear();
        m.write_frame(&all(pid, ORANGE)).unwrap();
        let mut frame = padded("0D 2E", 46);
        for led in 0..11 {
            frame[2 + 4 * led..5 + 4 * led].copy_from_slice(&[0xFF, 0x80, 0x00]);
        }
        assert_eq!(bench.trail(), vec![Step::Feature(frame), Step::Read(0x0D, 3)]);
        bench.clear();
        m.stop().unwrap();
        assert_eq!(bench.trail(), vec![Step::Feature(hex(SWITCH_OFF))]);
    }
}

#[test]
fn the_kone_pro_and_the_burst_get_the_switch_and_frames_only() {
    for pid in [KONE_PRO, BURST_CORE, BURST_PRO] {
        let bench = Bench::new();
        let mut m = bench.open(pid, NO_WAIT);
        m.start().unwrap();
        m.write_frame(&all(pid, HALF_RED)).unwrap();
        m.stop().unwrap();
        let frame = messages::frame(mouse(pid).kind, &all(pid, HALF_RED));
        assert_eq!(
            bench.trail(),
            vec![Step::Feature(hex(SWITCH_ON)), Step::Feature(frame), Step::Feature(hex(SWITCH_OFF))],
            "{pid:04x}"
        );
    }
}

#[test]
fn the_answers_of_the_aimo_s_reads_change_nothing() {
    // Failed or odd answers, or none: the frames go on; only an unplugged mouse is an
    // error.
    for answer in [Answer::Fail, Answer::Bytes("0D 03 01"), Answer::Bytes("00")] {
        let bench = Bench::new();
        bench.steady(0x00, answer.clone());
        bench.steady(0x0D, answer.clone());
        let mut m = bench.open(AIMO, NO_WAIT);
        m.start().unwrap();
        m.write_frame(&all(AIMO, HALF_GREEN)).unwrap();
        m.write_frame(&all(AIMO, HALF_BLUE)).unwrap();
        let features = bench.trail().into_iter().filter(|s| matches!(s, Step::Feature(_))).count();
        assert_eq!(features, 3, "{answer:?}");
    }
    let bench = Bench::new();
    bench.steady(0x00, Answer::Gone);
    let mut m = bench.open(AIMO, NO_WAIT);
    assert!(matches!(m.start(), Err(DeviceError::Disconnected)));
    assert_eq!(bench.trail(), vec![Step::Read(0x00, 3)]);
}

#[test]
fn the_xtd_reads_its_status_after_each_write_until_it_isn_t_busy() {
    let settle = Duration::from_millis(10);
    let bench = Bench::new();
    let mut m = bench.open(XTD, Timing { settle, ..NO_WAIT });
    m.start().unwrap();
    assert!(bench.trail().is_empty(), "the XTD needs nothing at Start");
    bench.queue(0x04, &[Answer::Bytes("04 03 00"), Answer::Bytes("04 03 00")]);
    m.write_frame(&all(XTD, ORANGE)).unwrap();
    let timed = bench.timed();
    let steps: Vec<Step> = timed.iter().map(|(_, s)| s.clone()).collect();
    let live = hex("10 10 02 01 FF 80 00 FF 80 00 FF 80 00 FF 80 00");
    assert_eq!(steps, vec![Step::Feature(live), Step::Read(0x04, 3), Step::Read(0x04, 3), Step::Read(0x04, 3)]);
    // 110 ms, then 110 ms longer each time (here 10, 20, 30 ms).
    for (i, wait) in [(1, 10), (2, 20), (3, 30)] {
        assert!(timed[i].0 - timed[i - 1].0 >= Duration::from_millis(wait), "{i}");
    }
}

#[test]
fn the_xtd_s_waits_are_17_4_s() {
    let timing = Timing::real(mouse(XTD));
    assert_eq!(timing.settle, Duration::from_millis(110));
    let waits: Vec<u64> = xtd_waits(timing.settle).map(|d| d.as_millis() as u64).collect();
    assert_eq!(waits, [220, 330, 440, 550, 660]);
    assert_eq!(XTD_READS, waits.len() + 1);
    // A mouse that stays busy gets that many reads, then the next frame.
    let (mut m, bench) = started(XTD);
    bench.steady(0x04, Answer::Bytes("04 03 00"));
    m.write_frame(&all(XTD, HALF_RED)).unwrap();
    assert_eq!(bench.trail().iter().filter(|s| **s == Step::Read(0x04, 3)).count(), XTD_READS);
    // Errors and statuses that can't be read end the wait at once.
    for answer in [Answer::Bytes("04 02 00"), Answer::Bytes("04 00 00"), Answer::Fail, Answer::Bytes("99")] {
        let (mut m, bench) = started(XTD);
        bench.steady(0x04, answer.clone());
        m.write_frame(&all(XTD, HALF_RED)).unwrap();
        assert_eq!(bench.trail().len(), 2, "{answer:?}");
    }
    let (mut m, bench) = started(XTD);
    bench.steady(0x04, Answer::Gone);
    assert!(matches!(m.write_frame(&all(XTD, HALF_RED)), Err(DeviceError::Disconnected)));
}

#[test]
fn stop_and_sleep_hand_the_lighting_back() {
    for pid in [AIMO, KONE_PRO, BURST_CORE, BURST_PRO] {
        let (mut m, bench) = started(pid);
        let sleep = m.sleep_lighting();
        assert!(!sleep.off_and_dim);
        assert_eq!(sleep.effects.iter().map(|e| (e.id.as_str(), e.stored)).collect::<Vec<_>>(), [(OWN_LIGHTING, false)]);
        m.show_sleep(&SleepShow::Effect(OWN_LIGHTING)).unwrap();
        assert_eq!(bench.trail(), vec![Step::Feature(hex(SWITCH_OFF))], "{pid:04x}");
        // Nothing more to give back.
        m.stop().unwrap();
        assert_eq!(bench.trail().len(), 1);
        assert!(m.show_sleep(&SleepShow::Effect("rainbow")).is_err());
    }
    let (mut m, bench) = started(XTD);
    m.write_frame(&all(XTD, HALF_RED)).unwrap();
    bench.clear();
    m.show_sleep(&SleepShow::Effect(OWN_LIGHTING)).unwrap();
    assert_eq!(bench.trail(), vec![Step::Feature(messages::give_back()), Step::Read(0x04, 3)]);
}

#[test]
fn nothing_is_handed_back_that_wasn_t_taken() {
    // Never started: nothing at all.
    for pid in [AIMO, KONE_PRO, XTD] {
        let bench = Bench::new();
        let mut m = bench.open(pid, NO_WAIT);
        m.stop().unwrap();
        assert!(bench.trail().is_empty(), "{pid:04x}");
    }
    // The XTD got no colours since Start: no give-back.
    let (mut m, bench) = started(XTD);
    m.stop().unwrap();
    assert!(bench.trail().is_empty());
    // A colour write that failed may have been taken: it is given back.
    let (mut m, bench) = started(XTD);
    bench.0.lock().unwrap().refusing = true;
    assert!(m.write_frame(&all(XTD, HALF_RED)).is_err());
    bench.0.lock().unwrap().refusing = false;
    bench.clear();
    m.stop().unwrap();
    assert_eq!(bench.trail()[0], Step::Feature(messages::give_back()));
}

#[test]
fn frames_before_start_wait_for_it_and_go_out_again_after_a_new_start() {
    let bench = Bench::new();
    let mut m = bench.open(KONE_PRO, NO_WAIT);
    m.write_frame(&all(KONE_PRO, HALF_RED)).unwrap();
    assert!(bench.trail().is_empty());
    m.start().unwrap();
    let frame = Step::Feature(messages::frame(Kind::Short(2), &all(KONE_PRO, HALF_RED)));
    assert_eq!(bench.trail(), vec![Step::Feature(hex(SWITCH_ON)), frame.clone()]);
    m.stop().unwrap();
    bench.clear();
    // A wake: Start again, with the last colours.
    m.start().unwrap();
    assert_eq!(bench.trail(), vec![Step::Feature(hex(SWITCH_ON)), frame]);
}

// ---------------------------------------------------------------------------
// 17.5: pace

#[test]
fn frames_go_out_only_when_they_change() {
    for pid in [AIMO, KONE_PRO, XTD] {
        let (mut m, bench) = started(pid);
        m.write_frame(&all(pid, HALF_RED)).unwrap();
        let once = bench.trail().len();
        m.write_frame(&all(pid, HALF_RED)).unwrap();
        assert_eq!(bench.trail().len(), once, "{pid:04x}");
        // Unless the service asks for it again.
        m.forget_shown();
        m.write_frame(&all(pid, HALF_RED)).unwrap();
        assert_eq!(bench.trail().len(), 2 * once, "{pid:04x}");
    }
}

#[test]
fn the_pace_is_17_5_s() {
    for pid in [AIMO, AIMO_16K, KONE_PRO, BURST_CORE, BURST_PRO] {
        let bench = Bench::new();
        let m = bench.open(pid, NO_WAIT);
        assert_eq!(m.capabilities().output.max_fps(), Some(20.0), "{pid:04x}");
        assert_eq!(Timing::real(mouse(pid)).frame_gap, Duration::from_millis(50));
        assert_eq!(m.resend(), Resend::DEFAULT);
    }
    let bench = Bench::new();
    let m = bench.open(XTD, NO_WAIT);
    assert_eq!(m.capabilities().output.max_fps(), Some(XTD_FPS));
    // A few a second: 17.5 allows about 9 at most.
    assert_eq!(XTD_FPS, 4.0);
    assert_eq!(Timing::real(mouse(XTD)).frame_gap, Duration::from_millis(250));
    assert_eq!(m.resend(), Resend::SLOW);
    assert_eq!(m.capabilities().keepalive_ms, None);
    // Two frames are at least the frame gap apart.
    let gap = Duration::from_millis(15);
    let bench = Bench::new();
    let mut m = bench.open(KONE_PRO, Timing { frame_gap: gap, ..NO_WAIT });
    m.start().unwrap();
    m.write_frame(&all(KONE_PRO, HALF_RED)).unwrap();
    m.write_frame(&all(KONE_PRO, HALF_GREEN)).unwrap();
    let timed = bench.timed();
    assert_eq!(timed.len(), 3);
    assert!(timed[2].0 - timed[1].0 >= gap);
}

#[test]
fn only_feature_reports_go_out() {
    for &Model { pid, .. } in MICE {
        let (mut m, bench) = started(pid);
        m.write_frame(&all(pid, ORANGE)).unwrap();
        m.stop().unwrap();
        assert_eq!(bench.0.lock().unwrap().other, 0, "{pid:04x}");
    }
}

#[test]
fn a_frame_of_the_wrong_size_is_refused() {
    let (mut m, bench) = started(AIMO);
    assert!(m.write_frame(&[HALF_RED; 10]).is_err());
    assert!(m.write_frame(&[HALF_RED; 12]).is_err());
    assert!(bench.trail().is_empty());
}

// ---------------------------------------------------------------------------
// 17.6: layout; 17.8: other programs

#[test]
fn the_zones_are_17_6_s() {
    let zones = |pid| {
        let bench = Bench::new();
        let m = bench.open(pid, NO_WAIT);
        m.zones().iter().map(|z| (z.name.clone(), z.led_count)).collect::<Vec<_>>()
    };
    let named = |list: &[(&str, usize)]| list.iter().map(|&(n, c)| (n.to_string(), c)).collect::<Vec<_>>();
    let aimo = named(&[("Scroll wheel", 1), ("Left strip", 4), ("Right strip", 4), ("Lower left", 1), ("Lower right", 1)]);
    assert_eq!(zones(AIMO), aimo);
    assert_eq!(zones(AIMO_16K), aimo);
    assert_eq!(zones(KONE_PRO), named(&[("Left button", 1), ("Right button", 1)]));
    assert_eq!(zones(BURST_PRO), named(&[("Scroll wheel", 1), ("Logo", 1)]));
    assert_eq!(zones(BURST_CORE), named(&[("Scroll wheel", 1)]));
    // Question M5: nobody knows where; named in the order of the message.
    assert_eq!(zones(XTD), named(&[("Zone 1", 1), ("Zone 2", 1), ("Zone 3", 1), ("Zone 4", 1)]));
    for m in MICE {
        let leds = match m.kind {
            Kind::Aimo => 11,
            Kind::Short(n) => usize::from(n),
            Kind::Xtd => 4,
        };
        assert_eq!(m.leds(), leds, "{}", m.name);
    }
}

#[test]
fn the_notes_ask_to_close_the_makers_programs() {
    for &Model { pid, .. } in MICE {
        let bench = Bench::new();
        let notes = bench.open(pid, NO_WAIT).capabilities().notes;
        assert!(notes.iter().any(|n| n.contains("Swarm II") && n.contains("ROCCAT Swarm")), "{pid:04x}");
        assert!(notes[0].starts_with("Untested. Candela saves nothing on the mouse"), "{pid:04x}");
        // Only the XTD's say Talk FX (the reader's page, section 2.2).
        assert_eq!(notes.iter().any(|n| n.contains("Talk FX")), pid == XTD, "{pid:04x}");
    }
}

// ---------------------------------------------------------------------------
// 17.7: forbidden

/// A report of `len` bytes starting with `start`, the rest zeros.
fn report(start: &[u8], len: usize) -> Vec<u8> {
    let mut v = start.to_vec();
    v.resize(len, 0);
    v
}

/// Everything 17.7 lists, in forms the sources use, and look-alikes of the allowed
/// messages.
fn forbidden() -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    // The stored profiles: Burst, Kone Pro, Kone XP, Kone XTD, Kova.
    for len in [63, 69, 174, 43, 28] {
        out.push(report(&[0x06, len as u8, 0x00, 0x01], len));
    }
    // Buttons and macros.
    out.push(report(&[0x07, 0x4D, 0x00], 77));
    out.push(report(&[0x08, 0x00, 0x00, 0x01], 2002));
    // Page selectors: E's for every profile, O's.
    for profile in 0..5 {
        out.push(hex(&format!("04 {profile:02X} 80 04")));
        out.push(hex(&format!("04 {profile:02X} 90 04")));
        out.push(hex(&format!("04 {profile:02X} 80 00")));
        out.push(hex(&format!("04 {profile:02X} 90 00")));
        out.push(hex(&format!("04 {profile:02X} 80 FF")));
    }
    // The device state, the Kova's memory write, firmware.
    out.push(hex("0E 03 01"));
    out.push(report(&[0x0D, 0x04, 0x04], 1028));
    for id in [0x1A, 0x1B, 0x1C] {
        out.push(report(&[id, 0x00, 0x01], 8));
    }
    // E's 09 08 01 to the Kova, the sensor settings, the profile choice.
    out.push(report(&[0x09, 0x08, 0x01], 8));
    out.push(report(&[0x0F, 0x07, 0x01], 7));
    out.push(hex("05 04 01 05"));
    // The Burst Pro Air's lighting and effect messages.
    out.push(report(&[0x06, 0x01, 0x4C, 0x06, 0x14, 0x01, 0xFF, 0x80, 0x00, 0x00], 30));
    out.push(report(&[0x06, 0x01, 0x4C, 0x06, 0x06, 0x01, 0x05, 0x64, 0x0F], 30));
    // R's other forms of the 0x10 report: the XTD's effects off, the Kova's colour.
    out.push(report(&[0x10, 0x10, 0xFF, 0xFF, 0xFF, 0x00], 16));
    out.push(hex("10 10 FF FF FF 01 03 01 01 02 80 00 00 00 00 00"));
    out.push(hex("10 10 00 00 00 01 03 01 01 02 80 00 00 00 00 00"));
    // Switches that aren't the two: the keyboards' 5-byte one, other bytes.
    for bad in ["0E 05 01 00 00", "0E 06 01 02 00 FF", "0E 06 00 01 00 FF", "0E 06 01 01 00 00", "0E 06 01 01 01 FF"] {
        out.push(hex(bad));
    }
    out.push(report(&hex(SWITCH_ON), 7));
    out.push(Vec::new());
    out
}

/// A gate as it stands while the mouse is lit: the switch on.
fn lit_gate(kind: Kind) -> Gate {
    let mut gate = Gate::new(Some(kind));
    if kind != Kind::Xtd {
        gate.sent(&messages::switch(true));
    }
    gate
}

#[test]
fn the_gate_refuses_everything_17_7_forbids() {
    for kind in [Kind::Aimo, Kind::Short(1), Kind::Short(2), Kind::Xtd] {
        let gate = lit_gate(kind);
        for bytes in forbidden() {
            assert!(gate.check(&bytes).is_err(), "{kind:?} let {:02X?} through", &bytes[..bytes.len().min(8)]);
        }
    }
    // The XTD takes no switch and no frame of the others; they take none of its, with
    // the switch on or off.
    let xtd = lit_gate(Kind::Xtd);
    for bytes in [messages::switch(true), messages::switch(false), messages::frame(Kind::Short(2), &[HALF_RED; 2])] {
        assert!(xtd.check(&bytes).is_err());
    }
    for kind in [Kind::Aimo, Kind::Short(1), Kind::Short(2)] {
        for gate in [lit_gate(kind), Gate::new(Some(kind))] {
            assert!(gate.check(&messages::give_back()).is_err(), "{kind:?}");
            assert!(gate.check(&messages::frame(Kind::Xtd, &[HALF_RED; 4])).is_err(), "{kind:?}");
        }
    }
}

#[test]
fn the_gate_passes_only_the_model_s_own_frames() {
    let aimo = lit_gate(Kind::Aimo);
    assert!(aimo.check(&messages::frame(Kind::Aimo, &[ORANGE; 11])).is_ok());
    // E's brightness in the fourth byte, another model's frame, a wrong length.
    let mut bright = messages::frame(Kind::Aimo, &[ORANGE; 11]);
    bright[5] = 0xFF;
    assert!(aimo.check(&bright).is_err());
    assert!(aimo.check(&messages::frame(Kind::Short(2), &[ORANGE; 2])).is_err());
    assert!(aimo.check(&report(&[0x0D, 0x2E], 47)).is_err());
    assert!(aimo.check(&report(&[0x0D, 0x2D], 46)).is_err());
    // Colour past the model's LEDs.
    let core = lit_gate(Kind::Short(1));
    let pro = lit_gate(Kind::Short(2));
    let two = messages::frame(Kind::Short(2), &[ORANGE; 2]);
    assert!(pro.check(&two).is_ok());
    assert!(core.check(&two).is_err());
    assert!(core.check(&messages::frame(Kind::Short(1), &[ORANGE])).is_ok());
    assert!(pro.check(&padded("0D 0B 00 00 00 00 00 00 01", 11)).is_err());
    // The XTD's colour bytes are free; its header isn't.
    let xtd = lit_gate(Kind::Xtd);
    assert!(xtd.check(&messages::frame(Kind::Xtd, &[ORANGE; 4])).is_ok());
    assert!(xtd.check(&messages::give_back()).is_ok());
    assert!(xtd.check(&report(&[0x10, 0x10, 0x02, 0x01], 17)).is_err());
    assert!(xtd.check(&report(&[0x10, 0x10, 0x02, 0x00], 16)).is_err());
    assert!(xtd.check(&report(&[0x10, 0x10, 0x00, 0xFF, 0x01], 16)).is_err());
    // Byte 2 other than 02 with byte 3 01: the Kova layout's shift key, lock or aim
    // key, or no form at all (the reader's page, section 2.2).
    for byte_2 in [0x00, 0x01, 0x03, 0xFF] {
        assert!(xtd.check(&report(&[0x10, 0x10, byte_2, 0x01, 0xFF, 0x80, 0x00], 16)).is_err(), "{byte_2:02X}");
    }
    // The give-back is exactly 10 10 00 FF and zeros.
    assert!(xtd.check(&report(&[0x10, 0x10, 0x00, 0xFF], 15)).is_err());
    assert!(xtd.check(&report(&[0x10, 0x10, 0x00, 0x00], 16)).is_err());
}

#[test]
fn frames_pass_only_while_the_switch_is_on() {
    for kind in [Kind::Aimo, Kind::Short(2)] {
        let leds = if kind == Kind::Aimo { 11 } else { 2 };
        let frame = messages::frame(kind, &vec![HALF_RED; leds]);
        let mut gate = Gate::new(Some(kind));
        assert!(gate.check(&frame).is_err(), "before the switch");
        gate.sent(&messages::switch(true));
        assert!(gate.check(&frame).is_ok());
        gate.sent(&messages::switch(false));
        assert!(gate.check(&frame).is_err(), "after the switch off");
    }
    // Through the device: a frame after Stop doesn't reach the mouse.
    let (mut m, bench) = started(KONE_PRO);
    m.stop().unwrap();
    bench.clear();
    let e = m.port.send(&messages::frame(Kind::Short(2), &[HALF_RED; 2])).unwrap_err();
    assert!(e.to_string().contains("the switch isn't on"), "{e}");
    assert!(bench.trail().is_empty());
}

#[test]
fn only_the_first_source_s_reads_pass() {
    let aimo = Gate::new(Some(Kind::Aimo));
    assert!(aimo.check_read(0x00, 3).is_ok());
    assert!(aimo.check_read(0x0D, 3).is_ok());
    for (id, len) in [(0x00, 4), (0x0D, 46), (0x04, 4), (0x04, 3), (0x05, 4), (0x06, 69), (0x09, 9), (0xA1, 5), (0x0E, 6)] {
        assert!(aimo.check_read(id, len).is_err(), "{id:02X} {len}");
    }
    let xtd = Gate::new(Some(Kind::Xtd));
    assert!(xtd.check_read(0x04, 3).is_ok());
    for (id, len) in [(0x04, 4), (0x00, 3), (0x0D, 3), (0x09, 6), (0x10, 16), (0x06, 43)] {
        assert!(xtd.check_read(id, len).is_err(), "{id:02X} {len}");
    }
    for kind in [Kind::Short(1), Kind::Short(2)] {
        let gate = Gate::new(Some(kind));
        for (id, len) in [(0x00, 3), (0x0D, 3), (0x04, 4), (0x04, 3), (0x09, 9)] {
            assert!(gate.check_read(id, len).is_err(), "{kind:?} {id:02X} {len}");
        }
    }
    // Through the device: a refused read doesn't reach the mouse.
    let (mut m, bench) = started(KONE_PRO);
    assert!(m.port.get(0x06, 69).is_err());
    assert!(bench.trail().is_empty());
}

#[test]
fn a_gate_for_no_known_mouse_passes_nothing() {
    let mut gate = Gate::new(None);
    gate.sent(&messages::switch(true));
    for bytes in [messages::switch(true), messages::frame(Kind::Aimo, &[HALF_RED; 11]), messages::give_back()] {
        assert!(gate.check(&bytes).is_err());
    }
    assert!(gate.check_read(0x04, 3).is_err());
}

// ---------------------------------------------------------------------------
// 17.1 and 17.2: which mice, which collection

#[test]
fn the_entries_are_the_lead_s_six_mice() {
    let ids: Vec<(u16, &str)> = ENTRIES.iter().map(|e| (e.pid.unwrap(), e.name)).collect();
    assert_eq!(
        ids,
        [
            (AIMO, "Kone AIMO"),
            (AIMO_16K, "Kone AIMO 16K"),
            (KONE_PRO, "Kone Pro"),
            (BURST_CORE, "Burst Core"),
            (BURST_PRO, "Burst Pro"),
            (XTD, "Kone XTD"),
        ]
    );
    for e in &ENTRIES {
        assert_eq!((e.driver, e.vendor, e.vid), (DRIVER, "ROCCAT", ROCCAT));
        // Any collection: the descriptor decides, not an interface number (17.2).
        assert_eq!((e.interface, e.usage_page, e.usage, e.collection), (None, None, None, None));
        assert!(e.experimental);
        let pid = e.pid.unwrap();
        assert!(models::never_open(ROCCAT, pid).is_none());
        assert!(models::find(ROCCAT, pid).is_none(), "not a keyboard");
        assert_eq!(find(ROCCAT, pid).unwrap().name, e.name);
        assert!(find(TURTLE_BEACH, pid).is_none());
    }
    assert_eq!(mouse(AIMO).kind, Kind::Aimo);
    assert_eq!(mouse(AIMO_16K).kind, Kind::Aimo);
    assert_eq!(mouse(KONE_PRO).kind, Kind::Short(2));
    assert_eq!(mouse(BURST_PRO).kind, Kind::Short(2));
    assert_eq!(mouse(BURST_CORE).kind, Kind::Short(1));
    assert_eq!(mouse(XTD).kind, Kind::Xtd);
}

#[test]
fn the_mice_left_out_are_never_opened_and_say_why() {
    let reasons = [
        (0x2C8B, "Kone XP mouse: no source lights it with the switch and frames alone"),
        (0x2CEE, "Kova mouse: its live colour comes from one source only"),
        (0x2CEF, "Kova mouse: its live colour comes from one source only"),
        (0x2CF0, "Kova mouse: its live colour comes from one source only"),
        (0x2CA6, "Burst Pro Air mouse: nobody knows whether its colour report is stored"),
    ];
    for (pid, why) in reasons {
        let said = models::never_open(ROCCAT, pid).unwrap();
        assert!(said.contains(why) && said.ends_with("Candela never opens it"), "{said}");
        assert!(find(ROCCAT, pid).is_none());
        assert!(!crate::roccat::SUPPORTED.iter().any(|e| e.pid == Some(pid)));
        assert!(crate::roccat::admit(ROCCAT, pid).is_err());
        assert!(NEVER_OPEN.iter().any(|&(v, p, _)| (v, p) == (ROCCAT, pid)));
    }
    assert!(models::never_open(ROCCAT, 0x2C8B).unwrap().contains("page selector"));
    assert!(models::never_open(ROCCAT, 0x2CEE).unwrap().contains("mouse's own settings"));
}

#[test]
fn the_collection_is_the_one_that_declares_the_model_s_reports() {
    let feature = |id, len| (Report::Feature, id, len);
    let aimo = collection(0x000B, 0x0000, &[feature(0x0E, 6), feature(0x0D, 46), feature(0x04, 4)]);
    let short = collection(0xFF01, 0x0001, &[feature(0x0E, 6), feature(0x0D, 11), feature(0x06, 69)]);
    let xtd = collection(0x000B, 0x0000, &[feature(0x10, 16), feature(0x04, 3)]);
    let pointer = collection(0x0001, 0x0002, &[(Report::Input, 1, 8)]);
    assert!(takes(mouse(AIMO), &aimo).is_ok());
    assert!(takes(mouse(AIMO_16K), &aimo).is_ok());
    for pid in [KONE_PRO, BURST_CORE, BURST_PRO] {
        assert!(takes(mouse(pid), &short).is_ok());
        assert!(takes(mouse(pid), &aimo).is_err(), "a frame of 46 bytes isn't theirs");
    }
    assert!(takes(mouse(AIMO), &short).is_err(), "a frame of 11 bytes isn't the AIMO's");
    assert!(takes(mouse(XTD), &xtd).is_ok());
    for desc in [&aimo, &short, &pointer] {
        assert!(takes(mouse(XTD), desc).is_err());
    }
    // A report missing, or of another length.
    for desc in [
        collection(0x000B, 0x0000, &[feature(0x0D, 46)]),
        collection(0x000B, 0x0000, &[feature(0x0E, 5), feature(0x0D, 46)]),
        collection(0x000B, 0x0000, &[feature(0x0E, 6), feature(0x0D, 45)]),
        collection(0x000B, 0x0000, &[(Report::Output, 0x0E, 6), feature(0x0D, 46)]),
        pointer.clone(),
        Vec::new(),
    ] {
        let e = takes(mouse(AIMO), &desc).unwrap_err();
        assert!(e.contains("feature reports"), "{e}");
    }
    let e = takes(mouse(XTD), &collection(0x000B, 0x0000, &[feature(0x10, 15)])).unwrap_err();
    assert_eq!(e, "no collection of it declares the feature reports 10 of 16 bytes");
    // On Linux the mouse's interface is one node, its collections in one descriptor.
    let node: Vec<u8> = [pointer, aimo].concat();
    assert!(takes(mouse(AIMO), &node).is_ok());
}

#[test]
fn a_mouse_is_named_after_the_collection_detection_matched() {
    // A Kone Pro on Linux: one node per interface, its lighting on interface 3 (O) or
    // 2 (E). Detection matches the first node it lists and gives the settings that
    // node's ids (`crate::Detected::ids`); `open` names the mouse after the same node
    // (`info`), not the one it talks to, so a Kone Pro that couldn't be opened is still
    // known as the one the user turned off or handed to Swarm.
    let node = |n: i32, page: u16, usage: u16| {
        let path = format!("/dev/hidraw{}", 7 + n);
        (n as usize, crate::Interface::new(ROCCAT, KONE_PRO, n, page, usage, &path), path)
    };
    let listed = vec![node(0, 0x0001, 0x0002), node(1, 0x0001, 0x0006), node(2, 0x000C, 0x0001), node(3, 0xFF01, 0x0001)];
    let opts = crate::DetectOptions { experimental: true, ..Default::default() };
    let planned: Vec<_> = crate::plan(&listed, |_: usize| "one mouse".to_string(), &crate::Matcher::new(&[]), &opts)
        .into_iter()
        .filter(|(_, m, _)| m.open_as.driver == DRIVER)
        .collect();
    assert_eq!(planned.len(), 1);
    let (matched, entry, at) = (planned[0].0, planned[0].1.entry, planned[0].2);
    assert_eq!((matched, entry.name, at), (0, "Kone Pro", "/dev/hidraw7"));
    let places: Vec<_> = listed.iter().map(|(_, i, _)| (i.number, i.usage_page, i.usage)).collect();
    assert_eq!(crate::roccat::named_index(false, &places, matched), matched);
}
