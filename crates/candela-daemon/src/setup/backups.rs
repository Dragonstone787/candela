//! Backups of the whole setup: setup files (with secrets) the service writes into
//! `backups/` beside the configuration, before every import or restore, before
//! every update is installed, and when the user asks. Only the user may read them,
//! like `config.json` (`candela_games::files::write_private`).
//!
//! The newest [`KEEP`] are kept, as long as they take [`MAX_TOTAL`] bytes at most
//! together; the newest is always kept, so there is never none left, and so is the
//! one being restored (a restore makes a backup first).

use super::file::{self, Manifest, Why};
use crate::state::AppState;
use candela_games::files;
use serde::Serialize;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The most backups kept.
pub const KEEP: usize = 10;
/// The most bytes they take together (the newest is kept even when larger).
pub const MAX_TOTAL: u64 = 256 << 20;
/// What their names end with.
pub const EXTENSION: &str = ".candela-setup";
const PREFIX: &str = "Candela-setup-";

/// One backup at a time: names come from the time, and pruning counts them.
static WRITING: Mutex<()> = Mutex::new(());

/// A backup, as `GET /api/setup/backups` lists it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Entry {
    pub name: String,
    pub bytes: u64,
    /// From its manifest.
    pub made: String,
    pub made_s: u64,
    pub why: Why,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub update_to: Option<String>,
    pub candela: String,
    pub secrets: bool,
}

/// The folder: `backups` beside the configuration.
pub fn dir_for(config_path: &Path) -> PathBuf {
    config_path.parent().unwrap_or(Path::new(".")).join("backups")
}

pub fn dir(state: &AppState) -> PathBuf {
    dir_for(&state.config_path)
}

/// Whether `name` is shaped like a backup's (no folders, no dots but the
/// extension's): anything else is never looked up.
pub fn valid_name(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(EXTENSION) else {
        return false;
    };
    stem.starts_with(PREFIX) && stem.len() <= 100 && stem.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// The backups in `dir`, newest first; none while there is no folder yet. A file that
/// isn't one is passed over. An error says why the folder can't be read: with
/// administrator rights a link in its place isn't followed (`files::check_dir`).
pub fn list(dir: &Path) -> Result<Vec<Entry>, String> {
    files::check_dir(dir).map_err(|e| e.to_string())?;
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("{}: {e}", dir.display())),
    };
    let mut out: Vec<Entry> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            if !valid_name(&name) || !e.file_type().ok()?.is_file() {
                return None;
            }
            let bytes = e.metadata().ok()?.len();
            let m = manifest_of(&e.path())?;
            Some(Entry {
                name,
                bytes,
                made: m.made,
                made_s: m.made_s,
                why: m.why,
                update_to: m.update_to,
                candela: m.candela,
                secrets: m.secrets,
            })
        })
        .collect();
    out.sort_by(|a, b| b.made_s.cmp(&a.made_s).then_with(|| b.name.cmp(&a.name)));
    Ok(out)
}

/// A backup's manifest, read without unpacking the rest.
fn manifest_of(path: &Path) -> Option<Manifest> {
    let f = files::open(path).ok()?;
    let mut z = zip::ZipArchive::new(f).ok()?;
    let entry = z.by_name("manifest.json").ok()?;
    let mut text = String::new();
    entry.take(1 << 20).read_to_string(&mut text).ok()?;
    let m: Manifest = serde_json::from_str(&text).ok()?;
    (m.kind == file::KIND).then_some(m)
}

/// Makes a backup of the setup now, then prunes the folder.
pub fn make(state: &AppState, why: Why, update_to: Option<String>) -> Result<Entry, String> {
    let built = file::build(state, &file::Options { secrets: true, why, update_to })?;
    write(&dir(state), built.bytes, &built.manifest)
}

/// [`make`], for a restore of the backup `restoring` (which pruning keeps), with the
/// new backup's manifest: what it holds and left out.
pub fn make_keeping(state: &AppState, why: Why, restoring: Option<&str>) -> Result<(Entry, Manifest), String> {
    let built = file::build(state, &file::Options { secrets: true, why, update_to: None })?;
    let entry = write_keeping(&dir(state), built.bytes, &built.manifest, restoring)?;
    Ok((entry, built.manifest))
}

/// Writes a made backup into `dir` and prunes it.
pub fn write(dir: &Path, bytes: Vec<u8>, m: &Manifest) -> Result<Entry, String> {
    write_keeping(dir, bytes, m, None)
}

/// [`write`], keeping the backup `restoring` too.
fn write_keeping(dir: &Path, bytes: Vec<u8>, m: &Manifest, restoring: Option<&str>) -> Result<Entry, String> {
    let _one = crate::state::lock(&WRITING);
    let digits: String = m.made.chars().filter(char::is_ascii_digit).collect();
    let stamp = match (digits.get(..8), digits.get(8..14)) {
        (Some(day), Some(time)) => format!("{}-{}-{}-{time}", &day[..4], &day[4..6], &day[6..]),
        _ => digits,
    };
    let mut name = format!("{PREFIX}{stamp}-{}{EXTENSION}", m.why.slug());
    for n in 2..100 {
        if !dir.join(&name).exists() {
            break;
        }
        name = format!("{PREFIX}{stamp}-{n}-{}{EXTENSION}", m.why.slug());
    }
    files::check_dir(dir).map_err(|e| e.to_string())?;
    files::write_private(&dir.join(&name), &bytes).map_err(|e| format!("{}: {e}", dir.join(&name).display()))?;
    let entry = Entry {
        name,
        bytes: bytes.len() as u64,
        made: m.made.clone(),
        made_s: m.made_s,
        why: m.why,
        update_to: m.update_to.clone(),
        candela: m.candela.clone(),
        secrets: m.secrets,
    };
    let keep: Vec<&str> = [Some(entry.name.as_str()), restoring].into_iter().flatten().collect();
    prune(dir, &keep);
    tracing::info!("setup: backed up as {}", entry.name);
    Ok(entry)
}

/// Deletes the oldest backups beyond [`KEEP`] or [`MAX_TOTAL`], never those named in
/// `keep` (the one just made, the one being restored) nor the newest there is. Those
/// count first: the others fill what is left.
pub fn prune(dir: &Path, keep: &[&str]) {
    prune_to(dir, keep, KEEP, MAX_TOTAL);
}

/// [`prune`] to `most` backups and `max_total` bytes.
pub(super) fn prune_to(dir: &Path, keep: &[&str], most: usize, max_total: u64) {
    let list = match list(dir) {
        Ok(list) => list,
        Err(e) => {
            tracing::warn!("setup: can't look for old backups: {e}");
            return;
        }
    };
    let kept_anyway = |i: usize, e: &Entry| i == 0 || keep.contains(&e.name.as_str());
    let (mut kept, mut total) = (0usize, 0u64);
    for (i, e) in list.iter().enumerate() {
        if kept_anyway(i, e) {
            kept += 1;
            total += e.bytes;
        }
    }
    for (i, e) in list.iter().enumerate() {
        if kept_anyway(i, e) {
            continue;
        }
        if kept < most && total + e.bytes <= max_total {
            kept += 1;
            total += e.bytes;
            continue;
        }
        match files::remove(&dir.join(&e.name)) {
            Ok(()) => tracing::info!("setup: removed the old backup {}", e.name),
            Err(err) => tracing::warn!("setup: can't remove the old backup {}: {err}", e.name),
        }
    }
}

/// A backup's bytes.
pub fn read(dir: &Path, name: &str) -> Result<Vec<u8>, String> {
    if !valid_name(name) {
        return Err(format!("no backup {name}"));
    }
    files::read_regular(&dir.join(name), file::MAX_FILE as u64).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => format!("no backup {name}"),
        _ => format!("{name} can't be read: {e}"),
    })
}

/// Deletes a backup.
pub fn delete(dir: &Path, name: &str) -> Result<(), String> {
    if !valid_name(name) || !dir.join(name).is_file() {
        return Err(format!("no backup {name}"));
    }
    files::remove(&dir.join(name)).map_err(|e| e.to_string())
}

/// Before an update is installed: a backup, or a warning in the log when it can't
/// be made (the update goes on: it may be the fix for what stops the backup).
pub fn before_update(state: &AppState, version: Option<&str>) {
    if let Err(e) = make(state, Why::BeforeUpdate, version.map(str::to_string)) {
        tracing::warn!("setup: no backup before the update: {e}");
    }
}
