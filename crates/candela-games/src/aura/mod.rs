//! ASUS' Aura Ready Game SDK as games see it: a web server on this PC that they either
//! send colours to, or the names of what happens ("Scene_snow", "Attacked"), which the
//! server turns into lighting. Built from ASUS' public guide.
//!
//! This module is the server without the sockets, which the service has
//! (`candela-daemon`, `chroma/asus`): [`Aura::request`] answers one request and shows
//! what follows from it through [`ChromaHub::play`].
//!
//! - [`events`]: ASUS' events, and what Candela shows for them;
//! - [`film`]: a game's own events, for which it brings moving pictures;
//! - [`keys`]: ASUS' numbers for the keys.
//!
//! The guide has a game say first whether it is going to send colours or events. Here
//! it may do both, and need not say so. Nothing of this has met a game yet.

mod events;
pub mod film;
mod keys;

use crate::chroma::canvas::{Canvas, Flash, Light, Spot, Surface, paint};
use crate::chroma::served::{Reply, Sender};
use crate::chroma::{Act, ChromaHub, Player};
use crate::corsair::{Look, Stage};
use crate::maker_games::{Maker, MakerGames, Said, Skip, Who};
use crate::signs;
use candela_core::{ChromaDevice, ChromaFrame, LightingSdk, Rgb};
use events::{Course, HEALTH, HOTKEY};
use film::Film;
use serde_json::{Map, Value, json};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Where ASUS' software listens, on localhost.
pub const PORT: u16 = 27339;
/// The largest request read, in bytes. All keys, each with a colour of its own, take
/// about 15,000.
pub const MAX_BODY: usize = 1 << 20;
/// A game whose process isn't known is taken for gone after this long without a word.
const SILENT: Duration = Duration::from_secs(600);
/// Most games kept, most events of its own each may have, and the longest name of one.
const MOST_GAMES: usize = 32;
const MOST_EVENTS: usize = 64;
const LONGEST_NAME: usize = 128;
/// How often a key flashes in a second.
const FLASHES: f64 = 2.0;

/// The answers in ASUS' guide, by their numbers there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Code {
    Success = 0,
    InvalidParameter = 3,
    NoDevice = 6,
    NoEvent = 7,
    NoGif = 9,
    InvalidType = 10,
    NoSuchKey = 11,
    RepeatEvent = 12,
}

type Done = Result<(), Code>;

/// Reads the moving picture in a file; `None` when there is none.
pub type Load = Box<dyn Fn(&str) -> Option<Film> + Send + Sync>;

/// ASUS' kinds of devices: the lights each means here, and in how many parts a row of
/// them is told to be. What has no kind of its own in Candela shares the picture for
/// fans and strips, where the later in this list wins.
const DEVICES: &[(&str, Surface, u8)] = {
    const KEYBOARD: Surface = Surface::Device(ChromaDevice::Keyboard);
    &[
        ("NB_Keyboard", KEYBOARD, 0),
        ("NB_Keyboard_4Zone", KEYBOARD, 4),
        ("Keyboard_5Zone", KEYBOARD, 5),
        ("Keyboard", KEYBOARD, 0),
        ("Mouse", Surface::Device(ChromaDevice::Mouse), 3),
        ("Mousepad", Surface::Device(ChromaDevice::Mousepad), 15),
        ("Headset", Surface::Device(ChromaDevice::Headset), 5),
        ("Microphone", Surface::Rest, 8),
        ("Projecter", Surface::Rest, 8),
        ("ExternalHDD", Surface::Rest, 8),
        ("External_BD_DRIVE", Surface::Rest, 8),
        ("Display", Surface::Rest, 8),
        ("WaterCooler", Surface::Rest, 8),
        ("Dram", Surface::Rest, 8),
        ("VGA", Surface::Rest, 8),
        ("Chassis", Surface::Rest, 8),
        ("ALLInOnePC", Surface::Rest, 8),
        ("Motherboard", Surface::Rest, 8),
        ("Motherboard_LED_Strip", Surface::Rest, 8),
    ]
};
/// Those a game is told are there: one for each of Candela's pictures.
const THERE: [&str; 5] = ["Motherboard", "Keyboard", "Mouse", "Mousepad", "Headset"];

/// Its number in [`DEVICES`].
fn device(name: &str) -> Option<usize> {
    DEVICES.iter().position(|(n, ..)| n.eq_ignore_ascii_case(name.trim()))
}

/// A value as text; ASUS writes all of them so, a game may not.
fn text(o: &Map<String, Value>, key: &str) -> Option<String> {
    match o.get(key)? {
        Value::String(s) => Some(s.trim().to_string()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn number(o: &Map<String, Value>, key: &str) -> Option<u32> {
    text(o, key)?.parse().ok()
}

/// A colour as one number, red in the lowest byte.
fn color(o: &Map<String, Value>) -> Option<Rgb> {
    let [r, g, b, _] = number(o, "color")?.to_le_bytes();
    Some(Rgb::new(r, g, b))
}

fn key_codes(o: &Map<String, Value>) -> Option<Vec<u16>> {
    let code = |v: &Value| match v {
        Value::String(s) => s.trim().parse().ok(),
        v => v.as_u64().and_then(|n| u16::try_from(n).ok()),
    };
    match o.get("keycode")? {
        Value::Array(codes) => codes.iter().map(code).collect(),
        one => code(one).map(|c| vec![c]),
    }
}

/// An event of a game's own.
struct Own {
    name: String,
    course: Course,
    shows: Shows,
}

#[derive(Clone)]
enum Shows {
    Film(Arc<Film>),
    /// Its picture couldn't be read.
    Look(Look),
}

/// A moving picture that runs.
#[derive(Clone)]
struct Running {
    name: String,
    film: Arc<Film>,
    since: Instant,
    /// Once, or over and over.
    once: bool,
}

impl Running {
    fn over(&self, now: Instant) -> bool {
        self.once && now.saturating_duration_since(self.since) >= self.film.lasts()
    }
}

struct Hotkey {
    code: u16,
    light: Light,
}

struct Game {
    number: u32,
    sender: Sender,
    heard: Instant,
    /// What it said last happened.
    event: Option<String>,
    /// The colours it sent for each of [`DEVICES`], shown and still held back.
    colors: Vec<(usize, Canvas, Canvas)>,
    own: Vec<Own>,
    /// The loop it is in, and what just happened, as far as Candela draws them.
    stage: Stage,
    /// The same for its own pictures.
    films: Vec<Running>,
    hotkeys: Vec<Hotkey>,
    health: Vec<Light>,
    /// The loop it is in, by its name.
    looping: Option<String>,
    /// What it said since the register was last told.
    told: Vec<Told>,
}

/// What a game said, for the register.
enum Told {
    Event(String),
    State(String),
    Over(String),
    Value(String, f32),
    Colours,
}

#[derive(Default)]
struct State {
    games: Vec<Game>,
    numbers: u32,
}

/// Every game that uses ASUS' SDK, and their lighting.
pub struct Aura {
    hub: Arc<ChromaHub>,
    load: Load,
    /// Where the games and what they say are noted, as games of their own.
    makers: Option<Arc<MakerGames>>,
    state: Mutex<State>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn reply(mut answer: Map<String, Value>, code: Code) -> Reply {
    answer.insert("result".into(), (code as i32).to_string().into());
    Reply { status: 200, body: Value::Object(answer).to_string() }
}

/// How Candela shows one of ASUS' events, or one of a game's own by its name.
pub(crate) fn look_of(name: &str) -> Option<Look> {
    match events::preset(name) {
        Some((_, _, look)) => Some(look),
        None => signs::look(name, true),
    }
}

/// The same as an animation. Health is a fill along the keys it lights.
pub(crate) fn animation_of(name: &str) -> Option<candela_core::animation::Animation> {
    use candela_core::animation::{Animation, AreaPart, Motion, Track};
    if name.eq_ignore_ascii_case(HEALTH) {
        let keys = (1..=12).map(|n| format!("F{n}")).collect();
        let colors = ["low", "medium", "high"].iter().filter_map(|l| events::health(l)).map(|(_, c)| c).collect();
        let area = Some(vec![AreaPart { keys: Some(keys), ..AreaPart::default() }]);
        return Some(Animation::of(2000, Track { colors, area, ..Track::new(Motion::Wipe) }));
    }
    look_of(name).map(|look| look.animation())
}

/// Whether games may name this file: a GIF on a drive of this PC, by its whole path.
pub fn is_film_path(path: &str) -> bool {
    let b = path.as_bytes();
    let drive = b.len() > 7 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/');
    // No second colon: that would be a stream of a file.
    drive && b.len() < 1024 && b[b.len() - 4..].eq_ignore_ascii_case(b".gif") && !path[2..].contains(':')
}

impl Aura {
    pub fn new(hub: Arc<ChromaHub>, load: Load) -> Self {
        Self { hub, load, makers: None, state: Mutex::default() }
    }

    /// Notes the games and what they say in `makers` too.
    pub fn with_register(mut self, makers: Arc<MakerGames>) -> Self {
        self.makers = Some(makers);
        self
    }

    /// Tells the register what a game said. ASUS' games give no name: their program's
    /// stands for it.
    fn tell(&self, g: &mut Game, now: Instant) {
        let told = std::mem::take(&mut g.told);
        let Some(makers) = &self.makers else { return };
        let Some(calls_itself) = program_name(&g.sender.exe) else { return };
        let app = app_name(g);
        let who = Who { maker: Maker::Asus, calls_itself, title: "", app: &app };
        for t in &told {
            let said = match t {
                Told::Event(name) => Said::Event(name, None),
                Told::State(name) => Said::State(name),
                Told::Over(name) => Said::StateOver(name),
                Told::Value(name, v) => Said::Value(name, *v),
                Told::Colours => Said::Colours,
            };
            makers.hear(&who, &said, now);
        }
    }

    /// Games that have said something and are still there.
    pub fn playing(&self) -> usize {
        lock(&self.state).games.len()
    }

    /// Answers one request.
    pub fn request(&self, method: &str, path: &str, body: &[u8], sender: &Sender, now: Instant) -> Reply {
        let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
        let lower: Vec<String> = parts.iter().map(|p| p.to_ascii_lowercase()).collect();
        let lower: Vec<&str> = lower.iter().map(String::as_str).collect();
        let done = |r: Done| reply(Map::new(), r.err().unwrap_or(Code::Success));
        let body = || match serde_json::from_slice(body) {
            Ok(Value::Object(o)) => Ok(o),
            _ => Err(Code::InvalidParameter),
        };
        match (method, lower.as_slice()) {
            ("GET", ["aurasdk", "auradevice"]) => reply(devices(), Code::Success),
            ("GET", ["aurasdk", name, "layout"]) => match *name {
                "keyboard" | "nb_keyboard" => reply(layout(), Code::Success),
                _ => done(Err(Code::NoDevice)),
            },
            ("DELETE", ["aurasdk"]) => {
                self.forget(|g| is_same(&g.sender, sender));
                done(Ok(()))
            }
            ("POST", ["aurasdk"]) => done(body().and_then(|b| {
                let category = text(&b, "category").unwrap_or_default().to_ascii_lowercase();
                if !matches!(category.as_str(), "sdk" | "gameevent") {
                    return Err(Code::InvalidParameter);
                }
                self.with(sender, now, |_| Ok(()))
            })),
            // The guide says PUT in one place and POST in another.
            ("PUT" | "POST", ["aurasdk", "auradevice"]) => {
                done(body().and_then(|b| self.with(sender, now, |g| g.paint(&b))))
            }
            ("POST", ["aurasdk", "event"]) => done(body().and_then(|b| self.with(sender, now, |g| g.hear(&b, now)))),
            ("POST", ["aurasdk", "bind_event"]) => done(body().and_then(|b| self.with(sender, now, |g| g.bind(&b, now)))),
            ("POST", ["aurasdk", "register_event"]) => done(body().and_then(|b| {
                // Read before the lock is taken: the file may be on a slow drive.
                let own = self.read(&b)?;
                self.with(sender, now, |g| g.register(own))
            })),
            ("DELETE", ["aurasdk", "event", _]) => done(self.with(sender, now, |g| g.delete(&decoded(parts[2]), now))),
            _ => Reply { status: 404, body: "{}".into() },
        }
    }

    /// Does something with a game and shows what comes of it.
    fn with(&self, sender: &Sender, now: Instant, f: impl FnOnce(&mut Game) -> Done) -> Done {
        let mut state = lock(&self.state);
        let at = match state.games.iter().position(|g| is_same(&g.sender, sender)) {
            Some(at) => at,
            None => {
                if state.games.len() >= MOST_GAMES
                    && let Some(at) = (0..state.games.len()).min_by_key(|&i| state.games[i].heard)
                {
                    self.hub.stop(LightingSdk::Asus, state.games.remove(at).number);
                }
                state.numbers += 1;
                let number = state.numbers;
                let mut game = Game::new(number, sender.clone(), now);
                if let (Some(makers), Some(calls_itself)) = (&self.makers, program_name(&sender.exe)) {
                    game.stage.set_skip(Skip::of(Maker::Asus, calls_itself, &makers.taken()));
                }
                state.games.push(game);
                state.games.len() - 1
            }
        };
        let g = &mut state.games[at];
        g.heard = now;
        g.event = None;
        let done = f(g);
        self.tell(g, now);
        let board = Arc::new(g.board(now));
        let player = Player { source: LightingSdk::Asus, number: g.number, pid: g.sender.pid, title: "", exe: &g.sender.exe };
        self.hub.play(&player, board, g.event.as_deref(), now);
        done
    }

    /// Reads an event of a game's own with its picture.
    fn read(&self, b: &Map<String, Value>) -> Result<Own, Code> {
        let name = text(b, "event").filter(|n| !n.is_empty() && n.len() <= LONGEST_NAME).ok_or(Code::InvalidParameter)?;
        if events::is_preset(&name) {
            return Err(Code::RepeatEvent);
        }
        let course = match text(b, "type").unwrap_or_default().to_ascii_lowercase().as_str() {
            "loop" => Course::Loop,
            "oneshot" => Course::Once,
            _ => return Err(Code::InvalidType),
        };
        let path = text(b, "data").ok_or(Code::InvalidParameter)?;
        let film = is_film_path(&path).then(|| (self.load)(&path)).flatten().filter(|f| !f.lasts().is_zero());
        // Without its picture: by what its name says.
        let shows = match film {
            Some(film) => Shows::Film(Arc::new(film)),
            None => Shows::Look(signs::look(&name, true).ok_or(Code::NoGif)?),
        };
        Ok(Own { name, course, shows })
    }

    fn forget(&self, which: impl Fn(&Game) -> bool) {
        lock(&self.state).games.retain(|g| {
            let gone = which(g);
            if gone {
                self.hub.stop(LightingSdk::Asus, g.number);
                if let (Some(makers), Some(name)) = (&self.makers, program_name(&g.sender.exe)) {
                    makers.leave(Maker::Asus, name);
                }
            }
            !gone
        });
    }

    /// Forgets games whose process has ended (`alive`), and those without a known one
    /// that have been silent for long.
    pub fn expire(&self, now: Instant, alive: impl Fn(u32) -> bool) {
        self.forget(|g| match g.sender.pid {
            Some(pid) => !alive(pid),
            None => now.saturating_duration_since(g.heard) >= SILENT,
        });
    }

    /// Ends all lighting and forgets every game.
    pub fn clear(&self) {
        self.forget(|_| true);
    }
}

/// A program's name without its folder and ending (`C:\Games\Game.exe` is `Game`).
fn program_name(exe: &str) -> Option<&str> {
    let file = exe.rsplit(['\\', '/']).next()?.trim();
    let name = file.rsplit_once('.').filter(|(_, end)| end.eq_ignore_ascii_case("exe")).map_or(file, |(n, _)| n);
    (!name.is_empty()).then_some(name)
}

/// A game's name as the lighting's status lists it.
fn app_name(g: &Game) -> String {
    if g.sender.exe.trim().is_empty() { format!("asus game {}", g.number) } else { g.sender.exe.trim().to_string() }
}

/// Whether two requests are one game's: by its process, where that is known.
fn is_same(a: &Sender, b: &Sender) -> bool {
    a.pid == b.pid
}

/// A part of an address, `%20` and the like read.
fn decoded(part: &str) -> String {
    let b = part.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let code = (b[i] == b'%').then(|| part.get(i + 1..i + 3)).flatten().and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(code.unwrap_or(b[i]));
        i += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The devices a game is told of, with the lights it may set on each.
fn devices() -> Map<String, Value> {
    let one = |name: &str| {
        let (_, on, parts) = DEVICES[device(name)?];
        let (rows, cols) = if parts == 0 { on.size() } else { (1, parts) };
        let [count, width, height] = [u32::from(rows) * u32::from(cols), cols.into(), rows.into()].map(|n| n.to_string());
        Some((name.to_string(), json!({ "count": count, "width": width, "height": height })))
    };
    THERE.into_iter().filter_map(one).collect()
}

/// Where each key is in a keyboard's rows and columns.
fn layout() -> Map<String, Value> {
    keys::all().map(|(name, s)| (name, json!({ "x": s.col.to_string(), "y": s.row.to_string() }))).collect()
}

impl Game {
    fn new(number: u32, sender: Sender, now: Instant) -> Self {
        Self {
            number,
            sender,
            heard: now,
            event: None,
            colors: Vec::new(),
            own: Vec::new(),
            stage: Stage::default(),
            films: Vec::new(),
            hotkeys: Vec::new(),
            health: Vec::new(),
            looping: None,
            told: Vec::new(),
        }
    }

    /// Takes colours for lights.
    fn paint(&mut self, b: &Map<String, Value>) -> Done {
        let list = b.get("data").and_then(Value::as_array).ok_or(Code::InvalidParameter)?;
        self.told.push(Told::Colours);
        let mut problem = Ok(());
        for one in list.iter().filter_map(Value::as_object) {
            if let Err(code) = self.paint_one(one) {
                problem = Err(code);
            }
        }
        problem
    }

    fn paint_one(&mut self, o: &Map<String, Value>) -> Done {
        let device = text(o, "device").and_then(|n| device(&n)).ok_or(Code::NoDevice)?;
        let at = self.colors.iter().position(|(d, ..)| *d == device).unwrap_or_else(|| {
            self.colors.push((device, Canvas::default(), Canvas::default()));
            self.colors.sort_by_key(|(d, ..)| *d);
            self.colors.iter().position(|(d, ..)| *d == device).unwrap_or(0)
        });
        let (_, shown, held) = &mut self.colors[at];
        let (_, on, parts) = DEVICES[device];
        let mut done = Ok(());
        if let Some(color) = color(o) {
            let spots: Vec<Spot> = if text(o, "range").is_none_or(|r| !r.eq_ignore_ascii_case("custom")) {
                on.cells().collect()
            } else if let Some(codes) = key_codes(o) {
                if on != Surface::Device(ChromaDevice::Keyboard) {
                    return Err(Code::NoSuchKey);
                }
                codes.into_iter().filter_map(keys::key).collect()
            } else {
                let x = number(o, "x").and_then(|x| u8::try_from(x).ok()).ok_or(Code::InvalidParameter)?;
                let y = number(o, "y").map_or(Some(0), |y| u8::try_from(y).ok()).ok_or(Code::InvalidParameter)?;
                match parts {
                    0 => vec![Spot { on, row: y, col: x }],
                    n if x < n => on.part(x, n).collect(),
                    _ => Vec::new(),
                }
            };
            if spots.is_empty() {
                done = Err(Code::NoSuchKey);
            }
            for spot in spots {
                held.put(spot, color);
            }
        }
        if text(o, "apply").is_none_or(|a| !a.eq_ignore_ascii_case("false")) {
            shown.take(held);
        }
        done
    }

    /// Takes something that happened.
    fn hear(&mut self, b: &Map<String, Value>, now: Instant) -> Done {
        let name = text(b, "event").ok_or(Code::InvalidParameter)?;
        if name.eq_ignore_ascii_case(HEALTH) {
            let (lit, color) = text(b, "health_data").and_then(|l| events::health(&l)).ok_or(Code::InvalidParameter)?;
            let key = |i: usize| keys::key(if i < 10 { 59 + i as u16 } else { 77 + i as u16 });
            let cells = (0..12).filter_map(|i| Some((key(i)?, if i < lit { color } else { Rgb::BLACK }))).collect();
            self.health = vec![Light { cells, since: now, flash: None }];
            // As much as the bar shows.
            self.told.push(Told::Value(HEALTH.to_string(), (lit as f32 * 100.0 / 12.0).round()));
        } else if name.eq_ignore_ascii_case(HOTKEY) {
            self.hotkeys(b, now)?;
            self.told.push(Told::Colours);
        } else if let Some((name, course, look)) = events::preset(&name) {
            self.show(name, course, &Shows::Look(look), now);
        } else {
            let own = self.own.iter().find(|o| o.name == name).ok_or(Code::NoEvent)?;
            let (course, shows) = (own.course, own.shows.clone());
            self.show(&name, course, &shows, now);
        }
        self.event = Some(name);
        Ok(())
    }

    fn show(&mut self, name: &str, course: Course, shows: &Shows, now: Instant) {
        self.films.retain(|f| !f.over(now));
        let once = course == Course::Once;
        if once {
            self.told.push(Told::Event(name.to_string()));
        } else if self.looping.as_deref() != Some(name) {
            // One loop at a time.
            if let Some(before) = self.looping.replace(name.to_string()) {
                self.told.push(Told::Over(before));
            }
            self.told.push(Told::State(name.to_string()));
        }
        if !once {
            // Said again, the loop goes on.
            if self.films.iter().any(|f| !f.once && f.name == name) {
                return;
            }
            // One at a time.
            self.films.retain(|f| f.once);
            self.stage.finish_others(name, now);
        }
        match shows {
            Shows::Look(look) => self.stage.play(name, *look, once, now),
            Shows::Film(film) => {
                self.films.retain(|f| f.name != name);
                self.films.push(Running { name: name.to_string(), film: Arc::clone(film), since: now, once });
            }
        }
    }

    /// Takes the hotkeys in it, in place of what they had.
    fn hotkeys(&mut self, b: &Map<String, Value>, now: Instant) -> Done {
        let list = b.get("hotkey_data").and_then(Value::as_array).ok_or(Code::InvalidParameter)?;
        let mut done = Ok(());
        for one in list.iter().filter_map(Value::as_object) {
            let color = color(one).ok_or(Code::InvalidParameter)?;
            let flashes = text(one, "behavior").is_some_and(|b| b.eq_ignore_ascii_case("flashing"));
            for code in key_codes(one).ok_or(Code::InvalidParameter)? {
                let Some(spot) = keys::key(code) else {
                    done = Err(Code::NoSuchKey);
                    continue;
                };
                self.hotkeys.retain(|h| h.code != code);
                let flash = flashes.then(|| Flash::each_second(FLASHES));
                self.hotkeys.push(Hotkey { code, light: Light { cells: vec![(spot, color)], since: now, flash } });
            }
        }
        done
    }

    /// Gets ready for one of the two events that light single keys.
    fn bind(&mut self, b: &Map<String, Value>, now: Instant) -> Done {
        match text(b, "event").ok_or(Code::InvalidParameter)? {
            // Shows once its level comes.
            n if n.eq_ignore_ascii_case(HEALTH) => Ok(()),
            n if n.eq_ignore_ascii_case(HOTKEY) => self.hotkeys(b, now),
            _ => Err(Code::NoEvent),
        }
    }

    fn register(&mut self, own: Own) -> Done {
        self.own.retain(|o| o.name != own.name);
        if self.own.len() >= MOST_EVENTS {
            return Err(Code::InvalidParameter);
        }
        self.own.push(own);
        Ok(())
    }

    /// Ends an event, and forgets it if it is the game's own.
    fn delete(&mut self, name: &str, now: Instant) -> Done {
        let name = name.trim();
        if name.eq_ignore_ascii_case(HEALTH) {
            self.health.clear();
        } else if name.eq_ignore_ascii_case(HOTKEY) {
            self.hotkeys.clear();
        } else {
            let known = events::preset(name).map(|(n, ..)| n);
            if known.is_none() && !self.own.iter().any(|o| o.name == name) {
                return Err(Code::NoEvent);
            }
            let name = known.unwrap_or(name);
            if self.looping.as_deref() == Some(name) {
                self.looping = None;
                self.told.push(Told::Over(name.to_string()));
            }
            self.own.retain(|o| o.name != name);
            self.films.retain(|f| f.name != name);
            self.stage.forget(name, now);
        }
        Ok(())
    }

    fn board(&mut self, now: Instant) -> Board {
        self.stage.end_finished(now);
        self.films.retain(|f| !f.over(now));
        Board {
            colors: self.colors.iter().filter(|(_, shown, _)| !shown.is_empty()).map(|(_, shown, _)| shown.clone()).collect(),
            films: self.films.clone(),
            stage: self.stage.clone(),
            health: self.health.clone(),
            keys: self.hotkeys.iter().map(|h| h.light.clone()).collect(),
        }
    }
}

/// A game's lighting: its colours, what goes on, what just happened, and its keys over
/// all of it.
struct Board {
    colors: Vec<Canvas>,
    films: Vec<Running>,
    stage: Stage,
    /// Not drawn when the running profile shows health its own way.
    health: Vec<Light>,
    keys: Vec<Light>,
}

impl Board {
    /// The films going on, but those the running profile shows its own way.
    fn films(&self, once: bool, now: Instant) -> impl Iterator<Item = &Running> {
        self.films.iter().filter(move |f| f.once == once && !f.over(now) && !self.stage.skip().skips(&f.name))
    }

    fn keys(&self) -> impl Iterator<Item = &Light> {
        let health = if self.stage.skip().skips(HEALTH) { &[][..] } else { &self.health[..] };
        health.iter().chain(&self.keys)
    }
}

impl Act for Board {
    fn shows(&self, now: Instant) -> bool {
        !self.colors.is_empty()
            || self.keys().next().is_some()
            || self.films(false, now).chain(self.films(true, now)).next().is_some()
            || !self.stage.over(now)
    }

    fn lit(&self, now: Instant) -> bool {
        self.colors.iter().any(Canvas::lit)
            || self.keys().any(Light::lit)
            || self.films(false, now).chain(self.films(true, now)).any(|f| f.film.lit())
            || self.stage.lit_at(now)
    }

    fn draw(&self, frame: &mut ChromaFrame, now: Instant) {
        let at = |f: &Running| now.saturating_duration_since(f.since);
        for canvas in &self.colors {
            canvas.paint(frame);
        }
        self.films(false, now).for_each(|f| f.film.draw(frame, at(f)));
        if !self.stage.over(now) {
            self.stage.draw_over(frame, now);
        }
        self.films(true, now).for_each(|f| f.film.draw(frame, at(f)));
        let keys: Vec<Light> = self.keys().cloned().collect();
        paint(&keys, frame, now);
    }
}

#[cfg(test)]
mod tests;
