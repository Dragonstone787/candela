//! How OpenRGB's view of a controller maps onto Candela's device model.

use crate::description::{
    ControllerDescription, Mode, NO_LED, Zone, color_mode, controller_flag, mode_flag, zone_flag,
    zone_type,
};
use candela_core::{DeviceKind, ZoneInfo, ZoneLayout};

/// Frame-rate limit for controllers OpenRGB reaches over I²C/SMBus (RAM, most GPUs,
/// motherboard chips). The bus runs at about 100 kHz: an ENE GPU controller takes
/// one transaction per LED and a DDR5 kit several per stick, and the same bus
/// carries the temperature sensors Candela reads. OpenRGB only ever writes the
/// newest colours, so a lower rate costs smoothness, never correctness.
pub const SMBUS_MAX_FPS: f32 = 20.0;

/// Frame-rate limit for everything else OpenRGB drives (USB, serial, network).
/// Conservative: every frame crosses the SDK socket and OpenRGB's own threads.
pub const DEFAULT_MAX_FPS: f32 = 30.0;

/// Candela's device category for an OpenRGB device type.
pub(crate) fn device_kind(device_type: i32) -> DeviceKind {
    match device_type {
        0 => DeviceKind::Motherboard,
        1 => DeviceKind::Memory,
        2 => DeviceKind::Gpu,
        3 => DeviceKind::Cooler,
        4 => DeviceKind::LedStrip,
        5 => DeviceKind::Keyboard,
        6 => DeviceKind::Mouse,
        7 => DeviceKind::Mousepad,
        8 => DeviceKind::Headset,
        10 => DeviceKind::Controller, // gamepad
        13 => DeviceKind::Virtual,
        18 | 19 => DeviceKind::Keyboard, // keypad, laptop (mostly its keyboard)
        20 => DeviceKind::Display,       // monitor
        // Headset stand, light, speaker, storage, case, microphone, accessory, unknown.
        _ => DeviceKind::Other,
    }
}

/// The name OpenRGB shows for a zone.
fn zone_name(zone: &Zone) -> &str {
    if zone.flags & zone_flag::RENAMED != 0 && !zone.display_name.is_empty() {
        &zone.display_name
    } else {
        &zone.name
    }
}

/// The name OpenRGB shows for a controller.
pub(crate) fn controller_name(d: &ControllerDescription) -> &str {
    if d.flags & controller_flag::RENAMED != 0 && !d.display_name.is_empty() {
        &d.display_name
    } else {
        &d.name
    }
}

/// Candela zones for a controller, in OpenRGB's zone order (so zone indices match
/// OpenRGB's, which `set_zone_size` and the saved zone sizes rely on).
pub(crate) fn zones(d: &ControllerDescription) -> Vec<ZoneInfo> {
    // LED names are indexed like the colour buffer, so only trust them when the
    // controller lists one LED per colour.
    let names_usable = d.leds.len() == d.colors.len();
    let mut start = 0usize;
    d.zones
        .iter()
        .map(|z| {
            let count = z.color_count();
            let mut info = ZoneInfo::new(zone_name(z), count, zone_layout(z, count));
            // A size range makes the zone resizable (a reversed one is bogus), up to
            // what an update can carry.
            let max = z.leds_max.min(u32::from(u16::MAX));
            if z.leds_min < max && z.flags & zone_flag::RESIZE_EFFECTS_ONLY == 0 {
                info = info.resizable(z.leds_min as usize, max as usize);
            }
            if names_usable
                && start
                    .checked_add(count)
                    .is_some_and(|end| end <= d.leds.len())
            {
                info.led_names = (start..start + count).map(|i| led_name(d, i)).collect();
            }
            start = start.saturating_add(count);
            info
        })
        .collect()
}

/// The name OpenRGB shows for an LED.
fn led_name(d: &ControllerDescription, i: usize) -> String {
    match d.led_display_names.get(i) {
        Some(n) if !n.is_empty() => n.clone(),
        _ => d.leds[i].name.clone(),
    }
}

/// Where a zone's LEDs sit.
fn zone_layout(zone: &Zone, count: usize) -> ZoneLayout {
    match zone.zone_type {
        _ if count == 0 => ZoneLayout::Linear,
        zone_type::SINGLE => ZoneLayout::Single,
        zone_type::LINEAR_LOOP => ZoneLayout::Ring,
        zone_type::MATRIX | zone_type::MATRIX_LOOP_X | zone_type::MATRIX_LOOP_Y => zone
            .matrix
            .as_ref()
            .and_then(|m| matrix_layout(m.width, m.height, &m.map, count))
            .unwrap_or(ZoneLayout::Linear),
        zone_type::LINEAR | zone_type::SEGMENTED => ZoneLayout::Linear,
        // A type newer than this client: a row is the safest guess.
        _ => ZoneLayout::Linear,
    }
}

/// A matrix layout, or `None` when the map is unusable (too large, inconsistent,
/// or without a single valid LED).
fn matrix_layout(width: u32, height: u32, map: &[u32], count: usize) -> Option<ZoneLayout> {
    let (w, h) = (u16::try_from(width).ok()?, u16::try_from(height).ok()?);
    if w == 0 || h == 0 || map.len() != usize::from(w) * usize::from(h) {
        return None;
    }
    let cells: Vec<Option<u16>> = map
        .iter()
        .map(|&v| {
            (v != NO_LED && (v as usize) < count)
                .then(|| u16::try_from(v).ok())
                .flatten()
        })
        .collect();
    cells
        .iter()
        .any(Option::is_some)
        .then_some(ZoneLayout::Matrix {
            width: w,
            height: h,
            map: cells,
        })
}

/// The mode OpenRGB's custom-mode request switches to: the first mode named
/// "Direct", then "Custom", then "Static" whose colours are per-LED or
/// mode-specific. This mirrors the server so we know the outcome in advance.
pub(crate) fn custom_mode_index(modes: &[Mode]) -> Option<usize> {
    ["Direct", "Custom", "Static"].iter().find_map(|name| {
        modes.iter().position(|m| {
            m.name == *name
                && (m.color_mode == color_mode::PER_LED
                    || m.color_mode == color_mode::MODE_SPECIFIC)
        })
    })
}

/// The mode Candela drives the controller in, if it has one: the custom-mode
/// target, provided it shows per-LED colours.
pub(crate) fn direct_mode_index(modes: &[Mode]) -> Option<usize> {
    custom_mode_index(modes).filter(|&i| modes[i].shows_led_colors())
}

/// Whether switching to or from this mode writes the device's own memory.
pub(crate) fn saves_automatically(mode: &Mode) -> bool {
    mode.flags & mode_flag::AUTOMATIC_SAVE != 0
}

/// Whether OpenRGB reaches the controller over I²C/SMBus.
pub(crate) fn on_smbus(d: &ControllerDescription) -> bool {
    let loc = d.location.trim_start().to_ascii_lowercase();
    loc.starts_with("i2c") || loc.starts_with("smbus") || d.device_type == 1
}

/// The frame-rate limit for a controller.
pub(crate) fn max_fps(d: &ControllerDescription) -> f32 {
    if on_smbus(d) {
        SMBUS_MAX_FPS
    } else {
        DEFAULT_MAX_FPS
    }
}

/// Whether the user hid the controller in OpenRGB.
pub(crate) fn hidden(d: &ControllerDescription) -> bool {
    d.flags & controller_flag::HIDDEN != 0
}

/// What identifies a controller across connections, rescans and index changes:
/// its name, location and serial, plus its position among controllers that share
/// all three (in OpenRGB's order).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Identity {
    pub name: String,
    pub location: String,
    pub serial: String,
    pub ordinal: usize,
}

impl Identity {
    /// Whether `d` has this identity's name, location and serial (the ordinal is
    /// for the caller to check).
    pub(crate) fn matches(&self, d: &ControllerDescription) -> bool {
        d.name == self.name && d.location == self.location && d.serial.trim() == self.serial
    }
}

/// Identities for a server's controllers, in order.
pub(crate) fn identities(descs: &[&ControllerDescription]) -> Vec<Identity> {
    let mut out: Vec<Identity> = Vec::with_capacity(descs.len());
    for d in descs {
        let mut id = Identity {
            name: d.name.clone(),
            location: d.location.clone(),
            serial: d.serial.trim().to_string(),
            ordinal: 0,
        };
        id.ordinal = out
            .iter()
            .filter(|o| o.name == id.name && o.location == id.location && o.serial == id.serial)
            .count();
        out.push(id);
    }
    out
}

/// Stable device ids for a server's controllers: `openrgb:<host>:<port>:<key>`,
/// where the key is the serial number when it is unique on this server, otherwise
/// the location (with the name, and then a counter, when several controllers share
/// it). Never the controller's index, which changes when devices come and go.
pub(crate) fn stable_ids(host: &str, port: u16, descs: &[&ControllerDescription]) -> Vec<String> {
    let count = |f: &dyn Fn(&ControllerDescription) -> bool| descs.iter().filter(|d| f(d)).count();
    let mut ids: Vec<String> = Vec::with_capacity(descs.len());
    for d in descs {
        let serial = d.serial.trim();
        let location = d.location.trim();
        let key = if !serial.is_empty() && count(&|o| o.serial.trim() == serial) == 1 {
            format!("serial-{serial}")
        } else if !location.is_empty() && count(&|o| o.location.trim() == location) == 1 {
            location.to_string()
        } else if location.is_empty() {
            d.name.trim().to_string()
        } else {
            format!("{location}-{}", d.name.trim())
        };
        let base = sanitize(&format!("openrgb:{host}:{port}:{key}"));
        // Sanitising or shared keys can still collide: number the later ones.
        let mut id = base.clone();
        let mut n = 2;
        while ids.contains(&id) {
            id = format!("{base}-{n}");
            n += 1;
        }
        ids.push(id);
    }
    ids
}

/// Keeps ids readable in URLs and config files: ASCII letters, digits and `:-_.`;
/// every run of other characters becomes one `_`.
fn sanitize(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for c in raw.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, ':' | '-' | '_' | '.') {
            out.push(c);
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::description::{Led, MatrixMap};

    fn mode(name: &str, color: u32) -> Mode {
        Mode {
            name: name.into(),
            flags: mode_flag::HAS_PER_LED_COLOR,
            color_mode: color,
            ..Mode::default()
        }
    }

    fn zone(name: &str, zone_type: u32, min: u32, max: u32, count: u32) -> Zone {
        Zone {
            name: name.into(),
            zone_type,
            leds_min: min,
            leds_max: max,
            leds_count: count,
            active_mode: -1,
            ..Zone::default()
        }
    }

    fn controller(name: &str, serial: &str, location: &str) -> ControllerDescription {
        ControllerDescription {
            name: name.into(),
            serial: serial.into(),
            location: location.into(),
            ..ControllerDescription::default()
        }
    }

    #[test]
    fn device_types_map_to_kinds() {
        let cases = [
            (0, DeviceKind::Motherboard),
            (1, DeviceKind::Memory),
            (2, DeviceKind::Gpu),
            (3, DeviceKind::Cooler),
            (4, DeviceKind::LedStrip),
            (5, DeviceKind::Keyboard),
            (6, DeviceKind::Mouse),
            (7, DeviceKind::Mousepad),
            (8, DeviceKind::Headset),
            (9, DeviceKind::Other),
            (10, DeviceKind::Controller),
            (11, DeviceKind::Other),
            (13, DeviceKind::Virtual),
            (18, DeviceKind::Keyboard),
            (20, DeviceKind::Display),
            (21, DeviceKind::Other),
            (-1, DeviceKind::Other),
            (999, DeviceKind::Other),
        ];
        for (t, k) in cases {
            assert_eq!(device_kind(t), k, "type {t}");
        }
    }

    #[test]
    fn zones_map_types_sizes_and_names() {
        let mut keys = zone("Keyboard", zone_type::MATRIX, 3, 3, 3);
        keys.matrix = Some(MatrixMap {
            height: 2,
            width: 3,
            map: vec![0, NO_LED, 1, 2, 7, NO_LED],
        });
        let mut renamed = zone("Logo", zone_type::SINGLE, 1, 1, 1);
        renamed.flags = zone_flag::RENAMED;
        renamed.display_name = "Badge".into();
        let mut effects_only = zone("ARGB 2", zone_type::LINEAR, 0, 60, 30);
        effects_only.flags = zone_flag::RESIZE_EFFECTS_ONLY;
        let d = ControllerDescription {
            zones: vec![
                keys,
                renamed,
                zone("Strip", zone_type::LINEAR, 0, 120, 4),
                zone("Fan", zone_type::LINEAR_LOOP, 8, 8, 8),
                effects_only,
                zone("Empty matrix", zone_type::MATRIX, 2, 2, 2),
            ],
            ..ControllerDescription::default()
        };
        let z = zones(&d);
        assert_eq!(z.len(), 6);
        assert_eq!(
            z[0].layout,
            ZoneLayout::Matrix {
                width: 3,
                height: 2,
                // Cell value 7 is past the zone's 3 LEDs: dropped.
                map: vec![Some(0), None, Some(1), Some(2), None, None],
            }
        );
        assert_eq!(z[0].resizable, None);
        assert_eq!(z[1].name, "Badge");
        assert_eq!(z[1].layout, ZoneLayout::Single);
        assert_eq!(z[2].layout, ZoneLayout::Linear);
        assert_eq!(z[2].resizable, Some([0, 120]));
        assert_eq!(z[2].led_count, 4);
        assert_eq!(z[3].layout, ZoneLayout::Ring);
        assert_eq!(z[4].led_count, 1, "effects-only zones take one colour");
        assert_eq!(z[4].resizable, None);
        assert_eq!(z[5].layout, ZoneLayout::Linear, "matrix without a map");
    }

    #[test]
    fn resizable_ranges_are_sane() {
        let d = ControllerDescription {
            zones: vec![
                zone("Reversed", zone_type::LINEAR, 10, 2, 4),
                zone("Huge", zone_type::LINEAR, 0, u32::MAX, 4),
            ],
            ..ControllerDescription::default()
        };
        let z = zones(&d);
        assert_eq!(z[0].resizable, None);
        assert_eq!(z[1].resizable, Some([0, 65_535]));
    }

    #[test]
    fn led_names_follow_the_colour_buffer() {
        let mut d = ControllerDescription {
            zones: vec![
                zone("A", zone_type::LINEAR, 2, 2, 2),
                zone("B", zone_type::SINGLE, 1, 1, 1),
            ],
            leds: ["Key: A", "Key: B", "Logo"]
                .iter()
                .map(|n| Led {
                    name: n.to_string(),
                    value: 0,
                })
                .collect(),
            colors: vec![0; 3],
            led_display_names: vec![String::new(), "B!".into()],
            ..ControllerDescription::default()
        };
        let z = zones(&d);
        assert_eq!(z[0].led_names, ["Key: A", "B!"]);
        assert_eq!(z[1].led_names, ["Logo"]);
        d.leds.pop();
        assert!(zones(&d).iter().all(|z| z.led_names.is_empty()));
    }

    #[test]
    fn matrix_layout_rejects_inconsistent_maps() {
        assert!(matrix_layout(2, 2, &[0, 1, 2], 4).is_none());
        assert!(matrix_layout(0, 0, &[], 4).is_none());
        assert!(matrix_layout(70_000, 1, &[0; 70_000], 4).is_none());
        assert!(matrix_layout(2, 1, &[NO_LED, NO_LED], 4).is_none());
        assert!(matrix_layout(2, 1, &[NO_LED, 0], 1).is_some());
    }

    #[test]
    fn custom_mode_prefers_direct_then_custom_then_static() {
        use color_mode::{MODE_SPECIFIC, NONE, PER_LED};
        let modes = vec![
            mode("Static", PER_LED),
            mode("Custom", PER_LED),
            mode("Direct", PER_LED),
        ];
        assert_eq!(custom_mode_index(&modes), Some(2));
        assert_eq!(custom_mode_index(&modes[..2]), Some(1));
        assert_eq!(custom_mode_index(&modes[..1]), Some(0));
        // A "Direct" without colours is skipped, like OpenRGB does.
        let modes = vec![mode("Direct", NONE), mode("Static", MODE_SPECIFIC)];
        assert_eq!(custom_mode_index(&modes), Some(1));
        // ...but a mode-specific Static is no use for per-LED frames.
        assert_eq!(direct_mode_index(&modes), None);
        assert_eq!(direct_mode_index(&[mode("Rainbow", PER_LED)]), None);
        assert_eq!(
            direct_mode_index(&[mode("direct", PER_LED)]),
            None,
            "names are exact"
        );
    }

    #[test]
    fn smbus_devices_get_the_lower_frame_rate() {
        let mut d = controller(
            "Corsair Dominator",
            "",
            "I2C: SMBus I801 adapter at efa0, address 0x19",
        );
        assert_eq!(max_fps(&d), SMBUS_MAX_FPS);
        d.location = "HID: /dev/hidraw3".into();
        assert_eq!(max_fps(&d), DEFAULT_MAX_FPS);
        d.device_type = 1; // DRAM is SMBus whatever the location says
        assert_eq!(max_fps(&d), SMBUS_MAX_FPS);
    }

    #[test]
    fn stable_ids_prefer_unique_serials_then_locations() {
        let a = controller("Keyboard", "ABC 1", "HID: /dev/hidraw1");
        let b = controller("Mouse", "", "HID: /dev/hidraw2");
        // Two sticks without serials on distinct addresses.
        let c = controller("RAM", "", "I2C: SMBus I801 adapter, address 0x19");
        let d = controller("RAM", "", "I2C: SMBus I801 adapter, address 0x1b");
        // Two controllers sharing a serial and a location.
        let e = controller("Hub ch1", "0001", "HID: /dev/hidraw4");
        let f = controller("Hub ch2", "0001", "HID: /dev/hidraw4");
        // Fully identical twins.
        let g = controller("Twin", "", "");
        let h = controller("Twin", "", "");
        let ids = stable_ids("127.0.0.1", 6742, &[&a, &b, &c, &d, &e, &f, &g, &h]);
        assert_eq!(
            ids,
            [
                "openrgb:127.0.0.1:6742:serial-ABC_1",
                "openrgb:127.0.0.1:6742:HID:_dev_hidraw2",
                "openrgb:127.0.0.1:6742:I2C:_SMBus_I801_adapter_address_0x19",
                "openrgb:127.0.0.1:6742:I2C:_SMBus_I801_adapter_address_0x1b",
                "openrgb:127.0.0.1:6742:HID:_dev_hidraw4-Hub_ch1",
                "openrgb:127.0.0.1:6742:HID:_dev_hidraw4-Hub_ch2",
                "openrgb:127.0.0.1:6742:Twin",
                "openrgb:127.0.0.1:6742:Twin-2",
            ]
        );
        // The same controllers in another order keep their ids (index-free).
        let shuffled = stable_ids("127.0.0.1", 6742, &[&d, &b, &a, &c]);
        assert_eq!(shuffled[2], ids[0]);
        assert_eq!(shuffled[0], ids[3]);
    }

    #[test]
    fn identities_number_exact_duplicates() {
        let a = controller("Twin", "", "X");
        let b = controller("Other", "", "X");
        let ids = identities(&[&a, &b, &a.clone()]);
        assert_eq!(ids.iter().map(|i| i.ordinal).collect::<Vec<_>>(), [0, 0, 1]);
        assert!(ids[2].matches(&a));
        assert!(!ids[2].matches(&b));
    }
}
