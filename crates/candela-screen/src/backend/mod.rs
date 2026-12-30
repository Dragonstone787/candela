//! Capture backends. A backend opens a [`Session`] on one monitor; the capture
//! thread then grabs small images from it.
//!
//! A source has a primary API and may have a fallback, which the capture thread
//! switches to while the primary keeps being lost (see [`Api`]):
//!
//! - Windows: DXGI desktop duplication (`dxgi`) first, Windows.Graphics.Capture
//!   (`wgc`) as the fallback; both downscale on the GPU the same way (`gpu`).
//! - `test_pattern` (everywhere): synthetic pictures, black frames and capture
//!   loss, with a fallback of its own so the switching can be tested.
//! - Linux: not yet. A PipeWire screencast portal (Wayland) or X11 backend can be
//!   added as another [`Session`] implementation in [`open_native`].

#[cfg(windows)]
mod dxgi;
pub(crate) mod foreground;
pub(crate) mod formats;
#[cfg(windows)]
mod gpu;
pub(crate) mod test_pattern;
#[cfg(windows)]
mod wgc;

pub(crate) use foreground::Foreground;

use crate::MonitorInfo;
use crate::capture::CaptureSource;
use crate::pipeline::RawFrame;
use candela_core::screen::ScreenTarget;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// What a grab produced.
pub(crate) enum Grab {
    /// A new picture.
    Frame(RawFrame),
    /// Nothing changed since the last picture (a static screen): keep it.
    Unchanged,
}

/// Why a session could not be opened or stopped working.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CaptureError {
    /// This platform or system can't capture at all.
    Unsupported(String),
    /// Capture failed or access was lost (mode change, UAC prompt, fullscreen
    /// switch, monitor unplugged); worth retrying. `code` is the system's error
    /// code (an HRESULT on Windows) when there is one, for the log.
    Lost { message: String, code: Option<i32> },
    /// The desktop can't be captured now and nothing here will change that: the
    /// PC is locked, or a prompt for administrator rights is up. Retried less and
    /// less often, since each try opens a graphics device.
    #[cfg_attr(not(windows), allow(dead_code))]
    NoAccess { message: String, code: Option<i32> },
}

impl CaptureError {
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn lost(message: impl Into<String>) -> Self {
        Self::Lost {
            message: message.into(),
            code: None,
        }
    }

    pub(crate) fn message(&self) -> &str {
        match self {
            Self::Unsupported(m) | Self::Lost { message: m, .. } | Self::NoAccess { message: m, .. } => m,
        }
    }

    pub(crate) fn code(&self) -> Option<i32> {
        match self {
            Self::Unsupported(_) => None,
            Self::Lost { code, .. } | Self::NoAccess { code, .. } => *code,
        }
    }
}

/// Which of a source's capture interfaces a session uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Api {
    /// The usual one: DXGI desktop duplication on Windows.
    Primary,
    /// The one used while the primary keeps being lost, as a game in exclusive
    /// fullscreen makes desktop duplication: Windows.Graphics.Capture.
    Fallback,
}

/// An open capture of one monitor, used only on the capture thread.
pub(crate) trait Session {
    /// The backend name shown in the capture status.
    fn backend(&self) -> &'static str;

    /// The capture index of the monitor this session captures.
    fn screen(&self) -> u32;

    /// The stable ids of the monitors connected when the session opened, in
    /// capture index order (`None` when the backend has none).
    fn monitors(&self) -> Option<Arc<[String]>>;

    /// Waits up to `timeout` for the next picture.
    fn grab(&mut self, timeout: Duration) -> Result<Grab, CaptureError>;

    /// The window in front and whether it covers this session's monitor; `None`
    /// when there is none or the backend can't tell. `name` also reads its
    /// program's file name, which opens the program's process for a moment: for
    /// the log and the status when capture is lost, never on every picture.
    fn foreground(&self, _name: bool) -> Option<Foreground> {
        None
    }
}

/// Whether this platform has a native capture backend.
pub(crate) const NATIVE_SUPPORTED: bool = cfg!(windows);

/// Whether `source` has a fallback API to switch to.
pub(crate) fn has_fallback(source: &CaptureSource) -> bool {
    match source {
        CaptureSource::Native => cfg!(windows),
        CaptureSource::TestPattern(_) => true,
    }
}

/// The backend name of `api` for `source`, as its sessions report it.
pub(crate) fn name(source: &CaptureSource, api: Api) -> &'static str {
    match (source, api) {
        (CaptureSource::Native, Api::Primary) => "dxgi",
        (CaptureSource::Native, Api::Fallback) => "wgc",
        (CaptureSource::TestPattern(_), Api::Primary) => test_pattern::NAME,
        (CaptureSource::TestPattern(_), Api::Fallback) => test_pattern::FALLBACK_NAME,
    }
}

/// Opens a session on the monitor `target` means now with `api` (on the capture
/// thread).
pub(crate) fn open(
    source: &CaptureSource,
    target: &ScreenTarget,
    api: Api,
) -> Result<Box<dyn Session>, CaptureError> {
    match source {
        CaptureSource::Native => open_native(target, api),
        CaptureSource::TestPattern(pattern) => test_pattern::open(pattern, target, api),
    }
}

#[cfg(windows)]
fn open_native(target: &ScreenTarget, api: Api) -> Result<Box<dyn Session>, CaptureError> {
    match api {
        Api::Primary => dxgi::open(target),
        Api::Fallback => wgc::open(target),
    }
}

#[cfg(not(windows))]
fn open_native(_target: &ScreenTarget, _api: Api) -> Result<Box<dyn Session>, CaptureError> {
    Err(CaptureError::Unsupported(format!(
        "screen capture is not available on {} yet",
        std::env::consts::OS
    )))
}

/// Monitors the native backend can capture, in capture index order.
pub(crate) fn list_monitors() -> Vec<MonitorInfo> {
    #[cfg(windows)]
    {
        dxgi::list_monitors()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// Logs `line` at info level when it differs from the last line logged through
/// `last`, else at debug level: a capture reopened again and again (a game that
/// keeps taking the screen away) logs its details once, and again when they
/// change.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn log_changed(last: &Mutex<String>, line: String) {
    let mut last = last.lock().unwrap_or_else(PoisonError::into_inner);
    if *last == line {
        tracing::debug!("{line}");
    } else {
        tracing::info!("{line}");
        *last = line;
    }
}
