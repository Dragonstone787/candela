//! Windows housekeeping: administrator rights (asking for them through the usual
//! Windows prompt), this account's login task (see `login_task.rs`), stopping
//! other programs' services, and opening the app when `candela.exe` is
//! double-clicked. Elsewhere the functions report that there is nothing to do.

/// Whether a Windows prompt for administrator rights elevates this same account
/// (`None`: not Windows). Read once: an account's kind doesn't change while it
/// is signed in.
pub fn can_elevate() -> Option<bool> {
    #[cfg(windows)]
    {
        static CAN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        Some(*CAN.get_or_init(crate::elevation::elevates_as_self))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Whether this process has administrator rights (`None`: not Windows, where it
/// doesn't apply the same way).
pub fn is_admin() -> Option<bool> {
    #[cfg(windows)]
    {
        // SAFETY: a parameterless shell32 query.
        Some(unsafe { windows::Win32::UI::Shell::IsUserAnAdmin() }.as_bool())
    }
    #[cfg(not(windows))]
    {
        None
    }
}

#[cfg(windows)]
pub use imp::*;

#[cfg(windows)]
mod imp {
    use std::os::windows::process::CommandExt;
    use std::path::Path;
    use std::process::Command;
    use std::time::Duration;
    use windows::Win32::System::Console::GetConsoleProcessList;
    use windows::Win32::System::Services::{
        CloseServiceHandle, ControlService, ENUM_SERVICE_STATUS_PROCESSW, EnumServicesStatusExW,
        OpenSCManagerW, OpenServiceW, SC_ENUM_PROCESS_INFO, SC_MANAGER_CONNECT,
        SC_MANAGER_ENUMERATE_SERVICE, SERVICE_ACTIVE, SERVICE_CONTROL_STOP, SERVICE_QUERY_STATUS,
        SERVICE_STATUS, SERVICE_STOP, SERVICE_WIN32,
    };
    use windows::Win32::System::Variant::VARIANT;
    use windows::core::{HSTRING, PCWSTR};

    pub use crate::elevation::Elevated;

    /// `CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP | DETACHED_PROCESS`.
    const DETACHED: u32 = 0x0800_0000 | 0x0000_0200 | 0x0000_0008;

    /// Runs `program args` with administrator rights (Windows asks first, through
    /// ShellExecute's "runas"), without a window, and waits for its exit code.
    pub fn run_elevated(program: &Path, args: &str) -> Result<u32, Elevated> {
        crate::elevation::run_elevated(program, args, None)
    }

    /// Starts `program args` without a window, not waiting for it.
    pub fn spawn_detached(program: &Path, args: &[String]) -> std::io::Result<()> {
        Command::new(program)
            .args(args)
            .creation_flags(DETACHED)
            .spawn()
            .map(drop)
    }

    /// Whether this account's login task exists (set up by `candela install`): its
    /// own, or the one older versions made when that is this account's.
    pub fn login_task_exists() -> bool {
        crate::system::win::login_task().is_some()
    }

    /// Runs this account's login task now, through the Task Scheduler: the service
    /// starts with the rights the task was set up with, without a prompt. `false`
    /// when there is none this account may run.
    fn run_login_task() -> bool {
        use crate::system::win::{self, Com, Seen};
        let _com = Com::init();
        let Ok(folder) = win::task_folder() else {
            return false;
        };
        match win::account_task(&folder) {
            // SAFETY: a method call on a valid task.
            Some((_, Seen::Readable(task))) => unsafe { task.Run(&VARIANT::default()) }.is_ok(),
            _ => false,
        }
    }

    /// `candela.exe --restart-via-task PID`: waits for process `pid` (the service
    /// asking for this) to end, then starts the service through this account's
    /// login task, with administrator rights and no prompt; without the task, as
    /// this user. The wait is long enough for a stop that first waits for a screen's
    /// memory to be written (`lcd::FLASH_WAIT`): a service started earlier would
    /// find the old one still there and end.
    pub fn restart_via_task(pid: u32) -> anyhow::Result<()> {
        crate::update::wait_for_exit(pid, Duration::from_secs(60) + crate::lcd::FLASH_WAIT);
        if !run_login_task() {
            let exe = std::env::current_exe()?;
            spawn_detached(&exe.with_file_name("candelaw.exe"), &["--background".into()])?;
        }
        Ok(())
    }

    /// Whether this process has a console window of its own: started by a double
    /// click (Explorer makes one for it), not from a terminal.
    pub fn owns_console() -> bool {
        let mut list = [0u32; 4];
        // SAFETY: a correctly sized buffer.
        unsafe { GetConsoleProcessList(&mut list) == 1 }
    }

    /// The running services among processes `pids`, as (service name, process id).
    pub fn services_of(pids: &[u32]) -> Vec<(String, u32)> {
        let mut out = Vec::new();
        // SAFETY: SCM handles closed below; the buffer is sized by the first call and
        // read as the array of structures the API wrote into it.
        unsafe {
            let Ok(scm) = OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT | SC_MANAGER_ENUMERATE_SERVICE) else {
                return out;
            };
            let (mut needed, mut count, mut resume) = (0u32, 0u32, 0u32);
            let _ = EnumServicesStatusExW(scm, SC_ENUM_PROCESS_INFO, SERVICE_WIN32, SERVICE_ACTIVE, None, &mut needed, &mut count, Some(&raw mut resume), PCWSTR::null());
            // Room for the answer, aligned for the structures in it.
            let mut buf = vec![0u64; (needed as usize).div_ceil(8) + 64];
            let bytes = std::slice::from_raw_parts_mut(buf.as_mut_ptr().cast::<u8>(), buf.len() * 8);
            resume = 0;
            if EnumServicesStatusExW(scm, SC_ENUM_PROCESS_INFO, SERVICE_WIN32, SERVICE_ACTIVE, Some(bytes), &mut needed, &mut count, Some(&raw mut resume), PCWSTR::null()).is_ok() {
                let list = std::slice::from_raw_parts(buf.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>(), count as usize);
                for s in list {
                    let pid = s.ServiceStatusProcess.dwProcessId;
                    if pid != 0
                        && pids.contains(&pid)
                        && let Ok(name) = s.lpServiceName.to_string()
                    {
                        out.push((name, pid));
                    }
                }
            }
            let _ = CloseServiceHandle(scm);
        }
        out
    }

    /// Asks Windows to stop service `name`. Needs administrator rights for most
    /// services.
    pub fn stop_service(name: &str) -> Result<(), String> {
        // SAFETY: SCM handles opened and closed here; the status is a plain struct.
        unsafe {
            let scm = OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT).map_err(|e| e.message())?;
            let result = OpenServiceW(scm, &HSTRING::from(name), SERVICE_STOP | SERVICE_QUERY_STATUS)
                .map_err(|e| e.message())
                .and_then(|svc| {
                    let mut status = SERVICE_STATUS::default();
                    let r = ControlService(svc, SERVICE_CONTROL_STOP, &mut status).map_err(|e| e.message());
                    let _ = CloseServiceHandle(svc);
                    r
                });
            let _ = CloseServiceHandle(scm);
            result
        }
    }

    /// `candela.exe --stop-services NAME...` (run elevated by the service): stops
    /// each service; the exit code is the number that couldn't be stopped.
    pub fn stop_services_command(names: &[String]) -> i32 {
        let failed = names.iter().filter(|n| stop_service(n).is_err()).count();
        i32::try_from(failed).unwrap_or(i32::MAX)
    }

    /// Candela's "Installed apps" entry, written by Candela-Setup.exe.
    const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Candela";
    /// Its value that told the uninstallers of 0.1.16 and older that everything in
    /// the folder is Candela's (see `app/candela-setup/src/entry.rs`).
    const OWNS_FOLDER: &str = "CandelaOwnsFolder";

    /// After a self-update, the version Windows shows under Installed apps: the
    /// entry's `DisplayVersion` becomes `version` when its `InstallLocation` is the
    /// folder this program runs from. Setup writes the entry for one account
    /// (`HKEY_CURRENT_USER`) or, installed for all users, for the PC
    /// (`HKEY_LOCAL_MACHINE`), which only administrators can change: without
    /// administrator rights that one stays as it is, and the elevated
    /// `candela update --install` sets it instead. Nothing happens without an entry.
    ///
    /// The entry's `CandelaOwnsFolder` becomes 0 too: Setup 0.1.16 and older set it
    /// when the folder was empty at install, and their uninstaller, which an update
    /// leaves in the folder, then deleted everything in it, files the user put there
    /// later included. At 0 it deletes only the files Setup put there.
    pub fn refresh_installed_version(version: &str) {
        use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
        let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)) else {
            return;
        };
        for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
            refresh_entry(root, &dir, version);
        }
    }

    /// [`refresh_installed_version`] for the entry under `root`.
    fn refresh_entry(root: windows::Win32::System::Registry::HKEY, dir: &Path, version: &str) {
        use windows::Win32::System::Registry::{
            HKEY, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_DWORD, REG_SZ, REG_VALUE_TYPE, RegCloseKey,
            RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
        };
        // SAFETY: the key is opened and closed here; the buffers are sized for the
        // values read and outlive the calls.
        unsafe {
            let mut key = HKEY::default();
            if RegOpenKeyExW(root, &HSTRING::from(UNINSTALL_KEY), None, KEY_QUERY_VALUE | KEY_SET_VALUE, &mut key).is_err() {
                return;
            }
            let read = |name: &str| -> Option<String> {
                let mut buf = vec![0u16; 1024];
                let mut len = (buf.len() * 2) as u32;
                let mut kind = REG_VALUE_TYPE::default();
                RegQueryValueExW(key, &HSTRING::from(name), None, Some(&mut kind), Some(buf.as_mut_ptr().cast()), Some(&mut len))
                    .ok()
                    .ok()?;
                (kind == REG_SZ).then(|| String::from_utf16_lossy(&buf[..(len as usize / 2)]).trim_end_matches('\0').to_string())
            };
            let same = |a: &str, b: &Path| {
                let norm = |s: &str| s.trim_end_matches(['\\', '/']).to_lowercase();
                norm(a) == norm(&b.to_string_lossy())
            };
            let ours = read("InstallLocation").is_some_and(|loc| same(&loc, dir));
            if ours && read("DisplayVersion").as_deref() != Some(version) {
                let wide: Vec<u16> = version.encode_utf16().chain(std::iter::once(0)).collect();
                let bytes = std::slice::from_raw_parts(wide.as_ptr().cast::<u8>(), wide.len() * 2);
                if RegSetValueExW(key, &HSTRING::from("DisplayVersion"), None, REG_SZ, Some(bytes)).is_ok() {
                    tracing::info!("Installed apps now shows version {version}");
                }
            }
            if ours {
                let mut owns = 0u32;
                let mut len = 4u32;
                let mut kind = REG_VALUE_TYPE::default();
                let set = RegQueryValueExW(
                    key,
                    &HSTRING::from(OWNS_FOLDER),
                    None,
                    Some(&mut kind),
                    Some((&raw mut owns).cast()),
                    Some(&mut len),
                )
                .is_ok()
                    && kind == REG_DWORD
                    && owns != 0;
                if set
                    && RegSetValueExW(key, &HSTRING::from(OWNS_FOLDER), None, REG_DWORD, Some(0u32.to_le_bytes().as_slice()))
                        .is_ok()
                {
                    tracing::info!("the uninstaller now deletes only Candela's files from {}", dir.display());
                }
            }
            let _ = RegCloseKey(key);
        }
    }
}
