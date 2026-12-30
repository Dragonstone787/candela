use crate::json::{Json, list};

/// What a sensor measures, with its unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    /// °C
    Temperature,
    /// Turns a minute
    Fan,
    /// V
    Voltage,
    /// A
    Current,
    /// W
    Power,
    /// MHz
    Clock,
    /// %
    Load,
    Other,
}

/// What was read from the device. Leave out what it doesn't tell.
#[derive(Clone, Debug, Default)]
pub struct Report {
    fans: Vec<String>,
    sensors: Vec<String>,
    battery: Option<String>,
    warning: Option<String>,
}

impl Report {
    pub fn new() -> Self {
        Self::default()
    }

    /// The speed of the fan or pump `id` of `maker.json`: turns a minute, percent.
    pub fn fan(mut self, id: &str, rpm: Option<u32>, percent: Option<f32>) -> Self {
        let mut o = Json::object();
        o.text("id", id);
        if let Some(rpm) = rpm {
            o.number("rpm", rpm.into());
        }
        if let Some(p) = percent {
            o.number("percent", p.into());
        }
        self.fans.push(o.end());
        self
    }

    pub fn sensor(mut self, id: &str, name: &str, unit: Unit, value: f64) -> Self {
        let kind = match unit {
            Unit::Temperature => "temperature",
            Unit::Fan => "fan",
            Unit::Voltage => "voltage",
            Unit::Current => "current",
            Unit::Power => "power",
            Unit::Clock => "clock",
            Unit::Load => "load",
            Unit::Other => "other",
        };
        // One that isn't a number has nothing to say.
        if value.is_finite() {
            let mut o = Json::object();
            o.text("id", id).text("name", name).text("kind", kind).number("value", value);
            self.sensors.push(o.end());
        }
        self
    }

    pub fn battery(mut self, percent: u8, charging: bool) -> Self {
        self.battery = Some(format!(r#"{{"percent":{},"charging":{charging}}}"#, percent.min(100)));
        self
    }

    /// Something the user should look at. It shows until a report comes without it.
    pub fn warning(mut self, sentence: impl Into<String>) -> Self {
        self.warning = Some(sentence.into());
        self
    }

    pub(crate) fn json(&self) -> String {
        let mut o = Json::object();
        o.raw("fans", &list(self.fans.iter().cloned())).raw("sensors", &list(self.sensors.iter().cloned()));
        if let Some(b) = &self.battery {
            o.raw("battery", b);
        }
        if let Some(w) = &self.warning {
            o.text("warning", w);
        }
        o.end()
    }
}
