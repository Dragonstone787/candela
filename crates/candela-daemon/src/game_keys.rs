//! A game's keys for the Keybinds page's Games tab: the file the game keeps its key
//! bindings in, found on this PC ([`find`]) and read by [`candela_games::keys`]. Only
//! reading: nothing is ever written to a game's file or into a game's folder.
//!
//! Files are looked at when the page or the hotkey dialog asks, and read again only when
//! their time or size changed since the last look: never at intervals, never because a
//! game started. Nothing is asked of a game or its launcher, and no process is opened.
//! No answer holds a path, since paths hold the user's name: a file is named by its last
//! part only.
//!
//! Routes (see "Game keys" in docs/develop/api/keyboards.md), readable by paired
//! computers like the keyboards: `GET /api/games/keys`, `GET /api/games/keys/{id}`. The
//! hotkey dialog's `POST /api/hotkeys/check` says what a key does in the games here
//! ([`doing`]). With `--demo` the routes answer made-up games ([`demo`]).

pub mod cli;
mod demo;
mod find;
mod places;

use crate::state::{AppState, lock};
use crate::web::{ApiError, ApiResult, St, blocking};
use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use candela_games::keys::{self, Description, GameKeys, Holds, KeysError, Letters, Part};
use find::{Env, Look};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The games a key is told for in the hotkey dialog, at most.
const MAX_GAMES: usize = 3;
/// The actions told for one game, at most.
const MAX_ACTIONS: usize = 6;

/// The account's file of places games were found ([`places`]); none for a run with
/// another settings file. Set once at the start.
static PLACES_FILE: OnceLock<Option<PathBuf>> = OnceLock::new();

/// What was read last, by file: kept while the file's time and size stay.
static READ: Mutex<BTreeMap<(String, PathBuf), Cached>> = Mutex::new(BTreeMap::new());
/// Files kept read at most (a game has one at a time).
const MAX_CACHED: usize = 32;

/// The games as last looked at, for the hotkey dialog's checks ([`doing`]): one look
/// serves the checks of a few seconds, and the routes look afresh and renew it.
static LOOKED: Mutex<Option<(Instant, Vec<Seen>)>> = Mutex::new(None);
/// How long one look serves the hotkey checks.
const LOOK_KEPT: Duration = Duration::from_secs(5);

struct Cached {
    modified: SystemTime,
    len: u64,
    letters: Letters,
    result: Result<GameKeys, KeysError>,
}

/// Where the places of games are kept: in the account's local Candela folder, for the
/// account's own service (`local_data`, `None` for any other run).
pub fn keep_places_in(local_data: Option<&std::path::Path>) {
    let _ = PLACES_FILE.set(local_data.map(|d| d.join("candela").join(places::FILE)));
}

/// What a game's file was found to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GameState {
    Read,
    NoFile,
    CantRead,
    NotHere,
}

impl GameState {
    fn as_str(self) -> &'static str {
        match self {
            GameState::Read => "read",
            GameState::NoFile => "no_file",
            GameState::CantRead => "cant_read",
            GameState::NotHere => "not_here",
        }
    }
}

/// The file, as the page may see it: its last part, when it changed, which install.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FileInfo {
    pub name: String,
    /// Seconds since 1970.
    pub changed: u64,
    pub from: Option<String>,
}

/// One game as looked at now.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Seen {
    pub id: String,
    pub name: String,
    pub experimental: bool,
    /// Whether the game's file holds every action or only what the player changed
    /// (from its description).
    pub holds: Holds,
    pub state: GameState,
    pub keys: Option<GameKeys>,
    pub error: Option<KeysError>,
    pub file: Option<FileInfo>,
}

/// The layout in use, for files that name keys by letter.
fn letters_in_use() -> Letters {
    #[cfg(windows)]
    {
        let (language, typed) = crate::hotkeys::letters_in_use();
        Letters::new(language, typed)
    }
    #[cfg(not(windows))]
    {
        Letters::american()
    }
}

/// This PC's folders, the programs of games that run, and the launchers' records.
fn this_pc(state: &AppState) -> Env {
    let names: std::collections::BTreeSet<String> =
        keys::builtin().iter().filter_map(|d| d.process.as_deref()).map(find::bare).collect();
    let running = state
        .game_ctx
        .processes
        .named(&names)
        .into_iter()
        .filter_map(|n| {
            let path = n.path?;
            #[cfg(windows)]
            let path = find::with_drive(&path)?;
            #[cfg(not(windows))]
            let path = PathBuf::from(path);
            Some((n.name, path))
        })
        .collect();
    let vars = keys::FOLDER_VARIABLES.iter().filter_map(|v| Some((v.to_string(), PathBuf::from(std::env::var_os(v)?)))).collect();
    let mut documents: Vec<PathBuf> = Vec::new();
    if cfg!(windows) {
        documents.extend(dirs::document_dir());
        documents.extend(std::env::var_os("USERPROFILE").map(|u| PathBuf::from(u).join("Documents")));
    }
    Env {
        windows: cfg!(windows),
        vars,
        documents,
        home: dirs::home_dir(),
        steam_roots: crate::game_icons::steam_roots(),
        running,
        registry: Box::new(registry),
        remembered: places::Remembered::at(PLACES_FILE.get().cloned().flatten()),
        local: find::on_this_pc,
    }
}

/// A string value of the user's or the PC's registry (`HKCU\…`, `HKLM\…`).
fn registry(key: &str, value: &str) -> Option<String> {
    #[cfg(windows)]
    {
        use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
        let (hive, rest) = key.split_once('\\')?;
        let root = match hive {
            "HKCU" => HKEY_CURRENT_USER,
            "HKLM" => HKEY_LOCAL_MACHINE,
            _ => return None,
        };
        crate::system::win::reg_string(root, rest, Some(value))
    }
    #[cfg(not(windows))]
    {
        let _ = (key, value);
        None
    }
}

/// Looks at game `desc` on this PC: finds its file and reads it when it changed.
fn see(env: &Env, desc: &Description, letters: &Letters) -> Seen {
    let mut seen = Seen {
        id: desc.id.clone(),
        name: desc.name.clone(),
        experimental: desc.experimental,
        holds: desc.holds,
        state: GameState::NotHere,
        keys: None,
        error: None,
        file: None,
    };
    let found = match find::look(env, desc) {
        Look::NotHere => return seen,
        Look::NoFile => {
            seen.state = GameState::NoFile;
            return seen;
        }
        Look::Found(f) => f,
    };
    let key = (desc.id.clone(), found.path.clone());
    let kept = lock(&READ)
        .get(&key)
        .filter(|c| c.modified == found.modified && c.len == found.len && c.letters == *letters)
        .map(|c| c.result.clone());
    // Read and taken apart without the lock: another request's games don't wait for it.
    let result = kept.unwrap_or_else(|| {
        let result = candela_games::files::read(&found.path, keys::MAX_FILE)
            .map_err(|e| KeysError { text: read_error(&e), line: None })
            .and_then(|bytes| keys::read(desc, &bytes, letters));
        if let Err(e) = &result {
            tracing::debug!("game keys: {} can't be read: {e}", desc.id);
        }
        let mut cache = lock(&READ);
        if cache.len() >= MAX_CACHED && !cache.contains_key(&key) {
            cache.clear();
        }
        cache.insert(key, Cached { modified: found.modified, len: found.len, letters: letters.clone(), result: result.clone() });
        result
    });
    match result {
        Ok(mut k) => {
            seen.state = GameState::Read;
            k.complete &= !found.partial;
            seen.keys = Some(k);
            seen.file = Some(FileInfo {
                name: found.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                changed: found.modified.duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
                from: found.from,
            });
        }
        Err(e) => {
            seen.state = GameState::CantRead;
            seen.error = Some(e);
        }
    }
    seen
}

/// Why a file couldn't be opened, in words without its path.
fn read_error(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::PermissionDenied => "Candela may not open the file.".into(),
        std::io::ErrorKind::InvalidData => format!("The file is larger than {} MB.", keys::MAX_FILE >> 20),
        _ if candela_core::files::is_link_error(e) => "The file is a link, which Candela doesn't follow with administrator rights.".into(),
        _ => "The file can't be opened.".into(),
    }
}

/// Every game, those on this PC first, looked at now; the hotkey checks of the next
/// seconds use this look ([`looked`]).
fn all(state: &AppState) -> Vec<Seen> {
    if demo(state) {
        return demo::games();
    }
    let env = this_pc(state);
    let letters = letters_in_use();
    let mut seen: Vec<Seen> = keys::builtin().iter().map(|d| see(&env, d, &letters)).collect();
    seen.sort_by_key(|s| s.state == GameState::NotHere);
    *lock(&LOOKED) = Some((Instant::now(), seen.clone()));
    seen
}

/// Every game as looked at in the last seconds, or looked at now: a hotkey dialog checks
/// a key at each press, and each look searches the PC's folders.
fn looked(state: &AppState) -> Vec<Seen> {
    if demo(state) {
        return demo::games();
    }
    let kept = lock(&LOOKED).as_ref().filter(|(at, _)| at.elapsed() < LOOK_KEPT).map(|(_, seen)| seen.clone());
    kept.unwrap_or_else(|| all(state))
}

/// Game `id`; `None` without a description.
fn one(state: &AppState, id: &str) -> Option<Seen> {
    if demo(state) {
        return demo::games().into_iter().find(|s| s.id == id);
    }
    let desc = keys::by_id(id)?;
    let seen = see(&this_pc(state), desc, &letters_in_use());
    // The hotkey checks' look gets this game as it is now.
    if let Some((_, games)) = lock(&LOOKED).as_mut()
        && let Some(was) = games.iter_mut().find(|s| s.id == seen.id)
    {
        *was = seen.clone();
    }
    Some(seen)
}

fn demo(state: &AppState) -> bool {
    state.overrides.demo(&lock(&state.config))
}

/// A game as the list has it.
fn listed(s: &Seen) -> Value {
    let mut v = json!({ "id": s.id, "name": s.name, "state": s.state.as_str(), "experimental": s.experimental });
    if let (GameState::Read, Some(k)) = (s.state, &s.keys) {
        v["complete"] = json!(k.complete);
        v["holds"] = json!(s.holds);
        v["actions"] = json!(k.actions.len());
        v["bound"] = json!(k.actions.iter().filter(|a| !a.bindings.is_empty()).count());
        v["file"] = file_json(s.file.as_ref());
    }
    if let Some(e) = &s.error {
        v["error"] = error_json(e);
    }
    v
}

/// A game with its keys.
fn whole(s: &Seen) -> Value {
    let empty = GameKeys { complete: false, preset: None, layout: None, groups: Vec::new(), actions: Vec::new(), unknown: 0, unknown_names: Vec::new() };
    let k = s.keys.as_ref().unwrap_or(&empty);
    let mut v = json!({
        "id": s.id,
        "name": s.name,
        "state": s.state.as_str(),
        "experimental": s.experimental,
        "complete": k.complete,
        "holds": s.holds,
        "preset": k.preset,
        "layout": k.layout,
        "groups": k.groups,
        "actions": k.actions,
        "unknown": k.unknown,
        "file": if s.state == GameState::Read { file_json(s.file.as_ref()) } else { Value::Null },
    });
    if let Some(e) = &s.error {
        v["error"] = error_json(e);
    }
    v
}

fn file_json(f: Option<&FileInfo>) -> Value {
    let Some(f) = f else { return Value::Null };
    let mut v = json!({ "name": f.name, "changed": f.changed });
    if let Some(from) = &f.from {
        v["from"] = json!(from);
    }
    v
}

fn error_json(e: &KeysError) -> Value {
    json!({ "text": e.text, "line": e.line })
}

pub fn routes() -> Router<Arc<AppState>> {
    Router::new().route("/api/games/keys", get(get_all)).route("/api/games/keys/{id}", get(get_one))
}

/// `GET /api/games/keys`: every game Candela has a description for.
async fn get_all(State(s): St) -> ApiResult {
    let games = blocking(move || all(&s).iter().map(listed).collect::<Vec<_>>()).await?;
    Ok(Json(json!({ "games": games })))
}

/// `GET /api/games/keys/{id}`: one game with its keys.
async fn get_one(State(s): St, Path(id): Path<String>) -> ApiResult {
    let seen = blocking(move || one(&s, &id)).await?;
    seen.map(|s| Json(whole(&s))).ok_or_else(|| ApiError::not_found("no game with that id"))
}

/// A hotkey's key as a game's binding has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Input<'a> {
    /// A key, by its place on the keyboard (`KeyJ`).
    Key(&'a str),
    /// A button of the mouse, as the answers name it (`back`).
    Mouse(&'a str),
}

impl Input<'_> {
    fn is(self, part: &Part) -> bool {
        match (self, part) {
            (Input::Key(place), Part::Key(key)) => *key == place,
            (Input::Mouse(button), Part::Mouse(named)) => named == button,
            _ => false,
        }
    }
}

/// What a hotkey's key does in the games of this PC whose keys were read: for `POST
/// /api/hotkeys/check`. A game's binding counts only when its parts are exactly that key
/// or button and the modifiers `held` (Ctrl, Alt, Shift, Windows). Three games at most,
/// and six actions of each: `more` says how many besides.
pub(crate) fn doing(state: &AppState, input: Input, held: [bool; 4]) -> Vec<Value> {
    let mut out = Vec::new();
    for s in looked(state) {
        let Some(k) = s.keys.as_ref().filter(|_| s.state == GameState::Read) else { continue };
        let mut actions: Vec<&str> = Vec::new();
        for a in &k.actions {
            if a.bindings.iter().any(|b| is_exactly(&b.parts, input, held)) && !actions.contains(&a.name.as_str()) {
                actions.push(&a.name);
            }
        }
        if !actions.is_empty() {
            out.push(told(&s.id, &s.name, actions));
            if out.len() == MAX_GAMES {
                break;
            }
        }
    }
    out
}

/// One game in the hotkey check's answer: its first actions, and how many it has besides.
fn told(id: &str, name: &str, mut actions: Vec<&str>) -> Value {
    let more = actions.len().saturating_sub(MAX_ACTIONS);
    actions.truncate(MAX_ACTIONS);
    let mut game = json!({ "id": id, "name": name, "actions": actions });
    if more > 0 {
        game["more"] = json!(more);
    }
    game
}

/// Whether a binding is exactly `input` with the modifiers `held` (Ctrl, Alt, Shift,
/// Windows), either side's modifier key for each.
fn is_exactly(parts: &[Part], input: Input, held: [bool; 4]) -> bool {
    let mut with = [false; 4];
    let mut found = false;
    for p in parts {
        let which = match p {
            Part::Key("ControlLeft" | "ControlRight") => Some(0),
            Part::Key("AltLeft" | "AltRight") => Some(1),
            Part::Key("ShiftLeft" | "ShiftRight") => Some(2),
            Part::Key("MetaLeft" | "MetaRight") => Some(3),
            _ => None,
        };
        match which {
            // The same modifier twice (both Ctrl keys) is no hotkey's.
            Some(i) if with[i] => return false,
            Some(i) => with[i] = true,
            None if !found && input.is(p) => found = true,
            None => return false,
        }
    }
    found && with == held
}

#[cfg(test)]
mod tests;
