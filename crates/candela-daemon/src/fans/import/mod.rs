//! "Import from other programs" on the Cooling page's Curves: the fan curves
//! of Rem0o's FanControl, CoolerControl and lm-sensors' fancontrol, found on
//! disk, translated into Candela's shared curves and matched to this PC's
//! fans and sensors (the description is docs/protocols/fan-profile-import.md).
//!
//! - A mix that takes the highest of several curves becomes those curves, for a fan
//!   that follows them all.
//! - `GET /api/fans/import`: every file found, each with what it offers: per
//!   curve in use, the Candela curve it becomes (or why it can't), what was
//!   approximated and by how much, what is left out and why, and the
//!   suggested channel and sensor for each of the other program's fans and
//!   sensors (`sure: false` where the user must check, no suggestion where the
//!   user picks). `?folder=` looks in one more folder or file the user names;
//!   `?backups=1` adds FanControl's backups. SpeedFan's curves are shown, not
//!   imported (which temperature its values belong to isn't confirmed), and
//!   the programs whose format isn't known (iCUE, Fan Xpert, Armoury Crate,
//!   Argus Monitor, NZXT CAM, L-Connect 3, MSI Center) are only located.
//! - `POST /api/fans/import` with `{"path", "offer"}` (and `name`, `sensors`,
//!   `approximate`, `accept_error`, `folder`, `backups`): reads the file again
//!   and saves that offer as a new shared curve (a mix as several), with the
//!   calculated sensors it needs, through the Cooling page's own checks. Nothing is applied: no
//!   channel follows the new curve until the user ticks it under Curves.
//!
//! The other programs' files and registry are only read, never written,
//! renamed or deleted, and the programs and their services are never
//! started, stopped or signalled (description 11). Files are opened read-only
//! with full sharing, read at once and closed; one that doesn't parse is read
//! once more after a second (3.1). A fancontrol temperature command is never
//! run, and a FanControl "file" sensor's file is never read.
//!
//! Every request comes from this PC, like any fan change.

mod coolerctl;
mod fanctl;
mod fanctl_plan;
mod lmfan;
mod matching;
mod plan;
mod points;
mod speedfan;

use super::PutError;
use crate::calculated::{self, CalcSensor};
use crate::state::{AppState, lock};
use crate::web::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc};
use axum::extract::{Query, State};
use axum::routing::get;
use axum::{Json, Router};
use matching::{Channel, Here, Program, Signal};
use plan::{Input, Offer, Outcome, Ref, Translated};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

pub(crate) fn routes() -> Router<Arc<AppState>> {
    Router::new().route("/api/fans/import", get(list).post(add))
}

/// How long to wait before the one more read of a file that was busy or
/// didn't parse (3.1).
const PAUSE: Duration = Duration::from_secs(1);

/// Larger files aren't configurations (3.1, the reader's choice).
const MAX_BYTES: u64 = 5 * 1024 * 1024;

/// What the page tells the user after an import (description 12).
const STOP_OTHER: &str = "The other program still controls these fans: two programs on one fan fight, and its speed jumps. Once a curve is saved and its fans ticked under Curves, stop the other program from controlling them: turn its control of those fans off, stop its service, or keep it from starting with the PC.";

impl Program {
    fn key(self) -> &'static str {
        match self {
            Program::FanControl => "fan_control",
            Program::CoolerControl => "cooler_control",
            Program::LmFancontrol => "fancontrol",
            Program::SpeedFan => "speedfan",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Program::FanControl => "FanControl",
            Program::CoolerControl => "CoolerControl",
            Program::LmFancontrol => "fancontrol (lm-sensors)",
            Program::SpeedFan => "SpeedFan",
        }
    }
}

/// A file found.
#[derive(Clone, Debug)]
struct Found {
    program: Program,
    path: PathBuf,
    /// Seconds since 1970.
    modified: Option<u64>,
    /// One of FanControl's backups.
    backup: bool,
}

/// Where to look.
#[derive(Debug, Default)]
struct Places {
    /// FanControl's `Configurations` folders.
    fan_control: Vec<PathBuf>,
    cooler_control: Vec<PathBuf>,
    fancontrol: Vec<PathBuf>,
    /// SpeedFan's program folders.
    speedfan: Vec<PathBuf>,
    picked: Option<PathBuf>,
    backups: bool,
}

impl Places {
    /// Of this PC, and `folder`. In tests `folder` only: what is installed on the PC
    /// that runs them would be found too.
    fn here(folder: Option<&str>, backups: bool) -> Self {
        let programs = if cfg!(test) { Places::default() } else { Self::programs() };
        Places {
            picked: folder.map(str::trim).filter(|f| !f.is_empty()).map(PathBuf::from),
            backups,
            ..programs
        }
    }

    /// Windows: FanControl's folders (the running program's, the installer's,
    /// Scoop's) and SpeedFan's (3.1, 3.4).
    #[cfg(windows)]
    fn programs() -> Self {
        let mut p = Places::default();
        let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
        let mut fc: Vec<PathBuf> = running_fan_control();
        for root in ["ProgramFiles(x86)", "ProgramFiles"].into_iter().filter_map(env) {
            fc.push(root.join("FanControl"));
            p.speedfan.push(root.join("SpeedFan"));
        }
        if let Some(home) = env("USERPROFILE") {
            fc.push(home.join("scoop").join("persist").join("fancontrol"));
        }
        for dir in fc {
            let conf = dir.join("Configurations");
            if !p.fan_control.contains(&conf) {
                p.fan_control.push(conf);
            }
        }
        p.speedfan.dedup();
        p
    }

    /// Linux: CoolerControl's and fancontrol's files (3.2, 3.3).
    #[cfg(target_os = "linux")]
    fn programs() -> Self {
        Places {
            cooler_control: vec![PathBuf::from("/etc/coolercontrol/config.toml")],
            fancontrol: vec![PathBuf::from("/etc/fancontrol")],
            ..Places::default()
        }
    }

    #[cfg(not(any(windows, target_os = "linux")))]
    fn programs() -> Self {
        Places::default()
    }

    fn searched(&self) -> Vec<String> {
        self.fan_control
            .iter()
            .chain(&self.cooler_control)
            .chain(&self.fancontrol)
            .chain(&self.speedfan)
            .chain(&self.picked)
            .map(|p| p.display().to_string())
            .collect()
    }
}

/// The folders of FanControl programs running now (3.1). Only read: nothing
/// is sent to them.
#[cfg(windows)]
fn running_fan_control() -> Vec<PathBuf> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, UpdateKind};
    let Ok(mut sys) = sysinfo::System::new() else {
        return Vec::new();
    };
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().with_exe(UpdateKind::Always));
    let mut out: Vec<PathBuf> = Vec::new();
    for p in sys.processes().values() {
        let name = p.name().to_string_lossy().to_ascii_lowercase();
        if (name == "fancontrol.exe" || name == "fancontrol.service.exe")
            && let Some(dir) = p.exe().and_then(Path::parent).map(Path::to_path_buf)
            && !out.contains(&dir)
        {
            out.push(dir);
        }
    }
    out
}

fn modified(path: &Path) -> Option<u64> {
    let t = std::fs::metadata(path).ok()?.modified().ok()?;
    Some(t.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs())
}

fn found(program: Program, path: PathBuf, backup: bool) -> Found {
    Found { program, modified: modified(&path), path, backup }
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

fn has_ext(path: &Path, ext: &str) -> bool {
    path.is_file() && path.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

/// FanControl's configurations in `dir` (and its backups, when asked).
fn fan_control_in(dir: &Path, backups: bool) -> Vec<Found> {
    let mut out: Vec<Found> = entries(dir).into_iter().filter(|p| has_ext(p, "json")).map(|p| found(Program::FanControl, p, false)).collect();
    if backups {
        out.extend(entries(&dir.join("Backups")).into_iter().filter(|p| has_ext(p, "json")).map(|p| found(Program::FanControl, p, true)));
    }
    out
}

/// Which program a file the user named is from, by its name.
fn program_of(path: &Path) -> Program {
    let name = file_name(path).to_ascii_lowercase();
    if name.ends_with(".json") {
        Program::FanControl
    } else if name.ends_with(".toml") {
        Program::CoolerControl
    } else if name == "speedfansens.cfg" {
        Program::SpeedFan
    } else {
        Program::LmFancontrol
    }
}

/// Every file in `places`, each once.
fn find(places: &Places) -> Vec<Found> {
    let mut out: Vec<Found> = places.fan_control.iter().flat_map(|d| fan_control_in(d, places.backups)).collect();
    out.extend(places.cooler_control.iter().filter(|p| p.is_file()).map(|p| found(Program::CoolerControl, p.clone(), false)));
    out.extend(places.fancontrol.iter().filter(|p| p.is_file()).map(|p| found(Program::LmFancontrol, p.clone(), false)));
    out.extend(places.speedfan.iter().map(|d| d.join("speedfansens.cfg")).filter(|p| p.is_file()).map(|p| found(Program::SpeedFan, p, false)));
    if let Some(p) = &places.picked {
        if p.is_file() {
            out.push(found(program_of(p), p.clone(), false));
        } else {
            out.extend(fan_control_in(p, places.backups));
            out.extend(fan_control_in(&p.join("Configurations"), places.backups));
            for (name, program) in [("config.toml", Program::CoolerControl), ("fancontrol", Program::LmFancontrol), ("speedfansens.cfg", Program::SpeedFan)] {
                let f = p.join(name);
                if f.is_file() {
                    out.push(found(program, f, false));
                }
            }
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    out.retain(|f| seen.insert(f.path.clone()));
    out
}

/// Reads a whole file without keeping it open, letting its program read,
/// write and delete it meanwhile (3.1). A sharing violation is tried once
/// more after `pause`.
fn read_shared(path: &Path, pause: Duration) -> Result<Vec<u8>, String> {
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
        if f.metadata()?.len() > MAX_BYTES {
            return Err(std::io::Error::other("larger than 5 MB: not a configuration"));
        }
        let mut bytes = Vec::new();
        f.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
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

/// A file read and translated, with what the page says about it.
struct Read {
    tr: Translated,
    version: Option<u32>,
    /// FanControl's configuration in use (its `CACHE` names it).
    active: bool,
}

fn parse(program: Program, bytes: &[u8]) -> Result<Read, String> {
    let plain = |tr| Read { tr, version: None, active: false };
    match program {
        Program::FanControl => {
            let f = fanctl::parse(bytes)?;
            Ok(Read { tr: fanctl_plan::translate(&f), version: Some(f.version), active: false })
        }
        Program::CoolerControl => coolerctl::parse(bytes).map(|f| plain(coolerctl::translate(&f))),
        Program::LmFancontrol => lmfan::parse(bytes).map(|f| plain(lmfan::translate(&f))),
        Program::SpeedFan => speedfan::parse(bytes).map(|c| plain(speedfan::translate(&c))),
    }
}

/// Reads and translates `f`; one that doesn't parse may have been caught
/// while its program saved it: one more read after `pause`, whose result
/// counts (3.1).
fn read(f: &Found, pause: Duration) -> Result<Read, String> {
    let once = || read_shared(&f.path, pause).and_then(|b| parse(f.program, &b));
    let mut r = match once() {
        Ok(r) => r,
        Err(_) => {
            std::thread::sleep(pause);
            once()?
        }
    };
    if f.program == Program::FanControl && !f.backup {
        let cache = f.path.with_file_name("CACHE");
        r.active = cache.is_file() && read_shared(&cache, pause).ok().and_then(|b| fanctl::active_name(&b)).is_some_and(|n| n.eq_ignore_ascii_case(&file_name(&f.path)));
    }
    Ok(r)
}

/// What Candela has on this PC: its fan channels and the signals a curve
/// can follow (the Cooling page's lists), and on Linux the hwmons.
fn here(st: &AppState) -> Here {
    let v = super::view_all(st);
    let s = |x: &Value, k: &str| x[k].as_str().unwrap_or_default().to_string();
    Here {
        channels: v["channels"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|c| Channel { device: s(c, "device"), device_name: s(c, "device_name"), channel: s(c, "channel"), name: c["label"].as_str().map_or_else(|| s(c, "name"), str::to_string) })
            .collect(),
        signals: v["sensors"].as_array().into_iter().flatten().map(|x| Signal { id: s(x, "id"), name: s(x, "name") }).collect(),
        hwmons: hwmons(),
    }
}

/// `/sys/class/hwmon` now: each hwmon's device path and name (5.4).
#[cfg(target_os = "linux")]
fn hwmons() -> Vec<matching::Hwmon> {
    entries(Path::new("/sys/class/hwmon"))
        .into_iter()
        .filter_map(|dir| {
            let name = std::fs::read_to_string(dir.join("name")).ok()?.trim().to_string();
            let dev = std::fs::canonicalize(dir.join("device")).ok()?;
            let devpath = dev.strip_prefix("/sys").ok()?.to_string_lossy().trim_start_matches('/').to_string();
            Some(matching::Hwmon { dir: file_name(&dir), devpath, name })
        })
        .collect()
}

#[cfg(not(target_os = "linux"))]
fn hwmons() -> Vec<matching::Hwmon> {
    Vec::new()
}

/// Every sensor an offer's curves (and its approximation) follow, each once.
fn sources(o: &Offer) -> Vec<&Ref> {
    let mut all: Vec<&Ref> = Vec::new();
    let plans = o.plans(true);
    plans.iter().flat_map(|(_, p)| &p.inputs).for_each(|i| i.sensors(&mut all));
    let mut seen = std::collections::BTreeSet::new();
    all.retain(|r| seen.insert(r.id.clone()));
    all
}

/// One offer as the page shows it: the translation plus the suggested
/// channel of each fan and Candela sensor of each of its sensors.
fn offer_view(program: Program, o: &Offer, here: &Here) -> Value {
    let mut v = serde_json::to_value(o).unwrap_or_default();
    v["outputs"] = o
        .outputs
        .iter()
        .map(|r| {
            let mut x = serde_json::to_value(r).unwrap_or_default();
            x["match"] = json!(matching::channel(program, r, here));
            x
        })
        .collect();
    v["sources"] = sources(o)
        .into_iter()
        .map(|r| {
            let mut x = serde_json::to_value(r).unwrap_or_default();
            x["match"] = json!(matching::signal(program, r, here));
            x
        })
        .collect();
    let plans = o.plans(false);
    v["importable"] = json!(!plans.is_empty() && program != Program::SpeedFan);
    v["needs_accept"] = json!(plans.iter().any(|(_, p)| p.error > plan::MAX_ERROR));
    v["calculated"] = json!(o.plans(true).iter().flat_map(|(_, p)| &p.inputs).map(Input::calculated).sum::<usize>());
    v
}

/// What the page shows for a file.
fn file_view(f: &Found, here: &Here, pause: Duration) -> Value {
    let base = json!({
        "program": f.program.key(),
        "program_name": f.program.name(),
        "path": f.path.display().to_string(),
        "file": file_name(&f.path),
        "modified": f.modified,
        "backup": f.backup,
    });
    let mut v = base;
    match read(f, pause) {
        Ok(r) => {
            v["version"] = json!(r.version);
            v["newer"] = json!(r.version.is_some_and(|x| x > fanctl::NEWEST_SEEN));
            v["active"] = json!(r.active);
            v["offers"] = r.tr.offers.iter().map(|o| offer_view(f.program, o, here)).collect();
            v["idle"] = json!(r.tr.idle);
            v["notes"] = json!(r.tr.notes);
        }
        Err(why) => {
            v["problem"] = json!(why);
            v["offers"] = json!([]);
        }
    }
    v
}

/// The programs whose fan settings Candela can't read yet, where they are
/// on this PC (description 2, 3.5 to 3.8): located, never read.
#[cfg(windows)]
fn located() -> Vec<Value> {
    let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
    let mut out = Vec::new();
    let mut at = |name: &str, path: PathBuf, why: &str| {
        if path.exists() {
            out.push(json!({"program_name": name, "path": path.display().to_string(), "why": why}));
        }
    };
    if let Some(app) = env("APPDATA") {
        for v in ["CUE5", "CUE4"] {
            at("Corsair iCUE", app.join("Corsair").join(v).join("profiles"), "Where iCUE 4 and 5 keep fan curves in their profiles isn’t known yet.");
        }
        at("NZXT CAM", app.join("NZXT CAM"), "Which of NZXT CAM’s files holds the fan curves isn’t known yet.");
    }
    if let Some(data) = env("ProgramData") {
        at("ASUS Fan Xpert", data.join("ASUS").join("DIP").join("FanXpert").join("Profiles"), "The layout of Fan Xpert’s profiles isn’t known yet.");
        at("ASUS Armoury Crate", data.join("ASUS").join("armorySDK").join("AIO").join("aioFAN.xml"), "Where Armoury Crate keeps fan curves isn’t known yet.");
    }
    for root in ["ProgramFiles(x86)", "ProgramFiles"].into_iter().filter_map(env) {
        at("Lian Li L-Connect 3", root.join("Lian-Li").join("L-Connect 3"), "The layout of L-Connect 3’s exported fan settings isn’t known yet.");
        at("MSI Center", root.join("MSI").join("MSI Center"), "Where MSI Center keeps fan curves isn’t known.");
    }
    let argus = r"Software\Argotronic\Argus Monitor";
    if crate::system::win::has_key(windows::Win32::System::Registry::HKEY_CURRENT_USER, argus) {
        out.push(json!({"program_name": "Argus Monitor", "path": format!(r"HKEY_CURRENT_USER\{argus}"), "why": "Argus Monitor keeps its curves in the registry in a form that isn’t known yet."}));
    }
    out.dedup();
    out
}

#[cfg(not(windows))]
fn located() -> Vec<Value> {
    Vec::new()
}

/// What `GET /api/fans/import` answers.
fn overview(places: &Places, here: &Here, room: (usize, usize), pause: Duration) -> Value {
    let mut files: Vec<(bool, Option<u64>, Value)> = find(places)
        .iter()
        .map(|f| {
            let v = file_view(f, here, pause);
            (v["active"] == true, f.modified, v)
        })
        .collect();
    // The configuration in use first, then the newest.
    files.sort_by_key(|(active, m, _)| (std::cmp::Reverse(*active), std::cmp::Reverse(*m)));
    json!({
        "searched": places.searched(),
        "files": files.into_iter().map(|(_, _, v)| v).collect::<Vec<_>>(),
        "located": located(),
        "stop_other": STOP_OTHER,
        "room": {"curves": room.0, "calculated": room.1},
    })
}

/// How many more shared curves and calculated sensors fit.
fn room(st: &AppState) -> (usize, usize) {
    let cfg = lock(&st.config);
    (super::curves::MAX_CURVES.saturating_sub(cfg.fan_curves.len()), calculated::MAX_SENSORS.saturating_sub(cfg.calculated_sensors.len()))
}

#[derive(Deserialize)]
struct ListQuery {
    folder: Option<String>,
    #[serde(default)]
    backups: Option<String>,
}

fn yes(v: Option<&str>) -> bool {
    matches!(v, Some("1" | "true" | "yes"))
}

/// `GET /api/fans/import`.
async fn list(State(s): St, peer: Option<Peer>, Query(q): Query<ListQuery>) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    let out = blocking(move || {
        let places = Places::here(q.folder.as_deref(), yes(q.backups.as_deref()));
        overview(&places, &here(&st), room(&st), PAUSE)
    })
    .await?;
    Ok(Json(out))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AddBody {
    path: String,
    offer: String,
    name: Option<String>,
    /// The other program's sensor id → the Candela signal the user picked.
    #[serde(default)]
    sensors: BTreeMap<String, String>,
    #[serde(default)]
    approximate: bool,
    #[serde(default)]
    accept_error: bool,
    folder: Option<String>,
    #[serde(default)]
    backups: bool,
}

/// `POST /api/fans/import`: the offer read and translated again, saved as a
/// new shared curve. Only a file the search finds is read.
async fn add(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<AddBody>) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    let out = blocking(move || add_one(&st, &body, PAUSE)).await??;
    Ok(Json(out))
}

/// The Candela signal for sensor `r`: the user's pick, else a sure match.
fn signal_for(program: Program, r: &Ref, picked: &BTreeMap<String, String>, here: &Here) -> Result<String, ApiError> {
    let what = r.name.clone().unwrap_or_else(|| r.id.clone());
    if let Some(s) = picked.get(&r.id) {
        if !here.signals.iter().any(|x| x.id == *s) {
            return Err(ApiError::bad(format!("{s:?} for {what} isn’t a sensor Candela reads now")));
        }
        return Ok(s.clone());
    }
    let m = matching::signal(program, r, here);
    match m.signal {
        Some(s) if m.sure => Ok(s),
        _ => Err(ApiError::bad(format!("choose a Candela sensor for {what}{}", m.why.map_or(String::new(), |w| format!(" ({w})"))))),
    }
}

/// Makes the calculated sensor an input needs (its own inputs first) and
/// returns the signal the curve follows; `made` collects the new ids.
fn make_input(st: &AppState, program: Program, input: &Input, picked: &BTreeMap<String, String>, here: &Here, made: &mut Vec<String>) -> Result<String, ApiError> {
    match input {
        Input::Sensor(r) => signal_for(program, r, picked, here),
        Input::Calc { name, kind, inputs, offset, window_s } => {
            let signals = inputs.iter().map(|i| make_input(st, program, i, picked, here, made)).collect::<Result<Vec<_>, _>>()?;
            let new = CalcSensor { id: String::new(), name: name.clone(), kind: *kind, inputs: signals, offset: *offset, window_s: *window_s };
            let saved = calculated::add_imported(st, new).map_err(|e| ApiError::bad(format!("the calculated sensor {name:?}: {e}")))?;
            made.push(saved.id.clone());
            Ok(saved.signal())
        }
    }
}

/// A free curve name from `want`: cut to 64 characters, " (2)" on a clash
/// (7.1 step 6).
fn free_name(want: &str, taken: &[String]) -> String {
    let max = super::curves::MAX_NAME;
    let base: String = want.trim().chars().take(max).collect();
    let base = if base.is_empty() { "Imported curve".to_string() } else { base };
    let clash = |n: &str| taken.iter().any(|t| t.to_lowercase() == n.to_lowercase());
    if !clash(&base) {
        return base;
    }
    (2..)
        .map(|n| {
            let tail = format!(" ({n})");
            let head: String = base.chars().take(max - tail.chars().count()).collect();
            format!("{head}{tail}")
        })
        .find(|n| !clash(n))
        .expect("a free name")
}

fn add_one(st: &AppState, body: &AddBody, pause: Duration) -> Result<Value, ApiError> {
    let places = Places::here(body.folder.as_deref(), body.backups);
    let f = find(&places)
        .into_iter()
        .find(|f| f.path.display().to_string() == body.path)
        .ok_or_else(|| ApiError::not_found(format!("no file {} where Candela looks", body.path)))?;
    if f.program == Program::SpeedFan {
        return Err(ApiError::bad("SpeedFan’s curves can’t be imported yet: which temperature each value belongs to isn’t confirmed"));
    }
    let r = read(&f, pause).map_err(ApiError::bad)?;
    let offer = r.tr.offers.iter().find(|o| o.key == body.offer).ok_or_else(|| ApiError::not_found(format!("the file offers no {:?} now", body.offer)))?;
    let plans = offer.plans(body.approximate);
    if plans.is_empty() {
        return Err(ApiError::bad(match &offer.outcome {
            Outcome::No { why, .. } => format!("“{}” can’t be a Candela curve: {why}", offer.name),
            Outcome::Fixed { duty } => format!("“{}” is a fixed speed of {} %: set its fans to Fixed on the Cooling page", offer.name, plan::fmt(*duty)),
            Outcome::HandBack => format!("“{}” is the device’s own control: hand its fans back on the Cooling page", offer.name),
            Outcome::Curve(_) | Outcome::Highest { .. } => unreachable!("a curve has a plan"),
        }));
    }
    let error = plans.iter().map(|(_, p)| p.error).fold(0.0, f64::max);
    if error > plan::MAX_ERROR && !body.accept_error {
        return Err(ApiError::bad(format!("the curve moves by up to {} % from {}’s: accept the difference to save it", plan::fmt(error), f.program.name())));
    }
    let here = here(st);
    let (curves_left, calc_left) = room(st);
    if curves_left < plans.len() {
        let max = super::curves::MAX_CURVES;
        return Err(ApiError::bad(match plans.len() {
            1 => format!("at most {max} curves: delete one first"),
            n => format!("it needs {n} curves and {curves_left} more fit (at most {max}): delete some first"),
        }));
    }
    let need: usize = plans.iter().flat_map(|(_, p)| &p.inputs).map(Input::calculated).sum();
    if need > calc_left {
        return Err(ApiError::bad(format!("it needs {need} calculated sensors and {calc_left} more fit")));
    }
    // Every sensor matched before anything is made.
    let mut refs = Vec::new();
    plans.iter().flat_map(|(_, p)| &p.inputs).for_each(|i| i.sensors(&mut refs));
    for r in refs {
        signal_for(f.program, r, &body.sensors, &here)?;
    }
    let mut made = Vec::new();
    let mut curves: Vec<Value> = Vec::new();
    // Those made for this import, to take away again should a later one fail.
    let mut new: Vec<String> = Vec::new();
    for (name, plan) in &plans {
        let mut one = || -> Result<Value, ApiError> {
            let sensors = plan.inputs.iter().map(|i| make_input(st, f.program, i, &body.sensors, &here, &mut made)).collect::<Result<Vec<_>, _>>()?;
            let saved = lock(&st.config).fan_curves.clone();
            // (A name of the user's own is for the one curve of a plain offer.)
            let want = body.name.as_deref().filter(|_| plans.len() == 1).unwrap_or(name);
            let mut fields = Map::new();
            fields.insert("sensors".into(), json!(sensors));
            fields.insert("combine".into(), json!(plan.combine));
            fields.insert("points".into(), json!(plan.points));
            fields.insert("smooth".into(), json!(false));
            fields.insert("hysteresis".into(), json!(plan.hysteresis));
            fields.insert("response_s".into(), json!(2.0));
            // A curve of a mix that was imported already, for another fan: that one.
            if plans.len() > 1
                && let Some(c) = saved.iter().find(|c| c.name == want && c.patched(&fields).is_ok_and(|p| p == **c))
            {
                return Ok(super::curve_view(&lock(&st.config), c));
            }
            let taken: Vec<String> = saved.iter().map(|c| c.name.clone()).collect();
            fields.insert("name".into(), json!(free_name(want, &taken)));
            let c = super::create_curve(st, &fields).map_err(|e| match e {
                PutError::NotFound(m) => ApiError::not_found(m),
                PutError::Invalid(m) | PutError::NeedsAdmin(m) => ApiError::bad(m),
            })?;
            new.extend(c["id"].as_str().map(str::to_string));
            Ok(c)
        };
        match one() {
            Ok(c) => curves.push(c),
            Err(e) => {
                for id in &new {
                    let _ = super::delete_curve(st, id, false);
                }
                calculated::remove_imported(st, &made);
                return Err(e);
            }
        }
    }
    for curve in &curves {
        tracing::info!("fan curve {:?} imported from {} {} ({:?})", curve["name"], f.program.name(), f.path.display(), offer.key);
    }
    let outputs: Vec<Value> = offer
        .outputs
        .iter()
        .map(|r| {
            let mut x = serde_json::to_value(r).unwrap_or_default();
            x["match"] = json!(matching::channel(f.program, r, &here));
            x
        })
        .collect();
    Ok(json!({
        "ok": true,
        "curve": curves[0],
        "curves": curves,
        "calculated": made.iter().map(|id| format!("{}{id}", calculated::PREFIX)).collect::<Vec<_>>(),
        "outputs": outputs,
        "left_out": offer.left_out,
        "stop_other": STOP_OTHER,
    }))
}

#[cfg(test)]
pub(crate) mod tests;
