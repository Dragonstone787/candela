//! Uninstalling (`uninstall.exe` in the program folder, which "Installed apps" runs):
//!
//! 1. Stop Candela (see `procs.rs`).
//! 2. Remove what starts this copy for this account, its own Start-menu shortcuts,
//!    the name of its notifications and its id of this start of Windows (see
//!    `account.rs`): the "Run" entries and the login task. A login task made with
//!    administrator rights (`Candela (user)`, or the one of 0.1.14 and older when it
//!    is this account's) is removed by Windows' own
//!    `schtasks.exe` with them; Windows asks first.
//! 3. Remove Candela's game libraries (for Razer Chroma, Logitech and LightFX games)
//!    from Windows' system folders, if they were installed there (Settings → Games):
//!    Windows' own `cmd.exe`, with administrator rights, deletes the copies that
//!    carry Candela's marker text, once Windows' own `reg.exe` has put back what the
//!    registry named as Logitech's library before.
//!    Then take Candela's audio plugin off the microphones and outputs, if it was
//!    added to any (on the Audio page, a device's Effects window): the copy's own
//!    `candela.exe --micfx-host remove-all`, with administrator rights (the job
//!    that put it on them), which puts their effects back as they were.
//!    Before both, put back the programs' volumes Candela's audio mixes changed
//!    (their monitor levels, while its journal is there): the copy's own
//!    `candela.exe --restore-mixes`, as this account (the volumes are its own);
//!    a program that isn't running can't be reached, and a note names it.
//!    Then the keyboard layouts made with Candela go, if there are any: out of this
//!    account's list of keyboards with the copy's own `candela.exe --keyboard-layout
//!    switch-off`, as this account, then off the PC with `--keyboard-layout
//!    remove-all`, with administrator rights.
//! 4. Delete Candela's files from the program folder, and nothing else (see
//!    `removal.rs`).
//! 5. With "Also remove my settings": `%APPDATA%\candela` and `%LOCALAPPDATA%\candela`.
//! 6. Delete the "Installed apps" entry; once this program has ended, a hidden
//!    `cmd.exe` deletes it and then the folder if it is empty.
//!
//! Only the audio steps and the keyboard layouts' run `candela.exe`, so a damaged or
//! missing one leaves the plugin, the volumes and the layouts (with a note) and stops
//! nothing else. The game libraries, the plugin and the layouts stay when another copy
//! of Candela stays set up, which still uses them; the volumes go back either way (the
//! mixes stopped with Candela). If some files can't be deleted (still in use), the entry
//! and the uninstaller stay, so uninstalling can be tried again after a restart.
//!
//! For the copy for all users (in Program Files), steps 1 and 2 are this account's,
//! without the login task. Then the uninstaller starts itself with administrator
//! rights (one Windows prompt) for what reaches every account: their login tasks for
//! this copy, the shortcuts for all users, the game libraries, the audio plugin, the
//! keyboard layouts, the files, the entry under `HKLM` and itself (see `elevated.rs`).
//! Step 5 removes this account's settings only. Other accounts keep theirs, and their
//! Run entries, which this account can't reach, do nothing once Candela is gone.
//!
//! The window for all users runs from a copy of the uninstaller in a new folder in
//! `%TEMP%`, which the one in Program Files starts before it ends: a program's file
//! can't be deleted while it runs, and the part with administrator rights deletes
//! the one in Program Files once it has ended. (With `--silent` there is no window
//! to wait for: it works in place and ends right after that part.)
//!
//! Windows' "Installed apps" in Settings starts an uninstaller with administrator
//! rights (Windows asks first), and so does Control Panel for an entry under `HKLM`
//! ([`started_elevated`]):
//! - The uninstaller of the copy for all users then does the work for all users
//!   itself, in its own run: that one prompt was for it. Like `elevated.rs`, it opens
//!   nothing of the account's with those rights: it removes this account's Run
//!   entries for the copy, the name of its notifications and its id of this start of
//!   Windows (registry values), and every account's settings stay.
//! - The uninstaller of one account's copy, in a folder any program of the account
//!   can change, starts itself again without the rights, through Explorer (as the
//!   account that is signed in), and ends; that one does the work.

use super::dialog::{self, Dialog, Flow, Icon, Page, Reply};
use super::shell::{self, Elevated};
use super::{Com, Single, VERSION, account, all_users_log, delete_all, detect, elevated, env_dir, list, reg};
use crate::args::{self, Args, Internal};
use crate::installed_files;
use crate::log::{self, log};
use crate::outcome::{self, Outcome};
use crate::scope::Scope;
use crate::words::{Said, Text, paragraphs, problems, say, sentences, steps, uninstall as words};
use crate::{entry, folder, package, removal};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED};
use windows::Win32::UI::Controls::{TDCBF_CANCEL_BUTTON, TDCBF_CLOSE_BUTTON};
use windows::core::w;

/// The game libraries' message format, for the marker text their files carry.
#[allow(dead_code)]
#[path = "../../../../crates/candela-games/src/chroma/wire.rs"]
mod chroma_wire;
/// Where the service registers the library for Logitech games.
#[allow(dead_code)]
#[path = "../../../../crates/candela-daemon/src/chroma/logitech_registry.rs"]
mod logitech_registry;

use chroma_wire::Library;
use logitech_registry::win::LocalMachine;

const UNINSTALL: i32 = 100;

/// What uninstalling did.
struct Removed {
    /// Every program file is gone (the uninstaller deletes itself next).
    complete: bool,
    /// None of the program was removed: the part for all users did nothing.
    nothing: bool,
    notes: Vec<Said>,
    /// What is good to know, as plain text (not a warning).
    told: Vec<Said>,
}

/// Copies of Candela's game libraries in Windows' system folders: the files games
/// load as Razer's, Logitech's or Alienware's library that carry Candela's marker for
/// it (the makers' own never do).
pub fn game_library_copies() -> Vec<PathBuf> {
    let system = |name: &str| shell::system_program(name);
    let wow64 = |name: &str| shell::system_wow64_dir().map(|d| d.join(name));
    let places = [
        (Library::Razer, system("RzChromaSDK64.dll")),
        (Library::Razer, wow64("RzChromaSDK.dll")),
        (Library::Logitech, system(logitech_registry::LIBRARY)),
        (Library::Logitech, wow64(logitech_registry::LIBRARY)),
        (Library::LightFx, system("LightFX.dll")),
        (Library::LightFx, wow64("LightFX.dll")),
    ];
    places
        .into_iter()
        .filter_map(|(library, path)| Some((library.marker(), path?)))
        .filter(|(marker, p)| {
            fs::read(p).is_ok_and(|bytes| bytes.windows(marker.len()).any(|w| w == *marker))
        })
        .map(|(_, path)| path)
        .collect()
}

/// The copies' paths, for the notes.
fn game_libraries_left() -> Vec<String> {
    game_library_copies().iter().map(|p| p.display().to_string()).collect()
}

/// Takes Candela's library for Logitech games out of the registry and puts back what
/// was there before, as the service does; needs administrator rights. Nothing to do
/// when it isn't there.
pub fn unregister_logitech_library() -> Result<(), String> {
    let mut registry = LocalMachine;
    for op in logitech_registry::removal(&registry)? {
        log!("HKLM: {}", op.reg_exe());
        op.apply(&mut registry)?;
    }
    Ok(())
}

/// Deletes Candela's game libraries from the system folders and the registry, which
/// needs administrator rights: Windows' own `cmd.exe` and `reg.exe` get them (Windows
/// asks once), never a program from Candela's folder. The paths come from Windows,
/// not from the user.
fn remove_game_libraries(owner: Option<HWND>, notes: &mut Vec<Said>, status: &dyn Fn(&Text)) {
    let copies = game_libraries_left();
    let registry: Vec<String> = match logitech_registry::removal(&LocalMachine) {
        Ok(ops) => ops.iter().map(logitech_registry::Op::reg_exe).collect(),
        Err(e) => {
            log!("reading the registry entry of the library for Logitech games: {e}");
            Vec::new()
        }
    };
    if copies.is_empty() && registry.is_empty() {
        return;
    }
    status(&steps::REMOVING_LIBRARIES);
    let (Some(cmd), Some(reg)) = (shell::system_program("cmd.exe"), shell::system_program("reg.exe"))
    else {
        return;
    };
    let args = removal::libraries_command(&reg.display().to_string(), &registry, &copies);
    log!("removing the game libraries: {args}");
    match shell::run_elevated(&cmd, &args, owner) {
        Ok(_) => {}
        Err(Elevated::Declined) => {}
        Err(Elevated::Failed(e)) => log!("removing the game libraries: {e}"),
    }
    let left = game_libraries_left();
    if !left.is_empty() {
        notes.push(removal::libraries_stay(&left));
    }
    if logitech_registry::View::ALL
        .into_iter()
        .any(|v| matches!(logitech_registry::entry(&LocalMachine, v), logitech_registry::Entry::Ours(_)))
    {
        notes.push(removal::libraries_stay(&[]));
    }
}

/// Takes Candela's audio plugin off every microphone and output it was added to, which needs
/// administrator rights: `candela.exe --micfx-host remove-all` from the copy in
/// `dir` (Windows asks), the job that put it on them, before its files go. Nothing
/// to do while the plugin isn't set up on this PC.
fn remove_audio_plugin(
    dir: &Path,
    owner: Option<HWND>,
    notes: &mut Vec<Said>,
    status: &dyn Fn(&Text),
) {
    if !audio_plugin_set_up() {
        return;
    }
    status(&steps::REMOVING_PLUGIN);
    let candela = dir.join(package::SERVICE);
    let args = removal::AUDIO_PLUGIN_REMOVAL.join(" ");
    log!("removing the audio plugin: {} {args}", candela.display());
    match shell::run_elevated(&candela, &args, owner) {
        Ok(code) => log!("removing the audio plugin: exit code {code}"),
        Err(Elevated::Declined) => log!("removing the audio plugin: declined"),
        Err(Elevated::Failed(e)) => log!("removing the audio plugin: {e}"),
    }
    if audio_plugin_set_up() {
        notes.push(words::PLUGIN_STAYS.into());
    }
}

/// Whether keyboard layouts made with Candela are on this PC.
fn has_keyboard_layouts() -> bool {
    reg::key_exists(Scope::AllUsers, removal::KEYBOARD_LAYOUTS_KEY)
}

/// Takes the keyboard layouts made with Candela out of this account's list of
/// keyboards, and puts back what they stood in for (which the account's settings
/// know): `candela.exe --keyboard-layout switch-off` from the copy in `dir`, once
/// Candela has stopped. Then nothing has them loaded when [`remove_keyboard_layouts`]
/// deletes them.
fn switch_keyboard_layouts_off(dir: &Path, status: &dyn Fn(&Text)) {
    if !has_keyboard_layouts() {
        return;
    }
    status(&steps::LAYOUTS_OFF);
    let candela = dir.join(package::SERVICE);
    match shell::run_hidden(&candela, &removal::KEYBOARD_LAYOUTS_OFF, Duration::from_secs(60)) {
        Ok((code, out)) => log!("candela --keyboard-layout switch-off ({code}): {out}"),
        Err(e) => log!("switching the keyboard layouts off: {e}"),
    }
}

/// Takes the keyboard layouts made with Candela off the PC, which needs administrator
/// rights: `candela.exe --keyboard-layout remove-all` from the copy in `dir` (Windows
/// asks), before its files go.
fn remove_keyboard_layouts(
    dir: &Path,
    owner: Option<HWND>,
    notes: &mut Vec<Said>,
    status: &dyn Fn(&Text),
) {
    if !has_keyboard_layouts() {
        return;
    }
    status(&steps::REMOVING_LAYOUTS);
    let candela = dir.join(package::SERVICE);
    match shell::run_elevated(&candela, &removal::KEYBOARD_LAYOUTS_REMOVAL.join(" "), owner) {
        Ok(code) => log!("removing the keyboard layouts: exit code {code}"),
        Err(Elevated::Declined) => log!("removing the keyboard layouts: declined"),
        Err(Elevated::Failed(e)) => log!("removing the keyboard layouts: {e}"),
    }
    if has_keyboard_layouts() {
        notes.push(words::LAYOUTS_STAY.into());
    }
}

/// Puts back the programs' Windows volumes Candela's audio mixes changed, as the
/// journal next to this account's settings holds them: the copy's own
/// `candela.exe --restore-mixes` in `dir`, as this account (the volumes are its
/// own), once Candela has stopped and before its files and settings go. Nothing
/// to do without the journal. A program that isn't running can't be reached: a
/// note names it.
fn restore_mix_volumes(dir: &Path, notes: &mut Vec<Said>, status: &dyn Fn(&Text)) {
    let Some(journal) =
        env_dir("APPDATA").map(|d| d.join("candela").join(removal::MIXES_JOURNAL))
    else {
        return;
    };
    if !journal.exists() {
        return;
    }
    status(&steps::RESTORING_VOLUMES);
    let candela = dir.join(package::SERVICE);
    match shell::run_hidden(&candela, &removal::MIXES_RESTORE, Duration::from_secs(60)) {
        Ok((code, out)) => {
            log!("candela --restore-mixes ({code}): {out}");
            let left = removal::mixes_not_restored(&out);
            if code != 0 {
                notes.push(words::VOLUMES_STAY.into());
            } else if !left.is_empty() {
                notes.push(removal::mixes_note(&left));
            }
        }
        Err(e) => {
            log!("putting back the volumes of the audio mixes: {e}");
            notes.push(words::VOLUMES_STAY.into());
        }
    }
}

/// Turns back on what "Stop and keep off" turned off in other programs' start with
/// Windows, as this account's settings record it: the copy's own `candela.exe
/// --restore-startups` in `dir`, as this account, and once more with administrator
/// rights (Windows asks) when a service or task needs them, given the settings'
/// file. Then a last run as the account says what stays off, named on the last page.
/// A failure never stops the uninstall. Before the files and the settings go.
fn restore_startups(dir: &Path, owner: Option<HWND>, notes: &mut Vec<Said>, status: &dyn Fn(&Text)) {
    let Some(config) = env_dir("APPDATA").map(|d| d.join("candela").join("config.json")) else {
        return;
    };
    // Nothing recorded: nothing to do, and no question from Windows.
    if !fs::read_to_string(&config).is_ok_and(|text| text.contains("\"vendor_autostart\"")) {
        return;
    }
    status(&steps::RESTORING_STARTUPS);
    let candela = dir.join(package::SERVICE);
    let run = || match shell::run_hidden(&candela, &[removal::STARTUPS_RESTORE], Duration::from_secs(120)) {
        Ok((code, out)) => {
            log!("candela {} ({code}): {out}", removal::STARTUPS_RESTORE);
            (code, out)
        }
        Err(e) => {
            log!("turning other programs' start with Windows back on: {e}");
            (1, String::new())
        }
    };
    let (mut code, mut out) = run();
    if code == removal::STARTUPS_NEED_RIGHTS {
        let args = format!("{} --config \"{}\"", removal::STARTUPS_RESTORE, config.display());
        match shell::run_elevated(&candela, &args, owner) {
            Ok(code) => log!("with administrator rights: exit code {code}"),
            Err(Elevated::Declined) => log!("with administrator rights: declined"),
            Err(Elevated::Failed(e)) => log!("with administrator rights: {e}"),
        }
        (code, out) = run();
    }
    notes.extend(removal::startups_note(code, &removal::startups_not_restored(&out)));
}

/// Whether Candela's audio plugin is set up on this PC (one of its keys under
/// `HKLM` is there).
fn audio_plugin_set_up() -> bool {
    removal::audio_plugin_set_up(|key| reg::key_exists(Scope::AllUsers, key))
}

/// The folder of another copy of Candela that this account starts, and nothing of
/// the copy in `dir`. What starts it stays, and so do the game libraries and the
/// audio plugin it uses.
/// `shortcut`: also look at the account's Start-menu shortcut (not with
/// administrator rights, which open nothing of the account's).
fn another_copy(dir: &Path, shortcut: bool) -> Option<String> {
    match folder::autostart(&detect::registrations(shortcut), &dir.to_string_lossy()) {
        folder::Autostart::Elsewhere(other) => {
            log!("starting with Windows belongs to the Candela in {other}; left as it is");
            Some(other)
        }
        folder::Autostart::SetUp | folder::Autostart::Keep => None,
    }
}

/// This account's part, for either copy: stop Candela, and remove what starts the
/// copy in `dir` for this account (its Run entries; the login task is up to the
/// caller), its own shortcuts to it and, when no other copy stays set up, the name
/// of Candela's notifications and its id of this start (see `account.rs`). Returns the notes, and the folder
/// of another copy this account starts instead ([`another_copy`]); or, with nothing
/// done, why Candela may not be stopped now.
fn this_account(dir: &Path, status: &dyn Fn(&Text)) -> Result<(Vec<Said>, Option<String>), Said> {
    status(&steps::STOPPING);
    let mut notes = super::procs::stop_candela_to_remove(dir, status)?;
    let elsewhere = another_copy(dir, true);
    status(&steps::REMOVING_START);
    notes.extend(account::remove_run_entries(dir));
    account::remove_shortcuts(dir);
    if elsewhere.is_none() {
        account::remove_notification_name();
        account::remove_boot_id(Scope::User);
    }
    Ok((notes, elsewhere))
}

/// What is said when nothing was removed because a device gets new firmware.
fn left_alone(refusal: Said) -> Removed {
    Removed {
        complete: false,
        nothing: true,
        notes: vec![refusal],
        told: Vec::new(),
    }
}

/// Deletes this account's settings and logs. The log is in one of these folders, so
/// it closes first.
fn delete_settings(notes: &mut Vec<Said>, status: &dyn Fn(&Text)) {
    status(&steps::DELETING_SETTINGS);
    log!("deleting the settings and logs");
    log::close();
    let folders: Vec<PathBuf> = [env_dir("APPDATA"), env_dir("LOCALAPPDATA")]
        .into_iter()
        .flatten()
        .map(|d| d.join("candela"))
        .filter(|d| d.exists())
        .collect();
    let stay = delete_all(folders);
    if !stay.is_empty() {
        let stay: Vec<String> = stay.iter().map(|p| p.display().to_string()).collect();
        notes.push(say(&words::SETTINGS_LEFT).with("files", stay.join(", ")));
    }
}

/// Uninstalls this account's copy of Candela in `dir` (see the module notes).
/// `owner`: the window a permission prompt belongs to.
fn uninstall(
    dir: &Path,
    keep: &str,
    remove_settings: bool,
    owner: Option<HWND>,
    status: &dyn Fn(&Text),
) -> Removed {
    let dir_text = dir.to_string_lossy().into_owned();
    let record = reg::record(Scope::User, dir);
    let listed = installed_files::read(dir);
    log!(
        "uninstalling Candela from {dir_text} (Setup's notes: {record:?}; the folder's list: \
         {listed:?})"
    );
    let (mut notes, elsewhere) = match this_account(dir, status) {
        Ok(done) => done,
        Err(refusal) => return left_alone(refusal),
    };
    // A task this account can't read counts as this copy's unless the account
    // starts another copy, whose it would rather be.
    account::remove_login_tasks(dir, elsewhere.is_none(), owner, &mut notes, status);
    restore_mix_volumes(dir, &mut notes, status);
    restore_startups(dir, owner, &mut notes, status);

    // Only when no other copy of Candela stays set up (it would still use them).
    if elsewhere.is_none() {
        remove_game_libraries(owner, &mut notes, status);
        remove_audio_plugin(dir, owner, &mut notes, status);
        switch_keyboard_layouts_off(dir, status);
        remove_keyboard_layouts(dir, owner, &mut notes, status);
    }

    status(&steps::DELETING_FILES);
    let names = removal::candela_names(&listed, record.as_ref());
    let left = delete_all(removal::removals(dir, &names, keep));
    let complete = left.is_empty();
    if complete {
        let _ = fs::remove_file(removal::list_file(dir));
        if reg::entry_is_for(Scope::User, dir)
            && let Err(e) = reg::delete_entry(Scope::User)
        {
            log!("{e}");
            notes.push(say(&words::ENTRY_STAYS_WHY).with("why", e));
        }
        let others = removal::others(dir, keep);
        if !others.is_empty() {
            log!("files that aren't Candela's stay: {}", list(&others));
            notes.push(say(&words::OTHER_FILES).with("dir", dir).with("files", list(&others)));
        }
    } else {
        log!("still in use: {}", list(&left));
        notes.push(say(&words::IN_USE).with("dir", dir).with("files", list(&left)));
    }

    if remove_settings {
        delete_settings(&mut notes, status);
    }
    Removed {
        complete,
        nothing: false,
        notes,
        told: Vec::new(),
    }
}

/// Uninstalls the copy for all users in `dir`: this account's part, then the part
/// with administrator rights (see the module notes).
fn uninstall_all_users(
    dir: &Path,
    remove_settings: bool,
    owner: Option<HWND>,
    status: &dyn Fn(&Text),
) -> Removed {
    log!("uninstalling Candela for all users from {}", dir.display());
    let (mut notes, elsewhere) = match this_account(dir, status) {
        Ok(done) => done,
        Err(refusal) => return left_alone(refusal),
    };
    restore_mix_volumes(dir, &mut notes, status);
    restore_startups(dir, owner, &mut notes, status);
    if elsewhere.is_none() {
        switch_keyboard_layouts_off(dir, status);
    }
    status(&steps::REMOVING_ALL);
    // The uninstaller in the folder only administrators can change.
    let uninstaller = dir.join(entry::UNINSTALLER);
    let (complete, nothing, more) = match shell::run_elevated(
        &uninstaller,
        &args::elevated_uninstall(elsewhere.is_some()),
        owner,
    ) {
        Ok(code) => {
            log!("the part with administrator rights ended with exit code {code}");
            let stays = game_libraries_left();
            outcome::uninstall_report(outcome::decode(code), dir, &all_users_log(dir), &stays)
        }
        Err(Elevated::Declined) => (
            false,
            true,
            vec![words::DECLINED.into()],
        ),
        Err(Elevated::Failed(e)) => (
            false,
            true,
            vec![say(&words::NO_RIGHTS).with("why", e)],
        ),
    };
    for note in &more {
        log!("{note}");
    }
    notes.extend(more);
    if !nothing && elsewhere.is_none() && audio_plugin_set_up() {
        notes.push(words::PLUGIN_STAYS.into());
    }
    if !nothing && elsewhere.is_none() && has_keyboard_layouts() {
        notes.push(words::LAYOUTS_STAY.into());
    }
    // Done, as far as the exit code says: the files are really gone.
    let complete = if complete && dir.join(package::SERVICE).is_file() {
        notes.push(say(&words::STILL_THERE).with("dir", dir));
        false
    } else {
        complete
    };
    // Candela that stays installed keeps the settings it uses.
    if remove_settings && nothing {
        notes.push(words::STAYS_SO_SETTINGS_STAY.into());
    } else if remove_settings {
        delete_settings(&mut notes, status);
    }
    Removed {
        complete,
        nothing,
        notes,
        told: Vec::new(),
    }
}

/// Uninstalls the copy for all users in `dir` with the administrator rights this
/// run was started with (see the module notes): this account's Run entries for it,
/// the work for all users right here (see `elevated.rs`), all but the running
/// uninstaller `keep`, which goes once this program has ended, and what else
/// Candela keeps in this account's registry.
fn uninstall_all_users_here(dir: &Path, keep: &str, status: &dyn Fn(&Text)) -> Removed {
    log!("uninstalling Candela for all users from {}", dir.display());
    if let Some(refusal) = super::procs::firmware_refusal(&[dir]) {
        return left_alone(refusal);
    }
    // The volumes the mixes changed are the account's: only whether its journal is there.
    let journal = env_dir("APPDATA").map(|d| d.join("candela").join(removal::MIXES_JOURNAL));
    let told: Vec<Said> = removal::mixes_may_stay(journal.as_deref()).into_iter().collect();
    // Registry values only: nothing of the account's is opened with these rights.
    let mut notes = account::remove_run_entries(dir);
    let keep_chroma = another_copy(dir, false).is_some();
    if !keep_chroma {
        // Started with administrator rights, this job opens none of the account's
        // files either: it goes by Windows' list alone.
        switch_keyboard_layouts_off(dir, status);
    }
    let outcome = match elevated::uninstall_here(dir, keep, keep_chroma, status) {
        Ok(problems) => Outcome::Done(problems),
        Err(failure) => Outcome::Failed(failure),
    };
    if !keep_chroma {
        // Candela has stopped; registry values again.
        account::remove_notification_name();
        account::remove_boot_id(Scope::User);
    }
    let stays = game_libraries_left();
    let (complete, nothing, more) =
        outcome::uninstall_report(outcome, dir, &all_users_log(dir), &stays);
    for note in &more {
        log!("{note}");
    }
    notes.extend(more);
    if !keep_chroma && audio_plugin_set_up() {
        notes.push(words::PLUGIN_STAYS.into());
    }
    if !keep_chroma && has_keyboard_layouts() {
        notes.push(words::LAYOUTS_STAY.into());
    }
    Removed {
        complete,
        nothing,
        notes,
        told,
    }
}

/// The progress the worker shares with the dialog.
#[derive(Default)]
struct Work {
    status: Option<Text>,
    result: Option<Removed>,
}

struct UninstallFlow {
    dir: PathBuf,
    keep: String,
    scope: Scope,
    /// This run has administrator rights already, for the copy for all users: it
    /// does the work itself, and leaves the account's files (its settings) alone.
    elevated: bool,
    remove_settings: bool,
    work: Option<Arc<Mutex<Work>>>,
    shown: Option<Text>,
    complete: bool,
}

impl UninstallFlow {
    fn first_page(&self) -> Page {
        let removes = |what: &Text| say(what).with("dir", &self.dir);
        let text = match (self.scope, self.elevated) {
            (Scope::User, _) => removes(&words::FOR_ME),
            (Scope::AllUsers, false) => removes(&words::FOR_ALL),
            (Scope::AllUsers, true) => {
                sentences(vec![removes(&words::FOR_ALL_HERE), words::SETTINGS_STAY.into()])
            }
        };
        let mut p = Page::new(words::QUESTION, text);
        if !self.elevated {
            p.checkbox = Some(words::REMOVE_SETTINGS);
        }
        p.buttons = vec![(UNINSTALL, words::UNINSTALL)];
        if self.scope == Scope::AllUsers && !self.elevated {
            p.shield = vec![UNINSTALL];
        }
        p.common = TDCBF_CANCEL_BUTTON;
        p.default_button = UNINSTALL;
        p
    }

    fn done_page(&self, removed: &Removed) -> Page {
        let (heading, text) = if removed.complete {
            (words::GONE, words::GONE_TEXT)
        } else if removed.nothing {
            (words::STILL_INSTALLED, words::STILL_INSTALLED_TEXT)
        } else {
            (words::PARTLY_GONE, words::PARTLY_GONE_TEXT)
        };
        let mut what: Vec<Said> = vec![text.into()];
        if removed.complete && !self.remove_settings && !self.elevated {
            what.push(words::SETTINGS_KEPT.into());
        }
        let mut parts = vec![sentences(what)];
        if removed.complete && self.scope == Scope::AllUsers {
            parts.push(words::OTHER_ACCOUNTS.into());
        }
        parts.extend(removed.notes.iter().cloned());
        parts.extend(removed.told.iter().cloned());
        let mut p = Page::new(heading, paragraphs(parts));
        if !removed.notes.is_empty() {
            p.icon = Icon::Warning;
        }
        p.common = TDCBF_CLOSE_BUTTON;
        p
    }

    fn begin(&mut self, owner: HWND) {
        let work = Arc::new(Mutex::new(Work::default()));
        self.work = Some(Arc::clone(&work));
        let (dir, keep, scope, elevated, remove_settings) = (
            self.dir.clone(),
            self.keep.clone(),
            self.scope,
            self.elevated,
            self.remove_settings,
        );
        let owner = owner.0 as isize;
        std::thread::spawn(move || {
            let _com = Com::init(COINIT_MULTITHREADED);
            let set = |step: &Text| work.lock().unwrap_or_else(|e| e.into_inner()).status = Some(*step);
            let owner = Some(HWND(owner as *mut _));
            let removed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match scope {
                Scope::User => uninstall(&dir, &keep, remove_settings, owner, &set),
                Scope::AllUsers if elevated => uninstall_all_users_here(&dir, &keep, &set),
                Scope::AllUsers => uninstall_all_users(&dir, remove_settings, owner, &set),
            }))
            .unwrap_or_else(|_| Removed {
                complete: false,
                nothing: false,
                notes: vec![words::STOPPED.into()],
                told: Vec::new(),
            });
            work.lock().unwrap_or_else(|e| e.into_inner()).result = Some(removed);
        });
    }
}

impl Flow for UninstallFlow {
    fn clicked(&mut self, dialog: &Dialog<'_>, id: i32) -> Reply {
        if id != UNINSTALL {
            return Reply::Close;
        }
        // Nothing while a device gets new firmware: the first page again, to try again.
        if let Some(refusal) = super::procs::firmware_refusal(&[&self.dir]) {
            let mut page = self.first_page();
            page.content = paragraphs(vec![refusal, page.content]);
            page.icon = Icon::Warning;
            self.remove_settings = false;
            return Reply::Go(Box::new(page));
        }
        let mut page = Page::new(words::UNINSTALLING, steps::GETTING_READY);
        page.busy = true;
        page.common = TDCBF_CANCEL_BUTTON;
        self.begin(dialog.hwnd());
        Reply::Go(Box::new(page))
    }

    fn tick(&mut self, dialog: &Dialog<'_>) -> Option<Reply> {
        let shared = Arc::clone(self.work.as_ref()?);
        let mut work = shared.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(removed) = work.result.take() {
            // Done: a late tick must not write over the result page.
            self.work = None;
            self.complete = removed.complete;
            return Some(Reply::Go(Box::new(self.done_page(&removed))));
        }
        if let Some(step) = work.status
            && work.status != self.shown
        {
            self.shown = work.status;
            dialog.set_content(&step.into());
        }
        None
    }

    fn checkbox(&mut self, checked: bool) {
        self.remove_settings = checked;
    }
}

/// Uninstalling the copy for all users with a window: starts this program's copy
/// in a new folder in `%TEMP%`, which does the work for the folder this one is in
/// (see the module notes). Returns this program's exit code once the copy runs;
/// `None` when this one does the work itself (another copy, `--silent`, or the copy
/// could not be made).
pub fn hand_off(args: &Args) -> Option<ExitCode> {
    if args.silent || args.help || args.internal.is_some() {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    if detect::scope_of(dir) != Scope::AllUsers {
        return None;
    }
    let copy_dir = std::env::temp_dir().join(format!("candela-uninstall-{}", std::process::id()));
    let started = (|| -> std::io::Result<()> {
        let _ = fs::remove_dir_all(&copy_dir);
        fs::create_dir_all(&copy_dir)?;
        let copy = copy_dir.join(entry::UNINSTALLER);
        fs::copy(&exe, &copy)?;
        Command::new(&copy)
            .args(args::all_users_copy(dir))
            .current_dir(&copy_dir)
            .spawn()
            .map(drop)
    })();
    match started {
        Ok(()) => {
            log!("uninstalling for all users from a copy in {}", copy_dir.display());
            Some(ExitCode::SUCCESS)
        }
        Err(e) => {
            log!("no copy in {}: {e}; uninstalling from here", copy_dir.display());
            let _ = fs::remove_dir_all(&copy_dir);
            None
        }
    }
}

/// `uninstall.exe [--silent] [--remove-settings]`, or its copy for all users
/// (`--all-users-copy FOLDER`).
pub fn run(args: &Args) -> ExitCode {
    let Ok(exe) = std::env::current_exe() else {
        return ExitCode::FAILURE;
    };
    let copy_of = match &args.internal {
        Some(Internal::Copy(dir)) => Some(dir.clone()),
        _ => None,
    };
    let Some(dir) = copy_of
        .clone()
        .or_else(|| exe.parent().map(Path::to_path_buf))
    else {
        return ExitCode::FAILURE;
    };
    // The copy goes once it has ended, whatever happened.
    let remove_copy = || {
        if copy_of.is_some()
            && let Some(copy_dir) = exe.parent()
        {
            log::close();
            let _ = shell::delete_after_exit(&exe, copy_dir);
        }
    };
    let scope = detect::scope_of(&dir);
    // Only ever a folder that holds Candela, or the one Setup installed it in (and
    // for the copy, only the one for all users).
    if (copy_of.is_some() && scope != Scope::AllUsers)
        || (!dir.join(package::SERVICE).is_file() && !reg::entry_is_for(scope, &dir))
    {
        let text = say(&words::NOT_IN).with("dir", &dir);
        log!("{text}");
        super::say!("{text}");
        if !args.silent {
            dialog::message(None, &text, Icon::Warning);
        }
        remove_copy();
        return ExitCode::FAILURE;
    }
    // The running uninstaller, which the files to delete leave out (the copy runs
    // from elsewhere, and for all users the part with administrator rights deletes
    // the one in the folder).
    let keep = match copy_of {
        Some(_) => String::new(),
        None => exe
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
    };
    let complete = if args.silent {
        let removed = match scope {
            Scope::User => uninstall(&dir, &keep, args.remove_settings, None, &|s| log!("{}", s[0])),
            Scope::AllUsers => {
                uninstall_all_users(&dir, args.remove_settings, None, &|s| log!("{}", s[0]))
            }
        };
        for note in removed.notes.iter().chain(&removed.told) {
            super::say!("{note}");
        }
        removed.complete
    } else {
        let mut flow = UninstallFlow {
            dir: dir.clone(),
            keep,
            scope,
            elevated: false,
            remove_settings: false,
            work: None,
            shown: None,
            complete: false,
        };
        let first = flow.first_page();
        if let Err(e) = dialog::run(&words::TITLE.into(), &first, &mut flow) {
            dialog::message(
                None,
                &say(&words::NO_WINDOW).with("why", e),
                Icon::Error,
            );
            remove_copy();
            return ExitCode::FAILURE;
        }
        flow.complete
    };
    if scope == Scope::AllUsers {
        // The part with administrator rights deleted the uninstaller in the folder.
        remove_copy();
        return if complete {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    if !complete {
        return ExitCode::FAILURE;
    }
    log!("uninstalled; deleting {} once it has ended", exe.display());
    log::close();
    match shell::delete_after_exit(&exe, &dir) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            super::say!("{e}");
            ExitCode::SUCCESS
        }
    }
}

/// The uninstaller started with administrator rights through Windows' prompt, as
/// Windows' "Installed apps" starts it (see the module notes). Returns this run's
/// exit code; `None` when it should be refused as Setup refuses such a start (an
/// internal run or `--help`, which never get here, or `--silent` for one account's
/// copy, or Explorer couldn't start it again without the rights).
pub fn started_elevated(args: &Args) -> Option<ExitCode> {
    if args.help || args.internal.is_some() {
        return None;
    }
    // With administrator rights: DLLs from System32 only, working in System32, as
    // the parts that ask for the rights themselves (see `elevated.rs`).
    shell::harden();
    let exe = std::env::current_exe().ok()?;
    if let Some(dir) = elevated::all_users_folder(&exe) {
        // The work for all users, with the rights it needs; logged where the part
        // with administrator rights logs, never in the account's profile.
        log::init(&all_users_log(&dir));
        log!(
            "Uninstaller {VERSION}, started with administrator rights{}: uninstalling for all \
             users here",
            if args.silent { " (silent)" } else { "" }
        );
        let _com = Com::init(COINIT_APARTMENTTHREADED);
        let Some(_lock) = Single::acquire(w!("Global\\Candela.Setup.AllUsers")) else {
            let text = say(&problems::BUSY);
            log!("{text}");
            super::say!("{text}");
            if !args.silent {
                dialog::message(None, &text, Icon::Warning);
            }
            return Some(ExitCode::FAILURE);
        };
        return Some(run_here(args, &exe, &dir));
    }
    // One account's copy, in a folder any of its programs can change: started again
    // without the rights, as the account that is signed in.
    if args.silent {
        return None;
    }
    match shell::start_unelevated(&exe, "") {
        Ok(()) => Some(ExitCode::SUCCESS),
        Err(_) => None,
    }
}

/// [`started_elevated`] for the uninstaller of the copy for all users in `dir`: the
/// window (or `--silent`), the work right here, then the uninstaller `exe` deletes
/// itself once this program has ended (and the folder if it is empty).
fn run_here(args: &Args, exe: &Path, dir: &Path) -> ExitCode {
    let keep = exe
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let complete = if args.silent {
        let mut removed = uninstall_all_users_here(dir, &keep, &|s| log!("{}", s[0]));
        if args.remove_settings {
            removed.notes.push(words::SETTINGS_STAY.into());
        }
        for note in removed.notes.iter().chain(&removed.told) {
            super::say!("{note}");
        }
        removed.complete
    } else {
        let mut flow = UninstallFlow {
            dir: dir.to_path_buf(),
            keep,
            scope: Scope::AllUsers,
            elevated: true,
            remove_settings: false,
            work: None,
            shown: None,
            complete: false,
        };
        let first = flow.first_page();
        if let Err(e) = dialog::run(&words::TITLE.into(), &first, &mut flow) {
            log!("the window could not be shown: {e}");
            return ExitCode::FAILURE;
        }
        flow.complete
    };
    if !complete {
        log::close();
        return ExitCode::FAILURE;
    }
    elevated::finish(exe, dir);
    ExitCode::SUCCESS
}
