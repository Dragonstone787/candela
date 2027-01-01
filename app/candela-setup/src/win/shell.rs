//! Running programs (hidden, with administrator rights, or detached), the folders
//! Windows knows, Start-menu shortcuts, Candela's login tasks, and the command that
//! removes the uninstaller once it has ended.

use crate::elevation::why;
use crate::folder;
use crate::login_task::{self, LEGACY_NAME, legacy_is_account};
use crate::scope;
use crate::words::{Said, problems, say};
use std::io::Read;
use std::mem::ManuallyDrop;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::E_ACCESSDENIED;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, IPersistFile, STGM_READ,
};
use windows::Win32::System::TaskScheduler::{
    IExecAction, IRegisteredTask, ITaskFolder, ITaskService, TASK_ENUM_HIDDEN, TaskScheduler,
};
use windows::Win32::System::Variant::{VARIANT, VARIANT_0, VARIANT_0_0, VARIANT_0_0_0, VT_I4};
use windows::Win32::UI::Shell::{
    FOLDERID_CommonPrograms, FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX86, FOLDERID_Windows,
    IShellLinkW, KF_FLAG_DEFAULT, SHGetKnownFolderPath, ShellLink,
};
use windows::core::{BSTR, GUID, HSTRING, Interface};

/// Shared with the service and the tray app (see `elevation.rs`): Windows' system
/// folder and its programs (the only kind of program Setup asks Windows to run with
/// administrator rights, besides Setup itself and the programs in the folder for all
/// users), and administrator rights.
pub use crate::elevation::{
    Elevated, account_sid, elevated_by_prompt, elevates_as_self, is_elevated, run_elevated,
    start_unelevated, system_dir, system_program,
};

/// `CREATE_NO_WINDOW`: a console program started with it gets no console window.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// The Start-menu shortcut that opens the tray app: the name `candela install` gives
/// it in the user's own Start menu (see `crates/candela-daemon/src/desktop.rs`), and
/// Setup in the one for all users.
pub const APP_LINK: &str = "Candela.lnk";
/// The shortcut versions up to 0.2.0-beta.7 made for the game log. It started
/// `candela.exe`, so Task Manager called the service "Candela game log" too: it is
/// only removed now.
pub const OLD_GAME_LOG_LINK: &str = "Candela game log.lnk";

/// Windows' folder for 32-bit system files on 64-bit Windows (`SysWOW64`).
pub fn system_wow64_dir() -> Option<PathBuf> {
    let mut buf = [0u16; 260];
    // SAFETY: a correctly sized buffer; the call writes at most its length.
    let n = unsafe {
        windows::Win32::System::SystemInformation::GetSystemWow64DirectoryW(Some(&mut buf))
    } as usize;
    (n > 0 && n < buf.len()).then(|| PathBuf::from(String::from_utf16_lossy(&buf[..n])))
}

/// A folder as Windows knows it (`FOLDERID_*`), never from an environment variable,
/// which a user can set to a folder of their own.
fn known_folder(id: &GUID) -> Option<PathBuf> {
    // SAFETY: the string Windows returns is read once and freed.
    unsafe {
        let path = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let text = path.to_string().ok();
        CoTaskMemFree(Some(path.0 as *const _));
        text.filter(|t| folder::is_full_folder(t)).map(PathBuf::from)
    }
}

/// `<Program Files>\Candela`, the folder of the installation for all users (see
/// `folder::all_users_dir`).
pub fn all_users_dir() -> Option<PathBuf> {
    known_folder(&FOLDERID_ProgramFiles).map(|pf| folder::all_users_dir(&pf))
}

/// The Start menu's programs for all users
/// (`C:\ProgramData\Microsoft\Windows\Start Menu\Programs`).
pub fn common_programs() -> Option<PathBuf> {
    known_folder(&FOLDERID_CommonPrograms)
}

/// Windows' own folders and both Program Files, as Windows knows them.
pub fn system_folders() -> Vec<PathBuf> {
    [
        &FOLDERID_Windows,
        &FOLDERID_ProgramFiles,
        &FOLDERID_ProgramFilesX86,
    ]
    .into_iter()
    .filter_map(known_folder)
    .collect()
}

/// For the parts with administrator rights: DLLs load only from System32 (Windows
/// otherwise looks next to the program first, and Setup may run from Downloads,
/// which the user can change), and the working folder is System32, so no program
/// started later is looked up in a folder of the user's.
pub fn harden() {
    if let Err(e) = crate::elevation::restrict_dll_search(false) {
        crate::log::log!("DLL folders not restricted: {e}");
    }
    if let Some(system) = system_dir() {
        let _ = std::env::set_current_dir(system);
    }
}

/// Runs `program args` without a window and waits up to `timeout`; returns the exit
/// code and the output.
pub fn run_hidden(
    program: &Path,
    args: &[&str],
    timeout: Duration,
) -> Result<(i32, String), Said> {
    let mut child = Command::new(program)
        .args(args)
        .current_dir(program.parent().unwrap_or(Path::new(".")))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| not_started(program, e))?;
    let readers: Vec<_> = [
        child
            .stdout
            .take()
            .map(|s| Box::new(s) as Box<dyn Read + Send>),
        child
            .stderr
            .take()
            .map(|s| Box::new(s) as Box<dyn Read + Send>),
    ]
    .into_iter()
    .flatten()
    .map(|mut pipe| {
        std::thread::spawn(move || {
            let mut text = Vec::new();
            let _ = pipe.read_to_end(&mut text);
            text
        })
    })
    .collect();
    let deadline = Instant::now() + timeout;
    let code = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.code().unwrap_or(1),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(say(&problems::TOO_SLOW).with("program", program).with("n", timeout.as_secs()));
            }
            Err(e) => return Err(e.into()),
        }
    };
    let output: Vec<u8> = readers
        .into_iter()
        .flat_map(|r| r.join().unwrap_or_default())
        .collect();
    Ok((code, String::from_utf8_lossy(&output).trim().to_string()))
}

/// Starts `program` on its own with `args` (the tray app after installing).
pub fn start_with(program: &Path, args: &[&str]) -> Result<(), Said> {
    Command::new(program)
        .args(args)
        .current_dir(program.parent().unwrap_or(Path::new(".")))
        .spawn()
        .map(drop)
        .map_err(|e| not_started(program, e))
}

fn not_started(program: &Path, why: std::io::Error) -> Said {
    say(&problems::NOT_STARTED).with("program", program).with("why", why)
}

/// The file a shortcut (`.lnk`) points to. COM must be initialised.
pub fn shortcut_target(link: &Path) -> Option<PathBuf> {
    if !link.is_file() {
        return None;
    }
    // SAFETY: COM calls on interfaces created here; the buffer's length is passed.
    unsafe {
        let shell_link: IShellLinkW =
            CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let file: IPersistFile = shell_link.cast().ok()?;
        file.Load(&HSTRING::from(link.as_os_str()), STGM_READ)
            .ok()?;
        let mut buf = [0u16; 1024];
        shell_link.GetPath(&mut buf, std::ptr::null_mut(), 0).ok()?;
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        (len > 0).then(|| PathBuf::from(String::from_utf16_lossy(&buf[..len])))
    }
}

/// Whether the shortcut `link` starts a program in `dir`.
pub fn shortcut_points_into(link: &Path, dir: &Path) -> bool {
    shortcut_target(link)
        .and_then(|t| folder::parent(&t.to_string_lossy()))
        .is_some_and(|d| folder::same(&d, &dir.to_string_lossy()))
}

/// Writes a shortcut at `link` to `target args`, starting in the target's folder,
/// with `icon`'s icon (as `candela install` writes them). COM must be initialised.
pub fn write_shortcut(
    link: &Path,
    target: &Path,
    args: &str,
    icon: &Path,
    description: &str,
) -> Result<(), String> {
    let dir = target.parent().unwrap_or(Path::new("."));
    // SAFETY: COM calls on interfaces created here, with strings that outlive them.
    unsafe {
        (|| -> windows::core::Result<()> {
            let shell_link: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            shell_link.SetPath(&HSTRING::from(target.as_os_str()))?;
            shell_link.SetArguments(&HSTRING::from(args))?;
            shell_link.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))?;
            shell_link.SetDescription(&HSTRING::from(description))?;
            shell_link.SetIconLocation(&HSTRING::from(icon.as_os_str()), 0)?;
            let file: IPersistFile = shell_link.cast()?;
            file.Save(&HSTRING::from(link.as_os_str()), true)
        })()
    }
    .map_err(|e| format!("cannot create {}: {}", link.display(), why(&e)))
}

/// One of Candela's login tasks (see `crates/candela-daemon/src/login_task.rs`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoginTask {
    pub name: String,
    /// The program it starts, when this program may read the task.
    pub program: Option<String>,
    /// Not turned off in the Task Scheduler (a task this user may not read counts as
    /// on, as the service and the tray app take it).
    pub enabled: bool,
}

impl LoginTask {
    /// Whether it starts Candela from `dir` (`unknown`: what a task that can't be
    /// read counts as).
    pub fn starts_from(&self, dir: &Path, unknown: bool) -> bool {
        match self.program.as_deref() {
            Some(program) => folder::parent(program.trim().trim_matches('"'))
                .is_some_and(|d| folder::same(&d, &dir.to_string_lossy())),
            None => unknown,
        }
    }
}

/// The Task Scheduler's top folder, where Candela's tasks are. COM must be
/// initialised.
fn task_root() -> Option<ITaskFolder> {
    // SAFETY: COM calls on interfaces created here.
    unsafe {
        let service: ITaskService =
            CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER).ok()?;
        let none = VARIANT::default();
        service.Connect(&none, &none, &none, &none).ok()?;
        service.GetFolder(&BSTR::from("\\")).ok()
    }
}

/// A task's program (its first action's) and account (its principal's user id),
/// where this program may read them.
fn task_details(task: &IRegisteredTask) -> (Option<String>, Option<String>) {
    // SAFETY: COM calls on interfaces handed out by the Task Scheduler.
    unsafe {
        let Ok(definition) = task.Definition() else {
            return (None, None);
        };
        let program = (|| {
            let action = definition.Actions().ok()?.get_Item(1).ok()?;
            let exec: IExecAction = action.cast().ok()?;
            let mut path = BSTR::new();
            exec.Path(&mut path).ok()?;
            Some(path.display().to_string()).filter(|p| !p.is_empty())
        })();
        let principal = (|| {
            let mut user = BSTR::new();
            definition.Principal().ok()?.UserId(&mut user).ok()?;
            Some(user.display().to_string()).filter(|u| !u.is_empty())
        })();
        (program, principal)
    }
}

/// This account's login tasks: its own (`Candela (user)`), and the one of Candela
/// 0.1.14 and older when that is this account's or its account can't be told. A
/// task this user may not read counts, with its program unknown. COM must be
/// initialised.
pub fn login_tasks() -> Vec<LoginTask> {
    let Some(root) = task_root() else {
        return Vec::new();
    };
    let own = login_task::current_name();
    let mut names = vec![own.clone()];
    if own != LEGACY_NAME {
        names.push(LEGACY_NAME.to_string());
    }
    let sid = account_sid();
    let mut out = Vec::new();
    for name in names {
        let ours = |principal: Option<&str>| name == own || legacy_is_account(principal, sid.as_deref());
        // SAFETY: a COM call on the folder created above.
        match unsafe { root.GetTask(&BSTR::from(name.as_str())) } {
            Ok(task) => {
                let (program, principal) = task_details(&task);
                if ours(principal.as_deref()) {
                    out.push(LoginTask {
                        name: name.clone(),
                        program,
                        // SAFETY: a COM call on the task handed out above.
                        enabled: unsafe { task.Enabled() }.is_ok_and(|e| e.as_bool()),
                    });
                }
            }
            Err(e) if e.code() == E_ACCESSDENIED && ours(None) => out.push(LoginTask {
                name: name.clone(),
                program: None,
                enabled: true,
            }),
            Err(_) => {}
        }
    }
    out
}

/// A 1-based index into a collection of the Task Scheduler's.
fn index(i: i32) -> VARIANT {
    VARIANT {
        Anonymous: VARIANT_0 {
            Anonymous: ManuallyDrop::new(VARIANT_0_0 {
                vt: VT_I4,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: VARIANT_0_0_0 { lVal: i },
            }),
        },
    }
}

/// Every login task that Candela named (`Candela (user)` for each account, and the
/// one of 0.1.14 and older), whichever account it belongs to. Needs administrator
/// rights to see other accounts' tasks. COM must be initialised.
pub fn candela_tasks() -> Result<Vec<LoginTask>, String> {
    let root = task_root().ok_or("the Task Scheduler could not be reached")?;
    // SAFETY: COM calls on the folder and the collection it hands out.
    unsafe {
        let tasks = root
            .GetTasks(TASK_ENUM_HIDDEN.0)
            .map_err(|e| why(&e))?;
        let count = tasks.Count().map_err(|e| why(&e))?;
        let mut out = Vec::new();
        for i in 1..=count {
            let Ok(task) = tasks.get_Item(&index(i)) else {
                continue;
            };
            let Ok(name) = task.Name() else {
                continue;
            };
            let name = name.display().to_string();
            if scope::is_candela_task(&name) {
                let (program, _) = task_details(&task);
                let enabled = task.Enabled().is_ok_and(|e| e.as_bool());
                out.push(LoginTask {
                    name,
                    program,
                    enabled,
                });
            }
        }
        Ok(out)
    }
}

/// Deletes the login task `name` (with administrator rights for any but the user's
/// own). COM must be initialised.
pub fn delete_task(name: &str) -> Result<(), String> {
    let root = task_root().ok_or("the Task Scheduler could not be reached")?;
    // SAFETY: a COM call on the folder created above.
    unsafe { root.DeleteTask(&BSTR::from(name), 0) }.map_err(|e| why(&e))
}

/// Removes `exe` (the running uninstaller) once it has ended, then `dir` if that is
/// empty by then: a hidden `cmd.exe` that waits two seconds and tries three times
/// (see `removal::SELF_DELETE_COMMAND`). A running program can't delete its own
/// file; this is the usual way round that. The paths reach the command as
/// environment variables, so no character in them can change what it does. It is
/// Windows' own `cmd.exe` (without the user's AutoRun commands: `/d`), working in
/// System32 and waiting with System32's `PING.EXE`, both named by their full paths,
/// so with administrator rights too it runs nothing from a folder of the user's.
/// `exe` gets another name first, so that a Candela installed again meanwhile keeps
/// its uninstaller (`package::set_aside`).
pub fn delete_after_exit(exe: &Path, dir: &Path) -> Result<(), String> {
    let system = system_dir().ok_or("Windows' system folder could not be found")?;
    let exe = crate::package::set_aside(exe);
    Command::new(system.join("cmd.exe"))
        .raw_arg(crate::removal::SELF_DELETE_COMMAND)
        .env("CANDELA_PING", system.join(crate::removal::PING))
        .env("CANDELA_UNINSTALLER", exe)
        .env("CANDELA_FOLDER", dir)
        .current_dir(&system)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(drop)
        .map_err(|e| format!("cannot start cmd.exe: {e}"))
}
