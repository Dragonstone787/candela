//! Devices that only take lighting that stands still
//! ([`candela_core::OutputMode::Still`]): how often the worker writes them, frames and
//! effects of their own.

use super::still_record::{STILL_BURST, StillRecord};
use super::testing::{FAST, Keeper};
use super::*;
use candela_core::OwnKind;

/// Runs `keeper` until the test stops it through its mailbox.
fn run(keeper: Keeper) -> (Arc<Mailbox>, Arc<Mutex<WorkerStatus>>, JoinHandle<()>) {
    run_counted(keeper, Arc::default())
}

/// The same, with its stored writes counted in `still`.
fn run_counted(keeper: Keeper, still: Arc<StillRecord>) -> (Arc<Mailbox>, Arc<Mutex<WorkerStatus>>, JoinHandle<()>) {
    let mailbox = Arc::new(Mailbox::default());
    let status = Arc::new(Mutex::new(WorkerStatus::default()));
    let shared = worker::Shared { mailbox: Arc::clone(&mailbox), status: Arc::clone(&status), timing: FAST, wake: Arc::default(), for_now: Arc::default(), still };
    let thread = std::thread::spawn(move || worker::run(Box::new(keeper), shared, false, false));
    wait_for("it runs", || lock_status(&status).state == WorkerState::Running);
    (mailbox, status, thread)
}

fn wait_for(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn breathing(round: f32) -> OwnPlay {
    OwnPlay { id: "breathing".into(), colours: vec![Rgb::WHITE], round, reverse: false, brightness: 0.8 }
}

fn own() -> Vec<OwnEffect> {
    vec![OwnEffect::new("Breathing", OwnKind::Breathing, 1)]
}

/// Before, this pinned the count of sixty in `StillPace`, kept by the worker and so
/// begun anew with each worker. The count is the service's record now (its own tests in
/// `still_record.rs`); the worker keeps only the driver's least time between two.
#[test]
fn never_sooner_after_the_last_than_the_driver_says() {
    let gap = Duration::from_secs(2);
    let t0 = Instant::now();
    let mut pace = worker::StillPace::default();
    assert!(pace.allows(gap, t0));
    pace.wrote(t0);
    assert!(!pace.allows(gap, t0 + Duration::from_millis(1999)));
    assert!(pace.allows(gap, t0 + gap));
}

/// The sixty stored writes don't come back when the device's worker starts afresh
/// (the device was opened again), nor with the service, as long as the record is the
/// same; and the status says when the next goes out.
#[test]
fn the_count_survives_a_new_worker() {
    let still = Arc::new(StillRecord::default());
    let (dev, told) = Keeper::new("keeper", Duration::from_millis(1), Vec::new());
    let (mailbox, status, thread) = run_counted(dev, Arc::clone(&still));
    let post = |mailbox: &Mailbox, n: u8| {
        let before = told.lock().unwrap().shows.len();
        mailbox.post_frame(vec![Rgb::new(n, 0, 0)]);
        let end = Instant::now() + Duration::from_millis(50);
        while told.lock().unwrap().shows.len() == before && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(1));
        }
        std::thread::sleep(Duration::from_millis(2));
    };
    for n in 0..70u8 {
        post(&mailbox, n);
    }
    assert_eq!(told.lock().unwrap().shows.len(), STILL_BURST as usize);
    wait_for("the status says so", || {
        lock_status(&status).warning.as_deref().is_some_and(|w| w.contains("the next change goes out at"))
    });
    mailbox.stop();
    thread.join().unwrap();
    // Opened again: a new device and a new worker, the same record.
    let (dev, again) = Keeper::new("keeper", Duration::from_millis(1), Vec::new());
    let (mailbox, _, thread) = run_counted(dev, still);
    for n in 100..110u8 {
        mailbox.post_frame(vec![Rgb::new(n, 0, 0)]);
        std::thread::sleep(Duration::from_millis(5));
    }
    mailbox.stop();
    thread.join().unwrap();
    assert!(again.lock().unwrap().shows.is_empty(), "no fresh allowance");
}

#[test]
fn a_still_device_is_written_seldom_and_never_again_unchanged() {
    let gap = Duration::from_millis(300);
    let (dev, told) = Keeper::new("keeper", gap, Vec::new());
    let (mailbox, status, thread) = run(dev);
    // A new colour every 20 ms for 0.7 s, then the last one again and again.
    for n in 0..35u8 {
        mailbox.post_frame(vec![Rgb::new(n, 0, 0)]);
        std::thread::sleep(Duration::from_millis(20));
    }
    let blue = Rgb::new(0, 0, 255);
    for _ in 0..40 {
        mailbox.post_frame(vec![blue]);
        std::thread::sleep(Duration::from_millis(20));
    }
    mailbox.stop();
    thread.join().unwrap();
    let shows = &told.lock().unwrap().shows;
    assert!((3..=5).contains(&shows.len()), "{shows:?}");
    assert!(shows.windows(2).all(|w| w[1].1 - w[0].1 >= gap), "{shows:?}");
    let blue = Show::Frame(vec![blue]);
    assert_eq!(shows.iter().filter(|s| s.0 == blue).count(), 1, "once: {shows:?}");
    assert_eq!(shows.last().unwrap().0, blue, "what it was told last shows");
    assert_eq!(status.lock().unwrap().resends, 0);
}

/// Nothing else tells that a lamp is gone while its lighting stands still.
#[test]
fn a_keepalive_asks_whether_it_is_there_and_writes_nothing() {
    let (dev, told) = Keeper::new("keeper", Duration::from_millis(20), own());
    let (mailbox, status, thread) = run(dev);
    let blue = Show::Frame(vec![Rgb::new(0, 0, 255)]);
    // As the render loop does it, only faster: the same again now and then.
    let again = |show: &Show, times: u32| {
        for _ in 0..times {
            match show {
                Show::Frame(frame) => mailbox.post_frame(frame.clone()),
                Show::Own(play) => mailbox.post_play(play.clone()),
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    };
    again(&blue, 2);
    assert_eq!(told.lock().unwrap().kept_alive, 0);
    // It asks for them while it runs: a lamp that turns out to keep what it is told.
    told.lock().unwrap().keepalive = Some(Duration::from_millis(60));
    for (show, times) in [(blue, 6), (Show::Own(breathing(4.0)), 2)] {
        again(&show, times);
        let mut told = told.lock().unwrap();
        assert!(told.kept_alive > 4, "{}", told.kept_alive);
        assert_eq!(told.shows.iter().filter(|s| s.0 == show).count(), 1, "written once");
        told.kept_alive = 0;
    }
    told.lock().unwrap().gone = true;
    wait_for("it is started again", || told.lock().unwrap().starts == 2);
    wait_for("it runs again", || lock_status(&status).state == WorkerState::Running);
    mailbox.stop();
    thread.join().unwrap();
}

/// A lamp may say only once it is connected whether it keeps what it is told.
#[test]
fn a_device_may_turn_out_to_take_moving_lighting_and_turn_back() {
    let (dev, told) = Keeper::new("keeper", Duration::from_secs(60), Vec::new());
    told.lock().unwrap().keeps_nothing = true;
    let (mailbox, _, thread) = run(dev);
    let written = || told.lock().unwrap().shows.len();
    let mut shade = 0u8;
    let mut move_for = |ms: u64| {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            shade = shade.wrapping_add(1);
            mailbox.post_frame(vec![Rgb::new(shade, 0, 0)]);
            std::thread::sleep(Duration::from_millis(15));
        }
    };
    move_for(400);
    assert!(written() > 5, "it moves from the start: {}", written());
    // The worker hears of it within about a second.
    told.lock().unwrap().keeps_nothing = false;
    move_for(1300);
    let before = written();
    move_for(400);
    assert_eq!(written(), before, "one colour a minute");
    mailbox.stop();
    thread.join().unwrap();
}

#[test]
fn its_own_effects_keep_the_same_pace_as_frames() {
    let gap = Duration::from_millis(300);
    let (dev, told) = Keeper::new("keeper", gap, own());
    let began = Instant::now();
    let (mailbox, status, thread) = run(dev);
    for n in 0..35u8 {
        match n % 2 {
            0 => mailbox.post_frame(vec![Rgb::new(n, 0, 0)]),
            _ => mailbox.post_play(breathing(f32::from(n))),
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    for _ in 0..40 {
        mailbox.post_play(breathing(4.0));
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(lock_status(&status).playing.as_deref(), Some("breathing"));
    // A frame in its place, then the same effect again: each goes out.
    for show in [Show::Frame(vec![Rgb::BLACK]), Show::Own(breathing(4.0))] {
        let before = told.lock().unwrap().shows.len();
        wait_for("the next one", || {
            match &show {
                Show::Frame(frame) => mailbox.post_frame(frame.clone()),
                Show::Own(play) => mailbox.post_play(play.clone()),
            }
            told.lock().unwrap().shows.len() > before
        });
        std::thread::sleep(Duration::from_millis(20));
        let plays = matches!(show, Show::Own(_)).then_some("breathing");
        assert_eq!(lock_status(&status).playing.as_deref(), plays);
    }
    mailbox.stop();
    thread.join().unwrap();
    let shows = &told.lock().unwrap().shows;
    // About 1.5 s of changes make five to seven; a busy PC takes longer, so by the clock.
    let most = 1 + (began.elapsed().as_millis() / gap.as_millis()) as usize;
    assert!((5..=most.max(7)).contains(&shows.len()), "{shows:?}");
    assert!(shows.windows(2).all(|w| w[1].1 - w[0].1 >= gap), "{shows:?}");
    let last: Vec<&Show> = shows[shows.len() - 3..].iter().map(|s| &s.0).collect();
    let play = Show::Own(breathing(4.0));
    assert_eq!(last, [&play, &Show::Frame(vec![Rgb::BLACK]), &play], "once each: {shows:?}");
}

#[test]
fn frames_and_its_own_effects_use_up_the_same_burst() {
    let (dev, told) = Keeper::new("keeper", Duration::from_millis(1), own());
    let (mailbox, _, thread) = run(dev);
    for n in 0..90u8 {
        let before = told.lock().unwrap().shows.len();
        match n % 2 {
            0 => mailbox.post_frame(vec![Rgb::new(n, 0, 0)]),
            _ => mailbox.post_play(breathing(f32::from(n))),
        }
        let end = Instant::now() + Duration::from_millis(50);
        while told.lock().unwrap().shows.len() == before && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(1));
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    mailbox.stop();
    thread.join().unwrap();
    let shows = told.lock().unwrap().so_far();
    assert_eq!(shows.len(), STILL_BURST as usize, "{shows:?}");
    assert_eq!(shows.iter().filter(|s| matches!(s, Show::Own(_))).count(), shows.len() / 2);
}

#[test]
fn of_a_frame_and_an_effect_only_the_newer_waits_for_the_device() {
    let mailbox = Mailbox::default();
    mailbox.post_play(breathing(4.0));
    mailbox.post_frame(vec![Rgb::BLACK]);
    let mail = mailbox.wait(Duration::ZERO);
    assert!(mail.frame.is_some() && mail.play.is_none());
    mailbox.post_frame(vec![Rgb::BLACK]);
    mailbox.post_play(breathing(4.0));
    let mail = mailbox.wait(Duration::ZERO);
    assert!(mail.frame.is_none() && mail.play == Some(breathing(4.0)));
}

/// The render loop picks from the list it got with the engine's devices.
#[test]
fn an_option_that_changes_its_own_effects_has_the_engines_devices_made_anew() {
    let (dev, _) = Keeper::new("keeper", Duration::from_millis(1), own());
    let m = DeviceManager::with_timing(FAST);
    m.adopt(Box::new(dev), &DeviceSettings::default());
    let changed = |on: bool| m.set_option("virtual:keeper", "effects", Some(on.into()), false).unwrap().zones_changed;
    assert!(changed(false));
    assert!(m.snapshot()[0].own_effects.is_empty());
    assert!(!changed(false));
    assert!(changed(true));
    assert_eq!(m.snapshot()[0].own_effects, own());
    m.stop_all();
}

#[test]
fn an_effect_that_fails_is_an_error_and_goes_again_also_after_a_restart() {
    let (dev, told) = Keeper::new("keeper", Duration::from_millis(1), own());
    told.lock().unwrap().fail = 1;
    let (mailbox, status, thread) = run(dev);
    let post = |round: f32| {
        mailbox.post_play(breathing(round));
        std::thread::sleep(Duration::from_millis(3));
    };
    mailbox.post_play(breathing(4.0));
    wait_for("the error", || lock_status(&status).error.is_some());
    assert_eq!(lock_status(&status).playing, None);
    (0..10).for_each(|_| post(4.0));
    wait_for("it works again", || lock_status(&status).error.is_none());
    assert_eq!(told.lock().unwrap().shows.len(), 2, "again, and not once more while it plays");
    // Another one fails until the device is started afresh: then it goes once.
    told.lock().unwrap().fail = worker::MAX_ERRORS;
    wait_for("started afresh", || {
        post(5.0);
        told.lock().unwrap().starts == 2
    });
    (0..20).for_each(|_| post(5.0));
    mailbox.stop();
    thread.join().unwrap();
    let shows = &told.lock().unwrap().shows;
    assert_eq!(shows.len(), 2 + worker::MAX_ERRORS as usize + 1, "{shows:?}");
}

#[test]
fn dimmed_for_the_sleep_its_own_effect_goes_on_darker() {
    let (dev, told) = Keeper::new("keeper", Duration::from_millis(1), own());
    let m = DeviceManager::with_timing(FAST);
    m.adopt(Box::new(dev), &DeviceSettings::default());
    let key = m.frame_keys()["virtual:keeper"];
    // The screen is off: at half the scene's brightness already.
    m.set_dim(0.5);
    wait_for("it plays", || {
        m.post_at(key, Show::Own(breathing(4.0)), Instant::now());
        m.snapshot()[0].plays() == Some("Breathing")
    });
    let dim = HashMap::from([("virtual:keeper".to_string(), crate::sleep_lighting::SleepLook::Dim { level: 25 })]);
    assert!(m.sleep_all(Duration::from_secs(1), &dim).is_empty());
    let last = told.lock().unwrap().so_far().pop();
    assert_eq!(last, Some(Show::Own(OwnPlay { brightness: 0.4, ..breathing(4.0) })), "half of the half it had");
    // Awake, it gets it as it was.
    m.wake_all();
    wait_for("as it was", || {
        m.post_at(key, Show::Own(breathing(4.0)), Instant::now());
        told.lock().unwrap().so_far().last() == Some(&Show::Own(breathing(4.0)))
    });
    m.stop_all();
}

/// A still device whose stop gives back the lighting it found ([`Device::stop_stores`]),
/// as an HP OMEN laptop's keyboard does; it notes each call.
struct GivesBack {
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    changed: bool,
    calls: Arc<Mutex<Vec<&'static str>>>,
}

impl GivesBack {
    fn new() -> (Self, Arc<Mutex<Vec<&'static str>>>) {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let info = VirtualDevice::new("gives_back", "Gives back", candela_core::DeviceKind::Other, Vec::new()).info().clone();
        let zones = vec![ZoneInfo::new("Light", 1, candela_core::ZoneLayout::Single)];
        (Self { info, zones, changed: false, calls: Arc::clone(&calls) }, calls)
    }

    fn call(&self, what: &'static str) {
        self.calls.lock().unwrap().push(what);
    }
}

impl Device for GivesBack {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }
    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities::still(Duration::from_millis(1))
    }
    fn start(&mut self) -> DeviceResult<()> {
        self.call("start");
        Ok(())
    }
    fn write_frame(&mut self, _colors: &[Rgb]) -> DeviceResult<()> {
        self.call("frame");
        self.changed = true;
        Ok(())
    }
    fn stop_stores(&self) -> bool {
        self.changed
    }
    fn stop(&mut self) -> DeviceResult<()> {
        self.call("stop");
        self.changed = false;
        Ok(())
    }
    fn stop_keeping(&mut self) -> DeviceResult<()> {
        self.call("keeping");
        Ok(())
    }
    fn resend(&self) -> candela_core::Resend {
        candela_core::Resend::NEVER
    }
}

/// Its id.
const GIVES_BACK: &str = "virtual:gives_back";

/// A [`GivesBack`] at work: its worker, its record and the calls it noted.
struct GivingBack {
    mailbox: Arc<Mailbox>,
    status: Arc<Mutex<WorkerStatus>>,
    thread: JoinHandle<()>,
    still: Arc<StillRecord>,
    calls: Arc<Mutex<Vec<&'static str>>>,
}

/// Runs a [`GivesBack`] with `used` stored writes already in its record.
fn run_giving_back(used: u32) -> GivingBack {
    let still = Arc::new(StillRecord::default());
    for _ in 0..used {
        still.wrote(GIVES_BACK, candela_core::StillWear::MAY_STORE, std::time::SystemTime::now());
    }
    let (dev, calls) = GivesBack::new();
    let mailbox = Arc::new(Mailbox::default());
    let status = Arc::new(Mutex::new(WorkerStatus::default()));
    let shared = worker::Shared {
        mailbox: Arc::clone(&mailbox),
        status: Arc::clone(&status),
        timing: FAST,
        wake: Arc::default(),
        for_now: Arc::default(),
        still: Arc::clone(&still),
    };
    let thread = std::thread::spawn(move || worker::run(Box::new(dev), shared, false, false));
    wait_for("it runs", || lock_status(&status).state == WorkerState::Running);
    GivingBack { mailbox, status, thread, still, calls }
}

fn allows(still: &StillRecord) -> bool {
    still.allows(GIVES_BACK, candela_core::StillWear::MAY_STORE, std::time::SystemTime::now())
}

/// A pause gives back the lighting it found, and that write is one the device may
/// store: the record counts it like a frame.
#[test]
fn a_pauses_give_back_is_counted() {
    let GivingBack { mailbox, status, thread, still, calls } = run_giving_back(STILL_BURST - 2);
    mailbox.post_frame(vec![Rgb::new(1, 0, 0)]);
    wait_for("the frame", || calls.lock().unwrap().contains(&"frame"));
    assert!(allows(&still), "one left after the frame");
    mailbox.post_command(Command::Pause);
    wait_for("paused", || lock_status(&status).state == WorkerState::Paused);
    assert_eq!(*calls.lock().unwrap(), ["start", "frame", "stop"]);
    assert!(!allows(&still), "the give-back took the last one");
    mailbox.stop();
    thread.join().unwrap();
}

/// While the record allows no stored write, a stop writes nothing: the device keeps
/// Candela's last lighting.
#[test]
fn a_stop_while_the_record_allows_none_writes_nothing() {
    let GivingBack { mailbox, thread, still, calls, .. } = run_giving_back(STILL_BURST - 1);
    mailbox.post_frame(vec![Rgb::new(1, 0, 0)]);
    wait_for("the frame", || calls.lock().unwrap().contains(&"frame"));
    assert!(!allows(&still));
    mailbox.stop();
    thread.join().unwrap();
    assert_eq!(*calls.lock().unwrap(), ["start", "frame", "keeping"]);
}

/// Back from sleep, the device is let go without a give-back and started afresh; a
/// stop with nothing changed is not counted.
#[test]
fn a_wake_gives_nothing_back() {
    let GivingBack { mailbox, status, thread, still, calls } = run_giving_back(0);
    mailbox.post_frame(vec![Rgb::new(1, 0, 0)]);
    wait_for("the frame", || calls.lock().unwrap().contains(&"frame"));
    let (tx, rx) = mpsc::channel();
    mailbox.post_command(Command::Suspend { reply: tx });
    rx.recv_timeout(Duration::from_secs(30)).unwrap();
    mailbox.post_command(Command::Wake);
    wait_for("started again", || lock_status(&status).starts == 2);
    assert_eq!(*calls.lock().unwrap(), ["start", "frame", "keeping", "start"]);
    mailbox.stop();
    thread.join().unwrap();
    // Still changed (the stand-in's `stop_keeping` leaves it so): the end's stop gives
    // back and is counted; one frame and that stop, two in all.
    assert_eq!(*calls.lock().unwrap(), ["start", "frame", "keeping", "start", "stop"]);
    for _ in 0..STILL_BURST - 3 {
        assert!(allows(&still));
        still.wrote(GIVES_BACK, candela_core::StillWear::MAY_STORE, std::time::SystemTime::now());
    }
    assert!(allows(&still), "two used, one left");
    still.wrote(GIVES_BACK, candela_core::StillWear::MAY_STORE, std::time::SystemTime::now());
    assert!(!allows(&still));
}
