//! Shared HID plumbing: an I/O trait drivers program against, its hidapi
//! implementation, and a mock for tests.

use candela_core::{DeviceError, DeviceResult};
use hidapi::{HidApi, HidDevice};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

pub mod search;

/// The HID operations drivers use. Implemented by [`HidHandle`] and [`MockIo`].
///
/// Buffers follow hidapi conventions: the first byte of every write or feature
/// report is the report id (`0x00` for devices without numbered reports).
pub trait HidIo: Send {
    /// Sends an output report.
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize>;
    /// [`HidIo::write`], for connections whose messages may be long and have no ends:
    /// [`DeviceError::Timeout`] after `limit`, but what was begun still goes out whole,
    /// before anything else does. Default: no limit of its own.
    fn write_within(&mut self, data: &[u8], limit: Duration) -> DeviceResult<usize> {
        let _ = limit;
        self.write(data)
    }
    /// Reads an input report, waiting at most `timeout_ms`. Returns
    /// [`DeviceError::Timeout`] if nothing arrived.
    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize>;
    /// Sends a feature report.
    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()>;
    /// Reads a feature report; `buf[0]` must hold the report id.
    fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize>;
    /// Asks the device for an input report (a GET_REPORT request, not a read from
    /// its interrupt pipe); `buf[0]` must hold the report id. Not every handle can.
    fn get_input_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        let _ = buf;
        Err(DeviceError::Unsupported("input reports on request".into()))
    }

    /// [`HidIo::get_input_report`], giving up with [`DeviceError::Timeout`] after
    /// about `timeout` where the system lets a request be cancelled (Windows, see
    /// [`WithInputReports`]); elsewhere the system's own limit applies (5 s on
    /// Linux, where hidraw's request can't be cut short). Default: no limit of its
    /// own.
    fn get_input_report_within(&mut self, buf: &mut [u8], timeout: Duration) -> DeviceResult<usize> {
        let _ = timeout;
        self.get_input_report(buf)
    }

    /// Sends an output report as a SET_REPORT request on the control pipe instead
    /// of over the interrupt pipe as [`HidIo::write`] does. The control pipe may
    /// carry several 64-byte packets per 1-ms USB frame where a full-speed
    /// interrupt pipe carries one; whether a device takes output reports that way
    /// is up to its firmware. Not every handle can (see [`WithInputReports`]).
    fn send_output_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        let _ = data;
        Err(DeviceError::Unsupported("output reports on the control pipe".into()))
    }

    /// The interface's longest feature report, with its id, where this handle puts
    /// every feature report into a buffer of that length (Windows): a longer one is
    /// cut there. `None` where reports go out at their own length (Linux), or the
    /// length isn't known. Default: `None`.
    fn feature_report_len(&mut self) -> Option<usize> {
        None
    }
}

/// What a controller that reads its fans once, when it is opened, says about fans
/// plugged in later: Reconnect on the Devices page opens it afresh.
pub const FANS_CHANGED: &str = "Fans added or removed? Use Reconnect.";

/// How a device reaches the PC, as the name its driver gives it ends: drivers that
/// open one device both on its cable and through its receiver tell the two apart so
/// ("Aerox 3 (wired)", "G502 X Plus (receiver)", "Kraken V4 (wireless)", which is the
/// receiver's id). `None`: the name says nothing of it.
pub fn link_in_name(name: &str) -> Option<candela_core::Link> {
    use candela_core::Link::{Bluetooth, Cable, Receiver};
    let inner = name.trim_end().strip_suffix(')')?.rsplit_once('(')?.1;
    match inner.to_ascii_lowercase().as_str() {
        "wired" | "cable" | "usb cable" => Some(Cable),
        "receiver" | "xbox receiver" | "dongle" | "wireless dongle" | "wireless" => Some(Receiver),
        "bluetooth" => Some(Bluetooth),
        _ => None,
    }
}

/// Converts a hidapi error into a device error, recognising unplugged devices and
/// timed-out writes (see [`classify`]).
pub fn hid_err(e: hidapi::HidError) -> DeviceError {
    classify(DeviceError::Io(e.to_string()))
}

/// The system errors that say the device is gone: on Windows the ones Microsoft
/// describes that way (ERROR_DEV_NOT_EXIST, ERROR_NO_SUCH_DEVICE,
/// ERROR_DEVICE_NOT_CONNECTED, ERROR_DEVICE_REMOVED), not the general ones a device
/// that is still there gives too (31, "not functioning"; 995, "aborted"); on Linux
/// ENODEV and ESHUTDOWN.
const fn gone_codes(windows: bool) -> &'static [i32] {
    if windows { &[55, 433, 1167, 1617] } else { &[19, 108] }
}

/// Refines an I/O error: an unplugged device (a poll hang-up, or one of
/// [`gone_codes`]) becomes [`DeviceError::Disconnected`], which tells the service to
/// stop retrying; a write that timed out becomes [`DeviceError::Timeout`]. Other
/// errors are returned unchanged.
pub fn classify(e: DeviceError) -> DeviceError {
    classify_on(e, cfg!(windows))
}

fn classify_on(e: DeviceError, windows: bool) -> DeviceError {
    const TIMED_OUT: &[i32] = if cfg!(windows) { &[121, 1460] } else { &[110] };
    match e {
        DeviceError::Io(msg) => {
            let code = os_error_code(&msg);
            if msg.contains("device disconnected") || code.is_some_and(|c| gone_codes(windows).contains(&c)) {
                DeviceError::Disconnected
            } else if msg.contains("WaitTimedOut") || code.is_some_and(|c| TIMED_OUT.contains(&c))
            {
                DeviceError::Timeout
            } else {
                DeviceError::Io(msg)
            }
        }
        e => e,
    }
}

/// The number in a `std::io::Error` message such as "No such device (os error 19)".
pub fn os_error_code(msg: &str) -> Option<i32> {
    let start = msg.rfind("(os error ")? + "(os error ".len();
    let rest = &msg[start..];
    rest[..rest.find(')')?].parse().ok()
}

impl HidIo for HidDevice {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        HidDevice::write(self, data).map_err(hid_err)
    }

    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        match HidDevice::read_timeout(self, buf, timeout_ms).map_err(hid_err)? {
            0 => Err(DeviceError::Timeout),
            n => Ok(n),
        }
    }

    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        HidDevice::send_feature_report(self, data).map_err(hid_err)
    }

    fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        HidDevice::get_feature_report(self, buf).map_err(hid_err)
    }

    /// hidraw's `HIDIOCGINPUT`. hidapi's Windows backend has no equivalent; see
    /// [`WithInputReports`].
    #[cfg(target_os = "linux")]
    fn get_input_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        HidDevice::get_input_report(self, buf).map_err(hid_err)
    }

    /// hidraw's `HIDIOCSOUTPUT`. Not on Windows, where hidapi 2.6's sends the
    /// report in a buffer of the interface's feature-report length, cutting a
    /// longer output report short; [`WithInputReports`] sends it instead.
    #[cfg(not(windows))]
    fn send_output_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        HidDevice::send_output_report(self, data).map_err(hid_err)
    }
}

/// How long a request on the control pipe (a feature report, an input report asked
/// for) may take on Windows before it is cancelled: what Linux allows by itself.
#[cfg(windows)]
const REQUEST_LIMIT: Duration = Duration::from_secs(5);

/// Why nothing goes through a handle any more ([`on_dead_handle`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dead<'a> {
    /// A write timed out on Windows and the handle was closed for it ([`HidHandle`]):
    /// the device's HID path.
    TimedOut(&'a str),
    /// The system says that the device is gone ([`classify`]), or the handle was closed
    /// before.
    Gone,
}

/// What the service wants to know of dead handles; see [`on_dead_handle`].
static DEAD: OnceLock<fn(Dead<'_>)> = OnceLock::new();

/// Has `told` called whenever a call finds its handle dead, on the thread that made the
/// call: a driver may have nobody to tell (it asked for the fans' speeds, and shows a
/// failed read as a missing speed). Only the first `told` counts.
pub fn on_dead_handle(told: fn(Dead<'_>)) {
    let _ = DEAD.set(told);
}

/// The result of a call, which the service hears of if the device is gone.
fn heard<T>(r: DeviceResult<T>) -> DeviceResult<T> {
    if matches!(r, Err(DeviceError::Disconnected))
        && let Some(told) = DEAD.get()
    {
        told(Dead::Gone);
    }
    r
}

/// An open HID interface: hidapi's handle, closed for good once a write timed out
/// on Windows.
///
/// hidapi gives up waiting for a write after a second there but leaves it running,
/// and the next write reuses its buffer and its bookkeeping: old data can go out,
/// or a failure count as success. Closing cancels it: hidapi's drop calls
/// `CancelIoEx` and waits for the cancelled write to end before its buffer goes
/// (only a USB driver that never ends a cancelled transfer would hold it up). That
/// is only sure while one write is out, so it happens at the first timeout. That
/// write gives [`DeviceError::Timeout`]; every later call gives
/// [`DeviceError::Disconnected`], so the service opens the device afresh.
///
/// On Linux the kernel itself takes back a write that timed out, and the handle
/// stays open.
///
/// Feature reports go out on a second handle on Windows, opened at the first one,
/// which cancels a request that takes too long; hidapi waits without a limit.
pub struct HidHandle<I = HidDevice> {
    dev: Option<I>,
    close_on_timeout: bool,
    path: String,
    /// The second handle; `Some(None)`: it couldn't be opened, hidapi's calls serve.
    #[cfg(windows)]
    control: Option<Option<win_input::InputHandle>>,
}

impl<I> HidHandle<I> {
    fn new(dev: I, path: &std::ffi::CStr) -> Self {
        Self {
            dev: Some(dev),
            close_on_timeout: cfg!(windows),
            path: path.to_string_lossy().into_owned(),
            #[cfg(windows)]
            control: None,
        }
    }

    fn dev(&mut self) -> DeviceResult<&mut I> {
        self.dev.as_mut().ok_or(DeviceError::Disconnected)
    }

    /// The handle for feature reports, unless this one is closed or it can't be had.
    #[cfg(windows)]
    fn control(&mut self) -> Option<&win_input::InputHandle> {
        self.dev.as_ref()?;
        let path = &self.path;
        self.control
            .get_or_insert_with(|| {
                let path = std::ffi::CString::new(path.as_str()).ok()?;
                win_input::InputHandle::open(&path)
                    .inspect_err(|e| tracing::debug!("{}: feature reports without a time limit: {e}", path.to_string_lossy()))
                    .ok()
            })
            .as_ref()
    }
}

impl HidHandle {
    /// The interface's report descriptor (on Windows rebuilt from its parsed form).
    pub fn get_report_descriptor(&self, buf: &mut [u8]) -> hidapi::HidResult<usize> {
        match &self.dev {
            Some(dev) => dev.get_report_descriptor(buf),
            None => Err(hidapi::HidError::HidApiErrorEmpty),
        }
    }
}

impl<I: HidIo> HidIo for HidHandle<I> {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        let r = self.dev().and_then(|dev| dev.write(data));
        match r {
            Err(DeviceError::Timeout) if self.close_on_timeout => {
                self.dev = None;
                tracing::info!("{}: a write timed out; its handle is closed, which cancels it", self.path);
                if let Some(told) = DEAD.get() {
                    told(Dead::TimedOut(&self.path));
                }
                Err(DeviceError::Timeout)
            }
            r => heard(r).map_err(|e| refused(e, cfg!(windows))),
        }
    }

    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        heard(self.dev().and_then(|dev| dev.read_timeout(buf, timeout_ms)))
    }

    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        #[cfg(windows)]
        if let Some(h) = self.control()
            && h.feature_len > 0
            && !data.is_empty()
        {
            return heard(h.send_feature(data, REQUEST_LIMIT));
        }
        heard(self.dev().and_then(|dev| dev.send_feature_report(data)))
    }

    fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        #[cfg(windows)]
        if let Some(h) = self.control()
            && !buf.is_empty()
        {
            return heard(h.get_feature(buf, REQUEST_LIMIT));
        }
        heard(self.dev().and_then(|dev| dev.get_feature_report(buf)))
    }

    fn get_input_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        heard(self.dev().and_then(|dev| dev.get_input_report(buf)))
    }

    fn get_input_report_within(&mut self, buf: &mut [u8], timeout: Duration) -> DeviceResult<usize> {
        heard(self.dev().and_then(|dev| dev.get_input_report_within(buf, timeout)))
    }

    fn send_output_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        heard(self.dev().and_then(|dev| dev.send_output_report(data)))
    }

    /// On Windows the length [`HidIo::send_feature_report`] fits every report to
    /// (the second handle's); when that handle can't be had, `None`.
    fn feature_report_len(&mut self) -> Option<usize> {
        #[cfg(windows)]
        return self.control().map(|h| h.feature_len).filter(|&n| n > 0);
        #[cfg(not(windows))]
        None
    }
}

/// Says what a refused write means on Windows (ERROR_ACCESS_DENIED). When another
/// program keeps an interface to itself, or Windows does (keyboards and mice),
/// hidapi still opens it, without write access: feature reports may work, writes
/// never do.
fn refused(e: DeviceError, windows: bool) -> DeviceError {
    match e {
        DeviceError::Io(msg) if windows && os_error_code(&msg) == Some(5) => DeviceError::Io(format!(
            "Windows gives no write access to the device. Another program may keep it to itself: \
             close the maker's app, then reconnect the device ({msg})"
        )),
        e => e,
    }
}

/// `data` in a buffer of `len` bytes, cut or padded with zeros: Windows takes a
/// feature report only at the length of the interface's longest.
#[cfg(any(windows, test))]
fn fit(data: &[u8], len: usize) -> Vec<u8> {
    let mut report = data.to_vec();
    report.resize(len, 0);
    report
}

/// A HID handle that can also ask for input reports and send output reports on
/// the control pipe on Windows, where hidapi's native backend can't (it has no
/// input reports on request, and its output reports on the control pipe are cut
/// to the feature-report length): there a second handle on the same interface
/// asks with `IOCTL_HID_GET_INPUT_REPORT` (what `HidD_GetInputReport`, which
/// L-Connect and FanControl use, sends) and sends with `IOCTL_HID_SET_OUTPUT_REPORT`
/// (`HidD_SetOutputReport`'s), both cancelled after a time limit, and padded like every Windows output report to the
/// interface's longest. Elsewhere it only passes everything through.
pub struct WithInputReports<I> {
    inner: I,
    #[cfg(windows)]
    input: Option<win_input::InputHandle>,
}

/// Wraps `inner`, the open interface `info`; on Windows this opens the second
/// handle (a failure only means no input reports, and is logged).
pub fn with_input_reports<I: HidIo>(inner: I, info: &hidapi::DeviceInfo) -> WithInputReports<I> {
    #[cfg(windows)]
    let input = match win_input::InputHandle::open(info.path()) {
        Ok(h) => Some(h),
        Err(e) => {
            tracing::warn!("{}: no input reports on request: {e}", info.path().to_string_lossy());
            None
        }
    };
    #[cfg(not(windows))]
    let _ = info;
    WithInputReports {
        inner,
        #[cfg(windows)]
        input,
    }
}

impl<I: HidIo> HidIo for WithInputReports<I> {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        self.inner.write(data)
    }

    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        self.inner.read_timeout(buf, timeout_ms)
    }

    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        self.inner.send_feature_report(data)
    }

    fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        self.inner.get_feature_report(buf)
    }

    #[cfg(windows)]
    fn get_input_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        self.get_input_report_within(buf, REQUEST_LIMIT)
    }

    #[cfg(windows)]
    fn get_input_report_within(&mut self, buf: &mut [u8], timeout: Duration) -> DeviceResult<usize> {
        match &self.input {
            Some(h) => heard(h.read(buf, timeout)),
            None => Err(DeviceError::Unsupported("input reports on request".into())),
        }
    }

    #[cfg(windows)]
    fn send_output_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        match &self.input {
            Some(h) => heard(h.send_output(data, REQUEST_LIMIT)),
            None => Err(DeviceError::Unsupported("output reports on the control pipe".into())),
        }
    }

    #[cfg(not(windows))]
    fn get_input_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        self.inner.get_input_report(buf)
    }

    #[cfg(not(windows))]
    fn get_input_report_within(&mut self, buf: &mut [u8], timeout: Duration) -> DeviceResult<usize> {
        self.inner.get_input_report_within(buf, timeout)
    }

    #[cfg(not(windows))]
    fn send_output_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        self.inner.send_output_report(data)
    }
}

/// Input reports on request, and output and feature reports on the control pipe,
/// on a handle of its own (untested on real hardware).
#[cfg(windows)]
mod win_input {
    use super::{classify, fit};
    use candela_core::{DeviceError, DeviceResult};
    use std::ffi::CStr;
    use std::time::Duration;
    use windows_sys::Win32::Devices::HumanInterfaceDevice::{
        HIDP_CAPS, HidD_FreePreparsedData, HidD_GetPreparsedData, HidP_GetCaps, PHIDP_PREPARSED_DATA,
    };
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_IO_PENDING, GENERIC_READ, GENERIC_WRITE, GetLastError, HANDLE,
        INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows_sys::Win32::System::IO::{CancelIoEx, DeviceIoControl, GetOverlappedResult, OVERLAPPED};
    use windows_sys::Win32::System::Threading::{CreateEventW, INFINITE, ResetEvent, WaitForSingleObject};

    /// `IOCTL_HID_GET_INPUT_REPORT`: `HID_OUT_CTL_CODE(104)` (hidclass.h), the
    /// request `HidD_GetInputReport` sends.
    const IOCTL_HID_GET_INPUT_REPORT: u32 = (0x0b << 16) | (104 << 2) | 2;
    /// `IOCTL_HID_GET_FEATURE`: `HID_OUT_CTL_CODE(100)`, `HidD_GetFeature`'s.
    const IOCTL_HID_GET_FEATURE: u32 = (0x0b << 16) | (100 << 2) | 2;
    /// `IOCTL_HID_SET_FEATURE`: `HID_IN_CTL_CODE(100)`, `HidD_SetFeature`'s.
    const IOCTL_HID_SET_FEATURE: u32 = (0x0b << 16) | (100 << 2) | 1;
    /// `IOCTL_HID_SET_OUTPUT_REPORT`: `HID_IN_CTL_CODE(101)`,
    /// `HidD_SetOutputReport`'s.
    const IOCTL_HID_SET_OUTPUT_REPORT: u32 = (0x0b << 16) | (101 << 2) | 1;
    /// HID class success (`HIDP_STATUS_SUCCESS`).
    const HIDP_STATUS_SUCCESS: i32 = 0x0011_0000;

    /// A second handle on a HID interface, opened for overlapped I/O, with the
    /// event its requests signal.
    pub(super) struct InputHandle {
        handle: HANDLE,
        event: HANDLE,
        /// The interface's longest output report, with its id: every output
        /// report goes out at least this long.
        output_len: usize,
        /// The same of its feature reports (0: it has none, or it isn't known).
        pub(super) feature_len: usize,
    }

    // SAFETY: Win32 file and event handles can be used from any thread; these are
    // only used through `&self` by the thread that owns the device.
    unsafe impl Send for InputHandle {}

    impl InputHandle {
        /// Opens `path` shared, read-write like hidapi does, else without access
        /// rights (enough for HID class requests on most collections).
        pub(super) fn open(path: &CStr) -> Result<Self, String> {
            let wide: Vec<u16> = path
                .to_string_lossy()
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            for access in [GENERIC_READ | GENERIC_WRITE, 0] {
                // SAFETY: `wide` is NUL-terminated and outlives the call; the
                // security attributes and template handle may be null.
                let handle = unsafe {
                    CreateFileW(
                        wide.as_ptr(),
                        access,
                        FILE_SHARE_READ | FILE_SHARE_WRITE,
                        std::ptr::null(),
                        OPEN_EXISTING,
                        FILE_FLAG_OVERLAPPED,
                        std::ptr::null_mut(),
                    )
                };
                if handle == INVALID_HANDLE_VALUE {
                    continue;
                }
                // SAFETY: manual-reset, unsignalled, unnamed; checked below.
                let event = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
                if event.is_null() {
                    let e = std::io::Error::last_os_error().to_string();
                    // SAFETY: opened above, closed once.
                    unsafe { CloseHandle(handle) };
                    return Err(e);
                }
                let (output_len, feature_len) = report_lens(handle).unwrap_or((0, 0));
                return Ok(Self { handle, event, output_len, feature_len });
            }
            Err(std::io::Error::last_os_error().to_string())
        }

        /// Asks for input report `buf[0]`, cancelling the request after `timeout`.
        pub(super) fn read(&self, buf: &mut [u8], timeout: Duration) -> DeviceResult<usize> {
            let got = self.request(IOCTL_HID_GET_INPUT_REPORT, buf, true, timeout)?;
            Ok(buf.len().min(got).max(1))
        }

        /// Asks for feature report `buf[0]`. Counts what it got as hidapi does: with
        /// the report id, which Windows leaves out of the count for id 0.
        pub(super) fn get_feature(&self, buf: &mut [u8], timeout: Duration) -> DeviceResult<usize> {
            let got = self.request(IOCTL_HID_GET_FEATURE, buf, true, timeout)?;
            Ok(got + usize::from(buf[0] == 0))
        }

        /// Sends `data` as a feature report.
        pub(super) fn send_feature(&self, data: &[u8], timeout: Duration) -> DeviceResult<()> {
            self.request(IOCTL_HID_SET_FEATURE, &mut fit(data, self.feature_len), false, timeout)
                .map(|_| ())
        }

        /// One HID class request with `buf`, which its answer goes into too if
        /// `answers`; cancelled after `timeout`. Returns the bytes transferred.
        fn request(&self, code: u32, buf: &mut [u8], answers: bool, timeout: Duration) -> DeviceResult<usize> {
            let len = u32::try_from(buf.len()).map_err(|_| DeviceError::Io("report too long".into()))?;
            // SAFETY: zeroed is a valid OVERLAPPED; the event is ours.
            let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
            ov.hEvent = self.event;
            let mut got = 0u32;
            let (out, out_len) = if answers {
                (buf.as_mut_ptr().cast(), len)
            } else {
                (std::ptr::null_mut(), 0)
            };
            // SAFETY: the handle and event are open; `buf` and `ov` stay alive and
            // unmoved until the request is over (waited for below, also after a
            // cancel).
            let ok = unsafe {
                ResetEvent(self.event);
                DeviceIoControl(
                    self.handle,
                    code,
                    buf.as_mut_ptr().cast(),
                    len,
                    out,
                    out_len,
                    &mut got,
                    &mut ov,
                )
            };
            // SAFETY: no call in between.
            if ok == 0 && unsafe { GetLastError() } != ERROR_IO_PENDING {
                return Err(last_error());
            }
            let ms = u32::try_from(timeout.as_millis()).unwrap_or(INFINITE);
            // SAFETY: the event is open.
            let waited = unsafe { WaitForSingleObject(self.event, ms) };
            if waited == WAIT_TIMEOUT {
                // SAFETY: the request is ours and still running; it must end
                // before `buf` and `ov` go, so the result is waited for.
                unsafe {
                    CancelIoEx(self.handle, &ov);
                    GetOverlappedResult(self.handle, &ov, &mut got, 1);
                }
                return Err(DeviceError::Timeout);
            }
            if waited != WAIT_OBJECT_0 {
                return Err(last_error());
            }
            // SAFETY: the request is over (its event is set).
            if unsafe { GetOverlappedResult(self.handle, &ov, &mut got, 0) } == 0 {
                return Err(last_error());
            }
            Ok(got as usize)
        }

        /// Sends `data` as an output report on the control pipe, padded with zeros
        /// to the interface's longest output report (Windows refuses shorter
        /// buffers).
        pub(super) fn send_output(&self, data: &[u8], timeout: Duration) -> DeviceResult<()> {
            let mut report = fit(data, data.len().max(self.output_len));
            self.request(IOCTL_HID_SET_OUTPUT_REPORT, &mut report, false, timeout)
                .map(|_| ())
        }
    }

    /// The interface's longest output and feature report, each with its id, from its
    /// HID caps.
    fn report_lens(handle: HANDLE) -> Option<(usize, usize)> {
        let mut data: PHIDP_PREPARSED_DATA = 0;
        // SAFETY: the handle is open; `data` is freed below.
        if unsafe { HidD_GetPreparsedData(handle, &mut data) } == 0 {
            return None;
        }
        // SAFETY: zeroed is a valid HIDP_CAPS; `data` came from the call above.
        let mut caps: HIDP_CAPS = unsafe { std::mem::zeroed() };
        let status = unsafe { HidP_GetCaps(data, &mut caps) };
        // SAFETY: from HidD_GetPreparsedData, freed once.
        unsafe { HidD_FreePreparsedData(data) };
        (status == HIDP_STATUS_SUCCESS)
            .then_some((usize::from(caps.OutputReportByteLength), usize::from(caps.FeatureReportByteLength)))
    }

    fn last_error() -> DeviceError {
        classify(DeviceError::Io(std::io::Error::last_os_error().to_string()))
    }

    impl Drop for InputHandle {
        fn drop(&mut self) {
            // SAFETY: opened by `open`, closed exactly once; no request is left
            // running (each is waited for).
            unsafe {
                CloseHandle(self.event);
                CloseHandle(self.handle);
            }
        }
    }
}

/// Opens the interface described by `info`.
pub fn open_device(api: &HidApi, info: &hidapi::DeviceInfo) -> Result<HidHandle, String> {
    info.open_device(api).map(|d| HidHandle::new(d, info.path())).map_err(|e| {
        let path = info.path().to_string_lossy();
        if cfg!(target_os = "linux") {
            format!("cannot open {path}: {e} (on Linux this usually means missing udev permissions; see docs/linux-permissions.md)")
        } else {
            format!("cannot open {path}: {e}")
        }
    })
}

/// Opens the interface at `path` (a path from an earlier enumeration), with the
/// same hint as [`open_device`] when that fails.
pub fn open_path(api: &HidApi, path: &std::ffi::CStr) -> Result<HidHandle, String> {
    api.open_path(path).map(|d| HidHandle::new(d, path)).map_err(|e| {
        let path = path.to_string_lossy();
        if cfg!(target_os = "linux") {
            format!("cannot open {path}: {e} (on Linux this usually means missing udev permissions; see docs/linux-permissions.md)")
        } else {
            format!("cannot open {path}: {e}")
        }
    })
}

/// Where a USB HID interface sits, from its Linux sysfs path, e.g.
/// `/sys/devices/pci0000:00/0000:00:14.0/usb1/1-4.2/1-4.2:1.1/0003:1B1C:0C1E.0005`
/// gives `("0000:00:14.0-4.2", ":1.1")`: the host controller plus the port chain
/// (without the bus number, which depends on enumeration order), and the
/// configuration and interface. Both survive reboots and replugging into the same
/// port, unlike `/dev/hidrawN`. `None` for non-USB HID (Bluetooth, I²C).
pub fn usb_location_from_sysfs(dev: &std::path::Path) -> Option<(String, String)> {
    let iface = dev.parent()?.file_name()?.to_str()?; // "1-4.2:1.1"
    let (port, cfg_iface) = iface.split_once(':')?; // ("1-4.2", "1.1")
    let (_bus, chain) = port.split_once('-')?; // ("1", "4.2")
    let comps: Vec<&str> = dev.iter().filter_map(|c| c.to_str()).collect();
    let usb = comps.iter().position(|c| {
        c.strip_prefix("usb")
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    })?;
    let host = comps.get(usb.checked_sub(1)?)?;
    Some((format!("{host}-{chain}"), format!(":{cfg_iface}")))
}

/// The USB location of a hidraw interface on Linux (see [`usb_location_from_sysfs`]).
#[cfg(target_os = "linux")]
fn usb_location(info: &hidapi::DeviceInfo) -> Option<(String, String)> {
    let node = info.path().to_str().ok()?.strip_prefix("/dev/")?;
    let dev = std::fs::canonicalize(format!("/sys/class/hidraw/{node}/device")).ok()?;
    usb_location_from_sysfs(&dev)
}

/// Windows HID paths already carry a port-based instance id, so nothing extra is needed.
#[cfg(not(target_os = "linux"))]
fn usb_location(_info: &hidapi::DeviceInfo) -> Option<(String, String)> {
    None
}

/// The USB port of the HID interface at `path`, as [`port_id`] puts it into an id
/// (`usb-1-4.2:1.0` on Linux; the path itself on Windows, which carries a port-based
/// instance id, and wherever the port can't be read).
pub fn port_of_path(path: &str) -> String {
    #[cfg(target_os = "linux")]
    {
        let port = path
            .strip_prefix("/dev/")
            .and_then(|node| std::fs::canonicalize(format!("/sys/class/hidraw/{node}/device")).ok())
            .and_then(|dev| usb_location_from_sysfs(&dev));
        if let Some((port, iface)) = port {
            return format!("usb-{port}{iface}");
        }
    }
    path.to_string()
}

/// A key identifying the physical device behind an interface, the same for all of
/// its interfaces: vendor and product, then the USB device it belongs to (its port
/// on Linux, the USB device in Windows' device tree), else the serial number, else
/// the path without its interface suffix (Windows).
///
/// The USB device comes before the serial number, which doesn't tell twins apart:
/// every Lian Li UNI hub reports the same one. The key only groups what one
/// enumeration lists; nothing keeps it, so it needn't survive a move to another
/// port (device ids do: [`device_id`]).
pub fn physical_key(info: &hidapi::DeviceInfo) -> String {
    physical_key_of(
        info.vendor_id(),
        info.product_id(),
        info.serial_number(),
        usb_device(info).as_deref(),
        &info.path().to_string_lossy(),
    )
}

/// [`physical_key`] only when it names the USB device itself (its port on Linux,
/// its instance id on Windows): never the serial number or the path, which twins
/// of some models share. `None` for HID that isn't on USB, and when Windows'
/// device tree couldn't be read.
pub fn usb_key(info: &hidapi::DeviceInfo) -> Option<String> {
    usb_device(info).map(|usb| format!("{:04x}:{:04x}:{usb}", info.vendor_id(), info.product_id()))
}

/// [`physical_key`] from an interface's ids, serial number, USB device and path.
pub fn physical_key_of(vid: u16, pid: u16, serial: Option<&str>, usb: Option<&str>, path: &str) -> String {
    if let Some(usb) = usb {
        return format!("{vid:04x}:{pid:04x}:{usb}");
    }
    let serial = serial.unwrap_or("").trim();
    if !serial.is_empty() {
        return format!("{vid:04x}:{pid:04x}:{serial}");
    }
    // Windows paths carry "&mi_XX" / "&col_XX" per interface. Strip the
    // interface-specific tail so collections of one device match.
    let lower = path.to_ascii_lowercase();
    let cut = ["&mi_", "&col"]
        .iter()
        .filter_map(|m| lower.find(m))
        .min()
        .unwrap_or(lower.len());
    format!("{vid:04x}:{pid:04x}:{}", &path[..cut])
}

/// The USB device behind a HID interface, the same for all of its interfaces and
/// different for two devices of one model: on Linux its port
/// (`usb-0000:00:14.0-4.2`), on Windows the instance id of the USB device
/// (`USB\VID_0CF2&PID_A102\6&2E1C8B4&0&3`: its serial number when that is unique,
/// else its port; see `usb_tree.rs`). `None` for HID that isn't on USB.
#[cfg(target_os = "linux")]
fn usb_device(info: &hidapi::DeviceInfo) -> Option<String> {
    usb_location(info).map(|(port, _)| format!("usb-{port}"))
}

#[cfg(windows)]
fn usb_device(info: &hidapi::DeviceInfo) -> Option<String> {
    usb_tree::of_path(info.path())
}

#[cfg(not(any(target_os = "linux", windows)))]
fn usb_device(_info: &hidapi::DeviceInfo) -> Option<String> {
    None
}

#[cfg(any(windows, test))]
mod usb_tree;

pub mod plugged;

/// The paths of the HID interfaces plugged in now, from Windows' device tree. Reads
/// only: hidapi's list opens every device for a moment and asks for its names.
/// `None` when it can't be read, and elsewhere, where hidapi opens nothing.
pub fn listed_paths() -> Option<std::collections::BTreeSet<String>> {
    #[cfg(windows)]
    return usb_tree::interfaces();
    #[cfg(not(windows))]
    None
}

/// The USB hub the device behind the HID interface at `path` hangs on: on Linux its
/// port chain without the last port (`usb-0000:00:14.0-4` for a device at `…-4.2`,
/// the host controller's root hub `usb-0000:00:14.0` for a root port), on Windows
/// the instance id of the hub above its USB device. A hint for telling which of two
/// devices plugged in side by side belong together (two ends of one Y cable on a
/// motherboard header), never proof. `None` for HID that isn't on USB, or when it
/// can't be read. Reads only: nothing is opened.
#[cfg(target_os = "linux")]
pub fn usb_hub_of_path(path: &str) -> Option<String> {
    let node = path.strip_prefix("/dev/")?;
    let dev = std::fs::canonicalize(format!("/sys/class/hidraw/{node}/device")).ok()?;
    let (port, _) = usb_location_from_sysfs(&dev)?;
    Some(hub_of_port(&port))
}

#[cfg(windows)]
pub fn usb_hub_of_path(path: &str) -> Option<String> {
    let path = std::ffi::CString::new(path).ok()?;
    usb_tree::hub_of_path(&path)
}

#[cfg(not(any(target_os = "linux", windows)))]
pub fn usb_hub_of_path(_path: &str) -> Option<String> {
    None
}

/// Where the USB device behind a HID interface is, on Windows ([`usb_place_of_path`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsbPlace {
    /// The USB device's instance id.
    pub device: String,
    /// Its hub's instance id and its port there, when they can be read.
    pub hub: Option<String>,
    pub port: Option<u32>,
}

/// Which USB device the HID interface at `path` belongs to, and the hub and port it
/// is on, from Windows' device tree. `None` for HID that isn't on USB, and elsewhere
/// than Windows. Reads only: nothing is opened.
pub fn usb_place_of_path(path: &str) -> Option<UsbPlace> {
    #[cfg(windows)]
    {
        let cpath = std::ffi::CString::new(path).ok()?;
        let device = usb_tree::of_path(&cpath)?;
        Some(UsbPlace { hub: usb_tree::hub_of_path(&cpath), port: usb_tree::port_of(&device), device })
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        None
    }
}

/// The hub of the USB device at `port` ([`usb_location_from_sysfs`]'s
/// `0000:00:14.0-4.2`): `usb-0000:00:14.0-4`; for a root port (`…-4`) the host
/// controller's root hub, `usb-0000:00:14.0`.
#[cfg(any(target_os = "linux", test))]
fn hub_of_port(port: &str) -> String {
    match port.rsplit_once('-') {
        Some((host, chain)) => match chain.rsplit_once('.') {
            Some((up, _)) => format!("usb-{host}-{up}"),
            None => format!("usb-{host}"),
        },
        None => format!("usb-{port}"),
    }
}

/// A stable device id: `driver:vid:pid:serial`. Devices without a serial number (many
/// lighting controllers) use their USB port on Linux (`usb-0000:00:14.0-4.2:1.1`), since
/// `/dev/hidrawN` numbering changes between boots, and the HID path elsewhere (on
/// Windows it embeds a port-based instance id). Characters that are awkward in URLs
/// are replaced.
pub fn device_id(driver: &str, info: &hidapi::DeviceInfo) -> String {
    let serial = info.serial_number().unwrap_or("").trim();
    let tail = if !serial.is_empty() {
        serial.to_string()
    } else if let Some((port, iface)) = usb_location(info) {
        format!("usb-{port}{iface}")
    } else {
        info.path().to_string_lossy().into_owned()
    };
    sanitize_id(&format!(
        "{driver}:{:04x}:{:04x}:{tail}",
        info.vendor_id(),
        info.product_id()
    ))
}

/// The top-level collection a Windows HID path names (`…&col03…` → 3), if any.
pub fn path_collection(path: &str) -> Option<u8> {
    let lower = path.to_ascii_lowercase();
    let at = lower.find("&col")? + 4;
    let digits: String = lower[at..].chars().take_while(|c| c.is_ascii_hexdigit()).collect();
    u8::from_str_radix(&digits, 16).ok()
}

/// Like [`device_id`], but always from the USB port (Linux) or the HID path
/// (Windows, where it embeds a port-based instance id), never the serial number: for
/// devices whose units all report the same serial (every Lian Li UNI hub does).
pub fn port_id(driver: &str, info: &hidapi::DeviceInfo) -> String {
    let tail = match usb_location(info) {
        Some((port, iface)) => format!("usb-{port}{iface}"),
        None => info.path().to_string_lossy().into_owned(),
    };
    sanitize_id(&format!(
        "{driver}:{:04x}:{:04x}:{tail}",
        info.vendor_id(),
        info.product_id()
    ))
}

/// Replaces characters that are awkward in URLs and file names with `_` (as device
/// ids have them).
pub fn sanitize_id(raw: &str) -> String {
    raw.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, ':' | '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Recorded traffic of a [`MockIo`], shared so tests can inspect it after the
/// mock has been moved into a driver.
#[derive(Debug, Default)]
pub struct MockLog {
    /// Every output report written, in order.
    pub writes: Vec<Vec<u8>>,
    /// Every feature report sent, in order.
    pub features: Vec<Vec<u8>>,
    /// How many input reports were asked for (`get_input_report`).
    pub input_requests: usize,
    /// Output reports sent on the control pipe (`send_output_report`), in order.
    pub control_outputs: Vec<Vec<u8>>,
    /// Interrupt-pipe output reports (`false`) and control-pipe reports (`true`:
    /// feature reports, and output reports sent with `send_output_report`)
    /// together, in the order sent.
    pub sequence: Vec<(bool, Vec<u8>)>,
}

/// A scripted HID device for tests.
#[derive(Clone, Default)]
pub struct MockIo {
    pub log: Arc<Mutex<MockLog>>,
    /// Replies returned by `read_timeout`, in order. Empty means timeout.
    pub replies: Arc<Mutex<VecDeque<Vec<u8>>>>,
    /// Replies returned by `get_feature_report`, in order.
    pub feature_replies: Arc<Mutex<VecDeque<Vec<u8>>>>,
    /// Replies returned by `get_input_report`, in order. Empty means timeout.
    pub input_replies: Arc<Mutex<VecDeque<Vec<u8>>>>,
    /// So many output reports from now on arrive and report an error all the same.
    pub failing: Arc<Mutex<usize>>,
    /// Which of the next feature reports do the same.
    pub failing_features: Arc<Mutex<VecDeque<bool>>>,
    /// What [`HidIo::feature_report_len`] says: a Windows interface's longest
    /// feature report.
    pub feature_len: Arc<Mutex<Option<usize>>>,
}

impl MockIo {
    pub fn new() -> Self {
        Self::default()
    }

    /// The next `n` output reports arrive (they are recorded) and report an error
    /// all the same.
    pub fn fail_writes(&self, n: usize) {
        *self.failing.lock().unwrap() = n;
    }

    /// Which of the next feature reports arrive (they are recorded) and report an error
    /// all the same.
    pub fn fail_features(&self, which: &[bool]) {
        *self.failing_features.lock().unwrap() = which.iter().copied().collect();
    }

    /// Plays an interface on Windows whose longest feature report is `len` bytes.
    pub fn set_feature_len(&self, len: Option<usize>) {
        *self.feature_len.lock().unwrap() = len;
    }

    /// Queues an input report for the next `read_timeout`.
    pub fn push_reply(&self, data: impl Into<Vec<u8>>) {
        self.replies.lock().unwrap().push_back(data.into());
    }

    /// Queues a feature report for the next `get_feature_report`.
    pub fn push_feature_reply(&self, data: impl Into<Vec<u8>>) {
        self.feature_replies.lock().unwrap().push_back(data.into());
    }

    /// Queues an input report for the next `get_input_report`.
    pub fn push_input_reply(&self, data: impl Into<Vec<u8>>) {
        self.input_replies.lock().unwrap().push_back(data.into());
    }

    /// How many input reports were asked for so far.
    pub fn input_requests(&self) -> usize {
        self.log.lock().unwrap().input_requests
    }

    /// All output reports written so far.
    pub fn writes(&self) -> Vec<Vec<u8>> {
        self.log.lock().unwrap().writes.clone()
    }

    /// All feature reports sent so far.
    pub fn features(&self) -> Vec<Vec<u8>> {
        self.log.lock().unwrap().features.clone()
    }

    /// Output reports sent on the control pipe so far.
    pub fn control_outputs(&self) -> Vec<Vec<u8>> {
        self.log.lock().unwrap().control_outputs.clone()
    }

    /// Interrupt-pipe output reports (`false`) and control-pipe reports (`true`)
    /// together, in the order sent.
    pub fn sequence(&self) -> Vec<(bool, Vec<u8>)> {
        self.log.lock().unwrap().sequence.clone()
    }

    pub fn clear(&self) {
        let mut l = self.log.lock().unwrap();
        l.writes.clear();
        l.features.clear();
        l.control_outputs.clear();
        l.sequence.clear();
        l.input_requests = 0;
    }
}

impl HidIo for MockIo {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        let mut l = self.log.lock().unwrap();
        l.writes.push(data.to_vec());
        l.sequence.push((false, data.to_vec()));
        let mut failing = self.failing.lock().unwrap();
        if *failing > 0 {
            *failing -= 1;
            return Err(DeviceError::Io("the write failed".into()));
        }
        Ok(data.len())
    }

    fn read_timeout(&mut self, buf: &mut [u8], _timeout_ms: i32) -> DeviceResult<usize> {
        match self.replies.lock().unwrap().pop_front() {
            Some(r) => {
                let n = r.len().min(buf.len());
                buf[..n].copy_from_slice(&r[..n]);
                Ok(n)
            }
            None => Err(DeviceError::Timeout),
        }
    }

    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        let mut l = self.log.lock().unwrap();
        l.features.push(data.to_vec());
        l.sequence.push((true, data.to_vec()));
        match self.failing_features.lock().unwrap().pop_front() {
            Some(true) => Err(DeviceError::Io("the report failed".into())),
            _ => Ok(()),
        }
    }

    fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        match self.feature_replies.lock().unwrap().pop_front() {
            Some(r) => {
                let n = r.len().min(buf.len());
                buf[..n].copy_from_slice(&r[..n]);
                Ok(n)
            }
            None => Err(DeviceError::Timeout),
        }
    }

    fn get_input_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        self.log.lock().unwrap().input_requests += 1;
        match self.input_replies.lock().unwrap().pop_front() {
            Some(r) => {
                let n = r.len().min(buf.len());
                buf[..n].copy_from_slice(&r[..n]);
                Ok(n)
            }
            None => Err(DeviceError::Timeout),
        }
    }

    fn send_output_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        let mut l = self.log.lock().unwrap();
        l.control_outputs.push(data.to_vec());
        l.sequence.push((true, data.to_vec()));
        Ok(())
    }

    fn feature_report_len(&mut self) -> Option<usize> {
        *self.feature_len.lock().unwrap()
    }
}

/// Which way one step of a recorded HID exchange went (see [`TraceStep`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TraceDir {
    /// An output report the host wrote.
    Out,
    /// An input report from the device: read from its interrupt pipe, or asked for
    /// with `get_input_report`.
    In,
    /// A feature report the host sent.
    FeatureOut,
    /// A feature report the host read.
    FeatureIn,
}

impl TraceDir {
    /// Whether the host sends it: the steps a replay checks.
    pub fn from_host(self) -> bool {
        matches!(self, TraceDir::Out | TraceDir::FeatureOut)
    }

    /// The name a trace file uses.
    pub fn name(self) -> &'static str {
        match self {
            TraceDir::Out => "out",
            TraceDir::In => "in",
            TraceDir::FeatureOut => "feature_out",
            TraceDir::FeatureIn => "feature_in",
        }
    }
}

/// One step of a recorded HID exchange. A trace is a file of JSON lines, one step
/// per line in the order they happened:
/// `{"dir":"out"|"in"|"feature_out"|"feature_in","data":"<hex>"}`, the data
/// following hidapi's conventions (byte 0 is the report id, `00` for devices
/// without numbered reports). Reads that timed out leave no step: silence is
/// what a replay answers when no input is waiting.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TraceStep {
    pub dir: TraceDir,
    #[serde(with = "hex_data")]
    pub data: Vec<u8>,
}

impl TraceStep {
    pub fn new(dir: TraceDir, data: impl Into<Vec<u8>>) -> Self {
        Self {
            dir,
            data: data.into(),
        }
    }
}

/// Trace data as a hex string: lowercase when written; upper case and spaces
/// between bytes are accepted when read, for traces typed or pasted by hand.
mod hex_data {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(data: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&super::hex(data))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(d)?;
        super::unhex(&text).map_err(serde::de::Error::custom)
    }
}

fn hex(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Result<Vec<u8>, String> {
    let digits: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if !digits.len().is_multiple_of(2) {
        return Err(format!("{} hex digits: bytes take two each", digits.len()));
    }
    digits
        .chunks_exact(2)
        .map(|pair| {
            let digit = |c: u8| {
                (c as char)
                    .to_digit(16)
                    .ok_or_else(|| format!("{:?} is not a hex digit", c as char))
            };
            Ok((digit(pair[0])? * 16 + digit(pair[1])?) as u8)
        })
        .collect()
}

/// Reads a trace, one [`TraceStep`] per line; blank lines are skipped. Errors name
/// the line.
pub fn parse_trace(text: &str) -> Result<Vec<TraceStep>, String> {
    text.lines()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty())
        .map(|(i, line)| serde_json::from_str(line).map_err(|e| format!("line {}: {e}", i + 1)))
        .collect()
}

/// Writes steps as [`parse_trace`] reads them, one line each.
pub fn trace_lines(steps: &[TraceStep]) -> String {
    steps
        .iter()
        .map(|s| {
            format!(
                "{{\"dir\":\"{}\",\"data\":\"{}\"}}\n",
                s.dir.name(),
                hex(&s.data)
            )
        })
        .collect()
}

/// A device that answers from a recorded trace ([`TraceStep`]) and checks that
/// the driver sends exactly the recorded output and feature reports, in order.
///
/// The device's steps come out when the device produced them: those recorded
/// before the first report from the host are waiting from the start, those
/// recorded after a host report once the driver has sent that report. Reads take
/// them in order (input reports from `read_timeout` and `get_input_report`,
/// feature reports from `get_feature_report`) and time out when none is waiting.
///
/// A report that differs from the recording fails with [`DeviceError::Protocol`],
/// and so does every report after it. Drivers may swallow errors, so tests call
/// [`ReplayIo::finish`], which names the first difference and any recorded report
/// the driver never sent. Clones share one replay, so a test keeps a clone after
/// handing the device to a driver.
#[derive(Clone)]
pub struct ReplayIo {
    state: Arc<Mutex<ReplayState>>,
}

struct ReplayState {
    steps: Vec<TraceStep>,
    /// The first step not handed out yet: after [`ReplayState::release`], a host
    /// step or the end.
    next: usize,
    inputs: VecDeque<Vec<u8>>,
    features: VecDeque<Vec<u8>>,
    /// The first difference from the recording.
    error: Option<String>,
}

impl ReplayState {
    /// Hands out the device's steps up to the next host step.
    fn release(&mut self) {
        while let Some(step) = self.steps.get(self.next) {
            match step.dir {
                TraceDir::In => self.inputs.push_back(step.data.clone()),
                TraceDir::FeatureIn => self.features.push_back(step.data.clone()),
                TraceDir::Out | TraceDir::FeatureOut => return,
            }
            self.next += 1;
        }
    }

    /// Checks a report the driver sends against the next recorded one.
    fn host(&mut self, dir: TraceDir, data: &[u8]) -> DeviceResult<usize> {
        if let Some(e) = &self.error {
            return Err(DeviceError::Protocol(format!(
                "replay stopped at an earlier difference: {e}"
            )));
        }
        let problem = match self.steps.get(self.next) {
            None => Some(format!(
                "the driver sent {} {} after the last recorded step",
                dir.name(),
                excerpt(data)
            )),
            Some(step) if step.dir != dir || step.data != data => Some(format!(
                "step {}: the trace has {} {}, the driver sent {} {}{}",
                self.next + 1,
                step.dir.name(),
                excerpt(&step.data),
                dir.name(),
                excerpt(data),
                first_difference(&step.data, data)
            )),
            Some(_) => None,
        };
        if let Some(p) = problem {
            self.error = Some(p.clone());
            return Err(DeviceError::Protocol(p));
        }
        self.next += 1;
        self.release();
        Ok(data.len())
    }
}

/// Up to 24 bytes in hex, and the length when there are more.
fn excerpt(data: &[u8]) -> String {
    const SHOWN: usize = 24;
    if data.len() <= SHOWN {
        hex(data)
    } else {
        format!("{}… ({} bytes)", hex(&data[..SHOWN]), data.len())
    }
}

/// Where two reports first differ, for the error message.
fn first_difference(expected: &[u8], actual: &[u8]) -> String {
    match expected.iter().zip(actual).position(|(a, b)| a != b) {
        Some(i) => format!(
            " (first difference at byte {i}: {:02x} recorded, {:02x} sent)",
            expected[i], actual[i]
        ),
        None if expected.len() != actual.len() => {
            format!(
                " ({} bytes recorded, {} sent)",
                expected.len(),
                actual.len()
            )
        }
        None => String::new(),
    }
}

/// Copies a waiting report into `buf` (cut to its length), or times out.
fn pop_into(queue: &mut VecDeque<Vec<u8>>, buf: &mut [u8]) -> DeviceResult<usize> {
    match queue.pop_front() {
        Some(r) => {
            let n = r.len().min(buf.len());
            buf[..n].copy_from_slice(&r[..n]);
            Ok(n)
        }
        None => Err(DeviceError::Timeout),
    }
}

impl ReplayIo {
    pub fn new(steps: Vec<TraceStep>) -> Self {
        let mut state = ReplayState {
            steps,
            next: 0,
            inputs: VecDeque::new(),
            features: VecDeque::new(),
            error: None,
        };
        state.release();
        Self {
            state: Arc::new(Mutex::new(state)),
        }
    }

    /// A replay of a trace file's text (see [`parse_trace`]).
    pub fn from_trace(text: &str) -> Result<Self, String> {
        parse_trace(text).map(Self::new)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ReplayState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Takes every input report waiting, for replays that hand them on themselves
    /// (such as onto an LCD test bus).
    pub fn take_inputs(&self) -> Vec<Vec<u8>> {
        self.lock().inputs.drain(..).collect()
    }

    /// `Ok` when the driver sent every recorded host report and nothing else;
    /// otherwise what went wrong first. Inputs left unread don't count.
    pub fn finish(&self) -> Result<(), String> {
        let s = self.lock();
        if let Some(e) = &s.error {
            return Err(e.clone());
        }
        let left = s.steps[s.next..]
            .iter()
            .filter(|st| st.dir.from_host())
            .count();
        match s.steps.get(s.next) {
            Some(step) => Err(format!(
                "the driver stopped early: {left} recorded host reports were not sent, starting \
                 with step {}: {} {}",
                s.next + 1,
                step.dir.name(),
                excerpt(&step.data)
            )),
            None => Ok(()),
        }
    }
}

impl HidIo for ReplayIo {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        self.lock().host(TraceDir::Out, data)
    }

    fn read_timeout(&mut self, buf: &mut [u8], _timeout_ms: i32) -> DeviceResult<usize> {
        pop_into(&mut self.lock().inputs, buf)
    }

    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        self.lock().host(TraceDir::FeatureOut, data).map(|_| ())
    }

    fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        let mut s = self.lock();
        // The report id the driver asks for must be the one recorded next.
        if let (Some(&want), Some(&recorded)) =
            (buf.first(), s.features.front().and_then(|f| f.first()))
            && want != recorded
        {
            let p = format!(
                "the driver asked for feature report {want:02x}, the trace has {recorded:02x} next"
            );
            s.error.get_or_insert(p.clone());
            return Err(DeviceError::Protocol(p));
        }
        pop_into(&mut s.features, buf)
    }

    fn get_input_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        pop_into(&mut self.lock().inputs, buf)
    }
}

#[cfg(test)]
mod collection_tests {
    use super::path_collection;

    #[test]
    fn collections_come_from_windows_paths() {
        let p = r"\\?\HID#VID_0B05&PID_1AD0&MI_02&Col03#8&2a1b3c&0&0002#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        assert_eq!(path_collection(p), Some(3));
        assert_eq!(path_collection(r"\\?\hid#vid_0b05&pid_1ad0&mi_02&col0a#x"), Some(10));
        assert_eq!(path_collection(r"\\?\hid#vid_0b05&pid_1ad0&mi_02#x"), None);
        assert_eq!(path_collection("/dev/hidraw3"), None);
    }
}

/// For the drivers' tests: a device whose cable is pulled.
#[cfg(test)]
pub(crate) mod pulled {
    use super::*;
    use candela_core::{Device, FanSet, Resend, Rgb};
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicBool, Ordering};

    thread_local! {
        static TOLD: RefCell<Vec<Option<String>>> = const { RefCell::new(Vec::new()) };
    }

    /// What the service was told of this thread's handles since the last look
    /// ([`on_dead_handle`]): the path of one closed after a write timed out, `None` for one
    /// whose device is gone.
    pub(crate) fn told() -> Vec<Option<String>> {
        on_dead_handle(|dead| {
            TOLD.with_borrow_mut(|told| {
                told.push(match dead {
                    Dead::TimedOut(path) => Some(path.to_string()),
                    Dead::Gone => None,
                });
            });
        });
        TOLD.take()
    }

    /// A device on a cable: once that is pulled, every call says that it is gone.
    pub(crate) struct Cable<I> {
        io: I,
        pulled: Arc<AtomicBool>,
    }

    /// `io` on a cable, behind the handle a driver gets, and what pulls the cable.
    pub(crate) fn cable<I: HidIo>(io: I) -> (HidHandle<Cable<I>>, Arc<AtomicBool>) {
        told();
        let pulled = Arc::new(AtomicBool::new(false));
        (HidHandle::new(Cable { io, pulled: pulled.clone() }, c"hid#1"), pulled)
    }

    impl<I> Cable<I> {
        fn there(&mut self) -> DeviceResult<&mut I> {
            if self.pulled.load(Ordering::SeqCst) { Err(DeviceError::Disconnected) } else { Ok(&mut self.io) }
        }
    }

    impl<I: HidIo> HidIo for Cable<I> {
        fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
            self.there()?.write(data)
        }
        fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
            self.there()?.read_timeout(buf, timeout_ms)
        }
        fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
            self.there()?.send_feature_report(data)
        }
        fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
            self.there()?.get_feature_report(buf)
        }
        fn get_input_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
            self.there()?.get_input_report(buf)
        }
        fn get_input_report_within(&mut self, buf: &mut [u8], timeout: Duration) -> DeviceResult<usize> {
            self.there()?.get_input_report_within(buf, timeout)
        }
        fn send_output_report(&mut self, data: &[u8]) -> DeviceResult<()> {
            self.there()?.send_output_report(data)
        }
    }

    /// How many seconds after its cable was pulled the service knows that `d` is gone,
    /// though nothing changes: each second `channel` is asked for the speed it has and the
    /// speeds are read, the still picture goes out again every five, and the keepalive if
    /// the driver wants one. `None`: not within a minute. `later`: a second passes.
    pub(crate) fn noticed<D: Device>(d: &mut D, channel: &str, pulled: &AtomicBool, mut later: impl FnMut(&mut D)) -> Option<u32> {
        let picture = vec![Rgb::BLACK; d.total_leds()];
        let mut second = |d: &mut D, n: u32| -> DeviceResult<()> {
            later(d);
            d.set_fan(channel, FanSet::Duty(50.0))?;
            d.fan_readings();
            d.sensor_readings();
            if n.is_multiple_of(5) {
                if d.resend() != Resend::NEVER {
                    d.forget_shown();
                }
                d.write_frame(&picture)?;
            }
            if d.capabilities().keepalive_ms.is_some() {
                d.keepalive()?;
            }
            Ok(())
        };
        for n in 0..3 {
            second(d, n).unwrap();
        }
        assert!(told().is_empty());
        pulled.store(true, Ordering::SeqCst);
        (1..=60).find(|&n| matches!(second(d, n), Err(DeviceError::Disconnected)) || told().contains(&None))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn the_link_is_read_from_the_end_of_a_drivers_name_only() {
        use candela_core::Link::{Cable, Receiver};
        assert_eq!(link_in_name("Aerox 3 (wired)"), Some(Cable));
        assert_eq!(link_in_name("Razer Kraken V4 (wireless)"), Some(Receiver));
        assert_eq!(link_in_name("G502 X Plus (Receiver)"), Some(Receiver));
        // A name with "Wireless" in it says nothing about the cable it hangs on now.
        assert_eq!(link_in_name("Aerox 3 Wireless"), None);
        assert_eq!(link_in_name("ASUS Aura (USB)"), None);
        assert_eq!(link_in_name("Wireless (2.4 GHz) Mouse"), None);
    }

    #[test]
    fn classify_recognises_unplug_and_timeouts() {
        let gone = if cfg!(windows) {
            "hidapi error: (os error 1167)"
        } else {
            "No such device (os error 19)"
        };
        assert!(matches!(
            classify(DeviceError::Io(gone.into())),
            DeviceError::Disconnected
        ));
        assert!(matches!(
            classify(DeviceError::Io("hid_read: device disconnected".into())),
            DeviceError::Disconnected
        ));
        let timed_out = if cfg!(windows) {
            "write failed (os error 121)"
        } else {
            "Connection timed out (os error 110)"
        };
        assert!(matches!(
            classify(DeviceError::Io(timed_out.into())),
            DeviceError::Timeout
        ));
        assert!(matches!(
            classify(DeviceError::Io("Broken pipe (os error 32)".into())),
            DeviceError::Io(_)
        ));
        assert!(matches!(classify(DeviceError::Timeout), DeviceError::Timeout));
        assert_eq!(os_error_code("x (os error 110)"), Some(110));
        assert_eq!(os_error_code("no code"), None);
    }

    #[test]
    fn windows_codes_of_a_removed_device_mean_unplugged_and_general_ones_do_not() {
        let on_windows = |code: i32| {
            let e = DeviceError::Io(format!("hidapi error: x (os error {code})"));
            matches!(classify_on(e, true), DeviceError::Disconnected)
        };
        for code in [55, 433, 1167, 1617] {
            assert!(on_windows(code), "{code}");
        }
        // Not found, access denied, bad command, not functioning, aborted: also
        // what a device that is still there can give.
        for code in [2, 5, 22, 31, 995] {
            assert!(!on_windows(code), "{code}");
        }
    }

    /// A handle whose writes give `answer`; counts its writes and drops.
    struct Handle {
        answer: fn() -> DeviceResult<usize>,
        log: Arc<Mutex<(usize, usize)>>,
    }

    impl Drop for Handle {
        fn drop(&mut self) {
            self.log.lock().unwrap().1 += 1;
        }
    }

    impl HidIo for Handle {
        fn write(&mut self, _data: &[u8]) -> DeviceResult<usize> {
            self.log.lock().unwrap().0 += 1;
            (self.answer)()
        }
        fn read_timeout(&mut self, _buf: &mut [u8], _timeout_ms: i32) -> DeviceResult<usize> {
            Err(DeviceError::Timeout)
        }
        fn send_feature_report(&mut self, _data: &[u8]) -> DeviceResult<()> {
            Ok(())
        }
        fn get_feature_report(&mut self, _buf: &mut [u8]) -> DeviceResult<usize> {
            Ok(1)
        }
    }

    fn handle(answer: fn() -> DeviceResult<usize>, windows: bool) -> (HidHandle<Handle>, Arc<Mutex<(usize, usize)>>) {
        let log = Arc::new(Mutex::new((0, 0)));
        let mut h = HidHandle::new(Handle { answer, log: log.clone() }, c"hid#1");
        h.close_on_timeout = windows;
        pulled::told();
        (h, log)
    }

    #[test]
    fn a_write_that_times_out_on_windows_closes_the_handle_for_good() {
        let (mut h, log) = handle(|| Err(DeviceError::Timeout), true);
        // A read that finds nothing leaves it open.
        assert!(matches!(h.read_timeout(&mut [0; 8], 1), Err(DeviceError::Timeout)));
        assert_eq!(*log.lock().unwrap(), (0, 0));
        assert!(pulled::told().is_empty());
        // The write that timed out is cancelled at once, by closing.
        assert!(matches!(h.write(&[0, 1]), Err(DeviceError::Timeout)));
        assert_eq!(*log.lock().unwrap(), (1, 1));
        assert_eq!(pulled::told(), [Some("hid#1".to_string())]);
        // Nothing reaches the device any more; the service, told at each call, opens it
        // afresh.
        assert!(matches!(h.write(&[0, 2]), Err(DeviceError::Disconnected)));
        assert!(matches!(h.read_timeout(&mut [0; 8], 1), Err(DeviceError::Disconnected)));
        assert!(matches!(h.send_feature_report(&[0, 1]), Err(DeviceError::Disconnected)));
        assert!(matches!(h.get_feature_report(&mut [0; 8]), Err(DeviceError::Disconnected)));
        assert!(matches!(h.get_input_report(&mut [0; 8]), Err(DeviceError::Disconnected)));
        assert!(matches!(h.get_input_report_within(&mut [0; 8], Duration::ZERO), Err(DeviceError::Disconnected)));
        assert!(matches!(h.send_output_report(&[0, 1]), Err(DeviceError::Disconnected)));
        assert_eq!(*log.lock().unwrap(), (1, 1));
        assert_eq!(pulled::told(), [None, None, None, None, None, None, None]);
    }

    #[test]
    fn a_handle_stays_open_after_other_errors_and_on_linux() {
        let (mut h, log) = handle(|| Err(DeviceError::Io("x (os error 31)".into())), true);
        assert!(matches!(h.write(&[0]), Err(DeviceError::Io(_))));
        assert!(matches!(h.write(&[0]), Err(DeviceError::Io(_))));
        assert_eq!(*log.lock().unwrap(), (2, 0));
        let (mut h, log) = handle(|| Err(DeviceError::Timeout), false);
        assert!(matches!(h.write(&[0]), Err(DeviceError::Timeout)));
        assert!(matches!(h.write(&[0]), Err(DeviceError::Timeout)));
        assert_eq!(*log.lock().unwrap(), (2, 0));
        assert!(pulled::told().is_empty());
    }

    #[test]
    fn the_service_is_told_of_a_device_that_is_gone_at_every_call() {
        let (mut h, cut) = pulled::cable(MockIo::new());
        h.write(&[0]).unwrap();
        assert!(matches!(h.read_timeout(&mut [0; 8], 1), Err(DeviceError::Timeout)));
        assert!(pulled::told().is_empty());
        cut.store(true, std::sync::atomic::Ordering::SeqCst);
        let answers = [
            h.write(&[0]).err(),
            h.read_timeout(&mut [0; 8], 1).err(),
            h.send_feature_report(&[0]).err(),
            h.get_feature_report(&mut [0; 8]).err(),
            h.get_input_report(&mut [0; 8]).err(),
            h.get_input_report_within(&mut [0; 8], Duration::ZERO).err(),
            h.send_output_report(&[0]).err(),
        ];
        assert!(answers.iter().all(|e| matches!(e, Some(DeviceError::Disconnected))), "{answers:?}");
        assert_eq!(pulled::told(), vec![None; answers.len()]);
    }

    #[test]
    fn a_write_windows_refuses_says_that_another_program_may_hold_the_device() {
        let io = |code: i32| DeviceError::Io(format!("hidapi error: x (os error {code})"));
        assert!(refused(io(5), true).to_string().contains("no write access"));
        assert!(!refused(io(31), true).to_string().contains("no write access"));
        assert!(!refused(io(5), false).to_string().contains("no write access"));
    }

    #[test]
    fn feature_reports_are_as_long_as_the_interfaces_longest() {
        assert_eq!(fit(&[1, 2], 4), [1, 2, 0, 0]);
        assert_eq!(fit(&[1, 2, 3], 2), [1, 2]);
    }

    #[test]
    fn usb_location_from_sysfs_paths() {
        let p = Path::new(
            "/sys/devices/pci0000:00/0000:00:1e.0/0000:02:1b.0/usb2/2-1/2-1:1.0/0003:1B1C:0C10.0002",
        );
        assert_eq!(
            usb_location_from_sysfs(p),
            Some(("0000:02:1b.0-1".to_string(), ":1.0".to_string()))
        );
        let hub = Path::new(
            "/sys/devices/pci0000:00/0000:00:14.0/usb1/1-4/1-4.2/1-4.2:1.1/0003:1B1C:0C1E.0005",
        );
        assert_eq!(
            usb_location_from_sysfs(hub),
            Some(("0000:00:14.0-4.2".to_string(), ":1.1".to_string()))
        );
        // Bluetooth / I2C HID devices have no USB interface parent.
        let bt = Path::new("/sys/devices/platform/AMDI0010:01/i2c-1/i2c-ELAN0001:00/0018:04F3:3195.0003");
        assert_eq!(usb_location_from_sysfs(bt), None);
    }

    #[test]
    fn a_devices_hub_is_its_port_chain_without_the_last_port() {
        // An LCD module two hubs deep (`3-6.4.1`), a device on a hub, a root port.
        assert_eq!(hub_of_port("0000:00:14.0-6.4.1"), "usb-0000:00:14.0-6.4");
        assert_eq!(hub_of_port("0000:00:14.0-4.2"), "usb-0000:00:14.0-4");
        assert_eq!(hub_of_port("0000:02:1b.0-1"), "usb-0000:02:1b.0");
        // Two ends of one Y cable on one hub; another header's port elsewhere.
        assert_eq!(hub_of_port("0000:00:14.0-6.4.1"), hub_of_port("0000:00:14.0-6.4.2"));
        assert_ne!(hub_of_port("0000:00:14.0-6.4.1"), hub_of_port("0000:00:14.0-7.1"));
    }

    #[test]
    fn physical_keys_tell_twins_apart_by_their_usb_device() {
        fn key(serial: Option<&str>, usb: Option<&str>, path: &str) -> String {
            physical_key_of(0x0cf2, 0xa102, serial, usb, path)
        }
        // Two UNI hubs report one serial number: where they are plugged in counts.
        let serial = Some("6243168001");
        let (a, b) = (Some("usb-0000:00:14.0-4.2"), Some("usb-0000:00:14.0-4.3"));
        assert_ne!(key(serial, a, "/dev/hidraw3"), key(serial, b, "/dev/hidraw5"));
        assert_eq!(key(serial, a, "/dev/hidraw3"), "0cf2:a102:usb-0000:00:14.0-4.2");
        // The interfaces of one hub share a key.
        assert_eq!(key(serial, a, "/dev/hidraw3"), key(serial, a, "/dev/hidraw4"));
        // On Windows: the USB devices Windows lists.
        let w = r"USB\VID_0CF2&PID_A102\6&2E1C8B4&0&3";
        let wb = r"USB\VID_0CF2&PID_A102\6&2E1C8B4&0&4";
        assert_ne!(key(serial, Some(w), r"\\?\hid#a"), key(serial, Some(wb), r"\\?\hid#b"));
        // Not on USB: the serial number, else the path without its interface part.
        assert_eq!(key(Some(" 0123 "), None, "/dev/hidraw7"), "0cf2:a102:0123");
        let path = |mi: &str| format!(r"\\?\hid#vid_0cf2&pid_a102&{mi}#7&1&0&0000#{{4d1e55b2}}");
        assert_eq!(key(Some(" "), None, &path("mi_01")), r"0cf2:a102:\\?\hid#vid_0cf2&pid_a102");
        assert_eq!(key(None, None, &path("mi_01")), key(None, None, &path("mi_00&col02")));
    }

    #[test]
    fn sanitized_ids_keep_separators() {
        assert_eq!(
            sanitize_id("drv:1b1c:0c1e:usb-0000:00:14.0-4.2:1.1"),
            "drv:1b1c:0c1e:usb-0000:00:14.0-4.2:1.1"
        );
        assert_eq!(sanitize_id("a/b c#d"), "a_b_c_d");
    }
}
