//! What Windows has set up for Candela, read from the registry, the file system
//! and the Task Scheduler. Nothing here changes anything.

use super::driver::{self, Installed};
use crate::login_task;
use crate::vendors::InstalledApp;
use std::path::PathBuf;
use windows::Win32::Foundation::{E_ACCESSDENIED, ERROR_MORE_DATA, ERROR_SUCCESS};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, REG_ROUTINE_FLAGS, RRF_RT_REG_BINARY,
    RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW,
};
use windows::Win32::System::TaskScheduler::{
    IExecAction, IRegisteredTask, ITaskFolder, ITaskService, TaskScheduler,
};
use windows::Win32::System::Variant::VARIANT;
use windows::core::{BSTR, HSTRING, Interface, PCWSTR, PWSTR};

/// Shared with the tray app and Setup (see `elevation.rs`).
pub use crate::elevation::{account_sid, elevates_as_self};

/// Windows' "Installed apps" entries: the 64-bit and 32-bit machine-wide lists and
/// this user's.
const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
const UNINSTALL_32: &str = r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Task Manager's and Settings' "Startup apps" switches: a flag per Run entry,
/// whose first byte is odd when the entry is switched off.
const APPROVED_RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
/// The WebView2 Runtime's client id in EdgeUpdate's registry keys.
const WEBVIEW2_CLIENT: &str = "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";

fn read_value(root: HKEY, key: &str, value: Option<&str>, kind: REG_ROUTINE_FLAGS) -> Option<Vec<u8>> {
    let key = HSTRING::from(key);
    let value = value.map(HSTRING::from);
    let value_ptr = value.as_ref().map_or(PCWSTR::null(), |v| PCWSTR(v.as_ptr()));
    let mut buf = vec![0u8; 4096];
    let mut size = buf.len() as u32;
    // SAFETY: the buffer is valid for `size` bytes; the strings outlive the call.
    let rc = unsafe {
        RegGetValueW(root, &key, value_ptr, kind, None, Some(buf.as_mut_ptr().cast()), Some(&mut size))
    };
    (rc == ERROR_SUCCESS).then(|| {
        buf.truncate(size as usize);
        buf
    })
}

/// A `REG_SZ` value; `value: None` reads the key's default value.
pub fn reg_string(root: HKEY, key: &str, value: Option<&str>) -> Option<String> {
    let bytes = read_value(root, key, value, RRF_RT_REG_SZ)?;
    let wide: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let end = wide.iter().position(|&c| c == 0).unwrap_or(wide.len());
    Some(String::from_utf16_lossy(&wide[..end]))
}

/// A `REG_BINARY` value.
fn reg_binary(root: HKEY, key: &str, value: &str) -> Option<Vec<u8>> {
    read_value(root, key, Some(value), RRF_RT_REG_BINARY)
}

/// Whether `key` exists (opened for reading only, closed at once).
pub fn has_key(root: HKEY, key: &str) -> bool {
    let mut handle = HKEY::default();
    // SAFETY: `handle` receives the opened key, closed below.
    if unsafe { RegOpenKeyExW(root, &HSTRING::from(key), None, KEY_READ, &mut handle) } != ERROR_SUCCESS {
        return false;
    }
    // SAFETY: opened above, closed once.
    let _ = unsafe { RegCloseKey(handle) };
    true
}

/// The names of `key`'s subkeys.
fn subkeys(root: HKEY, key: &str) -> Vec<String> {
    let mut handle = HKEY::default();
    // SAFETY: `handle` receives the opened key, closed below.
    if unsafe { RegOpenKeyExW(root, &HSTRING::from(key), None, KEY_READ, &mut handle) } != ERROR_SUCCESS {
        return Vec::new();
    }
    let mut names = Vec::new();
    let mut buf = [0u16; 512];
    // Key names are at most 255 characters; the cap guards against a key that
    // keeps changing while it is listed.
    for index in 0..20_000u32 {
        let mut len = buf.len() as u32;
        // SAFETY: `buf` holds `len` characters.
        let rc = unsafe {
            RegEnumKeyExW(handle, index, Some(PWSTR(buf.as_mut_ptr())), &mut len, None, None, None, None)
        };
        if rc == ERROR_MORE_DATA {
            continue;
        }
        if rc != ERROR_SUCCESS {
            break;
        }
        names.push(String::from_utf16_lossy(&buf[..len as usize]));
    }
    // SAFETY: opened above, closed once.
    let _ = unsafe { RegCloseKey(handle) };
    names
}

/// Every entry under Windows' "Installed apps" that has a name.
pub fn installed_apps() -> Vec<InstalledApp> {
    let mut out = Vec::new();
    for (root, key) in [
        (HKEY_LOCAL_MACHINE, UNINSTALL),
        (HKEY_LOCAL_MACHINE, UNINSTALL_32),
        (HKEY_CURRENT_USER, UNINSTALL),
    ] {
        for sub in subkeys(root, key) {
            let path = format!(r"{key}\{sub}");
            let Some(name) = reg_string(root, &path, Some("DisplayName")).filter(|n| !n.trim().is_empty())
            else {
                continue;
            };
            let version = reg_string(root, &path, Some("DisplayVersion")).filter(|v| !v.trim().is_empty());
            out.push(InstalledApp { name, version });
        }
    }
    out
}

/// Where the installed app whose name begins with `begins` is, and its version: the
/// machine-wide lists only, which take administrator rights to change. Its folder is
/// what its setup noted, else that of its icon.
#[cfg(not(test))]
pub fn app_folder(begins: &str) -> Option<(PathBuf, Option<String>)> {
    for key in [UNINSTALL, UNINSTALL_32] {
        for sub in subkeys(HKEY_LOCAL_MACHINE, key) {
            let path = format!(r"{key}\{sub}");
            let value = |name: &str| reg_string(HKEY_LOCAL_MACHINE, &path, Some(name)).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
            if !value("DisplayName").is_some_and(|n| n.starts_with(begins)) {
                continue;
            }
            let icon = || {
                // `"C:\folder\program.exe",0`
                let icon = value("DisplayIcon")?;
                let file = icon.rsplit_once(',').filter(|(_, n)| n.trim().parse::<i32>().is_ok()).map_or(icon.as_str(), |(f, _)| f);
                PathBuf::from(file.trim_matches('"')).parent().map(PathBuf::from)
            };
            if let Some(dir) = value("InstallLocation").map(|v| PathBuf::from(v.trim_matches('"'))).or_else(icon) {
                return Some((dir, value("DisplayVersion")));
            }
        }
    }
    None
}

/// PawnIO as installed: its "Installed apps" entry and `PawnIOLib.dll`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PawnIo {
    pub version: Option<String>,
    pub dir: Option<PathBuf>,
    /// `PawnIOLib.dll` is in `dir`.
    pub lib: bool,
}

/// PawnIO's installation, found the way the RAM lighting and CPU temperature code
/// load it: the uninstall key's `InstallLocation`, else `%ProgramFiles%\PawnIO`.
pub fn pawnio() -> Option<PawnIo> {
    // PawnIO's setup knows both views of the uninstall keys.
    let keys = [format!(r"{UNINSTALL}\PawnIO"), format!(r"{UNINSTALL_32}\PawnIO")];
    let value = |name: &str| {
        keys.iter()
            .find_map(|key| reg_string(HKEY_LOCAL_MACHINE, key, Some(name)).filter(|v| !v.trim().is_empty()))
    };
    let version = value("DisplayVersion");
    let dir = value("InstallLocation")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("ProgramFiles").map(|p| PathBuf::from(p).join("PawnIO")));
    let lib = dir.as_ref().is_some_and(|d| d.join("PawnIOLib.dll").is_file());
    (version.is_some() || lib).then_some(PawnIo { version, dir, lib })
}

/// The Microsoft Edge WebView2 Runtime's version, from the keys Microsoft documents
/// for finding it (machine-wide, then this user's); `None` when it isn't installed.
pub fn webview2_version() -> Option<String> {
    let keys = [
        (HKEY_LOCAL_MACHINE, format!(r"SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{WEBVIEW2_CLIENT}")),
        (HKEY_LOCAL_MACHINE, format!(r"SOFTWARE\Microsoft\EdgeUpdate\Clients\{WEBVIEW2_CLIENT}")),
        (HKEY_CURRENT_USER, format!(r"Software\Microsoft\EdgeUpdate\Clients\{WEBVIEW2_CLIENT}")),
    ];
    // Any of them with a version above 0.0.0.0 means it is installed.
    keys.iter().find_map(|(root, key)| {
        reg_string(*root, key, Some("pv")).filter(|v| !v.trim().is_empty() && v.trim() != "0.0.0.0")
    })
}

/// `winget.exe`: the App Installer's alias in this user's WindowsApps folder, and
/// only that (a `winget.exe` found through `PATH` could be any program this
/// account put there). An alias is a link that only resolves when started, so it
/// is looked at without following it. The folder is the account's own too, so
/// winget is only ever started without administrator rights (see
/// [`super::install`]).
pub fn winget() -> Option<PathBuf> {
    let alias = dirs::data_local_dir()?.join(r"Microsoft\WindowsApps\winget.exe");
    std::fs::symlink_metadata(&alias).is_ok().then_some(alias)
}

/// winget's version (`v1.9.25200`), from `winget --version`; `None` when it
/// doesn't answer within a few seconds.
pub fn winget_version(exe: &std::path::Path) -> Option<String> {
    use std::io::Read;
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut child = Command::new(exe)
        .arg("--version")
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                return None;
            }
        }
    }
    let mut text = String::new();
    child.stdout.take()?.take(4096).read_to_string(&mut text).ok()?;
    text.lines().map(str::trim).find(|l| !l.is_empty()).map(str::to_string)
}

/// Windows' device list of PCI devices, and the class of display adapters.
const PCI_ENUM: &str = r"SYSTEM\CurrentControlSet\Enum\PCI";
const CLASS_KEY: &str = r"SYSTEM\CurrentControlSet\Control\Class";
/// The value of a device in that list with its class.
const CLASS_OF: &str = "ClassGUID";

/// The graphics cards in the PC (PCI devices of class Display), with the driver Windows
/// gave each, from the registry (nothing is opened). Only devices present now count:
/// Windows keeps a volatile `Control` key under those.
pub fn display_cards() -> Vec<Installed> {
    let mut out = Vec::new();
    for dev in subkeys(HKEY_LOCAL_MACHINE, PCI_ENUM) {
        let Some(vendor) = driver::vendor_of(&dev) else { continue };
        let dev_key = format!(r"{PCI_ENUM}\{dev}");
        for inst in subkeys(HKEY_LOCAL_MACHINE, &dev_key) {
            let key = format!(r"{dev_key}\{inst}");
            let own = |v: &str| reg_string(HKEY_LOCAL_MACHINE, &key, Some(v)).unwrap_or_default();
            if !driver::is_display(&own(CLASS_OF)) || !subkeys(HKEY_LOCAL_MACHINE, &key).iter().any(|k| k == "Control") {
                continue;
            }
            let driver = Some(own("Driver")).filter(|d| !d.trim().is_empty()).map(|d| format!(r"{CLASS_KEY}\{d}"));
            let value = |v: &str| {
                driver
                    .as_deref()
                    .and_then(|k| reg_string(HKEY_LOCAL_MACHINE, k, Some(v)))
                    .filter(|x| !x.trim().is_empty())
            };
            out.push(Installed {
                vendor,
                // `@oem12.inf,%amd744c.1%;AMD Radeon RX 7900 XTX` → the name after `;`.
                name: own("DeviceDesc").rsplit(';').next().unwrap_or("").trim().to_string(),
                place: driver::place_in(&own("LocationInformation")),
                provider: value("ProviderName"),
                version: value("DriverVersion"),
                software: value("RadeonSoftwareVersion"),
            });
        }
    }
    out
}

/// Those of AMD.
pub fn amd_gpus() -> Vec<super::deps::AmdGpu> {
    let amd = display_cards().into_iter().filter(|c| c.vendor == driver::AMD);
    amd.map(|c| super::deps::AmdGpu {
        name: if c.name.is_empty() { "AMD graphics card".into() } else { c.name },
        provider: c.provider,
        driver_version: c.version,
        software: c.software,
    })
    .collect()
}

/// Whether ADLX (`amdadlx64.dll`, which AMD's driver installs) is in System32.
pub fn adlx() -> bool {
    std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("System32")
        .join("amdadlx64.dll")
        .is_file()
}

/// The raw SMBIOS table (`GetSystemFirmwareTable('RSMB')`), for the memory sticks
/// in the PC; `None` where Windows doesn't give it.
pub fn smbios() -> Option<Vec<u8>> {
    use windows::Win32::System::SystemInformation::{GetSystemFirmwareTable, RSMB};
    // SAFETY: asking for the size only.
    let size = unsafe { GetSystemFirmwareTable(RSMB, 0, None) };
    if size == 0 || size > (1 << 20) {
        return None;
    }
    let mut buf = vec![0u8; size as usize];
    // SAFETY: the buffer is the size Windows asked for.
    let got = unsafe { GetSystemFirmwareTable(RSMB, 0, Some(&mut buf)) };
    (got != 0 && got as usize <= buf.len()).then(|| {
        buf.truncate(got as usize);
        buf
    })
}

/// How long ago this Windows session's user signed in, in seconds; `None` where
/// Windows doesn't say.
pub fn seconds_since_logon() -> Option<u64> {
    let (logon, now) = logon_times()?;
    // FILETIME: 100 ns steps.
    (now >= logon).then(|| ((now - logon) / 10_000_000) as u64)
}

/// When this Windows session's user signed in, as a FILETIME: the same until the
/// next sign-in, whether Candela runs as administrator or not.
pub fn signed_in_at() -> Option<i64> {
    logon_times().map(|(logon, _)| logon)
}

/// When this session's user signed in, and the time now.
fn logon_times() -> Option<(i64, i64)> {
    use windows::Win32::System::RemoteDesktop::{
        WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTSFreeMemory, WTSINFOW, WTSQuerySessionInformationW,
        WTSSessionInfo,
    };
    let mut buf = PWSTR::null();
    let mut len = 0u32;
    // SAFETY: Windows allocates the buffer, freed below.
    unsafe {
        WTSQuerySessionInformationW(Some(WTS_CURRENT_SERVER_HANDLE), WTS_CURRENT_SESSION, WTSSessionInfo, &mut buf, &mut len)
    }
    .ok()?;
    if buf.is_null() {
        return None;
    }
    let times = (len as usize >= size_of::<WTSINFOW>()).then(|| {
        // SAFETY: the buffer holds a WTSINFOW, as its length says.
        let info = unsafe { std::ptr::read_unaligned(buf.0.cast::<WTSINFOW>()) };
        (info.LogonTime, info.CurrentTime)
    });
    // SAFETY: allocated by WTSQuerySessionInformationW above.
    unsafe { WTSFreeMemory(buf.0.cast()) };
    times.filter(|(logon, _)| *logon > 0)
}

/// Whether NVIDIA's driver is installed: its NVAPI and NVML libraries in System32.
pub fn nvidia_driver() -> bool {
    let system = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("System32");
    ["nvapi64.dll", "nvml.dll"].iter().any(|f| system.join(f).is_file())
}

/// The driver Windows gave interface `number` of the composite USB device with
/// instance id `device`, by its service name (`WinUSB`, `HidUsb`): of the part
/// below it whose id names that interface ([`super::deps::names_interface`]).
/// `None` when that part has no driver or isn't there. Reads the device tree only.
pub fn interface_driver(device: &str, number: u8) -> Option<String> {
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        CM_Get_Child, CM_Get_DevNode_PropertyW, CM_Get_Device_IDW, CM_Get_Sibling, CM_LOCATE_DEVNODE_NORMAL,
        CM_Locate_DevNodeW, CR_SUCCESS, MAX_DEVICE_ID_LEN,
    };
    use windows_sys::Win32::Devices::Properties::{DEVPKEY_Device_Service, DEVPROP_TYPE_STRING, DEVPROPTYPE};
    let text = |chars: &[u16]| {
        let len = chars.iter().position(|&c| c == 0).unwrap_or(chars.len());
        String::from_utf16_lossy(&chars[..len])
    };
    let wide: Vec<u16> = device.encode_utf16().chain(Some(0)).collect();
    let mut parent = 0;
    // SAFETY: `wide` is NUL-terminated; `parent` is a local.
    if unsafe { CM_Locate_DevNodeW(&mut parent, wide.as_ptr(), CM_LOCATE_DEVNODE_NORMAL) } != CR_SUCCESS {
        return None;
    }
    let mut node = 0;
    // SAFETY: `node` is a local that outlives the call.
    let mut more = unsafe { CM_Get_Child(&mut node, parent, 0) } == CR_SUCCESS;
    while more {
        let mut id = [0u16; MAX_DEVICE_ID_LEN as usize + 1];
        // SAFETY: `id` has one character more than the call is told, so it stays NUL-ended.
        let read = unsafe { CM_Get_Device_IDW(node, id.as_mut_ptr(), MAX_DEVICE_ID_LEN, 0) } == CR_SUCCESS;
        if read && super::deps::names_interface(&text(&id), number) {
            let mut buf = [0u16; 256];
            let (mut size, mut kind): (u32, DEVPROPTYPE) = (size_of_val(&buf) as u32, 0);
            // SAFETY: `buf` holds `size` bytes; the other pointers are a constant and locals.
            let cr = unsafe {
                let out = buf.as_mut_ptr().cast();
                CM_Get_DevNode_PropertyW(node, &DEVPKEY_Device_Service, &mut kind, out, &mut size, 0)
            };
            return (cr == CR_SUCCESS && kind == DEVPROP_TYPE_STRING)
                .then(|| text(&buf))
                .filter(|s| !s.trim().is_empty());
        }
        let last = node;
        // SAFETY: as above.
        more = unsafe { CM_Get_Sibling(&mut node, last, 0) } == CR_SUCCESS;
    }
    None
}

/// A Run entry of this user: its command and whether Startup apps leaves it on.
pub fn run_entry(name: &str) -> Option<(String, bool)> {
    let command = reg_string(HKEY_CURRENT_USER, RUN_KEY, Some(name))?;
    let off = reg_binary(HKEY_CURRENT_USER, APPROVED_RUN_KEY, name)
        .and_then(|flags| flags.first().copied())
        .is_some_and(|f| f & 1 == 1);
    Some((command, !off))
}

/// This account's login task as the Task Scheduler has it.
#[derive(Clone, Debug, PartialEq)]
pub struct LoginTask {
    /// Its name: the account's own (see `login_task.rs`), or the one older
    /// versions made when that is this account's.
    pub name: String,
    /// Turned on in the Task Scheduler (assumed when the task can't be read).
    pub enabled: bool,
    /// The program it starts; `None` when that can't be read: this account may
    /// not read the task, or it does something else.
    pub program: Option<String>,
}

/// COM for this thread while the guard lives (a thread already set up for COM in
/// another way keeps that).
pub(crate) struct Com(bool);

impl Com {
    pub(crate) fn init() -> Self {
        // SAFETY: balanced by CoUninitialize in drop when it succeeded.
        Com(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: matches the successful CoInitializeEx above.
            unsafe { CoUninitialize() };
        }
    }
}

/// The Task Scheduler's root folder, which holds Candela's login tasks. COM must
/// be set up on this thread ([`Com`]).
pub(crate) fn task_folder() -> windows::core::Result<ITaskFolder> {
    // SAFETY: COM calls on interfaces created here.
    unsafe {
        let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        let none = VARIANT::default();
        service.Connect(&none, &none, &none, &none)?;
        service.GetFolder(&BSTR::from("\\"))
    }
}

/// A task that exists, as this account sees it.
pub(crate) enum Seen {
    Readable(IRegisteredTask),
    /// This account may not read it.
    Unreadable,
}

/// Task `name` in `folder`; `None` when there is none (or the Task Scheduler
/// doesn't say).
fn find_task(folder: &ITaskFolder, name: &str) -> Option<Seen> {
    // SAFETY: a COM call on a valid folder.
    match unsafe { folder.GetTask(&BSTR::from(name)) } {
        Ok(task) => Some(Seen::Readable(task)),
        Err(e) if e.code() == E_ACCESSDENIED => Some(Seen::Unreadable),
        Err(_) => None,
    }
}

/// The account a task runs as (its principal's user id), when that can be read.
fn task_account(task: &IRegisteredTask) -> Option<String> {
    let mut user = BSTR::new();
    // SAFETY: COM calls on a valid task.
    unsafe { task.Definition().ok()?.Principal().ok()?.UserId(&mut user).ok()? };
    Some(user.display().to_string())
}

/// The program a task's first action starts, when it starts one.
fn task_program(task: &IRegisteredTask) -> Option<String> {
    let mut path = BSTR::new();
    // SAFETY: COM calls on a valid task.
    unsafe {
        let action = task.Definition().ok()?.Actions().ok()?.get_Item(1).ok()?;
        let exec: IExecAction = action.cast().ok()?;
        exec.Path(&mut path).ok()?;
    }
    Some(path.display().to_string()).filter(|p| !p.trim().is_empty())
}

/// The task older versions made (`login_task::LEGACY_NAME`), when it is this
/// account's: see [`super::autostart::legacy_is_ours`]. Another account's is none
/// of this account's business.
pub(crate) fn legacy_task(folder: &ITaskFolder) -> Option<Seen> {
    let seen = find_task(folder, login_task::LEGACY_NAME)?;
    let account = match &seen {
        Seen::Readable(task) => task_account(task),
        Seen::Unreadable => None,
    };
    super::autostart::legacy_is_ours(account.as_deref(), account_sid().as_deref()).then_some(seen)
}

/// This account's login task in `folder`, with its name: the account's own (see
/// `login_task.rs`), else the one older versions made when that is this
/// account's.
pub(crate) fn account_task(folder: &ITaskFolder) -> Option<(String, Seen)> {
    let own = login_task::current_name();
    if let Some(seen) = find_task(folder, &own) {
        return Some((own, seen));
    }
    if own == login_task::LEGACY_NAME {
        // No account name: the legacy name is the account's own, looked up above.
        return None;
    }
    legacy_task(folder).map(|seen| (login_task::LEGACY_NAME.to_string(), seen))
}

/// This account's login task, or `None` when it has none. A task this account
/// may not read counts as turned on, starting a program that isn't known.
pub fn login_task() -> Option<LoginTask> {
    let _com = Com::init();
    let folder = task_folder().ok()?;
    let (name, seen) = account_task(&folder)?;
    Some(match seen {
        Seen::Readable(task) => LoginTask {
            name,
            // SAFETY: a property read on a valid task.
            enabled: unsafe { task.Enabled() }.is_ok_and(|e| e.as_bool()),
            program: task_program(&task),
        },
        Seen::Unreadable => LoginTask { name, enabled: true, program: None },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The value the graphics cards are told by is there, on this very Windows.
    #[test]
    fn windows_says_the_class_of_its_devices() {
        let of = |dev: &String| {
            let key = format!(r"{PCI_ENUM}\{dev}");
            subkeys(HKEY_LOCAL_MACHINE, &key).into_iter().next().map(|inst| format!(r"{key}\{inst}"))
        };
        let devices: Vec<String> = subkeys(HKEY_LOCAL_MACHINE, PCI_ENUM).iter().filter_map(of).collect();
        let said = devices.iter().filter(|key| reg_string(HKEY_LOCAL_MACHINE, key, Some(CLASS_OF)).is_some_and(|c| c.starts_with('{')));
        assert!(devices.is_empty() || said.count() > 0, "none of {} devices says its class", devices.len());
    }
}
