//! The capture plugin's threads (Windows), started at locking and stopped and
//! joined at unlocking (section 6.3); never at Initialize, so an instance made
//! only to list the effects starts none. The playback plugin (`render.rs`) has
//! only a settings thread, which shares this one's loop ([`watch`]), its
//! registry and event helpers and its status writing:
//!
//! - **The worker** runs the effects on what the processing call hands it
//!   (`pipe::Back`). The description gives no priority for such a thread (only
//!   Windows 11's real-time work queue, through the version 3 init structure, which
//!   this plugin doesn't receive): it runs at the highest priority of the normal
//!   range, never at a real-time one, so a slow machine falls back to the dry
//!   sound rather than starving the engine (open question 14 in the description).
//!   The processing call can't wake it (no system calls), so it looks every
//!   millisecond, on a high-resolution waitable timer.
//! - **The settings thread** opens the `Settings` key with query and notify access,
//!   asks Windows to signal it at the next change (Reg Notify Change Key Value,
//!   asynchronous, asked again after every signal), and only then reads the
//!   microphone's value and hands new settings to the effects through their
//!   `Handle`s (which loads DeepFilterNet here, never on the worker): a change
//!   written meanwhile signals. It reads the value again every 10 seconds
//!   whatever was signalled. If the key can't be opened it
//!   tries again every 2 seconds and the effects keep their last settings (Off
//!   until they have any). It also writes the status, at most once a second and at
//!   least every 10 seconds, and once more when it stops.
//! - **The watch** (on the settings thread, about once a second): whether noise
//!   removal that is on really works (`candela_micfx::NoiseWatch`, one per
//!   effects channel). A remover that stopped working is rebuilt there and handed
//!   over; effects that failed (the pipe passes the dry sound), or that get no
//!   sound while the processing call has some, are rebuilt whole with the
//!   settings they had and sent to the worker, which takes them in place of the
//!   old ones and goes on from the newest sound (`pipe::Back::recover`).
//!   Restarts wait for each other (2 seconds, doubling to a minute); the status
//!   reports what the watch found and the last restart with its reason.

use crate::effects::{noise_word, settings_from};
use crate::ids::{Flow, MAX_SETTINGS_BYTES, MixStatus, NoiseHealth, Slot, Status};
use crate::mixin::Shared as MixShared;
use crate::pipe::{Back, EFFECT_CHANNELS, Front, Layout, MAX_BLOCK_FRAMES, MAX_CHANNELS, Shared, Step, pipe};
use candela_micfx::{Action, Engine, Handle, Health, MAX_RATE, MIN_RATE, NoiseReport, NoiseWatch, Settings};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WIN32_ERROR};
use windows::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, KEY_NOTIFY, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_NOTIFY_CHANGE_LAST_SET, REG_SAM_FLAGS, REG_SZ,
    REG_VALUE_TYPE, RegCloseKey, RegNotifyChangeKeyValue, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateEventW, CreateWaitableTimerExW, GetCurrentThread, SetEvent, SetThreadPriority,
    SetWaitableTimer, THREAD_PRIORITY_HIGHEST, TIMER_ALL_ACCESS, WaitForMultipleObjects, WaitForSingleObject,
};
use windows::core::{HSTRING, PCWSTR};

/// Threads of the plugin's own that still run: the DLL may not unload before
/// they have ended (Dll Can Unload Now).
pub static THREADS: AtomicUsize = AtomicUsize::new(0);

/// The longest the status goes unwritten while locked, and the least time
/// between two writes when it changes.
pub(crate) const QUIET: Duration = Duration::from_secs(10);
pub(crate) const GAP: Duration = Duration::from_secs(1);
/// How long the settings thread waits before opening the `Settings` key again.
const RETRY: Duration = Duration::from_secs(2);

/// Counts a thread of the plugin's while it lives (made before it starts, ended
/// with it).
pub(crate) struct Counted;

impl Counted {
    pub(crate) fn new() -> Counted {
        THREADS.fetch_add(1, Ordering::SeqCst);
        Counted
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        THREADS.fetch_sub(1, Ordering::SeqCst);
    }
}

/// An event, closed when dropped.
pub(crate) struct Event(HANDLE);

// SAFETY: an event handle may be used and closed from any thread.
unsafe impl Send for Event {}
// SAFETY: as above; setting and waiting are thread-safe calls.
unsafe impl Sync for Event {}

impl Event {
    pub(crate) fn new(manual_reset: bool) -> Option<Event> {
        // SAFETY: an unnamed event with default security.
        unsafe { CreateEventW(None, manual_reset, false, PCWSTR::null()) }.ok().map(Event)
    }

    fn set(&self) {
        // SAFETY: our own open event.
        unsafe {
            let _ = SetEvent(self.0);
        }
    }

    /// Waits up to `ms` milliseconds for the event; whether it came.
    pub(crate) fn wait(&self, ms: u32) -> bool {
        // SAFETY: our own open event.
        unsafe { WaitForSingleObject(self.0, ms) == WAIT_OBJECT_0 }
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: closed once, here.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// An open registry key, closed when dropped.
pub(crate) struct Key(HKEY);

// SAFETY: a registry key handle may be used from any thread.
unsafe impl Send for Key {}

impl Key {
    pub(crate) fn open(path: &str, access: REG_SAM_FLAGS) -> Option<Key> {
        let mut key = HKEY::default();
        // SAFETY: a path and an out handle of ours.
        let opened = unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, &HSTRING::from(path), None, access, &mut key) };
        opened.is_ok().then_some(Key(key))
    }

    /// Value `name` as text, `Ok(None)` when there is none.
    pub(crate) fn text(&self, name: &str) -> Result<Option<String>, String> {
        let name = HSTRING::from(name);
        let mut kind = REG_VALUE_TYPE::default();
        let mut len = 0u32;
        // SAFETY: asks for the type and size only.
        let sized = unsafe { RegQueryValueExW(self.0, &name, None, Some(&mut kind), None, Some(&mut len)) };
        if sized == WIN32_ERROR(2) {
            return Ok(None);
        }
        sized.ok().map_err(|e| e.message())?;
        if kind != REG_SZ {
            return Err("the settings value isn't text".to_string());
        }
        if len as usize > MAX_SETTINGS_BYTES * 2 {
            return Err(format!("the settings value is too long ({len} bytes)"));
        }
        let mut buf = vec![0u16; (len as usize).div_ceil(2) + 1];
        let mut got = (buf.len() * 2) as u32;
        // SAFETY: a buffer of `got` bytes.
        let read = unsafe { RegQueryValueExW(self.0, &name, None, Some(&mut kind), Some(buf.as_mut_ptr().cast()), Some(&mut got)) };
        read.ok().map_err(|e| e.message())?;
        let units = buf.get(..(got as usize / 2).min(buf.len())).unwrap_or_default();
        let end = units.iter().position(|u| *u == 0).unwrap_or(units.len());
        let text = String::from_utf16(units.get(..end).unwrap_or_default()).map_err(|_| "the settings value isn't text".to_string())?;
        Ok(Some(text))
    }

    /// Asks Windows to signal `event` at the next change of a value in the key.
    fn notify(&self, event: &Event) -> bool {
        // SAFETY: our own key and event; asynchronous, from a thread that lives on.
        unsafe { RegNotifyChangeKeyValue(self.0, false, REG_NOTIFY_CHANGE_LAST_SET, Some(event.0), true) }.is_ok()
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: closed once, here.
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

pub(crate) fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Writes `status` as the device's value in `flow`'s `Status` key (set-value
/// access is all the plugin has there).
pub(crate) fn write_status(flow: Flow, status: &Status) {
    if status.endpoint.is_empty() {
        return;
    }
    let Some(key) = Key::open(flow.status_key(), KEY_SET_VALUE) else {
        return;
    };
    let text: Vec<u16> = status.to_json().encode_utf16().chain([0]).collect();
    let bytes: Vec<u8> = text.iter().flat_map(|u| u.to_le_bytes()).collect();
    // SAFETY: our own key, a name and the bytes of a terminated UTF-16 text.
    unsafe {
        let _ = RegSetValueExW(key.0, &HSTRING::from(status.endpoint.as_str()), None, REG_SZ, Some(&bytes));
    }
}

/// What a lock is for, and what the status names.
#[derive(Clone, Debug)]
pub struct Info {
    pub flow: Flow,
    pub slot: Slot,
    /// The endpoint GUID in braces ("" if the engine didn't give it).
    pub endpoint: String,
    pub rate: u32,
    pub channels: u32,
    pub max_frames: u32,
    pub locks: u64,
}

impl Info {
    pub(crate) fn status(&self, state: &str) -> Status {
        Status {
            plugin: env!("CARGO_PKG_VERSION").to_string(),
            endpoint: self.endpoint.clone(),
            slot: self.slot,
            state: state.to_string(),
            sample_format: if self.rate > 0 { "float32".to_string() } else { String::new() },
            rate: self.rate,
            channels: self.channels,
            latency_ms: 0.0,
            fallbacks: 0,
            blocks: 0,
            streams: 0,
            noise: "off".to_string(),
            locks: self.locks,
            last_block_ms: 0,
            written_ms: now_ms(),
            error: String::new(),
            input_peak_db: None,
            input_gain_db: None,
            clipped: 0,
            clipped_ms: 0,
            mix: MixStatus::default(),
            noise_health: NoiseHealth::default(),
        }
    }
}

/// Reports an instance initialized for a stream (from Initialize, before any
/// lock): what the setup's verification waits for.
pub fn report_initialized(flow: Flow, slot: Slot, endpoint: &str, locks: u64) {
    let info = Info { flow, slot, endpoint: endpoint.to_string(), rate: 0, channels: 0, max_frames: 0, locks };
    write_status(flow, &info.status("initialized"));
}

/// The threads of one lock. Dropping it stops and joins them.
pub struct Host {
    stop: Arc<AtomicBool>,
    wake: Option<Arc<Event>>,
    threads: Vec<JoinHandle<()>>,
}

impl Host {
    /// Starts one more thread of the lock's: `run` gets the stop flag and the
    /// event that wakes it to stop.
    pub(crate) fn spawn(&mut self, name: &str, run: impl FnOnce(&AtomicBool, Option<&Event>) + Send + 'static) {
        let (stop, wake) = (Arc::clone(&self.stop), self.wake.clone());
        let counted = Counted::new();
        let started = std::thread::Builder::new().name(name.into()).spawn(move || {
            let _counted = counted;
            run(&stop, wake.as_deref());
        });
        if let Ok(t) = started {
            self.threads.push(t);
        }
    }

    /// Stops the threads and waits for them (the settings thread writes the last
    /// status first).
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(w) = &self.wake {
            w.set();
        }
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.stop();
    }
}

/// No threads: for an instance made only to list the effects.
pub fn idle() -> Host {
    Host { stop: Arc::new(AtomicBool::new(false)), wake: None, threads: Vec::new() }
}

/// A lock's settings thread alone (the playback plugin's): `run` gets the stop
/// flag and the event that wakes it to stop.
pub(crate) fn settings_thread(name: &str, run: impl FnOnce(&AtomicBool, Option<&Event>) + Send + 'static) -> Host {
    let stop = Arc::new(AtomicBool::new(false));
    let wake = Event::new(true).map(Arc::new);
    let mut host = Host { stop: Arc::clone(&stop), wake: wake.clone(), threads: Vec::new() };
    let counted = Counted::new();
    let started = std::thread::Builder::new().name(name.into()).spawn(move || {
        let _counted = counted;
        run(&stop, wake.as_deref());
    });
    if let Ok(t) = started {
        host.threads.push(t);
    }
    host
}

/// Starts the threads for a lock: the processing call's end of the pipe (`None`:
/// the format is one the effects can't take, and the sound passes untouched,
/// without delay) and the threads; with `mix`, the stream mix's thread too
/// (`mixmap.rs`), whose state the status reports.
pub fn start(info: Info, mix: Option<Arc<MixShared>>) -> (Option<Front>, Host) {
    let stop = Arc::new(AtomicBool::new(false));
    let wake = Event::new(true).map(Arc::new);
    let mut host = Host { stop: Arc::clone(&stop), wake: wake.clone(), threads: Vec::new() };
    let channels = info.channels as usize;
    let mut why = None;
    let mut front = None;
    let mut handles = Vec::new();
    let mut renew = None;
    let mut latency_ms = 0.0;
    if !(MIN_RATE..=MAX_RATE).contains(&info.rate) {
        why = Some(format!("the effects don't run at {} Hz, so the sound passes untouched", info.rate));
    } else if channels > MAX_CHANNELS {
        why = Some(format!("the microphone has {channels} channels, more than the effects take, so the sound passes untouched"));
    } else if info.max_frames > MAX_BLOCK_FRAMES {
        why = Some(format!(
            "the audio engine asks for blocks of {} frames, more than the effects take ({MAX_BLOCK_FRAMES}), so the sound passes untouched",
            info.max_frames
        ));
    } else {
        let mut engines = Vec::new();
        for _ in 0..channels.min(EFFECT_CHANNELS) {
            match Engine::new(info.rate, &Settings::off()) {
                Ok((e, h)) => {
                    engines.push(e);
                    handles.push(h);
                }
                Err(e) => {
                    why = Some(format!("the effects didn't start ({e:?}), so the sound passes untouched"));
                    break;
                }
            }
        }
        if why.is_none() {
            let layout = Layout {
                rate: info.rate,
                channels,
                max_frames: info.max_frames as usize,
                engine_latency: Engine::latency_at(info.rate),
            };
            let (f, back) = pipe(layout);
            let counted = Counted::new();
            let stop = Arc::clone(&stop);
            let (to_worker, fresh) = channel();
            let started = std::thread::Builder::new().name("candela-apo effects".into()).spawn(move || {
                let _counted = counted;
                work(back, engines, &fresh, &stop);
            });
            match started {
                Ok(t) => {
                    host.threads.push(t);
                    latency_ms = layout.total_latency() as f64 * 1000.0 / f64::from(info.rate);
                    front = Some(f);
                    renew = Some(to_worker);
                }
                Err(e) => why = Some(format!("the effects' thread didn't start ({e}), so the sound passes untouched")),
            }
        }
    }
    let shared = front.as_ref().map(|f: &Front| Arc::clone(f.shared()));
    if why.is_some() {
        handles.clear();
    }
    if let Some(m) = &mix {
        crate::mixmap::spawn(&mut host, Arc::clone(m), info.endpoint.clone(), info.rate, info.channels);
    }
    let counted = Counted::new();
    let report = Report { mix, ..Report::new(info, shared, why, latency_ms) };
    let started = std::thread::Builder::new().name("candela-apo settings".into()).spawn(move || {
        let _counted = counted;
        let endpoint = report.info.endpoint.clone();
        let watches = vec![NoiseWatch::new(); handles.len()];
        let mut mic = Microphone { report, handles, watches, renew, settings: Settings::off(), blocks_seen: 0, checked: None };
        watch(&mut mic, Flow::Capture, &endpoint, None, &stop, wake.as_deref());
    });
    if let Ok(t) = started {
        host.threads.push(t);
    }
    (front, host)
}

/// The worker: runs the effects on what came in, then looks again a millisecond
/// later, until told to stop. New effects from the settings thread (the watch's
/// rebuild) take the old ones' place, which are dropped here, never in the
/// processing call; after a failure it waits for them, the processing call
/// passing the dry sound meanwhile.
fn work(mut back: Back, mut engines: Vec<Engine>, fresh: &Receiver<Vec<Engine>>, stop: &AtomicBool) {
    // SAFETY: this thread's own pseudo handle.
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
    }
    // SAFETY: an unnamed timer with default security.
    let timer = unsafe { CreateWaitableTimerExW(None, PCWSTR::null(), CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0) }
        .ok()
        .map(Event);
    while !stop.load(Ordering::Acquire) {
        if let Ok(new) = fresh.try_recv() {
            engines = new;
            back.recover();
        }
        match back.step(&mut engines) {
            Step::Worked(_) => {}
            // Failed: the processing call passes the dry sound until new effects
            // come.
            Step::Idle | Step::Failed => pause(timer.as_ref()),
        }
    }
}

/// About a millisecond.
fn pause(timer: Option<&Event>) {
    let due = -10_000i64;
    let waited = timer.is_some_and(|t| {
        // SAFETY: our own timer, set once, relative, without a callback.
        unsafe { SetWaitableTimer(t.0, &due, 0, None, None, false).is_ok() && WaitForSingleObject(t.0, 20) == WAIT_OBJECT_0 }
    });
    if !waited {
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// The status as the settings thread keeps it.
struct Report {
    info: Info,
    shared: Option<Arc<Shared>>,
    /// Why the sound passes untouched, if it does.
    why: Option<String>,
    latency_ms: f64,
    noise: &'static str,
    /// The last problem with the settings.
    error: Option<String>,
    blocks: u64,
    last_block_ms: u64,
    /// The input's loudest sample since the last write, and its samples at full
    /// scale since the lock and when the last came.
    peak: f32,
    clipped: u64,
    clipped_ms: u64,
    /// The input gain the effects run now, in dB (`None` before the first
    /// block).
    gain_db: Option<f32>,
    last_write: Option<Instant>,
    last_seen: String,
    /// The stream mix's state, on a microphone.
    mix: Option<Arc<MixShared>>,
    /// What the watch found about noise removal.
    health: NoiseHealth,
}

impl Report {
    fn new(info: Info, shared: Option<Arc<Shared>>, why: Option<String>, latency_ms: f64) -> Report {
        Report {
            info,
            shared,
            why,
            latency_ms,
            noise: "off",
            error: None,
            blocks: 0,
            last_block_ms: 0,
            peak: 0.0,
            clipped: 0,
            clipped_ms: 0,
            gain_db: None,
            last_write: None,
            last_seen: String::new(),
            mix: None,
            health: NoiseHealth::default(),
        }
    }

    /// Takes in the effects' input meters (one engine for each stream the lock
    /// runs): the loudest peak, the clipped samples of all, and the first's
    /// input gain.
    fn meter(&mut self, handles: &[Handle]) {
        let mut clipped = 0;
        for (i, h) in handles.iter().enumerate() {
            let m = h.input_meter();
            if m.peak.is_finite() {
                self.peak = self.peak.max(m.peak);
            }
            if i == 0 && m.gain_db.is_finite() {
                self.gain_db = Some(m.gain_db);
            }
            clipped += m.clipped;
        }
        if clipped > self.clipped {
            self.clipped_ms = now_ms();
        }
        self.clipped = clipped;
    }

    /// The stream mix's part of the status.
    fn mix(&self) -> MixStatus {
        let Some(m) = &self.mix else {
            return MixStatus::default();
        };
        let (route, error) = m.reach();
        MixStatus {
            route: route.to_string(),
            error,
            mixing: m.mixing.load(Ordering::Relaxed),
            underruns: m.underruns.load(Ordering::Relaxed),
            jumps: m.jumps.load(Ordering::Relaxed),
            engine: m.engine(),
        }
    }

    fn status(&self, stopped: bool) -> Status {
        let failed = self.shared.as_ref().is_some_and(|s| s.failed.load(Ordering::Acquire));
        let state = match (stopped, failed || self.why.is_some()) {
            (true, _) => "stopped",
            (false, true) => "passthrough",
            (false, false) => "processing",
        };
        let error = match (&self.why, failed) {
            (Some(why), _) => why.clone(),
            (None, true) => "the effects failed, so the sound passes untouched while they restart".to_string(),
            (None, false) => self.error.clone().unwrap_or_default(),
        };
        Status {
            latency_ms: self.latency_ms,
            fallbacks: self.shared.as_ref().map_or(0, |s| s.fallbacks.load(Ordering::Relaxed)),
            noise: self.noise.to_string(),
            last_block_ms: self.last_block_ms,
            error,
            input_peak_db: (self.peak > 0.0).then(|| 20.0 * f64::from(self.peak).log10()),
            input_gain_db: self.gain_db.map(f64::from),
            clipped: self.clipped,
            clipped_ms: self.clipped_ms,
            mix: self.mix(),
            noise_health: self.health.clone(),
            streams: if stopped { 0 } else { crate::streams::count(self.info.flow, self.info.slot, &self.info.endpoint) },
            ..self.info.status(state)
        }
    }

    /// Writes the status when due: `force`, or changed and a second since the
    /// last write, or 10 seconds since it. An instance that stops while others
    /// of its slot still run on the device (the stream slot, one per app)
    /// leaves the status to them: they write their count within a second.
    fn write(&mut self, force: bool, stopped: bool) {
        if stopped && crate::streams::count(self.info.flow, self.info.slot, &self.info.endpoint) > 1 {
            return;
        }
        if let Some(s) = &self.shared {
            let blocks = s.blocks.load(Ordering::Relaxed);
            if blocks != self.blocks {
                self.blocks = blocks;
                self.last_block_ms = now_ms();
            }
        }
        let status = self.status(stopped);
        let seen = Status { written_ms: 0, last_block_ms: 0, ..status.clone() }.to_json();
        let since = self.last_write.map(|t| t.elapsed());
        let due = force || since.is_none_or(|d| d >= QUIET) || (seen != self.last_seen && since.is_some_and(|d| d >= GAP));
        if due {
            write_status(self.info.flow, &status);
            self.last_write = Some(Instant::now());
            self.last_seen = seen;
            self.peak = 0.0;
        }
    }
}

/// A microphone's settings thread's charge: its status, its effects' handles
/// and their watches, the way to the worker for new effects, and the settings
/// the effects run.
struct Microphone {
    report: Report,
    handles: Vec<Handle>,
    watches: Vec<NoiseWatch>,
    renew: Option<Sender<Vec<Engine>>>,
    settings: Settings,
    /// The processing call's blocks at the last check: sound is due while they
    /// go up.
    blocks_seen: u64,
    checked: Option<Instant>,
}

impl Microphone {
    /// Asks the watches (at most once a second) and does what they say:
    /// rebuilds the effects when they failed or get no sound.
    fn check(&mut self) {
        if self.handles.is_empty() || self.checked.is_some_and(|t| t.elapsed() < GAP) {
            return;
        }
        self.checked = Some(Instant::now());
        let now = now_ms();
        let Some(shared) = self.report.shared.clone() else { return };
        let blocks = shared.blocks.load(Ordering::Relaxed);
        let audio_due = blocks != self.blocks_seen;
        self.blocks_seen = blocks;
        let mut rebuild = false;
        if shared.failed.load(Ordering::Acquire) {
            rebuild = self.watches.first_mut().is_some_and(|w| w.engine_failed(now));
        } else {
            for (w, h) in self.watches.iter_mut().zip(self.handles.iter_mut()) {
                rebuild |= w.check(h, now, audio_due).1 == Action::RebuildEngine;
            }
        }
        if rebuild {
            self.rebuild();
        }
        self.report.health = health(&self.watches);
        self.report.noise = self.handles.first().map_or("off", |h| noise_word(h.status().noise));
    }

    /// New effects with the settings they run, to the worker; their handles
    /// take the old ones' place.
    fn rebuild(&mut self) {
        let Some(renew) = &self.renew else { return };
        let rate = self.report.info.rate;
        let mut engines = Vec::new();
        let mut handles = Vec::new();
        for _ in 0..self.handles.len() {
            match Engine::new(rate, &self.settings) {
                Ok((e, h)) => {
                    engines.push(e);
                    handles.push(h);
                }
                Err(_) => return,
            }
        }
        if renew.send(engines).is_ok() {
            self.handles = handles;
            for w in &mut self.watches {
                w.engine_replaced();
            }
        }
    }
}

/// The watches' findings as the status has them: the first that doesn't work
/// (else the first), every restart, and the last of them.
fn health(watches: &[NoiseWatch]) -> NoiseHealth {
    let reports: Vec<NoiseReport> = watches.iter().map(NoiseWatch::report).collect();
    let Some(shown) = reports.iter().find(|r| r.health == Health::NotWorking).or(reports.first()) else {
        return NoiseHealth::default();
    };
    let last = reports.iter().filter_map(|r| r.last_restart).max_by_key(|r| r.at_ms);
    NoiseHealth {
        state: shown.health.id().to_string(),
        problem: shown.problem.map(|p| p.id().to_string()).unwrap_or_default(),
        restarts: reports.iter().map(|r| u64::from(r.restarts)).sum(),
        restart_ms: last.map_or(0, |l| l.at_ms),
        restart_problem: last.map(|l| l.problem.id().to_string()).unwrap_or_default(),
    }
}

impl Watched for Microphone {
    fn wants_settings(&self) -> bool {
        !self.handles.is_empty()
    }

    fn apply(&mut self, value: Value) {
        if let Some(settings) = apply(&mut self.report, &mut self.handles, value) {
            self.settings = settings;
        }
    }

    fn write(&mut self, force: bool, stopped: bool) {
        if !stopped {
            self.check();
        }
        self.report.meter(&self.handles);
        self.report.write(force, stopped);
    }
}

/// A device's value in its flow's `Settings` key as read: `Ok(None)` when there
/// is none, the problem in words when it can't be read.
pub(crate) type Value = Result<Option<String>, String>;

/// What a settings thread looks after: one device's value in its flow's
/// `Settings` key, and its status.
pub(crate) trait Watched {
    /// Whether there is anything to hand settings to.
    fn wants_settings(&self) -> bool;
    /// Takes in the device's value as read.
    fn apply(&mut self, value: Value);
    /// Writes the status when due: `force`, or as the plugin's rules say.
    fn write(&mut self, force: bool, stopped: bool);
}

/// Hands the microphone's settings value to the effects: Off without one; the
/// last good settings stay when it can't be read. The settings handed over.
fn apply(report: &mut Report, handles: &mut [Handle], value: Result<Option<String>, String>) -> Option<Settings> {
    let settings = match value {
        Ok(None) => Ok(Settings::off()),
        Ok(Some(text)) => settings_from(&text, &report.info.endpoint),
        Err(e) => Err(e),
    };
    let applied = match settings {
        Ok(settings) => {
            for h in handles.iter_mut() {
                h.set(&settings);
            }
            report.error = None;
            Some(settings)
        }
        Err(e) => {
            report.error = Some(format!("the settings couldn't be read ({e}); the last ones stay"));
            None
        }
    };
    report.noise = handles.first().map_or("off", |h| noise_word(h.status().noise));
    applied
}

/// Reads the device's value and hands it to `w` if it isn't the one last taken
/// in.
fn take_in(w: &mut impl Watched, key: &Key, endpoint: &str, applied: &mut Option<Value>) {
    let value = key.text(endpoint);
    if applied.as_ref() != Some(&value) {
        w.apply(value.clone());
        *applied = Some(value);
        w.write(false, false);
    }
}

/// A settings thread (see the module's notes): the value named `endpoint` in
/// `flow`'s `Settings` key, taken in by `w` at every change (`applied`: what the
/// lock already took in), and the status written while it waits.
pub(crate) fn watch(
    w: &mut impl Watched,
    flow: Flow,
    endpoint: &str,
    mut applied: Option<Value>,
    stop: &AtomicBool,
    wake: Option<&Event>,
) {
    w.write(true, false);
    let changed = Event::new(false);
    let mut key: Option<Key> = None;
    'outer: while !stop.load(Ordering::SeqCst) {
        if key.is_none() && w.wants_settings() {
            key = Key::open(flow.settings_key(), KEY_QUERY_VALUE | KEY_NOTIFY);
        }
        let mut armed = false;
        if let Some(k) = &key {
            // The notification first, the value after it: a change written while
            // the value is read or taken in (loading a noise remover takes a
            // moment) still signals, and the next turn reads it.
            armed = changed.as_ref().is_some_and(|c| k.notify(c));
            take_in(w, k, endpoint, &mut applied);
            if !armed {
                key = None;
            }
        }
        let started = Instant::now();
        let mut read_at = started;
        loop {
            if stop.load(Ordering::SeqCst) {
                break 'outer;
            }
            let mut events = Vec::with_capacity(2);
            if let Some(w) = wake {
                events.push(w.0);
            }
            if armed && let Some(c) = &changed {
                events.push(c.0);
            }
            let waited = if events.is_empty() {
                std::thread::sleep(Duration::from_millis(200));
                None
            } else {
                // SAFETY: open events of ours.
                Some(unsafe { WaitForMultipleObjects(&events, false, 1000) })
            };
            match waited {
                Some(w) if ((w.0 - WAIT_OBJECT_0.0) as usize) < events.len() => {
                    // The stop event, or a change: look again.
                    if stop.load(Ordering::SeqCst) {
                        break 'outer;
                    }
                    if armed {
                        break;
                    }
                }
                _ => {}
            }
            w.write(false, false);
            // A change whose signal never came is still found here, every 10
            // seconds (the notification stays as it is: asking again while one
            // waits would leave a second one behind).
            if armed && read_at.elapsed() >= QUIET {
                if let Some(k) = &key {
                    take_in(w, k, endpoint, &mut applied);
                }
                read_at = Instant::now();
            }
            if !armed && started.elapsed() >= RETRY {
                break;
            }
        }
    }
    w.write(true, true);
}
