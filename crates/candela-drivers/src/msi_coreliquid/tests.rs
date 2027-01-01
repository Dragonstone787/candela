//! Tests from the golden packets of the description's sections 0, 0.1 and 13.

use super::*;
use crate::hid_util::MockIo;
use crate::read_only::testing::{packet, test_info, value};
use candela_core::FanKind;
use std::sync::{Arc, Mutex};

const STATUS: &str = "D0 31 00 00 00 00 00 00 27 04 D0 06 00 00 22 00 7D 00 7D 00 00 00 1C 00 00 \
                      00 00 00 14 00 32 00";
pub(super) const FAST: Timing = Timing {
    answer: Duration::from_millis(5),
    halves: Duration::ZERO,
    settle: Duration::ZERO,
    pace: Duration::ZERO,
    rest: Duration::from_secs(60),
    look: Duration::from_secs(60),
    lost: Duration::from_secs(60),
};

/// A setup message: its second byte and the five blocks.
fn setup(command: u8, blocks: [&str; SLOTS]) -> Vec<u8> {
    packet(&format!("D0 {command:02X} {}", blocks.join(" ")), wire::LEN)
}

/// The answer to the model question.
fn model(number: u8) -> Vec<u8> {
    let mut r = vec![0xCC; wire::LEN];
    r[..3].copy_from_slice(&[0x01, 0x5A, number]);
    r
}

const BALANCE: &str = "01 00 00 00 00 00 00 00";
const POWER_ON: &str = "04 00 00 00 00 00 00 00";
const AT_50: &str = "03 32 32 32 32 32 32 32";
const AT_40: &str = "03 28 28 28 28 28 28 28";
const AT_60: &str = "03 3C 3C 3C 3C 3C 3C 3C";
const AT_80: &str = "03 50 50 50 50 50 50 50";
const AT_20: &str = "03 14 14 14 14 14 14 14";
const CURVE: &str = "03 32 3C 50 64 00 00 00";
const FULL: &str = "03 64 64 64 64 64 64 64";
const FLAT: &str = "03 00 00 00 00 00 00 00";

/// The slowest Candela sends, and how the cooler has it.
const LOW: [(&str, f32); 3] = [("radiator", 20.0), ("cap", 20.0), ("pump", 60.0)];
const HAS_LOW: [[u8; 2]; SLOTS] = [[3, 20], [3, 20], [3, 20], [3, 20], [3, 60]];
const ALL: [&str; 3] = ["radiator", "cap", "pump"];

const MODEL_QUESTION: [u8; 2] = [0x01, 0xB1];

/// Which writes fail, and how.
type Broken = Box<dyn FnMut(&[u8]) -> Option<DeviceError> + Send>;

/// The next `left` questions that start with `head` get no answer.
pub(super) fn no_answer(head: [u8; 2], mut left: u32) -> Broken {
    Box::new(move |m| {
        let fails = left > 0 && m[..2] == head;
        left -= u32::from(fails);
        fails.then_some(DeviceError::Timeout)
    })
}

/// The look whether the cooler took a setup gets no answer, but the one after what
/// goes out then does.
fn unseen() -> Broken {
    let (mut last, mut looks) = ([0; 2], 0);
    Box::new(move |m| {
        let look = matches!(last, [0xD0, 0x41 | 0x85]) && m[..2] == wire::SETUP;
        last = [m[0], m[1]];
        looks += u32::from(look);
        (look && looks % 2 == 1).then_some(DeviceError::Timeout)
    })
}

/// A cooler as the description has it, behind a mock that keeps what went out.
pub(super) struct Rigged {
    pub(super) mock: MockIo,
    pub(super) model: Vec<u8>,
    pub(super) status: Vec<u8>,
    /// The answer to the question for its setup: a mode and four values a slot.
    kept: Vec<u8>,
    /// It takes no setup.
    deaf: bool,
    /// The answer to another program's question, which comes ahead of the next one.
    foreign: Option<Vec<u8>>,
    pub(super) broken: Broken,
}

impl Rigged {
    fn take(&mut self, m: &[u8]) {
        for slot in 0..SLOTS {
            let at = 2 + slot * 8;
            self.kept[at..at + 5].copy_from_slice(&m[at..at + 5]);
        }
    }
}

impl HidIo for Rigged {
    fn write(&mut self, m: &[u8]) -> DeviceResult<usize> {
        if let Some(e) = (self.broken)(m) {
            return Err(e);
        }
        if let Some(theirs) = self.foreign.take() {
            self.mock.push_reply(theirs);
        }
        match m[..2] {
            [0x01, 0xB1] => self.mock.push_reply(self.model.clone()),
            [0xD0, 0x31] => self.mock.push_reply(self.status.clone()),
            [0xD0, 0x32] => self.mock.push_reply(self.kept.clone()),
            [0xD0, 0x40] if !self.deaf => self.take(m),
            _ => {}
        }
        self.mock.write(m)
    }
    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        self.mock.read_timeout(buf, timeout_ms)
    }
    fn send_feature_report(&mut self, r: &[u8]) -> DeviceResult<()> {
        match (self.broken)(r) {
            Some(e) => Err(e),
            None => self.mock.send_feature_report(r),
        }
    }
    fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        self.mock.get_feature_report(buf)
    }
}

type Rig = ReadOnly<Cooler<Rigged>>;

/// A cooler that gives a model number and starts with `block` in every slot.
fn rigged(number: u8, block: &str) -> Rigged {
    Rigged {
        mock: MockIo::new(),
        model: model(number),
        status: packet(STATUS, wire::LEN),
        kept: setup(0x32, [block; SLOTS]),
        deaf: false,
        foreign: None,
        broken: Box::new(|_| None),
    }
}

pub(super) fn cooler(io: Rigged, family: Family, timing: Timing) -> Cooler<Rigged> {
    Cooler::open(io, Guard::none(), test_info(DRIVER), timing, family, true).unwrap()
}

fn open_with(io: Rigged, family: Family, timing: Timing) -> Rig {
    let mut d = ReadOnly::new(cooler(io, family, timing));
    d.start().unwrap();
    d.source.io.mock.clear();
    d
}

/// An S360 whose slots run `block`.
fn s360(block: &str) -> Rig {
    open_with(rigged(0x30, block), Family::S360, FAST)
}

/// A K360.
fn k360() -> Rigged {
    rigged(0x31, POWER_ON)
}

/// One cooler of every family that may be set, with a model number it may give. (A D
/// cooler was one before the third check, 2026-12-24: now it is only read.)
const SETTABLE: [(Family, u8); 3] = [
    (Family::S360, 0x30),
    (Family::OtherSX, 0x41),
    (Family::K, 0x33),
];

/// All but the questions that went out since the last look.
fn sent(d: &mut Rig) -> Vec<Vec<u8>> {
    changes(&d.source.io.mock)
}

pub(super) fn changes(mock: &MockIo) -> Vec<Vec<u8>> {
    let asks = |m: &Vec<u8>| matches!(m[..2], [0x01, 0xB1] | [0xD0, 0x31 | 0x32]);
    let out = mock.writes().into_iter().filter(|m| !asks(m)).collect();
    mock.clear();
    out
}

/// Fan control's round: what it wants of the channels it runs, then the readings.
/// Whether every channel took its command.
fn tick(d: &mut Rig, wants: &[(&str, f32)]) -> bool {
    let mut ok = true;
    for (channel, duty) in wants {
        ok &= d.set_fan(channel, FanSet::Duty(*duty)).is_ok();
    }
    d.fan_readings();
    ok
}

/// Fan control lets go of these channels: when Candela stops, when one of MSI's
/// programs starts, and after a critical temperature while that runs.
fn leave(d: &mut Rig, channels: &[&str]) {
    assert!(left(d, channels).iter().all(|took| *took));
}

/// The same: which of the channels were let go of.
fn left(d: &mut Rig, channels: &[&str]) -> Vec<bool> {
    let mut one = |c: &&str| {
        d.set_fan(c, FanSet::Hardware).unwrap();
        d.set_fan(c, FanSet::Release).is_ok()
    };
    let took = channels.iter().map(&mut one).collect();
    d.fan_readings();
    took
}

/// Every setup fails to go out from now on; how many did.
pub(super) fn stalled(d: &mut Rig) -> Arc<Mutex<usize>> {
    let tries = Arc::new(Mutex::new(0));
    let counted = Arc::clone(&tries);
    d.source.io.broken = Box::new(move |m| {
        (m[..2] == [0xD0, 0x40]).then(|| {
            *counted.lock().unwrap() += 1;
            DeviceError::Io("stalled".into())
        })
    });
    tries
}

/// Mode and first duty of each slot, as the cooler has them.
fn has(d: &Rig) -> [[u8; 2]; SLOTS] {
    let of = |at: usize| [d.source.io.kept[at], d.source.io.kept[at + 1]];
    std::array::from_fn(|slot| of(2 + slot * 8))
}

/// The state after power-on, as it goes to everything at the stop; on a K360 with
/// the temperature of question 24 after it.
fn exit(family: Family) -> Vec<Vec<u8>> {
    let mut out = vec![
        setup(0x40, [POWER_ON; SLOTS]),
        setup(0x41, [POWER_ON; SLOTS]),
    ];
    if family == Family::K {
        out.push(fed());
    }
    out
}

/// What a K360 is fed after the state after power-on: 0 MHz, 100 °C.
fn fed() -> Vec<u8> {
    packet("D0 85 00 00 64 00", wire::LEN)
}

/// The liquid's temperature in the next status.
fn liquid(d: &mut Rig, degrees: u8) {
    d.source.io.status[14] = degrees;
    d.source.read().unwrap();
}

#[test]
fn the_questions_match_the_golden_packets() {
    let mut ask = vec![0xCC; wire::LEN];
    (ask[0], ask[1]) = (0x01, 0xB1);
    assert_eq!(wire::model_question().to_vec(), ask);
    assert_eq!(wire::question(wire::STATUS).to_vec(), packet("D0 31", 64));
    assert_eq!(wire::question(wire::SETUP).to_vec(), packet("D0 32", 64));
    assert_eq!(wire::feed().to_vec(), fed());
    let t = Timing::REAL;
    assert_eq!((t.halves.as_millis(), t.pace.as_secs()), (60, 1));
}

#[test]
fn a_status_is_read() {
    let status = || packet(STATUS, wire::LEN);
    let s = wire::status(&status()).unwrap();
    assert_eq!(s.rpm, [0, 0, 0, 1063, 1744].map(Some));
    // One group of radiator fans, which tells its duty on slot 0.
    assert_eq!(s.duty, [28, 28, 28, 20, 50]);
    assert_eq!((s.liquid, s.probes), (Some(34.0), [None, None]));
    let mut r = status();
    (r[15], r[16]) = (7, 29);
    let s = wire::status(&r).unwrap();
    assert_eq!((s.liquid, s.probes), (Some(34.7), [Some(29), None]));
    r[14] = 0;
    r[15] = 0;
    assert_eq!(wire::status(&r).unwrap().liquid, None);
    // Only what can't be true goes: 9,999 and 10,000 rpm, 45 % and 101 %.
    r[2..6].copy_from_slice(&[0x0F, 0x27, 0x10, 0x27]);
    (r[24], r[26]) = (45, 101);
    let s = wire::status(&r).unwrap();
    assert_eq!(s.rpm, [Some(9_999), None, Some(0), Some(1063), Some(1744)]);
    assert_eq!(s.duty, [28, 45, 100, 20, 50]);
    assert_eq!(wire::status(&packet("D0 32", 64)), None);
    assert_eq!(wire::status(&[0xD0, 0x31]), None);
}

/// Golden packets 1 and 2 of section 0, the same for every model.
#[test]
fn fixed_speeds_go_out_as_described_and_are_read_back() {
    for (family, number) in SETTABLE {
        let mut d = open_with(rigged(number, BALANCE), family, FAST);
        let wants = [("radiator", 50.0), ("cap", 40.0), ("pump", 60.0)];
        assert!(tick(&mut d, &wants));
        let want = vec![
            setup(0x40, [AT_50, AT_50, AT_50, AT_40, AT_60]),
            setup(0x41, [FLAT; SLOTS]),
        ];
        assert_eq!(sent(&mut d), want, "{family:?}");
        // It was taken: nothing goes out again, nor for one point.
        for duty in [60.0, 61.0] {
            assert!(tick(&mut d, &[("pump", duty)]));
            assert!(sent(&mut d).is_empty(), "{duty}");
        }
        assert!(tick(&mut d, &[("pump", 62.0)]));
        assert_eq!(sent(&mut d).len(), want.len());
    }
}

#[test]
fn a_channel_shows_the_readings_of_a_fan_that_turns() {
    let mut d = s360(BALANCE);
    assert!(tick(&mut d, &[("pump", 60.0)]));
    let r = d.fan_readings();
    assert_eq!(r[0], FanReading::new("radiator", Some(0), Some(28.0)));
    assert_eq!(r[2], FanReading::new("pump", Some(1744), Some(50.0)));
    // Nothing on the first header, fans on the two others.
    let mut io = rigged(0x31, BALANCE);
    (io.status[4], io.status[6], io.status[24]) = (200, 250, 45);
    let mut d = open_with(io, Family::OtherSX, FAST);
    let r = d.fan_readings();
    assert_eq!(r[0], FanReading::new("radiator", Some(200), Some(45.0)));
    let s = d.sensor_readings();
    assert_eq!(value(&s, "fan1"), Some(0.0));
    assert_eq!(value(&s, "fan2"), None, "shown with its channel");
    assert_eq!(value(&s, "fan3"), Some(250.0));
    assert_eq!(value(&s, "pump"), None);
    // The third stops: the channel shows it, though the second still turns.
    d.source.io.status[6] = 0;
    d.source.read().unwrap();
    let r = d.fan_readings();
    assert_eq!(r[0], FanReading::new("radiator", Some(0), Some(45.0)));
}

#[test]
fn nothing_below_a_floor_goes_out_and_no_number_is_full_speed() {
    let mut d = s360(POWER_ON);
    tick(&mut d, &[("pump", 20.0), ("cap", 0.0)]);
    let at_20 = "03 14 14 14 14 14 14 14";
    assert_eq!(
        sent(&mut d)[0],
        setup(0x40, [POWER_ON, POWER_ON, POWER_ON, at_20, AT_60])
    );
    tick(&mut d, &[("pump", 99.0)]);
    sent(&mut d);
    // Full speed goes out also for one point.
    tick(&mut d, &[("pump", f32::NAN)]);
    assert_eq!(
        sent(&mut d)[0],
        setup(0x40, [POWER_ON, POWER_ON, POWER_ON, at_20, FULL])
    );
}

/// A slot nobody chose that follows a fed temperature gets the duty it runs at,
/// but not less than its floor; one that doesn't keeps what it has.
#[test]
fn slots_nobody_chose_are_left_at_a_known_speed() {
    let mut d = s360(BALANCE);
    tick(&mut d, &[("cap", 40.0)]);
    // The status shows no duty for radiator slots 1 and 2: one group, slot 0's.
    let at_28 = "03 1C 1C 1C 1C 1C 1C 1C";
    assert_eq!(
        sent(&mut d)[0],
        setup(0x40, [at_28, at_28, at_28, AT_40, AT_60])
    );
    let of = |hex: &str, slot: usize, now| {
        let m = setup(0x32, [hex; SLOTS]);
        wire::blocks(&m).unwrap()[slot].keep(slot, now)
    };
    assert_eq!(
        of("03 28 28 64 64 00 00 00", 0, 33),
        Run::Fixed(33),
        "a real curve"
    );
    assert_eq!(
        of("03 46 46 46 46 00 00 00", PUMP, 33),
        Run::Fixed(70),
        "flat"
    );
    assert_eq!(of(&BALANCE.replace("01", "05"), PUMP, 33), Run::Fixed(60));
    assert_eq!(of(POWER_ON, PUMP, 33), Run::PowerOn);
    assert_eq!(of(FLAT, PUMP, 100), Run::Fixed(100), "no duty");
}

/// The cooler still has a setup from before a crash, and another program asks for its
/// temperatures at the same moment: that answer starts as the one with the duties.
#[test]
fn another_programs_answer_slows_nothing_down() {
    let zeros = || Some(setup(0x32, [FLAT; SLOTS]));
    let mut io = rigged(0x30, FULL);
    for slot in 0..SLOTS {
        io.status[22 + 2 * slot] = 100;
    }
    let mut d = open_with(io, Family::S360, FAST);
    d.source.io.foreign = zeros();
    tick(&mut d, &[("radiator", 100.0)]);
    assert_eq!(has(&d), [[3, 100]; SLOTS]);
    // Nor does it pass for a setup of that program's when Candela lets go.
    d.source.io.foreign = zeros();
    d.stop().unwrap();
    assert_eq!(has(&d), [[4, 0]; SLOTS]);
}

/// A header nobody uses may show anything.
#[test]
fn an_impossible_reading_hides_only_itself() {
    for (family, number) in SETTABLE {
        let mut io = rigged(number, BALANCE);
        io.status[6..8].fill(0xFF);
        io.status[10..12].fill(0xFF);
        io.status[30] = 120;
        let mut d = open_with(io, family, FAST);
        let r = d.fan_readings();
        assert_eq!(r[1], FanReading::new("cap", Some(1063), Some(20.0)));
        // Not 0 rpm, which would be a pump that stands still.
        assert_eq!(r[2], FanReading::new("pump", None, Some(100.0)));
        assert_eq!(value(&d.sensor_readings(), "fan3"), None);
        // As sensors, when it is only read.
        d.source.may = May::Read;
        let s = d.sensor_readings();
        assert_eq!(
            (value(&s, "pump"), value(&s, "pump_duty")),
            (None, Some(100.0))
        );
        assert_eq!(value(&s, "cap"), Some(1063.0));
    }
}

/// Golden packet 3 of section 0; on a K360 with the temperature of question 24.
#[test]
fn letting_go_gives_everything_the_state_after_power_on() {
    for (family, number) in SETTABLE {
        let exit = exit(family);
        let mut d = open_with(rigged(number, BALANCE), family, FAST);
        tick(&mut d, &[("pump", 80.0), ("cap", 40.0)]);
        sent(&mut d);
        // One of two: the other keeps running.
        d.set_fan("cap", FanSet::Release).unwrap();
        d.fan_readings();
        let now = sent(&mut d);
        assert_eq!(now[0][2 + 24], 4);
        assert_eq!(now[0][2 + 32..2 + 34], [3, 80]);
        // The last one, whatever exit speed came before it.
        d.set_fan("pump", FanSet::Duty(70.0)).unwrap();
        d.set_fan("pump", FanSet::Release).unwrap();
        assert_eq!(sent(&mut d), exit, "{family:?}");
        d.stop().unwrap();
        assert!(sent(&mut d).is_empty(), "only once");
        // Stopped while it still ran one.
        d.start().unwrap();
        tick(&mut d, &[("pump", 80.0)]);
        sent(&mut d);
        d.stop().unwrap();
        assert_eq!(sent(&mut d), exit, "{family:?}");
    }
}

/// When one of MSI's programs starts, the service lets go of the channels and is
/// silent from then on. A round without a word does the same by itself.
#[test]
fn a_cooler_left_to_msis_program_does_not_stay_slow() {
    for (family, number) in SETTABLE {
        for released in [true, false] {
            let mut d = open_with(rigged(number, BALANCE), family, FAST);
            assert!(tick(&mut d, &LOW));
            assert_eq!(has(&d), HAS_LOW);
            sent(&mut d);
            if released {
                leave(&mut d, &ALL);
            }
            for degrees in [34, 75, 75] {
                liquid(&mut d, degrees);
                d.fan_readings();
            }
            assert_eq!(sent(&mut d), exit(family), "{family:?}");
            assert_eq!(has(&d), [[4, 0]; SLOTS]);
            assert_eq!(d.warning(), None);
        }
    }
}

/// While MSI's program runs, the service has a word only on a critical temperature.
#[test]
fn a_short_critical_moment_leaves_nothing_at_a_fixed_speed() {
    for released in [true, false] {
        let mut d = s360(BALANCE);
        d.fan_readings();
        tick(&mut d, &[("pump", 100.0)]);
        assert_eq!(has(&d)[0], [3, 28], "the duty of that moment");
        if released {
            leave(&mut d, &["pump"]);
        }
        d.fan_readings();
        assert_eq!(has(&d), [[4, 0]; SLOTS]);
    }
}

/// MSI Center has set the cooler in the meantime: that isn't undone.
#[test]
fn another_programs_setup_stays_when_candela_lets_go() {
    let theirs = setup(0x40, [AT_50, AT_50, AT_50, AT_50, FULL]);
    let ways: [fn(&mut Rig); 3] = [
        |d| d.stop().unwrap(),
        |d| leave(d, &["pump"]),
        |d| drop(d.fan_readings()),
    ];
    for way in ways {
        let mut d = s360(BALANCE);
        tick(&mut d, &[("pump", 80.0)]);
        d.source.io.take(&theirs);
        sent(&mut d);
        way(&mut d);
        // Nor later.
        d.fan_readings();
        d.stop().unwrap();
        assert!(sent(&mut d).is_empty());
        assert_eq!(has(&d)[0], [3, 50]);
    }
    // Seen before Candela let go, but its speeds couldn't go out again.
    let mut d = s360(BALANCE);
    tick(&mut d, &[("pump", 80.0)]);
    d.source.io.take(&theirs);
    d.source.io.broken = no_answer(wire::STATUS, u32::MAX);
    d.source.timing.look = Duration::ZERO;
    sent(&mut d);
    tick(&mut d, &[("pump", 80.0)]);
    d.stop().unwrap();
    assert!(sent(&mut d).is_empty());
    // The last setup was never seen to be there: Candela's is what looks like it.
    for (block, ours) in [(BALANCE, false), (CURVE, false), (AT_60, true)] {
        let mut d = s360(BALANCE);
        d.source.io.broken = no_answer(wire::SETUP, u32::MAX);
        tick(&mut d, &[("pump", 100.0)]);
        d.source.io.broken = Box::new(|_| None);
        d.source.io.take(&setup(0x40, [block; SLOTS]));
        sent(&mut d);
        d.stop().unwrap();
        assert_eq!(!sent(&mut d).is_empty(), ours, "{block}");
    }
}

/// It gets the state after power-on all the same; whether that is there is looked at
/// again now and then.
#[test]
fn a_cooler_that_cannot_be_read_is_let_go_of_without_writing_in_every_round() {
    let mut d = s360(BALANCE);
    tick(&mut d, &LOW);
    sent(&mut d);
    d.source.io.broken = no_answer(wire::SETUP, u32::MAX);
    for _ in 0..20 {
        d.fan_readings();
    }
    assert_eq!(sent(&mut d), [exit(Family::S360), exit(Family::S360)].concat());
    assert_eq!(has(&d), [[4, 0]; SLOTS]);
    d.source.timing.rest = Duration::ZERO;
    d.fan_readings();
    assert_eq!(sent(&mut d).len(), 4);
    d.source.io.broken = Box::new(|_| None);
    for _ in 0..3 {
        d.fan_readings();
    }
    assert_eq!(sent(&mut d), exit(Family::S360));
}

/// The cooler dropped out while Candela ran it, so its exit settings never got through:
/// the service sends them to the next instance, which has set nothing itself.
#[test]
fn an_exit_setting_from_before_the_opening_is_made_up_for() {
    for (family, number) in SETTABLE {
        let exit = exit(family);
        let next = || {
            let mut before = open_with(rigged(number, BALANCE), family, FAST);
            tick(&mut before, &LOW);
            let next = open_with(before.source.io, family, FAST);
            assert_eq!(has(&next), HAS_LOW);
            next
        };
        let mut d = next();
        for _ in 0..3 {
            leave(&mut d, &ALL);
        }
        d.stop().unwrap();
        assert_eq!(sent(&mut d), exit, "once: {family:?}");
        assert_eq!(has(&d), [[4, 0]; SLOTS]);
        // MSI Center has set it since.
        let mut d = next();
        d.source.io.take(&setup(0x40, [CURVE; SLOTS]));
        for _ in 0..3 {
            leave(&mut d, &ALL);
        }
        d.stop().unwrap();
        assert!(sent(&mut d).is_empty(), "{family:?}");
        // It can't be read: given back all the same, and once more when it can.
        let mut d = next();
        d.source.io.broken = no_answer(wire::SETUP, u32::MAX);
        assert_eq!(left(&mut d, &ALL), [false; 3]);
        assert_eq!(sent(&mut d), vec![exit.clone(); 2].concat());
        assert_eq!(has(&d), [[4, 0]; SLOTS]);
        d.source.io.broken = Box::new(|_| None);
        leave(&mut d, &ALL);
        assert_eq!(sent(&mut d), exit);
        // The pump is managed again, whichever comes first; that doesn't wait either.
        for pump_first in [false, true] {
            let mut d = next();
            d.source.timing.pace = Duration::from_secs(60);
            if pump_first {
                d.set_fan("pump", FanSet::Duty(80.0)).unwrap();
            }
            for set in [FanSet::Hardware, FanSet::Release] {
                d.set_fan("radiator", set).unwrap();
            }
            tick(&mut d, &[("pump", 80.0)]);
            assert_eq!(has(&d)[..3], [[4, 0]; 3], "{family:?} {pump_first}");
            assert_eq!(has(&d)[PUMP], [3, 80]);
        }
    }
}

/// What the emergency service does with a cooler it opened afresh (never started)
/// after Candela left it at low speeds: every channel handed back, the readings, the
/// releases. The state after power-on goes out (and is checked) with the readings, and
/// once more with the last release; nothing else.
#[test]
fn the_emergency_service_hands_everything_back_with_one_set() {
    for (family, number) in SETTABLE {
        let mut before = open_with(rigged(number, BALANCE), family, FAST);
        tick(&mut before, &LOW);
        let mut d = ReadOnly::new(cooler(before.source.io, family, FAST));
        assert_eq!(has(&d), HAS_LOW);
        assert!(d.fan_channels().iter().all(|c| c.rescued_by == candela_core::RescueBy::OneSet));
        d.source.io.mock.clear();
        let sets: Vec<(String, FanSet)> = ALL.iter().map(|c| (c.to_string(), FanSet::Hardware)).collect();
        let done = d.rescue_fans(&sets);
        assert!(done.iter().all(|(_, r)| r.is_ok()), "{family:?}: {done:?}");
        assert_eq!(sent(&mut d), vec![exit(family); 2].concat(), "{family:?}");
        assert_eq!(has(&d), [[4, 0]; SLOTS]);
    }
}

/// The question for its model got no answer when it was opened: what the service has to
/// make up for doesn't wait until it is asked again.
#[test]
fn a_cooler_without_a_model_is_asked_again_for_an_exit_setting() {
    let io = |lost| {
        let mut io = rigged(0x30, AT_60);
        io.broken = no_answer(MODEL_QUESTION, lost);
        io
    };
    let mut d = open_with(io(2), Family::S360, FAST);
    assert!(d.fan_channels().is_empty());
    leave(&mut d, &ALL);
    assert_eq!(sent(&mut d), exit(Family::S360));
    // Still none, which one look a round finds out.
    let mut d = open_with(io(2 + 2), Family::S360, FAST);
    for (set, c) in [FanSet::Hardware, FanSet::Release].into_iter().zip(ALL) {
        let said = d.set_fan(c, set);
        assert!(matches!(said, Err(DeviceError::Unsupported(_))));
    }
    d.fan_readings();
    assert!(sent(&mut d).is_empty());
    leave(&mut d, &ALL);
    assert_eq!(sent(&mut d), exit(Family::S360));
}

/// The service then repeats the exit settings of all its channels. One of them tries for
/// all: fan control waits only so long for a round, and all fans wait with it.
#[test]
fn a_hand_back_that_failed_is_tried_once_a_round_until_it_gets_through() {
    for (family, number) in SETTABLE {
        let mut d = open_with(rigged(number, BALANCE), family, FAST);
        tick(&mut d, &LOW);
        sent(&mut d);
        let tries = stalled(&mut d);
        assert_eq!(left(&mut d, &ALL), [true, true, false]);
        for _ in 0..3 {
            assert_eq!(left(&mut d, &ALL), [false; 3]);
        }
        assert_eq!(*tries.lock().unwrap(), 4 * 2, "two tries a round");
        assert_eq!(has(&d), HAS_LOW);
        d.source.io.broken = Box::new(|_| None);
        sent(&mut d);
        leave(&mut d, &ALL);
        assert_eq!(sent(&mut d), exit(family), "{family:?}");
    }
}

/// A game's rule pauses it: `stop` comes right after the exit settings, and all of them
/// again each second while they fail.
#[test]
fn a_paused_cooler_takes_its_exit_settings_later_and_does_nothing_else() {
    let pause = |d: &mut Rig| {
        for set in [FanSet::Hardware, FanSet::Release] {
            for c in ALL {
                let _ = d.set_fan(c, set);
            }
        }
        d.stop()
    };
    for (family, number) in SETTABLE {
        let mut d = open_with(rigged(number, BALANCE), family, FAST);
        tick(&mut d, &LOW);
        let tries = stalled(&mut d);
        for round in 1..=3 {
            assert!(pause(&mut d).is_err());
            assert_eq!(
                *tries.lock().unwrap(),
                round * 4,
                "by the release and the stop"
            );
        }
        d.source.io.broken = Box::new(|_| None);
        d.source.io.mock.clear();
        pause(&mut d).unwrap();
        let all = d.source.io.mock.writes();
        assert!(all.iter().all(|m| m[..2] != wire::STATUS), "no reading");
        assert_eq!(sent(&mut d), exit(family), "{family:?}");
        // Got through: not even a question from now on.
        pause(&mut d).unwrap();
        assert!(d.source.io.mock.writes().is_empty());
        assert!(d.sensor_readings().is_empty());
        // Back on, it waits for a word from fan control.
        d.start().unwrap();
        d.fan_readings();
        assert!(sent(&mut d).is_empty());
    }
}

/// Not even with hot liquid or without a temperature, or when its speeds look like
/// Candela's.
#[test]
fn a_cooler_nobody_runs_is_never_set() {
    let now = Timing {
        lost: Duration::ZERO,
        ..FAST
    };
    for ((family, number), block) in SETTABLE.into_iter().zip([BALANCE, AT_60, AT_60]) {
        let mut d = open_with(rigged(number, block), family, now);
        liquid(&mut d, 70);
        d.tell_temperatures(Some(50.0), None);
        d.tell_temperatures(None, None);
        d.keepalive().unwrap();
        d.fan_readings();
        for c in ALL {
            d.set_fan(c, FanSet::Release).unwrap();
        }
        d.fan_readings();
        d.stop().unwrap();
        d.start().unwrap();
        assert!(sent(&mut d).is_empty(), "{family:?}");
        assert_eq!(d.warning(), None);
    }
}

#[test]
fn after_a_sleep_the_whole_setup_goes_out_again() {
    let mut d = s360(BALANCE);
    tick(&mut d, &[("pump", 80.0)]);
    d.stop().unwrap();
    d.start().unwrap();
    sent(&mut d);
    tick(&mut d, &[("pump", 80.0)]);
    assert_eq!(sent(&mut d).len(), 2);
}

/// What the cooler didn't take before it doesn't make it wait after it.
#[test]
fn a_sleep_ends_the_rest_after_failed_setups() {
    let mut d = s360(POWER_ON);
    stalled(&mut d);
    for _ in 0..TRIES {
        tick(&mut d, &[("pump", 80.0)]);
    }
    assert!(d.warning().is_some() && d.stop().is_err());
    d.source.io.broken = Box::new(|_| None);
    d.start().unwrap();
    tick(&mut d, &[("pump", 80.0)]);
    assert_eq!(has(&d)[PUMP], [3, 80]);
}

/// A killed Candela may have left the cooler slow, and only an open one gets faster.
#[test]
fn one_lost_answer_does_not_keep_it_from_being_opened() {
    for (family, number) in SETTABLE {
        let open = |lost| {
            let mut io = rigged(number, AT_20);
            io.broken = no_answer(wire::STATUS, lost);
            Cooler::open(io, Guard::none(), test_info(DRIVER), FAST, family, true)
        };
        assert!(open(1).is_ok(), "{family:?}");
        assert!(matches!(open(2), Err(DeviceError::Timeout)), "{family:?}");
    }
}

/// Another program keeps the lock: its questions wait for it, a setup doesn't.
#[test]
fn a_setup_goes_out_without_the_lock() {
    use crate::corsair_guard::TAKEN;
    for (family, number) in SETTABLE {
        let mut d = open_with(rigged(number, AT_20), family, FAST);
        TAKEN.set(true);
        tick(&mut d, &[("pump", 100.0)]);
        TAKEN.set(false);
        assert_eq!(has(&d)[PUMP], [3, 100], "{family:?}");
    }
}

#[test]
fn setups_are_a_second_apart() {
    let slow = Timing {
        pace: Duration::from_secs(60),
        ..FAST
    };
    let io = rigged(0x30, BALANCE);
    let mut d = open_with(io, Family::S360, slow);
    for duty in [70.0, 80.0, 100.0] {
        tick(&mut d, &[("pump", duty)]);
    }
    assert_eq!(sent(&mut d).len(), 2);
    // Letting go doesn't wait.
    d.set_fan("pump", FanSet::Release).unwrap();
    assert_eq!(sent(&mut d).len(), 2);
}

/// Each setup it doesn't take is followed by the state after power-on.
#[test]
fn a_cooler_that_takes_nothing_is_reported_and_not_written_to_without_end() {
    let mut io = rigged(0x30, BALANCE);
    io.deaf = true;
    let mut d = open_with(io, Family::S360, FAST);
    let errors = (0..10).filter(|_| !tick(&mut d, &[("pump", 80.0)])).count();
    let out = sent(&mut d);
    assert_eq!((out.len(), errors), (12, 3));
    for round in out.chunks(4) {
        assert_eq!(round[0][2 + 32..2 + 34], [3, 80]);
        assert_eq!(round[2..], exit(Family::S360));
    }
    assert!(d.warning().is_some());
    // Full speed is tried all the same.
    tick(&mut d, &[("pump", 100.0)]);
    assert_eq!(sent(&mut d).len(), 4);
    // Let go of: it has nothing of Candela's, and nothing is wrong any more.
    d.fan_readings();
    assert!(sent(&mut d).is_empty());
    assert_eq!(d.warning(), None);
}

/// It takes a setup, but the answer that shows it is lost, again and again: what goes
/// out then is never slower than what was wanted.
#[test]
fn a_setup_that_failed_leaves_nothing_slower_than_it_was_asked_to_run() {
    for (family, number) in SETTABLE {
        for (channel, duty, safe) in [
            ("radiator", 92.0, FULL),
            ("radiator", 61.0, FULL),
            ("radiator", 60.0, POWER_ON),
            ("cap", 51.0, FULL),
            ("cap", 50.0, POWER_ON),
            ("pump", 99.0, POWER_ON),
        ] {
            let mut d = open_with(rigged(number, POWER_ON), family, FAST);
            d.source.io.broken = unseen();
            for _ in 0..6 {
                tick(&mut d, &[(channel, duty)]);
            }
            let out = sent(&mut d);
            // The wish, and what makes up for it: on a K360 the state after power-on has
            // its temperature after it.
            let made_up = if safe == POWER_ON { exit(family).len() } else { 2 };
            let round = 2 + made_up;
            assert_eq!(out.len(), 3 * round, "{family:?} {channel} {duty}");
            for both in out.chunks(round) {
                assert!(both[0][2..].contains(&(duty as u8)), "the wish");
                assert_eq!(both[2], setup(0x40, [safe; SLOTS]));
            }
            // So it runs until the next try.
            assert!(d.warning().is_some());
            assert!(has(&d).iter().all(|b| b[..] == packet(safe, 8)[..2]));
        }
    }
}

/// Whichever of a setup's messages fails: the pump gets its full speed, never less,
/// and the wish goes out again with the next round.
#[test]
fn a_failed_write_leaves_the_pump_at_full_speed() {
    for (family, number) in SETTABLE {
        // A setup of fixed duties has two parts on every cooler that may be set now.
        let parts = 2;
        for part in 0..parts {
            let mut d = open_with(rigged(number, POWER_ON), family, FAST);
            tick(&mut d, &[("pump", 90.0)]);
            sent(&mut d);
            // The n-th message from now that isn't a question fails, once.
            let mut left = part;
            d.source.io.broken = Box::new(move |m| {
                if !matches!(m[..2], [0xD0, 0x40 | 0x41 | 0x85]) {
                    return None;
                }
                left -= 1;
                (left == -1).then(|| DeviceError::Io("stalled".into()))
            });
            assert!(tick(&mut d, &[("pump", 60.0)]));
            let out = sent(&mut d);
            let went = part as usize;
            assert_eq!(out[went..], exit(family), "{family:?} {part}");
            assert_eq!(d.source.io.kept[2 + 32], 4, "the pump's mode");
            // Fan control hears of it, and the next setup is a whole one.
            assert!(!tick(&mut d, &[("pump", 60.0)]));
            let out = sent(&mut d);
            assert_eq!(out.len(), parts as usize);
            assert_eq!(out[0][2 + 32..2 + 34], [3, 60]);
            assert!(tick(&mut d, &[("pump", 60.0)]));
            assert_eq!(d.warning(), None);
        }
    }
}

#[test]
fn an_unplugged_cooler_is_given_back() {
    let mut d = s360(BALANCE);
    tick(&mut d, &[("pump", 80.0)]);
    d.source.io.broken = Box::new(|_| Some(DeviceError::Disconnected));
    tick(&mut d, &[("pump", 90.0)]);
    let gone = d.set_fan("pump", FanSet::Duty(90.0));
    assert!(matches!(gone, Err(DeviceError::Disconnected)));
    assert!(d.stop().is_err());
}

/// Every number a cooler can give, and what may be set then. Since the third check
/// (2026-12-24) a D cooler is only read under every id, and so is a K240.
#[test]
fn only_a_cooler_that_says_which_model_it_is_has_fan_channels() {
    let names = |family: Family, numbers: std::ops::RangeInclusive<u8>| {
        numbers.map(|n| family.name(n).unwrap()).collect::<Vec<_>>()
    };
    let (k240, k360) = ("MPG Coreliquid K240", "MPG Coreliquid K360");
    assert_eq!(names(Family::K, 0x30..=0x33), [k240, k360, k240, k360]);
    for (family, sets, named) in [
        (Family::S360, &[0x30][..], &[][..]),
        (Family::OtherSX, &(0..=0xFF).collect::<Vec<u8>>()[..], &[]),
        (Family::K, &[0x31, 0x33], &[0x30, 0x31, 0x32, 0x33]),
        (Family::ReadOnly, &[], &[]),
    ] {
        for number in 0..=0xFF {
            let c = cooler(rigged(number, BALANCE), family, FAST);
            assert_eq!(
                c.settable(),
                sets.contains(&number),
                "{family:?} {number:02X}"
            );
            assert_eq!(
                c.may == May::SetAndFeed,
                family == Family::K && c.settable()
            );
            assert_eq!(c.info.name.contains("Coreliquid"), named.contains(&number));
        }
    }
    for (pid, family) in [
        (0x6A05, Family::S360),
        (0x6A04, Family::OtherSX),
        (0x6A10, Family::OtherSX),
        (0x6A11, Family::OtherSX),
        (0xEDFC, Family::ReadOnly),
        (0xB130, Family::K),
        (0x6A15, Family::ReadOnly),
        (0x6A16, Family::ReadOnly),
    ] {
        assert_eq!(Family::of(pid), family, "{pid:04X}");
        assert_eq!(not_driven(pid), None);
        assert!(SUPPORTED.iter().any(|e| (e.vid, e.pid) == (VID, Some(pid))));
    }
    // Named when it is found, but never opened.
    assert!(not_driven(0x3474).is_some());
    assert!(SUPPORTED.iter().any(|e| e.pid == Some(0x3474)));
    assert_eq!(SUPPORTED.len(), 9);

    let d = s360(BALANCE);
    let channels = d.fan_channels();
    assert_eq!(channels.len(), 3);
    assert!(channels.iter().all(|c| c.only_hands_back));
    let pump = &channels[2];
    assert_eq!((pump.kind, pump.lowest_duty()), (FanKind::Pump, 60.0));
}

/// Another number, an answer that isn't filled up as it should be, none at all, an
/// id that is only read (a D cooler's among them: since the third check its speeds
/// are never set and it gets no temperature), no report for the question.
#[test]
fn a_cooler_that_says_nothing_or_something_else_is_only_read() {
    let mut loose = model(0x30);
    loose[63] = 0;
    for (family, answer, asked) in [
        (Family::S360, model(0x31), true),
        (Family::S360, packet("01 5A 30", 64), true),
        (Family::OtherSX, loose, true),
        (Family::S360, model(0x30)[..63].to_vec(), true),
        (Family::S360, packet("00", 64), true),
        (Family::ReadOnly, model(0x35), true),
        (Family::ReadOnly, model(0x35), false),
    ] {
        let mut io = rigged(0, POWER_ON);
        io.model = answer;
        let c = Cooler::open(io, Guard::none(), test_info(DRIVER), FAST, family, asked).unwrap();
        let mut d = ReadOnly::new(c);
        d.start().unwrap();
        let questions = d.source.io.mock.writes();
        assert_eq!(
            questions.contains(&wire::model_question().to_vec()),
            asked && family != Family::ReadOnly
        );
        assert!(d.fan_channels().is_empty() && d.fan_readings().is_empty());
        assert!(d.set_fan("pump", FanSet::Duty(100.0)).is_err());
        assert!(d.source.put(&[Run::PowerOn; SLOTS]).is_err());
        d.stop().unwrap_err();
        assert!(sent(&mut d).is_empty(), "{family:?}");
        d.start().unwrap();
        let s = d.sensor_readings();
        assert_eq!(value(&s, "liquid"), Some(34.0));
        assert_eq!(value(&s, "pump"), Some(1744.0));
        assert_eq!(value(&s, "pump_duty"), Some(50.0));
        assert_eq!(value(&s, "cap"), Some(1063.0));
        assert_eq!(value(&s, "fan1_duty"), Some(28.0));
        assert_eq!(value(&s, "fan2"), None);
    }
}

/// How often it was asked for its model since the last look.
fn asked(d: &Rig) -> usize {
    let mock = &d.source.io.mock;
    let writes = mock.writes();
    mock.clear();
    writes.iter().filter(|m| m[..2] == MODEL_QUESTION).count()
}

/// A monitoring program held the lock when it was opened, after a crash that left it at
/// low speeds: it gets the speeds by itself once it answers.
#[test]
fn a_cooler_that_says_its_model_later_can_be_set_from_then_on() {
    let lost = |n| {
        let mut io = rigged(0x30, AT_20);
        io.broken = no_answer(MODEL_QUESTION, n);
        open_with(io, Family::S360, FAST)
    };
    assert_eq!(lost(1).fan_channels().len(), 3, "one lost answer is none");
    let mut d = lost(4);
    for round in 0..2 {
        assert!(d.fan_channels().is_empty() && d.fan_readings().is_empty());
        assert!(d.capabilities().notes[0].contains("until"));
        // Not in every round, but now and then.
        d.source.read().unwrap();
        assert_eq!(asked(&d), 0, "{round}");
        d.source.unnamed = Instant::now().checked_sub(FAST.rest);
        d.source.read().unwrap();
    }
    assert_eq!(d.fan_channels().len(), 3);
    assert_eq!(d.capabilities().notes.len(), 3);
    liquid(&mut d, 75);
    tick(&mut d, &[("pump", 60.0)]);
    assert_eq!(has(&d), [[3, 100]; SLOTS]);
    asked(&d);
    d.source.timing.rest = Duration::ZERO;
    d.source.read().unwrap();
    assert_eq!(asked(&d), 0, "it is known");
}

#[test]
fn an_answer_that_does_not_fit_is_the_last_word() {
    let mut loose = model(0x30);
    loose[63] = 0;
    for answer in [model(0x31), loose] {
        let mut io = rigged(0, BALANCE);
        io.model = answer;
        let soon = Timing {
            rest: Duration::ZERO,
            ..FAST
        };
        let mut d = open_with(io, Family::S360, soon);
        for _ in 0..3 {
            d.source.read().unwrap();
        }
        assert_eq!(asked(&d), 0);
        assert!(d.fan_channels().is_empty());
        assert!(!d.capabilities().notes[0].contains("until"));
    }
    // Unless it was the one to another program's question for the firmware.
    let mut io = rigged(0x30, BALANCE);
    io.foreign = Some(model(0x12));
    assert!(cooler(io, Family::S360, FAST).settable());
}

#[test]
fn a_k_cooler_shows_no_liquid_temperature() {
    let now = Timing {
        lost: Duration::ZERO,
        ..FAST
    };
    let mut d = open_with(k360(), Family::K, now);
    let s = d.sensor_readings();
    assert_eq!(value(&s, "liquid"), None);
    // Neither that nor whatever stands there takes anything to full speed.
    liquid(&mut d, 70);
    tick(&mut d, &[("pump", 60.0)]);
    let out = sent(&mut d);
    assert_eq!(
        out[0],
        setup(0x40, [POWER_ON, POWER_ON, POWER_ON, POWER_ON, AT_60])
    );
}

/// Third check, question 24: a K360 gets one temperature after the state after
/// power-on, as the public driver sends it after a change of mode; after fixed duties,
/// and on the other coolers, none.
#[test]
fn a_k360_is_fed_once_after_the_state_after_power_on_and_never_else() {
    let mut d = open_with(k360(), Family::K, FAST);
    tick(&mut d, &[("pump", 60.0)]);
    assert_eq!(
        sent(&mut d),
        [
            setup(0x40, [POWER_ON, POWER_ON, POWER_ON, POWER_ON, AT_60]),
            setup(0x41, [POWER_ON, POWER_ON, POWER_ON, POWER_ON, FLAT]),
        ]
    );
    tick(&mut d, &[("pump", 100.0), ("radiator", 100.0), ("cap", 100.0)]);
    assert_eq!(sent(&mut d).len(), 2);
    d.stop().unwrap();
    let power_on = [POWER_ON; SLOTS];
    assert_eq!(
        sent(&mut d),
        [setup(0x40, power_on), setup(0x41, power_on), fed()]
    );
    for (family, number) in [(Family::S360, 0x30), (Family::OtherSX, 0x41)] {
        let mut d = open_with(rigged(number, BALANCE), family, FAST);
        tick(&mut d, &[("pump", 60.0)]);
        d.stop().unwrap();
        let out = sent(&mut d);
        assert!(out.iter().all(|m| m[..2] != [0xD0, 0x85]), "{family:?}");
        assert_eq!(out[2..], exit(family));
    }
}

/// Third check, question 21: no public driver names the K240. It is named from its
/// answer, and only read.
#[test]
fn a_k240_is_named_and_only_read() {
    for number in [0x30, 0x32] {
        let mut d = open_with(rigged(number, POWER_ON), Family::K, FAST);
        assert_eq!(d.info().name, "MSI MPG Coreliquid K240");
        assert!(d.capabilities().notes[0].contains("only reads"));
        assert_eq!(value(&d.sensor_readings(), "pump"), Some(1744.0));
        assert!(d.fan_channels().is_empty() && d.fan_readings().is_empty());
        assert!(d.set_fan("pump", FanSet::Duty(100.0)).is_err());
        assert!(d.source.put(&[Run::PowerOn; SLOTS]).is_err());
        let _ = d.stop();
        assert!(sent(&mut d).is_empty(), "{number:02X}");
    }
}

/// Third check, question 21: the D360 and D240 are only read under every id they are
/// opened with: no speed, no temperature, not even the model question. (`3474` isn't
/// opened at all.)
#[test]
fn a_d_cooler_gets_no_speed_and_no_temperature() {
    for pid in [0xEDFC, 0x6A15, 0x6A16] {
        let mut d = open_with(rigged(0x35, BALANCE), Family::of(pid), FAST);
        for _ in 0..3 {
            tick(&mut d, &[("pump", 100.0), ("radiator", 100.0)]);
            liquid(&mut d, 70);
        }
        for c in ALL {
            let _ = d.set_fan(c, FanSet::Hardware);
        }
        d.stop().unwrap();
        let out = d.source.io.mock.writes();
        assert!(!out.is_empty());
        let status = wire::question(wire::STATUS).to_vec();
        assert!(out.iter().all(|m| *m == status), "{pid:04X}");
    }
}

/// Third check, question 28: the K360's ring is off. Its report is neither asked for
/// nor sent, and the cooler has no lighting.
#[test]
fn the_ring_of_a_k360_is_left_alone() {
    let io = k360();
    let mut ring = vec![0; 185];
    ring[0] = 0x52;
    io.mock.push_feature_reply(ring);
    let mut d = open_with(io, Family::K, FAST);
    assert!(d.zones().is_empty());
    assert!(d.write_frame(&[candela_core::Rgb::new(0, 0, 255)]).is_err());
    tick(&mut d, &[("pump", 60.0)]);
    d.stop().unwrap();
    assert!(d.source.io.mock.features().is_empty());
    assert_eq!(d.source.io.mock.feature_replies.lock().unwrap().len(), 1);
}

/// 60 °C liquid until it is below 57 °C, whatever fan control wants.
#[test]
fn hot_liquid_takes_everything_to_full_speed() {
    let mut d = s360(BALANCE);
    let wants = [("pump", 60.0)];
    tick(&mut d, &wants);
    sent(&mut d);
    liquid(&mut d, 59);
    tick(&mut d, &wants);
    assert!(sent(&mut d).is_empty());
    liquid(&mut d, 60);
    tick(&mut d, &wants);
    assert_eq!(sent(&mut d)[0], setup(0x40, [FULL; SLOTS]));
    assert!(d.warning().is_some());
    assert_eq!(d.warning_weight(), Weight::Danger);
    liquid(&mut d, 57);
    tick(&mut d, &wants);
    assert!(sent(&mut d).is_empty());
    liquid(&mut d, 56);
    tick(&mut d, &wants);
    let at_28 = "03 1C 1C 1C 1C 1C 1C 1C";
    let at_20 = "03 14 14 14 14 14 14 14";
    assert_eq!(
        sent(&mut d)[0],
        setup(0x40, [at_28, at_28, at_28, at_20, AT_60])
    );
    assert_eq!(d.warning(), None);
}

/// Everything else does.
#[test]
fn full_speed_waits_for_no_answer() {
    // What the slots nobody chose do isn't known: with hot liquid all the same.
    let mut d = s360(BALANCE);
    liquid(&mut d, 60);
    d.source.io.broken = no_answer(wire::SETUP, 1);
    tick(&mut d, &[("pump", 60.0)]);
    assert_eq!(sent(&mut d)[0], setup(0x40, [FULL; SLOTS]));
    // And with a channel that is told so.
    let mut d = s360(BALANCE);
    d.source.io.broken = no_answer(wire::SETUP, 1);
    tick(&mut d, &[("pump", 90.0)]);
    assert!(sent(&mut d).is_empty());
    d.source.io.broken = no_answer(wire::SETUP, 1);
    tick(&mut d, &[("pump", 100.0)]);
    assert_eq!(
        sent(&mut d)[0],
        setup(0x40, [POWER_ON, POWER_ON, POWER_ON, POWER_ON, FULL])
    );
}

/// The setup went out, only the answer that shows it is missing.
#[test]
fn a_lost_answer_takes_no_full_speed_back() {
    for (family, number) in SETTABLE {
        let mut d = open_with(rigged(number, POWER_ON), family, FAST);
        let wants = [("pump", 100.0), ("cap", 40.0)];
        // The first question after a setup fails.
        let mut last = [0; 2];
        let mut lost = false;
        d.source.io.broken = Box::new(move |m| {
            let after = matches!(last, [0xD0, 0x41 | 0x85]) && m[..2] == wire::SETUP;
            last = [m[0], m[1]];
            (after && !std::mem::replace(&mut lost, true)).then_some(DeviceError::Timeout)
        });
        tick(&mut d, &wants);
        let out = sent(&mut d);
        let [first, second] = [0, out.len() / 2].map(|at| out[at].clone());
        let of = |cap| setup(0x40, [POWER_ON, POWER_ON, POWER_ON, cap, FULL]);
        assert_eq!((first, second), (of(AT_40), of(POWER_ON)), "{family:?}");
        // The rest follows with the next round.
        assert!(!tick(&mut d, &wants), "it is told");
        assert_eq!(sent(&mut d)[0], of(AT_40));
        assert!(tick(&mut d, &wants));
        assert!(sent(&mut d).is_empty());
    }
}

#[test]
fn a_liquid_temperature_that_is_gone_takes_everything_to_full_speed() {
    let now = Timing {
        lost: Duration::ZERO,
        ..FAST
    };
    let mut d = s360(BALANCE);
    liquid(&mut d, 0);
    tick(&mut d, &[("pump", 60.0)]);
    assert_eq!(sent(&mut d)[0][2 + 32..2 + 34], [3, 60], "not at once");
    d.source.timing = now;
    tick(&mut d, &[("pump", 60.0)]);
    assert_eq!(sent(&mut d)[0], setup(0x40, [FULL; SLOTS]));
    assert!(d.warning().is_some());
    // One that never came is no better: a cooler that is opened afresh, say.
    let mut io = rigged(0x30, POWER_ON);
    io.status[14] = 0;
    let mut d = open_with(io, Family::S360, FAST);
    tick(&mut d, &[("pump", 60.0)]);
    assert_eq!(has(&d)[PUMP], [3, 60], "not at once");
    d.source.timing = now;
    tick(&mut d, &[("pump", 60.0)]);
    assert_eq!(has(&d), [[3, 100]; SLOTS]);
    assert!(d.warning().is_some());
}

/// Fan control tells no temperature while one is critical or lost, and says itself
/// what its channels get then; the slots nobody chose run at full speed.
#[test]
fn without_a_temperature_the_slots_nobody_chose_run_at_full_speed() {
    let now = Timing {
        lost: Duration::ZERO,
        ..FAST
    };
    let of = |told: &[(Option<f32>, Option<f32>)]| {
        let mut d = s360(POWER_ON);
        for (cpu, gpu) in told {
            d.tell_temperatures(*cpu, *gpu);
        }
        tick(&mut d, &[("pump", 60.0)]);
        // The liquid's is there all the time.
        d.source.liquid_at = None;
        d.source.timing = now;
        tick(&mut d, &[("pump", 60.0)]);
        let out = sent(&mut d);
        assert_eq!(out[0][2 + 32..2 + 34], [3, 60]);
        out.get(2).cloned()
    };
    let raised = Some(setup(0x40, [FULL, FULL, FULL, FULL, AT_60]));
    // Known once, and not for a while.
    assert_eq!(of(&[(Some(50.0), Some(40.0)), (None, None)]), raised);
    assert_eq!(of(&[(None, Some(40.0)), (None, None)]), raised);
    assert_eq!(of(&[(Some(50.0), None), (None, Some(40.0))]), raised);
    // Never known.
    assert_eq!(of(&[(None, None)]), None);
    assert_eq!(of(&[]), None);
}

/// Section 3: 10 ms after a message without an answer; section 0: 60 ms within a
/// setup. On a K360 the stop's temperature comes 10 ms after its setup.
#[test]
fn every_message_without_an_answer_is_followed_by_its_pause() {
    for (family, number, order) in [
        (Family::S360, 0x30, &[0x40, 0x41, 0x32][..]),
        (Family::K, 0x31, &[0x40, 0x41, 0x85, 0x32]),
    ] {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut io = rigged(number, POWER_ON);
        let at = Arc::clone(&log);
        io.broken = Box::new(move |m| {
            at.lock().unwrap().push((m[1], Instant::now()));
            None
        });
        let mut d = open_with(io, family, Timing::REAL);
        tick(&mut d, &[("pump", 60.0)]);
        if family == Family::K {
            log.lock().unwrap().clear();
            d.stop().unwrap();
        }
        let log = log.lock().unwrap();
        let (from, _) = (0..).zip(&*log).find(|(_, m)| m.0 == 0x40).unwrap();
        let out = &log[from..];
        assert_eq!(out.iter().map(|m| m.0).collect::<Vec<_>>(), order);
        for pair in out.windows(2) {
            let least = match (pair[0].0, pair[1].0) {
                (0x40, _) => 60,
                _ => 10,
            };
            let pause = pair[1].1 - pair[0].1;
            assert!(
                pause >= Duration::from_millis(least),
                "{pause:?} of {least} ms"
            );
        }
    }
}

#[test]
fn nothing_else_can_go_out() {
    let [_, power_on] = wire::setup(&[Run::PowerOn; SLOTS]);
    let [fixed_duties, fixed] = wire::setup(&[Run::Fixed(60); SLOTS]);
    // Of all first two bytes with zeros after them only the questions, whatever went
    // before.
    for may in [May::Read, May::Set, May::SetAndFeed] {
        for last in [power_on, fixed] {
            for a in 0..=255u8 {
                for b in 0..=255u8 {
                    let m = wire::question([a, b]);
                    let ok = [wire::STATUS, wire::SETUP].contains(&[a, b]);
                    let is = wire::allowed(&m, may, &last).is_ok();
                    assert_eq!(is, ok, "{a:02X} {b:02X}");
                }
            }
        }
    }
    let full = |t: &str| format!("03 32 {t} 32 32 32 32 32");
    let ring = |len| {
        let mut r = vec![0; len];
        r[0] = 0x52;
        r
    };
    let refused = [
        packet("D0 85 5C 12 3E 00", 64),
        packet("D0 85 00 00 63 00", 64),
        packet("D0 85 00 00 64 01", 64),
        packet("D0 85 01 00 5A 00", 64),
        // The D coolers' first temperature: since the third check a D cooler gets none.
        packet("D0 85 00 00 5A 00", 64),
        packet("D0 85 00 00 00 00", 64),
        packet("D0 FA", 64),
        packet("01 D0", 64),
        packet("01 B0", 64),
        // The K360's ring (question 28): no form of its report, nor one like it.
        ring(185),
        ring(64),
        packet("53", 64),
        // The pump under its floor, a fan under its floor, over 100 %.
        setup(0x40, [AT_50, AT_50, AT_50, AT_40, AT_50]),
        setup(
            0x40,
            ["03 13 13 13 13 13 13 13", AT_50, AT_50, AT_40, AT_60],
        ),
        setup(
            0x40,
            ["03 65 65 65 65 65 65 65", AT_50, AT_50, AT_40, AT_60],
        ),
        // A curve, and modes that follow a temperature.
        setup(0x40, [&full("28"), AT_50, AT_50, AT_40, AT_60]),
        setup(0x40, [BALANCE; SLOTS]),
        setup(
            0x40,
            ["05 00 00 00 00 00 00 00", AT_50, AT_50, AT_40, AT_60],
        ),
        setup(0x41, ["03 00 5A 5B 5F 00 00 00", FLAT, FLAT, FLAT, FLAT]),
    ];
    for m in &refused {
        for may in [May::Read, May::Set, May::SetAndFeed] {
            assert!(wire::allowed(m, may, &power_on).is_err(), "{m:02X?}");
        }
    }
    for m in [fixed_duties, fixed] {
        assert!(wire::allowed(&m, May::Set, &fixed).is_ok());
        assert!(
            wire::allowed(&m, May::Read, &fixed).is_err(),
            "only for a known one"
        );
        assert!(wire::allowed(&m[..63], May::Set, &fixed).is_err());
        let mut more = m;
        more[63] = 1;
        assert!(wire::allowed(&more, May::Set, &fixed).is_err());
    }
    // The one temperature only for a K360, and only right after the state after
    // power-on (question 24).
    let feed = fed();
    assert!(wire::allowed(&feed, May::SetAndFeed, &power_on).is_ok());
    let [power_on_duties, _] = wire::setup(&[Run::PowerOn; SLOTS]);
    let mut mixed = [Run::PowerOn; SLOTS];
    mixed[PUMP] = Run::FULL;
    let [_, mixed] = wire::setup(&mixed);
    for last in [fixed, power_on_duties, mixed, feed.clone().try_into().unwrap()] {
        assert!(wire::allowed(&feed, May::SetAndFeed, &last).is_err());
    }
    for may in [May::Read, May::Set] {
        assert!(wire::allowed(&feed, may, &power_on).is_err());
    }
    // Every setup the driver can build passes, and holds the floors by itself.
    for d in 0..=255u8 {
        for m in wire::setup(&[Run::Fixed(d); SLOTS]) {
            assert!(wire::allowed(&m, May::Set, &fixed).is_ok(), "{d}");
        }
    }
}

#[test]
fn boot_loaders_and_screens_are_not_listed() {
    for (vid, pid) in [
        (0x0416, 0x3F00),
        (0x33C3, 0x0E02),
        (VID, 0x9BA6),
        (VID, 0x75B6),
        (VID, 0x5259),
        (VID, 0xC7B2),
        (VID, 0x8DBF),
        (VID, 0xD085),
        (VID, 0xCA00),
        (VID, 0xCA02),
    ] {
        assert!(!SUPPORTED.iter().any(|d| (d.vid, d.pid) == (vid, Some(pid))));
    }
}

#[test]
fn a_device_with_other_reports_is_left_alone() {
    use crate::laptop_usb::tests::descriptor;
    let both = |id, n| {
        let mut d = descriptor(Kind::Output, Some(id), n);
        d.extend(descriptor(Kind::Input, Some(id), n));
        d
    };
    assert_eq!(check_descriptor(&both(0xD0, 63)), Ok(false));
    let mut whole = both(0xD0, 63);
    whole.extend(both(0x01, 63));
    assert_eq!(check_descriptor(&whole), Ok(true));
    assert!(check_descriptor(&both(0xD0, 8)).is_err());
    assert!(check_descriptor(&[]).is_err());
}

/// While one of its programs runs, the service only asks for readings.
#[test]
fn left_to_msi_center_only_a_critical_temperature_gets_through() {
    let mut d = s360(BALANCE);
    let wants = [("pump", 80.0), ("cap", 40.0)];
    tick(&mut d, &wants);
    leave(&mut d, &["pump", "cap"]);
    sent(&mut d);
    // Its own setup, which Candela doesn't undo.
    d.source
        .io
        .take(&setup(0x40, [AT_50, AT_50, AT_50, AT_50, POWER_ON]));
    for _ in 0..3 {
        d.fan_readings();
    }
    assert!(sent(&mut d).is_empty());
    tick(&mut d, &[("pump", 100.0)]);
    // The cap's fan, which nobody chose this time, keeps what MSI Center gave it.
    assert_eq!(
        sent(&mut d)[0],
        setup(0x40, [AT_50, AT_50, AT_50, AT_50, FULL])
    );
    leave(&mut d, &["pump"]);
    assert_eq!(sent(&mut d), exit(Family::S360));
    // It quit: the same speeds as before go out again.
    tick(&mut d, &wants);
    let out = sent(&mut d);
    assert_eq!(
        out[0],
        setup(0x40, [POWER_ON, POWER_ON, POWER_ON, AT_40, AT_80])
    );
}

#[test]
fn a_setup_somebody_else_changed_is_noticed_and_sent_again() {
    let mut d = s360(POWER_ON);
    d.source.timing.look = Duration::ZERO;
    let mut round = || {
        tick(&mut d, &[("pump", 80.0)]);
        let out = sent(&mut d);
        let ours = out.len();
        (ours, out.first().map(|m| m[2 + 32..2 + 34].to_vec()))
    };
    assert_eq!(round().0, 2);
    assert_eq!(round().0, 0, "it is still Candela's");
    let mut d = s360(POWER_ON);
    d.source.timing.look = Duration::ZERO;
    tick(&mut d, &[("pump", 80.0)]);
    d.source.io.take(&setup(0x40, [BALANCE; SLOTS]));
    sent(&mut d);
    tick(&mut d, &[("pump", 80.0)]);
    assert_eq!(sent(&mut d)[0][2 + 32..2 + 34], [3, 80]);
    tick(&mut d, &[("pump", 80.0)]);
    assert!(sent(&mut d).is_empty());
}

/// The next `n` questions for the setup get another program's answer first: the one
/// with the temperatures, which starts the same.
fn foreign(d: &mut Rig, mut n: u32) {
    let mock = d.source.io.mock.clone();
    d.source.io.broken = Box::new(move |m| {
        if n > 0 && m[..2] == wire::SETUP {
            n -= 1;
            mock.push_reply(setup(0x32, [FLAT; SLOTS]));
        }
        None
    });
}

/// It asks twice just as Candela lets go: the cooler would stay at 60 % and 20 %.
#[test]
fn two_answers_to_another_program_leave_nothing_slow() {
    for (family, number) in SETTABLE {
        for by_stop in [false, true] {
            let mut d = open_with(rigged(number, POWER_ON), family, FAST);
            tick(&mut d, &LOW);
            assert_eq!(has(&d), HAS_LOW);
            foreign(&mut d, 2);
            if by_stop {
                let _ = d.stop();
            } else {
                left(&mut d, &ALL);
            }
            // The service's next tries, the rounds after it, and the end.
            for _ in 0..3 {
                left(&mut d, &ALL);
            }
            let _ = d.stop();
            assert_eq!(has(&d), [[4, 0]; SLOTS], "{family:?} {by_stop}");
        }
    }
}

/// One that stays is no misread answer: something else set the cooler like that.
#[test]
fn a_flat_setup_below_the_floors_is_another_programs() {
    for (family, number) in SETTABLE {
        for by_stop in [false, true] {
            let mut d = open_with(rigged(number, POWER_ON), family, FAST);
            d.source.timing.look = Duration::ZERO;
            tick(&mut d, &[("pump", 80.0)]);
            d.source.io.take(&setup(0x40, [FLAT; SLOTS]));
            sent(&mut d);
            if by_stop {
                d.stop().unwrap();
                assert!(sent(&mut d).is_empty(), "{family:?}: it stays as it is");
            } else {
                tick(&mut d, &[("pump", 80.0)]);
                assert_eq!(has(&d)[PUMP], [3, 80], "{family:?}");
            }
        }
    }
}

/// Three setups at a modest speed failed, the cooler rests in its state after power-on;
/// a second later the CPU gets hot and the curve wants 92 %.
#[test]
fn a_faster_wish_does_not_wait_out_the_rest() {
    for (family, number) in SETTABLE {
        let mut d = open_with(rigged(number, POWER_ON), family, FAST);
        d.source.io.broken = unseen();
        for _ in 0..3 {
            tick(&mut d, &[("radiator", 50.0), ("cap", 40.0)]);
        }
        assert_eq!(has(&d), [[4, 0]; SLOTS]);
        // It works again.
        d.source.io.broken = Box::new(|_| None);
        for _ in 0..5 {
            tick(&mut d, &[("radiator", 92.0), ("cap", 92.0)]);
        }
        assert_eq!(has(&d)[0], [3, 92], "{family:?}: radiator fans at 60 % for up to 30 s");
    }
}

/// Three setups the cooler didn't show, each made up for by the state after power-on;
/// then exactly that is wanted.
#[test]
fn a_cooler_that_has_what_is_wanted_is_not_reported() {
    for (family, number) in SETTABLE {
        let mut d = open_with(rigged(number, POWER_ON), family, FAST);
        d.source.io.broken = unseen();
        for _ in 0..3 {
            tick(&mut d, &[("pump", 80.0)]);
        }
        assert_eq!(d.warning().as_deref(), Some("The cooler doesn't take the speeds."));
        assert_eq!(d.warning_weight(), Weight::Danger);
        d.source.io.broken = Box::new(|_| None);
        for _ in 0..200 {
            d.set_fan("pump", FanSet::Hardware).unwrap_or(());
            d.fan_readings();
        }
        assert_eq!(has(&d), [[4, 0]; SLOTS]);
        assert_eq!(d.warning(), None, "{family:?}");
        assert_eq!(d.warning_weight(), Weight::Hint);
    }
}
