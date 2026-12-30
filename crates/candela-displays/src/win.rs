//! Windows: names, ids and HDR through the display configuration
//! (`QueryDisplayConfig`, `DisplayConfigGetDeviceInfo` and
//! `DisplayConfigSetDeviceInfo`), refresh rates through the display modes
//! (`EnumDisplaySettingsW`, `ChangeDisplaySettingsExW`).
//!
//! Windows 11 24H2 split "advanced colour" into HDR and automatic colour
//! management, each with requests of its own; the bindings don't have them yet, so
//! they are written out here ([`ColourInfo2`], [`SetHdr`]; `wingdi.h` of the
//! Windows 11 SDK). Older versions refuse them, and get the older ones.

use super::{Display, Displays, Monitor, NO_HDR, NO_RATE, NOT_THERE, Name, labels};
use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO, DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL, DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
    DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_DEVICE_INFO_SET_ADVANCED_COLOR_STATE,
    DISPLAYCONFIG_DEVICE_INFO_TYPE, DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED, DISPLAYCONFIG_PATH_INFO,
    DISPLAYCONFIG_SDR_WHITE_LEVEL, DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE, DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE_0,
    DISPLAYCONFIG_SOURCE_DEVICE_NAME, DISPLAYCONFIG_TARGET_DEVICE_NAME, DisplayConfigGetDeviceInfo, DisplayConfigSetDeviceInfo,
    GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
};
use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, LUID};
use windows::Win32::Graphics::Gdi::{
    CDS_TEST, CDS_TYPE, ChangeDisplaySettingsExW, DEVMODEW, DISP_CHANGE, DISP_CHANGE_SUCCESSFUL, DM_BITSPERPEL, DM_DISPLAYFREQUENCY,
    DM_INTERLACED, DM_PELSHEIGHT, DM_PELSWIDTH, ENUM_CURRENT_SETTINGS, ENUM_DISPLAY_SETTINGS_MODE, EnumDisplaySettingsW,
};
use windows::core::HSTRING;

/// `DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO_2` and
/// `DISPLAYCONFIG_DEVICE_INFO_SET_HDR_STATE` (Windows 11 24H2).
const GET_COLOUR_INFO_2: DISPLAYCONFIG_DEVICE_INFO_TYPE = DISPLAYCONFIG_DEVICE_INFO_TYPE(15);
const SET_HDR_STATE: DISPLAYCONFIG_DEVICE_INFO_TYPE = DISPLAYCONFIG_DEVICE_INFO_TYPE(16);

/// `DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO_2`.
#[repr(C)]
#[derive(Default)]
struct ColourInfo2 {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    /// Bit 3: limited by policy; bit 4: HDR there; bit 5: HDR on (the user's switch).
    flags: u32,
    encoding: i32,
    bits_per_channel: u32,
    /// 0 SDR, 1 wide colour, 2 HDR.
    mode: i32,
}

/// `DISPLAYCONFIG_SET_HDR_STATE`.
#[repr(C)]
#[derive(Default)]
struct SetHdr {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    /// Bit 0: on.
    flags: u32,
}

/// Whether HDR is on by `flags` of [`ColourInfo2`]; `None` where there is none.
fn hdr_of_info_2(flags: u32) -> Option<bool> {
    let bit = |n: u32| flags >> n & 1 == 1;
    (bit(4) && !bit(3)).then(|| bit(5))
}

/// The same by the older request: bit 0 there, 1 on, 2 the panel is wide-colour
/// only, 3 turned off by force.
fn hdr_of_info(flags: u32) -> Option<bool> {
    let bit = |n: u32| flags >> n & 1 == 1;
    (bit(0) && !bit(2) && !bit(3)).then(|| bit(1))
}

/// A UTF-16 buffer up to its first NUL.
pub(crate) fn wide(s: &[u16]) -> String {
    let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    String::from_utf16_lossy(&s[..end])
}

fn active_paths() -> Option<Vec<DISPLAYCONFIG_PATH_INFO>> {
    for _ in 0..4 {
        let (mut path_count, mut mode_count) = (0u32, 0u32);
        // SAFETY: the counts are written by the call.
        let sizes = unsafe { GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count) };
        if sizes != ERROR_SUCCESS {
            return None;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
        // SAFETY: the buffers hold the number of elements passed in the counts.
        let result =
            unsafe { QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut path_count, paths.as_mut_ptr(), &mut mode_count, modes.as_mut_ptr(), None) };
        if result == ERROR_SUCCESS {
            paths.truncate(path_count as usize);
            return Some(paths);
        }
        if result != ERROR_INSUFFICIENT_BUFFER {
            return None;
        }
        // The configuration changed between the two calls; try again.
    }
    None
}

/// The header of a request packet `T`.
fn header<T>(kind: DISPLAYCONFIG_DEVICE_INFO_TYPE, adapter: LUID, id: u32) -> DISPLAYCONFIG_DEVICE_INFO_HEADER {
    DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: kind, size: size_of::<T>() as u32, adapterId: adapter, id }
}

/// Sends a request packet whose first field is its header (with `size` set to the
/// packet's size).
fn ask<T>(packet: &mut T) -> bool {
    // SAFETY: the packet starts with its header and the header's size covers it,
    // and the pointer is derived from the whole packet.
    unsafe { DisplayConfigGetDeviceInfo((packet as *mut T).cast()) == 0 }
}

/// Sends a packet that sets something, as [`ask`]; the error code otherwise.
fn tell<T>(packet: &T) -> Result<(), i32> {
    // SAFETY: as in `ask`; the packet is only read.
    match unsafe { DisplayConfigSetDeviceInfo((packet as *const T).cast()) } {
        0 => Ok(()),
        code => Err(code),
    }
}

/// The name of the monitor on `p`.
fn name_of(p: &DISPLAYCONFIG_PATH_INFO) -> Option<Name> {
    let (source_id, target_id) = ((p.sourceInfo.adapterId, p.sourceInfo.id), (p.targetInfo.adapterId, p.targetInfo.id));
    let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
        header: header::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>(DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, source_id.0, source_id.1),
        ..Default::default()
    };
    if !ask(&mut source) {
        return None;
    }
    let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME {
        header: header::<DISPLAYCONFIG_TARGET_DEVICE_NAME>(DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, target_id.0, target_id.1),
        ..Default::default()
    };
    let (friendly, path) = if ask(&mut target) {
        (wide(&target.monitorFriendlyDeviceName), wide(&target.monitorDevicePath))
    } else {
        (String::new(), String::new())
    };
    // The SDR white level belongs to the target (the monitor).
    let mut white = DISPLAYCONFIG_SDR_WHITE_LEVEL {
        header: header::<DISPLAYCONFIG_SDR_WHITE_LEVEL>(DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL, target_id.0, target_id.1),
        SDRWhiteLevel: 0,
    };
    let sdr_white = (ask(&mut white) && white.SDRWhiteLevel > 0).then(|| white.SDRWhiteLevel as f32 / 1000.0);
    Some(Name { device: wide(&source.viewGdiDeviceName), friendly, path, sdr_white })
}

pub(crate) fn names() -> Vec<Name> {
    active_paths().unwrap_or_default().iter().filter_map(name_of).collect()
}

/// Whether HDR is on on the monitor of `p`, and whether by the newer request.
fn hdr(p: &DISPLAYCONFIG_PATH_INFO) -> (Option<bool>, bool) {
    let (adapter, id) = (p.targetInfo.adapterId, p.targetInfo.id);
    let mut new = ColourInfo2 { header: header::<ColourInfo2>(GET_COLOUR_INFO_2, adapter, id), ..Default::default() };
    if ask(&mut new) {
        return (hdr_of_info_2(new.flags), true);
    }
    let mut old = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO {
        header: header::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>(DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO, adapter, id),
        ..Default::default()
    };
    if ask(&mut old) {
        // SAFETY: both of the union's views are the same 32 bits.
        return (hdr_of_info(unsafe { old.Anonymous.value }), false);
    }
    (None, false)
}

/// Whether `p` is a laptop's own panel, which has no cable to speak DDC/CI over.
fn built_in(p: &DISPLAYCONFIG_PATH_INFO) -> bool {
    [
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL,
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED,
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED,
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS,
    ]
    .contains(&p.targetInfo.outputTechnology)
}

/// The monitors on a cable, with their names and whether HDR is on: no display modes.
pub(crate) fn monitors() -> Vec<Monitor> {
    let paths = active_paths().unwrap_or_default();
    let (paths, names): (Vec<_>, Vec<_>) = paths.iter().filter_map(|p| Some((p, name_of(p)?))).unzip();
    let labels = labels(&names);
    let all = paths.into_iter().zip(names).zip(labels).filter(|((p, _), _)| !built_in(p));
    all.map(|((p, n), name)| Monitor { id: n.id().into(), name, hdr: hdr(&p).0 == Some(true) }).collect()
}

/// Display mode `n` of `device`, or the one shown now.
fn mode(device: &HSTRING, n: ENUM_DISPLAY_SETTINGS_MODE) -> Option<DEVMODEW> {
    let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
    // SAFETY: a terminated name, and a local whose size is set.
    unsafe { EnumDisplaySettingsW(device, n, &mut mode) }.as_bool().then_some(mode)
}

/// Whether mode `m` shows the same picture as `now`, only at another rate.
fn same_picture(m: &DEVMODEW, now: &DEVMODEW) -> bool {
    // SAFETY: every bit pattern is a valid number in this union.
    let interlaced = |m: &DEVMODEW| unsafe { m.Anonymous2.dmDisplayFlags } & DM_INTERLACED.0 != 0;
    (m.dmPelsWidth, m.dmPelsHeight, m.dmBitsPerPel) == (now.dmPelsWidth, now.dmPelsHeight, now.dmBitsPerPel) && interlaced(m) == interlaced(now)
}

/// The refresh rates of `device` with the picture of `now`, highest first.
fn rates(device: &HSTRING, now: &DEVMODEW) -> Vec<u32> {
    let mut out: Vec<u32> = (0..)
        .map_while(|n| mode(device, ENUM_DISPLAY_SETTINGS_MODE(n)))
        .filter(|m| same_picture(m, now))
        .map(|m| m.dmDisplayFrequency)
        // 0 and 1 stand for "the hardware's default".
        .filter(|hz| *hz > 1)
        .collect();
    out.sort_unstable_by(|a, b| b.cmp(a));
    out.dedup();
    out
}

/// Why Windows refused a mode, in words.
fn refused(code: DISP_CHANGE) -> String {
    format!("Windows refused the refresh rate (error {})", code.0)
}

pub(crate) struct WindowsDisplays;

impl WindowsDisplays {
    /// The monitor `id` means now, with its name.
    fn find(id: &str) -> Result<(DISPLAYCONFIG_PATH_INFO, Name), String> {
        active_paths()
            .unwrap_or_default()
            .into_iter()
            .find_map(|p| name_of(&p).filter(|n| n.is(id)).map(|n| (p, n)))
            .ok_or_else(|| NOT_THERE.to_string())
    }
}

impl Displays for WindowsDisplays {
    fn list(&mut self) -> Vec<Display> {
        let paths = active_paths().unwrap_or_default();
        let (paths, names): (Vec<_>, Vec<_>) = paths.iter().filter_map(|p| Some((p, name_of(p)?))).unzip();
        let labels = labels(&names);
        paths
            .into_iter()
            .zip(names)
            .zip(labels)
            .map(|((p, n), name)| {
                let device = HSTRING::from(n.device.as_str());
                let now = mode(&device, ENUM_CURRENT_SETTINGS);
                Display {
                    id: n.id().to_string(),
                    name,
                    width: now.as_ref().map_or(0, |m| m.dmPelsWidth),
                    height: now.as_ref().map_or(0, |m| m.dmPelsHeight),
                    hdr: hdr(p).0,
                    refresh: now.as_ref().map_or(0, |m| m.dmDisplayFrequency),
                    refresh_rates: now.map(|m| rates(&device, &m)).unwrap_or_default(),
                }
            })
            .collect()
    }

    fn set_hdr(&mut self, id: &str, on: bool) -> Result<(), String> {
        let (path, _) = Self::find(id)?;
        let (now, new) = hdr(&path);
        match now {
            None => return Err(NO_HDR.into()),
            Some(now) if now == on => return Ok(()),
            Some(_) => {}
        }
        let (adapter, id) = (path.targetInfo.adapterId, path.targetInfo.id);
        let set = if new {
            tell(&SetHdr { header: header::<SetHdr>(SET_HDR_STATE, adapter, id), flags: u32::from(on) })
        } else {
            tell(&DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE {
                header: header::<DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE>(DISPLAYCONFIG_DEVICE_INFO_SET_ADVANCED_COLOR_STATE, adapter, id),
                Anonymous: DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE_0 { value: u32::from(on) },
            })
        };
        set.map_err(|code| format!("Windows refused to change HDR (error {code})"))
    }

    fn set_refresh(&mut self, id: &str, hz: u32) -> Result<(), String> {
        let (_, name) = Self::find(id)?;
        let device = HSTRING::from(name.device.as_str());
        let now = mode(&device, ENUM_CURRENT_SETTINGS).ok_or("Windows doesn't tell the monitor's mode")?;
        if now.dmDisplayFrequency == hz {
            return Ok(());
        }
        // Only a rate Windows lists for the picture shown now.
        if !rates(&device, &now).contains(&hz) {
            return Err(NO_RATE.into());
        }
        let mut to = now;
        to.dmDisplayFrequency = hz;
        to.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_BITSPERPEL | DM_DISPLAYFREQUENCY;
        for flags in [CDS_TEST, CDS_TYPE(0)] {
            // SAFETY: a terminated name and a mode Windows gave, both alive for the
            // call. Without CDS_UPDATEREGISTRY nothing is saved.
            let done = unsafe { ChangeDisplaySettingsExW(&device, Some(&to), None, flags, None) };
            if done != DISP_CHANGE_SUCCESSFUL {
                return Err(refused(done));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hdr_from_windows_flags() {
        // 24H2: bit 4 there, 5 on, 3 limited by policy.
        assert_eq!(hdr_of_info_2(0b0001_0001), Some(false));
        assert_eq!(hdr_of_info_2(0b0011_0011), Some(true));
        assert_eq!(hdr_of_info_2(0b0011_1011), None, "a policy");
        assert_eq!(hdr_of_info_2(0b1100_0011), None, "wide colour only");
        // Before: bit 0 there, 1 on, 2 wide colour only, 3 off by force.
        assert_eq!(hdr_of_info(0b0001), Some(false));
        assert_eq!(hdr_of_info(0b0011), Some(true));
        assert_eq!(hdr_of_info(0b0111), None);
        assert_eq!(hdr_of_info(0), None);
    }

    #[test]
    fn the_packets_are_as_long_as_windows_says() {
        assert_eq!((size_of::<ColourInfo2>(), size_of::<SetHdr>()), (36, 24));
    }

    /// Reads this PC's monitors: nothing is set.
    #[test]
    fn this_pcs_monitors_can_be_listed() {
        for d in WindowsDisplays.list() {
            assert!(!d.id.is_empty() && !d.name.is_empty(), "{d:?}");
            assert!(d.refresh_rates.is_empty() || d.refresh_rates.contains(&d.refresh) || d.refresh < 2, "{d:?}");
        }
    }
}
