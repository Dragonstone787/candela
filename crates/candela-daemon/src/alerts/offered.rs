//! Alerts that come with a reading: only some PCs have it (ASUS's Power Detector+, a
//! drive that tells its health, a wireless mouse), so its alert isn't among the default
//! rules, where it would watch nothing on every other PC. It is added when the reading is first there, once: which ones were is
//! kept in the configuration (`alerts_offered`), so one the user deleted stays away,
//! and an install from before gets it like a new one. Notifications only.
//!
//! "A device warns of danger" comes the same way, the first time a device does.
//!
//! What such an alert says when it comes on and ends is here too: its signal is one
//! number, and the alert should name the pin, the drive, the volume or the device.

use super::{AlertRule, Condition, MAX_AGE, MAX_ALERTS, beyond_text, default_rule, next_id, words};
use crate::batteries::LOWEST;
use crate::language::{Lang, Text};
use crate::state::{AppState, lock};
use candela_core::SensorReading;
use candela_sensors::{DriveTemp, drive_temps, drive_warnings};
use candela_smbus::asus_power::{PIN_IDLE_A, PIN_WARN_A};

/// ASUS Power Detector+ (`docs/research/asus-astral-power-detector.md` §5).
pub(super) const PIN_MAX: &str = "gpu.pin_current_max";
pub(super) const PINS_IDLE: &str = "gpu.pins_idle";
pub(super) const DRIVE_HEAT: &str = "disk.temp_load";
pub(super) const DRIVE_FAULT: &str = "disk.fault";
pub(super) const VOLUME_USED: &str = "disk.used";

struct Offer {
    /// Its name in `alerts_offered`: never changed.
    key: &'static str,
    signal: &'static str,
    /// The rule on `signal` for the id given.
    rule: fn(&str) -> AlertRule,
}

const OFFERS: &[Offer] = &[
    Offer {
        key: "gpu_pin_current",
        signal: PIN_MAX,
        // ASUS's own warning level; a pin is rated for 9.5 A.
        rule: |id| above(id, &words::PIN_CURRENT, PIN_WARN_A, 0.5, 5.0),
    },
    Offer {
        key: "gpu_pin_idle",
        signal: PINS_IDLE,
        rule: |id| above(id, &words::PIN_IDLE, 0.5, 0.5, 10.0),
    },
    Offer {
        key: "disk_temp",
        signal: DRIVE_HEAT,
        // Percent of each drive's own limit.
        rule: |id| above(id, &words::DRIVE_TEMP, 100.0, 3.0, 30.0),
    },
    Offer {
        key: "disk_fault",
        signal: DRIVE_FAULT,
        rule: |id| above(id, &words::DRIVE_HEALTH, 0.5, 0.5, 0.0),
    },
    Offer {
        key: "disk_used",
        signal: VOLUME_USED,
        // Off: many a volume is meant to be full.
        rule: |id| AlertRule { enabled: false, ..above(id, &words::VOLUME_NEARLY_FULL, 90.0, 1.0, 60.0) },
    },
    Offer {
        key: "battery_low",
        signal: LOWEST,
        // Some devices tell their level in steps: 20, 10, 5 %.
        rule: |id| AlertRule { when: Condition::Below, ..above(id, &words::LOW_BATTERY, 15.0, 5.0, 60.0) },
    },
];

/// A rule that notifies while its signal (set by [`look`]) is above `limit`, unless it is
/// changed.
fn above(id: &str, name: &Text, limit: f64, hysteresis: f64, for_s: f64) -> AlertRule {
    AlertRule { limit, hysteresis, ..default_rule(id, name, Condition::Above, for_s) }
}

/// Its name in `alerts_offered`.
const DANGER_KEY: &str = "device_danger";

/// A device warns of danger, at once.
fn danger(id: &str) -> AlertRule {
    default_rule(id, &words::DANGER, Condition::Danger, 0.0)
}

/// The offered alerts' names, as they are saved.
#[cfg(test)]
pub(super) fn names() -> Vec<String> {
    OFFERS.iter().map(|o| (o.rule)("a1").name).chain([danger("a1").name]).collect()
}

/// Adds "A device warns of danger" when `warns` (a device does now) and it was never
/// added. Whether the configuration changed.
pub(super) fn offer_danger(cfg: &mut crate::config::Config, warns: bool) -> bool {
    if !warns || cfg.alerts_offered.contains(DANGER_KEY) {
        return false;
    }
    if !cfg.alerts.iter().any(|r| r.when == Condition::Danger) {
        if cfg.alerts.len() >= MAX_ALERTS {
            return false;
        }
        let rule = danger(&next_id(&cfg.alerts));
        tracing::info!("alert {:?} added: a device warns of danger", rule.name);
        cfg.alerts.push(rule);
    }
    cfg.alerts_offered.insert(DANGER_KEY.into());
    true
}

/// Adds the alerts whose reading is there for the first time. A rule of the user's
/// on the same signal is as good; with the list full, there is another look later.
pub(super) fn look(state: &AppState) {
    if !lock(&state.config).alerts_offered.contains(DANGER_KEY) {
        let warns = state.devices.snapshot().iter().any(|s| !s.status.warning_weight.is_hint() && s.status.warning.is_some());
        if offer_danger(&mut lock(&state.config), warns) {
            state.save_config();
        }
    }
    let mut new: Vec<&Offer> = {
        let cfg = lock(&state.config);
        OFFERS.iter().filter(|o| !cfg.alerts_offered.contains(o.key)).collect()
    };
    if new.is_empty() {
        return;
    }
    {
        let bus = lock(&state.signals);
        new.retain(|o| bus.get_fresh(o.signal, MAX_AGE).is_some());
    }
    let mut changed = false;
    for o in new {
        let mut cfg = lock(&state.config);
        let rule = AlertRule { signal: o.signal.into(), ..(o.rule)(&next_id(&cfg.alerts)) };
        if !cfg.alerts.iter().any(|r| r.when == rule.when && r.signal == o.signal) {
            if cfg.alerts.len() >= MAX_ALERTS {
                continue;
            }
            tracing::info!("alert {:?} added: this PC has its reading ({:?})", rule.name, o.signal);
            cfg.alerts.push(rule);
        }
        cfg.alerts_offered.insert(o.key.into());
        changed = true;
    }
    if changed {
        state.save_config();
    }
}

/// The current of each 12V pin of the graphics card whose readings count (as
/// `aliases.rs` chooses it: the first), pin 1 first.
fn pins(state: &AppState) -> Vec<(u32, f64)> {
    let sensors = lock(&state.sensors);
    let pins = sensors.entries.iter().filter_map(|(id, (e, _))| {
        let (card, what) = id.strip_prefix("asus_power/")?.split_once('/')?;
        let n = what.strip_prefix("pin")?.strip_suffix("_current")?.parse::<u32>().ok()?;
        Some((card, n, e.reading.value))
    });
    let mut pins: Vec<(&str, u32, f64)> = pins.collect();
    pins.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
    let first = pins.first().map(|p| p.0);
    pins.iter().filter(|p| Some(p.0) == first).map(|p| (p.1, p.2)).collect()
}

/// "pin 3 of the graphics card's power connector", "pins 3 and 5 of …".
fn pins_text(lang: Lang, pins: &[u32]) -> String {
    let names: Vec<String> = pins.iter().map(u32::to_string).collect();
    let pins = match names.as_slice() {
        [] => lang.of_text(&words::A_PIN).into(),
        [one] => lang.say(&words::ONE_PIN, &[("pin", one)]),
        [rest @ .., last] => lang.say(&words::PINS, &[("pins", &rest.join(", ")), ("last", last)]),
    };
    lang.say(&words::PIN_OF, &[("pins", &pins)])
}

/// The readings of the drives and volumes.
fn drives(state: &AppState) -> Vec<SensorReading> {
    let ours = |id: &str| ["drive/", "volume/", "hwmon/nvme", "hwmon/drivetemp"].iter().any(|p| id.starts_with(p));
    let sensors = lock(&state.sensors);
    let found = sensors.entries.iter().filter(|(id, _)| ours(id));
    let mut found: Vec<SensorReading> = found.map(|(_, (e, _))| e.reading.clone()).collect();
    found.sort_by(|a, b| a.id.cmp(&b.id));
    found
}

/// "Samsung SSD 990 PRO 2TB at 84 °C, above its limit of 82 °C for 30 s".
fn hot_drive_text(lang: Lang, rule: &AlertRule, readings: &[SensorReading]) -> Option<String> {
    let heat = |d: &DriveTemp| d.reading.value / d.limit;
    let d = drive_temps(readings).into_iter().max_by(|a, b| heat(a).total_cmp(&heat(b)))?;
    let limit = lang.value(d.limit, "°C");
    let percent = lang.value(rule.limit, "%");
    let limit = match (rule.limit == 100.0, d.own) {
        (true, true) => lang.say(&words::OWN_LIMIT, &[("limit", &limit)]),
        (true, false) => limit,
        (false, _) => lang.say(&words::PART_OF_LIMIT, &[("percent", &percent), ("limit", &limit)]),
    };
    Some(beyond_text(lang, rule, &d.reading.hardware, &lang.value(d.reading.value, "°C"), &limit))
}

fn on_battery(rule: &AlertRule) -> bool {
    rule.when == Condition::Below && rule.signal == LOWEST
}

/// What the alert of `rule` on one of these signals saw: `value`. None for another.
pub(super) fn started_text(state: &AppState, lang: Lang, rule: &AlertRule, value: f64) -> Option<String> {
    if on_battery(rule) {
        let at = |name: &str, v: f64| lang.say(&words::BATTERY_AT, &[("name", name), ("value", &lang.value(v, "%"))]);
        let low = state.fans.low_batteries(rule.limit);
        let said: Vec<String> = low.iter().map(|l| at(&l.name, l.percent)).collect();
        return Some(if said.is_empty() { at(lang.of_text(&words::A_BATTERY), value) } else { said.join(", ") });
    }
    if rule.when != Condition::Above {
        return None;
    }
    match rule.signal.as_str() {
        PIN_MAX => {
            // `value` is what started it; the pins are read again each second.
            let busiest = pins(state).into_iter().max_by(|a, b| a.1.total_cmp(&b.1));
            let pin: Vec<u32> = busiest.iter().map(|p| p.0).collect();
            let amps = busiest.map(|p| p.1).filter(|a| *a > rule.limit).unwrap_or(value);
            let (amps, limit) = (lang.value(amps, "A"), lang.value(rule.limit, "A"));
            Some(beyond_text(lang, rule, &pins_text(lang, &pin), &amps, &limit))
        }
        PINS_IDLE => {
            let (idle, busy): (Vec<_>, Vec<_>) = pins(state).into_iter().partition(|p| p.1 < PIN_IDLE_A);
            let idle: Vec<u32> = idle.iter().map(|p| p.0).collect();
            let average = busy.iter().map(|p| p.1).sum::<f64>() / busy.len().max(1) as f64;
            let text = if busy.is_empty() { words::NO_CURRENT_MUCH } else { words::NO_CURRENT };
            Some(lang.say(&text, &[("pins", &pins_text(lang, &idle)), ("value", &lang.value(average, "A"))]))
        }
        DRIVE_HEAT => {
            let unknown = if rule.for_s > 0.0 { words::DRIVE_HOT_FOR } else { words::DRIVE_HOT };
            let unknown = || lang.say(&unknown, &[("time", &words::seconds(lang, rule.for_s))]);
            Some(hot_drive_text(lang, rule, &drives(state)).unwrap_or_else(unknown))
        }
        DRIVE_FAULT => {
            let warns = |r: &SensorReading| {
                let what = if r.id.ends_with("/warning") { drive_warnings(r.value) } else { Vec::new() };
                let what: Vec<String> = what.into_iter().map(|w| words::reason(lang, w)).collect();
                let named = |what: &str| lang.say(&words::NAMED, &[("name", &r.hardware), ("text", what)]);
                (!what.is_empty()).then(|| named(&what.join(", ")))
            };
            let texts: Vec<String> = drives(state).iter().filter_map(warns).collect();
            Some(if texts.is_empty() { lang.of_text(&words::BAD_HEALTH).into() } else { texts.join("; ") })
        }
        VOLUME_USED => {
            let all = drives(state);
            let of = |what: &str| all.iter().filter(|r| r.id.starts_with("volume/") && r.id.ends_with(what)).collect::<Vec<_>>();
            let Some(full) = of("/used").into_iter().max_by(|a, b| a.value.total_cmp(&b.value)) else {
                let volume = lang.of_text(&words::A_VOLUME);
                return Some(lang.say(&words::VOLUME_FULL, &[("volume", volume), ("value", &lang.value(value, "%"))]));
            };
            let free_id = full.id.replace("/used", "/free");
            let free = of("/free").into_iter().find(|r| r.id == free_id);
            let left = free.map_or_else(String::new, |r| lang.value(r.value, &r.unit));
            let text = if free.is_some() { words::VOLUME_FULL_FREE } else { words::VOLUME_FULL };
            let volume = full.label.trim_end_matches(" used");
            Some(lang.say(&text, &[("volume", volume), ("value", &lang.value(full.value, "%")), ("free", &left)]))
        }
        _ => None,
    }
}

/// What the signal of `rule` says now, as a person would, for the list of alerts:
/// "Samsung SSD 990 PRO 2TB, 47 °C of 70 °C", "All drives fine", "Mouse, 58 %". None
/// for another signal, or without a value.
pub(super) fn value_text(state: &AppState, lang: Lang, rule: &AlertRule, value: Option<f64>) -> Option<String> {
    let value = value?;
    let named = |name: &str, v: &str| lang.say(&words::NAMED_VALUE, &[("name", name), ("value", v)]);
    if rule.signal == LOWEST {
        let low = state.fans.low_batteries(f64::INFINITY);
        return low.first().map(|l| named(&l.name, &lang.value(l.percent, "%")));
    }
    match rule.signal.as_str() {
        PIN_MAX => {
            let busiest = pins(state).into_iter().max_by(|a, b| a.1.total_cmp(&b.1))?;
            Some(named(&lang.say(&words::ONE_PIN, &[("pin", &busiest.0.to_string())]), &lang.value(busiest.1, "A")))
        }
        PINS_IDLE if value < 1.0 => {
            let n = pins(state).len();
            (n > 0).then(|| lang.say(&words::ALL_PINS_CARRY, &[("n", &n.to_string())]))
        }
        DRIVE_HEAT => {
            let heat = |d: &DriveTemp| d.reading.value / d.limit;
            let readings = drives(state);
            let d = drive_temps(&readings).into_iter().max_by(|a, b| heat(a).total_cmp(&heat(b)))?;
            let (v, limit) = (lang.value(d.reading.value, "°C"), lang.value(d.limit, "°C"));
            Some(lang.say(&words::VALUE_OF_LIMIT, &[("name", &d.reading.hardware), ("value", &v), ("limit", &limit)]))
        }
        DRIVE_FAULT if value < 1.0 => Some(lang.of_text(&words::ALL_DRIVES_FINE).into()),
        PINS_IDLE | DRIVE_FAULT => started_text(state, lang, &AlertRule { when: Condition::Above, ..rule.clone() }, value),
        VOLUME_USED => {
            let all = drives(state);
            let full = all
                .iter()
                .filter(|r| r.id.starts_with("volume/") && r.id.ends_with("/used"))
                .max_by(|a, b| a.value.total_cmp(&b.value))?;
            Some(named(full.label.trim_end_matches(" used"), &lang.value(full.value, "%")))
        }
        _ => None,
    }
}

/// How the alert of `rule` ended, its signal back at `last`. None for another signal.
pub(super) fn ended_text(lang: Lang, rule: &AlertRule, last: Option<f64>) -> Option<String> {
    if on_battery(rule) {
        // Charging, or turned off.
        return Some(lang.of_text(&words::BATTERIES_WELL).into());
    }
    if rule.when != Condition::Above {
        return None;
    }
    match rule.signal.as_str() {
        PIN_MAX => last.map(|v| lang.say(&words::PIN_BACK, &[("value", &lang.value(v, "A"))])),
        PINS_IDLE => Some(lang.of_text(&words::PINS_EVEN).into()),
        DRIVE_HEAT => Some(lang.of_text(&words::DRIVES_COOL).into()),
        DRIVE_FAULT => Some(lang.of_text(&words::DRIVES_WELL).into()),
        VOLUME_USED => last.map(|v| lang.say(&words::FULLEST, &[("value", &lang.value(v, "%"))])),
        _ => None,
    }
}
