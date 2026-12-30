//! `Candela-Setup.exe`: installs Candela for the signed-in user, without
//! administrator rights, into `%LOCALAPPDATA%\Programs\Candela` (or updates it where
//! it is installed), or for all users into `<Program Files>\Candela` (Windows asks
//! for permission once; see `scope.rs`), adds it to Windows' "Installed apps" and
//! starts it. The same program without a package is the uninstaller it leaves in the
//! program folder (`uninstall.exe`). See docs/guide/install-windows.md.

#![cfg_attr(windows, windows_subsystem = "windows")]
// Most of the logic is shared with the Windows-only parts and tested everywhere.
#![cfg_attr(not(windows), allow(dead_code))]

mod args;
mod entry;
mod folder;
mod http;
mod layout;
mod log;
mod outcome;
mod package;
mod page;
mod removal;
mod scope;
mod stopping;
mod template;
mod version;
#[cfg(windows)]
mod win;
mod words;

/// The name of each account's login task, shared with the service and the tray app.
#[path = "../../../crates/candela-daemon/src/login_task.rs"]
mod login_task;

/// Which of two betas is newer, shared with the updater.
#[path = "../../../crates/candela-daemon/src/pre_release.rs"]
mod pre_release;

/// The five languages and Windows' own, shared with the service and the tray app.
#[allow(dead_code)]
#[path = "../../../crates/candela-daemon/src/language.rs"]
mod language;

/// Administrator rights on Windows, shared with the service and the tray app (each
/// uses its part).
#[allow(dead_code)]
#[path = "../../../crates/candela-daemon/src/elevation.rs"]
mod elevation;

/// The list of Candela's files in its program folder, shared with the updater.
#[path = "../../../crates/candela-daemon/src/installed_files.rs"]
mod installed_files;
// The local token's file: the service wants it before it stops (`http.rs`).
#[allow(dead_code)]
#[path = "../../../crates/candela-daemon/src/local_token_file.rs"]
mod local_token_file;
// The instance file: the service proves it is this account's before the token
// goes to it (`http.rs`).
#[allow(dead_code)]
#[path = "../../../crates/candela-daemon/src/instance_file.rs"]
mod instance_file;

/// The one writer of Candela's files (whole or not at all, never through a link
/// with administrator rights), shared with the service.
#[allow(dead_code)]
#[path = "../../../crates/candela-core/src/files.rs"]
mod files;

/// The package and the uninstaller when this build is Setup (see build.rs); empty
/// in the uninstaller.
mod embedded {
    include!(concat!(env!("OUT_DIR"), "/embedded.rs"));
}

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    win::main()
}

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    eprintln!(
        "Candela-Setup installs Candela on Windows. On Linux, unpack candela-linux-x64.zip \
         and run `candela --background` (see docs/guide/install-linux.md)."
    );
    std::process::ExitCode::FAILURE
}

#[cfg(test)]
mod tests {
    #[test]
    fn test_builds_carry_no_package() {
        // Tests build without CANDELA_SETUP_PAYLOAD: the uninstaller's build.
        assert!(super::embedded::PAYLOAD.is_empty());
        assert!(super::embedded::UNINSTALLER.is_empty());
        assert!(!env!("CANDELA_VERSION").is_empty());
    }
}
