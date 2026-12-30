//! Tests from the reports lian-li-linux sends to these hubs and the replies it reads
//! (commit 09b7ffecc8, `crates/lianli-devices/src/ene6k77/`; MIT licence, Copyright
//! (c) 2026 sgtaziz, see the module docs of `super`), and uni-sync's lowest duties
//! (commit 05f3946, `src/devices/mod.rs`; MIT licence, Copyright (c) 2023 Cameron
//! Halter).

use super::protocol::{self, Model, Out};
use super::*;
use crate::hid_util::MockIo;
use serde_json::json;
use std::cell::RefCell;
use std::sync::{Arc, Mutex};

fn test_info() -> DeviceInfo {
    DeviceInfo {
        id: "lianli_uni_hub:test".into(),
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

/// A hub of `model` on a mock, without pauses.
fn hub(model: Model) -> (UniHub<MockIo>, MockIo) {
    let mock = MockIo::new();
    let mut hub = UniHub::new(mock.clone(), test_info(), model);
    hub.link.gap = Duration::ZERO;
    (hub, mock)
}

/// Every report sent, as `(feature, bytes)`.
fn wire(mock: &MockIo) -> Vec<(bool, Vec<u8>)> {
    mock.sequence()
}

fn feature(b: &[u8]) -> (bool, Vec<u8>) {
    (true, b.to_vec())
}

/// A colour report as the hub gets it: R, B, G per LED.
fn report(port: u8, leds: &[Rgb]) -> (bool, Vec<u8>) {
    let mut b = vec![0xE0, 0x30 | port];
    for c in leds {
        b.extend([c.r, c.b, c.g]);
    }
    (false, b)
}

const RED: Rgb = Rgb::new(255, 0, 0);
const GREEN: Rgb = Rgb::new(0, 255, 0);
const BLUE: Rgb = Rgb::new(0, 0, 255);

#[test]
fn the_table_has_the_four_hubs_all_experimental() {
    let pids: Vec<u16> = SUPPORTED.iter().map(|e| e.pid.unwrap()).collect();
    assert_eq!(pids, [0xA100, 0xA101, 0xA103, 0xA104]);
    for e in SUPPORTED {
        assert!(e.experimental && e.vid == 0x0CF2 && e.driver == DRIVER);
        assert!(Model::from_pid(e.pid.unwrap()).is_some());
    }
    // The SL-INF hub keeps its own driver.
    assert!(Model::from_pid(0xA102).is_none());
    assert!(
        !SUPPORTED
            .iter()
            .any(|e| e.pid == crate::lianli_uni_hub_slinf::SUPPORTED[0].pid)
    );
}

#[test]
fn an_sl_frame_tells_the_fan_count_then_sends_colours_and_the_static_effect() {
    let (mut hub, mock) = hub(Model::Sl);
    hub.set_option("fans_1", &json!(2)).unwrap();
    assert_eq!(hub.zones().len(), 2);
    assert_eq!(hub.total_leds(), 32);
    let mut frame = vec![RED; 16];
    frame.extend([GREEN; 16]);
    hub.start().unwrap();
    hub.write_frame(&frame).unwrap();
    // The two fans, then black for the two the group could still chain.
    let mut leds = frame.clone();
    leds.resize(64, Rgb::BLACK);
    assert_eq!(
        wire(&mock),
        [
            feature(&[0xE0, 0x10, 0x32, 0x02, 0x00, 0x00]),
            report(0, &leds),
            feature(&[0xE0, 0x10, 0x01, 0x00, 0x00, 0x00]),
        ]
    );
    // The same frame again: nothing.
    mock.clear();
    hub.write_frame(&frame).unwrap();
    assert!(wire(&mock).is_empty());
    // Asked to show it again: colours and effect, not the count.
    hub.forget_shown();
    hub.write_frame(&frame).unwrap();
    assert_eq!(
        wire(&mock),
        [
            report(0, &leds),
            feature(&[0xE0, 0x10, 0x01, 0x00, 0x00, 0x00])
        ]
    );
}

#[test]
fn an_al_fan_is_an_inner_ring_then_an_outer_ring_on_two_ports() {
    let (mut hub, mock) = hub(Model::Al);
    hub.set_option("fans_1", &json!(0)).unwrap();
    hub.set_option("fans_2", &json!(1)).unwrap();
    assert_eq!(hub.zones()[0].name, "Port 2 · Fan 1");
    assert_eq!(hub.total_leds(), 20);
    let mut frame = vec![RED; 8];
    frame.extend([BLUE; 12]);
    hub.write_frame(&frame).unwrap();
    let mut inner = vec![RED; 8];
    inner.resize(32, Rgb::BLACK);
    let mut outer = vec![BLUE; 12];
    outer.resize(48, Rgb::BLACK);
    assert_eq!(
        wire(&mock),
        [
            feature(&[0xE0, 0x10, 0x40, 0x02, 0x01, 0x00]),
            report(2, &inner),
            feature(&[0xE0, 0x12, 0x01, 0x00, 0x00, 0x00]),
            report(3, &outer),
            feature(&[0xE0, 0x13, 0x01, 0x00, 0x00, 0x00]),
        ]
    );
    // Only the outer ring changes: only its port goes out.
    mock.clear();
    frame[19] = GREEN;
    hub.write_frame(&frame).unwrap();
    outer[11] = GREEN;
    assert_eq!(
        wire(&mock),
        [
            report(3, &outer),
            feature(&[0xE0, 0x13, 0x01, 0x00, 0x00, 0x00])
        ]
    );
}

#[test]
fn the_v2_hubs_chain_six_fans_and_word_the_fan_count_their_own_way() {
    let (mut sl, mock) = hub(Model::SlV2);
    sl.set_option("fans_4", &json!(9)).unwrap();
    assert_eq!(sl.fans[3], 6, "clamped to six");
    sl.set_option("fans_1", &json!(0)).unwrap();
    sl.write_frame(&vec![RED; 96]).unwrap();
    let seq = wire(&mock);
    assert_eq!(seq[0], feature(&[0xE0, 0x10, 0x60, 0x36, 0x00, 0x00]));
    assert_eq!(seq[1], report(3, &[RED; 96]));
    assert_eq!(seq[2], feature(&[0xE0, 0x13, 0x01, 0x00, 0x00, 0x00]));

    let (mut al, mock) = hub(Model::AlV2);
    al.set_option("fans_1", &json!(6)).unwrap();
    al.write_frame(&vec![GREEN; 120]).unwrap();
    let seq = wire(&mock);
    assert_eq!(seq[0], feature(&[0xE0, 0x10, 0x60, 0x01, 0x06, 0x00]));
    assert_eq!(seq[1].1.len(), 2 + 3 * 48);
    assert_eq!(seq[3].1.len(), 2 + 3 * 72);
}

#[test]
fn every_report_is_followed_by_lian_li_linuxs_pause() {
    thread_local! {
        static SLEPT: RefCell<Vec<Duration>> = const { RefCell::new(Vec::new()) };
    }
    fn record(d: Duration) {
        SLEPT.with(|s| s.borrow_mut().push(d));
    }
    let (mut hub, mock) = hub(Model::Sl);
    hub.link.gap = PACKET_GAP;
    hub.link.sleep = record;
    hub.write_frame(&[RED; 48]).unwrap();
    let sent = wire(&mock).len();
    SLEPT.with(|s| assert_eq!(*s.borrow(), vec![Duration::from_millis(20); sent]));
}

#[test]
fn a_frame_of_the_wrong_size_is_refused_and_sends_nothing() {
    let (mut hub, mock) = hub(Model::Sl);
    assert!(hub.write_frame(&[RED; 3]).is_err());
    assert!(wire(&mock).is_empty());
}

#[test]
fn fan_speed_follows_the_service_and_never_goes_below_the_floor() {
    let (mut hub, mock) = hub(Model::Sl);
    hub.set_option("fans_2", &json!(3)).unwrap();
    let channels = hub.fan_channels();
    assert_eq!(
        channels.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
        ["port1", "port2"]
    );
    assert!(channels.iter().all(|c| c.min_duty == 42.0 && !c.can_stop));
    // Nothing is read or sent while no port is managed.
    let readings = hub.fan_readings();
    assert!(readings.iter().all(|r| r.rpm.is_none() && r.duty.is_none()));
    assert!(wire(&mock).is_empty() && mock.input_requests() == 0);

    hub.set_fan("port2", FanSet::Duty(10.0)).unwrap();
    assert_eq!(
        wire(&mock),
        [
            feature(&[0xE0, 0x10, 0x31, 0x20, 0x00, 0x00]),
            feature(&[0xE0, 0x21, 0x00, 42])
        ],
        "PWM sync off for group 2, then at least 42 %"
    );
    mock.clear();
    hub.set_fan("port2", FanSet::Duty(42.2)).unwrap();
    assert!(wire(&mock).is_empty(), "unchanged within the keepalive");
    hub.set_fan("port2", FanSet::Hardware).unwrap();
    hub.set_fan("port2", FanSet::Hardware).unwrap();
    assert_eq!(
        wire(&mock),
        [feature(&[0xE0, 0x10, 0x31, 0x22, 0x00, 0x00])],
        "PWM sync on, once"
    );
    mock.clear();
    hub.set_fan("port2", FanSet::Release).unwrap();
    assert!(wire(&mock).is_empty(), "a release sends nothing");
    assert!(hub.set_fan("port5", FanSet::Duty(50.0)).is_err());
    // A port set to 0 fans still takes commands (the service's exit setting).
    hub.set_fan("port4", FanSet::Duty(f32::NAN)).unwrap();
    assert_eq!(
        wire(&mock)[1],
        feature(&[0xE0, 0x23, 0x00, 100]),
        "unknown is full speed"
    );
}

/// What the emergency service does with a hub it opened afresh (never started): one
/// port at full speed, one handed back, the readings, the release. Each goes out at
/// once, then the speed request; the release sends nothing.
#[test]
fn the_emergency_service_rescues_ports_with_one_set() {
    let (mut hub, mock) = hub(Model::Sl);
    hub.set_option("fans_2", &json!(3)).unwrap();
    assert!(hub.fan_channels().iter().all(|c| c.rescued_by == candela_core::RescueBy::OneSet));
    let done = hub.rescue_fans(&[("port1".to_string(), FanSet::Duty(100.0)), ("port2".to_string(), FanSet::Hardware)]);
    assert!(done.iter().all(|(_, r)| r.is_ok()), "{done:?}");
    assert_eq!(
        wire(&mock),
        [
            feature(&[0xE0, 0x10, 0x31, 0x10, 0x00, 0x00]),
            feature(&[0xE0, 0x20, 0x00, 100]),
            feature(&[0xE0, 0x10, 0x31, 0x22, 0x00, 0x00]),
            feature(&protocol::rpm_request()),
        ],
        "group 1 off PWM sync and at 100 %, group 2 back on it, the speed request"
    );
    assert_eq!(hub.speed, [Speed::Untouched; GROUPS], "let go of");
}

#[test]
fn each_model_has_its_pwm_sync_command_and_floor() {
    for (model, sub, floor) in [
        (Model::Sl, 0x31, 42),
        (Model::Al, 0x42, 42),
        (Model::SlV2, 0x62, 12),
        (Model::AlV2, 0x62, 12),
    ] {
        let (mut hub, mock) = hub(model);
        hub.set_fan("port1", FanSet::Duty(0.0)).unwrap();
        assert_eq!(
            wire(&mock),
            [
                feature(&[0xE0, 0x10, sub, 0x10, 0x00, 0x00]),
                feature(&[0xE0, 0x20, 0x00, floor])
            ],
            "{model:?}"
        );
    }
}

#[test]
fn a_duty_is_refreshed_after_the_keepalive() {
    let (mut hub, mock) = hub(Model::AlV2);
    hub.set_fan("port1", FanSet::Duty(60.0)).unwrap();
    mock.clear();
    hub.speed_sent[0] = Some(Instant::now() - SPEED_KEEPALIVE);
    hub.set_fan("port1", FanSet::Duty(60.0)).unwrap();
    assert_eq!(
        wire(&mock),
        [
            feature(&[0xE0, 0x10, 0x62, 0x10, 0x00, 0x00]),
            feature(&[0xE0, 0x20, 0x00, 60])
        ]
    );
}

#[test]
fn speeds_are_read_while_a_port_is_managed_and_the_v2_reply_starts_a_byte_later() {
    let (mut sl, mock) = hub(Model::Sl);
    sl.set_fan("port1", FanSet::Duty(50.0)).unwrap();
    mock.clear();
    mock.push_input_reply(vec![0xE0, 0x03, 0xE8, 0x00, 0x00, 0xFF, 0xFF, 0x00, 0x00]);
    let r = sl.fan_readings();
    assert_eq!(wire(&mock), [feature(&[0xE0, 0x50, 0x00])]);
    assert_eq!((r[0].rpm, r[0].duty), (Some(1000), Some(50.0)));
    assert_eq!(r.len(), 1, "one reading per port with fans");

    let (mut v2, mock) = hub(Model::SlV2);
    v2.set_option("fans_3", &json!(1)).unwrap();
    v2.set_fan("port3", FanSet::Hardware).unwrap();
    mock.push_input_reply(vec![
        0xE0, 0x00, 0x01, 0x2C, 0x00, 0x00, 0x05, 0xDC, 0x00, 0x00,
    ]);
    let r = v2.fan_readings();
    assert_eq!(
        r.iter().map(|r| r.rpm).collect::<Vec<_>>(),
        [Some(300), Some(1500)]
    );
    assert_eq!(r[1].duty, None, "the motherboard drives it");
    // Garbage above 6000 rpm is no reading.
    mock.push_input_reply(vec![0xE0, 0x00, 0xC3, 0x50, 0, 0, 0, 0, 0, 0]);
    assert_eq!(v2.fan_readings()[0].rpm, None);
}

#[test]
fn a_failed_speed_read_waits_before_the_next() {
    let (mut hub, mock) = hub(Model::Al);
    hub.set_fan("port1", FanSet::Duty(50.0)).unwrap();
    assert_eq!(hub.fan_readings()[0].rpm, None);
    assert_eq!(mock.input_requests(), 1);
    mock.push_input_reply(vec![0xE0, 0x03, 0xE8, 0, 0, 0, 0, 0, 0]);
    assert_eq!(hub.fan_readings()[0].rpm, None, "not asked again so soon");
    assert_eq!(mock.input_requests(), 1);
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
fn a_speed_read_holds_the_hub_up_for_at_most_its_limit() {
    let asked = Arc::default();
    let io = Silent { inner: MockIo::new(), asked: Arc::clone(&asked) };
    let mut hub = UniHub::new(io, test_info(), Model::Sl);
    hub.link.gap = Duration::ZERO;
    hub.set_fan("port1", FanSet::Duty(50.0)).unwrap();
    assert_eq!(hub.fan_readings()[0].rpm, None);
    assert_eq!(*asked.lock().unwrap(), [Duration::from_millis(50)]);
}

#[test]
fn every_led_stays_within_the_power_cap() {
    for model in [Model::Sl, Model::Al, Model::SlV2, Model::AlV2] {
        let (mut hub, mock) = hub(model);
        let white = vec![Rgb::new(255, 255, 255); hub.total_leds()];
        hub.write_frame(&white).unwrap();
        let mut lit = 0;
        for (_, b) in wire(&mock).iter().filter(|(feature, _)| !feature) {
            for led in b[2..].chunks(3).filter(|led| **led != [0, 0, 0]) {
                assert_eq!(led, [153, 153, 153], "460 of 765, still white");
                lit += 1;
            }
        }
        assert_eq!(lit, white.len());
    }
}

#[test]
fn a_hub_takes_16_fans_in_all() {
    let (mut hub, _) = hub(Model::SlV2);
    for (key, asked, set) in [("fans_1", 6, 6), ("fans_2", 6, 6), ("fans_3", 6, 4), ("fans_4", 1, 0)] {
        hub.set_option(key, &json!(asked)).unwrap();
        let port = hub.options().iter().position(|o| o.key == key).unwrap();
        assert_eq!(hub.fans[port], set, "{key}");
    }
    // One fewer elsewhere makes room again.
    hub.set_option("fans_1", &json!(5)).unwrap();
    hub.set_option("fans_4", &json!(6)).unwrap();
    assert_eq!(hub.fans, [5, 6, 4, 1]);
}

#[test]
fn the_frame_rate_is_what_the_pauses_leave() {
    let fps = |model, ports: usize| {
        let (mut hub, _) = hub(model);
        for p in 0..GROUPS {
            hub.set_option(&fans_key(p), &json!(u8::from(p < ports))).unwrap();
        }
        let caps = serde_json::to_value(hub.capabilities()).unwrap();
        (caps["output"]["max_fps"].as_f64().unwrap() * 10.0).round() / 10.0
    };
    assert_eq!(fps(Model::Sl, 1), 20.0);
    assert_eq!(fps(Model::Sl, 4), 6.3);
    assert_eq!(fps(Model::AlV2, 4), 3.1);
}

#[test]
fn stop_sends_nothing_and_options_send_nothing_either() {
    let (mut hub, mock) = hub(Model::AlV2);
    hub.write_frame(&[RED; 60]).unwrap();
    mock.clear();
    hub.set_option("fans_1", &json!(2)).unwrap();
    hub.stop().unwrap();
    assert!(wire(&mock).is_empty());
    assert!(hub.set_option("led_limit", &json!(100)).is_err());
}

/// Every report this driver can build for `model`.
fn buildable(model: Model) -> Vec<Vec<u8>> {
    let mut all = vec![protocol::rpm_request().to_vec()];
    for g in 0..GROUPS as u8 {
        for n in 0..=model.max_fans() {
            all.push(protocol::fan_count(model, g, n).to_vec());
        }
        for on in [false, true] {
            all.push(protocol::pwm_sync(model, g, on).to_vec());
        }
        for d in model.min_duty()..=100 {
            all.push(protocol::speed(model, g, d).to_vec());
        }
        for ring in 0..model.rings().len() {
            all.push(protocol::static_effect(model.led_port(g as usize, ring)).to_vec());
        }
    }
    all
}

#[test]
fn the_allow_list_lets_through_only_what_the_driver_builds() {
    for model in [Model::Sl, Model::Al, Model::SlV2, Model::AlV2] {
        let known: std::collections::HashSet<Vec<u8>> = buildable(model).into_iter().collect();
        for b in &known {
            assert!(
                protocol::allowed(model, Out::Feature(b)).is_ok(),
                "{model:?} {b:02X?}"
            );
        }
        // Feature reports of the driver's lengths with every command byte: every
        // second byte after the command bytes the driver uses (`10`-`2F`), a spread
        // after the others, and a spread of arguments. Only what it builds passes.
        let args = [0x00, 0x01, 0x03, 0x06, 0x11, 0x22, 0x40, 0xFF];
        let spread: Vec<u8> = (0..=255u8)
            .step_by(17)
            .chain([0x01, 0x30, 0x41, 0x61, 0x62])
            .collect();
        let all: Vec<u8> = (0..=255u8).collect();
        for b1 in 0..=255u8 {
            let seconds = if (0x10..=0x2F).contains(&b1) {
                &all
            } else {
                &spread
            };
            for &b2 in seconds {
                for &b3 in &args {
                    for b4 in [0x00, 0x01, 0x06] {
                        let six = [0xE0, b1, b2, b3, b4, 0x00];
                        let ok = protocol::allowed(model, Out::Feature(&six)).is_ok();
                        assert_eq!(ok, known.contains(&six[..]), "{model:?} {six:02X?}");
                    }
                    let four = [0xE0, b1, b2, b3];
                    let ok = protocol::allowed(model, Out::Feature(&four)).is_ok();
                    assert_eq!(ok, known.contains(&four[..]), "{model:?} {four:02X?}");
                }
            }
        }
    }
}

#[test]
fn what_the_source_can_send_and_candela_never_does_is_refused() {
    let refused = |model, b: &[u8]| protocol::allowed(model, Out::Feature(b)).is_err();
    for model in [Model::Sl, Model::Al, Model::SlV2, Model::AlV2] {
        // The commit, both values.
        assert!(refused(model, &[0xE0, 0x60, 0x00, 0x01]));
        assert!(refused(model, &[0xE0, 0x60, 0x00, 0x04]));
        // Motherboard ARGB sync, on and off, in every model's wording.
        for sub in [0x30, 0x41, 0x61] {
            assert!(refused(model, &[0xE0, 0x10, sub, 0x01, 0x00, 0x00]));
            assert!(refused(model, &[0xE0, 0x10, sub, 0x00, 0x00, 0x00]));
        }
        // Merging (SL start and stop, the merge order, AL merge).
        assert!(refused(
            model,
            &[0xE0, 0x10, 0x33, 0x00, 0x01, 0x02, 0x03, 0x08]
        ));
        assert!(refused(model, &[0xE0, 0x10, 0x34, 0x00, 0x00, 0x00]));
        assert!(refused(
            model,
            &[0xE0, 0x10, 0x63, 0x00, 0x01, 0x02, 0x03, 0x08]
        ));
        assert!(refused(model, &[0xE0, 0x10, 0x43, 0x01, 0x00, 0x00]));
        // The firmware request.
        assert!(refused(model, &[0xE0, 0x50, 0x01]));
        // The hub's own effects, other speeds, brightness levels and directions.
        for mode in [0x00, 0x02, 0x04, 0x05, 0x06, 0x18, 0x28, 0x2B] {
            assert!(
                refused(model, &[0xE0, 0x10, mode, 0x00, 0x00, 0x00]),
                "mode {mode:02X}"
            );
        }
        assert!(refused(model, &[0xE0, 0x10, 0x01, 0x02, 0x00, 0x00]));
        assert!(refused(model, &[0xE0, 0x10, 0x01, 0x00, 0x01, 0x00]));
        assert!(refused(model, &[0xE0, 0x10, 0x01, 0x00, 0x00, 0x08]));
        // The static effect padded to another length.
        assert!(refused(model, &[0xE0, 0x10, 0x01, 0x00, 0x00, 0x00, 0x00]));
        // Duties outside the range, and a fifth group.
        assert!(refused(model, &[0xE0, 0x20, 0x00, model.min_duty() - 1]));
        assert!(refused(model, &[0xE0, 0x20, 0x00, 101]));
        assert!(refused(model, &[0xE0, 0x24, 0x00, 50]));
    }
    // Each model's commands are its own.
    assert!(refused(Model::Sl, &protocol::pwm_sync(Model::Al, 0, true)));
    assert!(refused(Model::Al, &protocol::fan_count(Model::Sl, 0, 2)));
    assert!(
        refused(Model::Sl, &protocol::fan_count(Model::Sl, 0, 5)),
        "five fans on an SL group"
    );
    assert!(
        refused(Model::Sl, &protocol::static_effect(4)),
        "an AL port on an SL hub"
    );
    assert!(refused(
        Model::SlV2,
        &protocol::fan_count(Model::AlV2, 1, 3)
    ));
}

#[test]
fn colour_reports_must_be_whole_and_for_a_port_of_this_hub() {
    let ok = |model, b: &[u8]| protocol::allowed(model, Out::Output(b)).is_ok();
    let colours = |port: u8, leds: usize| protocol::colors(port, &vec![RED; leds]);
    assert!(ok(Model::Sl, &colours(3, 64)));
    assert!(!ok(Model::Sl, &colours(3, 63)));
    assert!(!ok(Model::Sl, &colours(4, 64)));
    assert!(
        !ok(Model::Sl, &colours(3, 96)),
        "an SL V2 report on an SL hub"
    );
    assert!(ok(Model::SlV2, &colours(0, 96)));
    assert!(ok(Model::Al, &colours(6, 32)) && ok(Model::Al, &colours(7, 48)));
    assert!(!ok(Model::Al, &colours(7, 32)));
    assert!(ok(Model::AlV2, &colours(1, 72)) && ok(Model::AlV2, &colours(0, 48)));
    // Padded as the SL-INF driver pads its reports: refused here.
    let mut padded = colours(0, 64);
    padded.resize(353, 0);
    assert!(!ok(Model::Sl, &padded));
    // Not a colour report at all.
    assert!(!ok(Model::Sl, &[0xE0, 0x60, 0x00, 0x01]));
    assert!(!ok(Model::Sl, &[0x00, 0x30]));
}

#[test]
fn a_refused_report_never_reaches_the_hub() {
    let (mut hub, mock) = hub(Model::Sl);
    assert!(
        hub.link
            .send(Out::Feature(&[0xE0, 0x60, 0x00, 0x01]))
            .is_err()
    );
    assert!(hub.link.send(Out::Output(&[0xE0, 0x30, 0x01])).is_err());
    assert!(wire(&mock).is_empty());
}

#[test]
fn the_rpm_reply_must_cover_all_four_groups() {
    assert_eq!(
        protocol::parse_rpm(Model::Sl, &[0xE0, 0, 1, 0, 2, 0, 3, 0]),
        None
    );
    assert_eq!(
        protocol::parse_rpm(Model::Sl, &[0xE0, 0, 1, 0, 2, 0, 3, 0, 4]),
        Some([Some(1), Some(2), Some(3), Some(4)])
    );
    assert_eq!(
        protocol::parse_rpm(Model::AlV2, &[0xE0, 0, 0, 1, 0, 2, 0, 3, 0]),
        None
    );
}

/// A duty that failed half-way took the port off the motherboard's signal all the same:
/// giving it back isn't skipped as if the motherboard still had it.
#[test]
fn a_port_goes_back_to_the_motherboard_after_a_duty_that_failed() {
    for fails in [&[true][..], &[false, true]] {
        let (mut hub, mock) = hub(Model::Sl);
        let port = hub.fan_channels()[0].id.clone();
        hub.set_fan(&port, FanSet::Hardware).unwrap();
        // Sync off, then the duty.
        mock.fail_features(fails);
        assert!(hub.set_fan(&port, FanSet::Duty(50.0)).is_err());
        mock.clear();
        hub.set_fan(&port, FanSet::Hardware).unwrap();
        assert_eq!(mock.features(), [protocol::pwm_sync(Model::Sl, 0, true).to_vec()]);
    }
}

/// The other way round: the duty from before goes out again.
#[test]
fn a_port_is_taken_again_after_a_hand_back_that_failed() {
    let (mut hub, mock) = hub(Model::Sl);
    let port = hub.fan_channels()[0].id.clone();
    hub.set_fan(&port, FanSet::Duty(50.0)).unwrap();
    mock.fail_features(&[true]);
    assert!(hub.set_fan(&port, FanSet::Hardware).is_err());
    mock.clear();
    hub.set_fan(&port, FanSet::Duty(50.0)).unwrap();
    assert_eq!(mock.features().len(), 2, "sync off and the duty");
}
