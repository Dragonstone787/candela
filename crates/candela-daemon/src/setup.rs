//! The whole setup as one file: export, import and backups (Settings › General ›
//! Backup). The design is `docs/design/setup-export.md`; the routes are in
//! `docs/develop/api/settings.md`, "Whole setup".
//!
//! - `GET /api/setup/export[?secrets=true]`: the setup as a file to download; what
//!   it left out in the header `X-Candela-Left-Out`.
//! - `POST /api/setup/import/read` with a file: what it holds, part by part.
//! - `POST /api/setup/import?parts=a,b[&untested=true]` with the same file: applies
//!   those parts, after a backup of the current setup (`untested`: see `foreign.rs`).
//! - `GET /api/setup/backups`, `POST /api/setup/backups` (back up now),
//!   `GET`/`DELETE /api/setup/backups/{name}`, `GET /api/setup/backups/{name}/read`
//!   and `POST /api/setup/backups/{name}/restore` with `{"parts": [...]}`.
//!
//! Every route is for the PC Candela runs on: the file holds the whole setup, and
//! applying one changes fans, graphics cards and files beside the configuration.

pub mod apply;
pub mod backups;
pub mod file;
pub mod foreign;
pub mod parts;
pub mod unkept;
#[cfg(test)]
mod tests;

use crate::state::AppState;
use crate::web::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc};
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use parts::Part;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

/// One import or restore at a time.
static APPLYING: Mutex<()> = Mutex::new(());

pub fn routes() -> Router<Arc<AppState>> {
    let body = DefaultBodyLimit::max(file::MAX_FILE + (1 << 20));
    Router::new()
        .route("/api/setup/export", get(export))
        .route("/api/setup/import/read", post(import_read).layer(body))
        .route("/api/setup/import", post(import).layer(body))
        .route("/api/setup/backups", get(list_backups).post(back_up_now))
        .route("/api/setup/backups/{name}", get(download_backup).delete(delete_backup))
        .route("/api/setup/backups/{name}/read", get(read_backup))
        .route("/api/setup/backups/{name}/restore", post(restore_backup))
}

#[derive(Deserialize)]
struct ExportQuery {
    #[serde(default)]
    secrets: bool,
}

/// `attachment; filename="Candela-setup-2026-12-20.candela-setup"`.
fn download(bytes: Vec<u8>, name: &str) -> Response {
    let headers = [
        (header::CONTENT_TYPE, "application/zip".to_string()),
        (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{name}\"")),
        (header::CACHE_CONTROL, "no-store".to_string()),
    ];
    (headers, bytes).into_response()
}

/// `GET /api/setup/export[?secrets=true]`.
async fn export(State(s): St, peer: Option<Peer>, Query(q): Query<ExportQuery>) -> Result<Response, ApiError> {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    let built = blocking(move || {
        file::build(&st, &file::Options { secrets: q.secrets, why: file::Why::Export, update_to: None })
    })
    .await?
    .map_err(ApiError::internal)?;
    let day = built.manifest.made.get(..10).unwrap_or("setup").to_string();
    tracing::info!("setup: exported{}", if q.secrets { ", with secrets" } else { "" });
    let mut answer = download(built.bytes, &format!("Candela-setup-{day}{}", backups::EXTENSION));
    if let Some(list) = left_out_header(&built.manifest.left_out)
        && let Ok(value) = header::HeaderValue::from_str(&list)
    {
        answer.headers_mut().insert(LEFT_OUT, value);
    }
    Ok(answer)
}

/// The header that tells the page what an export left out.
const LEFT_OUT: &str = "x-candela-left-out";
/// The most it names.
const LEFT_OUT_MOST: usize = 20;

/// What the file left out, for the page: `[{"what", "why"}, …]` (at most
/// [`LEFT_OUT_MOST`], then `{"more": n}`) as JSON, percent-encoded; `None` for nothing.
fn left_out_header(left_out: &[file::LeftOut]) -> Option<String> {
    if left_out.is_empty() {
        return None;
    }
    let mut list: Vec<Value> = left_out.iter().take(LEFT_OUT_MOST).map(|l| json!({ "what": l.what, "why": l.why })).collect();
    if left_out.len() > LEFT_OUT_MOST {
        list.push(json!({ "more": left_out.len() - LEFT_OUT_MOST }));
    }
    let text = Value::Array(list).to_string();
    let mut out = String::with_capacity(text.len() * 3);
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    Some(out)
}

/// The read answer: the manifest's facts and each part.
fn read_answer(s: &AppState, imported: &apply::Imported) -> Value {
    let m = &imported.opened.manifest;
    json!({
        "kind": m.kind,
        "format": m.format,
        "candela": m.candela,
        "made": m.made,
        "made_s": m.made_s,
        "pc": m.pc,
        "why": m.why,
        "update_to": m.update_to,
        "secrets": m.secrets,
        "secrets_left_out": m.secrets_left_out,
        "migrated_from": imported.migrated_from,
        "bytes": m.files.iter().map(|f| f.bytes).sum::<u64>(),
        "parts": apply::view(s, imported),
    })
}

fn opened(bytes: Vec<u8>) -> Result<apply::Imported, ApiError> {
    let opened = file::open(bytes).map_err(ApiError::bad)?;
    apply::read(opened).map_err(ApiError::bad)
}

/// `POST /api/setup/import/read` with a setup file.
async fn import_read(State(s): St, peer: Option<Peer>, body: Bytes) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    blocking(move || {
        let imported = opened(body.to_vec())?;
        Ok(Json(read_answer(&st, &imported)))
    })
    .await?
}

#[derive(Deserialize)]
struct ImportQuery {
    #[serde(default)]
    parts: String,
    /// A file from elsewhere may turn untested drivers on (a tick of its own).
    #[serde(default)]
    untested: bool,
}

/// The parts asked for, each once; refused when none is or one isn't a part.
fn parts_of<'a>(ids: impl IntoIterator<Item = &'a str>) -> Result<Vec<Part>, ApiError> {
    let mut out = Vec::new();
    for id in ids.into_iter().map(str::trim).filter(|i| !i.is_empty()) {
        let p = Part::parse(id).ok_or_else(|| ApiError::bad(format!("{id:?} isn't a part of the setup")))?;
        if !out.contains(&p) {
            out.push(p);
        }
    }
    if out.is_empty() {
        return Err(ApiError::bad("choose the parts to apply"));
    }
    Ok(out)
}

/// Applies `parts` of `bytes` (a setup file, or the backup `restoring`), one import at
/// a time.
fn apply_file(s: &Arc<AppState>, bytes: Vec<u8>, parts: &[Part], why: file::Why, restoring: Option<&str>, untested: bool) -> ApiResult {
    let Ok(_one) = APPLYING.try_lock() else {
        return Err(ApiError::busy("another import or restore is under way"));
    };
    let mut imported = opened(bytes)?;
    // A backup in this PC's folder is this PC's own: its pairing code may come back.
    imported.own_backup = why == file::Why::BeforeRestore;
    imported.untested = untested;
    let done = apply::apply(s, &imported, parts, why, restoring).map_err(ApiError::internal)?;
    Ok(Json(json!({ "ok": true, "result": done })))
}

/// Puts back what the newest backup made with Candela `version` holds, in full; for
/// going back to that version (`update.rs`).
/// The name of the backup made just before, if one was.
pub fn restore_made_with(s: &Arc<AppState>, version: &str) -> Result<Option<String>, String> {
    let dir = backups::dir(s);
    let backup = backups::list(&dir)?
        .into_iter()
        .find(|b| b.candela == version)
        .ok_or_else(|| format!("there is no backup made with Candela {version}"))?;
    let mut imported = apply::read(file::open(backups::read(&dir, &backup.name)?)?)?;
    imported.own_backup = true;
    // Today's pairing code stays: one replaced since then no longer counts.
    let code = crate::state::lock(&s.config).pairing_code.clone();
    parts::set(&mut imported.value, "/pairing_code", Some(serde_json::json!(code)));
    let Ok(_one) = APPLYING.try_lock() else {
        return Err("another import or restore is under way".into());
    };
    let done = apply::apply(s, &imported, &Part::ALL, file::Why::BeforeRestore, Some(&backup.name))?;
    for (part, why) in &done.refused {
        tracing::warn!("setup: {part:?} of {:?} was left out: {why}", backup.name);
    }
    tracing::info!("setup: the settings of Candela {version} are back ({:?})", backup.name);
    Ok(done.backup.map(|b| b.name))
}

/// `POST /api/setup/import?parts=profiles,fans` with a setup file.
async fn import(State(s): St, peer: Option<Peer>, Query(q): Query<ImportQuery>, body: Bytes) -> ApiResult {
    from_this_pc(peer)?;
    let parts = parts_of(q.parts.split(','))?;
    let st = Arc::clone(&s);
    blocking(move || apply_file(&st, body.to_vec(), &parts, file::Why::BeforeImport, None, q.untested)).await?
}

/// `GET /api/setup/backups`.
async fn list_backups(State(s): St, peer: Option<Peer>) -> ApiResult {
    from_this_pc(peer)?;
    let dir = backups::dir(&s);
    let list = blocking(move || backups::list(&dir)).await?.map_err(ApiError::internal)?;
    Ok(Json(json!({
        "backups": list,
        "keep": backups::KEEP,
        "max_bytes": backups::MAX_TOTAL,
        "folder": backups::dir(&s).display().to_string(),
    })))
}

/// `POST /api/setup/backups`: backs up now.
async fn back_up_now(State(s): St, peer: Option<Peer>) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    let entry = blocking(move || backups::make(&st, file::Why::ByHand, None)).await?.map_err(ApiError::internal)?;
    Ok(Json(json!({ "ok": true, "backup": entry })))
}

fn backup_bytes(s: &AppState, name: &str) -> Result<Vec<u8>, ApiError> {
    backups::read(&backups::dir(s), name).map_err(|e| {
        if e.starts_with("no backup") { ApiError::not_found(e) } else { ApiError::internal(e) }
    })
}

/// `GET /api/setup/backups/{name}`: the backup to download.
async fn download_backup(State(s): St, peer: Option<Peer>, Path(name): Path<String>) -> Result<Response, ApiError> {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    let n = name.clone();
    let bytes = blocking(move || backup_bytes(&st, &n)).await??;
    Ok(download(bytes, &name))
}

/// `DELETE /api/setup/backups/{name}`.
async fn delete_backup(State(s): St, peer: Option<Peer>, Path(name): Path<String>) -> ApiResult {
    from_this_pc(peer)?;
    let dir = backups::dir(&s);
    blocking(move || backups::delete(&dir, &name)).await?.map_err(ApiError::not_found)?;
    Ok(Json(json!({ "ok": true })))
}

/// `GET /api/setup/backups/{name}/read`: what a backup holds, as an import's read.
async fn read_backup(State(s): St, peer: Option<Peer>, Path(name): Path<String>) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    blocking(move || {
        let mut imported = opened(backup_bytes(&st, &name)?)?;
        // (As restoring it goes.)
        imported.own_backup = true;
        Ok(Json(read_answer(&st, &imported)))
    })
    .await?
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RestoreBody {
    parts: Vec<String>,
}

/// `POST /api/setup/backups/{name}/restore` with `{"parts": [...]}`.
async fn restore_backup(
    State(s): St,
    peer: Option<Peer>,
    Path(name): Path<String>,
    ApiJson(body): ApiJson<RestoreBody>,
) -> ApiResult {
    from_this_pc(peer)?;
    let parts = parts_of(body.parts.iter().map(String::as_str))?;
    let st = Arc::clone(&s);
    blocking(move || {
        let bytes = backup_bytes(&st, &name)?;
        apply_file(&st, bytes, &parts, file::Why::BeforeRestore, Some(&name), false)
    })
    .await?
}
