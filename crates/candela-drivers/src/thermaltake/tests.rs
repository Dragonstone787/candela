//! Against the golden packets of section 13 and the forbidden list of section 11.

use super::psu::{Psu, VALUES, allowed, number};
use super::*;
use crate::hid_util::{MockIo, pulled};
use crate::read_only::testing::{Answering, test_info, value, written};
use serde_json::json;

type Rule = Box<dyn FnMut(&[u8]) -> Vec<Vec<u8>> + Send>;
type Io = Answering<Rule>;

fn io(rule: impl FnMut(&[u8]) -> Vec<Vec<u8>> + Send + 'static) -> Io {
    Answering {
        mock: MockIo::new(),
        rule: Box::new(rule),
    }
}

fn reply(head: &[u8]) -> Vec<Vec<u8>> {
    let mut r = head.to_vec();
    r.resize(64, 0);
    vec![r]
}

/// A controller with a fan of 1000 RPM at 50 % on every port.
fn obeys(m: &[u8]) -> Vec<Vec<u8>> {
    match m[1..3] {
        [0x33, 0x50] => reply(&[0x33, 0x50, 1, 2, 3]),
        [0x33, 0x51] => reply(&[0x33, 0x51, m[3], 0xFF, 0x32, 0xE8, 0x03]),
        [a, b] => reply(&[a, b, 0xFC]),
        _ => unreachable!(),
    }
}

fn opened(series: Series) -> Controller<Io> {
    let mut c = Controller::open(io(obeys), series, test_info(DRIVER)).unwrap();
    c.start().unwrap();
    c.io.mock.clear();
    c
}

fn sent(c: &mut Controller<Io>) -> Vec<Vec<u8>> {
    let out = c.io.mock.writes();
    c.io.mock.clear();
    out
}

const HALF_RED: Rgb = Rgb {
    r: 0x80,
    g: 0,
    b: 0,
};
const HALF_GREEN: Rgb = Rgb {
    r: 0,
    g: 0x80,
    b: 0,
};

/// Only port 1 lit, with `leds`.
fn only_port_1(c: &mut Controller<Io>, leds: usize) {
    c.set_zone_size(0, leds).unwrap();
    for z in 1..PORTS {
        c.set_zone_size(z, 0).unwrap();
    }
}

#[test]
fn opening_starts_the_controller_and_reads_it() {
    for series in [Series::First, Series::Plus, Series::Trio, Series::Quad] {
        let c = Controller::open(io(obeys), series, test_info(DRIVER)).unwrap();
        let len = series.report();
        let mut want = vec![written("FE 33", len), written("33 50", len)];
        want.extend((1..=5).map(|p| written(&format!("33 51 0{p}"), len)));
        assert_eq!(c.io.mock.writes(), want);
        assert_eq!(c.info().firmware.as_deref(), Some("1.2.3"));
        assert_eq!(c.slots[0].seen.map(|s| (s.0, s.1)), Some((1000, 50)));
    }
}

#[test]
fn duties_match_the_golden_packets_and_go_out_once() {
    for (series, hex) in [
        (Series::First, "32 51 01 03 32"),
        (Series::Plus, "32 51 01 01 32"),
        (Series::Trio, "32 51 01 01 32"),
        (Series::Quad, "32 51 01 01 32"),
    ] {
        let mut c = opened(series);
        c.set_fan("port1", FanSet::Duty(50.0)).unwrap();
        c.set_fan("port1", FanSet::Duty(50.0)).unwrap();
        assert_eq!(sent(&mut c), [written(hex, series.report())]);
        // Letting go sends nothing: nothing would take the port over.
        c.set_fan("port1", FanSet::Release).unwrap();
        c.set_fan("port2", FanSet::Hardware).unwrap();
        assert!(sent(&mut c).is_empty());
        assert!(c.set_fan("port6", FanSet::Duty(50.0)).is_err());
        assert!(c.set_fan("port0", FanSet::Duty(50.0)).is_err());
    }
}

/// What the emergency service does with a controller it opened afresh (never
/// started): full speed for two ports (none can be handed back), the readings, the
/// release. Both duties go out at once, then the reads of the ports; nothing else.
#[test]
fn the_emergency_service_rescues_ports_with_one_set() {
    for (series, mode) in [(Series::First, 3), (Series::Plus, 1), (Series::Trio, 1), (Series::Quad, 1)] {
        // One that runs at the duty it was given, as it reports it.
        let duties = std::sync::Arc::new(std::sync::Mutex::new([0x32u8; PORTS]));
        let kept = std::sync::Arc::clone(&duties);
        let rule = move |m: &[u8]| {
            let port = usize::from(m[3]).saturating_sub(1).min(PORTS - 1);
            match m[1..3] {
                [0x32, 0x51] => kept.lock().unwrap()[port] = m[5],
                [0x33, 0x51] => return reply(&[0x33, 0x51, m[3], 0xFF, kept.lock().unwrap()[port], 0xE8, 0x03]),
                _ => {}
            }
            obeys(m)
        };
        let mut c = Controller::open(io(rule), series, test_info(DRIVER)).unwrap();
        assert!(c.fan_channels().iter().all(|ch| ch.rescued_by == candela_core::RescueBy::OneSet));
        c.io.mock.clear();
        let done = c.rescue_fans(&[("port1".to_string(), FanSet::Duty(100.0)), ("port3".to_string(), FanSet::Duty(100.0))]);
        assert!(done.iter().all(|(_, r)| r.is_ok()), "{series:?}: {done:?}");
        let len = series.report();
        let mut want = vec![
            written(&format!("32 51 01 0{mode} 64"), len),
            written(&format!("32 51 03 0{mode} 64"), len),
        ];
        want.extend((1..=5).map(|p| written(&format!("33 51 0{p}"), len)));
        assert_eq!(sent(&mut c), want, "{series:?}");
        assert_eq!(duties.lock().unwrap()[..3], [100, 0x32, 100]);
    }
}

#[test]
fn colours_match_the_golden_packets() {
    let mut c = opened(Series::Plus);
    only_port_1(&mut c, 12);
    let mut leds = vec![HALF_GREEN; 12];
    leds[0] = HALF_RED;
    c.write_frame(&leds).unwrap();
    let hex = format!("32 52 01 18 00 80 00{}", " 80 00 00".repeat(11));
    assert_eq!(sent(&mut c), [written(&hex, 64)]);

    let mut c = opened(Series::Quad);
    only_port_1(&mut c, 16);
    c.write_frame(&[HALF_RED; 16]).unwrap();
    let hex = format!("32 52 01 24{}", " 00 80 00".repeat(16));
    assert_eq!(sent(&mut c), [written(&hex, 192)]);

    let mut c = opened(Series::Trio);
    only_port_1(&mut c, 30);
    c.write_frame(&[HALF_RED; 30]).unwrap();
    let part = |n, leds| format!("32 52 01 24 03 0{n} 00{}", " 00 80 00".repeat(leds));
    assert_eq!(
        sent(&mut c),
        [written(&part(1, 19), 64), written(&part(2, 11), 64)]
    );

    // The first series: red, green, blue, and any result will do. Its mode byte is
    // 00 now (question 16; it was 01, after the other source, before).
    let mut c = opened(Series::First);
    c.io.rule = Box::new(|m| reply(&[m[1], m[2], 0xFE]));
    c.write_frame(&[Rgb { r: 1, g: 2, b: 3 }; 5]).unwrap();
    assert_eq!(sent(&mut c)[4], written("32 52 05 00 01 02 03", 64));
}

#[test]
fn the_first_series_sends_colour_byte_00_and_01_only_when_set() {
    let mut c = opened(Series::First);
    let frame = [Rgb { r: 1, g: 2, b: 3 }; 5];
    c.write_frame(&frame).unwrap();
    assert_eq!(sent(&mut c)[0], written("32 52 01 00 01 02 03", 64));
    // The other byte can't go out until the user picks it, nor 00 after.
    assert!(c.send(&written("32 52 01 01 01 02 03", 64)).is_err());
    let option = c.options().into_iter().find(|o| o.key == OTHER_COLOUR).unwrap();
    assert_eq!(option.label, "Other colour byte");
    c.set_option(OTHER_COLOUR, &json!(true)).unwrap();
    // The same frame goes out again, with the other byte.
    c.write_frame(&frame).unwrap();
    let out = sent(&mut c);
    assert_eq!(out.len(), 5);
    assert_eq!(out[0], written("32 52 01 01 01 02 03", 64));
    assert!(c.send(&written("32 52 01 00 01 02 03", 64)).is_err());
    assert!(c.send(&written("32 52 01 02 01 02 03", 64)).is_err());
    c.set_option(OTHER_COLOUR, &json!(false)).unwrap();
    c.write_frame(&frame).unwrap();
    assert_eq!(sent(&mut c)[0], written("32 52 01 00 01 02 03", 64));
    // The notes say that its lighting is unconfirmed.
    assert!(c.capabilities().notes.iter().any(|n| n.contains("unconfirmed")));
    // The other families have no such setting.
    for series in [Series::Plus, Series::Trio, Series::Quad] {
        let mut c = opened(series);
        assert!(c.options().iter().all(|o| o.key != OTHER_COLOUR));
        assert!(c.set_option(OTHER_COLOUR, &json!(true)).is_err());
    }
}

#[test]
fn the_pump_mark_names_no_cooler_and_a_floe_riing_head_gets_12_or_6_leds() {
    let mut c = opened(Series::Plus);
    let help = &c.options()[0].help;
    assert!(help.contains("never run slowly") && help.contains("60 %"), "{help}");
    assert!(!help.contains("Floe"), "{help}");
    // Both counts are taken by a Plus port, and the notes name them.
    c.set_zone_size(0, 12).unwrap();
    c.set_zone_size(0, 6).unwrap();
    assert!(c.capabilities().notes.iter().any(|n| n.contains("Floe Riing") && n.contains("12") && n.contains("6")));
}

#[test]
fn an_unchanged_port_gets_nothing() {
    let mut c = opened(Series::Plus);
    let mut frame = vec![HALF_RED; 60];
    c.write_frame(&frame).unwrap();
    assert_eq!(sent(&mut c).len(), 5);
    frame[59] = HALF_GREEN;
    c.write_frame(&frame).unwrap();
    assert_eq!(sent(&mut c).len(), 1);
    c.keepalive().unwrap();
    assert!(sent(&mut c).is_empty());
    c.forget_shown();
    c.write_frame(&frame).unwrap();
    assert_eq!(sent(&mut c).len(), 5);
    assert!(c.write_frame(&frame[1..]).is_err());
}

#[test]
fn a_quad_gets_its_still_frame_again() {
    let mut c = opened(Series::Quad);
    assert_eq!(c.capabilities().keepalive_ms, Some(3000));
    c.write_frame(&vec![HALF_RED; 270]).unwrap();
    assert_eq!(sent(&mut c).len(), 5);
    c.keepalive().unwrap();
    assert!(sent(&mut c).is_empty());
    for s in c.shown.iter_mut().flatten() {
        s.1 -= QUAD_AGAIN;
    }
    c.keepalive().unwrap();
    assert_eq!(sent(&mut c).len(), 5);
}

#[test]
fn a_running_fan_gets_20_percent_a_stop_needs_leave_and_a_pump_60() {
    let mut c = opened(Series::Plus);
    let duty = |c: &mut Controller<Io>, d: f32| {
        c.set_fan("port1", FanSet::Duty(d)).unwrap();
        sent(c).last().map(|m| m[5])
    };
    assert_eq!(duty(&mut c, 0.0), Some(20));
    c.set_option("port1_may_stop", &json!(true)).unwrap();
    assert_eq!(duty(&mut c, 0.0), Some(0));
    assert_eq!(duty(&mut c, 7.0), Some(20));
    assert_eq!(duty(&mut c, 0.0), Some(0));
    // Marked as a pump, it is raised at once, whatever else is allowed.
    c.set_option("port1_drives", &json!("Pump")).unwrap();
    assert_eq!(sent(&mut c), [written("32 51 01 01 3C", 64)]);
    assert_eq!(duty(&mut c, 0.0), None);
    assert_eq!(duty(&mut c, 80.0), Some(80));
    let channel = &c.fan_channels()[0];
    assert!(channel.min_duty >= 60.0);
    // No port was touched that Candela doesn't manage.
    c.set_option("port2_drives", &json!("Pump")).unwrap();
    assert!(sent(&mut c).is_empty());
    assert!(c.set_option("port6_drives", &json!("Pump")).is_err());
    assert!(c.set_option("port1_drives", &json!("Heater")).is_err());
}

#[test]
fn the_ports_are_read_only_while_one_is_managed() {
    let mut c = opened(Series::Trio);
    c.fan_readings();
    assert!(sent(&mut c).is_empty());
    c.set_fan("port2", FanSet::Duty(40.0)).unwrap();
    sent(&mut c);
    assert_eq!(c.fan_readings()[0].rpm, Some(1000));
    assert_eq!(sent(&mut c)[0], written("33 51 01", 64));
}

#[test]
fn after_a_sleep_everything_goes_out_again() {
    let mut c = opened(Series::Plus);
    c.set_fan("port3", FanSet::Duty(45.0)).unwrap();
    c.set_fan("port3", FanSet::Release).unwrap();
    c.write_frame(&[HALF_RED; 60]).unwrap();
    c.stop().unwrap();
    sent(&mut c);
    c.start().unwrap();
    assert_eq!(
        sent(&mut c),
        [written("FE 33", 64), written("32 51 03 01 2D", 64)]
    );
    c.write_frame(&[HALF_RED; 60]).unwrap();
    assert_eq!(sent(&mut c).len(), 5);
}

#[test]
fn a_controller_that_lost_its_start_is_started_and_asked_again() {
    let mut c = opened(Series::Plus);
    let mut started = false;
    c.io.rule = Box::new(move |m| {
        if m[1..3] == START {
            started = true;
        }
        if started {
            obeys(m)
        } else {
            reply(&[m[1], 0xFE])
        }
    });
    c.set_fan("port1", FanSet::Duty(50.0)).unwrap();
    let duty = written("32 51 01 01 32", 64);
    assert_eq!(sent(&mut c), [duty.clone(), written("FE 33", 64), duty]);
}

#[test]
fn a_refused_duty_is_an_error_and_is_sent_again() {
    let mut c = opened(Series::Plus);
    c.io.rule = Box::new(|m| reply(&[m[1], m[2], 0xFE]));
    assert!(c.set_fan("port1", FanSet::Duty(50.0)).is_err());
    c.io.rule = Box::new(obeys);
    sent(&mut c);
    c.set_fan("port1", FanSet::Duty(50.0)).unwrap();
    assert_eq!(sent(&mut c).len(), 1);
}

#[test]
fn a_late_answer_does_not_count_and_silence_ends_the_session() {
    let mut c = opened(Series::Plus);
    // Left over from a setting that nobody waited for any more: a refusal.
    c.io.mock.push_reply(reply(&[0x32, 0x51, 0xFE]).remove(0));
    c.set_fan("port1", FanSet::Duty(50.0)).unwrap();
    c.io.rule = Box::new(|_| Vec::new());
    for want_more in [true, true, false] {
        let e = c.set_fan("port1", FanSet::Duty(60.0)).unwrap_err();
        assert_eq!(matches!(e, DeviceError::Timeout), want_more, "{e}");
        assert_eq!(matches!(e, DeviceError::Disconnected), !want_more, "{e}");
    }
}

#[test]
fn nothing_forbidden_can_go_out() {
    for series in [Series::First, Series::Plus, Series::Trio, Series::Quad] {
        let mut c = opened(series);
        c.gate.may_stop = [true; PORTS];
        for hex in [
            "32 53",
            "32 51 01 02 32",
            "32 52 01 4D 03 01",
            "33 54",
            "33 52 01",
            "33 51 06",
            "33 51 00",
            "30 41 01",
            "30 42",
            "30 43",
            "31 41",
            "32 51 01 01 05",
            "32 51 01 01 65",
            "32 51 01 01 32 01",
            "FE 33 01",
            // The first series' other colour byte, while the user hasn't picked it.
            "32 52 01 01 01 02 03",
        ] {
            let report = written(hex, series.report());
            assert!(c.send(&report).is_err(), "{series:?} {hex}");
        }
        assert!(c.send(&written("FE 33", 32)).is_err());
        assert!(sent(&mut c).is_empty());
        // Of all two-byte beginnings only the described ones pass.
        for a in 0..=255u8 {
            for b in 0..=255u8 {
                if c.gate.check(&series.message(&[a, b])).is_ok() {
                    assert!([START, FIRMWARE].contains(&[a, b]), "{a:02X} {b:02X}");
                }
            }
        }
    }
}

#[test]
fn the_power_supply_is_only_read() {
    let mut p = Psu::open(
        io(|m| match m[1..3] {
            [0x31, 0x3A] => reply(&[0x31, 0x3A, 0x28, 0x00]),
            [0x31, 0x33] => reply(&[0x31, 0x33, 0x9A, 0xE3]),
            [0x31, n] => reply(&[0x31, n, 0, 0]),
            _ => reply(b"Toughpower"),
        }),
        test_info(DRIVER),
    )
    .unwrap();
    use crate::read_only::Source;
    p.read().unwrap();
    assert_eq!(value(&p.sensors(), "temperature"), Some(40.0));
    let volts = value(&p.sensors(), "input_voltage").unwrap();
    assert!((volts - number(0xE39A)).abs() < 1e-9);
    assert_eq!(p.sensors().len(), VALUES.len());

    for a in 0..=255u8 {
        for b in 0..=255u8 {
            let mut m = [0u8; 65];
            (m[1], m[2]) = (a, b);
            let good = (a, b) == (0xFE, 0x31) || (a == 0x31 && (0x33..=0x3B).contains(&b));
            assert_eq!(allowed(&m).is_ok(), good, "{a:02X} {b:02X}");
            m[64] = 1;
            assert!(allowed(&m).is_err());
        }
    }
    assert!(allowed(&written("30 41 01", 64)).is_err());
}

#[test]
fn the_power_supplys_numbers() {
    assert_eq!(number(0x0028), 40.0);
    // 920 at 2^-3.
    assert_eq!(number(0x8000 | 13 << 11 | 920), 115.0);
    assert_eq!(number(1 << 11 | 500), 1000.0);
}

#[test]
fn every_id_belongs_to_one_family_and_the_screens_to_none() {
    // 16 ids of the first series: not 1f51 (question 17).
    assert_eq!(SUPPORTED.len(), 1 + 16 + 3 * 17 + 1);
    assert_eq!(series_of(0x1F51), None);
    assert!(SUPPORTED.iter().all(|d| d.pid != Some(0x1F51)));
    for d in SUPPORTED {
        let pid = d.pid.unwrap();
        assert_eq!(series_of(pid).is_none(), pid == PSU, "{pid:04x}");
        assert!(d.experimental && d.interface == Some(0));
    }
    for (pid, series) in [
        (0x1F41, Series::First),
        (0x1F50, Series::First),
        (0x1FB5, Series::Plus),
        (0x2145, Series::Trio),
        (0x2260, Series::Quad),
        (0x232B, Series::Quad),
    ] {
        assert_eq!(series_of(pid), Some(series));
    }
}

#[test]
fn a_device_with_other_reports_is_left_alone() {
    // A vendor page's collection with 64-byte input and `out`-byte output reports.
    let desc = |out: u8| {
        vec![
            0x06, 0x00, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08,
            0x95, 0x40, 0x09, 0x01, 0x81, 0x02, 0x95, out, 0x09, 0x01, 0x91, 0x02, 0xC0,
        ]
    };
    assert!(check_descriptor(&desc(64), 64).is_ok());
    assert!(check_descriptor(&desc(192), 192).is_ok());
    assert!(check_descriptor(&desc(64), 192).is_err());
    assert!(check_descriptor(&desc(192), 64).is_err());
    assert!(check_descriptor(&[], 64).is_err());
}

#[test]
fn a_controller_that_started_afresh_gets_every_duty_again() {
    let mut c = opened(Series::Plus);
    c.set_fan("port1", FanSet::Duty(50.0)).unwrap();
    c.set_fan("port3", FanSet::Duty(45.0)).unwrap();
    // Left at its exit speed.
    c.set_fan("port4", FanSet::Duty(70.0)).unwrap();
    c.set_fan("port4", FanSet::Release).unwrap();
    c.write_frame(&[HALF_RED; 60]).unwrap();
    sent(&mut c);
    let restart = |c: &mut Controller<Io>| {
        let mut started = false;
        c.io.rule = Box::new(move |m| {
            started |= m[1..3] == START;
            if started {
                obeys(m)
            } else {
                reply(&[m[1], 0xFE])
            }
        });
    };
    let duties = [
        written("32 51 01 01 32", 64),
        written("32 51 03 01 2D", 64),
        written("32 51 04 01 46", 64),
    ];
    // Seen at a reading.
    restart(&mut c);
    c.fan_readings();
    let all = sent(&mut c);
    assert_eq!(all[1..3], [written("FE 33", 64), written("33 51 01", 64)]);
    assert_eq!(all[3..6], duties);
    assert_eq!(all.len(), 6 + 4, "once, then the other ports' readings");
    // The colours went too.
    c.write_frame(&[HALF_RED; 60]).unwrap();
    assert_eq!(sent(&mut c).len(), 5);
    // Seen while a port gets another duty: that one once.
    restart(&mut c);
    c.set_fan("port1", FanSet::Duty(60.0)).unwrap();
    let port1 = written("32 51 01 01 3C", 64);
    assert_eq!(
        sent(&mut c),
        [
            port1.clone(),
            written("FE 33", 64),
            port1,
            duties[1].clone(),
            duties[2].clone()
        ]
    );
}

#[test]
fn a_port_that_reports_another_duty_for_long_gets_its_own_again() {
    // It reports 50 % whatever it gets.
    let mut c = opened(Series::Plus);
    let tick = |c: &mut Controller<Io>, duty| {
        c.set_fan("port1", FanSet::Duty(duty)).unwrap();
        c.fan_readings();
        let all = sent(c);
        all.iter().filter(|m| m[1..3] == [0x32, 0x51]).count()
    };
    let later = |c: &mut Controller<Io>| c.slots[0].adrift.as_mut().map(|t| *t -= ADRIFT);
    assert_eq!(tick(&mut c, 80.0), 1);
    assert_eq!(tick(&mut c, 80.0), 0, "it may take a while");
    assert!(later(&mut c).is_some());
    assert_eq!(tick(&mut c, 80.0), 0);
    assert_eq!(tick(&mut c, 80.0), 1);
    assert_eq!(tick(&mut c, 80.0), 0, "and again only after the same time");
    // Near enough.
    assert_eq!(tick(&mut c, 51.0), 1);
    assert!(later(&mut c).is_none());
    // A port that isn't Candela's any more is left alone.
    c.set_fan("port1", FanSet::Duty(80.0)).unwrap();
    c.set_fan("port1", FanSet::Release).unwrap();
    c.set_fan("port2", FanSet::Duty(50.0)).unwrap();
    c.fan_readings();
    assert!(later(&mut c).is_none());
}

#[test]
fn a_fan_never_stays_stopped_when_candela_lets_go() {
    let mut c = opened(Series::Plus);
    c.set_option("port1_may_stop", &json!(true)).unwrap();
    let running = written("32 51 01 01 14", 64);
    // An exit speed of 0 %, or the last one kept.
    c.set_fan("port1", FanSet::Duty(0.0)).unwrap();
    sent(&mut c);
    c.set_fan("port1", FanSet::Release).unwrap();
    assert_eq!(sent(&mut c), std::slice::from_ref(&running));
    c.set_fan("port1", FanSet::Release).unwrap();
    assert!(sent(&mut c).is_empty());
    // One that didn't get through goes out after the next start.
    c.set_fan("port1", FanSet::Duty(0.0)).unwrap();
    c.io.rule = Box::new(|_| Vec::new());
    assert!(c.set_fan("port1", FanSet::Release).is_err());
    c.io.rule = Box::new(obeys);
    c.stop().unwrap();
    sent(&mut c);
    c.start().unwrap();
    assert_eq!(sent(&mut c), [written("FE 33", 64), running]);
    // It keeps its duty over a restart of the PC: the exit speed counts then.
    c.set_option("port2_drives", &json!("Pump")).unwrap();
    assert!(c.fan_channels().iter().all(|c| c.keeps_without_power));
}

/// A controller that is gone while nothing changes, with LEDs on its ports or without:
/// the service hears of it with the next read of the speeds.
#[test]
fn a_controller_that_is_gone_is_noticed_though_no_speed_changes() {
    for (series, leds) in [(Series::Plus, true), (Series::Plus, false), (Series::Quad, true), (Series::Quad, false)] {
        let (io, pulled) = pulled::cable(io(obeys));
        let mut c = Controller::open(io, series, test_info(DRIVER)).unwrap();
        c.start().unwrap();
        for z in (0..PORTS).filter(|_| !leds) {
            c.set_zone_size(z, 0).unwrap();
        }
        assert_eq!(pulled::noticed(&mut c, "port1", &pulled, |_| ()), Some(1), "{series:?} {leds}");
    }
}
