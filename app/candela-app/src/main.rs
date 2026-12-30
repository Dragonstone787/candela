//! `candela-app`: Candela's Windows tray app. A notification-area icon with a
//! menu (lighting on/off, profiles, start with Windows, restart or quit), the
//! control website in a window of its own (WebView2), and dashboard windows: a
//! screen's dashboard full screen on a monitor of your choice. The service itself
//! (`candela.exe`) keeps running in the background; this app only starts it when
//! it isn't running.

#![cfg_attr(windows, windows_subsystem = "windows")]
// Most of the logic is shared with the Windows-only parts and tested everywhere.
#![cfg_attr(not(windows), allow(dead_code))]

mod api;
mod config;
// What to do when a web view's browser engine fails.
mod crash;
// Administrator rights on Windows, shared with the service and Setup (each uses
// its part).
#[allow(dead_code)]
#[path = "../../../crates/candela-daemon/src/elevation.rs"]
mod elevation;
// The one writer of Candela's files (whole or not at all, never through a link
// with administrator rights), shared with the service and Setup.
#[allow(dead_code)]
#[path = "../../../crates/candela-core/src/files.rs"]
mod files;
// A dashboard window's pictures: when to ask for them and what the answers mean.
mod feed;
mod http;
// The notifications' icon from the program's icon: build.rs uses it, the tests
// check it here.
#[cfg(test)]
mod ico;
// The value drawn as the tray icon, apart from Windows' drawing.
mod icon_value;
// Where this account's service listens and how to know it, shared with the service
// (which writes the file this app reads).
#[allow(dead_code)]
#[path = "../../../crates/candela-daemon/src/instance_file.rs"]
mod instance_file;
// The website's five languages, shared with the service.
#[allow(dead_code)]
#[path = "../../../crates/candela-daemon/src/language.rs"]
mod language;
// The local token's file: the app signs its requests and its windows in with it
// (shared with the service, which writes it).
#[allow(dead_code)]
#[path = "../../../crates/candela-daemon/src/local_token_file.rs"]
mod local_token_file;
mod log;
// The login task's name per Windows account, shared with the service and Setup.
#[path = "../../../crates/candela-daemon/src/login_task.rs"]
mod login_task;
mod model;
// Which alerts become Windows notifications, and what they say.
mod notices;
// The window's colour before a page paints it.
mod paint;
// Where things go in a dashboard window, and whether another window hides it.
mod place;
mod screens;
mod settings;
mod starting;
mod tray_look;
// When the window's web view is built, rests and is freed.
mod view;
#[cfg(windows)]
mod win;
// The app's own words, in the website's language.
mod words;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    win::main()
}

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    eprintln!(
        "candela-app is Candela's Windows tray app. Elsewhere, run `candela open` for the \
         control website ({}).",
        config::ui_url(&config::service_endpoint().0)
    );
    std::process::ExitCode::FAILURE
}
