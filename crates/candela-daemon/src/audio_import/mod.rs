//! "Import from other programs" on the Audio page: the equalisers and audio
//! settings other programs saved (Equalizer APO and Peace, AutoEq files,
//! SteelSeries Sonar, Logitech G HUB, Solaar, EasyEffects), found on disk,
//! translated into Candela's audio effects and shown value by value (as found,
//! as Candela would set it, exact, approximate or left out and why); each
//! chosen one saved as a saved preset of the Audio effects (`micfx.rs`,
//! **Saved presets**), applied only when the user chooses it on a device's
//! page. The description is docs/protocols/device-settings-import.md.
//!
//! - `GET /api/audio/import`: every file found, by program, each with its
//!   items: an output's or a microphone's effects (`target` `output` or
//!   `microphone`, with the settings they would set and the device suggested:
//!   `sure: false` where the user must check, none where the user picks), a
//!   headset's own settings (`headset`: the values Candela's option would
//!   take, with a pointer to set them on the headset's page), or what is only
//!   listed (`listed`). `?folder=` looks in one more folder or file the user
//!   names (an AutoEq file, a `.peace` file, an EasyEffects preset, a copy of
//!   another PC's files). iCUE's and Synapse's folders are only located
//!   ("found, format not known", 3.7). `outputs` and `inputs` list this PC's
//!   sound devices for the pickers.
//! - `POST /api/audio/import` with `{"items": [{"path", "item", "name",
//!   "device"}], "folder"}`: reads each file again and saves each item as a
//!   saved preset (names made unique), for `device` when given. Headset
//!   settings aren't saved: the import never writes to a device (11), and
//!   Candela keeps no device settings apart from the device's own.
//!
//! The other programs' files are only read, never written, renamed, deleted or
//! locked, and the programs and their services are never started, stopped,
//! signalled or asked anything (description 11). Files are opened read-only
//! with full sharing, read at once and closed; one that doesn't parse is read
//! once more after a second (3). G HUB's and Sonar's databases are read the
//! same way into memory with their logs and parsed there
//! ([`crate::import_files::sqlite`]), so SQLite never opens the live files.
//! Equalizer APO's expressions are never evaluated.
//!
//! Every request comes from this PC, like other imports.

mod easyeffects;
mod eapo;
mod filters;
mod ghub;
mod model;
mod peace;
mod solaar;
mod sonar;
mod yaml;

use crate::import_files::{entries, file_name, modified, read_shared, with_tail};
use crate::state::{AppState, lock};
use crate::web::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc};
use axum::extract::{Query, State};
use axum::routing::get;
use axum::{Json, Router};
use candela_core::{DeviceOption, OptionKind};
use model::{HeadsetWant, Item, Line, Suggest, Target, Wanted};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

pub(crate) fn routes() -> Router<Arc<AppState>> {
    Router::new().route("/api/audio/import", get(list).post(add))
}

/// How long to wait before the one more read of a file that didn't parse (3).
const PAUSE: Duration = Duration::from_secs(1);
/// Larger text, INI, YAML and JSON files are refused unread (3, 8).
const MAX_TEXT: u64 = 4 * 1024 * 1024;
/// Larger databases are refused unread (3, 8).
const MAX_DB: u64 = 64 * 1024 * 1024;
/// Most items in one `POST`.
const MAX_ITEMS: usize = 64;
/// The sample rate bandwidths are turned into Q at: Candela doesn't read an
/// endpoint's rate (10).
const RATE: f64 = 48000.0;

/// What the page says about the other programs (description 12).
const AFTER: [&str; 4] = [
    "Equalizer APO: where it is installed, Candela doesn’t put its own audio plugin. Import the curve here, then remove Equalizer APO from that device with its own Configurator, and put Candela’s plugin on it on the device’s page.",
    "SteelSeries Sonar runs its effects on its own virtual devices: a Sonar preset used on a real output while Sonar’s routing stays on is applied twice.",
    "G HUB and Solaar set a headset’s values again whenever it connects: close them after changing the headset in Candela, or the last one to write wins.",
    "Nothing is applied by the import: a saved preset is used from a device’s page on the Audio page, with Undo.",
];

/// Where the other programs whose files aren't read may keep their settings
/// (3.7): nothing is known for these, so the page says so.
const UNKNOWN: [&str; 3] = [
    "HyperX NGENUITY and ASTRO Command Center: where they keep their settings isn’t known yet.",
    "SteelSeries GG’s own settings for Arctis headsets (other than Sonar’s presets): where they are isn’t known yet.",
    "Corsair iCUE and Razer Synapse: their equaliser files are found where they are, but their format isn’t known.",
];

/// Which program a file is from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Program {
    EqualizerApo,
    Peace,
    AutoEq,
    Sonar,
    GHub,
    Solaar,
    EasyEffects,
}

impl Program {
    fn key(self) -> &'static str {
        match self {
            Program::EqualizerApo => "equalizer_apo",
            Program::Peace => "peace",
            Program::AutoEq => "autoeq",
            Program::Sonar => "sonar",
            Program::GHub => "ghub",
            Program::Solaar => "solaar",
            Program::EasyEffects => "easyeffects",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Program::EqualizerApo => "Equalizer APO",
            Program::Peace => "Peace",
            Program::AutoEq => "AutoEq and other Equalizer APO files",
            Program::Sonar => "SteelSeries Sonar",
            Program::GHub => "Logitech G HUB",
            Program::Solaar => "Solaar",
            Program::EasyEffects => "EasyEffects",
        }
    }

    /// What of the program's settings the import can use (6.6).
    fn note(self) -> Option<&'static str> {
        Some(match self {
            Program::EqualizerApo => "Its current configuration, Peace’s included: what applies to each sound device.",
            Program::GHub => "Only G HUB’s equalisers are found in its file: a PRO X 2 headset’s, shown for you to set on the headset, and G HUB’s own 10-band equaliser. Its other headset settings (sidetone, microphone, Blue VO!CE) aren’t in it, and Candela has no settings for Logitech mice.",
            Program::Solaar => "Only a Logitech headset’s sidetone and a PRO X 2’s sidetone and auto sleep fit Candela’s settings: shown for you to set on the headset.",
            Program::EasyEffects => "Candela’s audio effects run on Windows; the presets saved here are kept for when they are used there.",
            _ => return None,
        })
    }
}

/// What kind of file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// Equalizer APO's `config.txt`.
    EapoConfig,
    /// Another Equalizer APO text file (an AutoEq result).
    EapoText,
    Peace,
    SonarDb,
    GHubDb,
    GHubJson,
    Solaar,
    EasyEffects,
}

/// A file found.
#[derive(Clone, Debug)]
struct Found {
    program: Program,
    kind: Kind,
    path: PathBuf,
    modified: Option<u64>,
}

fn found(program: Program, kind: Kind, path: PathBuf) -> Found {
    Found { program, kind, modified: modified(&path), path }
}

fn ends(path: &Path, tail: &str) -> bool {
    file_name(path).to_ascii_lowercase().ends_with(tail)
}

/// Where to look.
#[derive(Debug, Default)]
struct Places {
    /// Equalizer APO's configuration folders.
    eapo: Vec<PathBuf>,
    /// G HUB's folders (`LGHUB`).
    ghub: Vec<PathBuf>,
    /// Sonar's database folders.
    sonar: Vec<PathBuf>,
    /// Solaar's configuration folders.
    solaar: Vec<PathBuf>,
    /// EasyEffects' preset folders (`output`, `input`).
    easyeffects: Vec<PathBuf>,
    picked: Option<PathBuf>,
}

impl Places {
    /// Of this PC, and `folder`. In tests `folder` only: what is installed on the PC
    /// that runs them would be found too.
    fn here(folder: Option<&str>) -> Self {
        let programs = if cfg!(test) { Places::default() } else { Self::programs() };
        Places { picked: folder.map(str::trim).filter(|f| !f.is_empty()).map(PathBuf::from), ..programs }
    }

    /// Windows: Equalizer APO's folder from the registry (3.1), G HUB's (3.3)
    /// and Sonar's (3.4).
    #[cfg(windows)]
    fn programs() -> Self {
        use crate::system::win::reg_string;
        use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;
        let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
        let mut p = Places::default();
        for key in [r"SOFTWARE\EqualizerAPO", r"SOFTWARE\WOW6432Node\EqualizerAPO"] {
            if let Some(dir) = reg_string(HKEY_LOCAL_MACHINE, key, Some("ConfigPath")).filter(|d| !d.trim().is_empty()) {
                let dir = PathBuf::from(dir.trim());
                if !p.eapo.contains(&dir) {
                    p.eapo.push(dir);
                }
            }
        }
        if p.eapo.is_empty()
            && let Some(pf) = env("ProgramFiles")
        {
            p.eapo.push(pf.join("EqualizerAPO").join("config"));
        }
        if let Some(local) = env("LOCALAPPDATA") {
            p.ghub.push(local.join("LGHUB"));
        }
        if let Some(data) = env("ProgramData") {
            p.sonar.push(data.join("SteelSeries").join("GG").join("apps").join("sonar").join("db"));
        }
        p
    }

    /// Linux: Solaar's folder (3.5) and EasyEffects' preset folders (3.6).
    #[cfg(not(windows))]
    fn programs() -> Self {
        let mut p = Places::default();
        let home = dirs::home_dir();
        let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).or_else(|| home.as_ref().map(|h| h.join(".config")));
        let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).or_else(|| home.as_ref().map(|h| h.join(".local").join("share")));
        if let Some(c) = &config {
            p.solaar.push(c.join("solaar"));
        }
        let mut ee: Vec<PathBuf> = config.iter().chain(&data).map(|d| d.join("easyeffects")).collect();
        if let Some(h) = &home {
            let flatpak = h.join(".var").join("app").join("com.github.wwmm.easyeffects");
            ee.push(flatpak.join("config").join("easyeffects"));
            ee.push(flatpak.join("data").join("easyeffects"));
        }
        for d in ee {
            p.easyeffects.push(d.join("output"));
            p.easyeffects.push(d.join("input"));
        }
        p
    }

    fn searched(&self) -> Vec<String> {
        self.eapo.iter().chain(&self.ghub).chain(&self.sonar).chain(&self.solaar).chain(&self.easyeffects).chain(&self.picked).map(|p| p.display().to_string()).collect()
    }
}

/// Equalizer APO's files in its configuration folder: `config.txt` and
/// Peace's saved configurations (3.1, 3.2).
fn eapo_in(dir: &Path) -> Vec<Found> {
    let mut out = Vec::new();
    let config = dir.join("config.txt");
    if config.is_file() {
        out.push(found(Program::EqualizerApo, Kind::EapoConfig, config));
    }
    out.extend(entries(dir).into_iter().filter(|p| p.is_file() && ends(p, ".peace")).map(|p| found(Program::Peace, Kind::Peace, p)));
    out
}

fn ghub_in(dir: &Path) -> Vec<Found> {
    let db = dir.join("settings.db");
    if db.is_file() {
        return vec![found(Program::GHub, Kind::GHubDb, db)];
    }
    let json = dir.join("settings.json");
    if json.is_file() { vec![found(Program::GHub, Kind::GHubJson, json)] } else { Vec::new() }
}

fn sonar_in(dir: &Path) -> Vec<Found> {
    let db = dir.join("database.db");
    if db.is_file() { vec![found(Program::Sonar, Kind::SonarDb, db)] } else { Vec::new() }
}

/// Solaar's file: the YAML, else the older JSON (3.5).
fn solaar_in(dir: &Path) -> Vec<Found> {
    let yaml = dir.join("config.yaml");
    if yaml.is_file() {
        return vec![found(Program::Solaar, Kind::Solaar, yaml)];
    }
    let json = dir.join("config.json");
    if json.is_file() { vec![found(Program::Solaar, Kind::Solaar, json)] } else { Vec::new() }
}

fn easyeffects_in(dir: &Path) -> Vec<Found> {
    entries(dir).into_iter().filter(|p| p.is_file() && ends(p, ".json")).map(|p| found(Program::EasyEffects, Kind::EasyEffects, p)).collect()
}

/// Whether a text file holds Equalizer APO commands that make sound.
fn looks_like_eapo(path: &Path) -> bool {
    let Ok(bytes) = read_shared(path, MAX_TEXT, Duration::ZERO) else { return false };
    let Some(lines) = crate::import_files::text_lines(&bytes) else { return false };
    lines.iter().any(|l| {
        let t = l.trim_start();
        t.starts_with("Filter") || t.starts_with("Preamp:") || t.starts_with("GraphicEQ:") || t.starts_with("Include:")
    })
}

/// What a file the user named is.
fn kind_of_file(path: &Path) -> Option<(Program, Kind)> {
    let n = file_name(path).to_ascii_lowercase();
    Some(if n == "config.txt" {
        (Program::EqualizerApo, Kind::EapoConfig)
    } else if n.ends_with(".peace") {
        (Program::Peace, Kind::Peace)
    } else if n.ends_with(".txt") {
        (Program::AutoEq, Kind::EapoText)
    } else if n.ends_with(".yaml") || n.ends_with(".yml") {
        (Program::Solaar, Kind::Solaar)
    } else if n.ends_with(".db") {
        if n == "settings.db" { (Program::GHub, Kind::GHubDb) } else { (Program::Sonar, Kind::SonarDb) }
    } else if n.ends_with(".json") {
        let bytes = read_shared(path, MAX_TEXT, Duration::ZERO).ok()?;
        let v: Value = serde_json::from_slice(&bytes).ok()?;
        if v["output"].is_object() || v["input"].is_object() {
            (Program::EasyEffects, Kind::EasyEffects)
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
    let mut out: Vec<Found> = places.eapo.iter().flat_map(|d| eapo_in(d)).collect();
    out.extend(places.ghub.iter().flat_map(|d| ghub_in(d)));
    out.extend(places.sonar.iter().flat_map(|d| sonar_in(d)));
    out.extend(places.solaar.iter().flat_map(|d| solaar_in(d)));
    out.extend(places.easyeffects.iter().flat_map(|d| easyeffects_in(d)));
    if let Some(p) = &places.picked {
        if p.is_file() {
            if let Some((program, kind)) = kind_of_file(p) {
                out.push(found(program, kind, p.clone()));
            }
        } else if p.is_dir() {
            out.extend(eapo_in(p));
            out.extend(ghub_in(p));
            out.extend(sonar_in(p));
            out.extend(solaar_in(p));
            for d in [p.clone(), p.join("output"), p.join("input")] {
                for f in entries(&d).into_iter().filter(|f| f.is_file() && ends(f, ".json")) {
                    if kind_of_file(&f).is_some_and(|(_, k)| k == Kind::EasyEffects) {
                        out.push(found(Program::EasyEffects, Kind::EasyEffects, f));
                    }
                }
            }
            for f in entries(p).into_iter().filter(|f| f.is_file() && ends(f, ".txt")) {
                let n = file_name(&f).to_ascii_lowercase();
                if n != "config.txt" && n != "peace.txt" && looks_like_eapo(&f) {
                    out.push(found(Program::AutoEq, Kind::EapoText, f));
                }
            }
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    out.retain(|f| seen.insert(f.path.clone()));
    out
}

/// A sound device of this PC.
#[derive(Clone, Debug, Default)]
struct Sound {
    id: String,
    name: String,
    /// Whether Equalizer APO is on it; `None` where Candela can't tell.
    eapo: Option<bool>,
}

/// A headset of this PC, with its options.
#[derive(Clone, Debug)]
struct Headset {
    id: String,
    name: String,
    driver: String,
    serial: Option<String>,
    options: Vec<DeviceOption>,
}

/// This PC's devices, as the import matches them.
#[derive(Clone, Debug, Default)]
struct Here {
    outputs: Vec<Sound>,
    inputs: Vec<Sound>,
    headsets: Vec<Headset>,
}

/// Whether Equalizer APO keeps a record of endpoint `id` (it is installed
/// there, 3.1, windows-render-apo.md variant G).
#[cfg(windows)]
fn eapo_on(id: &str) -> Option<bool> {
    let guid = eapo::guid_of(id)?;
    let key = format!(r"{}\{guid}", crate::micfx_host::plan::EQUALIZER_APO_KEY);
    Some(crate::system::win::has_key(windows::Win32::System::Registry::HKEY_LOCAL_MACHINE, &key))
}

#[cfg(not(windows))]
fn eapo_on(_id: &str) -> Option<bool> {
    None
}

fn here(st: &AppState) -> Here {
    let sounds = st.audio.devices(false);
    let list = |inputs: bool| -> Vec<Sound> {
        sounds
            .as_ref()
            .map(|s| if inputs { &s.list.inputs } else { &s.list.outputs })
            .into_iter()
            .flatten()
            .map(|d| Sound { id: d.id.clone(), name: d.name.clone(), eapo: eapo_on(&d.id) })
            .collect()
    };
    let headsets = st
        .devices
        .snapshot()
        .into_iter()
        .filter(|d| [ghub::CENTURION, solaar::HIDPP].contains(&d.info.driver.as_str()))
        .map(|d| Headset { id: d.info.id, name: d.info.name, driver: d.info.driver, serial: d.info.serial, options: d.options })
        .collect();
    Here { outputs: list(false), inputs: list(true), headsets }
}

/// A file read: its items, version and notes.
#[derive(Default)]
struct Read {
    items: Vec<Item>,
    version: Option<String>,
    notes: Vec<String>,
}

/// File name without its ending.
fn stem(path: &Path) -> String {
    let n = file_name(path);
    n.rsplit_once('.').map_or(n.clone(), |(s, _)| s.to_string())
}

/// What a database's error says, with what to do (G9).
fn busy_db(program: &str, e: String) -> String {
    format!("{e}. {program} may be writing: try again, or quit {program} first")
}

/// A database and its log, read into memory (3.3, 3.4).
fn read_db(path: &Path, pause: Duration) -> Result<(Vec<u8>, Vec<u8>), String> {
    let main = read_shared(path, MAX_DB, pause)?;
    let wal_path = with_tail(path, "-wal");
    let wal = if crate::import_files::sqlite::is_sqlite(&main) && wal_path.is_file() { read_shared(&wal_path, MAX_DB, pause)? } else { Vec::new() };
    Ok((main, wal))
}

fn parse(f: &Found, here: &Here, pause: Duration) -> Result<Read, String> {
    let text = |p: &Path| read_shared(p, MAX_TEXT, pause);
    match f.kind {
        Kind::EapoConfig | Kind::EapoText => {
            let script = eapo::load(&f.path, &|p: &Path| text(p))?;
            let mut r = Read { items: eapo_items(&script, here, f), ..Read::default() };
            if script.files > 1 {
                r.notes.push(format!("{} files read with what it includes.", script.files));
            }
            Ok(r)
        }
        Kind::Peace => {
            let ini = peace::ini(&text(&f.path)?)?;
            // Peace's settings file sits beside its configurations (3.2).
            let settings = f.path.parent().map(|d| d.join("peace.ini")).filter(|p| p.is_file()).and_then(|p| text(&p).ok()).and_then(|b| peace::ini(&b).ok());
            let chain = peace::chain(&ini, peace::defaults(settings.as_ref()));
            let mut it = Item::effects(format!("peace:{}", stem(&f.path)), stem(&f.path), chain);
            it.notes.push("A Peace configuration names no device: choose the output it is for.".into());
            Ok(Read { items: vec![it], ..Read::default() })
        }
        Kind::SonarDb => {
            let (main, wal) = read_db(&f.path, pause)?;
            let items = sonar::presets(&main, &wal).map_err(|e| busy_db("Sonar", e))?;
            Ok(Read { items, ..Read::default() })
        }
        Kind::GHubDb | Kind::GHubJson => {
            let (main, wal) = if f.kind == Kind::GHubDb { read_db(&f.path, pause)? } else { (text(&f.path)?, Vec::new()) };
            let doc = crate::lighting_import::ghub_document(&main, &wal).map_err(|e| if f.kind == Kind::GHubDb { busy_db("G HUB", e) } else { e })?;
            Ok(Read { items: ghub::items(&doc), version: doc["last_run_version"].as_str().map(str::to_string), ..Read::default() })
        }
        Kind::Solaar => {
            if ends(&f.path, ".json") {
                // Description 14.
                return Err("Solaar’s older config.json, whose layout isn’t known".into());
            }
            let (version, items, refused) = solaar::read(&text(&f.path)?)?;
            let notes = refused.into_iter().map(|r| format!("Not read: {r}.")).collect();
            Ok(Read { items, version, notes })
        }
        Kind::EasyEffects => {
            let v: Value = serde_json::from_slice(&text(&f.path)?).map_err(|e| format!("not JSON: {e}"))?;
            Ok(Read { items: vec![easyeffects::read(&v, &stem(&f.path))?], ..Read::default() })
        }
    }
}

/// Reads and translates `f`; one that doesn't parse may have been caught
/// while its program saved it: one more read after `pause`, whose result
/// counts (3).
fn read(f: &Found, here: &Here, pause: Duration) -> Result<Read, String> {
    match parse(f, here, pause) {
        Ok(r) => Ok(r),
        Err(_) => {
            std::thread::sleep(pause);
            parse(f, here, pause)
        }
    }
}

/// An Equalizer APO file's items (5.1): per kind of device, what applies to
/// every device it is on, and what applies to devices it names, grouped where
/// the same.
fn eapo_items(script: &eapo::Script, here: &Here, f: &Found) -> Vec<Item> {
    let mut out = Vec::new();
    for output in [true, false] {
        let (devices, word, words) = if output { (&here.outputs, "output", "outputs") } else { (&here.inputs, "microphone", "microphones") };
        let generic = eapo::run(script, &eapo::Endpoint { name: "", guid: None, output }, RATE);
        let mut rest: Vec<&Sound> = Vec::new();
        let mut groups: Vec<(eapo::Run, Vec<&Sound>)> = Vec::new();
        for d in devices {
            let r = eapo::run(script, &eapo::Endpoint { name: &d.name, guid: eapo::guid_of(&d.id), output }, RATE);
            if r.how <= eapo::How::All || r.chain == generic.chain {
                rest.push(d);
                continue;
            }
            match groups.iter_mut().find(|(g, _)| g.chain == r.chain) {
                Some((_, list)) => list.push(d),
                None => groups.push((r, vec![d])),
            }
        }
        let kind = if output { "output" } else { "microphone" };
        // What applies to any device: playback always; microphones only when
        // the file names the capture stage (else it is the same playback curve).
        if !generic.chain.lines.is_empty() && (output || generic.staged) {
            let mut it = Item::effects(format!("eapo:{kind}:*"), format!("For any {word}"), generic.chain);
            it.notes.push(format!("Applies on every {word} Equalizer APO is installed on: the file’s lines for all devices."));
            let on: Vec<&&Sound> = rest.iter().filter(|d| d.eapo == Some(true)).collect();
            it.suggest = Some(match on.as_slice() {
                [one] => Suggest { device: Some(one.id.clone()), name: Some(one.name.clone()), sure: false, why: Some(format!("the only {word} Equalizer APO is on here: check")) },
                [] => Suggest { why: Some(format!("choose the {word}")), ..Suggest::default() },
                many => Suggest { why: Some(format!("Equalizer APO is on {} {words} here: choose one", many.len())), ..Suggest::default() },
            });
            out.push(it);
        }
        for (r, list) in groups {
            let names: Vec<&str> = list.iter().map(|d| d.name.as_str()).collect();
            let mut it = Item::effects(format!("eapo:{kind}:{}", list[0].id), format!("For {}", names.join(", ")), r.chain);
            it.suggest = Some(match (list.as_slice(), r.how) {
                ([one], eapo::How::Guid) => Suggest { device: Some(one.id.clone()), name: Some(one.name.clone()), sure: true, why: None },
                ([one], _) => Suggest { device: Some(one.id.clone()), name: Some(one.name.clone()), sure: false, why: Some("matched by its name: check".into()) },
                (_, _) => Suggest { why: Some(format!("its device lines match {} {words}: choose one", list.len())), ..Suggest::default() },
            });
            out.push(it);
        }
    }
    if out.is_empty() {
        let mut it = Item::new("eapo:none", "Nothing for this PC’s devices", Target::Listed);
        it.lines.push(Line::left_out(file_name(&f.path), None, "no line of it applies to a sound device here, or it holds no filters"));
        out.push(it);
    }
    out
}

/// The minutes a choice like "Never", "1 minute", "30 minutes" stands for.
fn minutes_of(choice: &str) -> Option<f64> {
    let t = choice.trim().to_ascii_lowercase();
    if t == "never" || t == "off" {
        return Some(0.0);
    }
    let (n, unit) = t.split_once(' ')?;
    let n: f64 = n.parse().ok()?;
    match unit.trim_end_matches('s') {
        "minute" | "min" => Some(n),
        "hour" => Some(n * 60.0),
        _ => None,
    }
}

/// A value for `option` from `want`: the value, and why it is approximate.
fn option_value(option: &DeviceOption, want: &Wanted) -> Result<(Value, Option<String>), String> {
    let refused = |e: candela_core::DeviceError| e.to_string();
    match (want, &option.kind) {
        (Wanted::Exact(v), _) => {
            let checked = option.check(v).map_err(refused)?;
            let why = (checked != *v && checked.as_f64() != v.as_f64()).then(|| format!("{v} held to the option’s range"));
            Ok((checked, why))
        }
        (Wanted::Percent(p), OptionKind::Number { min, max, step, .. }) => {
            let raw = min + p.clamp(0.0, 100.0) / 100.0 * (max - min);
            let stepped = if *step > 0.0 { min + ((raw - min) / step).round() * step } else { raw };
            let v = option.check(&json!(stepped)).map_err(refused)?;
            Ok((v, None))
        }
        (Wanted::Minutes(m), OptionKind::Choice { options }) => {
            let best = options.iter().filter_map(|o| Some((o, minutes_of(o)?))).min_by(|a, b| (a.1 - m).abs().total_cmp(&(b.1 - m).abs()));
            let (choice, at) = best.ok_or("its choices aren’t minutes")?;
            let why = (at != *m).then(|| format!("{} minutes isn’t a choice: the nearest is {choice}", model::num(*m, 0)));
            Ok((json!(choice), why))
        }
        _ => Err("the option takes another kind of value".into()),
    }
}

/// A value in words, without a device to say it in its own terms.
fn wanted_words(key: &str, w: &Wanted) -> String {
    match w {
        Wanted::Exact(Value::String(s)) => format!("{key} = {s}"),
        Wanted::Exact(v) => format!("{key} = {v}"),
        Wanted::Percent(p) => format!("{key} = {} %", model::num(*p, 0)),
        Wanted::Minutes(m) => format!("{key} = {} minutes", model::num(*m, 0)),
    }
}

/// Letters and digits only, lower case.
fn plain(s: &str) -> String {
    s.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase()
}

/// A headset item's device (5.5), lines and pointer.
fn headset_view(want: &HeadsetWant, here: &Here) -> (Suggest, Vec<Line>, String) {
    let fits: Vec<&Headset> = here.headsets.iter().filter(|h| want.drivers.contains(&h.driver.as_str())).collect();
    let by_serial = want.serial.as_deref().and_then(|s| fits.iter().find(|h| h.serial.as_deref().is_some_and(|x| x.eq_ignore_ascii_case(s))));
    let by_name = want.name.as_deref().map(plain).filter(|n| !n.is_empty()).and_then(|n| fits.iter().find(|h| plain(&h.name) == n));
    let (device, suggest) = if let Some(h) = by_serial {
        (Some(*h), Suggest { device: Some(h.id.clone()), name: Some(h.name.clone()), sure: true, why: None })
    } else if let Some(h) = by_name {
        (Some(*h), Suggest { device: Some(h.id.clone()), name: Some(h.name.clone()), sure: false, why: Some("matched by its name: check".into()) })
    } else if let ([h], None) = (fits.as_slice(), want.name.as_ref()) {
        (Some(*h), Suggest { device: Some(h.id.clone()), name: Some(h.name.clone()), sure: false, why: Some("the only headset here these settings fit: check".into()) })
    } else if fits.is_empty() {
        (None, Suggest { why: Some("no headset these settings fit is here now".into()), ..Suggest::default() })
    } else {
        (None, Suggest { why: Some("Candela can’t tell which of the headsets here it is".into()), ..Suggest::default() })
    };
    let mut lines = Vec::new();
    for o in &want.settings {
        let Some(h) = device else {
            lines.push(Line::exact(o.found.clone(), None, wanted_words(o.key, &o.value)));
            continue;
        };
        let Some(option) = h.options.iter().find(|x| x.key == o.key) else {
            lines.push(Line::left_out(o.found.clone(), None, format!("{} has no such setting now (it may be switched off)", h.name)));
            continue;
        };
        match option_value(option, &o.value) {
            Ok((v, why)) => {
                let shown = match &v {
                    Value::String(t) => t.clone(),
                    Value::Number(n) => n.as_f64().map_or_else(|| n.to_string(), |x| model::num(x, 2)),
                    other => other.to_string(),
                };
                let unit = match &option.kind {
                    OptionKind::Number { unit, .. } if !unit.is_empty() => format!(" {unit}"),
                    _ => String::new(),
                };
                let candela = format!("{} = {shown}{unit}", option.label);
                lines.push(match why {
                    Some(w) => Line::approx(o.found.clone(), None, candela, w),
                    None => Line::exact(o.found.clone(), None, candela),
                });
            }
            Err(why) => lines.push(Line::left_out(o.found.clone(), None, why)),
        }
    }
    let kept = device.is_some_and(|h| want.settings.iter().any(|o| h.options.iter().any(|x| x.key == o.key && x.on_device)));
    let pointer = format!(
        "Set {} yourself on the headset’s page in Candela (its Headset settings): the import never writes to a headset.{}",
        if want.settings.len() == 1 { "it" } else { "these" },
        if kept { " The headset keeps some of them itself: changing them there writes its memory, as any change you make does." } else { "" }
    );
    (suggest, lines, pointer)
}

/// One item as the page shows it.
fn item_view(it: &Item, here: &Here) -> Value {
    let mut lines = it.chain.as_ref().map(|c| c.lines.clone()).unwrap_or_default();
    lines.extend(it.lines.iter().cloned());
    let mut notes = it.notes.clone();
    if let Some(c) = &it.chain {
        notes.extend(c.notes.iter().cloned());
    }
    let mut v = json!({
        "key": it.key,
        "name": it.name,
        "target": it.target,
        "labels": it.labels,
        "problem": it.problem,
        "importable": it.importable(),
        "settings": it.chain.as_ref().map(|c| Value::Object(c.patch())),
        "enabled": it.chain.as_ref().and_then(|c| c.enabled),
        "match": it.suggest,
    });
    if let Some(want) = &it.headset {
        let (m, mut more, pointer) = headset_view(want, here);
        more.extend(lines);
        lines = more;
        v["match"] = json!(m);
        v["pointer"] = json!(pointer);
    }
    v["lines"] = json!(lines);
    v["notes"] = json!(notes);
    v
}

fn file_view(f: &Found, here: &Here, pause: Duration) -> Value {
    let mut v = json!({
        "program": f.program.key(),
        "program_name": f.program.name(),
        "path": f.path.display().to_string(),
        "file": file_name(&f.path),
        "modified": f.modified,
    });
    match read(f, here, pause) {
        Ok(r) => {
            v["version"] = json!(r.version);
            v["notes"] = json!(r.notes);
            v["items"] = r.items.iter().map(|i| item_view(i, here)).collect();
        }
        Err(why) => {
            v["problem"] = json!(why);
            v["items"] = json!([]);
        }
    }
    v
}

/// The programs whose audio files Candela can't read, where they are on this
/// PC (3.7): located, never read.
#[cfg(windows)]
fn located() -> Vec<Value> {
    let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
    let mut out = Vec::new();
    let mut at = |name: &str, path: PathBuf| {
        if path.exists() {
            out.push(json!({"program_name": name, "path": path.display().to_string(), "why": "settings found, format not known"}));
        }
    };
    if let Some(app) = env("APPDATA") {
        at("Corsair iCUE (equaliser presets)", app.join("Corsair").join("CUE5").join("eq_presets"));
    }
    if let Some(data) = env("ProgramData") {
        at("Razer Synapse", data.join("Razer").join("Synapse3"));
        at("Razer Synapse", data.join("Razer").join("Razer Central").join("Accounts"));
    }
    out
}

#[cfg(not(windows))]
fn located() -> Vec<Value> {
    Vec::new()
}

/// What `GET /api/audio/import` answers.
fn overview(places: &Places, here: &Here, pause: Duration) -> Value {
    let mut by: BTreeMap<Program, Vec<(Option<u64>, Value)>> = BTreeMap::new();
    for f in find(places) {
        by.entry(f.program).or_default().push((f.modified, file_view(&f, here, pause)));
    }
    let programs: Vec<Value> = by
        .into_iter()
        .map(|(p, mut files)| {
            files.sort_by_key(|(m, _)| std::cmp::Reverse(*m));
            json!({"program": p.key(), "program_name": p.name(), "note": p.note(), "files": files.into_iter().map(|(_, v)| v).collect::<Vec<_>>()})
        })
        .collect();
    let sounds = |l: &[Sound]| l.iter().map(|d| json!({"id": d.id, "name": d.name, "equalizer_apo": d.eapo})).collect::<Vec<_>>();
    json!({
        "searched": places.searched(),
        "programs": programs,
        "located": located(),
        "unknown": UNKNOWN,
        "outputs": sounds(&here.outputs),
        "inputs": sounds(&here.inputs),
        "after": AFTER,
    })
}

#[derive(Deserialize)]
struct ListQuery {
    folder: Option<String>,
}

/// `GET /api/audio/import`.
async fn list(State(s): St, peer: Option<Peer>, Query(q): Query<ListQuery>) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    let out = blocking(move || overview(&Places::here(q.folder.as_deref()), &here(&st), PAUSE)).await?;
    Ok(Json(out))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AddItem {
    path: String,
    item: String,
    name: Option<String>,
    /// The sound device it is for; none: any.
    device: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AddBody {
    items: Vec<AddItem>,
    folder: Option<String>,
}

/// `POST /api/audio/import`: each item read and translated again, saved as a
/// saved preset. Only files the search finds are read.
async fn add(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<AddBody>) -> ApiResult {
    from_this_pc(peer)?;
    if body.items.is_empty() {
        return Err(ApiError::bad("choose at least one item to import"));
    }
    if body.items.len() > MAX_ITEMS {
        return Err(ApiError::bad(format!("at most {MAX_ITEMS} items at once")));
    }
    let st = Arc::clone(&s);
    let out = blocking(move || add_all(&st, &body, PAUSE)).await??;
    Ok(Json(out))
}

/// A free preset name from `want`: cut to the longest name, " (2)" on a clash.
fn free_name(want: &str, taken: &[String]) -> String {
    let max = crate::micfx::MAX_SAVED_NAME;
    let base: String = want.trim().chars().take(max).collect();
    let base = if base.is_empty() { "Imported".to_string() } else { base };
    let clash = |n: &str| taken.iter().any(|t| t.to_lowercase() == n.to_lowercase());
    if !clash(&base) {
        return base;
    }
    (2..)
        .map(|n| {
            let tail = format!(" ({n})");
            let head: String = base.chars().take(max - tail.chars().count()).collect();
            format!("{}{tail}", head.trim_end())
        })
        .find(|n| !clash(n))
        .expect("a free name")
}

/// One item: the preset to save.
fn build(item: &AddItem, files: &[Found], here: &Here, pause: Duration) -> Result<crate::micfx::Saved, String> {
    let f = files.iter().find(|f| f.path.display().to_string() == item.path).ok_or_else(|| format!("no file {} where Candela looks", item.path))?;
    let r = read(f, here, pause)?;
    let it = r.items.iter().find(|i| i.key == item.item).ok_or_else(|| format!("the file holds no {:?} now", item.item))?;
    let output = match it.target {
        Target::Output => true,
        Target::Microphone => false,
        Target::Headset => return Err(format!("“{}”: a headset’s own settings are set on the headset’s page, not imported", it.name)),
        Target::Listed => return Err(format!("“{}”: nothing of it fits Candela", it.name)),
    };
    if let Some(p) = &it.problem {
        return Err(format!("“{}”: {p}", it.name));
    }
    let chain = it.chain.as_ref().filter(|c| c.importable()).ok_or_else(|| format!("“{}”: nothing of it can be imported", it.name))?;
    if let Some(d) = &item.device {
        let list = if output { &here.outputs } else { &here.inputs };
        if !list.iter().any(|x| x.id == *d) {
            return Err(format!("{d:?} isn’t {} Candela lists now", if output { "an output" } else { "a microphone" }));
        }
    }
    let saved = crate::micfx::Saved {
        name: item.name.clone().unwrap_or_else(|| it.name.clone()),
        output,
        from: format!("{}: {}", f.program.name(), f.path.display()),
        device: item.device.clone(),
        settings: chain.patch(),
        enabled: chain.enabled,
    };
    saved.check()?;
    Ok(saved)
}

fn add_all(st: &AppState, body: &AddBody, pause: Duration) -> Result<Value, ApiError> {
    let files = find(&Places::here(body.folder.as_deref()));
    let here = here(st);
    let mut results = Vec::new();
    let mut saved = 0;
    for item in &body.items {
        match build(item, &files, &here, pause) {
            Ok(mut preset) => {
                let name = {
                    let mut cfg = lock(&st.config);
                    if cfg.micfx_saved.len() >= crate::micfx::MAX_SAVED {
                        results.push(json!({"path": item.path, "item": item.item, "ok": false, "error": format!("Candela keeps at most {} saved presets: remove some on a device’s page first", crate::micfx::MAX_SAVED)}));
                        continue;
                    }
                    let taken: Vec<String> = cfg.micfx_saved.iter().map(|p| p.name.clone()).collect();
                    preset.name = free_name(&preset.name, &taken);
                    cfg.micfx_saved.push(preset.clone());
                    preset.name
                };
                saved += 1;
                tracing::info!("audio preset {name:?} imported from {} ({})", item.path, item.item);
                results.push(json!({"path": item.path, "item": item.item, "ok": true, "name": name, "output": preset.output}));
            }
            Err(why) => results.push(json!({"path": item.path, "item": item.item, "ok": false, "error": why})),
        }
    }
    if saved > 0 {
        st.save_config();
    } else {
        let why: Vec<String> = results.iter().filter_map(|r| r["error"].as_str().map(str::to_string)).collect();
        return Err(ApiError::bad(why.join("; ")));
    }
    Ok(json!({"ok": true, "saved": saved, "results": results}))
}

#[cfg(test)]
pub(crate) mod tests;
