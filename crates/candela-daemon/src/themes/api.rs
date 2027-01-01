//! The themes' HTTP API (docs/develop/api/themes.md, "Themes and appearance"). Reads are open to
//! every paired screen; changes, imports and Open VSX only from the PC Candela runs
//! on, like the other settings.
//!
//! - `GET /api/themes`: every theme (colours and palette, custom CSS only as a
//!   flag, and for a light and a dark theme that go together their `family` and
//!   `pair`), the user's files that can't be used, and a counter of changes.
//! - `GET /api/themes/{id}`, `PUT` (a theme of the user's, new or replaced),
//!   `DELETE`; `GET /api/themes/{id}/css`, the custom CSS as text.
//! - `POST /api/themes/import` (a `.json` or `.vsix`, 20 MB at most), then
//!   `POST /api/themes/import/{token}` with the themes picked.
//! - `GET /api/themes/openvsx/search?q=`, `POST /api/themes/openvsx/install`.
//! - `GET` and `PUT /api/appearance`, `POST /api/appearance/reset`.
//! - `GET /api/system/appearance`: this PC's light or dark mode and accent.
//!
//! Changes go to live clients as `{"type": "themes", "gen"}` and
//! `{"type": "appearance", "appearance"}`.

use super::colour::Swatch;
use super::import::{self, Imported};
use super::store::{Entry, Origin, Store, StoreError};
use super::{Colors, Kind, Source, Theme, accent, openvsx, system};
use crate::state::{AppState, lock};
use crate::web::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc};
use axum::extract::{DefaultBodyLimit, Path, Query};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/themes", get(list))
        .route(
            "/api/themes/import",
            post(import_file).layer(DefaultBodyLimit::max(import::MAX_IMPORT)),
        )
        .route("/api/themes/import/{token}", post(import_pick))
        .route("/api/themes/openvsx/search", get(openvsx_search))
        .route("/api/themes/openvsx/install", post(openvsx_install))
        .route("/api/themes/{id}", get(get_one).put(put_one).delete(delete_one))
        .route("/api/themes/{id}/css", get(css))
        .route("/api/appearance", get(get_appearance).put(put_appearance))
        .route("/api/appearance/reset", post(reset))
        .route("/api/system/appearance", get(system_appearance))
}

/// A theme as the page gets it. Serialized straight from the theme, so its colours
/// keep their order.
#[derive(Serialize)]
struct View<'a> {
    #[serde(skip_serializing_if = "str::is_empty")]
    id: &'a str,
    origin: Origin,
    name: &'a str,
    #[serde(rename = "type")]
    kind: Kind,
    /// The name the theme and its pair share ([`paired`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    family: Option<String>,
    /// The id of the theme of the other mode that goes with it ([`paired`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pair: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    licence: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    copyright: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<&'a Source>,
    /// Whether it has custom CSS (`GET /api/themes/{id}/css`).
    css: bool,
    colors: &'a Colors,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    palette: &'a [Swatch],
}

fn view<'a>(id: &'a str, origin: Origin, t: &'a Theme) -> View<'a> {
    View {
        id,
        origin,
        name: &t.name,
        kind: t.kind,
        family: None,
        pair: None,
        licence: t.licence.as_deref(),
        copyright: t.copyright.as_deref(),
        source: t.source.as_ref(),
        css: t.candela.as_ref().is_some_and(|c| c.css.is_some()),
        colors: &t.colors,
        palette: &t.palette,
    }
}

/// A theme as the page gets it, with its pair when `other`, the theme it names as
/// its pair, names it back.
fn entry_view<'a>(e: &'a Entry, other: Option<&'a Entry>) -> View<'a> {
    let mut v = view(&e.id, e.origin, &e.theme);
    if let Some((family, pair)) = paired(e, other) {
        v.family = Some(family);
        v.pair = Some(pair);
    }
    v
}

/// The pair `e` belongs to: the name both share and the other theme's id. A pair
/// is two themes that name each other, one light and one dark (a theme naming one
/// that doesn't name it back has none). The family is the one the light theme
/// gives, else the dark theme's, else the light theme's name without the words
/// "light" and "dark" ("Candela Light" gives "Candela").
fn paired<'a>(e: &Entry, other: Option<&'a Entry>) -> Option<(String, &'a str)> {
    let o = other?;
    let mutual = e.id != o.id && e.theme.pair.as_deref() == Some(o.id.as_str()) && o.theme.pair.as_deref() == Some(e.id.as_str());
    if !mutual || e.theme.kind.is_dark() == o.theme.kind.is_dark() {
        return None;
    }
    let (light, dark) = if e.theme.kind.is_dark() { (&o.theme, &e.theme) } else { (&e.theme, &o.theme) };
    let family = light.family.clone().or_else(|| dark.family.clone()).unwrap_or_else(|| {
        let shared = import::without_mode(&light.name);
        if shared.is_empty() { light.name.clone() } else { shared }
    });
    Some((family, o.id.as_str()))
}

/// Theme `id` and the theme it names as its pair.
fn with_pair(store: &Store, id: &str) -> Option<(Entry, Option<Entry>)> {
    let e = store.get(id)?;
    let other = e.theme.pair.as_deref().filter(|p| *p != id).and_then(|p| store.get(p));
    Some((e, other))
}

fn store_error(e: StoreError) -> ApiError {
    match e {
        StoreError::Bad(s) => ApiError::bad(s),
        StoreError::Reserved(s) => ApiError::forbidden(s),
        StoreError::NotFound(s) => ApiError::not_found(s),
        StoreError::Full(s) => ApiError::busy(s),
        StoreError::Io(s) => ApiError::internal(s),
    }
}

/// Tells the open pages; the accent may be of a theme that changed.
pub(crate) fn themes_changed(s: &AppState) {
    s.broadcast_json(&json!({ "type": "themes", "gen": s.themes.generation() }));
    accent::again(s);
}

#[derive(Serialize)]
struct Problem<'a> {
    file: &'a str,
    why: &'a str,
}

async fn list(axum::extract::State(s): St) -> Result<Response, ApiError> {
    let st = Arc::clone(&s);
    let listing = blocking(move || st.themes.list()).await?;
    #[derive(Serialize)]
    struct Out<'a> {
        themes: Vec<View<'a>>,
        problems: Vec<Problem<'a>>,
        #[serde(rename = "gen")]
        generation: u64,
    }
    let by_id: HashMap<&str, &Entry> = listing.themes.iter().map(|e| (e.id.as_str(), e)).collect();
    let pair_of = |e: &Entry| e.theme.pair.as_deref().and_then(|p| by_id.get(p).copied());
    let out = Out {
        themes: listing
            .themes
            .iter()
            .map(|e| entry_view(e, pair_of(e)))
            .collect(),
        problems: listing.problems.iter().map(|(file, why)| Problem { file, why }).collect(),
        generation: s.themes.generation(),
    };
    Ok(Json(out).into_response())
}

async fn get_one(axum::extract::State(s): St, Path(id): Path<String>) -> Result<Response, ApiError> {
    let st = Arc::clone(&s);
    let (e, other) = blocking(move || with_pair(&st.themes, &id)).await?.ok_or_else(|| ApiError::not_found("there is no such theme"))?;
    Ok(Json(entry_view(&e, other.as_ref())).into_response())
}

/// `GET /api/themes/{id}/css`: a Candela-format theme's custom CSS, as text. The
/// page checks it again before it applies it (section 6.11).
async fn css(axum::extract::State(s): St, Path(id): Path<String>) -> Result<Response, ApiError> {
    let st = Arc::clone(&s);
    let e = blocking(move || st.themes.get(&id)).await?.ok_or_else(|| ApiError::not_found("there is no such theme"))?;
    let css = e.theme.candela.and_then(|c| c.css).ok_or_else(|| ApiError::not_found("the theme has no custom CSS"))?;
    Ok(([(header::CONTENT_TYPE, "text/css; charset=utf-8"), (header::CACHE_CONTROL, "no-store")], css).into_response())
}

/// `PUT /api/themes/{id}`: a theme of the user's, new or replaced. From this PC.
async fn put_one(
    axum::extract::State(s): St,
    peer: Option<Peer>,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> Result<Response, ApiError> {
    // Where it comes from first: another computer learns nothing about the body.
    from_this_pc(peer)?;
    let theme: Theme = serde_json::from_value(body).map_err(|e| ApiError::bad(format!("not a theme: {e}")))?;
    let st = Arc::clone(&s);
    let key = id.clone();
    let created = blocking(move || st.themes.put(&key, theme)).await?.map_err(store_error)?;
    let st = Arc::clone(&s);
    let saved = blocking(move || {
        themes_changed(&st);
        with_pair(&st.themes, &id)
    });
    let (e, other) = saved.await?.ok_or_else(|| ApiError::internal("the theme was saved but can't be read"))?;
    let status = if created { axum::http::StatusCode::CREATED } else { axum::http::StatusCode::OK };
    Ok((status, Json(entry_view(&e, other.as_ref()))).into_response())
}

/// `DELETE /api/themes/{id}`. A theme in use gives way to Candela Light or Dark.
async fn delete_one(axum::extract::State(s): St, peer: Option<Peer>, Path(id): Path<String>) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    let key = id.clone();
    blocking(move || st.themes.delete(&key)).await?.map_err(store_error)?;
    let key = id.clone();
    blocking(move || {
        theme_gone(&s, &key);
        themes_changed(&s);
    })
    .await?;
    Ok(Json(json!({ "deleted": id })))
}

/// Theme `id` is gone (deleted): where it was in use,
/// Candela Light or Dark takes its place, and its changed parts are forgotten.
pub(crate) fn theme_gone(s: &AppState, id: &str) {
    let changed = {
        let mut cfg = lock(&s.config);
        let a = &mut cfg.appearance;
        let before = a.clone();
        if a.light == id {
            a.light = super::appearance::DEFAULT_LIGHT.into();
        }
        if a.dark == id {
            a.dark = super::appearance::DEFAULT_DARK.into();
        }
        a.parts.remove(id);
        a.exact.remove(id);
        *a != before
    };
    if changed {
        s.save_config();
        appearance_changed(s);
    }
}

/// A found theme as the page shows it before the user picks.
#[derive(Serialize)]
struct FoundView<'a> {
    index: usize,
    #[serde(flatten)]
    theme: View<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pair: Option<usize>,
}

fn staged_answer(token: &str, found: &Imported) -> Response {
    #[derive(Serialize)]
    struct Out<'a> {
        import: &'a str,
        themes: Vec<FoundView<'a>>,
        skipped: Vec<Problem<'a>>,
        notes: &'a [String],
    }
    let out = Out {
        import: token,
        themes: found
            .themes
            .iter()
            .enumerate()
            .map(|(index, f)| {
                // The pair by its place here (the themes have no ids yet), and the
                // family the import gave both halves.
                let mut theme = view("", Origin::User, &f.theme);
                theme.family = f.pair.and(f.theme.family.clone());
                FoundView { index, theme, pair: f.pair }
            })
            .collect(),
        skipped: found.skipped.iter().map(|(file, why)| Problem { file, why }).collect(),
        notes: &found.notes,
    };
    Json(out).into_response()
}

#[derive(Deserialize)]
struct ImportQuery {
    #[serde(default)]
    name: String,
}

/// `POST /api/themes/import?name=<file name>`: the file as the body. Nothing is
/// kept until the user picks (`POST /api/themes/import/{token}`).
async fn import_file(
    axum::extract::State(s): St,
    peer: Option<Peer>,
    Query(q): Query<ImportQuery>,
    body: axum::body::Bytes,
) -> Result<Response, ApiError> {
    from_this_pc(peer)?;
    if body.is_empty() {
        return Err(ApiError::bad("the file is empty"));
    }
    let _one = OneAtATime::take(&IMPORTING).ok_or_else(|| ApiError::busy("another theme is being read: try again in a moment"))?;
    let bytes = body.to_vec();
    let found = blocking(move || import::from_file(bytes, &q.name)).await?.map_err(ApiError::bad)?;
    let token = s.themes.stage(found.clone()).map_err(ApiError::internal)?;
    Ok(staged_answer(&token, &found))
}

/// One import or install at a time: each can take a few seconds and some memory.
static IMPORTING: AtomicBool = AtomicBool::new(false);
/// One Open VSX search at a time.
static SEARCHING: AtomicBool = AtomicBool::new(false);

/// Holds a flag while a request runs (a guard that can wait across `.await`).
struct OneAtATime(&'static AtomicBool);

impl OneAtATime {
    fn take(flag: &'static AtomicBool) -> Option<Self> {
        flag.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).ok().map(|_| Self(flag))
    }
}

impl Drop for OneAtATime {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pick {
    pick: Vec<usize>,
}

/// `POST /api/themes/import/{token}` `{"pick": [0, 2]}`: saves the themes picked.
async fn import_pick(
    axum::extract::State(s): St,
    peer: Option<Peer>,
    Path(token): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult {
    from_this_pc(peer)?;
    let p: Pick = serde_json::from_value(body).map_err(|e| ApiError::bad(e.to_string()))?;
    if p.pick.len() > import::MAX_THEMES {
        return Err(ApiError::bad("pick fewer themes"));
    }
    let st = Arc::clone(&s);
    let before = s.themes.generation();
    let saved = blocking(move || {
        let saved = st.themes.commit(&token, &p.pick);
        // Some may be saved before one fails.
        if st.themes.generation() != before {
            themes_changed(&st);
        }
        saved
    });
    Ok(Json(json!({ "ids": saved.await?.map_err(store_error)? })))
}

/// `GET /api/themes/openvsx/search?q=`: open-licensed themes on Open VSX. From
/// this PC; sends the words to open-vsx.org.
async fn openvsx_search(peer: Option<Peer>, Query(q): Query<HashMap<String, String>>) -> ApiResult {
    from_this_pc(peer)?;
    let query = q.get("q").cloned().unwrap_or_default();
    let _one = OneAtATime::take(&SEARCHING).ok_or_else(|| ApiError::busy("a search is still running"))?;
    let found = blocking(move || openvsx::search(&query)).await?.map_err(ApiError::upstream)?;
    Ok(Json(json!({ "extensions": found.extensions, "closed": found.closed })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Install {
    namespace: String,
    name: String,
    version: String,
}

/// `POST /api/themes/openvsx/install` `{"namespace", "name", "version"}`: downloads
/// and checks the extension, then answers like an import.
async fn openvsx_install(axum::extract::State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<Value>) -> Result<Response, ApiError> {
    from_this_pc(peer)?;
    let i: Install = serde_json::from_value(body).map_err(|e| ApiError::bad(e.to_string()))?;
    let _one = OneAtATime::take(&IMPORTING).ok_or_else(|| ApiError::busy("another theme is being read: try again in a moment"))?;
    let found = blocking(move || openvsx::install(&i.namespace, &i.name, &i.version)).await?.map_err(ApiError::upstream)?;
    let token = s.themes.stage(found.clone()).map_err(ApiError::internal)?;
    Ok(staged_answer(&token, &found))
}

/// The settings as the page gets them: the themes in use (a theme that is gone
/// reads as Candela Light or Dark), this PC's appearance, the main colour of the
/// running lighting (`lighting`, `#rrggbb` or null when it has none) and the accent as
/// the LEDs show it (`led_accent`).
pub(super) fn appearance_view(s: &AppState) -> Value {
    view_and_accent(s).0
}

fn view_and_accent(s: &AppState) -> (Value, accent::Told) {
    let mut a = lock(&s.config).appearance.clone().sanitised();
    let there: HashSet<String> = s.themes.list().themes.into_iter().map(|e| e.id).collect();
    if !there.contains(&a.light) {
        a.light = super::appearance::DEFAULT_LIGHT.into();
    }
    if !there.contains(&a.dark) {
        a.dark = super::appearance::DEFAULT_DARK.into();
    }
    let (from, leds) = accent::now(s, true);
    let mut v = serde_json::to_value(&a).unwrap_or_default();
    if let Some(o) = v.as_object_mut() {
        o.entry("exact").or_insert_with(|| json!([]));
        o.entry("parts").or_insert_with(|| json!({}));
        o.insert("system".into(), serde_json::to_value(from.system).unwrap_or_default());
        o.insert("lighting".into(), from.lighting.map(|c| c.to_hex()).into());
        o.insert("led_accent".into(), leds.to_hex().into());
    }
    (v, (from.lighting, leds))
}

/// [`appearance_changed`], for a change made outside the appearance routes (a
/// setup restored).
pub(crate) fn appearance_changed_now(s: &AppState) {
    appearance_changed(s);
}

/// Sends the open pages the settings, and returns them.
pub(super) fn appearance_changed(s: &AppState) -> Value {
    // Held until they are sent, so an older accent never comes after a newer.
    let mut told = lock(&s.themes.accent.told);
    let (v, accent) = view_and_accent(s);
    s.broadcast_json(&json!({ "type": "appearance", "appearance": v }));
    *told = Some(accent);
    v
}

async fn get_appearance(axum::extract::State(s): St) -> ApiResult {
    let st = Arc::clone(&s);
    Ok(Json(blocking(move || appearance_view(&st)).await?))
}

/// `PUT /api/appearance`: any of the settings. From this PC.
async fn put_appearance(axum::extract::State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<Value>) -> ApiResult {
    from_this_pc(peer)?;
    let Value::Object(body) = body else {
        return Err(ApiError::bad("the settings are sent as an object"));
    };
    let st = Arc::clone(&s);
    let ids: Vec<String> = body
        .iter()
        .filter(|(k, _)| *k == "light" || *k == "dark")
        .filter_map(|(_, v)| v.as_str().map(str::to_string))
        .collect();
    // Which of the named themes are there (reading the folder off the runtime).
    let there: Vec<String> = blocking(move || ids.into_iter().filter(|id| st.themes.get(id).is_some()).collect()).await?;
    let changed = {
        let mut cfg = lock(&s.config);
        let current = cfg.appearance.clone().sanitised();
        let next = current.patched(&body, |id| there.iter().any(|t| t == id)).map_err(ApiError::bad)?;
        std::mem::replace(&mut cfg.appearance, next.clone()) != next
    };
    if changed {
        s.save_config();
    }
    Ok(Json(blocking(move || if changed { appearance_changed(&s) } else { appearance_view(&s) }).await?))
}

/// Resets the appearance ([`after_reset`](super::appearance::Appearance::after_reset)).
/// `POST /api/appearance/reset`, the tray menu's Reset theme and `candela theme
/// reset` while the service runs all come here.
pub fn reset_appearance(s: &AppState) -> Value {
    let changed = {
        let mut cfg = lock(&s.config);
        let next = cfg.appearance.after_reset();
        std::mem::replace(&mut cfg.appearance, next.clone()) != next
    };
    if changed {
        s.save_config();
    }
    appearance_changed(s)
}

/// `POST /api/appearance/reset`. From this PC.
async fn reset(axum::extract::State(s): St, peer: Option<Peer>) -> ApiResult {
    from_this_pc(peer)?;
    blocking(move || reset_appearance(&s)).await.map(Json)
}

async fn system_appearance() -> ApiResult {
    Ok(Json(serde_json::to_value(blocking(system::read).await?).unwrap_or_default()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The files the website's browser tests open (`web/test/fixtures/theme-import/`)
    /// read as the pretend service in those tests answers: `expected.json` holds
    /// this service's answer for each, without the import's token.
    /// `UPDATE_GOLDEN=1` writes it again.
    #[tokio::test]
    async fn the_website_tests_files_read_as_their_pretend_service_answers() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/test/fixtures/theme-import");
        let mut answers = serde_json::Map::new();
        for file in ["ember.json", "twins.vsix"] {
            let found = import::from_file(std::fs::read(dir.join(file)).unwrap(), file).unwrap();
            let body = axum::body::to_bytes(staged_answer("", &found).into_body(), usize::MAX).await.unwrap();
            let mut answer: Value = serde_json::from_slice(&body).unwrap();
            answer.as_object_mut().unwrap().remove("import");
            answers.insert(file.into(), answer);
        }
        let text = serde_json::to_string_pretty(&Value::Object(answers)).unwrap() + "\n";
        let path = dir.join("expected.json");
        if std::env::var_os("UPDATE_GOLDEN").is_some() {
            std::fs::write(&path, &text).unwrap();
        }
        assert_eq!(std::fs::read_to_string(&path).unwrap_or_default(), text, "UPDATE_GOLDEN=1 writes it again");
    }
}
