use super::testing::{FAST, FakeOmen, FakeOpenRgb, FakeSmbus, Flaky, FlakyLog, Headset, Hub, SharedLog};
use super::*;
use candela_core::DeviceError;
use serde_json::json;

fn new_status() -> Arc<Mutex<WorkerStatus>> {
    Arc::new(Mutex::new(WorkerStatus::default()))
}

fn wait_until(what: &str, mut ok: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !ok() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A worker thread for `dev`, as a scan starts it.
fn spawn(
    dev: Box<dyn Device>,
    paused: bool,
    reopen: bool,
) -> (Arc<Mailbox>, Arc<Mutex<WorkerStatus>>, JoinHandle<()>) {
    let mailbox = Arc::new(Mailbox::default());
    let status = new_status();
    let shared = worker::Shared {
        mailbox: Arc::clone(&mailbox),
        status: Arc::clone(&status),
        timing: FAST,
        wake: Arc::default(),
        for_now: Arc::default(),
        still: Arc::default(),
    };
    let t = std::thread::spawn(move || worker::run(dev, shared, paused, reopen));
    (mailbox, status, t)
}

#[test]
fn worker_writes_frames_and_stops() {
    let dev = VirtualDevice::fan("t", "test");
    let last = dev.last_frame();
    let (mailbox, status, t) = spawn(Box::new(dev), false, false);
    mailbox.post_frame(vec![Rgb::new(1, 2, 3); 20]);
    wait_until("a frame", || !last.lock().unwrap().is_empty());
    assert_eq!(last.lock().unwrap()[0], Rgb::new(1, 2, 3));
    mailbox.stop();
    t.join().unwrap();
    let s = status.lock().unwrap();
    assert_eq!((s.state, s.health), (WorkerState::Stopped, Health::Off));
}

/// Frames that come at a device's own pace, a little early or late, go at once
/// (no nap of a few microseconds before each), and one that comes late doesn't
/// make the ones after it wait for good; faster ones wait, and however they come,
/// no more go out than the device's rate allows, give or take a frame.
#[test]
fn frames_keep_the_device_pace_without_napping_before_each() {
    let t0 = Instant::now();
    let ms = |v: f64| Duration::from_secs_f64(v / 1000.0);
    // Sends frames coming at `arrivals` (ms) to a device taking one every
    // `interval`, as the worker does: a nap ends 80 µs late, and a frame that
    // comes while it naps replaces the one waiting. Returns how many went out and
    // how many waited.
    let run = |interval: Duration, arrivals: &mut dyn Iterator<Item = f64>| {
        let (mut last, mut due, mut sent, mut waited, mut busy_until) = (None, None, 0, 0, t0);
        for at in arrivals {
            let now = t0 + ms(at);
            if now < busy_until {
                continue;
            }
            let start = match worker::pace(last, due, now, interval) {
                Some(wait) => {
                    waited += 1;
                    now + wait + ms(0.08)
                }
                None => now,
            };
            due = Some(worker::next_due(due, start, interval));
            last = Some(start);
            sent += 1;
            busy_until = start;
        }
        (sent, waited)
    };
    let sixty = Duration::from_secs(1) / 60;
    let frame = |k: usize| 1.0 + k as f64 * 1000.0 / 60.0;
    // The render loop's 60 frames a second, 50 µs early or late, to a 60 fps device.
    let jitter = |k: usize| if k.is_multiple_of(2) { -0.05 } else { 0.05 };
    assert_eq!(run(sixty, &mut (0..600).map(|k| frame(k) + jitter(k))), (600, 0));
    // One frame in 30 comes 5 ms late: the next two wait a little, then frames go
    // as they come again.
    let late = |k: usize| if k.is_multiple_of(30) { 5.0 } else { 0.0 };
    let (sent, waited) = run(sixty, &mut (0..600).map(|k| frame(k) + late(k)));
    assert!(sent == 600 && waited <= 40, "{sent} sent, {waited} waited");
    // Frames every millisecond, 144 a second, or in bursts: 60 a second.
    let mut flood = (0..10_000).map(f64::from);
    let mut fast = (0..1440).map(|k| f64::from(k) * 1000.0 / 144.0);
    let mut bursts = (0..100).flat_map(|b| (0..10).map(move |k| f64::from(b) * 100.0 + f64::from(k) * 0.2));
    for (name, arrivals) in [
        ("every ms", &mut flood as &mut dyn Iterator<Item = f64>),
        ("144 a second", &mut fast),
        ("bursts", &mut bursts),
    ] {
        let (sent, _) = run(sixty, arrivals);
        assert!(sent <= 602, "{name}: {sent} in 10 s");
    }
    // A device that takes 20 a second, fed 60: it waits, at 20 a second.
    let (sent, waited) = run(Duration::from_millis(50), &mut (0..600).map(|k| k as f64 * 1000.0 / 60.0));
    assert!(sent <= 202 && waited > 150, "{sent} sent, {waited} waited");
}

#[test]
fn a_cycle_reaches_a_device_that_plays_loops_and_its_status_says_so() {
    let dev = VirtualDevice::wireless_cluster("w", "Wireless", 2, false);
    let (mailbox, status, t) = spawn(Box::new(dev), false, false);
    wait_until("running", || status.lock().unwrap().state == WorkerState::Running);
    // Live frames 20 a second, which the fans can't take: the headline rate is
    // what goes out, the rest is `fed_fps`.
    let feed = std::thread::spawn({
        let mailbox = mailbox.clone();
        move || {
            for k in 0..30u8 {
                mailbox.post_frame(vec![Rgb::new(k, 0, 0); 88]);
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    });
    wait_until("a second measured", || status.lock().unwrap().fed_fps.is_some_and(|f| f > 10.0));
    feed.join().unwrap();
    let s = status.lock().unwrap().clone();
    assert!(s.fps <= 5.0 && s.fps > 0.0, "{}", s.fps);
    assert!(s.fps_avg.is_none() && s.fps_min.is_none(), "those would measure the feed");
    assert!(matches!(s.playback, Some(Playback::Live { max_fps: 5.0, reason: None, .. })), "{:?}", s.playback);
    // An exact cycle: a loop, at its own rate.
    let frames = vec![vec![Rgb::new(1, 2, 3); 88]; 80];
    mailbox.post_cycle(Ok(LightCycle { frames, period: Duration::from_secs(4), start: Instant::now(), exact: true, lap: None, unfaded: Vec::new(), shortest: Vec::new() }));
    let looping = Playback::Loop { frames: 80, period_s: 4.0, fps: 20.0, seamless: false };
    wait_until("the loop", || status.lock().unwrap().playback.as_ref() == Some(&looping));
    let json = serde_json::to_value(&*status.lock().unwrap()).unwrap();
    assert_eq!(json["playback"], json!({ "mode": "loop", "frames": 80, "period_s": 4.0, "fps": 20.0, "seamless": false }));
    assert_eq!(json["fps"], json!(20.0));
    // Why not, when it can't loop.
    mailbox.post_cycle(Err("the effect reacts to sound".into()));
    wait_until("live", || matches!(status.lock().unwrap().playback, Some(Playback::Live { .. })));
    let json = serde_json::to_value(&*status.lock().unwrap()).unwrap();
    assert_eq!(json["playback"]["mode"], json!("live"));
    assert_eq!(json["playback"]["reason"], json!("the effect reacts to sound"));
    assert_eq!(json["playback"]["max_fps"], json!(5.0));
    mailbox.stop();
    t.join().unwrap();
    // Other devices have no such fields.
    let (mailbox, status, t) = spawn(Box::new(VirtualDevice::fan("f", "Fan")), false, false);
    wait_until("running", || status.lock().unwrap().state == WorkerState::Running);
    let json = serde_json::to_value(&*status.lock().unwrap()).unwrap();
    assert!(json.get("playback").is_none() && json.get("fed_fps").is_none());
    mailbox.stop();
    t.join().unwrap();
}

#[test]
fn paused_worker_ignores_frames_until_resumed() {
    let dev = VirtualDevice::fan("t", "test");
    let last = dev.last_frame();
    let (mailbox, status, t) = spawn(Box::new(dev), true, false);
    wait_until("paused", || {
        status.lock().unwrap().state == WorkerState::Paused
    });
    mailbox.post_frame(vec![Rgb::new(9, 9, 9); 20]);
    std::thread::sleep(Duration::from_millis(50));
    assert!(
        last.lock().unwrap().is_empty(),
        "a paused device got a frame"
    );

    mailbox.post_command(Command::Resume);
    wait_until("running", || {
        status.lock().unwrap().state == WorkerState::Running
    });
    mailbox.post_frame(vec![Rgb::new(4, 5, 6); 20]);
    wait_until("a frame", || !last.lock().unwrap().is_empty());

    mailbox.post_command(Command::Pause);
    wait_until("paused again", || {
        status.lock().unwrap().state == WorkerState::Paused
    });
    last.lock().unwrap().clear();
    mailbox.post_frame(vec![Rgb::new(7, 7, 7); 20]);
    std::thread::sleep(Duration::from_millis(50));
    assert!(last.lock().unwrap().is_empty());
    mailbox.stop();
    t.join().unwrap();
    assert_eq!(status.lock().unwrap().state, WorkerState::Stopped);
}

/// Sets the device's pump managed at `duty`, as a fan tick does, and waits for the
/// answer. (A failure names the caller's line.)
#[track_caller]
fn manage_pump(mailbox: &Mailbox, duty: f32) -> FanReply {
    let (tx, rx) = mpsc::channel();
    mailbox.post_command(Command::Fans {
        sets: vec![("pump".into(), FanSet::Duty(duty))],
        exit: vec![("pump".into(), Some(FanSet::Duty(100.0)))],
        owed: false,
        reply: tx,
    });
    rx.recv_timeout(Duration::from_secs(30)).unwrap()
}

fn fans_of(log: &Mutex<FlakyLog>) -> Vec<(String, FanSet)> {
    std::mem::take(&mut log.lock().unwrap().fans)
}

fn pump(set: FanSet) -> (String, FanSet) {
    ("pump".to_string(), set)
}

/// Whenever a device takes frames again it wakes the render loop, so it gets its
/// colours at once even while nothing moves and the loop rests (otherwise only the
/// keep-alive frame, up to a second later, would bring them): when it starts,
/// starts again after a failure, is resumed after a pause and wakes after sleep.
#[test]
fn a_device_that_takes_frames_again_wakes_the_render_loop() {
    let (dev, log) = Flaky::new("test:waking");
    let wake = Arc::new(crate::render::Wake::default());
    let mailbox = Arc::new(Mailbox::default());
    let status = new_status();
    let shared = worker::Shared {
        mailbox: Arc::clone(&mailbox),
        status: Arc::clone(&status),
        timing: FAST,
        wake: Arc::clone(&wake),
        for_now: Arc::default(),
        still: Arc::default(),
    };
    let t = std::thread::spawn(move || worker::run(Box::new(dev), shared, false, false));
    let woken = |when: &str| {
        assert!(wake.wait(Duration::from_secs(3)), "the render loop wasn't woken when the device {when}");
        wake.clear();
    };
    woken("started");
    // Failing: the session ends, and starting again fails while the device refuses.
    {
        let mut l = log.lock().unwrap();
        l.fail = Some(|| DeviceError::Io("pipe".into()));
        l.fail_start = Some(|| DeviceError::Io("busy".into()));
    }
    wait_until("reconnecting", || {
        mailbox.post_frame(vec![Rgb::WHITE; 4]);
        status.lock().unwrap().health == Health::Reconnecting
    });
    wake.clear();
    assert!(!wake.wait(Duration::from_millis(150)), "starts that fail don't wake it");
    {
        let mut l = log.lock().unwrap();
        l.fail = None;
        l.fail_start = None;
    }
    woken("started again");
    mailbox.post_command(Command::Pause);
    wait_until("paused", || status.lock().unwrap().state == WorkerState::Paused);
    wake.clear();
    mailbox.post_command(Command::Resume);
    woken("was resumed");
    let (reply, asleep) = std::sync::mpsc::channel();
    mailbox.post_command(Command::Suspend { reply });
    asleep.recv_timeout(Duration::from_secs(30)).unwrap();
    wake.clear();
    mailbox.post_command(Command::Wake);
    woken("woke from sleep");
    assert!(log.lock().unwrap().starts >= 4);
    mailbox.stop();
    t.join().unwrap();
}

#[test]
fn a_failing_device_is_restarted_after_a_pause_and_counts_its_reconnects() {
    let (dev, log) = Flaky::new("test:flaky");
    let (mailbox, status, t) = spawn(Box::new(dev), false, false);
    wait_until("running", || {
        status.lock().unwrap().state == WorkerState::Running
    });
    manage_pump(&mailbox, 60.0);
    fans_of(&log);
    // Writes start failing: the errors are counted, then the session ends with the
    // pump at its exit setting, and the device is let go of.
    log.lock().unwrap().fail = Some(|| DeviceError::Io("pipe".into()));
    let mut k = 0u8;
    wait_until("reconnecting", || {
        k = k.wrapping_add(1);
        mailbox.post_frame(vec![Rgb::new(k, 0, 0); 4]);
        status.lock().unwrap().health == Health::Reconnecting
    });
    {
        let s = status.lock().unwrap();
        assert_eq!(s.state, WorkerState::Error);
        assert!(
            s.last_error.as_deref().unwrap().contains("pipe"),
            "{:?}",
            s.last_error
        );
        assert!(s.retry_at.is_some());
    }
    // Healed: started again after the pause, as the same device.
    log.lock().unwrap().fail = None;
    wait_until("running again", || {
        status.lock().unwrap().state == WorkerState::Running
    });
    let s = status.lock().unwrap().clone();
    assert_eq!((s.health, s.error.clone()), (Health::Connected, None));
    assert!(s.reconnects >= 1);
    assert!(s.last_error.is_some(), "the last error is kept");
    assert!(log.lock().unwrap().starts >= 2);
    mailbox.stop();
    t.join().unwrap();
}

/// Second fix round, point 7: while a device waits to be started again it isn't running,
/// and fan control says so: what its driver last said it steps aside for goes with the
/// rest of its status.
#[test]
fn a_device_waiting_to_start_again_steps_aside_for_nobody() {
    let (dev, log) = Flaky::new("test:aside");
    log.lock().unwrap().left_to = Some("iCUE".into());
    let (mailbox, status, t) = spawn(Box::new(dev), false, false);
    wait_until("stepping aside", || status.lock().unwrap().fans_left_to.as_deref() == Some("iCUE"));
    log.lock().unwrap().fail = Some(|| DeviceError::Io("pipe".into()));
    let mut k = 0u8;
    wait_until("waiting to start again", || {
        k = k.wrapping_add(1);
        mailbox.post_frame(vec![Rgb::new(k, 0, 0); 4]);
        status.lock().unwrap().health == Health::Reconnecting
    });
    {
        let s = status.lock().unwrap();
        assert!(s.retry_at.is_some(), "waiting");
        assert_eq!(s.fans_left_to, None);
    }
    mailbox.stop();
    t.join().unwrap();
}

/// A fan hub whose lighting still works but whose fan commands keep failing is
/// started afresh like one whose frames fail; a channel it doesn't have isn't
/// counted, since a restart wouldn't change that.
#[test]
fn failing_fan_commands_restart_the_device() {
    let (dev, log) = Flaky::new("test:fans-fail");
    let (mailbox, status, t) = spawn(Box::new(dev), false, false);
    wait_until("running", || {
        status.lock().unwrap().state == WorkerState::Running
    });
    manage_pump(&mailbox, 60.0);
    log.lock().unwrap().fail_fans = Some(|| DeviceError::Io("fan pipe".into()));
    for _ in 1..worker::MAX_FAN_ERRORS {
        let reply = manage_pump(&mailbox, 60.0);
        assert_eq!(reply.errors.len(), 1);
    }
    assert_eq!(log.lock().unwrap().starts, 1, "restarted too early");
    assert!(
        status
            .lock()
            .unwrap()
            .error
            .as_deref()
            .unwrap()
            .contains("fan pipe")
    );
    manage_pump(&mailbox, 60.0);
    wait_until("reconnecting", || {
        status.lock().unwrap().health == Health::Reconnecting
    });
    log.lock().unwrap().fail_fans = None;
    wait_until("running again", || {
        status.lock().unwrap().state == WorkerState::Running
    });
    assert_eq!(log.lock().unwrap().starts, 2);
    // Unknown channels are answered, but never end the session.
    for _ in 0..worker::MAX_FAN_ERRORS + 2 {
        let (tx, rx) = mpsc::channel();
        mailbox.post_command(Command::Fans {
            sets: vec![("nope".into(), FanSet::Duty(50.0))],
            exit: vec![("pump".into(), Some(FanSet::Duty(100.0)))],
            owed: false,
            reply: tx,
        });
        rx.recv_timeout(Duration::from_secs(30)).unwrap();
    }
    assert_eq!(log.lock().unwrap().starts, 2);
    mailbox.stop();
    t.join().unwrap();
}

/// Fourth fix round, point 3: a device whose fans are left to another program (its
/// driver says so, `fans_left_to`) isn't started afresh for failed fan requests, which
/// a restart wouldn't change: the count goes on and the error shows. Without that it is
/// restarted as before; and once it no longer says so, the next failure over the count
/// starts it afresh.
#[test]
fn a_device_whose_fans_are_left_to_another_program_isnt_restarted_for_failed_fan_requests() {
    let in_use = || DeviceError::Io("in use".into());
    // Without `left_to`: restarted as before.
    let (dev, log) = Flaky::new("test:fans-fail-here");
    let (mailbox, status, t) = spawn(Box::new(dev), false, false);
    wait_until("running", || status.lock().unwrap().state == WorkerState::Running);
    manage_pump(&mailbox, 100.0);
    log.lock().unwrap().fail_fans = Some(in_use);
    for _ in 0..worker::MAX_FAN_ERRORS {
        manage_pump(&mailbox, 100.0);
    }
    wait_until("reconnecting", || status.lock().unwrap().health == Health::Reconnecting);
    mailbox.stop();
    t.join().unwrap();

    let (dev, log) = Flaky::new("test:fans-fail-left");
    log.lock().unwrap().left_to = Some("iCUE".into());
    let (mailbox, status, t) = spawn(Box::new(dev), false, false);
    wait_until("running", || status.lock().unwrap().state == WorkerState::Running);
    manage_pump(&mailbox, 100.0);
    log.lock().unwrap().fail_fans = Some(in_use);
    for _ in 0..worker::MAX_FAN_ERRORS + 1 {
        let reply = manage_pump(&mailbox, 100.0);
        assert_eq!(reply.errors.len(), 1);
    }
    assert_eq!(log.lock().unwrap().starts, 1, "not started afresh");
    {
        let s = status.lock().unwrap();
        assert_eq!(s.state, WorkerState::Running);
        assert!(s.error.as_deref().unwrap().contains("in use"), "{:?}", s.error);
    }
    // No longer left to it, the count over: the next failure starts it afresh.
    log.lock().unwrap().left_to = None;
    manage_pump(&mailbox, 100.0);
    wait_until("reconnecting", || status.lock().unwrap().health == Health::Reconnecting);
    log.lock().unwrap().fail_fans = None;
    wait_until("running again", || status.lock().unwrap().state == WorkerState::Running);
    assert_eq!(log.lock().unwrap().starts, 2);
    mailbox.stop();
    t.join().unwrap();
}

#[test]
fn an_unplugged_device_ends_its_worker_to_be_opened_again() {
    let (dev, log) = Flaky::new("test:gone");
    let (mailbox, status, t) = spawn(Box::new(dev), false, true);
    wait_until("running", || {
        status.lock().unwrap().state == WorkerState::Running
    });
    log.lock().unwrap().fail = Some(|| DeviceError::Disconnected);
    mailbox.post_frame(vec![Rgb::WHITE; 4]);
    t.join().unwrap();
    let s = status.lock().unwrap();
    assert_eq!(
        (s.state, s.health),
        (WorkerState::Error, Health::Reconnecting)
    );
    assert_eq!(s.error.as_deref(), Some("device disconnected"));
}

#[test]
fn a_start_that_fails_is_undone() {
    // A driver may be half way when its start fails (OpenRGB: the controller is
    // in Direct mode already): `stop` puts back what it can, every time.
    let (dev, log) = Flaky::new("test:half-started");
    log.lock().unwrap().fail_start = Some(|| DeviceError::Io("busy".into()));
    let (mailbox, status, t) = spawn(Box::new(dev), true, false);
    wait_until("paused", || status.lock().unwrap().state == WorkerState::Paused);
    assert_eq!(log.lock().unwrap().stops, 0);
    mailbox.post_command(Command::Resume);
    wait_until("the failed start undone", || log.lock().unwrap().stops >= 1);
    // Started again after a pause, it fails again and is undone again.
    wait_until("the next one undone", || log.lock().unwrap().stops >= 2);
    assert_eq!(log.lock().unwrap().starts, 0);
    mailbox.stop();
    t.join().unwrap();
}

#[test]
fn a_device_that_can_be_found_again_gets_a_fresh_handle_after_failed_restarts() {
    let (dev, log) = Flaky::new("test:stuck");
    let (mailbox, status, t) = spawn(Box::new(dev), false, true);
    wait_until("running", || {
        status.lock().unwrap().state == WorkerState::Running
    });
    {
        let mut l = log.lock().unwrap();
        l.fail = Some(|| DeviceError::Io("stuck".into()));
        l.fail_start = Some(|| DeviceError::Timeout);
    }
    let feeder = {
        let mailbox = Arc::clone(&mailbox);
        std::thread::spawn(move || {
            for k in 0..200u8 {
                mailbox.post_frame(vec![Rgb::new(k, 0, 0); 4]);
                std::thread::sleep(Duration::from_millis(2));
            }
        })
    };
    t.join().unwrap();
    feeder.join().unwrap();
    let s = status.lock().unwrap().clone();
    assert_eq!(
        (s.health, s.state),
        (Health::Reconnecting, WorkerState::Error)
    );
    assert_eq!(
        s.reconnects,
        worker::MAX_RESTARTS,
        "restarted on its handle first"
    );
}

#[test]
fn a_driver_that_keeps_panicking_is_given_up_with_its_fans_handed_back() {
    let (dev, log) = Flaky::new("test:panics");
    let (mailbox, status, t) = spawn(Box::new(dev), false, false);
    wait_until("running", || {
        status.lock().unwrap().state == WorkerState::Running
    });
    manage_pump(&mailbox, 55.0);
    fans_of(&log);
    log.lock().unwrap().panic = true;
    // Each new frame panics in the driver: the worker restarts it, twice.
    let feeder = {
        let mailbox = Arc::clone(&mailbox);
        let status = Arc::clone(&status);
        std::thread::spawn(move || {
            for k in 0..400u32 {
                if status.lock().unwrap().health == Health::Failed {
                    return;
                }
                mailbox.post_frame(vec![Rgb::new((k % 255) as u8, 0, 0); 4]);
                std::thread::sleep(Duration::from_millis(5));
            }
        })
    };
    t.join().unwrap();
    feeder.join().unwrap();
    let s = status.lock().unwrap().clone();
    assert_eq!(
        (s.health, s.state, s.panics),
        (Health::Failed, WorkerState::Error, worker::MAX_PANICS)
    );
    assert!(
        s.error.as_deref().unwrap().contains("a driver bug"),
        "{:?}",
        s.error
    );
    // The first panic handed the pump back (its exit setting, then the release).
    assert_eq!(
        fans_of(&log)[..2],
        [pump(FanSet::Duty(100.0)), pump(FanSet::Release)]
    );
    assert!(log.lock().unwrap().stops >= 1);
}

#[test]
fn a_silent_fan_control_runs_the_managed_fans_at_full_speed_until_it_is_back() {
    let (dev, log) = Flaky::new("test:deadman");
    let (mailbox, status, t) = spawn(Box::new(dev), false, false);
    wait_until("running", || {
        status.lock().unwrap().state == WorkerState::Running
    });
    let reply = manage_pump(&mailbox, 60.0);
    assert!(!reply.paused);
    assert_eq!(fans_of(&log), [pump(FanSet::Duty(60.0))]);
    // Nothing from fan control for longer than the dead-man's time: full speed,
    // refreshed.
    wait_until("full speed", || log.lock().unwrap().fans.len() >= 2);
    assert!(
        fans_of(&log)
            .iter()
            .all(|f| *f == pump(FanSet::Duty(100.0)))
    );
    // Fan control is back: its duty, and no more full speed.
    manage_pump(&mailbox, 60.0);
    std::thread::sleep(FAST.deadman_refresh * 3);
    assert_eq!(fans_of(&log), [pump(FanSet::Duty(60.0))]);
    // Fan control can ask for full speed at once.
    mailbox.post_command(Command::FullSpeed);
    wait_until("full speed at once", || {
        log.lock()
            .unwrap()
            .fans
            .contains(&pump(FanSet::Duty(100.0)))
    });
    mailbox.stop();
    t.join().unwrap();
    // Stopping hands the pump back.
    assert!(fans_of(&log).ends_with(&[pump(FanSet::Duty(100.0)), pump(FanSet::Release)]));
}

/// Fan duties in percent, by channel id.
type Duties = Vec<(String, f32)>;

/// A driver that only notes duties: they go out together with the readings, or with
/// the release of the last channel.
struct Noting {
    info: DeviceInfo,
    noted: Duties,
    held: Vec<String>,
    /// What reached the device, message by message.
    sent: Arc<Mutex<Vec<Duties>>>,
}

impl Noting {
    fn send(&mut self) {
        if !self.noted.is_empty() {
            self.sent.lock().unwrap().push(std::mem::take(&mut self.noted));
        }
    }
}

impl Device for Noting {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }
    fn zones(&self) -> &[ZoneInfo] {
        &[]
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities::live(60.0)
    }
    fn start(&mut self) -> candela_core::DeviceResult<()> {
        Ok(())
    }
    fn write_frame(&mut self, _colors: &[Rgb]) -> candela_core::DeviceResult<()> {
        Ok(())
    }
    fn stop(&mut self) -> candela_core::DeviceResult<()> {
        Ok(())
    }
    fn set_fan(&mut self, channel: &str, set: FanSet) -> candela_core::DeviceResult<()> {
        self.held.retain(|c| c != channel);
        if let FanSet::Duty(d) = set {
            self.held.push(channel.into());
            self.noted.push((channel.into(), d));
        } else if self.held.is_empty() {
            self.send();
        }
        Ok(())
    }
    fn fan_readings(&mut self) -> Vec<FanReading> {
        self.send();
        Vec::new()
    }
}

#[test]
fn full_speed_and_exit_settings_reach_a_driver_that_only_notes_duties() {
    let both = |d: f32| vec![("fan".to_string(), d), ("pump".to_string(), d)];
    fn answered(m: &Mailbox, command: fn(mpsc::Sender<()>) -> Command) {
        let (tx, rx) = mpsc::channel();
        m.post_command(command(tx));
        rx.recv_timeout(Duration::from_secs(30)).unwrap();
    }
    // Every way in which the worker lets go of the fans.
    type LetGo = fn(&Mailbox);
    let ways: [(&str, LetGo); 4] = [
        ("stop", |m| m.stop()),
        ("pause", |m| m.post_command(Command::Pause)),
        ("sleep", |m| answered(m, |reply| Command::Suspend { reply })),
        ("power-off", |m| answered(m, |reply| Command::HandBackFans { reply })),
    ];
    for (way, let_go) in ways {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let dev = Noting {
            info: VirtualDevice::fan("test:noting", "Noting").info().clone(),
            noted: Vec::new(),
            held: Vec::new(),
            sent: Arc::clone(&sent),
        };
        let (mailbox, status, t) = spawn(Box::new(dev), false, false);
        wait_until("running", || {
            status.lock().unwrap().state == WorkerState::Running
        });
        let (tx, rx) = mpsc::channel();
        mailbox.post_command(Command::Fans {
            sets: both(60.0).into_iter().map(|(c, d)| (c, FanSet::Duty(d))).collect(),
            exit: both(70.0).into_iter().map(|(c, d)| (c, Some(FanSet::Duty(d)))).collect(),
            owed: false,
            reply: tx,
        });
        assert!(!rx.recv_timeout(Duration::from_secs(30)).unwrap().paused);
        assert_eq!(sent.lock().unwrap()[0], both(60.0));
        // Fan control hangs.
        wait_until("full speed", || sent.lock().unwrap().contains(&both(100.0)));
        let_go(&mailbox);
        wait_until(way, || sent.lock().unwrap().last() == Some(&both(70.0)));
        mailbox.stop();
        t.join().unwrap();
    }
}

#[test]
fn unmanaged_devices_never_get_full_speed() {
    let (dev, log) = Flaky::new("test:unmanaged");
    let (mailbox, status, t) = spawn(Box::new(dev), false, false);
    wait_until("running", || {
        status.lock().unwrap().state == WorkerState::Running
    });
    mailbox.post_command(Command::FullSpeed);
    std::thread::sleep(FAST.fan_deadman * 2);
    assert!(log.lock().unwrap().fans.is_empty());
    mailbox.stop();
    t.join().unwrap();
}

fn manager() -> DeviceManager {
    DeviceManager::with_timing(FAST)
}

#[test]
fn a_keyboard_another_program_talks_to_is_busy_however_its_driver_words_it() {
    // An opening given up for another program, as the Keychron driver says it: of the board,
    // of a 2.4 GHz receiver, and after the VIA driver tried it too. Each is tried every 15 s.
    const LATER: &str = "another program is using this keyboard, so Candela sends it nothing and opens it again later";
    let entry = candela_drivers::descriptor("keychron_qmk").and_then(|d| d.devices.first()).unwrap();
    let supported: &'static candela_drivers::SupportedDevice = Box::leak(Box::new(candela_drivers::SupportedDevice { ..*entry }));
    let m = manager();
    let busy = |why: String| {
        let detected = candela_drivers::Detected {
            supported,
            path: "hid-keyboard".into(),
            ids: ["keychron_qmk:test".into(), "keychron_qmk:test-by-port".into()],
            result: Err(why),
            rule: None,
            notes: Vec::new(),
        };
        let found = m.take_hid(vec![detected], &[], &Config::default(), &ScanKind::User);
        found.tried[0].known.as_ref().unwrap().busy
    };
    for why in [
        format!("Keychron Q6 HE 8K: {LATER}"),
        format!("Keychron Link looks like a Keychron 2.4 GHz receiver: {LATER}"),
        format!(
            "Keychron V1: the firmware has no Keychron per-key RGB protocol; update it with Keychron Launcher; as a \
             VIA keyboard: {LATER}"
        ),
    ] {
        assert!(busy(why.clone()), "{why}");
    }
    assert!(!busy("Keychron Q6 HE 8K: no reply to Keychron raw HID requests (A0) within 100 ms".into()));
}

fn manager_with_hub(settings: &DeviceSettings) -> DeviceManager {
    let manager = manager();
    manager.adopt(Box::new(Hub::new()), settings);
    manager
}

#[test]
fn sleep_hands_the_fans_back_and_waking_takes_the_device_afresh() {
    let m = manager();
    let (dev, log) = Flaky::new("test:sleepy");
    m.adopt(Box::new(dev), &DeviceSettings::default());
    wait_until("running", || {
        m.snapshot()[0].status.state == WorkerState::Running
    });
    let tick = |duty: f32| {
        let request = FanRequest {
            device: "test:sleepy".into(),
            sets: vec![("pump".into(), FanSet::Duty(duty))],
            exit: vec![("pump".into(), Some(FanSet::Duty(100.0)))],
            owed: false,
        };
        m.fan_tick(vec![request], Duration::from_secs(1))
            .remove(0)
            .1
            .unwrap()
    };
    assert!(!tick(60.0).paused);
    fans_of(&log);
    m.suspend_all(Duration::from_secs(1));
    assert_eq!(
        fans_of(&log),
        [pump(FanSet::Duty(100.0)), pump(FanSet::Release)]
    );
    // Asleep: no fan commands, no frames, no stop (the lights stay as they are).
    assert!(tick(60.0).paused);
    m.post_frame(0, vec![Rgb::WHITE; 4]);
    std::thread::sleep(Duration::from_millis(30));
    {
        let l = log.lock().unwrap();
        assert_eq!((l.frames, l.stops, l.starts), (0, 0, 1));
    }
    m.wake_all();
    wait_until("started again", || log.lock().unwrap().starts == 2);
    assert_eq!(log.lock().unwrap().stops, 1, "stopped, then started");
    assert!(!tick(55.0).paused);
    assert_eq!(fans_of(&log), [pump(FanSet::Duty(55.0))]);
    m.post_frame(0, vec![Rgb::WHITE; 4]);
    wait_until("frames again", || log.lock().unwrap().frames == 1);
    m.stop_all();
}

#[test]
fn fans_are_handed_back_first_and_stay_handed_back() {
    let m = manager();
    let (dev, log) = Flaky::new("test:bye");
    m.adopt(Box::new(dev), &DeviceSettings::default());
    wait_until("running", || {
        m.snapshot()[0].status.state == WorkerState::Running
    });
    let request = || FanRequest {
        device: "test:bye".into(),
        sets: vec![("pump".into(), FanSet::Duty(60.0))],
        exit: vec![("pump".into(), Some(FanSet::Duty(100.0)))],
        owed: false,
    };
    m.fan_tick(vec![request()], Duration::from_secs(1));
    fans_of(&log);
    m.hand_back_fans(Duration::from_secs(1));
    assert_eq!(
        fans_of(&log),
        [pump(FanSet::Duty(100.0)), pump(FanSet::Release)]
    );
    assert_eq!(
        log.lock().unwrap().stops,
        0,
        "the lighting is handed back later"
    );
    // A fan tick that comes after takes nothing back.
    assert!(
        m.fan_tick(vec![request()], Duration::from_secs(1))[0]
            .1
            .as_ref()
            .unwrap()
            .paused
    );
    m.stop_all();
    assert!(fans_of(&log).is_empty());
    assert_eq!(log.lock().unwrap().stops, 1);
}

#[test]
fn stopping_waits_a_bounded_time_for_a_worker() {
    let m = manager();
    let (dev, log) = Flaky::new("test:slow");
    log.lock().unwrap().slow_stop = Some(Duration::from_secs(2));
    m.adopt(Box::new(dev), &DeviceSettings::default());
    wait_until("running", || {
        m.snapshot()[0].status.state == WorkerState::Running
    });
    let t0 = Instant::now();
    m.stop_all();
    assert!(t0.elapsed() < Duration::from_secs(1), "{:?}", t0.elapsed());
}

#[test]
fn a_device_that_fails_each_time_it_is_opened_waits_longer_then_is_given_up() {
    let m = manager();
    let ids = HashSet::from([(0x0cf2, 0xa102)]);
    // A scan finds it (`user`: the user's scan): it opens, but never starts, so
    // every handle fails its restarts and is let go of.
    let scan = |user: bool| {
        let (dev, log) = Flaky::new("test:loop");
        log.lock().unwrap().fail_start = Some(|| DeviceError::Timeout);
        let found = Found {
            device: Box::new(dev),
            source: DeviceSource::Hid,
            origin: Origin::Hid {
                path: "/dev/hidraw7".into(),
                ids: (0x0cf2, 0xa102),
                experimental: true,
                rule: None,
            },
        };
        m.settle(vec![found], &Config::default(), user, &HashMap::new(), None, &mut Vec::new())
    };
    let let_go = || wait_until("the handle let go", || !m.lock()[0].running());
    let status = || m.snapshot()[0].status.clone();
    assert!(scan(false));
    let_go();
    // The first one is opened again as soon as it is there.
    assert_eq!(status().health, Health::Reconnecting);
    assert!(m.reconnect_due(Instant::now(), &ids, false));
    assert!(scan(false));
    let_go();
    // The next ones wait, longer each time; meanwhile scans leave it alone.
    let wait = status().retry_in_s.expect("a pause");
    assert!(wait > 0.0 && wait <= FAST.restart_max.as_secs_f32(), "{wait}");
    assert!(!m.reconnect_due(Instant::now(), &ids, false));
    assert!(!scan(false), "held off");
    assert!(!m.lock()[0].running());
    wait_until("due", || m.reconnect_due(Instant::now(), &ids, false));
    assert!(scan(false));
    let_go();
    let wait = status().retry_in_s.expect("a pause");
    assert!(wait > FAST.restart_max.as_secs_f32(), "{wait}");
    wait_until("due", || m.reconnect_due(Instant::now(), &ids, false));
    assert!(scan(false));
    let_go();
    // The fourth in a row: given up, with a note, until the user scans.
    let s = status();
    assert_eq!((s.health, s.retry_in_s), (Health::Failed, None));
    let error = s.error.unwrap_or_default();
    assert!(error.contains("4 times in a row") && error.contains("timed out"), "{error}");
    assert!(!m.reconnect_due(Instant::now() + Duration::from_secs(60), &ids, false));
    assert!(!scan(false), "automatic scans leave it alone");
    assert!(scan(true), "a user's scan tries again");
    let_go();
    assert_eq!(status().health, Health::Reconnecting, "counting afresh");
    assert!(m.reconnect_due(Instant::now(), &ids, false));
    m.stop_all();
}

/// A device Candela gave up gets one more try after a sleep, not at once; if it
/// doesn't open then, it is given up again.
#[test]
fn devices_given_up_get_one_more_try_after_a_sleep_one_after_another() {
    let m = manager();
    let ids = HashSet::from([(0x0cf2, 0xa102)]);
    for _ in 0..4 {
        wait_until("due", || m.lock().is_empty() || m.reconnect_due(Instant::now(), &ids, false));
        assert!(closes_at_a_timeout(&m, "test:back", false));
        wait_until("the handle let go", || !m.lock()[0].running());
    }
    assert_eq!(m.snapshot()[0].status.health, Health::Failed);
    m.wake_all();
    let s = m.snapshot()[0].status.clone();
    assert_eq!(s.health, Health::Reconnecting);
    assert!(!m.reconnect_due(Instant::now(), &ids, false), "not at once");
    assert!(m.reconnect_due(Instant::now() + WAKE_TRY_EVERY, &ids, false));
    // It isn't there when its try comes: given up again, and no more tries.
    std::thread::sleep(WAKE_TRY_EVERY);
    assert!(!m.settle(Vec::new(), &Config::default(), false, &HashMap::new(), None, &mut Vec::new()));
    assert_eq!(m.snapshot()[0].status.health, Health::Failed);
    assert!(!m.reconnect_due(Instant::now() + Duration::from_secs(600), &ids, false));
    // After the next sleep it is there, and runs.
    m.wake_all();
    std::thread::sleep(WAKE_TRY_EVERY);
    assert!(m.reconnect_due(Instant::now(), &ids, false));
    assert!(closes_at_a_timeout(&m, "test:back", true));
    wait_until("running", || m.snapshot()[0].status.state == WorkerState::Running);
    m.stop_all();
}

/// A device Candela gave up is opened again once it was unplugged and is back.
#[test]
fn a_device_given_up_is_opened_again_once_replugged() {
    let m = manager();
    let ids = HashSet::from([(0x0cf2, 0xa102)]);
    for _ in 0..4 {
        wait_until("due", || m.lock().is_empty() || m.reconnect_due(Instant::now(), &ids, false));
        assert!(closes_at_a_timeout(&m, "test:back", false));
        wait_until("the handle let go", || !m.lock()[0].running());
    }
    assert_eq!(m.snapshot()[0].status.health, Health::Failed);
    // Still plugged in: it stays given up.
    let later = Instant::now() + Duration::from_secs(600);
    m.mark_vanished(&HashSet::from(["/dev/hidraw9".to_string()]));
    assert!(!m.reconnect_due(later, &ids, false));
    // Unplugged, and back.
    m.mark_vanished(&HashSet::new());
    assert!(!m.reconnect_due(Instant::now(), &HashSet::new(), false), "while it is gone");
    assert!(m.reconnect_due(Instant::now(), &ids, false));
    assert!(closes_at_a_timeout(&m, "test:back", true));
    wait_until("running", || m.snapshot()[0].status.state == WorkerState::Running);
    assert_eq!(m.snapshot()[0].status.cycles, 0, "counting afresh");
    m.stop_all();
}

/// Two devices of one model that report the same serial number: both are driven, the
/// first under the serial's id, the other with its USB port added, and both say so.
#[test]
fn a_second_device_with_the_same_serial_number_is_told_apart_by_its_port() {
    let m = manager();
    let hid = |path: &str| {
        let mut dev = Flaky::new("test:twin").0;
        dev.locate(path);
        Found {
            device: Box::new(dev) as Box<dyn Device>,
            source: DeviceSource::Hid,
            origin: Origin::Hid {
                path: path.into(),
                ids: (0x0cf2, 0xa102),
                experimental: true,
                rule: None,
            },
        }
    };
    let scan = |found: Vec<Found>| {
        let mut notes = Vec::new();
        m.settle(found, &Config::default(), true, &HashMap::new(), None, &mut notes);
        notes
    };
    // Paths that don't exist: the port is the path then.
    let (one, two) = ("/dev/no-such-hid-1", "/dev/no-such-hid-2");
    let second = twin::id("test:twin", two);
    assert_eq!(second, twin::id("test:twin", two), "the same after a restart");
    assert!(scan(vec![hid(one), hid(two)]).is_empty());
    let ids = |m: &DeviceManager| m.snapshot().into_iter().map(|d| d.info.id).collect::<Vec<_>>();
    assert_eq!(ids(&m), ["test:twin".to_string(), second.clone()], "the first keeps its id");
    for d in m.snapshot() {
        assert!(d.caps.notes.contains(&twin::note(&d.info.name)), "{:?}", d.caps.notes);
    }
    // The second one found alone, while the first runs, is told apart too; the same
    // one again changes nothing.
    wait_until("running", || m.snapshot().iter().all(|d| d.status.state == WorkerState::Running));
    assert!(scan(vec![hid(two)]).is_empty());
    assert!(scan(vec![hid(one)]).is_empty());
    assert_eq!(ids(&m), ["test:twin".to_string(), second]);
    m.stop_all();
}

/// Twins whose port id the settings know keep their ids whatever order the system lists
/// them in, also one found alone; in one run an id given out stays too.
#[test]
fn twins_keep_their_ids_in_any_order_and_alone() {
    let hid = |path: &str| {
        let mut dev = Flaky::new("test:twin").0;
        dev.locate(path);
        Found {
            device: Box::new(dev) as Box<dyn Device>,
            source: DeviceSource::Hid,
            origin: Origin::Hid { path: path.into(), ids: (0x0cf2, 0xa102), experimental: true, rule: None },
        }
    };
    let (one, two) = ("/dev/no-such-hid-1", "/dev/no-such-hid-2");
    let second = twin::id("test:twin", two);
    let mut cfg = Config::default();
    cfg.devices.insert(second.clone(), Default::default());
    let by_place = |m: &DeviceManager| {
        let mut ids: Vec<(String, String)> = m.snapshot().into_iter().map(|d| (d.info.location, d.info.id)).collect();
        ids.sort();
        ids
    };
    let both = vec![(one.to_string(), "test:twin".to_string()), (two.to_string(), second.clone())];
    for paths in [vec![one, two], vec![two, one], vec![two]] {
        let m = manager();
        let mut notes = Vec::new();
        m.settle(paths.iter().map(|p| hid(p)).collect(), &cfg, true, &HashMap::new(), None, &mut notes);
        let want: Vec<_> = both.iter().filter(|(at, _)| paths.contains(&at.as_str())).cloned().collect();
        assert_eq!(by_place(&m), want, "{paths:?}");
        m.stop_all();
    }
    // Without the settings: the first found keeps the id, and in this run the two keep
    // theirs when listed the other way round.
    let m = manager();
    let mut notes = Vec::new();
    m.settle(vec![hid(one), hid(two)], &Config::default(), true, &HashMap::new(), None, &mut notes);
    assert_eq!(by_place(&m), both);
    wait_until("running", || m.snapshot().iter().all(|d| d.status.state == WorkerState::Running));
    m.settle(vec![hid(two), hid(one)], &Config::default(), true, &HashMap::new(), None, &mut notes);
    assert_eq!(by_place(&m), both);
    m.stop_all();
}

/// A twin without a setting of its own keeps its id over a restart: the ids given out
/// go into the settings, saved and read again, and the next start, with the list the
/// other way round, gives out the same ones.
#[test]
fn twins_without_settings_keep_their_ids_over_a_restart() {
    let hid = |path: &str| {
        let mut dev = Flaky::new("test:twin").0;
        dev.locate(path);
        Found {
            device: Box::new(dev) as Box<dyn Device>,
            source: DeviceSource::Hid,
            origin: Origin::Hid { path: path.into(), ids: (0x0cf2, 0xa102), experimental: true, rule: None },
        }
    };
    let (one, two) = ("/dev/no-such-hid-1", "/dev/no-such-hid-2");
    let by_place = |m: &DeviceManager| {
        let mut ids: Vec<(String, String)> = m.snapshot().into_iter().map(|d| (d.info.location, d.info.id)).collect();
        ids.sort();
        ids
    };
    let mut notes = Vec::new();
    let first = manager();
    first.settle(vec![hid(one), hid(two)], &Config::default(), true, &HashMap::new(), None, &mut notes);
    let ids = by_place(&first);
    assert_eq!(first.twin_ids(), BTreeSet::from([twin::id("test:twin", two)]));
    let cfg = Config { twins: first.twin_ids(), ..Config::default() };
    first.stop_all();
    let cfg: Config = serde_json::from_value(serde_json::to_value(&cfg).unwrap()).unwrap();
    assert!(cfg.devices.is_empty() && cfg.fans.is_empty(), "nothing else in the settings");
    let again = manager();
    again.settle(vec![hid(two), hid(one)], &cfg, true, &HashMap::new(), None, &mut notes);
    assert_eq!(by_place(&again), ids);
    again.stop_all();
    // Without twins the settings stay as they were: nothing is written for them.
    let text = serde_json::to_value(Config::default()).unwrap();
    assert!(text.get("twins").is_none(), "{text}");
}

/// Each twin's id, by its port and by what is known, in [`twin::assign`] alone.
#[test]
fn a_known_port_id_is_kept_and_only_an_unknown_one_becomes_the_plain_id() {
    let seen = |paths: &[&str]| -> Vec<(String, String, Option<String>)> {
        paths.iter().map(|p| ("hub".to_string(), p.to_string(), Some(p.to_string()))).collect()
    };
    let (a, b) = ("/dev/no-such-a", "/dev/no-such-b");
    let port_b = twin::id("hub", b);
    let nothing = |_: &str, _: &str| false;
    assert_eq!(twin::assign(&seen(&[a, b]), nothing, |_| false, nothing), [Some("hub".into()), Some(port_b.clone())]);
    let kb = port_b.clone();
    let knows_b = move |port: &str| port == kb;
    assert_eq!(twin::assign(&seen(&[b, a]), nothing, &knows_b, nothing), [Some(port_b.clone()), Some("hub".into())]);
    assert_eq!(twin::assign(&seen(&[b]), nothing, &knows_b, nothing), [Some(port_b.clone())]);
    assert_eq!(twin::assign(&seen(&[a]), nothing, &knows_b, nothing), [None], "one alone, not a known twin, is just itself");
    // Not a HID device of Candela's own drivers: never a twin.
    let other = vec![("hub".to_string(), a.to_string(), None), ("hub".to_string(), b.to_string(), None)];
    assert_eq!(twin::assign(&other, nothing, |_| true, |_, _| true), [None, None]);
    // Known as the plain one by its place: it keeps the id, found second or alone.
    let pa = twin::id("hub", a);
    let at_a = move |_: &str, port: &str| port == pa;
    assert_eq!(twin::assign(&seen(&[b, a]), nothing, |_| false, &at_a), [Some(port_b.clone()), Some("hub".into())]);
    assert_eq!(twin::assign(&seen(&[a]), nothing, |_| false, &at_a), [None]);
}

/// The presence check asks hidapi, which opens every HID device on Windows, only
/// when the interfaces listed there changed, or once more after it missed one.
#[test]
fn the_presence_check_enumerates_again_only_when_the_listed_interfaces_changed() {
    let mut seen = HidSeen::default();
    let mut asked = 0;
    let mut read = |seen: &mut HidSeen, listed: Option<&[&str]>, found: &[&str]| {
        let set = |l: &[&str]| l.iter().map(|p| p.to_string()).collect::<BTreeSet<_>>();
        let p = seen.read(listed.map(set), Vec::new(), |_, _| {
            asked += 1;
            Presence {
                paths: set(found).into_iter().collect(),
                ..Default::default()
            }
        });
        (asked, p.paths.len())
    };
    assert_eq!(read(&mut seen, Some(&["a", "b"]), &["a", "b"]), (1, 2));
    assert_eq!(read(&mut seen, Some(&["a", "b"]), &[]), (1, 2), "nothing changed");
    // Unplugged, then plugged in but not ready at the first reading.
    assert_eq!(read(&mut seen, Some(&["a"]), &["a"]), (2, 1));
    assert_eq!(read(&mut seen, Some(&["a", "b"]), &["a"]), (3, 1));
    assert_eq!(read(&mut seen, Some(&["a", "b"]), &["a", "b"]), (4, 2), "asked once more");
    assert_eq!(read(&mut seen, Some(&["a", "b"]), &[]), (4, 2));
    // One that can never be opened doesn't bring a reading every time.
    assert_eq!(read(&mut seen, Some(&["a", "c"]), &["a"]), (5, 1));
    assert_eq!(read(&mut seen, Some(&["a", "c"]), &["a"]), (6, 1));
    assert_eq!(read(&mut seen, Some(&["a", "c"]), &["a"]), (6, 1));
    // No list (Linux): every time.
    assert_eq!(read(&mut seen, None, &["a"]), (7, 1));
    assert_eq!(read(&mut seen, None, &["a"]), (8, 1));
}

/// A device whose handles kept ending waits out a pause; unplugged meanwhile, it
/// is opened as soon as it is back and counts afresh.
#[test]
fn a_device_waiting_after_handles_ended_is_opened_at_once_once_replugged() {
    let m = manager();
    let ids = HashSet::from([(0x0cf2, 0xa102)]);
    let scan = || {
        let (dev, log) = Flaky::new("test:replug");
        log.lock().unwrap().fail_start = Some(|| DeviceError::Timeout);
        let found = Found {
            device: Box::new(dev),
            source: DeviceSource::Hid,
            origin: Origin::Hid {
                path: "/dev/hidraw8".into(),
                ids: (0x0cf2, 0xa102),
                experimental: true,
                rule: None,
            },
        };
        m.settle(vec![found], &Config::default(), false, &HashMap::new(), None, &mut Vec::new())
    };
    let let_go = || wait_until("the handle let go", || !m.lock()[0].running());
    assert!(scan());
    let_go();
    assert!(scan());
    let_go();
    assert!(!m.reconnect_due(Instant::now(), &ids, false), "a pause");
    // Still there: the pause stays.
    m.mark_vanished(&HashSet::from(["/dev/hidraw8".to_string()]));
    assert!(!m.reconnect_due(Instant::now(), &ids, false));
    // Unplugged: due as soon as it is back, not while it is gone.
    m.mark_vanished(&HashSet::new());
    assert!(m.reconnect_due(Instant::now(), &ids, false));
    assert!(!m.reconnect_due(Instant::now(), &HashSet::new(), false));
    assert_eq!(m.snapshot()[0].status.retry_in_s.unwrap_or(0.0), 0.0, "no pause left");
    m.stop_all();
}

/// A device opened afresh for `m` as a scan does, whose handle closes at a write
/// that timed out, as every HID handle does on Windows.
fn closes_at_a_timeout(m: &DeviceManager, id: &str, starts: bool) -> bool {
    let (dev, log) = Flaky::new(id);
    {
        let mut l = log.lock().unwrap();
        l.times_out = true;
        if !starts {
            l.fail_start = Some(|| DeviceError::Disconnected);
        }
    }
    let found = Found {
        device: Box::new(dev),
        source: DeviceSource::Hid,
        origin: Origin::Hid {
            path: "/dev/hidraw9".into(),
            ids: (0x0cf2, 0xa102),
            experimental: true,
            rule: None,
        },
    };
    m.settle(vec![found], &Config::default(), false, &HashMap::new(), None, &mut Vec::new())
}

/// A handle that closed at a write that timed out is no failing device: it is
/// never given up (its fans would stay at their last speed), and one that ran
/// well before is opened again at once each time.
#[test]
fn a_device_whose_writes_time_out_is_opened_afresh_and_never_given_up() {
    let m = manager();
    let ids = HashSet::from([(0x0cf2, 0xa102)]);
    let fail = || {
        wait_until("running", || m.snapshot()[0].status.state == WorkerState::Running);
        for shade in 1..40 {
            m.post_frame(0, vec![Rgb::new(shade, 0, 0); 4]);
            std::thread::sleep(Duration::from_millis(3));
            if !m.lock()[0].running() {
                return;
            }
        }
        wait_until("the handle let go", || !m.lock()[0].running());
    };
    for round in 1..=6 {
        wait_until("due", || m.lock().is_empty() || m.reconnect_due(Instant::now(), &ids, false));
        assert!(closes_at_a_timeout(&m, "test:closes", true), "{round}");
        fail();
        let s = m.snapshot()[0].status.clone();
        assert_eq!(s.health, Health::Reconnecting, "round {round}");
        assert!(s.error.unwrap_or_default().contains("timed out"));
        // The pauses grow to the longest one.
        let pause = [0.0, 1.0, 2.0, 4.0, 4.0, 4.0][round - 1] * FAST.restart_max.as_secs_f32();
        assert!(s.retry_in_s.unwrap_or_default() <= pause, "round {round}: {:?}", s.retry_in_s);
    }
    // An unplugged device (no write timed out) is still given up after four.
    m.stop_all();
    let m = manager();
    for _ in 0..4 {
        wait_until("due", || m.lock().is_empty() || m.reconnect_due(Instant::now(), &ids, false));
        assert!(closes_at_a_timeout(&m, "test:gone", false));
        wait_until("the handle let go", || !m.lock()[0].running());
    }
    assert_eq!(m.snapshot()[0].status.health, Health::Failed);
    m.stop_all();
}

#[test]
fn a_handle_that_ran_well_before_a_write_timed_out_is_replaced_at_once_each_time() {
    let timing = Timing { healthy_after: Duration::from_millis(60), ..FAST };
    let m = DeviceManager::with_timing(timing);
    let ids = HashSet::from([(0x0cf2, 0xa102)]);
    for round in 1..=3 {
        assert!(closes_at_a_timeout(&m, "test:well", true));
        wait_until("running", || m.snapshot()[0].status.state == WorkerState::Running);
        // A sixth of `healthy_after`, and not all of it.
        std::thread::sleep(Duration::from_millis(12));
        wait_until("the handle let go", || {
            m.post_frame(0, vec![Rgb::WHITE; 4]);
            std::thread::sleep(Duration::from_millis(5));
            m.post_frame(0, vec![Rgb::BLACK; 4]);
            !m.lock()[0].running()
        });
        assert!(m.reconnect_due(Instant::now(), &ids, false), "round {round}");
    }
    m.stop_all();
}

/// A frame that repeats the last good one goes out again after one that failed:
/// the device may show part of the failed one.
#[test]
fn a_frame_after_a_failed_one_goes_out_even_if_it_repeats_the_last_good_one() {
    let m = manager();
    let (dev, log) = Flaky::new("test:partial");
    m.adopt(Box::new(dev), &DeviceSettings::default());
    wait_until("running", || m.snapshot()[0].status.state == WorkerState::Running);
    let frames = || log.lock().unwrap().frames;
    m.post_frame(0, vec![Rgb::WHITE; 4]);
    wait_until("written", || frames() == 1);
    log.lock().unwrap().fail = Some(|| DeviceError::Io("x".into()));
    m.post_frame(0, vec![Rgb::BLACK; 4]);
    wait_until("failed", || m.snapshot()[0].status.error.is_some());
    log.lock().unwrap().fail = None;
    m.post_frame(0, vec![Rgb::WHITE; 4]);
    let t0 = Instant::now();
    wait_until("written again", || frames() == 2);
    // At once, not with the resend half a second later.
    assert!(t0.elapsed() < Duration::from_millis(300), "{:?}", t0.elapsed());
    m.stop_all();
}

/// While the PC goes to sleep no setting and no read reaches a device, and a
/// headset's isn't called kept: its driver never heard of it. A paused device
/// isn't read either, nor is what it keeps itself written.
#[test]
fn settings_and_refreshes_stay_away_from_a_sleeping_or_paused_device() {
    let m = manager();
    let headset = Headset::new();
    let sent = Arc::clone(&headset.sent);
    let id = headset.info().id.clone();
    m.adopt(Box::new(headset), &DeviceSettings::default());
    wait_until("running", || m.snapshot()[0].status.state == WorkerState::Running);
    m.suspend_all(Duration::from_secs(1));
    for key in ["sidetone", "auto_off"] {
        assert_eq!(m.set_option(&id, key, Some(json!(5)), false).unwrap_err(), "the PC is going to sleep");
    }
    assert!(m.refresh(&id).is_err());
    assert!(sent.lock().unwrap().is_empty());
    m.wake_all();
    m.set_paused(&BTreeSet::from([id.clone()]));
    wait_until("paused", || m.snapshot()[0].status.state == WorkerState::Paused);
    assert!(m.refresh(&id).unwrap_err().contains("paused"));
    assert!(m.set_option(&id, "auto_off", Some(json!(5)), false).unwrap_err().contains("paused"));
    assert!(sent.lock().unwrap().is_empty());
    m.set_paused(&BTreeSet::new());
    wait_until("running", || m.snapshot()[0].status.state == WorkerState::Running);
    m.set_option(&id, "auto_off", Some(json!(5)), false).unwrap();
    m.stop_all();
}

/// The battery level that comes in while a device runs is shown, and a setting
/// changed on the device itself.
#[test]
fn what_changes_on_a_device_by_itself_is_shown() {
    let m = manager();
    let hub = Hub::new();
    let read = Arc::clone(&hub.reads_itself);
    let id = hub.info().id.clone();
    m.adopt(Box::new(hub), &DeviceSettings::default());
    wait_until("running", || m.snapshot()[0].status.state == WorkerState::Running);
    assert_eq!(m.snapshot()[0].battery, None);
    read.store(true, Ordering::SeqCst);
    wait_until("the battery", || m.snapshot()[0].battery.is_some_and(|b| b.percent == 64));
    let dpi = |m: &DeviceManager| m.snapshot()[0].options.iter().find(|o| o.key == "dpi").unwrap().value.clone();
    assert_eq!(dpi(&m), json!(5.0));
    // A change made in Candela isn't taken back by an older look.
    m.set_option(&id, "dpi", Some(json!(8)), false).unwrap();
    assert_eq!(dpi(&m), json!(8.0));
    std::thread::sleep(Duration::from_millis(1200));
    assert_eq!(dpi(&m), json!(8.0));
    m.stop_all();
}

/// What a driver says when its device stopped taking commands (a Corsair Lighting
/// Node whose writes time out).
fn hung() -> DeviceError {
    DeviceError::NotAnswering("The Flaky stopped answering. Unplug it to reset it.".into())
}

/// A device whose driver finds it no longer takes commands is let go of at once,
/// not after errors in a row: nothing more is written, it shows as not answering
/// with what its driver says to do, and one that can be found again isn't started
/// again on its handle but waits for its pause.
#[test]
fn a_device_that_stopped_answering_is_let_go_of_at_once() {
    let (dev, log) = Flaky::new("test:hung");
    let (mailbox, status, t) = spawn(Box::new(dev), false, true);
    wait_until("running", || {
        status.lock().unwrap().state == WorkerState::Running
    });
    manage_pump(&mailbox, 60.0);
    log.lock().unwrap().fail = Some(hung);
    mailbox.post_frame(vec![Rgb::new(1, 0, 0); 4]);
    // The worker ends: a fresh handle is opened after the pause.
    t.join().unwrap();
    let s = status.lock().unwrap().clone();
    assert_eq!((s.health, s.state), (Health::NotAnswering, WorkerState::Error));
    assert_eq!(s.error.as_deref(), Some("The Flaky stopped answering. Unplug it to reset it."));
    assert_eq!(s.stuck, 1);
    let wait = s.retry_at.unwrap().saturating_duration_since(Instant::now());
    assert!(wait > Duration::ZERO && wait <= FAST.not_answering, "{wait:?}");
    let l = log.lock().unwrap();
    assert_eq!((l.frames, l.starts), (0, 1), "one failed frame, no restart");
    assert_eq!(l.stops, 1, "let go of once (its driver sends nothing then)");
}

/// A device that can't be opened afresh (it doesn't reopen) is started again on
/// its handle, but only after the growing pauses, and runs as before once it
/// answers again.
#[test]
fn a_device_that_stopped_answering_is_tried_again_after_growing_pauses() {
    let (dev, log) = Flaky::new("test:hung-here");
    log.lock().unwrap().fail_start = Some(hung);
    let (mailbox, status, t) = spawn(Box::new(dev), false, false);
    wait_until("tried twice", || status.lock().unwrap().stuck >= 2);
    {
        let s = status.lock().unwrap();
        assert_eq!(s.health, Health::NotAnswering);
        let wait = s.retry_at.unwrap().saturating_duration_since(Instant::now());
        assert!(wait > FAST.not_answering, "the second pause is longer: {wait:?}");
    }
    log.lock().unwrap().fail_start = None;
    wait_until("running again", || {
        status.lock().unwrap().state == WorkerState::Running
    });
    let s = status.lock().unwrap().clone();
    assert_eq!((s.health, s.error, s.stuck), (Health::Connected, None, 0));
    mailbox.stop();
    t.join().unwrap();
}

#[test]
fn the_pauses_before_a_device_that_stopped_answering_grow_to_ten_minutes() {
    let first = Timing::NORMAL.not_answering;
    let pauses: Vec<u64> = (1..=6).map(|n| worker::not_answering_pause(first, n).as_secs()).collect();
    assert_eq!(pauses, [30, 120, 300, 600, 600, 600]);
}

/// A device closed as not answering is left alone by automatic scans until its
/// pause is over, then opened again while its hardware is there; unplugged
/// meanwhile (which resets it), it is opened as soon as it is back.
#[test]
fn a_device_that_stopped_answering_waits_unless_it_was_unplugged() {
    let mut slow = FAST;
    slow.not_answering = Duration::from_secs(30);
    let m = DeviceManager::with_timing(slow);
    let (dev, log) = Flaky::new("test:node");
    log.lock().unwrap().fail_start = Some(hung);
    let origin = Origin::Hid {
        path: "/dev/hidraw5".into(),
        ids: (0x1b1c, 0x0c0b),
        experimental: true,
        rule: None,
    };
    m.adopt_as(Box::new(dev), &DeviceSettings::default(), origin);
    wait_until("not answering", || {
        let s = m.snapshot()[0].status.clone();
        s.health == Health::NotAnswering && !m.lock()[0].running()
    });
    let snap = m.snapshot()[0].status.clone();
    let wait = snap.retry_in_s.unwrap();
    assert!(wait > 25.0 && wait <= 30.0, "{wait}");
    let ids = HashSet::from([(0x1b1c, 0x0c0b)]);
    let present = HashSet::from(["/dev/hidraw5".to_string()]);
    let now = Instant::now();
    assert!(!m.reconnect_due(now, &ids, false), "not before its pause is over");
    assert!(lock_status(&m.lock()[0].status).holds_off(now));
    // Still plugged in: nothing changes.
    m.mark_vanished(&present);
    assert!(!m.reconnect_due(Instant::now(), &ids, false));
    // Unplugged: due as soon as it is back.
    m.mark_vanished(&HashSet::new());
    assert!(!lock_status(&m.lock()[0].status).holds_off(Instant::now()));
    assert!(m.reconnect_due(Instant::now(), &ids, false));
    assert!(!m.reconnect_due(Instant::now(), &HashSet::new(), false), "not while it is gone");
    m.stop_all();
}

/// One that stopped answering and can't be opened once its pause is over (an iCUE
/// LINK hub that still says nothing) is looked for again after growing pauses, not
/// at every look; unplugged, it isn't held back.
#[test]
fn a_device_that_stopped_answering_and_isnt_opened_waits_between_scans() {
    let m = manager();
    let (dev, log) = Flaky::new("test:hub");
    log.lock().unwrap().fail_start = Some(hung);
    let origin = Origin::Hid {
        path: "/dev/hidraw6".into(),
        ids: (0x1b1c, 0x0c3f),
        experimental: true,
        rule: None,
    };
    m.adopt_as(Box::new(dev), &DeviceSettings::default(), origin);
    let ids = HashSet::from([(0x1b1c, 0x0c3f)]);
    wait_until("due", || !m.lock()[0].running() && m.reconnect_due(Instant::now(), &ids, false));
    let scan = |present: &HashSet<String>| {
        m.settle(Vec::new(), &Config::default(), false, &HashMap::new(), Some(present), &mut Vec::new());
        m.reconnect_due(Instant::now(), &ids, false)
    };
    assert!(scan(&HashSet::new()), "unplugged: due as soon as it is back");
    assert!(!scan(&HashSet::from(["/dev/hidraw6".to_string()])), "still there: a pause");
    let s = m.snapshot()[0].status.clone();
    assert_eq!(s.health, Health::NotAnswering);
    assert!(s.retry_in_s.unwrap() > 1.0);
    m.stop_all();
}

/// The beta.21 test VM: unplugging an open Commander Pro a second time in a row
/// made it wait 30 s after it was back. An unplug the USB list confirms isn't a
/// failure: each time it is opened as soon as it is back.
#[test]
fn an_open_device_unplugged_again_and_again_is_opened_at_once_each_time() {
    let m = manager();
    let ids = HashSet::from([(0x0cf2, 0xa103)]);
    let path = "/dev/hidraw9".to_string();
    let scan = || {
        let (dev, _log) = Flaky::new("test:replug-open");
        let found = Found {
            device: Box::new(dev),
            source: DeviceSource::Hid,
            origin: Origin::Hid { path: path.clone(), ids: (0x0cf2, 0xa103), experimental: true, rule: None },
        };
        m.settle(vec![found], &Config::default(), false, &HashMap::new(), None, &mut Vec::new())
    };
    for round in 1..=3 {
        assert!(scan(), "round {round}: opened");
        wait_until("running", || m.snapshot()[0].status.state == WorkerState::Running);
        // Back on the list, as the look after plugging it in sees it.
        m.mark_vanished(&HashSet::from([path.clone()]));
        // Unplugged while open: gone from two lists in a row.
        m.mark_vanished(&HashSet::new());
        m.mark_vanished(&HashSet::new());
        wait_until("let go", || !m.lock()[0].running());
        let s = m.snapshot()[0].status.clone();
        assert_eq!(s.health, Health::Reconnecting, "round {round}");
        assert_eq!(s.retry_in_s.unwrap_or(0.0), 0.0, "round {round}: no pause");
        assert!(m.reconnect_due(Instant::now(), &ids, false), "round {round}: due once it is back");
    }
    m.stop_all();
}

/// Turned off while it was away: the first look that finds it lists it as turned off, and
/// nothing opens it again.
#[test]
fn a_device_turned_off_while_it_was_away_is_looked_for_once() {
    let m = manager();
    let ids = HashSet::from([(0x0cf2, 0xa102)]);
    let path = "/dev/hidraw7".to_string();
    let origin = || Origin::Hid { path: path.clone(), ids: (0x0cf2, 0xa102), experimental: true, rule: None };
    m.adopt_as(Box::new(Flaky::new("test:hub").0), &DeviceSettings::default(), origin());
    wait_until("running", || m.snapshot()[0].status.state == WorkerState::Running);
    m.mark_vanished(&HashSet::from([path.clone()]));
    m.mark_vanished(&HashSet::new());
    m.mark_vanished(&HashSet::new());
    wait_until("let go", || m.snapshot()[0].status.health == Health::Reconnecting);
    let mut cfg = Config::default();
    cfg.devices.entry("test:hub".into()).or_default().enabled = false;
    let scan = || {
        let found = Found { device: Box::new(Flaky::new("test:hub").0), source: DeviceSource::Hid, origin: origin() };
        m.settle(vec![found], &cfg, false, &HashMap::new(), None, &mut Vec::new())
    };
    let later = Instant::now() + Duration::from_secs(3600);
    assert!(m.reconnect_due(later, &ids, false));
    assert!(scan());
    assert_eq!(m.snapshot()[0].status.health, Health::Off);
    assert!(!m.reconnect_due(later, &ids, false));
    // Found anyway (an OpenRGB server lists all it has): left as it is.
    assert!(!scan());
    m.stop_all();
}

#[test]
fn an_unplugged_device_is_marked_and_waits_to_be_opened_again() {
    let m = manager();
    let (dev, _log) = Flaky::new("test:hub");
    let origin = Origin::Hid {
        path: "/dev/hidraw7".into(),
        ids: (0x0cf2, 0xa102),
        experimental: true,
        rule: None,
    };
    m.adopt_as(Box::new(dev), &DeviceSettings::default(), origin);
    wait_until("running", || {
        m.snapshot()[0].status.state == WorkerState::Running
    });
    let present = HashSet::from(["/dev/hidraw7".to_string()]);
    assert!(!m.mark_vanished(&present));
    // One list without it may be taken mid-change: nothing yet, but the lists are
    // to be read again at the next look.
    assert!(m.mark_vanished(&HashSet::new()));
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(m.snapshot()[0].status.state, WorkerState::Running);
    assert!(!m.mark_vanished(&HashSet::new()), "counted gone: no need to look again");
    wait_until("let go", || {
        m.snapshot()[0].status.health == Health::Reconnecting
    });
    let ids = HashSet::from([(0x0cf2, 0xa102)]);
    let now = Instant::now();
    assert!(
        m.reconnect_due(now, &ids, false),
        "due at once, while its hub is there"
    );
    assert!(
        !m.reconnect_due(now, &HashSet::new(), false),
        "not while it is gone"
    );
    // A scan that doesn't find it: the next attempt waits, longer each time.
    assert!(!m.settle(
        Vec::new(),
        &Config::default(),
        false,
        &HashMap::new(),
        None,
        &mut Vec::new()
    ));
    let wait1 = m.snapshot()[0].status.retry_in_s.unwrap();
    assert!(wait1 > 0.0 && wait1 <= RETRY_MIN.as_secs_f32(), "{wait1}");
    assert!(!m.reconnect_due(now, &ids, false));
    // Found again (the same id): it takes its old place, a reconnect counted.
    let (back, log) = Flaky::new("test:hub");
    let found = vec![Found {
        device: Box::new(back),
        source: DeviceSource::Hid,
        origin: Origin::Hid {
            path: "/dev/hidraw9".into(),
            ids: (0x0cf2, 0xa102),
            experimental: true,
            rule: None,
        },
    }];
    assert!(m.settle(
        found,
        &Config::default(),
        false,
        &HashMap::new(),
        None,
        &mut Vec::new()
    ));
    wait_until("running again", || log.lock().unwrap().starts == 1);
    let s = &m.snapshot()[0];
    assert_eq!(
        (m.len(), s.status.reconnects, s.status.health),
        (1, 1, Health::Connected)
    );
    assert_eq!(s.status.last_error.as_deref(), Some("device disconnected"));
    m.stop_all();
}

#[test]
fn a_users_scan_drops_what_went_away_and_an_automatic_one_keeps_it() {
    let m = manager();
    let (dev, log) = Flaky::new("test:gone2");
    let origin = Origin::Hid {
        path: "p".into(),
        ids: (1, 2),
        experimental: true,
        rule: None,
    };
    m.adopt_as(Box::new(dev), &DeviceSettings::default(), origin);
    wait_until("running", || {
        m.snapshot()[0].status.state == WorkerState::Running
    });
    log.lock().unwrap().fail = Some(|| DeviceError::Disconnected);
    m.post_frame(0, vec![Rgb::WHITE; 4]);
    wait_until("gone", || {
        m.snapshot()[0].status.health == Health::Reconnecting
    });
    let cfg = Config::default();
    m.settle(
        Vec::new(),
        &cfg,
        false,
        &HashMap::new(),
        None,
        &mut Vec::new(),
    );
    assert_eq!(m.len(), 1, "listed as reconnecting");
    assert!(m.settle(
        Vec::new(),
        &cfg,
        true,
        &HashMap::new(),
        None,
        &mut Vec::new()
    ));
    assert_eq!(m.len(), 0);
}

#[test]
fn a_rescan_keeps_running_devices_and_stops_only_what_changed() {
    let m = manager();
    let mut cfg = Config {
        demo: true,
        ..Default::default()
    };
    let ov = Overrides {
        no_hid: true,
        ..Default::default()
    };
    let first = m.rescan(&cfg, &ov, &[]);
    assert!(first.iter().all(|n| !n.contains("cannot")), "{first:?}");
    let n = m.len();
    assert!(n > 2);
    // Frames reach every device with LEDs; a worker started again would count
    // from 0.
    let leds = |m: &DeviceManager, i: usize| {
        m.snapshot()[i]
            .zones
            .iter()
            .map(|z| z.led_count)
            .sum::<usize>()
    };
    let lit: Vec<usize> = (0..n).filter(|&i| leds(&m, i) > 0).collect();
    for &i in &lit {
        m.post_frame(i, vec![Rgb::WHITE; leds(&m, i)]);
    }
    let frames = |m: &DeviceManager| {
        m.snapshot()
            .iter()
            .map(|d| d.status.frames)
            .collect::<Vec<_>>()
    };
    wait_until("frames counted", || lit.iter().all(|&i| frames(&m)[i] > 0));
    let before = frames(&m);
    let scanned = m.scan(&cfg, &ov, &[], &ScanKind::User);
    assert!(!scanned.changed, "nothing changed");
    assert_eq!(m.len(), n);
    assert!(
        frames(&m).iter().zip(&before).all(|(a, b)| a >= b),
        "kept running"
    );
    // Turning one off stops only that one; it stays listed.
    let off = m.snapshot()[lit[0]].info.id.clone();
    cfg.devices.insert(
        off.clone(),
        DeviceSettings {
            enabled: false,
            ..Default::default()
        },
    );
    m.rescan(&cfg, &ov, &[]);
    let snap = m.snapshot();
    assert_eq!(snap.len(), n);
    for (i, d) in snap.iter().enumerate() {
        if d.info.id == off {
            assert_eq!(
                (d.status.state, d.status.health),
                (WorkerState::Stopped, Health::Off)
            );
        } else if lit.contains(&i) {
            assert!(d.status.frames > 0, "{} kept running", d.info.id);
        }
    }
    // On again: opened (a fresh worker), the others untouched.
    cfg.devices.remove(&off);
    m.rescan(&cfg, &ov, &[]);
    let snap = m.snapshot();
    let again = snap.iter().find(|d| d.info.id == off).unwrap();
    assert_eq!(again.status.frames, 0);
    wait_until("running again", || {
        m.snapshot()
            .iter()
            .all(|d| d.status.state == WorkerState::Running)
    });
    assert!(
        lit.iter()
            .map(|&i| &snap[i])
            .filter(|d| d.info.id != off)
            .all(|d| d.status.frames > 0)
    );
    // The demo turned off: all gone.
    cfg.demo = false;
    let scanned = m.scan(&cfg, &ov, &[], &ScanKind::User);
    assert!(scanned.changed);
    assert_eq!(m.len(), 0);
    m.stop_all();
}

/// The dimming is the engine's to apply (in linear light, with the brightness):
/// frames go out as they come, and a change wakes the render loop.
#[test]
fn dimming_wakes_the_render_loop_and_leaves_frames_to_the_engine() {
    let wake = Arc::new(crate::render::Wake::default());
    let m = DeviceManager { timing: FAST, ..DeviceManager::waking(Arc::clone(&wake)) };
    let dev = VirtualDevice::fan("dim", "Dim");
    let last = dev.last_frame();
    m.adopt(Box::new(dev), &DeviceSettings::default());
    wake.clear();
    m.set_dim(0.5);
    assert_eq!(m.dim(), 0.5);
    assert!(wake.wait(Duration::ZERO), "woken");
    wake.clear();
    m.set_dim(0.5);
    assert!(!wake.wait(Duration::ZERO), "the same again is no change");
    m.post_frame(0, vec![Rgb::new(200, 101, 0); 20]);
    wait_until("a frame", || !last.lock().unwrap().is_empty());
    assert_eq!(last.lock().unwrap()[0], Rgb::new(200, 101, 0));
    m.set_dim(f32::NAN);
    assert_eq!(m.dim(), 1.0);
    m.stop_all();
}

#[test]
fn options_are_restored_applied_and_reset() {
    let mut settings = DeviceSettings::default();
    settings.options.insert("fans".into(), json!(2));
    let m = manager_with_hub(&settings);
    let id = "virtual:test_hub";
    assert_eq!(
        m.snapshot()[0].zones.len(),
        2,
        "saved option restored before start"
    );

    let change = m.set_option(id, "fans", Some(json!(3)), false).unwrap();
    assert_eq!(
        change,
        OptionChange {
            value: json!(3.0),
            on_device: false,
            zones_changed: true,
            pending: None,
        }
    );
    let snap = &m.snapshot()[0];
    assert_eq!(snap.zones.len(), 3);
    assert_eq!(snap.options[0].value, json!(3.0));

    let same = m.set_option(id, "fans", Some(json!(3)), false).unwrap();
    assert!(!same.zones_changed);
    let clamped = m.set_option(id, "fans", Some(json!(9)), false).unwrap();
    assert_eq!(clamped.value, json!(4.0));
    let reset = m.set_option(id, "fans", None, false).unwrap();
    assert_eq!(reset.value, json!(1.0));
    assert_eq!(m.snapshot()[0].zones.len(), 1);

    assert!(
        m.set_option(id, "fans", Some(json!("many")), false)
            .is_err()
    );
    assert!(m.set_option(id, "speed", Some(json!(1)), false).is_err());
    assert!(
        m.set_option("virtual:none", "fans", Some(json!(1)), false)
            .is_err()
    );
    m.stop_all();
}

#[test]
fn settings_a_device_keeps_are_read_on_demand_and_never_restored() {
    // A stale saved value is not applied when the device opens.
    let mut settings = DeviceSettings::default();
    settings.options.insert("dpi".into(), json!(9));
    let m = manager_with_hub(&settings);
    let id = "virtual:test_hub";
    let dpi = |m: &DeviceManager| m.snapshot()[0].options[1].value.clone();
    assert_eq!(dpi(&m), Value::Null, "unknown until read");
    wait_until("the worker runs", || {
        m.snapshot()[0].status.state == WorkerState::Running
    });
    m.refresh(id).unwrap();
    assert_eq!(
        dpi(&m),
        json!(5.0),
        "the device's own value, not the saved 9"
    );

    let change = m.set_option(id, "dpi", Some(json!(7)), false).unwrap();
    assert!(change.on_device, "not to be saved");
    assert_eq!(dpi(&m), json!(7.0));
    assert!(m.refresh("virtual:none").is_err());
    m.stop_all();

    // A disabled device can't take it.
    let settings = DeviceSettings {
        enabled: false,
        ..Default::default()
    };
    let m = manager_with_hub(&settings);
    let e = m.set_option(id, "dpi", Some(json!(7)), false).unwrap_err();
    assert!(e.contains("turn the device on"), "{e}");
    assert!(m.refresh(id).is_err());
}

#[test]
fn what_holds_while_the_pc_sleeps_follows_a_devices_shape() {
    let m = manager_with_hub(&DeviceSettings::default());
    assert!(m.snapshot()[0].sleep.off_and_dim);
    m.set_option("virtual:test_hub", "fans", Some(json!(4)), false).unwrap();
    assert!(!m.snapshot()[0].sleep.off_and_dim);
    m.stop_all();
}

#[test]
fn a_battery_is_read_with_the_settings_a_device_keeps() {
    let m = manager_with_hub(&DeviceSettings::default());
    assert_eq!(m.snapshot()[0].battery, None, "unknown until read");
    wait_until("the worker runs", || {
        m.snapshot()[0].status.state == WorkerState::Running
    });
    m.refresh("virtual:test_hub").unwrap();
    assert_eq!(
        m.snapshot()[0].battery,
        Some(Battery {
            percent: 64,
            charging: true
        })
    );
    m.stop_all();
}

#[test]
fn options_of_a_disabled_device_are_only_checked() {
    let settings = DeviceSettings {
        enabled: false,
        ..Default::default()
    };
    let m = manager_with_hub(&settings);
    let change = m
        .set_option("virtual:test_hub", "fans", Some(json!(9)), false)
        .unwrap();
    assert_eq!(
        change,
        OptionChange {
            value: json!(4.0),
            on_device: false,
            zones_changed: false,
            pending: None,
        }
    );
    assert_eq!(m.snapshot()[0].options[0].value, json!(4.0));
    assert_eq!(
        m.snapshot()[0].zones.len(),
        1,
        "nothing applied to the device"
    );
    assert!(
        m.set_option("virtual:test_hub", "fans", Some(json!(false)), false)
            .is_err()
    );
    assert_eq!(m.snapshot()[0].status.health, Health::Off);
}

#[test]
fn set_paused_is_kept_and_reaches_the_workers() {
    let m = manager_with_hub(&DeviceSettings::default());
    let ids = BTreeSet::from(["virtual:test_hub".to_string()]);
    m.set_paused(&ids);
    assert!(m.snapshot()[0].paused);
    wait_until("paused", || {
        m.snapshot()[0].status.state == WorkerState::Paused
    });
    assert_eq!(m.paused_ids(), ids);
    m.set_paused(&BTreeSet::new());
    assert!(!m.snapshot()[0].paused);
    wait_until("running", || {
        m.snapshot()[0].status.state == WorkerState::Running
    });
    m.stop_all();
}

#[test]
fn rescan_reapplies_pauses() {
    let m = manager();
    let cfg = Config {
        demo: true,
        ..Default::default()
    };
    let ov = Overrides {
        no_hid: true,
        ..Default::default()
    };
    m.set_paused(&BTreeSet::from(["virtual:ram1".to_string()]));
    m.rescan(&cfg, &ov, &[]);
    let snap = m.snapshot();
    let ram = snap.iter().find(|d| d.info.id == "virtual:ram1").unwrap();
    assert!(ram.paused);
    wait_until("paused after rescan", || {
        m.snapshot()
            .iter()
            .any(|d| d.info.id == "virtual:ram1" && d.status.state == WorkerState::Paused)
    });
    assert!(snap.iter().filter(|d| d.paused).count() == 1);
    m.stop_all();
}

/// A rule like the ASUS Aura LED controller, a lighting device. (It was like the
/// UNI HUB SL-INF, whose driver runs fans: a rule may not name such a device now.)
fn aura_rule(vendor: &str) -> DeviceRule {
    let json = json!({
        "id": "asus.aura_rev2", "name": " Aura LED controller (rev. 2) ", "vendor": vendor,
        "usb": { "vid": "0cf2", "pid": "a1f0" }, "like": { "vid": "0b05", "pid": "19af" }
    });
    DeviceRule::parse(&json.to_string()).unwrap()
}

#[test]
fn a_device_a_rule_opened_shows_the_rules_name() {
    let rule = aura_rule("ASUSTeK");
    let known = rule.known().unwrap();
    let m = RuleMatch {
        rule: rule.clone(),
        known,
    };
    assert_eq!(
        rule_note(&m),
        r#""Aura LED controller (rev. 2)" opened as Aura LED controller (motherboard) by the device rule "asus.aura_rev2""#
    );
    // Started as a rescan starts it: its name and vendor are the rule's, its id
    // (the key of its settings) is the device's own.
    let hub = VirtualDevice::fan("hub", known.name);
    let other = VirtualDevice::fan("other", "Other");
    let id = hub.info().id.clone();
    let names = HashMap::from([(id.clone(), RuleName::of(&rule))]);
    let mut notes = Vec::new();
    let found = |d: VirtualDevice| Found {
        device: Box::new(d),
        source: DeviceSource::Hid,
        origin: Origin::Virtual,
    };
    let managed = start_found(
        vec![found(hub), found(other)],
        &Config::default(),
        &BTreeSet::new(),
        &HashMap::new(),
        &names,
        FAST,
        &Arc::default(),
        &Arc::default(),
        &Arc::default(),
        &|_| None,
        &mut notes,
    );
    assert!(notes.is_empty(), "{notes:?}");
    let m = manager();
    *m.lock() = managed;
    let snap = m.snapshot();
    assert_eq!(snap[0].info.id, id);
    assert_eq!(
        (snap[0].info.name.as_str(), snap[0].info.vendor.as_str()),
        ("Aura LED controller (rev. 2)", "ASUSTeK")
    );
    assert_eq!(snap[1].info.name, "Other", "other devices keep their names");
    m.stop_all();
    // Without a vendor of its own, the device's stays.
    let mut info = VirtualDevice::fan("hub", "Aura LED controller (motherboard)").info().clone();
    let vendor = info.vendor.clone();
    RuleName::of(&aura_rule(" ")).apply(&mut info);
    assert_eq!(
        (info.name.as_str(), info.vendor.as_str()),
        ("Aura LED controller (rev. 2)", vendor.as_str())
    );
}

#[test]
fn openrgb_duplicates_match_whole_hid_paths() {
    let paths = vec!["/dev/hidraw1".to_string(), String::new()];
    assert_eq!(
        native_duplicate("HID: /dev/hidraw1", &paths),
        Some("/dev/hidraw1")
    );
    assert_eq!(
        native_duplicate("HID: /DEV/HIDRAW1", &paths),
        Some("/dev/hidraw1")
    );
    assert_eq!(native_duplicate("HID: /dev/hidraw10", &paths), None);
    assert_eq!(
        native_duplicate("I2C: /dev/i2c-1, address 0x58", &paths),
        None
    );
    let win = vec![
        r"\\?\hid#vid_1b1c&pid_0c1a&mi_00#7&1f2&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}"
            .to_string(),
    ];
    let loc =
        r"HID: \\?\HID#VID_1B1C&PID_0C1A&MI_00#7&1F2&0&0000#{4D1E55B2-F16F-11CF-88CB-001111000030}";
    assert!(native_duplicate(loc, &win).is_some());
}

/// Two controllers of the stand-in OpenRGB server: id, name, location, serial.
const GPU: [&str; 4] = ["openrgb:127.0.0.1:6742:serial-G1", "GPU", "I2C: /dev/i2c-3, address 0x67", "G1"];
const RAM: [&str; 4] = ["openrgb:127.0.0.1:6742:serial-R1", "RAM", "I2C: /dev/i2c-0, address 0x58", "R1"];

/// Settings that take devices from these OpenRGB servers only (no USB devices).
fn openrgb_settings(servers: &[&str]) -> (Config, Overrides) {
    let server = |host: &&str| crate::config::OpenRgbServer {
        host: host.to_string(),
        port: 6742,
        enabled: true,
    };
    let cfg = Config {
        openrgb: servers.iter().map(server).collect(),
        ..Default::default()
    };
    let ov = Overrides {
        no_hid: true,
        ..Default::default()
    };
    (cfg, ov)
}

/// How often each device of the stand-in server with this id was started and
/// stopped, oldest first.
fn starts_stops(server: &FakeOpenRgb, id: &str) -> Vec<(u32, u32)> {
    server
        .made(id)
        .iter()
        .map(|l| {
            let l = l.lock().unwrap();
            (l.starts, l.stops)
        })
        .collect()
}

#[test]
fn openrgb_devices_that_appear_later_are_opened_and_running_ones_go_on() {
    let server = FakeOpenRgb::new(&[GPU]);
    let m = server.manager();
    let (cfg, ov) = openrgb_settings(&["127.0.0.1"]);
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    wait_until("the GPU runs", || starts_stops(&server, GPU[0]) == [(1, 0)]);
    // OpenRGB found the RAM later: a user's scan asks the server again and opens
    // it. The GPU goes on; the copy of it the scan found is never started.
    server.listed.lock().unwrap().push(RAM);
    assert!(m.scan(&cfg, &ov, &[], &ScanKind::User).changed);
    wait_until("the RAM runs", || starts_stops(&server, RAM[0]) == [(1, 0)]);
    assert_eq!(starts_stops(&server, GPU[0]), [(1, 0), (0, 0)]);
    assert_eq!(m.len(), 2);
    m.stop_all();
}

#[test]
fn an_openrgb_server_that_starts_later_is_asked_every_30_seconds_until_it_answers() {
    let server = FakeOpenRgb::new(&[GPU]);
    server.down.store(true, std::sync::atomic::Ordering::SeqCst);
    let m = server.manager();
    let (cfg, ov) = openrgb_settings(&["127.0.0.1"]);
    let auto = || ScanKind::Auto { new: BTreeSet::new() };
    let servers = ov.openrgb(&cfg);
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    assert_eq!(*server.asked.lock().unwrap(), ["127.0.0.1:6742 (down)"]);
    // Not again at once.
    assert!(!m.openrgb_due(&servers, Instant::now()));
    m.scan(&cfg, &ov, &[], &auto());
    assert_eq!(server.asked.lock().unwrap().len(), 1);
    // 30 seconds later the presence check searches, and the search asks it, still down.
    m.openrgb_asked_ago(Duration::from_secs(30));
    assert!(m.openrgb_due(&servers, Instant::now()));
    m.scan(&cfg, &ov, &[], &auto());
    assert_eq!(server.asked.lock().unwrap().len(), 2);
    assert!(!m.openrgb_due(&servers, Instant::now()));
    // It runs now: the next try opens its devices, and then it isn't asked any more.
    server.down.store(false, std::sync::atomic::Ordering::SeqCst);
    m.openrgb_asked_ago(Duration::from_secs(30));
    m.scan(&cfg, &ov, &[], &auto());
    wait_until("the GPU runs", || starts_stops(&server, GPU[0]) == [(1, 0)]);
    m.openrgb_asked_ago(Duration::from_secs(300));
    assert!(!m.openrgb_due(&servers, Instant::now()));
    m.scan(&cfg, &ov, &[], &auto());
    assert_eq!(server.asked.lock().unwrap().len(), 3);
    m.stop_all();
}

#[test]
fn an_openrgb_device_that_lost_its_connection_is_opened_again_while_the_others_run() {
    let server = FakeOpenRgb::new(&[GPU, RAM]);
    let m = server.manager();
    let (cfg, ov) = openrgb_settings(&["127.0.0.1"]);
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    wait_until("both run", || {
        starts_stops(&server, GPU[0]) == [(1, 0)] && starts_stops(&server, RAM[0]) == [(1, 0)]
    });
    // The RAM's connection breaks: its worker ends, to be opened afresh.
    let ram = m.snapshot().iter().position(|d| d.info.id == RAM[0]).unwrap();
    assert!(manage_pump(&m.lock()[ram].mailbox, 60.0).errors.is_empty());
    server.made(RAM[0])[0].lock().unwrap().fail = Some(|| DeviceError::Disconnected);
    m.post_frame(ram, vec![Rgb::WHITE; 4]);
    wait_until("the RAM reconnects", || {
        m.snapshot()[ram].status.health == Health::Reconnecting && !m.lock()[ram].running()
    });
    assert!(m.reconnect_due(Instant::now(), &HashSet::new(), false));
    // The presence check's scan asks the server although the GPU runs.
    m.scan(&cfg, &ov, &[], &ScanKind::Auto { new: BTreeSet::new() });
    wait_until("the RAM runs again", || starts_stops(&server, RAM[0]).last() == Some(&(1, 0)));
    let s = &m.snapshot()[ram];
    assert_eq!((s.info.id.as_str(), s.status.reconnects), (RAM[0], 1));
    // Its pump couldn't be left at its exit setting: the new handle knows, until fan
    // control reaches it.
    assert!(s.status.fans_owed);
    assert!(manage_pump(&m.lock()[ram].mailbox, 60.0).errors.is_empty());
    assert!(!m.snapshot()[ram].status.fans_owed);
    assert_eq!(starts_stops(&server, GPU[0]), [(1, 0), (0, 0)], "the GPU went on");
    assert_eq!(m.len(), 2);
    m.stop_all();
}

#[test]
fn an_openrgb_device_whose_id_changed_with_the_list_is_not_opened_twice() {
    let server = FakeOpenRgb::new(&[GPU]);
    let m = server.manager();
    let (cfg, ov) = openrgb_settings(&["127.0.0.1"]);
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    wait_until("the GPU runs", || starts_stops(&server, GPU[0]) == [(1, 0)]);
    // A second card with the same serial: ids follow locations now, the running
    // GPU's too. It is known by its name, location and serial; only the new card
    // is opened.
    let gpu_now = ["openrgb:127.0.0.1:6742:I2C_dev_i2c-3_address_0x67", GPU[1], GPU[2], GPU[3]];
    let twin = ["openrgb:127.0.0.1:6742:I2C_dev_i2c-4_address_0x67", GPU[1], "I2C: /dev/i2c-4, address 0x67", GPU[3]];
    *server.listed.lock().unwrap() = vec![gpu_now, twin];
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    wait_until("the twin runs", || starts_stops(&server, twin[0]) == [(1, 0)]);
    assert_eq!(starts_stops(&server, gpu_now[0]), [(0, 0)], "not opened a second time");
    assert_eq!(starts_stops(&server, GPU[0]), [(1, 0)], "the GPU went on");
    assert_eq!(m.len(), 2);
    m.stop_all();
}

#[test]
fn an_openrgb_server_listed_twice_is_asked_once() {
    let server = FakeOpenRgb::new(&[GPU, RAM]);
    let m = server.manager();
    let (mut cfg, mut ov) = openrgb_settings(&["127.0.0.1", "127.0.0.1"]);
    // Once more on the command line.
    ov.openrgb = cfg.openrgb.clone();
    cfg.openrgb[1].host = "127.0.0.1 ".into();
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    assert_eq!(*server.asked.lock().unwrap(), ["127.0.0.1:6742"]);
    wait_until("both run", || {
        starts_stops(&server, GPU[0]) == [(1, 0)] && starts_stops(&server, RAM[0]) == [(1, 0)]
    });
    assert_eq!(m.len(), 2);
    m.stop_all();
}

#[test]
fn a_device_found_twice_gets_one_worker_and_none_is_lost() {
    // Two copies of one device in one scan, as a server listed twice gave them.
    let m = manager();
    let (a, log_a) = Flaky::new(GPU[0]);
    let (b, log_b) = Flaky::new(GPU[0]);
    let found = [a, b]
        .into_iter()
        .map(|d| Found {
            device: Box::new(d),
            source: DeviceSource::Openrgb,
            origin: Origin::Openrgb {
                host: "127.0.0.1".into(),
                port: 6742,
            },
        })
        .collect();
    assert!(m.settle(found, &Config::default(), true, &HashMap::new(), None, &mut Vec::new()));
    let starts = || log_a.lock().unwrap().starts + log_b.lock().unwrap().starts;
    wait_until("one runs", || starts() == 1);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!((starts(), m.len()), (1, 1), "one worker");
    m.stop_all();
    for log in [&log_a, &log_b] {
        let l = log.lock().unwrap();
        assert_eq!(l.starts, l.stops, "every worker that took the device let it go");
    }
}

#[test]
fn looking_for_an_openrgb_device_leaves_a_turned_off_one_as_it_is() {
    let server = FakeOpenRgb::new(&[GPU, RAM]);
    let m = server.manager();
    let (mut cfg, ov) = openrgb_settings(&["127.0.0.1"]);
    let off = DeviceSettings {
        enabled: false,
        ..Default::default()
    };
    cfg.devices.insert(GPU[0].into(), off);
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    wait_until("the RAM runs", || starts_stops(&server, RAM[0]) == [(1, 0)]);
    // The RAM's connection breaks, and OpenRGB doesn't list it any more.
    server.listed.lock().unwrap().retain(|c| c[0] != RAM[0]);
    server.made(RAM[0])[0].lock().unwrap().fail = Some(|| DeviceError::Disconnected);
    let ram = m.snapshot().iter().position(|d| d.info.id == RAM[0]).unwrap();
    m.post_frame(ram, vec![Rgb::WHITE; 4]);
    wait_until("the RAM reconnects", || !m.lock()[ram].running());
    // Looking for it finds only the GPU, which is turned off: its entry stays as
    // it is, so nothing changed (no rebuild of the lighting for each try).
    let scanned = m.scan(&cfg, &ov, &[], &ScanKind::Auto { new: BTreeSet::new() });
    assert_eq!(server.asked.lock().unwrap().len(), 2);
    assert!(!scanned.changed);
    assert_eq!(starts_stops(&server, GPU[0]), [(0, 0), (0, 0)]);
    m.stop_all();
}

// The SMBus devices (graphics card and RAM lighting) on an owner's PC: a TUF RX
// 7900 XTX on its I2C port and the Corsair sticks on the chipset SMBus.
const ENE: (&str, &str) = ("asus_ene_gpu:pci-03:00.0", "asus_ene_gpu");
const DRAM: (&str, &str) = ("corsair_dram:piix4-0", "corsair_dram");

fn smbus_settings() -> (Config, Overrides) {
    let cfg = Config {
        experimental_drivers: true,
        ..Default::default()
    };
    (cfg, Overrides::default())
}

/// How often each device of the stand-in SMBus with this id was started and
/// stopped, oldest first.
fn smbus_starts_stops(bus: &FakeSmbus, id: &str) -> Vec<(u32, u32)> {
    bus.made(id)
        .iter()
        .map(|l| {
            let l = l.lock().unwrap();
            (l.starts, l.stops)
        })
        .collect()
}

#[test]
fn a_settings_change_unrelated_to_devices_reopens_nothing() {
    // The owner's log: the processor's graphics on an ASUS board gave a note at
    // every look, which made every later user scan stop both SMBus devices and open
    // them again. A note no longer does.
    let bus = FakeSmbus::new(&[ENE, DRAM]);
    bus.notes.lock().unwrap().push(
        "ASUS graphics card 1002:7480 (subsystem 1043:0000) is not in Candela's list of cards \
         with a known lighting controller; not probed"
            .into(),
    );
    let m = bus.manager();
    let (mut cfg, ov) = smbus_settings();
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    wait_until("both run", || {
        smbus_starts_stops(&bus, ENE.0) == [(1, 0)] && smbus_starts_stops(&bus, DRAM.0) == [(1, 0)]
    });
    // Settings that have nothing to do with the devices change, and a user's scan
    // runs anyway (another device turned on, say): nothing is stopped or opened.
    cfg.brightness = 0.4;
    cfg.games.chroma.enabled = !cfg.games.chroma.enabled;
    cfg.games.logitech.enabled = true;
    cfg.games.lightfx.enabled = true;
    cfg.games.steelseries.enabled = true;
    cfg.games.asus.enabled = true;
    cfg.games.lighting.order.reverse();
    for _ in 0..3 {
        let scanned = m.scan(&cfg, &ov, &[], &ScanKind::User);
        assert!(!scanned.changed, "{:?}", scanned.notes);
    }
    assert_eq!(smbus_starts_stops(&bus, ENE.0), [(1, 0)]);
    assert_eq!(smbus_starts_stops(&bus, DRAM.0), [(1, 0)]);
    // Each look left the running devices' buses alone.
    let skipped = bus.skipped.lock().unwrap().clone();
    assert_eq!(skipped.len(), 4);
    for s in &skipped[1..] {
        assert_eq!(s.len(), 2, "{skipped:?}");
    }
    assert_eq!(m.snapshot().iter().filter(|d| m.lock()[d.index].running()).count(), 2);
    m.stop_all();
}

#[test]
fn a_corsair_stick_missing_at_detection_is_looked_for_again_and_opens_with_the_others() {
    use candela_smbus::corsair_dram::{self, Missing};
    use candela_smbus::mock::{MockBus, SimCorsairDram};
    // The fourth stick (0x1F) doesn't answer while another program has the bus.
    let mock = MockBus::new("PawnIO SMBus PIIX4 port 0");
    for addr in [0x19, 0x1B, 0x1D] {
        mock.attach(addr, SimCorsairDram::new(0x0810, 4));
    }
    let allowed: Vec<u8> = corsair_dram::addresses().collect();
    let shared = candela_smbus::bus::SharedBus::spawn(Box::new(mock.clone()), &allowed).unwrap();
    let bus = FakeSmbus::new(&[ENE, DRAM]);
    *bus.missing.lock().unwrap() = Some(Missing::new(shared, vec![0x19, 0x1B, 0x1D], 4));
    let m = bus.manager();
    let (cfg, ov) = smbus_settings();
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    wait_until("both run", || smbus_starts_stops(&bus, DRAM.0) == [(1, 0)]);
    let t0 = Instant::now();
    assert!(!m.ram_retry_due(t0), "not at once");
    // Still silent the first time: looked for again later, nothing reopened.
    let later = t0 + super::ram_retry::AFTER;
    assert!(m.ram_retry_due(later));
    assert!(!m.retry_ram(&cfg, later));
    assert!(!m.ram_retry_due(later));
    let auto = ScanKind::Auto { new: BTreeSet::new() };
    assert!(!m.scan(&cfg, &ov, &[], &auto).changed);
    assert_eq!(smbus_starts_stops(&bus, DRAM.0), [(1, 0)]);
    // The other program is done: the stick answers, and the next automatic scan
    // opens the memory again with it, leaving the graphics card running.
    mock.attach(0x1F, SimCorsairDram::new(0x0810, 4));
    *bus.missing.lock().unwrap() = None;
    let again = later + super::ram_retry::AFTER;
    assert!(m.retry_ram(&cfg, again));
    m.scan(&cfg, &ov, &[], &auto);
    wait_until("the kit runs again", || smbus_starts_stops(&bus, DRAM.0) == [(1, 1), (1, 0)]);
    assert_eq!(smbus_starts_stops(&bus, ENE.0), [(1, 0)]);
    assert!(!m.ram_retry_due(again + super::ram_retry::AFTER * 4), "all found: no more looks");
    m.stop_all();
}

#[test]
fn a_corsair_stick_that_stays_silent_is_looked_for_for_about_half_an_hour() {
    use super::ram_retry::WAITS;
    use candela_smbus::corsair_dram::{self, Missing};
    use candela_smbus::mock::MockBus;
    let mock = MockBus::new("PawnIO SMBus PIIX4 port 0");
    let allowed: Vec<u8> = corsair_dram::addresses().collect();
    let shared = candela_smbus::bus::SharedBus::spawn(Box::new(mock.clone()), &allowed).unwrap();
    let bus = FakeSmbus::new(&[DRAM]);
    *bus.missing.lock().unwrap() = Some(Missing::new(shared, vec![0x19], 2));
    let m = bus.manager();
    let (cfg, ov) = smbus_settings();
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    wait_until("it runs", || smbus_starts_stops(&bus, DRAM.0) == [(1, 0)]);
    let total: Duration = WAITS.iter().sum();
    assert!(total >= Duration::from_secs(25 * 60) && total <= Duration::from_secs(35 * 60), "{total:?}");
    let mut now = Instant::now();
    for (i, wait) in WAITS.iter().enumerate() {
        assert!(!m.ram_retry_due(now + *wait - Duration::from_secs(1)), "look {i} not before its wait");
        now += *wait;
        assert!(m.ram_retry_due(now), "look {i} due");
        mock.take_log();
        assert!(!m.retry_ram(&cfg, now));
        assert!(!mock.take_log().is_empty(), "look {i} reads the bus");
    }
    assert!(!m.ram_retry_due(now + Duration::from_secs(3600)), "then a rescan looks again");
    m.stop_all();
}

#[test]
fn a_corsair_stick_isnt_looked_for_while_the_memory_bus_is_paused() {
    use candela_smbus::corsair_dram::{self, Missing};
    use candela_smbus::mock::MockBus;
    let mock = MockBus::new("PawnIO SMBus PIIX4 port 0");
    let allowed: Vec<u8> = corsair_dram::addresses().collect();
    let shared = candela_smbus::bus::SharedBus::spawn(Box::new(mock.clone()), &allowed).unwrap();
    let bus = FakeSmbus::new(&[DRAM]);
    *bus.missing.lock().unwrap() = Some(Missing::new(shared, vec![0x19], 2));
    let m = bus.manager();
    let (cfg, ov) = smbus_settings();
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    wait_until("it runs", || smbus_starts_stops(&bus, DRAM.0) == [(1, 0)]);
    mock.take_log();
    let later = Instant::now() + super::ram_retry::AFTER;
    super::ram_retry::PAUSED.with(|p| p.set(true));
    assert!(!m.retry_ram(&cfg, later));
    assert!(mock.take_log().is_empty(), "the bus is left alone");
    // Looked for once the pause is over.
    super::ram_retry::PAUSED.with(|p| p.set(false));
    let after = later + super::ram_retry::AFTER;
    assert!(m.ram_retry_due(after));
    assert!(!m.retry_ram(&cfg, after));
    assert!(!mock.take_log().is_empty(), "then it reads the bus");
    m.stop_all();
}

#[test]
fn a_corsair_stick_isnt_looked_for_while_the_memory_is_turned_off() {
    use candela_smbus::corsair_dram::{self, Missing};
    use candela_smbus::mock::MockBus;
    let mock = MockBus::new("PawnIO SMBus PIIX4 port 0");
    let allowed: Vec<u8> = corsair_dram::addresses().collect();
    let shared = candela_smbus::bus::SharedBus::spawn(Box::new(mock.clone()), &allowed).unwrap();
    let bus = FakeSmbus::new(&[DRAM]);
    *bus.missing.lock().unwrap() = Some(Missing::new(shared, vec![0x19], 2));
    let m = bus.manager();
    let (mut cfg, ov) = smbus_settings();
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    wait_until("it runs", || smbus_starts_stops(&bus, DRAM.0) == [(1, 0)]);
    cfg.devices.entry(DRAM.0.into()).or_default().enabled = false;
    mock.take_log();
    let later = Instant::now() + super::ram_retry::AFTER;
    assert!(!m.retry_ram(&cfg, later));
    assert!(mock.take_log().is_empty(), "the bus is left alone");
    assert!(!m.ram_retry_due(later + super::ram_retry::AFTER * 4));
    m.stop_all();
}

/// The keyboard light of an HP OMEN laptop, which its BIOS lights (`Origin::Firmware`):
/// looked for only in a user's scan with experimental drivers on, never again while it
/// runs, and not while it is turned off (looking for it asks the BIOS).
#[test]
fn an_omen_laptops_keyboard_is_looked_for_in_a_users_scan_only() {
    const ID: &str = "hp_omen_laptop:keyboard";
    let made: Arc<Mutex<Vec<SharedLog>>> = Arc::default();
    let looks = Arc::clone(&made);
    let m = DeviceManager {
        usb: false,
        smbus_detect: Arc::new(|_| candela_smbus::Detected::default()),
        omen_detect: Arc::new(move || {
            let (dev, log) = Flaky::new(ID);
            log.lock().unwrap().no_fans = true;
            looks.lock().unwrap().push(log);
            let dev = dev.with_kind(candela_core::DeviceKind::Keyboard, candela_drivers::hp_omen_laptop::DRIVER);
            candela_drivers::hp_omen_laptop::Detected { device: Some(Box::new(dev)), ..Default::default() }
        }),
        ..DeviceManager::with_timing(FAST)
    };
    let looked = || made.lock().unwrap().len();
    let starts_stops = |i: usize| {
        let log = made.lock().unwrap()[i].clone();
        let log = log.lock().unwrap();
        (log.starts, log.stops)
    };
    let (mut cfg, ov) = smbus_settings();
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    assert_eq!(looked(), 0, "its module is installed only when the user chooses it");
    cfg.modules = Some(vec![candela_drivers::hp_omen_laptop::DRIVER.into()]);
    cfg.experimental_drivers = false;
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    assert_eq!(looked(), 0, "experimental drivers off");
    cfg.experimental_drivers = true;
    m.scan(&cfg, &ov, &[], &ScanKind::Auto { new: BTreeSet::new() });
    assert_eq!(looked(), 0, "an automatic scan");
    assert!(m.scan(&cfg, &ov, &[], &ScanKind::User).changed);
    assert_eq!(looked(), 1);
    wait_until("it runs", || starts_stops(0) == (1, 0));
    assert_eq!(m.rescue_place(ID), Some(crate::guard::records::Place::Other { what: "the BIOS".into() }));
    for _ in 0..2 {
        m.scan(&cfg, &ov, &[], &ScanKind::User);
    }
    assert_eq!(looked(), 1, "not while it runs");
    // Turned off: it is stopped and stays listed, and isn't looked for.
    cfg.devices.entry(ID.into()).or_default().enabled = false;
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    wait_until("it stopped", || starts_stops(0) == (1, 1));
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    assert_eq!(looked(), 1, "not while it is turned off");
    assert!(m.snapshot().iter().any(|d| d.info.id == ID));
    // Turned on again: looked for and started.
    cfg.devices.entry(ID.into()).or_default().enabled = true;
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    assert_eq!(looked(), 2);
    wait_until("it runs again", || starts_stops(1) == (1, 0));
    // Its module not installed: stopped and dropped.
    cfg.modules = Some(Vec::new());
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    wait_until("it stopped again", || starts_stops(1) == (1, 1));
    assert!(!m.snapshot().iter().any(|d| d.info.id == ID));
    assert_eq!(looked(), 2);
    m.stop_all();
}

/// An HP OMEN laptop's keyboard whose driver ended its use (a call failed or didn't
/// answer) is given up at once by its worker, without a try later, and stays listed
/// with its error while the look answers that it waits for the user, also when the
/// look after the user's asking fails again; once the user asked and the look
/// succeeds, it is opened again.
#[test]
fn a_given_up_omen_keyboard_stays_listed_until_the_user_asks() {
    const ID: &str = FakeOmen::ID;
    const WHY: &str = "the BIOS answered hpqbiosint128 to query 0x02 with return code 3 (command not available)";
    let omen = FakeOmen::default();
    let mut m = DeviceManager {
        usb: false,
        smbus_detect: Arc::new(|_| candela_smbus::Detected::default()),
        ..DeviceManager::with_timing(FAST)
    };
    omen.put_in(&mut m);
    let made = || omen.made.lock().unwrap().len();
    let (mut cfg, ov) = smbus_settings();
    cfg.modules = Some(vec![candela_drivers::hp_omen_laptop::DRIVER.into()]);
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    let log = omen.made.lock().unwrap()[0].clone();
    wait_until("it runs", || log.lock().unwrap().starts == 1);
    // A call fails: the driver ends its use and says so.
    omen.end(WHY);
    log.lock().unwrap().fail = Some(|| DeviceError::NotAnswering(format!("{WHY}. Candela sends the keyboard nothing more.")));
    let entry = || m.snapshot().into_iter().find(|d| d.info.id == ID);
    let mut k = 0u8;
    wait_until("given up", || {
        k = k.wrapping_add(1);
        if m.lock().iter().any(|d| d.info.id == ID && d.running()) {
            m.post_color(ID, Rgb::new(k, 0, 0));
        }
        entry().is_some_and(|d| d.status.health == Health::NotAnswering && d.status.state == WorkerState::Error)
    });
    wait_until("its worker ended", || !m.lock().iter().any(|d| d.info.id == ID && d.running()));
    let status = entry().unwrap().status;
    assert_eq!(status.retry_at, None, "no try is promised");
    assert!(status.error.as_deref().is_some_and(|e| e.starts_with(WHY)), "{:?}", status.error);
    std::thread::sleep(FAST.not_answering * 3);
    assert_eq!(log.lock().unwrap().starts, 1, "never started again by itself");
    // Other user's scans: listed still, with its error; nothing opened.
    for _ in 0..2 {
        let notes = m.scan(&cfg, &ov, &[], &ScanKind::User).notes;
        assert!(notes.iter().any(|n| n.contains("Candela stopped using it")), "{notes:?}");
        assert!(entry().is_some_and(|d| d.status.health == Health::NotAnswering), "still listed");
    }
    assert_eq!(made(), 1);
    // The user asks, and the look's call fails again: listed still, waiting.
    *omen.fails.lock().unwrap() = Some(WHY.into());
    m.omen_look_again();
    assert_eq!(omen.ended(), None, "asked again");
    let notes = m.scan(&cfg, &ov, &[], &ScanKind::User).notes;
    assert_eq!(omen.ended().as_deref(), Some(WHY), "{notes:?}");
    assert!(entry().is_some_and(|d| d.status.health == Health::NotAnswering), "still listed after the failed look");
    assert_eq!(made(), 1);
    // The user asks, and the look succeeds: opened again.
    *omen.fails.lock().unwrap() = None;
    m.omen_look_again();
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    assert_eq!(made(), 2);
    let again = omen.made.lock().unwrap()[1].clone();
    wait_until("it runs again", || again.lock().unwrap().starts == 1);
    m.stop_all();
}

#[test]
fn the_smbus_settings_still_open_the_smbus_devices_again() {
    let bus = FakeSmbus::new(&[ENE, DRAM]);
    let m = bus.manager();
    let (mut cfg, ov) = smbus_settings();
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    wait_until("both run", || smbus_starts_stops(&bus, DRAM.0) == [(1, 0)]);
    cfg.smbus.trusted_ene_versions = vec!["AUMA0-E6K5-0107".into()];
    assert!(m.scan(&cfg, &ov, &[], &ScanKind::User).changed);
    wait_until("both run again", || {
        smbus_starts_stops(&bus, ENE.0).last() == Some(&(1, 0))
            && smbus_starts_stops(&bus, DRAM.0).last() == Some(&(1, 0))
    });
    assert_eq!(smbus_starts_stops(&bus, ENE.0)[0], (1, 1));
    m.stop_all();
}

#[test]
fn turning_one_smbus_device_off_and_on_leaves_the_other_running() {
    let bus = FakeSmbus::new(&[ENE, DRAM]);
    let m = bus.manager();
    let (mut cfg, ov) = smbus_settings();
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    wait_until("both run", || {
        smbus_starts_stops(&bus, ENE.0) == [(1, 0)] && smbus_starts_stops(&bus, DRAM.0) == [(1, 0)]
    });
    cfg.devices.entry(DRAM.0.into()).or_default().enabled = false;
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    wait_until("the RAM stops", || smbus_starts_stops(&bus, DRAM.0) == [(1, 1)]);
    // Turned off, its bus is left alone too.
    assert!(bus.skipped.lock().unwrap().last().unwrap().contains(&DRAM.0.to_string()));
    cfg.devices.entry(DRAM.0.into()).or_default().enabled = true;
    assert!(m.scan(&cfg, &ov, &[], &ScanKind::User).changed);
    wait_until("the RAM runs again", || smbus_starts_stops(&bus, DRAM.0).last() == Some(&(1, 0)));
    assert_eq!(smbus_starts_stops(&bus, ENE.0), [(1, 0)], "the graphics card went on");
    m.stop_all();
}

#[test]
fn one_smbus_device_failing_doesnt_restart_its_running_siblings() {
    let bus = FakeSmbus::new(&[ENE, DRAM]);
    let m = bus.manager();
    let (cfg, ov) = smbus_settings();
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    wait_until("both run", || {
        smbus_starts_stops(&bus, ENE.0) == [(1, 0)] && smbus_starts_stops(&bus, DRAM.0) == [(1, 0)]
    });
    // The graphics card's driver keeps crashing until Candela gives it up: its
    // worker ends.
    let ene = m.snapshot().iter().position(|d| d.info.id == ENE.0).unwrap();
    bus.made(ENE.0)[0].lock().unwrap().panic = true;
    wait_until("the graphics card is given up", || {
        m.post_frame(ene, vec![Rgb::WHITE; 4]);
        m.snapshot()[ene].status.health == Health::Failed && !m.lock()[ene].running()
    });
    // Every user scan tries the card again, alone: the RAM is never stopped.
    for k in 1..=3 {
        m.scan(&cfg, &ov, &[], &ScanKind::User);
        wait_until("the card runs again", || smbus_starts_stops(&bus, ENE.0).len() == k + 1);
        bus.made(ENE.0)[k].lock().unwrap().panic = true;
        let ene = m.snapshot().iter().position(|d| d.info.id == ENE.0).unwrap();
        wait_until("the card fails again", || {
            m.post_frame(ene, vec![Rgb::WHITE; 4]);
            m.snapshot()[ene].status.health == Health::Failed && !m.lock()[ene].running()
        });
        assert_eq!(smbus_starts_stops(&bus, DRAM.0), [(1, 0)], "the RAM went on");
    }
    // An automatic scan (the presence check) never looks at the SMBus at all.
    let looks = bus.skipped.lock().unwrap().len();
    m.scan(&cfg, &ov, &[], &ScanKind::Auto { new: BTreeSet::new() });
    assert_eq!(bus.skipped.lock().unwrap().len(), looks);
    assert_eq!(smbus_starts_stops(&bus, DRAM.0), [(1, 0)]);
    m.stop_all();
}

/// Two G.Skill sticks on the memory SMBus: a device each (`dram_lighting`).
const STICKS: [(&str, &str); 2] = [
    ("dram_lighting:piix4-0:58", "dram_lighting"),
    ("dram_lighting:piix4-0:59", "dram_lighting"),
];

#[test]
fn a_memory_stick_opened_again_takes_the_other_sticks_on_its_bus_with_it() {
    let bus = FakeSmbus::new(&[ENE, STICKS[0], STICKS[1]]);
    let m = bus.manager();
    let (mut cfg, ov) = smbus_settings();
    cfg.modules = Some(vec![ENE.1.into(), STICKS[0].1.into()]);
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    wait_until("all run", || {
        [ENE.0, STICKS[0].0, STICKS[1].0]
            .iter()
            .all(|id| smbus_starts_stops(&bus, id) == [(1, 0)])
    });
    // One stick's driver keeps crashing until Candela gives it up.
    let stick = m.snapshot().iter().position(|d| d.info.id == STICKS[0].0).unwrap();
    bus.made(STICKS[0].0)[0].lock().unwrap().panic = true;
    wait_until("the stick is given up", || {
        m.post_frame(stick, vec![Rgb::WHITE; 4]);
        m.snapshot()[stick].status.health == Health::Failed && !m.lock()[stick].running()
    });
    // A user's scan looks at the memory bus again, the other stick stopped to be
    // found with it (a look at the bus finds them all); the graphics card goes on.
    assert!(m.scan(&cfg, &ov, &[], &ScanKind::User).changed);
    wait_until("both sticks run again", || {
        smbus_starts_stops(&bus, STICKS[0].0).len() == 2
            && smbus_starts_stops(&bus, STICKS[0].0).last() == Some(&(1, 0))
            && smbus_starts_stops(&bus, STICKS[1].0) == [(1, 1), (1, 0)]
    });
    assert_eq!(bus.skipped.lock().unwrap().last().unwrap(), &[ENE.0.to_string()]);
    assert_eq!(smbus_starts_stops(&bus, ENE.0), [(1, 0)], "the graphics card went on");
    m.stop_all();
}

#[test]
fn an_smbus_device_handed_back_has_its_bus_left_alone_until_it_is_taken_back() {
    let bus = FakeSmbus::new(&[ENE, DRAM]);
    let m = bus.manager();
    let (cfg, ov) = smbus_settings();
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    wait_until("both run", || {
        smbus_starts_stops(&bus, ENE.0) == [(1, 0)] && smbus_starts_stops(&bus, DRAM.0) == [(1, 0)]
    });
    m.set_handed(crate::handback::Handed {
        ids: BTreeSet::from([DRAM.0.to_string()]),
        ..Default::default()
    });
    wait_until("the RAM lets go", || smbus_starts_stops(&bus, DRAM.0) == [(1, 1)]);
    // A user's scan leaves its bus to the maker's app; the graphics card goes on.
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    assert!(bus.skipped.lock().unwrap().last().unwrap().contains(&DRAM.0.to_string()));
    assert_eq!(smbus_starts_stops(&bus, DRAM.0), [(1, 1)]);
    // Taken back, the next scan looks for it (an automatic one too), alone.
    m.set_handed(crate::handback::Handed::default());
    m.scan(&cfg, &ov, &[], &ScanKind::Auto { new: BTreeSet::new() });
    wait_until("the RAM runs again", || smbus_starts_stops(&bus, DRAM.0).last() == Some(&(1, 0)));
    assert_eq!(bus.skipped.lock().unwrap().last().unwrap(), &[ENE.0.to_string()]);
    assert_eq!(smbus_starts_stops(&bus, ENE.0), [(1, 0)], "the graphics card went on");
    m.stop_all();
}

#[test]
fn a_corsair_controller_that_times_out_names_icue_when_it_runs() {
    let running = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
    let hint = corsair_timeout_hint(&running(&["explorer", "icue", "corsair.service"]));
    assert!(hint.starts_with("iCUE runs (icue, corsair.service)"), "{hint}");
    let hint = corsair_timeout_hint(&running(&["explorer"]));
    assert!(hint.contains("If iCUE or another program") && hint.contains("unplug its USB cable"), "{hint}");
    // Only a Corsair device's timeout gets a hint.
    let e = DeviceError::Timeout.to_string();
    assert!(explain("Corsair", &e).starts_with("timed out waiting for the device. "));
    assert_eq!(explain("ASUS", &e), e);
    assert_eq!(explain("Corsair", "device disconnected"), "device disconnected");
}

#[test]
fn a_headset_setting_changed_while_it_is_away_is_kept_for_its_return() {
    let m = manager();
    let headset = Headset::new();
    let (away, sent) = (Arc::clone(&headset.away), Arc::clone(&headset.sent));
    let id = headset.info().id.clone();
    m.adopt(Box::new(headset), &DeviceSettings::default());
    wait_until("running", || m.snapshot()[0].status.state == WorkerState::Running);
    away.store(true, Ordering::SeqCst);
    let change = m.set_option(&id, "sidetone", Some(json!(40)), false).unwrap();
    assert_eq!(change.value, json!(40.0));
    assert!(!change.on_device);
    assert!(change.pending.as_deref().is_some_and(|p| p.contains("out of range")), "{change:?}");
    // Shown as the value in effect, so the website keeps it.
    let snap = &m.snapshot()[0];
    assert_eq!(snap.options.iter().find(|o| o.key == "sidetone").unwrap().value, json!(40.0));
    // So is one the headset keeps itself: its driver says that it sends it later.
    let change = m.set_option(&id, "auto_off", Some(json!(5)), false).unwrap();
    assert!(change.on_device && change.pending.is_some(), "{change:?}");
    // Back: taken at once, nothing pending.
    away.store(false, Ordering::SeqCst);
    let change = m.set_option(&id, "sidetone", Some(json!(30)), false).unwrap();
    assert_eq!(change.pending, None);
    assert_eq!(sent.lock().unwrap().as_slice(), [("sidetone".to_string(), json!(30))]);
    m.stop_all();
}

#[test]
fn a_headsets_settings_are_left_to_its_makers_program_while_it_runs() {
    let maker_app = Arc::new(AtomicBool::new(true));
    let runs = Arc::clone(&maker_app);
    let managed_by = move |vendor: &str| (vendor == "Maker" && runs.load(Ordering::SeqCst)).then_some("Maker App");

    // Saved settings aren't sent when it opens, and the user is told why.
    let headset = Headset::new();
    let sent = Arc::clone(&headset.sent);
    let id = headset.info().id.clone();
    let mut cfg = Config::default();
    cfg.devices.entry(id.clone()).or_default().options.insert("sidetone".into(), json!(30));
    let found = Found {
        device: Box::new(headset),
        source: DeviceSource::Hid,
        origin: Origin::Virtual,
    };
    let mut notes = Vec::new();
    let started = start_found(
        vec![found],
        &cfg,
        &BTreeSet::new(),
        &HashMap::new(),
        &HashMap::new(),
        FAST,
        &Arc::default(),
        &Arc::default(),
        &Arc::default(),
        &managed_by,
        &mut notes,
    );
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].contains("Maker App keeps its settings"), "{notes:?}");
    assert!(sent.lock().unwrap().is_empty());

    // Nor can the user change them.
    let m = manager();
    m.set_managed_by(Arc::new(managed_by));
    *m.lock() = started;
    wait_until("running", || m.snapshot()[0].status.state == WorkerState::Running);
    assert_eq!(m.managed_by("Maker"), Some("Maker App"));
    assert_eq!(m.managed_by("Other"), None);
    let err = m.set_option(&id, "sidetone", Some(json!(40)), false).unwrap_err();
    assert!(err.contains("Maker App keeps"), "{err}");
    assert!(sent.lock().unwrap().is_empty());

    // Once it is closed, they can.
    maker_app.store(false, Ordering::SeqCst);
    m.set_option(&id, "sidetone", Some(json!(40)), false).unwrap();
    assert_eq!(sent.lock().unwrap().as_slice(), [("sidetone".to_string(), json!(40))]);
    m.stop_all();
}

#[test]
fn an_elgato_wave_devices_lights_are_left_to_wave_link_too() {
    // Wave Link writes a Wave's whole settings block, its lights included, so
    // while it runs none of a Wave's settings is sent (section 12 of
    // docs/protocols/elgato-wave-windows.md). Another maker's lights stay
    // Candela's while that maker's program runs: it keeps only the audio ones.
    let managed_by = |vendor: &str| match vendor {
        "Elgato" => Some("Elgato Wave Link"),
        "Maker" => Some("Maker App"),
        _ => None,
    };
    let wave = Headset::with_light("wave", candela_drivers::elgato_wave::DRIVER, "Elgato");
    let other = Headset::with_light("other", "test_headset", "Maker");
    let (wave_sent, other_sent) = (Arc::clone(&wave.sent), Arc::clone(&other.sent));
    let mut cfg = Config::default();
    for id in ["wave", "other"] {
        cfg.devices.entry(id.into()).or_default().options.insert("light".into(), json!(50));
    }
    let found = |device: Headset| Found {
        device: Box::new(device),
        source: DeviceSource::Hid,
        origin: Origin::Virtual,
    };
    let mut notes = Vec::new();
    let started = start_found(
        vec![found(wave), found(other)],
        &cfg,
        &BTreeSet::new(),
        &HashMap::new(),
        &HashMap::new(),
        FAST,
        &Arc::default(),
        &Arc::default(),
        &Arc::default(),
        &managed_by,
        &mut notes,
    );
    // The Wave's saved light isn't put back while Wave Link runs; the other's is.
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].contains("Elgato Wave Link keeps its settings"), "{notes:?}");
    assert!(wave_sent.lock().unwrap().is_empty());
    assert_eq!(other_sent.lock().unwrap().as_slice(), [("light".to_string(), json!(50))]);

    // Nor can the user change the Wave's light; the other's, yes.
    let m = manager();
    m.set_managed_by(Arc::new(managed_by));
    *m.lock() = started;
    wait_until("running", || m.snapshot().iter().all(|d| d.status.state == WorkerState::Running));
    let err = m.set_option("wave", "light", Some(json!(60)), false).unwrap_err();
    assert!(err.contains("Elgato Wave Link keeps"), "{err}");
    assert!(wave_sent.lock().unwrap().is_empty());
    m.set_option("other", "light", Some(json!(60)), false).unwrap();
    assert_eq!(other_sent.lock().unwrap().last(), Some(&("light".to_string(), json!(60))));
    m.stop_all();
}

/* A lost SMBus bus (graphics card or memory): opened afresh, alone, after a pause. */

fn status_of(m: &DeviceManager, id: &str) -> WorkerStatus {
    m.lock().iter().find(|d| d.info.id == id).map(|d| lock_status(&d.status).clone()).unwrap()
}

fn runs(m: &DeviceManager, id: &str) -> bool {
    m.lock().iter().any(|d| d.info.id == id && d.running())
}

/// The card and the memory run and were started, once each: a device counts as
/// running before its thread got to its start, which can take a while on a busy PC.
fn both_started(m: &DeviceManager, bus: &FakeSmbus) -> bool {
    [ENE.0, DRAM.0].iter().all(|id| runs(m, id) && smbus_starts_stops(bus, id) == [(1, 0)])
}

/// The newest device the stand-in SMBus made for `id` loses its bus at its next
/// write, for `why` (what its driver would say), and gets a frame to write.
fn lose_bus(m: &DeviceManager, bus: &FakeSmbus, id: &str, why: Option<String>) {
    {
        let log = bus.made(id).last().cloned().unwrap();
        let mut log = log.lock().unwrap();
        log.fail = Some(|| DeviceError::Disconnected);
        log.lost = why;
    }
    let index = m.lock().iter().position(|d| d.info.id == id).unwrap();
    m.post_frame(index, vec![Rgb::new(9, 8, 7); 4]);
    wait_until("its worker ends", || !runs(m, id));
}

#[test]
fn a_lost_graphics_card_bus_is_opened_afresh_alone_after_its_pause() {
    let bus = FakeSmbus::new(&[ENE, DRAM]);
    let m = bus.manager();
    let (cfg, ov) = smbus_settings();
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    wait_until("both run", || both_started(&m, &bus));
    // The NVIDIA driver invalidated the card's handle (a driver reset in a game).
    let why = candela_smbus::nvapi::lost_because(-10).unwrap();
    lose_bus(&m, &bus, ENE.0, Some(why.clone()));
    let s = status_of(&m, ENE.0);
    assert_eq!(s.health, Health::Reconnecting);
    let error = s.error.clone().unwrap();
    assert!(error.contains(&why) && error.contains("opens its bus afresh in 40 ms"), "{error}");
    assert_eq!(bus.made(ENE.0)[0].lock().unwrap().starts, 1, "not started again on the dead bus");
    // Not before its pause, then due.
    let at = s.retry_at.unwrap();
    assert!(!m.reconnect_due(at - Duration::from_millis(1), &HashSet::new(), false));
    assert!(m.reconnect_due(at, &HashSet::new(), false));
    std::thread::sleep(at.saturating_duration_since(Instant::now()));
    let looks = bus.only.lock().unwrap().len();
    let auto = ScanKind::Auto { new: BTreeSet::new() };
    m.scan(&cfg, &ov, &[], &auto);
    // That bus alone was looked at, the memory bus left alone, and the card runs
    // again on a fresh handle and takes frames.
    let only = bus.only.lock().unwrap();
    assert_eq!(only.len(), looks + 1);
    assert_eq!(only.last().unwrap(), &vec![ENE.0.to_string()]);
    drop(only);
    assert!(bus.skipped.lock().unwrap().last().unwrap().contains(&DRAM.0.to_string()));
    wait_until("the card runs again", || {
        runs(&m, ENE.0) && smbus_starts_stops(&bus, ENE.0).last() == Some(&(1, 0))
    });
    assert_eq!(bus.made(ENE.0).len(), 2, "a fresh device on a fresh bus");
    let index = m.lock().iter().position(|d| d.info.id == ENE.0).unwrap();
    m.post_frame(index, vec![Rgb::new(1, 2, 3); 4]);
    wait_until("the lighting resumes", || bus.made(ENE.0)[1].lock().unwrap().frames > 0);
    // The memory never stopped.
    assert_eq!(smbus_starts_stops(&bus, DRAM.0), [(1, 0)]);
    assert!(status_of(&m, ENE.0).last_error.unwrap().contains("-10"));
    m.stop_all();
}

#[test]
fn a_bus_that_stays_lost_waits_longer_each_time_then_is_given_up() {
    let bus = FakeSmbus::new(&[ENE, DRAM]);
    let m = bus.manager();
    let (cfg, ov) = smbus_settings();
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    wait_until("both run", || both_started(&m, &bus));
    lose_bus(&m, &bus, ENE.0, None);
    assert!(status_of(&m, ENE.0).error.unwrap().contains("device disconnected"));
    // The card stays gone: every look finds nothing.
    bus.listed.lock().unwrap().retain(|(id, _)| *id != ENE.0);
    let auto = ScanKind::Auto { new: BTreeSet::new() };
    let mut pauses = Vec::new();
    for tries in 2..worker::MAX_BUS_TRIES {
        let s = status_of(&m, ENE.0);
        let at = s.retry_at.unwrap();
        wait_until("its pause is over", || Instant::now() >= at);
        assert!(m.reconnect_due(Instant::now(), &HashSet::new(), false));
        let looked = Instant::now();
        m.scan(&cfg, &ov, &[], &auto);
        let s = status_of(&m, ENE.0);
        assert_eq!((s.health, s.cycles), (Health::Reconnecting, tries));
        pauses.push(s.retry_at.unwrap().saturating_duration_since(looked));
        assert!(s.error.unwrap().contains("not found when its bus was opened afresh"));
        assert_eq!(bus.only.lock().unwrap().last().unwrap(), &vec![ENE.0.to_string()]);
    }
    // 4, 10 and 20 times the first pause (2, 5, 10 minutes by default).
    let first = FAST.not_answering;
    for (p, k) in pauses.iter().zip([4u32, 10, 20]) {
        let want = first * k;
        assert!(p.abs_diff(want) <= Duration::from_millis(30), "{pauses:?}");
    }
    let at = status_of(&m, ENE.0).retry_at.unwrap();
    wait_until("its pause is over", || Instant::now() >= at);
    m.scan(&cfg, &ov, &[], &auto);
    let s = status_of(&m, ENE.0);
    assert_eq!(s.health, Health::Failed);
    let error = s.error.unwrap();
    assert!(error.contains("opened its bus afresh 4 times") && error.contains("Look for devices again"), "{error}");
    let looks = bus.only.lock().unwrap().len();
    assert!(!m.reconnect_due(Instant::now() + Duration::from_secs(3600), &HashSet::new(), false));
    m.scan(&cfg, &ov, &[], &auto);
    assert!(bus.only.lock().unwrap().len() == looks || bus.only.lock().unwrap().last().unwrap().is_empty());
    // The memory ran on all along.
    assert_eq!(smbus_starts_stops(&bus, DRAM.0), [(1, 0)]);
    m.stop_all();
}

#[test]
fn a_lost_bus_waits_for_a_games_hold_to_end() {
    let bus = FakeSmbus::new(&[ENE, DRAM]);
    let m = bus.manager();
    let (cfg, ov) = smbus_settings();
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    wait_until("both run", || both_started(&m, &bus));
    lose_bus(&m, &bus, ENE.0, None);
    // A card waiting for its bus counts as one to hold still.
    let held = m.smbus_lighting();
    assert!(held.contains(ENE.0) && held.contains(DRAM.0), "{held:?}");
    m.set_held(&held);
    let at = status_of(&m, ENE.0).retry_at.unwrap() + Duration::from_millis(50);
    wait_until("its pause is over", || Instant::now() >= at);
    assert!(!m.reconnect_due(Instant::now(), &HashSet::new(), false), "not during the game");
    let auto = ScanKind::Auto { new: BTreeSet::new() };
    let looks = bus.only.lock().unwrap().len();
    m.scan(&cfg, &ov, &[], &auto);
    assert_eq!(bus.only.lock().unwrap().len(), looks, "no look at any bus");
    assert_eq!(bus.made(ENE.0).len(), 1);
    // The game ends: opened afresh at the next look.
    m.set_held(&BTreeSet::new());
    assert!(m.reconnect_due(Instant::now(), &HashSet::new(), false));
    m.scan(&cfg, &ov, &[], &auto);
    wait_until("the card runs again", || runs(&m, ENE.0));
    assert_eq!(smbus_starts_stops(&bus, DRAM.0), [(1, 0)]);
    m.stop_all();
}

/// A device whose restart would come while a game holds its lighting still is
/// started again only once the hold ends: nothing is sent to it before.
#[test]
fn a_restart_waits_for_a_games_hold_to_end() {
    let (dev, log) = Flaky::new("asus_ene_gpu:pci-03:00.0");
    log.lock().unwrap().fail = Some(|| DeviceError::Io("no acknowledge".into()));
    let mailbox = Arc::new(Mailbox::default());
    mailbox.held.store(true, std::sync::atomic::Ordering::SeqCst);
    let status = new_status();
    let shared = worker::Shared {
        mailbox: Arc::clone(&mailbox),
        status: Arc::clone(&status),
        timing: FAST,
        wake: Arc::default(),
        for_now: Arc::default(),
        still: Arc::default(),
    };
    let t = std::thread::spawn(move || worker::run(Box::new(dev), shared, false, worker::Reopen::No));
    wait_until("it started", || log.lock().unwrap().starts == 1);
    // Frames that fail until the session ends (as before the hold began).
    wait_until("the session ends", || {
        mailbox.post_frame(vec![Rgb::new(1, 1, 1); 4]);
        std::thread::sleep(Duration::from_millis(2));
        status.lock().unwrap().health == Health::Reconnecting
    });
    std::thread::sleep(FAST.restart_max * 4);
    assert_eq!(log.lock().unwrap().starts, 1, "no restart while the game holds it");
    log.lock().unwrap().fail = None;
    mailbox.held.store(false, std::sync::atomic::Ordering::SeqCst);
    wait_until("started again after the game", || log.lock().unwrap().starts == 2);
    mailbox.stop();
    t.join().unwrap();
}

/// The worker of a device on a bus of its own ends when the bus is lost, says
/// why, and doesn't start the same driver again; after `MAX_BUS_TRIES` handles
/// in a row it is given up.
#[test]
fn a_lost_bus_ends_the_worker_with_the_reason() {
    for carried in [0, worker::MAX_BUS_TRIES - 1] {
        let (dev, log) = Flaky::new("asus_ene_gpu:pci-03:00.0");
        let mailbox = Arc::new(Mailbox::default());
        let status = new_status();
        status.lock().unwrap().cycles = carried;
        let shared = worker::Shared {
            mailbox: Arc::clone(&mailbox),
            status: Arc::clone(&status),
            timing: FAST,
            wake: Arc::default(),
            for_now: Arc::default(),
            still: Arc::default(),
        };
        let t = std::thread::spawn(move || worker::run(Box::new(dev), shared, false, worker::Reopen::Bus));
        wait_until("it started", || log.lock().unwrap().starts == 1);
        {
            let mut l = log.lock().unwrap();
            l.fail = Some(|| DeviceError::Disconnected);
            l.lost = Some("a transaction on the bus took longer than 5 s, so Candela closed the bus".into());
        }
        mailbox.post_frame(vec![Rgb::new(1, 1, 1); 4]);
        t.join().unwrap();
        let s = status.lock().unwrap();
        assert_eq!(log.lock().unwrap().starts, 1);
        assert!(s.error.as_ref().unwrap().contains("took longer than 5 s"), "{:?}", s.error);
        if carried == 0 {
            assert_eq!((s.health, s.cycles), (Health::Reconnecting, 1));
            assert!(s.retry_at.is_some());
        } else {
            assert_eq!(s.health, Health::Failed);
            assert!(s.error.as_ref().unwrap().contains("opened its bus afresh 4 times"));
        }
    }
}

/// Frames the newest device the stand-in SMBus made for `id` fails with an I/O
/// error until its worker shows `until`.
fn fail_frames_until(m: &DeviceManager, bus: &FakeSmbus, id: &str, until: impl Fn(&WorkerStatus) -> bool) {
    bus.made(id).last().unwrap().lock().unwrap().fail = Some(|| DeviceError::Io("the driver refused the write".into()));
    let index = m.lock().iter().position(|d| d.info.id == id).unwrap();
    wait_until("the errors show", || {
        m.post_frame(index, vec![Rgb::new(9, 8, 7); 4]);
        std::thread::sleep(Duration::from_millis(2));
        until(&status_of(m, id))
    });
}

/// The owner's case: a graphics card whose worker starts it again and again on the
/// same handle (it runs, waiting to restart) was skipped by "look for devices
/// again" as already open. A user's rescan now ends that worker and opens the
/// card afresh (a new bus, a new driver), and asks the SMBus look to renew what
/// the process shares; an automatic scan leaves it to its worker.
#[test]
fn a_users_rescan_opens_afresh_a_card_that_starts_again_on_the_same_handle() {
    let bus = FakeSmbus::new(&[ENE, DRAM]);
    let m = bus.manager_timed(Timing {
        restart_min: Duration::from_secs(30),
        restart_max: Duration::from_secs(30),
        ..FAST
    });
    let (cfg, ov) = smbus_settings();
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    wait_until("both run", || both_started(&m, &bus));
    assert_eq!(bus.fresh.lock().unwrap().last(), Some(&false), "nothing was in trouble");
    fail_frames_until(&m, &bus, ENE.0, |s| s.health == Health::Reconnecting);
    assert!(runs(&m, ENE.0), "its worker waits 30 s to start the same handle again");
    m.scan(&cfg, &ov, &[], &ScanKind::Auto { new: BTreeSet::new() });
    assert_eq!(bus.made(ENE.0).len(), 1, "an automatic scan leaves it to its worker");

    m.scan(&cfg, &ov, &[], &ScanKind::User);
    assert_eq!(bus.made(ENE.0).len(), 2, "opened afresh");
    assert_eq!(bus.fresh.lock().unwrap().last(), Some(&true));
    assert_eq!(bus.made(ENE.0)[0].lock().unwrap().stops, 1, "the old handle let go");
    wait_until("the card runs again", || {
        runs(&m, ENE.0) && smbus_starts_stops(&bus, ENE.0).last() == Some(&(1, 0))
    });
    let s = status_of(&m, ENE.0);
    assert_eq!(s.health, Health::Connected);
    assert_eq!(s.error, None);
    let index = m.lock().iter().position(|d| d.info.id == ENE.0).unwrap();
    m.post_frame(index, vec![Rgb::new(1, 2, 3); 4]);
    wait_until("the lighting resumes", || bus.made(ENE.0)[1].lock().unwrap().frames > 0);
    assert_eq!(smbus_starts_stops(&bus, DRAM.0), [(1, 0)], "the memory went on undisturbed");
    m.stop_all();
}

/// A device that runs but whose driver refuses its writes is opened afresh by a
/// user's rescan too.
#[test]
fn a_users_rescan_opens_afresh_a_device_whose_driver_refuses_writes() {
    let bus = FakeSmbus::new(&[ENE]);
    let m = bus.manager();
    let (cfg, ov) = smbus_settings();
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    wait_until("it runs", || runs(&m, ENE.0));
    fail_frames_until(&m, &bus, ENE.0, |s| s.error.is_some() && s.state == WorkerState::Running);
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    assert_eq!(bus.made(ENE.0).len(), 2);
    wait_until("it runs again", || runs(&m, ENE.0) && smbus_starts_stops(&bus, ENE.0).last() == Some(&(1, 0)));
    m.stop_all();
}

/// "Reconnect" on one device: it alone is closed and opened afresh, whatever its
/// state; one not listed, turned off or handed back is refused.
#[test]
fn reconnect_closes_one_device_and_the_rescan_opens_it_afresh() {
    let bus = FakeSmbus::new(&[ENE, DRAM]);
    let m = bus.manager();
    let (cfg, ov) = smbus_settings();
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    wait_until("both run", || both_started(&m, &bus));
    assert!(m.close_to_reconnect("nothing", true).is_err());
    assert!(m.close_to_reconnect(ENE.0, false).unwrap_err().contains("turned off"));
    assert!(runs(&m, ENE.0), "refusals change nothing");

    assert!(m.close_to_reconnect(ENE.0, true).is_ok());
    assert!(!runs(&m, ENE.0));
    assert_eq!(status_of(&m, ENE.0).health, Health::Reconnecting);
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    assert_eq!(bus.fresh.lock().unwrap().last(), Some(&true));
    assert_eq!(bus.made(ENE.0).len(), 2);
    wait_until("it runs again", || runs(&m, ENE.0) && smbus_starts_stops(&bus, ENE.0).last() == Some(&(1, 0)));
    assert_eq!(status_of(&m, ENE.0).error, None);
    assert_eq!(smbus_starts_stops(&bus, DRAM.0), [(1, 0)], "the memory went on undisturbed");
    m.stop_all();
}

/// A board with a header, its LEDs at [30].
fn counted_board() -> (Box<dyn Device>, Arc<Mutex<Vec<Rgb>>>) {
    use candela_core::with_parts::{Ports, WithParts};
    let dev = VirtualDevice::motherboard("t", "test");
    let last = dev.last_frame();
    let mut dev = WithParts::new(Box::new(dev), Ports::resizable());
    dev.set_setup(&json!({ "channels": [{ "devices": [{ "leds": 30 }] }] })).unwrap();
    (Box::new(dev), last)
}

fn count(mailbox: &Mailbox, port: Option<(usize, usize)>) -> Result<(), String> {
    let (tx, rx) = mpsc::channel();
    mailbox.post_command(Command::Count { port, reply: tx });
    rx.recv_timeout(Duration::from_secs(30)).unwrap()
}

/// Counting a port's LEDs: frames wait meanwhile, and the lighting is back at once
/// when it is stopped, when anything else changes the device, and by itself.
#[test]
fn counting_leds_holds_the_lighting_until_it_ends() {
    let (dev, last) = counted_board();
    let total = dev.total_leds();
    let (mailbox, status, t) = spawn(dev, false, false);
    wait_until("running", || status.lock().unwrap().state == WorkerState::Running);
    let shown = vec![Rgb::new(9, 9, 9); total];
    let lit = || last.lock().unwrap().iter().filter(|c| **c != Rgb::BLACK).count();
    mailbox.post_frame(shown.clone());
    wait_until("the lighting", || *last.lock().unwrap() == shown);

    count(&mailbox, Some((0, 7))).unwrap();
    assert_eq!(lit(), 7);
    assert!(last.lock().unwrap().len() > total, "to the port's limit");
    assert_eq!(status.lock().unwrap().counting.map(|c| (c.port, c.leds)), Some((0, 7)));
    let newer = vec![Rgb::new(8, 8, 8); total];
    mailbox.post_frame(newer.clone());
    std::thread::sleep(Duration::from_millis(60));
    assert_eq!(lit(), 7, "a frame isn't shown meanwhile");
    count(&mailbox, Some((0, 12))).unwrap();
    assert_eq!(lit(), 12);
    assert!(count(&mailbox, Some((0, 5000))).is_err());
    count(&mailbox, None).unwrap();
    assert_eq!(*last.lock().unwrap(), newer, "the newest lighting, at once");
    assert!(status.lock().unwrap().counting.is_none());

    // By itself (FAST: 0.4 s after the last change).
    count(&mailbox, Some((0, 3))).unwrap();
    wait_until("the end by itself", || *last.lock().unwrap() == newer);
    assert!(status.lock().unwrap().counting.is_none());

    // Another change ends it, and gets the device as it was.
    count(&mailbox, Some((0, 3))).unwrap();
    let (tx, rx) = mpsc::channel();
    mailbox.post_command(Command::SetSetup { value: json!({ "channels": [{ "devices": [{ "leds": 5 }] }] }), reply: tx });
    let shape = rx.recv_timeout(Duration::from_secs(30)).unwrap().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(shape.setup.unwrap().value["channels"][0], json!({ "devices": [{ "leds": 5 }] }));
    assert!(status.lock().unwrap().counting.is_none());

    // The PC goes to sleep, a rule pauses the device: over, and refused meanwhile.
    count(&mailbox, Some((0, 3))).unwrap();
    mailbox.post_command(Command::Pause);
    wait_until("paused", || status.lock().unwrap().state == WorkerState::Paused);
    assert!(status.lock().unwrap().counting.is_none());
    assert!(count(&mailbox, Some((0, 3))).unwrap_err().contains("paused"));
    mailbox.post_command(Command::Resume);
    wait_until("running", || status.lock().unwrap().state == WorkerState::Running);
    count(&mailbox, Some((0, 3))).unwrap();
    let (tx, rx) = mpsc::channel();
    mailbox.post_command(Command::Suspend { reply: tx });
    rx.recv_timeout(Duration::from_secs(30)).unwrap();
    assert!(count(&mailbox, Some((0, 3))).unwrap_err().contains("sleep"));
    mailbox.stop();
    t.join().unwrap();
}

fn found_at(id: &str, path: &str) -> (Found, SharedLog) {
    let (dev, log) = Flaky::new(id);
    let origin = Origin::Hid { path: path.into(), ids: (0x0cf2, 0xa102), experimental: true, rule: None };
    (Found { device: Box::new(dev), source: DeviceSource::Hid, origin }, log)
}

/// Not opened at the first search, a device runs through OpenRGB. Opened by Candela's
/// own driver ten seconds later, it isn't driven by both.
#[test]
fn a_device_opened_late_is_no_longer_driven_through_openrgb() {
    const HUB: [&str; 4] = ["openrgb:127.0.0.1:6742:serial-H1", "Hub", "HID: /dev/hidraw7", "H1"];
    const OTHER: [&str; 4] = ["openrgb:127.0.0.1:6742:serial-H2", "Other", "HID: /dev/hidraw71", "H2"];
    let server = FakeOpenRgb::new(&[HUB, OTHER]);
    let m = server.manager();
    let (cfg, ov) = openrgb_settings(&["127.0.0.1"]);
    m.scan(&cfg, &ov, &[], &ScanKind::User);
    wait_until("both run through OpenRGB", || {
        [HUB, OTHER].iter().all(|d| starts_stops(&server, d[0]) == [(1, 0)])
    });
    let (found, log) = found_at("test:hub", "/dev/hidraw7");
    let mut notes = Vec::new();
    assert!(m.settle(vec![found], &cfg, false, &HashMap::new(), None, &mut notes));
    assert_eq!(starts_stops(&server, HUB[0]), [(1, 1)], "let go of before");
    wait_until("opened", || log.lock().unwrap().starts == 1);
    let mut running: Vec<String> = m.lock().iter().filter(|d| d.running()).map(|d| d.info.id.clone()).collect();
    running.sort();
    assert_eq!(running, [OTHER[0], "test:hub"]);
    assert!(notes.iter().any(|n| n.contains("no longer OpenRGB")), "{notes:?}");
    m.stop_all();
}

/// The service stops while a search is still opening a device: it is let go of like any
/// other, and doesn't run on.
#[test]
fn what_a_search_opened_while_candela_stops_is_handed_back() {
    let m = manager();
    m.stop_all();
    let (found, log) = found_at("test:hub", "/dev/hidraw7");
    m.settle(vec![found], &Config::default(), false, &HashMap::new(), None, &mut Vec::new());
    assert!(m.lock().is_empty());
    wait_until("handed back", || log.lock().unwrap().stops == 1);
}

/// Before the first search, at the first look after it, and at the reading 45 s later,
/// when the device has become ready.
#[test]
fn the_reading_before_the_first_search_does_not_use_up_the_second_look() {
    let m = manager();
    let set = |l: &[&str]| l.iter().map(|p| p.to_string()).collect::<BTreeSet<_>>();
    let read = |found: &[&str]| {
        let found = set(found);
        let mut seen = m.hid_seen.lock().unwrap();
        let enumerate = |_: &[DeviceRule], _: &Presence| Presence { paths: found.into_iter().collect(), ..Default::default() };
        seen.read(Some(set(&["mouse", "cooler"])), Vec::new(), enumerate).paths.len()
    };
    assert_eq!(read(&["mouse"]), 1);
    m.forget_presence();
    assert_eq!(read(&["mouse"]), 1);
    assert_eq!(read(&["mouse", "cooler"]), 2);
}

/// With the lights off, a device paused for another program keeps its own
/// lighting: it is named, so the page can say so.
#[test]
fn a_paused_device_is_named_as_lit_anyway() {
    let m = manager();
    let dev = VirtualDevice::fan("pump", "Pump head");
    m.adopt(Box::new(dev), &DeviceSettings::default());
    wait_until("running", || m.snapshot()[0].status.state == WorkerState::Running);
    assert!(m.lit_anyway().is_empty());
    m.set_paused(&[m.snapshot()[0].info.id.clone()].into());
    assert_eq!(m.lit_anyway(), ["Pump head"]);
    m.set_paused(&Default::default());
    assert!(m.lit_anyway().is_empty());
    m.stop_all();
}
