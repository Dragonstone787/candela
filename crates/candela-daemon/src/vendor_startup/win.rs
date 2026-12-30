//! Windows' side of `vendor_startup.rs`: the Run keys, the Startup folders, the
//! Task Scheduler, the service manager and Store apps' startup task states are
//! read (section 3 of docs/protocols/windows-autostart.md), and the writes of
//! [`Write`] made, each with one call and nothing else: a "Startup apps" value
//! set or removed, a task's Enabled flag, a service's start type or delayed flag.

use super::{ApprovedAt, Env, Found, Host, Kind, Switch, Write, WriteError};
use crate::system::win::{Com, task_folder};
use windows::Win32::Foundation::{
    E_ACCESSDENIED, ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_INSUFFICIENT_BUFFER, ERROR_MORE_DATA,
    ERROR_SERVICE_DOES_NOT_EXIST, ERROR_SERVICE_MARKED_FOR_DELETE, ERROR_SUCCESS, HLOCAL, LocalFree, VARIANT_BOOL,
    WIN32_ERROR,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, KEY_READ, KEY_SET_VALUE, KEY_WOW64_32KEY,
    KEY_WOW64_64KEY, REG_BINARY, REG_DWORD, REG_EXPAND_SZ, REG_OPTION_NON_VOLATILE, REG_SAM_FLAGS, REG_SZ,
    REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegEnumKeyExW, RegEnumValueW, RegOpenKeyExW,
    RegQueryValueExW, RegSetValueExW,
};
use windows::Win32::System::Services::{
    CloseServiceHandle, ChangeServiceConfig2W, ChangeServiceConfigW, ENUM_SERVICE_STATUS_PROCESSW, ENUM_SERVICE_TYPE,
    EnumServicesStatusExW, OpenSCManagerW, OpenServiceW, QUERY_SERVICE_CONFIGW, QueryServiceConfig2W,
    QueryServiceConfigW, SC_ENUM_PROCESS_INFO, SC_HANDLE, SC_MANAGER_CONNECT, SC_MANAGER_ENUMERATE_SERVICE,
    SERVICE_CHANGE_CONFIG, SERVICE_CONFIG_DELAYED_AUTO_START_INFO, SERVICE_DELAYED_AUTO_START_INFO, SERVICE_ERROR,
    SERVICE_NO_CHANGE, SERVICE_QUERY_CONFIG, SERVICE_START_TYPE, SERVICE_STATE_ALL, SERVICE_WIN32,
};
use windows::Win32::System::TaskScheduler::{
    IExecAction, IRegisteredTask, ITaskFolder, TASK_ACTION_EXEC, TASK_ACTION_TYPE, TASK_ENUM_HIDDEN,
    TASK_TRIGGER_BOOT, TASK_TRIGGER_LOGON, TASK_TRIGGER_SESSION_STATE_CHANGE, TASK_TRIGGER_TYPE2,
};
use windows::Win32::System::Variant::VARIANT;
use windows::core::{BSTR, HSTRING, Interface, PCWSTR, PWSTR};

/// The PC Candela runs on.
pub struct WinHost;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";
/// Store apps' startup task states, per family and task id (section 3.5).
const APP_DATA: &str =
    r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData";

/// A "Startup apps" value's key: hive, path, and the 64-bit view for the
/// machine's (Candela is a 64-bit program; the 32-bit Run key has its own
/// `Run32` switch there).
fn approved_key(at: ApprovedAt) -> (HKEY, String, REG_SAM_FLAGS) {
    let (root, sub) = match at {
        ApprovedAt::UserRun => (HKEY_CURRENT_USER, "Run"),
        ApprovedAt::MachineRun => (HKEY_LOCAL_MACHINE, "Run"),
        ApprovedAt::MachineRun32 => (HKEY_LOCAL_MACHINE, "Run32"),
        ApprovedAt::UserStartupFolder => (HKEY_CURRENT_USER, "StartupFolder"),
        ApprovedAt::MachineStartupFolder => (HKEY_LOCAL_MACHINE, "StartupFolder"),
    };
    (root, format!(r"{APPROVED}\{sub}"), KEY_WOW64_64KEY)
}

/// An open registry key, closed when dropped.
struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: opened by `open`/`create`, closed once.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

fn open(root: HKEY, path: &str, access: REG_SAM_FLAGS) -> Result<Key, WIN32_ERROR> {
    let mut key = HKEY::default();
    // SAFETY: `key` receives the opened key, closed by `Key`.
    let rc = unsafe { RegOpenKeyExW(root, &HSTRING::from(path), None, access, &mut key) };
    if rc == ERROR_SUCCESS { Ok(Key(key)) } else { Err(rc) }
}

/// A value's type and bytes; `Ok(None)` when there is none.
fn query(key: &Key, name: &str) -> Result<Option<(REG_VALUE_TYPE, Vec<u8>)>, WIN32_ERROR> {
    let name = HSTRING::from(name);
    let mut len = 0u32;
    let mut kind = REG_VALUE_TYPE::default();
    // SAFETY: asking for the size only.
    let rc = unsafe { RegQueryValueExW(key.0, &name, None, Some(&mut kind), None, Some(&mut len)) };
    if rc == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    if rc != ERROR_SUCCESS && rc != ERROR_MORE_DATA {
        return Err(rc);
    }
    let mut buf = vec![0u8; len as usize];
    // SAFETY: the buffer holds `len` bytes.
    let rc = unsafe { RegQueryValueExW(key.0, &name, None, Some(&mut kind), Some(buf.as_mut_ptr()), Some(&mut len)) };
    if rc != ERROR_SUCCESS {
        return Err(rc);
    }
    buf.truncate(len as usize);
    Ok(Some((kind, buf)))
}

/// UTF-16 bytes as text, up to the first NUL.
fn text(bytes: &[u8]) -> String {
    let wide: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let end = wide.iter().position(|&c| c == 0).unwrap_or(wide.len());
    String::from_utf16_lossy(&wide[..end])
}

/// The string values of a key: (name, command).
fn string_values(root: HKEY, path: &str, view: REG_SAM_FLAGS) -> Vec<(String, String)> {
    let Ok(key) = open(root, path, KEY_READ | view) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut name = vec![0u16; 16_384];
    let mut data = vec![0u8; 65_536];
    for index in 0..4096u32 {
        let mut name_len = name.len() as u32;
        let mut data_len = data.len() as u32;
        let mut kind = 0u32;
        // SAFETY: both buffers hold the lengths given.
        let rc = unsafe {
            RegEnumValueW(
                key.0,
                index,
                Some(PWSTR(name.as_mut_ptr())),
                &mut name_len,
                None,
                Some(&mut kind),
                Some(data.as_mut_ptr()),
                Some(&mut data_len),
            )
        };
        if rc == ERROR_MORE_DATA {
            continue;
        }
        if rc != ERROR_SUCCESS {
            break;
        }
        if kind != REG_SZ.0 && kind != REG_EXPAND_SZ.0 {
            continue;
        }
        let value = String::from_utf16_lossy(&name[..name_len as usize]);
        out.push((value, text(&data[..data_len as usize])));
    }
    out
}

fn subkeys(root: HKEY, path: &str) -> Vec<String> {
    let Ok(key) = open(root, path, KEY_READ) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut buf = [0u16; 512];
    for index in 0..20_000u32 {
        let mut len = buf.len() as u32;
        // SAFETY: `buf` holds `len` characters.
        let rc = unsafe { RegEnumKeyExW(key.0, index, Some(PWSTR(buf.as_mut_ptr())), &mut len, None, None, None, None) };
        if rc == ERROR_MORE_DATA {
            continue;
        }
        if rc != ERROR_SUCCESS {
            break;
        }
        out.push(String::from_utf16_lossy(&buf[..len as usize]));
    }
    out
}

/// A "Startup apps" value now: `Some(None)` without one, `None` when it can't be read.
fn approved_value(at: ApprovedAt, name: &str) -> Option<Option<Vec<u8>>> {
    let (root, path, view) = approved_key(at);
    match open(root, &path, KEY_QUERY_VALUE | view) {
        Ok(key) => query(&key, name).ok().map(|v| v.map(|(_, bytes)| bytes)),
        Err(rc) if rc == ERROR_FILE_NOT_FOUND => Some(None),
        Err(_) => None,
    }
}

fn win32_error(rc: WIN32_ERROR) -> WriteError {
    match rc {
        ERROR_ACCESS_DENIED => WriteError::Denied,
        ERROR_FILE_NOT_FOUND | ERROR_SERVICE_DOES_NOT_EXIST | ERROR_SERVICE_MARKED_FOR_DELETE => WriteError::Gone,
        other => WriteError::Failed(format!("Windows error {}", other.0)),
    }
}

fn com_error(e: &windows::core::Error) -> WriteError {
    if e.code() == E_ACCESSDENIED {
        WriteError::Denied
    } else if e.code() == ERROR_FILE_NOT_FOUND.to_hresult() {
        WriteError::Gone
    } else {
        WriteError::Failed(e.message())
    }
}

/// The Run keys' values (section 2): this user's, the machine's, and the
/// machine's for 32-bit programs. RunOnce is never read (section 11).
fn run_values(out: &mut Vec<Found>) {
    for (kind, root, view, at) in [
        (Kind::RunUser, HKEY_CURRENT_USER, REG_SAM_FLAGS(0), ApprovedAt::UserRun),
        (Kind::RunMachine, HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY, ApprovedAt::MachineRun),
        (Kind::RunMachine32, HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY, ApprovedAt::MachineRun32),
    ] {
        for (name, command) in string_values(root, RUN, view) {
            let Some(value) = approved_value(at, &name) else {
                continue;
            };
            out.push(Found { kind, name, label: None, command, program: None, switch: Switch::Approved(value) });
        }
    }
}

/// A known folder's path (section 3.2: never built by hand).
pub(crate) fn known_folder(id: &windows::core::GUID) -> Option<std::path::PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    // SAFETY: Windows allocates the string, freed below.
    let path = unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) }.ok()?;
    // SAFETY: a NUL-terminated string from Windows.
    let text = unsafe { path.to_string() }.ok();
    // SAFETY: allocated by SHGetKnownFolderPath.
    unsafe { CoTaskMemFree(Some(path.0 as *const _)) };
    text.map(std::path::PathBuf::from)
}

/// A shortcut's target and arguments. COM must be set up on this thread.
pub(crate) fn shortcut(path: &std::path::Path) -> Option<(String, String)> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    // SAFETY: COM calls on objects created here; the buffers outlive the calls.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let file: IPersistFile = link.cast().ok()?;
        file.Load(&HSTRING::from(path.as_os_str()), STGM_READ).ok()?;
        let mut target = [0u16; 1024];
        link.GetPath(&mut target, std::ptr::null_mut(), 0).ok()?;
        let mut args = [0u16; 1024];
        let _ = link.GetArguments(&mut args);
        let s = |b: &[u16]| String::from_utf16_lossy(&b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())]);
        Some((s(&target), s(&args)))
    }
}

/// The files in this user's and all users' Startup folders.
fn startup_files(out: &mut Vec<Found>) {
    use windows::Win32::UI::Shell::{FOLDERID_CommonStartup, FOLDERID_Startup};
    let _com = Com::init();
    for (kind, id, at) in [
        (Kind::StartupUser, FOLDERID_Startup, ApprovedAt::UserStartupFolder),
        (Kind::StartupAll, FOLDERID_CommonStartup, ApprovedAt::MachineStartupFolder),
    ] {
        let Some(dir) = known_folder(&id) else {
            continue;
        };
        let Ok(files) = std::fs::read_dir(&dir) else {
            continue;
        };
        for file in files.flatten() {
            let path = file.path();
            let name = file.file_name().to_string_lossy().into_owned();
            if !path.is_file() || name.eq_ignore_ascii_case("desktop.ini") {
                continue;
            }
            let (program, command) = if name.to_lowercase().ends_with(".lnk") {
                match shortcut(&path) {
                    Some((target, args)) if !target.is_empty() => {
                        let command = format!("\"{target}\" {args}").trim().to_string();
                        (target, command)
                    }
                    _ => continue,
                }
            } else {
                let p = path.to_string_lossy().into_owned();
                (p.clone(), p)
            };
            let Some(value) = approved_value(at, &name) else {
                continue;
            };
            out.push(Found { kind, name, label: None, command, program: Some(program), switch: Switch::Approved(value) });
        }
    }
}

/// Whether a task starts at sign-in, at boot or when a session connects, and its
/// first program with arguments.
fn task_facts(task: &IRegisteredTask) -> Option<(bool, String, String)> {
    // SAFETY: COM calls on a valid task; the out parameters are set by them.
    unsafe {
        let def = task.Definition().ok()?;
        let triggers = def.Triggers().ok()?;
        let mut count = 0i32;
        triggers.Count(&mut count).ok()?;
        let mut starts = false;
        for i in 1..=count {
            let Ok(t) = triggers.get_Item(i) else { continue };
            let mut kind = TASK_TRIGGER_TYPE2::default();
            if t.Type(&mut kind).is_ok()
                && [TASK_TRIGGER_LOGON, TASK_TRIGGER_BOOT, TASK_TRIGGER_SESSION_STATE_CHANGE].contains(&kind)
            {
                starts = true;
            }
        }
        let actions = def.Actions().ok()?;
        actions.Count(&mut count).ok()?;
        for i in 1..=count {
            let Ok(a) = actions.get_Item(i) else { continue };
            let mut kind = TASK_ACTION_TYPE::default();
            if a.Type(&mut kind).is_err() || kind != TASK_ACTION_EXEC {
                continue;
            }
            let exec: IExecAction = a.cast().ok()?;
            let (mut path, mut args) = (BSTR::new(), BSTR::new());
            exec.Path(&mut path).ok()?;
            let _ = exec.Arguments(&mut args);
            let path = path.display().to_string();
            if path.trim().is_empty() {
                continue;
            }
            return Some((starts, path, args.display().to_string()));
        }
        None
    }
}

/// Whether a task path is under Windows' own folder (never touched, section 11).
fn windows_task(path: &str) -> bool {
    let lower = path.to_lowercase();
    lower == "\\microsoft" || lower.starts_with("\\microsoft\\")
}

/// The tasks of `folder` and its subfolders that start with Windows and run a
/// program. Windows' own folder is skipped.
fn tasks_in(folder: &ITaskFolder, out: &mut Vec<Found>, depth: u32) {
    // SAFETY: COM calls on a valid folder and the objects it returns.
    unsafe {
        if let Ok(tasks) = folder.GetTasks(TASK_ENUM_HIDDEN.0) {
            let count = tasks.Count().unwrap_or(0);
            for i in 1..=count {
                let Ok(task) = tasks.get_Item(&VARIANT::from(i)) else { continue };
                let Ok(path) = task.Path() else { continue };
                let path = path.display().to_string();
                if windows_task(&path) {
                    continue;
                }
                let Some((true, program, args)) = task_facts(&task) else { continue };
                let enabled = task.Enabled().is_ok_and(|e| e.as_bool());
                let command = format!("\"{program}\" {args}").trim().to_string();
                out.push(Found {
                    kind: Kind::Task,
                    name: path,
                    label: None,
                    command,
                    program: Some(program),
                    switch: Switch::Task { enabled },
                });
            }
        }
        if depth > 16 {
            return;
        }
        if let Ok(folders) = folder.GetFolders(0) {
            let count = folders.Count().unwrap_or(0);
            for i in 1..=count {
                let Ok(sub) = folders.get_Item(&VARIANT::from(i)) else { continue };
                let Ok(path) = sub.Path() else { continue };
                if windows_task(&path.display().to_string()) {
                    continue;
                }
                tasks_in(&sub, out, depth + 1);
            }
        }
    }
}

fn tasks(out: &mut Vec<Found>) {
    let _com = Com::init();
    if let Ok(root) = task_folder() {
        tasks_in(&root, out, 0);
    }
}

/// A service manager or service handle, closed when dropped.
struct Sc(SC_HANDLE);

impl Drop for Sc {
    fn drop(&mut self) {
        // SAFETY: opened here, closed once.
        let _ = unsafe { CloseServiceHandle(self.0) };
    }
}

fn manager(access: u32) -> Result<Sc, WriteError> {
    // SAFETY: the handle is closed by `Sc`.
    unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), access) }.map(Sc).map_err(|e| com_error(&e))
}

fn service_handle(scm: &Sc, name: &str, access: u32) -> Result<Sc, WriteError> {
    // SAFETY: the handle is closed by `Sc`.
    unsafe { OpenServiceW(scm.0, &HSTRING::from(name), access) }.map(Sc).map_err(|e| {
        let code = WIN32_ERROR::from_error(&e).unwrap_or(WIN32_ERROR(0));
        if code.0 != 0 { win32_error(code) } else { com_error(&e) }
    })
}

/// A service's type, start type, program and display name.
struct ServiceConfig {
    kind: u32,
    start: u32,
    program: String,
    display: String,
}

fn service_config(svc: &Sc) -> Option<ServiceConfig> {
    let mut needed = 0u32;
    // SAFETY: asking for the size first; the buffer is then sized and aligned for
    // the structure Windows writes into it, and read as that structure.
    unsafe {
        let _ = QueryServiceConfigW(svc.0, None, 0, &mut needed);
        if needed == 0 || needed > 64 * 1024 {
            return None;
        }
        let mut buf = vec![0u64; (needed as usize).div_ceil(8)];
        let config = buf.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
        QueryServiceConfigW(svc.0, Some(config), needed, &mut needed).ok()?;
        let c = &*config;
        Some(ServiceConfig {
            kind: c.dwServiceType.0,
            start: c.dwStartType.0,
            program: c.lpBinaryPathName.to_string().unwrap_or_default(),
            display: c.lpDisplayName.to_string().unwrap_or_default(),
        })
    }
}

fn delayed(svc: &Sc) -> bool {
    let mut info = SERVICE_DELAYED_AUTO_START_INFO::default();
    let mut needed = 0u32;
    // SAFETY: the buffer is the structure's size.
    let bytes = unsafe {
        std::slice::from_raw_parts_mut((&raw mut info).cast::<u8>(), size_of::<SERVICE_DELAYED_AUTO_START_INFO>())
    };
    // SAFETY: a correctly sized buffer.
    unsafe { QueryServiceConfig2W(svc.0, SERVICE_CONFIG_DELAYED_AUTO_START_INFO, Some(bytes), &mut needed) }.is_ok()
        && info.fDelayedAutostart.as_bool()
}

/// Kernel and file-system drivers: never listed, never touched (section 11).
fn driver(kind: u32) -> bool {
    kind & 0x3 != 0
}

/// Every Win32 service in every state, but drivers.
fn services(out: &mut Vec<Found>) {
    let Ok(scm) = manager(SC_MANAGER_CONNECT | SC_MANAGER_ENUMERATE_SERVICE) else {
        return;
    };
    let mut names = Vec::new();
    // SAFETY: the buffer is sized by the first call and read as the array of
    // structures the API wrote into it.
    unsafe {
        let (mut needed, mut count, mut resume) = (0u32, 0u32, 0u32);
        let _ = EnumServicesStatusExW(scm.0, SC_ENUM_PROCESS_INFO, SERVICE_WIN32, SERVICE_STATE_ALL, None, &mut needed, &mut count, Some(&raw mut resume), PCWSTR::null());
        let mut buf = vec![0u64; (needed as usize).div_ceil(8) + 64];
        let bytes = std::slice::from_raw_parts_mut(buf.as_mut_ptr().cast::<u8>(), buf.len() * 8);
        resume = 0;
        if EnumServicesStatusExW(scm.0, SC_ENUM_PROCESS_INFO, SERVICE_WIN32, SERVICE_STATE_ALL, Some(bytes), &mut needed, &mut count, Some(&raw mut resume), PCWSTR::null()).is_ok() {
            let list = std::slice::from_raw_parts(buf.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>(), count as usize);
            for s in list {
                if let Ok(name) = s.lpServiceName.to_string() {
                    names.push(name);
                }
            }
        }
    }
    for name in names {
        let Ok(svc) = service_handle(&scm, &name, SERVICE_QUERY_CONFIG) else {
            continue;
        };
        let Some(c) = service_config(&svc) else {
            continue;
        };
        if driver(c.kind) {
            continue;
        }
        let delayed = delayed(&svc);
        out.push(Found {
            kind: Kind::Service,
            label: (!c.display.is_empty()).then_some(c.display),
            program: Some(super::known::program_of(&c.program)),
            command: c.program,
            name,
            switch: Switch::Service { start: c.start, delayed },
        });
    }
}

fn read_service(name: &str) -> Option<Switch> {
    let scm = manager(SC_MANAGER_CONNECT).ok()?;
    let svc = service_handle(&scm, name, SERVICE_QUERY_CONFIG).ok()?;
    let c = service_config(&svc)?;
    (!driver(c.kind)).then(|| Switch::Service { start: c.start, delayed: delayed(&svc) })
}

/// Changes a service's start type or delayed flag, nothing else: "no change" for
/// its type and error control, no strings (section 6). Drivers and boot or
/// system start types are refused.
fn write_service(name: &str, start: Option<u32>, delayed_flag: Option<bool>) -> Result<(), WriteError> {
    let scm = manager(SC_MANAGER_CONNECT)?;
    let svc = service_handle(&scm, name, SERVICE_CHANGE_CONFIG | SERVICE_QUERY_CONFIG)?;
    let c = service_config(&svc).ok_or_else(|| WriteError::Failed("its configuration can't be read".into()))?;
    if driver(c.kind) || c.start < 2 {
        return Err(WriteError::Failed("a driver or a service Windows starts at boot: left alone".into()));
    }
    // SAFETY: plain values and null strings; the structure outlives the call.
    unsafe {
        if let Some(start) = start {
            ChangeServiceConfigW(
                svc.0,
                ENUM_SERVICE_TYPE(SERVICE_NO_CHANGE),
                SERVICE_START_TYPE(start),
                SERVICE_ERROR(SERVICE_NO_CHANGE),
                PCWSTR::null(),
                PCWSTR::null(),
                None,
                PCWSTR::null(),
                PCWSTR::null(),
                PCWSTR::null(),
                PCWSTR::null(),
            )
            .map_err(|e| service_error(&e))?;
        }
        if let Some(flag) = delayed_flag {
            let info = SERVICE_DELAYED_AUTO_START_INFO { fDelayedAutostart: flag.into() };
            ChangeServiceConfig2W(svc.0, SERVICE_CONFIG_DELAYED_AUTO_START_INFO, Some((&raw const info).cast()))
                .map_err(|e| service_error(&e))?;
        }
    }
    Ok(())
}

fn service_error(e: &windows::core::Error) -> WriteError {
    match WIN32_ERROR::from_error(e) {
        Some(code) => win32_error(code),
        None => com_error(e),
    }
}

/// A Store app's startup task: its program and name from the installed package's
/// manifest; `None` for packages that aren't installed (left-overs Task Manager
/// hides, section 3.5) or tasks it doesn't declare.
fn package_task(family: &str, task_id: &str) -> Option<(String, Option<String>)> {
    use windows::Win32::Storage::Packaging::Appx::{GetPackagePathByFullName, GetPackagesByPackageFamily};
    let family = HSTRING::from(family);
    // SAFETY: sizes first, then buffers of those sizes.
    let dir = unsafe {
        let (mut count, mut len) = (0u32, 0u32);
        let rc = GetPackagesByPackageFamily(&family, &mut count, None, &mut len, None);
        if rc != ERROR_INSUFFICIENT_BUFFER || count == 0 {
            return None;
        }
        let mut names = vec![PWSTR::null(); count as usize];
        let mut buf = vec![0u16; len as usize];
        if GetPackagesByPackageFamily(&family, &mut count, Some(names.as_mut_ptr()), &mut len, Some(PWSTR(buf.as_mut_ptr()))) != ERROR_SUCCESS {
            return None;
        }
        let full = names.first()?.to_string().ok()?;
        let full = HSTRING::from(full);
        let mut plen = 0u32;
        if GetPackagePathByFullName(&full, &mut plen, None) != ERROR_INSUFFICIENT_BUFFER {
            return None;
        }
        let mut path = vec![0u16; plen as usize];
        if GetPackagePathByFullName(&full, &mut plen, Some(PWSTR(path.as_mut_ptr()))) != ERROR_SUCCESS {
            return None;
        }
        let end = path.iter().position(|&c| c == 0).unwrap_or(path.len());
        std::path::PathBuf::from(String::from_utf16_lossy(&path[..end]))
    };
    let manifest = std::fs::read_to_string(dir.join("AppxManifest.xml")).ok()?;
    let (exe, name) = super::manifest_task(&manifest, task_id)?;
    Some((dir.join(exe.replace('/', "\\")).to_string_lossy().into_owned(), name))
}

/// This user's Store apps' startup tasks.
fn packaged(out: &mut Vec<Found>) {
    for family in subkeys(HKEY_CURRENT_USER, APP_DATA) {
        let family_key = format!(r"{APP_DATA}\{family}");
        for task in subkeys(HKEY_CURRENT_USER, &family_key) {
            let Ok(key) = open(HKEY_CURRENT_USER, &format!(r"{family_key}\{task}"), KEY_QUERY_VALUE) else {
                continue;
            };
            let state = match query(&key, "State") {
                Ok(Some((kind, bytes))) if kind == REG_DWORD && bytes.len() >= 4 => {
                    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
                }
                _ => continue,
            };
            let Some((program, label)) = package_task(&family, &task) else {
                continue;
            };
            out.push(Found {
                kind: Kind::Packaged,
                name: format!("{family}!{task}"),
                label,
                command: program.clone(),
                program: Some(program),
                switch: Switch::Packaged { state },
            });
        }
    }
}

/// Sets or removes a "Startup apps" value. Setting creates the key when missing
/// (section 6); removing a value that is gone already is done.
fn write_approved(at: ApprovedAt, name: &str, bytes: Option<&[u8]>) -> Result<(), WriteError> {
    let (root, path, view) = approved_key(at);
    let key = match bytes {
        Some(_) => {
            let mut key = HKEY::default();
            // SAFETY: `key` receives the key, closed by `Key`.
            let rc = unsafe {
                RegCreateKeyExW(root, &HSTRING::from(path.as_str()), None, PCWSTR::null(), REG_OPTION_NON_VOLATILE, KEY_SET_VALUE | view, None, &mut key, None)
            };
            if rc != ERROR_SUCCESS {
                return Err(win32_error(rc));
            }
            Key(key)
        }
        None => match open(root, &path, KEY_SET_VALUE | view) {
            Ok(key) => key,
            Err(rc) if rc == ERROR_FILE_NOT_FOUND => return Ok(()),
            Err(rc) => return Err(win32_error(rc)),
        },
    };
    let name = HSTRING::from(name);
    // SAFETY: an open key; the bytes outlive the call.
    let rc = unsafe {
        match bytes {
            Some(b) => RegSetValueExW(key.0, &name, None, REG_BINARY, Some(b)),
            None => RegDeleteValueW(key.0, &name),
        }
    };
    match rc {
        ERROR_SUCCESS => Ok(()),
        ERROR_FILE_NOT_FOUND if bytes.is_none() => Ok(()),
        rc => Err(win32_error(rc)),
    }
}

fn find_task(path: &str) -> Result<IRegisteredTask, WriteError> {
    let root = task_folder().map_err(|e| com_error(&e))?;
    // SAFETY: a COM call on a valid folder.
    unsafe { root.GetTask(&BSTR::from(path)) }.map_err(|e| com_error(&e))
}

/// The signed-in user's name and domain, and this process's.
fn same_account() -> Option<bool> {
    use windows::Win32::Security::Authorization::ConvertStringSidToSidW;
    use windows::Win32::Security::{LookupAccountSidW, PSID, SID_NAME_USE};
    use windows::Win32::System::RemoteDesktop::{
        WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTSDomainName, WTSFreeMemory, WTSQuerySessionInformationW,
        WTSUserName,
    };
    let session = |class| -> Option<String> {
        let mut buf = PWSTR::null();
        let mut len = 0u32;
        // SAFETY: Windows allocates the string, freed below.
        unsafe { WTSQuerySessionInformationW(Some(WTS_CURRENT_SERVER_HANDLE), WTS_CURRENT_SESSION, class, &mut buf, &mut len) }.ok()?;
        // SAFETY: a NUL-terminated string from Windows, then freed once.
        let text = unsafe { buf.to_string() }.ok();
        unsafe { WTSFreeMemory(buf.0.cast()) };
        text
    };
    let (user, domain) = (session(WTSUserName)?, session(WTSDomainName)?);
    let sid_text = crate::system::win::account_sid()?;
    let mut sid = PSID::default();
    // SAFETY: Windows allocates the SID, freed with LocalFree below.
    unsafe { ConvertStringSidToSidW(&HSTRING::from(sid_text), &mut sid) }.ok()?;
    let mut name = [0u16; 256];
    let mut dom = [0u16; 256];
    let (mut name_len, mut dom_len) = (name.len() as u32, dom.len() as u32);
    let mut use_ = SID_NAME_USE::default();
    // SAFETY: both buffers hold the lengths given; the SID is valid until freed.
    let found = unsafe {
        LookupAccountSidW(PCWSTR::null(), sid, Some(PWSTR(name.as_mut_ptr())), &mut name_len, Some(PWSTR(dom.as_mut_ptr())), &mut dom_len, &mut use_)
    };
    // SAFETY: allocated by ConvertStringSidToSidW.
    unsafe { LocalFree(Some(HLOCAL(sid.0))) };
    found.ok()?;
    let me = String::from_utf16_lossy(&name[..name_len as usize]);
    let my_domain = String::from_utf16_lossy(&dom[..dom_len as usize]);
    Some(me.eq_ignore_ascii_case(&user) && my_domain.eq_ignore_ascii_case(&domain))
}

impl Host for WinHost {
    fn env(&self) -> Env {
        std::env::vars().map(|(k, v)| (k.to_uppercase(), v)).collect()
    }

    fn list(&self) -> Result<Vec<Found>, String> {
        let mut out = Vec::new();
        run_values(&mut out);
        startup_files(&mut out);
        tasks(&mut out);
        services(&mut out);
        packaged(&mut out);
        Ok(out)
    }

    fn read(&self, kind: Kind, name: &str) -> Option<Switch> {
        if let Some(at) = kind.approved_at() {
            return approved_value(at, name).map(Switch::Approved);
        }
        match kind {
            Kind::Task => {
                let _com = Com::init();
                let task = find_task(name).ok()?;
                // SAFETY: a property read on a valid task.
                Some(Switch::Task { enabled: unsafe { task.Enabled() }.ok()?.as_bool() })
            }
            Kind::Service => read_service(name),
            _ => None,
        }
    }

    fn write(&self, w: &Write) -> Result<(), WriteError> {
        w.check().map_err(WriteError::Failed)?;
        match w {
            Write::Approved { at, name, bytes } => write_approved(*at, name, Some(bytes)),
            Write::ApprovedRemove { at, name } => write_approved(*at, name, None),
            Write::TaskEnabled { path, enabled } => {
                let _com = Com::init();
                let task = find_task(path)?;
                // SAFETY: a property write on a valid task.
                unsafe { task.SetEnabled(VARIANT_BOOL(if *enabled { -1 } else { 0 })) }.map_err(|e| com_error(&e))
            }
            Write::ServiceStart { name, start } => write_service(name, Some(start.code()), None),
            Write::ServiceDelayed { name, delayed } => write_service(name, None, Some(*delayed)),
        }
    }

    fn now(&self) -> u64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
    }

    fn admin(&self) -> bool {
        crate::winctl::is_admin() == Some(true)
    }

    fn users_hive(&self) -> bool {
        // Without administrator rights this process can only be the user's own;
        // with them, only when it can tell it is.
        same_account().unwrap_or(!self.admin())
    }
}
