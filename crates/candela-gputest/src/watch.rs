//! The crash watcher: follows the logs where driver resets show (description
//! 3.4, 7.5) and hands each GPU event it recognises to the service. It only
//! reads; when a log can't be read it says why and how the user could allow it,
//! and changes nothing itself (description 11: kernel log access settings and
//! group memberships are the user's).
//!
//! - Linux: the kernel log through `/dev/kmsg` when `kernel.dmesg_restrict`
//!   allows it, otherwise the kernel messages in the system journal
//!   (`journalctl -k -f`, readable for the `adm`, `systemd-journal` and `wheel`
//!   groups); NVML's Xid events on NVIDIA; the kernel's DRM uevents ("wedged").
//! - Windows: the System log (Display 4101, the GPU drivers' own providers,
//!   WHEA-Logger, Kernel-Power 41, EventLog 6008) and the Application log (WER
//!   1001 LiveKernelEvent), polled every two seconds by record id.

use crate::logs::{self, LogEvent};
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Where an event was read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    KernelLog,
    Journal,
    NvmlXid,
    Uevent,
    WindowsSystem,
    WindowsApplication,
}

impl Source {
    pub fn name(self) -> &'static str {
        match self {
            Source::KernelLog => "Kernel log",
            Source::Journal => "Kernel messages in the system journal",
            Source::NvmlXid => "NVIDIA driver error events",
            Source::Uevent => "Graphics device events",
            Source::WindowsSystem => "Windows System log",
            Source::WindowsApplication => "Windows Application log",
        }
    }
}

/// One GPU event the watcher read.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Found {
    /// When it happened (or was read, when the log doesn't say), Unix ms.
    pub at_ms: u64,
    pub event: LogEvent,
    pub source: Source,
    /// The log line or event, as read.
    pub raw: String,
}

/// Whether a source is being read.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SourceState {
    pub source: Source,
    pub name: &'static str,
    pub reading: bool,
    /// Why not, in plain words.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// What the user could do to allow it (Candela does none of it).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub how_to_allow: Option<String>,
}

impl SourceState {
    fn reading(source: Source) -> Self {
        Self { source, name: source.name(), reading: true, problem: None, how_to_allow: None }
    }
    fn blocked(source: Source, problem: impl Into<String>, how: Option<&str>) -> Self {
        Self { source, name: source.name(), reading: false, problem: Some(problem.into()), how_to_allow: how.map(str::to_string) }
    }
}

pub type Sink = Arc<dyn Fn(Found) + Send + Sync>;

/// The running watcher; stops its threads when dropped.
pub struct Watcher {
    stop: Arc<AtomicBool>,
    states: Arc<Mutex<Vec<SourceState>>>,
    threads: Vec<JoinHandle<()>>,
    #[cfg(target_os = "linux")]
    journal: Arc<Mutex<Option<std::process::Child>>>,
}

impl Watcher {
    /// Starts following every source this system has.
    pub fn start(sink: Sink) -> Watcher {
        let mut w = Watcher {
            stop: Arc::new(AtomicBool::new(false)),
            states: Arc::new(Mutex::new(Vec::new())),
            threads: Vec::new(),
            #[cfg(target_os = "linux")]
            journal: Arc::new(Mutex::new(None)),
        };
        #[cfg(target_os = "linux")]
        linux::start(&mut w, sink);
        #[cfg(windows)]
        windows::start(&mut w, sink);
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            let _ = sink;
        }
        w
    }

    /// The sources and whether each is read.
    pub fn states(&self) -> Vec<SourceState> {
        self.states.lock().map(|s| s.clone()).unwrap_or_default()
    }

    fn set(&self, state: SourceState) {
        set_state(&self.states, state);
    }
}

fn set_state(states: &Mutex<Vec<SourceState>>, state: SourceState) {
    if let Ok(mut s) = states.lock() {
        match s.iter_mut().find(|x| x.source == state.source) {
            Some(x) => *x = state,
            None => s.push(state),
        }
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        #[cfg(target_os = "linux")]
        if let Ok(mut c) = self.journal.lock()
            && let Some(mut child) = c.take()
        {
            let _ = child.kill();
            let _ = child.wait();
        }
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

/// Now, Unix ms.
pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Days since 1970-01-01 of a civil date.
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (i64::from(m) + 9) % 12;
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// `2026-12-17T10:11:12.1234567Z` (as Windows writes event times) to Unix ms.
pub fn parse_utc(s: &str) -> Option<u64> {
    let s = s.trim().trim_end_matches('Z');
    let (date, time) = s.split_once('T')?;
    let mut d = date.split('-');
    let y: i64 = d.next()?.parse().ok()?;
    let mo: u32 = d.next()?.parse().ok()?;
    let da: u32 = d.next()?.parse().ok()?;
    let (hms, frac) = time.split_once('.').unwrap_or((time, ""));
    let mut t = hms.split(':');
    let h: i64 = t.next()?.parse().ok()?;
    let mi: i64 = t.next()?.parse().ok()?;
    let se: i64 = t.next()?.parse().ok()?;
    if !(1..=12).contains(&mo) || !(1..=31).contains(&da) {
        return None;
    }
    let ms: i64 = format!("{:0<3}", &frac[..frac.len().min(3)]).parse().unwrap_or(0);
    let secs = days_from_civil(y, mo, da) * 86_400 + h * 3600 + mi * 60 + se;
    u64::try_from(secs * 1000 + ms).ok()
}

/// Unix ms to `2026-12-17T10:11:12.000Z`.
pub fn format_utc(ms: u64) -> String {
    let secs = (ms / 1000) as i64;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Civil from days (the inverse of the above).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z", rem / 3600, rem / 60 % 60, rem % 60, ms % 1000)
}

/// The same event read twice (the kernel log and NVML both report an Xid):
/// the same kind on the same card within a few seconds. The kernel's newer
/// Xid lines leave the address's function out and NVML gives it, so the
/// addresses are compared as devices.
pub fn same_event(a: &Found, b: &Found) -> bool {
    let same_card = match (a.event.pci(), b.event.pci()) {
        (Some(x), Some(y)) => x.same(&y),
        (None, None) => true,
        _ => false,
    };
    a.at_ms.abs_diff(b.at_ms) <= 5_000 && std::mem::discriminant(&a.event) == std::mem::discriminant(&b.event) && same_card && {
        match (&a.event, &b.event) {
            (LogEvent::NvidiaXid { xid: x, .. }, LogEvent::NvidiaXid { xid: y, .. }) => x == y,
            _ => a.raw == b.raw,
        }
    }
}

/// A journal export line (`journalctl -o json`) to its time and message.
pub fn parse_journal_json(line: &str) -> Option<(Option<u64>, String)> {
    let v: serde_json::Value = serde_json::from_str(line).ok()?;
    let msg = match v.get("MESSAGE")? {
        serde_json::Value::String(s) => s.clone(),
        // Messages that aren't valid UTF-8 come as byte arrays.
        serde_json::Value::Array(bytes) => {
            let b: Vec<u8> = bytes.iter().filter_map(|x| x.as_u64().map(|n| n as u8)).collect();
            String::from_utf8_lossy(&b).into_owned()
        }
        _ => return None,
    };
    let at = v.get("__REALTIME_TIMESTAMP").and_then(|t| t.as_str()).and_then(|t| t.parse::<u64>().ok()).map(|us| us / 1000);
    Some((at, msg))
}

/// A uevent datagram (`ACTION@devpath\0KEY=value\0…`) to its properties.
pub fn parse_uevent(buf: &[u8]) -> Vec<(String, String)> {
    buf.split(|&b| b == 0)
        .filter_map(|part| {
            let s = std::str::from_utf8(part).ok()?;
            let (k, v) = s.split_once('=')?;
            Some((k.to_string(), v.to_string()))
        })
        .collect()
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use std::io::BufRead;
    use std::process::{Command, Stdio};

    pub(super) const KMSG_HOW: &str = "Candela reads the kernel log through the system journal when it can't read it directly. To let it, add your user to the systemd-journal group (sudo usermod -aG systemd-journal $USER) and log in again. Candela changes no system setting itself.";

    pub(super) fn start(w: &mut Watcher, sink: Sink) {
        match open_kmsg() {
            Ok(fd) => {
                w.set(SourceState::reading(Source::KernelLog));
                let (stop, sink) = (w.stop.clone(), sink.clone());
                w.threads.push(std::thread::spawn(move || follow_kmsg(fd, &stop, &sink)));
            }
            Err(why) => {
                w.set(SourceState::blocked(Source::KernelLog, why, None));
                start_journal(w, sink.clone());
            }
        }
        start_nvml(w, sink.clone());
        match open_uevents() {
            Ok(fd) => {
                w.set(SourceState::reading(Source::Uevent));
                let stop = w.stop.clone();
                w.threads.push(std::thread::spawn(move || follow_uevents(fd, &stop, &sink)));
            }
            Err(why) => w.set(SourceState::blocked(Source::Uevent, why, None)),
        }
    }

    fn errno() -> i32 {
        std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
    }

    fn open_kmsg() -> Result<i32, String> {
        // SAFETY: a constant path; read-only.
        let fd = unsafe { libc::open(c"/dev/kmsg".as_ptr(), libc::O_RDONLY | libc::O_NONBLOCK | libc::O_CLOEXEC) };
        if fd < 0 {
            let e = errno();
            return Err(if e == libc::EPERM || e == libc::EACCES {
                "the kernel log is restricted to administrators on this system (kernel.dmesg_restrict)".into()
            } else {
                format!("the kernel log can't be opened (error {e})")
            });
        }
        // From now on: only what happens while Candela watches.
        // SAFETY: fd is open.
        unsafe { libc::lseek(fd, 0, libc::SEEK_END) };
        Ok(fd)
    }

    fn follow_kmsg(fd: i32, stop: &AtomicBool, sink: &Sink) {
        let mut buf = vec![0u8; 8192];
        while !stop.load(Ordering::Relaxed) {
            let mut p = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
            // SAFETY: one valid pollfd.
            if unsafe { libc::poll(&mut p, 1, 500) } <= 0 {
                continue;
            }
            // SAFETY: buf is writable for its length.
            let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
            if n <= 0 {
                // EAGAIN: nothing; EPIPE: records were overwritten, the next
                // read goes on with the oldest one left.
                if n < 0 && ![libc::EAGAIN, libc::EPIPE, libc::EINTR].contains(&errno()) {
                    std::thread::sleep(Duration::from_millis(500));
                }
                continue;
            }
            let text = String::from_utf8_lossy(&buf[..n as usize]);
            if let Some(r) = logs::parse_kmsg(&text)
                && let Some(event) = logs::classify_kmsg(&r)
            {
                sink(Found { at_ms: now_ms(), event, source: Source::KernelLog, raw: r.text.clone() });
            }
        }
        // SAFETY: our fd.
        unsafe { libc::close(fd) };
    }

    /// Whether this user is in a group that may read the whole journal.
    fn may_read_journal() -> bool {
        // SAFETY: plain queries.
        if unsafe { libc::geteuid() } == 0 {
            return true;
        }
        let mut gids = vec![0 as libc::gid_t; 256];
        // SAFETY: room for 256 ids.
        let n = unsafe { libc::getgroups(gids.len() as i32, gids.as_mut_ptr()) };
        let mut mine: Vec<u32> = gids.into_iter().take(n.max(0) as usize).collect();
        // SAFETY: plain query.
        mine.push(unsafe { libc::getegid() });
        let groups = std::fs::read_to_string("/etc/group").unwrap_or_default();
        groups.lines().any(|l| {
            let mut f = l.split(':');
            let name = f.next().unwrap_or("");
            let gid = f.nth(1).and_then(|g| g.parse::<u32>().ok());
            ["adm", "systemd-journal", "wheel"].contains(&name) && gid.is_some_and(|g| mine.contains(&g))
        })
    }

    fn start_journal(w: &mut Watcher, sink: Sink) {
        if !may_read_journal() {
            w.set(SourceState::blocked(Source::Journal, "this user may read only its own journal, not the kernel's messages", Some(KMSG_HOW)));
            return;
        }
        let child = Command::new("journalctl")
            .args(["-k", "-f", "-n", "0", "-o", "json", "--no-pager"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        let mut child = match child {
            Ok(c) => c,
            Err(e) => {
                w.set(SourceState::blocked(Source::Journal, format!("journalctl can't be started ({e})"), None));
                return;
            }
        };
        let Some(out) = child.stdout.take() else { return };
        if let Ok(mut c) = w.journal.lock() {
            *c = Some(child);
        }
        w.set(SourceState::reading(Source::Journal));
        let states = w.states.clone();
        let stop = w.stop.clone();
        w.threads.push(std::thread::spawn(move || {
            for line in std::io::BufReader::new(out).lines() {
                let Ok(line) = line else { break };
                if let Some((at, msg)) = parse_journal_json(&line)
                    && let Some(event) = logs::classify_kernel_line(&msg)
                {
                    sink(Found { at_ms: at.unwrap_or_else(now_ms), event, source: Source::Journal, raw: msg });
                }
            }
            if !stop.load(Ordering::Relaxed) {
                set_state(&states, SourceState::blocked(Source::Journal, "journalctl stopped", None));
            }
        }));
    }

    /// The kernel messages of the previous boot that the watcher recognises
    /// (after a freeze or a reboot during a test, description 7.3). Needs the
    /// journal to be kept on disk and readable.
    pub fn previous_boot() -> Result<Vec<Found>, String> {
        if !may_read_journal() {
            return Err("this user may not read the kernel's messages in the journal".into());
        }
        let out = Command::new("journalctl")
            .args(["-k", "-b", "-1", "-o", "json", "--no-pager"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .map_err(|e| format!("journalctl can't be started ({e})"))?;
        if !out.status.success() {
            return Err("the journal has no previous boot (it may not be kept on disk)".into());
        }
        Ok(String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|l| {
                let (at, msg) = parse_journal_json(l)?;
                let event = logs::classify_kernel_line(&msg)?;
                Some(Found { at_ms: at.unwrap_or(0), event, source: Source::Journal, raw: msg })
            })
            .collect())
    }

    fn start_nvml(w: &mut Watcher, sink: Sink) {
        // Only on machines with NVIDIA's driver: elsewhere there's nothing to say.
        let Ok(nvml) = nvml_wrapper::Nvml::init() else { return };
        let count = nvml.device_count().unwrap_or(0);
        if count == 0 {
            return;
        }
        let stop = w.stop.clone();
        let states = w.states.clone();
        set_state(&states, SourceState::reading(Source::NvmlXid));
        w.threads.push(std::thread::spawn(move || {
            use nvml_wrapper::bitmasks::event::EventTypes;
            use nvml_wrapper::enums::event::XidError;
            let Ok(mut set) = nvml.create_event_set() else {
                set_state(&states, SourceState::blocked(Source::NvmlXid, "the NVIDIA driver didn't give an event set", None));
                return;
            };
            let mut registered = 0;
            for i in 0..count {
                let Ok(dev) = nvml.device_by_index(i) else { continue };
                let supported = dev.supported_event_types().map(|t| t.contains(EventTypes::CRITICAL_XID_ERROR)).unwrap_or(false);
                if !supported {
                    continue;
                }
                match dev.register_events(EventTypes::CRITICAL_XID_ERROR, set) {
                    Ok(s) => {
                        set = s;
                        registered += 1;
                    }
                    Err(e) => {
                        // A failed registration leaves the set unusable: what
                        // was registered is lost too (open question 2).
                        set_state(&states, SourceState::blocked(Source::NvmlXid, format!("the NVIDIA driver refused its error events ({})", e.error), None));
                        return;
                    }
                }
            }
            if registered == 0 {
                set_state(&states, SourceState::blocked(Source::NvmlXid, "no card reports its error events", None));
                return;
            }
            while !stop.load(Ordering::Relaxed) {
                match set.wait(500) {
                    Ok(ev) => {
                        let xid = match ev.event_data {
                            Some(XidError::Value(v)) => v as u32,
                            _ => continue,
                        };
                        let pci = ev.device.pci_info().ok().and_then(|p| logs::PciAddr::parse(&p.bus_id));
                        let raw = format!("NVML Xid {xid} on {}", pci.map(|p| p.to_string()).unwrap_or_else(|| "a card".into()));
                        sink(Found { at_ms: now_ms(), event: LogEvent::NvidiaXid { pci, xid, pid: None, process: None }, source: Source::NvmlXid, raw });
                    }
                    Err(nvml_wrapper::error::NvmlError::Timeout) => {}
                    Err(e) => {
                        // GpuLost and the like: keep listening, more slowly.
                        tracing::debug!("NVML event wait: {e}");
                        std::thread::sleep(Duration::from_millis(500));
                    }
                }
            }
        }));
    }

    fn open_uevents() -> Result<i32, String> {
        // SAFETY: plain socket calls with valid arguments.
        unsafe {
            let fd = libc::socket(libc::AF_NETLINK, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, libc::NETLINK_KOBJECT_UEVENT);
            if fd < 0 {
                return Err(format!("device events can't be read (error {})", errno()));
            }
            let mut addr: libc::sockaddr_nl = std::mem::zeroed();
            addr.nl_family = libc::AF_NETLINK as u16;
            // The kernel's own events (group 1).
            addr.nl_groups = 1;
            if libc::bind(fd, (&raw const addr).cast(), std::mem::size_of::<libc::sockaddr_nl>() as u32) < 0 {
                let e = errno();
                libc::close(fd);
                return Err(format!("device events can't be read (error {e})"));
            }
            let tv = libc::timeval { tv_sec: 0, tv_usec: 500_000 };
            libc::setsockopt(fd, libc::SOL_SOCKET, libc::SO_RCVTIMEO, (&raw const tv).cast(), std::mem::size_of::<libc::timeval>() as u32);
            Ok(fd)
        }
    }

    fn follow_uevents(fd: i32, stop: &AtomicBool, sink: &Sink) {
        let mut buf = vec![0u8; 16384];
        while !stop.load(Ordering::Relaxed) {
            // SAFETY: buf is writable for its length.
            let n = unsafe { libc::recv(fd, buf.as_mut_ptr().cast(), buf.len(), 0) };
            if n <= 0 {
                continue;
            }
            let props = parse_uevent(&buf[..n as usize]);
            if let Some(event) = logs::classify_uevent(&props) {
                let raw = props.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(" ");
                sink(Found { at_ms: now_ms(), event, source: Source::Uevent, raw });
            }
        }
        // SAFETY: our fd.
        unsafe { libc::close(fd) };
    }
}

#[cfg(target_os = "linux")]
pub use linux::previous_boot;

/// Events since a moment (Windows: the System and Application logs).
#[cfg(windows)]
pub use windows::since;

#[cfg(windows)]
mod windows {
    use super::*;
    use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_INSUFFICIENT_BUFFER, GetLastError};
    use windows_sys::Win32::System::EventLog::{
        EVT_HANDLE, EvtClose, EvtNext, EvtQuery, EvtQueryChannelPath, EvtQueryForwardDirection, EvtQueryReverseDirection, EvtRender, EvtRenderEventXml,
    };

    const HOW: &str = "Add your account to the Event Log Readers group (Computer Management, Local Users and Groups), then sign out and in again. Candela changes no system setting itself.";

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Runs a query; each event's XML. Err(true) when access was refused.
    fn query(channel: &str, xpath: &str, newest_first: bool, at_most: usize) -> Result<Vec<String>, (bool, String)> {
        let (c, q) = (wide(channel), wide(xpath));
        let dir = if newest_first { EvtQueryReverseDirection } else { EvtQueryForwardDirection };
        // SAFETY: valid NUL-terminated strings; the handle is closed below.
        let h = unsafe { EvtQuery(0, c.as_ptr(), q.as_ptr(), EvtQueryChannelPath | dir) };
        if h == 0 {
            // SAFETY: plain query.
            let e = unsafe { GetLastError() };
            return Err((e == ERROR_ACCESS_DENIED, format!("the {channel} log can't be read (error {e})")));
        }
        let mut out = Vec::new();
        while out.len() < at_most {
            let mut events = [0 as EVT_HANDLE; 16];
            let mut got = 0u32;
            // SAFETY: room for 16 handles.
            if unsafe { EvtNext(h, events.len() as u32, events.as_mut_ptr(), 1000, 0, &mut got) } == 0 {
                break;
            }
            for &ev in &events[..got as usize] {
                if out.len() < at_most
                    && let Some(xml) = render(ev)
                {
                    out.push(xml);
                }
                // SAFETY: a handle EvtNext gave (every one is closed).
                unsafe { EvtClose(ev) };
            }
            if got == 0 {
                break;
            }
        }
        // SAFETY: our query handle.
        unsafe { EvtClose(h) };
        Ok(out)
    }

    fn render(ev: EVT_HANDLE) -> Option<String> {
        let (mut used, mut props) = (0u32, 0u32);
        // SAFETY: a size query with no buffer.
        let ok = unsafe { EvtRender(0, ev, EvtRenderEventXml, 0, std::ptr::null_mut(), &mut used, &mut props) };
        // SAFETY: plain query.
        if ok == 0 && unsafe { GetLastError() } != ERROR_INSUFFICIENT_BUFFER {
            return None;
        }
        let mut buf = vec![0u16; (used as usize).div_ceil(2) + 1];
        // SAFETY: the buffer holds `used` bytes.
        if unsafe { EvtRender(0, ev, EvtRenderEventXml, (buf.len() * 2) as u32, buf.as_mut_ptr().cast(), &mut used, &mut props) } == 0 {
            return None;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..end]))
    }

    fn found(xml: &str, source: Source) -> Option<(u64, Found)> {
        let e = logs::parse_win_event(xml)?;
        let event = logs::classify_win_event(&e)?;
        let raw = format!("{} {} {}", e.provider, e.id, e.data.join(" ")).trim().to_string();
        Some((e.record_id, Found { at_ms: parse_utc(&e.time).unwrap_or_else(now_ms), event, source, raw }))
    }

    /// The newest record id of a log (where watching starts).
    fn newest(channel: &str) -> Result<u64, (bool, String)> {
        Ok(query(channel, "*", true, 1)?.first().and_then(|x| logs::parse_win_event(x)).map(|e| e.record_id).unwrap_or(0))
    }

    pub(super) fn start(w: &mut Watcher, sink: Sink) {
        for (channel, source) in [("System", Source::WindowsSystem), ("Application", Source::WindowsApplication)] {
            let mut mark = match newest(channel) {
                Ok(m) => m,
                Err((denied, why)) => {
                    w.set(SourceState::blocked(source, why, denied.then_some(HOW)));
                    continue;
                }
            };
            w.set(SourceState::reading(source));
            let (stop, states, sink) = (w.stop.clone(), w.states.clone(), sink.clone());
            w.threads.push(std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    for _ in 0..20 {
                        if stop.load(Ordering::Relaxed) {
                            return;
                        }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    let xpath = format!("*[System[EventRecordID>{mark}]]");
                    match query(channel, &xpath, false, 500) {
                        Ok(list) => {
                            for xml in list {
                                if let Some(e) = logs::parse_win_event(&xml) {
                                    mark = mark.max(e.record_id);
                                }
                                if let Some((_, f)) = found(&xml, source) {
                                    sink(f);
                                }
                            }
                        }
                        Err((denied, why)) => set_state(&states, SourceState::blocked(source, why, denied.then_some(HOW))),
                    }
                }
            }));
        }
    }

    /// The GPU events of both logs since `from_ms` (after a crash: Kernel-Power
    /// 41 and 6008 come at the next boot, description 4.1).
    pub fn since(from_ms: u64) -> Result<Vec<Found>, String> {
        let xpath = format!("*[System[TimeCreated[@SystemTime>='{}']]]", format_utc(from_ms));
        let mut out = Vec::new();
        for (channel, source) in [("System", Source::WindowsSystem), ("Application", Source::WindowsApplication)] {
            match query(channel, &xpath, false, 5000) {
                Ok(list) => out.extend(list.iter().filter_map(|x| found(x, source)).map(|f| f.1)),
                Err((_, why)) if out.is_empty() && source == Source::WindowsSystem => return Err(why),
                Err(_) => {}
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_times_go_both_ways() {
        assert_eq!(parse_utc("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_utc("2026-12-17T10:11:12.1234567Z"), Some(1_797_502_272_123));
        assert_eq!(format_utc(1_797_502_272_123), "2026-12-17T10:11:12.123Z");
        assert_eq!(parse_utc("2024-02-29T23:59:59.5Z"), Some(1_709_251_199_500));
        assert_eq!(format_utc(1_709_251_199_500), "2024-02-29T23:59:59.500Z");
        assert_eq!(parse_utc("not a time"), None);
    }

    #[test]
    fn journal_lines_give_time_and_text() {
        let line = r#"{"__REALTIME_TIMESTAMP":"1797502272123456","MESSAGE":"NVRM: Xid (PCI:0000:01:00): 79, pid=1234, name=game, GPU has fallen off the bus.","_TRANSPORT":"kernel"}"#;
        let (at, msg) = parse_journal_json(line).unwrap();
        assert_eq!(at, Some(1_797_502_272_123));
        assert!(matches!(logs::classify_kernel_line(&msg), Some(LogEvent::NvidiaXid { xid: 79, .. })));
        let bytes = r#"{"MESSAGE":[104,105]}"#;
        assert_eq!(parse_journal_json(bytes).unwrap().1, "hi");
    }

    #[test]
    fn uevents_split_into_properties() {
        let buf = b"change@/devices/pci0000:00/0000:00:01.0/0000:01:00.0/drm/card1\0ACTION=change\0SUBSYSTEM=drm\0DEVNAME=dri/card1\0WEDGED=none\0";
        let props = parse_uevent(buf);
        assert!(props.contains(&("WEDGED".into(), "none".into())));
        assert!(matches!(logs::classify_uevent(&props), Some(LogEvent::DrmWedged { .. })));
    }

    #[test]
    fn the_same_xid_from_two_sources_is_one_event() {
        let pci = logs::PciAddr::parse("0000:01:00.0");
        let a = Found { at_ms: 1000, event: LogEvent::NvidiaXid { pci, xid: 79, pid: Some(1), process: None }, source: Source::KernelLog, raw: "a".into() };
        let b = Found { at_ms: 1800, event: LogEvent::NvidiaXid { pci, xid: 79, pid: None, process: None }, source: Source::NvmlXid, raw: "b".into() };
        assert!(same_event(&a, &b));
        let c = Found { event: LogEvent::NvidiaXid { pci, xid: 13, pid: None, process: None }, ..b.clone() };
        assert!(!same_event(&a, &c));
        let d = Found { at_ms: 9000, ..b.clone() };
        assert!(!same_event(&a, &d));
        // The kernel's line without the function, NVML's with it: one event.
        let k = Found { event: LogEvent::NvidiaXid { pci: logs::PciAddr::parse("0000:01:00"), xid: 79, pid: Some(1), process: None }, ..a.clone() };
        assert!(same_event(&k, &b));
        let other = Found { event: LogEvent::NvidiaXid { pci: logs::PciAddr::parse("0000:21:00"), xid: 79, pid: None, process: None }, ..b };
        assert!(!same_event(&k, &other));
    }
}
