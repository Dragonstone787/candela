//! Tests against the golden packets (section 13), the forbidden list (section 11),
//! the ids of section 2, the layouts of section 9, the limits of section 8 and the
//! sequences of section 7, on the crate's own mock of the two collections.

use super::gate::Gate;
use super::layout;
use super::models::{self, Board, Family, Lighting, MODELS, NEVER_OPEN, ROCCAT, TURTLE_BEACH};
use super::protocol::{self, Out, Status};
use super::*;
use std::collections::{HashMap, VecDeque};

const NO_WAIT: Timing = Timing {
    busy: Duration::ZERO,
    retry: Duration::ZERO,
    after_switch: Duration::ZERO,
    after_first: Duration::ZERO,
    frame_gap: Duration::ZERO,
};

const RED: Rgb = Rgb::new(0xFF, 0, 0);
const GREEN: Rgb = Rgb::new(0, 0xFF, 0);
const BLUE: Rgb = Rgb::new(0, 0, 0xFF);

/// Bytes from hex text: "A1 01 40".
fn hex(s: &str) -> Vec<u8> {
    s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
}

/// A 64-byte golden output report as hidapi writes it: the leading zero, the
/// bytes given, zeros to the end.
fn output(start: &[u8]) -> Vec<u8> {
    let mut v = vec![0u8; 65];
    v[1..1 + start.len()].copy_from_slice(start);
    v
}

/// A feature report: `id`, then `fill`, zeros to `len`.
fn feature(id: u8, len: usize, fill: &[u8]) -> Out {
    let mut v = vec![0u8; len.max(1)];
    v[0] = id;
    for (i, b) in fill.iter().enumerate() {
        if let Some(slot) = v.get_mut(1 + i) {
            *slot = *b;
        }
    }
    Out::Feature(v)
}

fn model(vid: u16, pid: u16) -> &'static Model {
    models::find(vid, pid).unwrap()
}

const MAGMA: (u16, u16) = (ROCCAT, 0x3124);
const TB_MAGMA: (u16, u16) = (TURTLE_BEACH, 0x5024);
const MAGMA_MINI: (u16, u16) = (ROCCAT, 0x69A0);
const PYRO: (u16, u16) = (ROCCAT, 0x314C);
const VULCAN_PRO: (u16, u16) = (ROCCAT, 0x30F7);
const VULCAN_TKL_PRO: (u16, u16) = (ROCCAT, 0x311A);
const VULCAN_TKL_PRO_JIS: (u16, u16) = (ROCCAT, 0x3167);
const VULCAN_II: (u16, u16) = (ROCCAT, 0x2F4E);
const TB_VULCAN_II: (u16, u16) = (TURTLE_BEACH, 0x501B);
const VULCAN_II_MAX: (u16, u16) = (ROCCAT, 0x2EE2);
const TB_VULCAN_II_MAX: (u16, u16) = (TURTLE_BEACH, 0x501C);
const VULCAN_II_MINI: (u16, u16) = (ROCCAT, 0x2F09);
const TB_VULCAN_II_TKL_PRO: (u16, u16) = (TURTLE_BEACH, 0x5001);
/// Generation 1.
const VULCAN_100: (u16, u16) = (ROCCAT, 0x307A);
const VULCAN_120: (u16, u16) = (ROCCAT, 0x3098);
const VULCAN_TKL: (u16, u16) = (ROCCAT, 0x2FEE);
const FIRST_IDS: [(u16, u16); 3] = [VULCAN_100, VULCAN_120, VULCAN_TKL];

/// Golden packet 3: a French Magma, firmware 1.06.
const MAGMA_INFO: &str = "09 09 6A 65 64 01 03 00 00";
/// Section 4: a German Vulcan II, firmware 1.09.
const VULCAN_II_INFO: &str = "09 09 6D 65 65 00 01 00 01";
/// The same with firmware 1.16.
const VULCAN_II_INFO_116: &str = "09 09 74 65 65 00 01 00 01";

// ---------------------------------------------------------------------------
// The mock

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Control,
    Colour,
}

/// One thing the driver did to the keyboard.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Step {
    Feature(Vec<u8>),
    Output(Vec<u8>),
    /// A feature report read: its id and the buffer's length.
    Read(u8, usize),
}

/// What one read of a report answers.
#[derive(Clone, Debug)]
enum Answer {
    Bytes(Vec<u8>),
    Fail,
    Gone,
}

#[derive(Default)]
struct Shared {
    trail: Vec<(Instant, Side, Step)>,
    /// Answers for the next reads of a report; when none is left, `steady`.
    queued: HashMap<u8, VecDeque<Answer>>,
    steady: HashMap<u8, Vec<u8>>,
    /// Feature reports whose writes fail.
    refused: Vec<u8>,
    /// Interrupt reads and input reports asked for, on either collection.
    input: usize,
}

/// The crate's own mock of the keyboard's two collections: it answers reads by
/// report id and records everything, in order, with the collection it went to.
#[derive(Clone)]
struct Probe {
    side: Side,
    shared: Arc<Mutex<Shared>>,
    /// Refuses reads into fewer than 9 bytes, as Windows may (section 3).
    refuse_short: bool,
}

impl Probe {
    fn log(&self, step: Step) {
        self.shared.lock().unwrap().trail.push((Instant::now(), self.side, step));
    }
}

impl HidIo for Probe {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        self.log(Step::Output(data.to_vec()));
        Ok(data.len())
    }

    fn read_timeout(&mut self, _buf: &mut [u8], _timeout_ms: i32) -> DeviceResult<usize> {
        self.shared.lock().unwrap().input += 1;
        Err(DeviceError::Timeout)
    }

    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        self.log(Step::Feature(data.to_vec()));
        if self.shared.lock().unwrap().refused.contains(&data[0]) {
            return Err(DeviceError::Io("Broken pipe (os error 32)".into()));
        }
        Ok(())
    }

    fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        let id = buf[0];
        self.log(Step::Read(id, buf.len()));
        if self.refuse_short && buf.len() < 9 {
            return Err(DeviceError::Io("The parameter is incorrect. (os error 87)".into()));
        }
        let mut s = self.shared.lock().unwrap();
        let queued = s.queued.get_mut(&id).and_then(VecDeque::pop_front);
        let answer = queued.or_else(|| s.steady.get(&id).cloned().map(Answer::Bytes));
        match answer {
            Some(Answer::Bytes(r)) => {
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
        self.shared.lock().unwrap().input += 1;
        Err(DeviceError::Timeout)
    }
}

/// A keyboard on the bench: the mock, a manual clock and how the link reads.
struct Rig {
    shared: Arc<Mutex<Shared>>,
    clock: Arc<Mutex<Instant>>,
    refuse_short: bool,
    wide: bool,
    /// This run of the service's memory of the profiles written (section 11.1).
    replaced: Replaced,
}

impl Rig {
    /// A keyboard that answers ready, switch off and this information.
    fn new(info: &str) -> Self {
        let rig = Self {
            shared: Arc::default(),
            clock: Arc::new(Mutex::new(Instant::now())),
            refuse_short: false,
            wide: false,
            replaced: Replaced::default(),
        };
        rig.steady(0x04, "04 01 00 00");
        rig.steady(0x0E, "0E 05 00 00 00");
        rig.steady(0x09, info);
        // Section 6's example: the third of five profiles.
        rig.steady(0x05, "05 04 02 05");
        rig
    }

    fn steady(&self, id: u8, reply: &str) {
        self.shared.lock().unwrap().steady.insert(id, hex(reply));
    }

    fn queue(&self, id: u8, answers: &[Answer]) {
        self.shared.lock().unwrap().queued.entry(id).or_default().extend(answers.iter().cloned());
    }

    fn probe(&self, side: Side) -> Probe {
        Probe {
            side,
            shared: self.shared.clone(),
            refuse_short: self.refuse_short,
        }
    }

    fn open_with(&self, (vid, pid): (u16, u16), timing: Timing) -> DeviceResult<Roccat<Probe>> {
        let link = Link::new(self.probe(Side::Control), self.probe(Side::Colour), Gate::new(vid, pid), self.wide);
        let meta = Meta {
            id: format!("roccat:{vid:04x}:{pid:04x}:test"),
            location: "test".into(),
            serial: None,
        };
        Roccat::connect(link, model(vid, pid), meta, timing, Clock(Some(self.clock.clone())), self.replaced.clone())
    }

    fn open(&self, ids: (u16, u16)) -> Roccat<Probe> {
        self.open_with(ids, NO_WAIT).unwrap()
    }

    fn advance(&self, d: Duration) {
        *self.clock.lock().unwrap() += d;
    }

    fn timed(&self) -> Vec<(Instant, Side, Step)> {
        self.shared.lock().unwrap().trail.clone()
    }

    fn trail(&self) -> Vec<Step> {
        self.timed().into_iter().map(|(_, _, s)| s).collect()
    }

    fn clear(&self) {
        self.shared.lock().unwrap().trail.clear();
    }

    fn outputs(&self) -> Vec<Vec<u8>> {
        self.trail()
            .into_iter()
            .filter_map(|s| match s {
                Step::Output(b) => Some(b),
                _ => None,
            })
            .collect()
    }

    fn features(&self) -> Vec<Vec<u8>> {
        self.trail()
            .into_iter()
            .filter_map(|s| match s {
                Step::Feature(b) => Some(b),
                _ => None,
            })
            .collect()
    }

    fn reads(&self) -> Vec<(u8, usize)> {
        self.trail()
            .into_iter()
            .filter_map(|s| match s {
                Step::Read(id, len) => Some((id, len)),
                _ => None,
            })
            .collect()
    }

    fn input(&self) -> usize {
        self.shared.lock().unwrap().input
    }
}

fn info_for(ids: (u16, u16)) -> &'static str {
    match model(ids.0, ids.1).lighting {
        Lighting::Zones { .. } => MAGMA_INFO,
        Lighting::Keys(_) => VULCAN_II_INFO,
    }
}

/// An opened and started keyboard, its trail cleared.
fn started(ids: (u16, u16), info: &str) -> (Roccat<Probe>, Rig) {
    let rig = Rig::new(info);
    let mut d = rig.open(ids);
    d.start().unwrap();
    rig.clear();
    (d, rig)
}

/// The frame with LED number `led` in `colour` and everything else off.
fn one_led(d: &Roccat<Probe>, led: u16, colour: Rgb) -> Vec<Rgb> {
    let mut frame = vec![Rgb::BLACK; d.total_leds()];
    let i = d.leds.iter().position(|&l| l == led).unwrap_or_else(|| panic!("no LED {led:02X}"));
    frame[i] = colour;
    frame
}

const SWITCH_ON: &str = "0E 05 01 00 00";
const SWITCH_OFF: &str = "0E 05 00 00 00";

/// A gate with software control (live colours on generation 1) on and the frame
/// length's order known.
fn gate_on((vid, pid): (u16, u16), high_first: bool) -> Gate {
    let mut gate = Gate::new(vid, pid);
    gate.set_high_first(high_first);
    let on = if FIRST_IDS.contains(&(vid, pid)) { protocol::live(true) } else { protocol::switch(true) };
    gate.check(&on).unwrap();
    gate.sent(&on);
    gate
}

/// Both generations.
fn all_ids() -> Vec<(u16, u16)> {
    MODELS.iter().map(|m| (m.vid, m.pid)).collect()
}

/// Generation 2.
fn second_ids() -> Vec<(u16, u16)> {
    all_ids().into_iter().filter(|ids| !FIRST_IDS.contains(ids)).collect()
}

// ---------------------------------------------------------------------------
// Section 13: golden packets

#[test]
fn golden_1_and_2_the_switch() {
    assert_eq!(protocol::switch(true), Out::Feature(hex(SWITCH_ON)));
    assert_eq!(protocol::switch(false), Out::Feature(hex(SWITCH_OFF)));
    // And they are what start and stop send, on every model.
    for ids in second_ids() {
        let rig = Rig::new(info_for(ids));
        let mut d = rig.open(ids);
        d.start().unwrap();
        d.stop().unwrap();
        assert_eq!(rig.features(), vec![hex(SWITCH_ON), hex(SWITCH_OFF)], "{ids:04x?}");
    }
}

#[test]
fn golden_3_information_replies() {
    let french = protocol::info(&hex(MAGMA_INFO)).unwrap();
    assert_eq!(french.firmware, 106);
    assert_eq!(french.version(), "1.06");
    assert_eq!(protocol::magma_layout(&french), "ISO, French");
    let tb = protocol::info(&hex("09 09 6C 65 64 01 09 00 00")).unwrap();
    assert_eq!(tb.firmware, 108);
    assert_eq!(tb.version(), "1.08");
    assert_eq!(protocol::magma_layout(&tb), "ISO, language code 9");
    // The device shows the version.
    let rig = Rig::new(MAGMA_INFO);
    let d = rig.open(MAGMA);
    assert_eq!(d.info().firmware.as_deref(), Some("1.06"));
    assert_eq!(rig.reads()[0], (0x09, 9));
}

#[test]
fn golden_4_status_replies() {
    assert_eq!(protocol::status(&hex("04 01 00 00")), Some(Status::Ready));
    assert_eq!(protocol::status(&hex("04 03 00 00")), Some(Status::Busy));
}

#[test]
fn golden_5_switch_replies() {
    assert_eq!(protocol::switch_state(&hex(SWITCH_OFF)), Some(false));
    assert_eq!(protocol::switch_state(&hex(SWITCH_ON)), Some(true));
}

/// The Magma's frames, through the device: the five zones in their order.
fn magma_frame(colours: [Rgb; 5]) -> Vec<Vec<u8>> {
    let (mut d, rig) = started(MAGMA, MAGMA_INFO);
    d.write_frame(&colours).unwrap();
    rig.outputs()
}

#[test]
fn golden_6_magma_all_red() {
    let golden = output(&hex("A1 01 40 FF FF FF FF FF"));
    assert_eq!(magma_frame([RED; 5]), vec![golden.clone()]);
    assert_eq!(protocol::frame(model(MAGMA.0, MAGMA.1), false, &(0..5).map(|n| (n, RED)).collect::<Vec<_>>()), vec![Out::Output(golden)]);
}

#[test]
fn golden_7_magma_red_green_blue_white_off() {
    let golden = output(&hex("A1 01 40 FF 00 00 FF 00 00 FF 00 FF 00 00 00 FF FF"));
    assert_eq!(magma_frame([RED, GREEN, BLUE, Rgb::WHITE, Rgb::BLACK]), vec![golden.clone()]);
    // Red at offsets 3 to 7, green 8 to 12, blue 13 to 17.
    assert_eq!(&golden[1 + 3..1 + 8], &hex("FF 00 00 FF 00")[..]);
    assert_eq!(&golden[1 + 8..1 + 13], &hex("00 FF 00 FF 00")[..]);
    assert_eq!(&golden[1 + 13..1 + 18], &hex("00 00 FF FF 00")[..]);
}

#[test]
fn golden_8_magma_2faced() {
    let golden = output(&hex("A1 01 40 2F 2F 2F 2F 2F AC AC AC AC AC ED ED ED ED ED"));
    assert_eq!(golden.len(), 1 + 18 + 46);
    assert_eq!(magma_frame([Rgb::new(0x2F, 0xAC, 0xED); 5]), vec![golden]);
}

#[test]
fn golden_9_magma_ffcc00() {
    let golden = output(&hex("A1 01 40 FF FF FF FF FF CC CC CC CC CC 00 00 00 00 00"));
    assert_eq!(magma_frame([Rgb::new(0xFF, 0xCC, 0x00); 5]), vec![golden]);
}

#[test]
fn golden_10_magma_all_off() {
    assert_eq!(magma_frame([Rgb::BLACK; 5]), vec![output(&hex("A1 01 40"))]);
}

#[test]
fn golden_11_vulcan_ii_left_shift_red() {
    let mut golden = vec![output(&hex("A1 01 8C 01 FF 00 00"))];
    for n in 2..=7u8 {
        golden.push(output(&[0xA1, n, 0x00, 0x00]));
    }
    let (mut d, rig) = started(VULCAN_II, VULCAN_II_INFO);
    d.write_frame(&one_led(&d, 0x00, RED)).unwrap();
    assert_eq!(rig.outputs(), golden);
    // On firmware 1.16 and later the length goes high byte first.
    let (mut d, rig) = started(VULCAN_II, VULCAN_II_INFO_116);
    d.write_frame(&one_led(&d, 0x00, RED)).unwrap();
    let mut late = golden.clone();
    late[0] = output(&hex("A1 01 01 8C FF 00 00"));
    assert_eq!(rig.outputs(), late);
}

#[test]
fn golden_12_vulcan_ii_next_blue() {
    let (mut d, rig) = started(VULCAN_II, VULCAN_II_INFO);
    d.write_frame(&one_led(&d, 0x79, BLUE)).unwrap();
    let out = rig.outputs();
    assert_eq!(out.len(), 7);
    assert_eq!(out[0], output(&hex("A1 01 8C 01")));
    for (i, report) in out.iter().enumerate().take(6).skip(1) {
        assert_eq!(*report, output(&[0xA1, i as u8 + 1, 0, 0]));
    }
    assert_eq!(out[6], output(&hex("A1 07 00 00 00 00 00 00 00 FF")));
}

#[test]
fn golden_13_vulcan_pro_f1_green() {
    let (mut d, rig) = started(VULCAN_PRO, VULCAN_II_INFO);
    d.write_frame(&one_led(&d, 0x0D, GREEN)).unwrap();
    let out = rig.outputs();
    let mut first = output(&hex("A1 01 80 01"));
    first[1 + 53] = 0xFF;
    assert_eq!(out[0], first);
    assert_eq!(out.len(), 6);
    for (i, report) in out.iter().enumerate().skip(1) {
        assert_eq!(*report, output(&[0xA1, i as u8 + 1, 0, 0]));
    }
}

#[test]
fn golden_14_checksum_example_is_never_sent() {
    let report = hex("11 1A 00 09 06 45 00 00 00 FF 00 00 FF 00 00 00 FF 00 00 FF FF FF FF FF 77 08");
    let sum: u16 = report[..24].iter().map(|&b| u16::from(b)).sum();
    assert_eq!(sum, 0x0877);
    assert_eq!(&report[24..], &sum.to_le_bytes()[..]);
    for ids in all_ids() {
        assert!(gate_on(ids, false).check(&Out::Feature(report.clone())).is_err(), "{ids:04x?}");
    }
}

// ---------------------------------------------------------------------------
// Section 11: one test per forbidden row, on every model's gate with software
// control on (the most a gate ever lets through)

fn refused_on(ids: &[(u16, u16)], out: &Out) {
    for &ids in ids {
        for high_first in [false, true] {
            let gate = gate_on(ids, high_first);
            assert!(gate.check(out).is_err(), "{ids:04x?} let {out:02X?} through");
        }
    }
}

fn refused_everywhere(out: &Out) {
    refused_on(&all_ids(), out);
}

#[test]
fn section_11_stored_lighting_0x11_on_every_model() {
    // 26 bytes on the Magma; Pyro 365, Vulcan Pro and TKL Pro 371 (or 299),
    // Vulcan II 377, Max 542, Mini 332, Turtle Beach TKL Pro 284.
    for len in [26, 365, 371, 299, 377, 542, 332, 284] {
        refused_everywhere(&feature(0x11, len, &[0x1A, 0x00, 0x01, 0x06, 0x45]));
    }
}

#[test]
fn section_11_generation_1_stored_lighting_0x0d() {
    refused_everywhere(&feature(0x0D, 443, &[0xBB, 0x01]));
}

#[test]
fn section_11_active_profile_0x05() {
    for profile in 0..5 {
        refused_everywhere(&feature(0x05, 4, &[0x04, profile, 0x05]));
    }
}

#[test]
fn section_11_key_tables_0x06_0x07_0x0a_0x0b_0x0c() {
    for (id, len) in [(0x06, 150), (0x07, 11), (0x0A, 157), (0x0B, 45), (0x0C, 85)] {
        refused_everywhere(&feature(id, len, &[len as u8, 0x00]));
    }
}

#[test]
fn section_11_macro_0x08() {
    refused_everywhere(&feature(0x08, 1044, &[0x14, 0x04]));
}

#[test]
fn section_11_settings_0x0d() {
    refused_everywhere(&feature(0x0D, 16, &[0x10, 0x00, 0x00, 0x00, 0x00, 0x45]));
    // On the Vulcan II byte 6 = 1 turns the lights off.
    refused_everywhere(&feature(0x0D, 16, &[0x10, 0x00, 0x00, 0x00, 0x00, 0x01]));
}

#[test]
fn section_11_check_value_0x0f() {
    refused_everywhere(&feature(0x0F, 128, &[0x80, 0x00]));
}

#[test]
fn section_11_easy_shift_0x10() {
    refused_everywhere(&feature(0x10, 16, &[0x10, 0x01]));
}

#[test]
fn section_11_unknown_0x12() {
    refused_everywhere(&feature(0x12, 14, &[0x0E]));
}

#[test]
fn section_11_page_selector_0x04() {
    for page in [0xA0, 0xA1, 0xA2, 0xA3, 0xA4, 0xA5, 0xB0, 0xB1, 0xC0] {
        for profile in 0..5 {
            for flag in [0x00, 0x01, 0x80] {
                refused_everywhere(&feature(0x04, 4, &[profile, page, flag]));
            }
        }
    }
}

#[test]
fn section_11_profile_reset_0x09() {
    refused_everywhere(&feature(0x09, 9, &[0x09, 0x01]));
    // And 0x09 is only ever read, with its own length.
    let gate = gate_on(MAGMA, false);
    assert!(gate.check_read(0x09, 9).is_ok());
}

#[test]
fn section_11_generation_1_reset_0x11_03_04() {
    refused_everywhere(&Out::Feature(hex("11 03 04")));
}

#[test]
fn section_11_generation_1_switch_0x15() {
    refused_on(&second_ids(), &Out::Feature(hex("15 00 00")));
    refused_on(&second_ids(), &Out::Feature(hex("15 00 01")));
}

#[test]
fn section_11_generation_1_mode_0x13() {
    refused_on(&second_ids(), &feature(0x13, 8, &[0x08, 0x00]));
    refused_on(&second_ids(), &feature(0x13, 8, &[0x08, 0x01]));
}

#[test]
fn section_11_mini_static_keepalive_0x13() {
    refused_everywhere(&feature(0x13, 123, &[0x7B, 0x00]));
}

#[test]
fn section_11_custom_effect_0x11_0b() {
    // The stored lighting with effect 0x0B that others write before streaming:
    // the Magma's 26 bytes and the Vulcan II's 377 (two length bytes, low first).
    refused_everywhere(&feature(0x11, 26, &[0x1A, 0x00, 0x0B, 0x06, 0x45]));
    refused_everywhere(&feature(0x11, 377, &[0x79, 0x01, 0x00, 0x0B, 0x06, 0x45, 0x0B, 0x01]));
}

#[test]
fn section_11_firmware_update_has_no_way_out() {
    // No source describes its bytes; the gate passes no feature report but the
    // switch, whatever its id and length (see the exhaustive test below), and the
    // port has no other write.
    for id in 0..=255u8 {
        for len in [2, 8, 33, 64, 65, 255, 256, 1024, 1044] {
            refused_everywhere(&feature(id, len, &[0x55, 0xAA, 0x01]));
        }
    }
}

#[test]
fn section_11_no_input_report_is_ever_asked_for() {
    // A whole session on every model: open, start, frames, a resend, a check of
    // the switch, sleep, stop. Neither collection is ever read from its interrupt
    // pipe or asked for an input report (the event channel included).
    for ids in all_ids() {
        let rig = Rig::new(info_for(ids));
        let mut d = rig.open(ids);
        d.start().unwrap();
        let n = d.total_leds();
        d.write_frame(&vec![RED; n]).unwrap();
        d.forget_shown();
        d.write_frame(&vec![RED; n]).unwrap();
        rig.advance(SWITCH_CHECK_EVERY);
        d.write_frame(&vec![BLUE; n]).unwrap();
        d.show_sleep(&SleepShow::Effect(OWN_LIGHTING)).unwrap();
        d.start().unwrap();
        d.stop().unwrap();
        assert_eq!(rig.input(), 0, "{ids:04x?}");
        for (_, side, step) in rig.timed() {
            match step {
                Step::Feature(_) | Step::Read(..) => assert_eq!(side, Side::Control),
                Step::Output(_) => assert_eq!(side, Side::Colour),
            }
        }
    }
}

// ---------------------------------------------------------------------------
// The allow-list, exhaustively

/// Every report id, at every length a report of these keyboards has, and more.
const LENGTHS: &[usize] = &[
    1, 2, 3, 4, 5, 6, 8, 9, 11, 14, 16, 26, 45, 63, 64, 65, 85, 123, 128, 150, 157, 284, 299, 320, 332,
    345, 365, 371, 377, 378, 384, 396, 443, 542, 567, 1044,
];

#[test]
fn nothing_but_the_switch_passes_as_a_feature_report() {
    let allowed = [hex(SWITCH_ON), hex(SWITCH_OFF)];
    for ids in second_ids() {
        let gate = gate_on(ids, false);
        for id in 0..=255u8 {
            for &len in LENGTHS {
                for fill in [&[][..], &[0x05, 0x01][..], &[0x05, 0x00][..], &[0xFF; 4][..]] {
                    let out = feature(id, len, fill);
                    let Out::Feature(bytes) = &out else { unreachable!() };
                    assert_eq!(gate.check(&out).is_ok(), allowed.contains(bytes), "{ids:04x?}: {bytes:02X?}");
                }
            }
        }
        // The switch with anything else in it.
        for state in 2..=255u8 {
            assert!(gate.check(&Out::Feature(vec![0x0E, 0x05, state, 0, 0])).is_err());
        }
        for bad in ["0E 05 01 00", "0E 05 01 00 00 00", "0E 06 01 00 00", "0E 05 01 01 00", "0E 05 00 00 01", "0E"] {
            assert!(gate.check(&Out::Feature(hex(bad))).is_err(), "{bad}");
        }
    }
}

#[test]
fn only_reads_of_04_09_and_0e_pass() {
    let allowed = [(0x04, 4), (0x04, 9), (0x09, 9), (0x0E, 5), (0x0E, 9)];
    for ids in second_ids() {
        let gate = Gate::new(ids.0, ids.1);
        for id in 0..=255u8 {
            for len in (0..=70usize).chain([128, 256, 1044, 1045]) {
                assert_eq!(gate.check_read(id, len).is_ok(), allowed.contains(&(id, len)), "{ids:04x?}: {id:02X} {len}");
            }
        }
    }
}

#[test]
fn colour_reports_pass_only_in_the_models_shape() {
    for ids in second_ids() {
        let m = model(ids.0, ids.1);
        for high_first in [false, true] {
            let gate = gate_on(ids, high_first);
            let lit: Vec<(u16, Rgb)> = layout::all_leds(m).into_iter().map(|n| (n, Rgb::WHITE)).collect();
            let frame = protocol::frame(m, high_first, &lit);
            assert_eq!(frame.len(), m.reports());
            for report in &frame {
                assert!(gate.check(report).is_ok(), "{ids:04x?}: {report:02X?}");
            }
            let blank = protocol::frame(m, high_first, &[]);
            for (i, report) in blank.iter().enumerate() {
                let Out::Output(bytes) = report else { unreachable!() };
                assert!(gate.check(report).is_ok());
                // Colour only where an LED is.
                let lit_here: Vec<bool> = {
                    let Out::Output(full) = &frame[i] else { unreachable!() };
                    (0..64).map(|at| full[1 + at] != 0).collect()
                };
                for at in m.header()..64 {
                    let mut b = bytes.clone();
                    b[1 + at] = 0x01;
                    let ok = gate.check(&Out::Output(b)).is_ok();
                    let expect = lit_here[at];
                    assert_eq!(ok, expect, "{ids:04x?}: report {} offset {at}", i + 1);
                }
                // The header: the marker, a report number outside the frame, the
                // length (first report) or zeros (the others) changed.
                for v in [0x00u8, 0x01, 0x40, 0x80, 0xFF] {
                    let mut b = bytes.clone();
                    b[1] = v;
                    assert!(gate.check(&Out::Output(b)).is_err(), "{ids:04x?}: marker {v:02X}");
                }
                for v in [0u8, m.reports() as u8 + 1, 0xFF] {
                    let mut b = bytes.clone();
                    b[2] = v;
                    assert!(gate.check(&Out::Output(b)).is_err(), "{ids:04x?}: report number {v}");
                }
                for at in 2..m.header() {
                    for v in [0x00u8, 0x01, 0x02, 0x40, 0x80, 0xFF] {
                        let mut b = bytes.clone();
                        if b[1 + at] == v {
                            continue;
                        }
                        b[1 + at] = v;
                        assert!(gate.check(&Out::Output(b)).is_err(), "{ids:04x?}: report {} header {at} = {v:02X}", i + 1);
                    }
                }
                // Without the leading zero, too short, too long.
                assert!(gate.check(&Out::Output(bytes[1..].to_vec())).is_err());
                assert!(gate.check(&Out::Output(bytes[..64].to_vec())).is_err());
                let mut long = bytes.clone();
                long.push(0);
                assert!(gate.check(&Out::Output(long)).is_err());
                let mut first = bytes.clone();
                first[0] = 0xA1;
                assert!(gate.check(&Out::Output(first)).is_err());
            }
        }
    }
}

#[test]
fn frames_need_software_control_on_and_the_byte_order_known() {
    for ids in second_ids() {
        let m = model(ids.0, ids.1);
        let frame = protocol::frame(m, false, &[]);
        let mut gate = Gate::new(ids.0, ids.1);
        gate.set_high_first(false);
        assert!(gate.check(&frame[0]).is_err(), "{ids:04x?}: before the switch");
        let on = protocol::switch(true);
        gate.sent(&on);
        assert!(gate.check(&frame[0]).is_ok());
        gate.sent(&protocol::switch(false));
        assert!(gate.check(&frame[0]).is_err(), "{ids:04x?}: after the switch off");
        // A two-byte length whose order the firmware didn't tell.
        let mut unknown = Gate::new(ids.0, ids.1);
        unknown.sent(&on);
        assert_eq!(unknown.check(&frame[0]).is_ok(), !m.needs_firmware(), "{ids:04x?}");
        // The other order than the firmware's.
        if m.needs_firmware() {
            let late = protocol::frame(m, true, &[]);
            assert!(gate_on(ids, false).check(&late[0]).is_err());
            assert!(gate_on(ids, true).check(&late[0]).is_ok());
        }
    }
}

#[test]
fn a_gate_for_any_other_id_refuses_everything() {
    let mut others: Vec<(u16, u16)> = NEVER_OPEN.iter().map(|&(v, p, _)| (v, p)).collect();
    others.extend([(ROCCAT, 0x0000), (ROCCAT, 0xFFFF), (TURTLE_BEACH, 0x5000), (0x1234, 0x3124), (0x1532, 0x0203)]);
    // The wireless devices have gates of their own.
    others.extend(air::ENTRIES.iter().map(|e| (e.vid, e.pid.unwrap())));
    let any_frame = protocol::frame(model(MAGMA.0, MAGMA.1), false, &[]);
    for (vid, pid) in others {
        let mut gate = Gate::new(vid, pid);
        gate.set_high_first(false);
        gate.sent(&protocol::switch(true));
        for out in [protocol::switch, protocol::program, protocol::live].iter().flat_map(|m| [m(true), m(false)]) {
            assert!(gate.check(&out).is_err(), "{vid:04x}:{pid:04x} {out:02X?}");
        }
        assert!(gate.check(&any_frame[0]).is_err());
        for id in [0x04, 0x09, 0x0E] {
            assert!(gate.check_read(id, 9).is_err(), "{vid:04x}:{pid:04x}");
        }
    }
}

#[test]
fn the_port_refuses_before_anything_goes_out() {
    let rig = Rig::new(MAGMA_INFO);
    let mut d = rig.open(MAGMA);
    rig.clear();
    // A frame before the switch never reaches the keyboard.
    let frame = protocol::frame(d.model, false, &[]);
    let e = d.link.send(&frame[0]).unwrap_err();
    assert!(e.to_string().contains("refused"), "{e}");
    let e = d.link.send(&Out::Feature(hex("11 1A 00 0B"))).unwrap_err();
    assert!(e.to_string().contains("refused"), "{e}");
    assert!(d.link.get(0x05, 4).is_err());
    assert!(d.link.get(0x11, 26).is_err());
    assert!(rig.trail().is_empty(), "{:02X?}", rig.trail());
}

// ---------------------------------------------------------------------------
// Section 2: ids

/// Section 2's never-open list, as the description gives it, without the wireless
/// devices, which `roccat-air.md` describes, and without the mice that section 17
/// builds (`mice`): the Kone AIMO, AIMO 16K, Kone Pro, Kone XTD, Burst Core and Burst
/// Pro were on it until they were built.
const SECTION_2_NEVER: &[(u16, u16)] = &[
    (TURTLE_BEACH, 0x5009),
    (TURTLE_BEACH, 0x5023),
    (ROCCAT, 0x303E),
    (TURTLE_BEACH, 0x503A),
    (ROCCAT, 0x30D4),
    (ROCCAT, 0x319C),
    (ROCCAT, 0x3264),
    (ROCCAT, 0x3138),
    (ROCCAT, 0x31CE),
    (ROCCAT, 0x3232),
    (ROCCAT, 0x2C8B),
    (ROCCAT, 0x2CEE),
    (ROCCAT, 0x2CA6),
    (ROCCAT, 0x343A),
    (ROCCAT, 0x343B),
    (ROCCAT, 0x3A34),
    (ROCCAT, 0x2CED),
    (ROCCAT, 0x2D51),
    (ROCCAT, 0x2DBE),
    (ROCCAT, 0x2DB4),
    (ROCCAT, 0x2D50),
    (ROCCAT, 0x2C2E),
    (ROCCAT, 0x2C24),
    (ROCCAT, 0x2CF6),
    (ROCCAT, 0x2D5A),
    // Section 16.1.
    (ROCCAT, 0x305C),
    (TURTLE_BEACH, 0x501D),
    (ROCCAT, 0xA271),
    (ROCCAT, 0xA272),
    (ROCCAT, 0xA273),
    (ROCCAT, 0xA274),
    (ROCCAT, 0xA275),
    (ROCCAT, 0xA276),
    (ROCCAT, 0xA277),
    (ROCCAT, 0xA278),
    (ROCCAT, 0xA279),
    (ROCCAT, 0xA27A),
    (ROCCAT, 0xA27B),
    (ROCCAT, 0xA27C),
    (ROCCAT, 0xA27D),
    (ROCCAT, 0xA27E),
    (ROCCAT, 0xA2B4),
    (ROCCAT, 0xA2B5),
    (ROCCAT, 0xA2B6),
    (ROCCAT, 0xA2B7),
    (ROCCAT, 0xA2B8),
    (ROCCAT, 0xA2B9),
    (ROCCAT, 0x6979),
    (ROCCAT, 0x697B),
    // `roccat-air.md`, section 16.1.
    (ROCCAT, 0x2C8C),
    (ROCCAT, 0x2C8F),
    // Section 17.1: the Kova's white and black models.
    (ROCCAT, 0x2CEF),
    (ROCCAT, 0x2CF0),
];

#[test]
fn the_models_are_section_2s_keyboards() {
    let ids: Vec<(u16, u16)> = all_ids();
    assert_eq!(
        ids,
        vec![
            MAGMA,
            TB_MAGMA,
            MAGMA_MINI,
            PYRO,
            VULCAN_PRO,
            VULCAN_TKL_PRO,
            VULCAN_TKL_PRO_JIS,
            VULCAN_II,
            TB_VULCAN_II,
            VULCAN_II_MAX,
            TB_VULCAN_II_MAX,
            VULCAN_II_MINI,
            TB_VULCAN_II_TKL_PRO,
            VULCAN_100,
            VULCAN_120,
            VULCAN_TKL,
        ]
    );
    for m in MODELS {
        let maker = if m.vid == TURTLE_BEACH { "Turtle Beach" } else { "ROCCAT" };
        assert_eq!(m.vendor, maker);
        assert_eq!(m.first_generation(), FIRST_IDS.contains(&(m.vid, m.pid)));
    }
    // The wireless devices follow, then (since section 17 was built) the mice.
    let air = MODELS.len() + air::ENTRIES.len();
    assert_eq!(SUPPORTED.len(), air + mice::ENTRIES.len());
    assert_eq!(SUPPORTED[MODELS.len()..air], air::ENTRIES);
    assert_eq!(SUPPORTED[air..], mice::ENTRIES);
}

#[test]
fn never_opened_ids_are_listed_and_match_no_entry() {
    for &(vid, pid) in SECTION_2_NEVER {
        assert!(models::never_open(vid, pid).is_some(), "{vid:04x}:{pid:04x} missing");
        assert!(models::find(vid, pid).is_none());
        assert!(!SUPPORTED.iter().any(|e| e.vid == vid && e.pid == Some(pid)), "{vid:04x}:{pid:04x}");
    }
    assert_eq!(NEVER_OPEN.len(), SECTION_2_NEVER.len());
}

#[test]
fn never_opened_and_unknown_ids_are_refused_by_their_real_ids() {
    // `open` takes the real ids, never the entry's, so a device rule can't hand
    // one of these over as a known keyboard.
    for &(vid, pid, _) in NEVER_OPEN {
        let e = admit(vid, pid).unwrap_err();
        assert!(e.contains("never opens it"), "{e}");
    }
    for (vid, pid) in [(ROCCAT, 0x0001), (ROCCAT, 0x3125), (TURTLE_BEACH, 0x5002), (0x1234, 0x3124), (0x046D, 0xC33C)] {
        assert!(admit(vid, pid).is_err(), "{vid:04x}:{pid:04x}");
    }
}

#[test]
fn first_generation_boards_that_16_7_leaves_out_are_never_opened() {
    for (vid, pid) in [(ROCCAT, 0x305C), (TURTLE_BEACH, 0x5023)] {
        let e = admit(vid, pid).unwrap_err();
        assert!(e.contains("first-generation"), "{e}");
    }
}

#[test]
fn look_alike_ids_never_match() {
    // The Pyra mouse beside the Pyro keyboard, the Kone XTD mouse beside the
    // Vulcan II Max (section 2).
    for (vid, pid) in [(ROCCAT, 0x2C24), (ROCCAT, 0x2CF6), (ROCCAT, 0x2E22)] {
        assert!(models::find(vid, pid).is_none());
        assert!(admit(vid, pid).is_err());
    }
    for pid in [0x2C24, 0x2CF6] {
        assert!(!SUPPORTED.iter().any(|e| e.pid == Some(pid)));
    }
    // The Kone XTD had no entry until section 17's mice were built; now it has its
    // own, as a mouse.
    let xtd: Vec<_> = SUPPORTED.iter().filter(|e| e.pid == Some(0x2E22)).collect();
    assert_eq!(xtd.len(), 1);
    assert_eq!((xtd[0].name, xtd[0].interface), ("Kone XTD", None));
    assert_eq!(mice::find(ROCCAT, 0x2E22).unwrap().name, "Kone XTD");
    assert!(mice::find(ROCCAT, 0x2EE2).is_none());
    assert_eq!(admit(PYRO.0, PYRO.1).unwrap().name, "Pyro");
    assert_eq!(admit(VULCAN_II_MAX.0, VULCAN_II_MAX.1).unwrap().name, "Vulcan II Max");
    // And no id matches under the other maker's vendor id.
    assert!(admit(TURTLE_BEACH, 0x3124).is_err());
    assert!(admit(ROCCAT, 0x5024).is_err());
}

#[test]
fn keyboard_entries_match_any_collection_of_interface_1() {
    // They matched only the control collection (interface 1, ff01:0001) until the
    // sources turned out to disagree on its usage page (section 17.11): now any
    // collection of interface 1 opens a keyboard, and `choose` finds its two
    // collections (the tests below).
    for e in &SUPPORTED[..MODELS.len()] {
        assert_eq!(e.driver, DRIVER);
        assert!(e.pid.is_some());
        assert_eq!(e.interface, Some(1));
        assert_eq!((e.usage_page, e.usage), (None, None));
        assert_eq!(e.collection, None);
        assert!(e.experimental);
    }
    assert!(admit(MAGMA.0, MAGMA.1).is_ok());
}

// ---------------------------------------------------------------------------
// Section 3 and 17.11: finding the two collections

/// A top-level collection on `page`/`usage` with these reports: kind, report id (0:
/// none) and length, the id included (without one, hidapi's leading zero).
pub(super) fn collection(page: u16, usage: u16, reports: &[(Kind, u8, usize)]) -> Vec<u8> {
    let [lo, hi] = page.to_le_bytes();
    let mut d = vec![0x06, lo, hi, 0x09, usage as u8, 0xA1, 0x01];
    for &(kind, id, len) in reports {
        if id != 0 {
            d.extend([0x85, id]);
        }
        let [count_lo, count_hi] = ((len - 1) as u16).to_le_bytes();
        let main = match kind {
            Kind::Input => 0x81,
            Kind::Output => 0x91,
            Kind::Feature => 0xB1,
        };
        d.extend([0x09, 0x01, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x96, count_lo, count_hi, main, 0x02]);
    }
    d.push(0xC0);
    d
}

/// A collection as a made-up device list gives it: where it is and its report
/// descriptor.
#[derive(Clone)]
struct Raw {
    interface: i32,
    usage_page: u16,
    usage: u16,
    descriptor: Vec<u8>,
}

fn raw(interface: i32, usage_page: u16, usage: u16, descriptor: Vec<u8>) -> Raw {
    Raw { interface, usage_page, usage, descriptor }
}

/// The list as `open` hands it to `pick`: each with what its descriptor declares.
fn parsed(list: &[Raw]) -> Vec<Listed> {
    list.iter()
        .map(|r| Listed {
            interface: r.interface,
            usage_page: r.usage_page,
            usage: r.usage,
            fields: crate::hid_lamparray::descriptor::parse(&r.descriptor).unwrap(),
        })
        .collect()
}

/// Where each collection is, as `choose` and `named_index` take it.
fn places(list: &[Raw]) -> Vec<(i32, u16, u16)> {
    list.iter().map(|r| (r.interface, r.usage_page, r.usage)).collect()
}

/// Section 3's feature reports of the Magma's control collection, with their lengths.
const MAGMA_FEATURES: [(u8, usize); 15] = [
    (0x04, 4),
    (0x05, 4),
    (0x06, 150),
    (0x07, 11),
    (0x08, 1044),
    (0x09, 9),
    (0x0A, 157),
    (0x0B, 45),
    (0x0C, 85),
    (0x0D, 16),
    (0x0E, 5),
    (0x0F, 128),
    (0x10, 16),
    (0x11, 26),
    (0x12, 14),
];

fn features(list: &[(u8, usize)]) -> Vec<(Kind, u8, usize)> {
    list.iter().map(|&(id, len)| (Kind::Feature, id, len)).collect()
}

/// A keyboard's collections as Windows lists them, each on its own, with the control
/// collection on `control_page` declaring `control` and the colour collection on
/// interface `colour_at`, usage page `colour_page`: the boot keyboard, interface 1's
/// mouse, system and consumer controls and event collection, the second keyboard.
fn keyboard(control_page: u16, control: &[(u8, usize)], colour_at: i32, colour_page: u16) -> Vec<Raw> {
    vec![
        raw(0, 0x0001, 0x0006, collection(0x0001, 0x0006, &[(Kind::Input, 0, 9), (Kind::Output, 0, 2)])),
        raw(1, 0x0001, 0x0002, collection(0x0001, 0x0002, &[(Kind::Input, 1, 6)])),
        raw(1, 0x0001, 0x0080, collection(0x0001, 0x0080, &[(Kind::Input, 2, 2)])),
        raw(1, 0x000C, 0x0001, collection(0x000C, 0x0001, &[(Kind::Input, 0x42, 3)])),
        raw(1, 0xFF02, 0x0001, collection(0xFF02, 0x0001, &[(Kind::Input, 3, 8)])),
        raw(1, control_page, 0x0001, collection(control_page, 0x0001, &features(control))),
        raw(2, 0x0001, 0x0006, collection(0x0001, 0x0006, &[(Kind::Input, 0, 25)])),
        raw(colour_at, colour_page, 0x0001, collection(colour_page, 0x0001, &[(Kind::Output, 0, 65), (Kind::Input, 0, 65)])),
    ]
}

/// Section 16.7's reports of generation 1's control collection.
const FIRST_FEATURES: [(u8, usize); 3] = [(0x04, 3), (0x15, 3), (0x13, 8)];

#[test]
fn the_magma_s_collections_are_found_by_their_reports() {
    // Section 2's places: control on interface 1, ff01:0001; colours on interface 3,
    // ff00:0001. Every other collection of the keyboard is passed over.
    let list = keyboard(0xFF01, &MAGMA_FEATURES, 3, 0xFF00);
    assert_eq!(pick(model(MAGMA.0, MAGMA.1), &parsed(&list)), Ok((5, 7)));
    for ids in second_ids() {
        assert_eq!(pick(model(ids.0, ids.1), &parsed(&list)), Ok((5, 7)), "{ids:04x?}");
    }
    // On Linux interface 1 is one node, its collections in one descriptor.
    let node: Vec<u8> = list[1..6].iter().flat_map(|r| r.descriptor.clone()).collect();
    let linux = vec![
        raw(0, 0x0001, 0x0006, list[0].descriptor.clone()),
        raw(1, 0x0001, 0x0002, node),
        raw(2, 0x0001, 0x0006, list[6].descriptor.clone()),
        raw(3, 0xFF00, 0x0001, list[7].descriptor.clone()),
    ];
    assert_eq!(pick(model(MAGMA.0, MAGMA.1), &parsed(&linux)), Ok((1, 3)));
}

#[test]
fn either_place_of_the_older_vulcans_collections_does() {
    // Section 2: control on ff01, colours on ff00; 17.11, after O: control on usage
    // page 000b, colours on 0001.
    for (control_page, colour_page) in [(0xFF01, 0xFF00), (0x000B, 0x0001)] {
        let list = parsed(&keyboard(control_page, &FIRST_FEATURES, 3, colour_page));
        for ids in FIRST_IDS {
            assert_eq!(pick(model(ids.0, ids.1), &list), Ok((5, 7)), "{control_page:04x} {ids:04x?}");
        }
    }
}

#[test]
fn generation_1_s_reports_may_be_declared_longer() {
    // Section 16.7 gives the lengths of the messages, not of the declarations: a
    // report declared longer still marks the control collection, a shorter one doesn't.
    let vulcan_100 = model(VULCAN_100.0, VULCAN_100.1);
    let longer = [(0x04, 4), (0x15, 8), (0x13, 64)];
    let list = parsed(&keyboard(0xFF01, &longer, 3, 0xFF00));
    assert_eq!(pick(vulcan_100, &list), Ok((5, 7)));
    assert_eq!(declared_control(vulcan_100, &list[5].fields), "04 of 4 bytes, 15 of 8 bytes, 13 of 64 bytes");
    for shorter in [[(0x04, 2), (0x15, 3), (0x13, 8)], [(0x04, 3), (0x15, 3), (0x13, 7)]] {
        let e = pick(vulcan_100, &parsed(&keyboard(0xFF01, &shorter, 3, 0xFF00))).unwrap_err();
        assert!(e.contains("04 of at least 3 bytes, 15 of at least 3 bytes, 13 of at least 8 bytes"), "{e}");
    }
    // Generation 2's lengths stay exact (section 3).
    let mut longer = MAGMA_FEATURES;
    longer[0] = (0x04, 5);
    assert!(pick(model(MAGMA.0, MAGMA.1), &parsed(&keyboard(0xFF01, &longer, 3, 0xFF00))).is_err());
}

#[test]
fn either_interface_of_the_vulcan_ii_tkl_pro_s_colours_does() {
    // Section 2: interface 3; 17.11, after O: interface 4, with control on usage page
    // 0001.
    let tkl = model(TB_VULCAN_II_TKL_PRO.0, TB_VULCAN_II_TKL_PRO.1);
    for (control_page, colour_at) in [(0xFF01, 3), (0x0001, 4)] {
        let list = keyboard(control_page, &MAGMA_FEATURES, colour_at, 0xFF00);
        assert_eq!(pick(tkl, &parsed(&list)), Ok((5, 7)), "{control_page:04x} {colour_at}");
        assert_eq!(list[7].interface, colour_at);
    }
}

#[test]
fn a_keyboard_without_both_collections_is_refused() {
    // By the descriptors alone (`pick`); `open` then looks at section 2's places, as
    // before (the tests after this one).
    let magma = model(MAGMA.0, MAGMA.1);
    let vulcan_100 = model(VULCAN_100.0, VULCAN_100.1);
    // No control collection: its reports missing, or of other lengths.
    for control in [
        &[(0x04, 4), (0x0E, 5)][..],
        &[(0x04, 4), (0x09, 9), (0x0E, 6)],
        &[(0x04, 3), (0x09, 9), (0x0E, 5)],
        &[],
    ] {
        let e = pick(magma, &parsed(&keyboard(0xFF01, control, 3, 0xFF00))).unwrap_err();
        assert!(e.contains("declares the feature reports 04 of 4 bytes, 09 of 9 bytes, 0E of 5 bytes"), "{e}");
    }
    // Each generation's control collection is not the other's.
    assert!(pick(vulcan_100, &parsed(&keyboard(0xFF01, &MAGMA_FEATURES, 3, 0xFF00))).is_err());
    assert!(pick(magma, &parsed(&keyboard(0x000B, &FIRST_FEATURES, 3, 0x0001))).is_err());
    // No colour collection: no 64-byte output report without an id.
    let mut list = keyboard(0xFF01, &MAGMA_FEATURES, 3, 0xFF00);
    for colour in [
        collection(0xFF00, 0x0001, &[(Kind::Output, 0, 64), (Kind::Input, 0, 65)]),
        collection(0xFF00, 0x0001, &[(Kind::Output, 0xA1, 65)]),
        collection(0xFF00, 0x0001, &[(Kind::Input, 0, 65)]),
    ] {
        list[7].descriptor = colour;
        let e = pick(magma, &parsed(&list)).unwrap_err();
        assert!(e.contains("64-byte colour reports"), "{e}");
    }
    list.pop();
    assert!(pick(magma, &parsed(&list)).is_err());
    assert!(pick(magma, &[]).is_err());
}

#[test]
fn two_collections_that_could_be_one_are_refused() {
    // By the descriptors alone, as above.
    let magma = model(MAGMA.0, MAGMA.1);
    let mut list = keyboard(0xFF01, &MAGMA_FEATURES, 3, 0xFF00);
    let colour = list[7].descriptor.clone();
    list.push(raw(4, 0xFF00, 0x0001, colour));
    let e = pick(magma, &parsed(&list)).unwrap_err();
    assert!(e.contains("more than one") && e.contains("interface 3 (ff00:0001), interface 4 (ff00:0001)"), "{e}");
    let mut list = keyboard(0xFF01, &MAGMA_FEATURES, 3, 0xFF00);
    let control = list[5].descriptor.clone();
    list.push(raw(1, 0x000B, 0x0000, control));
    let e = pick(magma, &parsed(&list)).unwrap_err();
    assert!(e.contains("more than one") && e.contains("feature reports"), "{e}");
    // One collection that could be both: the colour report first, as a report id
    // stays set for the reports after it.
    let mut list = keyboard(0xFF01, &MAGMA_FEATURES, 3, 0xFF00);
    let mut both = vec![(Kind::Output, 0, 65)];
    both.extend(features(&MAGMA_FEATURES));
    list[7].descriptor = collection(0xFF00, 0x0001, &both);
    list.remove(5);
    let e = pick(magma, &parsed(&list)).unwrap_err();
    assert!(e.contains("interface 3 (ff00:0001) declares both"), "{e}");
}

#[test]
fn a_keyboard_whose_descriptors_settle_nothing_opens_as_before() {
    // No keyboard that opened before the descriptors were read may be refused now:
    // where they find no answer, or none could be read, `open` takes the collections
    // at section 2's places, as the driver did before (interface 1, ff01:0001, and
    // interface 3, ff00:0001; the first listed of each).
    let magma = model(MAGMA.0, MAGMA.1);
    let list = keyboard(0xFF01, &MAGMA_FEATURES, 3, 0xFF00);
    assert_eq!(choose(magma, &parsed(&list), &places(&list)), Choice::Found(5, 7));
    // Descriptors that match nothing: Windows may rebuild them with other lengths.
    let mut trimmed = MAGMA_FEATURES;
    trimmed[5] = (0x09, 8);
    let odd = keyboard(0xFF01, &trimmed, 3, 0xFF00);
    let Choice::Old(control, colour, why) = choose(magma, &parsed(&odd), &places(&odd)) else {
        panic!("the descriptors decided");
    };
    assert_eq!((control, colour), (5, 7));
    assert!(why.contains("none of its collections declares the feature reports"), "{why}");
    // None could be read: the same.
    let Choice::Old(control, colour, why) = choose(magma, &[], &places(&list)) else {
        panic!("nothing was read");
    };
    assert_eq!((control, colour, why.as_str()), (5, 7, "none of its report descriptors could be read"));
    // Two that could be one: the same.
    let mut two = list.clone();
    two.push(raw(4, 0xFF00, 0x0001, list[7].descriptor.clone()));
    assert!(matches!(choose(magma, &parsed(&two), &places(&two)), Choice::Old(5, 7, _)));
    // On Linux one node of interface 1 is listed once per collection; the first one
    // at the place is the control collection's.
    let linux = [(0, 0x0001, 0x0006), (1, 0x0001, 0x0002), (1, 0xFF01, 0x0001), (2, 0x0001, 0x0006), (3, 0xFF00, 0x0001)];
    assert!(matches!(choose(magma, &[], &linux), Choice::Old(2, 4, _)));
    // Nothing at the places either: refused, with both reasons.
    let other = keyboard(0x000B, &trimmed, 3, 0x0001);
    let Choice::Neither(why, old) = choose(magma, &parsed(&other), &places(&other)) else {
        panic!("opened");
    };
    assert!(why.contains("feature reports"), "{why}");
    assert_eq!(old, "its control collection (interface 1, usage page ff01) is missing");
    let no_colour: Vec<_> = places(&list).into_iter().filter(|p| p.0 != 3).collect();
    let Choice::Neither(_, old) = choose(magma, &[], &no_colour) else {
        panic!("opened");
    };
    assert_eq!(old, "its colour collection (interface 3, usage page ff00) is missing");
}

#[test]
fn a_keyboard_is_named_after_its_control_collection_as_detection_names_it() {
    // A Magma on Windows (section 2): interface 1 is five collections, the control
    // collection the fifth. Detection matches the first collection of interface 1;
    // the keyboard is named after its control collection, as before the collections
    // were looked for, and detection gives the settings that one's ids too
    // (`named_after`, `crate::Detected::ids`): one that couldn't be opened is still
    // known as the one the user turned off or handed to Swarm.
    let list = keyboard(0xFF01, &MAGMA_FEATURES, 3, 0xFF00);
    let guid = "{4d1e55b2-f16f-11cf-88cb-001111000030}";
    let path = |i: usize, r: &Raw| match r.interface {
        1 => format!(r"\\?\hid#vid_1e7d&pid_3124&mi_01&col{i:02x}#8&2f3c1a7&0&{:04x}#{guid}", i - 1),
        n => format!(r"\\?\hid#vid_1e7d&pid_3124&mi_{n:02x}#8&1b9e4d2&0&0000#{guid}"),
    };
    let listed: Vec<(usize, crate::Interface, String)> = list
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let p = path(i, r);
            (i, crate::Interface::new(MAGMA.0, MAGMA.1, r.interface, r.usage_page, r.usage, &p), p)
        })
        .collect();
    let opts = crate::DetectOptions { experimental: true, ..Default::default() };
    let planned: Vec<_> = crate::plan(&listed, |_: usize| "one keyboard".to_string(), &crate::Matcher::new(&[]), &opts)
        .into_iter()
        .filter(|(_, m, _)| m.open_as.driver == DRIVER)
        .collect();
    assert_eq!(planned.len(), 1);
    let (matched, at) = (planned[0].0, planned[0].2);
    assert_eq!(matched, 1);
    assert!(at.contains("&mi_01&col01"), "{at}");
    let named = named_index(true, &places(&list), matched);
    assert_eq!(named, 5);
    assert!(listed[named].2.contains("&mi_01&col05"), "{}", listed[named].2);
    // With nothing at that place (17.11's other forms): the one detection matched.
    let other = keyboard(0x000B, &FIRST_FEATURES, 3, 0x0001);
    assert_eq!(named_index(true, &places(&other), matched), matched);
    // A mouse or a wireless device: always the one detection matched.
    assert_eq!(named_index(false, &places(&list), matched), matched);
}

#[test]
fn the_generation_is_known_before_anything_is_sent() {
    // The model comes from the ids alone (no I/O can happen in `admit`), and
    // opening only reads: the information first, then the switch. On generation 1,
    // which nothing says answers them, not even that.
    for ids in all_ids() {
        assert!(admit(ids.0, ids.1).is_ok());
        let rig = Rig::new(info_for(ids));
        let _d = rig.open(ids);
        let reads = if FIRST_IDS.contains(&ids) { vec![] } else { vec![Step::Read(0x09, 9), Step::Read(0x0E, 5)] };
        assert_eq!(rig.trail(), reads, "{ids:04x?}");
    }
}

// ---------------------------------------------------------------------------
// Section 4: frame layouts and the length's byte order

#[test]
fn reports_and_headers_follow_section_4s_table() {
    let table = [
        (MAGMA, 64, 1, 3),
        (TB_MAGMA, 64, 1, 3),
        (MAGMA_MINI, 64, 1, 3),
        (PYRO, 378, 6, 4),
        (VULCAN_PRO, 384, 6, 4),
        (VULCAN_TKL_PRO, 384, 6, 4),
        (VULCAN_TKL_PRO_JIS, 384, 6, 4),
        (VULCAN_II, 396, 7, 4),
        (TB_VULCAN_II, 396, 7, 4),
        (VULCAN_II_MAX, 567, 9, 4),
        (TB_VULCAN_II_MAX, 567, 9, 4),
        (VULCAN_II_MINI, 345, 6, 4),
        (TB_VULCAN_II_TKL_PRO, 320, 5, 4),
    ];
    for (ids, len, reports, header) in table {
        let m = model(ids.0, ids.1);
        assert_eq!((m.frame_len, m.reports(), m.header()), (len, reports, header), "{ids:04x?}");
        assert_eq!(m.data_per_report(), 64 - header);
    }
    let groups = |ids: (u16, u16)| model(ids.0, ids.1).packing;
    assert_eq!(groups(MAGMA), models::Packing::Groups(5));
    assert_eq!(groups(PYRO), models::Packing::Groups(1));
    assert_eq!(groups(VULCAN_PRO), models::Packing::Groups(12));
    assert_eq!(groups(VULCAN_TKL_PRO), models::Packing::Groups(12));
    assert_eq!(groups(VULCAN_TKL_PRO_JIS), models::Packing::Groups(12));
    assert_eq!(groups(VULCAN_II_MAX), models::Packing::Groups(1));
    assert_eq!(groups(TB_VULCAN_II_TKL_PRO), models::Packing::Planes(91));
}

#[test]
fn colour_planes_put_every_red_then_every_green_then_every_blue() {
    // LED n's red at data byte n, green at 91 + n, blue at 182 + n (section 4).
    let m = model(TB_VULCAN_II_TKL_PRO.0, TB_VULCAN_II_TKL_PRO.1);
    for n in [0u16, 1, 0x3A, 0x5A] {
        let places = protocol::places(m, n);
        let d = |p: (usize, usize)| p.0 * 60 + p.1 - 4;
        assert_eq!([d(places[0]), d(places[1]), d(places[2])], [n as usize, 91 + n as usize, 182 + n as usize]);
    }
    let frame = protocol::frame(m, false, &[(0x5A, Rgb::new(1, 2, 3))]);
    let byte = |d: usize| {
        let Out::Output(r) = &frame[d / 60] else { unreachable!() };
        r[1 + 4 + d % 60]
    };
    assert_eq!((byte(0x5A), byte(91 + 0x5A), byte(182 + 0x5A)), (1, 2, 3));
}

#[test]
fn the_length_byte_order_follows_the_firmware() {
    let vulcan = model(VULCAN_II.0, VULCAN_II.1);
    assert_eq!(protocol::high_first(vulcan, Some(106)), Some(false));
    assert_eq!(protocol::high_first(vulcan, Some(115)), Some(false));
    assert_eq!(protocol::high_first(vulcan, Some(116)), Some(true));
    assert_eq!(protocol::high_first(vulcan, Some(205)), Some(true));
    assert_eq!(protocol::high_first(vulcan, None), None);
    // The Mini always low first; the Magma family has a one-byte length.
    let mini = model(VULCAN_II_MINI.0, VULCAN_II_MINI.1);
    assert_eq!(protocol::high_first(mini, Some(120)), Some(false));
    assert_eq!(protocol::high_first(mini, None), Some(false));
    let magma = model(MAGMA.0, MAGMA.1);
    assert_eq!(protocol::high_first(magma, None), Some(false));
    let info = |fw: u8| protocol::Info {
        firmware: fw,
        raw: vec![0x09, 0x09, fw],
    };
    assert_eq!(info(106).version(), "1.06");
    assert_eq!(info(116).version(), "1.16");
    assert_eq!(info(205).version(), "2.05");
}

#[test]
fn the_mini_sends_its_length_low_byte_first_whatever_the_firmware() {
    let (mut d, rig) = started(VULCAN_II_MINI, "09 09 78 65 65 00 01 00 00");
    d.write_frame(&vec![Rgb::BLACK; d.total_leds()]).unwrap();
    // 345 = 0x0159.
    assert_eq!(&rig.outputs()[0][1..5], &hex("A1 01 59 01")[..]);
}

#[test]
fn a_two_byte_board_that_hides_its_firmware_is_left_dark() {
    for ids in all_ids().into_iter().filter(|&(v, p)| model(v, p).needs_firmware()) {
        let rig = Rig::new(VULCAN_II_INFO);
        rig.queue(0x09, &[Answer::Fail, Answer::Fail, Answer::Fail, Answer::Fail]);
        let Err(e) = rig.open_with(ids, NO_WAIT) else {
            panic!("{ids:04x?} opened without its firmware");
        };
        assert!(e.to_string().contains("leaves it dark"), "{e}");
        assert!(rig.features().is_empty() && rig.outputs().is_empty());
    }
}

#[test]
fn the_magma_and_the_mini_need_no_firmware() {
    for ids in [MAGMA, TB_MAGMA, MAGMA_MINI, VULCAN_II_MINI] {
        let rig = Rig::new("");
        rig.shared.lock().unwrap().steady.remove(&0x09);
        let mut d = rig.open(ids);
        assert_eq!(d.info().firmware, None);
        d.start().unwrap();
        d.write_frame(&vec![RED; d.total_leds()]).unwrap();
        assert!(!rig.outputs().is_empty(), "{ids:04x?}");
    }
}

// ---------------------------------------------------------------------------
// Section 9: layouts

fn keys_of(board: Board, family: Family) -> Vec<layout::Key> {
    layout::keys(board, family)
}

#[test]
fn led_counts_follow_section_9() {
    let count = |ids: (u16, u16), family: Family| layout::map(model(ids.0, ids.1), family).leds.len();
    assert_eq!(count(MAGMA, Family::Iso), 5);
    assert_eq!(count(MAGMA_MINI, Family::Iso), 5);
    assert_eq!(count(PYRO, Family::Iso), 105);
    assert_eq!(count(PYRO, Family::Ansi), 104);
    assert_eq!(count(VULCAN_PRO, Family::Iso), 105);
    assert_eq!(count(VULCAN_PRO, Family::Ansi), 104);
    assert_eq!(count(VULCAN_TKL_PRO, Family::Iso), 86);
    assert_eq!(count(VULCAN_TKL_PRO, Family::Ansi), 85);
    assert_eq!(count(VULCAN_II, Family::Iso), 108);
    assert_eq!(count(TB_VULCAN_II, Family::Iso), 108);
    assert_eq!(count(VULCAN_II, Family::Ansi), 107);
    assert_eq!(count(VULCAN_II_MAX, Family::Ansi), 147);
    assert_eq!(count(TB_VULCAN_II_MAX, Family::Ansi), 147);
    assert_eq!(count(VULCAN_II_MAX, Family::Iso), 148);
    // JIS: four keys fewer, eight more.
    assert_eq!(count(VULCAN_II_MAX, Family::Jis), 151);
    // Five of the ISO board's keys fewer, eight and the backslash more.
    assert_eq!(count(VULCAN_PRO, Family::Jis), 109);
    assert_eq!(count(VULCAN_II, Family::Jis), 112);
    assert_eq!(count(VULCAN_TKL_PRO, Family::Jis), 90);
    assert_eq!(count(VULCAN_TKL_PRO_JIS, Family::Jis), 90);
    assert_eq!(count(VULCAN_II_MINI, Family::Ansi), 68);
    assert_eq!(count(VULCAN_II_MINI, Family::Iso), 69);
    assert_eq!(count(TB_VULCAN_II_TKL_PRO, Family::Iso), 85);
    for ids in [VULCAN_100, VULCAN_120] {
        assert_eq!((count(ids, Family::Iso), count(ids, Family::Ansi)), (105, 104));
    }
    assert_eq!((count(VULCAN_TKL, Family::Iso), count(VULCAN_TKL, Family::Ansi)), (86, 85));
    // The Max: 107 keys, 24 second LEDs, 16 in the palm rest.
    let max = layout::map(model(VULCAN_II_MAX.0, VULCAN_II_MAX.1), Family::Ansi);
    let sizes: Vec<(&str, usize)> = max
        .zones
        .iter()
        .map(|z| (z.name.as_str(), z.led_count))
        .collect();
    assert_eq!(
        sizes,
        vec![("Keys", 107), ("Second LEDs", 24), ("Palm rest", 16)]
    );
}

#[test]
fn led_numbers_and_cells_are_unique_and_fit_the_frame() {
    for m in MODELS {
        let families: Vec<Family> = match m.lighting {
            Lighting::Keys(board) => board.families().to_vec(),
            Lighting::Zones { .. } => vec![Family::Iso],
        };
        for family in families {
            let map = layout::map(m, family);
            let mut seen = std::collections::HashSet::new();
            for &led in &map.leds {
                assert!(seen.insert(led), "{} {family:?}: LED {led:02X} twice", m.name);
                for (report, at) in protocol::places(m, led) {
                    assert!(report < m.reports() && at < 64, "{} LED {led:02X}", m.name);
                }
            }
            assert_eq!(map.zones.iter().map(|z| z.led_count).sum::<usize>(), map.leds.len());
            for zone in &map.zones {
                assert_eq!(zone.led_names.len(), zone.led_count, "{} {}", m.name, zone.name);
                if let candela_core::ZoneLayout::Matrix { width, height, map: cells } = &zone.layout {
                    assert_eq!(cells.len(), usize::from(*width) * usize::from(*height));
                    let mut placed: Vec<u16> = cells.iter().flatten().copied().collect();
                    placed.sort_unstable();
                    assert_eq!(placed, (0..zone.led_count as u16).collect::<Vec<_>>(), "{} {family:?} {}: a cell twice", m.name, zone.name);
                }
            }
            if let Lighting::Keys(board) = m.lighting {
                let (width, height) = board.grid();
                let keys = keys_of(board, family);
                let mut cells = std::collections::HashSet::new();
                for k in &keys {
                    assert!(k.col < width && k.row < height, "{} {}", m.name, k.name);
                    assert!(cells.insert((k.row, k.col)), "{} {family:?}: {} shares a cell", m.name, k.name);
                }
                let mut names = std::collections::HashSet::new();
                for k in &keys {
                    assert!(names.insert(k.name), "{} {family:?}: {} twice", m.name, k.name);
                }
            }
        }
    }
}

#[test]
fn led_numbers_stay_in_section_4s_ranges() {
    let highest = |ids: (u16, u16)| layout::all_leds(model(ids.0, ids.1)).into_iter().max().unwrap();
    assert_eq!(highest(MAGMA), 4);
    assert_eq!(highest(PYRO), 0x75);
    assert!(highest(VULCAN_II) <= 121);
    assert!(highest(VULCAN_II_MAX) <= 176);
    assert!(highest(VULCAN_II_MINI) <= 106);
    assert!(highest(VULCAN_II_MINI) <= 76);
    assert_eq!(highest(TB_VULCAN_II_TKL_PRO), 0x5A);
    // 144 numbers.
    assert_eq!(highest(VULCAN_100), 0x83);
    assert_eq!(highest(VULCAN_TKL), 0x5F);
}

#[test]
fn key_tables_spot_checks() {
    let find = |board: Board, family: Family, name: &str| {
        let k = keys_of(board, family).into_iter().find(|k| k.name == name).unwrap_or_else(|| panic!("{name}"));
        (k.led, k.row + 1, k.col)
    };
    assert_eq!(find(Board::Pyro, Family::Iso, "Esc"), (0x02, 1, 0));
    assert_eq!(find(Board::Pyro, Family::Iso, "Left Shift"), (0x00, 5, 0));
    assert_eq!(find(Board::Pyro, Family::Iso, "KP Enter"), (0x75, 5, 23));
    assert_eq!(find(Board::Pyro, Family::Iso, "#"), (0x4A, 4, 13));
    assert_eq!(find(Board::Pyro, Family::Ansi, "\\"), (0x51, 3, 14));
    assert!(keys_of(Board::Pyro, Family::Ansi).iter().all(|k| k.name != "#" && k.name != "\\ (ISO)"));
    assert_eq!(find(Board::VulcanII, Family::Iso, "Previous"), (0x76, 1, 20));
    assert_eq!(find(Board::VulcanII, Family::Iso, "Next"), (0x79, 1, 22));
    assert_eq!(find(Board::VulcanTkl, Family::Iso, "Mute"), (0x5C, 1, 16));
    assert_eq!(find(Board::VulcanTkl, Family::Ansi, "\\"), (0x51, 3, 14));
    // The Max's odd numbers, as given.
    for (name, led) in [("U", 0x3D), ("P", 0x2A), ("G", 0x1D), ("V", 0x21), ("Space", 0x28), ("F4", 0x1F), ("5", 0x1E)] {
        assert_eq!(find(Board::VulcanIIMax, Family::Ansi, name).0, led, "{name}");
    }
    assert_eq!(find(Board::VulcanIIMini, Family::Iso, "I"), (0x25, 2, 8));
    assert_eq!(find(Board::VulcanIIMini, Family::Iso, "U"), (0x26, 2, 7));
    assert_eq!(find(Board::VulcanIIMini, Family::Iso, "#"), (0x3E, 3, 12));
    assert_eq!(find(Board::VulcanIITklPro, Family::Iso, "Ins"), (0x5A, 2, 16));
    assert_eq!(find(Board::VulcanIITklPro, Family::Iso, "Z"), (0x3A, 5, 2));
    assert_eq!(find(Board::VulcanIITklPro, Family::Iso, "F12"), (0x0C, 1, 14));
    assert_eq!(find(Board::VulcanIITklPro, Family::Iso, "Right Alt"), (0x4D, 6, 11));
    assert_eq!(find(Board::Vulcan100, Family::Iso, "Esc"), (0x00, 1, 0));
    assert_eq!(find(Board::Vulcan100, Family::Iso, "F12"), (0x56, 1, 14));
    assert_eq!(find(Board::Vulcan100, Family::Iso, "#"), (0x60, 4, 13));
    assert_eq!(find(Board::Vulcan100, Family::Iso, "\\ (ISO)"), (0x09, 5, 1));
    assert_eq!(find(Board::Vulcan100, Family::Iso, "KP Enter"), (0x83, 5, 23));
    assert_eq!(find(Board::Vulcan100, Family::Ansi, "\\"), (0x51, 3, 14));
    assert!(keys_of(Board::Vulcan100, Family::Ansi).iter().all(|k| k.name != "#" && k.name != "\\ (ISO)"));
}

/// Section 16.2: the LED numbers of the keys only one layout has.
#[test]
fn ansi_iso_and_japanese_keys_have_section_16_2s_numbers() {
    let led = |board: Board, family: Family, name: &str| {
        keys_of(board, family)
            .into_iter()
            .find(|k| k.name == name)
            .map(|k| k.led)
    };
    for board in [
        Board::Pyro,
        Board::VulcanTkl,
        Board::VulcanTklJis,
        Board::VulcanII,
        Board::VulcanIIMax,
    ] {
        for (name, number) in [
            ("Yen", 0x4E),
            ("\\", 0x45),
            ("Muhenkan", 0x12),
            ("Henkan", 0x2D),
            ("Kana", 0x34),
        ] {
            assert_eq!(
                led(board, Family::Jis, name),
                Some(number),
                "{board:?} {name}"
            );
        }
        assert_eq!(led(board, Family::Jis, "\\ (ISO)"), None);
    }
    for board in [
        Board::Pyro,
        Board::VulcanTkl,
        Board::VulcanII,
        Board::VulcanIIMax,
    ] {
        assert_eq!(led(board, Family::Ansi, "\\"), Some(0x51));
        assert_eq!(led(board, Family::Iso, "\\"), None);
        assert_eq!(led(board, Family::Iso, "#"), Some(0x4A));
        assert_eq!(led(board, Family::Iso, "\\ (ISO)"), Some(0x06));
        let ansi = keys_of(board, Family::Ansi);
        assert!(
            ansi.iter().all(|k| k.led != 0x4A && k.led != 0x06),
            "{board:?}"
        );
    }
    assert_eq!(led(Board::VulcanIIMini, Family::Ansi, "\\"), Some(0x43));
    assert_eq!(led(Board::VulcanIIMini, Family::Iso, "#"), Some(0x3E));
    assert_eq!(
        led(Board::VulcanIIMini, Family::Iso, "\\ (ISO)"),
        Some(0x05)
    );
    let mini = keys_of(Board::VulcanIIMini, Family::Ansi);
    assert!(mini.iter().all(|k| k.led != 0x3E && k.led != 0x05));
    // The Japanese TKL Pro is a Japanese board whatever its reply says.
    let rig = Rig::new("09 09 6D 65 65 00 01 00 00");
    let d = rig.open(VULCAN_TKL_PRO_JIS);
    assert_eq!(d.total_leds(), 90);
    assert!(d.options().is_empty());
}

#[test]
fn the_vulcan_ii_is_the_pyro_with_three_media_keys() {
    let pyro = keys_of(Board::Pyro, Family::Iso);
    let vulcan = keys_of(Board::VulcanII, Family::Iso);
    assert_eq!(vulcan.len(), pyro.len() + 3);
    for k in &pyro {
        assert!(vulcan.contains(k), "{}", k.name);
    }
}

#[test]
fn the_japanese_max_moves_keys_as_section_9_says() {
    let jis = keys_of(Board::VulcanIIMax, Family::Jis);
    let at = |name: &str| jis.iter().find(|k| k.name == name).map(|k| (k.led, k.row + 1, k.col));
    for gone in ["`", "=", "'", "Right Alt"] {
        assert_eq!(at(gone), None, "{gone}");
    }
    assert_eq!(at("Hankaku"), Some((0x03, 2, 0)));
    assert_eq!(at("^"), Some((0x48, 2, 12)));
    assert_eq!(at("Yen"), Some((0x4E, 2, 13)));
    assert_eq!(at("@"), Some((0x43, 3, 12)));
    assert_eq!(at(":"), Some((0x44, 4, 12)));
    assert_eq!(at("Muhenkan"), Some((0x12, 6, 4)));
    assert_eq!(at("Henkan"), Some((0x2D, 6, 9)));
    assert_eq!(at("Kana"), Some((0x34, 6, 10)));
    assert_eq!(at("Backspace"), Some((0x50, 2, 14)));
    assert_eq!(at("["), Some((0x49, 3, 13)));
    assert_eq!(at("]"), Some((0x4A, 4, 13)));
    assert_eq!(at("Enter"), Some((0x52, 3, 14)));
    assert_eq!(at("\\"), Some((0x45, 5, 12)));
    assert_eq!(at("Right Shift"), Some((0x4B, 5, 14)));
    assert_eq!(at("Left Win"), Some((0x07, 6, 2)));
    assert_eq!(at("Left Alt"), Some((0x0C, 6, 3)));
    assert_eq!(at("Right Ctrl"), Some((0x4C, 6, 14)));
    // Rows stay in order, and the second LED under Left Win follows its key.
    assert!(jis.windows(2).all(|w| (w[0].row, w[0].col) < (w[1].row, w[1].col)));
    let map = layout::map(model(VULCAN_II_MAX.0, VULCAN_II_MAX.1), Family::Jis);
    let second = &map.zones[1];
    let candela_core::ZoneLayout::Matrix { width, map: cells, .. } = &second.layout else { panic!() };
    let i = second.led_names.iter().position(|n| n == "Left Win 2").unwrap() as u16;
    assert_eq!(cells[5 * usize::from(*width) + 2], Some(i));
}

#[test]
fn the_magmas_five_zones_run_left_to_right() {
    for ids in [MAGMA, TB_MAGMA, MAGMA_MINI] {
        let map = layout::map(model(ids.0, ids.1), Family::Iso);
        assert_eq!(map.leds, vec![0, 1, 2, 3, 4]);
        assert_eq!(map.zones.len(), 1);
        assert_eq!(map.zones[0].layout, candela_core::ZoneLayout::Linear);
        assert_eq!(map.zones[0].led_names, vec!["Zone 1", "Zone 2", "Zone 3", "Zone 4", "Zone 5"]);
    }
    // And the notes say which keys, approximately.
    let rig = Rig::new(MAGMA_INFO);
    let d = rig.open(MAGMA);
    assert!(d.capabilities().notes.iter().any(|n| n.contains("roughly")));
}

// ---------------------------------------------------------------------------
// Section 4: the layout hint

#[test]
fn the_layout_hint_reads_byte_6_and_nothing_on_the_pyro() {
    let reply = |b6: u8| protocol::info(&[0x09, 0x09, 0x6D, 0x65, 0x65, 0x00, b6, 0x00, 0x01]).unwrap();
    let hint = |ids: (u16, u16), b6: u8| protocol::layout_hint(model(ids.0, ids.1), &reply(b6));
    assert_eq!(hint(VULCAN_PRO, 0), Some(Family::Ansi));
    assert_eq!(hint(VULCAN_PRO, 1), Some(Family::Iso));
    assert_eq!(hint(VULCAN_PRO, 3), Some(Family::Iso));
    assert_eq!(hint(VULCAN_PRO, 9), None);
    assert_eq!(hint(VULCAN_TKL_PRO, 0), Some(Family::Ansi));
    assert_eq!(hint(VULCAN_II_MAX, 6), Some(Family::Jis));
    assert_eq!(hint(VULCAN_II_MAX, 0), Some(Family::Ansi));
    assert_eq!(hint(VULCAN_II_MAX, 1), Some(Family::Iso));
    assert_eq!(hint(VULCAN_II, 0), Some(Family::Ansi));
    assert_eq!(hint(VULCAN_II_MINI, 0), Some(Family::Ansi));
    // No Japanese table for the Mini, only ISO for the Turtle Beach TKL Pro.
    assert_eq!(hint(VULCAN_II_MINI, 6), None);
    assert_eq!(hint(TB_VULCAN_II_TKL_PRO, 0), None);
    assert_eq!(hint(VULCAN_II, 1), Some(Family::Iso));
    // The Pyro's bytes are unexplained; the Magma's zones don't care.
    assert_eq!(hint(PYRO, 0), None);
    assert_eq!(hint(PYRO, 1), None);
    assert_eq!(hint(MAGMA, 0), None);
}

#[test]
fn the_key_layout_follows_the_hint_and_the_users_choice() {
    let rig = Rig::new("09 09 6D 65 65 00 00 00 00");
    let mut d = rig.open(VULCAN_PRO);
    assert_eq!(d.total_leds(), 104);
    let options = d.options();
    assert_eq!(options.len(), 1);
    assert_eq!(options[0].key, OPT_LAYOUT);
    d.set_option(OPT_LAYOUT, &serde_json::json!("ISO")).unwrap();
    assert_eq!(d.total_leds(), 105);
    d.set_option(OPT_LAYOUT, &serde_json::json!("JIS")).unwrap();
    assert_eq!(d.total_leds(), 109);
    assert!(
        d.set_option(OPT_LAYOUT, &serde_json::json!("Dvorak"))
            .is_err()
    );
    d.set_option(OPT_LAYOUT, &serde_json::json!(LAYOUT_AUTO))
        .unwrap();
    assert_eq!(d.total_leds(), 104);
    // The Pyro takes its first table, ISO, whatever byte 6 holds.
    let rig = Rig::new("09 09 6D 65 65 00 00 00 00");
    assert_eq!(rig.open(PYRO).total_leds(), 105);
    // Boards with one table offer no choice (the Magma's only option is section
    // 11.1's).
    for ids in [VULCAN_TKL_PRO_JIS, TB_VULCAN_II_TKL_PRO, MAGMA] {
        let rig = Rig::new(info_for(ids));
        assert!(rig.open(ids).options().iter().all(|o| o.key != OPT_LAYOUT), "{ids:04x?}");
    }
}

// ---------------------------------------------------------------------------
// Reading: reply matching, retries, Windows' 9-byte buffers

#[test]
fn replies_are_matched_by_id_and_length_byte() {
    assert_eq!(protocol::status(&hex("05 01 00 00")), None);
    assert_eq!(protocol::status(&hex("04")), None);
    assert_eq!(protocol::status(&hex("04 02 00 00")), Some(Status::Other(2)));
    assert_eq!(protocol::status(&hex("04 06 00 00")), Some(Status::Other(6)));
    assert_eq!(protocol::info(&hex("09 08 6A 65 64 01 03 00 00")), None);
    assert_eq!(protocol::info(&hex("0E 05 01 00 00")), None);
    assert_eq!(protocol::info(&hex("09 09")), None);
    assert_eq!(protocol::switch_state(&hex("0E 04 01 00 00")), None);
    assert_eq!(protocol::switch_state(&hex("0E 05 02 00 00")), None);
    assert_eq!(protocol::switch_state(&hex("09 05 01 00 00")), None);
    // A reply that isn't the information counts as none.
    let rig = Rig::new("04 01 00 00");
    let d = rig.open(MAGMA);
    assert_eq!(d.info().firmware, None);
}

#[test]
fn a_failed_read_goes_once_more_then_candela_carries_on() {
    let (mut d, rig) = started(MAGMA, MAGMA_INFO);
    d.stop().unwrap();
    rig.clear();
    rig.queue(0x04, &[Answer::Fail, Answer::Fail, Answer::Fail]);
    d.start().unwrap();
    // Two tries, then the switch anyway.
    assert_eq!(rig.trail(), vec![Step::Read(0x04, 4), Step::Read(0x04, 4), Step::Feature(hex(SWITCH_ON))]);
}

#[test]
fn right_after_plug_in_reads_go_on_for_a_few_hundred_ms() {
    // Three more tries, 100 ms apart, for the information...
    let rig = Rig::new(MAGMA_INFO);
    rig.queue(0x09, &[Answer::Fail, Answer::Fail, Answer::Fail]);
    let mut d = rig.open(MAGMA);
    assert_eq!(d.info().firmware.as_deref(), Some("1.06"));
    // ... and for the first status reads.
    rig.clear();
    rig.queue(0x04, &[Answer::Fail, Answer::Fail, Answer::Fail]);
    d.start().unwrap();
    assert_eq!(rig.reads(), vec![(0x04, 4); 4]);
    assert_eq!(Timing::REAL.retry, Duration::from_millis(100));
    assert_eq!(RETRIES, 1);
    assert_eq!(RETRIES_PLUGGED_IN, 3);
}

#[test]
fn an_unplugged_keyboard_is_an_error_at_once() {
    let rig = Rig::new(MAGMA_INFO);
    rig.queue(0x09, &[Answer::Gone]);
    assert!(matches!(rig.open_with(MAGMA, NO_WAIT), Err(DeviceError::Disconnected)));
    let (mut d, rig) = started(MAGMA, MAGMA_INFO);
    d.stop().unwrap();
    rig.queue(0x04, &[Answer::Gone]);
    assert!(matches!(d.start(), Err(DeviceError::Disconnected)));
}

#[test]
fn windows_reads_a_refused_short_report_into_9_bytes() {
    let mut rig = Rig::new(MAGMA_INFO);
    rig.refuse_short = true;
    rig.wide = true;
    let mut d = rig.open(MAGMA);
    d.start().unwrap();
    assert_eq!(rig.reads(), vec![(0x09, 9), (0x0E, 5), (0x0E, 9), (0x04, 4), (0x04, 9)]);
    assert_eq!(d.info().firmware.as_deref(), Some("1.06"));
    // Elsewhere a refused read isn't tried with another length.
    let mut rig = Rig::new(MAGMA_INFO);
    rig.refuse_short = true;
    let mut d = rig.open(MAGMA);
    rig.clear();
    d.start().unwrap();
    assert!(rig.reads().iter().all(|&(_, len)| len == 4), "{:?}", rig.reads());
}

#[test]
fn a_busy_keyboard_is_read_until_ready() {
    let rig = Rig::new(MAGMA_INFO);
    let mut d = rig.open(MAGMA);
    rig.clear();
    let busy = Answer::Bytes(hex("04 03 00 00"));
    rig.queue(0x04, &[busy.clone(), busy.clone(), busy]);
    d.start().unwrap();
    assert_eq!(rig.reads(), vec![(0x04, 4); 4]);
    assert_eq!(rig.features(), vec![hex(SWITCH_ON)]);
}

#[test]
fn a_keyboard_busy_for_100_reads_is_taken_over_anyway() {
    let rig = Rig::new(MAGMA_INFO);
    rig.steady(0x04, "04 03 00 00");
    let mut d = rig.open(MAGMA);
    rig.clear();
    d.start().unwrap();
    assert_eq!(rig.reads().len(), 100);
    d.write_frame(&[RED; 5]).unwrap();
    assert_eq!(rig.features(), vec![hex(SWITCH_ON)]);
    assert_eq!(rig.outputs().len(), 1);
}

#[test]
fn status_02_and_06_dont_hold_the_start() {
    for state in ["04 02 00 00", "04 06 00 00"] {
        let rig = Rig::new(MAGMA_INFO);
        rig.steady(0x04, state);
        let mut d = rig.open(MAGMA);
        rig.clear();
        d.start().unwrap();
        assert_eq!(rig.trail(), vec![Step::Read(0x04, 4), Step::Feature(hex(SWITCH_ON))], "{state}");
    }
}

#[test]
fn a_status_that_cant_be_read_doesnt_stop_the_frames() {
    let rig = Rig::new(MAGMA_INFO);
    rig.shared.lock().unwrap().steady.remove(&0x04);
    let mut d = rig.open(MAGMA);
    d.start().unwrap();
    d.write_frame(&[GREEN; 5]).unwrap();
    assert_eq!(rig.features(), vec![hex(SWITCH_ON)]);
    assert_eq!(rig.outputs().len(), 1);
}

// ---------------------------------------------------------------------------
// Section 7: sequences; section 8: limits

#[test]
fn section_8_limits() {
    assert_eq!(MAX_FPS, 30.0);
    assert_eq!(Timing::REAL.busy, Duration::from_millis(25));
    assert_eq!(STATUS_READS, 100);
    assert!(Timing::REAL.after_switch >= Duration::from_millis(20));
    assert!(Timing::REAL.frame_gap >= Duration::from_secs(1) / 30);
    let rig = Rig::new(MAGMA_INFO);
    let d = rig.open(MAGMA);
    let caps = d.capabilities();
    assert_eq!(caps.output.max_fps(), Some(30.0));
    assert_eq!(caps.keepalive_ms, None);
    assert_eq!(
        d.resend(),
        Resend {
            first: Some(Duration::from_secs(1)),
            every: Some(Duration::from_secs(1)),
        }
    );
}

#[test]
fn start_reads_the_status_turns_control_on_waits_and_sends_the_frame() {
    let timing = Timing {
        after_switch: Duration::from_millis(20),
        ..NO_WAIT
    };
    let rig = Rig::new(MAGMA_INFO);
    let mut d = rig.open_with(MAGMA, timing).unwrap();
    rig.clear();
    d.start().unwrap();
    d.write_frame(&[RED; 5]).unwrap();
    let timed = rig.timed();
    let steps: Vec<Step> = timed.iter().map(|(_, _, s)| s.clone()).collect();
    assert_eq!(steps, vec![Step::Read(0x04, 4), Step::Feature(hex(SWITCH_ON)), Step::Output(output(&hex("A1 01 40 FF FF FF FF FF")))]);
    assert!(timed[2].0 - timed[1].0 >= Duration::from_millis(20));
}

#[test]
fn frames_before_start_wait_for_it() {
    let rig = Rig::new(MAGMA_INFO);
    let mut d = rig.open(MAGMA);
    rig.clear();
    d.write_frame(&[BLUE; 5]).unwrap();
    assert!(rig.trail().is_empty());
    d.start().unwrap();
    assert_eq!(rig.features(), vec![hex(SWITCH_ON)]);
    assert_eq!(rig.outputs(), vec![output(&hex("A1 01 40 00 00 00 00 00 00 00 00 00 00 FF FF FF FF FF"))]);
}

#[test]
fn frames_go_out_only_when_they_change_and_again_when_forgotten() {
    let (mut d, rig) = started(MAGMA, MAGMA_INFO);
    d.write_frame(&[RED; 5]).unwrap();
    d.write_frame(&[RED; 5]).unwrap();
    assert_eq!(rig.outputs().len(), 1);
    d.write_frame(&[GREEN; 5]).unwrap();
    assert_eq!(rig.outputs().len(), 2);
    // The service's resend: forget, then the same frame.
    d.forget_shown();
    d.write_frame(&[GREEN; 5]).unwrap();
    assert_eq!(rig.outputs().len(), 3);
    assert_eq!(rig.outputs()[1], rig.outputs()[2]);
    // The colours go out as given: the keyboard's brightness isn't touched, and
    // Candela's own is already in them.
    d.write_frame(&[Rgb::new(0x10, 0x20, 0x30); 5]).unwrap();
    assert_eq!(rig.outputs()[3], output(&hex("A1 01 40 10 10 10 10 10 20 20 20 20 20 30 30 30 30 30")));
    assert_eq!(rig.features(), Vec::<Vec<u8>>::new());
}

#[test]
fn multi_report_frames_go_back_to_back_in_order() {
    for ids in [
        PYRO,
        VULCAN_PRO,
        VULCAN_TKL_PRO,
        VULCAN_TKL_PRO_JIS,
        VULCAN_II,
        VULCAN_II_MAX,
        VULCAN_II_MINI,
        TB_VULCAN_II_TKL_PRO,
    ] {
        let (mut d, rig) = started(ids, VULCAN_II_INFO);
        d.write_frame(&vec![Rgb::WHITE; d.total_leds()]).unwrap();
        let trail = rig.trail();
        let n = model(ids.0, ids.1).reports();
        assert_eq!(trail.len(), n, "{ids:04x?}: {trail:02X?}");
        for (i, step) in trail.iter().enumerate() {
            let Step::Output(b) = step else { panic!("{ids:04x?}: {step:02X?}") };
            assert_eq!((b[1], b[2]), (0xA1, i as u8 + 1));
        }
    }
}

#[test]
fn frames_are_paced_to_30_a_second() {
    let timing = Timing {
        frame_gap: Timing::REAL.frame_gap,
        ..NO_WAIT
    };
    let rig = Rig::new(MAGMA_INFO);
    let mut d = rig.open_with(MAGMA, timing).unwrap();
    d.start().unwrap();
    rig.clear();
    for c in [RED, GREEN, BLUE, Rgb::WHITE] {
        d.write_frame(&[c; 5]).unwrap();
    }
    let times: Vec<Instant> = rig.timed().into_iter().map(|(t, _, _)| t).collect();
    assert_eq!(times.len(), 4);
    for w in times.windows(2) {
        assert!(w[1] - w[0] >= Duration::from_millis(33), "{:?}", w[1] - w[0]);
    }
}

#[test]
fn stop_turns_software_control_off_and_nothing_else() {
    for ids in second_ids() {
        let (mut d, rig) = started(ids, info_for(ids));
        d.write_frame(&vec![RED; d.total_leds()]).unwrap();
        rig.clear();
        d.stop().unwrap();
        assert_eq!(rig.trail(), vec![Step::Feature(hex(SWITCH_OFF))], "{ids:04x?}");
    }
    // Nothing to hand back when Candela never took over.
    let rig = Rig::new(MAGMA_INFO);
    let mut d = rig.open(MAGMA);
    rig.clear();
    d.stop().unwrap();
    assert!(rig.trail().is_empty());
}

#[test]
fn a_wake_runs_start_again_and_sends_the_whole_frame() {
    let (mut d, rig) = started(MAGMA, MAGMA_INFO);
    d.write_frame(&[RED; 5]).unwrap();
    // The service stops and starts the device after a wake.
    d.stop().unwrap();
    rig.clear();
    d.start().unwrap();
    assert_eq!(
        rig.trail(),
        vec![Step::Read(0x04, 4), Step::Feature(hex(SWITCH_ON)), Step::Output(output(&hex("A1 01 40 FF FF FF FF FF")))]
    );
}

#[test]
fn when_software_control_was_turned_off_start_runs_again() {
    let (mut d, rig) = started(MAGMA, MAGMA_INFO);
    d.write_frame(&[RED; 5]).unwrap();
    // Within 5 seconds the switch isn't read.
    rig.advance(Duration::from_secs(4));
    d.write_frame(&[GREEN; 5]).unwrap();
    assert!(!rig.reads().iter().any(|&(id, _)| id == 0x0E));
    // After 5 seconds it is; it still reads on: nothing more.
    rig.steady(0x0E, SWITCH_ON);
    rig.advance(Duration::from_secs(1));
    rig.clear();
    d.write_frame(&[BLUE; 5]).unwrap();
    assert_eq!(rig.trail(), vec![Step::Read(0x0E, 5), Step::Output(output(&hex("A1 01 40 00 00 00 00 00 00 00 00 00 00 FF FF FF FF FF")))]);
    // Another program turned it off: Start again, then the frame.
    rig.steady(0x0E, SWITCH_OFF);
    rig.advance(SWITCH_CHECK_EVERY);
    rig.clear();
    d.write_frame(&[RED; 5]).unwrap();
    assert_eq!(
        rig.trail(),
        vec![
            Step::Read(0x0E, 5),
            Step::Read(0x04, 4),
            Step::Feature(hex(SWITCH_ON)),
            Step::Output(output(&hex("A1 01 40 FF FF FF FF FF"))),
        ]
    );
    // A switch read that fails changes nothing.
    rig.queue(0x0E, &[Answer::Fail, Answer::Fail]);
    rig.advance(SWITCH_CHECK_EVERY);
    rig.clear();
    d.write_frame(&[GREEN; 5]).unwrap();
    assert_eq!(rig.features(), Vec::<Vec<u8>>::new());
    assert_eq!(rig.outputs().len(), 1);
}

#[test]
fn opening_only_logs_a_switch_another_program_left_on() {
    let rig = Rig::new(MAGMA_INFO);
    rig.steady(0x0E, SWITCH_ON);
    let mut d = rig.open(MAGMA);
    assert!(rig.features().is_empty() && rig.outputs().is_empty());
    d.start().unwrap();
    assert_eq!(rig.features(), vec![hex(SWITCH_ON)]);
}

#[test]
fn a_frame_of_the_wrong_size_is_refused_without_sending() {
    let (mut d, rig) = started(VULCAN_II, VULCAN_II_INFO);
    assert!(d.write_frame(&[RED; 5]).is_err());
    assert!(rig.trail().is_empty());
}

#[test]
fn sleep_offers_its_own_lighting_which_hands_it_back() {
    let (mut d, rig) = started(MAGMA, MAGMA_INFO);
    let sleep = d.sleep_lighting();
    assert!(!sleep.off_and_dim);
    assert_eq!(sleep.effects.len(), 1);
    assert!(!sleep.effects[0].stored);
    assert!(d.show_sleep(&SleepShow::Off).is_err());
    assert!(d.show_sleep(&SleepShow::Dim { level: 0.3, last: &[] }).is_err());
    assert!(rig.trail().is_empty());
    d.show_sleep(&SleepShow::Effect(OWN_LIGHTING)).unwrap();
    assert_eq!(rig.trail(), vec![Step::Feature(hex(SWITCH_OFF))]);
    // After the wake: stop (nothing more to hand back), then start.
    rig.clear();
    d.stop().unwrap();
    assert!(rig.trail().is_empty());
    d.start().unwrap();
    assert_eq!(rig.features(), vec![hex(SWITCH_ON)]);
}

#[test]
fn the_notes_tell_what_to_do_when_colours_dont_show() {
    let rig = Rig::new(MAGMA_INFO);
    let d = rig.open(MAGMA);
    let notes = d.capabilities().notes.join(" ");
    assert!(notes.contains("AIMO") && notes.contains("Swarm II"), "{notes}");
    assert!(notes.contains("saves nothing"));
}

#[test]
fn the_device_describes_itself() {
    let rig = Rig::new(MAGMA_INFO);
    let d = rig.open(TB_MAGMA);
    let info = d.info();
    assert_eq!(info.name, "Turtle Beach Magma");
    assert_eq!(info.vendor, "Turtle Beach");
    assert_eq!(info.kind, DeviceKind::Keyboard);
    assert_eq!(info.driver, DRIVER);
    let rig = Rig::new(VULCAN_II_INFO);
    assert_eq!(rig.open(VULCAN_II_MAX).info().name, "ROCCAT Vulcan II Max");
}

// ---------------------------------------------------------------------------
// Section 11.1: taking over the saved effect (the Magma family, opt-in)

const ZONE_IDS: [(u16, u16); 3] = [MAGMA, TB_MAGMA, MAGMA_MINI];
const PER_KEY_IDS: [(u16, u16); 10] = [
    PYRO,
    VULCAN_PRO,
    VULCAN_TKL_PRO,
    VULCAN_TKL_PRO_JIS,
    VULCAN_II,
    TB_VULCAN_II,
    VULCAN_II_MAX,
    TB_VULCAN_II_MAX,
    VULCAN_II_MINI,
    TB_VULCAN_II_TKL_PRO,
];

/// Section 11.1's example for profile 2.
const DARK_CUSTOM_2: &str = "11 1A 02 0B 01 45 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 7E 00";

/// The 26 bytes of the one stored-lighting write for `profile`.
fn dark_custom(profile: u8) -> Vec<u8> {
    let Out::Feature(bytes) = protocol::dark_custom(profile) else { unreachable!() };
    bytes
}

/// `bytes` with its last two bytes made the checksum of section 5 of the rest.
fn summed(mut bytes: Vec<u8>) -> Vec<u8> {
    let n = bytes.len();
    let sum = protocol::checksum(&bytes[..n - 2]);
    bytes[n - 2..].copy_from_slice(&sum.to_le_bytes());
    bytes
}

/// An opened keyboard with "Take over the saved effect" on, not started yet.
fn opened_taking_over(ids: (u16, u16)) -> (Roccat<Probe>, Rig) {
    let rig = Rig::new(info_for(ids));
    let mut d = rig.open(ids);
    d.set_option(OPT_TAKE_OVER, &serde_json::json!(true)).unwrap();
    rig.clear();
    (d, rig)
}

/// A gate for `ids` with the option on and software control on.
fn gate_taking_over(ids: (u16, u16)) -> Gate {
    let mut gate = gate_on(ids, false);
    gate.set_take_over(true);
    gate
}

fn stored_writes(rig: &Rig) -> Vec<Vec<u8>> {
    rig.features().into_iter().filter(|f| f[0] == 0x11).collect()
}

#[test]
fn section_11_1_the_bytes_for_profile_2_are_the_example() {
    assert_eq!(dark_custom(2), hex(DARK_CUSTOM_2));
    // 0x11 + 0x1A + 0x02 + 0x0B + 0x01 + 0x45 = 0x7E, low byte first.
    assert_eq!(protocol::checksum(&hex(DARK_CUSTOM_2)[..24]), 0x7E);
    // Section 5's own example of the checksum.
    let golden_14 = hex("11 1A 00 09 06 45 00 00 00 FF 00 00 FF 00 00 00 FF 00 00 FF FF FF FF FF 77 08");
    assert_eq!(protocol::checksum(&golden_14[..24]), 0x0877);
    for profile in 0..5u8 {
        let bytes = dark_custom(profile);
        assert_eq!(bytes.len(), 26);
        assert_eq!(&bytes[..9], &[0x11, 0x1A, profile, 0x0B, 0x01, 0x45, 0x00, 0x00, 0x00]);
        assert!(bytes[9..24].iter().all(|&b| b == 0), "the colours are dark");
        assert_eq!(&bytes[24..], &[0x7C + profile, 0x00]);
    }
    // And that is what the driver sends, for the profile the keyboard reads.
    let (mut d, rig) = opened_taking_over(MAGMA);
    d.start().unwrap();
    assert_eq!(stored_writes(&rig), vec![hex(DARK_CUSTOM_2)]);
}

#[test]
fn section_11_1_the_option_is_the_magma_familys_off_by_default() {
    for ids in ZONE_IDS {
        let rig = Rig::new(MAGMA_INFO);
        let d = rig.open(ids);
        let options = d.options();
        assert_eq!(options.len(), 1, "{ids:04x?}");
        let o = &options[0];
        assert_eq!(o.key, OPT_TAKE_OVER);
        assert_eq!(o.label, "Take over the saved effect");
        assert_eq!((&o.value, &o.default), (&serde_json::json!(false), &serde_json::json!(false)));
        assert_eq!(o.kind, candela_core::OptionKind::Bool);
        assert_eq!(o.group.as_deref(), Some(OPTION_GROUP_OUTPUT));
        assert!(!o.on_device, "Candela keeps the choice; the keyboard doesn't");
        for words in ["\"custom\"", "active profile", "dark custom", "can't put the old one back", "Swarm II", "stays dark"] {
            assert!(o.help.contains(words), "{words}: {}", o.help);
        }
    }
    for ids in PER_KEY_IDS.into_iter().chain(FIRST_IDS) {
        let rig = Rig::new(VULCAN_II_INFO);
        let mut d = rig.open(ids);
        assert!(d.options().iter().all(|o| o.key != OPT_TAKE_OVER), "{ids:04x?}");
        assert!(d.set_option(OPT_TAKE_OVER, &serde_json::json!(true)).is_err(), "{ids:04x?}");
    }
}

#[test]
fn section_11_1_option_off_sends_no_0x11_and_reads_no_profile() {
    for ids in ZONE_IDS {
        let rig = Rig::new(MAGMA_INFO);
        let mut d = rig.open(ids);
        d.start().unwrap();
        d.write_frame(&[RED; 5]).unwrap();
        rig.steady(0x0E, SWITCH_OFF);
        rig.advance(SWITCH_CHECK_EVERY);
        d.write_frame(&[GREEN; 5]).unwrap();
        d.stop().unwrap();
        d.start().unwrap();
        assert_eq!(rig.features(), vec![hex(SWITCH_ON), hex(SWITCH_ON), hex(SWITCH_OFF), hex(SWITCH_ON)], "{ids:04x?}");
        assert!(!rig.reads().iter().any(|&(id, _)| id == 0x05), "{ids:04x?}");
        // Turned on and off again before a Start: nothing either.
        d.set_option(OPT_TAKE_OVER, &serde_json::json!(true)).unwrap();
        d.set_option(OPT_TAKE_OVER, &serde_json::json!(false)).unwrap();
        d.stop().unwrap();
        rig.clear();
        d.start().unwrap();
        assert_eq!(rig.features(), vec![hex(SWITCH_ON)]);
        assert!(!rig.reads().iter().any(|&(id, _)| id == 0x05));
    }
}

#[test]
fn section_11_1_a_per_key_model_never_sends_it() {
    for ids in PER_KEY_IDS {
        let rig = Rig::new(VULCAN_II_INFO);
        let mut d = rig.open(ids);
        // Even forced past the options, the driver and the gate refuse.
        d.take_over_saved = true;
        d.link.gate.set_take_over(true);
        d.start().unwrap();
        d.write_frame(&vec![RED; d.total_leds()]).unwrap();
        d.stop().unwrap();
        assert_eq!(rig.features(), vec![hex(SWITCH_ON), hex(SWITCH_OFF)], "{ids:04x?}");
        assert!(!rig.reads().iter().any(|&(id, _)| id == 0x05), "{ids:04x?}");
        let gate = gate_taking_over(ids);
        for profile in 0..=255u8 {
            assert!(gate.check(&protocol::dark_custom(profile)).is_err(), "{ids:04x?}: profile {profile}");
        }
        assert!(gate.check_read(0x05, 4).is_err(), "{ids:04x?}");
        // Nor through the port.
        rig.clear();
        assert!(d.link.send(&protocol::dark_custom(0)).is_err());
        assert!(rig.trail().is_empty());
    }
}

#[test]
fn section_11_1_the_sequence_after_the_switch_and_before_the_first_frame() {
    let timing = Timing {
        after_switch: Duration::from_millis(20),
        ..NO_WAIT
    };
    for ids in ZONE_IDS {
        let rig = Rig::new(MAGMA_INFO);
        let mut d = rig.open_with(ids, timing).unwrap();
        d.set_option(OPT_TAKE_OVER, &serde_json::json!(true)).unwrap();
        rig.clear();
        // Ready before the switch, then busy twice after the write (section 5).
        rig.queue(0x04, &[Answer::Bytes(hex("04 01 00 00")), Answer::Bytes(hex("04 03 00 00")), Answer::Bytes(hex("04 03 00 00"))]);
        d.start().unwrap();
        d.write_frame(&[RED; 5]).unwrap();
        let timed = rig.timed();
        let steps: Vec<Step> = timed.iter().map(|(_, _, s)| s.clone()).collect();
        assert_eq!(
            steps,
            vec![
                Step::Read(0x04, 4),
                Step::Feature(hex(SWITCH_ON)),
                Step::Read(0x05, 4),
                Step::Feature(hex(DARK_CUSTOM_2)),
                Step::Read(0x04, 4),
                Step::Read(0x04, 4),
                Step::Read(0x04, 4),
                Step::Output(output(&hex("A1 01 40 FF FF FF FF FF"))),
            ],
            "{ids:04x?}"
        );
        // The pause after the switch comes before the profile read.
        assert!(timed[2].0 - timed[1].0 >= Duration::from_millis(20));
        for (_, side, step) in &timed {
            if matches!(step, Step::Feature(_) | Step::Read(..)) {
                assert_eq!(*side, Side::Control);
            }
        }
    }
}

#[test]
fn section_11_1_a_failed_or_strange_profile_read_skips_the_write_and_frames_go() {
    for reply in [None, Some("05 04 05 05"), Some("05 04 FF 05"), Some("05 03 02 05"), Some("0E 05 01 00 00")] {
        let (mut d, rig) = opened_taking_over(MAGMA);
        match reply {
            None => rig.queue(0x05, &[Answer::Fail, Answer::Fail]),
            Some(r) => rig.steady(0x05, r),
        }
        d.start().unwrap();
        d.write_frame(&[BLUE; 5]).unwrap();
        assert!(stored_writes(&rig).is_empty(), "{reply:?}");
        assert_eq!(rig.features(), vec![hex(SWITCH_ON)], "{reply:?}");
        assert_eq!(rig.outputs(), vec![output(&hex("A1 01 40 00 00 00 00 00 00 00 00 00 00 FF FF FF FF FF"))], "{reply:?}");
    }
    // A keyboard unplugged during the read is an error, as everywhere.
    let (mut d, rig) = opened_taking_over(MAGMA);
    rig.queue(0x05, &[Answer::Gone]);
    assert!(matches!(d.start(), Err(DeviceError::Disconnected)));
    assert!(stored_writes(&rig).is_empty());
}

#[test]
fn section_11_1_a_refused_short_read_on_windows_goes_again_into_9_bytes() {
    let mut rig = Rig::new(MAGMA_INFO);
    rig.refuse_short = true;
    rig.wide = true;
    let mut d = rig.open(MAGMA);
    d.set_option(OPT_TAKE_OVER, &serde_json::json!(true)).unwrap();
    rig.clear();
    d.start().unwrap();
    assert!(rig.reads().contains(&(0x05, 9)));
    assert_eq!(stored_writes(&rig), vec![hex(DARK_CUSTOM_2)]);
}

#[test]
fn section_11_1_written_once_per_start_not_on_a_retake_nor_again_for_the_same_profile() {
    let (mut d, rig) = opened_taking_over(MAGMA);
    d.start().unwrap();
    d.write_frame(&[RED; 5]).unwrap();
    assert_eq!(stored_writes(&rig), vec![hex(DARK_CUSTOM_2)]);
    // The switch taken back while running: no profile read, no write.
    rig.clear();
    rig.steady(0x0E, SWITCH_OFF);
    rig.advance(SWITCH_CHECK_EVERY);
    d.write_frame(&[GREEN; 5]).unwrap();
    assert_eq!(rig.features(), vec![hex(SWITCH_ON)]);
    assert!(!rig.reads().iter().any(|&(id, _)| id == 0x05));
    rig.steady(0x0E, SWITCH_ON);
    // Stop writes nothing new.
    rig.clear();
    d.stop().unwrap();
    assert_eq!(rig.trail(), vec![Step::Feature(hex(SWITCH_OFF))]);
    // Start again on the same profile: read, but already written in this run.
    d.start().unwrap();
    assert!(stored_writes(&rig).is_empty());
    assert!(rig.reads().contains(&(0x05, 4)));
    // Another profile is active now (the keyboard's own keys): written for it.
    rig.steady(0x05, "05 04 03 05");
    d.stop().unwrap();
    rig.clear();
    d.start().unwrap();
    assert_eq!(stored_writes(&rig), vec![dark_custom(3)]);
    // Reopened in the same run of the service (a replug): not again.
    drop(d);
    let mut d = rig.open(MAGMA);
    d.set_option(OPT_TAKE_OVER, &serde_json::json!(true)).unwrap();
    rig.clear();
    d.start().unwrap();
    assert!(stored_writes(&rig).is_empty());
    // Turning it off and on again in the same run changes nothing for that profile.
    d.set_option(OPT_TAKE_OVER, &serde_json::json!(false)).unwrap();
    d.set_option(OPT_TAKE_OVER, &serde_json::json!(true)).unwrap();
    assert!(stored_writes(&rig).is_empty());
    // Turned off before, a new run of the service writes it once more.
    let new_run = |old: &Rig| {
        let mut rig = Rig::new(MAGMA_INFO);
        rig.replaced.kept = old.replaced.kept.clone();
        let mut d = rig.open(MAGMA);
        d.set_option(OPT_TAKE_OVER, &serde_json::json!(true)).unwrap();
        d.start().unwrap();
        (stored_writes(&rig), rig)
    };
    let (written, rig2) = new_run(&rig);
    assert_eq!(written, vec![hex(DARK_CUSTOM_2)]);
    // Left on, the runs after that don't.
    let (written, rig3) = new_run(&rig2);
    assert!(written.is_empty());
    assert!(new_run(&rig3).0.is_empty());
}

#[test]
fn section_11_1_turned_on_while_running_starts_again_with_the_write() {
    let (mut d, rig) = started(MAGMA, MAGMA_INFO);
    d.write_frame(&[RED; 5]).unwrap();
    rig.clear();
    d.set_option(OPT_TAKE_OVER, &serde_json::json!(true)).unwrap();
    assert_eq!(
        rig.trail(),
        vec![
            Step::Read(0x04, 4),
            Step::Feature(hex(SWITCH_ON)),
            Step::Read(0x05, 4),
            Step::Feature(hex(DARK_CUSTOM_2)),
            Step::Read(0x04, 4),
            Step::Output(output(&hex("A1 01 40 FF FF FF FF FF"))),
        ]
    );
    // Before Start, turning it on only arms the next Start.
    let (mut d, rig) = opened_taking_over(TB_MAGMA);
    assert!(rig.trail().is_empty());
    d.set_option(OPT_TAKE_OVER, &serde_json::json!(true)).unwrap();
    assert!(rig.trail().is_empty());
}

#[test]
fn section_11_1_the_gate_refuses_every_other_0x11() {
    for ids in ZONE_IDS {
        let gate = gate_taking_over(ids);
        for profile in 0..5 {
            assert!(gate.check(&protocol::dark_custom(profile)).is_ok(), "{ids:04x?}: profile {profile}");
        }
        let good = hex(DARK_CUSTOM_2);
        let refused = |bytes: Vec<u8>, what: &str| {
            assert!(gate.check(&Out::Feature(bytes.clone())).is_err(), "{ids:04x?}: {what}: {bytes:02X?}");
        };
        // Another effect (with its own right checksum): every one but custom.
        for effect in (0..=255u8).filter(|&e| e != 0x0B) {
            let mut b = good.clone();
            b[3] = effect;
            refused(summed(b), "effect");
        }
        // Another speed, brightness, bytes 6 to 8 or any colour.
        for at in [4, 5, 6, 7, 8].into_iter().chain(9..24) {
            for v in [0x00u8, 0x01, 0x0B, 0x45, 0x80, 0xFF] {
                let mut b = good.clone();
                if b[at] == v {
                    continue;
                }
                b[at] = v;
                refused(summed(b), &format!("byte {at} = {v:02X}"));
            }
        }
        // Another length byte, or another length.
        for len_byte in [0x00u8, 0x19, 0x1B, 0x79, 0xFF] {
            let mut b = good.clone();
            b[1] = len_byte;
            refused(summed(b), "length byte");
        }
        for len in [0, 1, 3, 24, 25, 27, 28, 64, 65, 284, 332, 365, 371, 377, 443, 542] {
            let mut b = good.clone();
            b.resize(len, 0);
            refused(b, &format!("{len} bytes"));
        }
        // A wrong checksum.
        for (lo, hi) in [(0x7F, 0x00), (0x7D, 0x00), (0x7E, 0x01), (0x00, 0x7E), (0x00, 0x00), (0xFF, 0xFF)] {
            let mut b = good.clone();
            b[24] = lo;
            b[25] = hi;
            refused(b, "checksum");
        }
        // Profile 5 and up, even with the right checksum.
        for profile in 5..=255u8 {
            refused(dark_custom(profile), &format!("profile {profile}"));
        }
        // Generation 1's reset, `11 03 04`.
        refused(hex("11 03 04"), "the reset");
        // Without the option, or with software control off, nothing passes.
        let mut off = gate_on(ids, false);
        assert!(off.check(&Out::Feature(good.clone())).is_err());
        off.set_take_over(true);
        off.set_take_over(false);
        assert!(off.check(&Out::Feature(good.clone())).is_err());
        let mut idle = Gate::new(ids.0, ids.1);
        idle.set_take_over(true);
        assert!(idle.check(&Out::Feature(good.clone())).is_err(), "before the switch");
        // Once through for a profile, not again for it.
        let mut once = gate_taking_over(ids);
        once.sent(&Out::Feature(good.clone()));
        assert!(once.check(&Out::Feature(good.clone())).is_err());
        assert!(once.check(&protocol::dark_custom(3)).is_ok());
    }
}

#[test]
fn section_11_1_with_the_option_on_only_the_switch_and_that_report_pass() {
    for ids in second_ids() {
        let gate = gate_taking_over(ids);
        let zones = ZONE_IDS.contains(&ids);
        let mut allowed = vec![hex(SWITCH_ON), hex(SWITCH_OFF)];
        if zones {
            allowed.extend((0..5).map(dark_custom));
        }
        for id in 0..=255u8 {
            for &len in LENGTHS {
                for fill in [&[][..], &[0x05, 0x01][..], &[0x1A, 0x02, 0x0B, 0x01, 0x45][..], &[0xFF; 4][..]] {
                    let out = feature(id, len, fill);
                    let Out::Feature(bytes) = &out else { unreachable!() };
                    assert_eq!(gate.check(&out).is_ok(), allowed.contains(bytes), "{ids:04x?}: {bytes:02X?}");
                }
            }
        }
        for bytes in &allowed {
            assert!(gate.check(&Out::Feature(bytes.clone())).is_ok(), "{ids:04x?}: {bytes:02X?}");
        }
        // Reads: 0x05 joins the list on the Magma family only, at 4 bytes or 9.
        let mut reads = vec![(0x04, 4), (0x04, 9), (0x09, 9), (0x0E, 5), (0x0E, 9)];
        if zones {
            reads.extend([(0x05, 4), (0x05, 9)]);
        }
        for id in 0..=255u8 {
            for len in (0..=70usize).chain([128, 256, 1044]) {
                assert_eq!(gate.check_read(id, len).is_ok(), reads.contains(&(id, len)), "{ids:04x?}: {id:02X} {len}");
            }
        }
    }
}

#[test]
fn section_11_1_the_notes_say_what_the_option_does() {
    let rig = Rig::new(MAGMA_INFO);
    let mut d = rig.open(MAGMA);
    let notes = d.capabilities().notes.join(" ");
    assert!(notes.contains("Take over the saved effect") && notes.contains("AIMO"), "{notes}");
    d.set_option(OPT_TAKE_OVER, &serde_json::json!(true)).unwrap();
    let notes = d.capabilities().notes.join(" ");
    assert!(!notes.contains("saves nothing"), "{notes}");
    assert!(notes.contains("dark custom") && notes.contains("stays dark"), "{notes}");
    // Per-key boards have no such option, and their note doesn't name it.
    let rig = Rig::new(VULCAN_II_INFO);
    let notes = rig.open(VULCAN_II).capabilities().notes.join(" ");
    assert!(!notes.contains("Take over the saved effect") && notes.contains("saves nothing"), "{notes}");
}

// ---------------------------------------------------------------------------
// Section 16.7: generation 1

const PROGRAM_RUNS: &str = "15 00 01";
const PROGRAM_GONE: &str = "15 00 00";
const LIVE_ON: &str = "13 08 01 00 00 00 00 00";
const LIVE_OFF: &str = "13 08 00 00 00 00 00 00";

/// A keyboard of generation 1, whose status has 3 bytes.
fn first_rig() -> Rig {
    let rig = Rig::new("");
    // Whatever Candela would ask of generation 2 fails here.
    rig.shared.lock().unwrap().steady.clear();
    rig.steady(0x04, "04 01 00");
    rig
}

fn first_started(ids: (u16, u16)) -> (Roccat<Probe>, Rig) {
    let rig = first_rig();
    let mut d = rig.open(ids);
    d.start().unwrap();
    rig.clear();
    (d, rig)
}

/// A frame's seven reports, the bytes given at these places of the 448 and zeros
/// elsewhere, after the header.
fn first_frame(lit: &[(usize, u8)]) -> Vec<Vec<u8>> {
    let mut bytes = vec![0u8; 7 * 64];
    bytes[..4].copy_from_slice(&hex("A1 01 01 B4"));
    for &(at, value) in lit {
        bytes[at] = value;
    }
    bytes.chunks(64).map(output).collect()
}

#[test]
fn first_generation_golden_packets() {
    assert_eq!(protocol::program(true), Out::Feature(hex(PROGRAM_RUNS)));
    assert_eq!(protocol::program(false), Out::Feature(hex(PROGRAM_GONE)));
    assert_eq!(protocol::live(true), Out::Feature(hex(LIVE_ON)));
    assert_eq!(protocol::live(false), Out::Feature(hex(LIVE_OFF)));
    // LED 0 red: the first report `A1 01 01 B4 FF`, the other six all 00.
    let mut golden = vec![output(&hex("A1 01 01 B4 FF"))];
    golden.resize(7, output(&[]));
    assert_eq!(first_frame(&[(4, 0xFF)]), golden);
    for ids in FIRST_IDS {
        let (mut d, rig) = first_started(ids);
        d.write_frame(&one_led(&d, 0, RED)).unwrap();
        assert_eq!(rig.outputs(), golden, "{ids:04x?}");
    }
}

#[test]
fn first_generation_starts_and_stops_with_its_two_switches() {
    let status = || Step::Read(0x04, 3);
    let on = |text: &str| Step::Feature(hex(text));
    for ids in FIRST_IDS {
        let rig = first_rig();
        let mut d = rig.open(ids);
        d.start().unwrap();
        assert_eq!(
            rig.trail(),
            vec![status(), on(PROGRAM_RUNS), status(), on(LIVE_ON), status()],
            "{ids:04x?}"
        );
        d.write_frame(&vec![RED; d.total_leds()]).unwrap();
        rig.clear();
        d.stop().unwrap();
        assert_eq!(rig.trail(), vec![on(LIVE_OFF), status(), on(PROGRAM_GONE), status()], "{ids:04x?}");
        // Nothing to hand back twice, and no frame while it is stopped.
        rig.clear();
        d.stop().unwrap();
        d.write_frame(&vec![BLUE; d.total_leds()]).unwrap();
        assert!(rig.trail().is_empty());
        // A wake: Start again, with the last colours.
        d.start().unwrap();
        assert_eq!(rig.features(), vec![hex(PROGRAM_RUNS), hex(LIVE_ON)]);
        assert_eq!(rig.outputs().len(), 7);
        // The PC sleeps: its own lighting.
        rig.clear();
        d.show_sleep(&SleepShow::Effect(OWN_LIGHTING)).unwrap();
        assert_eq!(rig.features(), vec![hex(LIVE_OFF), hex(PROGRAM_GONE)]);
    }
}

#[test]
fn first_generation_waits_150_ms_after_each_switch_and_until_it_isnt_busy() {
    assert_eq!(Timing::REAL.after_first, Duration::from_millis(150));
    let timing = Timing { after_first: Duration::from_millis(150), ..NO_WAIT };
    let rig = first_rig();
    let mut d = rig.open_with(VULCAN_120, timing).unwrap();
    let (ready, busy) = (Answer::Bytes(hex("04 01 00")), Answer::Bytes(hex("04 03 00")));
    // Busy once after the first switch: read again before the second goes out.
    rig.queue(0x04, &[ready, busy]);
    d.start().unwrap();
    d.stop().unwrap();
    let timed = rig.timed();
    let steps: Vec<Step> = timed.iter().map(|(_, _, s)| s.clone()).collect();
    let status = || Step::Read(0x04, 3);
    let on = |text: &str| Step::Feature(hex(text));
    assert_eq!(
        steps,
        vec![
            status(),
            on(PROGRAM_RUNS),
            status(),
            status(),
            on(LIVE_ON),
            status(),
            on(LIVE_OFF),
            status(),
            on(PROGRAM_GONE),
            status(),
        ]
    );
    for (i, _) in steps.iter().enumerate().filter(|(_, s)| matches!(s, Step::Feature(_))) {
        assert!(timed[i + 1].0 - timed[i].0 >= Duration::from_millis(150), "after step {i}");
    }
}

/// The frame's bytes run on through the seven reports, with no header after the first.
#[test]
fn a_first_generation_frame_runs_on_from_report_to_report() {
    let red_green_blue = Rgb::new(1, 2, 3);
    // LED n: group n / 12 of 36 bytes from byte 4, red at n % 12 in it, green 12 later,
    // blue 24 later.
    for (name, led, at) in [
        ("Esc", 0x00, 4),
        // Its blue is the second report's first byte.
        ("2", 0x0C, 40),
        // The last LED: its green is the seventh report's fourth byte.
        ("KP Enter", 0x83, 375),
    ] {
        let (mut d, rig) = first_started(VULCAN_100);
        let i = d.zones[0].led_names.iter().position(|n| n == name).unwrap();
        assert_eq!(d.leds[i], led);
        d.write_frame(&one_led(&d, led, red_green_blue)).unwrap();
        assert_eq!(rig.outputs(), first_frame(&[(at, 1), (at + 12, 2), (at + 24, 3)]), "{name}");
    }
    assert_eq!(first_frame(&[(40 + 24, 3)])[1][1], 3);
    assert_eq!(first_frame(&[(375 + 12, 2)])[6][1 + 3], 2);
}

#[test]
fn first_generation_reports_are_1_ms_apart_and_frames_30() {
    let timing = Timing { frame_gap: Timing::REAL.frame_gap, ..NO_WAIT };
    let rig = first_rig();
    let mut d = rig.open_with(VULCAN_TKL, timing).unwrap();
    d.start().unwrap();
    assert_eq!(d.capabilities().output.max_fps(), Some(30.0));
    rig.clear();
    for c in [RED, GREEN, GREEN, BLUE] {
        d.write_frame(&vec![c; d.total_leds()]).unwrap();
    }
    let times: Vec<Instant> = rig.timed().into_iter().map(|(t, _, _)| t).collect();
    // The second green isn't a new frame.
    assert_eq!(times.len(), 3 * 7);
    for frame in times.chunks(7) {
        assert!(frame.windows(2).all(|w| w[1] - w[0] >= Duration::from_millis(1)), "{frame:?}");
    }
    for (a, b) in times.iter().zip(&times[7..]).step_by(7) {
        assert!(*b - *a >= Duration::from_millis(30), "{:?}", *b - *a);
    }
}

/// Section 11 on generation 1: of all feature reports only the four of section 16.7,
/// so not the stored lighting 0x0D, the reset `11 03 04` or generation 2's switch.
#[test]
fn only_the_first_generations_switches_pass_its_gate() {
    let allowed = [PROGRAM_RUNS, PROGRAM_GONE, LIVE_ON, LIVE_OFF].map(hex);
    for ids in FIRST_IDS {
        let mut gate = gate_on(ids, true);
        gate.set_take_over(true);
        for id in 0..=255u8 {
            for &len in LENGTHS {
                for fill in [&[][..], &[0x00, 0x01], &[0x08, 0x00], &[0x08, 0x01], &[0x05, 0x01], &[0x03, 0x04], &[0xFF; 4]] {
                    let out = feature(id, len, fill);
                    let Out::Feature(bytes) = &out else { unreachable!() };
                    assert_eq!(gate.check(&out).is_ok(), allowed.contains(bytes), "{ids:04x?}: {bytes:02X?}");
                }
            }
            for len in (0..=70usize).chain([128, 256, 443, 1044]) {
                let own = id == 0x04 && (len == 3 || len == 9);
                assert_eq!(gate.check_read(id, len).is_ok(), own, "{ids:04x?}: read {id:02X} {len}");
            }
        }
        // The mute light, the level and every other byte stay 00.
        for good in &allowed {
            for at in 1..good.len() {
                for v in [0x01u8, 0x02, 0x45, 0xFF] {
                    let mut b = good.clone();
                    b[at] = v;
                    assert_eq!(gate.check(&Out::Feature(b.clone())).is_ok(), allowed.contains(&b), "{b:02X?}");
                }
            }
        }
        for profile in 0..5 {
            assert!(gate.check(&protocol::dark_custom(profile)).is_err());
        }
    }
}

#[test]
fn first_generation_frames_pass_only_whole_and_while_live() {
    for ids in FIRST_IDS {
        let m = model(ids.0, ids.1);
        let white: Vec<(u16, Rgb)> = layout::all_leds(m).into_iter().map(|n| (n, Rgb::WHITE)).collect();
        let [Out::Whole(full)] = &protocol::frame(m, true, &white)[..] else { panic!("one whole frame") };
        let [Out::Whole(blank)] = &protocol::frame(m, true, &[])[..] else { panic!("one whole frame") };
        let mut gate = Gate::new(ids.0, ids.1);
        assert!(gate.check(&Out::Whole(blank.clone())).is_err(), "before live colours");
        gate.sent(&protocol::program(true));
        assert!(gate.check(&Out::Whole(blank.clone())).is_err(), "a program runs, but no live colours");
        gate.sent(&protocol::live(true));
        assert!(gate.check(&Out::Whole(full.clone())).is_ok());
        assert!(gate.check(&Out::Whole(blank.clone())).is_ok());
        // None of its reports alone.
        assert!(full.iter().all(|r| gate.check(&Out::Output(r.clone())).is_err()));
        // Colour only where an LED is; the header to the letter.
        for at in 0..7 * 64 {
            let (report, offset) = (at / 64, 1 + at % 64);
            let mut frame = blank.clone();
            frame[report][offset] ^= 0x55;
            let lights = at >= 4 && full[report][offset] != 0;
            assert_eq!(gate.check(&Out::Whole(frame)).is_ok(), lights, "{ids:04x?}: byte {at}");
        }
        let refused = |frame: Vec<Vec<u8>>, what: &str| assert!(gate.check(&Out::Whole(frame)).is_err(), "{what}");
        refused(blank[..6].to_vec(), "six reports");
        refused(blank.iter().chain(&blank[1..2]).cloned().collect(), "eight reports");
        refused(blank.iter().map(|r| r[1..].to_vec()).collect(), "no leading zero");
        refused(Vec::new(), "nothing");
        for r in 0..7 {
            let mut frame = blank.clone();
            frame[r].push(0);
            refused(frame, "a long report");
            let mut frame = blank.clone();
            frame[r][0] = 1;
            refused(frame, "a report id");
        }
        gate.sent(&protocol::live(false));
        assert!(gate.check(&Out::Whole(blank.clone())).is_err(), "after live colours");
        // Generation 2 takes no such frame.
        for other in second_ids() {
            assert!(gate_on(other, true).check(&Out::Whole(blank.clone())).is_err(), "{other:04x?}");
        }
    }
}

#[test]
fn the_first_generation_is_asked_for_nothing_but_its_status() {
    for ids in FIRST_IDS {
        let (mut d, rig) = first_started(ids);
        assert_eq!(d.info().firmware, None);
        for c in [RED, GREEN, BLUE] {
            rig.advance(SWITCH_CHECK_EVERY);
            d.write_frame(&vec![c; d.total_leds()]).unwrap();
        }
        assert!(rig.reads().is_empty(), "{:?}", rig.reads());
        assert_eq!(rig.outputs().len(), 3 * 7);
        d.stop().unwrap();
        assert!(rig.reads().iter().all(|&r| r == (0x04, 3)));
    }
    // A short read that Windows refuses goes again into 9 bytes, as everywhere.
    let mut rig = first_rig();
    (rig.refuse_short, rig.wide) = (true, true);
    rig.open(VULCAN_100).start().unwrap();
    assert_eq!(rig.reads(), [(0x04, 3), (0x04, 9)].repeat(3));
}

#[test]
fn a_first_generation_status_that_cant_be_read_doesnt_stop_the_frames() {
    let rig = first_rig();
    rig.shared.lock().unwrap().steady.clear();
    let mut d = rig.open(VULCAN_120);
    d.start().unwrap();
    d.write_frame(&vec![RED; d.total_leds()]).unwrap();
    assert_eq!(rig.features(), vec![hex(PROGRAM_RUNS), hex(LIVE_ON)]);
    assert_eq!(rig.outputs().len(), 7);
}

/// The two messages of a stop don't depend on each other.
#[test]
fn a_first_generation_stop_goes_on_after_a_failed_message() {
    let (mut d, rig) = first_started(VULCAN_100);
    rig.shared.lock().unwrap().refused = vec![0x13];
    assert!(d.stop().is_err());
    assert_eq!(rig.features(), vec![hex(LIVE_OFF), hex(PROGRAM_GONE)]);
}

#[test]
fn first_generation_layouts_are_the_users_choice() {
    for (ids, choices, leds) in [
        (VULCAN_100, vec!["Automatic", "ISO", "ANSI"], [105, 104]),
        (VULCAN_TKL, vec!["Automatic", "ISO", "ANSI", "JIS"], [86, 85]),
    ] {
        let mut d = first_rig().open(ids);
        let candela_core::OptionKind::Choice { options } = &d.options()[0].kind else { panic!("a choice") };
        assert_eq!(options, &choices, "{ids:04x?}");
        // Nothing tells the layout: the first table.
        assert_eq!(d.total_leds(), leds[0]);
        d.set_option(OPT_LAYOUT, &serde_json::json!("ANSI")).unwrap();
        assert_eq!(d.total_leds(), leds[1]);
    }
}

#[test]
fn the_first_generation_describes_itself() {
    let names = FIRST_IDS.map(|ids| first_rig().open(ids).info().name.clone());
    assert_eq!(names, ["ROCCAT Vulcan 100 AIMO", "ROCCAT Vulcan 120/121/122 AIMO", "ROCCAT Vulcan TKL"]);
    let notes = first_rig().open(VULCAN_100).capabilities().notes;
    assert_eq!(notes, vec![NOTE_FIRST.to_string()]);
}
