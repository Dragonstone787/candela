//! Which processes are running, for adapters with a `process` filter and for
//! automatic profile switching.
//!
//! A background thread refreshes the process list (names only) every `interval`,
//! but only while someone has asked within the last [`IDLE_AFTER`]; otherwise it
//! sleeps. The thread holds only a `Weak` reference and ends once the watcher is
//! dropped.
//!
//! The list never touches a process: anti-cheat systems watch for programs that
//! open handles to the game. On Windows it comes from one
//! `NtQuerySystemInformation(SystemProcessInformation)` call, the snapshot that
//! Toolhelp and the Task Manager are built on, which names every process with its
//! session without opening any. Games count as running only in this user's
//! session (another account's game on the same PC switches nothing). On Linux
//! the list comes from `/proc`, which needs no handles either, and a process
//! already known is read again only now and then (see `Reader`). A Windows
//! program run by Wine or Proton is known there by the first word of its command
//! line too (`/proc/<pid>/cmdline`): its process name may be a thread's
//! ("GameThread") and its file is Wine's. Elsewhere `sysinfo` reads the list.
//!
//! Each new list that differs from the last counts ([`ProcessWatcher::changes`]) and
//! is told to whoever asked for it ([`ProcessWatcher::on_change`]): the automatic
//! profiles look at their rules then, not up to one more interval later.
//!
//! [`ProcessWatcher::named`] also says where a program runs from, for those of
//! the names one asks for only. On Windows that is one
//! `NtQuerySystemInformation(SystemProcessIdInformation)` call for each new
//! process, which takes its number and answers with the path: no handle either.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::thread::Thread;
use std::time::{Duration, Instant};
use std::thread::JoinHandle;

/// The list stops refreshing when nobody has asked for this long.
const IDLE_AFTER: Duration = Duration::from_secs(10);

/// Longest the background thread sleeps between checks for being dropped.
const MAX_NAP: Duration = Duration::from_secs(1);

/// Linux truncates process names (`/proc/<pid>/stat`) to this many bytes.
#[cfg(target_os = "linux")]
const COMM_LEN: usize = 15;

/// Tracks which processes are running. The list is refreshed on a background
/// thread, and only while someone has asked recently, so it costs nothing unused.
pub struct ProcessWatcher {
    interval: Duration,
    state: Mutex<WatchState>,
    /// The paths asked for on Windows, by process number and name, while it runs.
    paths: Mutex<BTreeMap<(u32, String), String>>,
    thread: OnceLock<Thread>,
    /// How many times the list was new (see [`ProcessWatcher::changes`]).
    changes: AtomicU64,
    /// Told when it is.
    on_change: OnceLock<Box<dyn Fn() + Send + Sync>>,
}

/// A running program of this user's session ([`ProcessWatcher::named`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    /// Its name as asked for: lowercase, without `.exe`.
    pub name: String,
    /// The path of its file as the system says it (on Windows
    /// `\Device\HarddiskVolume3\...`); none when it isn't known. For a Windows
    /// program run by Wine, the one its command line names on drive Z:.
    pub path: Option<String>,
}

#[derive(Default)]
struct WatchState {
    snapshot: Snapshot,
    last_query: Option<Instant>,
    last_refresh: Option<Instant>,
    /// The list has been read at least once.
    read: bool,
}

impl ProcessWatcher {
    /// Starts the watcher; the list refreshes every `interval` while in use.
    pub fn spawn(interval: Duration) -> Arc<Self> {
        Self::start(interval).0
    }

    /// Starts the watcher and returns its thread too (which ends by itself once
    /// the watcher is dropped).
    fn start(interval: Duration) -> (Arc<Self>, Option<JoinHandle<()>>) {
        let watcher = Arc::new(Self {
            interval: interval.max(Duration::from_millis(100)),
            state: Mutex::new(WatchState::default()),
            paths: Mutex::new(BTreeMap::new()),
            thread: OnceLock::new(),
            changes: AtomicU64::new(0),
            on_change: OnceLock::new(),
        });
        let weak = Arc::downgrade(&watcher);
        let handle = match std::thread::Builder::new()
            .name("process-watcher".into())
            .spawn(move || run(weak))
        {
            Ok(handle) => {
                let _ = watcher.thread.set(handle.thread().clone());
                Some(handle)
            }
            Err(e) => {
                tracing::error!("cannot start the process watcher: {e}");
                None
            }
        };
        (watcher, handle)
    }

    /// How many times a new reading of the list differed from the one before (another
    /// program started or ended): compared with an earlier answer, whether it did since.
    pub fn changes(&self) -> u64 {
        self.changes.load(Ordering::SeqCst)
    }

    /// Calls `tell` after each new list that differs from the one before, on the
    /// watcher's thread and without its locks held; only the first one asked for counts.
    pub fn on_change(&self, tell: Box<dyn Fn() + Send + Sync>) {
        let _ = self.on_change.set(tell);
    }

    /// Takes a new reading of the list, and tells whether it differs.
    fn take(&self, snapshot: Option<Snapshot>) {
        let changed = {
            let mut st = lock(&self.state);
            let changed = snapshot.as_ref().is_some_and(|new| !st.read || !new.same_names(&st.snapshot));
            if let Some(snapshot) = snapshot {
                st.snapshot = snapshot;
                st.read = true;
            }
            st.last_refresh = Some(Instant::now());
            changed
        };
        if changed {
            self.changes.fetch_add(1, Ordering::SeqCst);
            if let Some(tell) = self.on_change.get() {
                tell();
            }
        }
    }

    /// Whether a process with this name runs in this user's session (on Windows;
    /// elsewhere anywhere). Case-insensitive; `.exe` is optional on both sides
    /// (`"aces.exe"` matches a process `aces` and vice versa).
    pub fn is_running(&self, name: &str) -> bool {
        self.query(|s| s.matches(name))
    }

    /// Lowercase names of running processes without `.exe`, sorted and
    /// deduplicated, of every session (other lighting programs' services run in
    /// session 0).
    pub fn running(&self) -> Vec<String> {
        self.query(|s| s.names.iter().cloned().collect())
    }

    /// The running programs of this user's session (elsewhere than on Windows: of
    /// all) with one of `names` (lowercase, without `.exe`), and where each runs
    /// from. No process is opened for it.
    pub fn named(&self, names: &BTreeSet<String>) -> Vec<Named> {
        let found: Vec<(u32, Named)> = self.query(|s| s.named(names));
        #[cfg(windows)]
        let ask = nt::image_path;
        #[cfg(not(windows))]
        let ask = |_: u32| None;
        self.with_paths(found, ask)
    }

    /// `found` with the paths it lacks, from `ask` or from the last time.
    fn with_paths(&self, found: Vec<(u32, Named)>, ask: impl Fn(u32) -> Option<String>) -> Vec<Named> {
        let mut paths = lock(&self.paths);
        let mut kept = BTreeMap::new();
        let mut out = Vec::with_capacity(found.len());
        for (pid, mut p) in found {
            if p.path.is_none() {
                let key = (pid, p.name.clone());
                p.path = paths.remove(&key).or_else(|| ask(pid));
                if let Some(path) = &p.path {
                    kept.insert(key, path.clone());
                }
            }
            out.push(p);
        }
        // Processes that ended (or that nobody asks for any more) are forgotten.
        *paths = kept;
        out
    }

    /// Whether the list tells what runs now: it was read, and lately. It doesn't
    /// right after the start and after nobody asked for a while; a program missing
    /// from the list then may well run. Asking marks the watcher as in use, so it
    /// is ready soon after.
    pub fn ready(&self) -> bool {
        self.query(|_| ());
        let st = lock(&self.state);
        let lately = self.interval * 2 + Duration::from_secs(1);
        st.read && st.last_refresh.is_some_and(|t| t.elapsed() < lately)
    }

    /// Marks the watcher as in use, wakes the refresher when the list is out of
    /// date, and answers from the current list.
    fn query<T>(&self, f: impl FnOnce(&Snapshot) -> T) -> T {
        let now = Instant::now();
        let mut st = lock(&self.state);
        st.last_query = Some(now);
        let outdated = st
            .last_refresh
            .is_none_or(|t| now.saturating_duration_since(t) >= self.interval);
        let answer = f(&st.snapshot);
        drop(st);
        if outdated && let Some(t) = self.thread.get() {
            t.unpark();
        }
        answer
    }

    /// A watcher that never reads the system: what runs is what a test says
    /// ([`ProcessWatcher::pretend_running`]).
    #[cfg(test)]
    pub(crate) fn pretend() -> Arc<Self> {
        let w = Arc::new(Self {
            interval: Duration::from_secs(3600),
            state: Mutex::new(WatchState::default()),
            paths: Mutex::new(BTreeMap::new()),
            thread: OnceLock::new(),
            changes: AtomicU64::new(0),
            on_change: OnceLock::new(),
        });
        w.pretend_running(&[]);
        w
    }

    /// These processes run now, and no other (a watcher from [`ProcessWatcher::pretend`]).
    #[cfg(test)]
    pub(crate) fn pretend_running(&self, names: &[&str]) {
        let mut s = Snapshot::default();
        for n in names {
            s.add(n);
        }
        self.set_snapshot(s);
    }

    /// Replaces the list (for tests that must not depend on real processes).
    #[cfg(test)]
    fn set_snapshot(&self, snapshot: Snapshot) {
        let mut st = lock(&self.state);
        st.snapshot = snapshot;
        st.read = true;
        st.last_refresh = Some(Instant::now());
    }
}

impl Drop for ProcessWatcher {
    fn drop(&mut self) {
        if let Some(t) = self.thread.get() {
            t.unpark();
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The background refresher. Ends when the watcher is gone.
fn run(weak: Weak<ProcessWatcher>) {
    let mut reader = Reader::default();
    loop {
        let Some(w) = weak.upgrade() else { return };
        let now = Instant::now();
        let (due, nap) = {
            let st = lock(&w.state);
            let in_use = st
                .last_query
                .is_some_and(|t| now.saturating_duration_since(t) < IDLE_AFTER);
            let since = st.last_refresh.map(|t| now.saturating_duration_since(t));
            let due = in_use && since.is_none_or(|s| s >= w.interval);
            let nap = match (in_use, since) {
                (true, Some(s)) if !due => (w.interval - s).min(MAX_NAP),
                (true, _) => w.interval.min(MAX_NAP),
                (false, _) => MAX_NAP,
            };
            (due, nap)
        };
        if due {
            // A failed read keeps the last list: an empty one would end every
            // game at once (and resume the devices its rule paused).
            w.take(reader.read());
        }
        drop(w);
        std::thread::park_timeout(nap);
    }
}

/// Reads the process list from `/proc`: names (cut to 15 characters there), what
/// each process runs, and for Wine's the Windows program. What it knows already
/// isn't read again: a folder's number tells a new process with an old id apart.
/// Only young processes (a launcher becomes the game, Wine renames a game) and
/// each eighth of the others in turn are looked at again, as a program may rename
/// itself.
#[cfg(target_os = "linux")]
#[derive(Default)]
struct Reader {
    known: std::collections::HashMap<u32, Known>,
    round: u32,
}

/// A process as read last.
#[cfg(target_os = "linux")]
struct Known {
    /// The number of its folder in `/proc`.
    ino: u64,
    name: String,
    exe: Option<std::path::PathBuf>,
    /// The Windows program it runs when its file is Wine's.
    wine: Option<(String, Option<std::path::PathBuf>)>,
    /// Rounds it has been there.
    age: u32,
    /// The round it was last there.
    round: u32,
}

/// Rounds a process counts as young (30 s at the watcher's pace).
#[cfg(target_os = "linux")]
const YOUNG: u32 = 15;

#[cfg(target_os = "linux")]
impl Reader {
    /// The list now, or `None` when it can't be read.
    fn read(&mut self) -> Option<Snapshot> {
        use std::os::unix::fs::DirEntryExt;
        let folder = match std::fs::read_dir("/proc") {
            Ok(f) => f,
            Err(e) => {
                tracing::warn!("cannot read the process list: {e}");
                return None;
            }
        };
        self.round = self.round.wrapping_add(1);
        let round = self.round;
        for e in folder.flatten() {
            let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
            let ino = e.ino();
            if let Some(k) = self.known.get_mut(&pid).filter(|k| k.ino == ino) {
                k.round = round;
                k.age = k.age.saturating_add(1);
                if k.age >= YOUNG && pid % 8 != round % 8 {
                    continue;
                }
            }
            // It may have ended since: then it isn't in the list.
            let Ok(name) = std::fs::read_to_string(format!("/proc/{pid}/comm")) else {
                self.known.remove(&pid);
                continue;
            };
            let name = name.trim_end_matches('\n');
            let same = self.known.get(&pid).filter(|k| k.ino == ino);
            if same.is_some_and(|k| k.name == name) {
                continue;
            }
            let age = same.map_or(0, |k| k.age);
            let exe = std::fs::read_link(format!("/proc/{pid}/exe")).ok();
            let wine = exe
                .as_deref()
                .and_then(|e| e.file_name())
                .filter(|f| is_wine(&f.to_string_lossy()))
                .and_then(|_| std::fs::read(format!("/proc/{pid}/cmdline")).ok())
                .and_then(|c| wine_program(&c));
            self.known.insert(pid, Known { ino, name: name.into(), exe, wine, age, round });
        }
        self.known.retain(|_, k| k.round == round);
        let mut snap = Snapshot::default();
        for (pid, k) in &self.known {
            snap.add(&k.name);
            if let Some(file) = k.exe.as_deref().and_then(|e| e.file_name()) {
                snap.add_exe(&file.to_string_lossy());
            }
            snap.add_program(*pid, &k.name, k.exe.as_deref());
            if let Some((name, path)) = &k.wine {
                snap.add_wine(*pid, name, path.as_deref());
            }
        }
        Some(snap)
    }
}

/// Reads the process list: names only.
#[cfg(not(any(windows, target_os = "linux")))]
#[derive(Default)]
struct Reader {
    system: Option<sysinfo::System>,
}

#[cfg(not(any(windows, target_os = "linux")))]
impl Reader {
    /// The list now, or `None` when it can't be read.
    fn read(&mut self) -> Option<Snapshot> {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
        if self.system.is_none() {
            match System::new() {
                Ok(s) => self.system = Some(s),
                Err(e) => {
                    tracing::warn!("cannot read the process list: {e}");
                    return None;
                }
            }
        }
        let sys = self.system.as_mut()?;
        sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().without_tasks());
        let mut snap = Snapshot::default();
        for p in sys.processes().values() {
            let name = p.name().to_string_lossy();
            snap.add(&name);
            if let Some(file) = p.exe().and_then(|e| e.file_name()) {
                snap.add_exe(&file.to_string_lossy());
            }
            snap.add_program(p.pid().as_u32(), &name, p.exe());
        }
        Some(snap)
    }
}

/// Whether a program file is Wine's own loader, whose processes run a Windows
/// program (`wine`, `wine64`, `wine64-preloader`; not `wineserver`).
#[cfg(target_os = "linux")]
fn is_wine(file: &str) -> bool {
    file.starts_with("wine") && file != "wineserver"
}

/// The Windows program a Wine process runs, from its command line: the file
/// name of its first word, and where that is on this PC when Wine's drive Z:
/// (the whole file system) or a plain path says so.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn wine_program(cmdline: &[u8]) -> Option<(String, Option<std::path::PathBuf>)> {
    let first = cmdline.split(|b| *b == 0).next()?;
    let first = String::from_utf8_lossy(first);
    let name = first.rsplit(['\\', '/']).next()?.trim();
    if name.is_empty() {
        return None;
    }
    let path = if let Some(rest) = first.strip_prefix("Z:\\").or_else(|| first.strip_prefix("z:\\")) {
        Some(std::path::PathBuf::from(format!("/{}", rest.replace('\\', "/"))))
    } else if first.starts_with('/') {
        Some(std::path::PathBuf::from(first.as_ref()))
    } else {
        None
    };
    Some((name.to_string(), path))
}

/// Reads the process list from the system's own snapshot (see the module
/// documentation); the buffer is kept between reads.
#[cfg(windows)]
#[derive(Default)]
struct Reader {
    buf: Vec<u64>,
    /// The session last reported, so a change is logged once.
    session: Option<u32>,
}

#[cfg(windows)]
impl Reader {
    /// The list now, or `None` when it can't be read.
    fn read(&mut self) -> Option<Snapshot> {
        let entries = match nt::query(&mut self.buf) {
            Ok(len) => parse(&as_bytes(&self.buf)[..len]),
            Err(e) => {
                tracing::warn!("cannot read the process list: {e}");
                return None;
            }
        };
        let session = own_session(&entries, std::process::id(), nt::console_session);
        if session != self.session {
            tracing::debug!("process list: games count in session {session:?}");
            self.session = session;
        }
        Some(snapshot(&entries, session))
    }
}

/// The ids of the running programs with this file name in this user's session, read
/// now from the system's list; no process is opened.
#[cfg(windows)]
pub fn pids_of(name: &str) -> Vec<u32> {
    let mut buf = Vec::new();
    let Ok(len) = nt::query(&mut buf) else {
        return Vec::new();
    };
    let entries = parse(&as_bytes(&buf)[..len]);
    let session = own_session(&entries, std::process::id(), nt::console_session);
    pids_named(&entries, session, name)
}

/// A process of any session, as the system lists it ([`all_processes`]).
#[cfg(windows)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub pid: u32,
    /// Its file name as listed (`Gaming.exe`).
    pub name: String,
    /// Where its program is (`\Device\HarddiskVolume3\...`), for the names asked for.
    pub path: Option<String>,
}

/// Every running process of every session (other programs' services run in session
/// 0), read now from the system's list, and for those whose name ([`normalize`]d)
/// `wants_path` asks for, where its program is. No process is opened.
#[cfg(windows)]
pub fn all_processes(wants_path: impl Fn(&str) -> bool) -> std::io::Result<Vec<Listed>> {
    let mut buf = Vec::new();
    let len = nt::query(&mut buf)?;
    Ok(parse(&as_bytes(&buf)[..len])
        .into_iter()
        .filter(|e| !e.name.is_empty())
        .map(|e| {
            let path = wants_path(&normalize(&e.name)).then(|| nt::image_path(e.pid)).flatten();
            Listed { pid: e.pid, name: e.name, path }
        })
        .collect())
}

/// The ids of the processes called `name` in `session` (`None`: in any).
#[cfg_attr(not(windows), allow(dead_code))]
fn pids_named(entries: &[Entry], session: Option<u32>, name: &str) -> Vec<u32> {
    let name = normalize(name);
    entries
        .iter()
        .filter(|e| !name.is_empty() && normalize(&e.name) == name && session.is_none_or(|s| s == e.session))
        .map(|e| e.pid)
        .collect()
}

/// The session whose processes count as this user's: the one this process runs
/// in, or, for a process in session 0 (services), the session at the console.
/// `None` when it can't be told: then every process counts.
#[cfg_attr(not(windows), allow(dead_code))]
fn own_session(entries: &[Entry], me: u32, console: impl Fn() -> Option<u32>) -> Option<u32> {
    match entries.iter().find(|e| e.pid == me).map(|e| e.session) {
        Some(0) => console().or(Some(0)),
        other => other,
    }
}

/// The snapshot of these processes; games count in `session` only.
#[cfg_attr(not(windows), allow(dead_code))]
fn snapshot(entries: &[Entry], session: Option<u32>) -> Snapshot {
    let mut snap = Snapshot::default();
    let mut own = BTreeSet::new();
    // Full image names: nothing is cut short here.
    for e in entries {
        let n = normalize(&e.name);
        if n.is_empty() {
            continue;
        }
        if session.is_none_or(|s| s == e.session) {
            own.insert(n.clone());
            snap.programs.push(Program { pid: e.pid, name: n.clone(), path: None, cut: None });
        }
        snap.names.insert(n);
    }
    snap.session = Some(own);
    snap
}

/// One process as the system lists it.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(not(windows), allow(dead_code))]
struct Entry {
    pid: u32,
    session: u32,
    /// The image file name (`aces.exe`); empty for the idle process.
    name: String,
}

/// `UNICODE_STRING` (`winternl.h`): a length in bytes and a pointer.
#[repr(C)]
#[derive(Clone, Copy)]
#[cfg_attr(not(windows), allow(dead_code))]
struct RawName {
    length: u16,
    maximum_length: u16,
    buffer: usize,
}

/// The start of `SYSTEM_PROCESS_INFORMATION` as `winternl.h` documents it, up to
/// the session id: all that is read of each entry. Pointer-sized fields are
/// `usize`, so the layout is the same as Windows' own (checked against the
/// `windows-sys` definition when building for Windows).
#[repr(C)]
#[derive(Clone, Copy)]
#[cfg_attr(not(windows), allow(dead_code))]
struct RawEntry {
    next_entry_offset: u32,
    number_of_threads: u32,
    reserved1: [u8; 48],
    image_name: RawName,
    base_priority: i32,
    unique_process_id: usize,
    reserved2: usize,
    handle_count: u32,
    session_id: u32,
}

#[cfg(windows)]
const _: () = {
    use std::mem::offset_of;
    use windows_sys::Win32::System::WindowsProgramming::SYSTEM_PROCESS_INFORMATION as S;
    assert!(offset_of!(RawEntry, next_entry_offset) == offset_of!(S, NextEntryOffset));
    assert!(offset_of!(RawEntry, image_name) == offset_of!(S, ImageName));
    assert!(offset_of!(RawEntry, unique_process_id) == offset_of!(S, UniqueProcessId));
    assert!(offset_of!(RawEntry, session_id) == offset_of!(S, SessionId));
    assert!(std::mem::size_of::<RawName>() == std::mem::size_of::<windows_sys::Win32::Foundation::UNICODE_STRING>());
};

/// The bytes of the query buffer (a `u64` buffer, so entries are aligned).
#[cfg(windows)]
fn as_bytes(buf: &[u64]) -> &[u8] {
    // SAFETY: any initialized u64 memory may be viewed as bytes; the length is
    // the same memory's size.
    unsafe { std::slice::from_raw_parts(buf.as_ptr().cast(), std::mem::size_of_val(buf)) }
}

/// Reads the entries of a `SystemProcessInformation` answer. Names are only read
/// where their pointer lies inside `data` (the system writes them there), so a
/// malformed answer can't make this read elsewhere.
#[cfg_attr(not(windows), allow(dead_code))]
fn parse(data: &[u8]) -> Vec<Entry> {
    let size = std::mem::size_of::<RawEntry>();
    let base = data.as_ptr() as usize;
    let mut out = Vec::new();
    let mut at = 0usize;
    while at.checked_add(size).is_some_and(|end| end <= data.len()) {
        // SAFETY: `size` bytes from `at` are inside `data`; RawEntry is plain data
        // for which any bytes are valid, read unaligned.
        let raw: RawEntry = unsafe { std::ptr::read_unaligned(data.as_ptr().add(at).cast()) };
        let len = usize::from(raw.image_name.length) & !1;
        let name = raw
            .image_name
            .buffer
            .checked_sub(base)
            .filter(|&start| start.checked_add(len).is_some_and(|end| end <= data.len()))
            .map(|start| {
                let units: Vec<u16> = data[start..start + len]
                    .chunks_exact(2)
                    .map(|c| u16::from_ne_bytes([c[0], c[1]]))
                    .collect();
                String::from_utf16_lossy(&units)
            })
            .unwrap_or_default();
        out.push(Entry {
            pid: raw.unique_process_id as u32,
            session: raw.session_id,
            name,
        });
        match raw.next_entry_offset as usize {
            0 => break,
            next => at += next,
        }
    }
    out
}

/// The system calls, Windows only.
#[cfg(windows)]
mod nt {
    use std::io;
    use windows_sys::Wdk::System::SystemInformation::{NtQuerySystemInformation, SystemProcessInformation};
    use windows_sys::Win32::Foundation::{STATUS_INFO_LENGTH_MISMATCH, UNICODE_STRING};

    /// `SystemProcessIdInformation` of `ntexapi.h`: takes a process number, gives
    /// the path of its program.
    const SYSTEM_PROCESS_ID_INFORMATION: i32 = 88;

    /// What that call takes and fills in (`SYSTEM_PROCESS_ID_INFORMATION`).
    #[repr(C)]
    struct ProcessId {
        process: usize,
        image_name: UNICODE_STRING,
    }

    /// Longest path in UTF-16 units: a `UNICODE_STRING` holds no more.
    const MAX_PATH: usize = 32_767;

    /// The path of process `pid`'s program (`\Device\HarddiskVolume3\...`), from the
    /// system's own list: the process isn't opened. None when it has ended.
    pub(super) fn image_path(pid: u32) -> Option<String> {
        let mut buf = vec![0u16; 1_024];
        loop {
            let mut info = ProcessId {
                process: pid as usize,
                image_name: UNICODE_STRING {
                    // Has to be 0; the system writes the length here.
                    Length: 0,
                    MaximumLength: u16::try_from(buf.len() * 2).ok()?,
                    Buffer: buf.as_mut_ptr(),
                },
            };
            let mut written = 0u32;
            // SAFETY: `info` is valid and writable for its size, and its buffer for
            // `MaximumLength` bytes; both outlive the call. The process number is
            // only a number, no handle.
            let status = unsafe {
                NtQuerySystemInformation(
                    SYSTEM_PROCESS_ID_INFORMATION,
                    (&raw mut info).cast(),
                    std::mem::size_of::<ProcessId>() as u32,
                    &mut written,
                )
            };
            if status >= 0 {
                let len = usize::from(info.image_name.Length) / 2;
                return Some(String::from_utf16_lossy(buf.get(..len)?)).filter(|p| !p.is_empty());
            }
            if status == STATUS_INFO_LENGTH_MISMATCH && buf.len() < MAX_PATH {
                buf.resize(MAX_PATH, 0);
                continue;
            }
            return None;
        }
    }

    /// The largest answer accepted, in bytes.
    const MAX_BYTES: usize = 64 << 20;

    /// Fills `buf` with the system's process list; returns how many bytes it
    /// holds. The buffer grows as needed and is kept for the next call.
    pub(super) fn query(buf: &mut Vec<u64>) -> io::Result<usize> {
        if buf.is_empty() {
            buf.resize((512 << 10) / 8, 0);
        }
        loop {
            let bytes = buf.len() * 8;
            let mut written = 0u32;
            // SAFETY: the buffer is valid and writable for `bytes` bytes, and
            // `written` for one u32. Nothing else is passed.
            let status = unsafe {
                NtQuerySystemInformation(
                    SystemProcessInformation,
                    buf.as_mut_ptr().cast(),
                    u32::try_from(bytes).unwrap_or(u32::MAX),
                    &mut written,
                )
            };
            if status >= 0 {
                return Ok((written as usize).min(bytes));
            }
            if status == STATUS_INFO_LENGTH_MISMATCH && bytes < MAX_BYTES {
                // Processes may start in between: leave some room.
                let want = (written as usize).max(bytes * 2) + (64 << 10);
                buf.resize(want.min(MAX_BYTES).div_ceil(8), 0);
                continue;
            }
            return Err(io::Error::other(format!(
                "NtQuerySystemInformation failed (0x{:08X})",
                status as u32
            )));
        }
    }

    /// The session at the physical console, if any (read from the system's
    /// shared data; no handle).
    pub(super) fn console_session() -> Option<u32> {
        // SAFETY: no arguments; reads a value the system keeps for every process.
        let id = unsafe { windows_sys::Win32::System::RemoteDesktop::WTSGetActiveConsoleSessionId() };
        (id != u32::MAX).then_some(id)
    }
}

/// Lowercase and without a trailing `.exe`.
pub fn normalize(name: &str) -> String {
    let n = name.trim().to_lowercase();
    match n.strip_suffix(".exe") {
        Some(stem) => stem.to_string(),
        None => n,
    }
}

/// The running processes at one moment.
#[derive(Clone, Debug, Default)]
struct Snapshot {
    /// Normalized process names and executable file names, of every session.
    names: BTreeSet<String>,
    /// The normalized names of this user's session, which is what
    /// [`ProcessWatcher::is_running`] looks at; `None` where sessions aren't told
    /// apart (every process counts).
    session: Option<BTreeSet<String>>,
    /// Lowercase names that the kernel may have cut short (Linux).
    truncated: BTreeSet<String>,
    /// The programs of this user's session (elsewhere than on Windows: of all).
    programs: Vec<Program>,
}

/// One running program, for [`ProcessWatcher::named`].
#[derive(Clone, Debug, Default)]
struct Program {
    pid: u32,
    /// Lowercase, without `.exe`.
    name: String,
    path: Option<String>,
    /// The name as the kernel cut it short (Linux), when it may have.
    cut: Option<String>,
}

/// Whether `query` (lowercase, without `.exe`) may be the name that was cut to
/// `cut`, with or without `.exe` ("LongGameName.ex" is "longgamename.exe" cut short).
fn may_be_cut(query: &str, cut: &str) -> bool {
    query.starts_with(cut) || format!("{query}.exe").starts_with(cut)
}

impl Snapshot {
    /// Whether it has the same programs as `other`, by name.
    fn same_names(&self, other: &Snapshot) -> bool {
        self.names == other.names && self.session == other.session
    }

    /// Adds a process name as the system reports it.
    #[cfg_attr(windows, allow(dead_code))]
    fn add(&mut self, raw: &str) {
        let n = normalize(raw);
        if n.is_empty() {
            return;
        }
        #[cfg(target_os = "linux")]
        if raw.len() >= COMM_LEN {
            self.truncated.insert(raw.trim().to_lowercase());
        }
        self.names.insert(n);
    }

    /// Adds the file name of a process's executable.
    #[cfg_attr(windows, allow(dead_code))]
    fn add_exe(&mut self, file: &str) {
        let n = normalize(file);
        if !n.is_empty() {
            self.names.insert(n);
        }
    }

    /// Adds the Windows program `name` a Wine process runs, beside its process
    /// name (rules made with that one go on working).
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    fn add_wine(&mut self, pid: u32, name: &str, path: Option<&std::path::Path>) {
        self.add_exe(name);
        let n = normalize(name);
        if !n.is_empty() {
            let path = path.map(|p| p.to_string_lossy().into_owned());
            // The process's own entry when it has the same name (cut or not): one
            // entry for each process, now with where it runs from.
            let own = self.programs.iter_mut().find(|p| {
                p.pid == pid && (p.name == n || p.cut.as_deref().is_some_and(|c| may_be_cut(&n, c)))
            });
            match own {
                Some(p) => *p = Program { pid, name: n, path, cut: None },
                None => self.programs.push(Program { pid, name: n, path, cut: None }),
            }
        }
    }

    /// Whether `query` names a running process of this user's session (see
    /// [`ProcessWatcher::is_running`]).
    fn matches(&self, query: &str) -> bool {
        let q = normalize(query);
        if q.is_empty() {
            return false;
        }
        if self.session.as_ref().unwrap_or(&self.names).contains(&q) {
            return true;
        }
        // A name cut to 15 characters matches when the query starts with it.
        self.truncated.iter().any(|t| may_be_cut(&q, t))
    }

    /// Adds a program with where its file is. The file of a Windows program run by
    /// Wine is Wine's own: then the process's name counts, without a path.
    #[cfg_attr(windows, allow(dead_code))]
    fn add_program(&mut self, pid: u32, raw: &str, exe: Option<&std::path::Path>) {
        let file = exe.and_then(|e| e.file_name()).map(|f| f.to_string_lossy());
        let own = file.as_ref().is_some_and(|f| {
            normalize(f) == normalize(raw) || (raw.len() >= 15 && f.to_lowercase().starts_with(&raw.to_lowercase()))
        });
        let mut p = match (&file, own) {
            (Some(f), true) => Program {
                name: normalize(f),
                path: exe.map(|e| e.to_string_lossy().into_owned()),
                ..Program::default()
            },
            _ => Program { name: normalize(raw), ..Program::default() },
        };
        #[cfg(target_os = "linux")]
        if !own && raw.len() >= COMM_LEN {
            p.cut = Some(raw.trim().to_lowercase());
        }
        p.pid = pid;
        if !p.name.is_empty() {
            self.programs.push(p);
        }
    }

    /// The programs with one of `names`, with their process numbers.
    fn named(&self, names: &BTreeSet<String>) -> Vec<(u32, Named)> {
        let mut out = Vec::new();
        for p in &self.programs {
            let name = match &p.cut {
                Some(cut) => names.iter().find(|n| may_be_cut(n, cut)),
                None => names.get(&p.name),
            };
            if let Some(name) = name {
                out.push((p.pid, Named { name: name.clone(), path: p.path.clone() }));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(names: &[&str]) -> Snapshot {
        let mut s = Snapshot::default();
        for n in names {
            s.add(n);
        }
        s
    }

    #[test]
    fn names_match_case_insensitively_with_optional_exe() {
        let s = snap(&["aces", "CS2.exe", "steam"]);
        assert!(s.matches("aces.exe"));
        assert!(s.matches("ACES"));
        assert!(s.matches("cs2"));
        assert!(s.matches("cs2.EXE"));
        assert!(s.matches(" steam "));
        assert!(!s.matches("ace"));
        assert!(!s.matches("aces2"));
        assert!(!s.matches(""));
        assert!(!s.matches(".exe"));
    }

    #[test]
    fn executable_file_names_match_too() {
        let mut s = snap(&["python3"]);
        s.add_exe("EliteDangerous64.exe");
        assert!(s.matches("elitedangerous64.exe"));
        assert!(s.matches("EliteDangerous64"));
        assert!(s.matches("python3"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_names_cut_to_15_characters_match_their_full_name() {
        // What /proc reports for "EliteDangerous64.exe" under Wine and for a long
        // native binary name.
        let s = snap(&["EliteDangerous6", "verylongprocess"]);
        assert!(s.matches("EliteDangerous64.exe"));
        assert!(s.matches("elitedangerous64"));
        assert!(s.matches("VeryLongProcessName"));
        assert!(!s.matches("EliteDangerous"), "shorter than the cut name");
        assert!(!s.matches("otherlongprocessname"));
        // "LongGameName.exe" (16 characters) is reported as "LongGameName.ex".
        let s = snap(&["LongGameName.ex"]);
        assert!(s.matches("LongGameName.exe"));
        assert!(s.matches("longgamename"));
    }

    /// Under Proton an Unreal game's process is called "GameThread" and its file
    /// is Wine's: its command line still names it.
    #[test]
    fn a_program_run_by_wine_is_known_by_its_command_line() {
        let line = b"Z:\\home\\me\\Games\\Palace\\Palace-Win64-Shipping.exe\0-dx12\0";
        let (name, path) = wine_program(line).expect("a program");
        assert_eq!(name, "Palace-Win64-Shipping.exe");
        assert_eq!(path.as_deref(), Some(std::path::Path::new("/home/me/Games/Palace/Palace-Win64-Shipping.exe")));
        assert_eq!(wine_program(b"C:\\windows\\system32\\services.exe\0"), Some(("services.exe".into(), None)));
        assert_eq!(wine_program(b"\0"), None);
        let mut s = snap(&["GameThread"]);
        s.add_wine(7, &name, path.as_deref());
        assert!(s.matches("Palace-Win64-Shipping.exe") && s.matches("gamethread"), "both names");
        let found = s.named(&BTreeSet::from(["palace-win64-shipping".to_string()]));
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].0, found[0].1.path.as_deref()), (7, Some("/home/me/Games/Palace/Palace-Win64-Shipping.exe")));
        // A game Wine didn't rename: its one entry gets the path.
        let mut s = Snapshot::default();
        s.add_program(8, "SpaceEngineers2", Some(std::path::Path::new("/opt/proton/bin/wine64-preloader")));
        s.add_wine(8, "SpaceEngineers2.exe", Some(std::path::Path::new("/g/SE2/SpaceEngineers2.exe")));
        let found = s.named(&BTreeSet::from(["spaceengineers2".to_string()]));
        assert_eq!(found.iter().map(|(pid, n)| (*pid, n.path.as_deref())).collect::<Vec<_>>(), [(8, Some("/g/SE2/SpaceEngineers2.exe"))]);
        #[cfg(target_os = "linux")]
        assert!(is_wine("wine64-preloader") && is_wine("wine") && !is_wine("wineserver") && !is_wine("steam"));
    }

    /// A real process standing in for Proton's: a program file called
    /// `wine64-preloader` whose command line starts with the game's.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_reader_names_a_wine_process_by_the_program_it_runs() {
        use std::os::unix::process::CommandExt;
        let dir = std::env::temp_dir().join(format!("candela-wine-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let loader = dir.join("wine64-preloader");
        std::fs::copy("/bin/sleep", &loader).unwrap();
        let mut child = std::process::Command::new(&loader)
            .arg0("Z:\\opt\\Palace\\Palace-Win64-Shipping.exe")
            .arg("30")
            .spawn()
            .unwrap();
        let mut reader = Reader::default();
        let mut seen = false;
        for _ in 0..1500 {
            let snap = reader.read().expect("the process list");
            if snap.names.contains("palace-win64-shipping") {
                let found = snap.named(&BTreeSet::from(["palace-win64-shipping".to_string()]));
                assert_eq!(found.first().map(|(pid, n)| (*pid, n.path.as_deref())), Some((child.id(), Some("/opt/Palace/Palace-Win64-Shipping.exe"))));
                seen = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = child.kill();
        let _ = child.wait();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(seen, "the Wine process is known by its program");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_program_that_starts_ends_or_renames_itself_is_seen() {
        let mut r = Reader::default();
        let has = |r: &mut Reader, pid: u32, name: &str| {
            let s = r.read().unwrap();
            s.programs.iter().any(|p| p.pid == pid && p.name.eq_ignore_ascii_case(name))
        };
        assert!(!r.read().unwrap().programs.is_empty());
        // A shell that becomes another program, as a launcher does: the same process.
        let mut child = std::process::Command::new("sh").args(["-c", "sleep 0.3; exec sleep 5"]).spawn().unwrap();
        let pid = child.id();
        assert!(has(&mut r, pid, "sh"));
        std::thread::sleep(Duration::from_millis(600));
        assert!(has(&mut r, pid, "sleep"), "what it runs now");
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(!has(&mut r, pid, "sleep"));
        assert!(!r.known.contains_key(&pid));
    }

    /// A process known for long is read again only in its turn: one round in eight.
    #[cfg(target_os = "linux")]
    #[test]
    fn processes_known_for_long_are_read_again_only_in_their_turn() {
        let mut r = Reader::default();
        r.read().unwrap();
        let me = std::process::id();
        r.known.get_mut(&me).unwrap().age = YOUNG;
        r.known.get_mut(&me).unwrap().name = "renamed".into();
        // Its turn: the first round whose number is its own, in eights.
        let turn = (1..=8).find(|k| (r.round + k) % 8 == me % 8).unwrap();
        let mut kept = 0;
        for _ in 0..8 {
            let s = r.read().unwrap();
            if s.programs.iter().any(|p| p.pid == me && p.name == "renamed") {
                kept += 1;
            }
        }
        assert_eq!(kept, turn - 1, "the old name until its turn, then what it is");
    }

    #[test]
    fn short_names_are_never_prefix_matched() {
        let s = snap(&["cs2"]);
        assert!(!s.matches("cs2_server"));
    }

    #[test]
    fn running_lists_sorted_normalized_names() {
        let w = ProcessWatcher::spawn(Duration::from_secs(60));
        w.set_snapshot(snap(&["Steam.exe", "aces", "steam", "ACES.EXE"]));
        assert_eq!(w.running(), vec!["aces", "steam"]);
        assert!(w.is_running("Aces.exe"));
    }

    /// Whether this test itself counts as a program of the user's session. It doesn't
    /// in session 0 (a remote login, a service of a CI machine) while there is a
    /// session at the console, see [`own_session`].
    fn this_test_counts() -> bool {
        #[cfg(windows)]
        {
            let mut buf = Vec::new();
            let len = nt::query(&mut buf).unwrap();
            let entries = parse(&as_bytes(&buf)[..len]);
            let me = entries.iter().find(|e| e.pid == std::process::id()).expect("this test").session;
            own_session(&entries, std::process::id(), nt::console_session) == Some(me)
        }
        #[cfg(not(windows))]
        true
    }

    #[test]
    fn the_real_process_list_includes_this_test() {
        if !this_test_counts() {
            return;
        }
        let w = ProcessWatcher::spawn(Duration::from_millis(100));
        let me = std::env::current_exe().unwrap();
        let name = me.file_name().unwrap().to_string_lossy().into_owned();
        // The first answer may come before the first refresh; it updates quickly.
        let deadline = Instant::now() + Duration::from_secs(30);
        while !w.is_running(&name) {
            assert!(Instant::now() < deadline, "{name} not found in {:?}", w.running());
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!w.is_running("surely-not-a-running-process-name"));
        assert!(!w.running().is_empty());
    }

    #[test]
    fn the_thread_ends_with_the_watcher() {
        let (w, handle) = ProcessWatcher::start(Duration::from_millis(100));
        let handle = handle.unwrap();
        let _ = w.is_running("x");
        std::thread::sleep(Duration::from_millis(50));
        assert!(!handle.is_finished());
        drop(w);
        let deadline = Instant::now() + Duration::from_secs(30);
        while !handle.is_finished() {
            assert!(Instant::now() < deadline, "the watcher thread did not end");
            std::thread::sleep(Duration::from_millis(10));
        }
        handle.join().unwrap();
    }

    /// A `SystemProcessInformation` answer for these processes (pid, session,
    /// name), with the names after each entry as the system writes them.
    fn answer(procs: &[(u32, u32, &str)]) -> Vec<u8> {
        let size = std::mem::size_of::<RawEntry>();
        let names: Vec<Vec<u8>> = procs
            .iter()
            .map(|(_, _, n)| n.encode_utf16().flat_map(u16::to_ne_bytes).collect())
            .collect();
        let total: usize = names.iter().map(|n| size + n.len().next_multiple_of(8)).sum();
        let mut buf = vec![0u8; total];
        let base = buf.as_ptr() as usize;
        let mut at = 0;
        for (i, ((pid, session, _), name)) in procs.iter().zip(&names).enumerate() {
            let len = size + name.len().next_multiple_of(8);
            let raw = RawEntry {
                next_entry_offset: if i + 1 == procs.len() { 0 } else { len as u32 },
                number_of_threads: 1,
                reserved1: [0; 48],
                image_name: RawName {
                    length: name.len() as u16,
                    maximum_length: name.len() as u16,
                    buffer: if name.is_empty() { 0 } else { base + at + size },
                },
                base_priority: 8,
                unique_process_id: *pid as usize,
                reserved2: 0,
                handle_count: 0,
                session_id: *session,
            };
            // SAFETY: `size` bytes from `at` are inside the buffer.
            unsafe { std::ptr::write_unaligned(buf.as_mut_ptr().add(at).cast(), raw) };
            buf[at + size..at + size + name.len()].copy_from_slice(name);
            at += len;
        }
        buf
    }

    fn entry(pid: u32, session: u32, name: &str) -> Entry {
        Entry { pid, session, name: name.into() }
    }

    #[test]
    fn the_system_process_list_is_read_without_trusting_it() {
        let procs = [(0, 0, ""), (4, 0, "System"), (812, 0, "LightingService.exe"), (5120, 1, "aces.exe"), (6000, 2, "cs2.exe")];
        let data = answer(&procs);
        let want: Vec<Entry> = procs.iter().map(|&(p, s, n)| entry(p, s, n)).collect();
        assert_eq!(parse(&data), want);
        // Cut short: only whole entries are read.
        let cut = std::mem::size_of::<RawEntry>() + 10;
        assert_eq!(parse(&data[..cut]), want[..1]);
        assert!(parse(&[]).is_empty());
        // A name pointer outside the answer is not followed.
        let mut bad = answer(&[(7, 1, "game.exe")]);
        let at = std::mem::offset_of!(RawEntry, image_name) + std::mem::offset_of!(RawName, buffer);
        bad[at..at + 8].copy_from_slice(&0x10usize.to_ne_bytes());
        assert_eq!(parse(&bad), [entry(7, 1, "")]);
    }

    #[test]
    fn games_count_in_this_users_session_only() {
        let entries = [
            entry(4, 0, "System"),
            entry(812, 0, "LightingService.exe"),
            entry(100, 1, "candela.exe"),
            entry(5120, 1, "aces.exe"),
            entry(6000, 2, "cs2.exe"),
        ];
        assert_eq!(own_session(&entries, 100, || Some(2)), Some(1));
        // A process in session 0 (a service) goes by the console's session.
        assert_eq!(own_session(&entries, 812, || Some(2)), Some(2));
        assert_eq!(own_session(&entries, 812, || None), Some(0));
        assert_eq!(own_session(&entries, 999, || Some(1)), None);

        let snap = snapshot(&entries, Some(1));
        assert!(snap.matches("aces.exe") && snap.matches("candela"));
        assert!(!snap.matches("cs2"), "another account's game");
        assert!(!snap.matches("lightingservice"), "a service, not a game of this session");
        // Every session's processes are listed (other lighting programs' services).
        let all: Vec<&str> = snap.names.iter().map(String::as_str).collect();
        assert_eq!(all, ["aces", "candela", "cs2", "lightingservice", "system"]);
        assert_eq!(pids_named(&entries, Some(1), "ACES"), [5120]);
        assert!(pids_named(&entries, Some(1), "cs2.exe").is_empty(), "another account's");
        assert!(pids_named(&entries, None, "").is_empty());
        // Without a session everything counts.
        assert!(snapshot(&entries, None).matches("cs2"));
    }

    fn names(list: &[&str]) -> BTreeSet<String> {
        list.iter().map(|n| n.to_string()).collect()
    }

    #[test]
    fn programs_asked_for_by_name_are_of_this_session_and_their_paths_are_asked_once() {
        let entries = [entry(10, 1, "Game.exe"), entry(11, 2, "game.exe"), entry(12, 0, "game.exe"), entry(13, 1, "other.exe"), entry(14, 1, "GAME.EXE")];
        let w = ProcessWatcher::spawn(Duration::from_secs(60));
        let snap = snapshot(&entries, Some(1));
        let asked = std::cell::RefCell::new(Vec::new());
        let ask = |pid: u32| {
            asked.borrow_mut().push(pid);
            (pid == 10).then(|| r"\Device\HarddiskVolume3\Game.exe".to_string())
        };
        let got = w.with_paths(snap.named(&names(&["game", "absent"])), ask);
        let path = Some(r"\Device\HarddiskVolume3\Game.exe".to_string());
        assert_eq!(got, [Named { name: "game".into(), path }, Named { name: "game".into(), path: None }]);
        assert_eq!(*asked.borrow(), [10, 14], "not another session's, not another name");
        w.with_paths(snap.named(&names(&["game"])), ask);
        assert_eq!(*asked.borrow(), [10, 14, 14], "a path is kept, a missing one asked for again");
        // It ended: a new process with its number is asked for afresh.
        w.with_paths(Vec::new(), ask);
        w.with_paths(snap.named(&names(&["game"])), ask);
        assert_eq!(*asked.borrow(), [10, 14, 14, 10, 14]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_program_run_by_wine_has_a_name_but_no_path() {
        use std::path::Path;
        let mut s = Snapshot::default();
        s.add_program(1, "SpaceEngineers2", Some(Path::new("/opt/proton/bin/wine64-preloader")));
        s.add_program(2, "verylongprocess", Some(Path::new("/games/x/VeryLongProcessName")));
        s.add_program(3, "hades2", Some(Path::new("/games/hades/Hades2")));
        let got = |n: &str| s.named(&names(&[n])).into_iter().map(|(_, p)| p.path).collect::<Vec<_>>();
        assert_eq!(got("spaceengineers2"), [None]);
        assert_eq!(got("verylongprocessname"), [Some("/games/x/VeryLongProcessName".into())]);
        assert_eq!(got("hades2"), [Some("/games/hades/Hades2".into())]);
        assert!(got("wine64-preloader").is_empty());
    }

    #[test]
    fn the_path_of_this_test_is_known_without_opening_a_process() {
        if !this_test_counts() {
            return;
        }
        let me = std::env::current_exe().unwrap();
        let name = normalize(&me.file_name().unwrap().to_string_lossy());
        let w = ProcessWatcher::spawn(Duration::from_millis(100));
        let deadline = Instant::now() + Duration::from_secs(30);
        let found = loop {
            let found = w.named(&names(&[&name]));
            if !found.is_empty() {
                break found;
            }
            assert!(Instant::now() < deadline, "{name} not found");
            std::thread::sleep(Duration::from_millis(20));
        };
        let place = crate::library::Place::of(me.parent().unwrap());
        assert!(found.iter().any(|p| p.path.as_deref().is_some_and(|p| place.holds(p))), "{found:?} not in {place:?}");
    }

    #[test]
    fn a_list_with_other_programs_is_told_and_the_same_again_is_not() {
        // Nobody asks it, so it never reads the real list.
        let w = ProcessWatcher::spawn(Duration::from_secs(60));
        let told = Arc::new(AtomicU64::new(0));
        let t = Arc::clone(&told);
        w.on_change(Box::new(move || {
            t.fetch_add(1, Ordering::SeqCst);
        }));
        w.take(Some(snap(&["steam"])));
        assert_eq!((w.changes(), told.load(Ordering::SeqCst)), (1, 1), "the first list");
        w.take(Some(snap(&["steam"])));
        w.take(None);
        assert_eq!((w.changes(), told.load(Ordering::SeqCst)), (1, 1), "the same programs, and a list that couldn't be read");
        w.take(Some(snap(&["steam", "aces"])));
        assert_eq!((w.changes(), told.load(Ordering::SeqCst)), (2, 2), "a game started");
        assert!(lock(&w.state).snapshot.matches("aces"));
    }

    #[test]
    fn it_is_ready_once_the_list_was_read() {
        let w = ProcessWatcher::spawn(Duration::from_millis(100));
        assert!(!w.ready(), "nothing read yet");
        let deadline = Instant::now() + Duration::from_secs(30);
        while !w.ready() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(20));
        }
        // An old list says nothing about now.
        let w = ProcessWatcher::spawn(Duration::from_secs(60));
        w.set_snapshot(snap(&["aces"]));
        assert!(w.ready());
        lock(&w.state).last_refresh = Instant::now().checked_sub(Duration::from_secs(200));
        assert!(!w.ready());
    }

    #[test]
    fn idle_watchers_do_not_refresh() {
        let w = ProcessWatcher::spawn(Duration::from_millis(100));
        std::thread::sleep(Duration::from_millis(300));
        assert!(lock(&w.state).last_refresh.is_none(), "nobody asked, so no refresh");
    }
}
