//! Fan control end to end through real device workers, with a device that records
//! every command.

use super::*;
use crate::config::{Config, DeviceSettings, Overrides};
use candela_core::device::Battery;
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, FanReading, FanSet,
    Rgb, ZoneInfo,
};
use std::collections::BTreeSet;
use std::path::PathBuf;

mod leaving;
mod measuring;
mod preset_sensors;
mod records;
mod several;
mod unkept;

type Log = Arc<Mutex<Vec<(String, FanSet)>>>;

/// A fan controller with a pump and a fan channel that records what it is told.
struct Recorder {
    info: DeviceInfo,
    /// Shared, so a test can take a channel away.
    channels: Arc<Mutex<Vec<FanChannel>>>,
    log: Log,
    readings: Arc<Mutex<usize>>,
    rpm: Option<u32>,
    /// Commands to this channel fail.
    broken: Arc<Mutex<Option<&'static str>>>,
    /// While set, every command fails (the device doesn't answer).
    deaf: Arc<AtomicBool>,
    /// Its driver refuses channels it doesn't list.
    strict: bool,
    sensors: Vec<SensorReading>,
    battery: Option<Battery>,
    /// The temperatures it was told.
    told: Told,
    /// The program its driver steps aside for ([`Device::fans_left_to`]).
    left_to: Arc<Mutex<Option<String>>>,
}

type Told = Arc<Mutex<Vec<(Option<f32>, Option<f32>)>>>;

impl Recorder {
    fn new(id: &str) -> (Self, Log) {
        let log = Log::default();
        let rec = Self {
            info: DeviceInfo {
                id: id.into(),
                name: "Recorder".into(),
                vendor: "Test".into(),
                kind: DeviceKind::Cooler,
                driver: "test".into(),
                location: "memory".into(),
                serial: None,
                firmware: None,
                product: None,
            },
            channels: Arc::new(Mutex::new(vec![
                FanChannel::pump("pump", "Pump", 50.0),
                FanChannel::fan("fans", "Fans", 3).with_min_duty(10.0),
            ])),
            log: Arc::clone(&log),
            readings: Arc::default(),
            rpm: Some(1000),
            broken: Arc::default(),
            deaf: Arc::default(),
            strict: false,
            sensors: Vec::new(),
            battery: None,
            told: Told::default(),
            left_to: Arc::default(),
        };
        (rec, log)
    }
}

impl Device for Recorder {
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
        self.channels.lock().unwrap().clone()
    }
    fn set_fan(&mut self, channel: &str, set: FanSet) -> DeviceResult<()> {
        if *self.broken.lock().unwrap() == Some(channel) || self.deaf.load(Ordering::SeqCst) {
            return Err(DeviceError::Io("pipe".into()));
        }
        if self.strict && !self.fan_channels().iter().any(|c| c.id == channel) {
            return Err(DeviceError::Unsupported(format!("no fan channel {channel}")));
        }
        self.log.lock().unwrap().push((channel.to_string(), set));
        Ok(())
    }
    fn fan_readings(&mut self) -> Vec<FanReading> {
        *self.readings.lock().unwrap() += 1;
        self.fan_channels()
            .iter()
            .map(|c| FanReading::new(c.id.clone(), self.rpm, None))
            .collect()
    }
    fn battery(&self) -> Option<Battery> {
        self.battery
    }
    fn sensor_readings(&mut self) -> Vec<SensorReading> {
        self.sensors.clone()
    }
    fn tell_temperatures(&mut self, cpu: Option<f32>, gpu: Option<f32>) {
        self.told.lock().unwrap().push((cpu, gpu));
    }
    fn fans_left_to(&self) -> Option<String> {
        self.left_to.lock().unwrap().clone()
    }
}

/// Waits until its worker has copied what the driver says it steps aside for (about once
/// a second).
fn wait_for_mark(rig: &Rig, id: &str, mark: Option<&str>) {
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        let snap = rig.state.devices.snapshot().into_iter().find(|s| s.info.id == id).unwrap();
        if snap.status.fans_left_to.as_deref() == mark {
            return;
        }
        assert!(Instant::now() < end, "never {mark:?}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

struct Rig {
    state: Arc<AppState>,
    dir: PathBuf,
}

impl Rig {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("candela-fans-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let overrides = Overrides {
            no_hid: true,
            ..Default::default()
        };
        let state = AppState::new(Config::default(), dir.join("config.json"), overrides);
        Self { state, dir }
    }

    fn adopt(&self, device: Recorder) {
        self.state
            .devices
            .adopt(Box::new(device), &DeviceSettings::default());
    }

    fn set(&self, device: &str, channel: &str, cfg: FanConfig) {
        lock(&self.state.config)
            .fans
            .entry(device.into())
            .or_default()
            .insert(channel.into(), cfg);
    }

    fn status(&self, device: &str, channel: &str) -> ChannelStatus {
        status_of(&self.state, &(device.into(), channel.into()))
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.state.devices.stop_all();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn fixed(duty: f64) -> FanConfig {
    FanConfig {
        mode: FanMode::Fixed,
        duty: Some(duty),
        response_s: Some(0.0),
        ..Default::default()
    }
}

fn taken(log: &Log) -> Vec<(String, FanSet)> {
    std::mem::take(&mut *log.lock().unwrap())
}

fn set(channel: &str, set: FanSet) -> (String, FanSet) {
    (channel.to_string(), set)
}

#[test]
fn unmanaged_channels_get_no_commands_but_their_speeds_show() {
    let rig = Rig::new("unmanaged");
    let (rec, log) = Recorder::new("test:rec");
    let readings = Arc::clone(&rec.readings);
    rig.adopt(rec);
    for _ in 0..3 {
        tick(&rig.state);
    }
    assert!(
        log.lock().unwrap().is_empty(),
        "nothing sent to an unmanaged channel"
    );
    assert_eq!(
        *readings.lock().unwrap(),
        3,
        "read once a tick (the driver decides about I/O)"
    );
    let st = rig.status("test:rec", "pump");
    assert_eq!(
        (st.state, st.rpm, st.duty),
        (FanState::Unmanaged, Some(1000), None)
    );
    // Stopping the device sends nothing either.
    rig.state.devices.stop_all();
    assert!(log.lock().unwrap().is_empty());
}

#[test]
fn a_managed_channel_is_driven_and_released_with_its_exit_setting() {
    let rig = Rig::new("managed");
    let (rec, log) = Recorder::new("test:rec");
    rig.adopt(rec);
    rig.set("test:rec", "fans", fixed(40.0));
    tick(&rig.state);
    assert_eq!(taken(&log), vec![set("fans", FanSet::Duty(40.0))]);
    let st = rig.status("test:rec", "fans");
    assert_eq!(
        (st.state, st.duty, st.rpm),
        (FanState::Ok, Some(40.0), Some(1000))
    );
    tick(&rig.state);
    assert_eq!(
        taken(&log),
        vec![set("fans", FanSet::Duty(40.0))],
        "every tick: the driver dedups"
    );
    // Back to unmanaged: the exit setting (fans: the motherboard), the release, then nothing.
    rig.set("test:rec", "fans", FanConfig::default());
    tick(&rig.state);
    assert_eq!(
        taken(&log),
        vec![set("fans", FanSet::Hardware), set("fans", FanSet::Release)]
    );
    tick(&rig.state);
    assert!(taken(&log).is_empty());
    assert_eq!(rig.status("test:rec", "fans").state, FanState::Unmanaged);
}

#[test]
fn a_fan_controller_is_left_to_its_makers_program_while_it_runs() {
    let rig = Rig::new("maker");
    let (mut rec, log) = Recorder::new("test:razer");
    rec.info.driver = candela_drivers::razer_fan_controller::DRIVER.into();
    rec.info.vendor = "Razer".into();
    let (other, other_log) = Recorder::new("test:other");
    rig.adopt(rec);
    rig.adopt(other);
    let runs = Arc::new(AtomicBool::new(true));
    let running = Arc::clone(&runs);
    rig.state.devices.set_managed_by(Arc::new(move |_: &str| {
        running.load(Ordering::SeqCst).then_some("Razer Synapse")
    }));
    for device in ["test:razer", "test:other"] {
        rig.set(device, "fans", fixed(40.0));
    }
    tick(&rig.state);
    assert!(taken(&log).is_empty());
    let st = rig.status("test:razer", "fans");
    assert!(st.error.unwrap().contains("Razer Synapse runs"));
    assert_eq!(st.fault, None, "left to it on purpose");
    // Only the controllers in the list.
    assert_eq!(taken(&other_log), vec![set("fans", FanSet::Duty(40.0))]);
    // Closed: Candela's speeds again.
    runs.store(false, Ordering::SeqCst);
    tick(&rig.state);
    assert_eq!(taken(&log), vec![set("fans", FanSet::Duty(40.0))]);
    assert_eq!(rig.status("test:razer", "fans").error, None);
}

/// A cooler whose driver steps aside for a program that may set its fans (Corsair's
/// older Asetek coolers through Corsair's driver while iCUE runs: its mark, not a list):
/// fan control lets go as when Candela stops, then sends nothing but full speed when it
/// gets too hot; once the driver no longer
/// steps aside, Candela's speeds again. Another device of the same maker is driven.
#[test]
fn fans_are_let_go_of_while_their_driver_steps_aside() {
    let rig = Rig::new("steps_aside");
    let (mut rec, log) = Recorder::new("test:asetek");
    rec.info.driver = candela_drivers::asetek::DRIVER.into();
    rec.info.vendor = "Corsair".into();
    let mark = Arc::clone(&rec.left_to);
    rig.adopt(rec);
    rig.set("test:asetek", "pump", fixed(60.0));
    rig.set("test:asetek", "fans", fixed(20.0));
    tick(&rig.state);
    taken(&log);
    *mark.lock().unwrap() = Some("iCUE".into());
    wait_for_mark(&rig, "test:asetek", Some("iCUE"));
    let let_go = [
        set("pump", FanSet::Duty(100.0)),
        set("pump", FanSet::Release),
        set("fans", FanSet::Hardware),
        set("fans", FanSet::Release),
    ];
    tick(&rig.state);
    assert_eq!(taken(&log), let_go, "as when Candela stops");
    for _ in 0..3 {
        tick(&rig.state);
        assert!(taken(&log).is_empty(), "then nothing");
        let st = rig.status("test:asetek", "pump");
        assert_eq!(st.state, FanState::Error);
        assert_eq!(st.error.as_deref(), Some("iCUE runs, so the fan is left to it"));
    }
    lock(&rig.state.signals).set("cpu.temp", 96.0);
    tick(&rig.state);
    assert_eq!(taken(&log), [set("pump", FanSet::Duty(100.0)), set("fans", FanSet::Duty(100.0))]);
    assert_eq!(rig.status("test:asetek", "pump").state, FanState::Critical);
    lock(&rig.state.signals).set("cpu.temp", 89.0);
    tick(&rig.state);
    assert_eq!(taken(&log), let_go);
    *mark.lock().unwrap() = None;
    wait_for_mark(&rig, "test:asetek", None);
    tick(&rig.state);
    assert_eq!(taken(&log), [set("pump", FanSet::Duty(60.0)), set("fans", FanSet::Duty(20.0))]);
    assert_eq!(rig.status("test:asetek", "pump").error, None);
}

/// A cooler whose maker's program (`LEDKeeper2` of MSI Center) starts and ends as the
/// test says.
fn with_makers_program(rig: &Rig, change: impl FnOnce(&mut Recorder)) -> (Log, Arc<AtomicBool>) {
    let (mut rec, log) = Recorder::new("test:cooler");
    rec.info.driver = candela_drivers::msi_coreliquid::DRIVER.into();
    rec.info.vendor = "MSI".into();
    change(&mut rec);
    rig.adopt(rec);
    let runs = Arc::new(AtomicBool::new(false));
    let running = Arc::clone(&runs);
    rig.state.devices.set_managed_by(Arc::new(move |vendor: &str| {
        let apps: &[String] = if running.load(Ordering::SeqCst) { &["ledkeeper2".into()] } else { &[] };
        crate::vendors::managed_by(apps, vendor)
    }));
    (log, runs)
}

/// The maker's program may leave the fans alone (its lighting part runs by itself), so
/// they don't stay at the last speeds, which would follow no temperature any more.
#[test]
fn fans_are_let_go_of_when_their_makers_program_starts() {
    let rig = Rig::new("maker_starts");
    let (log, runs) = with_makers_program(&rig, |_| ());
    rig.set("test:cooler", "pump", fixed(60.0));
    rig.set("test:cooler", "fans", fixed(20.0));
    tick(&rig.state);
    taken(&log);
    runs.store(true, Ordering::SeqCst);
    let let_go = [
        set("pump", FanSet::Duty(100.0)),
        set("pump", FanSet::Release),
        set("fans", FanSet::Hardware),
        set("fans", FanSet::Release),
    ];
    tick(&rig.state);
    assert_eq!(taken(&log), let_go, "as when Candela stops");
    for _ in 0..3 {
        tick(&rig.state);
        assert!(taken(&log).is_empty(), "then nothing while it runs");
        let st = rig.status("test:cooler", "pump");
        assert_eq!(st.state, FanState::Error);
        assert!(st.error.unwrap().ends_with("runs, so the fan is left to it"));
    }
    // Too hot: full speed all the same, and let go of again after that.
    lock(&rig.state.signals).set("cpu.temp", 96.0);
    tick(&rig.state);
    assert_eq!(taken(&log), [set("pump", FanSet::Duty(100.0)), set("fans", FanSet::Duty(100.0))]);
    assert_eq!(rig.status("test:cooler", "pump").state, FanState::Critical);
    lock(&rig.state.signals).set("cpu.temp", 89.0);
    tick(&rig.state);
    assert_eq!(taken(&log), let_go);
    // Closed: Candela's speeds again.
    runs.store(false, Ordering::SeqCst);
    tick(&rig.state);
    assert_eq!(taken(&log), [set("pump", FanSet::Duty(60.0)), set("fans", FanSet::Duty(20.0))]);
}

/// Candela starts while the maker's program runs: its fans were never Candela's.
#[test]
fn fans_that_were_never_candelas_are_not_let_go_of() {
    let rig = Rig::new("maker_first");
    let (log, runs) = with_makers_program(&rig, |_| ());
    runs.store(true, Ordering::SeqCst);
    rig.set("test:cooler", "pump", fixed(60.0));
    for _ in 0..3 {
        tick(&rig.state);
    }
    rig.state.devices.stop_all();
    assert!(taken(&log).is_empty());
}

/// be quiet!'s accessories run themselves once Candela lets go: that is their only exit
/// setting. After IO Center has closed, only what the user manages by then comes back.
#[test]
fn be_quiets_accessories_go_back_to_themselves_when_io_center_starts() {
    let rig = Rig::new("maker_bequiet");
    let (log, runs) = with_makers_program(&rig, |rec| {
        rec.info.driver = candela_drivers::bequiet_io::DRIVER.into();
        rec.info.vendor = "be quiet!".into();
        let mut channels = rec.channels.lock().unwrap();
        *channels = channels.drain(..).map(FanChannel::always_handed_back).collect();
    });
    let running = Arc::clone(&runs);
    rig.state.devices.set_managed_by(Arc::new(move |vendor: &str| {
        let apps: &[String] = if running.load(Ordering::SeqCst) { &["io center".into()] } else { &[] };
        crate::vendors::managed_by(apps, vendor)
    }));
    rig.set("test:cooler", "pump", fixed(60.0));
    rig.set("test:cooler", "fans", fixed(20.0));
    tick(&rig.state);
    taken(&log);
    runs.store(true, Ordering::SeqCst);
    tick(&rig.state);
    let let_go = [
        set("pump", FanSet::Hardware),
        set("pump", FanSet::Release),
        set("fans", FanSet::Hardware),
        set("fans", FanSet::Release),
    ];
    assert_eq!(taken(&log), let_go);
    rig.set("test:cooler", "pump", FanConfig::default());
    for _ in 0..3 {
        tick(&rig.state);
        assert!(taken(&log).is_empty(), "nothing while it runs");
    }
    runs.store(false, Ordering::SeqCst);
    tick(&rig.state);
    assert_eq!(taken(&log), [set("fans", FanSet::Duty(20.0))]);
}

/// Letting go is tried again when it doesn't get through, also when the user takes the
/// channel out of fan control meanwhile.
#[test]
fn letting_go_for_the_makers_program_is_tried_again() {
    let rig = Rig::new("maker_deaf");
    let deaf = Arc::new(AtomicBool::new(false));
    let d = Arc::clone(&deaf);
    let (log, runs) = with_makers_program(&rig, |rec| rec.deaf = d);
    rig.set("test:cooler", "pump", fixed(60.0));
    tick(&rig.state);
    taken(&log);
    runs.store(true, Ordering::SeqCst);
    deaf.store(true, Ordering::SeqCst);
    tick(&rig.state);
    rig.set("test:cooler", "pump", FanConfig::default());
    tick(&rig.state);
    deaf.store(false, Ordering::SeqCst);
    tick(&rig.state);
    assert_eq!(taken(&log), [set("pump", FanSet::Duty(100.0)), set("pump", FanSet::Release)]);
    tick(&rig.state);
    assert!(taken(&log).is_empty(), "once");
    assert_eq!(rig.status("test:cooler", "pump").state, FanState::Unmanaged);
}

#[test]
fn the_worker_applies_exit_settings_when_it_stops() {
    let rig = Rig::new("exit");
    let (rec, log) = Recorder::new("test:rec");
    rig.adopt(rec);
    rig.set("test:rec", "fans", fixed(30.0));
    rig.set("test:rec", "pump", fixed(60.0));
    tick(&rig.state);
    taken(&log);
    rig.state.devices.stop_all();
    assert_eq!(
        taken(&log),
        vec![
            set("pump", FanSet::Duty(100.0)),
            set("fans", FanSet::Hardware),
            set("pump", FanSet::Release),
            set("fans", FanSet::Release),
        ],
        "pumps to 100 %, fans back to the motherboard"
    );
}

/// The PC shuts down or restarts: the pump stays at its speed instead of its 100 %
/// exit setting; the fans are handed back as always.
#[test]
fn at_power_off_a_speed_exit_keeps_the_speed_it_runs_at() {
    use crate::session_events::{End, session_ending_as};
    let rig = Rig::new("power_off");
    let (rec, log) = Recorder::new("test:rec");
    rig.adopt(rec);
    rig.set("test:rec", "fans", fixed(30.0));
    rig.set("test:rec", "pump", fixed(60.0));
    tick(&rig.state);
    taken(&log);
    session_ending_as(&rig.state, End::PowerOff);
    assert_eq!(
        taken(&log),
        vec![
            set("pump", FanSet::Duty(60.0)),
            set("fans", FanSet::Hardware),
            set("pump", FanSet::Release),
            set("fans", FanSet::Release),
        ],
    );
    assert!(crate::session_events::powering_off(&rig.state));
}

/// A recorder with the `asetek` driver's channels of a G5 cooler (the H80i GT): nothing
/// takes them over, the cooler keeps its last setting until it loses power, and the
/// pump is always left at full speed.
fn asetek_recorder() -> (Recorder, Log) {
    let (mut rec, log) = Recorder::new("test:asetek");
    rec.info.driver = candela_drivers::asetek::DRIVER.into();
    let channels = candela_drivers::asetek::channels_of(0x0C02);
    assert_eq!(channels.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["pump", "fans"]);
    *rec.channels.lock().unwrap() = channels;
    (rec, log)
}

/// The PC shuts down with an Asetek cooler's fans at 20 % and their exit speed at 30 %:
/// the cooler keeps what it gets while the PC is off, so they get the exit speed, not
/// the speed they run at. The pump gets full speed, its stored exit speed of 50 %
/// notwithstanding: the driver leaves it at full speed anyway.
#[test]
fn at_power_off_an_asetek_coolers_fans_get_their_low_exit_speed() {
    use crate::session_events::{End, session_ending_as};
    let rig = Rig::new("power_off_asetek");
    let (rec, log) = asetek_recorder();
    rig.adopt(rec);
    rig.set(
        "test:asetek",
        "fans",
        FanConfig {
            on_exit: Some(OnExit::Duty),
            exit_duty: Some(30.0),
            ..fixed(20.0)
        },
    );
    rig.set(
        "test:asetek",
        "pump",
        FanConfig {
            on_exit: Some(OnExit::Duty),
            exit_duty: Some(50.0),
            ..fixed(60.0)
        },
    );
    tick(&rig.state);
    taken(&log);
    session_ending_as(&rig.state, End::PowerOff);
    assert_eq!(
        taken(&log),
        vec![
            set("pump", FanSet::Duty(100.0)),
            set("fans", FanSet::Duty(30.0)),
            set("pump", FanSet::Release),
            set("fans", FanSet::Release),
        ],
    );
}

/// The hand-back plan says what an Asetek cooler's pump is left at: full speed (G5 its
/// highest level, Candela's 100 %), whatever its exit setting.
#[test]
fn the_hand_back_plan_says_an_asetek_pump_is_left_at_full_speed() {
    let rig = Rig::new("exit_asetek");
    let (rec, _log) = asetek_recorder();
    rig.adopt(rec);
    let speed = FanConfig {
        on_exit: Some(OnExit::Duty),
        exit_duty: Some(70.0),
        ..fixed(60.0)
    };
    let keep = FanConfig {
        on_exit: Some(OnExit::Keep),
        ..fixed(60.0)
    };
    let half = FanConfig {
        on_exit: Some(OnExit::Duty),
        exit_duty: Some(50.0),
        ..fixed(70.0)
    };
    for exit in [speed, keep, half] {
        rig.set("test:asetek", "pump", exit);
        tick(&rig.state);
        let exits = exits(&rig.state, &rig.state.devices.snapshot());
        let pump = exits.iter().find(|e| e.channel == "pump").unwrap();
        assert_eq!((pump.after, pump.duty), ("duty", Some(100.0)));
        assert_eq!(
            pump.text,
            "Pump on Recorder: stays at 100 % until you take the device back. Nothing else sets its speed."
        );
    }
}

/// A pause with an Asetek pump whose stored exit speed is 50 %: the worker's list gives
/// it full speed, as the driver leaves it anyway; the fans get their own exit speed.
#[test]
fn a_paused_asetek_pump_gets_full_speed_whatever_its_stored_exit_speed() {
    let rig = Rig::new("paused_asetek");
    let (rec, log) = asetek_recorder();
    rig.adopt(rec);
    let exit = |duty, exit| FanConfig {
        on_exit: Some(OnExit::Duty),
        exit_duty: Some(exit),
        ..fixed(duty)
    };
    rig.set("test:asetek", "pump", exit(70.0, 50.0));
    rig.set("test:asetek", "fans", exit(40.0, 22.0));
    tick(&rig.state);
    taken(&log);
    rig.state
        .devices
        .set_paused(&BTreeSet::from(["test:asetek".to_string()]));
    let deadline = Instant::now() + Duration::from_secs(30);
    while rig.state.devices.snapshot()[0].status.state != WorkerState::Paused {
        assert!(Instant::now() < deadline, "never paused");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        taken(&log),
        vec![
            set("pump", FanSet::Duty(100.0)),
            set("fans", FanSet::Duty(22.0)),
            set("pump", FanSet::Release),
            set("fans", FanSet::Release),
        ],
    );
}

/// Signing out: the PC runs on without Candela, so the exit settings as always.
#[test]
fn at_sign_out_the_exit_settings_apply() {
    use crate::session_events::{End, session_ending_as};
    let rig = Rig::new("sign_out");
    let (rec, log) = Recorder::new("test:rec");
    rig.adopt(rec);
    rig.set("test:rec", "fans", fixed(30.0));
    rig.set("test:rec", "pump", fixed(60.0));
    tick(&rig.state);
    taken(&log);
    session_ending_as(&rig.state, End::SignOut);
    assert_eq!(
        taken(&log),
        vec![
            set("pump", FanSet::Duty(100.0)),
            set("fans", FanSet::Hardware),
            set("pump", FanSet::Release),
            set("fans", FanSet::Release),
        ],
    );
    assert!(!crate::session_events::powering_off(&rig.state));
}

#[test]
fn exit_settings_follow_the_configuration_and_keep_the_pump_floor() {
    let rig = Rig::new("exit_settings");
    let (rec, log) = Recorder::new("test:rec");
    rig.adopt(rec);
    rig.set(
        "test:rec",
        "fans",
        FanConfig {
            on_exit: Some(OnExit::Keep),
            ..fixed(30.0)
        },
    );
    rig.set(
        "test:rec",
        "pump",
        FanConfig {
            on_exit: Some(OnExit::Duty),
            exit_duty: Some(80.0),
            ..fixed(60.0)
        },
    );
    tick(&rig.state);
    taken(&log);
    rig.state.devices.stop_all();
    assert_eq!(
        taken(&log),
        vec![
            set("pump", FanSet::Duty(80.0)),
            set("pump", FanSet::Release),
            set("fans", FanSet::Release)
        ]
    );
}

/// Since the third check (2026-12-24) the COMMANDER CORE family's headers only go back
/// to the speeds set in the controller. A saved setup from before, with a stop speed
/// for such a header, still loads; the stop speed is ignored, and dropped when the
/// setting is saved again.
#[test]
fn a_saved_stop_speed_for_a_header_that_only_goes_back_is_ignored() {
    let saved = br#"{"version": 6, "fans": {"test:core": {
        "pump": {"mode": "fixed", "duty": 70, "response_s": 0, "on_exit": "duty", "exit_duty": 100},
        "fan1": {"mode": "fixed", "duty": 40, "response_s": 0, "on_exit": "keep"}
    }}}"#;
    let config = crate::config::parse_lenient(saved).expect("it loads");
    assert!(config.unreadable.is_empty(), "nothing set aside: {:?}", config.unreadable);
    let rig = Rig::new("only_goes_back");
    let (rec, log) = Recorder::new("test:core");
    // As `corsair_commander_core` gives them.
    *rec.channels.lock().unwrap() = vec![
        FanChannel::pump("pump", "Pump", 60.0)
            .always_handed_back()
            .rescued_by_one_set(),
        FanChannel::fan("fan1", "Fan 1", 1)
            .with_min_duty(20.0)
            .always_handed_back()
            .rescued_by_one_set(),
    ];
    let channels = rec.fan_channels();
    rig.adopt(rec);
    for (id, cfg) in &config.fans["test:core"] {
        let ch = channels.iter().find(|c| &c.id == id).unwrap();
        assert_eq!(cfg.effective(ch).on_exit, OnExit::Hardware, "{id}");
        let tidied = cfg.clone().normalize(ch).expect("still a valid setting");
        assert_eq!((tidied.on_exit, tidied.exit_duty), (None, None), "{id}");
        rig.set("test:core", id, cfg.clone());
    }
    tick(&rig.state);
    let mut driven = taken(&log);
    driven.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(driven, [set("fan1", FanSet::Duty(40.0)), set("pump", FanSet::Duty(70.0))]);
    rig.state.devices.stop_all();
    assert_eq!(
        taken(&log),
        [
            set("pump", FanSet::Hardware),
            set("fan1", FanSet::Hardware),
            set("pump", FanSet::Release),
            set("fan1", FanSet::Release),
        ],
        "no 100 % for the pump, and fan 1 isn't kept: both go back"
    );
}

/// A fan channel the user named a pump: the pump presets with their floor, on the page
/// as a pump, and a speed below the floor refused.
#[test]
fn a_header_named_a_pump_runs_the_pump_presets_and_keeps_the_floor() {
    let rig = Rig::new("named-pump");
    let (rec, log) = Recorder::new("test:rec");
    rig.adopt(rec);
    lock(&rig.state.signals).set("cpu.temp", 40.0);
    let quiet = |label: Option<&str>| FanConfig {
        mode: FanMode::Preset,
        preset: Some("quiet".into()),
        sensor: Some("cpu.temp".into()),
        response_s: Some(0.0),
        label: label.map(str::to_string),
        ..Default::default()
    };
    rig.set("test:rec", "fans", quiet(None));
    tick(&rig.state);
    assert_eq!(taken(&log), [set("fans", FanSet::Duty(28.0))], "the fans' Quiet");
    rig.set("test:rec", "fans", quiet(Some("Pump")));
    lock(&rig.state.fans.controllers).clear();
    tick(&rig.state);
    assert_eq!(taken(&log), [set("fans", FanSet::Duty(50.0))], "the pump's Quiet");
    let view = view_all(&rig.state)["channels"].as_array().unwrap().iter().find(|c| c["channel"] == "fans").unwrap().clone();
    assert_eq!((view["kind"].clone(), view["limits"]["floor"].clone()), (json!("pump"), json!(50.0)));
    let low = json!({ "mode": "fixed", "duty": 30 });
    assert!(matches!(put(&rig.state, "test:rec", "fans", low.as_object().unwrap()), Err(PutError::Invalid(_))));
}

#[test]
fn a_paused_device_is_handed_back_and_left_alone() {
    let rig = Rig::new("paused");
    let (rec, log) = Recorder::new("test:rec");
    rig.adopt(rec);
    rig.set("test:rec", "fans", fixed(35.0));
    tick(&rig.state);
    taken(&log);
    rig.state
        .devices
        .set_paused(&BTreeSet::from(["test:rec".to_string()]));
    let deadline = Instant::now() + Duration::from_secs(30);
    while rig.state.devices.snapshot()[0].status.state != WorkerState::Paused {
        assert!(Instant::now() < deadline, "never paused");
        std::thread::sleep(Duration::from_millis(5));
    }
    // The worker left the fans at their exit setting itself.
    assert_eq!(
        taken(&log),
        vec![set("fans", FanSet::Hardware), set("fans", FanSet::Release)]
    );
    for _ in 0..2 {
        tick(&rig.state);
    }
    assert!(taken(&log).is_empty(), "nothing while paused");
    assert_eq!(rig.status("test:rec", "fans").state, FanState::Paused);
    assert!(rig.state.fans.faults().is_empty(), "paused on purpose");
    assert_eq!(rig.status("test:rec", "pump").state, FanState::Unmanaged);
    rig.state.devices.set_paused(&BTreeSet::new());
    let deadline = Instant::now() + Duration::from_secs(30);
    while rig.status("test:rec", "fans").state != FanState::Ok {
        assert!(Instant::now() < deadline, "never resumed");
        tick(&rig.state);
    }
    assert_eq!(taken(&log).last(), Some(&set("fans", FanSet::Duty(35.0))));
}

#[test]
fn sensors_drive_curves_and_a_missing_one_means_the_fallback() {
    let rig = Rig::new("sensors");
    let (rec, log) = Recorder::new("test:rec");
    rig.adopt(rec);
    lock(&rig.state.signals).set("test.temp", 50.0);
    let curve = FanConfig {
        mode: FanMode::Curve,
        sensor: Some("test.temp".into()),
        points: Some(vec![[30.0, 20.0], [70.0, 100.0]]),
        smooth: Some(false),
        response_s: Some(0.0),
        ..Default::default()
    };
    rig.set("test:rec", "fans", curve.clone());
    tick(&rig.state);
    assert_eq!(taken(&log), vec![set("fans", FanSet::Duty(60.0))]);
    let st = rig.status("test:rec", "fans");
    assert_eq!((st.state, st.temp), (FanState::Ok, Some(50.0)));
    // A sensor that doesn't exist: the fallback at once (100 % by default).
    rig.set(
        "test:rec",
        "fans",
        FanConfig {
            sensor: Some("nothing.here".into()),
            ..curve
        },
    );
    tick(&rig.state);
    assert_eq!(taken(&log), vec![], "it waits for a first value");
    waited(&rig.state);
    tick(&rig.state);
    assert_eq!(taken(&log), vec![set("fans", FanSet::Duty(100.0))]);
    assert_eq!(rig.status("test:rec", "fans").state, FanState::Fallback);
}

/// A pump fixed at 55 % is set back to unmanaged while its device doesn't answer:
/// the 100 % it is left at is sent again with the next ticks until it gets through.
#[test]
fn an_exit_setting_that_didnt_get_through_is_sent_again() {
    let rig = Rig::new("exit-retry");
    let (rec, log) = Recorder::new("test:rec");
    let deaf = Arc::clone(&rec.deaf);
    rig.adopt(rec);
    rig.set("test:rec", "pump", fixed(55.0));
    tick(&rig.state);
    assert_eq!(taken(&log), vec![set("pump", FanSet::Duty(55.0))]);
    deaf.store(true, Ordering::SeqCst);
    rig.set("test:rec", "pump", FanConfig::default());
    tick(&rig.state);
    tick(&rig.state);
    assert!(taken(&log).is_empty(), "nothing got through");
    assert_eq!(rig.status("test:rec", "pump").state, FanState::Unmanaged);
    deaf.store(false, Ordering::SeqCst);
    tick(&rig.state);
    assert_eq!(
        taken(&log),
        vec![set("pump", FanSet::Duty(100.0)), set("pump", FanSet::Release)],
        "sent again once the device answers"
    );
    tick(&rig.state);
    assert!(taken(&log).is_empty(), "and then no more");
    let st = rig.status("test:rec", "pump");
    assert_eq!((st.state, st.error), (FanState::Unmanaged, None));
}

/// A curve on two sensors of which one has no value follows the other, and says so.
#[test]
fn a_curve_that_lost_one_of_its_sensors_is_degraded() {
    let rig = Rig::new("degraded");
    let (rec, _log) = Recorder::new("test:rec");
    rig.adopt(rec);
    lock(&rig.state.signals).set("cpu.temp", 50.0);
    let body = serde_json::json!({
        "name": "Case", "sensors": ["cpu.temp", "gpu.temp"],
        "points": [[40, 20], [80, 100]], "smooth": false, "response_s": 0,
        "channels": [ { "device": "test:rec", "channel": "fans" } ],
    });
    create_curve(&rig.state, body.as_object().unwrap()).unwrap();
    let st = rig.status("test:rec", "fans");
    assert_eq!((st.state, st.temp), (FanState::Degraded, Some(50.0)));
    assert!(st.error.as_deref().is_some_and(|e| e.contains("GPU")), "{:?}", st.error);
    lock(&rig.state.signals).set("gpu.temp", 60.0);
    tick(&rig.state);
    let st = rig.status("test:rec", "fans");
    assert_eq!((st.state, st.temp, st.error), (FanState::Ok, Some(60.0), None));
    // Fan control says when it last ran.
    let age = view_all(&rig.state)["tick_age_s"].as_f64().expect("ran");
    assert!((0.0..5.0).contains(&age), "{age}");
}

#[test]
fn refused_commands_and_stopped_devices_are_errors() {
    let rig = Rig::new("errors");
    let (rec, log) = Recorder::new("test:rec");
    *rec.broken.lock().unwrap() = Some("fans");
    rig.adopt(rec);
    rig.set("test:rec", "fans", fixed(50.0));
    rig.set("test:rec", "pump", fixed(70.0));
    tick(&rig.state);
    let fans = rig.status("test:rec", "fans");
    assert_eq!(fans.state, FanState::Error);
    assert!(fans.error.as_deref().unwrap().contains("pipe"));
    assert_eq!(
        rig.status("test:rec", "pump").state,
        FanState::Ok,
        "the other channel runs on"
    );
    assert_eq!(taken(&log), vec![set("pump", FanSet::Duty(70.0))]);
    // A device whose worker is gone.
    rig.state.devices.stop_all();
    rig.state.devices.adopt(
        Box::new(Recorder::new("test:off").0),
        &DeviceSettings {
            enabled: false,
            ..Default::default()
        },
    );
    rig.set("test:off", "pump", fixed(70.0));
    lock(&rig.state.config).devices.insert(
        "test:off".into(),
        DeviceSettings {
            enabled: false,
            ..Default::default()
        },
    );
    tick(&rig.state);
    let off = rig.status("test:off", "pump");
    assert_eq!(
        (off.state, off.error.as_deref()),
        (FanState::Error, Some("the device is disabled"))
    );
    assert_eq!(rig.status("test:off", "fans").state, FanState::Unmanaged);
}

/// What the alert on lost fan control goes by: a speed of Candela's that doesn't
/// reach its channel, in the device's own words, until it does again.
#[test]
fn a_controller_that_went_away_is_a_fault_until_it_is_back() {
    let rig = Rig::new("fault");
    let (dev, log) = crate::devices::testing::Flaky::new("test:hub");
    let dev = dev.with_kind(candela_core::DeviceKind::Controller, candela_drivers::razer_fan_controller::DRIVER);
    rig.state.devices.adopt(Box::new(dev), &DeviceSettings::default());
    let faults = || {
        tick(&rig.state);
        rig.state.fans.faults()
    };
    let wait_for = |what: &str, done: &dyn Fn() -> bool| {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !done() {
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    rig.set("test:hub", "pump", fixed(60.0));
    assert!(faults().is_empty());
    let fail = |e: Option<fn() -> DeviceError>| {
        let mut log = log.lock().unwrap();
        (log.fail, log.fail_start) = (e, e);
    };
    fail(Some(|| DeviceError::Disconnected));
    // The device refuses the speed; then its worker has ended and nothing takes it.
    let gone = vec![(("test:hub".to_string(), "pump".to_string()), "device disconnected".to_string())];
    assert_eq!(faults(), gone);
    wait_for("its worker never failed", &|| {
        rig.state.devices.snapshot()[0].status.state == WorkerState::Error
    });
    assert_eq!(faults(), gone);
    // Speeds Candela doesn't set (any more) aren't lost.
    let hardware = FanConfig {
        mode: FanMode::Hardware,
        ..Default::default()
    };
    for cfg in [FanConfig::default(), hardware] {
        rig.set("test:hub", "pump", cfg);
        assert!(faults().is_empty());
    }
    rig.set("test:hub", "pump", fixed(60.0));
    assert_eq!(faults(), gone);
    let enable = |enabled| {
        let settings = DeviceSettings {
            enabled,
            ..Default::default()
        };
        lock(&rig.state.config).devices.insert("test:hub".into(), settings);
    };
    enable(false);
    assert!(faults().is_empty(), "turned off on purpose");
    enable(true);
    // Its maker's program sets the fans, and may be what has it open.
    rig.state.devices.set_managed_by(Arc::new(|_: &str| Some("Razer Synapse")));
    assert!(faults().is_empty(), "left to it on purpose");
    rig.state.devices.set_managed_by(Arc::new(|_: &str| None));
    assert_eq!(faults(), gone);
    fail(None);
    wait_for("it never came back", &|| faults().is_empty());
    assert_eq!(rig.status("test:hub", "pump").state, FanState::Ok);
}

#[test]
fn a_device_that_reads_zero_rpm_is_stalled_after_a_while() {
    let rig = Rig::new("stall");
    let (mut rec, _log) = Recorder::new("test:rec");
    rec.rpm = Some(0);
    rig.adopt(rec);
    rig.set("test:rec", "fans", fixed(50.0));
    tick(&rig.state);
    assert_eq!(
        rig.status("test:rec", "fans").state,
        FanState::Ok,
        "spinning up"
    );
    // The controller's clock is real time here; the timing is covered in `control`.
    let key = ("test:rec".to_string(), "fans".to_string());
    let earlier = Instant::now().checked_sub(control::STALL_AFTER).unwrap();
    let ch = FanChannel::fan("fans", "Fans", 3).with_min_duty(10.0);
    {
        let mut controllers = lock(&rig.state.fans.controllers);
        let ctl = controllers.get_mut(&key).unwrap();
        ctl.observe(earlier, &ch, Some(500), Some(50.0));
        ctl.observe(earlier, &ch, Some(0), Some(50.0)); // 0 rpm since 10 s ago
    }
    tick(&rig.state);
    assert_eq!(rig.status("test:rec", "fans").state, FanState::Stalled);
}

#[test]
fn device_sensors_become_signals_and_a_sensor_source() {
    let rig = Rig::new("device_sensors");
    let (mut rec, _log) = Recorder::new("test:rec");
    rec.sensors = vec![SensorReading::new(
        "test:rec/coolant",
        "Recorder",
        SensorKind::Temperature,
        "Coolant",
        31.5,
    )];
    rig.adopt(rec);
    tick(&rig.state);
    assert_eq!(
        lock(&rig.state.signals).get("sensor:test:rec/coolant"),
        Some(31.5)
    );
    let mut source = DeviceSensors::new(&rig.state.fans);
    assert_eq!(source.name(), "devices");
    let r = source.read().unwrap();
    assert_eq!((r.len(), r[0].value), (1, 31.5));
    // And it is offered to curves.
    let sensors = view_all(&rig.state)["sensors"].clone();
    let coolant = sensors
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == "sensor:test:rec/coolant")
        .unwrap();
    assert_eq!(coolant["name"], "Recorder · Coolant");
    assert_eq!(coolant["value"], 31.5);
}

#[test]
fn a_power_reading_offered_to_curves_says_its_usual_range() {
    let rig = Rig::new("power-range");
    lock(&rig.state.signals).set("gpu.power", 30.0);
    let sensors = view_all(&rig.state)["sensors"].clone();
    let power = sensors.as_array().unwrap().iter().find(|s| s["id"] == "gpu.power").unwrap();
    assert_eq!((power["unit"].as_str(), &power["range"]), (Some("W"), &serde_json::json!([0.0, 600.0])));
}

#[test]
fn a_wireless_devices_battery_is_a_reading_and_the_lowest_a_signal() {
    use crate::batteries::{Batteries, LOWEST};
    let rig = Rig::new("batteries");
    rig.adopt(Recorder::new("test:wired").0);
    tick(&rig.state);
    assert_eq!(lock(&rig.state.signals).get(LOWEST), None, "no battery, no value");
    let (mut mouse, _log) = Recorder::new("test:mouse");
    mouse.battery = Some(Battery { percent: 12, charging: false });
    rig.adopt(mouse);
    let up = || rig.state.devices.snapshot().iter().all(|s| s.status.state == WorkerState::Running);
    let end = Instant::now() + Duration::from_secs(30);
    while !up() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
    }
    tick(&rig.state);
    assert_eq!(lock(&rig.state.signals).get("sensor:test:mouse/battery"), Some(12.0));
    assert_eq!(lock(&rig.state.signals).get(LOWEST), Some(12.0));
    let r = rig.state.fans.device_sensors();
    assert_eq!((r.len(), r[0].label.as_str(), r[0].unit.as_str()), (1, "Battery", "%"));

    // One on its cable doesn't count, one turned off neither: full, so an alert ends.
    let mut snaps = rig.state.devices.snapshot();
    let mut b = Batteries::default();
    let mouse = snaps.iter().position(|s| s.info.id == "test:mouse").unwrap();
    let mut look = |b: &mut Batteries, battery, own: &[SensorReading]| {
        snaps[mouse].battery = battery;
        let mut sensors = own.to_vec();
        b.look(&snaps, &mut sensors);
        (b.lowest(), b.below(15.0).into_iter().map(|l| l.name).collect::<Vec<_>>(), sensors.len() - own.len())
    };
    assert_eq!(look(&mut b, None, &[]), (None, vec![], 0));
    let at = |percent, charging| Some(Battery { percent, charging });
    assert_eq!(look(&mut b, at(12, false), &[]), (Some(12.0), vec!["Recorder".to_string()], 1));
    assert_eq!(look(&mut b, at(12, true), &[]), (Some(100.0), vec![], 1));
    assert_eq!(look(&mut b, None, &[]), (Some(100.0), vec![], 0));
    // One charging at a level that can't be told has no reading.
    assert_eq!(look(&mut b, Some(Battery::charging_unknown()), &[]), (Some(100.0), vec![], 0));
    // A receiver has a reading for each of its devices, and tells of the emptiest itself.
    let of = |key: &str, name: &str, v| {
        SensorReading::new(format!("test:mouse/battery_{key}"), "Receiver", SensorKind::Other, format!("{name} battery"), v).with_unit("%")
    };
    let own = [of("1", "MX Keys", 60.0), of("2", "MX Master", 9.0)];
    assert_eq!(look(&mut b, at(9, false), &own), (Some(9.0), vec!["MX Master".to_string()], 0));
    assert_eq!(look(&mut b, at(9, true), &own), (Some(60.0), vec![], 0));
}

/// A hub with fan curves of its own hears the CPU's and the card's temperature every
/// tick, and that one is missing; other devices hear nothing.
#[test]
fn a_hub_with_curves_of_its_own_is_told_the_temperatures() {
    let rig = Rig::new("told_temperatures");
    let (mut hub, _log) = Recorder::new("phanteks_nexlinq:test");
    hub.info.driver = candela_drivers::phanteks_nexlinq::DRIVER.into();
    hub.channels = Arc::default();
    let (other, _other_log) = Recorder::new("test:other");
    let (told, unheard) = (Arc::clone(&hub.told), Arc::clone(&other.told));
    rig.adopt(hub);
    rig.adopt(other);
    lock(&rig.state.signals).set("cpu.temp", 61.5);
    tick(&rig.state);
    lock(&rig.state.signals).set("gpu.temp", 48.0);
    tick(&rig.state);
    assert_eq!(*told.lock().unwrap(), [(Some(61.5), None), (Some(61.5), Some(48.0))]);
    // Checked like a curve's inputs: a sudden low value isn't believed at once, and
    // a senseless one is none.
    lock(&rig.state.signals).set("cpu.temp", 5.0);
    lock(&rig.state.signals).set("gpu.temp", 0.0);
    tick(&rig.state);
    assert_eq!(told.lock().unwrap().last(), Some(&(Some(61.5), None)));
    assert!(unheard.lock().unwrap().is_empty());
}

/// While one is critical a Coreliquid cooler hears none, on which its driver runs the
/// fans nobody chose at full speed.
#[test]
fn a_critical_temperature_is_told_as_none() {
    let rig = Rig::new("told_critical");
    let (mut cooler, _log) = Recorder::new("test:rec");
    cooler.info.driver = candela_drivers::msi_coreliquid::DRIVER.into();
    let told = Arc::clone(&cooler.told);
    rig.adopt(cooler);
    rig.set("test:rec", "pump", fixed(60.0));
    for (cpu, heard) in [(61.5, Some(61.5)), (96.0, None)] {
        lock(&rig.state.signals).set("cpu.temp", cpu);
        tick(&rig.state);
        assert_eq!(told.lock().unwrap().last(), Some(&(heard, None)));
    }
}

/// A game's rule keeps Candela off PawnIO: the hub hears the assumed temperature, as
/// the curves do, not that there is none (which counts as the hottest).
#[test]
fn a_hub_hears_the_assumed_temperature_during_a_game() {
    for driver in [candela_drivers::phanteks_nexlinq::DRIVER, candela_drivers::msi_coreliquid::DRIVER] {
        let rig = Rig::new(&format!("told_game_{driver}"));
        let (mut hub, _log) = Recorder::new("test:hub");
        hub.info.driver = driver.into();
        hub.channels = Arc::default();
        let told = Arc::clone(&hub.told);
        rig.adopt(hub);
        tick(&rig.state);
        rig.state.fans.set_game_cpu(true);
        tick(&rig.state);
        let assumed = lock(&rig.state.config).fan_safety.game_cpu_temp as f32;
        assert_eq!(*told.lock().unwrap(), [(None, None), (Some(assumed), None)], "{driver}");
    }
}

/// A Coreliquid cooler that says only later which model it is has no channels until
/// then: they show up on the open device, and get their speeds.
#[test]
fn channels_that_show_up_later_get_their_speeds() {
    let rig = Rig::new("late");
    let (mut cooler, log) = Recorder::new("test:cooler");
    cooler.info.driver = candela_drivers::msi_coreliquid::DRIVER.into();
    let channels = Arc::clone(&cooler.channels);
    let all = std::mem::take(&mut *channels.lock().unwrap());
    rig.adopt(cooler);
    rig.set("test:cooler", "pump", fixed(60.0));
    for _ in 0..3 {
        tick(&rig.state);
    }
    assert!(taken(&log).is_empty());
    *channels.lock().unwrap() = all;
    // One round sees them, the next one runs them.
    tick(&rig.state);
    tick(&rig.state);
    assert_eq!(taken(&log), [set("pump", FanSet::Duty(60.0))]);
    assert_eq!(rig.status("test:cooler", "pump").state, FanState::Ok);
}

#[test]
fn a_device_that_only_measures_has_its_sensors_read() {
    let rig = Rig::new("measures_only");
    // A driver that reads temperatures, on a device without fan channels.
    let (mut hub, log) = Recorder::new("lianli_edge_hub:test");
    hub.info.driver = candela_drivers::lianli_edge_hub::DRIVER.into();
    hub.channels = Arc::default();
    hub.sensors = vec![SensorReading::new(
        "lianli_edge_hub:test/hub_ambient",
        "Edge Hub",
        SensorKind::Temperature,
        "Hub ambient",
        30.25,
    )];
    let hub_reads = Arc::clone(&hub.readings);
    // Any other device without fan channels hears nothing.
    let (mut other, other_log) = Recorder::new("test:other");
    other.channels = Arc::default();
    other.sensors = vec![SensorReading::new(
        "test:other/t",
        "Other",
        SensorKind::Temperature,
        "T",
        20.0,
    )];
    let other_reads = Arc::clone(&other.readings);
    rig.adopt(hub);
    rig.adopt(other);
    tick(&rig.state);
    tick(&rig.state);
    {
        let signals = lock(&rig.state.signals);
        assert_eq!(
            signals.get("sensor:lianli_edge_hub:test/hub_ambient"),
            Some(30.25)
        );
        assert_eq!(signals.get("sensor:test:other/t"), None);
    }
    assert_eq!(*hub_reads.lock().unwrap(), 2, "read once a tick");
    assert_eq!(*other_reads.lock().unwrap(), 0);
    assert!(taken(&log).is_empty() && taken(&other_log).is_empty());
    assert!(
        lock(&rig.state.fans.status).is_empty(),
        "no channels to show"
    );
}

#[test]
fn a_device_with_readings_and_no_fans_is_read_with_every_tick() {
    let rig = Rig::new("measures_power");
    // A power supply: no fan or pump channels, a driver with electrical readings.
    let (mut psu, _log) = Recorder::new("corsair_psu:1b1c:1c05:a");
    psu.info.driver = "corsair_psu".into();
    psu.channels.lock().unwrap().clear();
    psu.sensors = vec![SensorReading::new(
        "corsair_psu:1b1c:1c05:a/output_power",
        "Corsair HX750i",
        SensorKind::Power,
        "Output power",
        245.0,
    )];
    let psu_asked = Arc::clone(&psu.readings);
    // A lighting device without fans is left alone, as before.
    let (strip, _log) = Recorder::new("test:strip");
    strip.channels.lock().unwrap().clear();
    let strip_asked = Arc::clone(&strip.readings);
    rig.adopt(psu);
    rig.adopt(strip);
    tick(&rig.state);
    tick(&rig.state);
    assert_eq!(*psu_asked.lock().unwrap(), 2, "asked once a tick");
    assert_eq!(*strip_asked.lock().unwrap(), 0, "never asked");
    assert_eq!(
        lock(&rig.state.signals).get("sensor:corsair_psu:1b1c:1c05:a/output_power"),
        Some(245.0)
    );
    let r = DeviceSensors::new(&rig.state.fans).read().unwrap();
    assert_eq!((r.len(), r[0].unit.as_str()), (1, "W"));
    // No channel of it is shown on the fans page.
    assert!(lock(&rig.state.fans.status).is_empty());
}

#[test]
fn settings_are_checked_against_the_channel_and_saved() {
    let rig = Rig::new("put");
    let (rec, log) = Recorder::new("test:rec");
    rig.adopt(rec);
    let patch = |v: Value| v.as_object().unwrap().clone();
    let err = put(
        &rig.state,
        "test:rec",
        "pump",
        &patch(json!({"mode": "fixed", "duty": 30})),
    )
    .unwrap_err();
    assert!(
        matches!(&err, PutError::Invalid(m) if m.contains("minimum of 50")),
        "{err:?}"
    );
    assert!(log.lock().unwrap().is_empty(), "nothing applied");
    assert!(matches!(
        put(&rig.state, "test:nope", "pump", &Map::new()),
        Err(PutError::NotFound(_))
    ));
    assert!(matches!(
        put(&rig.state, "test:rec", "fan9", &Map::new()),
        Err(PutError::NotFound(_))
    ));
    let view = put(
        &rig.state,
        "test:rec",
        "pump",
        &patch(json!({"mode": "fixed", "duty": 65, "response_s": 0})),
    )
    .unwrap();
    assert_eq!(view["duty"], 65.0, "applied before the answer");
    assert_eq!(view["state"], "ok");
    assert_eq!(view["config"]["on_exit"], "duty");
    assert_eq!(
        view["limits"],
        json!({"min_duty": 50.0, "max_duty": 100.0, "floor": 50.0, "can_stop": false, "can_hand_back": true, "only_hands_back": false, "left_at_full": false})
    );
    let saved = Config::load(&rig.dir.join("config.json")).unwrap();
    assert_eq!(saved.fans["test:rec"]["pump"].duty, Some(65.0));
}

#[test]
fn a_channel_that_goes_away_while_managed_is_released() {
    let rig = Rig::new("vanished");
    let (rec, log) = Recorder::new("test:rec");
    let channels = Arc::clone(&rec.channels);
    rig.adopt(rec);
    rig.set("test:rec", "fans", fixed(40.0));
    rig.set("test:rec", "pump", fixed(60.0));
    tick(&rig.state);
    taken(&log);
    // Like a hub port set to 0 fans: the device stops listing the channel.
    channels.lock().unwrap().retain(|c| c.id != "fans");
    tick(&rig.state); // Its answer has the new list.
    tick(&rig.state);
    let sets = taken(&log);
    assert!(
        sets.ends_with(&[
            set("pump", FanSet::Duty(60.0)),
            set("fans", FanSet::Hardware),
            set("fans", FanSet::Release)
        ]),
        "{sets:?}"
    );
    tick(&rig.state);
    assert_eq!(
        taken(&log),
        vec![set("pump", FanSet::Duty(60.0))],
        "nothing more for it"
    );
    assert!(
        rig.state
            .fans
            .live_summary()
            .iter()
            .all(|e| e["channel"] != "fans")
    );
    // Its exit plan went too: stopping the device only leaves the pump.
    rig.state.devices.stop_all();
    assert_eq!(
        taken(&log),
        vec![
            set("pump", FanSet::Duty(100.0)),
            set("pump", FanSet::Release)
        ]
    );
}

#[test]
fn one_shared_curve_drives_many_channels_on_several_sensors() {
    let rig = Rig::new("shared");
    let (a, log_a) = Recorder::new("test:a");
    let (b, log_b) = Recorder::new("test:b");
    rig.adopt(a);
    rig.adopt(b);
    {
        let mut bus = lock(&rig.state.signals);
        bus.set("cpu.temp", 50.0);
        bus.set("gpu.temp", 70.0);
    }
    // One curve on the CPU and the GPU (the hottest drives it), followed by three
    // channels on two devices, pump included.
    let body = serde_json::json!({
        "name": "Case", "sensors": ["cpu.temp", "gpu.temp"],
        "points": [[40, 20], [80, 100]], "smooth": false, "response_s": 0,
        "channels": [
            { "device": "test:a", "channel": "fans" },
            { "device": "test:b", "channel": "fans" },
            { "device": "test:b", "channel": "pump" },
        ],
    });
    let view = create_curve(&rig.state, body.as_object().unwrap()).unwrap();
    assert_eq!(view["id"], "c1");
    assert_eq!(view["channels"].as_array().unwrap().len(), 3);
    // 70 °C (the GPU) on 40→20 %, 80→100 %: 80 %. The pump's floor is 50 %.
    let last = |log: &Log, ch: &str| taken(log).into_iter().rev().find(|(c, _)| c == ch).map(|(_, s)| s);
    assert_eq!(last(&log_a, "fans"), Some(FanSet::Duty(80.0)));
    let b_sets = taken(&log_b);
    assert!(b_sets.contains(&set("fans", FanSet::Duty(80.0))) && b_sets.contains(&set("pump", FanSet::Duty(80.0))), "{b_sets:?}");
    assert_eq!(rig.status("test:a", "fans").temp, Some(70.0));
    assert!(taken(&log_a).iter().all(|(c, _)| c != "pump"), "not listed: untouched");

    // Editing the curve moves every channel following it.
    let edit = serde_json::json!({ "points": [[40, 10], [80, 50]] });
    update_curve(&rig.state, "c1", edit.as_object().unwrap()).unwrap();
    assert_eq!(last(&log_a, "fans"), Some(FanSet::Duty(40.0)));
    let b_sets = taken(&log_b);
    assert!(b_sets.contains(&set("pump", FanSet::Duty(50.0))), "a pump never below its floor: {b_sets:?}");

    // A channel taken off the list is no longer managed: its exit setting, then released.
    let fewer = serde_json::json!({ "channels": [ { "device": "test:a", "channel": "fans" } ] });
    let view = update_curve(&rig.state, "c1", fewer.as_object().unwrap()).unwrap();
    assert_eq!(view["channels"].as_array().unwrap().len(), 1);
    let b_sets = taken(&log_b);
    for expected in [
        set("pump", FanSet::Duty(100.0)),
        set("pump", FanSet::Release),
        set("fans", FanSet::Hardware),
        set("fans", FanSet::Release),
    ] {
        assert!(b_sets.contains(&expected), "{expected:?} in {b_sets:?}");
    }
    assert_eq!(rig.status("test:b", "fans").state, FanState::Unmanaged);
    assert_eq!(rig.status("test:b", "pump").state, FanState::Unmanaged);

    // A channel can pick the curve itself too, and must name one that exists.
    let pick = serde_json::json!({ "mode": "curve", "curve": "c1" });
    put(&rig.state, "test:b", "fans", pick.as_object().unwrap()).unwrap();
    assert_eq!(rig.status("test:b", "fans").duty, Some(40.0));
    let wrong = serde_json::json!({ "mode": "curve", "curve": "c9" });
    assert!(matches!(put(&rig.state, "test:b", "fans", wrong.as_object().unwrap()), Err(PutError::Invalid(m)) if m.contains("c9")));
    let unknown = serde_json::json!({ "channels": [ { "device": "test:z", "channel": "fans" } ] });
    assert!(matches!(update_curve(&rig.state, "c1", unknown.as_object().unwrap()), Err(PutError::NotFound(_))));

    // A curve in use is only deleted with `release`; its channels are then unmanaged.
    assert!(matches!(delete_curve(&rig.state, "c1", false), Err(PutError::Invalid(m)) if m.contains("2 channels")));
    assert_eq!(delete_curve(&rig.state, "c1", true).unwrap()["released"], 2);
    assert_eq!(rig.status("test:a", "fans").state, FanState::Unmanaged);
    assert!(lock(&rig.state.config).fan_curves.is_empty());
    assert!(matches!(delete_curve(&rig.state, "c1", false), Err(PutError::NotFound(_))));
}

/// Fans on a coolant or fixed setting: a CPU or graphics card that overheats still
/// brings full speed, though no curve follows it.
/// A profile that ran a fan on a curve since deleted isn't handed the next new
/// curve: its id isn't given out again while the profile names it.
#[test]
fn a_new_curve_never_takes_the_id_a_profile_still_names() {
    let rig = Rig::new("curve-id-profile");
    let body = serde_json::json!({ "name": "Gaming loud" });
    assert_eq!(create_curve(&rig.state, body.as_object().unwrap()).unwrap()["id"], "c1");
    {
        let mut cfg = lock(&rig.state.config);
        let fans = &mut cfg.profile_settings.entry("Gaming".into()).or_default().fans;
        let follow = serde_json::json!({ "mode": "curve", "curve": "c1" });
        fans.entry("test:a".into()).or_default().insert("fans".into(), follow.as_object().unwrap().clone());
    }
    delete_curve(&rig.state, "c1", false).unwrap();
    let body = serde_json::json!({ "name": "Night, very quiet" });
    assert_eq!(create_curve(&rig.state, body.as_object().unwrap()).unwrap()["id"], "c2");
}

#[test]
fn a_critical_cpu_or_graphics_card_counts_though_no_curve_follows_it() {
    for signal in ["cpu.temp", "gpu.temp"] {
        let rig = Rig::new(&format!("critical-any-{signal}"));
        let (rec, log) = Recorder::new("test:rec");
        rig.adopt(rec);
        // Nothing managed: nothing to run at full speed.
        lock(&rig.state.signals).set(signal, 96.0);
        tick(&rig.state);
        assert!(!lock(&rig.state.fans.critical).active());
        rig.set("test:rec", "fans", fixed(30.0));
        lock(&rig.state.signals).set(signal, 60.0);
        tick(&rig.state);
        taken(&log);
        lock(&rig.state.signals).set(signal, 96.0);
        tick(&rig.state);
        assert_eq!(taken(&log), vec![set("fans", FanSet::Duty(100.0))]);
        assert_eq!(rig.status("test:rec", "fans").state, FanState::Critical);
    }
}

/// A reading no part can have is no reading for the safety either: 255 (an unplugged
/// sensor) doesn't set it off, and 0 (one not ready) doesn't end it.
#[test]
fn an_impossible_reading_neither_sets_off_nor_ends_the_full_speed() {
    let rig = Rig::new("critical-impossible");
    let (rec, log) = Recorder::new("test:rec");
    rig.adopt(rec);
    rig.set("test:rec", "fans", fixed(30.0));
    for bogus in [255.0, 150.5] {
        lock(&rig.state.signals).set("cpu.temp", bogus);
        tick(&rig.state);
        assert_eq!(rig.status("test:rec", "fans").state, FanState::Ok, "{bogus}");
    }
    lock(&rig.state.signals).set("cpu.temp", 96.0);
    tick(&rig.state);
    assert_eq!(rig.status("test:rec", "fans").state, FanState::Critical);
    taken(&log);
    lock(&rig.state.signals).set("cpu.temp", 0.0);
    tick(&rig.state);
    assert_eq!(rig.status("test:rec", "fans").state, FanState::Critical);
    assert!(!taken(&log).contains(&set("fans", FanSet::Duty(30.0))));
}

/// The coolant of Candela's own cooler counts while a channel is managed, though no
/// curve follows it, once it has read steady for a few rounds.
#[test]
fn an_own_coolers_coolant_counts_though_no_curve_follows_it() {
    let rig = Rig::new("own-coolant");
    let (mut rec, log) = Recorder::new("test:rec");
    rec.sensors = vec![SensorReading::new("test:rec/coolant", "Recorder", SensorKind::Temperature, "Coolant", 63.0)];
    rig.adopt(rec);
    rig.set("test:rec", "fans", fixed(30.0));
    lock(&rig.state.signals).set("cpu.temp", 50.0);
    // (A device's sensors come with its answer, so the first tick has none.)
    for _ in 0..safety::OWN_COOLANT_STEADY {
        tick(&rig.state);
        assert_eq!(rig.status("test:rec", "fans").state, FanState::Ok);
    }
    taken(&log);
    tick(&rig.state);
    assert_eq!(rig.status("test:rec", "fans").state, FanState::Critical);
    assert_eq!(taken(&log), vec![set("fans", FanSet::Duty(100.0))]);
    assert_eq!(get_safety(&rig.state)["reason"], json!("Coolant 63.0 °C"));
}

/// A coolant the curves follow that is gone while too hot keeps holding the override,
/// though an own cooler reads a cool coolant beside it.
#[test]
fn a_cool_own_coolant_doesnt_end_the_hold_of_a_followed_one_that_is_gone() {
    let rig = Rig::new("own-coolant-blind");
    let (mut rec, _log) = Recorder::new("test:rec");
    rec.sensors = vec![SensorReading::new("test:rec/coolant", "Recorder", SensorKind::Temperature, "Coolant", 35.0)];
    rig.adopt(rec);
    let curve = FanConfig {
        mode: FanMode::Curve,
        sensor: Some("aio.coolant_temp".into()),
        points: Some(vec![[30.0, 20.0], [60.0, 90.0]]),
        ..Default::default()
    };
    rig.set("test:rec", "fans", curve);
    lock(&rig.state.signals).set("cpu.temp", 50.0);
    lock(&rig.state.signals).set("aio.coolant_temp", 65.0);
    for _ in 0..safety::OWN_COOLANT_STEADY + 1 {
        tick(&rig.state);
    }
    assert_eq!(rig.status("test:rec", "fans").state, FanState::Critical);
    lock(&rig.state.signals).remove_prefix("aio.");
    for _ in 0..3 {
        tick(&rig.state);
    }
    assert_eq!(rig.status("test:rec", "fans").state, FanState::Critical);
}

#[test]
fn a_critical_temperature_the_curves_follow_runs_every_managed_channel_flat_out() {
    let rig = Rig::new("critical");
    let (rec, log) = Recorder::new("test:rec");
    let (other, other_log) = Recorder::new("test:other");
    rig.adopt(rec);
    rig.adopt(other);
    let curve = FanConfig {
        mode: FanMode::Curve,
        sensor: Some("cpu.temp".into()),
        points: Some(vec![[30.0, 20.0], [100.0, 90.0]]),
        smooth: Some(false),
        response_s: Some(0.0),
        ..Default::default()
    };
    rig.set("test:rec", "fans", curve);
    rig.set("test:rec", "pump", fixed(60.0));
    // A fixed channel on another device: managed, so it goes flat out too; the
    // other device's pump is unmanaged and never touched.
    rig.set("test:other", "fans", fixed(30.0));
    lock(&rig.state.signals).set("cpu.temp", 60.0);
    tick(&rig.state);
    taken(&log);
    taken(&other_log);
    lock(&rig.state.signals).set("cpu.temp", 96.0);
    tick(&rig.state);
    let sets = taken(&log);
    assert!(sets.contains(&set("fans", FanSet::Duty(100.0))) && sets.contains(&set("pump", FanSet::Duty(100.0))), "{sets:?}");
    assert_eq!(taken(&other_log), vec![set("fans", FanSet::Duty(100.0))]);
    assert_eq!(rig.status("test:rec", "fans").state, FanState::Critical);
    assert_eq!(rig.status("test:other", "pump").state, FanState::Unmanaged);
    let safety = view_all(&rig.state)["safety"].clone();
    assert_eq!((safety["active"].clone(), safety["reason"].clone()), (json!(true), json!("CPU 96.0 °C")));
    // The history keeps it as an event.
    let events = rig.state.history.queued();
    let started = events.iter().find(|e| e.kind == crate::history::EventKind::FanSafety).expect("event");
    assert_eq!((started.what.as_str(), started.subject.as_deref()), ("started", Some("CPU")));
    assert!(started.text.starts_with("CPU temperature 96.0 °C reached its critical"), "{}", started.text);
    // Cooler, but within the 5 °C hysteresis: still on.
    lock(&rig.state.signals).set("cpu.temp", 91.0);
    tick(&rig.state);
    assert_eq!(rig.status("test:rec", "pump").state, FanState::Critical);
    // Cool enough: back to the settings.
    lock(&rig.state.signals).set("cpu.temp", 89.0);
    tick(&rig.state);
    assert_eq!(rig.status("test:rec", "pump").duty, Some(60.0));
    assert_eq!(rig.status("test:other", "fans").duty, Some(30.0));
    assert_eq!(get_safety(&rig.state)["active"], json!(false));
    let events = rig.state.history.queued();
    assert!(events.iter().any(|e| e.kind == crate::history::EventKind::FanSafety && e.what == "ended"));
    // The levels are settings: a lower CPU level trips it at 89 °C.
    let patch = json!({ "cpu_critical": 85 });
    let view = put_safety(&rig.state, patch.as_object().unwrap()).unwrap();
    assert_eq!((view["cpu_critical"].clone(), view["active"].clone()), (json!(85.0), json!(true)));
    assert!(matches!(put_safety(&rig.state, json!({ "cpu_critical": 5 }).as_object().unwrap()), Err(PutError::Invalid(_))));
    // A coolant no curve follows doesn't count, however hot.
    put_safety(&rig.state, json!({ "cpu_critical": null }).as_object().unwrap()).unwrap();
    lock(&rig.state.signals).set("aio.coolant_temp", 105.0);
    tick(&rig.state);
    assert_eq!(get_safety(&rig.state)["active"], json!(false));
}

#[test]
fn a_curve_keeps_the_followers_of_a_device_that_isnt_there() {
    let rig = Rig::new("absent-follower");
    let (a, _log) = Recorder::new("test:a");
    rig.adopt(a);
    let body = serde_json::json!({ "name": "Case", "channels": [{ "device": "test:a", "channel": "fans" }] });
    create_curve(&rig.state, body.as_object().unwrap()).unwrap();
    // A device that followed it too is unplugged (it isn't listed at all).
    rig.set(
        "test:gone",
        "fans",
        FanConfig {
            mode: FanMode::Curve,
            curve: Some("c1".into()),
            ..Default::default()
        },
    );
    let follows = |rig: &Rig, device: &str| {
        let cfg = lock(&rig.state.config);
        cfg.fans.get(device).and_then(|m| m.get("fans")).is_some_and(|c| c.mode == FanMode::Curve && c.curve.as_deref() == Some("c1"))
    };
    // The website lists the channels it can show: the one that is gone is kept.
    let shown = serde_json::json!({ "points": [[30, 30], [80, 100]], "channels": [{ "device": "test:a", "channel": "fans" }] });
    let view = update_curve(&rig.state, "c1", shown.as_object().unwrap()).unwrap();
    assert!(follows(&rig, "test:gone"), "not taken off for not being listed");
    assert_eq!(view["channels"].as_array().unwrap().len(), 2);
    // Listing it anyway is fine; a channel of a device that isn't there and doesn't
    // follow the curve is not.
    let both = serde_json::json!({ "channels": [{ "device": "test:a", "channel": "fans" }, { "device": "test:gone", "channel": "fans" }] });
    update_curve(&rig.state, "c1", both.as_object().unwrap()).unwrap();
    let other = serde_json::json!({ "channels": [{ "device": "test:else", "channel": "fans" }] });
    assert!(matches!(update_curve(&rig.state, "c1", other.as_object().unwrap()), Err(PutError::NotFound(_))));
    // A channel the website shows and leaves out is taken off, as before.
    let none = serde_json::json!({ "channels": [] });
    update_curve(&rig.state, "c1", none.as_object().unwrap()).unwrap();
    assert!(!follows(&rig, "test:a") && follows(&rig, "test:gone"));
    // Deleting the curve lets every follower go, there or not.
    delete_curve(&rig.state, "c1", true).unwrap();
    assert!(!follows(&rig, "test:gone"));
    assert_eq!(lock(&rig.state.config).fans["test:gone"]["fans"].mode, FanMode::Unmanaged);
}

#[test]
fn a_channel_whose_shared_curve_is_gone_runs_at_its_fallback_speed() {
    let rig = Rig::new("lost-curve");
    let (rec, log) = Recorder::new("test:rec");
    rig.adopt(rec);
    lock(&rig.state.signals).set("cpu.temp", 50.0);
    // As if the configuration was edited by hand: a channel follows curve c7.
    rig.set(
        "test:rec",
        "fans",
        FanConfig {
            mode: FanMode::Curve,
            curve: Some("c7".into()),
            fallback_duty: Some(90.0),
            ..Default::default()
        },
    );
    tick(&rig.state);
    assert_eq!(taken(&log), vec![set("fans", FanSet::Duty(90.0))]);
    let st = rig.status("test:rec", "fans");
    assert_eq!(st.state, FanState::Fallback);
    assert!(st.error.unwrap().contains("c7"));
}

/// While a game's rule keeps Candela off PawnIO the CPU temperature is gone on
/// purpose: the curves assume `game_cpu_temp` instead of running at their fallback
/// speed for the whole game, and the channel says so. Other sensors still count.
#[test]
fn a_game_that_pauses_pawnio_makes_curves_assume_a_cpu_temperature() {
    let rig = Rig::new("game_cpu");
    let (rec, log) = Recorder::new("test:rec");
    rig.adopt(rec);
    let curve = FanConfig {
        mode: FanMode::Curve,
        sensor: Some("cpu.temp".into()),
        points: Some(vec![[30.0, 20.0], [100.0, 90.0]]),
        smooth: Some(false),
        response_s: Some(0.0),
        ..Default::default()
    };
    rig.set("test:rec", "fans", curve.clone());
    // No CPU temperature and no game: lost, the fallback.
    tick(&rig.state);
    waited(&rig.state);
    tick(&rig.state);
    assert_eq!(taken(&log), vec![set("fans", FanSet::Duty(100.0))]);
    assert_eq!(rig.status("test:rec", "fans").state, FanState::Fallback);
    // A game paused PawnIO: 80 °C assumed, 70 % on this curve.
    rig.state.fans.set_game_cpu(true);
    tick(&rig.state);
    assert_eq!(taken(&log), vec![set("fans", FanSet::Duty(70.0))]);
    let st = rig.status("test:rec", "fans");
    assert_eq!((st.state, st.temp), (FanState::Assumed, Some(80.0)));
    // A hotter graphics card on the same curve still wins.
    rig.set(
        "test:rec",
        "fans",
        FanConfig {
            sensors: Some(vec!["gpu.temp".into()]),
            ..curve
        },
    );
    lock(&rig.state.signals).set("gpu.temp", 88.0);
    tick(&rig.state);
    assert_eq!(rig.status("test:rec", "fans").temp, Some(88.0));
    // A CPU temperature from elsewhere (HWiNFO) is used as it is.
    lock(&rig.state.signals).set("cpu.temp", 72.0);
    lock(&rig.state.signals).set("gpu.temp", 70.0);
    tick(&rig.state);
    let st = rig.status("test:rec", "fans");
    assert_eq!((st.state, st.temp), (FanState::Ok, Some(72.0)));
    rig.state.fans.set_game_cpu(false);
}

#[test]
fn a_curve_follows_a_calculated_sensor_and_the_override_its_real_temperatures() {
    let rig = Rig::new("calculated");
    let (rec, log) = Recorder::new("test:rec");
    rig.adopt(rec);
    lock(&rig.state.config).calculated_sensors = vec![crate::calculated::CalcSensor {
        id: "delta".into(),
        name: "Coolant delta".into(),
        kind: crate::calculated::CalcKind::Difference,
        inputs: vec!["sensor:test/coolant".into(), "sensor:test/room".into()],
        offset: 0.0,
        window_s: 30.0,
    }];
    // One round of the sensor thread: a water loop's coolant and the room.
    let round = |coolant: f64, room: f64| {
        let readings = vec![
            SensorReading::new("test/coolant", "Loop", SensorKind::Temperature, "Coolant", coolant),
            SensorReading::new("test/room", "Board", SensorKind::Temperature, "Ambient", room),
        ];
        {
            let mut bus = lock(&rig.state.signals);
            for r in &readings {
                bus.set(format!("sensor:{}", r.id), r.value as f32);
            }
        }
        let made = crate::calculated::tick(&rig.state, &readings);
        let mut table = lock(&rig.state.sensors);
        for r in readings.into_iter().chain(made.iter().cloned()) {
            table.entries.insert(r.id.clone(), (crate::state::SensorEntry::new(r), 0));
        }
        made
    };
    let curve = FanConfig {
        mode: FanMode::Curve,
        sensor: Some("sensor:calc/delta".into()),
        points: Some(vec![[0.0, 20.0], [20.0, 100.0]]),
        smooth: Some(false),
        response_s: Some(0.0),
        ..Default::default()
    };
    rig.set("test:rec", "fans", curve);
    let made = round(34.0, 24.0);
    assert_eq!(made.len(), 1);
    assert_eq!(
        (made[0].id.as_str(), made[0].value, made[0].kind, made[0].unit.as_str()),
        ("calc/delta", 10.0, SensorKind::Temperature, "°C")
    );
    tick(&rig.state);
    assert_eq!(taken(&log), vec![set("fans", FanSet::Duty(60.0))]);
    assert_eq!(rig.status("test:rec", "fans").temp, Some(10.0));
    // The curves' sensor picker lists it.
    let sensors = view_all(&rig.state)["sensors"].clone();
    assert!(
        sensors.as_array().unwrap().iter().any(|s| s["id"] == "sensor:calc/delta" && s["unit"] == "°C" && s["value"] == 10.0),
        "{sensors}"
    );
    // The coolant a little below the room: a delta under 0 is a value, not "no
    // reading" as a temperature of 0 °C would be.
    round(23.0, 24.0);
    tick(&rig.state);
    assert_eq!(rig.status("test:rec", "fans").state, FanState::Ok);
    assert_eq!(taken(&log), vec![set("fans", FanSet::Duty(20.0))]);
    // The coolant critical (60 °C): judged by the coolant itself, not by the delta.
    round(58.0, 24.0);
    round(62.0, 24.0);
    tick(&rig.state);
    assert_eq!(rig.status("test:rec", "fans").state, FanState::Critical);
    assert_eq!(get_safety(&rig.state)["active"], json!(true));
    // Without its inputs it has no value: the curve falls back.
    lock(&rig.state.signals).remove_prefix("sensor:test/");
    assert!(crate::calculated::tick(&rig.state, &[]).is_empty());
}

/// A hub with fan settings that isn't there is listed with its saved names, as one
/// Candela should set but can't; one that runs, one turned off and a graphics card
/// aren't.
#[test]
fn a_controller_with_settings_that_isnt_there_is_missing() {
    let rig = Rig::new("missing");
    let (here, _log) = Recorder::new("test:here");
    rig.adopt(here);
    rig.set("test:here", "fan", fixed(40.0));
    rig.set("test:gone", "port1", FanConfig { label: Some("Front".into()), ..fixed(40.0) });
    rig.set("test:gone", "port2", FanConfig { label: Some("Rear".into()), ..Default::default() });
    rig.set("test:gone", "port3", FanConfig::default());
    rig.set("test:off", "port1", fixed(40.0));
    rig.set("nvml:GPU-1", "fan1", fixed(40.0));
    {
        let mut cfg = lock(&rig.state.config);
        cfg.devices.insert("test:off".into(), DeviceSettings { enabled: false, ..Default::default() });
    }
    let start = Instant::now();
    while !rig.state.devices.snapshot().iter().any(|s| s.info.id == "test:here" && !s.fan_channels.is_empty()) {
        assert!(start.elapsed() < Duration::from_secs(5), "the recorder runs");
        std::thread::sleep(Duration::from_millis(20));
    }
    let missing = missing(&lock(&rig.state.config), &rig.state.devices.snapshot());
    assert_eq!(missing.len(), 1, "{missing:?}");
    let m = &missing[0];
    assert_eq!((m.device.as_str(), m.error.as_deref()), ("test:gone", None));
    assert_eq!(m.channels, [("port1".to_string(), Some("Front".to_string()), true), ("port2".to_string(), Some("Rear".to_string()), false)]);
    // Taken out for good: its settings can be forgotten, but not those of one that is there.
    assert!(matches!(forget_missing(&rig.state, "test:here"), Err(PutError::Invalid(m)) if m == STILL_THERE));
    assert!(matches!(forget_missing(&rig.state, "test:off"), Err(PutError::Invalid(_))), "turned off isn't missing");
    assert!(matches!(forget_missing(&rig.state, "test:never"), Err(PutError::NotFound(_))));
    forget_missing(&rig.state, "test:gone").unwrap();
    let cfg = lock(&rig.state.config);
    assert!(super::missing(&cfg, &rig.state.devices.snapshot()).is_empty());
    let kept: Vec<&String> = cfg.fans.keys().collect();
    assert_eq!(kept, ["nvml:GPU-1", "test:here", "test:off"], "the other devices' settings stay");
}

/// Whether `text` is what the English `pattern` says, its `{placeholders}` any text.
fn says(pattern: &str, text: &str) -> bool {
    let mut parts = Vec::new();
    let mut rest = pattern;
    while let Some(open) = rest.find('{') {
        parts.push(&rest[..open]);
        rest = rest[open..].find('}').map_or("", |close| &rest[open + close + 1..]);
    }
    parts.push(rest);
    let (first, last) = (parts[0], parts[parts.len() - 1]);
    if parts.len() == 1 {
        return text == first;
    }
    let Some(mut left) = text.strip_prefix(first) else { return false };
    for p in &parts[1..parts.len() - 1] {
        match left.find(p) {
            Some(i) if !p.is_empty() => left = &left[i + p.len()..],
            _ if p.is_empty() => {}
            _ => return false,
        }
    }
    left.ends_with(last) && !left.is_empty()
}

#[test]
fn every_fan_text_has_its_words_in_the_website() {
    let words = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../web/js/lib/devices.js"));
    // The English `said.` patterns: 'said.x': 'text' or "text".
    let patterns: Vec<String> = words
        .lines()
        .filter_map(|l| l.trim().strip_prefix("'said."))
        .filter_map(|l| l.split_once("': ").map(|(_, v)| v.trim_end_matches(',')))
        .map(|v| v[1..v.len() - 1].replace("\\'", "'"))
        .collect();
    assert!(patterns.len() > 20, "{patterns:?}");
    let texts = [
        NOT_RUNNING.to_string(),
        format!("{NOT_RUNNING}: timed out waiting for the device"),
        super::NOT_FOUND.to_string(),
        super::HANDED_BACK.to_string(),
        super::DISABLED.to_string(),
        super::LIGHTING_HANDED_BACK.to_string(),
        super::NOT_LEFT.to_string(),
        super::left_to_text("iCUE"),
        super::gpu::GONE.to_string(),
        super::lost_curves_text(&["c1".to_string()]),
        super::lost_curves_text(&["c1".to_string(), "c2".to_string()]),
        super::no_value_text(&["CPU", "GPU"]),
    ];
    for t in &texts {
        assert!(patterns.iter().any(|p| says(p, t)), "no said. pattern for {t:?}");
    }
}
