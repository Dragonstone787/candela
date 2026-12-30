//! Starting with Windows: the service's elevated login task (or its Run entry
//! without administrator rights) and the app's own Run entry.
//!
//! The service needs administrator rights for RAM lighting over SMBus, so its
//! task is created and removed by `candela.exe install` / `uninstall` run with a
//! UAC prompt. Each Windows account has a task of its own, named after it
//! (`login_task.rs`); the one older versions made counts while it is this
//! account's ([`crate::model::account_task`]). The app runs as the signed-in user
//! from `HKCU\...\Run`, so its window and tray icon are in the user's normal
//! session.

use super::service::{CREATE_NO_WINDOW, SERVICE_EXE, program_dir};
use super::sys::{self, Com, Kind};
use crate::elevation::{self, Elevated, account_sid, elevates_as_self, run_elevated};
use crate::log::log;
use crate::login_task;
use crate::model::{
    APP_RUN_VALUE, Autostart, SERVICE_RUN_VALUE, Step, TaskSeen, WhichTask, account_task,
    autostart_plan, service_autostart,
};
use crate::words::{self, Why, messages, under};
use std::os::windows::process::CommandExt;
use std::path::Path;
use windows::Win32::Foundation::E_ACCESSDENIED;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::System::TaskScheduler::{
    IRegisteredTask, ITaskFolder, ITaskService, TaskScheduler,
};
use windows::Win32::System::Variant::VARIANT;
use windows::core::BSTR;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Where Task Manager's and Settings' "Startup apps" switches are kept.
const APPROVED_RUN_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

/// Whether a Run entry exists and isn't switched off under Startup apps (which
/// keeps a flag per entry; an odd first byte means off).
fn run_entry_on(name: &str) -> bool {
    sys::reg_string(HKEY_CURRENT_USER, RUN_KEY, Some(name)).is_some()
        && sys::reg_binary(HKEY_CURRENT_USER, APPROVED_RUN_KEY, name)
            .is_none_or(|flags| flags.first().is_none_or(|f| f & 1 == 0))
}

/// The Task Scheduler's root folder, which holds the login tasks. COM must be
/// initialised.
fn task_folder() -> windows::core::Result<ITaskFolder> {
    // SAFETY: COM calls on a thread where the caller initialised COM.
    unsafe {
        let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        let none = VARIANT::default();
        service.Connect(&none, &none, &none, &none)?;
        service.GetFolder(&BSTR::from("\\"))
    }
}

/// Task `name` as this account sees it, with the task when it may be read.
fn find_task(folder: &ITaskFolder, name: &str) -> (TaskSeen, Option<IRegisteredTask>) {
    // SAFETY: COM calls on a valid folder and the task it gives out.
    unsafe {
        match folder.GetTask(&BSTR::from(name)) {
            Ok(task) => {
                let on = task.Enabled().is_ok_and(|e| e.as_bool());
                let mut account = BSTR::new();
                let account = task
                    .Definition()
                    .and_then(|d| d.Principal())
                    .and_then(|p| p.UserId(&mut account))
                    .ok()
                    .map(|()| account.to_string());
                (TaskSeen::Readable { on, account }, Some(task))
            }
            Err(e) if e.code() == E_ACCESSDENIED => (TaskSeen::Unreadable, None),
            Err(_) => (TaskSeen::Missing, None),
        }
    }
}

/// This account's login task (see [`account_task`]): how it looks, with the task
/// when it may be read; `None` when it has none. COM must be initialised.
fn login_task() -> Option<(TaskSeen, Option<IRegisteredTask>)> {
    let folder = task_folder().ok()?;
    let own_name = login_task::current_name();
    let own = find_task(&folder, &own_name);
    let legacy = if own.0 == TaskSeen::Missing && own_name != login_task::LEGACY_NAME {
        find_task(&folder, login_task::LEGACY_NAME)
    } else {
        (TaskSeen::Missing, None)
    };
    match account_task(&own.0, &legacy.0, account_sid().as_deref())? {
        WhichTask::Own => Some(own),
        WhichTask::Legacy => Some(legacy),
    }
}

/// This account's login task: `None` when there is none, else whether it is
/// enabled. (A task this user may not read counts as an enabled one.) COM must be
/// initialised.
pub fn task_state() -> Option<bool> {
    login_task().map(|(seen, _)| seen.on())
}

/// Runs this account's login task now: the service starts with administrator
/// rights, without a prompt (the task was set up with them). COM must be
/// initialised.
pub fn run_task() -> Result<(), String> {
    let (_, task) = login_task().ok_or("there is no login task")?;
    let task = task.ok_or("the login task may not be read")?;
    // SAFETY: a method call on a valid task object.
    unsafe { task.Run(&VARIANT::default()) }
        .map(drop)
        .map_err(|e| e.message())
}

/// How Candela starts with Windows now. COM must be initialised.
pub fn query() -> Autostart {
    Autostart {
        service: service_autostart(task_state(), run_entry_on(SERVICE_RUN_VALUE)),
        app: run_entry_on(APP_RUN_VALUE),
    }
}

/// The app's Run entry: `"...\candela-app.exe" --autostart`.
fn register_app(app: &Path) -> Result<(), String> {
    sys::set_user_string(
        RUN_KEY,
        APP_RUN_VALUE,
        &format!("\"{}\" --autostart", app.display()),
    )?;
    // Clear a "switched off" flag from Startup apps.
    sys::delete_user_value(APPROVED_RUN_KEY, APP_RUN_VALUE)
}

/// Why Candela can't start with administrator rights for this account from its
/// folder `dir`: the account isn't an administrator (a prompt would elevate another
/// account), or it can change the folder without the rights (see
/// `elevation::admin_task_refusal`). `None`: it can.
pub fn admin_refusal(dir: &Path) -> Option<Why> {
    if !elevates_as_self() {
        return Some(Why::new(&messages::NOT_AN_ADMIN, &[]));
    }
    elevation::admin_task_refusal(dir).map(|why| Why::from(&why))
}

/// Starts with Windows without administrator rights: asks first, under `why` they
/// can't be had, unless that is `None`. `Ok(false)`: the user said no.
fn install_without_admin(candela: &Path, why: Option<&str>) -> Result<bool, Why> {
    let ask = |why| sys::ask(&under(why, words::speaks().of_text(&messages::ASK_WITHOUT_RIGHTS)));
    if why.is_some_and(|why| !ask(why)) {
        return Ok(false);
    }
    match run_hidden(candela, &["install", "--user"])? {
        0 => Ok(true),
        code => Err(messages::command_failed("install --user", code)),
    }
}

/// Runs `program args` as this user without a console window; returns its exit code.
fn run_hidden(program: &Path, args: &[&str]) -> Result<u32, Why> {
    std::process::Command::new(program)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map(|s| s.code().unwrap_or(1) as u32)
        .map_err(|e| messages::program_failed(program, &e.to_string()))
}

/// Turns starting with Windows on or off and returns the new state. Runs on a
/// thread of its own: it may wait for a UAC prompt. Where Candela can't have
/// administrator rights (see [`admin_refusal`]), it asks whether to start without
/// them, unless `told` (the question that led here said so already).
pub fn change(on: bool, told: bool) -> Result<Autostart, Why> {
    let _com = Com::init();
    let dir = program_dir().ok_or_else(|| Why::new(&messages::NO_FOLDER, &[]))?;
    let candela = dir.join(SERVICE_EXE);
    let app = std::env::current_exe().map_err(|e| e.to_string())?;
    let current = query();
    log!(
        "start with Windows: {current:?}, turning it {}",
        if on { "on" } else { "off" }
    );
    let steps = autostart_plan(current, on);
    // Checked before Windows is asked for anything: `candela install` refuses too.
    let refusal = steps
        .contains(&Step::InstallElevated)
        .then(|| admin_refusal(&dir))
        .flatten();
    for step in steps {
        match step {
            Step::InstallElevated => {
                if let Some(why) = &refusal {
                    log!("no login task with administrator rights: {why}");
                    if !install_without_admin(&candela, (!told).then_some(why.said.as_str()))? {
                        return Ok(query());
                    }
                    continue;
                }
                match run_elevated(&candela, "install", None) {
                    Ok(0) => {}
                    Ok(code) => return Err(messages::command_failed("install", code)),
                    Err(Elevated::Declined) => {
                        let declined = words::speaks().of_text(&messages::RIGHTS_DECLINED);
                        if !install_without_admin(&candela, Some(declined))? {
                            return Ok(query());
                        }
                    }
                    Err(Elevated::Failed(e)) => return Err(messages::program_failed(&candela, &e)),
                }
            }
            Step::RegisterApp => register_app(&app)?,
            Step::UninstallElevated => match run_elevated(&candela, "uninstall --keep-shortcut", None) {
                Ok(0) => {}
                Ok(code) => return Err(messages::command_failed("uninstall", code)),
                // Declined: nothing has changed yet.
                Err(Elevated::Declined) => return Ok(query()),
                Err(Elevated::Failed(e)) => return Err(messages::program_failed(&candela, &e)),
            },
            Step::RemoveServiceRunKey => sys::delete_user_value(RUN_KEY, SERVICE_RUN_VALUE)?,
            Step::UnregisterApp => sys::delete_user_value(RUN_KEY, APP_RUN_VALUE)?,
        }
    }
    let now = query();
    log!("start with Windows is now {now:?}");
    Ok(now)
}

/// Runs [`change`] on a thread and reports the outcome to `done` (also after an
/// error, which is shown first).
pub fn change_in_background(on: bool, done: impl FnOnce(Autostart) + Send + 'static) {
    std::thread::spawn(move || {
        let state = change(on, false).unwrap_or_else(|e| {
            log!("start with Windows: {e}");
            sys::message(under(&messages::autostart_failed(words::speaks()), &e.said), Kind::Error);
            let _com = Com::init();
            query()
        });
        done(state);
    });
}
