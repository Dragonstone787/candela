//! What the tray menu shows and what its items do, apart from Windows itself:
//! the lighting switch, the profile list, the start-with-Windows checkbox and
//! the service item.

use crate::api::{Countdown, Profiles, ScreenWindows, Status, Stopping, TrayValues};
use crate::login_task;
use crate::tray_look::Look;
use crate::words::{Lang, Text, menu};
use std::time::Duration;

/// Something the app is doing to the service.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Busy {
    Starting,
    Restarting,
}

impl Busy {
    /// "Restarting…".
    pub fn text(self) -> &'static Text {
        match self {
            Self::Starting => &menu::STARTING,
            Self::Restarting => &menu::RESTARTING,
        }
    }
}

/// How the tray's Restart waits for the service it stopped to end, before it starts it
/// again: as long as it takes, so nobody is left without Candela, up to
/// [`RESTART_GIVE_UP`] after the advice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RestartWait {
    /// Said at once: a screen's memory is being written, and the service ends once
    /// that is done, at most this long.
    pub writing: Option<Duration>,
    /// When the advice to end the service in Task Manager appears: only once the
    /// service no longer waits for a write, which ending it would cut off.
    pub advice_after: Duration,
    /// When the app stops waiting.
    pub give_up_after: Duration,
}

/// How long Restart goes on waiting after the advice to end the service.
pub const RESTART_GIVE_UP: Duration = Duration::from_secs(300);

/// How Restart waits, after the service answered `stopping` and is given `stop`
/// to hand the devices back.
pub fn restart_wait(stopping: Stopping, stop: Duration) -> RestartWait {
    let advice_after = stop + stopping.flash_wait.unwrap_or_default();
    RestartWait { writing: stopping.flash_wait, advice_after, give_up_after: advice_after + RESTART_GIVE_UP }
}

/// What the service looks like from the app.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ServiceView {
    /// `None` while the service doesn't answer.
    pub status: Option<Status>,
    pub profiles: Option<Profiles>,
    pub busy: Option<Busy>,
    /// Its dashboard windows; `None` while it doesn't answer (or has none: older
    /// versions).
    pub windows: Option<ScreenWindows>,
    /// The temperatures for the tooltip and the icon, while one of them is on.
    pub tray: Option<TrayValues>,
}

/// How Candela starts with Windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Autostart {
    pub service: ServiceAutostart,
    /// The app's own entry (`HKCU\...\Run`, value [`APP_RUN_VALUE`]).
    pub app: bool,
}

/// How the service starts at login.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ServiceAutostart {
    #[default]
    Off,
    /// This account's elevated login task (`candela install`; see [`account_task`]).
    Task,
    /// The user's Run key without administrator rights (`candela install --user`).
    RunKey,
}

/// The Run-key value of the app (kept in sync with the service's `desktop.rs`).
pub const APP_RUN_VALUE: &str = "Candela App";
/// The Run-key value of the service after `candela install --user`. Its login
/// task is named after the Windows account instead (see `login_task.rs`).
pub const SERVICE_RUN_VALUE: &str = "Candela";

impl Autostart {
    /// The menu's checkbox: on when both the service and the app start at login.
    pub fn enabled(&self) -> bool {
        self.app && self.service != ServiceAutostart::Off
    }
}

/// How the service starts at login, from this account's login task (`Some(on)`,
/// see [`account_task`]) and whether the service's Run entry is on.
pub fn service_autostart(task: Option<bool>, run_entry: bool) -> ServiceAutostart {
    if task == Some(true) {
        ServiceAutostart::Task
    } else if run_entry {
        ServiceAutostart::RunKey
    } else {
        ServiceAutostart::Off
    }
}

/// A login task as this account sees it in the Task Scheduler.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TaskSeen {
    Missing,
    /// It exists, but this account may not read it.
    Unreadable,
    /// Whether it is turned on, and the account it runs as when that can be read.
    Readable { on: bool, account: Option<String> },
}

impl TaskSeen {
    /// Whether it starts the service at login: turned on, or (unreadable) assumed so.
    pub fn on(&self) -> bool {
        matches!(self, TaskSeen::Unreadable | TaskSeen::Readable { on: true, .. })
    }
}

/// Which login task is this account's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WhichTask {
    /// The account's own (`login_task::current_name`).
    Own,
    /// The one older versions made (`login_task::LEGACY_NAME`).
    Legacy,
}

/// This account's login task: its own when there is one, else the one older
/// versions made when that is this account's ([`legacy_is_ours`]); another
/// account's is none of this account's business.
pub fn account_task(own: &TaskSeen, legacy: &TaskSeen, own_sid: Option<&str>) -> Option<WhichTask> {
    let account = match (own, legacy) {
        (TaskSeen::Unreadable | TaskSeen::Readable { .. }, _) => return Some(WhichTask::Own),
        (TaskSeen::Missing, TaskSeen::Missing) => return None,
        (TaskSeen::Missing, TaskSeen::Unreadable) => None,
        (TaskSeen::Missing, TaskSeen::Readable { account, .. }) => account.as_deref(),
    };
    legacy_is_ours(account, own_sid).then_some(WhichTask::Legacy)
}

/// Whether the login task older versions made is this account's, given the
/// account it runs as (`None` when it can't be read) and this account's security
/// identifier. One named by security identifier is compared with this account's
/// own, as one PC's accounts can each have had Candela set up; otherwise
/// `login_task::legacy_is_current` decides. (The service's `system/autostart.rs`
/// decides the same way.)
pub fn legacy_is_ours(account: Option<&str>, own_sid: Option<&str>) -> bool {
    login_task::legacy_is_account(account, own_sid)
}

/// One thing to do when the checkbox is toggled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// `candela.exe install` with administrator rights (a UAC prompt): the login
    /// task, the app's Run entry and the Start-menu shortcut. If the prompt is
    /// declined, the app offers `install --user` instead.
    InstallElevated,
    /// The app's own Run entry, written by the app (no prompt).
    RegisterApp,
    /// `candela.exe uninstall --keep-shortcut` with administrator rights.
    UninstallElevated,
    /// Delete the service's Run entry (from `install --user`; no prompt).
    RemoveServiceRunKey,
    /// Delete the app's own Run entry.
    UnregisterApp,
}

/// The steps that turn start-with-Windows on or off from `current`. Turning it
/// on keeps an existing service setup; turning it off removes both parts, the
/// elevated one first so a declined prompt leaves everything as it was.
pub fn autostart_plan(current: Autostart, on: bool) -> Vec<Step> {
    let mut steps = Vec::new();
    if on {
        if current.service == ServiceAutostart::Off {
            steps.push(Step::InstallElevated);
        }
        // Also after an install: it registered the app for the elevated account,
        // which can be another user's (a standard user elevating with an admin's
        // password), so the app makes sure its own user has the entry.
        steps.push(Step::RegisterApp);
    } else {
        match current.service {
            ServiceAutostart::Task => steps.push(Step::UninstallElevated),
            ServiceAutostart::RunKey => steps.push(Step::RemoveServiceRunKey),
            ServiceAutostart::Off => {}
        }
        if current.app {
            steps.push(Step::UnregisterApp);
        }
    }
    steps
}

/// Whether a failed start of the service says nothing: only at sign-in, and only while
/// the service still runs (it may answer later). One that ended at sign-in (its settings
/// can't be opened, for example) is told: nobody else would.
pub fn start_failed_quietly(at_login: bool, still_runs: bool) -> bool {
    at_login && still_runs
}

/// The lighting switch: on when the lights are off (brightness 0), else off. The
/// service brings back the brightness they had.
pub fn lighting_turns_on(current: f32) -> bool {
    current <= 0.0
}

/// The menu's state, ready to apply to the native items.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuView {
    /// The language the menu is in.
    pub lang: Lang,
    /// `Some(on)` when the service answers.
    pub lighting: Option<bool>,
    /// Profile names with the active one checked; empty when unknown.
    pub profiles: Vec<(String, bool)>,
    pub profiles_enabled: bool,
    pub autostart_checked: bool,
    pub autostart_enabled: bool,
    pub service_text: &'static str,
    pub service_enabled: bool,
    /// "Quit Candela (hand devices back)" needs a running service.
    pub quit_all_enabled: bool,
    /// "Cancel the shutdown (0:45)" while an alert counts down to a shutdown or
    /// sleep; no item otherwise.
    pub cancel: Option<String>,
}

/// Builds the menu's state from what the app knows.
pub fn menu_view(
    service: &ServiceView,
    autostart: Option<Autostart>,
    autostart_busy: bool,
    lang: Lang,
) -> MenuView {
    let up = service.status.is_some() && service.busy.is_none();
    let profiles: Vec<(String, bool)> = match (&service.profiles, up) {
        (Some(p), true) => p
            .names
            .iter()
            .map(|n| (n.clone(), *n == p.active))
            .collect(),
        _ => Vec::new(),
    };
    let service_text = match (service.busy, service.status.is_some()) {
        (Some(busy), _) => busy.text(),
        (None, true) => &menu::RESTART,
        (None, false) => &menu::START,
    };
    MenuView {
        lang,
        lighting: up.then(|| service.status.as_ref().is_some_and(|s| s.brightness > 0.0)),
        profiles_enabled: !profiles.is_empty(),
        profiles,
        autostart_checked: autostart.is_some_and(|a| a.enabled()),
        autostart_enabled: autostart.is_some() && !autostart_busy,
        service_text: lang.of_text(service_text),
        service_enabled: service.busy.is_none(),
        quit_all_enabled: up,
        cancel: countdown(service).filter(|_| up).map(|c| lang.cancel(c.sleep, &clock(c.left_s))),
    }
}

/// The countdown to a shutdown or sleep an alert started, if one runs.
fn countdown(service: &ServiceView) -> Option<&Countdown> {
    service.status.as_ref()?.alerts.countdown.as_ref()
}

/// Seconds as on a clock: "0:45", "10:00".
fn clock(s: u32) -> String {
    format!("{}:{:02}", s / 60, s % 60)
}

/// Whether an alert started counting down to a shutdown or sleep between two
/// views of the service: the app then opens its window, which shows the countdown
/// with the button that cancels it.
pub fn countdown_started(before: &ServiceView, now: &ServiceView) -> bool {
    countdown(now).is_some() && countdown(before).is_none()
}

/// The longest tooltip Windows shows, in UTF-16 units.
const MAX_TOOLTIP: usize = 127;

/// The tooltip: "Candela", plus a note when Candela Service isn't running, the
/// alerts that are on or the countdown to a shutdown, or that the lights are off, then the temperatures one
/// per line (and what the icon shows), as many as fit.
pub fn tooltip(service: &ServiceView, lang: Lang) -> String {
    let mut text = match (service.busy, &service.status) {
        (Some(busy), _) => format!("Candela – {}", lang.of_text(busy.text()).trim_end_matches('…').to_lowercase()),
        (None, Some(status)) => match (&status.alerts.countdown, status.alerts.on.as_slice()) {
            (Some(c), _) => format!("Candela – {}", lang.countdown(c.sleep, &clock(c.left_s), &c.alert)),
            (None, []) if lights_off(status) => format!("Candela – {}", lang.lights_off()),
            (None, []) => "Candela".to_string(),
            (None, [one]) => format!("Candela – {}", lang.one_alert(one)),
            (None, many) => format!("Candela – {}", lang.alerts_on(many.len())),
        },
        (None, None) => format!("Candela – {}", lang.of_text(&menu::NOT_RUNNING)),
    };
    if let (None, Some(_), Some(tray)) = (service.busy, &service.status, &service.tray) {
        let icon_line = tray.icon_line.iter().filter(|l| !tray.lines.contains(l));
        for line in tray.lines.iter().chain(icon_line) {
            let longer = format!("{text}\n{line}");
            if longer.encode_utf16().count() > MAX_TOOLTIP {
                break;
            }
            text = longer;
        }
    }
    text
}

/// Whether the lighting switch is off.
fn lights_off(status: &Status) -> bool {
    status.brightness <= 0.0
}

/// How Candela's own icon looks: grey while the lights are off or the service doesn't
/// run (not while the app restarts it), with a dot while an alert is on.
pub fn icon_look(service: &ServiceView) -> Look {
    match &service.status {
        _ if service.busy.is_some() => Look::default(),
        None => Look { grey: true, dot: false },
        Some(status) => Look {
            grey: lights_off(status),
            dot: !status.alerts.on.is_empty() || status.alerts.countdown.is_some(),
        },
    }
}

/// The text to draw as the tray icon instead of Candela's, while the service
/// answers and has a value for it.
pub fn icon_text(service: &ServiceView) -> Option<&str> {
    let status = service.status.as_ref().filter(|_| service.busy.is_none())?;
    if !status.tray.icon {
        return None;
    }
    service.tray.as_ref()?.icon.as_deref()
}

/// The script the window runs when the service it shows answers as another version
/// than the one whose website it loaded (an update restarted it): the website
/// decides itself (it asks first when something isn't saved), and a website
/// without that hook is loaded again. `None` when nothing changed, or the version
/// looks odd (only version characters go into the script).
pub fn version_changed_script(loaded: Option<&str>, now: Option<&str>) -> Option<String> {
    let (loaded, now) = (loaded?, now?);
    if loaded == now
        || now.is_empty()
        || !now.bytes().all(|b| b.is_ascii_alphanumeric() || b".+-_".contains(&b))
    {
        return None;
    }
    Some(format!(
        "if (typeof window.candelaServiceVersion === 'function') window.candelaServiceVersion('{now}'); else location.reload();"
    ))
}

/// The Run entry's argument: started when the user signs in.
pub const AUTOSTART_ARG: &str = "--autostart";
/// Added when the app starts its updated copy in its own place.
pub const AFTER_UPDATE_ARG: &str = "--after-update";

/// How the app was started, from its arguments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Launch {
    /// Stay in the tray: no window until it is asked for.
    pub in_tray: bool,
    /// The sign-in itself: "Window at sign-in" (Settings → System) applies. Not
    /// for the copy an update starts, which takes the place of an app whose
    /// window was closed: that setting would open the window after every update
    /// installed in the background.
    pub at_sign_in: bool,
}

/// Reads [`Launch`] from the program's arguments (without its own name).
pub fn launch<S: AsRef<str>>(args: impl IntoIterator<Item = S>) -> Launch {
    let (mut autostart, mut after_update) = (false, false);
    for arg in args {
        autostart |= arg.as_ref() == AUTOSTART_ARG;
        after_update |= arg.as_ref() == AFTER_UPDATE_ARG;
    }
    Launch {
        in_tray: autostart || after_update,
        at_sign_in: autostart && !after_update,
    }
}

/// The arguments the app starts its updated copy with: in the tray like a start
/// at sign-in (the service may still be on its way up), but not one.
pub const RELAUNCH_ARGS: [&str; 2] = [AUTOSTART_ARG, AFTER_UPDATE_ARG];

#[cfg(test)]
mod tests {
    use super::*;

    /// While a screen's memory is written, Restart says so and gives the advice to end
    /// the service only once the service no longer waits for the write; it goes on
    /// waiting after the advice either way.
    #[test]
    fn restart_advises_task_manager_only_once_no_write_is_waited_for() {
        use crate::api::parse_stopping;
        use serde_json::json;
        let stop = Duration::from_secs(30);
        let plain = restart_wait(parse_stopping(&json!({ "ok": true })), stop);
        assert_eq!(plain, RestartWait { writing: None, advice_after: stop, give_up_after: stop + RESTART_GIVE_UP });
        assert_eq!(parse_stopping(&json!({ "ok": true, "flash_busy": false, "flash_wait_s": 0 })), Stopping::default());
        let writing = restart_wait(parse_stopping(&json!({ "ok": true, "flash_busy": true, "flash_wait_s": 300 })), stop);
        assert_eq!(writing.writing, Some(Duration::from_secs(300)));
        assert_eq!(writing.advice_after, Duration::from_secs(330));
        assert_eq!(writing.give_up_after, writing.advice_after + RESTART_GIVE_UP);
    }

    #[test]
    fn a_service_that_ended_at_sign_in_is_told() {
        assert!(start_failed_quietly(true, true), "still starting at sign-in");
        assert!(!start_failed_quietly(true, false), "ended at sign-in");
        assert!(!start_failed_quietly(false, true) && !start_failed_quietly(false, false));
    }

    #[test]
    fn the_copy_an_update_starts_stays_in_the_tray() {
        // The window opens: started by hand.
        assert_eq!(launch([] as [&str; 0]), Launch { in_tray: false, at_sign_in: false });
        // The Run entry: in the tray, and "Window at sign-in" applies.
        assert_eq!(launch(["--autostart"]), Launch { in_tray: true, at_sign_in: true });
        // After an update: in the tray whatever that setting says.
        assert_eq!(launch(RELAUNCH_ARGS), Launch { in_tray: true, at_sign_in: false });
        assert_eq!(launch(["--after-update"]), Launch { in_tray: true, at_sign_in: false });
        assert_eq!(launch(["--other"]), Launch { in_tray: false, at_sign_in: false });
    }

    fn status(brightness: f32) -> Status {
        Status {
            version: "0.1.2".into(),
            brightness,
            active_profile: "Default".into(),
            open_window: false,
            alerts: Default::default(),
            notices: Vec::new(),
            tray: Default::default(),
        }
    }

    fn profiles() -> Profiles {
        Profiles {
            active: "Gaming".into(),
            names: vec!["Default".into(), "Gaming".into()],
            auto: false,
        }
    }

    #[test]
    fn the_lighting_switch_turns_off_what_is_lit_and_on_what_is_dark() {
        assert!(!lighting_turns_on(0.6));
        assert!(lighting_turns_on(0.0));
    }

    #[test]
    fn checkbox_needs_both_parts() {
        let a = |service, app| Autostart { service, app };
        assert!(a(ServiceAutostart::Task, true).enabled());
        assert!(a(ServiceAutostart::RunKey, true).enabled());
        assert!(!a(ServiceAutostart::Task, false).enabled());
        assert!(!a(ServiceAutostart::Off, true).enabled());
    }

    const JO: &str = "S-1-5-21-1-2-3-1001";
    const SAM: &str = "S-1-5-21-1-2-3-1002";

    fn readable(on: bool, account: &str) -> TaskSeen {
        TaskSeen::Readable {
            on,
            account: Some(account.to_string()),
        }
    }

    /// How the service starts for Jo, from Jo's own task and the one older
    /// versions made (as the Task Scheduler shows them to Jo) and the Run entry.
    fn service_for_jo(own: TaskSeen, legacy: TaskSeen, run_entry: bool) -> ServiceAutostart {
        let task = account_task(&own, &legacy, Some(JO)).map(|which| match which {
            WhichTask::Own => own.on(),
            WhichTask::Legacy => legacy.on(),
        });
        service_autostart(task, run_entry)
    }

    #[test]
    fn turning_autostart_on() {
        let a = |service, app| Autostart { service, app };
        // Nothing set up: the elevated install, then the app's entry for this user.
        assert_eq!(
            autostart_plan(a(ServiceAutostart::Off, false), true),
            [Step::InstallElevated, Step::RegisterApp]
        );
        // Updated from a version without the app: the task exists, no prompt needed.
        assert_eq!(
            autostart_plan(a(ServiceAutostart::Task, false), true),
            [Step::RegisterApp]
        );
        assert_eq!(
            autostart_plan(a(ServiceAutostart::RunKey, false), true),
            [Step::RegisterApp]
        );
        // Candela installed for all users, where Sam set it up with an older
        // version: Sam's task isn't Jo's, so Jo gets a task of Jo's own.
        let jo = service_for_jo(TaskSeen::Missing, readable(true, SAM), false);
        assert_eq!(jo, ServiceAutostart::Off);
        assert_eq!(
            autostart_plan(a(jo, false), true),
            [Step::InstallElevated, Step::RegisterApp]
        );
        // Jo's own task from an older version still counts as Jo's.
        let jo = service_for_jo(TaskSeen::Missing, readable(true, JO), false);
        assert_eq!(autostart_plan(a(jo, true), true), [Step::RegisterApp]);
    }

    #[test]
    fn turning_autostart_off() {
        let a = |service, app| Autostart { service, app };
        assert_eq!(
            autostart_plan(a(ServiceAutostart::Task, true), false),
            [Step::UninstallElevated, Step::UnregisterApp]
        );
        assert_eq!(
            autostart_plan(a(ServiceAutostart::RunKey, true), false),
            [Step::RemoveServiceRunKey, Step::UnregisterApp]
        );
        assert_eq!(
            autostart_plan(a(ServiceAutostart::Off, true), false),
            [Step::UnregisterApp]
        );
        assert_eq!(
            autostart_plan(a(ServiceAutostart::RunKey, false), false),
            [Step::RemoveServiceRunKey]
        );
        // Jo's task from an older version goes like Jo's own (`uninstall` removes
        // both); another account's task leaves only the Run entry to remove.
        let jo = service_for_jo(TaskSeen::Missing, readable(true, JO), false);
        assert_eq!(
            autostart_plan(a(jo, true), false),
            [Step::UninstallElevated, Step::UnregisterApp]
        );
        let jo = service_for_jo(TaskSeen::Missing, readable(true, SAM), true);
        assert_eq!(
            autostart_plan(a(jo, false), false),
            [Step::RemoveServiceRunKey]
        );
    }

    #[test]
    fn the_accounts_own_task_comes_first() {
        // Jo's own task counts, whatever the one older versions made is.
        for legacy in [TaskSeen::Missing, TaskSeen::Unreadable, readable(true, SAM)] {
            assert_eq!(account_task(&readable(false, JO), &legacy, Some(JO)), Some(WhichTask::Own));
            assert_eq!(account_task(&TaskSeen::Unreadable, &legacy, Some(JO)), Some(WhichTask::Own));
        }
        assert_eq!(account_task(&TaskSeen::Missing, &TaskSeen::Missing, Some(JO)), None);
        // The one older versions made: Jo's, another account's, or can't be told.
        assert_eq!(account_task(&TaskSeen::Missing, &readable(true, JO), Some(JO)), Some(WhichTask::Legacy));
        assert_eq!(account_task(&TaskSeen::Missing, &readable(true, SAM), Some(JO)), None);
        assert_eq!(account_task(&TaskSeen::Missing, &TaskSeen::Unreadable, Some(JO)), Some(WhichTask::Legacy));
        let nobody = TaskSeen::Readable { on: true, account: None };
        assert_eq!(account_task(&TaskSeen::Missing, &nobody, Some(JO)), Some(WhichTask::Legacy));
        // A turned-off task starts nothing; an unreadable one is assumed on.
        assert!(!readable(false, JO).on() && TaskSeen::Unreadable.on() && !TaskSeen::Missing.on());
        assert_eq!(service_for_jo(readable(false, JO), TaskSeen::Missing, true), ServiceAutostart::RunKey);
    }

    #[test]
    fn the_task_of_older_versions_is_ours_only_when_it_can_be_told() {
        assert!(legacy_is_ours(Some(JO), Some(JO)));
        assert!(legacy_is_ours(Some(" s-1-5-21-1-2-3-1001 "), Some(JO)), "case and spaces don't matter");
        assert!(!legacy_is_ours(Some(SAM), Some(JO)));
        // Without this account's own identifier it can't be told: ours.
        assert!(legacy_is_ours(Some(SAM), None));
        assert!(legacy_is_ours(None, Some(JO)));
        // A name goes by login_task.rs: an account that surely isn't this one.
        assert!(!legacy_is_ours(Some(r"NO-SUCH-PC-7F3A\no-such-user-7f3a"), Some(JO)));
    }

    #[test]
    fn menu_while_running() {
        let service = ServiceView {
            status: Some(status(0.8)),
            profiles: Some(profiles()),
            busy: None,
            windows: None,
            tray: None,
        };
        let auto = Autostart {
            service: ServiceAutostart::Task,
            app: true,
        };
        let v = menu_view(&service, Some(auto), false, Lang::En);
        assert_eq!(v.lighting, Some(true));
        assert_eq!(
            v.profiles,
            [("Default".to_string(), false), ("Gaming".to_string(), true)]
        );
        assert!(v.profiles_enabled && v.autostart_checked && v.autostart_enabled);
        assert_eq!(v.service_text, "Restart Candela Service");
        assert!(v.service_enabled && v.quit_all_enabled);
        assert_eq!(tooltip(&service, Lang::En), "Candela");

        let dark = ServiceView {
            status: Some(status(0.0)),
            ..service.clone()
        };
        assert_eq!(menu_view(&dark, Some(auto), false, Lang::En).lighting, Some(false));
        // While the checkbox's change runs, it can't be clicked again.
        assert!(!menu_view(&service, Some(auto), true, Lang::En).autostart_enabled);
        // Unknown autostart state (not read yet): unchecked and disabled.
        let v = menu_view(&service, None, false, Lang::En);
        assert!(!v.autostart_checked && !v.autostart_enabled);
    }

    #[test]
    fn menu_while_stopped_or_busy() {
        let stopped = ServiceView::default();
        let v = menu_view(&stopped, Some(Autostart::default()), false, Lang::En);
        assert_eq!(v.lighting, None);
        assert!(v.profiles.is_empty() && !v.profiles_enabled);
        assert_eq!(v.service_text, "Start Candela Service");
        assert!(v.service_enabled && !v.quit_all_enabled);
        assert_eq!(tooltip(&stopped, Lang::En), "Candela – Candela Service isn't running");

        let restarting = ServiceView {
            status: Some(status(1.0)),
            profiles: Some(profiles()),
            busy: Some(Busy::Restarting),
            windows: None,
            tray: None,
        };
        let v = menu_view(&restarting, None, false, Lang::En);
        assert_eq!(v.lighting, None);
        assert!(!v.profiles_enabled && !v.service_enabled && !v.quit_all_enabled);
        assert_eq!(v.service_text, "Restarting…");
        assert_eq!(tooltip(&restarting, Lang::En), "Candela – restarting");
    }

    #[test]
    fn the_menu_speaks_the_websites_language() {
        let mut service = ServiceView {
            status: Some(status(1.0)),
            ..ServiceView::default()
        };
        let texts = |service: &ServiceView, lang| (menu_view(service, None, false, lang).service_text, tooltip(service, lang));
        assert_eq!(texts(&service, Lang::De), ("Candela-Dienst neu starten", "Candela".into()));
        service.busy = Some(Busy::Restarting);
        assert_eq!(texts(&service, Lang::De), ("Wird neu gestartet…", "Candela – wird neu gestartet".into()));
        assert_eq!(texts(&service, Lang::Fr), ("Redémarrage…", "Candela – redémarrage".into()));
        // While none answers, too.
        let stopped = ServiceView::default();
        assert_eq!(texts(&stopped, Lang::Pt), ("Iniciar o serviço do Candela", "Candela – O serviço do Candela não está em execução".into()));
        // Another language is another menu, whatever else stays the same.
        assert_ne!(menu_view(&stopped, None, false, Lang::En), menu_view(&stopped, None, false, Lang::Es));
    }

    #[test]
    fn a_countdown_to_a_shutdown_can_be_cancelled_from_the_menu() {
        use crate::api::Alerts;
        let calm = ServiceView {
            status: Some(status(1.0)),
            profiles: Some(profiles()),
            busy: None,
            windows: None,
            tray: None,
        };
        assert_eq!(menu_view(&calm, None, false, Lang::En).cancel, None);
        let mut alerting = calm.clone();
        alerting.status.as_mut().unwrap().alerts = Alerts {
            language: Some(Lang::En),
            on: vec!["Pump stopped".into()],
            active: Vec::new(),
            ended: Vec::new(),
            countdown: None,
        };
        assert_eq!(tooltip(&alerting, Lang::En), "Candela – alert: Pump stopped");
        assert!(!countdown_started(&calm, &alerting));
        let mut counting = alerting.clone();
        counting.status.as_mut().unwrap().alerts.countdown = Some(Countdown {
            alert: "Pump stopped".into(),
            sleep: false,
            left_s: 75,
        });
        assert_eq!(menu_view(&counting, None, false, Lang::En).cancel.as_deref(), Some("Cancel the shutdown (1:15)"));
        assert_eq!(tooltip(&counting, Lang::En), "Candela – the PC shuts down in 1:15: Pump stopped");
        // The window opens once, when the countdown starts (or the app finds one).
        assert!(countdown_started(&alerting, &counting));
        assert!(countdown_started(&ServiceView::default(), &counting));
        assert!(!countdown_started(&counting, &counting));
        let mut sleeping = counting.clone();
        sleeping.status.as_mut().unwrap().alerts.countdown.as_mut().unwrap().sleep = true;
        assert_eq!(menu_view(&sleeping, None, false, Lang::En).cancel.as_deref(), Some("Cancel the sleep (1:15)"));
        // Two alerts that notify.
        alerting.status.as_mut().unwrap().alerts.on.push("Coolant".into());
        assert_eq!(tooltip(&alerting, Lang::En), "Candela – 2 alerts are on");
        assert_eq!(tooltip(&alerting, Lang::De), "Candela – 2 Warnungen aktiv");
        // While the service restarts, nothing to cancel there.
        let restarting = ServiceView {
            busy: Some(Busy::Restarting),
            ..counting
        };
        assert_eq!(menu_view(&restarting, None, false, Lang::En).cancel, None);
    }

    #[test]
    fn the_icon_says_that_the_lights_are_off_or_an_alert_is_on() {
        let view = |status| ServiceView { status, ..ServiceView::default() };
        assert_eq!(icon_look(&view(Some(status(0.4)))), Look::default());
        assert_eq!(icon_look(&view(None)), Look { grey: true, dot: false });
        let mut off = view(Some(status(0.0)));
        assert_eq!((icon_look(&off), tooltip(&off, Lang::En).as_str()), (Look { grey: true, dot: false }, "Candela – lighting off"));
        // An alert says more than that.
        off.status.as_mut().unwrap().alerts.on.push("Pump stopped".into());
        assert_eq!((icon_look(&off), tooltip(&off, Lang::En).as_str()), (Look { grey: true, dot: true }, "Candela – alert: Pump stopped"));
        // While the app restarts the service, no flash of grey.
        assert_eq!(icon_look(&ServiceView { busy: Some(Busy::Restarting), ..ServiceView::default() }), Look::default());
    }

    #[test]
    fn temperatures_in_the_tooltip_and_as_the_icon() {
        let mut running = status(1.0);
        running.tray = crate::api::TrayWanted { temps: true, icon: true };
        let tray = TrayValues {
            lines: vec!["CPU 54 °C".into(), "GPU 61 °C".into()],
            icon: Some("54".into()),
            icon_line: Some("CPU 54 °C".into()),
        };
        let service = ServiceView {
            status: Some(running.clone()),
            tray: Some(tray.clone()),
            ..ServiceView::default()
        };
        assert_eq!(tooltip(&service, Lang::En), "Candela\nCPU 54 °C\nGPU 61 °C");
        assert_eq!(icon_text(&service), Some("54"));
        // The icon's value alone: the tooltip says what it is.
        let icon_only = ServiceView {
            tray: Some(TrayValues { lines: Vec::new(), ..tray.clone() }),
            ..service.clone()
        };
        assert_eq!(tooltip(&icon_only, Lang::En), "Candela\nCPU 54 °C");
        // As many lines as Windows shows (127 characters).
        let many = ServiceView {
            tray: Some(TrayValues { lines: vec!["Sensor with a long name 100.0 °C".into(); 6], ..tray.clone() }),
            ..service.clone()
        };
        let text = tooltip(&many, Lang::En);
        assert!(text.encode_utf16().count() <= 127 && text.lines().count() == 4, "{text:?}");
        // Not while the service is down, busy, or drawing no value.
        let busy = ServiceView { busy: Some(Busy::Restarting), ..service.clone() };
        assert_eq!(tooltip(&busy, Lang::En), "Candela – restarting");
        assert_eq!(icon_text(&busy), None);
        running.tray.icon = false;
        assert_eq!(icon_text(&ServiceView { status: Some(running), ..service.clone() }), None);
        assert_eq!(icon_text(&ServiceView { status: None, ..service }), None);
    }

    #[test]
    fn the_window_reloads_for_another_service_version() {
        assert_eq!(version_changed_script(Some("0.1.17"), Some("0.1.17")), None);
        assert_eq!(version_changed_script(None, Some("0.1.18")), None, "no website loaded yet");
        assert_eq!(version_changed_script(Some("0.1.17"), None), None, "the service doesn't answer");
        let s = version_changed_script(Some("0.1.17"), Some("0.1.18-nightly.20261211")).unwrap();
        assert!(s.contains("window.candelaServiceVersion('0.1.18-nightly.20261211')") && s.contains("location.reload()"));
        assert_eq!(version_changed_script(Some("0.1.17"), Some("1');alert(1);('")), None);
    }
}
