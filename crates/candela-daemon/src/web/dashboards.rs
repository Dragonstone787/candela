//! `/api/dashboards`: Home's dashboards (see `dashboards.rs` and "Home's dashboards" in
//! `docs/develop/api/home-dashboards.md`). How Home looks is the user's, on whichever computer or phone
//! they look: paired computers may change it too.

use super::{ApiError, ApiJson, ApiResult, St, lock, parse_checked};
use crate::dashboards::{self, Dashboard, Layout};
use crate::state::AppState;
use axum::Json;
use axum::extract::State;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

fn view(s: &AppState) -> Value {
    let saved = lock(&s.config).dashboards.clone();
    json!({
        "version": dashboards::VERSION,
        "dashboards": dashboards::shown(&saved),
        "limits": {
            "dashboards": dashboards::MAX_DASHBOARDS,
            "sections": dashboards::MAX_SECTIONS,
            "cards": dashboards::MAX_CARDS,
            "cards_total": dashboards::MAX_CARDS_TOTAL,
            "name": dashboards::MAX_NAME,
            "w": dashboards::MAX_W,
            "h": dashboards::MAX_H,
            "readings": dashboards::MAX_READINGS,
            "beside": dashboards::MAX_BESIDE,
        },
        "types": dashboards::TYPES,
        "layouts": [Layout::Tiles, Layout::Pc, Layout::Controls],
        "beside": dashboards::BESIDE,
        "columns": dashboards::COLUMNS,
    })
}

/// `GET /api/dashboards`: the dashboards (the automatic Overview first), the
/// limits, the card types, and the layouts with what they show.
pub(super) async fn get(State(s): St) -> Json<Value> {
    Json(view(&s))
}

#[derive(Deserialize, Serialize)]
pub(super) struct Body {
    #[serde(default)]
    version: Option<u32>,
    dashboards: Vec<Dashboard>,
}

/// `PUT /api/dashboards` with `{"version": 1, "dashboards": [...]}`: replaces
/// them all, checked; answers like `GET`. Open pages hear of it (`dashboards`).
pub(super) async fn put(State(s): St, ApiJson(body): ApiJson<Value>) -> ApiResult {
    let mut body: Body = parse_checked(body)?;
    if let Some(v) = body.version
        && v != dashboards::VERSION
    {
        return Err(ApiError::bad(format!(
            "dashboards of format {v} can't be read: this service reads format {}",
            dashboards::VERSION
        )));
    }
    dashboards::keep_layouts(&mut body.dashboards, &lock(&s.config).dashboards);
    let list = dashboards::check(&body.dashboards).map_err(ApiError::bad)?;
    let keep = dashboards::to_keep(list);
    let changed = {
        let mut cfg = lock(&s.config);
        let changed = cfg.dashboards != keep;
        cfg.dashboards = keep;
        changed
    };
    if changed {
        s.save_config();
        s.broadcast_json(&json!({ "type": "dashboards" }));
    }
    Ok(Json(view(&s)))
}
