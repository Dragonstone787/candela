//! The driver against a link that answers with the golden bytes of section 13 of
//! `docs/protocols/asetek.md` (and records everything it is given).

use super::gate::{Gate, Port};
use super::link::{Fault, Link, LinkResult};
use super::models::{CORSAIR, MODELS, RECOGNISED_ONLY, Variant};
use super::usb::{Layout, fits};
use super::wire::{self, Curve, Message, command};
use super::*;
use crate::corsair_guard::{Guard, TAKEN};
use crate::listing::{self, Driven};
use crate::usbxpress::library::{self as xpress, Calls, Export, Runner, Text};
use crate::usbxpress::tests::{Called, Fake, FakeDevice};
use candela_core::{RescueBy, StillWear};
use nusb::ErrorKind;
use nusb::transfer::Direction;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

// ---- A link that answers with the golden bytes ----

/// What the link was given.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Event {
    Take,
    GiveBack,
    /// A vendor control request: request, value, index.
    Control(u8, u16, u16),
    Write(Vec<u8>),
}

type Answer = Box<dyn FnMut(&[u8]) -> Option<Vec<u8>> + Send>;
/// An answer that doesn't change, for the tables of wrong ones.
type Fixed = Box<dyn Fn(&[u8]) -> Option<Vec<u8>> + Send>;

struct State {
    events: Vec<Event>,
    /// The answer to the last write, until it is read.
    pending: Option<Vec<u8>>,
    answer: Answer,
    /// What taking the cooler fails with, if anything.
    take: Option<Fault>,
}

#[derive(Clone)]
struct Mock(Arc<Mutex<State>>);

impl Mock {
    fn new(answer: impl FnMut(&[u8]) -> Option<Vec<u8>> + Send + 'static) -> Self {
        Mock(Arc::new(Mutex::new(State {
            events: Vec::new(),
            pending: None,
            answer: Box::new(answer),
            take: None,
        })))
    }

    /// A cooler of `pid`'s variant that answers everything as section 13 does.
    fn golden(pid: u16) -> Self {
        match model_of(CORSAIR, pid).unwrap().variant {
            Variant::G5 => Mock::new(g5_answer),
            Variant::G6 => Mock::new(g6_answer),
        }
    }

    fn events(&self) -> Vec<Event> {
        self.0.lock().unwrap().events.clone()
    }

    fn writes(&self) -> Vec<Vec<u8>> {
        self.events()
            .into_iter()
            .filter_map(|e| match e {
                Event::Write(w) => Some(w),
                _ => None,
            })
            .collect()
    }

    fn clear(&self) {
        self.0.lock().unwrap().events.clear();
    }

    fn answer(&self, answer: impl FnMut(&[u8]) -> Option<Vec<u8>> + Send + 'static) {
        self.0.lock().unwrap().answer = Box::new(answer);
    }

    fn take_fails(&self, f: Option<Fault>) {
        self.0.lock().unwrap().take = f;
    }
}

impl Link for Mock {
    fn take(&mut self) -> LinkResult<()> {
        let mut s = self.0.lock().unwrap();
        if let Some(f) = s.take.clone() {
            return Err(f);
        }
        s.events.push(Event::Take);
        Ok(())
    }

    fn give_back(&mut self) {
        self.0.lock().unwrap().events.push(Event::GiveBack);
    }

    fn vendor_out(&mut self, request: u8, value: u16, index: u16) -> LinkResult<()> {
        self.0.lock().unwrap().events.push(Event::Control(request, value, index));
        Ok(())
    }

    fn write(&mut self, data: &[u8]) -> LinkResult<()> {
        let mut s = self.0.lock().unwrap();
        s.events.push(Event::Write(data.to_vec()));
        s.pending = (s.answer)(data);
        Ok(())
    }

    fn read(&mut self, buf: &mut [u8], _: Duration) -> LinkResult<usize> {
        let mut s = self.0.lock().unwrap();
        let reply = s.pending.take().ok_or(Fault::Timeout)?;
        let n = reply.len().min(buf.len());
        buf[..n].copy_from_slice(&reply[..n]);
        Ok(n)
    }
}

/// Section 13's G5 status reply.
const G5_STATUS: [u8; 32] = [
    0x04, 0xB0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x09, 0x60, 0x1F, 0x14, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x06, 0x0D, 0x00, 0x00, 0x00, 0x00, 0x00,
];

/// The status report with the echo of `command`.
fn g5_status(command: u8) -> Vec<u8> {
    let mut s = G5_STATUS.to_vec();
    s[11] = command;
    s
}

/// A G5 cooler: every message answered by the status that echoes it.
fn g5_answer(m: &[u8]) -> Option<Vec<u8>> {
    Some(g5_status(m[0]))
}

/// A G6 cooler: section 13's replies; a setting is echoed.
fn g6_answer(m: &[u8]) -> Option<Vec<u8>> {
    Some(match m {
        [0xAA] => vec![0xAA, 0x00, 0x00, 0x01, 0x02, 0x03, 0x04],
        [0xA9] => vec![0xA9, 0x00, 0x00, 0x1E, 0x07, 0x00],
        [0x31] => vec![0x31, 0x00, 0x00, 0x0A, 0x8C],
        [0x41, c] => vec![0x41, 0x00, 0x00, *c, 0x03, 0x20],
        [c, ..] => vec![*c, 0x00, 0x00],
        [] => return None,
    })
}

/// No waits; never closed for silence unless a test says so.
const TEST: Timing = Timing {
    reply: Duration::ZERO,
    quiet: Duration::ZERO,
    silent: Duration::from_secs(3600),
    programs: Duration::ZERO,
    owed_every: Duration::ZERO,
};

fn gate(pid: u16) -> Gate {
    Gate::for_device(CORSAIR, pid).unwrap()
}

/// None of Corsair's programs runs.
fn none_runs() -> Running {
    Box::new(|| MakersApp::NoneRuns)
}

fn open_with(mock: &Mock, pid: u16, timing: Timing) -> Cooler<Mock> {
    connect(mock.clone(), gate(pid), "3-1", Guard::none(), timing, Opening::Service, none_runs()).unwrap()
}

fn open(mock: &Mock, pid: u16) -> Cooler<Mock> {
    open_with(mock, pid, TEST)
}

/// Opened as the emergency service's rescue opens it.
fn open_for_rescue(mock: &Mock, pid: u16) -> Cooler<Mock> {
    connect(mock.clone(), gate(pid), "3-1", Guard::none(), TEST, Opening::Rescue, none_runs()).unwrap()
}

const H80I_GT: u16 = 0x0C02;
const H115I: u16 = 0x0C0A;
const H150I_PRO: u16 = 0x0C12;
const H115I_PRO: u16 = 0x0C13;
const H80I_PRO: u16 = 0x0C16;

fn g5_pids() -> Vec<u16> {
    MODELS.iter().filter(|m| m.variant == Variant::G5).map(|m| m.pid).collect()
}

fn g6_pids() -> Vec<u16> {
    MODELS
        .iter()
        .filter(|m| m.variant == Variant::G6 && !m.reads_only)
        .map(|m| m.pid)
        .collect()
}

fn hex(s: &str) -> Vec<u8> {
    s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
}

const CLEAR_TO_SEND: Event = Event::Control(0x02, 0x0002, 0);
const EMPTY_BUFFERS: Event = Event::Control(0x02, 0x0001, 0);

/// What a G5 message takes on the link: the cooler taken, its buffers emptied, the
/// message, the cooler given back.
fn g5_exchange(m: &[u8]) -> Vec<Event> {
    vec![Event::Take, EMPTY_BUFFERS, Event::Write(m.to_vec()), Event::GiveBack]
}

fn g6_exchange(m: &[u8]) -> Vec<Event> {
    vec![Event::Take, Event::Write(m.to_vec()), Event::GiveBack]
}

// ---- Section 13: the golden packets ----

#[test]
fn g5_messages_are_the_golden_packets() {
    let cases: [(Message, &str); 8] = [
        (
            wire::configuration(Some(Rgb::new(0x00, 0x80, 0xFF))),
            "10 00 80 FF 00 00 00 FF 00 00 2D 00 00 01 00 00 01 00 01",
        ),
        (wire::configuration(None), "10 00 00 00 00 00 00 FF 00 00 2D 00 00 00 00 00 01 00 01"),
        (wire::g5_curve(&Curve::flat(40)), "11 00 00 3B 3C 3C 3C 3C 28 28 64 64 64 64"),
        (wire::g5_curve(&Curve::flat(100)), "11 00 00 3B 3C 3C 3C 3C 64 64 64 64 64 64"),
        (
            wire::g5_curve(&Curve::filled(&[(25, 30), (35, 50), (45, 80)])),
            "11 00 19 23 2D 3C 3C 3C 1E 32 50 64 64 64",
        ),
        (wire::g5_pump(50.0), "13 32"),
        (wire::g5_pump(100.0), "13 42"),
        (wire::g5_status(), "14 00 00 00"),
    ];
    for (m, golden) in cases {
        assert_eq!(m.bytes(), hex(golden), "{golden}");
        for pid in g5_pids() {
            assert!(gate(pid).message(m.bytes()).is_ok(), "{golden} to {pid:04x}");
        }
    }
}

#[test]
fn the_g5_status_reply_reads_as_section_13_says() {
    let st = wire::status(&G5_STATUS, command::STATUS).unwrap();
    assert_eq!(st.fan_rpm, 1200);
    assert_eq!(st.pump_rpm, 2400);
    assert!((st.liquid - 31.4).abs() < 1e-4, "{}", st.liquid);
    assert_eq!(wire::version(st.firmware), "1.0.6.13");
    // Another echo, or another length, isn't the answer.
    assert!(wire::status(&G5_STATUS, command::PUMP).is_err());
    assert!(wire::status(&G5_STATUS[..31], command::STATUS).is_err());
    let mut longer = G5_STATUS.to_vec();
    longer.push(0);
    assert!(wire::status(&longer, command::STATUS).is_err());
}

#[test]
fn g6_messages_are_the_golden_packets() {
    let cases: [(Message, &str); 11] = [
        (wire::g6_firmware(), "AA"),
        (wire::g6_liquid(), "A9"),
        (wire::g6_pump_speed(), "31"),
        (wire::g6_fan_speed(1), "41 01"),
        (wire::g6_pump(100.0), "30 64"),
        (wire::g6_pump(50.0), "30 32"),
        (wire::g6_fan(2, 100.0), "42 02 64"),
        (
            wire::g6_curve(0, &Curve::filled(&[(25, 30), (35, 50), (45, 80)])),
            "40 00 19 23 2D 3C 3C 3C 3C 1E 32 50 64 64 64 64",
        ),
        (wire::g6_colours(Rgb::new(0xFF, 0x88, 0x44)), "56 02 FF 88 44 FF 88 44"),
        (wire::g6_show(), "55 01"),
        (wire::g6_fan(0, 40.0), "42 00 28"),
    ];
    for (m, golden) in cases {
        assert_eq!(m.bytes(), hex(golden), "{golden}");
        assert!(gate(H150I_PRO).message(m.bytes()).is_ok(), "{golden}");
    }
}

#[test]
fn the_g6_replies_read_as_section_13_says() {
    assert_eq!(wire::firmware(&hex("AA 00 00 01 02 03 04")).map(wire::version), Ok("1.2.3.4".into()));
    let t = wire::liquid(&hex("A9 00 00 1E 07 00")).unwrap();
    assert!((t - 30.7).abs() < 1e-4, "{t}");
    assert_eq!(wire::pump_speed(&hex("31 00 00 0A 8C")), Ok(2700));
    assert_eq!(wire::fan_speed(&hex("41 00 00 01 03 20"), 1), Ok(800));
    // A reply for another fan is a failed reading.
    assert!(wire::fan_speed(&hex("41 00 00 01 03 20"), 0).is_err());
    // Below zero the tenths are taken away; tenths above 9 are no reading.
    let t = wire::liquid(&hex("A9 00 00 FE 05 00")).unwrap();
    assert!((t + 2.5).abs() < 1e-4, "{t}");
    assert!(wire::liquid(&hex("A9 00 00 1E 0A 00")).is_err());
    // The firmware reply is exactly 7 bytes with AA first.
    assert!(wire::firmware(&hex("AA 00 00 01 02 03")).is_err());
    assert!(wire::firmware(&hex("AA 00 00 01 02 03 04 05")).is_err());
    assert!(wire::firmware(&hex("A9 00 00 01 02 03 04")).is_err());
    // Settings are echoed.
    assert!(wire::echoed(&hex("30 00 00"), command::PUMP_DUTY).is_ok());
    assert!(wire::echoed(&hex("42 00 00"), command::PUMP_DUTY).is_err());
    assert!(wire::echoed(&[], command::PUMP_DUTY).is_err());
}

/// Section 13's control requests: clear to send at the opening (both variants), and
/// empty buffers before each G5 message.
#[test]
fn the_control_requests_are_the_golden_ones() {
    let g5 = Mock::golden(H80I_GT);
    let _c = open(&g5, H80I_GT);
    let config = hex("10 00 00 00 00 00 00 FF 00 00 2D 00 00 00 00 00 01 00 01");
    assert_eq!(
        g5.events(),
        vec![Event::Take, CLEAR_TO_SEND, EMPTY_BUFFERS, Event::Write(config), Event::GiveBack]
    );
    let g6 = Mock::golden(H115I_PRO);
    let _c = open(&g6, H115I_PRO);
    assert_eq!(g6.events()[..4], [Event::Take, CLEAR_TO_SEND, Event::Write(vec![0xAA]), Event::GiveBack]);
    // G6 gets no other control request.
    assert_eq!(g6.events().iter().filter(|e| matches!(e, Event::Control(..))).count(), 1);
}

// ---- The gate (section 11, instruction 10) ----

/// Every row of section 11, as messages.
fn forbidden_messages() -> Vec<Vec<u8>> {
    let mut out = vec![
        hex("21"),
        hex("21 00"),
        hex("21 00 00 00"),
        hex("12 28"),
        hex("12 64"),
        hex("22"),
        hex("22 00"),
        hex("23 01"),
        hex("23 05"),
        hex("4B"),
        hex("4B 00"),
        hex("32 00"),
        hex("32 01"),
        hex("32 02"),
        hex("5E 01"),
        hex("5F 01 FF 00 00"),
        hex("5F 00 00 00 00 FF 00 00 00 FF 00 00"),
        hex("53"),
        hex("53 01 00"),
        hex("52 01"),
        hex("58 01"),
        hex("61"),
        hex("62"),
    ];
    // The safety profile: 4A, 19 bytes, a CRC-16.
    let mut profile = vec![0x4A];
    profile.extend((0..19).map(|i| i * 3));
    profile.extend([0x12, 0x34]);
    out.push(profile);
    out.push(vec![0x4A; 22]);
    // G5 pump values outside 32 to 42.
    out.extend((0x00..=0x31).chain(0x43..=0xFF).map(|v| vec![0x13, v]));
    out
}

/// The writes `0c16` never gets (the last row of section 11).
fn g6_writes() -> Vec<Vec<u8>> {
    vec![
        hex("30 64"),
        hex("30 32"),
        hex("42 00 64"),
        hex("42 01 28"),
        hex("40 00 19 23 2D 3C 3C 3C 3C 1E 32 50 64 64 64 64"),
        hex("56 02 FF 88 44 FF 88 44"),
        hex("55 01"),
    ]
}

/// The commands each kind of cooler may get.
fn allowed_commands(pid: u16) -> &'static [u8] {
    let m = model_of(CORSAIR, pid).unwrap();
    match m.variant {
        Variant::G5 => &[0x10, 0x11, 0x13, 0x14],
        Variant::G6 if m.reads_only => &[0xAA, 0xA9, 0x31, 0x41],
        Variant::G6 => &[0xAA, 0xA9, 0x31, 0x41, 0x30, 0x42, 0x40, 0x56, 0x55],
    }
}

/// `m` is refused, and through the port the link sees nothing at all: not even the
/// cooler is taken.
fn refused_before_the_link(pid: u16, m: &[u8]) {
    assert!(gate(pid).message(m).is_err(), "{m:02X?} to {pid:04x} passes the gate");
    let mock = Mock::golden(pid);
    let mut port = Port::new(mock.clone(), gate(pid), Guard::none(), Duration::ZERO);
    let r = port.exchange(&Message::raw(m));
    assert!(matches!(r, Err(Fault::Refused(_))), "{m:02X?} to {pid:04x}: {r:?}");
    assert_eq!(mock.events(), [], "{m:02X?} to {pid:04x} reached the link");
}

#[test]
fn every_row_of_section_11_is_refused_before_the_link_sees_a_byte() {
    for m in MODELS {
        for f in forbidden_messages() {
            refused_before_the_link(m.pid, &f);
        }
    }
    for w in g6_writes() {
        refused_before_the_link(H80I_PRO, &w);
    }
    // G6 messages to G5 coolers and G5 messages to G6 coolers.
    for pid in g5_pids() {
        for w in g6_writes() {
            refused_before_the_link(pid, &w);
        }
        for r in [hex("AA"), hex("A9"), hex("31"), hex("41 00")] {
            refused_before_the_link(pid, &r);
        }
    }
    for pid in g6_pids().into_iter().chain([H80I_PRO]) {
        for m in [
            hex("10 00 80 FF 00 00 00 FF 00 00 2D 00 00 01 00 00 01 00 01"),
            hex("11 00 00 3B 3C 3C 3C 3C 64 64 64 64 64 64"),
            hex("13 42"),
            hex("14 00 00 00"),
        ] {
            refused_before_the_link(pid, &m);
        }
    }
}

/// Every command byte the variant doesn't use, at every length up to 24 and with three
/// kinds of content, is refused before the link sees a byte; so is the empty message.
#[test]
fn a_sweep_of_the_other_command_bytes_is_refused_before_the_link() {
    for m in MODELS {
        refused_before_the_link(m.pid, &[]);
        let allowed = allowed_commands(m.pid);
        for c in (0..=0xFFu8).filter(|c| !allowed.contains(c)) {
            for len in 1..=24usize {
                for fill in [0x00u8, 0xFF, 0x64] {
                    let mut msg = vec![fill; len];
                    msg[0] = c;
                    refused_before_the_link(m.pid, &msg);
                }
                let counting: Vec<u8> = std::iter::once(c).chain((1..len).map(|i| i as u8)).collect();
                refused_before_the_link(m.pid, &counting);
            }
        }
    }
}

/// The commands a variant uses, in the shapes it may not have: other lengths, values
/// out of range, other fixed bytes, a channel the model lacks.
#[test]
fn allowed_commands_in_other_shapes_are_refused() {
    let config = hex("10 00 80 FF 00 00 00 FF 00 00 2D 00 00 01 00 00 01 00 01");
    let curve = hex("11 00 00 3B 3C 3C 3C 3C 28 28 64 64 64 64");
    for pid in g5_pids() {
        let mut bad = Vec::new();
        // The configuration: every fixed byte changed, lit anything but 0 or 1, dark
        // with a colour, another length.
        for i in [4, 5, 6, 7, 8, 9, 10, 11, 12, 14, 15, 16, 17, 18] {
            let mut m = config.clone();
            m[i] ^= 0x01;
            bad.push(m);
        }
        let mut m = config.clone();
        m[13] = 2;
        bad.push(m);
        let mut m = config.clone();
        m[13] = 0;
        bad.push(m);
        bad.push(config[..18].to_vec());
        bad.push([config.clone(), vec![0]].concat());
        // The alert off (byte 16 = 0), DC fans (byte 18 = 0), the alert at another
        // temperature.
        let mut m = config.clone();
        m[16] = 0;
        bad.push(m);
        let mut m = config.clone();
        m[18] = 0;
        bad.push(m);
        let mut m = config.clone();
        m[10] = 0x50;
        bad.push(m);
        // Curves: not at full speed by 60 °C, a duty below 20 %, temperatures going
        // down, above 60 °C, the second byte not 0, another length.
        bad.push(hex("11 00 00 3B 3C 3C 3C 3C 28 28 64 64 64 50"));
        bad.push(hex("11 00 00 3B 3C 3C 3C 3D 28 28 64 64 64 64"));
        bad.push(hex("11 00 00 3B 3C 3C 3C 3C 0A 0A 64 64 64 64"));
        bad.push(hex("11 00 3B 00 3C 3C 3C 3C 28 28 64 64 64 64"));
        bad.push(hex("11 00 00 3B 3C 3C 3C 3C 64 28 64 64 64 64"));
        bad.push(hex("11 00 00 3B 3C 3C 3C 3C 28 28 64 64 64 65"));
        bad.push(hex("11 01 00 3B 3C 3C 3C 3C 28 28 64 64 64 64"));
        bad.push(curve[..13].to_vec());
        bad.push([curve.clone(), vec![0x64]].concat());
        // The pump and the status in other lengths.
        bad.push(hex("13"));
        bad.push(hex("13 32 00"));
        bad.push(hex("14"));
        bad.push(hex("14 00 00"));
        bad.push(hex("14 00 00 01"));
        bad.push(hex("14 00 00 00 00"));
        for m in bad {
            refused_before_the_link(pid, &m);
        }
        assert!(gate(pid).message(&config).is_ok());
        assert!(gate(pid).message(&curve).is_ok());
        for v in 0x32..=0x42 {
            assert!(gate(pid).message(&[0x13, v]).is_ok(), "13 {v:02X}");
        }
    }
    for pid in g6_pids() {
        let fans = model_of(CORSAIR, pid).unwrap().fans;
        let mut bad = vec![
            hex("AA 00"),
            hex("A9 00"),
            hex("31 00"),
            hex("41"),
            hex("41 00 00"),
            hex("30"),
            hex("30 64 00"),
            hex("42 00"),
            hex("42 00 64 00"),
            hex("42 00 13"),
            hex("42 00 65"),
            hex("56 02 FF 88 44 FF 88 45"),
            hex("56 01 FF 88 44"),
            hex("56 03 FF 88 44 FF 88 44 FF 88 44"),
            hex("56 02 FF 88 44"),
            hex("55 00"),
            hex("55 02"),
            hex("55"),
            hex("55 01 00"),
            hex("40 00 19 23 2D 3C 3C 3C 3C 1E 32 50 64 64 64 50"),
            hex("40 00 19 23 2D 3C 3C 3C 3D 1E 32 50 64 64 64 64"),
            hex("40 00 19 23 2D 3C 3C 3C 3C 0A 32 50 64 64 64 64"),
            hex("40 00 19 23 2D 3C 3C 3C 3C 1E 32 50 64 64 64"),
        ];
        bad.extend((0..50).chain(101..=255).map(|p| vec![0x30, p]));
        bad.push(vec![0x41, fans]);
        bad.push(vec![0x42, fans, 0x64]);
        bad.push([vec![0x40, fans], hex("19 23 2D 3C 3C 3C 3C 1E 32 50 64 64 64 64")].concat());
        for m in bad {
            refused_before_the_link(pid, &m);
        }
        for p in 50..=100 {
            assert!(gate(pid).message(&[0x30, p]).is_ok(), "30 {p:02X}");
        }
        for c in 0..fans {
            assert!(gate(pid).message(&[0x41, c]).is_ok());
            assert!(gate(pid).message(&[0x42, c, 20]).is_ok());
        }
    }
}

/// The two control requests, and nothing else: other requests, values and indexes,
/// and on G6 the one that empties the buffers. The port has no way to send another
/// request number at all; a refused value never reaches the link.
#[test]
fn only_the_two_control_requests_pass() {
    let others: [(u8, u16, u16); 9] = [
        (0x00, 0xFFFF, 0),
        (0x01, 0x0002, 0),
        (0x04, 0x0002, 0),
        (0x02, 0x0004, 0),
        (0x02, 0x0008, 0),
        (0x02, 0x0000, 0),
        (0x02, 0x0003, 0),
        (0x02, 0x0002, 1),
        (0x02, 0x0001, 1),
    ];
    for m in MODELS {
        let g = gate(m.pid);
        assert!(g.control(0x02, 0x0002, 0).is_ok());
        assert_eq!(g.control(0x02, 0x0001, 0).is_ok(), m.variant == Variant::G5, "{:04x}", m.pid);
        for (request, value, index) in others {
            assert!(g.control(request, value, index).is_err(), "{request:02X} {value:04X} {index}");
        }
        for value in [0x0000, 0x0003, 0x0004, 0x0008, 0xFFFF] {
            let mock = Mock::golden(m.pid);
            let mut port = Port::new(mock.clone(), g, Guard::none(), Duration::ZERO);
            let r = port.session().unwrap().control(value);
            assert!(matches!(r, Err(Fault::Refused(_))), "{value:04X}: {r:?}");
            assert!(!mock.events().iter().any(|e| matches!(e, Event::Control(..) | Event::Write(_))));
        }
    }
    let mock = Mock::golden(H150I_PRO);
    let mut port = Port::new(mock.clone(), gate(H150I_PRO), Guard::none(), Duration::ZERO);
    assert!(port.session().unwrap().control(0x0001).is_err());
    assert!(!mock.events().iter().any(|e| matches!(e, Event::Control(..))));
}

/// Nothing at all for `2433:b200`, `1b1c:0c04` (and every other id): no gate, so no
/// port, so no link.
#[test]
fn other_ids_get_no_gate() {
    assert!(Gate::for_device(RECOGNISED_ONLY.0, RECOGNISED_ONLY.1).is_none());
    assert!(Gate::for_device(CORSAIR, 0x0C04).is_none());
    assert!(Gate::for_device(CORSAIR, 0x0C14).is_none());
    assert!(Gate::for_device(0x2433, 0x0C02).is_none());
    for pid in 0..=0xFFFFu16 {
        assert_eq!(Gate::for_device(CORSAIR, pid).is_some(), model_of(CORSAIR, pid).is_some());
    }
    assert_eq!(MODELS.len(), 10);
    for m in MODELS {
        assert!(Gate::for_device(CORSAIR, m.pid).is_some());
    }
}

/// Every message the driver itself makes passes the gate of the coolers it is for.
#[test]
fn every_message_the_driver_makes_passes_its_own_gate() {
    for pid in g5_pids() {
        let g = gate(pid);
        for p in (0..=120).map(|p| p as f32).chain([f32::NAN, -5.0]) {
            assert!(g.message(wire::g5_pump(p).bytes()).is_ok(), "{p}");
            assert!(g.message(wire::g5_curve(&Curve::flat(wire::fan_percent(p))).bytes()).is_ok(), "{p}");
        }
        assert!(g.message(wire::configuration(Some(Rgb::new(1, 2, 3))).bytes()).is_ok());
    }
    for pid in g6_pids() {
        let g = gate(pid);
        let fans = model_of(CORSAIR, pid).unwrap().fans;
        for p in (0..=120).map(|p| p as f32).chain([f32::NAN, -5.0]) {
            assert!(g.message(wire::g6_pump(p).bytes()).is_ok(), "{p}");
            for c in 0..fans {
                assert!(g.message(wire::g6_fan(c, p).bytes()).is_ok(), "{p}");
                assert!(g.message(wire::g6_curve(c, &Curve::flat(wire::fan_percent(p))).bytes()).is_ok());
            }
        }
    }
}

// ---- Identity before the first write (instruction 4) ----

#[test]
fn the_usb_layout_is_checked_before_anything_is_sent() {
    let bulk = |out: u8, inn: u8| Layout {
        class: 0xFF,
        endpoints: vec![(out, Direction::Out, true), (inn, Direction::In, true)],
    };
    for m in MODELS {
        let (out, inn) = m.endpoints();
        assert!(fits(Some(&bulk(out, inn)), out, inn).is_ok());
        // HID, no interface 0, the other variant's endpoints, interrupt endpoints.
        let hid = Layout { class: 0x03, ..bulk(out, inn) };
        assert!(fits(Some(&hid), out, inn).is_err());
        assert!(fits(None, out, inn).is_err());
        let (o2, i2) = if m.variant == Variant::G5 { (0x01, 0x81) } else { (0x02, 0x82) };
        assert!(fits(Some(&bulk(o2, i2)), out, inn).is_err());
        let interrupt = Layout {
            class: 0xFF,
            endpoints: vec![(out, Direction::Out, false), (inn, Direction::In, false)],
        };
        assert!(fits(Some(&interrupt), out, inn).is_err());
        let swapped = Layout {
            class: 0xFF,
            endpoints: vec![(out, Direction::In, true), (inn, Direction::Out, true)],
        };
        assert!(fits(Some(&swapped), out, inn).is_err());
    }
    assert_eq!(model_of(CORSAIR, H80I_GT).unwrap().endpoints(), (0x02, 0x82));
    assert_eq!(model_of(CORSAIR, H150I_PRO).unwrap().endpoints(), (0x01, 0x81));
}

#[test]
fn a_g5_cooler_is_proven_by_the_configuration_messages_answer() {
    for pid in g5_pids() {
        let mock = Mock::golden(pid);
        let c = open(&mock, pid);
        assert_eq!(c.info.firmware.as_deref(), Some("1.0.6.13"));
        assert_eq!(c.info.id, format!("asetek:1b1c:{pid:04x}:3-1"));
        assert_eq!(c.info.kind, DeviceKind::Cooler);
        assert_eq!(mock.writes().len(), 1, "the configuration message only");
    }
    // Answers that aren't a G5 cooler's: another echo, another length. Not tried again.
    let bad: [Fixed; 3] = [
        Box::new(|_| Some(g5_status(0x14))),
        Box::new(|m| Some(g5_status(m[0])[..31].to_vec())),
        Box::new(|m| Some([g5_status(m[0]), vec![0]].concat())),
    ];
    for answer in bad {
        let mock = Mock::new(answer);
        let r = connect(mock.clone(), gate(H115I), "3-1", Guard::none(), TEST, Opening::Service, none_runs());
        assert!(r.err().unwrap().contains("answered as none of these coolers would"));
        assert_eq!(mock.writes().len(), 1, "nothing more after the first message");
    }
    // No answer at all: three tries.
    let mock = Mock::new(|_| None);
    let r = connect(mock.clone(), gate(H115I), "3-1", Guard::none(), TEST, Opening::Service, none_runs());
    assert!(r.err().unwrap().contains("no answer"));
    assert_eq!(mock.writes().len(), 3);
}

#[test]
fn a_g6_cooler_is_proven_by_its_firmware_answer() {
    for pid in g6_pids().into_iter().chain([H80I_PRO]) {
        let mock = Mock::golden(pid);
        let c = open(&mock, pid);
        assert_eq!(c.info.firmware.as_deref(), Some("1.2.3.4"));
        // Then one round of readings.
        let fans = model_of(CORSAIR, pid).unwrap().fans;
        let mut want = vec![hex("AA"), hex("A9"), hex("31")];
        want.extend((0..fans).map(|c| vec![0x41, c]));
        assert_eq!(mock.writes(), want);
    }
    let bad: [Fixed; 4] = [
        Box::new(|_| Some(hex("AA 00 00 01 02 03"))),
        Box::new(|_| Some(hex("AA 00 00 01 02 03 04 05"))),
        Box::new(|_| Some(hex("A9 00 00 01 02 03 04"))),
        Box::new(|_| Some(g5_status(0xAA))),
    ];
    for answer in bad {
        let mock = Mock::new(answer);
        let r = connect(mock.clone(), gate(H150I_PRO), "3-1", Guard::none(), TEST, Opening::Service, none_runs());
        assert!(r.is_err());
        assert_eq!(mock.writes(), [hex("AA")], "nothing more after the first message");
    }
    let mock = Mock::new(|_| None);
    let r = connect(mock.clone(), gate(H150I_PRO), "3-1", Guard::none(), TEST, Opening::Service, none_runs());
    assert!(r.is_err());
    assert_eq!(mock.writes(), [hex("AA"), hex("AA"), hex("AA")], "three tries");
}

/// The identity's answer lost once (section 7.1, instruction 4): clear to send and the
/// first message again, a second later, and the cooler is open.
#[test]
fn a_service_opening_whose_first_identity_answer_is_lost_opens_at_the_second_try() {
    for pid in [H80I_GT, H150I_PRO] {
        let golden = if pid == H80I_GT { g5_answer } else { g6_answer };
        let mut lost = true;
        let mock = Mock::new(move |m| if std::mem::take(&mut lost) { None } else { golden(m) });
        let c = open(&mock, pid);
        assert!(c.info.firmware.is_some());
        let first = mock.writes()[0].clone();
        assert_eq!(mock.writes()[..2], [first.clone(), first]);
        let sent: Vec<Event> = mock.events().into_iter().filter(|e| *e == CLEAR_TO_SEND).collect();
        assert_eq!(sent.len(), 2, "clear to send with each try");
    }
}

#[test]
fn a_cooler_another_program_has_isnt_opened() {
    let mock = Mock::golden(H150I_PRO);
    mock.take_fails(Some(Fault::InUse));
    let r = connect(mock.clone(), gate(H150I_PRO), "3-1", Guard::none(), TEST, Opening::Service, none_runs());
    assert!(r.err().unwrap().contains("in use by another program"));
    assert_eq!(mock.events(), []);
}

// ---- Pump and fans (instructions 5 and 6) ----

#[test]
fn the_channels_offer_no_hand_back_and_are_rescued_with_one_set() {
    let g5 = open(&Mock::golden(H80I_GT), H80I_GT);
    let ch = g5.fan_channels();
    assert_eq!(ch.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["pump", "fans"]);
    let g6 = open(&Mock::golden(H150I_PRO), H150I_PRO);
    let ch6 = g6.fan_channels();
    assert_eq!(ch6.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["pump", "fan1", "fan2", "fan3"]);
    let g6b = open(&Mock::golden(H115I_PRO), H115I_PRO);
    assert_eq!(g6b.fan_channels().len(), 3);
    for c in ch.iter().chain(&ch6) {
        assert!(!c.can_hand_back, "{}", c.id);
        assert_eq!(c.rescued_by, RescueBy::OneSet, "{}", c.id);
        assert!(c.keeps_without_power, "{}: its exit speed at a shutdown", c.id);
    }
    assert_eq!(ch[0].clamp(10.0), 50.0, "the pump's floor");
    assert_eq!(ch[1].clamp(5.0), 20.0, "the fans' floor");
    assert_eq!(ch6[0].clamp(10.0), 50.0);
    assert_eq!(ch6[3].clamp(5.0), 20.0);
    // Only the pump is always left at full speed, whatever its exit setting.
    for c in ch.iter().chain(&ch6) {
        assert_eq!(c.left_at_full, c.id == "pump", "{}", c.id);
    }
    // The same channels without opening a cooler, for the service's tests; none for the
    // cooler only read or another id.
    assert_eq!(channels_of(H80I_GT), ch);
    assert_eq!(channels_of(H150I_PRO), ch6);
    assert!(channels_of(H80I_PRO).is_empty());
    assert!(channels_of(0x0C01).is_empty());
}

#[test]
fn the_g5_pump_goes_out_as_one_of_its_levels() {
    let mock = Mock::golden(H80I_GT);
    let mut c = open(&mock, H80I_GT);
    mock.clear();
    for (duty, level) in [(50.0, 0x32), (100.0, 0x42), (10.0, 0x32), (75.0, 0x3A), (53.0, 0x33)] {
        c.set_fan("pump", FanSet::Duty(duty)).unwrap();
        assert_eq!(mock.events(), g5_exchange(&[0x13, level]), "{duty}");
        mock.clear();
    }
    // The same level again: nothing.
    c.set_fan("pump", FanSet::Duty(53.4)).unwrap();
    assert_eq!(mock.events(), []);
    for level in 0x32..=0x42 {
        assert_eq!(wire::g5_pump_level(wire::g5_pump_percent(level)), level);
    }
    // What fan control sees: the percentage of the level that went out.
    let pump = c.fan_readings().into_iter().find(|r| r.channel == "pump").unwrap();
    assert_eq!(pump.duty, Some(wire::g5_pump_percent(0x33)));
    assert_eq!(pump.rpm, Some(2400));
}

#[test]
fn g5_fans_go_out_as_a_flat_curve_with_the_60_degree_tail() {
    let mock = Mock::golden(H115I);
    let mut c = open(&mock, H115I);
    mock.clear();
    c.set_fan("fans", FanSet::Duty(40.0)).unwrap();
    assert_eq!(mock.events(), g5_exchange(&hex("11 00 00 3B 3C 3C 3C 3C 28 28 64 64 64 64")));
    mock.clear();
    c.set_fan("fans", FanSet::Duty(40.2)).unwrap();
    assert_eq!(mock.events(), [], "the same duty");
    c.set_fan("fans", FanSet::Duty(5.0)).unwrap();
    assert_eq!(mock.writes(), [hex("11 00 00 3B 3C 3C 3C 3C 14 14 64 64 64 64")], "Candela's floor");
    mock.clear();
    assert!(c.set_fan("fan1", FanSet::Duty(40.0)).is_err());
    assert!(c.set_fan("fans", FanSet::Hardware).is_err());
    assert_eq!(mock.events(), []);
    let fans = c.fan_readings().into_iter().find(|r| r.channel == "fans").unwrap();
    assert_eq!((fans.rpm, fans.duty), (Some(1200), Some(20.0)));
}

#[test]
fn g6_pump_and_fans_take_duties_within_their_floors() {
    let mock = Mock::golden(H150I_PRO);
    let mut c = open(&mock, H150I_PRO);
    mock.clear();
    c.set_fan("pump", FanSet::Duty(30.0)).unwrap();
    assert_eq!(mock.events(), g6_exchange(&hex("30 32")), "never below 50 %");
    mock.clear();
    c.set_fan("pump", FanSet::Duty(100.0)).unwrap();
    c.set_fan("fan3", FanSet::Duty(100.0)).unwrap();
    c.set_fan("fan1", FanSet::Duty(10.0)).unwrap();
    assert_eq!(mock.writes(), [hex("30 64"), hex("42 02 64"), hex("42 00 14")]);
    mock.clear();
    c.set_fan("fan1", FanSet::Duty(10.0)).unwrap();
    assert_eq!(mock.events(), []);
    // The H115i PRO has two fans.
    let mock = Mock::golden(H115I_PRO);
    let mut c = open(&mock, H115I_PRO);
    mock.clear();
    assert!(c.set_fan("fan3", FanSet::Duty(50.0)).is_err());
    assert!(c.set_fan("fan0", FanSet::Duty(50.0)).is_err());
    assert!(c.set_fan("fans", FanSet::Duty(50.0)).is_err());
    assert!(c.set_fan("pump", FanSet::Hardware).is_err());
    assert_eq!(mock.events(), []);
}

/// An answer of the wrong form to a setting (no echo): the setting isn't known to be on
/// the cooler, so it goes out again at the next set. It is an answer: no quiet second
/// starts and it doesn't count as silence.
#[test]
fn an_answer_without_the_echo_is_a_failed_setting_sent_again_next_time() {
    let timing = Timing { silent: Duration::ZERO, quiet: Duration::from_secs(3600), ..TEST };
    // G6: the echo's command byte is another.
    let mock = Mock::golden(H150I_PRO);
    let mut c = open_with(&mock, H150I_PRO, timing);
    c.set_fan("fan1", FanSet::Duty(50.0)).unwrap();
    mock.answer(|m| Some(vec![m[0] ^ 1, 0, 0]));
    assert!(matches!(c.set_fan("fan1", FanSet::Duty(60.0)), Err(DeviceError::Protocol(_))));
    assert!(c.fans[0].sent.is_none(), "not known to be sent");
    assert!(c.quiet.is_none() && c.silent_since.is_none() && c.closed.is_none());
    mock.answer(g6_answer);
    mock.clear();
    c.set_fan("fan1", FanSet::Duty(60.0)).unwrap();
    assert_eq!(mock.writes(), [hex("42 00 3C")]);
    // No quiet second: the next round of readings goes out at once.
    mock.clear();
    c.polled = None;
    c.keepalive().unwrap();
    assert_eq!(mock.writes()[0], hex("A9"));
    // G5: the status echoes another command.
    let mock = Mock::golden(H80I_GT);
    let mut c = open_with(&mock, H80I_GT, timing);
    c.set_fan("pump", FanSet::Duty(50.0)).unwrap();
    mock.answer(|m| Some(if m[0] == 0x13 { g5_status(0x14) } else { g5_status(m[0]) }));
    assert!(matches!(c.set_fan("pump", FanSet::Duty(60.0)), Err(DeviceError::Protocol(_))));
    assert!(c.pump.sent.is_none());
    assert!(c.quiet.is_none() && c.silent_since.is_none() && c.closed.is_none());
    mock.answer(g5_answer);
    mock.clear();
    c.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    assert_eq!(mock.writes(), [hex("13 35")]);
}

// ---- Readings ----

#[test]
fn g6_readings_are_read_once_a_second() {
    let mock = Mock::golden(H150I_PRO);
    let mut c = open(&mock, H150I_PRO);
    mock.clear();
    let fans = c.fan_readings();
    assert_eq!(mock.events(), [], "the opening's round is still fresh");
    let rpm: Vec<_> = fans.iter().map(|r| (r.channel.as_str(), r.rpm)).collect();
    assert_eq!(rpm, [("pump", Some(2700)), ("fan1", Some(800)), ("fan2", Some(800)), ("fan3", Some(800))]);
    assert!(fans.iter().all(|r| r.duty.is_none()), "nothing set yet");
    let sensors = c.sensor_readings();
    assert_eq!(sensors.len(), 1);
    assert_eq!(sensors[0].id, "asetek:1b1c:0c12:3-1/liquid");
    assert!((sensors[0].value - 30.7).abs() < 1e-4);
    // A second later the next round.
    c.polled = Some(Instant::now() - POLL);
    c.keepalive().unwrap();
    assert_eq!(mock.writes(), [hex("A9"), hex("31"), hex("41 00"), hex("41 01"), hex("41 02")]);
    mock.clear();
    c.keepalive().unwrap();
    assert_eq!(mock.events(), []);
}

#[test]
fn a_g5_status_comes_with_every_message() {
    let mock = Mock::golden(H80I_GT);
    let mut c = open(&mock, H80I_GT);
    mock.clear();
    c.keepalive().unwrap();
    assert_eq!(mock.events(), [], "the configuration message's status is fresh");
    let t = c.sensor_readings();
    assert!((t[0].value - 31.4).abs() < 1e-4);
    c.heard = Some(Instant::now() - POLL);
    c.polled = None;
    c.keepalive().unwrap();
    assert_eq!(mock.events(), g5_exchange(&hex("14 00 00 00")));
}

// ---- After a failed exchange ----

#[test]
fn after_a_failed_exchange_no_reading_or_colour_goes_out_for_a_while() {
    let timing = Timing { quiet: Duration::from_secs(3600), ..TEST };
    let mock = Mock::golden(H150I_PRO);
    let mut c = open_with(&mock, H150I_PRO, timing);
    mock.answer(|_| None);
    mock.clear();
    assert!(matches!(c.set_fan("fan1", FanSet::Duty(60.0)), Err(DeviceError::Timeout)));
    assert_eq!(mock.writes(), [hex("42 00 3C")]);
    mock.answer(g6_answer);
    mock.clear();
    assert!(c.write_frame(&[Rgb::new(1, 2, 3)]).is_err());
    c.polled = None;
    assert!(c.keepalive().is_err());
    assert_eq!(mock.events(), [], "kept quiet");
    // When the time is up the next one goes out.
    c.quiet = c.quiet.take().map(|(_, f)| (Instant::now(), f));
    c.polled = None;
    c.keepalive().unwrap();
    assert_eq!(mock.writes()[0], hex("A9"));
}

/// The quiet second never holds back a setting of the pump or the fans: a duty, a
/// release, the stop's let-go each get their try. (An answer ends the quiet second.)
#[test]
fn a_setting_goes_out_in_the_quiet_second_after_a_failed_reading() {
    let timing = Timing { quiet: Duration::from_secs(3600), ..TEST };
    // G6: one 41 01 unanswered.
    let mock = Mock::golden(H150I_PRO);
    let mut c = open_with(&mock, H150I_PRO, timing);
    c.set_fan("pump", FanSet::Duty(70.0)).unwrap();
    let fail_once = |c: &mut Cooler<Mock>| {
        mock.answer(|m| (m != [0x41, 0x01]).then(|| g6_answer(m)).flatten());
        c.polled = None;
        assert!(c.keepalive().is_err());
        assert!(c.quiet.is_some());
        mock.answer(g6_answer);
        mock.clear();
    };
    fail_once(&mut c);
    c.set_fan("pump", FanSet::Release).unwrap();
    assert_eq!(mock.writes(), [hex("30 64")]);
    fail_once(&mut c);
    c.set_fan("fan1", FanSet::Duty(40.0)).unwrap();
    assert_eq!(mock.writes(), [hex("42 00 28")], "a duty set in the quiet second");
    // A colour waits.
    fail_once(&mut c);
    assert!(c.write_frame(&[Rgb::new(1, 2, 3)]).is_err());
    assert_eq!(mock.events(), []);
    // G5: the status request unanswered, then the pump's release and the fans' stop
    // setting.
    let mock = Mock::golden(H80I_GT);
    let mut c = open_with(&mock, H80I_GT, timing);
    c.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    c.set_fan("fans", FanSet::Duty(30.0)).unwrap();
    let fail_once = |c: &mut Cooler<Mock>| {
        mock.answer(|m| (m[0] != 0x14).then(|| g5_answer(m)).flatten());
        (c.polled, c.heard) = (None, None);
        assert!(c.keepalive().is_err());
        assert!(c.quiet.is_some());
        mock.answer(g5_answer);
        mock.clear();
    };
    fail_once(&mut c);
    c.set_fan("pump", FanSet::Release).unwrap();
    assert_eq!(mock.writes(), [hex("13 42")]);
    fail_once(&mut c);
    c.set_fan("fans", FanSet::Duty(100.0)).unwrap();
    c.set_fan("fans", FanSet::Release).unwrap();
    assert_eq!(mock.writes(), [hex("11 00 00 3B 3C 3C 3C 3C 64 64 64 64 64 64")]);
}

/// A stop whose let-go fails keeps the channel Candela's and says so; the next stop
/// (fan control's owed tries end with one) sends the let-go.
#[test]
fn a_stop_whose_let_go_fails_keeps_the_channel_and_sends_it_at_the_next() {
    let timing = Timing { quiet: Duration::from_secs(3600), ..TEST };
    let mock = Mock::golden(H150I_PRO);
    let mut c = open_with(&mock, H150I_PRO, timing);
    c.set_fan("pump", FanSet::Duty(70.0)).unwrap();
    c.set_fan("fan1", FanSet::Duty(40.0)).unwrap();
    mock.answer(|_| None);
    mock.clear();
    assert!(matches!(c.stop(), Err(DeviceError::Timeout)));
    let leave = [hex("30 64"), hex("40 00 00 3B 3C 3C 3C 3C 3C 28 28 64 64 64 64 64")];
    assert_eq!(mock.writes(), leave, "each tried");
    assert!(c.pump.managed && c.fans[0].managed);
    mock.answer(g6_answer);
    mock.clear();
    c.stop().unwrap();
    assert_eq!(mock.writes(), leave);
    assert!(!c.pump.managed && !c.fans[0].managed);
    mock.clear();
    c.stop().unwrap();
    assert_eq!(mock.events(), [], "nothing left to let go of");
}

/// The service's way when a let-go fails at a pause: each channel's exit setting, a
/// release each, then the stop; then fan control's owed tries, the same once a tick.
fn let_go_pass(c: &mut Cooler<Mock>, exits: &[(&str, f32)]) -> DeviceResult<()> {
    for &(ch, d) in exits {
        let _ = c.set_fan(ch, FanSet::Duty(d));
    }
    for &(ch, _) in exits {
        let _ = c.set_fan(ch, FanSet::Release);
    }
    c.stop()
}

/// An H150i PRO whose fan 2 isn't let go of at a pause: each owed try sends only fan 2's
/// messages. The pump (its exit setting 50 % here, as fan control would send without
/// knowing the pump is left at full speed) is never sent `30 32` again, and fan 1 on its
/// let-go curve never its fixed duty again. Any other duty goes out as ever.
#[test]
fn a_retried_let_go_sends_nothing_to_the_g6_channels_already_let_go_of() {
    let mock = Mock::golden(H150I_PRO);
    let mut c = open(&mock, H150I_PRO);
    for (ch, d) in [("pump", 70.0), ("fan1", 40.0), ("fan2", 40.0)] {
        c.set_fan(ch, FanSet::Duty(d)).unwrap();
    }
    let exits = [("pump", 50.0), ("fan1", 22.0), ("fan2", 22.0)];
    let curve1 = hex("40 00 00 3B 3C 3C 3C 3C 3C 16 16 64 64 64 64 64");
    let curve2 = hex("40 01 00 3B 3C 3C 3C 3C 3C 16 16 64 64 64 64 64");
    // Fan 2's curve gets no answer.
    mock.answer(|m| (!m.starts_with(&[0x40, 0x01])).then(|| g6_answer(m)).flatten());
    mock.clear();
    assert!(let_go_pass(&mut c, &exits).is_err());
    assert_eq!(
        mock.writes(),
        [hex("30 32"), hex("42 00 16"), hex("42 01 16"), hex("30 64"), curve1, curve2.clone(), curve2.clone()]
    );
    for _ in 0..3 {
        mock.clear();
        assert!(let_go_pass(&mut c, &exits).is_err());
        assert_eq!(mock.writes(), [hex("42 01 16"), curve2.clone(), curve2.clone()], "fan 2's only");
        assert!(!c.pump.managed && !c.fans[0].managed && c.fans[1].managed);
    }
    // It goes through; then there's nothing left to do.
    mock.answer(g6_answer);
    mock.clear();
    let_go_pass(&mut c, &exits).unwrap();
    assert_eq!(mock.writes(), [hex("42 01 16"), curve2]);
    mock.clear();
    let_go_pass(&mut c, &exits).unwrap();
    assert_eq!(mock.events(), []);
    assert!(c.fan_readings().iter().all(|r| r.duty.is_none()), "all let go of");
    // Another duty goes out, still stopped.
    c.set_fan("fan1", FanSet::Duty(30.0)).unwrap();
    assert_eq!(mock.writes(), [hex("42 00 1E")]);
    assert!(c.fans[0].managed);
}

/// The same on G5 when the fans' let-go fails: the pump at its highest level (`13 42`)
/// isn't sent its exit setting's level again.
#[test]
fn a_retried_let_go_leaves_the_g5_pump_at_its_highest_level() {
    let mock = Mock::golden(H80I_GT);
    let mut c = open(&mock, H80I_GT);
    c.set_fan("pump", FanSet::Duty(80.0)).unwrap();
    c.set_fan("fans", FanSet::Duty(70.0)).unwrap();
    let exits = [("pump", 60.0), ("fans", 50.0)];
    let fans = hex("11 00 00 3B 3C 3C 3C 3C 32 32 64 64 64 64");
    mock.answer(|m| (m[0] != 0x11).then(|| g5_answer(m)).flatten());
    mock.clear();
    assert!(let_go_pass(&mut c, &exits).is_err());
    assert_eq!(mock.writes(), [hex("13 35"), fans.clone(), hex("13 42"), fans.clone(), fans.clone()]);
    for _ in 0..3 {
        mock.clear();
        assert!(let_go_pass(&mut c, &exits).is_err());
        assert_eq!(mock.writes(), [fans.clone(), fans.clone(), fans.clone()], "the fans' only");
    }
    mock.answer(g5_answer);
    mock.clear();
    let_go_pass(&mut c, &exits).unwrap();
    assert_eq!(mock.writes(), [fans]);
    mock.clear();
    let_go_pass(&mut c, &exits).unwrap();
    assert_eq!(mock.events(), []);
}

/// After a resume (the next start) the channels are fan control's again: a duty equal
/// to the exit setting goes out.
#[test]
fn after_a_resume_a_duty_equal_to_the_exit_setting_goes_out() {
    let mock = Mock::golden(H150I_PRO);
    let mut c = open(&mock, H150I_PRO);
    c.set_fan("pump", FanSet::Duty(70.0)).unwrap();
    c.set_fan("fan1", FanSet::Duty(40.0)).unwrap();
    let exits = [("pump", 50.0), ("fan1", 22.0)];
    let_go_pass(&mut c, &exits).unwrap();
    c.start().unwrap();
    mock.clear();
    for (ch, d) in exits {
        c.set_fan(ch, FanSet::Duty(d)).unwrap();
    }
    assert_eq!(mock.writes(), [hex("30 32"), hex("42 00 16")]);
    assert!(c.pump.managed && c.fans[0].managed);
    let mock = Mock::golden(H80I_GT);
    let mut c = open(&mock, H80I_GT);
    c.set_fan("pump", FanSet::Duty(80.0)).unwrap();
    let_go_pass(&mut c, &[("pump", 60.0)]).unwrap();
    c.start().unwrap();
    mock.clear();
    c.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    assert_eq!(mock.writes(), [hex("13 35")]);
}

#[test]
fn a_cooler_that_stops_answering_is_closed() {
    let timing = Timing { silent: Duration::ZERO, ..TEST };
    for pid in [H80I_GT, H150I_PRO] {
        let mock = Mock::golden(pid);
        let mut c = open_with(&mock, pid, timing);
        mock.answer(|_| None);
        c.polled = None;
        c.heard = None;
        assert!(matches!(c.keepalive(), Err(DeviceError::NotAnswering(_))));
        assert!(c.warning().unwrap().contains("stopped answering"));
        mock.answer(if pid == H80I_GT { g5_answer } else { g6_answer });
        mock.clear();
        assert!(matches!(c.set_fan("pump", FanSet::Duty(80.0)), Err(DeviceError::NotAnswering(_))));
        assert!(matches!(c.start(), Err(DeviceError::NotAnswering(_))));
        assert!(c.rescue_fans(&[("pump".into(), FanSet::Duty(100.0))])[0].1.is_err());
        c.polled = None;
        let _ = c.fan_readings();
        assert_eq!(mock.events(), [], "closed: nothing more goes out");
    }
}

/// Silence, for the 8 s, is only an answer that doesn't come at all.
#[test]
fn a_cooler_that_answers_nothing_is_closed_after_8_s() {
    let timing = Timing { silent: Duration::from_secs(8), ..TEST };
    for pid in [H80I_GT, H150I_PRO] {
        let mock = Mock::golden(pid);
        let mut c = open_with(&mock, pid, timing);
        mock.answer(|_| None);
        (c.polled, c.heard) = (None, None);
        assert!(matches!(c.keepalive(), Err(DeviceError::Timeout)));
        assert!(c.closed.is_none());
        c.silent_since = Some(Instant::now() - Duration::from_secs(8));
        c.polled = None;
        assert!(matches!(c.keepalive(), Err(DeviceError::NotAnswering(_))));
    }
}

/// The reply to `14` is taken with its 32 bytes, whatever offset 11 holds (section
/// 4.4): a cooler that doesn't echo `14` stays open, with its readings shown. (No
/// patience: every round would close a cooler whose silence counted.)
#[test]
fn a_g5_status_reply_without_the_echo_of_14_is_taken() {
    let timing = Timing { silent: Duration::ZERO, quiet: Duration::from_secs(3600), ..TEST };
    for echo in [0x00, 0x10] {
        let mock = Mock::new(move |m| Some(if m[0] == 0x14 { g5_status(echo) } else { g5_status(m[0]) }));
        let mut c = open_with(&mock, H115I, timing);
        for _ in 0..60 {
            (c.polled, c.heard) = (None, None);
            mock.clear();
            c.keepalive().unwrap();
            assert_eq!(mock.writes(), [hex("14 00 00 00")]);
            let t = c.sensor_readings();
            assert!((t[0].value - 31.4).abs() < 1e-4, "{echo:02X}");
            let rpm: Vec<_> = c.fan_readings().iter().map(|r| r.rpm).collect();
            assert_eq!(rpm, [Some(2400), Some(1200)]);
        }
        assert_eq!(c.warning(), None);
    }
    // The echo is still needed for the other messages.
    assert!(wire::status(&g5_status(0x00), command::PUMP).is_err());
    assert!(wire::status(&g5_status(0x00), command::STATUS).is_ok());
}

/// A short status reply is a failed reading: no values that round. It is an answer, so
/// nothing keeps quiet and nothing counts as silence.
#[test]
fn a_short_g5_status_reply_is_a_failed_reading() {
    let timing = Timing { silent: Duration::ZERO, quiet: Duration::from_secs(3600), ..TEST };
    let mock = Mock::golden(H80I_GT);
    let mut c = open_with(&mock, H80I_GT, timing);
    mock.answer(|m| Some(if m[0] == 0x14 { G5_STATUS[..31].to_vec() } else { g5_status(m[0]) }));
    (c.polled, c.heard) = (None, None);
    c.keepalive().unwrap();
    assert!(c.sensor_readings().is_empty());
    assert!(c.fan_readings().iter().all(|r| r.rpm.is_none()));
    assert!(c.closed.is_none() && c.quiet.is_none());
    mock.answer(g5_answer);
    (c.polled, c.heard) = (None, None);
    c.keepalive().unwrap();
    assert_eq!(c.sensor_readings().len(), 1);
}

/// A G6 reading of the wrong form (the third fan's answer names another fan) shows no
/// value; the round goes on, nothing keeps quiet, and a changed duty goes out every
/// round. From the tenth such round on (the opening's counts), the warning says so.
#[test]
fn a_g6_reading_of_the_wrong_form_leaves_only_that_value_missing() {
    let timing = Timing { silent: Duration::ZERO, quiet: Duration::from_secs(3600), ..TEST };
    let mock = Mock::new(|m| match m {
        [0x41, 0x02] => Some(hex("41 00 00 00 03 20")),
        m => g6_answer(m),
    });
    let mut c = open_with(&mock, H150I_PRO, timing);
    for round in 0..60u8 {
        c.polled = None;
        mock.clear();
        c.keepalive().unwrap();
        assert_eq!(mock.writes(), [hex("A9"), hex("31"), hex("41 00"), hex("41 01"), hex("41 02")]);
        let rpm: Vec<_> = c.fan_readings().iter().map(|r| r.rpm).collect();
        assert_eq!(rpm, [Some(2700), Some(800), Some(800), None]);
        assert_eq!(c.sensor_readings().len(), 1, "the liquid");
        mock.clear();
        let duty = 20 + round;
        c.set_fan("fan1", FanSet::Duty(f32::from(duty))).unwrap();
        assert_eq!(mock.writes(), [vec![0x42, 0x00, duty]]);
        // The opening's round of readings was the first.
        assert_eq!(c.warning().is_some(), round >= 8, "{round}");
    }
    // One byte short is of the wrong form too.
    mock.answer(|m| match m {
        [0xA9] => Some(hex("A9 00 00 1E 07")),
        m => g6_answer(m),
    });
    c.polled = None;
    c.keepalive().unwrap();
    assert!(c.sensor_readings().is_empty());
    assert_eq!(c.fan_readings()[1].rpm, Some(800));
}

/// Readings of the wrong form ten rounds in a row: the warning says so (the log once),
/// until the first round that reads all right. Nine aren't enough, and a round without
/// an answer neither ends it nor counts.
#[test]
fn readings_that_keep_coming_in_the_wrong_form_are_said() {
    let g5_odd: Fixed = Box::new(|m| Some(if m[0] == 0x14 { G5_STATUS[..31].to_vec() } else { g5_status(m[0]) }));
    let g6_odd: Fixed = Box::new(|m| match m {
        [0x41, 0x02] => Some(hex("41 00 00 00 03 20")),
        m => g6_answer(m),
    });
    for (pid, odd) in [(H80I_GT, g5_odd), (H150I_PRO, g6_odd)] {
        let mock = Mock::golden(pid);
        let mut c = open(&mock, pid);
        let golden = match c.model.variant {
            Variant::G5 => g5_answer,
            Variant::G6 => g6_answer,
        };
        let round = |c: &mut Cooler<Mock>| {
            (c.polled, c.heard) = (None, None);
            let _ = c.keepalive();
        };
        mock.answer(odd);
        for _ in 0..9 {
            round(&mut c);
        }
        assert_eq!(c.warning(), None, "{pid:04X}: nine rounds");
        round(&mut c);
        let said = format!(
            "Some readings of the {} come in a form Candela doesn't know, so they aren't shown.",
            c.info.name
        );
        assert_eq!(c.warning().as_deref(), Some(said.as_str()));
        // The log says it once: when the count reaches ten, not after.
        assert_eq!(c.odd_rounds, ODD_ROUNDS);
        round(&mut c);
        assert_eq!(c.odd_rounds, ODD_ROUNDS + 1);
        // A round without an answer: still said.
        mock.answer(|_| None);
        round(&mut c);
        assert_eq!(c.warning().as_deref(), Some(said.as_str()));
        // The first round that reads all right ends it, and the count starts afresh.
        mock.answer(golden);
        round(&mut c);
        assert_eq!(c.warning(), None, "{pid:04X}");
        assert_eq!(c.odd_rounds, 0);
    }
}

#[test]
fn another_program_on_the_cooler_is_said_and_nothing_is_taken() {
    let mock = Mock::golden(H150I_PRO);
    let mut c = open(&mock, H150I_PRO);
    mock.clear();
    mock.take_fails(Some(Fault::InUse));
    let r = c.set_fan("fan1", FanSet::Duty(50.0));
    assert!(matches!(&r, Err(DeviceError::Io(why)) if why.contains("in use by another program")), "{r:?}");
    assert!(c.warning().unwrap().contains("in use by another program"));
    assert_eq!(mock.events(), []);
    mock.take_fails(None);
    c.set_fan("fan1", FanSet::Duty(50.0)).unwrap();
    assert_eq!(c.warning(), None);
    assert_eq!(mock.writes(), [hex("42 00 32")]);
}

/// Each exchange holds the lock Corsair programs share: while another program keeps
/// it, the cooler isn't even taken.
#[test]
fn every_exchange_holds_the_lock_corsair_programs_share() {
    let mock = Mock::golden(H80I_GT);
    let mut c = open(&mock, H80I_GT);
    mock.clear();
    TAKEN.set(true);
    assert!(matches!(c.set_fan("fans", FanSet::Duty(50.0)), Err(DeviceError::Io(_))));
    let done = c.rescue_fans(&[("fans".into(), FanSet::Duty(100.0))]);
    assert!(done[0].1.is_err());
    TAKEN.set(false);
    assert_eq!(mock.events(), []);
    c.set_fan("fans", FanSet::Duty(50.0)).unwrap();
    assert_eq!(mock.writes(), [hex("11 00 00 3B 3C 3C 3C 3C 32 32 64 64 64 64")]);
}

// ---- Lighting (instruction 7) ----

#[test]
fn a_g5_colour_goes_out_in_the_configuration_message_when_it_changes() {
    let mock = Mock::golden(H80I_GT);
    let mut c = open(&mock, H80I_GT);
    assert!(matches!(c.capabilities().output, OutputMode::Still { min_interval_ms: 1000, .. }));
    assert_eq!(c.resend(), Resend::NEVER);
    assert_eq!(c.still_wear(), StillWear::MAY_STORE);
    assert_eq!(c.total_leds(), 1);
    mock.clear();
    // Dark at the opening: black sends nothing.
    c.write_frame(&[Rgb::BLACK]).unwrap();
    assert_eq!(mock.events(), []);
    c.write_frame(&[Rgb::new(0x00, 0x80, 0xFF)]).unwrap();
    assert_eq!(mock.events(), g5_exchange(&hex("10 00 80 FF 00 00 00 FF 00 00 2D 00 00 01 00 00 01 00 01")));
    mock.clear();
    c.write_frame(&[Rgb::new(0x00, 0x80, 0xFF)]).unwrap();
    assert_eq!(mock.events(), [], "the same colour");
    // The pump and the fans go out again after a configuration message.
    c.set_fan("pump", FanSet::Duty(100.0)).unwrap();
    c.set_fan("fans", FanSet::Duty(40.0)).unwrap();
    mock.clear();
    c.write_frame(&[Rgb::BLACK]).unwrap();
    assert_eq!(
        mock.writes(),
        [
            hex("10 00 00 00 00 00 00 FF 00 00 2D 00 00 00 00 00 01 00 01"),
            hex("13 42"),
            hex("11 00 00 3B 3C 3C 3C 3C 28 28 64 64 64 64"),
        ]
    );
    assert!(c.write_frame(&[]).is_err());
}

/// A configuration message that may have arrived (no answer in time, an odd answer)
/// may have changed what the pump and fans run at: each goes out again with its next
/// setting. One that never went out changes nothing.
#[test]
fn after_a_configuration_message_that_may_have_arrived_the_pump_and_fans_go_out_again() {
    let unanswered: Fixed = Box::new(|m| (m[0] != 0x10).then(|| g5_answer(m)).flatten());
    let odd: Fixed = Box::new(|m| Some(if m[0] == 0x10 { g5_status(0x14) } else { g5_status(m[0]) }));
    for answer in [unanswered, odd] {
        let mock = Mock::golden(H80I_GT);
        let mut c = open(&mock, H80I_GT);
        c.set_fan("pump", FanSet::Duty(60.0)).unwrap();
        c.set_fan("fans", FanSet::Duty(40.0)).unwrap();
        mock.answer(answer);
        assert!(c.write_frame(&[Rgb::new(1, 2, 3)]).is_err());
        mock.answer(g5_answer);
        mock.clear();
        c.set_fan("pump", FanSet::Duty(60.0)).unwrap();
        c.set_fan("fans", FanSet::Duty(40.0)).unwrap();
        assert_eq!(mock.writes(), [hex("13 35"), hex("11 00 00 3B 3C 3C 3C 3C 28 28 64 64 64 64")]);
    }
    // In use by another program: nothing went out, nothing to send again.
    let mock = Mock::golden(H80I_GT);
    let mut c = open(&mock, H80I_GT);
    c.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    mock.take_fails(Some(Fault::InUse));
    assert!(c.write_frame(&[Rgb::new(1, 2, 3)]).is_err());
    mock.take_fails(None);
    mock.clear();
    c.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    assert_eq!(mock.events(), []);
}

/// After the configuration message, the pump's message goes out again and fails: the
/// fans' wasn't sent again since, so it goes out with their next setting too.
#[test]
fn a_failed_restore_marks_that_channel_and_every_one_after_it() {
    let mock = Mock::golden(H80I_GT);
    let mut c = open(&mock, H80I_GT);
    c.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    c.set_fan("fans", FanSet::Duty(40.0)).unwrap();
    mock.answer(|m| (m[0] != 0x13).then(|| g5_answer(m)).flatten());
    mock.clear();
    assert!(c.write_frame(&[Rgb::new(1, 2, 3)]).is_err());
    assert_eq!(mock.writes().len(), 2, "the configuration and the pump");
    mock.answer(g5_answer);
    mock.clear();
    c.set_fan("fans", FanSet::Duty(40.0)).unwrap();
    c.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    assert_eq!(mock.writes(), [hex("11 00 00 3B 3C 3C 3C 3C 28 28 64 64 64 64"), hex("13 35")]);
}

/// A channel already let go of, after a configuration message that may have arrived
/// (it may have undone the let-go): its let-go goes out again with the next round of
/// readings, one try a round until it goes through, and after the next configuration
/// message. Nothing goes out for it while the cooler is stopped; after the next start
/// it is owed again.
#[test]
fn a_let_go_a_configuration_message_may_have_undone_goes_out_again() {
    let mock = Mock::golden(H80I_GT);
    let mut c = open(&mock, H80I_GT);
    c.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    mock.clear();
    c.set_fan("pump", FanSet::Release).unwrap();
    assert_eq!(mock.writes(), [hex("13 42")]);
    let config_unanswered = |m: &[u8]| (m[0] != 0x10).then(|| g5_answer(m)).flatten();
    let round = |c: &mut Cooler<Mock>| {
        mock.clear();
        (c.polled, c.heard) = (None, None);
        c.keepalive()
    };
    // A colour change whose configuration message gets no answer.
    mock.answer(config_unanswered);
    assert!(c.write_frame(&[Rgb::new(1, 2, 3)]).is_err());
    assert!(c.pump.owed);
    // The next round: the let-go again, whose status is the round's readings.
    mock.answer(g5_answer);
    round(&mut c).unwrap();
    assert_eq!(mock.events(), g5_exchange(&hex("13 42")));
    assert!(!c.pump.owed && !c.pump.managed);
    assert_eq!(c.sensor_readings().len(), 1);
    round(&mut c).unwrap();
    assert_eq!(mock.writes(), [hex("14 00 00 00")], "nothing owed any more");
    // Unanswered, it is tried once a round until it goes through.
    mock.answer(config_unanswered);
    assert!(c.write_frame(&[Rgb::new(4, 5, 6)]).is_err());
    mock.answer(|m| (m[0] != 0x13).then(|| g5_answer(m)).flatten());
    for _ in 0..3 {
        let _ = round(&mut c);
        assert_eq!(mock.writes(), [hex("13 42"), hex("14 00 00 00")]);
        assert!(c.pump.owed);
    }
    mock.answer(g5_answer);
    round(&mut c).unwrap();
    assert_eq!(mock.writes(), [hex("13 42")]);
    assert!(!c.pump.owed);
    // Owed again, it goes out after the next configuration message that goes through.
    mock.answer(config_unanswered);
    assert!(c.write_frame(&[Rgb::new(7, 8, 9)]).is_err());
    mock.answer(g5_answer);
    mock.clear();
    c.write_frame(&[Rgb::new(7, 8, 9)]).unwrap();
    let w = mock.writes();
    assert_eq!((w.len(), w[0][0], &w[1]), (2, 0x10, &hex("13 42")));
    assert!(!c.pump.owed);
    // Stopped: nothing goes out for it.
    mock.answer(config_unanswered);
    assert!(c.write_frame(&[Rgb::new(1, 1, 1)]).is_err());
    mock.answer(g5_answer);
    c.stop().unwrap();
    round(&mut c).unwrap();
    let _ = c.fan_readings();
    let _ = c.sensor_readings();
    c.write_frame(&[Rgb::new(2, 2, 2)]).unwrap();
    c.stop().unwrap();
    assert_eq!(mock.events(), []);
    // After the start (the configuration message again) it is owed, and the next round
    // sends it.
    c.start().unwrap();
    round(&mut c).unwrap();
    assert_eq!(mock.writes(), [hex("13 42")]);
}

#[test]
fn a_g6_colour_goes_out_as_the_list_and_show_when_it_changes() {
    let mock = Mock::golden(H150I_PRO);
    let mut c = open(&mock, H150I_PRO);
    mock.clear();
    c.write_frame(&[Rgb::new(0xFF, 0x88, 0x44)]).unwrap();
    assert_eq!(
        mock.events(),
        [g6_exchange(&hex("56 02 FF 88 44 FF 88 44")), g6_exchange(&hex("55 01"))].concat()
    );
    mock.clear();
    c.write_frame(&[Rgb::new(0xFF, 0x88, 0x44)]).unwrap();
    assert_eq!(mock.events(), []);
    // The list unanswered: no "show", and the colour goes out again next time.
    mock.answer(|m| (m[0] != 0x56).then(|| g6_answer(m)).flatten());
    assert!(c.write_frame(&[Rgb::new(1, 2, 3)]).is_err());
    assert_eq!(mock.writes(), [hex("56 02 01 02 03 01 02 03")]);
    mock.answer(g6_answer);
    mock.clear();
    c.write_frame(&[Rgb::new(1, 2, 3)]).unwrap();
    assert_eq!(mock.writes(), [hex("56 02 01 02 03 01 02 03"), hex("55 01")]);
}

// ---- Letting go, stopping, the PC's sleep (instruction 9) ----

#[test]
fn a_g6_fan_let_go_below_full_speed_is_left_on_a_curve_with_the_60_degree_tail() {
    let mock = Mock::golden(H150I_PRO);
    let mut c = open(&mock, H150I_PRO);
    c.set_fan("fan1", FanSet::Duty(40.0)).unwrap();
    c.set_fan("fan2", FanSet::Duty(100.0)).unwrap();
    c.set_fan("pump", FanSet::Duty(70.0)).unwrap();
    mock.clear();
    for ch in ["pump", "fan1", "fan2"] {
        c.set_fan(ch, FanSet::Release).unwrap();
    }
    // The pump at full speed, fan 1 on the curve, fan 2 already at full speed.
    assert_eq!(mock.writes(), [hex("30 64"), hex("40 00 00 3B 3C 3C 3C 3C 3C 28 28 64 64 64 64 64")]);
    // Its readings show no duty from Candela any more.
    assert!(c.fan_readings().iter().all(|r| r.duty.is_none()));
    // Taken back, the duty goes out again.
    mock.clear();
    c.set_fan("fan1", FanSet::Duty(40.0)).unwrap();
    assert_eq!(mock.writes(), [hex("42 00 28")]);
}

/// What the notes say the pump gets when Candela stops and before the PC sleeps: G5
/// its highest level, G6 full speed; no lighting before the sleep.
#[test]
fn the_notes_say_what_the_pump_and_fans_get() {
    let notes = |pid| {
        let c = open(&Mock::golden(pid), pid);
        (c.capabilities().notes, c.sleep_lighting().note.unwrap())
    };
    let (g5, g5_sleep) = notes(H80I_GT);
    assert_eq!(g5, [NOTE_LEVELS, NOTE_STOP_G5]);
    assert!(NOTE_STOP_G5.contains("the pump runs at its highest level and the fans"));
    assert!(g5_sleep.starts_with("No lighting is sent") && g5_sleep.contains("The pump goes to its highest level"));
    let (g6, g6_sleep) = notes(H150I_PRO);
    assert_eq!(g6, [NOTE_STOP_G6]);
    assert!(NOTE_STOP_G6.contains("the pump runs at full speed and the fans"));
    assert!(g6_sleep.starts_with("No lighting is sent") && g6_sleep.contains("The pump goes to full speed"));
    for text in [NOTE_STOP_G5, NOTE_LEVELS, NOTE_SLEEP_G5] {
        assert!(!text.contains("pump runs at full speed") && !text.contains("pump goes to full speed"), "{text}");
    }
    // Where it can't be: another program has the cooler open.
    for text in [NOTE_STOP_G5, NOTE_STOP_G6] {
        assert!(text.contains("unless another program has the cooler open then"), "{text}");
    }
}

/// The service's way at a quit, pause or sleep: each channel's exit setting, then a
/// release; then stop. The pump is left at full speed, the fans at their exit setting.
#[test]
fn at_a_stop_the_pump_is_left_at_full_speed_and_the_fans_at_their_exit_setting() {
    let mock = Mock::golden(H80I_GT);
    let mut c = open(&mock, H80I_GT);
    c.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    c.set_fan("fans", FanSet::Duty(30.0)).unwrap();
    mock.clear();
    for ch in ["pump", "fans"] {
        c.set_fan(ch, FanSet::Duty(100.0)).unwrap();
        c.set_fan(ch, FanSet::Release).unwrap();
    }
    c.stop().unwrap();
    assert_eq!(mock.writes(), [hex("13 42"), hex("11 00 00 3B 3C 3C 3C 3C 64 64 64 64 64 64")]);
    // With "Keep": the pump goes to full speed all the same, the fans stay on their
    // curve with the 60 °C tail.
    let mock = Mock::golden(H115I);
    let mut c = open(&mock, H115I);
    c.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    c.set_fan("fans", FanSet::Duty(30.0)).unwrap();
    mock.clear();
    for ch in ["pump", "fans"] {
        c.set_fan(ch, FanSet::Release).unwrap();
    }
    assert_eq!(mock.writes(), [hex("13 42")]);
    // Taken back, the duty goes out again.
    mock.clear();
    c.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    assert_eq!(mock.writes(), [hex("13 35")]);
    // A channel still managed at the stop is let go of the same way (a G6 fan below
    // full speed on a curve).
    let mock = Mock::golden(H115I_PRO);
    let mut c = open(&mock, H115I_PRO);
    c.set_fan("fan2", FanSet::Duty(35.0)).unwrap();
    c.set_fan("pump", FanSet::Duty(50.0)).unwrap();
    mock.clear();
    c.stop().unwrap();
    assert_eq!(mock.writes(), [hex("30 64"), hex("40 01 00 3B 3C 3C 3C 3C 3C 23 23 64 64 64 64 64")]);
    // Stopped, nothing goes out.
    mock.clear();
    c.polled = None;
    c.keepalive().unwrap();
    let _ = c.fan_readings();
    let _ = c.sensor_readings();
    c.write_frame(&[Rgb::new(9, 9, 9)]).unwrap();
    c.stop().unwrap();
    assert_eq!(mock.events(), []);
}

#[test]
fn after_the_sleep_the_cooler_is_opened_afresh_and_sent_everything_again() {
    let mock = Mock::golden(H80I_GT);
    let mut c = open(&mock, H80I_GT);
    c.write_frame(&[Rgb::new(0x00, 0x80, 0xFF)]).unwrap();
    c.set_fan("fans", FanSet::Duty(40.0)).unwrap();
    c.set_fan("fans", FanSet::Release).unwrap();
    assert!(c.show_sleep(&SleepShow::Off).is_err());
    c.stop().unwrap();
    mock.clear();
    c.start().unwrap();
    // Clear to send and the configuration message with the colour as last set.
    assert_eq!(
        mock.events(),
        [
            Event::Take,
            CLEAR_TO_SEND,
            EMPTY_BUFFERS,
            Event::Write(hex("10 00 80 FF 00 00 00 FF 00 00 2D 00 00 01 00 00 01 00 01")),
            Event::GiveBack,
        ]
    );
    mock.clear();
    c.set_fan("fans", FanSet::Duty(40.0)).unwrap();
    assert_eq!(mock.writes(), [hex("11 00 00 3B 3C 3C 3C 3C 28 28 64 64 64 64")], "sent again");
    // A second start changes nothing.
    mock.clear();
    c.start().unwrap();
    assert_eq!(mock.events(), []);

    // G6: clear to send and the firmware read; the colour goes out with the next frame.
    let mock = Mock::golden(H150I_PRO);
    let mut c = open(&mock, H150I_PRO);
    c.write_frame(&[Rgb::new(1, 2, 3)]).unwrap();
    c.set_fan("pump", FanSet::Duty(80.0)).unwrap();
    c.stop().unwrap();
    assert_eq!(mock.writes().last(), Some(&hex("30 64")), "the pump let go of at full speed");
    mock.clear();
    c.start().unwrap();
    assert_eq!(mock.events(), [Event::Take, CLEAR_TO_SEND, Event::Write(hex("AA")), Event::GiveBack]);
    mock.clear();
    c.write_frame(&[Rgb::new(1, 2, 3)]).unwrap();
    c.set_fan("pump", FanSet::Duty(80.0)).unwrap();
    assert_eq!(mock.writes(), [hex("56 02 01 02 03 01 02 03"), hex("55 01"), hex("30 50")]);
}

#[test]
fn a_cooler_that_answers_otherwise_after_the_sleep_is_left_alone() {
    let mock = Mock::golden(H150I_PRO);
    let mut c = open(&mock, H150I_PRO);
    c.stop().unwrap();
    mock.answer(|_| Some(hex("AA 00 00 01")));
    mock.clear();
    assert!(c.start().is_err());
    // Three tries, as an answer meant for another program may come first.
    assert_eq!(mock.writes(), [hex("AA"), hex("AA"), hex("AA")]);
    mock.answer(g6_answer);
    mock.clear();
    assert!(c.start().is_err());
    assert!(c.set_fan("pump", FanSet::Duty(100.0)).is_err());
    assert_eq!(mock.events(), []);
    // No answer at all: it stays stopped, and the next start tries again.
    let mock = Mock::golden(H80I_GT);
    let mut c = open(&mock, H80I_GT);
    c.stop().unwrap();
    mock.answer(|_| None);
    assert!(c.start().is_err());
    mock.answer(g5_answer);
    c.start().unwrap();
}

// ---- The emergency service (instruction 8) ----

fn sets(list: &[(&str, FanSet)]) -> Vec<(String, FanSet)> {
    list.iter().map(|(c, s)| (c.to_string(), *s)).collect()
}

/// The rescue's opening is steps 1 to 3 of section 7.1: the cooler taken, clear to
/// send, nothing more. Neither the configuration message nor the firmware read goes out
/// before the rescue's own messages, and one that would get no answer doesn't keep it
/// from setting full speed.
#[test]
fn the_rescue_opens_with_clear_to_send_only() {
    let mock = Mock::new(|m| (m[0] != 0x10).then(|| g5_answer(m)).flatten());
    let mut c = open_for_rescue(&mock, H80I_GT);
    assert_eq!(c.info.id, "asetek:1b1c:0c02:3-1");
    assert_eq!(mock.events(), [Event::Take, CLEAR_TO_SEND, Event::GiveBack]);
    let done = c.rescue_fans(&sets(&[("pump", FanSet::Duty(100.0)), ("fans", FanSet::Duty(100.0))]));
    assert!(done.iter().all(|(_, r)| r.is_ok()), "{done:?}");
    assert_eq!(mock.writes(), [hex("13 42"), hex("11 00 00 3B 3C 3C 3C 3C 64 64 64 64 64 64")]);
    let mock = Mock::new(|m| (m[0] != 0xAA).then(|| g6_answer(m)).flatten());
    let mut c = open_for_rescue(&mock, H150I_PRO);
    assert_eq!(mock.events(), [Event::Take, CLEAR_TO_SEND, Event::GiveBack]);
    let done = c.rescue_fans(&sets(&[("pump", FanSet::Duty(100.0))]));
    assert!(done.iter().all(|(_, r)| r.is_ok()), "{done:?}");
    assert_eq!(mock.writes(), [hex("30 64"), hex("42 00 64"), hex("42 01 64"), hex("42 02 64")]);
    // Another program has it: not opened.
    let mock = Mock::golden(H80I_GT);
    mock.take_fails(Some(Fault::InUse));
    let r = connect(mock.clone(), gate(H80I_GT), "3-1", Guard::none(), TEST, Opening::Rescue, none_runs());
    assert!(r.err().unwrap().contains("in use by another program"));
}

#[test]
fn the_emergency_service_rescues_g5_pump_and_fans_with_one_set() {
    for asked in [
        sets(&[("pump", FanSet::Duty(100.0)), ("fans", FanSet::Duty(100.0))]),
        sets(&[("fans", FanSet::Duty(100.0))]),
        sets(&[("pump", FanSet::Release), ("fans", FanSet::Hardware)]),
    ] {
        let mock = Mock::golden(H80I_GT);
        let mut c = open_for_rescue(&mock, H80I_GT);
        assert!(c.fan_channels().iter().all(|ch| ch.rescued_by == RescueBy::OneSet));
        mock.clear();
        let done = c.rescue_fans(&asked);
        assert_eq!(done.len(), asked.len());
        assert!(done.iter().all(|(_, r)| r.is_ok()), "{done:?}");
        assert_eq!(
            mock.events(),
            [g5_exchange(&hex("13 42")), g5_exchange(&hex("11 00 00 3B 3C 3C 3C 3C 64 64 64 64 64 64"))].concat()
        );
        drop(c);
        assert_eq!(mock.writes().len(), 2, "nothing more after it");
    }
}

/// A first try that failed (here an answer without the echo): the configuration
/// message once (the LED as last set, or dark), then both again.
#[test]
fn a_g5_rescue_that_fails_sends_the_configuration_once_and_both_again() {
    let mock = Mock::golden(H80I_GT);
    let mut c = open(&mock, H80I_GT);
    c.write_frame(&[Rgb::new(0x00, 0x80, 0xFF)]).unwrap();
    let mut first = true;
    mock.answer(move |m| {
        if m[0] == 0x13 && first {
            first = false;
            return Some(g5_status(0x14));
        }
        g5_answer(m)
    });
    mock.clear();
    let done = c.rescue_fans(&sets(&[("pump", FanSet::Duty(100.0)), ("fans", FanSet::Duty(100.0))]));
    assert!(done.iter().all(|(_, r)| r.is_ok()), "{done:?}");
    assert_eq!(
        mock.writes(),
        [
            hex("13 42"),
            hex("11 00 00 3B 3C 3C 3C 3C 64 64 64 64 64 64"),
            hex("10 00 80 FF 00 00 00 FF 00 00 2D 00 00 01 00 00 01 00 01"),
            hex("13 42"),
            hex("11 00 00 3B 3C 3C 3C 3C 64 64 64 64 64 64"),
        ]
    );
    // Never answered, on a cooler opened for the rescue: once, not again and again,
    // the LED dark (its colour isn't known).
    let mock = Mock::golden(H80I_GT);
    let mut c = open_for_rescue(&mock, H80I_GT);
    mock.answer(|_| None);
    mock.clear();
    let done = c.rescue_fans(&sets(&[("pump", FanSet::Duty(100.0)), ("fans", FanSet::Duty(100.0))]));
    assert!(done.iter().all(|(_, r)| r.is_err()));
    assert_eq!(mock.writes().len(), 5);
    assert_eq!(mock.writes()[2], hex("10 00 00 00 00 00 00 FF 00 00 2D 00 00 00 00 00 01 00 01"));
    assert_eq!(c.shown, None, "the configuration may not have arrived");
}

#[test]
fn the_emergency_service_rescues_g6_pump_and_fans_with_one_set() {
    for (pid, fans) in [(H150I_PRO, 3u8), (H115I_PRO, 2), (0x0C15, 2)] {
        let mock = Mock::golden(pid);
        let mut c = open_for_rescue(&mock, pid);
        mock.clear();
        let done = c.rescue_fans(&sets(&[("fan1", FanSet::Duty(100.0)), ("pump", FanSet::Duty(100.0))]));
        assert!(done.iter().all(|(_, r)| r.is_ok()), "{done:?}");
        assert_eq!(done.iter().map(|(c, _)| c.as_str()).collect::<Vec<_>>(), ["fan1", "pump"]);
        let mut want = g6_exchange(&hex("30 64"));
        for c in 0..fans {
            want.extend(g6_exchange(&[0x42, c, 0x64]));
        }
        assert_eq!(mock.events(), want);
        drop(c);
        assert_eq!(mock.writes().len(), 1 + usize::from(fans), "nothing more after it");
    }
    // Unplugged: the rest isn't tried.
    let mock = Mock::golden(H150I_PRO);
    let mut c = open_for_rescue(&mock, H150I_PRO);
    mock.take_fails(Some(Fault::Gone));
    let done = c.rescue_fans(&sets(&[("pump", FanSet::Duty(100.0)), ("fan3", FanSet::Duty(100.0))]));
    assert!(done.iter().all(|(_, r)| matches!(r, Err(DeviceError::Disconnected))), "{done:?}");
}

/// After the rescue, fan control finds the channels at full speed and not managed: the
/// same duty doesn't go out again.
#[test]
fn after_a_rescue_full_speed_is_known_to_stand() {
    let mock = Mock::golden(H150I_PRO);
    let mut c = open(&mock, H150I_PRO);
    c.rescue_fans(&sets(&[("pump", FanSet::Duty(100.0))]));
    mock.clear();
    c.set_fan("pump", FanSet::Duty(100.0)).unwrap();
    c.set_fan("fan2", FanSet::Release).unwrap();
    assert_eq!(mock.events(), []);
}

// ---- The cooler only read (0c16) ----

#[test]
fn the_h80i_pro_is_only_read() {
    let mock = Mock::golden(H80I_PRO);
    let mut c = open(&mock, H80I_PRO);
    assert!(c.fan_channels().is_empty());
    assert!(c.zones().is_empty());
    assert!(matches!(c.capabilities().output, OutputMode::EffectsOnly));
    assert_eq!(c.capabilities().keepalive_ms, Some(2000));
    mock.clear();
    assert!(c.set_fan("pump", FanSet::Duty(100.0)).is_err());
    assert!(c.set_fan("fan1", FanSet::Duty(100.0)).is_err());
    assert!(c.set_fan("pump", FanSet::Release).is_ok());
    assert!(c.rescue_fans(&sets(&[("pump", FanSet::Duty(100.0))]))[0].1.is_err());
    c.write_frame(&[]).unwrap();
    c.stop().unwrap();
    assert_eq!(mock.events(), [], "nothing written");
    let mock = Mock::golden(H80I_PRO);
    let mut c = open(&mock, H80I_PRO);
    let readings: Vec<_> = c.sensor_readings().into_iter().map(|r| (r.label, r.value)).collect();
    assert_eq!(readings.len(), 4);
    assert_eq!(readings[1], ("Pump".to_string(), 2700.0));
    assert_eq!(readings[3], ("Fan 2".to_string(), 800.0));
    assert!(c.fan_readings().is_empty());
    c.polled = Some(Instant::now() - POLL);
    mock.clear();
    c.keepalive().unwrap();
    assert_eq!(mock.writes(), [hex("A9"), hex("31"), hex("41 00"), hex("41 01")]);
}

// ---- The tables ----

#[test]
fn the_table_holds_the_ten_coolers_and_the_id_only_recognised() {
    assert_eq!(SUPPORTED.len(), 11);
    for (e, m) in SUPPORTED.iter().zip(MODELS) {
        assert_eq!((e.vid, e.pid), (CORSAIR, Some(m.pid)));
        assert_eq!(e.driver, DRIVER);
        assert!(e.experimental);
    }
    let last = SUPPORTED.last().unwrap();
    assert_eq!((last.vid, last.pid), (RECOGNISED_ONLY.0, Some(RECOGNISED_ONLY.1)));
    assert_eq!(driven(RECOGNISED_ONLY.1), Driven::Not);
    assert_eq!(driven(H80I_PRO), listing::READ_ONLY);
    for pid in g5_pids().into_iter().chain(g6_pids()) {
        assert_eq!(driven(pid), Driven::All);
    }
    // Ten ids, no two alike.
    let mut pids: Vec<u16> = MODELS.iter().map(|m| m.pid).collect();
    pids.sort_unstable();
    pids.dedup();
    assert_eq!(pids, [0x0C02, 0x0C03, 0x0C07, 0x0C08, 0x0C09, 0x0C0A, 0x0C12, 0x0C13, 0x0C15, 0x0C16]);
}

#[test]
fn nothing_is_looked_for_off_linux_and_windows() {
    if !cfg!(any(target_os = "linux", windows)) {
        assert!(present().is_empty());
        assert!(detect(&|_, _| true).devices.is_empty());
    }
    assert_eq!(HERE, cfg!(any(target_os = "linux", windows)));
}

// ---- Windows: the ways in, Silicon Labs' library, Corsair's programs ----

/// Windows' driver of the cooler picks the way in; Linux has the one; other systems
/// none.
#[test]
fn the_way_in_is_chosen_by_system_and_driver() {
    assert_eq!(way_in(System::Linux, None), Way::RawUsb);
    assert_eq!(way_in(System::Linux, Some("usbfs")), Way::RawUsb);
    for corsairs in ["SIUSBXP", "siusbxp", "SiUsbXp"] {
        assert_eq!(way_in(System::Windows, Some(corsairs)), Way::Library, "{corsairs}");
    }
    for winusb in ["WinUSB", "winusb", "WINUSB"] {
        assert_eq!(way_in(System::Windows, Some(winusb)), Way::RawUsb, "{winusb}");
    }
    assert_eq!(
        way_in(System::Windows, None),
        Way::LeftAlone("needs Corsair's driver (iCUE installs it) or WinUSB; the System page says how".into())
    );
    assert_eq!(
        way_in(System::Windows, Some("libusbK")),
        Way::LeftAlone("its driver (libusbK) is neither Corsair's nor WinUSB; the System page says what to do".into())
    );
    assert_eq!(
        way_in(System::Other, Some("SIUSBXP")),
        Way::LeftAlone("Candela drives these coolers on Linux and Windows only".into())
    );
    assert_eq!(System::THIS == System::Other, !cfg!(any(target_os = "linux", windows)));
}

/// Windows says "access denied" or "sharing violation" when another program has the
/// cooler on WinUSB: in use, as busy is on Linux, where "no permission" is the udev
/// rule's matter.
#[test]
fn another_program_on_winusb_is_in_use() {
    for windows in [false, true] {
        assert!(usb::taken(ErrorKind::Busy, None, windows));
        assert!(!usb::taken(ErrorKind::Disconnected, None, windows));
        assert!(!usb::taken(ErrorKind::Other, Some(2), windows));
    }
    assert!(usb::taken(ErrorKind::PermissionDenied, None, true));
    assert!(usb::taken(ErrorKind::Other, Some(5), true));
    assert!(usb::taken(ErrorKind::Other, Some(32), true));
    assert!(!usb::taken(ErrorKind::PermissionDenied, None, false));
    assert!(!usb::taken(ErrorKind::Other, Some(32), false));
}

/// The H80i GT and the H150i PRO as Silicon Labs' library lists them, with Windows'
/// instance ids of them.
const G5_DEVICE: FakeDevice = FakeDevice {
    vid: "1B1C",
    pid: "0C02",
    link: r"\\?\usb#vid_1b1c&pid_0c02#6&1a2b3c4d&0&3#{ae18aa60-7f6a-11d4-97dd-00010229b959}",
    serial: "",
};
const G5_INSTANCE: &str = r"USB\VID_1B1C&PID_0C02\6&1A2B3C4D&0&3";
const G6_DEVICE: FakeDevice = FakeDevice {
    vid: "1B1C",
    pid: "0C12",
    link: r"\\?\usb#vid_1b1c&pid_0c12#6&1a2b3c4d&0&4#{ae18aa60-7f6a-11d4-97dd-00010229b959}",
    serial: "",
};
const G6_INSTANCE: &str = r"USB\VID_1B1C&PID_0C12\6&1A2B3C4D&0&4";
/// What the library's stand-in gives the one device it lists.
const HANDLE: usize = 0x100;

fn device(pid: u16) -> (FakeDevice, &'static str) {
    match pid {
        H80I_GT => (G5_DEVICE, G5_INSTANCE),
        H150I_PRO => (G6_DEVICE, G6_INSTANCE),
        _ => panic!("no stand-in for {pid:04x}"),
    }
}

/// The library's stand-in listing the cooler of `pid` alone, behind its own thread
/// (`guard`: how long a call may take before it is given up), its log cleared.
fn library_with(pid: u16, guard: Duration) -> (Fake, Arc<Runner>) {
    let fake = Fake::default();
    fake.state().devices = vec![device(pid).0];
    let runner = Runner::start(Box::new(fake.clone()), guard).unwrap().0;
    fake.state().log.clear();
    (fake, runner)
}

fn lib_link(runner: &Arc<Runner>, pid: u16) -> library::LibLink {
    library::LibLink::new(runner.clone(), pid, device(pid).1.into())
}

/// The driver's own time limits on the library way.
const LIB: Timing = Timing {
    reply: Duration::from_secs(1),
    ..TEST
};

fn open_lib(runner: &Arc<Runner>, pid: u16, opening: Opening, running: Running) -> Cooler<library::LibLink> {
    connect(lib_link(runner, pid), gate(pid), "3-1", Guard::none(), LIB, opening, running).unwrap()
}

/// The close of the last exchange is posted to the library's thread: it has gone
/// out once the next call returns.
fn settle(runner: &Runner) {
    runner.run(|_| ()).unwrap();
}

/// Waits until the library's thread is free again (a stuck call is over).
fn freed(runner: &Runner) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while runner.run(|_| ()).is_err() {
        assert!(Instant::now() < deadline, "still stuck");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// One opening of the cooler, the one device the library lists (AXi section 7, way
/// 2): listed, listed again right before the open, opened by index, listed once more;
/// both time limits 200 ms, both buffers emptied. No baud rate, no control request.
fn lib_opening() -> Vec<Called> {
    let listing = || {
        vec![Called::Count, Called::Text(0, 3), Called::Text(0, 4), Called::Text(0, 2), Called::Text(0, 0)]
    };
    let set_up = vec![Called::Timeouts(200, 200), Called::Flush(HANDLE, 1, 1)];
    [listing(), listing(), vec![Called::Open(0)], listing(), set_up].concat()
}

/// What a read asks for on the library way: the length its message is known to be
/// answered with (section 6.2; 32 on G5).
fn read_len(m: &[u8]) -> usize {
    Message::raw(m).reply_len()
}

/// One exchange inside an opening on the library way: both buffers emptied, `m` within
/// 1 s, one read of its answer's length within 1 s.
fn lib_call(m: &[u8]) -> Vec<Called> {
    vec![
        Called::Flush(HANDLE, 1, 1),
        Called::Timeouts(1000, 1000),
        Called::Write(HANDLE, m.to_vec()),
        Called::Timeouts(1000, 1000),
        Called::Read(HANDLE, read_len(m)),
    ]
}

/// One opening on the library way for `messages`: the opening order, their exchanges,
/// the close.
fn lib_opened(messages: &[Vec<u8>]) -> Vec<Called> {
    [lib_opening(), messages.iter().flat_map(|m| lib_call(m)).collect(), vec![Called::Close(HANDLE)]].concat()
}

fn lib_writes(fake: &Fake) -> Vec<Vec<u8>> {
    fake.log()
        .into_iter()
        .filter_map(|c| match c {
            Called::Write(_, w) => Some(w),
            _ => None,
        })
        .collect()
}

/// The answers of a golden cooler of `pid` to `messages`, for the library's stand-in,
/// which answers in order.
fn answers(pid: u16, messages: &[Vec<u8>]) -> Vec<Vec<u8>> {
    let answer = match model_of(CORSAIR, pid).unwrap().variant {
        Variant::G5 => g5_answer,
        Variant::G6 => g6_answer,
    };
    messages.iter().filter_map(|m| answer(m)).collect()
}

/// The G6 opening: the firmware, then the first round of readings.
fn g6_opening() -> Vec<Vec<u8>> {
    [&[hex("AA")][..], &g6_round()].concat()
}

/// A G6 round of readings: the liquid, the pump, the three fans of the H150i PRO.
fn g6_round() -> Vec<Vec<u8>> {
    vec![hex("A9"), hex("31"), hex("41 00"), hex("41 01"), hex("41 02")]
}

/// The golden order on the library way (the lead's decisions 2 and 5, fix point 3):
/// the cooler opened once for the opening with its identity, once for a round of
/// readings, once for a setting and once for a colour, with the library's whole opening
/// order, and closed at its end; both buffers emptied before every write, on both
/// generations; each read asks for its answer's length; the driver's 1 s limits set
/// right before each write and read.
#[test]
fn the_library_way_opens_the_cooler_once_a_round_and_once_a_setting_in_the_golden_order() {
    let (fake, r) = library_with(H80I_GT, xpress::GUARD);
    let config = wire::configuration(None).bytes().to_vec();
    fake.state().answers = answers(H80I_GT, std::slice::from_ref(&config));
    let mut c = open_lib(&r, H80I_GT, Opening::Service, none_runs());
    settle(&r);
    assert_eq!(fake.log(), lib_opened(std::slice::from_ref(&config)));
    assert_eq!(c.info.firmware.as_deref(), Some("1.0.6.13"));
    fake.state().log.clear();
    let pump_80 = wire::g5_pump(80.0).bytes().to_vec();
    fake.state().answers = answers(H80I_GT, &[pump_80.clone(), hex("14 00 00 00")]);
    c.set_fan("pump", FanSet::Duty(80.0)).unwrap();
    (c.polled, c.heard) = (None, None);
    c.keepalive().unwrap();
    settle(&r);
    assert_eq!(fake.log(), [lib_opened(&[pump_80]), lib_opened(&[hex("14 00 00 00")])].concat());
    assert_eq!(fake.log()[lib_opening().len() + 4], Called::Read(HANDLE, 32));

    let (fake, r) = library_with(H150I_PRO, xpress::GUARD);
    fake.state().answers = answers(H150I_PRO, &g6_opening());
    let mut c = open_lib(&r, H150I_PRO, Opening::Service, none_runs());
    settle(&r);
    assert_eq!(fake.log(), lib_opened(&g6_opening()), "no reads of waiting answers: both buffers are emptied");
    fake.state().log.clear();
    let red = Rgb::new(0xFF, 0, 0);
    let colour = [hex("56 02 FF 00 00 FF 00 00"), hex("55 01")];
    fake.state().answers = answers(H150I_PRO, &[&[hex("42 01 28")][..], &g6_round(), &colour].concat());
    c.set_fan("fan2", FanSet::Duty(40.0)).unwrap();
    c.polled = None;
    c.keepalive().unwrap();
    c.write_frame(&[red]).unwrap();
    settle(&r);
    assert_eq!(fake.log(), [lib_opened(&[hex("42 01 28")]), lib_opened(&g6_round()), lib_opened(&colour)].concat());
    // Between them nothing of the cooler is open.
    assert!(matches!(fake.log().last(), Some(Called::Close(HANDLE))));
}

/// Through the library each read asks for the length its message is answered with
/// (section 6.2), and an answer that comes with "read timed out" (0x0D: fewer bytes than
/// asked for, or the time limit reached) still counts.
#[test]
fn an_answer_with_read_timed_out_counts_on_the_library_way() {
    let (fake, r) = library_with(H150I_PRO, xpress::GUARD);
    fake.state().short = true;
    fake.state().answers = answers(H150I_PRO, &g6_opening());
    let mut c = open_lib(&r, H150I_PRO, Opening::Service, none_runs());
    assert_eq!(c.info.firmware.as_deref(), Some("1.2.3.4"));
    let reads: Vec<usize> = fake
        .log()
        .into_iter()
        .filter_map(|c| match c {
            Called::Read(_, n) => Some(n),
            _ => None,
        })
        .collect();
    assert_eq!(reads, [7, 6, 5, 6, 6, 6]);
    let sensors = c.sensor_readings();
    assert_eq!(sensors.len(), 1, "the liquid temperature: {sensors:?}");
    let fans = c.fan_readings();
    assert!(fans.iter().all(|f| f.rpm.is_some()), "{fans:?}");
}

/// Raw USB on Windows is WinUSB through the same link as Linux's usbfs ([`usb`] has
/// nothing of its own for Windows but how "in use" is told): the same control requests
/// and bytes. Through the library the same messages go out in the same order, without a
/// control request.
#[test]
fn both_ways_send_the_same_messages_and_only_raw_usb_sends_control_requests() {
    for pid in [H80I_GT, H150I_PRO] {
        let drive = |c: &mut dyn Device| {
            c.set_fan("pump", FanSet::Duty(80.0)).unwrap();
            c.write_frame(&[Rgb::new(1, 2, 3)]).unwrap();
            c.set_fan("pump", FanSet::Release).unwrap();
        };
        let mock = Mock::golden(pid);
        let mut c = open(&mock, pid);
        drive(&mut c);
        let raw = mock.writes();
        let controls: Vec<Event> = mock.events().into_iter().filter(|e| matches!(e, Event::Control(..))).collect();
        match model_of(CORSAIR, pid).unwrap().variant {
            // Clear to send at the opening, the buffers emptied before each message.
            Variant::G5 => {
                let expected: Vec<Event> =
                    std::iter::once(CLEAR_TO_SEND).chain(raw.iter().map(|_| EMPTY_BUFFERS)).collect();
                assert_eq!(controls, expected);
            }
            Variant::G6 => assert_eq!(controls, [CLEAR_TO_SEND]),
        }
        let (fake, r) = library_with(pid, xpress::GUARD);
        fake.state().answers = answers(pid, &raw);
        let mut c = open_lib(&r, pid, Opening::Service, none_runs());
        drive(&mut c);
        settle(&r);
        assert_eq!(lib_writes(&fake), raw, "{pid:04x}");
        assert!(
            fake.log().iter().all(|c| !matches!(c, Called::Baud(..) | Called::Flush(_, 0, 1))),
            "{pid:04x}: {:?}",
            fake.log()
        );
    }
}

/// The allow-list stands before Silicon Labs' library as before raw USB: nothing it
/// refuses gets there, not even the opening; the control requests it allows send
/// nothing through the library, and the link itself refuses any.
#[test]
fn nothing_the_gate_refuses_reaches_silicon_labs_library() {
    for pid in [H80I_GT, H150I_PRO] {
        let (fake, r) = library_with(pid, xpress::GUARD);
        let mut port = Port::new(lib_link(&r, pid), gate(pid), Guard::none(), Duration::from_secs(1));
        for f in forbidden_messages() {
            let refused = port.exchange(&Message::raw(&f));
            assert!(matches!(refused, Err(Fault::Refused(_))), "{f:02X?} to {pid:04x}: {refused:?}");
        }
        for command in (0..=0xFF).filter(|c| !allowed_commands(pid).contains(c)) {
            for m in [vec![command], vec![command, 0x00, 0x00]] {
                assert!(matches!(port.exchange(&Message::raw(&m)), Err(Fault::Refused(_))), "{m:02X?}");
            }
        }
        settle(&r);
        assert_eq!(fake.log(), [], "{pid:04x}: the library was called");
        // Clear to send (and on G5 "empty the buffers") pass the gate and send nothing
        // here; "not clear to send" doesn't pass it.
        {
            let mut session = port.session().unwrap();
            session.control(wire::CLEAR_TO_SEND).unwrap();
            let empty = session.control(0x0001);
            assert_eq!(empty.is_ok(), pid == H80I_GT, "{empty:?}");
            assert!(matches!(session.control(0x0004), Err(Fault::Refused(_))));
        }
        settle(&r);
        assert_eq!(fake.log(), lib_opened(&[]));
        let mut link = lib_link(&r, pid);
        assert!(!link.takes_requests());
        assert!(matches!(link.vendor_out(0x02, 0x0002, 0), Err(Fault::Refused(_))));
    }
}

/// Which of Corsair's programs runs, as the service would tell the driver.
#[derive(Clone)]
struct Programs(Arc<Mutex<MakersApp>>);

impl Programs {
    fn new(now: MakersApp) -> Self {
        Programs(Arc::new(Mutex::new(now)))
    }
    fn set(&self, now: MakersApp) {
        *self.0.lock().unwrap() = now;
    }
    fn running(&self) -> Running {
        let me = self.clone();
        Box::new(move || *me.0.lock().unwrap())
    }
}

const ICUE_WARNING: &str = "iCUE or its Corsair service is running, so Candela leaves the cooler to them until both are stopped.";

/// Which programs count is the way's (fix point 1a): through Corsair's driver iCUE and
/// its Corsair service, for the service; on raw USB (WinUSB, Linux's usbfs) none, and
/// the rescue never asks.
#[test]
fn only_icue_counts_and_only_through_corsairs_driver() {
    fn icue(_: &str) -> MakersApp {
        MakersApp::Runs("iCUE")
    }
    fn open_link_hub(_: &str) -> MakersApp {
        MakersApp::Runs("Open Link Hub")
    }
    fn not_known(_: &str) -> MakersApp {
        MakersApp::NotKnown
    }
    fn none(_: &str) -> MakersApp {
        MakersApp::NoneRuns
    }
    let looks: [fn(&str) -> MakersApp; 4] = [icue, open_link_hub, not_known, none];
    for look in looks {
        assert_eq!(programs_for(&Way::RawUsb, Opening::Service, look)(), MakersApp::NoneRuns);
        assert_eq!(programs_for(&Way::Library, Opening::Rescue, look)(), MakersApp::NoneRuns);
        assert_eq!(programs_for(&Way::RawUsb, Opening::Rescue, look)(), MakersApp::NoneRuns);
    }
    let library = |look| programs_for(&Way::Library, Opening::Service, look)();
    assert_eq!(library(icue), MakersApp::Runs("iCUE"));
    assert_eq!(library(open_link_hub), MakersApp::NoneRuns);
    assert_eq!(library(not_known), MakersApp::NotKnown);
    assert_eq!(library(none), MakersApp::NoneRuns);
}

/// On WinUSB iCUE can't open the cooler, and on Linux it doesn't run: the cooler is
/// driven as if nothing ran, whatever the service's list says (fix point 1a): opened,
/// read, set, full speed and the stop go out, without a warning. Another program that
/// holds the claim (liquidctl, OpenRGB, Open Link Hub on Linux) is what keeps Candela
/// out, as in part 1.
#[test]
fn on_winusb_and_linux_a_running_program_changes_nothing() {
    fn icue(_: &str) -> MakersApp {
        MakersApp::Runs("iCUE")
    }
    fn open_link_hub(_: &str) -> MakersApp {
        MakersApp::Runs("Open Link Hub")
    }
    let looks: [fn(&str) -> MakersApp; 2] = [icue, open_link_hub];
    for look in looks {
        let mock = Mock::golden(H150I_PRO);
        let running = programs_for(&Way::RawUsb, Opening::Service, look);
        let mut c = connect(mock.clone(), gate(H150I_PRO), "3-1", Guard::none(), TEST, Opening::Service, running)
            .unwrap();
        c.set_fan("pump", FanSet::Duty(60.0)).unwrap();
        c.set_fan("fan1", FanSet::Duty(100.0)).unwrap();
        c.write_frame(&[Rgb::new(1, 2, 3)]).unwrap();
        c.polled = None;
        c.keepalive().unwrap();
        assert_eq!((c.warning(), c.fans_left_to()), (None, None));
        c.stop().unwrap();
        let writes = mock.writes();
        assert_eq!(writes[..6], g6_opening()[..]);
        for m in [hex("30 3C"), hex("42 00 64"), hex("56 02 01 02 03 01 02 03"), hex("A9"), hex("30 64")] {
            assert!(writes.contains(&m), "{m:02X?} in {writes:02X?}");
        }
        assert_eq!(writes.last(), Some(&hex("30 64")), "the stop: the pump at full speed");
    }
    // The claim is held: in use, said with the programs that may hold it.
    let mock = Mock::golden(H150I_PRO);
    let mut c = open(&mock, H150I_PRO);
    mock.take_fails(Some(Fault::InUse));
    let Err(DeviceError::Io(why)) = c.set_fan("pump", FanSet::Duty(70.0)) else { panic!("set") };
    assert_eq!(why, link::IN_USE);
    let warning = c.warning().unwrap();
    assert!(warning.contains(if cfg!(windows) { "iCUE, FanControl or liquidctl" } else { "Open Link Hub" }), "{warning}");
}

/// Only through Corsair's driver do the notes say Candela leaves the cooler to iCUE.
#[test]
fn only_on_corsairs_driver_the_notes_say_the_cooler_is_left_to_icue() {
    let config = wire::configuration(None).bytes().to_vec();
    for (pid, opening) in [(H80I_GT, vec![config]), (H150I_PRO, g6_opening())] {
        let (fake, r) = library_with(pid, xpress::GUARD);
        fake.state().answers = answers(pid, &opening);
        let c = open_lib(&r, pid, Opening::Service, none_runs());
        assert_eq!(c.capabilities().notes.last().map(String::as_str), Some(NOTE_ICUE));
        let raw = open(&Mock::golden(pid), pid);
        assert!(!raw.capabilities().notes.iter().any(|n| n == NOTE_ICUE));
    }
    assert!(NOTE_ICUE.starts_with("On Corsair's driver, while iCUE or its Corsair service runs"));
}

/// Second fix round, point 3: through the library each read asks only for the bytes
/// the driver checks of the answer, so none waits for bytes that may never come: the
/// echo of a pump setting, a fan setting, a fan curve and the colours one byte each.
#[test]
fn each_read_on_the_library_way_asks_only_for_what_the_driver_checks() {
    let len = |m: &[u8]| Message::raw(m).reply_len();
    for m in [wire::configuration(None), wire::g5_curve(&Curve::flat(50)), wire::g5_pump(60.0), wire::g5_status()] {
        assert_eq!(m.reply_len(), 32, "{:02X?}: the status", m.bytes());
    }
    assert_eq!([len(&hex("AA")), len(&hex("A9")), len(&hex("31")), len(&hex("41 00"))], [7, 6, 5, 6]);
    assert_eq!([len(&hex("30 46")), len(&hex("42 00 28"))], [1, 1]);
    assert_eq!(wire::g6_curve(0, &Curve::flat(40)).reply_len(), 1);
    // Third fix round, point 6: the colour list and "show" ask for their 3 bytes.
    assert_eq!([wire::g6_colours(Rgb::new(1, 2, 3)).reply_len(), wire::g6_show().reply_len()], [3, 3]);

    let (fake, r) = library_with(H150I_PRO, xpress::GUARD);
    fake.state().answers = answers(H150I_PRO, &g6_opening());
    let mut c = open_lib(&r, H150I_PRO, Opening::Service, none_runs());
    settle(&r);
    fake.state().log.clear();
    let curve = wire::g6_curve(0, &Curve::flat(40)).bytes().to_vec();
    fake.state().answers = answers(H150I_PRO, &[hex("30 46"), hex("42 00 28"), curve.clone()]);
    c.set_fan("pump", FanSet::Duty(70.0)).unwrap();
    c.set_fan("fan1", FanSet::Duty(40.0)).unwrap();
    c.set_fan("fan1", FanSet::Release).unwrap();
    settle(&r);
    let reads: Vec<(Vec<u8>, usize)> = fake
        .log()
        .windows(5)
        .filter_map(|w| match (&w[2], &w[4]) {
            (Called::Write(_, m), Called::Read(_, n)) => Some((m.clone(), *n)),
            _ => None,
        })
        .collect();
    assert_eq!(reads, [(hex("30 46"), 1), (hex("42 00 28"), 1), (curve, 1)]);
}

/// Third fix round, point 6: after a pump setting, whose answer's length isn't known and
/// of which only the first byte is read, the next write in the same opening comes no
/// sooner than [`gate::REST_OF_ANSWER`] (a stop: the pump, then the fan).
#[test]
fn after_an_answer_read_in_part_the_next_write_in_the_opening_waits() {
    let (fake, r) = library_with(H150I_PRO, xpress::GUARD);
    fake.state().answers = answers(H150I_PRO, &g6_opening());
    let mut c = open_lib(&r, H150I_PRO, Opening::Service, none_runs());
    let fan_40 = c.message(Which::Fan(0), 40.0, false).bytes().to_vec();
    fake.state().answers = answers(H150I_PRO, &[hex("30 46"), fan_40.clone()]);
    c.set_fan("pump", FanSet::Duty(70.0)).unwrap();
    c.set_fan("fan1", FanSet::Duty(40.0)).unwrap();
    settle(&r);
    fake.state().log.clear();
    fake.state().written_at.clear();
    let fan_let_go = c.message(Which::Fan(0), 40.0, true).bytes().to_vec();
    fake.state().answers = answers(H150I_PRO, &[hex("30 64"), fan_let_go.clone()]);
    c.stop().unwrap();
    settle(&r);
    assert_eq!(fake.log(), lib_opened(&[hex("30 64"), fan_let_go]), "one opening");
    let at = fake.state().written_at.clone();
    assert!(at[1].duration_since(at[0]) >= gate::REST_OF_ANSWER, "{:?}", at[1].duration_since(at[0]));
}

/// Fourth fix round, point 2: the rest after an answer read in part belongs to the
/// cooler, not to the opening: fan control's settings come one opening a channel, and
/// the fan's write, in the next opening, still comes no sooner than the rest after the
/// pump's echo. And the rest is waited out before the lock other Corsair programs share
/// is taken, so they don't wait for it.
#[test]
fn the_rest_is_waited_out_without_the_lock_and_holds_into_the_next_opening() {
    let (fake, r) = library_with(H150I_PRO, xpress::GUARD);
    fake.state().answers = answers(H150I_PRO, &g6_opening());
    let mut c = open_lib(&r, H150I_PRO, Opening::Service, none_runs());
    settle(&r);
    let fan_40 = c.message(Which::Fan(0), 40.0, false).bytes().to_vec();
    fake.state().answers = answers(H150I_PRO, &[hex("30 46"), fan_40.clone()]);
    fake.state().log.clear();
    fake.state().written_at.clear();
    gate::RESTED_HOLDING.with(|r| r.borrow_mut().clear());
    c.set_fan("pump", FanSet::Duty(70.0)).unwrap();
    c.set_fan("fan1", FanSet::Duty(40.0)).unwrap();
    settle(&r);
    assert_eq!(fake.log(), [lib_opened(&[hex("30 46")]), lib_opened(std::slice::from_ref(&fan_40))].concat());
    let at = fake.state().written_at.clone();
    let gap = at[1].duration_since(at[0]);
    assert!(gap >= gate::REST_OF_ANSWER, "the write in the next opening waits the rest, not only {gap:?}");
    assert_eq!(gate::RESTED_HOLDING.with(|r| r.borrow().clone()), [false], "the lock isn't held meanwhile");
}

/// Second fix round, point 5a: in the exchange in which iCUE or its Corsair service is
/// first seen, the driver sends the pump's stop setting itself (G5 its highest level, G6
/// full speed), before fan control can hear of it; a pump Candela never set gets
/// nothing.
#[test]
fn when_icue_is_first_seen_the_driver_sends_the_pumps_full_speed_itself() {
    for (pid, full) in [(H80I_GT, hex("13 42")), (H150I_PRO, hex("30 64"))] {
        let programs = Programs::new(MakersApp::NoneRuns);
        let (fake, r) = library_with(pid, xpress::GUARD);
        let opening = match pid {
            H80I_GT => vec![wire::configuration(None).bytes().to_vec()],
            _ => g6_opening(),
        };
        fake.state().answers = answers(pid, &opening);
        let mut c = open_lib(&r, pid, Opening::Service, programs.running());
        let pump_60 = c.message(Which::Pump, 60.0, false).bytes().to_vec();
        fake.state().answers = answers(pid, &[pump_60, full.clone()]);
        c.set_fan("pump", FanSet::Duty(60.0)).unwrap();
        settle(&r);
        fake.state().log.clear();
        assert_eq!(c.fans_left_to(), None);
        programs.set(MakersApp::Runs("iCUE"));
        c.write_frame(&[Rgb::new(1, 2, 3)]).unwrap();
        settle(&r);
        assert_eq!(fake.log(), lib_opened(std::slice::from_ref(&full)), "{pid:04x}: before fan control hears of it");
        assert_eq!(c.fans_left_to().as_deref(), Some("iCUE"));
        assert!(!c.pump.owed);
    }
    // A pump Candela never set: nothing.
    let programs = Programs::new(MakersApp::NoneRuns);
    let (fake, r) = library_with(H150I_PRO, xpress::GUARD);
    fake.state().answers = answers(H150I_PRO, &g6_opening());
    let mut c = open_lib(&r, H150I_PRO, Opening::Service, programs.running());
    settle(&r);
    fake.state().log.clear();
    programs.set(MakersApp::Runs("iCUE"));
    for _ in 0..3 {
        c.polled = None;
        c.keepalive().unwrap();
    }
    settle(&r);
    assert_eq!(fake.log(), [], "nothing is owed, nothing is tried");
    assert_eq!(c.warning().as_deref(), Some(ICUE_WARNING));
}

/// Second fix round, point 5b: while Candela steps aside, what the cooler is still owed
/// of the let-go (the pump's full speed and a fan's stop setting that met "in use") the
/// driver tries again itself, at most once every 10 s here 300 ms, in one opening, once
/// the cooler is free again and with iCUE still running; then nothing more.
#[test]
fn a_let_go_that_met_in_use_goes_out_at_the_drivers_own_try_with_icue_still_running() {
    let ((fake, r), (_, icue)) = two_processes(H80I_GT, xpress::GUARD);
    let programs = Programs::new(MakersApp::NoneRuns);
    let timing = Timing { owed_every: Duration::from_millis(300), ..LIB };
    fake.state().answers = answers(H80I_GT, &[wire::configuration(None).bytes().to_vec(), hex("13 35")]);
    let link = lib_link(&r, H80I_GT);
    let mut c = connect(link, gate(H80I_GT), "3-1", Guard::none(), timing, Opening::Service, programs.running()).unwrap();
    let fans_50 = wire::g5_curve(&Curve::flat(50)).bytes().to_vec();
    fake.state().answers = answers(H80I_GT, &[hex("13 35"), fans_50.clone()]);
    c.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    c.set_fan("fans", FanSet::Duty(50.0)).unwrap();
    settle(&r);
    // iCUE runs and has the cooler open: the pump's full speed and fan control's let-go
    // of the fans meet "in use".
    programs.set(MakersApp::Runs("iCUE"));
    let held = keeps_it_open(&icue, H80I_GT);
    (c.polled, c.heard) = (None, None);
    c.keepalive().unwrap();
    assert!(c.pump.owed, "the pump's full speed didn't go out");
    // The fans' exit setting (40 %, kept), then the release on its curve.
    c.set_fan("fans", FanSet::Duty(40.0)).unwrap();
    assert!(c.set_fan("fans", FanSet::Release).is_err());
    assert!(c.fans[0].owed);
    assert_eq!(
        c.warning().unwrap(),
        format!("{ICUE_WARNING} The pump and fans keep their last speeds until Candela lets go of them.")
    );
    // It has closed the cooler, and still runs: not before the 300 ms are over.
    drop(held);
    settle(&icue);
    settle(&r);
    fake.state().log.clear();
    let fans_40 = wire::g5_curve(&Curve::flat(40)).bytes().to_vec();
    fake.state().answers = answers(H80I_GT, &[hex("13 42"), fans_40.clone()]);
    (c.polled, c.heard) = (None, None);
    c.keepalive().unwrap();
    settle(&r);
    assert_eq!(fake.log(), [], "at most once every 300 ms");
    std::thread::sleep(Duration::from_millis(350));
    (c.polled, c.heard) = (None, None);
    c.keepalive().unwrap();
    settle(&r);
    assert_eq!(fake.log(), lib_opened(&[hex("13 42"), fans_40]), "both in one opening");
    assert!(!c.pump.owed && !c.fans[0].owed && !c.pump.managed && !c.fans[0].managed);
    assert_eq!(
        c.warning().unwrap(),
        format!("{ICUE_WARNING} Candela left the pump at its highest level and the fans at their speed for when Candela stops.")
    );
    // Nothing owed: nothing more.
    fake.state().log.clear();
    std::thread::sleep(Duration::from_millis(350));
    (c.polled, c.heard) = (None, None);
    c.keepalive().unwrap();
    assert!(c.set_fan("fans", FanSet::Release).is_ok(), "fan control's late release: it went out");
    settle(&r);
    assert_eq!(fake.log(), []);
}

/// Third fix round, point 5: while Candela steps aside, fan control sends full speed
/// every tick while the liquid is too hot. A channel's first full speed goes out at once
/// (the pump's too, after the driver's own let-go: fourth fix round, point 1); the same
/// again waits for the driver's own try, at most once every 10 s (here 300 ms), in one
/// opening for all channels, so the cooler isn't opened and closed for every channel
/// four times a second.
#[test]
fn full_speed_asked_for_again_while_aside_goes_out_with_the_drivers_own_try() {
    let (fake, r) = library_with(H150I_PRO, xpress::GUARD);
    let programs = Programs::new(MakersApp::NoneRuns);
    let timing = Timing { owed_every: Duration::from_millis(300), ..LIB };
    fake.state().answers = answers(H150I_PRO, &g6_opening());
    let link = lib_link(&r, H150I_PRO);
    let running = programs.running();
    let mut c = connect(link, gate(H150I_PRO), "3-1", Guard::none(), timing, Opening::Service, running).unwrap();
    let fans: Vec<String> = (1..=c.model.fans).map(|i| format!("fan{i}")).collect();
    let fan_at = |c: &Cooler<library::LibLink>, i, duty| c.message(Which::Fan(i), duty, false).bytes().to_vec();
    let full: Vec<Vec<u8>> = (0..c.model.fans).map(|i| fan_at(&c, i, 100.0)).collect();
    let mut set = vec![hex("30 46")];
    set.extend((0..c.model.fans).map(|i| fan_at(&c, i, 50.0)));
    fake.state().answers = answers(H150I_PRO, &set);
    c.set_fan("pump", FanSet::Duty(70.0)).unwrap();
    for f in &fans {
        c.set_fan(f, FanSet::Duty(50.0)).unwrap();
    }
    settle(&r);
    programs.set(MakersApp::Runs("iCUE"));
    fake.state().answers = answers(H150I_PRO, &[hex("30 64")]);
    c.polled = None;
    c.keepalive().unwrap();
    settle(&r);
    assert_eq!(c.fans_left_to().as_deref(), Some("iCUE"));
    fake.state().log.clear();
    // Too hot: each channel's first full speed goes out at once, one opening each; the
    // pump's let-go before it doesn't count.
    let mut all = vec![hex("30 64")];
    all.extend(full.iter().cloned());
    fake.state().answers = answers(H150I_PRO, &all);
    let tick = |c: &mut Cooler<library::LibLink>| {
        c.set_fan("pump", FanSet::Duty(100.0)).unwrap();
        for f in &fans {
            c.set_fan(f, FanSet::Duty(100.0)).unwrap();
        }
    };
    tick(&mut c);
    settle(&r);
    assert_eq!(lib_writes(&fake), all, "the first full speed of each channel");
    let opened = fake.log().iter().filter(|c| matches!(c, Called::Open(_))).count();
    assert_eq!(opened, all.len(), "one opening a channel");
    fake.state().log.clear();
    for _ in 0..4 {
        tick(&mut c);
        c.polled = None;
        c.keepalive().unwrap();
    }
    settle(&r);
    assert_eq!(fake.log(), [], "the same again waits");
    std::thread::sleep(Duration::from_millis(350));
    let mut again = vec![hex("30 64")];
    again.extend(full.iter().cloned());
    fake.state().answers = answers(H150I_PRO, &again);
    tick(&mut c);
    c.polled = None;
    c.keepalive().unwrap();
    settle(&r);
    assert_eq!(fake.log(), lib_opened(&again), "all of them in one opening");
    fake.state().log.clear();
    tick(&mut c);
    c.polled = None;
    c.keepalive().unwrap();
    settle(&r);
    assert_eq!(fake.log(), [], "then not before the next 300 ms");
}

/// Third fix round, point 5 (before the review, point 1): while another program has the
/// cooler open, a full speed that didn't go out is an error at every tick until it did,
/// with no more openings: the repeats wait for the driver's own try. Once that went out,
/// the next tick is Ok, and the same again opens nothing before the 10 s (here 300 ms).
#[test]
fn a_full_speed_that_didnt_go_out_while_aside_is_an_error_at_every_tick_until_it_did() {
    let ((fake, r), (_, icue)) = two_processes(H80I_GT, xpress::GUARD);
    let programs = Programs::new(MakersApp::NoneRuns);
    let timing = Timing { owed_every: Duration::from_millis(300), ..LIB };
    fake.state().answers = answers(H80I_GT, &[wire::configuration(None).bytes().to_vec(), hex("13 35")]);
    let link = lib_link(&r, H80I_GT);
    let mut c = connect(link, gate(H80I_GT), "3-1", Guard::none(), timing, Opening::Service, programs.running()).unwrap();
    let fans_50 = wire::g5_curve(&Curve::flat(50)).bytes().to_vec();
    fake.state().answers = answers(H80I_GT, &[hex("13 35"), fans_50]);
    c.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    c.set_fan("fans", FanSet::Duty(50.0)).unwrap();
    settle(&r);
    programs.set(MakersApp::Runs("iCUE"));
    let held = keeps_it_open(&icue, H80I_GT);
    (c.polled, c.heard) = (None, None);
    c.keepalive().unwrap();
    settle(&r);
    fake.state().log.clear();
    for tick in 0..3 {
        match c.set_fan("fans", FanSet::Duty(100.0)) {
            Err(DeviceError::Io(why)) => assert_eq!(why, ICUE_HAS_IT, "tick {tick}"),
            other => panic!("tick {tick}: {other:?}"),
        }
    }
    settle(&r);
    assert!(lib_writes(&fake).is_empty());
    assert_eq!(fake.log().iter().filter(|c| **c == Called::Count).count(), 2, "one opening tried");
    // iCUE has closed it and still runs: the driver's own try goes out.
    drop(held);
    settle(&icue);
    std::thread::sleep(Duration::from_millis(350));
    let fans_100 = wire::g5_curve(&Curve::flat(100)).bytes().to_vec();
    fake.state().answers = answers(H80I_GT, &[hex("13 42"), fans_100.clone()]);
    fake.state().log.clear();
    (c.polled, c.heard) = (None, None);
    c.keepalive().unwrap();
    settle(&r);
    assert_eq!(fake.log(), lib_opened(&[hex("13 42"), fans_100]));
    fake.state().log.clear();
    assert!(c.set_fan("fans", FanSet::Duty(100.0)).is_ok(), "it went out");
    (c.polled, c.heard) = (None, None);
    c.keepalive().unwrap();
    settle(&r);
    assert_eq!(fake.log(), [], "nothing before the 300 ms");
}

/// Third fix round, point 5 (before the review, point 2): fan control asking for less
/// than full speed while Candela steps aside forgets what was tried, so the first full
/// speed of a new critical episode goes out at once, within the 10 s.
#[test]
fn a_new_critical_episode_while_aside_sends_its_first_full_speed_at_once() {
    let (fake, r) = library_with(H150I_PRO, xpress::GUARD);
    let programs = Programs::new(MakersApp::NoneRuns);
    let timing = Timing { owed_every: Duration::from_secs(10), ..LIB };
    fake.state().answers = answers(H150I_PRO, &g6_opening());
    let link = lib_link(&r, H150I_PRO);
    let mut c = connect(link, gate(H150I_PRO), "3-1", Guard::none(), timing, Opening::Service, programs.running()).unwrap();
    let fan_at = |c: &Cooler<library::LibLink>, duty| c.message(Which::Fan(0), duty, false).bytes().to_vec();
    fake.state().answers = answers(H150I_PRO, &[fan_at(&c, 50.0)]);
    c.set_fan("fan1", FanSet::Duty(50.0)).unwrap();
    settle(&r);
    programs.set(MakersApp::Runs("iCUE"));
    c.polled = None;
    c.keepalive().unwrap();
    settle(&r);
    assert_eq!(c.fans_left_to().as_deref(), Some("iCUE"));
    let full = fan_at(&c, 100.0);
    for episode in ["first", "second"] {
        fake.state().log.clear();
        fake.state().answers = answers(H150I_PRO, std::slice::from_ref(&full));
        c.set_fan("fan1", FanSet::Duty(100.0)).unwrap();
        settle(&r);
        assert_eq!(fake.log(), lib_opened(std::slice::from_ref(&full)), "the {episode} episode's full speed at once");
        // The liquid cools: less, kept.
        fake.state().log.clear();
        c.set_fan("fan1", FanSet::Duty(40.0)).unwrap();
        settle(&r);
        assert_eq!(fake.log(), []);
    }
}

/// Fourth fix round, point 1: a let-go is never the first try of a critical full speed.
/// Fan control's real let-go while Candela steps aside (each channel's exit setting, full
/// speed by default, then the release) leaves nothing tried, so the first critical tick
/// after it sends each channel's full speed at once, one opening a channel, and only the
/// next ticks wait. The same after a critical episode ends (its exit setting and the
/// release again): the next episode's first tick goes out at once, and when it fails
/// (iCUE has the cooler open) it is an error at every tick, with no more openings.
#[test]
fn after_a_let_go_the_first_critical_full_speed_goes_out_at_once() {
    let ((fake, r), (_, icue)) = two_processes(H80I_GT, xpress::GUARD);
    let programs = Programs::new(MakersApp::NoneRuns);
    let timing = Timing { owed_every: Duration::from_secs(10), ..LIB };
    fake.state().answers = answers(H80I_GT, &[wire::configuration(None).bytes().to_vec(), hex("13 35")]);
    let link = lib_link(&r, H80I_GT);
    let mut c = connect(link, gate(H80I_GT), "3-1", Guard::none(), timing, Opening::Service, programs.running()).unwrap();
    let fans_50 = wire::g5_curve(&Curve::flat(50)).bytes().to_vec();
    let fans_100 = wire::g5_curve(&Curve::flat(100)).bytes().to_vec();
    let full = [hex("13 42"), fans_100.clone()];
    fake.state().answers = answers(H80I_GT, &[hex("13 35"), fans_50]);
    c.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    c.set_fan("fans", FanSet::Duty(50.0)).unwrap();
    settle(&r);
    programs.set(MakersApp::Runs("iCUE"));
    fake.state().answers = answers(H80I_GT, &[hex("13 42")]);
    (c.polled, c.heard) = (None, None);
    c.keepalive().unwrap();
    settle(&r);
    assert_eq!(c.fans_left_to().as_deref(), Some("iCUE"));
    let let_go = |c: &mut Cooler<library::LibLink>| {
        for ch in ["pump", "fans"] {
            c.set_fan(ch, FanSet::Duty(100.0)).unwrap();
            c.set_fan(ch, FanSet::Release).unwrap();
        }
        assert!(c.channels().iter().all(|&w| c.channel(w).tried.is_none()), "a let-go leaves nothing tried");
    };
    let tick = |c: &mut Cooler<library::LibLink>| ["pump", "fans"].map(|ch| c.set_fan(ch, FanSet::Duty(100.0)));
    // Fan control's let-go: the exit settings go out (the pump's again: iCUE may have
    // changed it meanwhile), the releases find them there.
    fake.state().answers = answers(H80I_GT, &full);
    let_go(&mut c);
    settle(&r);
    fake.state().log.clear();
    // Too hot: the first tick sends each channel's full speed at once.
    fake.state().answers = answers(H80I_GT, &full);
    assert!(tick(&mut c).iter().all(Result::is_ok));
    settle(&r);
    assert_eq!(fake.log(), [lib_opened(&full[..1]), lib_opened(&full[1..])].concat(), "one opening a channel");
    fake.state().log.clear();
    for _ in 0..3 {
        assert!(tick(&mut c).iter().all(Result::is_ok));
    }
    settle(&r);
    assert_eq!(fake.log(), [], "the next ticks wait");
    // The episode ends: the exit settings (waiting repeats) and the releases.
    let_go(&mut c);
    settle(&r);
    assert_eq!(fake.log(), []);
    // The next episode while iCUE has the cooler open: the first tick is tried at once
    // and fails, and so is every tick after it, with no more openings.
    let held = keeps_it_open(&icue, H80I_GT);
    for t in 0..3 {
        for r in tick(&mut c) {
            match r {
                Err(DeviceError::Io(why)) => assert_eq!(why, ICUE_HAS_IT, "tick {t}"),
                other => panic!("tick {t}: {other:?}"),
            }
        }
    }
    settle(&r);
    assert!(lib_writes(&fake).is_empty());
    assert_eq!(fake.log().iter().filter(|c| **c == Called::Count).count(), 2 * 2, "one opening tried a channel");
    drop(held);
}

/// G5: a cooler opened for the service with the pump at 60 % and the fans at 50 %, then
/// iCUE seen (the pump's full speed goes out as Candela steps aside, `13 42`); the pump's
/// and the fans' full speed.
fn critical_aside(fake: &Fake, r: &Arc<Runner>, programs: &Programs, owed_every: Duration) -> (Cooler<library::LibLink>, [Vec<u8>; 2]) {
    let timing = Timing { owed_every, ..LIB };
    fake.state().answers = answers(H80I_GT, &[wire::configuration(None).bytes().to_vec()]);
    let link = lib_link(r, H80I_GT);
    let mut c = connect(link, gate(H80I_GT), "3-1", Guard::none(), timing, Opening::Service, programs.running()).unwrap();
    let fans_50 = wire::g5_curve(&Curve::flat(50)).bytes().to_vec();
    fake.state().answers = answers(H80I_GT, &[hex("13 35"), fans_50]);
    c.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    c.set_fan("fans", FanSet::Duty(50.0)).unwrap();
    settle(r);
    programs.set(MakersApp::Runs("iCUE"));
    fake.state().answers = answers(H80I_GT, &[hex("13 42")]);
    (c.polled, c.heard) = (None, None);
    c.keepalive().unwrap();
    settle(r);
    assert_eq!(c.fans_left_to().as_deref(), Some("iCUE"));
    (c, [hex("13 42"), wire::g5_curve(&Curve::flat(100)).bytes().to_vec()])
}

/// A tick of fan control at a critical temperature: each channel full speed.
fn critical_tick(c: &mut Cooler<library::LibLink>) -> [DeviceResult<()>; 2] {
    ["pump", "fans"].map(|ch| c.set_fan(ch, FanSet::Duty(100.0)))
}

/// The round of readings the worker runs between the ticks.
fn round_of_readings(c: &mut Cooler<library::LibLink>) {
    (c.polled, c.heard) = (None, None);
    c.keepalive().unwrap();
}

/// Fifth fix round, point 1, the reviewer's case: a critical episode while iCUE runs;
/// the full speed went out and its repeat waits; iCUE, which may have turned the fans
/// down meanwhile, closes in the middle of the episode. The next tick's full speed
/// isn't skipped as already there: the cooler is opened afresh, from the identity on,
/// and each channel's full speed goes out after it. Nothing of the repeat that waited
/// goes out by the driver's own try: the round of readings after it only reads. (In
/// place of the fourth round's test of the waiting repeat, which called the driver's
/// own try where the driver never does.)
#[test]
fn when_icue_closes_in_a_critical_episode_the_next_full_speed_goes_out_after_the_opening_afresh() {
    let (fake, r) = library_with(H80I_GT, xpress::GUARD);
    let programs = Programs::new(MakersApp::NoneRuns);
    let (mut c, full) = critical_aside(&fake, &r, &programs, Duration::from_secs(10));
    // Too hot while iCUE runs: the full speed goes out, and its repeat waits.
    fake.state().answers = answers(H80I_GT, &full);
    assert!(critical_tick(&mut c).iter().all(Result::is_ok));
    assert!(critical_tick(&mut c).iter().all(Result::is_ok));
    assert!(c.pump.again && c.fans[0].again, "the repeat waits");
    settle(&r);
    fake.state().log.clear();
    // iCUE closes.
    programs.set(MakersApp::NoneRuns);
    let config = wire::configuration(None).bytes().to_vec();
    fake.state().answers = answers(H80I_GT, &[&[config.clone()][..], &full].concat());
    assert!(critical_tick(&mut c).iter().all(Result::is_ok));
    settle(&r);
    assert_eq!(
        fake.log(),
        [lib_opened(&[config, full[0].clone()]), lib_opened(&full[1..])].concat(),
        "opened afresh, then each channel's full speed"
    );
    assert_eq!(c.fans_left_to(), None);
    assert!(!c.pump.again && !c.fans[0].again && c.pump.tried.is_none() && c.fans[0].tried.is_none());
    // The round of readings after it reads, and sends nothing of the repeat.
    let status = wire::g5_status().bytes().to_vec();
    fake.state().answers = answers(H80I_GT, std::slice::from_ref(&status));
    fake.state().log.clear();
    round_of_readings(&mut c);
    settle(&r);
    assert_eq!(fake.log(), lib_opened(&[status]));
}

/// Fifth fix round, point 2: the driver's own try of a critical full speed comes no
/// sooner than [`Timing::owed_every`] after its first try, with the rounds of readings
/// between the ticks as the worker runs them. The episode begins more than `owed_every`
/// after the driver's last try (Candela stepping aside): the first tick sends each
/// channel's full speed at once, one opening a channel; until `owed_every` after it,
/// neither the ticks nor the rounds send anything; then one round sends every channel's
/// in one opening. The let-go case checked: at the episode's end, the fans' exit setting
/// below full speed and the releases go out at once, though a full speed was tried just
/// before (a let-go is never paced).
#[test]
fn the_drivers_own_try_of_a_full_speed_comes_no_sooner_than_owed_every_after_its_first() {
    let (fake, r) = library_with(H80I_GT, xpress::GUARD);
    let programs = Programs::new(MakersApp::NoneRuns);
    let every = Duration::from_millis(800);
    let (mut c, full) = critical_aside(&fake, &r, &programs, every);
    std::thread::sleep(every + Duration::from_millis(50));
    fake.state().log.clear();
    // The first tick, and the round after it.
    fake.state().answers = answers(H80I_GT, &full);
    let first = Instant::now();
    assert!(critical_tick(&mut c).iter().all(Result::is_ok));
    round_of_readings(&mut c);
    settle(&r);
    assert_eq!(fake.log(), [lib_opened(&full[..1]), lib_opened(&full[1..])].concat(), "the first at once");
    fake.state().log.clear();
    // The next ticks and rounds, before `owed_every` after the first.
    let mut results = Vec::new();
    while first.elapsed() < every * 3 / 8 {
        results.extend(critical_tick(&mut c));
        round_of_readings(&mut c);
        std::thread::sleep(Duration::from_millis(40));
    }
    settle(&r);
    assert_eq!(fake.log(), [], "nothing more before owed_every after the first");
    assert!(results.len() >= 4 && results.iter().all(Result::is_ok), "{results:?}");
    // Then: the driver's own try, one opening for all channels.
    std::thread::sleep((first + every + Duration::from_millis(50)).saturating_duration_since(Instant::now()));
    fake.state().answers = answers(H80I_GT, &full);
    assert!(critical_tick(&mut c).iter().all(Result::is_ok));
    round_of_readings(&mut c);
    settle(&r);
    assert_eq!(fake.log(), lib_opened(&full), "one opening for all channels");
    // The episode ends: the pump's exit setting (full speed, a repeat that waits) and its
    // release find it there; the fans' exit setting below full speed is kept, and its
    // release sends it at once.
    let fans_40 = wire::g5_curve(&Curve::flat(40)).bytes().to_vec();
    fake.state().answers = answers(H80I_GT, std::slice::from_ref(&fans_40));
    fake.state().log.clear();
    c.set_fan("pump", FanSet::Duty(100.0)).unwrap();
    c.set_fan("pump", FanSet::Release).unwrap();
    c.set_fan("fans", FanSet::Duty(40.0)).unwrap();
    c.set_fan("fans", FanSet::Release).unwrap();
    settle(&r);
    assert_eq!(fake.log(), lib_opened(&[fans_40]), "the let-go at once");
}

/// Fifth fix round (a test the reviewer missed): `send_owed` in a critical episode. iCUE
/// has the cooler open as Candela steps aside, so the pump's full speed and the release
/// of the fans' exit setting fail and are owed; the episode begins while iCUE still has
/// it: the first full speed is tried at once and fails, and every tick is that error,
/// with no write. Once iCUE has closed it, the driver's own try, `owed_every` after the
/// first, sends each channel's full speed once, in one opening: it is each channel's
/// let-go too, so nothing is owed any more, the channels stay fan control's, and the
/// next ticks wait (sent as a let-go it would have cleared what was tried, and the next
/// tick would have sent the same at once).
#[test]
fn a_let_go_owed_as_a_critical_episode_begins_goes_out_once_with_its_full_speed() {
    let ((fake, r), (_, icue)) = two_processes(H80I_GT, xpress::GUARD);
    let programs = Programs::new(MakersApp::NoneRuns);
    let every = Duration::from_millis(600);
    let timing = Timing { owed_every: every, ..LIB };
    fake.state().answers = answers(H80I_GT, &[wire::configuration(None).bytes().to_vec()]);
    let link = lib_link(&r, H80I_GT);
    let mut c = connect(link, gate(H80I_GT), "3-1", Guard::none(), timing, Opening::Service, programs.running()).unwrap();
    let fans_50 = wire::g5_curve(&Curve::flat(50)).bytes().to_vec();
    let full = [hex("13 42"), wire::g5_curve(&Curve::flat(100)).bytes().to_vec()];
    fake.state().answers = answers(H80I_GT, &[hex("13 35"), fans_50]);
    c.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    c.set_fan("fans", FanSet::Duty(50.0)).unwrap();
    settle(&r);
    fake.state().log.clear();
    let held = keeps_it_open(&icue, H80I_GT);
    programs.set(MakersApp::Runs("iCUE"));
    round_of_readings(&mut c);
    c.set_fan("fans", FanSet::Duty(40.0)).unwrap();
    assert!(c.set_fan("fans", FanSet::Release).is_err());
    assert!(c.pump.owed && c.fans[0].owed, "both owe their let-go");
    // Too hot while iCUE has it.
    let first = Instant::now();
    for t in 0..3 {
        for r in critical_tick(&mut c) {
            match r {
                Err(DeviceError::Io(why)) => assert_eq!(why, ICUE_HAS_IT, "tick {t}"),
                other => panic!("tick {t}: {other:?}"),
            }
        }
        round_of_readings(&mut c);
    }
    assert!(first.elapsed() < every);
    settle(&r);
    assert!(lib_writes(&fake).is_empty());
    // iCUE closes it; the driver's own try.
    drop(held);
    settle(&icue);
    std::thread::sleep((first + every + Duration::from_millis(50)).saturating_duration_since(Instant::now()));
    fake.state().answers = answers(H80I_GT, &full);
    fake.state().log.clear();
    round_of_readings(&mut c);
    settle(&r);
    assert_eq!(fake.log(), lib_opened(&full), "each full speed once, in one opening");
    assert!(!c.pump.owed && !c.fans[0].owed, "its let-go went out with it");
    assert!(c.pump.managed && c.fans[0].managed, "still fan control's");
    // The next ticks wait.
    fake.state().log.clear();
    for _ in 0..3 {
        assert!(critical_tick(&mut c).iter().all(Result::is_ok));
        round_of_readings(&mut c);
    }
    settle(&r);
    assert_eq!(fake.log(), [], "the next ticks wait");
}

/// Fourth fix round, point 1: a release while a full speed that didn't go out waits:
/// the let-go goes out, and the waiting full speed doesn't after it.
#[test]
fn a_release_while_a_full_speed_waits_sends_the_let_go_and_not_the_full_speed() {
    let ((fake, r), (_, icue)) = two_processes(H80I_GT, xpress::GUARD);
    let programs = Programs::new(MakersApp::NoneRuns);
    let timing = Timing { owed_every: Duration::from_millis(300), ..LIB };
    fake.state().answers = answers(H80I_GT, &[wire::configuration(None).bytes().to_vec()]);
    let link = lib_link(&r, H80I_GT);
    let mut c = connect(link, gate(H80I_GT), "3-1", Guard::none(), timing, Opening::Service, programs.running()).unwrap();
    let fans_100 = wire::g5_curve(&Curve::flat(100)).bytes().to_vec();
    programs.set(MakersApp::Runs("iCUE"));
    (c.polled, c.heard) = (None, None);
    c.keepalive().unwrap();
    settle(&r);
    let held = keeps_it_open(&icue, H80I_GT);
    assert!(c.set_fan("fans", FanSet::Duty(100.0)).is_err());
    assert!(c.set_fan("fans", FanSet::Duty(100.0)).is_err());
    assert!(c.fans[0].again && c.fans[0].unsent.is_some());
    drop(held);
    settle(&icue);
    settle(&r);
    fake.state().log.clear();
    fake.state().answers = answers(H80I_GT, std::slice::from_ref(&fans_100));
    c.set_fan("fans", FanSet::Release).unwrap();
    settle(&r);
    assert_eq!(fake.log(), lib_opened(std::slice::from_ref(&fans_100)), "the let-go");
    assert!(!c.fans[0].again && c.fans[0].tried.is_none() && c.fans[0].unsent.is_none());
    fake.state().log.clear();
    std::thread::sleep(Duration::from_millis(350));
    (c.polled, c.heard) = (None, None);
    c.keepalive().unwrap();
    settle(&r);
    assert_eq!(fake.log(), [], "the full speed doesn't go out after it");
}

/// Third fix round, point 1: a cooler whose library is stuck while its pump is managed,
/// closed as the worker closes one turned off or handed back (its stop, then dropped),
/// keeps its line in the out-of-reach list and its mark: the service is still ended,
/// and the rescue sets it to full speed. Only the library reaching the cooler again
/// takes both away. (`rescue_wanted` is `wanted_after` with 30 s.)
#[test]
fn a_cooler_closed_while_its_library_is_stuck_keeps_its_line_and_its_mark() {
    let (fake, r) = library_with(H80I_GT, Duration::from_millis(50));
    let config = wire::configuration(None).bytes().to_vec();
    fake.state().answers = answers(H80I_GT, &[config.clone(), hex("13 35")]);
    let mut c = open_lib_at(&r, H80I_GT, "7-3");
    let id = c.info.id.clone();
    c.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    fake.state().stall = Some(Duration::from_millis(1500));
    assert!(c.set_fan("pump", FanSet::Duty(80.0)).is_err());
    std::thread::sleep(OUT_OF_REACH_LIMIT + Duration::from_millis(50));
    assert!(c.set_fan("pump", FanSet::Duty(80.0)).is_err());
    assert!(c.stop().is_err(), "the pump's let-go is given up");
    drop(c);
    assert!(out_of_reach_now(&id), "the line outlives the cooler");
    assert!(!mark::marks().left_now(&id));
    assert!(wanted_after(OUT_OF_REACH_LIMIT).is_some(), "the rescue is still asked for");
    assert!(mark::marks().left_now(&id), "for this cooler: its mark is left");
    // Reached again: both go.
    freed(&r);
    fake.state().answers = answers(H80I_GT, &[config]);
    let _c = open_lib_at(&r, H80I_GT, "7-3");
    assert!(!out_of_reach_now(&id) && !mark::marks().left_now(&id));
}

/// Second fix round, point 2: the service that held its beat for a cooler left it a
/// mark. A service started in the same start of the PC doesn't open that cooler through
/// the library: it is listed with the note instead; the rescue and raw USB don't look at
/// the mark. A mark from an earlier start, one whose start can't be told and a file that
/// doesn't parse are removed, and the cooler opened as usual. Third fix round, point 2:
/// the file keeps the service's whole value of the start, and the service's comparison
/// decides (here a stand-in that goes by "session"; the service's own is tested in
/// `main.rs`).
#[test]
fn a_mark_of_this_start_of_the_pc_leaves_the_cooler_alone_and_one_of_an_earlier_start_goes() {
    let dir = std::env::temp_dir().join(format!("candela-asetek-mark-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let write: mark::WriteFile = |p, b| std::fs::write(p, b);
    let file = dir.join(MARK_FILE);
    let model = model_of(CORSAIR, H150I_PRO).unwrap();
    let id = device_id(H150I_PRO, "3-1");
    fn by_session(kept: &serde_json::Value, now: &serde_json::Value) -> Option<bool> {
        Some(kept.get("session")?.as_str()? == now.get("session")?.as_str()?)
    }
    let start = |v: serde_json::Value| MarkStart { now: v, same: by_session };
    let this = serde_json::json!({ "started_ms": 1_000_000, "session": "s1", "machine": "m1", "suspended_ms": 7 });
    let library = |marks: &mark::Marks| left_alone_by_mark(model, "3-1", &Way::Library, Opening::Service, marks);

    let mut first = mark::Marks::load(&dir, start(this.clone()), write);
    assert_eq!(library(&first), None);
    first.leave(&id);
    let kept: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(kept["boot"], this, "the whole value of the start is kept");
    assert_eq!(kept["coolers"], serde_json::json!([id]));
    let next = mark::Marks::load(&dir, start(this.clone()), write);
    assert_eq!(
        library(&next).as_deref(),
        Some(
            "Corsair Hydro H150i PRO (usb 3-1): Corsair's driver stopped answering; Candela leaves this cooler alone \
             until the PC restarts. If its fans aren't at full speed, restart the PC."
        ),
        "left alone in this start of the PC, with the note find lists"
    );
    assert_eq!(left_alone_by_mark(model, "3-1", &Way::RawUsb, Opening::Service, &next), None, "WinUSB");
    assert_eq!(left_alone_by_mark(model, "3-1", &Way::Library, Opening::Rescue, &next), None, "the rescue");
    assert_eq!(left_alone_by_mark(model, "3-2", &Way::Library, Opening::Service, &next), None, "a twin");

    let later = serde_json::json!({ "started_ms": 1_000_000, "session": "s2" });
    let restarted = mark::Marks::load(&dir, start(later), write);
    assert_eq!(library(&restarted), None, "opened as usual in another start");
    assert!(!file.exists(), "and the mark removed");

    // A start that can't be told, and a file that doesn't parse: removed, opened as usual.
    for (kept, now) in [
        (serde_json::to_vec(&serde_json::json!({ "boot": {}, "coolers": [id] })).unwrap(), this.clone()),
        (b"{ \"boot\": ".to_vec(), this.clone()),
    ] {
        std::fs::write(&file, kept).unwrap();
        let next = mark::Marks::load(&dir, start(now), write);
        assert_eq!(library(&next), None);
        assert!(!file.exists());
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Fourth fix round, point 4: what the This PC page asks ([`left_alone`], by the
/// cooler's ids and USB place, as `held_back`): yes only through Silicon Labs' library
/// and for a mark of this start of the PC; never on WinUSB, for a twin, or for a mark
/// of an earlier start. Fifth fix round, point 4: it hears the note's first words only,
/// without the "; " and ". " of the whole note, which the devices list keeps.
#[test]
fn the_this_pc_page_hears_of_a_held_back_cooler_only_on_the_library_way() {
    let dir = std::env::temp_dir().join(format!("candela-asetek-mark-page-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let write: mark::WriteFile = |p, b| std::fs::write(p, b);
    fn by_session(kept: &serde_json::Value, now: &serde_json::Value) -> Option<bool> {
        Some(kept.get("session")?.as_str()? == now.get("session")?.as_str()?)
    }
    let start = |session: &str| MarkStart { now: serde_json::json!({ "session": session }), same: by_session };
    let mut first = mark::Marks::load(&dir, start("s1"), write);
    first.leave(&device_id(H150I_PRO, "3-1"));
    let next = mark::Marks::load(&dir, start("s1"), write);
    assert!(held_back(H150I_PRO, "3-1", &Way::Library, Opening::Service, &next));
    assert_eq!(page_note(H150I_PRO, "3-1", &Way::Library, &next), Some("Corsair's driver stopped answering"));
    assert_eq!(page_note(H150I_PRO, "3-1", &Way::RawUsb, &next), None);
    assert!(mark::NOTE_HUNG.starts_with("Corsair's driver stopped answering; "), "one source");
    assert!(!held_back(H150I_PRO, "3-1", &Way::RawUsb, Opening::Service, &next), "WinUSB");
    assert!(!held_back(H150I_PRO, "3-2", &Way::Library, Opening::Service, &next), "a twin");
    let restarted = mark::Marks::load(&dir, start("s2"), write);
    assert!(!held_back(H150I_PRO, "3-1", &Way::Library, Opening::Service, &restarted), "an earlier start's");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The everyday things the service does while Candela steps aside: nothing of them
/// reaches the cooler, and none is an error.
fn a_while_aside(c: &mut dyn Device) {
    c.keepalive().unwrap();
    let _ = c.fan_readings();
    let _ = c.sensor_readings();
    c.write_frame(&[Rgb::new(9, 9, 9)]).unwrap();
}

/// Through Corsair's driver, when iCUE or its Corsair service is first seen (fix point
/// 1b, second fix round point 5a): the driver sends the pump's full speed itself in that
/// exchange, nothing more is read, the warning says what the cooler was left with and
/// fan control hears of it ([`Device::fans_left_to`]) and lets go of the rest as at a
/// stop: the exit settings go out (full speed at once, a lower speed with the release
/// that follows it; the pump's exit setting too, though it has just had its full speed:
/// after a let-go nothing counts as tried, fourth fix round, point 1). Then nothing,
/// readings and colours
/// included, until both have stopped; then the cooler is opened afresh from the
/// identity, the let-go goes out again (what iCUE did isn't known), and the colour set
/// meanwhile shows.
#[test]
fn on_corsairs_driver_icue_gets_the_let_go_then_nothing_until_it_has_stopped() {
    let programs = Programs::new(MakersApp::NoneRuns);
    let (fake, r) = library_with(H150I_PRO, xpress::GUARD);
    let blue = Rgb::new(0x00, 0x80, 0xFF);
    let set_up = [hex("30 46"), hex("42 00 28"), hex("56 02 00 80 FF 00 80 FF"), hex("55 01")];
    fake.state().answers = answers(H150I_PRO, &[&g6_opening()[..], &set_up].concat());
    let mut c = open_lib(&r, H150I_PRO, Opening::Service, programs.running());
    c.set_fan("pump", FanSet::Duty(70.0)).unwrap();
    c.set_fan("fan1", FanSet::Duty(40.0)).unwrap();
    c.write_frame(&[blue]).unwrap();
    settle(&r);
    fake.state().log.clear();
    programs.set(MakersApp::Runs("iCUE"));
    fake.state().answers = answers(H150I_PRO, &[hex("30 64")]);
    c.polled = None;
    c.keepalive().unwrap();
    settle(&r);
    assert_eq!(fake.log(), lib_opened(&[hex("30 64")]), "the pump's full speed at once, nothing read");
    assert_eq!(c.fans_left_to().as_deref(), Some("iCUE"));
    let pump_left = format!(
        "{ICUE_WARNING} Candela left the pump at full speed. The fans keep their last speeds until Candela lets go of them."
    );
    assert_eq!(c.warning(), Some(pump_left));
    fake.state().log.clear();
    // Fan control's let-go: the pump's exit setting (full speed), the release, which
    // finds it there; fan 1's exit setting (40 %), kept, then its release on the curve
    // with the 60 °C tail.
    let fan_let_go = wire::g6_curve(0, &Curve::flat(40)).bytes().to_vec();
    fake.state().answers = answers(H150I_PRO, &[hex("30 64"), fan_let_go.clone()]);
    c.set_fan("pump", FanSet::Duty(100.0)).unwrap();
    c.set_fan("pump", FanSet::Release).unwrap();
    c.set_fan("fan1", FanSet::Duty(40.0)).unwrap();
    c.set_fan("fan1", FanSet::Release).unwrap();
    settle(&r);
    assert_eq!(fake.log(), [lib_opened(&[hex("30 64")]), lib_opened(std::slice::from_ref(&fan_let_go))].concat());
    assert_eq!(
        c.warning().unwrap(),
        format!("{ICUE_WARNING} Candela left the pump at full speed and the fans at their speed for when Candela stops.")
    );
    // Then nothing reaches the library, and nothing is an error.
    fake.state().log.clear();
    for _ in 0..3 {
        c.polled = None;
        a_while_aside(&mut c);
    }
    let red = Rgb::new(0xFF, 0x00, 0x00);
    c.write_frame(&[red]).unwrap();
    settle(&r);
    assert_eq!(fake.log(), []);
    // Both have stopped: one opening for the identity, the let-go again (iCUE may have
    // changed anything: nothing is skipped as already there, fifth fix round, point 1),
    // the round and the colour set meanwhile; the next round reads.
    programs.set(MakersApp::NoneRuns);
    let colour = [hex("56 02 FF 00 00 FF 00 00"), hex("55 01")];
    let back = [&[hex("AA"), hex("30 64"), fan_let_go][..], &g6_round(), &colour].concat();
    let next = g6_round();
    fake.state().answers = answers(H150I_PRO, &[&back[..], &next].concat());
    c.polled = None;
    c.keepalive().unwrap();
    c.polled = None;
    c.keepalive().unwrap();
    settle(&r);
    assert_eq!(fake.log(), [lib_opened(&back), lib_opened(&next)].concat());
    assert_eq!((c.warning(), c.fans_left_to()), (None, None));
}

/// The cooler and iCUE as two processes see it through Corsair's driver: a device one of
/// them has open can't be opened by the other until it is closed (assumed:
/// `corsair-axi.md` section 12).
struct OneOpener {
    fake: Fake,
    /// The index of each device that is open, and which process has it.
    open: Arc<Mutex<HashMap<u32, u8>>>,
    process: u8,
}

/// What the stand-in driver says to an open of a device the other process has.
const OPEN_ELSEWHERE: u32 = 0x04;

impl Calls for OneOpener {
    fn find(&mut self, export: Export) -> bool {
        self.fake.find(export)
    }
    fn count(&mut self, n: &mut u32) -> u32 {
        self.fake.count(n)
    }
    fn product_string(&mut self, index: u32, text: Text, room: &mut [u8; 256]) -> u32 {
        self.fake.product_string(index, text, room)
    }
    fn open(&mut self, index: u32, handle: &mut usize) -> u32 {
        {
            let mut open = self.open.lock().unwrap();
            if open.get(&index).is_some_and(|p| *p != self.process) {
                return OPEN_ELSEWHERE;
            }
            open.insert(index, self.process);
        }
        self.fake.open(index, handle)
    }
    fn close(&mut self, handle: usize) -> u32 {
        let process = self.process;
        self.open.lock().unwrap().retain(|index, p| !(*p == process && HANDLE + *index as usize == handle));
        self.fake.close(handle)
    }
    fn read(&mut self, handle: usize, buf: &mut [u8], got: &mut u32) -> u32 {
        self.fake.read(handle, buf, got)
    }
    fn write(&mut self, handle: usize, data: &[u8], sent: &mut u32) -> u32 {
        self.fake.write(handle, data, sent)
    }
    fn flush(&mut self, handle: usize, transmit: u8, receive: u8) -> u32 {
        self.fake.flush(handle, transmit, receive)
    }
    fn timeouts(&mut self, read_ms: u32, write_ms: u32) -> u32 {
        self.fake.timeouts(read_ms, write_ms)
    }
    fn baud(&mut self, handle: usize, baud: u32) -> u32 {
        self.fake.baud(handle, baud)
    }
    fn library_version(&mut self, high: &mut u32, low: &mut u32) -> u32 {
        self.fake.library_version(high, low)
    }
    fn driver_version(&mut self, high: &mut u32, low: &mut u32) -> u32 {
        self.fake.driver_version(high, low)
    }
}

/// Two processes, each with the library behind its own thread, on one Corsair driver:
/// Candela's (the first) and another (iCUE, say, or the emergency service's). Each gives
/// a call up after `guard`.
fn two_processes(pid: u16, guard: Duration) -> ((Fake, Arc<Runner>), (Fake, Arc<Runner>)) {
    let open = Arc::new(Mutex::new(HashMap::new()));
    let process = |n: u8| {
        let fake = Fake::default();
        fake.state().devices = vec![device(pid).0];
        let calls = OneOpener { fake: fake.clone(), open: open.clone(), process: n };
        let runner = Runner::start(Box::new(calls), guard).unwrap().0;
        fake.state().log.clear();
        (fake, runner)
    };
    (process(1), process(2))
}

/// The other process opens the cooler and keeps it open until the link is let go of.
fn keeps_it_open(runner: &Arc<Runner>, pid: u16) -> library::LibLink {
    let mut link = lib_link(runner, pid);
    link.hold();
    link.take().unwrap();
    link
}

/// While Candela steps aside for iCUE, full speed (a critical temperature), a let-go
/// and a stop are always tried (fix points 1c and 1d). While iCUE has the cooler open
/// they fail, say that iCUE has it, and the channels stay Candela's: fan control and
/// the hand-back record count the let-go as failed. Once iCUE has closed it, they go
/// out at once: the stop's let-go that failed before left nothing tried (fourth fix
/// round, point 1).
#[test]
fn while_icue_runs_full_speed_and_the_let_go_are_tried_and_fail_when_icue_has_the_cooler() {
    let ((fake, r), (_, icue)) = two_processes(H80I_GT, xpress::GUARD);
    let programs = Programs::new(MakersApp::NoneRuns);
    fake.state().answers = answers(H80I_GT, &[wire::configuration(None).bytes().to_vec(), hex("13 35")]);
    let mut c = open_lib(&r, H80I_GT, Opening::Service, programs.running());
    c.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    settle(&r);
    programs.set(MakersApp::Runs("iCUE"));
    let held = keeps_it_open(&icue, H80I_GT);
    fake.state().log.clear();
    let has_it = |r: DeviceResult<()>| match r {
        Err(DeviceError::Io(why)) => assert_eq!(why, "another program (iCUE, for example) has the cooler open, so Candela can't reach it"),
        other => panic!("{other:?}"),
    };
    has_it(c.set_fan("fans", FanSet::Duty(100.0)));
    has_it(c.set_fan("pump", FanSet::Release));
    has_it(c.stop());
    assert!(c.pump.managed && c.fans[0].managed, "still Candela's");
    settle(&r);
    assert!(lib_writes(&fake).is_empty());
    // Each tried one opening (listed twice before the open, which iCUE's keeps from it).
    assert_eq!(fake.log().iter().filter(|c| **c == Called::Count).count(), 3 * 2);
    // iCUE has closed it, and still runs.
    drop(held);
    settle(&icue);
    let fans_100 = wire::g5_curve(&Curve::flat(100)).bytes().to_vec();
    fake.state().answers = answers(H80I_GT, &[fans_100.clone(), hex("13 42")]);
    fake.state().log.clear();
    c.set_fan("fans", FanSet::Duty(100.0)).unwrap();
    c.stop().unwrap();
    settle(&r);
    assert_eq!(fake.log(), [lib_opened(std::slice::from_ref(&fans_100)), lib_opened(&[hex("13 42")])].concat());
    assert!(!c.pump.managed && !c.fans[0].managed);
    assert_eq!(
        c.warning().unwrap(),
        format!("{ICUE_WARNING} Candela left the pump at its highest level and the fans at their speed for when Candela stops.")
    );
}

/// Right after the service starts it doesn't know yet whether iCUE runs (fix points 1c
/// and 5): through Corsair's driver the cooler isn't opened, nothing is read and no
/// colour goes out, without a warning; nothing is let go of, and a lower speed is kept.
/// A let-go and a stop go out or fail, never return without: while another program has
/// the cooler they fail, and the channels stay Candela's. They go out before the
/// cooler's identity was ever sent, on purpose (second fix round, point 4): with full
/// speed they put it in its safe state, as the rescue's messages do. Once the service
/// knows none runs, the cooler is opened (G5: the configuration message carries the
/// colour set meanwhile).
#[test]
fn before_the_service_knows_a_stop_and_a_let_go_go_out_or_fail() {
    let ((fake, r), (_, other)) = two_processes(H80I_GT, xpress::GUARD);
    let programs = Programs::new(MakersApp::NotKnown);
    let mut c = open_lib(&r, H80I_GT, Opening::Service, programs.running());
    let blue = Rgb::new(0x00, 0x80, 0xFF);
    c.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    c.set_fan("fans", FanSet::Duty(50.0)).unwrap();
    c.write_frame(&[blue]).unwrap();
    c.keepalive().unwrap();
    settle(&r);
    assert_eq!(fake.log(), [], "not even opened");
    assert_eq!((c.warning(), c.fans_left_to()), (None, None));
    // Another program has the cooler: the let-go and the stop fail.
    let held = keeps_it_open(&other, H80I_GT);
    let Err(DeviceError::Io(why)) = c.set_fan("fans", FanSet::Release) else { panic!("let go") };
    assert_eq!(why, link::IN_USE);
    assert!(c.stop().is_err());
    assert!(c.pump.managed && c.fans[0].managed);
    assert!(lib_writes(&fake).is_empty());
    // It has closed it: the stop's let-go goes out, in one opening.
    drop(held);
    settle(&other);
    let fans_50 = wire::g5_curve(&Curve::flat(50)).bytes().to_vec();
    fake.state().answers = answers(H80I_GT, &[hex("13 42"), fans_50.clone()]);
    fake.state().log.clear();
    c.stop().unwrap();
    settle(&r);
    assert_eq!(fake.log(), lib_opened(&[hex("13 42"), fans_50]));
    // None runs: the start opens it, the configuration message with the colour set
    // before.
    programs.set(MakersApp::NoneRuns);
    let lit = wire::configuration(Some(blue)).bytes().to_vec();
    fake.state().answers = answers(H80I_GT, std::slice::from_ref(&lit));
    fake.state().log.clear();
    c.start().unwrap();
    settle(&r);
    assert_eq!(fake.log(), lib_opened(&[lit]));
    assert_eq!(c.shown, Some(blue));
}

/// The rescue on both ways (the lead's decision 5): opened without the identity, without
/// asking which of Corsair's programs runs; through the library its opening opens
/// nothing (fix point 2), and the rescue's messages share one opening; then full speed.
#[test]
fn the_rescue_works_on_both_ways() {
    let icue = || -> Running { Box::new(|| MakersApp::Runs("iCUE")) };
    let all = |pid: u16| -> Vec<(String, FanSet)> {
        channels_of(pid).iter().map(|ch| (ch.id.clone(), FanSet::Duty(100.0))).collect()
    };
    for (pid, rescue) in [
        (H80I_GT, vec![hex("13 42"), hex("11 00 00 3B 3C 3C 3C 3C 64 64 64 64 64 64")]),
        (H150I_PRO, vec![hex("30 64"), hex("42 00 64"), hex("42 01 64"), hex("42 02 64")]),
    ] {
        let (fake, r) = library_with(pid, xpress::GUARD);
        let mut c = open_lib(&r, pid, Opening::Rescue, icue());
        settle(&r);
        assert_eq!(fake.log(), [], "{pid:04x}");
        fake.state().answers = answers(pid, &rescue);
        let done = c.rescue_fans(&all(pid));
        assert!(done.iter().all(|(_, r)| r.is_ok()), "{pid:04x}: {done:?}");
        settle(&r);
        assert_eq!(fake.log(), lib_opened(&rescue), "{pid:04x}");

        let mock = Mock::golden(pid);
        let mut c = connect(mock.clone(), gate(pid), "3-1", Guard::none(), TEST, Opening::Rescue, icue()).unwrap();
        assert_eq!(mock.events(), [Event::Take, CLEAR_TO_SEND, Event::GiveBack]);
        let done = c.rescue_fans(&all(pid));
        assert!(done.iter().all(|(_, r)| r.is_ok()), "{pid:04x}: {done:?}");
        assert_eq!(mock.writes(), rescue, "{pid:04x}");
    }
}

/// A rescue whose opening fails on the library way is tried again (fix point 2): its
/// opening opens nothing, so the device is the rescue's even while another program has
/// the cooler; that try fails, and the emergency service's next try opens it for its
/// messages. The emergency service never runs while Candela's service lives (the claim
/// keeps it out, and a service that stopped beating is ended first): the other process
/// here is iCUE, say.
#[test]
fn a_rescue_whose_opening_fails_on_the_library_way_is_tried_again() {
    let ((guard, rg), (_, other)) = two_processes(H80I_GT, xpress::GUARD);
    let held = keeps_it_open(&other, H80I_GT);
    let mut g = open_lib(&rg, H80I_GT, Opening::Rescue, none_runs());
    let sets = sets(&[("pump", FanSet::Duty(100.0)), ("fans", FanSet::Duty(100.0))]);
    let done = g.rescue_fans(&sets);
    assert!(done.iter().all(|(_, r)| matches!(r, Err(DeviceError::Io(w)) if w == link::IN_USE)), "{done:?}");
    assert!(lib_writes(&guard).is_empty());
    drop(held);
    settle(&other);
    let rescue = [hex("13 42"), hex("11 00 00 3B 3C 3C 3C 3C 64 64 64 64 64 64")];
    guard.state().answers = answers(H80I_GT, &rescue);
    guard.state().log.clear();
    let done = g.rescue_fans(&sets);
    assert!(done.iter().all(|(_, r)| r.is_ok()), "{done:?}");
    settle(&rg);
    assert_eq!(guard.log(), lib_opened(&rescue));
}

/// A call to the library that was given up (the lead's decision 6): that opening is used
/// no more, and the cooler is opened afresh from the start of the opening order and the
/// identity before anything else goes out; nothing reaches the library while the call
/// is stuck. What a channel was owed goes out after the reopen: a duty with fan
/// control's next setting, a let-go with the next round of readings.
#[test]
fn after_a_given_up_call_the_cooler_is_opened_afresh_and_what_was_owed_goes_out() {
    let (fake, r) = library_with(H80I_GT, Duration::from_millis(50));
    let config = wire::configuration(None).bytes().to_vec();
    let fans_40 = wire::g5_curve(&Curve::flat(40)).bytes().to_vec();
    fake.state().answers = answers(H80I_GT, &[config.clone(), hex("13 35"), fans_40.clone(), fans_40.clone()]);
    let mut c = open_lib(&r, H80I_GT, Opening::Service, none_runs());
    c.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    c.set_fan("fans", FanSet::Duty(40.0)).unwrap();
    c.set_fan("fans", FanSet::Release).unwrap();
    assert!(!c.fans[0].managed && !c.fans[0].owed);
    settle(&r);
    fake.state().log.clear();
    fake.state().stall = Some(Duration::from_millis(600));
    let Err(DeviceError::Io(why)) = c.set_fan("pump", FanSet::Duty(80.0)) else { panic!("not given up") };
    assert!(why.contains(xpress::STUCK), "{why}");
    let stuck = fake.log();
    // While the call is stuck: tried, refused at once, nothing reaches the library.
    assert!(c.set_fan("pump", FanSet::Duty(80.0)).is_err());
    assert_eq!(fake.log(), stuck);
    freed(&r);
    fake.state().log.clear();
    let pump_80 = wire::g5_pump(80.0).bytes().to_vec();
    fake.state().answers = answers(H80I_GT, &[config.clone(), pump_80.clone(), fans_40.clone()]);
    c.set_fan("pump", FanSet::Duty(80.0)).unwrap();
    c.polled = None;
    c.heard = None;
    c.keepalive().unwrap();
    settle(&r);
    assert_eq!(fake.log(), [lib_opened(&[config, pump_80]), lib_opened(&[fans_40])].concat());
    assert!(!c.fans[0].owed);
}

/// A stop while a call is given up: the let-go that couldn't go out is the stop's
/// error, and the channel stays Candela's, as a failed let-go always is (fan control's
/// tries and the hand-back record say so). The next try opens the cooler afresh and
/// lets go, in one opening.
#[test]
fn a_stop_while_a_call_is_given_up_says_the_let_go_didnt_go_out() {
    let (fake, r) = library_with(H150I_PRO, Duration::from_millis(50));
    fake.state().answers = answers(H150I_PRO, &[&g6_opening()[..], &[hex("30 46")]].concat());
    let mut c = open_lib(&r, H150I_PRO, Opening::Service, none_runs());
    c.set_fan("pump", FanSet::Duty(70.0)).unwrap();
    fake.state().stall = Some(Duration::from_millis(600));
    let Err(DeviceError::Io(why)) = c.stop() else { panic!("let go") };
    assert!(why.contains(xpress::STUCK), "{why}");
    assert!(c.pump.managed);
    freed(&r);
    settle(&r);
    fake.state().log.clear();
    fake.state().answers = answers(H150I_PRO, &[hex("AA"), hex("30 64")]);
    c.stop().unwrap();
    settle(&r);
    assert_eq!(fake.log(), lib_opened(&[hex("AA"), hex("30 64")]));
    assert!(!c.pump.managed);
}

/// The PC's sleep on the library way (the lead's decision 8): let go before it, opened
/// afresh after the wake (the configuration message with the LED as last set), and the
/// pump goes out again with its next setting; one opening each.
#[test]
fn sleep_and_wake_on_the_library_way() {
    let (fake, r) = library_with(H80I_GT, xpress::GUARD);
    let blue = Rgb::new(0x00, 0x80, 0xFF);
    let config = wire::configuration(None).bytes().to_vec();
    let lit = wire::configuration(Some(blue)).bytes().to_vec();
    fake.state().answers = answers(H80I_GT, &[config, lit.clone(), hex("13 35"), hex("13 42")]);
    let mut c = open_lib(&r, H80I_GT, Opening::Service, none_runs());
    c.write_frame(&[blue]).unwrap();
    c.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    settle(&r);
    fake.state().log.clear();
    c.stop().unwrap();
    settle(&r);
    assert_eq!(fake.log(), lib_opened(&[hex("13 42")]), "the pump let go of at full speed");
    fake.state().log.clear();
    let pump_60 = wire::g5_pump(60.0).bytes().to_vec();
    fake.state().answers = answers(H80I_GT, &[lit.clone(), pump_60.clone()]);
    c.start().unwrap();
    c.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    settle(&r);
    assert_eq!(fake.log(), [lib_opened(&[lit]), lib_opened(&[pump_60])].concat());
}

/// A cooler opened on the library way at `place`, so a test of [`OUT_OF_REACH`] has a
/// line of its own.
fn open_lib_at(runner: &Arc<Runner>, pid: u16, place: &str) -> Cooler<library::LibLink> {
    connect(lib_link(runner, pid), gate(pid), place, Guard::none(), LIB, Opening::Service, none_runs()).unwrap()
}

/// Stands for 30 s in these tests.
const OUT_OF_REACH_LIMIT: Duration = Duration::from_millis(300);

fn out_of_reach_now(id: &str) -> bool {
    out_of_reach_for(OUT_OF_REACH_LIMIT).iter().any(|(i, _)| i == id)
}

/// Silicon Labs' library that hangs while the service lives (fix point 7): from the
/// first exchange that finds it stuck, with the pump managed, the cooler is out of
/// reach; 30 s later the service stops its beat (`guard.rs`), so the emergency service
/// ends it and rescues. The line stays when the service drops the cooler meanwhile, and
/// an opening that reaches the library again ends it.
#[test]
fn a_library_out_of_reach_for_30_s_with_a_managed_pump_stops_the_beat() {
    let (fake, r) = library_with(H80I_GT, Duration::from_millis(50));
    let config = wire::configuration(None).bytes().to_vec();
    fake.state().answers = answers(H80I_GT, &[config.clone(), hex("13 35")]);
    let mut c = open_lib_at(&r, H80I_GT, "7-1");
    let id = c.info.id.clone();
    c.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    fake.state().stall = Some(Duration::from_millis(1500));
    assert!(c.set_fan("pump", FanSet::Duty(80.0)).is_err());
    assert!(!out_of_reach_now(&id), "not yet");
    std::thread::sleep(OUT_OF_REACH_LIMIT + Duration::from_millis(50));
    assert!(c.set_fan("pump", FanSet::Duty(80.0)).is_err());
    let (_, why) = out_of_reach_for(OUT_OF_REACH_LIMIT).into_iter().find(|(i, _)| *i == id).expect("out of reach");
    assert!(why.starts_with("Silicon Labs' library hasn't reached the Corsair Hydro H80i GT for "), "{why}");
    assert!(why.ends_with(
        "while Candela sets its pump and fans, so the service stops its beat: the emergency service ends it and tries to \
         set the cooler to full speed"
    ));
    // Dropped by the service (too many failures): its pump keeps the last speed all the same.
    drop(c);
    assert!(out_of_reach_now(&id));
    freed(&r);
    fake.state().answers = answers(H80I_GT, &[config]);
    let _c = open_lib_at(&r, H80I_GT, "7-1");
    assert!(!out_of_reach_for(Duration::ZERO).iter().any(|(i, _)| *i == id), "reached again");
}

/// With nothing managed, the library stuck in a reading leaves the beat alone: the
/// cooler sets itself then. Nor do the AXi power supplies on the same library, alone:
/// only the coolers keep lines.
#[test]
fn nothing_managed_or_the_axi_alone_never_stops_the_beat() {
    let (fake, r) = library_with(H80I_GT, Duration::from_millis(50));
    fake.state().answers = answers(H80I_GT, &[wire::configuration(None).bytes().to_vec()]);
    let mut c = open_lib_at(&r, H80I_GT, "7-2");
    fake.state().stall = Some(Duration::from_millis(1500));
    (c.polled, c.heard) = (None, None);
    assert!(c.keepalive().is_err());
    std::thread::sleep(OUT_OF_REACH_LIMIT + Duration::from_millis(50));
    (c.polled, c.heard) = (None, None);
    assert!(c.keepalive().is_err());
    assert!(!out_of_reach_for(Duration::ZERO).iter().any(|(i, _)| *i == c.info.id));
    // An AXi power supply's call stuck on a library of its own past the limit.
    let fake = Fake::default();
    let r = Runner::start(Box::new(fake.clone()), Duration::from_millis(50)).unwrap().0;
    let axi = xpress::Want {
        vid: 0x1B1C,
        pid: 0x1C11,
        instance: r"USB\VID_1B1C&PID_1C11\B2".into(),
        serial: None,
        alone: true,
        chip: crate::usbxpress::Chip::Firmware,
        room: xpress::READ_ROOM,
    };
    let mut pipe = xpress::LibPipe::open(&r, axi).unwrap();
    fake.state().stall = Some(Duration::from_millis(1500));
    let mut buf = [0u8; 8];
    assert!(crate::usbxpress::Pipe::read(&mut pipe, &mut buf, Duration::from_millis(10)).is_err());
    std::thread::sleep(OUT_OF_REACH_LIMIT + Duration::from_millis(50));
    assert!(out_of_reach_for(Duration::ZERO).iter().all(|(id, _)| id.starts_with("asetek:")));
}

/// After a reopen the quiet second and the time without answers aren't reset before the
/// identity answers (fix point 8): a silent cooler gets one identity try per exchange
/// due, a quiet second apart, never a wait of seconds in one setting, and is closed as
/// not answering once nothing answered for the limit.
#[test]
fn a_silent_cooler_opened_again_is_closed_and_holds_nothing_up() {
    let timing = Timing { quiet: Duration::from_millis(100), silent: Duration::from_millis(400), ..TEST };
    let mock = Mock::golden(H150I_PRO);
    let mut c = open_with(&mock, H150I_PRO, timing);
    c.set_fan("pump", FanSet::Duty(70.0)).unwrap();
    // A call given up, or iCUE ran: the next exchange opens it afresh.
    c.reopen = true;
    mock.answer(|_| None);
    mock.clear();
    let start = Instant::now();
    let why = loop {
        assert!(start.elapsed() < Duration::from_secs(3), "never closed");
        let t = Instant::now();
        let r = c.set_fan("pump", FanSet::Duty(80.0));
        assert!(t.elapsed() < Duration::from_millis(90), "one try, no waits: {:?}", t.elapsed());
        match r {
            Err(DeviceError::NotAnswering(why)) => break why,
            Err(_) => std::thread::sleep(Duration::from_millis(30)),
            Ok(()) => panic!("set"),
        }
    };
    assert!(why.contains("stopped answering"), "{why}");
    let writes = mock.writes();
    assert!(writes.iter().all(|w| *w == hex("AA")), "{writes:02X?}");
    assert!((2..=6).contains(&writes.len()), "one try a quiet second: {}", writes.len());
}

/// A reopen gets its identity tries before the verdict (fix point 9): an answer of the
/// wrong form first (one meant for another program, or one that came late) is tried
/// again after the quiet second; three in a row leave the cooler alone.
#[test]
fn an_odd_first_answer_after_opening_again_isnt_the_verdict() {
    let mock = Mock::golden(H150I_PRO);
    let mut c = open(&mock, H150I_PRO);
    c.reopen = true;
    let mut firmware_reads = 0;
    mock.answer(move |m| {
        if m == [0xAA] {
            firmware_reads += 1;
            if firmware_reads == 1 {
                return Some(hex("AA 00 00 01"));
            }
        }
        g6_answer(m)
    });
    mock.clear();
    assert!(c.set_fan("pump", FanSet::Duty(60.0)).is_err());
    assert_eq!(c.closed, None);
    c.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    assert_eq!(mock.writes(), [hex("AA"), hex("AA"), hex("30 3C")]);
    // Three in a row: left alone.
    c.reopen = true;
    mock.answer(|_| Some(hex("AA 00 00 01")));
    for _ in 0..2 {
        assert!(c.set_fan("pump", FanSet::Duty(70.0)).is_err());
        assert_eq!(c.closed, None);
    }
    assert!(c.set_fan("pump", FanSet::Duty(70.0)).is_err());
    assert!(c.warning().unwrap().contains("answered as none of these coolers would"));
}

/// Which of Corsair's programs runs is looked up once a second at most (fix point 9),
/// not at every exchange.
#[test]
fn the_programs_are_looked_up_once_a_second_at_most() {
    let looks = Arc::new(Mutex::new(0));
    let counted = Arc::clone(&looks);
    let running: Running = Box::new(move || {
        *counted.lock().unwrap() += 1;
        MakersApp::NoneRuns
    });
    let timing = Timing { programs: Duration::from_secs(3600), ..TEST };
    let mock = Mock::golden(H150I_PRO);
    let mut c = connect(mock.clone(), gate(H150I_PRO), "3-1", Guard::none(), timing, Opening::Service, running).unwrap();
    for _ in 0..5 {
        c.polled = None;
        c.keepalive().unwrap();
        c.set_fan("pump", FanSet::Duty(60.0)).unwrap();
        c.write_frame(&[Rgb::new(1, 2, 3)]).unwrap();
    }
    assert_eq!(*looks.lock().unwrap(), 2, "the opening's, then one");
}
