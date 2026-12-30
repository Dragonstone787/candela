//! Windows: DXGI desktop duplication, the operating system's own screen-capture
//! interface (OBS and Discord use it too). Nothing is injected into other
//! processes. Protected content arrives blacked out by Windows. The pictures are
//! downscaled on the GPU (`gpu`).
//!
//! `IDXGIOutput5::DuplicateOutput1` is asked for every format the downscale
//! reads (`formats`), so a fullscreen game's own back buffer can arrive as it is.
//! HDR desktops are duplicated as FP16 scRGB and tone mapped later using the
//! display's SDR white level. A picture in a format that can't be read switches
//! the monitor to `DuplicateOutput`, which always hands over 8-bit BGRA.
//!
//! This module also finds the monitor a target means for both Windows backends
//! ([`find`]) and lists the monitors.
//!
//! Needs Windows 10 1607 or later, and the service must run in the user's desktop
//! session (not as a session-0 Windows service).

use super::foreground::{self, Foreground};
use super::formats;
use super::gpu::{self, Downscaler, ReadError};
use super::{CaptureError, Grab, Session, log_changed};
use crate::MonitorInfo;
use crate::pipeline::Rotation;
use crate::tonemap::DEFAULT_SDR_WHITE;
use candela_core::screen::ScreenTarget;
use candela_displays::Name;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use windows::Win32::Foundation::E_ACCESSDENIED;
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020, DXGI_FORMAT, DXGI_MODE_ROTATION,
    DXGI_MODE_ROTATION_ROTATE90, DXGI_MODE_ROTATION_ROTATE180, DXGI_MODE_ROTATION_ROTATE270,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_NOT_CURRENTLY_AVAILABLE,
    DXGI_ERROR_NOT_FOUND, DXGI_ERROR_SESSION_DISCONNECTED, DXGI_ERROR_UNSUPPORTED,
    DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO, DXGI_OUTPUT_DESC, IDXGIAdapter1,
    IDXGIFactory1, IDXGIOutput, IDXGIOutput1, IDXGIOutput5, IDXGIOutput6, IDXGIOutputDuplication,
    IDXGIResource,
};
use windows::Win32::Graphics::Gdi::{DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW, HMONITOR};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
};
use windows::core::{Interface, PCWSTR};

fn lost(message: impl Into<String>) -> CaptureError {
    CaptureError::lost(message)
}

/// A failed call as a lost capture that keeps its HRESULT for the log.
fn failed(what: &str, e: &windows::core::Error) -> CaptureError {
    CaptureError::Lost {
        message: format!("{what}: {e}"),
        code: Some(e.code().0),
    }
}

/// A UTF-16 buffer up to its first NUL.
pub(super) fn wide(s: &[u16]) -> String {
    let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    String::from_utf16_lossy(&s[..end])
}

/// Makes the current thread per-monitor DPI aware, so DXGI reports physical pixels
/// and `DuplicateOutput1` works; restores the previous awareness on drop.
struct DpiAwareness(DPI_AWARENESS_CONTEXT);

impl DpiAwareness {
    fn per_monitor() -> Self {
        // SAFETY: plain Win32 call; it returns the previous context (null on failure).
        Self(unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) })
    }
}

impl Drop for DpiAwareness {
    fn drop(&mut self) {
        if !self.0.0.is_null() {
            // SAFETY: restores the context returned by the earlier call.
            unsafe { SetThreadDpiAwarenessContext(self.0) };
        }
    }
}

/// A monitor as DXGI sees it.
struct Output {
    adapter: IDXGIAdapter1,
    output: IDXGIOutput,
    desc: DXGI_OUTPUT_DESC,
    hdr: bool,
}

/// Outputs attached to the desktop, in DXGI order: adapter 0's first output is the
/// primary monitor. This order defines the capture index.
fn outputs() -> windows::core::Result<Vec<Output>> {
    // SAFETY: the calls below are plain COM calls on valid interfaces.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        let mut list = Vec::new();
        for a in 0u32.. {
            let adapter = match factory.EnumAdapters1(a) {
                Ok(adapter) => adapter,
                Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
                Err(e) => return Err(e),
            };
            for o in 0u32.. {
                let output = match adapter.EnumOutputs(o) {
                    Ok(output) => output,
                    Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
                    Err(e) => return Err(e),
                };
                let desc = output.GetDesc()?;
                if !desc.AttachedToDesktop.as_bool() {
                    continue;
                }
                // HDR is on when the output uses the ST.2084 (PQ) colour space.
                let hdr = output
                    .cast::<IDXGIOutput6>()
                    .ok()
                    .and_then(|o6| o6.GetDesc1().ok())
                    .is_some_and(|d| d.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020);
                list.push(Output {
                    adapter: adapter.clone(),
                    output,
                    desc,
                    hdr,
                });
            }
        }
        Ok(list)
    }
}

fn find_name<'a>(names: &'a [Name], desc: &DXGI_OUTPUT_DESC) -> Option<&'a Name> {
    let device = wide(&desc.DeviceName);
    names.iter().find(|n| n.device.eq_ignore_ascii_case(&device))
}

/// A monitor's stable id: its device path, or (when the display configuration
/// doesn't name one, as for some virtual displays) its GDI device name.
fn monitor_id(names: &[Name], desc: &DXGI_OUTPUT_DESC) -> String {
    find_name(names, desc)
        .map(|n| n.id().to_string())
        .unwrap_or_else(|| wide(&desc.DeviceName))
}

pub(crate) fn list_monitors() -> Vec<MonitorInfo> {
    let _dpi = DpiAwareness::per_monitor();
    let outputs = match outputs() {
        Ok(outputs) => outputs,
        Err(e) => {
            tracing::warn!("listing monitors failed: {e}");
            return Vec::new();
        }
    };
    let names = candela_displays::names();
    outputs
        .iter()
        .enumerate()
        .map(|(i, o)| {
            let r = o.desc.DesktopCoordinates;
            let name = find_name(&names, &o.desc)
                .map(|n| n.friendly.clone())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| {
                    wide(&o.desc.DeviceName)
                        .trim_start_matches(r"\\.\")
                        .to_string()
                });
            MonitorInfo {
                index: i as u32,
                id: monitor_id(&names, &o.desc),
                name,
                width: r.right.saturating_sub(r.left).max(0) as u32,
                height: r.bottom.saturating_sub(r.top).max(0) as u32,
                // The primary monitor's top-left corner is the desktop origin.
                primary: r.left == 0 && r.top == 0,
                hdr: o.hdr,
            }
        })
        .collect()
}

/// The monitor a target means now, with what both Windows backends need to
/// capture it.
pub(super) struct Monitor {
    /// Its capture index, and every monitor's id now.
    pub(super) screen: u32,
    pub(super) monitors: Arc<[String]>,
    pub(super) adapter: IDXGIAdapter1,
    pub(super) output: IDXGIOutput,
    pub(super) desc: DXGI_OUTPUT_DESC,
    pub(super) hdr: bool,
    /// scRGB value of the display's SDR white.
    pub(super) sdr_white: f32,
}

impl Monitor {
    /// Its GDI device name (`\\.\DISPLAY2`).
    pub(super) fn gdi(&self) -> String {
        wide(&self.desc.DeviceName)
    }

    pub(super) fn id(&self) -> &str {
        &self.monitors[self.screen as usize]
    }

    /// Its handle, for the window in front.
    pub(super) fn handle(&self) -> HMONITOR {
        self.desc.Monitor
    }

    /// Its display mode and colour now, and its adapter, for the log.
    pub(super) fn describe(&self) -> String {
        let mut mode = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        // SAFETY: the device name is NUL-terminated and the mode a local whose
        // size is set.
        let current = unsafe {
            EnumDisplaySettingsW(
                PCWSTR(self.desc.DeviceName.as_ptr()),
                ENUM_CURRENT_SETTINGS,
                &mut mode,
            )
        }
        .as_bool();
        let mode = if current {
            format!(
                "{}x{} at {} Hz, {} bits per pixel",
                mode.dmPelsWidth, mode.dmPelsHeight, mode.dmDisplayFrequency, mode.dmBitsPerPel
            )
        } else {
            "unknown".into()
        };
        // SAFETY: plain query on a valid output.
        let colour = self
            .output
            .cast::<IDXGIOutput6>()
            .ok()
            .and_then(|o| unsafe { o.GetDesc1() }.ok())
            .map(|d| format!(", {} bits per colour, colour space {}", d.BitsPerColor, d.ColorSpace.0))
            .unwrap_or_default();
        format!(
            "display mode {mode}{colour}, HDR {}, SDR white {:.2}; adapter {}",
            if self.hdr { "on" } else { "off" },
            self.sdr_white,
            gpu::adapter_name(&self.adapter)
        )
    }
}

/// Finds the monitor `target` means now: the one with its id while that is
/// connected, else the one at its index.
pub(super) fn find(target: &ScreenTarget) -> Result<Monitor, CaptureError> {
    // The capture thread stays per-monitor DPI aware for good.
    std::mem::forget(DpiAwareness::per_monitor());
    let outputs = outputs().map_err(|e| failed("listing monitors", &e))?;
    let names = candela_displays::names();
    let monitors: Arc<[String]> = outputs
        .iter()
        .map(|o| monitor_id(&names, &o.desc))
        .collect();
    let screen = target.resolve(&monitors);
    let out = outputs
        .into_iter()
        .nth(screen as usize)
        .ok_or_else(|| lost(format!("screen {screen} is not connected")))?;
    // On an HDR monitor scRGB 1.0 is 80 nits and SDR white is where the display
    // settings put it. On an SDR monitor 1.0 is the display's white: an FP16
    // picture there is a fullscreen game's own.
    let sdr_white = if out.hdr {
        find_name(&names, &out.desc)
            .and_then(|n| n.sdr_white)
            .unwrap_or(DEFAULT_SDR_WHITE)
    } else {
        1.0
    };
    Ok(Monitor {
        screen,
        monitors,
        adapter: out.adapter,
        output: out.output,
        desc: out.desc,
        hdr: out.hdr,
        sdr_white,
    })
}

fn duplicate_error(e: &windows::core::Error) -> CaptureError {
    let code = e.code();
    let message = if code == E_ACCESSDENIED {
        "no access to the desktop (secure desktop: UAC prompt or lock screen)".into()
    } else if code == DXGI_ERROR_NOT_CURRENTLY_AVAILABLE {
        "too many applications are capturing the screen (Windows allows four)".into()
    } else if code == DXGI_ERROR_SESSION_DISCONNECTED {
        "the session is disconnected (remote desktop)".into()
    } else if code == DXGI_ERROR_UNSUPPORTED {
        "the current display mode can't be captured".into()
    } else {
        format!("starting desktop duplication: {e}")
    };
    let code = Some(code.0);
    if e.code() == E_ACCESSDENIED {
        CaptureError::NoAccess { message, code }
    } else {
        CaptureError::Lost { message, code }
    }
}

/// Monitors (by id) whose pictures came in a format that can't be read: they are
/// duplicated with `DuplicateOutput`, which always hands over 8-bit BGRA, for as
/// long as Candela runs.
static EIGHT_BIT: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn eight_bit(id: &str) -> bool {
    EIGHT_BIT
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .any(|m| m == id)
}

/// Starts desktop duplication, asking for every format the downscale reads (HDR
/// monitors for FP16 scRGB first), or only for 8-bit BGRA (`eight_bit`). Returns
/// it and how it was asked for, for the log.
fn duplicate(
    output: &IDXGIOutput,
    device: &ID3D11Device,
    hdr: bool,
    eight_bit: bool,
) -> Result<(IDXGIOutputDuplication, String), CaptureError> {
    if !eight_bit && let Ok(output5) = output.cast::<IDXGIOutput5>() {
        let list = formats::duplication_formats(hdr);
        let wanted: Vec<DXGI_FORMAT> = list.iter().map(|&f| DXGI_FORMAT(f)).collect();
        // SAFETY: valid interfaces; the format list outlives the call.
        match unsafe { output5.DuplicateOutput1(device, 0, &wanted) } {
            Ok(duplication) => {
                let names: Vec<String> = list.iter().map(|&f| formats::name(f)).collect();
                return Ok((duplication, format!("DuplicateOutput1, {}", names.join(" "))));
            }
            // DuplicateOutput gives an 8-bit copy, which clips HDR highlights.
            Err(e) if hdr => tracing::warn!("HDR capture unavailable ({e}), using 8-bit capture"),
            Err(e) => tracing::debug!("DuplicateOutput1 failed ({e}), trying DuplicateOutput"),
        }
    }
    let output1: IDXGIOutput1 = output.cast().map_err(|_| {
        CaptureError::Unsupported("desktop duplication needs Windows 8 or later".into())
    })?;
    // SAFETY: valid interfaces.
    unsafe { output1.DuplicateOutput(device) }
        .map(|duplication| (duplication, "DuplicateOutput, 8-bit BGRA".into()))
        .map_err(|e| duplicate_error(&e))
}

fn rotation(r: DXGI_MODE_ROTATION) -> Rotation {
    if r == DXGI_MODE_ROTATION_ROTATE90 {
        Rotation::Rotate90
    } else if r == DXGI_MODE_ROTATION_ROTATE180 {
        Rotation::Rotate180
    } else if r == DXGI_MODE_ROTATION_ROTATE270 {
        Rotation::Rotate270
    } else {
        Rotation::Identity
    }
}

/// The last capture opened, as logged (see [`log_changed`]).
static LAST_OPEN: Mutex<String> = Mutex::new(String::new());

/// Opens desktop duplication of the monitor `target` means now.
pub(crate) fn open(target: &ScreenTarget) -> Result<Box<dyn Session>, CaptureError> {
    let m = find(target)?;
    let (device, context) = gpu::create_device(&m.adapter)?;
    let (duplication, asked) = duplicate(&m.output, &device, m.hdr, eight_bit(m.id()))?;
    // SAFETY: valid interface.
    let desc = unsafe { duplication.GetDesc() };
    let mode = &desc.ModeDesc;
    let refresh = if mode.RefreshRate.Denominator == 0 {
        0.0
    } else {
        f64::from(mode.RefreshRate.Numerator) / f64::from(mode.RefreshRate.Denominator)
    };
    log_changed(
        &LAST_OPEN,
        format!(
            "capturing {} (screen {}) with DXGI desktop duplication ({asked}): {}x{} {} at {refresh:.2} Hz, \
             rotation {}, image in system memory {}; {}",
            m.gdi(),
            m.screen,
            mode.Width,
            mode.Height,
            formats::name(mode.Format.0),
            desc.Rotation.0,
            desc.DesktopImageInSystemMemory.as_bool(),
            m.describe()
        ),
    );
    Ok(Box::new(DxgiSession {
        screen: m.screen,
        monitor: m.handle(),
        monitors: m.monitors,
        gpu: Downscaler::new(device, context),
        duplication,
        rotation: rotation(desc.Rotation),
        sdr_white: m.sdr_white,
        holding: false,
        delivered: false,
    }))
}

struct DxgiSession {
    /// The capture index of the monitor, and every monitor's id at opening.
    screen: u32,
    monitors: Arc<[String]>,
    /// The monitor's handle, for the window in front.
    monitor: HMONITOR,
    gpu: Downscaler,
    duplication: IDXGIOutputDuplication,
    rotation: Rotation,
    sdr_white: f32,
    /// A frame is acquired and not yet released.
    holding: bool,
    /// At least one picture was delivered.
    delivered: bool,
}

fn acquire_error(e: &windows::core::Error) -> CaptureError {
    let message = if e.code() == DXGI_ERROR_ACCESS_LOST {
        "access lost (display mode change, UAC prompt or fullscreen switch)".into()
    } else {
        format!("capturing a frame: {e}")
    };
    CaptureError::Lost {
        message,
        code: Some(e.code().0),
    }
}

impl DxgiSession {
    /// The explicit fallback for a picture that can't be read (`why`): this
    /// monitor is duplicated in 8-bit BGRA from the next opening on.
    fn eight_bit_from_now_on(&self, why: String) -> CaptureError {
        let id = &self.monitors[self.screen as usize];
        let mut list = EIGHT_BIT.lock().unwrap_or_else(PoisonError::into_inner);
        if !list.contains(id) {
            tracing::warn!(
                screen = self.screen,
                "screen capture: {why}; this monitor is captured in 8-bit BGRA (DuplicateOutput) from now on"
            );
            list.push(id.clone());
        }
        lost(format!("{why}; switching to 8-bit capture"))
    }
}

impl Session for DxgiSession {
    fn backend(&self) -> &'static str {
        "dxgi"
    }

    fn screen(&self) -> u32 {
        self.screen
    }

    fn monitors(&self) -> Option<Arc<[String]>> {
        Some(Arc::clone(&self.monitors))
    }

    fn grab(&mut self, timeout: Duration) -> Result<Grab, CaptureError> {
        // Holding the last frame until now spares Windows copying updates we would
        // never look at; it must be released before acquiring the next one.
        if std::mem::take(&mut self.holding) {
            // SAFETY: a frame is held.
            unsafe { self.duplication.ReleaseFrame() }.map_err(|e| acquire_error(&e))?;
        }
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource: Option<IDXGIResource> = None;
        let ms = u32::try_from(timeout.as_millis())
            .unwrap_or(u32::MAX)
            .min(500);
        // SAFETY: out-pointers to locals.
        if let Err(e) = unsafe {
            self.duplication
                .AcquireNextFrame(ms, &mut info, &mut resource)
        } {
            // A timeout means a static screen: the last picture stays valid.
            return if e.code() == DXGI_ERROR_WAIT_TIMEOUT {
                Ok(Grab::Unchanged)
            } else {
                Err(acquire_error(&e))
            };
        }
        self.holding = true;
        // LastPresentTime 0: only the mouse pointer changed. The first frame after
        // starting is always read, so a static screen still gets a picture.
        if info.LastPresentTime == 0 && self.delivered {
            return Ok(Grab::Unchanged);
        }
        let Some(resource) = resource else {
            return Ok(Grab::Unchanged);
        };
        let desktop: ID3D11Texture2D = resource
            .cast()
            .map_err(|e| failed("desktop image", &e))?;
        let frame = match self
            .gpu
            .read_small(&desktop, None, self.rotation, self.sdr_white)
        {
            Ok(frame) => frame,
            Err(ReadError::Failed(e)) => return Err(e),
            Err(ReadError::Format(why)) => return Err(self.eight_bit_from_now_on(why)),
        };
        self.delivered = true;
        Ok(Grab::Frame(frame))
    }

    fn foreground(&self, name: bool) -> Option<Foreground> {
        foreground::query(self.monitor, name)
    }
}

impl Drop for DxgiSession {
    fn drop(&mut self) {
        if self.holding {
            // SAFETY: a frame is held; releasing it before the duplication goes away.
            let _ = unsafe { self.duplication.ReleaseFrame() };
        }
    }
}
