//! Tests from the packets lian-li-linux sends to the Galahad II Trinity and the
//! replies it reads (commit 09b7ffecc8,
//! `crates/lianli-devices/src/galahad2_trinity.rs`; MIT licence, Copyright (c) 2026
//! sgtaziz, see the module docs of `super`).

use super::protocol::{self, FAN_MIN, PACKET_LEN, PUMP_FLOOR};
use super::*;
use crate::hid_util::{MockIo, pulled};
use crate::lianli_kept::LARGE_RISE;
use candela_core::FanKind;
use serde_json::json;
use std::collections::HashSet;

fn test_info() -> DeviceInfo {
    DeviceInfo {
        id: "lianli_galahad2_trinity:test".into(),
        name: "test".into(),
        vendor: "Lian Li".into(),
        kind: DeviceKind::Cooler,
        driver: DRIVER.into(),
        location: "mock".into(),
        serial: None,
        firmware: None,
        product: None,
    }
}

/// A packet as the AIO gets it or answers: `01 cmd 00 00 00 len data…`, 64 bytes.
fn packet(cmd: u8, data: &[u8]) -> Vec<u8> {
    let mut r = vec![0u8; PACKET_LEN];
    r[0] = 0x01;
    r[1] = cmd;
    r[5] = data.len() as u8;
    r[6..6 + data.len()].copy_from_slice(data);
    r
}

/// The handshake's reply: fan then pump speed. Its length byte doesn't matter.
fn handshake_reply(fans: u16, pump: u16) -> Vec<u8> {
    let [f1, f2] = fans.to_be_bytes();
    let [p1, p2] = pump.to_be_bytes();
    packet(0x81, &[f1, f2, p1, p2])
}

/// The AIO opened on a mock that answered the firmware request, the log cleared.
fn aio() -> (Trinity<MockIo>, MockIo) {
    let mock = MockIo::new();
    mock.push_reply(packet(0x86, b"N9,01,HS,SQ,LG2T,V1.1"));
    mock.push_reply(packet(0x86, b"Jan 30 2024"));
    let aio = Trinity::open(mock.clone(), test_info(), 0);
    mock.clear();
    (aio, mock)
}

fn pump(source: u8, duty: u8) -> Vec<u8> {
    packet(0x8A, &[source, duty])
}

fn fans(source: u8, duty: u8) -> Vec<u8> {
    packet(0x8B, &[source, duty])
}

fn pump_light(scope: u8, c: Rgb) -> Vec<u8> {
    let mut d = [0u8; 19];
    d[..4].copy_from_slice(&[scope, 3, 4, 2]);
    d[4..7].copy_from_slice(&[c.r, c.g, c.b]);
    packet(0x83, &d)
}

fn fan_light(c: Rgb) -> Vec<u8> {
    let mut d = [0u8; 20];
    d[..3].copy_from_slice(&[3, 4, 2]);
    d[3..6].copy_from_slice(&[c.r, c.g, c.b]);
    d[19] = 24;
    packet(0x85, &d)
}

/// A frame of one colour for the inner ring, the outer ring and the fans.
fn frame(inner: Rgb, outer: Rgb, fans: Rgb) -> Vec<Rgb> {
    let mut f = vec![inner; INNER_LEDS];
    f.extend([outer; OUTER_LEDS]);
    f.extend([fans; 24]);
    f
}

const RED: Rgb = Rgb::new(255, 0, 0);
const GREEN: Rgb = Rgb::new(0, 255, 0);
const BLUE: Rgb = Rgb::new(0, 0, 255);

#[test]
fn the_table_has_both_variants_on_their_vendor_interface_experimental() {
    let pids: Vec<u16> = SUPPORTED.iter().map(|e| e.pid.unwrap()).collect();
    assert_eq!(pids, [0x7371, 0x7373]);
    for e in SUPPORTED {
        assert!(
            e.experimental && e.vid == 0x0416 && e.usage_page == Some(0xFF1B) && e.driver == DRIVER
        );
    }
}

#[test]
fn opening_reads_the_firmware_version_and_sets_nothing() {
    let mock = MockIo::new();
    mock.push_reply(packet(0x86, b"N9,01,HS,SQ,LG2T,V1.1"));
    mock.push_reply(packet(0x86, b"Jan 30 2024"));
    let aio = Trinity::open(mock.clone(), test_info(), 0);
    assert_eq!(mock.writes(), [packet(0x86, &[])]);
    assert_eq!(aio.info.firmware.as_deref(), Some("N9,01,HS,SQ,LG2T,V1.1"));
    let zones: Vec<(&str, usize)> = aio
        .zones()
        .iter()
        .map(|z| (z.name.as_str(), z.led_count))
        .collect();
    assert_eq!(
        zones,
        [
            ("Pump head · inner ring", 8),
            ("Pump head · outer ring", 12),
            ("Fans", 24)
        ]
    );
    // An AIO that doesn't answer opens all the same, without a version.
    let quiet = MockIo::new();
    assert_eq!(Trinity::open(quiet, test_info(), 0).info.firmware, None);
}

#[test]
fn the_channels_keep_the_floors_and_the_fans_cant_be_handed_back() {
    let (aio, _) = aio();
    let ch = aio.fan_channels();
    assert_eq!(
        (ch[0].id.as_str(), ch[0].kind, ch[0].floor),
        (PUMP, FanKind::Pump, Some(30.0))
    );
    assert!(ch[0].can_hand_back);
    assert_eq!(
        (ch[1].id.as_str(), ch[1].kind, ch[1].min_duty),
        (FANS, FanKind::Fan, 10.0)
    );
    assert!(!ch[1].can_hand_back);
    assert!(ch.iter().all(|c| c.keeps_without_power), "their exit speed at a shutdown");
    assert_eq!((PUMP_FLOOR, FAN_MIN), (30, 10));
}

#[test]
fn speeds_go_out_once_never_below_the_floors() {
    let (mut aio, mock) = aio();
    aio.set_fan(PUMP, FanSet::Duty(10.0)).unwrap();
    aio.set_fan(FANS, FanSet::Duty(0.0)).unwrap();
    assert_eq!(mock.writes(), [pump(0, 30), fans(0, 10)]);
    mock.clear();
    aio.set_fan(PUMP, FanSet::Duty(29.0)).unwrap();
    aio.set_fan(FANS, FanSet::Duty(10.4)).unwrap();
    assert!(mock.writes().is_empty(), "the same duties again");
    aio.set_fan(PUMP, FanSet::Duty(30.0 + f32::from(LARGE_RISE)))
        .unwrap();
    aio.set_fan(FANS, FanSet::Duty(f32::NAN)).unwrap();
    assert_eq!(
        mock.writes(),
        [pump(0, 30 + LARGE_RISE), fans(0, 100)],
        "large rises at once"
    );
    mock.clear();
    aio.set_fan(PUMP, FanSet::Duty(35.0)).unwrap();
    assert!(mock.writes().is_empty(), "a small fall waits");
    aio.set_fan(PUMP, FanSet::Hardware).unwrap();
    assert_eq!(
        mock.writes(),
        [pump(1, 100)],
        "the pump goes back to the motherboard header"
    );
    assert!(aio.set_fan(FANS, FanSet::Hardware).is_err());
    assert!(aio.set_fan("port1", FanSet::Duty(50.0)).is_err());
}

/// What the emergency service does with an AIO it opened afresh (never started): the
/// pump at full speed or handed back, the fans at full speed, the readings, the
/// release. Both go out at once, then the handshake for the speeds; nothing else.
#[test]
fn the_emergency_service_rescues_both_with_one_set() {
    for (set, source) in [(FanSet::Duty(100.0), 0), (FanSet::Hardware, 1)] {
        let (mut aio, mock) = aio();
        assert!(aio.fan_channels().iter().all(|c| c.rescued_by == candela_core::RescueBy::OneSet));
        let done = aio.rescue_fans(&[(PUMP.to_string(), set), (FANS.to_string(), FanSet::Duty(100.0))]);
        assert!(done.iter().all(|(_, r)| r.is_ok()), "{done:?}");
        assert_eq!(mock.writes(), [pump(source, 100), fans(0, 100), packet(0x81, &[])]);
    }
}

/// A write that reports an error may have arrived: the speed from before goes out
/// again when it is wanted again.
#[test]
fn after_a_failed_write_the_old_speed_goes_out_again() {
    let (mut aio, mock) = aio();
    aio.set_fan(PUMP, FanSet::Duty(80.0)).unwrap();
    mock.fail_writes(1);
    assert!(aio.set_fan(PUMP, FanSet::Hardware).is_err());
    mock.clear();
    aio.set_fan(PUMP, FanSet::Duty(80.0)).unwrap();
    assert_eq!(mock.writes(), [pump(0, 80)]);
}

#[test]
fn a_release_writes_the_exit_setting_if_it_was_held_back() {
    let (mut aio, mock) = aio();
    aio.set_fan(FANS, FanSet::Duty(60.0)).unwrap();
    aio.set_fan(FANS, FanSet::Duty(55.0)).unwrap();
    mock.clear();
    aio.set_fan(FANS, FanSet::Release).unwrap();
    assert_eq!(mock.writes(), [fans(0, 55)]);
    mock.clear();
    aio.set_fan(PUMP, FanSet::Release).unwrap();
    assert!(
        mock.writes().is_empty(),
        "a channel never set sends nothing"
    );
    let r = aio.fan_readings();
    assert!(r.iter().all(|r| r.rpm.is_none() && r.duty.is_none()));
    assert!(
        mock.writes().is_empty(),
        "nothing is asked once both are released"
    );
}

#[test]
fn speeds_are_read_from_the_handshake_only_while_a_channel_is_set() {
    let (mut aio, mock) = aio();
    assert!(aio.fan_readings().iter().all(|r| r.rpm.is_none()));
    assert!(mock.writes().is_empty());
    aio.set_fan(PUMP, FanSet::Duty(80.0)).unwrap();
    mock.clear();
    // A stale reply first, as the firmware's second one would be.
    mock.push_reply(packet(0x86, b"Jan 30 2024"));
    mock.push_reply(handshake_reply(1450, 2910));
    let r = aio.fan_readings();
    assert_eq!(mock.writes(), [packet(0x81, &[])]);
    assert_eq!(r[0], FanReading::new(PUMP, Some(2910), Some(80.0)));
    assert_eq!(r[1], FanReading::new(FANS, Some(1450), None));
    // No answer: no speeds, and the next read waits.
    mock.clear();
    assert!(aio.fan_readings().iter().all(|r| r.rpm.is_none()));
    mock.push_reply(handshake_reply(1450, 2910));
    aio.fan_readings();
    assert_eq!(mock.writes(), [packet(0x81, &[])]);
    // A short reply, or one to another command, is no reading.
    assert_eq!(
        protocol::parse_handshake(&[0x01, 0x81, 0, 0, 0, 4, 1, 2]),
        None
    );
    assert_eq!(
        protocol::parse_handshake(&packet(0x86, &[1, 2, 3, 4])),
        None
    );
    assert_eq!(
        protocol::parse_handshake(&handshake_reply(1, 2)),
        Some((1, 2))
    );
}

#[test]
fn colours_go_out_only_after_candela_colours_is_chosen() {
    let (mut aio, mock) = aio();
    assert_eq!(
        aio.capabilities().output,
        OutputMode::ZoneColors { max_fps: 1.0 }
    );
    // The plain disclaimer that it can't show per-LED patterns or motion.
    assert!(
        aio.capabilities().notes.iter().any(|n| n.contains("can't show per-LED patterns or motion")),
        "{:?}",
        aio.capabilities().notes
    );
    assert_eq!(aio.resend(), Resend::NEVER);
    aio.start().unwrap();
    aio.write_frame(&frame(RED, GREEN, BLUE)).unwrap();
    assert!(
        mock.writes().is_empty(),
        "the AIO's own lighting by default"
    );
    aio.set_option("mode", &json!(CANDELA)).unwrap();
    assert!(mock.writes().is_empty());
    aio.write_frame(&frame(RED, GREEN, BLUE)).unwrap();
    assert_eq!(
        mock.writes(),
        [pump_light(0, RED), pump_light(1, GREEN), fan_light(BLUE)]
    );
    mock.clear();
    aio.write_frame(&frame(RED, Rgb::new(2, 252, 1), BLUE))
        .unwrap();
    assert!(mock.writes().is_empty(), "no visible change");
    aio.write_frame(&frame(RED, GREEN, RED)).unwrap();
    assert_eq!(mock.writes(), [fan_light(RED)]);
    mock.clear();
    aio.set_option("mode", &json!(OWN)).unwrap();
    aio.write_frame(&frame(BLUE, BLUE, BLUE)).unwrap();
    aio.stop().unwrap();
    assert!(
        mock.writes().is_empty(),
        "nothing when going back, nor at stop"
    );
    assert!(
        aio.write_frame(&[RED; 3]).is_err(),
        "a frame of the wrong size"
    );
    assert!(aio.set_option("mode", &json!("Motherboard ARGB")).is_err());
}

#[test]
fn the_light_commands_are_lian_li_linuxs_direct_colours() {
    let p = protocol::pump_light(Ring::Outer, Rgb::new(1, 2, 3));
    assert_eq!(
        p[..25],
        [
            0x01, 0x83, 0, 0, 0, 19, 1, 3, 4, 2, 1, 2, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
        ]
    );
    assert!(
        p[25..].iter().all(|&b| b == 0),
        "direction 0, enabled, from the AIO"
    );
    let f = protocol::fan_light(Rgb::new(1, 2, 3));
    assert_eq!(f[..9], [0x01, 0x85, 0, 0, 0, 20, 3, 4, 2]);
    assert_eq!(f[9..12], [1, 2, 3]);
    assert!(
        f[12..25].iter().all(|&b| b == 0),
        "direction, enabled, from the AIO, not synced"
    );
    assert_eq!(f[25], 24, "24 LEDs");
    assert!(f[26..].iter().all(|&b| b == 0));
}

#[test]
fn the_allow_list_lets_through_only_what_the_driver_builds() {
    let mut known: HashSet<Vec<u8>> = HashSet::new();
    known.insert(protocol::handshake().to_vec());
    known.insert(protocol::firmware().to_vec());
    known.insert(protocol::pump_hand_back().to_vec());
    for d in 0..=255u8 {
        known.insert(protocol::pump_duty(d).to_vec());
        known.insert(protocol::fan_duty(d).to_vec());
    }
    for ring in [Ring::Inner, Ring::Outer] {
        known.insert(protocol::pump_light(ring, Rgb::BLACK).to_vec());
    }
    known.insert(protocol::fan_light(Rgb::BLACK).to_vec());
    // Command bytes around the driver's, a few lengths, every first data byte, the
    // second around the floors and the light commands' bytes, and the rest zero or a
    // pump or fan light's.
    let mut pump_tail = [0u8; 18];
    pump_tail[..2].copy_from_slice(&[4, 2]);
    let mut fan_tail = [0u8; 18];
    fan_tail[0] = 2;
    fan_tail[17] = 24;
    let seconds = [
        0u8, 1, 2, 3, 4, 9, 10, 11, 29, 30, 31, 50, 99, 100, 101, 255,
    ];
    let mut accepted = 0;
    for cmd in [
        0x00, 0x01, 0x80, 0x81, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87, 0x8A, 0x8B, 0x8C, 0xA1, 0xFF,
    ] {
        for len in [0u8, 1, 2, 19, 20] {
            for d0 in 0..=255u8 {
                for d1 in seconds {
                    for tail in [[0u8; 18], pump_tail, fan_tail] {
                        let mut p = [0u8; PACKET_LEN];
                        p[..6].copy_from_slice(&[0x01, cmd, 0, 0, 0, len]);
                        p[6] = d0;
                        p[7] = d1;
                        p[8..26].copy_from_slice(&tail);
                        let ok = protocol::allowed(&p).is_ok();
                        assert_eq!(ok, known.contains(&p[..]), "{:02X?}", &p[..10]);
                        accepted += usize::from(ok);
                    }
                }
            }
        }
    }
    // The two requests, the hand-back, the pump's and the fans' duties among the
    // second bytes (30, 31, 50, 99, 100 and 10, 11, 29 and those), the black lights.
    assert_eq!(accepted, 2 + 1 + 5 + 8 + 3);
    // Colours are free in the light commands, nothing else is.
    assert!(protocol::allowed(&protocol::pump_light(Ring::Inner, Rgb::new(9, 8, 7))).is_ok());
    assert!(protocol::allowed(&protocol::fan_light(Rgb::new(9, 8, 7))).is_ok());
}

#[test]
fn what_the_source_can_send_and_candela_never_does_is_refused() {
    let refused = |p: Vec<u8>| protocol::allowed(&p).is_err();
    // Duties below the floors (lian-li-linux floors the pump too, at 30 %).
    assert!(refused(pump(0, PUMP_FLOOR - 1)));
    assert!(refused(fans(0, FAN_MIN - 1)));
    assert!(refused(pump(0, 101)));
    // Motherboard sync for the fans, and the pump's with a duty of its own.
    assert!(refused(fans(1, 100)));
    assert!(refused(pump(1, 60)));
    assert!(refused(pump(2, 100)));
    // The pump light over both rings (lian-li-linux's direct colours), other effects,
    // brightness levels, speeds, directions, motherboard ARGB, disabled.
    let lit = |f: &dyn Fn(&mut Vec<u8>)| {
        let mut p = pump_light(0, RED);
        f(&mut p);
        protocol::allowed(&p).is_err()
    };
    assert!(lit(&|p| p[6] = 2), "all rings");
    assert!(lit(&|p| p[7] = 1), "rainbow");
    assert!(lit(&|p| p[8] = 1), "dimmed");
    assert!(lit(&|p| p[9] = 4), "faster");
    assert!(lit(&|p| p[13] = 9), "a second colour");
    assert!(lit(&|p| p[22] = 1), "counter-clockwise");
    assert!(lit(&|p| p[23] = 1), "disabled");
    assert!(lit(&|p| p[24] = 1), "the motherboard's ARGB");
    let fan_lit = |f: &dyn Fn(&mut Vec<u8>)| {
        let mut p = fan_light(RED);
        f(&mut p);
        protocol::allowed(&p).is_err()
    };
    assert!(fan_lit(&|p| p[6] = 1), "rainbow");
    assert!(fan_lit(&|p| p[23] = 1), "the motherboard's ARGB");
    assert!(fan_lit(&|p| p[24] = 1), "synced to the pump");
    assert!(fan_lit(&|p| p[25] = 16), "another LED count");
    // Other commands, sizes and report ids.
    for cmd in [
        0x80, 0x82, 0x84, 0x87, 0x88, 0x89, 0x8C, 0x8F, 0xA1, 0xA3, 0xAA,
    ] {
        assert!(refused(packet(cmd, &[])), "{cmd:02X}");
    }
    assert!(protocol::allowed(&protocol::handshake()[..63]).is_err());
    let mut other_id = protocol::handshake();
    other_id[0] = 0x02;
    assert!(protocol::allowed(&other_id).is_err());
}

#[test]
fn a_refused_packet_never_reaches_the_aio() {
    let mock = MockIo::new();
    let mut link = Link { io: mock.clone() };
    let mut p = protocol::pump_duty(50);
    p[7] = 20;
    assert!(matches!(link.send(&p), Err(DeviceError::Protocol(_))));
    assert!(mock.writes().is_empty());
    link.send(&protocol::pump_duty(50)).unwrap();
    assert_eq!(mock.writes().len(), 1);
}

/// An AIO that is gone while nothing changes: the service hears of it with the next read
/// of the speeds, which Candela itself shows only as missing.
#[test]
fn an_aio_that_is_gone_is_noticed_though_no_speed_changes() {
    // It answered when it was opened: no speed goes out otherwise (third check).
    let mock = MockIo::new();
    mock.push_reply(packet(0x86, b"N9,01,HS,SQ,LG2T,V1.1"));
    let (io, pulled) = pulled::cable(mock);
    let mut d = Trinity::open(io, test_info(), 0);
    d.start().unwrap();
    assert_eq!(pulled::noticed(&mut d, PUMP, &pulled, |d| d.rpm_retry_at = None), Some(1));
}

/// Third check (`docs/research/lianli.md` T.7): no speed before a reply that repeats its
/// command has come since the AIO was opened. Until then the channels wait for the
/// cooler, and nothing but the handshake goes out.
#[test]
fn no_speed_goes_out_before_the_aio_has_answered() {
    let mock = MockIo::new();
    // The firmware request goes unanswered: a reply to another command is no answer.
    mock.push_reply(packet(0x8A, &[0, 50]));
    let mut aio = Trinity::open(mock.clone(), test_info(), 0);
    mock.clear();
    for set in [FanSet::Duty(80.0), FanSet::Hardware] {
        let refused = aio.set_fan(PUMP, set).unwrap_err();
        assert!(
            matches!(&refused, DeviceError::Unsupported(e) if e.contains("waiting for the cooler")),
            "{refused}"
        );
    }
    assert!(aio.set_fan(FANS, FanSet::Duty(40.0)).is_err());
    // One handshake asked, then a pause after its failure; never a speed.
    assert_eq!(mock.writes(), [packet(0x81, &[])]);
    assert!(aio.fan_readings().iter().all(|r| r.duty.is_none()));
    aio.set_fan(PUMP, FanSet::Release).unwrap();
    assert_eq!(mock.writes(), [packet(0x81, &[])]);
    // It answers the next handshake: from then on speeds go out.
    aio.rpm_retry_at = None;
    mock.clear();
    mock.push_reply(handshake_reply(1450, 2910));
    aio.set_fan(PUMP, FanSet::Duty(80.0)).unwrap();
    assert_eq!(mock.writes(), [packet(0x81, &[]), pump(0, 80)]);
    aio.set_fan(FANS, FanSet::Duty(40.0)).unwrap();
    assert_eq!(mock.writes().last(), Some(&fans(0, 40)));
}

/// The AIO answering the firmware request at the opening is enough.
#[test]
fn the_firmware_reply_at_the_opening_counts_as_the_answer() {
    let (mut aio, mock) = aio();
    aio.set_fan(PUMP, FanSet::Duty(80.0)).unwrap();
    assert_eq!(mock.writes(), [pump(0, 80)]);
}
