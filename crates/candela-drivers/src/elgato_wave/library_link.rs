//! The link through Elgato's driver library on Windows, and the list of devices
//! it serves (description `docs/protocols/elgato-wave-windows.md`, "Windows"
//! below, sections 3.3 to 3.5, 7 and 11). The Linux link is `usb.rs`; the gate in
//! `wire.rs` checks every request before it reaches either.
//!
//! - One thread makes every call to the library, one at a time (Windows sections
//!   3.3 and 11; section 14, question 23). A caller waits for its call at most the
//!   call's timeout and 3 s more (Windows section 7.7): a call that hasn't returned
//!   by then is hung, its device is left alone until it comes back as a new USB
//!   device, and while the thread is stuck in it nothing else is sent to the
//!   library. A request whose caller stopped waiting before it went out is
//!   dropped, never sent late.
//! - The devices are listed (Windows section 7.2) only at a device scan, and only
//!   when the USB devices with Elgato's vendor id differ from those at the last
//!   listing, or a handle reported its device gone, or Candela let a device go
//!   (Windows section 7.5). Never in a loop. A listing makes every open handle
//!   invalid, so it closes them all first; the devices Candela drives get their
//!   new handles from it.
//! - A listed device is closed right after its record was read unless it is a
//!   first-generation Wave (Windows section 7.2 step 3): Wave Link's virtual
//!   device (0FD9:0096), the update-mode ids, the MK.2 family, the Pro and
//!   anything else are never kept, so nothing is ever sent to them.
//! - A request that passed the gate goes out only as one of Windows section 6's
//!   calls for its model ([`library::allowed`]); a call the library called a
//!   mistake of Candela's is never sent again.
//! - There is no claim: the handle from the listing takes its place (Windows
//!   section 3.4). It is closed once, when Candela lets the device go for good,
//!   when the device is gone, or before the next listing (Windows section 7.6).

use std::collections::BTreeSet;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::library::{self, Call, Direction, Kind, Library, MAX_DEVICES, RECORD_LEN, Record, status};
use super::models::{self, Model, VID};
use super::wire::{Fault, Link, Setup};
use super::{DRIVER, Detected, Found, Timing, UNPLUG, WaveDevice, device_info, given_up};

/// How long a caller waits for a call: its timeout and 3 s more (Windows section
/// 7.7).
pub const GUARD: Duration = Duration::from_millis(library::TIMEOUT_MS as u64 + 3000);

/// Why a request wasn't sent while the library's thread is stuck in a call.
const STUCK: &str = "Elgato's driver library is stuck in an earlier call, so Candela sends it nothing until that call returns";
const NO_THREAD: &str = "the thread that calls Elgato's driver library has ended";

/// What the devices show when Elgato's driver isn't installed.
pub const NEEDS_DRIVER: &str = "needs Elgato's driver (installed with Wave Link)";

/// What the MK.2 family and the Pro show on Windows (Windows sections 1 and 3.6).
pub const LINUX_ONLY: &str = "Candela reaches its settings on Linux only for now (on Windows only the first-generation \
     Wave models, through Elgato's driver)";

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A USB device with Elgato's vendor id, as Windows lists it (nusb; made up in
/// the tests).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsbDevice {
    pub pid: u16,
    pub serial: Option<String>,
    /// Its place as the presence check names it ([`super::usb_path`]): `None` for
    /// a device Candela doesn't open on Windows.
    pub path: Option<String>,
    /// Bus and ports, as Candela shows a USB place.
    pub place: String,
    /// Bus and address: a device plugged in again has a new address.
    pub address: (String, u8),
}

impl UsbDevice {
    /// What tells it apart for the listing rule of Windows section 7.5.
    fn key(&self) -> String {
        format!("{:04x}@{}#{}", self.pid, self.place, self.address.1)
    }
}

/// Elgato's library, as far as it was found (Windows section 7.1).
#[derive(Clone)]
pub enum Loaded {
    /// Loaded and checked, with its thread.
    Ready(Arc<Driver>),
    /// The file isn't there: Elgato's driver isn't installed. Looked for again at
    /// the next scan.
    Missing,
    /// The file is there but couldn't be loaded, and why. Tried again at the next
    /// scan.
    Failed(String),
    /// Loaded, but it isn't used, and why: a required function is missing or its
    /// version doesn't fit. Not tried again until Candela restarts.
    Unusable(String),
}

/// A request for the library's thread, and whether it may still go out.
struct Job {
    stage: Arc<Mutex<Stage>>,
    task: Box<dyn FnOnce(&mut Pool) + Send>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Queued,
    Running,
    /// Its caller stopped waiting before it started: never run.
    Dropped,
}

/// Elgato's library with the one thread that calls it.
pub struct Driver {
    jobs: mpsc::Sender<Job>,
    /// When the call the thread makes now began; `None` between calls.
    since: Arc<Mutex<Option<Instant>>>,
    guard: Duration,
}

impl Driver {
    /// Starts the library's thread, which then looks up the library's functions
    /// and checks its version (Windows section 7.1 steps 3 and 4). Returns the
    /// versions for the log, or why the library isn't used.
    pub fn start(lib: Box<dyn Library>, guard: Duration) -> Result<(Arc<Driver>, String), String> {
        let (jobs, queue) = mpsc::channel::<Job>();
        let since = Arc::new(Mutex::new(None));
        let mut pool = Pool::new(lib, since.clone());
        std::thread::Builder::new()
            .name("wave-library".into())
            .spawn(move || {
                for job in queue {
                    {
                        let mut stage = lock(&job.stage);
                        if *stage != Stage::Queued {
                            continue;
                        }
                        *stage = Stage::Running;
                    }
                    let task = job.task;
                    let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| task(&mut pool)));
                    if ran.is_err() {
                        tracing::error!("{DRIVER}: a request to Elgato's driver library failed inside Candela");
                        *lock(&pool.since) = None;
                    }
                }
            })
            .map_err(|e| format!("cannot start the thread that calls it: {e}"))?;
        let driver = Arc::new(Driver { jobs, since, guard });
        match driver.run(|pool| pool.bind()) {
            Ok(Ok(about)) => Ok((driver, about)),
            Ok(Err(why)) => Err(why),
            Err(fault) => Err(fault.to_string()),
        }
    }

    /// Whether the thread has been in one call longer than the guard.
    fn stuck(&self) -> bool {
        lock(&self.since).is_some_and(|t| t.elapsed() >= self.guard)
    }

    /// Runs `task` on the library's thread and waits for it: while it waits its
    /// turn, at most the guard; once it runs, until one of its calls has run past
    /// the guard, which makes it hung (Windows section 7.7).
    pub fn run<R: Send + 'static>(&self, task: impl FnOnce(&mut Pool) -> R + Send + 'static) -> Result<R, Fault> {
        if self.stuck() {
            return Err(Fault::Other(STUCK.into()));
        }
        let (tx, rx) = mpsc::channel();
        let stage = Arc::new(Mutex::new(Stage::Queued));
        let task = Box::new(move |pool: &mut Pool| {
            let _ = tx.send(task(pool));
        });
        self.jobs.send(Job { stage: stage.clone(), task }).map_err(|_| Fault::Other(NO_THREAD.into()))?;
        let mut wait = self.guard;
        loop {
            match rx.recv_timeout(wait) {
                Ok(result) => return Ok(result),
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(Fault::Other(NO_THREAD.into())),
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    {
                        let mut s = lock(&stage);
                        if *s == Stage::Queued {
                            *s = Stage::Dropped;
                            return Err(Fault::Other(STUCK.into()));
                        }
                    }
                    wait = match *lock(&self.since) {
                        Some(t) => {
                            let left = self.guard.saturating_sub(t.elapsed());
                            if left.is_zero() {
                                return Err(Fault::Hung);
                            }
                            left
                        }
                        None => self.guard,
                    };
                }
            }
        }
    }

    /// Sends `task` without waiting for it (when a device is let go).
    fn post(&self, task: impl FnOnce(&mut Pool) + Send + 'static) {
        let job = Job { stage: Arc::new(Mutex::new(Stage::Queued)), task: Box::new(task) };
        let _ = self.jobs.send(job);
    }
}

/// A listed device.
struct Entry {
    id: u64,
    handle: Option<u32>,
    model: Model,
    serial: Option<String>,
    bcd: u16,
    usb: UsbDevice,
    /// Its place for the presence check.
    path: String,
    /// A device of Candela's holds it.
    owned: bool,
    /// Gone, or not found again by a listing: its calls fail as gone.
    gone: bool,
    /// Calls the library called a mistake of Candela's: never sent again.
    mistakes: Vec<Call>,
}

/// A listed device that may be opened, for a scan.
#[derive(Clone, Debug)]
pub struct Offer {
    pub id: u64,
    pub model: Model,
    pub serial: Option<String>,
    pub bcd: u16,
    pub path: String,
    pub usb: UsbDevice,
}

/// What the library's thread keeps: the library and the devices it listed.
pub struct Pool {
    lib: Box<dyn Library>,
    since: Arc<Mutex<Option<Instant>>>,
    entries: Vec<Entry>,
    next_id: u64,
    /// The USB devices with Elgato's vendor id at the last listing (as far as
    /// they counted, see `list`); `None` before the first or after one failed.
    listed: Option<BTreeSet<String>>,
    /// List again at the next scan: a handle reported its device gone, or
    /// Candela let a device go.
    relist: bool,
    /// Why the library isn't used any more (it said its version doesn't fit).
    unfit: Option<String>,
}

impl Pool {
    fn new(lib: Box<dyn Library>, since: Arc<Mutex<Option<Instant>>>) -> Self {
        Self { lib, since, entries: Vec::new(), next_id: 1, listed: None, relist: false, unfit: None }
    }

    /// Makes one call (or the start's few), timed for the guard.
    fn timed<R>(&mut self, call: impl FnOnce(&mut dyn Library) -> R) -> R {
        *lock(&self.since) = Some(Instant::now());
        let result = call(self.lib.as_mut());
        *lock(&self.since) = None;
        result
    }

    fn bind(&mut self) -> Result<String, String> {
        self.timed(library::bind)
    }

    fn text(&mut self, code: u32) -> Option<String> {
        self.timed(|lib| lib.status_text(code))
    }

    fn close(&mut self, handle: u32) {
        let code = self.timed(|lib| lib.close(handle));
        if code != status::OK {
            let text = self.text(code);
            tracing::debug!("{DRIVER}: closing a handle: {}", library::describe(code, text.as_deref()));
        }
    }

    /// Lists the devices if Windows section 7.5 allows it now: never listed yet,
    /// the USB devices with Elgato's vendor id changed since the last listing, a
    /// handle reported its device gone, or Candela let a device go. Notes for the
    /// user.
    pub fn list_if_due(&mut self, usb: &[UsbDevice]) -> Result<Vec<String>, String> {
        if let Some(why) = &self.unfit {
            return Err(why.clone());
        }
        let keys: BTreeSet<String> = usb.iter().map(UsbDevice::key).collect();
        if !self.relist && self.listed.as_ref() == Some(&keys) {
            return Ok(Vec::new());
        }
        self.list(usb)
    }

    /// Windows section 7.2.
    fn list(&mut self, usb: &[UsbDevice]) -> Result<Vec<String>, String> {
        // Step 1: the refresh makes open handles invalid, so it is made only while
        // none is open. The devices no device of Candela's holds are let go; those
        // it drives get their new handles below.
        let open: Vec<u32> = self.entries.iter_mut().filter_map(|e| e.handle.take()).collect();
        for handle in open {
            self.close(handle);
        }
        self.entries.retain(|e| e.owned);
        self.relist = false;
        self.listed = None;
        let code = self.timed(|lib| lib.refresh());
        if code != status::OK && code != status::NO_DEVICES {
            let text = self.text(code);
            for e in &mut self.entries {
                e.gone = true;
            }
            let said = library::describe(code, text.as_deref());
            if library::kind(code) == Kind::Unfit {
                let why = format!("its version doesn't fit ({said}), so Candela doesn't use it until it restarts");
                self.unfit = Some(why.clone());
                return Err(why);
            }
            return Err(format!("listing its devices failed ({said}); Candela lists them again at its next device scan"));
        }
        // Step 2.
        let count = if code == status::NO_DEVICES { 0 } else { self.timed(|lib| lib.count()) };
        if count > MAX_DEVICES {
            tracing::warn!("{DRIVER}: Elgato's driver lists {count} devices; Candela looks at the first {MAX_DEVICES}");
        }
        // Step 3: every device is opened and its record read; only the
        // first-generation Waves are kept.
        let mut kept: Vec<(u32, Model, Record)> = Vec::new();
        for index in 0..count.min(MAX_DEVICES) {
            let mut slot = 0u64;
            let code = self.timed(|lib| lib.open(index, &mut slot));
            if code != status::OK {
                let text = self.text(code);
                tracing::debug!("{DRIVER}: device {index} of Elgato's driver: {}", library::describe(code, text.as_deref()));
                continue;
            }
            // The handle is the slot's low 32 bits (Windows section 3.3).
            let handle = (slot & 0xFFFF_FFFF) as u32;
            let mut raw = [0u8; RECORD_LEN];
            let code = self.timed(|lib| lib.record(handle, &mut raw));
            if code != status::OK {
                let text = self.text(code);
                tracing::debug!("{DRIVER}: record of device {index}: {}", library::describe(code, text.as_deref()));
                self.close(handle);
                continue;
            }
            let record = Record::parse(&raw);
            let Some(model) = record.model() else {
                tracing::info!(
                    "{DRIVER}: Elgato's driver lists {:04X}:{:04X} ({}), which Candela doesn't drive on Windows: closed",
                    record.vid,
                    record.pid,
                    record.product
                );
                self.close(handle);
                continue;
            };
            let instance = self.timed(|lib| lib.instance_id(handle));
            tracing::info!(
                "{DRIVER}: Elgato's driver lists the {} ({:04X}:{:04X}, release {:04X}{})",
                model.name(),
                record.vid,
                record.pid,
                record.bcd(),
                instance.map(|i| format!(", {i}")).unwrap_or_default()
            );
            kept.push((handle, model, record));
        }
        // Step 4: which USB device each one is.
        let pairs = pair(&kept.iter().map(|(_, m, r)| (*m, r.serial())).collect::<Vec<_>>(), usb);
        let mut notes = Vec::new();
        for ((handle, model, record), at) in kept.into_iter().zip(pairs) {
            let Some((u, path)) = at.and_then(|j| usb[j].path.clone().map(|p| (&usb[j], p))) else {
                notes.push(format!(
                    "Elgato {}: Elgato's driver lists it, but Candela can't tell which USB device it is (two \
                     alike without serial numbers?), so it leaves it alone",
                    model.name()
                ));
                self.close(handle);
                continue;
            };
            let serial = record.serial();
            // A device Candela drives: the same model, serial number and USB place.
            if let Some(e) = self.entries.iter_mut().find(|e| {
                e.owned && !e.gone && e.handle.is_none() && e.model == model && e.serial == serial && e.path == path
            }) {
                e.handle = Some(handle);
                e.usb = u.clone();
                continue;
            }
            let id = self.next_id;
            self.next_id += 1;
            self.entries.push(Entry {
                id,
                handle: Some(handle),
                model,
                serial,
                bcd: record.bcd(),
                usb: u.clone(),
                path,
                owned: false,
                gone: false,
                mistakes: Vec::new(),
            });
        }
        // Devices Candela drives that the listing didn't find again.
        for e in &mut self.entries {
            if e.handle.is_none() {
                e.gone = true;
            }
        }
        // A first-generation Wave on USB that the driver didn't list doesn't count
        // as listed, so the next scan lists again (it may have been too early for
        // the driver; Windows section 14, question 20).
        let placed: BTreeSet<String> =
            self.entries.iter().filter(|e| e.handle.is_some()).map(|e| e.path.clone()).collect();
        let mut listed = BTreeSet::new();
        for u in usb {
            match &u.path {
                Some(path) if !placed.contains(path) => {
                    let name = models::opened(VID, u.pid).map_or("Wave", Model::name);
                    notes.push(format!(
                        "Elgato {name}: Elgato's driver doesn't list it (yet); Candela looks again at its next \
                         device scan"
                    ));
                }
                _ => {
                    listed.insert(u.key());
                }
            }
        }
        self.listed = Some(listed);
        Ok(notes)
    }

    /// The listed devices that may be opened: not held, with a handle.
    pub fn offers(&self) -> Vec<Offer> {
        self.entries
            .iter()
            .filter(|e| !e.owned && !e.gone && e.handle.is_some())
            .map(|e| Offer {
                id: e.id,
                model: e.model,
                serial: e.serial.clone(),
                bcd: e.bcd,
                path: e.path.clone(),
                usb: e.usb.clone(),
            })
            .collect()
    }

    /// Takes a device for Candela; false if it was taken meanwhile or is gone.
    pub fn take(&mut self, id: u64) -> bool {
        match self.entries.iter_mut().find(|e| e.id == id && !e.owned && !e.gone && e.handle.is_some()) {
            Some(e) => {
                e.owned = true;
                true
            }
            None => false,
        }
    }

    /// Candela let the device go: its handle is closed (Windows section 7.6), and
    /// the next scan lists the devices again, which finds it again if it is still
    /// there.
    fn release(&mut self, id: u64) {
        let Some(at) = self.entries.iter().position(|e| e.id == id) else { return };
        let entry = self.entries.remove(at);
        if let Some(handle) = entry.handle {
            self.close(handle);
        }
        self.relist = true;
    }

    /// The handle and model of a device whose calls may go out.
    fn usable(&self, id: u64) -> Result<(u32, Model), Fault> {
        if let Some(why) = &self.unfit {
            return Err(Fault::Other(format!("Elgato's driver library: {why}")));
        }
        let entry = self.entries.iter().find(|e| e.id == id).ok_or(Fault::Gone)?;
        match entry.handle {
            Some(handle) if !entry.gone => Ok((handle, entry.model)),
            _ => Err(Fault::Gone),
        }
    }

    /// Whether the device's handle is good (the claim's place, Windows section 3.4).
    pub fn check(&self, id: u64) -> Result<(), Fault> {
        self.usable(id).map(|_| ())
    }

    /// Refuses a call that isn't one of Windows section 6's for the model, or one
    /// the library called a mistake of Candela's.
    fn permit(&self, id: u64, model: Model, call: &Call) -> Result<(), Fault> {
        if !library::allowed(model, call) {
            return Err(Fault::Refused(format!("{call}: not a call Candela makes on the {}", model.name())));
        }
        if self.entries.iter().any(|e| e.id == id && e.mistakes.contains(call)) {
            return Err(Fault::Other(format!(
                "{call}: Elgato's driver called it a mistake before, so Candela doesn't send it again"
            )));
        }
        Ok(())
    }

    /// An audio-control get (Windows section 3.5): what the device answered, as
    /// many bytes as the driver says it moved.
    pub fn get(&mut self, id: u64, call: Call) -> Result<Vec<u8>, Fault> {
        let (handle, model) = self.usable(id)?;
        if call.direction != Direction::Get {
            return Err(Fault::Refused(format!("{call}: does not read")));
        }
        self.permit(id, model, &call)?;
        let mut data = vec![0u8; usize::try_from(call.length).unwrap_or(0)];
        let mut moved = 0u32;
        let code = self.timed(|lib| lib.get(handle, &call, &mut data, &mut moved));
        if code != status::OK {
            return Err(self.failed(id, handle, &call, code));
        }
        let n = usize::try_from(moved).unwrap_or(usize::MAX);
        if n > data.len() {
            return Err(Fault::Other(format!("{call}: Elgato's driver says it read {moved} bytes")));
        }
        data.truncate(n);
        Ok(data)
    }

    /// An audio-control set of the whole block (Windows section 3.5): a count of
    /// bytes other than the block's length is a failed write (section 14,
    /// question 18).
    pub fn set(&mut self, id: u64, call: Call, data: &[u8]) -> Result<(), Fault> {
        let (handle, model) = self.usable(id)?;
        if call.direction != Direction::Set || u32::try_from(data.len()).ok() != Some(call.length) {
            return Err(Fault::Refused(format!("{call}: does not write {} bytes", data.len())));
        }
        self.permit(id, model, &call)?;
        let mut moved = 0u32;
        let code = self.timed(|lib| lib.set(handle, &call, data, &mut moved));
        if code != status::OK {
            return Err(self.failed(id, handle, &call, code));
        }
        if moved != call.length {
            return Err(Fault::Other(format!("Elgato's driver sent {moved} of {} bytes", call.length)));
        }
        Ok(())
    }

    /// What a failed call means (Windows section 5) and what follows from it.
    fn failed(&mut self, id: u64, handle: u32, call: &Call, code: u32) -> Fault {
        let text = self.text(code);
        let said = library::describe(code, text.as_deref());
        match library::kind(code) {
            Kind::Gone => {
                // Closed once, listed again at the next scan, not retried (Windows
                // section 7.5).
                if let Some(e) = self.entries.iter_mut().find(|e| e.id == id) {
                    e.handle = None;
                    e.gone = true;
                }
                self.close(handle);
                self.relist = true;
            }
            Kind::Mistake => {
                tracing::error!("{DRIVER}: {call}: {said}; Candela doesn't send it again");
                if let Some(e) = self.entries.iter_mut().find(|e| e.id == id) {
                    e.mistakes.push(*call);
                }
            }
            Kind::Unfit => {
                tracing::warn!("{DRIVER}: {call}: {said}; Candela stops using Elgato's driver library");
                self.unfit = Some(format!("its version doesn't fit ({said}), so Candela doesn't use it until it restarts"));
                let open: Vec<u32> = self
                    .entries
                    .iter_mut()
                    .filter_map(|e| {
                        e.gone = true;
                        e.handle.take()
                    })
                    .collect();
                for h in open {
                    self.close(h);
                }
            }
            _ => tracing::debug!("{DRIVER}: {call}: {said}"),
        }
        library::fault(code, text.as_deref())
    }
}

/// Which USB device each listed device is (Windows section 7.2 step 4): the one
/// of its model with the same serial number; failing that, the only one of its
/// model left on either side, unless their serial numbers differ. `None` where
/// it can't be told (Windows section 14, question 21).
pub fn pair(listed: &[(Model, Option<String>)], usb: &[UsbDevice]) -> Vec<Option<usize>> {
    let mut out: Vec<Option<usize>> = vec![None; listed.len()];
    let mut used = vec![false; usb.len()];
    for (i, (model, serial)) in listed.iter().enumerate() {
        let Some(serial) = serial else { continue };
        let twins = listed.iter().filter(|(m, s)| m == model && s.as_ref() == Some(serial)).count();
        let hits: Vec<usize> =
            (0..usb.len()).filter(|&j| usb[j].pid == model.pid() && usb[j].serial.as_ref() == Some(serial)).collect();
        if twins == 1
            && let &[j] = hits.as_slice()
            && !used[j]
        {
            out[i] = Some(j);
            used[j] = true;
        }
    }
    for (i, (model, serial)) in listed.iter().enumerate() {
        if out[i].is_some() {
            continue;
        }
        let left = (0..listed.len()).filter(|&k| out[k].is_none() && listed[k].0 == *model).count();
        let free: Vec<usize> = (0..usb.len()).filter(|&j| !used[j] && usb[j].pid == model.pid()).collect();
        if left == 1
            && let &[j] = free.as_slice()
            && (serial.is_none() || usb[j].serial.is_none() || *serial == usb[j].serial)
        {
            out[i] = Some(j);
            used[j] = true;
        }
    }
    out
}

/// The link of one device: its requests go to the library's thread.
pub struct LibLink {
    driver: Arc<Driver>,
    id: u64,
}

impl LibLink {
    /// A link to a listed device the test took, without a device around it.
    #[cfg(test)]
    pub fn for_tests(driver: Arc<Driver>, id: u64) -> Self {
        Self { driver, id }
    }
}

impl Link for LibLink {
    /// There is no claim on Windows: the handle from the listing takes its place
    /// (Windows section 3.4). Succeeds while it is good; nothing is sent.
    fn claim(&mut self) -> Result<(), Fault> {
        let id = self.id;
        self.driver.run(move |pool| pool.check(id))?
    }

    /// Nothing to let go: a handle keeps no other program out (the driver serves
    /// several, Windows section 12), and a new one only comes from a listing, so
    /// it stays open until Candela lets the device go for good (dropping this;
    /// Windows section 14, question 22).
    fn release(&mut self) {}

    fn read(&mut self, setup: &Setup) -> Result<Vec<u8>, Fault> {
        if !setup.reads() {
            return Err(Fault::Refused(format!("{setup}: does not read")));
        }
        let call = Call::of(setup)?;
        let id = self.id;
        self.driver.run(move |pool| pool.get(id, call))?
    }

    fn write(&mut self, setup: &Setup, data: &[u8]) -> Result<(), Fault> {
        if setup.reads() || data.len() != usize::from(setup.length) {
            return Err(Fault::Refused(format!("{setup}: does not write {} bytes", data.len())));
        }
        let call = Call::of(setup)?;
        let (id, data) = (self.id, data.to_vec());
        self.driver.run(move |pool| pool.set(id, call, &data))?
    }
}

impl Drop for LibLink {
    fn drop(&mut self) {
        let id = self.id;
        self.driver.post(move |pool| pool.release(id));
    }
}

/// Looks for Wave devices through Elgato's library and opens those `wanted` takes
/// (by place and ids). `usb`: the USB devices with Elgato's vendor id, as Windows
/// lists them; `load` finds the library, and is called only when a
/// first-generation Wave is among them.
pub fn detect(
    usb: &[UsbDevice],
    load: &dyn Fn() -> Loaded,
    wanted: &dyn Fn(&str, (u16, u16)) -> bool,
    timing: Timing,
) -> Detected {
    let mut out = Detected::default();
    let mut waves = Vec::new();
    for u in usb {
        let Some(model) = models::opened(VID, u.pid) else { continue };
        match &u.path {
            Some(path) if model.on_windows() => {
                out.present.push(path.clone());
                waves.push(model);
            }
            _ => out.notes.push(format!("Elgato {}: {LINUX_ONLY}.", model.name())),
        }
    }
    if waves.is_empty() {
        return out;
    }
    let driver = match load() {
        Loaded::Ready(driver) => driver,
        Loaded::Missing => {
            out.notes.extend(waves.iter().map(|m| format!("Elgato {}: {NEEDS_DRIVER}.", m.name())));
            return out;
        }
        Loaded::Failed(why) => {
            out.notes.extend(waves.iter().map(|m| {
                format!(
                    "Elgato {}: Elgato's driver library couldn't be loaded ({why}); Candela tries again at its \
                     next device scan.",
                    m.name()
                )
            }));
            return out;
        }
        Loaded::Unusable(why) => {
            out.notes.extend(waves.iter().map(|m| {
                format!("Elgato {}: Candela doesn't use Elgato's driver library: {why}.", m.name())
            }));
            return out;
        }
    };
    let list = usb.to_vec();
    match driver.run(move |pool| pool.list_if_due(&list)) {
        Ok(Ok(notes)) => out.notes.extend(notes),
        Ok(Err(why)) => {
            out.notes.push(format!("Elgato's driver library: {why}."));
            return out;
        }
        Err(fault) => {
            out.notes.push(format!("Elgato's driver library: {fault}."));
            return out;
        }
    }
    let offers = match driver.run(|pool| pool.offers()) {
        Ok(offers) => offers,
        Err(fault) => {
            out.notes.push(format!("Elgato's driver library: {fault}."));
            return out;
        }
    };
    let mut chosen = Vec::new();
    for offer in offers {
        if given_up(&offer.usb.address) {
            out.notes.push(format!("Elgato {}: {UNPLUG}.", offer.model.name()));
        } else if wanted(&offer.path, (VID, offer.model.pid())) {
            chosen.push(offer);
        }
    }
    if chosen.is_empty() {
        return out;
    }
    let ids: Vec<u64> = chosen.iter().map(|o| o.id).collect();
    let taken = match driver.run(move |pool| ids.into_iter().filter(|&id| pool.take(id)).collect::<Vec<u64>>()) {
        Ok(taken) => taken,
        Err(fault) => {
            out.notes.push(format!("Elgato's driver library: {fault}."));
            return out;
        }
    };
    for offer in chosen.into_iter().filter(|o| taken.contains(&o.id)) {
        let link = LibLink { driver: driver.clone(), id: offer.id };
        let info = device_info(offer.model, offer.serial.as_deref(), &offer.usb.place);
        let place = Some(offer.usb.address.clone());
        let device = WaveDevice::open(offer.model, info, Box::new(link), offer.bcd, place, timing);
        out.devices.push(Found { path: offer.path, ids: (VID, offer.model.pid()), device: Box::new(device) });
    }
    out
}
