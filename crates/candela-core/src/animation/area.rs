//! Where on the desk a track draws: a list of parts, and a light belongs to the area
//! when it is in any of them. Within a part everything it gives must hold, so
//! `{"kinds": ["keyboard"], "box": [0, 0, 0.5, 1]}` is the left half of every keyboard.

use super::Light;
use crate::device::DeviceKind;
use serde::{Deserialize, Serialize};

/// Most parts in an area.
pub const MAX_PARTS: usize = 16;
/// Most keys, kinds, devices and LED ranges in one part.
pub const MAX_KEYS: usize = 256;
pub const MAX_KINDS: usize = 16;
pub const MAX_DEVICES: usize = 128;
pub const MAX_RANGES: usize = 256;

/// The parts of an area; empty is nowhere, a part that gives nothing is everything.
pub type Area = Vec<AreaPart>;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AreaPart {
    /// Places on a keyboard as [`crate::keys::place_of`] names them (`KeyW`): the same
    /// keys on every keyboard.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keys: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kinds: Option<Vec<DeviceKind>>,
    /// Device ids.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub devices: Option<Vec<String>>,
    /// `[first, last]` LEDs of the one device in `devices`, in its output order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leds: Option<Vec<[u32; 2]>>,
    /// `[left, top, right, bottom]` of each device, 0 to 1, in the device's own space.
    #[serde(default, rename = "box", skip_serializing_if = "Option::is_none")]
    pub bounds: Option<[f32; 4]>,
}

impl AreaPart {
    /// Whether the light is in this part. `at` is where it is in its device, 0 to 1.
    pub fn holds(&self, light: &Light, at: [f32; 2]) -> bool {
        let keys = self.keys.as_ref().is_none_or(|keys| light.key.is_some_and(|k| keys.iter().any(|x| x == k)));
        let kinds = self.kinds.as_ref().is_none_or(|kinds| light.kind.is_some_and(|k| kinds.contains(&k)));
        let devices = self.devices.as_ref().is_none_or(|ids| ids.iter().any(|x| x == light.device));
        let leds = self.leds.as_ref().is_none_or(|r| r.iter().any(|[first, last]| (*first..=*last).contains(&light.led)));
        let inside = self.bounds.is_none_or(|[l, t, r, b]| (l..=r).contains(&at[0]) && (t..=b).contains(&at[1]));
        keys && kinds && devices && leds && inside
    }

    pub fn validate(&self) -> Result<(), String> {
        let at_most = |n: usize, most: usize, what: &str| {
            if n > most { Err(format!("{n} {what}, at most {most}")) } else { Ok(()) }
        };
        at_most(self.keys.as_ref().map_or(0, Vec::len), MAX_KEYS, "keys")?;
        at_most(self.kinds.as_ref().map_or(0, Vec::len), MAX_KINDS, "kinds of device")?;
        at_most(self.devices.as_ref().map_or(0, Vec::len), MAX_DEVICES, "devices")?;
        if let Some(ranges) = &self.leds {
            at_most(ranges.len(), MAX_RANGES, "LED ranges")?;
            if self.devices.as_ref().map_or(0, Vec::len) != 1 {
                return Err("LEDs can only be given with exactly one device".into());
            }
            if ranges.iter().any(|[first, last]| first > last) {
                return Err("an LED range ends before it starts".into());
            }
        }
        if let Some(keys) = &self.keys
            && let Some(k) = keys.iter().find(|k| k.is_empty() || k.len() > 64)
        {
            return Err(format!("{k:?} is no key"));
        }
        if let Some([l, t, r, b]) = self.bounds {
            let fine = [l, t, r, b].iter().all(|v| (0.0..=1.0).contains(v)) && l <= r && t <= b;
            if !fine {
                return Err("the box must lie within 0 and 1, left before right and top before bottom".into());
            }
        }
        Ok(())
    }
}

/// Checks an area as a track or the library holds it.
pub fn validate(area: &[AreaPart]) -> Result<(), String> {
    if area.is_empty() || area.len() > MAX_PARTS {
        return Err(format!("an area has 1 to {MAX_PARTS} parts, this one {}", area.len()));
    }
    for (i, part) in area.iter().enumerate() {
        part.validate().map_err(|e| format!("part {}: {e}", i + 1))?;
    }
    Ok(())
}
