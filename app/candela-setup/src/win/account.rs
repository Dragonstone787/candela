//! What starts Candela for this Windows account, and its own Start-menu shortcuts:
//! removed by the uninstaller itself, so uninstalling never depends on the
//! `candela.exe` it removes (a damaged or missing one would otherwise stop it). Only
//! what starts the copy in the folder being removed goes; another copy's stays.
//!
//! - The Run entries "Candela App" and "Candela" (see `desktop.rs`), with their
//!   "Startup apps" switches.
//! - The account's Start-menu shortcuts that open that copy.
//! - The account's login task (see `login_task.rs`): deleted through the Task
//!   Scheduler where this account may; one made with administrator rights needs
//!   them, so Windows' own `schtasks.exe` deletes it with them (Windows asks).
//! - The name and icon Windows shows on Candela's notifications (the tray app's
//!   `win/notify.rs` writes them when it starts).
//! - The id of this start of Windows Candela keeps in the account's part of the
//!   registry ([`remove_boot_id`]; the uninstaller's part with administrator rights
//!   removes the PC's own).

use super::shell::{self, Elevated};
use super::{detect, reg};
use crate::folder;
use crate::log::log;
use crate::removal;
use crate::scope::Scope;
use crate::words::{Said, Text, say, steps, uninstall as words};
use std::fs;
use std::path::Path;
use windows::Win32::Foundation::HWND;

/// Deletes this account's Run entries that start a program in `dir`, and their
/// "Startup apps" switches. Returns a note for each that stays.
pub fn remove_run_entries(dir: &Path) -> Vec<Said> {
    let dir_text = dir.to_string_lossy();
    let mut notes = Vec::new();
    for value in detect::RUN_VALUES {
        let Some(command) = reg::string(Scope::User, reg::RUN_KEY, value) else {
            continue;
        };
        if !folder::command_starts_from(&command, &dir_text) {
            continue;
        }
        match reg::delete_value(Scope::User, reg::RUN_KEY, value) {
            Ok(()) => {
                log!("removed the Run entry \"{value}\" ({command})");
                let _ = reg::delete_value(Scope::User, reg::APPROVED_RUN_KEY, value);
            }
            Err(e) => {
                log!("{e}");
                notes.push(say(&words::RUN_ENTRY_STAYS).with("name", value).with("why", e));
            }
        }
    }
    notes
}

/// Where Windows reads the name and icon of Candela's notifications for this
/// account (`HKEY_CURRENT_USER`): values only.
const NOTIFICATIONS_KEY: &str = r"Software\Classes\AppUserModelId\Candela.App";

/// Deletes the name and icon of Candela's notifications for this account. Only
/// when no other copy of Candela stays set up: that one would still use them.
pub fn remove_notification_name() {
    match reg::delete_key(Scope::User, NOTIFICATIONS_KEY) {
        Ok(()) => log!("removed the name of Candela's notifications"),
        Err(e) => log!("{e}"),
    }
}

/// Deletes Candela's id of this start of Windows (`scope`: the account's, or the
/// PC's, which takes administrator rights), and then Candela's own key if nothing
/// else is in it. Once Candela has stopped, which makes a new one when it starts,
/// and only when no other copy stays set up. A Candela installed again before the
/// next restart then goes by when Windows started; where the PC's id was there too
/// it takes this for another start, and forgets what it kept for the last one.
pub fn remove_boot_id(scope: Scope) {
    let done = reg::delete_key(scope, removal::BOOT_KEY)
        .and_then(|()| reg::delete_empty_key(scope, removal::CANDELA_KEY));
    match done {
        Ok(true) => log!("removed Candela's empty registry key ({scope:?})"),
        Ok(false) => {}
        Err(e) => log!("{e}"),
    }
}

/// Deletes this account's Start-menu shortcuts that open Candela from `dir`. COM
/// must be initialised.
pub fn remove_shortcuts(dir: &Path) {
    for name in [shell::APP_LINK, shell::OLD_GAME_LOG_LINK] {
        if let Some(link) = detect::start_menu_link(name)
            && shell::shortcut_points_into(&link, dir)
        {
            match fs::remove_file(&link) {
                Ok(()) => log!("removed {}", link.display()),
                Err(e) => log!("{}: {e}", link.display()),
            }
        }
    }
}

/// Deletes this account's login tasks that start Candela from `dir`, and those it
/// may not read when `unreadable_too` (a task this account can't read is taken to
/// be Candela's: it has Candela's name). Each goes through the Task Scheduler
/// first; one made with administrator rights needs them, so Windows' own
/// `schtasks.exe` deletes it with them (never a program from Candela's folder,
/// which any program of this account could have replaced). Usually one task, so at
/// most one Windows prompt. COM must be initialised. `owner`: the window a prompt
/// belongs to.
pub fn remove_login_tasks(
    dir: &Path,
    unreadable_too: bool,
    owner: Option<HWND>,
    notes: &mut Vec<Said>,
    status: &dyn Fn(&Text),
) {
    for task in shell::login_tasks() {
        if !task.starts_from(dir, unreadable_too) {
            continue;
        }
        let name = &task.name;
        let stays = |why: &Text| say(why).with("name", name.as_str());
        match shell::delete_task(name) {
            Ok(()) => {
                log!("removed the login task \"{name}\"");
                continue;
            }
            Err(e) => log!("the login task \"{name}\" needs administrator rights to go ({e})"),
        }
        let Some(schtasks) = shell::system_program("schtasks.exe") else {
            notes.push(stays(&words::TASK_STAYS_NO_TOOL));
            continue;
        };
        status(&steps::REMOVING_TASK);
        // The name has no quotes (see login_task.rs), so it stays one argument.
        match shell::run_elevated(&schtasks, &format!("/Delete /TN \"{name}\" /F"), owner) {
            Ok(0) => log!("removed the login task \"{name}\" with administrator rights"),
            Ok(code) => notes.push(stays(&words::TASK_STAYS_CODE).with("code", code)),
            Err(Elevated::Declined) => notes.push(stays(&words::TASK_STAYS_DECLINED)),
            Err(Elevated::Failed(e)) => notes.push(stays(&words::TASK_STAYS_WHY).with("why", e)),
        }
    }
}
