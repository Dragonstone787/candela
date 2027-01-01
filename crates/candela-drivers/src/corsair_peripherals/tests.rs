//! The driver against its description, on `MockIo` only: the golden packets of
//! section 13 byte for byte, the sequences of section 7, the allow-list against
//! section 11, the ids section 2.10 keeps closed, the choices of section 7.1 and
//! the key maps of section 9.

use super::gate::{Gate, LIGHTING, PROPERTIES};
use super::keys::{NEWER_BASE_SLOTS, Region};
use super::models::{CLOSED, Kind, Lights, Link, MODELS, Model, NEVER, Older};
use super::newer::{Framing, NewerDevice};
use super::older::OlderDevice;
use super::void::VoidDevice;
use super::*;
use crate::hid_util::{MockIo, ReplayIo, TraceDir, TraceStep};
use candela_core::Device;
use candela_core::Rgb;
use candela_core::device::Battery;
use candela_core::sleep::SleepShow;
use serde_json::json;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const A: Rgb = Rgb::new(0x80, 0x10, 0x40);
const B: Rgb = Rgb::new(0x00, 0x60, 0x20);

const S64: Framing = Framing {
    report_id: 0x00,
    len: 64,
};

pub(super) fn model(pid: u16) -> &'static Model {
    models::find(pid).unwrap_or_else(|| panic!("no model {pid:04x}"))
}

pub(super) fn meta() -> Meta {
    Meta {
        id: "corsair_peripherals:test".into(),
        location: "test".into(),
        serial: None,
    }
}

/// A clock the test moves by hand.
pub(super) fn test_clock() -> (Clock, Arc<Mutex<Instant>>) {
    let t = Arc::new(Mutex::new(Instant::now()));
    (Clock(Some(t.clone())), t)
}

pub(super) fn advance(t: &Arc<Mutex<Instant>>, d: Duration) {
    *t.lock().unwrap() += d;
}

/// A 64-byte message as hidapi takes it: 00, then `head`, padded with zeros.
pub(super) fn msg64(head: &[u8]) -> Vec<u8> {
    let mut m = vec![0u8; 65];
    m[1..1 + head.len()].copy_from_slice(head);
    m
}

/// A 64-byte input report starting with `head`.
fn reply64(head: &[u8]) -> Vec<u8> {
    let mut m = vec![0u8; 64];
    m[..head.len()].copy_from_slice(head);
    m
}

/// Report 02 with `head` after the id, 64 bytes in all (3.4), as sent and as
/// read.
pub(super) fn nh(head: &[u8]) -> Vec<u8> {
    let mut m = vec![0u8; 64];
    m[0] = 0x02;
    m[1..1 + head.len()].copy_from_slice(head);
    m
}

/// Where the LED called `name` is in the device's frame.
fn led(dev: &dyn Device, name: &str) -> usize {
    dev.zones()
        .iter()
        .flat_map(|z| z.led_names.iter())
        .position(|n| n == name)
        .unwrap_or_else(|| panic!("no LED {name}"))
}

/// G1's reply, captured from a K70 LUX RGB (`1b33`), US layout.
fn g1_reply() -> Vec<u8> {
    reply64(&[
        0x0E, 0x01, 0x00, 0x00, 0x01, 0x01, 0x00, 0x01, 0x05, 0x02, 0x14, 0x00, 0x1C, 0x1B, 0x33,
        0x1B, //
        0x01, 0x01, 0x01, 0x06, 0xC0, 0xFF, 0x40, 0x00, 0x03, 0x00, 0x00, 0x00, 0x02, 0x44, 0x00,
        0x02,
    ])
}

/// G1's reply as a device of `kind` (byte 20) with layout `layout` (byte 23).
fn identity(kind: u8, layout: u8) -> Vec<u8> {
    let mut r = g1_reply();
    r[20] = kind;
    r[23] = layout;
    r
}

type Connected<D> = (D, MockIo, Vec<String>);

/// An older-protocol device on a mock that answers with `replies`.
fn try_older(pid: u16, io: &MockIo) -> Result<(OlderDevice<MockIo>, Vec<String>), String> {
    let m = model(pid);
    let (variant, lights) = match m.link {
        Link::Older { variant, .. } => (variant, m.lights),
        Link::Either {
            older,
            older_lights,
        } => (older, older_lights),
        _ => panic!("{} isn't on the older protocol", m.name),
    };
    OlderDevice::connect(
        io.clone(),
        m,
        variant,
        lights,
        meta(),
        Timing::ZERO,
        Clock::default(),
    )
}

fn older_device(pid: u16, replies: &[Vec<u8>]) -> Connected<OlderDevice<MockIo>> {
    let io = MockIo::new();
    for r in replies {
        io.push_reply(r.clone());
    }
    let (dev, notes) = try_older(pid, &io).unwrap();
    (dev, io, notes)
}

/// A [`MockIo`] whose queued replies come only while a newer request waits for its
/// answer: what the driver drops before a request is none of them.
struct Answers {
    io: MockIo,
    /// The first two bytes of the request without its answer yet.
    asked: Option<[u8; 2]>,
}

impl HidIo for Answers {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        self.asked = Some([data[1], data[2]]);
        self.io.write(data)
    }

    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        let asked = self.asked.ok_or(DeviceError::Timeout)?;
        let n = self.io.read_timeout(buf, timeout_ms);
        let notification = asked[1] == 0x01 && matches!(buf[2], 0x10 | 0x36);
        if n.is_err() || (buf[..2] == asked && !notification) {
            self.asked = None;
        }
        n
    }

    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        self.io.send_feature_report(data)
    }

    fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        self.io.get_feature_report(buf)
    }
}

type NewerConnected = (
    NewerDevice<Answers>,
    MockIo,
    Vec<String>,
    Arc<Mutex<Instant>>,
);

fn try_newer(pid: u16, framing: Framing, replies: &[Vec<u8>]) -> Result<NewerConnected, String> {
    let m = model(pid);
    let io = MockIo::new();
    for r in replies {
        io.push_reply(r.clone());
    }
    let (clock, t) = test_clock();
    let (dev, notes) = NewerDevice::connect(
        Answers {
            io: io.clone(),
            asked: None,
        },
        framing,
        m,
        m.lights,
        meta(),
        Timing::ZERO,
        clock,
    )?;
    Ok((dev, io, notes, t))
}

fn newer_device(pid: u16, framing: Framing, replies: &[Vec<u8>]) -> NewerConnected {
    try_newer(pid, framing, replies).unwrap()
}

/// Queues `replies`, runs `f`, and returns what was written meanwhile.
pub(super) fn exchange(io: &MockIo, replies: &[Vec<u8>], f: impl FnOnce()) -> Vec<Vec<u8>> {
    io.clear();
    for r in replies {
        io.push_reply(r.clone());
    }
    f();
    io.writes()
}

// ---- 13.1 Older protocol ----

#[test]
fn g1_identify() {
    assert_eq!(older::read_request(0x01), msg64(&[0x0E, 0x01]));
    let reply: [u8; 64] = g1_reply().try_into().unwrap();
    let id = older::Identity::parse(&reply).unwrap();
    assert_eq!(id.firmware, 0x0205);
    assert_eq!(id.version(), "2.05");
    assert_eq!(id.kind, 0xC0);
    assert_eq!(id.layout, 0x00);
    // The bootloader (4.2): byte 1 00, or firmware 0.
    let mut boot = reply;
    boot[1] = 0x00;
    assert!(older::Identity::parse(&boot).is_err());
    let mut boot = reply;
    boot[8] = 0;
    boot[9] = 0;
    assert!(older::Identity::parse(&boot).is_err());
}

#[test]
fn g2_g3_g4_control_messages() {
    assert_eq!(
        older::host_control(0x03),
        msg64(&[0x07, 0x05, 0x02, 0x00, 0x03])
    );
    assert_eq!(older::special_keys(), msg64(&[0x07, 0x04, 0x02]));
    assert_eq!(older::hand_back(), msg64(&[0x07, 0x04, 0x01]));
}

#[test]
fn g5_full_colour_frame_of_a_k70_lux_rgb() {
    let (mut dev, io, notes) = older_device(0x1B33, &[g1_reply()]);
    assert!(notes.is_empty());
    assert_eq!(io.writes(), vec![msg64(&[0x0E, 0x01])]);
    assert_eq!(dev.info().firmware.as_deref(), Some("2.05"));
    assert_eq!(dev.info().name, "K70 LUX RGB");
    // 7.2: no +S, so only host control.
    assert_eq!(
        exchange(&io, &[], || dev.start().unwrap()),
        vec![msg64(&[0x07, 0x05, 0x02, 0x00, 0x03])]
    );
    let mut frame = vec![Rgb::BLACK; dev.total_leds()];
    frame[led(&dev, "Esc")] = A;
    let written = exchange(&io, &[], || dev.write_frame(&frame).unwrap());
    assert_eq!(
        written,
        vec![
            msg64(&[0x7F, 0x01, 0x3C, 0x00, 0x80]),
            msg64(&[0x7F, 0x02, 0x3C, 0x00]),
            msg64(&[0x7F, 0x03, 0x30, 0x00]),
            msg64(&[0x07, 0x28, 0x01, 0x03, 0x01]),
            msg64(&[0x7F, 0x01, 0x3C, 0x00, 0x10]),
            msg64(&[0x7F, 0x02, 0x3C, 0x00]),
            msg64(&[0x7F, 0x03, 0x30, 0x00]),
            msg64(&[0x07, 0x28, 0x02, 0x03, 0x01]),
            msg64(&[0x7F, 0x01, 0x3C, 0x00, 0x40]),
            msg64(&[0x7F, 0x02, 0x3C, 0x00]),
            msg64(&[0x7F, 0x03, 0x30, 0x00]),
            msg64(&[0x07, 0x28, 0x03, 0x03, 0x02]),
        ]
    );
    // 7.3: nothing when no colour changed, no keepalive.
    assert!(exchange(&io, &[], || dev.write_frame(&frame).unwrap()).is_empty());
    assert!(exchange(&io, &[], || dev.keepalive().unwrap()).is_empty());
    // 7.4: a keyboard is handed back twice.
    assert_eq!(
        exchange(&io, &[], || dev.stop().unwrap()),
        vec![older::hand_back(), older::hand_back()]
    );
}

#[test]
fn g6_nine_bit_frame_of_a_k70_rgb() {
    let (mut dev, io, _) = older_device(0x1B13, &[g1_reply()]);
    dev.start().unwrap();
    let mut frame = vec![Rgb::BLACK; dev.total_leds()];
    frame[led(&dev, "Esc")] = Rgb::new(0xE0, 0x00, 0x00);
    let written = exchange(&io, &[], || dev.write_frame(&frame).unwrap());
    let mut p1 = msg64(&[0x7F, 0x01, 0x3C, 0x00, 0x70]);
    p1[6..65].fill(0x77);
    let mut p2 = msg64(&[0x7F, 0x02, 0x3C, 0x00]);
    p2[5..65].fill(0x77);
    let mut p3 = msg64(&[0x7F, 0x03, 0x3C, 0x00]);
    p3[5..65].fill(0x77);
    let mut p4 = msg64(&[0x7F, 0x04, 0x24, 0x00]);
    p4[5..41].fill(0x77);
    assert_eq!(
        written,
        vec![p1, p2, p3, p4, msg64(&[0x07, 0x27, 0x00, 0x00, 0xD8])]
    );
}

#[test]
fn single_colour_boards_get_the_red_plane_only() {
    let (mut dev, io, _) = older_device(0x1B36, &[g1_reply()]);
    dev.start().unwrap();
    let mut frame = vec![Rgb::BLACK; dev.total_leds()];
    // The brightest channel is the level.
    frame[led(&dev, "Esc")] = Rgb::new(0x10, 0x90, 0x20);
    let written = exchange(&io, &[], || dev.write_frame(&frame).unwrap());
    assert_eq!(
        written,
        vec![
            msg64(&[0x7F, 0x01, 0x3C, 0x00, 0x90]),
            msg64(&[0x7F, 0x02, 0x3C, 0x00]),
            msg64(&[0x7F, 0x03, 0x30, 0x00]),
            msg64(&[0x07, 0x28, 0x01, 0x03, 0x01]),
        ]
    );
}

#[test]
fn g7_k55_rgb_zones() {
    let (mut dev, io, notes) = older_device(0x1B3D, &[g1_reply()]);
    // +S: the special keys stop working while Candela drives it (7.2).
    assert_eq!(notes.len(), 1);
    assert!(notes[0].contains(NOTE_SPECIAL_KEYS));
    assert_eq!(exchange(&io, &[], || dev.start().unwrap()), routed_start());
    let frame = [
        Rgb::new(0x80, 0x00, 0x00),
        Rgb::new(0x00, 0x80, 0x00),
        Rgb::new(0x00, 0x00, 0x80),
    ];
    assert_eq!(
        exchange(&io, &[], || dev.write_frame(&frame).unwrap()),
        vec![msg64(&[
            0x07, 0x25, 0x00, 0x00, 0x80, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x00, 0x80
        ])]
    );
}

#[test]
fn g8_glaive_rgb_mouse_zones() {
    let (mut dev, io, notes) = older_device(0x1B34, &[identity(0xC1, 0x46)]);
    assert_eq!(notes.len(), 1);
    assert!(notes[0].ends_with(NOTE_MOUSE_BUTTONS));
    // The Scimitars have twelve more, which may stop too (corsair-keyboard-keys.md
    // question 16).
    for pid in [0x1B1E, 0x1B3E, 0x1B8B] {
        let (_, _, notes) = older_device(pid, &[identity(0xC1, 0x46)]);
        assert!(notes[0].contains(NOTE_MOUSE_BUTTONS) && notes[0].ends_with(NOTE_SIDE_BUTTONS));
    }
    assert_eq!(
        exchange(&io, &[], || dev.start().unwrap()),
        vec![older::special_keys(), older::host_control(0x01)]
    );
    assert_eq!(dev.zones()[0].led_names, ["Front", "Logo", "Side"]);
    let frame = [
        Rgb::new(0x80, 0x00, 0x00),
        Rgb::new(0x00, 0x80, 0x00),
        Rgb::new(0x00, 0x00, 0x80),
    ];
    assert_eq!(
        exchange(&io, &[], || dev.write_frame(&frame).unwrap()),
        vec![msg64(&[
            0x07, 0x22, 0x03, 0x01, 0x01, 0x80, 0x00, 0x00, 0x02, 0x00, 0x80, 0x00, 0x06, 0x00,
            0x00, 0x80
        ])]
    );
    // Mice are handed back once (7.4).
    assert_eq!(
        exchange(&io, &[], || dev.stop().unwrap()),
        vec![older::hand_back()]
    );
}

#[test]
fn other_mice_get_all_six_zones() {
    let (mut dev, io, _) = older_device(0x1B5A, &[identity(0xC1, 0x00)]);
    dev.start().unwrap();
    assert_eq!(dev.zones()[0].led_names, ["Logo", "DPI indicator", "Wheel"]);
    let written = exchange(&io, &[], || dev.write_frame(&[A, B, A]).unwrap());
    let mut head = vec![0x07, 0x22, 0x06, 0x01];
    for (zone, c) in [
        (1, Rgb::BLACK),
        (2, A),
        (3, B),
        (4, A),
        (5, Rgb::BLACK),
        (6, Rgb::BLACK),
    ] {
        head.extend([zone, c.r, c.g, c.b]);
    }
    assert_eq!(written, vec![msg64(&head)]);
}

#[test]
fn g9_mm800_polaris() {
    let (mut dev, io, notes) = older_device(0x1B3B, &[identity(0xC2, 0x00)]);
    assert!(notes.is_empty());
    assert_eq!(
        exchange(&io, &[], || dev.start().unwrap()),
        vec![older::special_keys(), older::host_control(0x04)]
    );
    let frame = vec![Rgb::new(0x10, 0x20, 0x30); 15];
    let mut head = vec![0x07, 0x22, 0x0F, 0x00];
    for _ in 0..15 {
        head.extend([0x10, 0x20, 0x30]);
    }
    assert_eq!(head.len(), 49);
    assert_eq!(
        exchange(&io, &[], || dev.write_frame(&frame).unwrap()),
        vec![msg64(&head)]
    );
    assert_eq!(
        exchange(&io, &[], || dev.stop().unwrap()),
        vec![older::hand_back()]
    );
}

#[test]
fn st100_stand() {
    let (mut dev, io, _) = older_device(0x0A34, &[identity(0xC2, 0x00)]);
    assert_eq!(dev.info().kind, candela_core::DeviceKind::Other);
    assert_eq!(dev.zones()[0].led_names[4], "Logo");
    assert_eq!(
        exchange(&io, &[], || dev.start().unwrap()),
        vec![older::special_keys(), older::host_control(0x03)]
    );
    let frame = vec![A; 9];
    let mut head = vec![0x07, 0x22, 0x09, 0x00];
    for _ in 0..9 {
        head.extend([A.r, A.g, A.b]);
    }
    assert_eq!(
        exchange(&io, &[], || dev.write_frame(&frame).unwrap()),
        vec![msg64(&head)]
    );
}

#[test]
fn g10_older_wireless_battery() {
    let (mut dev, io, notes) = older_device(
        0x1B35,
        &[
            identity(0xC1, 0x00),
            reply64(&[0x0E, 0x50, 0x00, 0x00, 0x03, 0x01]),
        ],
    );
    assert!(notes.is_empty());
    assert_eq!(
        io.writes(),
        vec![msg64(&[0x0E, 0x01]), msg64(&[0x0E, 0x50])]
    );
    assert_eq!(
        dev.battery(),
        Some(Battery {
            percent: 75,
            charging: false
        })
    );
    // Battery only: no lighting messages, nothing to hand back (2.4, 7.5).
    assert_eq!(dev.total_leds(), 0);
    let written = exchange(&io, &[], || {
        dev.start().unwrap();
        dev.write_frame(&[]).unwrap();
        dev.stop().unwrap();
    });
    assert!(written.is_empty());
    // Read again on request.
    let written = exchange(
        &io,
        &[reply64(&[0x0E, 0x50, 0x00, 0x00, 0x04, 0x02])],
        || dev.refresh().unwrap(),
    );
    assert_eq!(written, vec![msg64(&[0x0E, 0x50])]);
    assert_eq!(
        dev.battery(),
        Some(Battery {
            percent: 100,
            charging: true
        })
    );
}

#[test]
fn older_battery_levels_are_five_steps() {
    let reply = |level: u8, state: u8| -> [u8; 64] {
        reply64(&[0x0E, 0x50, 0, 0, level, state])
            .try_into()
            .unwrap()
    };
    let percents: Vec<u8> = (0..=4)
        .map(|l| older::parse_battery(&reply(l, 1)).unwrap().percent)
        .collect();
    assert_eq!(percents, [0, 25, 50, 75, 100]);
    assert!(older::parse_battery(&reply(2, 2)).unwrap().charging);
    assert!(!older::parse_battery(&reply(2, 3)).unwrap().charging);
    assert_eq!(older::parse_battery(&reply(5, 1)), None);
}

#[test]
fn older_reads_skip_key_events() {
    let (_, io, _) = older_device(
        0x1B33,
        &[
            reply64(&[0x01, 0x00, 0x04]),
            reply64(&[0x02, 0x01]),
            reply64(&[0x03, 0x00, 0x01]),
            g1_reply(),
        ],
    );
    assert_eq!(io.writes(), vec![msg64(&[0x0E, 0x01])]);
}

#[test]
fn older_reads_fall_back_to_feature_reports() {
    let mut feature = vec![0x00];
    feature.extend(g1_reply());
    // No input report: the reply to a get-feature request (3.1).
    let io = MockIo::new();
    io.push_feature_reply(feature.clone());
    try_older(0x1B33, &io).unwrap();
    assert_eq!(io.writes(), vec![msg64(&[0x0E, 0x01])]);
    assert!(io.features().is_empty());
    // Not that either: the read goes out as a feature report (OR's route).
    let io = MockIo::new();
    io.push_feature_reply(vec![0x00; 65]);
    io.push_feature_reply(feature);
    try_older(0x1B33, &io).unwrap();
    assert_eq!(io.writes(), vec![msg64(&[0x0E, 0x01])]);
    assert_eq!(io.features(), vec![msg64(&[0x0E, 0x01])]);
}

#[test]
fn older_devices_are_left_alone_in_their_bootloader_or_as_another_kind() {
    let io = MockIo::new();
    let mut boot = g1_reply();
    boot[8] = 0;
    boot[9] = 0;
    io.push_reply(boot);
    assert!(try_older(0x1B33, &io).is_err());
    // A keyboard's id that says it is a mouse.
    let io = MockIo::new();
    io.push_reply(identity(0xC1, 0x00));
    assert!(try_older(0x1B33, &io).is_err());
    // No answer at all.
    assert!(try_older(0x1B33, &MockIo::new()).is_err());
}

#[test]
fn older_keyboards_follow_the_layout_byte() {
    let (dev, _, _) = older_device(0x1B33, &[identity(0xC0, 0x01)]);
    let names = &dev.zones()[0].led_names;
    assert!(names.iter().any(|n| n == "#"));
    assert!(names.iter().any(|n| n == "\\ (ISO)"));
    assert!(!names.iter().any(|n| n == "\\"));
    let (dev, _, _) = older_device(0x1B33, &[identity(0xC0, 0x03)]);
    let names = &dev.zones()[0].led_names;
    assert!(names.iter().any(|n| n == "Yen"));
    assert!(!names.iter().any(|n| n == "\\ (ISO)"));
}

/// The key routing list, K20 of corsair-keyboard-keys.md 13.4, as it stands there: the
/// first four bytes of each message, then the pairs.
fn k20() -> [Vec<u8>; 5] {
    let list = "
        07 40 1E 00
        0080 0180 0280 0380 0480 0580 0680 0780 0880 0980
        0A80 0B80 0C80 0D80 0E80 0F80 1080 1180 1280 1380
        1480 1580 1680 1780 1880 1980 1A80 1B80 1C80 1D80

        07 40 1E 00
        1E80 1F80 2080 2180 2280 2380 2480 2580 2680 2780
        2880 2980 2A80 2B80 2C80 2D80 2E80 2F80 3080 3180
        3280 3380 3480 3580 3680 3780 3880 3980 3A80 3B80

        07 40 1E 00
        3C80 3D80 3E80 3F80 4080 4180 4280 4380 4480 4580
        4880 4980 4A80 4B80 4C80 4D80 4E80 4F80 5080 5180
        5280 5380 5480 5580 5680 5780 5880 5980 5A80 5B80

        07 40 1E 00
        5C80 5D80 5E80 5F80 6180 6280 6380 6480 6580 6680
        6780 6880 6980 6A80 6B80 6C80 6D80 6E80 6F80 7080
        7180 7280 7380 7480 7580 7680 7780 8280 8380 9080

        07 40 01 00
        9180
    ";
    let mut messages = list.trim().split("\n\n").map(|m| {
        let hex: String = m.split_whitespace().collect();
        let bytes: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        msg64(&bytes)
    });
    std::array::from_fn(|_| messages.next().unwrap())
}

/// What a +S keyboard gets at every start.
fn routed_start() -> Vec<Vec<u8>> {
    let mut out = vec![older::special_keys()];
    out.extend(k20());
    out.push(older::host_control(0x03));
    out
}

#[test]
fn k20_the_routing_list_is_the_papers_byte_for_byte() {
    let ours: Vec<Vec<u8>> = gate::ROUTING.iter().map(|m| older::message(m)).collect();
    assert_eq!(ours, k20());
    // The rules of 7.3: every key that types or controls sound once, all of them to the
    // computer, each message with its true number of pairs, 30 at most.
    let mut keys = Vec::new();
    for m in &ours {
        let pairs = usize::from(m[3]);
        assert!((1..=30).contains(&pairs));
        for pair in m[5..].chunks(2).take(pairs) {
            assert_eq!(pair[1], 0x80);
            keys.push(pair[0]);
        }
        assert!(m[5 + 2 * pairs..].iter().all(|&b| b == 0));
    }
    assert_eq!(keys.len(), 121);
    assert!(keys.is_sorted_by(|a, b| a < b), "a key is named twice");
    // Left out: only keys that do nothing but report themselves (4.3).
    let left_out: Vec<u8> = (0..=146).filter(|n| !keys.contains(n)).collect();
    let mut own: Vec<u8> = vec![70, 71, 96];
    own.extend((120..=129).chain(132..=143));
    // Fn.
    own.push(146);
    assert_eq!(left_out, own);
}

#[test]
fn plus_s_keyboards_get_the_routing_list_at_every_start() {
    // Every +S keyboard, whatever its lighting: without the list no key reaches the
    // computer (corsair-keyboard-keys.md 7.3).
    let special: Vec<&Model> = MODELS
        .iter()
        .filter(|m| m.special && m.kind == Kind::Keyboard)
        .collect();
    assert_eq!(special.len(), 8);
    for m in special {
        let (mut dev, io, notes) = older_device(m.pid, &[g1_reply()]);
        assert_eq!(notes.len(), 1, "{}", m.name);
        // At the first start, after a sleep (stopped, started) and after a look for the
        // sleep that handed it back.
        for _ in 0..2 {
            let written = exchange(&io, &[], || dev.start().unwrap());
            assert_eq!(written, routed_start(), "{}", m.name);
            let written = exchange(&io, &[], || dev.stop().unwrap());
            assert_eq!(written, vec![older::hand_back(), older::hand_back()]);
        }
    }
    assert_eq!(Timing::REAL.settle, Duration::from_millis(30));
    assert_eq!(Timing::REAL.setup, Duration::from_millis(10));
}

/// A device whose `n`th write from now fails, once.
#[derive(Clone, Default)]
struct FailingIo {
    io: MockIo,
    fails_in: Arc<Mutex<Option<usize>>>,
}

impl HidIo for FailingIo {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        let mut left = self.fails_in.lock().unwrap();
        *left = match *left {
            Some(0) => {
                *left = None;
                return Err(DeviceError::Timeout);
            }
            other => other.map(|n| n - 1),
        };
        drop(left);
        self.io.write(data)
    }

    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        self.io.read_timeout(buf, timeout_ms)
    }

    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        self.io.send_feature_report(data)
    }

    fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        self.io.get_feature_report(buf)
    }
}

#[test]
fn a_start_that_breaks_off_in_the_list_is_handed_back() {
    let start = routed_start();
    for sent in 0..start.len() {
        let io = FailingIo::default();
        io.io.push_reply(g1_reply());
        let m = model(0x1B2D);
        let (mut dev, _) = OlderDevice::connect(
            io.clone(),
            m,
            Older::Full,
            m.lights,
            meta(),
            Timing::ZERO,
            Clock::default(),
        )
        .unwrap();
        *io.fails_in.lock().unwrap() = Some(sent);
        let written = exchange(&io.io, &[], || assert!(dev.start().is_err()));
        assert_eq!(written, start[..sent]);
        // What the service does after a failed start: the keys type again.
        assert_eq!(
            exchange(&io.io, &[], || dev.stop().unwrap()),
            vec![older::hand_back(), older::hand_back()]
        );
        // The next start is a whole one.
        assert_eq!(exchange(&io.io, &[], || dev.start().unwrap()), start);
    }
}

#[test]
fn older_sleep_offers_its_own_lighting_and_hands_back_for_it() {
    let (mut dev, io, _) = older_device(0x1B33, &[g1_reply()]);
    let sleep = dev.sleep_lighting();
    assert!(sleep.off_and_dim);
    assert!(sleep.effect("own").is_some());
    dev.start().unwrap();
    let written = exchange(&io, &[], || {
        dev.show_sleep(&SleepShow::Effect("own")).unwrap()
    });
    assert_eq!(written, vec![older::hand_back(), older::hand_back()]);
}

// ---- 13.2 Newer protocol ----

/// The replies a device on its cable gives at open: mode 01, set 02, firmware
/// 5.16.42 (G12), and set 01 again.
fn cable_open_replies() -> Vec<Vec<u8>> {
    vec![
        reply64(&[0x08, 0x02, 0x00, 0x01]),
        reply64(&[0x08, 0x01, 0x00]),
        reply64(&[0x08, 0x02, 0x00, 0x05, 0x10, 0x2A, 0x00]),
        reply64(&[0x08, 0x01, 0x00]),
    ]
}

#[test]
fn g11_to_g18_a_mouse_on_its_cable() {
    let (mut dev, io, notes, t) = newer_device(0x1B70, S64, &cable_open_replies());
    assert!(notes.is_empty());
    // 7.1 step 4: software mode for the reads, then back.
    assert_eq!(
        io.writes(),
        vec![
            msg64(&[0x08, 0x02, 0x03, 0x00]),
            msg64(&[0x08, 0x01, 0x03, 0x00, 0x02]),
            msg64(&[0x08, 0x02, 0x13, 0x00]),
            msg64(&[0x08, 0x01, 0x03, 0x00, 0x01]),
        ]
    );
    assert_eq!(dev.info().firmware.as_deref(), Some("5.16.42"));
    assert_eq!(dev.info().name, "M55 RGB PRO");
    assert_eq!(dev.zones()[0].led_names, ["Middle button", "Logo"]);
    // G11, G14.
    let written = exchange(
        &io,
        &[reply64(&[0x08, 0x01, 0x00]), reply64(&[0x08, 0x0D, 0x00])],
        || dev.start().unwrap(),
    );
    assert_eq!(
        written,
        vec![
            msg64(&[0x08, 0x01, 0x03, 0x00, 0x02]),
            msg64(&[0x08, 0x0D, 0x00, 0x01, 0x00]),
        ]
    );
    // G15.
    let written = exchange(&io, &[reply64(&[0x08, 0x06, 0x00])], || {
        dev.write_frame(&[A, B]).unwrap()
    });
    assert_eq!(
        written,
        vec![msg64(&[
            0x08, 0x06, 0x00, 0x06, 0x00, 0x00, 0x00, 0x80, 0x00, 0x10, 0x60, 0x40, 0x20
        ])]
    );
    assert!(exchange(&io, &[], || dev.write_frame(&[A, B]).unwrap()).is_empty());
    // G17: once nothing went out for 20 s (7.7 step 5).
    advance(&t, Duration::from_secs(19));
    assert!(exchange(&io, &[], || dev.keepalive().unwrap()).is_empty());
    advance(&t, Duration::from_secs(1));
    let written = exchange(&io, &[reply64(&[0x08, 0x12, 0x00])], || {
        dev.keepalive().unwrap()
    });
    assert_eq!(written, vec![msg64(&[0x08, 0x12])]);
    // Also when the service writes the same frame again.
    advance(&t, Duration::from_secs(20));
    let written = exchange(&io, &[reply64(&[0x08, 0x12, 0x00])], || {
        dev.write_frame(&[A, B]).unwrap()
    });
    assert_eq!(written, vec![msg64(&[0x08, 0x12])]);
    // G18.
    let written = exchange(
        &io,
        &[reply64(&[0x08, 0x05, 0x00]), reply64(&[0x08, 0x01, 0x00])],
        || dev.stop().unwrap(),
    );
    assert_eq!(
        written,
        vec![
            msg64(&[0x08, 0x05, 0x01, 0x00]),
            msg64(&[0x08, 0x01, 0x03, 0x00, 0x01]),
        ]
    );
    // No keepalive once handed back.
    advance(&t, Duration::from_secs(60));
    assert!(exchange(&io, &[], || dev.keepalive().unwrap()).is_empty());
}

#[test]
fn g12_g13_firmware_and_layout_values() {
    assert_eq!(
        newer::version(u32::from_le_bytes([0x05, 0x10, 0x2A, 0x00])),
        "5.16.42"
    );
    assert_eq!(Region::newer(2), Some(Region::Iso));
    assert_eq!(Region::newer(1), Some(Region::Ansi));
    assert_eq!(Region::newer(4), Some(Region::Jis));
    assert_eq!(Region::newer(5), Some(Region::Korean));
    assert_eq!(Region::newer(9), None);
}

#[test]
fn g13_g16_a_keyboard_on_resource_22() {
    let (mut dev, io, notes, _) = newer_device(
        0x1BFD,
        S64,
        &[
            // Already in software mode: no switch.
            reply64(&[0x08, 0x02, 0x00, 0x02]),
            reply64(&[0x08, 0x02, 0x00, 0x05, 0x10, 0x2A, 0x00]),
            // G13: ISO.
            reply64(&[0x08, 0x02, 0x00, 0x02, 0x00, 0x00, 0x00]),
        ],
    );
    assert!(notes.is_empty());
    assert_eq!(
        io.writes(),
        vec![
            msg64(&[0x08, 0x02, 0x03, 0x00]),
            msg64(&[0x08, 0x02, 0x13, 0x00]),
            msg64(&[0x08, 0x02, 0x41, 0x00]),
        ]
    );
    let names = &dev.zones()[0].led_names;
    assert!(names.iter().any(|n| n == "#"));
    assert!(names.iter().any(|n| n == "\\ (ISO)"));
    assert!(!names.iter().any(|n| n == "\\"));
    // The resource section 2 names: 22.
    let written = exchange(
        &io,
        &[reply64(&[0x08, 0x01, 0x00]), reply64(&[0x08, 0x0D, 0x00])],
        || dev.start().unwrap(),
    );
    assert_eq!(written[1], msg64(&[0x08, 0x0D, 0x00, 0x22, 0x00]));
    let mut frame = vec![Rgb::BLACK; dev.total_leds()];
    frame[led(&dev, "Esc")] = A;
    let mut replies = vec![reply64(&[0x08, 0x06, 0x00])];
    replies.extend(std::iter::repeat_n(reply64(&[0x08, 0x07, 0x00]), 6));
    let written = exchange(&io, &replies, || dev.write_frame(&frame).unwrap());
    let more = msg64(&[0x08, 0x07, 0x00]);
    assert_eq!(
        written,
        vec![
            msg64(&[0x08, 0x06, 0x00, 0x73, 0x01, 0x00, 0x00, 0x12, 0x00]),
            more.clone(),
            msg64(&[
                0x08, 0x07, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80, 0x10, 0x40
            ]),
            more.clone(),
            more.clone(),
            more.clone(),
            more,
        ]
    );
}

#[test]
fn newer_frame_data_per_resource() {
    let index = [0, 1];
    assert_eq!(
        newer::frame_data(0x01, 2, &index, &[A, B]),
        [0x80, 0x00, 0x10, 0x60, 0x40, 0x20]
    );
    assert_eq!(
        newer::frame_data(0x22, 2, &index, &[A, B]),
        [0x12, 0x00, 0x80, 0x10, 0x40, 0x00, 0x60, 0x20]
    );
    assert_eq!(newer::frame_data(0x10, 2, &index, &[A, B]), [0x80, 0x60]);
    // Every slot, also those without a key (4.6).
    let data = newer::frame_data(0x22, 123, &[41], &[A]);
    assert_eq!(data.len(), 371);
    assert_eq!(data[125..128], [0x80, 0x10, 0x40]);
    assert_eq!(gate::frame_len(0x22, 123), Some(371));
}

#[test]
fn newer_replies_skip_key_events_and_notifications() {
    let mut replies = cable_open_replies();
    // Before the reply to the set: a key event and a notification (3.2, 7.8).
    replies.insert(1, reply64(&[0x01, 0x00, 0x04]));
    replies.insert(2, reply64(&[0x08, 0x01, 0x36, 0x00, 0x02]));
    let (dev, io, _, _) = newer_device(0x1B70, S64, &replies);
    assert_eq!(io.writes().len(), 4);
    assert_eq!(dev.info().firmware.as_deref(), Some("5.16.42"));
}

#[test]
fn newer_keyboards_that_refuse_resource_01_get_22() {
    let mut replies = cable_open_replies();
    replies.insert(3, reply64(&[0x08, 0x02, 0x00, 0x01])); // layout: ANSI
    let (mut dev, io, _, _) = newer_device(0x1BA0, S64, &replies);
    let written = exchange(
        &io,
        &[
            reply64(&[0x08, 0x01, 0x00]),
            reply64(&[0x08, 0x0D, 0x06]),
            reply64(&[0x08, 0x0D, 0x00]),
        ],
        || dev.start().unwrap(),
    );
    assert_eq!(
        written,
        vec![
            msg64(&[0x08, 0x01, 0x03, 0x00, 0x02]),
            msg64(&[0x08, 0x0D, 0x00, 0x01, 0x00]),
            msg64(&[0x08, 0x0D, 0x00, 0x22, 0x00]),
        ]
    );
}

#[test]
fn newer_handles_still_open_are_closed_and_opened_again() {
    let (mut dev, io, _, _) = newer_device(0x1B70, S64, &cable_open_replies());
    let written = exchange(
        &io,
        &[
            reply64(&[0x08, 0x01, 0x00]),
            reply64(&[0x08, 0x0D, 0x03]),
            reply64(&[0x08, 0x05, 0x00]),
            reply64(&[0x08, 0x0D, 0x00]),
        ],
        || dev.start().unwrap(),
    );
    assert_eq!(
        written,
        vec![
            msg64(&[0x08, 0x01, 0x03, 0x00, 0x02]),
            msg64(&[0x08, 0x0D, 0x00, 0x01, 0x00]),
            msg64(&[0x08, 0x05, 0x01, 0x00]),
            msg64(&[0x08, 0x0D, 0x00, 0x01, 0x00]),
        ]
    );
}

#[test]
fn newer_frames_go_on_without_a_reply_and_stop_on_a_refusal() {
    let (mut dev, io, _, t) = newer_device(0x1B70, S64, &cable_open_replies());
    exchange(
        &io,
        &[reply64(&[0x08, 0x01, 0x00]), reply64(&[0x08, 0x0D, 0x00])],
        || dev.start().unwrap(),
    );
    // No reply (8.2): logged, and the frame goes out again next time.
    assert_eq!(
        exchange(&io, &[], || dev.write_frame(&[A, B]).unwrap()).len(),
        1
    );
    assert_eq!(
        exchange(&io, &[reply64(&[0x08, 0x06, 0x00])], || dev
            .write_frame(&[A, B])
            .unwrap())
        .len(),
        1
    );
    assert!(exchange(&io, &[], || dev.write_frame(&[A, B]).unwrap()).is_empty());
    // A status other than 00 (section 5): it is taken once more, as it may have
    // restarted. Refused again, it is handed back (7.7 step 6) and gets no more
    // frames, nor pings.
    assert_eq!(dev.warning(), None);
    let written = exchange(
        &io,
        &[
            reply64(&[0x08, 0x06, 0x01]),
            reply64(&[0x08, 0x01, 0x00]),
            reply64(&[0x08, 0x0D, 0x00]),
            reply64(&[0x08, 0x06, 0x01]),
            reply64(&[0x08, 0x05, 0x00]),
            reply64(&[0x08, 0x01, 0x00]),
        ],
        || dev.write_frame(&[B, A]).unwrap(),
    );
    assert_eq!(written.len(), 6);
    assert_eq!(written[0], written[3]);
    assert_eq!(
        written[1..3],
        [
            msg64(&[0x08, 0x01, 0x03, 0x00, 0x02]),
            msg64(&[0x08, 0x0D, 0x00, 0x01, 0x00]),
        ]
    );
    assert_eq!(
        written[4..],
        [
            msg64(&[0x08, 0x05, 0x01, 0x00]),
            msg64(&[0x08, 0x01, 0x03, 0x00, 0x01]),
        ]
    );
    assert!(dev.warning().is_some_and(|w| w.contains("refused")));
    assert!(exchange(&io, &[], || dev.write_frame(&[A, A]).unwrap()).is_empty());
    advance(&t, Duration::from_secs(30));
    assert!(exchange(&io, &[], || dev.keepalive().unwrap()).is_empty());
    // Nothing is left to hand back.
    assert!(exchange(&io, &[], || dev.stop().unwrap()).is_empty());
    // The next start tries it afresh.
    let written = exchange(
        &io,
        &[reply64(&[0x08, 0x01, 0x00]), reply64(&[0x08, 0x0D, 0x00])],
        || dev.start().unwrap(),
    );
    assert_eq!(written.len(), 2);
    assert_eq!(dev.warning(), None);
}

/// A device that lost its mode and handle for a moment is lit again at once.
#[test]
fn a_frame_refused_once_goes_out_again_after_taking_the_device_again() {
    let (mut dev, io, _, _) = newer_device(0x1B70, S64, &cable_open_replies());
    let taken = [reply64(&[0x08, 0x01, 0x00]), reply64(&[0x08, 0x0D, 0x00])];
    exchange(&io, &taken, || dev.start().unwrap());
    let written = exchange(
        &io,
        &[
            reply64(&[0x08, 0x06, 0x05]),
            taken[0].clone(),
            taken[1].clone(),
            reply64(&[0x08, 0x06, 0x00]),
        ],
        || dev.write_frame(&[A, B]).unwrap(),
    );
    assert_eq!(written.len(), 4);
    assert_eq!(written[0], written[3]);
    assert_eq!(dev.warning(), None);
    assert!(exchange(&io, &[], || dev.write_frame(&[A, B]).unwrap()).is_empty());
}

#[test]
fn lighting_that_gets_no_answer_is_tried_again_later() {
    let (mut dev, io, _, t) = newer_device(0x1B70, S64, &cable_open_replies());
    // Silent on both resources: handed back.
    let written = exchange(&io, &[], || dev.start().unwrap());
    assert_eq!(written.len(), 4);
    assert_eq!(written[3], msg64(&[0x08, 0x01, 0x03, 0x00, 0x01]));
    assert!(exchange(&io, &[], || dev.write_frame(&[A, B]).unwrap()).is_empty());
    // 5 s later again, then after 10 s.
    advance(&t, Duration::from_secs(5));
    assert_eq!(
        exchange(&io, &[], || dev.write_frame(&[A, B]).unwrap()).len(),
        4
    );
    assert!(dev.warning().is_some_and(|w| w.contains("keeps trying")));
    advance(&t, Duration::from_secs(9));
    assert!(exchange(&io, &[], || dev.write_frame(&[A, B]).unwrap()).is_empty());
    advance(&t, Duration::from_secs(1));
    let written = exchange(
        &io,
        &[
            reply64(&[0x08, 0x01, 0x00]),
            reply64(&[0x08, 0x0D, 0x00]),
            reply64(&[0x08, 0x06, 0x00]),
        ],
        || dev.write_frame(&[A, B]).unwrap(),
    );
    assert_eq!(written.len(), 3);
    assert_eq!(written[2][1..3], [0x08, 0x06]);
    assert_eq!(dev.warning(), None);
}

/// A reply that comes late is dropped before the next request, not taken for its
/// answer.
#[test]
fn a_late_reply_is_not_the_next_requests() {
    let step = |dir, data: Vec<u8>| TraceStep::new(dir, data);
    let out = |head: &[u8]| step(TraceDir::Out, msg64(head));
    let reply = |head: &[u8]| step(TraceDir::In, reply64(head));
    let io = ReplayIo::new(vec![
        out(&[0x08, 0x02, 0x03, 0x00]),
        reply(&[0x08, 0x02, 0x00, 0x02]),
        // Late: the answer to some earlier read.
        reply(&[0x08, 0x02, 0x00, 0x01, 0x01, 0x01, 0x00]),
        out(&[0x08, 0x02, 0x13, 0x00]),
        reply(&[0x08, 0x02, 0x00, 0x05, 0x10, 0x2A, 0x00]),
    ]);
    let m = model(0x1B70);
    let (dev, _) = NewerDevice::connect(
        io.clone(),
        S64,
        m,
        m.lights,
        meta(),
        Timing::ZERO,
        test_clock().0,
    )
    .unwrap();
    io.finish().unwrap();
    assert_eq!(dev.info().firmware.as_deref(), Some("5.16.42"));
}

/// Six slots go out, the device has fewer zones (section 2.5, 2.6).
#[test]
fn spare_slots_take_the_last_zones_colour() {
    for (pid, zones) in [(0x1BA4, 5), (0x1B4C, 3), (0x2B32, 3)] {
        let lamps = Lamps::of(model(pid).lights, Region::Ansi, "x").unwrap();
        assert_eq!(lamps.zone.led_count, zones);
    }
    let mut replies = cable_open_replies();
    replies.insert(3, reply64(&[0x08, 0x02, 0x00, 0x01])); // layout: ANSI
    let (mut dev, io, _, _) = newer_device(0x1BA4, S64, &replies);
    exchange(
        &io,
        &[reply64(&[0x08, 0x01, 0x00]), reply64(&[0x08, 0x0D, 0x00])],
        || dev.start().unwrap(),
    );
    let written = exchange(&io, &[reply64(&[0x08, 0x06, 0x00])], || {
        dev.write_frame(&[A, A, A, A, B]).unwrap()
    });
    assert_eq!(written.len(), 1);
    // The length, then red, green and blue of six slots.
    assert_eq!(written[0][4..8], [18, 0, 0, 0]);
    assert_eq!(written[0][8..14], [A.r, A.r, A.r, A.r, B.r, B.r]);
    assert_eq!(written[0][20..26], [A.b, A.b, A.b, A.b, B.b, B.b]);
}

#[test]
fn newer_battery_values() {
    assert_eq!(
        newer::battery_of(850, Some(2)),
        Battery {
            percent: 85,
            charging: false
        }
    );
    assert_eq!(
        newer::battery_of(1000, Some(1)),
        Battery {
            percent: 100,
            charging: true
        }
    );
    assert_eq!(newer::battery_of(5000, None).percent, 100);
    assert_eq!(newer::battery_of(4, Some(3)).percent, 0);
}

#[test]
fn a_wireless_keyboard_on_its_cable_reads_its_battery() {
    let (dev, io, _, _) = newer_device(
        0x1B6E,
        S64,
        &[
            reply64(&[0x08, 0x02, 0x00, 0x01]),
            reply64(&[0x08, 0x01, 0x00]),
            reply64(&[0x08, 0x02, 0x00, 0x05, 0x10, 0x2A, 0x00]),
            reply64(&[0x08, 0x02, 0x00, 0x01]),
            reply64(&[0x08, 0x02, 0x00, 0x52, 0x03]),
            reply64(&[0x08, 0x02, 0x00, 0x03]),
            reply64(&[0x08, 0x01, 0x00]),
        ],
    );
    assert_eq!(
        io.writes()[3..],
        [
            msg64(&[0x08, 0x02, 0x41, 0x00]),
            msg64(&[0x08, 0x02, 0x0F, 0x00]),
            msg64(&[0x08, 0x02, 0x10, 0x00]),
            msg64(&[0x08, 0x01, 0x03, 0x00, 0x01]),
        ]
    );
    assert_eq!(
        dev.battery(),
        Some(Battery {
            percent: 85,
            charging: false
        })
    );
}

/// The replies of a Slipstream receiver with an Ironclaw RGB Wireless in slot 1
/// at open (G19, G20, G21).
fn slipstream_open_replies() -> Vec<Vec<u8>> {
    vec![
        reply64(&[0x08, 0x02, 0x00, 0x01]),
        reply64(&[0x08, 0x01, 0x00]),
        reply64(&[0x08, 0x02, 0x00, 0x02, 0x00, 0x00, 0x00]),
        reply64(&[0x09, 0x02, 0x00, 0x1C, 0x1B, 0x00, 0x00]),
        reply64(&[0x09, 0x02, 0x00, 0x4C, 0x1B, 0x00, 0x00]),
        reply64(&[0x09, 0x02, 0x00, 0x52, 0x03, 0x00, 0x00]),
        reply64(&[0x09, 0x02, 0x00, 0x02, 0x00, 0x00, 0x00]),
        reply64(&[0x08, 0x01, 0x00]),
    ]
}

#[test]
fn g19_to_g21_a_receiver_and_the_mouse_behind_it() {
    let (mut dev, io, notes, t) = newer_device(0x1BA6, S64, &slipstream_open_replies());
    assert!(notes.is_empty());
    assert_eq!(
        io.writes(),
        vec![
            msg64(&[0x08, 0x02, 0x03, 0x00]),
            msg64(&[0x08, 0x01, 0x03, 0x00, 0x02]),
            msg64(&[0x08, 0x02, 0x36, 0x00]),
            msg64(&[0x09, 0x02, 0x11, 0x00]),
            msg64(&[0x09, 0x02, 0x12, 0x00]),
            msg64(&[0x09, 0x02, 0x0F, 0x00]),
            msg64(&[0x09, 0x02, 0x10, 0x00]),
            msg64(&[0x08, 0x01, 0x03, 0x00, 0x01]),
        ]
    );
    assert_eq!(dev.info().name, "Ironclaw RGB Wireless");
    assert_eq!(dev.info().kind, candela_core::DeviceKind::Mouse);
    // Three zones; the frame's spare slots take the last one's colour.
    assert_eq!(dev.total_leds(), 3);
    assert_eq!(
        dev.battery(),
        Some(Battery {
            percent: 85,
            charging: false
        })
    );
    assert_eq!(dev.capabilities().keepalive_ms, Some(2000));
    // 7.8 steps 1 and 3.
    let ok = |p: u8, c: u8| reply64(&[p, c, 0x00]);
    let written = exchange(
        &io,
        &[ok(0x08, 0x01), ok(0x09, 0x01), ok(0x09, 0x0D)],
        || dev.start().unwrap(),
    );
    assert_eq!(
        written,
        vec![
            msg64(&[0x08, 0x01, 0x03, 0x00, 0x02]),
            msg64(&[0x09, 0x01, 0x03, 0x00, 0x02]),
            msg64(&[0x09, 0x0D, 0x00, 0x01, 0x00]),
        ]
    );
    let mut frame_msg = vec![0x09, 0x06, 0x00, 0x12, 0x00, 0x00, 0x00];
    frame_msg.extend([0x80; 6]);
    frame_msg.extend([0x10; 6]);
    frame_msg.extend([0x40; 6]);
    let frame_msg = msg64(&frame_msg);
    let written = exchange(&io, &[ok(0x09, 0x06)], || dev.write_frame(&[A; 3]).unwrap());
    assert_eq!(written, vec![frame_msg.clone()]);
    // 10 s later: the slots are read (the mouse is gone) and the receiver pinged.
    advance(&t, Duration::from_secs(10));
    let written = exchange(
        &io,
        &[reply64(&[0x08, 0x02, 0x00, 0x00]), ok(0x08, 0x12)],
        || dev.keepalive().unwrap(),
    );
    assert_eq!(
        written,
        vec![msg64(&[0x08, 0x02, 0x36, 0x00]), msg64(&[0x08, 0x12])]
    );
    assert_eq!(dev.battery(), None);
    // Nothing goes to it while it is gone.
    assert!(exchange(&io, &[], || dev.write_frame(&[B; 3]).unwrap()).is_empty());
    // It is back: started 5 s later, with its colours in full (7.8 step 6).
    advance(&t, Duration::from_secs(10));
    let written = exchange(
        &io,
        &[reply64(&[0x08, 0x02, 0x00, 0x02]), ok(0x08, 0x12)],
        || dev.keepalive().unwrap(),
    );
    assert_eq!(
        written,
        vec![msg64(&[0x08, 0x02, 0x36, 0x00]), msg64(&[0x08, 0x12])]
    );
    advance(&t, Duration::from_secs(5));
    let written = exchange(
        &io,
        &[
            reply64(&[0x09, 0x02, 0x00, 0x1C, 0x1B]),
            reply64(&[0x09, 0x02, 0x00, 0x4C, 0x1B]),
            ok(0x09, 0x01),
            ok(0x09, 0x0D),
            reply64(&[0x09, 0x02, 0x00, 0xE8, 0x03]),
            reply64(&[0x09, 0x02, 0x00, 0x01]),
            ok(0x09, 0x06),
        ],
        || dev.keepalive().unwrap(),
    );
    let mut back = vec![0x09, 0x06, 0x00, 0x12, 0x00, 0x00, 0x00];
    back.extend([0x00; 6]);
    back.extend([0x60; 6]);
    back.extend([0x20; 6]);
    assert_eq!(
        written,
        vec![
            msg64(&[0x09, 0x02, 0x11, 0x00]),
            msg64(&[0x09, 0x02, 0x12, 0x00]),
            msg64(&[0x09, 0x01, 0x03, 0x00, 0x02]),
            msg64(&[0x09, 0x0D, 0x00, 0x01, 0x00]),
            msg64(&[0x09, 0x02, 0x0F, 0x00]),
            msg64(&[0x09, 0x02, 0x10, 0x00]),
            msg64(&back),
        ]
    );
    assert_eq!(
        dev.battery(),
        Some(Battery {
            percent: 100,
            charging: true
        })
    );
    // 7.8 step 7.
    let written = exchange(
        &io,
        &[ok(0x09, 0x05), ok(0x09, 0x01), ok(0x08, 0x01)],
        || dev.stop().unwrap(),
    );
    assert_eq!(
        written,
        vec![
            msg64(&[0x09, 0x05, 0x01, 0x00]),
            msg64(&[0x09, 0x01, 0x03, 0x00, 0x01]),
            msg64(&[0x08, 0x01, 0x03, 0x00, 0x01]),
        ]
    );
}

/// A device that connects to the receiver after it was opened opens the receiver
/// again, once for its slot; one Candela didn't open at the opening never does.
#[test]
fn a_device_that_connects_late_opens_the_receiver_again_once() {
    let (mut dev, io, _, t) = newer_device(0x1BA6, S64, &slipstream_open_replies());
    let ok = |p: u8, c: u8| reply64(&[p, c, 0x00]);
    exchange(&io, &[ok(0x08, 0x01), ok(0x09, 0x01), ok(0x09, 0x0D)], || dev.start().unwrap());
    assert!(dev.lost_because().is_none());
    // 10 s later the slots are read: one more in slot 2.
    advance(&t, Duration::from_secs(10));
    let late = exchange(&io, &[reply64(&[0x08, 0x02, 0x00, 0x06])], || {
        assert!(matches!(dev.keepalive(), Err(DeviceError::Disconnected)));
    });
    assert_eq!(late, vec![msg64(&[0x08, 0x02, 0x36, 0x00])], "only the slots read");
    assert!(dev.lost_because().is_some_and(|w| w.contains("opened again")));
    assert!(dev.capabilities().notes.iter().any(|n| n.starts_with("A device in slot 2 was asleep")));

    // Opened with a device it doesn't know in slot 2: that one stays alone.
    let mut replies = slipstream_open_replies();
    replies[2] = reply64(&[0x08, 0x02, 0x00, 0x06, 0x00, 0x00, 0x00]);
    replies.splice(
        7..7,
        [reply64(&[0x0A, 0x02, 0x00, 0x34, 0x12]), reply64(&[0x0A, 0x02, 0x00, 0x78, 0x56])],
    );
    let (mut dev, io, notes, t) = newer_device(0x1BA6, S64, &replies);
    assert!(notes.iter().any(|n| n.contains("slot 2")), "{notes:?}");
    exchange(&io, &[ok(0x08, 0x01), ok(0x09, 0x01), ok(0x09, 0x0D)], || dev.start().unwrap());
    for _ in 0..3 {
        advance(&t, Duration::from_secs(10));
        exchange(&io, &[reply64(&[0x08, 0x02, 0x00, 0x06]), ok(0x08, 0x12), ok(0x09, 0x12)], || {
            dev.keepalive().unwrap();
        });
    }
    assert!(dev.lost_because().is_none(), "no loop");
}

#[test]
fn a_receiver_with_only_unknown_devices_is_left_alone() {
    let result = try_newer(
        0x1BA6,
        S64,
        &[
            reply64(&[0x08, 0x02, 0x00, 0x02]),
            reply64(&[0x08, 0x02, 0x00, 0x02]),
            reply64(&[0x09, 0x02, 0x00, 0x1C, 0x1B]),
            // The Nightsword V2, which needs the second-generation receiver.
            reply64(&[0x09, 0x02, 0x00, 0x1C, 0x2B]),
        ],
    );
    assert!(result.is_err());
    // And one that doesn't say which slots are connected.
    assert!(
        try_newer(
            0x1BA6,
            S64,
            &[
                reply64(&[0x08, 0x02, 0x00, 0x02]),
                reply64(&[0x08, 0x02, 0x05])
            ]
        )
        .is_err()
    );
}

#[test]
fn a_receiver_with_two_devices_has_a_zone_for_each() {
    let (dev, io, _, _) = newer_device(
        0x1BA6,
        S64,
        &[
            reply64(&[0x08, 0x02, 0x00, 0x02]),
            // Slots 1 and 2.
            reply64(&[0x08, 0x02, 0x00, 0x06]),
            reply64(&[0x09, 0x02, 0x00, 0x1C, 0x1B]),
            reply64(&[0x09, 0x02, 0x00, 0x4C, 0x1B]),
            reply64(&[0x09, 0x02, 0x00, 0x52, 0x03]),
            reply64(&[0x09, 0x02, 0x00, 0x02]),
            reply64(&[0x0A, 0x02, 0x00, 0x1C, 0x1B]),
            // A K57 RGB Wireless: its layout is read in software mode.
            reply64(&[0x0A, 0x02, 0x00, 0x6E, 0x1B]),
            reply64(&[0x0A, 0x02, 0x00, 0x02]),
            reply64(&[0x0A, 0x02, 0x00, 0x01]),
            reply64(&[0x0A, 0x02, 0x00, 0xF4, 0x01]),
            reply64(&[0x0A, 0x02, 0x00, 0x02]),
        ],
    );
    assert_eq!(io.writes()[8], msg64(&[0x0A, 0x02, 0x03, 0x00]));
    assert_eq!(io.writes()[9], msg64(&[0x0A, 0x02, 0x41, 0x00]));
    let zones = dev.zones();
    assert_eq!(zones.len(), 2);
    assert_eq!(zones[0].name, "Ironclaw RGB Wireless");
    assert_eq!(zones[1].name, "K57 RGB Wireless");
    assert!(zones.iter().all(|z| z.rect.is_some()));
    assert_eq!(
        dev.info().name,
        "Slipstream wireless receiver (Ironclaw RGB Wireless, K57 RGB Wireless)"
    );
    // The emptiest battery.
    assert_eq!(dev.battery().map(|b| b.percent), Some(50));
    // The keyboard's extra keys come from its slot; the mouse has none.
    let mut dev = dev;
    dev.hear_keys(Some(c"events"));
    let g1 = |slot: u8| {
        let mut r = reply64(&[slot, 0x02]);
        r[18] = 0x08;
        r
    };
    assert_eq!(super::extra_tests::told(dev.extra().unwrap(), &[g1(1), g1(2)]), "+G1 -G1");
    assert_eq!(dev.hears_keys().map(|h| h.keys().len()), Some(16));
}

#[test]
fn newer_sleep_offers_only_its_own_lighting() {
    let (mut dev, io, _, _) = newer_device(0x1B70, S64, &cable_open_replies());
    let sleep = dev.sleep_lighting();
    assert!(!sleep.off_and_dim);
    assert!(sleep.effect("own").is_some());
    exchange(
        &io,
        &[reply64(&[0x08, 0x01, 0x00]), reply64(&[0x08, 0x0D, 0x00])],
        || dev.start().unwrap(),
    );
    let written = exchange(
        &io,
        &[reply64(&[0x08, 0x05, 0x00]), reply64(&[0x08, 0x01, 0x00])],
        || dev.show_sleep(&SleepShow::Effect("own")).unwrap(),
    );
    assert_eq!(written.len(), 2);
    // A second stop (the service's at wake) sends nothing more.
    assert!(exchange(&io, &[], || dev.stop().unwrap()).is_empty());
}

// ---- 13.3 Void family ----

pub(super) const VOID_LENS: gate::Void = gate::Void {
    c8: 3,
    cb: 20,
    c9: 2,
    leds: 2,
};

pub(super) fn void_device(
    pid: u16,
    lens: gate::Void,
    replies: &[Vec<u8>],
) -> (VoidDevice<MockIo>, MockIo, Arc<Mutex<Instant>>) {
    let m = model(pid);
    let Link::Void { battery, .. } = m.link else {
        panic!("{} isn't in the Void family", m.name)
    };
    let io = MockIo::new();
    for r in replies {
        io.push_reply(r.clone());
    }
    let (clock, t) = test_clock();
    let (dev, _) =
        VoidDevice::connect(io.clone(), lens, m, battery, meta(), Timing::ZERO, clock).unwrap();
    (dev, io, t)
}

#[test]
fn g23_to_g26_a_void_wireless() {
    let (mut dev, io, t) = void_device(0x0A14, VOID_LENS, &[vec![0x66, 0x01, 0x02, 0x03, 0x04]]);
    // 7.1 step 6, then the status (G25's request).
    assert_eq!(io.writes(), vec![vec![0xC9, 0x66], vec![0xC9, 0x64]]);
    assert_eq!(dev.info().firmware.as_deref(), Some("3.4 (receiver 1.2)"));
    assert_eq!(dev.info().name, "Void Wireless");
    // G25.
    let written = exchange(&io, &[vec![0x64, 0x00, 0x32, 0xB1, 0x01]], || {
        dev.refresh().unwrap()
    });
    assert_eq!(written, vec![vec![0xC9, 0x64]]);
    assert_eq!(
        dev.battery(),
        Some(Battery {
            percent: 50,
            charging: false
        })
    );
    // G23, once the user chose Candela's colours (corsair-headsets.md 7.2).
    dev.set_option("mode", &json!("Candela colours")).unwrap();
    assert_eq!(
        exchange(&io, &[], || dev.start().unwrap()),
        vec![vec![0xC8, 0x01, 0x00]]
    );
    // G24.
    let mut g24 = vec![
        0xCB, 0x06, 0x1C, 0x80, 0x16, 0x10, 0x17, 0x40, 0x1D, 0x00, 0x18, 0x60, 0x19, 0x20,
    ];
    g24.resize(20, 0x00);
    assert_eq!(
        exchange(&io, &[], || dev.write_frame(&[A, B]).unwrap()),
        vec![g24.clone()]
    );
    assert!(exchange(&io, &[], || dev.write_frame(&[A, B]).unwrap()).is_empty());
    // A second or more later: host control again before the colours (7.10).
    advance(&t, Duration::from_secs(1));
    let written = exchange(&io, &[], || dev.write_frame(&[B, A]).unwrap());
    assert_eq!(written.len(), 2);
    assert_eq!(written[0], vec![0xC8, 0x01, 0x00]);
    // The status every 60 s (7.10 step 3).
    advance(&t, Duration::from_secs(60));
    let written = exchange(&io, &[vec![0x64, 0x00, 0x5A, 0xB1, 0x05]], || {
        dev.keepalive().unwrap()
    });
    assert_eq!(written, vec![vec![0xC9, 0x64]]);
    assert_eq!(
        dev.battery(),
        Some(Battery {
            percent: 36,
            charging: true
        })
    );
    // G26.
    assert_eq!(
        exchange(&io, &[], || dev.stop().unwrap()),
        vec![vec![0xC8, 0x00, 0x00]]
    );
}

/// A headset switched off and on again forgot its lighting: a still colour goes
/// out again by itself.
#[test]
fn a_void_headset_back_gets_its_colours_again() {
    let (mut dev, io, t) = void_device(
        0x0A14,
        VOID_LENS,
        &[
            vec![0x66, 0x01, 0x02, 0x03, 0x04],
            vec![0x64, 0x00, 0x32, 0xB1, 0x01],
        ],
    );
    dev.set_option("mode", &json!("Candela colours")).unwrap();
    dev.start().unwrap();
    dev.write_frame(&[A, B]).unwrap();
    advance(&t, Duration::from_secs(1));
    let gone = [vec![0x64, 0x00, 0x00, 0x33, 0x00]];
    assert!(exchange(&io, &gone, || dev.keepalive().unwrap()).is_empty());
    advance(&t, Duration::from_secs(1));
    let back = [vec![0x64, 0x00, 0x32, 0xB1, 0x01]];
    let written = exchange(&io, &back, || dev.keepalive().unwrap());
    assert_eq!(
        written,
        vec![
            vec![0xC9, 0x66],
            vec![0xC8, 0x01, 0x00],
            void::colours(&[A, B], VOID_LENS.cb),
        ]
    );
    advance(&t, Duration::from_secs(1));
    assert!(exchange(&io, &[], || dev.keepalive().unwrap()).is_empty());
}

#[test]
fn void_status_values() {
    let b = |r: &[u8]| void::parse_status(r);
    assert_eq!(
        b(&[0x64, 0x00, 0x32, 0xB1, 0x01]),
        Some(Battery {
            percent: 50,
            charging: false
        })
    );
    // Bit 7 is the microphone boom.
    assert_eq!(
        b(&[0x64, 0x00, 0xB2, 0xB1, 0x02]).map(|b| b.percent),
        Some(50)
    );
    // About 54 too high while charging (10.4).
    assert_eq!(
        b(&[0x64, 0x00, 0x5A, 0xB1, 0x05]).map(|b| b.percent),
        Some(36)
    );
    assert_eq!(
        b(&[0x64, 0x00, 0x30, 0xB1, 0x05]).map(|b| b.percent),
        Some(0)
    );
    assert_eq!(
        b(&[0x64, 0x00, 0x63, 0x10, 0x04]).map(|b| b.percent),
        Some(100)
    );
    // No headset, or none connected.
    assert_eq!(b(&[0x64, 0x00, 0x00, 0xB1, 0x00]), None);
    assert_eq!(b(&[0x64, 0x00, 0x32, 0x33, 0x01]), None);
    assert_eq!(b(&[0x66, 0x00, 0x32, 0xB1, 0x01]), None);
    assert_eq!(
        void::parse_firmware(&[0x66, 0x01, 0x02, 0x00, 0x00]),
        Some(("1.2".to_string(), None))
    );
}

#[test]
fn a_void_put_on_its_cable_keeps_the_level_it_had_while_the_charging_level_reads_at_its_cap() {
    let charging = |percent| Battery {
        percent,
        charging: true,
    };
    // At the cap (100, so 46 % or more) the level before the cable stands if it is higher.
    assert!(void::charging_at_cap(&[0x64, 0x00, 0x64, 0xB1, 0x05]));
    assert!(void::charging_at_cap(&[0x64, 0x00, 0xE4, 0xB1, 0x05]), "with the boom up");
    assert!(!void::charging_at_cap(&[0x64, 0x00, 0x5A, 0xB1, 0x05]));
    assert!(!void::charging_at_cap(&[0x64, 0x00, 0x64, 0xB1, 0x01]), "not charging");
    assert_eq!(void::while_charging(charging(46), true, Some(80)), charging(80));
    // Without a higher one it can't be told: charging, and no number.
    assert_eq!(void::while_charging(charging(46), true, Some(30)), Battery::charging_unknown());
    assert_eq!(void::while_charging(charging(46), true, None), Battery::charging_unknown());
    // Below the cap the level reads as the description says.
    assert_eq!(void::while_charging(charging(36), false, Some(80)), charging(36));

    // The headset at 80 %, then on its cable, then full.
    let (mut dev, io, _) = void_device(0x0A14, VOID_LENS, &[vec![0x66, 0x01, 0x02, 0x03, 0x04]]);
    let status = |dev: &mut VoidDevice<MockIo>, report: Vec<u8>| {
        exchange(&io, &[report], || dev.refresh().unwrap());
        dev.battery()
    };
    assert_eq!(status(&mut dev, vec![0x64, 0x00, 0x50, 0xB1, 0x01]).map(|b| b.percent), Some(80));
    assert_eq!(status(&mut dev, vec![0x64, 0x00, 0x64, 0xB1, 0x05]), Some(charging(80)));
    assert_eq!(status(&mut dev, vec![0x64, 0x00, 0x64, 0xB1, 0x04]).map(|b| (b.percent, b.charging)), Some((100, false)));
    // One that is on its cable from the start: charging, at a level that can't be told.
    let (mut dev, io, _) = void_device(0x0A14, VOID_LENS, &[vec![0x66, 0x01, 0x02, 0x03, 0x04]]);
    exchange(&io, &[vec![0x64, 0x00, 0x64, 0xB1, 0x05]], || dev.refresh().unwrap());
    assert_eq!(dev.battery(), Some(Battery::charging_unknown()));
}

#[test]
fn wired_void_headsets_get_no_status_requests() {
    let (mut dev, io, _) = void_device(0x0A17, VOID_LENS, &[]);
    assert!(io.writes().is_empty());
    assert_eq!(dev.battery(), None);
    dev.refresh().unwrap();
    assert!(io.writes().is_empty());
    // And their gate refuses them.
    let mut g = Gate::Void(gate::Void { c9: 0, ..VOID_LENS });
    assert!(g.check(&[0xC9, 0x64]).is_err());
}

#[test]
fn hs80_rgb_usb_has_one_led() {
    let lens = gate::Void {
        c8: 3,
        cb: 16,
        c9: 2,
        leds: 1,
    };
    let (mut dev, io, _) = void_device(0x0A88, lens, &[]);
    assert_eq!(dev.total_leds(), 1);
    dev.set_option("mode", &json!("Candela colours")).unwrap();
    dev.start().unwrap();
    let mut colours = vec![0xCB, 0x03, 0x1C, 0x80, 0x16, 0x10, 0x17, 0x40];
    colours.resize(16, 0x00);
    assert_eq!(
        exchange(&io, &[], || dev.write_frame(&[A]).unwrap()),
        vec![colours]
    );
}

#[test]
fn void_headsets_without_lighting_send_no_lighting_reports() {
    let lens = gate::Void {
        leds: 0,
        ..VOID_LENS
    };
    let (mut dev, io, _) = void_device(
        0x0A0C,
        lens,
        &[vec![0x66, 1, 2, 3, 4], vec![0x64, 0, 0x40, 0xB1, 1]],
    );
    assert_eq!(dev.total_leds(), 0);
    let written = exchange(&io, &[], || {
        dev.start().unwrap();
        dev.write_frame(&[]).unwrap();
        dev.stop().unwrap();
    });
    assert!(written.is_empty());
}

// ---- Section 11: the allow-list ----

/// Every report that differs from one of `allowed` in one byte at one of
/// `positions(report)` is refused, unless it is one of `allowed` itself.
pub(super) fn variants_refused(
    check: &mut dyn FnMut(&[u8]) -> bool,
    allowed: &[Vec<u8>],
    positions: &dyn Fn(&[u8]) -> Vec<usize>,
) {
    for m in allowed {
        assert!(check(m), "refused an allowed report {m:02X?}");
        for at in positions(m) {
            for v in 0..=255u8 {
                if v == m[at] {
                    continue;
                }
                let mut variant = m.clone();
                variant[at] = v;
                if allowed.contains(&variant) {
                    continue;
                }
                assert!(!check(&variant), "let out {variant:02X?}");
            }
        }
    }
}

pub(super) fn every_position(m: &[u8]) -> Vec<usize> {
    (0..m.len()).collect()
}

fn older_keyboard_gate() -> Gate {
    Gate::Older(older::gate_for(Kind::Keyboard, Older::Full, true))
}

#[test]
fn older_control_messages_are_let_out_exactly() {
    let allowed = vec![
        older::read_request(0x01),
        older::host_control(0x03),
        older::special_keys(),
        older::hand_back(),
        msg64(&[0x07, 0x28, 0x01, 0x03, 0x01]),
        msg64(&[0x07, 0x28, 0x02, 0x03, 0x01]),
        msg64(&[0x07, 0x28, 0x03, 0x03, 0x02]),
    ];
    variants_refused(
        &mut |r| older_keyboard_gate().check(r).is_ok(),
        &allowed,
        &every_position,
    );
    // Other lengths.
    let mut g = older_keyboard_gate();
    assert!(g.check(&older::host_control(0x03)[..64]).is_err());
    let mut long = older::host_control(0x03);
    long.push(0);
    assert!(g.check(&long).is_err());
}

#[test]
fn after_the_special_key_step_only_the_routing_list_goes_out() {
    let list = k20();
    // Before `07 04 02` no message of the list goes out.
    for m in &list {
        assert!(older_keyboard_gate().check(m).is_err());
    }
    // A gate that has let out the step and `sent` messages of the list.
    let after = |sent: usize| {
        let mut g = older_keyboard_gate();
        g.check(&older::special_keys()).unwrap();
        for m in &list[..sent] {
            g.check(m).unwrap();
        }
        g
    };
    for sent in 0..list.len() {
        // Nothing but the list's next message, unchanged, or the hand back.
        let allowed = [list[sent].clone(), older::hand_back()];
        variants_refused(
            &mut |r| after(sent).check(r).is_ok(),
            &allowed,
            &every_position,
        );
        for m in older_messages().iter().chain(&list) {
            if !allowed.contains(m) {
                assert!(after(sent).check(m).is_err(), "after {sent}: {m:02X?}");
            }
        }
        // A refused message changes nothing: the list goes on where it was.
        let mut g = after(sent);
        assert!(g.check(&older::host_control(0x03)).is_err());
        assert!(g.check(&list[sent]).is_ok());
        // Handed back, the rest of the list isn't due any more.
        let mut g = after(sent);
        g.check(&older::hand_back()).unwrap();
        assert!(g.check(&list[sent]).is_err());
        assert!(g.check(&older::host_control(0x03)).is_ok());
    }
    // Complete: the lighting's messages, and the list not once more by itself.
    let mut g = after(list.len());
    for m in &list {
        assert!(g.check(m).is_err());
    }
    assert!(g.check(&older::host_control(0x03)).is_ok());
    // Mice, pads and the stand get the step without a list, other keyboards neither.
    for (kind, variant) in [
        (Kind::Mouse, Older::Mouse(&[1, 2, 3, 4, 5, 6])),
        (Kind::Mousemat, Older::Pad(15)),
        (Kind::Stand, Older::Pad(9)),
    ] {
        let mut g = Gate::Older(older::gate_for(kind, variant, false));
        g.check(&older::special_keys()).unwrap();
        assert!(list.iter().all(|m| g.check(m).is_err()));
        assert!(g.check(&older::hand_back()).is_ok());
    }
    let mut g = Gate::Older(older::gate_for(Kind::Keyboard, Older::Full, false));
    assert!(g.check(&older::special_keys()).is_err());
    assert!(list.iter().all(|m| g.check(m).is_err()));
}

#[test]
fn older_stream_packets_are_let_out_exactly() {
    let packet = |n: u8, len: u8| {
        let mut m = msg64(&[0x7F, n, len, 0x00]);
        m[5..5 + usize::from(len)].fill(0x11);
        m
    };
    let allowed = vec![packet(1, 0x3C), packet(2, 0x3C), packet(3, 0x30)];
    // The header and the padding; the data may be anything.
    let positions = |m: &[u8]| -> Vec<usize> {
        let end = 5 + usize::from(m[3]);
        (0..5).chain(end..m.len()).collect()
    };
    let mut g = older_keyboard_gate();
    variants_refused(&mut |r| g.check(r).is_ok(), &allowed, &positions);
    // A 9-bit board's packets are another form.
    let mut nine = Gate::Older(older::gate_for(Kind::Keyboard, Older::Nine, false));
    let nine_allowed = vec![
        packet(1, 0x3C),
        packet(2, 0x3C),
        packet(3, 0x3C),
        packet(4, 0x24),
    ];
    variants_refused(&mut |r| nine.check(r).is_ok(), &nine_allowed, &positions);
    assert!(nine.check(&msg64(&[0x07, 0x27, 0x00, 0x00, 0xD8])).is_ok());
    assert!(nine.check(&msg64(&[0x07, 0x28, 0x01, 0x03, 0x01])).is_err());
}

#[test]
fn older_lighting_control_takes_only_the_devices_own_value() {
    for (kind, value) in [
        (Kind::Keyboard, 0x03),
        (Kind::Mouse, 0x01),
        (Kind::Mousemat, 0x04),
        (Kind::Stand, 0x03),
    ] {
        let variant = match kind {
            Kind::Keyboard => Older::Full,
            Kind::Mouse => Older::Mouse(&[1, 2, 3, 4, 5, 6]),
            _ => Older::Pad(15),
        };
        let mut g = Gate::Older(older::gate_for(kind, variant, false));
        for bb in 0..=255u8 {
            let ok = g.check(&older::host_control(bb)).is_ok();
            assert_eq!(ok, bb == value, "{kind:?} with 07 05 02 00 {bb:02X}");
        }
    }
}

#[test]
fn older_zone_messages_are_let_out_exactly() {
    // Glaive: zones 1, 2 and 6 only, live (byte 3 = 01), never `07 13`.
    let mut g = Gate::Older(older::gate_for(
        Kind::Mouse,
        Older::Mouse(&[1, 2, 6]),
        false,
    ));
    let zones = msg64(&[
        0x07, 0x22, 0x03, 0x01, 0x01, 0x80, 0x00, 0x00, 0x02, 0x00, 0x80, 0x00, 0x06, 0x00, 0x00,
        0x80,
    ]);
    let positions = |_: &[u8]| -> Vec<usize> {
        [0, 1, 2, 3, 4, 5, 9, 13]
            .into_iter()
            .chain(17..65)
            .collect()
    };
    variants_refused(&mut |r| g.check(r).is_ok(), &[zones], &positions);
    // Pads: `07 22 nn 00` with their own count.
    let mut g = Gate::Older(older::gate_for(Kind::Mousemat, Older::Pad(15), false));
    let mut head = vec![0x07, 0x22, 0x0F, 0x00];
    head.extend([0x10; 45]);
    let pad = msg64(&head);
    let positions = |_: &[u8]| -> Vec<usize> { (0..5).chain(50..65).collect() };
    variants_refused(&mut |r| g.check(r).is_ok(), &[pad], &positions);
    // K55 RGB zones.
    let mut g = Gate::Older(older::gate_for(Kind::Keyboard, Older::Zones3, true));
    let zones3 = older::zones3(&[A, B, A]);
    let positions = |_: &[u8]| -> Vec<usize> { (0..5).chain(14..65).collect() };
    variants_refused(&mut |r| g.check(r).is_ok(), &[zones3], &positions);
}

#[test]
fn older_wireless_devices_get_reads_only() {
    let mut g = Gate::Older(older::gate_for(Kind::Mouse, Older::Wireless, false));
    assert!(g.check(&older::read_request(0x01)).is_ok());
    assert!(g.check(&older::read_request(0x50)).is_ok());
    for m in [
        older::host_control(0x01),
        older::special_keys(),
        older::hand_back(),
        older::mouse_zones(&[(1, A)]),
    ] {
        assert!(g.check(&m).is_err(), "{m:02X?}");
    }
    // The keyboards don't get the battery read.
    assert!(
        older_keyboard_gate()
            .check(&older::read_request(0x50))
            .is_err()
    );
}

/// Section 11's requests, and section 6.4's, as 64-byte messages.
fn section_11_older() -> Vec<Vec<u8>> {
    [
        &[0x07, 0x02, 0x00][..],
        &[0x07, 0x02, 0x01],
        &[0x07, 0x02, 0xF0],
        &[0x07, 0x02, 0xAA],
        &[0x07, 0x02, 0x03],
        &[0x07, 0x0C, 0xF0, 0x01],
        &[0x07, 0x0D, 0x00],
        &[0x07, 0x14, 0x03, 0x01, 0x01, 0x01, 0x01],
        &[0x07, 0x14, 0x04, 0x01, 0x01],
        &[0x07, 0x14, 0x02, 0x00, 0x01, 0x01],
        &[0x07, 0x14, 0x01, 0x03, 0x01],
        &[0x07, 0x15, 0x01, 0x01],
        &[0x07, 0x16, 0x01, 0x01],
        &[0x07, 0x13, 0x10, 0x01],
        &[0x07, 0x13, 0x02, 0x01],
        &[0x07, 0x13, 0x02, 0x00],
        &[0x07, 0x17, 0x05, 0x00],
        &[0x07, 0x17, 0x09],
        &[0x07, 0x17, 0x08],
        &[0x7F, 0x01, 0x0D, 0x00, 0x01],
        &[0x07, 0x0A, 0x01],
        &[0x07, 0x40, 0x01, 0x00, 0x01, 0x80],
        &[0x07, 0x48, 0x01],
        &[0x07, 0x05, 0x08, 0x00, 0x01, 0x00],
        &[0x07, 0x05, 0x08, 0x00, 0x01],
        &[0x07, 0x05, 0x09, 0x00, 0x01, 0x00],
        &[0x07, 0x05, 0x02, 0x00, 0x64],
        &[0x07, 0xAA, 0x00, 0x00, 0x00, 0xFF],
        &[0x07, 0xAD, 0x00, 0x00, 0x64],
        &[0x07, 0xA6, 0x00],
        &[0x0E, 0x51],
        &[0x0E, 0xAE],
        &[0x0E, 0x4A],
        &[0xCA, 0x02, 0x01],
        &[
            0xFF, 0x0B, 0x00, 0xFF, 0x04, 0x0E, 0xFF, 0x05, 0x01, 0x04, 0x00, 0xC8,
        ],
    ]
    .iter()
    .map(|m| msg64(m))
    .collect()
}

#[test]
fn section_11_is_refused_by_every_older_gate() {
    let gates = [
        older::gate_for(Kind::Keyboard, Older::Full, true),
        older::gate_for(Kind::Keyboard, Older::Nine, false),
        older::gate_for(Kind::Keyboard, Older::Red, false),
        older::gate_for(Kind::Keyboard, Older::Zones3, true),
        older::gate_for(Kind::Mouse, Older::Mouse(&[1, 2, 3, 4, 5, 6]), false),
        older::gate_for(Kind::Mousemat, Older::Pad(15), false),
        older::gate_for(Kind::Stand, Older::Pad(9), false),
        older::gate_for(Kind::Mouse, Older::Wireless, false),
    ];
    for permits in gates {
        let mut g = Gate::Older(permits);
        for m in section_11_older() {
            assert!(g.check(&m).is_err(), "{permits:?} let out {m:02X?}");
        }
    }
}

/// A newer-protocol gate for a 64-byte device on its cable lit with `slots`.
fn newer_gate(slots: u16) -> gate::Newer {
    let mut lit = [None; 8];
    lit[0] = Some(slots);
    gate::Newer::new(0x00, 64, 0x08, lit)
}

/// What Candela sends a newer device outside its frames.
fn newer_allowed() -> Vec<Vec<u8>> {
    let mut out = vec![
        msg64(&[0x08, 0x01, 0x03, 0x00, 0x01]),
        msg64(&[0x08, 0x01, 0x03, 0x00, 0x02]),
        msg64(&[0x08, 0x12]),
        msg64(&[0x08, 0x05, 0x01, 0x00]),
    ];
    out.extend(PROPERTIES.iter().map(|&p| msg64(&[0x08, 0x02, p, 0x00])));
    out.extend(
        LIGHTING
            .iter()
            .map(|&r| msg64(&[0x08, 0x0D, 0x00, r, 0x00])),
    );
    out
}

#[test]
fn newer_control_messages_are_let_out_exactly() {
    variants_refused(
        &mut |r| Gate::Newer(newer_gate(123)).check(r).is_ok(),
        &newer_allowed(),
        &every_position,
    );
}

#[test]
fn newer_frames_go_only_to_an_open_lighting_handle() {
    // Nothing written before a handle is open.
    let mut g = Gate::Newer(newer_gate(2));
    let first = msg64(&[
        0x08, 0x06, 0x00, 0x06, 0x00, 0x00, 0x00, 0x80, 0x00, 0x10, 0x60, 0x40, 0x20,
    ]);
    assert!(g.check(&first).is_err());
    assert!(g.check(&msg64(&[0x08, 0x07, 0x00, 0x01])).is_err());
    // Open on 01: a frame exactly 3 × 2 long, nothing more after it.
    assert!(g.check(&msg64(&[0x08, 0x0D, 0x00, 0x01, 0x00])).is_ok());
    assert!(g.check(&first).is_ok());
    assert!(g.check(&msg64(&[0x08, 0x07, 0x00, 0x01])).is_err());
    // Its header bytes, one at a time.
    let opened = || {
        let mut g = Gate::Newer(newer_gate(2));
        g.check(&msg64(&[0x08, 0x0D, 0x00, 0x01, 0x00])).unwrap();
        g
    };
    let positions = |_: &[u8]| -> Vec<usize> { (0..8).chain(14..65).collect() };
    variants_refused(
        &mut |r| opened().check(r).is_ok(),
        std::slice::from_ref(&first),
        &positions,
    );
    // Closed again: no more frames.
    assert!(g.check(&msg64(&[0x08, 0x05, 0x01, 0x00])).is_ok());
    assert!(g.check(&first).is_err());
}

#[test]
fn newer_frames_on_resource_22_are_let_out_exactly() {
    let opened = || {
        let mut g = Gate::Newer(newer_gate(123));
        g.check(&msg64(&[0x08, 0x0D, 0x00, 0x22, 0x00])).unwrap();
        g
    };
    let first = msg64(&[0x08, 0x06, 0x00, 0x73, 0x01, 0x00, 0x00, 0x12, 0x00]);
    let positions = |_: &[u8]| -> Vec<usize> { (0..10).collect() };
    variants_refused(
        &mut |r| opened().check(r).is_ok(),
        std::slice::from_ref(&first),
        &positions,
    );
    // OLH's two extra bytes (4.6) are another length: refused, as CK sends it.
    let mut g = opened();
    assert!(
        g.check(&msg64(&[
            0x08, 0x06, 0x00, 0x75, 0x01, 0x00, 0x00, 0x12, 0x00
        ]))
        .is_err()
    );
    // Six more packets, then no seventh.
    assert!(g.check(&first).is_ok());
    for _ in 0..6 {
        assert!(g.check(&msg64(&[0x08, 0x07, 0x00])).is_ok());
    }
    assert!(g.check(&msg64(&[0x08, 0x07, 0x00])).is_err());
    // The last packet carries 9 bytes: padding after them is refused.
    let mut g = opened();
    assert!(g.check(&first).is_ok());
    for _ in 0..5 {
        assert!(g.check(&msg64(&[0x08, 0x07, 0x00])).is_ok());
    }
    let mut last = msg64(&[0x08, 0x07, 0x00]);
    last[13] = 0x01;
    assert!(g.check(&last).is_err());
}

#[test]
fn section_11_is_refused_by_the_newer_gate() {
    let forbidden: Vec<Vec<u8>> = [
        &[0x08, 0x01, 0x02, 0x00, 0xE8, 0x03][..],
        &[0x08, 0x01, 0x44, 0x00, 0x03],
        &[0x08, 0x01, 0x03, 0x00, 0x04],
        &[0x08, 0x01, 0x03, 0x00, 0x00],
        &[0x08, 0x01, 0x01, 0x00, 0x01],
        &[0x08, 0x01, 0x07, 0x00, 0x01],
        &[0x08, 0x01, 0x5F, 0x00, 0x01],
        &[0x08, 0x0D, 0x01, 0x61, 0x6D],
        &[0x08, 0x0D, 0x00, 0x61, 0x6D],
        &[0x08, 0x0D, 0x02, 0x02, 0x00],
        &[0x08, 0x0D, 0x00, 0x05, 0x00],
        &[0x08, 0x0D, 0x00, 0x06, 0x00],
        &[0x08, 0x0D, 0x01, 0x24, 0x00],
        &[0x08, 0x0D, 0x02, 0x2E, 0x00],
        &[0x08, 0x0D, 0x00, 0x2E, 0x00],
        &[0x08, 0x09, 0x01],
        &[0x08, 0x08, 0x01],
        &[0x08, 0x05, 0x01, 0x01],
        &[0x08, 0x06, 0x02, 0x10, 0x00, 0x00, 0x00, 0x30, 0x00],
        &[0x08, 0x07, 0x01],
        &[0x80, 0x01, 0x03, 0x00, 0x02],
        &[0x08, 0x02, 0x5F, 0x00],
        &[0x08, 0x02, 0x05, 0x00],
        &[0x08, 0x02, 0x06, 0x00],
    ]
    .iter()
    .map(|m| msg64(m))
    .collect();
    for m in forbidden {
        let mut g = Gate::Newer(newer_gate(123));
        assert!(g.check(&m).is_err(), "let out {m:02X?}");
    }
}

#[test]
fn receivers_light_only_the_devices_behind_them() {
    let mut lit = [None; 8];
    lit[1] = Some(6);
    let mut g = Gate::Newer(gate::Newer::new(0x00, 64, 0x0F, lit));
    // The receiver and every slot may be asked and pinged.
    for p in 0x08..=0x0F {
        assert!(g.check(&msg64(&[p, 0x02, 0x36, 0x00])).is_ok());
        assert!(g.check(&msg64(&[p, 0x12])).is_ok());
    }
    // A handle only on the lit device in slot 1.
    assert!(g.check(&msg64(&[0x08, 0x0D, 0x00, 0x01, 0x00])).is_err());
    assert!(g.check(&msg64(&[0x0A, 0x0D, 0x00, 0x01, 0x00])).is_err());
    assert!(g.check(&msg64(&[0x09, 0x0D, 0x00, 0x01, 0x00])).is_ok());
    // No prefix beyond the seven slots.
    assert!(g.check(&msg64(&[0x10, 0x12])).is_err());
    assert!(g.check(&msg64(&[0x07, 0x12])).is_err());
}

pub(super) fn void_allowed() -> Vec<Vec<u8>> {
    let mut colours = vec![
        0xCB, 0x06, 0x1C, 0x80, 0x16, 0x10, 0x17, 0x40, 0x1D, 0x00, 0x18, 0x60, 0x19, 0x20,
    ];
    colours.resize(20, 0x00);
    vec![
        vec![0xC8, 0x01, 0x00],
        vec![0xC8, 0x00, 0x00],
        vec![0xC9, 0x64],
        vec![0xC9, 0x66],
        colours,
    ]
}

#[test]
fn void_reports_are_let_out_exactly() {
    let allowed = void_allowed();
    let positions = |m: &[u8]| -> Vec<usize> {
        if m[0] == 0xCB {
            // The registers and the count; the values may be anything.
            [0, 1, 2, 4, 6, 8, 10, 12]
                .into_iter()
                .chain(14..20)
                .collect()
        } else {
            (0..m.len()).collect()
        }
    };
    variants_refused(
        &mut |r| Gate::Void(VOID_LENS).check(r).is_ok(),
        &allowed,
        &positions,
    );
    // Alerts and sidetone (6.4, 11).
    let mut g = Gate::Void(VOID_LENS);
    assert!(g.check(&[0xCA, 0x02, 0x01]).is_err());
    assert!(
        g.check(&[
            0xFF, 0x0B, 0x00, 0xFF, 0x04, 0x0E, 0xFF, 0x05, 0x01, 0x04, 0x00, 0xC8
        ])
        .is_err()
    );
    // A headset without lighting gets no lighting report at all.
    let mut g = Gate::Void(gate::Void {
        leds: 0,
        ..VOID_LENS
    });
    assert!(g.check(&[0xC8, 0x01, 0x00]).is_err());
    assert!(g.check(&[0xC9, 0x64]).is_ok());
}

/// Every message the older-protocol builders make.
pub(super) fn older_messages() -> Vec<Vec<u8>> {
    let mut out = vec![
        older::read_request(0x01),
        older::read_request(0x50),
        older::host_control(0x01),
        older::host_control(0x03),
        older::host_control(0x04),
        older::special_keys(),
        older::hand_back(),
        older::zones3(&[A, B, A]),
        older::mouse_zones(&[(1, A), (2, B)]),
        older::pad_colors(&[A; 15]),
    ];
    out.extend(older::full_frame(&[[0x11; older::PLANE]; 3]));
    out.extend(older::nine_frame(&[[0x80; older::NINE_LEDS]; 3]));
    out.extend(k20());
    out
}

/// Every message the newer protocol uses, on a 64-byte device and in report 02.
pub(super) fn newer_messages() -> Vec<Vec<u8>> {
    let mut out = newer_allowed();
    out.push(msg64(&[
        0x08, 0x06, 0x00, 0x06, 0x00, 0x00, 0x00, 0x80, 0x00, 0x10, 0x60, 0x40, 0x20,
    ]));
    out.push(msg64(&[0x08, 0x07, 0x00]));
    out.push(msg64(&[0x09, 0x02, 0x0F, 0x00]));
    out.extend(newer_allowed().iter().map(|m| nh(&m[1..64])));
    out
}

#[test]
fn no_protocol_lets_out_another_ones_messages() {
    // 2.11, section 11: the gate of the protocol a device was opened with.
    for m in newer_messages().iter().chain(&void_allowed()) {
        for permits in [
            older::gate_for(Kind::Keyboard, Older::Full, true),
            older::gate_for(Kind::Mouse, Older::Mouse(&[1, 2, 3, 4, 5, 6]), false),
            older::gate_for(Kind::Mouse, Older::Wireless, false),
        ] {
            assert!(
                Gate::Older(permits).check(m).is_err(),
                "older gate let out {m:02X?}"
            );
        }
    }
    for m in older_messages().iter().chain(&void_allowed()) {
        let mut cable = Gate::Newer(newer_gate(123));
        cable
            .check(&msg64(&[0x08, 0x0D, 0x00, 0x01, 0x00]))
            .unwrap();
        assert!(cable.check(m).is_err(), "newer gate let out {m:02X?}");
        for (receiver, mute, settings) in [(true, Some(0xA6), false), (false, Some(0x8E), true)] {
            let mut headset = gate::Newer::headset(
                63,
                gate::Headset {
                    receiver,
                    cable: None,
                    mute,
                    settings,
                },
            );
            headset.lit[1] = Some(3);
            assert!(
                Gate::Newer(headset).check(m).is_err(),
                "headset gate let out {m:02X?}"
            );
        }
    }
    for m in older_messages().iter().chain(&newer_messages()) {
        assert!(
            Gate::Void(VOID_LENS).check(m).is_err(),
            "Void gate let out {m:02X?}"
        );
    }
}

#[test]
fn a_refused_report_never_reaches_the_device() {
    let io = MockIo::new();
    let mut port = Port::new(io.clone(), Gate::Newer(newer_gate(123)));
    let sent = port.send(&older::host_control(0x03), Duration::ZERO, false);
    assert!(matches!(sent, Err(DeviceError::Protocol(_))));
    let sent = port.send(&older::read_request(0x01), Duration::ZERO, true);
    assert!(matches!(sent, Err(DeviceError::Protocol(_))));
    assert!(io.writes().is_empty());
    assert!(io.features().is_empty());
    // What the gate allows goes out unchanged.
    port.send(&msg64(&[0x08, 0x12]), Duration::ZERO, false)
        .unwrap();
    assert_eq!(io.writes(), vec![msg64(&[0x08, 0x12])]);
}

#[test]
fn every_message_a_device_sends_passed_its_gate() {
    // The sequences above ran through `Port::send`; a few builders more, against
    // the gates of the devices that use them.
    let mut st100 = Gate::Older(older::gate_for(Kind::Stand, Older::Pad(9), false));
    assert!(st100.check(&older::pad_colors(&[A; 9])).is_ok());
    assert!(st100.check(&older::host_control(0x03)).is_ok());
    let mut red = Gate::Older(older::gate_for(Kind::Keyboard, Older::Red, false));
    for m in older::red_frame(&[0x22; older::PLANE]) {
        assert!(red.check(&m).is_ok(), "{m:02X?}");
    }
    let mut full = older_keyboard_gate();
    for m in older::full_frame(&[[0x22; older::PLANE]; 3]) {
        assert!(full.check(&m).is_ok(), "{m:02X?}");
    }
    let mut nine = Gate::Older(older::gate_for(Kind::Keyboard, Older::NineRed, false));
    for m in older::nine_frame(&[[0xFF; older::NINE_LEDS]; 3]) {
        assert!(nine.check(&m).is_ok(), "{m:02X?}");
    }
}

// ---- Section 2: ids ----

fn in_never_ranges(pid: u16) -> bool {
    NEVER.iter().any(|&(lo, hi)| (lo..=hi).contains(&pid))
}

#[test]
fn the_ranges_of_section_2_10_are_never_opened() {
    assert_eq!(
        NEVER,
        [(0x0C00, 0x0CFF), (0x1C00, 0x1CFF), (0x1D00, 0x1DFF)]
    );
    for range in [0x0C00..=0x0CFF, 0x1C00..=0x1CFF, 0x1D00..=0x1DFF] {
        for pid in range {
            assert!(models::never_opened(VID, pid));
            assert!(models::find(pid).is_none());
            assert!(model_for(VID, pid, None).is_err());
            // Not even through a device rule that names a device of this driver.
            assert!(model_for(VID, pid, Some(0x1B33)).is_err());
        }
    }
    // The Commander Pro above all.
    assert!(models::never_opened(VID, 0x0C10));
    for e in SUPPORTED {
        assert_eq!(e.vid, VID);
        let pid = e.pid.expect("every entry names its product id");
        assert!(!in_never_ranges(pid), "{} ({pid:04x})", e.name);
        assert!(model_for(VID, pid, None).is_ok());
    }
}

#[test]
fn no_id_of_another_corsair_driver() {
    for list in [
        crate::corsair_lighting_node::SUPPORTED,
        crate::corsair_commander_core::SUPPORTED,
        crate::corsair_icue_link::SUPPORTED,
        crate::corsair_hydro::SUPPORTED,
        crate::corsair_psu::SUPPORTED,
    ] {
        for other in list {
            if other.vid != VID {
                continue;
            }
            let pid = other.pid.expect("the other Corsair drivers name their ids");
            assert!(models::never_opened(VID, pid), "{} ({pid:04x})", other.name);
            assert!(!SUPPORTED.iter().any(|e| e.pid == Some(pid)), "{pid:04x}");
        }
    }
}

#[test]
fn the_closed_devices_stay_closed() {
    // The second-generation receivers (2.7, 2.11) and section 2.9.
    assert!(CLOSED.contains(&0x2B1B) && CLOSED.contains(&0x2B42));
    for &pid in CLOSED {
        assert!(models::never_opened(VID, pid));
        assert!(models::find(pid).is_none(), "{pid:04x}");
        assert!(model_for(VID, 0x1B33, Some(pid)).is_err());
    }
    // Behind the second-generation receivers, on their cable too (the end of 2.12).
    for pid in [
        0x2B3C, 0x2B0F, 0x2B21, 0x2B30, 0x2B1C, 0x2B3F, 0x2B40, 0x2B41, 0x2B43, 0x2B44, 0x2B45,
        0x2B2E, 0x2B33,
    ] {
        assert!(CLOSED.contains(&pid), "{pid:04x}");
    }
    // Rows section 2 lists that this version leaves out: the K66 (not driven),
    // devices whose lighting isn't known and that have no battery, and the Void
    // models whose lighting no source shows working.
    for pid in [
        0x1B41, 0x1BFE, 0x2B05, 0x2B20, 0x1B79, 0x1B7A, 0x0A0F, 0x1B1C, 0x1B29, 0x1B2A, 0x0A52,
        0x0A56, 0x0A30, 0x0A31, 0x0A18, 0x0A1E, 0x0A1F, 0x0A53, 0x0A57,
    ] {
        assert!(models::find(pid).is_none(), "{pid:04x}");
    }
    // corsair-headsets.md 2.2: another protocol, a bootloader, unknown roles and
    // the ids 8 higher.
    for pid in [
        0x2A13, 0x2A14, 0x0A8F, 0x0A61, 0x0A13, 0x0A45, 0x0A46, 0x0A49, 0x0A4A,
    ] {
        assert!(CLOSED.contains(&pid), "{pid:04x}");
    }
    // Chip makers' ids seen next to a headset, and the HS35's bootloader: never,
    // not even through a device rule.
    for (vid, pid) in [(0x0E8D, 0x0003), (0x258A, 0x002A), (0x10D6, 0x10D6)] {
        assert!(models::never_opened(vid, pid), "{vid:04x}:{pid:04x}");
        assert!(model_for(vid, pid, None).is_err());
        assert!(model_for(vid, pid, Some(0x0A97)).is_err());
    }
    // Other makers' ids aren't this driver's, unless a rule names one of its
    // devices.
    assert!(model_for(0x046D, 0xC33C, None).is_err());
    assert_eq!(
        model_for(0x1234, 0x5678, Some(0x1B33)).map(|m| m.pid),
        Ok(0x1B33)
    );
}

#[test]
fn entries_follow_the_models() {
    assert_eq!(SUPPORTED.len(), MODELS.len());
    for (e, m) in SUPPORTED.iter().zip(MODELS) {
        assert_eq!(e.driver, DRIVER);
        assert_eq!(e.vendor, "Corsair");
        assert_eq!(e.name, m.name);
        assert_eq!(e.vid, VID);
        assert_eq!(e.pid, Some(m.pid));
        let interface = match m.link {
            // Found by its collections, whatever its number (corsair-headsets.md
            // 2.1; 2.12).
            Link::Report02 { .. } | Link::Board { .. } => None,
            _ => Some(m.interface()),
        };
        assert_eq!(e.interface, interface, "{}", m.name);
        // The collection is chosen in `open`, by usage page (7.1).
        assert_eq!((e.usage_page, e.usage, e.collection), (None, None, None));
        assert!(e.experimental);
    }
    let mut pids: Vec<u16> = MODELS.iter().map(|m| m.pid).collect();
    pids.sort_unstable();
    pids.dedup();
    assert_eq!(pids.len(), MODELS.len(), "an id is listed twice");
}

#[test]
fn interfaces_follow_section_2() {
    let iface = |pid| model(pid).interface();
    // O1, O0, N1, VF, H3, H4.
    assert_eq!(iface(0x1B33), 1);
    assert_eq!(iface(0x1B3B), 0);
    assert_eq!(iface(0x0A34), 0);
    assert_eq!(iface(0x1BFD), 1);
    assert_eq!(iface(0x1BA6), 1);
    assert_eq!(iface(0x0A14), 3);
    assert_eq!(iface(0x0A88), 3);
    assert_eq!(iface(0x0A69), 3);
    assert_eq!(iface(0x2A08), 4);
    assert_eq!(iface(0x2A0C), 3);
    assert_eq!(iface(0x0A97), 4);
}

#[test]
fn the_dual_ids_are_either() {
    for pid in [0x1B4B, 0x1BC6] {
        assert!(matches!(model(pid).link, Link::Either { .. }), "{pid:04x}");
    }
    // 1bdc and 1bba: one treatment whatever their name (2.11).
    assert_eq!(model(0x1BDC).link, Link::Receiver);
    assert_eq!(model(0x1BBA).kind, Kind::Mouse);
}

#[test]
fn members_behind_a_receiver_are_wireless_newer_devices() {
    assert_eq!(
        models::member(0x1B4C).map(|m| m.name),
        Some("Ironclaw RGB Wireless")
    );
    assert_eq!(models::member(0x1B6E).map(|m| m.kind), Some(Kind::Keyboard));
    assert!(models::member(0x1B33).is_none());
    assert!(models::member(0x1BA6).is_none());
    assert!(models::member(0x1B70).is_none());
    assert!(models::member(0x2B1C).is_none());
    for m in MODELS.iter().filter(|m| m.is_receiver()) {
        assert!(models::member(m.pid).is_none(), "{}", m.name);
    }
}

// ---- Section 7.1: which collection, which protocol ----

#[test]
fn the_protocol_follows_the_usage_page() {
    let older_page = (PAGE_OLDER, 0x0001);
    let newer_page = (PAGE_NEWER, 0x0001);
    let keyboard = (0x0001, 0x0006);
    // Older devices need FFC2.
    assert!(matches!(
        choose(model(0x1B33), &[keyboard, older_page]),
        Ok(Choice::Older {
            at: 1,
            variant: Older::Full,
            ..
        })
    ));
    let e = choose(model(0x1B33), &[keyboard, newer_page]).unwrap_err();
    assert!(e.contains("0001:0006") && e.contains("FF42:0001"), "{e}");
    // Newer devices and receivers need FF42.
    assert!(matches!(
        choose(model(0x1BFD), &[newer_page]),
        Ok(Choice::Newer { at: 0, .. })
    ));
    assert!(choose(model(0x1BFD), &[older_page]).is_err());
    assert!(matches!(
        choose(model(0x1BA6), &[keyboard, newer_page]),
        Ok(Choice::Newer { at: 1, .. })
    ));
    assert!(choose(model(0x1BA6), &[]).unwrap_err().contains("none"));
}

#[test]
fn an_older_devices_lighting_is_ffc2_usage_4_wherever_it_is() {
    // corsair-keyboard-keys.md 2.1, question 17. Interface 1 of section 2 comes first.
    let events = (0xFFC0, 0x0002);
    let answers = (PAGE_OLDER, 0x0003);
    let lighting = (PAGE_OLDER, 0x0004);
    let media = (0x000C, 0x0001);
    let at = |collections: &[(u16, u16)]| match choose(model(0x1B33), collections) {
        Ok(Choice::Older { at, .. }) => Ok(at),
        Ok(other) => panic!("{other:?}"),
        Err(e) => Err(e),
    };
    // Two interfaces: the lighting on 1, the events and answers on 0.
    assert_eq!(at(&[lighting, media, events, answers]), Ok(0));
    // Three: the events and answers on 1, the lighting on 2.
    assert_eq!(at(&[media, events, answers, lighting]), Ok(3));
    // A usage no source names: still taken, but never the one that only answers.
    assert_eq!(at(&[events, answers, (PAGE_OLDER, 0x0001)]), Ok(2));
    let e = at(&[media, events, answers]).unwrap_err();
    assert!(e.contains("any of its USB interfaces") && e.contains("FFC2:0003"), "{e}");
}

#[test]
fn the_dual_ids_go_by_the_page_they_have() {
    let older_page = (PAGE_OLDER, 0x0001);
    let newer_page = (PAGE_NEWER, 0x0001);
    for pid in [0x1B4B, 0x1BC6] {
        let m = model(pid);
        let Link::Either {
            older,
            older_lights,
        } = m.link
        else {
            unreachable!()
        };
        assert_eq!(
            choose(m, &[older_page]),
            Ok(Choice::Older {
                at: 0,
                variant: older,
                lights: older_lights
            })
        );
        assert_eq!(
            choose(m, &[newer_page]),
            Ok(Choice::Newer {
                at: 0,
                lights: m.lights
            })
        );
        // Both, or neither: left alone (question 13, 7.1 step 2).
        assert!(choose(m, &[older_page, newer_page]).is_err());
        assert!(choose(m, &[(0x0001, 0x0002)]).is_err());
    }
}

#[test]
fn headsets_take_their_vendor_collections() {
    // corsair-headsets.md 2.1: the FF42 pair, requests on FF42:0001; FF58 (the
    // HS80 RGB Wireless receiver's report 58) is never a candidate.
    let collections = [
        (0x000C, 0x0001),
        (PAGE_NEWER, 0x0001),
        (PAGE_NEWER, 0x0002),
        (0xFF58, 0x0001),
    ];
    for pid in [0x0A69, 0x0A3D, 0x0A6B, 0x2A08, 0x0A64] {
        assert_eq!(
            choose(model(pid), &collections),
            Ok(Choice::Report02 {
                candidates: vec![1]
            }),
            "{pid:04x}"
        );
    }
    // Without the pair: left alone, whatever other vendor page it has.
    for collections in [
        &[(0x000C, 0x0001)][..],
        &[(PAGE_NEWER, 0x0001)],
        &[(PAGE_NEWER, 0x0002)],
        &[(0xFF58, 0x0001), (0xFF13, 0x0001), (0xFFC0, 0x0001)],
    ] {
        let e = choose(model(0x0A69), collections).unwrap_err();
        assert!(e.contains("FF42:0001 and FF42:0002"), "{e}");
        assert!(e.contains("any of its USB interfaces"), "{e}");
    }
    // The Void family: FFC5, usage 01 only.
    assert_eq!(
        choose(model(0x0A14), &[(0x000C, 0x0001), (PAGE_VOID, 0x0001)]),
        Ok(Choice::Void { at: 1 })
    );
    assert!(choose(model(0x0A14), &[(PAGE_VOID, 0x0002)]).is_err());
}

#[test]
fn report_lengths_come_from_the_report_descriptor() {
    // FF42, 64 bytes in and out, no report id.
    let newer64 = [
        0x06, 0x42, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x75, 0x08, 0x95, 0x40, 0x09, 0x01, 0x81, 0x02,
        0x09, 0x01, 0x91, 0x02, 0xC0,
    ];
    assert_eq!(newer_len(&newer64), Ok(64));
    // 1024 bytes.
    let newer1024 = [
        0x06, 0x42, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x75, 0x08, 0x96, 0x00, 0x04, 0x09, 0x01, 0x81,
        0x02, 0x09, 0x01, 0x91, 0x02, 0xC0,
    ];
    assert_eq!(newer_len(&newer1024), Ok(1024));
    // Another page's output report isn't the newer protocol's.
    let other = [
        0x06, 0xC2, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x75, 0x08, 0x95, 0x40, 0x09, 0x01, 0x91, 0x02,
        0xC0,
    ];
    assert!(newer_len(&other).is_err());
    // Report 02 of a headset: 63 bytes after the id.
    let report02 = [
        0x06, 0x42, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x85, 0x02, 0x75, 0x08, 0x95, 0x3F, 0x09, 0x01,
        0x81, 0x02, 0x09, 0x01, 0x91, 0x02, 0xC0,
    ];
    assert_eq!(output_len(&report02, 0x02, |p| p >= 0xFF00), Ok(Some(63)));
    assert_eq!(output_len(&report02, 0x00, |p| p >= 0xFF00), Ok(None));
    // The Void family's reports, with their ids.
    let void = [
        0x06, 0xC5, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x85, 0xC8, 0x75, 0x08, 0x95, 0x02, 0x09, 0x01,
        0x91, 0x02, 0x85, 0xCB, 0x95, 0x13, 0x09, 0x01, 0x91, 0x02, 0x85, 0xC9, 0x95, 0x01, 0x09,
        0x01, 0x91, 0x02, 0x85, 0x64, 0x95, 0x04, 0x09, 0x01, 0x81, 0x02, 0xC0,
    ];
    assert_eq!(void_lens(&void, 2), Ok(VOID_LENS));
}

// ---- Section 9: layouts ----

#[test]
fn every_lit_model_has_a_sound_layout() {
    let regions = [
        Region::Ansi,
        Region::Iso,
        Region::Abnt,
        Region::Jis,
        Region::Korean,
    ];
    for m in MODELS {
        let mut shown = vec![(m.link, m.lights)];
        if let Link::Either {
            older,
            older_lights,
        } = m.link
        {
            shown = vec![
                (
                    Link::Older {
                        interface: 1,
                        variant: older,
                    },
                    older_lights,
                ),
                (Link::Newer { resource: None }, m.lights),
            ];
        }
        for (link, lights) in shown {
            for region in regions {
                let Some(lamps) = Lamps::of(lights, region, "x") else {
                    continue;
                };
                let n = lamps.index.len();
                assert!(n > 0, "{}", m.name);
                assert_eq!(lamps.zone.led_count, n);
                assert_eq!(lamps.zone.led_names.len(), n);
                let mut index = lamps.index.clone();
                index.sort_unstable();
                index.dedup();
                assert_eq!(index.len(), n, "{} has an index twice ({region:?})", m.name);
                let mut names = lamps.zone.led_names.clone();
                names.sort();
                names.dedup();
                assert_eq!(names.len(), n, "{} has a name twice ({region:?})", m.name);
                if let ZoneLayout::Points { points } = &lamps.zone.layout {
                    assert_eq!(points.len(), n);
                    for p in points {
                        assert!(
                            p.iter().all(|v| (0.0..=1.0).contains(v)),
                            "{}: {p:?}",
                            m.name
                        );
                    }
                }
                // Every LED has a place in the device's frame.
                let max = usize::from(*lamps.index.iter().max().unwrap());
                match (link, lights) {
                    (Link::Older { variant, .. }, _) => match variant {
                        Older::Full | Older::Red => assert!(max < older::PLANE, "{}", m.name),
                        Older::Nine | Older::NineRed => {
                            assert!(max < older::NINE_LEDS, "{}", m.name)
                        }
                        Older::Zones3 => assert!(max < 3),
                        Older::Mouse(sent) => {
                            for i in &lamps.index {
                                assert!(
                                    sent.contains(&(*i as u8)),
                                    "{}: zone {i} isn't sent",
                                    m.name
                                );
                            }
                        }
                        Older::Pad(count) => assert!(max < usize::from(count)),
                        Older::Wireless => panic!("{} is lit as battery-only", m.name),
                    },
                    (_, Lights::NewerKeys { slots, .. }) => {
                        assert!(
                            max < usize::from(slots.unwrap_or(NEWER_BASE_SLOTS)),
                            "{}",
                            m.name
                        );
                    }
                    (_, Lights::MappedKeys { slots, .. }) => {
                        assert!(max < usize::from(slots), "{}", m.name);
                    }
                    (_, Lights::Leds(names)) => assert!(max < names.len()),
                    (_, Lights::WithMuteLight(names)) => assert!(max < names.len()),
                    (_, Lights::Padded { names, slots }) => {
                        assert!(max < names.len() && names.len() < usize::from(slots));
                    }
                    _ => panic!("{}: unexpected lights", m.name),
                }
            }
        }
    }
}

#[test]
fn older_key_map_samples() {
    let k95 = Lamps::of(model(0x1B11).lights, Region::Ansi, "Keys").unwrap();
    let at = |lamps: &Lamps, name: &str| {
        let k = lamps.zone.led_names.iter().position(|n| n == name).unwrap();
        lamps.index[k]
    };
    assert_eq!(at(&k95, "Esc"), 0x00);
    assert_eq!(at(&k95, "Win lock"), 0x08);
    assert_eq!(at(&k95, "MR"), 0x0B);
    assert_eq!(at(&k95, "G11"), 0x3B);
    assert_eq!(at(&k95, "G18"), 0x8F);
    assert_eq!(at(&k95, "KP Enter"), 0x8C);
    assert_eq!(at(&k95, "Right Win"), 0x65);
    let platinum = Lamps::of(model(0x1B2D).lights, Region::Ansi, "Keys").unwrap();
    assert_eq!(at(&platinum, "Light bar 1"), 0x90);
    assert_eq!(at(&platinum, "Light bar 19"), 0x9D);
    assert_eq!(at(&platinum, "Profile"), 0x7D);
    assert_eq!(at(&platinum, "G6"), 0x46);
    let mk2 = Lamps::of(model(0x1B49).lights, Region::Ansi, "Keys").unwrap();
    assert_eq!(at(&mk2, "Logo left"), 0x2F);
    assert_eq!(at(&mk2, "Logo right"), 0x3B);
    let strafe = Lamps::of(model(0x1B20).lights, Region::Ansi, "Keys").unwrap();
    assert_eq!(at(&strafe, "Fn"), 0x65);
    assert_eq!(at(&strafe, "Logo"), 0x7D);
    // The K65 boards: no keypad, volume keys at Stop and Previous.
    let k65 = Lamps::of(model(0x1B37).lights, Region::Ansi, "Keys").unwrap();
    assert_eq!(at(&k65, "Volume up"), 0x20);
    assert_eq!(at(&k65, "Volume down"), 0x2C);
    assert!(!k65.zone.led_names.iter().any(|n| n == "KP 0"));
}

#[test]
fn newer_key_map_samples() {
    let k100 = Lamps::of(model(0x1B7C).lights, Region::Ansi, "Keys").unwrap();
    let at = |lamps: &Lamps, name: &str| {
        let k = lamps.zone.led_names.iter().position(|n| n == name).unwrap();
        lamps.index[k]
    };
    assert_eq!(at(&k100, "Esc"), 41);
    assert_eq!(at(&k100, "F1"), 58);
    assert_eq!(at(&k100, "1"), 30);
    assert_eq!(at(&k100, "A"), 4);
    assert_eq!(at(&k100, "Menu"), 0x65);
    assert_eq!(at(&k100, "Win lock"), 1);
    assert_eq!(at(&k100, "Left Ctrl"), 105);
    assert_eq!(at(&k100, "Right Win"), 112);
    assert_eq!(at(&k100, "Fn"), 122);
    assert_eq!(at(&k100, "G1"), 131);
    assert_eq!(at(&k100, "Ring 1"), 189);
    assert_eq!(at(&k100, "Logo right"), 192);
    // A 123-slot board stops at Fn; a TKL has no keypad, a mini no F keys.
    let k60 = Lamps::of(model(0x1BA0).lights, Region::Ansi, "Keys").unwrap();
    assert!(k60.index.iter().all(|&i| i < 123));
    let tkl = Lamps::of(model(0x1B73).lights, Region::Ansi, "Keys").unwrap();
    assert!(!tkl.zone.led_names.iter().any(|n| n == "KP 0"));
    assert!(tkl.zone.led_names.iter().any(|n| n == "F1"));
    let mini = Lamps::of(model(0x1BAF).lights, Region::Ansi, "Keys").unwrap();
    assert!(
        !mini
            .zone
            .led_names
            .iter()
            .any(|n| n == "F1" || n == "Up" || n == "KP 0")
    );
    assert!(mini.zone.led_names.iter().any(|n| n == "Esc"));
    // The 65 % board has the arrows and three keys above them, the 75 % one everything
    // but what is on its Fn layer (corsair-keyboard-keys.md 2.7).
    let between = |pid: u16| {
        let lamps = Lamps::of(model(pid).lights, Region::Ansi, "Keys").unwrap();
        let at = |i: &u16| (0x3A..=0x63).contains(i);
        lamps.index.into_iter().filter(at).collect::<Vec<_>>()
    };
    assert_eq!(between(0x1BD7), [0x4B, 0x4C, 0x4E, 0x4F, 0x50, 0x51, 0x52]);
    let f_keys_and_all = (0x3A..=0x52).filter(|i| ![0x46, 0x47, 0x48, 0x49, 0x4D].contains(i));
    assert_eq!(between(0x2B10), f_keys_and_all.collect::<Vec<u16>>());
    // JIS keys only on JIS.
    let jis = Lamps::of(model(0x1B7C).lights, Region::Jis, "Keys").unwrap();
    assert!(jis.zone.led_names.iter().any(|n| n == "Ro"));
    // The international keys of 2.12.
    assert_eq!(at(&jis, "Yen"), 117);
    assert_eq!(at(&jis, "Muhenkan"), 119);
    let abnt = Lamps::of(model(0x1B7C).lights, Region::Abnt, "Keys").unwrap();
    assert_eq!(at(&abnt, "/ (ABNT)"), 115);
    assert!(!abnt.zone.led_names.iter().any(|n| n == "Yen"));
    assert!(!k100.zone.led_names.iter().any(|n| n == "Ro"));
}

#[test]
fn boards_with_unknown_slot_counts_say_so() {
    let mut replies = cable_open_replies();
    replies.insert(3, reply64(&[0x08, 0x02, 0x00, 0x01]));
    let (dev, _, notes, _) = newer_device(0x1BC7, S64, &replies);
    assert_eq!(notes.len(), 1);
    assert!(notes[0].contains("123"));
    assert!(dev.zones()[0].led_count > 60);
}

// ---- Section 8: timing ----

#[test]
fn timing_follows_section_8() {
    let t = Timing::REAL;
    assert_eq!(t.setup, Duration::from_millis(10));
    assert_eq!(t.settle, Duration::from_millis(30));
    assert_eq!(t.planes, Duration::from_micros(1800));
    assert_eq!(t.nine, Duration::from_micros(3700));
    assert_eq!(t.older_reply, Duration::from_secs(1));
    assert_eq!(t.older_retry, Duration::from_millis(100));
    assert_eq!(t.frame_reply, Duration::from_millis(100));
    assert_eq!(t.headset_reply, Duration::from_secs(1));
    assert_eq!(t.id_retry, Duration::from_millis(120));
    // corsair-headsets.md section 8.
    assert_eq!(t.prefix_reply, Duration::from_millis(300));
    assert_eq!(t.headset_settle, Duration::from_secs(1));
    assert_eq!(FPS, 30.0);
    // 7.12.
    assert_eq!(t.board_reply, Duration::from_secs(3));
    assert_eq!(t.makr_reply, Duration::from_secs(6));
    assert_eq!(t.reply, Duration::from_millis(500));
    assert_eq!(BOARD_FPS, 20.0);
}

#[test]
fn keepalives_follow_section_7() {
    let (dev, _, _, _) = newer_device(0x1B70, S64, &cable_open_replies());
    assert_eq!(dev.capabilities().keepalive_ms, Some(20_000));
    let (dev, _, _) = older_device(0x1B33, &[g1_reply()]);
    assert_eq!(dev.capabilities().keepalive_ms, None);
}

/// Whether `why` names a chapter of a protocol description ("section 4.8"), which
/// only the log may.
fn cites_a_section(why: &str) -> bool {
    why.match_indices("section ").any(|(i, m)| why[i + m.len()..].starts_with(|c: char| c.is_ascii_digit()))
}

#[test]
fn reasons_for_leaving_a_device_alone_name_no_chapter() {
    assert!(cites_a_section("no C9 report (section 4.8)") && !cites_a_section("a section of it"));
    let reasons = [
        newer_len(&[]).unwrap_err(),
        model_for(VID, CLOSED[0], None).unwrap_err(),
        super::left_alone("it doesn't answer the way this model should (section 7.12)"),
    ];
    for why in &reasons {
        assert!(!cites_a_section(why), "{why}");
    }
    assert!(reasons[1].contains("never opens"), "{}", reasons[1]);
}
