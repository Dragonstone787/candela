//! What a keyboard's keys do, where the keyboard keeps that itself and lets Candela
//! change it ([`candela_core::keymap`]): read, changed and put back from the Keybinds page.
//!
//! - Reading and writing run on the device's own thread, between two frames of its
//!   lighting ([`Job`], `DeviceManager::keys`).
//! - **A copy first.** Before anything is written the whole map is on disk, in
//!   `keyboards/` next to the settings ([`Copies`]). `first` is from before Candela's
//!   first change and stays for good, to put everything back; `last` is what Candela
//!   left, for a keyboard that lost its keys (a firmware update resets them).
//! - Only the direct result of a click: nothing here runs by itself, from a profile or
//!   from a timer, as every change goes into the keyboard's lasting memory.
//!
//! Routes (see "Keyboards" in docs/develop/api/keyboards.md): `GET /api/keyboards/{id}/keys`, and for this
//! PC only `PATCH /api/keyboards/{id}/keys`, `POST /api/keyboards/{id}/keys/restore` and
//! `POST /api/keyboards/{id}/keys/keep`.

use crate::devices::AskError;
use crate::state::{AppState, lock};
use crate::web::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc};
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use candela_core::DeviceResult;
use candela_core::keymap::does::{does, with_modifiers};
use candela_core::keymap::offer::offered;
use candela_core::keymap::own::order;
use candela_core::keymap::rules::{Warning, may_write, warnings};
use candela_core::keymap::{Board, Change, KeepsKeys, Keys, Map, NotWritten, Numbers, Own, Saved, Spot, With};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

/// One change at a time: two would each start from a map the other is changing.
static BUSY: Mutex<()> = Mutex::new(());

/// What a keyboard's thread is to do with its keys.
#[derive(Clone, Debug)]
pub enum Job {
    /// Reads them. Changes nothing.
    Read,
    /// Writes the changes one after the other, up to one the keyboard doesn't take, and
    /// reads everything again. `saved`: the copy from before; `had`: what the keyboard had
    /// before, read just now.
    Write { changes: Vec<Change>, saved: Saved, had: Keys },
}

/// A keyboard's keys, and what came of a [`Job::Write`].
#[derive(Debug)]
pub struct Done {
    pub ids: (u16, u16),
    pub board: Board,
    pub keys: Keys,
    /// How many of the changes went out: it has them now, but for one whose reading back
    /// is owed ([`NotWritten::Unchecked`]).
    pub written: usize,
    /// Why the next one isn't there; none after it was tried.
    pub stopped: Option<NotWritten>,
}

impl Job {
    pub fn run(&self, kb: &mut dyn KeepsKeys) -> DeviceResult<Done> {
        let (mut written, mut stopped) = (0, None);
        if let Self::Write { changes, saved, .. } = self {
            for change in changes {
                match kb.write_key(change, saved) {
                    Ok(()) => written += 1,
                    Err(why) => {
                        // It went out; only its reading back is owed.
                        written += usize::from(matches!(why, NotWritten::Unchecked));
                        stopped = Some(why);
                        break;
                    }
                }
            }
        }
        let keys = match (kb.read_keys(), self) {
            (Ok(keys), _) => keys,
            // Another program began to use the keyboard, so Candela reads nothing now: what
            // it had, with what went out.
            (Err(_), Self::Write { changes, had, .. }) if kb.held_off().is_some() => {
                let mut keys = had.clone();
                changes.iter().take(written).for_each(|c| keys.map.set(c.at, c.to));
                keys
            }
            (Err(e), _) => return Err(e),
        };
        Ok(Done { ids: kb.ids(), board: kb.board().clone(), keys, written, stopped })
    }
}

/// A keyboard's two copies, in a file of its own.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Copies {
    /// From before Candela's first change; never replaced.
    first: Saved,
    /// As Candela left it.
    last: Saved,
}

impl Copies {
    /// The file for the keyboard with this id. When its firmware changes its protocol or
    /// its layers, the copies from before don't fit any more; they stay in their file.
    fn file(folder: &Path, id: &str, keys: &Keys) -> PathBuf {
        let safe: String = id.chars().map(|c| if c.is_ascii_alphanumeric() || "-_.".contains(c) { c } else { '_' }).collect();
        let Map { layers, rows, cols, knobs, .. } = &keys.map;
        let knobs = knobs.first().map_or(0, Vec::len);
        folder.join(format!("{safe}-{}-{layers}x{rows}x{cols}x{knobs}.json", keys.protocol))
    }

    /// `None` when there is no such file.
    fn read(file: &Path) -> Result<Option<Self>, String> {
        let bytes = match std::fs::read(file) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.to_string()),
        };
        serde_json::from_slice(&bytes).map(Some).map_err(|e| e.to_string())
    }

    fn fits(&self, ids: (u16, u16), keys: &Keys) -> bool {
        self.first.fits(ids, keys) && self.last.fits(ids, keys)
    }

    /// The copies of the keyboard that answered `now`. One without a serial number has its
    /// USB port for an id: in another port it is known by its keys, if they are as Candela
    /// left them. `Err` for a file that is there and no copy of it: it isn't overwritten.
    fn of(folder: &Path, id: &str, now: &Done) -> Result<Option<Self>, String> {
        let file = Self::file(folder, id, &now.keys);
        let own = Self::read(&file).and_then(|own| match own {
            Some(copies) if !copies.fits(now.ids, &now.keys) => Err("it is from another keyboard".into()),
            own => Ok(own),
        });
        match own {
            Ok(None) => {}
            own => return own.map_err(|e| format!("the copy of this keyboard's keys can't be used ({}: {e})", file.display())),
        }
        let others = std::fs::read_dir(folder).into_iter().flatten().flatten();
        Ok(others
            .filter_map(|entry| Self::read(&entry.path()).ok().flatten())
            .find(|c| c.fits(now.ids, &now.keys) && c.last.map == now.keys.map))
    }

    fn write(&self, folder: &Path, id: &str, now: &Done) -> Result<(), String> {
        let file = Self::file(folder, id, &now.keys);
        let bytes = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        candela_games::files::write(&file, &bytes).map_err(|e| format!("cannot write {}: {e}", file.display()))
    }
}

/// A copy of the keys as they are now.
fn copy_of(now: &Done) -> Saved {
    let at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    Saved { vid: now.ids.0, pid: now.ids.1, protocol: now.keys.protocol, at, map: now.keys.map.clone() }
}

/// A keyboard's keys now, with Candela's copies of them.
struct Seen {
    now: Done,
    copies: Option<Copies>,
    /// What the numbers of the keyboard's own keys do.
    own: Vec<Own>,
}

impl Seen {
    fn new(now: Done, copies: Option<Copies>) -> Self {
        let delivered = copies.as_ref().map_or(&now.keys.map, |c| &c.first.map);
        let own = Numbers::of(now.keys.protocol).map(|n| order(&now.board, n, delivered)).unwrap_or_default();
        Self { now, copies, own }
    }

    /// What differs now from `copy`.
    fn differs(&self, copy: &Saved) -> Vec<Spot> {
        self.now.keys.map.differences(&copy.map, &self.now.board)
    }

    /// The changes that give the keyboard the keys of `copy` again.
    fn back_to(&self, copy: &Saved) -> Vec<Change> {
        let number = |map: &Map, at: Spot| map.get(at).unwrap_or_default();
        let change = |at: Spot| Change { at, was: number(&self.now.keys.map, at), to: number(&copy.map, at) };
        self.differs(copy).into_iter().map(change).collect()
    }

    /// What the page shows.
    fn view(&self) -> Value {
        let Done { board, keys: Keys { protocol, map, base, .. }, .. } = &self.now;
        let offered = offered(board, &self.now.keys, &self.own);
        let first = self.copies.as_ref().map(|c| &c.first);
        let changed: Vec<(Spot, u16)> =
            first.map_or_else(Vec::new, |copy| self.back_to(copy).into_iter().map(|c| (c.at, c.to)).collect());
        let mut used: BTreeSet<u16> = map.spots(board).into_iter().filter_map(|at| map.get(at)).collect();
        used.extend(offered.iter().flat_map(|g| &g.numbers));
        used.extend(changed.iter().map(|(_, n)| n));
        let numbers: BTreeMap<u16, _> =
            Numbers::of(*protocol).map(|n| used.into_iter().map(|u| (u, does(u, n, &self.own))).collect()).unwrap_or_default();
        let layers: Vec<Value> = (0..usize::from(map.layers)).map(|l| json!({ "role": board.roles.get(l) })).collect();
        let on_each_layer = |cell| (0..map.layers).filter_map(move |layer| map.key(layer, cell)).collect::<Vec<u16>>();
        let cells: BTreeMap<String, Vec<u16>> = board.cells().map(|cell| (cell.to_string(), on_each_layer(cell))).collect();
        let knobs = map.knobs.first().map_or(0, Vec::len);
        let turns: Vec<Vec<[u16; 2]>> = (0..knobs).map(|k| map.knobs.iter().map(|layer| layer[k]).collect()).collect();
        json!({
            "name": board.name,
            "board": { "width": board.width, "height": board.height, "keys": board.keys, "knobs": board.knobs },
            "layers": layers,
            "in_use": base,
            "map": cells,
            "turns": turns,
            "numbers": numbers,
            "offered": offered,
            "copy": first.map(|c| json!({ "at": c.at })),
            "changed": changed.iter().map(|(at, first)| json!({ "at": at, "first": first })).collect::<Vec<_>>(),
            "elsewhere": self.copies.as_ref().map_or(0, |c| self.differs(&c.last).len()),
        })
    }
}

/// Why nothing was changed.
enum No {
    Error(ApiError),
    /// The user is to be asked first.
    Ask(Vec<Warning>),
}

impl From<ApiError> for No {
    fn from(e: ApiError) -> Self {
        Self::Error(e)
    }
}

impl IntoResponse for No {
    fn into_response(self) -> Response {
        match self {
            Self::Error(e) => e.into_response(),
            Self::Ask(warnings) => {
                let said = "nothing was changed: this has consequences to ask about first (\"sure\": true changes it)";
                (StatusCode::CONFLICT, Json(json!({ "error": said, "warnings": warnings }))).into_response()
            }
        }
    }
}

/// Where the copies are.
fn folder(s: &AppState) -> PathBuf {
    s.config_path.parent().unwrap_or(Path::new(".")).join("keyboards")
}

fn ask(s: &AppState, id: &str, job: Job) -> Result<Done, ApiError> {
    s.devices.keys(id, job).map_err(|e| match e {
        AskError::NoDevice => ApiError::not_found("no such keyboard"),
        AskError::Unsupported(why) => ApiError::bad(why),
        AskError::Failed(why) => {
            tracing::warn!("the keys stored in {id}: {why}");
            ApiError::upstream(why)
        }
    })
}

/// The keyboard's keys, read anew.
fn look(s: &AppState, id: &str) -> Result<Value, ApiError> {
    let now = ask(s, id, Job::Read)?;
    let copies = Copies::of(&folder(s), id, &now).unwrap_or_else(|e| {
        tracing::warn!("{e}");
        None
    });
    Ok(Seen::new(now, copies).view())
}

/// Changes keys. `wanted` says which, from what the keyboard has now, and the copy that
/// holds what they may be put back to.
fn change(s: &AppState, id: &str, wanted: impl FnOnce(&Seen) -> Result<(Vec<Change>, Option<Saved>), No>) -> Result<Value, No> {
    let _one = lock(&BUSY);
    let folder = folder(s);
    let now = ask(s, id, Job::Read)?;
    let copies = Copies::of(&folder, id, &now).map_err(ApiError::internal)?;
    let seen = Seen::new(now, copies);
    let (changes, saved) = wanted(&seen)?;
    let Seen { now, copies, .. } = seen;
    let before = copy_of(&now);
    let mut copies = copies.unwrap_or_else(|| Copies { first: before.clone(), last: before.clone() });
    // What the keyboard is to have, kept before it does: a change that is cut off halfway
    // can be finished from it. Only the keys changed now are set in the copy of how
    // Candela left it: keys changed elsewhere since stay noticed there, until "Keep it
    // this way" (or putting them back).
    copies.last.at = before.at;
    changes.iter().for_each(|c| copies.last.map.set(c.at, c.to));
    copies.write(&folder, id, &now).map_err(ApiError::internal)?;
    let saved = saved.unwrap_or_else(|| copies.first.clone());
    let asked = changes.len();
    let spots: Vec<Spot> = changes.iter().map(|c| c.at).collect();
    let done = ask(s, id, Job::Write { changes, saved, had: now.keys.clone() })?;
    match &done.stopped {
        None => tracing::info!("{}: {asked} stored in the keyboard's own memory", done.board.name),
        Some(why) => tracing::warn!("{}: {} of {asked} stored in the keyboard's own memory, then: {why}", done.board.name, done.written),
    }
    // What the changed keys do now, where that isn't what was asked (cut off halfway).
    if done.keys.map.same_shape(&copies.last.map) {
        let mut moved = false;
        for at in spots {
            if let Some(n) = done.keys.map.get(at)
                && copies.last.map.get(at) != Some(n)
            {
                copies.last.map.set(at, n);
                moved = true;
            }
        }
        if moved && let Err(e) = copies.write(&folder, id, &done) {
            tracing::warn!("{e}");
        }
    }
    let error = done.stopped.as_ref().map(|why| {
        let code = match why {
            NotWritten::Changed(_) => "changed",
            NotWritten::NotTaken(_) => "not_taken",
            NotWritten::Refused(_) => "refused",
            NotWritten::Unchecked => "unchecked",
            NotWritten::Device(_) => "device",
        };
        json!({ "code": code, "text": why.to_string() })
    });
    let result = json!({ "written": done.written, "error": error });
    let mut view = Seen::new(done, Some(copies)).view();
    view["result"] = result;
    Ok(view)
}

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/keyboards/{id}/keys", get(get_keys).patch(patch_keys))
        .route("/api/keyboards/{id}/keys/restore", post(restore_keys))
        .route("/api/keyboards/{id}/keys/keep", post(keep_keys))
}

/// `GET /api/keyboards/{id}/keys`: what every key does, asked of the keyboard anew.
async fn get_keys(State(s): St, axum::extract::Path(id): axum::extract::Path<String>) -> ApiResult {
    Ok(Json(blocking(move || look(&s, &id)).await??))
}

/// One key's new job.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Wanted {
    at: Spot,
    /// What the page showed there: a key changed since then isn't touched.
    was: u16,
    to: u16,
    /// Modifiers sent along with a plain key: "Ctrl", "Alt", "Shift", "Win".
    #[serde(default)]
    with: Vec<String>,
    /// The right-hand ones.
    #[serde(default)]
    right: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct KeysPatch {
    changes: Vec<Wanted>,
    /// The user was asked what there is to ask.
    #[serde(default)]
    sure: bool,
}

impl KeysPatch {
    /// The changes, checked against what the keyboard has now: all of them, before the
    /// first is written.
    fn changes(&self, seen: &Seen) -> Result<Vec<Change>, No> {
        let Seen { now, copies, own } = seen;
        if self.changes.is_empty() {
            return Err(ApiError::bad("no key to change").into());
        }
        let mut changes = Vec::new();
        let mut spots = HashSet::new();
        for Wanted { at, was, to, with, right } in &self.changes {
            let with = With::named(with).ok_or_else(|| ApiError::bad(format!("{with:?}: a modifier is Ctrl, Alt, Shift or Win")))?;
            let plain = with.is_empty();
            let to = if plain { Some(*to) } else { with_modifiers(*to, with, *right) };
            let to = to.ok_or_else(|| ApiError::bad("only a plain key can have modifiers"))?;
            if !spots.insert(*at) {
                return Err(ApiError::bad(format!("the {at} is there twice")).into());
            }
            match now.keys.map.get(*at) {
                None => return Err(ApiError::bad(format!("this keyboard has no {at}")).into()),
                Some(n) if n != *was => {
                    return Err(ApiError::busy(format!("the {at} does something else by now; nothing was changed")).into());
                }
                Some(_) => changes.push(Change { at: *at, was: *was, to }),
            }
        }
        let before = copy_of(now);
        let saved = copies.as_ref().map_or(&before, |c| &c.first);
        for change in &changes {
            may_write(change, now.ids, &now.board, &now.keys, own, saved).map_err(ApiError::bad)?;
        }
        let asks = warnings(&changes, &now.board, &now.keys, own, copies.as_ref().map(|c| &c.first));
        if asks.is_empty() || self.sure { Ok(changes) } else { Err(No::Ask(asks)) }
    }
}

/// `PATCH /api/keyboards/{id}/keys {changes, sure?}`: the keys as they are then, with
/// `result`. 409 with `warnings` when there is something to ask first.
async fn patch_keys(
    State(s): St,
    peer: Option<Peer>,
    axum::extract::Path(id): axum::extract::Path<String>,
    ApiJson(patch): ApiJson<KeysPatch>,
) -> Result<Json<Value>, No> {
    from_this_pc(peer)?;
    Ok(Json(blocking(move || change(&s, &id, |seen| Ok((patch.changes(seen)?, None)))).await??))
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Copy {
    /// As it was before Candela's first change.
    First,
    /// As Candela left it.
    Last,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Restore {
    to: Copy,
}

fn no_copy() -> ApiError {
    ApiError::not_found("there is no copy of this keyboard's keys: Candela hasn't changed any")
}

/// `POST /api/keyboards/{id}/keys/restore {to}`: writes what differs from the copy.
async fn restore_keys(
    State(s): St,
    peer: Option<Peer>,
    axum::extract::Path(id): axum::extract::Path<String>,
    ApiJson(Restore { to }): ApiJson<Restore>,
) -> Result<Json<Value>, No> {
    from_this_pc(peer)?;
    let back = move |seen: &Seen| {
        let copies = seen.copies.as_ref().ok_or_else(no_copy)?;
        let copy = match to {
            Copy::First => &copies.first,
            Copy::Last => &copies.last,
        };
        Ok((seen.back_to(copy), Some(copy.clone())))
    };
    Ok(Json(blocking(move || change(&s, &id, back)).await??))
}

/// `POST /api/keyboards/{id}/keys/keep`: what the keyboard has now is right, although
/// Candela left it otherwise. Writes nothing to the keyboard.
async fn keep_keys(
    State(s): St,
    peer: Option<Peer>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> ApiResult {
    from_this_pc(peer)?;
    let keep = move || {
        let _one = lock(&BUSY);
        let folder = folder(&s);
        let now = ask(&s, &id, Job::Read)?;
        let mut copies = Copies::of(&folder, &id, &now).map_err(ApiError::internal)?.ok_or_else(no_copy)?;
        copies.last = copy_of(&now);
        copies.write(&folder, &id, &now).map_err(ApiError::internal)?;
        Ok::<_, ApiError>(Seen::new(now, Some(copies)).view())
    };
    Ok(Json(blocking(keep).await??))
}
