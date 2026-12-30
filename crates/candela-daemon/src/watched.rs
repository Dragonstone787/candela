//! Windows: that somebody starts the service again after a crash, or after the emergency
//! service ended it because it stood still. `candelaw` does that for the service it
//! starts at sign-in (`bin/candelaw.rs`); one that an update's helper, Setup or
//! `candela open` started has nobody until the next sign-in. So a service without a
//! window that finds no watcher starts one for itself: `candelaw --watch-service <its
//! process id> <its arguments>`. Not while its version is still being tried after an
//! update: the helper watches it then, and puts the old version back should it crash.

use crate::state::AppState;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

/// `candelaw`'s word for a service that runs already (`bin/candelaw.rs` has the same).
const WATCH_ARG: &str = "--watch-service";
/// The process id of the `candelaw` that started the service, and a copy of it in every
/// program the service starts (`bin/candelaw.rs` has the same name).
const WATCHER_ENV: &str = "CANDELA_WATCHER";

/// Whether `candelaw` watches this service: the one that says it started it still runs.
/// (An update's helper has its old service's word, whose watcher ended with that one.)
fn watched(said: Option<&str>, runs: impl Fn(u32) -> bool) -> bool {
    said.and_then(|pid| pid.parse().ok()).is_some_and(runs)
}

/// Starts a watcher once this run has settled, if there is none (`background`: the
/// service runs without a window; one in a terminal is its user's to start again).
pub fn ensure(state: Arc<AppState>, background: bool) {
    if !cfg!(windows) || !background {
        return;
    }
    let spawned = std::thread::Builder::new().name("watched".into()).spawn(move || {
        // (An update's trial lasts a minute at most.)
        loop {
            std::thread::sleep(Duration::from_secs(2));
            if state.shutdown.load(Ordering::SeqCst) {
                return;
            }
            if !crate::update::trial_pending() {
                break;
            }
        }
        if watched(std::env::var(WATCHER_ENV).ok().as_deref(), is_candelaw) {
            return;
        }
        match start() {
            Ok(pid) => tracing::info!("nobody watched Candela for crashes: candelaw does now (process {pid})"),
            Err(e) => tracing::warn!("nobody starts Candela again after a crash: candelaw can't be started: {e}"),
        }
    });
    if let Err(e) = spawned {
        tracing::warn!("whether Candela is watched for crashes can't be checked: {e}");
    }
}

/// Whether process `pid` runs and is `candelaw` (its number may be another's by now).
fn is_candelaw(pid: u32) -> bool {
    #[cfg(windows)]
    {
        crate::update::process_alive(pid)
            && crate::program_icons::process_file(pid)
                .and_then(|file| file.file_name().map(|name| name.eq_ignore_ascii_case("candelaw.exe")))
                .unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        false
    }
}

/// Starts `candelaw` for this process.
fn start() -> std::io::Result<u32> {
    let mut cmd = std::process::Command::new(std::env::current_exe()?.with_file_name("candelaw.exe"));
    cmd.arg(WATCH_ARG).arg(std::process::id().to_string()).args(crate::update::service_args());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP
        cmd.creation_flags(0x0800_0000 | 0x0000_0200);
    }
    cmd.spawn().map(|child| child.id())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_service_is_watched_while_the_candelaw_that_started_it_runs() {
        assert!(watched(Some("42"), |pid| pid == 42));
        assert!(!watched(Some("42"), |_| false), "an old service's watcher, gone with it");
        assert!(!watched(None, |_| true), "started by something else");
        assert!(!watched(Some("x"), |_| true));
    }
}
