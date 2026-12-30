//! Elgato Wave Link 3 (the Wave Link module, Modules → Audio, and its card on the
//! Audio page): Candela re-arms the effects Wave Link sometimes
//! leaves dead after sign-in or wake. The client is `candela_audio::wavelink`
//! (experimental); this is where the service starts and stops it, tells it what
//! happened and lets people use it.
//!
//! - **The module.** Optional, like War Thunder (`modules.rs`): until it is
//!   installed nothing of it runs or shows. The client doesn't start (nothing
//!   looks for Wave Link's port file or connects), the card, the hotkey action and
//!   quick control's re-arm aren't offered, and the routes but `GET` answer 404
//!   ([`NOT_INSTALLED`]). Installing starts the client at once ([`sync`]);
//!   removing it stops the client and closes the connection (an effect being
//!   re-armed is switched back on first). What it remembers stays in the
//!   configuration for when it is installed again.
//! - **Where.** Only where Wave Link can run (Windows), from the service's start
//!   or from installing the module; elsewhere the client stays off and the routes
//!   say so. It looks for Wave Link quietly and connects by itself.
//! - **By itself,** only in a short window after the service starts with the
//!   session (within five minutes of sign-in), after signing in again (unlocking the
//!   session), after waking from sleep or hibernation (both from
//!   `session_events.rs`) and after Wave Link starts; never mid-session (nor when
//!   the module is installed mid-session). "Re-arm effects after sign-in and wake"
//!   (`auto_rearm`, on by default) turns that off.
//! - **On request:** the card's button, the hotkey action (`hotkeys.rs`) and
//!   quick control's `wavelink_rearm` (`quick.rs`, which the Stream Deck plugin
//!   uses).
//! - **Remembered** in the configuration (`wavelink`): whether Wave Link was seen,
//!   the setting, which effects the user wants on, and which channels and inputs
//!   re-arms leave out (the card's "Re-arm" off; `excluded`), all by ids. The
//!   client keeps it while it runs and saves it after each change.
//!
//! Routes (see "Elgato Wave Link" in docs/develop/api/wave-link.md):
//!
//! - `GET /api/wavelink`: the card's status, with whether the module is installed.
//! - `PATCH /api/wavelink` (this PC only): `{"auto_rearm": bool}` and/or
//!   `{"excluded": [{"channel"} | {"device", "input"}, …]}` (the whole list).
//! - `POST /api/wavelink/rearm` (this PC only): re-arms the effects now.
//! - `PUT /api/wavelink/effect` (this PC only): `{"channel", "effect", "on"}` or
//!   `{"device", "input", "effect", "on"}`: switches an effect in Wave Link and
//!   remembers it.

use crate::config::Config;
use crate::state::{AppState, lock};
use crate::web::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc};
use axum::extract::State;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use candela_audio::wavelink::{Discovery, MAX_EXCLUDED, Owner, Refusal, Settings, Store, Timing, Wanted};
use serde_json::{Map, Value, json};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The service counts as started with the session when it starts this soon after
/// sign-in: a later start (an update, a restart by hand) is mid-session.
#[cfg(windows)]
const AT_SIGN_IN_S: u64 = 300;
/// How long switching an effect waits for Wave Link (behind a re-arm under way).
const SWITCH_WAIT: Duration = Duration::from_secs(10);
/// What the routes, quick control's re-arm and the hotkeys answer while the module
/// isn't installed.
pub const NOT_INSTALLED: &str = "the Wave Link module is off (Modules page)";

/// Whether the Wave Link module is installed: the one switch the client, the
/// routes, quick control's re-arm and the hotkey action follow.
pub fn enabled(cfg: &Config) -> bool {
    crate::modules::installed(cfg, crate::modules::WAVELINK)
}

/// Starts the client at the service's start, when the module is installed and
/// Wave Link can run here, with what the configuration remembers; it saves its
/// settings back there.
pub fn start(state: &Arc<AppState>) {
    apply(state, at_sign_in());
}

/// Brings the client in line with the module, after it was installed or removed:
/// installed, the client starts at once (as mid-session: no window opens);
/// removed, it stops and the connection closes (an effect being re-armed is
/// switched back on first). Blocking: stopping waits for the client's thread.
pub fn sync(state: &Arc<AppState>) {
    apply(state, false);
}

fn apply(state: &Arc<AppState>, at_sign_in: bool) {
    // One at a time, so an install and a removal close together can't cross.
    static ONE: Mutex<()> = Mutex::new(());
    let _one = lock(&ONE);
    let installed = enabled(&lock(&state.config));
    match place(state).filter(|_| installed) {
        Some((discovery, timing)) if !state.wavelink.running() => start_with(state, discovery, timing, at_sign_in),
        None if state.wavelink.running() => state.wavelink.shutdown(),
        _ => {}
    }
}

/// Where the client looks for Wave Link, and its timing: this PC's where Wave Link
/// can run (Windows), none elsewhere. A test gives its own in
/// `AppState::wavelink_place` (a port file in its folder, shorter waits).
fn place(state: &AppState) -> Option<(Discovery, Timing)> {
    #[cfg(test)]
    if let Some(place) = lock(&state.wavelink_place).clone() {
        return Some(place);
    }
    #[cfg(not(test))]
    let _ = state;
    candela_audio::wavelink::supported().then(|| (Discovery::system(), Timing::default()))
}

/// Whether Wave Link 3 is on this PC (its port file is there), for the Modules
/// page to point the module out. Only whether the file exists: nothing is read
/// from it and nothing connects, installed or not.
pub fn present(state: &AppState) -> bool {
    place(state).is_some_and(|(discovery, _)| discovery.present())
}

/// Starts the client with these places to look and this timing (tests give their
/// own: a port file in their folder, shorter waits).
pub(crate) fn start_with(state: &Arc<AppState>, discovery: Discovery, timing: Timing, at_sign_in: bool) {
    let settings = lock(&state.config).wavelink.clone();
    let weak = Arc::downgrade(state);
    let store: Store = Box::new(move |settings: &Settings| {
        if let Some(st) = weak.upgrade() {
            lock(&st.config).wavelink = settings.clone();
            st.save_config();
        }
    });
    state.wavelink.start(settings, discovery, timing, store, at_sign_in);
}

/// Whether this run began with the session (Windows: within five minutes of
/// sign-in).
fn at_sign_in() -> bool {
    #[cfg(windows)]
    let at = crate::system::win::seconds_since_logon().is_some_and(|s| s < AT_SIGN_IN_S);
    #[cfg(not(windows))]
    let at = false;
    at
}

/// The API's answer to a refusal: 409 while Wave Link isn't connected, 404 for an
/// effect it doesn't list, 502 when Wave Link didn't do it.
fn refused(r: Refusal) -> ApiError {
    let why = r.to_string();
    match r {
        Refusal::Unavailable(_) => ApiError::busy(why),
        Refusal::NotListed => ApiError::not_found(why),
        Refusal::Failed(_) => ApiError::upstream(why),
    }
}

/// Refuses other computers, and everything while the module isn't installed.
fn gate(s: &AppState, peer: Option<Peer>) -> Result<(), ApiError> {
    from_this_pc(peer)?;
    if !enabled(&lock(&s.config)) {
        return Err(ApiError::not_found(NOT_INSTALLED));
    }
    Ok(())
}

/// The card's status, with whether the module is installed. While the client
/// doesn't run (the module isn't installed, or elsewhere than on Windows), the
/// setting and whether Wave Link was seen come from the configuration.
fn view(state: &AppState) -> Value {
    let (installed, remembered) = {
        let cfg = lock(&state.config);
        (enabled(&cfg), cfg.wavelink.clone())
    };
    let mut status = state.wavelink.status();
    if !state.wavelink.running() {
        status.seen = remembered.seen;
        status.auto_rearm = remembered.auto_rearm;
        status.excluded = remembered.excluded;
    }
    let mut view = json!(status);
    view["installed"] = json!(installed);
    view
}

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/wavelink", get(get_wavelink).patch(patch_wavelink))
        .route("/api/wavelink/rearm", post(post_rearm))
        .route("/api/wavelink/effect", put(put_effect))
}

/// `GET /api/wavelink`, also while the module isn't installed (`installed`
/// false: the card points to the Modules page then).
async fn get_wavelink(State(s): St) -> Json<Value> {
    Json(view(&s))
}

/// `PATCH /api/wavelink` with `{"auto_rearm": bool}` and/or `{"excluded": [...]}`
/// (the whole list of channels and inputs re-arms leave out): saved, through the
/// client while it runs (it keeps the settings then). From this PC only, with the
/// module installed; nothing is saved when a value is wrong.
async fn patch_wavelink(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<Map<String, Value>>) -> ApiResult {
    gate(&s, peer)?;
    let mut auto = None;
    let mut left_out = None;
    for (key, value) in &body {
        match key.as_str() {
            "auto_rearm" => auto = Some(value.as_bool().ok_or_else(|| ApiError::bad("wavelink.auto_rearm must be true or false"))?),
            "excluded" => left_out = Some(excluded(value)?),
            other => return Err(ApiError::bad(format!("unknown Wave Link setting {other:?}"))),
        }
    }
    if auto.is_some() || left_out.is_some() {
        let st = Arc::clone(&s);
        blocking(move || {
            if let Some(on) = auto {
                set_auto(&st, on);
            }
            if let Some(list) = left_out {
                set_excluded(&st, list);
            }
        })
        .await?;
    }
    Ok(Json(view(&s)))
}

/// `excluded`: the channels and inputs re-arms leave out, each `{"channel": id}`
/// or `{"device": id, "input": id}` (the ids `GET` lists; ones Wave Link doesn't
/// list now are kept too), at most [`MAX_EXCLUDED`]. Repeats count once.
fn excluded(value: &Value) -> Result<Vec<Owner>, ApiError> {
    let wrong = || ApiError::bad(r#"wavelink.excluded must be a list of {"channel": id} or {"device": id, "input": id}"#);
    let list = value.as_array().ok_or_else(wrong)?;
    if list.len() > MAX_EXCLUDED {
        return Err(ApiError::bad(format!("wavelink.excluded takes at most {MAX_EXCLUDED} channels and inputs")));
    }
    let mut out: Vec<Owner> = Vec::new();
    for entry in list {
        let known = entry.as_object().is_some_and(|o| o.keys().all(|k| matches!(k.as_str(), "channel" | "device" | "input")));
        let owner = match serde_json::from_value::<Owner>(entry.clone()) {
            Ok(owner) if known => owner,
            _ => return Err(wrong()),
        };
        if !out.contains(&owner) {
            out.push(owner);
        }
    }
    Ok(out)
}

/// "Re-arm effects after sign-in and wake": the client's while it runs, else
/// straight into the configuration, for when it does.
fn set_auto(state: &AppState, on: bool) {
    if state.wavelink.set_auto(on).is_ok() {
        return;
    }
    let before = std::mem::replace(&mut lock(&state.config).wavelink.auto_rearm, on);
    if before != on {
        state.save_config();
    }
}

/// The channels and inputs re-arms leave out: the client's while it runs, else
/// straight into the configuration, for when it does.
fn set_excluded(state: &AppState, excluded: Vec<Owner>) {
    if state.wavelink.set_excluded(excluded.clone()).is_ok() {
        return;
    }
    let before = std::mem::replace(&mut lock(&state.config).wavelink.excluded, excluded.clone());
    if before != excluded {
        state.save_config();
    }
}

/// `POST /api/wavelink/rearm`: re-arms the effects now (the card shows it
/// `busy`, then the result as `last`). From this PC only, with the module
/// installed; 409 while Wave Link isn't connected.
async fn post_rearm(State(s): St, peer: Option<Peer>) -> ApiResult {
    gate(&s, peer)?;
    s.wavelink.rearm().map_err(refused)?;
    Ok(Json(view(&s)))
}

/// `PUT /api/wavelink/effect`: switches one effect Wave Link lists on or off, and
/// remembers it as wanted so. From this PC only, with the module installed.
async fn put_effect(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<Value>) -> ApiResult {
    gate(&s, peer)?;
    let wanted: Wanted = crate::web::parse_checked(body)?;
    let st = Arc::clone(&s);
    blocking(move || st.wavelink.switch(wanted.key, wanted.on, SWITCH_WAIT)).await?.map_err(refused)?;
    Ok(Json(view(&s)))
}
