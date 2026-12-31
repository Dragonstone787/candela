//! Tests from the golden packets of section 13 of both descriptions.

use super::*;
use crate::hid_util::MockIo;
use crate::read_only::testing::{Answering, packet, test_info, value};
use std::sync::{Arc, Mutex};

const FAST: Timing = Timing {
    answer: Duration::from_millis(5),
    silent: Duration::from_secs(60),
    driver: Duration::ZERO,
    look: Duration::ZERO,
    looks: Duration::from_millis(30),
    lag: Duration::ZERO,
    rest: Duration::from_secs(60),
};
const STATUS_II: &str = "EC 19 00 1F 04 98 08 A2 03";
const STATUS_III: &str = "EC 19 00 00 00 1F 04 98 08 00 A2 03";

fn p(hex: &str) -> Vec<u8> {
    packet(hex, wire::LEN)
}

/// What a made-up Ryujin III does.
#[derive(Clone, Debug)]
struct State {
    status: Vec<u8>,
    usb: u8,
    pump: u8,
    fan: u8,
    /// What the pump really runs at while USB drives it; a duty equal to the
    /// reported one isn't passed on (section 4.5).
    real: u8,
    /// It never lets USB drive the pump.
    stuck: bool,
    /// It never lets the header drive the pump again.
    kept: bool,
    /// It answers nothing.
    dead: bool,
}

impl State {
    fn answer(&mut self, m: &[u8]) -> Vec<Vec<u8>> {
        if self.dead {
            return Vec::new();
        }
        match m[1] {
            0x82 => {
                let mut r = p("EC 02 00");
                r[3..18].copy_from_slice(b"AURJ2-S750-0108");
                vec![r]
            }
            0x99 => vec![self.status.clone()],
            0x9A => vec![p(&format!(
                "EC 1A 00 {:02X} {:02X} {:02X}",
                self.usb, self.pump, self.fan
            ))],
            0x1A => {
                let usb = if self.stuck { 0 } else { m[2].max(u8::from(self.kept)) };
                if usb > self.usb {
                    self.real = 100;
                }
                if m[3] != self.pump {
                    self.real = m[3];
                }
                (self.usb, self.pump, self.fan) = (usb, m[3], m[4]);
                vec![p("EC 1A")]
            }
            _ => Vec::new(),
        }
    }
}

type Shared = Arc<Mutex<State>>;
type Rule = Box<dyn FnMut(&[u8]) -> Vec<Vec<u8>> + Send>;
type Rig<F> = ReadOnly<Cooler<Answering<F>>>;

fn open_with<F: FnMut(&[u8]) -> Vec<Vec<u8>> + Send>(
    rule: F,
    generation: Generation,
    timing: Timing,
) -> DeviceResult<Rig<F>> {
    open_again(rule, generation, timing, Before::default())
}

/// The same, with what the last handle knew of the fan.
fn open_again<F: FnMut(&[u8]) -> Vec<Vec<u8>> + Send>(
    rule: F,
    generation: Generation,
    timing: Timing,
    fan_before: Before,
) -> DeviceResult<Rig<F>> {
    let io = Answering {
        mock: MockIo::new(),
        rule,
    };
    let c = Cooler::open(io, test_info(DRIVER), generation, timing, fan_before)?;
    let mut d = ReadOnly::new(c);
    d.start().unwrap();
    Ok(d)
}

/// A Ryujin III after power-on: the header drives the pump, 40 % and 30 %.
fn iii(timing: Timing) -> (Rig<Rule>, Shared) {
    let state = Arc::new(Mutex::new(State {
        status: p(STATUS_III),
        usb: 0,
        pump: 40,
        fan: 30,
        real: 100,
        stuck: false,
        kept: false,
        dead: false,
    }));
    let of = state.clone();
    let rule: Rule = Box::new(move |m| of.lock().unwrap().answer(m));
    let d = open_with(rule, Generation::Three, timing);
    let d = d.unwrap();
    d.source.io.mock.clear();
    (d, state)
}

/// The set messages that went out since the last look.
fn sets<F: FnMut(&[u8]) -> Vec<Vec<u8>> + Send>(d: &mut Rig<F>) -> Vec<Vec<u8>> {
    let mock = &mut d.source.io.mock;
    let out = mock
        .writes()
        .iter()
        .filter(|m| m[1] < 0x80)
        .cloned()
        .collect();
    mock.clear();
    out
}

/// One tick of fan control.
fn tick<F: FnMut(&[u8]) -> Vec<Vec<u8>> + Send>(d: &mut Rig<F>, pump: f32) -> DeviceResult<()> {
    let r = d.set_fan(PUMP, FanSet::Duty(pump));
    d.fan_readings();
    r
}

#[test]
fn questions_and_answers_match_the_golden_packets() {
    for (ask, hex) in [
        (Ask::Firmware, "EC 82"),
        (Ask::Status, "EC 99"),
        (Ask::Duties, "EC 9A"),
        (Ask::BoxSpeeds, "EC A0"),
        (Ask::BoxDuty, "EC A1"),
    ] {
        assert_eq!(ask.message().to_vec(), p(hex));
    }
    let want = Some(Status {
        liquid: 31.4,
        pump: 2200,
        fan: 930,
    });
    assert_eq!(wire::status(Generation::Two, &p(STATUS_II)), want);
    assert_eq!(wire::status(Generation::Three, &p(STATUS_III)), want);
    // The other generation's layout, and the LCD description's examples.
    assert_eq!(
        wire::status(Generation::Three, &p(STATUS_II)).map(|s| s.liquid),
        None
    );
    let s = wire::status(Generation::Three, &p("EC 19 00 00 00 24 03 60 09 00 D0 07")).unwrap();
    assert_eq!((s.liquid, s.pump, s.fan), (36.3, 2400, 2000));
    let s = wire::status(Generation::Two, &p("EC 19 00 1F 05 60 09 D0 07")).unwrap();
    assert_eq!((s.liquid, s.pump, s.fan), (31.5, 2400, 2000));
    assert_eq!(
        wire::duties(&p("EC 1A 00 00 28 1E")),
        Some(Duties {
            usb: false,
            pump: 40,
            fan: 30
        })
    );
    // Third check, question 10: zeros are real duties in the answer to `EC 9A`; a set
    // message's answer, which looks the same, is told apart by the question open.
    assert_eq!(
        wire::duties(&p("EC 1A")),
        Some(Duties {
            usb: false,
            pump: 0,
            fan: 0
        })
    );
    assert_eq!(wire::duties(&p("EC 1A 00 02")), None);
    assert_eq!(wire::duties(&p("EC 1A 00 00 65")), None);
    assert_eq!(
        wire::box_speeds(&p("EC 20 00 E8 03 4C 04 B0 04 14 05")),
        Some([1100, 1200, 1300, 1000])
    );
}

#[test]
fn a_ryujin_iii_is_opened_and_read() {
    let (mut d, _) = iii(FAST);
    assert_eq!(d.info().firmware.as_deref(), Some("AURJ2-S750-0108"));
    assert_eq!(value(&d.sensor_readings(), "liquid"), Some(31.4));
    assert_eq!(
        d.fan_readings(),
        [
            // The header drives the pump: at which duty isn't known.
            FanReading::new(PUMP, Some(2200), None),
            FanReading::new(FAN, Some(930), Some(30.0)),
        ]
    );
    d.source.read().unwrap();
    assert_eq!(d.source.io.mock.writes(), [p("EC 99"), p("EC 9A")]);
    // Nobody runs a fan: nothing is ever set.
    d.stop().unwrap();
    assert!(sets(&mut d).is_empty());
}

#[test]
fn the_reported_duty_is_reached_by_way_of_one_beside_it() {
    let (mut d, state) = iii(FAST);
    tick(&mut d, 40.0).unwrap();
    // Asked between the two who drives the pump.
    assert_eq!(
        d.source.io.mock.writes(),
        [p("EC 1A 01 29 1E"), p("EC 9A"), p("EC 1A 01 28 1E")]
    );
    assert_eq!(state.lock().unwrap().real, 40, "not at full speed");
    sets(&mut d);
    // It runs now: nothing more goes out, also after the next readings.
    d.source.read().unwrap();
    tick(&mut d, 40.0).unwrap();
    assert!(sets(&mut d).is_empty());
    tick(&mut d, 41.0).unwrap();
    assert_eq!(sets(&mut d), [p("EC 1A 01 29 1E")]);
    // 100 % is reached from below.
    let (mut d, state) = iii(FAST);
    state.lock().unwrap().pump = 100;
    d.source.read().unwrap();
    tick(&mut d, 100.0).unwrap();
    assert_eq!(sets(&mut d), [p("EC 1A 01 63 1E"), p("EC 1A 01 64 1E")]);
}

#[test]
fn another_duty_goes_out_alone() {
    let (mut d, state) = iii(FAST);
    tick(&mut d, 60.0).unwrap();
    assert_eq!(sets(&mut d), [p("EC 1A 01 3C 1E")]);
    assert_eq!(state.lock().unwrap().real, 60);
    let r = d.fan_readings();
    assert_eq!(r[0], FanReading::new(PUMP, Some(2200), Some(60.0)));
}

#[test]
fn a_change_of_the_fan_leaves_the_pump_to_its_driver() {
    let (mut d, state) = iii(FAST);
    d.set_fan(FAN, FanSet::Duty(50.0)).unwrap();
    d.fan_readings();
    assert_eq!(sets(&mut d), [p("EC 1A 00 28 32")]);
    d.fan_readings();
    assert!(sets(&mut d).is_empty());
    // Back to what it was.
    d.set_fan(FAN, FanSet::Release).unwrap();
    assert_eq!(sets(&mut d), [p("EC 1A 00 28 1E")]);
    // A pump some program left on USB below the floor is raised. The fan gets 30 %,
    // the III's lowest (third check, question 11; it was 20 %, so the fan is at 40 %
    // here for a change to show).
    {
        let mut s = state.lock().unwrap();
        (s.usb, s.pump, s.fan) = (1, 10, 40);
    }
    d.source.read().unwrap();
    d.set_fan(FAN, FanSet::Duty(5.0)).unwrap();
    d.fan_readings();
    assert_eq!(sets(&mut d), [p("EC 1A 01 1E 1E")]);
}

/// Third check, question 11: below about 30 % the III's fan stands still.
#[test]
fn the_fan_of_a_ryujin_iii_gets_30_percent_at_least() {
    let (mut d, _) = iii(FAST);
    let fan = d.fan_channels().into_iter().find(|c| c.id == FAN).unwrap();
    assert_eq!(fan.min_duty, 30.0);
    d.set_fan(FAN, FanSet::Duty(50.0)).unwrap();
    d.fan_readings();
    sets(&mut d);
    for asked in [0.0, 10.0, 20.0, 29.0] {
        d.set_fan(FAN, FanSet::Duty(asked)).unwrap();
        d.fan_readings();
        let out = sets(&mut d);
        assert!(out.iter().all(|m| m[4] == 30), "{asked}: {out:02x?}");
    }
    assert_eq!(fan_lowest(Generation::Two), 20, "the II keeps 20 %");
}

/// Third check, question 10: a III that reports the header, 0 % and 0 % has those
/// duties; before, they stayed unknown and the pump could never be taken.
#[test]
fn a_ryujin_iii_that_reports_three_zeros_has_those_duties() {
    let (mut d, state) = iii(FAST);
    {
        let mut s = state.lock().unwrap();
        (s.usb, s.pump, s.fan) = (0, 0, 0);
    }
    d.source.read().unwrap();
    let r = d.fan_readings();
    assert_eq!(r[1], FanReading::new(FAN, Some(930), Some(0.0)));
    sets(&mut d);
    tick(&mut d, 40.0).unwrap();
    assert_eq!(sets(&mut d), [p("EC 1A 01 28 00")]);
    assert_eq!(state.lock().unwrap().usb, 1);
    // Given back with what it reported.
    d.stop().unwrap();
    assert_eq!(sets(&mut d), [p("EC 1A 00 28 00")]);
    assert_eq!(state.lock().unwrap().usb, 0);
}

#[test]
fn letting_go_gives_the_header_the_pump_and_the_fan_its_duty() {
    let (mut d, state) = iii(FAST);
    d.set_fan(FAN, FanSet::Duty(50.0)).unwrap();
    tick(&mut d, 60.0).unwrap();
    sets(&mut d);
    // The pump alone, whatever exit speed came before.
    d.set_fan(PUMP, FanSet::Duty(100.0)).unwrap();
    d.set_fan(PUMP, FanSet::Release).unwrap();
    assert_eq!(sets(&mut d), [p("EC 1A 00 3C 32")]);
    assert_eq!(state.lock().unwrap().usb, 0);
    // Both at once.
    tick(&mut d, 70.0).unwrap();
    sets(&mut d);
    d.stop().unwrap();
    assert_eq!(sets(&mut d), [p("EC 1A 00 46 1E")]);
    d.stop().unwrap();
    assert!(sets(&mut d).is_empty(), "only once");
}

/// The handle was lost before Candela let go, and fan control lets go with the next one:
/// USB still drives the pump, and the fan has Candela's duty.
#[test]
fn a_cooler_opened_afresh_gets_its_pump_and_its_fan_back() {
    let (mut old, state) = iii(FAST);
    tick(&mut old, 30.0).unwrap();
    let again = |fan_before: &Before| {
        let of = state.clone();
        let rule: Rule = Box::new(move |m| of.lock().unwrap().answer(m));
        open_again(rule, Generation::Three, FAST, fan_before.clone()).unwrap()
    };
    let mut d = again(&old.source.fan_before);
    // Nothing by itself: the pump may be Armoury Crate's.
    d.stop().unwrap();
    assert!(sets(&mut d).is_empty() && state.lock().unwrap().usb == 1);
    d.set_fan(PUMP, FanSet::Hardware).unwrap();
    assert_eq!(state.lock().unwrap().usb, 0);
    // The header's pump isn't touched again.
    sets(&mut d);
    d.set_fan(PUMP, FanSet::Release).unwrap();
    d.set_fan(PUMP, FanSet::Hardware).unwrap();
    assert!(sets(&mut d).is_empty());
    // The fan alone, and another duty for it on the new handle: Candela's last one isn't
    // what it had before.
    old.set_fan(FAN, FanSet::Duty(50.0)).unwrap();
    old.fan_readings();
    assert_eq!(state.lock().unwrap().fan, 50);
    let mut d = again(&old.source.fan_before);
    d.set_fan(FAN, FanSet::Duty(60.0)).unwrap();
    d.fan_readings();
    d.set_fan(FAN, FanSet::Hardware).unwrap();
    d.set_fan(FAN, FanSet::Release).unwrap();
    assert_eq!(state.lock().unwrap().fan, 30);
}

/// What the emergency service does with a cooler it opened afresh (never started)
/// after Candela had the pump: the hand-back, the readings, the release. One set
/// message gives the header the pump, the fan keeps its duty, and nothing else goes
/// out. The pump head's fan isn't rescued this way.
#[test]
fn the_emergency_service_gives_the_pump_back_with_one_set() {
    let (mut old, state) = iii(FAST);
    tick(&mut old, 60.0).unwrap();
    assert_eq!(state.lock().unwrap().usb, 1);
    let of = state.clone();
    let rule: Rule = Box::new(move |m| of.lock().unwrap().answer(m));
    let io = Answering { mock: MockIo::new(), rule };
    let c = Cooler::open(io, test_info(DRIVER), Generation::Three, FAST, Before::default()).unwrap();
    let mut d = ReadOnly::new(c);
    let by: Vec<_> = d.fan_channels().into_iter().map(|c| c.rescued_by).collect();
    assert_eq!(by, [candela_core::RescueBy::OneSet, candela_core::RescueBy::NotKnown]);
    sets(&mut d);
    let done = d.rescue_fans(&[(PUMP.to_string(), FanSet::Hardware)]);
    assert!(done.iter().all(|(_, r)| r.is_ok()), "{done:?}");
    assert_eq!(sets(&mut d), [p("EC 1A 00 3C 1E")]);
    let s = state.lock().unwrap().clone();
    assert_eq!((s.usb, s.fan), (0, 30), "the header's");
}

/// The header never gets the pump back: it runs at full speed, not at Candela's last
/// duty, and each release tries again.
#[test]
fn a_pump_that_cant_be_given_back_runs_at_full_speed() {
    let (mut d, state) = iii(FAST);
    tick(&mut d, 30.0).unwrap();
    state.lock().unwrap().kept = true;
    for _ in 0..2 {
        assert!(d.set_fan(PUMP, FanSet::Hardware).is_err());
        let s = state.lock().unwrap().clone();
        assert_eq!((s.usb, s.pump, s.real), (1, 100, 100));
    }
    state.lock().unwrap().kept = false;
    d.set_fan(PUMP, FanSet::Hardware).unwrap();
    assert_eq!(state.lock().unwrap().usb, 0);
}

#[test]
fn a_hot_or_unknown_liquid_takes_the_pump_to_full_speed() {
    let (mut d, state) = iii(FAST);
    tick(&mut d, 50.0).unwrap();
    sets(&mut d);
    let liquid = |t: u8| state.lock().unwrap().status[5..7].copy_from_slice(&[t, 0]);
    for (t, duty) in [(60, 100), (58, 100), (56, 50), (0, 100), (40, 50)] {
        liquid(t);
        d.source.read().unwrap();
        tick(&mut d, 50.0).unwrap();
        d.fan_readings();
        assert_eq!(state.lock().unwrap().pump, duty, "{t} °C");
    }
    // Not when Candela doesn't run the pump.
    d.set_fan(PUMP, FanSet::Release).unwrap();
    sets(&mut d);
    liquid(70);
    d.source.read().unwrap();
    d.fan_readings();
    assert!(sets(&mut d).is_empty());
}

#[test]
fn the_pump_is_taken_again_when_the_header_got_it_back() {
    let (mut d, state) = iii(FAST);
    tick(&mut d, 60.0).unwrap();
    sets(&mut d);
    // The power was off.
    (state.lock().unwrap().usb, state.lock().unwrap().pump) = (0, 40);
    d.source.read().unwrap();
    tick(&mut d, 60.0).unwrap();
    assert_eq!(sets(&mut d), [p("EC 1A 01 3C 1E")]);
    // The same after a sleep, with the reported duty wanted.
    d.stop().unwrap();
    (state.lock().unwrap().usb, state.lock().unwrap().pump) = (0, 40);
    d.start().unwrap();
    sets(&mut d);
    tick(&mut d, 40.0).unwrap();
    assert_eq!(sets(&mut d), [p("EC 1A 01 29 1E"), p("EC 1A 01 28 1E")]);
}

#[test]
fn the_driver_changes_at_most_once_a_second() {
    let slow = Timing {
        driver: Duration::from_millis(80),
        ..FAST
    };
    let (mut d, _) = iii(slow);
    // Before the tick: the wait counts from the change in it, which may come late on a
    // busy computer.
    let taken = Instant::now();
    tick(&mut d, 60.0).unwrap();
    // Giving it back waits that long.
    d.set_fan(PUMP, FanSet::Release).unwrap();
    assert!(taken.elapsed() >= Duration::from_millis(70));
    sets(&mut d);
    // Taking it again is put off to a later tick.
    tick(&mut d, 70.0).unwrap();
    assert!(sets(&mut d).is_empty());
    std::thread::sleep(Duration::from_millis(90));
    tick(&mut d, 70.0).unwrap();
    assert_eq!(sets(&mut d), [p("EC 1A 01 46 1E")]);
}

#[test]
fn a_pump_that_stays_with_the_header_is_reported_and_not_tried_without_end() {
    let (mut d, state) = iii(FAST);
    state.lock().unwrap().stuck = true;
    let errors = (0..8).filter(|_| tick(&mut d, 60.0).is_err()).count();
    assert_eq!((errors, sets(&mut d).len()), (3, 3));
    assert!(d.warning().is_some());
    // Full speed is tried all the same.
    let _ = tick(&mut d, 100.0);
    assert!(!sets(&mut d).is_empty());
}

#[test]
fn a_silent_ryujin_iii_is_opened_afresh() {
    let (mut d, state) = iii(FAST);
    state.lock().unwrap().dead = true;
    d.source.read().unwrap_err();
    let none = open_with(|_: &[u8]| Vec::new(), Generation::Three, FAST);
    assert!(matches!(none, Err(DeviceError::Timeout)));
}

/// A Ryujin II with a fan box, and whether it answers now.
fn ii() -> (Rig<Rule>, Arc<Mutex<bool>>) {
    let talks = Arc::new(Mutex::new(true));
    let of = talks.clone();
    let rule: Rule = Box::new(move |m| {
        if !*of.lock().unwrap() {
            return Vec::new();
        }
        match m[1] {
            0x99 => vec![p(STATUS_II)],
            0x9A => vec![p("EC 1A 00 00 3C 32")],
            0xA0 => vec![p("EC 20 00 E8 03 4C 04 B0 04 14 05")],
            0xA1 => vec![p("EC 21 00 00 FF")],
            _ => Vec::new(),
        }
    });
    (open_with(rule, Generation::Two, FAST).unwrap(), talks)
}

#[test]
fn a_ryujin_ii_is_only_read() {
    let (mut d, _) = ii();
    let s = d.sensor_readings();
    for (key, v) in [
        ("liquid", 31.4),
        ("pump", 2200.0),
        ("fan", 930.0),
        ("pump_duty", 60.0),
        ("fan_duty", 50.0),
        ("box1", 1100.0),
        ("box4", 1000.0),
        ("box_duty", 100.0),
    ] {
        let got = value(&s, key).unwrap();
        assert!((got - v).abs() < 0.01, "{key}: {got}");
    }
    assert!(d.fan_channels().is_empty() && d.fan_readings().is_empty());
    assert!(d.set_fan(PUMP, FanSet::Duty(100.0)).is_err());
    d.stop().unwrap();
    assert!(sets(&mut d).is_empty());
}

#[test]
fn a_ryujin_ii_whose_screen_is_in_use_is_silent_without_an_error() {
    let (mut d, talks) = ii();
    *talks.lock().unwrap() = false;
    d.source.io.mock.clear();
    for _ in 0..10 {
        d.source.read().unwrap();
    }
    assert!(d.sensor_readings().is_empty());
    assert_eq!(
        d.source.io.mock.writes(),
        [p("EC 99")],
        "asked now and then"
    );
    *talks.lock().unwrap() = true;
    d.source.silent_until = Some(Instant::now());
    d.source.read().unwrap();
    assert!(!d.source.sensors().is_empty());
    // It is also opened while the screen runs.
    assert!(open_with(|_: &[u8]| Vec::new(), Generation::Two, FAST).is_ok());
}

#[test]
fn nothing_else_can_go_out() {
    use Generation::{Three, Two};
    for command in 0..=255u8 {
        let m = p(&format!("EC {command:02X}"));
        let both = [0x82, 0x99, 0x9A].contains(&command);
        let boxed = [0xA0, 0xA1].contains(&command);
        // `EC 1A` and zeros: the header drives the pump, the fan stands still.
        assert_eq!(wire::allowed(&m, Three).is_ok(), both || command == 0x1A);
        assert_eq!(wire::allowed(&m, Two).is_ok(), both || boxed);
    }
    for hex in [
        // A pump that USB drives below 30 % (section 11, as the third check put it).
        "EC 1A 01 1D 1E",
        "EC 1A 01 00 1E",
        "EC 1A 01 65 1E",
        "EC 1A 01 3C 65",
        "EC 1A 02 3C 1E",
        "EC 1A 01 3C 1E 01",
        "EC 51 20",
        "EC 51 14",
        "EC 51 21",
        "EC 52 02",
        "EC 53 00",
        "EC 5C",
        "EC 73",
        "EC 7F 03 00 84 03",
        "EC 11",
        "EC 21 00 00 80",
        "EC D0",
        "EE 99",
    ] {
        assert!(wire::allowed(&p(hex), Three).is_err(), "{hex}");
        assert!(wire::allowed(&p(hex), Two).is_err(), "{hex}");
    }
    for hex in ["EC 1A 01 3C 1E", "EC 1A 00 3C 32", "EC 1A 00 0A 1E"] {
        assert!(wire::allowed(&p(hex), Three).is_ok(), "{hex}");
        assert!(wire::allowed(&p(hex), Two).is_err(), "no duty for a II");
        assert!(wire::allowed(&p(hex)[..64], Three).is_err());
    }
}

#[test]
fn only_the_control_collection_of_known_coolers_is_taken() {
    for d in SUPPORTED {
        assert!(generation(d.pid.unwrap()).is_some());
        assert_eq!(
            (d.interface, d.usage_page, d.usage),
            (Some(1), Some(0xFF72), Some(0xA1))
        );
    }
    assert!(generation(0x18AE).is_none(), "the first Ryujin");
}

#[test]
fn a_device_with_other_reports_is_left_alone() {
    use crate::laptop_usb::tests::descriptor;
    let both = |id, out, answers| {
        let mut d = descriptor(Kind::Output, Some(id), out);
        d.extend(descriptor(Kind::Input, Some(id), answers));
        d
    };
    assert!(check_descriptor(&both(0xEC, 64, 64)).is_ok());
    assert!(check_descriptor(&both(0xEC, 64, 32)).is_ok());
    assert!(check_descriptor(&both(0xEC, 8, 64)).is_err());
    assert!(check_descriptor(&both(0xED, 64, 64)).is_err());
    assert!(check_descriptor(&[]).is_err());
}

/// While Armoury Crate runs, fan control sends nothing, but still asks for readings.
#[test]
fn left_to_armoury_crate_nothing_goes_out() {
    let (mut d, state) = iii(FAST);
    d.set_fan(FAN, FanSet::Duty(50.0)).unwrap();
    tick(&mut d, 60.0).unwrap();
    sets(&mut d);
    {
        let mut s = state.lock().unwrap();
        (s.pump, s.fan) = (75, 35);
    }
    for _ in 0..3 {
        d.source.read().unwrap();
        d.fan_readings();
    }
    assert!(sets(&mut d).is_empty());
    // A critical temperature still gets through; the fan nobody chose this time
    // keeps Armoury Crate's duty.
    tick(&mut d, 100.0).unwrap();
    assert_eq!(sets(&mut d), [p("EC 1A 01 64 23")]);
    // It quit: Candela's duties again.
    d.set_fan(FAN, FanSet::Duty(50.0)).unwrap();
    tick(&mut d, 60.0).unwrap();
    assert_eq!(sets(&mut d), [p("EC 1A 01 3C 32")]);
    // Letting go still gives the header its pump and the fan its duty.
    d.fan_readings();
    d.stop().unwrap();
    assert_eq!(sets(&mut d), [p("EC 1A 00 3C 1E")]);
}
