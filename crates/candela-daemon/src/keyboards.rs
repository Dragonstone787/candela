//! The keyboards of this PC as things with keys, for the Keybinds page's drawing of the
//! user's own: which size each connected one is and what it has besides (from the names
//! its lighting gives the keys and from the keys it tells of itself,
//! [`candela_core::keys`]), and which key is at each place with the keyboard layout in use
//! ([`crate::hotkeys::keys_by_place`]). Besides, the mice Candela knows, to name the one
//! drawn beside the keyboard, the devices with numbered buttons ([`crate::hotkeys::devices`]:
//! a stick is opened once to read which it has), and the Stream Decks, whose keys Candela's
//! plugin in the Stream Deck app gives something to do while Candela shows nothing on them.
//!
//! `GET /api/keyboards` (see "Keyboards" in docs/develop/api/keyboards.md). What the keys of a keyboard do
//! that keeps that itself is in [`stored`].

pub mod stored;

use crate::config::Config;
use crate::devices::{DeviceSnapshot, Health};
use crate::state::{AppState, lock};
use crate::web::{ApiResult, St, blocking};
use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use candela_core::keys::board_of;
use candela_core::{DeviceKind, OPTION_GROUP_MOUSE};
use candela_lcd::drivers::elgato_stream_deck;
use serde_json::{Value, json};
use std::sync::Arc;

/// The keyboards, those behind a receiver too: `id`, `name`, `connected` (`false` for one
/// that was unplugged, is off or in trouble), `keeps_keys` (Candela can change what its keys
/// do), and as far as their lights and their own keys tell `size`, `iso`, `has_fn` and
/// `extras`.
fn listed(snaps: &[DeviceSnapshot], cfg: &Config) -> Vec<Value> {
    let one = |d: &DeviceSnapshot| {
        let name = cfg.device(&d.info.id).name.unwrap_or_else(|| d.info.name.clone());
        let connected = d.status.health == Health::Connected;
        let mut v = json!({ "id": d.info.id, "name": name, "connected": connected, "keeps_keys": d.keeps_keys });
        if let (Some(v), Ok(Value::Object(board))) = (v.as_object_mut(), serde_json::to_value(board_of(&d.zones, d.hears_keys.as_deref()))) {
            v.extend(board);
        }
        v
    };
    snaps.iter().filter(|d| d.info.kind == DeviceKind::Keyboard || d.hears_keys.is_some()).map(one).collect()
}

/// The mice, those behind a receiver too: `id`, `itself` (the same whichever way it is
/// connected: a mouse has one id on its cable and another through its receiver), `name`,
/// `connected` and `settings` (it has settings of its own, such as its DPI, on its page).
/// Each mouse once: of its ids the connected one, else the first.
fn mice(state: &AppState, snaps: &[DeviceSnapshot], cfg: &Config) -> Vec<Value> {
    let mut rows: Vec<(String, bool, Value)> = Vec::new();
    for d in snaps.iter().filter(|d| d.info.kind == DeviceKind::Mouse) {
        let itself = state.devices.for_now().itself(&d.info.id).unwrap_or_else(|| d.info.id.clone());
        let connected = d.status.health == Health::Connected;
        let row = json!({
            "id": d.info.id,
            "itself": itself,
            "name": cfg.device(&d.info.id).name.unwrap_or_else(|| d.info.name.clone()),
            "connected": connected,
            "settings": d.options.iter().any(|o| o.group.as_deref() == Some(OPTION_GROUP_MOUSE)),
        });
        match rows.iter_mut().find(|(i, ..)| *i == itself) {
            Some(had) if connected && !had.1 => *had = (itself, connected, row),
            Some(_) => {}
            None => rows.push((itself, connected, row)),
        }
    }
    rows.into_iter().map(|(.., row)| row).collect()
}

/// The Stream Decks Candela lists among its screens (`id`, `name`) and shows nothing on:
/// their keys are the Stream Deck app's. Listing one opens nothing.
fn stream_decks(state: &AppState) -> Vec<Value> {
    let decks = state.lcds.snapshot().into_iter().filter(|s| s.info.driver == elgato_stream_deck::DRIVER && !crate::hotkeys::devices::shows_on(s));
    decks.map(|s| json!({ "id": s.id, "name": s.info.name })).collect()
}

/// `{"keys", "keyboards", "mice", "controllers", "stream_decks"}`.
fn view(state: &AppState) -> Value {
    let snaps = state.devices.snapshot();
    let (keyboards, mice) = {
        let cfg = lock(&state.config);
        (listed(&snaps, &cfg), mice(state, &snaps, &cfg))
    };
    json!({
        "keys": crate::hotkeys::keys_by_place(),
        "keyboards": keyboards,
        "mice": mice,
        "controllers": crate::hotkeys::devices::view(state),
        "stream_decks": stream_decks(state),
    })
}

pub fn routes() -> Router<Arc<AppState>> {
    Router::new().route("/api/keyboards", get(get_keyboards)).merge(stored::routes())
}

/// `GET /api/keyboards`: `keys`, the key at each place, `keyboards`, `mice`, `controllers`
/// and `stream_decks`.
async fn get_keyboards(State(s): St) -> ApiResult {
    Ok(Json(blocking(move || view(&s)).await?))
}
