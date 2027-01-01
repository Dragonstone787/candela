//! Packs (`.candela-pack`): screen layouts with the pictures they draw, lighting looks,
//! games' effects and reactions, animations and areas, in one file to send to somebody.
//! See `docs/develop/api/packs.md`.
//!
//! A pack is a zip archive with `pack.json` (its name, who made it, the layouts, looks,
//! games, animations and areas) and `pictures/<id>.png`, `.jpg` or `.gif`, every picture
//! a layout draws. One with games, animations or areas is of format 2, which versions
//! before them refuse; one without stays 1. Reading goes through the theme packages' reader (`themes/package.rs`: the
//! directory checked first, at most 100 MB unpacked, links refused); nothing is
//! unpacked to disk. `signature.json` shows whether anything was changed since
//! ([`signature`]); a pack that was isn't added. A picture is kept as an upload is:
//! decoded, checked and encoded again, under an id of its own, which the layout then
//! names.
//!
//! What belongs to one PC stays out: a value that follows one exact sensor goes out
//! under its common name (`gpu.temp`) where it has one, and else keeps its name only
//! when that says nothing but where the chip sits ([`only_a_place`]); the ids of devices,
//! which can hold a serial number, never go out. Looks, games, animations and areas come
//! without devices and sensors from the website (`web/js/lib/look-files.js`), on the way
//! out and in.
//!
//! - `POST /api/packs/export`: makes one.
//! - `POST /api/packs/read` with a pack: what it holds, with a picture of each screen.
//! - `POST /api/packs/add?screens=0,2` with it again: keeps those screens' pictures and
//!   adds the layouts to the user's own. The website adds the rest itself: looks
//!   (`PUT /api/lighting/library`), games into profiles, animations and areas
//!   (`PUT /api/lighting/animations`).
//! - `POST /api/lcd/layout/picture`: a picture of any layout.

pub mod signature;

use signature::{Known, Signed};

use crate::config::SavedScreenLayout;
use crate::lcd::pictures::{AddError, PictureInfo, kept_limits, valid_id};
use crate::state::{AppState, lock};
use crate::web::lcd::{MAX_LAYOUTS, tidy};
use crate::web::animations::{animation_problem, area_problem};
use crate::web::lighting::{LightingLibrary, Look, library_problem};
use crate::web::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc};
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine;
use candela_lcd::encode::{Subsampling, encode_jpeg};
use candela_lcd::picture::{self, ALBUM_ART, Picture};
use candela_lcd::render::defaults::{self, Suits};
use candela_core::scene::SceneSpec;
use candela_lcd::render::{Layout, LocalTime, Renderer, Values};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::io::{Cursor, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// What the file says it is.
const KIND: &str = "candela-pack";
/// The newest format this version reads and writes. A newer one is refused: this version
/// can't know what it means.
const FORMAT: u64 = 2;
/// The format of a pack of screens and looks alone, which versions before games,
/// animations and areas open too.
const FORMAT_FIRST: u64 = 1;
/// The largest pack, made or read.
pub const MAX_FILE: usize = 64 << 20;
const MAX_HEAD: u64 = 4 << 20;
const MAX_SCREENS: usize = 16;
const MAX_LOOKS: usize = 16;
const MAX_GAMES: usize = 16;
const MAX_ANIMATIONS: usize = 64;
const MAX_AREAS: usize = 64;
const MAX_PICTURES: usize = 64;
/// The longest name of a layout, in bytes (as `PUT /api/lcd/layouts` has it).
const MAX_NAME: usize = 64;
const MAX_AUTHOR: usize = 64;
/// The longer side of a screen's picture, in pixels.
const SHOWN: f32 = 480.0;

/// The most a screen's pictures may take decoded, in bytes, when a pack is looked at,
/// and those of all its screens together, one after the other. What doesn't fit isn't
/// drawn.
const MAX_DECODED: usize = 256 << 20;
const MAX_DECODED_ALL: usize = 768 << 20;

/// One pack at a time: its pictures take memory while it is looked at, and the limits
/// of what Candela keeps count what is there.
static OPENING: Mutex<()> = Mutex::new(());

pub fn routes() -> Router<Arc<AppState>> {
    let file = DefaultBodyLimit::max(MAX_FILE + (1 << 20));
    let layouts = DefaultBodyLimit::max(MAX_HEAD as usize);
    Router::new()
        .route("/api/packs/export", post(export).layer(layouts))
        .route("/api/packs/common_names", get(common))
        .route("/api/packs/read", post(read).layer(file))
        .route("/api/packs/add", post(add).layer(file))
        .route("/api/lcd/layout/picture", post(layout_picture))
}

/// A layout in a pack.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Screen {
    name: String,
    suits: Suits,
    /// The size of the screen it was made on, for a picture in its proportions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    size: Option<[u32; 2]>,
    layout: Layout,
}

/// A game's effects and reactions in a pack, as the website took them from a profile.
/// Kept as they were sent once they read, as looks are.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Game {
    name: String,
    /// The game's id (`cs2`, `icue_farcry6`).
    game: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    effects: Vec<Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    reactions: Vec<Value>,
}

/// An animation under a name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct NamedAnimation {
    name: String,
    animation: Value,
}

/// An area under a name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct NamedArea {
    name: String,
    area: Value,
}

/// `pack.json` as it is written.
#[derive(Serialize)]
struct Head<'a> {
    kind: &'a str,
    format: u64,
    candela: &'a str,
    name: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    author: &'a str,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    screens: &'a [Screen],
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    looks: &'a [Look],
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    games: &'a [Game],
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    animations: &'a [NamedAnimation],
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    areas: &'a [NamedArea],
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    pictures: &'a [PictureName],
}

/// `pack.json` as it is read: what this version can't use of it is told one by one.
#[derive(Deserialize)]
struct HeadIn {
    #[serde(default)]
    candela: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    author: String,
    #[serde(default)]
    screens: Vec<Value>,
    #[serde(default)]
    looks: Vec<Value>,
    #[serde(default)]
    games: Vec<Value>,
    #[serde(default)]
    animations: Vec<Value>,
    #[serde(default)]
    areas: Vec<Value>,
    #[serde(default)]
    pictures: Vec<PictureName>,
}

/// What a picture of the pack is called.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct PictureName {
    id: String,
    #[serde(default)]
    name: String,
}

/* ───────────────────────── Making one ───────────────────────── */

#[derive(Deserialize)]
struct ExportBody {
    name: String,
    #[serde(default)]
    author: String,
    #[serde(default)]
    screens: Vec<Value>,
    #[serde(default)]
    looks: Vec<Look>,
    #[serde(default)]
    games: Vec<Value>,
    #[serde(default)]
    animations: Vec<Value>,
    #[serde(default)]
    areas: Vec<Value>,
}

/// `POST /api/packs/export`: `{ "name", "author", "screens": [{ "name", "suits", "size",
/// "layout" }], "looks": [{ "name", "scene" }], "games": [{ "name", "game", "effects",
/// "reactions" }], "animations": [{ "name", "animation" }], "areas": [{ "name", "area" }] }`
/// as a pack to download. Only from this PC, whose key signs it.
async fn export(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<ExportBody>) -> Result<Response, ApiError> {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    let (name, file, code) = blocking(move || make(&st, body)).await?.map_err(ApiError::bad)?;
    let headers = [
        (header::HeaderName::from_static("x-candela-signature"), code),
        (header::CONTENT_TYPE, "application/zip".to_string()),
        (header::CONTENT_DISPOSITION, crate::web::profile_files::disposition(&name, "candela-pack")),
        (header::CACHE_CONTROL, "no-store".to_string()),
    ];
    Ok((headers, file).into_response())
}

/// `GET /api/packs/common_names`: `{"names": {"<sensor id>": "gpu.temp"}}`, the common
/// name each sensor goes out under in a pack or a look sent to another PC (one that
/// alone gives that name). A sensor not listed is of this PC only.
async fn common(State(s): St) -> ApiResult {
    let names = blocking(move || common_names(&s)).await?;
    Ok(Json(json!({ "names": names })))
}

/// The first `max` characters of `text` in one line, trimmed.
fn line(text: &str, max: usize) -> String {
    let clean: String = text.chars().filter(|c| !c.is_control()).collect();
    clean.trim().chars().take(max).collect::<String>().trim_end().to_string()
}

/// The pack with its name and the code of its signature.
fn make(state: &AppState, body: ExportBody) -> Result<(String, Vec<u8>, String), String> {
    let name = line(&body.name, MAX_NAME);
    if name.is_empty() {
        return Err("give the pack a name".into());
    }
    let lighting = body.games.len() + body.animations.len() + body.areas.len();
    if body.screens.is_empty() && body.looks.is_empty() && lighting == 0 {
        return Err("choose a screen, a look, a game, an animation or an area".into());
    }
    if body.screens.len() > MAX_SCREENS || body.looks.len() > MAX_LOOKS {
        return Err(format!("at most {MAX_SCREENS} screens and {MAX_LOOKS} looks go into a pack"));
    }
    if body.games.len() > MAX_GAMES || body.animations.len() > MAX_ANIMATIONS || body.areas.len() > MAX_AREAS {
        return Err(format!("at most {MAX_GAMES} games, {MAX_ANIMATIONS} animations and {MAX_AREAS} areas go into a pack"));
    }
    let common = common_names(state);
    let mut screens = Vec::new();
    for v in &body.screens {
        let mut s = screen_of(v)?;
        s.layout.rebind(|signal| for_others(signal, &common));
        screens.push(s);
    }
    if let Some(why) = library_problem(&LightingLibrary { looks: body.looks.clone(), ..Default::default() }) {
        return Err(why);
    }
    let games = body.games.iter().map(game_of).collect::<Result<Vec<_>, _>>()?;
    let animations = body.animations.iter().map(animation_of).collect::<Result<Vec<_>, _>>()?;
    let areas = body.areas.iter().map(area_of).collect::<Result<Vec<_>, _>>()?;

    // The pictures the layouts draw. One that isn't kept any more shows nothing on this
    // PC either.
    let (mut names, mut pictures, mut total) = (Vec::new(), Vec::new(), 0);
    for id in screens.iter().flat_map(|s| s.layout.image_names()) {
        if id == ALBUM_ART || names.iter().any(|p: &PictureName| p.id == id) {
            continue;
        }
        let Some((info, (format, bytes))) = state.pictures.get(id).zip(state.pictures.file(id)) else {
            continue;
        };
        total += bytes.len();
        if names.len() == MAX_PICTURES {
            return Err(format!("at most {MAX_PICTURES} pictures go into a pack"));
        }
        names.push(PictureName { id: id.to_string(), name: info.name });
        pictures.push((format!("pictures/{id}.{}", format.extension()), bytes));
    }
    if total + (1 << 20) > MAX_FILE {
        return Err(format!(
            "the pictures take {} MB together, and a pack holds {} MB at most: leave out a screen",
            total.div_ceil(1 << 20),
            (MAX_FILE >> 20) - 1
        ));
    }
    let format = if lighting == 0 { FORMAT_FIRST } else { FORMAT };
    let head = Head {
        kind: KIND,
        format,
        candela: env!("CARGO_PKG_VERSION"),
        name: &name,
        author: &line(&body.author, MAX_AUTHOR),
        screens: &screens,
        looks: &body.looks,
        games: &games,
        animations: &animations,
        areas: &areas,
        pictures: &names,
    };
    let text = serde_json::to_vec_pretty(&head).map_err(|e| e.to_string())?;
    // What is larger than that, no Candela opens.
    if text.len() as u64 > MAX_HEAD {
        return Err(format!("this is too much for one pack: without its pictures one may be {} MB", MAX_HEAD >> 20));
    }
    let mut files = vec![("pack.json".to_string(), text)];
    files.extend(pictures);
    let (signature, code) = signature::sign(state, &files.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect::<Vec<_>>(), format)?;
    files.push((signature::FILE.into(), signature));
    let file = zip(&files)?;
    tracing::info!(
        "packs: exported {name:?}: {} screens, {} pictures, {} looks, {} games, {} animations, {} areas",
        screens.len(),
        names.len(),
        body.looks.len(),
        games.len(),
        animations.len(),
        areas.len()
    );
    Ok((name, file, code))
}

fn zip(files: &[(String, Vec<u8>)]) -> Result<Vec<u8>, String> {
    use zip::CompressionMethod::{Deflated, Stored};
    let opts = zip::write::SimpleFileOptions::default().unix_permissions(0o600);
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in files {
        // Pictures are compressed already.
        let how = if name.starts_with("pictures/") { Stored } else { Deflated };
        z.start_file(name.as_str(), opts.compression_method(how)).map_err(|e| e.to_string())?;
        z.write_all(bytes).map_err(|e| e.to_string())?;
    }
    Ok(z.finish().map_err(|e| e.to_string())?.into_inner())
}

/// A layout of a pack, checked.
fn screen_of(v: &Value) -> Result<Screen, String> {
    let name = line(v.get("name").and_then(Value::as_str).unwrap_or_default(), MAX_NAME);
    if name.is_empty() {
        return Err("a screen in it has no name".into());
    }
    let say = |e: String| format!("the screen “{name}”: {e}");
    let suits = serde_json::from_value(v.get("suits").cloned().unwrap_or_default()).map_err(|e| say(e.to_string()))?;
    let (_, layout) = crate::lcd::resolve_layout(v.get("layout").unwrap_or(&Value::Null)).map_err(say)?;
    Ok(Screen { suits, size: size_of(v.get("size")), layout, name })
}

/// The name of an item of a pack, in one line.
fn name_of(v: &Value) -> String {
    line(v.get("name").and_then(Value::as_str).unwrap_or_default(), MAX_NAME)
}

/// Whether `id` can be a game's id: small letters, digits and `_`, `-` or `.`.
fn game_id(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_-.".contains(&b))
}

/// A game of a pack, checked: its effects and reactions as a scene would hold them.
fn game_of(v: &Value) -> Result<Game, String> {
    let name = name_of(v);
    if name.is_empty() {
        return Err("a game in it has no name".into());
    }
    let say = |e: String| format!("the game “{name}”: {e}");
    let game = v.get("game").and_then(Value::as_str).unwrap_or_default();
    if !game_id(game) {
        return Err(say(format!("“{}” is no game's id", line(game, MAX_NAME))));
    }
    let list = |key: &str| match v.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => Ok(items.clone()),
        Some(_) => Err(say(format!("its {key} aren't a list"))),
    };
    let (effects, reactions) = (list("effects")?, list("reactions")?);
    if effects.is_empty() && reactions.is_empty() {
        return Err(say("it has no effects and no reactions".into()));
    }
    let scene = json!({ "reactions": reactions, "game_effects": effects });
    let scene: SceneSpec = serde_json::from_value(scene).map_err(|e| say(format!("this version can't read it: {e}")))?;
    scene.validate().map_err(say)?;
    Ok(Game { name, game: game.to_string(), effects, reactions })
}

fn animation_of(v: &Value) -> Result<NamedAnimation, String> {
    let name = name_of(v);
    if name.is_empty() {
        return Err("an animation in it has no name".into());
    }
    let animation = v.get("animation").cloned().unwrap_or_default();
    match animation_problem(&animation) {
        Some(why) => Err(format!("the animation “{name}”: {why}")),
        None => Ok(NamedAnimation { name, animation }),
    }
}

fn area_of(v: &Value) -> Result<NamedArea, String> {
    let name = name_of(v);
    if name.is_empty() {
        return Err("an area in it has no name".into());
    }
    let area = v.get("area").cloned().unwrap_or_default();
    match area_problem(&area) {
        Some(why) => Err(format!("the area “{name}”: {why}")),
        None => Ok(NamedArea { name, area }),
    }
}

fn size_of(v: Option<&Value>) -> Option<[u32; 2]> {
    let size: [u32; 2] = serde_json::from_value(v?.clone()).ok()?;
    size.iter().all(|n| (16..=8192).contains(n)).then_some(size)
}

/// The common name (`gpu.temp`) of each sensor that alone gives it, by the sensor's id.
fn common_names(state: &AppState) -> HashMap<String, String> {
    let from: BTreeMap<String, Vec<String>> = crate::sensor_parts::View::now(state).from.into_iter().collect();
    let mut out = HashMap::new();
    for (name, ids) in from {
        if let [id] = &ids[..]
            && !candela_sensors::is_worked_out(&name)
        {
            out.entry(id.clone()).or_insert(name);
        }
    }
    out
}

/// What `signal` is called in a pack, when that differs. A sensor whose name says more
/// than its place keeps the last part of it, what is measured: other PCs show it as a
/// value they don't have, and one can tell what it was.
fn for_others(signal: &str, common: &HashMap<String, String>) -> Option<String> {
    let id = signal.strip_prefix("sensor:")?;
    if let Some(name) = common.get(id) {
        return Some(name.clone());
    }
    (!only_a_place(id)).then(|| format!("sensor:own/{}", id.rsplit('/').next().unwrap_or_default()))
}

/// Whether a sensor's id says nothing but where its chip sits (`nvml/pci-1-0-0/hotspot`),
/// the same on every PC built alike. Others can hold a serial number (`wireview/…`, a
/// device's id, a USB device under `hwmon`), a hash of one (`drive/…`), a card's UUID or
/// a network adapter's id.
fn only_a_place(id: &str) -> bool {
    let mut parts = id.split('/');
    let (source, chip) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
    let number = |s: &str| !s.is_empty() && s.len() <= 5 && s.bytes().all(|b| b.is_ascii_digit());
    match source {
        "system" | "powercap" | "pawnio" | "superio" | "hwinfo" => true,
        "nvml" | "d3dkmt" | "adl" | "asus_power" => chip.strip_prefix("pci-").is_some_and(|at| at.split('-').all(number)),
        // `nct6799-isa-0290`: the chip, its bus and where on it.
        "hwmon" => {
            let bus = |s: &&str| matches!(*s, "pci" | "isa" | "i2c" | "acpi" | "scsi" | "virtual" | "hid" | "usb");
            chip.split('-').find(bus).is_some_and(|bus| !matches!(bus, "hid" | "usb"))
        }
        // LibreHardwareMonitor's `gpu-nvidia/0/temperature/0` and `lpc/nct6799d/0/…`.
        "lhm" => match chip {
            "lpc" => true,
            "amdcpu" | "intelcpu" | "gpu-nvidia" | "gpu-amd" | "gpu-intel" | "gpu-intel-integrated" | "nvme" | "ssd" | "hdd" => {
                parts.next().is_some_and(number)
            }
            _ => false,
        },
        _ => false,
    }
}

/* ───────────────────────── Reading one ───────────────────────── */

/// An opened pack.
struct Pack {
    candela: String,
    name: String,
    author: String,
    /// Each screen, or its name and why this version can't use it.
    screens: Vec<Result<Screen, (String, String)>>,
    /// Each look with why this version can't use it.
    looks: Vec<(Look, Option<String>)>,
    /// Each game, or its name, id and why this version can't use it.
    games: Vec<Result<Game, (String, String, String)>>,
    /// Each animation and area, or its name and why this version can't use it.
    animations: Vec<Result<NamedAnimation, (String, String)>>,
    areas: Vec<Result<NamedArea, (String, String)>>,
    signed: Signed,
    /// The pictures the screens draw, by the id the pack has them under.
    pictures: HashMap<String, (String, Vec<u8>)>,
}

fn open(bytes: Vec<u8>) -> Result<Pack, String> {
    let not_ours = "not a Candela pack";
    if bytes.len() > MAX_FILE {
        return Err(format!("the file is larger than {} MB", MAX_FILE >> 20));
    }
    let mut package = crate::themes::package::Package::open(bytes).map_err(|e| e.replace("package", "file"))?;
    if !package.has("pack.json") {
        return Err(not_ours.into());
    }
    let text = package.read_text("pack.json", MAX_HEAD, "pack.json")?;
    let head: Value = serde_json::from_str(&text).map_err(|e| format!("pack.json: {e}"))?;
    if head.get("kind").and_then(Value::as_str) != Some(KIND) {
        return Err(not_ours.into());
    }
    let format = match head.get("format").and_then(Value::as_u64) {
        Some(f) if f <= FORMAT => f,
        Some(_) => return Err("a newer version of Candela made this pack: update Candela to open it".into()),
        None => return Err(not_ours.into()),
    };
    // The signature covers the format too: a pack can't pass for one of another.
    let signed = signature::check(&mut package, kept_limits().max_bytes as u64, format)?;
    let head: HeadIn = serde_json::from_value(head).map_err(|e| format!("pack.json: {e}"))?;
    let over = head.screens.len() > MAX_SCREENS || head.looks.len() > MAX_LOOKS || head.pictures.len() > MAX_PICTURES;
    if over || head.games.len() > MAX_GAMES || head.animations.len() > MAX_ANIMATIONS || head.areas.len() > MAX_AREAS {
        return Err("it holds more than a pack may".into());
    }
    let named = |v: &Value| line(v.get("name").and_then(Value::as_str).unwrap_or("?"), MAX_NAME);
    let screens: Vec<_> = head.screens.iter().map(|v| screen_of(v).map_err(|why| (named(v), why))).collect();
    let looks = head
        .looks
        .iter()
        .map(|v| {
            let look = Look { name: named(v), scene: v.get("scene").cloned().unwrap_or_default() };
            let problem = library_problem(&LightingLibrary { looks: vec![look.clone()], ..Default::default() });
            (look, problem)
        })
        .collect();
    let mut pictures = HashMap::new();
    let drawn: Vec<&str> = screens.iter().flatten().flat_map(|s: &Screen| s.layout.image_names()).collect();
    for p in head.pictures.iter().filter(|p| valid_id(&p.id) && drawn.contains(&p.id.as_str())) {
        let file = ["png", "jpg", "gif"].map(|e| format!("pictures/{}.{e}", p.id)).into_iter().find(|f| package.has(f));
        if let Some(file) = file {
            let name = if p.name.is_empty() { "Picture" } else { &p.name };
            let bytes = package.read(&file, kept_limits().max_bytes as u64, &format!("the picture {name}"))?;
            pictures.insert(p.id.clone(), (name.to_string(), bytes));
        }
    }
    let id = |v: &Value| line(v.get("game").and_then(Value::as_str).unwrap_or_default(), MAX_NAME);
    let games = head.games.iter().map(|v| game_of(v).map_err(|why| (named(v), id(v), why))).collect();
    let animations = head.animations.iter().map(|v| animation_of(v).map_err(|why| (named(v), why))).collect();
    let areas = head.areas.iter().map(|v| area_of(v).map_err(|why| (named(v), why))).collect();
    Ok(Pack {
        candela: line(&head.candela, 32),
        name: line(&head.name, MAX_NAME),
        author: line(&head.author, MAX_AUTHOR),
        screens,
        looks,
        games,
        animations,
        areas,
        signed,
        pictures,
    })
}

/// `POST /api/packs/read` with a pack: `{ "name", "author", "candela", "bytes",
/// "pictures", "screens": [{ "name", "suits", "picture", "missing" }], "looks": [{ "name",
/// "scene" }], "games": [{ "name", "game", "effects", "reactions" }], "animations":
/// [{ "name", "animation" }], "areas": [{ "name", "area" }] }`, or `"problem"` in place of
/// what one has when this version can't use it (a game keeps its `game`).
async fn read(State(s): St, peer: Option<Peer>, body: Bytes) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    blocking(move || {
        let bytes = body.len();
        let _one = lock(&OPENING);
        let pack = open(body.to_vec()).map_err(ApiError::bad)?;
        let decoded = Cell::new(0);
        // A screen's pictures, decoded for it and dropped with it.
        let drawn = |s: &Screen| {
            let most = (decoded.get() + MAX_DECODED).min(MAX_DECODED_ALL);
            shown(&st, &s.layout, s.suits, s.size, |id| {
                let (_, file) = pack.pictures.get(id).filter(|_| decoded.get() < most)?;
                let picture = picture::decode(file, &kept_limits()).ok()?;
                decoded.set(decoded.get() + picture.memory());
                (decoded.get() <= most).then(|| Arc::new(picture))
            })
        };
        let screens: Vec<Value> = pack
            .screens
            .iter()
            .map(|s| match s {
                Ok(s) => json!({
                    "name": s.name,
                    "suits": s.suits,
                    "picture": drawn(s).map(|jpeg| format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(jpeg))),
                    "missing": missing(&st, &s.layout).len(),
                }),
                Err((name, why)) => json!({ "name": name, "problem": why }),
            })
            .collect();
        let looks: Vec<Value> = pack
            .looks
            .iter()
            .map(|(l, problem)| match problem {
                None => json!({ "name": l.name, "scene": l.scene }),
                Some(why) => json!({ "name": l.name, "problem": why }),
            })
            .collect();
        let checked = |item: Result<Value, &(String, String)>| match item {
            Ok(v) => v,
            Err((name, why)) => json!({ "name": name, "problem": why }),
        };
        let games: Vec<Value> = pack
            .games
            .iter()
            .map(|g| match g {
                Ok(g) => json!(g),
                Err((name, id, why)) => json!({ "name": name, "game": id, "problem": why }),
            })
            .collect();
        let animations: Vec<Value> = pack.animations.iter().map(|a| checked(a.as_ref().map(|a| json!(a)))).collect();
        let areas: Vec<Value> = pack.areas.iter().map(|a| checked(a.as_ref().map(|a| json!(a)))).collect();
        Ok(Json(json!({
            "name": pack.name, "author": pack.author, "candela": pack.candela, "bytes": bytes,
            "pictures": pack.pictures.len(), "screens": screens, "looks": looks, "games": games,
            "animations": animations, "areas": areas, "signature": signature_view(&st, &pack),
        })))
    })
    .await?
}

/// What the pack's signature says: `{ "is": "none" }`, `{ "is": "changed" }`, or with
/// `code` and `author`: `own` (made on this PC), `known` (`author`: as their earlier pack
/// had it), `other` (somebody of this name had another key) or `new`.
fn signature_view(state: &AppState, pack: &Pack) -> Value {
    match &pack.signed {
        Signed::No => json!({ "is": "none" }),
        Signed::Changed => json!({ "is": "changed" }),
        Signed::By(key) => {
            let (is, author) = match signature::known(state, key, &pack.author) {
                Known::Own => ("own", pack.author.clone()),
                Known::Before(author) => ("known", author),
                Known::Renamed(author) => ("renamed", author),
                Known::OtherKey => ("other", pack.author.clone()),
                Known::New => ("new", pack.author.clone()),
            };
            json!({ "is": is, "code": signature::code(key), "author": author })
        }
    }
}

/// The readings the layout shows that this PC doesn't have (a game's or a song's values
/// come when it runs).
fn missing(state: &AppState, layout: &Layout) -> Vec<String> {
    let common: Vec<String> = candela_sensors::alias_catalog().into_iter().map(|d| d.name).collect();
    let bus = lock(&state.signals);
    let reading = |n: &String| n.starts_with("sensor:") || common.contains(n);
    layout.bindings().into_iter().filter(|n| reading(n) && bus.get(n).is_none()).collect()
}

/* ───────────────────────── Adding its screens ───────────────────────── */

#[derive(Deserialize)]
struct AddQuery {
    /// The screens to add, by their place in the pack, with commas between.
    #[serde(default)]
    screens: String,
}

/// `POST /api/packs/add?screens=0,2` with the pack: `{ "screens": [{ "name", "suits",
/// "layout" }] }`, the user's own layouts these are now, without those they had already.
/// Without `screens` it only remembers who made it, for a pack whose looks the website adds. Refused for a pack
/// changed after it was signed.
async fn add(State(s): St, peer: Option<Peer>, Query(q): Query<AddQuery>, body: Bytes) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    blocking(move || {
        let wanted: Vec<usize> = q
            .screens
            .split(',')
            .filter(|n| !n.trim().is_empty())
            .map(|n| n.trim().parse().map_err(|_| ApiError::bad(format!("{n:?} is no place in the pack"))))
            .collect::<Result<_, _>>()?;
        let pack = open(body.to_vec()).map_err(ApiError::bad)?;
        if pack.signed == Signed::Changed {
            return Err(ApiError::bad("this pack was changed after it was exported"));
        }
        let mut screens = Vec::new();
        for i in wanted {
            match pack.screens.get(i) {
                Some(Ok(s)) => screens.push(s.clone()),
                Some(Err((_, why))) => return Err(ApiError::bad(why.clone())),
                None => return Err(ApiError::bad(format!("the pack has no screen {i}"))),
            }
        }
        let added = if screens.is_empty() { Vec::new() } else { keep(&st, screens, &pack.pictures)? };
        if let Signed::By(key) = &pack.signed {
            signature::remember(&st, key, &pack.author);
        }
        Ok(Json(json!({ "screens": tidy(&added) })))
    })
    .await?
}

/// Keeps the screens' pictures and adds the layouts to the user's own: all or nothing.
/// The answer has those that weren't there already.
fn keep(state: &Arc<AppState>, screens: Vec<Screen>, pictures: &HashMap<String, (String, Vec<u8>)>) -> Result<Vec<SavedScreenLayout>, ApiError> {
    let _one = lock(&OPENING);
    let full = || ApiError::conflict(format!("Candela keeps at most {MAX_LAYOUTS} layouts: delete some first"));
    let mut kept: HashMap<String, PictureInfo> = HashMap::new();
    let mut new = Vec::new();
    let undo = |new: &[String]| {
        for id in new {
            let _ = state.pictures.remove(id);
        }
    };
    for id in screens.iter().flat_map(|s| s.layout.image_names()) {
        let Some((name, bytes)) = pictures.get(id).filter(|_| !kept.contains_key(id)) else {
            continue;
        };
        match state.pictures.add_once(name, bytes) {
            Ok((info, is_new)) => {
                if is_new {
                    new.push(info.id.clone());
                }
                kept.insert(id.to_string(), info);
            }
            Err(e) => {
                undo(&new);
                let text = format!("the picture {name}: {e}");
                return Err(match e {
                    AddError::Picture(_) => ApiError::bad(text),
                    AddError::Full(_) => ApiError::conflict(text),
                    AddError::Io(_) => ApiError::internal(text),
                });
            }
        }
    }
    let mut out = Vec::new();
    {
        let mut cfg = lock(&state.config);
        let mut all = cfg.screen_layouts.clone();
        for mut s in screens {
            s.layout.repicture(|id| kept.get(id).map(|p| p.id.clone()));
            let same = |o: &SavedScreenLayout| o.suits == s.suits && Layout { name: String::new(), ..o.layout.clone() } == Layout { name: String::new(), ..s.layout.clone() };
            // There already: added before.
            if all.iter().any(same) {
                continue;
            }
            let name = free_name(&s.name, |n| all.iter().any(|o| o.suits == s.suits && o.name.trim().eq_ignore_ascii_case(n)));
            s.layout.name.clone_from(&name);
            let layout = SavedScreenLayout { name, suits: s.suits, layout: s.layout };
            all.push(layout.clone());
            out.push(layout);
        }
        if all.len() > MAX_LAYOUTS {
            drop(cfg);
            undo(&new);
            return Err(full());
        }
        cfg.screen_layouts = all;
    }
    state.save_config();
    tracing::info!("packs: added {} screens and {} pictures", out.len(), new.len());
    Ok(out)
}

/// `name`, or "name 2", "name 3" while it is taken, in at most [`MAX_NAME`] bytes.
fn free_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let cut = |most: usize| {
        let mut end = most.min(name.len());
        while !name.is_char_boundary(end) {
            end -= 1;
        }
        name[..end].trim()
    };
    (1..)
        .map(|n| if n == 1 { cut(MAX_NAME).to_string() } else { format!("{} {n}", cut(MAX_NAME - 4)) })
        .find(|n| !taken(n))
        .unwrap_or_default()
}

/* ───────────────────────── What a layout looks like ───────────────────────── */

#[derive(Deserialize)]
struct PictureBody {
    layout: Value,
    suits: Suits,
    #[serde(default)]
    size: Option<Value>,
}

/// `POST /api/lcd/layout/picture` `{ "layout", "suits", "size": [480, 480] }`: the layout as
/// a screen of that kind (and proportions) shows it now, as a JPEG at most 480 pixels long.
/// A value there is none of shows an example.
async fn layout_picture(State(s): St, ApiJson(body): ApiJson<PictureBody>) -> Result<Response, ApiError> {
    let st = Arc::clone(&s);
    let jpeg = blocking(move || {
        let (_, layout) = crate::lcd::resolve_layout(&body.layout).map_err(ApiError::bad)?;
        shown(&st, &layout, body.suits, size_of(body.size.as_ref()), |id| st.pictures.load(id))
            .ok_or_else(|| ApiError::internal("the layout can't be drawn"))
    })
    .await??;
    Ok(([(header::CONTENT_TYPE, "image/jpeg"), (header::CACHE_CONTROL, "no-store")], jpeg).into_response())
}

fn shown(state: &AppState, layout: &Layout, suits: Suits, size: Option<[u32; 2]>, picture: impl Fn(&str) -> Option<Arc<Picture>>) -> Option<Vec<u8>> {
    let (w, h) = size.map(|[w, h]| (w, h)).or_else(|| defaults::sizes(suits).first().copied())?;
    let k = (SHOWN / w.max(h) as f32).min(1.0);
    let side = |n: u32| ((n as f32 * k).round() as u32).max(16);
    // As it is while none of the games it names runs.
    let layout = layout.shown(&|_| false);
    let values = Examples {
        now: lock(&state.signals).snapshot(),
        scales: layout.scales().map(|(name, min, max)| (name.to_string(), f64::from(min + (max - min) * 0.6))).collect(),
        time: crate::lcd::clock::now(),
    };
    let mut renderer = Renderer::new(side(w), side(h), defaults::shape(suits), layout).ok()?;
    let names: Vec<String> = renderer.layout().image_names().into_iter().map(String::from).collect();
    for name in names {
        if let Some(p) = picture(&name) {
            renderer.insert_picture(name, p);
        }
    }
    // A graph needs a past.
    if renderer.has_graphs() {
        for i in 0..240_u32 {
            let sway = 1.0 + 0.12 * (f64::from(i) / 9.0).sin();
            renderer.sample(&|name: &str| values.value(name).map(|v| v * sway), Duration::from_millis(u64::from(i) * 500));
        }
    }
    encode_jpeg(&renderer.render_at(&values, Duration::from_secs(120)), 85, Subsampling::S444, false).ok()
}

/// The values now, and examples for what this PC doesn't have.
struct Examples {
    now: BTreeMap<String, f32>,
    scales: HashMap<String, f64>,
    time: LocalTime,
}

impl Values for Examples {
    fn value(&self, name: &str) -> Option<f64> {
        if name.starts_with("media.") {
            return None;
        }
        let now = self.now.get(name).map(|v| f64::from(*v)).filter(|v| v.is_finite());
        Some(now.or_else(|| self.scales.get(name).copied()).unwrap_or(42.0))
    }

    fn local_time(&self) -> Option<LocalTime> {
        Some(self.time)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sensor_goes_out_without_what_belongs_to_this_pc() {
        let common = HashMap::from([("nvml/pci-1-0-0/temp".to_string(), "gpu.temp".to_string())]);
        let out = |s: &str| for_others(s, &common);
        assert_eq!(out("sensor:nvml/pci-1-0-0/temp").as_deref(), Some("gpu.temp"));
        // Where a chip sits, a clock's value and a game's: as they are.
        for same in [
            "sensor:asus_power/pci-1-0-0/pin1_current",
            "sensor:nvml/pci-1-65-0-0/hotspot",
            "sensor:hwmon/nct6799-isa-0290/temp2",
            "sensor:hwmon/spd5118-i2c-1-51/temp1",
            "sensor:hwmon/acpitz-virtual-0/temp1",
            "sensor:lhm/gpu-nvidia/0/temperature/2",
            "sensor:lhm/lpc/nct6799d/0/fan/1",
            "sensor:system/cpu/load",
            "gpu.temp",
            "wt.speed",
            "time.second",
        ] {
            assert_eq!(out(same), None, "{same}");
        }
        // Serial numbers, and names the user gave.
        for (own, shared) in [
            ("sensor:wireview/20A1B2C3D4E5/pin1_current", "sensor:own/pin1_current"),
            ("sensor:candela/corsair_commander:0A1B2C3D/update_rate", "sensor:own/update_rate"),
            ("sensor:nzxt_kraken:1E71:200E:ABC123/coolant", "sensor:own/coolant"),
            ("sensor:drive/samsung-990-pro-1f2e3d4c/read", "sensor:own/read"),
            ("sensor:hwmon/corsaircpro-hid-020500f49318231b/fan2", "sensor:own/fan2"),
            ("sensor:hwmon/corsairpsu-usb-2-1/power1", "sensor:own/power1"),
            ("sensor:hwmon/oddchip-mystery0/temp1", "sensor:own/temp1"),
            ("sensor:nvml/gpu-a1b2c3d4-0102-0304-0506-0708090a0b0c/power", "sensor:own/power"),
            ("sensor:lhm/nic/%7B0A1B2C3D-0000%7D/throughput", "sensor:own/throughput"),
            ("sensor:lhm/aquacomputer/d5next/SERIAL/flow", "sensor:own/flow"),
            ("sensor:lhm/nvme/SERIAL/temperature/0", "sensor:own/0"),
            ("sensor:loose", "sensor:own/loose"),
        ] {
            assert_eq!(out(own).as_deref(), Some(shared));
            // A pack made of what a pack brought.
            assert_eq!(out(shared).as_deref(), Some(shared));
        }
    }

    #[test]
    fn a_taken_name_gets_a_number_and_stays_short() {
        assert_eq!(free_name("Neon", |_| false), "Neon");
        assert_eq!(free_name("Neon", |n| n == "Neon" || n == "Neon 2"), "Neon 3");
        let long = "ä".repeat(40);
        let name = free_name(&long, |n| !n.ends_with('2'));
        assert!(name.len() <= MAX_NAME && name.ends_with("ä 2"), "{name}");
    }
}
