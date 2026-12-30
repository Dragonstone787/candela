//! Finding Candela where it is already installed, for this account and for all
//! users, so Setup updates it in place, and what is set up to start it for this
//! account: the "Run" entries and the Start-menu shortcut that `candela install`
//! creates, and the account's login task.

use super::{env_dir, reg, shell};
use crate::scope::{Existing, Found, Scope};
use crate::{folder, package, version};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The tray app's and the service's "Run" entries (see `desktop.rs`).
pub const RUN_VALUES: [&str; 2] = ["Candela App", "Candela"];

/// The program folders that what starts Candela for this account points at: the
/// tray app's and the service's "Run" entries, the account's own Start-menu shortcut
/// (unless `!shortcut`: a run with administrator rights doesn't open files of the
/// account's) and its login tasks, where the folder still holds `candela.exe`
/// (leftovers of a deleted copy start nothing). `None` for a login task this user
/// may not read. Empty: nothing starts Candela. (The shortcuts for all users are no
/// account's own choice, so they don't count.) COM must be initialised.
pub fn registrations(shortcut: bool) -> Vec<Option<String>> {
    let mut found: Vec<Option<String>> = Vec::new();
    for value in RUN_VALUES {
        if let Some(command) = reg::string(Scope::User, reg::RUN_KEY, value) {
            found.push(
                folder::command_program(&command)
                    .as_deref()
                    .and_then(folder::parent),
            );
        }
    }
    if shortcut
        && let Some(target) =
            start_menu_link(shell::APP_LINK).and_then(|l| shell::shortcut_target(&l))
    {
        found.push(folder::parent(&target.to_string_lossy()));
    }
    let holds_candela = |d: &String| Path::new(d).join(package::SERVICE).is_file();
    let mut live: Vec<Option<String>> = found
        .into_iter()
        .flatten()
        .filter(holds_candela)
        .map(Some)
        .collect();
    for task in shell::login_tasks() {
        match task.program {
            None => live.push(None),
            Some(program) => {
                if let Some(dir) = folder::parent(&program).filter(holds_candela) {
                    live.push(Some(dir));
                }
            }
        }
    }
    live
}

/// `<Start menu>\Programs\<name>` of this user.
pub fn start_menu_link(name: &str) -> Option<PathBuf> {
    Some(env_dir("APPDATA")?.join(r"Microsoft\Windows\Start Menu\Programs").join(name))
}

/// Which installation the program folder `dir` is: the one for all users when it is
/// Program Files' Candela folder, or the folder the "Installed apps" entry for all
/// users names (both only administrators can change).
pub fn scope_of(dir: &Path) -> Scope {
    let text = dir.to_string_lossy();
    let known = shell::all_users_dir()
        .is_some_and(|d| folder::same(&d.to_string_lossy(), &text));
    if known || reg::entry_is_for(Scope::AllUsers, dir) {
        Scope::AllUsers
    } else {
        Scope::User
    }
}

/// Where Candela is installed. For this account: the folder of Setup's "Installed
/// apps" entry under `HKCU`, or else the folder something that starts Candela points
/// at, if it holds `candela.exe` and isn't the folder for all users. For all users:
/// Program Files' Candela folder, if it holds `candela.exe`. COM must be initialised.
pub fn existing() -> Found {
    let all_users_dir = shell::all_users_dir();
    let is_all_users = |d: &Path| {
        all_users_dir
            .as_deref()
            .is_some_and(|a| folder::same(&a.to_string_lossy(), &d.to_string_lossy()))
    };
    let user = reg::entry_location(Scope::User)
        .into_iter()
        .chain(registrations(true).into_iter().flatten())
        .map(PathBuf::from)
        .find(|d| !is_all_users(d) && d.join(package::SERVICE).is_file())
        .map(|dir| Existing {
            version: installed_version(&dir),
            dir,
            scope: Scope::User,
        });
    let all_users = all_users_dir
        .filter(|d| d.join(package::SERVICE).is_file())
        .map(|dir| Existing {
            version: installed_version(&dir),
            dir,
            scope: Scope::AllUsers,
        });
    Found { user, all_users }
}

/// The version of the Candela in `dir`.
pub fn installed_version(dir: &Path) -> Option<String> {
    let (code, out) = shell::run_hidden(
        &dir.join(package::SERVICE),
        &["--version"],
        Duration::from_secs(10),
    )
    .ok()?;
    (code == 0)
        .then(|| version::from_version_output(&out))
        .flatten()
}
