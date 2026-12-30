//! What a device can show while the PC sleeps or is off ([`Device::sleep_lighting`]).
//! The service sends the user's choice just before the PC sleeps, hibernates, shuts
//! down or signs out, after the fans got their exit settings, and nothing more until
//! the PC wakes (then the device is started afresh) or the service ends (then it is
//! left as it is, without [`Device::stop`]).
//!
//! - **Off and dimmed** are frames the service sends: black, or the last colours
//!   darker. They hold as long as the device keeps its power and doesn't go back to
//!   an effect of its own without the host.
//! - **The device's own effects** ([`SleepEffect`]) are either played from its
//!   working memory, sent before every sleep and lost with the power, or kept in its
//!   flash ([`SleepEffect::stored`]): written once when the user chooses one
//!   ([`Device::store_sleep_effect`]), and only switched to before a sleep.
//!
//! [`Device::sleep_lighting`]: crate::Device::sleep_lighting
//! [`Device::stop`]: crate::Device::stop
//! [`Device::store_sleep_effect`]: crate::Device::store_sleep_effect

use crate::color::Rgb;
use crate::device::{Device, DeviceError, DeviceResult};
use serde::{Deserialize, Serialize};

/// For devices that go back to the lighting they keep themselves soon after the host
/// stops sending (Corsair's controllers).
pub const NOTE_FALLS_BACK: &str = "Soon after Candela stops sending, it goes back to the \
    lighting it keeps itself, so off or dimmed wouldn't last.";
/// For devices that may save every lighting command (Lian Li's AIOs).
pub const NOTE_SAVES_EVERY_COMMAND: &str = "Each lighting command may be saved in its \
    flash memory, which wears out, so Candela sends it nothing before the PC sleeps.";
/// For devices whose own effects only come back with a flash write (Corsair's RAM).
pub const NOTE_OWN_EFFECTS_NEED_FLASH: &str = "Its own effects only come back by saving \
    them to its flash memory, so they aren't offered here.";
/// For devices reached over a radio (Lian Li's wireless fans).
pub const NOTE_RADIO: &str = "Sent over the radio: if the PC sleeps or shuts down right \
    away, the fans may keep the lighting they had.";

/// What a device offers for the time the PC sleeps or is off, besides leaving it as
/// it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SleepLighting {
    /// A black frame, or the last one darker, holds on it without the host.
    pub off_and_dim: bool,
    /// Effects of its own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<SleepEffect>,
    /// Shown with the choices: how long they hold, or why there are none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// One of a device's own effects.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SleepEffect {
    /// Stable: it is what the settings keep.
    pub id: String,
    pub label: String,
    /// Kept in the device's flash: written once when the user chooses it. Otherwise
    /// the device plays it from its working memory, sent before every sleep.
    #[serde(default)]
    pub stored: bool,
}

impl Default for SleepLighting {
    fn default() -> Self {
        Self::off_and_dim()
    }
}

impl SleepLighting {
    /// Off and dimmed, nothing of its own: what most devices offer.
    pub fn off_and_dim() -> Self {
        Self {
            off_and_dim: true,
            effects: Vec::new(),
            note: None,
        }
    }

    /// Nothing to choose, and why.
    pub fn none(note: impl Into<String>) -> Self {
        Self {
            off_and_dim: false,
            effects: Vec::new(),
            note: Some(note.into()),
        }
    }

    /// Adds an effect the device plays from its working memory.
    pub fn with_effect(mut self, id: impl Into<String>, label: impl Into<String>) -> Self {
        self.effects.push(SleepEffect {
            id: id.into(),
            label: label.into(),
            stored: false,
        });
        self
    }

    /// Adds an effect kept in the device's flash (see [`SleepEffect::stored`]).
    pub fn with_stored_effect(mut self, id: impl Into<String>, label: impl Into<String>) -> Self {
        self.effects.push(SleepEffect {
            id: id.into(),
            label: label.into(),
            stored: true,
        });
        self
    }

    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.note = Some(note.into());
        self
    }

    pub fn effect(&self, id: &str) -> Option<&SleepEffect> {
        self.effects.iter().find(|e| e.id == id)
    }

    /// Whether there is anything to choose besides leaving it as it is.
    pub fn any(&self) -> bool {
        self.off_and_dim || !self.effects.is_empty()
    }
}

/// What the service asks a device to show for the sleep ([`Device::show_sleep`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SleepShow<'a> {
    /// Its lights off.
    Off,
    /// `last`, the last frame Candela sent it (empty if none), at `level` (0 to 1)
    /// of its brightness.
    Dim { level: f32, last: &'a [Rgb] },
    /// One of its own effects, by [`SleepEffect::id`].
    Effect(&'a str),
}

/// Off and dimmed as frames: black, or the last frame darker. Refused when there is
/// nothing to show (no LEDs, no last frame of the right size: the device is then
/// handed back as usual) and for effects.
pub fn show_as_frames<D: Device + ?Sized>(device: &mut D, show: &SleepShow<'_>) -> DeviceResult<()> {
    let n = device.total_leds();
    match *show {
        SleepShow::Effect(id) => Err(DeviceError::Unsupported(format!("no effect {id} of its own"))),
        _ if n == 0 => Err(DeviceError::Unsupported("no lighting".into())),
        SleepShow::Off => device.write_frame(&vec![Rgb::BLACK; n]),
        SleepShow::Dim { level, last } if last.len() == n => {
            let frame: Vec<Rgb> = last.iter().map(|c| c.scaled(level)).collect();
            device.write_frame(&frame)
        }
        SleepShow::Dim { .. } => Err(DeviceError::Unsupported("no colours to dim yet".into())),
    }
}

/// An effect id made from its label: lower case, words joined by `-`
/// ("Colour cycle" becomes `colour-cycle`).
pub fn effect_id(label: &str) -> String {
    label
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join("-")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_serialise_without_empty_parts() {
        let plain = SleepLighting::off_and_dim();
        assert_eq!(serde_json::to_value(&plain).unwrap(), serde_json::json!({"off_and_dim": true}));
        let own = SleepLighting::none("dark while the PC sleeps")
            .with_effect("rainbow", "Rainbow")
            .with_stored_effect("saved", "Saved effect");
        let v = serde_json::to_value(&own).unwrap();
        assert_eq!(v["effects"][0], serde_json::json!({"id": "rainbow", "label": "Rainbow", "stored": false}));
        assert_eq!(v["effects"][1]["stored"], true);
        assert_eq!(serde_json::from_value::<SleepLighting>(v).unwrap(), own);
        assert!(own.any() && own.effect("saved").is_some_and(|e| e.stored));
        assert!(!SleepLighting::none("nothing").any());
    }

    #[test]
    fn off_and_dimmed_are_frames() {
        use crate::device::{DeviceKind, ZoneInfo, ZoneLayout};
        use crate::virtual_device::VirtualDevice;
        let zones = vec![ZoneInfo::new("Strip", 2, ZoneLayout::Linear)];
        let mut d = VirtualDevice::new("strip", "Strip", DeviceKind::LedStrip, zones);
        let shown = d.last_frame();
        let last = [Rgb::new(200, 100, 0), Rgb::new(0, 0, 255)];
        d.show_sleep(&SleepShow::Dim { level: 0.5, last: &last }).unwrap();
        let dimmed = vec![Rgb::new(100, 50, 0), Rgb::new(0, 0, 128)];
        assert_eq!(*shown.lock().unwrap(), dimmed);
        // No last frame of its size: nothing is sent, and it is handed back as usual.
        let refused = d.show_sleep(&SleepShow::Dim { level: 0.1, last: &last[..1] });
        assert!(matches!(refused, Err(DeviceError::Unsupported(_))));
        assert_eq!(*shown.lock().unwrap(), dimmed);
        d.show_sleep(&SleepShow::Off).unwrap();
        assert_eq!(*shown.lock().unwrap(), vec![Rgb::BLACK; 2]);
        let refused = d.show_sleep(&SleepShow::Effect("rainbow"));
        assert!(matches!(refused, Err(DeviceError::Unsupported(_))));
    }

    #[test]
    fn effect_ids_come_from_labels() {
        assert_eq!(effect_id("Colour cycle"), "colour-cycle");
        assert_eq!(effect_id("Rainbow (hardware effect)"), "rainbow-hardware-effect");
        assert_eq!(effect_id("Static colour"), "static-colour");
    }
}
