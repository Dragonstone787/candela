//! The HTTP API and the control website. See `docs/develop/api/README.md` for the contract.

use crate::config::{Config, OpenRgbServer, ScreenConfig, StillShows};
use crate::state::{AppState, Live, lock};
use crate::{adapters, games, monitor, profiles, request_checks};
use axum::body::Bytes;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{DefaultBodyLimit, FromRequest, Path, Request, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use candela_core::layout::{CANVAS_H, CANVAS_W};
use candela_core::products::corsair::ls100::{self, Ls100, Ls100Setup};
use candela_core::products::generic;
use candela_core::reactions::ReactionSpec;
use candela_core::{
    Calibration, DeviceScene, Event, Highlight, HighlightRange, Part, Placement, Rgb, SceneSpec,
};
use candela_games::{AutoProfileRule, GamesConfig};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use std::sync::atomic::Ordering;

pub(crate) mod animations;
mod dashboards;
mod device_page;
mod diagnostics;
mod fans;
mod firmware;
mod groups;
pub(crate) mod handback;
mod idle;
pub(crate) mod lcd;
mod lcd_windows;
mod licences;
/// Signing in programs on this PC: the local token, its tickets and cookie.
pub(crate) mod local_auth;
mod maker_games;
mod makers;
mod modules;
pub(crate) mod pairing;
pub(crate) mod lighting;
mod pictures;
mod ports;
pub(crate) mod profile_files;
mod reconnect;
mod wanted;
mod report;
mod scene_tags;
mod screen_pick;
mod sleep;
mod system;
/// The service on this PC's Tailscale address, beside the main listener.
pub(crate) mod tailscale;
#[cfg(test)]
pub(crate) mod tests;
mod thresholds;
mod usb_power;

pub(crate) type St = State<Arc<AppState>>;

/// An error answer: `{"error": "..."}` with a status code.
#[derive(Debug)]
pub struct ApiError(StatusCode, String);

impl ApiError {
    /// What the answer says.
    pub(crate) fn message(&self) -> &str {
        &self.1
    }

    pub(crate) fn bad(msg: impl Into<String>) -> Self {
        Self(StatusCode::BAD_REQUEST, msg.into())
    }
    pub(crate) fn forbidden(msg: impl Into<String>) -> Self {
        Self(StatusCode::FORBIDDEN, msg.into())
    }
    pub(crate) fn conflict(msg: impl Into<String>) -> Self {
        Self(StatusCode::CONFLICT, msg.into())
    }
    pub(crate) fn not_found(msg: impl Into<String>) -> Self {
        Self(StatusCode::NOT_FOUND, msg.into())
    }
    /// Something else is under way (409).
    pub(crate) fn busy(msg: impl Into<String>) -> Self {
        Self(StatusCode::CONFLICT, msg.into())
    }
    pub(crate) fn internal(msg: impl ToString) -> Self {
        Self(StatusCode::INTERNAL_SERVER_ERROR, msg.to_string())
    }
    /// A device or driver refused what was asked (502).
    pub(crate) fn upstream(msg: impl Into<String>) -> Self {
        Self(StatusCode::BAD_GATEWAY, msg.into())
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}

pub(crate) type ApiResult = Result<Json<Value>, ApiError>;

/// A JSON request body. Like [`Json`], but a body that can't be read comes back
/// as `{"error": "..."}` (with axum's status code) like every other error.
pub(crate) struct ApiJson<T>(pub T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequest<S> for ApiJson<T> {
    type Rejection = ApiError;

    async fn from_request(req: Request, state: &S) -> Result<Self, ApiError> {
        match Json::<T>::from_request(req, state).await {
            Ok(Json(value)) => Ok(Self(value)),
            Err(rejection) => Err(ApiError(rejection.status(), rejection.body_text())),
        }
    }
}

/// The website's files (`web/`), served at their paths and at the address of their
/// build, which the browser keeps. Candela's icon `icon.svg` (the tab icon and the
/// logo) is drawn by `app/candela-app/resources/make-icon.py`, with the program icon.
mod assets;
mod pack;
#[cfg(test)]
use assets::INDEX_HTML;
/// The listener, with a cap on the connections other computers hold open.
mod listener;

/// Lets something through at most once per `gap` (a log line someone else can
/// cause as often as they like), counting what it held back in between.
pub(crate) struct RateLimit {
    gap: std::time::Duration,
    state: std::sync::Mutex<(Option<std::time::Instant>, u64)>,
}

impl RateLimit {
    pub(crate) const fn new(gap: std::time::Duration) -> Self {
        Self { gap, state: std::sync::Mutex::new((None, 0)) }
    }

    /// `Some(n)` when it may pass now, with the `n` held back since the last one.
    pub(crate) fn pass(&self) -> Option<u64> {
        self.pass_at(std::time::Instant::now())
    }

    fn pass_at(&self, now: std::time::Instant) -> Option<u64> {
        let mut state = lock(&self.state);
        if state.0.is_some_and(|last| now.saturating_duration_since(last) < self.gap) {
            state.1 += 1;
            return None;
        }
        Some(std::mem::replace(&mut *state, (Some(now), 0)).1)
    }
}

/// " (and 3 more since the last such line)" for a rate-limited log line, or nothing.
pub(crate) fn and_more(skipped: u64) -> String {
    if skipped == 0 { String::new() } else { format!(" (and {skipped} more since the last such line)") }
}

/// How long the service waits, once told to stop, for open connections to finish
/// before it goes on without them: a client that hangs (a request stuck in a
/// handler, a connection that never closes) must not keep the fans from their exit
/// settings, which come after the website stops.
pub const STOP_GRACE: std::time::Duration = std::time::Duration::from_secs(1);

/// Serves the website and the API on `listener`, on this PC's Tailscale address
/// while that setting is on ([`tailscale`]), and on the address saved in the settings
/// once it can be had when it couldn't at the start ([`wanted`]), until `stop` resolves; both then let
/// open connections finish for at most `grace`. Only `listener` counts for the
/// result.
pub async fn serve_service(
    listener: tokio::net::TcpListener,
    state: Arc<AppState>,
    stop: impl std::future::Future<Output = ()> + Send + 'static,
    grace: std::time::Duration,
) -> std::io::Result<()> {
    let app = router(Arc::clone(&state));
    let places = listener::Places::new(listener::REMOTE_CONNECTIONS);
    let (stopping, told) = tokio::sync::watch::channel(false);
    let main = listener.local_addr()?;
    // The address saved in the settings, once it can be had (when it couldn't at the
    // start), while it is still the one saved.
    let st = Arc::clone(&state);
    let chosen = move || st.overrides.bind(&lock(&st.config));
    let second = tokio::spawn(tailscale::run(state, app.clone(), main, places.clone(), told.clone(), grace));
    let third = tokio::spawn(wanted::run(app.clone(), places.clone(), told, crate::listening::LOOK_AGAIN, grace, chosen));
    let stop = async move {
        stop.await;
        stopping.send_replace(true);
    };
    let served = serve_on(listener::Capped::new(listener, places), app, stop, grace).await;
    // Told at the same moment, so they have at most the rest of the grace left.
    let _ = tokio::time::timeout(grace, async { tokio::join!(second, third) }).await;
    served
}

/// Tests: any router on a listener of its own.
#[cfg(test)]
async fn serve(
    listener: tokio::net::TcpListener,
    app: Router,
    stop: impl std::future::Future<Output = ()> + Send + 'static,
    grace: std::time::Duration,
) -> std::io::Result<()> {
    let places = listener::Places::new(listener::REMOTE_CONNECTIONS);
    serve_on(listener::Capped::new(listener, places), app, stop, grace).await
}

/// Serves `app` on `listener`, with each connection's address, until `stop`
/// resolves; then lets open connections finish for at most `grace`, and returns
/// either way (connections still open are left to the runtime's shutdown).
async fn serve_on(
    listener: listener::Capped,
    app: Router,
    stop: impl std::future::Future<Output = ()> + Send + 'static,
    grace: std::time::Duration,
) -> std::io::Result<()> {
    let (stopped, told) = tokio::sync::oneshot::channel::<()>();
    let app = app.layer(axum::middleware::from_fn(record_peer));
    let served = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<ConnAddrs>(),
    )
    .with_graceful_shutdown(async move {
        stop.await;
        let _ = stopped.send(());
    });
    let deadline = async move {
        match told.await {
            Ok(()) => tokio::time::sleep(grace).await,
            // The server ended before any stop: its own result counts.
            Err(_) => std::future::pending().await,
        }
    };
    tokio::select! {
        result = std::future::IntoFuture::into_future(served) => result,
        () = deadline => {
            tracing::warn!(
                "connections still open {} ms after the stop: going on without them",
                grace.as_millis()
            );
            Ok(())
        }
    }
}

pub fn router(state: Arc<AppState>) -> Router {
    Router::new()
        .merge(assets::routes())
        .route("/api/status", get(status))
        .route("/api/diagnostics/threads", get(diagnostics::threads))
        .route("/api/devices", get(devices))
        .route("/api/devices/rescan", post(rescan))
        .route("/api/devices/unopened", get(unopened))
        .route("/api/devices/{id}", axum::routing::patch(patch_device))
        .route(
            "/api/devices/{id}/scene",
            get(get_device_scene)
                .put(put_device_scene)
                .patch(patch_device_scene)
                .delete(delete_device_scene),
        )
        .route("/api/devices/{id}/zones/{zone}", post(resize_zone))
        .route("/api/devices/{id}/drawing", get(device_drawing))
        .route("/api/devices/{id}/setup", get(get_setup).put(put_setup))
        .route("/api/devices/{id}/ports", get(ports::list))
        .route("/api/devices/{id}/ports/{port}/count", post(ports::count).delete(ports::stop_count))
        .route("/api/devices/{id}/sleep", axum::routing::put(sleep::put))
        .route("/api/devices/{id}/screen", axum::routing::put(screen_pick::put))
        .route("/api/devices/{id}/edge_map", get(edge_map))
        .route("/api/devices/{id}/highlight", post(highlight))
        .route("/api/devices/{id}/refresh", post(refresh_device))
        .route("/api/devices/{id}/page", get(device_page::readings))
        .route("/api/devices/{id}/page/press", post(device_page::press))
        .route("/api/devices/{id}/page/areas/{area}", get(device_page::area).post(device_page::touch))
        .route("/api/devices/{id}/reconnect", post(reconnect::device))
        .route("/api/devices/{id}/usb-power-saving", post(usb_power::turn_off))
        .route("/api/devices/{id}/usb-reset", post(usb_power::reset))
        .route("/api/devices/{id}/detect", post(detect_attached))
        .route("/api/devices/{id}/split_rows", post(split_rows))
        .route("/api/devices/{id}/pump_on_socket", post(pump_on_socket))
        .route(
            "/api/devices/{id}/hand_back",
            get(handback::device_plan).post(handback::device_hand_back),
        )
        .route(
            "/api/devices/{id}/take_back",
            post(handback::device_take_back),
        )
        .route("/api/devices/{id}/hand_to", axum::routing::put(handback::device_hand_to))
        .route("/api/devices/{id}/gpu_in_slot", post(gpu_in_slot).delete(gpu_out_of_slot))
        .route("/api/shutdown", post(shutdown))
        .route("/api/admin", post(run_as_admin))
        .route("/api/conflicts/stop", post(stop_conflict))
        .route("/api/conflicts/autostart", get(conflict_autostart).post(set_conflict_autostart))
        .route("/api/conflicts/keep-stopped", post(set_conflict_keep_stopped))
        .route("/api/modules", get(modules::list))
        .route("/api/modules/{id}", axum::routing::put(modules::put))
        .route("/api/makers", get(makers::list).post(makers::add))
        .route("/api/makers/look", post(makers::look))
        .route("/api/makers/look_at_file", post(makers::look_at_file).layer(DefaultBodyLimit::max(makers::FILE_LIMIT)))
        .route("/api/makers/texts/{language}", get(makers::texts))
        .route("/api/makers/{id}/files/{*name}", get(makers::file))
        .route("/api/makers/{id}", axum::routing::put(makers::put).delete(makers::remove))
        .route("/api/makers/{id}/versions", get(makers::versions))
        .route("/api/makers/{id}/check", post(makers::check))
        .route("/api/makers/{id}/install", post(makers::install))
        .route("/api/makers/{id}/choice", post(makers::choice))
        .route("/api/firmware", get(firmware::list))
        .route("/api/firmware/choice", post(firmware::choice))
        .route("/api/firmware/install", post(firmware::install))
        .route("/api/firmware/forget", post(firmware::forget))
        .route("/api/system", get(system::get))
        .route("/api/system/install", post(system::install))
        .route("/api/system/autostart", axum::routing::put(system::put_autostart))
        .route("/api/system/pawnio", get(system::pawnio))
        .route("/api/update", get(update_status))
        .route("/api/update/notes", get(update_notes))
        .route("/api/update/versions", get(update_versions))
        .route("/api/update/choice", post(update_choice))
        .route("/api/update/check", post(update_check))
        .route("/api/update/install", post(update_install))
        .route("/api/update/install_admin", post(update_install_admin))
        .route("/api/supported", get(supported))
        .route("/api/lcds", get(lcd::list))
        .route("/api/lcds/{id}", get(lcd::get_one).patch(lcd::patch_one))
        .route("/api/lcds/{id}/preview", get(lcd::preview))
        .route(
            "/api/lcds/{id}/hand_back",
            get(handback::screen_plan).post(handback::screen_hand_back),
        )
        .route("/api/lcds/{id}/take_back", post(handback::screen_take_back))
        .route("/api/lcds/{id}/reconnect", post(reconnect::screen))
        .route(
            "/api/lcds/{id}/flash/{slot}",
            post(lcd::flash_write).layer(DefaultBodyLimit::max(lcd::FLASH_BODY_LIMIT)),
        )
        .route("/api/lcds/{id}/flash/{slot}/erase", post(lcd::flash_erase))
        .route("/api/lcd/firmware", get(lcd::firmware_status))
        .route(
            "/api/lcd/firmware/check",
            post(lcd::firmware_check).layer(DefaultBodyLimit::max(lcd::FLASH_BODY_LIMIT)),
        )
        .route(
            "/api/lcd/firmware/flash",
            post(lcd::firmware_flash).layer(DefaultBodyLimit::max(lcd::FLASH_BODY_LIMIT)),
        )
        .route(
            "/api/lcd/firmware/downloads",
            get(lcd::firmware_downloads).post(lcd::firmware_download),
        )
        .route("/api/lcd/firmware/downloads/open", post(lcd::firmware_downloads_open))
        .route("/api/lcd/presets", get(lcd::presets))
        .route("/api/lcd/themes", get(lcd::themes).put(lcd::put_themes))
        .route("/api/lcd/layouts", get(lcd::layouts).put(lcd::put_layouts))
        .route("/api/lcd/layout/check", post(lcd::check_layout))
        .route(
            "/api/lcd/pictures",
            get(pictures::list).post(pictures::upload).layer(DefaultBodyLimit::max(pictures::BODY_LIMIT)),
        )
        .route("/api/lcd/pictures/{id}", get(pictures::file).delete(pictures::delete))
        .route("/api/lcd/windows", get(lcd_windows::list).post(lcd_windows::create))
        .route(
            "/api/lcd/windows/{id}",
            axum::routing::patch(lcd_windows::patch).delete(lcd_windows::delete),
        )
        .route("/api/layout", get(layout))
        .route("/api/effects", get(effects))
        .route("/api/scene", get(get_scene).put(put_scene))
        .route("/api/scene/clock", get(lighting::clock_get).put(lighting::clock_put))
        .route("/api/lighting/library", get(lighting::library_get).put(lighting::library_put))
        .route("/api/lighting/animations", get(animations::get).put(animations::put))
        .route("/api/lighting/animations/try", post(animations::try_one))
        .route("/api/lighting/quick", get(lighting::quick_get).put(lighting::quick_put).delete(lighting::quick_delete))
        .route("/api/groups", get(groups::list))
        .route(
            "/api/groups/{id}/scene",
            get(groups::get_scene)
                .put(groups::put_scene)
                .patch(groups::patch_scene)
                .delete(groups::delete_scene),
        )
        .route("/api/profiles", get(list_profiles))
        .route(
            "/api/profiles/{name}",
            get(get_profile)
                .put(put_profile)
                .delete(delete_profile)
                // `POST /api/profiles/import`, here so a profile named "import" stays reachable.
                .merge(post(profile_files::import).layer(DefaultBodyLimit::max(profile_files::IMPORT_LIMIT))),
        )
        .route("/api/profiles/{name}/export", get(profile_files::export))
        .route("/api/profiles/{name}/activate", post(activate_profile))
        .route("/api/profiles/{name}/rename", post(rename_profile))
        .route("/api/profiles/{name}/duplicate", post(duplicate_profile))
        .route("/api/processes", get(processes))
        .route("/api/games/companions", get(crate::companions::status))
        .route("/api/programs", get(crate::programs::list))
        .route("/api/programs/start-menu", get(crate::programs::start_menu))
        .route("/api/programs/icons/steam/{app}", get(crate::programs::steam_icon))
        .route("/api/sensors", get(sensors))
        .route("/api/sensors/parts", put(put_sensor_part))
        .route("/api/sensors/cards", put(put_sensor_cards))
        .route("/api/sensors/reset", post(reset_sensors))
        .route("/api/sensors/look-again", post(look_again_sensors))
        .merge(crate::calculated::routes())
        .merge(crate::alerts::routes())
        .merge(crate::sounds::routes())
        .route("/api/signals", get(signals).post(post_signals))
        .merge(maker_games::routes())
        .route("/api/games/wt/overspeed-warning", get(overspeed_warning_get).put(overspeed_warning_put))
        .route("/api/games/wt/overg-warning", get(overg_warning_get).put(overg_warning_put))
        .route("/api/games/catalog", get(crate::game_icons::catalog))
        .route("/api/games/icons/{id}", get(crate::game_icons::icon))
        .route("/api/games/art/{id}/{kind}", get(crate::game_icons::art))
        .route("/api/parts", get(ports::parts))
        .route("/api/components", get(components_list))
        .route("/api/components/check", post(components_check))
        .route("/api/components/{id}", get(component_get).put(component_put).delete(component_delete))
        .route("/api/chroma", get(chroma_status))
        .route("/api/chroma/test", post(chroma_test))
        .route("/api/chroma/library", post(chroma_library))
        // GET: what happened (the history's events); POST: fires an event.
        .route("/api/events", post(post_event))
        .route("/api/history/events", get(crate::history::get_events))
        .route("/api/thresholds", get(thresholds::get).put(thresholds::put))
        .route("/api/adapters", get(adapters::list))
        .route("/api/adapters/templates", get(adapters::templates))
        .route("/api/adapters/reload", post(adapters::reload))
        .route(
            "/api/adapters/{id}",
            get(adapters::get_one)
                .merge(axum::routing::put(adapters::put_one).layer(DefaultBodyLimit::max(adapters::MAX_BODY)))
                .delete(adapters::delete_one),
        )
        .route("/api/adapters/{id}/push", post(adapters::push))
        .route("/api/screens", get(screens))
        .route("/api/osd", get(crate::osd::get_osd).put(crate::osd::put_osd))
        .route("/api/osd/preview", post(crate::osd::preview_osd))
        .route("/api/osd/layers/{id}/picture", get(crate::osd::layer_picture))
        .route("/api/osd/groups/{id}/picture", get(crate::osd::group_picture_get))
        .route("/api/fans", get(fans::list))
        .route("/api/fans/curves", post(fans::create_curve))
        .route("/api/fans/safety", get(fans::get_safety).put(fans::put_safety))
        .route("/api/fans/imported/keep", post(fans::keep_imported))
        .route("/api/fans/test", get(fans::get_test).post(fans::start_test))
        .route("/api/fans/test/keep", post(fans::keep_test))
        .route("/api/fans/test/stop", post(fans::stop_test))
        .route(
            "/api/fans/curves/{id}",
            axum::routing::put(fans::update_curve).delete(fans::delete_curve),
        )
        .route("/api/fans/{device}", axum::routing::delete(fans::forget_device))
        .route("/api/fans/{device}/{channel}", axum::routing::put(fans::put_one))
        .route("/api/fans/{device}/{channel}/measured", axum::routing::delete(fans::forget_measured))
        .merge(crate::fans::import::routes())
        .merge(crate::lighting_import::routes())
        .merge(crate::audio_import::routes())
        .merge(crate::gpu::routes())
        .merge(crate::profile_settings::routes())
        .merge(crate::displays::routes())
        .merge(crate::monitor_light::routes())
        .merge(crate::setup::routes())
        .merge(crate::packs::routes())
        .merge(crate::quick::routes())
        .merge(crate::triggers::routes())
        .merge(crate::hotkeys::routes())
        .merge(crate::tray_temps::routes())
        .merge(crate::history::routes())
        .merge(crate::sessions::routes())
        .merge(crate::mqtt::routes())
        .route("/api/settings", get(get_settings).patch(patch_settings))
        .route("/api/idle", get(idle::get).patch(idle::patch))
        .route("/api/dashboards", get(dashboards::get).put(dashboards::put))
        .route("/api/licences/{which}", get(licences::licences))
        .route("/api/log", get(get_log))
        .route("/api/log/page-error", post(page_error))
        .route("/api/report", get(report::get))
        .route("/api/report/mask", post(report::mask))
        .route("/api/live", get(live))
        .merge(crate::shared_files::routes())
        .merge(crate::audio::routes())
        .merge(crate::audio_apps::routes())
        .merge(crate::wavelink::routes())
        .merge(crate::micfx::routes())
        .merge(crate::mixes::routes())
        .merge(crate::capture::routes())
        .merge(crate::keyboard::routes())
        .merge(crate::keyboards::routes())
        .merge(crate::game_keys::routes())
        .merge(crate::agents::routes())
        .merge(crate::gpu_test::routes())
        .merge(crate::gpu_bench::routes())
        .merge(crate::gpu_tune::routes())
        .merge(crate::netlights::routes())
        .merge(crate::themes::api::routes())
        .merge(pairing::routes())
        .merge(local_auth::routes())
        // Outermost last: text is packed for other computers, once it is whole; the
        // security headers go on every answer (they read the page), the Host and
        // Origin checks come before the pairing check (other computers), and that
        // before the local token's (this PC).
        .layer(axum::middleware::from_fn_with_state(Arc::clone(&state), local_auth::middleware))
        .layer(axum::middleware::from_fn_with_state(Arc::clone(&state), pairing::middleware))
        .layer(axum::middleware::from_fn(request_checks::middleware))
        .layer(axum::middleware::from_fn(request_checks::security_headers))
        .layer(axum::middleware::from_fn(pack::middleware))
        .with_state(state)
}

/// Runs blocking work (device I/O, files, joining threads) off the async runtime.
pub(crate) async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> T + Send + 'static,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(ApiError::internal)
}

/// [`blocking`] for what reads or works out a whole scene or its animations. The largest
/// take seconds, so they are kept off the web server's own threads (there are two, and
/// every page waits for them), and one is done after the other, however many are sent.
pub(crate) async fn one_at_a_time<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, ApiError> + Send + 'static,
) -> Result<T, ApiError> {
    static TURN: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let turn = TURN.acquire().await.map_err(ApiError::internal)?;
    blocking(move || {
        // Held until it is done, also when whoever asked has gone.
        let _turn = turn;
        f()
    })
    .await?
}

/// Linux: whether a desktop shows alerts' notifications ([`crate::desktop_notify`]).
fn desktop_notifications() -> Option<bool> {
    #[cfg(target_os = "linux")]
    return crate::desktop_notify::available();
    #[cfg(not(target_os = "linux"))]
    None
}

/// `GET /api/status`. With `?nonce=` (16 to 128 hex digits) the answer has
/// `proof`, which shows the service knows the secret in its instance file without
/// giving it away (see instance_file.rs). A program on this PC that hasn't signed
/// in (see `web/local_auth.rs`) gets only what finds and proves the instance, and
/// `signed_in: false`.
async fn status(
    State(s): St,
    peer: Option<Peer>,
    signed_in: Option<axum::Extension<local_auth::SignedIn>>,
    axum::extract::Query(q): axum::extract::Query<HashMap<String, String>>,
) -> ApiResult {
    let proof = match q.get("nonce") {
        Some(nonce) if crate::instance_file::valid_nonce(nonce) => Some(crate::instance::proof(nonce)),
        Some(_) => return Err(ApiError::bad("the nonce must be 16 to 128 hex digits")),
        None => None,
    };
    if signed_in.is_none() {
        let mut status = json!({
            "version": env!("CARGO_PKG_VERSION"),
            "instance": crate::instance::id(),
            "uptime_s": s.now_s(),
            "signed_in": false,
        });
        if let Some(proof) = proof {
            status["proof"] = json!(proof);
        }
        return Ok(Json(status));
    }
    let stats = lock(&s.stats).clone();
    let profile = s.active_profile();
    let (brightness, demo, chosen) = {
        let cfg = lock(&s.config);
        (cfg.brightness, s.overrides.demo(&cfg), s.overrides.bind(&cfg))
    };
    let (leds, scene_gen) = {
        let engine = lock(&s.engine);
        (engine.leds().len(), engine.scene_gen())
    };
    let modules_missing: Vec<Value> = {
        let cfg = lock(&s.config).clone();
        crate::modules::missing(&lock(&s.found_hw), &cfg)
            .into_iter()
            .map(|f| {
                json!({
                    "module": f.module,
                    "module_name": crate::modules::find(f.module).map_or(f.module, |p| p.name),
                    "vendor": f.vendor,
                    "name": f.name,
                })
            })
            .collect()
    };
    let mut conflicts = crate::vendors::conflicts(&crate::vendors::running(&s.game_ctx.processes));
    let (optional_modules, startup, tray) = {
        let cfg = lock(&s.config);
        conflicts.retain(|c| crate::vendors::matters(c.app, &cfg, &s.overrides));
        (
            crate::modules::optional_installed(&cfg),
            cfg.startup.clone(),
            crate::tray_temps::status(&cfg.tray_temps),
        )
    };
    let this_pc = from_this_pc(peer).is_ok();
    // The user's data sources whose files can't be used (while those run at all).
    let sources_failed: Vec<Value> = lock(&s.adapters)
        .iter()
        .filter(|a| !a.builtin && a.enabled && a.error.is_some())
        .map(|a| json!({ "id": a.id, "name": a.name }))
        .collect();
    // Its texts may name a file in the settings' folder, which holds the account's name.
    let mut config_status = s.config_store.status(lock(&s.config).unreadable.len());
    if !this_pc {
        without_folder(&mut config_status, s.config_path.parent());
    }
    let mut status = json!({
        "version": env!("CARGO_PKG_VERSION"),
        // The optional modules installed (games, sensor sources, microphone
        // effects, tools): what of them the website shows.
        "optional_modules": optional_modules,
        // What the Candela app does when it starts with Windows (`open_window`).
        "startup": startup,
        // What the Candela app shows in the tray besides its icon: temperatures in
        // the tooltip, a value as the icon (`GET /api/tray`).
        "tray": tray,
        // This run's id, which the instance file names (see instance.rs).
        "instance": crate::instance::id(),
        // Connected devices whose drivers are experimental while those are off.
        "experimental_found": s.devices.experimental_found(),
        // Hardware whose module is off (Modules page).
        "modules_missing": modules_missing,
        "data_sources_failed": sources_failed,
        // Other lighting programs running now, which fight over the same devices.
        "conflicts": conflicts,
        // Windows: whether Candela has administrator rights (RAM lighting needs them).
        "admin": crate::winctl::is_admin(),
        // Windows: whether a prompt for administrator rights elevates this same
        // account, so "Run with administrator rights" can work (null elsewhere).
        "can_elevate": crate::winctl::can_elevate(),
        "uptime_s": s.now_s(),
        "fps_target": s.fps(),
        // What the render loop draws now: no faster than the fastest thing that takes frames.
        "fps_limit": if stats.limit > 0.0 { stats.limit } else { s.fps() },
        "fps": stats.fps,
        "render_ms": stats.render_ms,
        // Nothing moves, so the render loop rests (fps is then about 1).
        "idle": stats.idle,
        "devices": s.devices.len(),
        "leds": leds,
        "brightness": brightness,
        // With the lights off: the devices that stay lit, left to another program
        // or to their own lighting ("Off, except: Pump head").
        "lit_anyway": if brightness <= 0.0 { s.devices.lit_anyway() } else { Vec::new() },
        "active_profile": profile,
        "demo": demo,
        "layout_gen": s.layout_gen.load(Ordering::Relaxed),
        "scene_gen": scene_gen,
        "platform": std::env::consts::OS,
        // Linux: whether an alert's notification reaches somebody (a desktop's
        // notification service); null elsewhere and until it is known.
        "desktop_notifications": desktop_notifications(),
        // The configuration file: recovered at start, parts kept unread, a failed save.
        "config": config_status,
        // Whether this request comes from this PC: other computers can't change the
        // system (settings, fans, screens, updates; see `from_this_pc`).
        "this_pc": this_pc,
        // A path holds the account's name: for this PC only.
        "config_path": this_pc.then(|| s.config_path.display().to_string()),
        // Why "Apply at start" didn't apply the GPU values at this start, if it didn't.
        "gpu_start_skipped": s.gpu_tuning.start_skipped(),
        // Why the emergency service isn't running, if it isn't, or can't rescue the
        // fans on USB (`guard::status_view`).
        "emergency_service": crate::guard::status_view(&s),
        // The SMBus lighting holding still for a game (`devices`, `holding`, `reason`).
        // The reason can name a program that runs, which is for this PC only.
        "game_hold": crate::game_hold::status(&s).seen_from(this_pc),
        // The alerts on now and a shutdown counting down (the tray app shows them).
        "alerts": crate::alerts::live_view(&s),
        // Urgent new firmware (the tray app shows it, once).
        "firmware": crate::makers::firmware::notices(&s),
        // Microphones whose effects dropped off (the tray app shows each once).
        "notices": crate::micfx_watch::notices(&s),
        // The saved website address couldn't be had at the start: where Candela listens.
        // Only while that is still the address saved now.
        "listening": crate::listening::status_for(&chosen),
        // The sensor history: logging or not (`error` says why not), its size.
        "history": s.history.status(),
    });
    // The proof of the instance file's secret for the nonce asked with (null when
    // this run has no secret).
    if let Some(proof) = proof {
        status["proof"] = json!(proof);
    }
    let lang = crate::language::Lang::of_screen(&lock(&s.config));
    if let Some(list) = status["notices"].as_array_mut() {
        list.extend(crate::listening::notices_for(lang, &chosen));
        list.extend(s.config_store.notices(lang));
    }
    Ok(Json(status))
}

fn device_views(s: &AppState) -> Vec<Value> {
    let cfg = lock(&s.config).clone();
    let snaps = s.devices.snapshot();
    let placements = AppState::placements(&cfg, &snaps);
    // Screens beside their devices (an ELITE LCD cap), only looked at when a device
    // has one to pair.
    let to_pair = snaps
        .iter()
        .any(|d| d.drawing.as_ref().and_then(|dr| dr.screen.as_ref()).is_some_and(|sc| !sc.pairs_with.is_empty()));
    let screen_pairs = if to_pair { s.screen_pairs(&cfg, &snaps) } else { HashMap::new() };
    let lcds = if to_pair { s.lcds.snapshot() } else { Vec::new() };
    let in_engine = lock(&s.engine_map).clone();
    // Devices with effects of their own in the running scene.
    let unlinked: BTreeSet<String> = lock(&s.engine).scene().devices.keys().cloned().collect();
    let handed = s.hand_back.units();
    snaps
        .into_iter()
        .zip(placements)
        .map(|(d, placement)| {
            let settings = cfg.device(&d.info.id);
            let name = settings.name.clone().unwrap_or_else(|| d.info.name.clone());
            let (hand_to, hand_to_apps, left_now) = crate::handoff::view(s, &cfg, &d.info.id, (&d.info.vendor, &d.info.driver));
            // A headset's maker's program that keeps its settings now: the Headset
            // menu shows them, read only.
            let managed_by = d
                .options
                .iter()
                .any(|o| o.group.as_deref() == Some(candela_core::OPTION_GROUP_AUDIO))
                .then(|| s.devices.managed_by(&d.info.vendor))
                .flatten();
            json!({
                "id": d.info.id,
                "name": name,
                "info": d.info,
                "zones": d.zones,
                "capabilities": d.caps,
                "source": d.source,
                // What its driver states: `{link, coolant, memory, firmware}`.
                "facts": facts_view(&d),
                "enabled": settings.enabled,
                "linked": !unlinked.contains(&d.info.id),
                "placement": placement,
                "parts": parts_view(AppState::layout_parts(&settings.parts, &d), &d),
                "link": settings.link,
                // A graphics card's PCIe slot on the layout: `{board, slot}`, or null.
                "mount": settings.mount,
                // What a motherboard Candela doesn't know by name looks like (its
                // drawing is made from it; `PATCH {"board": ...}`); null otherwise.
                "board": board_view(&d, settings.board),
                // The rows the device comes in (a hub's ports): each is placed on
                // its own, as the part with that `group`.
                "rows": d
                    .drawing
                    .as_ref()
                    .filter(|dr| dr.groups.len() > 1)
                    .map(|dr| dr.groups.iter().map(|g| g.name.clone()).collect::<Vec<_>>())
                    .unwrap_or_default(),
                "calibration": settings.calibration,
                "output": settings.output,
                // One that only takes lighting that stands still: what it shows
                // (`PATCH {"still_shows": ...}`); null for every other device.
                "still": still_view(&d, settings.still_shows),
                // A wireless device's `{percent, charging}`, once read; else null.
                "battery": d.battery,
                "reactions": settings.reactions,
                "status": d.status,
                "in_engine": in_engine.contains(&d.index),
                "options": d.options,
                // The page its manufacturer's package describes: `{picture, sections}`, or
                // null.
                "page": d.page.as_deref(),
                // The options the running profile set for now, with the device's own
                // values, which come back.
                "own_options": s.devices.for_now().own(&d.info.id),
                // The device itself, where another connection of it has another id (a
                // mouse on its cable and through its receiver); else null.
                "itself": s.devices.for_now().itself(&d.info.id),
                "managed_by": managed_by,
                "paused": d.paused,
                // Its lighting holds still while a game runs (SMBus lighting).
                "held": d.held,
                // Handed back to its own lighting or its maker's app: since when, by
                // whom, with what (`null` when not).
                "handed_back": crate::handback::view(&handed, crate::handback::Kind::Device, &d.info.id),
                // While this program runs, the device (or only some parts) is handed
                // to it (`PUT .../hand_to`): `{app, parts, confirmed}`, or null when
                // Candela keeps it.
                "hand_to": hand_to,
                // The programs it can be handed to.
                "hand_to_apps": hand_to_apps,
                // Its parts left to a program now, because it runs.
                "left_to_app": left_now,
                "setup": d.setup.as_ref().map(|s| s.kind.clone()),
                // How "Detect connected devices" works for it: `{reads, guided}`
                // (`POST .../detect` when it reads).
                "detection": d.detection,
                // What it shows while the PC sleeps or is off (`PUT .../sleep`).
                "sleep": crate::sleep_lighting::view(&settings.sleep, &d.sleep),
                "fan_channels": d
                    .fan_channels
                    .iter()
                    .map(|c| json!({ "id": c.id, "name": c.name, "kind": c.kind }))
                    .collect::<Vec<_>>(),
                // A screen that is a USB device of its own beside it (an ELITE LCD
                // cap on a COMMANDER CORE's pump head): which one it shows, and the
                // ones it may (`PUT .../screen`); null for every other device.
                "screen_pairing": screen_pick::view(&d, &screen_pairs, &cfg, &lcds),
                // A Corsair hub's USB power saving, which makes it hang (Windows):
                // `{"on": bool}`, or null for every other device and elsewhere.
                "usb_power_saving": s.usb_power.view(&d),
                // Whether its USB connection can be reset here when it hangs:
                // `{"automatic": bool, "running": bool}`, or null.
                "usb_reset": s.usb_reset.view(&d),
            })
        })
        .collect()
}

/// What the driver states about a device, for its About tab: `{link, coolant, memory,
/// firmware}`, each null (or false) where it states nothing, and the page then says
/// nothing of it. `link`: `cable`, `receiver`, `bluetooth` or `network`, as the driver
/// says, or as the name it gives the device ends ("… (receiver)"). `memory`: `never`
/// when none of what may write to its memory (an effect kept for the sleep, keys it
/// keeps, a setting it keeps itself) is there, `when_asked` otherwise; only for
/// Candela's own drivers of lighting that moves. `firmware`: `never` for Candela's own
/// drivers, none of which updates firmware; a maker's package may.
fn facts_view(d: &crate::devices::DeviceSnapshot) -> Value {
    use crate::devices::DeviceSource;
    let own = !d.info.driver.starts_with("maker_")
        && matches!(d.source, DeviceSource::Hid | DeviceSource::Smbus | DeviceSource::SuperIo | DeviceSource::Virtual);
    let link = d.facts.link.or_else(|| match d.source {
        DeviceSource::Network => Some(candela_core::Link::Network),
        DeviceSource::Hid => candela_drivers::hid_util::link_in_name(&d.info.name),
        _ => None,
    });
    let still = matches!(d.caps.output, candela_core::OutputMode::Still { .. });
    let writes = d.sleep.effects.iter().any(|e| e.stored) || d.keeps_keys || d.options.iter().any(|o| o.on_device);
    let memory = (own && !still).then_some(if writes { "when_asked" } else { "never" });
    json!({
        "link": link,
        "coolant": d.facts.coolant,
        "memory": memory,
        "firmware": own.then_some("never"),
    })
}

/// What a device that only takes lighting that stands still shows, for the device
/// views: `{shows, effects, plays}` (`effects`: its own ones, by label; `plays`: the one
/// it plays now); `null` for every other device.
fn still_view(d: &crate::devices::DeviceSnapshot, chosen: Option<StillShows>) -> Value {
    if d.caps.output.still().is_none() {
        return Value::Null;
    }
    let effects: Vec<&str> = d.own_effects.iter().map(|e| e.label.as_str()).collect();
    json!({ "shows": StillShows::of(chosen, !effects.is_empty()), "effects": effects, "plays": d.plays() })
}

/// Parts for the views, each of a motherboard's header with a `label`: what is on
/// it where the setup says so, else the header's name.
fn parts_view(parts: Vec<Part>, d: &crate::devices::DeviceSnapshot) -> Vec<Value> {
    let headers = d.drawing.as_ref().map_or(&[][..], |dr| &dr.headers[..]);
    parts
        .into_iter()
        .map(|p| {
            let label = headers.iter().find(|h| Some(&h.name) == p.header.as_ref()).map(|h| h.label.clone());
            let mut v = json!(p);
            if let Some(l) = label {
                v["label"] = json!(l);
            }
            v
        })
        .collect()
}

/// The board shape of a motherboard Candela doesn't know by name, for the device
/// views: `{shape, words, custom}` (`custom`: the user described it); `null` for
/// boards with a spec of their own and every other device.
fn board_view(d: &crate::devices::DeviceSnapshot, shape: Option<crate::config::BoardShape>) -> Value {
    use candela_core::products::asus::board;
    let unknown = d.info.kind == candela_core::DeviceKind::Motherboard && d.drawing.as_deref().is_some_and(board::is_unknown_board);
    if !unknown {
        return Value::Null;
    }
    let value = shape.unwrap_or_default().normalised();
    json!({ "shape": value, "words": value.describe(), "custom": shape.is_some() })
}

fn device_view(s: &AppState, id: &str) -> ApiResult {
    device_views(s)
        .into_iter()
        .find(|d| d["id"] == id)
        .map(Json)
        .ok_or_else(|| ApiError::not_found(format!("no device {id}")))
}

/// Whether device `id` is an HP OMEN laptop's keyboard, whose driver waits for the
/// user's asking after a call that failed or didn't answer.
pub(super) fn is_omen(s: &AppState, id: &str) -> bool {
    s.devices.snapshot().iter().any(|d| d.info.id == id && d.info.driver == candela_drivers::hp_omen_laptop::DRIVER)
}

async fn devices(State(s): St) -> Json<Value> {
    Json(Value::Array(device_views(&s)))
}

/// `GET /api/devices/unopened`: what is plugged in and couldn't be opened, and why.
async fn unopened(State(s): St) -> Json<Value> {
    Json(json!(s.devices.unopened_now()))
}

/// `POST /api/devices/rescan`: opens every device again. From this PC only.
async fn rescan(State(s): St, peer: Option<Peer>) -> ApiResult {
    from_this_pc(peer)?;
    // The user asked: memory sticks are searched for again, not only those found
    // before tested (on DDR5 boards only the parts of the search that haven't run since
    // the PC last restarted: 7.1 of docs/protocols/dram-lighting.md), and an HP OMEN
    // laptop's keyboard is looked for again after a call that failed or didn't answer.
    candela_smbus::dram_lighting::ask_new_search();
    s.devices.omen_look_again();
    let st = Arc::clone(&s);
    let notes = blocking(move || st.rescan()).await?;
    Ok(Json(json!({ "notes": notes, "devices": s.devices.len(), "lcds": s.lcds.len() })))
}

#[derive(Deserialize)]
struct DevicePatch {
    enabled: Option<bool>,
    /// Empty string restores the device's own name.
    name: Option<String>,
    placement: Option<Placement>,
    /// Replaces the whole list; `[]` removes all parts.
    parts: Option<Vec<Part>>,
    calibration: Option<Calibration>,
    /// Whether game reactions light this device.
    reactions: Option<bool>,
    /// What it shows, for a device that only takes lighting that stands still.
    still_shows: Option<StillShows>,
    /// Driver option values by key; `null` restores an option's default.
    options: Option<BTreeMap<String, Value>>,
    /// The device's link on the layout (devices with the same link move together);
    /// `""` unlinks it.
    link: Option<String>,
    /// How its 8-bit values are made: `{"gamma": "srgb" | "linear" | 1.0..=3.0,
    /// "dither": bool}`. Applies from the next frame, without a rebuild.
    output: Option<candela_core::OutputCurve>,
    /// A motherboard Candela doesn't know by name: what it looks like (see
    /// `BoardShape`); `null` goes back to an ATX board without extras.
    #[serde(default, deserialize_with = "present")]
    board: Option<Option<crate::config::BoardShape>>,
    /// `null` takes a graphics card out of its PCIe slot (and its link with the
    /// board); `POST .../gpu_in_slot` puts it in one.
    #[serde(default, deserialize_with = "present")]
    mount: Option<Option<Value>>,
}

/// A field that may be `null`: `Some(None)` for `null`, `None` when left out.
pub(crate) fn present<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

/// Most parts one device may have.
pub(crate) const MAX_PARTS: usize = 64;
/// Longest part name, in characters.
const MAX_PART_NAME: usize = 64;

/// Keeps a rectangle on the canvas as drawn (its turned outline), at least
/// [`MIN_SIZE`](candela_core::layout::MIN_SIZE) in size, with its rotation in 0..360.
fn sanitize(p: Placement) -> Placement {
    let w = p.w.clamp(candela_core::layout::MIN_SIZE, CANVAS_W);
    let h = p.h.clamp(candela_core::layout::MIN_SIZE, CANVAS_H);
    // An infinite angle (from a huge number in the JSON) has no remainder.
    let rotation = if p.rotation.is_finite() {
        p.rotation.rem_euclid(360.0)
    } else {
        0.0
    };
    let (x, y) = candela_core::layout::keep_on_canvas(p.x, p.y, w, h, rotation);
    Placement {
        x,
        y,
        w,
        h,
        rotation,
        mirror: p.mirror,
    }
}

/// A part with its rectangle sanitised like a placement, `count` at least 1 and
/// the name and group trimmed to 64 characters. A part of several zones has no
/// run. Zone and range are kept as given: a part that doesn't fit the device's
/// zones is ignored for layout until it fits again.
fn sanitize_part(p: Part) -> Part {
    let trim = |s: &str| -> String {
        let t: String = s.trim().chars().take(MAX_PART_NAME).collect();
        t.trim_end().to_string()
    };
    let zones = p.zones.filter(|n| *n > 1);
    let (start, count) = if zones.is_some() { (0, None) } else { (p.start, p.count.map(|n| n.max(1))) };
    Part {
        zones,
        start,
        count,
        name: trim(&p.name),
        group: p.group.as_deref().map(trim).filter(|g| !g.is_empty()),
        // Made of a header's and a part's name, so longer than a name.
        header: p.header.map(|h| h.trim().chars().take(4 * MAX_PART_NAME).collect::<String>()).filter(|h| !h.is_empty()),
        link: p.link.as_deref().map(trim).filter(|l| !l.is_empty()),
        placement: sanitize(p.placement),
        ..p
    }
}

/// What [`apply_options`] did: whether the zones changed, the error for the first
/// value the driver rejected (the options after it are not applied), and the
/// headset settings saved that the headset couldn't take now, with why
/// ([`crate::devices::OptionChange::pending`]).
type Applied = (bool, Option<ApiError>, BTreeMap<String, String>);

/// Applies driver options one at a time and saves each accepted value (in the
/// configuration, not yet on disk). A running device applies them on its own
/// thread; otherwise, or with `save_only`, they are only checked.
async fn apply_options(
    s: &Arc<AppState>,
    id: &str,
    options: BTreeMap<String, Value>,
    save_only: bool,
) -> Result<Applied, ApiError> {
    let mut zones_changed = false;
    let mut pending = BTreeMap::new();
    for (key, value) in options {
        let reset = value.is_null();
        let (st, id2, key2) = (Arc::clone(s), id.to_string(), key.clone());
        let result = blocking(move || {
            st.devices
                .set_option(&id2, &key2, (!reset).then_some(value), save_only)
        })
        .await?;
        let change = match result {
            Ok(change) => change,
            Err(e) => return Ok((zones_changed, Some(ApiError::bad(e)), pending)),
        };
        zones_changed |= change.zones_changed;
        if let Some(why) = change.pending {
            pending.insert(key.clone(), why);
        }
        let mut cfg = lock(&s.config);
        let saved = &mut cfg.devices.entry(id.to_string()).or_default().options;
        if reset || change.on_device {
            // Settings the device keeps itself are never saved here.
            saved.remove(&key);
        } else {
            saved.insert(key, change.value);
        }
    }
    Ok((zones_changed, None, pending))
}

async fn patch_device(
    State(s): St,
    peer: Option<Peer>,
    Path(id): Path<String>,
    ApiJson(p): ApiJson<DevicePatch>,
) -> ApiResult {
    // Driver options are the hardware's own settings, not its place in the
    // lighting: from this PC only. So is switching a device off, which takes its
    // fans and pump away from the curves and the too-hot check.
    if p.options.is_some() || p.enabled.is_some() {
        from_this_pc(peer)?;
    }
    let Some(device) = s.devices.snapshot().into_iter().find(|d| d.info.id == id) else {
        return Err(ApiError::not_found(format!("no device {id}")));
    };
    let has_own = !device.own_effects.is_empty();
    match p.still_shows {
        Some(_) if device.caps.output.still().is_none() => {
            return Err(ApiError::bad("still_shows is only for devices that take nothing but still colours"));
        }
        Some(StillShows::Effect) if !has_own => {
            return Err(ApiError::bad(format!("{} has no effects of its own", device.info.name)));
        }
        _ => {}
    }
    if p.parts.as_ref().is_some_and(|parts| parts.len() > MAX_PARTS) {
        return Err(ApiError::bad(format!("at most {MAX_PARTS} parts per device")));
    }
    if matches!(p.mount, Some(Some(_))) {
        return Err(ApiError::bad("mount takes only null; POST .../gpu_in_slot puts a graphics card in a slot"));
    }
    let reshaped = match p.board {
        Some(shape) => reshape(&s, &id, shape)?,
        None => false,
    };
    if matches!(p.mount, Some(None)) {
        crate::state::release_gpu(&mut lock(&s.config), &id);
    }
    let enabled_changed = p
        .enabled
        .is_some_and(|e| e != lock(&s.config).device(&id).enabled);
    // Options first, so a rejected value leaves the rest of the request unapplied.
    // When `enabled` changes, the rescan applies the saved values.
    let (zones_changed, rejected, pending) = match p.options {
        Some(options) => apply_options(&s, &id, options, enabled_changed).await?,
        None => (false, None, BTreeMap::new()),
    };
    let fields = rejected.is_none()
        && (p.enabled.is_some()
            || p.name.is_some()
            || p.placement.is_some()
            || p.parts.is_some()
            || p.calibration.is_some()
            || p.reactions.is_some()
            || p.still_shows.is_some()
            || p.mount.is_some()
            || reshaped);
    if fields {
        // The drawing size the placement is made for (see `DeviceSettings::drawing_mm`).
        let snap = s.devices.snapshot().into_iter().find(|d| d.info.id == id);
        let drawing_mm = snap
            .as_ref()
            .and_then(crate::state::placed_size);
        let mut cfg = lock(&s.config);
        let entry = cfg.devices.entry(id.clone()).or_default();
        if let Some(e) = p.enabled {
            entry.enabled = e;
        }
        if let Some(n) = p.name {
            let n = n.trim();
            entry.name = (!n.is_empty()).then(|| n.to_string());
        }
        if let Some(pl) = p.placement {
            entry.placement = Some(sanitize(pl));
            entry.drawing_mm = drawing_mm;
        }
        if let Some(parts) = p.parts {
            let parts = parts.into_iter().map(sanitize_part).collect();
            match snap.as_ref().filter(|d| d.info.kind == candela_core::DeviceKind::Motherboard) {
                Some(board) => crate::state::set_board_parts(entry, board, parts),
                None => entry.parts = parts,
            }
        }
        if let Some(mut c) = p.calibration {
            c.brightness = c.brightness.clamp(0.0, 1.0);
            c.balance = c.balance.map(|v| v.clamp(0.0, 1.0));
            entry.calibration = c;
        }
        if let Some(r) = p.reactions {
            entry.reactions = r;
        }
        if let Some(shows) = p.still_shows {
            entry.still_shows = (shows != StillShows::of(None, has_own)).then_some(shows);
        }
    }
    if let Some(link) = p.link.as_deref().filter(|_| rejected.is_none()) {
        let link: String = link.trim().chars().take(MAX_PART_NAME).collect();
        let mut cfg = lock(&s.config);
        cfg.devices.entry(id.clone()).or_default().link = (!link.is_empty()).then_some(link);
    }
    if let Some(curve) = p.output.filter(|_| rejected.is_none()) {
        lock(&s.config).devices.entry(id.clone()).or_default().output = curve;
        lock(&s.engine).set_output_curve(&id, curve);
    }
    // An HP OMEN laptop's keyboard turned on again: looked for again, also after a call
    // that failed or didn't answer.
    if fields && enabled_changed && p.enabled == Some(true) && is_omen(&s, &id) {
        s.devices.omen_look_again();
    }
    s.save_config();
    let rescan = fields && enabled_changed;
    if fields || zones_changed {
        let (st, id2) = (Arc::clone(&s), id.clone());
        blocking(move || {
            if rescan {
                // Also turns a screen built into the device off or on with it.
                st.rescan();
                st.bring_back_screen(&id2);
            } else {
                st.rebuild_engine();
            }
        })
        .await?;
    }
    match rejected {
        Some(e) => Err(e),
        None if pending.is_empty() => device_view(&s, &id),
        None => {
            // Saved, and sent when the headset is back: why, by option.
            let Json(mut view) = device_view(&s, &id)?;
            view["pending"] = json!(pending);
            Ok(Json(view))
        }
    }
}

/// A motherboard's new shape (`PATCH {"board": ...}`): saved, its placement fitted
/// to its drawing's new size and pump heads on its socket moved to where the socket
/// is now (see [`crate::state::reshape_board`]). Returns whether it changed.
fn reshape(s: &Arc<AppState>, id: &str, shape: Option<crate::config::BoardShape>) -> Result<bool, ApiError> {
    use candela_core::products::asus::board;
    let snap = snapshot(s, id)?;
    let unknown = snap.info.kind == candela_core::DeviceKind::Motherboard && snap.drawing.as_deref().is_some_and(board::is_unknown_board);
    if !unknown {
        return Err(ApiError::bad(format!(
            "{} isn't a motherboard Candela draws in a shape you pick: it has a drawing of its own",
            snap.info.name
        )));
    }
    let before = snap.drawing.as_ref().map_or(board::GENERIC_SIZE, |d| d.size_mm);
    let mut cfg = lock(&s.config);
    let old = cfg.device(id).board.unwrap_or_default().normalised().form.size_mm();
    let new = shape.unwrap_or_default().normalised().form.size_mm();
    let after = [before[0] * new[0] / old[0], before[1] * new[1] / old[1]];
    let was = cfg.device(id).board;
    crate::state::reshape_board(&mut cfg, id, shape, before, after);
    if cfg.device(id).board == was {
        return Ok(false);
    }
    tracing::info!("{}: drawn as {}", snap.said(), shape.unwrap_or_default().describe());
    // Pump heads on its socket go to where the socket is now.
    let link = cfg.device(id).link.clone();
    drop(cfg);
    s.apply_board_shapes();
    if let Some(link) = link {
        let snaps = s.devices.snapshot();
        let mut cfg = lock(&s.config);
        let coolers: Vec<String> = cfg
            .devices
            .iter()
            .filter(|(_, d)| d.parts.iter().any(|p| p.link.as_deref() == Some(link.as_str())))
            .map(|(k, _)| k.clone())
            .collect();
        for c in coolers {
            let socket = snaps
                .iter()
                .find(|d| d.info.id == id)
                .and_then(|d| d.drawing.as_ref()?.slots.iter().find(|x| x.kind == candela_core::layout::sockets::CPU).map(|x| x.name.clone()));
            if let Some(socket) = socket
                && let Err(why) = crate::state::seat_pumps(&mut cfg, &snaps, Some((&c, Some((id, &socket)))))
            {
                tracing::debug!("{c}: its pump head stays where it is: {why}");
            }
        }
    }
    Ok(true)
}

/// Body of `POST /api/devices/{id}/gpu_in_slot`: which slot, or the nearest free
/// one when left out.
#[derive(Deserialize, Default)]
struct SlotPick {
    /// The board's device id.
    board: Option<String>,
    /// The slot's name in the board's drawing (`"PCIEX16_1"`).
    slot: Option<String>,
}

/// `POST /api/devices/{id}/gpu_in_slot`: puts a graphics card in a PCIe x16 slot of
/// a motherboard on the layout, along the slot at the board's scale, and links it
/// with the board so it moves with it. Body `{}` for the free slot nearest to the
/// card, or `{"board": id, "slot": name}`.
async fn gpu_in_slot(State(s): St, Path(id): Path<String>, ApiJson(pick): ApiJson<SlotPick>) -> ApiResult {
    let snaps = s.devices.snapshot();
    let Some(dev) = snaps.iter().find(|d| d.info.id == id) else {
        return Err(ApiError::not_found(format!("no device {id}")));
    };
    let choice = match (pick.board.as_deref(), pick.slot.as_deref()) {
        (Some(b), Some(n)) => Some((b, n)),
        (None, None) => None,
        _ => return Err(ApiError::bad("give both board and slot, or neither")),
    };
    let result = crate::state::seat_gpu(&mut lock(&s.config), &snaps, &id, choice);
    if let Err(why) = result {
        return Err(ApiError::bad(format!("Couldn't put {} in a PCIe slot: {why}", dev.info.name)));
    }
    s.save_config();
    let st = Arc::clone(&s);
    blocking(move || st.rebuild_engine()).await?;
    device_view(&s, &id)
}

/// `DELETE /api/devices/{id}/gpu_in_slot`: takes a graphics card out of its PCIe
/// slot; it stays where it is, no longer moving with the board.
async fn gpu_out_of_slot(State(s): St, Path(id): Path<String>) -> ApiResult {
    snapshot(&s, &id)?;
    if crate::state::release_gpu(&mut lock(&s.config), &id) {
        s.save_config();
        let st = Arc::clone(&s);
        blocking(move || st.rebuild_engine()).await?;
    }
    device_view(&s, &id)
}

/// `POST /api/shutdown`: stops the service the proper way (each device handed back
/// to its own effect, LCD screens to their own picture), unlike ending the process.
/// From this PC only. The answer says whether a screen's memory or a device's firmware
/// is being written (`flash_busy`): the stop then waits for it, up to `flash_wait_s`
/// seconds, and whoever waits for the process must wait as long and not end it.
/// `firmware_busy`: it is a manufacturer's package's firmware, which Setup and the
/// uninstaller don't wait for but refuse.
async fn shutdown(State(s): St, peer: Option<Peer>) -> ApiResult {
    from_this_pc(peer)?;
    tracing::info!("asked to quit");
    let answer = stopping(&s);
    s.shutdown.store(true, Ordering::SeqCst);
    s.shutdown_notify.notify_waiters();
    s.stop.notify_one();
    Ok(Json(answer))
}

/// The answer to a request that stops the service: whether the stop waits for a
/// screen's memory or a device's firmware, and how long at most.
fn stopping(s: &AppState) -> Value {
    let wait = s.flash_wait().as_secs();
    json!({ "ok": true, "flash_busy": s.flash_busy(), "flash_wait_s": wait, "firmware_busy": s.makers.firmware_busy() })
}

#[derive(Deserialize)]
struct StopConflict {
    app: String,
    /// The processes the user saw and confirmed (as `conflicts` lists them); only
    /// these are ended.
    processes: Vec<String>,
}

/// The address a request came from (set by the server for every connection).
pub(crate) type Peer = axum::Extension<axum::extract::ConnectInfo<std::net::SocketAddr>>;

/// Both ends of a connection, as the server takes it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ConnAddrs {
    peer: std::net::SocketAddr,
    local: Option<std::net::SocketAddr>,
}

impl axum::extract::connect_info::Connected<axum::serve::IncomingStream<'_, listener::Capped>> for ConnAddrs {
    fn connect_info(stream: axum::serve::IncomingStream<'_, listener::Capped>) -> Self {
        ConnAddrs {
            peer: *stream.remote_addr(),
            local: stream.io().local_addr().ok(),
        }
    }
}

impl ConnAddrs {
    /// The address that was asked for: `localhost` from this PC, else this PC's own
    /// address the connection came in on, with the port (`None`: not known).
    pub(crate) fn asked(self) -> Option<String> {
        let local = self.local?;
        Some(if on_this_pc(&self.as_seen()) {
            format!("localhost:{}", local.port())
        } else {
            std::net::SocketAddr::new(local.ip().to_canonical(), local.port()).to_string()
        })
    }

    /// The peer as the checks for this PC see it. A connection from this PC's own
    /// address to itself counts as loopback: a service bound to a LAN address
    /// (`192.168.1.20:7733`) sees the PC's own requests (the tray, `candela open`,
    /// the update trial's check) come from that address. Only this PC can open such
    /// a connection: a remote host can't finish a TCP handshake with this PC's own
    /// address as its source, since the answer never leaves the PC.
    pub(crate) fn as_seen(self) -> std::net::SocketAddr {
        use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
        let ip = self.peer.ip().to_canonical();
        if !ip.is_loopback() && self.local.is_some_and(|l| l.ip().to_canonical() == ip) {
            let lo: IpAddr = if ip.is_ipv4() {
                Ipv4Addr::LOCALHOST.into()
            } else {
                Ipv6Addr::LOCALHOST.into()
            };
            return SocketAddr::new(lo, self.peer.port());
        }
        self.peer
    }
}

/// Gives every request its peer address ([`Peer`]), as [`ConnAddrs::as_seen`]
/// says it.
async fn record_peer(mut req: Request, next: axum::middleware::Next) -> Response {
    if let Some(axum::extract::ConnectInfo(c)) = req
        .extensions()
        .get::<axum::extract::ConnectInfo<ConnAddrs>>()
        .copied()
    {
        req.extensions_mut()
            .insert(axum::extract::ConnectInfo(c.as_seen()));
    }
    next.run(req).await
}

/// Whether a request from `addr` comes from this PC: a loopback address, also as
/// an IPv4-mapped IPv6 one (how a service bound to `[::]` sees 127.0.0.1).
pub(crate) fn on_this_pc(addr: &std::net::SocketAddr) -> bool {
    addr.ip().to_canonical().is_loopback()
}

/// Refuses requests from other computers (the service may listen on the network
/// with `bind`): changing the system and reading private data are for this PC
/// only. A request without a peer address is refused too (the server records one
/// for every connection; in-process tests add it).
pub(crate) fn from_this_pc(peer: Option<Peer>) -> Result<(), ApiError> {
    match peer {
        Some(axum::Extension(axum::extract::ConnectInfo(addr))) if on_this_pc(&addr) => Ok(()),
        _ => Err(ApiError::forbidden("only possible from the PC Candela runs on")),
    }
}

/// Refuses, in demo mode, what would change this PC itself rather than
/// Candela's own settings or its devices: starting with Windows, installing,
/// ending or keeping back other programs, administrator rights, the games'
/// libraries in Windows' folders. 409, so the page says why.
pub(crate) fn not_in_a_demo(s: &AppState) -> Result<(), ApiError> {
    if s.overrides.demo(&lock(&s.config)) {
        return Err(ApiError::conflict("demo mode changes nothing on this PC: start Candela without --demo for this"));
    }
    Ok(())
}

/// Reads a request body as `T`, 422 naming the place where it doesn't fit, and
/// refuses numbers `T` can't hold with 400: 1e39 becomes infinite in an `f32`,
/// which the configuration file can't keep.
pub(crate) fn parse_checked<T: DeserializeOwned + Serialize>(body: Value) -> Result<T, ApiError> {
    let parsed: T = serde_path_to_error::deserialize(&body)
        .map_err(|e| ApiError(StatusCode::UNPROCESSABLE_ENTITY, e.to_string()))?;
    crate::config::check_numbers(&body, &parsed).map_err(ApiError::bad)?;
    Ok(parsed)
}

#[derive(Deserialize)]
struct LogQuery {
    #[serde(default = "default_log_lines")]
    lines: usize,
}

fn default_log_lines() -> usize {
    300
}

/// `GET /api/log?lines=300`: the service's last log lines (at most
/// [`crate::logging::KEEP_LINES`]), oldest first. From this PC only: the log names
/// devices, folders and programs.
async fn get_log(peer: Option<Peer>, axum::extract::Query(q): axum::extract::Query<LogQuery>) -> ApiResult {
    from_this_pc(peer)?;
    let lines = crate::logging::recent(q.lines.clamp(1, crate::logging::KEEP_LINES));
    Ok(Json(json!({ "lines": lines, "status": crate::logging::status() })))
}

/// What a page that failed tells the log: the error's message (its first line),
/// and the file and line where it was thrown.
#[derive(Deserialize)]
struct PageError {
    #[serde(default)]
    message: String,
    #[serde(default)]
    file: String,
    #[serde(default)]
    line: u32,
}

/// The most page errors the log takes in an hour, and the longest message and file.
const PAGE_ERRORS_AN_HOUR: usize = 10;
const PAGE_ERROR_CHARS: usize = 300;

/// Whether one more page error goes into the log now: at most
/// [`PAGE_ERRORS_AN_HOUR`] in the last hour (`times`, which it keeps).
fn page_error_turn(times: &mut std::collections::VecDeque<std::time::Instant>, now: std::time::Instant) -> bool {
    while times.front().is_some_and(|t| now.duration_since(*t) >= std::time::Duration::from_secs(3600)) {
        times.pop_front();
    }
    if times.len() >= PAGE_ERRORS_AN_HOUR {
        return false;
    }
    times.push_back(now);
    true
}

/// One line of a page error's text: its first line, without control characters,
/// at most [`PAGE_ERROR_CHARS`] long.
fn page_error_text(text: &str) -> String {
    let first = text.lines().next().unwrap_or_default();
    let clean: String = first.chars().filter(|c| !c.is_control()).collect();
    match clean.char_indices().nth(PAGE_ERROR_CHARS) {
        Some((at, _)) => format!("{}…", &clean[..at]),
        None => clean,
    }
}

/// `POST /api/log/page-error` with `{"message", "file", "line"}`: the website
/// tells the log about an error that broke a page, so a problem report has it
/// (the window has no console to look in). At most ten an hour; from this PC
/// only, like the log itself. Answers 204 either way.
async fn page_error(peer: Option<Peer>, ApiJson(e): ApiJson<PageError>) -> Result<StatusCode, ApiError> {
    from_this_pc(peer)?;
    static TIMES: std::sync::Mutex<std::collections::VecDeque<std::time::Instant>> =
        std::sync::Mutex::new(std::collections::VecDeque::new());
    if page_error_turn(&mut lock(&TIMES), std::time::Instant::now()) {
        tracing::warn!(
            // Quoted: a problem report leaves out quoted text, which may be the user's.
            "a page failed: {:?} ({}:{})",
            page_error_text(&e.message),
            page_error_text(&e.file),
            e.line
        );
    }
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /api/components`: every component (Candela's own and the user's), with the notes about files that couldn't be used.
async fn components_list(State(s): St) -> ApiResult {
    let st = Arc::clone(&s);
    let (_, notes) = blocking(move || crate::components::load(&crate::components::dir(&st))).await?;
    Ok(Json(json!({ "components": crate::components::list(), "notes": notes })))
}

/// `GET /api/components/{id}`: the component's file as JSON, where it comes from,
/// and its LEDs for a preview.
async fn component_get(Path(id): Path<String>) -> ApiResult {
    let set = candela_core::products::component::registry();
    let r = set.get(&id).ok_or_else(|| ApiError::not_found(format!("no component {id}")))?;
    Ok(Json(json!({
        "component": &*r.def,
        "source": r.source,
        "preview": crate::components::preview(&r.def),
    })))
}

/// `POST /api/components/check`: checks a component without saving it and returns
/// its LEDs, for the editor.
async fn components_check(ApiJson(body): ApiJson<Value>) -> ApiResult {
    let def: candela_core::products::component::ComponentDef =
        serde_json::from_value(body).map_err(|e| ApiError::bad(format!("not a component: {e}")))?;
    def.validate().map_err(ApiError::bad)?;
    Ok(Json(json!({ "ok": true, "preview": crate::components::preview(&def) })))
}

/// `PUT /api/components/{id}`: saves the user's component (the body's `id` must be
/// `id`), puts it in use and looks for devices again so controllers pick it up.
/// From this PC only, like importing a file: it writes one.
async fn component_put(
    State(s): St,
    peer: Option<Peer>,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult {
    from_this_pc(peer)?;
    let def: candela_core::products::component::ComponentDef =
        serde_json::from_value(body).map_err(|e| ApiError::bad(format!("not a component: {e}")))?;
    if def.id != id {
        return Err(ApiError::bad(format!("the component's id is {:?}, not {id:?}", def.id)));
    }
    let st = Arc::clone(&s);
    let notes = blocking(move || -> Result<Vec<String>, String> {
        crate::components::save(&st, &def)?;
        let mut notes = crate::components::reload(&st);
        notes.extend(st.rescan());
        Ok(notes)
    })
    .await?
    .map_err(ApiError::bad)?;
    Ok(Json(json!({ "ok": true, "notes": notes })))
}

/// `DELETE /api/components/{id}`: deletes the user's component, then looks for devices again. From this PC only.
async fn component_delete(State(s): St, peer: Option<Peer>, Path(id): Path<String>) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    let notes = blocking(move || -> Result<Vec<String>, String> {
        crate::components::delete(&st, &id)?;
        let mut notes = crate::components::reload(&st);
        notes.extend(st.rescan());
        Ok(notes)
    })
    .await?
    .map_err(ApiError::bad)?;
    Ok(Json(json!({ "ok": true, "notes": notes })))
}

/// `GET /api/chroma`: the games that light the devices, how they reach Candela and
/// Candela's game libraries in the system folders.
async fn chroma_status(State(s): St) -> ApiResult {
    let st = Arc::clone(&s);
    Ok(Json(blocking(move || st.chroma.status()).await?))
}

/// `POST /api/chroma/test`: shows the test pattern for a few seconds, as a Chroma
/// game would, to check how the grids land on the devices. From this PC only.
async fn chroma_test(State(s): St, peer: Option<Peer>) -> ApiResult {
    from_this_pc(peer)?;
    s.chroma.hub.start_test(std::time::Instant::now());
    Ok(Json(json!({ "ok": true, "seconds": candela_games::chroma::TEST_DURATION.as_secs() })))
}

#[derive(Deserialize)]
struct ChromaLibraryAction {
    /// `install` or `remove`.
    action: String,
    /// Whose library Candela's stands in for.
    #[serde(default)]
    source: candela_core::LightingSdk,
}

/// `POST /api/chroma/library` with `{"action": "install"}` or `"remove"`, and
/// `"source"` (`razer` if missing, `logitech` or `lightfx`): puts Candela's library
/// for those games into Windows' system folders, where they look for the maker's, or
/// takes it out. Needs admin mode. From this PC only.
async fn chroma_library(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<ChromaLibraryAction>) -> ApiResult {
    from_this_pc(peer)?;
    not_in_a_demo(&s)?;
    let ChromaLibraryAction { action, source } = body;
    let done = blocking(move || match action.as_str() {
        "install" => crate::chroma::library::install(source),
        "remove" => crate::chroma::library::remove(source),
        other => Err(format!("unknown action {other:?} (install or remove)")),
    })
    .await?;
    let notes = done.map_err(ApiError::bad)?;
    let st = Arc::clone(&s);
    let status = blocking(move || st.chroma.status()).await?;
    Ok(Json(json!({ "ok": true, "notes": notes, "status": status })))
}

/// `POST /api/conflicts/stop` with `{"app": "L-Connect", "processes": [...]}`: ends
/// those processes of that lighting program and stops its Windows services among
/// them (Windows asks for administrator rights if they need them), then looks for
/// devices again. From this PC only.
async fn stop_conflict(
    State(s): St,
    peer: Option<Peer>,
    ApiJson(body): ApiJson<StopConflict>,
) -> ApiResult {
    from_this_pc(peer)?;
    not_in_a_demo(&s)?;
    let StopConflict { app, processes } = body;
    // The user's click: "Keep it stopped" starts over after giving up.
    if let Some(name) = crate::vendors::name_of(&app) {
        s.system.startups.stopped.reset(name);
    }
    let result = blocking(move || crate::vendors::stop(&app, &processes)).await?.map_err(ApiError::bad)?;
    if !result.stopped.is_empty() {
        let st = Arc::clone(&s);
        blocking(move || {
            // Give the devices a moment to be let go of.
            std::thread::sleep(std::time::Duration::from_millis(800));
            st.rescan();
        })
        .await?;
    }
    Ok(Json(json!(result)))
}

/// `GET /api/conflicts/autostart?app=iCUE`: what of that lighting program starts
/// with Windows, as `programs[].autostart` of `GET /api/system` (for the Devices
/// page's confirmation). From this PC only: it names installed programs.
async fn conflict_autostart(
    State(s): St,
    peer: Option<Peer>,
    axum::extract::Query(q): axum::extract::Query<HashMap<String, String>>,
) -> ApiResult {
    from_this_pc(peer)?;
    let app = q.get("app").map(String::as_str).unwrap_or("");
    let app = crate::vendors::name_of(app).ok_or_else(|| ApiError::bad(format!("unknown program {app:?}")))?;
    let st = Arc::clone(&s);
    let view = blocking(move || crate::vendor_startup::views(&st, &[app]).remove(app)).await?;
    Ok(Json(json!({ "app": app, "autostart": view })))
}

/// `POST /api/conflicts/autostart` with `{"app": "iCUE", "start_with_windows":
/// false, "entries": [...], "services": "manual"}`: keeps that lighting program
/// from starting with Windows (the entries the user confirmed) and remembers it,
/// or with `true` puts back everything Candela changed for it. Windows only; from
/// this PC only, like Stop.
async fn set_conflict_autostart(
    State(s): St,
    peer: Option<Peer>,
    ApiJson(change): ApiJson<crate::vendor_startup::Change>,
) -> ApiResult {
    from_this_pc(peer)?;
    not_in_a_demo(&s)?;
    let st = Arc::clone(&s);
    let done = blocking(move || crate::vendor_startup::apply(&st, change)).await?;
    Ok(Json(done.map_err(ApiError::bad)?))
}

/// `POST /api/conflicts/keep-stopped` with `{"app": "iCUE", "keep_stopped":
/// true}`: Candela ends that lighting program whenever it starts again, or with
/// `false` no longer does. From this PC only, like Stop.
async fn set_conflict_keep_stopped(
    State(s): St,
    peer: Option<Peer>,
    ApiJson(change): ApiJson<crate::vendor_startup::keep_stopped::Change>,
) -> ApiResult {
    from_this_pc(peer)?;
    not_in_a_demo(&s)?;
    let st = Arc::clone(&s);
    let done = blocking(move || crate::vendor_startup::keep_stopped::set(&st, change)).await?;
    Ok(Json(done.map_err(ApiError::bad)?))
}

/// `POST /api/admin` (Windows): has Candela run with administrator rights from now
/// on, which RAM lighting needs. Sets up the login task as Settings does unless
/// this account has it on for this copy (Windows asks the user first), checks it
/// afterwards, then restarts through it.
async fn run_as_admin(State(s): St, peer: Option<Peer>) -> ApiResult {
    from_this_pc(peer)?;
    #[cfg(windows)]
    {
        use crate::winctl;
        if winctl::is_admin() == Some(true) {
            return Err(ApiError::bad("Candela already runs with administrator rights"));
        }
        not_in_a_demo(&s)?;
        blocking(|| -> Result<(), String> {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            // Never from a folder this account can change without the rights, through
            // a new login task or one made before Candela checked (see elevation.rs).
            if let Some(why) = exe.parent().and_then(crate::elevation::admin_task_refusal) {
                return Err(why.to_string());
            }
            // As Settings › General's "With administrator rights": a task that is off or
            // starts another copy is set up anew, and one the prompt made for another
            // account doesn't count (see `autostart::task_made`).
            use crate::system::autostart::{self, Change, ServiceMode};
            autostart::change(Change { service: Some(ServiceMode::Admin), app: None })?;
            let pid = std::process::id().to_string();
            winctl::spawn_detached(&exe, &["--restart-via-task".into(), pid]).map_err(|e| e.to_string())
        })
        .await?
        .map_err(ApiError::bad)?;
        // Answer first, then stop; the helper starts Candela again with the rights
        // (and this run's emergency service ends with it).
        tracing::info!("restarting with administrator rights");
        crate::guard::new_service_follows();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(400)).await;
            s.shutdown.store(true, Ordering::SeqCst);
            s.shutdown_notify.notify_waiters();
            s.stop.notify_one();
        });
        Ok(Json(json!({ "ok": true, "restarting": true })))
    }
    #[cfg(not(windows))]
    {
        let _ = s;
        Err(ApiError::bad("administrator rights are set up this way on Windows only"))
    }
}

/// `GET /api/update`: the version, the newest release found and what the updater does.
async fn update_status(State(s): St) -> Json<Value> {
    let mut v = json!(s.updates.status());
    let mut packages = s.makers.waiting();
    packages.extend(crate::makers::firmware::waiting(&s));
    v["packages"] = json!(packages);
    v["firmware"] = json!(crate::makers::firmware::is_open(&s));
    Json(v)
}

/// `GET /api/update/notes?version=0.1.18`: one release's notes (this version's
/// without `version`), from GitHub, for "What's new" after an update. GitHub is
/// asked for a few versions a minute at most (429 past that); answers are kept.
async fn update_notes(State(s): St, axum::extract::Query(q): axum::extract::Query<HashMap<String, String>>) -> ApiResult {
    let st = Arc::clone(&s);
    let version = q.get("version").cloned().filter(|v| !v.trim().is_empty());
    let notes = blocking(move || crate::update::release_notes(&st, version.as_deref())).await?;
    match notes {
        Ok(n) => Ok(Json(json!(n))),
        Err(e) if e.contains("not a version") => Err(ApiError::bad(e)),
        Err(e) if e == crate::update::NOTES_LATER => Err(ApiError(StatusCode::TOO_MANY_REQUESTS, e)),
        Err(e) => Err(ApiError(StatusCode::BAD_GATEWAY, format!("the release notes could not be fetched: {e}"))),
    }
}

/// `POST /api/update/check`: looks for a new version now. From this PC only.
async fn update_check(State(s): St, peer: Option<Peer>) -> ApiResult {
    from_this_pc(peer)?;
    s.updates.request_check();
    Ok(Json(json!(s.updates.status())))
}

/// `GET /api/update/versions`: the versions that can be installed over this one,
/// newest first, older ones too, with their known problems. GitHub is asked at most
/// every ten minutes.
async fn update_versions(State(s): St) -> ApiResult {
    let st = Arc::clone(&s);
    let list = blocking(move || crate::update::version_list(&st)).await?;
    let list = list.map_err(|e| ApiError(StatusCode::BAD_GATEWAY, format!("the versions could not be listed: {e}")))?;
    Ok(Json(json!({ "current": env!("CARGO_PKG_VERSION"), "versions": list })))
}

#[derive(Deserialize)]
struct UpdateChoice {
    version: String,
    choice: crate::update::Decide,
}

/// `POST /api/update/choice` with `{"version": "0.3.0", "choice": "later"}`: `later`
/// (asked again in a week), `skip` (never again) or `offer` (as if nothing had been
/// decided), about the version available. From this PC only.
async fn update_choice(State(s): St, peer: Option<Peer>, ApiJson(b): ApiJson<UpdateChoice>) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    blocking(move || crate::update::decide(&st, &b.version, b.choice)).await?.map_err(ApiError::bad)?;
    Ok(Json(json!(s.updates.status())))
}

/// The body of an install: none, or `{"version": "0.2.0", "settings": true}` for a
/// version from the list, with the settings of the newest backup made with it.
#[derive(Default, Deserialize)]
struct InstallBody {
    version: Option<String>,
    #[serde(default)]
    settings: bool,
}

/// The version an install's body names, checked against the list.
async fn wanted_version(s: &Arc<AppState>, body: &Bytes) -> Result<Option<crate::update::Wanted>, ApiError> {
    let b: InstallBody = if body.is_empty() {
        InstallBody::default()
    } else {
        serde_json::from_slice(body).map_err(|e| ApiError::bad(e.to_string()))?
    };
    let Some(version) = b.version else {
        return Ok(None);
    };
    let st = Arc::clone(s);
    blocking(move || crate::update::wanted(&st, &version, b.settings)).await?.map(Some).map_err(ApiError::bad)
}

/// `POST /api/update/install`: installs the newest release, or the version the body
/// names ([`InstallBody`]), and restarts the service (not where only administrators can
/// change Candela's folder: `needs_admin`). From this PC only, not in a demo.
async fn update_install(State(s): St, peer: Option<Peer>, body: Bytes) -> ApiResult {
    from_this_pc(peer)?;
    not_in_a_demo(&s)?;
    let wanted = wanted_version(&s, &body).await?;
    s.updates.request_install(wanted);
    Ok(Json(json!(s.updates.status())))
}

/// `POST /api/update/install_admin` (Windows): the same where only administrators can
/// change Candela's folder (`needs_admin`): `candela update --install` runs with
/// administrator rights (Windows asks first), then the service restarts into the new
/// version. Answers with the status at once. From this PC only, like `/api/admin`: it
/// brings up a Windows prompt and runs a program with those rights.
async fn update_install_admin(State(s): St, peer: Option<Peer>, body: Bytes) -> ApiResult {
    from_this_pc(peer)?;
    not_in_a_demo(&s)?;
    let wanted = wanted_version(&s, &body).await?;
    let st = Arc::clone(&s);
    blocking(move || crate::update::request_admin_install(&st, wanted))
        .await?
        .map_err(|r| if r.busy { ApiError::busy(r.message) } else { ApiError::bad(r.message) })?;
    Ok(Json(json!(s.updates.status())))
}

/// `POST /api/devices/{id}/refresh`: the device reads again what it keeps itself
/// (a mouse's settings and battery); returns the device.
/// `POST /api/devices/{id}/split_rows`: kept for older pages. A device that comes
/// in rows (a hub's ports) is always placed as its rows, each on its own (see
/// [`crate::state::place_rows`]); this makes sure of that now and returns the
/// device. Rows already placed stay where they are.
async fn split_rows(State(s): St, Path(id): Path<String>) -> ApiResult {
    let snap = snapshot(&s, &id)?;
    if !snap.drawing.as_ref().is_some_and(|d| d.groups.len() > 1) {
        return Err(ApiError::bad(format!(
            "{} has no rows to split into (a hub needs fans on at least two ports)",
            snap.info.name
        )));
    }
    let st = Arc::clone(&s);
    blocking(move || st.rebuild_engine()).await?;
    device_view(&s, &id)
}

/// Body of `POST /api/devices/{id}/pump_on_socket`: which socket, or the nearest
/// free one when left out.
#[derive(Deserialize, Default)]
struct SocketPick {
    /// The board's device id.
    board: Option<String>,
    /// The socket's name on the board (`"AM5"`, `"CPU2"`).
    socket: Option<String>,
}

/// `POST /api/devices/{id}/pump_on_socket`: puts the device's pump head (an AIO's)
/// on a motherboard's CPU socket on the layout, centred at its real size, and links
/// it with the board so moving the board takes it along. The rest of the device
/// stays where it is. Body `{}` for the free socket nearest to the pump, or
/// `{"board": id, "socket": name}`.
async fn pump_on_socket(State(s): St, Path(id): Path<String>, ApiJson(pick): ApiJson<SocketPick>) -> ApiResult {
    let snaps = s.devices.snapshot();
    let Some(dev) = snaps.iter().find(|d| d.info.id == id) else {
        return Err(ApiError::not_found(format!("no device {id}")));
    };
    let choice = match (pick.board.as_deref(), pick.socket.as_deref()) {
        (Some(b), Some(n)) => Some((b, n)),
        (None, None) => None,
        _ => return Err(ApiError::bad("give both board and socket, or neither")),
    };
    let result = crate::state::seat_pumps(&mut lock(&s.config), &snaps, Some((&id, choice)));
    if let Err(why) = result {
        return Err(ApiError::bad(format!("Couldn't put the pump head of {} on a CPU socket: {why}", dev.info.name)));
    }
    s.save_config();
    let st = Arc::clone(&s);
    blocking(move || st.rebuild_engine()).await?;
    device_view(&s, &id)
}

async fn refresh_device(State(s): St, Path(id): Path<String>) -> ApiResult {
    if !s.devices.snapshot().iter().any(|d| d.info.id == id) {
        return Err(ApiError::not_found(format!("no device {id}")));
    }
    let (st, id2) = (Arc::clone(&s), id.clone());
    blocking(move || st.devices.refresh(&id2))
        .await?
        .map_err(ApiError::bad)?;
    keep_changed_on_device(&s, &id);
    device_view(&s, &id)
}

/// Saves the settings a device changed by itself after somebody pressed something on its
/// page (`before`: how they were), as if the user had set them.
fn keep_changed_by_page(s: &AppState, id: &str, before: &[candela_core::DeviceOption]) {
    let Some(d) = s.devices.snapshot().into_iter().find(|d| d.info.id == id) else { return };
    let changed = |o: &&candela_core::DeviceOption| !o.on_device && before.iter().any(|b| b.key == o.key && b.value != o.value);
    let new: Vec<(String, Value)> = d.options.iter().filter(changed).map(|o| (o.key.clone(), o.value.clone())).collect();
    if new.is_empty() {
        return;
    }
    lock(&s.config).devices.entry(id.to_string()).or_default().options.extend(new);
    s.save_config();
}

/// An Elgato Wave's settings can be changed on the device itself (its dial, its mute
/// button): what was just read replaces the saved value, so that the next restore
/// doesn't bring back an old level. Not while Wave Link runs: then the values are that
/// program's.
fn keep_changed_on_device(s: &AppState, id: &str) {
    let Some(d) = s.devices.snapshot().into_iter().find(|d| d.info.id == id) else {
        return;
    };
    if d.info.driver != candela_drivers::elgato_wave::DRIVER || s.devices.managed_by(&d.info.vendor).is_some() {
        return;
    }
    let mut changed = false;
    if let Some(saved) = lock(&s.config).devices.get_mut(id) {
        for o in d.options {
            let audio = o.group.as_deref() == Some(candela_core::OPTION_GROUP_AUDIO);
            if !audio || o.on_device || o.value.is_null() {
                continue;
            }
            if let Some(v) = saved.options.get_mut(&o.key).filter(|v| **v != o.value) {
                *v = o.value;
                changed = true;
            }
        }
    }
    if changed {
        s.save_config();
    }
}

/// `POST /api/devices/{id}/detect`: the device reads what is plugged into it ("Detect
/// connected devices"); returns the report (`candela_core::Attached`). Only reads:
/// nothing is set or saved, on the device or in the settings; the user sets the
/// device up with what it found.
async fn detect_attached(State(s): St, Path(id): Path<String>) -> ApiResult {
    use crate::devices::AskError;
    let st = Arc::clone(&s);
    let found = blocking(move || st.devices.detect(&id)).await?.map_err(|e| match e {
        AskError::NoDevice => ApiError::not_found("no such device"),
        AskError::Unsupported(m) | AskError::Failed(m) => ApiError::bad(m),
    })?;
    Ok(Json(json!(found)))
}

#[derive(Deserialize)]
struct ZoneSize {
    led_count: usize,
}

async fn resize_zone(
    State(s): St,
    Path((id, zone)): Path<(String, usize)>,
    ApiJson(z): ApiJson<ZoneSize>,
) -> ApiResult {
    let (st, id2) = (Arc::clone(&s), id.clone());
    let zones = blocking(move || st.devices.resize_zone(&id2, zone, z.led_count))
        .await?
        .map_err(ApiError::bad)?;
    lock(&s.config)
        .devices
        .entry(id)
        .or_default()
        .zone_sizes
        .insert(zone, z.led_count);
    s.save_config();
    let st = Arc::clone(&s);
    blocking(move || st.rebuild_engine()).await?;
    Ok(Json(json!({ "zones": zones })))
}

/// One device's snapshot, or 404.
fn snapshot(s: &AppState, id: &str) -> Result<crate::devices::DeviceSnapshot, ApiError> {
    s.devices
        .snapshot()
        .into_iter()
        .find(|d| d.info.id == id)
        .ok_or_else(|| ApiError::not_found(format!("no device {id}")))
}

/// `GET /api/devices/{id}/drawing`: the product drawing with every LED (a generic
/// one for products without a drawing), with the layout generation and the LCD
/// whose picture goes in its screen.
async fn device_drawing(State(s): St, Path(id): Path<String>) -> ApiResult {
    let snap = snapshot(&s, &id)?;
    let mut drawing = match &snap.drawing {
        Some(d) => (**d).clone(),
        None => generic::drawing(snap.info.kind, &snap.zones),
    };
    let mut round = false;
    if let Some(screen) = &mut drawing.screen {
        if screen.pairs_with.is_empty() {
            let lcds: Vec<String> = s.lcds.snapshot().into_iter().map(|l| l.id).collect();
            // Its own LCD, or the LCD of the same product when exactly one is there.
            if let Some(id) = crate::lcd::linked_lcd(screen, &lcds) {
                screen.lcd = Some(id);
            }
        } else {
            // A screen of its own beside it (an ELITE LCD cap): the one it is paired
            // with, if any. Those screens are round.
            let cfg = lock(&s.config).clone();
            let pairs = s.screen_pairs(&cfg, &s.devices.snapshot());
            crate::lcd::pairing::resolve(screen, &id, &pairs);
            round = true;
        }
    }
    let mut v = serde_json::to_value(&drawing).map_err(ApiError::internal)?;
    if round {
        v["screen"]["round"] = json!(true);
    }
    v["gen"] = json!(s.layout_gen.load(Ordering::Relaxed));
    Ok(Json(v))
}

/// `GET /api/devices/{id}/setup`: the device's structured setup, or 404.
async fn get_setup(State(s): St, Path(id): Path<String>) -> ApiResult {
    let snap = snapshot(&s, &id)?;
    let setup = snap
        .setup
        .ok_or_else(|| ApiError::not_found(format!("{} has no setup", snap.info.name)))?;
    Ok(Json(json!(setup)))
}

/// `PUT /api/devices/{id}/setup`: `{"value": {...}}` (or the value itself). Applied
/// on the device's thread, saved, and the layout rebuilt; returns the device.
///
/// A monitor backlight's screen-ambience layers in every profile that still hold
/// the old setup's edge map get the new one (see `EdgeMaps::follow`).
///
/// For the shared channel setup (parts on plain LED ports, `led_channels`), a
/// part's `fan` must name a fan channel the fan page lists (`<device id>/<channel
/// id>`), and the LED counts saved for the device's zones go: the setup sets them
/// from then on.
async fn put_setup(State(s): St, Path(id): Path<String>, ApiJson(body): ApiJson<Value>) -> ApiResult {
    let value = match body {
        Value::Object(mut m) if m.contains_key("value") && !m.contains_key("channels") => {
            m.remove("value").unwrap_or(Value::Null)
        }
        other => other,
    };
    let setup = snapshot(&s, &id)?.setup;
    let channels = setup
        .as_ref()
        .is_some_and(|setup| candela_core::products::channels::is_kind(&setup.kind));
    // A monitor backlight's strips as they were placed: ambience layers that still
    // hold those places get the new ones.
    let ls100_maps = |value: &Value| Ls100Setup::parse(value).ok().map(|p| Ls100::new(p).edge_maps(&id));
    let old_maps = setup
        .filter(|setup| setup.kind == ls100::SETUP_KIND)
        .and_then(|setup| ls100_maps(&setup.value));
    if channels {
        let refs = fan_refs(&value);
        if !refs.is_empty() {
            let st = Arc::clone(&s);
            let missing = blocking(move || {
                refs.into_iter().find(|r| {
                    r.rsplit_once('/')
                        .is_none_or(|(device, channel)| !crate::fans::has_channel(&st, device, channel))
                })
            })
            .await?;
            if let Some(r) = missing {
                return Err(ApiError::bad(format!("no fan {r}: a part's fan names a fan channel, <device id>/<channel id>")));
            }
        }
    }
    let (st, id2) = (Arc::clone(&s), id.clone());
    let applied = blocking(move || st.devices.set_setup(&id2, &value))
        .await?
        .map_err(|e| match e {
            crate::devices::SetupError::NotFound(m) => ApiError::not_found(m),
            crate::devices::SetupError::Invalid(m) => ApiError::bad(m),
        })?;
    let maps = old_maps.zip(ls100_maps(&applied));
    if let Some((old, new)) = &maps
        && update_scene(&s, |scene| new.follow(old, &id, scene)).is_err()
    {
        tracing::warn!("{id}: the screen ambience layers didn't take the new strips");
    }
    {
        let active = lock(&s.profile).active.clone();
        let mut cfg = lock(&s.config);
        if let Some((old, new)) = &maps {
            for (_, scene) in cfg.profiles.iter_mut().filter(|(name, _)| **name != active) {
                new.follow(old, &id, scene);
            }
        }
        let entry = cfg.devices.entry(id.clone()).or_default();
        entry.setup = Some(applied);
        if channels {
            entry.zone_sizes.clear();
        }
    }
    s.save_config();
    let st = Arc::clone(&s);
    blocking(move || st.rebuild_engine()).await?;
    device_view(&s, &id)
}

/// The `fan` of every part of a channel setup.
fn fan_refs(value: &Value) -> Vec<String> {
    value["channels"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c["devices"].as_array())
        .flatten()
        .filter_map(|e| e["fan"].as_str())
        .map(str::trim)
        .filter(|f| !f.is_empty())
        .map(str::to_string)
        .collect()
}

/// `GET /api/devices/{id}/edge_map`: screen-ambience edge maps from a monitor
/// backlight's setup, one entry per strip on a monitor edge (front view).
async fn edge_map(State(s): St, Path(id): Path<String>) -> ApiResult {
    let snap = snapshot(&s, &id)?;
    let setup = snap
        .setup
        .filter(|setup| setup.kind == ls100::SETUP_KIND)
        .ok_or_else(|| ApiError::not_found(format!("{} has no monitor backlight setup", snap.info.name)))?;
    let parsed = Ls100Setup::parse(&setup.value).map_err(ApiError::internal)?;
    let maps = Ls100::new(parsed).edge_maps(&id);
    // Positions as decimals with three places (an f32 widened to f64 shows noise).
    let entries = |map: &[candela_core::EdgeMapEntry]| -> Vec<Value> {
        let round = |v: f32| (f64::from(v) * 1000.0).round() / 1000.0;
        map.iter()
            .map(|e| {
                let mut v = json!(e);
                v["start"] = json!(round(e.start));
                v["end"] = json!(round(e.end));
                v
            })
            .collect()
    };
    let monitors: Vec<Value> = maps
        .monitors
        .iter()
        .map(|m| json!({ "channel": m.channel, "monitor": m.monitor, "name": m.name, "map": entries(&m.map) }))
        .collect();
    Ok(Json(json!({
        "map": entries(&maps.map),
        "monitors": monitors,
        "unmapped": "off",
    })))
}

/// Longest highlight, in milliseconds.
const MAX_HIGHLIGHT_MS: u64 = 10_000;
/// Most ranges one highlight may have.
const MAX_HIGHLIGHT_RANGES: usize = 512;

#[derive(Deserialize)]
struct HighlightRequest {
    #[serde(default)]
    ranges: Vec<HighlightRangeRequest>,
    #[serde(default)]
    fill: Option<String>,
    #[serde(default = "default_highlight_ms")]
    ms: u64,
}

#[derive(Deserialize)]
struct HighlightRangeRequest {
    start: usize,
    #[serde(default = "one_led")]
    count: usize,
    color: String,
}

fn default_highlight_ms() -> u64 {
    1500
}

fn one_led() -> usize {
    1
}

fn parse_color(text: &str) -> Result<Rgb, ApiError> {
    Rgb::from_hex(text).ok_or_else(|| ApiError::bad(format!("{text:?} is not a colour (#rrggbb)")))
}

/// `POST /api/devices/{id}/highlight`: overrides the device's output for `ms`
/// (identify, LED walk, strip check). A new call replaces the old; `ms: 0` ends it.
async fn highlight(State(s): St, Path(id): Path<String>, ApiJson(req): ApiJson<HighlightRequest>) -> ApiResult {
    snapshot(&s, &id)?;
    if req.ms > MAX_HIGHLIGHT_MS {
        return Err(ApiError::bad(format!("ms must be 0 to {MAX_HIGHLIGHT_MS}")));
    }
    if req.ranges.len() > MAX_HIGHLIGHT_RANGES {
        return Err(ApiError::bad(format!("at most {MAX_HIGHLIGHT_RANGES} ranges")));
    }
    let fill = req.fill.as_deref().map(parse_color).transpose()?.unwrap_or(Rgb::BLACK);
    let mut engine = lock(&s.engine);
    let index = engine
        .devices()
        .iter()
        .position(|d| d.id == id)
        .ok_or_else(|| ApiError::bad("the device isn't driven by Candela (disabled, or not live)"))?;
    if engine.devices()[index].output.still().is_some() {
        return Err(ApiError::busy("this device only gets lighting that stands still, so Candela can't blink it"));
    }
    let leds = engine.led_range(index).map_or(0, |r| r.len());
    let mut ranges = Vec::with_capacity(req.ranges.len());
    for r in &req.ranges {
        if r.start.saturating_add(r.count) > leds {
            return Err(ApiError::bad(format!(
                "LEDs {}..{} are past the device's {leds} LEDs",
                r.start,
                r.start.saturating_add(r.count)
            )));
        }
        ranges.push(HighlightRange {
            start: r.start,
            count: r.count,
            color: parse_color(&r.color)?,
        });
    }
    let h = (req.ms > 0).then(|| Highlight {
        fill,
        ranges,
        until: s.now_s() + req.ms as f64 / 1000.0,
    });
    engine.set_highlight(&id, h);
    Ok(Json(json!({ "ok": true })))
}

/// The supported-hardware list's words for one driver's hardware. The facts
/// (what it controls, how it is opened) are in the driver's descriptor
/// (`candela_drivers::DRIVERS`); tests check that every descriptor has words here,
/// that every entry here has a descriptor, and that the words agree with it.
struct HardwareWords {
    driver: &'static str,
    category: &'static str,
    /// What Candela does with it, in words ([`candela_drivers::Control`]).
    features: &'static [&'static str],
    /// How it is reached, in words ([`candela_drivers::Open`]).
    connection: &'static str,
    notes: Option<&'static str>,
}

const HARDWARE: &[HardwareWords] = {
    use candela_drivers::{
        asetek, asrock_polychrome_usb, asus_aura_usb, asus_rog_keyboard, asus_rog_monitor, asus_rog_mouse, bequiet_io, cooler_master, corsair_axi, corsair_commander_core, corsair_hydro, corsair_icue_link,
        corsair_lighting_node, corsair_peripherals, corsair_psu, fractal_adjust, gigabyte_rgb_fusion2, hyperx, hyperx_cloud, hyperx_headset,
        hyte_nexus, jabra_link, keychron_qmk, lianli_edge_hub, lianli_flex_usb, lianli_galahad2_trinity, lianli_strimer_plus, lianli_tl_fan, lianli_uni_hub,
        lianli_uni_hub_slinf, lianli_wireless, logitech_centurion, logitech_hidpp, logitech_wheel, logitech_x56, moza_wheel, msi_laptop_keyboard,
        msi_mystic_light, nzxt, phanteks_nexlinq, poly_dongle, razer, roccat, sony_playstation, steelseries, thermaltake,
        turtle_beach_kp7, virpil_vpc, wooting,
    };
    use candela_drivers::{acer_nitro, alienfx, amd_wraith_prism, aorus_laptop, aquacomputer, arctic_fan_controller, astro, astro_gen5, asus_laptop_keyboard, ite_laptop, lenovo_legion, razer_fan_controller};
    use candela_drivers::{asus_ryujin, creative_g6, elgato_wave, gigabyte_waterforce, hid_lamparray, hp_omen_30l, hp_omen_laptop, msi_coreliquid, msi_psu, nzxt_e_psu, via};
    use candela_drivers::{cooler_master_monitor, lg_monitor, msi_monitor};
    use candela_drivers::{das_keyboard, ducky, gigabyte_aorus_mouse};
    use candela_lcd::drivers::{
        asus_rog_lcd, asus_ryujin_lcd, corsair_lcd, deepcool_digital, deepcool_lcd, elgato_stream_deck, idcooling_lcd, lianli_aio_lighting, lianli_hid_lcd,
        lianli_screen_lighting, lianli_tl_lcd, lianli_usb_lcd, msi_coreliquid_lcd, nzxt_kraken_lcd, steelseries_base_screen,
        thermalright_digital, thermalright_disk_lcd, thermalright_hid_lcd, thermalright_usb_lcd, thermaltake_lcd, turing, turing_usb_lcd, valkyrie_lcd,
    };
    use candela_smbus::{
        asrock_gpu, asus_aura_gpu, colorful_gpu, corsair_dram, dram_lighting, ene, evga_gpu, galax_gpu, gigabyte_gpu, msi_gpu, nvidia_illumination,
        palit_gpu, pny_gpu, powercolor_gpu, sapphire_gpu, zotac_gpu,
    };
    const fn words(
        driver: &'static str,
        category: &'static str,
        features: &'static [&'static str],
        connection: &'static str,
        notes: Option<&'static str>,
    ) -> HardwareWords {
        HardwareWords { driver, category, features, connection, notes }
    }
    &[
        words(lianli_uni_hub_slinf::DRIVER, "Fans and coolers", &["Lighting", "Fan speed"], "USB", Some(
            "Set how many fans are on each port in LED layout; L-Connect must not run at the same time.",
        )),
        words(lianli_uni_hub::DRIVER, "Fans and coolers", &["Lighting", "Fan speed"], "USB", Some(
            "UNI HUB for SL, AL, SL V2 and AL V2 fans. Set how many fans are on each port in LED layout; L-Connect must not run at the same time.",
        )),
        words(lianli_tl_fan::DRIVER, "Fans and coolers", &["Lighting", "Fan speed"], "USB", Some(
            "Also the UNI FAN TL LCD fans' speed and lighting (not their screens). Finds its fans by itself; one colour per fan, sent only once Candela colours are chosen. L-Connect must not run at the same time.",
        )),
        words(lianli_galahad2_trinity::DRIVER, "Fans and coolers", &["Lighting", "Pump and fan speed"], "USB", Some(
            "The AIO keeps the last pump and fan speed it was given, even after a power cut; colours are sent only once Candela colours are chosen. L-Connect must not run at the same time.",
        )),
        words(lianli_strimer_plus::DRIVER, "LED strips and controllers", &["Lighting"], "USB", Some(
            "The wired Strimer Plus controller (24-pin and GPU cables); L-Connect must not run at the same time.",
        )),
        words(lianli_edge_hub::DRIVER, "Sensors", &["Temperatures"], "USB", Some(
            "Read-only: the two GPU power connectors' and the hub's temperatures.",
        )),
        words(lianli_aio_lighting::DRIVER, "Fans and coolers", &["Lighting", "Pump and fan speed", "Coolant temperature"], "USB", Some(
            "Shares its USB connection with the cooler's screen. On the HydroShift II LCD only the pump and fans: its ring light shows the AIO's own lighting.",
        )),
        words(lianli_wireless::DRIVER, "Fans and coolers", &["Lighting", "Pump and fan speed", "Coolant temperature"], "USB (WinUSB on Windows)", Some(
            "The L-Wireless controller's two dongles; L-Connect must not run at the same time. UNI FAN SL-INF, SL V3, TL and CL Wireless fans, SL-INF, TL, SL and CL FLEX and P28 V2 fans, HydroShift II LCD-C and LCD-S Wireless, Strimer Plus Wireless, LANCOOL 217 INF and Vector V150 INF and the Universal Screen 8.8″ Wireless's lighting built in; others with a component of yours (lighting only).",
        )),
        words(lianli_flex_usb::DRIVER, "Fans and coolers", &["Lighting", "Fan speed"], "USB (WinUSB on Windows)", Some(
            "SL-INF, TL, SL and CL FLEX and P28 V2 fans on their own USB cable; by cable only the CL FLEX and P28 V2 fans get Candela's colours. Not yet tried on real hardware: turn on experimental drivers to use it. The fans never stop turning. While the same fans are driven through an L-Wireless controller, or another program may do that, nothing is sent by cable. L-Connect must not run at the same time.",
        )),
        words(hyte_nexus::DRIVER, "Fans and coolers", &["Lighting", "Fan speed", "Pump speed", "Temperatures"], "USB serial", Some(
            "The NP50 hub and the THICC Q60 cooler; the THICC Q80 isn't opened. Not yet tried on real hardware: turn on experimental drivers to use it. Candela runs the fans and the pump once each of them has a mode; until then, and about five seconds after Candela stops, the hub runs them itself. Nothing is saved on it. HYTE Nexus uses the same port: close it first. The Q60's screen isn't driven.",
        )),
        words(arctic_fan_controller::DRIVER, "Fans and coolers", &["Fan and pump speed"], "USB", Some(
            "Ten channels. Not yet tried on real hardware: turn on experimental drivers to use it. Mark a channel with a pump on it as one. Nothing is stored on it. Close ARCTIC's own program first. On Linux, while the kernel's driver has it, Candela only shows its readings.",
        )),
        words(razer_fan_controller::DRIVER, "Fans and coolers", &["Fan speed"], "USB", Some(
            "Eight ports; the speed of three-wire fans can only be read. Not yet tried on real hardware: turn on experimental drivers to use it. Speeds are sent rarely, as the controller may store them, and never below 33 %. Close Razer Synapse, Libre Hardware Monitor and Fan Control first. On Linux, while the kernel's driver has it, Candela only shows its readings.",
        )),
        words(msi_coreliquid::DRIVER, "Fans and coolers", &["Fan and pump speed", "Liquid temperature"], "USB", Some(
            "Speeds on the S360, S280, X360, X240 and K360; the D360, D240 and K240, and a cooler that doesn't say which model it is, are only read. The K360's ring isn't driven. Not yet tried on real hardware: turn on experimental drivers to use it. The pump never runs below 60 %. Close MSI Center first.",
        )),
        words(asus_ryujin::DRIVER, "Fans and coolers", &["Fan and pump speed", "Liquid temperature"], "USB", Some(
            "The Ryujin III's pump and pump head fan can be set; the II is only read, and gives no readings while its screen shows pictures from the PC. Not yet tried on real hardware: turn on experimental drivers to use it. Close Armoury Crate first. On Linux, while the kernel's driver has it, Candela only shows its readings.",
        )),
        words(asus_aura_usb::DRIVER, "Motherboards", &["Lighting"], "USB", Some(
            "ARGB headers; Armoury Crate's LightingService must not run at the same time.",
        )),
        words(msi_mystic_light::DRIVER, "Motherboards", &["Lighting"], "USB", Some(
            "Boards from 2019 to 2024 (X570 to Z790, B650) and, untested, most of the 800 series (X870, B850, B840, Z890, B860); ARGB headers; MSI Center's Mystic Light must not run at the same time.",
        )),
        words(gigabyte_rgb_fusion2::DRIVER, "Motherboards", &["Lighting"], "USB", Some(
            "Addressable headers and the board's own lights, with neutral zone names (Identify shows which is which). Gigabyte Control Center and RGB Fusion must not run at the same time.",
        )),
        words(asrock_polychrome_usb::DRIVER, "Motherboards", &["Lighting"], "USB", Some(
            "12 V and ARGB headers, with the LED counts the board stores; ASRock's Polychrome RGB must not run at the same time.",
        )),
        words(ene::DRIVER, "Graphics cards", &["Lighting"], "Graphics card I²C (NVIDIA or AMD driver)", Some(
            "Armoury Crate's LightingService must not run at the same time.",
        )),
        words(asus_aura_gpu::DRIVER, "Graphics cards", &["Lighting"], "Graphics card I²C (NVIDIA or AMD driver)", Some(
            "GeForce GTX 10 to RTX 20 and Radeon RX 400 to RX 5700, one colour each. Armoury Crate's LightingService must not run at the same time.",
        )),
        words(gigabyte_gpu::DRIVER, "Graphics cards", &["Lighting"], "Graphics card I²C (NVIDIA or AMD driver)", Some(
            "By card: one colour, up to five zones, or parts such as fans and logos (RTX 50 and RX 9000, whose lights change slowly). Radeon RX 9000 cards mostly on Linux only. Gigabyte Control Center and RGB Fusion must not run at the same time.",
        )),
        words(evga_gpu::DRIVER, "Graphics cards", &["Lighting"], "Graphics card I²C (NVIDIA driver)", Some(
            "GeForce GTX 10 to RTX 30 cards, one colour for each lit part: on the RTX 30 up to three logos and the ARGB header. The GTX 1080 Ti cards, the GTX 1080 and 1070 FTW2 and the RTX 20 cards get still colours only; the RTX 20 Black cards are found but not lit. EVGA Precision X1 must not run at the same time.",
        )),
        words(galax_gpu::DRIVER, "Graphics cards", &["Lighting"], "Graphics card I²C (NVIDIA driver)", Some(
            "Three cards of the GeForce RTX 40 and 50 series and eight older RTX 20 and 30 cards, one colour each; the older ones get still colours only, and one whose controller doesn't say it is Galax's is left alone. Xtreme Tuner must not run at the same time.",
        )),
        words(palit_gpu::DRIVER, "Graphics cards", &["Lighting"], "Graphics card I²C (NVIDIA driver)", Some(
            "GeForce GTX 10 to RTX 50, one colour each; PNY's XLR8 cards of the RTX 20 and 30 series only. Some get still colours or an effect of their own only, the GTX 10 cards still colours only. A card whose controller doesn't say it is Palit's is left alone. ThunderMaster, EXPERTool and VelocityX must not run at the same time.",
        )),
        words(asrock_gpu::DRIVER, "Graphics cards", &["Lighting"], "Graphics card I²C (Linux, AMD or Intel driver)", Some(
            "On Linux only: the ARGB header, the top side and the fans, one colour each. A card whose switch is set to ARGB Link follows the motherboard and may ignore Candela.",
        )),
        words(pny_gpu::DRIVER, "Graphics cards", &["Lighting"], "Graphics card I²C (NVIDIA driver)", Some(
            "GeForce RTX 40 XLR8 cards, three LEDs, and RTX 50 ARGB Epic-X cards, every LED. Still colours or an effect of their own only. VelocityX must not run at the same time.",
        )),
        words(msi_gpu::DRIVER, "Graphics cards", &["Lighting"], "Graphics card I²C (NVIDIA or AMD driver)", Some(
            "GeForce GTX 10 to RTX 50 and Radeon RX 5000 to RX 7000 cards, one colour each. RTX 40 cards get still colours only, RTX 50 cards still colours or an effect of their own. Mystic Light, Portal X and Windows' Dynamic Lighting must not light the card at the same time.",
        )),
        words(colorful_gpu::DRIVER, "Graphics cards", &["Lighting"], "Graphics card I²C (NVIDIA driver)", Some(
            "GeForce RTX 30 to 50 cards, by card one colour or 38 LEDs, and the RTX 2070 SUPER Advanced with still colours or an effect of its own only. iGame Center must not run at the same time.",
        )),
        words(zotac_gpu::DRIVER, "Graphics cards", &["Lighting"], "Graphics card I²C (NVIDIA driver)", Some(
            "GeForce RTX 20 to 40 cards, one colour each; RTX 50 cards are found but not lit yet. Still colours or an effect of their own only, as the card keeps every change. FireStorm must not run at the same time.",
        )),
        words(powercolor_gpu::DRIVER, "Graphics cards", &["Lighting"], "Graphics card I²C (AMD driver)", Some(
            "Red Devil cards, Radeon RX 5700 to RX 9070 XT, one colour each. Still colours or an effect of their own only, as the card keeps every change. One that follows the motherboard's ARGB header is left alone. Keystone must not run at the same time.",
        )),
        words(sapphire_gpu::DRIVER, "Graphics cards", &["Lighting"], "Graphics card I²C (AMD driver)", Some(
            "Nitro+ cards, Radeon RX 400, RX 500 and Vega, one colour each, still colours only. The RX 5000 to RX 9000 cards are found but not lit. Sapphire's TriXX must not run at the same time.",
        )),
        words(nvidia_illumination::DRIVER, "Graphics cards", &["Lighting"], "NVIDIA driver (NVAPI lighting zones)", Some(
            "Any NVIDIA card whose driver lists lighting zones, such as the Founders Edition cards; on Linux, NVIDIA's driver 525 or newer. Cards another graphics card module drives are left to that one.",
        )),
        words(corsair_dram::DRIVER, "Memory", &["Lighting"], "SMBus (PawnIO, administrator rights)", Some(
            "Needs PawnIO installed and Candela running with administrator rights.",
        )),
        words(candela_sensors::superio::DRIVER, "Motherboards", &["Fan and pump speed", "Temperatures"], "Super I/O chip (PawnIO on Windows, the kernel's hwmon drivers on Linux)", Some(
            "The board's own fan and pump headers. Turn on the Motherboard fans module and experimental drivers to use it; on Windows it needs PawnIO and administrator rights, and also reads the chip's fan speeds, temperatures and voltages. On Linux through the kernel's nct6775, it87 and nct6683 drivers (not the NCT6701D, nor the ITE chips only the out-of-tree it87 driver knows), with write access to their pwm files. Experimental: MSI's NCT6687D, on the MSI boards the public drivers control. Read only: the NCT6683D, the NCT6686D, the NCT6687D on other boards, the second ITE chip of Gigabyte boards, the IT8689E and (from its version 2) the IT8688E on Gigabyte boards, Fintek and older chips; on Windows only headers 2 and 3 of the IT8613E are set. FanXpert, MSI Center, Gigabyte's tools and other fan programs must not control the same headers at the same time.",
        )),
        words(dram_lighting::DRIVER, "Memory", &["Lighting"], "SMBus (PawnIO, administrator rights)", Some(
            "Each family of sticks has its own switch, off until you turn it on (smbus.dram_lighting in the settings); the sticks' makers come from the firmware's memory table. Needs PawnIO installed and Candela running with administrator rights. OpenRGB, SignalRGB, iCUE and the board's and the memory's lighting apps must not run at the same time. Kingston FURY sticks get still colours only, at most one change a second. Corsair DDR4 sticks whose controller knows no live colours are only recognised.",
        )),
        words(corsair_lighting_node::DRIVER, "LED strips and controllers", &["Lighting", "Fan speed", "Temperatures"], "USB", Some(
            "The fans and strips on each channel are set up on the device, as in iCUE's Lighting Setup. The Commander Pro's fan headers and probes too (not on Linux while its kernel driver has them). iCUE must not run at the same time.",
        )),
        words(corsair_commander_core::DRIVER, "Fans and coolers", &["Lighting", "Fan and pump speed", "Temperatures"], "USB", Some(
            "Detects how many LEDs are on each port, so fans and the pump head light up by themselves; an ELITE LCD head that doesn't report its ring is lit as 24 or 29 LEDs by its version, with a check on its LED layout. With an ELITE LCD cap, the cap and the cooler are one device. iCUE must not run at the same time; while Candela lights it, it also sets every fan and the pump (the stored settings come back when Candela lets go). The COMMANDER DUO (in its USB mode) is left alone until you put one of its fans under fan control or choose Candela's colours for its ARGB ports; it counts their LEDs only when it powers up.",
        )),
        words(corsair_hydro::DRIVER, "Fans and coolers", &["Lighting", "Fan speed and pump mode", "Liquid temperature"], "USB", Some(
            "The Hydro coolers with a USB cable of their own (RGB PLATINUM, RGB PRO XT and RGB ELITE): the pump head's LEDs (and the fans' on PLATINUM kits), the fans' speed, the pump's mode and the liquid temperature. Nothing is saved on the cooler, and no fan setting goes out until fan control manages one of its fans; firmware older than 1.1.0 is only read. iCUE must not run at the same time.",
        )),
        words(asetek::DRIVER, "Fans and coolers", &["Lighting", "Pump and fan speed", "Liquid temperature"], "USB (Corsair's driver or WinUSB on Windows)", Some(
            "Corsair's older coolers that Asetek made (Hydro H80i GT, H100i GTX, H110i GTX, H80i v2, H100i v2 and H115i; H100i, H115i and H150i PRO): one still colour for the pump head, the pump (on the H80i GT, H100i GTX, H110i GTX, H80i v2, H100i v2 and H115i in 17 levels: 50 % is the lowest, 100 % the highest), the fans' speed and the liquid temperature. The H80i PRO is only read. Never tried on one of these coolers: turn on experimental drivers to use it. Nothing is saved on the cooler, and nothing hands the pump and fans back to it: when Candela stops, the pump runs at full speed (on those six, at its highest level) and the fans at the speed set for that, unless another program has the cooler open then. While another program (liquidctl, OpenRGB, Open Link Hub) has the cooler, Candela leaves it alone. On Windows it needs Corsair's driver as iCUE installs it, or WinUSB (see Settings › This PC; with WinUSB, iCUE and FanControl lose the cooler until you undo that in Device Manager). On Corsair's driver, while iCUE or its Corsair service runs, Candela leaves the cooler to them, the pump at full speed and the fans at their speed for when Candela stops. The EVGA CLC and NZXT Kraken X31 to X61 coolers are recognised and not driven.",
        )),
        words(corsair_psu::DRIVER, "Sensors", &["Power, voltages and currents", "Temperatures"], "USB", Some(
            "HXi and RMi power supplies with a USB cable: input voltage and current, output power, each rail's voltage, current and power, two temperatures, the fan's speed and duty, and the uptime, on the Sensors page. Read only: Candela never changes a setting of it. On Linux, while the kernel's corsair-psu driver has it, Candela leaves it to the kernel. With iCUE running, some readings may be skipped.",
        )),
        words(corsair_axi::DRIVER, "Sensors", &["Power, voltages and currents", "Temperatures", "Fan readings"], "USB (Corsair's driver or WinUSB on Windows)", Some(
            "The AX760i, AX860i, AX1200i, AX1500i and AX1600i: the input, the output power, each rail, the 12 V channels, the temperatures and the fan. Read only. Untested on real hardware: turn on experimental drivers to use it. On Windows it needs Corsair's driver as iCUE installs it, with iCUE and its Corsair service stopped, or WinUSB (see Settings › This PC). While iCUE, its Corsair service or Open Link Hub runs, Candela leaves the power supply to it. The AX850i, AX1000i and AX1300i aren't read.",
        )),
        words(corsair_icue_link::DRIVER, "Fans and coolers", &["Lighting", "Fan and pump speed", "Temperatures"], "USB", Some(
            "Finds every device on its two chains by itself. iCUE must not run at the same time; while Candela lights the hub it also sets every fan and pump it knows, and an HXi SHIFT power supply's fan by its own temperature (the settings iCUE stored in the hub come back when Candela lets go).",
        )),
        words(corsair_lcd::xc7::DRIVER, "Fans and coolers", &["Lighting", "Liquid temperature"], "USB", Some(
            "The XC7 ELITE LCD CPU block's 31 LEDs; shares its USB connection with the block's screen. iCUE must not run at the same time.",
        )),
        words(nzxt::DRIVER, "Fans and coolers", &["Lighting", "Fan and pump speed", "Liquid temperature"], "USB", Some(
            "Finds what is plugged into its LED channels by itself. The Kraken 2024 Elite's lights change slowly and not while its screen shows a live dashboard; the Control Hub runs its fans only. The N7 boards' lighting is untested. NZXT CAM must not run at the same time; a Kraken's screen is a device of its own, under Screens.",
        )),
        words(thermaltake::DRIVER, "Fans and coolers", &["Lighting", "Fan and pump speed", "Power supply readings", "Temperatures"], "USB", Some(
            "The Riing, Riing Plus, Riing Trio and Riing Quad controllers and the LED fan box, and the iRGB Plus power supply (read only). Untested on real hardware: turn on experimental drivers to use it. Set each port's LEDs and mark a pump on the device. Without Candela the fans keep their last speed until a power cut. TT RGB PLUS must not run at the same time.",
        )),
        words(phanteks_nexlinq::DRIVER, "Sensors", &["Fan readings"], "USB", Some(
            "The NexLinq Hub, Hub V2 and V3 case controller: each port's speed and duty. Read only; their lights are under HID LampArray. Untested on real hardware: turn on experimental drivers to use it. Ports on a temperature curve of NexLinq follow the CPU and GPU temperatures Candela sends, and run at full speed without one and after Candela stops. NexLinq must not run at the same time.",
        )),
        words(fractal_adjust::DRIVER, "Sensors", &["Fan and pump readings"], "USB", Some(
            "The Adjust Pro Hub and the Radius: each port's speed and duty and the motherboard's signal. Read only: set their speed on the motherboard header they hang on; their lights are under HID LampArray. Untested on real hardware: turn on experimental drivers to use it.",
        )),
        words(bequiet_io::DRIVER, "Fans and coolers", &["Fan and pump readings", "Temperatures", "Power, voltages and currents"], "USB", Some(
            "Only read: Candela sets no speed and no LED on a be quiet! device. On an IO Controller only the white Light Loop IO LCD 360 is read; other accessories are only named. The Dark Power Pro 14 IO power supply is read. The IO Controller Pro, the Dark Perk mice and the power supply with USB id 373f:0025 or 0026 aren't opened. Untested on real hardware: turn on experimental drivers to use it.",
        )),
        words(aquacomputer::DRIVER, "Sensors", &["Temperatures", "Fan and pump readings", "Power, voltages and currents"], "USB", Some(
            "Mainly for Windows: on Linux the kernel's own driver gives the same values, and Candela leaves the devices to it. Read only, and aquasuite can run at the same time. Untested on real hardware: turn on experimental drivers to use it. Pressures and water quality aren't shown.",
        )),
        words(amd_wraith_prism::DRIVER, "Fans and coolers", &["Lighting"], "USB", Some(
            "Untested on real hardware: turn on experimental drivers to use it. Plug in the cooler's USB cable or its RGB cable, not both. Its fan runs from the motherboard's fan header. MasterPlus and the Wraith Prism utility must not run at the same time.",
        )),
        words(msi_psu::DRIVER, "Sensors", &["Power, voltages and currents", "Temperatures", "Fan readings"], "USB", Some(
            "The power supply's rails, output power, efficiency, temperature and fan, and each pin of the 12V-2x6 connectors on the TS models. Read only. Untested on real hardware: turn on experimental drivers to use it. MSI Center can run at the same time.",
        )),
        words(nzxt_e_psu::DRIVER, "Sensors", &["Power, voltages and currents", "Temperatures", "Fan readings"], "USB", Some(
            "The E500, E650 and E850: each rail's voltage, current and power, the temperature and the fan. Read only. Untested on real hardware: turn on experimental drivers to use it. While NZXT CAM or CoolerControl runs, Candela leaves the power supply to it.",
        )),
        words(gigabyte_waterforce::DRIVER, "Sensors", &["Liquid temperature", "Fan and pump readings"], "USB", Some(
            "The AORUS WATERFORCE X 240, 280 and 360. Read only, and Gigabyte Control Center can run at the same time. Untested on real hardware: turn on experimental drivers to use it. On Linux, while the kernel's driver has it, Candela only shows its readings.",
        )),
        words(cooler_master::DRIVER, "LED strips and controllers", &["Lighting"], "USB", Some(
            "ARGB controllers of the first and second generation, the MM712 mouse on its cable, the MasterKeys Pro S, Pro L and Pro L White, MK750, SK630 and SK650 keyboards (the last three in one colour unless European) and the MP750 mats (one still colour: they save every change, and their own effect is replaced). Untested on real hardware: turn on experimental drivers to use it. MasterPlus and MasterCTRL must not run at the same time.",
        )),
        words(asus_rog_keyboard::DRIVER, "Keyboards and mice", &["Lighting"], "USB (cable or receiver)", Some(
            "Not yet tried on real hardware: turn on experimental drivers to use it. Lighting and battery, by cable, through the keyboard's own dongle or a ROG Omni receiver, not over Bluetooth. When Candela stops, its last colours stay until the keyboard is switched off and on or its profile is changed (the first Claymore gets its own lighting back). On ISO models of the Azoth, Enter and the key beside it aren't lit. Armoury Crate and G-Helper must not set the lighting at the same time.",
        )),
        words(asus_rog_mouse::DRIVER, "Keyboards and mice", &["Lighting"], "USB (cable or receiver)", Some(
            "The mice before the Harpe II are not yet tried on real hardware: turn on experimental drivers to use them. Their lighting and battery only, by cable, through their own dongle or a ROG Omni receiver, not over Bluetooth; their own lighting comes back when Candela stops. Armoury Crate and G-Helper must not set the lighting at the same time: they would save Candela's colour on the mouse.",
        )),
        words(asus_rog_monitor::DRIVER, "Screens", &["Lighting"], "USB", Some(
            "The lights on the back or the stand, not the picture. Not tested on real monitors: turn on experimental drivers to use it. When Candela stops, the lights are left off. Armoury Crate must not set the lighting at the same time.",
        )),
        words(asus_rog_monitor::aura::DRIVER, "Screens", &["Lighting"], "USB", Some(
            "The newer monitors and the ROG Aura Monitor Light Bar: the lights, not the picture. The monitor says how many LEDs it has; one with more than 20 isn't driven. Not tested on real monitors: turn on experimental drivers to use it. When Candela stops, the lights are left off. Armoury Crate must not set the lighting at the same time.",
        )),
        words(keychron_qmk::DRIVER, "Keyboards and mice", &["Lighting"], "USB", Some(
            "Needs Keychron's firmware with per-key RGB (update it with Keychron Launcher). Also Lemokey's keyboards, on the same firmware, not yet tried on real ones.",
        )),
        words(razer::DRIVER, "Keyboards and mice", &["Lighting"], "USB (cable or receiver)", Some(
            "Also keypads, mousemats, headset stands, mouse docks, the Charging Pad Chroma and the Chroma Addressable RGB Controller; mice paired with a receiver or the Mouse Dock Pro are lit through it. Also Blade and Book laptops' keyboards, Kraken headsets (not the V3 family), the Barracuda X Chroma, the Tiamat 7.1 V2, the Seiren V3 Chroma, Nommo speakers, Leviathan V2 soundbars and the Chroma accessories (Core, Mug Holder, HDK, Case Lighting Kit, Laptop and Monitor Stands, Laptop Cooling Pad, Mouse Bungee V3, Lian Li O11 and Tomahawk cases, Raptor 27, Thunderbolt docks, Seiren Emote). Nothing is saved on the device; a laptop's fan, power and battery settings and the Cooling Pad's fan are never touched. Razer Synapse (and OpenRazer's daemon or razer-laptop-control on Linux) must not run at the same time.",
        )),
        words(logitech_hidpp::DRIVER, "Keyboards and mice", &["Lighting"], "USB (cable or receiver)", Some(
            "Also Logitech G headsets (their battery, sidetone and auto power-off), the G560 speakers and the POWERPLAY mat, through a LIGHTSPEED or Unifying receiver. Behind a Logi Bolt receiver only names and batteries, untested. No lighting is saved on the device; G HUB and Windows Dynamic Lighting must not drive its lighting at the same time. The older per-key keyboards (G810, G910 and kin) aren't supported yet.",
        )),
        words(logitech_centurion::DRIVER, "Headsets", &["Lighting", "Headset settings"], "USB (receiver, transmitter or cable)", Some(
            "Logitech's newer headsets: the PRO X 2 LIGHTSPEED, G522, G325, PRO X3 and ASTRO A20 X. Their battery, microphone mute and the settings the headset keeps; the PRO X 2's equaliser; the G522's lighting, the only one Candela drives. Not yet tried on real devices: turn on experimental drivers to use it. G HUB must not run at the same time: it takes the lighting and writes the equaliser whenever the headset connects.",
        )),
        words(steelseries::DRIVER, "Keyboards and mice", &["Lighting", "Headset settings"], "USB (cable or receiver)", Some(
            "Not yet tried on real devices: turn on experimental drivers to use it. Also Arctis headsets, their dongles and base stations: the battery, and the audio settings (sidetone, microphone level, volume limiter, auto-off, mute light, equaliser, noise cancelling) in their Headset menu, sent again each time the headset comes back; the ChatMix dial and the microphone's mute as sensors. SteelSeries GG must not run at the same time. Nothing is saved on the devices; they show their own lighting again at their next power-up.",
        )),
        words(hyperx::DRIVER, "Keyboards and mice", &["Lighting"], "USB (cable or receiver)", Some(
            "Also HyperX mousepads and the QuadCast S, DuoCast, QuadCast 2, QuadCast 2 S, SoloCast 2 Pro and FlipCast microphones, and the Cloud Flight 2 headset's lights. Not yet tried on real devices: turn on experimental drivers to use it. Nothing is saved on the devices; they show their own lighting again shortly after Candela stops, except the Pulsefire Dart and Haste Wireless, which keep Candela's last colour until they lose power. HyperX NGENUITY must not run at the same time. On Linux the QuadCast S (and maybe the DuoCast and QuadCast 2) needs the USB rule from the Linux permissions page.",
        )),
        words(jabra_link::DRIVER, "Headsets", &["Battery"], "USB (dongle or cable)", Some(
            "The battery and name of the headset behind a Link 380 or 390, and of the Evolve2 65 Flex and Evolve3 75 on their cable. Read only; calls and the mute button aren't touched. Untested on real hardware: turn on experimental drivers to use it.",
        )),
        words(poly_dongle::DRIVER, "Headsets", &["Battery"], "USB (dongle)", Some(
            "The battery of the headset behind the dongle and its talk time left. Read only; calls and the mute button aren't touched. Untested on real hardware: turn on experimental drivers to use it.",
        )),
        words(hyperx_headset::DRIVER, "Headsets", &["Headset settings"], "USB (wireless dongle)", Some(
            "Not yet tried on real headsets: turn on experimental drivers to use it. Shows the battery, whether the headset is on and the microphone; changes the headset's own settings only when you change them (the headset keeps them). No lighting. HyperX NGENUITY must not run at the same time. The Cloud III S Wireless' dongle needs a kernel setting on Linux (docs/linux-permissions.md).",
        )),
        words(hyperx_cloud::DRIVER, "Headsets", &["Lighting", "Headset settings"], "USB (cable, dongle or base station)", Some(
            "The Cloud Alpha 2 Wireless (base station), the wired Cloud Alpha S and Cloud III, and the Cloud Core Wireless and Cloud Stinger Core Wireless dongles. Not yet tried on real headsets: turn on experimental drivers to use it. Shows the battery and the headset's status, and changes sidetone only when you change it. The Alpha 2's dial ring shows Candela's colours while Candela runs and its own rainbow after. HyperX NGENUITY must not run at the same time.",
        )),
        words(corsair_peripherals::DRIVER, "Keyboards and mice", &["Lighting", "Headset settings"], "USB (cable or receiver)", Some(
            "Keyboards, mice, mousemats, the ST100 stand and the Void, HS70, Virtuoso and HS80 headsets; wireless ones show their battery. Lighting is never saved on the device. Headsets keep their own lighting unless Candela's colours are chosen, as their mute button doesn't work meanwhile. The Virtuoso RGB Wireless XT's sidetone and auto-off timer can be set; the headset keeps them. iCUE (and Open Link Hub on Linux) must not run at the same time. The Vanguard 96, MAKR 75, Galleon 100 SD and Clipper Pro Mini 60 keyboards are lit on their cable; their screens are left alone. Devices on the second-generation Slipstream receiver aren't supported yet, on their cable either.",
        )),
        words(wooting::DRIVER, "Keyboards and mice", &["Lighting"], "USB", Some(
            "Old firmware and current. Wootility, OpenRGB, SignalRGB and apps on Wooting's RGB SDK must not send colours at the same time. Nothing is saved on the keyboard: its profile's lighting comes back when Candela stops.",
        )),
        words(sony_playstation::DRIVER, "Game controllers", &["Lighting"], "USB or Bluetooth", Some(
            "Not yet tried on real pads: turn on experimental drivers to use it. The DualShock 4 (also through Sony's USB wireless adapter), DualSense and DualSense Edge: the light bar, the DualSense's player lights and mute light, and the battery. Off until you choose Candela's colours for a pad; games and Steam Input light it otherwise. Over Bluetooth that switches the pad to its full reports until it is turned off, which games reading it through DirectInput (without SDL or Steam Input) can't read. Nothing is saved on the pad.",
        )),
        words(msi_laptop_keyboard::DRIVER, "Keyboards and mice", &["Lighting"], "USB (built in)", Some(
            "The per-key keyboards of MSI's GE, GL, GS, GT and GX laptops (SteelSeries). Not yet tried on real keyboards: turn on experimental drivers to use it. Pick the laptop's model in LED layout (GE63 until one is chosen). SteelSeries Engine must not run at the same time. Nothing is saved on the keyboard: when Candela stops, the keys keep their last colours.",
        )),
        words(alienfx::DRIVER, "Keyboards and mice", &["Lighting"], "USB (built in)", Some(
            "Keyboard zones, logos and light bars of Alienware and Dell G laptops, and the lights of Alienware Aurora and Area-51 desktops. Not yet tried on real computers: turn on experimental drivers to use it. If the lights are only numbered, pick the model in LED layout. About one change per second. Alienware Command Center must not run at the same time. Nothing is stored: when Candela stops, the last colours stay until the computer restarts. Per-key Alienware keyboards aren't supported.",
        )),
        words(lenovo_legion::DRIVER, "Keyboards and mice", &["Lighting"], "USB (built in)", Some(
            "The keyboards of Lenovo Legion, LOQ and IdeaPad Gaming laptops from 2020 on. Not yet tried on real laptops: turn on experimental drivers to use it. The per-key Spectrum keyboards (2022 to 2025) show Candela's colours only while their active profile has an Aurora Sync effect, added in Lenovo Vantage or Legion Space; nobody has confirmed live colours on the 2025 models. Lenovo's apps must not set the lighting at the same time. Nothing is saved: 4-zone keyboards keep the last colours until Fn+Space or a restart, the others show their own effect when Candela stops. The 24-zone keyboards of 2025 use the HID LampArray module.",
        )),
        words(asus_laptop_keyboard::DRIVER, "Keyboards and mice", &["Lighting"], "USB (built in)", Some(
            "The keyboards of ASUS ROG and TUF laptops that are on USB, by key, by zone or in one colour. Not yet tried on real laptops: turn on experimental drivers to use it. If the wrong keys light up, pick the keyboard on the device. Armoury Crate, G-Helper and asusctl must not set the lighting at the same time. Nothing is saved: the keyboard keeps the last colours until the laptop restarts.",
        )),
        words(acer_nitro::DRIVER, "Keyboards and mice", &["Lighting"], "HID over I²C (built in)", Some(
            "The keyboard zones of Acer Nitro and Predator laptops with ENE's KB5130 controller, and their logo and extra light where they have them. Not yet tried on real laptops: turn on experimental drivers to use it. PredatorSense and NitroSense must not set the lighting at the same time. Nothing is saved: the last colours stay until the laptop is switched off.",
        )),
        words(ite_laptop::DRIVER, "Keyboards and mice", &["Lighting"], "USB (built in)", Some(
            "The per-key keyboards of Clevo and Tuxedo laptops (ITE 8291 and 829x) and the light bar some have. Not yet tried on real laptops: turn on experimental drivers to use it. If the backslash, Enter or Left Shift key lights wrong, pick the other key wiring on the device. The light bar takes still colours only. Clevo's Control Center, Tuxedo's drivers and OpenRGB must not set the lighting at the same time. Nothing is saved on the keyboard: when Candela stops, the keys keep their last colours.",
        )),
        words(aorus_laptop::DRIVER, "Keyboards and mice", &["Lighting"], "USB (built in)", Some(
            "The keyboards of the AORUS 15 BKF, 16X and 17X, in one colour. Not yet tried on real laptops: turn on experimental drivers to use it. Still colours only, as nobody knows whether the keyboard saves them. Gigabyte Control Center must not set the lighting at the same time. The backlights next to these keyboards aren't driven.",
        )),
        words(roccat::DRIVER, "Keyboards and mice", &["Lighting"], "USB (cable or receiver)", Some(
            "Tried on a ROCCAT Magma, with \"Take over the saved effect\" on; the others not yet on real devices: turn on experimental drivers to use it. The Magma family by zone, the Pyro and the Vulcans per key (not the Vulcan 80 or Turtle Beach's Vulcan TKL), the wireless Vulcan II Mini Air among them, and ROCCAT's mice: the Kone Pro Air, and on a cable the Kone AIMO, Kone AIMO 16K, Kone Pro, Kone XTD, Burst Core and Burst Pro (not the Kone XP, Kova or Burst Pro Air). Nothing is saved on the device unless you turn on a Magma's \"Take over the saved effect\": its stored lighting comes back when Candela stops. Close Turtle Beach Swarm II (or ROCCAT Swarm) first. If Candela's colours don't show, choose an effect in Swarm II that it plays from the PC, such as AIMO, before closing Swarm II.",
        )),
        words(turtle_beach_kp7::DRIVER, "Keyboards and mice", &["Lighting"], "USB", Some(
            "Not yet tried on a real keypad: turn on experimental drivers to use it. Close Turtle Beach Swarm II first. Nothing is saved on the keypad. The KB5 and KB7 keyboards aren't driven.",
        )),
        words(ducky::DRIVER, "Keyboards and mice", &["Lighting"], "USB", Some(
            "The One 2 RGB, Shine 7, One 2 RGB TKL and One Series RGB. Not yet tried on real keyboards: turn on experimental drivers to use it. On the One Series, set Key layout to ANSI or ISO. The One Series is live and nothing is saved on it: it should get its profile's lighting back when Candela stops. The others get still colours only, as it isn't known whether they keep each change, and keep the last colours; their Fn layer and macros may stop working until they are plugged in again.",
        )),
        words(das_keyboard::DRIVER, "Keyboards and mice", &["Lighting"], "USB", Some(
            "Not yet tried on real keyboards: turn on experimental drivers to use it. Nothing is saved on the keyboard: when Candela stops, it keeps the last colours.",
        )),
        words(gigabyte_aorus_mouse::DRIVER, "Keyboards and mice", &["Lighting"], "USB", Some(
            "Not yet tried on a real mouse: turn on experimental drivers to use it. Nothing is saved on the mouse: when Candela stops, it keeps the last colour. The ATC800 cooler and C300 Glass case aren't driven.",
        )),
        words(virpil_vpc::DRIVER, "Game controllers", &["Lighting"], "USB", Some(
            "VIRPIL (VPC) grips through their stick base (Constellation Alpha, WarBRD, Alpha Prime), the MongoosT-50CM2 and CM3 throttles, Control Panel #1 and #2 and the SharKa-50, also chained to another device's OUT/AUX port; found by VIRPIL's LED collection, whatever product id the device has. Not yet tried on real devices: turn on experimental drivers to use it. 64 colours, live only: nothing is saved on the device, which shows its profile's colours again when Candela stops. Grips with several LEDs (Alpha Prime, AeroMax, others) are listed by slot, as their order isn't known yet (find it with the LED walk). The VPC Configuration Tool, VPC LED Control and other LED tools must not run at the same time.",
        )),
        words(moza_wheel::DRIVER, "Game controllers", &["Lighting"], "USB serial", Some(
            "The rim's rev and button lights, and the light bars of the R16 and R21 Ultra. Not yet tried on real wheels: turn on experimental drivers to use it. Force feedback is never touched and nothing is saved on the wheel. MOZA Pit House, SimHub and boxflat use the same port: close them first. The original CS, the FSR V1 and the CM2 dash aren't driven.",
        )),
        words(logitech_wheel::DRIVER, "Game controllers", &["Lighting"], "USB", Some(
            "The five rev lights, on or off: their colours are fixed. Not yet tried on real wheels: turn on experimental drivers to use it. Force feedback is never touched. The G923 needs its PC mode. The G920, G923 for Xbox, G PRO and RS50 aren't driven.",
        )),
        words(logitech_x56::DRIVER, "Game controllers", &["Lighting"], "USB", Some(
            "One colour on the stick and one on the throttle. Not yet tried on a real X56: turn on experimental drivers to use it. Nothing is saved on them; when Candela stops they keep the last colour, very likely until they are plugged in again.",
        )),
        words(hid_lamparray::DRIVER, "Keyboards and mice", &["Lighting"], "USB, Bluetooth or built in", Some(
            "Any maker's keyboard, mouse, laptop or light that works with Windows' Dynamic Lighting, unless another module drives it. Turn on the module and experimental drivers to use it. On Windows, turn off \"Use Dynamic Lighting on my devices\" (Settings, Personalization, Dynamic Lighting) if Windows and Candela take turns.",
        )),
        words(via::DRIVER, "Keyboards and mice", &["Lighting"], "USB", Some(
            "Any maker's keyboard with VIA or Vial firmware (QMK), unless another module drives it; Sharkoon's SKILLER SGK50 S2, S3 and S4 by name. Per-key colours need Vial firmware with VialRGB; otherwise each lighting system shows the keyboard's own effect in Candela's colours. Turn on the module and experimental drivers to use it. Keyboards that are neither Vial nor listed are left alone until you add a device rule for them.",
        )),
        words(astro::DRIVER, "Headsets", &["Headset settings"], "USB", Some(
            "The A50 (Gen 4) through its base station in PC mode: microphone level, sidetone, noise gate, alert volume and the active equaliser preset, applied at once and never saved on it; the battery, the game/voice balance, and whether the headset is on and docked. The presets and firmware are shown, not changed. Not yet tried on real hardware: turn on experimental drivers to use it. ASTRO Command Center must not run at the same time.",
        )),
        words(astro_gen5::DRIVER, "Headsets", &["Headset settings"], "USB", Some(
            "The A50 (5th generation) and A50 X through their base station: sidetone, noise gate, base light, and on the A50 X headset tones and the sleep timer, which the base station keeps, written only when you change them; the battery, whether the headset is on and docked, the game/voice mix and the headset volume. The equalisers and firmware are shown, not changed. Not yet tried on real hardware: turn on experimental drivers to use it. G HUB must not run at the same time: it writes the equalisers when it starts.",
        )),
        words(elgato_wave::DRIVER, "Microphones and audio interfaces", &["Microphone settings", "Lighting"], "USB (Elgato's driver on Windows)", Some(
            "Wave:1, Wave:3, Wave Neo, Wave XLR, XLR Dock, the MK.2 models and the Wave XLR Pro: gain, mute, headphone level and each model's own settings, read from the device and written only when you change them (the Wave XLR and XLR Dock, which forget theirs at power-off, get back the ones you set); the Wave XLR's ring colours and the Wave Neo's lights. Not yet tried on real devices: turn on experimental drivers to use it. Phantom power is never switched and Candela sends no save command (the MK.2 models and the Pro keep the settings they are given by themselves). On Windows Candela reaches the first-generation models (Wave:1, Wave:3, Wave Neo, Wave XLR and XLR Dock) through Elgato's driver, which Wave Link installs; Wave Link needn't run, and while it does their settings are shown, not changed. The MK.2 models and the Pro are Linux only for now. On Linux another tool for Wave devices must not run at the same time.",
        )),
        words(candela_drivers::usb_audio::DRIVER, "Headsets", &["Headset settings"], "USB, through the system's own sound driver", Some(
            "Any USB headset whose sound says it is one and that Candela has no driver for: its sidetone and the microphone's automatic gain, and on Linux the microphone's level and mute, read from the headset and written only when you change them. A headset Candela has a driver for gets these settings beside its own. Not yet tried on real headsets: turn on experimental drivers to use it. No lighting. Bluetooth headsets and sound that isn't on USB are left out.",
        )),
        words(creative_g6::DRIVER, "Microphones and audio interfaces", &["Lighting"], "USB", Some(
            "The logo, in one still colour or off: the G6 saves every colour, so effects that move aren't sent. Not yet tried on a real G6: turn on experimental drivers to use it. It keeps the last colour when Candela stops. Its sound settings are never touched.",
        )),
        words(hp_omen_30l::DRIVER, "Motherboards", &["Lighting"], "USB (built in)", Some(
            "The Omen 30L's logo, light bar, front fans and CPU cooler, each in one still colour or off: whether it saves them isn't known, so effects that move aren't sent. Not yet tried on a real 30L: turn on experimental drivers to use it. OMEN Gaming Hub and its OMEN Light Studio must not set the lighting at the same time. It keeps the last colours when Candela stops.",
        )),
        words(hp_omen_laptop::DRIVER, "Keyboards and mice", &["Lighting"], "The laptop's BIOS (built in)", Some(
            "Four zones, each in one still colour: whether the BIOS saves them isn't known, so effects that move aren't sent. Not yet tried on a real laptop: turn on experimental drivers to use it. On Windows it needs administrator rights; on Linux the files of hp-omen-linux-module. When Candela stops, it gets back the colours it had; after a crash or a failed call it keeps Candela's last colours, perhaps even over a restart. OMEN Gaming Hub must not set the lighting at the same time.",
        )),
        words(lg_monitor::DRIVER, "Screens", &["Lighting"], "USB", Some(
            "The UltraGear 27GN950's and 38GL950G's light ring, live, through the monitor's USB cable to the PC. Not yet tried on a real monitor: turn on experimental drivers to use it; the 38GL950G is known from one source only. It goes back to its own lighting soon after Candela stops. UltraGear Control Center must not run at the same time.",
        )),
        words(msi_monitor::DRIVER, "Screens", &["Lighting"], "USB", Some(
            "Many MAG, MPG and NXG models under one USB id, through the monitor's USB cable to the PC. Candela asks the monitor which layout it has and leaves it alone if it doesn't know the answer. Not yet tried on a real monitor: turn on experimental drivers to use it. Nothing is saved on the monitor. MSI Center (Mystic Light), Dragon Center and Gaming OSD must not run at the same time.",
        )),
        words(cooler_master_monitor::DRIVER, "Screens", &["Lighting"], "USB", Some(
            "The GM27-FQS ARGB's and GM34-CWQ ARGB's stand light, through its own micro-USB cable to the PC. Not yet tried on a real monitor: turn on experimental drivers to use it. MasterPlus+ must not run at the same time.",
        )),
        words(asus_rog_lcd::DRIVER, "Screens", &["Screen"], "USB", None),
        words(asus_ryujin_lcd::DRIVER, "Screens", &["Screen"], "USB", Some(
            "The Ryujin II (320×240) and III Extreme (640×480, firmware 0104 or newer). Untested. Live pictures only, off until you turn them on under Devices. While the Ryujin II shows pictures it gives no coolant or speed readings, maybe until the next power cut. Armoury Crate and SignalRGB must not run at the same time.",
        )),
        words(corsair_lcd::DRIVER, "Screens", &["Screen"], "USB", Some(
            "Live pictures only: nothing is stored on the screen, which shows its own display again when Candela stops. iCUE must not run at the same time. The iCUE NEXUS isn't supported.",
        )),
        words(deepcool_digital::DRIVER, "Screens", &["Screen"], "USB", Some(
            "Status displays on coolers and cases: each slot shows a value from Candela's sensors, in °C or °F. Candela sends no start message; if a display stays dark, please report it. The LEDs have their own ARGB lead, for a motherboard header or a hub. DeepCool's own app must not run at the same time.",
        )),
        words(deepcool_lcd::DRIVER, "Screens", &["Screen"], "USB (WinUSB on Windows)", Some(
            "The LT360 VISION (480×854), SPARTACUS (480×480, round), LM240 and LM360 (320×240). Untested. Live pictures only. On Windows they open only if the screen has the WinUSB driver already. DeepCreative must not run at the same time.",
        )),
        words(elgato_stream_deck::DRIVER, "Screens", &["Screen"], "USB", Some(
            "One picture seen through the keys, the touch strip and the info bar. Off until you turn it on under Devices, so Elgato's app keeps it. Quit that app (or Companion, OpenDeck) before you do. Keys, dials and touches do nothing in Candela.",
        )),
        words(idcooling_lcd::DRIVER, "Screens", &["Screen"], "USB", Some(
            "The FX240 LCD and FX360 LCD (240×240). Untested. Live pictures only. ID-COOLING's own program must not run at the same time.",
        )),
        words(lianli_hid_lcd::DRIVER, "Screens", &["Screen"], "USB", None),
        words(lianli_tl_lcd::DRIVER, "Screens", &["Screen"], "USB", Some(
            "Each fan's screen is a USB device of its own; the fans' lighting and speed are left to their controller.",
        )),
        words(lianli_usb_lcd::DRIVER, "Screens", &["Screen"], "USB", None),
        words(lianli_screen_lighting::DRIVER, "Screens", &["Lighting"], "USB (WinUSB on Windows)", Some(
            "The LED ring of the Universal Screen 8.8″, a USB device of its own; it comes with the Lian Li USB screens module.",
        )),
        words(msi_coreliquid_lcd::DRIVER, "Screens", &["Screen"], "USB", Some(
            "The Coreliquid S360's, S280's, X360's and X240's: up to five values you pick, on the page the screen draws itself; no pictures. Untested. Off until you turn them on under Devices, as the screen may keep the page for good. MSI Center must not run at the same time.",
        )),
        words(thermalright_digital::DRIVER, "Screens", &["Screen"], "USB", Some(
            "A digit display rather than a picture screen: it shows the values you pick in its hardware monitor, CPU temperature and usage at first. The Assassin X 120 R, Frozen Horizon, Frozen Magic, Peerless Assassin 120, RK120 and AK120 Digital, the LC1, LC2 (a clock), LF8, LF10, LF11, LF12, LF13, LF15, LF25 and CZ1; the display says which it is. Untested. TRCC must not run at the same time.",
        )),
        words(thermalright_hid_lcd::DRIVER, "Screens", &["Screen"], "USB", Some(
            "The screens on 0416:5302 say which model they are (240×240 to 1280×480: Frozen Warframe, Elite Vision, Core Vision, AS120, BA120 and Trofeo Vision, the LC and LF series); one that doesn't, or names a model Candela doesn't know, isn't opened. Also the 480×480 screen on 0418:5304. Untested. TRCC must not run at the same time.",
        )),
        words(thermalright_usb_lcd::DRIVER, "Screens", &["Screen"], "USB (WinUSB on Windows)", Some(
            "The screens on 87AD:70DB, 0416:5406 and 0416:5408 say which model they are (320×240 to 1920×462); one that doesn't, or names a model Candela doesn't know, isn't opened. On Windows they open only if Windows has given them the WinUSB driver by itself. Untested. TRCC must not run at the same time.",
        )),
        words(thermalright_disk_lcd::DRIVER, "Screens", &["Screen"], "USB disk (administrator rights on Windows)", Some(
            "The screens on 0402:3922 (240×240, 320×240 or 320×320), which the system takes for an empty disk; don't format it. A screen says which of them it is; one that doesn't, or that Candela doesn't know, isn't written to. Untested. TRCC must not run at the same time.",
        )),
        words(thermaltake_lcd::DRIVER, "Screens", &["Screen"], "USB", Some(
            "The Tower 500's and the RC Pro's 3.9-inch screens (480×128) and the round one of the Toughliquid Ultra and Floe RC Ultra (480×480), on the coolers only with firmware 1.0.5.4. Untested. Live pictures only. TT RGB PLUS must not run at the same time.",
        )),
        words(nzxt_kraken_lcd::DRIVER, "Screens", &["Screen"], "USB (frames through WinUSB on Windows)", Some(
            "Dashboards on the Kraken 2023 Elite, 2024 Elite and 2024 Plus, and the Kraken 2023 on firmware 2; the Kraken Z53 to Z73 and the 2023 on firmware 1 keep their own liquid-temperature screen. NZXT CAM must not run at the same time.",
        )),
        words(steelseries_base_screen::DRIVER, "Screens", &["Screen"], "USB", Some(
            "The base stations of the Arctis Nova Pro Wireless (128×64) and the wired Arctis Nova Pro (128×52, below its status line). Untested. One colour without greys; the screen's brightness stays the base's own setting. SteelSeries GG must not run at the same time.",
        )),
        words(turing::DRIVER, "Screens", &["Screen"], "USB serial", Some(
            "Found by its USB ids and serial number; a sleeping 5″, 8.8″ or 2.1″ screen is woken up first. Close the maker's app, which holds the port.",
        )),
        words(turing_usb_lcd::DRIVER, "Screens", &["Screen"], "USB (WinUSB on Windows)", Some(
            "The newer Turing (TURZX) screens, which are not on a serial port. Untested. The last picture stays when Candela stops. On Windows they open only if Windows has given them the WinUSB driver by itself. TURZX must not run at the same time.",
        )),
        words(valkyrie_lcd::DRIVER, "Screens", &["Screen"], "USB (WinUSB on Windows)", Some(
            "The VK B360-LCD (480×480). Untested. Live pictures only. On Windows it opens only if the screen has the WinUSB driver already. Myth.Cool must not run at the same time.",
        )),
    ]
};

/// What a driver's hardware is and does, for the supported-hardware list: its
/// category, what Candela does with it, how it is reached, and what to know.
pub(crate) fn hardware_info(driver: &str) -> (&'static str, &'static [&'static str], &'static str, Option<&'static str>) {
    match HARDWARE.iter().find(|w| w.driver == driver) {
        Some(w) => (w.category, w.features, w.connection, w.notes),
        None => ("Other", &["Lighting"], "USB", None),
    }
}

/// The one feature of a model Candela names and does nothing with: refused,
/// switched off or never opened ([`candela_drivers::Driven::Not`]).
pub(crate) const NOT_DRIVEN: &str = "Not driven";

/// The words for the models of a driver that get less than its descriptor says
/// ([`candela_drivers::Driven::Only`]: only read, lit only, no pump), by driver: one
/// list for each set of controls such a model gets, which says exactly those
/// ([`names`]). Tests check that every such model has its list here.
const LESS: &[(&str, &[&[&str]])] = {
    use candela_drivers::{asetek, asus_ryujin, corsair_lighting_node, hyte_nexus, lianli_flex_usb, logitech_hidpp, msi_coreliquid, nzxt, thermaltake};
    &[
        (msi_coreliquid::DRIVER, &[&["Liquid temperature", "Fan and pump readings"], &["Fan and pump speed"], &["Fan and pump readings"]]),
        (asus_ryujin::DRIVER, &[&["Liquid temperature", "Fan and pump readings"]]),
        (asetek::DRIVER, &[&["Liquid temperature", "Fan and pump readings"]]),
        (hyte_nexus::DRIVER, &[&["Lighting", "Fan speed", "Temperatures"]]),
        (corsair_lighting_node::DRIVER, &[&["Lighting"]]),
        (lianli_flex_usb::DRIVER, &[&["Fan speed"]]),
        (candela_lcd::drivers::lianli_aio_lighting::DRIVER, &[&["Pump and fan speed", "Coolant temperature"]]),
        (nzxt::DRIVER, &[
            &["Lighting"],
            &["Lighting", "Fan speed"],
            &["Lighting", "Pump speed", "Liquid temperature"],
            &["Fan and pump speed", "Liquid temperature"],
            &["Fan speed"],
            &["Fan speed", "Pump readings"],
        ]),
        (thermaltake::DRIVER, &[&["Lighting", "Fan and pump speed"], &["Power, voltages and currents", "Temperatures", "Fan readings"]]),
        (candela_sensors::superio::DRIVER, &[&["Temperatures", "Fan and pump readings"]]),
        (logitech_hidpp::DRIVER, &[&["Battery"]]),
    ]
};

/// Whether a feature, in words, names what a driver controls.
fn names(c: candela_drivers::Control, feature: &str) -> bool {
    use candela_drivers::Control;
    let f = feature.to_lowercase();
    match c {
        Control::Lighting => f == "lighting",
        Control::Fans => f.contains("fan") && !f.contains("readings"),
        Control::Pump => f.contains("pump") && !f.contains("readings"),
        Control::Temperatures => f.contains("temperature"),
        Control::Screen => f == "screen",
        Control::Power => f.contains("power"),
        Control::Settings => f.contains("settings"),
        Control::Readings => (f.contains("fan") || f.contains("pump")) && f.contains("readings") || f == "battery",
    }
}

/// Every control there is, for [`names`].
const CONTROLS: [candela_drivers::Control; 8] = {
    use candela_drivers::Control::*;
    [Lighting, Fans, Pump, Temperatures, Screen, Power, Settings, Readings]
};

/// The controls a list of features names.
fn named(features: &[&str]) -> Vec<candela_drivers::Control> {
    CONTROLS.into_iter().filter(|&c| features.iter().any(|f| names(c, f))).collect()
}

/// The words of `driver`'s list in [`LESS`] that say exactly `controls`.
fn less_words(driver: &str, controls: &[candela_drivers::Control]) -> Option<&'static [&'static str]> {
    let (_, lists) = LESS.iter().find(|(d, _)| *d == driver)?;
    lists.iter().copied().find(|words| {
        let said = named(words);
        said.len() == controls.len() && controls.iter().all(|c| said.contains(c))
    })
}

/// What Candela does with one model of `driver`, in words: its driver's features, the
/// words for what it gets of them ([`LESS`]), or [`NOT_DRIVEN`].
pub(crate) fn features_of(driver: &str, driven: candela_drivers::Driven) -> Vec<&'static str> {
    use candela_drivers::Driven;
    match driven {
        Driven::All => hardware_info(driver).1.to_vec(),
        Driven::Not => vec![NOT_DRIVEN],
        // Without words for it (a test sees to that), never more than it gets: the
        // driver's own words for those controls alone.
        Driven::Only(controls) => less_words(driver, controls).map_or_else(
            || {
                let all = hardware_info(driver).1;
                all.iter().copied().filter(|f| CONTROLS.iter().all(|&c| !names(c, f) || controls.contains(&c))).collect()
            },
            <[&str]>::to_vec,
        ),
    }
}

/// One entry of the supported-hardware list.
fn supported_entry(kind: &str, driver: &str, vendor: &str, name: &str, ids: (Option<String>, Option<String>), experimental: bool) -> Value {
    let (category, features, connection, notes) = hardware_info(driver);
    json!({
        "type": kind,
        "driver": driver,
        "vendor": vendor,
        "name": name,
        "vid": ids.0,
        "pid": ids.1,
        "experimental": experimental,
        "category": category,
        "features": features,
        "connection": connection,
        "notes": notes,
    })
}

/// The hardware Candela knows: lighting devices (`type: "lighting"`, `"smbus"`), the
/// motherboard's fan headers (`"superio"`), LCD screens (`"lcd"`) and sensor sources
/// (`"sensor"`), each with its `category`, `features`, `connection` and `notes`.
async fn supported() -> Json<Value> {
    Json(Value::Array(supported_list()))
}

/// The motherboard fan chips only read on Gigabyte boards, as the hardware list names
/// them.
const GIGABYTE_READ_ONLY: &str = "IT8689E, and IT8688E from version 2, on Gigabyte boards";

/// The entries of `GET /api/supported` (also grouped by protocol on the Modules page).
pub(crate) fn supported_list() -> Vec<Value> {
    use candela_drivers::Driven;
    let hex = |v: u16| Some(format!("{v:04x}"));
    // Each model behind a driver's entry with what Candela does with it.
    let mut list: Vec<Value> = candela_drivers::supported_devices()
        .into_iter()
        .flat_map(|d| {
            candela_drivers::listed(d).into_iter().map(move |(name, driven)| {
                // A driver for any maker's devices (HID LampArray) has no USB ids to show.
                let ids = (hex(d.vid).filter(|_| !d.any_vendor()), d.pid.and_then(hex));
                let mut v = supported_entry("lighting", d.driver, d.vendor, name, ids, d.experimental);
                v["features"] = json!(features_of(d.driver, driven));
                v
            })
        })
        .collect();
    // The devices on an iCUE LINK hub's chains, which the hub finds itself: no USB
    // ids of their own, and never "found" by those.
    let link = candela_drivers::corsair_icue_link::DRIVER;
    list.extend(candela_drivers::corsair_icue_link::chain_devices().into_iter().map(|(name, features)| {
        json!({
            "type": "lighting", "driver": link, "vendor": "Corsair", "name": name, "vid": null, "pid": null,
            "experimental": true, "category": hardware_info(link).0, "features": features,
            "connection": "On an iCUE LINK System Hub's chain", "notes": null, "via": "iCUE LINK System Hub",
        })
    }));
    // The fans, strips and blocks Candela has layouts for on Corsair's older RGB
    // channels and ports: a Commander CORE detects them, a Lighting Node or
    // Commander Pro is told what is on each channel.
    {
        use candela_core::products::corsair_rgb::{self, Plugs};
        let entry = |driver: &str, name: &str, via: &str, connection: &str| {
            json!({
                "type": "lighting", "driver": driver, "vendor": "Corsair", "name": name, "vid": null, "pid": null,
                "experimental": true, "category": hardware_info(driver).0, "features": ["Lighting"],
                "connection": connection, "notes": null, "via": via,
            })
        };
        for def in corsair_rgb::components() {
            let plugs = corsair_rgb::plugs(&def);
            if matches!(plugs, Plugs::Both | Plugs::CommanderCore) {
                list.push(entry(
                    candela_drivers::corsair_commander_core::DRIVER,
                    &def.name,
                    "iCUE COMMANDER CORE",
                    "On a COMMANDER CORE port (found by its LED count)",
                ));
            }
            if matches!(plugs, Plugs::Both | Plugs::Channels) {
                list.push(entry(
                    candela_drivers::corsair_lighting_node::DRIVER,
                    &def.name,
                    "Lighting Node or Commander Pro",
                    "On a Lighting Node or Commander Pro channel (set up on the device)",
                ));
            }
        }
    }
    // AIO lighting and cooling, driven over the AIO screen's connection, and the
    // Universal Screen's ring (candela-lcd).
    list.extend(candela_lcd::supported_lighting().into_iter().map(|d| {
        let mut v = supported_entry("lighting", d.driver, d.vendor, d.name, (hex(d.vid), hex(d.pid)), d.experimental);
        v["features"] = json!(features_of(d.driver, candela_lcd::lighting_driven(d)));
        if d.usb_bulk {
            v["connection"] = json!("USB bulk (WinUSB on Windows)");
        }
        v
    }));
    // RAM and graphics cards: their maker and whether they are tested from the
    // drivers' descriptors (candela-smbus lists no makers).
    let smbus = |driver: &str| candela_drivers::descriptor(driver).map_or(("", true), |d| (d.vendor, d.experimental));
    for driver in candela_smbus::GpuDriver::ALL {
        let (vendor, experimental) = smbus(driver.id());
        list.extend(driver.cards().iter().map(|c| {
            supported_entry("smbus", driver.id(), vendor, c.name, (hex(c.vendor), c.device.and_then(hex)), experimental)
        }));
        // The cards it names when it finds them and sends nothing.
        list.extend(driver.not_driven().iter().map(|c| {
            let mut v = supported_entry("smbus", driver.id(), vendor, &c.listed_name(), (hex(c.vendor), c.device.and_then(hex)), experimental);
            v["features"] = json!([NOT_DRIVEN]);
            v
        }));
    }
    let (nvidia_vendor, nvidia_experimental) = smbus(candela_smbus::nvidia_illumination::DRIVER);
    list.push(supported_entry(
        "smbus",
        candela_smbus::nvidia_illumination::DRIVER,
        nvidia_vendor,
        "Graphics cards whose NVIDIA driver lists lighting zones (GeForce Founders Edition)",
        (None, None),
        nvidia_experimental,
    ));
    let (ram_vendor, ram_experimental) = smbus(candela_smbus::corsair_dram::DRIVER);
    list.push(supported_entry(
        "smbus",
        candela_smbus::corsair_dram::DRIVER,
        ram_vendor,
        "DDR5 RAM lighting (Dominator Titanium, Dominator Platinum, Vengeance)",
        (None, None),
        ram_experimental,
    ));
    // The motherboard's fan headers, by the maker of the board's Super I/O chip
    // (candela-sensors; the chips Candela drives on Windows), and the chips it only
    // reads on some boards: on Gigabyte's, manual control of these two isn't
    // confirmed in Candela's form (candela-sensors' `gigabyte_unconfirmed`, the
    // description's open question 41).
    let superio = candela_sensors::superio::DRIVER;
    let superio_experimental = candela_drivers::descriptor(superio).is_none_or(|d| d.experimental);
    for (vendor, chips, driven) in [
        ("Nuvoton", "NCT6779D, NCT6791D to NCT6799D, NCT6701D and NCT5585D", Driven::All),
        ("Nuvoton", "NCT6687D, on the MSI boards the public drivers control", Driven::All),
        (
            "ITE",
            "IT8613E, IT8620E, IT8625E, IT8628E, IT8631E, IT8638E, IT8655E, IT8665E, IT8686E, IT8688E, IT8689E, \
             IT8696E, IT8698E, IT8721F, IT8728F and IT8772E (the first chip of a board)",
            Driven::All,
        ),
        ("ITE", GIGABYTE_READ_ONLY, candela_drivers::listing::READ_ONLY),
    ] {
        let name = format!("Motherboard fan headers ({chips})");
        let mut v = supported_entry("superio", superio, vendor, &name, (None, None), superio_experimental);
        v["features"] = json!(features_of(superio, driven));
        list.push(v);
    }
    // The keyboard light of HP's OMEN laptops, which their BIOS lights: no USB ids.
    let omen = candela_drivers::hp_omen_laptop::DRIVER;
    let omen_experimental = candela_drivers::descriptor(omen).is_none_or(|d| d.experimental);
    let mut v = supported_entry("lighting", omen, "HP", "OMEN laptop keyboards (four zones)", (None, None), omen_experimental);
    v["features"] = json!(features_of(omen, Driven::All));
    list.push(v);
    // Any maker's USB headset, found through the system's sound devices: no USB ids.
    let headsets = candela_drivers::usb_audio::DRIVER;
    let headsets_experimental = candela_drivers::descriptor(headsets).is_none_or(|d| d.experimental);
    let mut v = supported_entry("lighting", headsets, "Any maker", "USB headset (standard sound controls)", (None, None), headsets_experimental);
    v["features"] = json!(features_of(headsets, Driven::All));
    list.push(v);
    // Other makers' sticks: their makers are the sticks', not the driver's.
    let (_, sticks_experimental) = smbus(candela_smbus::dram_lighting::DRIVER);
    list.extend(candela_smbus::dram_lighting::SUPPORTED.iter().map(|(maker, name)| {
        supported_entry("smbus", candela_smbus::dram_lighting::DRIVER, maker, name, (None, None), sticks_experimental)
    }));
    list.extend(candela_lcd::supported_lcds().into_iter().map(|d| {
        let mut v = supported_entry("lcd", d.driver, d.vendor, d.name, (hex(d.vid), hex(d.pid)), d.experimental);
        v["usb_bulk"] = json!(d.usb_bulk);
        if d.usb_bulk {
            v["connection"] = json!("USB bulk (WinUSB on Windows)");
        }
        v
    }));
    // Screens on USB serial ports, told apart by their serial numbers too.
    list.extend(candela_lcd::supported_serial_lcds().into_iter().map(|d| {
        let mut v = supported_entry("lcd", d.driver, d.vendor, d.name, (hex(d.vid), hex(d.pid)), d.experimental);
        v["usb_bulk"] = json!(false);
        v["serial"] = json!(true);
        v
    }));
    // Screens that are a USB disk to the system.
    list.extend(candela_lcd::supported_disk_lcds().into_iter().map(|d| {
        let mut v = supported_entry("lcd", d.driver, d.vendor, d.name, (hex(d.vid), hex(d.pid)), d.experimental);
        v["usb_bulk"] = json!(false);
        v["disk"] = json!(true);
        v
    }));
    // Sensor sources.
    let sensor = |name: &str, vendor: &str, features: &[&str], connection: &str, notes: &str, platform: &str| {
        json!({
            "type": "sensor", "driver": null, "vendor": vendor, "name": name, "vid": null, "pid": null,
            "experimental": false, "category": "Sensors", "features": features,
            "connection": connection, "notes": notes, "platform": platform,
        })
    };
    let mut wireview = sensor(
        "WireView Pro II",
        "Thermal Grizzly",
        &["Graphics card power", "12V-2x6 pin currents", "Temperatures"],
        "USB serial",
        "Thermal Grizzly's WireView app (and HWiNFO's WireView support) may hold the device: close them if it isn't found.",
        "",
    );
    // Its own module (no driver): the Modules page lists it there.
    wireview["module"] = json!(crate::modules::WIREVIEW);
    (wireview["vid"], wireview["pid"]) = (json!("0483"), json!("5740"));
    list.push(wireview);
    list.push(sensor("NVIDIA graphics cards", "NVIDIA", &["Temperatures", "Clocks", "Power", "Load"], "NVIDIA driver (NVML)", "", ""));
    list.push(sensor(
        "CPU temperature (AMD Ryzen, Threadripper, EPYC; Intel Core)",
        "",
        &["Tctl", "Each CCD", "Package (Intel)"],
        "PawnIO (administrator rights)",
        "Needs PawnIO installed and Candela running with administrator rights; HWiNFO or LibreHardwareMonitor work as well.",
        "windows",
    ));
    list.push(sensor(
        "HWiNFO",
        "REALiX",
        &["Every sensor HWiNFO reads"],
        "Shared memory",
        "Turn on \"Shared Memory Support\" in HWiNFO's settings.",
        "windows",
    ));
    list.push(sensor(
        "LibreHardwareMonitor",
        "LibreHardwareMonitor",
        &["Every sensor it reads"],
        "Its web server",
        "Start its remote web server (Options → Remote Web Server).",
        "windows",
    ));
    list.push(sensor("CPU and memory load", "", &["Load", "Memory use"], "Operating system", "", ""));
    list.push(sensor("Linux hwmon", "", &["CPU, motherboard, NVMe and fan sensors"], "Linux kernel", "", "linux"));
    list
}

#[cfg(test)]
mod serve_tests {
    use super::*;
    use std::io::Write;
    use std::time::{Duration, Instant};

    #[test]
    fn a_rate_limited_line_passes_once_per_gap_and_counts_the_rest() {
        let limit = RateLimit::new(Duration::from_secs(60));
        let start = Instant::now();
        assert_eq!(limit.pass_at(start), Some(0));
        assert_eq!(limit.pass_at(start + Duration::from_secs(1)), None);
        assert_eq!(limit.pass_at(start + Duration::from_secs(59)), None);
        assert_eq!(limit.pass_at(start + Duration::from_secs(60)), Some(2));
        assert_eq!(and_more(2), " (and 2 more since the last such line)");
        assert_eq!(and_more(0), "");
    }

    /// A request stuck in its handler can't hold up the stop (and with it the fans'
    /// exit settings) for longer than the grace.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_hung_client_doesnt_hold_up_the_stop() {
        let app = Router::new().route(
            "/hang",
            get(|| async {
                std::future::pending::<()>().await;
                "never"
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let stop = Arc::new(tokio::sync::Notify::new());
        let told = Arc::clone(&stop);
        let server = tokio::spawn(serve(
            listener,
            app,
            async move { told.notified().await },
            Duration::from_millis(200),
        ));
        let mut client = std::net::TcpStream::connect(addr).unwrap();
        client
            .write_all(b"GET /hang HTTP/1.1\r\nHost: test\r\n\r\n")
            .unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        let asked = Instant::now();
        stop.notify_one();
        tokio::time::timeout(Duration::from_secs(5), server)
            .await
            .expect("the stop waited for the hung client")
            .unwrap()
            .unwrap();
        assert!(
            asked.elapsed() < Duration::from_secs(2),
            "{:?}",
            asked.elapsed()
        );
        drop(client);
    }

    #[test]
    fn a_connection_from_the_pcs_own_address_is_this_pc() {
        // Named: a dependency's `PartialEq` impls leave a bare `parse()` ambiguous.
        let addr = |s: &str| -> std::net::SocketAddr { s.parse().unwrap() };
        let at = |peer: &str, local: &str| {
            ConnAddrs {
                peer: peer.parse().unwrap(),
                local: Some(local.parse().unwrap()),
            }
            .as_seen()
        };
        assert_eq!(
            at("192.168.1.20:50000", "192.168.1.20:7733"),
            addr("127.0.0.1:50000")
        );
        assert_eq!(
            at("192.168.1.50:50000", "192.168.1.20:7733"),
            addr("192.168.1.50:50000"),
            "another computer"
        );
        assert_eq!(
            at("[::ffff:192.168.1.20]:50000", "[::ffff:192.168.1.20]:7733"),
            addr("127.0.0.1:50000")
        );
        assert_eq!(
            at("[fd00::20]:50000", "[fd00::20]:7733"),
            addr("[::1]:50000")
        );
        assert_eq!(
            at("127.0.0.1:50000", "127.0.0.1:7733"),
            addr("127.0.0.1:50000")
        );
        let unknown = ConnAddrs {
            peer: "192.168.1.20:50000".parse().unwrap(),
            local: None,
        };
        assert_eq!(
            unknown.as_seen(),
            addr("192.168.1.20:50000"),
            "without its own address the peer stays as it is"
        );
    }

    /// A service bound to a LAN address takes the PC's own requests, which come from
    /// that address, as this PC's: the tray, `candela open` and the update trial's
    /// check use them.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_service_bound_to_a_lan_address_lets_this_pc_in() {
        use std::io::Read;
        // An address of this PC that isn't loopback (the one its default route
        // leaves from; nothing is sent). A machine without a network skips the test.
        let Some(ip) = std::net::UdpSocket::bind("0.0.0.0:0")
            .and_then(|u| {
                u.connect("192.0.2.1:9")?;
                u.local_addr()
            })
            .ok()
            .map(|a| a.ip())
            .filter(|ip| !ip.is_loopback() && !ip.is_unspecified())
        else {
            eprintln!("no network address: skipped");
            return;
        };
        let app = Router::new().route(
            "/here",
            get(|peer: Option<Peer>| async move {
                if from_this_pc(peer).is_ok() {
                    "this PC"
                } else {
                    "another computer"
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind((ip, 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let stop = Arc::new(tokio::sync::Notify::new());
        let told = Arc::clone(&stop);
        let server = tokio::spawn(serve(
            listener,
            app,
            async move { told.notified().await },
            Duration::from_millis(200),
        ));
        let reply = tokio::task::spawn_blocking(move || {
            let mut client = std::net::TcpStream::connect(addr).unwrap();
            client
                .write_all(b"GET /here HTTP/1.0\r\nHost: test\r\n\r\n")
                .unwrap();
            let mut reply = String::new();
            client.read_to_string(&mut reply).unwrap();
            reply
        })
        .await
        .unwrap();
        stop.notify_one();
        let _ = tokio::time::timeout(Duration::from_secs(30), server).await;
        assert!(reply.ends_with("this PC"), "{reply}");
    }
}

#[cfg(test)]
mod hardware_words_tests {
    use super::{CONTROLS, HARDWARE, LESS, NOT_DRIVEN, features_of, hardware_info, less_words, named, names, supported_list};
    use candela_drivers::{Control, DRIVERS, Driven, Open};
    use serde_json::{Value, json};

    #[test]
    fn every_driver_has_words_and_every_entry_a_driver() {
        for d in DRIVERS {
            assert!(
                HARDWARE.iter().any(|w| w.driver == d.id),
                "the driver {} has no words in HARDWARE (web.rs): its category, features, connection and notes",
                d.id
            );
        }
        for (i, w) in HARDWARE.iter().enumerate() {
            assert!(candela_drivers::descriptor(w.driver).is_some(), "HARDWARE has {} but no driver has that id", w.driver);
            assert!(HARDWARE[..i].iter().all(|o| o.driver != w.driver), "{} twice", w.driver);
        }
        assert_eq!(hardware_info("nope").0, "Other");
    }

    #[test]
    fn the_words_agree_with_the_descriptors() {
        // Each control in words, and each word naming a control the driver has.
        let says = names;
        let all = CONTROLS;
        for d in DRIVERS {
            let (_, features, connection, _) = hardware_info(d.id);
            for c in all {
                assert_eq!(d.has(c), features.iter().any(|f| says(c, f)), "{}: {c:?} in {features:?}", d.id);
            }
            for f in features {
                assert!(all.iter().any(|&c| d.has(c) && says(c, f)), "{}: {f:?} names nothing it controls", d.id);
            }
            let reached = match d.open {
                // The HID layer also reaches a laptop keyboard on I²C (Acer's KB5130),
                // which isn't USB: its words say so.
                Open::Hid(_) | Open::Lcd { .. } => connection.starts_with("USB") || connection == "HID over I²C (built in)",
                // Raw USB: WinUSB on Windows, a driver that only runs on Linux, or
                // the maker's own driver on Windows (the Elgato Wave devices).
                Open::Usb => {
                    connection.contains("WinUSB") || connection.contains("Linux only") || connection.contains("driver on Windows")
                }
                // NVIDIA's lighting zones are reached through NVIDIA's driver.
                Open::Smbus => connection.contains("SMBus") || connection.contains("I²C") || connection.contains("NVAPI"),
                Open::SuperIo => connection.contains("Super I/O"),
                Open::Serial | Open::SerialPort(_) => connection.contains("serial"),
                Open::Disk => connection.contains("disk"),
                Open::Firmware => connection.contains("BIOS"),
                // The system's own sound driver.
                Open::Sound => connection.contains("sound driver"),
            };
            assert!(reached, "{}: {connection:?} for {:?}", d.id, d.open);
        }
    }

    /// Every model the drivers' tables name, with what Candela does with it: those of
    /// the drivers ([`candela_drivers::listed`]), the AIOs' lighting and cooling, and
    /// the motherboard's chips that some boards only read.
    fn every_model() -> Vec<(&'static str, &'static str, Option<u16>, Driven)> {
        let mut out: Vec<(&str, &str, Option<u16>, Driven)> = candela_drivers::supported_devices()
            .into_iter()
            .flat_map(|d| candela_drivers::listed(d).into_iter().map(move |(name, driven)| (d.driver, name, d.pid, driven)))
            .collect();
        out.extend(
            candela_lcd::supported_lighting().into_iter().map(|d| (d.driver, d.name, Some(d.pid), candela_lcd::lighting_driven(d))),
        );
        out.push((candela_sensors::superio::DRIVER, super::GIGABYTE_READ_ONLY, None, candela_drivers::listing::READ_ONLY));
        out
    }

    /// The controls a model gets: its driver's, or the fewer it is given.
    fn controls(driver: &str, driven: Driven) -> Vec<Control> {
        match driven {
            Driven::All => candela_drivers::descriptor(driver).unwrap().controls.to_vec(),
            Driven::Only(c) => c.to_vec(),
            Driven::Not => Vec::new(),
        }
    }

    /// The features of every model say exactly what Candela does with it: a model
    /// that gets less than its driver's descriptor says has words of its own for
    /// that, one only read names no control, and one refused is "Not driven".
    #[test]
    fn every_models_features_say_what_it_gets() {
        for (driver, name, _, driven) in every_model() {
            let features = features_of(driver, driven);
            if driven == Driven::Not {
                assert_eq!(features, [NOT_DRIVEN], "{driver} {name}");
                continue;
            }
            if let Driven::Only(c) = driven {
                assert!(less_words(driver, c).is_some(), "{driver} {name}: no words in LESS (web.rs) for {c:?}");
            }
            let mut said = named(&features);
            let mut gets = controls(driver, driven);
            said.sort_by_key(|c| *c as u8);
            gets.sort_by_key(|c| *c as u8);
            assert_eq!(said, gets, "{driver} {name}: {features:?}");
            for f in &features {
                assert!(CONTROLS.iter().any(|&c| names(c, f)), "{driver} {name}: {f:?} names nothing");
            }
        }
    }

    /// Each list of words in [`LESS`] is some model's, and its driver's.
    #[test]
    fn the_words_for_fewer_controls_are_used() {
        let models = every_model();
        for (driver, lists) in LESS {
            for words in *lists {
                let used = models.iter().any(|&(d, _, _, driven)| {
                    d == *driver && matches!(driven, Driven::Only(c) if less_words(d, c) == Some(*words))
                });
                assert!(used, "{driver}: {words:?} is no model's");
            }
        }
    }

    /// The features of an entry of the hardware list.
    fn features(list: &[Value], driver: &str, name: &str, pid: Option<&str>) -> Vec<Vec<String>> {
        let found: Vec<Vec<String>> = list
            .iter()
            .filter(|e| e["driver"] == driver && e["name"] == name && pid.is_none_or(|p| e["pid"] == p))
            .map(|e| e["features"].as_array().unwrap().iter().map(|f| f.as_str().unwrap().to_string()).collect())
            .collect();
        assert!(!found.is_empty(), "{driver} {name} {pid:?} isn't listed");
        found
    }

    /// Whether a feature is one of control: a speed set, lighting, a screen,
    /// settings.
    fn controls_something(f: &str) -> bool {
        [Control::Lighting, Control::Fans, Control::Pump, Control::Screen, Control::Settings].into_iter().any(|c| names(c, f))
    }

    /// The four that were listed with what their drivers don't do until 2026-12-24:
    /// MSI's D360, D240 and K240 (only read; the D's id 3474 not opened), the THICC
    /// Q80 (refused), the Ryujin II 360 (only read) and Gigabyte's IT8689E and
    /// IT8688E from version 2 (only read). And the D360 and D240 are named once each.
    #[test]
    fn the_coolers_and_chips_only_read_or_refused_are_named_so() {
        let list = supported_list();
        let read = ["Liquid temperature", "Fan and pump readings"];
        let coreliquid = candela_drivers::msi_coreliquid::DRIVER;
        for (name, pid) in [
            ("MPG Coreliquid D360", "edfc"),
            ("MPG Coreliquid D240", "edfc"),
            ("MPG Coreliquid D360", "6a15"),
            ("MPG Coreliquid D240", "6a16"),
        ] {
            for f in features(&list, coreliquid, name, Some(pid)) {
                assert_eq!(f, read, "{name} {pid}");
                assert!(!f.iter().any(|f| controls_something(f)), "{name}: {f:?}");
            }
        }
        for name in ["MPG Coreliquid D360", "MPG Coreliquid D240"] {
            assert_eq!(features(&list, coreliquid, name, Some("3474")), [[NOT_DRIVEN]]);
        }
        // The K360 and K240 have no usable liquid temperature.
        assert_eq!(features(&list, coreliquid, "MPG Coreliquid K240", Some("b130")), [["Fan and pump readings"]]);
        assert_eq!(features(&list, coreliquid, "MPG Coreliquid K360", Some("b130")), [["Fan and pump speed"]]);
        let names: Vec<&str> = list.iter().filter(|e| e["driver"] == coreliquid).map(|e| e["name"].as_str().unwrap()).collect();
        assert!(names.iter().all(|n| !n.contains(" and ")), "{names:?}");
        for (name, pid) in [("MPG Coreliquid D360", "edfc"), ("MPG Coreliquid D360", "6a15")] {
            assert_eq!(list.iter().filter(|e| e["driver"] == coreliquid && e["name"] == name && e["pid"] == pid).count(), 1);
        }

        let hyte = candela_drivers::hyte_nexus::DRIVER;
        assert_eq!(features(&list, hyte, "THICC Q80", None), [[NOT_DRIVEN]]);
        assert_eq!(features(&list, hyte, "Nexus Portal NP50", None), [["Lighting", "Fan speed", "Temperatures"]]);

        let ryujin = candela_drivers::asus_ryujin::DRIVER;
        for f in features(&list, ryujin, "ROG Ryujin II 360", None) {
            assert_eq!(f, read);
        }
        assert_eq!(features(&list, ryujin, "ROG Ryujin III 360", None), [["Fan and pump speed", "Liquid temperature"]]);

        let superio = candela_sensors::superio::DRIVER;
        let gigabyte = format!("Motherboard fan headers ({})", super::GIGABYTE_READ_ONLY);
        for f in features(&list, superio, &gigabyte, None) {
            assert_eq!(f, ["Temperatures", "Fan and pump readings"]);
            assert!(!f.iter().any(|f| controls_something(f)), "{f:?}");
        }
    }

    /// No entry of the hardware list names a control its model doesn't get, and a
    /// model refused is "Not driven" alone: for every driver whose models get less
    /// than its descriptor says.
    #[test]
    fn no_model_only_read_or_refused_is_named_with_a_control() {
        let list = supported_list();
        // By id too: one name may stand for an id read and another refused (MSI's D360).
        for (driver, name, pid, driven) in every_model() {
            let gets = controls(driver, driven);
            let id = pid.map(|p| json!(format!("{p:04x}")));
            for e in list.iter().filter(|e| e["driver"] == driver && e["name"] == name && id.as_ref().is_none_or(|p| &e["pid"] == p)) {
                let features: Vec<&str> = e["features"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
                if driven == Driven::Not {
                    assert_eq!(e["features"], json!([NOT_DRIVEN]), "{driver} {name}");
                }
                for f in &features {
                    for c in CONTROLS.into_iter().filter(|&c| names(c, f)) {
                        assert!(gets.contains(&c), "{driver} {name}: {f:?} names {c:?}, which it doesn't get");
                    }
                }
            }
        }
        // The graphics cards their drivers name and leave alone.
        for driver in candela_smbus::GpuDriver::ALL {
            for c in driver.not_driven() {
                let not = |e: &&Value| e["driver"] == driver.id() && e["name"] == c.listed_name() && e["features"] == json!([NOT_DRIVEN]);
                assert!(list.iter().any(|e| not(&e)), "{}", c.name);
            }
        }
        let gigabyte = candela_smbus::GpuDriver::Gigabyte;
        assert!(features(&list, gigabyte.id(), "Gigabyte GeForce RTX 4090 (some models)", None).iter().all(|f| f == &[NOT_DRIVEN]));
    }
}

async fn layout(State(s): St) -> Json<Value> {
    let cfg = lock(&s.config).clone();
    let snaps: HashMap<String, crate::devices::DeviceSnapshot> = s.devices.snapshot().into_iter().map(|d| (d.info.id.clone(), d)).collect();
    let engine = lock(&s.engine);
    let devices: Vec<Value> = engine
        .devices()
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let range = engine.led_range(i).unwrap_or(0..0);
            let snap = snaps.get(&d.id);
            let name = snap.map(|x| cfg.device(&d.id).name.unwrap_or_else(|| x.info.name.clone())).unwrap_or_default();
            let kind = snap.map(|x| json!(x.info.kind)).unwrap_or_default();
            let parts = snap.map_or_else(|| json!(d.parts), |x| json!(parts_view(d.parts.clone(), x)));
            json!({
                "id": d.id,
                "name": name,
                "kind": kind,
                "placement": d.placement,
                "parts": parts,
                "link": cfg.device(&d.id).link,
                "mount": cfg.device(&d.id).mount,
                "led_start": range.start,
                "led_count": range.len(),
                "zones": d.zones.iter().map(|z| json!({ "name": z.name, "led_count": z.led_count })).collect::<Vec<_>>(),
            })
        })
        .collect();
    // Rounded in f64: an f32 would come out with all its binary digits.
    let round = |v: f32| (f64::from(v) * 10_000.0).round() / 10_000.0;
    // `[x, y, deviceIndex, part, lx, ly]`: canvas position, the part holding the LED
    // (-1: the device rectangle) and its position in the device's own space.
    let leds: Vec<(f64, f64, u16, i32, f64, f64)> = engine
        .leds()
        .iter()
        .zip(engine.local_leds())
        .zip(engine.led_parts())
        .map(|((l, local), part)| {
            let part = part.map_or(-1, i32::from);
            (round(l.x), round(l.y), l.device, part, round(local.x), round(local.y))
        })
        .collect();
    Json(json!({
        "gen": s.layout_gen.load(Ordering::Relaxed),
        "canvas": [CANVAS_W, CANVAS_H],
        "devices": devices,
        "leds": leds,
    }))
}

fn reaction_catalog() -> Value {
    let c = Rgb::new(255, 190, 0);
    // Their settings, as the effects' (`ParamInfo`), with the words the website shows.
    let colour = json!({ "key": "color", "label": "Colour", "kind": "color", "help": "" });
    let length = |max: f32| json!({ "key": "duration_ms", "label": "Length", "kind": "number", "min": 100.0, "max": max, "help": "", "show": "seconds", "unit": "s" });
    let width = json!({ "key": "width", "label": "Width", "kind": "number", "min": 0.02, "max": 1.0, "help": "How wide the band of light is", "show": "percent" });
    json!([
        { "kind": "flash", "name": "Flash", "description": "Everything flashes the colour, then fades out.",
          "params": [colour, length(3000.0)],
          "example": ReactionSpec::Flash { color: c, duration_ms: 450 } },
        { "kind": "ripple", "name": "Ripple", "description": "A ring expanding from a point on the canvas.",
          "params": [colour, length(3000.0), width,
            { "key": "origin", "label": "Starts from", "kind": "origin", "help": "" }],
          "example": ReactionSpec::Ripple { color: c, duration_ms: 900, width: 0.12, origin: None } },
        { "kind": "pulse", "name": "Pulse", "description": "A few smooth pulses.",
          "params": [colour,
            { "key": "count", "label": "Pulses", "kind": "number", "min": 1.0, "max": 10.0, "step": 1.0, "int": true, "help": "" },
            { "key": "period_ms", "label": "Each pulse", "kind": "number", "min": 100.0, "max": 2000.0, "help": "", "show": "seconds", "unit": "s" }],
          "example": ReactionSpec::Pulse { color: c, count: 3, period_ms: 300 } },
        { "kind": "strobe", "name": "Strobe", "description": "Hard on/off flashing.",
          "params": [colour, length(3000.0),
            { "key": "hz", "label": "Flashes", "kind": "number", "min": 0.5, "max": 10.0, "help": "", "unit": "per second" }],
          "example": ReactionSpec::Strobe { color: c, duration_ms: 600, hz: 3.0 } },
        { "kind": "sweep", "name": "Sweep", "description": "One band of light crossing the canvas.",
          "params": [colour, length(3000.0),
            { "key": "angle", "label": "Direction", "kind": "number", "min": 0.0, "max": 360.0, "help": "", "show": "direction", "unit": "°" }, width],
          "example": ReactionSpec::Sweep { color: c, duration_ms: 700, angle: 0.0, width: 0.2 } },
        { "kind": "solid", "name": "Steady colour", "description": "The colour stays on, with a short fade in and out.",
          "params": [colour,
            { "key": "duration_ms", "label": "Length", "kind": "number", "min": 100.0, "max": 10000.0, "help": "How long it stays on, unless it stays on while the event lasts", "show": "seconds", "unit": "s" },
            { "key": "fade_ms", "label": "Fade", "kind": "number", "min": 0.0, "max": 1000.0, "help": "How long it takes to fade in and out", "show": "seconds", "unit": "s" }],
          "example": ReactionSpec::Solid { color: c, duration_ms: 1000, fade_ms: 150 } },
        { "kind": "animation", "name": "Animation", "description": "One of your animations, or one from the library.",
          "params": [
            { "key": "duration_ms", "label": "Round", "kind": "number", "min": 100.0, "max": 20000.0, "help": "How long one round lasts", "show": "seconds", "unit": "s" },
            { "key": "pause_ms", "label": "Rest", "kind": "number", "min": 0.0, "max": 10000.0, "help": "The rest between two rounds while it holds", "show": "seconds", "unit": "s" },
            { "key": "tracks", "label": "Tracks", "kind": "tracks", "help": "1 to 8 motions drawn over each other, the first at the bottom" }],
          "example": ReactionSpec::Animation(candela_core::animation::Animation::of(800, candela_core::animation::Track {
              colors: vec![c],
              ..candela_core::animation::Track::new(candela_core::animation::Motion::Ring)
          })) },
    ])
}

/// The motions an animation's tracks can have, each with the fields it uses and what
/// it is like at its own pace: `[{"id", "group", "uses", "colors", "size", "softness",
/// "seconds", "goes_on"}]`.
fn motion_catalog() -> Value {
    let motions = candela_core::animation::Motion::ALL.iter().map(|m| {
        let info = m.info();
        json!({ "id": m.id(), "group": info.group, "uses": info.uses, "colors": info.colors.len(), "size": info.size,
            "softness": info.softness, "seconds": info.seconds, "goes_on": info.goes_on })
    });
    Value::Array(motions.collect())
}

async fn effects() -> Json<Value> {
    Json(json!({
        "effects": candela_core::effects::catalog_described(),
        "palettes": candela_core::palette::PRESETS,
        "blend_modes": ["normal", "add", "multiply", "screen", "lighten", "darken"],
        "reactions": reaction_catalog(),
        "motions": motion_catalog(),
    }))
}

/// `GET /api/scene`: the running scene, with the tag of its linked effects.
async fn get_scene(State(s): St) -> Response {
    let scene = lock(&s.engine).scene().clone();
    scene_tags::tagged(&scene_tags::linked(&scene), scene)
}

/// Changes the running scene and saves it into the active profile (which may be
/// one an auto-profile rule switched to). `change` returns whether it changed
/// anything. A scene that doesn't build is refused and the old one keeps running.
pub(crate) fn update_scene(
    s: &AppState,
    change: impl FnOnce(&mut SceneSpec) -> bool,
) -> Result<(), ApiError> {
    try_update_scene(s, |scene| Ok(change(scene)))
}

/// [`update_scene`] for a change that may turn out not to fit the scene that runs
/// (see `scene_tags`): with an error nothing changes.
fn try_update_scene(
    s: &AppState,
    change: impl FnOnce(&mut SceneSpec) -> Result<bool, ApiError>,
) -> Result<(), ApiError> {
    {
        let ps = lock(&s.profile);
        let mut engine = lock(&s.engine);
        let mut scene = engine.scene().clone();
        if !change(&mut scene)? {
            return Ok(());
        }
        engine.set_scene(scene.clone()).map_err(ApiError::bad)?;
        drop(engine);
        lock(&s.config).profiles.insert(ps.active.clone(), scene);
    }
    s.save_config();
    Ok(())
}

/// Replaces the running scene and saves it into the active profile. A body without
/// a `devices` (or `groups`, `game_effects`) field keeps the current device (or group)
/// scenes (or game effects), so an editor of the linked layers can't wipe effects it
/// never loaded. `If-Match`: see `scene_tags`.
async fn put_scene(
    State(s): St,
    headers: HeaderMap,
    ApiJson(body): ApiJson<Map<String, Value>>,
) -> Result<Response, ApiError> {
    one_at_a_time(move || save_scene(&s, &headers, body)).await
}

fn save_scene(s: &AppState, headers: &HeaderMap, body: Map<String, Value>) -> Result<Response, ApiError> {
    let keep_devices = !body.contains_key("devices");
    let keep_groups = !body.contains_key("groups");
    let keep_effects = !body.contains_key("game_effects");
    let mut new: SceneSpec = parse_checked(Value::Object(body))?;
    // What was sent: kept device and group scenes are saved already.
    new.check_limits().map_err(ApiError::bad)?;
    new.prepare();
    let tag = scene_tags::linked(&new);
    try_update_scene(s, |scene| {
        scene_tags::check(headers, &scene_tags::linked(scene))?;
        if keep_devices {
            new.devices = std::mem::take(&mut scene.devices);
        }
        if keep_groups {
            new.groups = std::mem::take(&mut scene.groups);
        }
        if keep_effects {
            new.game_effects = std::mem::take(&mut scene.game_effects);
            // Counted together with the reactions sent, or it couldn't be saved again.
            new.check_animations().map_err(ApiError::bad)?;
        }
        *scene = new;
        Ok(true)
    })?;
    Ok(scene_tags::tagged(&tag, json!({ "ok": true })))
}

/// `GET /api/devices/{id}/scene`: the device's own effects in the running scene.
/// Works for any id, connected or not.
async fn get_device_scene(State(s): St, Path(id): Path<String>) -> Response {
    let scene = lock(&s.engine).scene().devices.get(&id).cloned();
    scene_tags::tagged(&scene_tags::own(scene.as_ref()), json!({ "linked": scene.is_none(), "scene": scene }))
}

/// `PUT /api/devices/{id}/scene`: gives a device effects of its own (unlinking it)
/// or replaces them, in the active profile.
async fn put_device_scene(
    State(s): St,
    Path(id): Path<String>,
    headers: HeaderMap,
    ApiJson(body): ApiJson<Value>,
) -> Result<Response, ApiError> {
    let own: DeviceScene = parse_checked(body)?;
    own.check_limits().map_err(ApiError::bad)?;
    if !s.devices.snapshot().iter().any(|d| d.info.id == id) {
        return Err(ApiError::not_found(format!("no device {id}")));
    }
    let tag = scene_tags::own(Some(&own));
    try_update_scene(&s, |scene| {
        scene_tags::check(&headers, &scene_tags::own(scene.devices.get(&id)))?;
        scene.devices.insert(id, own);
        Ok(true)
    })?;
    Ok(scene_tags::tagged(&tag, json!({ "ok": true })))
}

/// What `PATCH /api/devices/{id}/scene` and `/api/groups/{id}/scene` take: the
/// lights off, or back on.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Lights {
    pub off: bool,
}

/// Switches the lights of entry `id` of `own` (devices or groups) off or back on
/// ([`DeviceScene::lights`]); true when that changed something.
pub(super) fn switch_lights(own: &mut BTreeMap<String, DeviceScene>, id: &str, off: bool) -> bool {
    let before = own.get(id).cloned();
    let now = DeviceScene::lights(before.clone(), off);
    if now == before {
        return false;
    }
    match now {
        Some(scene) => own.insert(id.to_string(), scene),
        None => own.remove(id),
    };
    true
}

/// `PATCH /api/devices/{id}/scene` with `{"off": true}`: the device's lights off in
/// the active profile, its effects kept for when they come back; `{"off": false}`
/// brings them back, or links it again when it has nothing of its own. Off needs the
/// device connected, as `PUT` does; on works for any id, as `DELETE` does.
async fn patch_device_scene(
    State(s): St,
    Path(id): Path<String>,
    headers: HeaderMap,
    ApiJson(body): ApiJson<Value>,
) -> Result<Response, ApiError> {
    let Lights { off } = parse_checked(body)?;
    if off && !s.devices.snapshot().iter().any(|d| d.info.id == id) {
        return Err(ApiError::not_found(format!("no device {id}")));
    }
    let mut tag = String::new();
    try_update_scene(&s, |scene| {
        scene_tags::check(&headers, &scene_tags::own(scene.devices.get(&id)))?;
        let changed = switch_lights(&mut scene.devices, &id, off);
        tag = scene_tags::own(scene.devices.get(&id));
        Ok(changed)
    })?;
    Ok(scene_tags::tagged(&tag, json!({ "ok": true })))
}

/// `DELETE /api/devices/{id}/scene`: links the device again. Any id: a profile may
/// hold effects for a device that is gone.
async fn delete_device_scene(
    State(s): St,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    try_update_scene(&s, |scene| {
        scene_tags::check(&headers, &scene_tags::own(scene.devices.get(&id)))?;
        Ok(scene.devices.remove(&id).is_some())
    })?;
    Ok(scene_tags::tagged(&scene_tags::own(None), json!({ "ok": true })))
}

/// `GET /api/profiles`: the profile view, the names, and `summary`: what each
/// profile sets, in short (see [`profile_summary`]), so a page shows them all
/// from one answer.
async fn list_profiles(State(s): St, peer: Option<Peer>) -> Json<Value> {
    let mut view = s.profile_view(from_this_pc(peer).is_ok());
    let cfg = lock(&s.config);
    let names: Vec<&String> = cfg.profiles.keys().collect();
    let summary: serde_json::Map<String, Value> = cfg
        .profiles
        .iter()
        .map(|(name, scene)| (name.clone(), profile_summary(scene, cfg.profile_settings.get(name))))
        .collect();
    view["profiles"] = json!(names);
    view["summary"] = Value::Object(summary);
    Json(view)
}

/// What a profile sets, in short: `{"layers": [{"name", "effect"}], "own_layers":
/// [...], "own_devices", "reactions", "game_effects", "fans", "gpu", "displays", "devices"}`. `layers`: the linked layers
/// that are on, bottom first as in the scene; `own_layers`: those of devices and
/// groups with effects of their own (`own_devices` of them); `fans`: the fan
/// channels it sets; `gpu`: the graphics cards it gives a preset; `displays`: the
/// monitors it sets; `devices`: the devices whose own settings it sets.
fn profile_summary(scene: &SceneSpec, settings: Option<&crate::profile_settings::ProfileSettings>) -> Value {
    let on = |layers: &[candela_core::LayerSpec]| -> Vec<Value> {
        layers.iter().filter(|l| l.enabled).map(|l| json!({ "name": l.name, "effect": l.effect })).collect()
    };
    let own: Vec<&candela_core::DeviceScene> = scene.devices.values().chain(scene.groups.values()).collect();
    let own_layers: Vec<Value> = own.iter().flat_map(|d| on(&d.below).into_iter().chain(on(&d.layers))).collect();
    let fans = settings.map_or(0, |s| s.fans.values().map(|chans| chans.len()).sum::<usize>());
    let gpu = settings.map_or(0, |s| s.gpu.len());
    json!({
        "layers": on(&scene.layers),
        "own_layers": own_layers,
        "own_devices": own.len(),
        "reactions": scene.reactions.len(),
        "game_effects": scene.game_effects.len(),
        "fans": fans,
        "gpu": gpu,
        "displays": settings.map_or(0, |s| s.displays.len()),
        "devices": settings.map_or(0, |s| s.devices.len()),
    })
}

/// `POST /api/profiles/{name}/rename` with `{"to": "New name"}`: renames the
/// profile with everything that names it (`AppState::rename_profile`). From this
/// PC only, as its fan and GPU settings and the rules go with it.
async fn rename_profile(
    State(s): St,
    peer: Option<Peer>,
    Path(name): Path<String>,
    ApiJson(body): ApiJson<RenameBody>,
) -> ApiResult {
    from_this_pc(peer)?;
    let to = crate::profiles::check_new_name(&body.to).map_err(ApiError::bad)?;
    if to == name {
        if !lock(&s.config).profiles.contains_key(&name) {
            return Err(ApiError::not_found(format!("no profile {name}")));
        }
        return Ok(Json(json!({ "ok": true, "name": to })));
    }
    s.rename_profile(&name, &to).map_err(|e| match e {
        crate::profiles::RenameError::Missing(n) => ApiError::not_found(format!("no profile {n}")),
        crate::profiles::RenameError::Taken(n) => ApiError::busy(format!("a profile named {n:?} exists already")),
    })?;
    Ok(Json(json!({ "ok": true, "name": to })))
}

/// `POST /api/profiles/{name}/duplicate` with `{"to": "Copy"}`: a copy of the
/// profile with its fan, GPU, monitor and device settings, as they are saved, so
/// a device that isn't plugged in doesn't stop it. From a paired computer only its
/// lighting is copied, as those settings stay with this PC.
async fn duplicate_profile(
    State(s): St,
    peer: Option<Peer>,
    Path(name): Path<String>,
    ApiJson(body): ApiJson<RenameBody>,
) -> ApiResult {
    let to = crate::profiles::check_new_name(&body.to).map_err(ApiError::bad)?;
    let settings = from_this_pc(peer).is_ok();
    s.duplicate_profile(&name, &to, settings).map_err(|e| match e {
        crate::profiles::RenameError::Missing(n) => ApiError::not_found(format!("no profile {n}")),
        crate::profiles::RenameError::Taken(n) => ApiError::busy(format!("a profile named {n:?} exists already")),
    })?;
    Ok(Json(json!({ "ok": true, "name": to })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RenameBody {
    to: String,
}

async fn get_profile(State(s): St, Path(name): Path<String>) -> Result<Json<SceneSpec>, ApiError> {
    lock(&s.config)
        .profiles
        .get(&name)
        .cloned()
        .map(Json)
        .ok_or_else(|| ApiError::not_found(format!("no profile {name}")))
}

async fn put_profile(State(s): St, Path(name): Path<String>, ApiJson(body): ApiJson<Value>) -> ApiResult {
    one_at_a_time(move || save_profile(&s, &name, body)).await
}

fn save_profile(s: &AppState, name: &str, body: Value) -> ApiResult {
    let scene: SceneSpec = parse_checked(body)?;
    scene.check_limits().map_err(ApiError::bad)?;
    scene.prepare();
    let name = name.trim().to_string();
    if name.is_empty() || name.chars().count() > 64 {
        return Err(ApiError::bad("profile names must be 1 to 64 characters"));
    }
    // Validate before storing: every layer must build.
    candela_core::Engine::new()
        .set_scene(scene.clone())
        .map_err(ApiError::bad)?;
    {
        let ps = lock(&s.profile);
        if ps.active == name {
            lock(&s.engine)
                .set_scene(scene.clone())
                .map_err(ApiError::bad)?;
        }
        lock(&s.config).profiles.insert(name, scene);
    }
    s.save_config();
    Ok(Json(json!({ "ok": true })))
}

async fn delete_profile(State(s): St, peer: Option<Peer>, Path(name): Path<String>) -> ApiResult {
    // The profile's fan and GPU settings go with it, and those stay with this PC.
    from_this_pc(peer)?;
    let alerts = {
        let ps = lock(&s.profile);
        let mut cfg = lock(&s.config);
        if ps.active == name {
            return Err(ApiError::bad("can't delete the active profile"));
        }
        if cfg.active_profile == name {
            return Err(ApiError::bad("can't delete the selected profile"));
        }
        if cfg.profiles.remove(&name).is_none() {
            return Err(ApiError::not_found(format!("no profile {name}")));
        }
        // Its fan and GPU settings go with it.
        crate::profile_settings::forget(&mut cfg, &name);
        // The alerts that switch to it switch to none. (Rules and hotkeys that switch to
        // it stay, and say that it is gone.)
        let lang = crate::language::Lang::of_screen(&cfg);
        crate::alerts::unlink_profile(&mut cfg.alerts, &name, lang)
    };
    crate::alerts::profile_deleted(&s, &name);
    s.save_config();
    Ok(Json(json!({ "ok": true, "alerts": alerts })))
}

async fn activate_profile(State(s): St, peer: Option<Peer>, Path(name): Path<String>) -> ApiResult {
    let this_pc = from_this_pc(peer).is_ok();
    blocking(move || activate(&s, this_pc, name)).await?
}

fn activate(s: &Arc<AppState>, this_pc: bool, name: String) -> ApiResult {
    if !lock(&s.config).profiles.contains_key(&name) {
        return Err(ApiError::not_found(format!("no profile {name}")));
    }
    // Paired computers switch the lighting; fans and graphics cards stay with this PC.
    if this_pc {
        s.activate_profile(&name).map_err(ApiError::bad)?;
    } else {
        let switch = crate::quick::Action::Profile { name };
        crate::quick::run_lighting(s, &switch).map_err(crate::quick::Refused::api)?;
    }
    Ok(Json(json!({ "ok": true })))
}

/// `GET /api/processes`: running process names, for picking a game. From this PC
/// only: what runs on it is private.
async fn processes(State(s): St, peer: Option<Peer>) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    let running = blocking(move || crate::programs::to_pick(&st.game_ctx.processes.running(), cfg!(windows))).await?;
    Ok(Json(json!({ "running": running })))
}

/// `GET /api/sensors`: every reading with its part, the parts (their source
/// groups, key figures and a graphics card's power), and the sources. Devices'
/// update rates only with Settings › Expert › Show update rates.
async fn sensors(State(s): St) -> ApiResult {
    let st = Arc::clone(&s);
    let answer = blocking(move || {
        // The list shows the graphics cards' fans too: read them on every poll for now.
        st.gpu_fan_reads.touch();
        let view = crate::sensor_parts::View::now(&st);
        let mut sources = lock(&st.sensors).sources.clone();
        if !view.rates {
            sources.retain(|x| x.name != crate::monitor::UPDATE_RATES);
        }
        let readings: Vec<Value> = view
            .entries
            .iter()
            .map(|e| {
                let mut v = json!(e);
                v["part"] = view.parts.reading_json(&e.reading.id);
                v
            })
            .collect();
        let cards = lock(&st.config).graphics_cards.clone();
        json!({
            "sources": sources, "readings": readings, "parts": view.parts_json(), "update_rates": view.rates,
            "graphics_cards": { "as_one": cards.as_one, "order": cards.order },
        })
    })
    .await?;
    Ok(Json(answer))
}

/// `PUT /api/sensors/parts`: `{"group": "wireview/1A2B3C4D5E6F", "part":
/// "gpu:pci-1-0-0"}` puts a source group's readings in another part, `"part":
/// "own"` in a part of their own, `"part": null` back where Candela puts them.
/// From this PC only.
async fn put_sensor_part(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<SensorPartChoice>) -> ApiResult {
    use crate::sensor_parts::{MAX_CHOICES, OWN, check_choice};
    from_this_pc(peer)?;
    let group = body.group.trim().to_string();
    let part = body.part.map(|p| p.trim().to_string());
    // The same checks as a whole-setup import's and the settings file's
    // (`sensor_parts::check`); taking a choice back checks its group alone.
    check_choice(&group, part.as_deref().unwrap_or(OWN)).map_err(ApiError::bad)?;
    {
        let mut cfg = lock(&s.config);
        match part {
            None => {
                cfg.sensor_parts.remove(&group);
            }
            Some(p) => {
                if !cfg.sensor_parts.contains_key(&group) && cfg.sensor_parts.len() >= MAX_CHOICES {
                    return Err(ApiError::bad(format!("at most {MAX_CHOICES} choices")));
                }
                cfg.sensor_parts.insert(group, p);
            }
        }
    }
    s.save_config();
    let chosen = lock(&s.config).sensor_parts.clone();
    Ok(Json(json!({ "ok": true, "sensor_parts": chosen })))
}

/// `PUT /api/sensors/cards`: the graphics cards' settings, any of
/// `{"card": "gpu:pci-1-0-0", "name": "Left card"}` (`"name": null` or `""`:
/// Candela's name again), `{"order": ["gpu:pci-2-0-0", …]}` (first first) and
/// `{"as_one": true}` (one panel on the overview). A name is kept with the
/// card's model, so it sticks to that card while it stays in that slot. From
/// this PC only; checked as a whole-setup import is (`sensor_parts::check_cards`).
async fn put_sensor_cards(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<SensorCards>) -> ApiResult {
    use crate::sensor_parts::{CardName, card_model, card_pci, check_card_name, check_cards};
    from_this_pc(peer)?;
    // What the card is called now is looked up first; then the settings are read,
    // changed and written under one lock, so two changes at the same moment both stay.
    let name = body.name.as_deref().map(str::trim).filter(|n| !n.is_empty());
    let named = match (&body.card, name) {
        (Some(card), Some(name)) => {
            card_pci(card).ok_or_else(|| ApiError::bad(format!("{card:?} isn't a graphics card's key")))?;
            check_card_name(name).map_err(ApiError::bad)?;
            // Kept with the model of the card there now.
            let st = Arc::clone(&s);
            let key = card.clone();
            let auto = blocking(move || {
                let view = crate::sensor_parts::View::now(&st);
                view.parts.part(&key).map(|p| p.auto_name.clone().unwrap_or_else(|| p.name.clone()))
            })
            .await?
            .ok_or_else(|| ApiError::bad(format!("no graphics card {card:?} now")))?;
            Some(CardName { name: name.to_string(), model: card_model(&auto) })
        }
        _ => None,
    };
    let mut cfg = lock(&s.config);
    let mut next = cfg.graphics_cards.clone();
    if let Some(card) = &body.card {
        card_pci(card).ok_or_else(|| ApiError::bad(format!("{card:?} isn't a graphics card's key")))?;
        match named {
            None => {
                next.names.remove(card);
            }
            Some(named) => {
                next.names.insert(card.clone(), named);
            }
        }
    } else if body.name.is_some() {
        return Err(ApiError::bad("a name needs its card"));
    }
    if let Some(order) = body.order {
        next.order = order.into_iter().map(|k| k.trim().to_string()).collect();
    }
    if let Some(on) = body.as_one {
        next.as_one = on;
    }
    check_cards(&next).map_err(ApiError::bad)?;
    cfg.graphics_cards = next.clone();
    drop(cfg);
    s.save_config();
    Ok(Json(json!({ "ok": true, "graphics_cards": next })))
}

/// The body of `PUT /api/sensors/cards`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SensorCards {
    card: Option<String>,
    name: Option<String>,
    order: Option<Vec<String>>,
    as_one: Option<bool>,
}

/// The body of `PUT /api/sensors/parts`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SensorPartChoice {
    group: String,
    part: Option<String>,
}

/// `POST /api/sensors/look-again`: the sources start afresh, as after a change of their
/// settings; a WireView port left alone after it answered nothing is tried again. From
/// this PC only.
async fn look_again_sensors(State(s): St, peer: Option<Peer>) -> ApiResult {
    from_this_pc(peer)?;
    monitor::spawn(Arc::clone(&s));
    Ok(Json(json!({ "ok": true })))
}

async fn reset_sensors(State(s): St) -> Json<Value> {
    for (e, _) in lock(&s.sensors).entries.values_mut() {
        e.reset();
    }
    Json(json!({ "ok": true }))
}

async fn signals(State(s): St) -> Json<Value> {
    let values = lock(&s.signals).snapshot();
    let mut catalog = candela_sensors::alias_catalog();
    // The WireView's signals only once its module is installed.
    if !crate::modules::installed(&lock(&s.config), crate::modules::WIREVIEW) {
        catalog.retain(|d| !d.name.starts_with("wireview."));
    }
    for g in lock(&s.games).values() {
        catalog.extend(g.signals.iter().cloned());
    }
    catalog.extend(s.lcds.reading_catalog());
    catalog.extend(crate::audio::signal_catalog());
    catalog.extend(crate::osd::signal_catalog());
    catalog.extend(crate::pc_power::signal_catalog());
    catalog.extend(crate::agents::signal_catalog(&lock(&s.config)));
    // What each `sensor:<id>` signal is, for pickers to name and group them
    // (by part; every update rate, whatever the Monitor page shows).
    let view = crate::sensor_parts::View::with(&s, true);
    // The sensors each friendly signal is read from now, as the service chooses them, so
    // that a picker doesn't need a copy of the rules (`cpu.clock` ← `sensor:hwinfo/…`).
    let from: Map<String, Value> = view
        .from
        .iter()
        .map(|(alias, ids)| (alias.clone(), json!(ids.iter().map(|id| format!("sensor:{id}")).collect::<Vec<_>>())))
        .collect();
    let sensors: Vec<Value> = {
        view.entries
            .iter()
            .map(|e| {
                let r = &e.reading;
                let (part, part_key) = view
                    .parts
                    .of(&r.id)
                    .map_or((r.hardware.clone(), ""), |(p, _)| (view.parts.title(p), p.key.as_str()));
                json!({
                    "name": format!("sensor:{}", r.id),
                    "hardware": r.hardware,
                    "part": part,
                    "part_key": part_key,
                    "label": r.label,
                    "kind": r.kind,
                    "unit": r.unit,
                    "min": e.min,
                    "max": e.max,
                })
            })
            .collect()
    };
    Json(json!({ "signals": values, "catalog": catalog, "sensors": sensors, "from": from }))
}

/// Most signals one `POST /api/signals` may set.
const MAX_SIGNALS_PER_POST: usize = 256;
/// Pushes may not grow the signal bus beyond this many signals (game
/// integrations count too: see [`candela_core::signals::MAX_SIGNALS`]).
const MAX_SIGNALS: usize = candela_core::signals::MAX_SIGNALS;

/// Checks pushed signals: names of 1 to 128 characters, finite numbers.
fn parse_signals(body: &Map<String, Value>) -> Result<Vec<(String, f32)>, ApiError> {
    if body.len() > MAX_SIGNALS_PER_POST {
        return Err(ApiError::bad(format!(
            "at most {MAX_SIGNALS_PER_POST} signals per request"
        )));
    }
    body.iter()
        .map(|(name, value)| {
            if name.trim().is_empty() || name.chars().count() > 128 {
                return Err(ApiError::bad("signal names must be 1 to 128 characters"));
            }
            let v = value
                .as_f64()
                .map(|v| v as f32)
                .filter(|v| v.is_finite())
                .ok_or_else(|| ApiError::bad(format!("{name}: values must be finite numbers")))?;
            Ok((name.clone(), v))
        })
        .collect()
}

/// Longest lifetime a push may give its signals (`ttl`, in seconds): a day.
const MAX_PUSH_TTL_S: f64 = 86_400.0;

/// The lifetime a push asks for in its `ttl` (seconds; absent or `null`: 30 s).
fn parse_ttl(ttl: Option<Value>) -> Result<std::time::Duration, ApiError> {
    match ttl {
        None | Some(Value::Null) => Ok(candela_core::signals::PUSH_TTL),
        Some(v) => v
            .as_f64()
            .filter(|t| (0.1..=MAX_PUSH_TTL_S).contains(t))
            .map(std::time::Duration::from_secs_f64)
            .ok_or_else(|| ApiError::bad("ttl must be a number of seconds from 0.1 to 86400")),
    }
}

/// `POST /api/signals`: sets signals from scripts and other tools. They go stale
/// (read as missing) `ttl` seconds later, 30 by default, unless pushed again.
async fn post_signals(State(s): St, peer: Option<Peer>, ApiJson(mut body): ApiJson<Map<String, Value>>) -> ApiResult {
    let ttl = parse_ttl(body.remove("ttl"))?;
    let values = parse_signals(&body)?;
    // What an alert that turns the PC off may watch: pushed from this PC only.
    let names = values.iter().map(|(k, _)| k.as_str());
    crate::alerts::check_push(&s, from_this_pc(peer).is_ok(), names).map_err(ApiError::forbidden)?;
    let count = values.len();
    let mut bus = lock(&s.signals);
    // Stale signals don't count against the limit.
    bus.drop_stale();
    let new = values.iter().filter(|(k, _)| bus.get(k).is_none()).count();
    if bus.len() + new > MAX_SIGNALS {
        return Err(ApiError::bad(format!(
            "too many signals (at most {MAX_SIGNALS})"
        )));
    }
    bus.extend_pushed(values, ttl);
    Ok(Json(json!({ "ok": true, "set": count })))
}

/// `GET /api/games/wt/overspeed-warning`: whether the active profile turns the
/// LEDs red while War Thunder's overspeed state lasts: its reactions to
/// `wt.overspeed` and how many of them are on.
async fn overspeed_warning_get(State(s): St) -> Json<Value> {
    Json(warning_view(&s, &candela_core::scene::war_thunder_overspeed_reaction().event))
}

/// `GET /api/games/wt/overg-warning`: the same for the over-G state
/// (`wt.overg`, a steady amber while it lasts).
async fn overg_warning_get(State(s): St) -> Json<Value> {
    Json(warning_view(&s, &candela_core::scene::war_thunder_overg_reaction().event))
}

/// The active profile's reactions to a warning's `event`: how many, how many on.
fn warning_view(s: &AppState, event: &str) -> Value {
    let profile = lock(&s.profile).active.clone();
    let (reactions, enabled) = lock(&s.engine)
        .scene()
        .reactions
        .iter()
        .filter(|r| r.event == event)
        .fold((0, 0), |(n, on), r| (n + 1, on + usize::from(r.enabled)));
    json!({ "profile": profile, "event": event, "reactions": reactions, "enabled": enabled })
}

#[derive(Deserialize)]
struct OverspeedWarning {
    enabled: bool,
}

/// `PUT /api/games/wt/overspeed-warning` `{"enabled": bool}`: turns the active
/// profile's reactions to `wt.overspeed` on or off. Turned on in a profile
/// without one, it gets Candela's (red over everything while the state lasts):
/// War Thunder's reactions come without it, as it needs a table of limits.
async fn overspeed_warning_put(State(s): St, ApiJson(body): ApiJson<OverspeedWarning>) -> ApiResult {
    warning_put(&s, candela_core::scene::war_thunder_overspeed_reaction(), body.enabled)
}

/// `PUT /api/games/wt/overg-warning` `{"enabled": bool}`: the same for the
/// over-G state; a profile without a reaction to `wt.overg` gets Candela's.
async fn overg_warning_put(State(s): St, ApiJson(body): ApiJson<OverspeedWarning>) -> ApiResult {
    warning_put(&s, candela_core::scene::war_thunder_overg_reaction(), body.enabled)
}

/// Turns the active profile's reactions to `default`'s event on or off, adding
/// `default` when there is none to turn on.
fn warning_put(s: &AppState, default: candela_core::reactions::ReactionRule, on: bool) -> ApiResult {
    let event = default.event.clone();
    let mut refused = None;
    update_scene(s, |scene| {
        let mut changed = false;
        let mut found = false;
        for r in scene.reactions.iter_mut().filter(|r| r.event == default.event) {
            found = true;
            changed |= r.enabled != on;
            r.enabled = on;
        }
        if !found && on {
            scene.reactions.push(default);
            if let Err(e) = scene.check_limits() {
                scene.reactions.pop();
                refused = Some(e);
                return false;
            }
            changed = true;
        }
        changed
    })?;
    if let Some(e) = refused {
        return Err(ApiError::bad(e));
    }
    Ok(Json(warning_view(s, &event)))
}

/// `POST /api/events`: fires an event. A text longer than 256 characters is cut
/// (see `Event::limited`).
async fn post_event(State(s): St, ApiJson(ev): ApiJson<Event>) -> ApiResult {
    use candela_core::signals::MAX_EVENT_NAME;
    if ev.name.trim().is_empty() || ev.name.chars().count() > MAX_EVENT_NAME {
        return Err(ApiError::bad("event name must be 1 to 128 characters"));
    }
    if ev.value.is_some_and(|v| !v.is_finite()) {
        return Err(ApiError::bad("an event's value must be a finite number"));
    }
    s.push_event(ev);
    Ok(Json(json!({ "queued": true })))
}

/// `GET /api/screens`: the monitors that can be captured and the capture status.
async fn screens(State(s): St) -> Result<Json<Value>, ApiError> {
    let source = lock(&s.screen).source().clone();
    // Listing monitors takes a few milliseconds on Windows.
    let screens = blocking(move || source.monitors()).await?;
    let capture = lock(&s.screen).status();
    Ok(Json(json!({ "screens": screens, "capture": capture })))
}

/// Every text in `v` without the folder `dir` (`…` in its place), for another
/// computer: the folder holds the account's name.
fn without_folder(v: &mut Value, dir: Option<&std::path::Path>) {
    fn hide(v: &mut Value, dir: &str) {
        match v {
            Value::String(text) if text.contains(dir) => *text = text.replace(dir, "…"),
            Value::Array(list) => list.iter_mut().for_each(|x| hide(x, dir)),
            Value::Object(map) => map.values_mut().for_each(|x| hide(x, dir)),
            _ => {}
        }
    }
    if let Some(dir) = dir.map(|d| d.display().to_string()).filter(|d| !d.is_empty()) {
        hide(v, &dir);
    }
}

async fn get_settings(State(s): St, peer: Option<Peer>) -> Json<Value> {
    let here = from_this_pc(peer).is_ok();
    let cfg = lock(&s.config).clone();
    let ov = &s.overrides;
    let mut games = serde_json::to_value(&cfg.games).unwrap_or_default();
    if let Some(g) = games.as_object_mut() {
        // Paths of this PC's programs: they may hold the account's name.
        if !here {
            g.remove("companions");
            // What a rule waits for says what goes on when its profile runs.
            if let Some(rules) = g.get_mut("auto_profiles").and_then(Value::as_array_mut) {
                for (view, r) in rules.iter_mut().zip(&cfg.games.auto_profiles) {
                    crate::profiles::without_private(view, r);
                }
            }
        }
    }
    let mut developer_status = crate::logging::status();
    if !here {
        developer_status["log_file"] = Value::Null;
    }
    Json(json!({
        "bind": cfg.bind,
        "tailscale": cfg.tailscale,
        "fps": cfg.fps,
        "brightness": cfg.brightness,
        "profile_fade_ms": cfg.profile_fade_ms,
        "demo": cfg.demo,
        "hid": cfg.hid,
        "experimental_drivers": cfg.experimental_drivers,
        "openrgb": cfg.openrgb,
        "sensors": cfg.sensors,
        "games": games,
        "screen": cfg.screen,
        "smbus": cfg.smbus,
        "hold_in_games": cfg.hold_in_games,
        "updates": cfg.updates.view(),
        "developer": cfg.developer,
        "startup": cfg.startup,
        "developer_status": developer_status,
        // Read-only: the optional modules installed (War Thunder's, the
        // WireView's and Wave Link's settings show only with theirs).
        "optional_modules": crate::modules::optional_installed(&cfg),
        "effective": {
            "bind": ov.bind(&cfg),
            "fps": s.fps(),
            "demo": ov.demo(&cfg),
            "hid": ov.hid(&cfg),
            "experimental_drivers": ov.experimental(&cfg),
            "openrgb": ov.openrgb(&cfg),
        },
        "config_path": here.then(|| s.config_path.display().to_string()),
    }))
}

#[derive(Deserialize)]
struct SettingsPatch {
    bind: Option<String>,
    fps: Option<f32>,
    brightness: Option<f32>,
    /// Profile switches crossfade this long (0 cuts); at most 10 s.
    profile_fade_ms: Option<u32>,
    demo: Option<bool>,
    hid: Option<bool>,
    experimental_drivers: Option<bool>,
    openrgb: Option<Vec<OpenRgbServer>>,
    /// The sections below are merged into the current values (JSON merge patch).
    sensors: Option<Value>,
    games: Option<Value>,
    screen: Option<Value>,
    smbus: Option<Value>,
    /// Graphics card and RAM lighting holds still while a game runs.
    hold_in_games: Option<bool>,
    /// `token`: a new token; `""` removes it.
    updates: Option<Value>,
    /// `debug_log`, `console`: applied at once.
    developer: Option<Value>,
    /// `open_window`, `delay_s`: used at the next start.
    startup: Option<Value>,
    /// Also listen on this PC's Tailscale address: applied at once.
    tailscale: Option<bool>,
}

/// The longest profile crossfade, in milliseconds.
const MAX_PROFILE_FADE_MS: u32 = 10_000;

/// What a settings change requires.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct SettingsEffects {
    rescan: bool,
    restart_required: bool,
    sensors: bool,
    /// The game integrations (and adapters) must be reloaded.
    games: bool,
    /// The auto-profile rules changed.
    rules: bool,
    /// The screen-capture settings changed.
    screen: bool,
    /// The update settings changed in a way worth checking again for.
    update_check: bool,
    /// The developer settings changed (log level, console window).
    developer: bool,
    /// The settings of the games' lighting SDKs changed.
    chroma: bool,
    /// Listening on the Tailscale address was turned on or off.
    tailscale: bool,
}

/// Applies a JSON merge patch (RFC 7386): objects merge key by key, `null` removes
/// a key (so it takes its default), anything else replaces the value.
fn merge_patch(target: &mut Value, patch: &Value) {
    let Value::Object(changes) = patch else {
        *target = patch.clone();
        return;
    };
    if !target.is_object() {
        *target = json!({});
    }
    if let Value::Object(fields) = target {
        for (key, value) in changes {
            if value.is_null() {
                fields.remove(key);
            } else {
                merge_patch(fields.entry(key.clone()).or_insert(Value::Null), value);
            }
        }
    }
}

/// Merges `patch` into a settings section and parses the result. A section is an
/// object, so its patch must be one: anything else would replace the whole section
/// (and slip past the checks that look at its fields).
fn merged<T: Serialize + DeserializeOwned>(current: &T, patch: &Value, section: &str) -> Result<T, ApiError> {
    if !patch.is_object() {
        return Err(ApiError::bad(format!("{section} must be an object of the settings to change")));
    }
    let mut value = serde_json::to_value(current).map_err(ApiError::internal)?;
    merge_patch(&mut value, patch);
    let parsed: T = serde_path_to_error::deserialize(&value).map_err(|e| ApiError::bad(format!("{section}: {e}")))?;
    crate::config::check_numbers(&value, &parsed).map_err(|e| ApiError::bad(format!("{section}.{e}")))?;
    Ok(parsed)
}

fn check_rules(rules: &[AutoProfileRule]) -> Result<(), ApiError> {
    candela_games::check_auto_profiles(rules).map_err(ApiError::bad)
}

/// The games settings apart from the auto-profile rules, the programs that start with
/// a game and the games' lighting SDKs (which apply without reloading anything): what the integrations use.
fn integrations(g: &GamesConfig) -> GamesConfig {
    let mut g = GamesConfig {
        auto_profiles: Vec::new(),
        companions: Vec::new(),
        ..g.clone()
    };
    g.set_game_lighting(Default::default());
    g
}

/// Checks a settings patch and applies it to `cfg`. When any part is invalid,
/// nothing changes.
fn apply_settings(cfg: &mut Config, p: SettingsPatch) -> Result<SettingsEffects, ApiError> {
    if let Some(b) = &p.bind
        && b.parse::<std::net::SocketAddr>().is_err()
    {
        return Err(ApiError::bad("bind must look like 127.0.0.1:7733"));
    }
    // Its devices would be opened twice.
    if let Some(server) = p.openrgb.as_deref().and_then(crate::config::openrgb_listed_twice) {
        return Err(ApiError::bad(format!("the OpenRGB server {server} is listed twice")));
    }
    // 1e39 reads as infinity in an `f32`, which the configuration file can't keep.
    for (name, v) in [("fps", p.fps), ("brightness", p.brightness)] {
        if v.is_some_and(|v| !v.is_finite()) {
            return Err(ApiError::bad(format!("{name} is out of range")));
        }
    }
    let sensors = p.sensors.as_ref().map(|v| merged(&cfg.sensors, v, "sensors")).transpose()?;
    let games = p
        .games
        .as_ref()
        .map(|v| merged::<GamesConfig>(&cfg.games, v, "games"))
        .transpose()?
        .map(|mut g| {
            g.companions.iter_mut().for_each(|r| r.normalize());
            g
        });
    let screen = p.screen.as_ref().map(|v| merged(&cfg.screen, v, "screen")).transpose()?;
    let smbus = p.smbus.as_ref().map(|v| merged(&cfg.smbus, v, "smbus")).transpose()?;
    let developer = p.developer.as_ref().map(|v| merged(&cfg.developer, v, "developer")).transpose()?;
    let startup = p
        .startup
        .as_ref()
        .map(|v| merged::<crate::config::StartupConfig>(&cfg.startup, v, "startup"))
        .transpose()?;
    if startup.as_ref().is_some_and(|s| s.delay_s > crate::config::MAX_STARTUP_DELAY_S) {
        return Err(ApiError::bad(format!(
            "startup.delay_s is at most {} seconds",
            crate::config::MAX_STARTUP_DELAY_S
        )));
    }
    // Where updates come from decides what code runs here, so the website can't
    // change it: `updates.repo` is only read from the configuration file. Checked
    // on what the patch asks for and on the merged result.
    let repo_locked = || ApiError::bad("updates.repo can only be changed in the configuration file");
    if p.updates.as_ref().and_then(|v| v.get("repo")).is_some_and(|r| {
        r.as_str().map(str::trim) != Some(cfg.updates.repo.as_str())
    }) {
        return Err(repo_locked());
    }
    let updates = p
        .updates
        .as_ref()
        .map(|v| merged::<crate::update::UpdateConfig>(&cfg.updates, v, "updates"))
        .transpose()?;
    if updates.as_ref().is_some_and(|u| u.repo.trim() != cfg.updates.repo) {
        return Err(repo_locked());
    }
    let updates = updates.map(|u| crate::update::UpdateConfig {
        repo: cfg.updates.repo.clone(),
        ..u
    });
    if let Some(g) = &games {
        check_rules(&g.auto_profiles)?;
        candela_games::companions::check_all(&g.companions).map_err(|e| ApiError::bad(format!("games.companions: {e}")))?;
        g.war_thunder.check().map_err(|e| ApiError::bad(format!("games.war_thunder.{e}")))?;
    }

    let mut fx = SettingsEffects::default();
    if let Some(b) = p.bind {
        fx.restart_required |= b != cfg.bind;
        cfg.bind = b;
    }
    if let Some(v) = p.tailscale {
        fx.tailscale = v != cfg.tailscale;
        cfg.tailscale = v;
    }
    if let Some(f) = p.fps {
        cfg.fps = f.clamp(1.0, 240.0);
    }
    if let Some(b) = p.brightness {
        crate::quick::remember_restore(cfg, b);
        cfg.brightness = b.clamp(0.0, 1.0);
    }
    if let Some(ms) = p.profile_fade_ms {
        cfg.profile_fade_ms = ms.min(MAX_PROFILE_FADE_MS);
    }
    if let Some(v) = p.demo {
        fx.rescan |= v != cfg.demo;
        cfg.demo = v;
    }
    if let Some(v) = p.hid {
        fx.rescan |= v != cfg.hid;
        // The motherboard's Super I/O chip is read only with native drivers on.
        fx.sensors |= v != cfg.hid;
        cfg.hid = v;
    }
    if let Some(v) = p.experimental_drivers {
        fx.rescan |= v != cfg.experimental_drivers;
        // The sensors read ASUS Power Detector+ and the motherboard's Super I/O chip
        // only with experimental drivers on.
        fx.sensors |= v != cfg.experimental_drivers;
        cfg.experimental_drivers = v;
    }
    if let Some(v) = p.openrgb {
        fx.rescan |= v != cfg.openrgb;
        cfg.openrgb = v;
    }
    if let Some(v) = sensors {
        fx.sensors |= v != cfg.sensors;
        cfg.sensors = v;
    }
    if let Some(v) = smbus {
        fx.rescan |= v != cfg.smbus;
        cfg.smbus = v;
    }
    if let Some(v) = p.hold_in_games {
        cfg.hold_in_games = v;
    }
    if let Some(v) = games {
        fx.games = integrations(&v) != integrations(&cfg.games);
        fx.rules = v.auto_profiles != cfg.games.auto_profiles;
        fx.chroma = v.game_lighting() != cfg.games.game_lighting();
        cfg.games = v;
    }
    if let Some(v) = startup {
        cfg.startup = v;
    }
    if let Some(v) = updates {
        let asked = v.check && !cfg.updates.check || v.channel != cfg.updates.channel;
        fx.update_check |= asked && v.check;
        cfg.updates = v;
    }
    if let Some(mut v) = screen {
        v.max_fps = v.max_fps.clamp(1, ScreenConfig::MAX_FPS);
        fx.screen = v != cfg.screen;
        cfg.screen = v;
    }
    if let Some(v) = developer {
        fx.developer = v != cfg.developer;
        cfg.developer = v;
    }
    Ok(fx)
}

/// `PATCH /api/settings`. From this PC only.
async fn patch_settings(State(s): St, peer: Option<Peer>, ApiJson(p): ApiJson<SettingsPatch>) -> ApiResult {
    from_this_pc(peer)?;
    // The automatic tuning's card stays on the drivers it started with until
    // stock is back: demo mode doesn't switch while a search runs.
    let demo_now = lock(&s.config).demo;
    if p.demo.is_some_and(|v| v != demo_now) && crate::gpu_tune::running_tune(&s).is_some() {
        return Err(ApiError::busy("the automatic tuning runs: stop it before switching demo mode"));
    }
    let fx = apply_settings(&mut lock(&s.config), p)?;
    let (fps, brightness) = {
        let cfg = lock(&s.config);
        (s.overrides.fps(&cfg), cfg.brightness)
    };
    s.set_fps(fps);
    lock(&s.engine).set_master_brightness(brightness);
    s.save_config();
    if fx.tailscale {
        s.tailscale.apply().await;
    }
    if fx.sensors {
        monitor::spawn(Arc::clone(&s));
    }
    if fx.screen {
        let settings = lock(&s.config).screen.capture_settings();
        lock(&s.screen).set_settings(settings);
    }
    if fx.update_check {
        s.updates.request_check();
    }
    let mut dev_notes = Vec::new();
    if fx.developer {
        let dev = lock(&s.config).developer.clone();
        crate::logging::set_debug(dev.debug_log);
        if let Err(e) = crate::logging::set_console(dev.console) {
            dev_notes.push(e);
        }
    }
    let st = Arc::clone(&s);
    let notes = blocking(move || {
        // Starting or stopping the games' endpoints binds sockets and joins a thread.
        if fx.chroma {
            let lighting = lock(&st.config).games.game_lighting();
            st.chroma.apply(&lighting);
        }
        if fx.games {
            games::reload_changed(&st);
        }
        if fx.games || fx.rules {
            profiles::spawn(Arc::clone(&st));
        }
        if fx.rescan { st.rescan() } else { Vec::new() }
    })
    .await?;
    let notes: Vec<String> = dev_notes.into_iter().chain(notes).collect();
    Ok(Json(json!({ "ok": true, "notes": notes, "restart_required": fx.restart_required })))
}

/// The largest message a live client may send: a [`LiveRequest`], a line of JSON.
const LIVE_MAX_MESSAGE: usize = 4096;
/// How long one message may take to go out to a live client. One that stopped
/// reading (a sleeping laptop, a stalled connection) is dropped then, instead of
/// keeping its place and its queue; the website connects again by itself.
#[cfg(not(test))]
const LIVE_SEND_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
#[cfg(test)]
const LIVE_SEND_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(500);

async fn live(ws: WebSocketUpgrade, State(s): St, peer: Option<Peer>) -> Response {
    let here = from_this_pc(peer).is_ok();
    // Taken before the upgrade: a new code from then on ends this connection too.
    let started = s.live_ends[usize::from(here)].load(Ordering::Acquire);
    // The website asks for `candela` (with its key as a second one, see
    // `local_auth.rs`) and gets it back; a client that asks for none gets none.
    ws.protocols([local_auth::LIVE_PROTOCOL])
        .max_message_size(LIVE_MAX_MESSAGE)
        .max_frame_size(LIVE_MAX_MESSAGE)
        .on_upgrade(move |socket| live_socket(socket, s, here, started))
}

/// Sends `msg` to a live client; `false` when it failed or took longer than
/// [`LIVE_SEND_TIMEOUT`].
async fn live_send(socket: &mut WebSocket, msg: Message) -> bool {
    matches!(tokio::time::timeout(LIVE_SEND_TIMEOUT, socket.send(msg)).await, Ok(Ok(())))
}

/// A live client hears from the service at least this often: when nothing else
/// went out for this long, a heartbeat does (`{"type": "heartbeat"}`). The status
/// comes every second while the render loop runs, but that loop can pause (it is
/// restarted after a panic) while the connection is fine; the website takes a
/// socket that stays quiet for 5 s as stalled and connects again.
#[cfg(not(test))]
const LIVE_HEARTBEAT: std::time::Duration = std::time::Duration::from_secs(2);
#[cfg(test)]
const LIVE_HEARTBEAT: std::time::Duration = std::time::Duration::from_millis(300);

/// `here`: the page is on this PC. `started`: its count of [`AppState::live_ends`]
/// when it asked.
async fn live_socket(mut socket: WebSocket, s: Arc<AppState>, here: bool, started: u64) {
    use tokio::sync::broadcast::error::RecvError;
    // Counted once it listens, the LEDs first: the render loop wakes for a new client
    // and sends it the colours at once.
    let mut rx = s.live.subscribe();
    // Another computer's LEDs and pictures leave the screen out (see `render.rs`).
    let away_leds = || (!here).then_some(&s.live_leds_away);
    if let Some(away) = away_leds() {
        away.fetch_add(1, Ordering::Release);
    }
    s.live_leds.fetch_add(1, Ordering::Release);
    s.live_clients.fetch_add(1, Ordering::Release);
    // Whether this client takes the LEDs' colours (see `live_request`): until it says no.
    let mut leds = true;
    // Whether it watches the effect over the canvas, and which picture is its own:
    // each connection shows its part of the canvas.
    let mut canvas = false;
    // When something last went out to this client.
    let mut sent = tokio::time::Instant::now();
    static CONNECTIONS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let id = CONNECTIONS.fetch_add(1, Ordering::Relaxed);
    if !here {
        s.canvas_watch.elsewhere(id);
    }
    // A new pairing code or local token ends the connections it let in. The loop
    // wakes at least every heartbeat to look.
    let ends = &s.live_ends[usize::from(here)];
    while !s.shutdown.load(Ordering::Relaxed) && ends.load(Ordering::Acquire) == started {
        tokio::select! {
            msg = rx.recv() => {
                let out = match msg {
                    Ok(Live::Frame(bytes)) if leds => Message::Binary(bytes.as_ref().clone().into()),
                    Ok(Live::FrameFor { here: h, bytes }) if leds && h == here => Message::Binary(bytes.as_ref().clone().into()),
                    Ok(Live::Canvas { away, bytes }) if canvas && s.canvas_watch.is_for(id, away, &bytes) => {
                        Message::Binary(bytes.as_ref().clone().into())
                    }
                    Ok(Live::TextFor { here: h, text }) if h == here => Message::Text(text.as_ref().clone().into()),
                    Ok(Live::Frame(_) | Live::FrameFor { .. } | Live::Canvas { .. } | Live::TextFor { .. }) => continue,
                    Ok(Live::Text(text)) => Message::Text(text.as_ref().clone().into()),
                    Err(RecvError::Lagged(_)) => continue,
                    Err(RecvError::Closed) => break,
                };
                if !live_send(&mut socket, out).await {
                    break;
                }
                sent = tokio::time::Instant::now();
            }
            () = tokio::time::sleep_until(sent + LIVE_HEARTBEAT) => {
                if !live_send(&mut socket, Message::Text(r#"{"type":"heartbeat"}"#.into())).await {
                    break;
                }
                sent = tokio::time::Instant::now();
            }
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                Some(Ok(Message::Text(text))) => {
                    match live_request(&text) {
                        Some(LiveRequest::Canvas(view)) => {
                            s.canvas_watch.watch(id, view);
                            canvas = true;
                        }
                        Some(LiveRequest::NoCanvas) => {
                            s.canvas_watch.unwatch(id);
                            canvas = false;
                        }
                        Some(LiveRequest::Leds(on)) if on != leds => {
                            for count in std::iter::once(&s.live_leds).chain(away_leds()) {
                                if on {
                                    count.fetch_add(1, Ordering::Relaxed);
                                } else {
                                    count.fetch_sub(1, Ordering::Relaxed);
                                }
                            }
                            leds = on;
                        }
                        Some(LiveRequest::Leds(_)) | None => continue,
                    }
                    // A picture or a frame at once, even of lighting that stands still.
                    s.render_wake.wake();
                }
                Some(Ok(_)) => {}
            },
            _ = s.shutdown_notify.notified() => break,
        }
    }
    s.canvas_watch.closed(id);
    if canvas {
        s.render_wake.wake();
    }
    if leds {
        for count in std::iter::once(&s.live_leds).chain(away_leds()) {
            count.fetch_sub(1, Ordering::Relaxed);
        }
    }
    s.live_clients.fetch_sub(1, Ordering::Relaxed);
}

/// What a live client asks for.
#[derive(Debug, PartialEq)]
enum LiveRequest {
    /// The effect over the canvas, drawn for the part it shows (left, top, right,
    /// bottom, 0..=1; `None`: all of it).
    Canvas(Option<[f32; 4]>),
    /// No canvas any more.
    NoCanvas,
    /// The LEDs' colours, or none: a page that shows no LEDs has no use for them.
    Leds(bool),
}

/// A live client's message: `{"type": "canvas", "on": true, "view": [left, top,
/// right, bottom]}` (`view` is optional), `{"type": "canvas", "on": false}` or
/// `{"type": "leds", "on": …}`. Anything else is `None`.
fn live_request(text: &str) -> Option<LiveRequest> {
    #[derive(serde::Deserialize)]
    struct Request {
        #[serde(rename = "type")]
        kind: String,
        on: bool,
        #[serde(default)]
        view: Option<[f32; 4]>,
    }
    let r: Request = serde_json::from_str(text).ok()?;
    match (r.kind.as_str(), r.on) {
        ("canvas", true) => Some(LiveRequest::Canvas(r.view.filter(|v| v.iter().all(|x| x.is_finite())))),
        ("canvas", false) => Some(LiveRequest::NoCanvas),
        ("leds", on) => Some(LiveRequest::Leds(on)),
        _ => None,
    }
}

#[cfg(test)]
mod page_error_tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn page_errors_are_short_and_ten_an_hour() {
        let mut times = std::collections::VecDeque::new();
        let start = Instant::now();
        for _ in 0..PAGE_ERRORS_AN_HOUR {
            assert!(page_error_turn(&mut times, start));
        }
        assert!(!page_error_turn(&mut times, start + Duration::from_secs(60)));
        assert!(page_error_turn(&mut times, start + Duration::from_secs(3600)));
        assert_eq!(page_error_text("x is undefined\n    at mount (gpu.js:1:2)"), "x is undefined");
        assert_eq!(page_error_text("a\u{1b}[31mb"), "a[31mb");
        let long = page_error_text(&"é".repeat(1000));
        assert_eq!(long.chars().count(), PAGE_ERROR_CHARS + 1);
    }
}
