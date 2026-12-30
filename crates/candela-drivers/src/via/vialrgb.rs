//! VialRGB (4.4): Vial's RGB matrix control, sub-commands 40 to 44 inside `07`
//! and `08`, with 16-bit numbers low byte first. Its direct effect (id 1) takes
//! every LED's hue, saturation and brightness from the host, nine LEDs per
//! request; brightness is the raw value, 0 to the board's ceiling.

use super::gate::{GET, MAX_DIRECT_LEDS, SET};
use super::port::{Port, Reply, Request, UNHANDLED};
use crate::hid_util::HidIo;
use candela_core::{DeviceError, DeviceResult};
use serde::{Deserialize, Serialize};

const INFO: u8 = 0x40;
const MODE: u8 = 0x41;
const EFFECTS: u8 = 0x42;
const LED_COUNT: u8 = 0x43;
const LED: u8 = 0x44;
/// The direct-colours set (`07 42`).
const DIRECT: u8 = 0x42;

/// Off.
pub(super) const OFF: u16 = 0;
/// The direct effect: colours from the host, per LED.
pub(super) const DIRECT_EFFECT: u16 = 1;
/// One colour for the whole board.
pub(super) const ONE_COLOUR: u16 = 2;
/// The only VialRGB version described.
pub(super) const VERSION: u16 = 1;
/// Pages of the effect list read at most (15 ids each).
const MAX_PAGES: usize = 64;
/// The LED positions that can be read: the firmware looks only at the low byte
/// of the index (4.4).
pub(super) const POSITIONS_MAX: usize = 256;
/// LEDs Candela drives at most; a count above this is taken as a misreading.
pub(super) const MAX_LEDS: u16 = 1024;

fn reply<I: HidIo>(port: &mut Port<I>, req: &Request) -> DeviceResult<Reply> {
    let r = port.ask(req)?;
    if r[0] == UNHANDLED {
        return Err(DeviceError::Protocol(format!(
            "the board didn't handle VialRGB's {:02X} {:02X}",
            req.bytes[0], req.bytes[1]
        )));
    }
    Ok(r)
}

/// The info read: VialRGB version and brightness ceiling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Info {
    pub version: u16,
    pub ceiling: u8,
}

pub(super) fn read_info<I: HidIo>(port: &mut Port<I>) -> DeviceResult<Info> {
    let r = reply(port, &Request::short(GET, INFO, &[]))?;
    Ok(Info {
        version: u16::from_le_bytes([r[2], r[3]]),
        ceiling: r[4],
    })
}

/// The supported effect ids: asked from 0, then from the last id received, until
/// a reply's list ends in FF FF. The ids must rise.
pub(super) fn read_effects<I: HidIo>(port: &mut Port<I>) -> DeviceResult<Vec<u16>> {
    let mut ids = Vec::new();
    let mut after = 0u16;
    for _ in 0..MAX_PAGES {
        let r = reply(port, &Request::short(GET, EFFECTS, &after.to_le_bytes()))?;
        for pair in r[2..].chunks_exact(2) {
            let id = u16::from_le_bytes([pair[0], pair[1]]);
            if id == u16::MAX {
                return Ok(ids);
            }
            if id <= after {
                return Err(DeviceError::Protocol(format!(
                    "VialRGB's effect list goes from {after} to {id}, not upwards"
                )));
            }
            ids.push(id);
            after = id;
        }
    }
    Err(DeviceError::Protocol(
        "VialRGB's effect list doesn't end".into(),
    ))
}

/// The number of LEDs (only with the direct effect).
pub(super) fn read_led_count<I: HidIo>(port: &mut Port<I>) -> DeviceResult<u16> {
    let r = reply(port, &Request::short(GET, LED_COUNT, &[]))?;
    Ok(u16::from_le_bytes([r[2], r[3]]))
}

/// Where one LED sits (9.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Led {
    /// 0 (left edge of the key area) to 224 (right edge).
    pub x: u8,
    /// 0 (top) to 64 (bottom).
    pub y: u8,
    /// Bits: 01 modifier, 02 underglow, 04 key light, 08 indicator.
    pub flags: u8,
    /// The key above it, FF FF for none.
    pub row: u8,
    pub col: u8,
}

/// One LED's position. The reply writes x over the index, so the index is the
/// caller's to keep.
pub(super) fn read_led<I: HidIo>(port: &mut Port<I>, index: u8) -> DeviceResult<Led> {
    let r = reply(port, &Request::short(GET, LED, &[index]))?;
    Ok(Led {
        x: r[2],
        y: r[3],
        flags: r[4],
        row: r[5],
        col: r[6],
    })
}

impl Led {
    /// Its place in the zone's unit box: x over 224, y over 64.
    pub(super) fn point(&self) -> [f32; 2] {
        [
            (f32::from(self.x) / 224.0).clamp(0.0, 1.0),
            (f32::from(self.y) / 64.0).clamp(0.0, 1.0),
        ]
    }

    /// A name for the LED: its key's place, or what it is.
    pub(super) fn name(&self, index: usize) -> String {
        if (self.row, self.col) != (0xFF, 0xFF) {
            format!("Key row {}, column {}", self.row, self.col)
        } else if self.flags & 0x02 != 0 {
            format!("Underglow {index}")
        } else if self.flags & 0x08 != 0 {
            format!("Indicator {index}")
        } else {
            format!("LED {index}")
        }
    }
}

/// An effect with its speed and colour, as `08 41` reads it and `07 41` sets it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Mode {
    pub effect: u16,
    pub speed: u8,
    /// Hue, saturation and raw brightness (0 to the ceiling).
    pub hsv: [u8; 3],
}

pub(super) fn read_mode<I: HidIo>(port: &mut Port<I>) -> DeviceResult<Mode> {
    let r = reply(port, &Request::short(GET, MODE, &[]))?;
    Ok(Mode {
        effect: u16::from_le_bytes([r[2], r[3]]),
        speed: r[4],
        hsv: [r[5], r[6], r[7]],
    })
}

pub(super) fn mode_request(mode: &Mode) -> Request {
    let [lo, hi] = mode.effect.to_le_bytes();
    let [h, s, v] = mode.hsv;
    Request::short(SET, MODE, &[lo, hi, mode.speed, h, s, v])
}

/// `07 41`: effect, speed and colour at once, in RAM.
pub(super) fn set_mode<I: HidIo>(port: &mut Port<I>, mode: &Mode) -> DeviceResult<()> {
    port.ask(&mode_request(mode)).map(|_| ())
}

/// `07 42`: the colours of `colours.len()` LEDs (1 to 9) from LED `first`.
pub(super) fn direct_request(first: u16, colours: &[[u8; 3]]) -> Request {
    debug_assert!(!colours.is_empty() && colours.len() <= MAX_DIRECT_LEDS);
    let [lo, hi] = first.to_le_bytes();
    let mut bytes = vec![lo, hi, colours.len() as u8];
    for c in colours {
        bytes.extend_from_slice(c);
    }
    Request::short(SET, DIRECT, &bytes)
}

/// Candela's brightness `v` (0 to 255) on the board's scale (Each frame, step 2):
/// `v × ceiling / 255`, so the firmware never has to cut it.
pub(super) fn scale(v: u8, ceiling: u8) -> u8 {
    (u16::from(v) * u16::from(ceiling) / 255) as u8
}

/// The requests a frame needs (Each frame, steps 3 and 4): every run of
/// consecutive changed LEDs, cut into pieces of at most nine from its start.
/// `(first, count)` each.
pub(super) fn runs(changed: &[bool]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < changed.len() {
        if !changed[i] {
            i += 1;
            continue;
        }
        let start = i;
        while i < changed.len() && changed[i] && i - start < MAX_DIRECT_LEDS {
            i += 1;
        }
        out.push((start, i - start));
    }
    out
}
