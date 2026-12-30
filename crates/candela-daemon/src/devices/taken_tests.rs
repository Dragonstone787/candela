//! Devices given back only as a whole, by their `stop` (Corsair's hubs: their opening
//! takes them already): when the worker stops them, and what its status says of their
//! fans meanwhile (`worker::Ctl::taken`). What fan control makes of it:
//! `fans/tests/records.rs`.

use super::testing::{FAST, Flaky, FlakyLog, SharedLog};
use super::*;
use candela_core::DeviceKind;

/// The drivers whose opening takes the device (`candela_drivers::opening_takes`).
const TAKING: [&str; 2] = [candela_drivers::corsair_commander_core::DRIVER, candela_drivers::corsair_icue_link::DRIVER];

/// Short pauses, but fan control's silence never runs the pump at full speed.
const QUIET: Timing = Timing { fan_deadman: Duration::from_secs(60), ..FAST };

/// Stops tried again after 150 ms, then 300 ms: long enough for a test to see the first
/// failure shown.
const PATIENT: Timing = Timing {
    restart_min: Duration::from_millis(150),
    restart_max: Duration::from_millis(300),
    ..QUIET
};

/// A worker for a device of `driver` with a pump, as a scan starts it (`paused`: a rule
/// pauses it from the start).
struct Rig {
    mailbox: Arc<Mailbox>,
    status: Arc<Mutex<WorkerStatus>>,
    log: SharedLog,
    thread: JoinHandle<()>,
}

impl Rig {
    fn new(driver: &str, paused: bool, state: impl FnOnce(&mut FlakyLog)) -> Self {
        Self::timed(driver, paused, QUIET, state)
    }

    fn timed(driver: &str, paused: bool, timing: Timing, state: impl FnOnce(&mut FlakyLog)) -> Self {
        let (dev, log) = Flaky::new("test:hub");
        let dev = dev.with_kind(DeviceKind::Controller, driver);
        state(&mut log.lock().unwrap());
        let mailbox = Arc::new(Mailbox::default());
        let status = Arc::new(Mutex::new(WorkerStatus::default()));
        let shared = worker::Shared {
            mailbox: Arc::clone(&mailbox),
            status: Arc::clone(&status),
            timing,
            wake: Arc::default(),
            for_now: Arc::default(),
            still: Arc::default(),
        };
        let thread = std::thread::spawn(move || worker::run(Box::new(dev), shared, paused, false));
        Self { mailbox, status, log, thread }
    }

    fn wait(&self, what: &str, ok: impl Fn(&WorkerStatus, &FlakyLog) -> bool) {
        let end = Instant::now() + Duration::from_secs(30);
        while !ok(&self.status.lock().unwrap(), &self.log.lock().unwrap()) {
            assert!(Instant::now() < end, "never {what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn status(&self) -> WorkerStatus {
        self.status.lock().unwrap().clone()
    }

    /// What the device was told, in order, since the last look.
    fn order(&self) -> Vec<String> {
        std::mem::take(&mut self.log.lock().unwrap().order)
    }

    /// The pump at 60 %, handed back when it is let go of.
    fn drive(&self) {
        let (tx, rx) = mpsc::channel();
        self.mailbox.post_command(Command::Fans {
            sets: vec![("pump".into(), FanSet::Duty(60.0))],
            exit: vec![("pump".into(), Some(FanSet::Hardware))],
            owed: false,
            reply: tx,
        });
        assert!(rx.recv_timeout(Duration::from_secs(30)).unwrap().errors.is_empty());
    }

    /// Told to stop for good; its status then.
    fn close(self) -> (WorkerStatus, Vec<String>) {
        self.mailbox.close();
        let log = Arc::clone(&self.log);
        self.thread.join().unwrap();
        let order = std::mem::take(&mut log.lock().unwrap().order);
        (self.status.lock().unwrap().clone(), order)
    }
}

/// A COMMANDER CORE or an iCUE LINK hub opened while a rule pauses it: its opening took
/// it from its own control, so it is handed back at once, and gets nothing more until it
/// resumes; then it is taken again.
#[test]
fn a_hub_opened_paused_is_handed_back_at_once_and_taken_again_when_it_resumes() {
    for driver in TAKING {
        let rig = Rig::new(driver, true, |_| ());
        rig.wait("stopped", |s, l| s.state == WorkerState::Paused && l.stops == 1);
        rig.mailbox.post_frame(vec![Rgb::new(9, 9, 9); 4]);
        std::thread::sleep(Duration::from_millis(60));
        assert_eq!(rig.order(), ["stop"], "{driver}: handed back, nothing else");
        assert_eq!(rig.log.lock().unwrap().frames, 0, "{driver}");
        let s = rig.status();
        assert!(!s.taken && s.fans_left && s.error.is_none(), "{driver}: given back");

        rig.mailbox.post_command(Command::Resume);
        rig.wait("running", |s, _| s.state == WorkerState::Running);
        assert_eq!(rig.order(), ["start"], "{driver}: taken again");
        let s = rig.status();
        assert!(s.taken && !s.fans_left, "{driver}: Candela's again");
        let (s, order) = rig.close();
        assert_eq!(order, ["stop"], "{driver}");
        assert!(!s.taken && s.fans_left, "{driver}");
    }
}

/// A device whose opening only reads (any other driver) is left as it is while paused,
/// and isn't stopped at the end either: it never started.
#[test]
fn a_device_whose_opening_only_reads_gets_nothing_while_paused() {
    let rig = Rig::new(candela_drivers::corsair_lighting_node::DRIVER, true, |_| ());
    rig.wait("paused", |s, _| s.state == WorkerState::Paused);
    std::thread::sleep(Duration::from_millis(60));
    assert!(rig.order().is_empty());
    assert!(!rig.status().taken);
    let (s, order) = rig.close();
    assert!(order.is_empty(), "never started, never stopped: {order:?}");
    assert!(!s.taken);
}

/// The stop of a hub opened paused fails (another program holds the lock): it is said
/// once, in the log and the device's status, tried again after pauses that grow, and
/// the status clears once it went through. Meanwhile its fans don't count as handed back.
#[test]
fn a_stop_that_fails_while_paused_is_tried_again_and_shown() {
    let rig = Rig::timed(TAKING[0], true, PATIENT, |l| l.fail_stops = 2);
    rig.wait("the first stop", |s, _| s.error.is_some());
    let s = rig.status();
    assert!(s.taken && !s.fans_left, "not given back yet");
    assert!(rig.log.lock().unwrap().stops < 3);
    assert!(s.error.as_deref().unwrap().starts_with("it couldn't be handed back: "), "{:?}", s.error);
    rig.wait("handed back", |s, _| !s.taken);
    let s = rig.status();
    assert_eq!(rig.log.lock().unwrap().stops, 3);
    assert!(s.fans_left && s.error.is_none(), "{:?}", s.error);
    assert_eq!(s.state, WorkerState::Paused);
    let (_, order) = rig.close();
    assert!(order.iter().all(|o| o == "stop"), "nothing else: {order:?}");
}

/// A hub's fans count as handed back only once the hub was stopped: the hand-back of a
/// quit gives them their exit settings, and the stop at the end gives the hub back.
#[test]
fn a_hubs_fans_count_as_handed_back_only_once_it_was_stopped() {
    let rig = Rig::new(TAKING[1], false, |l| l.whole = true);
    rig.wait("running", |s, _| s.state == WorkerState::Running);
    rig.drive();
    let (tx, rx) = mpsc::channel();
    rig.mailbox.post_command(Command::HandBackFans { reply: tx });
    rx.recv_timeout(Duration::from_secs(30)).unwrap();
    let s = rig.status();
    assert!(s.taken && !s.fans_left, "exit settings alone don't give a hub back");
    let (s, order) = rig.close();
    assert_eq!(order, ["start", "fan pump Duty(60.0)", "fan pump Hardware", "fan pump Release", "stop"]);
    assert!(!s.taken && s.fans_left && !s.fans_owed);
}

/// A hub whose stop never goes through at the end stays taken, its fans owed: their
/// records stay for the emergency service. It got more tries while the manager waited.
#[test]
fn a_hub_whose_stop_fails_at_the_end_stays_taken() {
    let rig = Rig::new(TAKING[0], false, |l| l.whole = true);
    rig.wait("running", |s, _| s.state == WorkerState::Running);
    rig.drive();
    rig.log.lock().unwrap().fail_stops = u32::MAX;
    let (s, order) = rig.close();
    assert!(s.taken && !s.fans_left && s.fans_owed);
    assert!(order.iter().filter(|o| *o == "stop").count() > 1, "tried again: {order:?}");
}

/// Paused while it runs, and that stop fails: tried again while it is paused, as for one
/// opened paused.
#[test]
fn a_hub_paused_whose_stop_fails_is_handed_back_later() {
    let rig = Rig::new(TAKING[1], false, |l| l.whole = true);
    rig.wait("running", |s, _| s.state == WorkerState::Running);
    rig.drive();
    rig.log.lock().unwrap().fail_stops = 1;
    rig.mailbox.post_command(Command::Pause);
    rig.wait("handed back", |s, l| s.state == WorkerState::Paused && l.stops == 2 && !s.taken);
    let s = rig.status();
    assert!(s.fans_left && s.error.is_none(), "{:?}", s.error);
    assert!(s.last_error.as_deref().is_some_and(|e| e.starts_with("it couldn't be handed back")), "said");
    drop(rig.close());
}

/// A memory stick (`candela_smbus::dram_lighting`) may still owe the end of a bracket
/// its pause's stop didn't get out: paused, it gets one more stop when the service ends
/// (which returns at once when nothing is owed), and so does one waiting to be started
/// again. Any other device paused or waiting gets none then, as before.
#[test]
fn a_memory_stick_paused_or_waiting_gets_one_more_stop_at_the_end() {
    let memory = candela_smbus::dram_lighting::DRIVER;
    let other = candela_drivers::corsair_lighting_node::DRIVER;
    for (driver, more) in [(memory, 1), (other, 0)] {
        let rig = Rig::new(driver, false, |l| l.no_fans = true);
        rig.wait("running", |s, _| s.state == WorkerState::Running);
        rig.mailbox.post_command(Command::Pause);
        rig.wait("paused", |s, l| s.state == WorkerState::Paused && l.stops == 1);
        assert_eq!(rig.order(), ["start", "stop"], "{driver}");
        let (_, order) = rig.close();
        assert_eq!(order.len(), more, "{driver}: {order:?}");
        assert!(order.iter().all(|o| o == "stop"), "{driver}: {order:?}");

        let rig = Rig::timed(driver, false, PATIENT, |l| {
            l.no_fans = true;
            l.fail_start = Some(|| DeviceError::Io("no answer".into()));
        });
        rig.wait("waiting to start again", |s, _| s.state == WorkerState::Error);
        let before = rig.order();
        let (_, order) = rig.close();
        assert_eq!(order.len(), more, "{driver} (stops when it failed: {before:?}): {order:?}");
        assert!(order.iter().all(|o| o == "stop"), "{driver}: {order:?}");
    }
}

/// The memory sticks' hand-back keeps its last try inside the time the service waits
/// for its workers to stop (`candela_smbus::dram_lighting::STOP_WAIT`): the two are the
/// same.
#[test]
fn the_memory_sticks_count_on_the_services_wait_for_its_workers() {
    assert_eq!(Timing::NORMAL.stop_wait, candela_smbus::dram_lighting::STOP_WAIT);
    assert_eq!(Timing::default().stop_wait, candela_smbus::dram_lighting::STOP_WAIT);
}
