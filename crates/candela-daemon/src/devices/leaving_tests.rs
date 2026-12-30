//! How a worker lets go of the managed fans when something fails (`worker::FanHold`).
//! What fan control makes of it: `fans/tests/leaving.rs`.

use super::testing::{FAST, Flaky, FlakyLog, SharedLog};
use super::*;
use candela_core::DeviceError;
use candela_drivers::hid_util::Dead;

/// A worker for a device with a pump, its mailbox, status and what the device was told.
struct Rig {
    mailbox: Arc<Mailbox>,
    status: Arc<Mutex<WorkerStatus>>,
    log: SharedLog,
    thread: JoinHandle<()>,
}

impl Rig {
    fn new(timing: Timing, reopen: bool) -> Self {
        let rig = Self::after(WorkerStatus::default(), timing, reopen, |_| ());
        rig.wait("running", |s| s.state == WorkerState::Running);
        rig
    }

    /// A handle after one that ended with `before`, on a device in this state.
    fn after(before: WorkerStatus, timing: Timing, reopen: bool, state: impl FnOnce(&mut FlakyLog)) -> Self {
        let (dev, log) = Flaky::new("test:pump");
        state(&mut log.lock().unwrap());
        let mailbox = Arc::new(Mailbox::default());
        let status = Arc::new(Mutex::new(before));
        let shared = worker::Shared {
            mailbox: Arc::clone(&mailbox),
            status: Arc::clone(&status),
            timing,
            wake: Arc::default(),
            for_now: Arc::default(),
            still: Arc::default(),
        };
        let thread = std::thread::spawn(move || worker::run(Box::new(dev), shared, false, reopen));
        Self { mailbox, status, log, thread }
    }

    fn wait(&self, what: &str, ok: impl Fn(&WorkerStatus) -> bool) {
        let end = Instant::now() + Duration::from_secs(30);
        while !ok(&self.status.lock().unwrap()) {
            assert!(Instant::now() < end, "never {what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// One fan request, answered.
    fn ask(&self, sets: &[(&str, FanSet)], exit: &[(&str, FanSet)], owed: bool) -> FanReply {
        let (tx, rx) = mpsc::channel();
        self.mailbox.post_command(Command::Fans {
            sets: sets.iter().map(|(c, s)| (c.to_string(), *s)).collect(),
            exit: exit.iter().map(|(c, s)| (c.to_string(), Some(*s))).collect(),
            owed,
            reply: tx,
        });
        rx.recv_timeout(Duration::from_secs(30)).unwrap()
    }

    /// The pump at 60 %, and 70 % when it is let go of.
    fn drive(&self) {
        assert!(self.ask(&[("pump", FanSet::Duty(60.0))], &[PUMP], false).errors.is_empty());
    }

    /// The pump's commands since the last look.
    fn sent(&self) -> Vec<FanSet> {
        std::mem::take(&mut self.log.lock().unwrap().fans).into_iter().map(|(_, s)| s).collect()
    }

    /// Told to stop, to be opened afresh.
    fn stop(self) -> (WorkerStatus, Vec<FanSet>) {
        self.mailbox.stop();
        self.ended()
    }

    /// Told to stop for good.
    fn close(self) -> (WorkerStatus, Vec<FanSet>) {
        self.mailbox.close();
        self.ended()
    }

    fn ended(self) -> (WorkerStatus, Vec<FanSet>) {
        let sent = Arc::clone(&self.log);
        self.thread.join().unwrap();
        let fans = std::mem::take(&mut sent.lock().unwrap().fans);
        (self.status.lock().unwrap().clone(), fans.into_iter().map(|(_, s)| s).collect())
    }
}

const PUMP: (&str, FanSet) = ("pump", FanSet::Duty(70.0));
const LET_GO: [FanSet; 2] = [FanSet::Duty(70.0), FanSet::Release];

/// The handle was closed while the driver asked for the speeds, and the driver doesn't
/// say so (the pump runs steadily, so it isn't sent anything either): the worker ends the
/// session by itself, and the device is opened afresh at once.
#[test]
fn a_closed_handle_ends_the_session_of_a_device_with_fans() {
    let rig = Rig::new(FAST, true);
    rig.drive();
    rig.log.lock().unwrap().dies = Some(Dead::TimedOut("pump"));
    assert!(rig.ask(&[], &[PUMP], false).errors.is_empty(), "the driver says nothing of it");
    rig.wait("ended", |s| s.state == WorkerState::Error);
    rig.thread.join().unwrap();
    let s = rig.status.lock().unwrap().clone();
    assert_eq!((s.health, s.error), (Health::Reconnecting, Some(DeviceError::Timeout.to_string())));
    assert!(s.retry_at.is_none(), "at once");
    assert!(!s.fans_left, "the pump is still owed its exit setting");
}

/// The device is gone, which only the transport noticed (a driver shows a failed reading
/// as a missing speed): the worker ends the session by itself, and it counts as unplugged.
#[test]
fn a_device_found_gone_by_a_reading_ends_its_session() {
    let rig = Rig::new(FAST, true);
    rig.drive();
    {
        let mut log = rig.log.lock().unwrap();
        log.dies = Some(Dead::Gone);
        // (Its driver is only asked what a closed handle means.)
        log.shut_says = Some(|| DeviceError::NotAnswering("replug it".into()));
    }
    assert!(rig.ask(&[], &[PUMP], false).errors.is_empty(), "the driver says nothing of it");
    rig.wait("ended", |s| s.state == WorkerState::Error);
    rig.thread.join().unwrap();
    let s = rig.status.lock().unwrap().clone();
    assert_eq!((s.health, s.error), (Health::Reconnecting, Some(DeviceError::Disconnected.to_string())));
    assert!(!s.fans_left, "the pump is still owed its exit setting");
}

/// A driver that knows what a closed handle means for its device (a controller that
/// stopped answering is left alone for a while) has the word.
#[test]
fn a_closed_handle_of_a_device_that_doesnt_answer() {
    let rig = Rig::new(FAST, true);
    rig.drive();
    {
        let mut log = rig.log.lock().unwrap();
        log.dies = Some(Dead::TimedOut("pump"));
        log.shut_says = Some(|| DeviceError::NotAnswering("replug it".into()));
    }
    rig.ask(&[], &[PUMP], false);
    rig.wait("ended", |s| s.state == WorkerState::Error);
    rig.thread.join().unwrap();
    let s = rig.status.lock().unwrap().clone();
    assert_eq!((s.health, s.error.as_deref()), (Health::NotAnswering, Some("replug it")));
}

/// Without fans the session goes on until the next write finds the handle closed, which
/// is no unplugged device, though its driver said nothing of the first.
#[test]
fn a_closed_handle_of_a_device_without_fans_is_no_unplugged_device() {
    let third = WorkerStatus { cycles: worker::MAX_CYCLES - 1, ..Default::default() };
    let rig = Rig::after(third, FAST, true, |log| (log.no_fans, log.times_out, log.quiet) = (true, true, true));
    let end = Instant::now() + Duration::from_secs(30);
    // (Only frames that change are written.)
    for shade in (0..=255).cycle() {
        if rig.thread.is_finished() {
            break;
        }
        assert!(Instant::now() < end, "never ended");
        rig.mailbox.post_frame(vec![Rgb::new(shade, 0, 0); 4]);
        std::thread::sleep(Duration::from_millis(2));
    }
    let s = rig.status.lock().unwrap().clone();
    assert_eq!((s.health, s.error), (Health::Reconnecting, Some(DeviceError::Timeout.to_string())));
}

/// The same of a device that is only read, and that every other second: in the rounds
/// between it has nothing to do, and says that nothing is wrong.
#[test]
fn a_closed_handle_is_no_unplugged_device_after_a_round_with_nothing_to_do() {
    let third = WorkerStatus { cycles: worker::MAX_CYCLES - 1, ..Default::default() };
    let rig = Rig::after(third, FAST, true, |log| {
        (log.no_fans, log.times_out, log.quiet) = (true, true, true);
        log.keepalive = Some(Duration::from_millis(2));
    });
    for shade in 1..=3 {
        rig.mailbox.post_frame(vec![Rgb::new(shade, 0, 0); 4]);
        std::thread::sleep(Duration::from_millis(100));
    }
    rig.wait("ended", |s| s.state == WorkerState::Error);
    let s = rig.status.lock().unwrap().clone();
    assert_eq!((s.health, s.error), (Health::Reconnecting, Some(DeviceError::Timeout.to_string())));
}

/// Told to stop while the device waits to be started again: the pump didn't get its exit
/// setting when the device failed, and gets it now.
#[test]
fn a_device_that_waits_to_be_started_lets_go_of_its_fans_when_stopped() {
    let slow = Timing { restart_min: Duration::from_secs(5), ..FAST };
    let rig = Rig::new(slow, false);
    rig.drive();
    rig.log.lock().unwrap().fail_fans = Some(|| DeviceError::Io("pipe".into()));
    for _ in 0..worker::MAX_FAN_ERRORS {
        rig.ask(&[("pump", FanSet::Duty(65.0))], &[PUMP], false);
    }
    rig.wait("waiting", |s| s.state == WorkerState::Error);
    assert!(!rig.status.lock().unwrap().fans_left);
    rig.log.lock().unwrap().fail_fans = None;
    rig.sent();
    let (status, sent) = rig.stop();
    assert_eq!(sent, LET_GO);
    assert!(status.fans_left && status.state == WorkerState::Stopped);
}

/// A channel the device doesn't have (any more) can't be let go of, and doesn't keep the
/// others from counting as let go of. Each request is news again.
#[test]
fn a_channel_that_is_gone_is_left() {
    let rig = Rig::new(FAST, false);
    rig.ask(&[("pump", FanSet::Duty(60.0))], &[("gone", FanSet::Hardware), PUMP], false);
    rig.sent();
    rig.mailbox.post_command(Command::Pause);
    rig.wait("paused", |s| s.state == WorkerState::Paused);
    assert_eq!(rig.sent(), LET_GO, "once");
    assert!(rig.status.lock().unwrap().fans_left);
    let reply = rig.ask(&[("pump", FanSet::Duty(60.0))], &[PUMP], false);
    assert!(reply.paused && reply.left);
    rig.mailbox.post_command(Command::Resume);
    rig.wait("running", |s| s.state == WorkerState::Running);
    rig.drive();
    assert!(!rig.status.lock().unwrap().fans_left);
    // Not even if the next time fails.
    rig.log.lock().unwrap().fail_fans = Some(|| DeviceError::Io("pipe".into()));
    rig.mailbox.post_command(Command::Pause);
    rig.wait("paused", |s| s.state == WorkerState::Paused);
    assert!(!rig.status.lock().unwrap().fans_left);
    let reply = rig.ask(&[], &[PUMP], false);
    assert!(reply.paused && !reply.left);
    // Nor does it count for channels that Candela doesn't manage any more: fan control may
    // still owe them something of its own.
    rig.log.lock().unwrap().fail_fans = None;
    for (exit, left) in [(&[PUMP][..], true), (&[], false)] {
        rig.mailbox.post_command(Command::Resume);
        rig.wait("running", |s| s.state == WorkerState::Running);
        rig.ask(&[], exit, false);
        rig.mailbox.post_command(Command::Pause);
        rig.wait("paused", |s| s.state == WorkerState::Paused);
        assert_eq!(rig.status.lock().unwrap().fans_left, left);
    }
    rig.stop();
}

/// A driver may only note the exit setting and send it with the release: a release that
/// fails means that nothing went out.
#[test]
fn a_release_that_fails_is_tried_again_with_its_exit_setting() {
    let rig = Rig::new(FAST, false);
    rig.drive();
    rig.sent();
    rig.log.lock().unwrap().fail_releases = 1;
    let (status, sent) = rig.stop();
    assert_eq!(sent, [&LET_GO[..1], &LET_GO].concat());
    assert!(status.fans_left);
}

/// What is owed to a paused device comes too late when it runs again: fan control asks
/// anew, and the exit settings the worker holds stay as they are.
#[test]
fn a_running_device_gets_nothing_that_was_owed() {
    let rig = Rig::new(FAST, false);
    rig.drive();
    rig.sent();
    let reply = rig.ask(&[], &[("pump", FanSet::Duty(90.0))], true);
    assert!(reply.paused && !reply.left);
    assert!(rig.sent().is_empty());
    let (_, sent) = rig.stop();
    assert_eq!(sent, LET_GO);
}

/// Started again after a failure that cost it its exit setting: fan control has the usual
/// time to speak before the pump runs flat out.
#[test]
fn a_device_started_again_waits_for_fan_control() {
    let (min, max) = (Duration::from_millis(1100), Duration::from_secs(2));
    let timing = Timing { fan_deadman: Duration::from_secs(1), restart_min: min, restart_max: max, ..FAST };
    let rig = Rig::new(timing, false);
    rig.drive();
    rig.sent();
    rig.log.lock().unwrap().fail_fans = Some(|| DeviceError::Io("pipe".into()));
    for _ in 0..worker::MAX_FAN_ERRORS {
        rig.ask(&[("pump", FanSet::Duty(65.0))], &[PUMP], false);
    }
    rig.wait("failed", |s| s.state == WorkerState::Error);
    rig.log.lock().unwrap().fail_fans = None;
    let waits = Instant::now();
    rig.wait("running", |s| s.reconnects == 1 && s.state == WorkerState::Running);
    std::thread::sleep(Duration::from_millis(500));
    let sent = rig.sent();
    // (Not on a busy PC that took too long for this look.)
    if waits.elapsed() < Duration::from_millis(1900) {
        assert!(sent.is_empty(), "{sent:?}");
    }
    let end = Instant::now() + Duration::from_secs(30);
    while !rig.sent().contains(&FanSet::Duty(100.0)) {
        assert!(Instant::now() < end, "never flat out");
        std::thread::sleep(Duration::from_millis(5));
    }
    rig.stop();
}

/// A device whose handles keep failing is given up in the end, but not while its pump
/// still runs at Candela's last speed: then it is tried again after the longest pause.
#[test]
fn a_device_with_a_pump_still_at_candelas_speed_is_not_given_up() {
    const GONE: fn() -> DeviceError = || DeviceError::Disconnected;
    let ended = |before: WorkerStatus, state: fn(&mut FlakyLog), drive: bool, last: fn(&mut FlakyLog)| {
        let rig = Rig::after(before, FAST, true, state);
        if drive {
            rig.wait("running", |s| s.state == WorkerState::Running);
            rig.drive();
            last(&mut rig.log.lock().unwrap());
        }
        // Colours go on, as from the render loop, so that it notices.
        let end = Instant::now() + Duration::from_secs(30);
        while !rig.thread.is_finished() {
            assert!(Instant::now() < end, "never ended");
            rig.mailbox.post_frame(vec![Rgb::WHITE; 4]);
            std::thread::sleep(Duration::from_millis(2));
        }
        rig.thread.join().unwrap();
        rig.status.lock().unwrap().clone()
    };
    let third = || WorkerStatus { cycles: worker::MAX_CYCLES - 1, ..Default::default() };
    // The pump got its exit setting before the device went: given up, as ever.
    let s = ended(third(), |_| (), true, |log| log.fail_frames = Some(GONE));
    assert_eq!((s.health, s.fans_left), (Health::Failed, true));
    // It didn't: tried again, after the longest pause.
    let s = ended(third(), |_| (), true, |log| log.fail = Some(GONE));
    assert_eq!((s.health, s.fans_left, s.cycles), (Health::Reconnecting, false, worker::MAX_CYCLES));
    let pause = s.retry_at.unwrap().saturating_duration_since(Instant::now());
    assert!(pause > FAST.restart_max * 3 && pause <= FAST.restart_max * 4, "{pause:?}");
    // The same for one that fails without being gone, started again a few times first.
    let failing = ended(third(), |_| (), true, |log| log.fail = Some(|| DeviceError::Io("pipe".into())));
    assert_eq!((failing.health, failing.cycles), (Health::Reconnecting, worker::MAX_CYCLES));
    // Nor when the next handles fail before fan control reached them.
    let s = ended(s, |log| log.fail_start = Some(GONE), false, |_| ());
    assert_eq!((s.health, s.cycles), (Health::Reconnecting, worker::MAX_CYCLES + 1));
    let s = ended(s, |log| log.fail_frames = Some(GONE), false, |_| ());
    assert_eq!((s.health, s.cycles), (Health::Reconnecting, worker::MAX_CYCLES + 2));
}

/// Closed for good (turned off, handed back, the service ends) just when a few commands
/// fail: nobody makes up for it, so the pump is tried again while the manager waits. One
/// that is opened afresh gets its exit setting from fan control.
#[test]
fn a_device_closed_for_good_gets_more_tries() {
    let slow = Timing { stop_wait: Duration::from_secs(2), ..FAST };
    let failing = || {
        let rig = Rig::new(slow, false);
        rig.drive();
        rig.sent();
        // The three tries at once, two commands each.
        rig.log.lock().unwrap().fail_next_fans = 6;
        rig
    };
    let rig = failing();
    let log = Arc::clone(&rig.log);
    let (status, sent) = rig.close();
    assert_eq!((sent.as_slice(), status.fans_left), (&LET_GO[..], true));
    assert_eq!(log.lock().unwrap().order.last().unwrap(), "stop", "let go of after it");
    let (status, sent) = failing().stop();
    assert!(sent.is_empty() && !status.fans_left);
}

/// The same for one that waits to be started again. And no more tries for one that is
/// gone: nothing reaches it any more.
#[test]
fn a_device_closed_for_good_while_it_waits_gets_more_tries() {
    let slow = Timing { restart_min: Duration::from_secs(5), stop_wait: Duration::from_secs(3), ..FAST };
    let waiting = || {
        let rig = Rig::new(slow, false);
        rig.drive();
        rig.log.lock().unwrap().fail_fans = Some(|| DeviceError::Io("pipe".into()));
        for _ in 0..worker::MAX_FAN_ERRORS {
            rig.ask(&[("pump", FanSet::Duty(65.0))], &[PUMP], false);
        }
        rig.wait("waiting", |s| s.state == WorkerState::Error);
        rig.sent();
        rig
    };
    let rig = waiting();
    {
        let mut log = rig.log.lock().unwrap();
        (log.fail_fans, log.fail_next_fans) = (None, 6);
    }
    let (status, sent) = rig.close();
    assert_eq!((sent.as_slice(), status.fans_left), (&LET_GO[..], true));
    let rig = waiting();
    rig.log.lock().unwrap().fail_fans = Some(|| DeviceError::Disconnected);
    let began = Instant::now();
    let (status, sent) = rig.close();
    assert!(sent.is_empty() && !status.fans_left);
    assert!(began.elapsed() < Duration::from_millis(1500), "{:?}", began.elapsed());
}

/// A paused device that didn't take its exit setting then gets it before the PC sleeps,
/// when Candela hands the fans back, and when it is closed: once, and let go of after it.
#[test]
fn a_paused_device_gets_what_it_is_owed_before_the_end() {
    type Ask = fn(mpsc::Sender<()>) -> Command;
    let asks: [Option<Ask>; 3] = [
        Some(|reply| Command::Suspend { reply }),
        Some(|reply| Command::HandBackFans { reply }),
        None,
    ];
    for ask in asks {
        let rig = Rig::new(FAST, false);
        rig.drive();
        rig.log.lock().unwrap().fail_fans = Some(|| DeviceError::Io("pipe".into()));
        rig.mailbox.post_command(Command::Pause);
        rig.wait("paused", |s| s.state == WorkerState::Paused);
        let log = Arc::clone(&rig.log);
        {
            let mut log = log.lock().unwrap();
            log.fail_fans = None;
            log.order.clear();
        }
        let left = ["fan pump Duty(70.0)", "fan pump Release", "stop"];
        for ask in [ask, ask].into_iter().flatten() {
            let (tx, rx) = mpsc::channel();
            rig.mailbox.post_command(ask(tx));
            rx.recv_timeout(Duration::from_secs(30)).unwrap();
            assert_eq!(log.lock().unwrap().order, left);
        }
        let (status, _) = rig.stop();
        assert!(status.fans_left);
        assert_eq!(log.lock().unwrap().order, left);
    }
}

/// A device that is turned off, or looked for by the user, gets a fresh entry in the list,
/// often before fan control looked at the old one: it still says how the fans were left, and
/// so does its next worker while it has nothing to do with them (paused by a game's rule).
#[test]
fn a_fresh_entry_still_says_how_the_fans_were_left() {
    const ID: &str = "test:pump";
    for left in [true, false] {
        let m = DeviceManager::with_timing(FAST);
        let status = || m.snapshot()[0].status.clone();
        let until = |want: WorkerState| {
            let end = Instant::now() + Duration::from_secs(30);
            while status().state != want {
                assert!(Instant::now() < end, "never {want:?}");
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        let (dev, log) = Flaky::new(ID);
        m.adopt(Box::new(dev), &DeviceSettings::default());
        until(WorkerState::Running);
        let request = FanRequest {
            device: ID.into(),
            sets: vec![("pump".into(), FanSet::Duty(60.0))],
            exit: vec![("pump".into(), Some(FanSet::Duty(70.0)))],
            owed: false,
        };
        assert!(m.fan_tick(vec![request], Duration::from_secs(2))[0].1.as_ref().unwrap().errors.is_empty());
        if !left {
            log.lock().unwrap().fail_fans = Some(|| DeviceError::Io("pipe".into()));
        }
        m.set_paused(&[ID.to_string()].into());
        m.stop_where(|_| true, Ending::Closed);
        let again = |enabled: bool| {
            let found = Found { device: Box::new(Flaky::new(ID).0), source: DeviceSource::Virtual, origin: Origin::Virtual };
            let mut cfg = Config::default();
            cfg.devices.entry(ID.into()).or_default().enabled = enabled;
            assert!(m.settle(vec![found], &cfg, true, &HashMap::new(), None, &mut Vec::new()));
        };
        again(false);
        assert_eq!((status().state, status().fans_left), (WorkerState::Stopped, left));
        again(true);
        until(WorkerState::Paused);
        assert_eq!(status().fans_left, left);
        m.stop_where(|_| true, Ending::Closed);
        assert_eq!(status().fans_left, left);
    }
}
