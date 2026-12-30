//! The trace session itself: started in Candela's own process, its events read on
//! a thread of its own and handed to a [`Tracker`], stopped when dropped.
//!
//! Windows lets administrators (and the Performance Log Users group) start such
//! a session; anyone else gets "access denied" ([`StartError::AccessDenied`]). A
//! session outlives a process that crashes, so one left behind under the same
//! name is stopped before starting.

use super::schema::{Cache, Schema, intype, outtype, tei};
use super::track::{Raw, Tracker};
use super::{HUB3, UCX, filetime_us};
use crate::event::UsbEvent;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, ERROR_INSUFFICIENT_BUFFER,
    ERROR_INVALID_PARAMETER, ERROR_SUCCESS, WIN32_ERROR,
};
use windows_sys::Win32::System::Diagnostics::Etw::{
    CONTROLTRACE_HANDLE, CloseTrace, ControlTraceW, EVENT_CONTROL_CODE_ENABLE_PROVIDER,
    EVENT_HEADER_FLAG_32_BIT_HEADER, EVENT_HEADER_FLAG_64_BIT_HEADER, EVENT_PROPERTY_INFO,
    EVENT_PROPERTY_INFO_0_0, EVENT_RECORD, EVENT_TRACE_CONTROL_STOP, EVENT_TRACE_LOGFILEW,
    EVENT_TRACE_NO_PER_PROCESSOR_BUFFERING, EVENT_TRACE_PROPERTIES, EVENT_TRACE_REAL_TIME_MODE,
    EnableTraceEx2, OpenTraceW, PROCESS_TRACE_MODE_EVENT_RECORD, PROCESS_TRACE_MODE_REAL_TIME,
    PROCESSTRACE_HANDLE, ProcessTrace, PropertyParamCount, PropertyParamFixedCount,
    PropertyParamFixedLength, PropertyParamLength, PropertyStruct, StartTraceW,
    TDH_INTYPE_BINARY, TDH_INTYPE_HEXDUMP, TDH_INTYPE_INT8, TDH_INTYPE_MANIFEST_COUNTEDBINARY,
    TDH_INTYPE_POINTER, TDH_INTYPE_SIZET, TDH_INTYPE_UINT8, TDH_INTYPE_UINT16,
    TDH_INTYPE_UNICODESTRING, TDH_OUTTYPE_HEXBINARY, TRACE_EVENT_INFO, TRACE_LEVEL_VERBOSE,
    TdhGetEventInformation, WNODE_FLAG_TRACED_GUID,
};
use windows_sys::core::GUID;

// The layouts the portable reader assumes, checked against Windows' headers.
const _: () = {
    use std::mem::offset_of;
    assert!(offset_of!(TRACE_EVENT_INFO, PropertyCount) == tei::PROPERTY_COUNT);
    assert!(offset_of!(TRACE_EVENT_INFO, TopLevelPropertyCount) == tei::TOP_LEVEL_PROPERTY_COUNT);
    assert!(offset_of!(TRACE_EVENT_INFO, EventPropertyInfoArray) == tei::PROPERTIES);
    assert!(size_of::<EVENT_PROPERTY_INFO>() == tei::PROPERTY_SIZE);
    // In-type at 8, out-type at 10 (a structure's first member and count there).
    assert!(offset_of!(EVENT_PROPERTY_INFO, Anonymous1) == 8);
    assert!(offset_of!(EVENT_PROPERTY_INFO_0_0, OutType) == 2);
    assert!(offset_of!(EVENT_PROPERTY_INFO, Anonymous2) == 16);
    assert!(offset_of!(EVENT_PROPERTY_INFO, Anonymous3) == 18);
    assert!(PropertyStruct as u32 == tei::PROPERTY_STRUCT);
    assert!(PropertyParamLength as u32 == tei::PROPERTY_PARAM_LENGTH);
    assert!(PropertyParamCount as u32 == tei::PROPERTY_PARAM_COUNT);
    assert!(PropertyParamFixedLength as u32 == tei::PROPERTY_PARAM_FIXED_LENGTH);
    assert!(PropertyParamFixedCount as u32 == tei::PROPERTY_PARAM_FIXED_COUNT);
    assert!(TDH_INTYPE_UNICODESTRING as u16 == intype::UNICODE_STRING);
    assert!(TDH_INTYPE_INT8 as u16 == intype::INT8);
    assert!(TDH_INTYPE_UINT8 as u16 == intype::UINT8);
    assert!(TDH_INTYPE_UINT16 as u16 == intype::UINT16);
    assert!(TDH_INTYPE_BINARY as u16 == intype::BINARY);
    assert!(TDH_OUTTYPE_HEXBINARY as u16 == outtype::HEXBINARY);
    assert!(TDH_INTYPE_POINTER as u16 == intype::POINTER);
    assert!(TDH_INTYPE_MANIFEST_COUNTEDBINARY as u16 == intype::COUNTED_BINARY);
    assert!(TDH_INTYPE_SIZET as u16 == intype::SIZET);
    assert!(TDH_INTYPE_HEXDUMP as u16 == intype::HEXDUMP);
};

/// How long a stopped session may take to hand over its last events (Windows
/// says ProcessTrace can take a few seconds to return after a stop).
const LAST_EVENTS: Duration = Duration::from_secs(3);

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
            Self::AccessDenied => f.write_str("Windows lets only administrators trace USB devices"),
            Self::Failed(e) => f.write_str(e),
        }
    }
}

/// A provider and how it was enabled.
#[derive(Clone, Debug)]
pub struct Enabled {
    pub guid: u128,
    pub name: &'static str,
    pub keywords: u64,
    pub result: Result<(), String>,
}

/// What a stopped session says.
#[derive(Clone, Debug, Default)]
pub struct End {
    /// Events Windows couldn't put into the session's buffers.
    pub events_lost: u32,
    /// Buffers that never reached Candela.
    pub buffers_lost: u32,
    /// Windows' description of the events that carry data, as they came.
    pub layouts: Vec<crate::format::EtwLayout>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn describe(e: WIN32_ERROR) -> String {
    std::io::Error::from_raw_os_error(e as i32).to_string()
}

fn guid_u128(g: &GUID) -> u128 {
    (u128::from(g.data1) << 96)
        | (u128::from(g.data2) << 80)
        | (u128::from(g.data3) << 64)
        | u128::from(u64::from_be_bytes(g.data4))
}

/// `EVENT_TRACE_PROPERTIES` with room after it for the session name, which
/// `StartTraceW` writes there.
#[repr(C)]
struct Props {
    p: EVENT_TRACE_PROPERTIES,
    name: [u16; 256],
}

/// 64 KB buffers hold many 4 KB transfers each; the flush timer hands over a
/// partly full one every second, so a transfer reaches the capture about a
/// second after it happened at most.
fn props(mode: u32) -> Box<Props> {
    let mut b = Box::new(Props {
        p: EVENT_TRACE_PROPERTIES::default(),
        name: [0; 256],
    });
    b.p.Wnode.BufferSize = size_of::<Props>() as u32;
    // Timestamps from QueryPerformanceCounter, handed over as system time.
    b.p.Wnode.ClientContext = 1;
    b.p.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
    b.p.LogFileMode = mode;
    b.p.BufferSize = 64;
    b.p.MinimumBuffers = 8;
    b.p.MaximumBuffers = 64;
    b.p.FlushTimer = 1;
    b.p.LoggerNameOffset = std::mem::offset_of!(Props, name) as u32;
    b
}

/// Stops the session of that name (one a crashed Candela left behind).
fn stop_named(name: &[u16]) -> WIN32_ERROR {
    let mut p = props(0);
    // SAFETY: `name` is NUL-terminated and `p` is as large as its header says.
    unsafe {
        ControlTraceW(
            CONTROLTRACE_HANDLE { Value: 0 },
            name.as_ptr(),
            &mut p.p,
            EVENT_TRACE_CONTROL_STOP,
        )
    }
}

/// Stops the USB trace sessions a run of Candela that was killed left behind
/// (`names`: Candela's own session names), and says which ones were running. A
/// session outlives the process that started it and goes on tracing every USB
/// device until it is stopped or the PC restarts, so the service calls this once
/// when it starts, before any capture. Without the rights to stop a session,
/// nothing happens.
pub fn stop_left_behind(names: &[&'static str]) -> Vec<&'static str> {
    names.iter().copied().filter(|name| stop_named(&wide(name)) == ERROR_SUCCESS).collect()
}

/// What the event callback reaches through `UserContext`.
struct Ctx {
    tracker: Arc<Mutex<Tracker>>,
    cache: Mutex<Cache>,
    events: Option<Sender<Vec<UsbEvent>>>,
}

/// A running session and the thread reading its events.
pub struct Trace {
    control: CONTROLTRACE_HANDLE,
    trace: PROCESSTRACE_HANDLE,
    consumer: Option<JoinHandle<()>>,
    /// Read by the callback until `ProcessTrace` returns; dropped after that.
    ctx: Option<Box<Ctx>>,
    /// The session's name, which `OpenTraceW` was given; kept while it runs.
    _name: Vec<u16>,
    stopped: bool,
}

impl Trace {
    /// Starts the session `name` (stopping one left behind first), enables the
    /// providers with the keywords given and hands every event to `tracker`; the
    /// events it makes go to `events`.
    pub fn start(
        name: &str,
        providers: &[(u128, &'static str, u64)],
        tracker: Arc<Mutex<Tracker>>,
        events: Option<Sender<Vec<UsbEvent>>>,
    ) -> Result<(Trace, Vec<Enabled>), StartError> {
        let mut name = wide(name);
        if stop_named(&name) == ERROR_SUCCESS {
            tracing::info!("stopped a USB trace session a previous run left behind");
        }
        let (control, _) = start_session(&name)?;
        let mut enabled = Vec::new();
        for &(guid, pname, keywords) in providers {
            enabled.push(Enabled {
                guid,
                name: pname,
                keywords,
                result: enable(control, guid, keywords),
            });
        }
        if enabled.iter().all(|e| e.result.is_err()) {
            let _ = stop_named(&name);
            let why: Vec<String> = enabled
                .iter()
                .filter_map(|e| e.result.as_ref().err().map(|r| format!("{}: {r}", e.name)))
                .collect();
            return Err(StartError::Failed(format!(
                "no USB event provider could be enabled ({})",
                why.join("; ")
            )));
        }
        let ctx = Box::new(Ctx {
            tracker,
            cache: Mutex::new(Cache::default()),
            events,
        });
        // SAFETY: all-zero is a valid EVENT_TRACE_LOGFILEW (null pointers,
        // numbers, no callbacks) until the fields below are set.
        let mut logfile: EVENT_TRACE_LOGFILEW = unsafe { std::mem::zeroed() };
        logfile.LoggerName = name.as_mut_ptr();
        logfile.Anonymous1.ProcessTraceMode =
            PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
        logfile.Anonymous2.EventRecordCallback = Some(on_event);
        logfile.Context = (&*ctx as *const Ctx).cast_mut().cast();
        // SAFETY: `logfile` names a real-time session; the context it points to
        // lives in the returned Trace until the consumer thread has finished.
        let trace = unsafe { OpenTraceW(&mut logfile) };
        if trace.Value == u64::MAX || trace.Value == u64::from(u32::MAX) {
            let e = std::io::Error::last_os_error();
            let _ = stop_named(&name);
            return Err(StartError::Failed(format!("opening the trace session: {e}")));
        }
        let consumer = std::thread::Builder::new()
            .name("capture-etw".into())
            .spawn(move || {
                // SAFETY: the handle stays open until the Trace closes it, which
                // makes this call return.
                let status = unsafe { ProcessTrace(&trace, 1, std::ptr::null(), std::ptr::null()) };
                if status != ERROR_SUCCESS {
                    tracing::debug!("USB trace ended: {}", describe(status));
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
        Ok((
            Trace {
                control,
                trace,
                consumer: Some(consumer),
                ctx: Some(ctx),
                _name: name,
                stopped: false,
            },
            enabled,
        ))
    }

    /// Enables a provider again, with other keywords.
    pub fn enable(&self, guid: u128, keywords: u64) -> Result<(), String> {
        enable(self.control, guid, keywords)
    }

    /// Whether events still arrive (nobody stopped the session from outside).
    pub fn running(&self) -> bool {
        self.consumer.as_ref().is_some_and(|t| !t.is_finished())
    }

    /// Stops the session and waits for the last events.
    pub fn stop(mut self) -> End {
        self.end()
    }

    fn end(&mut self) -> End {
        if self.stopped {
            return End::default();
        }
        self.stopped = true;
        let mut p = props(0);
        // SAFETY: stops the session this value started.
        unsafe {
            let _ = ControlTraceW(self.control, std::ptr::null(), &mut p.p, EVENT_TRACE_CONTROL_STOP);
        }
        // The last buffers still reach the callback, then ProcessTrace returns by
        // itself; closing the trace would end it at once, without them.
        let waited = Instant::now();
        while self.consumer.as_ref().is_some_and(|t| !t.is_finished())
            && waited.elapsed() < LAST_EVENTS
        {
            std::thread::sleep(Duration::from_millis(20));
        }
        // SAFETY: closes the trace this value opened, which makes ProcessTrace
        // return if it hasn't; the callback's context is dropped only after the
        // consumer thread has finished.
        unsafe {
            let _ = CloseTrace(self.trace);
        }
        if let Some(t) = self.consumer.take() {
            let _ = t.join();
        }
        // The consumer thread has finished: the callback's context can go.
        let layouts = self
            .ctx
            .take()
            .map(|ctx| super::data_layouts(&lock(&ctx.cache)))
            .unwrap_or_default();
        End {
            events_lost: p.p.EventsLost,
            buffers_lost: p.p.RealTimeBuffersLost,
            layouts,
        }
    }
}

impl Drop for Trace {
    fn drop(&mut self) {
        let _ = self.end();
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
    let mut status = ERROR_SUCCESS;
    for mode in modes {
        for attempt in 0..2 {
            let mut p = props(mode);
            let mut handle = CONTROLTRACE_HANDLE { Value: 0 };
            // SAFETY: `name` is NUL-terminated; `p` has room for the name at the
            // offset it gives.
            status = unsafe { StartTraceW(&mut handle, name.as_ptr(), &mut p.p) };
            if status == ERROR_SUCCESS {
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

fn enable(control: CONTROLTRACE_HANDLE, guid: u128, keywords: u64) -> Result<(), String> {
    let guid = GUID::from_u128(guid);
    // SAFETY: the GUID outlives the call; no enable parameters.
    let status = unsafe {
        EnableTraceEx2(
            control,
            &guid,
            EVENT_CONTROL_CODE_ENABLE_PROVIDER,
            TRACE_LEVEL_VERBOSE as u8,
            keywords,
            0,
            0,
            std::ptr::null(),
        )
    };
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(describe(status))
    }
}

/// The event's layout as the installed manifest describes it, through TDH.
fn tdh_schema(r: &EVENT_RECORD) -> Option<Schema> {
    let mut size = 0u32;
    // SAFETY: asks for the size only (no buffer).
    let status =
        unsafe { TdhGetEventInformation(r, 0, std::ptr::null(), std::ptr::null_mut(), &mut size) };
    if status != ERROR_INSUFFICIENT_BUFFER || size == 0 || size > 1 << 20 {
        return None;
    }
    // u64s, so the buffer is aligned as TRACE_EVENT_INFO wants.
    let mut buf = vec![0u64; (size as usize).div_ceil(8)];
    // SAFETY: the buffer holds `size` bytes.
    let status = unsafe {
        TdhGetEventInformation(r, 0, std::ptr::null(), buf.as_mut_ptr().cast(), &mut size)
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    let len = (size as usize).min(buf.len() * 8);
    // SAFETY: `len` bytes of the u64 buffer, read as bytes.
    let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<u8>(), len) };
    Schema::from_trace_event_info(bytes).ok()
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
    // SAFETY: the context is the Trace's `Ctx`, alive until ProcessTrace returns.
    let ctx = unsafe { &*ctx };
    // A panic must not unwind into Windows.
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| handle(ctx, r)));
}

fn handle(ctx: &Ctx, r: &EVENT_RECORD) {
    let h = &r.EventHeader;
    let provider = guid_u128(&h.ProviderId);
    if provider != UCX && provider != HUB3 {
        return;
    }
    let pointer = if u32::from(h.Flags) & EVENT_HEADER_FLAG_32_BIT_HEADER != 0 {
        4
    } else if u32::from(h.Flags) & EVENT_HEADER_FLAG_64_BIT_HEADER != 0 {
        8
    } else {
        size_of::<usize>()
    };
    let payload: &[u8] = if r.UserData.is_null() || r.UserDataLength == 0 {
        &[]
    } else {
        // SAFETY: ETW's payload, valid for the duration of the callback.
        unsafe { std::slice::from_raw_parts(r.UserData.cast::<u8>(), usize::from(r.UserDataLength)) }
    };
    let d = &h.EventDescriptor;
    // Windows' layout and the built-in one: the tracker reads with the first and
    // falls back on the second.
    let entry = lock(&ctx.cache).get(provider, d.Id, d.Version, || tdh_schema(r));
    let raw = Raw {
        provider,
        id: d.Id,
        version: d.Version,
        ts_us: filetime_us(h.TimeStamp),
        pointer,
        payload,
    };
    let events = {
        let mut t = lock(&ctx.tracker);
        t.push(&raw, entry.layouts());
        t.take_events()
    };
    if !events.is_empty()
        && let Some(tx) = &ctx.events
    {
        let _ = tx.send(events);
    }
}
