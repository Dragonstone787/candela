//! The games Candela can follow, with their icons and library art:
//! `GET /api/games/catalog`, `GET /api/games/icons/{id}` and
//! `GET /api/games/art/{id}/{kind}` (`cover`, `hero`, `logo`).
//!
//! Game icons and logos belong to the games' publishers, so Candela never bundles
//! or downloads them. An icon is taken, while Candela runs, from the user's own
//! copy of the game: on Windows the icon of the game's program (read from the file
//! by the Windows shell, like Explorer shows it: `program_icons.rs`) or of its
//! Steam shortcut, else the small icon Steam keeps of it in its cache
//! (`appcache/librarycache`). Games not found show the website's neutral glyph. The library art (the tall cover of the
//! Games page's grid, the wide picture and logo of a game's page) is only ever the
//! one Steam keeps in the user's own library cache; games without it get a tile
//! the website draws. Only files are read, never a running game (see
//! `candela_games::installed`).

use crate::state::{AppState, lock};
use crate::web::{ApiError, ApiResult, St, blocking};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use candela_games::installed::{self, GameFiles, GameHints};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

/// How long a found icon is kept before it is read again.
const KEEP_FOUND: Duration = Duration::from_secs(3600);
/// How long "not installed" is believed (the user may install the game meanwhile).
const KEEP_MISSING: Duration = Duration::from_secs(120);
/// The icon's size in pixels, when Windows makes it from a program.
#[cfg(windows)]
const ICON_SIZE: u32 = 64;
/// Largest cached icon served.
const MAX_IMAGE: u64 = 1 << 20;
/// Largest library art served (a sharp cover is a few hundred kB).
const MAX_ART: u64 = 8 << 20;

/// One icon: its bytes and their type.
#[derive(Clone)]
struct Icon {
    bytes: Vec<u8>,
    mime: &'static str,
}

/// What was found of a game, and when.
#[derive(Clone)]
struct Found {
    at: Instant,
    installed: bool,
    icon: Option<Icon>,
    /// Steam's library art of it, by kind.
    art: installed::SteamArt,
}

/// Found games by id and hints.
static FOUND: LazyLock<Mutex<HashMap<String, Found>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// A game of the catalogue: a built-in integration, an adapter of the user's, or a
/// template the user can make an adapter from.
struct Entry {
    id: String,
    name: String,
    source: &'static str,
    process: Option<String>,
    steam_app: Option<u32>,
    enabled: bool,
    /// Why the user's adapter file can't be used, when it can't.
    error: Option<String>,
    /// The optional module it comes with (War Thunder's), if any.
    module: Option<&'static str>,
}

/// The optional module of built-in integration `id`.
fn builtin_module(id: &str) -> Option<&'static str> {
    match id {
        candela_games::WAR_THUNDER_ID => Some(crate::modules::WAR_THUNDER),
        _ => None,
    }
}

fn key(e: &Entry) -> String {
    format!("{}|{}|{}", e.id, e.process.as_deref().unwrap_or(""), e.steam_app.unwrap_or(0))
}

/// The built-in integrations and the user's adapters (from the last load), then the
/// templates no adapter has taken the id of.
fn entries(s: &AppState) -> Vec<Entry> {
    let mut out: Vec<Entry> = lock(&s.adapters)
        .iter()
        .map(|a| Entry {
            id: a.id.clone(),
            name: a.name.clone(),
            source: if a.builtin { "builtin" } else { "adapter" },
            process: a.process.clone(),
            steam_app: a.steam_app,
            enabled: a.enabled && a.error.is_none(),
            error: a.error.clone(),
            module: a.builtin.then(|| builtin_module(&a.id)).flatten(),
        })
        .collect();
    // War Thunder before its module is installed: a game one can add.
    let builtins = [(
        candela_games::WAR_THUNDER_ID,
        candela_games::WAR_THUNDER_NAME,
        candela_games::WAR_THUNDER_PROCESS,
        Some(candela_games::WAR_THUNDER_STEAM_APP),
    )];
    for (i, (id, name, process, steam_app)) in builtins.into_iter().enumerate() {
        if !out.iter().any(|e| e.id == id) {
            out.insert(
                i.min(out.len()),
                Entry {
                    id: id.to_string(),
                    name: name.to_string(),
                    source: "module",
                    process: Some(process.to_string()),
                    steam_app,
                    enabled: false,
                    error: None,
                    module: builtin_module(id),
                },
            );
        }
    }
    for t in candela_games::adapter_templates() {
        let Some(id) = t.get("id").and_then(Value::as_str) else { continue };
        if out.iter().any(|e| e.id == id) {
            continue;
        }
        out.push(Entry {
            id: id.to_string(),
            name: t.get("name").and_then(Value::as_str).unwrap_or(id).to_string(),
            source: "template",
            process: t.get("process").and_then(Value::as_str).map(str::to_string),
            steam_app: t.get("steam_app").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()),
            enabled: false,
            error: None,
            module: None,
        });
    }
    out
}

/// A game to look for: what [`Entry`] says of where it is.
#[derive(Clone)]
struct Wanted {
    key: String,
    id: String,
    process: Option<String>,
    steam_app: Option<u32>,
}

impl Wanted {
    fn of(e: &Entry) -> Self {
        Self { key: key(e), id: e.id.clone(), process: e.process.clone(), steam_app: e.steam_app }
    }

    /// Looks for it now, which walks the game's folder, and keeps what is found.
    fn search(&self) -> Found {
        let hints = candela_games::game_hints(&self.id, self.process.as_deref(), self.steam_app);
        let files = installed::find(&hints, &steam_roots());
        let f = Found {
            at: Instant::now(),
            installed: files.exe.is_some() || steam_installed(&hints),
            icon: icon_of(&hints, &files),
            art: files.steam_art.clone(),
        };
        lock(&FOUND).insert(self.key.clone(), f.clone());
        f
    }
}

/// The games to look for again, and whether a thread does.
#[derive(Default)]
struct Again {
    games: Vec<Wanted>,
    going: bool,
}

static AGAIN: LazyLock<Mutex<Again>> = LazyLock::new(Mutex::default);

/// What is known of `e`'s game, at once: when the last look is old, another one starts
/// in the background. Only a game nothing is known of yet is looked for here, once,
/// however many ask.
fn found(e: &Entry) -> Found {
    static FIRST: Mutex<()> = Mutex::new(());
    let known = |k: &str| lock(&FOUND).get(k).cloned();
    let wanted = Wanted::of(e);
    let f = known(&wanted.key).unwrap_or_else(|| {
        let _one = lock(&FIRST);
        known(&wanted.key).unwrap_or_else(|| wanted.search())
    });
    if f.at.elapsed() >= if f.icon.is_some() { KEEP_FOUND } else { KEEP_MISSING } {
        search_again(wanted);
    }
    f
}

/// Looks for a game again in the background, one after the other.
fn search_again(wanted: Wanted) {
    let mut again = lock(&AGAIN);
    if !again.games.iter().any(|g| g.key == wanted.key) {
        again.games.push(wanted);
    }
    if std::mem::replace(&mut again.going, true) {
        return;
    }
    drop(again);
    let started = std::thread::Builder::new().name("game-icons".into()).spawn(|| {
        // A game stays in the list while it is looked for, so it isn't put there again.
        while let Some(g) = next_again() {
            let _ = std::panic::catch_unwind(|| g.search());
            lock(&AGAIN).games.retain(|x| x.key != g.key);
        }
    });
    if let Err(e) = started {
        tracing::warn!("cannot look for the games' icons: {e}");
        *lock(&AGAIN) = Again::default();
    }
}

/// The next game to look for again; without one, nobody does any more.
fn next_again() -> Option<Wanted> {
    let mut again = lock(&AGAIN);
    let next = again.games.first().cloned();
    again.going = next.is_some();
    next
}

/// Whether games are looked for again now: what [`catalog`] says may change.
fn searching() -> bool {
    lock(&AGAIN).going
}

/// A game of the catalogue that names its program, for the program picker
/// (`GET /api/programs`).
pub(crate) struct CatalogGame {
    pub id: String,
    pub name: String,
    pub process: String,
    pub steam_app: Option<u32>,
    /// An icon of it was found (`/api/games/icons/{id}` has one).
    pub has_icon: bool,
}

/// The catalogue's games that name their program, with whether an icon of each
/// was found (kept like the catalogue's; not looked for without `icons`).
pub(crate) fn catalog_games(s: &AppState, icons: bool) -> Vec<CatalogGame> {
    entries(s)
        .into_iter()
        .filter(|e| e.process.as_deref().is_some_and(|p| !p.trim().is_empty()))
        .map(|e| {
            let has_icon = icons && found(&e).icon.is_some();
            CatalogGame { process: e.process.clone().unwrap_or_default(), id: e.id, name: e.name, steam_app: e.steam_app, has_icon }
        })
        .collect()
}

/// Whether Steam has the app installed (its manifest is in a library), even where
/// its program can't be found (another name, deeper down).
fn steam_installed(h: &GameHints) -> bool {
    let Some(app) = h.steam_app else { return false };
    steam_roots()
        .iter()
        .flat_map(|r| installed::steam_libraries(r))
        .any(|lib| lib.join("steamapps").join(format!("appmanifest_{app}.acf")).is_file())
}

/// Steam's installs: on Windows the one the registry names first.
pub(crate) fn steam_roots() -> Vec<PathBuf> {
    #[allow(unused_mut)]
    let mut roots = installed::steam_roots();
    #[cfg(windows)]
    {
        use windows::Win32::System::Registry::HKEY_CURRENT_USER;
        if let Some(p) = crate::system::win::reg_string(HKEY_CURRENT_USER, r"Software\Valve\Steam", Some("SteamPath"))
            .map(|p| PathBuf::from(p.replace('/', "\\")))
            .filter(|p| p.is_dir())
            && !roots.iter().any(|r| r.as_os_str().eq_ignore_ascii_case(p.as_os_str()))
        {
            roots.insert(0, p);
        }
    }
    roots
}

/// The icon: the program's (Windows), Steam's shortcut icon (Windows), else the
/// one in Steam's cache.
fn icon_of(hints: &GameHints, files: &GameFiles) -> Option<Icon> {
    #[cfg(windows)]
    {
        let shortcut = hints.steam_app.and_then(steam_shortcut_icon);
        for path in files.exe.iter().chain(shortcut.iter()) {
            match crate::program_icons::icon_png(path, ICON_SIZE) {
                Ok(bytes) => return Some(Icon { bytes, mime: "image/png" }),
                Err(e) => tracing::debug!("no icon from {}: {e}", path.display()),
            }
        }
    }
    #[cfg(not(windows))]
    let _ = hints;
    let path = files.steam_icon.as_ref()?;
    if std::fs::metadata(path).ok()?.len() > MAX_IMAGE {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    let mime = image_type(&bytes)?;
    Some(Icon { bytes, mime })
}

/// The icon file Steam's "Installed apps" entry of app `app` names (Steam writes
/// one into `Steam\steam\games` for each game it installs).
#[cfg(windows)]
fn steam_shortcut_icon(app: u32) -> Option<PathBuf> {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    let key = format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Steam App {app}");
    let key32 = format!(r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\Steam App {app}");
    [(HKEY_LOCAL_MACHINE, &key), (HKEY_LOCAL_MACHINE, &key32), (HKEY_CURRENT_USER, &key)]
        .into_iter()
        .find_map(|(root, k)| crate::system::win::reg_string(root, k, Some("DisplayIcon")))
        .map(|v| icon_file(&v))
        .filter(|p| p.is_file())
}

/// The file of a `DisplayIcon` value: `"C:\x\game.ico",0` → `C:\x\game.ico`.
#[cfg_attr(not(windows), allow(dead_code))]
fn icon_file(value: &str) -> PathBuf {
    let v = value.trim();
    let v = match v.rsplit_once(',') {
        Some((file, index)) if index.trim().trim_start_matches('-').bytes().all(|b| b.is_ascii_digit()) => file,
        _ => v,
    };
    PathBuf::from(v.trim().trim_matches('"'))
}

/// The type of an image by its first bytes: PNG and JPEG (what Steam's cache holds).
pub(crate) fn image_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else {
        None
    }
}

/// `GET /api/games/catalog`: every game Candela can follow (built in, the user's
/// adapters, the templates), whether it is installed on this PC and where its icon
/// is. `looking` while some of that is looked for again.
pub async fn catalog(State(s): St) -> ApiResult {
    let list = blocking(move || {
        // War Thunder without a way to know the player's name can't tell their
        // kills.
        let wt_needs_setup = {
            let wt = &lock(&s.config).games.war_thunder;
            wt.enabled && wt.player_name.as_deref().is_none_or(|n| n.trim().is_empty()) && !wt.find_name_in_logs
        };
        entries(&s)
            .into_iter()
            .map(|e| {
                let f = found(&e);
                json!({
                    "id": e.id,
                    "name": e.name,
                    "source": e.source,
                    "enabled": e.enabled,
                    "error": e.error,
                    "process": e.process,
                    "steam_app": e.steam_app,
                    "installed": f.installed,
                    "icon": f.icon.is_some().then(|| format!("/api/games/icons/{}", e.id)),
                    // Steam's library art from this PC's cache, when it has it.
                    "cover": f.art.cover.is_some().then(|| format!("/api/games/art/{}/cover", e.id)),
                    "hero": f.art.hero.is_some().then(|| format!("/api/games/art/{}/hero", e.id)),
                    "logo": f.art.logo.is_some().then(|| format!("/api/games/art/{}/logo", e.id)),
                    // The optional module the game comes with, and whether it is installed.
                    "module": e.module,
                    "module_installed": e.module.map(|_| e.source != "module"),
                    // On, but something is left to set up (War Thunder: the player's
                    // name).
                    "needs_setup": e.source == "builtin"
                        && e.id == candela_games::WAR_THUNDER_ID
                        && e.enabled
                        && wt_needs_setup,
                })
            })
            .collect::<Vec<Value>>()
    })
    .await?;
    Ok(Json(json!({ "games": list, "looking": searching() })))
}

/// `GET /api/games/icons/{id}`: the icon of game `id` (see the module), 404 when it
/// has none.
pub async fn icon(State(s): St, Path(id): Path<String>) -> Result<Response, ApiError> {
    if !crate::adapters::valid_id(&id) {
        return Err(ApiError::not_found("no such game"));
    }
    let found = blocking(move || entries(&s).into_iter().find(|e| e.id == id).map(|e| found(&e))).await?;
    let icon = found
        .ok_or_else(|| ApiError::not_found("no such game"))?
        .icon
        .ok_or_else(|| ApiError::not_found("no icon of this game was found on this PC"))?;
    Ok((
        [
            (header::CONTENT_TYPE, icon.mime),
            (header::CACHE_CONTROL, "private, max-age=3600"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        icon.bytes,
    )
        .into_response())
}

/// `GET /api/games/art/{id}/{kind}`: Steam's library art of game `id` from this
/// PC's cache (`cover`, `hero` or `logo`; see the module), 404 when there is none.
pub async fn art(State(s): St, Path((id, kind)): Path<(String, String)>) -> Result<Response, ApiError> {
    if !crate::adapters::valid_id(&id) || !installed::ART_KINDS.contains(&kind.as_str()) {
        return Err(ApiError::not_found("no such game art"));
    }
    let image = blocking(move || {
        let f = entries(&s).into_iter().find(|e| e.id == id).map(|e| found(&e))?;
        let path = f.art.get(&kind)?;
        if std::fs::metadata(path).ok()?.len() > MAX_ART {
            return None;
        }
        let bytes = std::fs::read(path).ok()?;
        let mime = image_type(&bytes)?;
        Some(Icon { bytes, mime })
    })
    .await?
    .ok_or_else(|| ApiError::not_found("no such art of this game on this PC"))?;
    Ok((
        [
            (header::CONTENT_TYPE, image.mime),
            (header::CACHE_CONTROL, "private, max-age=3600"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        image.bytes,
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_icon_values_name_their_file() {
        assert_eq!(icon_file(r#""C:\Steam\steam\games\abc.ico",0"#), PathBuf::from(r"C:\Steam\steam\games\abc.ico"));
        assert_eq!(icon_file(r"C:\Games\WT\launcher.exe,-101"), PathBuf::from(r"C:\Games\WT\launcher.exe"));
        assert_eq!(icon_file(r"C:\Games\a,b\game.ico"), PathBuf::from(r"C:\Games\a,b\game.ico"));
    }

    #[test]
    fn an_old_answer_is_given_at_once_and_looked_for_again_behind_it() {
        let e = Entry {
            id: "test_old_answer".into(),
            name: "Old".into(),
            source: "adapter",
            process: Some("no-such-program-anywhere.exe".into()),
            steam_app: None,
            enabled: true,
            error: None,
            module: None,
        };
        let Some(long_ago) = Instant::now().checked_sub(KEEP_FOUND) else { return };
        let old = Found { at: long_ago, installed: true, icon: None, art: installed::SteamArt::default() };
        lock(&FOUND).insert(key(&e), old);
        assert!(found(&e).installed, "as it was known");
        let until = Instant::now() + Duration::from_secs(30);
        while found(&e).installed || searching() {
            assert!(Instant::now() < until, "never looked for again");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(lock(&AGAIN).games.is_empty());
    }

    #[test]
    fn only_images_are_served() {
        assert_eq!(image_type(b"\x89PNG\r\n\x1a\nrest"), Some("image/png"));
        assert_eq!(image_type(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("image/jpeg"));
        assert_eq!(image_type(b"<svg onload=alert(1)>"), None);
    }
}
