//! The games installed on this PC, found from the stores' own files: Steam's app
//! manifests (`steamapps/appmanifest_<app>.acf`) and the Epic Games Launcher's
//! (`Manifests/*.item`). Each game comes with the programs in its folder that most
//! likely are the game, so the user can pick it by name rather than type
//! `cs2.exe`.
//!
//! Only files on disk are read, never a running game (anti-cheat): no process is
//! opened, nothing is run.
//!
//! Walking the games' folders is the slow part (up to 4,000 entries each, many
//! seconds from a hard disk). [`Folders`] keeps what was found in them, so the next
//! look walks only those of games that are new or updated.

use crate::appinfo;
use crate::installed::{steam_libraries, vdf_value};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// How deep under a game's folder programs are looked for.
const MAX_DEPTH: usize = 4;
/// How many folder entries are read at most for one game.
const MAX_ENTRIES: usize = 4000;
/// How many programs one game names at most.
const MAX_PROGRAMS: usize = 6;
/// Largest manifest read (they are a few kB).
const MAX_MANIFEST: u64 = 1 << 20;

/// How long what was found in a game's folder is believed at most: a game may bring
/// programs of its own that its store knows nothing of.
const KEEP_FOLDER_S: u64 = 24 * 3600;

/// Steam apps that are tools, not games, by the start of their name.
const STEAM_TOOLS: &[&str] = &["Proton", "Steam Linux Runtime", "Steamworks Common Redistributables", "SteamVR"];
/// Steam apps that are tools, by id (228980: Steamworks Common Redistributables).
const STEAM_TOOL_APPS: &[u32] = &[228_980];

/// Programs that come with a game but aren't it, by a part of their name
/// (lowercase): installers, crash reporters, anti-cheat services, helpers.
const NOT_THE_GAME: &[&str] = &[
    "crash", "unins", "setup", "redist", "vcredist", "dxsetup", "directx", "dotnet", "install", "prereq",
    "easyanticheat", "eac_", "battleye", "beservice", "report", "cefprocess", "helper", "updater", "uploader",
    "overlay", "webview", "unitycrashhandler", "ue4prereq", "ue5prereq", "vc_redist", "dxwebsetup", "physx",
];

/// Programs beside a game that may run without it, by a part of their name
/// (lowercase): launchers, services, editors. They stay in the game's list, but
/// don't make it run.
const NOT_PLAYING: &[&str] =
    &["launcher", "service", "server", "daemon", "editor", "config", "settings", "tool", "sdk", "diagnostic"];

/// Steam apps that are programs, not games, for when Steam's own list can't be
/// read: Wallpaper Engine, Blender, OBS Studio, Lossless Scaling, Soundpad,
/// Aseprite, VTube Studio.
const STEAM_PROGRAMS: &[u32] = &[431_960, 365_670, 1_905_180, 993_090, 629_520, 431_730, 1_325_860];

/// Folders that only hold installers and runtimes, by a part of their name
/// (lowercase): not looked into, so the entries are left for the game's own.
const SKIP_FOLDERS: &[&str] = &["redist", "installer", "prereq", "directx", "dotnet", "easyanticheat", "battleye"];

/// The store a game was installed from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Store {
    Steam,
    Epic,
}

impl Store {
    /// Its name in the API: `"steam"` or `"epic"`.
    pub fn as_str(&self) -> &'static str {
        match self {
            Store::Steam => "steam",
            Store::Epic => "epic",
        }
    }
}

/// A game (or, from Steam, a program that is no game) a store installed on this PC.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledGame {
    /// Its name, as the store names it.
    pub name: String,
    pub store: Store,
    /// Its Steam app id, when it is from Steam.
    pub steam_app: Option<u32>,
    /// Its install folder.
    pub folder: PathBuf,
    /// Program file names (e.g. "cs2.exe"), the most likely game program first; at most 6.
    pub programs: Vec<String>,
    /// Whether it is a game: false for a program such as Wallpaper Engine.
    pub is_game: bool,
}

impl InstalledGame {
    /// Those of its programs that mean it runs, the most likely first: not its
    /// launchers, services and tools, and where some are named like the game (or
    /// are Unreal's shipping build), only those. Its first program when none is left.
    pub fn plays(&self) -> Vec<String> {
        let title = alnum(&self.name);
        let plain: Vec<&String> = self
            .programs
            .iter()
            .filter(|p| {
                let p = alnum(p);
                !NOT_PLAYING.iter().any(|w| p.contains(w) && !title.contains(w))
            })
            .collect();
        let alike: Vec<&String> = plain.iter().copied().filter(|p| likeness(&self.name, p) > 0).collect();
        let out = if alike.is_empty() { plain } else { alike };
        if out.is_empty() { self.programs.iter().take(1).cloned().collect() } else { out.into_iter().cloned().collect() }
    }
}

/// A folder, to tell whether a running program is in it. Paths are compared
/// without their drive, since Windows names a running program's by its volume
/// (`\Device\HarddiskVolume3\Games\...`), and without case.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// The folder's paths without the drive (as it is named, and where links lead),
    /// lowercase, with a `\` at both ends.
    folders: Vec<String>,
    /// For a folder in a Steam library, its path from `\steamapps\common\` on: it
    /// holds even where the drive has another name (a volume mounted in a folder).
    steam: Option<String>,
}

impl Place {
    /// The place of `folder` (reads where links in its path lead).
    pub fn of(folder: &Path) -> Self {
        let real = fs::canonicalize(folder).ok();
        Self::named([Some(folder), real.as_deref()].into_iter().flatten().map(|p| p.to_string_lossy().into_owned()))
    }

    fn named(paths: impl Iterator<Item = String>) -> Self {
        let mut folders: Vec<String> = Vec::new();
        for p in paths {
            let mut p = without_drive(&p);
            if !p.ends_with('\\') {
                p.push('\\');
            }
            // A whole drive is no game's folder.
            if p.len() > 1 && !folders.contains(&p) {
                folders.push(p);
            }
        }
        let steam = folders
            .iter()
            .find_map(|f| f.rfind(STEAM_COMMON).map(|i| f[i..].to_string()))
            .filter(|s| s.len() > STEAM_COMMON.len());
        Self { folders, steam }
    }

    /// Whether the program at `path` is in the folder or below it.
    pub fn holds(&self, path: &str) -> bool {
        let p = without_drive(path);
        self.folders.iter().any(|f| p.starts_with(f.as_str())) || self.steam.as_ref().is_some_and(|s| p.contains(s.as_str()))
    }
}

/// Where Steam's libraries keep the games.
const STEAM_COMMON: &str = r"\steamapps\common\";

/// A path without its drive or volume, lowercase, with `\` between its parts and
/// in front: `C:\Games\X`, `\\?\C:\Games\X` and `\Device\HarddiskVolume3\Games\X` are
/// all `\games\x`. A network path keeps its server and share.
fn without_drive(path: &str) -> String {
    let path = path.replace('/', "\\").to_lowercase();
    let mut parts: Vec<&str> = path.split('\\').filter(|p| !p.is_empty()).collect();
    let from = match parts[..] {
        // `Mup` and its like: the network; a part with `;` names the drive letter.
        ["device", _, ..] => 2,
        ["?", "unc", ..] => 2,
        ["?", drive, ..] if drive.ends_with(':') => 2,
        [drive, ..] if drive.ends_with(':') => 1,
        _ => 0,
    };
    parts.drain(..from);
    parts.retain(|p| !p.starts_with(';'));
    format!("\\{}", parts.join("\\"))
}

/// The programs found in the games' folders, by folder, to be asked again by the
/// next look.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folders(BTreeMap<String, Kept>);

/// What was found in one game's folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Kept {
    /// The game's version as its store has it, and when the folder itself changed.
    version: String,
    /// When it was walked, in seconds since 1970.
    at: u64,
    programs: Vec<String>,
}

/// One look at the installed games: what the look before it found in their folders,
/// and what this one did.
#[derive(Debug, Default)]
pub struct Look {
    before: Folders,
    now: Folders,
    walked: usize,
}

impl Look {
    /// A look that walks only the folders of games `before` doesn't know as they are.
    pub fn after(before: Folders) -> Self {
        Self { before, ..Self::default() }
    }

    /// What this look found in the folders of the games that are installed.
    pub fn found(self) -> Folders {
        self.now
    }

    /// How many folders it walked.
    pub fn walked(&self) -> usize {
        self.walked
    }

    /// The programs in `folder` of game `game`. `version`: the game's as its store
    /// has it; none while that says nothing (it is being installed), and the folder is
    /// walked.
    fn programs(&mut self, folder: &Path, game: &str, version: Option<String>) -> Vec<String> {
        let secs = |t: SystemTime| t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let now = secs(SystemTime::now());
        let key = folder.to_string_lossy().into_owned();
        let version = version.and_then(|v| {
            let changed = fs::metadata(folder).ok()?.modified().ok()?;
            Some(format!("{v} {}", secs(changed)))
        });
        let known = self.before.0.get(&key).filter(|k| {
            Some(&k.version) == version.as_ref() && k.at <= now && now - k.at < KEEP_FOLDER_S && k.programs.len() <= MAX_PROGRAMS
        });
        if let Some(k) = known {
            self.now.0.insert(key, k.clone());
            return k.programs.clone();
        }
        self.walked += 1;
        let programs = programs_of(folder, game, MAX_PROGRAMS);
        if let Some(version) = version {
            self.now.0.insert(key, Kept { version, at: now, programs: programs.clone() });
        }
        programs
    }
}

/// The games Steam installed in the libraries of the installs under
/// `steam_roots`: every app manifest but those of Steam's own tools (Proton, the
/// runtimes), once per app. Which of them are no games says Steam's own list.
pub fn steam_games(steam_roots: &[PathBuf], look: &mut Look) -> Vec<InstalledGame> {
    let mut out = Vec::new();
    let mut apps: HashSet<u32> = HashSet::new();
    let mut libraries: HashSet<PathBuf> = HashSet::new();
    for root in steam_roots {
        for lib in steam_libraries(root) {
            // The same library under two names (a link, the root listed again).
            if !libraries.insert(fs::canonicalize(&lib).unwrap_or_else(|_| lib.clone())) {
                continue;
            }
            let steamapps = lib.join("steamapps");
            let Ok(entries) = fs::read_dir(&steamapps) else { continue };
            let mut manifests: Vec<PathBuf> = entries
                .filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| {
                    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                    name.starts_with("appmanifest_") && name.ends_with(".acf")
                })
                .collect();
            manifests.sort();
            for path in manifests {
                let Some(m) = read_small(&path).and_then(|t| steam_manifest(&t)) else { continue };
                if is_steam_tool(m.app, &m.name) || apps.contains(&m.app) {
                    continue;
                }
                let folder = steamapps.join("common").join(&m.installdir);
                if !folder.is_dir() {
                    continue;
                }
                apps.insert(m.app);
                let programs = look.programs(&folder, &m.name, m.version);
                out.push(InstalledGame { name: m.name, store: Store::Steam, steam_app: Some(m.app), folder, programs, is_game: true });
            }
        }
    }
    let known = kinds(steam_roots, &apps.into_iter().collect());
    for g in &mut out {
        g.is_game = g.steam_app.is_none_or(|app| known.get(&app).copied().unwrap_or(!STEAM_PROGRAMS.contains(&app)));
    }
    out
}

/// Which of `apps` are games as the Steam installs say, the first that knows.
fn kinds(steam_roots: &[PathBuf], apps: &BTreeSet<u32>) -> BTreeMap<u32, bool> {
    let mut out: BTreeMap<u32, bool> = BTreeMap::new();
    for root in steam_roots {
        let left: BTreeSet<u32> = apps.iter().copied().filter(|a| !out.contains_key(a)).collect();
        if left.is_empty() {
            break;
        }
        out.extend(appinfo::games(root, &left));
    }
    out
}

/// What a Steam app manifest says of its app.
#[derive(Debug, PartialEq, Eq)]
struct SteamManifest {
    app: u32,
    name: String,
    installdir: String,
    /// Its build and when it was put there; none unless it is all there
    /// (`StateFlags` 4), or when the manifest doesn't say.
    version: Option<String>,
}

/// Reads `"appid"`, `"name"`, `"installdir"` and what tells the version of an app
/// manifest (the first of each: they come before its sections). None without them, or when the folder
/// isn't a plain folder name.
fn steam_manifest(text: &str) -> Option<SteamManifest> {
    let first = |key: &str| text.lines().find_map(|l| vdf_value(l, key));
    let app = first("appid")?.trim().parse().ok()?;
    let name = first("name")?.trim().to_string();
    let installdir = first("installdir")?;
    // A folder name, never a way out of the library.
    if name.is_empty() || installdir.is_empty() || installdir.contains(['/', '\\']) || installdir.contains("..") {
        return None;
    }
    let version = (first("StateFlags").as_deref() == Some("4"))
        .then(|| Some(format!("{} {}", first("buildid")?, first("LastUpdated")?)))
        .flatten();
    Some(SteamManifest { app, name, installdir, version })
}

/// Whether a Steam app is one of Steam's tools rather than a game.
fn is_steam_tool(app: u32, name: &str) -> bool {
    STEAM_TOOL_APPS.contains(&app) || STEAM_TOOLS.iter().any(|t| name.starts_with(t))
}

/// Where the Epic Games Launcher keeps its manifests:
/// `%ProgramData%\Epic\EpicGamesLauncher\Data\Manifests` on Windows, when it
/// exists. None elsewhere.
pub fn epic_manifest_dir() -> Option<PathBuf> {
    if !cfg!(windows) {
        return None;
    }
    let data = std::env::var_os("ProgramData").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
    let dir = data.join("Epic").join("EpicGamesLauncher").join("Data").join("Manifests");
    dir.is_dir().then_some(dir)
}

/// The games the Epic Games Launcher installed, from its manifests in
/// `manifest_dir`: applications in the "games" category, once per folder. The
/// program the launcher starts comes first.
pub fn epic_games(manifest_dir: &Path, look: &mut Look) -> Vec<InstalledGame> {
    let Ok(entries) = fs::read_dir(manifest_dir) else { return Vec::new() };
    let mut items: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("item")) && p.is_file())
        .collect();
    items.sort();
    let mut out: Vec<InstalledGame> = Vec::new();
    for path in items {
        let Some(item) = read_small(&path).and_then(|t| epic_item(&t)) else { continue };
        let key = item.folder.to_string_lossy().to_lowercase();
        if out.iter().any(|g| g.folder.to_string_lossy().to_lowercase() == key) {
            continue;
        }
        let mut programs: Vec<String> = item.launch.into_iter().collect();
        if item.folder.is_dir() {
            for p in look.programs(&item.folder, &item.name, item.version) {
                if programs.len() < MAX_PROGRAMS && !programs.iter().any(|q| q.eq_ignore_ascii_case(&p)) {
                    programs.push(p);
                }
            }
        }
        out.push(InstalledGame { name: item.name, store: Store::Epic, steam_app: None, folder: item.folder, programs, is_game: true });
    }
    out
}

/// What an Epic manifest says of its game.
#[derive(Debug, PartialEq, Eq)]
struct EpicItem {
    name: String,
    folder: PathBuf,
    /// The file name of the program the launcher starts.
    launch: Option<String>,
    /// `AppVersionString`; none while the install isn't whole.
    version: Option<String>,
}

/// Reads an Epic manifest (JSON): `DisplayName`, `InstallLocation` and the file
/// name of `LaunchExecutable`. None for what isn't a game: `bIsApplication`
/// false, or `AppCategories` without `"games"`.
fn epic_item(text: &str) -> Option<EpicItem> {
    let v: Value = serde_json::from_str(text).ok()?;
    if v.get("bIsApplication").and_then(Value::as_bool) == Some(false) {
        return None;
    }
    if let Some(cats) = v.get("AppCategories").and_then(Value::as_array)
        && !cats.iter().any(|c| c.as_str().is_some_and(|c| c.eq_ignore_ascii_case("games")))
    {
        return None;
    }
    let name = v.get("DisplayName")?.as_str()?.trim().to_string();
    let folder = v.get("InstallLocation")?.as_str()?.trim();
    if name.is_empty() || folder.is_empty() {
        return None;
    }
    let launch = v
        .get("LaunchExecutable")
        .and_then(Value::as_str)
        .and_then(|l| l.rsplit(['/', '\\']).next())
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_string);
    let whole = v.get("bIsIncompleteInstall").and_then(Value::as_bool) != Some(true);
    let version = v.get("AppVersionString").and_then(Value::as_str).filter(|_| whole).map(str::to_string);
    Some(EpicItem { name, folder: PathBuf::from(folder), launch, version })
}

/// A file's text, when it is small enough to be a manifest.
fn read_small(path: &Path) -> Option<String> {
    if fs::metadata(path).ok()?.len() > MAX_MANIFEST {
        return None;
    }
    fs::read_to_string(path).ok()
}

/// A program found in a game's folder.
#[derive(Debug)]
struct Found {
    name: String,
    /// Folders below the game's folder (0: right in it).
    depth: usize,
    size: u64,
}

/// The programs (see [`is_program`]) in `folder` that may be game `game`, the most likely
/// first, at most `max`. Installers, crash reporters and the like are left out, by a
/// word that isn't in the game's own name too.
fn programs_of(folder: &Path, game: &str, max: usize) -> Vec<String> {
    let mut found = walk(folder);
    let title = alnum(game);
    found.retain(|f| {
        let lower = f.name.to_lowercase();
        !NOT_THE_GAME.iter().any(|j| lower.contains(j) && !title.contains(j))
    });
    found.sort_by(|a, b| {
        score(game, b)
            .cmp(&score(game, a))
            .then(b.size.cmp(&a.size))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    let mut out: Vec<String> = Vec::new();
    for f in found {
        if out.len() == max {
            break;
        }
        if !out.iter().any(|o| o.eq_ignore_ascii_case(&f.name)) {
            out.push(f.name);
        }
    }
    out
}

/// The programs in `folder` and below, the shallowest folders first: at most
/// [`MAX_DEPTH`] folders down and [`MAX_ENTRIES`] entries read.
fn walk(folder: &Path) -> Vec<Found> {
    let mut out = Vec::new();
    let mut queue: VecDeque<(PathBuf, usize)> = VecDeque::from([(folder.to_path_buf(), 0)]);
    let mut read = 0usize;
    while let Some((dir, depth)) = queue.pop_front() {
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        let mut subdirs = Vec::new();
        for e in entries.filter_map(Result::ok) {
            read += 1;
            if read > MAX_ENTRIES {
                return out;
            }
            // Links are not followed: they could lead anywhere, or in a circle.
            let Ok(kind) = e.file_type() else { continue };
            let name = e.file_name().to_string_lossy().into_owned();
            if kind.is_dir() {
                let lower = name.to_lowercase();
                if depth < MAX_DEPTH && !SKIP_FOLDERS.iter().any(|s| lower.contains(s)) {
                    subdirs.push(e.path());
                }
            } else if kind.is_file() && is_program(&e.path(), &name) {
                let size = e.metadata().map(|m| m.len()).unwrap_or(0);
                out.push(Found { name, depth, size });
            }
        }
        // In name order, so what is read before the limit is always the same.
        subdirs.sort();
        queue.extend(subdirs.into_iter().map(|d| (d, depth + 1)));
    }
    out
}

/// Whether file `name` at `path` is a program: a Windows one (`*.exe`), and on
/// Linux also a native one (allowed to run and starting with ELF's mark), not a
/// library (`*.so`).
fn is_program(path: &Path, name: &str) -> bool {
    if Path::new(name).extension().is_some_and(|x| x.eq_ignore_ascii_case("exe")) {
        return true;
    }
    #[cfg(target_os = "linux")]
    {
        use std::io::Read;
        use std::os::unix::fs::PermissionsExt;
        let lower = name.to_lowercase();
        if lower.ends_with(".so") || lower.contains(".so.") {
            return false;
        }
        if !fs::metadata(path).is_ok_and(|m| m.permissions().mode() & 0o111 != 0) {
            return false;
        }
        let mut mark = [0u8; 4];
        fs::File::open(path).and_then(|mut f| f.read_exact(&mut mark)).is_ok() && mark == *b"\x7fELF"
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = path;
        false
    }
}

/// Only the letters and digits of `s`, lowercase.
fn alnum(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// The words of `s` (letters and digits), lowercase.
fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect()
}

/// How much the program `file` is named like game `game`: contained either way,
/// the game's initials, a word in common; Unreal's shipping build. 0: not at all.
fn likeness(game: &str, file: &str) -> i32 {
    let lower = file.to_lowercase();
    let stem = lower.strip_suffix(".exe").unwrap_or(&lower);
    let shipping = ["-win64-shipping", "-wingdk-shipping"].iter().find(|s| stem.ends_with(*s));
    let base = shipping.map_or(stem, |s| &stem[..stem.len() - s.len()]);
    let (exe, name) = (alnum(base), alnum(game));
    let game_words = words(game);
    let initials: String = game_words.iter().filter_map(|w| w.chars().next()).collect();
    let mut score = 0;
    if exe.len() >= 2 && !name.is_empty() && (name.contains(&exe) || exe.contains(&name)) {
        score += 10;
    } else if initials.len() >= 2 && exe == initials {
        score += 8;
    } else if words(base).iter().any(|w| w.len() >= 3 && game_words.contains(w)) {
        score += 5;
    }
    if shipping.is_some() {
        score += 6;
    }
    score
}

/// How likely program `f` is game `game`: its name like the game's, not a
/// launcher, near the top of the folder.
fn score(game: &str, f: &Found) -> i32 {
    let launcher = if f.name.to_lowercase().contains("launcher") { 6 } else { 0 };
    likeness(game, &f.name) - launcher - f.depth as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("candela-library-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn file(path: &Path, size: usize) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![0u8; size]).unwrap();
    }

    fn manifest(app: u32, name: &str, dir: &str) -> String {
        format!(
            "\"AppState\"\n{{\n\t\"appid\"\t\t\"{app}\"\n\t\"name\"\t\t\"{name}\"\n\t\"installdir\"\t\t\"{dir}\"\n\t\"UserConfig\"\n\t{{\n\t\t\"name\"\t\t\"other\"\n\t}}\n}}\n"
        )
    }

    #[test]
    fn steam_manifests_are_read() {
        let m = steam_manifest(&manifest(730, "Counter-Strike 2", "Counter-Strike Global Offensive")).unwrap();
        assert_eq!(
            m,
            SteamManifest {
                app: 730,
                name: "Counter-Strike 2".into(),
                installdir: "Counter-Strike Global Offensive".into(),
                version: None
            }
        );
        for dir in ["..", "a/b", r"a\\b", "x..y", ""] {
            assert_eq!(steam_manifest(&manifest(1, "Game", dir)), None, "{dir}");
        }
        assert_eq!(steam_manifest("\"name\" \"x\"\n\"installdir\" \"x\"\n"), None, "no app id");
    }

    #[test]
    fn steam_games_are_found_once_without_steam_s_tools() {
        let root = temp("steam");
        let lib = temp("steam-lib");
        let apps = root.join("steamapps");
        fs::create_dir_all(&apps).unwrap();
        // The root listed again, and another library. (Steam doubles the backslashes.)
        let listed = |folder: &Path| folder.display().to_string().replace('\\', r"\\");
        fs::write(
            apps.join("libraryfolders.vdf"),
            format!("\"libraryfolders\"\n{{\n\"0\"\n{{\n\"path\" \"{}\"\n}}\n\"1\"\n{{\n\"path\" \"{}\"\n}}\n}}\n", listed(&root), listed(&lib)),
        )
        .unwrap();
        fs::write(apps.join("appmanifest_730.acf"), manifest(730, "Counter-Strike 2", "Counter-Strike Global Offensive")).unwrap();
        file(&apps.join("common/Counter-Strike Global Offensive/game/bin/win64/cs2.exe"), 10);
        file(&apps.join("common/Counter-Strike Global Offensive/game/bin/win64/crashhandler.exe"), 10);
        fs::write(apps.join("appmanifest_1493710.acf"), manifest(1_493_710, "Proton Experimental", "Proton - Experimental")).unwrap();
        file(&apps.join("common/Proton - Experimental/proton.exe"), 10);
        fs::write(apps.join("appmanifest_228980.acf"), manifest(228_980, "Common Stuff", "Steamworks Shared")).unwrap();
        file(&apps.join("common/Steamworks Shared/x.exe"), 10);
        // Not installed (no folder).
        fs::write(apps.join("appmanifest_440.acf"), manifest(440, "Team Fortress 2", "Team Fortress 2")).unwrap();
        // The same app in the other library: once.
        let other = lib.join("steamapps");
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("appmanifest_730.acf"), manifest(730, "Counter-Strike 2", "cs")).unwrap();
        file(&other.join("common/cs/cs2.exe"), 10);
        fs::write(other.join("appmanifest_570.acf"), manifest(570, "Dota 2", "dota 2 beta")).unwrap();
        file(&other.join("common/dota 2 beta/game/bin/win64/dota2.exe"), 10);

        let games = steam_games(&[root.clone(), root.clone()], &mut Look::default());
        let summary: Vec<(&str, Option<u32>, Vec<&str>)> =
            games.iter().map(|g| (g.name.as_str(), g.steam_app, g.programs.iter().map(String::as_str).collect())).collect();
        assert_eq!(summary, vec![("Counter-Strike 2", Some(730), vec!["cs2.exe"]), ("Dota 2", Some(570), vec!["dota2.exe"])]);
        assert_eq!(games[0].store, Store::Steam);
        assert_eq!(games[0].folder, apps.join("common/Counter-Strike Global Offensive"));
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&lib);
    }

    /// Games made for Linux: their programs have no `.exe`; libraries, scripts and
    /// files that may not run are no programs.
    #[cfg(target_os = "linux")]
    #[test]
    fn linux_games_are_found_by_their_native_programs() {
        use std::os::unix::fs::PermissionsExt;
        let root = temp("linux-games");
        let apps = root.join("steamapps");
        fs::create_dir_all(&apps).unwrap();
        let elf = |path: &Path, run: bool| {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b"\x7fELF\x02\x01\x01\0rest").unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(if run { 0o755 } else { 0o644 })).unwrap();
        };
        fs::write(apps.join("appmanifest_427520.acf"), manifest(427_520, "Factorio", "Factorio")).unwrap();
        elf(&apps.join("common/Factorio/bin/x64/factorio"), true);
        elf(&apps.join("common/Factorio/lib/libsteam_api.so"), true);
        elf(&apps.join("common/Factorio/bin/x64/data.bin"), false);
        let script = apps.join("common/Factorio/start.sh");
        fs::write(&script, b"#!/bin/sh\n").unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(apps.join("appmanifest_730.acf"), manifest(730, "Counter-Strike 2", "Counter-Strike Global Offensive")).unwrap();
        elf(&apps.join("common/Counter-Strike Global Offensive/game/bin/linuxsteamrt64/cs2"), true);
        let games = steam_games(std::slice::from_ref(&root), &mut Look::default());
        let summary: Vec<(&str, Vec<&str>)> = games.iter().map(|g| (g.name.as_str(), g.programs.iter().map(String::as_str).collect())).collect();
        assert_eq!(summary, vec![("Factorio", vec!["factorio"]), ("Counter-Strike 2", vec!["cs2"])]);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn only_the_folders_of_new_and_updated_games_are_walked_again() {
        let root = temp("again");
        let apps = root.join("steamapps");
        fs::create_dir_all(&apps).unwrap();
        let installed = |app: u32, flags: u32, build: u32| {
            let text = manifest(app, &format!("Game {app}"), &format!("g{app}"));
            let more = format!("\t\"StateFlags\"\t\t\"{flags}\"\n\t\"LastUpdated\"\t\t\"17\"\n\t\"buildid\"\t\t\"{build}\"\n\t\"UserConfig\"");
            fs::write(apps.join(format!("appmanifest_{app}.acf")), text.replace("\t\"UserConfig\"", &more)).unwrap();
        };
        for app in [1, 2, 3] {
            installed(app, 4, 100);
            file(&apps.join(format!("common/g{app}/bin/game{app}.exe")), 10);
        }
        let look = |before: &Folders| {
            let mut look = Look::after(before.clone());
            let games = steam_games(std::slice::from_ref(&root), &mut look);
            let programs: Vec<String> = games.into_iter().map(|g| g.programs.join(" ")).collect();
            (programs, look.walked(), look.found())
        };
        let (programs, walked, first) = look(&Folders::default());
        assert_eq!((programs.join(", ").as_str(), walked), ("game1.exe, game2.exe, game3.exe", 3));
        // Nothing changed: read from what is kept, also after it was in a file.
        let first: Folders = serde_json::from_str(&serde_json::to_string(&first).unwrap()).unwrap();
        file(&apps.join("common/g1/bin/other1.exe"), 10);
        let (programs, walked, again) = look(&first);
        assert_eq!((programs.join(", ").as_str(), walked), ("game1.exe, game2.exe, game3.exe", 0));
        assert_eq!(again, first);
        // Updated by Steam; one being updated, which isn't kept; one gone.
        installed(1, 4, 101);
        installed(2, 1026, 100);
        fs::remove_file(apps.join("appmanifest_3.acf")).unwrap();
        let (programs, walked, third) = look(&first);
        assert_eq!((programs.join(", ").as_str(), walked), ("game1.exe other1.exe, game2.exe", 2));
        assert_eq!(third.0.len(), 1);
        // What is a day old is walked again, and what a wrong clock dated later.
        for at in [1, u64::MAX] {
            let mut old = third.clone();
            old.0.values_mut().for_each(|k| k.at = at);
            installed(2, 4, 100);
            assert_eq!(look(&old).1, 2, "{at}");
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn steam_s_programs_that_are_no_games_are_told_apart() {
        let root = temp("kinds");
        let apps = root.join("steamapps");
        fs::create_dir_all(&apps).unwrap();
        for (app, name, exe) in [(431_960, "Wallpaper Engine", "wallpaper64"), (1_133_870, "Space Engineers 2", "SpaceEngineers2"), (77, "Some Tool", "x"), (78, "Some Demo", "y")] {
            fs::write(apps.join(format!("appmanifest_{app}.acf")), manifest(app, name, name)).unwrap();
            file(&apps.join(format!("common/{name}/{exe}.exe")), 10);
        }
        let programs = |root: &PathBuf| -> Vec<u32> {
            let mut out: Vec<u32> = steam_games(std::slice::from_ref(root), &mut Look::default()).iter().filter(|g| !g.is_game).filter_map(|g| g.steam_app).collect();
            out.sort();
            out
        };
        assert_eq!(programs(&root), [431_960], "without Steam's list: the programs known by their id");
        fs::create_dir_all(root.join("appcache")).unwrap();
        let list = |wallpaper| crate::appinfo::tests::single(41, &[(77, "Tool"), (78, "Demo"), (431_960, wallpaper), (1_133_870, "Game")]);
        fs::write(root.join("appcache/appinfo.vdf"), list("Application")).unwrap();
        assert_eq!(programs(&root), [77, 431_960]);
        fs::write(root.join("appcache/appinfo.vdf"), list("Game")).unwrap();
        assert_eq!(programs(&root), [77], "Steam's word comes before the ids");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn only_the_game_itself_means_that_it_runs() {
        let plays = |name: &str, programs: &[&str]| {
            InstalledGame {
                name: name.into(),
                store: Store::Steam,
                steam_app: None,
                folder: PathBuf::new(),
                programs: programs.iter().map(|p| p.to_string()).collect(),
                is_game: true,
            }
            .plays()
        };
        // Tools beside the game.
        assert_eq!(plays("Space Engineers 2", &["SpaceEngineers2.exe", "svgo-win.exe", "node.exe"]), ["SpaceEngineers2.exe"]);
        // A small starter and the game itself, further down.
        assert_eq!(plays("Deep Rock Galactic", &["FSD-Win64-Shipping.exe", "FSD.exe"]), ["FSD-Win64-Shipping.exe"]);
        assert_eq!(plays("Marvel Rivals", &["MarvelRivals_Launcher.exe", "Marvel-Win64-Shipping.exe"]), ["Marvel-Win64-Shipping.exe"]);
        // Nothing named like the game: any but its launcher.
        assert_eq!(plays("Baldur's Gate 3", &["bg3.exe", "bg3_dx11.exe", "LariLauncher.exe"]), ["bg3.exe", "bg3_dx11.exe"]);
        // Only a launcher known: better than nothing.
        assert_eq!(plays("X", &["XLauncher.exe"]), ["XLauncher.exe"]);
        // A word of the game's own name is no sign of a tool.
        assert_eq!(plays("Editor Quest", &["EditorQuest.exe"]), ["EditorQuest.exe"]);
        assert!(plays("X", &[]).is_empty());
    }

    #[test]
    fn a_running_program_s_path_is_compared_with_the_folder() {
        let place = |p: &[&str]| Place::named(p.iter().map(|s| s.to_string()));
        let game = place(&[r"D:\Steam\steamapps\common\SpaceEngineers2"]);
        assert!(game.holds(r"\Device\HarddiskVolume3\Steam\steamapps\common\SpaceEngineers2\Game2\SpaceEngineers2.exe"));
        assert!(game.holds(r"d:\STEAM\SteamApps\common\spaceengineers2\a.exe"));
        assert!(!game.holds(r"\Device\HarddiskVolume3\Steam\steamapps\common\SpaceEngineers2Tools\a.exe"), "another folder that starts alike");
        assert!(!game.holds(r"\Device\HarddiskVolume3\Program Files\nodejs\node.exe"));
        // A library on a volume mounted in a folder: the path begins elsewhere.
        assert!(place(&[r"C:\Mount\Lib\steamapps\common\X"]).holds(r"\Device\HarddiskVolume9\Lib\steamapps\common\X\x.exe"));
        // Another store, a slash at the end, a link's target, a network share.
        let epic = place(&["C:/Games/Fortnite/", r"\\?\E:\Real\Fortnite"]);
        assert!(epic.holds(r"\Device\HarddiskVolume2\Games\Fortnite\a\b.exe") && epic.holds(r"\Device\HarddiskVolume5\Real\Fortnite\b.exe"));
        assert!(place(&[r"\\?\UNC\nas\games\X"]).holds(r"\Device\Mup\;LanmanRedirector\;Z:0001\nas\games\X\x.exe"));
        assert!(place(&[r"\\nas\games\X"]).holds(r"\Device\Mup\nas\games\X\x.exe"));
        // A whole drive, or no folder, holds nothing.
        assert!(!place(&[r"D:\"]).holds(r"\Device\HarddiskVolume3\x.exe"));
        assert!(!place(&[]).holds(r"\x.exe"));
        assert!(!place(&[r"D:\steamapps\common"]).holds(r"\Device\HarddiskVolume3\other\steamapps\common\x\x.exe"));
    }

    #[test]
    fn helpers_are_dropped_and_the_game_comes_first() {
        let dir = temp("rank");
        for junk in [
            "UnityCrashHandler64.exe",
            "unins000.exe",
            "Redist/vc_redist.x64.exe",
            "_CommonRedist/DirectX/DXSETUP.exe",
            "EasyAntiCheat_EOS_Setup.exe",
            "BEService_x64.exe",
            "CrashReportClient.exe",
            "Engine/Binaries/Win64/CrashReportClient.exe",
        ] {
            file(&dir.join(junk), 10);
        }
        file(&dir.join("SomeTool.exe"), 50);
        file(&dir.join("DeepRockLauncher.exe"), 10);
        file(&dir.join("FSD.exe"), 10);
        file(&dir.join("FSD/Binaries/Win64/FSD-Win64-Shipping.exe"), 10);
        file(&dir.join("docs/readme.txt"), 10);
        assert_eq!(
            programs_of(&dir, "FSD", MAX_PROGRAMS),
            vec!["FSD-Win64-Shipping.exe", "FSD.exe", "SomeTool.exe", "DeepRockLauncher.exe"]
        );
        assert_eq!(programs_of(&dir, "FSD", 2).len(), 2);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_word_of_the_games_own_name_keeps_its_program() {
        let dir = temp("own-word");
        file(&dir.join("CrashBandicoot.exe"), 50);
        file(&dir.join("CrashReportClient.exe"), 10);
        file(&dir.join("unins000.exe"), 10);
        assert_eq!(
            programs_of(&dir, "Crash Bandicoot N. Sane Trilogy", MAX_PROGRAMS),
            vec!["CrashBandicoot.exe"]
        );
        assert_eq!(programs_of(&dir, "Spyro", MAX_PROGRAMS), Vec::<String>::new());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn names_initials_and_words_rank_programs() {
        let f = |name: &str, depth: usize| Found { name: name.into(), depth, size: 0 };
        assert!(score("Counter-Strike 2", &f("cs2.exe", 3)) > score("Counter-Strike 2", &f("steam_api.exe", 0)));
        assert!(score("The Witcher 3: Wild Hunt", &f("witcher3.exe", 2)) > score("The Witcher 3: Wild Hunt", &f("tool.exe", 0)));
        assert!(score("Elden Ring", &f("eldenring.exe", 1)) > score("Elden Ring", &f("start_protected_game.exe", 0)));
        assert!(score("Rocket League", &f("RocketLeague.exe", 2)) > score("Rocket League", &f("RocketLeagueLauncher.exe", 0)));
        assert!(score("Deep Rock Galactic", &f("galactic_game.exe", 1)) > score("Deep Rock Galactic", &f("tool.exe", 0)));
        // Bigger, then by name, when nothing else tells.
        let dir = temp("ties");
        file(&dir.join("b.exe"), 10);
        file(&dir.join("a.exe"), 10);
        file(&dir.join("c.exe"), 99);
        assert_eq!(programs_of(&dir, "Zzz", MAX_PROGRAMS), vec!["c.exe", "a.exe", "b.exe"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_walk_stops_at_its_depth_and_entry_limits() {
        let dir = temp("limits");
        file(&dir.join("1/2/3/4/four.exe"), 1);
        file(&dir.join("1/2/3/4/5/five.exe"), 1);
        let names: Vec<String> = walk(&dir).into_iter().map(|f| f.name).collect();
        assert_eq!(names, vec!["four.exe"]);
        // Many files before the program: it is never reached.
        let many = temp("many");
        for i in 0..MAX_ENTRIES {
            file(&many.join(format!("a/f{i:05}.txt")), 0);
        }
        file(&many.join("b/game.exe"), 1);
        file(&many.join("top.exe"), 1);
        let names: Vec<String> = walk(&many).into_iter().map(|f| f.name).collect();
        assert_eq!(names, vec!["top.exe"]);
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&many);
    }

    #[test]
    fn epic_manifests_are_read() {
        let dir = temp("epic");
        let game = temp("epic-game");
        file(&game.join("FortniteGame/Binaries/Win64/FortniteClient-Win64-Shipping.exe"), 10);
        file(&game.join("FortniteGame/Binaries/Win64/FortniteLauncher.exe"), 10);
        file(&game.join("FortniteGame/Binaries/Win64/CrashReportClient.exe"), 10);
        let item = |name: &str, launch: &str, extra: &str| {
            format!(
                r#"{{"DisplayName": "{name}", "InstallLocation": "{}", "LaunchExecutable": "{launch}"{extra}}}"#,
                game.display().to_string().replace('\\', "\\\\")
            )
        };
        fs::write(
            dir.join("A.item"),
            item("Fortnite", "FortniteGame/Binaries/Win64/FortniteClient-Win64-Shipping.exe", r#", "bIsApplication": true, "AppCategories": ["public", "games", "applications"]"#),
        )
        .unwrap();
        // The same folder again (an add-on), an application that is no game, not JSON.
        fs::write(dir.join("B.item"), item("Fortnite Extra", "x.exe", "")).unwrap();
        fs::write(dir.join("C.item"), item("Editor", "e.exe", r#", "AppCategories": ["applications"]"#)).unwrap();
        fs::write(dir.join("D.item"), item("Content", "e.exe", r#", "bIsApplication": false"#)).unwrap();
        fs::write(dir.join("E.item"), "not json").unwrap();
        fs::write(dir.join("F.txt"), item("Other", "o.exe", "")).unwrap();
        let games = epic_games(&dir, &mut Look::default());
        assert_eq!(games.len(), 1, "{games:?}");
        assert_eq!(games[0].name, "Fortnite");
        assert_eq!((games[0].store, games[0].steam_app), (Store::Epic, None));
        assert_eq!(games[0].programs, vec!["FortniteClient-Win64-Shipping.exe", "FortniteLauncher.exe"]);
        assert_eq!(Store::Epic.as_str(), "epic");

        // A game whose folder is gone still names the program the launcher starts.
        let parsed = epic_item(r#"{"DisplayName": "Gone", "InstallLocation": "Z:\\Nope", "LaunchExecutable": "Bin\\Gone.exe"}"#).unwrap();
        assert_eq!(parsed.launch.as_deref(), Some("Gone.exe"));
        assert_eq!(epic_games(&dir.join("missing"), &mut Look::default()), vec![]);
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&game);
    }
}
