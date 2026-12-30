//! Sensor ids of NVIDIA cards used to carry NVML's number for the card
//! (`nvml/gpu0/temp`), and NVML may number the cards differently after a reboot.
//! They now carry the card's PCI location (`nvml/pci-1-0-0/temp`). At start, ids
//! saved the old way (fan curves, dashboards, the on-screen display, profiles) are
//! moved to the card that has that number now. NVML numbers the cards in PCI
//! order, so that is the card they were chosen for.

use crate::config::Config;
use serde_json::Value;

/// Moves `nvml/gpu<n>/` ids in `config` to the card's key. NVML is loaded only when
/// there are any; without NVML they stay as they are, to be moved at a later
/// start. Returns how many strings changed.
pub fn migrate(config: &mut Config) -> usize {
    if !config.sensors.nvml {
        return 0;
    }
    let Ok(value) = serde_json::to_value(&*config) else {
        return 0;
    };
    if !has_old_ids(&value) {
        return 0;
    }
    let Some(keys) = candela_sensors::nvml_card_keys() else {
        tracing::info!(
            "sensor ids of NVIDIA cards from an earlier version are kept until NVML can be read"
        );
        return 0;
    };
    migrate_with(config, &keys)
}

/// [`migrate`] with the cards' keys in NVML's order.
fn migrate_with(config: &mut Config, keys: &[String]) -> usize {
    let Ok(mut value) = serde_json::to_value(&*config) else {
        return 0;
    };
    let changed = rewrite_all(&mut value, keys);
    if changed == 0 {
        return 0;
    }
    match serde_json::from_value::<Config>(value) {
        Ok(migrated) => {
            *config = migrated;
            tracing::info!("moved {changed} NVIDIA sensor ids to the cards' PCI locations");
            changed
        }
        Err(e) => {
            tracing::warn!("NVIDIA sensor ids from an earlier version were left as they are: {e}");
            0
        }
    }
}

fn has_old_ids(v: &Value) -> bool {
    match v {
        Value::String(s) => old_index(s).is_some(),
        Value::Array(a) => a.iter().any(has_old_ids),
        Value::Object(o) => o
            .iter()
            .any(|(k, v)| old_index(k).is_some() || has_old_ids(v)),
        _ => false,
    }
}

/// The first `nvml/gpu<n>/` in `s`, as its number.
fn old_index(s: &str) -> Option<usize> {
    let mut rest = s;
    while let Some(at) = rest.find("nvml/gpu") {
        let after = &rest[at + "nvml/gpu".len()..];
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 && after[digits..].starts_with('/') {
            return after[..digits].parse().ok();
        }
        rest = after;
    }
    None
}

/// Every string and object key in `v` rewritten; returns how many changed.
fn rewrite_all(v: &mut Value, keys: &[String]) -> usize {
    match v {
        Value::String(s) => match rewrite(s, keys) {
            Some(new) => {
                *s = new;
                1
            }
            None => 0,
        },
        Value::Array(a) => a.iter_mut().map(|x| rewrite_all(x, keys)).sum(),
        Value::Object(o) => {
            let mut n = 0;
            for (_, x) in o.iter_mut() {
                n += rewrite_all(x, keys);
            }
            if o.keys().any(|k| rewrite(k, keys).is_some()) {
                let old = std::mem::take(o);
                for (k, x) in old {
                    match rewrite(&k, keys) {
                        Some(new) => {
                            n += 1;
                            o.insert(new, x);
                        }
                        None => {
                            o.insert(k, x);
                        }
                    }
                }
            }
            n
        }
        _ => 0,
    }
}

/// `s` with each `nvml/gpu<n>/` whose card is known (`n` below `keys.len()`) turned
/// into `nvml/<key>/`; `None` when nothing changes.
fn rewrite(s: &str, keys: &[String]) -> Option<String> {
    const OLD: &str = "nvml/gpu";
    let mut out = String::with_capacity(s.len() + 8);
    let mut rest = s;
    let mut changed = false;
    while let Some(at) = rest.find(OLD) {
        let after = &rest[at + OLD.len()..];
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        let key = (digits > 0 && after[digits..].starts_with('/'))
            .then(|| after[..digits].parse::<usize>().ok())
            .flatten()
            .and_then(|n| keys.get(n));
        out.push_str(&rest[..at]);
        match key {
            Some(key) => {
                out.push_str("nvml/");
                out.push_str(key);
                rest = &after[digits..];
                changed = true;
            }
            None => {
                out.push_str(OLD);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    changed.then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::LcdSettings;
    use crate::fans::FanConfig;
    use serde_json::json;

    fn keys() -> Vec<String> {
        vec!["pci-1-0-0".into(), "pci-2-0-0".into()]
    }

    #[test]
    fn old_ids_name_the_card_by_its_location() {
        let k = keys();
        assert_eq!(
            rewrite("sensor:nvml/gpu1/temp", &k).as_deref(),
            Some("sensor:nvml/pci-2-0-0/temp")
        );
        assert_eq!(
            rewrite("nvml/gpu0/fan1_rpm", &k).as_deref(),
            Some("nvml/pci-1-0-0/fan1_rpm")
        );
        assert_eq!(
            rewrite("max(sensor:nvml/gpu0/temp, sensor:nvml/gpu1/temp)", &k).as_deref(),
            Some("max(sensor:nvml/pci-1-0-0/temp, sensor:nvml/pci-2-0-0/temp)")
        );
        // A card that isn't there (gpu10 isn't gpu1), new ids and other text stay.
        assert_eq!(rewrite("sensor:nvml/gpu10/temp", &k), None);
        assert_eq!(rewrite("sensor:nvml/pci-1-0-0/temp", &k), None);
        assert_eq!(rewrite("nvml/gpu-a1b2c3d4/temp", &k), None);
        assert_eq!(rewrite("nvml/gpu0", &k), None);
        assert_eq!(rewrite("gpu.temp", &k), None);
    }

    #[test]
    fn saved_curves_and_dashboards_follow_their_card() {
        let mut config = Config::default();
        let fan = FanConfig {
            sensor: Some("sensor:nvml/gpu1/temp".into()),
            sensors: Some(vec!["gpu.temp".into(), "sensor:nvml/gpu0/hotspot".into()]),
            ..FanConfig::default()
        };
        config
            .fans
            .entry("hub".into())
            .or_default()
            .insert("fan1".into(), fan);
        let layout =
            json!({ "widgets": [{ "kind": "gauge", "signal": "sensor:nvml/gpu0/power" }] });
        config.lcds.insert(
            "lcd".into(),
            LcdSettings {
                layout: Some(layout),
                ..LcdSettings::default()
            },
        );
        assert!(has_old_ids(&serde_json::to_value(&config).unwrap()));
        assert_eq!(migrate_with(&mut config, &keys()), 3);
        let fan = &config.fans["hub"]["fan1"];
        assert_eq!(fan.sensor.as_deref(), Some("sensor:nvml/pci-2-0-0/temp"));
        assert_eq!(
            fan.sensors.as_deref(),
            Some(
                &[
                    "gpu.temp".to_string(),
                    "sensor:nvml/pci-1-0-0/hotspot".to_string()
                ][..]
            )
        );
        let layout = config.lcds["lcd"].layout.as_ref().unwrap();
        assert_eq!(
            layout["widgets"][0]["signal"],
            "sensor:nvml/pci-1-0-0/power"
        );
        // Once moved, nothing is left to move: NVML isn't loaded again.
        assert!(!has_old_ids(&serde_json::to_value(&config).unwrap()));
        assert_eq!(migrate_with(&mut config, &keys()), 0);
    }

    #[test]
    fn ids_of_cards_nvml_does_not_have_now_stay() {
        let mut config = Config::default();
        let fan = FanConfig {
            sensor: Some("sensor:nvml/gpu2/temp".into()),
            ..FanConfig::default()
        };
        config
            .fans
            .entry("hub".into())
            .or_default()
            .insert("fan1".into(), fan);
        let before = config.clone();
        assert_eq!(migrate_with(&mut config, &keys()), 0);
        assert_eq!(config, before);
    }
}
