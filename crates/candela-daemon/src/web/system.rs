//! `/api/system`: Settings → This PC. See "System" in `docs/develop/api/system.md`. From this PC
//! only, like the log: it names installed programs, and it can install drivers
//! and change how Candela starts with Windows.

use super::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc, lock, not_in_a_demo};
use crate::system::{self, autostart, deps};
use axum::Json;
use axum::extract::State;
use serde::Deserialize;
use serde_json::json;
use crate::state::AppState;
use std::sync::{Arc, TryLockError};
use std::time::{Duration, Instant};

/// `GET /api/system`: starting with Windows, the dependencies with their state and
/// install jobs, and the lighting programs Candela watches for.
pub(super) async fn get(State(s): St, peer: Option<Peer>) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    Ok(Json(blocking(move || system::view(&st)).await?))
}

/// `GET /api/system/pawnio`: whether to say on the Devices, Fan control and AIO
/// pages that PawnIO must be installed, why, and PawnIO's row of the System page
/// (to install it with the same flow). Shown only on Windows while PawnIO is
/// missing and a cooler with a pump or RAM lighting needs it. From this PC only.
pub(super) async fn pawnio(State(s): St, peer: Option<Peer>) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    let notice = blocking(move || {
        let mut dep = deps::evaluate(&deps::probe(&st)).into_iter().find(|d| d.id == "pawnio");
        if let Some(d) = dep.as_mut() {
            d.job = st.system.jobs.view(d.id);
        }
        deps::pawnio_notice(dep, &deps::pawnio_needs(&st))
    })
    .await?;
    Ok(Json(json!(notice)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct InstallBody {
    id: String,
}

/// `POST /api/system/install` with `{"id": "pawnio"}`: installs (or updates) that
/// dependency on a thread of its own and returns the dependency with its job,
/// which `GET /api/system` follows. Only dependencies the page offers to install
/// can be. The way: the maker's own installer, which Candela downloads and checks
/// (`system/official.rs`), with or without administrator rights; winget only
/// without them, and only when that download failed (`system/install.rs`).
pub(super) async fn install(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<InstallBody>) -> ApiResult {
    from_this_pc(peer)?;
    not_in_a_demo(&s)?;
    let st = Arc::clone(&s);
    let id = body.id;
    blocking(move || -> Result<deps::Dependency, ApiError> {
        let probe = deps::probe(&st);
        let mut dep = deps::evaluate(&probe)
            .into_iter()
            .find(|d| d.id == id)
            .ok_or_else(|| ApiError::not_found(format!("no dependency {id:?}")))?;
        let Some(how) = dep.install.clone() else {
            return Err(ApiError::bad(format!("{} can't be installed from here", dep.name)));
        };
        let admin = probe.admin == Some(true);
        let plan = system::install::Plan { what: dep.name.to_string(), methods: how.methods.clone() };
        let after_state = Arc::clone(&st);
        let hold_state = Arc::clone(&st);
        let dep_id = dep.id;
        let what = dep.name;
        st.system
            .jobs
            .start(
                dep.id,
                dep.name,
                move |report| {
                    // PawnIO's setup can't replace the driver while Candela holds it.
                    let _held = (dep_id == "pawnio")
                        .then(|| PawnioHold::new(&hold_state, candela_smbus::pawnio::open_handles, LET_GO));
                    system::install::run(
                        &plan,
                        report,
                        |r| match system::official::official(dep_id) {
                            Some(spec) => system::official::install(spec, what, how.update, admin, r),
                            None => Err(system::official::DirectError::Prepare(format!(
                                "Candela has no installer of {what}"
                            ))),
                        },
                        |_| system::install::winget(how.package, how.update),
                    )
                },
                move |ok| {
                    after_state.system.forget_installed();
                    if ok && dep_id == "pawnio" {
                        // RAM lighting looks for the bus again; the hardware monitor
                        // starts over, so the CPU temperature opens PawnIO now.
                        let notes = after_state.rescan();
                        for n in notes {
                            tracing::info!("rescan after installing PawnIO: {n}");
                        }
                        crate::monitor::spawn(Arc::clone(&after_state));
                    }
                },
            )
            .map_err(ApiError::busy)?;
        dep.job = st.system.jobs.view(dep.id);
        Ok(dep)
    })
    .await?
    .map(|dep| Json(json!(dep)))
}

/// How long PawnIO's setup waits for Candela to let go of PawnIO.
const LET_GO: Duration = Duration::from_secs(20);

/// Candela off PawnIO while its setup runs: whatever reaches the hardware through
/// it pauses (the motherboard's fans hand their headers back first) and the
/// sensors don't read through it, until every handle is closed (`open` says how
/// many are open), at most `limit`. Dropped, after the setup however it ended,
/// all of it resumes.
struct PawnioHold<'a>(&'a AppState);

impl<'a> PawnioHold<'a> {
    fn new(state: &'a AppState, open: impl Fn() -> usize, limit: Duration) -> Self {
        crate::profiles::hold_for_pawnio_setup(state, true);
        let hold = PawnioHold(state);
        let started = Instant::now();
        loop {
            if open() == 0 {
                tracing::info!("PawnIO's setup: Candela holds no PawnIO handle");
                break;
            }
            if started.elapsed() >= limit {
                tracing::warn!(
                    "PawnIO's setup: Candela still holds PawnIO after {} s; the setup runs all the same",
                    limit.as_secs()
                );
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        hold
    }
}

impl Drop for PawnioHold<'_> {
    fn drop(&mut self) {
        crate::profiles::hold_for_pawnio_setup(self.0, false);
    }
}

/// `PUT /api/system/autostart` with `{"service": "off"|"user"|"admin", "app": bool}`
/// (either part may be left out): changes how Candela starts with Windows.
/// Windows asks for administrator rights to create or delete the login task
/// unless Candela has them. `app` is Candela's icon in the notification area: the
/// Candela app's startup entry and `tray_icon` (whether the service brings the app
/// up when it starts); turned on, the app starts now unless it runs. Returns the
/// new state.
pub(super) async fn put_autostart(
    State(s): St,
    peer: Option<Peer>,
    ApiJson(change): ApiJson<autostart::Change>,
) -> ApiResult {
    from_this_pc(peer)?;
    not_in_a_demo(&s)?;
    let st = Arc::clone(&s);
    let icon = change.app;
    let view = blocking(move || {
        let _guard = match st.system.autostart.try_lock() {
            Ok(g) => g,
            Err(TryLockError::Poisoned(p)) => p.into_inner(),
            Err(TryLockError::WouldBlock) => {
                return Err(ApiError::busy("starting with Windows is being changed already"));
            }
        };
        autostart::change(change).map_err(ApiError::bad)
    })
    .await??;
    if let Some(on) = icon {
        lock(&s.config).tray_icon = on;
        s.save_config();
        if on {
            crate::tray::ensure_app();
        }
    }
    Ok(Json(json!(view)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// PawnIO's setup waits until Candela holds no PawnIO handle, at most its
    /// limit, with every user of PawnIO paused; afterwards they resume.
    #[test]
    fn pawnios_setup_waits_for_candela_to_let_go_of_pawnio() {
        let dir = std::env::temp_dir().join(format!("candela-pawnio-setup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut cfg = crate::config::Config { demo: true, ..Default::default() };
        cfg.games.war_thunder.enabled = false;
        let overrides = crate::config::Overrides { demo: true, no_hid: true, ..Default::default() };
        let state = AppState::new(cfg, dir.join("config.json"), overrides);
        // (The pauses themselves: `profiles::tests::pawnios_setup_pauses_every_device_that_reaches_pawnio`.)
        let held = || state.pawnio_setup.load(Ordering::SeqCst);
        // Two handles close one after the other.
        let asked = AtomicUsize::new(0);
        let open = || {
            assert!(held(), "paused before it waits");
            2usize.saturating_sub(asked.fetch_add(1, Ordering::SeqCst))
        };
        let hold = PawnioHold::new(&state, open, Duration::from_secs(10));
        assert_eq!(asked.load(Ordering::SeqCst), 3);
        assert!(held());
        drop(hold);
        assert!(!held(), "all of it resumes");
        // One that never closes: the setup runs after the limit.
        let started = Instant::now();
        let hold = PawnioHold::new(&state, || 1, Duration::from_millis(300));
        assert!(started.elapsed() >= Duration::from_millis(300) && held());
        drop(hold);
        assert!(!held());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
