//! Windows: Windows.Graphics.Capture, the fallback while a game keeps taking the
//! screen away from desktop duplication (exclusive fullscreen). It captures what
//! Windows composes for the monitor through the operating system's capture
//! interface (the one the Snipping Tool and the Xbox Game Bar use); nothing is
//! injected into other processes. The pictures go through the same GPU
//! downscale as desktop duplication's (`gpu`).
//!
//! The frame pool is free-threaded: frames arrive on the pool's own thread,
//! which only wakes the capture thread; that one takes the newest frame.
//!
//! Needs Windows 10 1903 or later (monitor capture). Windows draws a yellow
//! border around a captured monitor; Windows 10 2104 (build 20348) and later let
//! a capture say it needs none, which Windows may still overrule.

use super::dxgi::{self, Monitor};
use super::foreground::{self, Foreground};
use super::formats;
use super::gpu::{self, Downscaler, ReadError};
use super::{CaptureError, Grab, Session, log_changed};
use crate::pipeline::Rotation;
use candela_core::screen::ScreenTarget;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};
use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::{
    Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem,
    GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Graphics::Direct3D11::{ID3D11DeviceContext, ID3D11Multithread, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_MODE_ROTATION_ROTATE90, DXGI_MODE_ROTATION_ROTATE270,
};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::core::{IInspectable, Interface};

/// Frames the pool holds: one being read while the next arrives.
const BUFFERS: i32 = 2;

fn failed(what: &str, e: &windows::core::Error) -> CaptureError {
    CaptureError::Lost {
        message: format!("Windows.Graphics.Capture, {what}: {e}"),
        code: Some(e.code().0),
    }
}

/// Raised on the frame pool's thread when a frame arrives or the monitor goes
/// away; the capture thread waits for it.
#[derive(Default)]
struct Signal {
    raised: Mutex<bool>,
    wake: Condvar,
}

impl Signal {
    fn raise(&self) {
        *self.raised.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.wake.notify_all();
    }

    /// Waits until raised or `deadline`; true (and lowered again) when raised.
    fn wait_until(&self, deadline: Instant) -> bool {
        let mut raised = self.raised.lock().unwrap_or_else(PoisonError::into_inner);
        while !*raised {
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            raised = self
                .wake
                .wait_timeout(raised, deadline - now)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        *raised = false;
        true
    }
}

/// The newest capture item, kept while nothing is captured too. Making one while no
/// other is alive opens a connection to Windows' capture service (an ALPC port) that
/// stays open for good when the item goes, and an opening of the capture left two
/// (measured on Windows 11). With one alive an opening leaves nothing. An item alone
/// captures nothing.
static KEPT: Mutex<Option<GraphicsCaptureItem>> = Mutex::new(None);

/// The last capture opened, as logged (see [`log_changed`]).
static LAST_OPEN: Mutex<String> = Mutex::new(String::new());

/// Serialises the device's use: the frame pool works with it on its own thread
/// while the capture thread averages pictures.
fn protect(context: &ID3D11DeviceContext) {
    // SAFETY: plain calls on a valid context.
    let protected = context
        .cast::<ID3D11Multithread>()
        .map(|m| unsafe { m.SetMultithreadProtected(true) });
    if let Err(e) = protected {
        tracing::debug!("Direct3D multithread protection unavailable: {e}");
    }
}

/// The Direct3D device as Windows.Graphics.Capture takes it.
fn winrt_device(gpu: &Downscaler) -> windows::core::Result<IDirect3DDevice> {
    let dxgi: IDXGIDevice = gpu.device().cast()?;
    // SAFETY: a valid DXGI device; the WinRT device takes its own reference.
    let device: IInspectable = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }?;
    device.cast()
}

/// Opens Windows.Graphics.Capture of the monitor `target` means now.
pub(super) fn open(target: &ScreenTarget) -> Result<Box<dyn Session>, CaptureError> {
    // Windows Runtime calls need COM: the process joins the multithreaded
    // apartment for good (an error here shows in the calls below).
    let _ = windows::core::init_mta();
    if !GraphicsCaptureSession::IsSupported().unwrap_or(false) {
        return Err(CaptureError::Unsupported(
            "Windows.Graphics.Capture is not available on this system".into(),
        ));
    }
    let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
        .map_err(|e| {
            CaptureError::Unsupported(format!(
                "Windows.Graphics.Capture can't capture monitors here (it needs Windows 10 1903 or later): {e}"
            ))
        })?;
    let m = dxgi::find(target)?;
    let (device, context) = gpu::create_device(&m.adapter)?;
    protect(&context);
    let gpu = Downscaler::new(device, context);
    let d3d = winrt_device(&gpu).map_err(|e| failed("handing it the Direct3D device", &e))?;
    // SAFETY: the monitor handle comes from DXGI just now.
    let item: GraphicsCaptureItem = unsafe { interop.CreateForMonitor(m.handle()) }
        .map_err(|e| failed("capturing the monitor", &e))?;
    // (The one before goes only now, with the new one alive.)
    *KEPT.lock().unwrap_or_else(PoisonError::into_inner) = Some(item.clone());
    let size = item.Size().map_err(|e| failed("the monitor's size", &e))?;
    // HDR monitors in FP16 scRGB, as desktop duplication captures them.
    let format = if m.hdr {
        DirectXPixelFormat::R16G16B16A16Float
    } else {
        DirectXPixelFormat::B8G8R8A8UIntNormalized
    };
    let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&d3d, format, BUFFERS, size)
        .map_err(|e| failed("creating the frame pool", &e))?;
    let capture = pool
        .CreateCaptureSession(&item)
        .map_err(|e| failed("starting a capture session", &e))?;
    let mut session = WgcSession {
        screen: m.screen,
        monitor: m.handle(),
        desktop: desktop_size(&m),
        rotated: rotated(&m),
        monitors: Arc::clone(&m.monitors),
        sdr_white: m.sdr_white,
        gpu,
        d3d,
        item,
        pool,
        capture,
        format,
        size,
        signal: Arc::new(Signal::default()),
        closed: Arc::new(AtomicBool::new(false)),
        arrived: None,
        gone: None,
    };
    session.start(&m)?;
    Ok(Box::new(session))
}

/// The monitor's desktop size, which a picture upright has.
fn desktop_size(m: &Monitor) -> (i32, i32) {
    let r = m.desc.DesktopCoordinates;
    (r.right - r.left, r.bottom - r.top)
}

/// The monitor's rotation when it is turned a quarter (portrait).
fn rotated(m: &Monitor) -> Option<Rotation> {
    let r = m.desc.Rotation;
    if r == DXGI_MODE_ROTATION_ROTATE90 {
        Some(Rotation::Rotate90)
    } else if r == DXGI_MODE_ROTATION_ROTATE270 {
        Some(Rotation::Rotate270)
    } else {
        None
    }
}

struct WgcSession {
    /// The capture index of the monitor, and every monitor's id at opening.
    screen: u32,
    monitors: Arc<[String]>,
    /// The monitor's handle, for the window in front.
    monitor: HMONITOR,
    /// The monitor's desktop size and quarter turn, to tell whether pictures
    /// arrive upright.
    desktop: (i32, i32),
    rotated: Option<Rotation>,
    sdr_white: f32,
    gpu: Downscaler,
    d3d: IDirect3DDevice,
    item: GraphicsCaptureItem,
    pool: Direct3D11CaptureFramePool,
    capture: GraphicsCaptureSession,
    format: DirectXPixelFormat,
    /// The size of the pool's frames.
    size: SizeInt32,
    signal: Arc<Signal>,
    /// The monitor can't be captured any more (disconnected).
    closed: Arc<AtomicBool>,
    /// The event registrations to remove when the session ends.
    arrived: Option<i64>,
    gone: Option<i64>,
}

impl WgcSession {
    /// Listens for frames and the monitor going away, sets the capture up and
    /// starts it.
    fn start(&mut self, m: &Monitor) -> Result<(), CaptureError> {
        let signal = Arc::clone(&self.signal);
        let handler = TypedEventHandler::<Direct3D11CaptureFramePool, IInspectable>::new(
            move |_, _| {
                signal.raise();
                Ok(())
            },
        );
        self.arrived = Some(
            self.pool
                .FrameArrived(&handler)
                .map_err(|e| failed("listening for frames", &e))?,
        );
        let (signal, closed) = (Arc::clone(&self.signal), Arc::clone(&self.closed));
        let handler = TypedEventHandler::<GraphicsCaptureItem, IInspectable>::new(move |_, _| {
            closed.store(true, Ordering::Release);
            signal.raise();
            Ok(())
        });
        self.gone = Some(
            self.item
                .Closed(&handler)
                .map_err(|e| failed("watching the monitor", &e))?,
        );
        // Windows 10 2004 and later: the pointer isn't part of the picture.
        let pointer = self.capture.SetIsCursorCaptureEnabled(false).is_ok();
        // Windows 10 2104 (build 20348) and later: no yellow border around the
        // monitor, unless Windows wants one anyway (it asks packaged apps for the
        // user's consent first; Candela never asks, which would put a prompt over
        // the game). Earlier versions always draw it.
        let border = match self
            .capture
            .SetIsBorderRequired(false)
            .and_then(|()| self.capture.IsBorderRequired())
        {
            Ok(false) => "border not required".to_string(),
            Ok(true) => "border required by Windows".to_string(),
            Err(e) => format!("border always drawn here ({e})"),
        };
        self.capture
            .StartCapture()
            .map_err(|e| failed("starting the capture", &e))?;
        log_changed(
            &LAST_OPEN,
            format!(
                "capturing {} (screen {}) with Windows.Graphics.Capture: {}x{} {}, pointer left out {pointer}, \
                 {border}; {}",
                m.gdi(),
                m.screen,
                self.size.Width,
                self.size.Height,
                formats::name(self.format.0),
                m.describe()
            ),
        );
        Ok(())
    }

    /// The newest frame in the pool; older ones go back to it.
    fn newest(&self) -> Result<Option<Direct3D11CaptureFrame>, CaptureError> {
        let mut newest: Option<Direct3D11CaptureFrame> = None;
        loop {
            match self.pool.TryGetNextFrame() {
                Ok(frame) => {
                    if let Some(older) = newest.replace(frame) {
                        let _ = older.Close();
                    }
                }
                // No frame (a null one): the pool is empty.
                Err(e) if e.code().is_ok() => return Ok(newest),
                Err(e) => return Err(failed("taking a frame", &e)),
            }
        }
    }

    fn read(&mut self, frame: &Direct3D11CaptureFrame) -> Result<Grab, CaptureError> {
        let size = frame
            .ContentSize()
            .map_err(|e| failed("the frame's size", &e))?;
        if size.Width <= 0 || size.Height <= 0 {
            return Ok(Grab::Unchanged);
        }
        if (size.Width, size.Height) != (self.size.Width, self.size.Height) {
            // The monitor's resolution changed: new buffers of the new size, whose
            // frames follow.
            self.pool
                .Recreate(&self.d3d, self.format, BUFFERS, size)
                .map_err(|e| failed("resizing the frame pool", &e))?;
            self.size = size;
            return Ok(Grab::Unchanged);
        }
        let surface = frame
            .Surface()
            .and_then(|s| s.cast::<IDirect3DDxgiInterfaceAccess>())
            // SAFETY: the surface wraps a Direct3D 11 texture of our device.
            .and_then(|access| unsafe { access.GetInterface::<ID3D11Texture2D>() })
            .map_err(|e| failed("the frame's picture", &e))?;
        // A portrait monitor's picture should arrive upright; if it arrives as the
        // monitor scans it out (sides swapped), turn it like desktop duplication's.
        let (w, h) = self.desktop;
        let rotation = match self.rotated {
            Some(r) if w != h && (size.Width, size.Height) == (h, w) => r,
            _ => Rotation::Identity,
        };
        let area = (size.Width as u32, size.Height as u32);
        match self
            .gpu
            .read_small(&surface, Some(area), rotation, self.sdr_white)
        {
            Ok(raw) => Ok(Grab::Frame(raw)),
            Err(ReadError::Failed(e)) => Err(e),
            // The pool's format is one asked for; only the GPU can refuse it.
            Err(ReadError::Format(why)) => Err(CaptureError::lost(why)),
        }
    }
}

impl Session for WgcSession {
    fn backend(&self) -> &'static str {
        "wgc"
    }

    fn screen(&self) -> u32 {
        self.screen
    }

    fn monitors(&self) -> Option<Arc<[String]>> {
        Some(Arc::clone(&self.monitors))
    }

    fn grab(&mut self, timeout: Duration) -> Result<Grab, CaptureError> {
        let deadline = Instant::now() + timeout.min(Duration::from_millis(500));
        loop {
            if self.closed.load(Ordering::Acquire) {
                return Err(CaptureError::lost(
                    "Windows.Graphics.Capture: the monitor can't be captured any more",
                ));
            }
            if let Some(frame) = self.newest()? {
                let grab = self.read(&frame);
                // Back to the pool for the next picture.
                let _ = frame.Close();
                return grab;
            }
            // Nothing new before the deadline: the screen didn't change.
            if !self.signal.wait_until(deadline) {
                return Ok(Grab::Unchanged);
            }
        }
    }

    fn foreground(&self, name: bool) -> Option<Foreground> {
        foreground::query(self.monitor, name)
    }
}

impl Drop for WgcSession {
    fn drop(&mut self) {
        // Nothing to do about errors: the capture goes away either way.
        let _ = self.capture.Close();
        if let Some(token) = self.arrived {
            let _ = self.pool.RemoveFrameArrived(token);
        }
        if let Some(token) = self.gone {
            let _ = self.item.RemoveClosed(token);
        }
        let _ = self.pool.Close();
    }
}
