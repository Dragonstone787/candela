//! Hardware-monitor readings and the trait sensor sources implement.

use serde::{Deserialize, Serialize};

/// What a reading measures; decides grouping and the default unit in the UI.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SensorKind {
    Temperature,
    Fan,
    Voltage,
    Current,
    Power,
    Clock,
    Load,
    Data,
    Throughput,
    Energy,
    Other,
}

impl SensorKind {
    pub fn default_unit(self) -> &'static str {
        match self {
            SensorKind::Temperature => "°C",
            SensorKind::Fan => "RPM",
            SensorKind::Voltage => "V",
            SensorKind::Current => "A",
            SensorKind::Power => "W",
            SensorKind::Clock => "MHz",
            SensorKind::Load => "%",
            SensorKind::Data => "GB",
            SensorKind::Throughput => "MB/s",
            SensorKind::Energy => "Wh",
            SensorKind::Other => "",
        }
    }
}

/// One sensor value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SensorReading {
    /// Stable id, unique across all sources, e.g. `"hwmon/k10temp/temp1"`.
    /// It is also published as the signal `sensor:<id>`.
    pub id: String,
    /// The hardware it belongs to, e.g. `"AMD Ryzen 9 9950X3D"` or `"WireView Pro II"`.
    pub hardware: String,
    pub kind: SensorKind,
    /// Human label, e.g. `"Tctl"` or `"12V pin 3 current"`.
    pub label: String,
    pub value: f64,
    pub unit: String,
}

impl SensorReading {
    pub fn new(
        id: impl Into<String>,
        hardware: impl Into<String>,
        kind: SensorKind,
        label: impl Into<String>,
        value: f64,
    ) -> Self {
        Self {
            id: id.into(),
            hardware: hardware.into(),
            kind,
            label: label.into(),
            value,
            unit: kind.default_unit().to_string(),
        }
    }

    pub fn with_unit(mut self, unit: impl Into<String>) -> Self {
        self.unit = unit.into();
        self
    }
}

/// A source of sensor readings (hwmon, NVML, a USB power meter, ...).
pub trait SensorSource: Send {
    /// Short name shown in the UI, e.g. `"hwmon"` or `"WireView Pro II"`.
    fn name(&self) -> &str;

    /// Reads all current values. Called about once per second from a background
    /// thread; may block briefly but must not hang (use timeouts).
    fn read(&mut self) -> anyhow::Result<Vec<SensorReading>>;

    /// Like [`SensorSource::read`], with the readings among them that were not read
    /// anew but given again as last read, each with when it was read ([`Kept`]): a
    /// source that reads something costly less often while nobody uses it.
    fn read_kept(&mut self) -> anyhow::Result<(Vec<SensorReading>, Kept)> {
        Ok((self.read()?, Vec::new()))
    }
}

/// Readings a source gave again without reading them anew: their ids, each with
/// when it was last read.
pub type Kept = Vec<(String, std::time::Instant)>;
