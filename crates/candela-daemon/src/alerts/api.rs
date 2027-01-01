//! `/api/alerts`: the alert rules with their state now, the countdown and the log.
//! Rules change from this PC only; a countdown can be cancelled from any
//! computer the website works on (cancelling only keeps the PC on).

use super::{
    AlertRule, COUNTDOWN_S, Canceller, Condition, MAX_ALERTS, MAX_FOR_S, MIN_POWER_FOR_S, advised_text, age, cancel,
    check_all, check_list, describe, engine, live_view, next_id, power, words,
};
use crate::language::Lang;
use crate::config::Config;
use crate::state::{AppState, lock};
use crate::web::{ApiError, ApiJson, ApiResult, Peer, St, from_this_pc, parse_checked};
use axum::extract::{Path, State};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde_json::{Value, json};
use std::sync::{Arc, MutexGuard};
use std::time::Instant;

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/alerts", get(list).post(create))
        .route("/api/alerts/cancel", post(cancel_countdown))
        .route("/api/alerts/{id}", put(update).delete(remove))
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

/// Every rule with its state now (`on`, `waiting` for its time, `ok`, `off`,
/// `invalid` in a file edited by hand, or `unwatched`: a critical temperature with
/// none of the temperatures it judges), what's on, the countdown and the log. `name`
/// is the one saved, `title` the one to show: an alert Candela offers has its name in
/// the language on the screen until it is given another. A critical temperature's
/// rule lists the parts it has a temperature of (`watched`: `cpu`, `gpu`, `coolant`).
fn view(state: &AppState) -> Value {
    let (rules, demo, lang) = {
        let cfg = lock(&state.config);
        (cfg.alerts.clone(), state.overrides.demo(&cfg), Lang::of_screen(&cfg))
    };
    let now = Instant::now();
    let (active, pending) = {
        let e = lock(&state.alerts.engine);
        (e.active(&rules), e.pending())
    };
    let values: Vec<Option<f64>> = {
        let bus = lock(&state.signals);
        rules
            .iter()
            .map(|r| {
                (!r.signal.is_empty())
                    .then(|| bus.get_fresh(&r.signal, super::MAX_AGE))
                    .flatten()
                    .map(|v| round1(f64::from(v)))
            })
            .collect()
    };
    let watched = crate::fans::heat_watched(state);
    let list: Vec<Value> = rules
        .iter()
        .zip(values)
        .map(|(r, value)| {
            let on = active.iter().find(|a| a.rule.id == r.id);
            let waiting = pending.get(&r.id);
            let error = r.check().err();
            let critical = r.when == Condition::Critical;
            // (One that needs a fix says so also while it is off.)
            let st = match (r.enabled, &error, on, waiting) {
                (_, Some(_), ..) => "invalid",
                (false, ..) => "off",
                (_, _, Some(_), _) => "on",
                (_, _, None, Some(_)) => "waiting",
                _ if critical && watched.is_empty() => "unwatched",
                _ => "ok",
            };
            let mut v = serde_json::to_value(r).unwrap_or_default();
            v["title"] = json!(words::name(lang, r));
            v["state"] = json!(st);
            v["since_s"] = json!(on.map(|a| age(now, a.since)).or(waiting.map(|p| age(now, *p))));
            v["text"] = json!(on.and_then(|a| a.seen.as_ref()).map(|s| advised_text(state, lang, r, s)));
            if critical && r.enabled {
                v["watched"] = json!(watched);
            }
            v["error"] = json!(error);
            if !r.signal.is_empty() {
                // The page's own words around it are English.
                let (label, unit) = describe(state, Lang::En, &r.signal);
                v["value"] = json!(value);
                v["value_text"] = json!(super::offered::value_text(state, lang, r, value));
                v["signal_name"] = json!(label);
                v["unit"] = json!(unit);
            }
            v
        })
        .collect();
    let log: Vec<Value> = lock(&state.alerts.log)
        .iter()
        .rev()
        .map(|e| json!(e))
        .collect();
    json!({
        "alerts": list,
        "live": live_view(state),
        "log": log,
        "limits": {
            "alerts": MAX_ALERTS,
            "for_s": [0.0, MAX_FOR_S],
            "power_for_s": MIN_POWER_FOR_S,
            "countdown_s": [COUNTDOWN_S.0, COUNTDOWN_S.1],
        },
        "power_grace_s": engine::POWER_GRACE.as_secs(),
        "lost_grace_s": engine::LOST_GRACE.as_secs(),
        "uptime_s": state.started.elapsed().as_secs(),
        // The demo mode never turns the PC off; it only logs.
        "demo": demo,
        // Linux: whether this account may shut down and suspend without a password
        // (logind's answers); null elsewhere, in the demo mode and until known.
        "power_allowed": if demo { None } else { power::allowed() },
    })
}

/// `GET /api/alerts`.
async fn list(State(s): St) -> Json<Value> {
    Json(view(&s))
}

/// Saves `rules` if they pass the checks; the alerts thread follows within a
/// second. Only `changed`, the rule added or changed, must pass its own check and
/// name a profile there is: another rule that needs a fix never blocks it, and a
/// removal (`None`) is never refused. `cfg`: the settings `rules` were made from, still
/// locked, so two changes at the same moment both stay.
fn save(state: &AppState, mut cfg: MutexGuard<'_, Config>, rules: Vec<AlertRule>, changed: Option<&AlertRule>) -> Result<(), ApiError> {
    if let Some(r) = changed {
        check_list(&rules).map_err(ApiError::bad)?;
        check_all(std::slice::from_ref(r), |p| cfg.profiles.contains_key(p)).map_err(ApiError::bad)?;
    }
    cfg.alerts = rules;
    drop(cfg);
    state.save_config();
    Ok(())
}

/// Whether `rule`, about to be saved, can be heard. `AlertRule::check` leaves that
/// out: a rule a file names an odd sound for still does its work, with another one.
fn check_sound(state: &AppState, rule: &AlertRule) -> Result<(), ApiError> {
    if !state.sounds.exists(&rule.sound) {
        return Err(ApiError::bad(format!("{}: there is no sound {:?}", rule.name, rule.sound)));
    }
    if !(1..=100).contains(&rule.sound_volume) {
        return Err(ApiError::bad(format!("{}: the sound's volume must be 1 to 100", rule.name)));
    }
    Ok(())
}

/// The highest limit an alert on a temperature takes, °C: no part of a PC runs
/// hotter, so more is a typing slip ("62,5" read as 625) and the alert would never come.
const MAX_TEMPERATURE: f64 = 150.0;

/// Whether `rule`'s limit, about to be saved, can be reached: at most
/// [`MAX_TEMPERATURE`] on a temperature. Saved files keep loading as they are. Call
/// it before the settings are locked: the unit of a calculated reading is read from them.
fn check_temperature(state: &AppState, rule: &AlertRule) -> Result<(), ApiError> {
    if !matches!(rule.when, Condition::Above | Condition::Below) || rule.limit <= MAX_TEMPERATURE {
        return Ok(());
    }
    let (_, unit) = describe(state, Lang::En, &rule.signal);
    if unit == "°C" {
        return Err(ApiError::bad(format!("{}: a temperature limit can be at most {MAX_TEMPERATURE} °C", rule.name.trim())));
    }
    Ok(())
}

/// A rule sent for `above` or `below` without its limit would be saved with 0, and a
/// shutdown on it would count down at once. Saved files keep loading as they are.
fn needs_limit(body: &Value) -> Result<(), ApiError> {
    let when = body.get("when").and_then(Value::as_str);
    let limit = body.get("limit").filter(|v| !v.is_null());
    if matches!(when, Some("above" | "below")) && limit.is_none() {
        return Err(ApiError::bad("above and below need a limit"));
    }
    Ok(())
}

/// `POST /api/alerts`: adds a rule; its id is the next `a<n>`.
async fn create(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<Value>) -> ApiResult {
    from_this_pc(peer)?;
    needs_limit(&body)?;
    let mut rule: AlertRule = parse_checked(body)?;
    check_temperature(&s, &rule)?;
    let cfg = lock(&s.config);
    let mut rules = cfg.alerts.clone();
    if rules.len() >= MAX_ALERTS {
        return Err(ApiError::bad(format!("at most {MAX_ALERTS} alerts")));
    }
    rule.id = next_id(&rules);
    rule.name = rule.name.trim().to_string();
    check_sound(&s, &rule)?;
    rules.push(rule.clone());
    save(&s, cfg, rules, Some(&rule))?;
    tracing::info!("alert {:?} added ({:?}, {:?})", rule.name, rule.when, rule.power);
    Ok(Json(json!({ "ok": true, "alert": rule })))
}

/// `PUT /api/alerts/{id}`: changes a rule. An alert on starts over (it waits its
/// time again).
async fn update(
    State(s): St,
    peer: Option<Peer>,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult {
    from_this_pc(peer)?;
    needs_limit(&body)?;
    let mut changed: AlertRule = parse_checked(body)?;
    if changed.enabled {
        check_temperature(&s, &changed)?;
    }
    let cfg = lock(&s.config);
    let mut rules = cfg.alerts.clone();
    let slot = rules
        .iter_mut()
        .find(|r| r.id == id)
        .ok_or_else(|| ApiError::not_found(format!("no alert {id}")))?;
    changed.id = id;
    changed.name = changed.name.trim().to_string();
    // The sound it had stays, also when that is gone.
    if (&changed.sound, changed.sound_volume) != (&slot.sound, slot.sound_volume) {
        check_sound(&s, &changed)?;
    }
    // Switching off a rule that needs a fix is no change of it to check.
    let only_off = !changed.enabled && AlertRule { enabled: false, ..slot.clone() } == changed;
    *slot = changed.clone();
    save(&s, cfg, rules, (!only_off).then_some(&changed))?;
    tracing::info!("alert {:?} changed", changed.name);
    Ok(Json(json!({ "ok": true, "alert": changed })))
}

/// `DELETE /api/alerts/{id}`.
async fn remove(State(s): St, peer: Option<Peer>, Path(id): Path<String>) -> ApiResult {
    from_this_pc(peer)?;
    let cfg = lock(&s.config);
    let mut rules = cfg.alerts.clone();
    let before = rules.len();
    rules.retain(|r| r.id != id);
    if rules.len() == before {
        return Err(ApiError::not_found(format!("no alert {id}")));
    }
    save(&s, cfg, rules, None)?;
    tracing::info!("alert {id:?} removed");
    Ok(Json(json!({ "ok": true })))
}

/// `POST /api/alerts/cancel`: cancels the shutdown or sleep counting down.
/// `cancelled` is false when none was.
async fn cancel_countdown(State(s): St, peer: Option<Peer>) -> ApiResult {
    let this_pc = from_this_pc(peer).is_ok();
    let cancelled = cancel(&s, if this_pc { Canceller::ThisPc } else { Canceller::AnotherComputer });
    Ok(Json(json!({ "ok": true, "cancelled": cancelled, "live": live_view(&s) })))
}
