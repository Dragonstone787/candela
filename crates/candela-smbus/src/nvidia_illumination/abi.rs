//! NVAPI's illumination zones in NVIDIA's own layout: the structures, values and
//! interface ids this driver uses, and reading and writing a zone's manual values.
//!
//! Ported from:
//!
//! - NVIDIA NVAPI (<https://github.com/NVIDIA/nvapi>, commit 51e5aae4bc, MIT;
//!   licence text in THIRD-PARTY-NOTICES.md): `nvapi.h` (the
//!   `NV_GPU_CLIENT_ILLUM_*` structures and enums, `MAKE_NVAPI_VERSION`),
//!   `nvapi_lite_common.h` (the status codes) and `nvapi_interface.h` (the
//!   interface ids).
//! - nvidia_FE_lighting (<https://github.com/intel00000/nvidia_FE_lighting>,
//!   commit fdb3e03692, MIT; licence text in the docs of [`super`]):
//!   `linux/src/model.c` (`zone_read_control`: a zone's manual values by type; the
//!   zone type and location names), `linux/src/device.c` (`set_zone`: manual mode,
//!   the type's data cleared, then its values; the 0..=100 brightness clamp) and the
//!   structure sizes `linux/src/nvapi_loader.c` checks.
//!
//! Only plain bytes and `u32`s: every structure is `#[repr(C)]` without padding of
//! its own (the two bytes C puts in [`ZoneInfo`] are a field), so two tables are
//! equal exactly when their bytes are, and a copy keeps every byte.

use std::ffi::c_void;

/// `NvAPI_GPU_ClientIllumDevicesGetInfo`.
pub const ID_ILLUM_DEVICES_GET_INFO: u32 = 0xD410_0E58;
/// `NvAPI_GPU_ClientIllumZonesGetInfo`.
pub const ID_ILLUM_ZONES_GET_INFO: u32 = 0x4B81_241B;
/// `NvAPI_GPU_ClientIllumZonesGetControl`.
pub const ID_ILLUM_ZONES_GET_CONTROL: u32 = 0x3DBF_5764;
/// `NvAPI_GPU_ClientIllumZonesSetControl`: the driver's only write.
pub const ID_ILLUM_ZONES_SET_CONTROL: u32 = 0x197D_065E;

/// `NV_GPU_CLIENT_ILLUM_ZONE_NUM_ZONES_MAX`.
pub const ZONES_MAX: usize = 32;
/// `NV_GPU_CLIENT_ILLUM_DEVICE_NUM_DEVICES_MAX`.
pub const DEVICES_MAX: usize = 32;

/// `NV_GPU_CLIENT_ILLUM_ZONE_TYPE_INVALID`.
pub const ZONE_TYPE_INVALID: u32 = 0;
/// `NV_GPU_CLIENT_ILLUM_ZONE_TYPE_RGB`: red, green and blue LEDs.
pub const ZONE_TYPE_RGB: u32 = 1;
/// `NV_GPU_CLIENT_ILLUM_ZONE_TYPE_COLOR_FIXED`: one colour, brightness only.
pub const ZONE_TYPE_COLOR_FIXED: u32 = 2;
/// `NV_GPU_CLIENT_ILLUM_ZONE_TYPE_RGBW`: red, green, blue and white LEDs.
pub const ZONE_TYPE_RGBW: u32 = 3;
/// `NV_GPU_CLIENT_ILLUM_ZONE_TYPE_SINGLE_COLOR`: one colour, brightness only.
pub const ZONE_TYPE_SINGLE_COLOR: u32 = 4;

/// `NV_GPU_CLIENT_ILLUM_CTRL_MODE_MANUAL`: the zone shows the values it is given.
pub const CTRL_MODE_MANUAL: u32 = 0;
/// `NV_GPU_CLIENT_ILLUM_CTRL_MODE_PIECEWISE_LINEAR`: the card's own effect between
/// two values. This driver never sends it; a hand-back may put it back.
pub const CTRL_MODE_PIECEWISE_LINEAR: u32 = 1;

/// `NV_GPU_CLIENT_ILLUM_ZONE_LOCATION_*`: bits 1:0 number the zones at one place,
/// bits 4:2 are the place, bits 7:5 the GPU or the SLI bridge.
pub const LOCATION_GPU_TOP_0: u32 = 0x00;
pub const LOCATION_GPU_FRONT_0: u32 = 0x08;
pub const LOCATION_GPU_BACK_0: u32 = 0x0C;
pub const LOCATION_SLI_TOP_0: u32 = 0x20;
pub const LOCATION_INVALID: u32 = 0xFFFF_FFFF;

/// `bDefault`, bit 0 of [`ZoneControlParams::flags`]: the card's stored defaults
/// instead of its active values. This driver never sets it.
pub const FLAG_DEFAULT: u32 = 1;

/// `NVAPI_OK`.
pub const OK: i32 = 0;
/// `NVAPI_NO_IMPLEMENTATION`: not in this driver.
pub const NO_IMPLEMENTATION: i32 = -3;
/// `NVAPI_NOT_SUPPORTED`: the card has no such feature (no lighting).
pub const NOT_SUPPORTED: i32 = -104;

/// An NVAPI status with its name, for notes and errors.
pub fn status_text(status: i32) -> String {
    let name = match status {
        -1 => "NVAPI_ERROR",
        -3 => "NVAPI_NO_IMPLEMENTATION",
        -4 => "NVAPI_API_NOT_INITIALIZED",
        -5 => "NVAPI_INVALID_ARGUMENT",
        -6 => "NVAPI_NVIDIA_DEVICE_NOT_FOUND",
        -8 => "NVAPI_INVALID_HANDLE",
        -9 => "NVAPI_INCOMPATIBLE_STRUCT_VERSION",
        -10 => "NVAPI_HANDLE_INVALIDATED",
        -101 => "NVAPI_EXPECTED_PHYSICAL_GPU_HANDLE",
        -104 => "NVAPI_NOT_SUPPORTED",
        -137 => "NVAPI_INVALID_USER_PRIVILEGE",
        -175 => "NVAPI_ACCESS_DENIED",
        _ => return format!("NVAPI status {status}"),
    };
    format!("NVAPI status {status} {name}")
}

/// `NV_GPU_CLIENT_ILLUM_ZONE_INFO_V1`: one zone, as the card describes it.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ZoneInfo {
    /// `type`: a `ZONE_TYPE_*`.
    pub zone_type: u32,
    /// `illumDeviceIdx`: the lighting device (controller) driving the zone.
    pub illum_device_idx: u8,
    /// `provIdx`.
    pub prov_idx: u8,
    /// The two bytes C puts before `zoneLocation`.
    pub pad: [u8; 2],
    /// `zoneLocation`: a `LOCATION_*`.
    pub zone_location: u32,
    /// `data`: the type's information, reserved bytes in version 1.
    pub data: [u8; 64],
    pub rsvd: [u8; 64],
}

/// `NV_GPU_CLIENT_ILLUM_ZONE_INFO_PARAMS_V1`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ZoneInfoParams {
    pub version: u32,
    /// `numIllumZones`.
    pub num_illum_zones: u32,
    pub rsvd: [u8; 64],
    pub zones: [ZoneInfo; ZONES_MAX],
}

/// `NV_GPU_CLIENT_ILLUM_DEVICE_INFO_V1`: one lighting device (an MCU or GPIO
/// pins) of the card.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceInfo {
    /// `type`: `NV_GPU_CLIENT_ILLUM_DEVICE_TYPE_*`.
    pub device_type: u32,
    /// `ctrlModeMask`: bit n set when the device takes control mode n
    /// ([`CTRL_MODE_MANUAL`] is bit 0).
    pub ctrl_mode_mask: u32,
    /// `data`: the device's I²C device index or GPIO pins, by type.
    pub data: [u8; 64],
    pub rsvd: [u8; 64],
}

/// `NV_GPU_CLIENT_ILLUM_DEVICE_INFO_PARAMS_V1`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceInfoParams {
    pub version: u32,
    /// `numIllumDevices`.
    pub num_illum_devices: u32,
    pub rsvd: [u8; 64],
    pub devices: [DeviceInfo; DEVICES_MAX],
}

/// `NV_GPU_CLIENT_ILLUM_ZONE_CONTROL_V1`: what one zone shows.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ZoneControl {
    /// `type`: a `ZONE_TYPE_*`, as in [`ZoneInfo::zone_type`].
    pub zone_type: u32,
    /// `ctrlMode`: a `CTRL_MODE_*`.
    pub ctrl_mode: u32,
    /// `data`: the union of the four types' data (64 bytes of manual or
    /// piecewise-linear values, then 64 reserved). The manual values come first:
    /// see [`read_manual`].
    pub data: [u8; 128],
    pub rsvd: [u8; 64],
}

/// `NV_GPU_CLIENT_ILLUM_ZONE_CONTROL_PARAMS_V1`: what every zone of a card shows,
/// read with `NvAPI_GPU_ClientIllumZonesGetControl` and written with
/// `NvAPI_GPU_ClientIllumZonesSetControl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ZoneControlParams {
    pub version: u32,
    /// `bDefault : 1` ([`FLAG_DEFAULT`]) and `rsvdField : 31`.
    pub flags: u32,
    /// `numIllumZonesControl`.
    pub num_illum_zones_control: u32,
    pub rsvd: [u8; 64],
    pub zones: [ZoneControl; ZONES_MAX],
}

/// `MAKE_NVAPI_VERSION(type, version)`.
const fn make_version(size: usize, version: u32) -> u32 {
    size as u32 | (version << 16)
}

/// `NV_GPU_CLIENT_ILLUM_ZONE_INFO_PARAMS_VER`.
pub const ZONE_INFO_PARAMS_VER: u32 = make_version(size_of::<ZoneInfoParams>(), 1);
/// `NV_GPU_CLIENT_ILLUM_DEVICE_INFO_PARAMS_VER`.
pub const DEVICE_INFO_PARAMS_VER: u32 = make_version(size_of::<DeviceInfoParams>(), 1);
/// `NV_GPU_CLIENT_ILLUM_ZONE_CONTROL_PARAMS_VER`.
pub const ZONE_CONTROL_PARAMS_VER: u32 = make_version(size_of::<ZoneControlParams>(), 1);

impl ZoneInfo {
    const ZERO: Self = Self {
        zone_type: 0,
        illum_device_idx: 0,
        prov_idx: 0,
        pad: [0; 2],
        zone_location: 0,
        data: [0; 64],
        rsvd: [0; 64],
    };
}

impl DeviceInfo {
    const ZERO: Self = Self {
        device_type: 0,
        ctrl_mode_mask: 0,
        data: [0; 64],
        rsvd: [0; 64],
    };
}

impl ZoneControl {
    pub const ZERO: Self = Self {
        zone_type: 0,
        ctrl_mode: 0,
        data: [0; 128],
        rsvd: [0; 64],
    };
}

impl ZoneInfoParams {
    /// An empty request, as felight's `read_zones` makes it.
    pub fn request() -> Box<Self> {
        Box::new(Self {
            version: ZONE_INFO_PARAMS_VER,
            num_illum_zones: 0,
            rsvd: [0; 64],
            zones: [ZoneInfo::ZERO; ZONES_MAX],
        })
    }
}

impl DeviceInfoParams {
    /// An empty request.
    pub fn request() -> Box<Self> {
        Box::new(Self {
            version: DEVICE_INFO_PARAMS_VER,
            num_illum_devices: 0,
            rsvd: [0; 64],
            devices: [DeviceInfo::ZERO; DEVICES_MAX],
        })
    }
}

impl ZoneControlParams {
    /// An empty request for the active values (`bDefault` clear), as felight's
    /// `read_zones` and `set_zone` make it.
    pub fn request() -> Box<Self> {
        Box::new(Self {
            version: ZONE_CONTROL_PARAMS_VER,
            flags: 0,
            num_illum_zones_control: 0,
            rsvd: [0; 64],
            zones: [ZoneControl::ZERO; ZONES_MAX],
        })
    }
}

/// A physical GPU handle (`NvPhysicalGpuHandle`), as the functions take it.
pub type Handle = *mut c_void;
/// `NvAPI_GPU_ClientIllumZonesGetInfo`.
pub type ZonesInfoFn = unsafe extern "C" fn(Handle, *mut ZoneInfoParams) -> i32;
/// `NvAPI_GPU_ClientIllumZonesGetControl` and `NvAPI_GPU_ClientIllumZonesSetControl`.
pub type ZonesControlFn = unsafe extern "C" fn(Handle, *mut ZoneControlParams) -> i32;
/// `NvAPI_GPU_ClientIllumDevicesGetInfo`.
pub type DevicesInfoFn = unsafe extern "C" fn(Handle, *mut DeviceInfoParams) -> i32;

/// A zone's manual values: the colour (RGB and RGBW zones), white (RGBW) and the
/// brightness in percent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Manual {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub w: u8,
    pub brightness: u8,
}

/// How many bytes at the start of [`ZoneControl::data`] a zone type's manual
/// values take (`*_MANUAL_*_PARAMS`): R, G, B, brightness; R, G, B, W, brightness;
/// or the brightness alone. `None` for types this driver doesn't know.
pub fn manual_len(zone_type: u32) -> Option<usize> {
    match zone_type {
        ZONE_TYPE_RGB => Some(4),
        ZONE_TYPE_RGBW => Some(5),
        ZONE_TYPE_COLOR_FIXED | ZONE_TYPE_SINGLE_COLOR => Some(1),
        _ => None,
    }
}

/// The manual values of a zone in manual mode; `None` in another mode or for an
/// unknown type.
pub fn read_manual(zone: &ZoneControl) -> Option<Manual> {
    if zone.ctrl_mode != CTRL_MODE_MANUAL {
        return None;
    }
    let d = &zone.data;
    Some(match zone.zone_type {
        ZONE_TYPE_RGB => Manual {
            r: d[0],
            g: d[1],
            b: d[2],
            w: 0,
            brightness: d[3],
        },
        ZONE_TYPE_RGBW => Manual {
            r: d[0],
            g: d[1],
            b: d[2],
            w: d[3],
            brightness: d[4],
        },
        ZONE_TYPE_COLOR_FIXED | ZONE_TYPE_SINGLE_COLOR => Manual {
            brightness: d[0],
            ..Manual::default()
        },
        _ => return None,
    })
}

/// Puts `zone` in manual mode showing `m`: its data cleared, then the type's
/// manual values (the colour only for RGB and RGBW zones, white only for RGBW
/// zones, brightness capped at 100). Its type and reserved bytes stay as they
/// are. `false`, and `zone` unchanged, for a type without manual values.
pub fn write_manual(zone: &mut ZoneControl, m: Manual) -> bool {
    let Some(len) = manual_len(zone.zone_type) else {
        return false;
    };
    let brightness = m.brightness.min(100);
    let values = match zone.zone_type {
        ZONE_TYPE_RGB => [m.r, m.g, m.b, brightness, 0],
        ZONE_TYPE_RGBW => [m.r, m.g, m.b, m.w, brightness],
        _ => [brightness, 0, 0, 0, 0],
    };
    zone.ctrl_mode = CTRL_MODE_MANUAL;
    zone.data = [0; 128];
    zone.data[..len].copy_from_slice(&values[..len]);
    true
}

/// A zone type's name, for notes.
pub fn type_name(zone_type: u32) -> &'static str {
    match zone_type {
        ZONE_TYPE_RGB => "RGB",
        ZONE_TYPE_RGBW => "RGBW",
        ZONE_TYPE_COLOR_FIXED => "fixed-colour",
        ZONE_TYPE_SINGLE_COLOR => "single-colour",
        ZONE_TYPE_INVALID => "invalid",
        _ => "unknown",
    }
}

/// The name of the place a zone sits at, for the four places NVAPI names.
pub fn location_name(location: u32) -> Option<&'static str> {
    match location {
        LOCATION_GPU_TOP_0 => Some("Top"),
        LOCATION_GPU_FRONT_0 => Some("Front"),
        LOCATION_GPU_BACK_0 => Some("Back"),
        LOCATION_SLI_TOP_0 => Some("SLI bridge"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::offset_of;

    #[test]
    fn structures_have_nvidias_layout() {
        // The sizes felight's nvapi_loader.c asserts, and the offsets of nvapi.h.
        assert_eq!(size_of::<ZoneInfo>(), 140);
        assert_eq!(offset_of!(ZoneInfo, illum_device_idx), 4);
        assert_eq!(offset_of!(ZoneInfo, prov_idx), 5);
        assert_eq!(offset_of!(ZoneInfo, zone_location), 8);
        assert_eq!(offset_of!(ZoneInfo, data), 12);
        assert_eq!(offset_of!(ZoneInfo, rsvd), 76);
        assert_eq!(size_of::<ZoneInfoParams>(), 4552);
        assert_eq!(offset_of!(ZoneInfoParams, zones), 72);

        assert_eq!(size_of::<DeviceInfo>(), 136);
        assert_eq!(offset_of!(DeviceInfo, data), 8);
        assert_eq!(size_of::<DeviceInfoParams>(), 4424);
        assert_eq!(offset_of!(DeviceInfoParams, devices), 72);

        assert_eq!(size_of::<ZoneControl>(), 200);
        assert_eq!(offset_of!(ZoneControl, ctrl_mode), 4);
        assert_eq!(offset_of!(ZoneControl, data), 8);
        assert_eq!(offset_of!(ZoneControl, rsvd), 136);
        assert_eq!(size_of::<ZoneControlParams>(), 6476);
        assert_eq!(offset_of!(ZoneControlParams, flags), 4);
        assert_eq!(offset_of!(ZoneControlParams, num_illum_zones_control), 8);
        assert_eq!(offset_of!(ZoneControlParams, zones), 76);
        for align in [
            align_of::<ZoneInfoParams>(),
            align_of::<DeviceInfoParams>(),
            align_of::<ZoneControlParams>(),
        ] {
            assert_eq!(align, 4);
        }
    }

    #[test]
    fn versions_are_size_and_version_one() {
        assert_eq!(ZONE_INFO_PARAMS_VER, 0x0001_11C8);
        assert_eq!(DEVICE_INFO_PARAMS_VER, 0x0001_1148);
        assert_eq!(ZONE_CONTROL_PARAMS_VER, 0x0001_194C);
        let request = ZoneControlParams::request();
        assert_eq!(request.version, ZONE_CONTROL_PARAMS_VER);
        assert_eq!(request.flags & FLAG_DEFAULT, 0);
    }

    #[test]
    fn interface_ids_match_nvidias_table() {
        // From nvapi_interface.h.
        assert_eq!(ID_ILLUM_DEVICES_GET_INFO, 0xd4100e58);
        assert_eq!(ID_ILLUM_ZONES_GET_INFO, 0x4b81241b);
        assert_eq!(ID_ILLUM_ZONES_GET_CONTROL, 0x3dbf5764);
        assert_eq!(ID_ILLUM_ZONES_SET_CONTROL, 0x197d065e);
    }

    #[test]
    fn manual_values_sit_where_each_type_keeps_them() {
        let mut zone = ZoneControl {
            zone_type: ZONE_TYPE_RGBW,
            ctrl_mode: CTRL_MODE_PIECEWISE_LINEAR,
            data: [0xEE; 128],
            rsvd: [7; 64],
        };
        let m = Manual {
            r: 1,
            g: 2,
            b: 3,
            w: 4,
            brightness: 250,
        };
        assert!(write_manual(&mut zone, m));
        assert_eq!(zone.ctrl_mode, CTRL_MODE_MANUAL);
        assert_eq!(zone.data[..5], [1, 2, 3, 4, 100]);
        assert!(zone.data[5..].iter().all(|&b| b == 0));
        assert_eq!(zone.rsvd, [7; 64]);
        assert_eq!(
            read_manual(&zone),
            Some(Manual {
                brightness: 100,
                ..m
            })
        );

        zone.zone_type = ZONE_TYPE_RGB;
        assert!(write_manual(&mut zone, m));
        assert_eq!(zone.data[..5], [1, 2, 3, 100, 0]);
        assert_eq!(
            read_manual(&zone).map(|m| (m.w, m.brightness)),
            Some((0, 100))
        );

        for t in [ZONE_TYPE_SINGLE_COLOR, ZONE_TYPE_COLOR_FIXED] {
            zone.zone_type = t;
            assert!(write_manual(
                &mut zone,
                Manual {
                    brightness: 42,
                    ..m
                }
            ));
            assert_eq!(zone.data[..2], [42, 0]);
            assert_eq!(
                read_manual(&zone),
                Some(Manual {
                    brightness: 42,
                    ..Manual::default()
                })
            );
        }

        let before = ZoneControl {
            zone_type: ZONE_TYPE_INVALID,
            ..zone
        };
        let mut after = before;
        assert!(!write_manual(&mut after, m));
        assert_eq!(after, before);
        assert_eq!(read_manual(&after), None);
    }
}
