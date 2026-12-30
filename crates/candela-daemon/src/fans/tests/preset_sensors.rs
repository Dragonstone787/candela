//! A preset on a channel whose own curve follows the coolant: it runs on the processor's
//! temperature, for which the presets are drawn, and the coolant stays saved for the own
//! curve.

use super::*;

/// Performance on a sensor, at once.
fn performance(sensor: &str) -> FanConfig {
    FanConfig {
        mode: FanMode::Preset,
        preset: Some("performance".into()),
        sensor: Some(sensor.into()),
        response_s: Some(0.0),
        ..Default::default()
    }
}

fn temps(rig: &Rig, cpu: f32, coolant: f32) {
    let mut bus = lock(&rig.state.signals);
    bus.set("cpu.temp", cpu);
    bus.set("aio.coolant_temp", coolant);
}

fn channel(rig: &Rig, id: &str) -> Value {
    let all = view_all(&rig.state)["channels"].clone();
    all.as_array().unwrap().iter().find(|c| c["channel"] == id).unwrap().clone()
}

#[test]
fn a_preset_leaves_the_coolant_out_and_runs_on_the_processor() {
    let rig = Rig::new("preset-coolant");
    let (rec, log) = Recorder::new("test:rec");
    rig.adopt(rec);
    temps(&rig, 85.0, 35.0);
    rig.set("test:rec", "fans", performance("aio.coolant_temp"));
    tick(&rig.state);
    // Full speed by 80 °C of the processor, not 52 % at 35 °C of coolant.
    assert_eq!(taken(&log), vec![set("fans", FanSet::Duty(100.0))]);
    assert_eq!(rig.status("test:rec", "fans").temp, Some(85.0));
    let saved = lock(&rig.state.config).fans["test:rec"]["fans"].sensor.clone();
    assert_eq!(saved.as_deref(), Some("aio.coolant_temp"), "kept for the own curve");
    // The page shows what runs, and doesn't offer the coolant for a preset.
    assert_eq!(channel(&rig, "fans")["preset_sensors"], json!(["cpu.temp"]));
    let sensors = view_all(&rig.state)["sensors"].clone();
    let presets_of = |id: &str| sensors.as_array().unwrap().iter().find(|s| s["id"] == id).unwrap()["presets"].clone();
    assert_eq!((presets_of("aio.coolant_temp"), presets_of("cpu.temp")), (json!(false), json!(true)));
    // Too hot coolant still counts.
    temps(&rig, 50.0, 62.0);
    tick(&rig.state);
    assert_eq!(rig.status("test:rec", "fans").state, FanState::Critical);
}

#[test]
fn the_cooling_profile_switch_runs_the_pump_on_the_processor_too() {
    let rig = Rig::new("preset-pump");
    let (rec, log) = Recorder::new("test:rec");
    rig.adopt(rec);
    temps(&rig, 88.0, 40.0);
    let own = FanConfig {
        mode: FanMode::Curve,
        sensor: Some("aio.coolant_temp".into()),
        points: Some(vec![[30.0, 60.0], [45.0, 100.0]]),
        response_s: Some(0.0),
        ..Default::default()
    };
    rig.set("test:rec", "pump", own);
    cooling::apply(&rig.state, "quiet").unwrap();
    // Quiet's pump is at 100 % by 88 °C of the processor (at 40 °C coolant: its floor).
    assert_eq!(taken(&log).last(), Some(&set("pump", FanSet::Duty(100.0))));
    assert_eq!(rig.status("test:rec", "pump").temp, Some(88.0));
}

#[test]
fn a_preset_keeps_the_sensors_chosen_for_it() {
    let rig = Rig::new("preset-chosen");
    let (rec, log) = Recorder::new("test:rec");
    rig.adopt(rec);
    temps(&rig, 40.0, 35.0);
    lock(&rig.state.signals).set("gpu.temp", 80.0);
    // On the graphics card and the processor, the hottest, with a coolant beside them.
    let both = FanConfig {
        sensors: Some(vec!["cpu.temp".into(), "aio.coolant_temp".into()]),
        ..performance("gpu.temp")
    };
    rig.set("test:rec", "fans", both);
    tick(&rig.state);
    assert_eq!(taken(&log), vec![set("fans", FanSet::Duty(100.0))]);
    assert_eq!(channel(&rig, "fans")["preset_sensors"], json!(["gpu.temp", "cpu.temp"]));
}

#[test]
fn a_preset_leaves_out_a_raw_coolant_a_difference_and_a_power() {
    let rig = Rig::new("preset-kinds");
    let (mut rec, log) = Recorder::new("test:rec");
    rec.sensors = vec![
        SensorReading::new("test:rec/water", "Loop", SensorKind::Temperature, "Liquid", 35.0),
        SensorReading::new("test:rec/power", "Loop", SensorKind::Power, "Pump", 5.0),
    ];
    rig.adopt(rec);
    lock(&rig.state.config).calculated_sensors = vec![crate::calculated::CalcSensor {
        id: "delta".into(),
        name: "Delta".into(),
        kind: crate::calculated::CalcKind::Difference,
        inputs: vec!["sensor:test:rec/water".into(), "cpu.temp".into()],
        offset: 0.0,
        window_s: 30.0,
    }];
    temps(&rig, 85.0, 35.0);
    tick(&rig.state);
    let unfit = NotForPresets::new(&rig.state);
    for name in ["sensor:test:rec/water", "sensor:test:rec/power", "sensor:calc/delta", "aio.coolant_temp"] {
        assert!(unfit.has(name), "{name}");
    }
    assert!(!unfit.has("cpu.temp") && !unfit.has("gpu.temp") && !unfit.has("sensor:not/heard/yet"));
    taken(&log);
    rig.set("test:rec", "fans", performance("sensor:test:rec/water"));
    tick(&rig.state);
    assert_eq!(taken(&log), vec![set("fans", FanSet::Duty(100.0))]);
}

/// Without PawnIO or administrator rights Windows gives no processor temperature: a preset
/// keeps running on the coolant there, rather than at its fallback, full speed, for good.
#[test]
fn a_pc_without_a_processor_temperature_keeps_its_preset_on_the_coolant() {
    let rig = Rig::new("preset-no-cpu");
    let (rec, log) = Recorder::new("test:rec");
    rig.adopt(rec);
    lock(&rig.state.signals).set("aio.coolant_temp", 35.0);
    rig.set("test:rec", "fans", performance("aio.coolant_temp"));
    let (t0, wait) = (Instant::now(), Duration::from_secs(4));
    lock(&rig.state.fans.cpu_temp).missing_since = t0.checked_sub(wait);
    tick(&rig.state);
    assert_eq!(rig.status("test:rec", "fans").temp, Some(35.0));
    assert!(!taken(&log).contains(&set("fans", FanSet::Duty(100.0))));
    assert_eq!(channel(&rig, "fans")["preset_sensors"], json!(["aio.coolant_temp"]));
    // It gives one after all: the preset runs on it, and a value lost later is a lost sensor.
    temps(&rig, 85.0, 35.0);
    tick(&rig.state);
    assert_eq!(taken(&log).last(), Some(&set("fans", FanSet::Duty(100.0))));
    assert_eq!(channel(&rig, "fans")["preset_sensors"], json!(["cpu.temp"]));
    let mut cpu = CpuTemp::default();
    cpu.look(t0, true, false);
    cpu.look(t0 + wait * 9, false, false);
    assert!(!cpu.none, "seen once");
    // A game's rule keeps Candela off PawnIO from the start: its CPU temperature is assumed.
    let mut cpu = CpuTemp::default();
    for s in 0..60 {
        cpu.look(t0 + Duration::from_secs(s), false, true);
    }
    assert!(!cpu.none);
    cpu.look(t0 + Duration::from_secs(60), false, false);
    cpu.look(t0 + Duration::from_secs(63), false, false);
    assert!(cpu.none);
}
