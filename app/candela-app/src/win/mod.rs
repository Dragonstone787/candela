//! The Windows app: a tray icon, its menu, a window with the control website, and
//! the dashboard windows.
//!
//! Threads: the main thread runs the event loop (tray, menu, windows); the worker
//! talks to the service; each dashboard window has one that fetches its pictures;
//! short-lived threads change start-with-Windows (they may wait for a UAC prompt) and
//! show message boxes.

mod app;
mod autostart;
mod dashboard;
mod jpeg;
mod menu;
mod notify;
mod screens;
mod service;
mod single;
mod sys;
mod tray_value;
mod webview;
mod worker;

use crate::config;
use crate::log::{self, log};
use std::process::ExitCode;

/// `candela-app.exe [--autostart]`. `--autostart` (the Run entry at login): stay
/// in the tray and give the login task time to start the service. Without it the
/// window opens; a second start shows the running copy's window. The app starts
/// its updated copy with `--autostart --after-update`: the same, but the window
/// stays closed whatever "Window at sign-in" says (see `model::launch`).
pub fn main() -> ExitCode {
    // First of all: a DLL asked for by name comes from System32 or this app's own
    // folder (WebView2Loader.dll is there), never from the working folder or `PATH`.
    // (It can't fail on the Windows versions Candela runs on.)
    let _ = crate::elevation::restrict_dll_search(true);
    let launch = crate::model::launch(
        std::env::args_os()
            .skip(1)
            .map(|a| a.to_string_lossy().into_owned()),
    );
    let autostart = launch.in_tray;
    if let Some(path) = config::app_log_path() {
        log::init(&path);
    }
    let Some(instance) = single::Instance::acquire() else {
        if !autostart {
            single::ask_running_copy_to_show();
        }
        return ExitCode::SUCCESS;
    };
    log!(
        "candela-app {} started{}",
        env!("CANDELA_VERSION"),
        match (launch.at_sign_in, launch.in_tray) {
            (true, _) => " at login",
            (false, true) => " after an update",
            _ => "",
        }
    );
    app::run(
        app::Options {
            autostart,
            at_sign_in: launch.at_sign_in,
        },
        instance,
    )
}
