//! Device capture, the "Device capture" module: records what a maker's app
//! sends to a device while the user changes its settings one labelled step at a time, lists which bytes each step changed, and
//! exports the result for a developer (`candela_capture` does the work).
//!
//! - The module is active only while installed on the Modules page ([`enabled`]);
//!   otherwise every route but the status refuses, and a running capture stops.
//! - Captures may hold private data, so every route answers this PC only.
//! - Listing devices opens none (enumeration only). A capture runs Windows' own
//!   USB tracing (Windows) or opens usbmon's capture devices (Linux) while it runs,
//!   and nothing runs between captures. With `--no-hid` this run looks at no USB
//!   device at all.
//! - Captures are kept in `<config dir>/captures/<id>.candela-capture.json`.
//! - What Candela drives on the devices captured can be handed back first
//!   (`crate::handback`), so only the maker's app drives them. When the capture
//!   ends, however it ends (stopped, an hour passed, the capture device went away,
//!   the module was removed, or it didn't start), Candela takes back what was
//!   handed back for it, by the capture or on the capture page before, unless the
//!   user unticked "Take it back after the capture" ([`HandedFor`]); never what
//!   the user handed back themselves. A Stop that comes just after the capture
//!   ended by itself answers for it. The saved capture notes what Candela drove or
//!   had handed back while it ran ([`Watch`]).
//! - One capture starts at a time; the running capture's state stays readable
//!   while a start hands devices back.
//!
//! Routes (see "Device capture" in docs/develop/api/device-capture.md):
//! `GET /api/capture/status`, `GET /api/capture/devices`,
//! `POST /api/capture/start|step|stop|take_back_after`,
//! `POST /api/capture/hand_back|take_back`,
//! `GET /api/capture/sessions`, `GET|DELETE /api/capture/sessions/{id}`,
//! `GET /api/capture/sessions/{id}/export`, `POST /api/capture/import`.

use crate::config::Config;
use crate::handback::{self, By, Member, Refusal, Unit};
use crate::state::{AppState, lock};
use crate::web::handback::{optional_body, refused};
use crate::web::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc};
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use candela_capture::backend::{Backend, LiveCapture, Unavailable};
use candela_capture::devices::UsbDevice;
use candela_capture::format::{self, Capture, CaptureDevice, Dropped};
use candela_capture::session::{Limits, Live, Meta, Session};
use candela_capture::{diff, export, hid, import, time, usb};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use std::io::Read;
use std::path::{Path as FsPath, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

/// The module's id on the Modules page.
pub const MODULE_ID: &str = "capture";
/// A capture stops itself after this long.
pub const MAX_DURATION: Duration = Duration::from_secs(3600);
/// Largest capture file read.
pub const MAX_FILE: u64 = 128 << 20;
/// Largest file imported (the import route's body limit).
pub const MAX_IMPORT: usize = 128 << 20;
/// Most devices in one capture.
const MAX_TARGETS: usize = 16;
/// Most packets one session view lists.
const MAX_PAGE: usize = 5000;
/// How often a running capture looks at what Candela does on its devices.
const WATCH_EVERY: Duration = Duration::from_secs(1);

/// Whether the Device capture module is on: installed on the Modules page. The one
/// switch every route and the capture itself follow.
pub fn enabled(cfg: &Config) -> bool {
    crate::modules::installed(cfg, MODULE_ID)
}

/// The folder captures are kept in.
pub fn dir(state: &AppState) -> PathBuf {
    state
        .config_path
        .parent()
        .unwrap_or(FsPath::new("."))
        .join("captures")
}

fn tool() -> String {
    format!("Candela {}", env!("CARGO_PKG_VERSION"))
}

/// A capture's file.
fn file_of(dir: &FsPath, id: &str) -> Option<PathBuf> {
    time::valid_id(id).then(|| dir.join(format!("{id}{}", format::EXTENSION)))
}

/// What was handed back for a capture, and what happens to it when the capture
/// ends.
#[derive(Debug, Default)]
struct ForCapture {
    /// The hand-backs it takes back (`handback::Unit::tickets`): its own, and those
    /// made on the capture page for it.
    tickets: BTreeSet<u64>,
    /// "Take it back after the capture".
    take_back: bool,
    /// A take-back runs now.
    taking: bool,
    /// A take-back runs soon (on a thread of its own).
    pending: bool,
    /// What was taken back, and the notes, once it was.
    taken: Option<(Vec<Member>, Vec<String>)>,
}

/// [`ForCapture`], shared by the capture, its thread and the routes.
#[derive(Debug, Default)]
struct HandedFor {
    state: Mutex<ForCapture>,
    done: Condvar,
}

impl HandedFor {
    fn new(tickets: BTreeSet<u64>, take_back: bool) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(ForCapture {
                tickets,
                take_back,
                ..ForCapture::default()
            }),
            done: Condvar::new(),
        })
    }

    fn take_back_after(&self) -> bool {
        lock(&self.state).take_back
    }

    fn set_take_back_after(&self, on: bool) {
        lock(&self.state).take_back = on;
    }

    /// Hand-backs made for it later (on the capture page while it runs).
    fn add(&self, tickets: impl IntoIterator<Item = u64>) {
        lock(&self.state).tickets.extend(tickets);
    }

    /// The units it takes back: handed back by a capture (no one the user handed
    /// back too) and made of its hand-backs.
    fn units(&self, s: &AppState) -> Vec<Unit> {
        let tickets = lock(&self.state).tickets.clone();
        s.hand_back
            .units()
            .into_iter()
            .filter(|u| u.by == By::Capture && !u.tickets.is_disjoint(&tickets))
            .collect()
    }

    /// A take-back runs, or is about to.
    fn taking_back(&self) -> bool {
        let f = lock(&self.state);
        f.taken.is_none() && (f.taking || f.pending)
    }

    /// What was taken back, once it was.
    fn taken(&self) -> Option<(Vec<Member>, Vec<String>)> {
        lock(&self.state).taken.clone()
    }

    /// Takes back what was handed back for the capture, once: a second call waits
    /// for the first and answers the same.
    fn take_back(&self, s: &AppState) -> (Vec<Member>, Vec<String>) {
        let tickets = {
            let mut f = lock(&self.state);
            while f.taking {
                f = self.done.wait(f).unwrap_or_else(|e| e.into_inner());
            }
            if let Some(t) = &f.taken {
                return t.clone();
            }
            f.taking = true;
            f.tickets.clone()
        };
        let out = handback::take_back_where(s, |u| {
            u.by == By::Capture && !u.tickets.is_disjoint(&tickets)
        });
        let mut f = lock(&self.state);
        f.taking = false;
        f.taken = Some(out.clone());
        self.done.notify_all();
        out
    }
}

/// Takes back what was handed back for a capture that ended by itself, on a
/// thread of its own (it runs a rescan).
fn take_back_later(state: Weak<AppState>, handed: Arc<HandedFor>) {
    lock(&handed.state).pending = true;
    let later = Arc::clone(&handed);
    let spawned = std::thread::Builder::new()
        .name("capture-take-back".into())
        .spawn(move || {
            if let Some(s) = state.upgrade() {
                let (taken, _) = later.take_back(&s);
                if !taken.is_empty() {
                    tracing::info!(
                        "device capture ended: what was handed back for it is taken back"
                    );
                }
            }
            lock(&later.state).pending = false;
        });
    if let Err(e) = spawned {
        lock(&handed.state).pending = false;
        tracing::warn!("device capture: can't take back what was handed back for it: {e}");
    }
}

/// A running capture.
struct Current {
    id: String,
    session: Arc<Mutex<Option<Session>>>,
    stop: Arc<AtomicBool>,
    thread: JoinHandle<Result<Summary, String>>,
    /// The devices' names, and their ids in `GET /api/capture/devices`.
    devices: Vec<String>,
    targets: Vec<String>,
    /// What was handed back for it.
    handed: Arc<HandedFor>,
    /// The service, to take back on a thread of its own when the module is removed.
    service: Weak<AppState>,
}

/// How the last capture ended, for the status, and for a Stop that comes after
/// it ended by itself.
#[derive(Debug)]
struct Ended {
    id: String,
    result: Result<Summary, String>,
    /// It ended by itself: an hour passed, the capture device went away.
    by_itself: bool,
    handed: Arc<HandedFor>,
    /// A Stop answered for it (or stopped it).
    answered: bool,
}

impl Ended {
    fn view(&self) -> Value {
        let taken = self.handed.taken();
        json!({
            "id": self.id,
            "error": self.result.as_ref().err(),
            "by_itself": self.by_itself,
            // What Candela took back when it ended, and the notes (`null`: nothing
            // was taken back, or not yet).
            "taken_back": taken.as_ref().map(|(members, _)| members),
            "notes": taken.as_ref().map(|(_, notes)| notes),
            "taking_back": self.handed.taking_back(),
        })
    }
}

/// A capture that was stopped: its id, how its saving went, what was handed back
/// for it, and the service.
struct Finished {
    id: String,
    result: Result<Summary, String>,
    handed: Arc<HandedFor>,
    service: Weak<AppState>,
}

/// Captures: the backend, the running capture, and a cache of the saved ones'
/// summaries.
pub struct CaptureService {
    backend: Mutex<Arc<dyn Backend>>,
    /// Held while a capture starts (never with `current`, which is held briefly).
    starting: Mutex<()>,
    current: Mutex<Option<Current>>,
    last: Mutex<Option<Ended>>,
    summaries: Mutex<HashMap<PathBuf, (SystemTime, u64, Summary)>>,
}

impl CaptureService {
    /// The platform's backend, or none when this run mustn't look at USB devices.
    pub fn new(no_hid: bool) -> Self {
        let backend: Arc<dyn Backend> = if no_hid {
            Arc::new(Unavailable {
                reason: "this run of Candela doesn't look at USB devices (--no-hid)".into(),
            })
        } else {
            candela_capture::backend::system()
        };
        Self {
            backend: Mutex::new(backend),
            starting: Mutex::new(()),
            current: Mutex::new(None),
            last: Mutex::new(None),
            summaries: Mutex::new(HashMap::new()),
        }
    }

    pub fn backend(&self) -> Arc<dyn Backend> {
        Arc::clone(&lock(&self.backend))
    }

    /// Uses another backend (tests).
    #[cfg(test)]
    pub fn set_backend(&self, backend: Arc<dyn Backend>) {
        *lock(&self.backend) = backend;
    }

    /// The running capture's state, if one runs: also what was handed back for it
    /// now, and whether that is taken back when it ends.
    fn live(&self, state: &AppState) -> Option<Value> {
        let current = lock(&self.current);
        let c = current.as_ref()?;
        let live: Live = lock(&c.session).as_ref()?.live(time::now_us());
        let handed: Vec<Member> = c
            .handed
            .units(state)
            .into_iter()
            .flat_map(|u| u.members)
            .collect();
        Some(json!({
            "id": c.id,
            "devices": c.devices,
            "running": !c.thread.is_finished(),
            "live": live,
            "handed_back": handed,
            "take_back": c.handed.take_back_after(),
        }))
    }

    /// Joins the thread of a capture that ended by itself and keeps it as the last
    /// one.
    fn collect(&self, c: Current) {
        let result = c
            .thread
            .join()
            .unwrap_or_else(|_| Err("the capture thread failed".into()));
        *lock(&self.last) = Some(Ended {
            id: c.id,
            result,
            by_itself: true,
            handed: c.handed,
            answered: false,
        });
    }

    /// Collects a capture that ended by itself (an hour passed, the capture device
    /// went away), so the status names it as the last one. One that gave its session
    /// up is being saved: that is waited for (it is quick; taking back what was
    /// handed back for it runs on a thread of its own), so the status never shows a
    /// capture neither running nor last.
    fn reap(&self) {
        let ended = {
            let mut current = lock(&self.current);
            if current
                .as_ref()
                .is_some_and(|c| c.thread.is_finished() || lock(&c.session).is_none())
            {
                current.take()
            } else {
                None
            }
        };
        if let Some(c) = ended {
            self.collect(c);
        }
    }

    /// Ends the running capture (if any) and waits until it is saved. What was
    /// handed back for it is the caller's to take back.
    fn finish(&self) -> Option<Finished> {
        let c = lock(&self.current).take()?;
        c.stop.store(true, Ordering::SeqCst);
        let result = c
            .thread
            .join()
            .unwrap_or_else(|_| Err("the capture thread failed".into()));
        *lock(&self.last) = Some(Ended {
            id: c.id.clone(),
            result: result.clone(),
            by_itself: false,
            handed: Arc::clone(&c.handed),
            answered: true,
        });
        Some(Finished {
            id: c.id,
            result,
            handed: c.handed,
            service: c.service,
        })
    }

    /// The last capture, if it ended by itself and no Stop answered for it yet:
    /// now one does.
    fn unanswered(&self) -> Option<(String, Result<Summary, String>, Arc<HandedFor>)> {
        self.reap();
        let mut last = lock(&self.last);
        let e = last.as_mut().filter(|e| !e.answered)?;
        e.answered = true;
        Some((e.id.clone(), e.result.clone(), Arc::clone(&e.handed)))
    }
}

/// Stops a running capture when the module is no longer installed, and takes back
/// what was handed back for it (unless the user said otherwise), on a thread of
/// its own. The Modules page should call it after removing the module; the routes
/// call it too.
pub fn sync(state: &AppState) {
    if !enabled(&lock(&state.config)) && lock(&state.capture.current).is_some() {
        tracing::info!("device capture: the module was removed; stopping the capture");
        if let Some(f) = state.capture.finish()
            && f.handed.take_back_after()
        {
            take_back_later(f.service, f.handed);
        }
    }
}

/// At the service's start (Windows): stops a USB trace session an earlier run left
/// behind when it was killed during a capture. Such a session keeps tracing every
/// USB device, with nobody reading it, until the PC restarts. Only this one
/// service runs captures, so a session by its names at this point is nobody's.
pub fn stop_stale_trace() {
    #[cfg(windows)]
    {
        use candela_capture::etw::{PROBE_SESSION, SESSION, trace};
        for name in trace::stop_left_behind(&[SESSION, PROBE_SESSION]) {
            tracing::info!("stopped the USB trace session {name}, which an earlier run left behind");
        }
    }
}

/// On shutdown: a running capture is stopped and saved.
pub fn shutdown(state: &AppState) {
    if let Some(f) = state.capture.finish() {
        match f.result {
            Ok(_) => tracing::info!("device capture {} saved", f.id),
            Err(e) => tracing::warn!("device capture {}: {e}", f.id),
        }
    }
}

/// What a capture list shows about one capture.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Summary {
    pub id: String,
    pub created: String,
    pub duration_us: i64,
    pub source: String,
    pub platform: String,
    pub note: String,
    pub devices: Vec<Value>,
    pub steps: usize,
    pub packets: usize,
    pub dropped: Dropped,
    pub dropped_total: u64,
    /// The file's size in bytes.
    pub size: u64,
    /// When the transfers came without their data: what happened, in words.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data_problem: Option<String>,
}

fn summary(c: &Capture, size: u64) -> Summary {
    Summary {
        id: c.id.clone(),
        created: c.created.clone(),
        duration_us: c.duration_us,
        source: c.source.clone(),
        platform: c.platform.clone(),
        note: c.note.clone(),
        devices: c
            .devices
            .iter()
            .map(|d| json!({ "name": d.name, "vendor": d.vendor, "vid": format!("{:04x}", d.vid), "pid": format!("{:04x}", d.pid) }))
            .collect(),
        steps: c.steps.len(),
        packets: c.packets.len(),
        dropped: c.dropped,
        dropped_total: c.dropped.total(),
        size,
        data_problem: c.data_problem(),
    }
}

/// Saves a capture, whole or not at all (a temporary file of its own, flushed, then
/// renamed over the file; never through a link while Candela has administrator
/// rights: `candela_games::files`); returns its size.
fn save(dir: &FsPath, c: &Capture) -> Result<u64, String> {
    let path = file_of(dir, &c.id).ok_or_else(|| format!("invalid capture id {:?}", c.id))?;
    let text = c.to_json();
    candela_games::files::write(&path, text.as_bytes()).map_err(|e| format!("saving {}: {e}", path.display()))?;
    Ok(text.len() as u64)
}

/// Saves a capture made elsewhere in Candela with the others (the traffic
/// recorder's: `candela_capture::recorder::Recorder::finish`, for the devices'
/// "record" switch); returns its id.
#[cfg_attr(not(test), allow(dead_code))]
pub fn store(state: &AppState, capture: &Capture) -> Result<String, String> {
    capture.check()?;
    save(&dir(state), capture)?;
    Ok(capture.id.clone())
}

fn read_file(path: &FsPath) -> Result<Capture, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut text = String::new();
    file.take(MAX_FILE + 1)
        .read_to_string(&mut text)
        .map_err(|e| e.to_string())?;
    if text.len() as u64 > MAX_FILE {
        return Err(format!("larger than {} MB", MAX_FILE >> 20));
    }
    Capture::from_json(&text)
}

/// Loads a saved capture.
fn load(state: &AppState, id: &str) -> Result<Capture, ApiError> {
    let path = file_of(&dir(state), id)
        .ok_or_else(|| ApiError::bad(format!("invalid capture id {id:?}")))?;
    if !path.is_file() {
        return Err(ApiError::not_found(format!("no capture {id}")));
    }
    read_file(&path).map_err(|e| ApiError::internal(format!("capture {id}: {e}")))
}

/// Every saved capture's summary, newest first (summaries are kept while their
/// files don't change).
fn list(state: &AppState) -> (Vec<Summary>, Vec<String>) {
    let folder = dir(state);
    let mut notes = Vec::new();
    let files: Vec<PathBuf> = match std::fs::read_dir(&folder) {
        Ok(entries) => entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.ends_with(format::EXTENSION))
            })
            .collect(),
        Err(_) => Vec::new(),
    };
    let mut cache = lock(&state.capture.summaries);
    cache.retain(|p, _| files.contains(p));
    let mut out = Vec::new();
    for path in files {
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        let stamp = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        if let Some((t, len, s)) = cache.get(&path)
            && *t == stamp
            && *len == meta.len()
        {
            out.push(s.clone());
            continue;
        }
        match read_file(&path) {
            Ok(c) => {
                let s = summary(&c, meta.len());
                cache.insert(path, (stamp, meta.len(), s.clone()));
                out.push(s);
            }
            Err(e) => notes.push(format!("{}: {e}", path.display())),
        }
    }
    out.sort_by(|a, b| b.id.cmp(&a.id));
    (out, notes)
}

/// An id for a new capture that no saved one has.
fn unique_id(folder: &FsPath, us: i64) -> String {
    let base = time::session_id(us);
    let mut id = base.clone();
    let mut n = 2;
    while file_of(folder, &id).is_some_and(|p| p.exists()) {
        id = format!("{base}-{n}");
        n += 1;
    }
    id
}

/// Candela's name for a device from its USB ids: `(vendor, name, driver)`.
pub fn catalogue(vid: u16, pid: u16) -> Option<(&'static str, &'static str, &'static str)> {
    candela_drivers::supported_devices()
        .into_iter()
        .find(|e| e.vid == vid && e.pid == Some(pid))
        .map(|e| (e.vendor, e.name, e.driver))
        .or_else(|| {
            candela_lcd::supported_lighting()
                .into_iter()
                .find(|e| (e.vid, e.pid) == (vid, pid))
                .map(|e| (e.vendor, e.name, e.driver))
        })
        .or_else(|| {
            candela_lcd::supported_lcds()
                .into_iter()
                .chain(candela_lcd::supported_disk_lcds())
                .find(|e| (e.vid, e.pid) == (vid, pid))
                .map(|e| (e.vendor, e.name, e.driver))
        })
}

/// Names a captured device from the catalogue, else from its USB strings.
fn name_device(d: &mut CaptureDevice) {
    if let Some((vendor, name, driver)) = catalogue(d.vid, d.pid) {
        d.name = name.into();
        d.vendor = vendor.into();
        d.driver = Some(driver.into());
    } else if d.name.is_empty() {
        d.name = d
            .product
            .clone()
            .unwrap_or_else(|| format!("{:04x}:{:04x}", d.vid, d.pid));
    }
}

/// The USB ids in a Candela device id (`driver:vid:pid:…`).
fn ids_in(id: &str) -> Option<(u16, u16)> {
    let mut parts = id.split(':').skip(1);
    let (vid, pid) = (parts.next()?, parts.next()?);
    let hex4 = |s: &str| {
        (s.len() == 4)
            .then(|| u16::from_str_radix(s, 16).ok())
            .flatten()
    };
    Some((hex4(vid)?, hex4(pid)?))
}

/// One of Candela's devices or screens on a USB device.
#[derive(Clone, Debug, Serialize)]
struct OnUsb {
    #[serde(flatten)]
    member: Member,
    /// Handed back now.
    handed_back: bool,
    /// Who handed it back.
    by: Option<By>,
    /// Turned off in the settings: Candela doesn't open it.
    off: bool,
}

/// Where a USB device sits, as Candela's devices and screens name it: for telling
/// twins of one model apart.
#[derive(Clone, Debug, Default, PartialEq)]
struct Spot {
    /// A USB screen's place there: `usb 1-4.2` (bus and ports; `usb 1:7`, bus and
    /// address, without ports).
    place: String,
    /// The physical device its HID interfaces name (`hid_util::usb_key`):
    /// `0cf2:a102:usb-0000:00:14.0-4.2` on Linux (host controller and ports),
    /// `0cf2:a102:USB\VID_0CF2&PID_A102\…` on Windows (its instance id), when known.
    usb: Option<String>,
}

impl Spot {
    /// `u`'s spot; `instance` is its Windows instance id.
    fn of(u: &UsbDevice, instance: Option<&str>) -> Self {
        let place = if u.ports.is_empty() {
            format!("usb {}:{}", u.bus, u.address)
        } else {
            format!("usb {}-{}", u.bus, u.location())
        };
        let usb = instance
            .map(str::to_string)
            .or_else(|| linux_usb(u))
            .map(|tail| format!("{:04x}:{:04x}:{tail}", u.vid, u.pid));
        Self { place, usb }
    }

    /// Whether `seat` sits here, by bus and ports (`None`: it can't be told, as
    /// the seat doesn't say where it sits or this device's own name for it isn't
    /// known).
    fn holds(&self, seat: &handback::Seat) -> Option<bool> {
        if let Some(place) = seat.place.as_deref().filter(|p| p.starts_with("usb ")) {
            return Some(place == self.place);
        }
        let key = seat.usb.as_deref()?;
        Some(self.usb.as_deref()?.eq_ignore_ascii_case(key))
    }
}

/// Linux: the physical device the HID interfaces on `u` name, after
/// `vid:pid:` (`usb-0000:00:14.0-4.2`: the host controller from its sysfs
/// directory, and its ports).
fn linux_usb(u: &UsbDevice) -> Option<String> {
    if u.ports.is_empty() {
        return None;
    }
    let dir = std::fs::canonicalize(u.sysfs.as_ref()?).ok()?;
    host_in(&dir).map(|host| format!("usb-{host}-{}", u.location()))
}

/// The host controller in a USB device's sysfs path: the part before `usbN`
/// (`/sys/devices/pci0000:00/0000:00:14.0/usb1/1-4` → `0000:00:14.0`).
fn host_in(dir: &FsPath) -> Option<String> {
    let parts: Vec<&str> = dir.iter().filter_map(|c| c.to_str()).collect();
    let usb = parts.iter().position(|c| {
        c.strip_prefix("usb")
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    })?;
    parts.get(usb.checked_sub(1)?).map(|h| h.to_string())
}

/// Windows: the instance id of each USB device, with its bus and ports
/// (enumeration only). None elsewhere.
fn instance_ids() -> Vec<(String, Vec<u8>, String)> {
    #[cfg(windows)]
    {
        use nusb::MaybeFuture;
        if let Ok(list) = nusb::list_devices().wait() {
            return list
                .map(|d| {
                    (
                        d.bus_id().to_string(),
                        d.port_chain().to_vec(),
                        d.instance_id().to_string_lossy().into_owned(),
                    )
                })
                .collect();
        }
    }
    Vec::new()
}

/// What Candela has on each of `list`'s USB devices (`all` being every one
/// listed): the devices and screens whose ids name its vendor and product (for the
/// Lian Li wireless controller's dongles, all its clusters). When a twin of the same
/// model is plugged in too (anywhere, chosen or not), those that say where they sit
/// go with the device at that bus and port; the others are on both.
fn candela_on(state: &AppState, all: &[UsbDevice], list: &[UsbDevice]) -> Vec<Vec<OnUsb>> {
    let (seats, _) = handback::seats(state);
    let units = state.hand_back.units();
    let twins = |u: &UsbDevice| {
        all.iter()
            .filter(|o| (o.vid, o.pid) == (u.vid, u.pid))
            .count()
            > 1
    };
    let instances = if list.iter().any(twins) {
        instance_ids()
    } else {
        Vec::new()
    };
    let spot = |u: &UsbDevice| {
        let instance = instances
            .iter()
            .find(|(bus, ports, _)| *bus == u.bus && *ports == u.ports)
            .map(|(_, _, id)| id.as_str());
        Spot::of(u, instance)
    };
    on_each(&seats, &units, all, list, spot)
}

/// [`candela_on`] with the seats, the units handed back and a way to find a USB
/// device's spot.
fn on_each(
    seats: &[handback::Seat],
    units: &[Unit],
    all: &[UsbDevice],
    list: &[UsbDevice],
    spot: impl Fn(&UsbDevice) -> Spot,
) -> Vec<Vec<OnUsb>> {
    let wireless: Vec<(u16, u16)> = candela_drivers::lianli_wireless::TX_IDS
        .iter()
        .chain(candela_drivers::lianli_wireless::RX_IDS.iter())
        .copied()
        .collect();
    list.iter()
        .map(|u| {
            let ids = (u.vid, u.pid);
            let twins = all.iter().filter(|o| (o.vid, o.pid) == ids).count() > 1;
            let here = twins.then(|| spot(u));
            seats
                .iter()
                .filter(|seat| {
                    let named = ids_in(&seat.member.id) == Some(ids)
                        || (wireless.contains(&ids) && seat.keys.iter().any(|k| k == "wireless"));
                    named && here.as_ref().is_none_or(|h| h.holds(seat) != Some(false))
                })
                .map(|seat| {
                    let unit = units
                        .iter()
                        .find(|x| x.has(seat.member.kind, &seat.member.id));
                    OnUsb {
                        member: seat.member.clone(),
                        handed_back: unit.is_some(),
                        by: unit.map(|x| x.by),
                        off: seat.off,
                    }
                })
                .collect()
        })
        .collect()
}

/// A USB device's name: from Candela's catalogue, else its own, else its ids.
fn usb_name(d: &UsbDevice) -> String {
    catalogue(d.vid, d.pid)
        .map(|k| k.1.to_string())
        .or_else(|| d.product.clone())
        .unwrap_or_else(|| format!("{:04x}:{:04x}", d.vid, d.pid))
}

fn device_view(d: &UsbDevice, on: &[OnUsb]) -> Value {
    let known = catalogue(d.vid, d.pid);
    let mut pages: Vec<String> = d
        .interfaces
        .iter()
        .flat_map(|i| i.collections.iter().map(|c| format!("{:04x}", c.page)))
        .collect();
    pages.sort();
    pages.dedup();
    json!({
        "id": d.id,
        "vid": format!("{:04x}", d.vid),
        "pid": format!("{:04x}", d.pid),
        "name": usb_name(d),
        "vendor": known.map(|k| k.0.to_string()).or_else(|| d.manufacturer.clone()),
        "product": d.product,
        "manufacturer": d.manufacturer,
        "known": known.is_some(),
        "driver": known.map(|k| k.2),
        "location": d.location(),
        "bus": d.bus,
        "address": d.address,
        "speed": d.speed,
        "interfaces": d.interfaces.iter().map(|i| json!({
            "number": i.number,
            "class": i.class,
            "class_name": usb::class_name(i.class),
            "subclass": i.subclass,
            "protocol": i.protocol,
            "collections": i.collections.iter().map(|c| json!({
                "page": format!("{:04x}", c.page),
                "usage": format!("{:04x}", c.usage),
                "name": hid::collection_name(c),
            })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "usage_pages": pages,
        // A keyboard or mouse: its input reports won't be captured.
        "private_input": d.private_input(),
        // That is a card reader, a bar code scanner or a security key.
        "reader": candela_capture::privacy::reader_device(&d.interfaces),
        "keyboard": candela_capture::privacy::keyboard_device(&d.interfaces),
        // What Candela has on it, and whether it drives it now (something on and
        // not handed back): the maker's app and Candela would fight over it.
        "candela": on,
        "candela_uses": on.iter().any(|m| !m.handed_back && !m.off),
        // Candela handed back what it had on it.
        "handed_back": on.iter().any(|m| m.handed_back) && on.iter().all(|m| m.handed_back || m.off),
    })
}

/// What Candela did on a capture's devices while it ran, for the capture's notes:
/// looked at as it starts, once a second, and as it ends.
struct Watch {
    service: Weak<AppState>,
    /// Every USB device listed, and the capture's.
    all: Vec<UsbDevice>,
    targets: Vec<UsbDevice>,
    /// For each target: something of Candela's on it was handed back, and Candela
    /// drove something on it (open and not handed back).
    handed: Vec<bool>,
    driven: Vec<bool>,
    last: Option<Instant>,
}

impl Watch {
    fn new(service: Weak<AppState>, all: Vec<UsbDevice>, targets: Vec<UsbDevice>) -> Self {
        let n = targets.len();
        Self {
            service,
            all,
            targets,
            handed: vec![false; n],
            driven: vec![false; n],
            last: None,
        }
    }

    fn look(&mut self) {
        self.last = Some(Instant::now());
        let Some(s) = self.service.upgrade() else {
            return;
        };
        self.saw(&candela_on(&s, &self.all, &self.targets));
    }

    /// What one look found on each target.
    fn saw(&mut self, on: &[Vec<OnUsb>]) {
        for (i, on) in on.iter().enumerate().take(self.targets.len()) {
            self.handed[i] |= on.iter().any(|m| m.handed_back);
            self.driven[i] |= on.iter().any(|m| !m.handed_back && !m.off);
        }
    }

    /// Looks again when a second has passed.
    fn now_and_then(&mut self) {
        if self.last.is_none_or(|t| t.elapsed() >= WATCH_EVERY) {
            self.look();
        }
    }

    /// The notes on Candela's part: which devices it had handed back the whole
    /// time, and which it drove for part of the capture or all of it (its own
    /// packets may be in the capture). USB names only.
    fn notes(&self) -> Vec<String> {
        let names = |pick: &dyn Fn(usize) -> bool| -> Vec<String> {
            (0..self.targets.len())
                .filter(|&i| pick(i))
                .map(|i| usb_name(&self.targets[i]))
                .collect()
        };
        let handed = names(&|i| self.handed[i] && !self.driven[i]);
        let part = names(&|i| self.handed[i] && self.driven[i]);
        let driven = names(&|i| !self.handed[i] && self.driven[i]);
        let mut notes = Vec::new();
        if !handed.is_empty() {
            notes.push(format!(
                "Handed back by Candela for this capture, so only the maker's app drove it: {}",
                handed.join(", ")
            ));
        }
        if !part.is_empty() {
            notes.push(format!(
                "Candela drove this for part of the capture, so some packets may be its own: {}",
                part.join(", ")
            ));
        }
        if !driven.is_empty() {
            notes.push(format!(
                "Candela drove this during the capture too, so some packets may be its own: {}",
                driven.join(", ")
            ));
        }
        notes
    }
}

/// The capture thread: hands events to the session until stopped (or an hour
/// passed, or the capture devices went away), then saves the capture with what
/// Candela did on its devices meanwhile.
fn run(
    mut live: LiveCapture,
    session: Arc<Mutex<Option<Session>>>,
    stop: Arc<AtomicBool>,
    folder: PathBuf,
    mut watch: Watch,
) -> Result<Summary, String> {
    let started = Instant::now();
    let mut ended: Option<&str> = None;
    while !stop.load(Ordering::SeqCst) {
        if started.elapsed() > MAX_DURATION {
            ended = Some("the capture stopped itself after an hour");
            break;
        }
        match live.events.recv_timeout(Duration::from_millis(200)) {
            Ok(batch) => {
                if let Some(s) = lock(&session).as_mut() {
                    s.push(batch);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                ended = Some("the capture ended early: the capture device stopped delivering");
                break;
            }
        }
        count_others(&live, &session);
        watch.now_and_then();
    }
    let stopped = live.stop();
    for batch in live.events.try_iter() {
        if let Some(s) = lock(&session).as_mut() {
            s.push(batch);
        }
    }
    count_others(&live, &session);
    watch.look();
    let s = lock(&session)
        .take()
        .ok_or("the capture was already finished")?;
    let mut capture = s.finish(time::now_us());
    capture.notes.extend(watch.notes());
    capture.notes.extend(stopped.notes);
    // How Windows' USB tracing went: which events came, with data or without.
    capture.etw = stopped.etw;
    if let Some(e) = ended {
        capture.notes.push(e.into());
    }
    let size = save(&folder, &capture)?;
    tracing::info!(
        "device capture {} saved: {} packets",
        capture.id,
        capture.packets.len()
    );
    Ok(summary(&capture, size))
}

/// Adds the other devices' transfers the source dropped itself (Windows' USB
/// tracing drops them before they become events) to the capture's count.
fn count_others(live: &LiveCapture, session: &Mutex<Option<Session>>) {
    let n = live.take_others();
    if n > 0
        && let Some(s) = lock(session).as_mut()
    {
        s.count_others(n);
    }
}

/// Refuses other computers, and everything while the module isn't installed.
fn gate(s: &AppState, peer: Option<Peer>) -> Result<(), ApiError> {
    from_this_pc(peer)?;
    if !enabled(&lock(&s.config)) {
        sync(s);
        return Err(ApiError::not_found(
            "the Device capture module is off (Modules page)",
        ));
    }
    Ok(())
}

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/capture/status", get(status))
        .route("/api/capture/devices", get(devices))
        .route("/api/capture/start", post(start))
        .route("/api/capture/step", post(step))
        .route("/api/capture/stop", post(stop_capture))
        .route("/api/capture/take_back_after", post(take_back_after))
        .route("/api/capture/hand_back", post(hand_back_route))
        .route("/api/capture/take_back", post(take_back_route))
        .route("/api/capture/sessions", get(sessions))
        .route(
            "/api/capture/sessions/{id}",
            get(session).delete(delete_session),
        )
        .route("/api/capture/sessions/{id}/export", get(export_session))
        .route(
            "/api/capture/import",
            post(import_file).layer(DefaultBodyLimit::max(MAX_IMPORT)),
        )
}

/// `GET /api/capture/status`: whether the module is installed, whether captures
/// can be made here (administrator rights on Windows, usbmon loaded on Linux) and
/// what's missing, the running capture's counters and what was handed back for it,
/// and how the last one ended (and what was taken back then).
async fn status(State(s): St, peer: Option<Peer>) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    let view = blocking(move || {
        sync(&st);
        st.capture.reap();
        let installed = enabled(&lock(&st.config));
        // A capture that gave its session up just after `reap` (it ended meanwhile)
        // is collected now, so it shows as the last one and not as neither.
        let running = st.capture.live(&st);
        if running.is_none() {
            st.capture.reap();
        }
        let last = lock(&st.capture.last).as_ref().map(Ended::view);
        json!({
            "installed": installed,
            "backend": st.capture.backend().status(),
            "running": running,
            "last": last,
            "folder": dir(&st).display().to_string(),
        })
    })
    .await?;
    Ok(Json(view))
}

/// `GET /api/capture/devices`: the connected USB devices (hubs left out), named
/// from Candela's catalogue where known. Opens none.
async fn devices(State(s): St, peer: Option<Peer>) -> ApiResult {
    gate(&s, peer)?;
    let st = Arc::clone(&s);
    let view = blocking(move || {
        st.capture.backend().devices().map(|list| {
            let on = candela_on(&st, &list, &list);
            list.iter()
                .zip(&on)
                .map(|(d, on)| device_view(d, on))
                .collect::<Vec<_>>()
        })
    })
    .await?;
    Ok(Json(match view {
        Ok(devices) => json!({ "devices": devices, "problem": null }),
        Err(e) => json!({ "devices": [], "problem": e }),
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StartBody {
    /// Device ids from `GET /api/capture/devices`.
    devices: Vec<String>,
    #[serde(default)]
    note: String,
    /// Hand back first what Candela drives on them (`crate::handback`).
    #[serde(default)]
    hand_back: bool,
    /// The user knows what the fans that nothing takes over do (see the plan in
    /// the 409 answer).
    #[serde(default)]
    confirm: bool,
    /// Take back what was handed back for the capture when it ends (default
    /// `true`; `POST /api/capture/take_back_after` changes it while it runs).
    #[serde(default = "yes")]
    take_back: bool,
    /// Keep what keyboards send on their maker's channel as it came, keys pressed
    /// meanwhile included; without it only its length is kept.
    #[serde(default)]
    keep_keyboard_answers: bool,
}

/// Why a capture didn't start.
enum StartError {
    Api(ApiError),
    /// Handing back first needs the user's confirmation, or failed.
    HandBack(Refusal),
}

impl From<ApiError> for StartError {
    fn from(e: ApiError) -> Self {
        Self::Api(e)
    }
}

/// `POST /api/capture/start` with `{"devices": [id, ...], "note": "...",
/// "hand_back": bool, "confirm": bool, "take_back": bool}`: answers with the
/// running capture and the hand-back's notes.
async fn start(
    State(s): St,
    peer: Option<Peer>,
    ApiJson(body): ApiJson<StartBody>,
) -> Result<Response, ApiError> {
    gate(&s, peer)?;
    if body.devices.is_empty() {
        return Err(ApiError::bad("choose at least one device"));
    }
    if body.devices.len() > MAX_TARGETS {
        return Err(ApiError::bad(format!(
            "at most {MAX_TARGETS} devices at a time"
        )));
    }
    let st = Arc::clone(&s);
    match blocking(move || begin(&st, &body)).await? {
        Ok(done) => Ok(Json(json!({
            "running": s.capture.live(&s),
            "following": done.iter().flat_map(|o| o.following.iter()).collect::<Vec<_>>(),
            "notes": done.iter().flat_map(handback::Outcome::notes).collect::<Vec<_>>(),
        }))
        .into_response()),
        Err(StartError::Api(e)) => Err(e),
        Err(StartError::HandBack(r)) => Ok(refused(r)),
    }
}

/// The listed USB devices with these ids (each once).
fn targets_of(all: &[UsbDevice], ids: &[String]) -> Result<Vec<UsbDevice>, ApiError> {
    let mut targets: Vec<UsbDevice> = Vec::new();
    for id in ids {
        let d = all.iter().find(|d| &d.id == id).ok_or_else(|| {
            ApiError::not_found(format!("no device {id} (list the devices again)"))
        })?;
        if !targets.iter().any(|t| t.id == d.id) {
            targets.push(d.clone());
        }
    }
    Ok(targets)
}

/// Hands back what Candela drives on `targets` (of `all`), for a capture, each
/// with everything on its hardware. When a fan would stay at a speed and the user
/// hasn't confirmed that (`confirmed`), nothing is handed back and the answer is
/// the plan; each hand-back checks that again as it goes. One that fails takes
/// back the ones before it.
fn hand_back_on(
    s: &AppState,
    all: &[UsbDevice],
    targets: &[UsbDevice],
    confirmed: bool,
) -> Result<Vec<handback::Outcome>, Refusal> {
    let open: Vec<Member> = candela_on(s, all, targets)
        .into_iter()
        .flatten()
        .filter(|m| !m.handed_back && !m.off)
        .map(|m| m.member)
        .collect();
    let mut plans: Vec<handback::Plan> = Vec::new();
    for m in &open {
        if !plans
            .iter()
            .any(|p| p.together.iter().any(|t| t.is(m.kind, &m.id)))
        {
            plans.push(handback::plan(s, m.kind, &m.id)?);
        }
    }
    if !confirmed
        && plans.iter().any(|p| p.confirm)
        && let Some(all) = handback::Plan::merged(plans.clone())
    {
        return Err(Refusal::Confirm(Box::new(all)));
    }
    let mut done: Vec<handback::Outcome> = Vec::new();
    for p in &plans {
        match handback::hand_back(s, p.target.kind, &p.target.id, By::Capture, confirmed) {
            Ok(o) => done.push(o),
            Err(e) => {
                take_back_tickets(s, &tickets_of(&done));
                return Err(e);
            }
        }
    }
    Ok(done)
}

/// The numbers of these hand-backs (those that handed something back).
fn tickets_of(done: &[handback::Outcome]) -> BTreeSet<u64> {
    done.iter().filter_map(|o| o.ticket).collect()
}

/// Takes back what a capture handed back with these hand-backs.
fn take_back_tickets(s: &AppState, tickets: &BTreeSet<u64>) {
    if !tickets.is_empty() {
        handback::take_back_where(s, |u| {
            u.by == By::Capture && !u.tickets.is_disjoint(tickets)
        });
    }
}

/// The hand-backs made on the capture page for a capture of `targets` (of `all`):
/// those of every unit a capture handed back that holds something on them.
fn page_tickets(s: &AppState, all: &[UsbDevice], targets: &[UsbDevice]) -> BTreeSet<u64> {
    let on: Vec<OnUsb> = candela_on(s, all, targets).into_iter().flatten().collect();
    s.hand_back
        .units()
        .into_iter()
        .filter(|u| u.by == By::Capture && on.iter().any(|m| u.has(m.member.kind, &m.member.id)))
        .flat_map(|u| u.tickets)
        .collect()
}

/// Starts a capture: hands back first what it should (asking for confirmation as
/// the plan needs), then starts the backend and the capture thread. When either
/// fails, what this start handed back is taken back (unless `take_back` is off).
/// The running capture's lock is held only to look and to put the new one in.
fn begin(s: &Arc<AppState>, body: &StartBody) -> Result<Vec<handback::Outcome>, StartError> {
    let _one = lock(&s.capture.starting);
    // One that ended by itself is collected first.
    s.capture.reap();
    if lock(&s.capture.current).is_some() {
        return Err(ApiError::busy("a capture is running: stop it first").into());
    }
    let backend = s.capture.backend();
    let all = backend.devices().map_err(ApiError::bad)?;
    let targets = targets_of(&all, &body.devices)?;
    // Handed back before the capture starts, so Candela's letting go isn't in it.
    let done = if body.hand_back {
        hand_back_on(s, &all, &targets, body.confirm).map_err(StartError::HandBack)?
    } else {
        Vec::new()
    };
    let own = tickets_of(&done);
    let failed = |e: ApiError| {
        if body.take_back {
            take_back_tickets(s, &own);
        }
        StartError::Api(e)
    };
    let mut tickets = own.clone();
    tickets.extend(page_tickets(s, &all, &targets));
    let handed = HandedFor::new(tickets, body.take_back);
    let mut live = backend
        .start(&targets)
        .map_err(|e| failed(ApiError::bad(e)))?;
    let mut watch = Watch::new(Arc::downgrade(s), all, targets.clone());
    watch.look();
    let now = time::now_us();
    let folder = dir(s);
    let id = unique_id(&folder, now);
    let mut chosen = std::mem::take(&mut live.targets);
    for t in &mut chosen {
        name_device(&mut t.device);
    }
    let names: Vec<String> = chosen.iter().map(|t| t.device.name.clone()).collect();
    let meta = Meta {
        id: id.clone(),
        source: live.source.into(),
        tool: tool(),
        note: body.note.clone(),
        started_us: now,
        align_clocks: true,
        limits: Limits::default(),
        keep_keyboard_answers: body.keep_keyboard_answers,
    };
    let session = Arc::new(Mutex::new(Some(Session::new(
        meta,
        chosen,
        &live.bystanders,
    ))));
    let stop = Arc::new(AtomicBool::new(false));
    let thread = {
        let (session, stop) = (Arc::clone(&session), Arc::clone(&stop));
        let (handed, service) = (Arc::clone(&handed), Arc::downgrade(s));
        std::thread::Builder::new()
            .name("capture".into())
            .spawn(move || {
                let result = run(live, session, Arc::clone(&stop), folder, watch);
                // Ended by itself (an hour passed, the capture device went away):
                // what was handed back for it is taken back now, unless the user
                // said otherwise.
                if !stop.load(Ordering::SeqCst) && handed.take_back_after() {
                    take_back_later(service, handed);
                }
                result
            })
            .map_err(|e| failed(ApiError::internal(e)))?
    };
    tracing::info!("device capture {id} started: {}", names.join(", "));
    *lock(&s.capture.current) = Some(Current {
        id,
        session,
        stop,
        thread,
        devices: names,
        targets: targets.into_iter().map(|t| t.id).collect(),
        handed,
        service: Arc::downgrade(s),
    });
    Ok(done)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StepBody {
    /// The new step's label ("fan 1 → 50 %").
    #[serde(default)]
    label: Option<String>,
    /// End the open step without starting another.
    #[serde(default)]
    end: bool,
}

/// `POST /api/capture/step` with `{"label": "fan 1 → 50 %"}` (starts a step,
/// ending the open one) or `{"end": true}`.
async fn step(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<StepBody>) -> ApiResult {
    gate(&s, peer)?;
    let now = time::now_us();
    let index = {
        let current = lock(&s.capture.current);
        let c = current
            .as_ref()
            .filter(|c| !c.thread.is_finished())
            .ok_or_else(|| ApiError::busy("no capture is running"))?;
        let mut session = lock(&c.session);
        let session = session
            .as_mut()
            .ok_or_else(|| ApiError::busy("the capture is finishing"))?;
        if body.end {
            session.end_step(now);
            None
        } else {
            Some(
                session
                    .step(body.label.as_deref().unwrap_or(""), now)
                    .map_err(ApiError::bad)?,
            )
        }
    };
    Ok(Json(
        json!({ "step": index, "running": s.capture.live(&s) }),
    ))
}

/// The body of `POST /api/capture/stop`; none is the same as `{}`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StopBody {
    /// Take back what was handed back for the capture (default `true`).
    #[serde(default = "yes")]
    take_back: bool,
}

fn yes() -> bool {
    true
}

impl Default for StopBody {
    fn default() -> Self {
        Self { take_back: yes() }
    }
}

/// `POST /api/capture/stop` with `{"take_back": bool}` (optional): ends the
/// capture and saves it, then takes back what was handed back for it unless told
/// not to; answers with its summary, what was taken back and the notes. Just after
/// a capture ended by itself, the Stop answers for that one (once): what was
/// handed back for it is taken back now if it wasn't yet.
async fn stop_capture(State(s): St, peer: Option<Peer>, body: Bytes) -> ApiResult {
    gate(&s, peer)?;
    let body: StopBody = optional_body(&body)?;
    let st = Arc::clone(&s);
    let (id, result, taken, notes) = blocking(move || {
        let (id, result, handed) = if let Some(f) = st.capture.finish() {
            f.handed.set_take_back_after(body.take_back);
            (f.id, f.result, f.handed)
        } else if let Some(ended) = st.capture.unanswered() {
            ended
        } else {
            return Err(ApiError::busy("no capture is running"));
        };
        let (taken, notes) = if body.take_back {
            handed.take_back(&st)
        } else {
            handed.taken().unwrap_or_default()
        };
        Ok((id, result, taken, notes))
    })
    .await??;
    let summary = result.map_err(|e| ApiError::internal(format!("capture {id}: {e}")))?;
    Ok(Json(json!({
        "session": summary,
        "taken_back": taken,
        "notes": notes,
    })))
}

/// The body of `POST /api/capture/take_back_after`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AfterBody {
    take_back: bool,
}

/// `POST /api/capture/take_back_after` with `{"take_back": bool}`: whether the
/// running capture takes back what was handed back for it when it ends (stopped or
/// by itself). Answers with the running capture.
async fn take_back_after(
    State(s): St,
    peer: Option<Peer>,
    ApiJson(body): ApiJson<AfterBody>,
) -> ApiResult {
    gate(&s, peer)?;
    {
        let current = lock(&s.capture.current);
        let c = current
            .as_ref()
            .filter(|c| !c.thread.is_finished())
            .ok_or_else(|| ApiError::busy("no capture is running"))?;
        c.handed.set_take_back_after(body.take_back);
    }
    Ok(Json(json!({ "running": s.capture.live(&s) })))
}

/// The body of `POST /api/capture/hand_back` and `/take_back`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OnDevicesBody {
    /// Device ids from `GET /api/capture/devices`.
    devices: Vec<String>,
    /// Handing back: the user knows what the fans that nothing takes over do.
    #[serde(default)]
    confirm: bool,
}

/// `POST /api/capture/hand_back` with `{"devices": [id, ...], "confirm": bool}`:
/// hands back what Candela drives on these USB devices, for the next capture of
/// them (which takes it back when it ends), or for the running one when it records
/// one of them.
async fn hand_back_route(
    State(s): St,
    peer: Option<Peer>,
    ApiJson(body): ApiJson<OnDevicesBody>,
) -> Result<Response, ApiError> {
    gate(&s, peer)?;
    let st = Arc::clone(&s);
    let done = blocking(move || {
        let all = st.capture.backend().devices().map_err(ApiError::bad)?;
        let targets = targets_of(&all, &body.devices)?;
        let done = hand_back_on(&st, &all, &targets, body.confirm);
        if let Ok(done) = &done
            && let Some(c) = lock(&st.capture.current)
                .as_ref()
                .filter(|c| c.targets.iter().any(|t| body.devices.contains(t)))
        {
            c.handed.add(tickets_of(done));
        }
        Ok::<_, ApiError>(done)
    })
    .await??;
    Ok(match done {
        Ok(done) => Json(json!({
            "handed_back": done.iter().flat_map(|o| o.unit.members.iter()).collect::<Vec<_>>(),
            "fans": done.iter().flat_map(|o| o.fans.iter()).collect::<Vec<_>>(),
            "following": done.iter().flat_map(|o| o.following.iter()).collect::<Vec<_>>(),
            "notes": done.iter().flat_map(handback::Outcome::notes).collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(r) => refused(r),
    })
}

/// `POST /api/capture/take_back` with `{"devices": [id, ...]}`: takes back what was
/// handed back on these USB devices (by anyone), with what went with it.
async fn take_back_route(
    State(s): St,
    peer: Option<Peer>,
    ApiJson(body): ApiJson<OnDevicesBody>,
) -> ApiResult {
    gate(&s, peer)?;
    let st = Arc::clone(&s);
    let (taken, notes) = blocking(move || {
        let all = st.capture.backend().devices().map_err(ApiError::bad)?;
        let targets = targets_of(&all, &body.devices)?;
        let on: Vec<OnUsb> = candela_on(&st, &all, &targets)
            .into_iter()
            .flatten()
            .collect();
        Ok::<_, ApiError>(handback::take_back_where(&st, |u| {
            on.iter().any(|m| u.has(m.member.kind, &m.member.id))
        }))
    })
    .await??;
    Ok(Json(json!({ "taken_back": taken, "notes": notes })))
}

/// `GET /api/capture/sessions`: every saved capture, newest first.
async fn sessions(State(s): St, peer: Option<Peer>) -> ApiResult {
    gate(&s, peer)?;
    let st = Arc::clone(&s);
    let (list, notes) = blocking(move || list(&st)).await?;
    Ok(Json(json!({ "sessions": list, "notes": notes })))
}

#[derive(Deserialize)]
struct PageQuery {
    /// Packets to list, from `from` (none by default).
    #[serde(default)]
    from: usize,
    #[serde(default)]
    limit: usize,
}

/// A link that opens a new GitHub issue with the capture's summary.
fn send_link(repo: &str, c: &Capture, changes: &[diff::StepChanges]) -> Value {
    let repo = repo.trim();
    let valid = repo.split('/').count() == 2
        && repo.split('/').all(|p| {
            !p.is_empty()
                && p.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        });
    let repo = if valid {
        repo
    } else {
        crate::update::DEFAULT_REPO
    };
    let names: Vec<String> = c
        .devices
        .iter()
        .map(|d| format!("{} ({:04x}:{:04x})", d.name, d.vid, d.pid))
        .collect();
    let title = clip(&format!("Device capture: {}", names.join(", ")), 200);
    let link = |body: &str| {
        format!(
            "https://github.com/{repo}/issues/new?labels=device-capture&title={}&body={}",
            percent(&title),
            percent(body)
        )
    };
    // The steps are cut shorter until the link fits: arrows, line ends and spaces
    // take several characters each in a link, so a text of one length can make
    // links of very different ones. The attached file has everything.
    let mut body = String::new();
    let mut url = String::new();
    for steps in [4000, 2000, 1000, 500, 0] {
        body = issue_body(c, changes, steps);
        url = link(&body);
        if url.len() <= MAX_SEND_LINK {
            break;
        }
    }
    if url.len() > MAX_SEND_LINK {
        // Too many devices or too long a note even without steps.
        body = format!(
            "Please attach the exported capture: drag `{}{}` into this issue.\n",
            c.id,
            format::EXTENSION
        );
        url = link(&body);
    }
    json!({
        "url": url,
        "title": title,
        "body": body,
        "files": [format!("{}{}", c.id, format::EXTENSION), format!("{}.pcapng", c.id)],
    })
}

/// The longest link "Send" opens: GitHub refuses addresses of more than about
/// 8 KB (the page then shows an error instead of the new issue).
const MAX_SEND_LINK: usize = 7000;

/// `text`, at most `max` characters long.
fn clip(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// The issue text: the devices, how it was captured, the steps with their changes
/// (at most `max_steps` bytes of them) and a request to attach the export.
fn issue_body(c: &Capture, changes: &[diff::StepChanges], max_steps: usize) -> String {
    let mut b = String::new();
    for d in &c.devices {
        let vendor = if d.vendor.is_empty() {
            String::new()
        } else {
            format!("{}, ", d.vendor)
        };
        b.push_str(&format!(
            "**Device**: {} ({vendor}{:04x}:{:04x})\n",
            d.name, d.vid, d.pid
        ));
    }
    let platform = if c.platform.is_empty() {
        "an unknown system".to_string()
    } else {
        c.platform.clone()
    };
    let how = match c.source.as_str() {
        format::source::ETW => format!(
            "**Captured with**: {} on {platform} (Windows' USB tracing)",
            c.tool
        ),
        format::source::USBPCAP => format!("**Captured with**: {} on {platform} (USBPcap)", c.tool),
        format::source::USBMON => format!("**Captured with**: {} on {platform} (usbmon)", c.tool),
        format::source::CANDELA => format!(
            "**Recorded by**: {} (Candela's own traffic) on {platform}",
            c.tool
        ),
        _ => format!("**Imported into**: {} (captured on {platform})", c.tool),
    };
    b.push_str(&format!(
        "{how}, {}, {} s\n",
        c.created,
        c.duration_us / 1_000_000
    ));
    if let Some(ucx) = c
        .etw
        .as_ref()
        .and_then(|e| e.providers.iter().find(|p| p.name.ends_with("-UCX")))
    {
        b.push_str(&format!(
            "**Windows' USB tracing**: keywords {} ({})\n",
            ucx.keywords,
            ucx.keyword_names.join(", ")
        ));
    }
    if let Some(p) = c.data_problem() {
        b.push_str(&format!("**Transfer data**: {p}\n"));
    }
    b.push_str("**Maker's app and version**: \n");
    if !c.note.is_empty() {
        b.push_str(&format!("**Note**: {}\n", clip(&c.note, 300)));
    }
    b.push_str("\n### Steps and what changed\n```\n");
    let mut steps = diff::text(changes);
    if steps.len() > max_steps {
        let mut cut = max_steps;
        while !steps.is_char_boundary(cut) {
            cut -= 1;
        }
        steps.truncate(cut);
        steps.push_str("\n… (see the attached file)\n");
    }
    b.push_str(&steps);
    b.push_str("```\n\n### Files\n");
    b.push_str(&format!(
        "Please attach the exported capture: drag `{}{}` into this issue (and `{}.pcapng` for Wireshark, if you like).\n\n",
        c.id,
        format::EXTENSION,
        c.id
    ));
    b.push_str("<!-- The capture holds only the devices above. Keys and mouse movements were left out, unless the keyboard's answers were kept. -->\n");
    b
}

/// Percent-encodes a query value (everything but unreserved characters).
fn percent(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 3);
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `GET /api/capture/sessions/{id}?from=0&limit=200`: the capture (devices, steps,
/// dropped counts, notes) with its change list per step, a page of packets (none
/// unless `limit` is given) and a link for sending it.
async fn session(
    State(s): St,
    peer: Option<Peer>,
    Path(id): Path<String>,
    Query(q): Query<PageQuery>,
) -> ApiResult {
    gate(&s, peer)?;
    let st = Arc::clone(&s);
    let view = blocking(move || -> Result<Value, ApiError> {
        let c = load(&st, &id)?;
        let size = file_of(&dir(&st), &id)
            .and_then(|p| std::fs::metadata(p).ok())
            .map_or(0, |m| m.len());
        let changes = diff::summarize(&c);
        let text = diff::text(&changes);
        let repo = lock(&st.config).updates.repo.clone();
        let send = send_link(&repo, &c, &changes);
        let from = q.from.min(c.packets.len());
        let to = from
            .saturating_add(q.limit.min(MAX_PAGE))
            .min(c.packets.len());
        let packets = &c.packets[from..to];
        let mut doc = serde_json::to_value(Capture {
            packets: Vec::new(),
            ..c.clone()
        })
        .map_err(ApiError::internal)?;
        if let Some(o) = doc.as_object_mut() {
            o.remove("packets");
        }
        Ok(json!({
            "session": summary(&c, size),
            "capture": doc,
            "changes": changes,
            "changes_text": text,
            "packets": packets,
            "packets_from": from,
            "packets_total": c.packets.len(),
            "send": send,
        }))
    })
    .await??;
    Ok(Json(view))
}

#[derive(Deserialize)]
struct ExportQuery {
    /// `json` (default), `pcapng` or `replay`.
    #[serde(default)]
    format: Option<String>,
    /// `replay`: the device (index), 0 by default.
    #[serde(default)]
    device: Option<u16>,
}

/// `GET /api/capture/sessions/{id}/export?format=json|pcapng|replay`: the file.
async fn export_session(
    State(s): St,
    peer: Option<Peer>,
    Path(id): Path<String>,
    Query(q): Query<ExportQuery>,
) -> Result<Response, ApiError> {
    gate(&s, peer)?;
    let st = Arc::clone(&s);
    let (bytes, mime, name) = blocking(
        move || -> Result<(Vec<u8>, &'static str, String), ApiError> {
            let c = load(&st, &id)?;
            match q.format.as_deref().unwrap_or("json") {
                "json" => Ok((
                    c.to_json().into_bytes(),
                    "application/json",
                    format!("{id}{}", format::EXTENSION),
                )),
                "pcapng" => Ok((
                    export::pcapng(&c),
                    "application/x-pcapng",
                    format!("{id}.pcapng"),
                )),
                "replay" => {
                    let dev = q.device.unwrap_or(0);
                    let (lines, _) = export::replay_lines(&c, dev).map_err(ApiError::bad)?;
                    Ok((
                        lines.into_bytes(),
                        "application/x-ndjson",
                        format!("{id}-device{dev}.jsonl"),
                    ))
                }
                other => Err(ApiError::bad(format!(
                    "unknown format {other:?} (json, pcapng or replay)"
                ))),
            }
        },
    )
    .await??;
    let disposition = format!("attachment; filename=\"{name}\"");
    Ok((
        [
            (header::CONTENT_TYPE, mime.to_string()),
            (header::CONTENT_DISPOSITION, disposition),
            (header::CACHE_CONTROL, "no-store".into()),
        ],
        bytes,
    )
        .into_response())
}

/// `DELETE /api/capture/sessions/{id}`.
async fn delete_session(State(s): St, peer: Option<Peer>, Path(id): Path<String>) -> ApiResult {
    gate(&s, peer)?;
    let path = file_of(&dir(&s), &id)
        .ok_or_else(|| ApiError::bad(format!("invalid capture id {id:?}")))?;
    if !path.is_file() {
        return Err(ApiError::not_found(format!("no capture {id}")));
    }
    candela_games::files::remove(&path)
        .map_err(|e| ApiError::internal(format!("deleting capture {id}: {e}")))?;
    lock(&s.capture.summaries).remove(&path);
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct ImportQuery {
    /// The devices to import (`bus:address`, comma-separated); without, the file's
    /// devices are listed and nothing is kept.
    #[serde(default)]
    devices: Option<String>,
    #[serde(default)]
    note: Option<String>,
}

/// `POST /api/capture/import` with a pcap, pcapng or `.candela-capture.json` file
/// as the body. A capture document is kept as it is (with a new id if one is
/// taken). A pcap file without `?devices=` gives the devices in it; with
/// `?devices=1:5,1:7` those are imported (through the privacy filter) and kept.
async fn import_file(
    State(s): St,
    peer: Option<Peer>,
    Query(q): Query<ImportQuery>,
    body: Bytes,
) -> ApiResult {
    gate(&s, peer)?;
    if body.is_empty() {
        return Err(ApiError::bad("no file"));
    }
    let st = Arc::clone(&s);
    let view = blocking(move || -> Result<Value, ApiError> {
        let folder = dir(&st);
        let first = body.iter().find(|b| !b.is_ascii_whitespace()).copied();
        if first == Some(b'{') {
            let text = std::str::from_utf8(&body).map_err(|_| ApiError::bad("not UTF-8 text"))?;
            let mut c = Capture::from_json(text).map_err(ApiError::bad)?;
            if file_of(&folder, &c.id).is_some_and(|p| p.exists()) {
                c.id = unique_id(&folder, c.started_us);
            }
            let size = save(&folder, &c).map_err(ApiError::internal)?;
            return Ok(json!({ "session": summary(&c, size) }));
        }
        let file = import::events(&body).map_err(ApiError::bad)?;
        let Some(wanted) = q.devices.filter(|d| !d.trim().is_empty()) else {
            let found: Vec<Value> = import::survey(&file.events)
                .into_iter()
                .map(|f| {
                    let known = f
                        .device
                        .descriptors
                        .device
                        .is_some()
                        .then(|| catalogue(f.device.vid, f.device.pid))
                        .flatten();
                    let mut v = serde_json::to_value(&f).unwrap_or(Value::Null);
                    v["name"] = json!(known.map(|k| k.1));
                    v["vendor"] = json!(known.map(|k| k.0));
                    v
                })
                .collect();
            return Ok(json!({
                "format": file.format,
                "linktypes": file.linktypes,
                "events": file.events.len(),
                "skipped": file.skipped,
                "devices": found,
            }));
        };
        let keys: Vec<String> = wanted
            .split(',')
            .map(|k| k.trim().to_string())
            .filter(|k| !k.is_empty())
            .collect();
        let started = file.events.first().map_or(0, |e| e.ts_us);
        let meta = Meta {
            id: unique_id(&folder, started),
            source: format::source::IMPORT.into(),
            tool: tool(),
            note: q.note.unwrap_or_default(),
            started_us: 0,
            align_clocks: false,
            limits: Limits::default(),
            keep_keyboard_answers: false,
        };
        let c = import::import(&file, &keys, meta, name_device).map_err(ApiError::bad)?;
        let size = save(&folder, &c).map_err(ApiError::internal)?;
        Ok(json!({ "session": summary(&c, size) }))
    })
    .await??;
    Ok(Json(view))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handback::{Kind, Seat};

    fn twin(bus: &str, ports: Vec<u8>) -> UsbDevice {
        UsbDevice {
            id: format!("0cf2:a102@{bus}-{ports:?}"),
            vid: 0x0cf2,
            pid: 0xa102,
            bus: bus.into(),
            busnum: bus.parse().unwrap_or(0),
            address: 3,
            ports,
            ..Default::default()
        }
    }

    fn seat(id: &str, place: Option<&str>, usb: Option<&str>) -> Seat {
        Seat {
            member: Member {
                id: id.into(),
                name: id.into(),
                kind: Kind::Device,
            },
            place: place.map(str::to_string),
            usb: usb.map(str::to_string),
            keys: vec![format!("id:{id}")],
            off: false,
        }
    }

    fn ids(on: &[OnUsb]) -> Vec<&str> {
        on.iter().map(|m| m.member.id.as_str()).collect()
    }

    #[test]
    fn twins_go_by_bus_and_port_counted_over_every_device() {
        // Two hubs of one model on the same port of two buses, and a screen of the
        // same ids that doesn't say where it is.
        let (a, b) = (twin("001", vec![4]), twin("003", vec![4]));
        let host = |u: &UsbDevice| match u.bus.as_str() {
            "001" => "0000:00:14.0",
            _ => "0000:0b:00.3",
        };
        let spot = |u: &UsbDevice| Spot {
            place: format!("usb {}-{}", u.bus, u.location()),
            usb: Some(format!("0cf2:a102:usb-{}-{}", host(u), u.location())),
        };
        let seats = [
            seat(
                "hub:0cf2:a102:one",
                Some("/dev/hidraw1"),
                Some("0cf2:a102:usb-0000:00:14.0-4"),
            ),
            seat(
                "hub:0cf2:a102:two",
                Some("/dev/hidraw2"),
                Some("0cf2:a102:usb-0000:0b:00.3-4"),
            ),
            seat("lcd:0cf2:a102:bulk", Some("usb 003-4"), None),
            seat("hub:0cf2:a102:somewhere", None, None),
        ];
        let all = [a.clone(), b.clone()];
        // Only the first is chosen: the twin still counts.
        let on = on_each(&seats, &[], &all, std::slice::from_ref(&a), spot);
        assert_eq!(
            ids(&on[0]),
            ["hub:0cf2:a102:one", "hub:0cf2:a102:somewhere"]
        );
        let on = on_each(&seats, &[], &all, &all, spot);
        assert_eq!(
            ids(&on[1]),
            [
                "hub:0cf2:a102:two",
                "lcd:0cf2:a102:bulk",
                "hub:0cf2:a102:somewhere"
            ]
        );
        // Alone, everything with its ids is on it.
        let on = on_each(
            &seats,
            &[],
            std::slice::from_ref(&a),
            std::slice::from_ref(&a),
            spot,
        );
        assert_eq!(on[0].len(), 4);
        // Where the device's own name for the port isn't known, those on it can't
        // be told apart: they are on both.
        let blind = |u: &UsbDevice| Spot {
            usb: None,
            ..spot(u)
        };
        let on = on_each(&seats, &[], &all, &all, blind);
        assert_eq!(
            ids(&on[0]),
            [
                "hub:0cf2:a102:one",
                "hub:0cf2:a102:two",
                "hub:0cf2:a102:somewhere"
            ]
        );
    }

    #[test]
    fn spots_name_the_port_as_screens_and_hid_keys_do() {
        let mut u = twin("001", vec![4, 2]);
        assert_eq!(
            Spot::of(&u, Some("USB\\VID_0CF2&PID_A102\\6&2E1C8B4&0&3")),
            Spot {
                place: "usb 001-4.2".into(),
                usb: Some("0cf2:a102:USB\\VID_0CF2&PID_A102\\6&2E1C8B4&0&3".into()),
            }
        );
        // Windows names the instance in capitals or not.
        let windows = seat(
            "hub:0cf2:a102:x",
            Some("\\\\?\\hid#vid_0cf2&pid_a102#7&1a2b3c&0&0000"),
            Some("0cf2:a102:usb\\vid_0cf2&pid_a102\\6&2e1c8b4&0&3"),
        );
        assert_eq!(
            Spot::of(&u, Some("USB\\VID_0CF2&PID_A102\\6&2E1C8B4&0&3")).holds(&windows),
            Some(true)
        );
        assert_eq!(Spot::of(&u, None).holds(&windows), None);
        u.ports.clear();
        assert_eq!(Spot::of(&u, None).place, "usb 001:3");
        assert_eq!(
            host_in(FsPath::new(
                "/sys/devices/pci0000:00/0000:00:14.0/usb1/1-4/1-4.2"
            ))
            .as_deref(),
            Some("0000:00:14.0")
        );
        assert_eq!(host_in(FsPath::new("/sys/bus/usb/devices/1-4")), None);
    }

    #[test]
    fn ids_names_and_links() {
        assert_eq!(
            ids_in("lianli_uni_hub_slinf:0cf2:a102:usb-1-4"),
            Some((0x0cf2, 0xa102))
        );
        assert_eq!(
            ids_in("asus_ene_gpu:0000:01:00.0"),
            None,
            "a PCI address, not USB ids"
        );
        assert_eq!(ids_in("nope"), None);
        let (vendor, name, driver) =
            catalogue(0x0cf2, 0xa102).expect("the UNI HUB SL-INF is in the catalogue");
        assert_eq!((vendor, driver), ("Lian Li", "lianli_uni_hub_slinf"));
        assert!(!name.is_empty());
        let mut d = CaptureDevice {
            vid: 0x1234,
            pid: 0x5678,
            product: Some("Gadget".into()),
            ..Default::default()
        };
        name_device(&mut d);
        assert_eq!(d.name, "Gadget");
        assert_eq!(percent("fan 1 → 50 %"), "fan%201%20%E2%86%92%2050%20%25");
        let mut c = Capture::new("20261210-153012-0001".into(), 0, format::source::USBPCAP);
        c.devices.push(CaptureDevice {
            vid: 0x0cf2,
            pid: 0xa102,
            name: "UNI HUB SL-INF".into(),
            ..Default::default()
        });
        let link = send_link("someone/candela", &c, &[]);
        assert!(
            link["url"]
                .as_str()
                .unwrap()
                .starts_with("https://github.com/someone/candela/issues/new?")
        );
        // Many steps with arrows in their names, a long note: the link still fits
        // what GitHub takes, and says where the rest is.
        let steps: Vec<diff::StepChanges> = (0..300)
            .map(|i| diff::StepChanges {
                step: Some(i),
                label: format!("fan {i} → 50 %"),
                commands: 0,
                unchanged: 0,
                changes: Vec::new(),
                volatile: Vec::new(),
            })
            .collect();
        let mut long = c.clone();
        long.note = "→ ".repeat(3000);
        let sent = send_link("someone/candela", &long, &steps);
        let url = sent["url"].as_str().unwrap();
        assert!(url.len() <= MAX_SEND_LINK, "{}", url.len());
        assert!(sent["body"].as_str().unwrap().contains("see the attached file"));
        assert!(issue_body(&long, &steps, 4000).len() > 4000, "uncut, it would not fit");
        let fallback = send_link("not a repo; rm -rf", &c, &[]);
        assert!(fallback["url"].as_str().unwrap().starts_with(&format!(
            "https://github.com/{}/issues/new?",
            crate::update::DEFAULT_REPO
        )));
        assert!(
            link["body"]
                .as_str()
                .unwrap()
                .contains("**Device**: UNI HUB SL-INF (0cf2:a102)")
        );
    }

    #[test]
    fn unique_ids_skip_taken_files() {
        let folder =
            std::env::temp_dir().join(format!("candela-capture-ids-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let us = 1_796_916_612_000_000;
        let first = unique_id(&folder, us);
        std::fs::write(file_of(&folder, &first).unwrap(), "{}").unwrap();
        let second = unique_id(&folder, us);
        assert_eq!(second, format!("{first}-2"));
        assert!(file_of(&folder, "../x").is_none());
        let _ = std::fs::remove_dir_all(&folder);
    }
}
