//! `/api/lcds` and `/api/lcd/…`: LCD screens. See "LCD screens" in `docs/develop/api/lcd-screens.md`.

use super::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc};
use crate::config::{LcdModeName, LcdSettings};
use crate::lcd::{self, FlashError, LcdSnapshot};
use crate::state::{AppState, lock};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use candela_lcd::drivers::asus_rog_lcd::firmware::{self, FirmwareConsent, ImageKind};
use candela_lcd::render::Theme;
use candela_lcd::render::defaults::{self, Suits};
use candela_lcd::{FlashWriteConsent, Frame, LcdShape};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::sync::Arc;
use std::time::Duration;

/// Largest flash upload body: a 720×1280 RGBA picture is 4.9 MB as base64.
pub(super) const FLASH_BODY_LIMIT: usize = 16 << 20;

/// A value whose `f32` fields read as their shortest decimals (`0.55`, not
/// `0.550000011920929`): written as text first, which prints `f32` exactly.
pub(crate) fn tidy<T: Serialize>(v: &T) -> Value {
    serde_json::to_string(v)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Value::Null)
}

/// An `f32` as the shortest decimal that reads back the same (`31.1`, not
/// `31.100000381469727`).
fn num32(v: f32) -> Value {
    format!("{v}")
        .parse::<f64>()
        .ok()
        .and_then(serde_json::Number::from_f64)
        .map_or(Value::Null, Value::Number)
}

fn not_found(id: &str) -> ApiError {
    ApiError::not_found(format!("no LCD screen {id}"))
}

/// The device a screen is built into: (id, name, whether it is on).
type ScreenDevice = (String, String, bool);

/// One screen as the API shows it: settings with the screen's defaults filled in.
/// `handed_back`: its hand-back (`crate::handback::view`).
fn view(
    snap: &LcdSnapshot,
    saved: &LcdSettings,
    device: Option<&ScreenDevice>,
    handed_back: Value,
) -> Value {
    // What the screen can't show now is still what the user chose: it is told as
    // chosen, with its settings, and `unavailable` says why it doesn't show.
    let caps = lcd::settings_caps(saved, &snap.info, &snap.caps);
    let eff = lcd::effective(saved, &snap.info, &caps);
    let mode_now = lcd::effective(saved, &snap.info, &snap.caps).mode;
    let unavailable: Vec<Value> = lcd::unavailable_modes(saved, &snap.info, &snap.caps)
        .into_iter()
        .map(|(mode, needs)| {
            let live = caps.live.as_ref().filter(|_| mode == LcdModeName::Dashboard);
            json!({
                "mode": mode.as_str(),
                "needs": needs.as_str(),
                // As `status.error` says it, for the one the user chose.
                "text": lcd::unavailable(saved, &snap.info, &snap.caps).filter(|_| saved.mode == Some(mode)),
                "max_fps": live.map(|l| num32(l.max_fps)),
                "default_fps": live.map(|l| num32(l.default_fps)),
            })
        })
        .collect();
    let modes: Vec<&str> = lcd::available_modes(&snap.caps)
        .iter()
        .map(|m| m.as_str())
        .collect();
    let layout = match (&eff.preset, &eff.layout) {
        (Some(id), _) => json!(id),
        (None, Some(l)) => tidy(l),
        _ => Value::Null,
    };
    // The rules and the layouts in turn as saved (a preset id stays one), those that can be used.
    let shown = |v: &Value| {
        let (preset, l) = lcd::resolve_layout(v).ok()?;
        Some(preset.map_or_else(|| tidy(&l), |id| json!(id)))
    };
    let rules: Vec<Value> = if caps.live.is_some() {
        saved
            .rules
            .iter()
            .filter_map(|r| Some(json!({ "programs": r.programs, "layout": shown(&r.layout)? })))
            .collect()
    } else {
        Vec::new()
    };
    let turn = saved.turn.as_ref().filter(|_| caps.live.is_some()).map(|t| {
        let layouts: Vec<Value> = t.layouts.iter().filter_map(shown).collect();
        json!({ "every_s": eff.turn_every.as_secs(), "layouts": layouts })
    });
    let hw_monitor = if snap.caps.hw_monitor.is_some() {
        json!({ "layout": eff.hw_layout, "theme": eff.hw_theme, "slots": eff.slots })
    } else {
        Value::Null
    };
    let mut status = tidy(&snap.status);
    status["preview"] = json!(snap.preview.is_some());
    status["readings"] = Value::Object(
        snap.readings
            .iter()
            .map(|(k, v)| (k.clone(), num32(*v)))
            .collect(),
    );
    json!({
        "id": snap.id,
        "name": snap.info.name,
        "info": snap.info,
        "capabilities": tidy(&snap.caps),
        "source": snap.source,
        "experimental": snap.experimental,
        // An OLED panel: it is cared for against burn-in unless that is turned off.
        "oled": snap.oled,
        "enabled": saved.enabled,
        // The device the screen is built into; while it is off, so is the screen.
        "device": device.map(|(id, name, on)| json!({ "id": id, "name": name, "enabled": on })),
        "device_off": device.is_some_and(|d| !d.2),
        // Handed back (with its device, if it is built into one): since when, by
        // whom, with what.
        "handed_back": handed_back,
        "modes": modes,
        "unavailable_modes": unavailable,
        "mode_now": mode_now.as_str(),
        "default_mode": lcd::default_mode(&snap.info, &snap.caps).as_str(),
        // Its firmware can be updated (`/api/lcd/firmware`): the X870E Extreme's panel.
        "firmware_update": firmware::is_extreme(&snap.info),
        "suits": caps.live.as_ref().map(|_| lcd::suits_name(lcd::suits(&snap.info))),
        "settings": {
            "mode": saved.mode.unwrap_or(mode_now).as_str(),
            "layout": layout,
            "fps": eff.fps.map(num32),
            // Percent, for dashboards only.
            "zoom": eff.layout.as_ref().map(|_| (eff.zoom * 100.0).round() as u16),
            "text_size": eff.layout.as_ref().map(|_| (eff.text_scale * 100.0).round() as u16),
            // The dashboard's colours from the lighting, as saved (dashboards only).
            "lighting": eff.lighting,
            "brightness": eff.brightness,
            "wallpaper": eff.wallpaper,
            "animation": eff.animation,
            "flash_slot": eff.flash_slot,
            "hw_monitor": hw_monitor,
            "rules": rules,
            "turn": turn,
            "burn_in": saved.burn_in.unwrap_or(snap.oled),
        },
        "layout_error": eff.layout_error,
        "status": status,
        "options": snap.options,
    })
}

/// What a screen shows of lights that copy the monitor is for this PC only, as those
/// lights are (see `lcd/lighting.rs`): other computers get neither its colours nor its
/// preview.
fn for_others(snap: &mut LcdSnapshot) {
    if snap.status.lighting.as_ref().is_some_and(|l| l.of_screen) {
        snap.status.lighting = None;
    }
}

fn views(s: &AppState, this_pc: bool) -> Vec<Value> {
    let saved = lock(&s.config).lcds.clone();
    let devices = s.screen_devices();
    let handed = s.hand_back.units();
    s.lcds
        .snapshot()
        .into_iter()
        .map(|mut snap| {
            if !this_pc {
                for_others(&mut snap);
            }
            let handed_back =
                crate::handback::view(&handed, crate::handback::Kind::Screen, &snap.id);
            view(
                &snap,
                &saved.get(&snap.id).cloned().unwrap_or_else(|| LcdSettings::first(&snap.id)),
                devices.get(&snap.id),
                handed_back,
            )
        })
        .collect()
}

/// One screen, for this PC.
pub(super) fn one(s: &AppState, id: &str) -> ApiResult {
    one_for(s, id, true)
}

fn one_for(s: &AppState, id: &str, this_pc: bool) -> ApiResult {
    let mut snap = s.lcds.get(id).ok_or_else(|| not_found(id))?;
    if !this_pc {
        for_others(&mut snap);
    }
    let saved = lock(&s.config).lcd(id);
    let devices = s.screen_devices();
    let handed_back =
        crate::handback::view(&s.hand_back.units(), crate::handback::Kind::Screen, id);
    Ok(Json(view(&snap, &saved, devices.get(id), handed_back)))
}

/// `GET /api/lcds`
pub(super) async fn list(State(s): St, peer: Option<Peer>) -> Json<Value> {
    Json(Value::Array(views(&s, from_this_pc(peer).is_ok())))
}

/// `GET /api/lcds/{id}`
pub(super) async fn get_one(State(s): St, peer: Option<Peer>, Path(id): Path<String>) -> ApiResult {
    one_for(&s, &id, from_this_pc(peer).is_ok())
}

/// Applies driver options one at a time and saves each accepted value (in the
/// configuration, not yet on disk). Returns the error for the first value the
/// driver rejected; the options after it are not applied.
async fn apply_options(s: &Arc<AppState>, id: &str, options: Map<String, Value>) -> Result<Option<ApiError>, ApiError> {
    for (key, value) in options {
        let reset = value.is_null();
        let (st, id2, key2) = (Arc::clone(s), id.to_string(), key.clone());
        let result = blocking(move || st.lcds.set_option(&id2, &key2, (!reset).then_some(value))).await?;
        let change = match result {
            Ok(change) => change,
            Err(e) => return Ok(Some(ApiError::bad(e))),
        };
        let mut cfg = lock(&s.config);
        let saved = &mut cfg.lcds.entry(id.to_string()).or_insert_with(|| LcdSettings::first(id)).options;
        if reset {
            saved.remove(&key);
        } else {
            saved.insert(key, change.value);
        }
    }
    Ok(None)
}

/// `PATCH /api/lcds/{id}`. LCD writes are from this PC only.
pub(super) async fn patch_one(
    State(s): St,
    peer: Option<Peer>,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Map<String, Value>>,
) -> ApiResult {
    from_this_pc(peer)?;
    let snap = s.lcds.get(&id).ok_or_else(|| not_found(&id))?;
    if let Some(k) = body.keys().find(|k| !lcd::PATCH_FIELDS.contains(&k.as_str())) {
        return Err(ApiError::bad(format!("unknown field {k}")));
    }
    // The fields sent, on the settings `saved`.
    let patched = |saved: &LcdSettings| {
        let mut next = lcd::apply_patch(saved, &body).map_err(ApiError::bad)?;
        if body.get("enabled").is_some_and(Value::is_null) {
            // Its default depends on the screen: a Stream Deck is off at first, say.
            next.enabled = LcdSettings::first(&id).enabled;
        }
        lcd::check_change(saved, &mut next, &snap.info, &snap.caps).map_err(ApiError::bad)?;
        Ok::<_, ApiError>(next)
    };
    // Everything apart from the options is checked first, so a mistake changes nothing.
    patched(&lock(&s.config).lcd(&id))?;
    if let Some(options) = body.get("options") {
        let Value::Object(options) = options else {
            return Err(ApiError::bad("options must be an object of option keys and values"));
        };
        if let Some(rejected) = apply_options(&s, &id, options.clone()).await? {
            let settings = lock(&s.config).lcd(&id);
            s.save_config();
            s.lcds.update_settings(&id, &settings);
            return Err(rejected);
        }
    }
    let (settings, enabled_changed) = {
        let mut cfg = lock(&s.config);
        // The fields sent go once more onto the settings as they are now: a change
        // that came while the options were sent stays.
        let next = patched(&cfg.lcd(&id))?;
        let entry = cfg.lcds.entry(id.clone()).or_insert_with(|| LcdSettings::first(&id));
        let enabled_changed = entry.enabled != next.enabled;
        let options = std::mem::take(&mut entry.options);
        *entry = LcdSettings { options, ..next };
        (entry.clone(), enabled_changed)
    };
    s.save_config();
    s.lcds.update_settings(&id, &settings);
    if enabled_changed {
        let (st, id2, enabled) = (Arc::clone(&s), id.clone(), settings.enabled);
        blocking(move || {
            if !enabled {
                st.lcds.stop(&id2);
            } else if !st.lcds.resume(&id2) {
                // The old worker is gone (or just finishing): open the screen again.
                st.lcds.wait_stopped(&id2, Duration::from_secs(5));
                st.rescan_lcds();
            }
        })
        .await?;
    }
    one(&s, &id)
}

/// How many 10 ms steps a preview waits for a woken dashboard window's fresh picture.
const STALE_WAIT_STEPS: u32 = 50;

/// `GET /api/lcds/{id}/preview`: the last picture as a JPEG. `ETag` is the picture's
/// sequence number; `If-None-Match` with it answers 304 while it is unchanged. 204
/// when there is no picture (the screen is off, or shows its own), and to other computers
/// while its colours come from lights that copy the monitor. Asking keeps a dashboard
/// window drawn (see `lcd/window.rs`).
pub(super) async fn preview(
    State(s): St,
    peer: Option<Peer>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let this_pc = from_this_pc(peer).is_ok();
    let store = s.lcds.watch(&id).ok_or_else(|| not_found(&id))?;
    // A dashboard window nobody watched still holds the picture from before: wait
    // (briefly) for the worker it just woke to draw the current one.
    for _ in 0..STALE_WAIT_STEPS {
        if !store.stale() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let none = || (StatusCode::NO_CONTENT, [(header::CACHE_CONTROL, "no-cache")]).into_response();
    let Some(seq) = store.seq().filter(|_| this_pc || !store.is_of_screen()) else {
        return Ok(none());
    };
    let etag = format!("\"{seq}\"");
    let matches = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split(',').any(|t| t.trim() == etag));
    if matches {
        return Ok((StatusCode::NOT_MODIFIED, [(header::ETAG, etag), (header::CACHE_CONTROL, "no-cache".into())]).into_response());
    }
    let Some((seq, jpeg)) = blocking(move || store.jpeg(this_pc)).await? else {
        return Ok(none());
    };
    Ok((
        [
            (header::CONTENT_TYPE, "image/jpeg".to_string()),
            (header::CACHE_CONTROL, "no-cache".to_string()),
            (header::ETAG, format!("\"{seq}\"")),
        ],
        jpeg.as_ref().clone(),
    )
        .into_response())
}

/// `GET /api/lcd/presets`
pub(super) async fn presets(State(s): St) -> Json<Value> {
    let snaps = s.lcds.snapshot();
    let list: Vec<Value> = lcd::presets()
        .iter()
        .map(|p| {
            let (shape, description, sizes) = match p.suits {
                Suits::Round => ("round", "Round screens, such as 480×480 AIO pump heads", json!([[480, 480]])),
                Suits::Square => ("rectangle", "Square screens, such as 480×480 AIO pump heads", json!([[480, 480]])),
                Suits::Tall => (
                    "rectangle",
                    "Tall panels, such as 720×1280 motherboard LCDs and the 1080×2288 OLED Curve",
                    json!([[720, 1280], [1080, 2288]]),
                ),
                Suits::Wide => (
                    "rectangle",
                    "Wide bar screens, such as 1920×480 and 1280×400 case and monitor-stand screens",
                    json!([[1920, 480], [1280, 400], [800, 480]]),
                ),
            };
            let lcds: Vec<&str> = snaps
                .iter()
                .filter(|l| l.caps.live.is_some() && lcd::suits(&l.info) == p.suits)
                .map(|l| l.id.as_str())
                .collect();
            json!({
                "id": p.id,
                "name": p.name,
                "suits": lcd::suits_name(p.suits),
                "shape": shape,
                "description": description,
                "sizes": sizes,
                "lcds": lcds,
                "bindings": p.layout.bindings(),
                "layout": tidy(&p.layout),
            })
        })
        .collect();
    Json(json!({ "presets": list }))
}

/// Most themes a user keeps.
const MAX_THEMES: usize = 32;

fn themes_view(s: &AppState) -> Value {
    json!({ "themes": defaults::themes(), "yours": lock(&s.config).screen_themes })
}

/// `GET /api/lcd/themes`: Candela's dashboard themes and the user's own.
pub(super) async fn themes(State(s): St) -> Json<Value> {
    Json(themes_view(&s))
}

/// `PUT /api/lcd/themes`: replaces the user's own themes (`{ "yours": [...] }`).
pub(super) async fn put_themes(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<Map<String, Value>>) -> ApiResult {
    from_this_pc(peer)?;
    let list = body.get("yours").cloned().ok_or_else(|| ApiError::bad("yours is missing"))?;
    let yours: Vec<Theme> = serde_json::from_value(list).map_err(|e| ApiError::bad(format!("yours: {e}")))?;
    if yours.len() > MAX_THEMES {
        return Err(ApiError::bad(format!("at most {MAX_THEMES} themes")));
    }
    for (i, t) in yours.iter().enumerate() {
        let name = t.name.trim();
        if name.is_empty() || name.len() > 64 {
            return Err(ApiError::bad(format!("theme {}: give it a name of up to 64 bytes", i + 1)));
        }
        if yours[..i].iter().any(|o| o.name.trim().eq_ignore_ascii_case(name)) {
            return Err(ApiError::bad(format!("two themes are called {name:?}")));
        }
    }
    lock(&s.config).screen_themes = yours;
    s.save_config();
    Ok(Json(themes_view(&s)))
}

/// Most layouts a user keeps.
pub(crate) const MAX_LAYOUTS: usize = 64;

fn layouts_view(s: &AppState) -> Value {
    json!({ "yours": tidy(&lock(&s.config).screen_layouts) })
}

/// `GET /api/lcd/layouts`: the user's own layouts ("My layouts").
pub(super) async fn layouts(State(s): St) -> Json<Value> {
    Json(layouts_view(&s))
}

/// `PUT /api/lcd/layouts`: replaces the user's own layouts
/// (`{ "yours": [{ "name", "suits", "layout" }] }`).
pub(super) async fn put_layouts(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<Map<String, Value>>) -> ApiResult {
    from_this_pc(peer)?;
    let list = body.get("yours").cloned().ok_or_else(|| ApiError::bad("yours is missing"))?;
    let yours: Vec<crate::config::SavedScreenLayout> =
        serde_json::from_value(list).map_err(|e| ApiError::bad(format!("yours: {e}")))?;
    if yours.len() > MAX_LAYOUTS {
        return Err(ApiError::bad(format!("at most {MAX_LAYOUTS} layouts")));
    }
    for (i, l) in yours.iter().enumerate() {
        let name = l.name.trim();
        if name.is_empty() || name.len() > 64 {
            return Err(ApiError::bad(format!("layout {}: give it a name of up to 64 bytes", i + 1)));
        }
        if yours[..i].iter().any(|o| o.suits == l.suits && o.name.trim().eq_ignore_ascii_case(name)) {
            return Err(ApiError::bad(format!("two layouts for the same screens are called {name:?}")));
        }
        l.layout.validate().map_err(|e| ApiError::bad(format!("layout {name:?}: {e}")))?;
    }
    lock(&s.config).screen_layouts = yours;
    s.save_config();
    Ok(Json(layouts_view(&s)))
}

fn dimension(body: &Map<String, Value>, key: &str) -> Result<Option<u32>, ApiError> {
    match body.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .filter(|n| (1..=8192).contains(n))
            .map(|n| Some(n as u32))
            .ok_or_else(|| ApiError::bad(format!("{key} must be a whole number of pixels"))),
    }
}

/// `POST /api/lcd/layout/check`: validates and lints a layout without applying it.
pub(super) async fn check_layout(State(s): St, ApiJson(body): ApiJson<Map<String, Value>>) -> ApiResult {
    let layout = body.get("layout").ok_or_else(|| ApiError::bad("layout is missing"))?;
    let screen = match body.get("lcd") {
        Some(Value::String(id)) => {
            let snap = s.lcds.get(id).ok_or_else(|| not_found(id))?;
            Some((snap.info.width, snap.info.height, snap.info.shape))
        }
        Some(Value::Null) | None => match (dimension(&body, "width")?, dimension(&body, "height")?) {
            (Some(w), Some(h)) => {
                let shape = match body.get("shape").and_then(Value::as_str) {
                    None | Some("rectangle") => LcdShape::Rectangle,
                    Some("round") => LcdShape::Round,
                    Some(other) => return Err(ApiError::bad(format!("shape must be round or rectangle, not {other:?}"))),
                };
                Some((w, h, shape))
            }
            (None, None) => None,
            _ => return Err(ApiError::bad("give both width and height")),
        },
        Some(_) => return Err(ApiError::bad("lcd must be an LCD screen id")),
    };
    let (preset, parsed) = match lcd::resolve_layout(layout) {
        Ok(ok) => ok,
        Err(e) => {
            return Ok(Json(json!({
                "ok": false, "error": e, "warnings": [], "bindings": [], "missing_signals": [],
                "missing_pictures": [], "unreadable_pictures": [], "elements": 0, "preset": null,
            })));
        }
    };
    let warnings = screen.map_or_else(Vec::new, |(w, h, shape)| parsed.lint(w, h, shape));
    let bindings = parsed.bindings();
    let missing: Vec<&String> = {
        let bus = lock(&s.signals);
        bindings.iter().filter(|b| bus.get(b).is_none()).collect()
    };
    // Pictures it draws that aren't kept (the song's cover always counts as there).
    let missing_pictures: Vec<&str> = parsed
        .image_names()
        .into_iter()
        .filter(|n| *n != candela_lcd::picture::ALBUM_ART && !s.pictures.contains(n))
        .collect();
    // Kept pictures that can't be read for the screen: nothing is drawn in their place either.
    let kept: Vec<String> = parsed.image_names().into_iter().filter(|n| s.pictures.contains(n)).map(String::from).collect();
    let st = Arc::clone(&s);
    let unreadable_pictures: Vec<Value> = blocking(move || {
        kept.iter()
            .filter_map(|id| {
                let why = st.pictures.unreadable(id)?;
                let name = st.pictures.get(id).map_or_else(|| id.clone(), |p| p.name);
                Some(json!({ "id": id, "name": name, "why": why }))
            })
            .collect()
    })
    .await?;
    Ok(Json(json!({
        "ok": true,
        "error": null,
        "warnings": warnings,
        "bindings": bindings,
        "missing_signals": missing,
        "missing_pictures": missing_pictures,
        "unreadable_pictures": unreadable_pictures,
        "elements": parsed.elements.len(),
        "preset": preset,
    })))
}

fn require_confirm(body: &Map<String, Value>, what: &str) -> Result<(), ApiError> {
    if body.get("confirm") == Some(&Value::Bool(true)) {
        Ok(())
    } else {
        Err(ApiError::bad(format!(
            "{what} writes the panel's flash memory; send \"confirm\": true to go ahead"
        )))
    }
}

fn flash_error(e: FlashError) -> ApiError {
    match e {
        FlashError::NotReady(msg) | FlashError::Refused(msg) => ApiError(StatusCode::CONFLICT, msg),
        FlashError::Failed(msg) => ApiError(StatusCode::INTERNAL_SERVER_ERROR, msg),
    }
}

/// The screen and its flash slot from the path, checked.
fn flash_target(s: &AppState, id: &str, slot: u8) -> Result<(LcdSnapshot, u32, u32), ApiError> {
    let snap = s.lcds.get(id).ok_or_else(|| not_found(id))?;
    let caps = snap
        .caps
        .flash_images
        .clone()
        .ok_or_else(|| ApiError::bad(format!("{} has no flash image slots", snap.info.name)))?;
    if slot >= caps.slots {
        return Err(ApiError::bad(format!("the slot must be 0 to {}", caps.slots.saturating_sub(1))));
    }
    Ok((snap, caps.width, caps.height))
}

/// `POST /api/lcds/{id}/flash/{slot}`: **writes flash.** Stores a picture in a flash
/// slot and shows it. Only with `"confirm": true`, from this PC.
pub(super) async fn flash_write(
    State(s): St,
    peer: Option<Peer>,
    Path((id, slot)): Path<(String, u8)>,
    ApiJson(body): ApiJson<Map<String, Value>>,
) -> ApiResult {
    from_this_pc(peer)?;
    let (snap, w, h) = flash_target(&s, &id, slot)?;
    require_confirm(&body, "Uploading an image")?;
    let size = (dimension(&body, "width")?, dimension(&body, "height")?);
    if size != (Some(w), Some(h)) {
        return Err(ApiError::bad(format!(
            "the image must be {w}×{h} pixels, the size of {}'s flash images; scale and crop it first",
            snap.info.name
        )));
    }
    let data = body
        .get("rgba")
        .and_then(Value::as_str)
        .ok_or_else(|| ApiError::bad("rgba must hold the pixels as base64 (red, green, blue, alpha per pixel)"))?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(|e| ApiError::bad(format!("rgba is not valid base64: {e}")))?;
    let image = Frame::from_rgba(w, h, bytes)
        .ok_or_else(|| ApiError::bad(format!("rgba must hold {w}×{h}×4 = {} bytes", w as usize * h as usize * 4)))?;
    // This request is the user's confirmed action (the website's upload dialog, or a
    // script that sent "confirm": true): the only place that creates the consent.
    let consent = FlashWriteConsent::from_user_action();
    let (st, id2) = (Arc::clone(&s), id.clone());
    blocking(move || st.lcds.flash_write(&id2, slot, image, consent))
        .await?
        .map_err(flash_error)?;
    // The panel shows the new picture now: keep that as the choice.
    let settings = {
        let mut cfg = lock(&s.config);
        let e = cfg.lcds.entry(id.clone()).or_insert_with(|| LcdSettings::first(&id));
        e.mode = Some(LcdModeName::FlashImage);
        e.flash_slot = slot;
        e.clone()
    };
    s.save_config();
    s.lcds.update_settings(&id, &settings);
    one(&s, &id)
}

/// The firmware file of a request: `data`, base64, or `"downloaded"`:
/// `"asus_0109"` for ASUS's 0109 as Candela downloaded it, `"patched_0109"` for the
/// streaming firmware as the bundled patcher made it (`/api/lcd/firmware/downloads`).
fn firmware_file(s: &AppState, body: &Map<String, Value>) -> Result<Vec<u8>, ApiError> {
    let (path, missing) = match body.get("downloaded") {
        None | Some(Value::Null) => (None, ""),
        Some(Value::String(w)) if w == "asus_0109" => (
            Some(lcd::firmware_download::saved_image(&s.config_path)),
            "ASUS's firmware 0109 hasn't been downloaded yet: use Download from ASUS first",
        ),
        Some(Value::String(w)) if w == "patched_0109" => (
            Some(lcd::firmware_download::saved_patched(&s.config_path)),
            "The streaming firmware hasn't been made yet: make it in the dialog first",
        ),
        Some(_) => return Err(ApiError::bad("downloaded must be \"asus_0109\" or \"patched_0109\"")),
    };
    if let Some(path) = path {
        let mut bytes = Vec::new();
        let read = std::fs::File::open(&path).and_then(|f| {
            use std::io::Read;
            f.take(firmware::IMAGE_LEN as u64 + 1).read_to_end(&mut bytes)
        });
        return match read {
            Ok(_) => Ok(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(ApiError::busy(missing)),
            Err(e) => Err(ApiError::internal(format!("{}: {e}", path.display()))),
        };
    }
    let data = body
        .get("data")
        .and_then(Value::as_str)
        .ok_or_else(|| ApiError::bad("data must hold the firmware file as base64"))?;
    base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(|e| ApiError::bad(format!("data is not valid base64: {e}")))
}

/// `GET /api/lcd/firmware`: the X870E Extreme panels a firmware update can go to
/// (a screen in normal mode, or a panel in update mode) and the last update, with
/// its progress.
pub(super) async fn firmware_status(State(s): St) -> ApiResult {
    let st = Arc::clone(&s);
    Ok(Json(blocking(move || lcd::firmware::status(&st)).await?))
}

/// `POST /api/lcd/firmware/check`: what a firmware file is (ASUS's 0109, the
/// community's patched 0109) or why Candela refuses it. Sends nothing to the panel.
pub(super) async fn firmware_check(
    State(s): St,
    peer: Option<Peer>,
    ApiJson(body): ApiJson<Map<String, Value>>,
) -> ApiResult {
    from_this_pc(peer)?;
    let bytes = firmware_file(&s, &body)?;
    let size = bytes.len();
    let checked = blocking(move || firmware::check(bytes)).await?;
    Ok(Json(match checked {
        Ok(img) => json!({
            "ok": true, "kind": img.kind(), "description": img.kind().describe(),
            "version": img.version(), "size": size, "sha256": img.sha256(),
            "patcher_output": img.is_patcher_output(), "reason": null,
        }),
        Err(reason) => json!({
            "ok": false, "kind": null, "description": null, "version": null, "size": size,
            "sha256": null, "patcher_output": false, "reason": reason,
        }),
    }))
}

/// `POST /api/lcd/firmware/flash`: **rewrites the panel's firmware.** Only with
/// `"confirm": true`, and for the patched image also `"custom_firmware": true`, from
/// this PC. Answers 202 with the job, which `GET /api/lcd/firmware` follows.
pub(super) async fn firmware_flash(
    State(s): St,
    peer: Option<Peer>,
    ApiJson(body): ApiJson<Map<String, Value>>,
) -> Result<Response, ApiError> {
    from_this_pc(peer)?;
    require_confirm(&body, "Updating the panel's firmware")?;
    let lcd = match body.get("lcd") {
        None | Some(Value::Null) => None,
        Some(Value::String(id)) => Some(id.clone()),
        Some(_) => return Err(ApiError::bad("lcd must be an LCD screen id")),
    };
    let downloaded = body.get("downloaded").and_then(Value::as_str).map(str::to_string);
    let bytes = firmware_file(&s, &body)?;
    let image = blocking(move || firmware::check(bytes)).await?.map_err(ApiError::bad)?;
    // A saved file is what it was saved as or nothing (it was checked then): ASUS's
    // own, or exactly the patcher's output (by its pinned SHA-256, not just its
    // markers).
    match downloaded.as_deref() {
        Some("asus_0109") if image.kind() != ImageKind::Stock0109 => {
            return Err(ApiError::bad(
                "The downloaded file isn't ASUS's firmware 0109 any more: download it from ASUS again",
            ));
        }
        Some("patched_0109") if !image.is_patcher_output() => {
            return Err(ApiError::bad(
                "The saved streaming firmware isn't the patcher's output any more: make it again",
            ));
        }
        _ => {}
    }
    // This request is the user's confirmed action (the website's dialog, or a script
    // that sent "confirm": true): the only place that creates the consent.
    let mut consent = FirmwareConsent::from_user_action();
    if image.kind() == ImageKind::Patched0109 {
        if body.get("custom_firmware") != Some(&Value::Bool(true)) {
            return Err(ApiError::bad(
                "This is the community's patched firmware, third-party code that runs on the \
                 panel; send \"custom_firmware\": true to acknowledge that",
            ));
        }
        consent = consent.acknowledging_custom_firmware();
    }
    let st = Arc::clone(&s);
    let job = blocking(move || lcd::firmware::start(&st, image, consent, lcd))
        .await?
        .map_err(|e| match e {
            lcd::firmware::StartError::Bad(msg) => ApiError::bad(msg),
            lcd::firmware::StartError::NotReady(msg) => ApiError(StatusCode::CONFLICT, msg),
        })?;
    Ok((StatusCode::ACCEPTED, Json(json!(job))).into_response())
}

/// `GET /api/lcd/firmware/downloads`: the folder downloads are saved in, what each
/// download contacts, ASUS's 0109 if saved, and the last download of each kind.
pub(super) async fn firmware_downloads(State(s): St) -> ApiResult {
    let st = Arc::clone(&s);
    Ok(Json(blocking(move || lcd::firmware_download::status(&st)).await?))
}

/// `POST /api/lcd/firmware/downloads` with `{"what": "asus_0109" | "tool" |
/// "patched_0109"}`: **downloads** ASUS's firmware 0109 or the community's tools
/// into the downloads folder, or makes the streaming firmware there with the
/// bundled patcher (Windows), from this PC. Answers 202 with the job, which the
/// `GET` follows.
pub(super) async fn firmware_download(
    State(s): St,
    peer: Option<Peer>,
    ApiJson(body): ApiJson<Map<String, Value>>,
) -> Result<Response, ApiError> {
    from_this_pc(peer)?;
    let what = body
        .get("what")
        .and_then(Value::as_str)
        .and_then(lcd::firmware_download::What::parse)
        .ok_or_else(|| ApiError::bad("what must be \"asus_0109\", \"tool\" or \"patched_0109\""))?;
    let st = Arc::clone(&s);
    let job = blocking(move || lcd::firmware_download::start(&st, what))
        .await?
        .map_err(ApiError::busy)?;
    Ok((StatusCode::ACCEPTED, Json(json!(job))).into_response())
}

/// `POST /api/lcd/firmware/downloads/open`: opens the downloads folder in the file
/// manager of this PC.
pub(super) async fn firmware_downloads_open(State(s): St, peer: Option<Peer>) -> ApiResult {
    from_this_pc(peer)?;
    let dir = lcd::firmware_download::folder(&s.config_path);
    if !dir.is_dir() {
        return Err(ApiError::busy("Nothing has been downloaded yet, so there is no folder to open."));
    }
    // When it can't be opened (Explorer isn't running), the answer says where it is.
    crate::desktop::open_url(&dir.to_string_lossy())
        .map_err(|e| ApiError::internal(format!("{e:#}. The folder is {}", dir.display())))?;
    Ok(Json(json!({ "opened": dir.display().to_string() })))
}

/// `POST /api/lcds/{id}/flash/{slot}/erase`: **writes flash.** Erases a slot. Only
/// with `"confirm": true`, from this PC.
pub(super) async fn flash_erase(
    State(s): St,
    peer: Option<Peer>,
    Path((id, slot)): Path<(String, u8)>,
    ApiJson(body): ApiJson<Map<String, Value>>,
) -> ApiResult {
    from_this_pc(peer)?;
    let (snap, _, _) = flash_target(&s, &id, slot)?;
    require_confirm(&body, "Erasing a slot")?;
    let consent = FlashWriteConsent::from_user_action();
    let (st, id2) = (Arc::clone(&s), id.clone());
    blocking(move || st.lcds.flash_erase(&id2, slot, consent))
        .await?
        .map_err(flash_error)?;
    // If the panel showed this slot, it falls back to built-in wallpaper 1.
    let settings = {
        let mut cfg = lock(&s.config);
        let e = cfg.lcds.entry(id.clone()).or_insert_with(|| LcdSettings::first(&id));
        let eff = lcd::effective(e, &snap.info, &snap.caps);
        if eff.mode == LcdModeName::FlashImage && eff.flash_slot == slot {
            e.mode = Some(LcdModeName::Wallpaper);
            e.wallpaper = 0;
        }
        e.clone()
    };
    s.save_config();
    s.lcds.update_settings(&id, &settings);
    one(&s, &id)
}
