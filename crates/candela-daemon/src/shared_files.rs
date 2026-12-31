//! Files people share: a component, a device rule or a game adapter, imported from
//! a file or pasted text. Each is checked with the parser that loads it, shown
//! before it is saved, and written as the user's own where that kind lives, through
//! the one writer of Candela's files (`candela_games::files`: whole or not at all,
//! and while Candela has administrator rights never through a link; reading and
//! deleting there follow no link then either):
//!
//! - components: `<config dir>/components/<id>.json`;
//! - device rules: `<config dir>/devices/<id>.json`;
//! - game adapters: the adapters folder (`<config dir>/adapters/<id>.json`), never a
//!   `script` adapter or one that names a program, since those run code.
//!
//! A file that is there already is only replaced when the request says
//! `"replace": true`. Colour themes have an import of their own
//! ([`crate::themes::import`]).
//!
//! The HTTP API is `POST /api/import` ([`routes`]); it only works from the PC
//! Candela runs on, since it puts files in its configuration folder.
//!
//! Until 0.1.19 Candela could also install such files, and themes, from a library
//! on GitHub, and kept what it installed in `<config dir>/library.json`. Those
//! files are the user's own like any other; the record is no longer read.

use crate::state::{AppState, lock};
use crate::web::{ApiJson, Peer, St, blocking, from_this_pc};
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use candela_core::products::component::{self, ComponentDef};
use candela_drivers::rules::DeviceRule;
use candela_games::files;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// The largest file taken.
pub const MAX_ITEM: u64 = 256 << 10;

/// What a shared file is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A component (`candela.component/1`).
    Component,
    /// A device rule (`candela.device/1`).
    Device,
    /// A game adapter (data types only).
    Adapter,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Component, Kind::Device, Kind::Adapter];

    pub fn parse(s: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.as_str() == s)
    }

    /// The name the API uses.
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Component => "component",
            Kind::Device => "device",
            Kind::Adapter => "adapter",
        }
    }

    /// Its folder in the configuration folder.
    pub fn folder(self) -> &'static str {
        match self {
            Kind::Component => "components",
            Kind::Device => "devices",
            Kind::Adapter => "adapters",
        }
    }

    /// How messages name it.
    fn noun(self) -> &'static str {
        match self {
            Kind::Component => "component",
            Kind::Device => "device rule",
            Kind::Adapter => "game adapter",
        }
    }

    /// Checks an id before it is used in a file name: the rules of the kind's own
    /// format.
    fn check_id(self, id: &str) -> Result<(), String> {
        let ok = match self {
            Kind::Adapter => crate::adapters::valid_id(id),
            Kind::Component | Kind::Device => {
                (3..=64).contains(&id.len())
                    && id.bytes().next().is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
                    && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
            }
        };
        if ok {
            return Ok(());
        }
        Err(match self {
            Kind::Adapter => format!("{id:?} is not an adapter id: 1 to 64 lower-case letters, digits and _"),
            _ => format!(
                "{id:?} is not a {} id: 3 to 64 lower-case letters, digits, '.', '_' and '-', \
                 starting with a letter or digit",
                self.noun()
            ),
        })
    }
}

/// What a shared file says about itself, read with the parser that loads it.
#[derive(Clone, Debug, PartialEq)]
pub struct Meta {
    pub id: String,
    pub name: String,
    pub vendor: String,
    pub description: String,
    pub author: String,
    pub version: u32,
    /// What the kind adds: `fits` and `led_count` (components), `usb` and `like`
    /// (device rules), `type`, `process` and `reads` (adapters).
    pub details: Value,
}

/// Checks a file of `kind` exactly as the service loads it and reads what it says
/// about itself. Adapters have no vendor, author or version fields of their own;
/// shared ones carry them as `_vendor`, `_author` and `_version` (fields the
/// adapter loader skips). Script adapters, and adapters naming a program, are
/// refused: an imported file never runs code.
pub fn check_file(kind: Kind, bytes: &[u8]) -> Result<Meta, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "the file is not UTF-8 text".to_string())?;
    match kind {
        Kind::Component => {
            let def = ComponentDef::parse(text)?;
            if component::reserved(&def.id) {
                return Err(format!("{} is the id of Candela's own component", def.id));
            }
            Ok(Meta {
                details: json!({ "fits": def.fits, "led_count": def.led_count() }),
                id: def.id,
                name: def.name,
                vendor: def.vendor,
                description: def.description,
                author: def.author,
                version: def.version,
            })
        }
        Kind::Device => {
            let rule = DeviceRule::parse(text)?;
            if let Some(why) = crate::device_rules::refused_elsewhere(rule.usb) {
                return Err(why);
            }
            Ok(Meta {
                details: json!({ "usb": rule.usb.to_string(), "like": rule.like.to_string() }),
                id: rule.id,
                name: rule.name,
                vendor: rule.vendor,
                description: rule.description,
                author: rule.author,
                version: rule.version,
            })
        }
        Kind::Adapter => {
            let v: Value = serde_json::from_str(text).map_err(|e| format!("not valid JSON: {e}"))?;
            let source = v.get("type").and_then(Value::as_str).unwrap_or_default();
            if source == "script" {
                return Err("it is a script adapter, which runs a program: Candela doesn't import those".into());
            }
            if let Some(key) = ["command", "cwd", "env"].into_iter().find(|k| v.get(*k).is_some()) {
                return Err(format!("it names a program (`{key}`): Candela doesn't import adapters that run one"));
            }
            let id = candela_games::validate_adapter(&v)?;
            let text_of = |key: &str| -> Result<String, String> {
                match v.get(key) {
                    None | Some(Value::Null) => Ok(String::new()),
                    Some(Value::String(s)) => Ok(s.clone()),
                    Some(_) => Err(format!("`{key}` must be a string")),
                }
            };
            let version = match v.get("_version") {
                None | Some(Value::Null) => 1,
                Some(n) => n
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .filter(|n| *n >= 1)
                    .ok_or("`_version` must be a whole number from 1")?,
            };
            let name = v
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .unwrap_or(&id)
                .to_string();
            let process = v.get("process").and_then(Value::as_str).map(str::trim).filter(|p| !p.is_empty());
            Ok(Meta {
                details: json!({ "type": source, "process": process }),
                name,
                vendor: text_of("_vendor")?,
                description: text_of("description")?,
                author: text_of("_author")?,
                version,
                id,
            })
        }
    }
}

/// What a shared file is: a component or device rule by its `format`, an adapter
/// by the `type` every adapter names. `None` for anything else.
pub fn detect_kind(v: &Value) -> Option<Kind> {
    match v.get("format").and_then(Value::as_str) {
        Some(f) if f.starts_with("candela.component/") => Some(Kind::Component),
        Some(f) if f.starts_with("candela.device/") => Some(Kind::Device),
        Some(_) => None,
        None => v.get("type").and_then(Value::as_str).map(|_| Kind::Adapter),
    }
}

/// A file someone shared (exported from another Candela, sent by a friend),
/// checked: what it is, and the bytes to write.
#[derive(Debug)]
pub struct Shared {
    pub kind: Kind,
    pub meta: Meta,
    pub bytes: Vec<u8>,
    /// What was changed on the way in.
    pub notes: Vec<String>,
}

/// Whether `host` is this PC: `localhost` or a loopback address.
fn is_this_pc(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost") || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// The computer an `http://host:port/path` address asks, read by the parser
/// that sends the request (ureq's), so both agree on which computer that is.
/// `Err` for an address that parser refuses and for the forms that are read
/// differently from one program to the next: a user name before the host, a
/// backslash, a space or control character.
fn url_host(address: &str) -> Result<String, ()> {
    let a = address.trim();
    if a.chars().any(|c| c == '\\' || c == '@' || c.is_whitespace() || c.is_control()) {
        return Err(());
    }
    let uri: ureq::http::Uri = a.parse().map_err(|_| ())?;
    if !uri.scheme_str().is_some_and(|s| s.eq_ignore_ascii_case("http") || s.eq_ignore_ascii_case("https")) {
        return Err(());
    }
    let host = uri.host().filter(|h| !h.is_empty()).ok_or(())?;
    Ok(host.trim_start_matches('[').trim_end_matches(']').to_string())
}

/// The computer a `connect` of a `tcp_json` adapter reaches, read as the games
/// code reads it: a port alone is this PC, anything else a numeric address and
/// port. `Err` for everything else.
fn connect_host(x: &Value) -> Result<String, ()> {
    let text = match x {
        Value::Number(_) => return Ok("localhost".into()),
        Value::String(text) => text.trim(),
        _ => return Err(()),
    };
    if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) {
        return Ok("localhost".into());
    }
    text.parse::<std::net::SocketAddr>().map(|a| a.ip().to_string()).map_err(|_| ())
}

/// The folders a file adapter's `path` may name with `%NAME%`: the user's and
/// the PC's own. Any other variable can hold anything, a share included
/// (`%HOMESHARE%`, `%LOGONSERVER%`). `%GAME%` and `%DOCUMENTS%` are no variables: the
/// file source looks those two up itself.
const LOCAL_FOLDERS: &[&str] = &[
    "USERPROFILE",
    "APPDATA",
    "LOCALAPPDATA",
    "PROGRAMDATA",
    "PROGRAMFILES",
    "PROGRAMFILES(X86)",
    "PROGRAMW6432",
    "PUBLIC",
    "TEMP",
    "TMP",
    "SYSTEMDRIVE",
    "SYSTEMROOT",
    "WINDIR",
    "HOME",
    "XDG_DATA_HOME",
    "XDG_CONFIG_HOME",
    "XDG_STATE_HOME",
    "GAME",
    "DOCUMENTS",
];

/// Why a file adapter's `path` may be on another computer, `None` for one that
/// is on this PC for certain. Another computer is a network share under any of
/// its spellings (`\\server\share`, `//server/share`, `\\?\UNC\server\share`),
/// a device path (`\\.\`, `\\?\`, `\??\`), which can name one, and a variable
/// that isn't one of [`LOCAL_FOLDERS`]: what the file source opens is the path
/// with its variables filled in, which this check can't see. Either kind of
/// slash counts, as Windows takes both.
fn remote_path(path: &str) -> Option<String> {
    let p: String = path.trim().chars().map(|c| if c == '/' { '\\' } else { c }).collect();
    if ["\\\\", "\\?\\", "\\??\\", "\\.\\"].iter().any(|start| p.starts_with(start)) {
        return Some(format!("`path` is on a network share ({})", path.trim()));
    }
    // Variables, as the file source reads them (`%NAME%`).
    let mut rest = p.as_str();
    while let Some(i) = rest.find('%') {
        let after = &rest[i + 1..];
        let Some(j) = after.find('%') else { break };
        let name = &after[..j];
        if j > 0 && name.chars().all(|c| c.is_ascii_alphanumeric() || "_()".contains(c)) {
            if !LOCAL_FOLDERS.iter().any(|known| known.eq_ignore_ascii_case(name)) {
                return Some(format!("`path` may be on a network share: Candela can't tell where %{name}% is"));
            }
            rest = &after[j + 1..];
        } else {
            rest = after;
        }
    }
    None
}

/// What a game adapter would reach beyond this PC: another computer it asks or
/// connects to (`url`, `urls`, `connect`), or a file on a network share (`path`;
/// opening one signs the user in to that computer). Games publish their state
/// on this PC, so an adapter someone else wrote has no reason for either: an
/// import says so before it is saved. An address Candela can't read for certain counts as another computer.
pub fn reaches_out(v: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let mut address = |key: &str, x: &Value, host: Result<String, ()>| match host {
        Ok(host) if is_this_pc(&host) => {}
        Ok(host) => out.push(format!("`{key}` reaches another computer ({host})")),
        Err(()) => {
            let shown: String = x.as_str().map_or_else(|| x.to_string(), str::to_string).chars().take(80).collect();
            out.push(format!("`{key}` may reach another computer: Candela can't tell which one `{shown}` is"));
        }
    };
    let url = |x: &Value| x.as_str().ok_or(()).and_then(url_host);
    match v.get("url") {
        None | Some(Value::Null) => {}
        Some(x) => address("url", x, url(x)),
    }
    match v.get("urls") {
        None | Some(Value::Null) => {}
        Some(Value::Object(urls)) => urls.values().for_each(|x| address("urls", x, url(x))),
        Some(Value::Array(urls)) => urls.iter().for_each(|x| address("urls", x, url(x))),
        Some(x) => address("urls", x, url(x)),
    }
    match v.get("connect") {
        None | Some(Value::Null) => {}
        Some(x) => address("connect", x, connect_host(x)),
    }
    // One file or a list of them.
    let path = |x: &Value| match x.as_str() {
        Some(path) => remote_path(path),
        None => {
            let shown: String = x.to_string().chars().take(80).collect();
            Some(format!("`path` may be on a network share: Candela can't tell where `{shown}` is"))
        }
    };
    match v.get("path") {
        None | Some(Value::Null) => {}
        Some(Value::Array(paths)) => out.extend(paths.iter().filter_map(path)),
        Some(x) => out.extend(path(x)),
    }
    out
}

/// Checks a shared file: at most [`MAX_ITEM`] bytes of JSON, of `kind` (found from
/// the file when `None`), usable as [`check_file`] says. An adapter's push `token`
/// is left out, so every PC gets its own (the adapters page shows it).
pub fn check_shared(text: &str, kind: Option<Kind>) -> Result<Shared, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if text.len() as u64 > MAX_ITEM {
        return Err(format!("the file is larger than {} KB", MAX_ITEM >> 10));
    }
    let mut v: Value = serde_json::from_str(text).map_err(|e| format!("not valid JSON: {e}"))?;
    if v.get("format").is_none() && v.get("colors").is_some_and(Value::is_object) {
        // Themes have their own import, with a preview of each theme in the file.
        return Err("this is a colour theme: add it in Settings → Appearance (Add theme → Open a theme file)".into());
    }
    if v.get("format").and_then(Value::as_str).is_some_and(|f| f.starts_with("candela.lighting/")) {
        // The website adds those to the saved looks itself (web/js/lib/look-files.js).
        return Err("these are looks or palettes: add them on the Lighting page (Looks → Add from a file)".into());
    }
    let found = detect_kind(&v);
    let kind = match (kind, found) {
        (Some(k), Some(f)) if k != f => {
            return Err(format!("this is a {}, not a {}", f.noun(), k.noun()));
        }
        (Some(k), _) => k,
        (None, Some(f)) => f,
        (None, None) => {
            return Err("not a file Candela shares: a component, device rule or game adapter".into());
        }
    };
    let mut notes = Vec::new();
    let mut bytes = text.as_bytes().to_vec();
    if kind == Kind::Adapter
        && let Some(obj) = v.as_object_mut()
        && obj.remove("token").is_some()
    {
        notes.push("the file's push token was left out: this PC makes its own".into());
        bytes = (serde_json::to_string_pretty(&v).map_err(|e| e.to_string())? + "\n").into_bytes();
    }
    let mut meta = check_file(kind, &bytes)?;
    kind.check_id(&meta.id)?;
    if kind == Kind::Component && component::replaceable(&meta.id) {
        notes.push("Candela has a layout of its own with this id: yours is used in its place until you delete it".into());
    }
    if kind == Kind::Adapter {
        // What it reads (addresses it polls, a file it follows, a port it listens
        // on), so the preview can name it before a file from someone else is saved.
        // Every value counts, whatever its JSON type (`bind` may be a bare port).
        let text = |x: &Value| x.as_str().map_or_else(|| x.to_string(), str::to_string);
        let mut reads: Vec<String> = Vec::new();
        for key in ["url", "path", "map", "bind", "connect"] {
            match v.get(key) {
                None | Some(Value::Null) => {}
                // `path` may be a list of files.
                Some(Value::Array(list)) => reads.extend(list.iter().map(text)),
                Some(x) => reads.push(text(x)),
            }
        }
        if let Some(Value::Array(maps)) = v.get("maps") {
            reads.extend(maps.iter().filter_map(|m| m.get("map")).map(text));
        }
        match v.get("urls") {
            Some(Value::Object(urls)) => reads.extend(urls.values().map(text)),
            Some(x) if !x.is_null() => reads.push(text(x)),
            _ => {}
        }
        let source = v.get("type").and_then(Value::as_str).unwrap_or_default();
        if !matches!(source, "http_push" | "http_poll" | "udp_json" | "udp_binary" | "shared_memory" | "tcp_json" | "pipboy" | "file") {
            notes.push(format!("Candela can't tell what an adapter of type {source:?} reads: check the file before saving it"));
        }
        meta.details["reads"] = json!(reads);
        for what in reaches_out(&v) {
            notes.push(format!("{what}: save it only if you know that computer and trust the file"));
        }
    }
    Ok(Shared { kind, meta, bytes, notes })
}

/// What saving a shared file would meet: `none` (nothing there), `same` (these
/// bytes already) or `own` (another file of the user's with this id), and another
/// file it clashes with.
pub fn shared_target(folders: &Folders, shared: &Shared) -> (&'static str, Option<String>) {
    let target = folders.file(shared.kind, &shared.meta.id);
    let clash = clash(&folders.dir(shared.kind), &target, shared.kind, &shared.meta);
    let existing = match read_file(&target) {
        Ok(b) if b == shared.bytes => "same",
        Ok(_) => "own",
        Err(_) => "none",
    };
    (existing, clash)
}

/// Held while a file is saved or deleted, so two changes don't overlap.
static CHANGING: Mutex<()> = Mutex::new(());

/// Saves a shared file as the user's own: never over another file with its id
/// or (device rules) its device, and over a file already there only with
/// `replace`. The caller puts it in use ([`reload`]).
pub fn save(folders: &Folders, shared: &Shared, replace: bool) -> Result<(), Failure> {
    let _changing = lock(&CHANGING);
    let (existing, clash) = shared_target(folders, shared);
    if let Some(why) = clash {
        return Err(Failure::conflict(format!("{why}: rename or delete it first")));
    }
    let target = folders.file(shared.kind, &shared.meta.id);
    if existing == "own" && !replace {
        return Err(Failure::users(format!("{} exists already: saving replaces it", target.display())));
    }
    if existing != "same" {
        files::write(&target, &shared.bytes)
            .map_err(|e| Failure::local(format!("cannot write {}: {e}", target.display())))?;
    }
    Ok(())
}

/// Deletes the user's file `path`, while no other change runs.
pub fn delete(path: &Path) -> Result<(), String> {
    let _changing = lock(&CHANGING);
    files::remove(path).map_err(|e| format!("cannot delete {}: {e}", path.display()))
}

/// Why a file wasn't saved: the HTTP status and the message.
#[derive(Debug, PartialEq)]
pub struct Failure {
    pub status: StatusCode,
    pub message: String,
    /// Asking again with `"replace": true` would do it (the user's changes or own
    /// file would be overwritten or deleted), so the website can offer that.
    pub needs_replace: bool,
}

impl Failure {
    fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self { status, message: message.into(), needs_replace: false }
    }
    /// The request or the file is unusable.
    fn bad(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, message)
    }
    /// Another file is in the way, and replacing doesn't help.
    fn conflict(message: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, message)
    }
    /// It would overwrite or delete something of the user's: only with `replace`.
    fn users(message: impl Into<String>) -> Self {
        Self { needs_replace: true, ..Self::conflict(message) }
    }
    /// Reading or writing the configuration folder failed.
    fn local(message: impl Into<String>) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, message)
    }
}

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        let mut body = json!({ "error": self.message });
        if self.needs_replace {
            body["needs_replace"] = true.into();
        }
        (self.status, Json(body)).into_response()
    }
}

/// Where imported files go.
#[derive(Clone, Debug)]
pub struct Folders {
    /// The configuration folder, with `components/` and `devices/`.
    pub config: PathBuf,
    /// The adapters folder (`<config dir>/adapters`).
    pub adapters: PathBuf,
}

impl Folders {
    pub fn of(state: &AppState) -> Self {
        Self {
            config: state.config_path.parent().unwrap_or(Path::new(".")).to_path_buf(),
            adapters: state.game_ctx.adapters_dir.clone(),
        }
    }

    fn dir(&self, kind: Kind) -> PathBuf {
        match kind {
            Kind::Adapter => self.adapters.clone(),
            Kind::Component | Kind::Device => self.config.join(kind.folder()),
        }
    }

    /// The file an item is saved as.
    pub fn file(&self, kind: Kind, id: &str) -> PathBuf {
        self.dir(kind).join(format!("{id}.json"))
    }
}

/// The largest file of the configuration folder read here (the user's files an
/// import is compared with): far above any real one.
const MAX_LOCAL_FILE: u64 = 16 << 20;

/// Reads a file of the configuration folder: never through a link while Candela
/// has administrator rights (see `candela_games::files`).
fn read_file(path: &Path) -> std::io::Result<Vec<u8>> {
    files::read(path, MAX_LOCAL_FILE)
}

/// Another file in `dir` the new item would clash with, and why: one with the same
/// id, or for a device rule one that opens the same device. The loaders would only
/// use one of the two, so saving beside it would quietly not work.
fn clash(dir: &Path, target: &Path, kind: Kind, meta: &Meta) -> Option<String> {
    let entries = fs::read_dir(dir).ok()?;
    entries.flatten().map(|e| e.path()).find_map(|p| {
        let name = p.file_name()?.to_string_lossy().into_owned();
        let target_name = target.file_name()?.to_string_lossy().into_owned();
        // Windows doesn't tell `CS2.json` from `cs2.json`: that is the target itself.
        let same = if cfg!(windows) { name.eq_ignore_ascii_case(&target_name) } else { name == target_name };
        let json = p.extension().is_some_and(|x| x.eq_ignore_ascii_case("json"));
        if same || name.starts_with('.') || !json || !p.is_file() {
            return None;
        }
        let bytes = read_file(&p).ok()?;
        let v: Value = serde_json::from_slice(&bytes).ok()?;
        if v.get("id").and_then(Value::as_str) == Some(meta.id.as_str()) {
            return Some(format!("{} already has the id {}", p.display(), meta.id));
        }
        let usb = meta.details.get("usb").and_then(Value::as_str);
        let other = (kind == Kind::Device)
            .then(|| std::str::from_utf8(&bytes).ok().and_then(|t| DeviceRule::parse(t).ok()))
            .flatten();
        match other {
            Some(rule) if usb == Some(rule.usb.to_string().as_str()) => {
                Some(format!("{} is a rule for the same device ({})", p.display(), rule.usb))
            }
            _ => None,
        }
    })
}

/// Puts a saved file in use: components when they are loaded again and devices
/// looked for, device rules when devices are looked for, adapters when the game
/// integrations start again. Returns the notes of that.
fn reload(state: &Arc<AppState>, kind: Kind, id: &str) -> Vec<String> {
    match kind {
        Kind::Component => {
            let mut notes = crate::components::reload(state);
            notes.extend(state.rescan());
            notes
        }
        Kind::Device => state.rescan(),
        Kind::Adapter => {
            let file = format!("{id}.json: ");
            let mut notes: Vec<String> =
                crate::games::reload_changed(state).errors.into_iter().filter(|e| e.starts_with(&file)).collect();
            if !lock(&state.config).games.adapters {
                notes.push("game adapters are switched off in the settings, so it runs once they are on".into());
            }
            notes
        }
    }
}

/// The routes of the import and of the device rules, which `web::router` merges
/// into the API.
pub fn routes() -> Router<Arc<AppState>> {
    Router::new().route("/api/import", post(import)).merge(crate::device_rules::routes())
}

type Answer = Result<Json<Value>, Response>;

/// The body of `POST /api/import`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImportBody {
    /// The file's text.
    text: String,
    /// `component`, `device` or `adapter`; found from the file when left out.
    #[serde(default)]
    kind: Option<String>,
    /// Write it; without, only check it and say what it is.
    #[serde(default)]
    save: bool,
    /// Also replace a file of that id that is there already.
    #[serde(default)]
    replace: bool,
}

/// The modules a shared file adds to: a component's by what it fits, a device
/// rule's by the device it is opened like.
fn shared_modules(shared: &Shared) -> Vec<&'static str> {
    match shared.kind {
        Kind::Component => {
            let fits = shared.meta.details.get("fits").and_then(Value::as_array).cloned().unwrap_or_default();
            let mut out: Vec<&'static str> = fits
                .iter()
                .filter_map(Value::as_str)
                .flat_map(|f| crate::modules::fit_modules(f).iter().copied())
                .collect();
            out.dedup();
            out
        }
        Kind::Device => std::str::from_utf8(&shared.bytes)
            .ok()
            .and_then(|t| DeviceRule::parse(t).ok())
            .and_then(|r| r.known())
            .and_then(|k| crate::modules::of_driver(k.driver))
            .map(|p| vec![p.id])
            .unwrap_or_default(),
        Kind::Adapter => Vec::new(),
    }
}

/// `POST /api/import` with `{"text", "kind"?, "save"?, "replace"?}`: checks
/// a shared file (a component, device rule or game adapter) and says what it is: `{"kind", "item": {"id", "name", …, "details"},
/// "modules", "existing", "clash", "notes"}`. With `"save": true` it is written
/// as the user's own file and put in use (`"saved": true`, the notes of that); a
/// file already there with its id is only replaced with `"replace": true` (409
/// with `needs_replace` otherwise). An adapter's `details.reads` names the
/// addresses, file or port it reads. From this PC only.
async fn import(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<ImportBody>) -> Answer {
    // Checking too: its answer names files in the configuration folder.
    from_this_pc(peer).map_err(IntoResponse::into_response)?;
    let kind = match body.kind.as_deref() {
        None | Some("") => None,
        Some(k) => Some(Kind::parse(k).ok_or_else(|| {
            Failure::bad(format!("unknown kind {k:?} (component, device or adapter)")).into_response()
        })?),
    };
    let st = Arc::clone(&s);
    let done = blocking(move || -> Result<Value, Failure> {
        let shared = check_shared(&body.text, kind).map_err(Failure::bad)?;
        let id = shared.meta.id.clone();
        if shared.kind == Kind::Adapter && lock(&st.adapters).iter().any(|a| a.builtin && a.id == id) {
            return Err(Failure::conflict(format!("{id} is a game Candela has built in: rename the adapter's id")));
        }
        let folders = Folders::of(&st);
        let mut notes = shared.notes.clone();
        if body.save {
            save(&folders, &shared, body.replace)?;
            tracing::info!("imported {} {id:?}", shared.kind.as_str());
            notes.extend(reload(&st, shared.kind, &id));
        }
        let (existing, clash) = shared_target(&folders, &shared);
        let m = &shared.meta;
        Ok(json!({
            "ok": true,
            "saved": body.save,
            "kind": shared.kind,
            "item": {
                "id": m.id, "name": m.name, "vendor": m.vendor, "description": m.description,
                "author": m.author, "version": m.version, "details": m.details,
            },
            "modules": shared_modules(&shared),
            "existing": existing,
            "clash": clash,
            "notes": notes,
        }))
    })
    .await
    .map_err(IntoResponse::into_response)?
    .map_err(IntoResponse::into_response)?;
    Ok(Json(done))
}


#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh, empty folder in the system's temporary directory.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("candela-shared-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn folders(&self) -> Folders {
            Folders { config: self.0.clone(), adapters: self.0.join("adapters") }
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn component(id: &str, leds: u16) -> String {
        json!({
            "format": "candela.component/1", "id": id, "name": "Test fan", "vendor": "Test", "size_mm": [120, 120],
            "groups": [ { "name": "Ring", "shape": "ring", "count": leds, "center": [60, 60], "radius": 50 } ],
            "fits": ["lianli_wireless:200"]
        })
        .to_string()
    }

    /// A rule like the ASUS Aura LED controller, a lighting device. (It was like the
    /// UNI HUB SL-INF, whose driver runs fans: see
    /// `a_rule_like_a_device_whose_driver_runs_fans_is_refused`.)
    fn rule(id: &str) -> String {
        json!({
            "format": "candela.device/1", "id": id, "name": "Aura LED controller (test)", "vendor": "ASUS",
            "usb": { "vid": "0cf2", "pid": "a1ff" }, "like": { "vid": "0b05", "pid": "19af" }
        })
        .to_string()
    }

    fn adapter(id: &str, extra: Value) -> Vec<u8> {
        let mut v = json!({ "id": id, "name": "Test game", "type": "http_push", "process": "test.exe", "_version": 2,
                            "_author": "Tester", "signals": [ { "name": "hp", "path": "/hp" } ] });
        v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        v.to_string().into_bytes()
    }

    #[test]
    fn each_kind_is_checked_saved_and_deleted() {
        let dir = TempDir::new("kinds");
        let folders = dir.folders();
        let adapter = String::from_utf8(adapter("test_game", json!({}))).unwrap();
        for (kind, id, text) in [
            (Kind::Component, "test.fan_a", component("test.fan_a", 12)),
            (Kind::Device, "test.hub_rev2", rule("test.hub_rev2")),
            (Kind::Adapter, "test_game", adapter),
        ] {
            let shared = check_shared(&text, None).unwrap();
            assert_eq!((shared.kind, shared.meta.id.as_str()), (kind, id));
            assert_eq!(shared_target(&folders, &shared), ("none", None), "{id}");
            save(&folders, &shared, false).unwrap();
            assert_eq!(shared_target(&folders, &shared).0, "same", "{id}");
            save(&folders, &shared, false).unwrap();
            // Another file of that id: only when asked.
            fs::write(folders.file(kind, id), text.replace("est", "EST").replace(&id.replace("est", "EST"), id)).unwrap();
            assert_eq!(shared_target(&folders, &shared).0, "own", "{id}");
            let e = save(&folders, &shared, false).unwrap_err();
            assert!(e.needs_replace && e.status == StatusCode::CONFLICT, "{e:?}");
            save(&folders, &shared, true).unwrap();
            assert_eq!(fs::read_to_string(folders.file(kind, id)).unwrap(), text, "{id}");
            delete(&folders.file(kind, id)).unwrap();
            assert!(!folders.file(kind, id).exists());
        }
        assert!(!dir.0.join("library.json").exists(), "no records of anything");
    }

    /// The import (and a whole setup's, which checks its rules the same way) refuses
    /// a rule like a device whose driver runs fans, a pump or power.
    #[test]
    fn a_rule_like_a_device_whose_driver_runs_fans_is_refused() {
        let mut hub: Value = serde_json::from_str(&rule("test.fan_hub")).unwrap();
        hub["like"] = json!({ "vid": "0cf2", "pid": "a102" });
        for kind in [None, Some(Kind::Device)] {
            let e = check_shared(&hub.to_string(), kind).unwrap_err();
            assert!(e.contains("like 0cf2:a102: its driver runs fans, a pump or power"), "{e}");
        }
        let e = check_file(Kind::Device, hub.to_string().as_bytes()).unwrap_err();
        assert!(e.contains("runs fans"), "{e}");
    }

    #[test]
    fn a_second_rule_for_one_device_is_refused() {
        let dir = TempDir::new("twin");
        let folders = dir.folders();
        save(&folders, &check_shared(&rule("test.hub_rev2"), None).unwrap(), false).unwrap();
        let twin = check_shared(&rule("test.hub_twin"), None).unwrap();
        let e = save(&folders, &twin, true).unwrap_err();
        assert!(!e.needs_replace && e.message.contains("same device"), "{e:?}");
        assert!(!folders.file(Kind::Device, "test.hub_twin").exists());
    }

    #[test]
    fn candelas_own_components_and_other_files_are_refused() {
        let own = check_shared(&component(component::SL_INF_WIRELESS_ID, 12), None).unwrap_err();
        assert!(own.contains("Candela's own"), "{own}");
        // The layouts that were files once can be replaced, and it says so.
        let layout = check_shared(&component("lianli.tl_wireless", 12), None).unwrap();
        assert!(layout.notes.iter().any(|n| n.contains("layout of its own")), "{:?}", layout.notes);
        assert!(check_shared(&component("test.fan_a", 12), None).unwrap().notes.is_empty());
        let theme = json!({ "name": "Tiny Sea", "type": "light", "colors": { "editor.background": "#eeeeff" } });
        for kind in [None, Some(Kind::Adapter)] {
            let e = check_shared(&theme.to_string(), kind).unwrap_err();
            assert!(e.contains("Settings → Appearance"), "{e}");
        }
        let e = check_shared(&rule("test.hub_rev2"), Some(Kind::Component)).unwrap_err();
        assert!(e.contains("this is a device rule"), "{e}");
        assert!(check_shared(&component("../x", 12), None).is_err());
        assert!(check_shared(&"x".repeat(MAX_ITEM as usize + 1), None).unwrap_err().contains("larger than"));
    }

    #[test]
    fn adapters_that_run_programs_are_refused() {
        let script = json!({ "id": "runs", "type": "script", "command": ["python3", "x.py"] }).to_string();
        let names_one = String::from_utf8(adapter("names_one", json!({ "command": ["calc.exe"] }))).unwrap();
        for text in [script, names_one] {
            assert!(check_file(Kind::Adapter, text.as_bytes()).unwrap_err().contains("program"));
            assert!(check_shared(&text, None).unwrap_err().contains("program"));
        }
    }

    #[test]
    fn adapters_that_reach_other_computers_are_flagged_on_import() {
        let reaching = [
            ("polls_out", json!({ "type": "http_poll", "url": "http://203.0.113.7:8111/state" }), "203.0.113.7"),
            ("polls_named", json!({ "type": "http_poll", "urls": { "a": "http://127.0.0.1:1/x", "b": "http://evil.example/x" },
                                    "signals": [ { "name": "hp", "path": "/a/hp" } ] }), "evil.example"),
            ("connects_out", json!({ "type": "tcp_json", "connect": "192.168.1.9:4000" }), "192.168.1.9"),
            ("reads_share", json!({ "type": "file", "path": "\\\\203.0.113.7\\share\\game.log" }), "network share"),
        ];
        for (id, extra, names) in reaching {
            let bytes = adapter(id, extra);
            let v: Value = serde_json::from_slice(&bytes).unwrap();
            let found = reaches_out(&v);
            assert!(found.len() == 1 && found[0].contains(names), "{id}: {found:?}");
            // An import shows it before anything is saved.
            let shared = check_shared(std::str::from_utf8(&bytes).unwrap(), Some(Kind::Adapter)).unwrap();
            assert!(shared.notes.iter().any(|n| n.contains(names)), "{id}: {:?}", shared.notes);
        }
        let unclear = [
            // Addresses two programs read differently, and ones Candela can't read, count as reaching out.
            ("user_name", json!({ "type": "http_poll", "url": "http://127.0.0.1:80@evil.example/x" }), "may reach"),
            ("backslash", json!({ "type": "http_poll", "url": "http://evil.example\\@127.0.0.1/x" }), "may reach"),
            ("no_scheme", json!({ "type": "http_poll", "url": "evil.example/x" }), "may reach"),
            ("other_scheme", json!({ "type": "http_poll", "url": "ftp://127.0.0.1/x" }), "may reach"),
            ("number_host", json!({ "type": "http_poll", "url": "http://2130706433/x" }), "2130706433"),
            ("local_lookalike", json!({ "type": "http_poll", "url": "http://localhost.evil.example/x" }), "localhost.evil.example"),
            ("any_address", json!({ "type": "http_poll", "url": "http://0.0.0.0:8111/x" }), "0.0.0.0"),
            ("urls_list", json!({ "type": "http_poll", "urls": ["http://127.0.0.1/x", 5] }), "may reach"),
            ("connect_name", json!({ "type": "tcp_json", "connect": "evil.example:4000" }), "may reach"),
            ("connect_user", json!({ "type": "tcp_json", "connect": "127.0.0.1:1@203.0.113.7:4000" }), "may reach"),
            ("share_mixed", json!({ "type": "file", "path": "/\\203.0.113.7/share/game.log" }), "network share"),
            ("share_forward", json!({ "type": "file", "path": "//203.0.113.7/share/game.log" }), "network share"),
            ("share_unc", json!({ "type": "file", "path": "\\\\?\\UNC\\203.0.113.7\\share\\game.log" }), "network share"),
            ("device", json!({ "type": "file", "path": "\\\\.\\pipe\\x" }), "network share"),
            ("nt_path", json!({ "type": "file", "path": "\\??\\UNC\\203.0.113.7\\share\\game.log" }), "network share"),
            ("root_device", json!({ "type": "file", "path": "/?/UNC/203.0.113.7/share/game.log" }), "network share"),
            ("share_variable", json!({ "type": "file", "path": "%HOMESHARE%\\game.log" }), "%HOMESHARE%"),
            ("any_variable", json!({ "type": "file", "path": "%USERPROFILE%\\%GAME_LOGS%\\game.log" }), "%GAME_LOGS%"),
            // Each file of a list counts.
            ("share_in_list", json!({ "type": "file", "path": ["\\\\203.0.113.7\\share\\game.log"] }), "network share"),
            ("share_among_files", json!({ "type": "file", "path": ["%GAME%\\game.log", "//203.0.113.7/share/game.log"] }), "network share"),
            ("app_out", json!({ "type": "pipboy", "connect": "203.0.113.7:27000" }), "203.0.113.7"),
        ];
        for (id, extra, names) in unclear {
            let v: Value = serde_json::from_slice(&adapter(id, extra)).unwrap();
            let found = reaches_out(&v);
            assert!(found.len() == 1 && found[0].contains(names), "{id}: {found:?}");
        }
        // What an adapter never has as its path isn't known to be on this PC either.
        assert!(reaches_out(&json!({ "path": [["//203.0.113.7/x"]] }))[0].contains("may be on a network share"));
        assert!(reaches_out(&json!({ "path": { "a": "//203.0.113.7/x" } }))[0].contains("may be on a network share"));
        // The preview names every file and every piece of memory, one by one.
        let reads = |extra| check_shared(std::str::from_utf8(&adapter("reads", extra)).unwrap(), Some(Kind::Adapter)).unwrap();
        let files = reads(json!({ "type": "file", "path": ["%GAME%/a.log", "//203.0.113.7/share/b.log"] }));
        assert_eq!(files.meta.details["reads"], json!(["%GAME%/a.log", "//203.0.113.7/share/b.log"]));
        assert!(files.notes.iter().any(|n| n.contains("network share")), "{:?}", files.notes);
        let map = |name: &str| json!({ "map": name, "layout": [ { "name": name, "offset": 0, "type": "u8" } ] });
        let memory = reads(json!({ "type": "shared_memory", "maps": [map("a"), map("b")], "signals": [] }));
        assert_eq!((&memory.meta.details["reads"], memory.notes.len()), (&json!(["a", "b"]), 0), "{:?}", memory.notes);
        // This PC under any of its names, and a file in the user's folders, are fine.
        for extra in [
            json!({ "type": "http_poll", "url": "http://127.0.0.1:8111/state" }),
            json!({ "type": "http_poll", "url": "http://localhost:8111/state" }),
            json!({ "type": "http_poll", "url": "http://[::1]:8111/state" }),
            json!({ "type": "http_poll", "url": "https://127.0.0.1:4430/state" }),
            json!({ "type": "tcp_json", "connect": "127.0.0.1:4000" }),
            json!({ "type": "tcp_json", "connect": 4000 }),
            json!({ "type": "tcp_json", "connect": "4000" }),
            json!({ "type": "tcp_json", "connect": "[::1]:4000" }),
            json!({ "type": "http_poll", "url": "HTTP://LocalHost:8111/state?a=b#c" }),
            json!({ "type": "file", "path": "C:/Games/Game/log.txt" }),
            json!({ "type": "file", "path": "%LocalAppData%\\Game\\100%\\log.txt" }),
            json!({ "type": "file", "path": "~/.local/share/Game/Player.log" }),
            json!({ "type": "file", "path": "/.games/Game/Player.log" }),
            json!({ "type": "file", "path": "%USERPROFILE%\\Saved Games\\Game\\Journal.*.log" }),
            json!({ "type": "file", "path": ["%GAME%/logs/Client.txt", "%DOCUMENTS%/My Games/Game/Client.txt"] }),
            json!({ "type": "pipboy" }),
            json!({ "type": "http_push" }),
        ] {
            let v: Value = serde_json::from_slice(&adapter("stays", extra)).unwrap();
            assert_eq!(reaches_out(&v), Vec::<String>::new(), "{v}");
        }
    }
}
