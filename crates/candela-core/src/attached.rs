//! What a fan or LED controller reports about what is plugged into it, for "Detect
//! connected devices" (protocol description
//! `docs/protocols/attached-device-detection.md`): the devices on each LED channel
//! or port, what its fan headers found, its temperature probes.
//!
//! A detection only ever reads: nothing is written to the device for it, and nothing
//! is saved on it. What it finds is shown to the user, who then sets the device up
//! with it ([`crate::Device::detect_attached`]).
//!
//! A controller that can't tell what is attached (the Lighting Node Pro and Core,
//! the LS100, motherboard ARGB headers) is set up step by step instead: the website
//! lights LEDs with ordinary frames and asks what the user sees
//! ([`Detection::guided`]).

use serde::Serialize;

/// How "Detect connected devices" works for a device ([`crate::Device::detection`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Detection {
    /// It reports what is plugged in ([`crate::Device::detect_attached`]).
    pub reads: bool,
    /// Its LED channels (its setup's, or its resizable zones) can only be set up step
    /// by step, by lighting LEDs and asking the user what lights.
    pub guided: bool,
}

impl Detection {
    /// It can't tell, and has nothing to set up step by step.
    pub const NONE: Self = Self { reads: false, guided: false };
    /// It reports what is plugged in.
    pub const READS: Self = Self { reads: true, guided: false };
    /// Its LED channels are set up step by step.
    pub const GUIDED: Self = Self { reads: false, guided: true };
    /// Both: it reports some things (the Commander Pro's fans and probes), and its
    /// LED channels are set up step by step.
    pub const BOTH: Self = Self { reads: true, guided: true };
}

/// What a controller reported, read just now.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Attached {
    /// Its LED channels or ports, in its own order.
    pub channels: Vec<AttachedChannel>,
    /// Its fan headers (a pump's included), in order.
    pub fans: Vec<AttachedFan>,
    /// Its temperature probes, in order.
    pub probes: Vec<AttachedProbe>,
    /// What else the user should know: when it last looked, what it can't tell.
    pub notes: Vec<String>,
}

impl Attached {
    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.notes.push(note.into());
        self
    }
}

/// One LED channel or port and what the controller reports on it.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct AttachedChannel {
    pub name: String,
    /// What is on it, from the controller outwards; empty when nothing is (or when
    /// the controller can't tell, see `unknown`).
    pub devices: Vec<AttachedDevice>,
    /// LEDs on it as the controller counted or knows them; `None` when it can't tell.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub leds: Option<usize>,
    /// The controller can't tell what is on it: it is set up step by step.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unknown: bool,
}

impl AttachedChannel {
    /// A channel with `devices` on it; its LEDs are theirs, if all of them are known.
    pub fn of(name: impl Into<String>, devices: Vec<AttachedDevice>) -> Self {
        let leds = devices.iter().map(|d| d.leds.map(|n| n * d.count)).sum();
        Self {
            name: name.into(),
            devices,
            leds,
            unknown: false,
        }
    }

    /// A channel the controller can't tell anything about.
    pub fn unknown(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            unknown: true,
            ..Self::default()
        }
    }

    /// The LED count the controller measured or keeps for it, whatever is on it.
    pub fn with_leds(mut self, leds: usize) -> Self {
        self.leds = Some(leds);
        self
    }
}

/// A device on a channel, as the controller names it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AttachedDevice {
    /// What it is ("F120 RGB", "QX120 RGB fan", "accessory 1B").
    pub name: String,
    /// LEDs in each; `None` when not known.
    pub leds: Option<usize>,
    /// How many of them follow each other (1 for most).
    pub count: usize,
}

impl AttachedDevice {
    pub fn new(name: impl Into<String>, leds: Option<usize>) -> Self {
        Self {
            name: name.into(),
            leds,
            count: 1,
        }
    }

    pub fn times(mut self, count: usize) -> Self {
        self.count = count;
        self
    }
}

/// What a fan header found.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FanFound {
    /// Nothing (or, on some controllers, a header switched off: the two look alike).
    Nothing,
    /// A fan; its kind isn't reported.
    Fan,
    /// A 3-pin fan, run by its voltage.
    ThreePin,
    /// A 4-pin fan, run by PWM.
    FourPin,
    /// A pump.
    Pump,
    /// It was still looking after power-up: ask again in a few seconds.
    Detecting,
}

/// One fan header and what it found.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AttachedFan {
    pub name: String,
    pub found: FanFound,
    /// Fans on it, when the controller counts them (a port of fans in a chain).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<usize>,
}

impl AttachedFan {
    pub fn new(name: impl Into<String>, found: FanFound) -> Self {
        Self {
            name: name.into(),
            found,
            count: None,
        }
    }

    pub fn counted(mut self, count: usize) -> Self {
        self.count = Some(count);
        self
    }
}

/// One temperature probe input and whether a probe is plugged into it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AttachedProbe {
    pub name: String,
    pub connected: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_report_serialises_for_the_website() {
        let report = Attached {
            channels: vec![
                AttachedChannel::of(
                    "Channel 3",
                    vec![AttachedDevice::new("F120 RGB", Some(18)).times(2)],
                ),
                AttachedChannel::of("Channel 4", vec![AttachedDevice::new("accessory 1B", None)]),
                AttachedChannel::unknown("Channel 1"),
                AttachedChannel::of("Port 1", Vec::new()).with_leds(29),
            ],
            fans: vec![
                AttachedFan::new("Fan 1", FanFound::FourPin),
                AttachedFan::new("Port 2", FanFound::Fan).counted(3),
            ],
            probes: vec![AttachedProbe { name: "Probe 1".into(), connected: true }],
            notes: Vec::new(),
        }
        .with_note("Found at power-up.");
        assert_eq!(
            serde_json::to_value(&report).unwrap(),
            json!({
                "channels": [
                    { "name": "Channel 3", "devices": [{ "name": "F120 RGB", "leds": 18, "count": 2 }], "leds": 36 },
                    { "name": "Channel 4", "devices": [{ "name": "accessory 1B", "leds": null, "count": 1 }] },
                    { "name": "Channel 1", "devices": [], "unknown": true },
                    { "name": "Port 1", "devices": [], "leds": 29 },
                ],
                "fans": [
                    { "name": "Fan 1", "found": "four_pin" },
                    { "name": "Port 2", "found": "fan", "count": 3 },
                ],
                "probes": [{ "name": "Probe 1", "connected": true }],
                "notes": ["Found at power-up."],
            })
        );
        assert_eq!(serde_json::to_value(Detection::BOTH).unwrap(), json!({ "reads": true, "guided": true }));
    }
}
