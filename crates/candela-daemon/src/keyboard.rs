//! Keyboard layouts of the user's own, the "Keyboard layouts" module: a layout Windows
//! has, with keys in other places. It is for those who type on a keyboard with one
//! language's keys and want another's characters, such as the US layout for programming
//! on a German keyboard, where Y and Z should stay where they are printed. Accent keys can
//! type at once too, instead of waiting for the next letter.
//!
//! - Candela makes a **Windows layout**, the same kind as Windows' own (`candela_kbd`),
//!   and puts it into the user's list of keyboards. Windows does the typing: no key goes
//!   through Candela, everything works while Candela isn't running, and the user changes
//!   to it with Win+Space like to any other. Letters and shortcuts move together.
//! - Putting one on the PC needs administrator rights ([`jobs`]), the rest is done as the
//!   user ([`user`]). The sign-in screen keeps the keyboard it has.
//! - The settings hold what a layout is made from ([`Wanted`]), never its file; the PC
//!   remembers the same in its registry, so a layout stays known when the settings are
//!   started anew. The page lists both.
//! - Layouts stay in Windows when the module is removed; Candela's uninstaller takes them
//!   all away.
//! - Windows only, on PCs with an x64 processor. The demo and the tests have a made-up PC
//!   ([`demo`]).
//!
//! Routes (see "Keyboard layouts" in docs/develop/api/keyboards.md), all for this PC only:
//! `GET /api/keyboard`, `POST /api/keyboard/preview`, `POST /api/keyboard/layouts`,
//! `PUT|DELETE /api/keyboard/layouts/{id}`.

pub mod demo;
pub mod jobs;
pub mod pc;
pub mod recipe;
pub mod user;
#[cfg(windows)]
pub mod win;

use crate::config::Config;
use crate::state::{AppState, lock};
use crate::web::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc};
use axum::extract::{Path, State};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use candela_kbd::moves::{result, tidy};
use candela_kbd::{Layout, Swap, Typed, places};
use jobs::{Code, Trouble};
use pc::{Entry, Folder, Language, Pc};
use recipe::{Klid, Wanted, check_name, new_id};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use user::OnPc;

/// The module's id on the Modules page.
pub const MODULE_ID: &str = "keyboard_layouts";
/// More than anyone needs, and fewer than Windows has room for.
const MAX_LAYOUTS: usize = 50;

/// Whether the module is on.
pub fn enabled(cfg: &Config) -> bool {
    crate::modules::installed(cfg, MODULE_ID)
}

/// Whether the module is offered here: where there is a PC it can work on.
pub fn offered(s: &AppState) -> bool {
    s.keyboard.pc.is_some()
}

pub struct KeyboardService {
    /// Windows, or the made-up PC of the demo and the tests; `None` elsewhere.
    pc: Option<Arc<dyn Pc>>,
    /// Held while a layout is put on or taken away: one at a time.
    busy: Mutex<()>,
    /// Which of Windows' layouts Candela can use, by their files: reading all 200 takes a
    /// moment, and they don't change while Windows runs.
    usable: Mutex<HashMap<String, bool>>,
}

impl KeyboardService {
    pub fn new(demo: bool) -> KeyboardService {
        #[cfg(windows)]
        let here: Option<Arc<dyn Pc>> = Some(Arc::new(win::Windows));
        #[cfg(not(windows))]
        let here: Option<Arc<dyn Pc>> = None;
        // The tests never see the PC they run on.
        KeyboardService::on(if demo || cfg!(test) { Some(Arc::new(demo::MadeUp::new())) } else { here })
    }

    pub fn on(pc: Option<Arc<dyn Pc>>) -> KeyboardService {
        KeyboardService { pc, busy: Mutex::default(), usable: Mutex::default() }
    }

    fn pc(&self) -> Result<Arc<dyn Pc>, ApiError> {
        self.pc.clone().ok_or_else(|| ApiError::bad("keyboard layouts are for Windows"))
    }

    /// The right to change something, if nothing else is being changed.
    fn begin(&self) -> Result<MutexGuard<'_, ()>, ApiError> {
        match self.busy.try_lock() {
            Ok(guard) => Ok(guard),
            Err(TryLockError::Poisoned(e)) => Ok(e.into_inner()),
            Err(TryLockError::WouldBlock) => Err(ApiError::busy("another keyboard layout is being changed; try again once it's done")),
        }
    }

    fn usable(&self, pc: &dyn Pc, entry: &Entry) -> bool {
        if let Some(known) = lock(&self.usable).get(&entry.file) {
            return *known;
        }
        let file = pc.read(Folder::System, &entry.file);
        let usable = file.is_ok_and(|bytes| candela_kbd::read(&bytes).is_ok());
        lock(&self.usable).insert(entry.file.clone(), usable);
        usable
    }
}

/// The characters of the keys that change places, as `base` labels them: `Y`, `Z`.
fn moved(base: &Layout, moves: &[Swap]) -> Vec<String> {
    let label = |scan: u8| match base.legend(scan).map(|l| l.plain) {
        Some(Typed::Text(text)) => text.to_uppercase(),
        Some(Typed::Accent(accent)) => accent.to_string(),
        _ => code(scan).to_string(),
    };
    result(moves).into_keys().map(label).collect()
}

/// The browsers' name for a place.
fn code(scan: u8) -> &'static str {
    places::by_scan(scan).map_or("", |p| p.code)
}

/// Every layout the page lists: those in the settings, then those only the PC knows
/// (another account's, or from before the settings were started anew).
fn all(cfg: &Config, there: &[OnPc]) -> Vec<Wanted> {
    let mut list = cfg.keyboard.layouts.clone();
    for on in there {
        if !list.iter().any(|w| w.id == on.recipe.id) {
            list.push(on.recipe.wanted());
        }
    }
    list
}

/// What the page shows.
fn view(s: &AppState) -> Value {
    let read = s.keyboard.pc.as_ref().map(|pc| read_view(s, &**pc));
    let (mut view, error) = match read {
        Some(Ok(view)) => (view, None),
        Some(Err(why)) => (json!({}), Some(why)),
        None => (json!({}), None),
    };
    view["available"] = json!(s.keyboard.pc.is_some());
    view["error"] = json!(error);
    view["busy"] = json!(matches!(s.keyboard.busy.try_lock(), Err(TryLockError::WouldBlock)));
    view
}

fn read_view(s: &AppState, pc: &dyn Pc) -> Result<Value, String> {
    let cfg = lock(&s.config).clone();
    let (entries, languages) = (pc.entries()?, pc.languages()?);
    let there = user::on_pc(pc, &entries)?;
    let made: Vec<Klid> = pc.made()?.iter().map(|m| m.id).collect();
    let wanted = all(&cfg, &there);
    let layouts: Vec<Value> = wanted
        .iter()
        .map(|w| {
            let mut view = layout_view(pc, &entries, &languages, &there, w);
            view["known"] = json!(cfg.keyboard.layouts.iter().any(|l| l.id == w.id));
            view
        })
        .collect();
    let mine = |id: Klid| languages.iter().any(|l| l.layouts.contains(&id));
    let mut windows: Vec<&Entry> = entries.iter().filter(|e| !made.contains(&e.id)).collect();
    windows.sort_by_key(|e| (e.name.to_lowercase(), e.id));
    let windows: Vec<Value> = windows
        .iter()
        .map(|e| json!({ "id": e.id, "name": e.name, "mine": mine(e.id), "usable": s.keyboard.usable(pc, e) }))
        .collect();
    let languages_view: Vec<Value> = languages.iter().map(|l| json!({ "tag": l.tag, "layouts": l.layouts })).collect();
    Ok(json!({
        "layouts": layouts,
        "windows": windows,
        "languages": languages_view,
    }))
}

/// A layout of the user's, for the page.
fn layout_view(pc: &dyn Pc, entries: &[Entry], languages: &[Language], there: &[OnPc], wanted: &Wanted) -> Value {
    let there: Vec<&OnPc> = there.iter().filter(|l| l.recipe.id == wanted.id).collect();
    let made_from = |w: &Wanted| (w.name.clone(), w.base, w.letters, w.swaps.clone(), w.accents_at_once);
    let here = there.iter().find(|l| l.whole && made_from(&l.recipe.wanted()) == made_from(wanted));
    // Where the user has it, or the one it is to take the place of.
    let ids: Vec<Klid> = here.map_or_else(|| there.iter().map(|l| l.id).collect(), |l| vec![l.id]);
    let listed = languages.iter().filter(|l| ids.iter().any(|id| l.layouts.contains(id)));
    let listed: Vec<&str> = listed.map(|l| l.tag.as_str()).collect();
    let state = match here {
        Some(_) if listed.is_empty() => "off",
        Some(_) => "on",
        None if there.is_empty() => "missing",
        None => "changed",
    };
    let moves = user::recipe(pc, entries, wanted).and_then(|r| Ok(moved(&user::read(pc, entries, wanted.base)?, &r.moves)));
    json!({
        "id": wanted.id,
        "name": wanted.name,
        "base": wanted.base,
        "letters": wanted.letters,
        "swaps": wanted.swaps.iter().map(|Swap(a, b)| [code(*a), code(*b)]).collect::<Vec<_>>(),
        "accents_at_once": wanted.accents_at_once,
        "language": wanted.language,
        "instead": wanted.instead,
        "state": state,
        "languages": listed,
        "moved": moves.unwrap_or_default(),
    })
}

/// `GET /api/keyboard`.
async fn get_view(State(s): St, peer: Option<Peer>) -> ApiResult {
    gate(&s, peer)?;
    Ok(Json(blocking(move || view(&s)).await?))
}

/// What the keys do.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Shape {
    base: Klid,
    #[serde(default)]
    letters: Option<Klid>,
    #[serde(default, with = "recipe::pairs")]
    swaps: Vec<Swap>,
    #[serde(default)]
    accents_at_once: bool,
}

/// `POST /api/keyboard/preview`: what each key would type. Nothing changes.
async fn preview(State(s): St, peer: Option<Peer>, ApiJson(shape): ApiJson<Shape>) -> ApiResult {
    gate(&s, peer)?;
    let pc = s.keyboard.pc()?;
    let drawn = blocking(move || draw(&*pc, &shape)).await?;
    drawn.map(Json).map_err(|t| ApiError::bad(t.why))
}

fn draw(pc: &dyn Pc, shape: &Shape) -> Result<Value, Trouble> {
    let entries = pc.entries()?;
    let base = user::read(pc, &entries, shape.base)?;
    let letters = shape.letters.map(|id| user::read(pc, &entries, id)).transpose()?;
    let unusable = |e: candela_kbd::CantMove| Trouble::new(Code::Unusable, e.to_string());
    let moves = recipe::moves(&base, letters.as_ref(), &shape.swaps).map_err(unusable)?;
    let mut layout = base.clone();
    layout.swap_all(&moves).map_err(unusable)?;
    if shape.accents_at_once {
        layout.accents_at_once();
    }
    let text = |typed: Typed| match typed {
        Typed::Nothing => Value::Null,
        Typed::Text(text) => json!({ "text": text }),
        Typed::Accent(accent) => json!({ "text": accent, "accent": true }),
    };
    let keys = places::PLACES.iter().filter_map(|place| {
        let legend = layout.legend(place.scan)?;
        Some(json!({
            "code": place.code,
            "changed": base.legend(place.scan).as_ref() != Some(&legend),
            "plain": text(legend.plain),
            "shift": text(legend.shift),
            "altgr": text(legend.altgr),
            "shift_altgr": text(legend.shift_altgr),
        }))
    });
    Ok(json!({ "keys": keys.collect::<Vec<_>>(), "moved": moved(&base, &moves), "accents": base.has_accents() }))
}

/// A layout as the page sends it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    name: String,
    base: Klid,
    #[serde(default)]
    letters: Option<Klid>,
    #[serde(default, with = "recipe::pairs")]
    swaps: Vec<Swap>,
    #[serde(default)]
    accents_at_once: bool,
    #[serde(default)]
    language: Option<String>,
    #[serde(default)]
    instead: bool,
}

/// `POST /api/keyboard/layouts`: a new layout, put on the PC at once. Windows asks for
/// administrator rights first.
async fn create(State(s): St, peer: Option<Peer>, ApiJson(asked): ApiJson<Asked>) -> ApiResult {
    gate(&s, peer)?;
    blocking(move || put_layout(&s, None, asked)).await?.map(Json)
}

/// `PUT /api/keyboard/layouts/{id}`: changes one. As it is already: puts it on the PC and
/// into the user's list if it isn't there.
async fn change(State(s): St, peer: Option<Peer>, Path(id): Path<String>, ApiJson(asked): ApiJson<Asked>) -> ApiResult {
    gate(&s, peer)?;
    blocking(move || put_layout(&s, Some(id), asked)).await?.map(Json)
}

/// `DELETE /api/keyboard/layouts/{id}`.
async fn delete(State(s): St, peer: Option<Peer>, Path(id): Path<String>) -> ApiResult {
    gate(&s, peer)?;
    blocking(move || remove_layout(&s, &id)).await?.map(Json)
}

/// Puts a layout into the settings, then onto the PC. If the user says no to Windows'
/// prompt, what they made isn't lost: it stays listed as not installed.
fn put_layout(s: &AppState, id: Option<String>, asked: Asked) -> Result<Value, ApiError> {
    let pc = s.keyboard.pc()?;
    let _busy = s.keyboard.begin()?;
    let entries = pc.entries().map_err(ApiError::internal)?;
    let there = user::on_pc(&*pc, &entries).map_err(ApiError::internal)?;
    let known = all(&lock(&s.config), &there);
    let before = match &id {
        Some(id) => Some(known.iter().find(|w| w.id == *id).ok_or_else(|| no_layout(id))?),
        None if known.len() >= MAX_LAYOUTS => return Err(ApiError::bad(format!("at most {MAX_LAYOUTS} keyboard layouts"))),
        None => None,
    };
    check_name(&asked.name).map_err(ApiError::bad)?;
    let same_name = |name: &str| name.to_lowercase() == asked.name.to_lowercase();
    let made: Vec<Klid> = pc.made().map_err(ApiError::internal)?.iter().map(|m| m.id).collect();
    if known.iter().any(|w| Some(&w.id) != id.as_ref() && same_name(&w.name))
        || entries.iter().any(|e| !made.contains(&e.id) && same_name(&e.name))
    {
        return Err(ApiError::bad(format!("there is a keyboard layout called {:?} already", asked.name)));
    }
    if let Some(tag) = &asked.language
        && !pc.languages().map_err(ApiError::internal)?.iter().any(|l| l.tag == *tag)
    {
        return Err(ApiError::bad(format!("{tag} isn't one of this account's languages")));
    }
    let mut wanted = Wanted {
        id: before.map_or_else(new_id, |w| Ok(w.id.clone())).map_err(ApiError::internal)?,
        name: asked.name,
        base: asked.base,
        letters: asked.letters.filter(|l| *l != asked.base),
        swaps: tidy(&asked.swaps),
        accents_at_once: asked.accents_at_once,
        language: asked.language,
        instead: asked.instead,
        took_out: before.and_then(|w| w.took_out.clone()),
    };
    let recipe = user::recipe(&*pc, &entries, &wanted).map_err(|t| ApiError::bad(t.why))?;
    if recipe.changes_nothing() {
        return Err(ApiError::bad("nothing is different in this layout"));
    }
    wanted.accents_at_once = recipe.accents_at_once;
    keep(s, &wanted);
    let done = user::put_on(&*pc, &mut wanted);
    keep(s, &wanted);
    Ok(answer(s, &wanted.id, done))
}

fn remove_layout(s: &AppState, id: &str) -> Result<Value, ApiError> {
    let pc = s.keyboard.pc()?;
    let _busy = s.keyboard.begin()?;
    let there = pc.entries().and_then(|entries| user::on_pc(&*pc, &entries)).map_err(ApiError::internal)?;
    let known = all(&lock(&s.config), &there);
    let wanted = known.iter().find(|w| w.id == id).ok_or_else(|| no_layout(id))?;
    let done = user::take_off(&*pc, wanted);
    // Another account's list keeps it on the PC, but this user is done with it.
    if done.as_ref().err().is_none_or(|t| t.code == Code::StillUsed) {
        lock(&s.config).keyboard.layouts.retain(|w| w.id != id);
        s.save_config();
    }
    Ok(answer(s, id, done))
}

fn no_layout(id: &str) -> ApiError {
    ApiError::not_found(format!("no keyboard layout {id}"))
}

/// Puts a layout into the settings, in its place if it is there.
fn keep(s: &AppState, wanted: &Wanted) {
    {
        let list = &mut lock(&s.config).keyboard.layouts;
        match list.iter_mut().find(|w| w.id == wanted.id) {
            Some(there) => *there = wanted.clone(),
            None => list.push(wanted.clone()),
        }
    }
    s.save_config();
}

/// The page's data with how a change ended: the word for it, which the page puts in the
/// user's language, and what went wrong in English.
fn answer(s: &AppState, id: &str, done: Result<(), Trouble>) -> Value {
    if let Err(trouble) = &done {
        tracing::warn!("keyboard layout {id}: {}", trouble.why);
    }
    let (code, why) = done.map_or_else(|t| (t.code, Some(t.why)), |()| (Code::Done, None));
    let mut view = view(s);
    // This change is over once the page has the answer.
    view["busy"] = json!(false);
    view["result"] = json!({ "id": id, "code": code, "error": why });
    view
}

/// `candela.exe --keyboard-layout JOB` (see [`jobs`]), with administrator rights; its exit
/// code is a [`Code`]. `switch-off` is the uninstaller's, run as the account: every
/// layout of Candela's leaves its list of keyboards, before `remove-all` takes them off
/// the PC.
#[cfg(windows)]
pub fn helper(args: &[String]) -> i32 {
    let job = || match args {
        [job] if job == "switch-off" => {
            // Never the account's files with administrator rights (the uninstaller for all
            // users that Windows started with them).
            let read = || Config::load(&Config::default_path()).map(|cfg| cfg.keyboard.layouts).unwrap_or_default();
            let kept = if crate::elevation::is_elevated() { Vec::new() } else { read() };
            user::switch_all_off(&win::Windows, &kept)
        }
        _ => match jobs::parse(args) {
            Some(job) if crate::elevation::is_elevated() => jobs::run(&job, &win::Windows),
            _ => Err(Trouble::new(Code::Usage, "run by Candela itself, with administrator rights")),
        },
    };
    let done = std::panic::catch_unwind(job).unwrap_or_else(|_| Err("it went wrong".to_string().into()));
    let code = done.map_or_else(|t| { eprintln!("error: {}", t.why); t.code }, |()| Code::Done);
    code.exit_code()
}

fn gate(s: &AppState, peer: Option<Peer>) -> Result<(), ApiError> {
    from_this_pc(peer)?;
    // Where there is nothing to install, the view says so (`available`).
    if offered(s) && !enabled(&lock(&s.config)) {
        return Err(ApiError::not_found("the Keyboard layouts module is off (Modules page)"));
    }
    Ok(())
}

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/keyboard", get(get_view))
        .route("/api/keyboard/preview", post(preview))
        .route("/api/keyboard/layouts", post(create))
        .route("/api/keyboard/layouts/{id}", put(change).delete(delete))
}
