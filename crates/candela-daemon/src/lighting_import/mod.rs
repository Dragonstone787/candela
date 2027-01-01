//! "Import from other programs" on the Profiles page: the lighting other RGB
//! programs saved (OpenRGB and its Effects Plugin, Logitech G HUB, Corsair
//! iCUE, ASUS Armoury Crate, Razer Synapse 3 exports), found on disk, its
//! devices matched to this PC's and translated into Candela layers, each
//! chosen profile saved as a new Candela profile (the description is
//! docs/protocols/lighting-profile-import.md).
//!
//! - `GET /api/lighting/import`: every file found, by program, each with its
//!   profiles; per profile its devices, each with what it shows, the
//!   Candela device suggested for it (`sure: false` where the user must
//!   check, none where the user picks), the layers it would get on that
//!   device, and everything left out and why. `?folder=` looks in one more
//!   folder or file the user names. SignalRGB, MSI Center and SteelSeries
//!   GG are only located ("found, format not known", 3.7). `devices` lists
//!   this PC's devices for the pickers.
//! - `POST /api/lighting/import` with `{"items": [{"path", "profile", "name",
//!   "devices": {"<their device>": "<Candela device id>"}}], "folder"}`:
//!   reads each file again and saves each item as a new profile (names
//!   made unique), every device on its own stack ("this device only", 6).
//!   Devices not listed are skipped. Nothing is applied or sent to a device:
//!   the user switches to the profile the usual way.
//!
//! The other programs' files are only read, never written, renamed, deleted
//! or locked, and the programs and their services are never started,
//! stopped, signalled or asked anything (description 11). Files are opened
//! read-only with full sharing, read at once and closed; one that doesn't
//! parse is read once more after a second (3). G HUB's database and its
//! log are read the same way into memory and parsed there
//! ([`sqlite`]), so SQLite never opens the live file. Scripts and code in
//! the files are never run; ZIP entries are read in memory only.
//!
//! Every request comes from this PC, like other imports.

mod aura;
mod ghub;
mod icue;
mod matching;
mod model;
mod openrgb;
mod razer;
mod xml;

pub(crate) use ghub::document as ghub_document;

use crate::import_files::sqlite;
use crate::state::{AppState, lock};
use crate::web::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc};
use axum::extract::{Query, State};
use axum::routing::get;
use axum::{Json, Router};
use candela_core::scene::{DeviceScene, SceneSpec};
use model::{Prof, Target};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

pub(crate) fn routes() -> Router<Arc<AppState>> {
    Router::new().route("/api/lighting/import", get(list).post(add))
}

/// How long to wait before the one more read of a file that didn't parse (3).
const PAUSE: Duration = Duration::from_secs(1);

/// Larger JSON, XML and archives are refused unread (3).
const MAX_BYTES: u64 = 8 * 1024 * 1024;
/// G HUB's database (3).
const MAX_DB: u64 = 64 * 1024 * 1024;

/// Most items in one `POST`.
const MAX_ITEMS: usize = 64;

/// Longest profile name (as `PUT /api/profiles/{name}` takes).
const MAX_NAME: usize = 64;

/// What the page tells the user after an import (description 12).
const FIGHT: &str = "The other program still drives these devices, and two programs on one device fight. Close it or turn its lighting off before switching to the imported profile: the Devices page offers “Stop and keep off” for the programs it knows. Armoury Crate, iCUE and G HUB put their own lighting back each time they start.";

/// Which program a file is from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Program {
    OpenRgb,
    Effects,
    GHub,
    Icue,
    Aura,
    Razer,
}

impl Program {
    fn key(self) -> &'static str {
        match self {
            Program::OpenRgb => "openrgb",
            Program::Effects => "openrgb_effects",
            Program::GHub => "ghub",
            Program::Icue => "icue",
            Program::Aura => "aura",
            Program::Razer => "razer",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Program::OpenRgb => "OpenRGB",
            Program::Effects => "OpenRGB Effects Plugin",
            Program::GHub => "Logitech G HUB",
            Program::Icue => "Corsair iCUE",
            Program::Aura => "ASUS Armoury Crate",
            Program::Razer => "Razer Synapse 3",
        }
    }
}

/// What kind of file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// OpenRGB's binary profile (also an `.orp.bak`).
    Orp,
    OpenRgbJson,
    EffectsSet,
    GHubDb,
    GHubJson,
    /// A profile of an iCUE profile folder.
    IcueProfile,
    IcueExport,
    AuraProfile,
    AuraScript,
    Razer,
}

/// A file found.
#[derive(Clone, Debug)]
struct Found {
    program: Program,
    kind: Kind,
    path: PathBuf,
    /// Seconds since 1970.
    modified: Option<u64>,
    /// An old copy OpenRGB or its plugin renamed (`.bak`, 3.1, 3.2).
    old: bool,
}

fn modified(path: &Path) -> Option<u64> {
    let t = std::fs::metadata(path).ok()?.modified().ok()?;
    Some(t.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs())
}

fn found(program: Program, kind: Kind, path: PathBuf, old: bool) -> Found {
    Found { program, kind, modified: modified(&path), path, old }
}

/// The files of `dir`, sorted by name.
fn entries(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir).map(|r| r.filter_map(|e| e.ok().map(|e| e.path())).collect()).unwrap_or_default();
    out.sort();
    out
}

fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn ends(path: &Path, tail: &str) -> bool {
    file_name(path).to_ascii_lowercase().ends_with(tail)
}

/// Where to look.
#[derive(Debug, Default)]
struct Places {
    /// OpenRGB's configuration folders.
    openrgb: Vec<PathBuf>,
    /// G HUB's folders (`LGHUB`).
    ghub: Vec<PathBuf>,
    /// iCUE's folders (`CUE5`, `CUE4`, `CUE`).
    icue: Vec<PathBuf>,
    /// Aura's service folder (`LightingService`).
    aura: Vec<PathBuf>,
    picked: Option<PathBuf>,
}

impl Places {
    /// Of this PC, and `folder`. In tests `folder` only: what is installed on the PC
    /// that runs them would be found too.
    fn here(folder: Option<&str>) -> Self {
        let programs = if cfg!(test) { Places::default() } else { Self::programs() };
        Places { picked: folder.map(str::trim).filter(|f| !f.is_empty()).map(PathBuf::from), ..programs }
    }

    /// Windows: the programs' folders (3.1 to 3.5).
    #[cfg(windows)]
    fn programs() -> Self {
        let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
        let mut p = Places::default();
        if let Some(app) = env("APPDATA") {
            p.openrgb.push(app.join("OpenRGB"));
            for v in ["CUE5", "CUE4", "CUE"] {
                p.icue.push(app.join("Corsair").join(v));
            }
        }
        if let Some(local) = env("LOCALAPPDATA") {
            p.ghub.push(local.join("LGHUB"));
        }
        if let Some(x86) = env("ProgramFiles(x86)") {
            p.aura.push(x86.join("LightingService"));
        }
        p
    }

    /// Linux: OpenRGB's configuration folder, also Flatpak's (3.1).
    #[cfg(not(windows))]
    fn programs() -> Self {
        let mut p = Places::default();
        let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).or_else(|| dirs::home_dir().map(|h| h.join(".config")));
        if let Some(c) = config {
            p.openrgb.push(c.join("OpenRGB"));
        }
        if let Some(h) = dirs::home_dir() {
            p.openrgb.push(h.join(".var").join("app").join("org.openrgb.OpenRGB").join("config").join("OpenRGB"));
        }
        p
    }

    fn searched(&self) -> Vec<String> {
        self.openrgb.iter().chain(&self.ghub).chain(&self.icue).chain(&self.aura).chain(&self.picked).map(|p| p.display().to_string()).collect()
    }
}

/// OpenRGB's files in its configuration folder `dir` (3.1, 3.2): the JSON
/// profiles, the `.orp` files, old copies only where no JSON has the name,
/// the Effects Plugin's old sets likewise.
fn openrgb_in(dir: &Path) -> Vec<Found> {
    let mut out = Vec::new();
    let json: Vec<PathBuf> = entries(&dir.join("profiles")).into_iter().filter(|p| p.is_file() && ends(p, ".json")).collect();
    let stem = |p: &Path, tail: &str| {
        let n = file_name(p);
        n[..n.len() - tail.len()].to_lowercase()
    };
    let json_names: Vec<String> = json.iter().map(|p| stem(p, ".json")).collect();
    out.extend(json.into_iter().map(|p| found(Program::OpenRgb, Kind::OpenRgbJson, p, false)));
    for p in entries(dir).into_iter().filter(|p| p.is_file()) {
        if ends(&p, ".orp") {
            out.push(found(Program::OpenRgb, Kind::Orp, p, false));
        } else if ends(&p, ".orp.bak") && !json_names.contains(&stem(&p, ".orp.bak")) {
            out.push(found(Program::OpenRgb, Kind::Orp, p, true));
        }
    }
    for p in entries(&dir.join("plugins").join("settings").join("effect-profiles")).into_iter().filter(|p| p.is_file()) {
        let n = file_name(&p).to_lowercase();
        let (name, old) = match n.strip_suffix(".bak") {
            Some(n) => (n.to_string(), true),
            None => (n.clone(), false),
        };
        if !json_names.contains(&name) {
            out.push(found(Program::Effects, Kind::EffectsSet, p, old));
        }
    }
    out
}

/// G HUB's document in `dir` (3.3): the database, else an old plain file.
fn ghub_in(dir: &Path) -> Vec<Found> {
    let db = dir.join("settings.db");
    if db.is_file() {
        return vec![found(Program::GHub, Kind::GHubDb, db, false)];
    }
    let json = dir.join("settings.json");
    if json.is_file() { vec![found(Program::GHub, Kind::GHubJson, json, false)] } else { Vec::new() }
}

/// iCUE's profiles in its folder `dir` (3.4).
fn icue_in(dir: &Path) -> Vec<Found> {
    entries(&dir.join("profiles")).into_iter().filter(|p| p.is_file() && ends(p, ".cueprofiledata")).map(|p| found(Program::Icue, Kind::IcueProfile, p, false)).collect()
}

/// Aura's last state in the service folder `dir` (3.5).
fn aura_in(dir: &Path) -> Vec<Found> {
    let profile = dir.join("LastProfile.xml");
    if profile.is_file() {
        return vec![found(Program::Aura, Kind::AuraProfile, profile, false)];
    }
    let script = dir.join("script").join("LastScript.xml");
    if script.is_file() { vec![found(Program::Aura, Kind::AuraScript, script, false)] } else { Vec::new() }
}

/// What a file the user named is, by its name (and first bytes for JSON).
fn kind_of_file(path: &Path) -> Option<(Program, Kind)> {
    let n = file_name(path).to_ascii_lowercase();
    Some(if n.ends_with(".orp") || n.ends_with(".orp.bak") {
        (Program::OpenRgb, Kind::Orp)
    } else if n == "lastprofile.xml" {
        (Program::Aura, Kind::AuraProfile)
    } else if n == "lastscript.xml" {
        (Program::Aura, Kind::AuraScript)
    } else if n.ends_with(".cueprofiledata") {
        (Program::Icue, Kind::IcueProfile)
    } else if n.ends_with(".cueprofile") || n.ends_with(".cuefolder") {
        (Program::Icue, Kind::IcueExport)
    } else if n.ends_with(".chromaeffects") {
        (Program::Razer, Kind::Razer)
    } else if n.ends_with(".db") {
        (Program::GHub, Kind::GHubDb)
    } else if n.ends_with(".json") || !n.contains('.') {
        // JSON of OpenRGB, its plugin or G HUB: by what it holds.
        let bytes = read_shared(path, MAX_BYTES, Duration::ZERO).ok()?;
        if sqlite::is_sqlite(&bytes) {
            return Some((Program::GHub, Kind::GHubDb));
        }
        let v: Value = serde_json::from_slice(&bytes).ok()?;
        if v["controllers"].is_array() {
            (Program::OpenRgb, Kind::OpenRgbJson)
        } else if v["Effects"].is_array() {
            (Program::Effects, Kind::EffectsSet)
        } else if v["profiles"].is_object() && v["cards"].is_object() {
            (Program::GHub, Kind::GHubJson)
        } else {
            return None;
        }
    } else {
        return None;
    })
}

/// Every file in `places`, each once.
fn find(places: &Places) -> Vec<Found> {
    let mut out: Vec<Found> = places.openrgb.iter().flat_map(|d| openrgb_in(d)).collect();
    out.extend(places.ghub.iter().flat_map(|d| ghub_in(d)));
    out.extend(places.icue.iter().flat_map(|d| icue_in(d)));
    out.extend(places.aura.iter().flat_map(|d| aura_in(d)));
    if let Some(p) = &places.picked {
        if p.is_file() {
            if let Some((program, kind)) = kind_of_file(p) {
                out.push(found(program, kind, p.clone(), false));
            }
        } else if p.is_dir() {
            out.extend(openrgb_in(p));
            out.extend(ghub_in(p));
            out.extend(icue_in(p));
            out.extend(aura_in(p));
            for f in entries(p).into_iter().filter(|f| f.is_file()) {
                let n = file_name(&f).to_ascii_lowercase();
                let exported = [".cueprofile", ".cuefolder", ".cueprofiledata", ".chromaeffects"].iter().any(|e| n.ends_with(e));
                if exported && let Some((program, kind)) = kind_of_file(&f) {
                    out.push(found(program, kind, f, false));
                }
            }
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    out.retain(|f| seen.insert(f.path.clone()));
    out
}

/// Reads a whole file without keeping it open, letting its program read,
/// write and delete it meanwhile (3). A sharing violation is tried once
/// more after `pause`.
fn read_shared(path: &Path, max: u64, pause: Duration) -> Result<Vec<u8>, String> {
    let once = || -> std::io::Result<Vec<u8>> {
        use std::io::Read;
        let mut opts = std::fs::OpenOptions::new();
        opts.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE.
            opts.share_mode(0x1 | 0x2 | 0x4);
        }
        let f = opts.open(path)?;
        if f.metadata()?.len() > max {
            return Err(std::io::Error::other(format!("larger than {} MiB: not a lighting file", max >> 20)));
        }
        let mut bytes = Vec::new();
        f.take(max + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > max {
            return Err(std::io::Error::other("it grew while it was read"));
        }
        Ok(bytes)
    };
    // ERROR_SHARING_VIOLATION and ERROR_LOCK_VIOLATION.
    let busy = |e: &std::io::Error| cfg!(windows) && matches!(e.raw_os_error(), Some(32 | 33));
    match once() {
        Err(e) if busy(&e) => {
            std::thread::sleep(pause);
            once()
        }
        other => other,
    }
    .map_err(|e| format!("{} can’t be read: {e}", path.display()))
}

/// A file read: its profiles, version and notes.
#[derive(Default)]
struct Read {
    profiles: Vec<Prof>,
    version: Option<String>,
    notes: Vec<String>,
}

/// A path with `.ext` added (`settings.db-wal`).
fn with_tail(path: &Path, tail: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(tail);
    PathBuf::from(s)
}

fn stem(path: &Path) -> String {
    let n = file_name(path);
    for tail in [".orp.bak", ".orp", ".json", ".bak", ".cueprofiledata", ".cueprofile", ".cuefolder", ".chromaeffects"] {
        if n.to_ascii_lowercase().ends_with(tail) {
            return n[..n.len() - tail.len()].to_string();
        }
    }
    n
}

fn parse(f: &Found, pause: Duration) -> Result<Read, String> {
    let read = |p: &Path| read_shared(p, MAX_BYTES, pause);
    match f.kind {
        Kind::Orp => {
            let (version, devices) = openrgb::read_orp(&read(&f.path)?)?;
            let mut r = Read { version: Some(format!("{version}")), ..Read::default() };
            if f.old {
                r.notes.push("An old copy OpenRGB 1.0 renamed after turning it into a JSON profile.".into());
            }
            r.profiles.push(openrgb::profile("profile".into(), stem(&f.path), &devices, None, None));
            Ok(r)
        }
        Kind::OpenRgbJson => {
            let v: Value = serde_json::from_slice(&read(&f.path)?).map_err(|e| format!("not JSON: {e}"))?;
            let p = openrgb::read_json(&v)?;
            let mut r = Read { version: Some(p.version.to_string()), ..Read::default() };
            if p.version > openrgb::NEWEST_JSON {
                r.notes.push(format!("Profile version {} is newer than the {} Candela knows: read as far as it is understood.", p.version, openrgb::NEWEST_JSON));
            }
            let name = if p.name.is_empty() { stem(&f.path) } else { p.name.clone() };
            r.profiles.push(openrgb::profile("profile".into(), name, &p.devices, p.base, p.effects.as_ref()));
            Ok(r)
        }
        Kind::EffectsSet => {
            let v: Value = serde_json::from_slice(&read(&f.path)?).map_err(|e| format!("not JSON: {e}"))?;
            let mut r = Read::default();
            if f.old {
                r.notes.push("An old copy the plugin renamed when it moved its sets into OpenRGB’s profiles.".into());
            }
            r.profiles.push(openrgb::effects_profile("set".into(), stem(&f.path), &v)?);
            Ok(r)
        }
        Kind::GHubDb | Kind::GHubJson => {
            let max = if f.kind == Kind::GHubDb { MAX_DB } else { MAX_BYTES };
            let main = read_shared(&f.path, max, pause)?;
            // The log of a database: the newest settings may be there only (3.3).
            let wal_path = with_tail(&f.path, "-wal");
            let wal = if sqlite::is_sqlite(&main) && wal_path.is_file() { read_shared(&wal_path, max, pause)? } else { Vec::new() };
            let doc = ghub::document(&main, &wal).map_err(|e| if sqlite::is_sqlite(&main) { format!("{e}. G HUB may be writing: try again, or quit G HUB first") } else { e })?;
            Ok(Read { version: ghub::version(&doc), profiles: ghub::profiles(&doc), ..Read::default() })
        }
        Kind::IcueProfile | Kind::IcueExport => {
            let bytes = read(&f.path)?;
            let start = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
            if start.starts_with(b"PK\x03\x04") {
                // A ZIP container, whose contents aren't known yet (description 14.2).
                return Err("this kind of export can’t be read yet".into());
            }
            let root = xml::parse(&bytes)?;
            let mut r = Read::default();
            if f.kind == Kind::IcueProfile {
                let folder = f.path.parent().and_then(Path::parent);
                let id = stem(&f.path).to_lowercase();
                let names = f.path.parent().map(|d| d.join("tree.cueprofileorder")).and_then(|p| read(&p).ok()).and_then(|b| xml::parse(&b).ok()).map(|n| icue::order_names(&n)).unwrap_or_default();
                let start = folder.map(|d| d.join("config.cuecfg")).and_then(|p| read(&p).ok()).and_then(|b| xml::parse(&b).ok()).and_then(|n| icue::default_profile(&n));
                let mut p = icue::read(&root, "profile".into(), names.get(&id).map_or(&stem(&f.path), |n| n))?;
                if let Some(n) = names.get(&id) {
                    p.name = n.clone();
                }
                if start.as_deref() == Some(id.as_str()) {
                    p.labels.push("iCUE starts with this one".into());
                }
                if let Some(v) = folder.map(file_name) {
                    r.version = Some(v);
                }
                r.profiles.push(p);
            } else {
                r.profiles.push(icue::read(&root, "profile".into(), &stem(&f.path))?);
            }
            Ok(r)
        }
        Kind::AuraProfile | Kind::AuraScript => {
            let (profile, script_path) = if f.kind == Kind::AuraProfile {
                (Some(xml::parse(&read(&f.path)?)?), f.path.parent().map(|d| d.join("script").join("LastScript.xml")))
            } else {
                (None, Some(f.path.clone()))
            };
            let (script, problem) = match script_path.filter(|p| p.is_file()) {
                Some(p) => match read(&p).and_then(|b| xml::parse(&b)) {
                    Ok(n) => (Some(n), None),
                    Err(e) => (None, Some(e)),
                },
                None => (None, None),
            };
            if f.kind == Kind::AuraScript && script.is_none() {
                return Err(problem.unwrap_or_else(|| "LastScript.xml can’t be read".into()));
            }
            let version = profile.as_ref().and_then(|p| p.text_at(&["version"]).map(str::to_string));
            Ok(Read { profiles: vec![aura::read(profile.as_ref(), script.as_ref(), problem)?], version, ..Read::default() })
        }
        Kind::Razer => Ok(Read { profiles: razer::read(&read(&f.path)?)?, version: Some("3".into()), ..Read::default() }),
    }
}

/// Reads and translates `f`; one that doesn't parse may have been caught
/// while its program saved it: one more read after `pause`, whose result
/// counts (3).
fn read(f: &Found, pause: Duration) -> Result<Read, String> {
    match parse(f, pause) {
        Ok(r) => Ok(r),
        Err(_) => {
            std::thread::sleep(pause);
            parse(f, pause)
        }
    }
}

/// This PC's devices with lighting, those whose LED count isn't set up yet too
/// (a Commander Pro's channels start at 0 LEDs): an import can go to them, and
/// lights them once their LEDs are set.
fn here(st: &AppState) -> Vec<Target> {
    st.devices
        .snapshot()
        .into_iter()
        .filter(|d| !d.zones.is_empty())
        .map(|d| Target { info: d.info, zones: d.zones })
        .collect()
}

/// The LEDs set up on a device.
fn leds(t: &Target) -> usize {
    t.zones.iter().map(|z| z.led_count).sum()
}

/// What a device without LEDs set up gets told.
fn no_leds(t: &Target) -> String {
    format!("{} has no LEDs set up yet (0 LEDs): set its LED count on the Devices page, and the imported layers light it.", t.info.name)
}

/// One device of a profile as the page shows it.
fn device_view(d: &model::Dev, here: &[Target]) -> Value {
    let m = matching::suggest(&d.hint, here);
    let preview = m.device.as_ref().and_then(|id| here.iter().find(|t| t.info.id == *id)).map(|t| {
        let r = model::resolve(&d.pieces, t);
        let mut notes = r.notes;
        if leds(t) == 0 {
            notes.push(no_leds(t));
        }
        json!({"device": t.info.id, "name": t.info.name, "layers": r.lines, "left_out": r.left_out, "notes": notes})
    });
    json!({
        "key": d.key,
        "name": d.hint.name,
        "hint": d.hint,
        "pieces": d.pieces.iter().map(|p| json!({"from": p.from, "what": p.look.words(), "place": p.place.words(), "approx": p.approx, "opacity": p.opacity})).collect::<Vec<_>>(),
        "left_out": d.left_out,
        "notes": d.notes,
        "importable": !d.pieces.is_empty(),
        "match": m,
        "preview": preview,
    })
}

/// What the page shows for a file.
fn file_view(f: &Found, here: &[Target], pause: Duration) -> Value {
    let mut v = json!({
        "program": f.program.key(),
        "program_name": f.program.name(),
        "path": f.path.display().to_string(),
        "file": file_name(&f.path),
        "modified": f.modified,
        "old": f.old,
    });
    match read(f, pause) {
        Ok(r) => {
            v["version"] = json!(r.version);
            v["notes"] = json!(r.notes);
            v["profiles"] = r
                .profiles
                .iter()
                .map(|p| {
                    json!({
                        "key": p.key,
                        "name": p.name,
                        "labels": p.labels,
                        "left_out": p.left_out,
                        "notes": p.notes,
                        "devices": p.devices.iter().map(|d| device_view(d, here)).collect::<Vec<_>>(),
                        "importable": p.devices.iter().any(|d| !d.pieces.is_empty()),
                    })
                })
                .collect();
        }
        Err(why) => {
            v["problem"] = json!(why);
            v["profiles"] = json!([]);
        }
    }
    v
}

/// The programs whose lighting files Candela can't read, where they are on
/// this PC (3.7): located, never read.
#[cfg(windows)]
fn located() -> Vec<Value> {
    let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
    let mut out = Vec::new();
    let mut at = |name: &str, path: PathBuf| {
        if path.exists() {
            out.push(json!({"program_name": name, "path": path.display().to_string(), "why": "settings found, format not known"}));
        }
    };
    if let Some(local) = env("LOCALAPPDATA") {
        at("SignalRGB", local.join("VortxEngine"));
        at("SteelSeries GG", local.join("SteelSeries").join("GG").join("apps").join("prism"));
    }
    if let Some(home) = env("USERPROFILE") {
        at("SignalRGB", home.join("Documents").join("WhirlwindFX"));
    }
    if let Some(data) = env("ProgramData") {
        at("MSI Center", data.join("MSI").join("One Dragon Center"));
    }
    let key = r"Software\WhirlwindFX\SignalRgb";
    if crate::system::win::has_key(windows::Win32::System::Registry::HKEY_CURRENT_USER, key) {
        out.push(json!({"program_name": "SignalRGB", "path": format!(r"HKEY_CURRENT_USER\{key}"), "why": "settings found, format not known"}));
    }
    out
}

#[cfg(not(windows))]
fn located() -> Vec<Value> {
    Vec::new()
}

/// What `GET /api/lighting/import` answers.
fn overview(places: &Places, here: &[Target], pause: Duration) -> Value {
    let mut by: BTreeMap<Program, Vec<(Option<u64>, Value)>> = BTreeMap::new();
    for f in find(places) {
        by.entry(f.program).or_default().push((f.modified, file_view(&f, here, pause)));
    }
    let programs: Vec<Value> = by
        .into_iter()
        .map(|(p, mut files)| {
            files.sort_by_key(|(m, _)| std::cmp::Reverse(*m));
            json!({"program": p.key(), "program_name": p.name(), "files": files.into_iter().map(|(_, v)| v).collect::<Vec<_>>()})
        })
        .collect();
    json!({
        "searched": places.searched(),
        "programs": programs,
        "located": located(),
        "devices": here.iter().map(|t| json!({"id": t.info.id, "name": t.info.name, "vendor": t.info.vendor, "kind": t.info.kind, "leds": leds(t)})).collect::<Vec<_>>(),
        "fight": FIGHT,
    })
}

#[derive(Deserialize)]
struct ListQuery {
    folder: Option<String>,
}

/// `GET /api/lighting/import`.
async fn list(State(s): St, peer: Option<Peer>, Query(q): Query<ListQuery>) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    let out = blocking(move || overview(&Places::here(q.folder.as_deref()), &here(&st), PAUSE)).await?;
    Ok(Json(out))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Item {
    path: String,
    profile: String,
    name: Option<String>,
    /// Their device's key → the Candela device id the user chose, or the ids of
    /// several (the memory sticks Aura lights as one).
    #[serde(default)]
    devices: BTreeMap<String, Targets>,
}

/// One Candela device or several for a device of the other program.
#[derive(Deserialize)]
#[serde(untagged)]
enum Targets {
    One(String),
    Many(Vec<String>),
}

impl Targets {
    fn ids(&self) -> &[String] {
        match self {
            Targets::One(id) => std::slice::from_ref(id),
            Targets::Many(ids) => ids,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AddBody {
    items: Vec<Item>,
    folder: Option<String>,
}

/// `POST /api/lighting/import`: each item read and translated again, saved
/// as a new profile. Only files the search finds are read.
async fn add(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<AddBody>) -> ApiResult {
    from_this_pc(peer)?;
    if body.items.is_empty() {
        return Err(ApiError::bad("choose at least one profile to import"));
    }
    if body.items.len() > MAX_ITEMS {
        return Err(ApiError::bad(format!("at most {MAX_ITEMS} profiles at once")));
    }
    let st = Arc::clone(&s);
    let out = blocking(move || add_all(&st, &body, PAUSE)).await??;
    Ok(Json(out))
}

/// A free profile name from `want`: cut to 64 characters, " (2)" on a clash.
fn free_name(want: &str, taken: &[String]) -> String {
    let base: String = want.trim().chars().take(MAX_NAME).collect();
    let base = if base.is_empty() { "Imported lighting".to_string() } else { base };
    let clash = |n: &str| taken.iter().any(|t| t.to_lowercase() == n.to_lowercase());
    if !clash(&base) {
        return base;
    }
    (2..)
        .map(|n| {
            let tail = format!(" ({n})");
            let head: String = base.chars().take(MAX_NAME - tail.chars().count()).collect();
            format!("{}{tail}", head.trim_end())
        })
        .find(|n| !clash(n))
        .expect("a free name")
}

/// One item: the scene to save and what each device got.
fn build(item: &Item, files: &[Found], here: &[Target], pause: Duration) -> Result<(String, SceneSpec, Vec<Value>), String> {
    let f = files.iter().find(|f| f.path.display().to_string() == item.path).ok_or_else(|| format!("no file {} where Candela looks", item.path))?;
    let r = read(f, pause)?;
    let p = r.profiles.iter().find(|p| p.key == item.profile).ok_or_else(|| format!("the file holds no profile {:?} now", item.profile))?;
    if item.devices.is_empty() {
        return Err(format!("“{}”: choose at least one device", p.name));
    }
    let mut scene = SceneSpec::default();
    let mut report = Vec::new();
    for (key, targets) in &item.devices {
        let d = p.devices.iter().find(|d| d.key == *key).ok_or_else(|| format!("“{}” has no device {key:?} now", p.name))?;
        if targets.ids().is_empty() {
            return Err(format!("“{}”: choose a device for {}", p.name, d.hint.name));
        }
        if d.pieces.is_empty() {
            return Err(format!("“{}”: nothing of {} can be imported", p.name, d.hint.name));
        }
        for target in targets.ids() {
            let t = here.iter().find(|t| t.info.id == *target).ok_or_else(|| format!("{target:?} isn’t a device Candela has now"))?;
            let r = model::resolve(&d.pieces, t);
            let own = scene.devices.entry(t.info.id.clone()).or_insert_with(|| DeviceScene::own(Vec::new(), false));
            own.layers.extend(r.layers);
            let left_out = [d.left_out.clone(), r.left_out].concat();
            let mut notes = [d.notes.clone(), r.notes].concat();
            if leds(t) == 0 {
                notes.push(no_leds(t));
            }
            report.push(json!({"key": key, "name": d.hint.name, "device": t.info.id, "device_name": t.info.name, "layers": r.lines, "left_out": left_out, "notes": notes}));
        }
    }
    if scene.devices.values().all(|s| s.layers.is_empty()) {
        return Err(format!("“{}”: nothing of it fits the devices chosen", p.name));
    }
    for (id, own) in &mut scene.devices {
        if own.layers.len() > candela_core::scene::limits::MAX_LAYERS {
            own.layers.truncate(candela_core::scene::limits::MAX_LAYERS);
            report.push(json!({"device": id, "notes": [format!("only the first {} layers fit one device", candela_core::scene::limits::MAX_LAYERS)]}));
        }
    }
    scene.check_limits()?;
    scene.validate()?;
    candela_core::Engine::new().set_scene(scene.clone())?;
    Ok((item.name.clone().unwrap_or_else(|| p.name.clone()), scene, report))
}

fn add_all(st: &AppState, body: &AddBody, pause: Duration) -> Result<Value, ApiError> {
    let files = find(&Places::here(body.folder.as_deref()));
    let here = here(st);
    let mut results = Vec::new();
    let mut saved = 0;
    for item in &body.items {
        match build(item, &files, &here, pause) {
            Ok((want, scene, devices)) => {
                let name = {
                    let mut cfg = lock(&st.config);
                    let taken: Vec<String> = cfg.profiles.keys().cloned().collect();
                    let name = free_name(&want, &taken);
                    cfg.profiles.insert(name.clone(), scene);
                    name
                };
                saved += 1;
                tracing::info!("lighting profile {name:?} imported from {} ({})", item.path, item.profile);
                results.push(json!({"path": item.path, "profile": item.profile, "ok": true, "name": name, "devices": devices}));
            }
            Err(why) => results.push(json!({"path": item.path, "profile": item.profile, "ok": false, "error": why})),
        }
    }
    if saved > 0 {
        st.save_config();
    } else {
        let why: Vec<String> = results.iter().filter_map(|r| r["error"].as_str().map(str::to_string)).collect();
        return Err(ApiError::bad(why.join("; ")));
    }
    Ok(json!({"ok": true, "saved": saved, "results": results, "fight": FIGHT}))
}

#[cfg(test)]
pub(crate) mod tests;
