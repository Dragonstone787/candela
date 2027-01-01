//! The fan controller against section 13's golden packets, and its safety rules.

use super::*;
use crate::hid_util::MockIo;
use std::sync::{Arc, Mutex};

const FAST: Timing = Timing {
    poll: Duration::ZERO,
    answer: Duration::from_millis(20),
};

/// `head`, zeros up to the check value, the reserved 00.
fn golden(head: &[u8], check: u8) -> Vec<u8> {
    let mut m = head.to_vec();
    m.resize(LEN, 0);
    m[89] = check;
    m
}

fn info() -> DeviceInfo {
    DeviceInfo {
        id: "razer_fan_controller:test".into(),
        name: "Razer PWM PC Fan Controller".into(),
        vendor: "Razer".into(),
        kind: DeviceKind::Fan,
        driver: DRIVER.into(),
        location: String::new(),
        serial: None,
        firmware: None,
        product: None,
    }
}

#[derive(Default)]
struct State {
    sent: Vec<Vec<u8>>,
    /// Statuses for the coming answers; 02 once there are none.
    statuses: Vec<u8>,
    /// It doesn't answer at all.
    deaf: bool,
    /// It was unplugged: this handle is dead, though it may be back.
    gone: bool,
    /// Its coming answers are damaged on the way: a byte the check value covers changes.
    damaged: u32,
    /// What it says is plugged in, in place of a four-wire fan on port 1 and a three-wire one on port 2.
    plugged: Option<Vec<u8>>,
}

/// A controller: a four-wire fan on port 1, a three-wire one on port 2.
#[derive(Clone, Default)]
struct Fake(Arc<Mutex<State>>);

impl HidIo for Fake {
    fn write(&mut self, _: &[u8]) -> DeviceResult<usize> {
        panic!("no output reports")
    }
    fn read_timeout(&mut self, _: &mut [u8], _: i32) -> DeviceResult<usize> {
        panic!("no input reports")
    }
    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        let mut s = self.0.lock().unwrap();
        if s.gone {
            return Err(DeviceError::Disconnected);
        }
        s.sent.push(data.to_vec());
        Ok(())
    }
    fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        let mut s = self.0.lock().unwrap();
        if s.deaf {
            return Err(DeviceError::Timeout);
        }
        let mut m = s.sent.last().unwrap().clone();
        m[1] = if s.statuses.is_empty() {
            2
        } else {
            s.statuses.remove(0)
        };
        let plugged = s.plugged.clone().unwrap_or_else(|| vec![5, 8, 1, 2, 0, 9, 0, 0, 0, 0]);
        let data: &[u8] = match (m[7], m[8]) {
            (0x00, 0x87) => &[1, 1, 0, 0],
            (0x00, 0x82) => b"PM0000000000001 ",
            (0x00, 0xB5) => &plugged,
            (0x0D, 0x81) => &[1, 5, 0, 0, 0x04, 0xB0],
            _ => &[],
        };
        m[9..9 + data.len()].copy_from_slice(data);
        m[89] = wire::check(&m);
        if s.damaged > 0 {
            s.damaged -= 1;
            m[60] ^= 0x10;
        }
        buf[..LEN].copy_from_slice(&m);
        Ok(LEN)
    }
}

impl Fake {
    fn open(&self) -> FanController<Fake> {
        FanController::connect(Link::new(self.clone(), Guard::none(), FAST), info()).unwrap()
    }
    fn take(&self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.0.lock().unwrap().sent)
    }
    /// The duties sent since the last look, each after its port's mode.
    fn duties(&self) -> Vec<u8> {
        let sent: Vec<_> = self
            .take()
            .into_iter()
            .filter(|m| m[7] == 0x0D && m[8] != 0x81)
            .collect();
        sent.chunks(2)
            .map(|pair| {
                assert_eq!(pair[0][7..12], [0x0D, 0x02, 1, 5, 4]);
                assert_eq!(pair[1][7..11], [0x0D, 0x0D, 1, 5]);
                pair[1][11]
            })
            .collect()
    }
}

/// Section 13, byte for byte, in the order the driver sends them.
#[test]
fn golden_packets() {
    let fake = Fake::default();
    let mut d = fake.open();
    d.set_fan("port1", FanSet::Duty(50.0)).unwrap();
    d.fan_readings();
    let sent = fake.take();
    let want = [
        golden(&[0, 0, 1, 0, 0, 0, 0x04, 0x00, 0x87], 0x83),
        golden(&[0, 0, 2, 0, 0, 0, 0x10, 0x00, 0x82], 0x92),
        golden(&[0, 0, 3, 0, 0, 0, 0x50, 0x00, 0xB5], 0xE5),
        golden(&[0, 0, 4, 0, 0, 0, 0x04, 0x0D, 0x02, 1, 5, 4], 0x0B),
        golden(&[0, 0, 5, 0, 0, 0, 0x03, 0x0D, 0x0D, 1, 5, 0x32], 0x35),
        golden(&[0, 0, 6, 0, 0, 0, 0x06, 0x0D, 0x81, 1, 5], 0x8E),
    ];
    assert_eq!(sent[..6], want);
    // The three-wire fan's speed follows; no third port has a fan.
    assert_eq!(sent.len(), 7);
    assert_eq!(d.info.firmware.as_deref(), Some("1.1.0.0"));
    assert_eq!(d.info.serial.as_deref(), Some("PM0000000000001"));
}

#[test]
fn only_four_wire_fans_can_be_set_and_never_below_33() {
    let fake = Fake::default();
    let mut d = fake.open();
    fake.take();
    let channels = d.fan_channels();
    assert_eq!(channels.len(), 1);
    let ch = &channels[0];
    assert_eq!(
        (ch.id.as_str(), ch.min_duty, ch.can_stop),
        ("port1", 33.0, false)
    );
    assert!(!ch.can_hand_back && ch.keeps_without_power);
    assert!(d.fan_readings()[0].rpm.is_some());
    assert_eq!(d.sensor_readings()[0].value, 1200.0);
    for port in ["port2", "port3", "port4", "port9"] {
        assert!(d.set_fan(port, FanSet::Duty(50.0)).is_err());
    }
    assert!(d.set_fan("port1", FanSet::Hardware).is_err());
    assert!(fake.duties().is_empty());
    d.set_fan("port1", FanSet::Duty(0.0)).unwrap();
    assert_eq!(fake.duties(), [33]);
    d.set_fan("port1", FanSet::Duty(f32::NAN)).unwrap();
    d.set_fan("port1", FanSet::Release).unwrap();
    assert_eq!(fake.duties(), [100]);
}

/// What the emergency service does with a controller it opened afresh (never
/// started): full speed for its four-wire port (none can be handed back), the
/// readings, the release. The port's fixed mode and 100 %, then the speed reads of
/// both fans; nothing else.
#[test]
fn the_emergency_service_rescues_a_port_with_one_set() {
    let fake = Fake::default();
    let mut d = fake.open();
    assert!(d.fan_channels().iter().all(|c| c.rescued_by == candela_core::RescueBy::OneSet));
    fake.take();
    let done = d.rescue_fans(&[("port1".to_string(), FanSet::Duty(100.0))]);
    assert!(done.iter().all(|(_, r)| r.is_ok()), "{done:?}");
    let sent = fake.take();
    let what: Vec<[u8; 4]> = sent.iter().map(|m| [m[7], m[8], m[9], m[10]]).collect();
    assert_eq!(what, [[0x0D, 0x02, 1, 5], [0x0D, 0x0D, 1, 5], [0x0D, 0x81, 1, 5], [0x0D, 0x81, 1, 6]]);
    assert_eq!((sent[0][11], sent[1][11]), (4, 100), "fixed duty, at 100 %");
}

#[test]
fn duties_go_out_only_in_real_steps_and_slowly() {
    let t0 = Instant::now();
    let at = |s| t0 + Duration::from_secs(s);
    let mut p = Pace::default();
    assert_eq!(p.due(t0), None);
    p.wish(50, t0);
    assert_eq!(p.due(t0), Some(50), "the first at once");
    p.given = Some((50, t0));
    let mut due = |want, s| {
        p.want = Some(want);
        p.due(at(s))
    };
    assert_eq!(due(50, 3600), None, "never repeated");
    assert_eq!(due(54, 3600), None, "too small a step");
    assert_eq!(due(45, 29), None, "too soon");
    assert_eq!(due(45, 30), Some(45));
    assert_eq!(due(55, 29), None);
    assert_eq!(due(60, 0), None, "one a second at most");
    assert_eq!(due(60, 1), Some(60), "a large rise doesn't wait");
    p.given = Some((97, t0));
    p.want = Some(100);
    assert_eq!(p.due(at(1)), Some(100), "nor does full speed");
    // The exit speed goes out however small the step.
    p.want = Some(96);
    assert_eq!((p.due(at(1)), p.last()), (None, Some(96)));
    p.want = Some(97);
    assert_eq!(p.last(), None);
    // After a pause somebody else may have set it.
    p.asked = Some(t0);
    p.wish(97, at(2));
    assert_eq!(p.due(at(2)), None);
    p.wish(97, at(60));
    assert_eq!(p.due(at(60)), Some(97));
}

#[test]
fn an_unchanged_duty_goes_out_once_and_again_after_a_wake() {
    let fake = Fake::default();
    let mut d = fake.open();
    for _ in 0..20 {
        d.set_fan("port1", FanSet::Duty(60.0)).unwrap();
        d.keepalive().unwrap();
        d.fan_readings();
    }
    assert_eq!(fake.duties(), [60]);
    d.stop().unwrap();
    d.start().unwrap();
    d.set_fan("port1", FanSet::Duty(60.0)).unwrap();
    assert_eq!(fake.duties(), [60]);
    // Let go: the exit speed, then nothing.
    d.set_fan("port1", FanSet::Duty(62.0)).unwrap();
    assert!(fake.duties().is_empty());
    d.set_fan("port1", FanSet::Release).unwrap();
    assert_eq!(fake.duties(), [62]);
    d.set_fan("port1", FanSet::Release).unwrap();
    assert!(fake.duties().is_empty());
}

/// Nothing is sent while a duty stays: only the speed reads find out that the controller
/// was unplugged. The service must hear of it, or a controller that is back at its
/// power-on speed stays there.
#[test]
fn a_controller_that_is_gone_is_told_though_no_duty_changes() {
    let fake = Fake::default();
    let mut d = fake.open();
    assert!(d.capabilities().keepalive_ms.is_some(), "the service asks");
    let round = |d: &mut FanController<Fake>| {
        d.set_fan("port1", FanSet::Duty(60.0)).unwrap();
        d.fan_readings();
        fake.take();
        d.keepalive()
    };
    round(&mut d).unwrap();
    // Silence is no unplugging.
    fake.0.lock().unwrap().deaf = true;
    round(&mut d).unwrap();
    d.read_again = None;
    fake.0.lock().unwrap().gone = true;
    assert!(matches!(round(&mut d), Err(DeviceError::Disconnected)));
}

#[test]
fn failures_get_one_more_try_and_invalid_none() {
    let fake = Fake::default();
    let mut d = fake.open();
    fake.take();
    // Still working, then done: one message.
    fake.0.lock().unwrap().statuses = vec![1, 1, 2];
    d.link.ask(Ask::Speed(0)).unwrap();
    assert_eq!(fake.take().len(), 1);
    for status in [3, 4] {
        fake.0.lock().unwrap().statuses = vec![status];
        d.link.ask(Ask::Speed(0)).unwrap();
        let sent = fake.take();
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[1][2], sent[0][2] + 1, "under a new number");
    }
    // Invalid: no second try now, but every command says so.
    fake.0.lock().unwrap().statuses = vec![2, 5];
    let e = d.set_fan("port1", FanSet::Duty(50.0)).unwrap_err();
    assert!(matches!(e, DeviceError::Unsupported(_)));
    fake.take();
    let e = d.set_fan("port1", FanSet::Duty(50.0)).unwrap_err();
    assert!(matches!(e, DeviceError::Unsupported(_)));
    assert!(fake.take().is_empty());
    d.start().unwrap();
    // Silence: an error after two tries, and one message per round of readings.
    fake.0.lock().unwrap().deaf = true;
    let e = d.set_fan("port1", FanSet::Duty(80.0)).unwrap_err();
    assert!(matches!(e, DeviceError::Timeout));
    assert_eq!(fake.take().len(), 2);
    for _ in 0..5 {
        assert!(d.fan_readings()[0].rpm.is_none());
    }
    assert_eq!(fake.take().len(), 1);
}

/// An answer with another number or command isn't this message's.
#[test]
fn another_messages_answer_is_skipped() {
    let io = MockIo::new();
    let mut link = Link::new(io.clone(), Guard::none(), FAST);
    let mut old = Ask::Speed(0).message(31).to_vec();
    old[1] = 2;
    io.push_feature_reply(old);
    let mut other = Ask::Speed(0).message(1).to_vec();
    other[1] = 2;
    io.push_feature_reply(other);
    let mut ours = Ask::Firmware.message(1).to_vec();
    ours[1] = 2;
    ours[9..13].copy_from_slice(&[1, 2, 3, 4]);
    ours[89] = wire::check(&ours);
    io.push_feature_reply(ours);
    assert_eq!(link.ask(Ask::Firmware).unwrap()[..4], [1, 2, 3, 4]);
    // The numbers run from 0 to 31.
    link.number = 31;
    let _ = link.once(Ask::Firmware);
    assert_eq!(link.number, 0);
}

/// An answer with a wrong check value is damaged and counts as none (third check,
/// question 8): before, its speed or its list of fans was taken as it came.
#[test]
fn a_damaged_answer_counts_as_none() {
    let mut ours = Ask::Speed(0).message(6);
    ours[1] = 2;
    ours[9..15].copy_from_slice(&[1, 5, 0, 0, 0x04, 0xB0]);
    ours[89] = wire::check(&ours);
    let request = Ask::Speed(0).message(6);
    assert!(matches!(wire::answer(&request, &ours), Answer::Done(_)));
    for at in [3, 6, 13, 50, 88, 89] {
        let mut bad = ours;
        bad[at] ^= 0x01;
        assert_eq!(wire::answer(&request, &bad), Answer::NotYet, "byte {at}");
    }
    // A damaged answer, then the good one: the good one counts.
    let fake = Fake::default();
    let mut d = fake.open();
    fake.take();
    fake.0.lock().unwrap().damaged = 1;
    assert_eq!(d.fan_readings()[0].rpm, Some(1200));
    assert_eq!(fake.take().len(), 2, "one message for each port, none again");
    // Only damaged ones: no speed, as when it doesn't answer.
    fake.0.lock().unwrap().damaged = u32::MAX;
    d.read_again = None;
    assert_eq!(d.fan_readings()[0].rpm, None);
    let e = d.set_fan("port1", FanSet::Duty(50.0)).unwrap_err();
    assert!(matches!(e, DeviceError::Timeout), "{e:?}");
    // Nor is a controller opened on such answers.
    assert!(FanController::connect(Link::new(fake, Guard::none(), FAST), info()).is_err());
}

/// Another program (Libre Hardware Monitor, Fan Control) keeps the shared lock: nothing
/// goes out, and letting go of a port isn't done; once the lock is free again, it is.
#[test]
fn nothing_goes_out_while_another_program_keeps_the_lock() {
    use crate::corsair_guard::TAKEN;
    let fake = Fake::default();
    let mut d = fake.open();
    fake.take();
    TAKEN.set(true);
    let e = d.set_fan("port1", FanSet::Duty(60.0)).unwrap_err();
    assert!(matches!(e, DeviceError::Io(_)), "{e:?}");
    assert!(matches!(d.set_fan("port1", FanSet::Release), Err(DeviceError::Io(_))));
    d.read_again = None;
    assert_eq!(d.fan_readings()[0].rpm, None);
    assert!(fake.take().is_empty());
    TAKEN.set(false);
    d.set_fan("port1", FanSet::Duty(60.0)).unwrap();
    d.set_fan("port1", FanSet::Release).unwrap();
    assert_eq!(fake.duties(), [60]);
}

/// Section 11, and everything else that isn't described.
#[test]
fn nothing_else_can_go_out() {
    let sealed = |mut m: [u8; LEN]| {
        m[89] = wire::check(&m);
        m
    };
    let ok = Ask::FixedDuty(0).message(4);
    assert!(wire::allowed(&ok).is_ok());
    for mode in (0..=255u8).filter(|&m| m != 4) {
        let mut m = ok;
        m[11] = mode;
        assert!(wire::allowed(&sealed(m)).is_err(), "mode {mode}");
    }
    let duty = Ask::Duty(7, 33).message(0);
    for percent in 0..=255u8 {
        let mut m = duty;
        m[11] = percent;
        let fine = (33..=100).contains(&percent);
        assert_eq!(wire::allowed(&sealed(m)).is_ok(), fine, "{percent} %");
    }
    // Every other command, by group and number, in each length Candela uses.
    let known = [
        (0x00, 0x87),
        (0x00, 0x82),
        (0x00, 0xB5),
        (0x0D, 0x02),
        (0x0D, 0x0D),
        (0x0D, 0x81),
    ];
    for group in [0x00, 0x03, 0x07, 0x0D, 0x0F] {
        for number in 0..=255u8 {
            for base in [Ask::Firmware.message(0), ok, duty] {
                let mut m = base;
                (m[7], m[8]) = (group, number);
                if !known.contains(&(group, number)) {
                    assert!(wire::allowed(&sealed(m)).is_err());
                }
            }
        }
    }
    // Ports it doesn't have, wrong check values, numbers, lengths, trailing bytes.
    for port in [0, 4, 13, 255] {
        let mut m = ok;
        m[10] = port;
        assert!(wire::allowed(&sealed(m)).is_err());
    }
    for (at, value) in [(89, 0), (90, 1), (50, 1), (1, 2), (2, 32), (0, 1), (6, 5)] {
        let mut m = ok;
        m[at] = value;
        assert!(wire::allowed(&m).is_err(), "byte {at}");
        if at != 89 && at != 2 {
            assert!(wire::allowed(&sealed(m)).is_err(), "byte {at}");
        }
    }
    assert!(wire::allowed(&ok[..90]).is_err());
    assert!(wire::allowed(&[]).is_err());
}

#[test]
fn a_device_that_answers_otherwise_isnt_opened() {
    assert_eq!(wire::connected(&[5, 7, 1, 1]), None);
    assert_eq!(wire::connected(&[0; 80]), None);
    let fake = Fake::default();
    fake.0.lock().unwrap().deaf = true;
    assert!(FanController::connect(Link::new(fake, Guard::none(), FAST), info()).is_err());
}

#[test]
fn a_refused_duty_is_tried_again_after_a_pause() {
    let t0 = Instant::now();
    let due = |duty, times, want, secs| {
        let p = Pace {
            want: Some(want),
            refused: Some(Refusal {
                duty,
                at: t0,
                times,
            }),
            ..Pace::default()
        };
        p.due(t0 + Duration::from_secs(secs))
    };
    // Whatever small change is wanted, at the pace of any other duty.
    for want in [40, 50, 55] {
        assert_eq!(due(50, 1, want, 29), None, "{want}");
        assert_eq!(due(50, 1, want, 30), Some(want));
    }
    assert_eq!(due(50, 9, 60, 1), Some(60), "a large rise");
    assert_eq!(due(50, 9, 100, 0), None, "one a second at most");
    assert_eq!(due(50, 9, 100, 1), Some(100));
    // Full speed that was refused itself: soon, then ever more slowly.
    assert_eq!(due(100, 1, 100, 1), Some(100));
    assert_eq!(due(100, 3, 100, 2), None);
    assert_eq!(due(100, 3, 100, 4), Some(100));
    assert_eq!(due(100, 99, 100, 29), None);
    assert_eq!(due(100, 99, 100, 30), Some(100));
}

#[test]
fn a_refused_duty_goes_out_again_in_time_and_at_release() {
    let fake = Fake::default();
    let mut d = fake.open();
    fake.take();
    let refuse = || fake.0.lock().unwrap().statuses = vec![2, 5];
    refuse();
    d.set_fan("port1", FanSet::Duty(50.0)).unwrap_err();
    assert_eq!(fake.duties(), [50]);
    let ago = |d: &mut FanController<Fake>, by| {
        d.paces[0].refused.as_mut().unwrap().at -= by;
    };
    ago(&mut d, SETTLE);
    refuse();
    d.set_fan("port1", FanSet::Duty(50.0)).unwrap_err();
    assert_eq!(fake.duties(), [50]);
    assert_eq!(d.paces[0].refused.unwrap().times, 2);
    // Full speed a second later; taken, everything is as usual.
    ago(&mut d, SECOND);
    d.set_fan("port1", FanSet::Duty(100.0)).unwrap();
    assert_eq!(fake.duties(), [100]);
    d.set_fan("port1", FanSet::Duty(100.0)).unwrap();
    assert!(fake.duties().is_empty());
    // At release at once, though it was refused a moment ago.
    d.start().unwrap();
    refuse();
    d.set_fan("port1", FanSet::Duty(50.0)).unwrap_err();
    d.set_fan("port1", FanSet::Release).unwrap();
    assert_eq!(fake.duties(), [50, 50]);
    // Refused then too, the port isn't let go of: it still runs at the speed from
    // before. Asked again it goes out again, one a second.
    let give = |d: &mut FanController<Fake>| {
        let exit = d.set_fan("port1", FanSet::Duty(50.0));
        (exit, d.set_fan("port1", FanSet::Release))
    };
    d.set_fan("port1", FanSet::Duty(40.0)).unwrap();
    refuse();
    let (exit, left) = give(&mut d);
    assert!(matches!((exit, left), (Ok(()), Err(DeviceError::Io(_)))), "the pace holds it back; the release doesn't");
    assert_eq!(fake.duties(), [40, 50]);
    let (exit, left) = give(&mut d);
    assert!(matches!((exit, left), (Err(DeviceError::Unsupported(_)), Err(DeviceError::Io(_)))));
    assert!(fake.duties().is_empty());
    *d.paces[0].unleft.as_mut().unwrap() -= SECOND;
    give(&mut d).1.unwrap();
    assert_eq!(fake.duties(), [50]);
    assert!(d.paces[0].want.is_none());
}

/// "Detect connected devices" asks what is plugged in again, the read of the opening,
/// and sends nothing else; a fan plugged in since then is named, with the advice to
/// reconnect, and no port changes until then.
#[test]
fn detect_reads_the_ports_again_and_says_reconnect_when_they_changed() {
    let fake = Fake::default();
    let mut d = fake.open();
    assert_eq!(d.detection(), Detection::READS);
    fake.take();
    let found = d.detect_attached().unwrap();
    let sent = fake.take();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0][7..9], [0x00, 0xB5]);
    let kinds: Vec<_> = found.fans.iter().map(|f| (f.name.as_str(), f.found)).collect();
    assert_eq!(kinds[..3], [("Port 1", FanFound::FourPin), ("Port 2", FanFound::ThreePin), ("Port 3", FanFound::Nothing)]);
    assert!(found.notes.is_empty(), "{:?}", found.notes);
    fake.0.lock().unwrap().plugged = Some(vec![5, 8, 1, 2, 1, 9, 0, 0, 0, 0]);
    let found = d.detect_attached().unwrap();
    assert_eq!(found.fans[2].found, FanFound::FourPin);
    assert_eq!(found.notes, [format!("This isn't what it reported when Candela opened it. {}", hid_util::FANS_CHANGED)]);
    assert_eq!(d.fan_channels().len(), 1, "the channels stay those of the opening");
}
