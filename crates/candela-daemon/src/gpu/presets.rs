//! GPU presets on the GPU page: the user saves a card's values under a name, applies
//! them again later, renames and deletes them, like the User mode of a card maker's
//! tool. "Default" is built in: the card's defaults, as Reset writes them. Presets
//! belong to a card (saved by GPU id, see [`candela_gpu::presets`]), and profiles
//! apply them too (see [`super::profile`]).
//!
//! - `POST /api/gpu/{id}/presets` with `{"name"}` saves the card's values now
//!   (every value Candela can change on it); with `"values"` too, those instead,
//!   checked against the card's limits.
//! - `PUT /api/gpu/{id}/presets/{preset}` with `"name"` renames it; `"values"`
//!   replaces its values, `"current": true` takes the card's values now.
//! - `DELETE /api/gpu/{id}/presets/{preset}`: profiles that apply it stop doing so
//!   (`"unlinked"` names them).
//! - `POST /api/gpu/{id}/presets/{preset}/apply`, with `{"confirm_s"}` for a trial:
//!   a change like `PUT /api/gpu/{id}` with the preset's values, through the same
//!   checks, trial and crash marker. `default` is `POST /api/gpu/{id}/reset`.
//!
//! Every request comes from this PC, like any GPU change.

use super::{answer, change_one, confirm_seconds, context, parse_values, reset_card, with_card};
use crate::config::Config;
use crate::quick::Refused;
use crate::state::{AppState, lock};
use crate::web::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc};
use axum::extract::{Path, State};
use axum::routing::{post, put};
use axum::{Json, Router};
use candela_gpu::presets::{self, DEFAULT_ID, DEFAULT_NAME, GpuPreset, MAX_PRESETS};
use candela_gpu::{GpuReading, Listing, Values};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Every profile's settings, by profile name.
type Settings = BTreeMap<String, crate::profile_settings::ProfileSettings>;

pub(super) fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/gpu/{id}/presets", post(create))
        .route("/api/gpu/{id}/presets/{preset}", put(update).delete(remove))
        .route("/api/gpu/{id}/presets/{preset}/apply", post(apply))
}

/// `GET /api/gpu`'s `"presets"`: each card's presets by GPU id, "Default" first.
/// Each saved one has its `values`, the profiles that apply it (`used_by`), and
/// what no longer fits the card (`problem`, after a driver update for example).
pub(super) fn view(s: &AppState, listing: &Listing) -> Value {
    migrate(s, listing);
    let (saved, settings) = {
        let cfg = lock(&s.config);
        (cfg.gpu.presets.clone(), cfg.profile_settings.clone())
    };
    let mut out = Map::new();
    for g in &listing.gpus {
        let list = saved.get(&g.id).map(Vec::as_slice).unwrap_or_default();
        out.insert(g.id.clone(), card_view(&settings, &g.id, Some(g), list));
    }
    // Presets of cards that aren't there now stay, for when they are back.
    for (id, list) in &saved {
        if !out.contains_key(id) {
            out.insert(id.clone(), card_view(&settings, id, None, list));
        }
    }
    Value::Object(out)
}

fn card_view(settings: &Settings, id: &str, gpu: Option<&GpuReading>, list: &[GpuPreset]) -> Value {
    let default = json!({
        "id": DEFAULT_ID,
        "name": DEFAULT_NAME,
        "builtin": true,
        "used_by": crate::profile_settings::preset_users(settings, id, DEFAULT_ID),
    });
    let own = list.iter().map(|p| {
        json!({
            "id": p.id,
            "name": p.name,
            "values": p.values,
            // Applied and kept as it is: hotkeys and profiles leave one alone that
            // wasn't (`null`: from before Candela noted it).
            "kept": p.kept,
            "used_by": crate::profile_settings::preset_users(settings, id, &p.id),
            "problem": gpu.and_then(|g| presets::check(g, &p.values).err()),
            // The driver and card it was made with, and how the card differs
            // now (profiles don't apply it by themselves then).
            "made_with": p.made,
            "made_differs": gpu.zip(p.made.as_ref()).and_then(|(g, m)| m.differs(g)),
        })
    });
    std::iter::once(default).chain(own).collect()
}

/// Presets of an older configuration hold NVIDIA's "no limit" as the number
/// at the top of the clock limit's span: moved to the explicit no limit once,
/// the first time the cards are read ([`presets::migrate_no_limit`], which
/// says which numbers were no limit). A card that isn't there then keeps its
/// numbers, each a limit at the top it had at that preset's offset, so the
/// same clocks.
pub(super) fn migrate(s: &AppState, listing: &Listing) {
    migrate_no_limit(s, listing);
    migrate_kept(s, listing);
}

/// Presets saved before Candela noted whether their values were kept (0.2.0-beta.2 and
/// older) are looked at once their card is there: one whose values the card has, as the
/// user applied and kept them, was; one that a profile applies stays as it is, as the
/// profile put it on the card before; any other has to be applied by hand once more.
fn migrate_kept(s: &AppState, listing: &Listing) {
    let waiting: Vec<bool> = listing.gpus.iter().map(|g| waits(s, &g.id)).collect();
    let changed = {
        let mut cfg = lock(&s.config);
        let Config { gpu, profile_settings, .. } = &mut *cfg;
        let mut changed = false;
        for (g, waits) in listing.gpus.iter().zip(waiting) {
            let saved = gpu.saved.get(&g.id).cloned().unwrap_or_default();
            for p in gpu.presets.get_mut(&g.id).into_iter().flatten().filter(|p| p.kept.is_none()) {
                let kept = !waits && presets::kept_on(g, &p.values, &saved);
                if kept || crate::profile_settings::preset_users(profile_settings, &g.id, &p.id).is_empty() {
                    p.kept = Some(kept);
                    changed = true;
                }
            }
        }
        changed
    };
    if changed {
        s.save_config();
    }
}

/// A change on card `id` waits to be kept or undone, or its undoing failed: what the
/// card has now isn't kept.
fn waits(s: &AppState, id: &str) -> bool {
    lock(&s.gpu_tuning.trials).contains_key(id) || lock(&s.gpu_tuning.failed).contains_key(id)
}

/// Whether GPU `id` has `values` now, applied and kept by the user.
fn kept_now(s: &AppState, id: &str, values: &Values) -> bool {
    let listing = s.gpu.list(context(s));
    let saved = lock(&s.config).gpu.saved.get(id).cloned().unwrap_or_default();
    !waits(s, id) && listing.gpus.iter().find(|g| g.id == id).is_some_and(|g| presets::kept_on(g, values, &saved))
}

/// Values were applied to GPU `id` for good, or kept: its presets with these values count
/// as applied and kept, on the driver it has now. `applied`: the preset that was applied,
/// with its values then; it counts though the card rounded one, unless it was changed
/// since.
pub(super) fn note_kept(s: &AppState, id: &str, applied: Option<&(String, Values)>) {
    let Some(made) = made_now(s, id) else { return };
    let all = lock(&s.config).gpu.presets.get(id).cloned().unwrap_or_default();
    let is_it = |p: &GpuPreset| applied.is_some_and(|(preset, values)| *preset == p.id && *values == p.values);
    let now: Vec<GpuPreset> = all.into_iter().filter(|p| is_it(p) || kept_now(s, id, &p.values)).collect();
    let changed = {
        let mut cfg = lock(&s.config);
        let mut changed = false;
        for p in cfg.gpu.presets.get_mut(id).into_iter().flatten() {
            // (Only with the values looked at.)
            if now.iter().any(|n| n.id == p.id && n.values == p.values) && (p.kept != Some(true) || p.made.as_ref() != Some(&made)) {
                (p.kept, p.made) = (Some(true), Some(made.clone()));
                changed = true;
            }
        }
        changed
    };
    if changed {
        s.save_config();
        super::profile::changed(s);
    }
}

fn migrate_no_limit(s: &AppState, listing: &Listing) {
    if listing.gpus.is_empty() || lock(&s.config).gpu.no_limit_explicit {
        return;
    }
    {
        let mut cfg = lock(&s.config);
        for g in &listing.gpus {
            for p in cfg.gpu.presets.get_mut(&g.id).into_iter().flatten() {
                if presets::migrate_no_limit(g, &mut p.values) {
                    tracing::info!("GPU {}: preset {:?}: its core clock limit at the top is no limit now, explicitly", g.id, p.name);
                }
            }
        }
        cfg.gpu.no_limit_explicit = true;
    }
    s.save_config();
}

/// The card as read now (at most a second ago).
pub(super) fn reading(s: &AppState, id: &str) -> Result<GpuReading, ApiError> {
    let listing = s.gpu.list(context(s));
    // Older presets move first, so a new one is never taken for an old one.
    migrate(s, &listing);
    listing
        .gpus
        .into_iter()
        .find(|g| g.id == id)
        .ok_or_else(|| ApiError::not_found(format!("no GPU {id}")))
}

/// The driver and card GPU `id` is now (a reading at most a second old), if
/// it is listed.
pub(super) fn made_now(s: &AppState, id: &str) -> Option<candela_gpu::MadeWith> {
    s.gpu.list(context(s)).gpus.iter().find(|g| g.id == id).map(candela_gpu::MadeWith::of)
}

/// The presets of GPU `id` count as made with the driver and card it has now: the
/// user accepted the new driver ([`super::accept_driver`]). Nothing when the card isn't
/// there.
pub(super) fn restamp(s: &AppState, id: &str) {
    let Some(made) = made_now(s, id) else { return };
    if stamp(s, id, None, &made) {
        s.save_config();
        super::profile::changed(s);
    }
}

/// Notes `made` on GPU `id`'s presets (only `preset`, or all with `None`);
/// whether one changed. The caller saves the configuration.
pub(super) fn stamp(s: &AppState, id: &str, preset: Option<&str>, made: &candela_gpu::MadeWith) -> bool {
    let mut cfg = lock(&s.config);
    let mut changed = false;
    for p in cfg.gpu.presets.get_mut(id).into_iter().flatten() {
        if preset.is_none_or(|x| x == p.id) && p.made.as_ref() != Some(made) {
            p.made = Some(made.clone());
            changed = true;
        }
    }
    changed
}

/// The values a request names: `"values"` checked against the card, or the card's
/// values now.
fn values_for(
    s: &AppState,
    id: &str,
    values: Option<Map<String, Value>>,
) -> Result<Values, ApiError> {
    let gpu = reading(s, id)?;
    let values = match values {
        Some(v) => parse_values(v)?,
        None => presets::current_values(&gpu),
    };
    presets::check(&gpu, &values).map_err(ApiError::bad)?;
    Ok(values)
}

/// The answer to a change of the list: the card's presets, and the one changed.
fn list_answer(s: &AppState, id: &str, preset: Option<&str>) -> Value {
    let listing = s.gpu.list(context(s));
    let all = view(s, &listing);
    let list = all.get(id).cloned().unwrap_or_else(|| json!([]));
    let one = preset.and_then(|p| {
        list.as_array()
            .and_then(|l| l.iter().find(|x| x["id"] == p).cloned())
    });
    json!({ "presets": list, "preset": one })
}

fn builtin(preset: &str) -> Result<(), ApiError> {
    if preset == DEFAULT_ID {
        return Err(ApiError::bad(format!(
            "\"{DEFAULT_NAME}\" is the card's own defaults: it can't be changed or deleted"
        )));
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateBody {
    name: String,
    values: Option<Map<String, Value>>,
}

/// `POST /api/gpu/{id}/presets`.
async fn create(
    State(s): St,
    peer: Option<Peer>,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<CreateBody>,
) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    let out = blocking(move || -> Result<Value, ApiError> {
        let values = values_for(&st, &id, body.values)?;
        save_new(&st, &id, &body.name, values)
    })
    .await??;
    Ok(Json(out))
}

/// Saves `values`, already checked against the card, as a new preset of card
/// `id` named `name`; the answer of a change of the list. The import of other
/// programs' profiles ([`super::import`]) saves through here too.
pub(super) fn save_new(st: &AppState, id: &str, name: &str, values: Values) -> Result<Value, ApiError> {
    let made = made_now(st, id);
    // (Saved from the card as the user tuned it: nothing left to try. From the sliders,
    // a request or another program: not until it is applied and kept.)
    let kept = Some(kept_now(st, id, &values));
    let preset = {
        let mut cfg = lock(&st.config);
        let list = cfg.gpu.presets.entry(id.to_string()).or_default();
        if list.len() >= MAX_PRESETS {
            return Err(ApiError::bad(format!(
                "a card keeps at most {MAX_PRESETS} presets: delete one first"
            )));
        }
        let name = presets::check_name(name, list, None).map_err(ApiError::bad)?;
        let preset = presets::new_id(&name, list);
        list.push(GpuPreset {
            id: preset.clone(),
            name: name.clone(),
            values,
            made,
            kept,
        });
        tracing::info!("GPU {id}: saved preset {name:?}");
        preset
    };
    st.save_config();
    Ok(list_answer(st, id, Some(&preset)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateBody {
    name: Option<String>,
    values: Option<Map<String, Value>>,
    #[serde(default)]
    current: bool,
}

/// `PUT /api/gpu/{id}/presets/{preset}`.
async fn update(
    State(s): St,
    peer: Option<Peer>,
    Path((id, preset)): Path<(String, String)>,
    ApiJson(body): ApiJson<UpdateBody>,
) -> ApiResult {
    from_this_pc(peer)?;
    builtin(&preset)?;
    if body.current && body.values.is_some() {
        return Err(ApiError::bad("send \"values\" or \"current\", not both"));
    }
    let st = Arc::clone(&s);
    let out = blocking(move || -> Result<Value, ApiError> {
        let values = if body.current || body.values.is_some() {
            Some(values_for(&st, &id, body.values)?)
        } else {
            None
        };
        // New values: made with the driver on the card now (read before the
        // settings are locked: reading takes them too).
        let made = values.as_ref().and_then(|_| made_now(&st, &id));
        let kept = values.as_ref().map(|v| kept_now(&st, &id, v));
        {
            let mut cfg = lock(&st.config);
            let list = cfg.gpu.presets.entry(id.clone()).or_default();
            let Some(i) = list.iter().position(|p| p.id == preset) else {
                return Err(ApiError::not_found(format!("{id} has no preset {preset}")));
            };
            if let Some(name) = &body.name {
                list[i].name =
                    presets::check_name(name, list, Some(&preset)).map_err(ApiError::bad)?;
            }
            if let Some(values) = values {
                // Other values than those that were kept: those have to be, too.
                if list[i].values != values || kept == Some(true) {
                    list[i].kept = kept;
                }
                list[i].values = values;
                list[i].made = made;
            }
        }
        st.save_config();
        // A profile applying it now gets the new values.
        super::profile::changed(&st);
        Ok(list_answer(&st, &id, Some(&preset)))
    })
    .await??;
    Ok(Json(out))
}

/// `DELETE /api/gpu/{id}/presets/{preset}`.
async fn remove(
    State(s): St,
    peer: Option<Peer>,
    Path((id, preset)): Path<(String, String)>,
) -> ApiResult {
    from_this_pc(peer)?;
    builtin(&preset)?;
    let st = Arc::clone(&s);
    let out = blocking(move || -> Result<Value, ApiError> {
        let (name, unlinked) = {
            let mut cfg = lock(&st.config);
            let list = cfg.gpu.presets.entry(id.clone()).or_default();
            let gone = list
                .iter()
                .position(|p| p.id == preset)
                .map(|i| list.remove(i));
            if list.is_empty() {
                cfg.gpu.presets.remove(&id);
            }
            let Some(gone) = gone else {
                return Err(ApiError::not_found(format!("{id} has no preset {preset}")));
            };
            let unlinked = crate::profile_settings::unlink_preset(&mut cfg, &id, &preset);
            (gone.name, unlinked)
        };
        tracing::info!("GPU {id}: deleted preset {name:?}");
        st.save_config();
        super::profile::changed(&st);
        let mut out = list_answer(&st, &id, None);
        out["unlinked"] = json!(unlinked);
        Ok(out)
    })
    .await??;
    Ok(Json(out))
}

/// `POST /api/gpu/{id}/presets/{preset}/apply`: the preset's values as a change,
/// with the same steps as `PUT /api/gpu/{id}` (a change on trial is saved only
/// once kept); "default" as a reset. The body (`{"confirm_s"}`) is optional.
async fn apply(
    State(s): St,
    peer: Option<Peer>,
    Path((id, preset)): Path<(String, String)>,
    body: axum::body::Bytes,
) -> ApiResult {
    from_this_pc(peer)?;
    let mut body: Map<String, Value> = if body.iter().all(u8::is_ascii_whitespace) {
        Map::new()
    } else {
        serde_json::from_slice(&body).map_err(|e| ApiError::bad(format!("bad body: {e}")))?
    };
    let confirm = confirm_seconds(body.remove("confirm_s"))?;
    if let Some(k) = body.keys().next() {
        return Err(ApiError::bad(format!(
            "unknown field {k:?} (expected confirm_s)"
        )));
    }
    let st = Arc::clone(&s);
    let out = blocking(move || -> Result<Value, ApiError> {
        with_card(&st, &id, || apply_one(&st, &id, &preset, confirm))
    })
    .await??;
    Ok(Json(out))
}

/// [`apply`] under [`with_card`].
fn apply_one(st: &Arc<AppState>, id: &str, preset: &str, confirm: Option<u64>) -> Result<Value, ApiError> {
    let ctx = context(st);
    migrate(st, &st.gpu.list(ctx));
    if preset == DEFAULT_ID {
        // The same as Reset: the defaults replace a change on trial (when
        // every value went back).
        let done = reset_card(st, id, false, ctx)?;
        tracing::info!("GPU {id}: applied preset {DEFAULT_NAME:?}");
        let how = format!("preset {DEFAULT_NAME}: back to the driver's defaults");
        super::record(st, id, "reset", &how, Some(&done), false);
        let mut out = answer(st, ctx, &done);
        out["trial"] = Value::Null;
        out["preset"] = json!(preset);
        return Ok(out);
    }
    let saved = lock(&st.config)
        .gpu
        .presets
        .get(id)
        .and_then(|l| l.iter().find(|p| p.id == preset).cloned())
        .ok_or_else(|| ApiError::not_found(format!("{id} has no preset {preset}")))?;
    // The same steps as `PUT /api/gpu/{id}`: a trial's values from before
    // on disk first, saved only once kept, a stock-back note answered only
    // once kept.
    let mut out = change_one(st, id, &saved.values, confirm, Some(&saved.name))?;
    tracing::info!("GPU {id}: applied preset {:?}", saved.name);
    // Applied for good: a profile or a hotkey may apply it from now on, on this driver.
    // On trial it is once it is kept ([`super::keep_one`]).
    if out["ok"] == json!(true) {
        let it = (saved.id, saved.values);
        let tried = lock(&st.gpu_tuning.trials).get_mut(id).map(|trial| trial.preset = Some(it.clone())).is_some();
        if !tried {
            note_kept(st, id, Some(&it));
        }
    }
    out["preset"] = json!(preset);
    Ok(out)
}

/// Whether card `id` has the preset (each has "Default").
pub fn has(cfg: &Config, id: &str, preset: &str) -> bool {
    let list = cfg.gpu.presets.get(id).map_or(&[][..], Vec::as_slice);
    preset == DEFAULT_ID || list.iter().any(|p| p.id == preset)
}

/// Why [`apply_known`] leaves a card alone. In the other languages: `quick/words.rs`.
pub mod refusals {
    pub const CARD_GONE: &str = "This graphics card isn't there now";
    pub const NOT_BEFORE: &str = "Apply this preset on the Performance page and keep it first: that hasn't been done on this card with this driver yet";
    pub const ASKS_FIRST: &str = "The Performance page has a question about this card: answer it there first";
    pub const AFTER_CRASH: &str =
        "The PC didn't shut down cleanly while GPU values were applied: apply values on the Performance page first";
    pub const START_SWITCH: &str = "Candela started without GPU values: it applies none until its next start";
}

/// A preset applied by quick control: for good, as nobody is at the page to keep or undo
/// it. So it goes the way a profile's does, only where the user applied these very values
/// and kept them, with this driver, and nothing on the page waits for an answer. "Default" is a reset, which
/// always goes. Returns the preset's name. Blocks.
pub fn apply_known(st: &Arc<AppState>, id: &str, preset: &str) -> Result<String, Refused> {
    let unavailable = |why: &str| Refused::Unavailable(why.to_string());
    let card = reading(st, id).map_err(|_| unavailable(refusals::CARD_GONE))?;
    let name = if preset == DEFAULT_ID {
        DEFAULT_NAME.to_string()
    } else {
        let saved = lock(&st.config).gpu.presets.get(id).and_then(|l| l.iter().find(|p| p.id == preset).cloned());
        let saved = saved.ok_or_else(|| Refused::NotFound(format!("{id} has no preset {preset}")))?;
        if super::stock_back::pending_on(st, id) {
            return Err(unavailable(refusals::ASKS_FIRST));
        }
        if super::profile::switched_off(st) {
            return Err(unavailable(refusals::START_SWITCH));
        }
        if super::profile::crashed(st) {
            return Err(unavailable(refusals::AFTER_CRASH));
        }
        if saved.kept != Some(true) || saved.made.is_none_or(|made| made.differs(&card).is_some()) {
            return Err(unavailable(refusals::NOT_BEFORE));
        }
        saved.name
    };
    let out = with_card(st, id, || apply_one(st, id, preset, None)).map_err(|e| Refused::Unavailable(e.message().to_string()))?;
    if out["ok"] == json!(true) {
        return Ok(name);
    }
    let results = out["results"].as_array().into_iter().flatten();
    let why = results.filter_map(|r| r["error"].as_str()).next().unwrap_or("the card didn't take it");
    Err(Refused::Unavailable(format!("{name}: {why}")))
}
