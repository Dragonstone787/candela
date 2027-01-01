//! Windows: live capture through Windows' own USB tracing ([`crate::etw`]), with
//! nothing to install. A capture:
//!
//! 1. starts a trace session (stopping one a crashed Candela left behind) with the
//!    USB 3 stack's device information, and waits for the drivers to describe
//!    what is connected (a fraction of a second);
//! 2. finds the selected devices in that description by their ids, ports and
//!    controller, and takes their descriptors from it;
//! 3. asks for the transfers with their data, and hands the selected devices'
//!    transfers to the session; every other device's are dropped in the event
//!    callback and only counted;
//! 4. when stopped, sums up what the tracing sent (which events, how many came
//!    with data, the keywords) in the capture's `etw` summary, so a capture
//!    without data says why.
//!
//! Tracing needs administrator rights. Nothing here has run on Windows yet: it is
//! written from Microsoft's documentation and the drivers' manifests, and only
//! compiled; `candela probe capture` checks it on a real PC.

use crate::backend::{Backend, LiveCapture, Status, Stopped};
use crate::devices::{self, UsbDevice};
use crate::etw::trace::Trace;
use crate::etw::track::{Mode, Tracker, wants};
use crate::etw::{PROVIDERS, SESSION, UCX};
use crate::format::source;
use crate::session::{self, Target};
use std::ffi::c_void;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::Security::{
    GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// Windows' USB tracing.
pub struct Etw;

/// What a capture needs and Candela lacks.
pub const NEEDS_ADMIN: &str = "Windows lets only administrators trace USB devices: restart Candela with administrator rights to capture.";

/// How long the drivers may take to describe what is connected.
const RUNDOWN_WAIT: Duration = Duration::from_secs(3);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether this process runs with administrator rights (an elevated token).
pub fn elevated() -> bool {
    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: the current process's pseudo handle and an out-pointer.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return false;
    }
    let mut e = TOKEN_ELEVATION { TokenIsElevated: 0 };
    let mut len = 0u32;
    // SAFETY: `e` is a TOKEN_ELEVATION of the size given.
    let ok = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            (&mut e as *mut TOKEN_ELEVATION).cast::<c_void>(),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        )
    };
    // SAFETY: opened above, closed once.
    unsafe { CloseHandle(token) };
    ok != 0 && e.TokenIsElevated != 0
}

impl Backend for Etw {
    fn status(&self) -> Status {
        let rights = elevated();
        Status {
            platform: "windows".into(),
            method: Some(source::ETW.into()),
            ready: rights,
            installed: Some(true),
            restart_needed: false,
            rights: Some(rights),
            command: None,
            interfaces: Vec::new(),
            problem: (!rights).then(|| NEEDS_ADMIN.to_string()),
            links: Vec::new(),
        }
    }

    fn devices(&self) -> Result<Vec<UsbDevice>, String> {
        devices::list()
    }

    fn start(&self, targets: &[UsbDevice]) -> Result<LiveCapture, String> {
        if targets.is_empty() {
            return Err("choose at least one device".into());
        }
        if !elevated() {
            return Err(NEEDS_ADMIN.into());
        }
        let wanted = wants(targets);
        let others = Arc::new(AtomicU64::new(0));
        let tracker = Arc::new(Mutex::new(Tracker::new(Mode::Capture, Arc::clone(&others))));
        let (tx, rx) = std::sync::mpsc::channel();
        let last = tx.clone();
        // First what is connected, without any transfers.
        let first: Vec<(u128, &'static str, u64)> =
            PROVIDERS.iter().map(|p| (p.guid, p.name, p.first)).collect();
        let (trace, enabled) = Trace::start(SESSION, &first, Arc::clone(&tracker), Some(tx))
            .map_err(|e| format!("Windows' USB tracing didn't start: {e}"))?;
        if let Some(e) = enabled.iter().find(|e| e.result.is_err()) {
            return Err(format!(
                "Windows' USB tracing didn't start: {} couldn't be enabled ({})",
                e.name,
                e.result.clone().err().unwrap_or_default()
            ));
        }
        let begun = Instant::now();
        while !lock(&tracker).rundown_done() && begun.elapsed() < RUNDOWN_WAIT {
            std::thread::sleep(Duration::from_millis(20));
        }
        let found = lock(&tracker).select(wanted.clone())?;
        // Then the transfers, with their data.
        let ucx = PROVIDERS.iter().find(|p| p.guid == UCX).map_or(0, |p| p.then);
        trace
            .enable(UCX, ucx)
            .map_err(|e| format!("Windows' USB tracing refused the transfers: {e}"))?;
        tracing::info!(
            "device capture: tracing {} device(s) with Windows' USB tracing",
            found.len()
        );
        // How each provider ended up enabled (any refusal ended the start above).
        let providers: Vec<_> = PROVIDERS
            .iter()
            .map(|p| p.summary(if p.guid == UCX { ucx } else { p.first }, None))
            .collect();
        let chosen: Vec<Target> = targets
            .iter()
            .zip(&found)
            .zip(&wanted)
            .map(|((t, f), w)| {
                let mut device = t.capture_device();
                if f.hub.device_descriptor.len() == 18 {
                    device.descriptors.device = Some(f.hub.device_descriptor.clone());
                }
                if !f.hub.configuration.is_empty() {
                    session::set_configuration(&mut device, &f.hub.configuration);
                }
                Target {
                    device,
                    bus: w.bus,
                    address: w.address,
                }
            })
            .collect();
        let mut live = LiveCapture::new(
            source::ETW,
            rx,
            chosen,
            Vec::new(),
            Box::new(move || {
                let end = trace.stop();
                let mut t = lock(&tracker);
                let left = t.finish();
                if !left.is_empty() {
                    let _ = last.send(left);
                }
                let mut notes = t.notes();
                let (events_lost, buffers_lost) =
                    (u64::from(end.events_lost), u64::from(end.buffers_lost));
                let lost = events_lost + buffers_lost;
                if lost > 0 {
                    notes.push(format!(
                        "Windows dropped {lost} USB events or buffers: its trace buffers were full, so some transfers may be missing"
                    ));
                }
                let mut etw = t.summary(providers, events_lost, buffers_lost);
                etw.layouts = end.layouts;
                Stopped {
                    notes,
                    etw: Some(etw),
                }
            }),
        );
        live.others = others;
        Ok(live)
    }
}
