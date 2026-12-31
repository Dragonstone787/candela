//! Games that support a maker's lighting SDK: Candela stands in for the makers'
//! software, so their lighting shows on the user's devices, of any brand. The sources
//! ([`LightingSdk`]) are Razer's Chroma SDK, Logitech's LED SDK, Corsair's iCUE SDK,
//! Alienware's LightFX, SteelSeries' GameSense and ASUS' Aura Ready Game SDK. Razer's
//! came first, hence the name of this module and of [`ChromaHub`], which serves them
//! all; their lighting arrives in Razer's device grids.
//!
//! Apps reach Candela three ways:
//!
//! - **Candela's game libraries** (`crates/candela-chroma`, `candela-logiled` and
//!   `candela-lightfx`): stand-ins for the makers' libraries, which games load. They
//!   send what a game shows as UDP datagrams ([`wire`]) to `127.0.0.1:47235`, timed
//!   effects as one message that the hub plays.
//! - **Razer's REST API** (`http://localhost:54235/razer/chromasdk`, what Razer's
//!   Synapse serves): apps open a session, send effects as JSON and keep the session
//!   alive with heartbeats ([`rest`] parses the effects; the service hosts it).
//! - **From inside the service**, for a source whose games talk to the service some
//!   other way: Corsair's, over pipes ([`ChromaHub::show`], [`crate::corsair`]), and
//!   SteelSeries' and ASUS', over web servers of their own ([`ChromaHub::play`],
//!   [`crate::gamesense`] and [`crate::aura`]).
//!
//! The [`ChromaHub`] keeps every app's current lighting (one grid per Chroma device
//! kind) and picks the app in charge ([`ChromaHub::current`]). A game may use several
//! SDKs at once: each is an app of its own here, and the order in the settings
//! ([`LightingConfig`]) says which of them lights the devices. The engine draws the
//! [`ChromaFrame`] of the app in charge over the scene (see `candela_core::chroma`).
//!
//! Like the rest of this crate, nothing here reads game memory or touches game
//! files. The libraries run inside the games that load them, though, which some
//! anti-cheat systems refuse for unsigned libraries; installing them is up to the
//! user.

pub(crate) mod canvas;
mod effects;
pub mod rest;
pub mod served;
pub mod wire;

use crate::corsair::{Says, Stage};
use crate::maker_games::{self, Maker, Skip, Taken};
use crate::signs;
use candela_core::{ChromaDevice, ChromaFrame, ChromaGrid, LightingSdk, Rgb};
use effects::Effects;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use wire::{Device, Library, Message, WireError};

/// Razer's REST API port on localhost.
pub const REST_PORT: u16 = 54235;
/// A REST session without a request for this long is closed (Razer's rule).
pub const REST_TIMEOUT: Duration = Duration::from_secs(15);
/// Most apps tracked at once; the longest silent one goes first.
const MAX_APPS: usize = 32;
/// Most effects a REST app may keep stored; the oldest goes first.
const MAX_STORED: usize = 4096;
/// How long the test pattern shows.
pub const TEST_DURATION: Duration = Duration::from_secs(8);
/// The test pattern's app name.
pub const TEST_APP: &str = "Candela test pattern";

/// An app that showed light this recently isn't taken for a dark one: a game that
/// blinks to black in one SDK keeps the devices instead of alternating with its
/// lighting in another.
pub const DARK_AFTER: Duration = Duration::from_secs(5);

/// The `games.chroma` settings.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ChromaConfig {
    /// Let games and apps that support Razer Chroma light the devices: Razer's REST
    /// API on port 54235 and the receiver for Candela's Chroma library.
    #[serde(default)]
    pub enabled: bool,
    /// Apps of any source whose lighting is ignored, by name as the status lists them (case does
    /// not matter). A filter for well-behaved apps, not a security control: senders
    /// name themselves (title, program, process id), and any program on this PC
    /// could claim another's, as any program here can change the lighting through
    /// the service's own local API anyway.
    #[serde(default)]
    pub blocked: Vec<String>,
}

impl ChromaConfig {
    pub fn is_blocked(&self, name: &str) -> bool {
        self.blocked.iter().any(|b| b.trim().eq_ignore_ascii_case(name.trim()))
    }
}

/// The settings of a source with nothing more to set (`games.logitech`,
/// `games.corsair`, `games.lightfx`, `games.steelseries`, `games.asus`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceConfig {
    /// Let games that use this SDK light the devices.
    #[serde(default)]
    pub enabled: bool,
}

/// The `games.lighting` settings: what every source shares.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LightingConfig {
    /// Which SDK lights the devices when one game uses several: the first of them
    /// here. Always every source once; read leniently ([`full_order`]).
    #[serde(default = "default_order", deserialize_with = "read_order")]
    pub order: Vec<LightingSdk>,
}

impl Default for LightingConfig {
    fn default() -> Self {
        Self { order: default_order() }
    }
}

fn default_order() -> Vec<LightingSdk> {
    LightingSdk::ALL.to_vec()
}

/// `order` with every source once: repeated ones dropped, missing ones added at the
/// end in the default order.
pub fn full_order(order: impl IntoIterator<Item = LightingSdk>) -> Vec<LightingSdk> {
    let mut out = Vec::with_capacity(LightingSdk::ALL.len());
    for source in order.into_iter().chain(LightingSdk::ALL) {
        if !out.contains(&source) {
            out.push(source);
        }
    }
    out
}

/// Reads an order, skipping ids this version doesn't know.
fn read_order<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<LightingSdk>, D::Error> {
    let ids = Vec::<serde_json::Value>::deserialize(d)?;
    Ok(full_order(ids.iter().filter_map(|v| LightingSdk::from_id(v.as_str()?))))
}

/// Everything in the `games` settings about games' lighting SDKs
/// ([`GamesConfig::game_lighting`](crate::GamesConfig::game_lighting)).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GameLighting {
    pub chroma: ChromaConfig,
    pub logitech: SourceConfig,
    pub corsair: SourceConfig,
    pub lightfx: SourceConfig,
    pub steelseries: SourceConfig,
    pub asus: SourceConfig,
    pub lighting: LightingConfig,
}

impl GameLighting {
    pub fn enabled(&self, source: LightingSdk) -> bool {
        match source {
            LightingSdk::Razer => self.chroma.enabled,
            LightingSdk::Corsair => self.corsair.enabled,
            LightingSdk::Logitech => self.logitech.enabled,
            LightingSdk::LightFx => self.lightfx.enabled,
            LightingSdk::SteelSeries => self.steelseries.enabled,
            LightingSdk::Asus => self.asus.enabled,
        }
    }

    pub fn any_enabled(&self) -> bool {
        LightingSdk::ALL.into_iter().any(|s| self.enabled(s))
    }

    /// Whether a source whose games load one of Candela's libraries is on (they all
    /// send to the same port).
    pub fn any_library_enabled(&self) -> bool {
        Library::ALL.into_iter().any(|l| self.enabled(source_of(l)))
    }

    pub fn is_blocked(&self, name: &str) -> bool {
        self.chroma.is_blocked(name)
    }
}

/// How an app reaches Candela.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AppKind {
    /// Through a library inside a game.
    Library,
    /// Through Razer's REST API, or another maker's web server.
    Rest,
    /// Candela's own test pattern.
    Test,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Key {
    /// An SDK in a process: a game that uses two is two apps.
    Game(LightingSdk, u32),
    Session(u32),
    /// An app its source counts itself ([`ChromaHub::play`]).
    Player(LightingSdk, u32),
    Test,
}

impl Key {
    /// The SDK the app uses; none for Candela's own test pattern.
    fn source(self) -> Option<LightingSdk> {
        match self {
            Key::Game(source, _) | Key::Player(source, _) => Some(source),
            Key::Session(_) => Some(LightingSdk::Razer),
            Key::Test => None,
        }
    }

    fn pid(self) -> Option<u32> {
        match self {
            Key::Game(_, pid) => Some(pid),
            Key::Session(_) | Key::Player(..) | Key::Test => None,
        }
    }
}

/// Lighting that a source works out for each moment by itself ([`ChromaHub::play`]).
pub trait Act: Send + Sync {
    /// Whether it still lights anything at `now`, if only with black.
    fn shows(&self, now: Instant) -> bool;
    /// Whether any of that is light.
    fn lit(&self, now: Instant) -> bool;
    /// Draws it as it is at `now`.
    fn draw(&self, frame: &mut ChromaFrame, now: Instant);
}

/// One app's state.
struct App {
    /// For the status page and block lists; unique while the hub runs.
    id: u64,
    key: Key,
    title: String,
    exe: String,
    /// What it shows, beneath its effects.
    frame: ChromaFrame,
    /// Its timed effects.
    effects: Effects,
    /// What it says happens in it (Corsair's game state SDK), which Candela draws.
    stage: Stage,
    /// It has sent colours, so the names it gives to what happens aren't drawn.
    sends_colors: bool,
    /// What its source draws for it, instead of all that.
    act: Option<Arc<dyn Act>>,
    /// Whether that showed light when last asked.
    act_lit: bool,
    /// The process of an app its source counts, if it is known.
    pid: Option<u32>,
    /// Bumped whenever `frame`, `effects` or `stage` change.
    version: u64,
    /// REST effects stored for later (`POST /chromasdk/keyboard`), by id.
    stored: HashMap<String, (ChromaDevice, Option<ChromaGrid>)>,
    stored_order: VecDeque<String>,
    last_seen: Instant,
    last_frame: Option<Instant>,
    /// When it last went from light to dark ([`DARK_AFTER`]).
    dark_since: Option<Instant>,
    frames: u64,
    last_event: Option<String>,
    /// The test pattern ends then.
    until: Option<Instant>,
}

impl App {
    fn new(id: u64, key: Key, now: Instant) -> Self {
        let mut frame = ChromaFrame::default();
        frame.source = key.source().unwrap_or_default();
        Self {
            id,
            key,
            title: String::new(),
            exe: String::new(),
            frame,
            effects: Effects::default(),
            stage: Stage::default(),
            sends_colors: false,
            act: None,
            act_lit: false,
            pid: key.pid(),
            version: 0,
            stored: HashMap::new(),
            stored_order: VecDeque::new(),
            last_seen: now,
            last_frame: None,
            dark_since: None,
            frames: 0,
            last_event: None,
            until: None,
        }
    }

    /// The name shown and matched by block lists: the title the app gave, else its
    /// program, else its process id.
    fn name(&self) -> String {
        if !self.title.trim().is_empty() {
            return self.title.trim().to_string();
        }
        if !self.exe.trim().is_empty() {
            return self.exe.trim().to_string();
        }
        match self.key {
            Key::Game(_, pid) => format!("process {pid}"),
            Key::Session(s) => format!("REST session {s}"),
            Key::Player(source, n) => format!("{} game {n}", source.id()),
            Key::Test => TEST_APP.to_string(),
        }
    }

    fn show(&mut self, device: ChromaDevice, grid: Option<ChromaGrid>, now: Instant) {
        self.change(now, |a| a.frame.set(device, grid));
        self.frames += 1;
        self.last_frame = Some(now);
        self.last_seen = now;
    }

    /// Changes what it shows, noting when that turns it dark.
    fn change(&mut self, now: Instant, f: impl FnOnce(&mut Self)) {
        self.settle(now);
        let was_lit = self.lit(now);
        f(self);
        self.version += 1;
        if was_lit && !self.lit(now) {
            self.dark_since = Some(now);
        }
    }

    /// Ends the effects whose time is up.
    fn settle(&mut self, now: Instant) {
        let act_lit = self.act.as_ref().is_some_and(|a| a.lit(now));
        if std::mem::replace(&mut self.act_lit, act_lit) && !self.lit(now) {
            self.dark_since = Some(now);
        }
        let Some(ended) = self.effects.end_finished(now).max(self.stage.end_finished(now)) else {
            return;
        };
        self.version += 1;
        if !self.lit(now) {
            self.dark_since = Some(ended);
        }
    }

    /// Whether it lights any device, if only with black.
    fn shows(&self, now: Instant) -> bool {
        !self.frame.is_empty()
            || !self.effects.is_empty()
            || !self.stage.is_empty()
            || self.act.as_ref().is_some_and(|a| a.shows(now))
    }

    /// The device kinds it lights at `now`.
    fn devices(&self, now: Instant) -> Vec<ChromaDevice> {
        let mut played = ChromaFrame::default();
        if let Some(act) = &self.act {
            act.draw(&mut played, now);
        }
        let on = |d: &ChromaDevice| {
            self.frame.grid(*d).is_some() || self.effects.on(*d) || !self.stage.is_empty() || played.grid(*d).is_some()
        };
        ChromaDevice::ALL.into_iter().filter(on).collect()
    }

    /// Whether it shows any light.
    fn lit(&self, now: Instant) -> bool {
        !self.frame.is_dark() || self.effects.lit(now) || self.stage.lit() || self.act_lit
    }

    /// Whether it shows light, or did a moment ago ([`DARK_AFTER`]).
    fn lit_lately(&self, now: Instant) -> bool {
        self.lit(now) || self.dark_since.is_some_and(|t| now.saturating_duration_since(t) < DARK_AFTER)
    }

    fn takes_colors(&mut self) {
        self.sends_colors = true;
        self.stage = Stage::default();
    }

    /// Takes the names it goes by (Hello).
    fn introduce(&mut self, title: &str, exe: &str, now: Instant) {
        if self.title != title || self.exe != exe {
            self.title = title.to_string();
            self.exe = exe.to_string();
            // The frame carries the name.
            self.version += 1;
        }
        self.last_seen = now;
    }

    fn store(&mut self, id: String, effect: (ChromaDevice, Option<ChromaGrid>)) {
        if self.stored.insert(id.clone(), effect).is_none() {
            self.stored_order.push_back(id);
        }
        while self.stored_order.len() > MAX_STORED {
            if let Some(old) = self.stored_order.pop_front() {
                self.stored.remove(&old);
            }
        }
    }
}

struct State {
    apps: Vec<App>,
    next_id: u64,
    next_session: u32,
    /// What [`ChromaHub::current`] returned last: (app id, version, frame).
    shown: Option<(u64, u64, Arc<ChromaFrame>)>,
    /// The sources that may light the devices, the first winning over the next.
    sources: Vec<LightingSdk>,
    datagrams: u64,
    bad_datagrams: u64,
    last_error: Option<String>,
    /// The names of makers' games that the running profile shows its own way.
    taken: Option<Arc<Taken>>,
}

impl State {
    /// Ends what is over by `now`: the test pattern and timed effects.
    fn settle(&mut self, now: Instant) {
        self.apps.retain(|a| a.key != Key::Test || a.until.is_some_and(|u| now < u));
        for a in &mut self.apps {
            a.settle(now);
        }
    }
}

/// Every app's lighting, and which app is in charge.
pub struct ChromaHub {
    state: Mutex<State>,
}

impl Default for ChromaHub {
    fn default() -> Self {
        Self::new()
    }
}

/// One app, as `GET /api/chroma` lists it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AppStatus {
    pub id: u64,
    /// The title the app gave, else its program.
    pub name: String,
    /// The program (`game.exe`), when it is known.
    pub exe: String,
    pub kind: AppKind,
    /// The SDK it uses; none for the test pattern.
    pub source: Option<LightingSdk>,
    pub pid: Option<u32>,
    /// The device kinds it lights now.
    pub devices: Vec<ChromaDevice>,
    /// Its lighting shows now.
    pub active: bool,
    /// Its lighting is ignored (Settings).
    pub blocked: bool,
    /// Effects shown so far.
    pub frames: u64,
    /// Seconds since it last showed an effect.
    pub last_frame_s: Option<f32>,
    /// The last event name the app gave (`SetEventName`).
    pub last_event: Option<String>,
}

/// An app that reaches the hub from inside the service ([`ChromaHub::show`]).
#[derive(Clone, Copy, Debug)]
pub struct GameApp<'a> {
    pub source: LightingSdk,
    /// The game's process: its apps of other sources share it.
    pub pid: u32,
    /// The title the game gave (may be empty).
    pub title: &'a str,
    /// The program's file name, `game.exe` (may be empty).
    pub exe: &'a str,
}

/// An app whose source counts its apps itself and draws them ([`ChromaHub::play`]).
#[derive(Clone, Copy, Debug)]
pub struct Player<'a> {
    pub source: LightingSdk,
    /// The source's own number for it.
    pub number: u32,
    /// Its process, if that is known: its apps of other sources share it.
    pub pid: Option<u32>,
    /// The title the game gave (may be empty).
    pub title: &'a str,
    /// The program's file name, `game.exe` (may be empty).
    pub exe: &'a str,
}

/// Counters of the libraries' datagrams.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct DatagramStats {
    pub received: u64,
    pub invalid: u64,
    pub last_error: Option<String>,
}

fn lock(m: &Mutex<State>) -> MutexGuard<'_, State> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl ChromaHub {
    /// A hub that takes every source, in the default order.
    pub fn new() -> Self {
        Self {
            state: Mutex::new(State {
                apps: Vec::new(),
                next_id: 1,
                next_session: 1,
                shown: None,
                sources: LightingSdk::ALL.to_vec(),
                datagrams: 0,
                bad_datagrams: 0,
                last_error: None,
                taken: None,
            }),
        }
    }

    fn app(st: &mut State, key: Key, now: Instant) -> &mut App {
        if let Some(i) = st.apps.iter().position(|a| a.key == key) {
            return &mut st.apps[i];
        }
        if st.apps.len() >= MAX_APPS
            && let Some(i) = (0..st.apps.len()).min_by_key(|&i| st.apps[i].last_seen)
        {
            st.apps.remove(i);
        }
        let id = st.next_id;
        st.next_id += 1;
        st.apps.push(App::new(id, key, now));
        st.apps.last_mut().expect("just pushed")
    }

    /// Leaves out what the running profile shows its own way from what games of makers'
    /// programs say (Corsair's game state SDK here; SteelSeries' and ASUS' leave it out
    /// themselves).
    pub fn take_over(&self, taken: Arc<Taken>) {
        lock(&self.state).taken = Some(taken);
    }

    /// Which sources may light the devices, and the order in which one wins over the
    /// next. The apps of the others are forgotten, and what they send is dropped.
    pub fn configure(&self, cfg: &GameLighting) {
        let mut st = lock(&self.state);
        st.sources = full_order(cfg.lighting.order.iter().copied());
        st.sources.retain(|s| cfg.enabled(*s));
        let State { apps, sources, .. } = &mut *st;
        apps.retain(|a| a.key.source().is_none_or(|s| sources.contains(&s)));
    }

    /// Shows an app's lighting: each device's grid, `None` for nothing on it. For
    /// sources the service itself serves; library apps come through
    /// [`ChromaHub::datagram`]. Devices not named keep what they show. The app stays
    /// until [`ChromaHub::leave`] or until its process ends.
    pub fn show(
        &self,
        app: &GameApp<'_>,
        grids: impl IntoIterator<Item = (ChromaDevice, Option<ChromaGrid>)>,
        now: Instant,
    ) {
        let mut st = lock(&self.state);
        if !st.sources.contains(&app.source) {
            return;
        }
        let a = Self::app(&mut st, Key::Game(app.source, app.pid), now);
        a.introduce(wire::clip(app.title, wire::MAX_NAME), wire::clip(app.exe, wire::MAX_NAME), now);
        for (device, grid) in grids {
            a.show(device, grid, now);
        }
    }

    /// Takes what a game says happens in it, which Candela then draws (Corsair's game
    /// state SDK). Otherwise as [`ChromaHub::show`].
    pub fn hear(&self, app: &GameApp<'_>, says: &Says, now: Instant) {
        let mut st = lock(&self.state);
        if !st.sources.contains(&app.source) {
            return;
        }
        let skip = match (&st.taken, Maker::of(app.source)) {
            (Some(taken), Some(maker)) => Skip::of(maker, maker_games::calls_itself(app.title, app.exe), taken),
            _ => Skip::default(),
        };
        let a = Self::app(&mut st, Key::Game(app.source, app.pid), now);
        a.introduce(wire::clip(app.title, wire::MAX_NAME), wire::clip(app.exe, wire::MAX_NAME), now);
        a.stage.set_skip(skip);
        a.change(now, |a| a.stage.hear(says, now));
        if let Some(name) = says.name() {
            a.last_event = Some(name.to_string());
            a.frames += 1;
            a.last_frame = Some(now);
        }
    }

    /// Shows what a source draws for an app, in place of what it showed before. `event`
    /// is the name the game gave to what just happened. The app stays until
    /// [`ChromaHub::stop`].
    pub fn play(&self, player: &Player<'_>, act: Arc<dyn Act>, event: Option<&str>, now: Instant) {
        let mut st = lock(&self.state);
        if !st.sources.contains(&player.source) {
            return;
        }
        let a = Self::app(&mut st, Key::Player(player.source, player.number), now);
        a.introduce(wire::clip(player.title, wire::MAX_NAME), wire::clip(player.exe, wire::MAX_NAME), now);
        a.pid = player.pid;
        a.change(now, |a| {
            a.act_lit = act.lit(now);
            a.act = Some(act);
        });
        if let Some(name) = event {
            a.last_event = Some(wire::clip(name, wire::MAX_NAME).to_string());
            a.frames += 1;
            a.last_frame = Some(now);
        }
    }

    /// Forgets an app that [`ChromaHub::play`] made.
    pub fn stop(&self, source: LightingSdk, number: u32) {
        lock(&self.state).apps.retain(|a| a.key != Key::Player(source, number));
    }

    /// Forgets an app that [`ChromaHub::show`] made: its game stopped lighting.
    pub fn leave(&self, source: LightingSdk, pid: u32) {
        lock(&self.state).apps.retain(|a| a.key != Key::Game(source, pid));
    }

    /// Handles one datagram from one of Candela's game libraries.
    pub fn datagram(&self, data: &[u8], now: Instant) -> Result<(), WireError> {
        let mut st = lock(&self.state);
        st.datagrams += 1;
        let (library, pid, msg) = match wire::decode(data) {
            Ok(m) => m,
            Err(e) => {
                st.bad_datagrams += 1;
                st.last_error = Some(e.to_string());
                return Err(e);
            }
        };
        let source = source_of(library);
        if !st.sources.contains(&source) {
            return Ok(());
        }
        let key = Key::Game(source, pid);
        match msg {
            Message::Hello { title, exe } => Self::app(&mut st, key, now).introduce(title, exe, now),
            Message::Bye => st.apps.retain(|a| a.key != key),
            Message::Frame { device, rows, cols, rgb } => {
                let grid = ((rows, cols) != (0, 0)).then(|| ChromaGrid::new(rows, cols, rgb_cells(rgb)));
                let app = Self::app(&mut st, key, now);
                if grid.is_some() {
                    app.takes_colors();
                }
                app.show(core_device(device), grid, now);
            }
            Message::Event { name } => {
                let app = Self::app(&mut st, key, now);
                app.last_event = Some(name.to_string());
                app.last_seen = now;
                // Newer games leave the colours to Razer's software. Those that send
                // colours too light the devices with them alone.
                if !app.sends_colors {
                    app.change(now, |a| signs::hear(&mut a.stage, name, now));
                    app.last_frame = Some(now);
                }
            }
            Message::Effect { device, rows, cols, kind, interval_ms, duration_ms, cells } => {
                let app = Self::app(&mut st, key, now);
                let timing = effects::Timing { kind, interval_ms, duration_ms };
                app.takes_colors();
                app.change(now, |a| a.effects.start(core_device(device), (rows, cols), timing, cells, now));
                app.frames += 1;
                app.last_frame = Some(now);
                app.last_seen = now;
            }
            Message::Stop { device, rows, cols, cells } => {
                let app = Self::app(&mut st, key, now);
                app.change(now, |a| a.effects.stop(core_device(device), (rows, cols), cells));
                app.last_seen = now;
            }
            Message::StopAll => {
                let app = Self::app(&mut st, key, now);
                app.change(now, |a| a.effects = Effects::default());
                app.last_seen = now;
            }
        }
        Ok(())
    }

    /// Opens a REST session for an app (`POST /razer/chromasdk`); returns its id.
    pub fn rest_open(&self, title: &str, now: Instant) -> u32 {
        let mut st = lock(&self.state);
        let session = st.next_session;
        st.next_session = st.next_session.wrapping_add(1).max(1);
        let app = Self::app(&mut st, Key::Session(session), now);
        app.title = wire::clip(title.trim(), wire::MAX_NAME).to_string();
        session
    }

    /// Notes a request in a REST session (a heartbeat, say). False when the session
    /// is not open (any more).
    pub fn rest_touch(&self, session: u32, now: Instant) -> bool {
        let mut st = lock(&self.state);
        match st.apps.iter_mut().find(|a| a.key == Key::Session(session)) {
            Some(app) => {
                app.last_seen = now;
                true
            }
            None => false,
        }
    }

    /// Closes a REST session (`DELETE /chromasdk`).
    pub fn rest_close(&self, session: u32) {
        lock(&self.state).apps.retain(|a| a.key != Key::Session(session));
    }

    /// Shows an effect at once (`PUT /chromasdk/keyboard`), or stores it under a new
    /// id that is returned (`POST`, with `store`). `effect` is the request body.
    pub fn rest_effect(
        &self,
        session: u32,
        device: Device,
        effect: &serde_json::Value,
        store: bool,
        now: Instant,
    ) -> Result<Option<String>, rest::RzError> {
        let grid = rest::parse_effect(device, effect)?;
        let mut st = lock(&self.state);
        let Some(app) = st.apps.iter_mut().find(|a| a.key == Key::Session(session)) else {
            return Err(rest::RzError::NotValidState);
        };
        app.last_seen = now;
        let device = core_device(device);
        if store {
            let id = effect_id(session);
            app.store(id.clone(), (device, grid));
            Ok(Some(id))
        } else {
            app.show(device, grid, now);
            Ok(None)
        }
    }

    /// Shows stored effects (`PUT /chromasdk/effect`).
    pub fn rest_set(&self, session: u32, ids: &[String], now: Instant) -> Result<(), rest::RzError> {
        let mut st = lock(&self.state);
        let Some(app) = st.apps.iter_mut().find(|a| a.key == Key::Session(session)) else {
            return Err(rest::RzError::NotValidState);
        };
        app.last_seen = now;
        let mut missing = false;
        for id in ids {
            match app.stored.get(id).cloned() {
                Some((device, grid)) => app.show(device, grid, now),
                None => missing = true,
            }
        }
        if missing { Err(rest::RzError::NotFound) } else { Ok(()) }
    }

    /// Forgets stored effects (`DELETE /chromasdk/effect`).
    pub fn rest_delete(&self, session: u32, ids: &[String], now: Instant) -> Result<(), rest::RzError> {
        let mut st = lock(&self.state);
        let Some(app) = st.apps.iter_mut().find(|a| a.key == Key::Session(session)) else {
            return Err(rest::RzError::NotValidState);
        };
        app.last_seen = now;
        let mut missing = false;
        for id in ids {
            if app.stored.remove(id).is_some() {
                app.stored_order.retain(|x| x != id);
            } else {
                missing = true;
            }
        }
        if missing { Err(rest::RzError::NotFound) } else { Ok(()) }
    }

    /// Shows Candela's test pattern for [`TEST_DURATION`], as if an app did.
    pub fn start_test(&self, now: Instant) {
        let mut st = lock(&self.state);
        let app = Self::app(&mut st, Key::Test, now);
        app.title = TEST_APP.to_string();
        app.until = Some(now + TEST_DURATION);
        let frame = test_pattern();
        for d in ChromaDevice::ALL {
            app.show(d, frame.grid(d).cloned(), now);
        }
    }

    /// Forgets apps that are gone: library apps whose process ended (`alive`), REST
    /// sessions silent for [`REST_TIMEOUT`] and a finished test pattern. Returns
    /// the REST sessions closed, so their listeners can stop.
    pub fn expire(&self, now: Instant, alive: impl Fn(u32) -> bool) -> Vec<u32> {
        let mut st = lock(&self.state);
        let mut closed = Vec::new();
        st.apps.retain(|a| {
            let keep = match a.key {
                Key::Game(_, pid) => alive(pid),
                Key::Session(_) => now.saturating_duration_since(a.last_seen) < REST_TIMEOUT,
                // Its source says when.
                Key::Player(..) => true,
                Key::Test => a.until.is_some_and(|u| now < u),
            };
            if !keep && let Key::Session(s) = a.key {
                closed.push(s);
            }
            keep
        });
        closed
    }

    /// The open REST sessions.
    pub fn rest_sessions(&self) -> Vec<u32> {
        lock(&self.state)
            .apps
            .iter()
            .filter_map(|a| match a.key {
                Key::Session(s) => Some(s),
                _ => None,
            })
            .collect()
    }

    /// Index of the app in charge. The test pattern while it runs; else first the
    /// program: the one in front (`foreground`, its process) if it lights anything,
    /// else the one that showed something last. A REST session has no process and
    /// counts as a program of its own. Then, of that program's apps, the one whose
    /// source comes first in the order; one that shows only black (for
    /// [`DARK_AFTER`]) comes after those that show light. Apps that light nothing or
    /// are `blocked` never are in charge.
    fn in_charge(st: &State, now: Instant, foreground: Option<u32>, blocked: &dyn Fn(&str) -> bool) -> Option<usize> {
        if let Some(test) = st.apps.iter().position(|a| a.key == Key::Test) {
            return Some(test);
        }
        let on = |a: &App| a.key.source().is_some_and(|s| st.sources.contains(&s));
        let allowed: Vec<usize> = (0..st.apps.len())
            .filter(|&i| on(&st.apps[i]) && !blocked(&st.apps[i].name()))
            .collect();
        let showing = || allowed.iter().copied().filter(|&i| st.apps[i].shows(now));
        let lead = foreground
            .and_then(|fg| showing().find(|&i| st.apps[i].pid == Some(fg)))
            .or_else(|| showing().max_by_key(|&i| st.apps[i].last_frame))?;
        let Some(pid) = st.apps[lead].pid else {
            return Some(lead);
        };
        // One that cleared its lighting a moment ago is still in the running: a game
        // that blinks that way must not alternate with its other SDK either.
        allowed
            .iter()
            .copied()
            .filter(|&i| st.apps[i].pid == Some(pid))
            .filter(|&i| st.apps[i].shows(now) || st.apps[i].lit_lately(now))
            .min_by_key(|&i| {
                let a = &st.apps[i];
                let rank = a.key.source().and_then(|s| st.sources.iter().position(|x| *x == s));
                (!a.lit_lately(now), rank)
            })
            .filter(|&i| st.apps[i].shows(now))
    }

    /// The lighting to show now: that of the app in charge, which is the test pattern,
    /// else the game in front, else the one that showed something last; of a game's
    /// several SDKs, the first in the settings' order that shows light. `None` when no
    /// app lights anything. Cheap to call every frame: the frame is only copied when
    /// it changed.
    pub fn current(&self, foreground: Option<u32>, blocked: &dyn Fn(&str) -> bool) -> Option<Arc<ChromaFrame>> {
        self.current_at(Instant::now(), foreground, blocked)
    }

    /// [`ChromaHub::current`] at `now`: a timed effect shows as it is then. A finished
    /// test pattern ends here too, not only in [`ChromaHub::expire`]: that runs only
    /// while a source is on, and the test pattern also shows while all are off.
    pub fn current_at(&self, now: Instant, foreground: Option<u32>, blocked: &dyn Fn(&str) -> bool) -> Option<Arc<ChromaFrame>> {
        let mut st = lock(&self.state);
        st.settle(now);
        let Some(i) = Self::in_charge(&st, now, foreground, blocked) else {
            st.shown = None;
            return None;
        };
        let app = &st.apps[i];
        // A frame from before the profile took other names over is old too.
        let (id, version) = (app.id, app.version.wrapping_add(app.stage.skip().changes() << 32));
        let shown = st.shown.as_ref().filter(|(sid, _, _)| *sid == id);
        if app.effects.is_empty()
            && app.stage.is_empty()
            && app.act.is_none()
            && let Some((_, sv, frame)) = shown
            && *sv == version
        {
            return Some(Arc::clone(frame));
        }
        let mut frame = app.frame.clone();
        frame.app = app.name();
        app.effects.draw(&mut frame, now);
        app.stage.draw(&mut frame, now);
        if let Some(act) = &app.act {
            act.draw(&mut frame, now);
        }
        // An effect between two changes (a flash holding its colour): the same frame.
        let frame = match shown {
            Some((_, _, same)) if **same == frame => Arc::clone(same),
            _ => Arc::new(frame),
        };
        st.shown = Some((id, version, Arc::clone(&frame)));
        Some(frame)
    }

    /// Every app, the one in charge marked `active`.
    pub fn status(&self, foreground: Option<u32>, blocked: &dyn Fn(&str) -> bool, now: Instant) -> Vec<AppStatus> {
        let mut st = lock(&self.state);
        st.settle(now);
        let active = Self::in_charge(&st, now, foreground, blocked);
        st.apps
            .iter()
            .enumerate()
            .map(|(i, a)| AppStatus {
                id: a.id,
                name: a.name(),
                exe: a.exe.clone(),
                kind: match a.key {
                    Key::Game(..) => AppKind::Library,
                    Key::Session(_) | Key::Player(..) => AppKind::Rest,
                    Key::Test => AppKind::Test,
                },
                source: a.key.source(),
                pid: a.pid,
                devices: a.devices(now),
                active: active == Some(i),
                blocked: a.key != Key::Test && blocked(&a.name()),
                frames: a.frames,
                last_frame_s: a.last_frame.map(|t| now.saturating_duration_since(t).as_secs_f32()),
                last_event: a.last_event.clone(),
            })
            .collect()
    }

    pub fn datagram_stats(&self) -> DatagramStats {
        let st = lock(&self.state);
        DatagramStats {
            received: st.datagrams,
            invalid: st.bad_datagrams,
            last_error: st.last_error.clone(),
        }
    }
}

/// The source whose games load `library`.
pub fn source_of(library: Library) -> LightingSdk {
    match library {
        Library::Razer => LightingSdk::Razer,
        Library::Logitech => LightingSdk::Logitech,
        Library::LightFx => LightingSdk::LightFx,
    }
}

fn core_device(d: Device) -> ChromaDevice {
    match d {
        Device::Keyboard => ChromaDevice::Keyboard,
        Device::Mouse => ChromaDevice::Mouse,
        Device::Headset => ChromaDevice::Headset,
        Device::Mousepad => ChromaDevice::Mousepad,
        Device::Keypad => ChromaDevice::Keypad,
        Device::ChromaLink => ChromaDevice::ChromaLink,
    }
}

fn rgb_cells(rgb: &[u8]) -> Vec<Rgb> {
    rgb.chunks_exact(3).map(|c| Rgb::new(c[0], c[1], c[2])).collect()
}

/// A new effect id in the form Razer's REST API uses (a GUID string), unique
/// while the service runs.
fn effect_id(session: u32) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{session:08x}-0000-4000-8000-{:012x}", n & 0xffff_ffff_ffff)
}

/// Candela's test pattern: a rainbow across the keyboard with W, A, S and D
/// white, a red mouse logo and purple for everything else.
pub fn test_pattern() -> ChromaFrame {
    let mut f = ChromaFrame::new(TEST_APP);
    let mut keys = Vec::with_capacity(132);
    for row in 0..6u8 {
        for col in 0..22u8 {
            let hue = col as f32 / 22.0 * 360.0 + row as f32 * 8.0;
            keys.push(candela_core::Color::from_hsv(hue, 1.0, 1.0).to_rgb8());
        }
    }
    for (row, col) in [(2usize, 3usize), (3, 2), (3, 3), (3, 4)] {
        keys[row * 22 + col] = Rgb::WHITE;
    }
    f.set(ChromaDevice::Keyboard, Some(ChromaGrid::new(6, 22, keys)));
    let mut mouse = vec![Rgb::new(40, 0, 80); 63];
    mouse[7 * 7 + 3] = Rgb::new(255, 0, 0);
    mouse[2 * 7 + 3] = Rgb::new(255, 0, 0);
    f.set(ChromaDevice::Mouse, Some(ChromaGrid::new(9, 7, mouse)));
    let purple = Rgb::new(140, 0, 255);
    for d in [ChromaDevice::Headset, ChromaDevice::Mousepad, ChromaDevice::Keypad, ChromaDevice::ChromaLink] {
        f.set(d, Some(ChromaGrid::fill(purple)));
    }
    f
}

#[cfg(test)]
mod tests;
