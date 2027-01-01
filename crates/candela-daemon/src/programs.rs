//! The program picker: `GET /api/programs` lists the programs a user may want to
//! name (an OSD group or layer shown only for certain programs, an automatic
//! profile): the one in front, those running, and the games known to Candela or
//! installed by Steam and the Epic Games Launcher. `GET
//! /api/programs/icons/steam/{app}` is the icon Steam keeps of an installed game.
//!
//! `GET /api/programs/start-menu` lists the Start menu's shortcuts, to choose a
//! program to start from (`companions.rs`).
//!
//! All are for this PC only: what runs and what is installed on it is private.
//! Only files on disk and the process list are read, never a running game (see
//! `candela_games::library`).
//!
//! The installed games are looked for on a thread of their own, one look at a time,
//! when the last look is older than ten minutes; the list is answered at once as the
//! last look found it, with `looking` while another is under way. What was found in
//! the games' folders is kept in `installed-games.json` next to the log, so the first
//! look after a start is quick too (see `candela_games::library::Folders`).
//!
//! An installed game runs when one of its own programs does: the path of the
//! running program is in the game's folder, so another program with the same name
//! elsewhere doesn't count. Candela's own games go by their program's name. The
//! rules of `companions.rs` that name a game ask the same ([`library_runs`]).

mod running;

pub(crate) use running::{Library, RunningGame, icons, installed_game_of, named_by_program};

use crate::state::{AppState, lock};
use crate::web::{ApiError, ApiResult, Peer, St, blocking, from_this_pc};
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use candela_games::library::{self, Folders, InstalledGame, Look, Place};
use candela_games::{Named, installed};
use serde::Serialize;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, LazyLock, Mutex, Once};
use std::time::{Duration, Instant};

/// How long a look at the installed games is kept.
const KEEP_SCAN: Duration = Duration::from_secs(600);
/// How long the list waits for the first look at the installed games, which has
/// nothing to show before it.
const FIRST_LOOK: Duration = Duration::from_secs(1);
/// Largest file of what was found in the games' folders (some hundred bytes each).
const MAX_FOLDERS: u64 = 4 << 20;
/// Largest Steam icon served.
const MAX_ICON: u64 = 1 << 20;

/// An installed game and whether Steam keeps an icon of it.
#[derive(Clone)]
struct Scanned {
    game: InstalledGame,
    steam_icon: bool,
    /// How to tell that it runs.
    home: Arc<Home>,
}

/// An installed game's folder and the programs that mean it runs.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Home {
    place: Place,
    /// Compared names (see [`bare`]), the most likely first.
    plays: Vec<String>,
}

impl Home {
    fn of(game: &InstalledGame) -> Arc<Self> {
        Arc::new(Self { place: Place::of(&game.folder), plays: game.plays().iter().map(|p| bare(p)).collect() })
    }

    /// Whether running program `p` is this game: one of its programs, run from its
    /// folder. Where the system doesn't say the path, only its most likely program.
    fn is(&self, p: &Named) -> bool {
        match &p.path {
            Some(path) => self.plays.contains(&p.name) && self.place.holds(path),
            None => self.plays.first() == Some(&p.name),
        }
    }
}

/// How to tell that a game of the list runs, from the running programs.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Runs {
    /// The program that means it runs, by its name alone (see [`bare`]).
    by_name: Option<String>,
    /// Without that: the folders it is installed in.
    homes: Vec<Arc<Home>>,
}

impl Runs {
    /// Whether running program `p` is this game.
    pub(crate) fn is(&self, p: &Named) -> bool {
        match &self.by_name {
            Some(name) => p.name == *name,
            None => self.homes.iter().any(|h| h.is(p)),
        }
    }

    /// The names of the programs to ask for (see `ProcessWatcher::named`).
    pub(crate) fn names(&self) -> impl Iterator<Item = &String> {
        self.by_name.iter().chain(self.homes.iter().flat_map(|h| &h.plays))
    }
}

/// A look at the installed games, and when it was taken.
type Scan = (Instant, Vec<Scanned>);

/// The last look at the installed games.
static SCAN: LazyLock<Mutex<Option<Scan>>> = LazyLock::new(|| Mutex::new(None));

/// What the looks found in the games' folders (none before the first, which reads the
/// file). Held during a look, so there is never more than one.
static FOLDERS: Mutex<Option<Folders>> = Mutex::new(None);

/// Whether a look goes on in the background, and what tells its end.
static LOOKING: Mutex<bool> = Mutex::new(false);
static LOOKED: Condvar = Condvar::new();

/// The programs (see [`bare`]) that the last look found to be no games.
static NO_GAMES: LazyLock<Mutex<Arc<BTreeSet<String>>>> = LazyLock::new(Mutex::default);

/// The programs known to be no games (Wallpaper Engine's), as the last look at the
/// installed games found them. This reads no files: without a look yet, one is
/// started in the background and nothing is known until it is done.
pub(crate) fn no_games() -> Arc<BTreeSet<String>> {
    static FIRST: Once = Once::new();
    FIRST.call_once(look_in_background);
    Arc::clone(&lock(&NO_GAMES))
}

/// Programs that are never a game, though they fill the screen or have an automatic
/// profile (compared names, see [`bare`]). What isn't here may be a game.
/// Programs that stream games from another PC (Moonlight, Parsec) are left out.
const NEVER_A_GAME: &[&str] = &[
    // Browsers.
    "arc", "brave", "chrome", "chromium", "firefox", "floorp", "iexplore", "librewolf", "msedge", "opera", "thorium", "vivaldi",
    "waterfox", "zen",
    // Video and pictures.
    "kmplayer", "kmplayer64", "microsoft.media.player", "microsoft.photos", "mpc-be", "mpc-be64", "mpc-hc", "mpc-hc64", "mpv",
    "mpvnet", "photos", "potplayer", "potplayer64", "potplayermini", "potplayermini64", "smplayer", "video.ui", "vlc", "wmplayer",
    // Streaming and TV; `wwahost` runs the Store's web apps, Steam's is its own window.
    "jellyfinmediaplayer", "kodi", "netflix", "obs64", "plex", "plex htpc", "spotify", "steam", "steamwebhelper", "stremio", "wwahost",
    // Chat and calls.
    "discord", "discordcanary", "discordptb", "ms-teams", "signal", "skype", "slack", "teams", "telegram", "whatsapp", "zoom",
    // Other PCs' desktops.
    "anydesk", "msrdc", "mstsc", "rustdesk", "teamviewer", "vmconnect", "vncviewer",
    // Office and presentations.
    "acrobat", "acrord32", "excel", "onenote", "powerpnt", "soffice", "soffice.bin", "sumatrapdf", "winword",
    // Wallpapers.
    "lively", "livelywpf", "wallpaper32", "wallpaper64",
    // Windows' own: the desktop's task view, the lock screen, cutting out a picture.
    "explorer", "lockapp", "logonui", "screenclippinghost", "snippingtool",
];

/// Whether `process`, whose window fills the screen, may be a game: any program but
/// those known to be none, which count only from a game's install folder.
pub(crate) fn may_be_game(processes: &candela_games::ProcessWatcher, process: &str) -> bool {
    may_be(&no_games(), process, || {
        let running = processes.named(&BTreeSet::from([bare(process)]));
        lock(&SCAN).as_ref().is_some_and(|(_, installed)| in_a_game(installed, &running))
    })
}

/// Whether `process` runs as an installed game: one of a game's own programs, from its
/// folder. Reads no files (see [`no_games`]).
pub(crate) fn plays_installed(processes: &candela_games::ProcessWatcher, process: &str) -> bool {
    // Starts the first look at the installed games, if none was taken yet.
    no_games();
    let running = processes.named(&BTreeSet::from([bare(process)]));
    lock(&SCAN).as_ref().is_some_and(|(_, installed)| is_a_game(installed, &running))
}

/// Whether one of the `running` programs is an installed game's own.
fn is_a_game(installed: &[Scanned], running: &[Named]) -> bool {
    running.iter().any(|r| installed.iter().any(|s| s.game.is_game && s.home.is(r)))
}

fn may_be(no_games: &BTreeSet<String>, process: &str, in_a_game: impl Fn() -> bool) -> bool {
    let name = bare(process);
    // The Store's games are in a window of this Windows program.
    let system = name != "applicationframehost" && SYSTEM.contains(&name.as_str());
    // Screen savers keep their ending.
    let none = system || name.ends_with(".scr") || name.starts_with("candela") || is_no_game(no_games, &name);
    !none || in_a_game()
}

/// Whether one of the `running` programs is in an installed game's folder.
fn in_a_game(installed: &[Scanned], running: &[Named]) -> bool {
    running.iter().filter_map(|r| r.path.as_deref()).any(|path| installed.iter().any(|s| s.game.is_game && s.home.place.holds(path)))
}

/// The programs of what is installed and no game, without those a game has too.
fn no_games_of(installed: &[Scanned]) -> BTreeSet<String> {
    let of = |is_game: bool| -> BTreeSet<String> {
        installed.iter().filter(|s| s.game.is_game == is_game).flat_map(|s| &s.game.programs).map(|p| bare(p)).collect()
    };
    &of(false) - &of(true)
}

/// Whether `process` is known to be no game: one of `no_games` (see [`no_games`])
/// or of [`NEVER_A_GAME`].
pub(crate) fn is_no_game(no_games: &BTreeSet<String>, process: &str) -> bool {
    let name = bare(process);
    NEVER_A_GAME.contains(&name.as_str()) || no_games.contains(&name)
}

/// The installed games as the last look found them, at once (none before it; the first
/// look starts in the background).
pub(crate) fn installed_games() -> Vec<InstalledGame> {
    no_games();
    installed_of(&SCAN).into_iter().map(|s| s.game).collect()
}

/// The installed games as the last look found them; none before it.
fn installed_of(scan: &Mutex<Option<Scan>>) -> Vec<Scanned> {
    lock(scan).as_ref().map(|(_, games)| games.clone()).unwrap_or_default()
}

/// Where what was found in the games' folders is kept; nowhere in tests.
fn folders_file() -> Option<PathBuf> {
    (!cfg!(test)).then(|| crate::desktop::log_path().with_file_name("installed-games.json"))
}

/// What the last look of an earlier run found in the games' folders; nothing without
/// a file of it, or one that can't be read.
fn kept_folders() -> Folders {
    folders_file()
        .and_then(|f| candela_games::files::read_text(&f, MAX_FOLDERS).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Looks for the games Steam and the Epic Games Launcher installed, unless the last
/// look is newer than [`KEEP_SCAN`]. `all`: always, and in every game's folder again.
/// Waits for a look under way. For a thread that may take its time: from a hard disk
/// the first look takes many seconds.
fn look(all: bool) {
    let mut folders = lock(&FOLDERS);
    if !all && lock(&SCAN).as_ref().is_some_and(|(at, _)| at.elapsed() < KEEP_SCAN) {
        return;
    }
    let start = Instant::now();
    let before = folders.take().unwrap_or_else(kept_folders);
    let mut look = Look::after(if all { Folders::default() } else { before.clone() });
    let roots = crate::game_icons::steam_roots();
    let mut games: Vec<Scanned> = library::steam_games(&roots, &mut look)
        .into_iter()
        .map(|game| {
            let steam_icon = game.steam_app.is_some_and(|app| roots.iter().any(|r| installed::steam_icon(r, app).is_some()));
            Scanned { home: Home::of(&game), game, steam_icon }
        })
        .collect();
    if let Some(dir) = library::epic_manifest_dir() {
        let epic = library::epic_games(&dir, &mut look);
        games.extend(epic.into_iter().map(|game| Scanned { home: Home::of(&game), game, steam_icon: false }));
    }
    let (count, walked, ms) = (games.len(), look.walked(), start.elapsed().as_millis());
    tracing::debug!("{count} installed games found in {ms} ms, {walked} folders walked");
    *lock(&NO_GAMES) = Arc::new(no_games_of(&games));
    *lock(&SCAN) = Some((Instant::now(), games));
    let now = look.found();
    if now != before {
        keep_folders(&now);
    }
    *folders = Some(now);
}

/// Saves what was found in the games' folders. Without it the next start's first look
/// takes longer, no more.
fn keep_folders(folders: &Folders) {
    let Some(file) = folders_file() else { return };
    let saved = serde_json::to_vec(folders).map_err(std::io::Error::from).and_then(|text| candela_games::files::write(&file, &text));
    if let Err(e) = saved {
        tracing::debug!("the installed games' folders aren't kept: {e}");
    }
}

/// Starts [`look`] on a thread of its own, unless one goes on there.
fn look_in_background() {
    /// Says that the look is over, however it ended.
    struct Over;
    impl Drop for Over {
        fn drop(&mut self) {
            *lock(&LOOKING) = false;
            LOOKED.notify_all();
        }
    }
    if std::mem::replace(&mut *lock(&LOOKING), true) {
        return;
    }
    let over = Over;
    let started = std::thread::Builder::new().name("installed-games".into()).spawn(move || {
        let _over = over;
        look(false);
    });
    if let Err(e) = started {
        tracing::warn!("cannot look at the installed games: {e}");
    }
}

/// The installed games at once, as the last look found them, and whether another look
/// is under way (one starts when the last is old). Before the first look is done this
/// waits a moment for it.
fn installed_now() -> (Vec<Scanned>, bool) {
    look_again();
    if lock(&SCAN).is_none() {
        let looking = lock(&LOOKING);
        drop(LOOKED.wait_timeout_while(looking, FIRST_LOOK, |looking| *looking));
    }
    let looking = *lock(&LOOKING);
    (installed_of(&SCAN), looking)
}

/// A program one source knows, before the sources are put together.
#[derive(Clone, Debug, Default)]
pub(crate) struct Known {
    pub process: String,
    /// What the source calls it (none for an automatic profile's rule).
    pub name: Option<String>,
    /// `candela`, `profiles`, `steam` or `epic`.
    pub source: &'static str,
    pub steam_app: Option<u32>,
    pub icon: Option<String>,
    /// Other programs of the same game.
    pub others: Vec<String>,
    /// A store's program that is no game.
    pub no_game: bool,
    /// How to tell that a store's game runs.
    pub home: Option<Arc<Home>>,
    /// The program of the game Candela can follow that this is: it runs when that
    /// one does.
    pub follows: Option<String>,
}

/// One program of the answer.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct Program {
    pub process: String,
    pub name: String,
    pub sources: Vec<&'static str>,
    pub steam_app: Option<u32>,
    pub icon: Option<String>,
    /// `"game"`, or `"app"` for a store's program that is no game; none for a
    /// program only an automatic profile names.
    pub kind: Option<&'static str>,
    pub running: bool,
    /// It runs, and the window in front is its.
    pub front: bool,
    pub others: Vec<String>,
    /// Where `name` comes from: 0 Candela, 1 a store, 2 the program alone.
    #[serde(skip)]
    name_from: u8,
    /// Its name at the store whose folders are in `runs`.
    #[serde(skip)]
    store_name: String,
    #[serde(skip)]
    runs: Runs,
}

/// The names whose running programs tell which of `known` run.
fn asked(known: &[Known]) -> BTreeSet<String> {
    let homes = known.iter().filter_map(|k| k.home.as_deref()).flat_map(|h| h.plays.iter().cloned());
    let mut out: BTreeSet<String> = known.iter().flat_map(|k| [Some(&k.process), k.follows.as_ref()]).flatten().map(|p| bare(p)).chain(homes).collect();
    out.remove("");
    out
}

/// A program name as compared: lowercase, without `.exe` (see
/// `crate::osd::same_program`).
pub(crate) fn bare(name: &str) -> String {
    let s = name.trim().to_lowercase();
    s.strip_suffix(".exe").map(str::to_string).unwrap_or(s)
}

/// How sure a source is of a name: Candela's own first, then the stores'.
fn name_rank(source: &str) -> u8 {
    match source {
        "candela" => 0,
        "steam" | "epic" => 1,
        _ => 2,
    }
}

/// The programs of all sources, one per program (the same in any case, `.exe`
/// optional): sources, names, icons and other programs put together, Candela's
/// name before a store's. `running` are the running programs with the names
/// [`asked`] for, `front` the one in front. Running ones first, then by name.
pub(crate) fn merge(known: Vec<Known>, running: &[Named], front: Option<&str>) -> Vec<Program> {
    let front = front.map(bare).filter(|f| !f.is_empty());
    let mut out: Vec<Program> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    for k in known {
        let key = bare(&k.process);
        if key.is_empty() {
            continue;
        }
        let rank = if k.name.is_some() { name_rank(k.source) } else { 2 };
        let i = *at.entry(key.clone()).or_insert_with(|| {
            out.push(Program {
                process: k.process.trim().to_string(),
                name: String::new(),
                sources: Vec::new(),
                steam_app: None,
                icon: None,
                kind: None,
                running: false,
                front: false,
                others: Vec::new(),
                name_from: 3,
                store_name: String::new(),
                runs: Runs::default(),
            });
            out.len() - 1
        });
        let p = &mut out[i];
        // A game to any source is a game.
        match k.source {
            "profiles" => {}
            _ if k.no_game && k.follows.is_none() => {
                p.kind.get_or_insert("app");
            }
            _ => p.kind = Some("game"),
        }
        if k.source == "candela" {
            p.runs.by_name = Some(key.clone());
        } else if let Some(f) = &k.follows {
            p.runs.by_name.get_or_insert_with(|| bare(f));
        }
        // Two different games with the same program name share an entry: the one
        // that gives it its name says whether it runs.
        if let Some(home) = &k.home {
            let name = k.name.as_deref().unwrap_or_default().to_lowercase();
            if p.runs.homes.is_empty() || p.store_name == name {
                p.store_name = name;
                p.runs.homes.push(Arc::clone(home));
            }
        }
        if !p.sources.contains(&k.source) {
            p.sources.push(k.source);
        }
        if rank < p.name_from
            && let Some(name) = k.name.filter(|n| !n.trim().is_empty())
        {
            p.name = name;
            p.name_from = rank;
        }
        p.steam_app = p.steam_app.or(k.steam_app);
        if p.icon.is_none() {
            p.icon = k.icon;
        }
        for o in k.others {
            let b = bare(&o);
            if b != key && !p.others.iter().any(|x| bare(x) == b) {
                p.others.push(o);
            }
        }
    }
    for p in &mut out {
        if p.name.is_empty() {
            p.name = p.process.clone();
            p.name_from = 2;
        }
        // Without a folder there is only the name.
        if p.runs.homes.is_empty() && p.runs.by_name.is_none() {
            p.runs.by_name = Some(bare(&p.process));
        }
        let mine: Vec<&Named> = running.iter().filter(|r| p.runs.is(r)).collect();
        let (runs, in_front) = (!mine.is_empty(), mine.iter().any(|r| Some(&r.name) == front.as_ref()));
        p.running = runs;
        p.front = in_front;
    }
    out.sort_by(|a, b| b.running.cmp(&a.running).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    out
}

/// What every source knows: Candela's games, the automatic profiles' programs,
/// then the installed games. `icons`: with Candela's game icons, which may read files.
fn known(s: &AppState, installed: Vec<Scanned>, icons: bool) -> Vec<Known> {
    let mut out: Vec<Known> = crate::game_icons::catalog_games(s, icons)
        .into_iter()
        .map(|g| Known {
            icon: g.has_icon.then(|| format!("/api/games/icons/{}", g.id)),
            process: g.process,
            name: Some(g.name),
            source: "candela",
            steam_app: g.steam_app,
            ..Known::default()
        })
        .collect();
    let follow: Vec<(String, Option<u32>)> = out.iter().map(|k| (k.process.clone(), k.steam_app)).collect();
    let rules: Vec<String> = lock(&s.config).games.auto_profiles.iter().map(|r| r.process.clone()).collect();
    out.extend(rules.into_iter().map(|process| Known { process, source: "profiles", ..Known::default() }));
    for Scanned { game, steam_icon, home } in installed {
        let follows = followed(&follow, &game);
        let mut programs = game.programs.into_iter();
        let Some(process) = programs.next() else { continue };
        out.push(Known {
            process,
            name: Some(game.name),
            source: game.store.as_str(),
            steam_app: game.steam_app,
            icon: game.steam_app.filter(|_| steam_icon).map(|app| format!("/api/programs/icons/steam/{app}")),
            others: programs.collect(),
            no_game: !game.is_game,
            home: Some(home),
            follows,
        });
    }
    out
}

/// The program of the game Candela can follow (`games`: programs and Steam apps)
/// that installed `game` is: the same Steam app, or its program among the game's.
fn followed(games: &[(String, Option<u32>)], game: &InstalledGame) -> Option<String> {
    let has = |process: &str| game.programs.iter().any(|p| bare(p) == bare(process));
    games
        .iter()
        .find(|(process, app)| (app.is_some() && *app == game.steam_app) || has(process))
        .map(|(process, _)| process.clone())
}

/// When the last look at the installed games was taken, none before the first (which
/// this starts in the background).
pub(crate) fn looked_at() -> Option<Instant> {
    no_games();
    lock(&SCAN).as_ref().map(|(at, _)| *at)
}

/// Looks for the installed games again, in the background, when the last look is old
/// (or the first went wrong).
pub(crate) fn look_again() {
    if looked_at().is_none_or(|at| at.elapsed() >= KEEP_SCAN) {
        look_in_background();
    }
}

/// How to tell that each of the games `ids` (`process` of `GET /api/programs`) runs,
/// as that list does; those that are no game of it are left out. By the last look at
/// the installed games: this reads no files.
pub(crate) fn library_runs(s: &AppState, ids: &BTreeSet<String>) -> BTreeMap<String, Runs> {
    runs_of(&merge(known(s, installed_of(&SCAN), false), &[], None), ids)
}

/// How to tell that each game of the list whose first program (its `process`) is one of
/// `programs` (see [`bare`]) runs, by those names; programs that are no such game are
/// left out. By the last look at the installed games: this reads no files. The
/// automatic profiles' rules ask it (`triggers.rs`).
pub(crate) fn library_games(s: &AppState, programs: &BTreeSet<String>) -> BTreeMap<String, Runs> {
    games_named(&merge(known(s, installed_of(&SCAN), false), &[], None), programs)
}

/// See [`library_games`].
fn games_named(list: &[Program], programs: &BTreeSet<String>) -> BTreeMap<String, Runs> {
    list.iter()
        .filter(|p| p.kind == Some("game"))
        .filter_map(|p| {
            let key = bare(&p.process);
            programs.contains(&key).then(|| (key, p.runs.clone()))
        })
        .collect()
}

/// See [`library_runs`]. A game goes by its `process`; when a game's most likely
/// program is another one since (after an update), by the one game that still has the
/// program among its `others`.
fn runs_of(list: &[Program], ids: &BTreeSet<String>) -> BTreeMap<String, Runs> {
    // A program that only an automatic profile names is no game.
    let games = || list.iter().filter(|p| p.kind.is_some());
    let find = |id: &str| {
        let id = bare(id);
        games().find(|p| bare(&p.process) == id).or_else(|| {
            let mut having = games().filter(|p| p.others.iter().any(|o| bare(o) == id));
            having.next().filter(|_| having.next().is_none())
        })
    };
    ids.iter().filter_map(|id| Some((id.clone(), find(id)?.runs.clone()))).collect()
}

/// Windows' own programs and services, which no one picks for a game: the
/// session's and the shell's helpers, services, the security center's, and the
/// graphics drivers' and updaters' background services (lowercase, without
/// `.exe`). The desktop (`explorer`) stays: the OSD may be wanted over it.
const SYSTEM: &[&str] = &[
    "aggregatorhost", "applicationframehost", "audiodg", "backgroundtaskhost", "conhost",
    "crossdeviceresume", "csrss", "ctfmon", "dashost", "defendersessionhelper", "dllhost", "dwm",
    "fontdrvhost", "gamebarftserver", "gameinputsvc", "idle", "lockapp", "lsaiso", "lsass",
    "memory compression", "microsoftedgeupdate", "microsoftstartfeedprovider", "mpdefendercoreservice",
    "msedgewebview2", "msmpeng", "nissrv", "nvcontainer", "nvdisplay.container", "phoneexperiencehost",
    "registry", "runtimebroker", "searchapp", "searchfilterhost", "searchhost", "searchindexer",
    "searchprotocolhost", "secure system", "securityhealthhost", "securityhealthservice",
    "securityhealthsystray", "services", "sgrmbroker", "shellexperiencehost", "shellhost", "sihost",
    "smartscreen", "smss", "spoolsv", "sppsvc", "sshd", "startmenuexperiencehost", "svchost", "system",
    "tabtip", "taskhostw", "textinputhost", "unsecapp", "userinit", "useroobebroker", "widgetboard",
    "widgets", "widgetservice", "wininit", "winlogon", "wlanext", "wmiprvse", "wudfhost",
];

/// The running programs as the picker lists them (`running`: lowercase names
/// without `.exe`): without Windows' own programs and Candela's, and on Windows
/// with `.exe`, as the games and the programs in front are named.
pub fn to_pick(running: &[String], windows: bool) -> Vec<String> {
    running
        .iter()
        .filter(|n| !n.is_empty() && !n.starts_with("candela"))
        .filter(|n| !windows || !SYSTEM.iter().any(|s| s.eq_ignore_ascii_case(n)))
        .map(|n| if windows { format!("{n}.exe") } else { n.clone() })
        .collect()
}

/// `GET /api/programs`: the program in front, the running ones and the known games
/// (see the module), at once, with `looking` while the installed games are looked for.
/// `?refresh=1` looks for them again, in all their folders, and answers when that is
/// done.
pub async fn list(State(s): St, peer: Option<Peer>, Query(q): Query<HashMap<String, String>>) -> ApiResult {
    from_this_pc(peer)?;
    let refresh = q.get("refresh").is_some_and(|v| v == "1" || v == "true");
    let st = Arc::clone(&s);
    let (front, running, games, looking) = blocking(move || {
        let front = candela_osd::foreground::foreground_with(true).filter(|f| !f.process.is_empty());
        let processes = &st.game_ctx.processes;
        let running = processes.running();
        if refresh {
            look(true);
        }
        let (installed, looking) = installed_now();
        let known = known(&st, installed, true);
        let named = processes.named(&asked(&known));
        let games = merge(known, &named, front.as_ref().map(|f| f.process.as_str()));
        let front = front.map(|f| json!({ "process": f.process, "fullscreen": f.fullscreen }));
        (front, to_pick(&running, cfg!(windows)), games, looking)
    })
    .await?;
    Ok(Json(json!({ "front": front, "running": running, "games": games, "looking": looking })))
}

/// `GET /api/programs/icons/steam/{app}`: the icon Steam keeps of app `app` on
/// this PC (`image/jpeg` or `image/png`), 404 without one.
pub async fn steam_icon(peer: Option<Peer>, Path(app): Path<String>) -> Result<Response, ApiError> {
    from_this_pc(peer)?;
    let app: u32 = app.parse().map_err(|_| ApiError::not_found("no such Steam app"))?;
    let icon = blocking(move || {
        let path = crate::game_icons::steam_roots().iter().find_map(|r| installed::steam_icon(r, app))?;
        if std::fs::metadata(&path).ok()?.len() > MAX_ICON {
            return None;
        }
        let bytes = std::fs::read(&path).ok()?;
        let mime = crate::game_icons::image_type(&bytes)?;
        Some((bytes, mime))
    })
    .await?
    .ok_or_else(|| ApiError::not_found("Steam keeps no icon of this app on this PC"))?;
    Ok((
        [
            (header::CONTENT_TYPE, icon.1),
            (header::CACHE_CONTROL, "private, max-age=3600"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        icon.0,
    )
        .into_response())
}

/// How deep, and how many entries and shortcuts, of the Start menu are read.
const MENU_DEPTH: usize = 5;
const MENU_ENTRIES: usize = 10_000;
const MENU_MOST: usize = 2000;

/// A shortcut in the Start menu.
#[derive(Clone, Debug, PartialEq, Serialize)]
struct Shortcut {
    /// Its file name without `.lnk`.
    name: String,
    path: String,
    /// The folder of the menu it is in, empty at the top.
    folder: String,
}

/// The Start menu's folders: the signed-in user's, then all users'. The user is
/// Candela's own account, as for the other programs' files it reads: its login task
/// runs as the account that signs in. Started by hand as another administrator, that
/// one's shortcuts are listed (and all users').
fn menu_folders() -> Vec<std::path::PathBuf> {
    #[cfg(windows)]
    {
        use windows::Win32::UI::Shell::{FOLDERID_CommonPrograms, FOLDERID_Programs};
        [FOLDERID_Programs, FOLDERID_CommonPrograms].iter().filter_map(crate::vendor_startup::win::known_folder).collect()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// The shortcuts in `folders` and the folders in them, by name; links to other
/// folders aren't followed. One of the same name and folder in both menus is listed
/// once.
fn shortcuts(folders: &[std::path::PathBuf]) -> Vec<Shortcut> {
    let mut out: Vec<Shortcut> = Vec::new();
    let mut read = 0;
    let mut todo: Vec<(std::path::PathBuf, String, usize)> = folders.iter().rev().map(|f| (f.clone(), String::new(), 0)).collect();
    while let Some((dir, folder, depth)) = todo.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for e in entries.flatten() {
            read += 1;
            if read > MENU_ENTRIES || out.len() >= MENU_MOST {
                todo.clear();
                break;
            }
            let Ok(kind) = e.file_type() else { continue };
            // A name that isn't valid text couldn't be saved.
            let Ok(file) = e.file_name().into_string() else { continue };
            if kind.is_dir() && depth + 1 < MENU_DEPTH {
                let inner = if folder.is_empty() { file } else { format!("{folder} / {file}") };
                todo.push((e.path(), inner, depth + 1));
            } else if kind.is_file()
                && let Some((name, "lnk" | "LNK" | "Lnk")) = file.rsplit_once('.')
                && let Some(path) = e.path().to_str()
            {
                out.push(Shortcut { name: name.to_string(), path: path.to_string(), folder: folder.clone() });
            }
        }
    }
    let mut seen = HashSet::new();
    out.retain(|s| seen.insert((s.name.to_lowercase(), s.folder.to_lowercase())));
    out.sort_by_cached_key(|s| (s.name.to_lowercase(), s.folder.to_lowercase()));
    out
}

/// `GET /api/programs/start-menu`: the shortcuts of the Start menu.
pub async fn start_menu(peer: Option<Peer>) -> ApiResult {
    from_this_pc(peer)?;
    let list = blocking(|| shortcuts(&menu_folders())).await?;
    Ok(Json(json!({ "programs": list })))
}

/// Installed games for other modules' tests.
#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    pub(super) fn installed(name: &str, app: u32, folder: &str, programs: &[&str], is_game: bool) -> Scanned {
        let game = InstalledGame {
            name: name.into(),
            store: library::Store::Steam,
            steam_app: Some(app),
            folder: folder.into(),
            programs: programs.iter().map(|p| p.to_string()).collect(),
            is_game,
        };
        Scanned { home: Home::of(&game), game, steam_icon: false }
    }

    /// An installed game as a source knows it.
    pub(super) fn from_store(s: Scanned) -> Known {
        Known {
            process: s.game.programs[0].clone(),
            name: Some(s.game.name),
            source: "steam",
            home: Some(s.home),
            no_game: !s.game.is_game,
            others: s.game.programs[1..].to_vec(),
            ..Known::default()
        }
    }

    /// How the games `ids` run where Steam installed `games` (name, folder, programs).
    pub(crate) fn steam_runs(games: &[(&str, &str, &[&str])], ids: &BTreeSet<String>) -> BTreeMap<String, Runs> {
        let known = games.iter().map(|(name, folder, programs)| from_store(installed(name, 1, folder, programs, true))).collect();
        runs_of(&merge(known, &[], None), ids)
    }

    /// [`library_games`] where Steam installed `games` (name, folder, programs).
    pub(crate) fn steam_games(games: &[(&str, &str, &[&str])], programs: &BTreeSet<String>) -> BTreeMap<String, Runs> {
        let known = games.iter().map(|(name, folder, programs)| from_store(installed(name, 1, folder, programs, true))).collect();
        games_named(&merge(known, &[], None), programs)
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{from_store, installed};
    use super::*;

    #[test]
    fn the_start_menu_lists_shortcuts_of_both_folders_by_name() {
        let dir = std::env::temp_dir().join(format!("candela-menu-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (mine, all) = (dir.join("mine"), dir.join("all"));
        for f in ["mine/Zed.lnk", "mine/Same.lnk", "all/Same.lnk", "all/NaturalPoint/TrackIR 5.lnk", "all/desktop.ini", "all/site.url", "all/a/b/c/d/e/deep.lnk"] {
            let p = dir.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"").unwrap();
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(&dir, all.join("round")).unwrap();
        let out = shortcuts(&[mine.clone(), all, dir.join("nowhere")]);
        let got: Vec<(&str, &str)> = out.iter().map(|s| (s.name.as_str(), s.folder.as_str())).collect();
        assert_eq!(got, [("Same", ""), ("TrackIR 5", "NaturalPoint"), ("Zed", "")]);
        assert_eq!(out[0].path, mine.join("Same.lnk").to_str().unwrap(), "the user's own first");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn names_are_compared_with_every_letter_small_as_the_process_list_has_them() {
        assert_eq!(bare(" Über.EXE "), "über");
        assert_eq!(bare("ÉCLAIR.exe"), "éclair");
        assert_eq!(bare("Игра.exe"), "игра");
    }

    fn k(process: &str, name: Option<&str>, source: &'static str) -> Known {
        Known { process: process.into(), name: name.map(str::to_string), source, ..Known::default() }
    }

    /// A running program, with its path.
    fn at(name: &str, path: &str) -> Named {
        Named { name: name.into(), path: Some(path.into()) }
    }

    /// A running program whose path isn't known.
    fn no_path(name: &str) -> Named {
        Named { name: name.into(), path: None }
    }

    const SE2: &str = r"D:\Steam\steamapps\common\SpaceEngineers2";

    fn space_engineers() -> Known {
        from_store(installed("Space Engineers 2", 1_133_870, SE2, &["SpaceEngineers2.exe", "svgo-win.exe", "node.exe"], true))
    }

    #[test]
    fn a_game_runs_only_when_its_own_program_does() {
        let one = |running: &[Named], front: Option<&str>| {
            let p = merge(vec![space_engineers()], running, front).remove(0);
            (p.running, p.front)
        };
        let dir = r"\Device\HarddiskVolume4\Steam\steamapps\common\SpaceEngineers2\Game2";
        let own = at("spaceengineers2", &format!(r"{dir}\SpaceEngineers2.exe"));
        assert_eq!(one(std::slice::from_ref(&own), None), (true, false));
        assert_eq!(one(&[own], Some("SpaceEngineers2.exe")), (true, true));
        // A program with a helper's name elsewhere, and the helper itself.
        assert_eq!(one(&[at("node", r"\Device\HarddiskVolume3\Program Files\nodejs\node.exe")], Some("node.exe")), (false, false));
        assert_eq!(one(&[at("svgo-win", &format!(r"{dir}\svgo-win.exe"))], None), (false, false));
        // The game's name, elsewhere.
        assert_eq!(one(&[at("spaceengineers2", r"\Device\HarddiskVolume3\Backup\SpaceEngineers2.exe")], None), (false, false));
        // Without the path: the game's own program only.
        assert_eq!(one(&[no_path("node"), no_path("svgo-win")], None), (false, false));
        assert_eq!(one(&[no_path("spaceengineers2")], None), (true, false));
    }

    #[test]
    fn a_starter_and_the_game_itself_two_folders_down_are_one_game() {
        let lib = r"C:\Steam\steamapps\common\Marvel";
        let known = || vec![from_store(installed("Marvel Rivals", 1, lib, &["MarvelRivals_Launcher.exe", "Marvel-Win64-Shipping.exe"], true))];
        let game = at("marvel-win64-shipping", r"\Device\HarddiskVolume3\Steam\steamapps\common\Marvel\M\Binaries\Win64\Marvel-Win64-Shipping.exe");
        let starter = at("marvelrivals_launcher", r"\Device\HarddiskVolume3\Steam\steamapps\common\Marvel\MarvelRivals_Launcher.exe");
        assert!(asked(&known()).contains("marvel-win64-shipping"));
        assert!(merge(known(), &[game], None)[0].running);
        assert!(!merge(known(), &[starter], None)[0].running, "its launcher alone isn't the game");
    }

    #[test]
    fn a_game_candela_follows_goes_by_its_own_program_s_name() {
        let wt = Known { steam_app: Some(236_390), ..k("aces.exe", Some("War Thunder"), "candela") };
        let steam = installed("War Thunder", 236_390, r"D:\Steam\steamapps\common\War Thunder", &["launcher.exe", "aces.exe"], true);
        let games = [("aces.exe".to_string(), Some(236_390))];
        assert_eq!(followed(&games, &steam.game).as_deref(), Some("aces.exe"));
        assert_eq!(followed(&games, &installed("X", 5, "", &["x.exe", "ACES.exe"], true).game).as_deref(), Some("aces.exe"), "by its program");
        assert_eq!(followed(&games, &installed("X", 5, "", &["x.exe"], true).game), None);
        let known = || vec![wt.clone(), Known { follows: Some("aces.exe".into()), ..from_store(steam.clone()) }];
        // Gaijin's own copy, outside Steam's folder: both entries run.
        let out = merge(known(), &[at("aces", r"\Device\HarddiskVolume3\WarThunder\win64\aces.exe")], None);
        assert!(out.len() == 2 && out.iter().all(|p| p.running));
        let out = merge(known(), &[at("launcher", r"\Device\HarddiskVolume3\Steam\steamapps\common\War Thunder\launcher.exe")], None);
        assert!(out.iter().all(|p| !p.running));
    }

    #[test]
    fn two_games_with_the_same_program_name_don_t_stand_for_each_other() {
        let a = installed("Alpha", 1, r"C:\S\steamapps\common\Alpha", &["Game.exe"], true);
        let b = installed("Beta", 2, r"C:\S\steamapps\common\Beta", &["Game.exe"], true);
        let run = |dir: &str| [at("game", &format!(r"\Device\HarddiskVolume3\S\steamapps\common\{dir}\Game.exe"))];
        let known = || vec![from_store(a.clone()), from_store(b.clone())];
        assert!(merge(known(), &run("Alpha"), None)[0].running);
        let out = merge(known(), &run("Beta"), None);
        assert_eq!((out.len(), out[0].name.as_str(), out[0].running), (1, "Alpha", false));
    }

    #[test]
    fn a_rule_s_game_is_found_as_the_list_has_it() {
        let ids = |list: &[&str]| -> BTreeSet<String> { list.iter().map(|s| s.to_string()).collect() };
        let node = from_store(installed("Other", 2, r"D:\Steam\steamapps\common\Other", &["Other.exe", "node.exe", "tool.exe"], true));
        let wt = Known { steam_app: Some(236_390), ..k("aces.exe", Some("War Thunder"), "candela") };
        let list = merge(vec![wt, k("obs64.exe", None, "profiles"), space_engineers(), node], &[], None);
        let got = runs_of(&list, &ids(&["spaceengineers2", "ACES.exe", "tool.exe", "node.exe", "obs64.exe", "gone.exe"]));
        let found: Vec<&str> = got.keys().map(String::as_str).collect();
        assert_eq!(found, ["ACES.exe", "spaceengineers2", "tool.exe"], "no program that two games have, none of a profile alone");
        let se2 = &got["spaceengineers2"];
        assert_eq!(se2.names().collect::<Vec<_>>(), ["spaceengineers2"]);
        assert!(se2.is(&at("spaceengineers2", &format!(r"{SE2}\Game2\SpaceEngineers2.exe"))));
        assert!(!se2.is(&at("spaceengineers2", r"C:\Backup\SpaceEngineers2.exe")) && !se2.is(&at("node", &format!(r"{SE2}\node.exe"))));
        assert!(got["tool.exe"].is(&at("other", r"D:\Steam\steamapps\common\Other\Other.exe")), "the game that has it");
        assert!(got["ACES.exe"].is(&at("aces", r"C:\Anywhere\aces.exe")), "a game Candela follows goes by its name");
    }

    #[test]
    fn a_rules_game_is_the_one_whose_first_program_it_names() {
        let programs = |list: &[&str]| -> BTreeSet<String> { list.iter().map(|s| s.to_string()).collect() };
        let bg3 = r"D:\Steam\steamapps\common\Baldurs Gate 3";
        let known = vec![from_store(installed("Baldur's Gate 3", 1, bg3, &["bg3.exe", "bg3_dx11.exe"], true)), k("obs64.exe", None, "profiles")];
        let got = games_named(&merge(known, &[], None), &programs(&["bg3", "bg3_dx11", "obs64"]));
        assert_eq!(got.keys().collect::<Vec<_>>(), ["bg3"], "not by another of its programs, nor a program a rule alone names");
        assert!(got["bg3"].is(&at("bg3_dx11", &format!(r"{bg3}\bin\bg3_dx11.exe"))));
        assert!(!got["bg3"].is(&at("bg3_dx11", r"C:\Elsewhere\bg3_dx11.exe")));
    }

    #[test]
    fn a_store_s_program_that_is_no_game_is_marked() {
        let we = || installed("Wallpaper Engine", 431_960, r"D:\Steam\steamapps\common\wallpaper_engine", &["wallpaper64.exe", "launcher.exe"], false);
        let game = || installed("Other", 1, r"D:\Steam\steamapps\common\Other", &["Other.exe", "launcher.exe"], true);
        let out = merge(vec![k("obs64.exe", None, "profiles"), from_store(we()), from_store(game())], &[no_path("wallpaper64")], None);
        let kinds: Vec<(&str, Option<&str>, bool)> = out.iter().map(|p| (p.name.as_str(), p.kind, p.running)).collect();
        assert_eq!(kinds, [("Wallpaper Engine", Some("app"), true), ("obs64.exe", None, false), ("Other", Some("game"), false)]);
        // With a data source of the user's own it is a game Candela follows.
        let own = merge(vec![k("wallpaper64.exe", Some("Mine"), "candela"), from_store(we())], &[], None);
        assert_eq!(own[0].kind, Some("game"));
        // For the hold: its programs, but not a name that a game has too.
        let no_games = no_games_of(&[we(), game()]);
        assert_eq!(no_games, BTreeSet::from(["wallpaper64".to_string()]));
        assert!(is_no_game(&no_games, " Wallpaper64.EXE ") && !is_no_game(&no_games, "launcher.exe"));
    }

    #[test]
    fn a_program_that_fills_the_screen_may_be_a_game_unless_it_is_known_to_be_none() {
        let apps = BTreeSet::from(["blender".to_string()]);
        let may = |p: &str| may_be(&apps, p, || false);
        for p in ["chrome.exe", "VLC.exe", "Discord.exe", "mstsc.exe", "POWERPNT.EXE", "wallpaper64.exe", "explorer.exe", "SearchHost.exe", "Mystify.scr", "Candela-App.exe", "blender.exe"] {
            assert!(!may(p), "{p}");
            assert!(may_be(&apps, p, || true), "{p} from a game's folder");
        }
        for p in ["cs2.exe", "never-heard-of.exe", "ApplicationFrameHost.exe", "Moonlight.exe", "chromestory.exe", ""] {
            assert!(may(p), "{p}: may be a game");
        }
        assert!(NEVER_A_GAME.iter().all(|n| bare(n) == *n), "names as they are compared");

        let game = installed("Alpha", 1, r"D:\Steam\steamapps\common\Alpha", &["Alpha.exe"], true);
        let app = installed("Tool", 2, r"D:\Steam\steamapps\common\Tool", &["Tool.exe"], false);
        let run = |dir: &str| [at("chrome", &format!(r"\Device\HarddiskVolume3\Steam\steamapps\common\{dir}\bin\chrome.exe"))];
        let both = [game, app];
        let named = |name: &str, dir: &str| [at(name, &format!(r"\Device\HarddiskVolume3\Steam\steamapps\common\{dir}\{name}.exe"))];
        assert!(is_a_game(&both, &named("alpha", "Alpha")), "in a window too");
        assert!(!is_a_game(&both, &named("alpha", "Other")) && !is_a_game(&both, &named("tool", "Tool")) && !is_a_game(&both, &run("Alpha")));
        assert!(in_a_game(&both, &run("Alpha")) && !in_a_game(&both, &run("Tool")) && !in_a_game(&both, &[no_path("chrome")]));
    }

    #[test]
    fn sources_are_put_together_by_program() {
        let known = vec![
            Known { steam_app: Some(730), icon: Some("/api/games/icons/cs2".into()), ..k("cs2.exe", Some("CS2 (Candela)"), "candela") },
            k("CS2", None, "profiles"),
            k("notepad.exe", None, "profiles"),
            Known {
                steam_app: Some(730),
                icon: Some("/api/programs/icons/steam/730".into()),
                others: vec!["csgo_launcher.exe".into(), "CS2.EXE".into()],
                ..k("cs2.exe", Some("Counter-Strike 2"), "steam")
            },
            Known { others: vec!["Dota2Launcher.exe".into()], ..k("dota2.exe", Some("Dota 2"), "steam") },
            k("FortniteClient-Win64-Shipping.exe", Some("Fortnite"), "epic"),
            k("  ", Some("Nothing"), "epic"),
        ];
        let out = merge(known, &[no_path("dota2"), no_path("explorer")], None);
        let names: Vec<&str> = out.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Dota 2", "CS2 (Candela)", "Fortnite", "notepad.exe"], "running first, then by name");
        let cs2 = &out[1];
        assert_eq!(cs2.process, "cs2.exe");
        assert_eq!(cs2.sources, ["candela", "profiles", "steam"]);
        assert_eq!((cs2.steam_app, cs2.icon.as_deref()), (Some(730), Some("/api/games/icons/cs2")));
        assert_eq!(cs2.others, ["csgo_launcher.exe"], "not the program itself");
        assert!(!cs2.running);
        assert!(out[0].running);
        assert_eq!(out[3].sources, ["profiles"]);
        let v = serde_json::to_value(&out[0]).unwrap();
        assert_eq!(
            v,
            json!({ "process": "dota2.exe", "name": "Dota 2", "sources": ["steam"], "steam_app": null, "icon": null,
                    "kind": "game", "running": true, "front": false, "others": ["Dota2Launcher.exe"] })
        );
    }

    #[test]
    fn the_running_list_leaves_out_windows_and_candela_and_names_programs_alike() {
        let running: Vec<String> = ["candela", "candelaw", "conhost", "csrss", "dwm", "explorer", "fontdrvhost", "notepad", "nvdisplay.container", "svchost", "widgetboard"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(to_pick(&running, true), ["explorer.exe", "notepad.exe"]);
        // Elsewhere only Candela's own are left out, and names stay as they are.
        assert_eq!(
            to_pick(&running, false),
            ["conhost", "csrss", "dwm", "explorer", "fontdrvhost", "notepad", "nvdisplay.container", "svchost", "widgetboard"]
        );
    }

    #[test]
    fn a_store_s_name_comes_before_the_bare_program() {
        let out = merge(vec![k("game.exe", None, "profiles"), k("Game", Some("The Game"), "epic")], &[], None);
        assert_eq!(out.len(), 1);
        assert_eq!((out[0].process.as_str(), out[0].name.as_str()), ("game.exe", "The Game"));
        // Candela's name wins over a store's, whatever the order.
        let out = merge(vec![k("game.exe", Some("Store"), "steam"), k("game.exe", Some("Candela"), "candela")], &[], None);
        assert_eq!(out[0].name, "Candela");
    }
}
