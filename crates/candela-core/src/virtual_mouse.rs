//! The settings of the demo's mouse, kept as a real ROG mouse keeps its own: what it
//! works with now, and what is in its memory. Saving one stores all of them, as they
//! are at the moment.

use crate::device::{DeviceError, DeviceOption, DeviceResult, OPTION_GROUP_MOUSE, OptionKind};
use serde_json::{Value, json};

/// Its DPI stages out of the box.
const DPI: [u32; 4] = [400, 800, 1600, 3200];
const POLLING: [&str; 7] = ["125 Hz", "250 Hz", "500 Hz", "1000 Hz", "2000 Hz", "4000 Hz", "8000 Hz"];

/// A made-up mouse's settings.
#[derive(Clone, Debug)]
pub struct MouseSettings {
    /// Each setting with the value it works with now.
    now: Vec<DeviceOption>,
    /// Its memory: what it starts with after it lost power.
    saved: Vec<Value>,
    /// They were read since it was opened.
    read: bool,
}

impl Default for MouseSettings {
    fn default() -> Self {
        let own = |o: DeviceOption, value: Value| o.in_group(OPTION_GROUP_MOUSE).on_device(Some(value));
        let mut now: Vec<DeviceOption> = DPI
            .iter()
            .enumerate()
            .map(|(i, dpi)| {
                let help = "Sensitivity of this stage; the button behind the wheel steps through the stages.";
                let o = DeviceOption::number(format!("dpi_{}", i + 1), format!("DPI stage {}", i + 1), help, (100.0, 65_000.0, 1.0), "DPI", 0.0, f64::from(*dpi));
                own(o, json!(dpi)).for_now()
            })
            .collect();
        let help = "How often the mouse reports its movement. 4000 and 8000 Hz cost CPU time and battery; 1000 Hz is plenty for most games.";
        now.push(own(DeviceOption::choice("polling_rate", "Polling rate", help, &POLLING, "1000 Hz", "1000 Hz"), json!("1000 Hz")).for_now());
        let help = "How high the mouse can be lifted before it stops tracking.";
        now.push(own(DeviceOption::choice("lift_off", "Lift-off distance", help, &["Low", "High"], "Low", "Low"), json!("Low")));
        let help = "Lines the sensor's readings up with the polling for steadier tracking, at about a millisecond of extra delay. Not available at 8000 Hz.";
        now.push(own(DeviceOption::boolean("motion_sync", "Motion sync", help, false, false), json!(true)).for_now());
        let saved = now.iter().map(|o| o.value.clone()).collect();
        Self { now, saved, read: false }
    }
}

impl MouseSettings {
    /// As options; without values until they were read.
    pub fn options(&self) -> Vec<DeviceOption> {
        let mut list = self.now.clone();
        if !self.read {
            list.iter_mut().for_each(|o| o.value = Value::Null);
        }
        list
    }

    pub fn read(&mut self) {
        self.read = true;
    }

    /// Whether `key` is one of them.
    pub fn has(&self, key: &str) -> bool {
        self.now.iter().any(|o| o.key == key)
    }

    /// Sets one, and stores all of them when it is to be kept (`save`).
    pub fn set(&mut self, key: &str, value: &Value, save: bool) -> DeviceResult<()> {
        let fast = self.now.iter().any(|o| o.key == "polling_rate" && o.value == "8000 Hz");
        let o = self.now.iter_mut().find(|o| o.key == key && (save || o.for_now));
        let o = o.ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        let value = o.fit(value)?;
        if key == "motion_sync" && fast && value == true {
            return Err(DeviceError::Unsupported("motion sync doesn't work at 8000 Hz: lower the polling rate first".into()));
        }
        o.value = value;
        // As the real one: 8000 Hz turns motion sync off.
        if key == "polling_rate" && o.value == "8000 Hz" {
            for o in self.now.iter_mut().filter(|o| matches!(o.kind, OptionKind::Bool)) {
                o.value = false.into();
            }
        }
        if save {
            self.saved = self.now.iter().map(|o| o.value.clone()).collect();
        }
        Ok(())
    }

    /// It lost power: what was only set for now is gone.
    pub fn power_off(&mut self) {
        for (o, saved) in self.now.iter_mut().zip(&self.saved) {
            o.value = saved.clone();
        }
        self.read = false;
    }

    /// What its memory holds for `key`.
    pub fn saved(&self, key: &str) -> Option<&Value> {
        self.now.iter().position(|o| o.key == key).map(|i| &self.saved[i])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_set_for_now_is_lost_with_the_power_and_a_save_stores_everything() {
        let mut m = MouseSettings::default();
        assert!(m.options().iter().all(|o| o.value.is_null() && o.on_device), "unknown until read");
        m.read();
        m.set("dpi_2", &json!(1234.0), false).unwrap();
        assert_eq!(m.options()[1].value, json!(1234));
        assert_eq!(m.saved("dpi_2"), Some(&json!(800)));
        assert!(m.set("lift_off", &json!("High"), false).is_err(), "not one for now");
        // The trap the service is there for.
        m.set("lift_off", &json!("High"), true).unwrap();
        assert_eq!(m.saved("dpi_2"), Some(&json!(1234)));
        m.set("dpi_2", &json!(400), false).unwrap();
        m.power_off();
        m.read();
        assert_eq!(m.options()[1].value, json!(1234));
        // 8000 Hz takes motion sync along.
        m.set("polling_rate", &json!("8000 Hz"), false).unwrap();
        assert_eq!(m.options().last().unwrap().value, json!(false));
        assert!(m.set("motion_sync", &json!(true), false).is_err());
    }
}
