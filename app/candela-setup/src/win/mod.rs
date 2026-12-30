//! The Windows side: the dialogs, and what installing and uninstalling do there.

mod account;
mod detect;
mod dialog;
mod elevated;
mod install;
mod picker;
mod procs;
mod reg;
pub mod ruler;
mod shell;
mod uninstall;
mod window;

use crate::entry;
use crate::log::{self, log};
use crate::words::{self, say as text};
use crate::{args, embedded};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;
use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows::Win32::System::Com::{
    COINIT, COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::CreateMutexW;
use windows::core::{PCWSTR, w};

/// The version Setup installs.
pub const VERSION: &str = env!("CANDELA_VERSION");

/// A line for whoever started Setup from a console (with `--silent`). Setup has no
/// console of its own: a missing or closed one is fine (unlike with `eprintln!`).
macro_rules! say {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stderr(), $($arg)*);
    }};
}
pub(crate) use say;

/// An environment variable naming a folder (`LOCALAPPDATA`, `APPDATA`). Only for
/// the parts without administrator rights: the user can set these to anything.
pub fn env_dir(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// COM for the calling thread, released when dropped.
pub struct Com(bool);

impl Com {
    pub fn init(model: COINIT) -> Self {
        // SAFETY: balanced by CoUninitialize in Drop when it succeeded.
        Self(unsafe { CoInitializeEx(None, model) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: this thread's successful CoInitializeEx.
            unsafe { CoUninitialize() };
        }
    }
}

/// One Setup or uninstaller at a time: in this session (`Local\`), or on the PC for
/// the parts for all users (`Global\`).
struct Single(HANDLE);

impl Single {
    fn acquire(name: PCWSTR) -> Option<Self> {
        // SAFETY: a named mutex; the handle is closed on drop or right here.
        unsafe {
            let mutex = CreateMutexW(None, false, name).ok()?;
            if GetLastError() == ERROR_ALREADY_EXISTS {
                let _ = CloseHandle(mutex);
                return None;
            }
            Some(Self(mutex))
        }
    }
}

impl Drop for Single {
    fn drop(&mut self) {
        // SAFETY: our own handle, closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Today as `InstallDate` wants it.
pub fn today() -> String {
    // SAFETY: a plain query.
    let t = unsafe { GetLocalTime() };
    entry::install_date(t.wYear, t.wMonth, t.wDay)
}

/// Deletes `paths` (files, or folders with their contents), trying again a few times
/// for files that programs which just ended may still hold. Returns those that stay.
pub fn delete_all(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut left = paths;
    for attempt in 0..5 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(700));
        }
        left.retain(|p| {
            let r = if p.is_dir() {
                std::fs::remove_dir_all(p)
            } else {
                std::fs::remove_file(p)
            };
            r.is_err() && p.exists()
        });
        if left.is_empty() {
            break;
        }
    }
    left
}

/// The file names of `paths`, for a message.
pub fn list(paths: &[PathBuf]) -> String {
    paths
        .iter()
        .map(|p| {
            p.file_name().map_or_else(
                || p.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            )
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// The log of the parts with administrator rights, in the folder for all users.
pub fn all_users_log(dir: &Path) -> PathBuf {
    dir.join(log::FILE)
}

pub fn main() -> ExitCode {
    let installer = !embedded::PAYLOAD.is_empty();
    let raw: Vec<_> = std::env::args_os().skip(1).collect();
    // The parts with administrator rights never show a window.
    let silent = raw.iter().any(|a| a == "--silent") || args::wants_elevated(&raw);
    let args = match args::parse(raw, installer) {
        Ok(a) => a,
        Err(e) => {
            // The command line speaks English, as it does in a console.
            let wrong = format!("{e}\n\n{}", args::USAGE);
            say!("{wrong}");
            if !silent {
                dialog::message(None, &wrong.into(), dialog::Icon::Error);
            }
            return ExitCode::from(2);
        }
    };
    // Started by Setup or the uninstaller itself to do the part for all users that
    // needs administrator rights (and refused without them): see `elevated.rs`.
    // Nothing above has touched the user's profile, and nothing there will.
    if let Some(internal) = args.internal.as_ref().filter(|i| i.elevated()) {
        return elevated::run(internal);
    }
    if args.help {
        say!("{}", args::USAGE);
        if !silent {
            dialog::message(None, &args::USAGE.into(), dialog::Icon::App);
        }
        return ExitCode::SUCCESS;
    }
    // Setup and the uninstaller work in the user's own Windows account and never
    // need administrator rights here: only the parts above ask for them, for
    // themselves. Started with them from a prompt, Setup would run programs from
    // folders that any program of this user can change (the install folder, the
    // places its registry entries point to) with those rights, and could install
    // for another account than the user's own. (Checked before the log opens, so it
    // writes nothing in the user's profile with those rights either.)
    if shell::elevated_by_prompt() {
        // Except the uninstaller as Windows' "Installed apps" starts it, with them:
        // for all users it does that work right away, and one account's copy starts
        // again without them (see `uninstall.rs`).
        if !installer && let Some(code) = uninstall::started_elevated(&args) {
            return code;
        }
        let text = text(if installer { &words::setup::START_NORMALLY } else { &words::uninstall::START_NORMALLY });
        say!("{text}");
        if !args.silent {
            dialog::message(None, &text, dialog::Icon::Warning);
        }
        return ExitCode::from(3);
    }
    if let Some(dir) = env_dir("LOCALAPPDATA") {
        log::init(&dir.join("candela").join(log::FILE));
    }
    // Uninstalling for all users: the window runs from a copy of this program, so
    // that this one can be deleted (see `uninstall.rs`). Before taking the lock
    // below, which the copy takes next.
    if !installer && let Some(code) = uninstall::hand_off(&args) {
        return code;
    }
    // The folder dialog needs a single-threaded apartment on this, the UI thread.
    let _com = Com::init(COINIT_APARTMENTTHREADED);
    let Some(_single) = Single::acquire(w!("Local\\Candela.Setup")) else {
        let text = text(&words::setup::RUNNING_ALREADY);
        say!("{text}");
        if !args.silent {
            dialog::message(None, &text, dialog::Icon::Warning);
        }
        return ExitCode::FAILURE;
    };
    log!(
        "{} {VERSION} started{}",
        if installer { "Setup" } else { "Uninstaller" },
        if args.silent { " (silent)" } else { "" }
    );
    if args.uninstall {
        uninstall::run(&args)
    } else {
        install::run(&args)
    }
}
