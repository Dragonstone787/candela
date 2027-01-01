//! Stopping Candela before its files are replaced or removed.
//!
//! 1. The tray app (`candela-app.exe`) first, so it doesn't start the service again:
//!    it is sent the messages Windows sends at sign-out (`WM_QUERYENDSESSION`, then
//!    `WM_ENDSESSION` with `ENDSESSION_CLOSEAPP`, as the Restart Manager does), on
//!    which its window library saves its state and ends the program. If it is still
//!    there after a few seconds, it is ended.
//! 2. The service (`candela.exe`) is asked to stop over HTTP on the ports it listens
//!    on (`POST /api/shutdown`, like the tray app's "Quit Candela", signed in with
//!    this account's local token), so it hands every device back first, and is
//!    given 30 seconds for that. While a screen's memory is being written (asked
//!    first, `GET /api/lcd/firmware`, and in the stop's answer) the stop waits for
//!    the write, up to 5 minutes, and so does Setup: ended meanwhile, the screen
//!    would be left without firmware.
//! 3. Whatever still runs from the folder (a game-log window, a service that did not
//!    answer) is ended. The process for NVIDIA's I²C calls (`candela --card-bus`) ends
//!    with its service; it listens on no port, so step 2 never takes it for one.
//!
//! From the first step until Candela is started again (or Setup ends), a thread of
//! Setup's holds a mark that has Candela's emergency service (`candela --guard`,
//! which takes over the fans when the service crashes) stand down and none start
//! ([`stand_down`]): a service ended in step 2 or 3 is no crash, and the files must
//! be free.
//!
//! Only programs whose file is in the program folder are touched, and never this
//! program's own processes (the uninstaller in the folder, and the part of it that
//! runs with administrator rights). A `candela.exe` whose path Windows doesn't show
//! (one running with administrator rights may be like that) is asked over HTTP too,
//! but never ended; without administrator rights only one in this Windows session,
//! so another account's Candela keeps running. (`stopping.rs` has these rules.)

use crate::words::{Said, Text, problems, say, steps};
use crate::{http, stopping};
use std::ffi::c_void;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::Path;
use std::sync::{Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, HWND, LPARAM, LocalFree, NO_ERROR, WPARAM};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::NetworkManagement::IpHelper::{
    MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID, TCP_TABLE_CLASS, TCP_TABLE_OWNER_PID_LISTENER,
};
use windows::Win32::Storage::FileSystem::GetShortPathNameW;
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{
    CreateMutexW, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_TERMINATE, QueryFullProcessImageNameW, ReleaseMutex, TerminateProcess,
    WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    ENDSESSION_CLOSEAPP, EnumWindows, GetWindowThreadProcessId, SMTO_ABORTIFHUNG,
    SendMessageTimeoutW, WM_ENDSESSION, WM_QUERYENDSESSION,
};
use windows::core::{BOOL, HSTRING, PCWSTR, PWSTR, s, w};

/// The mark Candela's emergency service looks for (`crates/candela-daemon/src/guard.rs`
/// has the same name): while a thread holds a mutex of this name, a running one ends
/// without doing anything and the service starts none. A held mutex can't outlast
/// its thread (Windows lets go of it when Setup ends), even when another program
/// keeps it open.
const STAND_DOWN: PCWSTR = w!("Global\\Candela.Guard.StandDown");
/// The thread that holds it while Setup works, and how to have it let go.
static STAND_DOWN_HELD: Mutex<Option<(mpsc::Sender<()>, std::thread::JoinHandle<()>)>> = Mutex::new(None);

const APP: &str = "candela-app.exe";
const SERVICE: &str = "candela.exe";
/// How long the tray app gets to end after being asked.
const APP_TIMEOUT: Duration = Duration::from_secs(5);
/// How long the service gets to hand the devices back (the tray app waits as long).
const SERVICE_TIMEOUT: Duration = Duration::from_secs(30);

/// A running program.
#[derive(Clone, Debug)]
struct Process {
    pid: u32,
    name: String,
    /// Its file, when Windows shows it.
    path: Option<String>,
}

/// All processes, with their files where readable.
fn processes() -> Vec<Process> {
    let mut out = snapshot();
    for p in &mut out {
        p.path = image_path(p.pid);
    }
    out
}

/// All processes (without their files).
fn snapshot() -> Vec<Process> {
    let mut out = Vec::new();
    // SAFETY: a process snapshot walked with a correctly sized entry, then closed.
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return out;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = Process32FirstW(snapshot, &mut entry).is_ok();
        while ok {
            let len = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            out.push(Process {
                pid: entry.th32ProcessID,
                name: String::from_utf16_lossy(&entry.szExeFile[..len]),
                path: None,
            });
            ok = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    out
}

/// The program file of process `pid`.
fn image_path(pid: u32) -> Option<String> {
    // SAFETY: a query handle, read into a buffer of the stated size, then closed.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = vec![0u16; 32_768];
        let mut size = buf.len() as u32;
        let read = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut size,
        );
        let _ = CloseHandle(handle);
        read.ok()?;
        Some(String::from_utf16_lossy(&buf[..size as usize]))
    }
}

/// `dir` as Windows shows program paths (long names, no `\\?\`).
fn dir_text(dir: &Path) -> String {
    let full = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    full.to_string_lossy()
        .trim_start_matches(r"\\?\")
        .to_string()
}

/// `dir` with Windows' short names (`C:\PROGRA~1\Candela`), where it has some.
fn short_text(dir: &str) -> Option<String> {
    let mut buf = vec![0u16; 32_768];
    // SAFETY: the text outlives the call, and the buffer goes with its length.
    let len = unsafe { GetShortPathNameW(&HSTRING::from(dir), Some(&mut buf)) } as usize;
    let short = String::from_utf16_lossy(buf.get(..len).filter(|s| !s.is_empty())?);
    (short != dir).then_some(short)
}

/// What this program knows of itself and of the folder it works on, for the rules in
/// `stopping.rs`.
struct Own {
    /// The folder, by its long and its short name.
    dir: String,
    short_dir: Option<String>,
    /// This program's file, as Windows shows it for a process.
    exe: Option<String>,
    /// The Windows session it runs in.
    session: Option<u32>,
    /// It runs with administrator rights (the part for all users).
    elevated: bool,
}

impl Own {
    fn new(dir: &Path) -> Self {
        let dir = dir_text(dir);
        Self {
            short_dir: short_text(&dir),
            dir,
            exe: image_path(std::process::id()),
            session: session_of(std::process::id()),
            elevated: crate::elevation::is_elevated(),
        }
    }

    /// Program file `path`, by the folder's long name if it is in there. A name is only
    /// ever compared: other programs' files may be anywhere, on a server too, where a
    /// program with administrator rights mustn't look.
    fn long(&self, path: Option<&str>) -> Option<String> {
        path.map(|p| stopping::by_long_name(p, self.short_dir.as_deref(), &self.dir))
    }

    /// Whether `p` runs from the folder and may be ended (not this program's own).
    fn may_end(&self, p: &Process) -> bool {
        let (path, exe) = (self.long(p.path.as_deref()), self.long(self.exe.as_deref()));
        stopping::may_end(p.pid, path.as_deref(), &self.dir, std::process::id(), exe.as_deref())
    }

    /// Whether the service `p` may be asked to stop.
    fn may_ask(&self, p: &Process) -> bool {
        // The session only matters, and is only looked up, without a path.
        let same_session =
            p.path.is_none() && self.session.is_some() && session_of(p.pid) == self.session;
        stopping::may_ask(self.long(p.path.as_deref()).as_deref(), &self.dir, same_session, self.elevated)
    }
}

/// The Windows session process `pid` runs in (each signed-in account has its own).
fn session_of(pid: u32) -> Option<u32> {
    let mut session = 0u32;
    // SAFETY: writes one number; needs no handle to the process.
    unsafe { ProcessIdToSessionId(pid, &mut session) }
        .ok()
        .map(|()| session)
}

/// The processes among `pids` still running (as the same program).
fn alive(pids: &[(u32, String)]) -> Vec<(u32, String)> {
    let now = snapshot();
    pids.iter()
        .filter(|(pid, name)| {
            now.iter()
                .any(|p| p.pid == *pid && p.name.eq_ignore_ascii_case(name))
        })
        .cloned()
        .collect()
}

/// Waits up to `timeout` for `pids` to end; returns those still running.
fn wait_gone(pids: &[(u32, String)], timeout: Duration) -> Vec<(u32, String)> {
    let deadline = Instant::now() + timeout;
    loop {
        let left = alive(pids);
        if left.is_empty() || Instant::now() >= deadline {
            return left;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn terminate(pid: u32) -> bool {
    // SAFETY: a terminate handle, used once and closed.
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_TERMINATE, false, pid) else {
            return false;
        };
        let ok = TerminateProcess(handle, 1).is_ok();
        let _ = CloseHandle(handle);
        ok
    }
}

/// The top-level windows of process `pid`.
fn windows_of(pid: u32) -> Vec<HWND> {
    struct Search {
        pid: u32,
        found: Vec<HWND>,
    }
    unsafe extern "system" fn each(hwnd: HWND, data: LPARAM) -> BOOL {
        // SAFETY: `data` is the Search below, alive for the whole enumeration.
        let search = unsafe { &mut *(data.0 as *mut Search) };
        let mut owner = 0u32;
        // SAFETY: a valid window handle from the enumeration.
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut owner)) };
        if owner == search.pid {
            search.found.push(hwnd);
        }
        BOOL(1)
    }
    let mut search = Search {
        pid,
        found: Vec::new(),
    };
    // SAFETY: the callback only touches `search` during the call.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut search as *mut Search as isize)) };
    search.found
}

/// Asks the tray app `pid` to end, the way Windows does at sign-out.
fn ask_app_to_close(pid: u32) {
    let close_app = LPARAM(ENDSESSION_CLOSEAPP as isize);
    for hwnd in windows_of(pid) {
        let mut result = 0usize;
        // SAFETY: messages without pointers, with a timeout against a hung program.
        unsafe {
            SendMessageTimeoutW(
                hwnd,
                WM_QUERYENDSESSION,
                WPARAM(0),
                close_app,
                SMTO_ABORTIFHUNG,
                2_000,
                Some(&mut result),
            );
            SendMessageTimeoutW(
                hwnd,
                WM_ENDSESSION,
                WPARAM(1),
                close_app,
                SMTO_ABORTIFHUNG,
                2_000,
                Some(&mut result),
            );
        }
    }
}

/// `GetExtendedTcpTable`'s signature.
type GetExtendedTcpTable =
    unsafe extern "system" fn(*mut c_void, *mut u32, BOOL, u32, TCP_TABLE_CLASS, u32) -> u32;

/// `GetExtendedTcpTable` from System32's `iphlpapi.dll`, looked up when first needed
/// instead of imported. Setup runs with administrator rights for an installation for
/// all users, from wherever it was started (usually Downloads, which any program of
/// the user can change), and Windows looks for a program's imported DLLs next to it
/// first, except for the ones it keeps loaded itself (KnownDLLs). iphlpapi.dll isn't
/// one of those, so a copy planted next to Setup would run with those rights. Every
/// other DLL Setup imports is one of them.
fn get_extended_tcp_table() -> Option<GetExtendedTcpTable> {
    static FOUND: OnceLock<Option<GetExtendedTcpTable>> = OnceLock::new();
    *FOUND.get_or_init(|| {
        // SAFETY: the DLL is loaded from System32 only and stays loaded; the function
        // found is GetExtendedTcpTable, which has the signature above.
        unsafe {
            let module = LoadLibraryExW(w!("iphlpapi.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            let found = GetProcAddress(module, s!("GetExtendedTcpTable"))?;
            Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, GetExtendedTcpTable>(found))
        }
    })
}

/// The addresses process `pid` listens on (wildcards as this machine's loopback).
fn listening(pid: u32) -> Vec<SocketAddr> {
    let mut out = Vec::new();
    let Some(get_table) = get_extended_tcp_table() else {
        return out;
    };
    for v6 in [false, true] {
        let family = if v6 { AF_INET6.0 } else { AF_INET.0 };
        let mut size = 0u32;
        // SAFETY: a size query, then a read into a buffer of at least that size; rows
        // are read within the count the table states.
        unsafe {
            let _ = get_table(
                std::ptr::null_mut(),
                &mut size,
                false.into(),
                family as u32,
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            );
            if size == 0 {
                continue;
            }
            let mut buf = vec![0u32; (size as usize).div_ceil(4) + 64];
            size = (buf.len() * 4) as u32;
            let status = get_table(
                buf.as_mut_ptr().cast(),
                &mut size,
                false.into(),
                family as u32,
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            );
            if status != NO_ERROR.0 {
                continue;
            }
            let count = buf[0] as usize;
            let row = if v6 {
                size_of::<MIB_TCP6ROW_OWNER_PID>()
            } else {
                size_of::<MIB_TCPROW_OWNER_PID>()
            };
            if 4 + count * row > buf.len() * 4 {
                continue;
            }
            let base = buf.as_ptr().cast::<u8>().add(4);
            let port_of = |dw: u32| u16::from_be(dw as u16);
            if v6 {
                for r in std::slice::from_raw_parts(base.cast::<MIB_TCP6ROW_OWNER_PID>(), count) {
                    if r.dwOwningPid == pid {
                        let ip = Ipv6Addr::from(r.ucLocalAddr);
                        let ip = if ip.is_unspecified() {
                            Ipv6Addr::LOCALHOST
                        } else {
                            ip
                        };
                        out.push(SocketAddr::new(IpAddr::V6(ip), port_of(r.dwLocalPort)));
                    }
                }
            } else {
                for r in std::slice::from_raw_parts(base.cast::<MIB_TCPROW_OWNER_PID>(), count) {
                    if r.dwOwningPid == pid {
                        let ip = Ipv4Addr::from(r.dwLocalAddr.to_ne_bytes());
                        let ip = if ip.is_unspecified() {
                            Ipv4Addr::LOCALHOST
                        } else {
                            ip
                        };
                        out.push(SocketAddr::new(IpAddr::V4(ip), port_of(r.dwLocalPort)));
                    }
                }
            }
        }
    }
    out
}

/// Has Candela's emergency service stand down until [`files_done`] or Setup's end
/// (see the module notes). Once is enough; a mark that can't be made is logged.
fn stand_down() {
    let mut held = STAND_DOWN_HELD.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if held.is_some() {
        return;
    }
    let (done, until_done) = mpsc::channel::<()>();
    let (made, is_made) = mpsc::channel::<Result<(), String>>();
    let thread = std::thread::Builder::new().name("stand-down".into()).spawn(move || {
        let mark = hold_mark();
        let _ = made.send(mark.as_ref().map(|_| ()).map_err(ToString::to_string));
        if let Ok(handle) = mark {
            // Until `files_done`, or Setup's end.
            let _ = until_done.recv();
            // SAFETY: the mutex this thread holds, let go of and closed once.
            unsafe {
                let _ = ReleaseMutex(handle);
                let _ = CloseHandle(handle);
            }
        }
    });
    let thread = thread.map_err(|e| e.to_string()).and_then(|thread| {
        // Only once it is held does Setup stop anything.
        let made = is_made.recv().unwrap_or_else(|_| Err("its thread ended".into()));
        made.map(|()| thread)
    });
    match thread {
        Ok(thread) => {
            crate::log::log!("Candela's emergency service stands down while Setup works");
            *held = Some((done, thread));
        }
        Err(e) => crate::log::log!("could not have Candela's emergency service stand down: {e}"),
    }
}

/// Makes the mark and holds it, on the thread that lets go of it.
fn hold_mark() -> windows::core::Result<HANDLE> {
    // Every account's emergency service may open it to see who made it and whether it
    // is held (READ_CONTROL and MUTANT_QUERY_STATE; it trusts only this account, the
    // administrators and the system, and the owner is whoever runs Setup, the
    // administrators when it has their rights). Without SYNCHRONIZE no other account
    // can take it.
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: SDDL text in, a descriptor Windows allocates out, freed below.
    let made = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            w!("D:(A;;0x00020001;;;WD)(A;;GA;;;SY)(A;;GA;;;BA)"),
            SDDL_REVISION_1,
            &mut descriptor,
            None,
        )
    };
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: false.into(),
    };
    let attributes = made.is_ok().then_some(&raw const attributes);
    // SAFETY: a named mutex made with attributes that live until the call returns.
    let mutex = unsafe { CreateMutexW(attributes, false, STAND_DOWN) };
    if made.is_ok() {
        // SAFETY: the descriptor made above, freed once.
        let _ = unsafe { LocalFree(Some(HLOCAL(descriptor.0))) };
    }
    let handle = mutex?;
    // Taken now rather than when made, so that one which was there already is taken
    // too; one another Setup holds stays held by it, which has the guards stand down
    // just as well.
    // SAFETY: the handle made above, with every right to it.
    let _ = unsafe { WaitForSingleObject(handle, 0) };
    Ok(handle)
}

/// Candela's files are in place (or Setup is done with them): its emergency service
/// may start again.
pub fn files_done() {
    let held = STAND_DOWN_HELD.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
    if let Some((done, thread)) = held {
        let _ = done.send(());
        let _ = thread.join();
    }
}

/// What each Candela service running from `dir`, one [`stop_candela`] would ask to
/// stop, is writing now (`None` for one that doesn't say).
fn services_writing(dir: &Path) -> Vec<Option<http::Writing>> {
    let own = Own::new(dir);
    let local = super::env_dir("LOCALAPPDATA");
    let instance = local.as_deref().and_then(crate::instance_file::read);
    let token = local.as_deref().and_then(|d| crate::local_token_file::read(d).ok());
    let signer = instance.as_ref().zip(token.as_deref());
    processes()
        .into_iter()
        .filter(|p| p.name.eq_ignore_ascii_case(SERVICE) && own.may_ask(p))
        .map(|p| {
            let addr = listening(p.pid).into_iter().find(|a| http::is_candela(*a));
            addr.and_then(|a| http::writing(a, signer))
        })
        .collect()
}

/// Whether a Candela service running from `dir` is writing a screen's memory now: the
/// part with administrator rights then waits for it, and the page says so beforehand.
pub fn writing_memory(dir: &Path) -> bool {
    services_writing(dir).iter().flatten().any(|w| w.memory)
}

/// Why Candela running from any of `dirs` must not be stopped now, if it mustn't: a
/// manufacturer's package writes a device's firmware ([`stopping::refuses`]). Setup
/// and the uninstaller then stop and change nothing, as Candela's own update waits.
pub fn firmware_refusal(dirs: &[&Path]) -> Option<Said> {
    let writing: Vec<_> = dirs.iter().flat_map(|d| services_writing(d)).collect();
    stopping::refuses(&writing).then(|| {
        crate::log::log!("a device's firmware is being updated: Candela is left as it is");
        say(&problems::FIRMWARE)
    })
}

/// Whether the tray app or the service runs from `dir` (one [`stop_candela`] would
/// stop): after a failure Setup starts it again.
pub fn candela_runs(dir: &Path) -> bool {
    let own = Own::new(dir);
    processes().iter().any(|p| {
        (p.name.eq_ignore_ascii_case(APP) && own.may_end(p))
            || (p.name.eq_ignore_ascii_case(SERVICE) && own.may_ask(p))
    })
}

/// Stops every Candela program running from `dir` (see the module notes). Returns a
/// note for each one still running afterwards, or, before anything is stopped, why
/// nothing may be ([`firmware_refusal`]).
pub fn stop_candela(dir: &Path, status: &dyn Fn(&Text)) -> Result<Vec<Said>, Said> {
    stop(dir, status, false)
}

/// [`stop_candela`] before Candela's files are removed: a service that had to be ended
/// by force (another account's, whose token this one doesn't have) is ended with the
/// emergency service let go of its mark, so it hands the fans back to the board
/// first, and is waited for ([`stopping::sweep`]).
pub fn stop_candela_to_remove(dir: &Path, status: &dyn Fn(&Text)) -> Result<Vec<Said>, Said> {
    stop(dir, status, true)
}

fn stop(dir: &Path, status: &dyn Fn(&Text), removing: bool) -> Result<Vec<Said>, Said> {
    if let Some(refusal) = firmware_refusal(&[dir]) {
        return Err(refusal);
    }
    stand_down();
    let own = Own::new(dir);
    let mut notes = Vec::new();
    let about = |what: &Text, name: &str, pid: u32| say(what).with("name", name).with("pid", pid);

    // 1. The tray app.
    let apps: Vec<(u32, String)> = processes()
        .into_iter()
        .filter(|p| p.name.eq_ignore_ascii_case(APP) && own.may_end(p))
        .map(|p| (p.pid, p.name))
        .collect();
    if !apps.is_empty() {
        status(&steps::CLOSING_APP);
        crate::log::log!("closing the tray app (processes {apps:?})");
        for (pid, _) in &apps {
            ask_app_to_close(*pid);
        }
        for (pid, name) in wait_gone(&apps, APP_TIMEOUT) {
            crate::log::log!("the tray app (process {pid}) did not close; ending it");
            if !terminate(pid) {
                notes.push(about(&problems::NOT_CLOSED, &name, pid));
            }
        }
    }

    // 2. The service, over HTTP.
    let services: Vec<Process> = processes()
        .into_iter()
        .filter(|p| p.name.eq_ignore_ascii_case(SERVICE) && own.may_ask(p))
        .collect();
    let mut asked = Vec::new();
    // How long a stop waits for a screen's memory first, the longest of them.
    let mut flash_wait: Option<Duration> = None;
    // This account's instance file and local token: the token goes to a service
    // only once it proves it is the one the file names (see http.rs).
    let local = super::env_dir("LOCALAPPDATA");
    let instance = local.as_deref().and_then(crate::instance_file::read);
    let token = local.as_deref().and_then(|d| crate::local_token_file::read(d).ok());
    let signer = instance.as_ref().zip(token.as_deref());
    for p in &services {
        for addr in listening(p.pid) {
            if http::is_candela(addr) {
                let writing = http::writing(addr, signer);
                match http::shutdown(addr, signer) {
                    Ok(answered) => {
                        crate::log::log!("asked the service (process {}) at {addr} to stop", p.pid);
                        asked.push((p.pid, p.name.clone()));
                        if let Some(wait) = stopping::flash_wait(writing, answered) {
                            crate::log::log!(
                                "the service writes a screen's memory and waits up to {} s for it before it stops",
                                wait.as_secs()
                            );
                            flash_wait = flash_wait.max(Some(wait));
                        }
                    }
                    Err(e) => crate::log::log!("could not ask the service to stop: {e}"),
                }
                break;
            }
        }
    }
    if !asked.is_empty() {
        let timeout = SERVICE_TIMEOUT + flash_wait.unwrap_or_default();
        status(if flash_wait.is_some() { &steps::WAITING_FOR_SCREEN } else { &steps::STOPPING_SERVICE });
        for (pid, _) in wait_gone(&asked, timeout) {
            crate::log::log!("the service (process {pid}) did not stop within {} s", timeout.as_secs());
        }
    }

    // 3. Whatever else still runs from the folder: when the files go and a service
    // didn't stop, the emergency service hands its fans back first.
    let rest: Vec<((u32, String), bool, bool)> = processes()
        .into_iter()
        .filter(|p| own.may_end(p))
        .map(|p| {
            let candela = p.name.eq_ignore_ascii_case(SERVICE);
            let service = candela && removing && listening(p.pid).into_iter().any(http::is_candela);
            ((p.pid, p.name), candela, service)
        })
        .collect();
    let sweep = stopping::sweep(rest, removing);
    let end = |list: &[(u32, String)]| {
        for (pid, name) in list {
            crate::log::log!("ending {name} (process {pid})");
            terminate(*pid);
        }
    };
    end(&sweep.first);
    let mut ended = sweep.first.clone();
    if !sweep.services.is_empty() {
        let _ = wait_gone(&sweep.first, Duration::from_secs(5));
        status(&steps::HANDING_FANS_BACK);
        crate::log::log!("the service had to be ended by force: the emergency service hands the fans back first");
        files_done();
        end(&sweep.services);
        let _ = wait_gone(&sweep.services, Duration::from_secs(5));
        let left = wait_gone(&sweep.after_rescue, stopping::RESCUE_WAIT);
        if !left.is_empty() {
            crate::log::log!("still running after {} s: {left:?}", stopping::RESCUE_WAIT.as_secs());
        }
        stand_down();
        end(&left);
        ended.extend(sweep.services);
        ended.extend(left);
    } else {
        end(&sweep.after_rescue);
        ended.extend(sweep.after_rescue);
    }
    for (pid, name) in wait_gone(&ended, Duration::from_secs(5)) {
        notes.push(about(&problems::NOT_ENDED, &name, pid));
    }
    // A service whose path isn't shown and that did not stop when asked.
    for (pid, name) in alive(&asked) {
        notes.push(about(&problems::STILL_RUNNING, &name, pid));
    }
    Ok(notes)
}
