//! The parts of an installation for all users that need administrator rights. Setup
//! and the uninstaller start themselves with them (Windows asks) with an internal
//! argument (`--elevated-install`, `--elevated-uninstall`; see `args.rs`) and wait
//! for the exit code (see `outcome.rs`); they refuse to run without the rights.
//!
//! Whatever runs with administrator rights reaches beyond the user's account, so
//! these parts keep to places only administrators can change:
//! - The folder is `<Program Files>\Candela`, from Windows' known folder: never from
//!   an argument or an environment variable (a user can set their own
//!   `%ProgramFiles%`). The uninstaller works only from that folder, or the one the
//!   "Installed apps" entry under `HKLM` names.
//! - They write there, under `HKLM`, in the Start menu for all users, in Windows'
//!   system folders and in the Task Scheduler; never in the user's profile, where a
//!   program running as the user could have put a link to somewhere else. Their log
//!   is `setup.log` in the program folder.
//! - The only programs they run are `candela.exe` from that folder (pointing this
//!   account's login task at it; renewing Candela's audio plugin on the microphones
//!   and outputs, or taking it off them, and the keyboard layouts made with it off
//!   the PC)
//!   and Windows' own `cmd.exe` and `PING.EXE` (the uninstaller deleting itself), by
//!   their full paths. DLLs load from System32 only,
//!   and they work in System32: Setup itself may run from Downloads, which the user
//!   can change.
//! - They show no window.
//!
//! Installing: stop the Candela that runs from the folder (as far as it can; files
//! in use are renamed aside), put the package and the uninstaller there, add them to
//! the folder's list of Candela's files, renew Candela's audio plugin where it is on
//! microphones or outputs and older than the new one (`candela.exe --micfx-host
//! renew`; a failure is only logged), write the "Installed apps" entry under
//! `HKLM` and the Start-menu shortcuts for all users, and with `--login-task` run
//! `candela.exe --autostart-task on`, which points this account's login task at the
//! folder.
//!
//! Uninstalling: stop Candela, delete every account's login task that starts it from
//! the folder, the Start-menu shortcuts for all users and (unless `--keep-chroma`,
//! another copy of Candela staying set up) Candela's game libraries in Windows'
//! system folders, the registry entry of the one for Logitech games (what was there
//! before comes back) and its audio plugin on the microphones and outputs
//! (`candela.exe --micfx-host remove-all`, which puts their effects back as they
//! were) and the keyboard layouts made with it (`candela.exe --keyboard-layout
//! remove-all`) and its own key under `HKLM`, then Candela's files (and nothing else:
//! see `removal.rs`); when they are
//! all gone, the "Installed apps" entry and, once this program has ended, itself
//! and the folder if it is empty. If files are in use, the entry and the
//! uninstaller stay, for another try after a restart. The uninstaller started with
//! administrator rights from the start (as Windows' "Installed apps" starts it)
//! does the same work in its own run (see `uninstall.rs`).

use super::{Com, Single, VERSION, all_users_log, delete_all, list, procs, reg, shell, today};
use crate::args::Internal;
use crate::entry::{self, Record};
use crate::log::{self, log};
use crate::outcome::{self, Failure, Problems};
use crate::scope::Scope;
use crate::words::{Said, Text, steps};
use crate::{embedded, installed_files, package, removal};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;
use windows::Win32::System::Com::COINIT_MULTITHREADED;
use windows::core::w;

/// Runs an internal part with administrator rights and exits with its outcome.
pub fn run(internal: &Internal) -> ExitCode {
    let result = if shell::is_elevated() {
        shell::harden();
        let _com = Com::init(COINIT_MULTITHREADED);
        match Single::acquire(w!("Global\\Candela.Setup.AllUsers")) {
            None => Err(Failure::Busy),
            Some(_lock) => {
                let work = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    match internal {
                        Internal::Install { login_task } => install(*login_task),
                        Internal::Uninstall { keep_chroma } => uninstall(*keep_chroma),
                        Internal::Copy(_) => Err(Failure::NotInstalled),
                    }
                }));
                match work {
                    Ok(result) => result,
                    Err(_) => {
                        log!("stopped because of an internal error");
                        return ExitCode::FAILURE;
                    }
                }
            }
        }
    } else {
        Err(Failure::NotElevated)
    };
    if let Err(f) = &result {
        log!("nothing done: {f:?}");
    }
    log::close();
    ExitCode::from(outcome::code(result))
}

/// Installs or updates Candela in `<Program Files>\Candela` (see the module notes).
fn install(login_task: bool) -> Result<Problems, Failure> {
    let dir = shell::all_users_dir().ok_or(Failure::NoFolder)?;
    log::init(&all_users_log(&dir));
    let dir_text = dir.to_string_lossy().into_owned();
    log!(
        "Setup {VERSION}, with administrator rights: installing for all users into {dir_text}{}",
        if login_task {
            ", and this account's login task"
        } else {
            ""
        }
    );
    package::list(embedded::PAYLOAD).map_err(|e| {
        log!("{e}");
        Failure::Damaged
    })?;
    let mut problems = Problems::default();
    let running = procs::stop_candela(&dir, &|s| log!("{}", s[0])).map_err(|_| Failure::Firmware)?;
    if !running.is_empty() {
        log!("still running: {}", Said::Several(running, " | "));
        problems.insert(Problems::RUNNING);
    }

    let previous = reg::record(Scope::AllUsers, &dir).unwrap_or_default();
    let installed = package::install(
        embedded::PAYLOAD,
        &[(entry::UNINSTALLER, embedded::UNINSTALLER)],
        &dir,
    )
    .map_err(|e| {
        log!("{e}");
        Failure::Files
    })?;
    log!("installed {} files", installed.len());
    // The log of these parts is Candela's file too.
    let installed = entry::merge_files(&installed, &[log::FILE.to_string()]);
    super::install::record_files(&dir, &installed);
    renew_audio_plugin(&dir);
    let record = Record {
        files: entry::merge_files(&previous.files, &installed),
    };
    let values = entry::values(
        &dir_text,
        VERSION,
        package::size_kib(&dir, &record.files),
        &today(),
        &record,
    );
    if let Err(e) = reg::write_entry(Scope::AllUsers, &values) {
        log!("{e}");
        problems.insert(Problems::ENTRY);
    }
    if let Err(e) = shortcuts(&dir) {
        log!("{e}");
        problems.insert(Problems::SHORTCUTS);
    }
    if login_task {
        // From the folder only administrators can change, so this program is
        // Candela's own.
        let candela = dir.join(package::SERVICE);
        match shell::run_hidden(&candela, &["--autostart-task", "on"], Duration::from_secs(60)) {
            Ok((0, out)) => log!("candela --autostart-task on: {out}"),
            Ok((code, out)) => {
                log!("candela --autostart-task on failed ({code}): {out}");
                problems.insert(Problems::LOGIN_TASK);
            }
            Err(e) => {
                log!("{e}");
                problems.insert(Problems::LOGIN_TASK);
            }
        }
    }
    log!("done: {problems:?}");
    Ok(problems)
}

/// The Start-menu shortcut for all users, as `candela install` makes the user's own:
/// the tray app (or without it `candelaw.exe open`). An earlier version's one for the
/// game log goes.
fn shortcuts(dir: &Path) -> Result<(), String> {
    let programs = shell::common_programs()
        .ok_or("Windows didn't say where the Start menu for all users is")?;
    let service = dir.join(package::SERVICE);
    let app = dir.join(entry::APP);
    let (target, args, icon) = if app.is_file() {
        (app.clone(), "", app)
    } else {
        (dir.join("candelaw.exe"), "open", service)
    };
    shell::write_shortcut(
        &programs.join(shell::APP_LINK),
        &target,
        args,
        &icon,
        "Open the Candela control panel",
    )?;
    let old = programs.join(shell::OLD_GAME_LOG_LINK);
    if shell::shortcut_points_into(&old, dir) {
        fs::remove_file(&old).map_err(|e| format!("{}: {e}", old.display()))?;
        log!("deleted {}", old.display());
    }
    Ok(())
}

/// Uninstalls Candela for all users from this uninstaller's own folder (see the
/// module notes).
fn uninstall(keep_chroma: bool) -> Result<Problems, Failure> {
    let exe = std::env::current_exe().map_err(|_| Failure::NotInstalled)?;
    let dir = all_users_folder(&exe).ok_or(Failure::NotInstalled)?;
    log::init(&all_users_log(&dir));
    log!(
        "Uninstaller {VERSION}, with administrator rights: uninstalling Candela for all users \
         from {}",
        dir.display()
    );
    let keep = exe
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let problems = uninstall_here(&dir, &keep, keep_chroma, &|s| log!("{}", s[0]))?;
    if !problems.contains(Problems::FILES_LEFT) {
        // Nothing else holds this file: the window that started this runs from a
        // copy (see `uninstall.rs`), or with `--silent` ends right after this.
        finish(&exe, &dir);
    }
    Ok(problems)
}

/// The folder of the installation for all users that the uninstaller `exe` is in,
/// and still holds Candela or is named by the "Installed apps" entry for all users;
/// `None` for a copy of the uninstaller anywhere else, which deletes nothing.
pub fn all_users_folder(exe: &Path) -> Option<PathBuf> {
    let dir = exe.parent()?.to_path_buf();
    (super::detect::scope_of(&dir) == Scope::AllUsers
        && (dir.join(package::SERVICE).is_file() || reg::entry_is_for(Scope::AllUsers, &dir)))
    .then_some(dir)
}

/// The work for all users in their folder `dir` (see the module notes), with
/// administrator rights: everything but the running uninstaller `keep` and the log,
/// which go once this program has ended ([`finish`]). `keep_chroma`: another copy of
/// Candela still uses its game libraries, audio plugin and keyboard layouts. `status`
/// hears each step. Nothing is done while a device gets new firmware
/// ([`Failure::Firmware`]).
pub fn uninstall_here(dir: &Path, keep: &str, keep_chroma: bool, status: &dyn Fn(&Text)) -> Result<Problems, Failure> {
    let record = reg::record(Scope::AllUsers, dir);
    let listed = installed_files::read(dir);
    log!("Setup's notes: {record:?}; the folder's list: {listed:?}");
    let mut problems = Problems::default();
    let running = procs::stop_candela_to_remove(dir, status).map_err(|_| Failure::Firmware)?;
    if !running.is_empty() {
        log!("still running: {}", Said::Several(running, " | "));
        problems.insert(Problems::RUNNING);
    }
    status(&steps::REMOVING_TASKS);
    if !delete_login_tasks(dir) {
        problems.insert(Problems::LOGIN_TASK);
    }
    if !delete_shortcuts(dir) {
        problems.insert(Problems::SHORTCUTS);
    }
    if keep_chroma {
        log!(
            "Candela's game libraries, audio plugin and keyboard layouts stay: another copy of \
             Candela is set up"
        );
    } else {
        // Before the file it names goes.
        if let Err(e) = super::uninstall::unregister_logitech_library() {
            log!("the registry entry of Candela's library for Logitech games: {e}");
            problems.insert(Problems::CHROMA);
        }
        for copy in super::uninstall::game_library_copies() {
            match fs::remove_file(&copy) {
                Ok(()) => log!("deleted {}", copy.display()),
                Err(e) => {
                    log!("{}: {e}", copy.display());
                    problems.insert(Problems::CHROMA);
                }
            }
        }
        remove_audio_plugin(dir, status);
        remove_keyboard_layouts(dir, status);
        // Last of what is in Candela's key under `HKLM`, which goes when it is empty.
        super::account::remove_boot_id(Scope::AllUsers);
    }

    // Candela's files; this uninstaller, its log and the list of Candela's files go
    // last.
    status(&steps::DELETING_FILES);
    let is_log = |p: &PathBuf| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case(log::FILE));
    let names = removal::candela_names(&listed, record.as_ref());
    let files: Vec<PathBuf> = removal::removals(dir, &names, keep)
        .into_iter()
        .filter(|p| !is_log(p))
        .collect();
    let left = delete_all(files);
    if !left.is_empty() {
        log!("still in use: {}", list(&left));
        problems.insert(Problems::FILES_LEFT);
        return Ok(problems);
    }
    let _ = fs::remove_file(removal::list_file(dir));
    let others: Vec<PathBuf> = removal::others(dir, keep)
        .into_iter()
        .filter(|p| !is_log(p))
        .collect();
    if !others.is_empty() {
        log!("files that aren't Candela's stay: {}", list(&others));
    }
    if reg::entry_is_for(Scope::AllUsers, dir)
        && let Err(e) = reg::delete_entry(Scope::AllUsers)
    {
        log!("{e}");
        problems.insert(Problems::ENTRY);
    }
    log!("uninstalled ({problems:?})");
    Ok(problems)
}

/// Renews Candela's audio plugin on the microphones and outputs it is on, if it is
/// set up on this PC: `candela.exe --micfx-host renew` from the folder, with these
/// rights. The job itself finds out whether the plugin registered is older than the
/// new one (by its level, which rises only when what the plugin does changes), and
/// leaves it otherwise; when it renews it, Windows Audio restarts once. A failure is
/// logged and never stops Setup: the Audio page then offers to renew it.
fn renew_audio_plugin(dir: &Path) {
    if !removal::audio_plugin_set_up(|key| reg::key_exists(Scope::AllUsers, key)) {
        return;
    }
    let candela = dir.join(package::SERVICE);
    match shell::run_hidden(&candela, &removal::AUDIO_PLUGIN_RENEWAL, Duration::from_secs(300)) {
        Ok((0, out)) => log!("candela --micfx-host renew: done {out}"),
        Ok((code, out)) => log!(
            "candela --micfx-host renew failed ({code}): {out}; the devices keep the plugin they \
             had, and the Audio page offers to renew it"
        ),
        Err(e) => log!("renewing the audio plugin: {e}"),
    }
}

/// Takes Candela's audio plugin off every microphone and output it was added to,
/// if it is set up on this PC: `candela.exe --micfx-host remove-all` from the
/// folder, with these rights. Whether it is gone, the part that started this one
/// reads for itself (the keys under `HKLM`), and notes.
fn remove_audio_plugin(dir: &Path, status: &dyn Fn(&Text)) {
    if !removal::audio_plugin_set_up(|key| reg::key_exists(Scope::AllUsers, key)) {
        return;
    }
    status(&steps::REMOVING_PLUGIN_ALL);
    let candela = dir.join(package::SERVICE);
    // Windows Audio stops and starts once or twice, within a minute each time.
    match shell::run_hidden(&candela, &removal::AUDIO_PLUGIN_REMOVAL, Duration::from_secs(300)) {
        Ok((0, out)) => log!("candela --micfx-host remove-all: done {out}"),
        Ok((code, out)) => log!("candela --micfx-host remove-all failed ({code}): {out}"),
        Err(e) => log!("removing the audio plugin: {e}"),
    }
}

/// Takes the keyboard layouts made with Candela off the PC, if there are any:
/// `candela.exe --keyboard-layout remove-all` from the folder, with these rights. They
/// have left the list of the account that uninstalls; in another account's, Windows
/// leaves out a layout that is gone. As with the audio plugin, the part that started
/// this one looks whether they are gone.
fn remove_keyboard_layouts(dir: &Path, status: &dyn Fn(&Text)) {
    if !reg::key_exists(Scope::AllUsers, removal::KEYBOARD_LAYOUTS_KEY) {
        return;
    }
    status(&steps::REMOVING_LAYOUTS_ALL);
    let candela = dir.join(package::SERVICE);
    match shell::run_hidden(&candela, &removal::KEYBOARD_LAYOUTS_REMOVAL, Duration::from_secs(120)) {
        Ok((code, out)) => log!("candela --keyboard-layout remove-all ({code}): {out}"),
        Err(e) => log!("removing the keyboard layouts: {e}"),
    }
}

/// Once the work for all users is done: closes and deletes its log, and has the
/// uninstaller `exe` deleted once this program has ended, then the folder `dir` if
/// it is empty by then.
pub fn finish(exe: &Path, dir: &Path) {
    log!("deleting {} once it has ended", exe.display());
    log::close();
    let _ = fs::remove_file(all_users_log(dir));
    let _ = shell::delete_after_exit(exe, dir);
}

/// Deletes every account's login task that starts Candela from `dir` (other
/// copies' tasks stay). `false` when some could not be deleted.
fn delete_login_tasks(dir: &Path) -> bool {
    let tasks = match shell::candela_tasks() {
        Ok(tasks) => tasks,
        Err(e) => {
            log!("login tasks: {e}");
            return false;
        }
    };
    let mut ok = true;
    for task in tasks {
        if !task.starts_from(dir, false) {
            log!(
                "the login task \"{}\" stays: it starts {}",
                task.name,
                task.program.as_deref().unwrap_or("a program that can't be read")
            );
            continue;
        }
        match shell::delete_task(&task.name) {
            Ok(()) => log!("deleted the login task \"{}\"", task.name),
            Err(e) => {
                log!("the login task \"{}\": {e}", task.name);
                ok = false;
            }
        }
    }
    ok
}

/// Deletes the Start-menu shortcuts for all users that start Candela from `dir`.
/// `false` when one stays.
fn delete_shortcuts(dir: &Path) -> bool {
    let Some(programs) = shell::common_programs() else {
        return true;
    };
    let mut ok = true;
    for name in [shell::APP_LINK, shell::OLD_GAME_LOG_LINK] {
        let link = programs.join(name);
        if !shell::shortcut_points_into(&link, dir) {
            continue;
        }
        match fs::remove_file(&link) {
            Ok(()) => log!("deleted {}", link.display()),
            Err(e) => {
                log!("{}: {e}", link.display());
                ok = false;
            }
        }
    }
    ok
}
