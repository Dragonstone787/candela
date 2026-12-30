//! Lighting on protocol 11 to 13 (4.2): `07` sets and `08` gets a value of one
//! lighting system, named by its channel byte.
//!
//! Each system the probes find is one zone (9.1) showing the board's own effect,
//! with the colour, brightness and speed Candela sets: all in RAM. Stop writes
//! the start values back: colour, speed, brightness (read back until it is where
//! it was, 4.5), and the effect last.

use super::gate::{GET, SET};
use super::port::{Port, Request, UNHANDLED};
use crate::hid_util::HidIo;
use candela_core::{DeviceError, DeviceResult};
use serde::{Deserialize, Serialize};

/// One lighting system of the channel layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum System {
    /// Single-colour backlight: brightness only (its breathing is read, never set).
    Backlight,
    /// RGB light: effect, brightness, speed and colour.
    RgbLight,
    /// RGB matrix: effect, brightness, speed and colour.
    RgbMatrix,
    /// Single-colour LED matrix: effect, brightness and speed.
    LedMatrix,
}

impl System {
    /// In the order section 7 probes them.
    pub(super) const PROBE_ORDER: [System; 4] = [
        System::RgbMatrix,
        System::LedMatrix,
        System::RgbLight,
        System::Backlight,
    ];

    pub(super) fn channel(self) -> u8 {
        match self {
            System::Backlight => 0x01,
            System::RgbLight => 0x02,
            System::RgbMatrix => 0x03,
            System::LedMatrix => 0x05,
        }
    }

    /// The zone's name.
    pub(super) fn name(self) -> &'static str {
        match self {
            System::Backlight => "Backlight",
            System::RgbLight => "RGB light",
            System::RgbMatrix => "RGB matrix",
            System::LedMatrix => "LED matrix",
        }
    }

    /// Its options' keys start with this.
    pub(super) fn key(self) -> &'static str {
        match self {
            System::Backlight => "backlight",
            System::RgbLight => "rgb_light",
            System::RgbMatrix => "rgb_matrix",
            System::LedMatrix => "led_matrix",
        }
    }

    /// It takes a colour (hue and saturation).
    pub(super) fn colour(self) -> bool {
        matches!(self, System::RgbLight | System::RgbMatrix)
    }

    /// It has effects and a speed.
    pub(super) fn effects(self) -> bool {
        !matches!(self, System::Backlight)
    }
}

/// Value numbers (4.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Value {
    Brightness = 0x01,
    /// The effect, or on the backlight, breathing (read only).
    Effect = 0x02,
    Speed = 0x03,
    Colour = 0x04,
}

pub(super) fn get(system: System, value: Value) -> Request {
    Request::channel(GET, system.channel(), value as u8, &[])
}

pub(super) fn set(system: System, value: Value, bytes: &[u8]) -> Request {
    Request::channel(SET, system.channel(), value as u8, bytes)
}

/// Step 7 of Open: the systems the board has built in. A get comes back with 08
/// in byte 0 from a system that is there, FF from one that isn't.
pub(super) fn probe<I: HidIo>(port: &mut Port<I>) -> DeviceResult<Vec<System>> {
    let mut found = Vec::new();
    for system in System::PROBE_ORDER {
        if port.ask(&get(system, Value::Brightness))?[0] != UNHANDLED {
            found.push(system);
        }
    }
    Ok(found)
}

/// Reads one value: byte 3, and byte 4 for the colour.
fn read<I: HidIo>(port: &mut Port<I>, system: System, value: Value) -> DeviceResult<[u8; 2]> {
    let reply = port.ask(&get(system, value))?;
    if reply[0] == UNHANDLED {
        return Err(DeviceError::Protocol(format!(
            "the {} stopped answering its {value:?} read",
            system.name()
        )));
    }
    Ok([reply[3], reply[4]])
}

/// What a system showed when Candela took it over (Start, step 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Start {
    /// 0: off. On the backlight, which has no effect: 0.
    pub effect: u8,
    /// The VIA value 0 to 255, as read.
    pub brightness: u8,
    pub speed: u8,
    /// Hue and saturation.
    pub colour: [u8; 2],
}

/// Start, step 1: effect, brightness, speed and colour, as far as the system has
/// them.
pub(super) fn read_start<I: HidIo>(port: &mut Port<I>, system: System) -> DeviceResult<Start> {
    let effect = if system.effects() {
        read(port, system, Value::Effect)?[0]
    } else {
        0
    };
    let brightness = read(port, system, Value::Brightness)?[0];
    let speed = if system.effects() {
        read(port, system, Value::Speed)?[0]
    } else {
        0
    };
    let colour = if system.colour() {
        read(port, system, Value::Colour)?
    } else {
        [0, 0]
    };
    Ok(Start {
        effect,
        brightness,
        speed,
        colour,
    })
}

/// Whether the backlight breathes (`08 01 02`): only read, since its set writes
/// EEPROM (section 11).
pub(super) fn backlight_breathes<I: HidIo>(port: &mut Port<I>) -> DeviceResult<bool> {
    Ok(read(port, System::Backlight, Value::Effect)?[0] != 0)
}

/// Step 8 of Open: the number of effects, while the system is on. `07 cc 02 FF`
/// selects the last effect (the board clamps the number), whose number `08 cc
/// 02` reads back. It changes the effect in RAM, so the caller sets its own
/// effect after.
pub(super) fn count_effects<I: HidIo>(port: &mut Port<I>, system: System) -> DeviceResult<u8> {
    port.ask(&set(system, Value::Effect, &[0xFF]))?;
    Ok(read(port, system, Value::Effect)?[0])
}

/// Sets one value and reads its echo.
pub(super) fn write<I: HidIo>(
    port: &mut Port<I>,
    system: System,
    value: Value,
    bytes: &[u8],
) -> DeviceResult<()> {
    port.ask(&set(system, value, bytes)).map(|_| ())
}

/// Stop: the start values back, in section 7's order: colour, speed, brightness,
/// the effect last. Each step is tried even when one before failed; the first
/// error is returned.
pub(super) fn put_back<I: HidIo>(
    port: &mut Port<I>,
    system: System,
    start: &Start,
) -> DeviceResult<()> {
    let mut first_error = None;
    let mut note = |r: DeviceResult<()>| {
        if let Err(e) = r {
            first_error.get_or_insert(e);
        }
    };
    if system.colour() {
        note(write(port, system, Value::Colour, &start.colour));
    }
    if system.effects() {
        note(write(port, system, Value::Speed, &[start.speed]));
    }
    note(put_brightness_back(port, system, start.brightness));
    if system.effects() {
        note(write(port, system, Value::Effect, &[start.effect]));
    }
    first_error.map_or(Ok(()), Err)
}

/// The read-back method of 4.5: writing the value read usually stores one step
/// less, so write it, read it again, and while the read is still lower than at
/// start (and the value below 255), write one more.
pub(super) fn put_brightness_back<I: HidIo>(
    port: &mut Port<I>,
    system: System,
    read_at_start: u8,
) -> DeviceResult<()> {
    let mut value = read_at_start;
    loop {
        write(port, system, Value::Brightness, &[value])?;
        let now = read(port, system, Value::Brightness)?[0];
        if now >= read_at_start || value == u8::MAX {
            return Ok(());
        }
        value += 1;
    }
}
