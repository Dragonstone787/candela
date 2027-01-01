//! The parts a plain LED port can have, and a device's ports
//! (`docs/develop/api/device-setup.md`, "Parts for a plain LED port").

use super::{ApiError, ApiJson, ApiResult, St, blocking, snapshot};
use crate::devices::SetupError;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use candela_core::products::channels::{self, ChannelsSetup, Limits};
use candela_core::products::component::registry;
use candela_core::products::parts::{self, Plug};
use serde::Deserialize;
use serde_json::{Value, json};
use std::hash::{Hash, Hasher};
use std::time::Instant;

/// `GET /api/parts`: every part for a plain port, those that can't work with the
/// reason, and what the universal part takes. The same for every port and device, so
/// a browser keeps it: `ETag`, and 304 for `If-None-Match` while it is unchanged (a
/// component of the user's changes it).
pub(super) async fn parts(headers: HeaderMap) -> Result<Response, ApiError> {
    let body = parts::list_value(&registry()).to_string();
    let mut hash = std::hash::DefaultHasher::new();
    body.hash(&mut hash);
    let etag = format!("\"{:016x}\"", hash.finish());
    let known = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split(',').any(|t| t.trim().trim_start_matches("W/") == etag));
    let kept = [(header::ETAG, etag), (header::CACHE_CONTROL, "private, no-cache".to_string())];
    if known {
        return Ok((StatusCode::NOT_MODIFIED, kept).into_response());
    }
    Ok((kept, [(header::CONTENT_TYPE, "application/json")], body).into_response())
}

/// The plug the ports of a driver's controllers have.
fn plug_of(driver: &str) -> Plug {
    match driver {
        candela_drivers::corsair_lighting_node::DRIVER => Plug::Corsair,
        candela_drivers::nzxt::DRIVER => Plug::Nzxt,
        _ => Plug::Argb,
    }
}

/// `GET /api/devices/{id}/ports`: the plain LED ports of a device with the shared
/// channel setup, what is left on each, what its plug needs, the parts too long for
/// it, and whether its LEDs can be counted. 404 for a device without such ports.
pub(super) async fn list(State(s): St, Path(id): Path<String>) -> ApiResult {
    let snap = snapshot(&s, &id)?;
    let setup = snap
        .setup
        .as_ref()
        .filter(|setup| channels::is_kind(&setup.kind))
        .ok_or_else(|| ApiError::not_found(format!("{} has no plain LED ports", snap.info.name)))?;
    let limits = Limits::from_value(&setup.limits).ok_or_else(|| ApiError::internal("the ports' limits can't be read"))?;
    let set = registry();
    let parsed = ChannelsSetup::parse(&setup.value, &limits, &set).ok();
    let used = parsed.as_ref().map(|c| c.leds(&set)).unwrap_or_default();
    let running = snap.status.state == crate::devices::WorkerState::Running;
    let list: Vec<Value> = limits
        .channels
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let used = used.get(i).copied().unwrap_or(0);
            let (max, cant) = match snap.count.get(i) {
                _ if !running => (0, Some("the device isn't running".to_string())),
                Some(c) => (c.max, c.cant.clone()),
                None => (0, Some("this device can't".to_string())),
            };
            json!({
                "port": i,
                "name": l.name,
                "min_leds": l.min_leds,
                "max_leds": l.max_leds,
                "fixed": l.fixed,
                "used": used,
                "free": l.max_leds.saturating_sub(used),
                "unfit": parts::unfit(&set, l.max_leds, l.fixed),
                "count": { "can": cant.is_none(), "max": max, "reason": cant },
                "rated_ma": l.rated_ma,
                "keep_within": parsed.as_ref().and_then(|c| c.channels.get(i)).is_some_and(|c| c.keep_within),
            })
        })
        .collect();
    let plug = plug_of(&snap.info.driver);
    let counting = snap.status.counting.map(|c| {
        json!({ "port": c.port, "leds": c.leds, "ends_in_s": c.until.saturating_duration_since(Instant::now()).as_secs_f32().ceil() })
    });
    Ok(Json(json!({
        "ports": list,
        "total_leds": limits.total_leds,
        "used_leds": used.iter().sum::<usize>(),
        "plug": plug,
        "adapters": parts::adapters(plug),
        "counting": counting,
    })))
}

#[derive(Deserialize)]
pub(super) struct Count {
    leds: usize,
}

/// `POST /api/devices/{id}/ports/{port}/count` with `{"leds": n}`: lights the first
/// `n` LEDs of the port and nothing else on the device, so the user can count what is
/// plugged in; again with another `n` to change it, 0 to stop. It ends by itself two
/// minutes after the last call, and with any other change to the device. Nothing is
/// saved, on the device neither.
pub(super) async fn count(State(s): St, Path((id, port)): Path<(String, usize)>, ApiJson(req): ApiJson<Count>) -> ApiResult {
    let snap = snapshot(&s, &id)?;
    let known = snap.count.get(port).ok_or_else(|| ApiError::not_found(format!("{} has no port {port}", snap.info.name)))?;
    if req.leds == 0 {
        return stop(s, id).await;
    }
    if let Some(why) = &known.cant {
        return Err(ApiError::bad(format!("this port's LEDs can't be counted: {why}")));
    }
    if req.leds > known.max {
        return Err(ApiError::bad(format!("leds: from 0 to {}", known.max)));
    }
    let (st, leds) = (std::sync::Arc::clone(&s), req.leds);
    blocking(move || st.devices.count_leds(&id, Some((port, leds)))).await?.map_err(refused)?;
    Ok(Json(json!({ "port": port, "leds": leds, "max": known.max, "ends_in_s": 120 })))
}

/// `DELETE /api/devices/{id}/ports/{port}/count`: stops it.
pub(super) async fn stop_count(State(s): St, Path((id, _)): Path<(String, usize)>) -> ApiResult {
    snapshot(&s, &id)?;
    stop(s, id).await
}

async fn stop(s: std::sync::Arc<crate::state::AppState>, id: String) -> ApiResult {
    blocking(move || s.devices.count_leds(&id, None)).await?.map_err(refused)?;
    Ok(Json(json!({ "leds": 0 })))
}

fn refused(e: SetupError) -> ApiError {
    match e {
        SetupError::NotFound(m) => ApiError::not_found(m),
        SetupError::Invalid(m) => ApiError::bad(m),
    }
}
