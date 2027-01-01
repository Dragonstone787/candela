//! Desktop integration: running in the background, opening the control website, and
//! on Windows starting at login and adding a Start-menu shortcut.
//!
//! The service is meant to run unseen; the website is opened only to change
//! settings and can be closed at any time. On Windows, `candelaw.exe` (a tiny
//! launcher next to `candela.exe`) starts the service without a console window;
//! the login task goes through it. The tray app `candela-app.exe` (built from
//! `app/candela-app`) shows the website in a window of its own: it starts at login
//! from the user's Run key, without administrator rights, and the Start-menu
//! shortcut opens it.
//!
//! Each Windows account has a login task of its own (named in `login_task.rs`),
//! its own Run entries and, unless Setup installed Candela for all users with
//! shared Start-menu entries, its own shortcuts. The login task runs with
//! administrator rights, so it is registered through the Task Scheduler's API
//! from its definition in memory: nothing another program could swap on the way.

use anyhow::Context;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// `CREATE_NO_WINDOW`: a console program started with it gets no console window.
#[cfg(windows)]
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// `CREATE_NEW_PROCESS_GROUP`: Ctrl+C in the starting console doesn't reach the child.
#[cfg(windows)]
pub const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

/// The log file used in `--background` mode: `%LOCALAPPDATA%\candela\candela.log`
/// on Windows, `~/.local/share/candela/candela.log` on Linux,
/// `~/Library/Logs/candela/candela.log` on macOS (where Console finds it).
pub fn log_path() -> PathBuf {
    #[cfg(target_os = "macos")]
    let folder = dirs::home_dir().map(|h| h.join("Library").join("Logs"));
    #[cfg(not(target_os = "macos"))]
    let folder = dirs::data_local_dir();
    folder
        .unwrap_or_else(|| PathBuf::from("."))
        .join("candela")
        .join("candela.log")
}

/// Opens the background log for appending; starts it over once it exceeds 5 MB.
/// Never through a link while Candela has administrator rights (the folder is the
/// account's own; see `candela_games::files`).
pub fn open_log(path: &Path) -> std::io::Result<std::fs::File> {
    let too_big = std::fs::metadata(path).is_ok_and(|m| m.len() > 5 * 1024 * 1024);
    candela_games::files::append(path, too_big)
}

/// The address to reach the service at: wildcard bind addresses mean "this machine".
pub(crate) fn connect_addr(bind: &str) -> Option<SocketAddr> {
    let mut addr = bind.to_socket_addrs().ok()?.next()?;
    if addr.ip().is_unspecified() {
        addr.set_ip(if addr.is_ipv4() {
            std::net::Ipv4Addr::LOCALHOST.into()
        } else {
            std::net::Ipv6Addr::LOCALHOST.into()
        });
    }
    Some(addr)
}

/// The control website's URL for a bind address, e.g. `http://127.0.0.1:7733/`.
pub fn ui_url(bind: &str) -> String {
    match connect_addr(bind) {
        Some(SocketAddr::V6(a)) => format!("http://[{}]:{}/", a.ip(), a.port()),
        Some(a) => format!("http://{a}/"),
        None => format!("http://{bind}/"),
    }
}

/// Whether a Candela service answers at `bind` (a short HTTP request to `/api/status`).
pub fn service_running(bind: &str) -> bool {
    let Some(addr) = connect_addr(bind) else {
        return false;
    };
    let timeout = Duration::from_millis(400);
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, timeout) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    let host = match addr {
        SocketAddr::V6(a) => format!("[{}]:{}", a.ip(), a.port()),
        a => a.to_string(),
    };
    let request = format!("GET /api/status HTTP/1.0\r\nHost: {host}\r\nConnection: close\r\n\r\n");
    if stream.write_all(request.as_bytes()).is_err() {
        return false;
    }
    let mut reply = Vec::new();
    let _ = stream.take(64 * 1024).read_to_end(&mut reply);
    let text = String::from_utf8_lossy(&reply);
    text.starts_with("HTTP/1.") && text.contains(" 200 ") && text.contains("\"uptime_s\"")
}

/// Starts `candela --background` (this executable) as a detached process with no
/// console window.
pub fn spawn_background(config: Option<&Path>) -> anyhow::Result<()> {
    let exe = std::env::current_exe().context("cannot find the candela executable")?;
    let mut cmd = Command::new(exe);
    cmd.arg("--background");
    if let Some(c) = config {
        cmd.arg("--config").arg(c);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Its own process group, so closing the terminal doesn't stop it.
        cmd.process_group(0);
    }
    cmd.spawn().context("cannot start the background service")?;
    Ok(())
}

/// `candela open`: starts the service in the background unless it already runs,
/// then opens the control website in the default browser.
pub fn open(bind: &str, config: Option<&Path>) -> anyhow::Result<()> {
    if !service_running(bind) {
        spawn_background(config)?;
        let deadline = Instant::now() + Duration::from_secs(15);
        while !service_running(bind) {
            if Instant::now() > deadline {
                anyhow::bail!(
                    "the service did not start within 15 s; see the log at {}",
                    log_path().display()
                );
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }
    open_url(&ui_url(bind))
}

/// Opens a URL in the default browser, or a folder in the file manager.
///
/// Windows looks up what opens it in the signed-in user's own settings, which
/// every program of the user can change. So a service with administrator rights
/// doesn't open it itself: Explorer does, and the browser or file manager then
/// runs with the user's normal rights. Windows' `rundll32.exe` is taken from the
/// system folder, never through `PATH`.
pub fn open_url(url: &str) -> anyhow::Result<()> {
    #[cfg(windows)]
    let mut cmd = {
        use std::os::windows::process::CommandExt;
        const HANDLER: &str = "url.dll,FileProtocolHandler";
        let rundll = crate::elevation::system_program("rundll32.exe")
            .context("Windows' system folder could not be found")?;
        if crate::elevation::is_elevated() {
            return crate::elevation::start_unelevated(&rundll, &format!("{HANDLER} {url}")).map_err(|e| {
                anyhow::anyhow!("cannot open {url} without administrator rights (through Explorer: {e})")
            });
        }
        let mut c = Command::new(rundll);
        c.args([HANDLER, url]);
        c.creation_flags(CREATE_NO_WINDOW);
        c
    };
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = Command::new("open");
        c.arg(url);
        c
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = {
        let mut c = Command::new("xdg-open");
        c.arg(url);
        c
    };
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd.spawn()
        .with_context(|| format!("cannot open a browser; go to {url}"))?;
    Ok(())
}

/// Escapes text for an XML element.
#[cfg_attr(not(windows), allow(dead_code))]
fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// The Task Scheduler definition of the login task: start `launcher --background`
/// when `user` logs on, with the highest privileges the user has (needed for SMBus
/// RAM lighting through PawnIO), no time limit (tasks created by `schtasks /Create`
/// alone are stopped after 72 hours), also on battery, at normal priority.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn login_task_xml(user: &str, launcher: &Path) -> String {
    let user = xml_escape(user);
    let command = xml_escape(&launcher.to_string_lossy());
    let dir = xml_escape(
        &launcher
            .parent()
            .map(|d| d.to_string_lossy().into_owned())
            .unwrap_or_default(),
    );
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>Candela controls the lights, fans and screens in your PC, whichever brands they come from.</Description>
  </RegistrationInfo>
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
      <UserId>{user}</UserId>
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>{user}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>false</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <IdleSettings>
      <StopOnIdleEnd>false</StopOnIdleEnd>
      <RestartOnIdle>false</RestartOnIdle>
    </IdleSettings>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <RunOnlyIfIdle>false</RunOnlyIfIdle>
    <WakeToRun>false</WakeToRun>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>5</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{command}</Command>
      <Arguments>--background</Arguments>
      <WorkingDirectory>{dir}</WorkingDirectory>
    </Exec>
  </Actions>
</Task>
"#
    )
}

/// The tray app's Run-key command: `"<folder>\candela-app.exe" --autostart` (it then
/// stays in the tray and gives the login task time to start the service).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn app_run_command(app: &Path) -> String {
    format!("\"{}\" --autostart", app.display())
}

/// Whether a shortcut's target `program` is in folder `dir` (case and a trailing
/// separator don't matter).
#[cfg_attr(not(windows), allow(dead_code))]
fn points_into(program: &str, dir: &str) -> bool {
    use crate::system::autostart::{folder_of, same_folder};
    folder_of(program).is_some_and(|folder| same_folder(&folder, dir))
}

#[cfg(windows)]
pub use windows_setup::{
    create_login_task, delete_login_task, install, remove_old_game_log_entries, set_app_entry, set_service_entry,
    uninstall,
};

/// Login autostart and the Start-menu shortcut (Windows only).
#[cfg(windows)]
mod windows_setup {
    use super::{CREATE_NO_WINDOW, app_run_command, login_task_xml, points_into};
    use crate::login_task::{self, LEGACY_NAME};
    use crate::system::win::{self, Com};
    use anyhow::Context;
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND};
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoTaskMemFree, CoUninitialize, IPersistFile, STGM_READ,
    };
    use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
    use windows::Win32::System::TaskScheduler::{
        ITaskFolder, TASK_CREATE_OR_UPDATE, TASK_LOGON_INTERACTIVE_TOKEN,
    };
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Shell::{
        FOLDERID_CommonPrograms, IShellLinkW, IsUserAnAdmin, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
        ShellExecuteW, ShellLink,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{BSTR, HSTRING, Interface, w};

    /// The service's Run-key value (autostart without administrator rights). The
    /// login task is named per account instead (see `login_task.rs`).
    const SERVICE_RUN_VALUE: &str = "Candela";
    const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    /// Task Manager's and Settings' "Startup apps" switches; a value there can
    /// switch a Run entry off.
    const APPROVED_RUN_KEY: &str =
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
    /// The tray app and its Run-key value (the app reads the same name).
    const APP: &str = "candela-app.exe";
    const APP_RUN_VALUE: &str = "Candela App";
    /// The Start-menu entry that opens the app, in this user's Start menu or, from
    /// Setup, in the one all users share.
    const LINK: &str = "Candela.lnk";

    fn launcher() -> anyhow::Result<PathBuf> {
        let exe = std::env::current_exe().context("cannot find candela.exe")?;
        let launcher = exe.with_file_name("candelaw.exe");
        anyhow::ensure!(
            launcher.exists(),
            "candelaw.exe must be in the same folder as candela.exe ({})",
            launcher.display()
        );
        Ok(launcher)
    }

    /// `<Start menu>\Programs\<name>` of this user.
    fn start_menu_link(name: &str) -> anyhow::Result<PathBuf> {
        let appdata = std::env::var_os("APPDATA").context("APPDATA is not set")?;
        Ok(PathBuf::from(appdata)
            .join(r"Microsoft\Windows\Start Menu\Programs")
            .join(name))
    }

    /// `<Start menu all users share>\Programs\<name>`, where Setup puts Candela's
    /// entries when it installs Candela for all users.
    fn common_start_menu_link(name: &str) -> Option<PathBuf> {
        // SAFETY: Windows allocates the folder's path, which is copied, then freed.
        unsafe {
            let path = SHGetKnownFolderPath(&FOLDERID_CommonPrograms, KF_FLAG_DEFAULT, None).ok()?;
            let dir = path.to_string().ok();
            CoTaskMemFree(Some(path.0.cast_const().cast()));
            dir.map(|d| PathBuf::from(d).join(name))
        }
    }

    /// The Start-menu entry versions up to 0.2.0-beta.7 made for the game log
    /// (`candela.exe events`). Task Manager calls a running program by the name of
    /// a Start-menu entry that starts it, so the service and its helpers were
    /// listed as "Candela game log". No entry may point at `candela.exe`.
    const OLD_GAME_LOG_LINK: &str = "Candela game log.lnk";

    /// Removes the game log's Start-menu entries of this copy that earlier versions
    /// made: this account's, and the one for all users. Where Windows lets only
    /// administrators delete that one, it stays until an update or Setup has the
    /// rights.
    pub fn remove_old_game_log_entries() {
        let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_string_lossy().into_owned())) else {
            return;
        };
        let links = [
            ("this account's", start_menu_link(OLD_GAME_LOG_LINK).ok()),
            ("all users'", common_start_menu_link(OLD_GAME_LOG_LINK)),
        ];
        for (whose, link) in links {
            let Some(link) = link else { continue };
            if !link_target(&link).is_some_and(|target| points_into(&target, &dir)) {
                continue;
            }
            match candela_games::files::remove(&link) {
                Ok(()) => tracing::info!("removed the game log from {whose} Start menu: Task Manager named the service after it"),
                Err(e) => tracing::debug!("the game log stays in {whose} Start menu: {e}"),
            }
        }
    }

    /// `<Windows>\System32\<name>`: Windows' own tools, never one of the same name
    /// in a folder this account can change (they run with administrator rights
    /// here, from `candela install` and the service).
    fn system_tool(name: &str) -> PathBuf {
        let mut buf = [0u16; 512];
        // SAFETY: the buffer holds what Windows writes; its length is passed along.
        let len = unsafe { GetSystemDirectoryW(Some(&mut buf)) } as usize;
        let dir = if (1..buf.len()).contains(&len) {
            PathBuf::from(String::from_utf16_lossy(&buf[..len]))
        } else {
            PathBuf::from(r"C:\Windows\System32")
        };
        dir.join(name)
    }

    /// Runs a system tool without a window; returns its combined output on failure.
    fn run(program: &str, args: &[&str]) -> Result<(), String> {
        let out = Command::new(system_tool(program))
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("{program}: {e}"))?;
        if out.status.success() {
            Ok(())
        } else {
            Err(format!(
                "{program}: {}{}",
                String::from_utf8_lossy(&out.stdout).trim(),
                String::from_utf8_lossy(&out.stderr).trim()
            ))
        }
    }

    /// The tray app next to the launcher, if it was installed with it.
    fn app_path(launcher: &Path) -> Option<PathBuf> {
        Some(launcher.with_file_name(APP)).filter(|p| p.is_file())
    }

    /// Creates `Candela.lnk` in the Start menu: the tray app (which opens its
    /// window, or brings up the running one's), or without it `candelaw.exe open`.
    fn create_shortcut(launcher: &Path, link: &Path) -> anyhow::Result<()> {
        let (target, args, icon) = match app_path(launcher) {
            Some(app) => (app.clone(), "", app),
            None => (launcher.to_path_buf(), "open", launcher.with_file_name("candela.exe")),
        };
        write_link(link, &target, args, &icon, "Open the Candela control panel")
    }

    /// Writes a shortcut at `link` to `target args`, starting in the target's folder.
    fn write_link(link: &Path, target: &Path, args: &str, icon: &Path, description: &str) -> anyhow::Result<()> {
        let dir = target.parent().unwrap_or(Path::new("."));
        // SAFETY: plain COM calls on this thread, balanced by CoUninitialize.
        unsafe {
            let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let result = (|| -> windows::core::Result<()> {
                let shell_link: IShellLinkW =
                    CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
                shell_link.SetPath(&HSTRING::from(target.as_os_str()))?;
                shell_link.SetArguments(&HSTRING::from(args))?;
                shell_link.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))?;
                shell_link.SetDescription(&HSTRING::from(description))?;
                shell_link.SetIconLocation(&HSTRING::from(icon.as_os_str()), 0)?;
                let file: IPersistFile = shell_link.cast()?;
                file.Save(&HSTRING::from(link.as_os_str()), true)
            })();
            if init.is_ok() {
                CoUninitialize();
            }
            result.with_context(|| format!("cannot create {}", link.display()))
        }
    }

    /// The program a shortcut starts; `None` when there is no shortcut or it can't
    /// be read.
    fn link_target(link: &Path) -> Option<String> {
        if !link.is_file() {
            return None;
        }
        // SAFETY: plain COM calls on this thread, balanced by CoUninitialize; the
        // buffer outlives the call that fills it.
        unsafe {
            let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let result = (|| -> windows::core::Result<String> {
                let shell_link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
                let file: IPersistFile = shell_link.cast()?;
                file.Load(&HSTRING::from(link.as_os_str()), STGM_READ)?;
                let mut buf = [0u16; 1024];
                shell_link.GetPath(&mut buf, std::ptr::null_mut(), 0)?;
                let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                Ok(String::from_utf16_lossy(&buf[..len]))
            })();
            if init.is_ok() {
                CoUninitialize();
            }
            result.ok().filter(|target| !target.trim().is_empty())
        }
    }

    /// Creates (or replaces) this account's login task (named in
    /// `login_task.rs`): `candelaw.exe --background` at this account's sign-in with
    /// the highest privileges it has. Needs administrator rights.
    ///
    /// The definition goes to the Task Scheduler's API straight from memory. Going
    /// through a file (`schtasks /XML`) would give another program of the account
    /// the moment between writing and reading it to swap in a task of its own,
    /// which would then run with administrator rights. The task older versions made
    /// is removed when it is this account's, as it would start a second copy.
    pub fn create_login_task() -> anyhow::Result<()> {
        let launcher = launcher()?;
        let user = match (std::env::var("USERDOMAIN"), std::env::var("USERNAME")) {
            (Ok(d), Ok(u)) => format!("{d}\\{u}"),
            (_, Ok(u)) => u,
            _ => anyhow::bail!("cannot tell the current user's name"),
        };
        let name = login_task::current_name();
        let xml = login_task_xml(&user, &launcher);
        let _com = Com::init();
        let folder = win::task_folder().context("cannot reach the Task Scheduler")?;
        let none = VARIANT::default();
        // SAFETY: a COM call on a valid folder; the strings live through it.
        unsafe {
            folder.RegisterTask(
                &BSTR::from(name.as_str()),
                &BSTR::from(xml.as_str()),
                TASK_CREATE_OR_UPDATE.0,
                &none,
                &none,
                TASK_LOGON_INTERACTIVE_TOKEN,
                &none,
            )
        }
        .with_context(|| format!("cannot create the login task \"{name}\""))?;
        if name != LEGACY_NAME {
            delete_legacy_task(&folder).with_context(|| {
                format!(
                    "the login task \"{name}\" is set up, but the one older versions made, \
                     \"{LEGACY_NAME}\", is still there and starts a second copy"
                )
            })?;
        }
        Ok(())
    }

    /// Deletes task `name`; `false` when there is none.
    fn delete_task(folder: &ITaskFolder, name: &str) -> windows::core::Result<bool> {
        // SAFETY: a COM call on a valid folder.
        match unsafe { folder.DeleteTask(&BSTR::from(name), 0) } {
            Ok(()) => Ok(true),
            Err(e) if [ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND].iter().any(|c| e.code() == c.to_hresult()) => {
                Ok(false)
            }
            Err(e) => Err(e),
        }
    }

    /// Deletes the task older versions made when it is this account's; another
    /// account's stays. `false` when there was none of this account's.
    fn delete_legacy_task(folder: &ITaskFolder) -> windows::core::Result<bool> {
        if win::legacy_task(folder).is_some() {
            delete_task(folder, LEGACY_NAME)
        } else {
            Ok(false)
        }
    }

    /// Deletes this account's login task, and the one older versions made when
    /// that is this account's; `true` when there was one to delete. Other
    /// accounts' tasks stay. A task set up with administrator rights needs them to
    /// be deleted.
    pub fn delete_login_task() -> anyhow::Result<bool> {
        let _com = Com::init();
        let folder = win::task_folder().context("cannot reach the Task Scheduler")?;
        let name = login_task::current_name();
        let own = delete_task(&folder, &name).with_context(|| format!("cannot delete the login task \"{name}\""))?;
        let legacy = if name == LEGACY_NAME {
            false
        } else {
            delete_legacy_task(&folder).with_context(|| format!("cannot delete the login task \"{LEGACY_NAME}\""))?
        };
        Ok(own || legacy)
    }

    /// Writes or deletes `value` in this user's Run key. Writing also clears a
    /// "switched off" flag from Startup apps, which would keep the entry from running.
    fn set_run_entry(value: &str, command: Option<&str>) -> anyhow::Result<()> {
        match command {
            Some(command) => {
                run("reg.exe", &["add", RUN_KEY, "/v", value, "/t", "REG_SZ", "/d", command, "/f"])
                    .map_err(anyhow::Error::msg)?;
                let _ = run("reg.exe", &["delete", APPROVED_RUN_KEY, "/v", value, "/f"]);
            }
            None => {
                // Deleting an entry that isn't there fails, which is fine.
                let _ = run("reg.exe", &["delete", RUN_KEY, "/v", value, "/f"]);
                let _ = run("reg.exe", &["delete", APPROVED_RUN_KEY, "/v", value, "/f"]);
            }
        }
        Ok(())
    }

    /// The service's Run entry "Candela" (autostart without administrator rights).
    pub fn set_service_entry(on: bool) -> anyhow::Result<()> {
        let command = on
            .then(|| launcher().map(|l| format!("\"{}\" --background", l.display())))
            .transpose()?;
        set_run_entry(SERVICE_RUN_VALUE, command.as_deref())
    }

    /// The tray app's Run entry "Candela App".
    pub fn set_app_entry(on: bool) -> anyhow::Result<()> {
        let command = if on {
            let app = app_path(&launcher()?).context("candela-app.exe is not next to candela.exe")?;
            Some(app_run_command(&app))
        } else {
            None
        };
        set_run_entry(APP_RUN_VALUE, command.as_deref())
    }

    /// `candela install`: login autostart plus a Start-menu shortcut. With
    /// `user_only`, autostart goes into the user's Run key (no admin rights needed,
    /// but then SMBus RAM lighting is unavailable). Otherwise a login task with the
    /// highest privileges is created; without admin rights this asks Windows to run
    /// the setup elevated. The tray app, when it is installed alongside, starts at
    /// login from the user's Run key (never elevated, so its window and tray icon
    /// belong to the user's session) and the shortcut opens it.
    pub fn install(user_only: bool) -> anyhow::Result<Vec<String>> {
        let launcher = launcher()?;
        let mut notes = Vec::new();
        // SAFETY: a parameterless shell32 query.
        let admin = unsafe { IsUserAnAdmin() }.as_bool();
        if !user_only && !admin {
            let exe = std::env::current_exe()?;
            // SAFETY: plain ShellExecuteW call with valid wide strings.
            let r = unsafe {
                ShellExecuteW(
                    None,
                    w!("runas"),
                    &HSTRING::from(exe.as_os_str()),
                    w!("install"),
                    None,
                    SW_SHOWNORMAL,
                )
            };
            anyhow::ensure!(
                r.0 as isize > 32,
                "administrator rights were not granted; run `candela install --user` for \
                 autostart without them (RAM lighting, motherboard fans, the CPU temperature and \
                 graphics card tuning need them)"
            );
            notes.push("Confirm the Windows prompt: an elevated copy finishes the setup.".into());
            return Ok(notes);
        }
        if user_only {
            set_service_entry(true)?;
            notes.push("Candela starts at login (without administrator rights).".into());
        } else {
            create_login_task()?;
            // A Run-key entry from an earlier `--user` install would start a second copy.
            set_service_entry(false)?;
            notes.push(format!(
                "Candela starts at login with administrator rights (login task \"{}\").",
                login_task::current_name()
            ));
        }
        if app_path(&launcher).is_some() {
            set_app_entry(true)?;
            notes.push("The tray app starts at login too (Run entry \"Candela App\").".into());
        }
        start_menu(&launcher, &mut notes)?;
        Ok(notes)
    }

    /// `candela install`'s Start-menu entry, which opens the app. When Setup
    /// installed this copy for all users, the Start menu all users share has it
    /// already (its `Candela.lnk` points into this folder): this account gets none
    /// of its own, and its own one of this copy is removed, as it would show twice.
    fn start_menu(launcher: &Path, notes: &mut Vec<String>) -> anyhow::Result<()> {
        remove_old_game_log_entries();
        let dir = launcher.parent().unwrap_or(Path::new(".")).to_string_lossy().into_owned();
        let shared = common_start_menu_link(LINK).and_then(|link| link_target(&link));
        if shared.is_some_and(|target| points_into(&target, &dir)) {
            let own = start_menu_link(LINK)?;
            if link_target(&own).is_some_and(|target| points_into(&target, &dir))
                && candela_games::files::remove(&own).is_ok()
            {
                notes.push(format!("Removed {}: the Start menu has it for all users.", own.display()));
            }
            notes.push("The Start menu has Candela for all users.".into());
            return Ok(());
        }
        let link = start_menu_link(LINK)?;
        create_shortcut(launcher, &link)?;
        notes.push(format!("Start-menu shortcut: {}", link.display()));
        Ok(())
    }

    /// `candela uninstall`: removes this account's login task, the Run-key entries
    /// of the service and the tray app and, unless `keep_shortcut` (the tray app's
    /// "Start with Windows" switch), this account's shortcuts. Settings are kept,
    /// and so are the Start-menu entries all users share (Setup's, for all users).
    pub fn uninstall(keep_shortcut: bool) -> anyhow::Result<Vec<String>> {
        let mut notes = Vec::new();
        match delete_login_task() {
            Ok(true) => notes.push("Removed the login task.".into()),
            Ok(false) => {}
            Err(e) => notes.push(format!("The login task stays: {e:#}")),
        }
        if run("reg.exe", &["delete", RUN_KEY, "/v", SERVICE_RUN_VALUE, "/f"]).is_ok() {
            notes.push("Removed the login entry.".into());
        }
        if run("reg.exe", &["delete", RUN_KEY, "/v", APP_RUN_VALUE, "/f"]).is_ok() {
            notes.push("Removed the tray app's login entry.".into());
        }
        for value in [SERVICE_RUN_VALUE, APP_RUN_VALUE] {
            let _ = run("reg.exe", &["delete", APPROVED_RUN_KEY, "/v", value, "/f"]);
        }
        if !keep_shortcut {
            let link = start_menu_link(LINK)?;
            if candela_games::files::remove(&link).is_ok() {
                notes.push("Removed the Start-menu shortcut.".into());
            }
            if candela_games::files::remove(&start_menu_link(OLD_GAME_LOG_LINK)?).is_ok() {
                notes.push("Removed the game-log shortcut.".into());
            }
        }
        if notes.is_empty() {
            notes.push("Nothing to remove.".into());
        }
        notes.push("A running service or tray app keeps running until you quit it or log off.".into());
        Ok(notes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_for_bind_addresses() {
        assert_eq!(ui_url("127.0.0.1:7733"), "http://127.0.0.1:7733/");
        assert_eq!(ui_url("0.0.0.0:7733"), "http://127.0.0.1:7733/");
        assert_eq!(ui_url("[::]:7733"), "http://[::1]:7733/");
    }

    #[test]
    fn nothing_answers_on_a_closed_port() {
        // Bind and drop to get a port that is very likely closed.
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        assert!(!service_running(&format!("127.0.0.1:{port}")));
    }

    #[test]
    fn task_xml_escapes_and_disables_time_limit() {
        let xml = login_task_xml(r"PC\Jo & Co", Path::new(r"C:\Apps\Candela <1>\candelaw.exe"));
        assert!(xml.contains(r"<UserId>PC\Jo &amp; Co</UserId>"));
        assert!(xml.contains(r"<Command>C:\Apps\Candela &lt;1&gt;\candelaw.exe</Command>"));
        assert!(xml.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>"));
        assert!(xml.contains("<RunLevel>HighestAvailable</RunLevel>"));
        assert!(xml.contains("<LogonType>InteractiveToken</LogonType>"));
    }

    #[test]
    fn shortcuts_point_into_a_folder_or_not() {
        let dir = r"C:\Program Files\Candela";
        assert!(points_into(r"C:\Program Files\Candela\candela-app.exe", dir));
        assert!(points_into(r"c:\program files\candela\candela.exe", r"C:\Program Files\Candela\"));
        assert!(!points_into(r"C:\Users\Jo\AppData\Local\Programs\Candela\candela-app.exe", dir));
        assert!(!points_into(r"C:\Program Files\Candela\Old\candela-app.exe", dir), "not a folder below");
        assert!(!points_into("candela-app.exe", dir));
    }

    #[test]
    fn tray_app_run_entry_is_quoted() {
        assert_eq!(
            app_run_command(Path::new(r"C:\Program Files\Candela\candela-app.exe")),
            r#""C:\Program Files\Candela\candela-app.exe" --autostart"#
        );
    }
}
