//! The test run through real device workers: what it measures, that everything else
//! runs on meanwhile, and everything that ends it.

use super::*;
use crate::fans::measure::{self, HEARD_FOR, TIME_LIMIT};

/// A hub with a pump and two fans that stop below 22 % and start at 30 %; the speed is
/// there at once.
struct Hub {
    info: DeviceInfo,
    channels: Vec<FanChannel>,
    /// Duty and speed of each channel.
    now: Arc<Mutex<BTreeMap<String, (f64, u32)>>>,
    /// Commands fail.
    deaf: Arc<AtomicBool>,
    /// The pump stands below 55 %.
    weak: Arc<AtomicBool>,
}

type Speeds = Arc<Mutex<BTreeMap<String, (f64, u32)>>>;

impl Device for Hub {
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
        self.channels.clone()
    }
    fn set_fan(&mut self, channel: &str, set: FanSet) -> DeviceResult<()> {
        if self.deaf.load(Ordering::SeqCst) {
            return Err(DeviceError::Io("pipe".into()));
        }
        let duty = match set {
            FanSet::Duty(d) => f64::from(d),
            FanSet::Hardware => 40.0,
            // (As it is.)
            FanSet::Release => return Ok(()),
        };
        let mut now = self.now.lock().unwrap();
        let (was, rpm) = now.entry(channel.to_string()).or_insert((40.0, 800));
        let weak = channel == "pump" && self.weak.load(Ordering::SeqCst);
        let starts = if weak { 55.0 } else if *rpm == 0 { 30.0 } else { 22.0 };
        (*was, *rpm) = (duty, if duty < starts { 0 } else { (duty * 20.0) as u32 });
        Ok(())
    }
    fn fan_readings(&mut self) -> Vec<FanReading> {
        let now = self.now.lock().unwrap();
        self.channels.iter().map(|c| FanReading::new(c.id.clone(), now.get(&c.id).map(|x| x.1), None)).collect()
    }
}

struct Bench {
    rig: Rig,
    now: Speeds,
    deaf: Arc<AtomicBool>,
    weak: Arc<AtomicBool>,
}

impl Bench {
    /// The hub with its fans on a curve on the CPU (40 °C: 40 %), its pump at 60 %, and
    /// a processor at 40 °C.
    fn new(name: &str) -> Self {
        Self::with(name, |_| {})
    }

    fn with(name: &str, change: impl FnOnce(&mut Vec<FanChannel>)) -> Self {
        let rig = Rig::new(name);
        let mut channels = vec![
            FanChannel::pump("pump", "Pump", 50.0),
            FanChannel::fan("front", "Front", 1).with_stop(true),
            FanChannel::fan("rear", "Rear", 1).with_stop(true),
        ];
        change(&mut channels);
        let (now, deaf, weak) = (Speeds::default(), Arc::default(), Arc::default());
        let info = Recorder::new("test:hub").0.info;
        let hub = Hub { info, channels, now: Arc::clone(&now), deaf: Arc::clone(&deaf), weak: Arc::clone(&weak) };
        rig.state.devices.adopt(Box::new(hub), &DeviceSettings::default());
        let b = Self { rig, now, deaf, weak };
        let curve = FanConfig {
            mode: FanMode::Curve,
            sensor: Some("cpu.temp".into()),
            points: Some(vec![[0.0, 0.0], [100.0, 100.0]]),
            smooth: Some(false),
            response_s: Some(0.0),
            hysteresis: Some(0.0),
            ..Default::default()
        };
        b.rig.set("test:hub", "front", curve.clone());
        b.rig.set("test:hub", "rear", curve);
        b.rig.set("test:hub", "pump", fixed(60.0));
        b.cpu(40.0);
        tick(&b.rig.state);
        b
    }

    fn state(&self) -> &AppState {
        &self.rig.state
    }

    fn cpu(&self, t: f32) {
        lock(&self.rig.state.signals).set("cpu.temp", t);
    }

    /// The processor gets to `t` in steps small enough to be believed at once, with a
    /// tick after each but the last.
    fn warm(&self, from: f32, t: f32) {
        let steps = ((t - from).abs() / 15.0).ceil().max(1.0) as u32;
        for i in 1..=steps {
            self.cpu(from + (t - from) * i as f32 / steps as f32);
            if i < steps {
                tick(self.state());
            }
        }
    }

    fn start(&self, channels: &[&str]) -> Result<Value, PutError> {
        let list: Vec<Value> = channels.iter().map(|c| json!({ "device": "test:hub", "channel": c })).collect();
        measure::start(self.state(), json!({ "channels": list }).as_object().unwrap())
    }

    /// The page says that it is there, `by` passes, and fan control ticks.
    fn go(&self, by: u64) -> Value {
        let id = measure::view(self.state())["id"].clone();
        measure::keep(self.state(), json!({ "id": id }).as_object().unwrap()).unwrap();
        self.cpu(40.0);
        measure::age(self.state(), Duration::from_secs(by));
        tick(self.state());
        measure::view(self.state())
    }

    /// The duties the device was sent last.
    fn duty(&self, channel: &str) -> f64 {
        self.now.lock().unwrap()[channel].0
    }

    /// Until the run asks the front fan for less than `duty`.
    fn until_below(&self, duty: f64) {
        for _ in 0..200 {
            self.go(4);
            if self.duty("front") < duty {
                return;
            }
        }
        panic!("never below {duty} %");
    }
}

fn how(v: &Value) -> &str {
    v["ended"]["how"].as_str().unwrap_or("")
}

#[test]
fn a_run_measures_one_after_the_other_while_the_rest_runs_on() {
    let b = Bench::new("measure");
    let before = view_all(b.state());
    assert!(before["channels"].as_array().unwrap().iter().filter(|c| c["device"] == "test:hub").all(|c| c["no_test"].is_null() && c["measured"].is_null()), "{before}");
    let v = b.start(&["front", "pump"]).unwrap();
    assert_eq!((v["running"].clone(), v["channels"][0]["state"].clone(), v["channels"][1]["state"].clone()), (json!(true), json!("running"), json!("waiting")));
    assert_eq!(v["temps"], json!([{ "part": "cpu", "temp": 40.0, "limit": 85.0 }]));
    assert_eq!(b.rig.status("test:hub", "front").state, FanState::Testing);
    assert_eq!((b.duty("front"), b.duty("rear"), b.duty("pump")), (100.0, 40.0, 60.0), "its duty is there at once");
    let mut pump_seen = Vec::new();
    let mut v = v;
    for _ in 0..300 {
        v = b.go(4);
        if v["channels"][0]["state"] == "running" {
            assert_eq!((b.duty("rear"), b.duty("pump")), (40.0, 60.0), "the others follow their settings");
        } else {
            pump_seen.push(b.duty("pump"));
        }
        if v["running"] == false {
            break;
        }
    }
    assert_eq!(how(&v), "done");
    assert!(pump_seen.iter().all(|d| *d >= 50.0) && pump_seen.contains(&50.0), "the pump's floor: {pump_seen:?}");
    let front = &v["channels"][0]["measured"];
    assert_eq!((front["stops_below"].clone(), front["starts_at"].clone(), front["points"][0].clone()), (json!(24.0), json!(30.0), json!([24.0, 480.0])));
    // Saved for this PC, apart from the settings, and shown.
    let saved: Config = serde_json::from_slice(&std::fs::read(b.rig.dir.join("config.json")).unwrap()).unwrap();
    assert_eq!(saved.fan_measured["test:hub"].keys().collect::<Vec<_>>(), ["front", "pump"]);
    assert_eq!(saved.fans, lock(&b.state().config).fans);
    let all = view_all(b.state());
    let front = all["channels"].as_array().unwrap().iter().find(|c| c["channel"] == "front").unwrap();
    assert_eq!((front["measured"]["stops_below"].clone(), front["measured"]["starts_at"].clone(), front["measured"]["fits"].clone()), (json!(24.0), json!(30.0), json!(true)));
    // Back at their settings; and from now on the fan stops and starts as it can.
    tick(b.state());
    assert_eq!((b.duty("front"), b.duty("pump")), (40.0, 60.0));
    b.cpu(22.0);
    tick(b.state());
    assert_eq!((b.duty("front"), b.duty("rear")), (24.0, 22.0), "the lowest it keeps turning at");
    b.cpu(18.0);
    tick(b.state());
    assert_eq!((b.duty("front"), b.duty("rear")), (0.0, 18.0), "stopped cleanly");
    b.cpu(31.0);
    tick(b.state());
    assert_eq!(b.duty("front"), 35.0, "a push from standstill");
    assert!(b.rig.state.fans.faults().is_empty());
    // Forgotten: as before.
    measure::forget(b.state(), "test:hub", "front").unwrap();
    b.cpu(18.0);
    tick(b.state());
    assert_eq!(b.duty("front"), 18.0);
    assert!(matches!(measure::forget(b.state(), "test:hub", "front"), Err(PutError::NotFound(_))));
}

/// Everything that ends a run gives the fan back to its curve with the tick that sees it.
#[test]
fn whatever_ends_a_run_gives_the_fan_back_to_its_curve() {
    type Act = fn(&Bench);
    let cases: [(&str, &str, Act); 11] = [
        ("stop", "stopped", |b| {
            measure::stop(b.state());
        }),
        ("hot", "hot", |b| b.warm(40.0, 85.0)),
        ("sensor", "sensor", |b| lock(&b.state().signals).remove_prefix("cpu.")),
        ("nonsense", "sensor", |b| b.cpu(0.0)),
        ("frozen", "frozen", |b| measure::freeze(b.state(), Duration::from_secs(60))),
        ("asleep", "sleep", |b| crate::session_events::suspending(b.state())),
        ("page", "page", |b| measure::age(b.state(), HEARD_FOR)),
        ("game", "game", |b| {
            let status = candela_core::GameStatus { running: true, ..Default::default() };
            let game = crate::state::GameEntry {
                id: "test".into(),
                name: "Test Game".into(),
                kind: "adapter".into(),
                status,
                signals: Vec::new(),
                events: Vec::new(),
                values: Default::default(),
                diagnostics: Default::default(),
            };
            lock(&b.state().games).insert("test".into(), game);
        }),
        ("changed", "changed", |b| {
            put(b.state(), "test:hub", "front", json!({ "hysteresis": 1 }).as_object().unwrap()).unwrap();
        }),
        ("time", "time", |b| {
            // (Heard of meanwhile.)
            measure::age(b.state(), TIME_LIMIT);
            let id = measure::view(b.state())["id"].clone();
            measure::keep(b.state(), json!({ "id": id }).as_object().unwrap()).unwrap();
        }),
        ("crash", "crashed", |b| measure::end(b.state(), measure::Ended::Crashed)),
    ];
    for (name, want, act) in cases {
        let b = Bench::new(&format!("ends-{name}"));
        b.start(&["front", "rear"]).unwrap();
        b.until_below(30.0);
        act(&b);
        tick(b.state());
        let v = measure::view(b.state());
        assert_eq!((v["running"].clone(), how(&v)), (json!(false), want), "{name}: {v}");
        assert!(v["channels"].as_array().unwrap().iter().all(|c| c["state"] == "left"), "{name}: {v}");
        let curve = match name {
            "hot" => 85.0,
            // (A lost sensor holds its last value for 3 s.)
            _ => 40.0,
        };
        assert_eq!((b.duty("front"), b.duty("rear")), (curve, curve), "{name}");
        assert_ne!(b.rig.status("test:hub", "front").state, FanState::Testing, "{name}");
        assert!(lock(&b.state().config).fan_measured.is_empty(), "{name}: half a table is none");
        // It doesn't go on by itself.
        tick(b.state());
        assert_eq!(how(&measure::view(b.state())), want, "{name}");
    }
}

/// Too hot while a fan is under test: full speed in that same tick, like any other.
#[test]
fn the_too_hot_override_comes_before_the_run() {
    let b = Bench::new("override");
    b.start(&["front"]).unwrap();
    b.until_below(25.0);
    b.warm(40.0, 80.0);
    b.cpu(96.0);
    tick(b.state());
    assert_eq!(["front", "rear", "pump"].map(|c| b.duty(c)), [100.0; 3]);
    assert_eq!(b.rig.status("test:hub", "front").state, FanState::Critical);
    assert_eq!(measure::view(b.state())["ended"], json!({ "how": "hot", "what": ["cpu", 96.0] }));
    // Off, the margin still ends it.
    let b = Bench::new("override-off");
    put_safety(b.state(), json!({ "enabled": false }).as_object().unwrap()).unwrap();
    b.start(&["front"]).unwrap();
    b.warm(40.0, 86.0);
    tick(b.state());
    assert_eq!((how(&measure::view(b.state())), b.duty("front")), ("hot", 86.0));
}

/// The coolant ends a run also where no curve follows it: the fans that are slowed down
/// may be its radiator's.
#[test]
fn the_coolant_is_watched_too() {
    let b = Bench::new("measuring-coolant");
    let coolant = |t: f32| lock(&b.state().signals).set("aio.coolant_temp", t);
    coolant(46.0);
    tick(b.state());
    let Err(PutError::Invalid(why)) = b.start(&["front"]) else { panic!("within 15 °C of its critical 60") };
    assert!(why.contains("too warm"), "{why}");
    coolant(40.0);
    tick(b.state());
    let v = b.start(&["front"]).unwrap();
    assert_eq!(v["temps"], json!([{ "part": "cpu", "temp": 40.0, "limit": 85.0 }, { "part": "coolant", "temp": 40.0, "limit": 50.0 }]));
    coolant(50.5);
    assert_eq!(b.go(1)["ended"], json!({ "how": "hot", "what": ["coolant", 50.5] }));
    assert_eq!(b.duty("front"), 40.0);
}

#[test]
fn a_fan_the_run_left_standing_is_started_again() {
    let b = Bench::new("standing");
    b.cpu(26.0);
    b.start(&["front"]).unwrap();
    b.until_below(22.0);
    assert_eq!(b.now.lock().unwrap()["front"], (21.0, 0));
    b.cpu(26.0);
    measure::stop(b.state());
    assert_eq!(b.now.lock().unwrap()["front"], (100.0, 2000), "26 % wouldn't start it");
}

#[test]
fn a_device_that_is_lost_paused_or_deaf_ends_it() {
    let b = Bench::new("deaf");
    b.start(&["front", "rear"]).unwrap();
    b.deaf.store(true, Ordering::SeqCst);
    let v = b.go(1);
    assert_eq!((how(&v), v["channels"][1]["state"].clone()), ("device", json!("left")), "{v}");
    let b = Bench::new("paused-test");
    b.start(&["front"]).unwrap();
    b.state().devices.set_paused(&BTreeSet::from(["test:hub".to_string()]));
    assert_eq!(how(&b.go(1)), "device");
    let b = Bench::new("gone");
    b.start(&["front"]).unwrap();
    b.state().devices.stop_all();
    assert_eq!(how(&b.go(1)), "device");
}

/// When the PC powers off, the channel stays at its curve's speed, not the run's.
#[test]
fn at_power_off_a_fan_under_test_is_left_at_its_curves_speed() {
    let b = Bench::with("power-off", |c| c[1] = c[1].clone().without_hand_back());
    b.start(&["front"]).unwrap();
    b.until_below(25.0);
    let ch = b.state().devices.snapshot()[0].fan_channels[1].clone();
    let key = ("test:hub".to_string(), "front".to_string());
    assert_eq!(lock(&b.state().fans.controllers)[&key].worker_exit(&ch, true), Some(Some(FanSet::Duty(40.0))));
    assert_eq!(lock(&b.state().fans.controllers)[&key].worker_exit(&ch, false), Some(Some(FanSet::Duty(100.0))));
}

#[test]
fn what_cant_be_measured_is_refused_and_says_why() {
    let b = Bench::with("refused", |c| {
        c.push(FanChannel::fan("silent", "Silent", 1).with_rpm(false));
        c.push(FanChannel::fan("empty", "Empty", 0));
        c.push(FanChannel::fan("free", "Free", 1));
    });
    for c in ["silent", "empty"] {
        b.rig.set("test:hub", c, fixed(50.0));
    }
    let why = |r: Result<Value, PutError>| match r {
        Err(PutError::Invalid(m) | PutError::NotFound(m)) => m,
        other => panic!("{other:?}"),
    };
    assert!(why(b.start(&["silent"])).contains("doesn't report its speed"));
    assert!(why(b.start(&["empty"])).contains("no fan"));
    assert!(why(b.start(&["front", "free"])).contains("choose a preset, a curve or a fixed speed"));
    assert!(why(b.start(&["nope"])).contains("nope"));
    assert!(why(b.start(&[])).contains("1 to"));
    let all = view_all(b.state());
    let no: Vec<Value> = all["channels"].as_array().unwrap().iter().filter(|c| c["device"] == "test:hub").map(|c| c["no_test"].clone()).collect();
    assert_eq!(no, [json!(null), json!(null), json!(null), json!("no_rpm"), json!("no_fans"), json!("mode")]);
    assert!(measure::view(b.state()).is_null(), "nothing was started");
    // Too warm, no temperature to watch, asleep, one going on.
    b.cpu(81.0);
    tick(b.state());
    assert!(why(b.start(&["front"])).contains("too warm"));
    b.cpu(40.0);
    tick(b.state());
    b.start(&["front"]).unwrap();
    assert!(why(b.start(&["rear"])).contains("already"));
    measure::stop(b.state());
    lock(&b.state().signals).remove_prefix("cpu.");
    tick(b.state());
    // (The graphics card's alone doesn't do.)
    lock(&b.state().signals).set("gpu.temp", 40.0);
    b.rig.set("test:hub", "pump", fixed(60.0));
    tick(b.state());
    assert!(why(b.start(&["pump"])).contains("there is no CPU temperature"));
    let all = view_all(b.state());
    let pump = all["channels"].as_array().unwrap().iter().find(|c| c["channel"] == "pump").unwrap();
    assert_eq!(pump["no_test"], "no_cpu");
    b.cpu(40.0);
    crate::session_events::suspending(b.state());
    tick(b.state());
    assert!(why(b.start(&["front"])).contains("sleep"));
    // An old page doesn't keep another run going.
    assert!(matches!(measure::keep(b.state(), json!({ "id": 1 }).as_object().unwrap()), Err(PutError::NotFound(_))));
}

/// A pump that stands at its floor ends the run at once: nothing is saved, it runs again,
/// and its alarm is what it was.
#[test]
fn a_pump_that_stands_ends_the_run_and_keeps_its_alarm() {
    let b = Bench::new("weak-pump");
    b.weak.store(true, Ordering::SeqCst);
    b.start(&["pump", "front"]).unwrap();
    let mut stood = 0;
    let v = loop {
        let v = b.go(4);
        stood += u32::from(b.now.lock().unwrap()["pump"].1 == 0);
        if v["running"] == false {
            break v;
        }
    };
    assert_eq!((how(&v), v["channels"][1]["state"].clone()), ("stalled", json!("left")), "{v}");
    assert_eq!(stood, 2, "one bad reading would have been asked again");
    assert!(lock(&b.state().config).fan_measured.is_empty());
    tick(b.state());
    assert_eq!(b.now.lock().unwrap()["pump"], (100.0, 2000), "full speed until it turns");
}

/// "Keep the last speed", whichever way Candela lets go of the fan: it isn't left at a
/// speed of the test run's, nor standing.
#[test]
fn a_fan_isnt_left_standing_whichever_way_candela_lets_go() {
    type Way = fn(&Bench);
    let ways: [(&str, Way); 5] = [
        ("quit", |b| drop(b.state().devices.stop_all())),
        ("sleep", |b| b.state().devices.suspend_all(Duration::from_secs(5))),
        ("game", |b| {
            b.state().devices.set_paused(&BTreeSet::from(["test:hub".to_string()]));
            let end = Instant::now() + Duration::from_secs(30);
            while b.state().devices.snapshot()[0].status.state != WorkerState::Paused {
                assert!(Instant::now() < end, "never paused");
                std::thread::sleep(Duration::from_millis(2));
            }
        }),
        ("unmanaged", |b| {
            put(b.state(), "test:hub", "front", json!({ "mode": "unmanaged" }).as_object().unwrap()).unwrap();
            tick(b.state());
        }),
        ("power off", |b| {
            hold_speeds_for_power_off(b.state());
            b.state().devices.stop_all();
        }),
    ];
    let keep = |b: &Bench| {
        put(b.state(), "test:hub", "front", json!({ "on_exit": "keep" }).as_object().unwrap()).unwrap();
        // (Read anew: a reading older than three seconds counts as none, and the fan goes to full speed.)
        b.cpu(40.0);
        tick(b.state());
    };
    for (name, let_go) in ways {
        // Under test, stopped by the run.
        let b = Bench::new(&format!("keep-test-{name}"));
        keep(&b);
        b.start(&["front"]).unwrap();
        b.until_below(22.0);
        assert_eq!(b.now.lock().unwrap()["front"].1, 0);
        let_go(&b);
        let (duty, rpm) = b.now.lock().unwrap()["front"];
        assert!(duty >= 40.0 && rpm > 0, "{name}, under test: {duty} %, {rpm} rpm");
        // Stopped by its curve, as the run showed it can be.
        let b = Bench::new(&format!("keep-zero-{name}"));
        keep(&b);
        b.start(&["front"]).unwrap();
        while b.go(4)["running"] == true {}
        b.warm(40.0, 18.0);
        tick(b.state());
        assert_eq!(b.now.lock().unwrap()["front"], (0.0, 0));
        // (What handing the device back says of it.)
        let says = exits(b.state(), &b.state().devices.snapshot());
        let front = says.iter().find(|e| e.channel == "front").unwrap();
        assert_eq!((front.after, front.duty), ("duty", Some(35.0)), "{}", front.text);
        let_go(&b);
        assert_eq!(b.now.lock().unwrap()["front"], (35.0, 700), "{name}, stopped by its curve");
        // Turning: its last speed.
        let b = Bench::new(&format!("keep-{name}"));
        keep(&b);
        let_go(&b);
        assert_eq!(b.duty("front"), 40.0, "{name}");
    }
}

/// Another fan on the header: its speed doesn't fit the table any more. A hub of another
/// kind in the same place: the table isn't used.
#[test]
fn a_measurement_counts_only_for_what_it_was_made_on() {
    let b = Bench::new("other");
    b.start(&["front"]).unwrap();
    while b.go(4)["running"] == true {}
    lock(&b.state().config).fan_measured.get_mut("test:hub").unwrap().get_mut("front").unwrap().controller = "Another hub".into();
    b.warm(40.0, 18.0);
    tick(b.state());
    assert_eq!(b.duty("front"), 18.0);
    let all = view_all(b.state());
    let front = all["channels"].as_array().unwrap().iter().find(|c| c["channel"] == "front").unwrap();
    assert_eq!((front["measured"]["fits"].clone(), front["measured"]["controller"].clone()), (json!(false), json!("Another hub")));
}
