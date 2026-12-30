//! Counting presents with Event Tracing for Windows (ETW), as PresentMon does,
//! for when RivaTuner Statistics Server isn't running.
//!
//! A real-time session named [`SESSION_NAME`] enables three providers, each
//! filtered down to the events below so the kernel provider's chatter never
//! reaches Candela:
//!
//! | provider | event | counts as |
//! |---|---|---|
//! | Microsoft-Windows-DXGI | `Present_Start` (42), `PresentMultiplaneOverlay_Start` (55) | [`Stream::Runtime`], unless its `Flags` has `DXGI_PRESENT_TEST` (a test, not a frame) |
//! | Microsoft-Windows-D3D9 | `Present_Start` (1) | [`Stream::Runtime`] |
//! | Microsoft-Windows-DxgKrnl | `PresentHistory_Start` (171) | [`Stream::History`], unless its `Model` is `D3DKMT_PM_REDIRECTED_GDI` (a plain window redrawing) |
//! | Microsoft-Windows-DxgKrnl | `Flip_Info` (168) | [`Stream::Flip`] |
//!
//! Each event carries the presenting process's id and a raw
//! `QueryPerformanceCounter` timestamp; [`crate::fps::PresentTracker`] turns them
//! into frame rates. Provider GUIDs, event ids, keywords and the payload fields
//! are those PresentMon (MIT, Intel) lists in its `PresentData/ETW` headers and
//! reads by name; no PresentMon code is used.
//!
//! Windows lets administrators and members of the Performance Log Users group
//! start such a session; anyone else gets "access denied" ([`StartError::AccessDenied`]).
//! A session outlives a process that crashes, so one left behind under the same
//! name is stopped before starting, and dropping the [`Session`] stops it.

use crate::fps::Stream;

/// The session's name: fixed, so a session a crashed Candela left behind is found
/// and stopped.
pub const SESSION_NAME: &str = "Candela-FrameRate";

/// Microsoft-Windows-DXGI.
pub const DXGI: u128 = 0xCA11C036_0102_4A2D_A6AD_F03CFED5D3C9;
/// Microsoft-Windows-D3D9.
pub const D3D9: u128 = 0x783ACA0A_790E_4D7F_8451_AA850511C6B9;
/// Microsoft-Windows-DxgKrnl.
pub const DXGKRNL: u128 = 0x802EC45A_1E99_4B83_9920_87C98277BA9D;

pub const DXGI_PRESENT_START: u16 = 42;
pub const DXGI_PRESENT_MPO_START: u16 = 55;
pub const D3D9_PRESENT_START: u16 = 1;
pub const DXGK_FLIP: u16 = 168;
pub const DXGK_PRESENT_HISTORY_START: u16 = 171;

/// `DXGI_PRESENT_TEST` in a DXGI present's `Flags`.
pub const DXGI_PRESENT_TEST: u32 = 1;
/// `D3DKMT_PM_REDIRECTED_GDI` in a present-history token's `Model`.
pub const PM_REDIRECTED_GDI: u32 = 1;

/// A provider the session enables.
#[derive(Clone, Copy, Debug)]
pub struct Provider {
    pub guid: u128,
    pub name: &'static str,
    /// Any of these keywords (those of the events wanted).
    pub keywords: u64,
    pub events: &'static [u16],
}

pub const PROVIDERS: [Provider; 3] = [
    Provider {
        guid: DXGI,
        name: "Microsoft-Windows-DXGI",
        keywords: 0x8000_0000_0000_0002,
        events: &[DXGI_PRESENT_START, DXGI_PRESENT_MPO_START],
    },
    Provider {
        guid: D3D9,
        name: "Microsoft-Windows-D3D9",
        keywords: 0x8000_0000_0000_0002,
        events: &[D3D9_PRESENT_START],
    },
    Provider {
        guid: DXGKRNL,
        name: "Microsoft-Windows-DxgKrnl",
        keywords: 0x4000_0000_0800_0001,
        events: &[DXGK_FLIP, DXGK_PRESENT_HISTORY_START],
    },
];

/// An event the session asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    DxgiPresent,
    D3d9Present,
    PresentHistory,
    Flip,
}

/// Which of the wanted events this is, from its provider and id.
pub fn classify(provider: u128, id: u16) -> Option<Event> {
    match (provider, id) {
        (DXGI, DXGI_PRESENT_START | DXGI_PRESENT_MPO_START) => Some(Event::DxgiPresent),
        (D3D9, D3D9_PRESENT_START) => Some(Event::D3d9Present),
        (DXGKRNL, DXGK_PRESENT_HISTORY_START) => Some(Event::PresentHistory),
        (DXGKRNL, DXGK_FLIP) => Some(Event::Flip),
        _ => None,
    }
}

/// The payload field that decides whether `event` is a frame, if any.
pub fn field(event: Event) -> Option<&'static str> {
    match event {
        Event::DxgiPresent => Some("Flags"),
        Event::PresentHistory => Some("Model"),
        Event::D3d9Present | Event::Flip => None,
    }
}

/// The stream a frame counts in, given that field's value (`None` when it could
/// not be read: counted, rather than losing every frame to a missing manifest).
pub fn stream(event: Event, field: Option<u32>) -> Option<Stream> {
    match event {
        Event::DxgiPresent => {
            (field.unwrap_or(0) & DXGI_PRESENT_TEST == 0).then_some(Stream::Runtime)
        }
        Event::D3d9Present => Some(Stream::Runtime),
        Event::PresentHistory => (field != Some(PM_REDIRECTED_GDI)).then_some(Stream::History),
        Event::Flip => Some(Stream::Flip),
    }
}

/// An `EVENT_FILTER_EVENT_ID` letting only `ids` through, as the 16-bit words it
/// is made of: `FilterIn` (1) and `Reserved` (0) as one little-endian word, the
/// count, then the ids.
pub fn event_id_filter(ids: &[u16]) -> Vec<u16> {
    let mut words = Vec::with_capacity(ids.len() + 2);
    words.push(1);
    words.push(ids.len() as u16);
    words.extend_from_slice(ids);
    words
}

/// Why a session didn't start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartError {
    /// Neither administrator rights nor the Performance Log Users group.
    AccessDenied,
    Failed(String),
}

impl std::fmt::Display for StartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AccessDenied => f.write_str(
                "Windows only lets administrators and the Performance Log Users group trace graphics events",
            ),
            Self::Failed(e) => f.write_str(e),
        }
    }
}

#[cfg(windows)]
pub use imp::{Session, now, ticks_per_second};

#[cfg(windows)]
mod imp {
    use super::{
        Event, PROVIDERS, Provider, SESSION_NAME, StartError, classify, event_id_filter, stream,
    };
    use crate::fps::PresentTracker;
    use std::sync::{Arc, Mutex};
    use std::thread::JoinHandle;
    use windows::Win32::Foundation::{
        ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, ERROR_INVALID_PARAMETER, WIN32_ERROR,
    };
    use windows::Win32::System::Diagnostics::Etw::{
        CONTROLTRACE_HANDLE, CloseTrace, ControlTraceW, ENABLE_TRACE_PARAMETERS,
        ENABLE_TRACE_PARAMETERS_VERSION_2, EVENT_CONTROL_CODE_ENABLE_PROVIDER,
        EVENT_ENABLE_PROPERTY_IGNORE_KEYWORD_0, EVENT_FILTER_DESCRIPTOR,
        EVENT_FILTER_TYPE_EVENT_ID, EVENT_RECORD, EVENT_TRACE_CONTROL_STOP, EVENT_TRACE_LOGFILEW,
        EVENT_TRACE_NO_PER_PROCESSOR_BUFFERING, EVENT_TRACE_PROPERTIES, EVENT_TRACE_REAL_TIME_MODE,
        EnableTraceEx2, OpenTraceW, PROCESS_TRACE_MODE_EVENT_RECORD,
        PROCESS_TRACE_MODE_RAW_TIMESTAMP, PROCESS_TRACE_MODE_REAL_TIME, PROCESSTRACE_HANDLE,
        PROPERTY_DATA_DESCRIPTOR, ProcessTrace, StartTraceW, TRACE_LEVEL_INFORMATION,
        TdhGetProperty, WNODE_FLAG_TRACED_GUID,
    };
    use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
    use windows::core::{GUID, PCWSTR, PWSTR, w};

    /// The `QueryPerformanceCounter` clock the events' timestamps are on.
    pub fn now() -> u64 {
        let mut t = 0i64;
        // SAFETY: writes the counter into a local.
        let _ = unsafe { QueryPerformanceCounter(&mut t) };
        t.max(0) as u64
    }

    pub fn ticks_per_second() -> u64 {
        let mut f = 0i64;
        // SAFETY: writes the frequency into a local.
        let _ = unsafe { QueryPerformanceFrequency(&mut f) };
        f.max(1) as u64
    }

    /// `EVENT_TRACE_PROPERTIES` with room after it for the session name, which
    /// `StartTraceW` writes there.
    #[repr(C)]
    struct Props {
        p: EVENT_TRACE_PROPERTIES,
        name: [u16; 256],
    }

    /// 16 KB buffers fill within a fraction of a second at game frame rates, and
    /// the flush timer sends a partly full one every second, so frames reach
    /// Candela at most about a second late.
    fn props(mode: u32) -> Box<Props> {
        // SAFETY: all-zero is a valid EVENT_TRACE_PROPERTIES (numbers, a GUID,
        // unions of numbers and a null handle) and a valid name buffer.
        let mut b: Box<Props> = Box::new(unsafe { std::mem::zeroed() });
        b.p.Wnode.BufferSize = size_of::<Props>() as u32;
        // Timestamps from QueryPerformanceCounter.
        b.p.Wnode.ClientContext = 1;
        b.p.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        b.p.LogFileMode = mode;
        b.p.BufferSize = 16;
        b.p.MinimumBuffers = 4;
        b.p.MaximumBuffers = 32;
        b.p.FlushTimer = 1;
        b.p.LoggerNameOffset = std::mem::offset_of!(Props, name) as u32;
        b
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn describe(e: WIN32_ERROR) -> String {
        format!("{} (error {})", e.to_hresult().message().trim_end(), e.0)
    }

    /// Stops the session of that name (one a crashed Candela left behind).
    fn stop_named(name: &[u16]) -> WIN32_ERROR {
        let mut p = props(0);
        // SAFETY: `name` is NUL-terminated and `p` is as large as its header says.
        unsafe {
            ControlTraceW(
                CONTROLTRACE_HANDLE::default(),
                PCWSTR(name.as_ptr()),
                &mut p.p,
                EVENT_TRACE_CONTROL_STOP,
            )
        }
    }

    /// What the event callback reaches through `UserContext`.
    struct Ctx {
        tracker: Arc<Mutex<PresentTracker>>,
    }

    /// A running session and the thread consuming its events. Dropping it stops
    /// both.
    pub struct Session {
        control: CONTROLTRACE_HANDLE,
        trace: PROCESSTRACE_HANDLE,
        consumer: Option<JoinHandle<()>>,
        /// Read by the callback until `ProcessTrace` returns; dropped after that.
        _ctx: Box<Ctx>,
    }

    impl Session {
        /// Starts the session (stopping one left behind first), enables the
        /// providers and consumes the events into `tracker` on a thread.
        pub fn start(tracker: Arc<Mutex<PresentTracker>>) -> Result<Session, StartError> {
            let mut name = wide(SESSION_NAME);
            if stop_named(&name).is_ok() {
                tracing::info!("stopped the frame-rate trace session a previous run left behind");
            }
            let (control, session) = start_session(&name)?;
            let mut enabled = Vec::new();
            for provider in &PROVIDERS {
                match enable(control, session, provider) {
                    Ok(()) => enabled.push(provider.name),
                    Err(e) => tracing::warn!(
                        "frame rate: cannot enable {}: {}",
                        provider.name,
                        describe(e)
                    ),
                }
            }
            if enabled.is_empty() {
                let _ = stop_named(&name);
                return Err(StartError::Failed(
                    "no graphics event provider could be enabled".into(),
                ));
            }
            let ctx = Box::new(Ctx { tracker });
            // SAFETY: all-zero is a valid EVENT_TRACE_LOGFILEW (null pointers,
            // numbers, no callbacks) until the fields below are set.
            let mut logfile: EVENT_TRACE_LOGFILEW = unsafe { std::mem::zeroed() };
            logfile.LoggerName = PWSTR(name.as_mut_ptr());
            logfile.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME
                | PROCESS_TRACE_MODE_EVENT_RECORD
                | PROCESS_TRACE_MODE_RAW_TIMESTAMP;
            logfile.Anonymous2.EventRecordCallback = Some(on_event);
            logfile.Context = (&*ctx as *const Ctx).cast_mut().cast();
            // SAFETY: `logfile` names a real-time session; the context it points to
            // lives in the returned Session until the consumer thread has finished.
            let trace = unsafe { OpenTraceW(&mut logfile) };
            if trace.Value == u64::MAX || trace.Value == u64::from(u32::MAX) {
                let e = WIN32_ERROR::from_thread();
                let _ = stop_named(&name);
                return Err(StartError::Failed(format!(
                    "opening the trace session: {}",
                    describe(e)
                )));
            }
            let consumer = std::thread::Builder::new()
                .name("frame-rate-etw".into())
                .spawn(move || {
                    // SAFETY: the handle stays open until the Session closes it, which
                    // makes this call return.
                    let status = unsafe { ProcessTrace(&[trace], None, None) };
                    if status.is_err() {
                        tracing::debug!("frame-rate trace ended: {}", describe(status));
                    }
                });
            let consumer = match consumer {
                Ok(t) => t,
                Err(e) => {
                    // SAFETY: closes the handle opened above.
                    let _ = unsafe { CloseTrace(trace) };
                    let _ = stop_named(&name);
                    return Err(StartError::Failed(format!("cannot start a thread: {e}")));
                }
            };
            tracing::info!(
                "frame rate: counting presents with graphics events ({})",
                enabled.join(", ")
            );
            Ok(Session {
                control,
                trace,
                consumer: Some(consumer),
                _ctx: ctx,
            })
        }

        /// Whether events still arrive (nobody stopped the session from outside).
        pub fn running(&self) -> bool {
            self.consumer.as_ref().is_some_and(|t| !t.is_finished())
        }
    }

    impl Drop for Session {
        fn drop(&mut self) {
            let mut p = props(0);
            // SAFETY: stops the session this value started and closes its trace,
            // which makes ProcessTrace return; the callback's context is dropped
            // only after the consumer thread has finished.
            unsafe {
                let _ = ControlTraceW(
                    self.control,
                    PCWSTR::null(),
                    &mut p.p,
                    EVENT_TRACE_CONTROL_STOP,
                );
                let _ = CloseTrace(self.trace);
            }
            if let Some(t) = self.consumer.take() {
                let _ = t.join();
            }
            tracing::info!("frame rate: stopped counting presents");
        }
    }

    /// Starts the session; its handle and GUID.
    fn start_session(name: &[u16]) -> Result<(CONTROLTRACE_HANDLE, GUID), StartError> {
        // One buffer for all processors keeps the events in order; a Windows that
        // refuses the combination gets the usual per-processor buffers.
        let modes = [
            EVENT_TRACE_REAL_TIME_MODE | EVENT_TRACE_NO_PER_PROCESSOR_BUFFERING,
            EVENT_TRACE_REAL_TIME_MODE,
        ];
        let mut status = WIN32_ERROR(0);
        for mode in modes {
            for attempt in 0..2 {
                let mut p = props(mode);
                let mut handle = CONTROLTRACE_HANDLE::default();
                // SAFETY: `name` is NUL-terminated; `p` has room for the name at
                // the offset it gives.
                status = unsafe { StartTraceW(&mut handle, PCWSTR(name.as_ptr()), &mut p.p) };
                if status.is_ok() {
                    return Ok((handle, p.p.Wnode.Guid));
                }
                if status == ERROR_ACCESS_DENIED {
                    return Err(StartError::AccessDenied);
                }
                // Started meanwhile under this name: stop that one, then try again.
                if status == ERROR_ALREADY_EXISTS && attempt == 0 {
                    let _ = stop_named(name);
                    continue;
                }
                break;
            }
            if status != ERROR_INVALID_PARAMETER {
                break;
            }
        }
        Err(StartError::Failed(format!(
            "starting the trace session: {}",
            describe(status)
        )))
    }

    fn enable(
        control: CONTROLTRACE_HANDLE,
        session: GUID,
        provider: &Provider,
    ) -> Result<(), WIN32_ERROR> {
        let filter = event_id_filter(provider.events);
        let mut desc = EVENT_FILTER_DESCRIPTOR {
            Ptr: filter.as_ptr() as u64,
            Size: (filter.len() * size_of::<u16>()) as u32,
            Type: EVENT_FILTER_TYPE_EVENT_ID,
        };
        let params = ENABLE_TRACE_PARAMETERS {
            Version: ENABLE_TRACE_PARAMETERS_VERSION_2,
            EnableProperty: EVENT_ENABLE_PROPERTY_IGNORE_KEYWORD_0,
            ControlFlags: 0,
            SourceId: session,
            EnableFilterDesc: &mut desc,
            FilterDescCount: 1,
        };
        let guid = GUID::from_u128(provider.guid);
        // SAFETY: the GUID, the parameters and the filter they point to outlive
        // the call, which copies them.
        let status = unsafe {
            EnableTraceEx2(
                control,
                &guid,
                EVENT_CONTROL_CODE_ENABLE_PROVIDER.0,
                TRACE_LEVEL_INFORMATION as u8,
                provider.keywords,
                0,
                0,
                Some(&raw const params),
            )
        };
        if status.is_ok() { Ok(()) } else { Err(status) }
    }

    /// The payload field that decides whether an event is a frame, as the
    /// NUL-terminated name the manifest gives it (see [`super::field`]).
    fn field_name(event: Event) -> Option<PCWSTR> {
        match event {
            Event::DxgiPresent => Some(w!("Flags")),
            Event::PresentHistory => Some(w!("Model")),
            Event::D3d9Present | Event::Flip => None,
        }
    }

    /// A 32-bit field of the event's payload, by name, through its manifest.
    fn field_u32(record: &EVENT_RECORD, name: PCWSTR) -> Option<u32> {
        let desc = PROPERTY_DATA_DESCRIPTOR {
            PropertyName: name.as_ptr() as u64,
            ArrayIndex: u32::MAX,
            Reserved: 0,
        };
        let mut buf = [0u8; 4];
        // SAFETY: the record is the one ETW passed to the callback; the name is
        // NUL-terminated and static; the buffer is as large as the call is told.
        let status = unsafe { TdhGetProperty(record, None, &[desc], &mut buf) };
        (status == 0).then(|| u32::from_le_bytes(buf))
    }

    /// Called by `ProcessTrace` on the consumer thread for every event.
    unsafe extern "system" fn on_event(record: *mut EVENT_RECORD) {
        // SAFETY: ETW passes a valid record for the duration of the call.
        let Some(r) = (unsafe { record.as_ref() }) else {
            return;
        };
        let ctx = r.UserContext as *const Ctx;
        if ctx.is_null() {
            return;
        }
        // SAFETY: the context is the Session's `Ctx`, alive until ProcessTrace returns.
        let ctx = unsafe { &*ctx };
        let h = &r.EventHeader;
        let Some(event) = classify(h.ProviderId.to_u128(), h.EventDescriptor.Id) else {
            return;
        };
        let value = field_name(event).and_then(|name| field_u32(r, name));
        if let Some(stream) = stream(event, value) {
            let mut tracker = ctx.tracker.lock().unwrap_or_else(|e| e.into_inner());
            tracker.record(h.ProcessId, stream, h.TimeStamp.max(0) as u64);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn present_events_are_recognised_by_provider_and_id() {
        assert_eq!(classify(DXGI, 42), Some(Event::DxgiPresent));
        assert_eq!(classify(DXGI, 55), Some(Event::DxgiPresent));
        assert_eq!(classify(D3D9, 1), Some(Event::D3d9Present));
        assert_eq!(classify(DXGKRNL, 171), Some(Event::PresentHistory));
        assert_eq!(classify(DXGKRNL, 168), Some(Event::Flip));
        // Stops, other events and other providers are not frames.
        assert_eq!(classify(DXGI, 43), None);
        assert_eq!(classify(D3D9, 2), None);
        assert_eq!(classify(DXGKRNL, 42), None);
        assert_eq!(classify(0x1234, 42), None);
    }

    #[test]
    fn tests_and_plain_window_redraws_are_not_frames() {
        assert_eq!(stream(Event::DxgiPresent, Some(0)), Some(Stream::Runtime));
        assert_eq!(stream(Event::DxgiPresent, Some(DXGI_PRESENT_TEST)), None);
        assert_eq!(
            stream(Event::DxgiPresent, Some(DXGI_PRESENT_TEST | 2)),
            None
        );
        assert_eq!(
            stream(Event::DxgiPresent, Some(2)),
            Some(Stream::Runtime),
            "DO_NOT_SEQUENCE still presents"
        );
        assert_eq!(stream(Event::PresentHistory, Some(PM_REDIRECTED_GDI)), None);
        assert_eq!(
            stream(Event::PresentHistory, Some(2)),
            Some(Stream::History),
            "a flip-model token"
        );
        assert_eq!(stream(Event::D3d9Present, None), Some(Stream::Runtime));
        assert_eq!(stream(Event::Flip, None), Some(Stream::Flip));
        // An unreadable field counts the frame.
        assert_eq!(stream(Event::DxgiPresent, None), Some(Stream::Runtime));
        assert_eq!(stream(Event::PresentHistory, None), Some(Stream::History));
        assert_eq!(field(Event::DxgiPresent), Some("Flags"));
        assert_eq!(field(Event::PresentHistory), Some("Model"));
        assert_eq!(field(Event::Flip), None);
    }

    #[test]
    fn every_provider_asks_only_for_events_it_has() {
        for p in &PROVIDERS {
            assert!(!p.events.is_empty() && p.keywords != 0, "{}", p.name);
            for &id in p.events {
                assert!(classify(p.guid, id).is_some(), "{} event {id}", p.name);
            }
        }
        // GUIDs as Windows writes them.
        assert_eq!(format!("{DXGI:032X}"), "CA11C03601024A2DA6ADF03CFED5D3C9");
        assert_eq!(
            format!("{DXGKRNL:032X}"),
            "802EC45A1E994B83992087C98277BA9D"
        );
    }

    #[test]
    fn the_event_id_filter_layout() {
        let f = event_id_filter(&[168, 171]);
        assert_eq!(f, vec![1, 2, 168, 171]);
        // As bytes: FilterIn = 1, Reserved = 0, Count = 2 (little-endian), the ids.
        let bytes: Vec<u8> = f.iter().flat_map(|w| w.to_le_bytes()).collect();
        assert_eq!(bytes, [1, 0, 2, 0, 168, 0, 171, 0]);
        assert_eq!(event_id_filter(&[]), vec![1, 0]);
    }

    #[test]
    fn access_denied_says_what_is_needed() {
        let text = StartError::AccessDenied.to_string();
        assert!(
            text.contains("administrators") && text.contains("Performance Log Users"),
            "{text}"
        );
    }
}
