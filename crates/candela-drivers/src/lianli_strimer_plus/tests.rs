//! Tests from the reports lian-li-linux sends to the Strimer Plus and the replies it
//! reads (commit 09b7ffecc8, `crates/lianli-devices/src/strimer_plus.rs`; MIT
//! licence, Copyright (c) 2026 sgtaziz, see the module docs of `super`).

use super::protocol::{self, LEDS_PER_PORT, Out};
use super::*;
use crate::hid_util::MockIo;
use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

fn test_info() -> DeviceInfo {
    DeviceInfo {
        id: "lianli_strimer_plus:test".into(),
        name: "test".into(),
        vendor: "Lian Li".into(),
        kind: DeviceKind::LedStrip,
        driver: DRIVER.into(),
        location: "mock".into(),
        serial: None,
        firmware: None,
        product: None,
    }
}

/// A link on `mock` without pauses.
fn link(mock: &MockIo) -> Link<MockIo> {
    Link {
        io: mock.clone(),
        ports: protocol::MAX_PORTS,
        gap: Duration::ZERO,
        sleep: |_| {},
    }
}

/// The firmware reply of a Strimer Plus with fine-tune byte `fine`.
fn firmware_reply(fine: u8) -> Vec<u8> {
    let mut r = vec![0u8; 65];
    r[..6].copy_from_slice(&[0xE0, 0xE0, 0x52, 0xFF, 0x40, fine]);
    r
}

fn ports_reply(n: u8) -> Vec<u8> {
    let mut r = vec![0u8; 65];
    r[..2].copy_from_slice(&[0xE0, n]);
    r
}

/// A controller whose second channel has `second` strips, opened on a mock, the log
/// cleared.
fn strimer(second: u8) -> (Strimer<MockIo>, MockIo) {
    let mock = MockIo::new();
    mock.push_input_reply(firmware_reply(0x13));
    mock.push_input_reply(ports_reply(second));
    let s = Strimer::open(link(&mock), test_info());
    mock.clear();
    (s, mock)
}

fn feature(b: &[u8]) -> (bool, Vec<u8>) {
    (true, b.to_vec())
}

fn effect(port: u8) -> (bool, Vec<u8>) {
    feature(&[0xE0, 0x10 | port, 0x01, 0x00, 0x00, 0x00])
}

/// A strip's colours as the controller gets them: R, B, G per LED, black up to 27.
fn report(port: u8, leds: &[Rgb]) -> (bool, Vec<u8>) {
    let mut b = vec![0xE0, 0x30 | port];
    for c in leds {
        b.extend([c.r, c.b, c.g]);
    }
    b.resize(2 + LEDS_PER_PORT * 3, 0);
    (false, b)
}

const RED: Rgb = Rgb::new(255, 0, 0);
const GREEN: Rgb = Rgb::new(0, 255, 0);
const BLUE: Rgb = Rgb::new(0, 0, 255);

#[test]
fn the_table_has_the_controller_on_its_first_interface_experimental() {
    assert_eq!(SUPPORTED.len(), 1);
    let e = SUPPORTED[0];
    assert_eq!((e.vid, e.pid), (0x0CF2, Some(0xA200)));
    assert_eq!((e.interface, e.usage_page, e.usage), (None, None, None));
    assert!(e.experimental && e.driver == DRIVER);
}

#[test]
fn opening_asks_for_the_firmware_and_the_second_channels_strips() {
    let mock = MockIo::new();
    mock.push_input_reply(firmware_reply(0x13));
    mock.push_input_reply(ports_reply(4));
    let s = Strimer::open(link(&mock), test_info());
    assert_eq!(
        mock.features(),
        [vec![0xE0, 0x50, 0x00], vec![0xE0, 0x50, 0x01]]
    );
    assert_eq!(mock.input_requests(), 2);
    assert!(mock.writes().is_empty());
    assert_eq!(s.info.firmware.as_deref(), Some("v2.0"));
    assert_eq!(s.ports, 10);
    let names: Vec<&str> = s.zones().iter().map(|z| z.name.as_str()).collect();
    assert_eq!(names.first(), Some(&"Port 1"));
    assert_eq!(names.last(), Some(&"Port 10"));
    // Six strips of 20 on the 24-pin cable, then the GPU cable's of 27.
    let leds: Vec<usize> = s.zones().iter().map(|z| z.led_count).collect();
    assert_eq!(leds, [20, 20, 20, 20, 20, 20, 27, 27, 27, 27]);
    // No answers: six strips on the second channel, no version.
    let quiet = MockIo::new();
    let s = Strimer::open(link(&quiet), test_info());
    assert_eq!((s.ports, s.info.firmware.clone()), (12, None));
    assert_eq!(s.total_leds(), 6 * 20 + 6 * 27);
}

#[test]
fn the_firmware_and_strip_count_replies_are_read_as_lian_li_linux_does() {
    assert_eq!(
        protocol::parse_firmware(&firmware_reply(0x13)).as_deref(),
        Some("v2.0")
    );
    assert_eq!(
        protocol::parse_firmware(&firmware_reply(0x24)).as_deref(),
        Some("v3.1")
    );
    assert_eq!(
        protocol::parse_firmware(&firmware_reply(0x0A)),
        None,
        "fine-tune digit over 9"
    );
    assert_eq!(
        protocol::parse_firmware(&firmware_reply(0x00)).as_deref(),
        Some("v0.7")
    );
    let mut other = firmware_reply(0x13);
    other[2] = 0x53;
    assert_eq!(protocol::parse_firmware(&other), None, "another product");
    assert_eq!(protocol::parse_firmware(&[0xE0, 0xE0]), None);
    assert_eq!(protocol::parse_ports(&ports_reply(6)), Some(6));
    assert_eq!(protocol::parse_ports(&ports_reply(5)), None);
    assert_eq!(protocol::parse_ports(&[0xE0]), None);
}

#[test]
fn each_changed_strip_gets_the_static_effect_and_its_colours_then_every_strip_is_enabled() {
    let (mut s, mock) = strimer(4);
    let mut frame = vec![RED; s.total_leds()];
    frame[20..40].fill(GREEN);
    frame[23] = BLUE;
    s.start().unwrap();
    s.write_frame(&frame).unwrap();
    let wire = mock.sequence();
    assert_eq!(wire.len(), 10 * 2 + 1);
    assert_eq!(wire[0], effect(0));
    assert_eq!(wire[1], report(0, &[RED; 20]));
    assert_eq!(wire[2], effect(1));
    let mut second = [GREEN; 20];
    second[3] = BLUE;
    assert_eq!(wire[3], report(1, &second), "one colour per LED");
    assert_eq!(wire[19], report(9, &[RED; LEDS_PER_PORT]));
    // Strips 1-6 and 7-10.
    assert_eq!(wire[20], feature(&[0xE0, 0x2C, 0x03, 0xFF]));

    mock.clear();
    s.write_frame(&frame).unwrap();
    assert!(mock.sequence().is_empty(), "nothing changed");
    let last_strip = frame.len() - LEDS_PER_PORT;
    frame[last_strip] = BLUE;
    s.write_frame(&frame).unwrap();
    let mut last = [RED; LEDS_PER_PORT];
    last[0] = BLUE;
    assert_eq!(
        mock.sequence(),
        [
            effect(9),
            report(9, &last),
            feature(&[0xE0, 0x2C, 0x03, 0xFF])
        ]
    );
}

#[test]
fn a_still_frame_written_again_sends_every_strip_and_stop_sends_nothing() {
    let (mut s, mock) = strimer(6);
    let frame = vec![RED; s.total_leds()];
    s.write_frame(&frame).unwrap();
    mock.clear();
    s.forget_shown();
    s.write_frame(&frame).unwrap();
    assert_eq!(mock.sequence().len(), 12 * 2 + 1);
    assert_eq!(mock.sequence()[24], feature(&[0xE0, 0x2C, 0x0F, 0xFF]));
    mock.clear();
    s.stop().unwrap();
    assert!(mock.sequence().is_empty());
    assert!(s.write_frame(&[RED; 3]).is_err());
    assert!(
        mock.sequence().is_empty(),
        "a frame of the wrong size sends nothing"
    );
}

#[test]
fn every_report_is_followed_by_lian_li_linuxs_pause() {
    thread_local! {
        static SLEPT: RefCell<Vec<Duration>> = const { RefCell::new(Vec::new()) };
    }
    fn record(d: Duration) {
        SLEPT.with(|s| s.borrow_mut().push(d));
    }
    let (mut s, mock) = strimer(6);
    s.link.gap = PACKET_GAP;
    s.link.sleep = record;
    s.write_frame(&vec![GREEN; s.total_leds()]).unwrap();
    let sent = mock.sequence().len();
    SLEPT.with(|s| assert_eq!(*s.borrow(), vec![Duration::from_millis(40); sent]));
}

/// A mock that never answers a request for an input report, and how long each may take.
struct Silent {
    inner: MockIo,
    asked: Arc<Mutex<Vec<Duration>>>,
}

impl HidIo for Silent {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        self.inner.write(data)
    }
    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        self.inner.read_timeout(buf, timeout_ms)
    }
    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        self.inner.send_feature_report(data)
    }
    fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        self.inner.get_feature_report(buf)
    }
    fn get_input_report_within(&mut self, _: &mut [u8], timeout: Duration) -> DeviceResult<usize> {
        self.asked.lock().unwrap().push(timeout);
        Err(DeviceError::Timeout)
    }
}

#[test]
fn a_silent_controller_holds_the_opening_up_for_at_most_its_limit() {
    let asked = Arc::default();
    let io = Silent { inner: MockIo::new(), asked: Arc::clone(&asked) };
    let quiet = Link { io, ports: protocol::MAX_PORTS, gap: Duration::ZERO, sleep: |_| {} };
    assert_eq!(Strimer::open(quiet, test_info()).ports, 12);
    assert_eq!(*asked.lock().unwrap(), [Duration::from_millis(50); 2]);
}

#[test]
fn white_is_sent_at_half_brightness_and_plain_colours_whole() {
    let (mut s, mock) = strimer(6);
    s.write_frame(&vec![Rgb::new(255, 255, 255); s.total_leds()]).unwrap();
    let sent: usize = mock
        .writes()
        .iter()
        .flat_map(|b| b[2..].chunks(3).map(<[u8]>::to_vec).collect::<Vec<_>>())
        .filter(|led| *led != [0, 0, 0])
        .inspect(|led| assert_eq!(*led, [127, 127, 127]))
        .count();
    assert_eq!(sent, s.total_leds());
    mock.clear();
    s.write_frame(&vec![RED; s.total_leds()]).unwrap();
    assert_eq!(mock.writes()[0][2..5], [255, 0, 0]);
}

#[test]
fn the_frame_rate_is_what_the_pauses_leave() {
    for (second, fps) in [(4, 1.19), (6, 1.0)] {
        let caps = serde_json::to_value(strimer(second).0.capabilities()).unwrap();
        assert!((caps["output"]["max_fps"].as_f64().unwrap() - fps).abs() < 0.01, "{caps}");
    }
}

/// Every report the driver can build for a controller with `ports` strips, colours
/// aside.
fn buildable(ports: u8) -> HashSet<Vec<u8>> {
    let mut known = HashSet::new();
    known.insert(protocol::firmware_request().to_vec());
    known.insert(protocol::ports_request().to_vec());
    known.insert(protocol::enable(protocol::all_ports(ports)).to_vec());
    for p in 0..ports {
        known.insert(protocol::static_effect(p).to_vec());
    }
    known
}

#[test]
fn the_allow_list_lets_through_only_what_the_driver_builds() {
    for ports in [10, 12] {
        let known = buildable(ports);
        for b in &known {
            assert!(
                protocol::allowed(ports, Out::Feature(b)).is_ok(),
                "{b:02X?}"
            );
        }
        // Feature reports of the driver's lengths with every command byte: every
        // second byte after the command bytes the driver uses (`10`-`2F`, `50`), a
        // spread after the others, and a spread of the rest. Only what it builds
        // passes.
        let args = [0x00, 0x01, 0x02, 0x03, 0x0F, 0x40, 0xFE, 0xFF];
        let all: Vec<u8> = (0..=255u8).collect();
        let spread: Vec<u8> = (0..=255u8).step_by(17).chain([0x01, 0x40]).collect();
        for b1 in 0..=255u8 {
            let seconds = if (0x10..=0x2F).contains(&b1) || b1 == 0x50 {
                &all
            } else {
                &spread
            };
            for &b2 in seconds {
                let three = [0xE0, b1, b2];
                let ok = protocol::allowed(ports, Out::Feature(&three)).is_ok();
                assert_eq!(ok, known.contains(&three[..]), "{three:02X?}");
                for &b3 in &args {
                    let four = [0xE0, b1, b2, b3];
                    let ok = protocol::allowed(ports, Out::Feature(&four)).is_ok();
                    assert_eq!(ok, known.contains(&four[..]), "{four:02X?}");
                    for b4 in [0x00, 0x01] {
                        let six = [0xE0, b1, b2, b3, b4, 0x00];
                        let ok = protocol::allowed(ports, Out::Feature(&six)).is_ok();
                        assert_eq!(ok, known.contains(&six[..]), "{six:02X?}");
                    }
                }
            }
        }
        // Colour reports: only whole strips the controller has, as output reports.
        for b1 in 0..=255u8 {
            let mut b = vec![0xE0, b1];
            b.resize(2 + LEDS_PER_PORT * 3, 0x55);
            let ok = protocol::allowed(ports, Out::Output(&b)).is_ok();
            assert_eq!(ok, (b1 & 0xF0) == 0x30 && (b1 & 0x0F) < ports, "{b1:02X}");
            assert!(protocol::allowed(ports, Out::Feature(&b)).is_err());
        }
    }
}

#[test]
fn what_the_source_can_send_and_candela_never_does_is_refused() {
    let refused = |b: &[u8]| protocol::allowed(12, Out::Feature(b)).is_err();
    // Motherboard ARGB sync and the empty enable it goes with.
    assert!(refused(&[0xE0, 0x10, 0x40, 0x01, 0x00, 0x00]));
    assert!(refused(&[0xE0, 0x10, 0x40, 0x00, 0x00, 0x00]));
    assert!(refused(&[0xE0, 0x2C, 0x00, 0x00]));
    // Single-strip enables (the end of merged lighting), other enable sets.
    assert!(refused(&[0xE0, 0x20, 0x00, 0x00]));
    assert!(refused(&[0xE0, 0x25, 0x00, 0x00]));
    assert!(refused(&[0xE0, 0x2C, 0x00, 0x3F]));
    assert!(refused(&[0xE0, 0x2C, 0x00, 0x01]));
    // Every other effect (off, breathing, the rainbows, the moving and "complete"
    // effects), other speeds, a direction, other brightness levels and off.
    for mode in [0, 2, 4, 5, 24, 28, 32, 33, 36, 41, 43] {
        assert!(
            refused(&[0xE0, 0x10, mode, 0x00, 0x00, 0x00]),
            "mode {mode}"
        );
    }
    for speed in [1, 2, 254, 255] {
        assert!(
            refused(&[0xE0, 0x10, 0x01, speed, 0x00, 0x00]),
            "speed {speed}"
        );
    }
    assert!(refused(&[0xE0, 0x10, 0x01, 0x00, 0x01, 0x00]));
    for brightness in [1, 2, 3, 4, 255] {
        assert!(
            refused(&[0xE0, 0x10, 0x01, 0x00, 0x00, brightness]),
            "brightness {brightness}"
        );
    }
    // A strip the controller doesn't have, as effect or colours, and a palette of six
    // colours instead of a strip's 27 (which `colors` would fill up).
    assert!(protocol::allowed(10, Out::Feature(&protocol::static_effect(10))).is_err());
    assert!(protocol::allowed(10, Out::Output(&protocol::colors(11, &[RED; 27]))).is_err());
    assert!(protocol::allowed(12, Out::Output(&protocol::colors(0, &[RED; 6])[..2 + 6 * 3])).is_err());
    assert!(protocol::allowed(12, Out::Output(&protocol::colors(0, &[RED; 28]))).is_err());
    // Requests only as features.
    assert!(protocol::allowed(12, Out::Output(&protocol::firmware_request())).is_err());
}

#[test]
fn a_refused_report_never_reaches_the_controller() {
    let mock = MockIo::new();
    let mut l = link(&mock);
    l.ports = 10;
    assert!(matches!(
        l.send(Out::Feature(&[0xE0, 0x10, 0x40, 0x01, 0x00, 0x00])),
        Err(DeviceError::Protocol(_))
    ));
    assert!(
        l.send(Out::Output(&protocol::colors(10, &[RED; 27])))
            .is_err()
    );
    assert!(mock.sequence().is_empty());
}
