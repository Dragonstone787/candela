//! The setup file (`.candela-setup`): a zip archive with `manifest.json` (what the
//! file is and holds), `config.json` (the configuration, without this PC's fields
//! and, unless asked for, without secrets) and the files kept beside the
//! configuration (themes, game adapters, components, device rules, dashboard
//! pictures, sounds).
//!
//! Writing takes only regular files whose names fit [`allowed`], never through a
//! link; a part, device rule or adapter file put in by hand under another name goes
//! in as `<its id>.json`, and what can't go in is named in the manifest's `left_out`.
//! Reading goes through the theme packages' reader (`themes/package.rs`:
//! central directory checked first, at most 100 MB unpacked, links refused, names
//! cleaned), then takes only names that fit [`allowed`] and that the manifest
//! lists, each within its own limit and with the SHA-256 the manifest gives.
//! Nothing is unpacked to disk here: entries are read into memory, and `apply.rs`
//! writes each to its fixed place.

use super::parts::{self, FOLDERS, Part};
use crate::state::{AppState, lock};
use candela_games::files;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::{Cursor, Write};
use std::path::Path;

/// What the manifest says the file is.
pub const KIND: &str = "candela-setup";
/// The file's format. A newer one is refused.
pub const FORMAT: u64 = 1;
/// The largest setup file read or written (the zip itself), and the most it may
/// unpack to (the reader's own limit, `themes::package::MAX_UNPACKED`).
pub const MAX_FILE: usize = 100 << 20;
/// The largest `config.json` and `manifest.json`.
pub const MAX_CONFIG: u64 = 16 << 20;
const MAX_MANIFEST: u64 = 1 << 20;
/// The largest theme, adapter, component, device rule or picture details file.
const MAX_SMALL: u64 = 1 << 20;
/// The largest picture put in a file, and the most all pictures take together:
/// larger ones are left out, and the manifest says which.
pub const MAX_PICTURE: u64 = 16 << 20;
pub const MAX_PICTURES: u64 = 64 << 20;
/// What the library, which Candela had until 0.1.19, installed: older setup files
/// and backups have it. It is neither written nor used.
pub const LIBRARY: &str = "library.json";
/// The adapters' push tokens (`candela_games::tokens`): a secret.
pub const PUSH_TOKENS: &str = ".push-tokens.json";
/// The longest file name in a folder.
const MAX_NAME: usize = 100;

/// Why a file was made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// Exported from Settings › General › Backup.
    Export,
    /// "Back up now".
    ByHand,
    BeforeImport,
    BeforeRestore,
    BeforeUpdate,
}

impl Why {
    /// As backups' file names have it.
    pub fn slug(self) -> &'static str {
        match self {
            Why::Export => "export",
            Why::ByHand => "by-hand",
            Why::BeforeImport => "before-import",
            Why::BeforeRestore => "before-restore",
            Why::BeforeUpdate => "before-update",
        }
    }
}

/// Something the file leaves out, and why.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LeftOut {
    pub what: String,
    pub why: String,
    /// The part it belongs to.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub part: String,
    /// The file it would have been (`pictures/<id>.gif`): an import keeps this
    /// PC's file of that name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub file: String,
}

/// One part, as the manifest lists it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PartEntry {
    pub id: String,
    pub title: String,
    /// Its share of `config.json` and its files, in bytes.
    pub bytes: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
}

/// One file of the archive besides the manifest.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FileEntry {
    pub name: String,
    pub bytes: u64,
    pub sha256: String,
}

/// `manifest.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub kind: String,
    pub format: u64,
    /// The Candela that made it (`0.1.19`).
    #[serde(default)]
    pub candela: String,
    /// When, local time (`2026-12-20 14:03:01`), and in seconds since 1970.
    #[serde(default)]
    pub made: String,
    #[serde(default)]
    pub made_s: u64,
    /// The PC's name.
    #[serde(default)]
    pub pc: String,
    #[serde(default = "d_why")]
    pub why: Why,
    /// For a backup before an update: the version being installed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_to: Option<String>,
    /// The file holds secrets (passwords, tokens, the pairing code).
    #[serde(default)]
    pub secrets: bool,
    /// The secrets this PC has that the file leaves out (without `secrets`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secrets_left_out: Vec<String>,
    /// What else it leaves out (pictures over the size limit, files that couldn't
    /// be read).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left_out: Vec<LeftOut>,
    #[serde(default)]
    pub parts: Vec<PartEntry>,
    #[serde(default)]
    pub files: Vec<FileEntry>,
}

fn d_why() -> Why {
    Why::Export
}

/// Whether `name` may be a file of a setup file: `config.json`, [`LIBRARY`], or
/// `<folder>/<name>` in one of [`FOLDERS`], the name made of letters, digits, `.`,
/// `_` and `-`, not starting with a dot (the adapters' push tokens excepted), with
/// the folder's extension. Anything else is refused, whatever the manifest says.
pub fn allowed(name: &str) -> bool {
    if name == "config.json" || name == LIBRARY {
        return true;
    }
    let Some((folder, file)) = name.split_once('/') else {
        return false;
    };
    if !FOLDERS.iter().any(|(f, _)| *f == folder) {
        return false;
    }
    if folder == "adapters" && file == PUSH_TOKENS {
        return true;
    }
    let shaped = !file.is_empty()
        && file.len() <= MAX_NAME
        && !file.starts_with('.')
        && !file.contains("..")
        && file.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
    let ext_ok = match folder {
        "pictures" => [".json", ".png", ".jpg", ".gif"].iter().any(|e| file.ends_with(e)),
        "sounds" => file.ends_with(".wav"),
        _ => file.ends_with(".json"),
    };
    shaped && ext_ok
}

/// The most bytes a file of that name may have.
fn limit_of(name: &str) -> u64 {
    if name == "config.json" {
        MAX_CONFIG
    } else if name.starts_with("pictures/") && !name.ends_with(".json") {
        MAX_PICTURE
    } else if name.starts_with("sounds/") {
        crate::sounds::MAX_FILE
    } else if name.starts_with("themes/") {
        crate::themes::store::MAX_FILE.max(MAX_SMALL)
    } else {
        MAX_SMALL
    }
}

/// The part a file belongs to (`None` for `config.json` and [`LIBRARY`]).
pub fn part_of_file(name: &str) -> Option<Part> {
    let (folder, _) = name.split_once('/')?;
    FOLDERS.iter().find(|(f, _)| *f == folder).map(|(_, p)| *p)
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// The local time now, as `2026-12-20 14:03:01`, and in seconds since 1970.
pub fn now() -> (String, u64) {
    let at = std::time::SystemTime::now();
    let stamp = crate::gamelog::timestamp(at);
    let secs = at.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    (stamp.get(..19).unwrap_or(&stamp).to_string(), secs)
}

/// What [`build`] is asked for.
#[derive(Clone, Debug)]
pub struct Options {
    pub secrets: bool,
    pub why: Why,
    pub update_to: Option<String>,
}

/// A made file.
pub struct Built {
    pub bytes: Vec<u8>,
    pub manifest: Manifest,
}

/// Makes a setup file of `state`'s configuration and the files beside it.
pub fn build(state: &AppState, opts: &Options) -> Result<Built, String> {
    let config = lock(&state.config).clone();
    let dir = state.config_path.parent().unwrap_or(Path::new(".")).to_path_buf();
    build_from(&config, &dir, opts)
}

/// Makes a setup file of `config` and the files in `dir` (its folder).
pub fn build_from(config: &crate::config::Config, dir: &Path, opts: &Options) -> Result<Built, String> {
    let mut value = serde_json::to_value(config).map_err(|e| e.to_string())?;
    crate::config::rules_for_file(&mut value);
    let mut secrets_left_out = parts::for_file(&mut value, opts.secrets);
    let mut left_out = Vec::new();
    let mut contents: Vec<(String, Vec<u8>)> = Vec::new();
    let text = serde_json::to_vec_pretty(&value).map_err(|e| e.to_string())?;
    contents.push(("config.json".into(), text));

    let mut pictures_total = 0u64;
    for (folder, part) in FOLDERS {
        let found = folder_files(&dir.join(folder));
        // Pictures go with their details, each pair whole or not at all.
        let mut taken: Vec<(String, Vec<u8>)> = Vec::new();
        for (name, kind) in &found {
            let full = format!("{folder}/{name}");
            if *kind == Found::Link {
                left_out.push(LeftOut {
                    what: full.clone(),
                    why: "it is a link, which Candela doesn't follow".into(),
                    part: part.id().into(),
                    file: full,
                });
                continue;
            }
            if !allowed(&full) {
                // A file put in by hand: under its id, if it has one ([`by_hand`]).
                match by_hand(&dir.join(folder), folder, name, &found, &taken) {
                    Ok(Some((as_name, bytes))) => {
                        let bytes = if folder == "adapters" && !opts.secrets {
                            adapter_for_sharing(bytes, as_name.trim_end_matches(".json"), &mut secrets_left_out)
                        } else {
                            bytes
                        };
                        taken.push((format!("{folder}/{as_name}"), bytes));
                    }
                    Ok(None) => {}
                    Err(why) => left_out.push(LeftOut { what: full.clone(), why, part: part.id().into(), file: full }),
                }
                continue;
            }
            if folder == "adapters" && name == PUSH_TOKENS && !opts.secrets {
                secrets_left_out.push("the game adapters' push tokens".into());
                continue;
            }
            if folder == "pictures" {
                continue;
            }
            match files::read_regular(&dir.join(folder).join(name), limit_of(&full)) {
                Ok(bytes) => {
                    let bytes = if folder == "adapters" && !opts.secrets {
                        adapter_for_sharing(bytes, name.trim_end_matches(".json"), &mut secrets_left_out)
                    } else {
                        bytes
                    };
                    taken.push((full, bytes));
                }
                Err(e) => left_out.push(LeftOut {
                    what: full.clone(),
                    why: format!("it can't be read: {e}"),
                    part: part.id().into(),
                    file: full,
                }),
            }
        }
        if folder == "pictures" {
            let pics = crate::lcd::pictures::Pictures::new(dir.join(folder));
            let mut list = pics.list();
            // The oldest first: they are on the screens longest.
            list.reverse();
            for info in list {
                let file = format!("pictures/{}.{}", info.id, info.format.extension());
                let what = format!("the picture {}", info.name);
                if info.bytes > MAX_PICTURE {
                    left_out.push(LeftOut {
                        what,
                        why: format!("it is larger than {} MB", MAX_PICTURE >> 20),
                        part: part.id().into(),
                        file,
                    });
                    continue;
                }
                if pictures_total + info.bytes > MAX_PICTURES {
                    left_out.push(LeftOut {
                        what,
                        why: format!("the pictures in the file would take more than {} MB", MAX_PICTURES >> 20),
                        part: part.id().into(),
                        file,
                    });
                    continue;
                }
                let Some((_, bytes)) = pics.file(&info.id) else {
                    left_out.push(LeftOut { what, why: "it can't be read".into(), part: part.id().into(), file });
                    continue;
                };
                pictures_total += bytes.len() as u64;
                let details = serde_json::to_vec_pretty(&info).map_err(|e| e.to_string())?;
                taken.push((format!("pictures/{}.json", info.id), details));
                taken.push((file, bytes));
            }
        }
        contents.extend(taken);
    }
    secrets_left_out.sort();
    secrets_left_out.dedup();

    let mut part_entries = Vec::new();
    for part in Part::ALL {
        let mut bytes = 0u64;
        for (field, place) in parts::FIELDS {
            let mine = matches!(place, parts::Place::In(p) | parts::Place::Secret(p) if *p == part);
            // A field inside another counts once, with the one it is in.
            let inside = parts::FIELDS.iter().any(|(f, _)| field.starts_with(&format!("{f}/")));
            if mine && !inside && let Some(v) = parts::get(&value, field) {
                bytes += serde_json::to_vec(v).map_or(0, |b| b.len() as u64);
            }
        }
        let files: Vec<String> = contents
            .iter()
            .filter(|(n, _)| part_of_file(n) == Some(part))
            .map(|(n, _)| n.clone())
            .collect();
        bytes += contents.iter().filter(|(n, _)| files.contains(n)).map(|(_, b)| b.len() as u64).sum::<u64>();
        part_entries.push(PartEntry { id: part.id().into(), title: part.title().into(), bytes, files });
    }
    let (made, made_s) = now();
    let manifest = Manifest {
        kind: KIND.into(),
        format: FORMAT,
        candela: env!("CARGO_PKG_VERSION").into(),
        made,
        made_s,
        pc: crate::mqtt::pc_name(),
        why: opts.why,
        update_to: opts.update_to.clone(),
        secrets: opts.secrets,
        secrets_left_out,
        left_out,
        parts: part_entries,
        files: contents
            .iter()
            .map(|(name, bytes)| FileEntry { name: name.clone(), bytes: bytes.len() as u64, sha256: sha256_hex(bytes) })
            .collect(),
    };
    let bytes = zip(&manifest, &contents)?;
    if bytes.len() > MAX_FILE {
        return Err(format!("the setup would take more than {} MB", MAX_FILE >> 20));
    }
    Ok(Built { bytes, manifest })
}

/// The folders where people put files by hand, under any name: Candela reads every
/// `.json` file in them ([`by_hand`]).
const BY_HAND: [&str; 3] = ["components", "devices", "adapters"];

/// A file of `folder` whose name a setup file can't hold (`Front fans (2).json`), as
/// `<its id>.json`. `None` for what isn't one (a folder Candela fills itself, a hidden
/// file); why it is left out otherwise (a script adapter's program, another file with
/// the same id).
fn by_hand(dir: &Path, folder: &str, name: &str, found: &[(String, Found)], taken: &[(String, Vec<u8>)]) -> Result<Option<(String, Vec<u8>)>, String> {
    if name.starts_with('.') || !BY_HAND.contains(&folder) {
        return Ok(None);
    }
    if !name.to_ascii_lowercase().ends_with(".json") {
        return Err("a setup file holds only the .json files of this folder".into());
    }
    let bytes = files::read_regular(&dir.join(name), MAX_SMALL).map_err(|e| format!("it can't be read: {e}"))?;
    let id = serde_json::from_slice::<Value>(&bytes)
        .ok()
        .and_then(|v| v.get("id").and_then(Value::as_str).map(str::to_string))
        .ok_or("it has no id")?;
    let as_name = format!("{id}.json");
    if !allowed(&format!("{folder}/{as_name}")) {
        return Err("its id can't be a file name in a setup file".into());
    }
    let full = format!("{folder}/{as_name}");
    if found.iter().any(|(n, _)| *n == as_name) || taken.iter().any(|(n, _)| *n == full) {
        return Err(format!("another file has its id, {id}"));
    }
    Ok(Some((as_name, bytes)))
}

/// Adapter file `bytes` (of adapter `name`) as a file without secrets: without
/// its own push token, and with the keys and passwords in its addresses blanked
/// ([`url_for_sharing`]). What was taken out is added to `left_out`; a file
/// with nothing to take out stays as it is.
fn adapter_for_sharing(bytes: Vec<u8>, name: &str, left_out: &mut Vec<String>) -> Vec<u8> {
    let Ok(mut v) = serde_json::from_slice::<Value>(&bytes) else {
        return bytes;
    };
    let Some(obj) = v.as_object_mut() else {
        return bytes;
    };
    let token = obj.remove("token").is_some();
    let mut keys = false;
    let mut scrub = |u: &mut Value| {
        if let Some(clean) = u.as_str().and_then(url_for_sharing) {
            *u = Value::String(clean);
            keys = true;
        }
    };
    if let Some(u) = obj.get_mut("url") {
        scrub(u);
    }
    if let Some(Value::Object(urls)) = obj.get_mut("urls") {
        urls.values_mut().for_each(&mut scrub);
    }
    if !token && !keys {
        return bytes;
    }
    if token {
        left_out.push(format!("the push token of the game adapter {name}"));
    }
    if keys {
        left_out.push(format!("the keys in the address of the game adapter {name}"));
    }
    serde_json::to_vec_pretty(&v).unwrap_or(bytes)
}

/// Query values that are keys or tokens, by their name (case aside).
const KEY_NAMES: [&str; 5] = ["key", "token", "apikey", "api_key", "access_token"];

/// Address `url` without what lets somebody in: a user and password before the
/// host go, the values of [`KEY_NAMES`] in the query are blanked (`key=`).
/// `None` when there is nothing of the kind.
fn url_for_sharing(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(end);
    let mut changed = false;
    let host = match authority.rfind('@') {
        Some(at) => {
            changed = true;
            &authority[at + 1..]
        }
        None => authority,
    };
    let (before_hash, hash) = tail.split_at(tail.find('#').unwrap_or(tail.len()));
    let tail = match before_hash.split_once('?') {
        Some((path, query)) => {
            let pairs: Vec<String> = query
                .split('&')
                .map(|pair| match pair.split_once('=') {
                    Some((k, v)) if !v.is_empty() && KEY_NAMES.iter().any(|n| n.eq_ignore_ascii_case(k)) => {
                        changed = true;
                        format!("{k}=")
                    }
                    _ => pair.to_string(),
                })
                .collect();
            format!("{path}?{}", pairs.join("&"))
        }
        None => before_hash.to_string(),
    };
    changed.then(|| format!("{scheme}://{host}{tail}{hash}"))
}

#[cfg(test)]
mod sharing_tests {
    use super::*;

    #[test]
    fn keys_and_passwords_in_an_address_are_blanked() {
        let cases = [
            ("http://127.0.0.1:8111/state?key=abc&x=1", "http://127.0.0.1:8111/state?key=&x=1"),
            ("http://h/a?API_KEY=1&access_token=2&apikey=3&token=4#top", "http://h/a?API_KEY=&access_token=&apikey=&token=#top"),
            ("http://me:secret@h:80/a", "http://h:80/a"),
            ("http://me:secret@h?key=1", "http://h?key="),
        ];
        for (from, to) in cases {
            assert_eq!(url_for_sharing(from).as_deref(), Some(to), "{from}");
        }
        for same in ["http://127.0.0.1:8111/state", "http://h/a?keyboard=1&key=", "http://h/a#key=1"] {
            assert_eq!(url_for_sharing(same), None, "{same}");
        }
    }

    #[test]
    fn an_adapter_is_shared_without_its_token_and_keys() {
        let mut left = Vec::new();
        let file = serde_json::json!({
            "id": "a", "type": "http_poll", "token": "t0ken",
            "urls": { "one": "http://h/x?key=k3y", "two": "http://u:pw@h/y" },
        });
        let bytes = adapter_for_sharing(serde_json::to_vec(&file).unwrap(), "a", &mut left);
        let text = String::from_utf8(bytes).unwrap();
        for secret in ["t0ken", "k3y", "pw@"] {
            assert!(!text.contains(secret), "{secret} in {text}");
        }
        assert_eq!(left, ["the push token of the game adapter a", "the keys in the address of the game adapter a"]);
        let plain = br#"{"id": "b", "url": "http://h/x"}"#.to_vec();
        assert_eq!(adapter_for_sharing(plain.clone(), "b", &mut left), plain, "nothing to take out");
        assert_eq!(left.len(), 2);
    }
}

pub(crate) fn zip(manifest: &Manifest, contents: &[(String, Vec<u8>)]) -> Result<Vec<u8>, String> {
    use zip::write::SimpleFileOptions;
    let opts = SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .unix_permissions(0o600);
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let io = |e: std::io::Error| e.to_string();
    let text = serde_json::to_vec_pretty(manifest).map_err(|e| e.to_string())?;
    z.start_file("manifest.json", opts).map_err(|e| e.to_string())?;
    z.write_all(&text).map_err(io)?;
    for (name, bytes) in contents {
        // Pictures are compressed already.
        let o = if name.starts_with("pictures/") && !name.ends_with(".json") {
            opts.compression_method(zip::CompressionMethod::Stored)
        } else {
            opts
        };
        z.start_file(name.as_str(), o).map_err(|e| e.to_string())?;
        z.write_all(bytes).map_err(io)?;
    }
    Ok(z.finish().map_err(|e| e.to_string())?.into_inner())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Found {
    File,
    Link,
}

/// The names in `dir` with whether each is a regular file or a link (anything
/// else is passed over), sorted.
fn folder_files(dir: &Path) -> Vec<(String, Found)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<(String, Found)> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let meta = std::fs::symlink_metadata(e.path()).ok()?;
            if meta.file_type().is_symlink() || candela_core::files::is_link(&meta) {
                Some((name, Found::Link))
            } else if meta.is_file() {
                Some((name, Found::File))
            } else {
                None
            }
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// An opened setup file: its manifest and its files, checked.
#[derive(Debug)]
pub struct Opened {
    pub manifest: Manifest,
    /// The files by name (`config.json`, `themes/x.json`, …).
    pub files: BTreeMap<String, Vec<u8>>,
}

impl Opened {
    pub fn config(&self) -> &[u8] {
        self.files.get("config.json").map_or(&[], Vec::as_slice)
    }

    /// The names of the folder files of `part`.
    pub fn files_of(&self, part: Part) -> Vec<String> {
        self.files.keys().filter(|n| part_of_file(n) == Some(part)).cloned().collect()
    }
}

/// Opens a setup file: refused when it isn't one, a newer Candela made it, it
/// holds anything but the files a setup has, a file is larger than its limit or
/// differs from what the manifest says.
pub fn open(bytes: Vec<u8>) -> Result<Opened, String> {
    if bytes.len() > MAX_FILE {
        return Err(format!("the file is larger than {} MB", MAX_FILE >> 20));
    }
    let mut package = crate::themes::package::Package::open(bytes).map_err(|e| e.replace("package", "file"))?;
    if !package.has("manifest.json") {
        return Err("not a Candela setup file (it has no manifest.json)".into());
    }
    let text = package.read_text("manifest.json", MAX_MANIFEST, "manifest.json")?;
    let head: Value = serde_json::from_str(&text).map_err(|e| format!("manifest.json: {e}"))?;
    if head.get("kind").and_then(Value::as_str) != Some(KIND) {
        return Err(format!("not a Candela setup file (\"kind\" must be \"{KIND}\")"));
    }
    match head.get("format").and_then(Value::as_u64) {
        Some(f) if f <= FORMAT => {}
        Some(f) => {
            return Err(format!(
                "a newer version of Candela made this file (setup format {f}): update Candela to import it"
            ));
        }
        None => return Err("the file's format is missing".into()),
    }
    let manifest: Manifest = serde_json::from_value(head).map_err(|e| format!("manifest.json: {e}"))?;
    let listed: BTreeMap<&str, &FileEntry> = manifest.files.iter().map(|f| (f.name.as_str(), f)).collect();
    let paths: Vec<String> = package.paths().map(str::to_string).collect();
    for path in &paths {
        if path == "manifest.json" {
            continue;
        }
        if !allowed(path) {
            return Err(format!("the file holds {:?}, which isn't part of a Candela setup", short(path)));
        }
        if !listed.contains_key(path.as_str()) {
            return Err(format!("the file holds {path}, which its manifest doesn't list"));
        }
    }
    let mut files = BTreeMap::new();
    for entry in &manifest.files {
        if !allowed(&entry.name) {
            return Err(format!("the manifest lists {:?}, which isn't part of a Candela setup", short(&entry.name)));
        }
        if !package.has(&entry.name) {
            return Err(format!("the file is damaged: {} is missing", entry.name));
        }
        let bytes = package.read(&entry.name, limit_of(&entry.name), &entry.name)?;
        if sha256_hex(&bytes) != entry.sha256 {
            return Err(format!("the file is damaged: {} isn't what its manifest says", entry.name));
        }
        files.insert(entry.name.clone(), bytes);
    }
    if !files.contains_key("config.json") {
        return Err("the file holds no configuration (config.json)".into());
    }
    Ok(Opened { manifest, files })
}

fn short(s: &str) -> String {
    let out: String = s.chars().take(80).collect();
    if out.len() < s.len() { format!("{out}…") } else { out }
}
