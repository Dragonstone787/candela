//! `candelaw`: starts `candela` with the same arguments but without a console
//! window. On Windows the login task and the Start-menu shortcut use it, so the
//! service never shows a window; elsewhere it simply runs `candela`.
//!
//! Started with `--background` on Windows (the login task), it stays and watches
//! the service: after a crash (a panic that ends the program, exit code 101, a
//! Windows exception such as an access violation, `0xC0000005`, or a service that
//! stood still and that the emergency service ended, [`FROZEN_EXIT`]) it starts it again,
//! after 2 s at first, doubling with every crash in a row up to a minute, with
//! `--after-crash <code>` so the new run logs why. After [`MAX_QUICK_CRASHES`]
//! crashes in a row that each came within [`QUICK`] of the start it gives up. A
//! service that ends cleanly (Quit, an update, another copy already running), one
//! that stops with an error (exit code 1) and one ended from Task Manager (also 1)
//! is not started again. After every end that wasn't clean (any code but 0), fans
//! and controllers may still run at Candela's last speed: `candela --hand-back-fans`
//! runs the emergency service's rescue (`guard/rescue.rs`; whichever of the two gets
//! the hardware claim first does it, the other finds nothing left; it does nothing
//! while another Candela runs, or while Setup replaces the files). A service that
//! starts itself again after a cancelled
//! shutdown (`session_events.rs`) does so through a new `candelaw`, which watches
//! the new run; this one then ends with the old run.
//!
//! A service that something else started (an update's helper, `candela open`) starts
//! `candelaw --watch-service <its process id> <its arguments>` itself (`watched.rs`):
//! that one starts nothing at first, watches the running service, and goes on as above.

#![cfg_attr(windows, windows_subsystem = "windows")]

use std::ffi::OsString;
use std::process::{Child, Command, ExitCode};
use std::time::{Duration, Instant};

/// Crashes in a row, each soon after its start, before giving up.
const MAX_QUICK_CRASHES: u32 = 5;
/// A run shorter than this that crashes counts as quick.
const QUICK: Duration = Duration::from_secs(5 * 60);
/// After an end that wasn't clean, the wait before the fans are handed back: Setup,
/// which ends every program in Candela's folder, has ended this one too by then.
const SETTLE: Duration = Duration::from_secs(2);
/// How long the hand-back may take.
const HAND_BACK_FOR: Duration = Duration::from_secs(90);
/// The exit code of a service the emergency service ended because it stood still
/// (`guard.rs` has the same number).
const FROZEN_EXIT: i32 = 102;

/// Put first by a running service nobody watches, with its process id after it
/// (`watched.rs` has the same word).
const WATCH_ARG: &str = "--watch-service";
/// Tells the service that this process watches it: our process id (`watched.rs` has the
/// same name).
const WATCHER_ENV: &str = "CANDELA_WATCHER";

/// The service watched.
enum Service {
    /// Started here.
    Ours(Child),
    /// One that ran already ([`WATCH_ARG`]).
    #[cfg(windows)]
    Running(running::Running),
}

impl Service {
    /// Waits for its end; its exit code.
    fn wait(&mut self) -> Option<i32> {
        match self {
            Service::Ours(child) => child.wait().ok().and_then(|s| s.code()),
            #[cfg(windows)]
            Service::Running(process) => process.wait(),
        }
    }
}

/// The process id after [`WATCH_ARG`], and the service's own arguments.
fn split(args: Vec<OsString>) -> (Option<u32>, Vec<OsString>) {
    if args.first().is_none_or(|a| a != WATCH_ARG) {
        return (None, args);
    }
    // (0 is no service's: nothing to watch.)
    let pid = args.get(1).and_then(|p| p.to_str()).and_then(|p| p.parse().ok()).unwrap_or(0);
    (Some(pid), args.into_iter().skip(2).collect())
}

fn main() -> ExitCode {
    let name = if cfg!(windows) { "candela.exe" } else { "candela" };
    let Some(exe) = std::env::current_exe()
        .ok()
        .map(|p| p.with_file_name(name))
    else {
        return ExitCode::FAILURE;
    };
    let (running, args) = split(std::env::args_os().skip(1).collect());
    let watch = cfg!(windows) && args.iter().any(|a| a == "--background");
    let spawn = |first: &[&str], last: &[String]| {
        let mut cmd = Command::new(&exe);
        cmd.args(first).args(&args).args(last).env(WATCHER_ENV, std::process::id().to_string());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP
            cmd.creation_flags(0x0800_0000 | 0x0000_0200);
        }
        cmd.spawn()
    };
    let mut service = match running {
        #[cfg(windows)]
        Some(pid) => match running::Running::open(pid, &exe) {
            Some(process) => Service::Running(process),
            None => return ExitCode::FAILURE,
        },
        #[cfg(not(windows))]
        Some(_) => return ExitCode::FAILURE,
        None => match spawn(&[], &[]) {
            Ok(child) => Service::Ours(child),
            Err(_) => return ExitCode::FAILURE,
        },
    };
    if !watch {
        return ExitCode::SUCCESS;
    }
    let mut pause = SETTLE;
    let mut quick = 0;
    loop {
        let started = Instant::now();
        let Some(code) = service.wait() else {
            return ExitCode::SUCCESS;
        };
        let ran = started.elapsed();
        if needs_hand_back(code) {
            std::thread::sleep(SETTLE);
            if let Ok(helper) = spawn(&["--hand-back-fans"], &[]) {
                finish(helper, HAND_BACK_FOR);
            }
        }
        if !crashed(code) {
            return ExitCode::SUCCESS;
        }
        if ran >= QUICK {
            quick = 0;
            pause = SETTLE;
        }
        quick += 1;
        if quick >= MAX_QUICK_CRASHES {
            return ExitCode::FAILURE;
        }
        std::thread::sleep(pause - SETTLE);
        pause = (pause * 2).min(Duration::from_secs(60));
        match spawn(&[], &["--after-crash".into(), code.to_string()]) {
            Ok(child) => service = Service::Ours(child),
            Err(_) => return ExitCode::FAILURE,
        }
    }
}

/// A service this process didn't start.
#[cfg(windows)]
mod running {
    use std::path::Path;
    use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{
        GetExitCodeProcess, INFINITE, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW, WaitForSingleObject,
    };
    use windows::core::PWSTR;

    /// Its process, open for as long as it is watched (its id isn't given to another
    /// meanwhile).
    pub struct Running(HANDLE);

    impl Running {
        /// Process `pid`, if it runs the program `exe`.
        pub fn open(pid: u32, exe: &Path) -> Option<Self> {
            // SAFETY: a plain call; the handle is closed when this is dropped.
            let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid) };
            let process = Self(handle.ok()?);
            let mut name = [0u16; 1024];
            let mut len = name.len() as u32;
            // SAFETY: the open handle and a buffer of the length given.
            unsafe { QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, PWSTR(name.as_mut_ptr()), &mut len) }.ok()?;
            let name = String::from_utf16_lossy(&name[..len as usize]);
            (name.eq_ignore_ascii_case(&exe.to_string_lossy())).then_some(process)
        }

        /// Waits for its end; its exit code.
        pub fn wait(&self) -> Option<i32> {
            let mut code = 0;
            // SAFETY: the open handle, and a place for the code.
            unsafe {
                if WaitForSingleObject(self.0, INFINITE) != WAIT_OBJECT_0 {
                    return None;
                }
                GetExitCodeProcess(self.0, &mut code).ok()?;
            }
            Some(code as i32)
        }
    }

    impl Drop for Running {
        fn drop(&mut self) {
            // SAFETY: opened in `open`, closed once.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

/// Waits for `child` to end, and ends it when it takes longer than `limit`.
fn finish(mut child: Child, limit: Duration) {
    let until = Instant::now() + limit;
    while matches!(child.try_wait(), Ok(None)) {
        if Instant::now() >= until {
            let _ = child.kill();
            let _ = child.wait();
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Whether a service that ended with `code` may have left fans at its last speed:
/// a clean stop (Quit, an update, another copy already running) hands them back.
fn needs_hand_back(code: i32) -> bool {
    code != 0
}

/// Whether exit code `code` means the service crashed: Rust's exit code for a
/// panic that ends the program, a Windows exception status (`0xC…`), or a service
/// that stood still and was ended by the emergency service.
fn crashed(code: i32) -> bool {
    code == 101 || code == FROZEN_EXIT || (code as u32) >= 0xC000_0000
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_clean_end_leaves_the_fans_alone() {
        assert!(!needs_hand_back(0), "a clean stop, an update");
        assert!(needs_hand_back(1), "ended from Task Manager");
        assert!(needs_hand_back(101) && needs_hand_back(0xC000_0005_u32 as i32));
    }

    /// The hand-back is ended when it hangs, so the service still starts again.
    #[cfg(unix)]
    #[test]
    fn a_hand_back_that_hangs_is_ended() {
        let child = Command::new("sleep").arg("60").spawn().unwrap();
        let start = Instant::now();
        finish(child, Duration::from_millis(50));
        assert!(start.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn only_crashes_count_as_crashes() {
        assert!(crashed(101));
        assert!(crashed(0xC000_0005_u32 as i32), "access violation");
        assert!(
            crashed(0xC000_0409_u32 as i32),
            "abort / stack buffer overrun"
        );
        assert!(crashed(0xC000_00FD_u32 as i32), "stack overflow");
        assert!(!crashed(0), "a clean exit");
        assert!(!crashed(1), "an error, or ended from Task Manager");
        assert!(!crashed(2), "a bad command line");
    }

    /// A service the emergency service ended because it stood still is started
    /// again like one that crashed, and its fans are rescued (the number is the
    /// guard's own).
    #[test]
    fn a_service_ended_for_standing_still_is_a_crash() {
        assert!(crashed(FROZEN_EXIT) && needs_hand_back(FROZEN_EXIT));
        assert!(
            include_str!("../guard.rs").contains(&format!("pub const FROZEN_EXIT: u32 = {FROZEN_EXIT};")),
            "guard.rs ends a frozen service with the same code"
        );
    }

    /// A running service's own words are told apart from the service's arguments.
    #[test]
    fn a_running_service_is_named_first() {
        let words = |a: &[&str]| a.iter().map(OsString::from).collect::<Vec<_>>();
        assert_eq!(split(words(&["--background", "--config", "x"])), (None, words(&["--background", "--config", "x"])));
        assert_eq!(split(words(&[WATCH_ARG, "4711", "--background"])), (Some(4711), words(&["--background"])));
        assert_eq!(split(words(&[WATCH_ARG])), (Some(0), vec![]), "no process: nothing is watched, nothing started");
        let service = include_str!("../watched.rs");
        assert!(service.contains(&format!("const WATCH_ARG: &str = {WATCH_ARG:?};")));
        assert!(service.contains(&format!("const WATCHER_ENV: &str = {WATCHER_ENV:?};")));
    }

    /// The end of a program that ran already is waited for, with its exit code.
    #[cfg(windows)]
    #[test]
    fn a_running_programs_end_is_noticed() {
        let cmd = std::path::PathBuf::from(std::env::var("ComSpec").unwrap());
        let start = |line: &str| Command::new(&cmd).args(["/d", "/c", line]).spawn().unwrap();
        let mut child = start("ping -n 2 127.0.0.1 >nul & exit 102");
        assert!(running::Running::open(child.id(), std::path::Path::new(r"C:\other.exe")).is_none(), "another program");
        let running = running::Running::open(child.id(), &cmd).unwrap();
        assert_eq!(running.wait(), Some(102));
        child.wait().unwrap();
    }
}
