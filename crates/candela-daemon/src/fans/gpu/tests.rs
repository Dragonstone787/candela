//! Graphics card fans through fan control, on the fake GPU backend: no test here
//! touches a real card.

use super::*;
use crate::config::{Config, Overrides};
use crate::fans::{ChannelStatus, FanState, create_curve, put, status_of, tick, view_all};
use candela_gpu::fake::{FakeBackend, FakeFans, FakeGpu, WriteLog};
use candela_gpu::{GpuBackend, Opened, Service};

const GPU: &str = "nvml:GPU-1";

/// The service with one fake 2-fan card (30-100 %), in a folder of its own.
struct Rig {
    state: Arc<AppState>,
    dir: PathBuf,
    log: WriteLog,
}

impl Rig {
    fn new(name: &str) -> Self {
        Self::with(name, card(false), FakeFans::new(GPU, 2, 30.0))
    }

    fn with(name: &str, gpu: FakeGpu, fans: FakeFans) -> Self {
        let dir =
            std::env::temp_dir().join(format!("candela-gpu-fans-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Self::in_dir(dir, gpu, fans)
    }

    fn in_dir(dir: PathBuf, gpu: FakeGpu, fans: FakeFans) -> Self {
        let backend = FakeBackend::new(vec![gpu]).with_fans(fans);
        let log = backend.log();
        Self::over(dir, Box::new(backend), log)
    }

    fn over(dir: PathBuf, backend: Box<dyn GpuBackend>, log: WriteLog) -> Self {
        let overrides = Overrides {
            no_hid: true,
            ..Default::default()
        };
        let mut state = AppState::new(Config::default(), dir.join("config.json"), overrides);
        let slot = Mutex::new(Some(backend));
        let opener: candela_gpu::Opener = Box::new(move |_demo| Opened {
            backends: slot.lock().unwrap().take().into_iter().collect(),
            notes: Vec::new(),
        });
        Arc::get_mut(&mut state)
            .expect("nothing else holds the state yet")
            .gpu = Service::new(opener);
        Self { state, dir, log }
    }

    fn set(&self, channel: &str, cfg: FanConfig) {
        lock(&self.state.config)
            .fans
            .entry(GPU.into())
            .or_default()
            .insert(channel.into(), cfg);
    }

    fn put(&self, channel: &str, body: Value) -> Result<Value, PutError> {
        put(&self.state, GPU, channel, body.as_object().unwrap())
    }

    fn status(&self, channel: &str) -> ChannelStatus {
        status_of(&self.state, &(GPU.into(), channel.into()))
    }

    fn last_set(&self) -> Option<(String, u32, FanSpeed)> {
        self.log.fan_sets().last().cloned()
    }

    fn file(&self) -> PathBuf {
        self.dir.join(FILE)
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        hand_back(&self.state, "the test ends", true);
        self.state.devices.stop_all();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// An RTX 3090-like card at 45 °C; `admin`: changes need administrator rights
/// (tests run without them).
fn card(admin: bool) -> FakeGpu {
    let mut g = FakeGpu::nvidia(GPU, "NVIDIA GeForce RTX 3090");
    g.writes_need_admin = admin;
    g.live.temp_c = Some(45.0);
    g
}

fn fixed(duty: f64) -> FanConfig {
    FanConfig {
        mode: FanMode::Fixed,
        duty: Some(duty),
        response_s: Some(0.0),
        ..Default::default()
    }
}

fn channel<'a>(all: &'a Value, channel: &str) -> &'a Value {
    all["channels"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["device"] == GPU && c["channel"] == channel)
        .unwrap_or_else(|| panic!("no {channel}: {all}"))
}

fn at(percent: f64, fan: u32) -> (String, u32, FanSpeed) {
    (GPU.to_string(), fan, FanSpeed::Percent(percent))
}

fn auto(fan: u32) -> (String, u32, FanSpeed) {
    (GPU.to_string(), fan, FanSpeed::Auto)
}

#[test]
fn gpu_fans_are_left_alone_until_a_mode_sets_a_speed() {
    let rig = Rig::new("alone");
    tick(&rig.state);
    assert!(
        !rig.state.gpu.is_open(),
        "no GPU fan to run: the drivers stay closed"
    );

    // The page lists one channel per fan, read only.
    let all = view_all(&rig.state);
    let fan1 = channel(&all, "fan1");
    assert_eq!(
        (&fan1["name"], &fan1["kind"], &fan1["state"]),
        (&json!("Fan 1"), &json!("fan"), &json!("unmanaged"))
    );
    assert_eq!(fan1["device_name"], "NVIDIA GeForce RTX 3090");
    assert_eq!(fan1["limits"]["min_duty"], 30.0);
    assert_eq!(fan1["limits"]["can_stop"], false);
    assert_eq!(
        (
            &fan1["gpu"]["fan"],
            &fan1["gpu"]["auto"],
            &fan1["gpu"]["blocked"]
        ),
        (&json!(1), &json!(true), &Value::Null)
    );
    assert_eq!(channel(&all, "fan2")["name"], "Fan 2");
    tick(&rig.state);
    // The card's own control is not a speed: nothing is set for it either.
    rig.put("fan1", json!({ "mode": "hardware" })).unwrap();
    tick(&rig.state);
    assert!(rig.log.fan_sets().is_empty());
    assert!(!rig.file().exists());
}

#[test]
fn fans_the_card_maker_names_keep_those_names() {
    // Like an ROG Astral: NVML's fan 0 cools the sides, fan 1 the center and rear.
    let fans = FakeFans::new(GPU, 2, 30.0).named(&["Sides", "Center & rear"]);
    let rig = Rig::with("named", card(false), fans);
    let all = view_all(&rig.state);
    assert_eq!(channel(&all, "fan1")["name"], json!("Sides"));
    assert_eq!(channel(&all, "fan2")["name"], json!("Center & rear"));
}

#[test]
fn a_gpu_fan_runs_its_curve_within_the_cards_range_and_goes_back_to_the_card() {
    let rig = Rig::new("curve");
    lock(&rig.state.signals).set("gpu.temp", 70.0);
    // 10 % is below the card's minimum of 30 %.
    let v = rig
        .put(
            "fan1",
            json!({ "mode": "fixed", "duty": 10, "response_s": 0 }),
        )
        .unwrap();
    assert_eq!(rig.log.fan_sets(), [at(30.0, 0)]);
    assert_eq!(v["state"], "ok");
    assert_eq!(v["duty"], 30.0);
    let listed: Value =
        serde_json::from_str(&std::fs::read_to_string(rig.file()).unwrap()).unwrap();
    assert_eq!(
        listed,
        json!({ "fans": [{ "gpu": GPU, "fan": 0 }] }),
        "the file lists the fan Candela runs"
    );

    // A curve follows the GPU's temperature unless the user picks a sensor.
    let v = rig
        .put("fan2", json!({ "mode": "curve", "points": [[40, 30], [80, 90]], "smooth": false, "response_s": 0 }))
        .unwrap();
    assert_eq!(v["config"]["sensor"], "gpu.temp");
    assert_eq!(rig.status("fan2").duty, Some(75.0));
    assert_eq!(rig.last_set(), Some(at(75.0, 1)));
    // An unchanged speed isn't sent again.
    let sent = rig.log.fan_sets().len();
    tick(&rig.state);
    assert_eq!(rig.log.fan_sets().len(), sent);
    // Hotter: faster.
    lock(&rig.state.signals).set("gpu.temp", 80.0);
    tick(&rig.state);
    assert_eq!(rig.last_set(), Some(at(90.0, 1)));

    // A GPU fan always goes back to its card when Candela lets go.
    assert!(matches!(
        rig.put("fan1", json!({ "on_exit": "keep" })),
        Err(PutError::Invalid(_))
    ));
    assert!(matches!(
        rig.put("fan1", json!({ "exit_duty": 80 })),
        Err(PutError::Invalid(_))
    ));
    rig.put("fan1", json!({ "mode": "unmanaged" })).unwrap();
    assert_eq!(rig.last_set(), Some(auto(0)));
    rig.put("fan2", json!({ "mode": "hardware" })).unwrap();
    assert_eq!(rig.last_set(), Some(auto(1)));
    assert!(rig.state.gpu.held_fans().is_empty());
    assert!(!rig.file().exists(), "no fan runs: no file");
    let fans = rig.state.gpu.fans(crate::gpu::context(&rig.state));
    assert!(fans[0].fans.iter().all(|f| f.auto == Some(true)));
}

#[test]
fn shared_curves_and_the_too_hot_override_drive_gpu_fans_too() {
    let rig = Rig::new("shared");
    {
        let mut bus = lock(&rig.state.signals);
        bus.set("cpu.temp", 50.0);
        bus.set("gpu.temp", 60.0);
    }
    let body = json!({
        "name": "Case", "sensors": ["gpu.temp"], "points": [[40, 30], [80, 70]],
        "smooth": false, "response_s": 0,
        "channels": [{ "device": GPU, "channel": "fan1" }, { "device": GPU, "channel": "fan2" }],
    });
    create_curve(&rig.state, body.as_object().unwrap()).unwrap();
    assert!(rig.log.fan_sets().contains(&at(50.0, 0)) && rig.log.fan_sets().contains(&at(50.0, 1)));
    // Too hot: every managed fan at full speed, the GPU's too.
    let critical = lock(&rig.state.config)
        .fan_safety
        .critical(super::super::safety::Part::Gpu);
    lock(&rig.state.signals).set("gpu.temp", critical as f32 + 1.0);
    tick(&rig.state);
    tick(&rig.state);
    assert_eq!(rig.status("fan1").state, FanState::Critical);
    assert!(
        rig.log.fan_sets().contains(&at(100.0, 0)),
        "{:?}",
        rig.log.fan_sets()
    );
}

#[test]
fn without_admin_rights_speed_modes_are_refused_and_nothing_is_set() {
    let rig = Rig::with("admin", card(true), FakeFans::new(GPU, 2, 30.0));
    let all = view_all(&rig.state);
    let fan1 = channel(&all, "fan1");
    assert_eq!(fan1["gpu"]["needs_admin"], true);
    assert_eq!(
        fan1["gpu"]["blocked"],
        candela_gpu::tuning::needs_admin_text()
    );
    assert!(matches!(
        rig.put("fan1", json!({ "mode": "fixed", "duty": 50 })),
        Err(PutError::NeedsAdmin(m)) if m == candela_gpu::tuning::needs_admin_text()
    ));
    let body = json!({ "name": "GPU", "channels": [{ "device": GPU, "channel": "fan1" }] });
    assert!(matches!(
        create_curve(&rig.state, body.as_object().unwrap()),
        Err(PutError::NeedsAdmin(_))
    ));
    // The card's own control needs no rights.
    rig.put("fan1", json!({ "mode": "hardware" })).unwrap();
    // A speed saved while Candela had the rights: an error on the channel, nothing set.
    rig.set("fan2", fixed(60.0));
    tick(&rig.state);
    let st = rig.status("fan2");
    assert_eq!(st.state, FanState::Error);
    assert_eq!(
        st.error.as_deref(),
        Some(candela_gpu::tuning::needs_admin_text())
    );
    assert!(rig.log.fan_sets().is_empty());
}

#[test]
fn a_refusing_driver_is_an_error_on_the_channel() {
    let rig = Rig::new("refusing");
    rig.log.refuse_fans(Some(WriteError::NoPermission(
        "the NVIDIA driver wants root for this".into(),
    )));
    rig.set("fan1", fixed(60.0));
    tick(&rig.state);
    let st = rig.status("fan1");
    assert_eq!(st.state, FanState::Error);
    assert!(st.error.unwrap().contains("wants root"));
    assert!(rig.state.gpu.held_fans().is_empty());
}

#[test]
fn sleep_stopping_and_failing_ticks_hand_the_fans_back() {
    let rig = Rig::new("hand-back");
    rig.set("fan1", fixed(60.0));
    tick(&rig.state);
    assert_eq!(rig.state.gpu.held_fans(), [(GPU.to_string(), 0)]);

    // Sleep: back to the card, and left to it until the PC wakes up.
    hand_back(&rig.state, "the PC goes to sleep", true);
    assert_eq!(rig.last_set(), Some(auto(0)));
    assert!(rig.state.gpu.held_fans().is_empty());
    assert!(!rig.file().exists());
    tick(&rig.state);
    assert!(rig.state.gpu.held_fans().is_empty());
    assert_eq!(rig.status("fan1").state, FanState::Paused);
    resume(&rig.state);
    tick(&rig.state);
    assert_eq!(rig.last_set(), Some(at(60.0, 0)));

    // Ticks that keep failing: back to the card until one runs again.
    hand_back(&rig.state, "fan control keeps failing", false);
    assert_eq!(rig.last_set(), Some(auto(0)));
    tick(&rig.state);
    assert_eq!(rig.last_set(), Some(at(60.0, 0)));

    // Stopping.
    hand_back(&rig.state, "Candela is stopping", true);
    assert_eq!(rig.last_set(), Some(auto(0)));
    assert!(!rig.file().exists());
}

#[test]
fn the_fans_go_back_when_the_ticks_stop() {
    let rig = Rig::new("watchdog");
    rig.state.fans.gpu.watchdog_ms.store(150, Ordering::Relaxed);
    rig.set("fan2", fixed(65.0));
    tick(&rig.state);
    assert_eq!(rig.state.gpu.held_fans().len(), 1);
    let deadline = Instant::now() + Duration::from_secs(30);
    while !rig.state.gpu.held_fans().is_empty() {
        assert!(
            Instant::now() < deadline,
            "the watchdog never handed the fan back"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(rig.last_set(), Some(auto(1)));
    let deadline = Instant::now() + Duration::from_secs(30);
    while rig.file().exists() {
        assert!(Instant::now() < deadline, "the file stayed");
        std::thread::sleep(Duration::from_millis(20));
    }
    // (Its thread, with the short wait, ends before the ticks are back: a tick may take
    // longer than that on a busy computer.)
    while rig.state.fans.gpu.watching.load(Ordering::SeqCst) {
        assert!(Instant::now() < deadline, "the watchdog's thread stayed");
        std::thread::sleep(Duration::from_millis(5));
    }
    // The ticks are back and take the same fan again: the file lists it again,
    // so a crash now would still hand it back at the next start.
    rig.state.fans.gpu.watchdog_ms.store(60_000, Ordering::Relaxed);
    tick(&rig.state);
    assert_eq!(rig.state.gpu.held_fans().len(), 1);
    assert!(rig.file().exists(), "listed again");
}

#[test]
fn a_fan_the_card_takes_back_is_set_again_and_a_gone_card_is_an_error() {
    let rig = Rig::new("lost");
    rig.set("fan1", fixed(55.0));
    tick(&rig.state);
    assert_eq!(rig.log.fan_sets(), [at(55.0, 0)]);
    // A driver reset hands the fan back to the card: Candela sets it again.
    rig.log.reset_fans(GPU);
    tick(&rig.state);
    assert_eq!(rig.log.fan_sets(), [at(55.0, 0), at(55.0, 0)]);

    // The card falls off the bus: its fans show an error.
    rig.log.lose_gpu(GPU, true);
    tick(&rig.state);
    let st = rig.status("fan1");
    assert_eq!(st.state, FanState::Error);
    assert!(st.error.unwrap().contains("isn't there any more"));
    let lost = [(GPU.to_string(), "fan1".to_string())];
    assert!(rig.state.fans.faults().iter().map(|(key, _)| key).eq(&lost), "not the fan left alone");
    let names = super::super::channel_names(&rig.state, &lost);
    assert_eq!(names, [("Fan 1".to_string(), "NVIDIA GeForce RTX 3090".to_string())]);
    // Back again: run again.
    rig.log.lose_gpu(GPU, false);
    tick(&rig.state);
    assert_eq!(rig.status("fan1").state, FanState::Ok);
    assert_eq!(rig.last_set(), Some(at(55.0, 0)));
}

/// A driver update while Candela runs: the driver opened before never names the
/// card again, one opened afresh does.
#[test]
fn a_card_that_stays_gone_gets_its_drivers_opened_afresh() {
    let mut rig = Rig::new("reopened");
    let backends = [0, 1].map(|_| FakeBackend::new(vec![card(false)]).with_fans(FakeFans::new(GPU, 2, 30.0)));
    let logs = [backends[0].log(), backends[1].log()];
    let left = Mutex::new(backends.into_iter());
    Arc::get_mut(&mut rig.state).unwrap().gpu = Service::new(Box::new(move |_| Opened {
        backends: lock(&left).next().map(|b| Box::new(b) as Box<dyn GpuBackend>).into_iter().collect(),
        notes: Vec::new(),
    }));
    rig.set("fan1", fixed(55.0));
    tick(&rig.state);
    logs[0].lose_gpu(GPU, true);
    for _ in 0..REOPEN_AFTER {
        tick(&rig.state);
        assert_eq!(rig.status("fan1").state, FanState::Error);
        assert!(logs[1].fan_sets().is_empty());
    }
    tick(&rig.state);
    assert_eq!(rig.status("fan1").state, FanState::Ok);
    assert_eq!(logs[1].fan_sets(), [at(55.0, 0)]);
}

#[test]
fn a_fan_left_at_a_fixed_speed_by_a_crash_goes_back_at_the_next_start() {
    let dir = std::env::temp_dir().join(format!("candela-gpu-fans-{}-crash", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    // What a crash leaves: the file, and the fan at its speed.
    let left = {
        let rig = Rig::in_dir(dir.clone(), card(false), FakeFans::new(GPU, 2, 30.0));
        rig.set("fan2", fixed(70.0));
        tick(&rig.state);
        std::fs::read_to_string(rig.file()).unwrap()
    };
    let crashed = || {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(FILE), &left).unwrap();
        let mut fans = FakeFans::new(GPU, 2, 30.0);
        fans.fixed[1] = Some(70.0);
        fans
    };

    let rig = Rig::in_dir(dir.clone(), card(false), crashed());
    recover(&rig.state);
    assert_eq!(rig.log.fan_sets(), [auto(1)]);
    assert!(!rig.file().exists());
    let fans = rig.state.gpu.fans(crate::gpu::context(&rig.state));
    assert_eq!(fans[0].fans[1].auto, Some(true));
    drop(rig);

    // A start that can't hand it back (no rights) keeps the file for the next.
    let rig = Rig::in_dir(dir.clone(), card(false), crashed());
    rig.log
        .refuse_fans(Some(WriteError::NoPermission("root".into())));
    recover(&rig.state);
    assert!(rig.file().exists());
    tick(&rig.state);
    assert!(
        rig.file().exists(),
        "kept while the fan may still be at its speed"
    );
    drop(rig);

    // Without the file nothing is opened at start.
    let rig = Rig::in_dir(dir, card(false), FakeFans::new(GPU, 2, 30.0));
    recover(&rig.state);
    assert!(!rig.state.gpu.is_open());
}

#[test]
fn a_card_whose_lighting_is_handed_back_goes_back_to_its_own_fan_control() {
    use crate::handback::{By, Kind};
    use candela_core::virtual_device::VirtualDevice;
    let mut gpu = card(false);
    gpu.pci = Some(candela_gpu::Pci {
        bus: 1,
        device: 0,
        function: 0,
        vendor: 0x10de,
        device_id: 0x2204,
        subsystem_vendor: 0x1043,
        subsystem_device: 0x87b3,
    });
    let rig = Rig::with("lit", gpu, FakeFans::new(GPU, 2, 30.0));
    rig.set("fan1", fixed(60.0));
    tick(&rig.state);
    assert_eq!(rig.last_set(), Some(at(60.0, 0)));
    // The card's lighting, named by its PCI address as the ASUS driver names it
    // (demo devices' ids start with `virtual:`), and a card's lighting that says
    // nothing of where it sits.
    const LIGHT: &str = "virtual:asus_ene_gpu:pci-01:00.0";
    const SOMEWHERE: &str = "virtual:gpu";
    for (id, name) in [(LIGHT, "Astral lighting"), (SOMEWHERE, "Some lighting")] {
        let id = id.strip_prefix("virtual:").unwrap();
        rig.state.devices.adopt(
            Box::new(VirtualDevice::gpu(id, name, vec![8, 8])),
            &crate::config::DeviceSettings::default(),
        );
    }
    let plan = crate::handback::plan(&rig.state, Kind::Device, LIGHT).unwrap();
    let fans: Vec<_> = plan.fans.iter().filter(|f| f.device == GPU).collect();
    assert_eq!(fans.len(), 1, "{:?}", plan.fans);
    assert_eq!(
        (
            fans[0].channel.as_str(),
            fans[0].after,
            fans[0].can_hand_back
        ),
        ("fan1", "hardware", true)
    );
    assert!(
        fans[0]
            .text
            .ends_with("goes back to the card's own control until you take Astral lighting back."),
        "{}",
        fans[0].text
    );
    assert!(!plan.confirm && plan.notes.is_empty());
    let other = crate::handback::plan(&rig.state, Kind::Device, SOMEWHERE).unwrap();
    assert!(other.fans.iter().all(|f| f.device != GPU));
    assert_eq!(
        other.notes,
        [
            "Candela keeps setting the fans of NVIDIA GeForce RTX 3090: it can't tell which graphics card Some lighting is on, so the maker's app may fight Candela over them."
        ]
    );

    // Handed back: the fan goes back to the card, and stays with it.
    crate::handback::hand_back(&rig.state, Kind::Device, LIGHT, By::User, false).unwrap();
    tick(&rig.state);
    assert_eq!(rig.last_set(), Some(auto(0)));
    assert!(rig.state.gpu.held_fans().is_empty());
    let error = rig.status("fan1").error.unwrap_or_default();
    assert!(error.contains("lighting is handed back"), "{error}");
    tick(&rig.state);
    assert_eq!(rig.last_set(), Some(auto(0)));
    // Taken back: its setting again.
    crate::handback::take_back(&rig.state, Kind::Device, LIGHT).unwrap();
    tick(&rig.state);
    assert_eq!(rig.last_set(), Some(at(60.0, 0)));
}

/// A driver whose readings stop while its gate is shut, as one that hangs.
struct Stalling {
    backend: FakeBackend,
    /// Shut; somebody waits at it.
    gate: Arc<(Mutex<(bool, bool)>, std::sync::Condvar)>,
}

impl GpuBackend for Stalling {
    fn name(&self) -> &'static str {
        "Stalling"
    }

    fn read(&mut self) -> Vec<candela_gpu::GpuReading> {
        let (shut, turn) = &*self.gate;
        let mut g = shut.lock().unwrap();
        while g.0 {
            g.1 = true;
            g = turn.wait(g).unwrap();
        }
        drop(g);
        self.backend.read()
    }

    fn write(&mut self, id: &str, setting: candela_gpu::Setting, value: f64) -> Result<(), candela_gpu::WriteError> {
        self.backend.write(id, setting, value)
    }

    fn read_fans(&mut self) -> Vec<Card> {
        self.backend.read_fans()
    }

    fn set_fan(&mut self, id: &str, index: u32, speed: FanSpeed) -> Result<(), candela_gpu::WriteError> {
        self.backend.set_fan(id, index, speed)
    }
}

/// With the Cooling page open and no card fan run by Candela, a round of fan control
/// doesn't wait while a driver hangs for somebody else.
#[test]
fn a_round_without_card_fans_never_waits_for_a_hanging_driver() {
    let backend = FakeBackend::new(vec![card(false)]).with_fans(FakeFans::new(GPU, 2, 30.0));
    let log = backend.log();
    let gate = Arc::new((Mutex::new((true, false)), std::sync::Condvar::new()));
    let stalling = Stalling { backend, gate: Arc::clone(&gate) };
    let dir = std::env::temp_dir().join(format!("candela-gpu-fans-{}-stall", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let rig = Rig::over(dir, Box::new(stalling), log);
    view_all(&rig.state);
    let reader = Arc::clone(&rig.state);
    let stuck = std::thread::spawn(move || reader.gpu.list(crate::gpu::context(&reader)));
    while !gate.0.lock().unwrap().1 {
        std::thread::sleep(Duration::from_millis(5));
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let round = Arc::clone(&rig.state);
    std::thread::spawn(move || {
        tick(&round);
        let _ = tx.send(());
    });
    let done = rx.recv_timeout(Duration::from_secs(30));
    gate.0.lock().unwrap().0 = false;
    gate.1.notify_all();
    stuck.join().unwrap();
    assert!(done.is_ok(), "the round waited for the driver");
}
