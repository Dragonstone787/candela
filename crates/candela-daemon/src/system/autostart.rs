//! Starting with Windows, as Settings → General shows and changes it: the service
//! as this account's login task (with administrator rights, which RAM lighting
//! and the CPU temperature need) or as the Run entry "Candela" (without them),
//! and the tray app as the Run entry "Candela App". The same parts `candela
//! install`, the tray app's "Start with Windows" and Setup use (see `desktop.rs`).
//! Each Windows account has a login task of its own, named after it (see
//! `login_task.rs`), so the accounts of a PC with Candela installed for all users
//! each keep their own choice.
//!
//! [`plan`] decides the steps and is tested everywhere; the Windows parts read and
//! run them. Steps that need administrator rights come first, so a declined
//! Windows prompt leaves everything as it was. A task or entry counts as starting
//! this copy only when that could be checked: one that can't be read is set up
//! again when its mode is chosen.

// The model is used by the Windows parts and tested everywhere.
#![cfg_attr(not(windows), allow(dead_code))]

use serde::{Deserialize, Serialize};

/// How the service starts at login.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceMode {
    #[default]
    Off,
    /// The Run entry "Candela": as the user, without administrator rights.
    User,
    /// This account's login task: with the user's administrator rights.
    Admin,
}

/// A login task or Run entry that exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    /// The task is enabled, or Startup apps leaves the entry on.
    pub on: bool,
    /// It starts this copy of Candela: `Some(false)` one in another folder, `None`
    /// when that can't be told (a task this account may not read, a command
    /// without a program, or this copy's own folder unknown).
    pub here: Option<bool>,
}

impl Part {
    /// On, and known to start this copy.
    fn ok(part: Option<Part>) -> bool {
        part.is_some_and(|p| p.on && p.here == Some(true))
    }
}

/// What starts Candela now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Current {
    /// This account's login task.
    pub task: Option<Part>,
    /// The login task's name: the one that exists, else the one Candela would
    /// create for this account.
    pub task_name: String,
    /// The login task exists, but what it starts couldn't be read.
    pub task_unreadable: bool,
    /// The service's Run entry "Candela".
    pub service_entry: Option<Part>,
    /// The tray app's Run entry "Candela App".
    pub app_entry: Option<Part>,
    /// `candela-app.exe` is next to `candela.exe`.
    pub app_installed: bool,
    /// A Windows prompt for administrator rights elevates this same account.
    pub can_elevate: bool,
    /// Why the login task can't start this copy with administrator rights: the
    /// account can change its folder without them (see `elevation.rs`).
    pub admin_refusal: Option<String>,
    /// The folder a task or entry starts Candela from, when it isn't this copy's.
    pub elsewhere: Option<String>,
}

/// Starting with Windows as the System page shows it.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct AutostartView {
    /// Whether it can be changed here (Windows).
    pub supported: bool,
    pub service: ServiceMode,
    /// The name of this account's login task (Windows).
    pub task_name: Option<String>,
    /// The login task exists but is turned off in the Task Scheduler.
    pub task_disabled: bool,
    /// The login task exists, but Candela couldn't read what it starts (this
    /// account may not read it), so it isn't known to start this copy. Choosing
    /// `admin` sets it up again.
    pub task_unreadable: bool,
    /// The service's Run entry exists but is switched off under Startup apps.
    pub entry_disabled: bool,
    /// The folder a task or entry starts Candela from, when it isn't this copy's.
    pub elsewhere: Option<String>,
    /// The tray app's entry is on; `None` when the tray app isn't installed.
    pub app: Option<bool>,
    /// The tray app's entry exists but is switched off under Startup apps.
    pub app_disabled: bool,
    pub can_elevate: bool,
    /// Why `admin` can't be chosen: this account can change Candela's folder
    /// without administrator rights, so its programs could swap what the login task
    /// runs with them. With `service` `admin` as well, a login task made before
    /// Candela checked this still does so.
    pub admin_refusal: Option<String>,
    /// Linux: the systemd user service `candela.service` is enabled.
    pub linux_unit: Option<bool>,
}

impl Current {
    pub fn view(&self) -> AutostartView {
        let on = |p: Option<Part>| p.is_some_and(|p| p.on);
        let off = |p: Option<Part>| p.is_some_and(|p| !p.on);
        let service = if on(self.task) {
            ServiceMode::Admin
        } else if on(self.service_entry) {
            ServiceMode::User
        } else {
            ServiceMode::Off
        };
        AutostartView {
            supported: true,
            service,
            task_name: Some(self.task_name.clone()),
            task_disabled: off(self.task),
            task_unreadable: self.task.is_some() && self.task_unreadable,
            entry_disabled: off(self.service_entry),
            elsewhere: self.elsewhere.clone(),
            app: self.app_installed.then_some(on(self.app_entry)),
            app_disabled: self.app_installed && off(self.app_entry),
            can_elevate: self.can_elevate,
            admin_refusal: self.admin_refusal.clone(),
            linux_unit: None,
        }
    }
}

/// A change asked for; a part left out stays as it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    pub service: Option<ServiceMode>,
    pub app: Option<bool>,
}

/// One step of a change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Create (or replace) the login task: needs administrator rights.
    CreateTask,
    /// Delete the login task: needs administrator rights.
    DeleteTask,
    /// Write (true) or delete (false) the service's Run entry.
    ServiceEntry(bool),
    /// Write (true) or delete (false) the tray app's Run entry.
    AppEntry(bool),
}

/// The message for an account whose Windows prompt would elevate another account.
pub const NOT_ADMIN: &str = "This Windows account isn't an administrator, so Candela can't \
    start with administrator rights for it. Choose “Without administrator rights”, or sign in \
    with an administrator account.";

/// Whether `now` has this account's login task on and starting this copy, as it
/// must after the task was set up: Windows' prompt can run as another account (a
/// standard user's prompt, or the hidden account of Windows 11's "Administrator
/// protection"), and then the task it made is that account's. Else why not.
pub fn task_made(now: &Current) -> Result<(), String> {
    match now.task {
        _ if Part::ok(now.task) => Ok(()),
        None => Err(TASK_NOT_MADE.to_string()),
        Some(task) if !task.on => Err(format!("Windows set up the login task “{}”, but it is turned off.", now.task_name)),
        Some(_) => Err(format!(
            "Windows set up the login task “{}”, but it doesn't start this copy of Candela{}.",
            now.task_name,
            now.elsewhere.as_ref().map_or_else(String::new, |dir| format!(" (it starts the one in {dir})"))
        )),
    }
}

/// The message when Windows' prompt was confirmed but this account has no login task.
pub const TASK_NOT_MADE: &str = "Windows confirmed, but this Windows account has no login task \
    afterwards: the prompt ran as another account (Windows' Administrator protection, or an \
    account that isn't an administrator). Candela runs on without administrator rights.";

/// The steps from `now` to what `change` asks for, the ones needing
/// administrator rights first. Re-applying a mode repairs it: a disabled task is
/// created again, an entry switched off under Startup apps is switched back on,
/// and a task or entry starting another copy of Candela, or one whose program
/// can't be read, is pointed at this one. No login task is created (or turned
/// back on) where this account can change Candela's folder without administrator
/// rights: that would hand them to whatever its programs put there.
pub fn plan(now: &Current, change: Change) -> Result<Vec<Step>, String> {
    let mut elevated = Vec::new();
    let mut plain = Vec::new();
    if let Some(mode) = change.service {
        match mode {
            ServiceMode::Admin => {
                if !Part::ok(now.task) {
                    if !now.can_elevate {
                        return Err(NOT_ADMIN.to_string());
                    }
                    if let Some(why) = &now.admin_refusal {
                        return Err(why.clone());
                    }
                    elevated.push(Step::CreateTask);
                }
                // Both would start a copy.
                if now.service_entry.is_some() {
                    plain.push(Step::ServiceEntry(false));
                }
            }
            ServiceMode::User => {
                if now.task.is_some() {
                    elevated.push(Step::DeleteTask);
                }
                if !Part::ok(now.service_entry) {
                    plain.push(Step::ServiceEntry(true));
                }
            }
            ServiceMode::Off => {
                if now.task.is_some() {
                    elevated.push(Step::DeleteTask);
                }
                if now.service_entry.is_some() {
                    plain.push(Step::ServiceEntry(false));
                }
            }
        }
    }
    match change.app {
        Some(true) if !now.app_installed => {
            return Err("The tray app (candela-app.exe) isn't installed next to candela.exe.".into());
        }
        Some(true) if !Part::ok(now.app_entry) => plain.push(Step::AppEntry(true)),
        Some(false) if now.app_entry.is_some() => plain.push(Step::AppEntry(false)),
        _ => {}
    }
    elevated.extend(plain);
    Ok(elevated)
}

/// The program a command line starts: `"C:\A b\x.exe" --background` →
/// `C:\A b\x.exe`; an unquoted command up to its first space.
pub fn command_program(command: &str) -> Option<String> {
    let c = command.trim();
    let program = match c.strip_prefix('"') {
        Some(rest) => rest.split('"').next()?,
        None => c.split(' ').next()?,
    };
    (!program.is_empty()).then(|| program.to_string())
}

/// The folder of a program path (either slash).
pub fn folder_of(program: &str) -> Option<String> {
    let i = program.rfind(['\\', '/'])?;
    Some(program[..i].to_string())
}

/// Whether two folders are the same, as Windows compares them (case and a
/// trailing separator don't matter).
pub fn same_folder(a: &str, b: &str) -> bool {
    let norm = |s: &str| s.trim().trim_end_matches(['\\', '/']).replace('/', "\\").to_lowercase();
    norm(a) == norm(b)
}

/// The first of `programs` that isn't in folder `here`, as its folder.
pub fn elsewhere<'a>(programs: impl IntoIterator<Item = &'a str>, here: &str) -> Option<String> {
    programs
        .into_iter()
        .filter_map(folder_of)
        .find(|dir| !same_folder(dir, here))
}

/// Whether `program` is in folder `here` (this copy's): `None` when either is
/// unknown, which doesn't count as this copy. A task or entry that can't be
/// checked could start anything, and choosing its mode again sets it up anew.
pub fn starts_here(program: Option<&str>, here: Option<&str>) -> Option<bool> {
    let dir = folder_of(program?)?;
    Some(same_folder(&dir, here?))
}

/// Whether the login task older versions made (`login_task::LEGACY_NAME`) is this
/// account's, given the account it runs as (`None` when it can't be read) and
/// this account's security identifier. A task that names its account by security
/// identifier is compared with this account's own, as one PC's accounts can each
/// have had Candela set up; otherwise `login_task::legacy_is_current` decides.
pub fn legacy_is_ours(account: Option<&str>, own_sid: Option<&str>) -> bool {
    crate::login_task::legacy_is_account(account, own_sid)
}

#[cfg(windows)]
pub use imp::{change, query};

#[cfg(windows)]
mod imp {
    use super::{AutostartView, Change, Current, Part, Step, command_program, elsewhere, plan, starts_here};
    use crate::system::win;
    use crate::winctl::{self, Elevated};

    /// The service's and the tray app's Run entries (see `desktop.rs`).
    const SERVICE_ENTRY: &str = "Candela";
    const APP_ENTRY: &str = "Candela App";

    /// What starts Candela now.
    pub fn current() -> Current {
        let exe = std::env::current_exe().ok();
        // This copy's folder; while it is unknown, nothing counts as this copy.
        let here = exe
            .as_ref()
            .and_then(|e| e.parent())
            .map(|d| d.to_string_lossy().into_owned())
            .filter(|d| !d.trim().is_empty());
        let app_installed = exe
            .as_ref()
            .is_some_and(|e| e.with_file_name("candela-app.exe").is_file());
        let task = win::login_task();
        let entry = |name: &str| win::run_entry(name);
        let service_entry = entry(SERVICE_ENTRY);
        let app_entry = entry(APP_ENTRY);
        let programs: Vec<String> = task
            .as_ref()
            .and_then(|t| t.program.clone())
            .into_iter()
            .chain(service_entry.iter().chain(app_entry.iter()).filter_map(|(c, _)| command_program(c)))
            .collect();
        let part = |(command, on): &(String, bool)| Part {
            on: *on,
            here: starts_here(command_program(command).as_deref(), here.as_deref()),
        };
        Current {
            task: task.as_ref().map(|t| Part { on: t.enabled, here: starts_here(t.program.as_deref(), here.as_deref()) }),
            task_name: task.as_ref().map_or_else(crate::login_task::current_name, |t| t.name.clone()),
            task_unreadable: task.as_ref().is_some_and(|t| t.program.is_none()),
            service_entry: service_entry.as_ref().map(part),
            app_entry: app_entry.as_ref().map(part),
            app_installed,
            can_elevate: win::elevates_as_self(),
            admin_refusal: exe
                .as_ref()
                .and_then(|e| e.parent())
                .and_then(crate::elevation::admin_task_refusal)
                .map(|why| why.to_string()),
            elsewhere: here.as_deref().and_then(|here| elsewhere(programs.iter().map(String::as_str), here)),
        }
    }

    pub fn query() -> AutostartView {
        current().view()
    }

    /// Applies `change`; Windows asks for administrator rights for the login task
    /// unless Candela has them. Returns the new state.
    pub fn change(req: Change) -> Result<AutostartView, String> {
        let steps = plan(&current(), req)?;
        let admin = winctl::is_admin() == Some(true);
        for step in steps {
            match step {
                Step::CreateTask | Step::DeleteTask if admin => {
                    if step == Step::CreateTask {
                        crate::desktop::create_login_task().map_err(|e| format!("{e:#}"))?;
                        super::task_made(&current())?;
                    } else {
                        crate::desktop::delete_login_task().map_err(|e| format!("{e:#}"))?;
                        if winctl::login_task_exists() {
                            return Err("Windows did not delete the login task.".into());
                        }
                    }
                }
                Step::CreateTask | Step::DeleteTask => {
                    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
                    let arg = if step == Step::CreateTask { "on" } else { "off" };
                    match winctl::run_elevated(&exe, &format!("--autostart-task {arg}")) {
                        // Set up by the elevated copy: for this account only if it ran as this one.
                        Ok(0) if step == Step::CreateTask => super::task_made(&current())?,
                        Ok(0) => {}
                        Ok(code) => {
                            return Err(format!(
                                "Windows did not {} the login task (exit code {code}).",
                                if step == Step::CreateTask { "create" } else { "delete" }
                            ));
                        }
                        Err(Elevated::Declined) => {
                            return Err("Windows asked for administrator rights and they were declined, \
                                        so nothing changed."
                                .into());
                        }
                        Err(Elevated::Failed(e)) => return Err(e),
                    }
                }
                Step::ServiceEntry(on) => crate::desktop::set_service_entry(on).map_err(|e| format!("{e:#}"))?,
                Step::AppEntry(on) => crate::desktop::set_app_entry(on).map_err(|e| format!("{e:#}"))?,
            }
        }
        Ok(query())
    }
}

/// Linux: whether the systemd user service from docs/guide/install-linux.md is enabled.
#[cfg(not(windows))]
pub fn query() -> AutostartView {
    let enabled = dirs::config_dir()
        .map(|d| d.join("systemd/user/default.target.wants/candela.service"))
        .map(|p| std::fs::symlink_metadata(p).is_ok());
    AutostartView {
        supported: false,
        linux_unit: if cfg!(target_os = "linux") { enabled } else { None },
        ..AutostartView::default()
    }
}

#[cfg(not(windows))]
pub fn change(_req: Change) -> Result<AutostartView, String> {
    Err("Starting with Windows is set up on Windows only. On Linux, run Candela as a systemd \
         user service (see docs/guide/install-linux.md)."
        .into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A part of this copy: `Some(true)` on, `Some(false)` switched off, `None`
    /// absent.
    fn p(state: Option<bool>) -> Option<Part> {
        state.map(|on| Part { on, here: Some(true) })
    }

    fn now(task: Option<bool>, service_entry: Option<bool>, app_entry: Option<bool>) -> Current {
        Current {
            task: p(task),
            task_name: "Candela (Jo)".into(),
            task_unreadable: false,
            service_entry: p(service_entry),
            app_entry: p(app_entry),
            app_installed: true,
            can_elevate: true,
            admin_refusal: None,
            elsewhere: None,
        }
    }

    fn service(mode: ServiceMode) -> Change {
        Change { service: Some(mode), app: None }
    }

    #[test]
    fn no_login_task_from_a_folder_the_account_can_change() {
        let mut c = now(None, Some(true), None);
        c.admin_refusal = Some("your Windows account can change that folder".into());
        assert_eq!(
            plan(&c, service(ServiceMode::Admin)).unwrap_err(),
            "your Windows account can change that folder"
        );
        // Turning a disabled task back on is creating it again: refused too.
        c.task = p(Some(false));
        assert!(plan(&c, service(ServiceMode::Admin)).is_err());
        // The other modes, and the tray app, work as before.
        assert_eq!(plan(&c, service(ServiceMode::User)).unwrap(), [Step::DeleteTask]);
        assert_eq!(
            plan(&c, service(ServiceMode::Off)).unwrap(),
            [Step::DeleteTask, Step::ServiceEntry(false)]
        );
        let app = Change { service: None, app: Some(true) };
        assert_eq!(plan(&c, app).unwrap(), [Step::AppEntry(true)]);
        // The view says why, for the System page.
        let v = c.view();
        assert_eq!(v.admin_refusal.as_deref(), Some("your Windows account can change that folder"));
        assert_eq!(serde_json::to_value(&v).unwrap()["admin_refusal"], "your Windows account can change that folder");
    }

    #[test]
    fn the_view_follows_what_starts_candela() {
        let v = now(Some(true), None, Some(true)).view();
        assert_eq!((v.service, v.app, v.task_disabled), (ServiceMode::Admin, Some(true), false));
        // A task turned off in the Task Scheduler starts nothing.
        let v = now(Some(false), None, None).view();
        assert_eq!((v.service, v.task_disabled, v.app), (ServiceMode::Off, true, Some(false)));
        // An entry switched off under Startup apps neither.
        let v = now(None, Some(false), Some(false)).view();
        assert_eq!((v.service, v.entry_disabled, v.app_disabled), (ServiceMode::Off, true, true));
        let v = now(None, Some(true), None).view();
        assert_eq!(v.service, ServiceMode::User);
        // No tray app: nothing to show for it.
        let mut c = now(None, None, None);
        c.app_installed = false;
        assert_eq!(c.view().app, None);
    }

    #[test]
    fn administrator_mode_creates_the_task_first_and_drops_the_entry() {
        let steps = plan(&now(None, Some(true), None), service(ServiceMode::Admin)).unwrap();
        assert_eq!(steps, [Step::CreateTask, Step::ServiceEntry(false)]);
        // The step needing administrator rights comes first.
        assert!(matches!(steps[0], Step::CreateTask) && matches!(steps[1], Step::ServiceEntry(_)));
        // Already so: nothing to do.
        assert!(plan(&now(Some(true), None, None), service(ServiceMode::Admin)).unwrap().is_empty());
        // A disabled task is created again.
        assert_eq!(plan(&now(Some(false), None, None), service(ServiceMode::Admin)).unwrap(), [Step::CreateTask]);
    }

    #[test]
    fn a_login_task_counts_as_made_only_when_this_account_has_it_on_for_this_copy() {
        assert_eq!(task_made(&now(Some(true), None, None)), Ok(()));
        // The prompt ran as another account: this one has no task.
        assert_eq!(task_made(&now(None, Some(true), None)).unwrap_err(), TASK_NOT_MADE);
        let off = task_made(&now(Some(false), None, None)).unwrap_err();
        assert!(off.contains("Candela (Jo)") && off.contains("turned off"), "{off}");
        let mut c = now(Some(true), None, None);
        c.task = Some(Part { on: true, here: Some(false) });
        c.elsewhere = Some(r"D:\old".into());
        let there = task_made(&c).unwrap_err();
        assert!(there.contains(r"D:\old"), "{there}");
        // One whose program can't be read isn't known to start this copy either.
        c.task = Some(Part { on: true, here: None });
        assert!(task_made(&c).is_err());
    }

    #[test]
    fn a_standard_user_cannot_get_the_administrator_task() {
        let mut c = now(None, None, None);
        c.can_elevate = false;
        assert_eq!(plan(&c, service(ServiceMode::Admin)).unwrap_err(), NOT_ADMIN);
        // But the other modes work.
        assert_eq!(plan(&c, service(ServiceMode::User)).unwrap(), [Step::ServiceEntry(true)]);
    }

    #[test]
    fn user_mode_and_off_remove_the_task_first() {
        assert_eq!(
            plan(&now(Some(true), None, None), service(ServiceMode::User)).unwrap(),
            [Step::DeleteTask, Step::ServiceEntry(true)]
        );
        assert_eq!(
            plan(&now(Some(false), Some(true), None), service(ServiceMode::Off)).unwrap(),
            [Step::DeleteTask, Step::ServiceEntry(false)]
        );
        // A switched-off entry is written again, which switches it back on.
        assert_eq!(plan(&now(None, Some(false), None), service(ServiceMode::User)).unwrap(), [Step::ServiceEntry(true)]);
        assert!(plan(&now(None, None, None), service(ServiceMode::Off)).unwrap().is_empty());
    }

    #[test]
    fn the_tray_app_entry() {
        let on = Change { service: None, app: Some(true) };
        let off = Change { service: None, app: Some(false) };
        assert_eq!(plan(&now(None, None, None), on).unwrap(), [Step::AppEntry(true)]);
        assert_eq!(plan(&now(None, None, Some(false)), on).unwrap(), [Step::AppEntry(true)]);
        assert!(plan(&now(None, None, Some(true)), on).unwrap().is_empty());
        assert_eq!(plan(&now(None, None, Some(true)), off).unwrap(), [Step::AppEntry(false)]);
        // A switched-off entry is removed for good.
        assert_eq!(plan(&now(None, None, Some(false)), off).unwrap(), [Step::AppEntry(false)]);
        assert!(plan(&now(None, None, None), off).unwrap().is_empty());
        let mut c = now(None, None, None);
        c.app_installed = false;
        assert!(plan(&c, on).unwrap_err().contains("candela-app.exe"));
        // Both at once: the task first, the entries after.
        let both = Change { service: Some(ServiceMode::Admin), app: Some(true) };
        assert_eq!(plan(&now(None, None, None), both).unwrap(), [Step::CreateTask, Step::AppEntry(true)]);
    }

    #[test]
    fn parts_of_another_copy_are_pointed_here_and_only_those() {
        // The tray app's entry starts an old copy; the task is this copy's.
        let mut c = now(Some(true), None, None);
        c.app_entry = Some(Part { on: true, here: Some(false) });
        c.elsewhere = Some(r"D:\Old Candela".into());
        let both = Change { service: Some(ServiceMode::Admin), app: Some(true) };
        assert_eq!(plan(&c, both).unwrap(), [Step::AppEntry(true)]);
        // The task starts the old copy: it is created again for this one.
        c.task = Some(Part { on: true, here: Some(false) });
        assert_eq!(plan(&c, both).unwrap(), [Step::CreateTask, Step::AppEntry(true)]);
        assert_eq!(c.view().service, ServiceMode::Admin);
    }

    #[test]
    fn a_task_that_cant_be_read_is_set_up_again() {
        // A task this account may not read: it counts as on, but not as this copy's.
        let mut c = now(None, None, None);
        c.task = Some(Part { on: true, here: None });
        c.task_unreadable = true;
        let v = c.view();
        assert_eq!((v.service, v.task_unreadable), (ServiceMode::Admin, true));
        assert_eq!(v.task_name.as_deref(), Some("Candela (Jo)"));
        assert_eq!(plan(&c, service(ServiceMode::Admin)).unwrap(), [Step::CreateTask]);
        // Without a task there is nothing to warn about.
        c.task = None;
        assert!(!c.view().task_unreadable);
        // An entry whose program can't be told is written again too.
        let mut c = now(None, None, None);
        c.service_entry = Some(Part { on: true, here: None });
        assert_eq!(plan(&c, service(ServiceMode::User)).unwrap(), [Step::ServiceEntry(true)]);
        c.app_entry = Some(Part { on: true, here: None });
        let app = Change { service: None, app: Some(true) };
        assert_eq!(plan(&c, app).unwrap(), [Step::AppEntry(true)]);
    }

    #[test]
    fn only_a_known_folder_is_this_copy() {
        let here = Some(r"C:\Program Files\Candela");
        assert_eq!(starts_here(Some(r"c:\program files\candela\candelaw.exe"), here), Some(true));
        assert_eq!(starts_here(Some(r"D:\Old\candelaw.exe"), here), Some(false));
        // A task that can't be read, a command without a folder, or this copy's
        // own folder unknown: can't be told.
        assert_eq!(starts_here(None, here), None);
        assert_eq!(starts_here(Some("candelaw.exe"), here), None);
        assert_eq!(starts_here(Some(r"C:\Program Files\Candela\candelaw.exe"), None), None);
    }

    #[test]
    fn the_task_of_older_versions_is_ours_only_when_it_can_be_told() {
        let jo = "S-1-5-21-1-2-3-1001";
        // A security identifier is compared with this account's own.
        assert!(legacy_is_ours(Some(jo), Some(jo)));
        assert!(legacy_is_ours(Some(" s-1-5-21-1-2-3-1001 "), Some(jo)), "case and spaces don't matter");
        assert!(!legacy_is_ours(Some("S-1-5-21-1-2-3-1002"), Some(jo)), "another account's");
        // Without this account's own, it can't be told: ours, as login_task.rs has it.
        assert!(legacy_is_ours(Some("S-1-5-21-1-2-3-1002"), None));
        // An unreadable task counts as ours.
        assert!(legacy_is_ours(None, Some(jo)));
        // A name goes by login_task.rs: an account that surely isn't this one.
        assert!(!legacy_is_ours(Some(r"NO-SUCH-PC-7F3A\no-such-user-7f3a"), Some(jo)));
    }

    #[test]
    fn programs_and_folders_of_commands() {
        assert_eq!(
            command_program(r#""C:\Program Files\Candela\candelaw.exe" --background"#).as_deref(),
            Some(r"C:\Program Files\Candela\candelaw.exe")
        );
        assert_eq!(command_program(r"C:\Candela\candelaw.exe --background").as_deref(), Some(r"C:\Candela\candelaw.exe"));
        assert_eq!(command_program("  "), None);
        assert_eq!(folder_of(r"C:\Candela\candelaw.exe").as_deref(), Some(r"C:\Candela"));
        assert!(same_folder(r"C:\Users\Jo\AppData\Local\Programs\Candela\", r"c:/users/jo/appdata/local/programs/candela"));
        let here = r"C:\Users\Jo\AppData\Local\Programs\Candela";
        assert_eq!(elsewhere([r"C:\Users\Jo\AppData\Local\Programs\Candela\candelaw.exe"], here), None);
        assert_eq!(
            elsewhere([r"C:\Users\Jo\AppData\Local\Programs\Candela\candela-app.exe", r"D:\Old\candelaw.exe"], here).as_deref(),
            Some(r"D:\Old")
        );
    }
}
