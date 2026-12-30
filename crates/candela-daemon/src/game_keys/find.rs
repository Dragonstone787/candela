//! Where a game keeps its keys on this PC: the description's paths, from the user's own
//! folders, the game's folder or Steam's. Only folders on this PC count, never a network
//! share; while Candela has administrator rights no link is followed. Nothing is asked of a
//! game, and no process is opened: a running game's folder comes from what the program
//! watcher already knows.
//!
//! A game whose folder may be anywhere (`anywhere`: Star Citizen, War Thunder) is looked
//! for in this order, and the first folder that holds the file counts: where its program
//! runs from right now, where it was found last time ([`super::places`]), its launcher's
//! records, Steam, the folders its installer suggests.

use super::places::Remembered;
use candela_games::keys::{Description, FilePattern, Pick, Record, Root};
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

/// How many folder entries one look reads at most.
const MAX_ENTRIES: usize = 4000;
/// How many files of one pattern are compared at most.
const MAX_FOUND: usize = 64;
/// How much of a launcher's log is read: its end.
const LOG_TAIL: u64 = 1 << 20;
/// How many folders of a launcher's log are tried, the last first.
const LOG_FOLDERS: usize = 8;
/// What was found last in each launcher's log, by its file and the words looked for: read
/// again only when the log's time or size changed.
static LOGGED: Mutex<BTreeMap<(PathBuf, String), Logged>> = Mutex::new(BTreeMap::new());
/// A log's time and size when it was read, and the folders it named.
type Logged = (SystemTime, u64, Vec<PathBuf>);
/// Logs kept read at most.
const MAX_LOGGED: usize = 8;
/// How far above a program or a folder a record names the game's folder may be.
const LEVELS_UP: usize = 4;

/// A launcher's record in the registry: a key's value, where there is one.
pub(crate) type Registry = Box<dyn Fn(&str, &str) -> Option<String> + Send + Sync>;

/// Where to look: this PC's folders, or a made-up tree in tests.
pub(crate) struct Env {
    /// Windows' paths (`files`); elsewhere the game's own Linux paths first, then Windows'
    /// in a Steam game's Proton prefix.
    pub windows: bool,
    /// The folders of [`candela_games::keys::FOLDER_VARIABLES`] that are set.
    pub vars: BTreeMap<String, PathBuf>,
    /// The user's Documents: where Windows keeps them, and the usual place.
    pub documents: Vec<PathBuf>,
    pub home: Option<PathBuf>,
    pub steam_roots: Vec<PathBuf>,
    /// Running programs by their name (lowercase, without `.exe`) and where each runs from.
    pub running: Vec<(String, PathBuf)>,
    /// A launcher's record: the value of a registry key.
    pub registry: Registry,
    /// The places games were found last time.
    pub remembered: Remembered,
    /// Whether a folder is on this PC, not on a network share.
    pub local: fn(&Path) -> bool,
}

/// What a look found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Look {
    /// The game wasn't found on this PC.
    NotHere,
    /// The game is here, its file isn't.
    NoFile,
    Found(Found),
}

/// The file with the keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Found {
    pub path: PathBuf,
    /// Which install it is from: one of the description's words.
    pub from: Option<String>,
    pub modified: SystemTime,
    pub len: u64,
    /// The file holds part of the actions only: a stock preset, or the game's parts use
    /// other files besides (Elite).
    pub partial: bool,
}

/// Where the game's folder was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum How {
    Running,
    Remembered,
    Record,
    Steam,
    Default,
}

/// Looks for `desc`'s file.
pub(crate) fn look(env: &Env, desc: &Description) -> Look {
    let games = game_folders(env, desc);
    let account = account(env, desc);
    let (name, agree) = match &account {
        Some((name, agree)) => (Some(name.as_str()), *agree),
        None => (None, true),
    };
    let only = name.is_some() && desc.account.as_ref().is_some_and(|a| a.only);
    let done = |mut found: Found, pattern: &FilePattern| {
        found.partial = !agree || desc.partial.contains(pattern);
        Look::Found(found)
    };
    for (pattern, proton) in patterns(env, desc) {
        if only && !pattern.has_account() {
            continue;
        }
        if pattern.root == Root::Game {
            for (dir, how) in &games {
                if let Some(found) = pick(desc.pick, expand(env, dir, pattern, &desc.installs, name)) {
                    remember(env, desc, dir, *how);
                    return done(found, pattern);
                }
            }
            continue;
        }
        let found = roots(env, desc, &pattern.root, proton).iter().flat_map(|root| expand(env, root, pattern, &desc.installs, name)).collect();
        if let Some(found) = pick(desc.pick, found) {
            if let Some((dir, how)) = games.first() {
                remember(env, desc, dir, *how);
            }
            return done(found, pattern);
        }
    }
    if let Some((dir, how)) = games.first() {
        remember(env, desc, dir, *how);
        return Look::NoFile;
    }
    let running = desc.process.as_deref().is_some_and(|p| env.running.iter().any(|(name, _)| *name == bare(p)));
    let steam = desc.steam_app.is_some_and(|app| libraries(env).iter().any(|lib| lib.join("steamapps").join(format!("appmanifest_{app}.acf")).is_file()));
    let here = desc.here.iter().any(|p| user_roots(env, desc, &p.root).iter().any(|r| !expand_dirs(env, r, p).is_empty()));
    if running || steam || here { Look::NoFile } else { Look::NotHere }
}

/// The paths to look at in order, each with whether it is a Windows path in a Proton prefix.
fn patterns<'a>(env: &Env, desc: &'a Description) -> Vec<(&'a FilePattern, bool)> {
    if env.windows {
        return desc.files.iter().map(|p| (p, false)).collect();
    }
    // A path in the game's folder is the same everywhere; the user's folders on Windows
    // are in a Steam game's Proton prefix.
    let proton = desc.steam_app.is_some();
    let in_game = desc.files.iter().filter(|p| p.root == Root::Game).map(|p| (p, false));
    let in_prefix = desc.files.iter().filter(|p| proton && p.root != Root::Game).map(|p| (p, true));
    desc.files_linux.iter().map(|p| (p, false)).chain(in_game).chain(in_prefix).collect()
}

/// A program's name as the watcher names it: lowercase, without `.exe`.
pub(crate) fn bare(program: &str) -> String {
    let lower = program.trim().to_lowercase();
    lower.strip_suffix(".exe").map(str::to_string).unwrap_or(lower)
}

/// The folders a path's start stands for.
fn roots(env: &Env, desc: &Description, root: &Root, proton: bool) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    if proton {
        // The same folders in the game's Proton prefix: Windows' user is `steamuser`.
        for drive in desc.steam_app.map(|app| prefixes(env, app)).unwrap_or_default() {
            let user = drive.join("users").join("steamuser");
            match root {
                Root::Variable(v) => out.extend(match v.as_str() {
                    "USERPROFILE" => Some(user.clone()),
                    "APPDATA" => Some(user.join("AppData").join("Roaming")),
                    "LOCALAPPDATA" => Some(user.join("AppData").join("Local")),
                    "PROGRAMDATA" => Some(drive.join("ProgramData")),
                    "PROGRAMFILES" => Some(drive.join("Program Files")),
                    "PROGRAMFILES(X86)" => Some(drive.join("Program Files (x86)")),
                    _ => None,
                }),
                Root::Documents => out.extend([user.join("Documents"), user.join("My Documents")]),
                _ => {}
            }
        }
    } else {
        match root {
            Root::Variable(v) => out.extend(env.vars.get(v).cloned()),
            Root::Documents => out.extend(env.documents.iter().cloned()),
            // Linux' folders, not looked for on Windows.
            Root::Home if !env.windows => out.extend(env.home.clone()),
            Root::XdgConfig if !env.windows => out.extend(env.home.as_ref().map(|h| h.join(".config"))),
            Root::XdgData if !env.windows => out.extend(env.home.as_ref().map(|h| h.join(".local").join("share"))),
            Root::Home | Root::XdgConfig | Root::XdgData => {}
            Root::SteamUser => {
                for r in steam_roots(env) {
                    out.extend(list(env, &r.join("userdata")).into_iter().filter(|(name, dir)| name.bytes().all(|b| b.is_ascii_digit()) && dir.is_dir()).map(|(_, d)| d));
                }
            }
            Root::Game => {}
        }
    }
    let mut unique: Vec<PathBuf> = Vec::new();
    for p in out {
        if p.is_absolute() && (env.local)(&p) && !unique.contains(&p) {
            unique.push(p);
        }
    }
    unique
}

/// The folders a path of the user's starts from: on Linux, for a Steam game, Windows'
/// folders in its Proton prefix besides.
fn user_roots(env: &Env, desc: &Description, root: &Root) -> Vec<PathBuf> {
    let mut out = roots(env, desc, root, false);
    if !env.windows && desc.steam_app.is_some() {
        out.extend(roots(env, desc, root, true));
    }
    out
}

/// The `drive_c` folders of Steam app `app`'s Proton prefixes.
fn prefixes(env: &Env, app: u32) -> Vec<PathBuf> {
    libraries(env)
        .into_iter()
        .map(|lib| lib.join("steamapps").join("compatdata").join(app.to_string()).join("pfx").join("drive_c"))
        .filter(|d| d.is_dir())
        .collect()
}

/// Steam's folders on this PC, and their libraries on this PC: whether one is on a
/// network share is asked before anything in it is looked at.
fn steam_roots(env: &Env) -> impl Iterator<Item = &PathBuf> {
    env.steam_roots.iter().filter(|r| r.is_absolute() && (env.local)(r))
}

/// Steam's libraries on this PC (see [`steam_roots`]).
fn libraries(env: &Env) -> Vec<PathBuf> {
    steam_roots(env).flat_map(|r| candela_games::installed::steam_libraries(r)).filter(|lib| lib.is_absolute() && (env.local)(lib)).collect()
}

/// The game's folders that are there, in the order they count.
fn game_folders(env: &Env, desc: &Description) -> Vec<(PathBuf, How)> {
    let mut out: Vec<(PathBuf, How)> = Vec::new();
    let refuse = candela_games::files::links_refused();
    let add = |dir: PathBuf, how: How, out: &mut Vec<(PathBuf, How)>| {
        if dir.is_absolute() && (env.local)(&dir) && !linked(&dir, refuse) && is_game(env, desc, &dir) && !out.iter().any(|(d, _)| *d == dir) {
            out.push((dir, how));
        }
    };
    if desc.anywhere {
        for dir in running_folders(env, desc) {
            add(dir, How::Running, &mut out);
        }
        if let Some(dir) = env.remembered.get(&desc.id) {
            add(dir, How::Remembered, &mut out);
        }
        for r in &desc.records {
            for dir in recorded(env, desc, r) {
                add(dir, How::Record, &mut out);
            }
        }
    }
    if let Some(app) = desc.steam_app {
        for lib in libraries(env) {
            if let Some(dir) = candela_games::installed::app_folder(&lib, app) {
                add(dir, How::Steam, &mut out);
            }
        }
    }
    for p in &desc.game_folders {
        for root in roots(env, desc, &p.root, false) {
            for dir in expand_dirs(env, &root, p) {
                add(dir, How::Default, &mut out);
            }
        }
    }
    out
}

/// The game's folders its running program says: the nearest folder above the program
/// that is the game's.
fn running_folders(env: &Env, desc: &Description) -> Vec<PathBuf> {
    let Some(process) = &desc.process else { return Vec::new() };
    let name = bare(process);
    env.running.iter().filter(|(n, _)| *n == name).filter_map(|(_, path)| game_above(env, desc, path.parent()?, LEVELS_UP)).collect()
}

/// `dir` or the nearest folder above it, at most `levels` up, that is the game's.
fn game_above(env: &Env, desc: &Description, dir: &Path, levels: usize) -> Option<PathBuf> {
    let refuse = candela_games::files::links_refused();
    dir.ancestors().take(levels + 1).find(|d| d.is_absolute() && (env.local)(d) && !linked(d, refuse) && is_game(env, desc, d)).map(Path::to_path_buf)
}

/// Whether game folder `dir` is itself a link while links are refused (`refuse`, with
/// administrator rights): one that a record, a log, the place kept or a running program
/// names isn't looked into. A link above it is found when the file is read (Windows).
fn linked(dir: &Path, refuse: bool) -> bool {
    refuse && fs::symlink_metadata(dir).is_ok_and(|m| candela_core::files::is_link(&m))
}

/// The folders a launcher's record names, the likeliest first. Only those that are the
/// game's count, as [`game_folders`] checks.
fn recorded(env: &Env, desc: &Description, r: &Record) -> Vec<PathBuf> {
    if let (Some(key), Some(value)) = (&r.registry, &r.value) {
        let Some(dir) = (env.registry)(key, value).map(|v| PathBuf::from(v.trim().trim_matches('"'))) else { return Vec::new() };
        return match &r.beside {
            Some(name) => dir.parent().map(|p| p.join(name)).into_iter().collect(),
            None => vec![dir],
        };
    }
    let file = |p: &FilePattern| roots(env, desc, &p.root, false).iter().find_map(|root| expand(env, root, p, &[], None).into_iter().next());
    let named: Vec<PathBuf> = if let (Some(log), Some(words)) = (&r.log, &r.line) {
        let Some(f) = file(log) else { return Vec::new() };
        log_folders(&f, words)
    } else if let Some(p) = &r.file {
        let Some(f) = file(p) else { return Vec::new() };
        let text = candela_games::files::read_text(&f.path, 4096).unwrap_or_default();
        text.lines().next().map(|l| PathBuf::from(l.trim().trim_matches('"'))).into_iter().collect()
    } else {
        Vec::new()
    };
    // A log names the folder of one install, a helper's file maybe the game's own.
    named.iter().filter(|d| d.is_absolute()).filter_map(|d| game_above(env, desc, d, 2)).collect()
}

/// The folders log `f` names (see [`logged_folders`]), as read last while its time and
/// size stay.
fn log_folders(f: &Found, words: &str) -> Vec<PathBuf> {
    let key = (f.path.clone(), words.to_string());
    let kept = crate::state::lock(&LOGGED).get(&key).filter(|(modified, len, _)| *modified == f.modified && *len == f.len).map(|(_, _, dirs)| dirs.clone());
    kept.unwrap_or_else(|| {
        let dirs = logged_folders(&tail_of(&f.path), words);
        let mut logged = crate::state::lock(&LOGGED);
        if logged.len() >= MAX_LOGGED && !logged.contains_key(&key) {
            logged.clear();
        }
        logged.insert(key, (f.modified, f.len, dirs.clone()));
        dirs
    })
}

/// The end of a log, as text.
fn tail_of(path: &Path) -> String {
    let read = || -> std::io::Result<Vec<u8>> {
        let mut f = candela_games::files::open(path)?;
        let len = f.metadata()?.len();
        f.seek(SeekFrom::Start(len.saturating_sub(LOG_TAIL)))?;
        let mut bytes = Vec::new();
        f.take(LOG_TAIL).read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    read().map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()
}

/// The folders a launcher's log names, the last first: lines with `<words><install> from
/// (<folder>)`, as plain text or in a JSON object (launcher 2).
fn logged_folders(text: &str, words: &str) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    'lines: for line in text.lines().rev() {
        if !line.contains(words.trim()) {
            continue;
        }
        let texts: Vec<String> = match serde_json::from_str::<serde_json::Value>(line.trim()) {
            Ok(v) => strings_in(&v),
            Err(_) => vec![line.to_string()],
        };
        for t in texts {
            let Some(at) = t.find(words) else { continue };
            let rest = &t[at + words.len()..];
            let Some(from) = rest.find(" from (") else { continue };
            let after = &rest[from + " from (".len()..];
            // `Program Files (x86)` holds brackets too: the folder ends at the last.
            let Some(end) = after.rfind(')') else { continue };
            let dir = PathBuf::from(after[..end].trim());
            if !dir.as_os_str().is_empty() && !out.contains(&dir) {
                out.push(dir);
                // Enough, also in the middle of a line that names many.
                if out.len() >= LOG_FOLDERS {
                    break 'lines;
                }
            }
        }
    }
    out
}

/// Every text in a JSON value.
fn strings_in(v: &serde_json::Value) -> Vec<String> {
    match v {
        serde_json::Value::String(s) => vec![s.clone()],
        serde_json::Value::Array(a) => a.iter().flat_map(strings_in).collect(),
        serde_json::Value::Object(o) => o.values().flat_map(strings_in).collect(),
        _ => Vec::new(),
    }
}

/// Whether `dir` is the game's folder: the description's marker is in it, or its program
/// somewhere near the top, or, where the description says neither, the folder is there.
fn is_game(env: &Env, desc: &Description, dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    if let Some(marker) = &desc.marker {
        return !expand(env, dir, marker, &desc.installs, None).is_empty();
    }
    match &desc.process {
        Some(p) => {
            let hints = candela_games::installed::GameHints { process: Some(p.clone()), steam_app: None, folders: vec![dir.to_path_buf()] };
            candela_games::installed::find(&hints, &[]).exe.is_some()
        }
        None => true,
    }
}

/// Keeps the folder where a game whose folder may be anywhere was found, when it was
/// found otherwise than from the place kept or from Steam's own record.
fn remember(env: &Env, desc: &Description, dir: &Path, how: How) {
    if desc.anywhere && matches!(how, How::Running | How::Record | How::Default) {
        env.remembered.set(&desc.id, dir);
    }
}

/// What the description's account file names (an account, a preset), and whether its
/// lines agree.
fn account(env: &Env, desc: &Description) -> Option<(String, bool)> {
    let a = desc.account.as_ref()?;
    a.files.iter().find_map(|p| {
        user_roots(env, desc, &p.root).iter().find_map(|root| {
            let f = expand(env, root, p, &[], None).into_iter().next()?;
            let text = candela_games::files::read_text(&f.path, 64 << 10).ok()?;
            candela_games::keys::account_in(&text, a)
        })
    })
}

/// The file that counts of those one path found.
fn pick(how: Pick, mut found: Vec<Found>) -> Option<Found> {
    let numbers = |f: &Found| -> Vec<u64> {
        let name = f.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        name.split(|c: char| !c.is_ascii_digit()).filter(|d| !d.is_empty()).map(|d| d.parse().unwrap_or(u64::MAX)).collect()
    };
    found.sort_by(|a, b| {
        let by_numbers = if how == Pick::Highest { numbers(b).cmp(&numbers(a)) } else { std::cmp::Ordering::Equal };
        by_numbers.then_with(|| b.modified.cmp(&a.modified)).then_with(|| a.path.cmp(&b.path))
    });
    found.into_iter().next()
}

/// The entries of a folder: name and path, links left out while links are refused.
fn list(env: &Env, dir: &Path) -> Vec<(String, PathBuf)> {
    let _ = env;
    let refuse = candela_games::files::links_refused();
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<(String, PathBuf)> = entries
        .filter_map(Result::ok)
        .take(MAX_ENTRIES)
        .filter(|e| !(refuse && e.file_type().is_ok_and(|t| t.is_symlink())))
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
        .collect();
    out.sort();
    out
}

/// One step down: the entries of `dir` part `i` of `pattern` names.
fn step(env: &Env, dir: &Path, pattern: &FilePattern, i: usize, installs: &[String], account: Option<&str>) -> Vec<(PathBuf, Option<String>)> {
    let refuse = candela_games::files::links_refused();
    if pattern.is_plain(i) {
        let path = dir.join(&pattern.parts[i]);
        if let Ok(meta) = fs::symlink_metadata(&path) {
            if refuse && meta.file_type().is_symlink() {
                return Vec::new();
            }
            return vec![(path, None)];
        }
        // A case-sensitive file system: the name as Windows would take it.
    }
    list(env, dir)
        .into_iter()
        .filter_map(|(name, path)| pattern.matches(i, &name, installs, account).map(|from| (path, from.map(str::to_string))))
        .collect()
}

/// The files `pattern` names below `root`.
fn expand(env: &Env, root: &Path, pattern: &FilePattern, installs: &[String], account: Option<&str>) -> Vec<Found> {
    let mut level: Vec<(PathBuf, Option<String>)> = vec![(root.to_path_buf(), None)];
    let last = pattern.parts.len() - 1;
    for i in 0..=last {
        let mut next: Vec<(PathBuf, Option<String>)> = Vec::new();
        for (dir, from) in &level {
            for (path, found) in step(env, dir, pattern, i, installs, account) {
                let want_dir = i < last;
                let fits = if want_dir { path.is_dir() } else { fs::metadata(&path).is_ok_and(|m| m.is_file()) };
                if fits && next.len() < MAX_FOUND {
                    next.push((path, found.or_else(|| from.clone())));
                }
            }
        }
        level = next;
    }
    level
        .into_iter()
        .filter_map(|(path, from)| {
            let meta = fs::metadata(&path).ok()?;
            Some(Found { modified: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH), len: meta.len(), path, from, partial: false })
        })
        .collect()
}

/// The folders `pattern` names below `root`.
fn expand_dirs(env: &Env, root: &Path, pattern: &FilePattern) -> Vec<PathBuf> {
    let mut level: Vec<PathBuf> = vec![root.to_path_buf()];
    for i in 0..pattern.parts.len() {
        level = level.iter().flat_map(|dir| step(env, dir, pattern, i, &[], None)).map(|(p, _)| p).filter(|p| p.is_dir()).take(MAX_FOUND).collect();
    }
    level
}

/// Whether a folder is on this PC: never a network share under any of its spellings, nor
/// a device path. On Windows its drive must be a fixed or removable one; elsewhere the
/// file system it is mounted from must not be a network's (`/proc/self/mountinfo`, where
/// there is one). The path is taken as written: a link in it isn't followed to see where
/// it leads.
pub(crate) fn on_this_pc(path: &Path) -> bool {
    let text = path.to_string_lossy().replace('/', "\\");
    if text.starts_with("\\\\") || text.starts_with("\\??\\") {
        return false;
    }
    #[cfg(windows)]
    {
        drive_is_local(&text)
    }
    #[cfg(not(windows))]
    {
        path.is_absolute() && !on_share(&fs::read_to_string("/proc/self/mountinfo").unwrap_or_default(), path)
    }
}

/// File systems of network shares, as `/proc/self/mountinfo` names them.
#[cfg(not(windows))]
const NETWORK_FILE_SYSTEMS: [&str; 15] = [
    "nfs", "nfs4", "cifs", "smb3", "smbfs", "ncpfs", "afs", "9p", "ceph", "glusterfs", "lustre",
    "fuse.sshfs", "fuse.rclone", "fuse.gvfsd-fuse", "fuse.kio-fuse",
];

/// Whether `path` is on a network's file system by `mountinfo` (the text of
/// `/proc/self/mountinfo`): the mount it is in is the one with the longest mount point
/// above it, the later of two at the same point.
#[cfg(not(windows))]
fn on_share(mountinfo: &str, path: &Path) -> bool {
    let mut best: Option<(usize, &str)> = None;
    for line in mountinfo.lines() {
        // `36 35 98:0 /mnt1 /mnt/parent rw,noatime master:1 - ext3 /dev/root rw`
        let (Some(point), Some((_, after))) = (line.split(' ').nth(4), line.split_once(" - ")) else { continue };
        let Some(kind) = after.split(' ').next() else { continue };
        let point = unescaped(point);
        if path.starts_with(&point) {
            let depth = point.components().count();
            if best.is_none_or(|(d, _)| depth >= d) {
                best = Some((depth, kind));
            }
        }
    }
    best.is_some_and(|(_, kind)| NETWORK_FILE_SYSTEMS.contains(&kind))
}

/// A mount point as `mountinfo` writes it, with its escapes (`\040` for a space) read.
#[cfg(not(windows))]
fn unescaped(field: &str) -> PathBuf {
    use std::os::unix::ffi::OsStringExt;
    let b = field.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let octal = b.get(i + 1..i + 4).filter(|d| b[i] == b'\\' && d.iter().all(|c| (b'0'..=b'7').contains(c)));
        match octal {
            Some(d) => {
                out.push(d.iter().fold(0u8, |n, c| n.wrapping_mul(8).wrapping_add(c - b'0')));
                i += 4;
            }
            None => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    PathBuf::from(std::ffi::OsString::from_vec(out))
}

/// Whether the drive of a path like `C:\…` is a fixed, removable or RAM drive.
#[cfg(windows)]
fn drive_is_local(text: &str) -> bool {
    use windows::Win32::Storage::FileSystem::GetDriveTypeW;
    use windows::core::HSTRING;
    let bytes = text.as_bytes();
    if bytes.len() < 3 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' || bytes[2] != b'\\' {
        return false;
    }
    /// DRIVE_REMOVABLE, DRIVE_FIXED, DRIVE_RAMDISK.
    const LOCAL: [u32; 3] = [2, 3, 6];
    // SAFETY: a string the call only reads.
    let kind = unsafe { GetDriveTypeW(&HSTRING::from(&text[..3])) };
    LOCAL.contains(&kind)
}

/// A running program's path as Windows names it in its process list
/// (`\Device\HarddiskVolume3\Games\…`) with its drive letter (`D:\Games\…`). Only fixed
/// and removable drives; a network one gives `None`.
#[cfg(windows)]
pub(crate) fn with_drive(device_path: &str) -> Option<PathBuf> {
    use windows::Win32::Storage::FileSystem::{GetLogicalDrives, QueryDosDeviceW};
    use windows::core::HSTRING;
    if !device_path.starts_with("\\Device\\") {
        let p = PathBuf::from(device_path);
        return on_this_pc(&p).then_some(p);
    }
    // SAFETY: no arguments.
    let drives = unsafe { GetLogicalDrives() };
    for i in 0..26u8 {
        if drives & (1 << i) == 0 {
            continue;
        }
        let letter = format!("{}:", char::from(b'A' + i));
        let mut target = [0u16; 512];
        // SAFETY: a buffer of the length the call is given.
        let n = unsafe { QueryDosDeviceW(&HSTRING::from(letter.as_str()), Some(&mut target)) } as usize;
        if n == 0 {
            continue;
        }
        let end = target[..n].iter().position(|&c| c == 0).unwrap_or(n);
        let volume = String::from_utf16_lossy(&target[..end]);
        if let Some(rest) = device_path.strip_prefix(volume.as_str()).filter(|r| r.starts_with('\\')) {
            let p = PathBuf::from(format!("{letter}{rest}"));
            return on_this_pc(&p).then_some(p);
        }
    }
    None
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A made-up PC under `dir`: its folders, nothing running, no records.
    pub(crate) fn env(dir: &Path) -> Env {
        let user = dir.join("Users").join("someone");
        let vars = BTreeMap::from([
            ("USERPROFILE".to_string(), user.clone()),
            ("APPDATA".to_string(), user.join("AppData").join("Roaming")),
            ("LOCALAPPDATA".to_string(), user.join("AppData").join("Local")),
            ("PROGRAMFILES".to_string(), dir.join("Program Files")),
        ]);
        Env {
            windows: true,
            vars,
            documents: vec![user.join("OneDrive").join("Documents"), user.join("Documents")],
            home: Some(dir.join("home")),
            steam_roots: Vec::new(),
            running: Vec::new(),
            registry: Box::new(|_, _| None),
            remembered: Remembered::at(Some(dir.join("local").join("candela").join(super::super::places::FILE))),
            local: |p| on_this_pc(p) && !p.to_string_lossy().contains("SHARE"),
        }
    }

    pub(crate) fn put(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// One install of Star Citizen: its program and its packed data.
    fn sc_game(game: &Path, install: &str) {
        put(&game.join(install).join("Bin64/StarCitizen.exe"), "MZ");
        put(&game.join(install).join("Data.p4k"), "p4k");
    }

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("candela-game-keys-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn desc(id: &str) -> &'static Description {
        candela_games::keys::by_id(id).unwrap()
    }

    /// Sets a file's time, seconds after 2026-01-01.
    fn aged(path: &Path, secs: u64) {
        let t = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_767_225_600 + secs);
        fs::File::options().write(true).open(path).unwrap().set_modified(t).unwrap();
    }

    #[test]
    fn war_thunder_s_file_is_that_of_the_account_that_played_last() {
        let dir = temp("wt-account");
        let mut e = env(&dir);
        let saves = e.documents[0].join("My Games/WarThunder/Saves");
        assert_eq!(look(&e, desc("war_thunder")), Look::NotHere);
        put(&saves.join("common.blk"), "x:i=1\n");
        assert_eq!(look(&e, desc("war_thunder")), Look::NoFile, "its Saves folder is there");
        put(&saves.join("last/production/machine.blk"), "a");
        let Look::Found(f) = look(&e, desc("war_thunder")) else { panic!() };
        assert_eq!(f.path, saves.join("last/production/machine.blk"), "nobody logged in yet");
        put(&saves.join("111/production/machine.blk"), "b");
        put(&saves.join("222/production/machine.blk"), "c");
        put(&saves.join("backup/production/machine.blk"), "d");
        aged(&saves.join("111/production/machine.blk"), 10);
        aged(&saves.join("222/production/machine.blk"), 20);
        aged(&saves.join("backup/production/machine.blk"), 30);
        let Look::Found(f) = look(&e, desc("war_thunder")) else { panic!() };
        assert_eq!(f.path, saves.join("222/production/machine.blk"), "the newest of an account, not a backup's");
        put(&saves.join("lastlogin.blk"), "uid:i64=111\r\n");
        let Look::Found(f) = look(&e, desc("war_thunder")) else { panic!() };
        assert_eq!((f.path, f.from), (saves.join("111/production/machine.blk"), None), "the one lastlogin.blk names");
        // The usual Documents, where Windows keeps them elsewhere, count as well.
        e.documents.reverse();
        let Look::Found(f) = look(&e, desc("war_thunder")) else { panic!() };
        assert_eq!(f.path, saves.join("111/production/machine.blk"));
        let _ = fs::remove_dir_all(&dir);
    }

    /// A path to compare: Windows finds a folder in any spelling, and the look tries more than one.
    fn spelled(p: &Path) -> String {
        let p = p.to_string_lossy();
        if cfg!(windows) { p.replace('/', "\\").to_lowercase() } else { p.into_owned() }
    }

    #[test]
    fn star_citizen_is_found_where_its_program_runs() {
        let dir = temp("sc-running");
        let mut e = env(&dir);
        let game = dir.join("D/Games/RSI/StarCitizen");
        sc_game(&game, "LIVE");
        assert_eq!(look(&e, desc("star_citizen")), Look::NotHere, "on another drive, not running: not found");
        e.running = vec![("starcitizen".into(), game.join("LIVE/Bin64/StarCitizen.exe"))];
        assert_eq!(look(&e, desc("star_citizen")), Look::NoFile);
        assert_eq!(e.remembered.get("star_citizen"), Some(game.clone()), "kept for next time");
        put(&game.join("LIVE/USER/Client/0/Profiles/default/actionmaps.xml"), "<ActionMaps/>");
        let Look::Found(f) = look(&e, desc("star_citizen")) else { panic!() };
        assert_eq!((spelled(&f.path), f.from.as_deref()), (spelled(&game.join("LIVE/USER/Client/0/Profiles/default/actionmaps.xml")), Some("LIVE")));
        // It no longer runs: the place kept last time finds it.
        e.running.clear();
        let Look::Found(f) = look(&e, desc("star_citizen")) else { panic!() };
        assert_eq!(f.from.as_deref(), Some("LIVE"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn of_two_installs_the_one_changed_last_counts() {
        let dir = temp("sc-installs");
        let e = env(&dir);
        let game = dir.join("Program Files/Roberts Space Industries/StarCitizen");
        for install in ["LIVE", "PTU"] {
            sc_game(&game, install);
            put(&game.join(install).join("USER/Client/0/Profiles/default/actionmaps.xml"), "<ActionMaps/>");
        }
        put(&game.join("MyBackup/USER/Client/0/Profiles/default/actionmaps.xml"), "<ActionMaps/>");
        aged(&game.join("LIVE/USER/Client/0/Profiles/default/actionmaps.xml"), 100);
        aged(&game.join("PTU/USER/Client/0/Profiles/default/actionmaps.xml"), 200);
        aged(&game.join("MyBackup/USER/Client/0/Profiles/default/actionmaps.xml"), 300);
        let Look::Found(f) = look(&e, desc("star_citizen")) else { panic!() };
        assert_eq!(f.from.as_deref(), Some("PTU"), "found by its default folder; a folder of the player's own isn't an install");
        aged(&game.join("LIVE/USER/Client/0/Profiles/default/actionmaps.xml"), 400);
        let Look::Found(f) = look(&e, desc("star_citizen")) else { panic!() };
        assert_eq!(f.from.as_deref(), Some("LIVE"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_kept_place_that_is_gone_broken_or_on_a_share_is_not_used() {
        let dir = temp("sc-kept");
        let e = env(&dir);
        let file = dir.join("local/candela").join(super::super::places::FILE);
        // Broken: nothing known, and nothing breaks.
        put(&file, "{ not json");
        assert_eq!(look(&e, desc("star_citizen")), Look::NotHere);
        // On a network share.
        let share = dir.join("SHARE/StarCitizen");
        sc_game(&share, "LIVE");
        put(&share.join("LIVE/USER/Client/0/Profiles/default/actionmaps.xml"), "<ActionMaps/>");
        put(&file, &serde_json::json!({ "star_citizen": share }).to_string());
        let e = env(&dir);
        assert_eq!(look(&e, desc("star_citizen")), Look::NotHere);
        put(&file, r#"{ "star_citizen": "\\\\server\\games\\StarCitizen" }"#);
        let e = env(&dir);
        assert_eq!(e.remembered.get("star_citizen"), None, "a network path is refused when read");
        // A kept place on this PC.
        let game = dir.join("E/StarCitizen");
        sc_game(&game, "LIVE");
        put(&game.join("LIVE/USER/Client/0/Profiles/default/actionmaps.xml"), "<ActionMaps/>");
        put(&file, &serde_json::json!({ "star_citizen": game }).to_string());
        let e = env(&dir);
        assert!(matches!(look(&e, desc("star_citizen")), Look::Found(_)));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_launcher_s_record_finds_the_game() {
        let dir = temp("wt-record");
        let mut e = env(&dir);
        let game = dir.join("F/War Thunder");
        put(&game.join("win64/aces.exe"), "MZ");
        let record = game.to_string_lossy().into_owned();
        e.registry = Box::new(move |key, value| (key.starts_with("HKCU\\") && value == "InstallLocation").then(|| record.clone()));
        assert_eq!(look(&e, desc("war_thunder")), Look::NoFile, "the game is here, its file isn't");
        assert_eq!(e.remembered.get("war_thunder"), Some(game.clone()));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_launcher_s_log_and_its_registry_value_find_star_citizen() {
        let dir = temp("sc-launcher");
        let mut e = env(&dir);
        let actionmaps = "USER/Client/0/Profiles/default/actionmaps.xml";
        // Its registry value names the launcher's folder; the game is beside it.
        let library = dir.join("G/Roberts Space Industries");
        sc_game(&library.join("StarCitizen"), "LIVE");
        put(&library.join("StarCitizen/LIVE").join(actionmaps), "<ActionMaps/>");
        let launcher = library.join("RSI Launcher").to_string_lossy().into_owned();
        e.registry = Box::new(move |key, value| (key.starts_with("HKLM\\") && value == "InstallLocation").then(|| launcher.clone()));
        let Look::Found(f) = look(&e, desc("star_citizen")) else { panic!() };
        assert!(f.path.starts_with(library.join("StarCitizen")));
        // The log names another library, in a folder with brackets, as plain text and in
        // launcher 2's JSON; the last line counts, and a folder that is gone is passed by.
        let other = dir.join("H/Games (x86)/StarCitizen");
        sc_game(&other, "PTU");
        put(&other.join("PTU").join(actionmaps), "<ActionMaps/>");
        let gone = dir.join("Z/StarCitizen/LIVE");
        let json = serde_json::json!({ "t": "2026-12-20", "info": format!("[Launcher::launch] Launching Star Citizen LIVE from ({})", gone.display()) });
        let log = format!(
            "[Launcher::launch] Launching Star Citizen LIVE from ({})\n{}\nunrelated line\n{json}\n",
            library.join("StarCitizen/LIVE").display(),
            serde_json::json!({ "info": format!("Launching Star Citizen PTU from ({})", other.join("PTU").display()) }),
        );
        put(&e.vars["APPDATA"].join("rsilauncher/logs/log.log"), &log);
        let e = Env { remembered: Remembered::at(None), ..e };
        let Look::Found(f) = look(&e, desc("star_citizen")) else { panic!() };
        assert_eq!((spelled(&f.path), f.from.as_deref()), (spelled(&other.join("PTU").join(actionmaps)), Some("PTU")), "the log before the registry");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_launcher_s_log_names_folders_the_last_first() {
        let log = "x Launching Star Citizen LIVE from (C:\\A (x86)\\StarCitizen\\LIVE)\n\
                   {\"msg\":\"Launching Star Citizen PTU from (D:\\\\SC\\\\PTU)\",\"level\":\"info\"}\n\
                   Launching Star Citizen LIVE from (C:\\A (x86)\\StarCitizen\\LIVE)\n\
                   Launching Star Citizen LIVE from ()\n";
        let found = logged_folders(log, "Launching Star Citizen ");
        assert_eq!(found, vec![PathBuf::from("C:\\A (x86)\\StarCitizen\\LIVE"), PathBuf::from("D:\\SC\\PTU")]);
        assert!(logged_folders("Launching Star Citizen LIVE", "Launching Star Citizen ").is_empty());
    }

    #[test]
    fn an_install_not_on_the_list_is_not_read() {
        let dir = temp("sc-preview");
        let e = env(&dir);
        let game = dir.join("Program Files/Roberts Space Industries/StarCitizen");
        sc_game(&game, "PREVIEW");
        put(&game.join("PREVIEW/USER/Client/0/Profiles/default/actionmaps.xml"), "<ActionMaps/>");
        assert_eq!(look(&e, desc("star_citizen")), Look::NotHere, "no install of the list holds Data.p4k");
        sc_game(&game, "LIVE");
        assert_eq!(look(&e, desc("star_citizen")), Look::NoFile);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn files_in_the_user_s_folders_need_no_game_folder() {
        let dir = temp("elite");
        let e = env(&dir);
        let binds = e.vars["LOCALAPPDATA"].join("Frontier Developments/Elite Dangerous/Options/Bindings");
        put(&binds.join("Custom.4.2.binds"), "<Root/>");
        put(&binds.join("Other.3.0.binds"), "<Root/>");
        aged(&binds.join("Custom.4.2.binds"), 5);
        aged(&binds.join("Other.3.0.binds"), 50);
        let Look::Found(f) = look(&e, desc("elite")) else { panic!() };
        assert!(f.path.starts_with(&binds));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn elite_s_file_is_the_preset_its_start_file_names_in_its_highest_version() {
        let dir = temp("elite-preset");
        let mut e = env(&dir);
        let binds = e.vars["LOCALAPPDATA"].join("Frontier Developments/Elite Dangerous/Options/Bindings");
        for (name, age) in [("Custom.4.0.binds", 30), ("Custom.4.2.binds", 10), ("Custom.3.0.binds", 40), ("Mine.4.1.binds", 50), ("Custom.4.0.binds.3118330422.backup", 60)] {
            put(&binds.join(name), "<Root/>");
            aged(&binds.join(name), age);
        }
        // No start file: the player's own, its highest 4.x, though another changed later.
        let Look::Found(f) = look(&e, desc("elite")) else { panic!() };
        assert_eq!((f.path.file_name().unwrap().to_str(), f.partial), (Some("Custom.4.2.binds"), false));
        // The start file names the preset of each of the game's four parts.
        put(&binds.join("StartPreset.4.start"), "Mine\nMine\nMine\nMine");
        let Look::Found(f) = look(&e, desc("elite")) else { panic!() };
        assert_eq!((f.path.file_name().unwrap().to_str(), f.partial), (Some("Mine.4.1.binds"), false));
        // Parts with other presets: the ship's is read, and it isn't all.
        put(&binds.join("StartPreset.4.start"), "Custom\nCustom\nKeyboardMouseOnly\nKeyboardMouseOnly");
        let Look::Found(f) = look(&e, desc("elite")) else { panic!() };
        assert_eq!((f.path.file_name().unwrap().to_str(), f.partial), (Some("Custom.4.2.binds"), true));
        // A stock preset is in the game's folder (Steam's here), and holds part only.
        put(&binds.join("StartPreset.4.start"), "KeyboardMouseOnly\nKeyboardMouseOnly\nKeyboardMouseOnly\nKeyboardMouseOnly\n");
        assert_eq!(look(&e, desc("elite")), Look::NoFile, "no other file stands in for the preset named");
        let steam = dir.join("Steam");
        put(&steam.join("steamapps/appmanifest_359320.acf"), "\"AppState\"\n{\n\t\"installdir\"\t\t\"Elite Dangerous\"\n}\n");
        let game = steam.join("steamapps/common/Elite Dangerous/Products/elite-dangerous-odyssey-64");
        put(&game.join("EliteDangerous64.exe"), "MZ");
        put(&game.join("ControlSchemes/KeyboardMouseOnly.binds"), "<Root/>");
        e.steam_roots = vec![steam];
        let Look::Found(f) = look(&e, desc("elite")) else { panic!() };
        assert_eq!((f.path, f.partial), (game.join("ControlSchemes/KeyboardMouseOnly.binds"), true));
        // A start file naming no file name is no help.
        put(&binds.join("StartPreset.4.start"), "x\n../../Secret\n");
        let Look::Found(f) = look(&e, desc("elite")) else { panic!() };
        assert_eq!(f.path.file_name().unwrap().to_str(), Some("Custom.4.2.binds"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_steam_library_on_a_share_is_not_looked_into() {
        let dir = temp("share-library");
        let library = |name: &str| dir.join(name);
        // Elite in a library: its manifest, its folder, its Proton prefix with the file.
        let fill = |lib: &Path| {
            put(&lib.join("steamapps/appmanifest_359320.acf"), "\"AppState\"\n{\n\t\"installdir\"\t\t\"Elite Dangerous\"\n}\n");
            put(&lib.join("steamapps/common/Elite Dangerous/EliteDangerous64.exe"), "MZ");
            let local = lib.join("steamapps/compatdata/359320/pfx/drive_c/users/steamuser/AppData/Local");
            put(&local.join("Frontier Developments/Elite Dangerous/Options/Bindings/Custom.4.2.binds"), "<Root/>");
        };
        let steam = dir.join("steam");
        let listed = |lib: &Path| put(&steam.join("steamapps/libraryfolders.vdf"), &format!("\"libraryfolders\"\n{{\n\t\"1\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n}}\n", lib.display().to_string().replace('\\', "\\\\")));
        fill(&library("SHARE"));
        listed(&library("SHARE"));
        for windows in [true, false] {
            let mut e = env(&dir);
            e.windows = windows;
            e.steam_roots = vec![steam.clone()];
            // Asked about the library itself only, never about anything in it.
            e.local = |p| {
                let text = p.to_string_lossy();
                if let Some(at) = text.find("SHARE") {
                    assert!(!text[at..].contains(['/', '\\']), "{text} was looked at, in a library on a share");
                    return false;
                }
                on_this_pc(p)
            };
            assert_eq!(look(&e, desc("elite")), Look::NotHere, "windows: {windows}");
        }
        // The same library on this PC: found.
        fs::rename(library("SHARE"), library("local")).unwrap();
        listed(&library("local"));
        for windows in [true, false] {
            let mut e = env(&dir);
            e.windows = windows;
            e.steam_roots = vec![steam.clone()];
            match look(&e, desc("elite")) {
                Look::Found(f) => assert!(!windows && f.path.ends_with("Custom.4.2.binds"), "{f:?}"),
                other => assert!(windows && other == Look::NoFile, "{other:?}"),
            }
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn with_administrator_rights_a_game_folder_that_is_a_link_is_not_used() {
        let dir = temp("linked-game");
        let game = dir.join("elsewhere/StarCitizen");
        sc_game(&game, "LIVE");
        let named = dir.join("G/StarCitizen");
        fs::create_dir_all(named.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&game, &named).unwrap();
        assert!(linked(&named, true));
        assert!(!linked(&named, false), "without the rights a link is followed");
        assert!(!linked(&game, true));
        assert!(!linked(&dir.join("gone"), true));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_launcher_s_log_is_read_again_only_when_it_changed() {
        let dir = temp("log-again");
        let e = env(&dir);
        let log = e.vars["APPDATA"].join("rsilauncher/logs/log.log");
        let line = |d: &str| format!("Launching Star Citizen LIVE from ({})\n", dir.join(d).join("StarCitizen/LIVE").display());
        put(&log, &line("A"));
        let found = |e: &Env| expand(e, &e.vars["APPDATA"], &FilePattern::parse("%APPDATA%/rsilauncher/logs/log.log").unwrap(), &[], None).into_iter().next().unwrap();
        let first = found(&e);
        assert_eq!(log_folders(&first, "Launching Star Citizen "), vec![dir.join("A/StarCitizen/LIVE")]);
        // The same time and size: what was read stays, though the words changed.
        fs::write(&log, line("B")).unwrap();
        fs::File::options().write(true).open(&log).unwrap().set_modified(first.modified).unwrap();
        assert_eq!(log_folders(&found(&e), "Launching Star Citizen "), vec![dir.join("A/StarCitizen/LIVE")]);
        aged(&log, 99);
        assert_eq!(log_folders(&found(&e), "Launching Star Citizen "), vec![dir.join("B/StarCitizen/LIVE")]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn one_line_naming_many_folders_gives_the_first_few() {
        let infos: serde_json::Map<String, serde_json::Value> =
            (0..5000).map(|i| (format!("k{i:05}"), serde_json::json!(format!("Launching Star Citizen LIVE from (D:\\SC{i}\\LIVE)")))).collect();
        let found = logged_folders(&serde_json::Value::Object(infos).to_string(), "Launching Star Citizen ");
        assert_eq!(found.len(), LOG_FOLDERS);
        assert_eq!(found[0], PathBuf::from("D:\\SC0\\LIVE"));
    }

    #[test]
    fn paths_on_shares_and_devices_are_not_on_this_pc() {
        for share in [r"\\server\share\x", "//server/share/x", r"\\?\UNC\server\share", r"\\.\pipe\x", r"\??\UNC\x"] {
            assert!(!on_this_pc(Path::new(share)), "{share}");
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn a_folder_mounted_from_a_network_is_not_on_this_pc() {
        let mountinfo = "\
            1 0 8:2 / / rw,relatime shared:1 - ext4 /dev/sda2 rw\n\
            2 1 0:40 / /mnt/nas rw,relatime shared:2 - nfs4 server:/export rw,vers=4.2\n\
            3 2 8:3 / /mnt/nas/disk rw,relatime shared:3 - ext4 /dev/sda3 rw\n\
            4 1 0:41 / /media/my\\040games rw,relatime - cifs //server/games rw\n\
            5 1 0:42 / /run/user/1000/gvfs rw,nosuid,nodev,relatime shared:4 - fuse.gvfsd-fuse gvfsd-fuse rw\n\
            6 1 0:43 / /srv rw - nfs server:/srv rw\n\
            7 1 8:4 / /srv rw - xfs /dev/sda4 rw\n\
            broken line\n";
        let share = |p: &str| on_share(mountinfo, Path::new(p));
        assert!(!share("/home/someone/.steam/steam"));
        assert!(share("/mnt/nas/SteamLibrary"));
        assert!(share("/mnt/nas"));
        assert!(!share("/mnt/nasty/games"), "a mount point is a whole folder name");
        assert!(!share("/mnt/nas/disk/SteamLibrary"), "a disk mounted inside the share");
        assert!(share("/media/my games/StarCitizen"));
        assert!(!share("/media/my"));
        assert!(share("/run/user/1000/gvfs/smb-share:server=nas,share=games/x"));
        assert!(!share("/srv/games"), "mounted over the share later");
        assert!(!on_share("", Path::new("/mnt/nas/x")), "no mountinfo: as before");
        assert_eq!(unescaped(r"/a\011b\134c\\d\04"), PathBuf::from("/a\tb\\c\\\\d\\04"));
    }
}
