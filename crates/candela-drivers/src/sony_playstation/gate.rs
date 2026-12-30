//! The allow-list. Every report this driver sends passes [`Gate::check`] right
//! before it goes out (`Port::send`, the only place that writes), and nothing
//! else reaches a pad.
//!
//! The report layouts are ported from SDL (<https://github.com/libsdl-org/SDL>,
//! commit b08d543fe2fc7995e51dceb481cbc71fc7ad609c, zlib licence, see the module
//! docs of [`super`]): `src/joystick/hidapi/SDL_hidapi_ps4.c` and
//! `SDL_hidapi_ps5.c`, altered: the list of what may go out is Candela's.
//!
//! Nothing passes while the pad's lighting is left to games and Steam (the
//! default, [`Gate::arm`] once the user chooses Candela's colours). Then it lets
//! out exactly these output reports, in the shapes `protocol.rs` builds them, for
//! the pad's family and connection only:
//!
//! - DualShock 4 on a cable or through its adapter: report `0x05`, 32 bytes, mask
//!   `0x02` (the light bar's colour), the colour, and zeros everywhere else;
//! - DualShock 4 over Bluetooth: report `0x11`, 78 bytes, header `0xC4 0x00`, mask
//!   `0x02` with the colour or mask 0 with no colour (SDL's switch to the full
//!   reports), zeros everywhere else, and a correct CRC;
//! - DualSense on a cable: report `0x02`, 48 bytes; over Bluetooth: report `0x31`,
//!   78 bytes, header `0x00 0x10` and a correct CRC. Their effects hold the light
//!   bar's colour (enable bit `0x04`), optionally the player lights (`0x10`: off,
//!   or one of SDL's seven patterns) and the mute light (`0x01`: off, on or
//!   pulsing), and zeros everywhere else; over Bluetooth also an effects report
//!   with enable bit `0x08` alone (the reset of the light state) or with no
//!   enable bits (the switch to the full reports).
//!
//! Refused because none of it is in this list: rumble (the DualShock 4's mask bit
//! `0x01` and motor bytes, the DualSense's enable bits 1 and 3 and motor bytes),
//! the DualShock 4's blink (mask `0x04` and its on and off times), trigger
//! effects, every volume, audio route and mute switch, the DualSense's light
//! animation and brightness bytes, any other report id or length, and on a cable
//! the two Bluetooth-only reports. Feature reports (calibration, pairing,
//! firmware, serial numbers) never get here: the driver has no way to send one.

use super::protocol::{
    BT_LEN, CRC_LEN, DS4_BT_EFFECTS, DS4_BT_EFFECTS_AT, DS4_BT_HEADER, DS4_BT_MASK_AT, DS4_COLOUR,
    DS4_LED, DS4_USB_EFFECTS, DS4_USB_EFFECTS_AT, DS4_USB_LEN, DS4_USB_MASK_AT, DS5_BT_EFFECTS,
    DS5_BT_EFFECTS_AT, DS5_BT_MAGIC, DS5_BT_TAG, DS5_EFFECTS_LEN, DS5_ENABLE_1, DS5_ENABLE_2,
    DS5_INSTANT, DS5_LED_COLOUR, DS5_LED_RESET, DS5_MIC_LIGHT, DS5_MIC_LIGHT_MODE, DS5_MIC_PULSE,
    DS5_PAD_LIGHTS, DS5_PLAYER_LIGHTS, DS5_PLAYERS, DS5_USB_EFFECTS, DS5_USB_EFFECTS_AT,
    DS5_USB_LEN, Family, HIDP_OUT, Link, sealed,
};
use std::fmt::Write as _;

/// Why a report was refused, with its first bytes.
fn refused(report: &[u8], why: &str) -> String {
    let mut hex = String::new();
    for b in report.iter().take(8) {
        let _ = write!(hex, "{b:02X} ");
    }
    format!("not on the allow-list ({why}): {}…", hex.trim_end())
}

/// A pad's allow-list: its family and connection, and whether the user lets
/// Candela light it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Gate {
    family: Family,
    link: Link,
    armed: bool,
}

impl Gate {
    /// A pad's gate, shut: nothing passes until [`Gate::arm`].
    pub(super) fn new(family: Family, link: Link) -> Self {
        Self {
            family,
            link,
            armed: false,
        }
    }

    /// The user chose Candela's colours for the pad: light reports pass.
    pub(super) fn arm(&mut self) {
        self.armed = true;
    }

    /// The lighting is left to games and Steam again: nothing passes.
    pub(super) fn disarm(&mut self) {
        self.armed = false;
    }

    /// Whether `report` may go out to this pad now.
    pub(super) fn check(&self, report: &[u8]) -> Result<(), String> {
        if !self.armed {
            return Err(refused(
                report,
                "Candela's lighting is off for this pad, which is left to games and Steam",
            ));
        }
        match (self.family, self.link) {
            (Family::DualShock4, Link::Usb) => ds4_usb(report),
            (Family::DualShock4, Link::Bluetooth) => ds4_bluetooth(report),
            (Family::DualSense, Link::Usb) => ds5_usb(report),
            (Family::DualSense, Link::Bluetooth) => ds5_bluetooth(report),
        }
        .map_err(|why| refused(report, why))
    }
}

/// Whether every byte in `bytes` is 0.
fn zero(bytes: &[u8]) -> bool {
    bytes.iter().all(|&b| b == 0)
}

fn ds4_usb(r: &[u8]) -> Result<(), &'static str> {
    if r.len() != DS4_USB_LEN || r[0] != DS4_USB_EFFECTS {
        return Err("not the DualShock 4's light report");
    }
    if r[DS4_USB_MASK_AT] != DS4_LED {
        return Err("the mask sets more than the colour");
    }
    ds4_effects(r, DS4_USB_MASK_AT, DS4_USB_EFFECTS_AT, true)?;
    Ok(())
}

fn ds4_bluetooth(r: &[u8]) -> Result<(), &'static str> {
    if r.len() != BT_LEN || r[0] != DS4_BT_EFFECTS || r[1] != DS4_BT_HEADER {
        return Err("not the DualShock 4's Bluetooth light report");
    }
    let colour = match r[DS4_BT_MASK_AT] {
        DS4_LED => true,
        // SDL's switch to the full reports sets nothing.
        0 => false,
        _ => return Err("the mask sets more than the colour"),
    };
    ds4_effects(
        &r[..BT_LEN - CRC_LEN],
        DS4_BT_MASK_AT,
        DS4_BT_EFFECTS_AT,
        colour,
    )?;
    if !sealed(r, HIDP_OUT) {
        return Err("wrong CRC");
    }
    Ok(())
}

/// Zeros everywhere but in the report id, the Bluetooth header, the mask and (when
/// `colour`) the colour: no rumble, blink times or volumes.
fn ds4_effects(
    r: &[u8],
    mask_at: usize,
    effects_at: usize,
    colour: bool,
) -> Result<(), &'static str> {
    if (2..effects_at).any(|i| i != mask_at && r[i] != 0) {
        return Err("bytes beside the mask");
    }
    let rgb = effects_at + DS4_COLOUR;
    if !zero(&r[effects_at..rgb]) {
        return Err("rumble");
    }
    if !colour && !zero(&r[rgb..rgb + 3]) {
        return Err("a colour without its mask bit");
    }
    if !zero(&r[rgb + 3..]) {
        return Err("blink, volumes or other effects");
    }
    Ok(())
}

fn ds5_usb(r: &[u8]) -> Result<(), &'static str> {
    if r.len() != DS5_USB_LEN || r[0] != DS5_USB_EFFECTS {
        return Err("not the DualSense's light report");
    }
    ds5_effects(&r[DS5_USB_EFFECTS_AT..], false)
}

fn ds5_bluetooth(r: &[u8]) -> Result<(), &'static str> {
    if r.len() != BT_LEN || r[0] != DS5_BT_EFFECTS || r[1] != DS5_BT_TAG || r[2] != DS5_BT_MAGIC {
        return Err("not the DualSense's Bluetooth light report");
    }
    let effects_end = DS5_BT_EFFECTS_AT + DS5_EFFECTS_LEN;
    ds5_effects(&r[DS5_BT_EFFECTS_AT..effects_end], true)?;
    if !zero(&r[effects_end..BT_LEN - CRC_LEN]) {
        return Err("bytes after the effects");
    }
    if !sealed(r, HIDP_OUT) {
        return Err("wrong CRC");
    }
    Ok(())
}

/// The DualSense's effects (`DS5EffectsState_t`, from its first byte).
fn ds5_effects(e: &[u8], bluetooth: bool) -> Result<(), &'static str> {
    if e.len() != DS5_EFFECTS_LEN {
        return Err("the effects' length");
    }
    if e[DS5_ENABLE_1] != 0 {
        return Err("rumble or haptics");
    }
    let bits = e[DS5_ENABLE_2];
    let lights = DS5_LED_COLOUR | DS5_PLAYER_LIGHTS | DS5_MIC_LIGHT;
    match bits {
        // SDL's reset of the light state and its switch to the full reports:
        // Bluetooth only, and nothing else in them.
        DS5_LED_RESET | 0 => {
            if !bluetooth {
                return Err("the reset and the switch are for Bluetooth only");
            }
            return if zero(&e[DS5_ENABLE_2 + 1..]) {
                Ok(())
            } else {
                Err("bytes beside the reset or the switch")
            };
        }
        _ if bits & DS5_LED_COLOUR == 0 || bits & !lights != 0 => {
            return Err("enable bits other than the lights");
        }
        _ => {}
    }
    // Rumble, volumes and audio switches; then the trigger effects, enable bits 3,
    // the light animation and brightness.
    if !zero(&e[DS5_ENABLE_2 + 1..DS5_MIC_LIGHT_MODE]) {
        return Err("rumble, volumes or audio");
    }
    if !zero(&e[DS5_MIC_LIGHT_MODE + 1..DS5_PAD_LIGHTS]) {
        return Err("audio, trigger effects or light animations");
    }
    let mode = e[DS5_MIC_LIGHT_MODE];
    if (bits & DS5_MIC_LIGHT == 0 && mode != 0) || mode > DS5_MIC_PULSE {
        return Err("the mute light's mode");
    }
    let players = e[DS5_PAD_LIGHTS];
    let pattern = players == 0 || DS5_PLAYERS.iter().any(|&p| players == p | DS5_INSTANT);
    if (bits & DS5_PLAYER_LIGHTS == 0 && players != 0) || !pattern {
        return Err("the player lights");
    }
    // The colour (the last three bytes) may be anything: its enable bit is set.
    Ok(())
}
