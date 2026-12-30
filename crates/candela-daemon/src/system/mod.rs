//! Settings → This PC: how Candela starts with Windows ([`autostart`]), the drivers
//! and programs it relies on, with installs from the makers' own installers,
//! which Candela downloads and checks ([`official`]), and winget as the fallback
//! without administrator rights ([`deps`], [`install`]), and the other lighting
//! programs it watches for ([`crate::vendors`]), with what of them starts with
//! Windows ([`crate::vendor_startup`]).
//!
//! What Windows has set up is read each time the page asks (the registry, a few
//! files, the login task; a few milliseconds), except the installed programs,
//! which are kept for [`INSTALLED_TTL`], and winget's version. Nothing here opens
//! a device. The facts behind it, with sources: `docs/research/windows-system.md`
//! and `docs/research/dependency-installers.md`.

pub mod autostart;
pub mod deps;
pub(crate) mod driver;
pub mod install;
pub mod official;
#[cfg(windows)]
mod official_win;
#[cfg(windows)]
pub(crate) mod win;

use crate::state::{AppState, lock};
use crate::vendors::InstalledApp;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long the list of installed programs is reused.
const INSTALLED_TTL: Duration = Duration::from_secs(20);
/// How long winget's version is reused (finding it starts winget).
const WINGET_TTL: Duration = Duration::from_secs(600);

/// Whether winget can install anything, and why not when it is there but can't.
type WingetState = (bool, Option<String>);

/// The System page's state in the service.
#[derive(Default)]
pub struct SystemService {
    pub jobs: Arc<install::Jobs>,
    /// Held while starting with Windows changes (one change at a time).
    pub autostart: Mutex<()>,
    /// The other lighting programs' start with Windows (`vendor_startup.rs`).
    pub startups: crate::vendor_startup::Startups,
    installed: Mutex<Option<(Instant, Vec<InstalledApp>)>>,
    winget: Mutex<Option<(Instant, WingetState)>>,
}

impl SystemService {
    /// The "Installed apps" entries (`None` where they can't be read).
    pub(crate) fn installed_apps(&self) -> Option<Vec<InstalledApp>> {
        #[cfg(windows)]
        {
            let mut cache = lock(&self.installed);
            if let Some((at, list)) = cache.as_ref()
                && at.elapsed() < INSTALLED_TTL
            {
                return Some(list.clone());
            }
            let list = win::installed_apps();
            *cache = Some((Instant::now(), list.clone()));
            Some(list)
        }
        #[cfg(not(windows))]
        {
            let _ = (&self.installed, INSTALLED_TTL);
            None
        }
    }

    /// Forgets the installed programs, after an install changed them.
    pub fn forget_installed(&self) {
        *lock(&self.installed) = None;
    }

    /// Whether winget is there and new enough to install anything (Windows): an
    /// unknown version counts as new enough. The note says why not otherwise.
    /// While Candela has administrator rights (`elevated`) winget isn't even
    /// looked for: finding its version starts it, and it would run with them (the
    /// makers' own installers are used then).
    pub fn winget(&self, elevated: bool) -> WingetState {
        if elevated {
            return (false, Some(install::ELEVATED.to_string()));
        }
        #[cfg(windows)]
        {
            let mut cache = lock(&self.winget);
            if let Some((at, state)) = cache.as_ref()
                && at.elapsed() < WINGET_TTL
            {
                return state.clone();
            }
            let state = match win::winget() {
                None => (false, None),
                Some(exe) => match win::winget_version(&exe) {
                    Some(v) if deps::version_below(&v, &deps::WINGET_MIN) == Some(true) => (
                        false,
                        Some(format!(
                            "winget {v} is too old to install anything (Microsoft retired the servers \
                             older versions use): update App Installer from the Microsoft Store."
                        )),
                    ),
                    _ => (true, None),
                },
            };
            *cache = Some((Instant::now(), state.clone()));
            state
        }
        #[cfg(not(windows))]
        {
            let _ = (&self.winget, WINGET_TTL, deps::WINGET_MIN);
            (false, None)
        }
    }
}

/// Everything the System page shows (see "System" in `docs/develop/api/system.md`).
pub fn view(state: &AppState) -> Value {
    let probe = deps::probe(state);
    let mut list = deps::evaluate(&probe);
    for d in &mut list {
        d.job = state.system.jobs.view(d.id);
    }
    let running = crate::vendors::running(&state.game_ctx.processes);
    let installed = state.system.installed_apps();
    let mut programs = crate::vendors::watched(&running, installed.as_deref());
    {
        let cfg = lock(&state.config);
        programs.retain(|p| crate::vendors::matters(p.app, &cfg, &state.overrides));
    }
    // Each program with its autostart entries (see `vendor_startup.rs`).
    let apps: Vec<&str> = programs.iter().map(|p| p.app).collect();
    let mut startups = crate::vendor_startup::views(state, &apps);
    let programs: Vec<Value> = programs
        .iter()
        .map(|p| {
            let mut v = json!(p);
            if let Some(obj) = v.as_object_mut() {
                obj.insert("autostart".into(), startups.remove(p.app).unwrap_or(Value::Null));
                obj.insert("keep_stopped".into(), crate::vendor_startup::keep_stopped::view(state, p.app));
            }
            v
        })
        .collect();
    json!({
        "platform": std::env::consts::OS,
        "admin": probe.admin,
        "winget": cfg!(windows).then_some(probe.winget),
        "winget_note": probe.winget_note,
        "autostart": autostart::query(),
        // Windows: Candela's icon in the notification area (see tray.rs).
        "tray_icon": cfg!(windows).then(|| lock(&state.config).tray_icon),
        "dependencies": list,
        "programs": programs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn winget_is_left_alone_with_administrator_rights() {
        let system = SystemService::default();
        let (usable, note) = system.winget(true);
        assert!(!usable);
        assert_eq!(note.as_deref(), Some(install::ELEVATED));
        // Nothing was looked up, so nothing is kept for later either.
        assert!(lock(&system.winget).is_none());
    }
}
