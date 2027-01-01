//! Which running programs Setup and the uninstaller may stop before Candela's files
//! are replaced or removed (`win/procs.rs` does the stopping): the rules, as plain
//! functions, so they are tested on every platform.

use crate::folder;
use crate::http::Writing;
use std::time::Duration;

/// How long the service's stop waits at most for a screen's memory being written
/// (`lcd::FLASH_WAIT` in the service), for versions whose answer doesn't say.
const FLASH_WAIT: Duration = Duration::from_secs(300);

/// How long the stop of a service waits for a screen's memory first, as Setup waits
/// too: what its answer to the stop says (`answered`), else the longest when it said
/// a write runs when asked just before (`writing`). `None`: nothing is written.
pub fn flash_wait(writing: Option<Writing>, answered: Option<Duration>) -> Option<Duration> {
    answered.or(writing.is_some_and(|w| w.memory).then_some(FLASH_WAIT))
}

/// Whether Setup or the uninstaller must leave the services that `writing` describes
/// as they are (none of them stopped, nothing changed): one writes a manufacturer's
/// package's firmware, which may take half an hour and must not be cut off. A
/// screen's memory is waited for instead ([`flash_wait`]); an older service that
/// doesn't say is stopped as before.
pub fn refuses(writing: &[Option<Writing>]) -> bool {
    writing.iter().flatten().any(|w| w.firmware)
}

/// Whether the program in file `path` (when Windows shows it) runs from `dir`.
fn runs_from(path: Option<&str>, dir: &str) -> bool {
    path.and_then(folder::parent)
        .is_some_and(|d| folder::same(&d, dir))
}

/// Program file `path` as folder `dir` names it, when it is right in that folder by its
/// short name `short` (`C:\PROGRA~1\Candela`): Windows shows a program's file the way it
/// was started.
pub fn by_long_name(path: &str, short: Option<&str>, dir: &str) -> String {
    match (folder::parent(path), short) {
        (Some(d), Some(short)) if folder::same(&d, short) => {
            let name = path.rsplit(['\\', '/']).next().unwrap_or_default();
            folder::join(dir, name)
        }
        _ => path.to_string(),
    }
}

/// Whether process `pid` may be ended as "whatever still runs from the folder":
/// its file is in `dir`, and it is neither this process (`me`) nor another run of
/// this program's own file (`own_exe`). The uninstaller for all users is two
/// processes of `uninstall.exe` in the program folder: the one the user started,
/// and the one it starts with administrator rights and waits for. The second
/// stops Candela and must leave the first alone, which still has to report the
/// result and remove the settings.
pub fn may_end(pid: u32, path: Option<&str>, dir: &str, me: u32, own_exe: Option<&str>) -> bool {
    pid != me
        && runs_from(path, dir)
        && !path
            .zip(own_exe)
            .is_some_and(|(path, own)| folder::same(path, own))
}

/// Whether a running `candela.exe` may be asked to stop (`POST /api/shutdown`): one
/// running from `dir`; or one whose file Windows doesn't show, when it runs in
/// this Windows session (`same_session`: this account's own service started with
/// administrator rights can be like that) or Setup works for all users with
/// administrator rights (`elevated`). Without those rights, a service whose file
/// isn't shown in another session is another account's Candela, which is none of
/// this account's business.
pub fn may_ask(path: Option<&str>, dir: &str, same_session: bool, elevated: bool) -> bool {
    match path {
        Some(_) => runs_from(path, dir),
        None => same_session || elevated,
    }
}

/// How long the uninstaller waits for Candela's emergency service to hand the fans back
/// after a service it had to end by force (its rescue takes 90 seconds at most).
pub const RESCUE_WAIT: Duration = Duration::from_secs(95);

/// What the last step of a stop ends (whatever still runs from the folder), in turn.
#[derive(Debug, PartialEq, Eq)]
pub struct Sweep<T> {
    /// Ended at once, with the emergency service standing down.
    pub first: Vec<T>,
    /// The services still running, ended with the emergency service let go of its
    /// mark: it does its rescue, and the fans go back to the board.
    pub services: Vec<T>,
    /// Waited for up to [`RESCUE_WAIT`] (the emergency service ends after its rescue,
    /// the process for NVIDIA's I²C calls with its service), then ended.
    pub after_rescue: Vec<T>,
}

/// Splits what still runs from the folder: each `(item, candela, service)`, where
/// `candela` is a `candela.exe` and `service` one that listens as Candela's service
/// (it didn't stop when asked, or couldn't be asked: another account's token).
/// Only for the uninstaller (`removing`): Setup replaces the files and starts
/// Candela again, which takes the fans itself, so a rescue there would only run them
/// at full speed in the middle of an update.
pub fn sweep<T>(rest: Vec<(T, bool, bool)>, removing: bool) -> Sweep<T> {
    let mut out = Sweep { first: Vec::new(), services: Vec::new(), after_rescue: Vec::new() };
    let forced = removing && rest.iter().any(|(_, _, service)| *service);
    for (item, candela, service) in rest {
        match (forced, candela, service) {
            (true, true, true) => out.services.push(item),
            (true, true, false) => out.after_rescue.push(item),
            _ => out.first.push(item),
        }
    }
    out
}

/// How Setup starts the tray app when it is done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Restart {
    No,
    /// With its window, as a start from the Start menu.
    Open,
    /// In the tray only, with the window closed (`--autostart --after-update`).
    InTray,
}

/// How Setup starts Candela at its end. `worked`: the files are in place; `ran`:
/// Candela ran from the folder before Setup stopped it; `open`: it is to be opened
/// (no `--no-start`, the window's box ticked); `no_start`: `--no-start`. After a
/// failure the old version is started again where it ran, whatever `--no-start`
/// says, so its fan curves and alerts don't wait for the next sign-in; a run that
/// worked keeps to `--no-start`, and the window's box unticked still starts the
/// Candela that ran, in the tray.
pub fn restart(worked: bool, ran: bool, open: bool, no_start: bool) -> Restart {
    match (worked, ran) {
        (false, true) => Restart::InTray,
        (false, false) => Restart::No,
        (true, _) if open => Restart::Open,
        (true, true) if !no_start => Restart::InTray,
        (true, _) => Restart::No,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIR: &str = r"C:\Program Files\Candela";

    #[test]
    fn a_program_started_by_the_folders_short_name_runs_from_it() {
        const SHORT: Option<&str> = Some(r"C:\PROGRA~1\Candela");
        let service = by_long_name(r"C:\Progra~1\Candela\candela.exe", SHORT, DIR);
        assert_eq!(service, r"C:\Program Files\Candela\candela.exe");
        assert!(may_ask(Some(&service), DIR, false, true) && may_end(11, Some(&service), DIR, 20, None));
        // Any other stays as Windows shows it.
        for other in [r"C:\Progra~1\Candela\bin\x.exe", r"C:\PROGRA~2\Candela\candela.exe", r"\\server\a~1\candela.exe", "x"] {
            assert_eq!(by_long_name(other, SHORT, DIR), other);
        }
        assert_eq!(by_long_name(r"C:\Progra~1\Candela\candela.exe", None, DIR), r"C:\Progra~1\Candela\candela.exe");
    }

    #[test]
    fn setup_waits_as_long_as_the_service_waits_for_a_screens_memory() {
        let answered = Some(Duration::from_secs(240));
        let (busy, idle) = (Some(Writing { memory: true, firmware: false }), Some(Writing::default()));
        assert_eq!(flash_wait(busy, answered), answered, "the service's own answer");
        assert_eq!(flash_wait(idle, answered), answered, "a write that began between the two");
        assert_eq!(flash_wait(busy, None), Some(FLASH_WAIT), "an older version");
        assert_eq!(flash_wait(idle, None), None);
        assert_eq!(flash_wait(None, None), None, "no answer: as before");
    }

    #[test]
    fn nothing_is_stopped_while_a_packages_firmware_is_written() {
        let package = Some(Writing { memory: true, firmware: true });
        let screen = Some(Writing { memory: true, firmware: false });
        assert!(refuses(&[package]));
        assert!(refuses(&[None, screen, package]), "any one of the services");
        assert!(!refuses(&[screen]), "a screen's memory is waited for");
        assert!(!refuses(&[None, Some(Writing::default())]), "an older service, or nothing written");
        assert!(!refuses(&[]));
    }

    #[test]
    fn the_uninstallers_own_processes_are_not_ended() {
        let own = r"C:\Program Files\Candela\uninstall.exe";
        // The part with administrator rights (process 20) sees the one that started
        // it (process 10), running from the same file in the folder.
        assert!(!may_end(10, Some(r"c:\program files\candela\UNINSTALL.EXE"), DIR, 20, Some(own)));
        assert!(!may_end(20, Some(own), DIR, 20, Some(own)));
        // Candela's programs in the folder are ended.
        assert!(may_end(11, Some(r"C:\Program Files\Candela\candela.exe"), DIR, 20, Some(own)));
        assert!(may_end(12, Some(r"C:\Program Files\Candela\candela-app.exe"), DIR, 20, Some(own)));
        // Setup itself runs from elsewhere: every program in the folder is ended,
        // an uninstaller left running there too.
        let setup = r"C:\Users\Jo\Downloads\Candela-Setup.exe";
        assert!(may_end(10, Some(own), DIR, 20, Some(setup)));
        assert!(may_end(10, Some(own), DIR, 20, None));
        // Programs elsewhere, or whose file isn't shown, never.
        assert!(!may_end(13, Some(r"D:\Candela\candela.exe"), DIR, 20, Some(own)));
        assert!(!may_end(14, Some(r"C:\Program Files\Candela\bin\x.exe"), DIR, 20, Some(own)));
        assert!(!may_end(15, None, DIR, 20, Some(own)));
    }

    #[test]
    fn other_accounts_services_are_not_asked_to_stop_without_administrator_rights() {
        // Its file is shown: only by the folder.
        assert!(may_ask(Some(r"C:\Program Files\Candela\candela.exe"), DIR, false, false));
        assert!(!may_ask(Some(r"D:\Candela\candela.exe"), DIR, true, true));
        // Not shown: this session's (the account's own, with administrator rights)…
        assert!(may_ask(None, DIR, true, false));
        // …but not another session's, which is another account's Candela…
        assert!(!may_ask(None, DIR, false, false));
        // …unless Setup works for all users with administrator rights.
        assert!(may_ask(None, DIR, false, true));
    }

    #[test]
    fn a_failed_copy_starts_the_candela_that_ran_again() {
        for (open, no_start) in [(true, false), (false, false), (false, true)] {
            assert_eq!(restart(false, true, open, no_start), Restart::InTray, "{open} {no_start}");
            assert_eq!(restart(false, false, open, no_start), Restart::No, "{open} {no_start}");
        }
        // A run that worked: as asked, and with --no-start nothing.
        assert_eq!(restart(true, false, true, false), Restart::Open);
        assert_eq!(restart(true, true, true, false), Restart::Open);
        assert_eq!(restart(true, true, false, true), Restart::No);
        assert_eq!(restart(true, false, false, true), Restart::No);
        // The window's box unticked: the Candela that ran comes back in the tray.
        assert_eq!(restart(true, true, false, false), Restart::InTray);
        assert_eq!(restart(true, false, false, false), Restart::No);
    }

    #[test]
    fn a_service_ended_by_force_at_an_uninstall_leaves_the_rescue_to_the_emergency_service() {
        // (name, candela.exe, a service that still runs)
        let rest = || vec![("candelaw", false, false), ("service", true, true), ("guard", true, false), ("card-bus", true, false)];
        let s = sweep(rest(), true);
        assert_eq!((s.first, s.services, s.after_rescue), (vec!["candelaw"], vec!["service"], vec!["guard", "card-bus"]));
        // Setup replacing the files: everything at once, with the emergency service standing down.
        let s = sweep(rest(), false);
        assert_eq!((s.first.len(), s.services.len(), s.after_rescue.len()), (4, 0, 0));
        // Every service stopped when asked: nothing to rescue.
        let s = sweep(vec![("candelaw", false, false), ("guard", true, false)], true);
        assert_eq!((s.first.len(), s.services.len(), s.after_rescue.len()), (2, 0, 0));
    }
}
