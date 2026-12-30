//! `GET /api/licences/{which}`: the licence texts Settings › About shows:
//! Candela's own (with its notice), and those of everything it contains, from the
//! file that comes with every release package.

use super::{ApiError, ApiResult, blocking};
use axum::Json;
use axum::extract::Path;
use serde_json::json;

const LICENCE: &str = include_str!("../../../../LICENSE");
const NOTICE: &str = include_str!("../../../../NOTICE");
/// Written into every package by `scripts/third-party-licenses.py`.
const OTHERS: &str = "THIRD-PARTY-LICENSES.txt";

/// `candela` or `others`, as `{"text": "…"}`; 404 for the others' in a build that
/// comes without the file (one made from the source).
pub(super) async fn licences(Path(which): Path<String>) -> ApiResult {
    let text = match which.as_str() {
        "candela" => format!("{}\n\n{}", NOTICE.trim_end(), LICENCE.trim_matches('\n')),
        "others" => blocking(|| {
            let file = crate::update::program_dir().map(|d| d.join(OTHERS));
            file.and_then(|f| std::fs::read_to_string(f).ok())
        })
        .await?
        .ok_or_else(|| ApiError::not_found(format!("{OTHERS} isn't beside this build; every release package has it")))?,
        _ => return Err(ApiError::not_found(format!("no licences called {which}"))),
    };
    Ok(Json(json!({ "text": text })))
}
