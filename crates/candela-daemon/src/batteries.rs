//! The batteries of wireless mice, keyboards and headsets: each is a reading of its
//! device (`sensor:<device>/battery`, on Monitor and wherever readings can go), and
//! the lowest is a signal of its own ([`LOWEST`]), which the "Low battery" alert
//! watches (`alerts/offered.rs`).

use crate::devices::{DeviceSnapshot, WorkerState};
use candela_core::{SensorKind, SensorReading};

/// The lowest battery of those in use, in percent (`candela_sensors::alias_catalog`
/// describes it).
pub const LOWEST: &str = "battery.lowest";

/// One battery now.
#[derive(Clone, Debug, PartialEq)]
pub struct Level {
    pub name: String,
    pub percent: f64,
    charging: bool,
}

/// The batteries as last looked at.
#[derive(Debug, Default)]
pub struct Batteries {
    now: Vec<Level>,
    /// Whether there was one since the start.
    seen: bool,
}

impl Batteries {
    /// Takes the levels of `devices`, and adds them to `sensors`, their readings of this
    /// round. (A receiver with several devices has a reading for each already.)
    pub fn look(&mut self, devices: &[DeviceSnapshot], sensors: &mut Vec<SensorReading>) {
        self.now.clear();
        for d in devices.iter().filter(|d| d.status.state == WorkerState::Running && !d.handed_back) {
            // One charging at a level that can't be told has no reading, and no alert is about it.
            let Some((b, level)) = d.battery.and_then(|b| Some((b, b.level()?))) else { continue };
            let percent = f64::from(level);
            let id = format!("{}/battery", d.info.id);
            let own = |r: &&SensorReading| r.id.starts_with(&id) && r.unit == "%";
            let known = self.now.len();
            self.now.extend(sensors.iter().filter(own).map(|r| Level {
                name: r.label.strip_suffix(" battery").unwrap_or(&d.info.name).to_string(),
                percent: r.value,
                // The device tells of its emptiest only.
                charging: b.charging && r.value == percent,
            }));
            if self.now.len() == known {
                sensors.push(SensorReading::new(id, &d.info.name, SensorKind::Other, "Battery", percent).with_unit("%"));
                self.now.push(Level { name: d.info.name.clone(), percent, charging: b.charging });
            }
        }
        self.seen |= !self.now.is_empty();
    }

    /// The value of [`LOWEST`]: of the batteries that aren't charging. Full while none is
    /// in use, so that an alert ends when its device is put on its cable or turned off.
    pub fn lowest(&self) -> Option<f64> {
        let in_use = self.now.iter().filter(|l| !l.charging).map(|l| l.percent);
        self.seen.then(|| in_use.fold(100.0, f64::min))
    }

    /// The batteries in use below `limit`, the emptiest first.
    pub fn below(&self, limit: f64) -> Vec<Level> {
        let mut low: Vec<Level> = self.now.iter().filter(|l| !l.charging && l.percent < limit).cloned().collect();
        low.sort_by(|a, b| a.percent.total_cmp(&b.percent));
        low
    }
}
