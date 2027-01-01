//! Alerts that come with a reading: added once, when it is first there.

use super::*;

const PIN_MAX: &str = "gpu.pin_current_max";
const PINS_IDLE: &str = "gpu.pins_idle";

fn names(rig: &Rig) -> Vec<String> {
    lock(&rig.state.config).alerts.iter().map(|a| format!("{} {}", a.id, a.name)).collect()
}

fn set(rig: &Rig, signal: &str, v: f32) {
    lock(&rig.state.signals).set(signal, v);
}

/// The pins of the card at `card`, pin 1 first, as ASUS's Power Detector+ reads them.
fn pins(rig: &Rig, card: &str, amps: [f64; 6]) {
    let mut sensors = lock(&rig.state.sensors);
    for (i, a) in amps.iter().enumerate() {
        let id = format!("asus_power/{card}/pin{}_current", i + 1);
        let kind = candela_core::SensorKind::Current;
        let r = candela_core::SensorReading::new(id.clone(), "Astral", kind, format!("Pin {} current", i + 1), *a);
        sensors.entries.insert(id, (crate::state::SensorEntry::new(r), 0));
    }
}

#[test]
fn an_alert_comes_with_its_reading_once() {
    let rig = Rig::new("offered", false, default_rules());
    tick(&rig.state);
    assert_eq!(names(&rig).len(), 4, "without the reading, no alert on it");
    set(&rig, PIN_MAX, 7.2);
    set(&rig, PINS_IDLE, 0.0);
    tick(&rig.state);
    assert_eq!(names(&rig)[4..], ["a5 Power pin current high", "a6 Power pin without current"]);
    {
        let cfg = lock(&rig.state.config);
        let pin = &cfg.alerts[4];
        assert_eq!((pin.signal.as_str(), pin.limit, pin.when), (PIN_MAX, 9.2, Condition::Above));
        assert!(cfg.alerts.iter().all(|r| r.enabled && r.notify && r.power == PowerAction::None));
        assert_eq!(check_all(&cfg.alerts, |_| false), Ok(()));
    }
    tick(&rig.state);
    assert_eq!(names(&rig).len(), 6, "once");
    // Deleted, it stays away: also after a restart, from the file.
    lock(&rig.state.config).alerts.retain(|r| r.signal != PIN_MAX);
    rig.state.save_config();
    tick(&rig.state);
    assert_eq!(names(&rig).len(), 5);
    let mut cfg = Config::load(&rig.dir.join("config.json")).unwrap();
    assert_eq!(cfg.alerts.len(), 5);
    cfg.ensure_profiles();
    let again = Rig::new("offered-again", false, Vec::new());
    *lock(&again.state.config) = cfg;
    set(&again, PIN_MAX, 7.2);
    set(&again, PINS_IDLE, 0.0);
    tick(&again.state);
    assert_eq!(names(&again).len(), 5);
}

/// A rule of the user's on the same reading is as good; a full list waits for room.
#[test]
fn an_alert_of_the_users_stays_the_only_one() {
    let mine = AlertRule { signal: PIN_MAX.into(), limit: 8.0, ..hot_rule(PowerAction::None) };
    let rig = Rig::new("offered-mine", false, vec![mine]);
    set(&rig, PIN_MAX, 7.2);
    tick(&rig.state);
    assert_eq!(names(&rig), ["a1 Loop too warm"]);
    // Deleted later: it isn't replaced by Candela's.
    lock(&rig.state.config).alerts.clear();
    tick(&rig.state);
    assert!(names(&rig).is_empty());

    let full = (1..=MAX_ALERTS).map(|n| AlertRule { id: format!("a{n}"), ..hot_rule(PowerAction::None) }).collect();
    let rig = Rig::new("offered-full", false, full);
    set(&rig, PIN_MAX, 7.2);
    tick(&rig.state);
    assert_eq!(names(&rig).len(), MAX_ALERTS);
    lock(&rig.state.config).alerts.pop();
    tick(&rig.state);
    assert_eq!(names(&rig).last().unwrap(), "a32 Power pin current high");
}

#[test]
fn the_pins_alerts_name_the_pin() {
    let rig = Rig::new("offered-pins", false, Vec::new());
    set(&rig, PIN_MAX, 9.0);
    set(&rig, PINS_IDLE, 0.0);
    crate::alerts::offered::look(&rig.state);
    rig.round(0, None);
    assert!(rig.log().is_empty());
    // A second card, whose pins aren't the ones the signals are read from.
    pins(&rig, "pci-2-0-0", [30.0; 6]);
    pins(&rig, "pci-1-0-0", [8.1, 8.3, 8.4, 9.8, 8.2, 8.0]);
    set(&rig, PIN_MAX, 9.8);
    rig.round(1, None);
    assert!(rig.log().is_empty(), "5 s first");
    set(&rig, PIN_MAX, 9.8);
    set(&rig, PINS_IDLE, 0.0);
    rig.round(6, None);
    let texts = || {
        let live = live_view(&rig.state);
        let list = live["active"].as_array().unwrap().clone();
        list.iter().map(|a| a["text"].as_str().unwrap().to_string()).collect::<Vec<_>>()
    };
    assert_eq!(texts(), ["pin 4 of the graphics card's power connector at 9.8 A, above 9.2 A for 5 s. Close the game, shut the PC down and check that the power plug sits fully home."]);
    // Back in its range, and pin 3 without contact.
    pins(&rig, "pci-1-0-0", [8.0, 8.0, 0.0, 8.0, 8.0, 8.0]);
    set(&rig, PIN_MAX, 8.0);
    set(&rig, PINS_IDLE, 1.0);
    rig.round(7, None);
    rig.round(17, None);
    assert_eq!(texts(), ["no current through pin 3 of the graphics card's power connector while the others carry 8 A each. Close the game, shut the PC down and check that the power plug sits fully home."]);
    pins(&rig, "pci-1-0-0", [12.0, 0.0, 0.0, 12.0, 12.0, 12.0]);
    set(&rig, PINS_IDLE, 2.0);
    rig.round(18, None);
    assert_eq!(texts(), ["no current through pins 2 and 3 of the graphics card's power connector while the others carry 12 A each. Close the game, shut the PC down and check that the power plug sits fully home."]);
    set(&rig, PINS_IDLE, 0.0);
    rig.round(19, None);
    let log: Vec<String> = lock(&rig.state.alerts.log).iter().filter(|e| e.what == "ended").map(|e| e.text.clone()).collect();
    assert_eq!(log, ["the busiest pin is back at 8 A", "no pin stands out any more"]);
}

/// A reading in the sensor table, as the monitor keeps it.
fn read(rig: &Rig, id: &str, hardware: &str, label: &str, kind: candela_core::SensorKind, value: f64) {
    let r = candela_core::SensorReading::new(id, hardware, kind, label, value);
    lock(&rig.state.sensors).entries.insert(id.into(), (crate::state::SensorEntry::new(r), 0));
}

#[test]
fn the_drives_alerts_name_the_drive_and_the_volume() {
    use candela_core::SensorKind as K;
    let rig = Rig::new("offered-drives", false, Vec::new());
    let signals = [("disk.temp_load", 60.0), ("disk.fault", 0.0), ("disk.used", 71.0)];
    let set_all = |values: [f32; 3]| signals.iter().zip(values).for_each(|((s, _), v)| set(&rig, s, v));
    set_all(signals.map(|s| s.1));
    crate::alerts::offered::look(&rig.state);
    assert_eq!(names(&rig), ["a1 Drive too hot", "a2 Drive health warning", "a3 Volume nearly full"]);
    let on: Vec<bool> = lock(&rig.state.config).alerts.iter().map(|a| a.enabled).collect();
    assert_eq!(on, [true, true, false], "a full volume only for who wants it");
    lock(&rig.state.config).alerts[2].enabled = true;

    read(&rig, "drive/a-1/temp", "Fast SSD", "Temperature", K::Temperature, 84.0);
    read(&rig, "drive/a-1/temp_limit", "Fast SSD", "Temperature limit", K::Temperature, 82.0);
    read(&rig, "drive/a-1/warning", "Fast SSD", "Health warning", K::Other, 1.0);
    read(&rig, "drive/b-2/temp", "Old disk", "Temperature", K::Temperature, 50.0);
    read(&rig, "drive/b-2/warning", "Old disk", "Health warning", K::Other, 256.0);
    read(&rig, "volume/c/used", "Volumes", "C: used", K::Load, 71.0);
    read(&rig, "volume/d/used", "Volumes", "D: used", K::Load, 95.0);
    read(&rig, "volume/d/free", "Volumes", "D: free", K::Data, 46.5);
    for s in [0, 30, 60] {
        set_all([102.4, 1.0, 95.0]);
        rig.round(s, None);
    }
    let texts = || {
        let live = live_view(&rig.state);
        let list = live["active"].as_array().unwrap().clone();
        list.iter().map(|a| a["text"].as_str().unwrap().to_string()).collect::<Vec<_>>()
    };
    let mut seen = texts();
    seen.sort();
    assert_eq!(seen, [
        "D: is 95 % full, 46.5 GB free",
        "Fast SSD at 84 °C, above its limit of 82 °C for 30 s",
        "Fast SSD: its spare blocks are nearly used up; Old disk: it expects to fail soon. Back up its files now.",
    ]);
    set_all([90.0, 0.0, 88.0]);
    rig.round(61, None);
    let log = lock(&rig.state.alerts.log);
    let mut ended: Vec<&str> = log.iter().filter(|e| e.what == "ended").map(|e| e.text.as_str()).collect();
    ended.sort_unstable();
    assert_eq!(ended, ["every drive is below its limit again", "no drive reports a warning any more", "the fullest volume is at 88 %"]);
}

#[test]
fn a_drive_without_a_limit_of_its_own_and_a_rule_on_less() {
    use candela_core::SensorKind as K;
    let rig = Rig::new("offered-heat", false, Vec::new());
    read(&rig, "hwmon/drivetemp-scsi-0-0-0-0/temp1", "Old disk", "Temperature 1", K::Temperature, 66.0);
    let text = |limit: f64| {
        let rule = AlertRule { signal: "disk.temp_load".into(), limit, for_s: 0.0, ..hot_rule(PowerAction::None) };
        crate::alerts::offered::started_text(&rig.state, Lang::En, &rule, 101.5)
    };
    assert_eq!(text(100.0).as_deref(), Some("Old disk at 66 °C, above 65 °C"));
    assert_eq!(text(90.0).as_deref(), Some("Old disk at 66 °C, above 90 % of its limit of 65 °C"));
}

#[test]
fn a_low_battery_tells_whose_it_is() {
    let rig = Rig::new("offered-battery", false, Vec::new());
    set(&rig, crate::batteries::LOWEST, 40.0);
    crate::alerts::offered::look(&rig.state);
    assert_eq!(names(&rig), ["a1 Low battery"]);
    let rule = lock(&rig.state.config).alerts[0].clone();
    assert_eq!((rule.when, rule.limit, rule.power), (Condition::Below, 15.0, PowerAction::None));
    for s in [0, 30, 60] {
        set(&rig, crate::batteries::LOWEST, 12.0);
        rig.round(s, None);
    }
    // (Which device it is comes from the fan tick: `fans/tests.rs`.)
    assert_eq!(live_view(&rig.state)["active"][0]["text"], "a battery at 12 %");
    set(&rig, crate::batteries::LOWEST, 100.0);
    rig.round(61, None);
    let log = lock(&rig.state.alerts.log);
    assert_eq!(log.back().unwrap().text, "no battery in use is low any more");
}

/// "A device warns of danger" comes once, the first time one does, and a deleted one
/// stays away.
#[test]
fn the_danger_alert_comes_when_a_device_first_warns() {
    let rig = Rig::new("offered-danger", false, default_rules());
    let mut cfg = lock(&rig.state.config).clone();
    assert!(!crate::alerts::offered::offer_danger(&mut cfg, false));
    assert!(crate::alerts::offered::offer_danger(&mut cfg, true));
    let danger = cfg.alerts.last().unwrap().clone();
    assert_eq!((danger.id.as_str(), danger.name.as_str(), danger.when), ("a5", "A device warns of danger", Condition::Danger));
    assert!(danger.enabled && danger.notify && danger.power == PowerAction::None);
    assert!(!crate::alerts::offered::offer_danger(&mut cfg, true), "once");
    cfg.alerts.pop();
    assert!(!crate::alerts::offered::offer_danger(&mut cfg, true), "deleted, it stays away");
    assert_eq!(cfg.alerts.len(), 4);
}

#[test]
fn the_list_of_alerts_says_what_their_readings_are_as_a_person_would() {
    use candela_core::SensorKind as K;
    let rig = Rig::new("offered-values", false, Vec::new());
    read(&rig, "drive/a-1/temp", "Fast SSD", "Temperature", K::Temperature, 47.0);
    read(&rig, "drive/a-1/temp_limit", "Fast SSD", "Temperature limit", K::Temperature, 70.0);
    read(&rig, "drive/b-2/temp", "Cool disk", "Temperature", K::Temperature, 30.0);
    read(&rig, "volume/d/used", "Volumes", "D: used", K::Load, 95.0);
    pins(&rig, "0", [6.1, 6.0, 5.9, 6.2, 6.0, 6.1]);
    let said = |signal: &str, value: f64| {
        let rule = AlertRule { signal: signal.into(), ..hot_rule(PowerAction::None) };
        crate::alerts::offered::value_text(&rig.state, Lang::En, &rule, Some(value))
    };
    assert_eq!(said(DRIVE_HEAT_SIGNAL, 67.1).as_deref(), Some("Fast SSD, 47 °C of 70 °C"));
    assert_eq!(said("disk.fault", 0.0).as_deref(), Some("All drives fine"));
    assert_eq!(said(PINS_IDLE, 0.0).as_deref(), Some("All 6 pins carry current"));
    assert_eq!(said(PIN_MAX, 6.2).as_deref(), Some("pin 4, 6.2 A"));
    assert_eq!(said("disk.used", 95.0).as_deref(), Some("D:, 95 %"));
    assert_eq!(said("cpu.temp", 50.0), None, "a plain reading stays a number");
}

const DRIVE_HEAT_SIGNAL: &str = "disk.temp_load";
