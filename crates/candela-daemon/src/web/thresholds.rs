//! `/api/thresholds`: events fired when a signal crosses a value, such as
//! `gpu_hot` when `gpu.temp` rises above 80 (see
//! `candela_core::signals::ThresholdRule`). The rules are global, like the game
//! integrations that fire the other events; each profile's reactions decide what an
//! event does. They are checked as values come in, so they cost nothing while
//! their signals are quiet.

use super::{ApiError, ApiJson, ApiResult, St, lock};
use axum::Json;
use axum::extract::State;
use candela_core::signals::{MAX_THRESHOLDS, ThresholdRule};
use serde::Deserialize;
use serde_json::{Value, json};

/// `GET /api/thresholds`: the rules and, for each, its signal's value and whether
/// each side can fire (`armed`) or waits for the value to come back (`tripped`).
pub(super) async fn get(State(s): St) -> Json<Value> {
    let bus = lock(&s.signals);
    Json(json!({ "thresholds": bus.thresholds(), "status": bus.threshold_status() }))
}

#[derive(Deserialize)]
pub(super) struct ThresholdsBody {
    thresholds: Vec<ThresholdRule>,
}

/// `PUT /api/thresholds`: replaces every rule. Rules that didn't change keep their
/// state, so saving doesn't fire them again; new ones start from the current
/// values without firing.
pub(super) async fn put(State(s): St, ApiJson(body): ApiJson<ThresholdsBody>) -> ApiResult {
    let rules = body.thresholds;
    if rules.len() > MAX_THRESHOLDS {
        return Err(ApiError::bad(format!(
            "at most {MAX_THRESHOLDS} thresholds"
        )));
    }
    lock(&s.config).thresholds = rules.clone();
    lock(&s.signals).set_thresholds(rules);
    s.save_config();
    Ok(Json(json!({ "ok": true })))
}
