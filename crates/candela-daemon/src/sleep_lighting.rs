//! What each device shows while the PC sleeps or is off: the user's [`SleepLook`],
//! kept in the device's settings, from the choices its driver offers
//! ([`Device::sleep_lighting`]). Leaving it as it is ([`SleepLook::Keep`]) is the
//! default and does what Candela always did.
//!
//! - **Sleep and hibernation** (`session_events::suspending`): each device's managed
//!   fans get their exit settings, then its look, one deadline for both: devices
//!   that don't answer in time are skipped, so the PC is never held up.
//! - **The session's end** (signing out, restarting, shutting down:
//!   `session_events::hand_back`): after the fans, with a deadline as well, and the
//!   devices that showed a look keep it (they are not handed back with `stop`).
//! - **Waking**: every device starts afresh, as before. When Windows woke the PC by
//!   itself and nobody is there, the devices that only light keep their look until
//!   somebody is (`session_events::resumed_by`).
//!
//! An effect a device keeps in its flash memory ([`SleepEffect::stored`]) is written
//! once, when the user chooses it (`PUT /api/devices/{id}/sleep`), never at a
//! sleep: then it is only switched to.
//!
//! Elsewhere than on Windows nothing reports sleep or the session's end to the
//! service yet, so the looks are kept but not sent. A logind listener would be the
//! place: [`crate::session_events::suspending`] on `PrepareForSleep(true)` (while
//! holding a delay inhibitor, which ends the deadline), `resumed` on
//! `PrepareForSleep(false)`, and `session_ending` on `PrepareForShutdown(true)`.
//!
//! [`Device::sleep_lighting`]: candela_core::Device::sleep_lighting
//! [`SleepEffect::stored`]: candela_core::SleepEffect::stored

use crate::state::{AppState, lock};
use candela_core::{Rgb, SleepLighting, SleepShow};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::Duration;

/// What a device shows while the PC sleeps or is off.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "look", rename_all = "snake_case")]
pub enum SleepLook {
    /// As it is: the last colours while the PC sleeps, the device's own hand-back
    /// when the session ends.
    #[default]
    Keep,
    /// Lights off.
    Off,
    /// The last colours at `level` percent of their brightness (1 to 100).
    Dim { level: u8 },
    /// One of the device's own effects, by id.
    Effect { effect: String },
}

impl SleepLook {
    pub fn is_keep(&self) -> bool {
        *self == SleepLook::Keep
    }

    /// What the device is asked to show (`last`: the last frame it was sent, at
    /// `frame_dim` of the scene's brightness while the screen is off or the PC
    /// locked); `None` to leave it as it is. Dimmed is a share of the scene's
    /// colours, and never brighter than `last`: the darker of the two wins.
    pub fn show<'a>(&'a self, last: &'a [Rgb], frame_dim: f32) -> Option<SleepShow<'a>> {
        match self {
            SleepLook::Keep => None,
            SleepLook::Off => Some(SleepShow::Off),
            SleepLook::Dim { level } => {
                let level = f32::from(*level) / 100.0;
                Some(SleepShow::Dim {
                    level: if frame_dim > 0.0 { (level / frame_dim).min(1.0) } else { 1.0 },
                    last,
                })
            }
            SleepLook::Effect { effect } => Some(SleepShow::Effect(effect)),
        }
    }

    /// Whether a device with these choices offers it.
    pub fn offered(&self, choices: &SleepLighting) -> bool {
        match self {
            SleepLook::Keep => true,
            SleepLook::Off => choices.off_and_dim,
            SleepLook::Dim { level } => choices.off_and_dim && (1..=100).contains(level),
            SleepLook::Effect { effect } => choices.effect(effect).is_some(),
        }
    }

    /// A look from the API (`{"look": "dim", "level": 20}`), checked against what
    /// the device offers.
    pub fn parse(value: Value, choices: &SleepLighting) -> Result<Self, String> {
        let look: Self = serde_json::from_value(value).map_err(|e| e.to_string())?;
        match &look {
            SleepLook::Dim { level } if !(1..=100).contains(level) => {
                Err("level must be 1 to 100 (percent)".into())
            }
            SleepLook::Off | SleepLook::Dim { .. } if !choices.off_and_dim => {
                Err("this device can't be turned off or dimmed for the sleep".into())
            }
            SleepLook::Effect { effect } if choices.effect(effect).is_none() => {
                Err(format!("this device has no effect {effect} of its own"))
            }
            _ => Ok(look),
        }
    }

    /// The effect to write into the device's flash when the user changes from
    /// `old` to this: a stored effect that wasn't chosen already.
    pub fn to_store<'a>(&'a self, old: &Self, choices: &SleepLighting) -> Option<&'a str> {
        match self {
            SleepLook::Effect { effect } if self != old => {
                choices.effect(effect).filter(|e| e.stored).map(|_| effect.as_str())
            }
            _ => None,
        }
    }
}

/// `sleep` in a device's view: the user's look, the device's choices, and whether
/// the service is told of sleep and the session's end here (Windows only).
pub fn view(look: &SleepLook, choices: &SleepLighting) -> Value {
    json!({ "look": look, "choices": choices, "supported": cfg!(windows) })
}

/// The devices' looks that do something (not [`SleepLook::Keep`]), by device id.
pub fn looks(state: &AppState) -> HashMap<String, SleepLook> {
    lock(&state.config)
        .devices
        .iter()
        .filter(|(_, d)| !d.sleep.is_keep())
        .map(|(id, d)| (id.clone(), d.sleep.clone()))
        .collect()
}

/// The PC is about to sleep or hibernate: each device's managed fans get their
/// exit settings, then its look; all within `wait`.
pub fn sleep(state: &AppState, wait: Duration) {
    let looks = looks(state);
    let late = state.devices.sleep_all(wait, &looks);
    for name in late {
        tracing::warn!("{name}: not ready for the sleep within {} ms; skipped", wait.as_millis());
    }
}

/// The session ends: the devices with a look show it within `wait` and keep it
/// (their fans were handed back already).
pub fn session_end(state: &AppState, wait: Duration) {
    let looks = looks(state);
    if looks.is_empty() {
        return;
    }
    tracing::info!("showing what {} device(s) show while the PC is off", looks.len());
    for name in state.devices.show_sleep_looks(wait, &looks) {
        tracing::warn!("{name}: didn't show its look for the PC being off within {} ms; skipped", wait.as_millis());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choices() -> SleepLighting {
        SleepLighting::off_and_dim()
            .with_effect("rainbow", "Rainbow")
            .with_stored_effect("saved", "Saved effect")
    }

    #[test]
    fn looks_are_checked_against_the_devices_choices() {
        let c = choices();
        let dim = SleepLook::parse(json!({"look": "dim", "level": 20}), &c).unwrap();
        assert_eq!(dim, SleepLook::Dim { level: 20 });
        assert_eq!(serde_json::to_value(&dim).unwrap(), json!({"look": "dim", "level": 20}));
        let fx = SleepLook::parse(json!({"look": "effect", "effect": "rainbow"}), &c).unwrap();
        assert!(fx.offered(&c));
        assert!(SleepLook::parse(json!({"look": "dim", "level": 0}), &c).is_err());
        assert!(SleepLook::parse(json!({"look": "dim", "level": 101}), &c).is_err());
        assert!(SleepLook::parse(json!({"look": "effect", "effect": "disco"}), &c).is_err());
        assert!(SleepLook::parse(json!({"look": "sparkle"}), &c).is_err());
        let none = SleepLighting::none("it goes back to its own lighting");
        assert!(SleepLook::parse(json!({"look": "off"}), &none).is_err());
        assert_eq!(SleepLook::parse(json!({"look": "keep"}), &none).unwrap(), SleepLook::Keep);
        // A look the device no longer offers (a newer driver) is not sent.
        assert!(!SleepLook::Off.offered(&none));
    }

    #[test]
    fn a_stored_effect_is_written_only_when_it_is_chosen() {
        let c = choices();
        let saved = SleepLook::Effect { effect: "saved".into() };
        assert_eq!(saved.to_store(&SleepLook::Keep, &c), Some("saved"));
        assert_eq!(saved.to_store(&saved.clone(), &c), None, "chosen already");
        let rainbow = SleepLook::Effect { effect: "rainbow".into() };
        assert_eq!(rainbow.to_store(&SleepLook::Keep, &c), None, "played from memory");
        assert_eq!(SleepLook::Off.to_store(&saved, &c), None);
    }

    #[test]
    fn dimmed_is_a_share_of_the_last_colours() {
        let last = [Rgb::new(200, 0, 0)];
        let dim = SleepLook::Dim { level: 25 };
        assert_eq!(dim.show(&last, 1.0), Some(SleepShow::Dim { level: 0.25, last: &last }));
        assert_eq!(SleepLook::Keep.show(&last, 1.0), None);
        assert_eq!(serde_json::to_value(SleepLook::Keep).unwrap(), json!({"look": "keep"}));
    }

    #[test]
    fn dimmed_is_a_share_of_the_scenes_colours_while_the_screen_is_off() {
        // The screen is off and the lighting at half its brightness: 25 % of the
        // scene's colours is half of what the device shows.
        let last = [Rgb::new(100, 50, 0)];
        let quarter = SleepLook::Dim { level: 25 };
        assert_eq!(quarter.show(&last, 0.5), Some(SleepShow::Dim { level: 0.5, last: &last }));
        // Never brighter than it was: the darker of the two wins.
        let most = SleepLook::Dim { level: 80 };
        assert_eq!(most.show(&last, 0.5), Some(SleepShow::Dim { level: 1.0, last: &last }));
        // Turned off for the screen: it stays dark.
        let dark = [Rgb::BLACK];
        assert_eq!(quarter.show(&dark, 0.0), Some(SleepShow::Dim { level: 1.0, last: &dark }));
    }
}
