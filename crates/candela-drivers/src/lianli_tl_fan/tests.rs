//! Tests from the packets lian-li-linux sends to the TL controller and the replies
//! it reads (commit 09b7ffecc8, `crates/lianli-devices/src/tl_fan/`; MIT licence,
//! Copyright (c) 2026 sgtaziz, see the module docs of `super`).

use super::protocol::{self, MIN_DUTY, PACKET_LEN};
use super::*;
use crate::hid_util::{MockIo, pulled};
use crate::lianli_kept::{DEADBAND, LARGE_RISE};
use serde_json::json;
use std::collections::HashSet;

fn test_info() -> DeviceInfo {
    DeviceInfo {
        id: "lianli_tl_fan:test".into(),
        name: "test".into(),
        vendor: "Lian Li".into(),
        kind: DeviceKind::Fan,
        driver: DRIVER.into(),
        location: "mock".into(),
        serial: None,
        firmware: None,
        product: None,
    }
}

/// A reply as the controller sends it: `01 cmd 00 00 00 len data…`, 64 bytes.
fn reply(cmd: u8, data: &[u8]) -> Vec<u8> {
    let mut r = vec![0u8; PACKET_LEN];
    r[0] = 0x01;
    r[1] = cmd;
    r[5] = data.len() as u8;
    r[6..6 + data.len()].copy_from_slice(data);
    r
}

/// A handshake reply listing `(port, index, detected, rpm)` entries.
fn handshake_reply(fans: &[(u8, u8, bool, u16)]) -> Vec<u8> {
    let data: Vec<u8> = fans
        .iter()
        .flat_map(|&(port, index, detected, rpm)| {
            let [hi, lo] = rpm.to_be_bytes();
            [(u8::from(detected) << 7) | (port << 4) | index, hi, lo]
        })
        .collect();
    reply(0xA1, &data)
}

/// The usual test controller: three fans on port 1 and one on port 3 (an entry for
/// port 2 that isn't detected), with the firmware version and its date.
const FANS: [(u8, u8, bool, u16); 5] = [
    (0, 0, true, 1200),
    (0, 1, true, 1300),
    (0, 2, true, 1400),
    (1, 3, false, 0),
    (2, 0, true, 900),
];

/// A packet as the controller gets it.
fn packet(cmd: u8, data: &[u8]) -> Vec<u8> {
    reply(cmd, data)
}

/// The controller of [`FANS`] opened on a mock, the log cleared.
fn controller() -> (TlFan<MockIo>, MockIo) {
    let mock = MockIo::new();
    mock.push_reply(reply(0xA6, b"V1.2.3"));
    mock.push_reply(reply(0xA6, b"2024-05-06 07:08"));
    mock.push_reply(handshake_reply(&FANS));
    let tl = TlFan::open(mock.clone(), test_info(), 0).unwrap();
    mock.clear();
    (tl, mock)
}

fn sync(port: u8, fan: u8, on: bool) -> Vec<u8> {
    packet(0xB1, &[(u8::from(on) << 7) | (port << 4) | fan])
}

fn speed(port: u8, fan: u8, duty: u8) -> Vec<u8> {
    packet(0xAA, &[(port << 4) | fan, duty])
}

fn light(port: u8, fan: u8, c: Rgb) -> Vec<u8> {
    let mut d = [0u8; 20];
    d[0] = port << 4;
    d[1] = (port << 4) | fan;
    d[2..5].copy_from_slice(&[3, 4, 0]);
    d[5..8].copy_from_slice(&[c.r, c.g, c.b]);
    d[19] = 1;
    packet(0xA3, &d)
}

/// A frame of one colour per fan, every LED of a fan alike.
fn frame(fans: &[Rgb]) -> Vec<Rgb> {
    fans.iter().flat_map(|&c| [c; LEDS_PER_FAN]).collect()
}

const RED: Rgb = Rgb::new(255, 0, 0);
const GREEN: Rgb = Rgb::new(0, 255, 0);
const BLUE: Rgb = Rgb::new(0, 0, 255);
const WHITE: Rgb = Rgb::new(255, 255, 255);

#[test]
fn the_table_has_the_controller_on_its_vendor_interface_experimental() {
    assert_eq!(SUPPORTED.len(), 1);
    let e = SUPPORTED[0];
    assert_eq!(
        (e.vid, e.pid, e.usage_page),
        (0x0416, Some(0x7372), Some(0xFF1B))
    );
    assert!(e.experimental && e.driver == DRIVER);
}

#[test]
fn opening_reads_the_firmware_and_finds_the_fans_and_sets_nothing() {
    let mock = MockIo::new();
    mock.push_reply(reply(0xA6, b"V1.2.3"));
    mock.push_reply(reply(0xA6, b"2024-05-06 07:08"));
    mock.push_reply(handshake_reply(&FANS));
    let tl = TlFan::open(mock.clone(), test_info(), 0).unwrap();
    // Only the two requests went out, as lian-li-linux sends them at start.
    assert_eq!(mock.writes(), [packet(0xA6, &[0, 0]), packet(0xA1, &[])]);
    assert_eq!(tl.info.firmware.as_deref(), Some("V1.2.3"));
    assert_eq!(tl.counts, [3, 0, 1, 0]);
    let names: Vec<&str> = tl.zones().iter().map(|z| z.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Port 1 · Fan 1",
            "Port 1 · Fan 2",
            "Port 1 · Fan 3",
            "Port 3 · Fan 1"
        ]
    );
    assert!(tl.zones().iter().all(|z| z.led_count == LEDS_PER_FAN));
    let channels: Vec<(String, u8, f32)> = tl
        .fan_channels()
        .into_iter()
        .map(|c| (c.id, c.fans, c.min_duty))
        .collect();
    assert_eq!(
        channels,
        [
            ("port1".into(), 3, f32::from(MIN_DUTY)),
            ("port3".into(), 1, f32::from(MIN_DUTY))
        ]
    );
}

#[test]
fn a_controller_that_doesnt_answer_the_handshake_isnt_opened() {
    let mock = MockIo::new();
    assert!(TlFan::open(mock.clone(), test_info(), 0).is_err());
    // Without a firmware version it still opens.
    mock.push_reply(reply(0xA6, &[]));
    mock.push_reply(handshake_reply(&FANS));
    let tl = TlFan::open(mock.clone(), test_info(), 0).unwrap();
    assert_eq!(tl.info.firmware, None);
    assert_eq!(tl.counts, [3, 0, 1, 0]);
}

#[test]
fn a_stopped_fan_on_a_port_shows_as_the_port_speed() {
    let mut one_still = FANS;
    one_still[1].3 = 0;
    let fans = protocol::parse_handshake(&handshake_reply(&one_still)).unwrap();
    assert_eq!(port_rpm(&fans), [Some(0), None, Some(900), None]);
}

#[test]
fn replies_to_other_commands_are_skipped_and_the_handshake_is_read_as_lian_li_linux_does() {
    let fans = protocol::parse_handshake(&handshake_reply(&FANS)).unwrap();
    // Only detected fans count; a port's count is its highest index plus one.
    assert_eq!(fans.len(), 4);
    assert_eq!(protocol::fan_counts(&fans), [3, 0, 1, 0]);
    assert_eq!(port_rpm(&fans), [Some(1200), None, Some(900), None]);
    // A reply to another command, or one without a header, is no handshake.
    assert!(protocol::parse_handshake(&reply(0xA6, &[0x80, 0, 0])).is_none());
    assert!(protocol::parse_handshake(&[0x01, 0xA1, 0]).is_none());
    // A length past the end of the report: the entries that fit.
    let mut long = handshake_reply(&FANS[..1]);
    long[5] = 0xFF;
    assert_eq!(protocol::parse_handshake(&long).unwrap().len(), 1);

    // Stale replies before each answer, and the firmware's second reply (its date)
    // before the handshake's.
    let mock = MockIo::new();
    mock.push_reply(reply(0xAA, &[0, 50]));
    mock.push_reply(reply(0xA6, b"V1.2.3"));
    mock.push_reply(reply(0xA6, b"2024-05-06 07:08"));
    mock.push_reply(reply(0xA3, &[]));
    mock.push_reply(handshake_reply(&FANS));
    let tl = TlFan::open(mock, test_info(), 0).unwrap();
    assert_eq!(tl.info.firmware.as_deref(), Some("V1.2.3"));
    assert_eq!(tl.counts, [3, 0, 1, 0]);
}

#[test]
fn colours_go_out_only_after_candela_colours_is_chosen() {
    let (mut tl, mock) = controller();
    assert_eq!(
        tl.capabilities().output,
        OutputMode::Still { min_interval_ms: 1000 },
        "no moving effects: it may store every colour"
    );
    assert_eq!(tl.resend(), Resend::NEVER);
    tl.start().unwrap();
    tl.write_frame(&frame(&[RED, GREEN, BLUE, WHITE])).unwrap();
    assert!(
        mock.writes().is_empty(),
        "the controller's own lighting by default"
    );

    tl.set_option("mode", &json!(CANDELA)).unwrap();
    assert!(mock.writes().is_empty(), "choosing sends nothing by itself");
    tl.write_frame(&frame(&[RED, GREEN, BLUE, WHITE])).unwrap();
    assert_eq!(
        mock.writes(),
        [
            light(0, 0, RED),
            light(0, 1, GREEN),
            light(0, 2, BLUE),
            light(2, 0, WHITE)
        ]
    );
    // No reads: direct colours go out without waiting, as in lian-li-linux.
    mock.clear();
    tl.write_frame(&frame(&[RED, GREEN, BLUE, WHITE])).unwrap();
    tl.write_frame(&frame(&[Rgb::new(252, 2, 0), GREEN, BLUE, WHITE]))
        .unwrap();
    assert!(mock.writes().is_empty(), "unchanged, or no visible change");
    tl.write_frame(&frame(&[RED, GREEN, Rgb::new(0, 0, 128), WHITE]))
        .unwrap();
    assert_eq!(mock.writes(), [light(0, 2, Rgb::new(0, 0, 128))]);

    // A fan gets the mean of its LEDs.
    mock.clear();
    let mut leds = frame(&[RED, GREEN, Rgb::new(0, 0, 128), WHITE]);
    leds[..LEDS_PER_FAN / 2].fill(Rgb::BLACK);
    tl.write_frame(&leds).unwrap();
    assert_eq!(mock.writes(), [light(0, 0, Rgb::new(127, 0, 0))]);

    // Back to the controller's own lighting: nothing is sent, now or later.
    mock.clear();
    tl.set_option("mode", &json!(OWN)).unwrap();
    tl.write_frame(&frame(&[BLUE, BLUE, BLUE, BLUE])).unwrap();
    tl.stop().unwrap();
    assert!(mock.writes().is_empty());
    assert!(tl.set_option("mode", &json!("Rainbow")).is_err());
    assert!(tl.set_option("brightness", &json!(1)).is_err());
}

#[test]
fn after_a_restart_every_fan_gets_its_colour_again() {
    let (mut tl, mock) = controller();
    tl.set_option("mode", &json!(CANDELA)).unwrap();
    tl.write_frame(&frame(&[RED; 4])).unwrap();
    tl.stop().unwrap();
    tl.start().unwrap();
    mock.clear();
    tl.write_frame(&frame(&[RED; 4])).unwrap();
    assert_eq!(mock.writes().len(), 4);
    assert!(
        tl.write_frame(&frame(&[RED; 3])).is_err(),
        "a frame of the wrong size"
    );
}

#[test]
fn the_light_command_is_lian_li_linuxs_direct_colour() {
    let p = protocol::static_light(2, 1, Rgb::new(1, 2, 3));
    assert_eq!(
        p[..26],
        [
            0x01, 0xA3, 0, 0, 0, 20, // header, 20 bytes of data
            0x20, 0x21, // port 2 (not synced), port 2 fan 1
            3, 4, 0, // static, brightness 4, speed 0
            1, 2, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, // one colour of four
            0, 0, 1, // direction, enabled, one colour
        ]
    );
    assert!(p[26..].iter().all(|&b| b == 0));
}

#[test]
fn a_duty_turns_motherboard_sync_off_once_then_sets_each_fan() {
    let (mut tl, mock) = controller();
    tl.set_fan("port1", FanSet::Duty(50.0)).unwrap();
    assert_eq!(
        mock.writes(),
        [
            sync(0, 0, false),
            sync(0, 1, false),
            sync(0, 2, false),
            speed(0, 0, 50),
            speed(0, 1, 50),
            speed(0, 2, 50),
        ]
    );
    mock.clear();
    tl.set_fan("port1", FanSet::Duty(50.0 + f32::from(LARGE_RISE)))
        .unwrap();
    let d = 50 + LARGE_RISE;
    assert_eq!(
        mock.writes(),
        [speed(0, 0, d), speed(0, 1, d), speed(0, 2, d)],
        "a large rise at once"
    );
    mock.clear();
    tl.set_fan("port1", FanSet::Duty(f32::from(d + DEADBAND - 1)))
        .unwrap();
    tl.set_fan("port1", FanSet::Duty(f32::from(d - 5))).unwrap();
    assert!(mock.writes().is_empty(), "within the deadband, or too soon");
    tl.set_fan("port1", FanSet::Hardware).unwrap();
    assert_eq!(
        mock.writes(),
        [sync(0, 0, true), sync(0, 1, true), sync(0, 2, true)]
    );
    mock.clear();
    tl.set_fan("port1", FanSet::Hardware).unwrap();
    assert!(mock.writes().is_empty(), "already handed back");
    tl.set_fan("port3", FanSet::Duty(100.0)).unwrap();
    assert_eq!(mock.writes(), [sync(2, 0, false), speed(2, 0, 100)]);
    assert!(
        tl.set_fan("port2", FanSet::Duty(50.0)).is_err(),
        "a port without fans"
    );
    assert!(tl.set_fan("fans", FanSet::Duty(50.0)).is_err());
}

/// What the emergency service does with a controller it opened afresh (never
/// started): one port at full speed, one handed back, the readings, the release. Each
/// fan of each goes out at once, then the handshake for the speeds; nothing else.
#[test]
fn the_emergency_service_rescues_ports_with_one_set() {
    let (mut tl, mock) = controller();
    assert!(tl.fan_channels().iter().all(|c| c.rescued_by == candela_core::RescueBy::OneSet));
    let done = tl.rescue_fans(&[("port1".to_string(), FanSet::Duty(100.0)), ("port3".to_string(), FanSet::Hardware)]);
    assert!(done.iter().all(|(_, r)| r.is_ok()), "{done:?}");
    assert_eq!(
        mock.writes(),
        [
            sync(0, 0, false),
            sync(0, 1, false),
            sync(0, 2, false),
            speed(0, 0, 100),
            speed(0, 1, 100),
            speed(0, 2, 100),
            sync(2, 0, true),
            protocol::handshake().to_vec(),
        ]
    );
}

#[test]
fn the_duty_never_goes_below_the_floor_and_unknown_means_full_speed() {
    let (mut tl, mock) = controller();
    tl.set_fan("port3", FanSet::Duty(0.0)).unwrap();
    assert_eq!(mock.writes()[1], speed(2, 0, MIN_DUTY));
    mock.clear();
    tl.set_fan("port3", FanSet::Duty(f32::NAN)).unwrap();
    assert_eq!(mock.writes(), [speed(2, 0, 100)]);
    mock.clear();
    tl.set_fan("port3", FanSet::Duty(250.0)).unwrap();
    assert!(mock.writes().is_empty(), "already at 100 %");
}

/// A write that reports an error may have arrived: the speed from before goes out
/// again when it is wanted again, to every fan and with the motherboard's signal off.
#[test]
fn after_a_failed_write_the_old_speed_goes_out_again() {
    let (mut tl, mock) = controller();
    tl.set_fan("port3", FanSet::Duty(50.0)).unwrap();
    let first = mock.writes();
    mock.clear();
    mock.fail_writes(1);
    assert!(tl.set_fan("port3", FanSet::Duty(100.0)).is_err());
    assert_eq!(mock.writes(), [speed(2, 0, 100)]);
    mock.clear();
    tl.set_fan("port3", FanSet::Duty(50.0)).unwrap();
    assert_eq!(mock.writes(), first);
    // The same after a hand-back that failed.
    mock.fail_writes(1);
    assert!(tl.set_fan("port3", FanSet::Hardware).is_err());
    mock.clear();
    tl.set_fan("port3", FanSet::Duty(50.0)).unwrap();
    assert_eq!(mock.writes(), first);
}

/// After a sleep the controller may be back on the motherboard's signal: the same
/// speed as before is written again once the device is started afresh.
#[test]
fn a_restart_forgets_what_was_written_so_the_speed_goes_out_again() {
    let (mut tl, mock) = controller();
    tl.set_fan("port3", FanSet::Duty(60.0)).unwrap();
    let first = mock.writes();
    assert!(!first.is_empty());
    mock.clear();
    tl.set_fan("port3", FanSet::Duty(60.0)).unwrap();
    assert!(mock.writes().is_empty(), "the same speed isn't written twice");
    tl.stop().unwrap();
    tl.start().unwrap();
    mock.clear();
    tl.set_fan("port3", FanSet::Duty(60.0)).unwrap();
    assert_eq!(mock.writes(), first, "written again, as the first time");
}

#[test]
fn a_release_first_writes_a_held_back_exit_setting_then_nothing_more() {
    let (mut tl, mock) = controller();
    tl.set_fan("port3", FanSet::Duty(60.0)).unwrap();
    mock.clear();
    // The service's exit setting, a small fall, waits for the interval...
    tl.set_fan("port3", FanSet::Duty(55.0)).unwrap();
    assert!(mock.writes().is_empty());
    // ...but not past the release.
    tl.set_fan("port3", FanSet::Release).unwrap();
    assert_eq!(mock.writes(), [speed(2, 0, 55)]);
    mock.clear();
    tl.set_fan("port3", FanSet::Release).unwrap();
    assert!(
        tl.fan_readings()
            .iter()
            .all(|r| r.rpm.is_none() && r.duty.is_none())
    );
    assert!(
        mock.writes().is_empty(),
        "released: no writes, no speed reads"
    );
}

#[test]
fn speeds_are_read_only_while_candela_sets_a_port() {
    let (mut tl, mock) = controller();
    let readings = tl.fan_readings();
    assert_eq!(readings.len(), 2);
    assert!(readings.iter().all(|r| r.rpm.is_none() && r.duty.is_none()));
    assert!(
        mock.writes().is_empty(),
        "nothing is asked of an unmanaged controller"
    );

    tl.set_fan("port1", FanSet::Duty(40.0)).unwrap();
    mock.clear();
    mock.push_reply(handshake_reply(&FANS));
    let readings = tl.fan_readings();
    assert_eq!(mock.writes(), [packet(0xA1, &[])]);
    assert_eq!(
        readings[0],
        FanReading::new("port1", Some(1200), Some(40.0))
    );
    assert_eq!(readings[1], FanReading::new("port3", Some(900), None));

    // No answer: no speeds, and the next read waits.
    mock.clear();
    assert!(tl.fan_readings().iter().all(|r| r.rpm.is_none()));
    mock.push_reply(handshake_reply(&FANS));
    tl.fan_readings();
    assert_eq!(mock.writes(), [packet(0xA1, &[])], "one read, then a pause");
}

#[test]
fn the_allow_list_lets_through_only_what_the_driver_builds() {
    let mut known: HashSet<Vec<u8>> = HashSet::new();
    known.insert(protocol::handshake().to_vec());
    known.insert(protocol::product_info().to_vec());
    for port in 0..PORTS as u8 {
        for fan in 0..=protocol::MAX_FAN_INDEX {
            for duty in MIN_DUTY..=100 {
                known.insert(protocol::speed(port, fan, duty).to_vec());
            }
            for on in [false, true] {
                known.insert(protocol::mb_sync(port, fan, on).to_vec());
            }
            known.insert(protocol::static_light(port, fan, Rgb::BLACK).to_vec());
        }
    }
    // Every command byte, a few lengths, and the data either zero or a static
    // light's: after the driver's own command bytes every first data byte and a
    // spread of second ones, after the others a spread of both.
    let mut light_tail = [0u8; 18];
    light_tail[..3].copy_from_slice(&[3, 4, 0]);
    light_tail[17] = 1;
    let all: Vec<u8> = (0..=255u8).collect();
    let spread: Vec<u8> = (0..=255u8)
        .step_by(17)
        .chain([0x21, 0x80, 0x81, 0xA1])
        .collect();
    let mut accepted = 0;
    for cmd in 0..=255u8 {
        let own = [0xA1, 0xA3, 0xA6, 0xAA, 0xB1].contains(&cmd);
        let firsts = if own { &all } else { &spread };
        let seconds: &[u8] = if own {
            &[0, 0x03, 0x21, MIN_DUTY - 1, MIN_DUTY, 100, 101, 0xFF]
        } else {
            &[0, 0x21, 100]
        };
        for len in [0u8, 1, 2, 20] {
            for &d0 in firsts {
                for &d1 in seconds {
                    for tail in [[0u8; 18], light_tail] {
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
    assert!(accepted > 0);
    // Colours are free; nothing else in a light command is.
    assert!(protocol::allowed(&protocol::static_light(3, 15, Rgb::new(9, 8, 7))).is_ok());
}

#[test]
fn what_the_source_can_send_and_candela_never_does_is_refused() {
    let refused = |cmd: u8, data: &[u8]| protocol::allowed(&reply(cmd, data)).is_err();
    // Fan groups and merged groups (AD), group lighting (B0).
    assert!(refused(0xAD, &[0, 3, 0x80, 0x81, 0x82]));
    assert!(refused(0xB0, &[0, 0, 3, 4, 0, 255, 0, 0]));
    // Fan and port directions, the test light, port blink.
    assert!(refused(0xAE, &[0x01, 0x03]));
    assert!(refused(0xAF, &[0x10, 1]));
    assert!(refused(0xB3, &[0x03, 1, 0]));
    assert!(refused(0xB4, &[2]));
    // Light commands other than a full-brightness static colour.
    let lit = |f: &dyn Fn(&mut Vec<u8>)| {
        let mut p = light(1, 2, RED);
        f(&mut p);
        protocol::allowed(&p).is_err()
    };
    assert!(lit(&|p| p[8] = 1), "rainbow");
    assert!(lit(&|p| p[9] = 2), "dimmed");
    assert!(lit(&|p| p[10] = 3), "an effect speed");
    assert!(lit(&|p| p[6] |= 1), "motherboard ARGB sync");
    assert!(lit(&|p| p[23] = 1), "a direction");
    assert!(lit(&|p| p[24] = 1), "disabled");
    assert!(lit(&|p| p[25] = 2), "two colours");
    assert!(lit(&|p| p[11 + 3] = 9), "a second colour");
    assert!(
        lit(&|p| p[7] = 0x22),
        "a fan on another port than the command's"
    );
    // Duties below the floor (lian-li-linux sends any), ports past the fourth.
    assert!(refused(0xAA, &[0x00, MIN_DUTY - 1]));
    assert!(refused(0xAA, &[0x00, 0]));
    assert!(refused(0xAA, &[0x40, 50]));
    assert!(refused(0xB1, &[0x40]));
    assert!(refused(0xB1, &[0xC0]));
    // Requests with data they don't take, packets of other sizes, other report ids.
    assert!(refused(0xA1, &[1]));
    assert!(refused(0xA6, &[1, 0]));
    assert!(protocol::allowed(&protocol::handshake()[..63]).is_err());
    let mut long = protocol::handshake().to_vec();
    long.push(0);
    assert!(protocol::allowed(&long).is_err());
    let mut other_id = protocol::handshake();
    other_id[0] = 0x02;
    assert!(protocol::allowed(&other_id).is_err());
    let mut numbered = protocol::speed(0, 0, 50);
    numbered[3] = 1;
    assert!(protocol::allowed(&numbered).is_err(), "a packet number");
}

#[test]
fn a_refused_packet_never_reaches_the_controller() {
    let mock = MockIo::new();
    let mut link = Link { io: mock.clone() };
    let mut p = protocol::speed(0, 0, 50);
    p[7] = 5;
    assert!(matches!(link.send(&p), Err(DeviceError::Protocol(_))));
    assert!(mock.writes().is_empty());
    link.send(&protocol::speed(0, 0, 50)).unwrap();
    assert_eq!(mock.writes().len(), 1);
}

#[test]
fn golden_d7_one_handshake_entry() {
    // The third fan of port 1 (place 2), detected, at 1200 rpm: 92 04 B0.
    let fans = protocol::parse_handshake(&reply(0xA1, &[0x92, 0x04, 0xB0])).unwrap();
    assert_eq!((fans[0].port, fans[0].index, fans[0].rpm), (1, 2, 1200));
    assert_eq!(protocol::fan_counts(&fans), [0, 3, 0, 0]);
}

#[test]
fn detection_asks_the_handshake_again_and_nothing_else() {
    let (mut tl, mock) = controller();
    assert_eq!(tl.detection(), Detection::READS);
    mock.push_reply(handshake_reply(&FANS));
    let found = tl.detect_attached().unwrap();
    assert_eq!(mock.writes(), vec![protocol::handshake().to_vec()]);
    let ports: Vec<(String, Option<usize>)> =
        found.channels.iter().map(|c| (c.name.clone(), c.leds)).collect();
    assert_eq!(
        ports,
        [
            ("Port 1".into(), Some(60)),
            ("Port 2".into(), Some(0)),
            ("Port 3".into(), Some(20)),
            ("Port 4".into(), Some(0)),
        ]
    );
    assert_eq!(found.channels[0].devices, vec![AttachedDevice::new("UNI FAN TL", Some(20)).times(3)]);
    let fans: Vec<(FanFound, Option<usize>)> = found.fans.iter().map(|f| (f.found, f.count)).collect();
    assert_eq!(
        fans,
        [(FanFound::Fan, Some(3)), (FanFound::Nothing, Some(0)), (FanFound::Fan, Some(1)), (FanFound::Nothing, Some(0))]
    );
    assert!(found.notes.is_empty());

    // A fan added on port 4 since it opened.
    let mut more = FANS.to_vec();
    more.push((3, 0, true, 800));
    mock.push_reply(handshake_reply(&more));
    let found = tl.detect_attached().unwrap();
    assert_eq!(found.fans[3].count, Some(1));
    assert!(found.notes[0].ends_with(crate::hid_util::FANS_CHANGED));
}

/// A controller that is gone while nothing changes: the service hears of it with the next
/// read of the speeds, which Candela itself shows only as missing.
#[test]
fn a_controller_that_is_gone_is_noticed_though_no_speed_changes() {
    let mock = MockIo::new();
    mock.push_reply(reply(0xA6, b"V1.2.3"));
    mock.push_reply(reply(0xA6, b"2024-05-06 07:08"));
    mock.push_reply(handshake_reply(&FANS));
    let (io, pulled) = pulled::cable(mock);
    let mut d = TlFan::open(io, test_info(), 0).unwrap();
    d.start().unwrap();
    assert_eq!(pulled::noticed(&mut d, "port1", &pulled, |d| d.rpm_retry_at = None), Some(1));
}
