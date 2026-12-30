//! `/api/makers`: the manufacturers' own packages (makers.rs) on the Modules page. What
//! changes something or downloads is for this PC only. See "Manufacturers" in
//! `docs/develop/api/makers.md`.

use super::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc};
use crate::makers;
use crate::update::Decide;
use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

/// The largest package file, and a little for the request around it.
pub(super) const FILE_LIMIT: usize = candela_maker::package::MAX_SIZE as usize + 4096;

/// `GET /api/makers`.
pub(super) async fn list(State(s): St) -> ApiResult {
    let st = Arc::clone(&s);
    Ok(Json(blocking(move || makers::view(&st)).await?))
}

#[derive(Deserialize)]
pub(super) struct PictureQuery {
    #[serde(default)]
    v: String,
}

/// `GET /api/makers/{id}/files/{name}?v=…`: a picture of a package, as `picture` and `logo`
/// name it. Only pictures, known by their first bytes, and never anything a browser runs.
pub(super) async fn file(
    State(s): St,
    Path((id, name)): Path<(String, String)>,
    Query(q): Query<PictureQuery>,
) -> Result<Response, ApiError> {
    let (kind, data) = makers::picture(&s, &id, &name, &q.v).ok_or_else(|| ApiError::not_found("no such picture"))?;
    let headers = [
        (header::CONTENT_TYPE, kind),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::CONTENT_SECURITY_POLICY, "default-src 'none'; sandbox"),
        // (Another package has another address.)
        (header::CACHE_CONTROL, "private, max-age=31536000, immutable"),
    ];
    Ok((headers, data).into_response())
}

/// `GET /api/makers/texts/{language}`: the packages' texts in that language, by the English
/// ones ([`makers::texts`]).
pub(super) async fn texts(State(s): St, Path(language): Path<String>) -> ApiResult {
    Ok(Json(makers::texts(&s, &language)))
}

#[derive(Deserialize)]
pub(super) struct Repository {
    repository: String,
}

/// `POST /api/makers/look` with `{"repository": "github.com/example/candela"}`: downloads
/// its newest package and says what it is. Nothing is added yet.
pub(super) async fn look(State(s): St, peer: Option<Peer>, ApiJson(b): ApiJson<Repository>) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    Ok(Json(blocking(move || makers::look(&st, &b.repository)).await?.map_err(ApiError::bad)?))
}

/// `POST /api/makers/look_at_file` with a package file as the body: the same for it.
pub(super) async fn look_at_file(State(s): St, peer: Option<Peer>, body: Bytes) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    Ok(Json(blocking(move || makers::look_at_file(&st, body.to_vec())).await?.map_err(ApiError::bad)?))
}

#[derive(Deserialize)]
pub(super) struct Add {
    sha256: String,
}

/// `POST /api/makers` with `{"sha256": …}`: adds the package that was looked at.
pub(super) async fn add(State(s): St, peer: Option<Peer>, ApiJson(b): ApiJson<Add>) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    let (id, all) = blocking(move || makers::add(&st, &b.sha256).map(|id| (id, makers::view(&st))))
        .await?
        .map_err(ApiError::bad)?;
    Ok(Json(json!({ "id": id, "makers": all["makers"], "listed": all["listed"] })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Patch {
    on: bool,
}

/// `PUT /api/makers/{id}` with `{"on": false}`.
pub(super) async fn put(
    State(s): St,
    peer: Option<Peer>,
    Path(id): Path<String>,
    ApiJson(b): ApiJson<Patch>,
) -> ApiResult {
    changed(s, peer, move |st| makers::set_on(st, &id, b.on)).await
}

/// `DELETE /api/makers/{id}`.
pub(super) async fn remove(State(s): St, peer: Option<Peer>, Path(id): Path<String>) -> ApiResult {
    changed(s, peer, move |st| makers::remove(st, &id)).await
}

/// `GET /api/makers/{id}/versions`: the versions in its repository, newest first.
pub(super) async fn versions(State(s): St, peer: Option<Peer>, Path(id): Path<String>) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    let list = blocking(move || makers::versions(&st, &id)).await?;
    let list = list.map_err(|e| ApiError(StatusCode::BAD_GATEWAY, e))?;
    Ok(Json(json!({ "versions": list })))
}

/// `POST /api/makers/{id}/check`: looks for a newer version now.
pub(super) async fn check(State(s): St, peer: Option<Peer>, Path(id): Path<String>) -> ApiResult {
    changed(s, peer, move |st| makers::check(st, &id)).await
}

#[derive(Deserialize)]
pub(super) struct Install {
    version: String,
    #[serde(default)]
    agreed: bool,
}

/// `POST /api/makers/{id}/install` with `{"version": "1.3.0"}`: any version of its
/// repository, older ones too. One that may do more than the installed one isn't
/// installed at first: the answer's `asks` says what, and `"agreed": true` installs it.
pub(super) async fn install(
    State(s): St,
    peer: Option<Peer>,
    Path(id): Path<String>,
    ApiJson(b): ApiJson<Install>,
) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    let done = blocking(move || {
        let asks = makers::install(&st, &id, &b.version, b.agreed)?;
        let mut all = makers::view(&st);
        all["asks"] = json!(asks);
        Ok::<_, String>(all)
    });
    Ok(Json(done.await?.map_err(ApiError::bad)?))
}

#[derive(Deserialize)]
pub(super) struct Choice {
    version: String,
    choice: Decide,
}

/// `POST /api/makers/{id}/choice` with `{"version": "1.4.0", "choice": "later"}`: as for
/// Candela's own updates.
pub(super) async fn choice(
    State(s): St,
    peer: Option<Peer>,
    Path(id): Path<String>,
    ApiJson(b): ApiJson<Choice>,
) -> ApiResult {
    changed(s, peer, move |st| makers::decide(st, &id, &b.version, b.choice)).await
}

/// Changes something, from this PC only, and answers with the page's data.
async fn changed(
    s: Arc<crate::state::AppState>,
    peer: Option<Peer>,
    change: impl FnOnce(&crate::state::AppState) -> Result<(), String> + Send + 'static,
) -> ApiResult {
    from_this_pc(peer)?;
    let all = blocking(move || change(&s).map(|()| makers::view(&s))).await?.map_err(ApiError::bad)?;
    Ok(Json(all))
}
