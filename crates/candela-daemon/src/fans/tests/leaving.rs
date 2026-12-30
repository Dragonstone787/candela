//! Fan control, with real workers: what a managed fan gets when something fails, and that
//! its exit setting goes out in the end, whatever failed while Candela let go of it.

use super::*;
use crate::devices::Timing;
use crate::devices::testing::{FAN_ERRORS, FAST, Flaky, FlakyLog};
use candela_drivers::hid_util::Dead;
use std::sync::atomic::AtomicU32;

const ID: &str = "test:pump";
const PIPE: fn() -> DeviceError = || DeviceError::Io("pipe".into());
/// Its exit setting and the release: what lets go of the pump.
const LET_GO: [FanSet; 2] = [FanSet::Duty(100.0), FanSet::Release];

type Shared = Arc<Mutex<FlakyLog>>;

/// Workers that wait a fifth of a second before they start a device again, so that a
/// test sees it wait, and never miss fan control.
const SLOW: Timing = Timing {
    restart_min: Duration::from_millis(200),
    restart_max: Duration::from_millis(400),
    fan_deadman: Duration::from_secs(60),
    ..FAST
};

/// Fan control with a pump that Candela keeps at 60 %.
fn driven(name: &str) -> (Rig, Shared) {
    let rig = Rig::new(name);
    rig.set(ID, "pump", fixed(60.0));
    let log = pump(&rig, |_| ());
    until(&rig, WorkerState::Running);
    tick(&rig.state);
    assert_eq!(sent(&log), [FanSet::Duty(60.0)]);
    (rig, log)
}

/// Adds the pump.
fn pump(rig: &Rig, change: impl FnOnce(&mut FlakyLog)) -> Shared {
    let (dev, log) = Flaky::new(ID);
    change(&mut log.lock().unwrap());
    rig.state.devices.adopt_timed(Box::new(dev), SLOW);
    log
}

/// What the pump was told since the last look.
fn sent(log: &Shared) -> Vec<FanSet> {
    std::mem::take(&mut log.lock().unwrap().fans).into_iter().map(|(_, s)| s).collect()
}

fn worker(rig: &Rig) -> crate::devices::WorkerStatus {
    rig.state.devices.snapshot()[0].status.clone()
}

fn wait_for(what: &str, ok: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(30);
    while !ok() {
        assert!(Instant::now() < end, "never {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn until(rig: &Rig, want: WorkerState) {
    wait_for(&format!("{want:?}"), || worker(rig).state == want);
}

/// Ticks until the worker gives the pump's handle up, and once more while it waits
/// before it starts it again; then `then`, and it runs again.
fn fails(rig: &Rig, then: impl FnOnce()) {
    let before = worker(rig).reconnects;
    wait_for("given up", || {
        tick(&rig.state);
        worker(rig).state != WorkerState::Running
    });
    tick(&rig.state);
    then();
    wait_for("started again", || worker(rig).reconnects > before && worker(rig).state == WorkerState::Running);
}

/// A request that comes while the device waits to be started again has no answer: one
/// without channels would leave it without fan control for good.
#[test]
fn a_device_whose_start_fails_keeps_its_fans() {
    let rig = Rig::new("slow_start");
    rig.set(ID, "pump", fixed(60.0));
    let log = pump(&rig, |l| {
        l.fail_start = Some(PIPE);
        l.slow_start = Some(Duration::from_millis(100));
    });
    // Asked while it starts; the start fails.
    tick(&rig.state);
    assert_eq!(rig.status(ID, "pump").error.as_deref(), Some("the device is not running"));
    assert_eq!(rig.state.devices.snapshot()[0].fan_channels.len(), 1);
    log.lock().unwrap().fail_start = None;
    until(&rig, WorkerState::Running);
    tick(&rig.state);
    assert_eq!(sent(&log), [FanSet::Duty(60.0)]);
}

/// A driver for fans that has none now is asked for them all the same.
#[test]
fn a_fan_driver_without_channels_is_asked_for_them() {
    let rig = Rig::new("no_channels");
    let (mut rec, log) = Recorder::new(ID);
    rec.info.driver = candela_drivers::lianli_uni_hub::DRIVER.into();
    let channels = std::mem::take(&mut *rec.channels.lock().unwrap());
    let shared = Arc::clone(&rec.channels);
    rig.adopt(rec);
    rig.set(ID, "pump", fixed(60.0));
    tick(&rig.state);
    assert!(taken(&log).is_empty());
    *shared.lock().unwrap() = channels;
    tick(&rig.state);
    tick(&rig.state);
    assert_eq!(taken(&log), [set("pump", FanSet::Duty(60.0))]);
}

/// The user takes the pump out of fan control just as its device stops taking commands
/// for a while: the pump doesn't stay at Candela's speed.
#[test]
fn an_exit_setting_outlives_a_device_that_fails() {
    let (rig, log) = driven("fails");
    let works = || log.lock().unwrap().fail_fans = None;
    log.lock().unwrap().fail_fans = Some(PIPE);
    rig.set(ID, "pump", FanConfig::default());
    fails(&rig, works);
    tick(&rig.state);
    assert_eq!(sent(&log), LET_GO);
    tick(&rig.state);
    assert!(sent(&log).is_empty(), "once");
    assert_eq!(rig.status(ID, "pump").state, FanState::Unmanaged);
    // The same while Candela still manages it: its speed again, no exit setting.
    rig.set(ID, "pump", fixed(60.0));
    tick(&rig.state);
    log.lock().unwrap().fail_fans = Some(PIPE);
    fails(&rig, works);
    sent(&log);
    tick(&rig.state);
    assert_eq!(sent(&log), [FanSet::Duty(60.0)]);
}

/// The worker got the exit setting through when it let go of the device it gives up:
/// fan control doesn't send it again.
#[test]
fn an_exit_setting_the_worker_got_through_isnt_sent_twice() {
    let (rig, log) = driven("worker_did");
    // The exit setting and the release of each failed request; the next try works.
    log.lock().unwrap().fail_next_fans = 2 * FAN_ERRORS;
    rig.set(ID, "pump", FanConfig::default());
    fails(&rig, || ());
    for _ in 0..3 {
        tick(&rig.state);
    }
    assert_eq!(sent(&log), LET_GO);
}

/// The device is gone (unplugged) before its exit setting got through, and comes back
/// after the user took the pump out of fan control.
#[test]
fn an_exit_setting_waits_for_a_device_that_is_gone() {
    let (rig, log) = driven("gone");
    log.lock().unwrap().fail_fans = Some(|| DeviceError::Disconnected);
    rig.state.devices.stop_all();
    assert!(rig.state.devices.snapshot().is_empty() && sent(&log).is_empty());
    rig.set(ID, "pump", FanConfig::default());
    for _ in 0..2 {
        tick(&rig.state);
    }
    let log = pump(&rig, |_| ());
    until(&rig, WorkerState::Running);
    tick(&rig.state);
    assert_eq!(sent(&log), LET_GO);
}

/// The PC goes to sleep and the pump doesn't take its exit setting; a last tick finds the
/// device asleep. The user took the pump out of fan control by the time it wakes.
#[test]
fn an_exit_setting_missed_before_a_sleep_goes_out_after_it() {
    let (rig, log) = driven("asleep");
    log.lock().unwrap().fail_fans = Some(PIPE);
    rig.state.devices.suspend_all(Duration::from_secs(1));
    tick(&rig.state);
    assert_eq!(rig.status(ID, "pump").state, FanState::Paused);
    log.lock().unwrap().fail_fans = None;
    rig.set(ID, "pump", FanConfig::default());
    rig.state.devices.wake_all();
    tick(&rig.state);
    assert_eq!(sent(&log), LET_GO);
}

fn pause(rig: &Rig, on: bool) {
    let ids = on.then(|| ID.to_string());
    rig.state.devices.set_paused(&ids.into_iter().collect());
}

/// One write that fails when a game's rule pauses the device: the worker tries again
/// before it lets go of it.
#[test]
fn a_single_failure_doesnt_cost_the_exit_setting() {
    let (rig, log) = driven("one_failure");
    // (Each try is two commands.)
    for n in [1, 2, 4] {
        log.lock().unwrap().fail_next_fans = n;
        pause(&rig, true);
        until(&rig, WorkerState::Paused);
        assert!(sent(&log).ends_with(&LET_GO));
        tick(&rig.state);
        assert!(sent(&log).is_empty(), "nothing is owed any more");
        assert_eq!(rig.status(ID, "pump").state, FanState::Paused);
        pause(&rig, false);
        until(&rig, WorkerState::Running);
        tick(&rig.state);
        assert_eq!(sent(&log), [FanSet::Duty(60.0)]);
    }
}

/// The device takes nothing while it is paused, and does again later in the game: the
/// pump would stay at Candela's last speed until the game ends.
#[test]
fn a_paused_device_still_gets_the_exit_setting_it_missed() {
    let (rig, log) = driven("paused");
    log.lock().unwrap().fail_fans = Some(PIPE);
    pause(&rig, true);
    until(&rig, WorkerState::Paused);
    for _ in 0..3 {
        tick(&rig.state);
        let st = rig.status(ID, "pump");
        assert_eq!((st.state, st.error), (FanState::Paused, None));
    }
    log.lock().unwrap().fail_fans = None;
    log.lock().unwrap().order.clear();
    tick(&rig.state);
    // Let go of again after it, as a paused device is.
    assert_eq!(log.lock().unwrap().order, ["fan pump Duty(100.0)", "fan pump Release", "stop"]);
    sent(&log);
    for _ in 0..3 {
        tick(&rig.state);
    }
    assert!(sent(&log).is_empty(), "and left alone from then on");
    pause(&rig, false);
    until(&rig, WorkerState::Running);
    tick(&rig.state);
    assert_eq!(sent(&log), [FanSet::Duty(60.0)]);
}

/// A paused device that never takes it: said, and not tried for the whole game.
#[test]
fn a_paused_device_that_takes_no_exit_setting_says_so() {
    let (rig, log) = driven("paused_deaf");
    log.lock().unwrap().fail_fans = Some(PIPE);
    pause(&rig, true);
    until(&rig, WorkerState::Paused);
    for _ in 0..control::RELEASE_TRIES + 2 {
        tick(&rig.state);
    }
    let st = rig.status(ID, "pump");
    assert_eq!(st.state, FanState::Error);
    let why = st.error.unwrap();
    assert!(why.starts_with("it couldn't be set to 100 %") && why.contains("pipe"), "{why}");
    log.lock().unwrap().fail_fans = None;
    tick(&rig.state);
    assert!(sent(&log).is_empty(), "given up");
    pause(&rig, false);
    until(&rig, WorkerState::Running);
    tick(&rig.state);
    assert_eq!(sent(&log), [FanSet::Duty(60.0)]);
    assert_eq!(rig.status(ID, "pump").error, None);
}

/// Given up, and taken out of fan control since: the pump gets its exit setting when its
/// device is let go of the next time, and only then the word of it goes.
#[test]
fn a_fan_that_was_given_up_is_left_at_its_exit_setting_later() {
    let (rig, log) = driven("later");
    log.lock().unwrap().fail_fans = Some(PIPE);
    pause(&rig, true);
    until(&rig, WorkerState::Paused);
    for _ in 0..control::RELEASE_TRIES {
        tick(&rig.state);
    }
    rig.set(ID, "pump", FanConfig::default());
    log.lock().unwrap().fail_fans = None;
    pause(&rig, false);
    until(&rig, WorkerState::Running);
    tick(&rig.state);
    assert!(sent(&log).is_empty() && rig.status(ID, "pump").error.is_some());
    pause(&rig, true);
    until(&rig, WorkerState::Paused);
    assert_eq!(sent(&log), LET_GO);
    tick(&rig.state);
    assert!(sent(&log).is_empty() && rig.status(ID, "pump").error.is_none());
}

/// A device that was unplugged while it was paused: the fresh handle, paused as well,
/// gets what is owed.
#[test]
fn a_paused_device_opened_afresh_gets_the_exit_setting_it_missed() {
    let (rig, log) = driven("paused_gone");
    log.lock().unwrap().fail_fans = Some(|| DeviceError::Disconnected);
    pause(&rig, true);
    until(&rig, WorkerState::Paused);
    let works = || log.lock().unwrap().fail_fans = None;
    tick(&rig.state);
    // That ends the session: a paused device has no other way to notice.
    wait_for("given up", || worker(&rig).health == crate::devices::Health::Reconnecting);
    works();
    wait_for("started again", || worker(&rig).reconnects > 0 && worker(&rig).state == WorkerState::Paused);
    tick(&rig.state);
    assert_eq!(sent(&log), LET_GO);
    assert_eq!(rig.status(ID, "pump").state, FanState::Paused);
}

/// A driver may send every channel in one message with the last of them: when that one
/// fails, none got its exit setting.
#[test]
fn channels_released_together_go_again_together() {
    let rig = Rig::new("together");
    let (rec, log) = Recorder::new(ID);
    let broken = Arc::clone(&rec.broken);
    rig.adopt(rec);
    rig.set(ID, "pump", fixed(60.0));
    rig.set(ID, "fans", fixed(20.0));
    tick(&rig.state);
    taken(&log);
    rig.set(ID, "pump", FanConfig::default());
    rig.set(ID, "fans", FanConfig::default());
    *broken.lock().unwrap() = Some("fans");
    let pump = LET_GO.map(|s| set("pump", s));
    for n in 1..FAN_ERRORS {
        tick(&rig.state);
        assert_eq!(taken(&log), pump, "try {n}");
    }
    *broken.lock().unwrap() = None;
    tick(&rig.state);
    let fans = [FanSet::Hardware, FanSet::Release].map(|s| set("fans", s));
    assert_eq!(taken(&log), [pump, fans].concat());
    tick(&rig.state);
    assert!(taken(&log).is_empty());
}

/// A device that can't do what a channel is left at (a cable whose fans are driven by
/// radio) wouldn't take it any other time: done, and nothing to say. Unless something
/// else didn't get through as well.
#[test]
fn an_exit_setting_the_device_cant_do_isnt_sent_again() {
    static SENT: AtomicU32 = AtomicU32::new(0);
    let cant: fn() -> DeviceError = || DeviceError::Unsupported("driven by radio".into());
    let cant_and_fails: fn() -> DeviceError = || match SENT.fetch_add(1, Ordering::SeqCst) {
        0 => DeviceError::Unsupported("driven by radio".into()),
        _ => PIPE(),
    };
    for (fails, after) in [(cant, &[][..]), (cant_and_fails, &LET_GO[..])] {
        let (rig, log) = driven("cant");
        log.lock().unwrap().fail_fans = Some(fails);
        rig.set(ID, "pump", FanConfig::default());
        tick(&rig.state);
        let st = rig.status(ID, "pump");
        assert_eq!((st.state, st.error), (FanState::Unmanaged, None));
        log.lock().unwrap().fail_fans = None;
        tick(&rig.state);
        assert_eq!(sent(&log), after);
    }
}

/// The driver took the release of a channel, and the device drops out a round later,
/// perhaps before the driver sent it: the channel gets it once more, and not again after
/// that; also when a rule pauses the device then.
#[test]
fn a_release_taken_just_before_the_device_drops_out_goes_out_again() {
    let (rig, log) = driven("settling");
    rig.set(ID, "pump", FanConfig::default());
    tick(&rig.state);
    tick(&rig.state);
    assert_eq!(sent(&log), LET_GO);
    log.lock().unwrap().dies = Some(Dead::TimedOut("pump"));
    fails(&rig, || log.lock().unwrap().fail = None);
    assert!(sent(&log).is_empty());
    for expected in [&LET_GO[..], &[], &[]] {
        tick(&rig.state);
        assert_eq!(sent(&log), expected);
    }
    assert_eq!(rig.status(ID, "pump").state, FanState::Unmanaged);
    // It drops out and is back between two ticks.
    let before = worker(&rig).reconnects;
    log.lock().unwrap().dies = Some(Dead::TimedOut("pump"));
    tick(&rig.state);
    wait_for("started again", || worker(&rig).reconnects > before && worker(&rig).state == WorkerState::Running);
    log.lock().unwrap().fail = None;
    for expected in [&LET_GO[..], &[], &[]] {
        tick(&rig.state);
        assert_eq!(sent(&log), expected);
    }
    pause(&rig, true);
    until(&rig, WorkerState::Paused);
    for expected in [&LET_GO[..], &[], &[]] {
        tick(&rig.state);
        assert_eq!(sent(&log), expected);
    }
}

/// The device hangs right after its driver took the release, which may still wait in the
/// driver then: the channel gets it again once the device answers.
#[test]
fn a_release_goes_out_again_when_the_device_hangs_right_after_it() {
    let (rig, log) = driven("hangs");
    rig.set(ID, "pump", FanConfig::default());
    tick(&rig.state);
    assert_eq!(sent(&log), LET_GO);
    log.lock().unwrap().hangs = Some(REPLY_WAIT + Duration::from_millis(200));
    for expected in [&[], &LET_GO[..], &[], &[]] {
        tick(&rig.state);
        assert_eq!(sent(&log), expected);
    }
}

/// Only the program that sets the fans takes them over, not every program for the
/// maker's devices.
#[test]
fn other_programs_for_the_makers_devices_leave_the_fans_to_candela() {
    let rig = Rig::new("other_program");
    let (mut rec, log) = Recorder::new(ID);
    rec.info.driver = candela_drivers::razer_fan_controller::DRIVER.into();
    rec.info.vendor = "Razer".into();
    rig.adopt(rec);
    rig.set(ID, "pump", fixed(60.0));
    let running = Arc::new(Mutex::new("openrazer-daemon"));
    let r = Arc::clone(&running);
    rig.state.devices.set_managed_by(Arc::new(move |vendor: &str| {
        crate::vendors::managed_by(&[r.lock().unwrap().to_string()], vendor)
    }));
    tick(&rig.state);
    assert_eq!(taken(&log), [set("pump", FanSet::Duty(60.0))]);
    *running.lock().unwrap() = "razer synapse 3";
    tick(&rig.state);
    assert_eq!(taken(&log), LET_GO.map(|s| set("pump", s)));
}

/// What closes the device for good, and what the page says of its fans then.
type Off = (fn(&Rig), &'static str);
const TURNED_OFF: Off = (
    |rig| {
        lock(&rig.state.config).devices.entry(ID.into()).or_default().enabled = false;
        rig.state.rescan();
    },
    "the device is disabled",
);
const HANDED_BACK: Off = (
    |rig| {
        let ids = [ID.to_string()].into();
        rig.state.devices.set_handed(crate::handback::Handed { ids, ..Default::default() });
    },
    "the device is handed back",
);

/// Turns the device off as `off` does, while its fan commands fail as `broken` says.
fn closed(off: Off, broken: impl FnOnce(&mut FlakyLog)) -> (Rig, Shared) {
    let (rig, log) = driven(if off.1 == TURNED_OFF.1 { "turned_off" } else { "handed_back" });
    lock(&rig.state.config).demo = true; // (Test devices stay listed in a scan.)
    broken(&mut log.lock().unwrap());
    off.0(&rig);
    assert!(!rig.state.devices.snapshot().iter().any(|d| d.info.id == ID && d.status.state == WorkerState::Running));
    (rig, log)
}

/// A few commands fail just when the device is turned off or handed back: nothing opens it
/// again, so its worker tries again.
#[test]
fn a_device_closed_for_good_still_gets_its_exit_setting() {
    for off in [TURNED_OFF, HANDED_BACK] {
        // (The worker's three tries at once, two commands each, and one more.)
        let (rig, log) = closed(off, |log| log.fail_next_fans = 8);
        assert_eq!(sent(&log), LET_GO);
        tick(&rig.state);
        let st = rig.status(ID, "pump");
        assert_eq!((st.state, st.error.as_deref()), (FanState::Error, Some(off.1)));
    }
}

/// The same when Candela ends just then.
#[test]
fn at_candelas_end_a_failed_exit_setting_is_tried_again() {
    let (rig, log) = driven("ends");
    log.lock().unwrap().fail_next_fans = 8;
    rig.state.devices.stop_all();
    assert_eq!(sent(&log), LET_GO);
}

/// One that takes nothing until it is closed: the page says that the pump may still run at
/// Candela's last speed, also once the user took it out of fan control. Opened again, the
/// pump gets its exit setting.
#[test]
fn a_device_closed_without_its_exit_setting_says_so() {
    for off in [TURNED_OFF, HANDED_BACK] {
        let (rig, log) = closed(off, |log| log.fail_fans = Some(PIPE));
        let says = |want: &str| {
            tick(&rig.state);
            let st = rig.status(ID, "pump");
            assert_eq!((st.state, st.error.as_deref()), (FanState::Error, Some(want)));
        };
        for _ in 0..3 {
            says(&format!("{}; {NOT_LEFT}", off.1));
        }
        rig.set(ID, "pump", FanConfig::default());
        says(NOT_LEFT);
        assert!(sent(&log).is_empty());
        lock(&rig.state.config).devices.clear();
        rig.state.devices.set_handed(Default::default());
        rig.state.devices.stop_all();
        let log = pump(&rig, |_| ());
        until(&rig, WorkerState::Running);
        for expected in [&LET_GO[..], &[]] {
            tick(&rig.state);
            assert_eq!(sent(&log), expected);
        }
        let st = rig.status(ID, "pump");
        assert_eq!((st.state, st.error), (FanState::Unmanaged, None));
    }
}

/// A port set to no fans just when a command fails: it gets its exit setting a tick later,
/// and nothing more. Or its own speed, if it is there again by then.
#[test]
fn a_channel_that_goes_away_gets_the_exit_setting_it_missed() {
    for back in [false, true] {
        let rig = Rig::new("gone_broken");
        let (rec, log) = Recorder::new(ID);
        let (channels, broken) = (Arc::clone(&rec.channels), Arc::clone(&rec.broken));
        let all = channels.lock().unwrap().clone();
        rig.adopt(rec);
        rig.set(ID, "fans", fixed(40.0));
        tick(&rig.state);
        assert_eq!(taken(&log), [set("fans", FanSet::Duty(40.0))]);
        channels.lock().unwrap().retain(|c| c.id != "fans");
        *broken.lock().unwrap() = Some("fans");
        tick(&rig.state); // Its answer has the new list.
        for _ in 0..3 {
            tick(&rig.state);
        }
        assert!(taken(&log).is_empty(), "nothing gets through");
        *broken.lock().unwrap() = None;
        if back {
            *channels.lock().unwrap() = all;
        }
        for _ in 0..4 {
            tick(&rig.state);
        }
        let left = [FanSet::Hardware, FanSet::Release].map(|s| set("fans", s));
        let sent = taken(&log);
        let (first, then) = sent.split_at(2);
        assert_eq!(first, left);
        // (That request's answer says that the port has fans again.)
        assert_eq!(!then.is_empty(), back);
        assert!(then.iter().all(|s| *s == set("fans", FanSet::Duty(40.0))), "{then:?}");
    }
}

/// A hub that is unplugged while its fans run at Candela's speed, and whose port has no
/// fans any more when it is back: they get their exit setting all the same. If the hub's
/// driver doesn't know the port then, they get it once it does.
#[test]
fn a_channel_missing_on_a_fresh_handle_gets_the_exit_setting_it_missed() {
    for strict in [false, true] {
        let rig = Rig::new("missing");
        let (rec, _) = Recorder::new(ID);
        let broken = Arc::clone(&rec.broken);
        rig.adopt(rec);
        rig.set(ID, "fans", fixed(40.0));
        tick(&rig.state);
        *broken.lock().unwrap() = Some("fans");
        rig.state.devices.stop_all();
        tick(&rig.state);
        let (mut rec, log) = Recorder::new(ID);
        rec.strict = strict;
        let channels = Arc::clone(&rec.channels);
        let all = channels.lock().unwrap().clone();
        channels.lock().unwrap().retain(|c| c.id != "fans");
        rig.adopt(rec);
        let ticks = || {
            for _ in 0..4 {
                tick(&rig.state);
            }
            taken(&log)
        };
        let left = [FanSet::Hardware, FanSet::Release].map(|s| set("fans", s));
        let nothing: &[_] = &[];
        assert_eq!(ticks(), if strict { nothing } else { &left });
        rig.set(ID, "fans", FanConfig::default());
        *channels.lock().unwrap() = all;
        assert_eq!(ticks(), if strict { &left } else { nothing });
    }
}

/// The pump is taken out of fan control just before a game's rule pauses the device: it is
/// owed its exit setting once more ([`control::SETTLED_AFTER`]), and that fails once. What
/// the worker says of the fans it did let go of then doesn't count for the pump.
#[test]
fn an_owed_exit_setting_isnt_forgotten_for_another_that_got_through() {
    let rig = Rig::new("stale_left");
    let (rec, log) = Recorder::new(ID);
    let broken = Arc::clone(&rec.broken);
    rig.adopt(rec);
    rig.set(ID, "pump", fixed(60.0));
    rig.set(ID, "fans", fixed(40.0));
    tick(&rig.state);
    rig.set(ID, "pump", FanConfig::default());
    tick(&rig.state);
    tick(&rig.state);
    taken(&log);
    pause(&rig, true);
    until(&rig, WorkerState::Paused);
    let fans = [FanSet::Hardware, FanSet::Release].map(|s| set("fans", s));
    assert_eq!(taken(&log), fans, "the worker let go of the fans, and only of them");
    *broken.lock().unwrap() = Some("pump");
    tick(&rig.state);
    assert!(taken(&log).is_empty(), "it doesn't get through");
    *broken.lock().unwrap() = None;
    for expected in [&LET_GO.map(|s| set("pump", s))[..], &[]] {
        tick(&rig.state);
        assert_eq!(taken(&log), expected);
    }
}
