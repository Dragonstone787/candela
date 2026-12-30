use super::kernel::{self, Sysfs};
use super::protocol::{self, MESSAGE, REPORT, Rail, Reply, reg};
use super::*;
use crate::hid_util::MockIo;
use std::collections::{BTreeMap, VecDeque};
use std::path::Path;
use std::sync::{Arc, Mutex};

/// A 64-byte message: `head`, then zeros (every golden packet of section 13 is so).
fn msg(head: &[u8]) -> Vec<u8> {
    let mut v = vec![0u8; MESSAGE];
    v[..head.len()].copy_from_slice(head);
    v
}

/// The same message as written: the absent report id 00 in front.
fn written(head: &[u8]) -> Vec<u8> {
    let mut v = vec![0u8];
    v.extend(msg(head));
    v
}

fn link(io: MockIo) -> Link<MockIo> {
    Link {
        io,
        guard: Guard::none(),
    }
}

// ---- Golden packets (section 13) ----

#[test]
fn p1_p2_the_wake_up_message_and_its_answer() {
    let io = MockIo::new();
    io.push_reply(msg(&[0xFE, 0x03, 0x48, 0x58, 0x38, 0x35, 0x30, 0x69]));
    let mut l = link(io.clone());
    assert_eq!(l.wake().unwrap().as_deref(), Some("HX850i"));
    assert_eq!(io.writes(), vec![written(&[0xFE, 0x03, 0x00])]);
    assert_eq!(protocol::wake().to_vec(), written(&[0xFE, 0x03, 0x00]));
}

#[test]
fn p3_the_12v_rail_selection() {
    let io = MockIo::new();
    // The answer echoes `02 00`; what follows is left over in the buffer.
    io.push_reply(msg(&[0x02, 0x00, 0x77, 0x66]));
    let mut l = link(io.clone());
    assert!(matches!(
        l.ask(&protocol::select(Rail::V12)),
        Ok(Answer::Value(_))
    ));
    assert_eq!(io.writes(), vec![written(&[0x02, 0x00, 0x00])]);
    assert_eq!(
        protocol::select(Rail::V5).to_vec(),
        written(&[0x02, 0x00, 0x01])
    );
    assert_eq!(
        protocol::select(Rail::V3_3).to_vec(),
        written(&[0x02, 0x00, 0x02])
    );
}

#[test]
fn p4_p5_the_rail_voltage_read_and_its_answer() {
    let io = MockIo::new();
    io.push_reply(msg(&[0x03, 0x8B, 0x06, 0xD3]));
    let mut l = link(io.clone());
    let Ok(Answer::Value(v)) = l.ask(&protocol::read(reg::RAIL_VOLTAGE)) else {
        panic!("no value");
    };
    assert_eq!(io.writes(), vec![written(&[0x03, 0x8B, 0x00])]);
    assert_eq!(protocol::linear_value(&v), 12.09375);
}

#[test]
fn p6_total_output_power() {
    let io = MockIo::new();
    io.push_reply(msg(&[0x03, 0xEE, 0x6D, 0xF9]));
    let mut l = link(io.clone());
    let Ok(Answer::Value(v)) = l.ask(&protocol::read(reg::OUTPUT_POWER)) else {
        panic!("no value");
    };
    assert_eq!(io.writes(), vec![written(&[0x03, 0xEE, 0x00])]);
    assert_eq!(protocol::linear_value(&v), 182.5);
}

#[test]
fn p7_the_first_temperature() {
    assert_eq!(
        protocol::linear_value(&msg(&[0x03, 0x8D, 0x9A, 0xF0])),
        38.5
    );
    assert_eq!(
        protocol::read(reg::TEMPERATURE_1).to_vec(),
        written(&[0x03, 0x8D, 0x00])
    );
}

#[test]
fn p8_the_uptime_since_power_on() {
    assert_eq!(
        protocol::seconds(&msg(&[0x03, 0xD2, 0x13, 0x30, 0x00, 0x00])),
        12_307
    );
    assert_eq!(
        protocol::read(reg::UPTIME).to_vec(),
        written(&[0x03, 0xD2, 0x00])
    );
}

#[test]
fn linear11_takes_both_fields_as_signed() {
    // Exponent 0, mantissa 1.
    assert_eq!(protocol::linear11(0x01, 0x00), 1.0);
    // A negative mantissa: 7FFh is −1.
    assert_eq!(protocol::linear11(0xFF, 0x07), -1.0);
    // A positive exponent: 2 × 2³.
    assert_eq!(protocol::linear11(0x02, 0x18), 16.0);
    // Exponent −16 (10000b), mantissa 1024 is −1024: −1024 / 65536.
    assert_eq!(protocol::linear11(0x00, 0x84), -1024.0 / 65536.0);
}

#[test]
fn text_stops_at_the_first_zero_and_takes_plain_text_only() {
    assert_eq!(
        protocol::text(&msg(b"\x03\x9AHX1500i\0junk")).as_deref(),
        Some("HX1500i")
    );
    assert_eq!(protocol::text(&msg(&[0x03, 0x9A])), None);
    assert_eq!(protocol::text(&msg(&[0x03, 0x9A, 0x01, 0x41])), None);
}

// ---- The allow-list (sections 6.1 and 11) ----

/// A report as written, made of `head` and zeros.
fn report(head: &[u8]) -> [u8; REPORT] {
    let mut r = [0u8; REPORT];
    r[1..=head.len()].copy_from_slice(head);
    r
}

#[test]
fn every_request_the_driver_makes_passes() {
    assert!(protocol::check(&protocol::wake()).is_ok());
    for rail in Rail::ALL {
        assert!(protocol::check(&protocol::select(rail)).is_ok());
    }
    let reads = [
        reg::INPUT_VOLTAGE,
        reg::INPUT_CURRENT,
        reg::TEMPERATURE_1,
        reg::TEMPERATURE_2,
        reg::FAN_SPEED,
        reg::FAN_DUTY,
        reg::OUTPUT_POWER,
        reg::UPTIME,
        reg::RAIL_VOLTAGE,
        reg::RAIL_CURRENT,
        reg::RAIL_POWER,
        reg::VENDOR,
        reg::PRODUCT,
        reg::FAN_MODE,
        reg::OCP_MODE,
    ];
    for r in reads {
        assert!(protocol::check(&protocol::read(r)).is_ok(), "{r:02X}");
    }
    let mut items = ROUND.to_vec();
    for rail in Rail::ALL {
        items.extend(rail_items(rail));
    }
    for it in items {
        assert!(
            protocol::check(&protocol::read(it.register)).is_ok(),
            "{}",
            it.key
        );
    }
}

#[test]
fn section_11_power_supply_fan_mode_writes_are_refused() {
    for mode in [0x00, 0x01] {
        assert!(
            protocol::check(&report(&[0x02, 0xF0, mode])).is_err(),
            "02 F0 {mode:02X}"
        );
    }
}

#[test]
fn section_11_power_supply_fan_duty_writes_are_refused() {
    for duty in 0..=255u8 {
        assert!(
            protocol::check(&report(&[0x02, 0x3B, duty])).is_err(),
            "02 3B {duty:02X}"
        );
    }
}

#[test]
fn section_11_ocp_mode_writes_are_refused() {
    for mode in [0x01, 0x02] {
        assert!(
            protocol::check(&report(&[0x02, 0xD8, mode])).is_err(),
            "02 D8 {mode:02X}"
        );
    }
}

#[test]
fn section_11_no_write_but_the_rail_selection() {
    for command in 0x01..=0xFFu8 {
        for parameter in [0x00, 0x01, 0x02, 0xFF] {
            assert!(
                protocol::check(&report(&[0x02, command, parameter])).is_err(),
                "02 {command:02X} {parameter:02X}"
            );
        }
    }
    // The selection names one of the three rails only.
    for rail in 0x03..=0xFFu8 {
        assert!(
            protocol::check(&report(&[0x02, 0x00, rail])).is_err(),
            "02 00 {rail:02X}"
        );
    }
}

#[test]
fn section_11_nothing_but_reads_and_the_wake_up_message_besides() {
    for kind in 0..=0xFFu8 {
        if matches!(kind, 0x02 | 0x03 | 0xFE) {
            continue;
        }
        for command in [0x00, 0x03, 0x3B, 0x8B, 0xF0, 0xFF] {
            assert!(
                protocol::check(&report(&[kind, command, 0x00])).is_err(),
                "{kind:02X} {command:02X}"
            );
        }
    }
    // FE only as FE 03 00.
    for command in (0..=0xFFu8).filter(|&c| c != 0x03) {
        assert!(protocol::check(&report(&[0xFE, command, 0x00])).is_err());
    }
    assert!(protocol::check(&report(&[0xFE, 0x03, 0x01])).is_err());
}

#[test]
fn reads_only_of_the_registers_read_and_in_their_shape() {
    let allowed = [
        0x88, 0x89, 0x8D, 0x8E, 0x90, 0x3B, 0xEE, 0xD2, 0x8B, 0x8C, 0x96, 0x99, 0x9A, 0xF0, 0xD8,
    ];
    for register in 0..=0xFFu8 {
        assert_eq!(
            protocol::check(&report(&[0x03, register, 0x00])).is_ok(),
            allowed.contains(&register),
            "03 {register:02X} 00"
        );
    }
    // Not read (section 6.1), so not let through: input power, the "firmware",
    // the limits, the total uptime.
    for register in [0x97, 0xD4, 0x40, 0x44, 0x46, 0x4F, 0xD1] {
        assert!(protocol::check(&report(&[0x03, register, 0x00])).is_err());
    }
    // A parameter, a byte after it, a report id or another length: refused.
    assert!(protocol::check(&report(&[0x03, 0x8B, 0x01])).is_err());
    let mut tail = protocol::read(reg::RAIL_VOLTAGE);
    tail[64] = 0x01;
    assert!(protocol::check(&tail).is_err());
    let mut id = protocol::read(reg::RAIL_VOLTAGE);
    id[0] = 0x03;
    assert!(protocol::check(&id).is_err());
    assert!(protocol::check(&protocol::read(reg::RAIL_VOLTAGE)[1..]).is_err());
    assert!(protocol::check(&[0u8; 66]).is_err());
}

#[test]
fn the_link_refuses_before_writing() {
    let io = MockIo::new();
    let mut l = link(io.clone());
    for head in [[0x02, 0xF0, 0x01], [0x02, 0x3B, 0x50], [0x02, 0xD8, 0x02]] {
        assert!(matches!(l.send(&report(&head)), Err(PsuError::Refused(_))));
    }
    assert!(io.writes().is_empty());
}

// ---- Answers (section 5.1) ----

#[test]
fn answers_are_matched_by_their_first_two_bytes() {
    let read = protocol::read(reg::RAIL_VOLTAGE);
    assert_eq!(
        protocol::reply(&read, &msg(&[0x03, 0x8B, 0x06, 0xD3])),
        Reply::Answer
    );
    assert_eq!(protocol::reply(&read, &msg(&[0x03, 0x00])), Reply::Unknown);
    assert_eq!(
        protocol::reply(&read, &msg(&[0x03, 0xFE])),
        Reply::WakeFirst
    );
    // Another program's read, or an older answer.
    assert_eq!(
        protocol::reply(&read, &msg(&[0x03, 0x8C, 0x01, 0x02])),
        Reply::Other
    );
    assert_eq!(protocol::reply(&read, &msg(&[0x02, 0x00])), Reply::Other);
    assert_eq!(protocol::reply(&read, &[0x03, 0x8B]), Reply::Other);
    // The rail selection's command is 00: its echo answers it.
    assert_eq!(
        protocol::reply(&protocol::select(Rail::V5), &msg(&[0x02, 0x00])),
        Reply::Answer
    );
    // The wake-up message's answer.
    assert_eq!(
        protocol::reply(&protocol::wake(), &msg(&[0xFE, 0x03, b'H'])),
        Reply::Answer
    );
}

#[test]
fn answers_to_other_requests_are_skipped() {
    let io = MockIo::new();
    io.push_reply(msg(&[0x03, 0x8C, 0x10, 0x00]));
    io.push_reply(msg(&[0x02, 0x00]));
    io.push_reply(msg(&[0x03, 0x8B, 0x06, 0xD3]));
    let mut l = link(io.clone());
    let Ok(Answer::Value(v)) = l.ask(&protocol::read(reg::RAIL_VOLTAGE)) else {
        panic!("no value");
    };
    assert_eq!(protocol::linear_value(&v), 12.09375);
    assert_eq!(io.writes().len(), 1);
}

#[test]
fn a_request_without_an_answer_goes_out_once_more() {
    let io = MockIo::new();
    let mut l = link(io.clone());
    assert!(matches!(
        l.ask(&protocol::read(reg::FAN_SPEED)),
        Err(PsuError::Timeout)
    ));
    assert_eq!(
        io.writes(),
        vec![written(&[0x03, 0x90]), written(&[0x03, 0x90])]
    );
}

#[test]
fn fe_asks_for_the_wake_up_message_then_the_request_once_more() {
    let io = MockIo::new();
    io.push_reply(msg(&[0x03, 0xFE]));
    io.push_reply(msg(&[0xFE, 0x03, b'R', b'M', b'8', b'5', b'0', b'i']));
    io.push_reply(msg(&[0x03, 0x8D, 0x9A, 0xF0]));
    let mut l = link(io.clone());
    let Ok(Answer::Value(v)) = l.ask(&protocol::read(reg::TEMPERATURE_1)) else {
        panic!("no value");
    };
    assert_eq!(protocol::linear_value(&v), 38.5);
    assert_eq!(
        io.writes(),
        vec![
            written(&[0x03, 0x8D]),
            written(&[0xFE, 0x03]),
            written(&[0x03, 0x8D])
        ]
    );
    // Still asleep after the wake-up message: given up.
    let io = MockIo::new();
    io.push_reply(msg(&[0x03, 0xFE]));
    io.push_reply(msg(&[0xFE, 0x03, b'H']));
    io.push_reply(msg(&[0x03, 0xFE]));
    let mut l = link(io.clone());
    assert!(matches!(
        l.ask(&protocol::read(reg::TEMPERATURE_1)),
        Err(PsuError::Asleep)
    ));
    assert_eq!(io.writes().len(), 3);
}

// ---- A power supply to talk to ----

/// What a scripted power supply holds.
#[derive(Default)]
struct PsuState {
    /// Answers FE in byte 1 until it gets the wake-up message.
    asleep: bool,
    name: Vec<u8>,
    /// Value bytes by register (from byte 2 of the answer).
    values: BTreeMap<u8, Vec<u8>>,
    /// Rail registers' value bytes by rail and register.
    rails: BTreeMap<(u8, u8), Vec<u8>>,
    /// Registers it doesn't know (answered with 00).
    unknown: Vec<u8>,
    /// Registers it never answers.
    silent: Vec<u8>,
    /// Nothing answers at all.
    gone: bool,
    rail: u8,
    writes: Vec<Vec<u8>>,
    pending: VecDeque<Vec<u8>>,
}

#[derive(Clone, Default)]
struct FakePsu(Arc<Mutex<PsuState>>);

impl FakePsu {
    /// An HX850i at work: the values of section 13's examples.
    fn hx850i() -> Self {
        let f = FakePsu::default();
        {
            let mut s = f.0.lock().unwrap();
            s.name = b"HX850i".to_vec();
            s.values.insert(0x99, b"CORSAIR".to_vec());
            s.values.insert(0x9A, b"HX850i".to_vec());
            s.values.insert(0xF0, vec![0x00]);
            s.values.insert(0xD8, vec![0x01]);
            // 230 V: mantissa 230, exponent 0.
            s.values.insert(0x88, vec![0xE6, 0x00]);
            // 1.25 A: mantissa 5, exponent −2.
            s.values.insert(0x89, vec![0x05, 0xF0]);
            s.values.insert(0x8D, vec![0x9A, 0xF0]);
            // 33 °C.
            s.values.insert(0x8E, vec![0x21, 0x00]);
            // 0 rpm: the fan stands still at low load.
            s.values.insert(0x90, vec![0x00, 0x00]);
            s.values.insert(0x3B, vec![0x28]);
            s.values.insert(0xEE, vec![0x6D, 0xF9]);
            s.values.insert(0xD2, vec![0x13, 0x30, 0x00, 0x00]);
            s.rails.insert((0, 0x8B), vec![0x06, 0xD3]);
            // 10 A, 120 W.
            s.rails.insert((0, 0x8C), vec![0x0A, 0x00]);
            s.rails.insert((0, 0x96), vec![0x78, 0x00]);
            // 5 V, 2 A, 10 W.
            s.rails.insert((1, 0x8B), vec![0x05, 0x00]);
            s.rails.insert((1, 0x8C), vec![0x02, 0x00]);
            s.rails.insert((1, 0x96), vec![0x0A, 0x00]);
            // 3.25 V (13 / 4), 1 A, 3.25 W.
            s.rails.insert((2, 0x8B), vec![0x0D, 0xF0]);
            s.rails.insert((2, 0x8C), vec![0x01, 0x00]);
            s.rails.insert((2, 0x96), vec![0x0D, 0xF0]);
        }
        f
    }

    fn state(&self) -> std::sync::MutexGuard<'_, PsuState> {
        self.0.lock().unwrap()
    }

    /// What was written, without the report id, as (byte 0, byte 1, byte 2).
    fn requests(&self) -> Vec<(u8, u8, u8)> {
        self.state()
            .writes
            .iter()
            .map(|w| (w[1], w[2], w[3]))
            .collect()
    }
}

impl HidIo for FakePsu {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        let mut s = self.0.lock().unwrap();
        assert!(
            protocol::check(data).is_ok(),
            "a refused request reached the device: {data:02X?}"
        );
        s.writes.push(data.to_vec());
        if s.gone {
            return Ok(data.len());
        }
        let (kind, command, parameter) = (data[1], data[2], data[3]);
        let mut answer = vec![0u8; MESSAGE];
        answer[0] = kind;
        if s.asleep && kind != 0xFE {
            answer[1] = 0xFE;
            s.pending.push_back(answer);
            return Ok(data.len());
        }
        let value: Option<Vec<u8>> = match kind {
            0xFE => {
                s.asleep = false;
                Some(s.name.clone())
            }
            0x02 => {
                s.rail = parameter;
                Some(Vec::new())
            }
            _ if s.silent.contains(&command) => None,
            _ if s.unknown.contains(&command) => {
                s.pending.push_back(answer);
                return Ok(data.len());
            }
            _ => s
                .rails
                .get(&(s.rail, command))
                .or_else(|| s.values.get(&command))
                .cloned(),
        };
        if let Some(value) = value {
            answer[1] = command;
            answer[2..2 + value.len()].copy_from_slice(&value);
            s.pending.push_back(answer);
        }
        Ok(data.len())
    }

    fn read_timeout(&mut self, buf: &mut [u8], _timeout_ms: i32) -> DeviceResult<usize> {
        match self.0.lock().unwrap().pending.pop_front() {
            Some(r) => {
                let n = r.len().min(buf.len());
                buf[..n].copy_from_slice(&r[..n]);
                Ok(n)
            }
            None => Err(DeviceError::Timeout),
        }
    }

    fn send_feature_report(&mut self, _data: &[u8]) -> DeviceResult<()> {
        panic!("no feature reports on these power supplies");
    }

    fn get_feature_report(&mut self, _buf: &mut [u8]) -> DeviceResult<usize> {
        panic!("no feature reports on these power supplies");
    }
}

fn meta() -> Meta {
    Meta {
        id: "corsair_psu:1b1c:1c06:usb-0000:00:14.0-3:1.0".into(),
        location: "/dev/hidraw3".into(),
    }
}

fn open_fake(fake: &FakePsu) -> Psu<FakePsu> {
    connect(fake.clone(), "HX850i", meta(), Guard::none()).unwrap()
}

fn value(psu: &mut Psu<FakePsu>, key: &str) -> Option<f64> {
    let id = format!("{}/{key}", psu.info.id);
    psu.sensor_readings()
        .into_iter()
        .find(|r| r.id == id)
        .map(|r| r.value)
}

#[test]
fn opening_wakes_it_and_reads_its_names_and_modes_once() {
    let fake = FakePsu::hx850i();
    fake.state().asleep = true;
    // An answer left over from another program is emptied first.
    fake.state()
        .pending
        .push_back(msg(&[0x03, 0x8B, 0x01, 0x02]));
    let psu = open_fake(&fake);
    assert_eq!(
        fake.requests(),
        vec![
            (0xFE, 0x03, 0x00),
            (0x03, 0x99, 0x00),
            (0x03, 0x9A, 0x00),
            (0x03, 0xF0, 0x00),
            (0x03, 0xD8, 0x00)
        ]
    );
    assert_eq!(psu.info.name, "Corsair HX850i");
    assert_eq!(psu.info.kind, DeviceKind::PowerSupply);
    assert_eq!(psu.info.serial, None);
    let notes = psu.capabilities().notes;
    assert!(notes.iter().any(|n| n.contains("own curve")), "{notes:?}");
    assert!(notes.iter().any(|n| n.contains("single-rail")), "{notes:?}");
    assert!(notes.iter().any(|n| n.contains("iCUE")), "{notes:?}");
}

#[test]
fn a_power_supply_that_doesnt_answer_isnt_opened() {
    let fake = FakePsu::hx850i();
    fake.state().gone = true;
    let Err(e) = connect(fake.clone(), "HX850i", meta(), Guard::none()) else {
        panic!("opened");
    };
    assert!(e.contains("wake-up"), "{e}");
    // The wake-up message, once more after no answer, and nothing else.
    assert_eq!(
        fake.requests(),
        vec![(0xFE, 0x03, 0x00), (0xFE, 0x03, 0x00)]
    );
}

#[test]
fn a_round_reads_in_section_7_1_order_and_shows_every_value() {
    let fake = FakePsu::hx850i();
    let mut psu = open_fake(&fake);
    fake.state().writes.clear();
    psu.start().unwrap();
    let mut expected = vec![
        (0x03, 0x88, 0x00),
        (0x03, 0x89, 0x00),
        (0x03, 0x8D, 0x00),
        (0x03, 0x8E, 0x00),
        (0x03, 0x90, 0x00),
        (0x03, 0x3B, 0x00),
        (0x03, 0xEE, 0x00),
        (0x03, 0xD2, 0x00),
    ];
    for rail in 0..3 {
        expected.extend([
            (0x02, 0x00, rail),
            (0x03, 0x8B, 0x00),
            (0x03, 0x8C, 0x00),
            (0x03, 0x96, 0x00),
        ]);
    }
    assert_eq!(fake.requests(), expected);
    assert_eq!(value(&mut psu, "input_voltage"), Some(230.0));
    assert_eq!(value(&mut psu, "input_current"), Some(1.25));
    assert_eq!(value(&mut psu, "temperature1"), Some(38.5));
    assert_eq!(value(&mut psu, "temperature2"), Some(33.0));
    assert_eq!(value(&mut psu, "fan"), Some(0.0));
    assert_eq!(value(&mut psu, "fan_duty"), Some(40.0));
    assert_eq!(value(&mut psu, "output_power"), Some(182.5));
    assert_eq!(value(&mut psu, "uptime"), Some(12_307.0 / 3600.0));
    assert_eq!(value(&mut psu, "12v_voltage"), Some(12.09375));
    assert_eq!(value(&mut psu, "12v_current"), Some(10.0));
    assert_eq!(value(&mut psu, "12v_power"), Some(120.0));
    assert_eq!(value(&mut psu, "5v_voltage"), Some(5.0));
    assert_eq!(value(&mut psu, "3v3_voltage"), Some(3.25));
    let readings = psu.sensor_readings();
    assert_eq!(readings.len(), 17);
    let by_id = |key: &str| {
        readings
            .iter()
            .find(|r| r.id.ends_with(&format!("/{key}")))
            .unwrap()
            .clone()
    };
    assert_eq!(
        (
            by_id("12v_voltage").kind,
            by_id("12v_voltage").label.as_str()
        ),
        (SensorKind::Voltage, "12 V rail voltage")
    );
    assert_eq!(
        (by_id("3v3_power").kind, by_id("3v3_power").unit.as_str()),
        (SensorKind::Power, "W")
    );
    assert_eq!(
        (by_id("fan").kind, by_id("fan").unit.as_str()),
        (SensorKind::Fan, "RPM")
    );
    assert_eq!(
        (by_id("fan_duty").kind, by_id("fan_duty").unit.as_str()),
        (SensorKind::Load, "%")
    );
    assert_eq!(by_id("uptime").unit, "h");
    assert!(
        readings
            .iter()
            .all(|r| r.id.starts_with(&psu.info.id) && r.hardware == "Corsair HX850i")
    );
    // Every second, not more often.
    fake.state().writes.clear();
    psu.keepalive().unwrap();
    assert!(fake.requests().is_empty());
    psu.polled = Some(Instant::now() - POLL);
    psu.keepalive().unwrap();
    assert_eq!(fake.requests().len(), expected.len());
}

#[test]
fn a_register_the_model_doesnt_know_is_dropped_after_three_rounds() {
    // An RM1000i: no input current.
    let fake = FakePsu::hx850i();
    fake.state().unknown.push(0x89);
    let mut psu = open_fake(&fake);
    for _ in 0..3 {
        psu.polled = None;
        psu.keepalive().unwrap();
        assert_eq!(value(&mut psu, "input_current"), None);
        assert!(value(&mut psu, "input_voltage").is_some());
    }
    fake.state().writes.clear();
    psu.polled = None;
    psu.keepalive().unwrap();
    assert!(!fake.requests().contains(&(0x03, 0x89, 0x00)));
    assert_eq!(fake.requests().len(), 19);
}

/// One "unknown" that answered another program's request costs a reading once.
#[test]
fn one_unknown_answer_doesnt_drop_a_register() {
    let fake = FakePsu::hx850i();
    let mut psu = open_fake(&fake);
    fake.state().unknown.push(0x89);
    psu.start().unwrap();
    assert_eq!(value(&mut psu, "input_current"), None);
    fake.state().unknown.clear();
    psu.polled = None;
    psu.keepalive().unwrap();
    assert_eq!(value(&mut psu, "input_current"), Some(1.25));
}

/// An answer left over from another program's request, or from one of Candela's
/// that timed out, isn't taken for the next one's.
#[test]
fn a_waiting_answer_is_dropped_before_a_request() {
    let fake = FakePsu::hx850i();
    let mut psu = open_fake(&fake);
    // 100 V for the input voltage, the first request of the round.
    fake.state()
        .pending
        .push_back(msg(&[0x03, 0x88, 0x64, 0x00]));
    psu.start().unwrap();
    assert_eq!(value(&mut psu, "input_voltage"), Some(230.0));
}

#[test]
fn a_second_temperature_of_zero_is_absent() {
    // The HX1500i.
    let fake = FakePsu::hx850i();
    fake.state().values.insert(0x8E, vec![0x00, 0x00]);
    let mut psu = open_fake(&fake);
    psu.start().unwrap();
    assert_eq!(value(&mut psu, "temperature2"), None);
    assert_eq!(value(&mut psu, "temperature1"), Some(38.5));
}

#[test]
fn a_register_without_answers_is_dropped_after_three_rounds() {
    let fake = FakePsu::hx850i();
    fake.state().silent.push(0x3B);
    let mut psu = open_fake(&fake);
    for _ in 0..3 {
        psu.polled = None;
        psu.keepalive().unwrap();
        assert_eq!(value(&mut psu, "fan_duty"), None);
        assert!(value(&mut psu, "output_power").is_some());
    }
    fake.state().writes.clear();
    psu.polled = None;
    psu.keepalive().unwrap();
    assert!(!fake.requests().contains(&(0x03, 0x3B, 0x00)));
}

#[test]
fn a_round_stops_when_the_power_supply_stops_answering() {
    let fake = FakePsu::hx850i();
    let mut psu = open_fake(&fake);
    psu.start().unwrap();
    assert!(!psu.sensor_readings().is_empty());
    fake.state().gone = true;
    fake.state().writes.clear();
    psu.polled = None;
    assert!(matches!(psu.keepalive(), Err(DeviceError::Timeout)));
    // Two reads, each sent twice: then the round stops.
    assert_eq!(
        fake.requests(),
        vec![(0x03, 0x88, 0x00); 2]
            .into_iter()
            .chain(vec![(0x03, 0x89, 0x00); 2])
            .collect::<Vec<_>>()
    );
    // The last round's readings go stale.
    psu.read_at = Some(Instant::now() - STALE);
    assert!(psu.sensor_readings().is_empty());
}

#[test]
fn after_a_stop_the_next_start_wakes_it_first() {
    let fake = FakePsu::hx850i();
    let mut psu = open_fake(&fake);
    psu.start().unwrap();
    fake.state().writes.clear();
    psu.stop().unwrap();
    // Stopping sends nothing: Candela changed nothing.
    assert!(fake.requests().is_empty());
    // A resume: the power supply switched its controller off.
    fake.state().asleep = true;
    psu.start().unwrap();
    assert_eq!(fake.requests()[0], (0xFE, 0x03, 0x00));
    assert_eq!(fake.requests()[1], (0x03, 0x88, 0x00));
    assert!(value(&mut psu, "output_power").is_some());
}

#[test]
fn an_fe_answer_mid_round_brings_the_wake_up_message() {
    let fake = FakePsu::hx850i();
    let mut psu = open_fake(&fake);
    fake.state().asleep = true;
    fake.state().writes.clear();
    psu.start().unwrap();
    assert_eq!(
        &fake.requests()[..3],
        &[(0x03, 0x88, 0x00), (0xFE, 0x03, 0x00), (0x03, 0x88, 0x00)]
    );
    assert_eq!(value(&mut psu, "input_voltage"), Some(230.0));
}

#[test]
fn it_is_a_device_with_readings_only() {
    let fake = FakePsu::hx850i();
    let mut psu = open_fake(&fake);
    assert!(psu.zones().is_empty());
    assert_eq!(psu.total_leds(), 0);
    let caps = psu.capabilities();
    assert_eq!(caps.output, OutputMode::EffectsOnly);
    assert_eq!(caps.keepalive_ms, Some(2000));
    assert!(psu.fan_channels().is_empty());
    assert!(
        psu.set_fan("fan", candela_core::FanSet::Duty(50.0))
            .is_err()
    );
    assert_eq!(psu.resend(), Resend::NEVER);
    assert!(!psu.sleep_lighting().any());
    // Nothing is read before the first round.
    assert!(psu.sensor_readings().is_empty());
    assert!(psu.write_frame(&[Rgb::WHITE]).is_err());
    assert!(psu.sensor_readings().is_empty());
    // An empty frame, which the service may send in place of a keepalive, brings
    // the round too.
    assert!(psu.write_frame(&[]).is_ok());
    assert_eq!(value(&mut psu, "input_voltage"), Some(230.0));
}

// ---- Which devices it opens (section 2) ----

#[test]
fn the_table_is_section_2_1() {
    let pids: Vec<u16> = SUPPORTED.iter().map(|e| e.pid.unwrap()).collect();
    assert_eq!(
        pids,
        [
            0x1C03, 0x1C04, 0x1C05, 0x1C06, 0x1C07, 0x1C08, 0x1C09, 0x1C0A, 0x1C0B, 0x1C0C, 0x1C0D,
            0x1C1E, 0x1C1F, 0x1C23, 0x1C27
        ]
    );
    for e in SUPPORTED {
        assert_eq!(
            (
                e.driver,
                e.vid,
                e.interface,
                e.usage_page,
                e.usage,
                e.experimental
            ),
            (DRIVER, 0x1B1C, Some(0), Some(0xFF00), Some(0x01), true)
        );
    }
}

#[test]
fn only_its_own_ids_on_the_vendor_collection_are_opened() {
    let entry = &SUPPORTED[3];
    assert_eq!(admit(0x1B1C, 0x1C06, (0xFF00, 0x01), entry), Ok("HX850i"));
    // Another collection.
    assert!(admit(0x1B1C, 0x1C06, (0x0001, 0x02), entry).is_err());
    // An id a device rule handed over as an HX850i.
    assert!(admit(0x1B1C, 0x1C3A, (0xFF00, 0x01), entry).is_err());
    // The AXi power supplies, the serial dongle, a Hydro cooler: never.
    for pid in [0x1C00, 0x1C02, 0x1C0E, 0x1C0F, 0x1C10, 0x1C11, 0x0C17] {
        assert!(
            admit(0x1B1C, pid, (0xFF00, 0x01), entry).is_err(),
            "{pid:04x}"
        );
    }
    // An HX850i's ids with another of the table's entries.
    assert!(admit(0x1B1C, 0x1C06, (0xFF00, 0x01), &SUPPORTED[0]).is_err());
    assert!(admit(0x1B1D, 0x1C06, (0xFF00, 0x01), entry).is_err());
}

// ---- Linux: the kernel's driver (section 12) ----

/// A stand-in for sysfs: links and files by path.
#[derive(Default)]
struct FakeSysfs {
    links: BTreeMap<String, String>,
    files: BTreeMap<String, String>,
}

impl Sysfs for FakeSysfs {
    fn link_name(&self, path: &Path) -> Option<String> {
        self.links.get(path.to_str()?).cloned()
    }

    fn entries(&self, path: &Path) -> Vec<String> {
        let dir = format!("{}/", path.to_str().unwrap_or_default());
        let mut out: Vec<String> = self
            .files
            .keys()
            .filter_map(|f| f.strip_prefix(&dir))
            .filter_map(|rest| rest.split('/').next())
            .map(str::to_string)
            .collect();
        out.dedup();
        out
    }

    fn read(&self, path: &Path) -> Option<String> {
        self.files.get(path.to_str()?).cloned()
    }
}

const DEVICE: &str = "/sys/class/hidraw/hidraw3/device";

#[cfg(not(windows))]
#[test]
fn bound_to_the_kernel_driver_it_is_left_alone() {
    let mut fs = FakeSysfs::default();
    fs.links
        .insert(format!("{DEVICE}/driver"), "corsair-psu".into());
    let why = kernel::owner(&fs, "/dev/hidraw3").unwrap();
    assert!(
        why.contains("corsair-psu") && why.contains("Sensors"),
        "{why}"
    );
}

#[cfg(not(windows))]
#[test]
fn the_kernel_drivers_hwmon_device_is_enough_to_tell() {
    let mut fs = FakeSysfs::default();
    fs.links
        .insert(format!("{DEVICE}/driver"), "some-other-name".into());
    fs.files
        .insert(format!("{DEVICE}/hwmon/hwmon7/name"), "corsairpsu\n".into());
    assert!(kernel::owner(&fs, "/dev/hidraw3").is_some());
}

#[test]
fn with_the_generic_driver_candela_opens_it() {
    let mut fs = FakeSysfs::default();
    fs.links
        .insert(format!("{DEVICE}/driver"), "hid-generic".into());
    fs.files
        .insert(format!("{DEVICE}/hwmon/hwmon2/name"), "something\n".into());
    assert_eq!(kernel::owner(&fs, "/dev/hidraw3"), None);
    // Nothing in sysfs (another node, or none at all).
    assert_eq!(kernel::owner(&FakeSysfs::default(), "/dev/hidraw3"), None);
    assert!(!kernel::bound(None, &[]));
    assert!(kernel::bound(Some("corsair-psu"), &[]));
    assert!(kernel::bound(None, &["corsairpsu".to_string()]));
    // Another power supply's node isn't this one's.
    let mut other = FakeSysfs::default();
    other.links.insert(
        "/sys/class/hidraw/hidraw4/device/driver".into(),
        "corsair-psu".into(),
    );
    assert_eq!(kernel::owner(&other, "/dev/hidraw3"), None);
}
