//! Profile files: `GET /api/profiles/{name}/export` gives a profile as a file of its
//! own, and `POST /api/profiles/import` reads one back. See "Profiles" in
//! `docs/develop/api/profiles.md`.
//!
//! Format 2 holds the whole profile: its scene, and what it sets besides the
//! lighting (`profile_settings`): fan channels, the shared fan curves those channels
//! follow, a GPU preset for each graphics card, and the auto-profile rules that
//! switch to it. `"holds"` says it in words, and `"names"` names the devices and
//! presets the ids stand for. Format 1 files hold the scene only, and import as
//! before: they leave the profile's other settings alone.
//!
//! Rules with a condition older versions don't know (`candela_games::conditions`)
//! are in a list of their own, [`NEWER_RULES`]: such a version refuses a file with a
//! rule it can't read, and leaves out a list it doesn't know.
//!
//! A scene names devices by their ids (effects of their own, layers for some
//! devices only), so on another PC those parts apply to the same hardware only, and
//! stay in the profile for when it's there. The same goes for a fan channel this PC
//! doesn't have; one it has is checked like a change on the Fan control page, and
//! left out with the reason when it doesn't fit. A GPU preset is a link to a preset
//! saved on this PC (the file doesn't carry tuning values), so it applies only when
//! this PC has that preset. The answer says what came in and what didn't.
//!
//! Fans, graphics cards and rules change only from this PC: from a paired computer
//! the import takes the scene, and says the rest was left out.
//!
//! Components and device rules describe hardware rather than lighting, and are
//! files of their own to share, so the file doesn't carry them.
//!
//! A file is passed on, so it names a USB device without its serial number or port
//! (`driver:vid:pid:#<hash>`, [`shared_id`]); an import finds the device of this PC
//! with that hash. Files of older versions, with whole ids, import as before.

use super::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc, lock, parse_checked};
use crate::fans::{FanCurve, PutError};
use crate::profile_settings::{FAN_FIELDS, ProfileFans, ProfileSettings, fan_curves};
use crate::state::AppState;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use candela_core::SceneSpec;
use candela_games::AutoProfileRule;
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// What the file says it is.
const KIND: &str = "candela-profile";
/// The file's format. A newer one is refused: this version can't know what it means.
const FORMAT: u64 = 2;
/// The rules older versions can't follow; the others are in `auto_profiles`.
const NEWER_RULES: &str = "newer_auto_profiles";
/// The largest file `POST /api/profiles/import` takes.
pub(super) const IMPORT_LIMIT: usize = 1 << 20;
/// Most auto-profile rules one file brings.
const MAX_RULES: usize = 64;

/// `GET /api/profiles/{name}/export`: the profile as a file to download:
/// `{"kind": "candela-profile", "format": 2, "exported_by", "name", "holds",
/// "scene", "fans", "fan_curves", "gpu", "auto_profiles", "names"}`.
/// Another computer doesn't get the rules that say what this PC does (see
/// `profiles::without_private`); `holds` says so.
pub(super) async fn export(State(s): St, peer: Option<Peer>, Path(name): Path<String>) -> Result<Response, ApiError> {
    let (st, here) = (Arc::clone(&s), from_this_pc(peer).is_ok());
    let file = blocking(move || file_of(&st, &name, here).map(|f| (name, f))).await?;
    let (name, file) = file?;
    let text = serde_json::to_string_pretty(&file).map_err(ApiError::internal)? + "\n";
    let headers = [
        (header::CONTENT_TYPE, "application/json".to_string()),
        (header::CONTENT_DISPOSITION, disposition(&name, "candela-profile.json")),
    ];
    Ok((headers, text).into_response())
}

/// Profile `name` as a file.
fn file_of(state: &AppState, name: &str, here: bool) -> Result<Value, ApiError> {
    let snaps = state.devices.snapshot();
    let cfg = lock(&state.config);
    let scene = cfg
        .profiles
        .get(name)
        .cloned()
        .ok_or_else(|| ApiError::not_found(format!("no profile {name:?}")))?;
    let settings = cfg.profile_settings.get(name).cloned().unwrap_or_default();
    let used: BTreeSet<&str> = settings
        .fans
        .values()
        .flat_map(|chans| chans.values())
        .flat_map(fan_curves)
        .collect();
    let curves: Vec<&FanCurve> = cfg.fan_curves.iter().filter(|c| used.contains(c.id.as_str())).collect();
    let (mut newer, rules): (Vec<&AutoProfileRule>, Vec<_>) =
        cfg.games.auto_profiles.iter().filter(|r| r.profile == name).partition(|r| r.has_newer_condition());
    let left_out = if here { 0 } else { std::mem::take(&mut newer).len() };
    let rule_count = rules.len() + newer.len();

    // Names for the ids, so a person can read the file: the name given in Candela,
    // else the product's.
    let mut ids: BTreeSet<&str> = scene.devices.keys().map(String::as_str).collect();
    ids.extend(settings.fans.keys().map(String::as_str));
    ids.extend(settings.gpu.keys().map(String::as_str));
    let mut devices = Map::new();
    for id in ids {
        let given = cfg.devices.get(id).and_then(|d| d.name.clone());
        let product = snaps.iter().find(|d| d.info.id == id).map(|d| d.info.name.clone());
        if let Some(n) = given.or(product).filter(|n| !n.is_empty()) {
            devices.insert(id.to_string(), Value::String(n));
        }
    }
    let mut presets = Map::new();
    for (gpu, preset) in &settings.gpu {
        let n = cfg
            .gpu
            .presets
            .get(gpu)
            .and_then(|l| l.iter().find(|p| p.id == *preset))
            .map(|p| p.name.clone());
        if let Some(n) = n {
            presets.insert(format!("{gpu}/{preset}"), Value::String(n));
        }
    }

    let channels: usize = settings.fans.values().map(BTreeMap::len).sum();
    let mut holds = vec![format!("lighting: {}", count(scene.layers.len(), "layer", "layers"))];
    if channels > 0 {
        holds.push(format!("fan settings for {}", count(channels, "channel", "channels")));
    }
    if !curves.is_empty() {
        holds.push(format!("{} those channels follow", count(curves.len(), "shared fan curve", "shared fan curves")));
    }
    if !settings.gpu.is_empty() {
        holds.push(format!("a GPU preset for {}", count(settings.gpu.len(), "graphics card", "graphics cards")));
    }
    if rule_count > 0 {
        holds.push(format!(
            "{} that {} to it",
            count(rule_count, "auto-profile rule", "auto-profile rules"),
            if rule_count == 1 { "switches" } else { "switch" }
        ));
    }
    if left_out > 0 {
        holds.push(format!("without {}: only an export on the PC itself has them", count(left_out, "auto-profile rule", "auto-profile rules")));
    }
    let mut file = json!({
        "kind": KIND,
        "format": FORMAT,
        "exported_by": format!("Candela {}", env!("CARGO_PKG_VERSION")),
        "name": name,
        "holds": holds,
        "scene": scene,
        "fans": settings.fans,
        "fan_curves": curves,
        "gpu": settings.gpu,
        "auto_profiles": rules,
        "names": { "devices": devices, "gpu_presets": presets },
    });
    if !newer.is_empty() {
        file[NEWER_RULES] = json!(newer);
    }
    // This PC's devices, whatever their ids look like (some hold a serial number
    // without USB ids); a USB-shaped id of a device not here too.
    let known: Vec<(String, String)> = snaps
        .iter()
        .map(|d| d.info.id.clone())
        .chain(cfg.devices.keys().cloned())
        .chain(scene.devices.keys().cloned())
        .chain(settings.fans.keys().cloned())
        .filter_map(|id| any_shared_id(&id).map(|s| (id, s)))
        .collect();
    drop(cfg);
    rewrite_ids(&mut file, &|text: &str| {
        let known = swap_ids(text, &known);
        let usb = text_for_sharing(known.as_deref().unwrap_or(text));
        usb.or(known)
    });
    Ok(file)
}

/// Any device id but a virtual device's as a file names it: [`shared_id`] for a
/// USB-shaped one, else `<driver>:#<hash>`. `None` for a virtual device, an id
/// without a driver, and one named so already.
fn any_shared_id(id: &str) -> Option<String> {
    use sha2::{Digest, Sha256};
    if let Some(usb) = shared_id(id) {
        return Some(usb);
    }
    let (driver, rest) = id.split_once(':')?;
    if driver.is_empty() || driver.starts_with("virtual") || rest.is_empty() || id.contains(":#") {
        return None;
    }
    let hash: String = Sha256::digest(id.as_bytes())[..8].iter().map(|b| format!("{b:02x}")).collect();
    Some(format!("{driver}:#{hash}"))
}

/// `text` with each id of `pairs` (`(from, to)`) in it replaced: the whole text,
/// or where the id is followed by a sensor's name (`/`) or ends the text, after
/// its start, a `:` or a `/` (`sensor:<id>/coolant`, `sensor:candela/<id>/rate`). `None` when nothing was replaced.
fn swap_ids(text: &str, pairs: &[(String, String)]) -> Option<String> {
    let mut out = text.to_string();
    let mut changed = false;
    for (from, to) in pairs {
        let mut at = 0;
        while let Some(found) = out[at..].find(from.as_str()) {
            let start = at + found;
            let end = start + from.len();
            let before_ok = start == 0 || out[..start].ends_with(':') || out[..start].ends_with('/');
            let after_ok = end == out.len() || out[end..].starts_with('/');
            if before_ok && after_ok {
                out.replace_range(start..end, to);
                changed = true;
                at = start + to.len();
            } else {
                at = end;
            }
        }
    }
    changed.then_some(out)
}

/// USB device id `driver:vid:pid:<serial or port>` as a file names it:
/// `driver:vid:pid:#<hash of the whole id>`. `None` for any other id (a virtual
/// device's, a graphics card's) and for one named so already.
fn shared_id(id: &str) -> Option<String> {
    use sha2::{Digest, Sha256};
    let mut parts = id.splitn(4, ':');
    let (driver, vid, pid, tail) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    let hex4 = |x: &str| x.len() == 4 && x.bytes().all(|b| b.is_ascii_hexdigit());
    let named = !driver.is_empty() && driver.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    if !named || !hex4(vid) || !hex4(pid) || tail.is_empty() || tail.starts_with('#') {
        return None;
    }
    let hash: String = Sha256::digest(id.as_bytes())[..8].iter().map(|b| format!("{b:02x}")).collect();
    Some(format!("{driver}:{vid}:{pid}:#{hash}"))
}

/// A USB device id inside a text: alone, or where a sensor of the device is named
/// (`sensor:<id>/coolant`). The id ends at a `/` or the text's end.
fn usb_id_in() -> &'static regex::Regex {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| regex::Regex::new(r"[A-Za-z0-9_]+:[0-9A-Fa-f]{4}:[0-9A-Fa-f]{4}:[^/#\s][^/\s]*").expect("a valid pattern"))
}

/// `text` with every USB device id in it named as [`shared_id`] names it;
/// `None` when it has none.
fn text_for_sharing(text: &str) -> Option<String> {
    let mut changed = false;
    let out = usb_id_in().replace_all(text, |c: &regex::Captures<'_>| match shared_id(&c[0]) {
        Some(shared) => {
            changed = true;
            shared
        }
        None => c[0].to_string(),
    });
    changed.then(|| out.into_owned())
}

/// Replaces every key and string in `value` that `to` gives another for.
fn rewrite_ids(value: &mut Value, to: &dyn Fn(&str) -> Option<String>) {
    match value {
        Value::String(text) => {
            if let Some(new) = to(text) {
                *text = new;
            }
        }
        Value::Array(list) => list.iter_mut().for_each(|v| rewrite_ids(v, to)),
        Value::Object(map) => rewrite_map(map, to),
        _ => {}
    }
}

fn rewrite_map(map: &mut Map<String, Value>, to: &dyn Fn(&str) -> Option<String>) {
    let old = std::mem::take(map);
    for (key, mut v) in old {
        rewrite_ids(&mut v, to);
        map.insert(to(&key).unwrap_or(key), v);
    }
}

/// The ids in a file named by [`any_shared_id`] (alone or inside a sensor's name),
/// as this PC's devices (`here`) are named; one this PC has no device for stays as
/// it is.
fn ids_found_here(file: &mut Map<String, Value>, here: &[String]) {
    let pairs: Vec<(String, String)> = here.iter().filter_map(|id| any_shared_id(id).map(|s| (s, id.clone()))).collect();
    if pairs.is_empty() {
        return;
    }
    rewrite_map(file, &|text: &str| if text.contains(":#") { swap_ids(text, &pairs) } else { None });
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// `attachment; filename="Game.candela-profile.json"; filename*=UTF-8''…`: a plain
/// name every browser reads, and the exact one for those that read `filename*`.
pub(crate) fn disposition(name: &str, ending: &str) -> String {
    let plain: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || " -_.()".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    let plain = plain.trim().trim_matches('.');
    let plain = if plain.is_empty() { "candela" } else { plain };
    let exact: String = format!("{name}.{ending}")
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                char::from(b).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect();
    format!("attachment; filename=\"{plain}.{ending}\"; filename*=UTF-8''{exact}")
}

/// What a format 2 file sets besides the scene, read and checked on its own (the
/// shape of each part; whether it fits this PC comes later).
#[derive(Default)]
struct Extras {
    fans: ProfileFans,
    curves: Vec<FanCurve>,
    gpu: BTreeMap<String, String>,
    rules: Vec<AutoProfileRule>,
    /// Device id → name, and `gpu/preset` → preset name, from the file.
    devices: BTreeMap<String, String>,
    presets: BTreeMap<String, String>,
}

impl Extras {
    fn is_empty(&self) -> bool {
        self.fans.is_empty() && self.gpu.is_empty() && self.rules.is_empty()
    }
}

fn part<T: serde::de::DeserializeOwned + Serialize + Default>(file: &mut Map<String, Value>, key: &str) -> Result<T, ApiError> {
    match file.remove(key) {
        None | Some(Value::Null) => Ok(T::default()),
        Some(v) => parse_checked(v).map_err(|ApiError(status, why)| ApiError(status, format!("{key}: {why}"))),
    }
}

fn read_extras(file: &mut Map<String, Value>, profile: &str) -> Result<Extras, ApiError> {
    let fans: ProfileFans = part(file, "fans")?;
    for (device, channels) in &fans {
        for (channel, fields) in channels {
            let at = format!("fans: {device}/{channel}");
            if let Some(key) = fields.keys().find(|k| !FAN_FIELDS.contains(&k.as_str())) {
                return Err(ApiError::bad(format!("{at}: a profile sets {}, not {key:?}", FAN_FIELDS.join(", "))));
            }
            if !fields.get("mode").is_some_and(Value::is_string) {
                return Err(ApiError::bad(format!("{at}: mode is missing")));
            }
            crate::fans::FanConfig::default()
                .patched(fields)
                .map_err(|e| ApiError::bad(format!("{at}: {e}")))?;
        }
    }
    let curves: Vec<FanCurve> = part(file, "fan_curves")?;
    if curves.len() > crate::fans::MAX_CURVES {
        return Err(ApiError::bad(format!("fan_curves: at most {}", crate::fans::MAX_CURVES)));
    }
    let mut seen = BTreeSet::new();
    let mut checked = Vec::with_capacity(curves.len());
    for c in curves {
        if !seen.insert(c.id.clone()) {
            return Err(ApiError::bad(format!("fan_curves: two curves have the id {:?}", c.id)));
        }
        let at = format!("fan_curves: {:?}", c.name);
        checked.push(c.normalize().map_err(|e| ApiError::bad(format!("{at}: {e}")))?);
    }
    let gpu: BTreeMap<String, String> = part(file, "gpu")?;
    let mut rules: Vec<AutoProfileRule> = part(file, "auto_profiles")?;
    rules.append(&mut part(file, NEWER_RULES)?);
    if rules.len() > MAX_RULES {
        return Err(ApiError::bad(format!("auto_profiles: at most {MAX_RULES} rules")));
    }
    // The rules switch to the profile the file makes, whatever name they had.
    for r in &mut rules {
        r.profile = profile.to_string();
    }
    candela_games::check_auto_profiles(&rules).map_err(|e| ApiError::bad(format!("auto_profiles: {e}")))?;
    let names = file.remove("names").unwrap_or(Value::Null);
    let strings = |key: &str| -> BTreeMap<String, String> {
        names
            .get(key)
            .and_then(Value::as_object)
            .map(|m| {
                m.iter()
                    .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.chars().take(128).collect())))
                    .take(256)
                    .collect()
            })
            .unwrap_or_default()
    };
    Ok(Extras {
        fans,
        curves: checked,
        gpu,
        rules,
        devices: strings("devices"),
        presets: strings("gpu_presets"),
    })
}

/// What an import took from the file.
#[derive(Default, Serialize)]
struct Took {
    /// The scene (always, once the import is done).
    lighting: bool,
    /// Fan channels set (this PC's and those kept for when they're there).
    fan_channels: usize,
    /// Shared fan curves added.
    fan_curves: usize,
    /// Graphics cards given a preset.
    gpu: usize,
    /// Auto-profile rules added.
    auto_rules: usize,
    /// Fan settings run carefully until they are kept on the Cooling page.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    fans_unkept: bool,
}

/// A part the import didn't apply, or kept without this PC having it.
#[derive(Serialize)]
struct NotHere {
    /// `device` (lighting for it is kept), `fan_channel` (kept), `gpu_preset`
    /// (left out).
    kind: &'static str,
    id: String,
    /// A name for people, from the file.
    name: String,
}

/// A part left out, with why.
#[derive(Serialize)]
struct Skipped {
    /// `fans`, `fan_channel`, `fan_curve`, `gpu`, `auto_rules`.
    what: &'static str,
    id: String,
    why: String,
}

/// The fan channels, curves and GPU presets of `extras` that this PC takes: the
/// settings the profile gets, the curves to add, and what was kept or left out.
struct Fitted {
    settings: ProfileSettings,
    new_curves: Vec<FanCurve>,
    absent: Vec<NotHere>,
    skipped: Vec<Skipped>,
}

/// Fits the file's settings to this PC. Shared curves come along as they are
/// when the id is free, or under a new id when this PC has another curve with
/// that id or a channel or profile here still names it (a curve since deleted);
/// one this PC has as it is in the file is reused.
fn fit(state: &AppState, extras: &Extras) -> Fitted {
    let present = crate::fans::profiles::present(state);
    let (mut curves, presets, named) = {
        let cfg = lock(&state.config);
        let named = crate::fans::named_curves(&serde_json::to_value(&*cfg).unwrap_or_default());
        (cfg.fan_curves.clone(), cfg.gpu.presets.clone(), named)
    };
    let mut new_curves = Vec::new();
    let mut map: BTreeMap<&str, Option<String>> = BTreeMap::new();
    let mut skipped = Vec::new();
    for c in &extras.curves {
        let used = extras.fans.values().flat_map(|m| m.values()).any(|f| fan_curves(f).any(|id| id == c.id));
        if !used {
            continue;
        }
        let same = |x: &FanCurve| FanCurve { id: c.id.clone(), ..x.clone() } == *c;
        let to = if let Some(x) = curves.iter().find(|x| x.id == c.id && same(x)) {
            Some(x.id.clone())
        } else if let Some(x) = curves.iter().find(|x| same(x)) {
            Some(x.id.clone())
        } else if curves.len() >= crate::fans::MAX_CURVES {
            skipped.push(Skipped {
                what: "fan_curve",
                id: c.name.clone(),
                why: format!("Candela keeps at most {} fan curves", crate::fans::MAX_CURVES),
            });
            None
        } else {
            let taken = curves.iter().any(|x| x.id == c.id) || named.contains(&c.id);
            let id = if taken { crate::fans::new_curve_id(&curves, &named) } else { c.id.clone() };
            let added = FanCurve { id: id.clone(), ..c.clone() };
            curves.push(added.clone());
            new_curves.push(added);
            Some(id)
        };
        map.insert(c.id.as_str(), to);
    }

    let mut settings = ProfileSettings::default();
    let mut absent = Vec::new();
    let name_of = |id: &str| extras.devices.get(id).cloned().unwrap_or_default();
    for (device, channels) in &extras.fans {
        for (channel, fields) in channels {
            let mut fields = fields.clone();
            let at = format!("{device}/{channel}");
            // (One that isn't in the file must be one of this PC's.)
            if fan_curves(&fields).any(|id| map.get(id) == Some(&None)) {
                skipped.push(Skipped { what: "fan_channel", id: at, why: "its fan curve wasn't added".into() });
                continue;
            }
            let here = |v: &mut Value| {
                if let Some(id) = v.as_str().and_then(|id| map.get(id).cloned().flatten()) {
                    *v = Value::String(id);
                }
            };
            if let Some(v) = fields.get_mut("curve") {
                here(v);
            }
            fields.get_mut("curves").and_then(Value::as_array_mut).into_iter().flatten().for_each(here);
            if !present.contains(&(device.clone(), channel.clone())) {
                // Kept for when the device is there, like the scene's devices.
                absent.push(NotHere { kind: "fan_channel", id: at, name: name_of(device) });
                settings.fans.entry(device.clone()).or_default().insert(channel.clone(), fields);
                continue;
            }
            let one: ProfileFans = BTreeMap::from([(device.clone(), BTreeMap::from([(channel.clone(), fields.clone())]))]);
            match crate::fans::profiles::check_with(state, &one, &BTreeMap::new(), &curves) {
                Ok(()) => {
                    settings.fans.entry(device.clone()).or_default().insert(channel.clone(), fields);
                }
                Err(PutError::NotFound(why) | PutError::Invalid(why) | PutError::NeedsAdmin(why)) => {
                    skipped.push(Skipped { what: "fan_channel", id: at, why });
                }
            }
        }
    }
    // A curve no channel took after all isn't added.
    new_curves.retain(|c| {
        settings.fans.values().flat_map(|m| m.values()).any(|f| fan_curves(f).any(|id| id == c.id))
    });

    for (gpu, preset) in &extras.gpu {
        let known = preset == candela_gpu::presets::DEFAULT_ID
            || presets.get(gpu).is_some_and(|l| l.iter().any(|p| p.id == *preset));
        if known {
            settings.gpu.insert(gpu.clone(), preset.clone());
        } else {
            let name = extras.presets.get(&format!("{gpu}/{preset}")).cloned().unwrap_or_else(|| preset.clone());
            absent.push(NotHere { kind: "gpu_preset", id: gpu.clone(), name });
        }
    }
    Fitted { settings, new_curves, absent, skipped }
}

/// `POST /api/profiles/import` with an exported file, plus `"replace": true` to
/// replace a profile of the same name: checked like `PUT /api/profiles/{name}`, then
/// saved under the file's `name` (edit it to import under another). 409 when that
/// profile exists and `replace` isn't set. The route is `/api/profiles/{name}`'s, so
/// a profile named "import" can still be read and changed.
///
/// Answers `{"ok", "name", "replaced", "format", "took": {...}, "absent": [...],
/// "skipped": [...]}`: what came in, the hardware named that this PC doesn't have,
/// and what was left out with why.
pub(super) async fn import(
    State(s): St,
    peer: Option<Peer>,
    Path(action): Path<String>,
    ApiJson(file): ApiJson<Map<String, Value>>,
) -> ApiResult {
    if action != "import" {
        return Err(ApiError(
            StatusCode::METHOD_NOT_ALLOWED,
            format!("POST is for /api/profiles/import; PUT /api/profiles/{action} saves a profile"),
        ));
    }
    let this_pc = from_this_pc(peer).is_ok();
    super::one_at_a_time(move || read(&s, this_pc, file)).await
}

fn read(s: &Arc<AppState>, this_pc: bool, mut file: Map<String, Value>) -> ApiResult {
    if file.get("kind").and_then(Value::as_str) != Some(KIND) {
        return Err(ApiError::bad(format!(
            "not a Candela profile file (\"kind\" must be \"{KIND}\")"
        )));
    }
    let format = match file.get("format").and_then(Value::as_u64) {
        Some(format) if format <= FORMAT => format,
        Some(format) => {
            return Err(ApiError::bad(format!(
                "a newer version of Candela made this file (profile format {format}): update Candela to import it"
            )));
        }
        None => return Err(ApiError::bad("the file's format is missing")),
    };
    let name = file
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default()
        .to_string();
    if name.is_empty() || name.chars().count() > 64 {
        return Err(ApiError::bad(
            "the profile's name must be 1 to 64 characters",
        ));
    }
    let here: Vec<String> = {
        let mut ids: Vec<String> = s.devices.snapshot().into_iter().map(|d| d.info.id).collect();
        ids.extend(lock(&s.config).devices.keys().cloned());
        ids
    };
    ids_found_here(&mut file, &here);
    let replace = match file.get("replace") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err(ApiError::bad("replace must be true or false")),
    };
    let scene = file
        .remove("scene")
        .ok_or_else(|| ApiError::bad("the file holds no scene"))?;
    let scene: SceneSpec = parse_checked(scene)
        .map_err(|ApiError(status, why)| ApiError(status, format!("scene: {why}")))?;
    scene.check_limits().map_err(|e| ApiError::bad(format!("scene: {e}")))?;
    scene.prepare();
    // Every layer must build, as for a profile saved from the website.
    candela_core::Engine::new()
        .set_scene(scene.clone())
        .map_err(|e| ApiError::bad(format!("scene: {e}")))?;
    // Format 1 holds the scene only, and leaves the profile's other settings alone.
    let extras = if format >= 2 { Some(read_extras(&mut file, &name)?) } else { None };
    store(s, name, scene, extras, replace, this_pc, format)
}

fn store(
    s: &Arc<AppState>,
    name: String,
    scene: SceneSpec,
    extras: Option<Extras>,
    replace: bool,
    this_pc: bool,
    format: u64,
) -> ApiResult {
    let mut skipped = Vec::new();
    let mut absent: Vec<NotHere> = Vec::new();
    let names = extras.as_ref().map(|e| e.devices.clone()).unwrap_or_default();
    // Lighting for a device this PC doesn't have is kept for when it's there.
    let snaps = s.devices.snapshot();
    for id in scene.devices.keys() {
        if !snaps.iter().any(|d| d.info.id == *id) && !lock(&s.config).devices.contains_key(id) {
            absent.push(NotHere { kind: "device", id: id.clone(), name: names.get(id).cloned().unwrap_or_default() });
        }
    }
    let extras = match extras {
        Some(e) if !this_pc => {
            if !e.is_empty() {
                skipped.push(Skipped {
                    what: "fans",
                    id: String::new(),
                    why: "fans, graphics cards and auto-profile rules change only from the PC Candela runs on".into(),
                });
            }
            None
        }
        e => e,
    };
    let fitted = extras.as_ref().map(|e| fit(s, e));
    let mut took = Took { lighting: true, ..Took::default() };
    let replaced = {
        let ps = lock(&s.profile);
        let mut cfg = lock(&s.config);
        let exists = cfg.profiles.contains_key(&name);
        if exists && !replace {
            return Err(ApiError(
                StatusCode::CONFLICT,
                format!("a profile named {name:?} exists: send \"replace\": true to replace it"),
            ));
        }
        if ps.active == name {
            lock(&s.engine)
                .set_scene(scene.clone())
                .map_err(ApiError::bad)?;
        }
        cfg.profiles.insert(name.clone(), scene);
        if let (Some(extras), Some(fitted)) = (&extras, fitted) {
            let before = cfg.clone();
            took.fan_channels = fitted.settings.fans.values().map(BTreeMap::len).sum();
            took.gpu = fitted.settings.gpu.len();
            took.fan_curves = fitted.new_curves.len();
            cfg.fan_curves.extend(fitted.new_curves);
            // A file has no monitors and no mice: the profile it replaces keeps what it
            // sets on them.
            let ProfileSettings { displays, devices, .. } = cfg.profile_settings.remove(&name).unwrap_or_default();
            let settings = ProfileSettings { displays, devices, ..fitted.settings };
            if !settings.is_empty() {
                cfg.profile_settings.insert(name.clone(), settings);
            }
            // What this PC didn't have runs carefully until it is kept here.
            crate::fans::unkept::mark(&mut cfg, &[&before]);
            took.fans_unkept = crate::fans::unkept::any(&cfg) && took.fan_channels > 0;
            for r in &extras.rules {
                if !cfg.games.auto_profiles.contains(r) {
                    cfg.games.auto_profiles.push(r.clone());
                    took.auto_rules += 1;
                }
            }
            absent.extend(fitted.absent);
            skipped.extend(fitted.skipped);
        }
        exists
    };
    s.save_config();
    if extras.is_some() {
        if s.active_profile() == name {
            crate::fans::tick(s);
            crate::gpu::profile::changed(s);
            s.displays.changed();
            crate::profile_devices::changed(s);
        }
        if took.auto_rules > 0 {
            crate::profiles::spawn(Arc::clone(s));
        }
    }
    tracing::info!(
        "profile {name:?} imported{}",
        if replaced {
            ", replacing the one there was"
        } else {
            ""
        }
    );
    Ok(Json(json!({
        "ok": true,
        "name": name,
        "replaced": replaced,
        "format": format,
        "took": took,
        "absent": absent,
        "skipped": skipped,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A USB device's serial number or port never goes into a file; an import
    /// finds the device by its hash, and other ids stay as they are.
    #[test]
    fn a_file_names_usb_devices_without_their_serial_number() {
        let id = "corsair_commander_pro:1b1c:0c10:0E1234567";
        let shared = shared_id(id).unwrap();
        assert!(shared.starts_with("corsair_commander_pro:1b1c:0c10:#") && !shared.contains("1234567"), "{shared}");
        assert_eq!(shared_id(&shared), None, "named so already");
        let port = shared_id("lianli_uni_hub:0cf2:a102:usb-0000:00:14.0-4.2:1.1").unwrap();
        assert!(!port.contains("usb-"), "{port}");
        for other in ["virtual:hub", "nvml:GPU-1234", "demo:gpu0", "x:zzzz:0c10:1"] {
            assert_eq!(shared_id(other), None, "{other}");
        }
        let sensor = format!("sensor:{id}/coolant");
        let mut file = json!({
            "scene": { "devices": { id: {} } }, "fans": { id: {} }, "names": { "devices": { id: "Front" } },
            "fan_curves": [{ "sensors": [sensor, "cpu.temp"] }],
        });
        rewrite_ids(&mut file, &text_for_sharing);
        assert!(!file.to_string().contains("0E1234567"), "{file}");
        assert_eq!(file["fan_curves"][0]["sensors"][0], format!("sensor:{shared}/coolant"));
        assert_eq!(file["fan_curves"][0]["sensors"][1], "cpu.temp");
        let Value::Object(mut map) = file else { unreachable!() };
        ids_found_here(&mut map, &["virtual:hub".into(), id.into()]);
        assert_eq!(map["scene"]["devices"].as_object().unwrap().keys().collect::<Vec<_>>(), [id]);
        assert_eq!(map["names"]["devices"][id], "Front");
        assert_eq!(map["fan_curves"][0]["sensors"][0], sensor);
        // Elsewhere the hash stays; an older file's whole id comes in as it is.
        let mut elsewhere = json!({ "fans": { shared.clone(): {} } }).as_object().unwrap().clone();
        ids_found_here(&mut elsewhere, &["corsair_commander_pro:1b1c:0c10:OTHER".into()]);
        assert!(elsewhere["fans"].get(&shared).is_some());
        // An id of another shape, with a serial number but no USB ids.
        let stick = "virpil_vpc:3344:SN998877";
        let hidden = any_shared_id(stick).unwrap();
        assert!(!hidden.contains("998877") && hidden.starts_with("virpil_vpc:"), "{hidden}");
        assert_eq!(any_shared_id("virtual:hub"), None);
        let pairs = [(stick.to_string(), hidden.clone())];
        assert_eq!(swap_ids(&format!("sensor:{stick}/axis"), &pairs), Some(format!("sensor:{hidden}/axis")));
        assert_eq!(swap_ids(&format!("{stick}0"), &pairs), None, "only the whole id");
        assert_eq!(swap_ids(&format!("sensor:candela/{stick}/rate"), &pairs), Some(format!("sensor:candela/{hidden}/rate")));
        let mut back = json!({ "fans": { hidden.clone(): {} } }).as_object().unwrap().clone();
        ids_found_here(&mut back, &[stick.into()]);
        assert!(back["fans"].get(stick).is_some(), "{back:?}");
        let mut old = json!({ "fans": { id: {} } }).as_object().unwrap().clone();
        ids_found_here(&mut old, &[id.into()]);
        assert!(old["fans"].get(id).is_some());
    }

    #[test]
    fn download_names_are_plain_and_exact() {
        assert_eq!(
            disposition("Game", "candela-profile.json"),
            "attachment; filename=\"Game.candela-profile.json\"; filename*=UTF-8''Game.candela-profile.json"
        );
        assert_eq!(
            disposition("Nuit \"étoilée\"/2", "candela-profile.json"),
            "attachment; filename=\"Nuit __toil_e__2.candela-profile.json\"; \
             filename*=UTF-8''Nuit%20%22%C3%A9toil%C3%A9e%22%2F2.candela-profile.json"
        );
        assert!(disposition("..", "candela-profile.json").contains("filename=\"candela.candela-profile.json\""));
    }
}
