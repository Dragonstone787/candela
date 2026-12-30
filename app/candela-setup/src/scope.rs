//! The two ways Candela can be installed, and the choices that depend on them
//! (tested everywhere; the Windows parts act on them).
//!
//! - **Just for me**: `%LOCALAPPDATA%\Programs\Candela` (or a folder of the user's
//!   choosing), without administrator rights; the "Installed apps" entry is under
//!   `HKCU`. Candela updates itself there.
//! - **All users**: `<Program Files>\Candela`, which only administrators can change,
//!   so a program running as the user can't swap the files that Candela's login task
//!   runs with administrator rights. Windows asks for permission once; the entry is
//!   under `HKLM` and the shortcuts are in the Start menu for all users. Every
//!   Windows account links itself on its first start, with its own settings,
//!   profiles and starting with Windows.

use crate::folder;
use std::path::PathBuf;

/// Where an installation belongs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// This Windows account only.
    User,
    /// Every account of the PC, from Program Files.
    AllUsers,
}

/// An installation found on this PC.
#[derive(Clone, Debug)]
pub struct Existing {
    pub dir: PathBuf,
    /// Its version (`candela --version`), when it answers.
    pub version: Option<String>,
    pub scope: Scope,
}

/// What is installed: a copy for this account, and the copy for all users.
#[derive(Clone, Debug, Default)]
pub struct Found {
    pub user: Option<Existing>,
    pub all_users: Option<Existing>,
}

/// What Setup does, once chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Job {
    /// Install or update the copy for this account (Setup as it always was).
    User,
    /// Install or update the copy for all users. `move_from_user`: this account's
    /// own copy moves there, and is removed.
    AllUsers { move_from_user: bool },
}

/// What Setup offers, first choice first (`--silent` takes the first):
/// - with `--all-users`, only the installation for all users (moving this account's
///   copy there when it has one);
/// - this account's copy found: update it, or move it to all users;
/// - only the copy for all users found: update it;
/// - nothing found: install for me, or for all users.
///
/// `all_users_possible`: Windows says where Program Files is. Empty: nothing fits.
pub fn choices(
    user_found: bool,
    all_users_found: bool,
    all_users_arg: bool,
    all_users_possible: bool,
) -> Vec<Job> {
    let all_users = all_users_possible.then_some(Job::AllUsers {
        move_from_user: user_found,
    });
    if all_users_arg || (all_users_found && !user_found) {
        all_users.into_iter().collect()
    } else {
        std::iter::once(Job::User).chain(all_users).collect()
    }
}

/// Whether the part with administrator rights runs this account's
/// `candela.exe --autostart-task on`, which points the account's login task at the
/// folder for all users. `task`: the account's login task, if it has one, with the
/// program it starts when that can be read. Only for a task that starts Candela from
/// the folder it leaves (`old`) or the one for all users (`new`): another copy's task
/// stays that copy's. A task that can't be read counts only when leaving a folder,
/// where it would otherwise start nothing. And only when Windows' prompt elevates
/// this same account (`elevates_as_self`), or the task would go to the account that
/// typed its password into the prompt.
pub fn recreate_login_task(
    task: Option<Option<&str>>,
    old: Option<&str>,
    new: &str,
    elevates_as_self: bool,
) -> bool {
    if !elevates_as_self {
        return false;
    }
    match task {
        None => false,
        Some(None) => old.is_some(),
        Some(Some(program)) => folder::parent(program).is_some_and(|dir| {
            folder::same(&dir, new) || old.is_some_and(|old| folder::same(&dir, old))
        }),
    }
}

/// Whether a login task's name is one Candela gives: `Candela (user)` for an
/// account, or the name of 0.1.14 and older (see `login_task.rs`). Task names
/// ignore case.
pub fn is_candela_task(name: &str) -> bool {
    let lower = name.trim().to_lowercase();
    lower == crate::login_task::LEGACY_NAME.to_lowercase()
        || (lower.starts_with("candela (") && lower.ends_with(')'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::login_task::{LEGACY_NAME, name_for};

    const MOVE: Job = Job::AllUsers {
        move_from_user: true,
    };
    const ALL: Job = Job::AllUsers {
        move_from_user: false,
    };

    #[test]
    fn setup_offers_what_fits_what_is_installed() {
        // Nothing yet: for me first (Enter and `--silent` keep today's install).
        assert_eq!(choices(false, false, false, true), vec![Job::User, ALL]);
        // This account's copy: update it, or move it.
        assert_eq!(choices(true, false, false, true), vec![Job::User, MOVE]);
        assert_eq!(choices(true, true, false, true), vec![Job::User, MOVE]);
        // Only the copy for all users: update that one.
        assert_eq!(choices(false, true, false, true), vec![ALL]);
        // `--all-users`: only that.
        assert_eq!(choices(false, false, true, true), vec![ALL]);
        assert_eq!(choices(true, false, true, true), vec![MOVE]);
        assert_eq!(choices(false, true, true, true), vec![ALL]);
        // Without Program Files, only the copy for this account.
        assert_eq!(choices(false, false, false, false), vec![Job::User]);
        assert_eq!(choices(true, false, false, false), vec![Job::User]);
        assert_eq!(choices(false, true, false, false), Vec::<Job>::new());
        assert_eq!(choices(false, false, true, false), Vec::<Job>::new());
    }

    #[test]
    fn the_login_task_follows_its_copy_to_all_users() {
        let old = r"C:\Users\Jo\AppData\Local\Programs\Candela";
        let new = r"C:\Program Files\Candela";
        let in_old = format!(r"{old}\candelaw.exe");
        let in_new = r"C:\Program Files\Candela\candelaw.exe";
        // Moving: a task that starts the old copy (or this one) is re-created.
        assert!(recreate_login_task(Some(Some(&in_old)), Some(old), new, true));
        assert!(recreate_login_task(
            Some(Some(&in_old.to_uppercase())),
            Some(old),
            new,
            true
        ));
        assert!(recreate_login_task(Some(Some(in_new)), Some(old), new, true));
        assert!(recreate_login_task(Some(None), Some(old), new, true));
        // Another copy's task, or none, stays as it is.
        assert!(!recreate_login_task(
            Some(Some(r"D:\Candela\candelaw.exe")),
            Some(old),
            new,
            true
        ));
        assert!(!recreate_login_task(None, Some(old), new, true));
        // A fresh installation: only a task that already starts this folder.
        assert!(recreate_login_task(Some(Some(in_new)), None, new, true));
        assert!(!recreate_login_task(Some(None), None, new, true));
        assert!(!recreate_login_task(Some(Some(&in_old)), None, new, true));
        // A prompt that elevates another account never makes this account's task.
        assert!(!recreate_login_task(Some(Some(&in_old)), Some(old), new, false));
    }

    #[test]
    fn candelas_login_tasks_are_known_by_name() {
        assert!(is_candela_task(&name_for("Jo")));
        assert!(is_candela_task(&name_for("Jo Co (Admin)")));
        assert!(is_candela_task(LEGACY_NAME));
        assert!(is_candela_task("candela (SAM)"));
        assert!(!is_candela_task("Candela Updater"));
        assert!(!is_candela_task("Candela (Jo"));
        assert!(!is_candela_task("OneDrive Candela (Jo)"));
        assert!(!is_candela_task(""));
    }
}
