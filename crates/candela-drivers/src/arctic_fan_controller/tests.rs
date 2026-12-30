//! The ARCTIC Fan Controller against section 13's golden packets, and its safety
//! rules.

use super::*;
use crate::hid_lamparray::descriptor;
use crate::logitech_interface::fixtures::collection;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

const FAST: Timing = Timing {
    first: Duration::from_millis(20),
    verdict: Duration::from_millis(20),
    pace: Duration::ZERO,
    stale: Duration::from_secs(60),
    recheck: Duration::from_secs(60),
    settled: Duration::ZERO,
};

/// Section 13: all at 40 %, channel 1 at 1000 RPM, the others not turning.
fn readings() -> Vec<u8> {
    let mut r = vec![0x01];
    r.extend([0x28; 10]);
    r.extend([0xE8, 0x03]);
    r.extend([0; 19]);
    r
}

/// Section 13's write: the ten duties and 21 zeros.
fn write_of(duties: [u8; 10]) -> Vec<u8> {
    let mut w = vec![0x01];
    w.extend(duties);
    w.extend([0; 21]);
    assert_eq!(w.len(), 32);
    w
}

struct State {
    values: Vec<u8>,
    waiting: VecDeque<Vec<u8>>,
    sent: Vec<Vec<u8>>,
    /// Verdicts for the coming writes; accepted once there are none.
    verdicts: VecDeque<Option<u8>>,
    /// It sends its readings.
    talks: bool,
    /// So many writes arrive and report an error all the same.
    unclear: usize,
    /// It was unplugged: this handle is dead, though it may be back.
    gone: bool,
}

/// A controller that sends a reading whenever nothing else waits, once per write
/// and at each quiet moment a test asks for ([`Fake::tick`]).
#[derive(Clone)]
struct Fake(Arc<Mutex<State>>);

impl HidIo for Fake {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        let mut s = self.0.lock().unwrap();
        s.sent.push(data.to_vec());
        let verdict = s.verdicts.pop_front().unwrap_or(Some(0));
        if let Some(v) = verdict {
            s.waiting.push_back(vec![0x02, v]);
            if v == 0 {
                s.values[1..11].copy_from_slice(&data[1..11]);
            }
        }
        if s.unclear > 0 {
            s.unclear -= 1;
            s.waiting.clear();
            return Err(DeviceError::Io("pipe".into()));
        }
        Ok(data.len())
    }
    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        let mut s = self.0.lock().unwrap();
        if s.gone {
            return Err(DeviceError::Disconnected);
        }
        let next = match s.waiting.pop_front() {
            Some(r) => r,
            // A reading comes to whoever waits for one.
            None if timeout_ms > 0 && s.talks && s.sent.is_empty() => s.values.clone(),
            None => return Err(DeviceError::Timeout),
        };
        buf[..next.len()].copy_from_slice(&next);
        Ok(next.len())
    }
    fn send_feature_report(&mut self, _: &[u8]) -> DeviceResult<()> {
        panic!("no feature reports")
    }
    fn get_feature_report(&mut self, _: &mut [u8]) -> DeviceResult<usize> {
        panic!("no feature reports")
    }
}

impl Fake {
    fn new() -> Self {
        Fake(Arc::new(Mutex::new(State {
            values: readings(),
            waiting: VecDeque::new(),
            sent: Vec::new(),
            verdicts: VecDeque::new(),
            talks: true,
            unclear: 0,
            gone: false,
        })))
    }
    fn open(&self, timing: Timing) -> FanController<Fake> {
        FanController::connect(self.clone(), info(), timing).unwrap()
    }
    fn with<T>(&self, f: impl FnOnce(&mut State) -> T) -> T {
        f(&mut self.0.lock().unwrap())
    }
    fn take(&self) -> Vec<Vec<u8>> {
        self.with(|s| std::mem::take(&mut s.sent))
    }
    /// The controller sends a reading.
    fn tick(&self) {
        self.with(|s| {
            let v = s.values.clone();
            s.waiting.push_back(v);
        });
    }
}

fn info() -> DeviceInfo {
    DeviceInfo {
        id: "arctic_fan_controller:test".into(),
        name: "ARCTIC Fan Controller".into(),
        vendor: "ARCTIC".into(),
        kind: DeviceKind::Fan,
        driver: DRIVER.into(),
        location: String::new(),
        serial: None,
        firmware: None,
        product: None,
    }
}

const DUTY: fn(f32) -> FanSet = FanSet::Duty;

#[test]
fn golden_packets() {
    let fake = Fake::new();
    let mut d = fake.open(FAST);
    let r = d.fan_readings();
    assert_eq!(r.len(), 10);
    assert_eq!((r[0].rpm, r[0].duty), (Some(1000), Some(40.0)));
    assert_eq!((r[1].rpm, r[1].duty), (Some(0), Some(40.0)));
    assert!(fake.take().is_empty(), "nothing before a channel is set");
    // Channel 1 to 60 %, all others left at 40 %.
    d.set_fan("channel1", DUTY(60.0)).unwrap();
    d.fan_readings();
    let want = write_of([0x3C, 40, 40, 40, 40, 40, 40, 40, 40, 40]);
    assert_eq!(fake.take(), std::slice::from_ref(&want));
    assert_eq!(wire::parse(&[0x02, 0x00]), Some(Said::Accepted));
    assert_eq!(wire::parse(&[0x02, 0x01]), Some(Said::Refused));
}

#[test]
fn changes_go_out_together_once_and_the_others_keep_their_newest_duty() {
    let fake = Fake::new();
    let mut d = fake.open(FAST);
    // Somebody else changed channel 10 meanwhile.
    fake.with(|s| s.values[10] = 77);
    fake.tick();
    d.set_fan("channel2", DUTY(55.4)).unwrap();
    d.set_fan("channel3", DUTY(100.0)).unwrap();
    d.fan_readings();
    assert_eq!(
        fake.take(),
        [write_of([40, 55, 100, 40, 40, 40, 40, 40, 40, 77])]
    );
    // Unchanged: nothing more, whatever the controller reports in the meantime.
    for _ in 0..5 {
        fake.tick();
        d.set_fan("channel2", DUTY(55.0)).unwrap();
        d.set_fan("channel3", DUTY(100.0)).unwrap();
        d.keepalive().unwrap();
        d.fan_readings();
    }
    assert!(fake.take().is_empty());
}

#[test]
fn at_most_one_write_a_second() {
    let fake = Fake::new();
    let mut d = fake.open(Timing {
        pace: Duration::from_secs(60),
        ..FAST
    });
    d.set_fan("channel1", DUTY(50.0)).unwrap();
    d.fan_readings();
    d.set_fan("channel1", DUTY(60.0)).unwrap();
    d.fan_readings();
    assert_eq!(fake.take().len(), 1, "the second waits");
    d.wrote = None;
    d.set_fan("channel1", DUTY(60.0)).unwrap();
    d.fan_readings();
    assert_eq!(fake.take()[0][1], 60);
    // Letting go doesn't wait.
    d.set_fan("channel1", DUTY(70.0)).unwrap();
    d.set_fan("channel1", FanSet::Release).unwrap();
    assert_eq!(fake.take()[0][1], 70);
}

/// What the emergency service does with a controller it opened afresh (never
/// started): full speed for two channels (none can be handed back), the readings,
/// the release. One report with both, the others at their reading; nothing else.
#[test]
fn the_emergency_service_rescues_with_one_set() {
    let fake = Fake::new();
    let mut d = fake.open(FAST);
    assert!(d.fan_channels().iter().all(|c| c.rescued_by == candela_core::RescueBy::OneSet));
    let sets = [("channel1".to_string(), DUTY(100.0)), ("channel4".to_string(), DUTY(100.0))];
    let done = d.rescue_fans(&sets);
    assert!(done.iter().all(|(_, r)| r.is_ok()), "{done:?}");
    assert_eq!(fake.take(), [write_of([100, 40, 40, 100, 40, 40, 40, 40, 40, 40])]);
    assert_eq!(d.slots, [Slot::Free; CHANNELS], "let go of");
}

#[test]
fn letting_go_of_several_channels_is_one_report() {
    let fake = Fake::new();
    let mut d = fake.open(FAST);
    for c in ["channel1", "channel2", "channel3"] {
        d.set_fan(c, DUTY(30.0)).unwrap();
    }
    d.fan_readings();
    fake.take();
    // As the service's worker does it before a sleep, a shutdown or a pause.
    for c in ["channel1", "channel2", "channel3"] {
        d.set_fan(c, DUTY(100.0)).unwrap();
        d.set_fan(c, FanSet::Release).unwrap();
    }
    assert_eq!(
        fake.take(),
        [write_of([100, 100, 100, 40, 40, 40, 40, 40, 40, 40])]
    );
    assert_eq!(d.slots, [Slot::Free; CHANNELS]);
    d.stop().unwrap();
    // One of two: with the tick's readings.
    d.set_fan("channel1", DUTY(50.0)).unwrap();
    d.set_fan("channel2", DUTY(50.0)).unwrap();
    d.fan_readings();
    fake.take();
    d.set_fan("channel1", DUTY(90.0)).unwrap();
    d.set_fan("channel1", FanSet::Release).unwrap();
    assert!(fake.take().is_empty());
    d.fan_readings();
    assert_eq!(fake.take()[0][1..3], [90, 50]);
    assert_eq!(d.slots[..2], [Slot::Free, Slot::Managed(50)]);
}

#[test]
fn a_refusal_or_silence_gets_one_more_try_and_then_an_error() {
    let fake = Fake::new();
    let mut d = fake.open(FAST);
    fake.with(|s| s.verdicts = [Some(1), Some(0)].into());
    d.set_fan("channel1", DUTY(60.0)).unwrap();
    d.fan_readings();
    assert_eq!(fake.take().len(), 2);
    d.set_fan("channel1", DUTY(60.0)).unwrap();
    fake.with(|s| s.verdicts = [None, None].into());
    d.set_fan("channel1", DUTY(70.0)).unwrap();
    d.fan_readings();
    assert_eq!(fake.take().len(), 2);
    // The service hears of it with its next command, and it is tried again.
    assert!(d.set_fan("channel1", DUTY(70.0)).is_err());
    d.fan_readings();
    assert_eq!(fake.take().len(), 1);
    assert!(d.set_fan("channel1", DUTY(70.0)).is_ok());
}

/// A verdict that came late belongs to the write before.
#[test]
fn an_old_verdict_doesnt_count() {
    let fake = Fake::new();
    let mut d = fake.open(FAST);
    fake.with(|s| {
        s.waiting.push_back(vec![0x02, 0x00]);
        s.verdicts = [Some(1), Some(1)].into();
    });
    d.set_fan("channel1", DUTY(60.0)).unwrap();
    d.fan_readings();
    assert!(d.failed.is_some());
}

#[test]
fn without_a_fresh_reading_nothing_goes_out() {
    let fake = Fake::new();
    let mut d = fake.open(Timing {
        stale: Duration::ZERO,
        ..FAST
    });
    d.set_fan("channel1", DUTY(60.0)).unwrap();
    assert!(d.fan_readings().iter().all(|r| r.rpm.is_none()));
    assert!(d.set_fan("channel1", DUTY(60.0)).is_err());
    assert!(fake.take().is_empty());
    // Nor is a controller that says nothing opened, or started after a sleep.
    fake.with(|s| s.talks = false);
    assert!(d.start().is_err());
    assert!(FanController::connect(fake.clone(), info(), FAST).is_err());
    assert!(fake.take().is_empty());
}

#[test]
fn after_a_sleep_a_fresh_reading_comes_first() {
    let fake = Fake::new();
    let mut d = fake.open(FAST);
    d.set_fan("channel1", DUTY(60.0)).unwrap();
    d.fan_readings();
    fake.take();
    // Power was off: every channel is at 40 % again. An old report still waits.
    fake.tick();
    fake.with(|s| s.values = readings());
    d.stop().unwrap();
    d.start().unwrap();
    assert_eq!(d.fresh().unwrap().0, [40; 10]);
    assert!(fake.take().is_empty());
    d.set_fan("channel1", DUTY(60.0)).unwrap();
    d.fan_readings();
    assert_eq!(fake.take().len(), 1);
}

#[test]
fn a_duty_that_didnt_take_is_sent_again() {
    let fake = Fake::new();
    let mut d = fake.open(Timing {
        recheck: Duration::ZERO,
        ..FAST
    });
    d.set_fan("channel1", DUTY(60.0)).unwrap();
    d.fan_readings();
    fake.take();
    fake.with(|s| s.values = readings());
    fake.tick();
    // Fan control is silent (ARCTIC's program runs): it isn't fought over.
    d.fan_readings();
    assert!(fake.take().is_empty());
    d.set_fan("channel1", DUTY(60.0)).unwrap();
    d.fan_readings();
    assert_eq!(fake.take().len(), 1);
}

#[test]
fn pumps_and_fans_keep_their_floors() {
    let fake = Fake::new();
    let mut d = fake.open(FAST);
    d.set_fan("channel1", DUTY(0.0)).unwrap();
    d.set_fan("channel2", DUTY(f32::NAN)).unwrap();
    d.fan_readings();
    assert_eq!(fake.take()[0][1..3], [20, 100]);
    assert_eq!(d.options().len(), 10);
    d.set_option("channel1_drives", &serde_json::json!("Pump"))
        .unwrap();
    d.fan_readings();
    assert_eq!(fake.take()[0][1], 50, "raised at once");
    d.set_fan("channel1", DUTY(10.0)).unwrap();
    d.fan_readings();
    assert!(fake.take().is_empty());
    let ch = d.fan_channels();
    assert_eq!((ch[0].floor, ch[1].min_duty), (Some(50.0), 20.0));
    assert_eq!((ch[1].fans, ch[2].fans), (1, 0));
    assert!(ch.iter().all(|c| !c.can_hand_back && !c.can_stop));
    assert!(ch.iter().all(|c| c.keeps_without_power));
    assert!(d.set_fan("channel1", FanSet::Hardware).is_err());
    assert!(d.set_fan("channel11", DUTY(50.0)).is_err());
    let wrong = serde_json::json!("Heater");
    assert!(d.set_option("channel1_drives", &wrong).is_err());
}

/// Section 11: no report but the ten duties.
#[test]
fn nothing_else_can_go_out() {
    let ok = wire::duties(&[40; 10]);
    assert!(wire::allowed(&ok).is_ok());
    for id in (0..=255u8).filter(|&i| i != 1) {
        let mut m = ok;
        m[0] = id;
        assert!(wire::allowed(&m).is_err(), "report {id:02X}");
    }
    for at in 11..32 {
        let mut m = ok;
        m[at] = 1;
        assert!(wire::allowed(&m).is_err(), "byte {at}");
    }
    let mut m = ok;
    m[4] = 101;
    assert!(wire::allowed(&m).is_err());
    assert!(wire::allowed(&ok[..31]).is_err());
    assert!(wire::allowed(&[&ok[..], &[0]].concat()).is_err());
    // Nor is a report with duties over 100 % believed.
    assert_eq!(wire::parse(&m), None);
}

#[test]
fn the_controller_is_known_by_its_reports() {
    let of = |reports: &[(u8, u8, u8)]| {
        let fields = descriptor::parse(&collection(0xFF00, 1, reports)).unwrap();
        declares(|kind, id| report_len(&fields, kind, id))
    };
    assert!(of(&[(1, 31, 31), (2, 1, 0)]));
    assert!(!of(&[(1, 31, 31)]));
    assert!(!of(&[(1, 31, 0), (2, 1, 0)]));
    assert!(!of(&[(1, 63, 63), (2, 1, 0)]));
    // Never the RGB Controller's serial chip.
    let ids: Vec<_> = SUPPORTED.iter().map(|e| (e.vid, e.pid)).collect();
    assert_eq!(ids, [(0x3904, Some(0xF001))]);
}

/// While ARCTIC's program runs, fan control sends nothing, not even that a channel
/// isn't Candela's any more.
#[test]
fn what_fan_control_wanted_before_it_fell_silent_is_forgotten() {
    let fake = Fake::new();
    let mut d = fake.open(FAST);
    d.set_fan("channel1", DUTY(60.0)).unwrap();
    d.set_fan("channel2", DUTY(70.0)).unwrap();
    d.fan_readings();
    fake.take();
    fake.with(|s| s.values = readings());
    fake.tick();
    d.fan_readings();
    // Marking a pump doesn't bring the old duties back.
    d.set_option("channel1_drives", &serde_json::json!("Pump"))
        .unwrap();
    d.fan_readings();
    assert!(fake.take().is_empty());
    // Only channel 2 is still Candela's: letting go of it goes out at once.
    d.set_fan("channel2", DUTY(90.0)).unwrap();
    d.set_fan("channel2", FanSet::Release).unwrap();
    assert_eq!(
        fake.take(),
        [write_of([40, 90, 40, 40, 40, 40, 40, 40, 40, 40])]
    );
}

/// A write may arrive although it reports an error. Nothing from before it counts then,
/// neither what the controller accepted nor what it said it runs at: the exit speed goes
/// out, and is said to have failed until the controller took it.
#[test]
fn after_a_write_that_failed_every_speed_goes_out_again() {
    // The controller's next reading comes before or after the exit speed.
    for reads in [true, false] {
        let fake = Fake::new();
        let mut d = fake.open(FAST);
        let exit = |d: &mut FanController<Fake>| {
            d.set_fan("channel1", DUTY(100.0)).and_then(|()| d.set_fan("channel1", FanSet::Release))
        };
        exit(&mut d).unwrap();
        fake.with(|s| s.unclear = 1);
        d.set_fan("channel1", DUTY(50.0)).unwrap();
        d.fan_readings();
        assert_eq!(fake.with(|s| s.values[1]), 50, "it arrived");
        if reads {
            fake.tick();
        }
        // (The first command hears of the failure.)
        assert!(d.set_fan("channel1", DUTY(100.0)).is_err());
        // One more that fails: the release says so, and the next one gets it through.
        fake.with(|s| (s.unclear, s.verdicts) = (1, [None].into()));
        assert!(d.set_fan("channel1", FanSet::Release).is_err());
        assert_eq!(fake.with(|s| s.values[1]), 50);
        exit(&mut d).unwrap();
        assert_eq!(fake.with(|s| s.values[1]), 100, "{reads}");
    }
}

/// The controller's next reading shows that such a write came through after all: it isn't
/// sent again (nor to a controller that never says whether it took one).
#[test]
fn a_reading_settles_whether_a_write_came_through() {
    let fake = Fake::new();
    let mut d = fake.open(FAST);
    fake.with(|s| s.unclear = 1);
    d.set_fan("channel1", DUTY(50.0)).unwrap();
    d.fan_readings();
    assert_eq!(fake.take().len(), 1);
    fake.tick();
    assert!(d.set_fan("channel1", DUTY(50.0)).is_err());
    d.fan_readings();
    assert!(fake.take().is_empty());
}

/// The controller tells its duties once a second. What it told just before a write is no
/// news after it: a channel Candela let go of would get its old duty with the next write.
#[test]
fn a_reading_from_before_a_write_doesnt_bring_the_old_duties_back() {
    for (settled, first) in [(Duration::from_secs(60), 100), (Duration::ZERO, 60)] {
        let fake = Fake::new();
        let mut d = fake.open(Timing { settled, ..FAST });
        d.set_fan("channel1", DUTY(60.0)).unwrap();
        d.fan_readings();
        let old = fake.with(|s| s.values.clone());
        d.set_fan("channel1", DUTY(100.0)).unwrap();
        d.set_fan("channel1", FanSet::Release).unwrap();
        fake.with(|s| s.waiting.push_back(old));
        fake.take();
        d.set_fan("channel2", DUTY(70.0)).unwrap();
        d.fan_readings();
        assert_eq!(fake.take()[0][1..3], [first, 70]);
    }
}

/// The service must hear that the controller is gone, also when no channel is managed
/// and no command could tell it. Other failures wait for the next command.
#[test]
fn a_controller_that_is_gone_is_told_without_a_command() {
    let fake = Fake::new();
    let mut d = fake.open(FAST);
    assert!(d.capabilities().keepalive_ms.is_some(), "the service asks");
    d.fan_readings();
    d.keepalive().unwrap();
    d.failed = Some(DeviceError::Timeout);
    d.keepalive().unwrap();
    assert!(matches!(d.set_fan("channel1", DUTY(50.0)), Err(DeviceError::Timeout)));
    fake.with(|s| s.gone = true);
    d.fan_readings();
    assert!(matches!(d.keepalive(), Err(DeviceError::Disconnected)));
}

#[test]
fn with_linux_s_own_driver_the_user_is_told_what_it_does() {
    let why = kernel_refusal("Linux's own driver has this controller (some_fan), so Candela leaves it alone");
    assert!(why.starts_with("Linux's own driver has this controller (some_fan), so Candela leaves it alone. "));
    // Its shown duty is its own memory, and a write sets the others to 40 %: a pump first.
    assert!(why.contains("40 % for every channel after it was loaded"), "{why}");
    assert!(why.contains("also sends 40 % to every channel") && why.contains("pump's channel first"), "{why}");
}
