//! Windows: the monitors' brightness with its monitor configuration functions
//! (`dxva2.dll`): the physical monitors behind a display, and the VCP code 0x10 of each.
//!
//! The calls are Windows' own; it speaks DDC/CI with the monitor through the graphics
//! driver. A display that several monitors mirror has all of them, in an order that isn't
//! documented, so none of those is set.

use crate::light::{Light, Lights, MIRRORED, Monitor, NO_ANSWER, NONSENSE, PAUSE, TRIES};
use crate::win::{monitors, names};
use crate::NOT_THERE;
use windows::Win32::Devices::Display::{
    DestroyPhysicalMonitors, GetNumberOfPhysicalMonitorsFromHMONITOR, GetPhysicalMonitorsFromHMONITOR, GetVCPFeatureAndVCPFeatureReply,
    PHYSICAL_MONITOR, SetVCPFeature,
};
use windows::Win32::Foundation::{HANDLE, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW};
use windows::core::BOOL;

/// "Luminance" in VESA's MCCS.
const BRIGHTNESS: u8 = 0x10;

/// The handles of the monitors behind a display, closed when dropped.
struct Physical(Vec<PHYSICAL_MONITOR>);

impl Drop for Physical {
    fn drop(&mut self) {
        // SAFETY: the handles Windows gave, used no more.
        let _ = unsafe { DestroyPhysicalMonitors(&self.0) };
    }
}

impl Physical {
    /// Those of monitor `id`.
    fn of(id: &str) -> Result<Physical, String> {
        let names = names();
        let name = names.iter().find(|n| n.is(id)).ok_or(NOT_THERE)?;
        if names.iter().filter(|n| n.device == name.device).count() > 1 {
            return Err(MIRRORED.into());
        }
        let display = display(&name.device).ok_or(NOT_THERE)?;
        let mut n = 0u32;
        // SAFETY: a display Windows just listed; the count is written by the call.
        unsafe { GetNumberOfPhysicalMonitorsFromHMONITOR(display, &mut n) }.map_err(|_| NO_ANSWER)?;
        let mut list = vec![PHYSICAL_MONITOR::default(); n as usize];
        if list.is_empty() {
            return Err(NO_ANSWER.into());
        }
        // SAFETY: room for as many as Windows said there are.
        unsafe { GetPhysicalMonitorsFromHMONITOR(display, &mut list) }.map_err(|_| NO_ANSWER)?;
        Ok(Physical(list))
    }

    fn handles(&self) -> Vec<HANDLE> {
        // (The structure is packed: its fields are copied, not referred to.)
        self.0.iter().map(|m| m.hPhysicalMonitor).collect()
    }
}

/// The display Windows calls `device` (`\\.\DISPLAY1`).
fn display(device: &str) -> Option<HMONITOR> {
    struct Search<'a> {
        device: &'a str,
        found: Option<HMONITOR>,
    }
    unsafe extern "system" fn one(monitor: HMONITOR, _: HDC, _: *mut RECT, search: LPARAM) -> BOOL {
        // SAFETY: the pointer `display` passes, alive for the enumeration, on this thread.
        let search = unsafe { &mut *(search.0 as *mut Search<'_>) };
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        // SAFETY: the size says it is the longer structure, which starts with the shorter.
        let read = unsafe { GetMonitorInfoW(monitor, (&raw mut info).cast::<MONITORINFO>()) }.as_bool();
        if read && crate::win::wide(&info.szDevice).eq_ignore_ascii_case(search.device) {
            search.found = Some(monitor);
        }
        search.found.is_none().into()
    }
    let mut search = Search { device, found: None };
    // SAFETY: the callback's type is the one asked for, and `search` outlives the call.
    // (It answers "failed" when the callback ended it.)
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(one), LPARAM(&raw mut search as isize)) };
    search.found
}

pub(crate) struct WindowsLights;

impl Lights for WindowsLights {
    fn monitors(&self) -> Vec<Monitor> {
        monitors()
    }

    fn read(&self, id: &str) -> Result<Light, String> {
        let monitors = Physical::of(id)?;
        let mut why = NO_ANSWER;
        for n in 0..TRIES {
            if n > 0 {
                std::thread::sleep(PAUSE);
            }
            for handle in monitors.handles() {
                let (mut now, mut max) = (0u32, 0u32);
                // SAFETY: a handle that is open, and two numbers the call writes.
                if unsafe { GetVCPFeatureAndVCPFeatureReply(handle, BRIGHTNESS, None, &mut now, Some(&mut max)) } == 0 {
                    continue;
                }
                match Light::sane(now, max) {
                    Some(light) => return Ok(light),
                    None => why = NONSENSE,
                }
            }
        }
        Err(why.into())
    }

    fn write(&self, id: &str, value: u32) -> Result<(), String> {
        let monitors = Physical::of(id)?;
        // A write that didn't arrive is sent again; one that did, never.
        for n in 0..TRIES {
            if n > 0 {
                std::thread::sleep(PAUSE);
            }
            // SAFETY: a handle that is open.
            if monitors.handles().into_iter().any(|handle| unsafe { SetVCPFeature(handle, BRIGHTNESS, value) } != 0) {
                return Ok(());
            }
        }
        Err(NO_ANSWER.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reads this PC's monitors, where they answer: nothing is set.
    #[test]
    fn this_pcs_monitors_can_be_asked() {
        for m in WindowsLights.monitors() {
            assert!(!m.id.is_empty() && !m.name.is_empty(), "{m:?}");
            assert!(WindowsLights.read(&m.id).is_ok_and(|l| l.percent() <= 100) || WindowsLights.read(&m.id).is_err());
        }
        assert_eq!(WindowsLights.read("no such monitor"), Err(NOT_THERE.into()));
    }
}
