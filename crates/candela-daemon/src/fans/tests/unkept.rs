//! Fan settings that came with a file, until they are kept here (`super::super::unkept`).

use super::*;
use crate::fans::unkept::{any, careful, keep, mark};

/// `cfg` as a file brought it.
fn unkept(cfg: FanConfig) -> FanConfig {
    FanConfig { unkept: true, ..cfg }
}

fn config(v: Value) -> Config {
    serde_json::from_value(v).unwrap()
}

fn marked(c: &Config) -> Vec<String> {
    c.fans
        .iter()
        .flat_map(|(d, m)| m.iter().filter(|(_, f)| f.unkept).map(move |(c, _)| format!("{d}/{c}")))
        .collect()
}

#[test]
fn settings_nobody_kept_here_never_run_slower_than_balanced() {
    let rig = Rig::new("unkept");
    let (rec, log) = Recorder::new("test:rec");
    rig.adopt(rec);
    // Quiet in the PC they are from, where 0 % was right for a lost sensor and at the end.
    let quiet = |duty| FanConfig { fallback_duty: Some(duty), on_exit: Some(OnExit::Duty), exit_duty: Some(duty), ..fixed(duty) };
    rig.set("test:rec", "fans", unkept(quiet(10.0)));
    rig.set("test:rec", "pump", unkept(quiet(50.0)));
    // No processor temperature: full speed.
    tick(&rig.state);
    waited(&rig.state);
    tick(&rig.state);
    assert_eq!(taken(&log), [set("pump", FanSet::Duty(100.0)), set("fans", FanSet::Duty(100.0))]);
    assert_eq!(rig.status("test:rec", "fans").state, FanState::Fallback);
    // As Balanced at 75 °C: 70 % for a fan, 80 % for a pump (there within its 2 s).
    lock(&rig.state.signals).set("cpu.temp", 75.0);
    for _ in 0..40 {
        tick(&rig.state);
        std::thread::sleep(Duration::from_millis(60));
    }
    let last = taken(&log);
    assert_eq!(last[last.len() - 2..], [set("pump", FanSet::Duty(80.0)), set("fans", FanSet::Duty(70.0))]);
    let st = rig.status("test:rec", "fans");
    assert_eq!((st.state, st.curves), (FanState::Ok, Vec::new()), "the curve that isn't the settings' isn't shown");
    // Kept: the settings count in full, at once here.
    let kept = keep(&rig.state).unwrap();
    assert_eq!((&kept["channels"], &kept["safety"]), (&json!(2), &json!(false)));
    assert_eq!(taken(&log), [set("pump", FanSet::Duty(50.0)), set("fans", FanSet::Duty(10.0))]);
    assert!(!any(&lock(&rig.state.config)));
    assert_eq!(keep(&rig.state).unwrap()["channels"], 0);
}

#[test]
fn settings_nobody_kept_here_are_left_at_the_default_exit() {
    let rig = Rig::new("unkept-exit");
    let (rec, log) = Recorder::new("test:rec");
    rig.adopt(rec);
    lock(&rig.state.signals).set("cpu.temp", 40.0);
    let stands = |cfg| unkept(FanConfig { on_exit: Some(OnExit::Duty), exit_duty: Some(0.0), ..cfg });
    // (Its board runs the fan now, but the exit speed would still have come.)
    rig.set("test:rec", "fans", stands(FanConfig { mode: FanMode::Hardware, ..Default::default() }));
    rig.set("test:rec", "pump", unkept(FanConfig { on_exit: Some(OnExit::Keep), ..fixed(90.0) }));
    tick(&rig.state);
    assert_eq!(taken(&log), [set("pump", FanSet::Duty(90.0)), set("fans", FanSet::Hardware)], "faster stays faster");
    let snaps = rig.state.devices.snapshot();
    let left: Vec<(String, &str, Option<f64>)> = exits(&rig.state, &snaps).into_iter().map(|e| (e.channel, e.after, e.duty)).collect();
    assert_eq!(left, [("pump".to_string(), "duty", Some(100.0)), ("fans".to_string(), "hardware", None)]);
    rig.state.devices.stop_all();
    let mut last = taken(&log);
    last.sort_by(|a, b| b.0.cmp(&a.0));
    assert_eq!(last, [set("pump", FanSet::Duty(100.0)), set("pump", FanSet::Release), set("fans", FanSet::Hardware), set("fans", FanSet::Release)]);
}

#[test]
fn a_graphics_cards_fan_stays_with_the_card_until_kept() {
    let ch = FanChannel::fan("fan0", "Fan 1", 1);
    let saved = unkept(fixed(30.0));
    for (id, mode) in [("nvml:GPU-1", FanMode::Unmanaged), ("test:hub", FanMode::Curve)] {
        assert_eq!(curves::in_force(&saved, id, &ch, &[], &|_| false).cfg.mode, mode, "{id}");
    }
    let mut run = curves::resolve(&FanConfig::default(), &ch, &[]);
    careful(&mut run, "test:hub", &ch);
    assert!(run.cfg.mode == FanMode::Unmanaged && run.lines.is_empty(), "left alone stays left alone");
}

#[test]
fn a_file_cant_weaken_the_critical_levels_until_kept() {
    let rig = Rig::new("unkept-safety");
    let (rec, log) = Recorder::new("test:rec");
    rig.adopt(rec);
    rig.set("test:rec", "fans", fixed(30.0));
    lock(&rig.state.config).fan_safety = FanSafety { enabled: false, cpu_critical: 120.0, unkept: true, ..Default::default() };
    lock(&rig.state.signals).set("cpu.temp", 96.0);
    tick(&rig.state);
    assert_eq!(taken(&log), [set("fans", FanSet::Duty(100.0))]);
    assert_eq!(rig.status("test:rec", "fans").state, FanState::Critical);
    assert_eq!(keep(&rig.state).unwrap()["safety"], true);
    assert_eq!(taken(&log), [set("fans", FanSet::Duty(30.0))], "the user's word");

    // Level by level the more careful one, and marked only where that differs from the file.
    let file = |v: Value| {
        let mut new = config(json!({ "fan_safety": v }));
        mark(&mut new, &[&Config::default()]);
        new.fan_safety
    };
    let s = file(json!({ "cpu_critical": 85, "gpu_critical": 110, "hysteresis": 1, "game_cpu_temp": 50 }));
    assert!(s.unkept);
    let f = s.in_force();
    assert_eq!((f.cpu_critical, f.gpu_critical, f.hysteresis, f.game_cpu_temp), (85.0, 90.0, 5.0, 80.0));
    assert!(!file(json!({ "cpu_critical": 85, "hysteresis": 8 })).unkept, "only more careful");
    assert!(!file(json!({ "unkept": true })).unkept, "the file's mark says nothing");
    // As this PC has them already, or had not kept them either.
    for (unkept, expected) in [(false, false), (true, true)] {
        let here = config(json!({ "fan_safety": { "enabled": false, "unkept": unkept } }));
        let mut new = config(json!({ "fan_safety": { "enabled": false } }));
        mark(&mut new, &[&here]);
        assert_eq!(new.fan_safety.unkept, expected);
    }
}

#[test]
fn what_this_pc_has_already_isnt_marked() {
    let base = json!({
        "fans": {
            "test:hub": {
                "port1": { "mode": "curve", "curve": "c1", "label": "Front" },
                "port2": { "mode": "preset", "preset": "quiet" },
                "port3": { "label": "Not used" },
                "port4": { "mode": "curve", "sensor": "sensor:calc/water", "points": [[5, 30], [15, 100]] },
            },
        },
        "fan_curves": [{ "id": "c1", "name": "Case", "sensors": ["cpu.temp"], "points": [[40, 30], [80, 100]] }],
        "calculated_sensors": [{ "id": "water", "name": "Water minus room", "kind": "difference", "inputs": ["aio.coolant_temp", "sensor:room"] }],
        "profile_settings": { "Night": { "fans": { "test:hub": { "port2": { "mode": "fixed", "duty": 40 } } } } },
    });
    let here = config(base.clone());
    let with = |pointer: &str, v: Value| {
        let mut file = base.clone();
        *file.pointer_mut(pointer).unwrap_or_else(|| panic!("{pointer}")) = v;
        let mut new = config(file);
        mark(&mut new, &[&here]);
        marked(&new)
    };
    let none: [&str; 0] = [];
    assert_eq!(with("/fans/test:hub/port2/preset", json!("quiet")), none, "nothing changed");
    assert_eq!(with("/fans/test:hub/port1/label", json!("Top")), none, "only a name");
    assert_eq!(with("/fans/test:hub/port2/preset", json!("balanced")), ["test:hub/port2"]);
    assert_eq!(with("/fans/test:hub/port3", json!({ "exit_duty": 0 })), ["test:hub/port3"], "for when it is given a mode");
    // What it follows counts, not what that is called.
    assert_eq!(with("/fan_curves/0/name", json!("Quiet")), none);
    assert_eq!(with("/fan_curves/0/points", json!([[70, 20], [90, 60]])), ["test:hub/port1"]);
    assert_eq!(with("/fan_curves", json!([])), ["test:hub/port1"]);
    assert_eq!(with("/calculated_sensors/0/name", json!("Water")), none);
    assert_eq!(with("/calculated_sensors/0/inputs/1", json!("cpu.temp")), ["test:hub/port4"]);
    // What a profile sets counts for the channel, whichever profile it is.
    assert_eq!(with("/profile_settings", json!({ "Day": { "fans": { "test:hub": { "port2": { "mode": "fixed", "duty": 40 } } } } })), none);
    let of_night = |duty: i64| json!({ "test:hub": { "port2": { "mode": "fixed", "duty": duty } }, "test:new": { "fan": { "mode": "fixed", "duty": 20 } } });
    assert_eq!(with("/profile_settings/Night/fans", of_night(40)), ["test:new/fan"], "a channel without settings of its own");
    assert_eq!(with("/profile_settings/Night/fans", of_night(20)), ["test:hub/port2", "test:new/fan"]);

    // Unkept here stays unkept, whatever the file says; a second PC of the user's that did
    // keep them says it.
    let mut before = here.clone();
    before.fans.get_mut("test:hub").unwrap().get_mut("port2").unwrap().unkept = true;
    let mut new = here.clone();
    mark(&mut new, &[&before]);
    assert_eq!(marked(&new), ["test:hub/port2"]);
    mark(&mut new, &[&before, &here]);
    assert_eq!(marked(&new), none, "a backup from when it was kept");
}

#[test]
fn a_header_named_a_pump_here_keeps_its_name() {
    let here = config(json!({ "fans": { "board": { "header2": { "label": "Pumpe" }, "header3": { "label": "Pump" } } } }));
    let mut new = config(json!({ "fans": { "board": { "header2": { "label": "Rear", "mode": "fixed", "duty": 20 } } } }));
    mark(&mut new, &[&here]);
    let label = |ch: &str| new.fans["board"][ch].label.as_deref();
    assert_eq!((label("header2"), label("header3")), (Some("Pumpe"), Some("Pump")));
    assert_eq!(marked(&new), ["board/header2"]);
    let mut own = config(json!({ "fans": { "board": { "header2": { "label": "Pompe de Rear" } } } }));
    mark(&mut own, &[&here]);
    assert_eq!(own.fans["board"]["header2"].label.as_deref(), Some("Pompe de Rear"), "another name for a pump");
}

/// A header this PC says has a pump ("Connected here") stays one, whatever a file says
/// of it.
#[test]
fn a_header_connected_to_a_pump_here_stays_one() {
    let here = config(json!({ "fans": { "board": { "header2": { "label": "AIO", "connected": "pump" } } } }));
    let mut new = config(json!({ "fans": { "board": { "header2": { "label": "Rear", "connected": "fan", "mode": "fixed", "duty": 20 } } } }));
    mark(&mut new, &[&here]);
    assert!(new.fans["board"]["header2"].says_pump());
    // A name that says pump here, and "Fan" in the file.
    let here = config(json!({ "fans": { "board": { "header2": { "label": "Pump" } } } }));
    let mut new = config(json!({ "fans": { "board": { "header2": { "connected": "fan" } } } }));
    mark(&mut new, &[&here]);
    assert!(new.fans["board"]["header2"].says_pump());
}
