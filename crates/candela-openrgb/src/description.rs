//! Controller descriptions: what OpenRGB sends in reply to a controller-data
//! request, and the mode block of an update-mode request.
//!
//! The layouts, in order. `[n]` marks a field that only exists from protocol `n`
//! on, `[<n]` one that only exists before it. Integers are little-endian; a
//! string is a `u16` length (counting the NUL), the bytes and a NUL.
//!
//! ```text
//! controller: i32 device type, string name, [1] string vendor,
//!             string description, string version, string serial, string location,
//!             u16 mode count, i32 active mode, modes,
//!             u16 zone count, zones,
//!             u16 LED count, LEDs,
//!             u16 colour count, u32 colours,
//!             [5] u16 LED display-name count, strings, [5] u32 controller flags,
//!             [6] string display name, [6] u32-length string configuration (JSON)
//! mode:       string name, [<6] i32 value, u32 flags, u32 speed min, u32 speed max,
//!             [3] u32 brightness min, [3] u32 brightness max,
//!             u32 colours min, u32 colours max, u32 speed, [3] u32 brightness,
//!             u32 direction, u32 colour mode, u16 colour count, u32 colours
//! zone:       string name, u32 type, u32 LEDs min, u32 LEDs max, u32 LED count,
//!             u16 matrix size in bytes (0: none), matrix,
//!             [4] u16 segment count, segments, [5] u32 zone flags,
//!             [6] i32 active zone mode, [6] u16 zone mode count, [6] modes,
//!             [6] string display name
//! matrix:     u32 height, u32 width, u32 cells (LED index in the zone, or 0xFFFFFFFF)
//! segment:    string name, u32 type, u32 start, u32 LED count,
//!             [6] u16 matrix size, [6] matrix, [6] u32 flags
//! LED:        string name, [<6] u32 value
//! ```
//!
//! Colours are `u32` with red in the lowest byte: `r | g << 8 | b << 16`.

use crate::wire::{PutLe, Reader, WireError};

/// Mode flag bits.
pub(crate) mod mode_flag {
    #[cfg(test)]
    pub const HAS_PER_LED_COLOR: u32 = 1 << 5;
    #[cfg(test)]
    pub const HAS_MODE_SPECIFIC_COLOR: u32 = 1 << 6;
    /// The device stores mode changes in its own memory.
    pub const AUTOMATIC_SAVE: u32 = 1 << 9;
    /// Diagonal directions, new in protocol 6 (hidden from older clients).
    #[cfg(test)]
    pub const HAS_DIRECTION_DIAG: u32 = 1 << 11;
}

/// Mode colour selections.
pub(crate) mod color_mode {
    #[cfg(test)]
    pub const NONE: u32 = 0;
    pub const PER_LED: u32 = 1;
    pub const MODE_SPECIFIC: u32 = 2;
}

/// Zone types. Types above `MATRIX` are new in protocol 6.
pub(crate) mod zone_type {
    pub const SINGLE: u32 = 0;
    pub const LINEAR: u32 = 1;
    pub const MATRIX: u32 = 2;
    pub const LINEAR_LOOP: u32 = 3;
    pub const MATRIX_LOOP_X: u32 = 4;
    pub const MATRIX_LOOP_Y: u32 = 5;
    pub const SEGMENTED: u32 = 6;
}

/// Zone flag bits (protocol 5).
pub(crate) mod zone_flag {
    /// The size only matters for hardware effects; per-LED modes see one LED.
    pub const RESIZE_EFFECTS_ONLY: u32 = 1 << 0;
    /// OpenRGB accepts resize requests for the zone.
    #[cfg(test)]
    pub const RESIZABLE: u32 = 1 << 1;
    /// The user renamed the zone in OpenRGB (use the display name).
    pub const RENAMED: u32 = 1 << 13;
}

/// Controller flag bits (protocol 5).
pub(crate) mod controller_flag {
    /// Hidden by the user in OpenRGB.
    pub const HIDDEN: u32 = 1 << 3;
    /// The user renamed the controller in OpenRGB (use the display name).
    pub const RENAMED: u32 = 1 << 24;
}

/// Matrix cell without an LED.
pub(crate) const NO_LED: u32 = u32::MAX;

/// A controller as OpenRGB describes it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ControllerDescription {
    pub device_type: i32,
    pub name: String,
    /// Empty on protocol 0.
    pub vendor: String,
    pub description: String,
    /// Firmware or driver version.
    pub version: String,
    pub serial: String,
    pub location: String,
    pub active_mode: i32,
    pub modes: Vec<Mode>,
    pub zones: Vec<Zone>,
    pub leds: Vec<Led>,
    /// The colour buffer: one entry per LED that takes a colour.
    pub colors: Vec<u32>,
    /// Protocol 5.
    pub led_display_names: Vec<String>,
    /// Protocol 5.
    pub flags: u32,
    /// Protocol 6.
    pub display_name: String,
    /// Device-specific configuration JSON (protocol 6). Kept only for round trips.
    pub configuration: String,
}

/// One lighting mode (Direct, Static, Breathing, ...).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Mode {
    pub name: String,
    /// Device-specific value; not sent from protocol 6 on.
    pub value: i32,
    pub flags: u32,
    pub speed_min: u32,
    pub speed_max: u32,
    /// Protocol 3.
    pub brightness_min: u32,
    /// Protocol 3.
    pub brightness_max: u32,
    pub colors_min: u32,
    pub colors_max: u32,
    pub speed: u32,
    /// Protocol 3.
    pub brightness: u32,
    pub direction: u32,
    pub color_mode: u32,
    pub colors: Vec<u32>,
}

/// One zone of a controller.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Zone {
    pub name: String,
    pub zone_type: u32,
    pub leds_min: u32,
    pub leds_max: u32,
    pub leds_count: u32,
    pub matrix: Option<MatrixMap>,
    /// Protocol 4.
    pub segments: Vec<Segment>,
    /// Protocol 5.
    pub flags: u32,
    /// Protocol 6; -1 when the zone follows the controller's mode.
    pub active_mode: i32,
    /// Protocol 6.
    pub modes: Vec<Mode>,
    /// Protocol 6.
    pub display_name: String,
}

/// A zone or segment's grid: `map[row * width + col]` is a zone-relative LED index
/// or [`NO_LED`].
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MatrixMap {
    pub height: u32,
    pub width: u32,
    pub map: Vec<u32>,
}

/// A named run of LEDs inside a zone (protocol 4).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Segment {
    pub name: String,
    pub segment_type: u32,
    pub start: u32,
    pub leds_count: u32,
    /// Protocol 6.
    pub matrix: Option<MatrixMap>,
    /// Protocol 6.
    pub flags: u32,
}

/// One LED.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Led {
    pub name: String,
    /// Device-specific value; not sent from protocol 6 on.
    pub value: u32,
}

/// Reads `count` items with `read_one`. Every item takes at least one byte, so the
/// count cannot make us allocate more than the packet holds.
fn read_list<T>(
    r: &mut Reader<'_>,
    count: usize,
    mut read_one: impl FnMut(&mut Reader<'_>) -> Result<T, WireError>,
) -> Result<Vec<T>, WireError> {
    let mut items = Vec::with_capacity(count.min(r.remaining()));
    for _ in 0..count {
        items.push(read_one(r)?);
    }
    Ok(items)
}

impl ControllerDescription {
    /// Parses the payload of a controller-data reply: a `u32` holding the payload
    /// size, then the description. Every byte must be accounted for, so a server
    /// speaking a different layout is caught here rather than mis-read.
    pub(crate) fn from_reply(payload: &[u8], protocol: u32) -> Result<Self, WireError> {
        let mut r = Reader::new(payload);
        let size = r.u32("controller data size")?;
        if size as usize != payload.len() {
            return Err(WireError::Invalid(format!(
                "controller data says it is {size} bytes but the packet carries {}",
                payload.len()
            )));
        }
        let d = Self::read(&mut r, protocol)?;
        r.finish("controller description")?;
        // Colour counts are u16 on the wire: zones can't hold more LEDs than that.
        let leds: u64 = d.zones.iter().map(|z| z.color_count() as u64).sum();
        if leds > u64::from(u16::MAX) {
            return Err(WireError::Invalid(format!(
                "zones claim {leds} LEDs, more than the protocol can address"
            )));
        }
        Ok(d)
    }

    fn read(r: &mut Reader<'_>, protocol: u32) -> Result<Self, WireError> {
        let device_type = r.i32("device type")?;
        let name = r.string16("controller name")?;
        let vendor = if protocol >= 1 {
            r.string16("vendor")?
        } else {
            String::new()
        };
        let description = r.string16("description")?;
        let version = r.string16("version")?;
        let serial = r.string16("serial")?;
        let location = r.string16("location")?;
        let mode_count = r.u16("mode count")? as usize;
        let active_mode = r.i32("active mode")?;
        let modes = read_list(r, mode_count, |r| Mode::read(r, protocol))?;
        let zone_count = r.u16("zone count")? as usize;
        let zones = read_list(r, zone_count, |r| Zone::read(r, protocol))?;
        let led_count = r.u16("LED count")? as usize;
        let leds = read_list(r, led_count, |r| Led::read(r, protocol))?;
        let color_count = r.u16("colour count")? as usize;
        let colors = read_list(r, color_count, |r| r.u32("colour"))?;
        let (led_display_names, flags) = if protocol >= 5 {
            let n = r.u16("LED display name count")? as usize;
            let names = read_list(r, n, |r| r.string16("LED display name"))?;
            (names, r.u32("controller flags")?)
        } else {
            (Vec::new(), 0)
        };
        let (display_name, configuration) = if protocol >= 6 {
            (
                r.string16("display name")?,
                r.string32("device configuration")?,
            )
        } else {
            (String::new(), String::new())
        };
        Ok(Self {
            device_type,
            name,
            vendor,
            description,
            version,
            serial,
            location,
            active_mode,
            modes,
            zones,
            leds,
            colors,
            led_display_names,
            flags,
            display_name,
            configuration,
        })
    }
}

impl Mode {
    pub(crate) fn read(r: &mut Reader<'_>, protocol: u32) -> Result<Self, WireError> {
        let name = r.string16("mode name")?;
        let value = if protocol < 6 {
            r.i32("mode value")?
        } else {
            0
        };
        let flags = r.u32("mode flags")?;
        let speed_min = r.u32("mode speed min")?;
        let speed_max = r.u32("mode speed max")?;
        let (brightness_min, brightness_max) = if protocol >= 3 {
            (r.u32("mode brightness min")?, r.u32("mode brightness max")?)
        } else {
            (0, 0)
        };
        let colors_min = r.u32("mode colours min")?;
        let colors_max = r.u32("mode colours max")?;
        let speed = r.u32("mode speed")?;
        let brightness = if protocol >= 3 {
            r.u32("mode brightness")?
        } else {
            0
        };
        let direction = r.u32("mode direction")?;
        let color_mode = r.u32("mode colour mode")?;
        let n = r.u16("mode colour count")? as usize;
        let colors = read_list(r, n, |r| r.u32("mode colour"))?;
        Ok(Self {
            name,
            value,
            flags,
            speed_min,
            speed_max,
            brightness_min,
            brightness_max,
            colors_min,
            colors_max,
            speed,
            brightness,
            direction,
            color_mode,
            colors,
        })
    }

    /// Appends the mode in the layout of `protocol`, as an update-mode request
    /// carries it. Fields the protocol lacks are left out.
    pub(crate) fn write(&self, protocol: u32, out: &mut Vec<u8>) {
        out.put_str16(&self.name);
        if protocol < 6 {
            out.put_i32(self.value);
        }
        out.put_u32(self.flags);
        out.put_u32(self.speed_min);
        out.put_u32(self.speed_max);
        if protocol >= 3 {
            out.put_u32(self.brightness_min);
            out.put_u32(self.brightness_max);
        }
        out.put_u32(self.colors_min);
        out.put_u32(self.colors_max);
        out.put_u32(self.speed);
        if protocol >= 3 {
            out.put_u32(self.brightness);
        }
        out.put_u32(self.direction);
        out.put_u32(self.color_mode);
        let n = self.colors.len().min(u16::MAX as usize);
        out.put_u16(n as u16);
        for &c in &self.colors[..n] {
            out.put_u32(c);
        }
    }

    /// Whether this mode shows the per-LED colour buffer.
    pub(crate) fn shows_led_colors(&self) -> bool {
        self.color_mode == color_mode::PER_LED
    }
}

impl Zone {
    /// How many colours the zone takes. Like OpenRGB, a zone whose size only
    /// matters for hardware effects counts as at most one LED in per-LED modes.
    pub(crate) fn color_count(&self) -> usize {
        let n = self.leds_count as usize;
        if self.flags & zone_flag::RESIZE_EFFECTS_ONLY != 0 {
            n.min(1)
        } else {
            n
        }
    }

    fn read(r: &mut Reader<'_>, protocol: u32) -> Result<Self, WireError> {
        let name = r.string16("zone name")?;
        let zone_type = r.u32("zone type")?;
        let leds_min = r.u32("zone LEDs min")?;
        let leds_max = r.u32("zone LEDs max")?;
        let leds_count = r.u32("zone LED count")?;
        // Like OpenRGB, only use the size to see whether a matrix follows: it is a
        // u16 and wraps for very large maps, while height and width are exact.
        let matrix_size = r.u16("zone matrix size")?;
        let matrix = if matrix_size > 0 {
            Some(MatrixMap::read(r)?)
        } else {
            None
        };
        let segments = if protocol >= 4 {
            let n = r.u16("segment count")? as usize;
            read_list(r, n, |r| Segment::read(r, protocol))?
        } else {
            Vec::new()
        };
        let flags = if protocol >= 5 {
            r.u32("zone flags")?
        } else {
            0
        };
        let (active_mode, modes, display_name) = if protocol >= 6 {
            let active = r.i32("zone active mode")?;
            let n = r.u16("zone mode count")? as usize;
            let modes = read_list(r, n, |r| Mode::read(r, protocol))?;
            (active, modes, r.string16("zone display name")?)
        } else {
            (-1, Vec::new(), String::new())
        };
        Ok(Self {
            name,
            zone_type,
            leds_min,
            leds_max,
            leds_count,
            matrix,
            segments,
            flags,
            active_mode,
            modes,
            display_name,
        })
    }
}

impl MatrixMap {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        let height = r.u32("matrix height")?;
        let width = r.u32("matrix width")?;
        let cells = u64::from(height) * u64::from(width);
        // Check against the data before allocating: the dimensions are untrusted.
        if cells.saturating_mul(4) > r.remaining() as u64 {
            return Err(WireError::Truncated("matrix map"));
        }
        let map = read_list(r, cells as usize, |r| r.u32("matrix cell"))?;
        Ok(Self { height, width, map })
    }
}

impl Segment {
    fn read(r: &mut Reader<'_>, protocol: u32) -> Result<Self, WireError> {
        let name = r.string16("segment name")?;
        let segment_type = r.u32("segment type")?;
        let start = r.u32("segment start")?;
        let leds_count = r.u32("segment LED count")?;
        let (matrix, flags) = if protocol >= 6 {
            let size = r.u16("segment matrix size")?;
            let matrix = if size > 0 {
                Some(MatrixMap::read(r)?)
            } else {
                None
            };
            (matrix, r.u32("segment flags")?)
        } else {
            (None, 0)
        };
        Ok(Self {
            name,
            segment_type,
            start,
            leds_count,
            matrix,
            flags,
        })
    }
}

impl Led {
    fn read(r: &mut Reader<'_>, protocol: u32) -> Result<Self, WireError> {
        let name = r.string16("LED name")?;
        let value = if protocol < 6 { r.u32("LED value")? } else { 0 };
        Ok(Self { name, value })
    }
}

/// Server-side encoding, used by the fake OpenRGB server in tests. It applies the
/// same down-conversions a real server makes for older clients.
#[cfg(test)]
pub(crate) mod encode {
    use super::*;

    impl ControllerDescription {
        /// The payload of a controller-data reply for a client on `protocol`.
        pub(crate) fn reply_payload(&self, protocol: u32) -> Vec<u8> {
            let mut body = Vec::new();
            self.write(protocol, &mut body);
            let mut out = Vec::with_capacity(body.len() + 4);
            out.put_u32(body.len() as u32 + 4);
            out.extend_from_slice(&body);
            out
        }

        pub(crate) fn write(&self, protocol: u32, out: &mut Vec<u8>) {
            out.put_i32(self.device_type);
            out.put_str16(&self.name);
            if protocol >= 1 {
                out.put_str16(&self.vendor);
            }
            out.put_str16(&self.description);
            out.put_str16(&self.version);
            out.put_str16(&self.serial);
            out.put_str16(&self.location);
            out.put_u16(self.modes.len() as u16);
            out.put_i32(self.active_mode);
            for m in &self.modes {
                server_mode(m, protocol).write(protocol, out);
            }
            out.put_u16(self.zones.len() as u16);
            for z in &self.zones {
                z.write(protocol, out);
            }
            out.put_u16(self.leds.len() as u16);
            for l in &self.leds {
                out.put_str16(&l.name);
                if protocol < 6 {
                    out.put_u32(l.value);
                }
            }
            out.put_u16(self.colors.len() as u16);
            for &c in &self.colors {
                out.put_u32(c);
            }
            if protocol >= 5 {
                out.put_u16(self.led_display_names.len() as u16);
                for n in &self.led_display_names {
                    out.put_str16(n);
                }
                out.put_u32(self.flags);
            }
            if protocol >= 6 {
                out.put_str16(&self.display_name);
                out.put_u32(self.configuration.len() as u32 + 1);
                out.extend_from_slice(self.configuration.as_bytes());
                out.push(0);
            }
        }
    }

    /// What a server sends older clients for a mode: no diagonal flag or directions.
    fn server_mode(m: &Mode, protocol: u32) -> Mode {
        let mut m = m.clone();
        if protocol < 6 {
            m.flags &= !mode_flag::HAS_DIRECTION_DIAG;
            if m.direction > 5 {
                m.direction = 0;
            }
        }
        m
    }

    impl Zone {
        fn write(&self, protocol: u32, out: &mut Vec<u8>) {
            out.put_str16(&self.name);
            let zone_type = match self.zone_type {
                zone_type::LINEAR_LOOP | zone_type::SEGMENTED if protocol < 6 => zone_type::LINEAR,
                zone_type::MATRIX_LOOP_X | zone_type::MATRIX_LOOP_Y if protocol < 6 => {
                    zone_type::MATRIX
                }
                t => t,
            };
            out.put_u32(zone_type);
            if self.flags & zone_flag::RESIZE_EFFECTS_ONLY != 0 && protocol < 5 {
                // Old clients see an effects-only zone as one fixed LED.
                let n = u32::from(self.leds_count > 0);
                out.put_u32(n);
                out.put_u32(n);
                out.put_u32(n);
            } else {
                out.put_u32(self.leds_min);
                out.put_u32(self.leds_max);
                out.put_u32(self.leds_count);
            }
            write_matrix(self.matrix.as_ref(), out);
            if protocol >= 4 {
                out.put_u16(self.segments.len() as u16);
                for s in &self.segments {
                    out.put_str16(&s.name);
                    out.put_u32(s.segment_type);
                    out.put_u32(s.start);
                    out.put_u32(s.leds_count);
                    if protocol >= 6 {
                        write_matrix(s.matrix.as_ref(), out);
                        out.put_u32(s.flags);
                    }
                }
            }
            if protocol >= 5 {
                out.put_u32(self.flags);
            }
            if protocol >= 6 {
                out.put_i32(self.active_mode);
                out.put_u16(self.modes.len() as u16);
                for m in &self.modes {
                    m.write(protocol, out);
                }
                out.put_str16(&self.display_name);
            }
        }
    }

    /// A `u16` byte size, then height, width and cells; size 0 and nothing else
    /// when there is no matrix.
    fn write_matrix(m: Option<&MatrixMap>, out: &mut Vec<u8>) {
        match m {
            Some(m) => {
                out.put_u16((8 + 4 * m.map.len()) as u16);
                out.put_u32(m.height);
                out.put_u32(m.width);
                for &c in &m.map {
                    out.put_u32(c);
                }
            }
            None => out.put_u16(0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rich_mode(name: &str) -> Mode {
        Mode {
            name: name.into(),
            value: 0x21,
            flags: mode_flag::HAS_PER_LED_COLOR | mode_flag::HAS_MODE_SPECIFIC_COLOR | 1,
            speed_min: 1,
            speed_max: 5,
            brightness_min: 0,
            brightness_max: 100,
            colors_min: 1,
            colors_max: 2,
            speed: 3,
            brightness: 80,
            direction: 1,
            color_mode: color_mode::MODE_SPECIFIC,
            colors: vec![0x0000ff, 0x00ff00],
        }
    }

    /// A controller that uses every optional field, valid for every protocol.
    fn rich_controller() -> ControllerDescription {
        ControllerDescription {
            device_type: 5,
            name: "Test Keyboard".into(),
            vendor: "Vendor".into(),
            description: "A keyboard".into(),
            version: "1.2.3".into(),
            serial: "SN123".into(),
            location: "HID: /dev/hidraw7".into(),
            active_mode: 1,
            modes: vec![
                Mode {
                    name: "Direct".into(),
                    flags: mode_flag::HAS_PER_LED_COLOR,
                    color_mode: color_mode::PER_LED,
                    ..Mode::default()
                },
                rich_mode("Wave"),
            ],
            zones: vec![
                Zone {
                    name: "Keys".into(),
                    zone_type: zone_type::MATRIX,
                    leds_min: 3,
                    leds_max: 3,
                    leds_count: 3,
                    matrix: Some(MatrixMap {
                        height: 2,
                        width: 2,
                        map: vec![0, 1, NO_LED, 2],
                    }),
                    segments: vec![Segment {
                        name: "Row 1".into(),
                        segment_type: zone_type::LINEAR,
                        start: 0,
                        leds_count: 2,
                        matrix: None,
                        flags: 0,
                    }],
                    flags: zone_flag::RENAMED,
                    active_mode: -1,
                    modes: vec![],
                    display_name: "Keys!".into(),
                },
                Zone {
                    name: "Strip".into(),
                    zone_type: zone_type::LINEAR,
                    leds_min: 0,
                    leds_max: 40,
                    leds_count: 2,
                    matrix: None,
                    segments: vec![],
                    flags: zone_flag::RESIZABLE,
                    active_mode: -1,
                    modes: vec![],
                    display_name: String::new(),
                },
            ],
            leds: (0..5)
                .map(|i| Led {
                    name: format!("LED {i}"),
                    value: i,
                })
                .collect(),
            colors: vec![0x010203, 0x040506, 0x070809, 0x0a0b0c, 0x0d0e0f],
            led_display_names: vec!["Esc".into()],
            flags: 0,
            display_name: String::new(),
            configuration: "{}".into(),
        }
    }

    /// What survives a trip through `protocol`: fields the version lacks read back
    /// as their defaults.
    fn expected_at(d: &ControllerDescription, protocol: u32) -> ControllerDescription {
        let mut e = d.clone();
        if protocol < 1 {
            e.vendor.clear();
        }
        let strip_mode = |m: &mut Mode| {
            if protocol < 3 {
                m.brightness_min = 0;
                m.brightness_max = 0;
                m.brightness = 0;
            }
            if protocol >= 6 {
                m.value = 0;
            }
        };
        e.modes.iter_mut().for_each(strip_mode);
        for z in &mut e.zones {
            if protocol < 4 {
                z.segments.clear();
            }
            if protocol < 5 {
                z.flags = 0;
            }
            if protocol < 6 {
                z.active_mode = -1;
                z.modes.clear();
                z.display_name.clear();
                for s in &mut z.segments {
                    s.matrix = None;
                    s.flags = 0;
                }
            }
            z.modes.iter_mut().for_each(strip_mode);
        }
        for l in &mut e.leds {
            if protocol >= 6 {
                l.value = 0;
            }
        }
        if protocol < 5 {
            e.led_display_names.clear();
            e.flags = 0;
        }
        if protocol < 6 {
            e.display_name.clear();
            e.configuration.clear();
        }
        e
    }

    #[test]
    fn descriptions_round_trip_in_every_protocol_version() {
        let d = rich_controller();
        for protocol in 0..=6 {
            let payload = d.reply_payload(protocol);
            let parsed = ControllerDescription::from_reply(&payload, protocol)
                .unwrap_or_else(|e| panic!("protocol {protocol}: {e}"));
            assert_eq!(parsed, expected_at(&d, protocol), "protocol {protocol}");
        }
    }

    #[test]
    fn reading_with_the_wrong_version_fails_instead_of_misreading() {
        // Protocol 2 added profile commands only: its descriptions equal protocol 1's.
        let layout = |p: u32| if p == 2 { 1 } else { p };
        let d = rich_controller();
        for written in 0..=6 {
            for read in 0..=6u32 {
                if layout(read) == layout(written) {
                    continue;
                }
                let payload = d.reply_payload(written);
                assert!(
                    ControllerDescription::from_reply(&payload, read).is_err(),
                    "v{written} data read as v{read} was accepted"
                );
            }
        }
    }

    #[test]
    fn every_truncation_is_an_error_not_a_panic() {
        let d = rich_controller();
        for protocol in [0, 3, 4, 5, 6] {
            let payload = d.reply_payload(protocol);
            for cut in 0..payload.len() {
                let mut short = payload[..cut].to_vec();
                // Keep the size prefix consistent so the body parser is exercised.
                if short.len() >= 4 {
                    let n = short.len() as u32;
                    short[..4].copy_from_slice(&n.to_le_bytes());
                }
                assert!(
                    ControllerDescription::from_reply(&short, protocol).is_err(),
                    "v{protocol} cut at {cut}"
                );
            }
        }
    }

    #[test]
    fn size_prefix_must_match_and_trailing_bytes_are_rejected() {
        let d = rich_controller();
        let mut payload = d.reply_payload(4);
        payload[0] ^= 1;
        assert!(ControllerDescription::from_reply(&payload, 4).is_err());
        let mut payload = d.reply_payload(4);
        payload.extend_from_slice(&[0, 0]);
        let n = payload.len() as u32;
        payload[..4].copy_from_slice(&n.to_le_bytes());
        assert!(ControllerDescription::from_reply(&payload, 4).is_err());
    }

    #[test]
    fn zones_with_more_leds_than_the_protocol_can_address_are_rejected() {
        let mut d = rich_controller();
        d.zones[1].leds_count = u32::MAX;
        assert!(ControllerDescription::from_reply(&d.reply_payload(4), 4).is_err());
        // An effects-only zone counts as one LED, whatever its hardware size.
        d.zones[1].flags = zone_flag::RESIZE_EFFECTS_ONLY;
        assert!(ControllerDescription::from_reply(&d.reply_payload(5), 5).is_ok());
    }

    #[test]
    fn huge_matrix_dimensions_do_not_allocate() {
        let mut zone = Vec::new();
        zone.put_str16("Z");
        zone.put_u32(zone_type::MATRIX);
        zone.put_u32(1);
        zone.put_u32(1);
        zone.put_u32(1);
        zone.put_u16(8);
        zone.put_u32(u32::MAX);
        zone.put_u32(u32::MAX);
        let mut r = Reader::new(&zone);
        assert_eq!(
            Zone::read(&mut r, 3),
            Err(WireError::Truncated("matrix map"))
        );
    }

    /// A protocol-1 description built field by field from OpenRGB's documented
    /// layout, independent of the encoder above.
    #[test]
    fn parses_a_hand_built_protocol_1_description() {
        let mut b: Vec<u8> = Vec::new();
        b.extend_from_slice(&2i32.to_le_bytes()); // device type: GPU
        b.extend_from_slice(&[4, 0, b'G', b'P', b'U', 0]); // name
        b.extend_from_slice(&[5, 0, b'A', b'S', b'U', b'S', 0]); // vendor (v1+)
        b.extend_from_slice(&[1, 0, 0]); // description ""
        b.extend_from_slice(&[2, 0, b'7', 0]); // version "7"
        b.extend_from_slice(&[1, 0, 0]); // serial ""
        b.extend_from_slice(&[6, 0, b'I', b'2', b'C', b':', b'1', 0]); // location
        b.extend_from_slice(&1u16.to_le_bytes()); // one mode
        b.extend_from_slice(&0i32.to_le_bytes()); // active mode 0
        b.extend_from_slice(&[7, 0, b'D', b'i', b'r', b'e', b'c', b't', 0]); // mode name
        b.extend_from_slice(&0xffffi32.to_le_bytes()); // value
        b.extend_from_slice(&32u32.to_le_bytes()); // flags: per-LED colour
        for v in [0u32, 0, 0, 0, 0, 0, 1] {
            // speed min/max, colours min/max, speed, direction, colour mode (no
            // brightness fields before protocol 3)
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.extend_from_slice(&0u16.to_le_bytes()); // no mode colours
        b.extend_from_slice(&1u16.to_le_bytes()); // one zone
        b.extend_from_slice(&[4, 0, b'B', b'a', b'r', 0]);
        for v in [1u32, 2, 2, 2] {
            // type linear, LEDs min, max, count
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.extend_from_slice(&0u16.to_le_bytes()); // no matrix (no segments before v4)
        b.extend_from_slice(&2u16.to_le_bytes()); // two LEDs
        b.extend_from_slice(&[3, 0, b'L', b'0', 0]);
        b.extend_from_slice(&0u32.to_le_bytes());
        b.extend_from_slice(&[3, 0, b'L', b'1', 0]);
        b.extend_from_slice(&1u32.to_le_bytes());
        b.extend_from_slice(&2u16.to_le_bytes()); // two colours
        b.extend_from_slice(&[0xff, 0, 0, 0, 0, 0, 0xff, 0]); // red, blue
        let mut payload = ((b.len() + 4) as u32).to_le_bytes().to_vec();
        payload.extend_from_slice(&b);

        let d = ControllerDescription::from_reply(&payload, 1).unwrap();
        assert_eq!(d.device_type, 2);
        assert_eq!(d.name, "GPU");
        assert_eq!(d.vendor, "ASUS");
        assert_eq!(d.version, "7");
        assert_eq!(d.location, "I2C:1");
        assert_eq!(d.modes.len(), 1);
        assert_eq!(d.modes[0].name, "Direct");
        assert_eq!(d.modes[0].value, 0xffff);
        assert_eq!(d.modes[0].color_mode, color_mode::PER_LED);
        assert_eq!(d.zones[0].name, "Bar");
        assert_eq!(d.zones[0].leds_count, 2);
        assert_eq!(d.leds[1].name, "L1");
        assert_eq!(d.colors, vec![0x0000ff, 0xff0000]);
    }

    #[test]
    fn mode_write_matches_the_layout_of_each_version() {
        let m = rich_mode("Wave");
        let mut v5 = Vec::new();
        m.write(5, &mut v5);
        let mut v6 = Vec::new();
        m.write(6, &mut v6);
        let mut v2 = Vec::new();
        m.write(2, &mut v2);
        // name (2 + 5) + value 4 + 11 u32 fields + u16 count + 2 colours
        assert_eq!(v5.len(), 7 + 4 + 11 * 4 + 2 + 8);
        assert_eq!(v6.len(), v5.len() - 4, "protocol 6 drops the value field");
        assert_eq!(
            v2.len(),
            v5.len() - 12,
            "brightness fields arrive in protocol 3"
        );
        for (protocol, bytes) in [(2, &v2), (5, &v5), (6, &v6)] {
            let mut r = Reader::new(bytes);
            let back = Mode::read(&mut r, protocol).unwrap();
            r.finish("mode").unwrap();
            let mut expected = m.clone();
            if protocol < 3 {
                expected.brightness_min = 0;
                expected.brightness_max = 0;
                expected.brightness = 0;
            }
            if protocol >= 6 {
                expected.value = 0;
            }
            assert_eq!(back, expected);
        }
    }

    #[test]
    fn old_clients_see_effects_only_zones_as_one_led_and_no_new_zone_types() {
        let mut d = rich_controller();
        d.zones[1].flags = zone_flag::RESIZE_EFFECTS_ONLY;
        d.zones[1].leds_count = 30;
        d.zones[1].zone_type = zone_type::LINEAR_LOOP;
        let v4 = ControllerDescription::from_reply(&d.reply_payload(4), 4).unwrap();
        assert_eq!(
            (
                v4.zones[1].leds_min,
                v4.zones[1].leds_max,
                v4.zones[1].leds_count
            ),
            (1, 1, 1)
        );
        assert_eq!(v4.zones[1].zone_type, zone_type::LINEAR);
        let v6 = ControllerDescription::from_reply(&d.reply_payload(6), 6).unwrap();
        assert_eq!(v6.zones[1].leds_count, 30);
        assert_eq!(v6.zones[1].zone_type, zone_type::LINEAR_LOOP);
    }
}
