use super::gate::Gate;
use super::message::{self, FanMode, PumpMode};
use super::models::{self, MODELS, Model, NEVER};
use super::*;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

// ---- Golden packets (section 13) ----

/// A 64-byte message from (first byte, last byte, pattern) fields: each range is
/// filled with its pattern, repeated.
fn golden(fields: &[(usize, usize, &[u8])]) -> Vec<u8> {
    let mut m = vec![0u8; MESSAGE];
    for &(from, to, pattern) in fields {
        for (i, b) in m[from..=to].iter_mut().enumerate() {
            *b = pattern[i % pattern.len()];
        }
    }
    m
}

/// The message as written: the absent report id in front.
fn written(m: &[u8]) -> Vec<u8> {
    let mut v = vec![0u8];
    v.extend_from_slice(m);
    v
}

fn h1() -> Vec<u8> {
    golden(&[(0, 1, &[0x3F, 0x08]), (2, 2, &[0xFF]), (63, 63, &[0x6D])])
}

fn h2() -> Vec<u8> {
    let mut m = vec![0u8; MESSAGE];
    m[..32].copy_from_slice(&[
        0xFF, 0x08, 0x11, 0x14, 0x00, 0x34, 0x12, 0x40, 0x1F, 0x00, 0x02, 0x00, 0x00, 0x00, 0x66,
        0xA2, //
        0x03, 0x02, 0x00, 0x00, 0x00, 0x66, 0xA8, 0x03, 0x01, 0x00, 0x00, 0x00, 0x00, 0x28, 0x0A,
        0x00,
    ]);
    m[63] = 0xDF;
    m
}

fn h3() -> Vec<u8> {
    golden(&[
        (0, 1, &[0x3F, 0x11]),
        (2, 2, &[0x01]),
        (3, 3, &[0x01]),
        (4, 16, &[0xFF]),
        (17, 20, &[0x7F]),
        (21, 21, &[0xFF]),
        (22, 51, &[0x00, 0xFF, 0xFF, 0xFF, 0xFF]),
        (52, 52, &[0xFF]),
        (53, 62, &[0xFF]),
        (63, 63, &[0x53]),
    ])
}

fn map(counter_channel: u8, first: u8, crc: u8) -> Vec<u8> {
    let mut m = golden(&[
        (0, 1, &[0x3F, counter_channel]),
        (42, 62, &[0xFF]),
        (63, 63, &[crc]),
    ]);
    for n in 0..40 {
        m[2 + n] = first + n as u8;
    }
    m
}

fn h4() -> Vec<u8> {
    map(0x1A, 0x00, 0xCD)
}

fn h5() -> Vec<u8> {
    map(0x23, 0x28, 0x0D)
}

fn h6() -> Vec<u8> {
    golden(&[
        (0, 1, &[0x3F, 0x2C]),
        (2, 49, &[0x00, 0x80, 0xFF]),
        (50, 61, &[0xFF]),
        (62, 62, &[0x00]),
        (63, 63, &[0xFD]),
    ])
}

fn h7() -> Vec<u8> {
    golden(&[
        (0, 1, &[0x3F, 0x35]),
        (2, 13, &[0xFF, 0x00, 0x00]),
        (63, 63, &[0xFC]),
    ])
}

fn h8() -> Vec<u8> {
    golden(&[
        (0, 1, &[0x3F, 0x38]),
        (2, 5, &[0x14, 0x00, 0xFF, 0x05]),
        (6, 10, &[0xFF]),
        (11, 16, &[0x02, 0x00, 0x00, 0x00, 0x00, 0x66]),
        (17, 22, &[0x02, 0x00, 0x00, 0x00, 0x00, 0x66]),
        (23, 28, &[0x01, 0xFF, 0xFF, 0x00, 0x00, 0xFF]),
        (29, 29, &[0x07]),
        (63, 63, &[0xA1]),
    ])
}

fn h9() -> Vec<u8> {
    golden(&[
        (0, 1, &[0x3F, 0x43]),
        (2, 5, &[0x14, 0x00, 0xFF, 0x05]),
        (6, 10, &[0xFF]),
        (11, 16, &[0x02, 0x00, 0x00, 0x00, 0x00, 0x8C]),
        (17, 28, &[0xFF]),
        (29, 29, &[0x07]),
        (63, 63, &[0xCC]),
    ])
}

const ORANGE: Rgb = Rgb::new(0xFF, 0x80, 0x00);
const BLUE: Rgb = Rgb::new(0x00, 0x00, 0xFF);

#[test]
fn the_checksum_is_crc8_smbus() {
    assert_eq!(message::crc8(b"123456789"), 0xF4);
    for m in [h1(), h2(), h3(), h4(), h5(), h6(), h7(), h8(), h9()] {
        // Over bytes 1 to 62 it gives byte 63; over 1 to 63 it gives 00.
        assert_eq!(message::crc8(&m[1..63]), m[63]);
        assert_eq!(message::crc8(&m[1..64]), 0);
    }
}

#[test]
fn h1_the_status_request() {
    let r = message::report(
        message::sequence(1, channel::CONTROL),
        &message::status_request(),
    );
    assert_eq!(r.to_vec(), written(&h1()));
}

#[test]
fn h2_the_status_report() {
    let a = h2();
    assert!(message::good_answer(&a));
    let s = message::status(&a);
    assert_eq!(s.firmware, (1, 1, 20));
    assert_eq!(s.code, code::FINE);
    assert_eq!(s.liquid, 31.25);
    assert_eq!(
        (s.fans[0].mode, s.fans[0].duty, s.fans[0].rpm),
        (0x02, 0x66, 930)
    );
    assert_eq!(
        (s.fans[1].mode, s.fans[1].duty, s.fans[1].rpm),
        (0x02, 0x66, 936)
    );
    assert_eq!((s.pump_mode, s.pump_rpm), (0x01, 2600));
    assert!((message::duty_percent(s.fans[0].duty) - 40.0).abs() < 0.01);
    // A changed byte, or another marker: not an answer.
    let mut bad = a.clone();
    bad[20] ^= 1;
    assert!(!message::good_answer(&bad));
    let mut marker = a.clone();
    marker[0] = 0x3F;
    assert!(!message::good_answer(&marker));
    assert!(!message::good_answer(&a[..63]));
}

#[test]
fn h3_to_h7_the_lighting() {
    let r = |counter, ch, data: &message::Data| {
        message::report(message::sequence(counter, ch), data).to_vec()
    };
    assert_eq!(
        r(2, channel::SETUP, &message::direct_setup()),
        written(&h3())
    );
    assert_eq!(
        r(3, channel::MAP_1, &message::identity_map(0)),
        written(&h4())
    );
    assert_eq!(
        r(4, channel::MAP_2, &message::identity_map(40)),
        written(&h5())
    );
    let mut first = vec![ORANGE; 16];
    first.extend([Rgb::WHITE; 4]);
    assert_eq!(
        r(5, channel::COLOURS, &message::colours(&first)),
        written(&h6())
    );
    assert_eq!(
        r(6, channel::COLOURS + 1, &message::colours(&[BLUE; 4])),
        written(&h7())
    );
}

#[test]
fn h8_h9_the_cooling_settings() {
    let forty = message::duty_byte(40.0);
    let fifty_five = message::duty_byte(55.0);
    assert_eq!((forty, fifty_five), (0x66, 0x8C));
    let main = message::cooling(
        FanMode::Fixed(forty),
        FanMode::Fixed(forty),
        PumpMode::Balanced,
    );
    assert_eq!(
        message::report(message::sequence(7, channel::CONTROL), &main).to_vec(),
        written(&h8())
    );
    let third = message::third_fan(FanMode::Fixed(fifty_five));
    assert_eq!(
        message::report(message::sequence(8, channel::MAP_2), &third).to_vec(),
        written(&h9())
    );
}

#[test]
fn the_counter_runs_from_1_to_31_and_never_0() {
    assert_eq!(message::next_counter(0), 1);
    assert_eq!(message::next_counter(1), 2);
    assert_eq!(message::next_counter(30), 31);
    assert_eq!(message::next_counter(31), 1);
    assert_eq!(message::sequence(31, 7), 0xFF);
    assert_eq!(message::sequence(1, 0), 0x08);
}

#[test]
fn candelas_curve_is_rising_and_full_by_60() {
    let c = message::cooling(FanMode::Curve, FanMode::Curve, PumpMode::Quiet);
    let fan1: Vec<(u8, u8)> = c[28..42].chunks(2).map(|p| (p[0], p[1])).collect();
    let fan2: Vec<(u8, u8)> = c[42..56].chunks(2).map(|p| (p[0], p[1])).collect();
    assert_eq!(fan1, fan2);
    assert_eq!(fan1.len(), 7);
    assert!(fan1.windows(2).all(|w| w[1].0 > w[0].0 && w[1].1 >= w[0].1));
    assert_eq!(*fan1.last().unwrap(), (60, 0xFF));
    // Mode 00, no rpm or outside temperature, duty byte 00 (FF before the third
    // check, question 33 of the description); the pump quiet.
    assert_eq!(&c[9..15], &[0x00, 0, 0, 0, 0, 0x00]);
    assert_eq!(&c[15..21], &[0x00, 0, 0, 0, 0, 0x00]);
    assert_eq!(c[21], 0x00);
}

// ---- A cooler to talk to ----

#[derive(Clone, Copy)]
struct FanAt {
    mode: u8,
    duty: u8,
    rpm: u16,
}

struct CoolerState {
    firmware: (u8, u8, u8),
    code: u8,
    /// 1/256 °C.
    liquid: i16,
    fans: [FanAt; 3],
    pump: (u8, u16),
    /// Every report written (with the report id).
    writes: Vec<Vec<u8>>,
    pending: VecDeque<Vec<u8>>,
    /// The next answer reports this error (10 or 20) instead, with this counter.
    refuse_next: Vec<(u8, u8)>,
    /// Before each answer, one to another program's message.
    chatter: bool,
    /// No answers at all.
    gone: bool,
    /// The next message arrives, and the write reports an error all the same.
    fail_next: bool,
    /// Unplugged: every write fails, and nothing arrives.
    unplugged: bool,
}

#[derive(Clone)]
struct FakeHydro(Arc<Mutex<CoolerState>>);

impl FakeHydro {
    fn new() -> Self {
        FakeHydro(Arc::new(Mutex::new(CoolerState {
            firmware: (1, 1, 20),
            code: 0,
            liquid: 8000,
            fans: [
                FanAt {
                    mode: 0,
                    duty: 0x66,
                    rpm: 930,
                },
                FanAt {
                    mode: 0,
                    duty: 0x66,
                    rpm: 936,
                },
                FanAt {
                    mode: 0,
                    duty: 0x70,
                    rpm: 950,
                },
            ],
            pump: (0x01, 2600),
            writes: Vec::new(),
            pending: VecDeque::new(),
            refuse_next: Vec::new(),
            chatter: false,
            gone: false,
            fail_next: false,
            unplugged: false,
        })))
    }

    fn state(&self) -> std::sync::MutexGuard<'_, CoolerState> {
        self.0.lock().unwrap()
    }

    /// The messages written (without the report id).
    fn messages(&self) -> Vec<Vec<u8>> {
        self.state()
            .writes
            .iter()
            .map(|w| w[1..].to_vec())
            .collect()
    }

    /// The channels of the messages written, in order.
    fn channels(&self) -> Vec<u8> {
        self.messages().iter().map(|m| m[1] & 7).collect()
    }

    fn clear(&self) {
        self.state().writes.clear();
    }

    fn report(s: &CoolerState, sequence: u8, code: u8, liquid: i16) -> Vec<u8> {
        let mut r = vec![0u8; MESSAGE];
        r[0] = 0xFF;
        r[1] = sequence;
        r[2] = (s.firmware.0 << 4) | s.firmware.1;
        r[3] = s.firmware.2;
        r[4] = code;
        r[5..7].copy_from_slice(&0x1234u16.to_le_bytes());
        r[7..9].copy_from_slice(&liquid.to_le_bytes());
        for (f, (mode, duty, rpm)) in s
            .fans
            .iter()
            .zip([(10, 14, 15), (17, 21, 22), (38, 42, 43)])
        {
            r[mode] = f.mode;
            r[duty] = f.duty;
            r[rpm..rpm + 2].copy_from_slice(&f.rpm.to_le_bytes());
        }
        r[24] = s.pump.0;
        r[29..31].copy_from_slice(&s.pump.1.to_le_bytes());
        r[63] = message::crc8(&r[1..63]);
        r
    }
}

impl HidIo for FakeHydro {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        let mut s = self.0.lock().unwrap();
        if s.unplugged {
            return Err(DeviceError::Disconnected);
        }
        assert_eq!(data.len(), REPORT);
        assert_eq!((data[0], data[1]), (0x00, 0x3F), "{data:02X?}");
        assert_eq!(
            message::crc8(&data[2..REPORT]),
            0,
            "a bad checksum went out"
        );
        s.writes.push(data.to_vec());
        if std::mem::take(&mut s.fail_next) {
            return Err(DeviceError::Io("the write failed".into()));
        }
        if s.gone {
            return Ok(data.len());
        }
        let seq = data[2];
        if s.chatter {
            let other = message::sequence(if seq >> 3 == 17 { 18 } else { 17 }, 0);
            let r = Self::report(&s, other, 0, 99 * 256);
            s.pending.push_back(r);
        }
        let answer = if s.refuse_next.is_empty() {
            Self::report(&s, seq, s.code, s.liquid)
        } else {
            let (code, counter) = s.refuse_next.remove(0);
            let echoed = if code == code::SEQUENCE {
                message::sequence(counter, seq & 7)
            } else {
                seq
            };
            Self::report(&s, echoed, code, s.liquid)
        };
        s.pending.push_back(answer);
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
        panic!("no feature reports on these coolers");
    }

    fn get_feature_report(&mut self, _buf: &mut [u8]) -> DeviceResult<usize> {
        panic!("no feature reports on these coolers");
    }
}

fn model(pid: u16) -> &'static Model {
    models::model_of(pid).unwrap()
}

fn meta() -> Meta {
    Meta {
        id: "corsair_hydro:1b1c:0c18:usb-1-4:1.0".into(),
        location: "/dev/hidraw5".into(),
    }
}

fn open_fake(fake: &FakeHydro, pid: u16) -> Hydro<FakeHydro> {
    connect(
        fake.clone(),
        model(pid),
        meta(),
        Guard::none(),
        Timing::NONE,
    )
    .unwrap()
}

/// An H100i RGB PLATINUM: 24 LEDs, two fans.
const PLATINUM: u16 = 0x0C18;
const PLATINUM_SE: u16 = 0x0C19;
const PRO_XT_360: u16 = 0x0C22;
const ELITE_360: u16 = 0x0C37;
const PRO_XT_240: u16 = 0x0C20;
const H60I_PRO_XT: u16 = 0x0C29;

fn frame(pump: Rgb, fan1: Rgb, fan2: Rgb, per_fan: usize) -> Vec<Rgb> {
    let mut f = vec![pump; 16];
    f.extend(vec![fan1; per_fan]);
    f.extend(vec![fan2; per_fan]);
    f
}

#[test]
fn opening_and_starting_send_h1_then_h3_to_h7() {
    let fake = FakeHydro::new();
    let mut h = open_fake(&fake, PLATINUM);
    assert_eq!(fake.messages(), vec![h1()]);
    assert_eq!(h.info.firmware.as_deref(), Some("1.1.20"));
    assert_eq!(h.info.name, "Corsair H100i RGB PLATINUM");
    assert_eq!(h.info.kind, DeviceKind::Cooler);
    assert_eq!(h.info.serial, None);
    h.start().unwrap();
    h.write_frame(&frame(ORANGE, Rgb::WHITE, BLUE, 4)).unwrap();
    assert_eq!(fake.messages(), vec![h1(), h3(), h4(), h5(), h6(), h7()]);
    // Nothing went to the fans: no fan mode was picked.
    assert!(fake.messages().iter().all(|m| m[2] != message::COOLING));
}

#[test]
fn only_what_changed_goes_out_and_a_start_sends_the_whole_frame() {
    let fake = FakeHydro::new();
    let mut h = open_fake(&fake, PLATINUM);
    h.start().unwrap();
    let f = frame(ORANGE, Rgb::WHITE, BLUE, 4);
    h.write_frame(&f).unwrap();
    fake.clear();
    h.write_frame(&f).unwrap();
    assert!(fake.messages().is_empty());
    // Fan 2 only: the second colour message.
    h.write_frame(&frame(ORANGE, Rgb::WHITE, Rgb::WHITE, 4))
        .unwrap();
    assert_eq!(fake.channels(), vec![5]);
    // A still frame written again (the worker's resend): all of it.
    fake.clear();
    h.forget_shown();
    h.write_frame(&frame(ORANGE, Rgb::WHITE, Rgb::WHITE, 4))
        .unwrap();
    assert_eq!(fake.channels(), vec![4, 5]);
    // After a stop, the start sets the lighting up again: status, setup, maps, then
    // the whole frame.
    h.stop().unwrap();
    fake.clear();
    h.start().unwrap();
    h.write_frame(&frame(ORANGE, Rgb::WHITE, Rgb::WHITE, 4))
        .unwrap();
    assert_eq!(fake.channels(), vec![0, 1, 2, 3, 4, 5]);
    assert_eq!(fake.messages()[0][2], 0xFF);
}

#[test]
fn frames_split_by_20_leds_with_zeros_past_the_cooler() {
    for (pid, per_fan, channels) in [
        (PRO_XT_240, 0, vec![4]),
        (PLATINUM, 4, vec![4, 5]),
        (PLATINUM_SE, 16, vec![4, 5, 6]),
    ] {
        let fake = FakeHydro::new();
        let mut h = open_fake(&fake, pid);
        h.start().unwrap();
        fake.clear();
        let f = frame(Rgb::WHITE, Rgb::WHITE, Rgb::WHITE, per_fan);
        assert_eq!(f.len(), h.total_leds());
        h.write_frame(&f).unwrap();
        assert_eq!(fake.channels(), channels, "{pid:04x}");
        let last = fake.messages().last().unwrap().clone();
        let carried = (f.len() - 1) % 20 + 1;
        assert!(last[2..2 + 3 * carried].iter().all(|&b| b == 0xFF));
        assert!(
            last[2 + 3 * carried..63].iter().all(|&b| b == 0),
            "{pid:04x}"
        );
        // A frame of the wrong length is refused.
        assert!(h.write_frame(&f[1..]).is_err());
    }
}

#[test]
fn the_h150i_pro_xt_gets_only_the_first_map_and_the_elite_both() {
    for (pid, maps) in [
        (PRO_XT_360, vec![1, 2]),
        (0x0C2F, vec![1, 2]),
        (ELITE_360, vec![1, 2, 3]),
        (0x0C41, vec![1, 2, 3]),
    ] {
        let fake = FakeHydro::new();
        let mut h = open_fake(&fake, pid);
        fake.clear();
        h.start().unwrap();
        assert_eq!(fake.channels(), maps, "{pid:04x}");
    }
}

#[test]
fn the_status_comes_once_a_second_as_readings() {
    let fake = FakeHydro::new();
    let mut h = open_fake(&fake, PLATINUM);
    fake.clear();
    // Just heard: no request.
    h.keepalive().unwrap();
    assert_eq!(fake.channels(), vec![1, 2, 3]);
    fake.clear();
    h.link.heard = h.link.heard.map(|(s, at)| (s, at - POLL));
    h.polled = None;
    h.keepalive().unwrap();
    assert_eq!(fake.messages().len(), 1);
    assert_eq!(fake.messages()[0][2], 0xFF);
    let sensors = h.sensor_readings();
    let liquid = sensors.iter().find(|r| r.id.ends_with("/liquid")).unwrap();
    assert_eq!(
        (liquid.value, liquid.kind),
        (31.25, SensorKind::Temperature)
    );
    let pump = sensors.iter().find(|r| r.id.ends_with("/pump")).unwrap();
    assert_eq!((pump.value, pump.label.as_str()), (2600.0, "Pump"));
    assert!(
        sensors
            .iter()
            .all(|r| r.id.starts_with(&h.info.id) && r.hardware == h.info.name)
    );
    let fans = h.fan_readings();
    assert_eq!(fans.len(), 2);
    assert_eq!((fans[0].channel.as_str(), fans[0].rpm), ("fan1", Some(930)));
    assert_eq!(fans[1].rpm, Some(936));
    assert!((fans[0].duty.unwrap() - 40.0).abs() < 0.01);
    // Stale: no readings.
    h.link.heard = h.link.heard.map(|(s, at)| (s, at - STALE));
    fake.state().gone = true;
    assert!(h.sensor_readings().is_empty());
}

#[test]
fn status_codes_of_section_5_2() {
    // 01: no liquid temperature.
    let fake = FakeHydro::new();
    fake.state().code = code::SENSOR_FAULT;
    let mut h = open_fake(&fake, PLATINUM);
    let sensors = h.sensor_readings();
    assert!(sensors.iter().all(|r| !r.id.ends_with("/liquid")));
    assert_eq!(h.warning().as_deref(), Some("The cooler reports a fault of its liquid temperature sensor."));
    // 02: the pump fault shows in its reading and the warning.
    let fake = FakeHydro::new();
    fake.state().code = code::PUMP_FAULT;
    let mut h = open_fake(&fake, PLATINUM);
    let sensors = h.sensor_readings();
    assert!(
        sensors
            .iter()
            .any(|r| r.id.ends_with("/pump") && r.label.contains("fault"))
    );
    assert!(h.warning().is_some_and(|w| w.contains("pump fault")));
    assert_eq!(h.warning_weight(), Weight::PumpFault);
    assert!(!h.capabilities().notes.iter().any(|n| n.contains("pump fault")), "said once");
    // 08 and 30: reported, and Candela carries on; 30 is a warning.
    for (c, warns) in [(code::SAVING, false), (code::OTHER, true)] {
        let fake = FakeHydro::new();
        fake.state().code = c;
        let mut h = open_fake(&fake, PLATINUM);
        h.start().unwrap();
        assert!(h.write_frame(&frame(BLUE, BLUE, BLUE, 4)).is_ok());
        assert_eq!(h.warning().is_some(), warns, "{c:02X}");
        assert_eq!(h.warning_weight(), Weight::Hint);
    }
    // A good status clears it.
    let fake = FakeHydro::new();
    let h = open_fake(&fake, PLATINUM);
    assert_eq!(h.warning(), None);
}

#[test]
fn a_sequence_error_takes_the_coolers_counter_and_sends_once_more() {
    let fake = FakeHydro::new();
    let mut h = open_fake(&fake, PLATINUM);
    fake.clear();
    fake.state().refuse_next.push((code::SEQUENCE, 20));
    h.start().unwrap();
    let m = fake.messages();
    // The setup, refused; the setup again with counter 21; then the maps.
    assert_eq!(m[0][1], message::sequence(2, 1));
    assert_eq!(m[1][1], message::sequence(21, 1));
    assert_eq!(m[1][2..63], m[0][2..63]);
    assert_eq!(m[2][1], message::sequence(22, 2));
    assert_eq!(m.len(), 4);
}

#[test]
fn a_checksum_error_sends_once_more_and_twice_is_an_error() {
    let fake = FakeHydro::new();
    let mut h = open_fake(&fake, PLATINUM);
    fake.clear();
    fake.state().refuse_next.push((code::CHECKSUM, 0));
    h.start().unwrap();
    assert_eq!(fake.channels(), vec![1, 1, 2, 3]);
    let fake = FakeHydro::new();
    let mut h = open_fake(&fake, PLATINUM);
    fake.clear();
    fake.state()
        .refuse_next
        .extend([(code::CHECKSUM, 0), (code::SEQUENCE, 9)]);
    assert!(matches!(h.start(), Err(DeviceError::Protocol(_))));
    assert_eq!(fake.channels(), vec![1, 1]);
}

#[test]
fn answers_to_other_programs_are_skipped_and_their_counter_followed() {
    let fake = FakeHydro::new();
    fake.state().chatter = true;
    let mut h = open_fake(&fake, PLATINUM);
    // Its own answer's values, not the other's (99 °C).
    assert_eq!(
        h.sensor_readings()
            .iter()
            .find(|r| r.id.ends_with("/liquid"))
            .unwrap()
            .value,
        31.25
    );
    // A good answer with another counter (17) came before Candela's (1): Candela
    // goes on from its own answer, the last it heard.
    fake.clear();
    h.start().unwrap();
    assert_eq!(fake.messages()[0][1], message::sequence(2, 1));
}

#[test]
fn no_answer_is_an_error_and_opening_needs_one() {
    let fake = FakeHydro::new();
    fake.state().gone = true;
    let Err(e) = connect(
        fake.clone(),
        model(PLATINUM),
        meta(),
        Guard::none(),
        Timing::NONE,
    ) else {
        panic!("opened");
    };
    assert!(e.contains("status request"), "{e}");
    let fake = FakeHydro::new();
    let mut h = open_fake(&fake, PLATINUM);
    fake.state().gone = true;
    assert!(matches!(h.start(), Err(DeviceError::Timeout)));
}

#[test]
fn a_silent_cooler_is_an_error_between_the_requests_too_and_then_given_up() {
    let fake = FakeHydro::new();
    let mut h = open_fake(&fake, PLATINUM);
    h.start().unwrap();
    fake.state().gone = true;
    if let Some((_, at)) = h.link.heard.as_mut() {
        *at -= POLL;
    }
    h.polled = None;
    assert!(matches!(h.keepalive(), Err(DeviceError::Timeout)));
    // Not due yet: nothing goes out, and it isn't a success either.
    fake.clear();
    assert!(matches!(h.keepalive(), Err(DeviceError::Timeout)));
    assert!(fake.messages().is_empty());
    // Silent for long: the service lets go of it and opens it again later.
    let since = Instant::now() - h.link.timing.silent;
    h.link.silent_since = Some(since);
    assert!(matches!(h.keepalive(), Err(DeviceError::NotAnswering(_))));
    // An answer: all is well again.
    fake.state().gone = false;
    h.polled = None;
    h.keepalive().unwrap();
    assert!(h.link.silent_since.is_none());
    h.keepalive().unwrap();
}

// ---- Fans and pump (sections 7.2 and 4.2.1) ----

#[test]
fn a_held_duty_is_never_below_the_duty_asked_for() {
    let held = |d| {
        let c = message::third_fan(FanMode::Held(d));
        c[28..42]
            .chunks(2)
            .map(|p| (p[0], p[1]))
            .collect::<Vec<_>>()
    };
    for d in message::duty_byte(FAN_MIN_PERCENT)..=0xFF {
        let c = held(d);
        assert!(c.windows(2).all(|w| w[1].0 > w[0].0 && w[1].1 >= w[0].1));
        assert_eq!((c[0].1, c[4], c[6]), (d, (50, d), (60, 0xFF)));
    }
    // The gate refuses a curve below Candela's minimum.
    let low = message::duty_byte(FAN_MIN_PERCENT) - 1;
    assert!(
        gate(PLATINUM)
            .check(&cooling_report(FanMode::Held(low), FanMode::Curve))
            .is_err()
    );
}

/// Without a liquid temperature to follow, the duty goes out as a fixed one.
#[test]
fn a_faulty_sensor_gets_a_fixed_duty() {
    let fake = FakeHydro::new();
    let mut h = open_fake(&fake, PLATINUM);
    h.set_fan("fan1", FanSet::Duty(40.0)).unwrap();
    h.set_fan("fan2", FanSet::Duty(40.0)).unwrap();
    fake.state().code = code::SENSOR_FAULT;
    if let Some((_, at)) = h.link.heard.as_mut() {
        *at -= POLL;
    }
    h.polled = None;
    h.keepalive().unwrap();
    // Golden packet H8's data.
    let m = cooling_sent(&fake).pop().unwrap();
    assert_eq!(m[2..63], h8()[2..63]);
}

#[test]
fn nothing_goes_to_the_fans_before_a_mode_is_picked() {
    let fake = FakeHydro::new();
    let mut h = open_fake(&fake, PLATINUM);
    h.start().unwrap();
    for _ in 0..3 {
        h.write_frame(&frame(BLUE, BLUE, BLUE, 4)).unwrap();
        h.keepalive().unwrap();
        h.fan_readings();
        h.sensor_readings();
    }
    // The pump mode alone doesn't send anything either.
    h.set_option(OPTION_PUMP, &serde_json::json!("Extreme"))
        .unwrap();
    h.stop().unwrap();
    assert!(fake.messages().iter().all(|m| m[2] != message::COOLING));
}

fn cooling_sent(fake: &FakeHydro) -> Vec<Vec<u8>> {
    fake.messages()
        .into_iter()
        .filter(|m| m[2] == message::COOLING)
        .collect()
}

#[test]
fn a_held_duty_for_managed_fans_and_candelas_curve_for_the_others() {
    let fake = FakeHydro::new();
    let mut h = open_fake(&fake, PLATINUM);
    fake.clear();
    h.set_fan("fan1", FanSet::Duty(40.0)).unwrap();
    let sent = cooling_sent(&fake);
    assert_eq!(sent.len(), 1);
    let m = &sent[0];
    assert_eq!(m[1] & 7, 0);
    assert_eq!(&m[2..6], &[0x14, 0x00, 0xFF, 0x05]);
    // Fan 1 on a curve the cooler runs: 40 % up to 50 °C, then up to 100 % at 60 °C
    // (the duty byte 00 since the third check, question 33).
    assert_eq!(&m[11..17], &[0x00, 0, 0, 0, 0, 0x00]);
    assert_eq!(
        &m[30..44],
        &[
            20, 0x66, 30, 0x66, 40, 0x66, 45, 0x66, 50, 0x66, 55, 0xB3, 60, 0xFF
        ]
    );
    // Fan 2 on Candela's curve, the pump balanced.
    assert_eq!(&m[17..23], &[0x00, 0, 0, 0, 0, 0x00]);
    assert_eq!(m[23], 0x01);
    assert_eq!((m[56], m[57]), (60, 0xFF));
    // The same again: nothing; another duty: at once.
    fake.clear();
    h.set_fan("fan1", FanSet::Duty(40.0)).unwrap();
    assert!(fake.messages().is_empty());
    h.set_fan("fan2", FanSet::Duty(40.0)).unwrap();
    let m = cooling_sent(&fake).pop().unwrap();
    assert_eq!(m[30..44], m[44..58]);
    // The duty readings: the cooler's, else what Candela sent.
    let readings = h.fan_readings();
    assert_eq!(readings.len(), 2);
    // Below the minimum: 20 %. Nothing is ever saved.
    h.set_fan("fan1", FanSet::Duty(5.0)).unwrap();
    let m = cooling_sent(&fake).pop().unwrap();
    assert_eq!(m[31], message::duty_byte(20.0));
    assert!(cooling_sent(&fake).iter().all(|m| m[3] == 0x00));
    // No such channel.
    assert!(matches!(
        h.set_fan("fan3", FanSet::Duty(50.0)),
        Err(DeviceError::Unsupported(_))
    ));
    assert!(matches!(
        h.set_fan("pump", FanSet::Duty(50.0)),
        Err(DeviceError::Unsupported(_))
    ));
}

#[test]
fn the_third_fan_goes_first_on_hy3() {
    let fake = FakeHydro::new();
    let mut h = open_fake(&fake, ELITE_360);
    assert_eq!(h.fan_channels().len(), 3);
    fake.clear();
    h.set_fan("fan3", FanSet::Duty(55.0)).unwrap();
    let m = fake.messages();
    assert_eq!(m.len(), 2);
    // The third fan's message (golden packet H9's shape, with a curve), then the
    // main one.
    assert_eq!(m[0][1] & 7, 3);
    assert_eq!(m[0][2..11], h9()[2..11]);
    assert_eq!(&m[0][11..17], &[0x00, 0, 0, 0, 0, 0x00]);
    assert_eq!((m[0][30], m[0][31]), (20, message::duty_byte(55.0)));
    assert_eq!(&m[0][40..44], &[55, 0xC6, 60, 0xFF]);
    assert_eq!(m[1][1] & 7, 0);
    assert_eq!(
        &m[1][11..23],
        &[0x00, 0, 0, 0, 0, 0x00, 0x00, 0, 0, 0, 0, 0x00]
    );
    // Fan 1 changes: both again, the third fan's first.
    fake.clear();
    h.set_fan("fan1", FanSet::Duty(70.0)).unwrap();
    assert_eq!(fake.channels(), vec![3, 0]);
    // Two fans on an HY2 cooler.
    let fake = FakeHydro::new();
    let h = open_fake(&fake, PRO_XT_240);
    assert_eq!(h.fan_channels().len(), 2);
}

#[test]
fn the_pump_mode_the_user_picked_goes_with_the_fans_and_stays() {
    let fake = FakeHydro::new();
    let mut h = open_fake(&fake, PLATINUM);
    let options = h.options();
    assert_eq!(options.len(), 1);
    assert_eq!(options[0].key, OPTION_PUMP);
    h.set_option(OPTION_PUMP, &serde_json::json!("Quiet"))
        .unwrap();
    assert!(cooling_sent(&fake).is_empty());
    assert!(
        h.set_option(OPTION_PUMP, &serde_json::json!("Turbo"))
            .is_err()
    );
    h.set_fan("fan1", FanSet::Duty(50.0)).unwrap();
    assert_eq!(cooling_sent(&fake).pop().unwrap()[23], 0x00);
    // Changed while Candela sets the fans: at once.
    h.set_option(OPTION_PUMP, &serde_json::json!("Extreme"))
        .unwrap();
    assert_eq!(cooling_sent(&fake).pop().unwrap()[23], 0x02);
    // At stop the pump keeps it.
    fake.clear();
    h.stop().unwrap();
    assert_eq!(cooling_sent(&fake).pop().unwrap()[23], 0x02);
}

#[test]
fn handed_back_and_released_fans() {
    let fake = FakeHydro::new();
    let mut h = open_fake(&fake, PLATINUM);
    h.set_fan("fan1", FanSet::Duty(60.0)).unwrap();
    h.set_fan("fan2", FanSet::Duty(60.0)).unwrap();
    // Fan 1's exit setting: back to the cooler (Candela's curve), then released.
    fake.clear();
    h.set_fan("fan1", FanSet::Hardware).unwrap();
    h.set_fan("fan1", FanSet::Release).unwrap();
    let m = cooling_sent(&fake);
    assert_eq!(m.len(), 1);
    assert_eq!(&m[0][11..17], &[0x00, 0, 0, 0, 0, 0x00]);
    assert_eq!(m[0][45], message::duty_byte(60.0));
    // Fan 2 keeps its last duty as its exit setting ("keep"), then released: the
    // cooler keeps it, and nothing goes out again.
    fake.clear();
    h.set_fan("fan2", FanSet::Release).unwrap();
    assert!(fake.messages().is_empty());
    if let Some((_, at)) = h.cooling_sent.as_mut() {
        *at -= RESEND;
    }
    h.polled = Some(Instant::now());
    h.keepalive().unwrap();
    h.fan_readings();
    assert!(cooling_sent(&fake).is_empty());
    // At stop nothing more: no fan is managed.
    h.stop().unwrap();
    assert!(cooling_sent(&fake).is_empty());
}

/// Settings whose write reports an error may have arrived: the ones from before go
/// out again when they are wanted again, at the last before the fans are let go of.
#[test]
fn after_a_failed_write_the_old_settings_go_out_again() {
    let fake = FakeHydro::new();
    let mut h = open_fake(&fake, PLATINUM);
    h.set_fan("fan1", FanSet::Duty(80.0)).unwrap();
    fake.state().fail_next = true;
    assert!(h.set_fan("fan1", FanSet::Duty(30.0)).is_err());
    fake.clear();
    h.set_fan("fan1", FanSet::Duty(80.0)).unwrap();
    h.set_fan("fan1", FanSet::Release).unwrap();
    let m = cooling_sent(&fake);
    assert_eq!(m.len(), 1);
    assert_eq!(m[0][31], message::duty_byte(80.0));
    // The very first settings failed: at stop the cooler gets Candela's curve.
    let fake = FakeHydro::new();
    let mut h = open_fake(&fake, PLATINUM);
    fake.state().fail_next = true;
    assert!(h.set_fan("fan1", FanSet::Duty(30.0)).is_err());
    fake.clear();
    h.stop().unwrap();
    assert_eq!(cooling_sent(&fake).len(), 1);
}

#[test]
fn the_settings_go_out_again_every_few_seconds_while_managed() {
    let fake = FakeHydro::new();
    let mut h = open_fake(&fake, PRO_XT_360);
    h.set_fan("fan2", FanSet::Duty(45.0)).unwrap();
    fake.clear();
    h.keepalive().unwrap();
    assert!(cooling_sent(&fake).is_empty());
    if let Some((_, at)) = h.cooling_sent.as_mut() {
        *at -= RESEND;
    }
    h.fan_readings();
    assert_eq!(cooling_sent(&fake).len(), 2);
}

#[test]
fn at_stop_managed_fans_go_to_candelas_curve_and_the_lighting_is_left() {
    let fake = FakeHydro::new();
    let mut h = open_fake(&fake, ELITE_360);
    h.start().unwrap();
    h.write_frame(&[BLUE; 16]).unwrap();
    h.set_fan("fan1", FanSet::Duty(80.0)).unwrap();
    h.set_fan("fan3", FanSet::Duty(80.0)).unwrap();
    fake.clear();
    h.stop().unwrap();
    let m = fake.messages();
    // The third fan's message, then the main one; every fan on the curve, nothing
    // for the lighting, no setup.
    assert_eq!(fake.channels(), vec![3, 0]);
    for (block, curve) in [(11, 30), (17, 44)] {
        assert_eq!(m[1][block], 0x00);
        assert_eq!((m[1][curve + 12], m[1][curve + 13]), (60, 0xFF));
    }
    assert_eq!(m[0][11], 0x00);
    assert_eq!(m[1][23], 0x01);
    // A second stop: nothing.
    fake.clear();
    h.stop().unwrap();
    assert!(fake.messages().is_empty());
}

#[test]
fn old_firmware_reads_only() {
    let fake = FakeHydro::new();
    fake.state().firmware = (1, 0, 9);
    let mut h = open_fake(&fake, PLATINUM);
    assert_eq!(h.info.firmware.as_deref(), Some("1.0.9"));
    assert_eq!(h.fan_channels().len(), 2);
    assert!(matches!(
        h.set_fan("fan1", FanSet::Duty(50.0)),
        Err(DeviceError::Unsupported(_))
    ));
    assert!(matches!(
        h.set_fan("fan1", FanSet::Hardware),
        Err(DeviceError::Unsupported(_))
    ));
    assert!(h.set_fan("fan1", FanSet::Release).is_ok());
    assert!(h.options().is_empty());
    assert!(h.capabilities().notes.iter().any(|n| n.contains("1.0.9")));
    h.start().unwrap();
    h.write_frame(&frame(BLUE, BLUE, BLUE, 4)).unwrap();
    assert!(!h.sensor_readings().is_empty());
    h.stop().unwrap();
    assert!(cooling_sent(&fake).is_empty());
    // The gate wouldn't let them through either.
    let mut gate = Gate::new(model(PLATINUM));
    gate.allow_cooling(false);
    let r = message::report(
        message::sequence(3, 0),
        &message::cooling(FanMode::Fixed(0x80), FanMode::Curve, PumpMode::Balanced),
    );
    assert!(gate.check(&r).is_err());
}

#[test]
fn the_h60i_pro_xt_has_one_fan() {
    let fake = FakeHydro::new();
    let h = open_fake(&fake, H60I_PRO_XT);
    let ch = h.fan_channels();
    assert_eq!((ch[0].fans, ch[1].fans), (1, 0));
    assert!(h.capabilities().notes.iter().any(|n| n.contains("one fan")));
    assert!(
        ch.iter()
            .all(|c| c.min_duty == FAN_MIN_PERCENT && !c.can_stop && c.can_hand_back)
    );
}

// ---- The allow-list (sections 6.2 and 11) ----

/// A gate that has seen the direct setup and allows cooling.
fn gate(pid: u16) -> Gate {
    let mut g = Gate::new(model(pid));
    g.allow_cooling(true);
    g.sent(&message::report(
        message::sequence(1, 1),
        &message::direct_setup(),
    ));
    g
}

fn seal(m: &mut [u8; REPORT]) {
    m[REPORT - 1] = message::crc8(&m[2..REPORT - 1]);
}

fn cooling_report(fan1: FanMode, fan2: FanMode) -> [u8; REPORT] {
    message::report(
        message::sequence(4, 0),
        &message::cooling(fan1, fan2, PumpMode::Balanced),
    )
}

#[test]
fn every_message_the_driver_builds_passes() {
    for m in MODELS {
        let g = gate(m.pid);
        let ok =
            |ch, data: &message::Data| g.check(&message::report(message::sequence(5, ch), data));
        assert!(ok(0, &message::status_request()).is_ok());
        assert!(ok(1, &message::direct_setup()).is_ok());
        assert!(ok(2, &message::identity_map(0)).is_ok());
        assert_eq!(
            ok(3, &message::identity_map(40)).is_ok(),
            m.second_map,
            "{:04x}",
            m.pid
        );
        for (k, ch) in (4..=6).enumerate() {
            let leds =
                vec![Rgb::WHITE; (usize::from(m.leds) - (k * 20).min(usize::from(m.leds))).min(20)];
            assert_eq!(
                ok(ch, &message::colours(&leds)).is_ok(),
                usize::from(m.leds) > k * 20,
                "{:04x} {ch}",
                m.pid
            );
        }
        for fan in [
            FanMode::Curve,
            FanMode::Fixed(message::duty_byte(20.0)),
            FanMode::Fixed(0xFF),
            FanMode::Held(message::duty_byte(20.0)),
            FanMode::Held(0xFF),
        ] {
            for pump in PumpMode::ALL {
                assert!(ok(0, &message::cooling(fan, FanMode::Curve, pump)).is_ok());
            }
            assert_eq!(
                ok(3, &message::third_fan(fan)).is_ok(),
                m.variant == Variant::Hy3
            );
        }
    }
}

#[test]
fn section_11_the_save_switch_is_always_00() {
    let g = gate(PLATINUM);
    for save in 0..=0xFFu8 {
        let mut r = cooling_report(FanMode::Fixed(0x80), FanMode::Curve);
        r[1 + 3] = save;
        seal(&mut r);
        assert_eq!(g.check(&r).is_ok(), save == 0, "save byte {save:02X}");
        let mut third =
            message::report(message::sequence(4, 3), &message::third_fan(FanMode::Curve));
        third[1 + 3] = save;
        seal(&mut third);
        assert_eq!(
            gate(ELITE_360).check(&third).is_ok(),
            save == 0,
            "save byte {save:02X}"
        );
    }
}

#[test]
fn section_11_never_the_restart_message() {
    let g = gate(PLATINUM);
    let mut r = [0u8; REPORT];
    r[1..8].copy_from_slice(&[0x00, 0x52, 0x45, 0x42, 0x4F, 0x4F, 0x54]);
    r[REPORT - 1] = message::crc8(&r[2..REPORT - 1]);
    assert!(g.check(&r).is_err());
    // Nor without its checksum, nor without the report id.
    r[REPORT - 1] = 0;
    assert!(g.check(&r).is_err());
    assert!(g.check(&r[1..]).is_err());
    // As data after the marker it is no message either, except as colours, where
    // any bytes are colours.
    let mut d = [0u8; message::DATA];
    d[..5].copy_from_slice(&[0x45, 0x42, 0x4F, 0x4F, 0x54]);
    for ch in [0, 1, 2, 3, 7] {
        assert!(
            g.check(&message::report(message::sequence(3, ch), &d))
                .is_err(),
            "{ch}"
        );
    }
}

#[test]
fn section_11_never_channel_7() {
    let g = gate(PLATINUM_SE);
    for data in [
        [0u8; message::DATA],
        message::status_request(),
        message::direct_setup(),
        message::colours(&[]),
    ] {
        assert!(
            g.check(&message::report(message::sequence(2, 7), &data))
                .is_err()
        );
    }
}

#[test]
fn section_11_never_the_coolers_own_effect_or_other_maps() {
    let g = gate(PLATINUM);
    // The setup with byte 2 = 00 (the cooler draws), with an effect in 22–26.
    let mut own = message::direct_setup();
    own[0] = 0x00;
    assert!(
        g.check(&message::report(message::sequence(2, 1), &own))
            .is_err()
    );
    own[20..25].copy_from_slice(&[0x09, 0x02, 0x00, 0x00, 0x01]);
    assert!(
        g.check(&message::report(message::sequence(2, 1), &own))
            .is_err()
    );
    // Any other byte of the setup changed.
    for i in 0..message::DATA {
        let mut s = message::direct_setup();
        s[i] ^= 0x01;
        assert!(
            g.check(&message::report(message::sequence(2, 1), &s))
                .is_err(),
            "byte {}",
            i + 2
        );
    }
    // Other maps.
    for (ch, first) in [(2, 0u8), (3, 40)] {
        let mut m = message::identity_map(first);
        m.swap(0, 1);
        assert!(
            g.check(&message::report(message::sequence(2, ch), &m))
                .is_err()
        );
        assert!(
            g.check(&message::report(
                message::sequence(2, ch),
                &message::identity_map(first + 1)
            ))
            .is_err()
        );
    }
    assert!(
        g.check(&message::report(
            message::sequence(2, 3),
            &message::identity_map(0)
        ))
        .is_err()
    );
    // The second map on the H150i PRO XT.
    assert!(
        gate(PRO_XT_360)
            .check(&message::report(
                message::sequence(2, 3),
                &message::identity_map(40)
            ))
            .is_err()
    );
}

#[test]
fn section_11_never_fan_modes_01_03_or_04() {
    let g = gate(PLATINUM);
    for mode in [0x01, 0x03, 0x04, 0x05, 0xFF] {
        for block in [11, 17] {
            let mut r = cooling_report(FanMode::Fixed(0x80), FanMode::Fixed(0x80));
            r[1 + block] = mode;
            seal(&mut r);
            assert!(g.check(&r).is_err(), "mode {mode:02X} at {block}");
        }
    }
    // An rpm target or an outside temperature with mode 02.
    for offset in 1..5 {
        let mut r = cooling_report(FanMode::Fixed(0x80), FanMode::Curve);
        r[1 + 11 + offset] = 0x10;
        seal(&mut r);
        assert!(g.check(&r).is_err());
    }
}

#[test]
fn fixed_duties_and_curves_within_candelas_limits() {
    let g = gate(PLATINUM);
    let lowest = message::duty_byte(FAN_MIN_PERCENT);
    assert!(
        g.check(&cooling_report(FanMode::Fixed(lowest), FanMode::Curve))
            .is_ok()
    );
    assert!(
        g.check(&cooling_report(FanMode::Fixed(lowest - 1), FanMode::Curve))
            .is_err()
    );
    assert!(
        g.check(&cooling_report(FanMode::Fixed(0), FanMode::Curve))
            .is_err()
    );
    // Curves: the last point 100 % by 60 °C, rising.
    let with_curve = |edit: &dyn Fn(&mut [u8; REPORT])| {
        let mut r = cooling_report(FanMode::Fixed(0x80), FanMode::Curve);
        edit(&mut r);
        seal(&mut r);
        g.check(&r)
    };
    // Fan 2's curve is message bytes 44–57; its last point 56–57.
    assert!(with_curve(&|_| {}).is_ok());
    assert!(with_curve(&|r| r[1 + 57] = 0xFE).is_err());
    assert!(with_curve(&|r| r[1 + 56] = 61).is_err());
    assert!(with_curve(&|r| r[1 + 46] = 10).is_err());
    assert!(with_curve(&|r| r[1 + 47] = 0x10).is_err());
    // A fixed fan with a curve, a curved fan with a duty.
    assert!(with_curve(&|r| r[1 + 30] = 20).is_err());
    assert!(with_curve(&|r| r[1 + 22] = 0x80).is_err());
    // The other fixed bytes.
    assert!(with_curve(&|r| r[1 + 5] = 0x06).is_err());
    assert!(with_curve(&|r| r[1 + 29] = 0x06).is_err());
    assert!(with_curve(&|r| r[1 + 25] = 0x00).is_err());
    assert!(with_curve(&|r| r[1 + 60] = 0xFF).is_err());
    // The pump: 00, 01 or 02; FF only in the third fan's message.
    for pump in [0x03, 0xFF] {
        assert!(with_curve(&|r| r[1 + 23] = pump).is_err());
    }
}

/// The rows section 11 got in the third check, each tried: fan mode 03 at bytes 11
/// and 17 and at 11 of the third fan's message; a fixed duty below 33h (20 %) for
/// fan 1, fan 2 and the third fan; any cooling message on firmware older than 1.1.0,
/// on channel 0 and on channel 3. And question 33: a fan on a curve has 00 in its
/// duty byte (16, 22, and 16 of the third fan's message), nothing else.
#[test]
fn section_11_the_rows_of_the_third_check() {
    let g = gate(ELITE_360);
    for block in [11, 17] {
        let mut r = cooling_report(FanMode::Fixed(0x80), FanMode::Fixed(0x80));
        r[1 + block] = 0x03;
        seal(&mut r);
        assert!(g.check(&r).is_err(), "mode 03 at {block}");
    }
    let third = |fan| message::report(message::sequence(4, 3), &message::third_fan(fan));
    let mut r = third(FanMode::Fixed(0x80));
    assert!(g.check(&r).is_ok());
    r[1 + 11] = 0x03;
    seal(&mut r);
    assert!(g.check(&r).is_err(), "mode 03 in the third fan's message");
    // Fixed duties below 33h.
    assert_eq!(message::duty_byte(FAN_MIN_PERCENT), 0x33);
    for duty in [0x32, 0x10, 0x00] {
        assert!(g.check(&cooling_report(FanMode::Fixed(duty), FanMode::Fixed(0x80))).is_err());
        assert!(g.check(&cooling_report(FanMode::Fixed(0x80), FanMode::Fixed(duty))).is_err());
        assert!(g.check(&third(FanMode::Fixed(duty))).is_err());
    }
    assert!(g.check(&cooling_report(FanMode::Fixed(0x33), FanMode::Fixed(0x33))).is_ok());
    assert!(g.check(&third(FanMode::Fixed(0x33))).is_ok());
    // Firmware older than 1.1.0: no cooling message at all, on either channel; the
    // status request still goes.
    let mut old = gate(ELITE_360);
    old.allow_cooling(false);
    for fan in [FanMode::Curve, FanMode::Fixed(0xFF), FanMode::Held(0x80)] {
        let main = message::report(message::sequence(4, 0), &message::cooling(fan, fan, PumpMode::Extreme));
        assert!(old.check(&main).is_err());
        assert!(old.check(&third(fan)).is_err());
    }
    assert!(old.check(&message::report(message::sequence(4, 0), &message::status_request())).is_ok());
    // Question 33: 00 in a curved fan's duty byte; FF (what Candela sent before the
    // third check) or anything else is refused.
    for (ch, data, at) in [
        (0, message::cooling(FanMode::Curve, FanMode::Fixed(0x80), PumpMode::Balanced), 16),
        (0, message::cooling(FanMode::Fixed(0x80), FanMode::Held(0x80), PumpMode::Balanced), 22),
        (3, message::third_fan(FanMode::Curve), 16),
    ] {
        let r = message::report(message::sequence(4, ch), &data);
        assert_eq!(r[1 + at], 0x00, "channel {ch}, byte {at}");
        assert!(g.check(&r).is_ok());
        for wrong in [0xFF, 0x01, 0x80] {
            let mut r = r;
            r[1 + at] = wrong;
            seal(&mut r);
            assert!(g.check(&r).is_err(), "channel {ch}, byte {at}: {wrong:02X}");
        }
    }
}

#[test]
fn the_third_fans_message_only_on_hy3_and_in_its_shape() {
    let third = message::report(
        message::sequence(4, 3),
        &message::third_fan(FanMode::Fixed(0x8C)),
    );
    assert!(gate(ELITE_360).check(&third).is_ok());
    assert!(gate(PRO_XT_360).check(&third).is_ok());
    assert!(gate(PLATINUM).check(&third).is_err());
    for offset in [17, 23, 28] {
        let mut r = third;
        r[1 + offset] = 0x01;
        seal(&mut r);
        assert!(gate(ELITE_360).check(&r).is_err(), "{offset}");
    }
    let mut r = third;
    r[1 + 45] = 0x01;
    seal(&mut r);
    assert!(gate(ELITE_360).check(&r).is_err());
}

#[test]
fn colours_only_after_the_setup_and_only_for_the_coolers_leds() {
    let mut g = Gate::new(model(PLATINUM));
    let c = message::report(
        message::sequence(3, 4),
        &message::colours(&[Rgb::WHITE; 20]),
    );
    assert!(g.check(&c).is_err());
    g.sent(&message::report(
        message::sequence(2, 1),
        &message::direct_setup(),
    ));
    assert!(g.check(&c).is_ok());
    g.forget_setup();
    assert!(g.check(&c).is_err());
    let g = gate(PLATINUM);
    // 24 LEDs: channel 5 carries four, channel 6 none.
    assert!(
        g.check(&message::report(
            message::sequence(3, 5),
            &message::colours(&[Rgb::WHITE; 4])
        ))
        .is_ok()
    );
    assert!(
        g.check(&message::report(
            message::sequence(3, 5),
            &message::colours(&[Rgb::WHITE; 5])
        ))
        .is_err()
    );
    assert!(
        g.check(&message::report(
            message::sequence(3, 6),
            &message::colours(&[])
        ))
        .is_err()
    );
    // 16 LEDs: channel 4 only, LEDs 16–19 dark.
    let g = gate(PRO_XT_240);
    assert!(
        g.check(&message::report(
            message::sequence(3, 4),
            &message::colours(&[Rgb::WHITE; 17])
        ))
        .is_err()
    );
    assert!(
        g.check(&message::report(
            message::sequence(3, 5),
            &message::colours(&[])
        ))
        .is_err()
    );
    // Byte 62 is 00.
    let g = gate(PLATINUM_SE);
    let mut d = message::colours(&[Rgb::WHITE; 20]);
    d[60] = 0x01;
    assert!(
        g.check(&message::report(message::sequence(3, 4), &d))
            .is_err()
    );
    assert!(
        g.check(&message::report(
            message::sequence(3, 6),
            &message::colours(&[Rgb::WHITE; 8])
        ))
        .is_ok()
    );
}

#[test]
fn the_frame_of_every_message_is_checked() {
    let g = gate(PLATINUM);
    let good = message::report(message::sequence(3, 0), &message::status_request());
    assert!(g.check(&good).is_ok());
    let mut crc = good;
    crc[REPORT - 1] ^= 0x01;
    assert!(g.check(&crc).is_err());
    let mut id = good;
    id[0] = 0x01;
    assert!(g.check(&id).is_err());
    assert!(g.check(&good[1..]).is_err());
    // Counter 0.
    assert!(
        g.check(&message::report(
            message::sequence(0, 0),
            &message::status_request()
        ))
        .is_err()
    );
    // A status request with anything after FF.
    let mut d = message::status_request();
    d[10] = 0x01;
    assert!(
        g.check(&message::report(message::sequence(3, 0), &d))
            .is_err()
    );
    // Channel 0 with another command.
    let mut d = message::status_request();
    d[0] = 0x15;
    assert!(
        g.check(&message::report(message::sequence(3, 0), &d))
            .is_err()
    );
}

// ---- Which devices it opens (section 2) ----

#[test]
fn the_table_is_section_2_2() {
    let pids: Vec<u16> = SUPPORTED.iter().map(|e| e.pid.unwrap()).collect();
    let mut sorted = pids.clone();
    sorted.sort_unstable();
    assert_eq!(
        sorted,
        [
            0x0C17, 0x0C18, 0x0C19, 0x0C20, 0x0C21, 0x0C22, 0x0C29, 0x0C2D, 0x0C2E, 0x0C2F, 0x0C30,
            0x0C34, 0x0C35, 0x0C36, 0x0C37, 0x0C40, 0x0C41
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
    let leds = |pid| model(pid).leds;
    assert_eq!(
        (leds(0x0C17), leds(0x0C18), leds(0x0C19), leds(0x0C35)),
        (24, 24, 48, 16)
    );
    let hy3: Vec<u16> = MODELS
        .iter()
        .filter(|m| m.variant == Variant::Hy3)
        .map(|m| m.pid)
        .collect();
    assert_eq!(hy3, [0x0C22, 0x0C2F, 0x0C37, 0x0C41]);
    let one_map: Vec<u16> = MODELS
        .iter()
        .filter(|m| !m.second_map)
        .map(|m| m.pid)
        .collect();
    assert_eq!(one_map, [0x0C22, 0x0C2F]);
}

#[test]
fn section_2_4_ids_are_never_opened() {
    assert_eq!(
        NEVER,
        [
            0x0C02, 0x0C03, 0x0C04, 0x0C07, 0x0C08, 0x0C09, 0x0C0A, 0x0C12, 0x0C13, 0x0C14, 0x0C15,
            0x0C16
        ]
    );
    for pid in NEVER {
        assert!(SUPPORTED.iter().all(|e| e.pid != Some(pid)));
        // Not even when a device rule hands one over as a cooler this driver knows.
        for entry in SUPPORTED {
            let e = models::admit(0x1B1C, pid, (0xFF00, 0x01), entry).unwrap_err();
            assert!(e.contains("never"), "{e}");
        }
    }
    // Candela's other Corsair drivers' ids, the power supplies, and others.
    for pid in [
        0x0C10, 0x0C0B, 0x0C1A, 0x0C1C, 0x0C32, 0x0C2A, 0x0C3F, 0x0C56, 0x1C06, 0x0C33,
    ] {
        assert!(
            models::admit(0x1B1C, pid, (0xFF00, 0x01), &SUPPORTED[0]).is_err(),
            "{pid:04x}"
        );
    }
}

#[test]
fn only_its_own_ids_on_the_vendor_collection() {
    let entry = SUPPORTED.iter().find(|e| e.pid == Some(PLATINUM)).unwrap();
    assert_eq!(
        models::admit(0x1B1C, PLATINUM, (0xFF00, 0x01), entry)
            .unwrap()
            .pid,
        PLATINUM
    );
    assert!(models::admit(0x1B1C, PLATINUM, (0xFF01, 0x01), entry).is_err());
    assert!(models::admit(0x1B1C, PLATINUM_SE, (0xFF00, 0x01), entry).is_err());
    assert!(models::admit(0x1B1D, PLATINUM, (0xFF00, 0x01), entry).is_err());
}

// ---- LED layout (section 9) ----

#[test]
fn the_pump_head_grid_of_section_9() {
    assert_eq!(PUMP_GRID.iter().flatten().count(), 16);
    let mut seen: Vec<u16> = PUMP_GRID.iter().flatten().copied().collect();
    seen.sort_unstable();
    assert_eq!(seen, (0..16).collect::<Vec<u16>>());
    let at = |led: u16| {
        PUMP_GRID
            .iter()
            .position(|&c| c == Some(led))
            .map(|i| (i / 5, i % 5))
            .unwrap()
    };
    // The inner square: 0 left, 1 top, 2 right, 3 bottom.
    assert_eq!(
        [at(0), at(1), at(2), at(3)],
        [(2, 1), (1, 2), (2, 3), (3, 2)]
    );
    // The ring, clockwise from just below the middle on the right.
    let ring: Vec<(usize, usize)> = (4..16).map(at).collect();
    assert_eq!(
        ring,
        [
            (3, 4),
            (4, 3),
            (4, 2),
            (4, 1),
            (3, 0),
            (2, 0),
            (1, 0),
            (0, 1),
            (0, 2),
            (0, 3),
            (1, 4),
            (2, 4)
        ]
    );
}

#[test]
fn zones_follow_the_leds() {
    let zones = |pid| layout(model(pid));
    let counts = |pid| zones(pid).iter().map(|z| z.led_count).collect::<Vec<_>>();
    assert_eq!(counts(PLATINUM), [16, 4, 4]);
    assert_eq!(counts(0x0C17), [16, 4, 4]);
    assert_eq!(counts(PLATINUM_SE), [16, 16, 16]);
    for m in MODELS {
        let z = layout(m);
        assert_eq!(
            z.iter().map(|z| z.led_count).sum::<usize>(),
            usize::from(m.leds),
            "{:04x}",
            m.pid
        );
        assert!(matches!(
            z[0].layout,
            ZoneLayout::Matrix {
                width: 5,
                height: 5,
                ..
            }
        ));
    }
    assert_eq!(counts(ELITE_360), [16]);
    assert!(
        zones(PLATINUM)[1..]
            .iter()
            .all(|z| z.layout == ZoneLayout::Ring && z.rect.is_some())
    );
}

// ---- Limits (section 8) ----

#[test]
fn the_waits_and_rates_of_section_8() {
    let t = Timing::REAL;
    assert_eq!(t.answer, Duration::from_millis(100));
    assert_eq!(t.after_message, Duration::from_millis(5));
    assert_eq!(t.first_write, Duration::from_millis(60));
    assert_eq!(t.setup_gap, Duration::from_millis(50));
    assert_eq!(MAX_FPS, 20.0);
    assert!(POLL <= Duration::from_secs(1) && KEEPALIVE / 2 <= Duration::from_secs(1));
    assert!(RESEND >= Duration::from_secs(2) && RESEND <= Duration::from_secs(10));
    let fake = FakeHydro::new();
    let h = open_fake(&fake, PLATINUM);
    let caps = h.capabilities();
    assert_eq!(
        caps.output,
        candela_core::OutputMode::Live { max_fps: 20.0 }
    );
    assert_eq!(caps.keepalive_ms, Some(2000));
}

/// Another program (iCUE, FanControl) holds Corsair's lock while Candela lets go of the
/// fans: nothing went out, so that isn't done; tried again, it is.
#[test]
fn letting_go_while_the_lock_is_taken_isnt_done() {
    use crate::corsair_guard::TAKEN;
    let fake = FakeHydro::new();
    let mut h = open_fake(&fake, PLATINUM);
    h.set_fan("fan1", FanSet::Duty(30.0)).unwrap();
    fake.clear();
    TAKEN.set(true);
    // A speed goes out with the next round.
    h.set_fan("fan1", FanSet::Duty(100.0)).unwrap();
    assert!(matches!(h.set_fan("fan1", FanSet::Release), Err(DeviceError::Io(_))));
    assert!(cooling_sent(&fake).is_empty());
    TAKEN.set(false);
    h.set_fan("fan1", FanSet::Duty(100.0)).unwrap();
    h.set_fan("fan1", FanSet::Release).unwrap();
    assert_eq!(cooling_sent(&fake).len(), 1, "at 100 %");
}

// ---- The emergency service (docs/develop/service.md) ----

/// A fan's block on a curve the cooler runs: mode 00, no rpm or outside
/// temperature, duty byte 00 (FF before the third check, question 33).
const ON_A_CURVE: [u8; 6] = [0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
/// A curve at 100 % all the way: a held duty of 100 %.
const FULL_CURVE: [u8; 14] = [
    20, 0xFF, 30, 0xFF, 40, 0xFF, 45, 0xFF, 50, 0xFF, 55, 0xFF, 60, 0xFF,
];
/// Candela's own curve (25, 40, 50, 65, 75, 85 and 100 %), a fan's hand-back.
const OWN_CURVE: [u8; 14] = [
    20, 0x40, 30, 0x66, 35, 0x80, 40, 0xA6, 45, 0xBF, 50, 0xD9, 60, 0xFF,
];

/// `m` with its checksum (section 5.2) in byte 63.
fn sealed(mut m: Vec<u8>) -> Vec<u8> {
    m[63] = message::crc8(&m[1..63]);
    m
}

/// The main cooling message with sequence byte `seq`: fans 1 and 2 as (block,
/// curve), the pump in extreme (02), nothing saved.
fn rescue_main(seq: u8, fan1: (&[u8], &[u8]), fan2: (&[u8], &[u8])) -> Vec<u8> {
    sealed(golden(&[
        (0, 1, &[0x3F, seq]),
        (2, 5, &[0x14, 0x00, 0xFF, 0x05]),
        (6, 10, &[0xFF]),
        (11, 16, fan1.0),
        (17, 22, fan2.0),
        (23, 28, &[0x02, 0xFF, 0xFF, 0x00, 0x00, 0xFF]),
        (29, 29, &[0x07]),
        (30, 43, fan1.1),
        (44, 57, fan2.1),
    ]))
}

/// The third fan's message (HY3) with sequence byte `seq`: fan 3 as (block, curve)
/// in fan 1's place, fan 2's block and the pump block FF.
fn rescue_third(seq: u8, fan3: (&[u8], &[u8])) -> Vec<u8> {
    sealed(golden(&[
        (0, 1, &[0x3F, seq]),
        (2, 5, &[0x14, 0x00, 0xFF, 0x05]),
        (6, 10, &[0xFF]),
        (11, 16, fan3.0),
        (17, 28, &[0xFF]),
        (29, 29, &[0x07]),
        (30, 43, fan3.1),
    ]))
}

fn rescue_sets(sets: &[(&str, FanSet)]) -> Vec<(String, FanSet)> {
    sets.iter().map(|&(c, s)| (c.to_string(), s)).collect()
}

fn all_ok(done: &[(String, DeviceResult<()>)]) -> bool {
    done.iter().all(|(_, r)| r.is_ok())
}

/// Opened as the emergency service opens it (the status request, no start), an HY2
/// cooler gets one cooling message: the fans asked for and those not asked for at
/// full speed (a fixed duty while it reports no liquid temperature), a fan its entry
/// hands back on Candela's curve, the pump in extreme. Nothing else, and nothing is
/// let go of after it.
#[test]
fn the_emergency_service_rescues_hy2_fans_and_the_pump_with_one_set() {
    let full = (&ON_A_CURVE[..], &FULL_CURVE[..]);
    let fixed_full = (&[0x02, 0x00, 0x00, 0x00, 0x00, 0xFF][..], &[0u8; 14][..]);
    let own = (&ON_A_CURVE[..], &OWN_CURVE[..]);
    // The sets, the status the cooler reports, the message.
    type Case = (&'static [(&'static str, FanSet)], u8, Vec<u8>);
    let cases: [Case; 4] = [
        (
            &[("fan1", FanSet::Duty(100.0)), ("fan2", FanSet::Duty(100.0))],
            code::FINE,
            rescue_main(0x10, full, full),
        ),
        // Fan 2 not asked for: full speed too.
        (&[("fan1", FanSet::Duty(100.0))], code::FINE, rescue_main(0x10, full, full)),
        (
            &[("fan1", FanSet::Duty(100.0)), ("fan2", FanSet::Hardware)],
            code::FINE,
            rescue_main(0x10, full, own),
        ),
        (
            &[("fan1", FanSet::Duty(100.0)), ("fan2", FanSet::Duty(100.0))],
            code::SENSOR_FAULT,
            rescue_main(0x10, fixed_full, fixed_full),
        ),
    ];
    for (sets, status, wire) in cases {
        let fake = FakeHydro::new();
        fake.state().code = status;
        let mut h = open_fake(&fake, PLATINUM);
        assert!(
            h.fan_channels()
                .iter()
                .all(|c| c.rescued_by == candela_core::RescueBy::OneSet)
        );
        let done = h.rescue_fans(&rescue_sets(sets));
        assert!(all_ok(&done), "{done:?}");
        assert_eq!(done.len(), sets.len());
        assert_eq!(fake.messages(), vec![h1(), wire.clone()]);
        // Every message the rescue sends passes the allow-list as it is.
        assert!(gate(PLATINUM).check(&written(&wire)).is_ok());
        drop(h);
        assert_eq!(fake.messages().len(), 2, "nothing more when it is dropped");
    }
}

/// On HY3 the third fan's message goes first, then the main one, as in normal
/// operation; a fan handed back gets Candela's curve in its own message.
#[test]
fn the_emergency_service_rescues_hy3_fans_and_the_pump_with_one_set() {
    let full = (&ON_A_CURVE[..], &FULL_CURVE[..]);
    let own = (&ON_A_CURVE[..], &OWN_CURVE[..]);
    for (fan3, third) in [(FanSet::Duty(100.0), full), (FanSet::Hardware, own)] {
        for pid in [ELITE_360, PRO_XT_360] {
            let fake = FakeHydro::new();
            let mut h = open_fake(&fake, pid);
            assert!(
                h.fan_channels()
                    .iter()
                    .all(|c| c.rescued_by == candela_core::RescueBy::OneSet)
            );
            let sets = [
                ("fan1", FanSet::Duty(100.0)),
                ("fan2", FanSet::Duty(100.0)),
                ("fan3", fan3),
            ];
            let done = h.rescue_fans(&rescue_sets(&sets));
            assert!(all_ok(&done), "{done:?}");
            let wire = vec![h1(), rescue_third(0x13, third), rescue_main(0x18, full, full)];
            assert_eq!(fake.messages(), wire);
            for m in &wire[1..] {
                assert!(gate(pid).check(&written(m)).is_ok());
            }
        }
    }
}

/// A cooler that doesn't answer: every channel fails, and the next call (the
/// emergency service's, 2 s later, for those) sends the messages again; one that
/// answers one message and not the other has that one's fans fail only. One that is
/// gone says so, and nothing more goes out to it.
#[test]
fn the_emergency_service_tries_a_silent_cooler_again() {
    let full = (&ON_A_CURVE[..], &FULL_CURVE[..]);
    let own = (&ON_A_CURVE[..], &OWN_CURVE[..]);
    let fake = FakeHydro::new();
    let mut h = open_fake(&fake, PLATINUM);
    fake.state().gone = true;
    let sets = rescue_sets(&[("fan1", FanSet::Duty(100.0)), ("fan2", FanSet::Duty(100.0))]);
    let done = h.rescue_fans(&sets);
    assert!(
        done.iter()
            .all(|(_, r)| matches!(r, Err(DeviceError::Timeout))),
        "{done:?}"
    );
    fake.state().gone = false;
    assert!(all_ok(&h.rescue_fans(&sets)));
    assert_eq!(
        fake.messages(),
        vec![h1(), rescue_main(0x10, full, full), rescue_main(0x18, full, full)]
    );

    // HY3: the third fan's message fails on the way, the main one goes through.
    let fake = FakeHydro::new();
    let mut h = open_fake(&fake, ELITE_360);
    fake.state().fail_next = true;
    let sets = [
        ("fan1", FanSet::Hardware),
        ("fan2", FanSet::Duty(100.0)),
        ("fan3", FanSet::Duty(100.0)),
    ];
    let done = h.rescue_fans(&rescue_sets(&sets));
    let ok: Vec<bool> = done.iter().map(|(_, r)| r.is_ok()).collect();
    assert_eq!(ok, [true, true, false], "{done:?}");
    // Asked again for fan 3 alone: fan 1 keeps its hand-back, fan 2 full speed.
    let done = h.rescue_fans(&rescue_sets(&[("fan3", FanSet::Duty(100.0))]));
    assert!(all_ok(&done), "{done:?}");
    // (A write that failed doesn't move the counter on: the main message takes 2 too.)
    assert_eq!(
        fake.messages(),
        vec![
            h1(),
            rescue_third(0x13, full),
            rescue_main(0x10, own, full),
            rescue_third(0x1B, full),
            rescue_main(0x20, own, full),
        ]
    );

    // Unplugged: gone, and the main message doesn't follow.
    let fake = FakeHydro::new();
    let mut h = open_fake(&fake, ELITE_360);
    fake.state().unplugged = true;
    let done = h.rescue_fans(&rescue_sets(&sets));
    assert!(
        done.iter()
            .all(|(_, r)| matches!(r, Err(DeviceError::Disconnected))),
        "{done:?}"
    );
    assert_eq!(fake.messages(), vec![h1()]);
}

/// Another program holds Corsair's lock: nothing goes out, which isn't done; the
/// next call sends it. A channel the cooler hasn't fails, the others are rescued.
#[test]
fn the_emergency_service_waits_for_the_lock_and_knows_its_channels() {
    use crate::corsair_guard::TAKEN;
    let full = (&ON_A_CURVE[..], &FULL_CURVE[..]);
    let fake = FakeHydro::new();
    let mut h = open_fake(&fake, PLATINUM);
    let sets = rescue_sets(&[("fan1", FanSet::Duty(100.0)), ("fan3", FanSet::Duty(100.0))]);
    TAKEN.set(true);
    let done = h.rescue_fans(&sets);
    TAKEN.set(false);
    assert!(matches!(done[0].1, Err(DeviceError::Io(_))), "{done:?}");
    assert!(matches!(done[1].1, Err(DeviceError::Unsupported(_))));
    assert_eq!(fake.messages(), vec![h1()]);
    let done = h.rescue_fans(&sets);
    assert!(done[0].1.is_ok(), "{done:?}");
    assert!(matches!(done[1].1, Err(DeviceError::Unsupported(_))));
    assert_eq!(fake.messages(), vec![h1(), rescue_main(0x10, full, full)]);
}

/// On firmware older than 1.1.0 Candela never sets the fans: the emergency service
/// leaves them alone, and a rescue sends nothing.
#[test]
fn the_emergency_service_leaves_old_firmware_alone() {
    let fake = FakeHydro::new();
    fake.state().firmware = (1, 0, 9);
    let mut h = open_fake(&fake, PLATINUM);
    assert!(
        h.fan_channels()
            .iter()
            .all(|c| c.rescued_by == candela_core::RescueBy::NotKnown)
    );
    let done = h.rescue_fans(&rescue_sets(&[("fan1", FanSet::Duty(100.0))]));
    assert!(matches!(done[0].1, Err(DeviceError::Unsupported(_))));
    assert_eq!(fake.messages(), vec![h1()]);
}
