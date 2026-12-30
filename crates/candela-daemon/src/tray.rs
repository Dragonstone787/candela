//! Candela's icon in the notification area (the taskbar's ^ menu) belongs to the
//! Candela app (`candela-app.exe`, built from `app/candela-app`): a click opens
//! Candela's window, a right-click its menu. So that the icon is there whenever
//! the service runs, the service starts the app in the tray (`--autostart`: no
//! window) when it starts in the background and the app isn't running in this
//! Windows session, unless the icon is turned off (`tray_icon`, Settings →
//! General). Quitting the app from its menu hides the icon until the service
//! starts again.
//!
//! The service often has administrator rights (its login task); the app must not
//! (its window is a web view, and its icon belongs to the user's normal session).
//! An elevated service therefore has Explorer start the app, which runs it with
//! the signed-in user's normal rights (`elevation::start_unelevated`). While
//! Explorer isn't there yet (right after sign-in) it tries again for a while; it
//! never starts the app with administrator rights.
//!
//! The app looks at the service's state every 10 seconds; when an alert starts or
//! ends the service tells it to look now ([`look`]), so the notification comes with
//! the alert's sound.
//!
//! The app is the only part that shows Windows' notifications, and opens the window
//! when a countdown starts. So when an alert that notifies comes on, or a countdown
//! starts, the service starts the app if it doesn't run ([`for_alert`]): also with
//! the icon turned off, after Quit, or after the app crashed. Its icon then stays
//! until Quit or the next sign-in. One that can't be started isn't tried again for
//! [`AFTER_FAILURE`].

#[cfg(any(windows, test))]
use std::time::{Duration, Instant};

#[cfg(windows)]
pub use imp::{ensure_app, for_alert, look};

/// Elsewhere there is no tray app.
#[cfg(not(windows))]
pub fn ensure_app() {}

#[cfg(not(windows))]
pub fn look() {}

#[cfg(not(windows))]
pub fn for_alert() {}

/// How long the service waits after it couldn't start the app for an alert before
/// it tries again for another one.
#[cfg(any(windows, test))]
pub const AFTER_FAILURE: Duration = Duration::from_secs(30 * 60);

/// The tries to start the app for alerts: one at a time, and none for
/// [`AFTER_FAILURE`] after one that failed.
#[cfg(any(windows, test))]
struct Tries {
    running: bool,
    failed: Option<Instant>,
}

#[cfg(any(windows, test))]
impl Tries {
    const fn new() -> Self {
        Self { running: false, failed: None }
    }

    /// Whether to try now; if so, a try runs until [`Tries::done`].
    fn may_start(&mut self, now: Instant) -> bool {
        let waiting = self.failed.is_some_and(|t| now.saturating_duration_since(t) < AFTER_FAILURE);
        if self.running || waiting {
            return false;
        }
        self.running = true;
        true
    }

    fn done(&mut self, started: bool, now: Instant) {
        self.running = false;
        self.failed = (!started).then_some(now);
    }
}

#[cfg(windows)]
mod imp {
    use std::path::{Path, PathBuf};
    use std::time::Duration;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        EVENT_MODIFY_STATE, OpenEventW, OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE, SetEvent,
    };
    use windows::core::w;

    /// The app's file, next to the service.
    const APP_EXE: &str = "candela-app.exe";
    /// How often, and how far apart, starting the app is tried (Explorer may not
    /// be up yet at sign-in).
    const ATTEMPTS: u32 = 20;
    const RETRY: Duration = Duration::from_secs(3);

    use super::Tries;
    use crate::state::lock;
    use std::sync::Mutex;
    use std::time::Instant;

    static TRIES: Mutex<Tries> = Mutex::new(Tries::new());

    /// Starts the app for an alert unless it runs (see the module's notes).
    pub fn for_alert() {
        if cfg!(test) || app_running() || !lock(&TRIES).may_start(Instant::now()) {
            return;
        }
        let done = |started: bool| lock(&TRIES).done(started, Instant::now());
        let Some(app) = app_path() else {
            done(false);
            return;
        };
        tracing::info!("an alert needs the Candela app: starting it");
        let spawned = std::thread::Builder::new()
            .name("tray-app".into())
            .spawn(move || done(ensure(&app)));
        if let Err(e) = spawned {
            tracing::warn!("cannot start the thread that starts the Candela app: {e}");
            done(false);
        }
    }

    /// Starts the app in the tray unless it already runs, on a thread of its own.
    pub fn ensure_app() {
        let Some(app) = app_path() else {
            tracing::debug!("{APP_EXE} is not next to the service: no icon in the notification area");
            return;
        };
        let spawned = std::thread::Builder::new()
            .name("tray-app".into())
            .spawn(move || {
                ensure(&app);
            });
        if let Err(e) = spawned {
            tracing::warn!("cannot start the thread that brings up the tray icon: {e}");
        }
    }

    fn app_path() -> Option<PathBuf> {
        let app = std::env::current_exe().ok()?.with_file_name(APP_EXE);
        app.is_file().then_some(app)
    }

    /// Whether the app runs now, after starting it if it didn't.
    fn ensure(app: &Path) -> bool {
        // At sign-in the app's own startup entry may be starting it right now.
        std::thread::sleep(RETRY);
        let elevated = crate::winctl::is_admin() == Some(true);
        let mut last_error = None;
        for _ in 0..ATTEMPTS {
            if app_running() {
                return true;
            }
            let started = if elevated {
                crate::elevation::start_unelevated(app, "--autostart")
                    .map_err(|e| format!("through Explorer: {e}"))
            } else {
                crate::winctl::spawn_detached(app, &["--autostart".to_string()])
                    .map_err(|e| e.to_string())
            };
            match started {
                Ok(()) => {
                    // Give it a moment to claim its place before looking again.
                    std::thread::sleep(RETRY);
                    if app_running() {
                        tracing::info!("started the Candela app for the icon in the notification area");
                        return true;
                    }
                }
                Err(e) => last_error = Some(e),
            }
            std::thread::sleep(RETRY);
        }
        tracing::warn!(
            "could not start the Candela app for the icon in the notification area{}",
            last_error.map(|e| format!(": {e}")).unwrap_or_default()
        );
        false
    }

    /// Has the app read the service's state now, if it runs in this Windows session
    /// (it waits for this event: `app/candela-app/src/win/single.rs`). One with more
    /// rights than the service can't be told, and looks a few seconds later.
    pub fn look() {
        if cfg!(test) {
            return;
        }
        // SAFETY: opens, sets and closes a named kernel object.
        unsafe {
            if let Ok(event) = OpenEventW(EVENT_MODIFY_STATE, false, w!("Local\\Candela.App.Look")) {
                let _ = SetEvent(event);
                let _ = CloseHandle(event);
            }
        }
    }

    /// Whether the app runs in this Windows session: it holds this mutex while it
    /// runs (`app/candela-app/src/win/single.rs`).
    fn app_running() -> bool {
        // SAFETY: opens (and closes again) a named kernel object; nothing is waited on.
        unsafe {
            match OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, w!("Local\\Candela.App.Instance")) {
                Ok(handle) => {
                    let _ = CloseHandle(handle);
                    true
                }
                // Present but not ours to open: still running.
                Err(e) => e.code() == windows::Win32::Foundation::E_ACCESSDENIED,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An app that can't be started isn't tried again and again for each alert.
    #[test]
    fn the_app_is_tried_once_at_a_time_and_not_again_soon_after_it_failed() {
        let t0 = Instant::now();
        let mut tries = Tries::new();
        assert!(tries.may_start(t0));
        assert!(!tries.may_start(t0 + Duration::from_secs(5)), "one at a time");
        tries.done(false, t0 + Duration::from_secs(60));
        assert!(!tries.may_start(t0 + Duration::from_secs(60) + AFTER_FAILURE - Duration::from_secs(1)));
        assert!(tries.may_start(t0 + Duration::from_secs(60) + AFTER_FAILURE));
        tries.done(true, t0 + AFTER_FAILURE * 2);
        assert!(tries.may_start(t0 + AFTER_FAILURE * 2));
    }
}
