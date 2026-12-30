//! USB headsets that no driver of Candela's knows: their standard sound controls
//! (sidetone, the microphone's automatic gain, ...) as device settings. The
//! controls are the USB Audio Class's, reached through the system's own sound
//! driver; `candela-audio` finds and drives them (its `controls` module), and the
//! service opens the devices ([`crate::Open::Sound`]). This module only names the
//! driver, so the lists of drivers have it.

/// The driver's name (`candela_audio::controls::DRIVER` is the same).
pub const DRIVER: &str = "usb_audio";
