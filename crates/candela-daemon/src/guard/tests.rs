//! The emergency service's watching and rescue, with made-up links and devices.

use super::records::{Entry, Place, RecordFile, Rescue};
use super::rescue::{self, Job, Open};
use super::*;
use crate::config::Config;
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, FanChannel, FanKind, FanReading,
    FanSet, RescueBy, Rgb, ZoneInfo,
};
use std::collections::BTreeMap;
use std::sync::atomic::AtomicUsize;

// --- Watching ------------------------------------------------------------------------

/// The guard's stdin: what a test sends, until it drops the sender (the pipe closes).
struct Pipe(mpsc::Receiver<Vec<u8>>);

impl Read for Pipe {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self.0.recv() {
            Ok(bytes) => {
                buf[..bytes.len()].copy_from_slice(&bytes);
                Ok(bytes.len())
            }
            Err(_) => Ok(0),
        }
    }
}

fn pipe() -> (mpsc::Sender<Vec<u8>>, Watcher) {
    let (tx, rx) = mpsc::channel();
    (tx, Watcher::new(Pipe(rx)))
}

const FAST: Duration = Duration::from_millis(1);

/// A driver that asks for the rescue (a cooler Silicon Labs' library hasn't reached for
/// 30 s while Candela sets its pump or fans) stops the beat the guard's thread sends,
/// said once in the log; the beat comes back once it no longer asks. Which coolers ask is the driver's test
/// (`a_library_out_of_reach_for_30_s_with_a_managed_pump_stops_the_beat`).
#[test]
fn a_driver_that_asks_for_the_rescue_stops_the_beat() {
    let mut said = false;
    assert!(!beat_held(None, &mut said));
    let why = || Some("Silicon Labs' library hasn't reached the cooler".to_string());
    assert!(beat_held(why(), &mut said));
    assert!(said);
    assert!(beat_held(why(), &mut said), "every wake-up while it asks");
    assert!(!beat_held(None, &mut said));
    assert!(!said, "said again should it ask again");
    // What each wake-up sends.
    let mut beats = Beats::default();
    let mut next = |sleeps: bool, alive: bool, wanted: Option<String>| beats.next_byte(sleeps, || alive, || wanted);
    assert_eq!(next(false, true, None), Some(link::BEAT));
    assert_eq!(next(false, true, why()), None, "held");
    assert_eq!(next(false, true, why()), None);
    assert_eq!(next(false, false, None), None, "fan control not alive");
    assert_eq!(next(false, true, None), Some(link::BEAT), "back once it no longer asks");
    assert_eq!(next(true, true, None), Some(link::ASLEEP));
    assert_eq!(next(true, true, why()), None, "asleep said once");
}

/// Held across a sleep, or held when a new guard starts (second fix round, point 1;
/// third fix round, point 4): one beat still goes out, then none, so the guard counts its silent wake-ups, finds
/// the service frozen and the rescue comes.
#[test]
fn a_held_beat_still_lets_the_guard_count_after_a_sleep_and_for_a_new_guard() {
    let why = || Some("Silicon Labs' library hasn't reached the cooler".to_string());
    let mut beats = Beats::default();
    let mut sent = Vec::new();
    let mut wake = |beats: &mut Beats, asleep: bool| {
        let b = beats.next_byte(asleep, || true, why);
        sent.extend(b);
        b
    };
    assert_eq!(wake(&mut beats, false), Some(link::BEAT), "the first beat to this guard");
    assert_eq!(wake(&mut beats, false), None);
    assert_eq!(wake(&mut beats, true), Some(link::ASLEEP));
    assert_eq!(wake(&mut beats, true), None);
    assert_eq!(wake(&mut beats, false), Some(link::BEAT), "one beat after the sleep");
    for _ in 0..5 {
        assert_eq!(wake(&mut beats, false), None, "then held");
    }
    let mut guard = link::Link::default();
    for b in &sent {
        guard.woke(&[*b]);
    }
    let mut verdict = link::Verdict::Wait;
    for _ in 0..link::FROZEN_AFTER {
        verdict = guard.woke(&[]);
    }
    assert_eq!(verdict, link::Verdict::Frozen, "the guard counted after the sleep");

    // The guard ends and another is started while the beat is held (third fix round,
    // point 4): each new one gets its one beat, whatever process id Windows gives it,
    // the old one's included; process ids aren't compared.
    let mut g = Guard::default();
    assert_eq!(beats.next_byte(false, || true, why), None, "the same guard");
    beats.start_anew(&mut g);
    assert_eq!(beats.next_byte(false, || true, why), Some(link::BEAT), "the first beat to the new guard");
    assert_eq!(beats.next_byte(false, || true, why), None);
    beats.start_anew(&mut g);
    let mut fresh = link::Link::default();
    let first = beats.next_byte(false, || true, why);
    assert_eq!(first, Some(link::BEAT), "and to the one after it");
    assert_eq!(beats.next_byte(false, || true, why), None);
    fresh.woke(&[first.unwrap()]);
    let mut verdict = link::Verdict::Wait;
    for _ in 0..link::FROZEN_AFTER {
        verdict = fresh.woke(&[]);
    }
    assert_eq!(verdict, link::Verdict::Frozen, "the new guard counted");
}

#[test]
fn a_service_that_stops_beating_is_frozen() {
    let (tx, mut watcher) = pipe();
    tx.send(vec![link::BEAT]).unwrap();
    let start = Instant::now();
    assert_eq!(watcher.watch(FAST, &|| false), Some(Verdict::Frozen));
    // Sixty wake-ups of a millisecond, not sixty seconds.
    assert!(start.elapsed() < Duration::from_secs(10));
    drop(tx);
    assert!(watcher.closed_within(Duration::from_secs(30)), "the pipe closing is seen afterwards");
}

#[test]
fn the_pipe_closing_means_the_service_is_gone() {
    let (tx, mut watcher) = pipe();
    tx.send(vec![link::BEAT, link::BEAT]).unwrap();
    drop(tx);
    assert_eq!(watcher.watch(FAST, &|| false), Some(Verdict::Gone { handed_back: false }));

    let (tx, mut watcher) = pipe();
    tx.send(vec![link::BEAT]).unwrap();
    tx.send(vec![link::HANDED_BACK]).unwrap();
    drop(tx);
    assert_eq!(watcher.watch(FAST, &|| false), Some(Verdict::Gone { handed_back: true }));
}

/// Setup's mark ends the watching at the next wake-up, a service that still beats
/// or stands still alike: the guard then ends without doing anything.
#[test]
fn setups_mark_stands_the_guard_down() {
    let (tx, mut watcher) = pipe();
    let looks = AtomicUsize::new(0);
    let marked = || looks.fetch_add(1, Ordering::SeqCst) >= 3;
    let beats = std::thread::spawn(move || {
        while tx.send(vec![link::BEAT]).is_ok() {
            std::thread::sleep(Duration::from_millis(1));
        }
    });
    assert_eq!(watcher.watch(FAST, &marked), None);
    assert_eq!(looks.load(Ordering::SeqCst), 4, "looked at each wake-up");
    drop(watcher);
    beats.join().unwrap();
}

#[test]
fn what_the_guard_does_once_the_service_is_gone_or_frozen() {
    let some = || true;
    let none = || false;
    let unasked = || panic!("the records aren't needed");
    // Setup works on the files: nothing, whatever the link said.
    for verdict in [Verdict::Frozen, Verdict::Gone { handed_back: false }, Verdict::Gone { handed_back: true }] {
        assert_eq!(act(verdict, true, &unasked), Act::StandDown);
    }
    // Frozen: the service is ended first, then the rescue (it finds what is left).
    assert_eq!(act(Verdict::Frozen, false, &unasked), Act::EndAndRescue);
    // Gone: a rescue only when something is recorded, after a crash or a quit alike.
    assert_eq!(act(Verdict::Gone { handed_back: false }, false, &some), Act::Rescue { handed_back: false });
    assert_eq!(act(Verdict::Gone { handed_back: true }, false, &some), Act::Rescue { handed_back: true });
    assert_eq!(act(Verdict::Gone { handed_back: true }, false, &none), Act::Nothing);
    assert_eq!(act(Verdict::Gone { handed_back: false }, false, &none), Act::Nothing);
}

/// Only Setup's mark counts: made by this account, the administrators or the system,
/// never by another account.
#[test]
fn setups_mark_is_trusted_only_from_this_account_or_administrators() {
    let own = Some("S-1-5-21-1-2-3-1001");
    assert!(made_by_setup("S-1-5-21-1-2-3-1001", own), "Setup for this account");
    assert!(made_by_setup("S-1-5-32-544", own), "Setup with administrator rights");
    assert!(made_by_setup("S-1-5-18", own));
    assert!(!made_by_setup("S-1-5-21-1-2-3-1002", own), "another account");
    assert!(!made_by_setup("S-1-5-21-1-2-3-1001", None), "this account's SID unknown");
}

/// Setup's mark counts only while Setup holds it: one that another program keeps
/// open after Setup let go of it (or ended) doesn't keep the guard from acting.
#[test]
fn setups_mark_counts_only_while_setup_holds_it() {
    let own = Some("S-1-5-21-1-2-3-1001");
    let admins = Some("S-1-5-32-544");
    assert!(mark_counts(admins, own, Some(0)), "held by Setup");
    assert!(mark_counts(own, own, Some(-1)), "held twice");
    assert!(!mark_counts(admins, own, Some(1)), "Setup let go of it, or ended");
    assert!(!mark_counts(admins, own, None), "its state can't be read");
    assert!(!mark_counts(Some("S-1-5-21-1-2-3-1002"), own, Some(0)), "another account's");
    assert!(!mark_counts(None, own, Some(0)), "its owner can't be read");
}

/// The guard starts with the service's flags, and not at all for a demo or with
/// `--no-guard`.
#[test]
fn which_runs_have_a_guard() {
    let ov = |no_guard: bool, guard_on_demo: bool| Overrides { no_guard, guard_on_demo, ..Default::default() };
    assert!(wanted(&ov(false, false), false));
    assert!(!wanted(&ov(true, false), false), "--no-guard");
    assert!(!wanted(&ov(false, false), true), "a demo");
    assert!(!wanted(&ov(true, true), true));
    assert!(wanted(&ov(false, true), true), "the tests' switch");
}

/// A guard started with `--demo` but without the tests' switch does nothing at all
/// (the service never starts one so).
#[test]
fn a_guard_for_a_demo_does_nothing() {
    let args: Vec<String> = [ARG, OF_ARG, "1", "--demo", "--config", "/nonexistent/config.json"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(command(&args), 0);
}

/// A quit tells the guard; when a new service follows (here the session's end) the
/// guard is ended before the process may go, so it never rescues meanwhile.
#[cfg(target_os = "linux")]
#[test]
fn the_guard_is_ended_when_a_new_service_follows() {
    let dir = std::env::temp_dir().join(format!("candela-guard-follows-{}", std::process::id()));
    let state = AppState::new(Config::default(), dir.join("config.json"), Overrides { no_hid: true, ..Default::default() });
    assert!(!new_service_comes(&state), "a quit: no other service comes");
    let child = Command::new("sleep").arg("60").stdin(Stdio::piped()).spawn().unwrap();
    let pid = child.id();
    let (tx, _rx) = mpsc::channel();
    lock(&GUARD).running = Some(Running { child, tx });
    crate::session_events::session_ending(&state);
    assert!(new_service_comes(&state));
    assert!(lock(&GUARD).running.is_none(), "ended and waited for");
    // (Reaped by `stand_down`: no such process any more.)
    // SAFETY: a signal 0 only asks whether the process exists.
    assert_ne!(unsafe { libc::kill(pid as libc::pid_t, 0) }, 0);
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(unix)]
#[test]
fn standing_down_ends_the_guard_at_once() {
    let mut child = Command::new("sleep").arg("60").spawn().unwrap();
    let start = Instant::now();
    stand_down(&mut child);
    assert!(child.try_wait().unwrap().is_some() && start.elapsed() < Duration::from_secs(5));
    // One that is gone already is no trouble.
    stand_down(&mut child);
}

// --- Started again, at most so often ---------------------------------------------------

/// A guard that keeps ending is started 5 times an hour at most. The sixth time none
/// starts: the log says so once (not "starting another"), and every page why none runs
/// and for how long. A start refused isn't counted; an hour after the first, one more may
/// start.
#[test]
fn a_guard_that_keeps_ending_isnt_started_a_sixth_time_within_the_hour() {
    let mut g = Guard::default();
    let first = Instant::now();
    for i in 0..MAX_STARTS {
        assert!(may_start(&mut g, first + Duration::from_secs(60 * i as u64)), "start {i}");
    }
    assert_eq!(view(g.down.as_ref(), first), serde_json::Value::Null, "it runs: nothing to show");
    let later = first + Duration::from_secs(600);
    assert!(!may_start(&mut g, later));
    assert!(g.at_limit, "said");
    assert_eq!(g.down, Some(Down::TooOften { again: first + HOUR }));
    assert_eq!(
        view(g.down.as_ref(), later),
        serde_json::json!({ "why": "too_often", "starts": MAX_STARTS, "again_in_s": 3000 })
    );
    // (`follow` asks every second.)
    assert!(!may_start(&mut g, later + Duration::from_secs(1)));
    assert_eq!(g.starts.len(), MAX_STARTS);
    assert!(may_start(&mut g, first + HOUR + Duration::from_secs(1)));
    assert!(!g.at_limit);
}

/// One that can't be started says why, and that stays the reason once the hour allows no
/// more tries.
#[test]
fn a_guard_that_cant_be_started_says_why() {
    let now = Instant::now();
    let mut g = Guard { down: Some(Down::Failed("no such file".into())), ..Default::default() };
    g.starts = std::iter::repeat_n(now, MAX_STARTS).collect();
    assert!(!may_start(&mut g, now));
    assert_eq!(view(g.down.as_ref(), now), serde_json::json!({ "why": "failed", "error": "no such file" }));
}

// --- The rescue ------------------------------------------------------------------------

type Sent = Arc<Mutex<Vec<String>>>;

/// A fan controller that writes down everything it is asked.
struct Fake {
    info: DeviceInfo,
    channels: Vec<FanChannel>,
    sent: Sent,
    /// What each channel was set to, as it reads back.
    duty: BTreeMap<String, f32>,
    /// Commands to this channel fail.
    broken: Option<&'static str>,
    /// This channel always reads 20 % (it doesn't take a speed).
    stuck: Option<&'static str>,
    /// This channel says "not yet" to its first so many sets.
    not_yet: Option<(&'static str, usize)>,
    /// This channel's release fails the first so many times (its set hasn't gone out).
    held: Option<(&'static str, usize)>,
    /// Commands to this channel find the device gone.
    gone: Option<&'static str>,
}

impl Fake {
    /// Its channels are rescued with one set, as their driver says.
    fn new(id: &str, channels: Vec<FanChannel>, sent: &Sent) -> Self {
        let channels = channels.into_iter().map(FanChannel::rescued_by_one_set).collect();
        Self {
            info: DeviceInfo {
                id: id.into(),
                name: "Fake".into(),
                vendor: "Test".into(),
                kind: DeviceKind::Cooler,
                driver: "test".into(),
                location: "memory".into(),
                serial: None,
                firmware: None,
                product: None,
            },
            channels,
            sent: Arc::clone(sent),
            duty: BTreeMap::new(),
            broken: None,
            stuck: None,
            not_yet: None,
            held: None,
            gone: None,
        }
    }

    fn say(&self, what: String) {
        self.sent.lock().unwrap().push(format!("{} {what}", self.info.id));
    }
}

impl Device for Fake {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }
    fn zones(&self) -> &[ZoneInfo] {
        &[]
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities::live(30.0)
    }
    fn start(&mut self) -> DeviceResult<()> {
        self.say("start".into());
        Ok(())
    }
    fn write_frame(&mut self, _colors: &[Rgb]) -> DeviceResult<()> {
        self.say("frame".into());
        Ok(())
    }
    fn stop(&mut self) -> DeviceResult<()> {
        self.say("stop".into());
        Ok(())
    }
    fn fan_channels(&self) -> Vec<FanChannel> {
        self.channels.clone()
    }
    fn set_fan(&mut self, channel: &str, set: FanSet) -> DeviceResult<()> {
        self.say(format!("{channel} {set:?}"));
        if self.broken == Some(channel) {
            return Err(DeviceError::Io("pipe".into()));
        }
        if self.gone == Some(channel) {
            return Err(DeviceError::Disconnected);
        }
        if let Some((c, n)) = &mut self.not_yet
            && *c == channel
            && set != FanSet::Release
            && *n > 0
        {
            *n -= 1;
            return Err(DeviceError::Unsupported("waiting for the cooler".into()));
        }
        if let Some((c, n)) = &mut self.held
            && *c == channel
            && set == FanSet::Release
            && *n > 0
        {
            *n -= 1;
            return Err(DeviceError::Io("not out yet".into()));
        }
        if let FanSet::Duty(d) = set {
            self.duty.insert(channel.into(), d);
        }
        Ok(())
    }
    fn fan_readings(&mut self) -> Vec<FanReading> {
        self.say("read".into());
        self.channels
            .iter()
            .map(|c| {
                let duty = if self.stuck == Some(c.id.as_str()) { Some(20.0) } else { self.duty.get(&c.id).copied() };
                FanReading::new(c.id.clone(), Some(1000), duty)
            })
            .collect()
    }
}

/// Hands out the devices it holds, and says what it was asked for.
#[derive(Default)]
struct Opener {
    devices: Mutex<Vec<Box<dyn Device>>>,
    asked: Mutex<Vec<Vec<(String, String)>>>,
}

impl Open for Opener {
    fn open(&self, wanted: &[Entry], _cfg: &Config, _ov: &Overrides) -> Vec<Box<dyn Device>> {
        self.asked.lock().unwrap().push(wanted.iter().map(Entry::key).collect());
        std::mem::take(&mut *self.devices.lock().unwrap())
    }
}

fn opener(devices: Vec<Fake>) -> Arc<Opener> {
    Arc::new(Opener {
        devices: Mutex::new(devices.into_iter().map(|d| Box::new(d) as Box<dyn Device>).collect()),
        ..Default::default()
    })
}

/// A job whose configuration is in a folder of its own.
fn job(name: &str) -> Job {
    let dir = std::env::temp_dir().join(format!("candela-guard-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    Job { config: dir.join("config.json"), ..Default::default() }
}

fn hid() -> Place {
    Place::Hid { vid: 0x1234, pid: 0x5678, path: "/dev/hidraw-test".into(), experimental: false }
}

fn entry(device: &str, channel: &str, kind: FanKind, rescue: Rescue, place: Place) -> Entry {
    Entry {
        device: device.into(),
        driver: "test".into(),
        vendor: "Test".into(),
        name: "Fake".into(),
        place,
        channel: channel.into(),
        kind,
        rescue,
        rescued_by: RescueBy::OneSet,
    }
}

/// The emergency service leaves a controller to its maker's program while it runs, but
/// never one of Corsair's older Asetek coolers to iCUE or its Corsair service: on WinUSB
/// and on Linux iCUE can't have it, and through Corsair's driver a try iCUE keeps from
/// the cooler just fails and is tried again.
#[test]
fn the_rescue_never_leaves_an_asetek_cooler_to_icue() {
    let running = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
    let cooler = Entry {
        driver: candela_drivers::asetek::DRIVER.into(),
        vendor: "Corsair".into(),
        ..entry("asetek:1b1c:0c12:3-1", "pump", FanKind::Pump, Rescue::Full, hid())
    };
    for names in [&["icue"][..], &["corsair.service"], &["icue", "corsairservice"], &[]] {
        assert_eq!(rescue::left_to_program(&cooler, &running(names)), None, "{names:?}");
    }
    let msi = Entry {
        driver: candela_drivers::msi_coreliquid::DRIVER.into(),
        vendor: "MSI".into(),
        ..entry("msi", "pump", FanKind::Pump, Rescue::Full, hid())
    };
    let why = rescue::left_to_program(&msi, &running(&["ledkeeper2"])).unwrap();
    assert!(why.ends_with("runs, and runs these fans"), "{why}");
    assert_eq!(rescue::left_to_program(&msi, &running(&["explorer"])), None);
}

fn records(job: &Job, entries: &[Entry]) -> RecordFile {
    let file = RecordFile::next_to(&job.config);
    file.store(entries).unwrap();
    file
}

/// The rescue's times in milliseconds: a pause of 1, tries for 60, a device 2000.
const QUICK: rescue::Timing = rescue::Timing {
    pause: Duration::from_millis(1),
    try_for: Duration::from_millis(60),
    per_device: Duration::from_millis(2000),
    in_all: Duration::from_millis(5000),
};

fn run(job: &Job, open: &Arc<Opener>) -> Vec<(String, String)> {
    run_timed(job, open, QUICK)
}

fn run_timed(job: &Job, open: &Arc<Opener>, timing: rescue::Timing) -> Vec<(String, String)> {
    let cfg = Config::default();
    rescue::channels_timed(job, &cfg, &job_overrides(job), Arc::clone(open) as Arc<dyn Open>, timing)
}

/// How often `what` was sent.
fn times(sent: &Sent, what: &str) -> usize {
    sent.lock().unwrap().iter().filter(|s| **s == what).count()
}

fn job_overrides(job: &Job) -> Overrides {
    Overrides { no_hid: job.no_hid, experimental: job.experimental, ..Default::default() }
}

fn cleanup(job: &Job) {
    let _ = std::fs::remove_dir_all(job.config.parent().unwrap());
}

/// Each recorded channel gets its rescue and nothing else: a pump's device first
/// and its pump first, full speed or the hand-back, read back once a round, then
/// let go of; never started, stopped or sent a colour. The records are empty
/// afterwards.
#[test]
fn a_rescue_sends_full_speed_or_the_hand_back_and_nothing_else() {
    let job = job("rescue");
    let sent = Sent::default();
    let cooler = Fake::new(
        "cooler",
        vec![FanChannel::fan("fan2", "Fans", 3), FanChannel::pump("pump", "Pump", 50.0)],
        &sent,
    );
    let hub = Fake::new("hub", vec![FanChannel::fan("fan1", "Port 1", 1)], &sent);
    let file = records(
        &job,
        &[
            entry("hub", "fan1", FanKind::Fan, Rescue::Full, hid()),
            entry("cooler", "fan2", FanKind::Fan, Rescue::Hardware, hid()),
            entry("cooler", "pump", FanKind::Pump, Rescue::Full, hid()),
        ],
    );
    let open = opener(vec![hub, cooler]);
    let mut done = run(&job, &open);
    done.sort();
    assert_eq!(
        done,
        [("cooler", "fan2"), ("cooler", "pump"), ("hub", "fan1")].map(|(d, c)| (d.to_string(), c.to_string()))
    );
    assert_eq!(
        *sent.lock().unwrap(),
        [
            "cooler pump Duty(100.0)",
            "cooler fan2 Hardware",
            "cooler read",
            "cooler pump Release",
            "cooler fan2 Release",
            "hub fan1 Duty(100.0)",
            "hub read",
            "hub fan1 Release",
        ]
    );
    assert_eq!(open.asked.lock().unwrap().len(), 1, "the devices are opened once");
    assert!(!file.exists(), "nothing left: the file goes");
    cleanup(&job);
}

/// Two fan hubs with one serial number: the one whose port id is recorded is that twin,
/// the other keeps the id, whichever the system lists first; each gets its own set.
#[test]
fn twins_are_rescued_by_their_ports_in_either_order() {
    let (one, two) = ("/dev/no-such-hid-1", "/dev/no-such-hid-2");
    let second = crate::devices::twin::id("hub", two);
    for flip in [false, true] {
        let job = job(&format!("twins-{flip}"));
        let entries = [
            entry("hub", "fan1", FanKind::Fan, Rescue::Full, hid()),
            entry(&second, "fan1", FanKind::Fan, Rescue::Hardware, hid()),
        ];
        records(&job, &entries);
        let (sent_one, sent_two) = (Sent::default(), Sent::default());
        let hub = |path: &str, sent: &Sent| {
            let mut hub = Fake::new("hub", vec![FanChannel::fan("fan1", "Port 1", 1)], sent);
            hub.info.location = path.into();
            (Box::new(hub) as Box<dyn Device>, path.to_string())
        };
        let mut found = vec![hub(one, &sent_one), hub(two, &sent_two)];
        if flip {
            found.reverse();
        }
        let open = Arc::new(Opener { devices: Mutex::new(rescue::twins(found, &entries)), ..Default::default() });
        let mut done = run(&job, &open);
        done.sort();
        let mut want = vec![("hub".to_string(), "fan1".to_string()), (second.clone(), "fan1".to_string())];
        want.sort();
        assert_eq!(done, want, "flipped: {flip}");
        assert_eq!(times(&sent_one, "hub fan1 Duty(100.0)"), 1, "flipped: {flip}: {sent_one:?}");
        assert_eq!(times(&sent_one, "hub fan1 Hardware"), 0, "flipped: {flip}: {sent_one:?}");
        assert_eq!(times(&sent_two, "hub fan1 Hardware"), 1, "flipped: {flip}: {sent_two:?}");
        assert_eq!(times(&sent_two, "hub fan1 Duty(100.0)"), 0, "flipped: {flip}: {sent_two:?}");
        cleanup(&job);
    }
}

/// Only the hub with the plain id has fans recorded, and the system lists the other one
/// first: the one at the recorded place gets the set, the other one nothing.
#[test]
fn the_twin_at_the_recorded_place_is_the_one_rescued() {
    let (one, two) = ("/dev/no-such-hid-1", "/dev/no-such-hid-2");
    let job = job("twins-recorded");
    let at_two = Place::Hid { vid: 0x1234, pid: 0x5678, path: two.into(), experimental: false };
    let entries = [entry("hub", "fan1", FanKind::Fan, Rescue::Full, at_two)];
    records(&job, &entries);
    let (sent_one, sent_two) = (Sent::default(), Sent::default());
    let hub = |path: &str, sent: &Sent| {
        let mut hub = Fake::new("hub", vec![FanChannel::fan("fan1", "Port 1", 1)], sent);
        hub.info.location = path.into();
        (Box::new(hub) as Box<dyn Device>, path.to_string())
    };
    let found = vec![hub(one, &sent_one), hub(two, &sent_two)];
    let open = Arc::new(Opener { devices: Mutex::new(rescue::twins(found, &entries)), ..Default::default() });
    assert_eq!(run(&job, &open), [("hub".to_string(), "fan1".to_string())]);
    assert_eq!(times(&sent_two, "hub fan1 Duty(100.0)"), 1, "{sent_two:?}");
    assert!(sent_one.lock().unwrap().is_empty(), "{sent_one:?}");
    cleanup(&job);
}

/// A device that isn't there keeps its entries; so does a channel that keeps failing
/// until its device's time is up, or that doesn't read back what it was set to. The
/// others go.
#[test]
fn what_could_not_be_rescued_stays_recorded() {
    let job = job("stays");
    let sent = Sent::default();
    let mut hub = Fake::new(
        "hub",
        vec![FanChannel::fan("fan1", "Port 1", 1), FanChannel::fan("fan2", "Port 2", 1), FanChannel::fan("fan3", "Port 3", 1)],
        &sent,
    );
    hub.broken = Some("fan1");
    hub.stuck = Some("fan2");
    let file = records(
        &job,
        &[
            entry("hub", "fan1", FanKind::Fan, Rescue::Full, hid()),
            entry("hub", "fan2", FanKind::Fan, Rescue::Full, hid()),
            entry("hub", "fan3", FanKind::Fan, Rescue::Full, hid()),
            entry("gone", "pump", FanKind::Pump, Rescue::Full, hid()),
        ],
    );
    let open = opener(vec![hub]);
    assert_eq!(run(&job, &open), [("hub".to_string(), "fan3".to_string())]);
    for channel in ["fan1", "fan2"] {
        let tries = times(&sent, &format!("hub {channel} Duty(100.0)"));
        assert!(tries >= 3, "{channel}: tried again and again, {tries} times");
    }
    assert_eq!(times(&sent, "hub fan3 Duty(100.0)"), 1, "once is enough");
    let left: Vec<_> = file.load().unwrap().iter().map(Entry::key).collect();
    assert_eq!(left, [("hub", "fan1"), ("hub", "fan2"), ("gone", "pump")].map(|(d, c)| (d.to_string(), c.to_string())));
    cleanup(&job);
}

/// A device a rule opened like a fan hub, in a run from before such rules were
/// refused: the rescue looks for devices with the rules a scan uses, which leave
/// that rule out, so detection matches nothing for it (nor would it with the rule
/// handed over unchecked). Its record ends where every device that isn't there
/// ends: its entries stay, nothing is sent, and nothing crashes.
#[test]
fn a_device_a_rule_opened_like_a_fan_hub_is_not_opened() {
    use candela_drivers::{Interface, Matcher, rules::DeviceRule};
    let mut job = job("rule-like-fan-hub");
    job.experimental = true;
    let dir = job.config.parent().unwrap().join("devices");
    std::fs::create_dir_all(&dir).unwrap();
    let rule = |id: &str, pid: &str, like: [&str; 2]| {
        serde_json::json!({ "format": "candela.device/1", "id": id, "name": "Test", "vendor": "Test",
            "usb": { "vid": "0cf2", "pid": pid }, "like": { "vid": like[0], "pid": like[1] } })
    };
    let hub_rule = rule("test.fan_hub", "a1f0", ["0cf2", "a102"]);
    std::fs::write(dir.join("hub.json"), hub_rule.to_string()).unwrap();
    std::fs::write(dir.join("aura.json"), rule("test.aura", "a1f1", ["0b05", "19af"]).to_string()).unwrap();
    let rules = rescue::rules_for(&dir, true);
    assert_eq!(rules.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["test.aura"]);
    assert!(rescue::rules_for(&dir, false).is_empty(), "no rules without experimental drivers");
    // The hub's own interface, with the rule's ids.
    let hub = candela_drivers::lianli_uni_hub_slinf::SUPPORTED.iter().find(|e| e.pid == Some(0xA102)).unwrap();
    let at = |pid: u16, e: &candela_drivers::SupportedDevice| {
        Interface::new(0x0CF2, pid, e.interface.unwrap_or(0), e.usage_page.unwrap_or(0xFF72), e.usage.unwrap_or(0xA1), "/dev/hidraw-test")
    };
    assert!(Matcher::new(&rules).find(&at(0xA1F0, hub)).is_none());
    let unchecked: DeviceRule = serde_json::from_value(hub_rule).unwrap();
    assert!(Matcher::new(std::slice::from_ref(&unchecked)).find(&at(0xA1F0, hub)).is_none());
    // The allowed rule's device is found, as in a scan.
    let aura = candela_drivers::rules::known_hid(candela_drivers::rules::UsbId { vid: 0x0B05, pid: 0x19AF }).unwrap();
    assert!(Matcher::new(&rules).find(&at(0xA1F1, aura)).and_then(|m| m.rule).is_some());

    // Its record: the device isn't there; the entry stays.
    let sent = Sent::default();
    let place = Place::Hid { vid: 0x0CF2, pid: 0xA1F0, path: "/dev/hidraw-test".into(), experimental: true };
    let file = records(&job, &[entry("lianli_uni_hub_slinf:0cf2:a1f0:usb-1", "port1", FanKind::Fan, Rescue::Full, place)]);
    let open = opener(Vec::new());
    assert!(run(&job, &open).is_empty());
    assert!(sent.lock().unwrap().is_empty());
    assert_eq!(file.load().unwrap().len(), 1, "its entry stays");
    cleanup(&job);
}

/// A driver that says "not yet" (the Galahad II LCD until its start-up is done) is
/// asked again after a pause, until its speed goes out: then it is at full speed.
#[test]
fn not_yet_is_asked_again_after_a_pause() {
    let job = job("not-yet");
    let sent = Sent::default();
    let mut cooler = Fake::new("cooler", vec![FanChannel::pump("pump", "Pump", 50.0)], &sent);
    cooler.not_yet = Some(("pump", 4));
    let file = records(&job, &[entry("cooler", "pump", FanKind::Pump, Rescue::Full, hid())]);
    let open = opener(vec![cooler]);
    let pause = Duration::from_millis(20);
    let start = Instant::now();
    let done = run_timed(&job, &open, rescue::Timing { pause, try_for: Duration::from_secs(5), ..QUICK });
    assert_eq!(done, [("cooler".to_string(), "pump".to_string())]);
    assert_eq!(times(&sent, "cooler pump Duty(100.0)"), 5, "four times not yet, then done");
    assert!(start.elapsed() >= pause * 4, "a pause before each try again");
    assert!(!file.exists());
    cleanup(&job);
}

/// A device that went away isn't tried again; its entry stays.
#[test]
fn a_device_that_went_away_is_not_tried_again() {
    let job = job("went-away");
    let sent = Sent::default();
    let mut hub = Fake::new("hub", vec![FanChannel::fan("fan1", "Port 1", 1)], &sent);
    hub.gone = Some("fan1");
    let file = records(&job, &[entry("hub", "fan1", FanKind::Fan, Rescue::Full, hid())]);
    let open = opener(vec![hub]);
    assert!(run(&job, &open).is_empty());
    assert_eq!(times(&sent, "hub fan1 Duty(100.0)"), 1);
    assert_eq!(file.load().unwrap().len(), 1);
    cleanup(&job);
}

/// A fan taken out after a power cut: its device lists its channels without it, and a try
/// fails, so its entry goes and the next start doesn't wait for it again. The fan there is
/// done; a device that lists no channels (yet) keeps the entry.
#[test]
fn a_channel_its_device_no_longer_has_leaves_the_records() {
    let job = job("not-there");
    let sent = Sent::default();
    let mut hub = Fake::new("hub", vec![FanChannel::fan("fan1", "Port 1", 1)], &sent);
    hub.broken = Some("fan9");
    let file = records(
        &job,
        &[entry("hub", "fan1", FanKind::Fan, Rescue::Full, hid()), entry("hub", "fan9", FanKind::Fan, Rescue::Full, hid())],
    );
    assert_eq!(run(&job, &opener(vec![hub])), [("hub".to_string(), "fan1".to_string())]);
    assert!(!file.exists(), "{:?}", file.load());
    cleanup(&job);
    let job = self::job("lists-none");
    let sent = Sent::default();
    let mut hub = Fake::new("hub", Vec::new(), &sent);
    hub.broken = Some("fan9");
    let file = records(&job, &[entry("hub", "fan9", FanKind::Fan, Rescue::Full, hid())]);
    assert!(run(&job, &opener(vec![hub])).is_empty());
    assert_eq!(file.load().unwrap().len(), 1);
    cleanup(&job);
}

/// A release that fails (the driver only noted the set, it hasn't gone out) means
/// the channel isn't done: it is asked again, and done once its release goes through.
#[test]
fn a_set_that_hasnt_gone_out_is_not_done() {
    let job = job("held");
    let sent = Sent::default();
    let mut hub = Fake::new("hub", vec![FanChannel::fan("fan1", "Port 1", 1)], &sent);
    hub.held = Some(("fan1", 2));
    let file = records(&job, &[entry("hub", "fan1", FanKind::Fan, Rescue::Full, hid())]);
    let open = opener(vec![hub]);
    assert_eq!(run(&job, &open), [("hub".to_string(), "fan1".to_string())]);
    assert_eq!(times(&sent, "hub fan1 Duty(100.0)"), 3);
    assert_eq!(times(&sent, "hub fan1 Release"), 3);
    assert!(!file.exists());
    cleanup(&job);
    // One that never goes out stays recorded.
    let job = self::job("held-for-good");
    let sent = Sent::default();
    let mut hub = Fake::new("hub", vec![FanChannel::fan("fan1", "Port 1", 1)], &sent);
    hub.held = Some(("fan1", usize::MAX));
    let file = records(&job, &[entry("hub", "fan1", FanKind::Fan, Rescue::Full, hid())]);
    assert!(run(&job, &opener(vec![hub])).is_empty());
    assert_eq!(file.load().unwrap().len(), 1);
    cleanup(&job);
}

/// The device's own tries stop before its time is up, so what was done is reported
/// and leaves the records, whatever the rest does.
#[test]
fn what_was_done_is_reported_before_a_devices_time_is_up() {
    let job = job("time-up");
    let sent = Sent::default();
    let mut hub = Fake::new("hub", vec![FanChannel::fan("fan1", "Port 1", 1), FanChannel::fan("fan2", "Port 2", 1)], &sent);
    hub.not_yet = Some(("fan2", usize::MAX));
    let file = records(
        &job,
        &[entry("hub", "fan1", FanKind::Fan, Rescue::Full, hid()), entry("hub", "fan2", FanKind::Fan, Rescue::Full, hid())],
    );
    let open = opener(vec![hub]);
    let timing = rescue::Timing {
        pause: Duration::from_millis(10),
        try_for: Duration::from_millis(150),
        per_device: Duration::from_secs(10),
        ..QUICK
    };
    let start = Instant::now();
    assert_eq!(run_timed(&job, &open, timing), [("hub".to_string(), "fan1".to_string())]);
    assert!(start.elapsed() < Duration::from_secs(10), "it ended by itself");
    assert_eq!(file.load().unwrap().iter().map(|e| e.channel.as_str()).collect::<Vec<_>>(), ["fan2"]);
    cleanup(&job);
}

/// How a channel can be rescued is decided by its entry, without opening anything:
/// one whose driver has no rescue yet is left as it is and keeps its entry, one that
/// goes back to its own control by itself is left too and its entry goes. Neither is
/// opened.
#[test]
fn not_known_and_by_itself_open_nothing() {
    let job = job("kinds");
    let sent = Sent::default();
    let not_known = Entry { rescued_by: RescueBy::NotKnown, ..entry("hub", "fan1", FanKind::Fan, Rescue::Full, hid()) };
    let itself = Entry { rescued_by: RescueBy::Itself, ..entry("link", "fan1", FanKind::Fan, Rescue::Hardware, hid()) };
    let file = records(&job, &[not_known.clone(), itself]);
    let open = opener(vec![
        Fake::new("hub", vec![FanChannel::fan("fan1", "Port 1", 1)], &sent),
        Fake::new("link", vec![FanChannel::fan("fan1", "Fan 1", 1)], &sent),
    ]);
    assert!(run(&job, &open).is_empty());
    assert!(open.asked.lock().unwrap().is_empty(), "nothing opened");
    assert!(sent.lock().unwrap().is_empty());
    assert_eq!(file.load().unwrap(), [not_known]);
    cleanup(&job);
    // A device that says now that its driver has no rescue (an entry from another
    // version) is left alone too.
    let job = self::job("kinds-device");
    let sent = Sent::default();
    let mut hub = Fake::new("hub", vec![FanChannel::fan("fan1", "Port 1", 1), FanChannel::fan("fan2", "Port 2", 1)], &sent);
    hub.channels[1].rescued_by = RescueBy::NotKnown;
    let file = records(
        &job,
        &[entry("hub", "fan1", FanKind::Fan, Rescue::Full, hid()), entry("hub", "fan2", FanKind::Fan, Rescue::Full, hid())],
    );
    assert_eq!(run(&job, &opener(vec![hub])), [("hub".to_string(), "fan1".to_string())]);
    assert!(sent.lock().unwrap().iter().all(|s| !s.contains("fan2")), "{:?}", sent.lock().unwrap());
    assert_eq!(file.load().unwrap().iter().map(|e| e.channel.as_str()).collect::<Vec<_>>(), ["fan2"]);
    cleanup(&job);
}

/// With `--no-hid` no recorded device is opened, and the real opener doesn't look
/// for any either: the entries stay for a run with native drivers.
#[test]
fn a_rescue_with_no_hid_opens_nothing() {
    let mut job = job("no-hid");
    job.no_hid = true;
    let sent = Sent::default();
    let file = records(
        &job,
        &[
            entry("hub", "fan1", FanKind::Fan, Rescue::Full, hid()),
            entry("aio", "pump", FanKind::Pump, Rescue::Full, Place::Aio {
                vid: 1,
                pid: 2,
                path: "x".into(),
                experimental: false,
            }),
            entry("flex", "fan1", FanKind::Fan, Rescue::Full, Place::Usb {
                vid: 1,
                pid: 2,
                path: "x".into(),
                experimental: false,
            }),
        ],
    );
    let open = opener(vec![Fake::new("hub", vec![FanChannel::fan("fan1", "Port 1", 1)], &sent)]);
    assert!(run(&job, &open).is_empty());
    assert!(open.asked.lock().unwrap().is_empty(), "nothing opened");
    assert!(sent.lock().unwrap().is_empty());
    assert_eq!(file.load().unwrap().len(), 3, "kept");
    // The real opener: nothing real without native drivers (it returns before any
    // search for USB devices).
    let real = rescue::RealOpen::next_to(&job.config);
    assert!(real.open(&file.load().unwrap(), &Config::default(), &job_overrides(&job)).is_empty());
    let off = Config { hid: false, ..Default::default() };
    assert!(real.open(&file.load().unwrap(), &off, &Overrides::default()).is_empty(), "native drivers off");
    cleanup(&job);
}

/// Experimental drivers off leave a wireless cluster alone; a device found another
/// way (OpenRGB, the network) is never opened by the rescue.
#[test]
fn a_rescue_leaves_what_it_may_not_open() {
    let job = job("refused");
    let sent = Sent::default();
    let file = records(
        &job,
        &[
            entry("cluster", "fan1", FanKind::Fan, Rescue::Full, Place::Wireless),
            entry("server", "fan1", FanKind::Fan, Rescue::Full, Place::Other { what: "OpenRGB".into() }),
            entry("virtual", "fan1", FanKind::Fan, Rescue::Full, Place::Virtual),
        ],
    );
    let open = opener(vec![Fake::new("cluster", vec![FanChannel::fan("fan1", "Fan 1", 1)], &sent)]);
    assert!(run(&job, &open).is_empty());
    assert!(open.asked.lock().unwrap().is_empty() && sent.lock().unwrap().is_empty());
    assert_eq!(file.load().unwrap().len(), 3);
    cleanup(&job);
}

/// The tests' switch rescues the demo's virtual devices and nothing real.
#[test]
fn a_demo_rescue_touches_virtual_devices_only() {
    let mut job = job("demo");
    job.demo = true;
    let sent = Sent::default();
    let file = records(
        &job,
        &[
            entry("virtual", "fan1", FanKind::Fan, Rescue::Full, Place::Virtual),
            entry("hub", "fan1", FanKind::Fan, Rescue::Full, hid()),
        ],
    );
    let open = opener(vec![
        Fake::new("virtual", vec![FanChannel::fan("fan1", "Fan 1", 1)], &sent),
        Fake::new("hub", vec![FanChannel::fan("fan1", "Port 1", 1)], &sent),
    ]);
    assert_eq!(run(&job, &open), [("virtual".to_string(), "fan1".to_string())]);
    assert_eq!(*open.asked.lock().unwrap(), [vec![("virtual".to_string(), "fan1".to_string())]]);
    assert!(sent.lock().unwrap().iter().all(|s| s.starts_with("virtual ")));
    assert_eq!(file.load().unwrap().iter().map(|e| e.device.as_str()).collect::<Vec<_>>(), ["hub"]);
    cleanup(&job);
}

/// A records file that can't be read is left as it is, and nothing is opened.
#[test]
fn a_broken_records_file_is_left_alone() {
    let job = job("broken");
    let file = RecordFile::next_to(&job.config);
    std::fs::write(file.path(), "{ not json").unwrap();
    let open = opener(Vec::new());
    assert!(run(&job, &open).is_empty());
    assert!(open.asked.lock().unwrap().is_empty());
    assert_eq!(std::fs::read_to_string(file.path()).unwrap(), "{ not json");
    cleanup(&job);
}

/// Nothing recorded: the rescue opens nothing and takes no claim.
#[test]
fn without_records_a_rescue_does_nothing() {
    let job = job("nothing");
    assert!(!job.anything());
    assert_eq!(rescue::run(&job, false), rescue::Done { nothing: true, ..Default::default() });
    cleanup(&job);
}
