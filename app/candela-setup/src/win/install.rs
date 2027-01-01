//! Installing: the work behind Setup's window (`window.rs`), also run by `--silent`.
//!
//! For this account (Setup as it always was):
//! 1. Stop Candela if it runs from the folder (see `procs.rs`).
//! 2. Put the package's files and the uninstaller in the folder; files in use are
//!    renamed to `*.old` first, as the updater does. Only Candela's files are ever
//!    replaced: a folder with other files in it gets a "Candela" folder
//!    (`folder::from_picked`, for a folder picked, typed or passed with `--dir`),
//!    and a folder that didn't hold Candela keeps every file it has
//!    (`package::install` stops instead).
//! 3. Write the "Installed apps" entry.
//! 4. If nothing starts Candela yet (a first install), run the installed
//!    `candela.exe install --user`: the tray app and the service start at sign-in
//!    without administrator rights, and the Start menu gets its entries. An update
//!    leaves that as the user set it up (an elevated login task, or autostart off).
//! 5. Start the tray app.
//!
//! For all users (see `scope.rs`), Setup starts itself with administrator rights
//! (Windows asks once) for steps 1 to 3 in `<Program Files>\Candela`, with the entry
//! under `HKLM` and the Start-menu shortcuts for all users (see `elevated.rs`), and
//! waits for its exit code. Then, without those rights, it does this account's part:
//! - moving this account's own copy there: stop that copy, delete its files, its
//!   entry and its own Start-menu shortcuts (the settings stay), and point the
//!   account's Run entries at the new folder, so Candela starts as it did. A login
//!   task that started the old copy is pointed at the new folder by the part with
//!   administrator rights;
//! - a first installation: step 4;
//! - an update: nothing; starting with Windows stays as each account set it up.
//!
//! Then step 5. Every other account links itself when it first opens Candela.

use super::account;
use super::detect;
use super::dialog::{self, Icon};
use super::shell::{self, Elevated};
use super::{VERSION, all_users_log, delete_all, env_dir, list, procs, reg, today};
use crate::args::{self, Args};
use crate::entry::{self, Record};
use crate::log::{self, log};
use crate::outcome::{self, Failure, Outcome};
use crate::page::Done;
use crate::scope::{self, Found, Job, Scope};
use crate::stopping::{self, Restart};
use crate::words::{Said, Text, problems, say, sentences, setup, steps, uninstall};
use crate::{embedded, folder, installed_files, package, removal};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;
use windows::Win32::Foundation::HWND;

/// The folders Setup refuses for this user: Windows and Program Files, as the
/// environment and as Windows itself name them.
fn protected() -> Vec<String> {
    [
        "SystemRoot",
        "windir",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramW6432",
    ]
    .iter()
    .filter_map(|v| std::env::var(v).ok())
    .chain(
        shell::system_folders()
            .iter()
            .map(|d| d.to_string_lossy().into_owned()),
    )
    .collect()
}

pub(super) fn check_dir(dir: &Path) -> Result<(), Said> {
    folder::refusal(&dir.to_string_lossy(), &protected()).map_or(Ok(()), Err)
}

/// Adds the files just put in `dir` to its list of Candela's files, which the
/// uninstaller deletes (see `removal.rs`). Without the list it still knows them
/// from Setup's notes and its own package, so a failure is only logged. Written by
/// the writer the service uses too: whole, and with administrator rights never
/// through a link.
pub(super) fn record_files(dir: &Path, installed: &[String]) {
    let write = |path: &Path, bytes: &[u8]| crate::files::write_atomic(path, bytes, crate::elevation::is_elevated());
    if let Err(e) = installed_files::record(dir, installed.iter().map(String::as_str), write) {
        log!("the list of Candela's files in {}: {e}", dir.display());
    }
}

/// Step 4 (see the module notes): `candela install --user`. Whether it worked.
fn set_up_autostart(dir: &Path, status: &dyn Fn(&Text), notes: &mut Vec<Said>) -> bool {
    status(&steps::ADDING_START);
    let failed = |why: Said| say(&setup::AUTOSTART_FAILED).with("why", why);
    match shell::run_hidden(
        &dir.join(package::SERVICE),
        &["install", "--user"],
        Duration::from_secs(60),
    ) {
        Ok((0, out)) => {
            log!("candela install --user: {out}");
            true
        }
        Ok((code, out)) => {
            log!("candela install --user failed ({code}): {out}");
            notes.push(failed(out.into()));
            false
        }
        Err(e) => {
            log!("{e}");
            notes.push(failed(e));
            false
        }
    }
}

/// The note when only another copy of Candela starts with Windows.
fn elsewhere_note(other: &str) -> Said {
    log!("Windows starts the Candela in {other}");
    say(&setup::ELSEWHERE).with("dir", other)
}

/// Step 5: starts the tray app in `dir`, as `how` says. Whether it started.
pub(super) fn start_app(dir: &Path, how: Restart, status: &dyn Fn(&Text), notes: &mut Vec<Said>) -> bool {
    // The files are in place: the service that starts now has its emergency service.
    procs::files_done();
    let args: &[&str] = match how {
        Restart::No => return false,
        Restart::Open => &[],
        Restart::InTray => &["--autostart", "--after-update"],
    };
    if shell::elevated_by_prompt() {
        // Opened, it would run with another account's rights; in the tray it isn't
        // asked for, so only the log says so.
        if how == Restart::Open {
            notes.push(say(&setup::NOT_OPENED));
        } else {
            log!("Setup runs with administrator rights: Candela isn't started again");
        }
        return false;
    }
    status(&steps::STARTING);
    match shell::start_with(&dir.join(entry::APP), args) {
        Ok(()) => true,
        Err(e) => {
            notes.push(e);
            false
        }
    }
}

/// After a failure once Candela was stopped: starts the Candela that `ran` from
/// `dir` again, in the tray, and says so after `why`.
fn started_again(dir: &Path, ran: bool, why: Said) -> Said {
    let mut notes = Vec::new();
    if start_app(dir, stopping::restart(false, ran, false, false), &|_| {}, &mut notes) {
        log!("started the Candela in {} again", dir.display());
        sentences(vec![why, say(&setup::OLD_RUNS_AGAIN)])
    } else {
        for note in notes {
            log!("{note}");
        }
        why
    }
}

fn log_done(notes: &[Said]) {
    log!(
        "done{}",
        if notes.is_empty() {
            String::new()
        } else {
            format!(": {}", Said::Several(notes.to_vec(), " | "))
        }
    );
}

/// Installs Candela for this account into `dir` (see the module notes). `status`
/// hears each step.
fn install(dir: &Path, start: bool, status: &dyn Fn(&Text)) -> Result<Done, Said> {
    check_dir(dir)?;
    package::list(embedded::PAYLOAD)?;
    let dir_text = dir.to_string_lossy().into_owned();
    log!("installing Candela {VERSION} into {dir_text}");
    let fresh = !dir.join(package::SERVICE).is_file();
    let ran = procs::candela_runs(dir);
    status(&steps::STOPPING);
    let mut notes = procs::stop_candela(dir, status)?;

    status(&steps::COPYING);
    let previous = reg::record(Scope::User, dir).unwrap_or_default();
    let installed = package::install(
        embedded::PAYLOAD,
        &[(entry::UNINSTALLER, embedded::UNINSTALLER)],
        dir,
    )
    .map_err(|e| started_again(dir, ran, e))?;
    log!("installed {} files", installed.len());
    record_files(dir, &installed);
    let record = Record {
        files: entry::merge_files(&previous.files, &installed),
    };
    let values = entry::values(
        &dir_text,
        VERSION,
        package::size_kib(dir, &record.files),
        &today(),
        &record,
    );
    if let Err(e) = reg::write_entry(Scope::User, &values) {
        log!("{e}");
        notes.push(say(&setup::ENTRY_FAILED).with("why", e));
    }

    let mut autostart = false;
    match folder::autostart(&detect::registrations(true), &dir_text) {
        folder::Autostart::SetUp => autostart = set_up_autostart(dir, status, &mut notes),
        folder::Autostart::Keep => log!("starting with Windows stays as it is"),
        folder::Autostart::Elsewhere(other) => notes.push(elsewhere_note(&other)),
    }
    if start {
        start_app(dir, Restart::Open, status, &mut notes);
    }
    log_done(&notes);
    Ok(Done {
        ran,
        heading: if fresh {
            setup::INSTALLED
        } else {
            setup::UPDATED
        },
        dir: dir.to_path_buf(),
        all_users: false,
        moved_from: None,
        autostart,
        notes,
    })
}

/// Installs Candela for all users into `dir` (Program Files' Candela folder), and
/// moves this account's own copy in `from` there (see the module notes). `owner`:
/// the window Windows' prompt belongs to.
fn install_all_users(
    dir: &Path,
    from: Option<&Path>,
    start: bool,
    owner: Option<HWND>,
    status: &dyn Fn(&Text),
) -> Result<Done, Said> {
    let own = std::env::current_exe().map_err(|e| say(&setup::OWN_FILE).with("why", e))?;
    let dir_text = dir.to_string_lossy().into_owned();
    let old_text = from.map(|d| d.to_string_lossy().into_owned());
    let fresh = !dir.join(package::SERVICE).is_file();
    // This account's login task goes with its copy. (One turned off in the Task
    // Scheduler starts nothing, and stays as it is; so does every task on an update.)
    let task = shell::login_tasks().into_iter().find(|t| t.enabled);
    let login_task = (fresh || from.is_some())
        && scope::recreate_login_task(
            task.as_ref().map(|t| t.program.as_deref()),
            old_text.as_deref(),
            &dir_text,
            shell::elevates_as_self(),
        );
    log!(
        "installing Candela {VERSION} for all users into {dir_text}{}{}",
        old_text
            .as_deref()
            .map(|o| format!(", moving the copy in {o}"))
            .unwrap_or_default(),
        if login_task {
            ", with this account's login task"
        } else {
            ""
        }
    );
    // Setup runs from where the user started it, and Windows looks next to a program
    // first for some of the DLLs it loads. Setup imports only DLLs that Windows always
    // takes from System32, and its part with administrator rights loads the others
    // from there too, but Windows' own code may still ask for one of its DLLs by name
    // before that: a file next to Setup with the name of a DLL in System32 is all that
    // could be loaded that way. Other DLLs (Candela's own WebView2Loader.dll, say) are
    // never looked for.
    let dlls = folder::named_like_system(
        &own.parent().map(folder::dlls).unwrap_or_default(),
        |name| shell::system_program(name).is_some_and(|p| p.is_file()),
    );
    if !dlls.is_empty() {
        log!("DLLs next to Setup named like Windows' own: {}", list(&dlls));
        return Err(say(&setup::DLLS_NEXT_TO_IT).with("files", list(&dlls)));
    }
    // Before Windows' prompt: neither copy is stopped while a device gets new firmware.
    if let Some(refusal) = procs::firmware_refusal(&[Some(dir), from].into_iter().flatten().collect::<Vec<_>>()) {
        return Err(refusal);
    }
    let ran = procs::candela_runs(dir);
    // The account's own copy is stopped only once the rest worked.
    let own_ran = from.is_some_and(procs::candela_runs);
    let waits = procs::writing_memory(dir);
    status(if waits { &steps::INSTALLING_ALL_WAITS } else { &steps::INSTALLING_ALL });
    let code = match shell::run_elevated(&own, &args::elevated_install(login_task), owner) {
        Ok(code) => code,
        Err(Elevated::Declined) => {
            let mut declined = vec![say(&setup::DECLINED)];
            declined.extend(from.map(|d| say(&setup::OWN_STAYS).with("dir", d)));
            return Err(sentences(declined));
        }
        Err(Elevated::Failed(e)) => return Err(say(&setup::NO_RIGHTS).with("why", e)),
    };
    log!("the part with administrator rights ended with exit code {code}");
    let log_path = all_users_log(dir);
    let problems = match outcome::decode(code) {
        Outcome::Done(problems) => problems,
        other => {
            let why = outcome::install_failure(other, &log_path).unwrap_or_else(|| "".into());
            // Only these come after the part with administrator rights stopped Candela.
            let stopped = matches!(other, Outcome::Failed(Failure::Files) | Outcome::Unexpected(_));
            return Err(if stopped { started_again(dir, ran, why) } else { why });
        }
    };
    // Before anything of this account's copy goes: Candela is really there.
    if !dir.join(package::SERVICE).is_file() {
        return Err(started_again(dir, ran, say(&setup::NOT_THERE).with("dir", dir).with("log", &log_path)));
    }
    let mut notes = outcome::install_notes(problems, dir, &log_path);

    let mut autostart = false;
    if let Some(old) = from {
        remove_user_copy(old, status, &mut notes);
        repoint_run_entries(old, dir, &mut notes);
        if !login_task && task.as_ref().is_some_and(|t| t.starts_from(old, true)) {
            notes.push(say(&setup::TASK_STILL_OLD));
        }
    } else {
        // A first installation sets up starting with Windows for this account; an
        // update leaves it as each account set it up.
        match folder::autostart(&detect::registrations(true), &dir_text) {
            folder::Autostart::SetUp if fresh => {
                autostart = set_up_autostart(dir, status, &mut notes);
            }
            folder::Autostart::Elsewhere(other) => notes.push(elsewhere_note(&other)),
            _ => log!("starting with Windows stays as it is"),
        }
    }
    if start {
        start_app(dir, Restart::Open, status, &mut notes);
    }
    log_done(&notes);
    Ok(Done {
        ran: ran || own_ran,
        heading: if fresh || from.is_some() {
            setup::INSTALLED_FOR_ALL
        } else {
            setup::UPDATED
        },
        dir: dir.to_path_buf(),
        all_users: true,
        moved_from: from.map(Path::to_path_buf),
        autostart,
        notes,
    })
}

/// Removes this account's own copy in `old` once Candela is installed for all
/// users: stops it, deletes Candela's files there (see `removal.rs`), its "Installed
/// apps" entry and its own Start-menu shortcuts, and the folder once it is empty.
/// The settings stay: they are the account's, and the copy for all users uses them.
fn remove_user_copy(old: &Path, status: &dyn Fn(&Text), notes: &mut Vec<Said>) {
    status(&steps::STOPPING_OWN);
    match procs::stop_candela(old, status) {
        Ok(running) => notes.extend(running),
        // The copy stays as it is, beside the one for all users.
        Err(refusal) => {
            notes.push(refusal);
            return;
        }
    }
    status(&steps::REMOVING_OWN);
    let record = reg::record(Scope::User, old);
    let listed = installed_files::read(old);
    log!(
        "removing the copy in {} (Setup's notes: {record:?}; the folder's list: {listed:?})",
        old.display()
    );
    // Setup may have been started from that folder: it can't delete itself.
    let setup = std::env::current_exe().ok();
    let keep = setup
        .as_deref()
        .filter(|exe| exe.parent().is_some_and(|d| folder::same(&d.to_string_lossy(), &old.to_string_lossy())))
        .and_then(Path::file_name)
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let names = removal::candela_names(&listed, record.as_ref());
    let left = delete_all(removal::removals(old, &names, &keep));
    if left.is_empty() {
        let _ = fs::remove_file(removal::list_file(old));
        // Only when nothing else is in it.
        let _ = fs::remove_dir(old);
    } else {
        log!("still in use: {}", list(&left));
        notes.push(say(&setup::OWN_IN_USE).with("dir", old).with("files", list(&left)));
    }
    if reg::entry_is_for(Scope::User, old)
        && let Err(e) = reg::delete_entry(Scope::User)
    {
        log!("{e}");
        notes.push(say(&uninstall::ENTRY_STAYS_WHY).with("why", e));
    }
    account::remove_shortcuts(old);
}

/// Points this account's Run entries that started the copy in `old` at the same
/// programs in `new`, with the same arguments. Their names stay, and with them
/// whether Startup apps switched them off: Candela starts for this account as it
/// did. (`candela install --user` would add a Run entry next to a login task.)
fn repoint_run_entries(old: &Path, new: &Path, notes: &mut Vec<Said>) {
    let (old, new) = (old.to_string_lossy(), new.to_string_lossy());
    for value in detect::RUN_VALUES {
        let Some(command) = reg::string(Scope::User, reg::RUN_KEY, value) else {
            continue;
        };
        let Some(moved) = folder::repoint(&command, &old, &new) else {
            continue;
        };
        match reg::set_string(Scope::User, reg::RUN_KEY, value, &moved) {
            Ok(()) => log!("the Run entry \"{value}\" now starts {moved}"),
            Err(e) => {
                log!("{e}");
                notes.push(say(&setup::RUN_ENTRY_STILL_OLD).with("name", value).with("why", e));
            }
        }
    }
}

/// Does `job` (see the module notes): for this account in `user_dir`, or for all
/// users in `all_users_dir`, moving the account's copy from `user_dir`.
pub(super) fn run_job(
    job: Job,
    user_dir: Option<&Path>,
    all_users_dir: Option<&Path>,
    start: bool,
    owner: Option<HWND>,
    status: &dyn Fn(&Text),
) -> Result<Done, Said> {
    match job {
        Job::User => install(
            user_dir.ok_or_else(|| say(&setup::NO_LOCALAPPDATA))?,
            start,
            status,
        ),
        Job::AllUsers { move_from_user } => install_all_users(
            all_users_dir.ok_or_else(|| say(&problems::NO_PROGRAM_FILES))?,
            user_dir.filter(|_| move_from_user),
            start,
            owner,
            status,
        ),
    }
}

/// The progress the worker shares with the window.
#[derive(Default)]
pub(super) struct Work {
    pub status: Option<Text>,
    pub result: Option<Result<Done, Said>>,
}

/// Where Setup's logs are, for the page that says why it failed; `all_users_dir`: for
/// an installation for all users, whose part with administrator rights has its own.
pub(super) fn logs(all_users_dir: Option<&Path>) -> Vec<PathBuf> {
    env_dir("LOCALAPPDATA")
        .map(|d| d.join("candela").join(log::FILE))
        .into_iter()
        .chain(all_users_dir.map(all_users_log).filter(|log| log.is_file()))
        .collect()
}

/// `Candela-Setup.exe [--silent] [--all-users | --dir FOLDER] [--no-start]`.
pub fn run(args: &Args) -> ExitCode {
    let fail = |text: Said| {
        log!("{text}");
        super::say!("{text}");
        if !args.silent {
            dialog::message(None, &text, Icon::Error);
        }
        ExitCode::FAILURE
    };
    if let Err(e) = package::list(embedded::PAYLOAD) {
        return fail(say(&setup::CANT_INSTALL).with("why", e));
    }
    let all_users_dir = shell::all_users_dir();
    // `--dir`: a copy for this account there, whatever else is installed.
    let found = if args.dir.is_none() {
        detect::existing()
    } else {
        Found::default()
    };
    let dir = match (&args.dir, &found.user) {
        // The rule of the window's Browse and its box: a folder with other files in
        // it gets a "Candela" folder for Candela's. The last line names the folder.
        (Some(d), _) => Some(folder::from_picked(
            &std::path::absolute(d).unwrap_or_else(|_| d.clone()),
        )),
        (None, Some(found)) => Some(found.dir.clone()),
        (None, None) => env_dir("LOCALAPPDATA")
            .map(|local| folder::from_picked(&folder::default_dir(&local))),
    };
    let mut jobs = if args.dir.is_some() {
        vec![Job::User]
    } else {
        scope::choices(
            found.user.is_some(),
            found.all_users.is_some(),
            args.all_users,
            all_users_dir.is_some(),
        )
    };
    if dir.is_none() {
        jobs.retain(|j| *j != Job::User);
    }
    if jobs.is_empty() {
        return fail(if args.all_users {
            say(&setup::CANT_INSTALL_ALL).with("why", problems::NO_PROGRAM_FILES)
        } else {
            say(&setup::CANT_INSTALL).with("why", setup::NO_LOCALAPPDATA)
        });
    }
    for found in [&found.user, &found.all_users].into_iter().flatten() {
        log!(
            "found Candela {} in {}{}",
            found.version.as_deref().unwrap_or("(version unknown)"),
            found.dir.display(),
            if found.scope == Scope::AllUsers {
                " (for all users)"
            } else {
                ""
            }
        );
    }
    if args.silent {
        return match run_job(
            jobs[0],
            dir.as_deref(),
            all_users_dir.as_deref(),
            !args.no_start,
            None,
            &|s| log!("{}", s[0]),
        ) {
            Ok(done) => {
                for note in &done.notes {
                    super::say!("{note}");
                }
                super::say!(
                    "Candela {VERSION} is installed{} in {}",
                    if done.all_users { " for all users" } else { "" },
                    done.dir.display()
                );
                ExitCode::SUCCESS
            }
            // Silent: English, on the console and in the log only.
            Err(e) => fail(format!("Candela could not be installed: {e}").into()),
        };
    }
    match super::window::run(jobs, found, dir, all_users_dir, !args.no_start) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => fail(say(&setup::NO_WINDOW).with("why", e)),
    }
}
