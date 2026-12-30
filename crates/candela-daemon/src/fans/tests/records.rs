//! The emergency service's records of the channels fan control takes over
//! (`guard/records.rs`): written before the first write, gone once let go of.

use super::*;
use crate::guard::records::{Place, RecordFile, Rescue};

/// Whether the records held an entry for a channel when it was written to.
type Seen = Arc<Mutex<Vec<(String, FanSet, bool)>>>;

/// A cooler that looks at the records each time it is told a speed.
struct Witness {
    info: DeviceInfo,
    file: RecordFile,
    seen: Seen,
}

impl Device for Witness {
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
        Ok(())
    }
    fn write_frame(&mut self, _colors: &[Rgb]) -> DeviceResult<()> {
        Ok(())
    }
    fn stop(&mut self) -> DeviceResult<()> {
        Ok(())
    }
    fn fan_channels(&self) -> Vec<FanChannel> {
        vec![FanChannel::pump("pump", "Pump", 50.0).rescued_by_one_set(), FanChannel::fan("fans", "Fans", 3)]
    }
    fn set_fan(&mut self, channel: &str, set: FanSet) -> DeviceResult<()> {
        let recorded = self.file.load().unwrap().iter().any(|e| e.device == self.info.id && e.channel == channel);
        self.seen.lock().unwrap().push((channel.to_string(), set, recorded));
        Ok(())
    }
    fn fan_readings(&mut self) -> Vec<FanReading> {
        self.fan_channels().iter().map(|c| FanReading::new(c.id.clone(), Some(1000), None)).collect()
    }
}

/// A rig with the witness at a HID path, the records opened as `demo` would.
fn witness(name: &str, demo: bool) -> (Rig, RecordFile, Seen) {
    let rig = Rig::new(name);
    std::fs::create_dir_all(&rig.dir).unwrap();
    let file = RecordFile::next_to(&rig.state.config_path);
    let seen = Seen::default();
    let (rec, _) = Recorder::new("test:witness");
    let device = Witness { info: rec.info, file: file.clone(), seen: Arc::clone(&seen) };
    rig.state.devices.adopt_hid(Box::new(device), "/dev/hidraw-test", (0x1234, 0x5678));
    rig.state.fans.open_records(&rig.state.config_path, demo);
    (rig, file, seen)
}

fn recorded(file: &RecordFile) -> Vec<(String, Rescue)> {
    file.load().unwrap().into_iter().map(|e| (e.channel, e.rescue)).collect()
}

#[test]
fn a_channel_is_recorded_before_its_first_write_and_let_go_of_afterwards() {
    let (rig, file, seen) = witness("records", false);
    tick(&rig.state);
    assert!(seen.lock().unwrap().is_empty() && !file.exists(), "nothing taken over, nothing recorded");
    rig.set("test:witness", "fans", fixed(40.0));
    tick(&rig.state);
    assert_eq!(*seen.lock().unwrap(), [("fans".to_string(), FanSet::Duty(40.0), true)], "recorded before the write");
    let entry = &file.load().unwrap()[0];
    assert_eq!(
        entry.place,
        Place::Hid { vid: 0x1234, pid: 0x5678, path: "/dev/hidraw-test".into(), experimental: true }
    );
    // A fan that goes back to the motherboard when Candela stops is handed back; a
    // pump, whose exit setting is a speed, gets full speed.
    rig.set("test:witness", "pump", fixed(60.0));
    tick(&rig.state);
    assert!(seen.lock().unwrap().contains(&("pump".to_string(), FanSet::Duty(60.0), true)));
    assert_eq!(recorded(&file), [("fans".into(), Rescue::Hardware), ("pump".into(), Rescue::Full)]);
    // With how its driver says it can be rescued, for the emergency service to decide
    // without opening anything.
    let by: Vec<_> = file.load().unwrap().into_iter().map(|e| e.rescued_by).collect();
    assert_eq!(by, [candela_core::RescueBy::NotKnown, candela_core::RescueBy::OneSet]);
    // Back to unmanaged: once its exit setting went out and it was released, its
    // entry goes.
    rig.set("test:witness", "fans", FanConfig::default());
    for _ in 0..10 {
        tick(&rig.state);
    }
    assert!(seen.lock().unwrap().iter().any(|(c, s, _)| c == "fans" && *s == FanSet::Release));
    assert_eq!(recorded(&file), [("pump".into(), Rescue::Full)]);
    assert!(seen.lock().unwrap().iter().all(|(_, _, recorded)| *recorded), "every write found its entry");
    // The service stops: the workers hand the fans back, then the records of what got
    // its exit setting go, and with them the file.
    rig.state.devices.hand_back_fans(Duration::from_secs(3));
    rig.state.fans.records_after_hand_back(&rig.state.devices.fans_left());
    assert!(!file.exists(), "a clean end leaves no file");
    // A round of fan control still under way records nothing any more.
    rig.set("test:witness", "fans", fixed(45.0));
    tick(&rig.state);
    assert!(!file.exists());
}

/// Windows ends the session (its window's thread alone does this, and may be the only
/// one that gets to it): fans handed back leave no records, or the next start would take
/// it for a crash and send pumps to full speed.
#[test]
fn the_end_of_the_session_leaves_no_records() {
    use crate::session_events::{End, session_ending_as};
    for (name, end) in [("records-power-off", End::PowerOff), ("records-sign-out", End::SignOut)] {
        let (rig, file, seen) = witness(name, false);
        rig.set("test:witness", "fans", fixed(40.0));
        rig.set("test:witness", "pump", fixed(60.0));
        tick(&rig.state);
        assert_eq!(recorded(&file).len(), 2);
        session_ending_as(&rig.state, end);
        assert!(seen.lock().unwrap().iter().any(|(c, s, _)| c == "pump" && *s == FanSet::Release), "{name}: handed back");
        assert!(!file.exists(), "{name}: {:?}", recorded(&file));
    }
}

/// A device that doesn't take its hand-back keeps its records: the emergency service
/// rescues it.
#[test]
fn a_device_that_wasnt_handed_back_at_the_end_keeps_its_records() {
    let (rig, file, _) = witness("records-kept", false);
    rig.set("test:witness", "fans", fixed(40.0));
    tick(&rig.state);
    rig.state.fans.records_after_hand_back(&["test:another".to_string()]);
    assert_eq!(recorded(&file), [("fans".into(), Rescue::Hardware)]);
    // It got through after all, late.
    rig.state.fans.records_after_hand_back(&["test:witness".to_string()]);
    assert!(!file.exists());
}

/// A demo (with the guard's test switch) records its virtual devices only, nothing
/// found on USB; without records opened nothing is written at all.
#[test]
fn a_demo_records_nothing_real() {
    let (rig, file, seen) = witness("records-demo", true);
    rig.set("test:witness", "fans", fixed(40.0));
    tick(&rig.state);
    assert_eq!(*seen.lock().unwrap(), [("fans".to_string(), FanSet::Duty(40.0), false)]);
    assert!(!file.exists());
    drop(rig);

    let rig = Rig::new("records-none");
    std::fs::create_dir_all(&rig.dir).unwrap();
    let (rec, log) = Recorder::new("test:rec");
    rig.state.devices.adopt_hid(Box::new(rec), "/dev/hidraw-test", (0x1234, 0x5678));
    rig.set("test:rec", "fans", fixed(40.0));
    tick(&rig.state);
    assert_eq!(taken(&log), [set("fans", FanSet::Duty(40.0))]);
    assert!(!RecordFile::next_to(&rig.state.config_path).exists());
}

/// A cooler whose driver steps aside for iCUE (Corsair's older Asetek coolers through
/// Corsair's driver): fan control's let-go of it can fail (iCUE has the cooler open), and
/// then the record stays for the emergency service, the channel shown as not let go
/// of; once the let-go gets through, the record goes.
#[test]
fn a_let_go_for_icue_that_cant_get_through_keeps_the_record() {
    let rig = Rig::new("records-steps-aside");
    std::fs::create_dir_all(&rig.dir).unwrap();
    let file = RecordFile::next_to(&rig.state.config_path);
    let (rec, log) = Recorder::new("test:asetek");
    let (mark, broken) = (Arc::clone(&rec.left_to), Arc::clone(&rec.broken));
    rig.state.devices.adopt_hid(Box::new(rec), "/dev/hidraw-test", (0x1234, 0x5678));
    rig.state.fans.open_records(&rig.state.config_path, false);
    rig.set("test:asetek", "pump", fixed(60.0));
    tick(&rig.state);
    assert_eq!(taken(&log), [set("pump", FanSet::Duty(60.0))]);
    let pump = || recorded(&file).into_iter().map(|(c, _)| c).collect::<Vec<_>>();
    assert_eq!(pump(), ["pump"]);
    *broken.lock().unwrap() = Some("pump");
    *mark.lock().unwrap() = Some("iCUE".into());
    wait_for_mark(&rig, "test:asetek", Some("iCUE"));
    for _ in 0..3 {
        tick(&rig.state);
        assert!(taken(&log).is_empty(), "nothing got through");
        assert_eq!(pump(), ["pump"], "kept for the emergency service");
        assert_eq!(rig.status("test:asetek", "pump").state, FanState::Error);
    }
    *broken.lock().unwrap() = None;
    for _ in 0..10 {
        tick(&rig.state);
    }
    assert_eq!(taken(&log), [set("pump", FanSet::Duty(100.0)), set("pump", FanSet::Release)], "once");
    assert!(pump().is_empty(), "let go of");
}

// --- Corsair's hubs: given back only as a whole, by their stop ------------------------

use crate::devices::Timing;
use crate::devices::testing::{FAST, Flaky, FlakyLog};
use crate::guard::records::Entry;
use crate::guard::rescue;

/// A COMMANDER CORE: its opening takes it, and only its stop gives it back.
const HUB: &str = "test:hub";

/// Its worker's pauses are short, but fan control's silence never sends full speed.
const HUB_TIMING: Timing = Timing { fan_deadman: Duration::from_secs(60), ..FAST };

/// A rig with the hub at a HID path, its pump kept at 60 % and recorded.
fn hub(name: &str) -> (Rig, RecordFile, Arc<Mutex<FlakyLog>>) {
    let rig = Rig::new(name);
    std::fs::create_dir_all(&rig.dir).unwrap();
    let file = RecordFile::next_to(&rig.state.config_path);
    let (dev, log) = Flaky::new(HUB);
    let dev = dev.with_kind(DeviceKind::Controller, candela_drivers::corsair_commander_core::DRIVER);
    log.lock().unwrap().whole = true;
    rig.state.devices.adopt_hid_timed(Box::new(dev), "/dev/hidraw-hub", (0x1b1c, 0x0c1c), HUB_TIMING);
    rig.state.fans.open_records(&rig.state.config_path, false);
    rig.set(HUB, "pump", fixed(60.0));
    wait_for("running", || hub_worker(&rig).state == WorkerState::Running);
    tick(&rig.state);
    assert_eq!(recorded(&file), [("pump".into(), Rescue::Hardware)]);
    (rig, file, log)
}

fn hub_worker(rig: &Rig) -> crate::devices::WorkerStatus {
    rig.state.devices.snapshot()[0].status.clone()
}

fn wait_for(what: &str, ok: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(30);
    while !ok() {
        assert!(Instant::now() < end, "never {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// A hub Candela only lights: its opening took its pump all the same, so the pump is
/// recorded while the hub is taken (handed back after a crash), though fan control never
/// sets it. Its stop lets go of the record.
#[test]
fn a_hub_only_lit_has_its_channels_recorded_while_it_is_taken() {
    let rig = Rig::new("records-hub-lit");
    std::fs::create_dir_all(&rig.dir).unwrap();
    let file = RecordFile::next_to(&rig.state.config_path);
    let (dev, log) = Flaky::new(HUB);
    let dev = dev.with_kind(DeviceKind::Controller, candela_drivers::corsair_commander_core::DRIVER);
    log.lock().unwrap().whole = true;
    rig.state.devices.adopt_hid_timed(Box::new(dev), "/dev/hidraw-hub", (0x1b1c, 0x0c1c), HUB_TIMING);
    rig.state.fans.open_records(&rig.state.config_path, false);
    wait_for("running", || hub_worker(&rig).state == WorkerState::Running);
    tick(&rig.state);
    assert!(log.lock().unwrap().fans.is_empty(), "nothing set");
    assert_eq!(recorded(&file), [("pump".into(), Rescue::Hardware)]);
    rig.state.fans.records_after_hand_back(&rig.state.devices.stop_all());
    assert!(!file.exists(), "a clean end leaves no file");
}

/// Its pump back on the hub's own control while the hub runs, then the hand-back of a
/// quit: neither gives the hub back, so a crash then finds the record. Its stop does.
#[test]
fn a_hub_keeps_its_records_until_its_stop_went_through() {
    let (rig, file, log) = hub("records-hub");
    rig.set(HUB, "pump", FanConfig::default());
    for _ in 0..10 {
        tick(&rig.state);
    }
    assert!(log.lock().unwrap().fans.iter().any(|(_, s)| *s == FanSet::Release), "let go of");
    assert_eq!(recorded(&file), [("pump".into(), Rescue::Hardware)], "the hub is still Candela's");
    rig.set(HUB, "pump", fixed(60.0));
    tick(&rig.state);
    rig.state.devices.hand_back_fans(Duration::from_secs(3));
    assert!(log.lock().unwrap().fans.ends_with(&[set("pump", FanSet::Hardware), set("pump", FanSet::Release)]));
    rig.state.fans.records_after_hand_back(&rig.state.devices.fans_left());
    assert_eq!(recorded(&file), [("pump".into(), Rescue::Hardware)], "a crash before the stop is rescued");
    assert_eq!(log.lock().unwrap().stops, 0);
    rig.state.fans.records_after_hand_back(&rig.state.devices.stop_all());
    assert_eq!(log.lock().unwrap().stops, 1);
    assert!(!file.exists(), "a clean end leaves no file");
}

/// Its pump left to the hub's own control during the session, then a quit whose stop
/// fails: fan control holds nothing of the pump any more, but the hub was never given
/// back, so the record stays for the emergency service.
#[test]
fn a_hub_let_go_of_before_a_quit_whose_stop_fails_keeps_its_records() {
    let (rig, file, log) = hub("records-hub-let-go");
    rig.set(HUB, "pump", FanConfig::default());
    for _ in 0..10 {
        tick(&rig.state);
    }
    assert!(log.lock().unwrap().fans.iter().any(|(_, s)| *s == FanSet::Release), "let go of");
    log.lock().unwrap().fail_stops = u32::MAX;
    rig.state.devices.hand_back_fans(Duration::from_secs(3));
    rig.state.fans.records_after_hand_back(&rig.state.devices.fans_left());
    rig.state.fans.records_after_hand_back(&rig.state.devices.stop_all());
    assert!(log.lock().unwrap().stops > 0);
    assert_eq!(recorded(&file), [("pump".into(), Rescue::Hardware)], "not given back");
}

/// The emergency service's opening: the one device a test has for it.
struct Hand(Mutex<Option<Box<dyn Device>>>);

impl rescue::Open for Hand {
    fn open(&self, _wanted: &[Entry], _cfg: &Config, _ov: &Overrides) -> Vec<Box<dyn Device>> {
        self.0.lock().unwrap().take().into_iter().collect()
    }
}

/// The hub's stop never goes through (another program holds its lock): its record stays
/// when the service has ended, and the emergency service's pass hands the hub back.
#[test]
fn a_hub_whose_stop_fails_keeps_its_records_for_the_emergency_service() {
    let (rig, file, log) = hub("records-hub-fails");
    log.lock().unwrap().fail_stops = u32::MAX;
    rig.state.devices.hand_back_fans(Duration::from_secs(3));
    rig.state.fans.records_after_hand_back(&rig.state.devices.fans_left());
    rig.state.fans.records_after_hand_back(&rig.state.devices.stop_all());
    assert!(log.lock().unwrap().stops > 0);
    assert_eq!(recorded(&file), [("pump".into(), Rescue::Hardware)], "not given back");

    let (fresh, told) = Flaky::new(HUB);
    let fresh = fresh.with_kind(DeviceKind::Controller, candela_drivers::corsair_commander_core::DRIVER);
    told.lock().unwrap().whole = true;
    let job = rescue::Job { config: rig.state.config_path.clone(), no_hid: false, experimental: true, demo: false };
    let ov = Overrides { experimental: true, ..Default::default() };
    let quick = rescue::Timing {
        pause: Duration::from_millis(1),
        try_for: Duration::from_millis(60),
        per_device: Duration::from_secs(2),
        in_all: Duration::from_secs(5),
    };
    let open = Arc::new(Hand(Mutex::new(Some(Box::new(fresh)))));
    let rescued = rescue::channels_timed(&job, &Config::default(), &ov, open, quick);
    assert_eq!(rescued, [(HUB.to_string(), "pump".to_string())]);
    assert_eq!(told.lock().unwrap().fans, [set("pump", FanSet::Hardware), set("pump", FanSet::Release)]);
    assert!(!file.exists(), "rescued: its record goes");
}

/// Paused while its stop fails: the record stays, and goes at the round after the stop
/// went through in the end.
#[test]
fn a_paused_hub_loses_its_records_once_its_stop_went_through() {
    let (rig, file, log) = hub("records-hub-paused");
    log.lock().unwrap().fail_stops = u32::MAX;
    rig.state.devices.set_paused(&BTreeSet::from([HUB.to_string()]));
    wait_for("paused", || hub_worker(&rig).state == WorkerState::Paused && log.lock().unwrap().stops > 0);
    for _ in 0..3 {
        tick(&rig.state);
    }
    assert_eq!(recorded(&file), [("pump".into(), Rescue::Hardware)], "not given back yet");
    assert!(hub_worker(&rig).error.is_some_and(|e| e.starts_with("it couldn't be handed back")));
    log.lock().unwrap().fail_stops = 0;
    wait_for("handed back", || !hub_worker(&rig).taken);
    wait_for("its record gone", || {
        tick(&rig.state);
        !file.exists()
    });
}

/// Windows ends the session: a hub whose stop went through leaves no record either.
#[test]
fn the_end_of_the_session_leaves_no_records_of_a_hub_that_stopped() {
    use crate::session_events::{End, session_ending_as};
    for (name, end) in [("records-hub-power-off", End::PowerOff), ("records-hub-sign-out", End::SignOut)] {
        let (rig, file, log) = hub(name);
        session_ending_as(&rig.state, end);
        assert_eq!(log.lock().unwrap().stops, 1, "{name}");
        assert!(!file.exists(), "{name}: {:?}", recorded(&file));
    }
}
